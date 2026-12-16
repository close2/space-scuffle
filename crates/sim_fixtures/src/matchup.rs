//! The "who wins" matchup matrix as data, and the mechanics of setting up and playing one battle.
//!
//! # Responsibility
//! Owns the schema of `crates/sim_core/tests/fixtures/matchup_matrix.ron`, the deterministic spawn
//! jitter of its later seeds, and [`BattleRun`], which spawns both sides, orders them on the first
//! tick and steps the world until one side is gone or the tick limit is reached.
//!
//! # How it fits
//! Two callers play the same battles and must play them identically: the matrix test
//! (`sc2_who_wins_matchup_matrix_tests.rs`), which checks each recorded outcome, and the battle
//! trace tool (`crates/sim_core/examples/matchup_trace.rs`, see [`crate::trace`]), which records
//! what happens inside a battle. Keeping the setup here gives both the one implementation. Units
//! are named only by the fixture's data (catalog slugs), never in Rust (charter §3.3).
//!
//! # Invariants
//! - Units are spawned, then ordered through `TickBundle` commands on the first tick, exactly as
//!   a player would; a side's scripted casts are commands on their own ticks. The one setting a
//!   command cannot express is a squad's starting energy, written once after it spawns, as
//!   research is completed before it (plan `2026-11-10-spellcaster-mechanics` §10.1).
//! - The simulation draws no randomness in these battles, so every seed after the first nudges
//!   each spawn point with [`Jitter`]; the first seed plays the authored positions unchanged.
//! - A setup that cannot be built whole (unknown unit or upgrade, a spawn off the map) is an
//!   error, never a battle with pieces silently missing.
//! - A battle is judged in one place, [`Expected::holds`] on an [`Outcome`], so the matrix test
//!   and the trace tool's matrix mode cannot disagree about which runs meet the fixture.

use serde::Deserialize;
use sim_core::catalog::RuntimeCatalogs;
use sim_core::{SimCoreError, SimWorld};
use sim_map::{
    validate_map, CellFlags, CliffLevel, GameMap, MapCell, MapDocument, MapMetadata,
    MapValidationError, RampDir,
};
use sim_types::{
    AbilityEffectSpec, AbilityTargetKind, EntityId, ModeDirection, PlayerCommand, PlayerId,
    SimAngle, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

/// The shipped matchup matrix, `crates/sim_core/tests/fixtures/matchup_matrix.ron`.
pub const MATRIX_RON: &str = include_str!("../../sim_core/tests/fixtures/matchup_matrix.ron");

/// The blue side's player.
pub const BLUE: PlayerId = PlayerId(0);
/// The red side's player.
pub const RED: PlayerId = PlayerId(1);

/// Why a matrix battle could not be read or set up.
#[derive(Debug, thiserror::Error)]
pub enum MatchupError {
    /// The fixture text is not a valid matrix.
    #[error("the matchup fixture does not parse: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// No battle of that name exists in the fixture.
    #[error("the matchup fixture has no battle named `{0}`")]
    UnknownBattle(String),
    /// The arena could not be created.
    #[error("cannot create the arena: {0}")]
    Map(#[from] sim_map::MapError),
    /// A squad names a unit the catalog lacks.
    #[error("the catalog has no unit `{0}`")]
    UnknownUnit(String),
    /// A side's research could not be completed.
    #[error("cannot research `{upgrade}`: {source}")]
    Research {
        /// The upgrade slug from the fixture.
        upgrade: String,
        /// The simulation's reason.
        #[source]
        source: SimCoreError,
    },
    /// The world could not be built on the arena (its resource nodes, plan
    /// `2026-11-20-resource-footprints` D-4; matrix arenas have none).
    #[error("cannot build the world: {0}")]
    World(#[source] SimCoreError),
    /// A unit could not be placed.
    #[error("cannot spawn `{unit}`: {source}")]
    Spawn {
        /// The unit slug from the fixture.
        unit: String,
        /// The simulation's reason.
        #[source]
        source: SimCoreError,
    },
    /// A side ordered to focus the enemy's first unit faces no enemy.
    #[error("`AttackFirstEnemy` needs an enemy unit, and the other side has none")]
    NoEnemyToFocus,
    /// A side asks to switch its units into a mode that one of them has no ability to enter.
    #[error("`{unit}` has no ability that switches to the mode `{mode}`")]
    NoModeAbility {
        /// The slug of the unit without the ability.
        unit: String,
        /// The mode name from the fixture.
        mode: String,
    },
    /// A side scripts a cast of an ability that none of its units has.
    #[error("no unit of the casting side has an ability named `{0}`")]
    NoCastAbility(String),
    /// A side scripts a morph into an archetype that none of its units morphs into (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §7.2).
    #[error("no unit of the side morphs into `{0}`")]
    NoMorph(String),
    /// A side scripts a merge and none of its units merges (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §7.2).
    #[error("a side scripts a merge and none of its units merges")]
    NoMerge,
    /// A side scripts an autocast switch of an ability that none of its units has an autocast
    /// for (plan `2026-12-16-heal-and-repair` §7.2).
    #[error("no unit of the side has an autocast of the ability `{0}`")]
    NoAutocast(String),
    /// A side's structure could not be placed.
    #[error("cannot place `{structure}`: {source}")]
    Structure {
        /// The structure slug from the fixture.
        structure: String,
        /// The simulation's reason.
        #[source]
        source: SimCoreError,
    },
    /// A terrain region's first corner lies beyond its last.
    #[error("terrain region {0} is empty: its `from` corner lies beyond its `to` corner")]
    EmptyRegion(usize),
    /// The arena with its terrain cannot be written as a map document for validation.
    #[error("cannot describe the arena as a map: {0}")]
    ArenaFormat(#[from] sim_map::MapFormatError),
    /// The arena with its terrain fails `sim_map::validate_map`.
    #[error("the arena is not a valid map: {0:?}")]
    InvalidArena(Vec<MapValidationError>),
}

/// The whole matrix: seeds, jitter and battles.
#[derive(Debug, Clone, Deserialize)]
pub struct Matrix {
    /// World seeds of record; the first plays the authored positions unchanged.
    pub seeds: Vec<u64>,
    /// Largest spawn nudge per axis on later seeds, in world units.
    pub spawn_jitter: f32,
    /// Every battle, in fixture order.
    pub battles: Vec<Battle>,
}

impl Matrix {
    /// Parses a matrix from RON text.
    ///
    /// # Errors
    /// [`MatchupError::Parse`] if the text is not a valid matrix.
    pub fn from_ron_str(text: &str) -> Result<Self, MatchupError> {
        Ok(ron::from_str(text)?)
    }

    /// The battle named `name`.
    ///
    /// # Errors
    /// [`MatchupError::UnknownBattle`] if no battle has that name.
    pub fn battle(&self, name: &str) -> Result<&Battle, MatchupError> {
        self.battles
            .iter()
            .find(|battle| battle.name == name)
            .ok_or_else(|| MatchupError::UnknownBattle(name.to_owned()))
    }

    /// The spawn jitter, in world units per axis, that `seed` plays with: none for the first
    /// seed of record, [`Self::spawn_jitter`] for every other seed.
    #[must_use]
    pub fn jitter_for(&self, seed: u64) -> f32 {
        if self.seeds.first() == Some(&seed) {
            0.0
        } else {
            self.spawn_jitter
        }
    }
}

/// One battle and its recorded result.
#[derive(Debug, Clone, Deserialize)]
pub struct Battle {
    /// Unique name, used to select and report the battle.
    pub name: String,
    /// What the battle is meant to demonstrate.
    pub claim: String,
    /// Edge length of the square arena, in cells.
    pub map_cells: u32,
    /// Terrain applied in order to the flat level-0 arena (plan
    /// `2026-11-23-splash-cliff-levels` §7.4); none keeps it flat.
    #[serde(default)]
    pub terrain: Vec<ArenaRegion>,
    /// Ticks allowed before the battle is judged where it stands.
    pub ticks: u32,
    /// Player 0's forces and orders.
    pub blue: Side,
    /// Player 1's forces and orders.
    pub red: Side,
    /// The recorded result.
    pub expect: Expected,
    /// The bug of `DESIGN.md`'s register (e.g. `"B-192"`) known to break this battle's claim: the
    /// matrix then reports the battle as an expected failure while the claim breaks, and fails
    /// once it holds on every seed of record, so the marker is removed with the bug (plan
    /// `2026-11-20-contact-solver` Amendment 19, Q0103). `None` for every battle that must hold.
    #[serde(default)]
    pub known_bug: Option<String>,
}

/// How the matrix judges one battle over its seeds of record ([`Battle::verdict`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The claim holds on every seed, and no bug is known to break it.
    Holds,
    /// The claim breaks on these seeds and no bug is known to break it: a failure.
    Broken(Vec<u64>),
    /// The claim breaks on these seeds, as the battle's known bug says it does: reported, not a
    /// failure.
    ExpectedFailure {
        /// The known bug.
        bug: String,
        /// The seeds that break the claim.
        seeds: Vec<u64>,
    },
    /// The battle is marked with this known bug, yet its claim holds on every seed: the marker
    /// is stale, a failure until the bug is closed and the marker removed.
    StaleKnownBug(String),
}

impl Verdict {
    /// Whether the matrix passes this battle.
    #[must_use]
    pub const fn passes(&self) -> bool {
        matches!(self, Self::Holds | Self::ExpectedFailure { .. })
    }
}

impl Battle {
    /// The verdict on this battle from `results`, each seed with whether its outcome held the
    /// claim ([`Expected::holds`]): the one rule the matrix test applies, known bugs included.
    #[must_use]
    pub fn verdict(&self, results: &[(u64, bool)]) -> Verdict {
        let broken: Vec<u64> = results
            .iter()
            .filter(|(_, held)| !held)
            .map(|&(seed, _)| seed)
            .collect();
        match (&self.known_bug, broken.is_empty()) {
            (None, true) => Verdict::Holds,
            (None, false) => Verdict::Broken(broken),
            (Some(bug), false) => Verdict::ExpectedFailure {
                bug: bug.clone(),
                seeds: broken,
            },
            (Some(bug), true) => Verdict::StaleKnownBug(bug.clone()),
        }
    }
}

/// One rectangle of an arena's terrain: every cell in it, corners included, is set to plain
/// ground at `level` or, with `ramp`, to a ramp cell storing `level` as its lower landing (as
/// every map stores a ramp) and ascending towards `ramp`.
#[derive(Debug, Clone, Deserialize)]
pub struct ArenaRegion {
    /// The first corner `(x, y)`, in cells.
    pub from: (u32, u32),
    /// The last corner `(x, y)`, inclusive, in cells.
    pub to: (u32, u32),
    /// The cliff level of every cell, 0 to 3; a ramp's lower landing.
    pub level: u8,
    /// The direction the cells ascend towards, for a ramp; `None` for plain ground.
    #[serde(default)]
    pub ramp: Option<RampDir>,
}

/// The arena `battle` plays on: a flat level-0 square of `battle.map_cells` with each terrain
/// region applied in order, then checked as a map document by `sim_map::validate_map`, every
/// check but the count of start locations (a matrix arena has none).
///
/// # Errors
/// [`MatchupError::Map`] for a size the map refuses or a region leaving the map,
/// [`MatchupError::EmptyRegion`] for a region whose corners are reversed, and
/// [`MatchupError::ArenaFormat`] or [`MatchupError::InvalidArena`] for an arena that is not a
/// valid map.
pub fn arena(battle: &Battle) -> Result<GameMap, MatchupError> {
    let mut map = GameMap::new(
        battle.map_cells,
        battle.map_cells,
        MapCell::default_ground(CliffLevel(0)),
    )?;
    for (index, region) in battle.terrain.iter().enumerate() {
        if region.from.0 > region.to.0 || region.from.1 > region.to.1 {
            return Err(MatchupError::EmptyRegion(index));
        }
        let mut cell = MapCell::default_ground(CliffLevel(region.level));
        if let Some(direction) = region.ramp {
            cell.ramp = Some(direction);
            cell.flags = CellFlags::GROUND_PATHABLE | CellFlags::RAMP;
        }
        for y in region.from.1..=region.to.1 {
            for x in region.from.0..=region.to.0 {
                *map.cell_mut(x, y)? = cell.clone();
            }
        }
    }
    let metadata = MapMetadata {
        title: battle.name.clone(),
        author: String::new(),
        description: battle.claim.clone(),
        theme: String::new(),
    };
    let mut errors = validate_map(&MapDocument::from_game_map(&map, metadata)?).errors;
    // A matrix arena places its units by squad, never from start locations, so it has none;
    // every other check applies to it as to a shipped map.
    errors.retain(|error| !matches!(error, MapValidationError::TooFewStartLocations { .. }));
    if !errors.is_empty() {
        return Err(MatchupError::InvalidArena(errors));
    }
    Ok(map)
}

/// One player's forces and instructions.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Side {
    /// Rectangular groups of identical units, spawned in order.
    pub squads: Vec<Squad>,
    /// The standing order, issued once on the first tick.
    #[serde(default)]
    pub order: SideOrder,
    /// Upgrade slugs completed before anything spawns.
    #[serde(default)]
    pub research: Vec<String>,
    /// Issues `UseStim` to the whole side on the first tick.
    #[serde(default)]
    pub stim: bool,
    /// On the first tick, before the standing order, every unit that has an ability switching
    /// it into this mode (catalog `mode_name`) casts it, as a player would burrow a unit that
    /// attacks only burrowed or siege the tanks of a mixed army. `None` casts nothing.
    #[serde(default)]
    pub mode: Option<String>,
    /// Targeted casts on later ticks, each given to the side's first living unit that has the
    /// ability, after the standing order (plan `2026-11-10-spellcaster-mechanics` §10.1).
    #[serde(default)]
    pub casts: Vec<ScriptedCast>,
    /// Completed structures placed for the side before its squads spawn, such as a morph's
    /// required structure (plan `2026-12-15-hellbat-archon-battlecruiser` §7.2). They are no
    /// combatants: neither side's unit lists hold them.
    #[serde(default)]
    pub structures: Vec<PlacedStructure>,
    /// The tick (from 0) the standing order, the squads' own orders and the stim are issued on,
    /// to the side's units alive then (a merged unit in its sources' place); 0, the default,
    /// issues them with the first tick's commands (plan `2026-12-15-hellbat-archon-battlecruiser`
    /// §7.2, battle 47: a merge first, the attack after).
    #[serde(default)]
    pub order_tick: u32,
    /// Morphs the side orders on later ticks, each to all its living units that morph into the
    /// target, in one command, after the standing order (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §7.2).
    #[serde(default)]
    pub morphs: Vec<ScriptedMorph>,
    /// Ticks on which the side orders all its living units that merge to merge, in one command,
    /// so the simulation pairs them by least distance (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §7.2, U-65).
    #[serde(default)]
    pub merges: Vec<u32>,
    /// Autocast switches the side sets on later ticks, each for all its living units with an
    /// autocast of the named ability, in one command (plan `2026-12-16-heal-and-repair` §7.2:
    /// battle 52's Auto-Repair).
    #[serde(default)]
    pub autocasts: Vec<ScriptedAutocast>,
}

/// An autocast switch a side sets on a given tick, as a player would right-click its button.
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptedAutocast {
    /// The tick (from 0, the tick of the standing orders) the command is issued on.
    pub tick: u32,
    /// The ability's catalog `name`; the fixture names it, never production Rust (C5).
    pub ability: String,
    /// The switch's new state; on when omitted.
    #[serde(default = "switched_on")]
    pub on: bool,
}

const fn switched_on() -> bool {
    true
}

/// A completed structure a side places before its squads spawn.
#[derive(Debug, Clone, Deserialize)]
pub struct PlacedStructure {
    /// Catalog slug of the structure.
    pub structure: String,
    /// The footprint's first cell `(x, y)`.
    pub cell: (u32, u32),
}

/// A morph a side orders on a given tick, as a player would click it on a selection.
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptedMorph {
    /// The tick (from 0, the tick of the standing orders) the command is issued on.
    pub tick: u32,
    /// Catalog slug of the archetype the units morph into; the fixture names it (C5).
    pub into: String,
}

/// One cast a side makes on a given tick, as a player would click it.
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptedCast {
    /// The tick (from 0, the tick of the standing orders) the command is issued on.
    pub tick: u32,
    /// The ability's catalog `name`; the fixture names it, never production Rust (C5).
    pub ability: String,
    /// Where the cast is aimed.
    pub at: CastTarget,
}

/// Where a scripted cast is aimed, resolved on its tick from the units alive then.
#[derive(Debug, Clone, Deserialize)]
pub enum CastTarget {
    /// A world point, in world units.
    Point(f32, f32),
    /// The mean position of the living enemy units.
    EnemyCentroid,
    /// The enemy side's first living unit in spawn order.
    FirstEnemy,
    /// The enemy side's first living unit of this catalog slug.
    FirstEnemyOfType(String),
}

/// A rectangular group of identical units.
#[derive(Debug, Clone, Deserialize)]
pub struct Squad {
    /// Catalog slug of the unit.
    pub unit: String,
    /// Number of units.
    pub count: u32,
    /// Units per row; rows grow along +y.
    pub columns: u32,
    /// World position of the first unit.
    pub origin: (f32, f32),
    /// Distance between neighbouring grid points, in world units.
    pub spacing: f32,
    /// Energy each unit starts with instead of its archetype's `start_energy`, so a caster can
    /// cast on the first tick; `None` keeps the archetype's.
    #[serde(default)]
    pub energy: Option<f32>,
    /// A standing order for this squad instead of its side's (a caster that waits while the
    /// army attacks); `None` follows [`Side::order`].
    #[serde(default)]
    pub order: Option<SideOrder>,
}

/// The side's standing order, issued once on the first tick.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub enum SideOrder {
    /// No order: units stand and acquire targets on their own.
    #[default]
    None,
    /// Attack-move to the world point.
    AttackMove(f32, f32),
    /// Focus fire on the enemy side's first unit.
    AttackFirstEnemy,
    /// Hold position.
    HoldPosition,
}

/// The recorded result of a battle.
#[derive(Debug, Clone, Deserialize)]
pub struct Expected {
    /// Inclusive blue survivor count range.
    pub blue: (usize, usize),
    /// Inclusive red survivor count range.
    pub red: (usize, usize),
    /// Inclusive hull range of blue's first unit, when it survives.
    #[serde(default)]
    pub blue_lead_hp: Option<(f32, f32)>,
    /// Inclusive hull range of red's first unit, when it survives.
    #[serde(default)]
    pub red_lead_hp: Option<(f32, f32)>,
    /// Whether blue's first unit must be alive (`true`) or dead (`false`) at the end, for a
    /// claim about one unit's fate (plan `2026-11-10-spellcaster-mechanics` Amendment 6);
    /// `None` claims nothing.
    #[serde(default)]
    pub blue_lead_alive: Option<bool>,
    /// Whether red's first unit must be alive (`true`) or dead (`false`) at the end; `None`
    /// claims nothing.
    #[serde(default)]
    pub red_lead_alive: Option<bool>,
}

impl Expected {
    /// Whether `outcome` meets this expectation: both survivor counts inside their ranges, each
    /// side's lead hull inside its range when both the range and a living lead unit exist, and
    /// each side's lead alive or dead as recorded.
    ///
    /// The one judgement of a battle, shared by the matrix test and the trace tool's matrix
    /// mode, so the tool reports exactly the failures the test would.
    #[must_use]
    pub fn holds(&self, outcome: &Outcome) -> bool {
        (self.blue.0..=self.blue.1).contains(&outcome.blue)
            && (self.red.0..=self.red.1).contains(&outcome.red)
            && within(self.blue_lead_hp, outcome.blue_lead_hull)
            && within(self.red_lead_hp, outcome.red_lead_hull)
            && fate(self.blue_lead_alive, outcome.blue_lead_hull)
            && fate(self.red_lead_alive, outcome.red_lead_hull)
    }
}

/// Whether a lead unit whose hull is `hull` (`None` once it died) meets the recorded `alive`
/// claim; true when nothing is recorded.
fn fate(alive: Option<bool>, hull: Option<SimScalar>) -> bool {
    alive.is_none_or(|alive| alive == hull.is_some())
}

/// Whether `value` lies in the inclusive `range`; true when either is absent (no range recorded,
/// or the lead unit died).
fn within(range: Option<(f32, f32)>, value: Option<SimScalar>) -> bool {
    match (range, value) {
        (Some((low, high)), Some(value)) => (low..=high).contains(&value.to_f32()),
        _ => true,
    }
}

/// What one playthrough of a battle came to, read where [`BattleRun`] stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// Living blue units.
    pub blue: usize,
    /// Living red units.
    pub red: usize,
    /// Life of blue's first unit, in hit points (shields not included); `None` once it died.
    pub blue_lead_hull: Option<SimScalar>,
    /// Life of red's first unit, in hit points (shields not included); `None` once it died.
    pub red_lead_hull: Option<SimScalar>,
}

impl Outcome {
    /// The outcome of `run` as it stands (normally once [`BattleRun::is_finished`]).
    #[must_use]
    pub fn of(run: &BattleRun) -> Self {
        Self {
            blue: living(&run.world, &run.blue),
            red: living(&run.world, &run.red),
            blue_lead_hull: lead_hull(&run.world, &run.blue),
            red_lead_hull: lead_hull(&run.world, &run.red),
        }
    }
}

/// Life of the first of `units`, if it exists and is alive.
fn lead_hull(world: &SimWorld, units: &[EntityId]) -> Option<SimScalar> {
    let lead = world.entities.get(units.first()?)?;
    lead.is_alive().then_some(lead.hp)
}

/// Deterministic spawn nudges for one seed, drawn from a small xorshift generator.
#[derive(Debug, Clone)]
pub struct Jitter {
    state: u64,
    scale: f32,
}

impl Jitter {
    /// A generator for `seed` whose nudges lie in `-scale..=scale` world units.
    #[must_use]
    pub fn new(seed: u64, scale: f32) -> Self {
        Self {
            state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            scale,
        }
    }

    /// Next nudge in `-scale..=scale` world units.
    #[expect(
        clippy::cast_precision_loss,
        reason = "spawn nudges are test scenery; any 16 bits of spread are enough"
    )]
    pub fn next_nudge(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        let unit = (self.state >> 48) as f32 / f32::from(u16::MAX);
        (unit * 2.0 - 1.0) * self.scale
    }
}

/// The fixed-point world point of fixture coordinates `(x, y)`.
#[must_use]
pub fn point(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_f32_lossy(x), SimScalar::from_f32_lossy(y))
}

/// The centre of `side`'s squads as authored: the mean of every unit's grid point, before
/// jitter, in world units. `None` for a side without units.
#[must_use]
pub fn side_centre(side: &Side) -> Option<SimVec2> {
    let (mut sum_x, mut sum_y, mut count) = (0.0_f64, 0.0_f64, 0_u32);
    for squad in &side.squads {
        for index in 0..squad.count {
            let (row, column) = (index / squad.columns, index % squad.columns);
            sum_x += f64::from(squad.origin.0) + f64::from(column) * f64::from(squad.spacing);
            sum_y += f64::from(squad.origin.1) + f64::from(row) * f64::from(squad.spacing);
            count += 1;
        }
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "fixture coordinates are small world positions, well within f32"
    )]
    (count > 0).then(|| {
        point(
            (sum_x / f64::from(count)) as f32,
            (sum_y / f64::from(count)) as f32,
        )
    })
}

/// The facing from `from` towards `towards`: a binary angle, counter-clockwise from +x in the
/// world frame. Heading 0 when there is nothing to face or the two points coincide.
fn facing(from: SimVec2, towards: Option<SimVec2>) -> SimAngle {
    towards.map_or(SimAngle::ZERO, |to| {
        let delta = to - from;
        SimAngle::atan2(delta.y, delta.x)
    })
}

/// Completes `side`'s research for `owner`, places its structures, then spawns its squads row by
/// row, nudged by
/// `jitter`, each unit facing `enemy_centre` (plan `2026-11-04-combat-sc2-alignment` D-8 item
/// 5: with finite hull turning, a side that spawned facing away would start late, an artefact
/// of the fixture). Returns the spawned entities in spawn order.
///
/// # Errors
/// [`MatchupError::Research`], [`MatchupError::UnknownUnit`], [`MatchupError::Structure`] or
/// [`MatchupError::Spawn`].
pub fn spawn_side(
    world: &mut SimWorld,
    owner: PlayerId,
    side: &Side,
    enemy_centre: Option<SimVec2>,
    jitter: &mut Jitter,
) -> Result<Vec<EntityId>, MatchupError> {
    for upgrade in &side.research {
        world
            .research_upgrade(owner, upgrade)
            .map_err(|source| MatchupError::Research {
                upgrade: upgrade.clone(),
                source,
            })?;
    }
    for placed in &side.structures {
        let structure = world
            .catalog
            .id_by_slug(&placed.structure)
            .ok_or_else(|| MatchupError::UnknownUnit(placed.structure.clone()))?;
        world
            .spawn_structure(structure, owner, placed.cell.0, placed.cell.1)
            .map_err(|source| MatchupError::Structure {
                structure: placed.structure.clone(),
                source,
            })?;
    }
    let mut units = Vec::new();
    for squad in &side.squads {
        let unit_type = world
            .catalog
            .id_by_slug(&squad.unit)
            .ok_or_else(|| MatchupError::UnknownUnit(squad.unit.clone()))?;
        for index in 0..squad.count {
            let (row, column) = (index / squad.columns, index % squad.columns);
            #[expect(
                clippy::cast_precision_loss,
                reason = "grid indices are far below f32's integer range"
            )]
            let position = point(
                squad.origin.0 + column as f32 * squad.spacing + jitter.next_nudge(),
                squad.origin.1 + row as f32 * squad.spacing + jitter.next_nudge(),
            );
            let heading = facing(position, enemy_centre);
            let unit = world
                .spawn_unit_facing(unit_type, owner, position, heading)
                .map_err(|source| MatchupError::Spawn {
                    unit: squad.unit.clone(),
                    source,
                })?;
            if let (Some(energy), Some(entity)) = (squad.energy, world.entities.get_mut(&unit)) {
                entity.energy = SimScalar::from_f32_lossy(energy);
            }
            units.push(unit);
        }
    }
    Ok(units)
}

/// The commands that give `side`'s `units` their standing order (and stim) on the first tick:
/// one command for the units that follow [`Side::order`], then one for each squad with its own
/// [`Squad::order`], in squad order. `units` are in spawn order, squad by squad.
///
/// # Errors
/// [`MatchupError::NoEnemyToFocus`] if an order is `AttackFirstEnemy` and `enemies` is empty.
pub fn side_commands(
    owner: PlayerId,
    side: &Side,
    units: &[EntityId],
    enemies: &[EntityId],
) -> Result<Vec<PlayerCommand>, MatchupError> {
    let command = |entities: Vec<EntityId>, order| PlayerCommand {
        player_id: owner,
        entities,
        order,
        queue: false,
    };
    let unit_order = |order: SideOrder| -> Result<Option<UnitOrder>, MatchupError> {
        Ok(match order {
            SideOrder::None => None,
            SideOrder::AttackMove(x, y) => Some(UnitOrder::AttackMove {
                target: point(x, y),
            }),
            SideOrder::AttackFirstEnemy => Some(UnitOrder::attack(
                *enemies.first().ok_or(MatchupError::NoEnemyToFocus)?,
            )),
            SideOrder::HoldPosition => Some(UnitOrder::HoldPosition),
        })
    };
    // Each squad's units, by the squads' counts in spawn order; units beyond them follow the side.
    let mut own_orders = Vec::new();
    let mut followers = Vec::new();
    let mut start = 0_usize;
    for squad in &side.squads {
        let end = start
            .saturating_add(usize::try_from(squad.count).unwrap_or(usize::MAX))
            .min(units.len());
        let members = units.get(start..end).unwrap_or_default();
        match squad.order {
            Some(order) => own_orders.push((members.to_vec(), order)),
            None => followers.extend_from_slice(members),
        }
        start = end;
    }
    followers.extend_from_slice(units.get(start..).unwrap_or_default());
    let mut commands = Vec::new();
    if let Some(order) = unit_order(side.order)? {
        if !followers.is_empty() {
            commands.push(command(followers, order));
        }
    }
    for (members, order) in own_orders {
        if let Some(order) = unit_order(order)? {
            commands.push(command(members, order));
        }
    }
    if side.stim {
        commands.push(command(units.to_vec(), UnitOrder::UseStim));
    }
    Ok(commands)
}

/// The first tick's casts that switch `side`'s `units` into its [`Side::mode`], one command for
/// each unit that has such an ability (each unit's archetype places the ability at its own
/// index), so sieged tanks may stand among marines; empty without a mode.
///
/// # Errors
/// [`MatchupError::NoModeAbility`] if no unit of the side has an ability that switches to the
/// mode (it names the first unit's archetype).
pub fn mode_commands(
    world: &SimWorld,
    owner: PlayerId,
    side: &Side,
    units: &[EntityId],
) -> Result<Vec<PlayerCommand>, MatchupError> {
    let Some(mode) = &side.mode else {
        return Ok(Vec::new());
    };
    let archetype_of = |unit: &EntityId| {
        world
            .entities
            .get(unit)
            .and_then(|entity| world.catalog.get(entity.unit_type_id).ok())
    };
    let commands: Vec<PlayerCommand> = units
        .iter()
        .filter_map(|unit| {
            let index = archetype_of(unit)?.abilities.iter().position(|ability| {
                matches!(
                    &ability.effect,
                    AbilityEffectSpec::SwitchMode { mode_name } if mode_name == mode
                )
            })?;
            Some(PlayerCommand {
                player_id: owner,
                entities: vec![*unit],
                order: UnitOrder::SwitchMode {
                    ability_index: u8::try_from(index).ok()?,
                    direction: ModeDirection::Enter,
                    target: None,
                },
                queue: false,
            })
        })
        .collect();
    if commands.is_empty() {
        return Err(MatchupError::NoModeAbility {
            unit: units
                .first()
                .and_then(archetype_of)
                .map_or_else(String::new, |archetype| archetype.slug.clone()),
            mode: mode.clone(),
        });
    }
    Ok(commands)
}

/// Number of `units` that exist and are alive in `world`.
#[must_use]
pub fn living(world: &SimWorld, units: &[EntityId]) -> usize {
    units
        .iter()
        .filter(|id| {
            world
                .entities
                .get(id)
                .is_some_and(sim_core::Entity::is_alive)
        })
        .count()
}

/// The index of the ability named `ability` in the archetype of `unit`, if it has one.
fn ability_index(
    world: &SimWorld,
    unit: EntityId,
    ability: &str,
) -> Option<(u8, AbilityTargetKind)> {
    let entity = world.entities.get(&unit)?;
    let archetype = world.catalog.get(entity.unit_type_id).ok()?;
    let index = archetype
        .abilities
        .iter()
        .position(|spec| spec.name == ability)?;
    let kind = archetype.abilities.get(index)?.target_kind;
    Some((u8::try_from(index).ok()?, kind))
}

/// The mean position of the living `units`, in world units; `None` when none lives.
fn centroid(world: &SimWorld, units: &[EntityId]) -> Option<SimVec2> {
    let (mut sum, mut count) = (SimVec2::ZERO, 0_i32);
    for unit in units {
        if let Some(entity) = world.entities.get(unit).filter(|e| e.is_alive()) {
            sum += entity.position;
            count += 1;
        }
    }
    (count > 0).then(|| SimVec2::new(sum.x / count, sum.y / count))
}

/// The command of `cast` by `owner`'s first living unit among `units` that has the ability,
/// aimed per [`CastTarget`] at the living `enemies`; `None` when no such caster or target lives
/// on the tick.
fn cast_command(
    world: &SimWorld,
    owner: PlayerId,
    cast: &ScriptedCast,
    units: &[EntityId],
    enemies: &[EntityId],
) -> Option<PlayerCommand> {
    let (caster, (ability_index, kind)) = units.iter().find_map(|&unit| {
        let alive = world
            .entities
            .get(&unit)
            .is_some_and(sim_core::Entity::is_alive);
        alive
            .then(|| ability_index(world, unit, &cast.ability))
            .flatten()
            .map(|found| (unit, found))
    })?;
    let first_enemy = |slug: Option<&str>| {
        enemies.iter().copied().find(|id| {
            world.entities.get(id).is_some_and(|e| {
                e.is_alive()
                    && slug.is_none_or(|slug| {
                        world
                            .catalog
                            .get(e.unit_type_id)
                            .is_ok_and(|arch| arch.slug == slug)
                    })
            })
        })
    };
    let (point, unit) = match &cast.at {
        CastTarget::Point(x, y) => (point(*x, *y), None),
        CastTarget::EnemyCentroid => (centroid(world, enemies)?, None),
        CastTarget::FirstEnemy => {
            let id = first_enemy(None)?;
            (world.entities.get(&id)?.position, Some(id))
        }
        CastTarget::FirstEnemyOfType(slug) => {
            let id = first_enemy(Some(slug))?;
            (world.entities.get(&id)?.position, Some(id))
        }
    };
    let (target_pos, target_entity) = if kind == AbilityTargetKind::TargetEntity {
        (None, Some(unit?))
    } else {
        (Some(point), None)
    };
    Some(PlayerCommand {
        player_id: owner,
        entities: vec![caster],
        order: UnitOrder::CastAbility {
            ability_index,
            target_pos,
            target_entity,
        },
        queue: false,
    })
}

/// Fails with [`MatchupError::NoCastAbility`] when one of `side`'s scripted casts names an
/// ability none of `units` has.
fn check_casts(world: &SimWorld, side: &Side, units: &[EntityId]) -> Result<(), MatchupError> {
    for cast in &side.casts {
        if !units
            .iter()
            .any(|&unit| ability_index(world, unit, &cast.ability).is_some())
        {
            return Err(MatchupError::NoCastAbility(cast.ability.clone()));
        }
    }
    Ok(())
}

/// The command ordering `owner`'s living `units` that morph into `into` to morph, or `None` when
/// none lives (plan `2026-12-15-hellbat-archon-battlecruiser` §7.2).
fn morph_command(
    world: &SimWorld,
    owner: PlayerId,
    into: &str,
    units: &[EntityId],
) -> Option<PlayerCommand> {
    let target = world.catalog.id_by_slug(into)?;
    let morphing: Vec<EntityId> = units
        .iter()
        .copied()
        .filter(|unit| {
            world.entities.get(unit).is_some_and(|entity| {
                entity.is_alive()
                    && world
                        .catalog
                        .get(entity.unit_type_id)
                        .is_ok_and(|archetype| {
                            archetype
                                .capabilities
                                .morphs
                                .iter()
                                .any(|morph| morph.into == into)
                        })
            })
        })
        .collect();
    (!morphing.is_empty()).then_some(PlayerCommand {
        player_id: owner,
        entities: morphing,
        order: UnitOrder::Morph { into: target },
        queue: false,
    })
}

/// The command ordering `owner`'s living `units` that merge to merge as one selection, which
/// the simulation pairs by least distance (U-65), or `None` when none lives.
fn merge_command(world: &SimWorld, owner: PlayerId, units: &[EntityId]) -> Option<PlayerCommand> {
    let merging: Vec<EntityId> = units
        .iter()
        .copied()
        .filter(|unit| {
            world.entities.get(unit).is_some_and(|entity| {
                entity.is_alive()
                    && world
                        .catalog
                        .get(entity.unit_type_id)
                        .is_ok_and(|archetype| archetype.capabilities.merge.is_some())
            })
        })
        .collect();
    (!merging.is_empty()).then_some(PlayerCommand {
        player_id: owner,
        entities: merging,
        order: UnitOrder::Merge { partner: None },
        queue: false,
    })
}

/// The autocast key of the ability named `ability` on `unit`'s archetype, if an autocast of the
/// archetype names it.
fn autocast_key(world: &SimWorld, unit: EntityId, ability: &str) -> Option<sim_types::AutocastKey> {
    let entity = world.entities.get(&unit)?;
    let archetype = world.catalog.get(entity.unit_type_id).ok()?;
    archetype.capabilities.autocasts.iter().find_map(|spec| {
        let named =
            matches!(&spec.source, sim_types::AutocastSource::Ability(name) if name == ability);
        named
            .then(|| world.catalog.autocast_key(archetype, spec))
            .flatten()
    })
}

/// The command switching the autocast of `switch.ability` of `owner`'s living `units` that have
/// it (those sharing the first such unit's key) to `switch.on`, or `None` when none lives (plan
/// `2026-12-16-heal-and-repair` §7.2).
fn autocast_command(
    world: &SimWorld,
    owner: PlayerId,
    switch: &ScriptedAutocast,
    units: &[EntityId],
) -> Option<PlayerCommand> {
    let living = |unit: &EntityId| {
        world
            .entities
            .get(unit)
            .is_some_and(sim_core::Entity::is_alive)
    };
    let key = units
        .iter()
        .filter(|unit| living(unit))
        .find_map(|&unit| autocast_key(world, unit, &switch.ability))?;
    let switched: Vec<EntityId> = units
        .iter()
        .copied()
        .filter(|unit| living(unit) && autocast_key(world, *unit, &switch.ability) == Some(key))
        .collect();
    Some(PlayerCommand {
        player_id: owner,
        entities: switched,
        order: UnitOrder::SetAutocast {
            ability: key,
            on: switch.on,
        },
        queue: false,
    })
}

/// Fails with [`MatchupError::NoMorph`], [`MatchupError::NoMerge`] or
/// [`MatchupError::NoAutocast`] when `side` scripts a morph, a merge or an autocast switch that
/// none of `units` can make.
fn check_morphs_and_merges(
    world: &SimWorld,
    side: &Side,
    units: &[EntityId],
) -> Result<(), MatchupError> {
    for morph in &side.morphs {
        if world.catalog.id_by_slug(&morph.into).is_none() {
            return Err(MatchupError::UnknownUnit(morph.into.clone()));
        }
        if morph_command(world, BLUE, &morph.into, units).is_none() {
            return Err(MatchupError::NoMorph(morph.into.clone()));
        }
    }
    if !side.merges.is_empty() && merge_command(world, BLUE, units).is_none() {
        return Err(MatchupError::NoMerge);
    }
    for switch in &side.autocasts {
        if autocast_command(world, BLUE, switch, units).is_none() {
            return Err(MatchupError::NoAutocast(switch.ability.clone()));
        }
    }
    Ok(())
}

/// Puts each merged unit of `merges` owned by `owner` in its first source's place in `units`
/// and drops its other source, so the side's lists follow its units (plan
/// `2026-12-15-hellbat-archon-battlecruiser` §7.2).
fn follow_merges(units: &mut Vec<EntityId>, owner: PlayerId, merges: &[sim_types::MergedView]) {
    for merge in merges.iter().filter(|merge| merge.owner == owner) {
        let Some(first) = units.iter().position(|unit| merge.sources.contains(unit)) else {
            continue;
        };
        units[first] = merge.into;
        units.retain(|unit| !merge.sources.contains(unit));
    }
}

/// One battle in progress: the world, both sides' units and the first tick's commands.
pub struct BattleRun {
    /// The battle's world; read it between steps, never mutate it.
    pub world: SimWorld,
    /// Blue's units in spawn order; a merged unit takes its first source's place.
    pub blue: Vec<EntityId>,
    /// Red's units in spawn order; a merged unit takes its first source's place.
    pub red: Vec<EntityId>,
    /// Both sides as the fixture states them, for the orders, morphs and merges of later ticks.
    sides: [Side; 2],
    /// Commands issued on the next tick: the standing orders before the first tick, then none.
    commands: Vec<PlayerCommand>,
    /// Both sides' scripted casts with the casting player, issued on their ticks.
    casts: Vec<(PlayerId, ScriptedCast)>,
    /// Ticks stepped so far.
    ticks_played: u32,
    /// The tick limit.
    tick_limit: u32,
}

impl BattleRun {
    /// Builds `battle`'s world with `catalogs` and RNG `seed`, nudging spawns by up to `jitter`
    /// world units per axis, and prepares the first tick's commands.
    ///
    /// # Errors
    /// Every [`MatchupError`] of the arena and the two sides' setup.
    pub fn new(
        battle: &Battle,
        catalogs: RuntimeCatalogs,
        seed: u64,
        jitter: f32,
    ) -> Result<Self, MatchupError> {
        let map = arena(battle)?;
        let mut world = SimWorld::with_catalogs(map, seed, catalogs.units, catalogs.upgrades)
            .map_err(MatchupError::World)?;
        let mut nudges = Jitter::new(seed, jitter);
        let (blue_centre, red_centre) = (side_centre(&battle.blue), side_centre(&battle.red));
        let blue = spawn_side(&mut world, BLUE, &battle.blue, red_centre, &mut nudges)?;
        let red = spawn_side(&mut world, RED, &battle.red, blue_centre, &mut nudges)?;
        check_casts(&world, &battle.blue, &blue)?;
        check_casts(&world, &battle.red, &red)?;
        check_morphs_and_merges(&world, &battle.blue, &blue)?;
        check_morphs_and_merges(&world, &battle.red, &red)?;
        let casts = (battle.blue.casts.iter().map(|cast| (BLUE, cast.clone())))
            .chain(battle.red.casts.iter().map(|cast| (RED, cast.clone())))
            .collect();
        // A player switches modes, then gives the order: a mode switch given without Shift
        // replaces the unit's orders (plan `2026-11-09-client-mode-commands` D-6a).
        let mut commands = mode_commands(&world, BLUE, &battle.blue, &blue)?;
        commands.extend(mode_commands(&world, RED, &battle.red, &red)?);
        // A side's orders are checked now even when they are deferred (`Side::order_tick`).
        for (owner, side, units, enemies) in [
            (BLUE, &battle.blue, &blue, &red),
            (RED, &battle.red, &red, &blue),
        ] {
            let orders = side_commands(owner, side, units, enemies)?;
            if side.order_tick == 0 {
                commands.extend(orders);
            }
        }
        Ok(Self {
            world,
            blue,
            red,
            sides: [battle.blue.clone(), battle.red.clone()],
            commands,
            casts,
            ticks_played: 0,
            tick_limit: battle.ticks,
        })
    }

    /// Whether the battle is over: the tick limit is reached, or, when both sides started with
    /// units, one side has none alive.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        let two_sided = !self.blue.is_empty() && !self.red.is_empty();
        self.ticks_played >= self.tick_limit
            || (two_sided
                && (living(&self.world, &self.blue) == 0 || living(&self.world, &self.red) == 0))
    }

    /// Ticks stepped so far.
    #[must_use]
    pub fn ticks_played(&self) -> u32 {
        self.ticks_played
    }

    /// Steps one tick, issuing the standing orders on the first, and returns the diagnostics the
    /// simulation raised during it. Does nothing once [`Self::is_finished`] is true.
    pub fn step(&mut self) -> Vec<sim_core::SimulationDiagnostic> {
        if self.is_finished() {
            return Vec::new();
        }
        let mut commands = std::mem::take(&mut self.commands);
        self.scripted_commands(&mut commands);
        for (owner, cast) in self
            .casts
            .iter()
            .filter(|(_, c)| c.tick == self.ticks_played)
        {
            let (units, enemies) = if *owner == BLUE {
                (&self.blue, &self.red)
            } else {
                (&self.red, &self.blue)
            };
            commands.extend(cast_command(&self.world, *owner, cast, units, enemies));
        }
        self.world.step(&TickBundle {
            tick: Tick(self.ticks_played),
            commands,
            state_checksum: None,
        });
        self.ticks_played += 1;
        let merges = self.world.completed_merges();
        follow_merges(&mut self.blue, BLUE, merges);
        follow_merges(&mut self.red, RED, merges);
        self.world.drain_diagnostics().collect()
    }

    /// Adds this tick's deferred standing orders, morphs, merges and autocast switches of both
    /// sides to
    /// `commands`, in that order, each side blue first (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` §7.2).
    fn scripted_commands(&self, commands: &mut Vec<PlayerCommand>) {
        let tick = self.ticks_played;
        for (owner, side, units, enemies) in [
            (BLUE, &self.sides[0], &self.blue, &self.red),
            (RED, &self.sides[1], &self.red, &self.blue),
        ] {
            if side.order_tick == tick && tick > 0 {
                // Checked when the run was built: the enemy side spawned units.
                if let Ok(orders) = side_commands(owner, side, units, enemies) {
                    commands.extend(orders);
                }
            }
            for morph in side.morphs.iter().filter(|morph| morph.tick == tick) {
                commands.extend(morph_command(&self.world, owner, &morph.into, units));
            }
            if side.merges.contains(&tick) {
                commands.extend(merge_command(&self.world, owner, units));
            }
            for switch in side.autocasts.iter().filter(|switch| switch.tick == tick) {
                commands.extend(autocast_command(&self.world, owner, switch, units));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_matrix_parses_and_names_its_battles_uniquely() -> Result<(), MatchupError> {
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let mut names: Vec<_> = matrix.battles.iter().map(|b| b.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), matrix.battles.len());
        assert!(matches!(
            matrix.battle("no such battle"),
            Err(MatchupError::UnknownBattle(_))
        ));
        Ok(())
    }

    /// A battle without a known bug holds when every seed of record holds its claim and breaks
    /// otherwise; one marked with a known bug is an expected failure while some seed breaks the
    /// claim, and a stale marker once every seed holds it (plan `2026-11-20-contact-solver`
    /// Amendment 19, Q0103).
    #[test]
    fn a_known_bug_turns_a_broken_claim_into_an_expected_failure_and_goes_stale_when_it_holds() {
        let plain = bare_battle(Vec::new());
        assert_eq!(plain.verdict(&[(1, true), (2, true)]), Verdict::Holds);
        assert_eq!(
            plain.verdict(&[(1, true), (2, false)]),
            Verdict::Broken(vec![2])
        );
        let marked = Battle {
            known_bug: Some("B-192".to_owned()),
            ..bare_battle(Vec::new())
        };
        assert_eq!(
            marked.verdict(&[(1, false), (2, true), (3, false)]),
            Verdict::ExpectedFailure {
                bug: "B-192".to_owned(),
                seeds: vec![1, 3],
            }
        );
        assert_eq!(
            marked.verdict(&[(1, true), (2, true)]),
            Verdict::StaleKnownBug("B-192".to_owned())
        );
        assert!(Verdict::Holds.passes());
        assert!(!Verdict::Broken(vec![2]).passes());
        assert!(Verdict::ExpectedFailure {
            bug: "B-192".to_owned(),
            seeds: vec![1],
        }
        .passes());
        assert!(!Verdict::StaleKnownBug("B-192".to_owned()).passes());
    }

    /// The fixture may mark a battle with a known bug and leaves the shipped matrix clean once
    /// all known bugs (`B-192`) are resolved.
    #[test]
    fn the_fixture_reads_a_known_bug_marker() -> Result<(), MatchupError> {
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let marked: Vec<_> = matrix
            .battles
            .iter()
            .filter_map(|b| b.known_bug.as_deref().map(|bug| (b.name.as_str(), bug)))
            .collect();
        assert!(
            marked.is_empty(),
            "shipped matrix has no open known_bug: {marked:?}"
        );

        let sample = r#"(
            seeds: [1],
            spawn_jitter: 0.0,
            battles: [(
                name: "sample_bugged",
                claim: "sample",
                map_cells: 64,
                ticks: 10,
                known_bug: Some("B-192"),
                blue: (squads: [], order: HoldPosition),
                red: (squads: [], order: HoldPosition),
                expect: (blue: (1, 1), red: (0, 0)),
            )],
        )"#;
        let parsed = Matrix::from_ron_str(sample)?;
        let sample_marked: Vec<_> = parsed
            .battles
            .iter()
            .filter_map(|b| b.known_bug.as_deref().map(|bug| (b.name.as_str(), bug)))
            .collect();
        assert_eq!(sample_marked, [("sample_bugged", "B-192")]);
        Ok(())
    }

    /// A battle on a 32-cell arena with `terrain`, no units, for the arena tests.
    fn bare_battle(terrain: Vec<ArenaRegion>) -> Battle {
        Battle {
            name: "arena".to_owned(),
            claim: "arena test".to_owned(),
            map_cells: 32,
            terrain,
            ticks: 1,
            blue: Side {
                squads: Vec::new(),
                order: SideOrder::default(),
                research: Vec::new(),
                stim: false,
                mode: None,
                casts: Vec::new(),
                ..Side::default()
            },
            red: Side {
                squads: Vec::new(),
                order: SideOrder::default(),
                research: Vec::new(),
                stim: false,
                mode: None,
                casts: Vec::new(),
                ..Side::default()
            },
            expect: Expected {
                blue: (0, 0),
                red: (0, 0),
                blue_lead_hp: None,
                red_lead_hp: None,
                blue_lead_alive: None,
                red_lead_alive: None,
            },
            known_bug: None,
        }
    }

    /// Plan `2026-11-23-splash-cliff-levels` §7.4: regions apply in order; a plateau with a
    /// ramp up to it leaves the plateau's cells at its level, the ramp's cells ramps storing the
    /// lower landing, and every other cell flat level 0.
    #[test]
    fn terrain_regions_apply_in_order() -> Result<(), MatchupError> {
        let map = arena(&bare_battle(vec![
            ArenaRegion {
                from: (16, 0),
                to: (31, 31),
                level: 1,
                ramp: None,
            },
            ArenaRegion {
                from: (13, 10),
                to: (15, 13),
                level: 0,
                ramp: Some(RampDir::East),
            },
        ]))?;
        for y in 0..32 {
            for x in 0..32 {
                let cell = map.cell(x, y)?;
                let ramp = (13..=15).contains(&x) && (10..=13).contains(&y);
                let level = u8::from(x >= 16);
                assert_eq!(cell.cliff_level, CliffLevel(level), "({x}, {y})");
                assert_eq!(cell.ramp, ramp.then_some(RampDir::East), "({x}, {y})");
                assert_eq!(cell.flags.contains(CellFlags::RAMP), ramp, "({x}, {y})");
            }
        }
        let flat = arena(&bare_battle(Vec::new()))?;
        assert!(flat
            .cells()
            .iter()
            .all(|cell| cell.cliff_level == CliffLevel(0)));
        Ok(())
    }

    /// An arena its terrain leaves invalid is refused, naming why: a ramp on the top level
    /// (`sim_map::validate_map`), a region off the map, and reversed corners.
    #[test]
    fn an_invalid_arena_is_refused() {
        let top_ramp = bare_battle(vec![ArenaRegion {
            from: (4, 4),
            to: (6, 6),
            level: 3,
            ramp: Some(RampDir::North),
        }]);
        assert!(matches!(
            arena(&top_ramp),
            Err(MatchupError::InvalidArena(errors)) if !errors.is_empty()
        ));
        let off_map = bare_battle(vec![ArenaRegion {
            from: (30, 0),
            to: (32, 3),
            level: 1,
            ramp: None,
        }]);
        assert!(matches!(arena(&off_map), Err(MatchupError::Map(_))));
        let reversed = bare_battle(vec![ArenaRegion {
            from: (5, 0),
            to: (4, 3),
            level: 1,
            ramp: None,
        }]);
        assert!(matches!(
            arena(&reversed),
            Err(MatchupError::EmptyRegion(0))
        ));
    }

    #[test]
    fn only_the_first_seed_of_record_plays_without_jitter() -> Result<(), MatchupError> {
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let first = matrix.seeds[0];
        assert!(matrix.jitter_for(first).abs() < f32::EPSILON);
        for &seed in &matrix.seeds[1..] {
            assert!((matrix.jitter_for(seed) - matrix.spawn_jitter).abs() < f32::EPSILON);
        }
        Ok(())
    }

    #[test]
    fn nudges_stay_within_scale_and_differ_between_seeds() {
        let mut first = Jitter::new(11, 0.12);
        let mut second = Jitter::new(22, 0.12);
        let a = first.next_nudge();
        assert!(a.abs() <= 0.12);
        assert!((a - second.next_nudge()).abs() > f32::EPSILON);
    }

    fn outcome(blue: usize, red: usize, blue_lead: Option<f32>) -> Outcome {
        Outcome {
            blue,
            red,
            blue_lead_hull: blue_lead.map(SimScalar::from_f32_lossy),
            red_lead_hull: None,
        }
    }

    #[test]
    fn an_expectation_holds_inside_its_ranges_and_ignores_a_dead_lead() {
        let expected = Expected {
            blue: (1, 2),
            red: (0, 0),
            blue_lead_hp: Some((10.0, 20.0)),
            red_lead_hp: Some((1.0, 2.0)),
            blue_lead_alive: None,
            red_lead_alive: None,
        };
        assert!(expected.holds(&outcome(1, 0, Some(10.0))));
        assert!(expected.holds(&outcome(2, 0, Some(20.0))));
        // A dead lead unit has no hull to judge; the survivor counts still apply.
        assert!(expected.holds(&outcome(2, 0, None)));
        assert!(!expected.holds(&outcome(3, 0, Some(15.0))));
        assert!(!expected.holds(&outcome(1, 1, Some(15.0))));
        assert!(!expected.holds(&outcome(1, 0, Some(9.5))));
        assert!(!expected.holds(&outcome(1, 0, Some(20.5))));
    }

    #[test]
    fn a_recorded_lead_fate_must_match_and_an_absent_one_claims_nothing() {
        let alive = Expected {
            blue: (0, 5),
            red: (0, 0),
            blue_lead_hp: None,
            red_lead_hp: None,
            blue_lead_alive: Some(true),
            red_lead_alive: None,
        };
        assert!(alive.holds(&outcome(1, 0, Some(1.0))));
        assert!(!alive.holds(&outcome(1, 0, None)), "the lead died");
        let dead = Expected {
            blue_lead_alive: Some(false),
            ..alive.clone()
        };
        assert!(dead.holds(&outcome(1, 0, None)));
        assert!(!dead.holds(&outcome(1, 0, Some(1.0))), "the lead lives");
        // The survivor counts still apply on top of the fate.
        assert!(!dead.holds(&outcome(6, 0, None)));
        let unclaimed = Expected {
            blue_lead_alive: None,
            ..alive
        };
        assert!(unclaimed.holds(&outcome(1, 0, None)));
        assert!(unclaimed.holds(&outcome(1, 0, Some(1.0))));
    }

    /// A side of one squad of `count` units in one row from `origin`, 2 world units apart.
    fn row(origin: (f32, f32), count: u32) -> Side {
        Side {
            squads: vec![Squad {
                unit: "pulse_bot".to_owned(),
                count,
                columns: count,
                origin,
                spacing: 2.0,
                energy: None,
                order: None,
            }],
            order: SideOrder::None,
            research: Vec::new(),
            stim: false,
            mode: None,
            casts: Vec::new(),
            ..Side::default()
        }
    }

    #[test]
    fn a_side_centre_is_the_mean_of_its_grid_points() {
        assert_eq!(side_centre(&row((10.0, 20.0), 3)), Some(point(12.0, 20.0)));
        assert_eq!(side_centre(&row((10.0, 20.0), 0)), None);
    }

    #[test]
    fn a_two_group_battle_spawns_each_group_facing_the_others_centre(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let mut battle = matrix.battle("33_24_marines_vs_12_zealots")?.clone();
        // Blue west of red, and red north-east of blue: neither faces +x by accident.
        battle.blue = row((10.0, 10.0), 3);
        battle.red = row((20.0, 30.0), 2);
        let run = BattleRun::new(&battle, crate::shipped_catalogs(), 1, 0.0)?;
        for (units, enemy) in [
            (&run.blue, point(21.0, 30.0)),
            (&run.red, point(12.0, 10.0)),
        ] {
            for id in units {
                let unit = run.world.entities.get(id).ok_or("unit missing")?;
                let delta = enemy - unit.position;
                let towards = SimAngle::atan2(delta.y, delta.x);
                assert_eq!(unit.heading, towards, "unit {id:?}");
                assert_ne!(unit.heading, SimAngle::ZERO, "unit {id:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn focusing_an_empty_enemy_side_is_an_error() {
        let side = Side {
            squads: Vec::new(),
            order: SideOrder::AttackFirstEnemy,
            research: Vec::new(),
            stim: false,
            mode: None,
            casts: Vec::new(),
            ..Side::default()
        };
        assert!(matches!(
            side_commands(BLUE, &side, &[], &[]),
            Err(MatchupError::NoEnemyToFocus)
        ));
    }

    /// A side of two `unit`s asking for `mode`, spawned in a battle against one worker row.
    fn mode_run(unit: &str, mode: &str) -> Result<BattleRun, MatchupError> {
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let mut battle = matrix.battle("33_24_marines_vs_12_zealots")?.clone();
        battle.blue = row((10.0, 10.0), 2);
        battle.blue.squads[0].unit = unit.to_owned();
        battle.blue.mode = Some(mode.to_owned());
        battle.red = row((40.0, 40.0), 1);
        BattleRun::new(&battle, crate::shipped_catalogs(), 1, 0.0)
    }

    #[test]
    fn a_side_with_a_mode_casts_its_switch_on_the_first_tick(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut run = mode_run("railgun_crawler", "siege_mode")?;
        let casts: Vec<_> = run
            .commands
            .iter()
            .filter(|command| matches!(command.order, UnitOrder::SwitchMode { .. }))
            .collect();
        assert_eq!(casts.len(), 2, "one cast a unit");
        run.step();
        for id in &run.blue {
            let unit = run.world.entities.get(id).ok_or("unit missing")?;
            assert!(unit.channeling_remaining_ticks > 0, "the switch has begun");
        }
        Ok(())
    }

    /// The slug and mode name of the first shipped archetype with an ability that switches it
    /// into a mode whose stance takes Hold Position and whose entering channel is not
    /// interruptible, found by property, not by name (C5).
    fn a_mode_that_takes_hold_position() -> Result<(String, String), Box<dyn std::error::Error>> {
        let catalogs = crate::shipped_catalogs();
        let found = catalogs.units.archetypes().find_map(|archetype| {
            archetype
                .abilities
                .iter()
                // A transient switch (a cloak, plan `2026-11-05-sc2-deviation-fixes` Amendment
                // 31) takes no channel and is locked until researched.
                .filter(|ability| !ability.transient)
                // The Burrow research gates the Swarm burrows (plan `2026-12-08-zerg-burrow`
                // D-6); a battle researches nothing.
                .filter(|ability| {
                    !catalogs
                        .upgrades
                        .unlocks_ability(&archetype.slug, &ability.name)
                })
                .find_map(|ability| match &ability.effect {
                    // An interruptible switch (a burrow, the Thor's payload) is ended by the
                    // standing order given after it (plan `2026-12-12-sc2-mechanic-gaps` D-5,
                    // Q0216 U-40), so only a switch that runs on can show the order surviving.
                    AbilityEffectSpec::SwitchMode { mode_name } => archetype
                        .get_mode(mode_name)
                        .filter(|mode| mode.orders.hold_position && !mode.interruptible_enter)
                        .map(|_| (archetype.slug.clone(), mode_name.clone())),
                    _ => None,
                })
        });
        found.ok_or_else(|| "no shipped mode takes Hold Position".into())
    }

    #[test]
    fn mode_commands_precede_the_standing_order_which_survives_the_switch(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // A standing order given after a switch survives it, for a stance that takes the order
        // (plan 2026-11-23-stance-checked-orders D-5).
        let (unit, mode) = a_mode_that_takes_hold_position()?;
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let mut battle = matrix.battle("33_24_marines_vs_12_zealots")?.clone();
        battle.blue = row((10.0, 10.0), 2);
        battle.blue.squads[0].unit = unit;
        battle.blue.mode = Some(mode);
        battle.blue.order = SideOrder::HoldPosition;
        battle.red = row((40.0, 40.0), 1);
        let mut run = BattleRun::new(&battle, crate::shipped_catalogs(), 1, 0.0)?;
        let first_side_order = run
            .commands
            .iter()
            .position(|command| !matches!(command.order, UnitOrder::SwitchMode { .. }))
            .ok_or("the side has a standing order")?;
        assert!(first_side_order > 0, "the side casts its switch");
        assert!(
            run.commands[first_side_order..]
                .iter()
                .all(|command| !matches!(command.order, UnitOrder::SwitchMode { .. })),
            "every cast comes before every standing order"
        );
        run.step();
        for id in &run.blue {
            let unit = run.world.entities.get(id).ok_or("unit missing")?;
            assert!(unit.channeling_remaining_ticks > 0, "the switch has begun");
            assert!(
                unit.is_holding_position,
                "the switch did not clear the order given after it"
            );
        }
        Ok(())
    }

    /// Whether `unit`, named in a first-tick `order`, took it: its settled stance has the order
    /// and, after the tick, it holds (Hold Position) or carries no order but an acquired attack
    /// (Stop).
    fn took(world: &SimWorld, unit: EntityId, order: &UnitOrder) -> Result<bool, String> {
        let entity = world
            .entities
            .get(&unit)
            .ok_or_else(|| format!("unit {unit:?} missing"))?;
        let archetype = world
            .catalog
            .get(entity.unit_type_id)
            .map_err(|error| error.to_string())?;
        let stance = entity.settled_stance_orders(archetype);
        Ok(match order {
            UnitOrder::HoldPosition => stance.hold_position && entity.is_holding_position,
            UnitOrder::Stop => {
                stance.stop
                    && entity.order_queue.iter().all(|queued| {
                        matches!(
                            queued,
                            UnitOrder::AttackTarget {
                                origin: sim_types::AttackOrigin::Acquired,
                                ..
                            }
                        )
                    })
            }
            _ => true,
        })
    }

    #[test]
    fn no_matrix_battle_scripts_a_stop_or_hold_that_misses_a_unit_it_names(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // P-9 (plan 2026-11-23-stance-checked-orders D-5): a scripted Stop or Hold Position
        // reaches every unit it names, so no battle depends on an order its unit's stance lacks.
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let seed = matrix.seeds[0];
        let mut missed = Vec::new();
        for battle in &matrix.battles {
            let mut run = BattleRun::new(
                battle,
                crate::shipped_catalogs(),
                seed,
                matrix.jitter_for(seed),
            )?;
            let named: Vec<(EntityId, UnitOrder)> = run
                .commands
                .iter()
                .filter(|command| {
                    matches!(command.order, UnitOrder::Stop | UnitOrder::HoldPosition)
                })
                .flat_map(|command| {
                    command
                        .entities
                        .iter()
                        .map(|&unit| (unit, command.order.clone()))
                })
                .collect();
            run.step();
            for (unit, order) in &named {
                if !took(&run.world, *unit, order)? {
                    missed.push(battle.name.clone());
                    break;
                }
            }
        }
        assert!(
            missed.is_empty(),
            "battles whose scripted Stop or Hold Position misses a unit: {missed:?}"
        );
        Ok(())
    }

    /// Whether `unit`, named in a first-tick attack `order`, took it (plan
    /// `2026-11-24-attack-orders` P-9): an `AttackTarget` leaves the unit's queue with that
    /// explicit target, and an `AttackMove` names only a unit that is mobile in its settled
    /// stance and whose settled stance has an A command, so that movement admission's filter
    /// (plan `2026-11-24-attack-orders` D-9) drops none of them, and the unit took it.
    fn took_attack(world: &SimWorld, unit: EntityId, order: &UnitOrder) -> Result<bool, String> {
        let entity = world
            .entities
            .get(&unit)
            .ok_or_else(|| format!("unit {unit:?} missing"))?;
        let archetype = world
            .catalog
            .get(entity.unit_type_id)
            .map_err(|error| error.to_string())?;
        Ok(match order {
            UnitOrder::AttackTarget { .. } => entity.order_queue.contains(order),
            UnitOrder::AttackMove { .. } => {
                !entity.immobile_after_channel(archetype)
                    && entity.settled_attack_command(archetype) != sim_types::AttackCommand::None
                    && entity.order_queue.contains(order)
            }
            _ => true,
        })
    }

    #[test]
    fn no_matrix_battle_scripts_an_attack_that_misses_a_unit_it_names(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // P-9 (plan 2026-11-24-attack-orders): a scripted first-tick `AttackTarget` reaches
        // every unit it names, and a scripted `AttackMove` names only mobile units with an A
        // command, each of which took it (D-9).
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let seed = matrix.seeds[0];
        let (mut missed, mut attacks, mut moves) = (Vec::new(), 0, 0);
        for battle in &matrix.battles {
            let mut run = BattleRun::new(
                battle,
                crate::shipped_catalogs(),
                seed,
                matrix.jitter_for(seed),
            )?;
            let named: Vec<(EntityId, UnitOrder)> = run
                .commands
                .iter()
                .filter(|command| {
                    matches!(
                        command.order,
                        UnitOrder::AttackTarget { .. } | UnitOrder::AttackMove { .. }
                    )
                })
                .flat_map(|command| {
                    command
                        .entities
                        .iter()
                        .map(|&unit| (unit, command.order.clone()))
                })
                .collect();
            for (_, order) in &named {
                match order {
                    UnitOrder::AttackTarget { .. } => attacks += 1,
                    _ => moves += 1,
                }
            }
            run.step();
            for (unit, order) in &named {
                if !took_attack(&run.world, *unit, order)? {
                    missed.push(battle.name.clone());
                    break;
                }
            }
        }
        assert!(
            attacks > 0 && moves > 0,
            "{attacks} attacks, {moves} attack-moves scripted"
        );
        assert!(
            missed.is_empty(),
            "battles whose scripted attack misses a unit: {missed:?}"
        );
        Ok(())
    }

    #[test]
    fn a_squad_with_its_own_order_gets_it_and_the_rest_follow_the_side() -> Result<(), MatchupError>
    {
        let mut side = row((10.0, 10.0), 2);
        side.order = SideOrder::HoldPosition;
        let mut waiting = side.squads[0].clone();
        waiting.count = 1;
        waiting.order = Some(SideOrder::None);
        side.squads.insert(0, waiting);
        let mut charging = side.squads[1].clone();
        charging.order = Some(SideOrder::AttackMove(30.0, 30.0));
        side.squads.push(charging);
        let units: Vec<_> = (1..=5).map(EntityId).collect();
        let commands = side_commands(BLUE, &side, &units, &[])?;
        let orders: Vec<_> = commands
            .iter()
            .map(|command| (command.entities.clone(), command.order.clone()))
            .collect();
        assert_eq!(
            orders,
            vec![
                (vec![EntityId(2), EntityId(3)], UnitOrder::HoldPosition),
                (
                    vec![EntityId(4), EntityId(5)],
                    UnitOrder::AttackMove {
                        target: point(30.0, 30.0)
                    }
                ),
            ],
            "the side's order first, then each squad's own; a squad told None gets nothing"
        );
        Ok(())
    }

    #[test]
    fn only_the_units_that_have_the_mode_switch_into_it() -> Result<(), Box<dyn std::error::Error>>
    {
        let matrix = Matrix::from_ron_str(MATRIX_RON)?;
        let mut battle = matrix.battle("33_24_marines_vs_12_zealots")?.clone();
        battle.blue = row((10.0, 10.0), 2);
        let mut tanks = battle.blue.squads[0].clone();
        tanks.unit = "railgun_crawler".to_owned();
        tanks.origin = (10.0, 20.0);
        battle.blue.squads.push(tanks);
        battle.blue.mode = Some("siege_mode".to_owned());
        battle.red = row((40.0, 40.0), 1);
        let run = BattleRun::new(&battle, crate::shipped_catalogs(), 1, 0.0)?;
        let casts = run
            .commands
            .iter()
            .filter(|command| matches!(command.order, UnitOrder::SwitchMode { .. }))
            .count();
        assert_eq!(casts, 2, "the two tanks, not the two workers");
        Ok(())
    }

    #[test]
    fn a_mode_a_unit_cannot_enter_is_an_error() {
        assert!(matches!(
            mode_run("pulse_bot", "siege_mode"),
            Err(MatchupError::NoModeAbility { .. })
        ));
    }
}
