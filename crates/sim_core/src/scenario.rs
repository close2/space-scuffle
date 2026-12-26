//! # Scenario Builder & Deterministic World Initialization
//!
//! Owns scenario construction, starting loadouts catalog parsing, and deterministic placement
//! of starting town halls and mobile unit formations onto a validated [`MapDocument`].
//!
//! ## System Role
//! Bridges declarative map documents ([`MapDocument`]) and start loadout definitions
//! ([`StartLoadoutCatalog`]) into an active lockstep simulation state ([`SimWorld`]).
//!
//! ## Invariants Maintained
//! - **Validation First:** Validates the map against all geometric and balance rules before
//!   instantiating the simulation world.
//! - **Exact Footprint Fit:** Validates that starting town halls fit strictly inside the reserved
//!   start location footprints without clipping or overflowing.
//! - **Deterministic Placement:** Mobile units are placed in deterministic concentric rings
//!   around the town hall, each ring counter-clockwise from the side its base's resources lie on
//!   ([`BaseSide::ring`]), in loadout order, so the two starts of a point-symmetric map are each
//!   other's image.
//!   Units that do not fit there continue on rings 4, 5, … inside the hall's ground region,
//!   outside other starts' inner zones and off resource and watchtower cells (`placement`); a
//!   loadout the region cannot hold is a typed error, never a truncated army.
//! - **State Consistency:** World checksum is deterministically recalculated after all structures
//!   and units are placed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sim_map::{
    validate_map, CellFlags, CliffLevel, MapDocument, MapEntityId, MapFile, MapFormatError,
    MapStartLocation, MapValidationError, TerrainKind,
};
use sim_types::{
    AbilityTargetKind, AttackCommand, ModeDirection, PlayerId, PlayerSlot, ShapeKind, SimScalar,
    SimVec2, UnitOrder, UnitTypeId,
};

use crate::base_side::BaseSide;
use crate::catalog::{RuntimeCatalogs, UnitCatalog};
use crate::error::SimCoreError;
use crate::upgrades::UpgradeCatalog;
use crate::world::SimWorld;

mod placement;

/// Rings around a town hall placed by the original three-ring rule, `d = 1..=INNER_RING_COUNT`.
///
/// Their rule asks less of a cell than the outer rings' does (`placement`). Outer
/// rings start at `INNER_RING_COUNT + 1`, and other starts' inner zones are their footprints
/// grown by this many cells.
const INNER_RING_COUNT: i32 = 3;

/// Starting unit and structure composition for a player faction or loadout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartLoadout {
    /// Unique identifier slug (e.g. "`standard_automaton`").
    pub slug: String,
    /// User-facing display name.
    pub display_name: String,
    /// Whether the map editor preselects this loadout for every player slot. Exactly one
    /// loadout in a catalog sets it ([`StartLoadoutCatalog::from_ron_str`] checks).
    #[serde(default)]
    pub editor_default: bool,
    /// Slug of the faction town hall structure to spawn at the start location.
    pub town_hall: String,
    /// Mobile unit types and counts to spawn around the town hall.
    pub units: Vec<LoadoutUnit>,
    /// Bank this loadout starts with. Omitted, the player keeps the world's default bank.
    #[serde(default)]
    pub starting_resources: Option<StartingResources>,
}

/// Resources a player starts a match with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartingResources {
    /// Mineral reserve.
    pub minerals: u32,
    /// Vespene gas reserve.
    pub gas: u32,
}

/// Mobile unit count entry within a start loadout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadoutUnit {
    /// Archetype slug of the unit.
    pub slug: String,
    /// Number of units of this archetype to spawn.
    pub count: u8,
}

/// Catalog containing all authorable starting loadouts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartLoadoutCatalog {
    /// List of available start loadouts.
    pub loadouts: Vec<StartLoadout>,
}

impl StartLoadoutCatalog {
    /// Deserializes a loadouts catalog from a RON string.
    ///
    /// # Errors
    /// Returns [`ScenarioError::Ron`] if the string violates RON syntax or schema, or
    /// [`ScenarioError::EditorDefaultLoadout`] unless exactly one loadout sets `editor_default`.
    pub fn from_ron_str(s: &str) -> Result<Self, ScenarioError> {
        let catalog: Self = ron::from_str(s)?;
        catalog.editor_default()?;
        Ok(catalog)
    }

    /// The loadout the map editor preselects for every player slot: the one that sets
    /// `editor_default`.
    ///
    /// # Errors
    /// Returns [`ScenarioError::EditorDefaultLoadout`] with the number of flagged loadouts unless
    /// that number is exactly one. A parsed catalog always has one; a catalog edited through its
    /// public field may not.
    pub fn editor_default(&self) -> Result<&StartLoadout, ScenarioError> {
        let mut flagged = self
            .loadouts
            .iter()
            .filter(|loadout| loadout.editor_default);
        match (flagged.next(), flagged.count()) {
            (Some(loadout), 0) => Ok(loadout),
            (first, rest) => Err(ScenarioError::EditorDefaultLoadout {
                count: usize::from(first.is_some()) + rest,
            }),
        }
    }

    /// Loads and deserializes a loadouts catalog from a filesystem path.
    ///
    /// # Errors
    /// Returns [`ScenarioError::Io`] if the file cannot be read, or [`ScenarioError::Ron`]
    /// if parsing fails.
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, ScenarioError> {
        let content = std::fs::read_to_string(path)?;
        Self::from_ron_str(&content)
    }

    /// Looks up a start loadout by its unique slug.
    #[must_use]
    pub fn get(&self, slug: &str) -> Option<&StartLoadout> {
        self.loadouts.iter().find(|l| l.slug == slug)
    }
}

/// Player configuration for scenario instantiation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSetup {
    /// Zero-based player slot index (0..7).
    pub player_slot: u8,
    /// Slug of the start loadout to assign to this player.
    pub loadout_slug: String,
}

/// Strongly-typed error variants encountered during scenario creation and world building.
#[derive(Debug, thiserror::Error)]
pub enum ScenarioError {
    /// File system or I/O error occurred during file access.
    #[error("I/O error reading scenario files: {0}")]
    Io(#[from] std::io::Error),

    /// RON deserialization failed.
    #[error("failed to deserialize scenario RON: {0}")]
    Ron(#[from] ron::error::SpannedError),

    /// Map document conversion to `GameMap` failed.
    #[error("failed to convert map document to game map: {0}")]
    MapConversion(#[from] MapFormatError),

    /// Map failed deterministic validation.
    #[error("map failed validation: {0:?}")]
    InvalidMap(Vec<MapValidationError>),

    /// Player specified a slot with no matching start location on the map.
    #[error("missing start location for player slot {slot}")]
    MissingStartLocation {
        /// Player slot index.
        slot: u8,
    },

    /// Start loadout slug was not found in the catalog.
    #[error("unknown loadout slug: {0}")]
    UnknownLoadout(String),

    /// A start loadout catalog does not mark exactly one loadout `editor_default`.
    #[error("start loadouts must mark exactly one loadout editor_default, found {count}")]
    EditorDefaultLoadout {
        /// Number of loadouts that set `editor_default`.
        count: usize,
    },

    /// Unit or structure slug was not found in the unit catalog.
    #[error("unknown unit or structure slug: {0}")]
    UnknownSlug(String),

    /// Town hall archetype does not have a dome shape.
    #[error("town hall archetype {0} is not a dome structure")]
    TownHallNotADome(String),

    /// Town hall footprint is larger than the start location footprint.
    #[error("town hall footprint does not fit in start location footprint for slot {slot}")]
    TownHallDoesNotFit {
        /// Player slot index.
        slot: u8,
    },

    /// The town hall's rings 1 to 3 and its ground region beyond them hold fewer free spawn cells
    /// than the loadout has units. No world is built, so no army is silently truncated.
    #[error(
        "not enough spawn cells around the town hall of slot {slot}: {placed} of {requested} units placed"
    )]
    NotEnoughSpawnCells {
        /// Player slot index.
        slot: u8,
        /// Units in the player's loadout.
        requested: usize,
        /// Units placed before the region was exhausted.
        placed: usize,
    },

    /// Simulation engine failed to spawn an entity.
    #[error("failed to spawn entity: {0}")]
    Spawn(#[from] SimCoreError),

    /// Scenario file declares a schema version this build does not read.
    #[error("unsupported scenario format version {0}")]
    UnsupportedVersion(u32),

    /// Rule catalogs in the assets directory could not be loaded.
    #[error(transparent)]
    Catalogs(#[from] crate::catalog::CatalogLoadError),

    /// A player named by an initial order has no start location or no free cell around it.
    #[error("battle start has no legal approach for player slot {slot}")]
    NoStartApproach {
        /// Player slot index.
        slot: u8,
    },

    /// An initial order names a cell outside the map, or one where no ground unit can stand.
    #[error(
        "initial order of player slot {slot} targets cell {cell:?}, where no ground unit can stand"
    )]
    OrderCellNotStandable {
        /// Player slot index of the order.
        slot: u8,
        /// The order's cell `(x, y)` in grid cells.
        cell: (u32, u32),
    },

    /// An initial order reaches no mobile armed unit of its player.
    #[error("player slot {slot} has no mobile combatants for its initial order")]
    NoCombatants {
        /// Player slot index.
        slot: u8,
    },

    /// An [`InitialOrder::EnterModes`] reaches no unit of its player with a mode switch.
    #[error("player slot {slot} has no unit with a mode switch for its initial order")]
    NoModeSwitches {
        /// Player slot index.
        slot: u8,
    },
}

/// The scenario file schema version this build reads.
pub const SCENARIO_FORMAT_VERSION: u32 = 1;

/// The parts of a scenario file the simulation needs: map, seed, players and initial orders.
///
/// Scenario files are shared with the client. A file without `initial_orders` starts with none,
/// so a start that needs no orders carries everything in its loadouts.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ScenarioManifest {
    /// Scenario schema version.
    pub format_version: u32,
    /// Map path relative to the assets directory.
    pub map: PathBuf,
    /// Deterministic seed of the match.
    pub seed: u64,
    /// Player slots and their loadouts.
    pub players: Vec<PlayerSetup>,
    /// Orders given once every authored entity is placed ([`apply_initial_orders`]).
    #[serde(default)]
    pub initial_orders: Vec<InitialOrder>,
}

/// A starting order of a scenario, given by capability and a map-relative destination, never by
/// unit identity (charter §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum InitialOrder {
    /// Every mobile unit of `player_slot` with an A command that is not a harvester attack-moves
    /// to the approach of `target_player_slot`'s base ([`start_approaches`]).
    AttackMoveToStart {
        /// Owner whose mobile units with an A command receive the order.
        player_slot: u8,
        /// Owner of the destination start location.
        target_player_slot: u8,
    },
    /// Every mobile unit of `player_slot` with an A command that is not a harvester attack-moves
    /// to the centre of `cell`. A scenario names its targets this way when the first-free-cell rule of
    /// [`start_approaches`] would not give the players mirror-image destinations.
    AttackMoveToCell {
        /// Owner whose mobile units with an A command receive the order.
        player_slot: u8,
        /// Destination cell `(x, y)` in grid cells; the order aims at its centre, in world units.
        cell: (u32, u32),
    },
    /// Every unit of `player_slot` with a mode-switch ability (`AbilityTargetKind::ToggleMode`)
    /// switches into the mode of its first such ability once the orders it already has are done
    /// (a cast queued behind them, or given at once to a unit without orders), as a player's
    /// queued cast would. A scenario lists it after the orders it should follow, so a siege line
    /// can walk to its post and then anchor or burrow there.
    EnterModes {
        /// Owner whose mode-switching units receive the order.
        player_slot: u8,
    },
}

impl ScenarioManifest {
    /// Parses a scenario from RON text.
    ///
    /// # Errors
    /// Returns [`ScenarioError::Ron`] on bad syntax and [`ScenarioError::UnsupportedVersion`]
    /// on a schema this build does not read.
    pub fn from_ron_str(text: &str) -> Result<Self, ScenarioError> {
        let manifest: Self = ron::from_str(text)?;
        if manifest.format_version != SCENARIO_FORMAT_VERSION {
            return Err(ScenarioError::UnsupportedVersion(manifest.format_version));
        }
        Ok(manifest)
    }
}

/// The legal approach to each player's base: the first free low-ground cell centre on the ring
/// just outside the player's start footprint, in [`ring_perimeter`] order, in world units.
///
/// Reads `world.map` after placement, so a cell a structure now covers is not an approach.
///
/// # Errors
/// [`ScenarioError::NoStartApproach`] when a player has no start location in `document` or no
/// free cell on its ring.
pub fn start_approaches(
    document: &MapDocument,
    players: &[PlayerSetup],
    world: &SimWorld,
) -> Result<BTreeMap<PlayerId, SimVec2>, ScenarioError> {
    let mut positions = BTreeMap::new();
    for player in players {
        let slot = player.player_slot;
        let missing = ScenarioError::NoStartApproach { slot };
        let start = document
            .start_locations
            .iter()
            .find(|start| start.player_slot == slot)
            .ok_or(ScenarioError::NoStartApproach { slot })?;
        let (Ok(x), Ok(y)) = (i32::try_from(start.cell.0), i32::try_from(start.cell.1)) else {
            return Err(missing);
        };
        let position = ring_perimeter(
            x - 1,
            x + i32::from(start.footprint.0),
            y - 1,
            y + i32::from(start.footprint.1),
        )
        .find_map(|(cx, cy)| {
            let (Ok(cx), Ok(cy)) = (u32::try_from(cx), u32::try_from(cy)) else {
                return None;
            };
            let cell = world.map.cell(cx, cy).ok()?;
            // An open footprint is standable (plan `2026-12-15-swarm-playable` D-8).
            (cell.flags.contains(CellFlags::GROUND_PATHABLE)
                && !cell.flags.contains(CellFlags::UNPASSABLE_CLIFF)
                && !world.map.structure_blocks_cell(cell)
                && cell.ramp.is_none())
            .then(|| {
                SimVec2::new(
                    SimScalar::from_num(cx) + SimScalar::HALF,
                    SimScalar::from_num(cy) + SimScalar::HALF,
                )
            })
        })
        .ok_or(missing)?;
        positions.insert(PlayerId(slot), position);
    }
    Ok(positions)
}

/// Gives a freshly built world its scenario's `orders`, then recomputes its checksum.
///
/// The client's battle start and the route trace tool both call this, so a traced battle starts
/// exactly as the game does. A unit receives an [`InitialOrder::AttackMoveToStart`] or
/// [`InitialOrder::AttackMoveToCell`] when its owner matches, it is mobile, it is not a harvester
/// and it has an A command (plan `2026-11-24-attack-orders` D-6). A unit receives an [`InitialOrder::EnterModes`] when its owner matches and
/// its archetype has a mode-switch ability: a cast of the first one, queued behind the orders the
/// list gave it before (so a scenario lists that order after the moves it should follow).
///
/// # Errors
/// [`ScenarioError::NoStartApproach`] when either player of a start order has no approach,
/// [`ScenarioError::OrderCellNotStandable`] when a cell order's cell is off the map or not free
/// ground, [`ScenarioError::NoCombatants`] when an attack-move order reaches no unit,
/// [`ScenarioError::NoModeSwitches`] when an [`InitialOrder::EnterModes`] reaches no unit with a
/// mode switch, and [`ScenarioError::Spawn`] when the catalog lacks a unit's archetype or a unit
/// refuses its order.
pub fn apply_initial_orders(
    world: &mut SimWorld,
    document: &MapDocument,
    players: &[PlayerSetup],
    orders: &[InitialOrder],
) -> Result<(), ScenarioError> {
    let approaches = start_approaches(document, players, world)?;
    for order in orders {
        let (player_slot, target) = match *order {
            InitialOrder::EnterModes { player_slot } => {
                enter_modes(world, player_slot)?;
                continue;
            }
            InitialOrder::AttackMoveToStart {
                player_slot,
                target_player_slot,
            } => {
                if !approaches.contains_key(&PlayerId(player_slot)) {
                    return Err(ScenarioError::NoStartApproach { slot: player_slot });
                }
                let target = *approaches.get(&PlayerId(target_player_slot)).ok_or(
                    ScenarioError::NoStartApproach {
                        slot: target_player_slot,
                    },
                )?;
                (player_slot, target)
            }
            InitialOrder::AttackMoveToCell { player_slot, cell } => (
                player_slot,
                standable_cell_centre(world, player_slot, cell)?,
            ),
        };
        attack_move_combatants(world, player_slot, target)?;
    }
    world.last_checksum = world.compute_checksum();
    Ok(())
}

/// The centre of `cell` in world units, when a ground unit can stand there: on the map, ground
/// pathable, not a cliff, not under a structure, and not cut by a diagonal cliff, whose cell
/// centre lies on the cut's foot, where no body of any radius stands (plan
/// `2026-12-02-diagonal-cliff-walkability` D-6 item 4).
fn standable_cell_centre(
    world: &SimWorld,
    slot: u8,
    cell: (u32, u32),
) -> Result<SimVec2, ScenarioError> {
    let standable = world.map.cell(cell.0, cell.1).is_ok_and(|map_cell| {
        map_cell.flags.contains(CellFlags::GROUND_PATHABLE)
            && !map_cell.flags.contains(CellFlags::UNPASSABLE_CLIFF)
            && !world.map.structure_blocks_cell(map_cell)
    }) && world.map.diagonal_cut(cell.0, cell.1).is_none();
    if !standable {
        return Err(ScenarioError::OrderCellNotStandable { slot, cell });
    }
    Ok(SimVec2::new(
        SimScalar::from_num(cell.0) + SimScalar::HALF,
        SimScalar::from_num(cell.1) + SimScalar::HALF,
    ))
}

/// Queues, for every unit of `player_slot` whose archetype has a mode-switch ability, a switch
/// into the mode of its first such ability (`SwitchMode` with [`ModeDirection::Enter`], plan
/// `2026-12-08-liberator-defender-viking-landing` D-1) behind the orders it already has
/// ([`InitialOrder::EnterModes`]). A zoned mode, entered on a point, is skipped.
fn enter_modes(world: &mut SimWorld, player_slot: u8) -> Result<(), ScenarioError> {
    let mut ordered = 0_usize;
    for entity in world.entities.values_mut() {
        if entity.owner != PlayerId(player_slot) {
            continue;
        }
        let archetype = world.catalog.get(entity.unit_type_id)?;
        let Some(ability_index) = archetype
            .abilities
            .iter()
            .position(|ability| {
                // A zoned mode is entered on a point, which the scenario does not give (plan
                // `2026-12-08-liberator-defender-viking-landing` D-1).
                let zoned = match &ability.effect {
                    sim_types::AbilityEffectSpec::SwitchMode { mode_name } => archetype
                        .get_mode(mode_name)
                        .is_some_and(|mode| mode.zone.is_some()),
                    _ => false,
                };
                matches!(ability.target_kind, AbilityTargetKind::ToggleMode) && !zoned
            })
            .and_then(|index| u8::try_from(index).ok())
        else {
            continue;
        };
        let order = UnitOrder::SwitchMode {
            ability_index,
            direction: ModeDirection::Enter,
            target: None,
        };
        let queued = !entity.order_queue.is_empty();
        entity
            .issue_order(order, queued)
            .map_err(SimCoreError::from)?;
        ordered += 1;
    }
    if ordered == 0 {
        return Err(ScenarioError::NoModeSwitches { slot: player_slot });
    }
    Ok(())
}

/// Orders every unit of `player_slot` that is not anchored, not a harvester and has an A command
/// in its settled stance (Attack or Scan Move, plan `2026-11-24-attack-orders` D-6, B-186) to
/// attack-move to `target`. An unarmed one walks along and acquires nothing; harvesters are left
/// out as a scenario choice, so a scenario's workers keep mining.
fn attack_move_combatants(
    world: &mut SimWorld,
    player_slot: u8,
    target: SimVec2,
) -> Result<(), ScenarioError> {
    let mut combatants = Vec::new();
    let order = UnitOrder::AttackMove { target };
    for entity in world.entities.values_mut() {
        let archetype = world.catalog.get(entity.unit_type_id)?;
        if entity.owner == PlayerId(player_slot)
            && !entity.is_immobile
            && archetype.capabilities.harvester.is_none()
            && entity.settled_attack_command(archetype) != AttackCommand::None
        {
            entity
                .issue_order(order.clone(), false)
                .map_err(SimCoreError::from)?;
            combatants.push(entity.id);
        }
    }
    if combatants.is_empty() {
        return Err(ScenarioError::NoCombatants { slot: player_slot });
    }
    // The army attack-moves as one command: one route group (plan `2026-11-10-group-routing`,
    // D-1).
    world.form_route_group(PlayerId(player_slot), &combatants, &order);
    Ok(())
}

/// Builds the starting world of the scenario at `scenario_path` under `assets_root` and gives it
/// the scenario's initial orders: the battle exactly as the client starts it.
///
/// # Errors
/// Returns a typed I/O, parse, catalog, placement or order failure.
pub fn load_scenario_battle(
    assets_root: &Path,
    scenario_path: &Path,
) -> Result<SimWorld, ScenarioError> {
    let manifest =
        ScenarioManifest::from_ron_str(&std::fs::read_to_string(assets_root.join(scenario_path))?)?;
    let document = MapFile::load(&assets_root.join(&manifest.map))?.decode()?;
    let loadouts = StartLoadoutCatalog::load(assets_root.join("catalog/start_loadouts.ron"))?;
    let catalogs = RuntimeCatalogs::load_from_directory(assets_root.join("catalog"))?;
    let mut world = build_world_with_catalogs(
        &document,
        &loadouts,
        &manifest.players,
        manifest.seed,
        catalogs.units,
        catalogs.upgrades,
    )?;
    apply_initial_orders(
        &mut world,
        &document,
        &manifest.players,
        &manifest.initial_orders,
    )?;
    Ok(world)
}

/// Builds the starting world of the scenario at `scenario_path` under `assets_root`.
///
/// Reads the scenario, its map, the start loadouts and all rule catalogs from real files, with
/// no embedded substitute. `scenario_path` is relative to `assets_root`, for example
/// `scenarios/skirmish.ron`.
///
/// # Errors
/// Returns a typed I/O, parse, catalog or placement failure.
pub fn load_scenario_world(
    assets_root: &Path,
    scenario_path: &Path,
) -> Result<SimWorld, ScenarioError> {
    let manifest =
        ScenarioManifest::from_ron_str(&std::fs::read_to_string(assets_root.join(scenario_path))?)?;
    let document = MapFile::load(&assets_root.join(&manifest.map))?.decode()?;
    let loadouts = StartLoadoutCatalog::load(assets_root.join("catalog/start_loadouts.ron"))?;
    let catalogs = RuntimeCatalogs::load_from_directory(assets_root.join("catalog"))?;
    build_world_with_catalogs(
        &document,
        &loadouts,
        &manifest.players,
        manifest.seed,
        catalogs.units,
        catalogs.upgrades,
    )
}

/// Builds an authoritative simulation [`SimWorld`] from a map document, loadouts, and player setup.
///
/// ## Placement Algorithm
/// 1. Validates the map document with [`validate_map`]; rejects any errors.
/// 2. Converts the map document into a simulation [`GameMap`](sim_map::GameMap).
/// 3. Instantiates the initial [`SimWorld`].
/// 4. Ensures all specified players have a designated [`sim_map::MapStartLocation`].
/// 5. For each start location in ascending slot order with a matching [`PlayerSetup`]:
///    - Resolves the requested loadout and unit archetypes.
///    - Checks that the town hall archetype is a dome shape that fits within the start footprint.
///    - Centers the town hall inside the footprint `(top_left + (fp - hall) / 2)` and spawns it.
///    - Spawns mobile units in loadout order on concentric rings `d = 1, 2, 3`
///      (`INNER_RING_COUNT`) around the town hall footprint, on in-bounds, ground-pathable,
///      non-abyss, non-ramp cells of the hall's cliff level that hold no structure and no unit,
///      one unit per cell at its centre, skipping a cell where the unit's collision disc would
///      overlap an already placed unit's of the same movement layer (B-390).
///    - Units that remain continue on rings `d = 4, 5, …`, on cells that also lie in the hall's
///      4-connected ground region, outside every other start location's footprint grown by
///      three cells, and off resource and watchtower cells. The rings end where the region ends.
///    - Within each ring, cells are visited in perimeter order:
///      South edge (X ascending) -> East edge (Y ascending) -> North edge (X descending) -> West edge (Y descending).
///    - A loadout's `starting_resources` replace the player's default bank.
/// 6. Records the match's players and what each of them sees of creep and of others' structures
///    at tick 0 (presentation only), and recomputes the world checksum.
///
/// Resolves all loadout identities against `catalog`. No catalog files are read and no
/// embedded definitions are substituted; the catalogs are consumed by the world. Production
/// callers load them from disk ([`load_scenario_world`], `RuntimeCatalogs::load_from_directory`).
///
/// # Errors
/// Returns [`ScenarioError`] for invalid maps, absent loadout identities, invalid
/// footprints, missing player starts, or failed entity placement.
pub fn build_world_with_catalogs(
    doc: &MapDocument,
    loadouts: &StartLoadoutCatalog,
    players: &[PlayerSetup],
    seed: u64,
    catalog: UnitCatalog,
    upgrade_catalog: UpgradeCatalog,
) -> Result<SimWorld, ScenarioError> {
    // 1. Validate the map document.
    let report = validate_map(doc);
    if !report.errors.is_empty() {
        return Err(ScenarioError::InvalidMap(report.errors));
    }
    // Every node must fit its kind's footprint, and no start may lie in a node's ring (plan
    // `2026-11-20-resource-footprints` D-4).
    let rules = catalog.placement_rules();
    let footprint_errors =
        sim_map::validate_resource_footprints(doc, rules.resource_footprints(), |kind, dx, dy| {
            rules.reach(kind).is_some_and(|reach| reach.covers(dx, dy))
        });
    if !footprint_errors.is_empty() {
        return Err(ScenarioError::InvalidMap(footprint_errors));
    }

    // 2. Convert map document to GameMap.
    let game_map = doc.to_game_map()?;

    // 3. Create simulation world: its resource nodes are placed by their footprints.
    let mut world = SimWorld::with_catalogs(game_map, seed, catalog, upgrade_catalog)?;

    // 4. Verify all players have an assigned start location.
    for player in players {
        if !doc
            .start_locations
            .iter()
            .any(|loc| loc.player_slot == player.player_slot)
        {
            return Err(ScenarioError::MissingStartLocation {
                slot: player.player_slot,
            });
        }
    }

    // Sort start locations by slot order.
    let mut sorted_starts = doc.start_locations.clone();
    sorted_starts.sort_by_key(|loc| loc.player_slot);

    let mut claims = placement::SpawnClaims::new();
    let outer_rules = placement::OuterRingRules::from_document(doc);

    // 5. Spawn structures and units for each player in start location slot order.
    for start_loc in &sorted_starts {
        let Some(player) = players
            .iter()
            .find(|p| p.player_slot == start_loc.player_slot)
        else {
            // Start locations without an assigned player are left empty.
            continue;
        };
        let resolved = resolve_loadout(&world, loadouts, player, start_loc)?;
        apply_starting_bank(&mut world, start_loc, resolved.starting_resources)?;
        let hall = place_town_hall(&mut world, start_loc, &resolved)?;
        place_ring_units(
            &mut world,
            start_loc.player_slot,
            &hall,
            &resolved.units,
            &mut claims,
            &outer_rules,
        )?;
    }

    // 6. Record the match's players and what each knows at tick 0, then deterministically
    //    recompute the checksum.
    world.update_match_state();
    world.remember_opening();
    world.last_checksum = world.compute_checksum();
    Ok(world)
}

/// One player's loadout resolved against the unit catalog and checked against its start.
struct ResolvedLoadout {
    /// Archetype of the town hall to spawn.
    town_hall: UnitTypeId,
    /// Town hall footprint `(width, height)` in cells.
    hall_size: (u32, u32),
    /// Bank replacing the player's default, if the loadout names one.
    starting_resources: Option<StartingResources>,
    /// Archetype of every mobile unit to spawn, in loadout order.
    units: Vec<UnitTypeId>,
}

/// The cells a placed town hall covers, inclusive, the plateau its units must share, and the
/// start location it stands on.
struct PlacedHall {
    x_min: i32,
    x_max: i32,
    y_min: i32,
    y_max: i32,
    /// Cliff level of the hall's anchor cell.
    cliff_level: CliffLevel,
    /// The side its base's resources lie on, where every ring of units starts.
    side: BaseSide,
    /// Id of the start location the hall stands on; its own inner zone is not reserved
    /// against its units.
    start: MapEntityId,
}

/// Step 5, first part: resolves `player`'s loadout and checks that its town hall is a dome
/// that fits the start footprint and that every unit slug names an archetype.
///
/// # Errors
/// [`ScenarioError::UnknownLoadout`], [`ScenarioError::UnknownSlug`],
/// [`ScenarioError::TownHallNotADome`] or [`ScenarioError::TownHallDoesNotFit`], checked in
/// that order: loadout, town hall slug, shape, fit, then each unit slug.
fn resolve_loadout(
    world: &SimWorld,
    loadouts: &StartLoadoutCatalog,
    player: &PlayerSetup,
    start_loc: &MapStartLocation,
) -> Result<ResolvedLoadout, ScenarioError> {
    let loadout = loadouts
        .get(&player.loadout_slug)
        .ok_or_else(|| ScenarioError::UnknownLoadout(player.loadout_slug.clone()))?;

    let th_arch = world
        .catalog
        .get_by_slug(&loadout.town_hall)
        .ok_or_else(|| ScenarioError::UnknownSlug(loadout.town_hall.clone()))?;

    let (hall_w, hall_h) = match th_arch.shape {
        ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } => (u32::from(footprint_w), u32::from(footprint_h)),
        ShapeKind::UnitSphere => {
            return Err(ScenarioError::TownHallNotADome(loadout.town_hall.clone()));
        }
    };

    let fp_w = u32::from(start_loc.footprint.0);
    let fp_h = u32::from(start_loc.footprint.1);
    if hall_w > fp_w || hall_h > fp_h {
        return Err(ScenarioError::TownHallDoesNotFit {
            slot: start_loc.player_slot,
        });
    }

    // Verify all unit slugs exist in the catalog.
    let mut units_to_spawn = Vec::new();
    for unit_entry in &loadout.units {
        let unit_arch = world
            .catalog
            .get_by_slug(&unit_entry.slug)
            .ok_or_else(|| ScenarioError::UnknownSlug(unit_entry.slug.clone()))?;
        for _ in 0..unit_entry.count {
            units_to_spawn.push(unit_arch.unit_type_id);
        }
    }

    Ok(ResolvedLoadout {
        town_hall: th_arch.unit_type_id,
        hall_size: (hall_w, hall_h),
        starting_resources: loadout.starting_resources,
        units: units_to_spawn,
    })
}

/// Step 5, a loadout's `starting_resources` replace the start location's player's default bank.
///
/// # Errors
/// [`ScenarioError::InvalidMap`] with [`MapValidationError::PlayerSlotOutOfRange`] if the start
/// location's slot has no player storage. Step 1's `validate_map` already rejects such a map,
/// so this only restates that check where the slot is used.
fn apply_starting_bank(
    world: &mut SimWorld,
    start_loc: &MapStartLocation,
    starting: Option<StartingResources>,
) -> Result<(), ScenarioError> {
    let Some(slot) = PlayerSlot::new(start_loc.player_slot) else {
        return Err(ScenarioError::InvalidMap(vec![
            MapValidationError::PlayerSlotOutOfRange {
                id: start_loc.id,
                slot: start_loc.player_slot,
            },
        ]));
    };
    if let Some(start) = starting {
        let resources = &mut world.player_resources[slot];
        resources.minerals = start.minerals;
        resources.gas = start.gas;
    }
    Ok(())
}

/// Step 5, the town hall: centres it in the start footprint, `top_left + (fp - hall) / 2`,
/// and spawns it for the start's player.
///
/// # Errors
/// [`ScenarioError::Spawn`] when the structure cannot be placed or its anchor cell read.
fn place_town_hall(
    world: &mut SimWorld,
    start_loc: &MapStartLocation,
    resolved: &ResolvedLoadout,
) -> Result<PlacedHall, ScenarioError> {
    let (hall_w, hall_h) = resolved.hall_size;
    let fp_w = u32::from(start_loc.footprint.0);
    let fp_h = u32::from(start_loc.footprint.1);

    // Center the town hall in the start footprint.
    let (tl_x, tl_y) = start_loc.cell;
    let hall_cell_x = tl_x + (fp_w - hall_w) / 2;
    let hall_cell_y = tl_y + (fp_h - hall_h) / 2;

    world.spawn_structure(
        resolved.town_hall,
        PlayerId(start_loc.player_slot),
        hall_cell_x,
        hall_cell_y,
    )?;
    let middle = |cell: u32, size: u32| SimScalar::from_num(2 * cell + size) / 2;
    let centre = SimVec2::new(middle(hall_cell_x, hall_w), middle(hall_cell_y, hall_h));

    let anchor_cliff_level = world
        .map
        .cell(hall_cell_x, hall_cell_y)
        .map_err(|e| ScenarioError::Spawn(SimCoreError::MapError(e.to_string())))?
        .cliff_level;

    let cell_coordinate = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
    Ok(PlacedHall {
        x_min: cell_coordinate(hall_cell_x),
        x_max: cell_coordinate(hall_cell_x + hall_w - 1),
        y_min: cell_coordinate(hall_cell_y),
        y_max: cell_coordinate(hall_cell_y + hall_h - 1),
        cliff_level: anchor_cliff_level,
        side: BaseSide::of_resources(&world.map, centre),
        start: start_loc.id,
    })
}

/// Step 5, the units: spawns `units` for player `slot` on rings `d = 1..=INNER_RING_COUNT`
/// around `hall`, each ring from the side of the base's resources ([`BaseSide::ring`]), skipping cells that are off the map, on
/// another plateau, not ground-pathable, abyss, ramp, or occupied by a structure, and on which
/// `claims` refuses the unit (`placement::SpawnClaims::try_spawn`: the cell holds a unit, or the
/// unit's disc would overlap a placed one; B-390). Units that remain go to the outer rings under
/// `outer_rules` (`placement::place_outer_rings`).
///
/// # Errors
/// [`ScenarioError::NotEnoughSpawnCells`] when the hall's region holds too few cells, and
/// [`ScenarioError::Spawn`] when a unit cannot be spawned.
fn place_ring_units(
    world: &mut SimWorld,
    slot: u8,
    hall: &PlacedHall,
    units: &[UnitTypeId],
    claims: &mut placement::SpawnClaims,
    outer_rules: &placement::OuterRingRules,
) -> Result<(), ScenarioError> {
    let map_w = i32::try_from(world.map.width()).unwrap_or(i32::MAX);
    let map_h = i32::try_from(world.map.height()).unwrap_or(i32::MAX);
    let mut spawned_count = 0;
    let total_needed = units.len();

    for d in 1..=INNER_RING_COUNT {
        if spawned_count >= total_needed {
            break;
        }

        let x0 = hall.x_min - d;
        let x1 = hall.x_max + d;
        let y0 = hall.y_min - d;
        let y1 = hall.y_max + d;

        for (cx, cy) in hall.side.ring(x0, x1, y0, y1) {
            if spawned_count >= total_needed {
                break;
            }
            if cx < 0 || cy < 0 || cx >= map_w || cy >= map_h {
                continue;
            }
            let (Ok(ux), Ok(uy)) = (u32::try_from(cx), u32::try_from(cy)) else {
                continue;
            };

            let Ok(cell) = world.map.cell(ux, uy) else {
                continue;
            };

            // Units must spawn on the same cliff plateau as the town hall anchor cell.
            if cell.cliff_level != hall.cliff_level {
                continue;
            }
            if !cell.flags.contains(CellFlags::GROUND_PATHABLE) {
                continue;
            }
            if cell.terrain_kind == TerrainKind::Abyss {
                continue;
            }
            if cell.ramp.is_some() || cell.flags.contains(CellFlags::RAMP) {
                continue;
            }
            if cell.occupying_structure.is_some() {
                continue;
            }
            if claims.try_spawn(world, slot, units[spawned_count], (ux, uy))? {
                spawned_count += 1;
            }
        }
    }

    if spawned_count < total_needed {
        return placement::place_outer_rings(
            world,
            slot,
            hall,
            units,
            spawned_count,
            claims,
            outer_rules,
        );
    }
    Ok(())
}

/// Returns an iterator yielding discrete integer coordinates along the perimeter of the rectangle
/// `[x0, x1] × [y0, y1]` in canonical counter-clockwise cardinal order without heap allocation.
///
/// ## Perimeter Traversal Order
/// 1. **South Edge:** `y = y0`, `x` ascending from `x0` to `x1`.
/// 2. **East Edge:** `x = x1`, `y` ascending from `y0 + 1` to `y1`.
/// 3. **North Edge:** `y = y1`, `x` descending from `x1 - 1` down to `x0`.
/// 4. **West Edge:** `x = x0`, `y` descending from `y1 - 1` down to `y0 + 1`.
pub fn ring_perimeter(
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
) -> impl Iterator<Item = (i32, i32)> + Clone {
    let south = (x0..=x1).map(move |x| (x, y0));
    let east = ((y0 + 1)..=y1).map(move |y| (x1, y));
    let north = (x0..x1).rev().map(move |x| (x, y1));
    let west = ((y0 + 1)..y1).rev().map(move |y| (x0, y));

    south.chain(east).chain(north).chain(west)
}

#[cfg(test)]
mod tests {
    use super::{
        build_world_with_catalogs, ring_perimeter, LoadoutUnit, PlayerSetup, StartLoadout,
    };
    use super::{ScenarioError, StartLoadoutCatalog};
    use sim_map::{CellFlags, CliffLevel, MapCellSpec, MapDocument, MapMetadata, MapStartLocation};
    use sim_map::{MapEntityId, TerrainKind};
    use sim_types::{ShapeKind, SimScalar, SimVec2, UnitTypeId};

    /// A 32x32 open grass map with a 5x5 start at `(6, 6)` for slot 0 and an unused one.
    fn open_document() -> MapDocument {
        let cell = MapCellSpec {
            level: CliffLevel(0),
            ramp: None,
            terrain: TerrainKind::Grass,
            flags: CellFlags::BUILDABLE | CellFlags::GROUND_PATHABLE,
        };
        let start = |id: u32, player_slot: u8, at: u32| MapStartLocation {
            id: MapEntityId(id),
            player_slot,
            cell: (at, at),
            footprint: (5, 5),
        };
        MapDocument {
            metadata: MapMetadata {
                title: "Placement".to_string(),
                author: "scenario tests".to_string(),
                description: "Open ground with one used start".to_string(),
                theme: "orbital_foundry".to_string(),
            },
            width: 32,
            height: 32,
            cells: vec![cell; 32 * 32],
            resources: Vec::new(),
            watchtowers: Vec::new(),
            start_locations: vec![start(1, 0, 6), start(2, 1, 24)],
        }
    }

    /// Pins where units land: the hall's rings nearest first, each in perimeter order from the
    /// south, which this base without resources has behind it, every
    /// unit in loadout order, at the centre of its cell. Every name comes from the catalog.
    #[test]
    fn units_fill_the_nearest_ring_first_in_perimeter_and_loadout_order(
    ) -> Result<(), ScenarioError> {
        let missing = |what: &str| ScenarioError::UnknownSlug(what.to_string());
        let catalog = crate::test_support::shipped_catalogs().units;
        let hall = catalog
            .archetypes()
            .find(|a| {
                matches!(a.shape, ShapeKind::BuildingDome { footprint_w, footprint_h, .. }
                    if footprint_w <= 5 && footprint_h <= 5)
            })
            .ok_or_else(|| missing("a dome of at most 5x5 cells"))?;
        let mut mobile = catalog
            .archetypes()
            .filter(|a| matches!(a.shape, ShapeKind::UnitSphere));
        let (first, second) = mobile
            .next()
            .zip(mobile.next())
            .ok_or_else(|| missing("two mobile units"))?;
        let loadouts = StartLoadoutCatalog {
            loadouts: vec![StartLoadout {
                slug: "placement".to_string(),
                display_name: "Placement".to_string(),
                editor_default: true,
                town_hall: hall.slug.clone(),
                units: vec![
                    LoadoutUnit {
                        slug: first.slug.clone(),
                        count: 1,
                    },
                    LoadoutUnit {
                        slug: second.slug.clone(),
                        count: 24,
                    },
                ],
                starting_resources: None,
            }],
        };
        let players = [PlayerSetup {
            player_slot: 0,
            loadout_slug: "placement".to_string(),
        }];
        let catalogs = crate::test_support::shipped_catalogs();
        let world = build_world_with_catalogs(
            &open_document(),
            &loadouts,
            &players,
            7,
            catalogs.units,
            catalogs.upgrades,
        )?;

        let placed = world
            .map
            .structures()
            .values()
            .next()
            .ok_or_else(|| missing("the placed town hall"))?;
        let left = i32::try_from(placed.top_left.0).unwrap_or(i32::MAX);
        let bottom = i32::try_from(placed.top_left.1).unwrap_or(i32::MAX);
        let right = left + i32::from(placed.width) - 1;
        let top = bottom + i32::from(placed.height) - 1;
        let centre = |c: i32| SimScalar::from_i32(c) + SimScalar::HALF;
        let expected: Vec<(UnitTypeId, SimVec2)> = (1..=3)
            .flat_map(|d| ring_perimeter(left - d, right + d, bottom - d, top + d))
            .take(25)
            .enumerate()
            .map(|(index, (x, y))| {
                let unit = if index == 0 { first } else { second };
                (unit.unit_type_id, SimVec2::new(centre(x), centre(y)))
            })
            .collect();
        let spawned: Vec<(UnitTypeId, SimVec2)> = world
            .entities
            .values()
            .filter(|e| !world.map.structures().contains_key(&e.id))
            .map(|e| (e.unit_type_id, e.position))
            .collect();
        assert_eq!(spawned, expected);
        // The first ring holds fewer than 25 cells, so the order of rings decides the result.
        let first_ring = 2 * (right - left + 3) + 2 * (top - bottom + 1);
        assert!(first_ring < 25, "first ring of {first_ring} cells");
        Ok(())
    }

    /// Plan `2026-11-24-attack-orders` P-10 (D-6, B-186): a scenario's attack-move reaches every
    /// mobile unit of the slot whose settled stance has an A command, unarmed scan-movers
    /// included, and still leaves out harvesters, anchored units, units with no A command and
    /// the other slot's units.
    #[test]
    fn an_attack_move_reaches_every_mobile_unit_with_an_a_command(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{AttackCommand, EntityId, PlayerId, StanceOrders, UnitOrder};
        let map = sim_map::GameMap::new(48, 48, sim_map::MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::test_support::world(map, 9);
        let find = |pick: &dyn Fn(&crate::UnitArchetype) -> bool| {
            world
                .catalog
                .archetypes()
                .find(|arch| pick(arch))
                .map(|arch| arch.unit_type_id)
                .ok_or("a shipped archetype with the property")
        };
        let mobile = |arch: &crate::UnitArchetype| !arch.is_immobile_by_default();
        let armed = find(&|arch| {
            mobile(arch) && arch.stance_armed(None) && arch.capabilities.harvester.is_none()
        })?;
        let scan_mover = find(&|arch| {
            mobile(arch) && arch.stance_orders(None).attack == AttackCommand::ScanMove
        })?;
        let harvester = find(&|arch| mobile(arch) && arch.capabilities.harvester.is_some())?;
        let structure = find(&|arch| {
            matches!(arch.shape, ShapeKind::BuildingDome { .. }) && arch.stance_armed(None)
        })?;
        // A walker whose default stance is authored without an A command, as P-8's run-time edit
        // makes one.
        let silent = find(&|arch| {
            mobile(arch)
                && arch.stance_armed(None)
                && arch.capabilities.harvester.is_none()
                && arch.unit_type_id != armed
        })?;
        world.catalog.get_mut(silent)?.default_stance_orders = Some(StanceOrders {
            attack: AttackCommand::None,
            ..StanceOrders::ALL
        });
        let at = |x: i32| SimVec2::from_i32(x, 10);
        let mut spawn = |kind, owner: u8, x| world.spawn_unit(kind, PlayerId(owner), at(x));
        let ordered = [spawn(armed, 0, 4)?, spawn(scan_mover, 0, 8)?];
        let left_out = [
            spawn(harvester, 0, 12)?,
            spawn(silent, 0, 16)?,
            spawn(armed, 1, 20)?,
        ];
        let anchored = world.spawn_structure(structure, PlayerId(0), 30, 30)?;
        let target = SimVec2::from_i32(40, 40);
        super::attack_move_combatants(&mut world, 0, target)?;
        let order = UnitOrder::AttackMove { target };
        let fronts = |ids: &[EntityId]| -> Vec<Option<UnitOrder>> {
            ids.iter()
                .map(|id| world.entities[id].order_queue.front().cloned())
                .collect()
        };
        assert_eq!(fronts(&ordered), vec![Some(order.clone()); 2]);
        assert!(fronts(&left_out)
            .iter()
            .all(|front| front.as_ref() != Some(&order)));
        assert_ne!(fronts(&[anchored])[0].as_ref(), Some(&order));
        Ok(())
    }
}
