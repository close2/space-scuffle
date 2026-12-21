//! The CR-§9 metrics of the clean-room design, measured from outside the simulation.
//!
//! # Responsibility
//! [`CleanroomMeter`] is the scenario meter's companion for the prototype's scenes (plan
//! `2026-12-20-cleanroom-movement` WP-C0, §9.2): it adds the metrics of
//! `docs/research/movement-cleanroom/DESIGN.md` §9 that [`super::ScenarioMeter`] lacks, each
//! defined as `tools/prototypes/movement/run.js` and `sim.js` compute it:
//! - **reversals**: a tick whose displacement velocity and the previous tick's are both faster
//!   than 0.5 world units per second and point against each other (dot product below 0), per unit;
//!   summed and maximised over the scene's units under test (`rev`, `revMax`);
//! - **side flips**: see [`SIDE_SINE`];
//! - **stalled unit-ticks** (`stuck`): a moving unit slower than a quarter of its wanted speed;
//! - **wall contact** (`wall`) of moving units, split at the scene's wall face into before it
//!   (`wallBefore`, centre west of the face) and inside or past it (`wallInside`), as
//!   `scenarios.js`' `choke` splits it at `x < 32`;
//! - **overlap**: the largest friendly overlap share of the radius sum (`maxOv`), the friendly
//!   pair-ticks above 0.2 (`ovBig`), the largest enemy overlap (`enemyOv`); **terrain
//!   penetration** (`wallPen`), the deepest a disc reached past a wall;
//! - **displacement by state**: distance travelled while not moving (`stillTravel`), split into
//!   idle, anchored (attacking in range) and holding;
//! - **attackers pushed out of range** (`pushedOut`).
//!
//! The family-specific columns (detour, flow, attackers over time and time to 90 % of peak,
//! distance at rest, frozen ticks at discovery, holder displacement) are the scenes' own
//! (`harness::cleanroom::run`), computed from the per-unit state this meter keeps.
//!
//! # How it fits
//! The prototype's metrics read its internal unit state (`mode`, `want`, `wallHit`, `side`); the
//! Rust meter reads only world state, through these definitions (evidence
//! `2026-12-20-cleanroom-movement` §1.2):
//! - a unit's **mode** ([`Mode`]) is `Attack` while its engaged target (its current target, or
//!   its attack order's) lies within weapon range plus both radii, `Hold` under Hold Position,
//!   `Move` while it has any other order, else `Idle`;
//! - the **wanted speed** is the unit's top speed;
//! - **wall contact** is the terrain disc within [`WALL_CONTACT`] of a wall, the state the
//!   prototype's clamp leaves a unit in;
//! - a **side flip** is read from the velocity against the line to the unit's goal.
//!
//! The core, [`CleanroomMeter::observe_samples`], takes one [`Sample`] per unit and tick, so the
//! definitions are unit-tested on hand-built traces; [`sample_world`] makes the samples from a
//! world. Positions are `f64` for measurement only; nothing flows back into the world.
//!
//! # Invariants
//! - The meter only reads; counts only grow and maxima only rise.
//! - A unit's first observed tick has no previous velocity, so it never counts a reversal.

use super::Point;
use sim_core::SimWorld;
use sim_map::CellFlags;
use sim_types::{EntityId, UnitOrder};

/// Ticks per second (`DT = 1/25`).
pub const TICKS_PER_SECOND: f64 = 25.0;

/// Speed, world units per second, both ticks of a reversal must exceed (`sim.js`: 0.5).
pub const REVERSAL_SPEED: f64 = 0.5;

/// Share of the wanted speed below which a moving unit is stalled (`sim.js`: 0.25).
pub const STALL_SHARE: f64 = 0.25;

/// Overlap share of the radius sum above which a friendly pair-tick counts (`run.js`: 0.2).
pub const BIG_OVERLAP: f64 = 0.2;

/// Slack, world units, beyond weapon range plus both radii at which an anchored attacker counts
/// as pushed out of range (`sim.js`: 0.12).
pub const PUSHED_OUT_SLACK: f64 = 0.12;

/// Gap, world units, between a terrain disc and a wall within which the unit touches the wall:
/// one sixty-fourth, a quarter of the prototype's 1/16 clamp tolerance (its clamp leaves a unit
/// exactly at the wall).
pub const WALL_CONTACT: f64 = 1.0 / 64.0;

/// A side flip: a moving unit (faster than [`REVERSAL_SPEED`]) whose velocity deviates from the
/// line to its goal by more than the angle of this sine (15°) to one side, when the last tick it
/// deviated to a side was the other side and at most [`SIDE_MEMORY_TICKS`] ago. The prototype
/// counts a change of its steering's committed side, which lasts `commitTtl` = 12 ticks after
/// the block clears; this is the same ping-pong seen from outside.
pub const SIDE_SINE: f64 = 0.258_819_045_102_520_8;

/// Ticks a side is remembered for a flip (the prototype's `commitTtl`).
pub const SIDE_MEMORY_TICKS: u32 = 12;

/// What a unit is doing, read from world state (module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// No order.
    Idle,
    /// Under an order, not attacking in range.
    Move,
    /// Attacking a target within range.
    Attack,
    /// Under Hold Position.
    Hold,
    /// Under an order but waiting in place: the clean-room mode `wait` (latched at an
    /// unreachable goal, in a trap back-off, or queued; plan `2026-12-20-cleanroom-movement`
    /// D-10). Counted with idle units' travel, as the prototype counts every mode but `move`.
    Wait,
}

/// One unit's state after a tick, as the meter reads it.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of one sample the meter reads, not a state machine"
)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// Whether the unit lives.
    pub alive: bool,
    /// Owner.
    pub player: u8,
    /// Position, world units.
    pub position: Point,
    /// Collision radius, world units.
    pub radius: f64,
    /// Terrain radius, world units.
    pub terrain: f64,
    /// Top speed, world units per second.
    pub speed: f64,
    /// Mode.
    pub mode: Mode,
    /// The point it walks to, if any (its goal, or its target's position).
    pub goal: Option<Point>,
    /// Its engaged target: id, centre distance and the band (range plus both radii).
    pub target: Option<(EntityId, f64, f64)>,
    /// Its engaged target's centre, world units (with [`Self::target`]).
    pub target_at: Option<Point>,
    /// Signed distance from its centre to the nearest wall, world units (negative inside).
    pub wall_distance: f64,
    /// Whether it gave up its order on this tick.
    pub gave_up: bool,
    /// Whether it has no order.
    pub idle: bool,
    /// Whether the clean-room pipeline runs and has it not anchored (`CleanroomMode` other than
    /// `Attack`): such a unit is not engaged even inside its target's range band, as `run.js`
    /// counts a push-out only in mode `attack` (plan Amendment 15, A15-9). Always false under
    /// the other pipelines, which the band alone decides.
    pub unanchored: bool,
    /// Whether it flies: only bodies of one layer are paired, and its wall distance is to the
    /// map's edge (plan Amendment 18, the `movers` set).
    pub air: bool,
}

/// What the meter keeps per unit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnitTrack {
    /// Position after the last tick.
    pub position: Point,
    /// Displacement velocity of the last tick, world units per second.
    pub velocity: Point,
    /// Mode after the last tick.
    pub mode: Option<Mode>,
    /// Reversals.
    pub rev: u32,
    /// Side flips.
    pub flips: u32,
    /// Wall-contact ticks while moving.
    pub wall: u32,
    /// Stalled ticks.
    pub stuck: u32,
    /// Distance travelled, world units.
    pub travel: f64,
    /// Distance travelled while not moving, world units.
    pub still: f64,
    /// Ticks an anchored attacker was out of range by more than [`PUSHED_OUT_SLACK`].
    pub pushed_out: u32,
    /// Whether it gave up an order.
    pub gave_up: bool,
    /// Whether it ever had an order.
    pub ordered: bool,
    /// Whether it has no order after the last tick.
    pub idle: bool,
    /// Last side deviated to (−1 or 1) and the tick.
    side: Option<(i8, u32)>,
    /// Engaged target and whether it was in range after the last tick.
    engaged: Option<(EntityId, bool)>,
    /// The engaged target's centre after the last tick.
    engaged_at: Option<Point>,
}

impl UnitTrack {
    /// Whether it has arrived: it had an order, has none now and did not give up (the prototype's
    /// `order.arrived` for a `Move`).
    #[must_use]
    pub fn arrived(&self) -> bool {
        self.ordered && self.idle && !self.gave_up
    }

    /// Speed of the last tick, world units per second.
    #[must_use]
    pub fn speed(&self) -> f64 {
        self.velocity.0.hypot(self.velocity.1)
    }
}

/// The scene-wide columns of the CR-§9 table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CleanroomRow {
    /// Ticks observed.
    pub ticks: u32,
    /// Reversals summed over the units under test.
    pub rev: u32,
    /// The worst unit's reversals.
    pub rev_max: u32,
    /// Side flips summed over the units under test.
    pub flips: u32,
    /// Wall-contact unit-ticks of moving units under test.
    pub wall: u32,
    /// Of those, with the centre west of the scene's wall face (`wallBefore`).
    pub wall_before: u32,
    /// Of those, with the centre at or past the scene's wall face (`wallInside`).
    pub wall_inside: u32,
    /// Stalled unit-ticks of the units under test.
    pub stuck: u32,
    /// Distance travelled while not moving, all units.
    pub still_travel: f64,
    /// Of it, while idle.
    pub still_idle: f64,
    /// Of it, while anchored (attacking in range).
    pub still_anchored: f64,
    /// Of it, while holding.
    pub still_hold: f64,
    /// Largest friendly overlap share.
    pub max_ov: f64,
    /// Friendly pair-ticks above [`BIG_OVERLAP`].
    pub ov_big: u32,
    /// Largest enemy overlap share.
    pub enemy_ov: f64,
    /// Deepest terrain penetration, world units.
    pub wall_pen: f64,
    /// Attackers pushed out of range, unit-ticks over the units under test.
    pub pushed_out: u32,
    /// Each count of [`Self::pushed_out`] with what moved it out of the band (plan Amendment 24,
    /// WP-C8a's `t_chase` trace), in tick order.
    pub pushed_out_events: Vec<PushedOutEvent>,
}

/// One tick at which an anchored attacker under test ended outside its band on the same target
/// (one count of [`CleanroomRow::pushed_out`]), split into the attacker's own step and the
/// target's: each distance replays one side's move of the tick with the other side held still.
#[derive(Debug, Clone, PartialEq)]
pub struct PushedOutEvent {
    /// The tick, counted from 1.
    pub tick: u32,
    /// The attacker's index among the scene's units.
    pub unit: usize,
    /// Centre distance after the tick, world units.
    pub distance: f64,
    /// The band (range plus both radii), world units.
    pub band: f64,
    /// The distance had only the attacker moved (the target where it stood before the tick).
    pub own_step: f64,
    /// The distance had only the target moved (the attacker where it stood before the tick).
    pub target_step: f64,
    /// Whether the attacker was no longer anchored after the tick: its own intent walked it
    /// (the clean-room mode left `Attack`), rather than contact displacing an anchored body.
    pub walked: bool,
}

impl PushedOutEvent {
    /// Whether the attacker's own step left the band (its step alone, the target held still,
    /// ends outside the band).
    #[must_use]
    pub fn own_step_left(&self) -> bool {
        self.own_step > self.band + PUSHED_OUT_SLACK
    }

    /// Whether the attacker was displaced out of its band while still anchored: a push (S-C6).
    #[must_use]
    pub fn is_push(&self) -> bool {
        self.own_step_left() && !self.walked
    }

    /// Whether the attacker's own intent walked it out of its band (B-435), not a push and not
    /// a target leaving.
    #[must_use]
    pub fn walked_out(&self) -> bool {
        self.own_step_left() && self.walked
    }
}

/// The CR-§9 meter of one scene.
#[derive(Debug, Clone)]
pub struct CleanroomMeter {
    tracks: Vec<UnitTrack>,
    movers: Vec<usize>,
    face: Option<f64>,
    row: CleanroomRow,
    tick: u32,
}

impl CleanroomMeter {
    /// A meter for `units` units, of which `movers` (indices) are under test; `face` is the x of
    /// the gap's west face, world units, splitting wall contact.
    #[must_use]
    pub fn new(units: usize, movers: &[usize], face: Option<f64>) -> Self {
        Self {
            tracks: vec![UnitTrack::default(); units],
            movers: movers.to_vec(),
            face,
            row: CleanroomRow::default(),
            tick: 0,
        }
    }

    /// The `index`-th unit's track.
    #[must_use]
    pub fn track(&self, index: usize) -> Option<&UnitTrack> {
        self.tracks.get(index)
    }

    /// Ticks observed.
    #[must_use]
    pub const fn tick(&self) -> u32 {
        self.tick
    }

    /// Places every unit before the first tick: positions only, nothing counted.
    pub fn place(&mut self, samples: &[Sample]) {
        for (track, sample) in self.tracks.iter_mut().zip(samples) {
            if sample.alive {
                track.position = sample.position;
                track.mode = Some(sample.mode);
                track.idle = sample.idle;
            }
        }
    }

    /// Feeds one tick: a sample per unit, in unit order. A unit's first sample only places it.
    pub fn observe_samples(&mut self, samples: &[Sample]) {
        self.tick += 1;
        let tick = self.tick;
        for (index, sample) in samples.iter().enumerate() {
            let mover = self.movers.contains(&index);
            let Some(track) = self.tracks.get_mut(index) else {
                continue;
            };
            if !sample.alive {
                continue;
            }
            let first = track.mode.is_none();
            let velocity = if first {
                (0.0, 0.0)
            } else {
                (
                    (sample.position.0 - track.position.0) * TICKS_PER_SECOND,
                    (sample.position.1 - track.position.1) * TICKS_PER_SECOND,
                )
            };
            let sp = velocity.0.hypot(velocity.1);
            let ps = track.speed();
            if !first
                && sp > REVERSAL_SPEED
                && ps > REVERSAL_SPEED
                && velocity.0 * track.velocity.0 + velocity.1 * track.velocity.1 < 0.0
            {
                track.rev += 1;
            }
            let flipped = side_flip(track, sample, velocity, tick);
            track.flips += u32::from(flipped);
            let step = sp / TICKS_PER_SECOND;
            track.travel += step;
            if sample.mode != Mode::Move {
                track.still += step;
                self.row.still_travel += step;
                match sample.mode {
                    Mode::Idle | Mode::Wait => self.row.still_idle += step,
                    Mode::Attack => self.row.still_anchored += step,
                    Mode::Hold => self.row.still_hold += step,
                    Mode::Move => {}
                }
            }
            let moving = sample.mode == Mode::Move;
            let contact = sample.wall_distance - sample.terrain <= WALL_CONTACT;
            if contact && moving {
                track.wall += 1;
                if mover {
                    self.row.wall += 1;
                    if let Some(face) = self.face {
                        if sample.position.0 < face {
                            self.row.wall_before += 1;
                        } else {
                            self.row.wall_inside += 1;
                        }
                    }
                }
            }
            if moving && sp < STALL_SHARE * sample.speed {
                track.stuck += 1;
            }
            self.row.wall_pen = self.row.wall_pen.max(sample.terrain - sample.wall_distance);
            if let (Some((was, true)), Some((now, distance, band))) = (track.engaged, sample.target)
            {
                if was == now && distance > band + PUSHED_OUT_SLACK {
                    track.pushed_out += 1;
                    if let (true, Some(before), Some(after)) =
                        (mover, track.engaged_at, sample.target_at)
                    {
                        let gap = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1);
                        self.row.pushed_out_events.push(PushedOutEvent {
                            tick,
                            unit: index,
                            distance,
                            band,
                            own_step: gap(sample.position, before),
                            target_step: gap(track.position, after),
                            walked: sample.unanchored,
                        });
                    }
                }
            }
            track.engaged = sample
                .target
                .map(|(id, distance, band)| (id, distance <= band + 1e-9 && !sample.unanchored));
            track.engaged_at = sample.target_at;
            track.gave_up |= sample.gave_up;
            track.ordered |= !sample.idle;
            track.idle = sample.idle;
            track.position = sample.position;
            track.velocity = velocity;
            track.mode = Some(sample.mode);
        }
        self.observe_pairs(samples);
        self.row.ticks = tick;
    }

    /// `run.js`'s overlap pass over every pair of living units.
    fn observe_pairs(&mut self, samples: &[Sample]) {
        for (a, one) in samples.iter().enumerate() {
            if !one.alive {
                continue;
            }
            for two in samples[a + 1..]
                .iter()
                .filter(|s| s.alive && s.air == one.air)
            {
                let sum = one.radius + two.radius;
                let (dx, dy) = (
                    one.position.0 - two.position.0,
                    one.position.1 - two.position.1,
                );
                if dx.abs() >= sum || dy.abs() >= sum {
                    continue;
                }
                let ov = (sum - dx.hypot(dy)) / sum;
                if ov <= 0.0 {
                    continue;
                }
                if one.player == two.player {
                    self.row.max_ov = self.row.max_ov.max(ov);
                    self.row.ov_big += u32::from(ov > BIG_OVERLAP);
                } else {
                    self.row.enemy_ov = self.row.enemy_ov.max(ov);
                }
            }
        }
    }

    /// The scene's row: the per-unit counts summed over the units under test.
    #[must_use]
    pub fn finish(&self) -> CleanroomRow {
        let mut row = self.row.clone();
        for &index in &self.movers {
            if let Some(track) = self.tracks.get(index) {
                row.rev += track.rev;
                row.rev_max = row.rev_max.max(track.rev);
                row.flips += track.flips;
                row.stuck += track.stuck;
                row.pushed_out += track.pushed_out;
            }
        }
        row
    }
}

/// Whether `sample`'s velocity flips to the other side of its goal line (see [`SIDE_SINE`]),
/// updating the remembered side.
fn side_flip(track: &mut UnitTrack, sample: &Sample, velocity: Point, tick: u32) -> bool {
    let Some(goal) = sample.goal.filter(|_| sample.mode == Mode::Move) else {
        return false;
    };
    let line = (goal.0 - sample.position.0, goal.1 - sample.position.1);
    let (ll, sp) = (line.0.hypot(line.1), velocity.0.hypot(velocity.1));
    if ll <= 1e-9 || sp <= REVERSAL_SPEED {
        return false;
    }
    let sine = (line.0 * velocity.1 - line.1 * velocity.0) / (ll * sp);
    if sine.abs() <= SIDE_SINE {
        return false;
    }
    let side: i8 = if sine > 0.0 { 1 } else { -1 };
    let flipped = track
        .side
        .is_some_and(|(last, at)| last != side && tick - at <= SIDE_MEMORY_TICKS);
    track.side = Some((side, tick));
    flipped
}

/// The walls of a world as the meter measures them: blocked cells (not under a structure) and
/// structure outlines, world units, and the map size; and the cliff edges between open cells
/// (plan Amendment 18, the `movers` set), each with the smallest cliff step that crosses it.
#[derive(Debug, Clone)]
pub struct Walls {
    width: u32,
    height: u32,
    blocked: Vec<bool>,
    outlines: Vec<(Vec<Point>, (Point, Point))>,
    structures: usize,
    /// Cardinal cliff edges: the segment (world units) and the step a walker needs to cross it
    /// (`u8::MAX` for an edge no class crosses, such as a ramp's side). Diagonal cliff cuts are
    /// not measured; no `movers` scene that reads a wall distance has one.
    cliffs: Vec<(Point, Point, u8)>,
}

impl Walls {
    /// The walls of `world` now.
    #[must_use]
    pub fn of(world: &SimWorld) -> Self {
        let (width, height) = (world.map.width(), world.map.height());
        let mut blocked = vec![false; (width * height) as usize];
        for y in 0..height {
            for x in 0..width {
                blocked[(y * width + x) as usize] = world.map.cell(x, y).is_ok_and(|cell| {
                    !cell.flags.contains(CellFlags::GROUND_PATHABLE)
                        && !cell.flags.contains(CellFlags::OCCUPIED_BY_STRUCTURE)
                        && !cell.flags.contains(CellFlags::OCCUPIED_BY_RESOURCE)
                });
            }
        }
        let outlines = world
            .map
            .structures()
            .values()
            .filter(|s| s.blocks_ground())
            .map(|s| {
                let points: Vec<Point> = s
                    .footprint()
                    .contour()
                    .iter()
                    .map(|v| (f64::from(v.x) / 4.0, f64::from(v.y) / 4.0))
                    .collect();
                let lo = points
                    .iter()
                    .fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
                let hi = points
                    .iter()
                    .fold((f64::MIN, f64::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1)));
                (points, (lo, hi))
            })
            .collect();
        let cliffs = cliff_edges(world, &blocked);
        Self {
            width,
            height,
            blocked,
            outlines,
            structures: world.map.structures().len(),
            cliffs,
        }
    }

    /// [`Self::distance`] for a ground body that steps `step` cliff levels: the cliff edges it
    /// cannot cross count as walls too.
    #[must_use]
    pub fn distance_for(&self, at: Point, reach: f64, step: u8) -> f64 {
        let mut best = self.distance(at, reach);
        for &(a, b, need) in &self.cliffs {
            if need > step {
                best = best.min(segment_distance(at, a, b));
            }
        }
        best
    }

    /// The distance from `at` to the map's edge, world units (an air body's only wall).
    #[must_use]
    pub fn edge_distance(&self, at: Point) -> f64 {
        at.0.min(at.1)
            .min(f64::from(self.width) - at.0)
            .min(f64::from(self.height) - at.1)
    }

    /// Whether `world`'s structures changed since these walls were read.
    #[must_use]
    pub fn stale(&self, world: &SimWorld) -> bool {
        world.map.structures().len() != self.structures
    }

    fn is_blocked(&self, x: i64, y: i64) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return true;
        };
        x >= self.width || y >= self.height || self.blocked[(y * self.width + x) as usize]
    }

    /// Signed distance from `at` to the nearest wall, world units, exact within `reach` (beyond
    /// it, `reach` or more): negative inside a wall or off the map.
    #[must_use]
    pub fn distance(&self, at: Point, reach: f64) -> f64 {
        let edge =
            at.0.min(at.1)
                .min(f64::from(self.width) - at.0)
                .min(f64::from(self.height) - at.1);
        let mut best = edge.min(reach);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "map coordinates are far below 2^31"
        )]
        let (x0, x1, y0, y1) = (
            (at.0 - reach - 1.0).floor() as i64,
            (at.0 + reach + 1.0).floor() as i64,
            (at.1 - reach - 1.0).floor() as i64,
            (at.1 + reach + 1.0).floor() as i64,
        );
        let inside_cell = {
            #[expect(clippy::cast_possible_truncation, reason = "as above")]
            let (cx, cy) = (at.0.floor() as i64, at.1.floor() as i64);
            self.blocked_cell(cx, cy)
        };
        let mut free_nearest = f64::MAX;
        for y in y0..=y1 {
            for x in x0..=x1 {
                #[expect(clippy::cast_precision_loss, reason = "map coordinates are small")]
                let (fx, fy) = (x as f64, y as f64);
                let nearest = (at.0.clamp(fx, fx + 1.0), at.1.clamp(fy, fy + 1.0));
                let d = (at.0 - nearest.0).hypot(at.1 - nearest.1);
                if self.blocked_cell(x, y) {
                    best = best.min(d);
                } else if !self.is_blocked(x, y) {
                    free_nearest = free_nearest.min(d);
                }
            }
        }
        if inside_cell {
            best = best.min(-free_nearest.min(reach));
        }
        for (outline, (lo, hi)) in &self.outlines {
            if at.0 < lo.0 - reach
                || at.0 > hi.0 + reach
                || at.1 < lo.1 - reach
                || at.1 > hi.1 + reach
            {
                continue;
            }
            best = best.min(-super::signed_depth(outline, at));
        }
        best
    }

    fn blocked_cell(&self, x: i64, y: i64) -> bool {
        let (Ok(ux), Ok(uy)) = (u32::try_from(x), u32::try_from(y)) else {
            return false;
        };
        ux < self.width && uy < self.height && self.blocked[(uy * self.width + ux) as usize]
    }
}

/// Every cardinal edge between two open cells of `world` that ground does not cross, with the
/// cliff step that crosses it (the level difference of two flat cells; `u8::MAX` when a ramp is
/// involved, whose side walls stay walls for every class, B-352). Empty on a map of one level.
fn cliff_edges(world: &SimWorld, blocked: &[bool]) -> Vec<(Point, Point, u8)> {
    let (width, height) = (world.map.width(), world.map.height());
    let open = |x: u32, y: u32| {
        !blocked
            .get((y * width + x) as usize)
            .copied()
            .unwrap_or(true)
    };
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (f64::from(x), f64::from(y));
            for (to, a, b) in [
                ((x + 1, y), (fx + 1.0, fy), (fx + 1.0, fy + 1.0)),
                ((x, y + 1), (fx, fy + 1.0), (fx + 1.0, fy + 1.0)),
            ] {
                if to.0 >= width || to.1 >= height || !open(x, y) || !open(to.0, to.1) {
                    continue;
                }
                if world.map.terrain_step_is_connected((x, y), to) {
                    continue;
                }
                let need = match (world.map.cell(x, y), world.map.cell(to.0, to.1)) {
                    (Ok(c), Ok(d)) if c.ramp.is_none() && d.ramp.is_none() => {
                        c.cliff_level.0.abs_diff(d.cliff_level.0)
                    }
                    _ => u8::MAX,
                };
                out.push((a, b, need));
            }
        }
    }
    out
}

/// The distance from `p` to the segment `a`–`b`, world units.
fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// The samples of `ids` in `world` after a tick: mode, goal, engaged target and wall distance
/// read as the module documentation defines them; `gave_up` lists the units that gave up their
/// order on this tick.
#[must_use]
pub fn sample_world(
    world: &SimWorld,
    ids: &[EntityId],
    walls: &Walls,
    gave_up: &[EntityId],
) -> Vec<Sample> {
    ids.iter()
        .map(|id| sample_unit(world, *id, walls, gave_up.contains(id)))
        .collect()
}

/// The `run.js` mode of a sampled unit: attacking when in its band or anchored, then holding
/// (front order `HoldPosition`), idle (no order), waiting (only the clean-room pipeline writes
/// its wait mode; other pipelines leave it idle) or moving.
fn mode_of(
    attacking: bool,
    front: Option<&UnitOrder>,
    cleanroom: sim_core::movement::cleanroom::memory::CleanroomMode,
) -> Mode {
    if attacking {
        Mode::Attack
    } else if matches!(front, Some(UnitOrder::HoldPosition)) {
        Mode::Hold
    } else if front.is_none() {
        Mode::Idle
    } else if cleanroom == sim_core::movement::cleanroom::memory::CleanroomMode::Wait {
        Mode::Wait
    } else {
        Mode::Move
    }
}

fn sample_unit(world: &SimWorld, id: EntityId, walls: &Walls, gave_up: bool) -> Sample {
    let to_f64 = super::to_f64;
    let dead = Sample {
        alive: false,
        player: 0,
        position: (0.0, 0.0),
        radius: 0.0,
        terrain: 0.0,
        speed: 0.0,
        mode: Mode::Idle,
        goal: None,
        target: None,
        target_at: None,
        wall_distance: 0.0,
        gave_up,
        idle: true,
        unanchored: false,
        air: false,
    };
    let Some(entity) = world.entities.get(&id).filter(|e| e.is_alive()) else {
        return dead;
    };
    let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
        return dead;
    };
    let position = super::point(entity.position);
    let radius = to_f64(arch.collision_radius);
    let locomotion = arch.default_locomotion();
    let air = locomotion.mover_type == sim_types::MoverType::Air;
    // A walker steps its traversal's levels; a jumper steps as ground and crosses by jumping.
    let step = arch
        .capabilities
        .cliff_traversal
        .filter(|t| !t.is_jumper())
        .map_or(0, |t| t.max_level_step);
    let terrain = to_f64(locomotion.terrain_radius);
    let front = entity.order_queue.front();
    let engaged = entity.current_target.or(match front {
        Some(UnitOrder::AttackTarget { target, .. }) => Some(*target),
        _ => None,
    });
    let target = engaged.and_then(|t| {
        let other = world.entities.get(&t).filter(|e| e.is_alive())?;
        let other_arch = world.catalog.get(other.unit_type_id).ok()?;
        let range = arch.weapon.as_ref().map_or(0.0, |w| to_f64(w.max_range));
        let at = super::point(other.position);
        let distance = (at.0 - position.0).hypot(at.1 - position.1);
        Some((
            t,
            distance,
            range + radius + to_f64(other_arch.collision_radius),
            at,
        ))
    });
    let idle = front.is_none();
    let in_range = target.is_some_and(|(_, d, band, _)| d <= band + 1e-9);
    // The clean-room pipeline anchors with the prototype's 0.02 slack beyond the band
    // (`pursue()`); its own mode decides, as `run.js` reads `u.mode`. Other pipelines leave the
    // clean-room mode idle.
    let anchored =
        entity.cleanroom.mode == sim_core::movement::cleanroom::memory::CleanroomMode::Attack;
    let mode = mode_of(in_range || anchored, front, entity.cleanroom.mode);
    let goal = match front {
        Some(UnitOrder::Move { target } | UnitOrder::AttackMove { target }) => {
            Some(super::point(*target))
        }
        _ => target.map(|(_, _, _, at)| at),
    };
    Sample {
        alive: true,
        player: entity.owner.0,
        position,
        radius,
        terrain,
        speed: to_f64(locomotion.max_speed) * TICKS_PER_SECOND,
        mode,
        goal,
        target: target.map(|(t, d, band, _)| (t, d, band)),
        target_at: target.map(|(_, _, _, at)| at),
        wall_distance: if air {
            walls.edge_distance(position)
        } else {
            walls.distance_for(position, terrain + 1.0, step)
        },
        air,
        gave_up,
        idle,
        unanchored: world
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_cleanroom()
            && !anchored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(player: u8, x: f64, y: f64, mode: Mode) -> Sample {
        Sample {
            alive: true,
            player,
            position: (x, y),
            radius: 0.5,
            terrain: 0.5,
            speed: 4.0,
            mode,
            goal: None,
            target: None,
            target_at: None,
            wall_distance: 10.0,
            gave_up: false,
            idle: mode == Mode::Idle,
            unanchored: false,
            air: false,
        }
    }

    /// Plays `trace` (per tick, per unit `(x, y, mode)`) through a meter whose units are all under
    /// test, with `edit` adjusting each sample.
    fn play(trace: &[Vec<(f64, f64, Mode)>], edit: impl Fn(usize, &mut Sample)) -> CleanroomMeter {
        let units = trace[0].len();
        let movers: Vec<usize> = (0..units).collect();
        let mut meter = CleanroomMeter::new(units, &movers, Some(10.0));
        for tick in trace {
            let samples: Vec<Sample> = tick
                .iter()
                .enumerate()
                .map(|(i, &(x, y, m))| {
                    let mut s = unit(0, x, y, m);
                    edit(i, &mut s);
                    s
                })
                .collect();
            meter.observe_samples(&samples);
        }
        meter
    }

    #[test]
    fn a_reversal_needs_two_fast_ticks_pointing_against_each_other() {
        use Mode::Move;
        // 0.1 per tick = 2.5 per second, then back: one reversal.
        let trace = vec![
            vec![(0.0, 0.0, Move)],
            vec![(0.1, 0.0, Move)],
            vec![(0.0, 0.0, Move)],
            // A slow step back (0.01 per tick = 0.25 per second) is no reversal.
            vec![(0.01, 0.0, Move)],
        ];
        let row = play(&trace, |_, _| {}).finish();
        assert_eq!(row.rev, 1);
        assert_eq!(row.rev_max, 1);
    }

    #[test]
    fn the_worst_unit_and_the_sum_are_both_reported() {
        use Mode::Move;
        let trace = vec![
            vec![(0.0, 0.0, Move), (5.0, 0.0, Move)],
            vec![(0.1, 0.0, Move), (5.1, 0.0, Move)],
            vec![(0.0, 0.0, Move), (5.0, 0.0, Move)],
            vec![(0.1, 0.0, Move), (5.1, 0.0, Move)],
        ];
        let row = play(&trace, |i, s| {
            if i == 1 {
                s.position.1 = 0.0;
            }
        })
        .finish();
        assert_eq!(row.rev, 4);
        assert_eq!(row.rev_max, 2);
    }

    #[test]
    fn overlap_splits_friends_and_enemies_and_counts_big_pairs() {
        use Mode::Idle;
        // Radii 0.5 + 0.5: centres 0.7 apart overlap by 0.3 (above 0.2); an enemy 0.9 apart by 0.1.
        let trace = vec![vec![(0.0, 0.0, Idle), (0.7, 0.0, Idle), (0.0, 0.9, Idle)]];
        let row = play(&trace, |i, s| {
            if i == 2 {
                s.player = 1;
            }
        })
        .finish();
        assert!((row.max_ov - 0.3).abs() < 1e-12);
        assert_eq!(row.ov_big, 1);
        assert!((row.enemy_ov - 0.1).abs() < 1e-12);
    }

    #[test]
    fn wall_contact_of_movers_splits_at_the_wall_face_and_depth_is_kept() {
        use Mode::{Idle, Move};
        // The face is at x = 10 (`play`): one mover before it, one inside the gap, one past the
        // gap (still `wallInside`, as `scenarios.js` counts every `x >= 32`), one idle.
        let tick = vec![
            (9.0, 0.0, Move),
            (11.0, 0.0, Move),
            (30.0, 0.0, Move),
            (13.0, 0.0, Idle),
        ];
        let trace = vec![tick.clone(), tick];
        // Every unit's disc touches a wall; the second reaches 0.1 into it.
        let row = play(&trace, |i, s| {
            s.wall_distance = if i == 1 { 0.4 } else { 0.5 };
        })
        .finish();
        assert_eq!(row.wall, 6, "the idle unit's contact is not counted");
        assert_eq!(row.wall_before, 2);
        assert_eq!(row.wall_inside, 4);
        assert!((row.wall_pen - 0.1).abs() < 1e-12);
    }

    #[test]
    fn standing_states_split_their_travel_and_moving_slowly_is_a_stall() {
        use Mode::{Attack, Hold, Idle, Move};
        let trace = vec![
            vec![
                (0.0, 0.0, Idle),
                (5.0, 0.0, Attack),
                (9.0, 0.0, Hold),
                (20.0, 0.0, Move),
            ],
            vec![
                (0.1, 0.0, Idle),
                (5.2, 0.0, Attack),
                (9.0, 0.3, Hold),
                (20.01, 0.0, Move),
            ],
        ];
        let row = play(&trace, |_, _| {}).finish();
        assert!((row.still_idle - 0.1).abs() < 1e-9);
        assert!((row.still_anchored - 0.2).abs() < 1e-9);
        assert!((row.still_hold - 0.3).abs() < 1e-9);
        assert!((row.still_travel - 0.6).abs() < 1e-9);
        // The mover's 0.25 per second is below a quarter of 4.0 on both ticks.
        assert_eq!(row.stuck, 2);
    }

    #[test]
    fn an_anchored_attacker_pushed_past_its_band_counts() {
        use Mode::{Attack, Move};
        let target = EntityId(99);
        let trace = vec![
            vec![(0.0, 0.0, Attack)],
            vec![(0.5, 0.0, Move)],
            vec![(0.6, 0.0, Move)],
        ];
        let row = play(&trace, |_, s| {
            // Band 2.0 round a target at x = -2: in band at 0.0, 2.5 away at 0.5 (past 2.12).
            let d = s.position.0 + 2.0;
            s.target = Some((target, d, 2.0));
        })
        .finish();
        assert_eq!(
            row.pushed_out, 1,
            "only the tick after being in band counts"
        );
    }

    #[test]
    fn an_attacker_stepping_out_of_its_band_is_a_push() {
        use Mode::Attack;
        let target = EntityId(99);
        // The target stands at x = -2; the attacker steps from 0.0 to 0.5 (band 2.0, past 2.12).
        let trace = vec![vec![(0.0, 0.0, Attack)], vec![(0.5, 0.0, Attack)]];
        let row = play(&trace, |_, s| {
            s.target = Some((target, s.position.0 + 2.0, 2.0));
            s.target_at = Some((-2.0, 0.0));
        })
        .finish();
        assert_eq!(row.pushed_out, 1);
        let event = &row.pushed_out_events[0];
        assert_eq!((event.tick, event.unit), (2, 0));
        assert!((event.own_step - 2.5).abs() < 1e-9 && (event.target_step - 2.0).abs() < 1e-9);
        assert!(event.is_push() && !event.walked_out());
    }

    #[test]
    fn an_unanchored_attacker_walking_out_of_its_band_is_no_push() {
        use Mode::Attack;
        let target = EntityId(99);
        let calls = std::cell::Cell::new(0_u32);
        let trace = vec![vec![(0.0, 0.0, Attack)], vec![(0.5, 0.0, Attack)]];
        let row = play(&trace, |_, s| {
            s.target = Some((target, s.position.0 + 2.0, 2.0));
            s.target_at = Some((-2.0, 0.0));
            // Anchored on the first tick, walking (mode no longer `Attack`) on the second.
            s.unanchored = calls.get() > 0;
            calls.set(calls.get() + 1);
        })
        .finish();
        assert_eq!(row.pushed_out, 1);
        let event = &row.pushed_out_events[0];
        assert!(event.walked_out() && !event.is_push());
    }

    #[test]
    fn a_target_walking_out_of_a_standing_attackers_band_is_no_push() {
        use Mode::Attack;
        let target = EntityId(99);
        // The attacker stands at 0.0; the target walks from x = -2 to x = -2.5.
        let trace = vec![vec![(0.0, 0.0, Attack)], vec![(0.0, 0.0, Attack)]];
        let calls = std::cell::Cell::new(0_u32);
        let row = play(&trace, |_, s| {
            let at = if calls.get() == 0 { -2.0 } else { -2.5 };
            calls.set(calls.get() + 1);
            s.target = Some((target, s.position.0 - at, 2.0));
            s.target_at = Some((at, 0.0));
        })
        .finish();
        assert_eq!(row.pushed_out, 1);
        let event = &row.pushed_out_events[0];
        assert!((event.own_step - 2.0).abs() < 1e-9 && (event.target_step - 2.5).abs() < 1e-9);
        assert!(!event.is_push() && !event.own_step_left());
    }

    #[test]
    fn a_clean_room_unit_not_anchored_in_its_band_is_not_pushed_out() {
        use Mode::Move;
        let target = EntityId(99);
        let trace = vec![vec![(0.0, 0.0, Move)], vec![(0.5, 0.0, Move)]];
        let row = play(&trace, |_, s| {
            let d = s.position.0 + 2.0;
            s.target = Some((target, d, 2.0));
            s.unanchored = true;
        })
        .finish();
        assert_eq!(
            row.pushed_out, 0,
            "run.js counts a push-out only in mode attack"
        );
    }

    #[test]
    fn a_side_flip_is_a_change_of_side_within_the_memory() {
        use Mode::Move;
        // Goal far east; the unit veers north, then south: one flip.
        let trace = vec![
            vec![(0.0, 0.0, Move)],
            vec![(0.1, 0.1, Move)],
            vec![(0.2, 0.0, Move)],
            vec![(0.3, 0.0, Move)],
        ];
        let meter = play(&trace, |_, s| s.goal = Some((100.0, 0.0)));
        assert_eq!(meter.finish().flips, 1);
        // The same turns more than 12 ticks apart are no flip.
        let mut long = vec![vec![(0.0, 0.0, Move)], vec![(0.1, 0.1, Move)]];
        for k in 0..13 {
            let x = 0.2 + f64::from(k) * 0.1;
            long.push(vec![(x, 0.1, Move)]);
        }
        long.push(vec![(1.6, 0.0, Move)]);
        assert_eq!(
            play(&long, |_, s| s.goal = Some((100.0, 0.1)))
                .finish()
                .flips,
            0
        );
    }

    #[test]
    fn arrival_needs_an_order_ended_without_giving_up() {
        use Mode::{Idle, Move};
        let trace = vec![
            vec![(0.0, 0.0, Move), (1.0, 0.0, Move)],
            vec![(0.0, 0.0, Idle), (1.0, 0.0, Idle)],
        ];
        let meter = play(&trace, |i, s| s.gave_up = i == 1 && s.mode == Idle);
        assert!(meter.track(0).is_some_and(UnitTrack::arrived));
        assert!(!meter.track(1).is_some_and(UnitTrack::arrived));
    }

    /// Plan Amendment 18: a flyer over a ground unit is no overlap (their layers never meet);
    /// two flyers are paired as two ground units are.
    #[test]
    fn only_bodies_of_one_layer_overlap() {
        let trace = vec![vec![(5.0, 5.0, Mode::Move), (5.2, 5.0, Mode::Move)]; 2];
        let mixed = play(&trace, |i, s| s.air = i == 1);
        assert_eq!(mixed.finish().max_ov, 0.0);
        let air = play(&trace, |_, s| s.air = true);
        assert!(air.finish().max_ov > 0.7);
    }

    #[test]
    fn a_segment_distance_is_to_its_nearest_point() {
        let (a, b) = ((1.0, 0.0), (1.0, 1.0));
        assert!((segment_distance((0.0, 0.5), a, b) - 1.0).abs() < 1e-12);
        assert!((segment_distance((1.0, 3.0), a, b) - 2.0).abs() < 1e-12);
    }
}
