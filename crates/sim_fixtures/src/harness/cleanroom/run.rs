//! Playing a clean-room scene and reporting it as the prototype does.
//!
//! # Responsibility
//! [`run_scene`] plays one [`Scene`] under a run's movement rules: it gives each order and drops
//! each structure after its tick, steps the world until the scene's bound or until its watch says
//! it is done (the prototype's `done()`, checked after every tick, which ends the play one tick
//! later as `run.js` counts it), feeds the CR-§9 meter ([`CleanroomMeter`]) and computes the
//! scene's own columns (the prototype's `check()`). [`summary`] aggregates cases per family as
//! `run.js`'s `summary` does, including what counts as incomplete per family.
//!
//! # How it fits
//! The harness command line ([`crate::harness::cli`]) runs a set ([`super::sets`]) through it and
//! prints the summary lines; evidence `2026-12-20-cleanroom-movement` §2 records them next to the
//! prototype's. A scene's result is a function of the scene and the rules.
//!
//! # Invariants
//! - Tick numbers are the prototype's: the first step is tick 1; `hist` entries of the attacker
//!   counts are 0-based like the prototype's array indices.
//! - A scene whose world cannot be built is an error, never a skipped case.

use super::scenes::{Command, MoverWatch, Scene, Watch, Q_SHIFT};
use super::world::{build_world, place_structure};
use crate::harness::metrics::cleanroom::{
    sample_world, CleanroomMeter, CleanroomRow, Mode, UnitTrack, Walls, TICKS_PER_SECOND,
};
use crate::harness::{HarnessError, RunOptions};
use sim_core::movement::RouteOutcomeKind;
use sim_core::SimWorld;
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder,
};
use std::fmt::Write as _;

/// One played scene.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneResult {
    /// The builder's name.
    pub name: String,
    /// The parameters, as the prototype's JSON.
    pub params: String,
    /// Ticks played.
    pub ticks: u32,
    /// Whether the bound was reached (`timedOut`).
    pub timed_out: bool,
    /// Units in the scene (`units`, every unit, as `run.js` counts them).
    pub units: u32,
    /// The CR-§9 columns.
    pub row: CleanroomRow,
    /// The scene's own columns, `key, value`, in the prototype's order.
    pub checks: Vec<(String, String)>,
    /// `surround`: its targets (the prototype's `m`); 0 for other scenes.
    pub foes: u32,
    /// `surround`: whether its targets can die.
    pub mortal: bool,
}

impl SceneResult {
    /// The number column `key` of [`Self::checks`].
    #[must_use]
    pub fn check(&self, key: &str) -> Option<f64> {
        self.checks
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| v.parse().ok())
    }

    /// The text column `key` of [`Self::checks`].
    #[must_use]
    pub fn text(&self, key: &str) -> Option<&str> {
        self.checks
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The result as `run.js`'s `fmt(run(...))` prints it.
    #[must_use]
    pub fn line(&self) -> String {
        let r = &self.row;
        let mut out = format!(
            "ticks={} timedOut={} rev={} revMax={} flips={} wallTicks={} wallBefore={} \
             wallInside={} stuckTicks={} stillTravel={:.2} stillIdle={:.2} stillAnchored={:.2} \
             stillHold={:.2} maxOv={:.3} ovBig={} enemyOv={:.3} wallPen={:.3} pushedOutAll={}",
            self.ticks,
            self.timed_out,
            r.rev,
            r.rev_max,
            r.flips,
            r.wall,
            r.wall_before,
            r.wall_inside,
            r.stuck,
            r.still_travel,
            r.still_idle,
            r.still_anchored,
            r.still_hold,
            r.max_ov,
            r.ov_big,
            r.enemy_ov,
            r.wall_pen,
            r.pushed_out,
        );
        for (k, v) in &self.checks {
            let _ = write!(out, " {k}={v}");
        }
        let _ = write!(out, " units={}", self.units);
        out
    }
}

/// The watch's running state.
#[derive(Debug, Clone, Default)]
struct State {
    first: u32,
    last: u32,
    hist: Vec<u32>,
    rest: Option<(u32, (f64, f64))>,
    frozen: u32,
    late: f64,
    rev_at_400: u32,
    late_rev: u32,
    half: u32,
    fast_done: u32,
    slow_done: u32,
    passed: Vec<usize>,
    reveal: u32,
    starts: Vec<(f64, f64)>,
    /// `p2_follow` / `p2_patrol`: legs ordered so far.
    legs: usize,
    /// Orders a scene's watch gives during the play, sent with the next tick's commands.
    pending: Vec<(Vec<usize>, Command)>,
    /// The `movers` set's observations.
    movers: MoverState,
}

/// What a `movers` scene observes every tick ([`observe_movers`]).
#[derive(Debug, Clone, Default)]
struct MoverState {
    /// Per unit: the largest x reached, world units.
    max_x: Vec<f64>,
    /// Per unit: the cliff level of its cell after the last tick.
    level: Vec<Option<u8>>,
    /// Level changes of more than one between two ticks, summed over `small_steps`.
    big_steps: u32,
    /// Per unit: whether it was in a cliff jump after the last tick.
    in_jump: Vec<bool>,
    /// Jumps begun, summed over the units.
    jumps: u32,
    /// Landing points that break the landing rules (module `run_scene` docs).
    bad_landings: u32,
    /// Per unit: whether a strafe exit was set after the last tick.
    in_pass: Vec<bool>,
    /// Per unit: strafe passes begun.
    passes: Vec<u32>,
    /// FNV-1a digest of the `digest` units' raw positions, tick by tick.
    digest: u64,
}

/// FNV-1a's offset basis and prime (64 bits).
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// One tick of a `movers` scene's observations (plan Amendment 18 (f)): the largest x of every
/// unit, cliff-level changes of more than one level (`small_steps`), each jump begun and whether
/// its landing keeps the shipped landing rules (a pathable cell on another level, at most the
/// jumper's step away in levels and its span away in distance, inside the map), each strafe pass
/// begun, and the digest of the `digest` units' raw positions.
fn observe_movers(world: &SimWorld, ids: &[EntityId], watch: &MoverWatch, state: &mut MoverState) {
    let n = ids.len();
    if state.max_x.len() != n {
        state.max_x = vec![f64::MIN; n];
        state.level = vec![None; n];
        state.in_jump = vec![false; n];
        state.in_pass = vec![false; n];
        state.passes = vec![0; n];
        state.digest = FNV_OFFSET;
    }
    let level_at = |p: SimVec2| {
        world
            .map
            .world_to_cell(p)
            .ok()
            .and_then(|(x, y)| world.map.cell(x, y).ok())
            .map(|c| c.cliff_level.0)
    };
    for (u, id) in ids.iter().enumerate() {
        let Some(entity) = world.entities.get(id).filter(|e| e.is_alive()) else {
            continue;
        };
        let at = crate::harness::metrics::point(entity.position);
        state.max_x[u] = state.max_x[u].max(at.0);
        let level = level_at(entity.position);
        if watch.small_steps.contains(&u) {
            if let (Some(was), Some(now)) = (state.level[u], level) {
                state.big_steps += u32::from(was.abs_diff(now) > 1);
            }
        }
        state.level[u] = level;
        let jump = entity.cliff_jump;
        if jump.is_some() && !state.in_jump[u] {
            state.jumps += 1;
            state.bad_landings += u32::from(!landing_keeps_the_rules(world, entity, jump));
        }
        state.in_jump[u] = jump.is_some();
        let pass = entity.movement.strafe_exit.is_some();
        if pass && !state.in_pass[u] {
            state.passes[u] += 1;
        }
        state.in_pass[u] = pass;
    }
    for &u in &watch.digest {
        let Some(entity) = ids.get(u).and_then(|id| world.entities.get(id)) else {
            continue;
        };
        for raw in [entity.position.x.raw(), entity.position.y.raw()] {
            for byte in raw.to_le_bytes() {
                state.digest = (state.digest ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
            }
        }
    }
}

/// Whether a jump's landing keeps the shipped landing rules the harness can read from outside
/// the simulation: a pathable cell inside the map, on a level other than the launch's and at most
/// the jumper's step from it, within the jump's span.
fn landing_keeps_the_rules(
    world: &SimWorld,
    entity: &sim_core::Entity,
    jump: Option<sim_core::movement::cliff_jump::CliffJump>,
) -> bool {
    let Some(jump) = jump else {
        return false;
    };
    let Some(traversal) = world
        .catalog
        .get(entity.unit_type_id)
        .ok()
        .and_then(|a| a.capabilities.cliff_traversal)
    else {
        return false;
    };
    let Some(spec) = traversal.jump else {
        return false;
    };
    let cell = |p: SimVec2| {
        world
            .map
            .world_to_cell(p)
            .ok()
            .and_then(|(x, y)| world.map.cell(x, y).ok())
    };
    let (Some(from), Some(to)) = (cell(jump.launch), cell(jump.land)) else {
        return false;
    };
    let rise = from.cliff_level.0.abs_diff(to.cliff_level.0);
    to.flags.contains(sim_map::CellFlags::GROUND_PATHABLE)
        && (1..=traversal.max_level_step).contains(&rise)
        && (jump.land - jump.launch).length() <= spec.max_span
}

/// One tick of `world`'s positions of scene units.
struct View<'a> {
    world: &'a SimWorld,
    ids: &'a [EntityId],
    meter: &'a CleanroomMeter,
}

impl View<'_> {
    fn pos(&self, u: usize) -> (f64, f64) {
        self.meter.track(u).map_or((0.0, 0.0), |t| t.position)
    }
    fn alive(&self, u: usize) -> bool {
        self.ids
            .get(u)
            .and_then(|id| self.world.entities.get(id))
            .is_some_and(sim_core::Entity::is_alive)
    }
    fn mode(&self, u: usize) -> Mode {
        self.meter
            .track(u)
            .and_then(|t| t.mode)
            .unwrap_or(Mode::Idle)
    }
    fn moving(&self, u: usize) -> bool {
        self.alive(u) && self.mode(u) == Mode::Move
    }
    fn arrived(&self, u: usize) -> bool {
        self.meter.track(u).is_some_and(UnitTrack::arrived)
    }
    fn speed(&self, u: usize) -> f64 {
        self.meter.track(u).map_or(0.0, UnitTrack::speed)
    }
    fn travel(&self, u: usize) -> f64 {
        self.meter.track(u).map_or(0.0, |t| t.travel)
    }
    fn rev(&self, u: usize) -> u32 {
        self.meter.track(u).map_or(0, |t| t.rev)
    }
    fn all_idle(&self, us: &[usize]) -> bool {
        us.iter().all(|&u| !self.moving(u))
    }
    /// Whether `u` follows and rests by its target (the follow order's rest anchor is set).
    fn resting(&self, u: usize) -> bool {
        self.ids
            .get(u)
            .and_then(|id| self.world.entities.get(id))
            .is_some_and(|e| {
                matches!(e.order_queue.front(), Some(UnitOrder::Follow { .. }))
                    && e.movement.follow_rest.is_some()
            })
    }
}

/// How many of `us` satisfy `f`.
fn count(us: &[usize], f: impl Fn(usize) -> bool) -> u32 {
    u32::try_from(us.iter().filter(|&&u| f(u)).count()).unwrap_or(u32::MAX)
}

/// `done()` of the scenes whose watch gives orders during the play (`p2_follow`, `p2_patrol`):
/// the next leg is queued in `state.pending` once the previous one has ended.
fn scripted_done(watch: &Watch, view: &View<'_>, state: &mut State) -> bool {
    match watch {
        Watch::Follow {
            lead,
            followers,
            legs,
        } => {
            let last = legs.len().saturating_sub(1);
            if !view.moving(*lead) && state.legs < last {
                state.legs += 1;
                if let Some(&to) = legs.get(state.legs) {
                    state.pending.push((vec![*lead], Command::Move { to }));
                }
                return false;
            }
            state.legs == last && !view.moving(*lead) && followers.iter().all(|&u| view.resting(u))
        }
        Watch::Patrol { units, ends, legs } => {
            if view.all_idle(units) {
                state.legs += 1;
                if state.legs < *legs {
                    let to = ends[state.legs % 2];
                    state.pending.push((units.clone(), Command::Move { to }));
                }
            }
            state.legs >= *legs
        }
        _ => false,
    }
}

/// The prototype's `done()` after `tick`: updates `state` and says whether the scene is done.
fn done(scene: &Scene, tick: u32, view: &View<'_>, state: &mut State) -> bool {
    match &scene.watch {
        Watch::Blocked { unit, attack, .. } => {
            if *attack {
                view.mode(*unit) == Mode::Attack
            } else {
                view.arrived(*unit)
            }
        }
        Watch::Through { units, exit_x, .. } => {
            let c = count(units, |u| view.pos(u).0 > *exit_x);
            if c > 0 && state.first == 0 {
                state.first = tick;
            }
            if c as usize == units.len() && state.last == 0 {
                state.last = tick;
            }
            view.all_idle(units)
        }
        Watch::Surround {
            units,
            foes,
            mortal,
        } => {
            state
                .hist
                .push(count(units, |u| view.mode(u) == Mode::Attack));
            *mortal && foes.iter().all(|&f| !view.alive(f))
        }
        Watch::Chase { units, .. } => {
            state
                .hist
                .push(count(units, |u| view.mode(u) == Mode::Attack));
            false
        }
        Watch::Firing { .. } => false,
        Watch::Arrive {
            units, idle_after, ..
        } => tick > *idle_after && view.all_idle(units),
        Watch::Unreach { unit, .. } => {
            if view.mode(*unit) == Mode::Move {
                state.rest = None;
            } else if state.rest.is_none() {
                state.rest = Some((tick, view.pos(*unit)));
            }
            false
        }
        Watch::Fog { units, .. } => {
            state.frozen += count(units, |u| view.moving(u) && view.speed(u) < 0.3);
            view.all_idle(units)
        }
        Watch::Pocket { unit, .. } => view.arrived(*unit),
        Watch::Plug { units } => {
            if tick == 400 {
                state.rev_at_400 = units.iter().map(|&u| view.rev(u)).sum();
            }
            if tick > 400 {
                state.late += units
                    .iter()
                    .map(|&u| view.speed(u) / TICKS_PER_SECOND)
                    .sum::<f64>();
            }
            if tick == 900 {
                let total: u32 = units.iter().map(|&u| view.rev(u)).sum();
                state.late_rev = total - state.rev_at_400;
            }
            false
        }
        Watch::Sleeper { units, .. } | Watch::RockGoal { units } => view.all_idle(units),
        Watch::Mixed { small, big } => view.all_idle(small) && view.all_idle(big),
        Watch::Follow { .. } | Watch::Patrol { .. } => scripted_done(&scene.watch, view, state),
        Watch::Movers(watch) => match watch.until {
            Some(until) => tick >= until,
            None => view.all_idle(&watch.units),
        },
        Watch::HoldChoke { units, .. } => {
            let c = count(units, |u| view.pos(u).0 > 34.0);
            if state.half == 0 && c as usize * 2 >= units.len() {
                state.half = tick;
            }
            units.iter().all(|&u| view.arrived(u))
        }
        Watch::Overtake { slow, fast, push } => {
            if state.fast_done == 0 && fast.iter().all(|&u| view.arrived(u)) {
                state.fast_done = tick;
            }
            if state.slow_done == 0 && slow.iter().all(|&u| view.arrived(u)) {
                state.slow_done = tick;
            }
            if *push {
                let lead = slow.iter().map(|&u| view.pos(u).0).fold(f64::MIN, f64::max);
                for &u in fast {
                    if !state.passed.contains(&u) && view.pos(u).0 > lead + 0.5 && lead < 60.0 {
                        state.passed.push(u);
                    }
                }
            }
            view.all_idle(slow) && view.all_idle(fast)
        }
    }
}

fn ratio(a: u32, b: usize) -> String {
    format!("{a}/{b}")
}

fn round_to(value: f64, digits: i32) -> String {
    let scale = 10_f64.powi(digits);
    let rounded = (value * scale).round() / scale;
    format!("{rounded}")
}

/// The prototype's `check()`: the scene's own columns.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per prototype scene; kept together so each matches its `check()`"
)]
fn checks(scene: &Scene, view: &View<'_>, state: &State) -> Vec<(String, String)> {
    let mut out: Vec<(&str, String)> = Vec::new();
    let dist = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
    let start = |u: usize| state.starts.get(u).copied().unwrap_or((0.0, 0.0));
    match &scene.watch {
        Watch::Blocked {
            unit,
            posts,
            direct,
            ..
        } => {
            out.push(("detour", round_to(view.travel(*unit) / direct, 3)));
            let moved: f64 = posts.iter().map(|&p| view.travel(p)).sum();
            out.push(("postsMoved", round_to(moved, 3)));
        }
        Watch::Through {
            units,
            exit_x,
            flow,
        } => {
            let n = units.len();
            out.push((
                "through",
                ratio(count(units, |u| view.pos(u).0 > *exit_x), n),
            ));
            if *flow {
                let f = if state.last > 0 {
                    #[expect(clippy::cast_precision_loss, reason = "small counts")]
                    let k =
                        (n as f64 - 1.0) / (f64::from(state.last - state.first) / TICKS_PER_SECOND);
                    round_to(k, 2)
                } else {
                    "0".to_owned()
                };
                out.push(("flow", f));
                out.push(("passT", state.last.to_string()));
            }
        }
        Watch::Surround { units, foes, .. } => {
            let fin = state.hist.last().copied().unwrap_or(0);
            let peak = state.hist.iter().copied().max().unwrap_or(0);
            let t90 = state
                .hist
                .iter()
                .position(|&a| f64::from(a) >= 0.9 * f64::from(peak));
            let first = state.hist.iter().position(|&a| a > 0);
            let idx = |p: Option<usize>| p.map_or(-1, |v| i64::try_from(v).unwrap_or(-1));
            out.push(("attacking", fin.to_string()));
            out.push(("peak", peak.to_string()));
            out.push(("t90", idx(t90).to_string()));
            out.push(("firstContact", idx(first).to_string()));
            #[expect(clippy::cast_precision_loss, reason = "tick indices are small")]
            let fill = (idx(t90) - idx(first)) as f64 / TICKS_PER_SECOND;
            out.push(("fillSecs", round_to(fill, 1)));
            out.push(("stillMoving", count(units, |u| view.moving(u)).to_string()));
            out.push((
                "waiting",
                count(units, |u| view.alive(u) && view.mode(u) == Mode::Idle).to_string(),
            ));
            out.push(("dead", count(foes, |f| !view.alive(f)).to_string()));
        }
        Watch::Firing { units, holder } => {
            out.push((
                "attacking",
                ratio(count(units, |u| view.mode(u) == Mode::Attack), units.len()),
            ));
            let pushed: u32 = units
                .iter()
                .filter_map(|&u| view.meter.track(u))
                .map(|t| t.pushed_out)
                .sum();
            out.push(("pushedOut", pushed.to_string()));
            out.push((
                "holdMoved",
                round_to(dist(view.pos(*holder), start(*holder)), 4),
            ));
            out.push(("stillMoving", count(units, |u| view.moving(u)).to_string()));
        }
        Watch::Arrive { units, cross, .. } => {
            out.push((
                "arrived",
                ratio(count(units, |u| view.arrived(u)), units.len()),
            ));
            if let Some((straight, free_run)) = cross {
                out.push(("freeRunTicks", free_run.to_string()));
                #[expect(clippy::cast_precision_loss, reason = "small counts")]
                let mean = units.iter().map(|&u| view.travel(u)).sum::<f64>() / units.len() as f64;
                out.push(("meanPathRatio", round_to(mean / straight, 3)));
            }
        }
        Watch::Unreach { unit, target } => {
            let mode = match view.mode(*unit) {
                Mode::Move => "move",
                Mode::Attack => "attack",
                Mode::Hold => "hold",
                Mode::Wait => "wait",
                Mode::Idle => "idle",
            };
            out.push(("mode", mode.to_owned()));
            let (rested, at) = state.rest.unwrap_or((0, view.pos(*unit)));
            out.push(("restedAt", rested.to_string()));
            out.push((
                "distToTarget",
                round_to(dist(view.pos(*unit), view.pos(*target)), 2),
            ));
            out.push(("bestPossible", round_to(45.0 - 34.0 + 0.375, 2)));
            out.push(("driftAfterRest", round_to(dist(view.pos(*unit), at), 4)));
        }
        Watch::Fog { units, reveal } => {
            out.push((
                "arrived",
                ratio(count(units, |u| view.arrived(u)), units.len()),
            ));
            if *reveal {
                out.push(("revealTick", state.reveal.to_string()));
            }
            out.push(("frozenTicks", state.frozen.to_string()));
        }
        Watch::Pocket { unit, holders } => {
            out.push(("arrived", view.arrived(*unit).to_string()));
            out.push(("detour", round_to(view.travel(*unit) / 32.0, 2)));
            let moved: f64 = holders.iter().map(|&h| dist(view.pos(h), start(h))).sum();
            out.push(("holdMoved", round_to(moved, 3)));
        }
        Watch::Plug { units } => {
            out.push(("passed", count(units, |u| view.pos(u).0 > 30.0).to_string()));
            out.push(("travelAfter16s", round_to(state.late, 2)));
            out.push(("revAfter16s", state.late_rev.to_string()));
            out.push((
                "waiting",
                ratio(count(units, |u| !view.moving(u)), units.len()),
            ));
        }
        Watch::Sleeper { units, sleepers } => {
            out.push((
                "arrived",
                ratio(count(units, |u| view.arrived(u)), units.len()),
            ));
            let out_n = count(sleepers, |s| view.pos(s).0 > 32.0 || view.pos(s).0 < 18.0);
            out.push(("sleepersOut", ratio(out_n, sleepers.len())));
        }
        Watch::Chase { foes, .. } => {
            let tail: Vec<u32> = state.hist.iter().rev().take(250).copied().collect();
            out.push((
                "attackingAvgLast10s",
                round_to(f64::from(tail.iter().sum::<u32>()) / 250.0, 1),
            ));
            let progress = foes.first().map_or(0.0, |&f| view.pos(f).0 - 30.0);
            out.push(("foeProgress", round_to(progress, 1)));
        }
        Watch::Follow {
            lead,
            followers,
            legs,
        } => {
            out.push(("legs", format!("{}/{}", state.legs + 1, legs.len())));
            out.push((
                "resting",
                ratio(count(followers, |u| view.resting(u)), followers.len()),
            ));
            let farthest = followers
                .iter()
                .map(|&u| dist(view.pos(u), view.pos(*lead)))
                .fold(0.0, f64::max);
            out.push(("farthest", round_to(farthest, 2)));
        }
        Watch::Patrol { legs, .. } => {
            out.push(("legs", format!("{}/{legs}", state.legs.min(*legs))));
        }
        Watch::Movers(watch) => {
            for (k, v) in mover_checks(watch, view, state) {
                out.push((k, v));
            }
        }
        Watch::Mixed { small, big } => {
            out.push((
                "small",
                ratio(count(small, |u| view.arrived(u)), small.len()),
            ));
            out.push(("big", ratio(count(big, |u| view.arrived(u)), big.len())));
            out.push((
                "bigWentAround",
                // The way through the gap to a place at the goal is 30 to 37 long, the way
                // round the wall's end 39 to 45; a big body's place may lie up to 6 short of
                // the goal, on the side it comes from.
                count(big, |u| view.travel(u) > 38.0).to_string(),
            ));
        }
        Watch::HoldChoke { units, holder } => {
            out.push((
                "arrived",
                ratio(count(units, |u| view.arrived(u)), units.len()),
            ));
            out.push(("halfThroughTick", state.half.to_string()));
            out.push((
                "holdMoved",
                round_to(dist(view.pos(*holder), start(*holder)), 4),
            ));
        }
        Watch::RockGoal { units } => {
            out.push((
                "settled",
                ratio(count(units, |u| !view.moving(u)), units.len()),
            ));
            #[expect(clippy::cast_precision_loss, reason = "small counts")]
            let mean = units
                .iter()
                .map(|&u| (36.0 - view.pos(u).0).max(0.0))
                .sum::<f64>()
                / units.len() as f64;
            out.push(("meanDistToRock", round_to(mean, 2)));
        }
        Watch::Overtake { slow, fast, push } => {
            let all: Vec<usize> = slow.iter().chain(fast).copied().collect();
            out.push((
                "arrived",
                ratio(count(&all, |u| view.arrived(u)), all.len()),
            ));
            if *push {
                out.push((
                    "fastPassedInsideCorridor",
                    ratio(u32::try_from(state.passed.len()).unwrap_or(0), fast.len()),
                ));
            }
            out.push(("fastDoneTick", state.fast_done.to_string()));
            let free = super::scenes::js_round(67.0 / 4.13 * 25.0);
            out.push((
                if *push {
                    "fastFreeRunTicks"
                } else {
                    "freeRunTicks"
                },
                free.to_string(),
            ));
            if *push {
                out.push(("slowDoneTick", state.slow_done.to_string()));
                out.push((
                    "slowFreeRunTicks",
                    super::scenes::js_round(54.0 / 2.25 * 25.0).to_string(),
                ));
            }
        }
    }
    out.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// The `movers` scene's own columns: arrivals, the worst path ratio, ramp use, level changes of
/// more than one, jumps and bad landings, the fewest strafe passes, and the position digest.
fn mover_checks(watch: &MoverWatch, view: &View<'_>, state: &State) -> Vec<(&'static str, String)> {
    let m = &state.movers;
    let start = |u: usize| state.starts.get(u).copied().unwrap_or((0.0, 0.0));
    let mut out = vec![(
        "arrived",
        ratio(count(&watch.units, |u| view.arrived(u)), watch.units.len()),
    )];
    if !watch.path.is_empty() {
        let worst = watch
            .path
            .iter()
            .map(|&u| {
                let (a, b) = (start(u), view.pos(u));
                view.travel(u) / (a.0 - b.0).hypot(a.1 - b.1).max(1e-9)
            })
            .fold(0.0, f64::max);
        out.push(("pathMax", round_to(worst, 3)));
    }
    if let Some((units, x)) = &watch.ramp {
        let took = count(units, |u| m.max_x.get(u).is_some_and(|&mx| mx >= *x));
        out.push(("rampTaken", ratio(took, units.len())));
    }
    if !watch.small_steps.is_empty() {
        out.push(("bigSteps", m.big_steps.to_string()));
    }
    out.push(("jumps", m.jumps.to_string()));
    out.push(("badLandings", m.bad_landings.to_string()));
    if watch.until.is_some() {
        let fewest = watch
            .units
            .iter()
            .map(|&u| m.passes.get(u).copied().unwrap_or(0))
            .min()
            .unwrap_or(0);
        out.push(("passesMin", fewest.to_string()));
    }
    if !watch.digest.is_empty() {
        out.push(("groundDigest", format!("{:016x}", m.digest)));
    }
    out
}

/// A point of 1/4096 world units as a world vector.
fn vector(at: (i64, i64)) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_raw(at.0 << Q_SHIFT),
        SimScalar::from_raw(at.1 << Q_SHIFT),
    )
}

/// The commands of `scene`'s orders given after `tick`.
fn commands_after(scene: &Scene, ids: &[EntityId], tick: u32) -> Vec<PlayerCommand> {
    scene
        .orders
        .iter()
        .filter(|o| o.after_tick == tick)
        .filter_map(|o| command_of(scene, ids, &o.units, o.command))
        .collect()
}

/// The player command that gives `command` to the scene units `units` (all of one owner).
fn command_of(
    scene: &Scene,
    ids: &[EntityId],
    units: &[usize],
    command: Command,
) -> Option<PlayerCommand> {
    let first = *units.first()?;
    let order = match command {
        Command::Move { to } => UnitOrder::Move { target: vector(to) },
        Command::AttackMove { to } => UnitOrder::AttackMove { target: vector(to) },
        Command::Attack { target } => UnitOrder::AttackTarget {
            target: *ids.get(target)?,
            origin: AttackOrigin::Explicit,
        },
        Command::Hold => UnitOrder::HoldPosition,
        Command::Follow { target } => UnitOrder::Follow {
            target: *ids.get(target)?,
            kind: sim_types::FollowKind::Move,
        },
    };
    Some(PlayerCommand {
        player_id: PlayerId(scene.units.get(first)?.player),
        entities: units.iter().filter_map(|&u| ids.get(u).copied()).collect(),
        order,
        queue: false,
    })
}

/// Whether player 0 knows any cell of the structure `index` of `scene` (`fog`'s reveal).
fn known_to_player0(world: &SimWorld, scene: &Scene, index: usize) -> bool {
    let Some(structure) = scene.structures.get(index) else {
        return false;
    };
    let Some(known) = world.known_blocked_cells.get(PlayerId(0)) else {
        return false;
    };
    let width = i64::from(world.map.width());
    let r = structure.rect;
    (r.y0 / 4..(r.y1 + 3) / 4).any(|y| {
        (r.x0 / 4..(r.x1 + 3) / 4).any(|x| {
            usize::try_from(y * width + x)
                .ok()
                .and_then(|i| known.get(i))
                .copied()
                .unwrap_or(false)
        })
    })
}

/// Plays `scene` under `options`.
///
/// # Errors
/// Any [`HarnessError`] of building its world or placing a structure.
pub fn run_scene(scene: &Scene, options: &RunOptions) -> Result<SceneResult, HarnessError> {
    let built = build_world(scene, options)?;
    let (mut world, ids, structures) = (built.world, built.ids, built.structures);
    let mut meter = CleanroomMeter::new(ids.len(), &scene.movers, scene.wall_face);
    let mut walls = Walls::of(&world);
    meter.place(&sample_world(&world, &ids, &walls, &[]));
    let mut state = State {
        starts: (0..ids.len())
            .map(|u| meter.track(u).map_or((0.0, 0.0), |t| t.position))
            .collect(),
        ..State::default()
    };
    let mut ticks = 0;
    let mut finished = false;
    while ticks < scene.max_ticks {
        let mut commands = commands_after(scene, &ids, ticks);
        for (units, command) in state.pending.drain(..) {
            commands.extend(command_of(scene, &ids, &units, command));
        }
        for (index, structure) in scene.structures.iter().enumerate() {
            if structure.after_tick == ticks && ticks > 0 {
                if let Some(&entry) = structures.get(index) {
                    place_structure(&mut world, entry)?;
                }
            }
        }
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands,
            state_checksum: None,
        });
        ticks += 1;
        if walls.stale(&world) {
            walls = Walls::of(&world);
        }
        let gave_up: Vec<EntityId> = world
            .route_outcomes()
            .iter()
            .filter(|o| {
                matches!(
                    o.kind,
                    RouteOutcomeKind::NoProgress | RouteOutcomeKind::PursuitAbandoned { .. }
                )
            })
            .map(|o| o.entity)
            .collect();
        // A clean-room failure (an unsupported order or mover, a route error) ends the scene
        // loudly: a scene that measured a unit standing for that reason would be a false number.
        let failure = world.drain_diagnostics().find_map(|d| match d {
            sim_core::SimulationDiagnostic::MovementInvariant {
                source: sim_core::movement::MovementInvariant::Cleanroom(error),
                ..
            } => Some(error),
            _ => None,
        });
        if let Some(error) = failure {
            return Err(HarnessError::World(format!(
                "{} tick {ticks}: {error}",
                scene.name
            )));
        }
        meter.observe_samples(&sample_world(&world, &ids, &walls, &gave_up));
        if let Watch::Movers(watch) = &scene.watch {
            observe_movers(&world, &ids, watch, &mut state.movers);
        }
        if state.reveal == 0 && known_to_player0(&world, scene, 0) {
            state.reveal = ticks;
        }
        let view = View {
            world: &world,
            ids: &ids,
            meter: &meter,
        };
        if done(scene, ticks, &view, &mut state) {
            finished = true;
            break;
        }
    }
    let view = View {
        world: &world,
        ids: &ids,
        meter: &meter,
    };
    let (foes, mortal) = match &scene.watch {
        Watch::Surround { foes, mortal, .. } => (u32::try_from(foes.len()).unwrap_or(0), *mortal),
        _ => (0, false),
    };
    Ok(SceneResult {
        name: scene.name.clone(),
        params: scene.params.to_json(),
        ticks,
        timed_out: !finished && ticks >= scene.max_ticks,
        units: u32::try_from(ids.len()).unwrap_or(u32::MAX),
        row: meter.finish(),
        checks: checks(scene, &view, &state),
        foes,
        mortal,
    })
}

/// One family's aggregate, as `run.js`'s `summary` keeps it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FamilySummary {
    /// Family name.
    pub family: String,
    /// Cases.
    pub cases: u32,
    /// Incomplete cases (per-family rule of `run.js`).
    pub incomplete: u32,
    /// Unit-ticks (`ticks × units`, summed).
    pub unit_ticks: f64,
    /// Summed reversals, worst unit, flips, wall and stall unit-ticks.
    pub rev: u32,
    /// Worst unit's reversals over the cases.
    pub rev_max: u32,
    /// Side flips.
    pub flips: u32,
    /// Wall-contact unit-ticks.
    pub wall: u32,
    /// Of those, before a gap.
    pub wall_before: u32,
    /// Of those, inside a gap.
    pub wall_inside: u32,
    /// Stalled unit-ticks.
    pub stuck: u32,
    /// Largest friendly overlap.
    pub max_ov: f64,
    /// Friendly pair-ticks above 0.2.
    pub ov_big: u32,
    /// Largest enemy overlap.
    pub enemy_ov: f64,
    /// Deepest terrain penetration.
    pub wall_pen: f64,
    /// Scene-reported attackers pushed out of range.
    pub pushed_out: u32,
    /// Scene-reported holder displacement.
    pub hold_moved: f64,
    /// `blocked`: the largest detour of a case (`worstDetour`).
    pub worst_detour: f64,
    /// `blocked`: the largest distance the posts of a case moved, summed over its posts
    /// (`friendsDisplaced`, the maximum of the cases' `postsMoved`; plan Amendment 6 (f)).
    pub friends_displaced: f64,
    /// `choke`: each case's flow, units per second (`flow`), in case order.
    pub flows: Vec<f64>,
    /// `surround`: each case's attackers at the end (`attacking`), in case order.
    pub attackers: Vec<u32>,
    /// `surround`: each case's attacker count after the case's targets are subtracted
    /// (`units − m`), the denominator `run.js` prints after `att=`.
    pub attacker_slots: Vec<u32>,
    /// `surround`: each case's seconds from first contact to 90 % of peak (`fillSecs`).
    pub fills: Vec<f64>,
    /// The incomplete cases, verbatim.
    pub notes: Vec<String>,
}

/// Whether `result` is complete (`run.js`'s `done` map).
#[must_use]
pub fn complete(result: &SceneResult) -> bool {
    match result.name.as_str() {
        "unreach" => {
            result.check("restedAt").is_some_and(|t| t > 0.0)
                && result.check("driftAfterRest") == Some(0.0)
        }
        "firing" => result.check("stillMoving") == Some(0.0),
        "surround" if result.mortal => result.check("dead") == Some(f64::from(result.foes)),
        "surround" => result.check("stillMoving").is_some_and(|v| v <= 2.0),
        _ => !result.timed_out,
    }
}

/// `run.js`'s `summary` lines of `results`.
#[must_use]
pub fn summary(results: &[SceneResult]) -> Vec<FamilySummary> {
    let mut out: Vec<FamilySummary> = Vec::new();
    for r in results {
        let index = out
            .iter()
            .position(|a| a.family == r.name)
            .unwrap_or_else(|| {
                out.push(FamilySummary {
                    family: r.name.clone(),
                    ..FamilySummary::default()
                });
                out.len() - 1
            });
        let a = &mut out[index];
        a.cases += 1;
        a.unit_ticks += f64::from(r.ticks) * f64::from(r.units);
        a.rev += r.row.rev;
        a.rev_max = a.rev_max.max(r.row.rev_max);
        a.flips += r.row.flips;
        a.wall += r.row.wall;
        a.wall_before += r.row.wall_before;
        a.wall_inside += r.row.wall_inside;
        a.stuck += r.row.stuck;
        a.max_ov = a.max_ov.max(r.row.max_ov);
        a.ov_big += r.row.ov_big;
        a.enemy_ov = a.enemy_ov.max(r.row.enemy_ov);
        a.wall_pen = a.wall_pen.max(r.row.wall_pen);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a count"
        )]
        let pushed = r.check("pushedOut").unwrap_or(0.0) as u32;
        a.pushed_out += pushed;
        a.hold_moved += r.check("holdMoved").unwrap_or(0.0);
        if !complete(r) {
            a.incomplete += 1;
            a.notes.push(format!("{} -> {}", r.params, r.line()));
        }
        family_columns(a, r);
    }
    out
}

/// Adds `r`'s family-specific columns to `a`, as `run.js`'s `summary` keeps them.
fn family_columns(a: &mut FamilySummary, r: &SceneResult) {
    match r.name.as_str() {
        "surround" => {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a count"
            )]
            let attacking = r.check("attacking").unwrap_or(0.0) as u32;
            a.attackers.push(attacking);
            a.attacker_slots.push(r.units.saturating_sub(r.foes));
            a.fills.push(r.check("fillSecs").unwrap_or(0.0));
        }
        "blocked" => {
            a.worst_detour = a.worst_detour.max(r.check("detour").unwrap_or(0.0));
            a.friends_displaced = a
                .friends_displaced
                .max(r.check("postsMoved").unwrap_or(0.0));
        }
        "choke" => a.flows.push(r.check("flow").unwrap_or(0.0)),
        _ => {}
    }
}

/// Joins `values` with commas, as JavaScript prints an array.
fn joined<T: std::fmt::Display>(values: &[T]) -> String {
    values
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

impl FamilySummary {
    /// Reversals per 1000 unit-ticks (`rev/1k`).
    #[must_use]
    pub fn rev_per_1k(&self) -> f64 {
        self.per_1k(self.rev)
    }

    fn per_1k(&self, v: u32) -> f64 {
        let k = self.unit_ticks / 1000.0;
        if k > 0.0 {
            f64::from(v) / k
        } else {
            0.0
        }
    }

    /// `choke`: the flows summed over the cases (plan Amendment 6 (a), "flow per case").
    #[must_use]
    pub fn flow_sum(&self) -> f64 {
        self.flows.iter().sum()
    }

    /// `choke`: the smallest case flow, or `None` without a choke case.
    #[must_use]
    pub fn flow_min(&self) -> Option<f64> {
        self.flows.iter().copied().reduce(f64::min)
    }

    /// `surround`: the attackers summed over the cases (plan Amendment 6 (a)).
    #[must_use]
    pub fn attackers_sum(&self) -> u32 {
        self.attackers.iter().sum()
    }

    /// `surround`: the fill times summed over the cases, seconds (plan Amendment 6 (a)).
    #[must_use]
    pub fn fill_sum(&self) -> f64 {
        self.fills.iter().sum()
    }

    /// The family's line as `run.js sum` prints it (its family columns: `fillSecs`/`att`,
    /// `worstDetour`/`friendsDisplaced`, `flow`/`wallBefore`/`wallInside`), plus the terrain
    /// penetration.
    #[must_use]
    pub fn line(&self) -> String {
        let mut line = format!(
            "{:<9} cases={} incomplete={} rev/1k={:.2} revMax={} flips/1k={:.2} wall/1k={:.1} \
             stuck/1k={:.1} maxOv={:.3} ovBig={} enemyOv={:.3} wallPen={:.3} pushedOut={} \
             holdMoved={:.4}",
            self.family,
            self.cases,
            self.incomplete,
            self.rev_per_1k(),
            self.rev_max,
            self.per_1k(self.flips),
            self.per_1k(self.wall),
            self.per_1k(self.stuck),
            self.max_ov,
            self.ov_big,
            self.enemy_ov,
            self.wall_pen,
            self.pushed_out,
            self.hold_moved,
        );
        let att: Vec<String> = self
            .attackers
            .iter()
            .zip(&self.attacker_slots)
            .map(|(a, s)| format!("{a}/{s}"))
            .collect();
        match self.family.as_str() {
            "surround" => {
                let _ = write!(
                    line,
                    " fillSecs={} att={}",
                    joined(&self.fills),
                    att.join(",")
                );
            }
            "blocked" => {
                let _ = write!(
                    line,
                    " worstDetour={} friendsDisplaced={}",
                    self.worst_detour, self.friends_displaced
                );
            }
            "choke" => {
                let _ = write!(
                    line,
                    " flow={} wallBefore={} wallInside={}",
                    joined(&self.flows),
                    self.wall_before,
                    self.wall_inside
                );
            }
            _ => {}
        }
        line
    }
}

/// The header of the bar table of plan Amendment 6 (a), one row per seed set ([`bar_row`]).
pub const BAR_HEADER: &str = "| Set | Choke rev/1k · worst · maxOv · flow sum (min case) · \
wall before/inside | Surround unfinished · rev/1k · att sum · fill sum · enemyOv · maxOv · worst \
| Firing unfinished · rev/1k · worst | Head-on rev/1k · worst | Fog rev/1k · worst | Blocked \
detour · friends displaced |\n|---|---|---|---|---|---|---|";

/// One row of the bar table of plan Amendment 6 (a) for the seed set `set` from its family
/// summaries ([`summary`]): per family the columns its bars read, `—` for a family the set
/// lacks. "worst" is the worst unit's reversals (`revMax`), "unfinished" the incomplete cases.
#[must_use]
pub fn bar_row(set: &str, families: &[FamilySummary]) -> String {
    let find = |name: &str| families.iter().find(|f| f.family == name);
    let cell = |name: &str, f: &dyn Fn(&FamilySummary) -> String| {
        find(name).map_or_else(|| "—".to_owned(), f)
    };
    let choke = cell("choke", &|f| {
        format!(
            "{:.2} · {} · {:.3} · {:.2} ({:.2}) · {}/{}",
            f.rev_per_1k(),
            f.rev_max,
            f.max_ov,
            f.flow_sum(),
            f.flow_min().unwrap_or(0.0),
            f.wall_before,
            f.wall_inside
        )
    });
    let surround = cell("surround", &|f| {
        format!(
            "{} · {:.2} · {} · {:.1} · {:.3} · {:.3} · {}",
            f.incomplete,
            f.rev_per_1k(),
            f.attackers_sum(),
            f.fill_sum(),
            f.enemy_ov,
            f.max_ov,
            f.rev_max
        )
    });
    let firing = cell("firing", &|f| {
        format!("{} · {:.2} · {}", f.incomplete, f.rev_per_1k(), f.rev_max)
    });
    let rev_worst = |f: &FamilySummary| format!("{:.2} · {}", f.rev_per_1k(), f.rev_max);
    let headon = cell("headon", &rev_worst);
    let fog = cell("fog", &rev_worst);
    let blocked = cell("blocked", &|f| {
        format!("{:.3} · {:.3}", f.worst_detour, f.friends_displaced)
    });
    format!("| {set} | {choke} | {surround} | {firing} | {headon} | {fog} | {blocked} |")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::cleanroom::scenes::{build, Params};
    use crate::harness::cleanroom::types::TypeTable;

    #[test]
    fn a_blocked_scene_plays_to_arrival_and_reports_its_columns() {
        let types = TypeTable::load().expect("invariant: the committed fixture parses");
        let scene = build("blocked", &Params::none(), &types).expect("invariant: builds");
        let result = run_scene(&scene, &RunOptions::default()).expect("invariant: plays");
        assert_eq!(result.units, 4);
        assert!(result.ticks > 0 && result.ticks <= 500);
        assert!(result.check("detour").is_some());
        assert!(result.check("postsMoved").is_some());
        assert!(result.line().starts_with("ticks="));
    }

    #[test]
    fn completion_follows_the_prototypes_per_family_rules() {
        let base = SceneResult {
            name: "unreach".to_owned(),
            params: "{}".to_owned(),
            ticks: 700,
            timed_out: true,
            units: 2,
            row: CleanroomRow::default(),
            checks: vec![
                ("restedAt".to_owned(), "120".to_owned()),
                ("driftAfterRest".to_owned(), "0".to_owned()),
            ],
            foes: 0,
            mortal: false,
        };
        assert!(
            complete(&base),
            "a timed-out unreach that rests is complete"
        );
        let drifting = SceneResult {
            checks: vec![
                ("restedAt".to_owned(), "120".to_owned()),
                ("driftAfterRest".to_owned(), "0.5".to_owned()),
            ],
            ..base.clone()
        };
        assert!(!complete(&drifting));
        let choke = SceneResult {
            name: "choke".to_owned(),
            ..base
        };
        assert!(!complete(&choke), "a timed-out choke is incomplete");
        let lines = summary(&[choke, drifting]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].incomplete, 1);
        assert!(lines[0].line().starts_with("choke"));
    }

    /// A finished case of `name` with the given scene columns.
    fn case(name: &str, units: u32, foes: u32, checks: &[(&str, &str)]) -> SceneResult {
        SceneResult {
            name: name.to_owned(),
            params: "{}".to_owned(),
            ticks: 100,
            timed_out: false,
            units,
            row: CleanroomRow::default(),
            checks: checks
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            foes,
            mortal: false,
        }
    }

    #[test]
    fn friends_displaced_is_the_largest_case_posts_moved() {
        let lines = summary(&[
            case(
                "blocked",
                4,
                0,
                &[("detour", "1.051"), ("postsMoved", "0.02")],
            ),
            case(
                "blocked",
                4,
                0,
                &[("detour", "1.2"), ("postsMoved", "0.125")],
            ),
            case("blocked", 4, 0, &[("detour", "1.1"), ("postsMoved", "0")]),
        ]);
        assert!((lines[0].friends_displaced - 0.125).abs() < 1e-12);
        assert!((lines[0].worst_detour - 1.2).abs() < 1e-12);
        assert!(lines[0]
            .line()
            .ends_with(" worstDetour=1.2 friendsDisplaced=0.125"));
    }

    #[test]
    fn choke_flows_and_wall_split_sum_over_the_cases() {
        let mut a = case("choke", 40, 0, &[("flow", "11.31")]);
        a.row.wall_before = 10;
        a.row.wall_inside = 80;
        let mut b = case("choke", 20, 0, &[("flow", "9.5")]);
        b.row.wall_before = 5;
        b.row.wall_inside = 5;
        let lines = summary(&[a, b]);
        let choke = &lines[0];
        assert!((choke.flow_sum() - 20.81).abs() < 1e-9);
        assert_eq!(choke.flow_min(), Some(9.5));
        assert_eq!((choke.wall_before, choke.wall_inside), (15, 85));
        assert!(choke
            .line()
            .ends_with(" flow=11.31,9.5 wallBefore=15 wallInside=85"));
        assert_eq!(FamilySummary::default().flow_min(), None);
    }

    #[test]
    fn surround_attackers_and_fill_times_sum_over_the_cases() {
        let lines = summary(&[
            case(
                "surround",
                20,
                6,
                &[("attacking", "12"), ("fillSecs", "2.5")],
            ),
            case("surround", 30, 6, &[("attacking", "17"), ("fillSecs", "4")]),
        ]);
        let s = &lines[0];
        assert_eq!(s.attackers_sum(), 29);
        assert!((s.fill_sum() - 6.5).abs() < 1e-12);
        assert!(s.line().ends_with(" fillSecs=2.5,4 att=12/14,17/24"));
    }

    #[test]
    fn the_bar_row_has_the_columns_of_amendment_six() {
        let mut choke = case("choke", 40, 0, &[("flow", "11.31")]);
        choke.row.rev_max = 1;
        choke.row.max_ov = 0.338;
        choke.row.wall_before = 15;
        choke.row.wall_inside = 85;
        let mut surround = case(
            "surround",
            20,
            6,
            &[
                ("attacking", "12"),
                ("fillSecs", "2.5"),
                ("stillMoving", "0"),
            ],
        );
        surround.row.enemy_ov = 0.025;
        surround.row.rev_max = 13;
        let families = summary(&[
            choke,
            surround,
            case("blocked", 4, 0, &[("detour", "1.051"), ("postsMoved", "0")]),
        ]);
        let row = bar_row("dev", &families);
        assert_eq!(
            row,
            "| dev | 0.00 · 1 · 0.338 · 11.31 (11.31) · 15/85 | \
             0 · 0.00 · 12 · 2.5 · 0.025 · 0.000 · 13 | — | — | — | 1.051 · 0.000 |"
        );
        let columns = |line: &str| line.matches('|').count();
        assert_eq!(
            columns(&row),
            columns(BAR_HEADER.lines().next().unwrap_or(""))
        );
    }
}
