//! The first-difference trace: two plays of one script in lockstep, and where they part.
//!
//! # Responsibility
//! [`first_difference`] steps two plays of the same script (a golden replay fixture, a matrix
//! battle) side by side, one tick at a time, and records both worlds' full-state checksum after
//! every tick. On the first tick whose checksums differ it captures, for every entity of either
//! world, the state a reader needs to say which layer decided the difference: life, position,
//! velocity, the front order and the current target ([`EntityState`]). The result,
//! Because a pipeline may hash state of its own (the clean-room memory is hashed from the first
//! tick), the checksums of two pipelines can part long before any unit moves differently; the
//! trace therefore also records the first tick on which the captured, visible state differs
//! ([`FirstDifference::first_visible`]) and lists the entities there. The result,
//! [`FirstDifference`], renders as Markdown ([`FirstDifference::markdown`]) and as a per-tick
//! checksum CSV ([`FirstDifference::checksums_csv`]).
//!
//! # How it fits
//! Plan `2026-12-20-cleanroom-movement` Amendment 24 (b) B-6 step 2 and (c) F2 / F3: the switch
//! of the default pipeline from `Horizon` to `Cleanroom` re-records every golden replay once, and
//! each moved fixture must state its first differing tick, the entities that differ there and the
//! layer that decided it. The same trace serves a matrix battle whose winner flips between the two
//! asset arms. The harness's permutation mode ([`crate::harness::permutation`]) compares positions
//! only, on harness scenes, and cannot replay a fixture script, so it does not serve here (the
//! decision Amendment 24 (b) B-6 leaves to WP-C8b). A play is anything that implements
//! [`Lockstep`]: [`crate::matchup::BattleRun`] here, the golden fixture script in
//! `crates/sim_core/tests/golden_replay_tests.rs`.
//!
//! # Invariants
//! - The trace only reads the worlds; tracing two plays does not change either outcome.
//! - Checksums are compared after every tick both plays stepped; once one play has finished, the
//!   other's remaining ticks are recorded with an empty partner, and a play that ends sooner is a
//!   difference at the first tick only one of them stepped.
//! - The entities listed are those whose captured state differs on the first tick any does, in id
//!   order. The first visible difference is never before the first checksum difference, since
//!   every captured field is hashed.

use sim_core::SimWorld;
use sim_types::{EntityId, SimVec2};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// A play that can be stepped one tick at a time and read between ticks.
pub trait Lockstep {
    /// The play's world as it stands between ticks.
    fn world(&self) -> &SimWorld;

    /// Steps one tick. Returns `Ok(false)`, stepping nothing, once the play has finished.
    ///
    /// # Errors
    /// A description of why the tick could not be played (a simulation diagnostic, a script that
    /// names something the world lacks).
    fn advance(&mut self) -> Result<bool, String>;
}

impl Lockstep for crate::matchup::BattleRun {
    fn world(&self) -> &SimWorld {
        &self.world
    }

    fn advance(&mut self) -> Result<bool, String> {
        if self.is_finished() {
            return Ok(false);
        }
        let diagnostics = self.step();
        if diagnostics.is_empty() {
            Ok(true)
        } else {
            Err(format!(
                "tick {}: diagnostics {diagnostics:?}",
                self.ticks_played()
            ))
        }
    }
}

/// Which of the two plays failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The first play (by convention the retiring pipeline, `Horizon`).
    Left,
    /// The second play (by convention the new default, `Cleanroom`).
    Right,
}

/// Why a lockstep trace stopped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FirstDifferenceError {
    /// One play could not step a tick.
    #[error("the {side:?} play failed after {ticks} ticks: {reason}")]
    Step {
        /// The play that failed.
        side: Side,
        /// Ticks both plays had stepped before the failure.
        ticks: u32,
        /// The play's reason.
        reason: String,
    },
}

/// What the trace captures of one entity: enough to name the layer that moved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityState {
    /// Owning player slot.
    pub owner: u8,
    /// Whether the entity is alive.
    pub alive: bool,
    /// Centre, in world units (fixed point, exact).
    pub position: SimVec2,
    /// Achieved displacement of the last tick, world units per tick (fixed point, exact).
    pub velocity: SimVec2,
    /// The front of the order queue, as its debug text; `None` when the queue is empty.
    pub order: Option<String>,
    /// The current attack target, if any.
    pub target: Option<EntityId>,
}

impl EntityState {
    /// The captured state of `entity`.
    #[must_use]
    pub fn of(entity: &sim_core::Entity) -> Self {
        Self {
            owner: entity.owner.0,
            alive: entity.is_alive(),
            position: entity.position,
            velocity: entity.velocity,
            order: entity.order_queue.front().map(|order| format!("{order:?}")),
            target: entity.current_target,
        }
    }

    /// The names of the fields that differ between `self` and `other`, in declaration order.
    #[must_use]
    pub fn differing_fields(&self, other: &Self) -> Vec<&'static str> {
        [
            ("owner", self.owner != other.owner),
            ("alive", self.alive != other.alive),
            ("position", self.position != other.position),
            ("velocity", self.velocity != other.velocity),
            ("order", self.order != other.order),
            ("target", self.target != other.target),
        ]
        .into_iter()
        .filter(|(_, differs)| *differs)
        .map(|(name, _)| name)
        .collect()
    }
}

/// One entity whose captured state differs at the first differing tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityDifference {
    /// The entity.
    pub id: EntityId,
    /// Its state in the left play; `None` if it does not exist there.
    pub left: Option<EntityState>,
    /// Its state in the right play; `None` if it does not exist there.
    pub right: Option<EntityState>,
    /// The fields that differ; `["exists"]` when the entity exists in one play only.
    pub fields: Vec<&'static str>,
}

/// The result of a lockstep trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstDifference {
    /// Each tick's checksum pair, in play order (tick 1 first); `None` for a play that had
    /// already finished.
    pub checksums: Vec<(Option<u64>, Option<u64>)>,
    /// The first tick (counted from 1) whose checksums differ; `None` if the plays never did.
    pub first_tick: Option<u32>,
    /// The first tick (counted from 1) on which some entity's captured state differs; `None` if
    /// none ever did.
    pub first_visible: Option<u32>,
    /// The entities whose captured state differs at [`Self::first_visible`], in id order.
    pub entities: Vec<EntityDifference>,
}

/// Every entity's captured state in `world`, by id.
fn capture(world: &SimWorld) -> BTreeMap<EntityId, EntityState> {
    world
        .entities
        .iter()
        .map(|(&id, entity)| (id, EntityState::of(entity)))
        .collect()
}

/// The entities whose captured state differs between `left` and `right`, in id order.
#[must_use]
pub fn differences(
    left: &BTreeMap<EntityId, EntityState>,
    right: &BTreeMap<EntityId, EntityState>,
) -> Vec<EntityDifference> {
    let ids: std::collections::BTreeSet<EntityId> =
        left.keys().chain(right.keys()).copied().collect();
    ids.into_iter()
        .filter_map(|id| {
            let (l, r) = (left.get(&id), right.get(&id));
            let fields = match (l, r) {
                (Some(a), Some(b)) => a.differing_fields(b),
                _ => vec!["exists"],
            };
            (!fields.is_empty()).then(|| EntityDifference {
                id,
                left: l.cloned(),
                right: r.cloned(),
                fields,
            })
        })
        .collect()
}

/// Steps `left` and `right` in lockstep until both have finished or `max_ticks` ticks were
/// played, recording both checksums after every tick and the entities that differ on the first
/// tick whose checksums differ.
///
/// # Errors
/// [`FirstDifferenceError::Step`] if either play fails to step a tick.
pub fn first_difference(
    left: &mut dyn Lockstep,
    right: &mut dyn Lockstep,
    max_ticks: u32,
) -> Result<FirstDifference, FirstDifferenceError> {
    let mut result = FirstDifference {
        checksums: Vec::new(),
        first_tick: None,
        first_visible: None,
        entities: Vec::new(),
    };
    let mut ticks = 0;
    while ticks < max_ticks {
        let stepped_left = step(left, Side::Left, ticks)?;
        let stepped_right = step(right, Side::Right, ticks)?;
        if !stepped_left && !stepped_right {
            break;
        }
        ticks += 1;
        let pair = (
            stepped_left.then(|| left.world().last_checksum()),
            stepped_right.then(|| right.world().last_checksum()),
        );
        result.checksums.push(pair);
        if result.first_tick.is_none() && pair.0 != pair.1 {
            result.first_tick = Some(ticks);
        }
        if result.first_tick.is_some() && result.first_visible.is_none() {
            let entities = differences(&capture(left.world()), &capture(right.world()));
            if !entities.is_empty() {
                result.first_visible = Some(ticks);
                result.entities = entities;
            }
        }
    }
    Ok(result)
}

/// Steps `play` once, naming `side` and the ticks played so far in any error.
fn step(play: &mut dyn Lockstep, side: Side, ticks: u32) -> Result<bool, FirstDifferenceError> {
    play.advance().map_err(|reason| FirstDifferenceError::Step {
        side,
        ticks,
        reason,
    })
}

/// A fixed-point vector as exact raw values and approximate world units.
fn vector(v: SimVec2) -> String {
    format!(
        "({:.4}, {:.4}) [raw {}, {}]",
        v.x.to_f32(),
        v.y.to_f32(),
        v.x.raw(),
        v.y.raw()
    )
}

/// One cell of an entity's state for the Markdown table.
fn state_cell(state: Option<&EntityState>) -> String {
    state.map_or_else(
        || "absent".to_owned(),
        |s| {
            format!(
                "p{} {} pos {} vel {} order {} target {}",
                s.owner,
                if s.alive { "alive" } else { "dead" },
                vector(s.position),
                vector(s.velocity),
                s.order.as_deref().unwrap_or("none"),
                s.target
                    .map_or_else(|| "none".to_owned(), |t| t.0.to_string()),
            )
        },
    )
}

impl FirstDifference {
    /// The per-tick checksums as CSV, header `tick,left,right,equal`; a finished play's cell is
    /// empty.
    #[must_use]
    pub fn checksums_csv(&self) -> String {
        let cell = |value: Option<u64>| value.map_or_else(String::new, |v| format!("{v:#018x}"));
        let mut text = String::from("tick,left,right,equal\n");
        for (index, (left, right)) in self.checksums.iter().enumerate() {
            let _ = writeln!(
                text,
                "{},{},{},{}",
                index + 1,
                cell(*left),
                cell(*right),
                left == right
            );
        }
        text
    }

    /// The trace as Markdown under the heading `title`, the plays labelled `left` and `right`.
    /// The sentence naming the deciding layer is the reader's; the report leaves a line for it.
    #[must_use]
    pub fn markdown(&self, title: &str, left: &str, right: &str) -> String {
        let mut text = format!(
            "# {title}\n\nLeft: {left}. Right: {right}. Ticks traced: {}.\n\n",
            self.checksums.len()
        );
        let Some(tick) = self.first_tick else {
            text.push_str("The plays never differ: every checksum is equal.\n");
            return text;
        };
        let differing = self
            .checksums
            .iter()
            .filter(|(left, right)| left != right)
            .count();
        let _ = writeln!(
            text,
            "First differing checksum: tick **{tick}** ({differing} of {} ticks differ).\n",
            self.checksums.len()
        );
        if let Some(visible) = self.first_visible {
            let _ = writeln!(
                text,
                "First visible difference T = **{visible}**{}: {} entities differ in life, \
                 position, velocity, front order or target.\n\n\
                 | Entity | Fields | {left} | {right} |\n|---|---|---|---|",
                if visible > tick {
                    " (state the capture does not show, such as movement memory or weapon \
                     timers, differed first)"
                } else {
                    ""
                },
                self.entities.len()
            );
            for entity in &self.entities {
                let _ = writeln!(
                    text,
                    "| {} | {} | {} | {} |",
                    entity.id.0,
                    entity.fields.join(", "),
                    state_cell(entity.left.as_ref()),
                    state_cell(entity.right.as_ref())
                );
            }
            text.push('\n');
        } else {
            text.push_str(
                "No captured field ever differs: the plays part only in state the capture does \
                 not show.\n\n",
            );
        }
        text.push_str("Deciding layer (reader's sentence): \n");
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{MoverType, PlayerCommand, PlayerId, SimScalar, Tick, TickBundle, UnitOrder};

    /// A scripted play: the catalog's first mobile ground unit ordered at tick 0 to move to
    /// `goal`, played for `ticks` ticks.
    struct Walk {
        world: SimWorld,
        unit: EntityId,
        goal: SimVec2,
        played: u32,
        ticks: u32,
        fail_at: Option<u32>,
    }

    impl Walk {
        fn new(goal: (i32, i32), ticks: u32) -> Result<Self, Box<dyn std::error::Error>> {
            let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
            let mut world = crate::world(map, 1);
            let kind = world
                .catalog
                .archetypes()
                .find(|a| {
                    a.default_locomotion.mover_type == MoverType::Ground
                        && a.default_locomotion.max_speed > SimScalar::ZERO
                })
                .map(|a| a.unit_type_id)
                .ok_or("the shipped catalog has a mobile ground unit")?;
            let unit = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(8, 8))?;
            Ok(Self {
                world,
                unit,
                goal: SimVec2::from_i32(goal.0, goal.1),
                played: 0,
                ticks,
                fail_at: None,
            })
        }
    }

    impl Lockstep for Walk {
        fn world(&self) -> &SimWorld {
            &self.world
        }

        fn advance(&mut self) -> Result<bool, String> {
            if self.played >= self.ticks {
                return Ok(false);
            }
            if self.fail_at == Some(self.played) {
                return Err("scripted failure".into());
            }
            let commands = if self.played == 0 {
                vec![PlayerCommand {
                    player_id: PlayerId(0),
                    entities: vec![self.unit],
                    order: UnitOrder::Move { target: self.goal },
                    queue: false,
                }]
            } else {
                Vec::new()
            };
            self.world.step(&TickBundle {
                tick: Tick(self.played),
                commands,
                state_checksum: None,
            });
            self.played += 1;
            Ok(true)
        }
    }

    #[test]
    fn identical_plays_never_differ() -> Result<(), Box<dyn std::error::Error>> {
        let (mut a, mut b) = (Walk::new((20, 8), 30)?, Walk::new((20, 8), 30)?);
        let result = first_difference(&mut a, &mut b, 1000)?;
        assert_eq!(result.checksums.len(), 30);
        assert_eq!(result.first_tick, None);
        assert_eq!(result.first_visible, None);
        assert_eq!(result.entities, Vec::new());
        assert!(result.markdown("t", "a", "b").contains("never differ"));
        Ok(())
    }

    #[test]
    fn a_different_goal_differs_on_the_first_moving_tick() -> Result<(), Box<dyn std::error::Error>>
    {
        let (mut a, mut b) = (Walk::new((20, 8), 30)?, Walk::new((8, 20), 30)?);
        let result = first_difference(&mut a, &mut b, 1000)?;
        let tick = result.first_tick.ok_or("the plays must differ")?;
        // Every tick before T has equal checksums, and T's differ.
        for (index, (left, right)) in result.checksums.iter().enumerate() {
            let tick_number = u32::try_from(index + 1)?;
            assert_eq!(left == right, tick_number < tick, "tick {tick_number}");
        }
        // The order differs from the first tick, so the walker is listed there with its order.
        assert_eq!(tick, 1);
        assert_eq!(result.first_visible, Some(1));
        assert_eq!(result.entities.len(), 1);
        assert_eq!(result.entities[0].id, a.unit);
        assert!(result.entities[0].fields.contains(&"order"));
        let text = result.markdown("walk", "east", "north");
        assert!(text.contains("checksum: tick **1**"));
        assert!(text.contains("T = **1**: 1 entities"));
        assert!(text.contains("| east | north |"));
        let csv = result.checksums_csv();
        assert!(csv.starts_with("tick,left,right,equal\n1,"));
        assert_eq!(csv.lines().count(), 31);
        Ok(())
    }

    #[test]
    fn a_play_that_ends_sooner_differs_where_only_one_stepped(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (mut a, mut b) = (Walk::new((20, 8), 10)?, Walk::new((20, 8), 12)?);
        let result = first_difference(&mut a, &mut b, 1000)?;
        assert_eq!(result.first_tick, Some(11));
        assert_eq!(result.checksums.len(), 12);
        assert_eq!(result.checksums[10].0, None);
        assert!(result
            .checksums_csv()
            .lines()
            .nth(11)
            .is_some_and(|l| l.ends_with(",false")));
        Ok(())
    }

    #[test]
    fn hashed_state_the_capture_does_not_show_is_reported_apart(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (mut a, mut b) = (Walk::new((20, 8), 20)?, Walk::new((20, 8), 20)?);
        b.world
            .entities
            .get_mut(&b.unit)
            .ok_or("walker")?
            .weapon_cooldown_remaining = 7;
        let result = first_difference(&mut a, &mut b, 1000)?;
        assert_eq!(result.first_tick, Some(1));
        assert_eq!(result.first_visible, None);
        assert!(result
            .markdown("t", "a", "b")
            .contains("No captured field ever differs"));
        Ok(())
    }

    #[test]
    fn the_tick_limit_stops_both_plays() -> Result<(), Box<dyn std::error::Error>> {
        let (mut a, mut b) = (Walk::new((20, 8), 30)?, Walk::new((20, 8), 30)?);
        assert_eq!(first_difference(&mut a, &mut b, 5)?.checksums.len(), 5);
        Ok(())
    }

    #[test]
    fn a_failing_play_names_its_side_and_tick() -> Result<(), Box<dyn std::error::Error>> {
        let (mut a, mut b) = (Walk::new((20, 8), 30)?, Walk::new((20, 8), 30)?);
        b.fail_at = Some(4);
        let error = first_difference(&mut a, &mut b, 100).err();
        assert_eq!(
            error,
            Some(FirstDifferenceError::Step {
                side: Side::Right,
                ticks: 4,
                reason: "scripted failure".into()
            })
        );
        Ok(())
    }

    #[test]
    fn differing_fields_and_absent_entities_are_named() {
        let state = EntityState {
            owner: 0,
            alive: true,
            position: SimVec2::from_i32(1, 1),
            velocity: SimVec2::from_i32(0, 0),
            order: None,
            target: None,
        };
        let moved = EntityState {
            position: SimVec2::from_i32(2, 1),
            target: Some(EntityId(9)),
            ..state.clone()
        };
        assert_eq!(state.differing_fields(&moved), vec!["position", "target"]);
        let left = BTreeMap::from([(EntityId(1), state.clone()), (EntityId(2), state.clone())]);
        let right = BTreeMap::from([(EntityId(1), moved), (EntityId(3), state)]);
        let listed: Vec<(u32, Vec<&str>)> = differences(&left, &right)
            .into_iter()
            .map(|d| (d.id.0, d.fields))
            .collect();
        assert_eq!(
            listed,
            vec![
                (1, vec!["position", "target"]),
                (2, vec!["exists"]),
                (3, vec!["exists"])
            ]
        );
    }
}
