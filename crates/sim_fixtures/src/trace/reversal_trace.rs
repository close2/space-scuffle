//! Reversal decision trace: what a unit's steering saw on both ticks of each proposal reversal.
//!
//! # Responsibility
//! [`ReversalTracer`] runs beside a [`BlockingMeter`] and, for every proposal-caused reversal the
//! meter counts (classes R-E-crossing and R-E-other of [`super::reversal_class`], and any other
//! proposal class), writes one row per friend near the unit on each of the reversal's two
//! decisions: the side preference steering read (`MovementMemory::side_pref` at the tick's start)
//! and wrote, the desired bearing (to the next funnel waypoint, the task goal, or the current
//! target's centre), the bearing of
//! the proposed step, and for each friend within [`super::reversal_class::CROSSING_REACH`] of the
//! unit's edge its bearing, heading and speed relative to the desired bearing, and the body shadow
//! `Horizon` would cast for it, reconstructed from the polar horizon's published rule
//! ([`horizon_shadow`]). Plan `2026-11-28-unified-crowd-horizon`, B-144 (evidence
//! `2026-12-19-b144-trace`).
//!
//! # How it fits
//! `matchup_trace --battle <name> --reversals` runs it after every tick, after the meter, and
//! writes `seed_<n>_reversals.csv`. It reads the world only through public state: the step goal
//! `horizon_step` receives is internal, so the desired bearing is rebuilt from the route, and the
//! `free` column (the written preference is the read one decayed, which `horizon_step` does only
//! when it takes the desired bearing or stands) lets a reader check the rebuilt bearing against
//! the proposed step on the ticks where they must agree.
//!
//! # Invariants
//! - The tracer only reads the world; tracing a battle does not change it.
//! - A decision is traced only when the world states before and after it were both observed.
//! - Geometry is `f64` for measurement only; nothing flows back into the simulation.

use super::blocking::{BlockingMeter, REVERSAL_MIN_STEP};
use super::reversal_class::{crosses_line, FriendTrack, ReversalClass, UnitTrack, CROSSING_REACH};
use super::to_f64;
use sim_core::SimWorld;
use sim_types::EntityId;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;

/// Friends written per decision, nearest first.
pub const FRIENDS_PER_DECISION: usize = 4;

/// `HORIZON_BODY_SHADOW_PAD` (1/200 world units), added to the radius sum of a body shadow.
const SHADOW_PAD: f64 = 0.005;
/// `HORIZON_ONCOMING_COS` (3/20): a friend whose velocity's dot with the desired direction is
/// below this share of its L1 speed is oncoming or crossing.
const ONCOMING_COS: f64 = 0.15;
/// `HORIZON_ONCOMING_DIST_FACTOR` (16/5) of the radius sum: the reach of a rotary shadow.
const ONCOMING_DIST_FACTOR: f64 = 3.2;
/// `HORIZON_ONCOMING_CONE` (10,200 binary units) in degrees: the cone round the desired bearing
/// in which a crossing friend casts its rotary shadow.
const ONCOMING_CONE_DEG: f64 = 10_200.0 * 360.0 / 65_536.0;
/// `HORIZON_ROTARY_RADIUS_FACTOR` (17/20).
const ROTARY_RADIUS_FACTOR: f64 = 0.85;
/// `HORIZON_ROTARY_SHIFT_NUM / DEN` (7/20): the counter-clockwise shift of a rotary shadow's
/// centre, as a share of its raw half-angle.
const ROTARY_SHIFT: f64 = 0.35;
/// `HORIZON_ROTARY_HALF_NUM / DEN` (3/4): a rotary shadow's half-angle as a share of its raw one.
const ROTARY_HALF: f64 = 0.75;
/// `HORIZON_ROTARY_MAX_HALF` (13,762 binary units) in degrees.
const ROTARY_MAX_HALF_DEG: f64 = 13_762.0 * 360.0 / 65_536.0;
/// `HORIZON_MOVING_PEER_SPEED_FRAC` (1/5) of the walker's top speed.
const MOVING_PEER_FRAC: f64 = 0.2;
/// `HORIZON_SIDE_DECAY_NUM / DEN` (4/5).
const SIDE_DECAY: (i16, i16) = (4, 5);

/// One unit as observed after a tick.
#[derive(Debug, Clone, Copy, PartialEq)]
struct UnitSnap {
    owner: u8,
    radius: f64,
    position: (f64, f64),
    velocity: (f64, f64),
    proposed: Option<(f64, f64)>,
    side_pref: i16,
    goal: Option<(f64, f64)>,
    attacking: bool,
}

/// The shadow `Horizon` casts for a nearby friend, as rebuilt by [`horizon_shadow`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShadowKind {
    /// None: the friend moves with or ahead of the walker, or is out of reach or cone.
    None,
    /// A right-hand rotary shadow of a crossing or oncoming friend: centre and half-angle,
    /// degrees, the centre relative to the desired bearing (positive counter-clockwise).
    Rotary {
        /// Centre relative to the desired bearing, degrees.
        centre: f64,
        /// Half-angle, degrees.
        half: f64,
    },
    /// The friend moves slower than a fifth of the walker's top speed: `Horizon` casts a slow
    /// peer shadow only while the walker chases a target, which the tracer does not rebuild.
    Slow,
}

impl ShadowKind {
    fn cells(self) -> String {
        match self {
            Self::None => "none,,".into(),
            Self::Rotary { centre, half } => format!("rotary,{centre:.1},{half:.1}"),
            Self::Slow => "slow,,".into(),
        }
    }
}

/// A friend near a walker, seen from the walker's tick-start position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowInput {
    /// Walker centre to friend centre, world units.
    pub offset: (f64, f64),
    /// The friend's velocity at the tick's start, world units per tick.
    pub velocity: (f64, f64),
    /// The walker's desired bearing, degrees.
    pub desired: f64,
    /// The sum of the two collision radii, world units.
    pub radius_sum: f64,
    /// The walker's top speed, world units per tick.
    pub top_speed: f64,
}

/// The shadow `horizon_step` casts for a moving, equal-priority, pushable friend
/// (`cast_moving_ally_shadow`): none when the friend's velocity points along the desired
/// direction; for a friend faster than a fifth of the walker's top speed, oncoming or crossing,
/// within 3.2 radius sums and within the oncoming cone of the desired bearing, a rotary shadow
/// centred `0.35` raw half-angles counter-clockwise of the friend's bearing with `0.75` of the
/// raw half-angle; [`ShadowKind::Slow`] for a slower friend.
#[must_use]
pub fn horizon_shadow(input: ShadowInput) -> ShadowKind {
    let desired = input.desired.to_radians();
    let dir = (desired.cos(), desired.sin());
    let v_dot = input.velocity.0 * dir.0 + input.velocity.1 * dir.1;
    let v_l1 = input.velocity.0.abs() + input.velocity.1.abs();
    if v_dot >= v_l1 * ONCOMING_COS {
        return ShadowKind::None;
    }
    let speed = input.velocity.0.hypot(input.velocity.1);
    if speed <= input.top_speed * MOVING_PEER_FRAC {
        return ShadowKind::Slow;
    }
    let distance = input.offset.0.hypot(input.offset.1);
    if v_dot >= speed * ONCOMING_COS || distance >= input.radius_sum * ONCOMING_DIST_FACTOR {
        return ShadowKind::None;
    }
    let phi = relative_deg(bearing_deg(input.offset), input.desired);
    if phi.abs() >= ONCOMING_CONE_DEG {
        return ShadowKind::None;
    }
    let comb = input.radius_sum + SHADOW_PAD;
    let ratio = (comb * ROTARY_RADIUS_FACTOR / distance.max(comb)).min(1.0);
    let raw = ratio.asin().to_degrees();
    ShadowKind::Rotary {
        centre: phi + ROTARY_SHIFT * raw,
        half: (ROTARY_HALF * raw).min(ROTARY_MAX_HALF_DEG),
    }
}

/// The bearing of `v`, degrees counter-clockwise from +x, in `(-180, 180]`.
#[must_use]
pub fn bearing_deg(v: (f64, f64)) -> f64 {
    v.1.atan2(v.0).to_degrees()
}

/// `angle` relative to `reference`, degrees, wrapped into `[-180, 180)`.
#[must_use]
pub fn relative_deg(angle: f64, reference: f64) -> f64 {
    (angle - reference + 180.0).rem_euclid(360.0) - 180.0
}

/// `side_pref` decayed once, as `horizon_step` decays it when it takes the desired bearing.
#[must_use]
pub const fn decay_side_pref(side_pref: i16) -> i16 {
    let (num, den) = SIDE_DECAY;
    (side_pref / den) * num + ((side_pref % den) * num) / den
}

/// One traced decision of one reversal, with one nearby friend (or none).
#[derive(Debug, Clone, PartialEq)]
pub struct DecisionRow {
    /// Tick of the reversal (the later decision).
    pub event_tick: u32,
    /// The reversing unit.
    pub unit: EntityId,
    /// The reversal's class.
    pub class: ReversalClass,
    /// The tick of this decision (the reversal's tick or the one before).
    pub decision_tick: u32,
    /// `side_pref` read at the tick's start.
    pub side_in: i16,
    /// `side_pref` written by the tick.
    pub side_out: i16,
    /// The rebuilt desired bearing, degrees; `None` without a goal.
    pub desired: Option<f64>,
    /// The proposed step's bearing, degrees; `None` without a proposed step.
    pub chosen: Option<f64>,
    /// The proposed step's length, world units.
    pub step: f64,
    /// The friend columns, already formatted; empty cells when no friend is near.
    pub friend: String,
}

impl DecisionRow {
    /// Whether the written preference is the read one decayed (desired bearing taken, or stood).
    #[must_use]
    pub const fn free(&self) -> bool {
        self.side_out == decay_side_pref(self.side_in)
    }

    /// The proposed step's turn off the desired bearing, degrees, counter-clockwise positive.
    #[must_use]
    pub fn turn(&self) -> Option<f64> {
        self.desired
            .zip(self.chosen)
            .map(|(desired, chosen)| relative_deg(chosen, desired))
    }
}

/// The CSV header of [`ReversalTracer::csv`].
pub const REVERSALS_CSV_HEADER: &str = "event_tick,unit,class,decision_tick,side_in,side_out,\
free,desired_deg,chosen_deg,turn_deg,step,friend,friend_gap,friend_bearing_rel,\
friend_heading_rel,friend_speed,friend_attacking,crossed,shadow,shadow_centre_rel,shadow_half";

/// Traces the decisions of every proposal reversal a [`BlockingMeter`] counts.
#[derive(Debug, Clone, Default)]
pub struct ReversalTracer {
    /// The last three observed ticks, oldest first.
    snaps: VecDeque<(u32, BTreeMap<EntityId, UnitSnap>)>,
    /// The longest step each unit has taken, world units: its top speed as observed.
    top_step: BTreeMap<EntityId, f64>,
    /// Meter events already traced.
    traced: usize,
    rows: Vec<DecisionRow>,
}

impl ReversalTracer {
    /// A tracer that has seen nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the tick `world` has just stepped and traces the reversals `meter` counted on it.
    /// Call once after every `SimWorld::step`, after `meter.observe(world)`.
    pub fn observe(&mut self, world: &SimWorld, meter: &BlockingMeter) {
        let snap = snapshot(world);
        for (&id, unit) in &snap {
            let step = unit.velocity.0.hypot(unit.velocity.1);
            let top = self.top_step.entry(id).or_default();
            *top = top.max(step);
        }
        if self.snaps.len() == 3 {
            self.snaps.pop_front();
        }
        self.snaps.push_back((world.current_tick, snap));
        let events = meter.reversal_events();
        for event in events.get(self.traced..).unwrap_or_default() {
            if event.proposal && event.tick == world.current_tick {
                self.trace_event(event.tick, event.entity, event.class);
            }
        }
        self.traced = events.len();
    }

    fn trace_event(&mut self, tick: u32, unit: EntityId, class: ReversalClass) {
        if self.snaps.len() < 3 {
            return;
        }
        for later in [1, 2] {
            let (Some((_, start)), Some((decision_tick, end))) =
                (self.snaps.get(later - 1), self.snaps.get(later))
            else {
                continue;
            };
            let top = self.top_step.get(&unit).copied().unwrap_or(0.0);
            let rows = decision_rows(start, end, unit, top);
            self.rows.extend(rows.into_iter().map(|row| DecisionRow {
                event_tick: tick,
                class,
                decision_tick: *decision_tick,
                ..row
            }));
        }
    }

    /// Every traced row, in trace order.
    #[must_use]
    pub fn rows(&self) -> &[DecisionRow] {
        &self.rows
    }

    /// The rows as CSV, with [`REVERSALS_CSV_HEADER`].
    #[must_use]
    pub fn csv(&self) -> String {
        let mut text = format!("{REVERSALS_CSV_HEADER}\n");
        for row in &self.rows {
            let angle = |value: Option<f64>| value.map_or_else(String::new, |v| format!("{v:.1}"));
            // Writing to a `String` cannot fail.
            let _ = writeln!(
                text,
                "{},{},{},{},{},{},{},{},{},{},{:.4},{}",
                row.event_tick,
                row.unit.0,
                row.class.label(),
                row.decision_tick,
                row.side_in,
                row.side_out,
                row.free(),
                angle(row.desired),
                angle(row.chosen),
                angle(row.turn()),
                row.step,
                row.friend,
            );
        }
        text
    }
}

/// Every living mobile unit of `world`, as observed after its tick.
fn snapshot(world: &SimWorld) -> BTreeMap<EntityId, UnitSnap> {
    let mut snap = BTreeMap::new();
    for (&id, entity) in &world.entities {
        if !entity.is_alive() || entity.is_immobile || entity.is_loaded_in_transport() {
            continue;
        }
        let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
            continue;
        };
        let point = |p: sim_types::SimVec2| (to_f64(p.x), to_f64(p.y));
        let velocity = point(entity.velocity);
        snap.insert(
            id,
            UnitSnap {
                owner: entity.owner.0,
                radius: to_f64(arch.collision_radius),
                position: point(entity.position),
                velocity,
                proposed: world.proposed_step(id).map(point),
                side_pref: entity.movement.side_pref,
                goal: entity
                    .current_funnel_waypoints
                    .first()
                    .copied()
                    .or(entity.task.goal)
                    .or_else(|| {
                        entity
                            .current_target
                            .and_then(|target| world.entities.get(&target))
                            .map(|target| target.position)
                    })
                    .map(point),
                attacking: entity.current_target.is_some()
                    && velocity.0.hypot(velocity.1) <= REVERSAL_MIN_STEP,
            },
        );
    }
    snap
}

/// The rows of the decision of `unit` that started from `start` and ended in `end`: one per
/// friend within reach (nearest first, at most [`FRIENDS_PER_DECISION`]), or one with empty
/// friend cells. `top` is the unit's observed top speed.
fn decision_rows(
    start: &BTreeMap<EntityId, UnitSnap>,
    end: &BTreeMap<EntityId, UnitSnap>,
    unit: EntityId,
    top: f64,
) -> Vec<DecisionRow> {
    let (Some(before), Some(after)) = (start.get(&unit), end.get(&unit)) else {
        return Vec::new();
    };
    let desired = before
        .goal
        .map(|goal| bearing_deg(sub(goal, before.position)))
        .filter(|_| before.goal != Some(before.position));
    let chosen_step = after.proposed.unwrap_or(after.velocity);
    let template = DecisionRow {
        event_tick: 0,
        unit,
        class: ReversalClass::OtherProposal,
        decision_tick: 0,
        side_in: before.side_pref,
        side_out: after.side_pref,
        desired,
        chosen: (chosen_step.0.hypot(chosen_step.1) > 0.0).then(|| bearing_deg(chosen_step)),
        step: chosen_step.0.hypot(chosen_step.1),
        friend: ",,,,,,,,,".into(),
    };
    let line = desired.map_or(chosen_step, |d| {
        (d.to_radians().cos(), d.to_radians().sin())
    });
    let mut friends: Vec<(f64, String)> = start
        .iter()
        .filter(|&(&id, friend)| id != unit && friend.owner == before.owner)
        .filter_map(|(&id, friend)| {
            let offset = sub(friend.position, before.position);
            let gap = offset.0.hypot(offset.1) - friend.radius - before.radius;
            (gap <= CROSSING_REACH).then(|| {
                let crossed = end.get(&id).is_some_and(|friend_end| {
                    crosses_line(
                        UnitTrack {
                            before: before.position,
                            now: after.position,
                            line,
                        },
                        FriendTrack {
                            before: friend.position,
                            now: friend_end.position,
                            step: friend_end.velocity,
                            edge_gap: gap,
                        },
                    )
                });
                (
                    gap,
                    friend_cells(id, friend, before, gap, desired, top, crossed),
                )
            })
        })
        .collect();
    friends.sort_by(|a, b| a.0.total_cmp(&b.0));
    if friends.is_empty() {
        return vec![template];
    }
    friends
        .into_iter()
        .take(FRIENDS_PER_DECISION)
        .map(|(_, cells)| DecisionRow {
            friend: cells,
            ..template.clone()
        })
        .collect()
}

/// The friend columns of one row.
fn friend_cells(
    id: EntityId,
    friend: &UnitSnap,
    unit: &UnitSnap,
    gap: f64,
    desired: Option<f64>,
    top: f64,
    crossed: bool,
) -> String {
    let offset = sub(friend.position, unit.position);
    let speed = friend.velocity.0.hypot(friend.velocity.1);
    let rel = |angle: f64| desired.map_or(angle, |d| relative_deg(angle, d));
    let heading = if speed > REVERSAL_MIN_STEP {
        format!("{:.1}", rel(bearing_deg(friend.velocity)))
    } else {
        String::new()
    };
    let shadow = desired.map_or(ShadowKind::None, |d| {
        horizon_shadow(ShadowInput {
            offset,
            velocity: friend.velocity,
            desired: d,
            radius_sum: friend.radius + unit.radius,
            top_speed: top,
        })
    });
    format!(
        "{},{gap:.3},{:.1},{heading},{speed:.4},{},{crossed},{}",
        id.0,
        rel(bearing_deg(offset)),
        friend.attacking,
        shadow.cells(),
    )
}

fn sub(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 - b.0, a.1 - b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(offset: (f64, f64), velocity: (f64, f64)) -> ShadowInput {
        ShadowInput {
            offset,
            velocity,
            desired: 0.0,
            radius_sum: 0.75,
            top_speed: 0.3,
        }
    }

    #[test]
    fn angles_wrap_into_a_half_open_turn() {
        assert!((relative_deg(10.0, 350.0) - 20.0).abs() < 1e-9);
        assert!((relative_deg(-170.0, 170.0) - 20.0).abs() < 1e-9);
        assert!((relative_deg(180.0, 0.0) + 180.0).abs() < 1e-9);
        assert!((bearing_deg((0.0, 1.0)) - 90.0).abs() < 1e-9);
    }

    /// The decay matches `concave::decay_side_pref` (4/5, truncating toward zero).
    #[test]
    fn side_preference_decays_by_four_fifths_toward_zero() {
        assert_eq!(decay_side_pref(1_024), 819);
        assert_eq!(decay_side_pref(-512), -409);
        assert_eq!(decay_side_pref(3), 2);
        assert_eq!(decay_side_pref(0), 0);
    }

    /// A friend crossing right to left one radius sum ahead casts a rotary shadow shifted
    /// counter-clockwise of its bearing; one walking the same way, or behind the cone, none; a
    /// slow one is left to the slow-peer rule.
    #[test]
    fn crossing_friends_cast_rotary_shadows_inside_the_cone_only() -> Result<(), String> {
        let ShadowKind::Rotary { centre, half } = horizon_shadow(input((1.0, 0.0), (0.0, 0.3)))
        else {
            return Err("a crossing friend straight ahead casts a rotary shadow".into());
        };
        let raw = (0.755_f64 * 0.85).asin().to_degrees();
        assert!((centre - 0.35 * raw).abs() < 1e-9, "{centre}");
        assert!((half - 0.75 * raw).abs() < 1e-9, "{half}");
        assert_eq!(
            horizon_shadow(input((1.0, 0.0), (0.3, 0.0))),
            ShadowKind::None
        );
        assert_eq!(
            horizon_shadow(input((1.0, 2.0), (0.0, 0.3))),
            ShadowKind::None
        );
        assert_eq!(
            horizon_shadow(input((3.0, 0.0), (0.0, 0.3))),
            ShadowKind::None
        );
        assert_eq!(
            horizon_shadow(input((1.0, 0.0), (0.0, 0.05))),
            ShadowKind::Slow
        );
        Ok(())
    }

    fn snap(owner: u8, position: (f64, f64), velocity: (f64, f64), side: i16) -> UnitSnap {
        UnitSnap {
            owner,
            radius: 0.375,
            position,
            velocity,
            proposed: Some(velocity),
            side_pref: side,
            goal: Some((10.0, 0.0)),
            attacking: false,
        }
    }

    /// A decision's row carries both preferences, the turn off the desired bearing and the
    /// nearest friends, with the one that crossed the unit's line marked; enemies are not rows.
    #[test]
    fn decision_rows_read_preference_turn_and_the_crossing_friend() {
        let unit = EntityId(1);
        let start = BTreeMap::from([
            (unit, snap(1, (0.0, 0.0), (0.3, 0.0), 0)),
            (EntityId(2), snap(1, (1.0, -0.2), (0.0, 0.3), 0)),
            (EntityId(3), snap(2, (0.5, 0.0), (0.0, 0.0), 0)),
        ]);
        let end = BTreeMap::from([
            (unit, snap(1, (0.0, -0.2), (0.0, -0.2), -512)),
            (EntityId(2), snap(1, (1.0, 0.1), (0.0, 0.3), 0)),
        ]);
        let rows = decision_rows(&start, &end, unit, 0.3);
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = rows.first().expect("invariant: one row asserted above");
        assert_eq!((row.side_in, row.side_out), (0, -512));
        assert!(!row.free());
        assert!((row.turn().unwrap_or_default() + 90.0).abs() < 1e-9);
        assert!(row.friend.starts_with("2,"), "{}", row.friend);
        assert!(row.friend.contains(",true,rotary,"), "{}", row.friend);
        assert_eq!(decision_rows(&start, &end, EntityId(9), 0.3), Vec::new());
    }
}
