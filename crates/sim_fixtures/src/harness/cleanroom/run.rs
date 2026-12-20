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

use super::scenes::{Command, Scene, Watch, Q_SHIFT};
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
}

/// How many of `us` satisfy `f`.
fn count(us: &[usize], f: impl Fn(usize) -> bool) -> u32 {
    u32::try_from(us.iter().filter(|&&u| f(u)).count()).unwrap_or(u32::MAX)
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
        Watch::Mixed { small, big } => {
            out.push((
                "small",
                ratio(count(small, |u| view.arrived(u)), small.len()),
            ));
            out.push(("big", ratio(count(big, |u| view.arrived(u)), big.len())));
            out.push((
                "bigWentAround",
                count(big, |u| view.travel(u) > 44.0).to_string(),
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
        .filter_map(|o| {
            let first = *o.units.first()?;
            let order = match o.command {
                Command::Move { to } => UnitOrder::Move { target: vector(to) },
                Command::AttackMove { to } => UnitOrder::AttackMove { target: vector(to) },
                Command::Attack { target } => UnitOrder::AttackTarget {
                    target: *ids.get(target)?,
                    origin: AttackOrigin::Explicit,
                },
                Command::Hold => UnitOrder::HoldPosition,
            };
            Some(PlayerCommand {
                player_id: PlayerId(scene.units.get(first)?.player),
                entities: o
                    .units
                    .iter()
                    .filter_map(|&u| ids.get(u).copied())
                    .collect(),
                order,
                queue: false,
            })
        })
        .collect()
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
    let mut meter = CleanroomMeter::new(ids.len(), &scene.movers, scene.gap);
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
        let commands = commands_after(scene, &ids, ticks);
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
        world.drain_diagnostics().for_each(drop);
        meter.observe_samples(&sample_world(&world, &ids, &walls, &gave_up));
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
    /// Family extras (`fillSecs`, `att`, `worstDetour`, `flow`) as printed.
    pub extras: Vec<String>,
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
        let extra = match r.name.as_str() {
            "surround" => Some(format!(
                "fill={} att={}/{}",
                r.text("fillSecs").unwrap_or("?"),
                r.text("attacking").unwrap_or("?"),
                r.units - r.foes
            )),
            "blocked" => r.text("detour").map(|d| format!("detour={d}")),
            "choke" => r.text("flow").map(|f| format!("flow={f}")),
            _ => None,
        };
        a.extras.extend(extra);
    }
    out
}

impl FamilySummary {
    /// The family's line as `run.js sum` prints it, plus the wall split and penetration.
    #[must_use]
    pub fn line(&self) -> String {
        let k = self.unit_ticks / 1000.0;
        let per = |v: u32| if k > 0.0 { f64::from(v) / k } else { 0.0 };
        format!(
            "{:<9} cases={} incomplete={} rev/1k={:.2} revMax={} flips/1k={:.2} wall/1k={:.1} \
             wallBefore={} wallInside={} stuck/1k={:.1} maxOv={:.3} ovBig={} enemyOv={:.3} \
             wallPen={:.3} pushedOut={} holdMoved={:.4} {}",
            self.family,
            self.cases,
            self.incomplete,
            per(self.rev),
            self.rev_max,
            per(self.flips),
            per(self.wall),
            self.wall_before,
            self.wall_inside,
            per(self.stuck),
            self.max_ov,
            self.ov_big,
            self.enemy_ov,
            self.wall_pen,
            self.pushed_out,
            self.hold_moved,
            self.extras.join(" "),
        )
    }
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
}
