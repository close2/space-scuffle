//! Route-clearance meter of the route trace (plan `2026-11-29-wall-clearance` §6.1, WP0): how
//! close walking ground bodies come to walls, how long they stay there and what turns them round at
//! a wall.
//!
//! # Responsibility
//! After each tick, for every ground body that walks, [`ClearanceMeter::observe`] asks
//! `Pathfinder::wall_contact` for the nearest wall within the body's terrain radius plus
//! [`CLEARANCE_REACH`] under its physical request (true terrain, every structure, no vision), and
//! measures its **clearance**, the distance to that wall less the terrain radius. It then counts:
//! - **M-1 touching**: walking unit-ticks with a clearance of at most [`WALL_PROBE_SLACK`];
//! - **M-2 within the margin**: walking unit-ticks with a clearance below
//!   `sim_map::CORNER_SAFETY_MARGIN`, the route's designed clearance, and their **episodes**,
//!   the maximal runs of consecutive M-2 unit-ticks of one unit;
//! - **M-3 reversals at a wall**: two consecutive achieved steps that reverse
//!   ([`super::blocking::is_reversal`]) where either tick is M-2, split into own-step-caused (`proposal`) and
//!   contact-caused as plan `2026-11-19-crowd-edge-steering` D-5 does;
//! - **M-4 ticks lost** per episode: its length less the ticks its net displacement takes at the
//!   archetype's top speed, never below zero;
//! - the **depth check** of the plan's H-W1: the deepest any observed body lies inside a wall.
//!
//! Each M-2 tick is also classed as the wall-grazing evidence's probe classed it ([`WallClass`]):
//! the unit's own step points into the wall (**aim**), contact pushed the body further into it
//! than its own step (**push**), or neither (**ride**). The probe's counts at clearances below
//! [`EVIDENCE_TOUCH`] and [`EVIDENCE_NEAR`] are kept beside M-1 and M-2 for continuity.
//! Every figure is given per reporting region (named boxes, then "elsewhere"), for the whole
//! map, and per owner.
//!
//! # How it fits
//! A meter of [`super::route::run_route_trace`], beside the wall-overlap meter
//! ([`super::route_overlap`]), whose pattern it follows. Its outputs are new files
//! (`clearance.csv`, `clearance_episodes.csv`, `clearance_summary.md`);
//! the trace's other outputs do not depend on it. The scratch probe of evidence
//! `2026-11-29-wall-grazing` (`~/scratch/wall-grazing/probe/`), ported and tested. The world is
//! read in [`ClearanceMeter::observe`]; the accounting is the pure [`ClearanceMeter::record`],
//! which the tests drive with hand-made samples.
//!
//! # Invariants
//! - The meter only reads the world; its queries use the pathfinder's own scratch buffers, which
//!   no simulation state reads, so recording a battle does not change it.
//! - Floats are used for reporting only; the predicates are the simulation's own fixed-point
//!   ones.
//! - Samples are recorded in tick order; an episode ends at a tick that is not M-2 or at a gap in
//!   the unit's ticks.
//! - Regions are reporting boxes only; they never change what is measured.

use super::blocking::{is_reversal, REVERSAL_MIN_STEP};
use super::route::RouteBox;
use super::{attack_target, to_f64};
use sim_core::SimWorld;
use sim_map::{PathRequestWithVision, CORNER_SAFETY_MARGIN};
use sim_types::{EntityId, MoverType, SimScalar, SimVec2, UnitOrder};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The tangent tolerance, world units (2⁻¹⁴): a body nearer a wall than this only touches it
/// (plan §4.6).
pub const WALL_PROBE_SLACK: f64 = 1.0 / 16_384.0;

/// How far beyond the terrain radius the nearest wall is looked for, world units (the probe's
/// reach). A body with no wall within it has a clearance of at least this much.
pub const CLEARANCE_REACH: f64 = 1.5;

/// The evidence's "touching" clearance, world units: its counts are reported beside M-1.
pub const EVIDENCE_TOUCH: f64 = 0.005;

/// The evidence's "near" clearance, world units (its episode listing): reported beside M-2.
pub const EVIDENCE_NEAR: f64 = 0.01;

/// Normal component of a step, world units per tick, beyond which the probe's classes call it
/// into the wall ([`WallClass`]).
pub const CLASS_TOLERANCE: f64 = 0.001;

/// The route's designed clearance, `sim_map::CORNER_SAFETY_MARGIN`, in world units.
#[must_use]
pub fn margin() -> f64 {
    to_f64(CORNER_SAFETY_MARGIN)
}

/// The reporting regions of evidence `2026-11-29-wall-grazing` §1 on the showcase map, world
/// units, bounds inclusive: the channel of ramp W, the channel of ramp E and the central block.
#[must_use]
pub fn clearance_boxes() -> Vec<RouteBox> {
    let named = |name: &str, min: (f64, f64), max: (f64, f64)| RouteBox {
        name: name.to_owned(),
        min,
        max,
    };
    vec![
        named("ramp_w_channel", (24.5, 6.5), (30.5, 13.0)),
        named("ramp_e_channel", (33.0, 51.0), (39.5, 57.5)),
        named("central_block", (24.0, 24.0), (39.0, 39.0)),
    ]
}

/// What put a body within the margin, as the evidence's probe classed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallClass {
    /// The unit's own step points into the wall by more than [`CLASS_TOLERANCE`].
    Aim,
    /// The achieved step goes further into the wall than the unit's own by more than
    /// [`CLASS_TOLERANCE`]: contact put it there.
    Push,
    /// Neither: the body walks along the wall.
    Ride,
}

impl WallClass {
    /// The class of a step: the unit's own `own` and the achieved `step` (world units per tick) against `normal`, the
    /// unit normal pointing from the wall to the body.
    #[must_use]
    pub fn of(own: (f64, f64), step: (f64, f64), normal: (f64, f64)) -> Self {
        let dot = |v: (f64, f64)| v.0 * normal.0 + v.1 * normal.1;
        let into = dot(own);
        if into < -CLASS_TOLERANCE {
            Self::Aim
        } else if dot(step) >= into - CLASS_TOLERANCE {
            Self::Ride
        } else {
            Self::Push
        }
    }

    /// The class's name in the outputs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Aim => "aim",
            Self::Push => "push",
            Self::Ride => "ride",
        }
    }
}

/// What a unit's motion follows, read from its orders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TaskKind {
    /// A walk to a point: no attack target and no follow order.
    Walk,
    /// A pursuit of an attack target (the order's, or the acquired one).
    Chase,
    /// A follow order (`UnitOrder::Follow`).
    Follow,
}

impl TaskKind {
    /// The kind's name in the outputs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Walk => "walk",
            Self::Chase => "chase",
            Self::Follow => "follow",
        }
    }
}

/// One observed ground unit-tick: the input of the accounting.
#[derive(Debug, Clone, PartialEq)]
pub struct ClearanceSample {
    /// The tick just stepped.
    pub tick: u32,
    /// Raw entity ID.
    pub entity: u32,
    /// Owner slot.
    pub owner: u8,
    /// Archetype slug.
    pub unit: String,
    /// What its motion follows.
    pub task: TaskKind,
    /// Centre after the tick, world units.
    pub position: (f64, f64),
    /// Achieved step of the tick (`position − pos_at_tick_start`), world units per tick.
    pub step: (f64, f64),
    /// The unit's own step before contact (`Entity::own_velocity`), world units per tick.
    pub own: (f64, f64),
    /// Clearance at the terrain radius, world units (negative inside a wall); `None` when no wall
    /// lies within [`CLEARANCE_REACH`] of the disc.
    pub clearance: Option<f64>,
    /// Unit normal from the nearest wall point to the centre (the edge's open-side normal for a
    /// centre on the wall); zero without a wall.
    pub normal: (f64, f64),
    /// The archetype's top speed, world units per tick.
    pub top_speed: f64,
}

impl ClearanceSample {
    /// Whether the unit walked this tick: a non-zero step of its own, or an achieved step longer than
    /// [`REVERSAL_MIN_STEP`].
    #[must_use]
    pub fn walking(&self) -> bool {
        self.own != (0.0, 0.0) || self.step.0.hypot(self.step.1) > REVERSAL_MIN_STEP
    }

    /// Whether the unit-tick is M-2: walking with a clearance below the margin.
    #[must_use]
    pub fn within_margin(&self) -> bool {
        self.walking() && self.clearance.is_some_and(|c| c < margin())
    }
}

/// The figures of one region, the whole map or one owner.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ClearanceFigures {
    /// Walking unit-ticks.
    pub walking: u32,
    /// M-1: walking unit-ticks with a clearance of at most [`WALL_PROBE_SLACK`].
    pub touching: u32,
    /// Walking unit-ticks with a clearance below [`EVIDENCE_TOUCH`].
    pub under_touch: u32,
    /// Walking unit-ticks with a clearance below [`EVIDENCE_NEAR`].
    pub under_near: u32,
    /// M-2: walking unit-ticks with a clearance below the margin.
    pub within_margin: u32,
    /// M-2 unit-ticks per class: aim, push, ride.
    pub margin_classes: [u32; 3],
    /// Unit-ticks below [`EVIDENCE_TOUCH`] per class: aim, push, ride (the evidence's table).
    pub touch_classes: [u32; 3],
    /// Episodes that started here.
    pub episodes: u32,
    /// The longest episode that started here: `(length, entity, last tick)`.
    pub longest: Option<(u32, u32, u32)>,
    /// M-3: reversals at a wall.
    pub reversals: u32,
    /// M-3 reversals whose own steps reversed too.
    pub proposal_reversals: u32,
    /// M-4: ticks lost over the episodes that started here.
    pub ticks_lost: f64,
}

impl ClearanceFigures {
    fn count_tick(&mut self, sample: &ClearanceSample, class: Option<WallClass>) {
        self.walking += 1;
        let Some(clearance) = sample.clearance else {
            return;
        };
        self.touching += u32::from(clearance <= WALL_PROBE_SLACK);
        self.under_touch += u32::from(clearance < EVIDENCE_TOUCH);
        self.under_near += u32::from(clearance < EVIDENCE_NEAR);
        if let Some(class) = class {
            self.within_margin += 1;
            self.margin_classes[class_index(class)] += 1;
            if clearance < EVIDENCE_TOUCH {
                self.touch_classes[class_index(class)] += 1;
            }
        }
    }

    fn count_episode(&mut self, episode: &Episode) {
        self.episodes += 1;
        self.ticks_lost += episode.ticks_lost;
        if self
            .longest
            .is_none_or(|(length, ..)| episode.length > length)
        {
            self.longest = Some((episode.length, episode.entity, episode.end_tick));
        }
    }
}

const fn class_index(class: WallClass) -> usize {
    match class {
        WallClass::Aim => 0,
        WallClass::Push => 1,
        WallClass::Ride => 2,
    }
}

/// A maximal run of consecutive M-2 unit-ticks of one unit.
#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    /// Raw entity ID.
    pub entity: u32,
    /// Owner slot.
    pub owner: u8,
    /// Archetype slug.
    pub unit: String,
    /// The unit's task at the first tick.
    pub task: TaskKind,
    /// Index of the region of the first tick (the number of boxes for "elsewhere").
    pub region: usize,
    /// First tick.
    pub start_tick: u32,
    /// Last tick.
    pub end_tick: u32,
    /// Ticks in the run.
    pub length: u32,
    /// Centre before the first tick's step, world units.
    pub from: (f64, f64),
    /// Centre after the last tick, world units.
    pub to: (f64, f64),
    /// The archetype's top speed, world units per tick.
    pub top_speed: f64,
    /// M-4: `max(0, length − |to − from| ÷ top_speed)`.
    pub ticks_lost: f64,
    /// The least clearance in the run, world units.
    pub min_clearance: f64,
    /// Ticks per class (aim, push, ride).
    pub classes: [u32; 3],
}

impl Episode {
    fn open(sample: &ClearanceSample, region: usize) -> Self {
        Self {
            entity: sample.entity,
            owner: sample.owner,
            unit: sample.unit.clone(),
            task: sample.task,
            region,
            start_tick: sample.tick,
            end_tick: sample.tick,
            length: 0,
            from: (
                sample.position.0 - sample.step.0,
                sample.position.1 - sample.step.1,
            ),
            to: sample.position,
            top_speed: sample.top_speed,
            ticks_lost: 0.0,
            min_clearance: f64::INFINITY,
            classes: [0; 3],
        }
    }

    fn extend(&mut self, sample: &ClearanceSample, class: Option<WallClass>) {
        self.length += 1;
        self.end_tick = sample.tick;
        self.to = sample.position;
        if let Some(clearance) = sample.clearance {
            self.min_clearance = self.min_clearance.min(clearance);
        }
        if let Some(class) = class {
            self.classes[class_index(class)] += 1;
        }
    }

    fn close(mut self) -> Self {
        if self.top_speed > 0.0 {
            let net = (self.to.0 - self.from.0).hypot(self.to.1 - self.from.1);
            self.ticks_lost = (f64::from(self.length) - net / self.top_speed).max(0.0);
        }
        self
    }
}

/// One unit-tick listed in `clearance.csv`: M-2 or reversing at a wall.
#[derive(Debug, Clone, PartialEq)]
pub struct ClearanceRow {
    /// The sample.
    pub sample: ClearanceSample,
    /// Index of its region.
    pub region: usize,
    /// Its class, for an M-2 tick.
    pub class: Option<WallClass>,
    /// `Some(whether its own steps reversed)` for a counted M-3 reversal.
    pub reversal: Option<bool>,
}

/// A unit's state between ticks.
#[derive(Debug, Clone)]
struct UnitState {
    tick: u32,
    step: (f64, f64),
    own: (f64, f64),
    within_margin: bool,
    margin_run: Option<Episode>,
}

/// Accumulates the clearance figures tick by tick ([`Self::observe`]), then hands them over as a
/// [`ClearanceReport`] ([`Self::finish`]).
#[derive(Debug, Clone)]
pub struct ClearanceMeter {
    boxes: Vec<RouteBox>,
    units: BTreeMap<u32, UnitState>,
    regions: Vec<ClearanceFigures>,
    whole: ClearanceFigures,
    owners: BTreeMap<u8, ClearanceFigures>,
    episodes: Vec<Episode>,
    rows: Vec<ClearanceRow>,
    deepest: Option<(f64, u32, u32, (f64, f64))>,
}

impl ClearanceMeter {
    /// A meter reporting on `boxes` (in order, then "elsewhere").
    #[must_use]
    pub fn new(boxes: Vec<RouteBox>) -> Self {
        let regions = vec![ClearanceFigures::default(); boxes.len() + 1];
        Self {
            boxes,
            units: BTreeMap::new(),
            regions,
            whole: ClearanceFigures::default(),
            owners: BTreeMap::new(),
            episodes: Vec::new(),
            rows: Vec::new(),
            deepest: None,
        }
    }

    /// The index of the region of `point` (world units): the first box that contains it, else
    /// the number of boxes ("elsewhere").
    #[must_use]
    pub fn region_of(&self, point: (f64, f64)) -> usize {
        self.boxes
            .iter()
            .position(|area| area.contains(point))
            .unwrap_or(self.boxes.len())
    }

    /// Measures every ground body of `world` after tick `tick` and records it.
    pub fn observe(&mut self, world: &mut SimWorld, tick: u32) {
        for body in ground_bodies(world) {
            let sample = Self::measure(world, tick, body);
            self.record(sample);
        }
    }

    /// The sample of one body: its step and its clearance.
    fn measure(world: &mut SimWorld, tick: u32, body: Body) -> ClearanceSample {
        let wall = nearest_wall(world, body.position, body.radius, CLEARANCE_REACH);
        let clearance = wall.map(|(clearance, _)| clearance);
        ClearanceSample {
            tick,
            entity: body.id.0,
            owner: body.owner,
            unit: body.unit,
            task: body.task,
            position: point(body.position),
            step: body.step,
            own: body.own,
            clearance,
            normal: wall.map_or((0.0, 0.0), |(_, normal)| normal),
            top_speed: body.top_speed,
        }
    }

    /// Accounts one unit-tick. Samples must come in tick order; within a tick, in any order.
    pub fn record(&mut self, sample: ClearanceSample) {
        let region = self.region_of(sample.position);
        if let Some(clearance) = sample.clearance {
            let depth = -clearance;
            if depth > 0.0 && self.deepest.is_none_or(|(deepest, ..)| depth > deepest) {
                self.deepest = Some((depth, sample.entity, sample.tick, sample.position));
            }
        }
        let mut state = self.take_state(&sample);
        let walking = sample.walking();
        let within = sample.within_margin();
        let class = within.then(|| WallClass::of(sample.own, sample.step, sample.normal));
        let reversal = state.as_ref().and_then(|last| {
            (last.tick + 1 == sample.tick
                && (last.within_margin || within)
                && is_reversal(last.step, sample.step))
            .then(|| is_reversal(last.own, sample.own))
        });
        if walking {
            self.figures(region, sample.owner, |f| f.count_tick(&sample, class));
        }
        if let Some(proposal) = reversal {
            self.figures(region, sample.owner, |f| {
                f.reversals += 1;
                f.proposal_reversals += u32::from(proposal);
            });
        }
        let margin_run = state.as_mut().and_then(|s| s.margin_run.take());
        let margin_run = self.advance(margin_run, within, &sample, class);
        self.units.insert(
            sample.entity,
            UnitState {
                tick: sample.tick,
                step: sample.step,
                own: sample.own,
                within_margin: within,
                margin_run,
            },
        );
        if within || reversal.is_some() {
            self.rows.push(ClearanceRow {
                sample,
                region,
                class,
                reversal,
            });
        }
    }

    /// The unit's state from its previous tick; runs broken by a gap are closed first.
    fn take_state(&mut self, sample: &ClearanceSample) -> Option<UnitState> {
        let mut state = self.units.remove(&sample.entity)?;
        if state.tick + 1 != sample.tick {
            if let Some(run) = state.margin_run.take() {
                self.close(run);
            }
        }
        Some(state)
    }

    /// Extends `run` with `sample` when `active`, opens one when none is open, and closes it
    /// otherwise.
    fn advance(
        &mut self,
        run: Option<Episode>,
        active: bool,
        sample: &ClearanceSample,
        class: Option<WallClass>,
    ) -> Option<Episode> {
        if !active {
            if let Some(run) = run {
                self.close(run);
            }
            return None;
        }
        let mut run = run.unwrap_or_else(|| Episode::open(sample, self.region_of(sample.position)));
        run.extend(sample, class);
        Some(run)
    }

    fn close(&mut self, run: Episode) {
        let run = run.close();
        self.figures(run.region, run.owner, |f| f.count_episode(&run));
        self.episodes.push(run);
    }

    /// Applies `change` to the figures of `region`, of the whole map and of `owner`.
    fn figures(&mut self, region: usize, owner: u8, change: impl Fn(&mut ClearanceFigures)) {
        if let Some(figures) = self.regions.get_mut(region) {
            change(figures);
        }
        change(&mut self.whole);
        change(self.owners.entry(owner).or_default());
    }

    /// Closes every open run and hands the figures over.
    #[must_use]
    pub fn finish(mut self) -> ClearanceReport {
        let open: Vec<UnitState> = std::mem::take(&mut self.units).into_values().collect();
        for state in open {
            if let Some(run) = state.margin_run {
                self.close(run);
            }
        }
        self.episodes.sort_by_key(|e| (e.start_tick, e.entity));
        let mut names: Vec<String> = self.boxes.iter().map(|b| b.name.clone()).collect();
        names.push("elsewhere".to_owned());
        ClearanceReport {
            regions: names.into_iter().zip(self.regions).collect(),
            whole: self.whole,
            owners: self.owners.into_iter().collect(),
            episodes: self.episodes,
            rows: self.rows,
            deepest: self.deepest,
        }
    }
}

/// What the meter measured over a run.
#[derive(Debug, Clone, PartialEq)]
pub struct ClearanceReport {
    /// Per region, in box order then "elsewhere": its name and figures.
    pub regions: Vec<(String, ClearanceFigures)>,
    /// The whole map.
    pub whole: ClearanceFigures,
    /// Per owner slot, ascending.
    pub owners: Vec<(u8, ClearanceFigures)>,
    /// Every episode, in start tick then entity order.
    pub episodes: Vec<Episode>,
    /// Every unit-tick listed in `clearance.csv`, in tick order.
    pub rows: Vec<ClearanceRow>,
    /// The deepest body inside a wall: `(depth, entity, tick, position)`, world units.
    pub deepest: Option<(f64, u32, u32, (f64, f64))>,
}

/// One ground body as the meter reads it from the world.
struct Body {
    id: EntityId,
    owner: u8,
    unit: String,
    task: TaskKind,
    position: SimVec2,
    step: (f64, f64),
    own: (f64, f64),
    radius: SimScalar,
    top_speed: f64,
}

/// Every living, mobile, unloaded and undisplaced ground body of `world`, in entity order (the
/// bodies the wall-overlap meter measures).
fn ground_bodies(world: &SimWorld) -> Vec<Body> {
    let mut bodies = Vec::new();
    for (id, entity) in &world.entities {
        if entity.is_immobile
            || !entity.is_alive()
            || entity.is_loaded_in_transport()
            || entity.displacement.is_some()
        {
            continue;
        }
        let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
            continue;
        };
        if entity.locomotion(arch).mover_type != MoverType::Ground {
            continue;
        }
        let task = if matches!(entity.order_queue.front(), Some(UnitOrder::Follow { .. })) {
            TaskKind::Follow
        } else if attack_target(entity).is_some() {
            TaskKind::Chase
        } else {
            TaskKind::Walk
        };
        let step = entity.position - entity.pos_at_tick_start;
        bodies.push(Body {
            id: *id,
            owner: entity.owner.0,
            unit: arch.slug.clone(),
            task,
            position: entity.position,
            step: point(step),
            own: point(entity.own_velocity),
            radius: entity.locomotion(arch).terrain_radius,
            top_speed: to_f64(entity.locomotion(arch).max_speed),
        });
    }
    bodies
}

/// The physical request of a body's disc of `radius` at `at`: true terrain, every structure, no
/// vision.
fn physical(at: SimVec2, radius: SimScalar) -> PathRequestWithVision<'static> {
    PathRequestWithVision {
        start: at,
        goal: at,
        radius,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
        class: sim_map::TerrainClass::GROUND,
    }
}

/// The clearance of a disc of terrain radius `radius` at `at`, world units, and the unit normal
/// from the nearest wall point to `at`; `None` when no wall lies within `radius + reach`.
fn nearest_wall(
    world: &mut SimWorld,
    at: SimVec2,
    radius: SimScalar,
    reach: f64,
) -> Option<(f64, (f64, f64))> {
    let request = physical(at, radius + SimScalar::from_num(reach));
    let contact = world.pathfinder.wall_contact(&world.map, &request, at)?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "reporting only: the clearance drives no simulation decision"
    )]
    let distance = (contact.distance_sq as f64).sqrt() / 4_294_967_296.0;
    let away = point(at - contact.point);
    let length = away.0.hypot(away.1);
    let normal = if length > 0.0 {
        (away.0 / length, away.1 / length)
    } else {
        point(contact.normal)
    };
    Some((distance - to_f64(radius), normal))
}

fn point(v: SimVec2) -> (f64, f64) {
    (to_f64(v.x), to_f64(v.y))
}

/// `clearance.csv`: one row per M-2 unit-tick or M-3 reversal. Clearance and steps in world units (per tick), six decimals.
#[must_use]
pub fn clearance_csv(report: &ClearanceReport) -> String {
    let mut out = String::from(
        "tick,entity,owner,unit,task,region,x,y,step_x,step_y,own_x,own_y,clearance,\
         class,touching,reversal\n",
    );
    for row in &report.rows {
        let s = &row.sample;
        let clearance = s.clearance.map_or_else(String::new, |c| format!("{c:.6}"));
        let touching = s.walking() && s.clearance.is_some_and(|c| c <= WALL_PROBE_SLACK);
        let reversal = row
            .reversal
            .map_or("", |proposal| if proposal { "proposal" } else { "contact" });
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{:.4},{:.4},{:.6},{:.6},{:.6},{:.6},{clearance},{},{touching},{reversal}",
            s.tick,
            s.entity,
            s.owner,
            s.unit,
            s.task.name(),
            region_name(report, row.region),
            s.position.0,
            s.position.1,
            s.step.0,
            s.step.1,
            s.own.0,
            s.own.1,
            row.class.map_or("", WallClass::name),
        );
    }
    out
}

/// `clearance_episodes.csv`: one row per episode.
#[must_use]
pub fn episodes_csv(report: &ClearanceReport) -> String {
    let mut out = String::from(
        "entity,owner,unit,task,region,start_tick,end_tick,length,from_x,from_y,to_x,to_y,\
         ticks_lost,min_clearance,aim,push,ride\n",
    );
    for e in &report.episodes {
        let min = if e.min_clearance.is_finite() {
            format!("{:.6}", e.min_clearance)
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{:.4},{:.4},{:.4},{:.4},{:.2},{min},{},{},{}",
            e.entity,
            e.owner,
            e.unit,
            e.task.name(),
            region_name(report, e.region),
            e.start_tick,
            e.end_tick,
            e.length,
            e.from.0,
            e.from.1,
            e.to.0,
            e.to.1,
            e.ticks_lost,
            e.classes[0],
            e.classes[1],
            e.classes[2],
        );
    }
    out
}

fn region_name(report: &ClearanceReport, region: usize) -> &str {
    report.regions.get(region).map_or("", |(name, _)| name)
}

/// `clearance_summary.md`: the figures per region and the whole map, per owner, and the
/// depth check.
#[must_use]
pub fn clearance_markdown(report: &ClearanceReport) -> String {
    let mut out = format!(
        "Margin {:.3}; touching at clearance ≤ {WALL_PROBE_SLACK:.3e} (M-1); evidence counts below \
         {EVIDENCE_TOUCH} and {EVIDENCE_NEAR}. World units, 25 Hz ticks.\n\n",
        margin()
    );
    out.push_str(&figures_table(
        "Region",
        report
            .regions
            .iter()
            .map(|(name, figures)| (name.clone(), *figures))
            .chain([("whole map".to_owned(), report.whole)]),
    ));
    out.push('\n');
    out.push_str(&figures_table(
        "Owner",
        report.owners.iter().map(|(o, f)| (o.to_string(), *f)),
    ));
    out.push('\n');
    let deepest = report.deepest.map_or_else(
        || "none".to_owned(),
        |(depth, entity, tick, (x, y))| {
            format!("{depth:.3e} (entity {entity}, tick {tick}, ({x:.2}, {y:.2}))")
        },
    );
    let _ = writeln!(out, "\nDeepest body inside a wall (H-W1): {deepest}.");
    out
}

fn figures_table(label: &str, rows: impl Iterator<Item = (String, ClearanceFigures)>) -> String {
    let mut out = format!(
        "| {label} | Walking | M-1 touching | < {EVIDENCE_TOUCH} | < {EVIDENCE_NEAR} | M-2 margin | \
         M-2 aim / push / ride | < {EVIDENCE_TOUCH} aim / push / ride | Episodes | Longest \
         (unit, last tick) | M-3 reversals (proposal / contact) | M-4 ticks lost |\n\
         |---|---:|---:|---:|---:|---:|---|---|---:|---|---|---:|\n"
    );
    for (name, f) in rows {
        let longest = f.longest.map_or_else(
            || "—".to_owned(),
            |(length, entity, tick)| format!("{length} ({entity}, {tick})"),
        );
        let classes = |c: [u32; 3]| format!("{} / {} / {}", c[0], c[1], c[2]);
        let _ = writeln!(
            out,
            "| {name} | {} | {} | {} | {} | {} | {} | {} | {} | {longest} | {} ({} / {}) | {:.1} |",
            f.walking,
            f.touching,
            f.under_touch,
            f.under_near,
            f.within_margin,
            classes(f.margin_classes),
            classes(f.touch_classes),
            f.episodes,
            f.reversals,
            f.proposal_reversals,
            f.reversals - f.proposal_reversals,
            f.ticks_lost
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(tick: u32, x: f64, step: (f64, f64), clearance: f64) -> ClearanceSample {
        ClearanceSample {
            tick,
            entity: 4,
            owner: 1,
            unit: "u".to_owned(),
            task: TaskKind::Walk,
            position: (x, 10.0),
            step,
            own: step,
            clearance: Some(clearance),
            normal: (0.0, 1.0),
            top_speed: 0.1,
        }
    }

    #[test]
    fn the_classes_are_the_probes() {
        let normal = (0.0, 1.0);
        assert_eq!(
            WallClass::of((0.1, -0.01), (0.1, 0.0), normal),
            WallClass::Aim
        );
        assert_eq!(
            WallClass::of((0.1, 0.0), (0.1, -0.01), normal),
            WallClass::Push
        );
        assert_eq!(
            WallClass::of((0.1, 0.0), (0.1, 0.0), normal),
            WallClass::Ride
        );
    }

    #[test]
    fn a_gap_in_a_units_ticks_ends_its_episode() {
        let mut meter = ClearanceMeter::new(Vec::new());
        for tick in [0, 1, 2, 5, 6] {
            meter.record(sample(tick, f64::from(tick) * 0.1, (0.1, 0.0), 0.01));
        }
        let report = meter.finish();
        let lengths: Vec<(u32, u32)> = report
            .episodes
            .iter()
            .map(|e| (e.start_tick, e.length))
            .collect();
        assert_eq!(lengths, [(0, 3), (5, 2)]);
        assert_eq!(report.whole.episodes, 2);
        assert_eq!(report.whole.longest, Some((3, 4, 2)));
    }

    #[test]
    fn a_standing_unit_is_not_walking_and_never_within_the_margin() {
        let mut still = sample(0, 1.0, (0.0, 0.0), 0.0);
        assert!(!still.walking());
        assert!(!still.within_margin());
        still.own = (0.0, 0.001);
        assert!(still.walking());
        assert!(still.within_margin());
    }

    #[test]
    fn the_csvs_list_rows_and_episodes() {
        let mut meter = ClearanceMeter::new(clearance_boxes());
        let mut first = sample(3, 25.0, (0.1, 0.0), 0.0);
        first.position = (25.0, 10.0);
        meter.record(first);
        let report = meter.finish();
        assert_eq!(
            clearance_csv(&report).lines().nth(1),
            Some(
                "3,4,1,u,walk,ramp_w_channel,25.0000,10.0000,0.100000,0.000000,0.100000,\
                 0.000000,0.000000,ride,true,"
            )
        );
        let episodes = episodes_csv(&report);
        assert_eq!(episodes.lines().count(), 2, "{episodes}");
        assert!(episodes.contains("\n4,1,u,walk,ramp_w_channel,3,3,1,"));
        assert!(clearance_markdown(&report).contains("Deepest body inside a wall"));
    }
}
