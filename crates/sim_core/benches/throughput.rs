//! Release-mode throughput benchmark for the authoritative simulation tick.
//!
//! # Responsibility
//! Measures how many complete `SimWorld::step` calls per second the real tick pipeline
//! sustains for the scenarios in `throughput_scenarios.ron`, and prints one Markdown
//! table row per scenario so results can be pasted into plans and compared over time.
//!
//! # How it fits
//! Charter §3.1 requires every scenario to run at least in real time, and `DESIGN.md` §5
//! publishes the measured figures. This target is the measurement. It deliberately drives the
//! public API only: real catalog, real map, real `PlayerCommand`s, with no phase skipped. CI's
//! `throughput` job runs it with `--floor 25` and appends the table to the job summary.
//!
//! # Invariants
//! - Without `--floor`, wall-clock time is reported and never asserted. With
//!   `--floor <ticks per second>`, the binary prints the whole table first and then exits
//!   non-zero naming every scenario whose median is below the floor. The floor CI uses is the
//!   simulation's own tick rate (`sim_types::TICKS_PER_SECOND`): below it a match cannot run in
//!   real time, which no host speed excuses, and it leaves a wide margin for slow runners.
//! - The binary also fails if a scenario cannot be constructed or an argument is not understood.
//! - The reported figure is the median of the configured repeats, which is less
//!   sensitive to other work on the host than the mean.
//! - The unit identity is read from the data file; no archetype is named in Rust. A spell
//!   scenario names its casters and abilities in the data file too, and the measured ticks
//!   include its casts, issued as `PlayerCommand`s (plan `2026-11-10-spellcaster-mechanics`
//!   WP6).
//! - The rule catalogs are loaded from disk at run time, as the game loads them: from
//!   `$SPACE_SCUFFLE_ASSETS/catalog` when that is set, else from the repository's `assets/catalog`.
//!
//! - `--search-shadow <visit cap>` runs every row under the shadow search (plan
//!   `2026-12-17-b154-visit-cap-cost` §3.5, adopted by Q0244 (c)): each TA* pass also runs TA*
//!   with that visit cap and throws its result away, so the battle is production's. The binary
//!   prints the shadow's tally per row. Its cost is read with `perf stat -e instructions:u`
//!   against the arm whose cap is production's own (`NAV_TA_STAR_TRIANGLE_VISITS`), which runs
//!   production's search twice: the difference per measured tick is the candidate's search
//!   alone. `--scenario <label>` runs one row only, and `--ticks <n>` and `--repeats <n>`
//!   override the table's measured ticks and repeats, so two runs at different `--ticks`
//!   separate the measured ticks from building and warming the world.
//!
//! - `--pipeline <name>` (`Horizon`, `Cleanroom`, …) runs every row under that local movement
//!   pipeline instead of the shipped one, for the clean-room cost bar (plan
//!   `2026-12-20-cleanroom-movement` §10, Q0261: instructions against `Horizon`'s per row); a
//!   row may also name its own pipeline (the table's clean-room choke row). A choke row
//!   (`choke_gap`) walks every unit of one player through a gap in a wall across the map's
//!   middle (CR-§8's densest scene); a battle choke row (`battle_choke_gap`) puts the 400-unit
//!   battle's two armies on either side of such a wall instead.
//!
//! Run with `cargo bench -p sim_core --bench throughput [-- --floor <ticks per second>]`.

use serde::Deserialize;
use sim_core::catalog::{ContactRules, MovementPipeline, RuntimeCatalogs};
use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, MapFile, SearchShadow, ShadowReport};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};
use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;

/// Scenario table embedded at compile time so the benchmark has no runtime path.
const SCENARIO_TABLE: &str = include_str!("throughput_scenarios.ron");

/// Units per formation row when placing an army in its starting corner.
const FORMATION_COLUMNS: u32 = 20;

/// Distance in cells from a map edge to the first unit of an army.
const FORMATION_MARGIN: u32 = 5;

/// Distance in cells from a map edge to the attack-move destination.
const ORDER_MARGIN: u32 = 8;

/// Complete benchmark configuration decoded from `throughput_scenarios.ron`.
#[derive(Debug, Deserialize)]
struct BenchmarkConfig {
    /// Catalog slug of the unit spawned for both armies.
    unit_slug: String,
    /// World RNG seed.
    seed: u64,
    /// Simulation ticks measured per repeat.
    ticks: u32,
    /// Independent repeats per scenario; the median is reported.
    repeats: usize,
    /// Map and army sizes to measure, in table order.
    scenarios: Vec<Scenario>,
    /// The shadow search every world runs under (`--search-shadow`), not read from the table.
    #[serde(skip)]
    search_shadow: Option<SearchShadow>,
    /// The measured tick at which a structure is placed in the first army's path, and
    /// [`SPIKE_LIFETIME_TICKS`] later destroyed (`--structure-spike <tick>`, plan
    /// `2026-12-20-cleanroom-movement` Amendment 24, WP-C8a: A14-7's belief-change spike); not
    /// read from the table.
    #[serde(skip)]
    structure_spike: Option<u32>,
}

/// One repeat's result: ticks per second, the row's load means if it counts one, and the
/// shadow search's tally if one was set.
type Sample = (f64, Option<SpellLoadMeans>, Option<ShadowReport>);

/// One row of the throughput table.
#[derive(Debug, Clone, Deserialize)]
struct Scenario {
    /// Side length of the flat square map in cells; ignored when `map_file` is set.
    map_cells: u32,
    /// Total units across both players.
    units: u32,
    /// A shipped map under `assets/maps/` to fight on instead of a flat square: each army
    /// starts packed around its start location and attack-moves to the other's (sc2
    /// pathfinding WP8, the terrain scenario).
    #[serde(default)]
    map_file: Option<String>,
    /// Spellcasters added to the first army on a flat map, each load casting on its own
    /// cadence at the second army (plan `2026-11-10-spellcaster-mechanics` WP6).
    #[serde(default)]
    spells: Vec<SpellLoad>,
    /// Ticks stepped, casts included, before the measured ticks, so a spell load (or a hangar
    /// load) is in its steady state when the clock starts.
    #[serde(default)]
    warm_ticks: u32,
    /// Hangar units added to the first army on a flat map, attack-moving with it (plan
    /// `2026-11-28-carrier-interceptors` §5): the first archetype of the catalog, by id, whose
    /// capabilities carry a hangar, found by property. Their owner can pay for every member
    /// build, so the magazines refill as members die and the measured ticks include launches,
    /// members fighting, docking and rebuilding.
    #[serde(default)]
    hangar_units: u32,
    /// Spawning units added to the first army on a flat map, attack-moving with it (plan
    /// `2026-11-28-broodlings` §5, the `brood` row): the first archetype of the catalog, by id,
    /// with a strike magazine and a weapon whose missile creates units, found by property. The
    /// measured ticks include their magazines, the created units' spawns, fights, clocks and
    /// expiries.
    #[serde(default)]
    spawner_units: u32,
    /// Structures of the second player standing in the first army's path on a flat map (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` §5, the `razed` row): the archetype of the
    /// catalog with the largest death spawn whose units have a timed life, found by property
    /// (the lowest id among equals). The first army kills them on its way, so the measured ticks
    /// include the deaths' pending spawns, the bursts of created units, their fights, clocks and
    /// expiries.
    #[serde(default)]
    razed_structures: u32,
    /// Squads of named archetypes added to the armies on a flat map, each behind its army's
    /// formation, attack-moving with it (plan `2026-11-27-missile-throws-and-escorts` §5, the
    /// `salvo` row: missile throws, band draws and turn-limited guidance measured). The slugs
    /// are data, as a spell load's `caster_slug` is.
    #[serde(default)]
    squads: Vec<SquadLoad>,
    /// A battle choke row (plan `2026-12-20-cleanroom-movement` §10, WP-C7): a wall across the
    /// middle of a flat map, two cells thick, with a gap of this many cells centred on the
    /// middle row, which both armies cross while they attack-move (CR-§8's densest scene, 400
    /// units through a 6-wide choke, as a battle); absent leaves the map open. [`Self::choke_gap`]
    /// is the walk-only row of WP-C5b.
    #[serde(default)]
    battle_choke_gap: Option<u32>,
    /// Creep sources on a flat map (plan `2026-12-02-creep` §6 and WP9, the `creep` row): this
    /// many town halls of the creep faction, half for each player, each placed at setup with
    /// its creep fully grown, beside its army's corner and in the armies' path. The armies are
    /// then that faction's units: the first ground unit of the catalog, by id, of the town
    /// hall's faction whose speed creep raises and that has a weapon, found by property. The
    /// measured ticks include the speed factor of every ground body on creep, the players'
    /// creep knowledge in fog, and the armies crossing creep edges. The town hall is the
    /// structure of the lowest id with a creep source, placed by no ability and requiring no
    /// other structure.
    #[serde(default)]
    creep_sources: u32,
    /// Power fields of the second player on a flat map (plan
    /// `2026-12-02-morphs-larva-warpin-power` §8, the `enclave_grid` row): this many structures
    /// of the lowest id providing an unconditional power field, on a grid in the first army's
    /// diagonal path, with up to [`POWER_USERS_PER_SOURCE`] armed power users of the lowest id
    /// beside each (all of them powered at setup), [`Self::power_users`] in all. The first army
    /// kills fields and users on its way, so the measured ticks include the power phase over a
    /// changing grid, users losing power and their stalled weapons.
    #[serde(default)]
    power_sources: u32,
    /// Armed power users beside the power fields (see [`Self::power_sources`]).
    #[serde(default)]
    power_users: u32,
    /// Larva spawners of the first player on a flat map (plan
    /// `2026-12-02-morphs-larva-warpin-power` §8, the `swarm_macro` row): this many structures
    /// of the lowest id that spawn larva, in a row across the map's middle, each filled to its
    /// limit of larva at setup, with a Queen analogue beside each (the lowest-id unit with an
    /// ability whose target filter takes larva spawners, found by property) that injects its
    /// spawner twice on the first tick. Half-way through the warm ticks [`Self::larva_eggs`]
    /// larva are ordered into eggs of the lowest-id larva product without a requirement, so
    /// the measured ticks include the wandering larva, the eggs hatching, the injects expiring
    /// and their releases.
    #[serde(default)]
    larva_spawners: u32,
    /// Eggs ordered in a `swarm_macro` row (see [`Self::larva_spawners`]).
    #[serde(default)]
    larva_eggs: u32,
    /// A choke row (plan `2026-12-20-cleanroom-movement` §10, CR-§8's densest scene): when
    /// non-zero, a wall [`CHOKE_WALL_CELLS`] thick crosses the flat map's middle with a gap of
    /// this many cells centred on it, and every unit belongs to the first player and walks
    /// (plain Move) from the west through the gap to the east side. No second army.
    #[serde(default)]
    choke_gap: u32,
    /// The local movement pipeline this row runs under, replacing the shipped rules' (the
    /// clean-room rows of plan `2026-12-20-cleanroom-movement` §10); `--pipeline` overrides it.
    #[serde(default)]
    pipeline: Option<MovementPipeline>,
}

/// One squad of a squad scenario: `count` units of `unit_slug` for player `player` (0 or 1),
/// placed in formation rows after its army's.
#[derive(Debug, Clone, Deserialize)]
struct SquadLoad {
    /// Catalog slug of the squad's unit.
    unit_slug: String,
    /// The owning player, 0 (the first army) or 1 (the second).
    player: u8,
    /// Number of units.
    count: u32,
}

/// One kind of spellcaster in a spell scenario: `casters` units of `caster_slug` for the
/// first player, which casts the point-targeted `ability` by name once every `every_ticks`
/// ticks, its casters taking turns, at the second army's centroid offset on a 5 × 5 grid of
/// `spread` cells.
#[derive(Debug, Clone, Deserialize)]
struct SpellLoad {
    /// Catalog slug of the caster.
    caster_slug: String,
    /// The ability's catalog name.
    ability: String,
    /// The research the ability needs, if any, granted to the first player.
    #[serde(default)]
    research: Option<String>,
    /// Number of casters.
    casters: u32,
    /// Start energy of every caster, overriding the catalog's (a scenario setting, as the
    /// matchup fixture's `Squad::energy` is).
    energy: u32,
    /// Ticks between two casts of this load.
    every_ticks: u32,
    /// Cells between neighbouring target points.
    spread: u32,
}

impl Scenario {
    fn label(&self) -> String {
        let label = self.load_label();
        let label = match self.battle_choke_gap {
            Some(gap) => format!("{label}, {gap}-wide choke"),
            None => label,
        };
        match self.pipeline {
            Some(pipeline) => format!("{label}, {pipeline:?}"),
            None => label,
        }
    }

    fn load_label(&self) -> String {
        let map = self
            .map_file
            .clone()
            .unwrap_or_else(|| format!("{0}x{0}", self.map_cells));
        if self.choke_gap > 0 {
            format!("{map}, choke gap {}", self.choke_gap)
        } else if self.hangar_units > 0 {
            format!("{map}, {} hangar units", self.hangar_units)
        } else if self.spawner_units > 0 {
            format!("{map}, {} spawner units", self.spawner_units)
        } else if self.razed_structures > 0 {
            format!("{map}, {} razed structures", self.razed_structures)
        } else if !self.squads.is_empty() {
            let units: u32 = self.squads.iter().map(|squad| squad.count).sum();
            format!("{map}, {units} squad units")
        } else if self.creep_sources > 0 {
            format!("{map}, {} creep sources", self.creep_sources)
        } else if self.power_sources > 0 {
            format!(
                "{map}, {} power fields and {} users",
                self.power_sources, self.power_users
            )
        } else if self.larva_spawners > 0 {
            format!(
                "{map}, {} larva spawners and {} eggs",
                self.larva_spawners, self.larva_eggs
            )
        } else if self.spells.is_empty() {
            map
        } else {
            let casters: u32 = self.spells.iter().map(|load| load.casters).sum();
            format!("{map}, {casters} casters")
        }
    }
}

fn scalar_from_cells(cells: u32) -> Result<SimScalar, Box<dyn Error>> {
    Ok(SimScalar::from_i32(i32::try_from(cells)?))
}

fn position(x: u32, y: u32) -> Result<SimVec2, Box<dyn Error>> {
    Ok(SimVec2::new(scalar_from_cells(x)?, scalar_from_cells(y)?))
}

fn step_with(world: &mut SimWorld, tick: &mut u32, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(*tick),
        commands,
        state_checksum: None,
    });
    *tick += 1;
}

fn attack_move(player: u8, entities: Vec<EntityId>, target: SimVec2) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(player),
        entities,
        order: UnitOrder::AttackMove { target },
        queue: false,
    }
}

/// The catalog directory of the asset bundle: `$SPACE_SCUFFLE_ASSETS/catalog`, else the
/// repository's `assets/catalog`.
fn catalog_directory() -> PathBuf {
    std::env::var_os("SPACE_SCUFFLE_ASSETS").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog"),
        |assets| PathBuf::from(assets).join("catalog"),
    )
}

/// Builds a battle-ready world with `catalogs`, returning it with the next tick to execute and
/// the second army.
fn build_world(
    config: &BenchmarkConfig,
    catalogs: &RuntimeCatalogs,
    scenario: &Scenario,
) -> Result<(SimWorld, u32, Vec<EntityId>), Box<dyn Error>> {
    let (mut world, tick, red) = match scenario.pipeline {
        None => build_scenario_world(config, catalogs, scenario)?,
        Some(pipeline) => {
            let mut chosen = catalogs.clone();
            let rules = chosen.units.movement_rules();
            let contact = ContactRules {
                pipeline,
                ..rules.contact()
            };
            chosen
                .units
                .set_movement_rules(rules.with_contact(contact)?);
            build_scenario_world(config, &chosen, scenario)?
        }
    };
    world.pathfinder.set_search_shadow(config.search_shadow);
    Ok((world, tick, red))
}

/// A flat map, with the scenario's battle choke wall when it has one: cells `x` of the middle two
/// columns are blocked except `gap` cells centred on the middle row.
fn flat_map(scenario: &Scenario) -> Result<GameMap, Box<dyn Error>> {
    let size = scenario.map_cells;
    let mut map = GameMap::new(size, size, MapCell::default_ground(CliffLevel(0)))?;
    if let Some(gap) = scenario.battle_choke_gap {
        let (open_from, open_to) = ((size - gap) / 2, (size - gap) / 2 + gap);
        for x in [size / 2 - 1, size / 2] {
            for y in (0..size).filter(|y| !(open_from..open_to).contains(y)) {
                map.cell_mut(x, y)?.flags = CellFlags::empty();
            }
        }
    }
    Ok(map)
}

/// The scenario's world, its first tick and the second army, before any measurement setting.
fn build_scenario_world(
    config: &BenchmarkConfig,
    catalogs: &RuntimeCatalogs,
    scenario: &Scenario,
) -> Result<(SimWorld, u32, Vec<EntityId>), Box<dyn Error>> {
    if let Some(file) = &scenario.map_file {
        return build_terrain_world(config, catalogs, file, scenario.units);
    }
    if scenario.choke_gap > 0 {
        return build_choke_world(config, catalogs, scenario);
    }
    let map = flat_map(scenario)?;
    let mut world = SimWorld::with_catalogs(
        map,
        config.seed,
        catalogs.units.clone(),
        catalogs.upgrades.clone(),
    )?;
    let unit_type = if scenario.creep_sources > 0 {
        spawn_creep_sources(&mut world, scenario)?
    } else {
        world
            .catalog
            .id_by_slug(&config.unit_slug)
            .ok_or("scenario unit_slug is not in the catalog")?
    };
    // Before the armies, so no unit stands where a structure is placed.
    spawn_razed_structures(&mut world, scenario)?;
    spawn_power_grid(&mut world, scenario)?;
    let far_edge = scenario.map_cells - 1 - FORMATION_MARGIN;
    let (mut blue, mut red) = (Vec::new(), Vec::new());
    for index in 0..scenario.units {
        let column = index % FORMATION_COLUMNS;
        let row = index / FORMATION_COLUMNS;
        if index % 2 == 0 {
            let spawn = position(FORMATION_MARGIN + column, FORMATION_MARGIN + row)?;
            blue.push(world.spawn_unit(unit_type, PlayerId(0), spawn)?);
        } else {
            let spawn = position(far_edge - column, far_edge - row)?;
            red.push(world.spawn_unit(unit_type, PlayerId(1), spawn)?);
        }
    }
    blue.extend(spawn_hangar_units(&mut world, scenario.hangar_units)?);
    blue.extend(spawn_spawner_units(&mut world, scenario.spawner_units)?);
    spawn_squads(&mut world, scenario, [&mut blue, &mut red])?;
    let far_target = scenario.map_cells - ORDER_MARGIN;
    let mut tick = 0;
    step_with(
        &mut world,
        &mut tick,
        vec![attack_move(0, blue, position(far_target, far_target)?)],
    );
    step_with(
        &mut world,
        &mut tick,
        vec![attack_move(
            1,
            red.clone(),
            position(ORDER_MARGIN, ORDER_MARGIN)?,
        )],
    );
    Ok((world, tick, red))
}

/// Thickness in cells of a choke row's wall (CR-§8's scene: a 3-unit wall).
const CHOKE_WALL_CELLS: u32 = 3;

/// A choke row's world (see [`Scenario::choke_gap`]): the flat map with its wall, every unit
/// of the first player in [`FORMATION_COLUMNS`] west of it, ordered on the first tick to walk to
/// the east side's middle. Returns no second army.
fn build_choke_world(
    config: &BenchmarkConfig,
    catalogs: &RuntimeCatalogs,
    scenario: &Scenario,
) -> Result<(SimWorld, u32, Vec<EntityId>), Box<dyn Error>> {
    let side = scenario.map_cells;
    let (wall_x, mid) = (side / 2, side / 2);
    let gap = mid - scenario.choke_gap / 2..mid - scenario.choke_gap / 2 + scenario.choke_gap;
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); (side * side) as usize];
    for y in (0..side).filter(|y| !gap.contains(y)) {
        for x in wall_x..wall_x + CHOKE_WALL_CELLS {
            if let Some(cell) = cells.get_mut((y * side + x) as usize) {
                cell.flags = CellFlags::empty();
            }
        }
    }
    let map = GameMap::from_cells(side, side, cells, Vec::new(), Vec::new())?;
    let mut world = SimWorld::with_catalogs(
        map,
        config.seed,
        catalogs.units.clone(),
        catalogs.upgrades.clone(),
    )?;
    let unit_type = world
        .catalog
        .id_by_slug(&config.unit_slug)
        .ok_or("scenario unit_slug is not in the catalog")?;
    let top = mid - FORMATION_COLUMNS / 2;
    let mut walkers = Vec::new();
    for index in 0..scenario.units {
        let spawn = position(
            FORMATION_MARGIN + index / FORMATION_COLUMNS,
            top + index % FORMATION_COLUMNS,
        )?;
        walkers.push(world.spawn_unit(unit_type, PlayerId(0), spawn)?);
    }
    let mut tick = 0;
    let order = PlayerCommand {
        player_id: PlayerId(0),
        entities: walkers,
        order: UnitOrder::Move {
            target: position(side - ORDER_MARGIN, mid)?,
        },
        queue: false,
    };
    step_with(&mut world, &mut tick, vec![order]);
    Ok((world, tick, Vec::new()))
}

/// Cells between two hangar units in their row below the first army.
const HANGAR_SPACING: u32 = 3;

/// Row of the hangar units, below the first army's formation.
const HANGAR_ROW: u32 = 2;

/// Minerals given to the first player of a hangar scenario: enough for every member build of
/// the measured run, so auto-build never waits for income (which the benchmark has none of).
const HANGAR_MINERALS: u32 = 1_000_000;

/// Spawns `count` hangar units for the first player in a row below its formation and gives the
/// player the minerals for their builds; none when `count` is 0.
fn spawn_hangar_units(world: &mut SimWorld, count: u32) -> Result<Vec<EntityId>, Box<dyn Error>> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let kind = world
        .catalog
        .archetypes()
        .filter(|arch| arch.capabilities.hangar.is_some())
        .map(|arch| arch.unit_type_id)
        .min()
        .ok_or("a hangar scenario needs a catalog with a hangar unit")?;
    let slot = PlayerId(0).slot().ok_or("the first player has a slot")?;
    world.player_resources[slot].minerals = HANGAR_MINERALS;
    (0..count)
        .map(|index| {
            let spawn = position(FORMATION_MARGIN + index * HANGAR_SPACING, HANGAR_ROW)?;
            Ok(world.spawn_unit(kind, PlayerId(0), spawn)?)
        })
        .collect()
}

/// Spawns `count` spawning units (a strike magazine and an impact spawn) for the first player
/// in the hangar units' row; none when `count` is 0.
fn spawn_spawner_units(world: &mut SimWorld, count: u32) -> Result<Vec<EntityId>, Box<dyn Error>> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let kind = world
        .catalog
        .archetypes()
        .filter(|arch| arch.capabilities.strike_magazine.is_some())
        .filter(|arch| {
            [&arch.weapon, &arch.ground_weapon, &arch.air_weapon]
                .into_iter()
                .flatten()
                .any(|weapon| weapon.impact_spawn.is_some())
        })
        .map(|arch| arch.unit_type_id)
        .min()
        .ok_or("a spawner scenario needs a catalog with a spawning unit")?;
    (0..count)
        .map(|index| {
            let spawn = position(FORMATION_MARGIN + index * HANGAR_SPACING, HANGAR_ROW)?;
            Ok(world.spawn_unit(kind, PlayerId(0), spawn)?)
        })
        .collect()
}

/// Spawns every squad of `scenario` into its player's army, in formation rows continuing after
/// that army's units (mirrored for the second player, as its army is); none without squads.
fn spawn_squads(
    world: &mut SimWorld,
    scenario: &Scenario,
    armies: [&mut Vec<EntityId>; 2],
) -> Result<(), Box<dyn Error>> {
    let far_edge = scenario.map_cells - 1 - FORMATION_MARGIN;
    let [blue, red] = armies;
    for squad in &scenario.squads {
        let kind = world
            .catalog
            .id_by_slug(&squad.unit_slug)
            .ok_or("a squad's unit_slug is not in the catalog")?;
        let army = match squad.player {
            0 => &mut *blue,
            1 => &mut *red,
            _ => return Err("a squad's player is 0 or 1".into()),
        };
        for _ in 0..squad.count {
            let index = u32::try_from(army.len())?;
            let (column, row) = (index % FORMATION_COLUMNS, index / FORMATION_COLUMNS);
            let spawn = if squad.player == 0 {
                position(FORMATION_MARGIN + column, FORMATION_MARGIN + row)?
            } else {
                position(far_edge - column, far_edge - row)?
            };
            army.push(world.spawn_unit(kind, PlayerId(squad.player), spawn)?);
        }
    }
    Ok(())
}

/// Missiles in flight in `world`.
fn missiles_in_flight(world: &SimWorld) -> usize {
    world.projectiles.len()
}

/// Columns of the razed structures' grid, centred on the map between the armies.
const RAZED_COLUMNS: u32 = 4;

/// Cells between the minimum cells of two neighbouring razed structures, beyond the footprint.
const RAZED_GAP: u32 = 3;

/// Places `scenario.razed_structures` structures of the archetype with the largest timed death
/// spawn for the second player on a grid of [`RAZED_COLUMNS`] columns centred on the map, in the
/// first army's diagonal path; none when the count is 0.
fn spawn_razed_structures(world: &mut SimWorld, scenario: &Scenario) -> Result<(), Box<dyn Error>> {
    let count = scenario.razed_structures;
    if count == 0 {
        return Ok(());
    }
    let (kind, (width, height)) = world
        .catalog
        .archetypes()
        .filter_map(|arch| {
            let spawn = arch
                .capabilities
                .death_spawn
                .filter(|spawn| spawn.timed_life.is_some())?;
            match arch.shape {
                sim_types::ShapeKind::BuildingDome {
                    footprint_w,
                    footprint_h,
                    ..
                } => Some((
                    spawn.count,
                    std::cmp::Reverse(arch.unit_type_id),
                    (u32::from(footprint_w), u32::from(footprint_h)),
                )),
                sim_types::ShapeKind::UnitSphere => None,
            }
        })
        .max()
        .map(|(_, std::cmp::Reverse(kind), size)| (kind, size))
        .ok_or("a razed scenario needs a catalog with a structure that leaves timed units")?;
    let rows = count.div_ceil(RAZED_COLUMNS);
    let (step_x, step_y) = (width + RAZED_GAP, height + RAZED_GAP);
    let left = (scenario.map_cells - RAZED_COLUMNS * step_x) / 2;
    let top = (scenario.map_cells - rows * step_y) / 2;
    for index in 0..count {
        let x = left + (index % RAZED_COLUMNS) * step_x;
        let y = top + (index / RAZED_COLUMNS) * step_y;
        world.spawn_structure(kind, PlayerId(1), x, y)?;
    }
    Ok(())
}

/// Minimum corners of the first player's creep sources on a flat map (for a 5×5 town hall on a
/// 64-cell map): beside its army's formation (cells 5 to 24 by 5 to 14), one of them on the
/// diagonal path; the second player's are their mirror images.
const CREEP_SOURCE_SITES: [(u32, u32); 3] = [(5, 18), (18, 18), (28, 6)];

/// Places `scenario.creep_sources` creep-spreading town halls, half for each player (the first
/// player's at [`CREEP_SOURCE_SITES`], the second's mirrored through the map's centre), and
/// returns the army unit of their faction (see [`Scenario::creep_sources`]).
fn spawn_creep_sources(
    world: &mut SimWorld,
    scenario: &Scenario,
) -> Result<sim_types::UnitTypeId, Box<dyn Error>> {
    let hall = world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.capabilities.creep_source.is_some()
                && !arch.placed_by_ability
                && arch.requires_structures.is_empty()
        })
        .min_by_key(|arch| arch.unit_type_id)
        .ok_or("a creep scenario needs a town hall that spreads creep")?;
    let (kind, faction) = (hall.unit_type_id, hall.faction);
    let width = match hall.shape {
        sim_types::ShapeKind::BuildingDome { footprint_w, .. } => u32::from(footprint_w),
        sim_types::ShapeKind::UnitSphere => return Err("the creep source is no structure".into()),
    };
    let army = world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.faction == faction
                && matches!(arch.shape, sim_types::ShapeKind::UnitSphere)
                && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.creep_speed_multiplier > SimScalar::ONE
                && arch.weapon.is_some()
        })
        .min_by_key(|arch| arch.unit_type_id)
        .ok_or("a creep scenario needs a ground unit of the creep faction that creep speeds up")?
        .unit_type_id;
    let per_player = scenario.creep_sources / 2;
    let sites = CREEP_SOURCE_SITES
        .get(..usize::try_from(per_player)?)
        .ok_or("a creep scenario places at most six sources")?;
    let mirror = scenario.map_cells - width;
    for &(x, y) in sites {
        world.spawn_structure(kind, PlayerId(0), x, y)?;
        world.spawn_structure(kind, PlayerId(1), mirror - x, mirror - y)?;
    }
    Ok(army)
}

/// Columns of the power grid (see [`Scenario::power_sources`]).
const POWER_COLUMNS: u32 = 5;
/// Cells between neighbouring power fields of the grid, in both directions.
const POWER_STEP: u32 = 8;
/// The power grid's minimum corner, below and right of the first army's formation.
const POWER_ORIGIN: (u32, u32) = (12, 18);
/// Users placed beside each field at most: one 3 cells right of it, one 3 cells above it.
const POWER_USERS_PER_SOURCE: u32 = 2;

/// Places the power grid of `scenario` for the second player (see [`Scenario::power_sources`]);
/// nothing when it has no power field.
fn spawn_power_grid(world: &mut SimWorld, scenario: &Scenario) -> Result<(), Box<dyn Error>> {
    let sources = scenario.power_sources;
    if sources == 0 {
        return Ok(());
    }
    if scenario.power_users > sources * POWER_USERS_PER_SOURCE {
        return Err("a power grid places at most two users per field".into());
    }
    let user = world
        .catalog
        .archetypes()
        .filter(|arch| arch.capabilities.power_user.is_some() && arch.ground_weapon.is_some())
        .min_by_key(|arch| arch.unit_type_id)
        .ok_or("a power grid needs an armed power user")?;
    let network = user
        .capabilities
        .power_user
        .map(|spec| spec.network)
        .ok_or("the user's power need")?;
    let user = user.unit_type_id;
    let source = world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.capabilities
                .power_sources
                .iter()
                .any(|field| field.network == network && field.requires.is_none())
        })
        .min_by_key(|arch| arch.unit_type_id)
        .ok_or("a power grid needs a structure powering its users")?
        .unit_type_id;
    for index in 0..sources {
        let x = POWER_ORIGIN.0 + (index % POWER_COLUMNS) * POWER_STEP;
        let y = POWER_ORIGIN.1 + (index / POWER_COLUMNS) * POWER_STEP;
        world.spawn_structure(source, PlayerId(1), x, y)?;
        if index < scenario.power_users {
            world.spawn_structure(user, PlayerId(1), x + 3, y)?;
        }
        if index + sources < scenario.power_users {
            world.spawn_structure(user, PlayerId(1), x, y + 3)?;
        }
    }
    Ok(())
}

/// Cells between the minimum cells of two neighbouring larva spawners (see
/// [`Scenario::larva_spawners`]).
const LARVA_SPAWNER_STEP: u32 = 12;
/// The first larva spawner's minimum cell.
const LARVA_SPAWNER_ORIGIN: (u32, u32) = (6, 30);
/// Energy each Queen analogue of a `swarm_macro` row starts with: two injects.
const LARVA_QUEEN_ENERGY: i32 = 50;
/// Resources of the first player of a `swarm_macro` row: every egg is paid for.
const LARVA_BANK: u32 = 100_000;

/// The world of a `swarm_macro` row: its spawners, their Queens and the egg product.
struct LarvaMacro {
    /// The spawners, in placement order.
    spawners: Vec<EntityId>,
    /// One Queen analogue per spawner, beside it.
    queens: Vec<EntityId>,
    /// The inject's ability index on the Queen analogue.
    inject: u8,
    /// The larva product the eggs make.
    product: sim_types::UnitTypeId,
}

/// Places the spawners, larva and Queens of a `swarm_macro` row (see
/// [`Scenario::larva_spawners`]); `None` when the row has no spawner.
fn spawn_larva_macro(
    world: &mut SimWorld,
    scenario: &Scenario,
) -> Result<Option<LarvaMacro>, Box<dyn Error>> {
    if scenario.larva_spawners == 0 {
        return Ok(None);
    }
    let spawner = world
        .catalog
        .archetypes()
        .filter(|arch| arch.capabilities.larva.is_some() && !arch.morph_only)
        .min_by_key(|arch| arch.unit_type_id)
        .ok_or("a swarm_macro row needs a larva spawner")?;
    let (kind, larva) = (
        spawner.unit_type_id,
        spawner
            .capabilities
            .larva
            .as_ref()
            .ok_or("a spawner's rule")?
            .larva,
    );
    let product = world
        .catalog
        .get(larva)?
        .capabilities
        .morphs
        .iter()
        .filter(|morph| morph.hatch_range.is_some() && morph.requires_structures.is_empty())
        .filter_map(|morph| world.catalog.get_by_slug(&morph.into))
        .map(|arch| arch.unit_type_id)
        .min()
        .ok_or("a larva product without a requirement")?;
    let (queen, inject) = world
        .catalog
        .archetypes()
        .filter_map(|arch| {
            let index = arch.abilities.iter().position(|ability| {
                ability
                    .target_filter
                    .as_ref()
                    .is_some_and(|filter| filter.spawns_larva)
            })?;
            Some((arch.unit_type_id, u8::try_from(index).ok()?))
        })
        .min()
        .ok_or("a unit that injects larva spawners")?;
    let supplier = world
        .catalog
        .archetypes()
        .filter(|arch| matches!(arch.shape, sim_types::ShapeKind::UnitSphere))
        .max_by_key(|arch| (arch.supply_provided, std::cmp::Reverse(arch.unit_type_id)))
        .ok_or("a unit providing supply")?
        .unit_type_id;
    let mut load = LarvaMacro {
        spawners: Vec::new(),
        queens: Vec::new(),
        inject,
        product,
    };
    for index in 0..scenario.larva_spawners {
        let (x, y) = (
            LARVA_SPAWNER_ORIGIN.0 + index * LARVA_SPAWNER_STEP,
            LARVA_SPAWNER_ORIGIN.1,
        );
        let id = world.spawn_structure(kind, PlayerId(0), x, y)?;
        while world.spawn_larva(id)?.is_some() {}
        let queen = world.spawn_unit(queen, PlayerId(0), position(x + 2, y + 7)?)?;
        if let Some(entity) = world.entities.get_mut(&queen) {
            entity.energy = SimScalar::from_i32(LARVA_QUEEN_ENERGY);
        }
        world.spawn_unit(supplier, PlayerId(0), position(x + 2, y + 10)?)?;
        load.spawners.push(id);
        load.queens.push(queen);
    }
    let bank = &mut world.player_resources[sim_types::PlayerSlot::ALL[0]];
    bank.minerals = LARVA_BANK;
    bank.gas = LARVA_BANK;
    Ok(Some(load))
}

impl LarvaMacro {
    /// The commands of tick `tick` of a row with `scenario`: each Queen injects its spawner
    /// twice (the second queued) on the first tick; half-way through the warm ticks the eggs
    /// are ordered, spread over the spawners.
    fn commands(&self, scenario: &Scenario, tick: u32) -> Vec<PlayerCommand> {
        let mut commands = Vec::new();
        if tick == 0 {
            for (queen, spawner) in self.queens.iter().zip(&self.spawners) {
                for queue in [false, true] {
                    commands.push(PlayerCommand {
                        player_id: PlayerId(0),
                        entities: vec![*queen],
                        order: UnitOrder::CastAbility {
                            ability_index: self.inject,
                            target_pos: None,
                            target_entity: Some(*spawner),
                        },
                        queue,
                    });
                }
            }
        }
        if tick == scenario.warm_ticks / 2 {
            for egg in 0..scenario.larva_eggs {
                let spawner =
                    self.spawners[usize::try_from(egg).unwrap_or(0) % self.spawners.len()];
                commands.push(PlayerCommand {
                    player_id: PlayerId(0),
                    entities: vec![spawner],
                    order: UnitOrder::Produce {
                        unit_type: self.product,
                    },
                    queue: false,
                });
            }
        }
        commands
    }
}

/// Measures one repeat of a `swarm_macro` row, returning ticks per second and the mean larva
/// bodies stepped per measured tick.
#[expect(
    clippy::disallowed_methods,
    reason = "the benchmark times the simulation from outside; the clock never enters simulation state"
)]
fn measure_larva(
    config: &BenchmarkConfig,
    catalogs: &RuntimeCatalogs,
    scenario: &Scenario,
) -> Result<Sample, Box<dyn Error>> {
    let (mut world, _, _) = build_world(config, catalogs, scenario)?;
    let load = spawn_larva_macro(&mut world, scenario)?.ok_or("a swarm_macro row")?;
    let mut tick = world.current_tick + 1;
    for step in 0..scenario.warm_ticks {
        step_with(&mut world, &mut tick, load.commands(scenario, step));
    }
    let mut bodies = 0;
    let started = Instant::now();
    for _ in 0..config.ticks {
        step_with(&mut world, &mut tick, Vec::new());
        bodies += usize::try_from(world.larva_phase_stats().bodies)?;
    }
    let rate = f64::from(config.ticks) / started.elapsed().as_secs_f64();
    Ok((
        rate,
        Some((mean(bodies, config.ticks), 0.0)),
        shadow_report(&world),
    ))
}

/// The power users of `world` standing unpowered at the latest power phase.
fn unpowered_users(world: &SimWorld) -> usize {
    world
        .entities
        .keys()
        .filter(|id| world.is_unpowered(**id))
        .count()
}

/// The units alive in `world` that a clock will kill (spawned units with a timed life).
fn timed_units(world: &SimWorld) -> usize {
    world
        .entities
        .values()
        .filter(|entity| entity.timed_life().is_some())
        .count()
}

/// The launched hangar members alive in `world`.
fn launched_members(world: &SimWorld) -> usize {
    world
        .entities
        .values()
        .filter(|entity| entity.hangar_link().is_some())
        .count()
}

/// A spell scenario's mean live areas and statuses per measured tick.
type SpellLoadMeans = (f64, f64);

/// Rows below the first army's formation where spellcasters stand, from row 1.
const CASTER_ROWS: u32 = FORMATION_MARGIN - 1;

/// One spell load as it runs: its casters, the ability's index and whose turn it is.
struct LoadState {
    casters: Vec<EntityId>,
    ability_index: u8,
    every_ticks: u32,
    spread: i32,
    turn: usize,
    casts: i32,
}

/// Issues a spell scenario's casts and samples its live areas and statuses.
struct SpellDriver {
    loads: Vec<LoadState>,
    /// The second army, whose centroid the casts aim at.
    targets: Vec<EntityId>,
    /// Sums over the sampled ticks: live areas, live statuses, samples.
    sums: (usize, usize, u32),
}

impl SpellDriver {
    /// Spawns every load's casters for the first player below its formation, sets their
    /// energy and grants the research the abilities need.
    fn new(
        world: &mut SimWorld,
        scenario: &Scenario,
        targets: Vec<EntityId>,
    ) -> Result<Self, Box<dyn Error>> {
        let mut loads = Vec::with_capacity(scenario.spells.len());
        let mut placed = 0;
        for load in &scenario.spells {
            if let Some(research) = &load.research {
                world.research_upgrade(PlayerId(0), research)?;
            }
            let kind = world
                .catalog
                .id_by_slug(&load.caster_slug)
                .ok_or("a spell load's caster_slug is not in the catalog")?;
            let ability_index = world
                .catalog
                .get(kind)?
                .abilities
                .iter()
                .position(|ability| ability.name == load.ability)
                .ok_or_else(|| format!("{} has no ability {}", load.caster_slug, load.ability))?;
            let mut casters = Vec::with_capacity(usize::try_from(load.casters)?);
            for _ in 0..load.casters {
                let column = placed % FORMATION_COLUMNS;
                let row = 1 + (placed / FORMATION_COLUMNS) % CASTER_ROWS;
                let spawn = position(FORMATION_MARGIN + column, row)?;
                let id = world.spawn_unit(kind, PlayerId(0), spawn)?;
                world
                    .entities
                    .get_mut(&id)
                    .ok_or("a spawned caster")?
                    .energy = scalar_from_cells(load.energy)?;
                casters.push(id);
                placed += 1;
            }
            loads.push(LoadState {
                casters,
                ability_index: u8::try_from(ability_index)?,
                every_ticks: load.every_ticks.max(1),
                spread: i32::try_from(load.spread)?,
                turn: 0,
                casts: 0,
            });
        }
        Ok(Self {
            loads,
            targets,
            sums: (0, 0, 0),
        })
    }

    /// The casts due on `tick`: for each load whose cadence falls on it, its next living
    /// caster casts at the second army's centroid plus the next offset of a 5 × 5 grid.
    fn commands(&mut self, world: &SimWorld, tick: u32) -> Vec<PlayerCommand> {
        let mut commands = Vec::new();
        let Some(centre) = centroid(world, &self.targets) else {
            return commands;
        };
        for load in &mut self.loads {
            if !tick.is_multiple_of(load.every_ticks) {
                continue;
            }
            let count = load.casters.len();
            let living = (0..count)
                .map(|step| (load.turn + step) % count)
                .find(|&index| world.entities.contains_key(&load.casters[index]));
            let Some(index) = living else {
                continue;
            };
            load.turn = index + 1;
            let offset = |slot: i32| SimScalar::from_i32((slot % 5 - 2) * load.spread);
            let target = SimVec2::new(
                centre.x.saturating_add(offset(load.casts)),
                centre.y.saturating_add(offset(load.casts / 5)),
            );
            load.casts += 1;
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![load.casters[index]],
                order: UnitOrder::CastAbility {
                    ability_index: load.ability_index,
                    target_pos: Some(target),
                    target_entity: None,
                },
                queue: false,
            });
        }
        commands
    }

    /// Adds this tick's live areas and statuses to the sums.
    fn sample(&mut self, world: &SimWorld) {
        let effects = world.effects();
        self.sums.0 += effects.persistents().len();
        self.sums.1 += effects.statuses().len();
        self.sums.2 += 1;
    }

    /// Mean live areas and statuses per sampled tick.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a reported mean of counts far below 2^52"
    )]
    fn means(&self) -> SpellLoadMeans {
        let samples = f64::from(self.sums.2.max(1));
        (self.sums.0 as f64 / samples, self.sums.1 as f64 / samples)
    }
}

/// `sum / samples` as a reported mean.
#[expect(
    clippy::cast_precision_loss,
    reason = "a reported mean of counts far below 2^52"
)]
fn mean(sum: usize, samples: u32) -> f64 {
    sum as f64 / f64::from(samples.max(1))
}

/// The mean position of the living `units`, if any lives.
fn centroid(world: &SimWorld, units: &[EntityId]) -> Option<SimVec2> {
    let (mut x, mut y, mut count) = (SimScalar::ZERO, SimScalar::ZERO, 0_i32);
    for entity in units.iter().filter_map(|id| world.entities.get(id)) {
        x = x.saturating_add(entity.position.x);
        y = y.saturating_add(entity.position.y);
        count += 1;
    }
    (count > 0).then(|| {
        let count = SimScalar::from_i32(count);
        SimVec2::new(x.saturating_div(count), y.saturating_div(count))
    })
}

/// The cells of `map` around `centre` in rings of growing Chebyshev radius, in a fixed order,
/// keeping those a ground unit may stand on.
fn standable_cells_around(map: &GameMap, centre: (u32, u32), count: usize) -> Vec<(u32, u32)> {
    let mut cells = Vec::with_capacity(count);
    let side = i64::from(map.width().max(map.height()));
    for ring in 0..side {
        for dy in -ring..=ring {
            for dx in -ring..=ring {
                if dx.abs().max(dy.abs()) != ring || cells.len() >= count {
                    continue;
                }
                let (Ok(x), Ok(y)) = (
                    u32::try_from(i64::from(centre.0) + dx),
                    u32::try_from(i64::from(centre.1) + dy),
                ) else {
                    continue;
                };
                let free = map
                    .cell(x, y)
                    .is_ok_and(|cell| cell.occupying_structure.is_none());
                if free && map.terrain_step_is_connected((x, y), (x, y)) {
                    cells.push((x, y));
                }
            }
        }
    }
    cells
}

/// Builds a world on the shipped map `file` with `units` split between its first two start
/// locations, each army attack-moving to the other's start.
fn build_terrain_world(
    config: &BenchmarkConfig,
    catalogs: &RuntimeCatalogs,
    file: &str,
    units: u32,
) -> Result<(SimWorld, u32, Vec<EntityId>), Box<dyn Error>> {
    let path = catalog_directory().join("../maps").join(file);
    let document = MapFile::load(&path)?.decode()?;
    let [first, second, ..] = document.start_locations.as_slice() else {
        return Err(format!("{file} needs two start locations").into());
    };
    let (home, away) = (first.cell, second.cell);
    let map = document.to_game_map()?;
    let per_side = usize::try_from(units / 2)?;
    let blue_cells = standable_cells_around(&map, home, per_side);
    let red_cells = standable_cells_around(&map, away, per_side);
    let mut world = SimWorld::with_catalogs(
        map,
        config.seed,
        catalogs.units.clone(),
        catalogs.upgrades.clone(),
    )?;
    let unit_type = world
        .catalog
        .id_by_slug(&config.unit_slug)
        .ok_or("scenario unit_slug is not in the catalog")?;
    let centre = |(x, y): (u32, u32)| {
        Ok::<_, Box<dyn Error>>(SimVec2::new(
            scalar_from_cells(x)? + SimScalar::HALF,
            scalar_from_cells(y)? + SimScalar::HALF,
        ))
    };
    let (mut blue, mut red) = (Vec::new(), Vec::new());
    for cell in blue_cells {
        blue.push(world.spawn_unit(unit_type, PlayerId(0), centre(cell)?)?);
    }
    for cell in red_cells {
        red.push(world.spawn_unit(unit_type, PlayerId(1), centre(cell)?)?);
    }
    let mut tick = 0;
    step_with(
        &mut world,
        &mut tick,
        vec![attack_move(0, blue, centre(away)?)],
    );
    step_with(
        &mut world,
        &mut tick,
        vec![attack_move(1, red.clone(), centre(home)?)],
    );
    Ok((world, tick, red))
}

/// Measures one repeat, returning ticks per second and, for a spell scenario, the mean live
/// areas and statuses per measured tick.
#[expect(
    clippy::disallowed_methods,
    reason = "the benchmark times the simulation from outside; the clock never enters simulation state"
)]
fn measure(
    config: &BenchmarkConfig,
    catalogs: &RuntimeCatalogs,
    scenario: &Scenario,
) -> Result<Sample, Box<dyn Error>> {
    if scenario.larva_spawners > 0 {
        return measure_larva(config, catalogs, scenario);
    }
    let (mut world, mut tick, red) = build_world(config, catalogs, scenario)?;
    if scenario.spells.is_empty() {
        for _ in 0..scenario.warm_ticks {
            step_with(&mut world, &mut tick, Vec::new());
        }
        let mut members = 0;
        let mut spike = config.structure_spike.map(SpikeProbe::new);
        let started = Instant::now();
        for step in 0..config.ticks {
            if let Some(probe) = spike.as_mut() {
                probe.before(&mut world, step)?;
            }
            step_with(&mut world, &mut tick, Vec::new());
            if let Some(probe) = spike.as_mut() {
                probe.after();
            }
            if scenario.hangar_units > 0 {
                members += launched_members(&world);
            }
            if scenario.spawner_units > 0 || scenario.razed_structures > 0 {
                members += timed_units(&world);
            }
            if !scenario.squads.is_empty() {
                members += missiles_in_flight(&world);
            }
            if scenario.power_sources > 0 {
                members += unpowered_users(&world);
            }
        }
        let rate = f64::from(config.ticks) / started.elapsed().as_secs_f64();
        if let Some(probe) = spike {
            println!("{}", probe.line(&scenario.label()));
        }
        let counted = scenario.hangar_units > 0
            || scenario.spawner_units > 0
            || scenario.razed_structures > 0
            || !scenario.squads.is_empty()
            || scenario.power_sources > 0;
        return Ok((
            rate,
            counted.then(|| (mean(members, config.ticks), 0.0)),
            shadow_report(&world),
        ));
    }
    if scenario.map_file.is_some() {
        return Err("a spell scenario needs a flat map".into());
    }
    let mut driver = SpellDriver::new(&mut world, scenario, red)?;
    for _ in 0..scenario.warm_ticks {
        let commands = driver.commands(&world, tick);
        step_with(&mut world, &mut tick, commands);
    }
    let started = Instant::now();
    for _ in 0..config.ticks {
        let commands = driver.commands(&world, tick);
        step_with(&mut world, &mut tick, commands);
        driver.sample(&world);
    }
    let rate = f64::from(config.ticks) / started.elapsed().as_secs_f64();
    Ok((rate, Some(driver.means()), shadow_report(&world)))
}

/// Measured ticks between placing the spike structure and destroying it.
const SPIKE_LIFETIME_TICKS: u32 = 50;

/// Cells past the first army's formation corner, on its diagonal path, where the spike
/// structure's minimum corner goes: in sight of the army's front within the first measured ticks.
const SPIKE_LEAD_CELLS: u32 = 6;

/// A `--structure-spike` probe: places a structure of the second player in the first army's
/// path at its tick, destroys it [`SPIKE_LIFETIME_TICKS`] later, and times every measured tick,
/// so the row reports its worst tick and the ticks around both belief changes (A14-7).
#[derive(Debug)]
struct SpikeProbe {
    /// The measured tick of the placement.
    at: u32,
    /// The structure, once placed.
    structure: Option<EntityId>,
    /// When the current tick started.
    started: Option<Instant>,
    /// Every measured tick's wall time in milliseconds, in order.
    millis: Vec<f64>,
}

impl SpikeProbe {
    fn new(at: u32) -> Self {
        Self {
            at,
            structure: None,
            started: None,
            millis: Vec::new(),
        }
    }

    /// Places or destroys the structure before measured tick `step`, then starts its clock.
    #[expect(
        clippy::disallowed_methods,
        reason = "the benchmark times the simulation from outside; the clock never enters simulation state"
    )]
    fn before(&mut self, world: &mut SimWorld, step: u32) -> Result<(), Box<dyn Error>> {
        if step == self.at {
            let kind = world
                .catalog
                .archetypes()
                .filter_map(|arch| match arch.shape {
                    sim_types::ShapeKind::BuildingDome {
                        footprint_w,
                        footprint_h,
                        ..
                    } if footprint_w >= 3 && footprint_h >= 3 => Some(arch.unit_type_id),
                    _ => None,
                })
                .min()
                .ok_or("a structure spike needs a structure of at least 3x3 cells")?;
            let corner = FORMATION_MARGIN + FORMATION_COLUMNS + SPIKE_LEAD_CELLS;
            self.structure = Some(world.spawn_structure(kind, PlayerId(1), corner, corner)?);
        }
        if step == self.at + SPIKE_LIFETIME_TICKS {
            let id = self
                .structure
                .ok_or("the spike structure was never placed")?;
            world
                .entities
                .get_mut(&id)
                .ok_or("the spike structure died before its time")?
                .hp = SimScalar::ZERO;
        }
        self.started = Some(Instant::now());
        Ok(())
    }

    /// Stops the current measured tick's clock.
    fn after(&mut self) {
        if let Some(started) = self.started.take() {
            self.millis.push(started.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// The row's line: the median tick, the worst tick and when, and the worst tick within
    /// [`SPIKE_LIFETIME_TICKS`] after each event.
    fn line(&self, label: &str) -> String {
        let worst_in = |from: u32, len: usize| {
            self.millis
                .iter()
                .enumerate()
                .skip(from as usize)
                .take(len)
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map_or((0, 0.0), |(i, ms)| (i, *ms))
        };
        let worst_from = |from: u32| worst_in(from, SPIKE_LIFETIME_TICKS as usize);
        let mut sorted = self.millis.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        let (worst_at, worst) = worst_in(0, self.millis.len());
        let (placed_at, placed) = worst_from(self.at);
        let (razed_at, razed) = worst_from(self.at + SPIKE_LIFETIME_TICKS);
        format!(
            "{label}: structure spike: median tick {median:.2} ms; worst {worst:.2} ms at measured \
             tick {worst_at}; after placing (tick {}) {placed:.2} ms at {placed_at}; after \
             destroying (tick {}) {razed:.2} ms at {razed_at}",
            self.at,
            self.at + SPIKE_LIFETIME_TICKS
        )
    }
}

/// The shadow search's tally of `world`'s pathfinder, if a shadow is set.
fn shadow_report(world: &SimWorld) -> Option<ShadowReport> {
    world.pathfinder.search_shadow_report().copied()
}

/// The command line's settings.
#[derive(Debug, Default, PartialEq)]
struct Options {
    /// The minimum median ticks per second (`--floor <n>`), if given.
    floor: Option<f64>,
    /// The visit cap of the shadow search's candidate (`--search-shadow <cap>`), if given.
    search_shadow: Option<SearchShadow>,
    /// The one row to run (`--scenario <label>`, as the table prints it), if given.
    scenario: Option<String>,
    /// Measured ticks per repeat (`--ticks <n>`), overriding the table's.
    ticks: Option<u32>,
    /// Repeats per row (`--repeats <n>`), overriding the table's.
    repeats: Option<usize>,
    /// The pipeline every row runs under (`--pipeline <name>`), overriding the table's.
    pipeline: Option<MovementPipeline>,
    /// The measured tick of a structure spike (`--structure-spike <tick>`), if given.
    structure_spike: Option<u32>,
    /// The flat map side every selected row runs on (`--map-cells <n>`), applied after
    /// `--scenario` selects by the table's label.
    map_cells: Option<u32>,
    /// Keeps only the rows of this many units (`--units <n>`), since a label names no count.
    units: Option<u32>,
}

/// The value after `flag`, parsed, or an error naming the flag and what it needs.
fn flag_value<T: std::str::FromStr>(
    args: &mut impl Iterator<Item = String>,
    flag: &str,
    needs: &str,
) -> Result<T, Box<dyn Error>> {
    let value = args.next().ok_or(format!("{flag} needs {needs}"))?;
    value
        .parse()
        .map_err(|_| format!("{flag} {value}: not {needs}").into())
}

/// The settings of the command line.
///
/// Cargo passes `--bench` to every benchmark binary; it is accepted and ignored. Any other
/// argument is an error, so a mistyped floor can never pass as no floor.
fn options_from_args(args: impl IntoIterator<Item = String>) -> Result<Options, Box<dyn Error>> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bench" => {}
            "--floor" => {
                let ticks: u32 =
                    flag_value(&mut args, "--floor", "a whole number of ticks per second")?;
                options.floor = Some(f64::from(ticks));
            }
            "--search-shadow" => {
                let cap: u8 = flag_value(&mut args, "--search-shadow", "a visit cap of 1 to 255")?;
                options.search_shadow = Some(SearchShadow::new(cap)?);
            }
            "--scenario" => {
                options.scenario = Some(args.next().ok_or("--scenario needs a row label")?);
            }
            "--ticks" => {
                options.ticks = Some(flag_value(&mut args, "--ticks", "a number of ticks")?);
            }
            "--repeats" => {
                options.repeats = Some(flag_value(&mut args, "--repeats", "a number of repeats")?);
            }
            "--pipeline" => {
                let name = args.next().ok_or("--pipeline needs a pipeline name")?;
                options.pipeline = Some(
                    ron::from_str(&name)
                        .map_err(|_| format!("--pipeline {name}: not a movement pipeline"))?,
                );
            }
            "--structure-spike" => {
                options.structure_spike = Some(flag_value(
                    &mut args,
                    "--structure-spike",
                    "a measured tick",
                )?);
            }
            "--units" => {
                options.units = Some(flag_value(&mut args, "--units", "a unit count")?);
            }
            "--map-cells" => {
                options.map_cells = Some(flag_value(&mut args, "--map-cells", "a map side")?);
            }
            other => {
                return Err(format!(
                    "unknown argument `{other}`; expected --floor <n>, --search-shadow <cap>, \
                     --scenario <label>, --ticks <n>, --repeats <n>, --pipeline <name>, \
                     --structure-spike <tick>, --map-cells <n> or --units <n>"
                )
                .into())
            }
        }
    }
    Ok(options)
}

/// One line of the shadow search's tally for a row: what the candidate did against production.
fn shadow_line(label: &str, cap: u8, report: &ShadowReport) -> String {
    // Presentation only: a ratio of two counts for the reader.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a printed ratio of expansion counts"
    )]
    let ratio = report.shadow_expansions as f64 / report.production_expansions.max(1) as f64;
    format!(
        "{label}: shadow search at visit cap {cap}: {} TA* passes; expansions {} against \
         production's {} (x {ratio:.2}); candidate shorter on {} (largest by {:.3} world units), \
         longer on {} (largest by {:.3}), equal on {}; a route only for the candidate on {}, \
         only for production on {}, for neither on {}",
        report.passes,
        report.shadow_expansions,
        report.production_expansions,
        report.shorter,
        report.largest_saving.to_f32(),
        report.longer,
        report.largest_excess.to_f32(),
        report.equal,
        report.shadow_only,
        report.production_only,
        report.neither,
    )
}

/// The printed load line of a row's repeat: what its measured ticks counted, per tick.
fn load_line(scenario: &Scenario, (first, second): SpellLoadMeans) -> String {
    let label = scenario.label();
    if scenario.spawner_units > 0 || scenario.razed_structures > 0 {
        format!("{label}: {first:.1} spawned units alive per measured tick (the clock includes counting them)")
    } else if scenario.hangar_units > 0 {
        format!("{label}: {first:.1} launched members per measured tick (the clock includes counting them)")
    } else if !scenario.squads.is_empty() {
        format!("{label}: {first:.1} missiles in flight per measured tick (the clock includes counting them)")
    } else if scenario.power_sources > 0 {
        format!("{label}: {first:.1} unpowered users per measured tick (the clock includes counting them)")
    } else if scenario.larva_spawners > 0 {
        format!("{label}: {first:.1} larva bodies stepped per measured tick")
    } else {
        format!("{label}: {first:.1} live areas and {second:.1} statuses per measured tick")
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = options_from_args(std::env::args().skip(1))?;
    let mut config: BenchmarkConfig = ron::from_str(SCENARIO_TABLE)?;
    config.search_shadow = options.search_shadow;
    config.ticks = options.ticks.unwrap_or(config.ticks);
    config.repeats = options.repeats.unwrap_or(config.repeats);
    if let Some(pipeline) = options.pipeline {
        for scenario in &mut config.scenarios {
            scenario.pipeline = Some(pipeline);
        }
    }
    if let Some(label) = &options.scenario {
        config
            .scenarios
            .retain(|scenario| scenario.label() == *label);
        if config.scenarios.is_empty() {
            return Err(format!("--scenario {label}: no row of the table has that label").into());
        }
    }
    if let Some(units) = options.units {
        config.scenarios.retain(|scenario| scenario.units == units);
        if config.scenarios.is_empty() {
            return Err(format!("--units {units}: no selected row has that many units").into());
        }
    }
    if let Some(side) = options.map_cells {
        for scenario in &mut config.scenarios {
            scenario.map_cells = side;
        }
    }
    config.structure_spike = options.structure_spike;
    let catalogs = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    println!("| Map | Units | Ticks/s (median of {}) |", config.repeats);
    println!("|---|---:|---:|");
    let mut below = Vec::new();
    let mut loads = Vec::new();
    let mut shadows = Vec::new();
    for scenario in &config.scenarios {
        let mut samples = Vec::with_capacity(config.repeats);
        for _ in 0..config.repeats {
            let (rate, load, shadow) = measure(&config, &catalogs, scenario)?;
            samples.push(rate);
            if let Some(load) = load {
                loads.push(load_line(scenario, load));
            }
            if let (Some(spec), Some(report)) = (config.search_shadow, shadow) {
                shadows.push(shadow_line(&scenario.label(), spec.visit_cap(), &report));
            }
        }
        samples.sort_by(f64::total_cmp);
        let median = samples
            .get(samples.len() / 2)
            .ok_or("scenario table must request at least one repeat")?;
        println!(
            "| {} | {} | {median:.0} |",
            scenario.label(),
            scenario.units
        );
        if options.floor.is_some_and(|floor| *median < floor) {
            below.push(format!(
                "{} with {} units at {median:.0} ticks/s",
                scenario.label(),
                scenario.units
            ));
        }
    }
    // The load (and shadow tally) of each repeat; the simulation is deterministic, so the
    // repeats agree and one line remains. Printed so a reader can check what a row measured.
    loads.dedup();
    shadows.dedup();
    for load in loads.iter().chain(&shadows) {
        println!("\n{load}");
    }
    match options.floor {
        None => Ok(()),
        Some(floor) if below.is_empty() => {
            println!("\nEvery scenario meets the floor of {floor:.0} ticks/s.");
            Ok(())
        }
        Some(floor) => Err(format!(
            "below the floor of {floor:.0} ticks/s (charter §3.1): {}",
            below.join("; ")
        )
        .into()),
    }
}
