//! The prototype's scenario builders, ported: every scene of `scenarios.js` as data.
//!
//! # Responsibility
//! [`build`] turns a builder name and its parameters into a [`Scene`]: the map size, the walls
//! and rocks, the structures (placed at the start or dropped later), the units with their types,
//! owners and positions, the orders (the opening and any scripted later ones), the tick bound,
//! the units under test and what the scene watches ([`Watch`]). The builders are those of
//! `tools/prototypes/movement/scenarios.js` (plan `2026-12-20-cleanroom-movement` §9.1): the
//! seven families `blocked`, `choke`, `surround`, `firing`, `headon`, `unreach`, `fog`, the scale
//! scene `crowd400` and the adversarial list `t_*` of CR-§7.1, each with the prototype's parameter
//! names and defaults, units added in the prototype's order (so entity ids follow it) and spawn
//! jitter drawn from the same generator in the same order ([`super::rng::Mulberry32`]).
//!
//! # How it fits
//! A [`Scene`] is pure data; [`super::world`] builds its world and [`super::run`] plays it. The
//! lattice the scenes live on: unit positions and goals are rounded to 1/4096 of a world unit,
//! the prototype's own snap (`q`), which a `SimScalar` holds exactly; walls are rasterised on the
//! quarter-cell lattice exactly as the prototype's `Grid.rect` rasterises them (half-up rounding
//! of `x / 0.25`, clipped to the map), which is the fine grid of D-6 and the lattice
//! `sim_map::footprint` places outlines on. The prototype's half-unit border is the map edge, and
//! a round rock is an octagon on the quarter-cell lattice ([`Rock`]); evidence
//! `2026-12-20-cleanroom-movement` §1 records each such rounding.
//!
//! # Invariants
//! - A scene is a function of `(builder, params)` and the type table; nothing else is read.
//! - Units appear in [`Scene::units`] in the prototype's `sim.add` order.
//! - Every order of [`Scene::orders`] takes effect on the tick after its `after_tick`, as an order
//!   the prototype gives inside `done()` at that tick takes effect on its next `step()`; the
//!   opening's `after_tick` is 0.
//! - Trigonometry (`blocked`'s `angle`) uses the platform's `f64` `sin`/`cos`; a last-bit
//!   difference from Node.js can only move a position across a 1/4096 rounding boundary.

#![expect(
    clippy::many_single_char_names,
    reason = "a line-by-line port of scenarios.js keeps its short names (p, n, m, b, x, y) so the \
              two read side by side"
)]

use super::rng::Mulberry32;
use super::types::TypeTable;
use crate::harness::HarnessError;
use sim_map::RampDir;

/// Raw units of a 1/4096 world-unit step in a `SimScalar` (Q32.32): 2^20.
pub const Q_SHIFT: u32 = 20;

/// Positions per world unit of the prototype's snap (`Q = 4096`).
pub const Q: f64 = 4096.0;

/// Quarter cells per world unit (the prototype's `CS = 0.25`, plan D-6).
pub const QUARTERS: i64 = 4;

/// A parameter value of a builder: the prototype passes numbers, flags and type names.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A number.
    Num(f64),
    /// A flag.
    Bool(bool),
    /// A type name or mode word.
    Text(String),
}

/// A builder's parameters, in the order given (the prototype's object literal), as `key, value`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Params(pub Vec<(String, Value)>);

impl Params {
    /// No parameters: every builder default applies.
    #[must_use]
    pub const fn none() -> Self {
        Self(Vec::new())
    }

    /// These parameters with `key` set to a number.
    #[must_use]
    pub fn num(mut self, key: &str, value: f64) -> Self {
        self.0.push((key.to_owned(), Value::Num(value)));
        self
    }

    /// These parameters with `key` set to a flag.
    #[must_use]
    pub fn flag(mut self, key: &str, value: bool) -> Self {
        self.0.push((key.to_owned(), Value::Bool(value)));
        self
    }

    /// These parameters with `key` set to a word.
    #[must_use]
    pub fn text(mut self, key: &str, value: &str) -> Self {
        self.0.push((key.to_owned(), Value::Text(value.to_owned())));
        self
    }

    fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The number `key`, or `default`.
    #[must_use]
    pub fn number(&self, key: &str, default: f64) -> f64 {
        match self.get(key) {
            Some(Value::Num(v)) => *v,
            _ => default,
        }
    }

    /// The count `key` (a whole number in the prototype), or `default`.
    #[must_use]
    pub fn count(&self, key: &str, default: usize) -> usize {
        match self.get(key) {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "counts are small whole numbers drawn by `I(a, b)`; a negative is 0"
            )]
            Some(Value::Num(v)) => v.max(0.0) as usize,
            _ => default,
        }
    }

    /// The flag `key`, or `default`.
    #[must_use]
    pub fn boolean(&self, key: &str, default: bool) -> bool {
        match self.get(key) {
            Some(Value::Bool(v)) => *v,
            _ => default,
        }
    }

    /// The word `key`, or `default`.
    #[must_use]
    pub fn word<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        match self.get(key) {
            Some(Value::Text(v)) => v,
            _ => default,
        }
    }

    /// The parameters as the prototype's `JSON.stringify` prints them.
    #[must_use]
    pub fn to_json(&self) -> String {
        let fields: Vec<String> = self
            .0
            .iter()
            .map(|(k, v)| match v {
                Value::Num(n) => format!("\"{k}\":{n}"),
                Value::Bool(b) => format!("\"{k}\":{b}"),
                Value::Text(t) => format!("\"{k}\":\"{t}\""),
            })
            .collect();
        format!("{{{}}}", fields.join(","))
    }
}

/// A rectangle of the quarter-cell lattice, `[x0, x1) × [y0, y1)` in quarter cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuarterRect {
    /// West edge, quarter cells.
    pub x0: i64,
    /// South edge, quarter cells.
    pub y0: i64,
    /// East edge, quarter cells.
    pub x1: i64,
    /// North edge, quarter cells.
    pub y1: i64,
}

impl QuarterRect {
    /// Whether every edge lies on a cell boundary.
    #[must_use]
    pub const fn whole_cells(self) -> bool {
        self.x0 % QUARTERS == 0
            && self.y0 % QUARTERS == 0
            && self.x1 % QUARTERS == 0
            && self.y1 % QUARTERS == 0
    }
}

/// The prototype's `Math.round(v / CS)`: half-up rounding to quarter cells.
#[must_use]
pub fn to_quarter(v: f64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "scene coordinates are below 2^20 quarter cells"
    )]
    let quarter = (v * 4.0 + 0.5).floor() as i64;
    quarter
}

/// The prototype's `q(v)`: half-up rounding to 1/4096 of a world unit, as an integer count.
#[must_use]
pub fn to_q(v: f64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "scene coordinates are below 2^20 world units"
    )]
    let snapped = (v * Q + 0.5).floor() as i64;
    snapped
}

/// A round rock of the prototype (`Grid.circle`): every fine cell whose centre lies within
/// `radius` of the centre is blocked. The world places it as an octagon on the quarter-cell
/// lattice ([`super::world::rock_outline`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rock {
    /// Centre, world units.
    pub centre: (f64, f64),
    /// Radius, world units.
    pub radius: f64,
}

/// A structure of the prototype (`sim.addStruct`): an obstacle placed at the start or dropped on
/// the map later, known at once to every player or revealed by sight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneStructure {
    /// Its rectangle; whole cells in every prototype scene.
    pub rect: QuarterRect,
    /// Placed after this tick (0: at the start, before the first tick).
    pub after_tick: u32,
    /// Whether every player knows it at once (`knownTo` both players); otherwise player 0 learns
    /// it by sight.
    pub known: bool,
}

/// One unit of a scene.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneUnit {
    /// Its prototype type name.
    pub kind: String,
    /// Its owner (0 or 1).
    pub player: u8,
    /// Its position in 1/4096 world units.
    pub at: (i64, i64),
    /// A life that replaces the type's (`surround`'s mortal targets).
    pub life: Option<f64>,
}

/// What an order tells its units to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Walk to a point (1/4096 world units).
    Move {
        /// The goal.
        to: (i64, i64),
    },
    /// Attack-move to a point (1/4096 world units).
    AttackMove {
        /// The goal.
        to: (i64, i64),
    },
    /// Attack the unit with this scene index.
    Attack {
        /// The target's index in [`Scene::units`].
        target: usize,
    },
    /// Hold Position.
    Hold,
    /// Follow the unit with this scene index (plan Amendment 11 (b) item 5).
    Follow {
        /// The followed unit's index in [`Scene::units`].
        target: usize,
    },
}

/// One group order of a scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneOrder {
    /// Given after this tick (0: the opening).
    pub after_tick: u32,
    /// The ordered units' indices in [`Scene::units`]; all of one owner.
    pub units: Vec<usize>,
    /// What they are told.
    pub command: Command,
}

/// What a scene watches to decide when it is done and to report its own columns (the
/// prototype's `done()` and `check()`), with the units' indices in [`Scene::units`].
#[derive(Debug, Clone, PartialEq)]
pub enum Watch {
    /// `blocked`: one unit past a line of friends; `posts` the line, `attack` whether it attacks
    /// a target instead of walking, `direct` the straight distance (world units).
    Blocked {
        /// The unit under test.
        unit: usize,
        /// The line of friends.
        posts: Vec<usize>,
        /// Whether its order is an attack.
        attack: bool,
        /// The straight distance its path is compared with.
        direct: f64,
    },
    /// `choke` and `crowd400`: units through a gap whose east face is at `exit_x`; `flow` whether
    /// the scene reports flow and the passing tick (`choke`) or only the count (`crowd400`).
    Through {
        /// The units.
        units: Vec<usize>,
        /// The gap's east face, world units.
        exit_x: f64,
        /// Whether to report flow and the passing tick.
        flow: bool,
    },
    /// `surround`: melee units against `foes`; `mortal` targets die, ending the scene.
    Surround {
        /// The attackers.
        units: Vec<usize>,
        /// The targets.
        foes: Vec<usize>,
        /// Whether the targets can die.
        mortal: bool,
    },
    /// `firing`: a firing line with a holding friend in the way.
    Firing {
        /// The attackers.
        units: Vec<usize>,
        /// The holding friend.
        holder: usize,
    },
    /// Scenes whose units are done when every one has arrived or stopped moving: `headon`,
    /// `t_corridor`, `t_spam` (after `idle_after`), `t_enemies`, `t_rock`, `t_xcross`.
    Arrive {
        /// The units.
        units: Vec<usize>,
        /// Ticks before which the scene is never done (`t_spam`'s 210).
        idle_after: u32,
        /// `t_xcross`: the straight length and the free-run ticks to report.
        cross: Option<(f64, u32)>,
    },
    /// `unreach`: a unit attacking a target it cannot reach into range.
    Unreach {
        /// The unit.
        unit: usize,
        /// The target.
        target: usize,
    },
    /// `fog` and `t_drop`: units marching while a structure appears on their route.
    Fog {
        /// The units.
        units: Vec<usize>,
        /// Whether to report the tick player 0 learnt of the structure.
        reveal: bool,
    },
    /// `t_pocket`: one unit past a pocket of holding friends.
    Pocket {
        /// The unit.
        unit: usize,
        /// The holders.
        holders: Vec<usize>,
    },
    /// `t_plug`: a corridor plugged by holders; nobody can pass.
    Plug {
        /// The units.
        units: Vec<usize>,
    },
    /// `t_sleeper`: idle friends in a one-unit corridor.
    Sleeper {
        /// The walkers.
        units: Vec<usize>,
        /// The idle friends.
        sleepers: Vec<usize>,
    },
    /// `t_chase`: melee units chasing targets that walk away.
    Chase {
        /// The attackers.
        units: Vec<usize>,
        /// The fleeing targets.
        foes: Vec<usize>,
    },
    /// `p2_follow` (plan Amendment 11 (b) item 5): followers of a lead that walks `legs` in
    /// turn, each leg ordered once the lead has arrived at the one before.
    Follow {
        /// The lead.
        lead: usize,
        /// The followers.
        followers: Vec<usize>,
        /// The lead's goals, 1/4096 world units; the first is ordered at the opening.
        legs: Vec<(i64, i64)>,
    },
    /// `p2_patrol` (Amendment 11 (b) item 5): a group ordered back and forth between two ends,
    /// the next leg once every unit stands, `legs` legs in all.
    Patrol {
        /// The units.
        units: Vec<usize>,
        /// The two ends, 1/4096 world units; the first is ordered at the opening.
        ends: [(i64, i64); 2],
        /// Legs walked before the scene is done.
        legs: usize,
    },
    /// `t_mixed`: a gap only the small units fit.
    Mixed {
        /// The small units.
        small: Vec<usize>,
        /// The big units.
        big: Vec<usize>,
    },
    /// `t_holdchoke`: a holder in the middle of a choke.
    HoldChoke {
        /// The walkers.
        units: Vec<usize>,
        /// The holder.
        holder: usize,
    },
    /// `t_rockgoal`: a group goal inside solid rock.
    RockGoal {
        /// The units.
        units: Vec<usize>,
    },
    /// The `movers` set (plan Amendment 18 (f)): flyers, cliff walkers and jumpers.
    Movers(MoverWatch),
    /// `t_overtake` and `t_overtake_push`: fast units behind slow ones in a corridor.
    Overtake {
        /// The slow units.
        slow: Vec<usize>,
        /// The fast units.
        fast: Vec<usize>,
        /// Whether to report overtaking inside the corridor (`t_overtake_push`).
        push: bool,
    },
}

/// What a `movers` scene watches (plan Amendment 18 (f)). Done at `until` when given (a strafe
/// never stands), else when every unit of `units` stands.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MoverWatch {
    /// The units under test.
    pub units: Vec<usize>,
    /// The tick the scene ends at, if it ends on time rather than on standing.
    pub until: Option<u32>,
    /// Units whose path length is compared with the straight distance to where they end.
    pub path: Vec<usize>,
    /// Units that must reach `x` (the ramp's west side, world units) on their way.
    pub ramp: Option<(Vec<usize>, f64)>,
    /// Units that may never change cliff level by more than one between two ticks.
    pub small_steps: Vec<usize>,
    /// Units whose positions are digested every tick (M-4's layer independence).
    pub digest: Vec<usize>,
}

impl MoverWatch {
    /// A watch of `units` that ends when they all stand, with nothing else watched.
    #[must_use]
    pub fn standing(units: &[usize]) -> Self {
        Self {
            units: units.to_vec(),
            ..Self::default()
        }
    }
}

/// A ramp cell of a scene (the `movers` set): its cell, its run's low level, and the direction
/// it ascends towards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneRamp {
    /// The cell.
    pub cell: (u32, u32),
    /// The run's low cliff level.
    pub low: u8,
    /// The direction the run ascends towards.
    pub dir: RampDir,
}

/// One scene: everything its world, its play and its measurement need.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// The builder's name.
    pub name: String,
    /// The parameters it was built with.
    pub params: Params,
    /// Width and height in cells (world units).
    pub size: (u32, u32),
    /// Walls, rasterised on the quarter-cell lattice.
    pub walls: Vec<QuarterRect>,
    /// Round rocks.
    pub rocks: Vec<Rock>,
    /// Structures.
    pub structures: Vec<SceneStructure>,
    /// Sight radius of every unit, world units (the prototype's `sim.sight`).
    pub sight: f64,
    /// Units, in the prototype's `sim.add` order.
    pub units: Vec<SceneUnit>,
    /// Orders, in the order given.
    pub orders: Vec<SceneOrder>,
    /// The tick bound (`max`).
    pub max_ticks: u32,
    /// The units under test (`movers`), whose reversals and flips are summed.
    pub movers: Vec<usize>,
    /// What the scene watches.
    pub watch: Watch,
    /// The x of the west face of the scene's gap, world units: wall contact of a moving unit
    /// whose centre is west of it counts as before the gap, at or past it as inside, as
    /// `scenarios.js`' `choke` splits `wallBefore` / `wallInside` at its face `x = 32`
    /// (DESIGN.md §6 row 2); `None` for a scene without a gap.
    pub wall_face: Option<f64>,
    /// Cliff levels over level-0 ground, in order: whole-cell rectangles `(x0, y0, x1, y1)`
    /// (cells, ends exclusive) and their level (the `movers` set).
    pub levels: Vec<((u32, u32, u32, u32), u8)>,
    /// Ramp cells (the `movers` set).
    pub ramps: Vec<SceneRamp>,
    /// A shipped map under `assets/maps/` the scene plays on instead of open ground; such a scene
    /// has no walls, rocks, levels or ramps of its own.
    pub map_file: Option<&'static str>,
}

/// The prototype's default `sim.sight`, world units.
pub const DEFAULT_SIGHT: f64 = 9.0;

/// A scene under construction: the prototype's `Sim` calls as methods.
pub(super) struct Builder<'a> {
    pub(super) scene: Scene,
    types: &'a TypeTable,
}

impl<'a> Builder<'a> {
    pub(super) fn new(name: &str, params: &Params, size: (u32, u32), types: &'a TypeTable) -> Self {
        Self {
            scene: Scene {
                name: name.to_owned(),
                params: params.clone(),
                size,
                walls: Vec::new(),
                rocks: Vec::new(),
                structures: Vec::new(),
                sight: DEFAULT_SIGHT,
                units: Vec::new(),
                orders: Vec::new(),
                max_ticks: 0,
                movers: Vec::new(),
                watch: Watch::Plug { units: Vec::new() },
                wall_face: None,
                levels: Vec::new(),
                ramps: Vec::new(),
                map_file: None,
            },
            types,
        }
    }

    /// A builder that goes on with a built scene (a `movers` scene adds units to `choke`).
    pub(super) const fn resume(scene: Scene, types: &'a TypeTable) -> Self {
        Self { scene, types }
    }

    /// The prototype's `Grid.rect`, clipped to the map; an empty rectangle is dropped.
    pub(super) fn rect(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        if let Some(rect) = self.quarter_rect(x0, y0, x1, y1) {
            self.scene.walls.push(rect);
        }
    }

    fn quarter_rect(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Option<QuarterRect> {
        let (w, h) = (
            i64::from(self.scene.size.0) * QUARTERS,
            i64::from(self.scene.size.1) * QUARTERS,
        );
        let rect = QuarterRect {
            x0: to_quarter(x0).max(0),
            y0: to_quarter(y0).max(0),
            x1: to_quarter(x1).min(w),
            y1: to_quarter(y1).min(h),
        };
        (rect.x0 < rect.x1 && rect.y0 < rect.y1).then_some(rect)
    }

    /// The prototype's `sim.addStruct`.
    pub(super) fn structure(&mut self, rect: (f64, f64, f64, f64), after_tick: u32, known: bool) {
        if let Some(rect) = self.quarter_rect(rect.0, rect.1, rect.2, rect.3) {
            self.scene.structures.push(SceneStructure {
                rect,
                after_tick,
                known,
            });
        }
    }

    /// The prototype's `sim.add`: the new unit's index.
    pub(super) fn add(
        &mut self,
        kind: &str,
        player: u8,
        x: f64,
        y: f64,
    ) -> Result<usize, HarnessError> {
        self.types.get(kind)?;
        self.scene.units.push(SceneUnit {
            kind: kind.to_owned(),
            player,
            at: (to_q(x), to_q(y)),
            life: None,
        });
        Ok(self.scene.units.len() - 1)
    }

    /// The prototype's `block(sim, type, player, n, x, y, cols, sp, R)`: `n` units in rows of
    /// `cols` along y, rows `sp` apart along x, jittered by `rng` when given.
    #[expect(
        clippy::too_many_arguments,
        reason = "the prototype's own signature, kept for a line-by-line port"
    )]
    pub(super) fn block(
        &mut self,
        kind: &str,
        player: u8,
        n: usize,
        (x, y): (f64, f64),
        cols: usize,
        sp: f64,
        mut rng: Option<&mut Mulberry32>,
    ) -> Result<Vec<usize>, HarnessError> {
        let cols = cols.max(1);
        let half = (as_f64(cols) - 1.0) / 2.0;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let (c, r) = (as_f64(i % cols), as_f64(i / cols));
            let jx = rng.as_deref_mut().map_or(0.0, Mulberry32::jitter);
            let ux = x + r * sp + jx;
            let jy = rng.as_deref_mut().map_or(0.0, Mulberry32::jitter);
            let uy = y + (c - half) * sp + jy;
            out.push(self.add(kind, player, ux, uy)?);
        }
        Ok(out)
    }

    /// The prototype's `sim.order(units, order)` at the opening, or after `after_tick`.
    pub(super) fn order(&mut self, after_tick: u32, units: &[usize], command: Command) {
        self.scene.orders.push(SceneOrder {
            after_tick,
            units: units.to_vec(),
            command,
        });
    }

    pub(super) fn finish(mut self, max_ticks: u32, movers: Vec<usize>, watch: Watch) -> Scene {
        self.scene.max_ticks = max_ticks;
        self.scene.movers = movers;
        self.scene.watch = watch;
        self.scene
    }
}

/// `value` as `f64` (scene counts are small).
#[expect(
    clippy::cast_precision_loss,
    reason = "scene counts are far below 2^53"
)]
pub(super) const fn as_f64(value: usize) -> f64 {
    value as f64
}

/// A point in 1/4096 world units.
pub(super) fn point(x: f64, y: f64) -> (i64, i64) {
    (to_q(x), to_q(y))
}

/// The names of every builder: the seven families, `crowd400` and the adversarial list.
pub const NAMES: [&str; 25] = [
    "blocked",
    "choke",
    "surround",
    "firing",
    "headon",
    "unreach",
    "fog",
    "crowd400",
    "t_pocket",
    "t_plug",
    "t_corridor",
    "t_sleeper",
    "t_chase",
    "t_mixed",
    "t_drop",
    "t_spam",
    "t_enemies",
    "t_holdchoke",
    "t_rockgoal",
    "t_rock",
    "t_overtake",
    "t_overtake_push",
    "t_xcross",
    "p2_follow",
    "p2_patrol",
];

/// The scene of builder `name` with `params`.
///
/// # Errors
/// [`HarnessError::Scene`] for an unknown builder or a type the fixture lacks.
pub fn build(name: &str, params: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    match name {
        "blocked" => blocked(params, types),
        "choke" => choke(params, types),
        "surround" => surround(params, types),
        "firing" => firing(params, types),
        "headon" => headon(params, types),
        "unreach" => unreach(params, types),
        "fog" => fog(params, types),
        "crowd400" => crowd400(params, types),
        "t_pocket" => t_pocket(params, types),
        "t_plug" => t_plug(params, types),
        "t_corridor" => t_corridor(params, types),
        "t_sleeper" => t_sleeper(params, types),
        "t_chase" => t_chase(params, types),
        "t_mixed" => t_mixed(params, types),
        "t_drop" => t_drop(params, types),
        "t_spam" => t_spam(params, types),
        "t_enemies" => t_enemies(params, types),
        "t_holdchoke" => t_holdchoke(params, types),
        "t_rockgoal" => t_rockgoal(params, types),
        "t_rock" => t_rock(params, types),
        "t_overtake" => t_overtake(params, types, false),
        "t_overtake_push" => t_overtake(params, types, true),
        "t_xcross" => t_xcross(params, types),
        "big_choke" => super::bigmap::big_choke(params, types),
        "big_fog" => super::bigmap::big_fog(params, types),
        "p2_follow" => p2_follow(params, types),
        "p2_patrol" => p2_patrol(params, types),
        name if super::movers::NAMES.contains(&name) => super::movers::build(name, params, types),
        _ => Err(HarnessError::Scene("unknown clean-room scene")),
    }
}

/// 1. One unit must get past a short line of friends.
fn blocked(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 3);
    let state = p.word("state", "idle");
    let off = p.number("off", 0.0);
    let kind = p.word("type", "runner");
    let gap = p.number("gap", 0.8);
    let order = p.word("kind", "move");
    let angle = p.number("angle", 0.0);
    let mut b = Builder::new("blocked", p, (40, 30), types);
    let (ca, sa) = (angle.cos(), angle.sin());
    let post_kind = if state == "attack" { "rifle" } else { "post" };
    let mut posts = Vec::with_capacity(n);
    for i in 0..n {
        let t = (as_f64(i) - (as_f64(n) - 1.0) / 2.0) * gap + off;
        posts.push(b.add(post_kind, 0, 20.0 - sa * t, 15.0 + ca * t)?);
    }
    let mut foe = None;
    if state == "hold" {
        b.order(0, &posts, Command::Hold);
    }
    if state == "attack" {
        let f = b.add("dummy", 1, 24.5, 15.0)?;
        b.order(0, &posts, Command::Attack { target: f });
        foe = Some(f);
    }
    let u = b.add(kind, 0, 9.0, 15.0)?;
    let attack = order == "attack";
    let direct = if attack {
        let target = match foe {
            Some(f) => f,
            None => b.add("dummy", 1, 30.0, 15.0)?,
        };
        b.order(0, &[u], Command::Attack { target });
        let at = b.scene.units[target].at;
        #[expect(
            clippy::cast_precision_loss,
            reason = "positions are below 2^32 sixteenths of a millionth; exact in f64"
        )]
        let (tx, ty) = (at.0 as f64 / Q, at.1 as f64 / Q);
        (tx - 9.0).hypot(ty - 15.0) - 1.475
    } else {
        b.order(
            0,
            &[u],
            Command::Move {
                to: point(32.0, 15.0),
            },
        );
        23.0
    };
    let watch = Watch::Blocked {
        unit: u,
        posts,
        attack,
        direct,
    };
    Ok(b.finish(500, vec![u], watch))
}

/// 2. A wide formation into a narrow gap.
pub(super) fn choke(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 40);
    let gap_w = p.number("gapW", 2.5);
    let cols = p.count("cols", 14);
    let kind = p.word("type", "runner");
    let len = p.number("len", 2.0);
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("choke", p, (64, 32), types);
    b.rect(32.0, 0.0, 32.0 + len, 16.0 - gap_w / 2.0);
    b.rect(32.0, 16.0 + gap_w / 2.0, 32.0 + len, 32.0);
    let us = b.block(kind, 0, n, (12.0, 16.0), cols, 1.1, Some(&mut rng))?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(52.0, 16.0),
        },
    );
    b.scene.wall_face = Some(32.0);
    let watch = Watch::Through {
        units: us.clone(),
        exit_x: 32.0 + len,
        flow: true,
    };
    Ok(b.finish(1500, us, watch))
}

/// The prototype's `seed` parameter (default `default`), as an integer seed.
pub(super) fn seed_of(p: &Params, default: u64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "seeds are whole numbers in 1 ..= 10^6 (`I(1, 1e6)`), exact in f64"
    )]
    let seed = p.number("seed", default as f64) as u64;
    seed
}

/// 3. Melee surround.
fn surround(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 100);
    let m = p.count("m", 6);
    let sp = p.number("sp", 4.5);
    let kind = p.word("type", "runner");
    let big = p.word("big", "dummy");
    let mortal = p.boolean("mortal", false);
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("surround", p, (64, 40), types);
    let mut foes = Vec::with_capacity(m);
    let half_rows = (as_f64(m) / 2.0).ceil() - 1.0;
    for i in 0..m {
        let x = 40.0 + as_f64(i % 2) * sp + (rng.next_f64() - 0.5);
        let y = 20.0 + (as_f64(i / 2) - half_rows / 2.0) * sp + (rng.next_f64() - 0.5);
        let f = b.add(big, 1, x, y)?;
        if mortal {
            b.scene.units[f].life = Some(400.0);
        }
        foes.push(f);
    }
    let us = b.block(kind, 0, n, (8.0, 20.0), 10, 0.9, Some(&mut rng))?;
    b.order(
        0,
        &us,
        Command::AttackMove {
            to: point(42.0, 20.0),
        },
    );
    let watch = Watch::Surround {
        units: us.clone(),
        foes,
        mortal,
    };
    Ok(b.finish(if mortal { 2500 } else { 900 }, us, watch))
}

/// 4. A firing line with a holding friend in the way.
fn firing(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 30);
    let kind = p.word("type", "rifle");
    let foes_n = p.count("foesN", 8);
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("firing", p, (64, 40), types);
    for i in 0..foes_n {
        let y = 20.0 + (as_f64(i) - (as_f64(foes_n) - 1.0) / 2.0) * 2.4;
        b.add("dummy", 1, 46.0, y)?;
    }
    let holder = b.add("post", 0, 30.0, 20.0)?;
    b.order(0, &[holder], Command::Hold);
    let us = b.block(kind, 0, n, (8.0, 20.0), 5, 0.9, Some(&mut rng))?;
    b.order(
        0,
        &us,
        Command::AttackMove {
            to: point(46.0, 20.0),
        },
    );
    let watch = Watch::Firing {
        units: us.clone(),
        holder,
    };
    Ok(b.finish(700, us, watch))
}

/// 5. Two friendly groups meeting head-on or crossing.
fn headon(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 20);
    let cross = p.boolean("cross", false);
    let kind = p.word("type", "runner");
    let kind_b = p.word("typeB", kind);
    let cols = p.count("cols", 5).max(1);
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("headon", p, (60, 40), types);
    let a = b.block(kind, 0, n, (12.0, 20.0), cols, 1.0, Some(&mut rng))?;
    let group_b = if cross {
        let half = (as_f64(cols) - 1.0) / 2.0;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let x = 30.0 + (as_f64(i % cols) - half) + (rng.next_f64() - 0.5) * 0.1;
            let y = 4.0 + as_f64(i / cols) + (rng.next_f64() - 0.5) * 0.1;
            out.push(b.add(kind_b, 0, x, y)?);
        }
        out
    } else {
        b.block(kind_b, 0, n, (45.0, 20.0), cols, 1.0, Some(&mut rng))?
    };
    b.order(
        0,
        &a,
        Command::Move {
            to: point(48.0, 20.0),
        },
    );
    let goal_b = if cross {
        point(30.0, 36.0)
    } else {
        point(14.0, 20.0)
    };
    b.order(0, &group_b, Command::Move { to: goal_b });
    let us: Vec<usize> = a.into_iter().chain(group_b).collect();
    let watch = Watch::Arrive {
        units: us.clone(),
        idle_after: 0,
        cross: None,
    };
    Ok(b.finish(900, us, watch))
}

/// 6. A target on a cliff that cannot be reached into range.
fn unreach(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let kind = p.word("type", "runner");
    let ty = p.number("ty", 20.0);
    let mut b = Builder::new("unreach", p, (60, 40), types);
    b.rect(34.0, 10.0, 36.0, 30.0);
    b.rect(34.0, 10.0, 56.0, 12.0);
    b.rect(34.0, 28.0, 56.0, 30.0);
    b.rect(54.0, 10.0, 56.0, 30.0);
    b.rect(20.0, 14.0, 22.0, 26.0);
    let target = b.add("dummy", 1, 45.0, ty)?;
    let u = b.add(kind, 0, 8.0, 20.0)?;
    b.order(0, &[u], Command::Attack { target });
    let watch = Watch::Unreach { unit: u, target };
    Ok(b.finish(700, vec![u], watch))
}

/// 7. An unseen structure closes the near gap.
fn fog(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let sight = p.number("sight", 9.0);
    let n = p.count("n", 1);
    let kind = p.word("type", "runner");
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("fog", p, (64, 40), types);
    b.rect(32.0, 0.0, 34.0, 14.0);
    b.rect(32.0, 17.0, 34.0, 31.0);
    b.rect(32.0, 34.0, 34.0, 40.0);
    b.scene.sight = sight;
    b.structure((32.0, 14.0, 34.0, 17.0), 0, false);
    let us = b.block(kind, 0, n, (8.0, 15.5), n.clamp(1, 4), 1.0, Some(&mut rng))?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(50.0, 15.5),
        },
    );
    let watch = Watch::Fog {
        units: us.clone(),
        reveal: true,
    };
    Ok(b.finish(1200, us, watch))
}

/// The scale test: 400 units through a wide choke.
fn crowd400(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 400);
    let gap_w = p.number("gapW", 6.0);
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("crowd400", p, (96, 48), types);
    b.rect(48.0, 0.0, 51.0, 24.0 - gap_w / 2.0);
    b.rect(48.0, 24.0 + gap_w / 2.0, 51.0, 48.0);
    let us = b.block("runner", 0, n, (8.0, 24.0), 25, 0.95, Some(&mut rng))?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(75.0, 24.0),
        },
    );
    b.scene.wall_face = Some(48.0);
    let watch = Watch::Through {
        units: us.clone(),
        exit_x: 51.0,
        flow: false,
    };
    Ok(b.finish(2500, us, watch))
}

/// A U-shaped pocket of holding friends opening towards the mover; the goal behind it.
fn t_pocket(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let depth = p.number("depth", 4.0);
    let width = p.number("width", 5.0);
    let kind = p.word("type", "runner");
    let state = p.word("state", "hold");
    let mut b = Builder::new("t_pocket", p, (50, 30), types);
    let mut holders = Vec::new();
    let mut y = -width / 2.0;
    while y <= width / 2.0 + 1e-9 {
        holders.push(b.add("post", 0, 26.0, 15.0 + y)?);
        y += 0.76;
    }
    let mut x = 0.76;
    while x <= depth {
        holders.push(b.add("post", 0, 26.0 - x, 15.0 - width / 2.0)?);
        holders.push(b.add("post", 0, 26.0 - x, 15.0 + width / 2.0)?);
        x += 0.76;
    }
    if state == "hold" {
        b.order(0, &holders, Command::Hold);
    }
    let u = b.add(kind, 0, 8.0, 15.0)?;
    b.order(
        0,
        &[u],
        Command::Move {
            to: point(40.0, 15.0),
        },
    );
    let watch = Watch::Pocket { unit: u, holders };
    Ok(b.finish(900, vec![u], watch))
}

/// A corridor completely plugged by holding friends: no way exists.
fn t_plug(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 6);
    let mut b = Builder::new("t_plug", p, (50, 30), types);
    b.rect(20.0, 0.0, 30.0, 13.0);
    b.rect(20.0, 17.0, 30.0, 30.0);
    let mut holders = Vec::new();
    let mut y = 13.375;
    while y < 17.0 {
        holders.push(b.add("post", 0, 25.0, y)?);
        y += 0.75;
    }
    b.order(0, &holders, Command::Hold);
    let us = b.block("runner", 0, n, (8.0, 15.0), 3, 1.0, None)?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(42.0, 15.0),
        },
    );
    b.scene.wall_face = Some(20.0);
    let watch = Watch::Plug { units: us.clone() };
    Ok(b.finish(900, us, watch))
}

/// Two friendly groups meeting inside a corridor.
fn t_corridor(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 12);
    let w = p.number("w", 3.0);
    let len = p.number("len", 16.0);
    let kind = p.word("type", "runner");
    let mut b = Builder::new("t_corridor", p, (64, 30), types);
    b.rect(32.0 - len / 2.0, 0.0, 32.0 + len / 2.0, 15.0 - w / 2.0);
    b.rect(32.0 - len / 2.0, 15.0 + w / 2.0, 32.0 + len / 2.0, 30.0);
    let a = b.block(kind, 0, n, (10.0, 15.0), 3, 1.0, None)?;
    let group_b = b.block(kind, 0, n, (50.0, 15.0), 3, 1.0, None)?;
    b.order(
        0,
        &a,
        Command::Move {
            to: point(54.0, 15.0),
        },
    );
    b.order(
        0,
        &group_b,
        Command::Move {
            to: point(10.0, 15.0),
        },
    );
    b.scene.wall_face = Some(32.0 - len / 2.0);
    let us: Vec<usize> = a.into_iter().chain(group_b).collect();
    let watch = Watch::Arrive {
        units: us.clone(),
        idle_after: 0,
        cross: None,
    };
    Ok(b.finish(1500, us, watch))
}

/// Idle friends dozing in a one-unit-wide corridor.
fn t_sleeper(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let w = p.number("w", 1.0);
    let k = p.count("k", 2);
    let mut b = Builder::new("t_sleeper", p, (50, 30), types);
    b.rect(18.0, 0.0, 32.0, 15.0 - w / 2.0);
    b.rect(18.0, 15.0 + w / 2.0, 32.0, 30.0);
    let mut sleepers = Vec::with_capacity(k);
    for i in 0..k {
        sleepers.push(b.add("post", 0, 23.0 + as_f64(i) * 3.0, 15.0)?);
    }
    let us = b.block("runner", 0, 5, (6.0, 15.0), 1, 1.0, None)?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(42.0, 15.0),
        },
    );
    b.scene.wall_face = Some(18.0);
    let watch = Watch::Sleeper {
        units: us.clone(),
        sleepers,
    };
    Ok(b.finish(900, us, watch))
}

/// A melee crowd chasing targets that walk away.
fn t_chase(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 40);
    let m = p.count("m", 3);
    let mut b = Builder::new("t_chase", p, (90, 40), types);
    let mut rng = Mulberry32::new(5);
    let mut foes = Vec::with_capacity(m);
    for i in 0..m {
        foes.push(b.add("slow", 1, 30.0, 14.0 + as_f64(i) * 6.0)?);
    }
    let us = b.block("runner", 0, n, (8.0, 20.0), 8, 0.9, Some(&mut rng))?;
    b.order(
        0,
        &foes,
        Command::Move {
            to: point(80.0, 20.0),
        },
    );
    b.order(
        0,
        &us,
        Command::AttackMove {
            to: point(80.0, 20.0),
        },
    );
    let watch = Watch::Chase {
        units: us.clone(),
        foes,
    };
    Ok(b.finish(700, us, watch))
}

/// A gap that fits small units but not big ones; the big ones must take the long way.
fn t_mixed(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    // Plan Amendment 11 (b): `gap` (default 1.4) and `big` (default `brute`, or a `hulk` type
    // whose terrain radius is below its collision radius).
    let gap = p.number("gap", 1.4);
    let big_kind = p.word("big", "brute");
    let mut b = Builder::new("t_mixed", p, (64, 40), types);
    b.rect(30.0, 0.0, 33.0, 20.0 - gap / 2.0);
    b.rect(30.0, 20.0 + gap / 2.0, 33.0, 33.0);
    let small = b.block("runner", 0, 10, (10.0, 20.0), 5, 1.0, None)?;
    let big = b.block(big_kind, 0, 4, (15.0, 20.0), 2, 2.2, None)?;
    let us: Vec<usize> = small.iter().chain(&big).copied().collect();
    b.order(
        0,
        &us,
        Command::Move {
            to: point(50.0, 20.0),
        },
    );
    b.scene.wall_face = Some(30.0);
    let watch = Watch::Mixed { small, big };
    Ok(b.finish(1200, us, watch))
}

/// Plan Amendment 11 (b) item 5 (`scenarios.js` `p2_follow`): `n` followers of a slower lead
/// through a three-wide gap; the lead walks three legs, each once it has arrived.
fn p2_follow(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 6);
    let kind = p.word("type", "runner");
    let lead_kind = p.word("lead", "slow");
    let mut b = Builder::new("p2_follow", p, (70, 40), types);
    b.rect(30.0, 0.0, 33.0, 18.5);
    b.rect(30.0, 21.5, 33.0, 40.0);
    let lead = b.add(lead_kind, 0, 14.0, 20.0)?;
    let followers = b.block(kind, 0, n, (6.0, 20.0), 3, 1.0, None)?;
    let legs = vec![point(24.0, 26.0), point(44.0, 20.0), point(58.0, 30.0)];
    b.order(0, &followers, Command::Follow { target: lead });
    b.order(0, &[lead], Command::Move { to: legs[0] });
    let watch = Watch::Follow {
        lead,
        followers: followers.clone(),
        legs,
    };
    Ok(b.finish(2000, followers, watch))
}

/// Plan Amendment 11 (b) item 5 (`scenarios.js` `p2_patrol`): `n` units patrol between two ends
/// across a three-wide gap, `legsWanted` legs, each ordered once the group stands.
fn p2_patrol(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 12);
    let kind = p.word("type", "runner");
    let legs = p.count("legsWanted", 4);
    let mut b = Builder::new("p2_patrol", p, (64, 40), types);
    b.rect(30.0, 0.0, 33.0, 18.5);
    b.rect(30.0, 21.5, 33.0, 40.0);
    let us = b.block(kind, 0, n, (10.0, 20.0), 4, 1.0, None)?;
    let ends = [point(52.0, 20.0), point(12.0, 20.0)];
    b.order(0, &us, Command::Move { to: ends[0] });
    let watch = Watch::Patrol {
        units: us.clone(),
        ends,
        legs,
    };
    Ok(b.finish(3000, us, watch))
}

/// A structure dropped onto the route mid-march, seen at once.
fn t_drop(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 20);
    let mut b = Builder::new("t_drop", p, (64, 40), types);
    b.rect(30.0, 0.0, 33.0, 17.0);
    b.rect(30.0, 23.0, 33.0, 31.0);
    b.rect(30.0, 35.0, 33.0, 40.0);
    let us = b.block("runner", 0, n, (8.0, 20.0), 5, 1.0, None)?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(52.0, 20.0),
        },
    );
    b.structure((30.0, 17.0, 33.0, 23.0), 95, true);
    let watch = Watch::Fog {
        units: us.clone(),
        reveal: false,
    };
    Ok(b.finish(1200, us, watch))
}

/// Order spam: the group is re-ordered every 8 ticks to alternating points, then left alone.
fn t_spam(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 30);
    let mut b = Builder::new("t_spam", p, (60, 40), types);
    let us = b.block("runner", 0, n, (10.0, 20.0), 6, 1.0, None)?;
    for tick in (1..=200).filter(|t| t % 8 == 1) {
        let y = if tick % 16 == 1 { 12.0 } else { 28.0 };
        b.order(tick, &us, Command::Move { to: point(40.0, y) });
    }
    let watch = Watch::Arrive {
        units: us.clone(),
        idle_after: 210,
        cross: None,
    };
    Ok(b.finish(900, us, watch))
}

/// Two unarmed enemy groups marching through each other: they may not push each other.
fn t_enemies(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 16);
    let mut b = Builder::new("t_enemies", p, (60, 40), types);
    let a = b.block("post", 0, n, (12.0, 20.0), 4, 1.0, None)?;
    let group_b = b.block("post", 1, n, (45.0, 20.0), 4, 1.0, None)?;
    b.order(
        0,
        &a,
        Command::Move {
            to: point(48.0, 20.0),
        },
    );
    b.order(
        0,
        &group_b,
        Command::Move {
            to: point(14.0, 20.0),
        },
    );
    let us: Vec<usize> = a.into_iter().chain(group_b).collect();
    let watch = Watch::Arrive {
        units: us.clone(),
        idle_after: 0,
        cross: None,
    };
    Ok(b.finish(1200, us, watch))
}

/// A holding friend in the middle of a choke: single-file gaps remain either side.
fn t_holdchoke(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 24);
    let gap_w = p.number("gapW", 2.6);
    let mut b = Builder::new("t_holdchoke", p, (64, 32), types);
    b.rect(32.0, 0.0, 34.0, 16.0 - gap_w / 2.0);
    b.rect(32.0, 16.0 + gap_w / 2.0, 34.0, 32.0);
    let holder = b.add("post", 0, 33.0, 16.0)?;
    b.order(0, &[holder], Command::Hold);
    let us = b.block("runner", 0, n, (12.0, 16.0), 8, 1.1, None)?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(52.0, 16.0),
        },
    );
    b.scene.wall_face = Some(32.0);
    let watch = Watch::HoldChoke {
        units: us.clone(),
        holder,
    };
    Ok(b.finish(3000, us, watch))
}

/// A group goal inside solid rock: the group settles at the nearest reachable ground.
fn t_rockgoal(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 16);
    let mut b = Builder::new("t_rockgoal", p, (60, 40), types);
    b.rect(36.0, 12.0, 48.0, 28.0);
    let us = b.block("runner", 0, n, (10.0, 20.0), 4, 1.0, None)?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(42.0, 20.0),
        },
    );
    let watch = Watch::RockGoal { units: us.clone() };
    Ok(b.finish(900, us, watch))
}

/// A big round rock in the middle of a marching crowd.
fn t_rock(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 60);
    let mut b = Builder::new("t_rock", p, (70, 40), types);
    b.scene.rocks.push(Rock {
        centre: (35.0, 20.0),
        radius: 4.0,
    });
    let us = b.block("runner", 0, n, (8.0, 20.0), 10, 1.0, None)?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(58.0, 20.0),
        },
    );
    let watch = Watch::Arrive {
        units: us.clone(),
        idle_after: 0,
        cross: None,
    };
    Ok(b.finish(900, us, watch))
}

/// Fast units behind a slow column in a corridor (`t_overtake`), or a corridor the slow units
/// fill so that only pushing them aside would let the fast ones pass (`t_overtake_push`).
fn t_overtake(p: &Params, types: &TypeTable, push: bool) -> Result<Scene, HarnessError> {
    let name = if push {
        "t_overtake_push"
    } else {
        "t_overtake"
    };
    let mut b = Builder::new(name, p, (80, 30), types);
    let (slow, fast) = if push {
        let w = p.number("w", 3.6);
        let n = p.count("n", 12);
        let big = p.count("big", 6);
        b.rect(20.0, 0.0, 60.0, 15.0 - w / 2.0);
        b.rect(20.0, 15.0 + w / 2.0, 60.0, 30.0);
        let slow = b.block("slow", 0, big, (16.0, 15.0), 2, 1.3, None)?;
        let fast = b.block("runner", 0, n, (5.0, 15.0), 3, 1.0, None)?;
        (slow, fast)
    } else {
        b.rect(20.0, 0.0, 60.0, 12.5);
        b.rect(20.0, 17.5, 60.0, 30.0);
        let slow = b.block("slow", 0, 6, (16.0, 15.0), 2, 1.5, None)?;
        let fast = b.block("runner", 0, 12, (5.0, 15.0), 3, 1.0, None)?;
        (slow, fast)
    };
    b.order(
        0,
        &slow,
        Command::Move {
            to: point(72.0, 15.0),
        },
    );
    b.order(
        0,
        &fast,
        Command::Move {
            to: point(72.0, 22.0),
        },
    );
    b.scene.wall_face = Some(20.0);
    let us: Vec<usize> = slow.iter().chain(&fast).copied().collect();
    let max = if push { 2000 } else { 1500 };
    let watch = Watch::Overtake { slow, fast, push };
    Ok(b.finish(max, us, watch))
}

/// Two groups crossing diagonally: top-left to bottom-right and bottom-left to top-right.
fn t_xcross(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 20);
    let cols = p.count("cols", 4);
    let kind = p.word("type", "runner");
    let kind_b = p.word("typeB", kind);
    let tight = p.boolean("tight", false);
    let (ra, rb) = (types.get(kind)?.radius, types.get(kind_b)?.radius);
    let spacing = |r: f64| if tight { 1.0 } else { (2.2 * r).max(1.0) };
    let mut b = Builder::new("t_xcross", p, (60, 40), types);
    let a = b.block(kind, 0, n, (8.0, 7.0), cols, spacing(ra), None)?;
    let group_b = b.block(kind_b, 0, n, (8.0, 33.0), cols, spacing(rb), None)?;
    b.order(
        0,
        &a,
        Command::Move {
            to: point(50.0, 33.0),
        },
    );
    b.order(
        0,
        &group_b,
        Command::Move {
            to: point(50.0, 7.0),
        },
    );
    // The prototype takes `sim.units[0]`'s speed (group A's type) and B's first unit's.
    let speed = types.get(kind)?.speed.min(types.get(kind_b)?.speed);
    let straight = 42.0_f64.hypot(26.0);
    let free_run = js_round(straight / speed * 25.0);
    let us: Vec<usize> = a.into_iter().chain(group_b).collect();
    let watch = Watch::Arrive {
        units: us.clone(),
        idle_after: 0,
        cross: Some((straight, free_run)),
    };
    Ok(b.finish(1500, us, watch))
}

/// JavaScript's `Math.round` of a non-negative tick count.
#[must_use]
pub fn js_round(value: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "tick counts are small and not negative"
    )]
    let rounded = (value + 0.5).floor().max(0.0) as u32;
    rounded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types() -> TypeTable {
        TypeTable::load().expect("invariant: the committed fixture parses")
    }

    #[test]
    fn every_builder_builds_with_its_defaults() {
        let types = types();
        for name in NAMES {
            let scene = build(name, &Params::none(), &types).expect("invariant: defaults build");
            assert_eq!(scene.name, name);
            assert!(scene.max_ticks > 0 && !scene.movers.is_empty(), "{name}");
            assert!(!scene.orders.is_empty(), "{name}");
            for order in &scene.orders {
                let owners: Vec<u8> = order.units.iter().map(|&u| scene.units[u].player).collect();
                assert!(
                    owners.windows(2).all(|w| w[0] == w[1]),
                    "{name}: one owner per order"
                );
            }
        }
        assert!(build("nope", &Params::none(), &types).is_err());
    }

    #[test]
    fn rects_round_half_up_to_quarter_cells_as_the_prototype() {
        // `t_mixed`'s gap 19.3 .. 20.7 rasterises to 19.25 .. 20.75 (quarters 77 and 83).
        let scene = build("t_mixed", &Params::none(), &types()).expect("invariant: builds");
        assert_eq!(
            scene.walls[0],
            QuarterRect {
                x0: 120,
                y0: 0,
                x1: 132,
                y1: 77
            }
        );
        assert_eq!(
            scene.walls[1],
            QuarterRect {
                x0: 120,
                y0: 83,
                x1: 132,
                y1: 132
            }
        );
        assert!(!scene.walls[0].whole_cells());
        // `choke` with gapW 1.75: 15.125 -> quarter 60.5 -> 61; 16.875 -> 67.5 -> 68.
        let p = Params::none().num("n", 20.0).num("gapW", 1.75);
        let scene = build("choke", &p, &types()).expect("invariant: builds");
        assert_eq!(scene.walls[0].y1, 61);
        assert_eq!(scene.walls[1].y0, 68);
        assert_eq!(to_quarter(-0.125), 0, "JavaScript rounds -0.5 up to -0");
    }

    #[test]
    fn block_places_rows_and_columns_like_the_prototype() {
        let scene = build("t_plug", &Params::none(), &types()).expect("invariant: builds");
        // Five holders from y 13.375 by 0.75 below 17, then the 6 runners in 2 rows of 3.
        assert_eq!(scene.units.len(), 5 + 6);
        assert_eq!(scene.units[4].at, (to_q(25.0), to_q(16.375)));
        assert_eq!(scene.units[5].at, (to_q(8.0), to_q(14.0)));
        assert_eq!(scene.units[8].at, (to_q(9.0), to_q(14.0)));
        assert_eq!(scene.units[10].at, (to_q(9.0), to_q(16.0)));
    }

    #[test]
    fn jitter_draws_x_before_y_from_the_scene_seed() {
        let scene = build("choke", &Params::none(), &types()).expect("invariant: builds");
        let mut rng = Mulberry32::new(1);
        let jx = rng.jitter();
        let jy = rng.jitter();
        let first = &scene.units[0];
        assert_eq!(
            first.at,
            (to_q(12.0 + jx), to_q(16.0 + (0.0 - 6.5) * 1.1 + jy))
        );
    }

    #[test]
    fn spam_orders_follow_the_prototype_schedule() {
        let scene = build("t_spam", &Params::none(), &types()).expect("invariant: builds");
        let ticks: Vec<u32> = scene.orders.iter().map(|o| o.after_tick).collect();
        assert_eq!(ticks.first(), Some(&1));
        assert_eq!(ticks.last(), Some(&193));
        assert_eq!(ticks.len(), 25);
        assert_eq!(
            scene.orders[0].command,
            Command::Move {
                to: point(40.0, 12.0)
            }
        );
        assert_eq!(
            scene.orders[1].command,
            Command::Move {
                to: point(40.0, 28.0)
            }
        );
    }

    #[test]
    fn params_print_as_the_prototype_json() {
        let p = Params::none()
            .num("n", 5.0)
            .num("off", 0.3)
            .text("state", "hold")
            .flag("cross", true);
        assert_eq!(
            p.to_json(),
            r#"{"n":5,"off":0.3,"state":"hold","cross":true}"#
        );
        assert_eq!(Params::none().to_json(), "{}");
        assert_eq!(p.count("n", 1), 5);
        assert_eq!(p.count("missing", 7), 7);
        assert_eq!(p.word("state", "idle"), "hold");
        assert!(p.boolean("cross", false));
    }

    #[test]
    fn mortal_targets_get_four_hundred_life() {
        let p = Params::none().flag("mortal", true);
        let scene = build("surround", &p, &types()).expect("invariant: builds");
        assert_eq!(scene.max_ticks, 2500);
        assert!(scene.units[..6].iter().all(|u| u.life == Some(400.0)));
        assert!(scene.units[6..].iter().all(|u| u.life.is_none()));
    }
}
