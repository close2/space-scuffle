//! External rule loading, injected construction and mutation-safe catalog indexing.
//!
//! Tests read real authored assets, modify complete temporary bundles, and reload
//! them in the same test process. This proves file edits affect gameplay without
//! recompilation while typed failures cannot silently select embedded defaults.

#![allow(clippy::expect_used, clippy::too_many_lines)]

use sim_core::catalog::{CatalogLoadError, RuntimeCatalogs, UnitCatalog};
use sim_core::scenario::{build_world_with_catalogs, PlayerSetup, StartLoadoutCatalog};
use sim_core::{SimCoreError, SimWorld, UpgradeCatalog};
use sim_map::{CliffLevel, GameMap, MapCell, MapFile};
use sim_types::Supply;
use sim_types::{PlayerId, ShapeKind, SimScalar, SimVec2, UnitTypeId};
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn std::error::Error>>;
/// The rule files a bundle holds; `factions.ron` is last so the indices of the others are stable.
const FILES: [&str; 11] = [
    "units.ron",
    "structures.ron",
    "upgrades.ron",
    "movement_rules.ron",
    "statuses.ron",
    "ability_effects.ron",
    "placement_rules.ron",
    "creep_rules.ron",
    "match_rules.ron",
    "factions.ron",
    "faction_derivations.ron",
];

fn catalog_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog")
}

struct Bundle {
    directory: PathBuf,
}

impl Bundle {
    fn new(label: &str) -> Result<Self, std::io::Error> {
        let directory = std::env::temp_dir().join(format!(
            "space-scuffle-catalog-{}-{label}",
            std::process::id()
        ));
        std::fs::create_dir(&directory)?;
        let result = Self { directory };
        result.restore()?;
        Ok(result)
    }

    fn restore(&self) -> Result<(), std::io::Error> {
        for file in FILES {
            std::fs::copy(catalog_directory().join(file), self.directory.join(file))?;
        }
        Ok(())
    }

    fn load(&self) -> Result<RuntimeCatalogs, CatalogLoadError> {
        RuntimeCatalogs::load_from_directory(&self.directory)
    }

    /// Empties this bundle's `faction_derivations.ron`, for a test that edits an authored row in
    /// a way its derived twin's entry cannot follow (a removed weapon its `weapon_names` still
    /// translates): the derived rows are their sources' (`coven_catalog_tests.rs`), so the edit
    /// is proved on the source alone.
    fn without_derivations(&self) -> Result<(), std::io::Error> {
        std::fs::write(
            self.directory.join("faction_derivations.ron"),
            "(format_version: 1, derivations: [])",
        )
    }

    fn finish(self) -> Result<(), std::io::Error> {
        std::fs::remove_dir_all(self.directory)
    }
}

/// Replaces a single complete field value in the actual authored source while
/// respecting quoted commas and nested RON collections. Tests check the parsed result. The field
/// is matched by its whole name, so `fraction` never matches inside `cost_fraction`.
fn replace_first_field(source: &str, field: &str, replacement: &str) -> String {
    let marker = format!("{field}:");
    let start = source
        .match_indices(&marker)
        .find(|(index, _)| {
            source[..*index]
                .chars()
                .next_back()
                .is_none_or(|before| !(before.is_alphanumeric() || before == '_'))
        })
        .map(|(index, _)| index)
        .expect("fixture has requested field")
        + marker.len();
    let mut depth = 0_u32;
    let mut quoted = false;
    let mut escaped = false;
    let end = source[start..]
        .char_indices()
        .find_map(|(offset, character)| {
            if quoted {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '"' {
                    quoted = false;
                }
            } else {
                match character {
                    '"' => quoted = true,
                    '(' | '[' | '{' => depth += 1,
                    // A field value ends at its comma, or at the close of the struct holding
                    // it when it is the last field and written without a trailing comma.
                    ',' | ')' | ']' | '}' if depth == 0 => return Some(start + offset),
                    ')' | ']' | '}' => depth -= 1,
                    _ => {}
                }
            }
            None
        })
        .expect("fixture field has a terminating comma or closing bracket");
    format!("{} {replacement}{}", &source[..start], &source[end..])
}

fn duplicate_definitions(source: &str, field: &str, modify: impl FnOnce(&str) -> String) -> String {
    let marker = source
        .find(&format!("{field}:"))
        .expect("root collection exists");
    let start = marker + source[marker..].find('[').expect("root sequence exists") + 1;
    let end = source.rfind(']').expect("root sequence closes last");
    let definitions = &source[start..end];
    format!(
        "{}{}{}{}",
        &source[..start],
        definitions,
        modify(definitions),
        &source[end..]
    )
}

fn empty_map() -> Result<GameMap, sim_map::MapError> {
    GameMap::new(16, 16, MapCell::default_ground(CliffLevel(0)))
}

#[test]
fn same_binary_reload_uses_edited_external_vitals_and_upgrades() -> TestResult {
    let bundle = Bundle::new("reload")?;
    let original = bundle.load()?;
    let unit_text = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    std::fs::write(
        bundle.directory.join(FILES[0]),
        replace_first_field(&unit_text, "max_hp", "4321.0"),
    )?;
    let upgrade_text = std::fs::read_to_string(bundle.directory.join(FILES[2]))?;
    std::fs::write(
        bundle.directory.join(FILES[2]),
        replace_first_field(&upgrade_text, "research_ticks", "4321"),
    )?;
    let modified = bundle.load()?;
    let changed = original
        .units
        .archetypes()
        .find(|archetype| {
            modified
                .units
                .get(archetype.unit_type_id)
                .is_ok_and(|loaded| loaded.max_hp != archetype.max_hp)
        })
        .expect("edited source must change one loaded archetype");
    let unit_type = changed.unit_type_id;
    let old_hp = changed.max_hp;
    let upgrade = modified
        .upgrades
        .upgrades()
        .find(|definition| {
            original
                .upgrades
                .get_by_id(definition.upgrade_id)
                .is_some_and(|old| old.research_ticks != definition.research_ticks)
        })
        .expect("edited source must change one loaded upgrade");
    let upgrade_id = upgrade.upgrade_id;
    assert_eq!(upgrade.research_ticks, 4321);
    let mut old_world =
        SimWorld::with_catalogs(empty_map()?, 7, original.units, original.upgrades)?;
    let mut new_world =
        SimWorld::with_catalogs(empty_map()?, 7, modified.units, modified.upgrades)?;
    let old_entity = old_world.spawn_unit(unit_type, PlayerId(0), SimVec2::ZERO)?;
    let new_entity = new_world.spawn_unit(unit_type, PlayerId(0), SimVec2::ZERO)?;
    assert_eq!(old_world.entities[&old_entity].hp, old_hp);
    assert_eq!(
        new_world.entities[&new_entity].hp,
        SimScalar::from_i32(4321)
    );
    assert_eq!(
        new_world
            .upgrade_catalog
            .get_by_id(upgrade_id)
            .expect("injected upgrade exists")
            .research_ticks,
        4321
    );
    assert_ne!(old_world.compute_checksum(), new_world.compute_checksum());
    bundle.finish()?;
    Ok(())
}

#[test]
fn injected_scenario_resolves_loadout_against_supplied_catalog() -> TestResult {
    let mut catalogs = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let loadouts = StartLoadoutCatalog::load(catalog_directory().join("start_loadouts.ron"))?;
    let loadout = loadouts
        .loadouts
        .first()
        .expect("real loadouts catalog is nonempty");
    let entry = loadout
        .units
        .iter()
        .find(|entry| entry.count > 0)
        .expect("loadout has mobile units");
    let unit_type = catalogs
        .units
        .id_by_slug(&entry.slug)
        .expect("authored loadout resolves");
    catalogs.units.get_mut(unit_type)?.max_hp = SimScalar::from_i32(4321);
    let doc = MapFile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/maps/default_arena.scmap.ron"),
    )?
    .decode()?;
    let players: Vec<_> = doc
        .start_locations
        .iter()
        .map(|start| PlayerSetup {
            player_slot: start.player_slot,
            loadout_slug: loadout.slug.clone(),
        })
        .collect();
    let a = build_world_with_catalogs(
        &doc,
        &loadouts,
        &players,
        77,
        catalogs.units.clone(),
        catalogs.upgrades.clone(),
    )?;
    let b = build_world_with_catalogs(
        &doc,
        &loadouts,
        &players,
        77,
        catalogs.units,
        catalogs.upgrades,
    )?;
    let spawned: Vec<_> = a
        .entities
        .values()
        .filter(|entity| entity.unit_type_id == unit_type)
        .collect();
    assert!(
        !spawned.is_empty(),
        "actual scenario must spawn the selected loadout unit"
    );
    assert!(spawned
        .iter()
        .all(|entity| entity.hp == SimScalar::from_i32(4321)));
    assert_eq!(a.entities, b.entities);
    assert_eq!(a.compute_checksum(), b.compute_checksum());
    assert_eq!(a.last_checksum, a.compute_checksum());
    Ok(())
}

#[test]
fn missing_and_malformed_selected_files_fail_with_exact_path() -> TestResult {
    let bundle = Bundle::new("failures")?;
    for file in FILES {
        let path = bundle.directory.join(file);
        std::fs::remove_file(&path)?;
        assert!(
            matches!(bundle.load(), Err(CatalogLoadError::Io { path: failed, source }) if failed == path && source.kind() == std::io::ErrorKind::NotFound)
        );
        bundle.restore()?;
        std::fs::write(&path, "(malformed:")?;
        assert!(
            matches!(bundle.load(), Err(CatalogLoadError::Invalid { path: failed, source: SimCoreError::RonDeserializationError(_) }) if failed == path)
        );
        bundle.restore()?;
    }
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-19-footprint-flags` WP1 (charter §3.3, C6): `placement_rules.ron` is read at run
/// time, so an edited ring changes the loaded reach without recompiling.
#[test]
fn an_edited_placement_rule_changes_the_loaded_reach() -> TestResult {
    let bundle = Bundle::new("placement-rules")?;
    let shipped = bundle.load()?;
    let reach = |catalogs: &RuntimeCatalogs| {
        catalogs
            .units
            .placement_rules()
            .reach(sim_types::ResourceKind::Mineral)
            .map(|reach| reach.cells.len())
    };
    assert_eq!(reach(&shipped), Some(52));
    let path = bundle.directory.join(FILES[6]);
    let text = std::fs::read_to_string(&path)?;
    let start = text.find("(kind: Mineral,").ok_or("the mineral ring")?;
    let removal = start
        + text[start..]
            .find("remove_when_empty: ")
            .ok_or("its removal flag")?;
    let end = removal + text[removal..].find("),").ok_or("its end")? + "),".len();
    let edited = format!(
        "{}(kind: Mineral, applies: [NearResources], anchor: (0, 0), rows: [\"x\"], \
         shape: Box(half_width: 0.5, half_height: 0.5, chamfer: 0.0), \
         remove_when_empty: true, \
         harvest_time_ticks: 50, harvest_amount: 5, return_delay_ticks: 0, handoff_ticks: 0),{}",
        &text[..start],
        &text[end..]
    );
    std::fs::write(&path, edited)?;
    assert_eq!(reach(&bundle.load()?), Some(1));
    std::fs::write(&path, text.replace("anchor: (3, 3)", "anchor: (0, 0)"))?;
    assert!(matches!(
        bundle.load(),
        Err(CatalogLoadError::Invalid { path: failed, source: SimCoreError::CatalogInvalidValue { .. } }) if failed == path
    ));
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-20-resource-footprints` WP2 (charter §3.3, C6): the resource footprints are read
/// at run time, so an edited shape or removal flag changes the loaded table without recompiling.
#[test]
fn an_edited_resource_footprint_changes_the_loaded_table() -> TestResult {
    let bundle = Bundle::new("resource-footprints")?;
    let footprint = |catalogs: &RuntimeCatalogs| {
        catalogs
            .units
            .placement_rules()
            .resource_footprints()
            .get(sim_types::ResourceKind::Mineral)
            .copied()
    };
    let shipped = footprint(&bundle.load()?).ok_or("the shipped mineral footprint")?;
    assert_eq!(shipped.cells, (0, 0, 2, 1));
    assert!(shipped.remove_when_empty);
    let path = bundle.directory.join(FILES[6]);
    let text = std::fs::read_to_string(&path)?;
    let narrower = text.replace(
        "shape: Box(half_width: 1.0, half_height: 0.5, chamfer: 0.0), remove_when_empty: true",
        "shape: Box(half_width: 0.75, half_height: 0.5, chamfer: 0.25), remove_when_empty: false",
    );
    assert_ne!(narrower, text, "the shipped mineral shape is the 2 x 1 box");
    std::fs::write(&path, narrower)?;
    let edited = footprint(&bundle.load()?).ok_or("the edited mineral footprint")?;
    assert_eq!(
        edited.shape,
        sim_types::FootprintShape::Box {
            half_width_q: 3,
            half_height_q: 2,
            chamfer_q: 1
        }
    );
    assert!(!edited.remove_when_empty);
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-22-harvest-timing` WP1 (charter §3.3, C6): a resource's harvest time and amount
/// are read from `placement_rules.ron` at run time, so an edited mineral row changes how long a
/// worker gathers and what it carries without recompiling.
#[test]
fn an_edited_resource_harvest_changes_the_gather() -> TestResult {
    let bundle = Bundle::new("resource-harvest")?;
    let shipped = bundle.load()?;
    let shipped_harvest = *shipped
        .units
        .placement_rules()
        .harvest(sim_types::ResourceKind::Mineral)
        .ok_or("the shipped mineral harvest")?;
    let path = bundle.directory.join(FILES[6]);
    let text = std::fs::read_to_string(&path)?;
    let row = text.find("(kind: Mineral,").ok_or("the mineral row")?;
    let (time, amount) = (
        shipped_harvest.time_ticks + 13,
        shipped_harvest.amount.saturating_sub(2).max(1),
    );
    let tail = replace_first_field(&text[row..], "harvest_time_ticks", &time.to_string());
    let tail = replace_first_field(&tail, "harvest_amount", &amount.to_string());
    std::fs::write(&path, format!("{}{tail}", &text[..row]))?;
    let edited = bundle.load()?;
    bundle.finish()?;
    let harvest = *edited
        .units
        .placement_rules()
        .harvest(sim_types::ResourceKind::Mineral)
        .ok_or("the edited mineral harvest")?;
    assert_eq!((harvest.time_ticks, harvest.amount), (time, amount));
    assert_ne!(harvest, shipped_harvest);

    let side = 32_u32;
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (side * side) as usize];
    let mineral = sim_map::ResourceNode {
        pos: SimVec2::new(SimScalar::from_num(16.5), SimScalar::from_num(8.5)),
        kind: sim_types::ResourceKind::Mineral,
        remaining: 1_000,
        cell: (16, 8),
        placed: None,
    };
    let map = GameMap::from_cells(side, side, cells, vec![mineral], Vec::new())?;
    let mut world = SimWorld::with_catalogs(map, 7, edited.units, edited.upgrades)?;
    let worker_type = world
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.harvester.is_some())
        .ok_or("a harvester")?
        .unit_type_id;
    let hall_type = world
        .catalog
        .archetypes()
        .find(|arch| arch.is_resource_dropoff && arch.requires_structures.is_empty())
        .ok_or("a depot")?
        .unit_type_id;
    world.spawn_structure(hall_type, PlayerId(0), 4, 6)?;
    let worker = world.spawn_unit(
        worker_type,
        PlayerId(0),
        SimVec2::new(SimScalar::from_num(12.5), SimScalar::from_num(8.5)),
    )?;
    let step = |world: &mut SimWorld, commands: Vec<sim_types::PlayerCommand>| {
        let tick = world.current_tick;
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands,
            state_checksum: None,
        });
    };
    step(
        &mut world,
        vec![sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![worker],
            order: sim_types::UnitOrder::Harvest {
                target: sim_types::ResourceNodeId(0),
            },
            queue: false,
        }],
    );
    let mut started = None;
    for _ in 0..600 {
        step(&mut world, Vec::new());
        let entity = &world.entities[&worker];
        if started.is_none() && entity.task.gather_ticks > 0 {
            started = Some(world.current_tick);
        }
        if let Some(cargo) = entity.cargo {
            let started = started.ok_or("the gather started before the cargo")?;
            assert_eq!(world.current_tick - started, u32::from(time));
            assert_eq!(cargo.amount, amount);
            assert_eq!(world.map.resources()[0].remaining, 1_000 - amount);
            return Ok(());
        }
    }
    Err("the worker never gathered".into())
}

/// Plan `2026-11-22-harvest-timing` D-3: the worker's harvester capability names no harvest
/// numbers (they are the resource's), so a units catalog still naming the old per-worker fields
/// is refused, not silently ignored.
#[test]
fn a_harvester_naming_a_harvest_field_is_refused() -> TestResult {
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    assert!(units.contains("harvester: Some((acquire_radius:"));
    for field in ["harvest_capacity: 5", "harvest_rate_ticks: 50"] {
        let edited = units.replacen(
            "harvester: Some((acquire_radius:",
            &format!("harvester: Some(({field}, acquire_radius:"),
            1,
        );
        let result = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &edited);
        let name = field.split(':').next().ok_or("a field name")?;
        assert!(
            matches!(&result, Err(SimCoreError::RonDeserializationError(message)) if message.contains(name)),
            "{field}: {result:?}"
        );
    }
    Ok(())
}

/// Plan `2026-11-23-harvest-occupancy` D-4: both acquire fields are required, so a harvester row
/// without one fails to load with the deserialization error naming it.
#[test]
fn a_harvester_without_its_acquire_fields_is_refused() -> TestResult {
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    let row = units
        .find("harvester: Some((acquire_radius:")
        .ok_or("a harvester row")?;
    let end = row + units[row..].find("))").ok_or("the row's end")? + 2;
    for (missing, replacement) in [
        ("acquire_radius", "harvester: Some((acquires: [Mineral]))"),
        ("acquires", "harvester: Some((acquire_radius: 10.0))"),
    ] {
        let edited = format!("{}{replacement}{}", &units[..row], &units[end..]);
        let result = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &edited);
        assert!(
            matches!(&result, Err(SimCoreError::RonDeserializationError(message)) if message.contains(missing)),
            "{missing}: {result:?}"
        );
    }
    Ok(())
}

/// Sets every harvester row's `acquire_radius` in `units` to `radius`.
fn with_acquire_radius(units: &str, radius: &str) -> String {
    let marker = "harvester: Some((acquire_radius: ";
    let mut out = String::with_capacity(units.len());
    let mut rest = units;
    while let Some(at) = rest.find(marker) {
        let value = at + marker.len();
        let end = value
            + rest[value..]
                .find(',')
                .expect("the radius ends with a comma");
        out.push_str(&rest[..value]);
        out.push_str(radius);
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// What a worker does when its only field runs dry: the first step's event, if it ended its
/// order, or the node it moved on to. One field of one load beside the hall and a second field
/// about 6 world units from where the worker stands when it finds the first empty.
fn exhaustion_outcome(
    catalogs: RuntimeCatalogs,
) -> Result<
    Result<sim_types::ResourceNodeId, sim_core::economy::TaskEventKind>,
    Box<dyn std::error::Error>,
> {
    let amount = catalogs
        .units
        .placement_rules()
        .harvest(sim_types::ResourceKind::Mineral)
        .ok_or("the mineral harvest")?
        .amount;
    let field = |cell: (u32, u32), remaining: u32| sim_map::ResourceNode {
        pos: SimVec2::new(
            SimScalar::from_num(cell.0) + SimScalar::HALF,
            SimScalar::from_num(cell.1) + SimScalar::HALF,
        ),
        kind: sim_types::ResourceKind::Mineral,
        remaining,
        cell,
        placed: None,
    };
    let side = 32_u32;
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (side * side) as usize];
    let map = GameMap::from_cells(
        side,
        side,
        cells,
        vec![field((14, 8), amount), field((14, 13), 1_000)],
        Vec::new(),
    )?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    let worker_type = world
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.harvester.is_some())
        .ok_or("a harvester")?
        .unit_type_id;
    let hall_type = world
        .catalog
        .archetypes()
        .find(|arch| arch.is_resource_dropoff && arch.requires_structures.is_empty())
        .ok_or("a depot")?
        .unit_type_id;
    world.spawn_structure(hall_type, PlayerId(0), 4, 6)?;
    let worker = world.spawn_unit(
        worker_type,
        PlayerId(0),
        SimVec2::new(SimScalar::from_num(11.5), SimScalar::from_num(8.5)),
    )?;
    let mut commands = vec![sim_types::PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![worker],
        order: sim_types::UnitOrder::Harvest {
            target: sim_types::ResourceNodeId(0),
        },
        queue: false,
    }];
    for _ in 0..1_000 {
        let tick = world.current_tick;
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
        if let Some(event) = world.task_events().first() {
            return Ok(Err(event.kind.clone()));
        }
        if let Some(sim_types::UnitOrder::Harvest { target }) =
            world.entities[&worker].order_queue.front()
        {
            if target.0 != 0 {
                return Ok(Ok(*target));
            }
        }
    }
    Err("the worker neither moved on nor ended its order".into())
}

/// The take ticks of the showcase's near geyser (10, 1) in a 3,000-tick window after 750 ticks of
/// warm-up, with three workers of slot 0 on it and `catalogs` loaded.
fn near_geyser_takes(catalogs: RuntimeCatalogs) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/maps/showcase_canyon.scmap.ron");
    let doc = MapFile::from_ron_str(&std::fs::read_to_string(path)?)?.decode()?;
    let start = doc
        .start_locations
        .iter()
        .find(|s| s.player_slot == 0)
        .ok_or("slot 0")?
        .cell;
    let mut world =
        SimWorld::with_catalogs(doc.to_game_map()?, 7, catalogs.units, catalogs.upgrades)?;
    let find = |test: &dyn Fn(&sim_core::UnitArchetype) -> bool| {
        world
            .catalog
            .archetypes()
            .find(|arch| test(arch))
            .map(|arch| arch.unit_type_id)
    };
    let worker_type = find(&|arch| arch.capabilities.harvester.is_some()).ok_or("a harvester")?;
    let hall_type = find(&|arch| arch.is_resource_dropoff && arch.requires_structures.is_empty())
        .ok_or("a depot")?;
    let extractor_type = find(&|arch| arch.capabilities.is_gas_extractor).ok_or("an extractor")?;
    world.spawn_structure(hall_type, PlayerId(0), start.0, start.1)?;
    world.spawn_structure(extractor_type, PlayerId(0), 9, 0)?;
    let geyser = (0_u32..)
        .zip(world.map.resources())
        .find(|(_, n)| n.kind == sim_types::ResourceKind::Gas && n.cell == (10, 1))
        .map(|(i, _)| sim_types::ResourceNodeId(i))
        .ok_or("the near geyser")?;
    let at = SimVec2::new(
        SimScalar::from_num(start.0 + 6),
        SimScalar::from_num(start.1 + 6),
    );
    let crew = (0..3)
        .map(|_| world.spawn_unit(worker_type, PlayerId(0), at))
        .collect::<Result<Vec<_>, _>>()?;
    let mut commands = vec![sim_types::PlayerCommand {
        player_id: PlayerId(0),
        entities: crew,
        order: sim_types::UnitOrder::Harvest { target: geyser },
        queue: false,
    }];
    let mut last = world.map.resources()[geyser.0 as usize].remaining;
    let mut takes = Vec::new();
    for tick in 0..3_750 {
        let now = world.current_tick;
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(now),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
        let remaining = world.map.resources()[geyser.0 as usize].remaining;
        if remaining < last && tick >= 750 {
            takes.push(world.current_tick);
        }
        last = remaining;
    }
    Ok(takes)
}

/// Plan `2026-11-23-harvest-handoff` WP2 (charter §3.3, C6): each resource's hand-off is read from
/// `placement_rules.ron` at run time. A copy of the shipped catalog with `handoff_ticks: 0` on
/// both rows loads in the same binary, and three workers on the showcase's near geyser are then
/// taken every gas `time_ticks`, `amount × 1,500 / time` a minute, where the shipped catalog
/// takes it every `time_ticks + handoff_ticks`.
#[test]
fn an_edited_handoff_changes_the_saturated_period() -> TestResult {
    let bundle = Bundle::new("handoff")?;
    let shipped = bundle.load()?;
    let gas = *shipped
        .units
        .placement_rules()
        .harvest(sim_types::ResourceKind::Gas)
        .ok_or("the shipped gas harvest")?;
    assert!(gas.handoff_ticks > 0, "the shipped gas row hands off");
    let path = bundle.directory.join(FILES[6]);
    let text = std::fs::read_to_string(&path)?;
    let mut edited = String::new();
    let mut rest = text.as_str();
    let mut rows = 0;
    while let Some(row) = rest.find("(kind: ") {
        let next = rest[row + 1..]
            .find("(kind: ")
            .map_or(rest.len(), |at| row + 1 + at);
        edited.push_str(&rest[..row]);
        edited.push_str(&replace_first_field(&rest[row..next], "handoff_ticks", "0"));
        rest = &rest[next..];
        rows += 1;
    }
    edited.push_str(rest);
    assert_eq!(rows, 2, "one row per resource kind");
    std::fs::write(&path, edited)?;
    let zero = bundle.load()?;
    bundle.finish()?;
    for kind in [
        sim_types::ResourceKind::Mineral,
        sim_types::ResourceKind::Gas,
    ] {
        let harvest = zero
            .units
            .placement_rules()
            .harvest(kind)
            .ok_or("the edited harvest")?;
        assert_eq!(harvest.handoff_ticks, 0, "{kind:?}");
    }
    let periods = |takes: &[u32]| {
        takes
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .collect::<std::collections::BTreeSet<_>>()
    };
    let with = near_geyser_takes(shipped)?;
    let without = near_geyser_takes(zero)?;
    assert!(with.len() > 50 && without.len() > 50);
    assert_eq!(
        periods(&with),
        [u32::from(gas.time_ticks) + u32::from(gas.handoff_ticks)].into()
    );
    assert_eq!(periods(&without), [u32::from(gas.time_ticks)].into());
    Ok(())
}

/// Plan `2026-11-23-harvest-occupancy` D-4 (charter §3.3, C6): the acquire radius is read from
/// `units.ron` at run time. With the shipped radius an exhausted field's worker moves on to the
/// second field; the same binary with a radius below the distance to it ends the order instead.
#[test]
fn an_edited_acquire_radius_changes_the_next_field() -> TestResult {
    let bundle = Bundle::new("acquire-radius")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    std::fs::write(&path, with_acquire_radius(&text, "2.0"))?;
    let edited = bundle.load()?;
    bundle.finish()?;
    let radius = |catalogs: &RuntimeCatalogs| {
        catalogs
            .units
            .archetypes()
            .find_map(|arch| arch.capabilities.harvester)
            .map(|spec| spec.acquire_radius)
    };
    assert_eq!(radius(&edited), Some(SimScalar::from_num(2)));
    assert_ne!(radius(&shipped), radius(&edited));
    assert_eq!(
        exhaustion_outcome(shipped)?,
        Ok(sim_types::ResourceNodeId(1))
    );
    assert_eq!(
        exhaustion_outcome(edited)?,
        Err(sim_core::economy::TaskEventKind::ResourceExhausted)
    );
    Ok(())
}

#[test]
fn authored_identity_conflicts_and_narrowing_errors_are_typed() -> TestResult {
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    let structures = std::fs::read_to_string(catalog_directory().join(FILES[1]))?;
    let base = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &units)?;
    let first = base.archetypes().next().expect("unit catalog nonempty");
    let duplicated = duplicate_definitions(&units, "units", str::to_owned);
    assert!(matches!(
        UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &duplicated),
        Err(SimCoreError::CatalogDuplicateId { .. })
    ));
    let duplicate_slug = duplicate_definitions(&units, "units", |definitions| {
        let changed_id = replace_first_field(definitions, "unit_type_id", &u16::MAX.to_string());
        replace_first_field(
            &changed_id,
            "slug",
            &format!("{:?}", first.slug.to_ascii_uppercase()),
        )
    });
    assert!(matches!(
        UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &duplicate_slug),
        Err(SimCoreError::CatalogDuplicateSlug { .. })
    ));
    let cross_id = replace_first_field(
        &structures,
        "structure_type_id",
        &first.unit_type_id.0.to_string(),
    );
    assert!(matches!(
        UnitCatalog::from_ron_str_bundle(&sim_fixtures::shipped_factions(), &units, &cross_id),
        Err(SimCoreError::CatalogDuplicateId { .. })
    ));
    let cross_slug = replace_first_field(
        &structures,
        "slug",
        &format!("{:?}", first.slug.to_ascii_uppercase()),
    );
    assert!(matches!(
        UnitCatalog::from_ron_str_bundle(&sim_fixtures::shipped_factions(), &units, &cross_slug),
        Err(SimCoreError::CatalogDuplicateSlug { .. })
    ));
    for (field, value) in [
        ("structure_type_id", "65536"),
        ("footprint", "(0, 5)"),
        ("footprint", "(5, 256)"),
        ("slug", "\"  \""),
    ] {
        let invalid = replace_first_field(&structures, field, value);
        assert!(
            matches!(UnitCatalog::from_ron_str_bundle(&sim_fixtures::shipped_factions(), &units, &invalid), Err(SimCoreError::CatalogInvalidValue { field: reported, .. }) if reported == field)
        );
    }
    let invalid_slug = replace_first_field(&units, "slug", "\"\"");
    assert!(matches!(
        UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &invalid_slug),
        Err(SimCoreError::CatalogInvalidValue { .. })
    ));
    Ok(())
}

#[test]
fn invalid_numbers_fail_before_fixed_point_conversion_with_file_context() -> TestResult {
    let bundle = Bundle::new("numbers")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    for (field, value) in [
        ("max_hp", "NaN"),
        ("max_speed", "inf"),
        ("max_hp", "2147483648.0"),
        ("max_hp", "-2147483904.0"),
        ("base_damage", "NaN"),
        ("fraction", "inf"),
        ("hp_cost", "NaN"),
        ("turn_rate_deg_per_tick", "NaN"),
        ("firing_arc_deg", "inf"),
        ("projectile_speed", "Some(inf)"),
    ] {
        std::fs::write(
            bundle.directory.join(FILES[0]),
            replace_first_field(&units, field, value),
        )?;
        match bundle.load() {
            Err(CatalogLoadError::Invalid {
                path,
                source:
                    SimCoreError::CatalogInvalidValue {
                        field: reported, ..
                    },
            }) => {
                assert_eq!(path, bundle.directory.join(FILES[0]));
                assert!(
                    reported.ends_with(field),
                    "expected {field}, got {reported}"
                );
            }
            other => {
                return Err(
                    format!("expected typed invalid numeric field {field}, got {other:?}").into(),
                )
            }
        }
    }
    for (field, value) in [
        ("energy_cost_per_second", "NaN"),
        ("sight_radius_override", "Some(inf)"),
    ] {
        // Insert the field into the first authored mode that does not author it, preserving
        // the complete bundle.
        let at = first_mode_without(&units, field).ok_or("a mode without the field")?;
        let changed = format!(
            "{}{}",
            &units[..at],
            replace_first_field(
                &units[at..],
                "mode_name",
                &format!("\"fixture-mode\", {field}: {value}"),
            )
        );
        std::fs::write(bundle.directory.join(FILES[0]), changed)?;
        assert!(matches!(bundle.load(), Err(CatalogLoadError::Invalid {
            source: SimCoreError::CatalogInvalidValue { field: reported, .. }, ..
        }) if reported.ends_with(field)));
    }
    bundle.restore()?;
    let structures = std::fs::read_to_string(bundle.directory.join(FILES[1]))?;
    std::fs::write(
        bundle.directory.join(FILES[1]),
        replace_first_field(&structures, "max_hp", "2147483648.0"),
    )?;
    assert!(
        matches!(bundle.load(), Err(CatalogLoadError::Invalid { path, source: SimCoreError::CatalogInvalidValue { .. } }) if path == bundle.directory.join(FILES[1]))
    );
    bundle.finish()?;
    Ok(())
}

#[test]
fn structure_additions_are_atomic_on_a_late_identity_error() -> TestResult {
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    let structures = std::fs::read_to_string(catalog_directory().join(FILES[1]))?;
    let mut catalog = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &units)?;
    let original = catalog.clone();
    let duplicated = duplicate_definitions(&structures, "structures", str::to_owned);
    assert!(matches!(
        catalog.load_structures_from_ron_str(&duplicated),
        Err(SimCoreError::CatalogDuplicateId { .. })
    ));
    assert!(catalog.archetypes().eq(original.archetypes()));
    for archetype in original.archetypes() {
        assert_eq!(catalog.get_by_slug(&archetype.slug), Some(archetype));
    }
    Ok(())
}

#[test]
fn upgrade_duplicates_fail_and_sparse_ids_do_not_require_dense_storage() -> TestResult {
    let source = std::fs::read_to_string(catalog_directory().join(FILES[2]))?;
    let duplicated = duplicate_definitions(&source, "upgrades", str::to_owned);
    assert!(matches!(
        UpgradeCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &duplicated),
        Err(SimCoreError::CatalogDuplicateId {
            kind: "upgrade",
            ..
        })
    ));
    let duplicated_slug = duplicate_definitions(&source, "upgrades", |definitions| {
        replace_first_field(definitions, "upgrade_id", &u32::MAX.to_string())
    });
    assert!(matches!(
        UpgradeCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &duplicated_slug),
        Err(SimCoreError::CatalogDuplicateSlug {
            kind: "upgrade",
            ..
        })
    ));
    let sparse = replace_first_field(&source, "upgrade_id", &u32::MAX.to_string());
    let catalog = UpgradeCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &sparse)?;
    assert!(catalog.get_by_id(u32::MAX).is_some());
    assert!(catalog
        .upgrades()
        .map(|upgrade| upgrade.upgrade_id)
        .is_sorted());
    Ok(())
}

#[test]
fn slug_index_tracks_mutations_clones_and_storage_identity() -> TestResult {
    let loaded = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let template = loaded
        .units
        .archetypes()
        .next()
        .expect("catalog contains an archetype")
        .clone();
    let mut catalog = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), "(units: [])")?;
    for (id, slug) in [
        (3, "fixture-gamma"),
        (2, "fixture-beta"),
        (1, "fixture-alpha"),
    ] {
        let mut definition = template.clone();
        definition.unit_type_id = UnitTypeId(id);
        definition.slug = slug.to_owned();
        catalog.register(definition);
    }
    let cold_clone = catalog.clone();
    assert_eq!(catalog.id_by_slug("FIXTURE-BETA"), Some(UnitTypeId(2)));
    assert_eq!(cold_clone.id_by_slug("fixture-alpha"), Some(UnitTypeId(1)));
    assert!(catalog.get_by_slug("absent-fixture").is_none());
    let warm_clone = catalog.clone();
    assert_eq!(warm_clone.id_by_slug("fixture-gamma"), Some(UnitTypeId(3)));
    catalog.get_mut(UnitTypeId(2))?.slug = "fixture-renamed".to_owned();
    assert!(catalog.get_by_slug("fixture-beta").is_none());
    assert_eq!(catalog.id_by_slug("FIXTURE-RENAMED"), Some(UnitTypeId(2)));
    assert_eq!(warm_clone.id_by_slug("fixture-beta"), Some(UnitTypeId(2)));
    catalog.get_mut(UnitTypeId(2))?.unit_type_id = UnitTypeId(99);
    assert_eq!(
        catalog
            .get_by_slug("fixture-renamed")
            .expect("index uses storage slot")
            .unit_type_id,
        UnitTypeId(99)
    );
    let mut replacement = template.clone();
    replacement.unit_type_id = UnitTypeId(2);
    replacement.slug = "fixture-replacement".to_owned();
    catalog.register(replacement);
    assert!(catalog.get_by_slug("fixture-renamed").is_none());
    assert_eq!(
        catalog.id_by_slug("fixture-replacement"),
        Some(UnitTypeId(2))
    );
    catalog.get_mut(UnitTypeId(3))?.slug = "FIXTURE-ALPHA".to_owned();
    assert_eq!(
        catalog.id_by_slug("fixture-alpha"),
        Some(UnitTypeId(1)),
        "legacy duplicate slugs resolve by lowest storage slot"
    );
    assert_eq!(
        catalog
            .archetypes()
            .map(|a| a.unit_type_id)
            .collect::<Vec<_>>(),
        [UnitTypeId(1), UnitTypeId(2), UnitTypeId(3)]
    );
    Ok(())
}

/// The shipped structures with every authored `scan_range` line removed, then `scan_range`
/// written after the `sight_radius` of each definition for which `scan_of(armed)` gives a value
/// (`armed`: the definition has a ground or an air weapon).
fn structures_with_scan(
    scan_of: impl Fn(bool) -> Option<&'static str>,
) -> Result<String, std::io::Error> {
    const OPENING: &str = "\n        (\n            structure_type_id";
    let shipped = std::fs::read_to_string(catalog_directory().join(FILES[1]))?;
    let mut stripped = String::new();
    for line in shipped
        .lines()
        .filter(|line| !line.trim_start().starts_with("scan_range:"))
    {
        stripped.push_str(line);
        stripped.push('\n');
    }
    let mut definitions = stripped.split(OPENING);
    let mut source = definitions.next().unwrap_or_default().to_owned();
    for definition in definitions {
        source.push_str(OPENING);
        let armed = definition.contains("_weapon: Some(");
        match scan_of(armed) {
            Some(value) => {
                let sight = definition
                    .find("sight_radius:")
                    .expect("every structure has a sight radius");
                let line_end = sight + definition[sight..].find('\n').expect("the line ends") + 1;
                source.push_str(&definition[..line_end]);
                source.push_str("            scan_range: ");
                source.push_str(value);
                source.push_str(",\n");
                source.push_str(&definition[line_end..]);
            }
            None => source.push_str(definition),
        }
    }
    Ok(source)
}

/// B-12 (combat alignment WP14 Amendment 7): an armed structure scans to its authored
/// `scan_range` (the reference of audit §11.3), not to its sight radius.
#[test]
fn an_armed_structure_scans_to_its_authored_range() -> TestResult {
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    let structures = structures_with_scan(|armed| armed.then_some("Some(4.25)"))?;
    let catalog =
        UnitCatalog::from_ron_str_bundle(&sim_fixtures::shipped_factions(), &units, &structures)?;
    let armed: Vec<_> = catalog
        .archetypes()
        .filter(|archetype| {
            matches!(archetype.shape, ShapeKind::BuildingDome { .. })
                && (archetype.ground_weapon.is_some() || archetype.air_weapon.is_some())
        })
        .collect();
    assert!(
        !armed.is_empty(),
        "the shipped catalog has armed structures"
    );
    for archetype in armed {
        assert_eq!(
            archetype.scan_range,
            SimScalar::from_num(4.25),
            "{} scans to its authored range",
            archetype.slug
        );
    }
    Ok(())
}

/// B-12: `scan_range` is required on a structure with a weapon and refused on one without.
#[test]
fn a_structure_scan_range_is_required_exactly_when_it_is_armed() -> TestResult {
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    let armed_without = structures_with_scan(|_| None)?;
    let unarmed_with =
        structures_with_scan(|armed| Some(if armed { "Some(7.0)" } else { "Some(5.0)" }))?;
    for structures in [armed_without, unarmed_with] {
        let result = UnitCatalog::from_ron_str_bundle(
            &sim_fixtures::shipped_factions(),
            &units,
            &structures,
        );
        assert!(
            matches!(&result, Err(SimCoreError::CatalogInvalidValue { field, .. }) if field == "scan_range"),
            "{:?}",
            result.as_ref().err()
        );
    }
    Ok(())
}

/// Plan `2026-11-10-spellcaster-mechanics` D-3: the spell tables are read at run time. Raising
/// the first damage node of `ability_effects.ron` (the storm's initial damage) in a copied bundle
/// changes what a storm deals, with no recompilation.
#[test]
fn an_edited_effect_value_changes_a_storm_without_recompiling() -> TestResult {
    let bundle = Bundle::new("spell")?;
    let effects = std::fs::read_to_string(bundle.directory.join(FILES[5]))?;
    std::fs::write(
        bundle.directory.join(FILES[5]),
        replace_first_field(&effects, "amount", "25.0"),
    )?;
    let mut losses = Vec::new();
    for catalogs in [
        RuntimeCatalogs::load_from_directory(catalog_directory())?,
        bundle.load()?,
    ] {
        let mut world =
            SimWorld::with_catalogs(empty_map()?, 7, catalogs.units, catalogs.upgrades)?;
        world.research_upgrade(PlayerId(0), "psionic_storm")?;
        let (caster_kind, index) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let index = archetype.abilities.iter().position(|ability| {
                    matches!(&ability.effect, sim_types::AbilityEffectSpec::Effect(key) if key == "psionic_storm")
                })?;
                Some((archetype.unit_type_id, u8::try_from(index).ok()?))
            })
            .ok_or("a shipped storm caster")?;
        let victim_kind = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.max_hp > SimScalar::from_i32(30)
                    && archetype.max_shields == SimScalar::ZERO
                    && archetype.default_locomotion.max_speed > SimScalar::ZERO
            })
            .ok_or("a unit without shields")?
            .unit_type_id;
        let caster = world.spawn_unit(caster_kind, PlayerId(0), SimVec2::from_i32(10, 10))?;
        world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_i32(200);
        let victim = world.spawn_unit(victim_kind, PlayerId(1), SimVec2::from_i32(15, 10))?;
        let before = world.entities[&victim].hp;
        assert!(world.execute_ability(caster, index, Some(SimVec2::from_i32(15, 10)), None));
        losses.push(before - world.entities[&victim].hp);
    }
    assert_eq!(
        losses,
        [SimScalar::from_i32(10), SimScalar::from_i32(25)],
        "the shipped initial damage, then the edited one"
    );
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-10-spellcaster-mechanics` D-3, WP3: shortening Abduct's flight in a copied
/// `ability_effects.ron` shortens the pull, with no recompilation.
#[test]
fn an_edited_flight_changes_an_abduct_without_recompiling() -> TestResult {
    let bundle = Bundle::new("abduct")?;
    let effects = std::fs::read_to_string(bundle.directory.join(FILES[5]))?;
    std::fs::write(
        bundle.directory.join(FILES[5]),
        replace_first_field(&effects, "flight_ticks", "6"),
    )?;
    let mut flights = Vec::new();
    for catalogs in [
        RuntimeCatalogs::load_from_directory(catalog_directory())?,
        bundle.load()?,
    ] {
        let mut world =
            SimWorld::with_catalogs(empty_map()?, 7, catalogs.units, catalogs.upgrades)?;
        let (caster_kind, index) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let index = archetype.abilities.iter().position(|ability| {
                    matches!(&ability.effect, sim_types::AbilityEffectSpec::Effect(key) if key == "abduct")
                })?;
                Some((archetype.unit_type_id, u8::try_from(index).ok()?))
            })
            .ok_or("a shipped Abduct caster")?;
        let victim_kind = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.max_hp > SimScalar::from_i32(30)
                    && archetype.default_locomotion.max_speed > SimScalar::ZERO
                    && archetype.weapon.is_none()
                    && !matches!(archetype.shape, ShapeKind::BuildingDome { .. })
            })
            .ok_or("an unarmed mobile unit")?
            .unit_type_id;
        let caster = world.spawn_unit(caster_kind, PlayerId(0), SimVec2::from_i32(10, 10))?;
        world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_i32(200);
        let victim = world.spawn_unit(victim_kind, PlayerId(0), SimVec2::from_i32(15, 10))?;
        assert!(world.execute_ability(caster, index, None, Some(victim)));
        let mut flying = 0;
        for _ in 0..60 {
            world.step(&sim_types::TickBundle {
                tick: sim_types::Tick(world.current_tick),
                commands: Vec::new(),
                state_checksum: None,
            });
            if world.entities[&victim].displacement.is_some() {
                flying += 1;
            }
        }
        flights.push(flying);
    }
    // The tick a flight starts the unit is still at its start; it lands on the last tick.
    assert_eq!(flights, [18, 6], "the shipped flight, then the edited one");
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-10-spellcaster-mechanics` D-3, WP4: a weaker slow in a copied `statuses.ron`
/// changes what Fungal Growth does to a unit's speed, with no recompilation.
#[test]
fn an_edited_status_changes_a_fungal_slow_without_recompiling() -> TestResult {
    let bundle = Bundle::new("fungal")?;
    let statuses = std::fs::read_to_string(bundle.directory.join(FILES[4]))?;
    assert_eq!(
        statuses.matches("move_speed_factor:").count(),
        3,
        "Fungal Growth's slow, first in the file, the concussive slow and Lunge change speed"
    );
    std::fs::write(
        bundle.directory.join(FILES[4]),
        replace_first_field(&statuses, "move_speed_factor", "0.5"),
    )?;
    let mut factors = Vec::new();
    for catalogs in [
        RuntimeCatalogs::load_from_directory(catalog_directory())?,
        bundle.load()?,
    ] {
        let mut world =
            SimWorld::with_catalogs(empty_map()?, 7, catalogs.units, catalogs.upgrades)?;
        let (caster_kind, index) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let index = archetype.abilities.iter().position(|ability| {
                    matches!(&ability.effect, sim_types::AbilityEffectSpec::Effect(key) if key == "fungal_growth")
                })?;
                Some((archetype.unit_type_id, u8::try_from(index).ok()?))
            })
            .ok_or("a shipped Fungal Growth caster")?;
        let victim_kind = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.max_hp > SimScalar::from_i32(30)
                    && archetype.default_locomotion.max_speed > SimScalar::ZERO
                    && !matches!(archetype.shape, ShapeKind::BuildingDome { .. })
            })
            .ok_or("a mobile unit")?
            .unit_type_id;
        let caster = world.spawn_unit(caster_kind, PlayerId(0), SimVec2::from_i32(10, 10))?;
        world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_i32(200);
        let victim = world.spawn_unit(victim_kind, PlayerId(1), SimVec2::from_i32(15, 10))?;
        assert!(world.execute_ability(caster, index, Some(SimVec2::from_i32(15, 10)), None));
        for _ in 0..12 {
            world.step(&sim_types::TickBundle {
                tick: sim_types::Tick(world.current_tick),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
        factors.push(world.entities[&victim].status_modifiers().move_speed_factor);
    }
    assert_eq!(
        factors,
        [SimScalar::from_num(0.25), SimScalar::from_num(0.5)],
        "the shipped slow, then the edited one"
    );
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-10-spellcaster-mechanics` D-3, WP5: a smaller reduction in a copied
/// `statuses.ron` changes what Blinding Cloud leaves of a ranged weapon's range, with no
/// recompilation.
#[test]
fn an_edited_status_changes_a_blinding_cloud_range_without_recompiling() -> TestResult {
    let bundle = Bundle::new("blinding")?;
    let statuses = std::fs::read_to_string(bundle.directory.join(FILES[4]))?;
    assert_eq!(
        statuses.matches("ranged_weapon_range_delta:").count(),
        1,
        "the cloud's unit status is the one that reduces ranged weapons only"
    );
    std::fs::write(
        bundle.directory.join(FILES[4]),
        replace_first_field(&statuses, "ranged_weapon_range_delta", "-2.0"),
    )?;
    let mut ranges = Vec::new();
    for catalogs in [
        RuntimeCatalogs::load_from_directory(catalog_directory())?,
        bundle.load()?,
    ] {
        let mut world =
            SimWorld::with_catalogs(empty_map()?, 7, catalogs.units, catalogs.upgrades)?;
        let (caster_kind, index) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let index = archetype.abilities.iter().position(|ability| {
                    matches!(&ability.effect, sim_types::AbilityEffectSpec::Effect(key) if key == "blinding_cloud")
                })?;
                Some((archetype.unit_type_id, u8::try_from(index).ok()?))
            })
            .ok_or("a shipped Blinding Cloud caster")?;
        // A mobile ground unit whose only weapon is ranged with range 5.
        let shooter = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                    && archetype.default_locomotion.max_speed > SimScalar::ZERO
                    && archetype.weapon.as_ref().is_some_and(|weapon| {
                        !weapon.melee && weapon.max_range == SimScalar::from_i32(5)
                    })
            })
            .ok_or("a ranged ground unit")?
            .clone();
        let weapon = shooter.weapon.clone().ok_or("armed")?;
        let caster = world.spawn_unit(caster_kind, PlayerId(0), SimVec2::from_i32(10, 10))?;
        world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_i32(200);
        let victim =
            world.spawn_unit(shooter.unit_type_id, PlayerId(1), SimVec2::from_i32(15, 10))?;
        assert!(world.execute_ability(caster, index, Some(SimVec2::from_i32(15, 10)), None));
        let entity = world.entities[&victim].clone();
        ranges.push(world.entity_weapon_range(&entity, &weapon, &shooter.slug));
    }
    assert_eq!(
        ranges,
        [
            SimScalar::ONE.saturating_div(SimScalar::from_i32(10)),
            SimScalar::from_i32(3)
        ],
        "the shipped reduction to the floor, then the edited one"
    );
    bundle.finish()?;
    Ok(())
}

/// The showcase's world built from the catalogs of `bundle`, and the rallies of its structures.
fn showcase_rallies(
    catalogs: RuntimeCatalogs,
) -> Result<Vec<Option<sim_types::RallyTarget>>, Box<dyn std::error::Error>> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let manifest = sim_core::scenario::ScenarioManifest::from_ron_str(&std::fs::read_to_string(
        assets.join("scenarios/showcase.ron"),
    )?)?;
    let document = MapFile::load(&assets.join(&manifest.map))?.decode()?;
    let loadouts = StartLoadoutCatalog::load(catalog_directory().join("start_loadouts.ron"))?;
    let world = build_world_with_catalogs(
        &document,
        &loadouts,
        &manifest.players,
        manifest.seed,
        catalogs.units,
        catalogs.upgrades,
    )?;
    Ok(world
        .entities
        .values()
        .filter(|entity| entity.is_immobile)
        .map(|entity| {
            entity
                .rallies
                .first()
                .and_then(|route| route.waypoints.first().copied())
        })
        .collect())
}

/// Plan `2026-11-23-production-queue` D-8 (charter §3.3, C6): the town hall's auto-rally is read
/// from `structures.ron` at run time. The shipped rows rally the showcase's halls; the same
/// binary with every `auto_rally` removed, or with a radius below every field's reach, gives
/// none.
#[test]
fn an_edited_auto_rally_changes_the_halls_rally() -> TestResult {
    let bundle = Bundle::new("auto-rally")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let without: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("auto_rally:"))
        .flat_map(|line| [line, "\n"])
        .collect();
    std::fs::write(&path, &without)?;
    let removed = bundle.load()?;
    std::fs::write(
        &path,
        text.replace("radius: 6.5, kinds", "radius: 0.5, kinds"),
    )?;
    let short = bundle.load()?;
    bundle.finish()?;
    let rallied = showcase_rallies(shipped)?;
    assert_eq!(rallied.len(), 2, "the showcase's two halls");
    assert!(rallied.iter().all(Option::is_some), "{rallied:?}");
    for edited in [removed, short] {
        let rallies = showcase_rallies(edited)?;
        assert_eq!(rallies.len(), rallied.len());
        assert!(rallies.iter().all(Option::is_none), "{rallies:?}");
    }
    Ok(())
}

/// Plan `2026-11-23-regeneration` P-7 (charter §3.3, C6): a structure's energy regeneration is
/// read at run time, so a catalog copy with the first authored rate doubled doubles that
/// structure's gain per tick in the same binary.
#[test]
fn an_edited_structure_energy_rate_changes_the_regeneration() -> TestResult {
    let bundle = Bundle::new("structure-energy")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    std::fs::write(
        &path,
        replace_first_field(&text, "energy_regen_per_tick", "0.063"),
    )?;
    let edited = bundle.load()?;
    let structure = shipped
        .units
        .archetypes()
        .find(|archetype| {
            edited
                .units
                .get(archetype.unit_type_id)
                .is_ok_and(|loaded| loaded.energy_regen_per_tick != archetype.energy_regen_per_tick)
        })
        .expect("the edit must change one loaded structure");
    let unit_type = structure.unit_type_id;
    let gain = |catalogs: RuntimeCatalogs| -> Result<SimScalar, Box<dyn std::error::Error>> {
        let map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        let id = world.spawn_structure(unit_type, PlayerId(0), 4, 4)?;
        world.entities.get_mut(&id).ok_or("structure")?.energy = SimScalar::ZERO;
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(0),
            commands: Vec::new(),
            state_checksum: None,
        });
        Ok(world.entities[&id].energy)
    };
    let shipped_gain = gain(shipped)?;
    assert!(shipped_gain > SimScalar::ZERO);
    assert_eq!(gain(edited)?, shipped_gain * SimScalar::from_num(2));
    bundle.finish()?;
    Ok(())
}

/// `structures` with the first definition `pick` accepts authoring `attributes` (a RON list):
/// any authored `attributes` line of that definition is removed and the list written before its
/// `max_hp`. Returns the edited text and that definition's slug, read from the file (C5).
fn with_structure_attributes(
    structures: &str,
    pick: impl Fn(&str) -> bool,
    attributes: &str,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    const OPENING: &str = "\n        (\n            structure_type_id";
    let mut definitions = structures.split(OPENING);
    let mut source = definitions.next().unwrap_or_default().to_owned();
    let mut chosen = None;
    for definition in definitions {
        source.push_str(OPENING);
        if chosen.is_some() || !pick(definition) {
            source.push_str(definition);
            continue;
        }
        let slug = definition
            .split("slug: \"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .ok_or("every definition has a slug")?;
        chosen = Some(slug.to_owned());
        for line in definition.split_inclusive('\n') {
            let trimmed = line.trim_start();
            if trimmed.starts_with("attributes:") {
                continue;
            }
            if trimmed.starts_with("max_hp:") {
                source.push_str("            attributes: ");
                source.push_str(attributes);
                source.push_str(",\n");
            }
            source.push_str(line);
        }
    }
    Ok((source, chosen.ok_or("no definition was picked")?))
}

/// Whether a structure definition authors shields.
fn is_shielded(definition: &str) -> bool {
    definition
        .split("max_shields:")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .and_then(|value| value.trim().parse::<f64>().ok())
        .is_some_and(|value| value > 0.0)
}

/// Plan `2026-11-23-structure-attributes` P-3 (B-88, charter §3.3, C6): a structure's attributes
/// are read as written, in the same binary. A shielded structure given `[Armored, Mechanical,
/// Structure]` loads with exactly those (shields add no Psionic), and an unshielded one given
/// `[Armored, Light, Structure]` takes a shipped weapon's `Light` bonus (found by property).
#[test]
fn an_edited_structure_attribute_list_is_read_as_written() -> TestResult {
    use sim_types::{Attribute, AttributeFlags};
    let bundle = Bundle::new("structure-attributes")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let (text, shielded) =
        with_structure_attributes(&text, is_shielded, "[Armored, Mechanical, Structure]")?;
    let (text, unshielded) = with_structure_attributes(
        &text,
        |definition| !is_shielded(definition),
        "[Armored, Light, Structure]",
    )?;
    std::fs::write(&path, text)?;
    let edited = bundle.load()?;
    let archetype =
        |catalogs: &RuntimeCatalogs, slug: &str| -> Result<_, Box<dyn std::error::Error>> {
            Ok(catalogs
                .units
                .get(
                    catalogs
                        .units
                        .id_by_slug(slug)
                        .ok_or("the edited structure loads")?,
                )?
                .clone())
        };
    assert_eq!(
        archetype(&edited, &shielded)?.attributes,
        AttributeFlags::ARMORED | AttributeFlags::MECHANICAL | AttributeFlags::STRUCTURE,
        "{shielded}: shields add no attribute"
    );
    let light = archetype(&edited, &unshielded)?;
    assert_eq!(
        light.attributes,
        AttributeFlags::ARMORED | AttributeFlags::LIGHT | AttributeFlags::STRUCTURE
    );
    let before = archetype(&shipped, &unshielded)?;
    assert!(!before.attributes.contains(AttributeFlags::LIGHT));
    let weapon = edited
        .units
        .archetypes()
        .flat_map(|a| [&a.ground_weapon, &a.air_weapon, &a.weapon])
        .flatten()
        .find(|weapon| {
            weapon.structure_strike.is_none()
                && weapon.attribute_bonuses.get(Attribute::Light) > SimScalar::ZERO
        })
        .expect("a shipped weapon has a Light bonus");
    let damage = |target: &sim_core::catalog::UnitArchetype| {
        sim_core::calculate_hit_damage(weapon, target, SimScalar::ZERO, target.max_hp).life_damage
    };
    assert_eq!(
        damage(&light),
        damage(&before) + weapon.attribute_bonuses.get(Attribute::Light),
        "{unshielded} takes {}'s Light bonus",
        weapon.name
    );
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-23-splash-centres` P-7 (B-83): where the Baneling analogue's burst is centred is
/// read from `units.ron` at run time. Its burst, found by property (a suicide weapon with an
/// area), is fired at an enemy beside it, with one enemy behind the Baneling (inside the reach of
/// the Baneling, outside that of the target) and one beyond the target (the other way round). The
/// shipped catalog strikes the one behind and spares the one beyond; the same binary with the
/// row's `impact: Attacker` edited to `impact: Target` does the opposite.
/// `units` with its first attacker-centred area centred on the target instead, and that row's
/// detonation, Explode ability and burrowed stance's Explode removed (the edit of
/// [`an_edited_splash_impact_moves_the_burst`]).
fn without_detonation(units: &str) -> Result<String, Box<dyn std::error::Error>> {
    let edited = units
        .replacen("impact: Attacker", "impact: Target", 1)
        .replacen("strike_target_on_other_level: true,", "", 1)
        .replacen(
            "detonation: Some((weapon: Primary, on_death: true)),",
            "",
            1,
        )
        .replacen("abilities: Only([\"Explode\"]),", "abilities: Only([]),", 1);
    let effect = edited
        .find("effect: Detonate,")
        .ok_or("the shipped Explode ability")?;
    let start = edited[..effect].rfind("(\n").ok_or("its opening")?;
    let end = effect + edited[effect..].find("),\n").ok_or("its closing")? + "),\n".len();
    Ok(format!("{}{}", &edited[..start], &edited[end..]))
}

#[test]
fn an_edited_splash_impact_moves_the_burst() -> TestResult {
    let bundle = Bundle::new("splash-impact")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    assert!(
        text.contains("impact: Attacker"),
        "the shipped catalog centres an area on its attacker"
    );
    // The other-level strike belongs to an attacker-centred area only (plan
    // `2026-11-23-splash-cliff-levels` D-3), so the edit drops it with the centre; so does a
    // detonation and its Explode, kept on the burrowed stance too (plan
    // `2026-12-12-sc2-mechanic-gaps` D-3: a detonation's area is centred on the unit).
    std::fs::write(&path, without_detonation(&text)?)?;
    let edited = bundle.load()?;
    let struck = |catalogs: RuntimeCatalogs| -> Result<(bool, bool), Box<dyn std::error::Error>> {
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        sim_fixtures::without_random_delays(&mut world.catalog);
        let (burst, reach) = world
            .catalog
            .archetypes()
            .find_map(|arch| {
                arch.weapon
                    .as_ref()
                    .filter(|weapon| weapon.suicide_on_attack)
                    .and_then(|weapon| weapon.splash.as_ref())
                    .map(|splash| (arch.unit_type_id, splash.reach()))
            })
            .ok_or("a suicide weapon with an area")?;
        let infantry = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.unit_type_id != burst
                    && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
                    && matches!(arch.shape, ShapeKind::UnitSphere)
                    && arch.collision_radius <= SimScalar::HALF
            })
            .map(|arch| (arch.unit_type_id, arch.collision_radius))
            .ok_or("small infantry")?;
        let arch = world.catalog.get_mut(burst)?;
        arch.max_hp = SimScalar::from_num(100_000);
        let own = arch.collision_radius;
        let (kind, radius) = infantry;
        let at = |x: SimScalar| SimVec2::new(x, SimScalar::from_num(16));
        let centre = SimScalar::from_num(16);
        let tenth = SimScalar::from_num(0.1);
        let baneling = world.spawn_unit(burst, PlayerId(0), at(centre))?;
        let target_x = centre + own + radius + tenth;
        let mut spawn = |x: SimScalar| -> Result<sim_types::EntityId, Box<dyn std::error::Error>> {
            let id = world.spawn_unit(kind, PlayerId(1), at(x))?;
            world
                .entities
                .get_mut(&id)
                .ok_or("spawned")?
                .issue_order(sim_types::UnitOrder::HoldPosition, false)?;
            Ok(id)
        };
        let target = spawn(target_x)?;
        // Behind: edge `reach − 0.1` from the Baneling's centre, beyond `reach` from the target's.
        let behind = spawn(centre - (reach + radius - tenth))?;
        // Beyond: edge `reach − 0.1` from the target's centre, beyond `reach` from the Baneling's.
        let beyond = spawn(target_x + reach + radius - tenth)?;
        let life = |world: &SimWorld, id| world.entities.get(&id).map_or(SimScalar::ZERO, |e| e.hp);
        let full = life(&world, behind);
        world
            .entities
            .get_mut(&baneling)
            .ok_or("spawned")?
            .issue_order(sim_types::UnitOrder::attack(target), false)?;
        for tick in 0..80 {
            world.step(&sim_types::TickBundle {
                tick: sim_types::Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            });
            if !world
                .entities
                .get(&baneling)
                .is_some_and(sim_core::Entity::is_alive)
            {
                break;
            }
        }
        Ok((life(&world, behind) < full, life(&world, beyond) < full))
    };
    assert_eq!(struck(shipped)?, (true, false), "centred on the Baneling");
    assert_eq!(struck(edited)?, (false, true), "centred on its target");
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-23-splash-centres` P-7 (B-84): the sieged cannon's target radius condition is
/// read from `units.ron` at run time. The cannon, found by property (a mode weapon with a
/// conditional circular area), fires at the first shipped structure the condition exempts; the
/// shipped catalog publishes no `SplashVisual`, and the same binary with the condition removed
/// from the row publishes one.
#[test]
fn an_edited_target_radius_condition_opens_the_sieged_area() -> TestResult {
    let bundle = Bundle::new("splash-condition")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let condition = "target_radius_below: Some(1.25),";
    assert!(
        text.contains(condition),
        "the shipped catalog has the condition"
    );
    std::fs::write(&path, text.replacen(condition, "", 1))?;
    let edited = bundle.load()?;
    // The sieged cannon of `catalogs` by property, and the first structure its shipped
    // condition exempts.
    let shipped_cannon = shipped
        .units
        .archetypes()
        .flat_map(|arch| &arch.modes)
        .filter_map(|mode| {
            mode.ground_weapon_override
                .as_ref()
                .and_then(Option::as_ref)
        })
        .find(|weapon| {
            weapon
                .splash
                .as_ref()
                .is_some_and(|splash| splash.target_radius_below.is_some())
        })
        .cloned()
        .ok_or("a conditional mode weapon")?;
    let limit = shipped_cannon
        .splash
        .as_ref()
        .and_then(|splash| splash.target_radius_below)
        .ok_or("conditional")?;
    let large = shipped
        .units
        .archetypes()
        .find(|arch| {
            matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && !arch.capabilities.is_gas_extractor
                && arch.collision_radius >= limit
        })
        .map(|arch| (arch.unit_type_id, arch.collision_radius))
        .ok_or("a large structure")?;
    let visuals = |catalogs: RuntimeCatalogs| -> Result<usize, Box<dyn std::error::Error>> {
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        sim_fixtures::without_random_delays(&mut world.catalog);
        // The same mode weapon as `catalogs` authors it, made to fire from where it stands.
        let (owner_kind, mut cannon) = world
            .catalog
            .archetypes()
            .find_map(|arch| {
                arch.modes
                    .iter()
                    .filter_map(|mode| {
                        mode.ground_weapon_override
                            .as_ref()
                            .and_then(Option::as_ref)
                    })
                    .find(|weapon| weapon.name == shipped_cannon.name)
                    .map(|weapon| (arch.unit_type_id, weapon.clone()))
            })
            .ok_or("the cannon")?;
        cannon.min_range = SimScalar::ZERO;
        cannon.firing_arc = sim_types::SimAngle::from_degrees(360);
        cannon.acquire_arc = sim_types::SimAngle::from_degrees(360);
        cannon.has_turret = false;
        let arch = world.catalog.get_mut(owner_kind)?;
        arch.weapon = Some(cannon.clone());
        arch.ground_weapon = Some(cannon);
        let (kind, radius) = large;
        let structure = world.spawn_structure(kind, PlayerId(1), 12, 12)?;
        let at = world.entities[&structure].position;
        let gunner = world.spawn_unit(
            owner_kind,
            PlayerId(0),
            SimVec2::new(at.x - radius - SimScalar::from_num(4), at.y),
        )?;
        world
            .entities
            .get_mut(&gunner)
            .ok_or("spawned")?
            .issue_order(sim_types::UnitOrder::attack(structure), false)?;
        let full = world.entities[&structure].hp + world.entities[&structure].shields;
        for tick in 0..120 {
            let snapshot = world.step(&sim_types::TickBundle {
                tick: sim_types::Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            });
            let now = world.entities[&structure].hp + world.entities[&structure].shields;
            if now < full {
                return Ok(snapshot
                    .combat_events
                    .iter()
                    .filter(|event| {
                        matches!(event, sim_types::CombatEventVisual::SplashVisual { .. })
                    })
                    .count());
            }
        }
        Err("the cannon never struck".into())
    };
    assert_eq!(visuals(shipped)?, 0, "the shipped condition: no area");
    assert_eq!(visuals(edited)?, 1, "the condition removed: the area opens");
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-23-anchored-commands` D-1: a mode's `orders` is required, as its
/// `leave_cast_ticks` is, so a units catalog with a mode written without it fails to load with
/// the deserialization error naming the field instead of guessing a stance's orders.
#[test]
fn a_mode_without_its_orders_is_refused() -> TestResult {
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    let marker = "orders: (stop:";
    let mut checked = 0;
    for (at, _) in units.match_indices(marker) {
        let end = at + units[at..].find("),").ok_or("the orders' end")? + 2;
        let edited = format!("{}{}", &units[..at], &units[end..]);
        let result = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &edited);
        assert!(
            matches!(&result, Err(SimCoreError::RonDeserializationError(message)) if message.contains("orders")),
            "{result:?}"
        );
        checked += 1;
    }
    assert!(
        checked >= 2,
        "every shipped mode authors its orders: {checked}"
    );
    Ok(())
}

/// Plan `2026-11-23-anchored-commands` P-3, the simulation half: a stance's plain orders are
/// read from `units.ron` at run time. Granting Hold Position to every mode without it, and
/// taking Stop from every mode with Hold Position, flips what `UnitArchetype::stance_orders`
/// and a settled unit's `Entity::settled_stance_orders` answer, with no rebuild.
#[test]
fn edited_stance_orders_change_the_loaded_rule() -> TestResult {
    use sim_types::{AbilityEffectSpec, StanceOrders};
    let bundle = Bundle::new("stance-orders")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let stop_only = "orders: (stop: true, hold_position: false, attack: Attack)";
    let both = "orders: (stop: true, hold_position: true, attack: Attack)";
    assert!(
        text.contains(stop_only) && text.contains(both),
        "both shipped sets"
    );
    let edited_text = text
        .replace(
            both,
            "orders: (stop: false, hold_position: true, attack: Attack)",
        )
        .replace(stop_only, both)
        // A transient mode must keep the default stance's orders (plan
        // `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-2); the edited copy's cloaks are
        // plain toggles, so their flipped orders load.
        .replace("transient: true,", "");
    std::fs::write(&path, edited_text)?;
    let edited = bundle.load()?;
    let mut flipped = 0;
    for archetype in shipped.units.archetypes() {
        let loaded = edited.units.get(archetype.unit_type_id)?;
        assert_eq!(loaded.stance_orders(None), archetype.stance_orders(None));
        for (mode, after) in archetype.modes.iter().zip(&loaded.modes) {
            let before = archetype.stance_orders(Some(mode));
            let expected = if before == StanceOrders::ALL {
                StanceOrders {
                    stop: false,
                    hold_position: true,
                    attack: sim_types::AttackCommand::Attack,
                }
            } else if before
                == (StanceOrders {
                    stop: true,
                    hold_position: false,
                    attack: sim_types::AttackCommand::Attack,
                })
            {
                StanceOrders::ALL
            } else {
                before
            };
            assert_eq!(
                loaded.stance_orders(Some(after)),
                expected,
                "{}",
                mode.mode_name
            );
            if expected != before {
                flipped += 1;
                let ability = loaded
                    .abilities
                    .iter()
                    .position(|ability| {
                        matches!(&ability.effect,
                            AbilityEffectSpec::SwitchMode { mode_name } if *mode_name == after.mode_name)
                    })
                    .ok_or("the mode's switch ability")?;
                let map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))?;
                let mut world =
                    SimWorld::with_catalogs(map, 7, edited.units.clone(), edited.upgrades.clone())?;
                let unit = world.spawn_unit(
                    archetype.unit_type_id,
                    PlayerId(0),
                    SimVec2::new(SimScalar::from_num(12), SimScalar::from_num(12)),
                )?;
                // A switch some research unlocks (a cloak, Amendment 31) is researched first.
                let name = &loaded.abilities[ability].name;
                let unlocks: Vec<String> = edited
                    .upgrades
                    .upgrades()
                    .filter(|upgrade| {
                        upgrade.effects.iter().any(|effect| {
                            matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, ability_slug }
                                if *target_slug == loaded.slug && ability_slug == name)
                        })
                    })
                    .map(|upgrade| upgrade.slug.clone())
                    .collect();
                for upgrade in &unlocks {
                    world.research_upgrade(PlayerId(0), upgrade)?;
                }
                // A zoned mode is entered on a point: the unit's own.
                let point = after
                    .zone
                    .as_ref()
                    .map(|_| SimVec2::new(SimScalar::from_num(12), SimScalar::from_num(12)));
                assert!(world.switch_mode(
                    unit,
                    u8::try_from(ability)?,
                    sim_types::ModeDirection::Enter,
                    point
                ));
                let entity = &world.entities[&unit];
                assert_eq!(entity.settled_stance_orders(loaded), expected);
            }
        }
    }
    assert!(flipped >= 2, "both shipped sets flipped: {flipped}");
    bundle.finish()?;
    Ok(())
}

/// A 32-cell world from `catalogs` with the plateau: cells with `x >= 16` at level 1, the rest
/// level 0; no random weapon delays.
fn cliff_world(catalogs: RuntimeCatalogs) -> Result<SimWorld, Box<dyn std::error::Error>> {
    let mut map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..32 {
        for x in 16..32 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    sim_fixtures::without_random_delays(&mut world.catalog);
    Ok(world)
}

/// The first small shipped mobile ground unit other than `except`, with its collision radius.
fn small_infantry(
    world: &SimWorld,
    except: UnitTypeId,
) -> Result<(UnitTypeId, SimScalar), Box<dyn std::error::Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.unit_type_id != except
                && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.collision_radius <= SimScalar::HALF
        })
        .map(|arch| (arch.unit_type_id, arch.collision_radius))
        .ok_or("small infantry")?)
}

/// Spawns `kind` for player 1 at `(x, 16)` holding position.
fn holding(
    world: &mut SimWorld,
    kind: UnitTypeId,
    x: SimScalar,
) -> Result<sim_types::EntityId, Box<dyn std::error::Error>> {
    let id = world.spawn_unit(kind, PlayerId(1), SimVec2::new(x, SimScalar::from_num(16)))?;
    world
        .entities
        .get_mut(&id)
        .ok_or("spawned")?
        .issue_order(sim_types::UnitOrder::HoldPosition, false)?;
    Ok(id)
}

/// Orders `attacker` onto `target` and plays up to 120 ticks, until any of `watched` loses life.
/// Returns which of `watched` lost life.
fn struck_by(
    world: &mut SimWorld,
    attacker: sim_types::EntityId,
    target: sim_types::EntityId,
    watched: &[sim_types::EntityId],
) -> Result<Vec<bool>, Box<dyn std::error::Error>> {
    let life = |world: &SimWorld, id| world.entities.get(&id).map_or(SimScalar::ZERO, |e| e.hp);
    let full: Vec<_> = watched.iter().map(|&id| life(world, id)).collect();
    world
        .entities
        .get_mut(&attacker)
        .ok_or("spawned")?
        .issue_order(sim_types::UnitOrder::attack(target), false)?;
    for tick in 0..120 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        if watched
            .iter()
            .zip(&full)
            .any(|(&id, &before)| life(world, id) < before)
        {
            break;
        }
    }
    Ok(watched
        .iter()
        .zip(&full)
        .map(|(&id, &before)| life(world, id) < before)
        .collect())
}

/// Plan `2026-11-23-splash-cliff-levels` P-7 (B-170): the cliff rule is read from `units.ron` at
/// run time. The sieged cannon (a mode weapon with a conditional circular area), fired from the
/// plateau at infantry below it, spares infantry on the plateau inside its first zone with the
/// shipped catalog, and strikes it in the same binary with the row edited to `cliff: Any`. The
/// Baneling analogue's burst (an attacker-centred area) from the plateau strikes its target below
/// with the shipped catalog, and leaves it untouched with the row's
/// `strike_target_on_other_level: true` removed.
#[test]
fn an_edited_cliff_rule_changes_who_an_area_strikes() -> TestResult {
    let bundle = Bundle::new("splash-cliff")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let condition = "target_radius_below: Some(1.25),";
    let fallback = "strike_target_on_other_level: true,";
    assert!(
        text.contains(condition) && text.contains(fallback),
        "the shipped rows"
    );
    std::fs::write(
        &path,
        text.replacen(condition, &format!("{condition} cliff: Any,"), 1),
    )?;
    let any_level_cannon = bundle.load()?;
    std::fs::write(&path, text.replacen(fallback, "", 1))?;
    let no_fallback = bundle.load()?;
    bundle.restore()?;
    let shipped_again = bundle.load()?;

    let cannon = |catalogs: RuntimeCatalogs| -> Result<Vec<bool>, Box<dyn std::error::Error>> {
        let mut world = cliff_world(catalogs)?;
        let (owner_kind, mut weapon) = world
            .catalog
            .archetypes()
            .find_map(|arch| {
                arch.modes
                    .iter()
                    .filter_map(|mode| {
                        mode.ground_weapon_override
                            .as_ref()
                            .and_then(Option::as_ref)
                    })
                    .find(|weapon| {
                        weapon
                            .splash
                            .as_ref()
                            .is_some_and(|splash| splash.target_radius_below.is_some())
                    })
                    .map(|weapon| (arch.unit_type_id, weapon.clone()))
            })
            .ok_or("a conditional mode weapon")?;
        weapon.min_range = SimScalar::ZERO;
        weapon.firing_arc = sim_types::SimAngle::from_degrees(360);
        weapon.acquire_arc = sim_types::SimAngle::from_degrees(360);
        weapon.has_turret = false;
        let arch = world.catalog.get_mut(owner_kind)?;
        arch.weapon = Some(weapon.clone());
        arch.ground_weapon = Some(weapon);
        let (kind, _) = small_infantry(&world, owner_kind)?;
        let gunner = world.spawn_unit(
            owner_kind,
            PlayerId(0),
            SimVec2::new(SimScalar::from_num(22), SimScalar::from_num(16)),
        )?;
        let target = holding(&mut world, kind, SimScalar::from_num(15.5))?;
        let beside = holding(&mut world, kind, SimScalar::from_num(16.3))?;
        struck_by(&mut world, gunner, target, &[target, beside])
    };
    assert_eq!(
        cannon(shipped)?,
        vec![true, false],
        "shipped: kept to its level"
    );
    assert_eq!(
        cannon(any_level_cannon)?,
        vec![true, true],
        "edited: every level"
    );

    let burst = |catalogs: RuntimeCatalogs| -> Result<bool, Box<dyn std::error::Error>> {
        let mut world = cliff_world(catalogs)?;
        let burst = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.weapon.as_ref().is_some_and(|weapon| {
                    weapon
                        .splash
                        .as_ref()
                        .is_some_and(|splash| splash.impact == sim_types::SplashImpact::Attacker)
                })
            })
            .map(|arch| (arch.unit_type_id, arch.collision_radius))
            .ok_or("an attacker-centred area")?;
        let (burst_kind, own) = burst;
        let (kind, radius) = small_infantry(&world, burst_kind)?;
        let origin = SimScalar::from_num(16) + own;
        let baneling = world.spawn_unit(
            burst_kind,
            PlayerId(0),
            SimVec2::new(origin, SimScalar::from_num(16)),
        )?;
        let target_x = origin - own - radius - SimScalar::from_num(0.1);
        let target = holding(&mut world, kind, target_x)?;
        Ok(struck_by(&mut world, baneling, target, &[target])?[0])
    };
    assert!(burst(shipped_again)?, "shipped: struck across the cliff");
    assert!(
        !burst(no_fallback)?,
        "edited: the target on another level untouched"
    );
    bundle.finish()?;
    Ok(())
}

/// `source` with the first `field` after the first `anchor` given `replacement` (see
/// [`replace_first_field`]).
fn replace_field_after(source: &str, anchor: &str, field: &str, replacement: &str) -> String {
    let at = source.find(anchor).expect("fixture has the anchor");
    format!(
        "{}{}",
        &source[..at],
        replace_first_field(&source[at..], field, replacement)
    )
}

/// The byte offset of the first mode definition's `mode_name` field in `source` (one that opens
/// a list element, not a `SwitchMode(mode_name: …)` effect) whose mode block (the text up to the
/// next `mode_name`) does not author `field`, `None` when every mode authors it.
fn first_mode_without(source: &str, field: &str) -> Option<usize> {
    let opens_element = |at: usize| {
        source[..at]
            .trim_end()
            .strip_suffix('(')
            .is_some_and(|before| before.trim_end().ends_with(['[', ',']))
    };
    let starts: Vec<usize> = source
        .match_indices("mode_name:")
        .map(|(at, _)| at)
        .filter(|&at| opens_element(at))
        .collect();
    starts.iter().enumerate().find_map(|(i, &at)| {
        let end = starts.get(i + 1).copied().unwrap_or(source.len());
        (!source[at..end].contains(&format!("{field}:"))).then_some(at)
    })
}

/// A world on `catalogs` with nothing in it but what the caller spawns.
fn bare_world(catalogs: &RuntimeCatalogs) -> Result<SimWorld, Box<dyn std::error::Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    Ok(SimWorld::with_catalogs(
        map,
        11,
        catalogs.units.clone(),
        catalogs.upgrades.clone(),
    )?)
}

/// Steps `world` one tick with `commands`.
fn step_with(world: &mut SimWorld, commands: Vec<sim_types::PlayerCommand>) {
    world.step(&sim_types::TickBundle {
        tick: sim_types::Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

/// Whether a queued `order` from player 0 reaches `unit` of `world` (it ends the tick at the
/// back of the unit's queue).
fn queued_order_reaches(
    world: &mut SimWorld,
    unit: sim_types::EntityId,
    order: &sim_types::UnitOrder,
) -> bool {
    step_with(
        world,
        vec![sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![unit],
            order: order.clone(),
            queue: true,
        }],
    );
    world.entities[&unit].order_queue.back() == Some(order)
}

/// Plan `2026-11-23-stance-checked-orders` P-8, the simulation half (B-171, B-172, C6): with
/// every weapon of the armed structures removed from `structures.ron` at run time, they lose
/// Stop in the default stance's rule and in the simulation's admission, with no rebuild.
#[test]
fn an_armed_structure_disarmed_in_its_file_loses_stop() -> TestResult {
    let bundle = Bundle::new("disarmed-structures")?;
    bundle.without_derivations()?;
    let shipped = bundle.load()?;
    let armed: Vec<_> = shipped
        .units
        .archetypes()
        .filter(|arch| {
            matches!(arch.shape, ShapeKind::BuildingDome { .. }) && arch.stance_armed(None)
        })
        .map(|arch| (arch.unit_type_id, arch.slug.clone()))
        .collect();
    assert!(
        !armed.is_empty(),
        "the shipped catalog has an armed structure"
    );
    let path = bundle.directory.join(FILES[1]);
    let mut text = std::fs::read_to_string(&path)?;
    for (_, slug) in &armed {
        let anchor = format!("slug: \"{slug}\"");
        text = replace_field_after(&text, &anchor, "ground_weapon", "None");
        text = replace_field_after(&text, &anchor, "air_weapon", "None");
        // A structure without a weapon has no acquisition range either.
        text = replace_field_after(&text, &anchor, "scan_range", "None");
    }
    std::fs::write(&path, text)?;
    let edited = bundle.load()?;
    for (id, slug) in &armed {
        let before = shipped.units.get(*id)?;
        let after = edited.units.get(*id)?;
        assert!(before.stance_orders(None).stop, "{slug}: shipped with Stop");
        assert!(!after.stance_armed(None), "{slug}: disarmed");
        assert_eq!(
            after.stance_orders(None),
            sim_types::StanceOrders::NONE,
            "{slug}"
        );
        for (catalogs, takes) in [(&shipped, true), (&edited, false)] {
            let mut world = bare_world(catalogs)?;
            let unit = world.spawn_structure(*id, PlayerId(0), 10, 10)?;
            assert_eq!(
                queued_order_reaches(&mut world, unit, &sim_types::UnitOrder::Stop),
                takes,
                "{slug}: the simulation's Stop"
            );
        }
    }
    bundle.finish()?;
    Ok(())
}

/// The mode switch ability of `arch` for its mode `mode`.
fn switch_of(
    arch: &sim_core::UnitArchetype,
    mode: usize,
) -> Result<u8, Box<dyn std::error::Error>> {
    let name = &arch.modes[mode].mode_name;
    let ability = arch
        .abilities
        .iter()
        .position(|ability| {
            matches!(&ability.effect,
                sim_types::AbilityEffectSpec::SwitchMode { mode_name } if mode_name == name)
        })
        .ok_or("the mode's switch ability")?;
    Ok(u8::try_from(ability)?)
}

/// `arch`'s unit spawned in `world` and settled in its mode `mode`.
fn settled_in(
    world: &mut SimWorld,
    arch: &sim_core::UnitArchetype,
    mode: usize,
) -> Result<sim_types::EntityId, Box<dyn std::error::Error>> {
    let unit = world.spawn_unit(
        arch.unit_type_id,
        PlayerId(0),
        SimVec2::new(SimScalar::from_num(12), SimScalar::from_num(12)),
    )?;
    assert!(world.switch_mode(
        unit,
        switch_of(arch, mode)?,
        sim_types::ModeDirection::Enter,
        None
    ));
    for _ in 0..400 {
        if world.entities[&unit].channeling_remaining_ticks == 0 {
            return Ok(unit);
        }
        step_with(world, Vec::new());
    }
    Err("the switch ends within 400 ticks".into())
}

/// Plan `2026-11-23-stance-checked-orders` P-8, the simulation half (B-172, C6): an anchoring
/// mode authored with Hold Position at run time lets the simulation hold a unit settled in it.
#[test]
fn an_anchoring_mode_given_hold_position_in_its_file_holds() -> TestResult {
    let bundle = Bundle::new("hold-anchored")?;
    let shipped = bundle.load()?;
    let (arch, mode) = shipped
        .units
        .archetypes()
        .find_map(|arch| {
            let mode = arch
                .modes
                .iter()
                .position(|mode| mode.is_immobile && !mode.orders.hold_position)?;
            Some((arch.clone(), mode))
        })
        .ok_or("an anchoring mode without Hold Position")?;
    let anchor = format!("mode_name: \"{}\"", arch.modes[mode].mode_name);
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let stop = if arch.modes[mode].orders.stop {
        "true"
    } else {
        "false"
    };
    std::fs::write(
        &path,
        replace_field_after(
            &text,
            &anchor,
            "orders",
            &format!(
                "(stop: {stop}, hold_position: true, attack: {:?})",
                arch.modes[mode].orders.attack
            ),
        ),
    )?;
    let edited = bundle.load()?;
    for (catalogs, holds) in [(&shipped, false), (&edited, true)] {
        let loaded = catalogs.units.get(arch.unit_type_id)?;
        let mut world = bare_world(catalogs)?;
        let unit = settled_in(&mut world, loaded, mode)?;
        step_with(
            &mut world,
            vec![sim_types::PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![unit],
                order: sim_types::UnitOrder::HoldPosition,
                queue: false,
            }],
        );
        assert_eq!(
            world.entities[&unit].is_holding_position, holds,
            "edited {holds}"
        );
    }
    bundle.finish()?;
    Ok(())
}

/// `upgrades` (the text of an `upgrades.ron`) without its `ModifyWeapon` effects on the
/// archetype `slug`.
fn without_weapon_changes_of(upgrades: &str, slug: &str) -> String {
    let target = format!("target_slug: \"{slug}\"");
    let mut kept = String::new();
    let mut rest = upgrades;
    while let Some(start) = rest.find("ModifyWeapon(") {
        let after = &rest[start..];
        // The effect ends at the parenthesis that closes `ModifyWeapon(`, and its comma.
        let mut depth = 0_i32;
        let close = after
            .char_indices()
            .find(|&(_, c)| {
                depth += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                c == ')' && depth == 0
            })
            .map_or(after.len(), |(index, _)| index + 1);
        let end = close + usize::from(after[close..].starts_with(','));
        kept.push_str(&rest[..start]);
        if !after[..end].contains(&target) {
            kept.push_str(&after[..end]);
        }
        rest = &after[end..];
    }
    kept.push_str(rest);
    kept
}

/// Plan `2026-11-23-stance-checked-orders` P-8, the simulation half (B-173, C6): a mode whose
/// replacement ground weapon is removed at run time leaves a unit armed only in that mode
/// unarmed there, by `stance_armed` and by the settled unit.
#[test]
fn a_mode_without_its_replacement_weapon_in_its_file_is_unarmed() -> TestResult {
    let bundle = Bundle::new("unarmed-mode")?;
    bundle.without_derivations()?;
    let shipped = bundle.load()?;
    let (arch, mode) = shipped
        .units
        .archetypes()
        .find_map(|arch| {
            let mode = arch
                .modes
                .iter()
                .position(|mode| matches!(mode.ground_weapon_override, Some(Some(_))))?;
            (!arch.stance_armed(None)).then(|| (arch.clone(), mode))
        })
        .ok_or("an archetype armed only in a mode")?;
    // Other archetypes author a mode of the same name (the burrowed stances), so the edit is
    // anchored at this archetype's row first.
    let row = format!("slug: \"{}\"", arch.slug);
    let anchor = format!("mode_name: \"{}\"", arch.modes[mode].mode_name);
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let at = text.find(&row).ok_or("the archetype's row")?;
    std::fs::write(
        &path,
        format!(
            "{}{}",
            &text[..at],
            replace_field_after(&text[at..], &anchor, "ground_weapon_override", "None")
        ),
    )?;
    // An upgrade that names the removed weapon would now refuse to load (plan
    // `2026-12-10-weapon-and-ability-range-upgrades` D-5), so its weapon changes go too.
    let upgrades = bundle.directory.join(FILES[2]);
    let text = std::fs::read_to_string(&upgrades)?;
    std::fs::write(&upgrades, without_weapon_changes_of(&text, &arch.slug))?;
    let edited = bundle.load()?;
    for (catalogs, armed) in [(&shipped, true), (&edited, false)] {
        let loaded = catalogs.units.get(arch.unit_type_id)?;
        assert_eq!(loaded.stance_armed(Some(&loaded.modes[mode])), armed);
        let mut world = bare_world(catalogs)?;
        let unit = settled_in(&mut world, loaded, mode)?;
        assert_eq!(world.entities[&unit].settled_armed(loaded), armed);
    }
    bundle.finish()?;
    Ok(())
}

/// Ticks from the release of `shooter_type`'s first attack to its first missile, attacking a held
/// `target_type` 4 world units away, in a world built from `catalogs`.
fn first_missile_after_release(
    catalogs: RuntimeCatalogs,
    shooter_type: UnitTypeId,
    target_type: UnitTypeId,
) -> Result<usize, Box<dyn std::error::Error>> {
    let mut world = SimWorld::with_catalogs(empty_map()?, 7, catalogs.units, catalogs.upgrades)?;
    let shooter = world.spawn_unit(shooter_type, PlayerId(0), SimVec2::from_i32(5, 8))?;
    let target = world.spawn_unit(target_type, PlayerId(1), SimVec2::from_i32(9, 8))?;
    let mut commands = vec![
        sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![shooter],
            order: sim_types::UnitOrder::attack(target),
            queue: false,
        },
        sim_types::PlayerCommand {
            player_id: PlayerId(1),
            entities: vec![target],
            order: sim_types::UnitOrder::HoldPosition,
            queue: false,
        },
    ];
    let mut release = None;
    for tick in 0..60_u32 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
        let index = usize::try_from(tick)?;
        let entity = world.entities.get(&shooter).ok_or("the shooter survives")?;
        if release.is_none()
            && matches!(entity.weapon_phase, sim_core::WeaponPhase::Backswing { .. })
        {
            release = Some(index);
        }
        if world
            .projectiles
            .iter()
            .any(|projectile| projectile.attacker_id == Some(shooter))
        {
            let release = release.ok_or("a missile before any release")?;
            return Ok(index - release);
        }
    }
    Err("no missile in 60 ticks".into())
}

/// Plan `2026-11-23-strike-delays` P-8: setting the shipped first-strike delay to 0 in a copied
/// `units.ron` launches the first missile on the release tick again, with no recompilation.
#[test]
fn an_edited_first_strike_delay_moves_the_first_missile_without_recompiling() -> TestResult {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let shooter = shipped
        .units
        .archetypes()
        .find(|archetype| {
            [
                &archetype.ground_weapon,
                &archetype.air_weapon,
                &archetype.weapon,
            ]
            .into_iter()
            .flatten()
            .any(|weapon| weapon.first_strike_delay_ticks > 0 && weapon.projectile_speed.is_some())
        })
        .ok_or("a shipped missile weapon delays its first strike")?;
    let (shooter_type, faction) = (shooter.unit_type_id, shooter.faction);
    let target_type = shipped
        .units
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Air
                && archetype.faction != faction
                && archetype.max_hp >= SimScalar::from_i32(100)
        })
        .min_by_key(|archetype| archetype.unit_type_id)
        .ok_or("an air unit of another faction")?
        .unit_type_id;

    let bundle = Bundle::new("strike-delay")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    std::fs::write(
        bundle.directory.join(FILES[0]),
        replace_first_field(&units, "first_strike_delay_ticks", "0"),
    )?;
    let edited = bundle.load()?;
    assert!(
        edited
            .units
            .archetypes()
            .flat_map(|archetype| [
                &archetype.ground_weapon,
                &archetype.air_weapon,
                &archetype.weapon
            ])
            .flatten()
            .all(|weapon| weapon.first_strike_delay_ticks == 0),
        "premise: the edited catalog delays no first strike"
    );
    let after = [
        first_missile_after_release(shipped, shooter_type, target_type)?,
        first_missile_after_release(edited, shooter_type, target_type)?,
    ];
    assert_eq!(
        after,
        [1, 0],
        "the shipped missile leaves a tick after the release, the edited one on it"
    );
    bundle.finish()?;
    Ok(())
}

/// Whether a weapon fires while its unit moves under an order that is no attack (plan
/// `2026-11-23-turret-wind-up` D-2): `Moving` and outside attack orders.
fn fires_while_moving(weapon: &sim_types::WeaponSpec) -> bool {
    weapon.allowed_movement == sim_types::AllowedMovement::Moving
        && weapon.fires_outside_attack_order
}

/// The life and shields an air enemy holding beside its path loses while a unit of `shooter_type`
/// moves past it for 25 ticks, in `catalogs`.
fn damage_dealt_in_passing(
    catalogs: RuntimeCatalogs,
    shooter_type: UnitTypeId,
    enemy_type: UnitTypeId,
) -> Result<SimScalar, Box<dyn std::error::Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    let shooter = world.spawn_unit(shooter_type, PlayerId(0), SimVec2::from_i32(8, 8))?;
    let enemy = world.spawn_unit(enemy_type, PlayerId(1), SimVec2::from_i32(10, 6))?;
    let unit = world.entities.get_mut(&shooter).ok_or("shooter")?;
    unit.heading = sim_types::SimAngle::DEG_90;
    unit.turret_angle = sim_types::SimAngle::DEG_90;
    let life = |world: &SimWorld| {
        world
            .entities
            .get(&enemy)
            .map_or(SimScalar::ZERO, |e| e.hp + e.shields)
    };
    let before = life(&world);
    let mut commands = vec![
        sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![shooter],
            order: sim_types::UnitOrder::Move {
                target: SimVec2::from_i32(8, 28),
            },
            queue: false,
        },
        sim_types::PlayerCommand {
            player_id: PlayerId(1),
            entities: vec![enemy],
            order: sim_types::UnitOrder::HoldPosition,
            queue: false,
        },
    ];
    for tick in 0..25_u32 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
    }
    Ok(before - life(&world))
}

/// Plan `2026-11-23-turret-wind-up` P-7: clearing the shipped weapon's `allowed_movement: Moving`
/// and `fires_outside_attack_order: true` in a copied `units.ron` makes its unit hold fire while
/// it moves past an enemy, in the same binary.
#[test]
fn an_edited_movement_rule_makes_a_unit_hold_fire_while_moving_without_recompiling() -> TestResult {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let shooter = shipped
        .units
        .archetypes()
        .find(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Air
                && archetype
                    .air_weapon
                    .as_ref()
                    .is_some_and(fires_while_moving)
        })
        .ok_or("a shipped air weapon fires while moving outside attack orders")?;
    let (shooter_type, faction) = (shooter.unit_type_id, shooter.faction);
    let enemy_type = shipped
        .units
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Air
                && archetype.faction != faction
                && archetype.max_hp >= SimScalar::from_i32(100)
        })
        .min_by_key(|archetype| archetype.unit_type_id)
        .ok_or("an air unit of another faction")?
        .unit_type_id;

    let bundle = Bundle::new("weapon-movement")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let rules = "allowed_movement: Moving,\n                fires_outside_attack_order: true,\n";
    assert!(
        units.contains(rules),
        "premise: the shipped rules are written together"
    );
    std::fs::write(
        bundle.directory.join(FILES[0]),
        units.replacen(rules, "", 1),
    )?;
    let edited = bundle.load()?;
    let edited_weapon = edited
        .units
        .get(shooter_type)?
        .air_weapon
        .clone()
        .ok_or("the edited shooter keeps its air weapon")?;
    assert_eq!(
        (
            edited_weapon.allowed_movement,
            edited_weapon.fires_outside_attack_order
        ),
        (sim_types::AllowedMovement::Stopped, false),
        "premise: the edited weapon reads the engine defaults"
    );
    let shipped_damage = damage_dealt_in_passing(shipped, shooter_type, enemy_type)?;
    let edited_damage = damage_dealt_in_passing(edited, shooter_type, enemy_type)?;
    assert!(
        shipped_damage > SimScalar::ZERO,
        "the shipped unit fires while it moves past the enemy"
    );
    assert_eq!(
        edited_damage,
        SimScalar::ZERO,
        "the edited unit holds fire while it moves"
    );
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-24-attack-orders` P-8, the data half (B-174, C6): the Lurker analogue's A
/// command is read from its authored `default_stance_orders` at run time. With the line removed
/// from `units.ron` it derives Scan Move, as every other unarmed mobile unit, with no rebuild.
#[test]
fn removing_an_authored_default_stance_derives_scan_move() -> TestResult {
    use sim_types::AttackCommand;
    let bundle = Bundle::new("authored-default-stance")?;
    let shipped = bundle.load()?;
    // The authored rows: the Lurker analogue's derived twin inherits the line.
    let authored: Vec<_> = shipped
        .units
        .archetypes()
        .filter(|arch| !shipped.units.factions().is_derived(arch.faction))
        .filter(|arch| arch.default_stance_orders.is_some())
        // `units.ron`'s rows only: the Nydus structures author theirs in `structures.ron` (B-349).
        .filter(|arch| !arch.is_immobile_by_default())
        .map(|arch| (arch.unit_type_id, arch.slug.clone()))
        .collect();
    assert_eq!(
        authored.len(),
        1,
        "one archetype authors its default stance"
    );
    let (id, slug) = &authored[0];
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let start = text
        .find("default_stance_orders: Some(")
        .ok_or("the authored line")?;
    let end = start + text[start..].find("),\n").ok_or("the line's end")? + 3;
    std::fs::write(&path, format!("{}{}", &text[..start], &text[end..]))?;
    let edited = bundle.load()?;
    let before = shipped.units.get(*id)?;
    let after = edited.units.get(*id)?;
    assert!(
        !before.stance_armed(None),
        "{slug}: unarmed in its default stance"
    );
    assert_eq!(
        before.stance_orders(None).attack,
        AttackCommand::Attack,
        "{slug}"
    );
    assert_eq!(after.default_stance_orders, None, "{slug}");
    assert_eq!(
        after.stance_orders(None),
        sim_types::StanceOrders {
            attack: AttackCommand::ScanMove,
            ..before.stance_orders(None)
        },
        "{slug}: derived"
    );
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-24-attack-orders` P-8, the data half (B-186, C6): an unarmed mobile unit given
/// `default_stance_orders` with no A command in `units.ron` at run time loses its Scan Move.
#[test]
fn an_unarmed_walker_authored_without_an_a_command_loses_scan_move() -> TestResult {
    use sim_types::AttackCommand;
    let bundle = Bundle::new("no-scan-move")?;
    let shipped = bundle.load()?;
    let walker = shipped
        .units
        .archetypes()
        .find(|arch| {
            !arch.is_immobile_by_default()
                && !arch.stance_armed(None)
                && arch.default_stance_orders.is_none()
        })
        .ok_or("an unarmed mobile unit that derives its default stance")?
        .clone();
    assert_eq!(
        walker.stance_orders(None).attack,
        AttackCommand::ScanMove,
        "{}",
        walker.slug
    );
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let anchor = format!("slug: \"{}\",", walker.slug);
    let authored = sim_types::StanceOrders {
        attack: AttackCommand::None,
        ..walker.stance_orders(None)
    };
    let line = format!(
        "{anchor}\n            default_stance_orders: Some((stop: {}, hold_position: {}, attack: None)),",
        authored.stop, authored.hold_position
    );
    assert_eq!(text.matches(&anchor).count(), 1, "one row");
    std::fs::write(&path, text.replace(&anchor, &line))?;
    let edited = bundle.load()?;
    assert_eq!(
        edited.units.get(walker.unit_type_id)?.stance_orders(None),
        authored,
        "{}",
        walker.slug
    );
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-12-09-nydus-network` Amendment 3 (B-349, C6): the Nydus Network and Worm
/// analogues read their Stop from the `default_stance_orders` their rows author in
/// `structures.ron` at run time. With the lines removed both derive none (unarmed and
/// immobile), with no rebuild; a structure authoring Hold Position fails to load with the typed
/// error naming the field.
#[test]
fn a_structure_reads_its_authored_stop_at_run_time() -> TestResult {
    let bundle = Bundle::new("structure-stance")?;
    let shipped = bundle.load()?;
    let stops: Vec<_> = shipped
        .units
        .archetypes()
        .filter(|arch| !shipped.units.factions().is_derived(arch.faction))
        .filter(|arch| arch.is_immobile_by_default() && arch.default_stance_orders.is_some())
        .map(|arch| arch.unit_type_id)
        .collect();
    assert_eq!(stops.len(), 2, "the Network and the Worm");
    for &id in &stops {
        let arch = shipped.units.get(id)?;
        assert!(!arch.stance_armed(None), "{}", arch.slug);
        assert!(arch.stance_orders(None).stop, "{}", arch.slug);
    }
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let line = "default_stance_orders: Some((stop: true, hold_position: false, attack: None)),";
    assert_eq!(text.matches(line).count(), 2, "two authored rows");
    std::fs::write(&path, text.replace(line, ""))?;
    let edited = bundle.load()?;
    for &id in &stops {
        let arch = edited.units.get(id)?;
        assert_eq!(arch.default_stance_orders, None, "{}", arch.slug);
        assert_eq!(
            arch.stance_orders(None),
            sim_types::StanceOrders::NONE,
            "{}: derived",
            arch.slug
        );
    }
    std::fs::write(
        &path,
        text.replace(
            line,
            &line.replace("hold_position: false", "hold_position: true"),
        ),
    )?;
    assert!(matches!(
        bundle.load(),
        Err(CatalogLoadError::Invalid {
            path: failed,
            source: SimCoreError::CatalogInvalidValue { field, .. },
        }) if failed == path && field == "default_stance_orders"
    ));
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-24-attack-orders` D-1, P-8 (validation): Scan Move and Hold Position are both
/// commands of the `move` ability (`core` AbilData:555-557), so a stance authored with Scan Move
/// and without Hold Position fails to load with the typed error, for a mode and for an authored
/// default stance alike.
#[test]
fn a_stance_with_scan_move_and_no_hold_position_is_refused() -> TestResult {
    use sim_core::catalog::CatalogError;
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    let factions = sim_fixtures::shipped_factions();
    let mode = "orders: (stop: true, hold_position: false, attack: Attack)";
    // The sieged tank's and the defending Liberator's stances (plan
    // `2026-12-08-liberator-defender-viking-landing` D-4).
    assert_eq!(units.matches(mode).count(), 2, "the shipped anchoring sets");
    let authored = "default_stance_orders: Some((stop: true, hold_position: true, attack: Attack))";
    assert_eq!(
        units.matches(authored).count(),
        1,
        "the shipped default set"
    );
    for (shipped, edited, stance) in [
        (
            mode,
            "orders: (stop: true, hold_position: false, attack: ScanMove)",
            "modes.",
        ),
        (
            authored,
            "default_stance_orders: Some((stop: true, hold_position: false, attack: ScanMove))",
            "default_stance_orders",
        ),
    ] {
        let result = UnitCatalog::from_ron_str(&factions, &units.replace(shipped, edited));
        assert!(
            matches!(
                &result,
                Err(SimCoreError::SpellCatalog(CatalogError::ScanMoveWithoutHoldPosition {
                    stance: found,
                    ..
                })) if found.starts_with(stance)
            ),
            "{result:?}"
        );
    }
    // Scan Move with Hold Position loads.
    let held = units.replace(
        authored,
        "default_stance_orders: Some((stop: true, hold_position: true, attack: ScanMove))",
    );
    assert!(UnitCatalog::from_ron_str(&factions, &held).is_ok());
    Ok(())
}

/// Plan `2026-11-24-attack-orders` P-8, the simulation half (B-174, C6): an anchoring mode
/// authored with no A command at run time refuses an `AttackTarget` to a unit settled in it,
/// while the shipped mode takes it, with no rebuild.
#[test]
fn an_anchoring_mode_authored_without_attack_refuses_an_attack() -> TestResult {
    use sim_types::{AttackCommand, UnitOrder};
    let bundle = Bundle::new("anchored-no-attack")?;
    let shipped = bundle.load()?;
    let (arch, mode) = shipped
        .units
        .archetypes()
        .find_map(|arch| {
            let mode = arch.modes.iter().position(|mode| {
                mode.is_immobile
                    && !mode.orders.hold_position
                    && mode.orders.attack == AttackCommand::Attack
                    && arch
                        .stance_weapon_against(Some(mode), sim_types::MoverType::Ground)
                        .is_some()
            })?;
            Some((arch.clone(), mode))
        })
        .ok_or("an armed anchoring mode with Attack and no Hold Position")?;
    let target_kind = shipped
        .units
        .archetypes()
        .find(|other| {
            !other.is_immobile_by_default()
                && other.default_locomotion.mover_type == sim_types::MoverType::Ground
                && other.modes.is_empty()
        })
        .ok_or("a ground walker")?
        .unit_type_id;
    let anchor = format!("mode_name: \"{}\"", arch.modes[mode].mode_name);
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let orders = arch.modes[mode].orders;
    std::fs::write(
        &path,
        replace_field_after(
            &text,
            &anchor,
            "orders",
            &format!(
                "(stop: {}, hold_position: {}, attack: None)",
                orders.stop, orders.hold_position
            ),
        ),
    )?;
    let edited = bundle.load()?;
    for (catalogs, takes) in [(&shipped, true), (&edited, false)] {
        let loaded = catalogs.units.get(arch.unit_type_id)?;
        let mut world = bare_world(catalogs)?;
        let unit = settled_in(&mut world, loaded, mode)?;
        let enemy = world.spawn_unit(
            target_kind,
            PlayerId(1),
            SimVec2::new(SimScalar::from_num(16), SimScalar::from_num(12)),
        )?;
        assert_eq!(
            queued_order_reaches(&mut world, unit, &UnitOrder::attack(enemy)),
            takes,
            "edited {}",
            !takes
        );
    }
    bundle.finish()?;
    Ok(())
}

/// The shipped archetype carrying the splash missile of the widest area (the first such in
/// catalog order on a tie), and that weapon. The widest area reaches the bystander of
/// [`lost_splash_strikes`] after the two scratch air units separate; the Thor analogue's
/// Explosive Payload (radius 0.5, plan `2026-12-09-permanent-cloak-and-thor-modes` D-4) does not.
fn splash_missile_archetype(
    catalogs: &RuntimeCatalogs,
) -> Option<(sim_core::UnitArchetype, sim_core::WeaponSpec)> {
    let outer = |w: &sim_core::WeaponSpec| {
        w.splash
            .as_ref()
            .and_then(|splash| splash.zones.iter().map(|zone| zone.radius).max())
            .unwrap_or(SimScalar::ZERO)
    };
    let mut best: Option<(sim_core::UnitArchetype, sim_core::WeaponSpec)> = None;
    for arch in catalogs.units.archetypes() {
        let weapons = [&arch.weapon, &arch.ground_weapon, &arch.air_weapon]
            .into_iter()
            .flatten()
            .filter(|w| w.splash.is_some() && w.projectile_speed.is_some());
        for w in weapons {
            if best.as_ref().is_none_or(|(_, b)| outer(w) > outer(b)) {
                best = Some((arch.clone(), w.clone()));
            }
        }
    }
    best
}

/// Fires `catalogs`' splash missile at an unarmed target, kills the target in flight, and
/// returns whether a bystander beside the target was struck by the area at the point.
fn lost_splash_strikes(catalogs: RuntimeCatalogs) -> Result<bool, Box<dyn std::error::Error>> {
    let (shooter_arch, weapon) =
        splash_missile_archetype(&catalogs).ok_or("a shipped weapon is a splash missile")?;
    let plane = if shooter_arch.air_weapon.as_ref() == Some(&weapon) {
        sim_types::MoverType::Air
    } else {
        sim_types::MoverType::Ground
    };
    let mut target_arch = catalogs
        .units
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == plane
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && weapon.target_flags.intersects(arch.attributes)
        })
        .cloned()
        .ok_or("an archetype on the weapon's plane")?;
    let mut units = catalogs.units;
    let dummy = UnitTypeId(
        units
            .archetypes()
            .map(|a| a.unit_type_id.0)
            .max()
            .unwrap_or(0)
            + 1,
    );
    target_arch.unit_type_id = dummy;
    "scratch_unarmed_target".clone_into(&mut target_arch.slug);
    target_arch.weapon = None;
    target_arch.ground_weapon = None;
    target_arch.air_weapon = None;
    units.register(target_arch);
    let mut world = SimWorld::with_catalogs(
        GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?,
        41,
        units,
        catalogs.upgrades,
    )?;
    let shooter = world.spawn_unit(
        shooter_arch.unit_type_id,
        PlayerId(0),
        SimVec2::from_i32(13, 16),
    )?;
    let target = world.spawn_unit(dummy, PlayerId(1), SimVec2::from_i32(16, 16))?;
    let bystander = world.spawn_unit(
        dummy,
        PlayerId(1),
        SimVec2::new(SimScalar::from_i32(16), SimScalar::from_num(16.5)),
    )?;
    let vitals = |world: &SimWorld| world.entities.get(&bystander).map(|b| (b.hp, b.shields));
    let full = vitals(&world);
    world
        .entities
        .get_mut(&shooter)
        .ok_or("spawned")?
        .issue_order(sim_types::UnitOrder::attack(target), false)
        .map_err(|error| format!("{error:?}"))?;
    let step = |world: &mut SimWorld, tick: u32| {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    };
    let mut tick = 1;
    while world.projectiles.is_empty() {
        assert!(tick < 100, "the missile launched within 100 ticks");
        step(&mut world, tick);
        tick += 1;
    }
    world.entities.get_mut(&target).ok_or("in flight")?.hp = SimScalar::ZERO;
    // Stop once the missile is spent: later the shooter acquires the bystander itself.
    for later in tick..tick + 200 {
        step(&mut world, later);
        if world.projectiles.is_empty() {
            break;
        }
    }
    Ok(vitals(&world) != full)
}

/// P-3 (plan `2026-11-23-vision-and-detection` D-1): authoring `target_loss_behavior: Fizzle`
/// on the shipped splash missile restores the vanishing missile, with no area at the point, in
/// the same binary.
#[test]
fn an_authored_fizzle_drops_a_lost_missiles_area() -> TestResult {
    let bundle = Bundle::new("fizzle")?;
    let shipped = bundle.load()?;
    let (arch, _) = splash_missile_archetype(&shipped).ok_or("a splash missile is shipped")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let row = units
        .find(&format!("slug: \"{}\"", arch.slug))
        .ok_or("the archetype's row")?;
    let field = row
        + units[row..]
            .find("projectile_speed: Some(")
            .ok_or("the row's missile speed")?;
    let edited_text = format!(
        "{}target_loss_behavior: Fizzle,\n                {}",
        &units[..field],
        &units[field..]
    );
    std::fs::write(bundle.directory.join(FILES[0]), edited_text)?;
    let edited = bundle.load()?;
    let (_, edited_weapon) =
        splash_missile_archetype(&edited).ok_or("the edited missile is still shipped")?;
    assert_eq!(
        edited_weapon.target_loss_behavior,
        sim_types::ProjectileTargetLossBehavior::Fizzle,
        "premise: the edit reached the splash missile"
    );
    assert!(
        lost_splash_strikes(shipped)?,
        "the shipped missile lands on the point and its area strikes"
    );
    assert!(
        !lost_splash_strikes(edited)?,
        "the authored fizzle vanishes without an area"
    );
    bundle.finish()?;
    Ok(())
}

/// P-7 (plan `2026-11-23-vision-and-detection` D-2, §2.4): exactly five shipped archetypes
/// detect (the Observer, Raven, Missile Turret, Photon Cannon and Spore Crawler analogues), each
/// with 5.0.14's `Detector11` radius, which equals its sight radius.
#[test]
fn detection_radius_follows_starcraft() -> TestResult {
    let catalogs = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    // The authored rows: a derived faction's detector is its source's twin.
    let detectors: Vec<_> = catalogs
        .units
        .archetypes()
        .filter(|arch| !catalogs.units.factions().is_derived(arch.faction))
        .filter(|arch| arch.detection_radius.is_some())
        .collect();
    assert_eq!(detectors.len(), 5, "five detectors are shipped");
    for arch in detectors {
        assert!(arch.is_detector());
        assert_eq!(arch.detection_radius, Some(SimScalar::from_i32(11)));
        assert_eq!(arch.detection_radius, Some(arch.sight_radius));
    }
    Ok(())
}

/// Whether a mobile detector of player 0 standing 8 from a cloaked enemy lets its player attack
/// that enemy, with `catalogs`.
fn detector_reveals_at_eight(
    catalogs: RuntimeCatalogs,
    detector: UnitTypeId,
) -> Result<bool, Box<dyn std::error::Error>> {
    let enemy_type = catalogs
        .units
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && !arch.is_detector()
        })
        .map(|arch| arch.unit_type_id)
        .ok_or("a mobile ground archetype")?;
    let mut world = SimWorld::with_catalogs(
        GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?,
        5,
        catalogs.units,
        catalogs.upgrades,
    )?;
    world.spawn_unit(detector, PlayerId(0), SimVec2::from_i32(10, 16))?;
    let enemy = world.spawn_unit(enemy_type, PlayerId(1), SimVec2::from_i32(18, 16))?;
    world.entities.get_mut(&enemy).ok_or("spawned")?.is_cloaked = true;
    world.step(&sim_types::TickBundle {
        tick: sim_types::Tick(0),
        commands: Vec::new(),
        state_checksum: None,
    });
    Ok(world.is_entity_available_for_combat(PlayerId(0), enemy))
}

/// Zero recompilation for B-56: a catalog copy that shortens a mobile detector's detection
/// radius to 6 loses a cloaked enemy at 8 that the shipped radius 11 reveals, while its sight
/// still covers the enemy's cell.
#[test]
fn an_edited_detection_radius_loses_a_cloaked_enemy() -> TestResult {
    let bundle = Bundle::new("detection")?;
    let shipped = bundle.load()?;
    let detector = shipped
        .units
        .archetypes()
        .find(|arch| arch.is_detector() && arch.default_locomotion.max_speed > SimScalar::ZERO)
        .cloned()
        .ok_or("a mobile detector is shipped")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let row = units
        .find(&format!("slug: \"{}\"", detector.slug))
        .ok_or("the detector's row")?;
    let edited_text = format!(
        "{}{}",
        &units[..row],
        replace_first_field(&units[row..], "detection_radius", "Some(6.0)")
    );
    std::fs::write(bundle.directory.join(FILES[0]), edited_text)?;
    let edited = bundle.load()?;
    assert_eq!(
        edited.units.get(detector.unit_type_id)?.detection_radius,
        Some(SimScalar::from_i32(6)),
        "premise: the edit reached the detector"
    );
    assert!(detector_reveals_at_eight(shipped, detector.unit_type_id)?);
    assert!(!detector_reveals_at_eight(edited, detector.unit_type_id)?);
    bundle.finish()?;
    Ok(())
}

/// Whether a holding ground unit of player 1 that hits air ever targets an air unit of
/// `attacker` striking it from over a plateau it cannot see, within 100 ticks, in `catalogs`.
fn victim_answers_from_below(
    catalogs: RuntimeCatalogs,
    attacker: UnitTypeId,
) -> Result<bool, Box<dyn std::error::Error>> {
    let victim_arch = catalogs
        .units
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && !arch.is_detector()
                && arch
                    .weapon_against(sim_types::MoverType::Air, None)
                    .is_some_and(|w| w.max_range >= SimScalar::from_i32(4))
        })
        .cloned()
        .ok_or("a ground unit that hits air")?;
    let attacker_arch = catalogs.units.get(attacker)?.clone();
    let reach = attacker_arch
        .weapon_against(sim_types::MoverType::Ground, None)
        .ok_or("the attacker hits ground")?
        .max_range
        .min(
            victim_arch
                .weapon_against(sim_types::MoverType::Air, None)
                .ok_or("the victim hits air")?
                .max_range,
        )
        + attacker_arch.collision_radius
        + victim_arch.collision_radius
        - SimScalar::from_num(0.25);
    let mut map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..32 {
        for x in 16..32 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    let mut world = SimWorld::with_catalogs(map, 9, catalogs.units, catalogs.upgrades)?;
    let over = SimVec2::new(SimScalar::from_num(16.5), SimScalar::from_num(16.5));
    let shooter = world.spawn_unit(attacker, PlayerId(0), over)?;
    let victim = world.spawn_unit(
        victim_arch.unit_type_id,
        PlayerId(1),
        SimVec2::new(over.x - reach, over.y),
    )?;
    let mut commands = vec![
        sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![shooter],
            order: sim_types::UnitOrder::attack(victim),
            queue: false,
        },
        sim_types::PlayerCommand {
            player_id: PlayerId(1),
            entities: vec![victim],
            order: sim_types::UnitOrder::HoldPosition,
            queue: false,
        },
    ];
    for tick in 0..100_u32 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
        if world
            .entities
            .get(&victim)
            .is_some_and(|v| v.current_target == Some(shooter))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// P-16 (plan `2026-11-23-vision-and-detection` D-4): a catalog copy that makes an air unit's
/// weapons `Snapshot` keeps it hidden from the ground unit it strikes from over a plateau, which
/// the shipped `Visible` weapons reveal, in the same binary.
#[test]
fn an_edited_attack_visibility_hides_an_air_attacker() -> TestResult {
    let bundle = Bundle::new("attack-visibility")?;
    let shipped = bundle.load()?;
    let attacker = shipped
        .units
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Air
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch
                    .weapon_against(sim_types::MoverType::Ground, None)
                    .is_some_and(|w| {
                        w.splash.is_none()
                            && matches!(
                                w.attack_visibility,
                                sim_types::AttackVisibility::Visible { .. }
                            )
                    })
        })
        .cloned()
        .ok_or("a shipped air unit with a Visible weapon against ground")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let row = units
        .find(&format!("slug: \"{}\"", attacker.slug))
        .ok_or("the attacker's row")?;
    let end = units[row + 1..]
        .find("slug: \"")
        .map_or(units.len(), |next| row + 1 + next);
    let edited_row = units[row..end].replace(
        "attack_visibility: Visible(reveal_ticks: 54)",
        "attack_visibility: Snapshot",
    );
    std::fs::write(
        bundle.directory.join(FILES[0]),
        format!("{}{edited_row}{}", &units[..row], &units[end..]),
    )?;
    let edited = bundle.load()?;
    assert_eq!(
        edited
            .units
            .get(attacker.unit_type_id)?
            .weapon_against(sim_types::MoverType::Ground, None)
            .map(|w| w.attack_visibility),
        Some(sim_types::AttackVisibility::Snapshot),
        "premise: the edit reached the weapon"
    );
    assert!(victim_answers_from_below(shipped, attacker.unit_type_id)?);
    assert!(!victim_answers_from_below(edited, attacker.unit_type_id)?);
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-24-hidden-harvesters` D-1, P-1 (validation): `hides_harvesters` is required on
/// every `structures.ron` row, and a structure that hides its harvesters without being a gas
/// extractor fails to load with the typed error, since in 5.0.14 the flag is a field of a
/// resource behaviour that only an extractor holds.
#[test]
fn hiding_harvesters_is_required_and_refused_without_an_extractor() -> TestResult {
    use sim_core::catalog::CatalogError;
    let structures = std::fs::read_to_string(catalog_directory().join(FILES[1]))?;
    let factions = sim_fixtures::shipped_factions();
    let units = std::fs::read_to_string(catalog_directory().join(FILES[0]))?;
    // The units load first: a structure's death spawn names its unit (plan
    // `2026-12-01-death-spawns-and-hangar-commands` D-1).
    let load = |text: &str| {
        let mut catalog = UnitCatalog::from_ron_str(&factions, &units)?;
        catalog.load_structures_from_ron_str(text)?;
        Ok::<_, SimCoreError>(catalog)
    };
    let shipped = load(&structures)?;
    let hiding = shipped
        .archetypes()
        .filter(|a| a.capabilities.hides_harvesters)
        .count();
    assert_eq!(hiding, 3, "the three gas extractors hide their harvesters");
    let plain = "is_gas_extractor: false,\n            hides_harvesters: false,";
    assert!(structures.contains(plain), "a plain structure row");
    let wrong = structures.replacen(
        plain,
        "is_gas_extractor: false,\n            hides_harvesters: true,",
        1,
    );
    let result = load(&wrong);
    assert!(
        matches!(
            &result,
            Err(SimCoreError::SpellCatalog(
                CatalogError::HidesHarvestersWithoutExtractor { .. }
            ))
        ),
        "{result:?}"
    );
    let missing = structures.replacen(plain, "is_gas_extractor: false,", 1);
    assert!(
        load(&missing).is_err(),
        "a row without the field fails to load"
    );
    Ok(())
}

/// Plan `2026-11-24-hidden-harvesters` P-1 (charter §3.3, C6): whether an extractor hides its
/// harvesters is read from `structures.ron` at run time. A bundle with one extractor's flag
/// cleared loads in the same binary with that extractor no longer hiding, and the others still
/// hiding.
#[test]
fn hiding_harvesters_is_read_at_run_time() -> TestResult {
    let bundle = Bundle::new("hides-harvesters")?;
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let hides = "hides_harvesters: true,";
    assert_eq!(text.matches(hides).count(), 3, "three hiding rows");
    std::fs::write(&path, text.replacen(hides, "hides_harvesters: false,", 1))?;
    let edited = bundle.load()?;
    // The authored extractors: a derived twin follows its source's edit.
    let extractors: Vec<bool> = edited
        .units
        .archetypes()
        .filter(|a| !edited.units.factions().is_derived(a.faction))
        .filter(|a| a.capabilities.is_gas_extractor)
        .map(|a| a.capabilities.hides_harvesters)
        .collect();
    assert_eq!(extractors.len(), 3, "three extractors");
    assert_eq!(
        extractors.iter().filter(|hides| **hides).count(),
        2,
        "{extractors:?}"
    );
    bundle.finish()?;
    Ok(())
}

/// Whether a worker of slot 0 gathering gas on a flat map with `catalogs` loaded is hidden for
/// its whole first gather (`Some(true)`), seen for all of it (`Some(false)`), or neither.
fn gas_gatherer_hidden(
    catalogs: RuntimeCatalogs,
) -> Result<Option<bool>, Box<dyn std::error::Error>> {
    let geyser = (20_u32, 6_u32);
    let map = GameMap::from_cells(
        40,
        40,
        vec![MapCell::default_ground(CliffLevel(0)); 1600],
        vec![sim_map::ResourceNode {
            pos: SimVec2::new(
                SimScalar::from_num(geyser.0) + SimScalar::HALF,
                SimScalar::from_num(geyser.1) + SimScalar::HALF,
            ),
            kind: sim_types::ResourceKind::Gas,
            remaining: 5_000,
            cell: geyser,
            placed: None,
        }],
        Vec::new(),
    )?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    let find = |test: &dyn Fn(&sim_core::UnitArchetype) -> bool| {
        world
            .catalog
            .archetypes()
            .find(|arch| test(arch))
            .map(|arch| arch.unit_type_id)
    };
    let worker_type = find(&|arch| arch.capabilities.harvester.is_some()).ok_or("a harvester")?;
    let hall_type = find(&|arch| arch.is_resource_dropoff && arch.requires_structures.is_empty())
        .ok_or("a depot")?;
    let extractor_type = find(&|arch| arch.capabilities.is_gas_extractor).ok_or("an extractor")?;
    world.spawn_structure(hall_type, PlayerId(0), 2, 2)?;
    world.spawn_structure(extractor_type, PlayerId(0), geyser.0 - 1, geyser.1 - 1)?;
    let worker = world.spawn_unit(
        worker_type,
        PlayerId(0),
        SimVec2::new(SimScalar::from_num(15), SimScalar::from_num(6)),
    )?;
    let mut commands = vec![sim_types::PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![worker],
        order: sim_types::UnitOrder::Harvest {
            target: sim_types::ResourceNodeId(0),
        },
        queue: false,
    }];
    let mut seen = Vec::new();
    for _ in 0..1_000 {
        let now = world.current_tick;
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(now),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
        let actor = &world.entities[&worker];
        if actor.task.gather_ticks > 0 {
            seen.push(
                actor.is_hidden() && !world.is_entity_available_for_combat(PlayerId(1), worker),
            );
        } else if !seen.is_empty() {
            break;
        }
    }
    Ok(if seen.iter().all(|hidden| *hidden) && !seen.is_empty() {
        Some(true)
    } else if seen.iter().all(|hidden| !*hidden) && !seen.is_empty() {
        Some(false)
    } else {
        None
    })
}

/// Plan `2026-11-24-hidden-harvesters` P-1 (charter §3.3, C6), the behaviour half: with the
/// shipped catalog a gas gatherer is hidden for its whole gather; with every extractor's
/// `hides_harvesters` set to false at run time it is seen and targetable for all of it, with no
/// rebuild.
#[test]
fn an_extractor_edited_not_to_hide_leaves_its_gatherer_seen() -> TestResult {
    let bundle = Bundle::new("hides-harvesters-behaviour")?;
    assert_eq!(gas_gatherer_hidden(bundle.load()?)?, Some(true), "shipped");
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    std::fs::write(
        &path,
        text.replace("hides_harvesters: true,", "hides_harvesters: false,"),
    )?;
    assert_eq!(gas_gatherer_hidden(bundle.load()?)?, Some(false), "edited");
    bundle.finish()?;
    Ok(())
}

/// The first shipped mobile ground archetype whose ground weapon is a missile without an area,
/// and that weapon.
fn ground_missile_archetype(
    catalogs: &RuntimeCatalogs,
) -> Option<(sim_core::UnitArchetype, sim_core::WeaponSpec)> {
    catalogs
        .units
        .archetypes()
        .filter(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .find_map(|arch| {
            arch.weapon_against(sim_types::MoverType::Ground, None)
                .filter(|w| w.projectile_speed.is_some() && w.splash.is_none())
                .map(|w| (arch.clone(), w.clone()))
        })
}

/// Authors `missile_validation: <flags>` on the ground missile of
/// [`ground_missile_archetype`] in `bundle`'s `units.ron`, before the row's first missile speed.
fn author_missile_validation(bundle: &Bundle, flags: &str) -> TestResult {
    let shipped = bundle.load()?;
    let (arch, _) = ground_missile_archetype(&shipped).ok_or("a ground missile is shipped")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let row = units
        .find(&format!("slug: \"{}\"", arch.slug))
        .ok_or("the archetype's row")?;
    let field = row
        + units[row..]
            .find("projectile_speed: Some(")
            .ok_or("the row's missile speed")?;
    let edited = format!(
        "{}missile_validation: {flags},\n                {}",
        &units[..field],
        &units[field..]
    );
    std::fs::write(bundle.directory.join(FILES[0]), edited)?;
    Ok(())
}

/// Fires `catalogs`' ground missile at an unarmed unit that Blinks (a scratch `BlinkTeleport`
/// ability, none being shipped) while the missile flies; returns whether the unit was struck.
fn blinker_struck(catalogs: RuntimeCatalogs) -> Result<bool, Box<dyn std::error::Error>> {
    let (shooter_arch, _) =
        ground_missile_archetype(&catalogs).ok_or("a shipped weapon is a ground missile")?;
    let mut units = catalogs.units;
    let mut blinker = shooter_arch.clone();
    blinker.unit_type_id = UnitTypeId(
        units
            .archetypes()
            .map(|a| a.unit_type_id.0)
            .max()
            .unwrap_or(0)
            + 1,
    );
    "scratch_blinker".clone_into(&mut blinker.slug);
    blinker.weapon = None;
    blinker.ground_weapon = None;
    blinker.air_weapon = None;
    blinker.abilities = vec![sim_types::AbilitySpec {
        name: "scratch blink".into(),
        target_kind: sim_types::AbilityTargetKind::TargetPosition,
        energy_cost: SimScalar::ZERO,
        cast_range: SimScalar::from_i32(30),
        cooldown_ticks: 0,
        effect: sim_types::AbilityEffectSpec::BlinkTeleport {
            max_range: SimScalar::from_i32(30),
            cooldown_ticks: 0,
            placement_range: SimScalar::ZERO,
            after_effect: None,
        },
        leave_name: None,
        cast_backswing_ticks: 0,
        single_caster: true,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::from_i32(360),
        transient: false,
        channel: None,
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    }];
    let blinker_type = blinker.unit_type_id;
    units.register(blinker);
    let mut world = SimWorld::with_catalogs(
        GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?,
        0xB23,
        units,
        catalogs.upgrades,
    )?;
    let shooter = world.spawn_unit(
        shooter_arch.unit_type_id,
        PlayerId(0),
        SimVec2::from_i32(12, 16),
    )?;
    let target = world.spawn_unit(blinker_type, PlayerId(1), SimVec2::from_i32(16, 16))?;
    let vitals = |world: &SimWorld| world.entities.get(&target).map(|t| (t.hp, t.shields));
    let full = vitals(&world);
    world
        .entities
        .get_mut(&shooter)
        .ok_or("spawned")?
        .issue_order(sim_types::UnitOrder::attack(target), false)
        .map_err(|error| format!("{error:?}"))?;
    let step = |world: &mut SimWorld, tick: u32| {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    };
    let mut tick = 1;
    while world.projectiles.is_empty() {
        assert!(tick < 100, "the missile launched within 100 ticks");
        step(&mut world, tick);
        tick += 1;
    }
    assert!(
        world.execute_ability(target, 0, Some(SimVec2::from_i32(16, 19)), None),
        "the blink is admitted"
    );
    for later in tick..tick + 200 {
        step(&mut world, later);
        if world.projectiles.is_empty() {
            break;
        }
    }
    Ok(vitals(&world) != full)
}

/// P-2 (plan `2026-11-24-weapon-validation` D-1, D-4): authoring `missile_validation: (weapon:
/// true, teleport: false)` on the shipped ground missile makes it follow a Blink and strike, in
/// the same binary; the shipped default drops the blinker.
#[test]
fn an_authored_teleport_validation_off_follows_the_blink() -> TestResult {
    let bundle = Bundle::new("teleport-validation")?;
    let shipped = bundle.load()?;
    author_missile_validation(&bundle, "(weapon: true, teleport: false)")?;
    let edited = bundle.load()?;
    let (_, edited_weapon) =
        ground_missile_archetype(&edited).ok_or("the edited missile is still shipped")?;
    assert_eq!(
        edited_weapon.missile_validation,
        sim_types::MissileValidation {
            weapon: true,
            teleport: false,
        },
        "premise: the edit reached the ground missile"
    );
    assert!(
        !blinker_struck(shipped)?,
        "the shipped missile drops a target that blinks"
    );
    assert!(
        blinker_struck(edited)?,
        "the authored flag follows the blink and strikes"
    );
    bundle.finish()?;
    Ok(())
}

/// Fires `catalogs`' ground missile at an unarmed unit that cloaks, undetected, right after the
/// launch; returns whether the missile still homes on it one tick later.
fn missile_keeps_a_cloaked_target(
    catalogs: RuntimeCatalogs,
) -> Result<bool, Box<dyn std::error::Error>> {
    let (shooter_arch, _) =
        ground_missile_archetype(&catalogs).ok_or("a shipped weapon is a ground missile")?;
    let mut units = catalogs.units;
    let mut dummy = shooter_arch.clone();
    dummy.unit_type_id = UnitTypeId(
        units
            .archetypes()
            .map(|a| a.unit_type_id.0)
            .max()
            .unwrap_or(0)
            + 1,
    );
    "scratch_unarmed_target".clone_into(&mut dummy.slug);
    dummy.weapon = None;
    dummy.ground_weapon = None;
    dummy.air_weapon = None;
    let dummy_type = dummy.unit_type_id;
    units.register(dummy);
    let mut world = SimWorld::with_catalogs(
        GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?,
        0xB33,
        units,
        catalogs.upgrades,
    )?;
    let shooter = world.spawn_unit(
        shooter_arch.unit_type_id,
        PlayerId(0),
        SimVec2::from_i32(10, 16),
    )?;
    let target = world.spawn_unit(dummy_type, PlayerId(1), SimVec2::from_i32(16, 16))?;
    world
        .entities
        .get_mut(&shooter)
        .ok_or("spawned")?
        .issue_order(sim_types::UnitOrder::attack(target), false)
        .map_err(|error| format!("{error:?}"))?;
    let step = |world: &mut SimWorld, tick: u32| {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    };
    let mut tick = 1;
    while world.projectiles.is_empty() {
        assert!(tick < 100, "the missile launched within 100 ticks");
        step(&mut world, tick);
        tick += 1;
    }
    world
        .entities
        .get_mut(&target)
        .ok_or("in flight")?
        .is_cloaked = true;
    step(&mut world, tick);
    Ok(world
        .projectiles
        .first()
        .is_some_and(|missile| missile.target_id == Some(target)))
}

/// P-4 (plan `2026-11-24-weapon-validation` D-1, D-4): authoring `missile_validation: (weapon:
/// false, teleport: true)`, the Brood Lord's flags, on the shipped ground missile makes it keep
/// homing on a target that cloaks undetected, in the same binary; the shipped default drops it.
#[test]
fn an_authored_weapon_validation_off_follows_a_cloaking_target() -> TestResult {
    let bundle = Bundle::new("weapon-validation")?;
    let shipped = bundle.load()?;
    author_missile_validation(&bundle, "(weapon: false, teleport: true)")?;
    let edited = bundle.load()?;
    let (_, edited_weapon) =
        ground_missile_archetype(&edited).ok_or("the edited missile is still shipped")?;
    assert!(
        !edited_weapon.missile_validation.weapon,
        "premise: the edit reached the ground missile"
    );
    assert!(
        !missile_keeps_a_cloaked_target(shipped)?,
        "the shipped missile drops a target that cloaks"
    );
    assert!(
        missile_keeps_a_cloaked_target(edited)?,
        "the authored flag keeps homing on it"
    );
    bundle.finish()?;
    Ok(())
}

/// The turret angles of a unit of `shooter_type` (with a turreted weapon) on the ticks of its
/// first swing, from its start to its release, in `catalogs`: it stands at (8, 8) facing south
/// under a player's attack on an enemy of `target_type` 4 south of it, which walks east across
/// its front.
fn turret_through_first_swing(
    catalogs: RuntimeCatalogs,
    shooter_type: UnitTypeId,
    target_type: UnitTypeId,
) -> Result<Vec<sim_types::SimAngle>, Box<dyn std::error::Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    let shooter = world.spawn_unit(shooter_type, PlayerId(0), SimVec2::from_i32(8, 8))?;
    let target = world.spawn_unit(target_type, PlayerId(1), SimVec2::from_i32(8, 12))?;
    let unit = world.entities.get_mut(&shooter).ok_or("shooter")?;
    unit.heading = sim_types::SimAngle::DEG_90;
    unit.turret_angle = sim_types::SimAngle::DEG_90;
    let mut commands = vec![
        sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![shooter],
            order: sim_types::UnitOrder::AttackTarget {
                target,
                origin: sim_types::AttackOrigin::Explicit,
            },
            queue: false,
        },
        sim_types::PlayerCommand {
            player_id: PlayerId(1),
            entities: vec![target],
            order: sim_types::UnitOrder::Move {
                target: SimVec2::from_i32(28, 12),
            },
            queue: false,
        },
    ];
    let mut angles = Vec::new();
    for tick in 0..40_u32 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
        let unit = world.entities.get(&shooter).ok_or("shooter")?;
        let winding = matches!(unit.weapon_phase, sim_core::WeaponPhase::Windup { .. });
        if winding || !angles.is_empty() {
            angles.push(unit.turret_angle);
        }
        if !winding && !angles.is_empty() {
            return Ok(angles);
        }
    }
    Err("the shooter never completed a swing".into())
}

/// Plan `2026-11-24-fire-rules` P-10, the lock half: removing the shipped
/// `locks_turret_while_firing: true` from a copied `units.ron` makes its unit's turret turn
/// through its wind-up at a target walking across its front, in the same binary.
#[test]
fn an_authored_lock_off_turns_the_turret() -> TestResult {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let shooter = shipped
        .units
        .archetypes()
        .find(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                && archetype
                    .weapon
                    .as_ref()
                    .is_some_and(|weapon| weapon.locks_turret_while_firing)
        })
        .ok_or("a shipped ground weapon locks its turret")?;
    let (shooter_type, faction) = (shooter.unit_type_id, shooter.faction);
    let flags = shooter
        .weapon
        .as_ref()
        .map(|weapon| weapon.target_flags)
        .ok_or("the shooter's weapon")?;
    let target_type = shipped
        .units
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                && archetype.faction != faction
                && archetype.default_locomotion.max_speed > SimScalar::ZERO
                && flags.intersects(archetype.attributes)
                && archetype.max_hp >= SimScalar::from_i32(100)
        })
        .min_by_key(|archetype| archetype.unit_type_id)
        .ok_or("a ground unit of another faction the weapon strikes")?
        .unit_type_id;

    let bundle = Bundle::new("turret-lock")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let lock = "locks_turret_while_firing: true,\n";
    assert_eq!(units.matches(lock).count(), 1, "premise: one shipped lock");
    std::fs::write(bundle.directory.join(FILES[0]), units.replacen(lock, "", 1))?;
    let edited = bundle.load()?;
    assert!(
        !edited
            .units
            .get(shooter_type)?
            .weapon
            .as_ref()
            .ok_or("the edited weapon")?
            .locks_turret_while_firing,
        "premise: the edited weapon reads the engine default"
    );
    let locked = turret_through_first_swing(shipped, shooter_type, target_type)?;
    let free = turret_through_first_swing(edited, shooter_type, target_type)?;
    assert!(
        locked.iter().all(|angle| *angle == locked[0]),
        "the shipped turret holds through its swing: {locked:?}"
    );
    assert!(
        free.iter().any(|angle| *angle != free[0]),
        "the edited turret turns through its swing: {free:?}"
    );
    bundle.finish()?;
    Ok(())
}

/// The life and shields an air enemy holding beside the path loses while a unit of `shooter_type`
/// chases, under a player's attack, an air enemy of `enemy_type` that flees at twice its own
/// speed, for 80 ticks, in `catalogs`. The two enemies are of `enemy_type`; the fleeing one's
/// speed is scaled in this world's copy of the catalog only.
fn damage_dealt_in_a_chase(
    catalogs: RuntimeCatalogs,
    shooter_type: UnitTypeId,
    enemy_type: UnitTypeId,
) -> Result<SimScalar, Box<dyn std::error::Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    let speed = world
        .catalog
        .get(shooter_type)?
        .default_locomotion
        .max_speed;
    let mut fleeing_arch = world.catalog.get(enemy_type)?.clone();
    fleeing_arch.unit_type_id = UnitTypeId(
        world
            .catalog
            .archetypes()
            .map(|arch| arch.unit_type_id.0)
            .max()
            .unwrap_or(0)
            + 1,
    );
    "scratch_fleeing".clone_into(&mut fleeing_arch.slug);
    fleeing_arch.default_locomotion.max_speed = speed * SimScalar::from_i32(2);
    fleeing_arch.default_locomotion.acceleration *= SimScalar::from_i32(4);
    let fleeing_type = fleeing_arch.unit_type_id;
    world.catalog.register(fleeing_arch);
    let shooter = world.spawn_unit(shooter_type, PlayerId(0), SimVec2::from_i32(10, 30))?;
    let fleeing = world.spawn_unit(fleeing_type, PlayerId(1), SimVec2::from_i32(17, 30))?;
    let passed = world.spawn_unit(enemy_type, PlayerId(1), SimVec2::from_i32(20, 31))?;
    let life = |world: &SimWorld| {
        world
            .entities
            .get(&passed)
            .map_or(SimScalar::ZERO, |e| e.hp + e.shields)
    };
    let before = life(&world);
    let command = |player: u8, unit, order| sim_types::PlayerCommand {
        player_id: PlayerId(player),
        entities: vec![unit],
        order,
        queue: false,
    };
    let mut commands = vec![
        command(
            0,
            shooter,
            sim_types::UnitOrder::AttackTarget {
                target: fleeing,
                origin: sim_types::AttackOrigin::Explicit,
            },
        ),
        command(
            1,
            fleeing,
            sim_types::UnitOrder::Move {
                target: SimVec2::from_i32(62, 30),
            },
        ),
        command(1, passed, sim_types::UnitOrder::HoldPosition),
    ];
    for tick in 0..80_u32 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
    }
    Ok(before - life(&world))
}

/// Plan `2026-11-24-fire-rules` P-10, the target half: removing the shipped
/// `fires_at_other_targets: true` of an air weapon that fires while moving from a copied
/// `units.ron` makes its unit hold fire at an enemy it passes while it chases its attack order's
/// target, in the same binary.
#[test]
fn an_authored_order_target_only_weapon_holds_in_a_chase() -> TestResult {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let shooter = shipped
        .units
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Air
                && archetype.air_weapon.as_ref().is_some_and(|weapon| {
                    weapon.fires_at_other_targets
                        && weapon.allowed_movement == sim_types::AllowedMovement::Moving
                })
        })
        .min_by_key(|archetype| archetype.unit_type_id)
        .ok_or("a shipped air weapon fires at other targets while moving")?;
    let (shooter_type, faction) = (shooter.unit_type_id, shooter.faction);
    let enemy_type = shipped
        .units
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Air
                && archetype.faction != faction
                && archetype.default_locomotion.max_speed > SimScalar::ZERO
                && archetype.max_hp >= SimScalar::from_i32(100)
        })
        .min_by_key(|archetype| archetype.unit_type_id)
        .ok_or("an air unit of another faction")?
        .unit_type_id;

    let bundle = Bundle::new("order-target-only")?;
    let path = bundle.directory.join(FILES[0]);
    let units = std::fs::read_to_string(&path)?;
    // The shooter's own row: from its slug to the next slug.
    let start = units
        .find(&format!("slug: \"{}\"", shooter.slug))
        .ok_or("the shooter's row")?;
    let end = start
        + 6
        + units[start + 6..]
            .find("slug: \"")
            .unwrap_or(units.len() - start - 6);
    let row = &units[start..end];
    let option = "fires_at_other_targets: true,\n";
    assert_eq!(
        row.matches(option).count(),
        1,
        "premise: one option in the row"
    );
    let edited_row = row.replacen(option, "", 1);
    std::fs::write(
        &path,
        format!("{}{edited_row}{}", &units[..start], &units[end..]),
    )?;
    let edited = bundle.load()?;
    assert!(
        !edited
            .units
            .get(shooter_type)?
            .air_weapon
            .as_ref()
            .ok_or("the edited weapon")?
            .fires_at_other_targets,
        "premise: the edited weapon reads the engine default"
    );
    let shipped_damage = damage_dealt_in_a_chase(shipped, shooter_type, enemy_type)?;
    let edited_damage = damage_dealt_in_a_chase(edited, shooter_type, enemy_type)?;
    assert!(
        shipped_damage > SimScalar::ZERO,
        "the shipped unit strikes the enemy it passes in the chase"
    );
    assert_eq!(
        edited_damage,
        SimScalar::ZERO,
        "the edited unit holds fire in the chase"
    );
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-25-rallies` D-1 (charter §3.3, C6): rally slots are read from `structures.ron`
/// at run time. With the shipped rows a non-worker made by a structure with a worker slot gets
/// no order while only the auto-rallied worker slot is set; a copy that gives that structure one
/// unrestricted slot (and fills it by the auto-rally) restores the rule of one rally for all in
/// the same binary, and the non-worker walks to the field. A copy whose exclusion names no unit
/// is refused, naming the field.
#[test]
fn rally_slots_are_read_at_run_time() -> TestResult {
    use sim_map::{ResourceKind, ResourceNode};
    let bundle = Bundle::new("rally-slots")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let two_slots = text
        .find("rally: Some((max_waypoints: 32, slots: [\n")
        .ok_or("no structure with a slot list over several lines")?;
    let end = two_slots + text[two_slots..].find("])),").ok_or("unterminated")? + "])),".len();
    let hall_slug = text[..two_slots]
        .rmatch_indices("slug: \"")
        .next()
        .map(|(at, _)| &text[at + 7..])
        .and_then(|rest| rest.split('"').next())
        .ok_or("no slug")?
        .to_owned();
    let mut one_slot = text.clone();
    one_slot.replace_range(
        two_slots..end,
        "rally: Some((max_waypoints: 32, slots: [(label: \"Set Rally Point\")])),",
    );
    let one_slot = one_slot.replacen("kinds: [Mineral], slot: 1)", "kinds: [Mineral])", 3);
    std::fs::write(&path, &one_slot)?;
    let edited = bundle.load()?;
    std::fs::write(
        &path,
        text.replacen("excludes: [\"", "excludes: [\"no_such_unit\", \"", 1),
    )?;
    let unknown = bundle.load();
    bundle.finish()?;
    assert!(
        matches!(&unknown, Err(error) if format!("{error:?}").contains("rally.slots.excludes")),
        "{unknown:?}"
    );

    let order_of_new_non_worker = |catalogs: RuntimeCatalogs| -> Result<
        Option<sim_types::UnitOrder>,
        Box<dyn std::error::Error>,
    > {
        let field = ResourceNode {
            pos: SimVec2::new(SimScalar::from_num(12.5), SimScalar::from_num(12.5)),
            kind: ResourceKind::Mineral,
            remaining: 1500,
            cell: (12, 12),
            placed: None,
        };
        let map = GameMap::from_cells(
            32,
            32,
            vec![MapCell::default_ground(CliffLevel(0)); 32 * 32],
            vec![field],
            vec![],
        )?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, UpgradeCatalog::default())?;
        let hall = world.catalog.get_by_slug(&hall_slug).ok_or("hall")?.clone();
        // The hall's non-workers come from its larva (plan
        // `2026-12-02-morphs-larva-warpin-power` WP7): one without a requirement.
        let larva = world
            .catalog
            .get(
                hall.capabilities
                    .larva
                    .as_ref()
                    .ok_or("a larva spawner")?
                    .larva,
            )?
            .clone();
        let product = larva
            .capabilities
            .morphs
            .iter()
            .filter(|morph| morph.hatch_range.is_some() && morph.requires_structures.is_empty())
            .filter_map(|morph| world.catalog.get_by_slug(&morph.into))
            .find(|p| p.capabilities.harvester.is_none())
            .ok_or("a non-worker without prerequisites")?
            .unit_type_id;
        let id = world.spawn_structure(hall.unit_type_id, PlayerId(0), 4, 10)?;
        // More larva than the natural cap, so no natural larva appears while the test waits.
        for _ in 0..4 {
            world.spawn_larva(id)?.ok_or("a place for a larva")?;
        }
        assert!(!world.entities[&id].rallies.is_empty(), "auto-rallied");
        let bank = &mut world.player_resources[sim_types::PlayerSlot::ALL[0]];
        bank.minerals = 10_000;
        bank.gas = 10_000;
        world.try_queue_production(PlayerId(0), &[id], product)?;
        let next = world.next_entity_id;
        for _ in 0..world.catalog.get(product)?.build_time_ticks + 2 {
            world.step(&sim_types::TickBundle {
                tick: sim_types::Tick(world.current_tick + 1),
                commands: Vec::new(),
                state_checksum: None,
            });
            if world.next_entity_id > next {
                let child = &world.entities[&sim_types::EntityId(next)];
                return Ok(child.order_queue.front().cloned());
            }
        }
        Err("the product never appeared".into())
    };
    assert_eq!(order_of_new_non_worker(shipped)?, None);
    assert!(
        matches!(
            order_of_new_non_worker(edited)?,
            Some(sim_types::UnitOrder::Move { .. })
        ),
        "one slot for all sends the non-worker to the field"
    );
    Ok(())
}

/// The ticks, of 300, on which a unit of `walker` walking east under a Move from (8, 30) to
/// (56, 30), hull and turret facing east, has its turret off its hull, while it passes an idle
/// enemy worker of `worker` standing 4 north of its path, in `catalogs`.
fn turret_off_hull_ticks(
    catalogs: RuntimeCatalogs,
    walker: UnitTypeId,
    worker: UnitTypeId,
) -> Result<usize, Box<dyn std::error::Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    let unit = world.spawn_unit(walker, PlayerId(0), SimVec2::from_i32(8, 30))?;
    let entity = world.entities.get_mut(&unit).ok_or("walker")?;
    entity.heading = sim_types::SimAngle::ZERO;
    entity.turret_angle = sim_types::SimAngle::ZERO;
    world.spawn_unit(worker, PlayerId(1), SimVec2::from_i32(30, 34))?;
    let mut off = 0;
    for tick in 0..300 {
        let commands = if tick == 0 {
            vec![sim_types::PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![unit],
                order: sim_types::UnitOrder::Move {
                    target: SimVec2::from_i32(56, 30),
                },
                queue: false,
            }]
        } else {
            Vec::new()
        };
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands,
            state_checksum: None,
        });
        let entity = world.entities.get(&unit).ok_or("walker")?;
        off += usize::from(entity.turret_angle != entity.heading);
    }
    Ok(off)
}

/// T-11 of plan `2026-11-26-turret-tracking-weapon` (charter §3.3, zero recompilation), extended
/// by Amendment 2: in the same binary, removing the shipped `turret_tracks_any_enemy: true` from
/// one unit's row of a copied `units.ron` leaves that unit's turret along the hull while it walks
/// past an enemy, for every shipped tracking unit that walks on the ground plane (the Siege Tank
/// analogue's hidden weapon and the Immortal and Colossus analogues' own weapons alike), and
/// adding the field to another turreted ground weapon makes that unit's turret aim at the enemy.
#[test]
fn turret_tracking_follows_the_data() -> TestResult {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let ground_weapon = |archetype: &sim_core::UnitArchetype| {
        archetype
            .weapon_against(sim_types::MoverType::Ground, None)
            .cloned()
    };
    let mobile_ground = |archetype: &sim_core::UnitArchetype| {
        archetype.default_locomotion.mover_type != sim_types::MoverType::Air
            && archetype.default_locomotion.max_speed > SimScalar::ZERO
    };
    let trackers: Vec<(UnitTypeId, String, sim_types::AttributeFlags)> = shipped
        .units
        .archetypes()
        .filter_map(|archetype| {
            let weapon = ground_weapon(archetype)?;
            (mobile_ground(archetype) && weapon.turret_tracks_any_enemy).then(|| {
                (
                    archetype.unit_type_id,
                    archetype.slug.clone(),
                    weapon.target_flags,
                )
            })
        })
        .collect();
    assert!(
        trackers.len() >= 2,
        "premise: shipped tracking turrets of both sources: {trackers:?}"
    );
    let flags = trackers
        .iter()
        .fold(sim_types::AttributeFlags::empty(), |all, tracker| {
            all | tracker.2
        });
    let other = shipped
        .units
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                && archetype.default_locomotion.max_speed > SimScalar::ZERO
                && ground_weapon(archetype).is_some_and(|weapon| {
                    weapon.has_turret
                        && !weapon.turret_tracks_any_enemy
                        && !weapon.fires_outside_attack_order
                        && weapon.target_flags.intersects(flags)
                })
        })
        .min_by_key(|archetype| archetype.unit_type_id)
        .ok_or("another shipped turreted ground weapon")?;
    let (other_type, other_slug) = (other.unit_type_id, other.slug.clone());
    let worker = shipped
        .units
        .archetypes()
        .filter(|archetype| {
            archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                && archetype.default_locomotion.max_speed > SimScalar::ZERO
                && archetype.harvester.is_some()
                && archetype.acquire_level == sim_core::catalog::AcquireLevel::Defensive
                && trackers
                    .iter()
                    .all(|tracker| tracker.2.intersects(archetype.attributes))
        })
        .min_by_key(|archetype| archetype.unit_type_id)
        .ok_or("a shipped worker every tracker strikes")?
        .unit_type_id;

    let bundle = Bundle::new("turret-tracking")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let flag = "turret_tracks_any_enemy: true,\n";
    assert_eq!(
        units.matches(flag).count(),
        trackers.len(),
        "premise: one flag per shipped tracking turret"
    );
    for (tracker_type, slug, _) in &trackers {
        let row = units
            .find(&format!("slug: \"{slug}\""))
            .ok_or("the tracker's row")?;
        let at = units[row..].find(flag).ok_or("the tracker's flag")? + row;
        let mut cleared_units = units.clone();
        cleared_units.replace_range(at..at + flag.len(), "");
        std::fs::write(bundle.directory.join(FILES[0]), cleared_units)?;
        let cleared = bundle.load()?;
        assert!(
            ground_weapon(cleared.units.get(*tracker_type)?)
                .is_some_and(|w| !w.turret_tracks_any_enemy),
            "premise: {slug}'s flag is cleared"
        );
        let shipped_tracker = turret_off_hull_ticks(shipped.clone(), *tracker_type, worker)?;
        let cleared_tracker = turret_off_hull_ticks(cleared, *tracker_type, worker)?;
        assert!(
            shipped_tracker > 10,
            "the shipped turret of {slug} tracks ({shipped_tracker})"
        );
        assert_eq!(
            cleared_tracker, 0,
            "with {slug}'s field removed its turret stays on the hull"
        );
    }
    let anchor = format!("slug: \"{other_slug}\"");
    let start = units.find(&anchor).ok_or("the other unit's row")?;
    let turret = units[start..]
        .find("has_turret: true,")
        .ok_or("the other unit's turret")?
        + start;
    let mut added = units.clone();
    added.insert_str(turret, "turret_tracks_any_enemy: true, ");
    std::fs::write(bundle.directory.join(FILES[0]), added)?;
    let set = bundle.load()?;
    assert!(
        ground_weapon(set.units.get(other_type)?).is_some_and(|w| w.turret_tracks_any_enemy),
        "premise: the edited weapon tracks"
    );

    let shipped_other = turret_off_hull_ticks(shipped, other_type, worker)?;
    let set_other = turret_off_hull_ticks(set, other_type, worker)?;
    assert_eq!(
        shipped_other, 0,
        "the other shipped turret stays on the hull"
    );
    assert!(
        set_other > 10,
        "with the field added the other turret tracks ({set_other})"
    );
    bundle.finish()?;
    Ok(())
}

/// V-20 (plan `2026-11-27-launch-and-spell-visibility` D-1): a spell damage's visibility is read
/// from `ability_effects.ron` at run time. Under the shipped file the storm's first hit on a unit
/// whose player does not see the caster lists the caster to that player; a copied file authoring
/// `visibility: Hidden` on that first hit lists nothing, in the same binary.
#[test]
fn an_edited_spell_visibility_changes_the_storms_image_without_recompiling() -> TestResult {
    let bundle = Bundle::new("spell-visibility")?;
    let effects = std::fs::read_to_string(bundle.directory.join(FILES[5]))?;
    let first_hit = "responses: (acquire: true, flee: true),         // ResponseFlags Acquire, Flee, :2093-2094";
    assert_eq!(
        effects.matches(first_hit).count(),
        1,
        "premise: the storm's first hit"
    );
    std::fs::write(
        bundle.directory.join(FILES[5]),
        effects.replace(
            first_hit,
            &format!("{first_hit}\n                visibility: Hidden,"),
        ),
    )?;
    let mut listed = Vec::new();
    for catalogs in [
        RuntimeCatalogs::load_from_directory(catalog_directory())?,
        bundle.load()?,
    ] {
        let map = GameMap::new(48, 16, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        world.catalog.set_attack_snapshot_cap(None);
        let root = world
            .catalog
            .spells()
            .effect_id("psionic_storm")
            .ok_or("the shipped storm")?;
        let (caster_kind, _) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let index = archetype.abilities.iter().position(|ability| {
                    matches!(&ability.effect, sim_types::AbilityEffectSpec::Effect(key) if key == "psionic_storm")
                })?;
                Some((archetype.unit_type_id, index))
            })
            .ok_or("a shipped storm caster")?;
        let victim_kind = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.max_hp > SimScalar::from_i32(30)
                    && archetype.default_locomotion.max_speed > SimScalar::ZERO
                    && archetype.weapon.is_none()
                    && archetype.ground_weapon.is_none()
                    && archetype.air_weapon.is_none()
                    && matches!(archetype.shape, ShapeKind::UnitSphere)
            })
            .ok_or("an unarmed unit")?
            .unit_type_id;
        // Far apart: neither sees the other.
        let caster = world.spawn_unit(caster_kind, PlayerId(0), SimVec2::from_i32(44, 8))?;
        let victim = world.spawn_unit(victim_kind, PlayerId(1), SimVec2::from_i32(4, 8))?;
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        let position = world.entities[&caster].position;
        world.run_effect(
            root,
            sim_types::EffectContext {
                owner: PlayerId(0),
                caster: Some(caster),
                ability: sim_types::AbilitySource::default(),
                origin: position,
                source_point: position,
                target: sim_types::EffectTarget::Point(world.entities[&victim].position),
                cast_point: None,
            },
        );
        let mut view = sim_types::PlayerView::default();
        world.write_player_view(PlayerId(1), &mut view);
        listed.push(view.attack_snapshots.len());
    }
    assert_eq!(
        listed,
        [1, 0],
        "the shipped first hit lists the caster, the edited one nothing"
    );
    bundle.finish()?;
    Ok(())
}

/// Plays the structure whose ground weapon flies movers against an unarmed mobile ground unit
/// `edge` world units away, edge to edge, on the catalogs `catalogs`; returns the flight in
/// ticks, the release tick counted (plan `2026-11-27-weapon-delivery` W-12).
fn mover_structure_flight(
    catalogs: RuntimeCatalogs,
    edge: f64,
) -> Result<u32, Box<dyn std::error::Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    let structure = world
        .catalog
        .archetypes()
        .find(|archetype| {
            matches!(archetype.shape, ShapeKind::BuildingDome { .. })
                && archetype
                    .ground_weapon
                    .as_ref()
                    .is_some_and(|weapon| !weapon.missile_movers.is_empty())
        })
        .ok_or("a structure ground weapon with movers")?
        .clone();
    let victim = world
        .catalog
        .archetypes()
        .find(|archetype| {
            archetype.max_hp > SimScalar::from_i32(30)
                && archetype.default_locomotion.max_speed > SimScalar::ZERO
                && archetype.weapon.is_none()
                && archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                && !matches!(archetype.shape, ShapeKind::BuildingDome { .. })
        })
        .ok_or("an unarmed mobile ground unit")?
        .clone();
    let dome = world.spawn_structure(structure.unit_type_id, PlayerId(0), 6, 15)?;
    let origin = world.entities[&dome].position;
    let at = SimVec2::new(
        origin.x + structure.collision_radius + victim.collision_radius + SimScalar::from_num(edge),
        origin.y,
    );
    let target = world.spawn_unit(victim.unit_type_id, PlayerId(1), at)?;
    let full = world.entities[&target].hp + world.entities[&target].shields;
    world
        .entities
        .get_mut(&dome)
        .ok_or("dome")?
        .issue_order(sim_types::UnitOrder::attack(target), false)
        .map_err(|error| format!("{error:?}"))?;
    let mut released = None;
    for tick in 1..=120 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        if released.is_none() && !world.projectiles.is_empty() {
            released = Some(tick);
        }
        let now = world
            .entities
            .get(&target)
            .map_or(SimScalar::ZERO, |e| e.hp + e.shields);
        if now != full {
            let released = released.unwrap_or(tick);
            return Ok(tick - released + 1);
        }
    }
    Err("the tentacle landed within 120 ticks".into())
}

/// W-17 (plan `2026-11-27-weapon-delivery` D-2): the movers are catalog data read at run time.
/// In a copied `structures.ron`, a slower long band lengthens the tentacle's flight at edge 5,
/// and removing the short band shortens it at edge 2 (the long band is the faster), in the same
/// binary.
#[test]
fn edited_missile_movers_change_a_flight_without_recompiling() -> TestResult {
    let shipped = |edge| -> Result<u32, Box<dyn std::error::Error>> {
        mover_structure_flight(
            RuntimeCatalogs::load_from_directory(catalog_directory())?,
            edge,
        )
    };
    let edited =
        |label: &str, from: &str, to: &str, edge| -> Result<u32, Box<dyn std::error::Error>> {
            let bundle = Bundle::new(label)?;
            let structures = std::fs::read_to_string(bundle.directory.join(FILES[1]))?;
            assert_eq!(
                structures.matches(from).count(),
                1,
                "premise: {from:?} is authored once"
            );
            std::fs::write(
                bundle.directory.join(FILES[1]),
                structures.replace(from, to),
            )?;
            let flight = mover_structure_flight(bundle.load()?, edge);
            bundle.finish()?;
            flight
        };
    let long_band = "(up_to_range: None, phases: [(speed: Some(0.672), acceleration: 0.43904, max_speed: 11.2, ends: None)])";
    let slower = "(up_to_range: None, phases: [(speed: Some(0.672), acceleration: 0.0, max_speed: 0.672, ends: None)])";
    let at_five = (
        shipped(5.0)?,
        edited("slow-long-band", long_band, slower, 5.0)?,
    );
    assert!(
        at_five.1 > at_five.0,
        "a slower long band flies longer: {at_five:?}"
    );
    let short_band = "(up_to_range: Some(3.0), phases: [(speed: Some(0.056), acceleration: 0.03136, max_speed: 1.12, ends: Some(Flown(0.3)), throw: Some((vector: (0.0, -1.0, 0.6)))), (speed: None, acceleration: 0.43904, max_speed: 11.2, ends: None, turn_rate: Some(10.08))]),";
    let at_two = (shipped(2.0)?, edited("no-short-band", short_band, "", 2.0)?);
    assert!(
        at_two.1 < at_two.0,
        "without the short band it strikes sooner: {at_two:?}"
    );
    Ok(())
}

/// Plays the shipped attacker `is_attacker` selects (a structure when it has a dome) against an
/// unarmed, held copy of the first mobile `victim_layer` unit without weapons, `edge` world units
/// away edge to edge, on `catalogs`; returns the first strike's flight in ticks, the release tick
/// counted (plan `2026-11-28-missile-movers-b52` M-17).
fn mover_flight(
    catalogs: RuntimeCatalogs,
    is_attacker: impl Fn(&sim_core::catalog::UnitArchetype) -> bool,
    victim_layer: sim_types::MoverType,
    edge: f64,
) -> Result<u32, Box<dyn std::error::Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    let attacker = world
        .catalog
        .archetypes()
        .find(|archetype| is_attacker(archetype))
        .ok_or("the attacker")?
        .clone();
    let victim = world
        .catalog
        .archetypes()
        .find(|archetype| {
            archetype.default_locomotion.max_speed > SimScalar::ZERO
                && archetype.default_locomotion.mover_type == victim_layer
                && archetype.weapon.is_none()
                && archetype.ground_weapon.is_none()
                && archetype.air_weapon.is_none()
                && !matches!(archetype.shape, ShapeKind::BuildingDome { .. })
        })
        .ok_or("an unarmed mobile victim")?
        .clone();
    let shooter = if matches!(attacker.shape, ShapeKind::BuildingDome { .. }) {
        world.spawn_structure(attacker.unit_type_id, PlayerId(0), 6, 15)?
    } else {
        world.spawn_unit(attacker.unit_type_id, PlayerId(0), SimVec2::from_i32(7, 16))?
    };
    let origin = world.entities[&shooter].position;
    let at = SimVec2::new(
        origin.x + attacker.collision_radius + victim.collision_radius + SimScalar::from_num(edge),
        origin.y,
    );
    let target = world.spawn_unit(victim.unit_type_id, PlayerId(1), at)?;
    let entity = world.entities.get_mut(&target).ok_or("target")?;
    entity
        .issue_order(sim_types::UnitOrder::HoldPosition, false)
        .map_err(|error| format!("{error:?}"))?;
    let full = entity.hp + entity.shields;
    world
        .entities
        .get_mut(&shooter)
        .ok_or("shooter")?
        .issue_order(sim_types::UnitOrder::attack(target), false)
        .map_err(|error| format!("{error:?}"))?;
    let mut released = None;
    for tick in 1..=120 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        if released.is_none() && !world.projectiles.is_empty() {
            released = Some(tick);
        }
        let now = world
            .entities
            .get(&target)
            .map_or(SimScalar::ZERO, |e| e.hp + e.shields);
        if now != full {
            return Ok(tick - released.unwrap_or(tick) + 1);
        }
    }
    Err("the missile landed within 120 ticks".into())
}

/// The Viking analogue: the mobile air unit whose air weapon flies movers and reaches 9.
fn is_viking(archetype: &sim_core::catalog::UnitArchetype) -> bool {
    archetype.default_locomotion.mover_type == sim_types::MoverType::Air
        && archetype.default_locomotion.max_speed > SimScalar::ZERO
        && archetype.air_weapon.as_ref().is_some_and(|weapon| {
            !weapon.missile_movers.is_empty() && weapon.max_range == SimScalar::from_i32(9)
        })
}

/// Plays `is_attacker`'s flight at `edge` on the shipped catalogs, and on a copy whose
/// `file` (an index of [`FILES`]) has `from` replaced by `to` (authored once), in this binary.
fn shipped_and_edited_flight(
    label: &str,
    file: usize,
    (from, to): (&str, &str),
    is_attacker: fn(&sim_core::catalog::UnitArchetype) -> bool,
    victim_layer: sim_types::MoverType,
    edge: f64,
) -> Result<(u32, u32), Box<dyn std::error::Error>> {
    let shipped = mover_flight(
        RuntimeCatalogs::load_from_directory(catalog_directory())?,
        is_attacker,
        victim_layer,
        edge,
    )?;
    let bundle = Bundle::new(label)?;
    let text = std::fs::read_to_string(bundle.directory.join(FILES[file]))?;
    assert_eq!(
        text.matches(from).count(),
        1,
        "premise: {from:?} is authored once"
    );
    std::fs::write(bundle.directory.join(FILES[file]), text.replace(from, to))?;
    let edited = mover_flight(bundle.load()?, is_attacker, victim_layer, edge);
    bundle.finish()?;
    Ok((shipped, edited?))
}

/// M-17 (plan `2026-11-28-missile-movers-b52`): the Viking analogue's first `Flown` end is catalog
/// data read at run time: in a copied `units.ron`, a later end keeps the torpedo in its slow throw
/// longer and lengthens its flight at edge 6, in the same binary.
#[test]
fn an_edited_flown_end_changes_the_viking_flight_without_recompiling() -> TestResult {
    let (shipped, edited) = shipped_and_edited_flight(
        "viking-later-throw-end",
        0,
        ("ends: Some(Flown(0.6875))", "ends: Some(Flown(3.0))"),
        is_viking,
        sim_types::MoverType::Air,
        6.0,
    )?;
    assert!(
        edited > shipped,
        "a later end flies longer: {shipped} -> {edited}"
    );
    Ok(())
}

/// The Missile Turret analogue: the structure whose air weapon flies movers.
fn is_missile_turret(archetype: &sim_core::catalog::UnitArchetype) -> bool {
    matches!(archetype.shape, ShapeKind::BuildingDome { .. })
        && archetype
            .air_weapon
            .as_ref()
            .is_some_and(|weapon| !weapon.missile_movers.is_empty())
}

/// M-17: the Missile Turret analogue's `Remaining` end is catalog data read at run time: in a
/// copied `structures.ron`, a kill phase that starts 1 from the target instead of 4 lengthens the
/// flight at edge 6, in the same binary.
#[test]
fn an_edited_remaining_end_changes_the_turret_flight_without_recompiling() -> TestResult {
    let (shipped, edited) = shipped_and_edited_flight(
        "turret-later-kill-phase",
        1,
        ("ends: Some(Remaining(4.0))", "ends: Some(Remaining(1.0))"),
        is_missile_turret,
        sim_types::MoverType::Air,
        6.0,
    )?;
    assert!(
        edited > shipped,
        "a later kill phase flies longer: {shipped} -> {edited}"
    );
    Ok(())
}

/// What one Brood Lord volley does under a catalog: the units its first missile creates, their
/// least and greatest clocks, and the ticks from the first release to the second.
fn brood_volley(
    catalogs: RuntimeCatalogs,
) -> Result<(usize, u16, u16, u32), Box<dyn std::error::Error>> {
    let mut world = SimWorld::with_catalogs(
        GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?,
        5,
        catalogs.units,
        catalogs.upgrades,
    )?;
    let lord = world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.strike_magazine.is_some())
        .ok_or("a unit with a strike magazine")?;
    let (lord_type, spawned) = (
        lord.unit_type_id,
        lord.ground_weapon
            .as_ref()
            .and_then(|w| w.impact_spawn)
            .ok_or("an impact spawn")?
            .unit,
    );
    let mut ground: Vec<_> = world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == sim_types::MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .filter(|a| a.unit_type_id != spawned && a.weapon.is_some())
        .map(|a| a.unit_type_id)
        .collect();
    ground.sort();
    let dummy = ground[0];
    let arch = world.catalog.get_mut(dummy)?;
    arch.weapon = None;
    arch.ground_weapon = None;
    arch.air_weapon = None;
    arch.max_hp = SimScalar::from_i32(100_000);
    let lord = world.spawn_unit(lord_type, PlayerId(0), SimVec2::from_i32(20, 24))?;
    let target = world.spawn_unit(dummy, PlayerId(1), SimVec2::from_i32(25, 24))?;
    world
        .entities
        .get_mut(&lord)
        .ok_or("lord")?
        .issue_order(sim_types::UnitOrder::attack(target), false)?;
    let mut releases = Vec::new();
    let mut seen = None;
    let mut first_spawn = Vec::new();
    for tick in 1..=200 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        for projectile in world
            .projectiles
            .iter()
            .filter(|p| p.attacker_id == Some(lord))
        {
            if seen.is_none_or(|s| projectile.id > s) {
                seen = Some(projectile.id);
                releases.push(world.current_tick);
            }
        }
        if first_spawn.is_empty() {
            first_spawn = world
                .entities
                .values()
                .filter(|e| e.unit_type_id == spawned)
                .filter_map(sim_core::Entity::timed_life)
                .collect();
        }
    }
    let low = first_spawn.iter().copied().min().ok_or("units created")?;
    let high = first_spawn.iter().copied().max().ok_or("units created")?;
    Ok((first_spawn.len(), low, high, releases[1] - releases[0]))
}

/// B-14 (plan `2026-11-28-broodlings` §6.2): in a catalog directory copy, a spawn count of 2, a
/// timed life of 50 and a magazine build of 30 ticks change the units created, their clocks and
/// the second release in the same binary.
#[test]
fn an_edited_spawn_clock_and_magazine_change_the_volley() -> TestResult {
    let bundle = Bundle::new("broodlings")?;
    let (count, low, high, gap) = brood_volley(bundle.load()?)?;
    assert_eq!(count, 2, "one per escort");
    assert!(89 <= low && high <= 94, "89 + 0..=5: {low}..{high}");
    assert!((57..=60).contains(&gap), "the first rebuild: {gap}");
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let edited = text
        .replace("per_strike: 1,", "per_strike: 2,")
        .replace(
            "timed_life: Some((ticks: 89,",
            "timed_life: Some((ticks: 50,",
        )
        .replace(
            "build_ticks: 45, arming_ticks: 9",
            "build_ticks: 30, arming_ticks: 9",
        );
    assert_ne!(edited, text, "premise: the shipped rows carry the fields");
    std::fs::write(&path, edited)?;
    let (count, low, high, gap) = brood_volley(bundle.load()?)?;
    assert_eq!(count, 4, "two per escort");
    assert!(50 <= low && high <= 55, "50 + 0..=5: {low}..{high}");
    assert!((42..=45).contains(&gap), "a 30-tick rebuild: {gap}");
    bundle.finish()?;
    Ok(())
}

/// What the death of the shipped structure with the most death-spawned units does under a
/// catalog: the units created and the ticks from the death to their creation.
fn razed(catalogs: RuntimeCatalogs) -> Result<(usize, u32), Box<dyn std::error::Error>> {
    let mut world = SimWorld::with_catalogs(
        GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?,
        5,
        catalogs.units,
        catalogs.upgrades,
    )?;
    let (host, spawned) = world
        .catalog
        .archetypes()
        .filter_map(|a| {
            a.capabilities
                .death_spawn
                .map(|spec| (a.unit_type_id, spec))
        })
        .max_by_key(|(id, spec)| (spec.count, std::cmp::Reverse(*id)))
        .map(|(id, spec)| (id, spec.unit))
        .ok_or("a structure with a death spawn")?;
    let structure = world.spawn_structure(host, PlayerId(1), 20, 20)?;
    world.entities.get_mut(&structure).ok_or("host")?.hp = SimScalar::ZERO;
    let mut death = None;
    for tick in 1..=60 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        if death.is_none() && !world.entities.contains_key(&structure) {
            death = Some(world.current_tick);
        }
        let created = world
            .entities
            .values()
            .filter(|e| e.unit_type_id == spawned)
            .count();
        if created > 0 {
            return Ok((created, world.current_tick - death.ok_or("died first")?));
        }
    }
    Err("units were created within 60 ticks".into())
}

/// DS-14 (plan `2026-12-01-death-spawns-and-hangar-commands` §6.2): in a catalog directory copy,
/// a death spawn count of 2 and a delay of 20 ticks change the units the largest host leaves and
/// when, in the same binary.
#[test]
fn an_edited_death_spawn_changes_the_units_and_their_tick() -> TestResult {
    let bundle = Bundle::new("death-spawns")?;
    assert_eq!(razed(bundle.load()?)?, (9, 9), "shipped: 9 units, 9 ticks");
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let edited = text
        .replace("count: 9, delay_ticks: 9,", "count: 2, delay_ticks: 20,")
        .replace("count: 6, delay_ticks: 9,", "count: 2, delay_ticks: 20,");
    assert_ne!(edited, text, "premise: the shipped rows carry the fields");
    std::fs::write(&path, edited)?;
    assert_eq!(razed(bundle.load()?)?, (2, 20), "edited: 2 units, 20 ticks");
    bundle.finish()?;
    Ok(())
}

/// The greatest edge separation, world units, the first launched hangar member reaches from a
/// held air target over 400 ticks, from its first pass on, under a catalog: how far its strafe
/// passes fly (plan
/// `2026-12-03-movement-work-on-solver` D-S1, D-S2). The shipped hangar unit and the target are
/// found by property.
fn strafe_reach(catalogs: RuntimeCatalogs) -> Result<f64, Box<dyn std::error::Error>> {
    let mut world = SimWorld::with_catalogs(
        GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?,
        0x0B_A7,
        catalogs.units,
        catalogs.upgrades,
    )?;
    let (host, member) = world
        .catalog
        .archetypes()
        .find_map(|a| a.capabilities.hangar.map(|h| (a.unit_type_id, h.member)))
        .ok_or("a hangar unit")?;
    let target_type = world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == sim_types::MoverType::Air
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .filter(|a| a.capabilities.hangar.is_none() && a.unit_type_id != member)
        .filter(|a| a.weapon.is_some() || a.air_weapon.is_some())
        .map(|a| a.unit_type_id)
        .min()
        .ok_or("an armed air unit")?;
    let target_arch = world.catalog.get_mut(target_type)?;
    target_arch.weapon = None;
    target_arch.ground_weapon = None;
    target_arch.air_weapon = None;
    target_arch.max_hp = SimScalar::from_i32(50_000);
    let radii = (world.catalog.get(member)?.collision_radius
        + world.catalog.get(target_type)?.collision_radius)
        .0
        .to_num::<f64>();
    let carrier = world.spawn_unit(host, PlayerId(0), SimVec2::from_i32(10, 32))?;
    let target = world.spawn_unit(target_type, PlayerId(1), SimVec2::from_i32(21, 32))?;
    world
        .entities
        .get_mut(&target)
        .ok_or("target")?
        .issue_order(sim_types::UnitOrder::HoldPosition, false)?;
    world
        .entities
        .get_mut(&carrier)
        .ok_or("carrier")?
        .issue_order(sim_types::UnitOrder::attack(target), false)?;
    let target_at = world.entities[&target].position;
    let mut first = None;
    let mut passing = false;
    let mut farthest = 0.0_f64;
    for tick in 1..=400 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        if first.is_none() {
            first = world
                .entities
                .values()
                .find(|e| e.hangar_link().is_some_and(|l| l.hangar == carrier))
                .map(|e| e.id);
        }
        if let Some(entity) = first.and_then(|id| world.entities.get(&id)) {
            let edge = entity.position.distance(target_at).0.to_num::<f64>() - radii;
            // From its first pass on, not from the launch.
            passing |= entity.movement.strafe_exit.is_some();
            if passing {
                farthest = farthest.max(edge);
            }
        }
    }
    Ok(farthest)
}

/// Plan `2026-12-03-movement-work-on-solver` D-S1 (B-229): in a catalog directory copy, a beam
/// loiter radius of 6 instead of 4 sends the passes further out in the same binary, and an inner
/// radius above it is refused with the file's path.
#[test]
fn an_edited_strafe_changes_the_passes_without_recompiling() -> TestResult {
    let bundle = Bundle::new("strafe")?;
    let shipped = strafe_reach(bundle.load()?)?;
    assert!(
        (3.5..4.5).contains(&shipped),
        "the shipped passes reach about 4 beyond the target: {shipped}"
    );
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let edited = text.replace("loiter_radius: 4.0,", "loiter_radius: 6.0,");
    assert_ne!(edited, text, "premise: the shipped beam authors a strafe");
    std::fs::write(&path, &edited)?;
    let wider = strafe_reach(bundle.load()?)?;
    assert!(
        (5.5..6.5).contains(&wider),
        "the edited passes reach about 6 beyond the target: {wider}"
    );
    std::fs::write(
        &path,
        edited.replace("loiter_inner_radius: 2.0", "loiter_inner_radius: 7.0"),
    )?;
    assert!(matches!(
        bundle.load(),
        Err(CatalogLoadError::Invalid {
            path: failed,
            source: SimCoreError::CatalogInvalidValue { field, .. },
        }) if failed == path && field.ends_with(".strafe.loiter_radius")
    ));
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-12-03-slowing-and-no-deceleration` WP1 (D-4): `stops_without_deceleration` is read
/// from `units.ron` at run time. A copied catalog whose `NoDeceleration` lines are removed reads
/// the engine default, `false`, on every weapon that carried it, in the same binary.
#[test]
fn an_edited_no_deceleration_option_is_read_without_recompiling() -> TestResult {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let flagged: Vec<_> = shipped
        .units
        .archetypes()
        .filter(|archetype| {
            [
                &archetype.weapon,
                &archetype.ground_weapon,
                &archetype.air_weapon,
            ]
            .into_iter()
            .flatten()
            .any(|weapon| weapon.stops_without_deceleration)
        })
        .map(|archetype| archetype.unit_type_id)
        .collect();
    assert!(
        !flagged.is_empty(),
        "premise: a shipped weapon stops without deceleration"
    );
    let bundle = Bundle::new("no-deceleration")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let option = "stops_without_deceleration: true,";
    assert!(units.contains(option), "premise: the option is spelled out");
    std::fs::write(bundle.directory.join(FILES[0]), units.replace(option, ""))?;
    let edited = bundle.load()?;
    for unit_type in flagged {
        let archetype = edited.units.get(unit_type)?;
        for weapon in [
            &archetype.weapon,
            &archetype.ground_weapon,
            &archetype.air_weapon,
        ]
        .into_iter()
        .flatten()
        {
            assert!(
                !weapon.stops_without_deceleration,
                "{} {}: an omitted option reads the engine default",
                archetype.slug, weapon.name
            );
        }
    }
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-12-02-morphs-larva-warpin-power` WP1 (charter §3.3, C6): a morph authored in a
/// copied `units.ron` loads without recompiling, and a unit of that row morphs into its target
/// through a player command; a morph naming no row is refused at load, naming the field.
#[test]
fn an_authored_morph_loads_and_runs_without_recompiling() -> TestResult {
    let bundle = Bundle::new("morph")?;
    let shipped = bundle.load()?;
    // A plain mobile source and a target that costs at least as much in each of minerals, gas
    // and supply, chosen by their data.
    let plain = |a: &&sim_core::UnitArchetype| {
        !matches!(a.shape, ShapeKind::BuildingDome { .. })
            && a.capabilities.hangar.is_none()
            && a.selectable
    };
    let (source, target) = shipped
        .units
        .archetypes()
        .filter(plain)
        .find_map(|source| {
            shipped
                .units
                .archetypes()
                .filter(plain)
                .find(|target| {
                    target.unit_type_id != source.unit_type_id
                        && UnitCatalog::morph_increment(source, target, 1).is_some()
                })
                .map(|target| (source.clone(), target.clone()))
        })
        .ok_or("a source and a dearer target")?;
    assert!(
        shipped
            .units
            .morph_spec(&source, target.unit_type_id)
            .is_none(),
        "the shipped catalog authors no morph"
    );
    let units_path = bundle.directory.join("units.ron");
    let units = std::fs::read_to_string(&units_path)?;
    let row = units
        .find(&format!("slug: \"{}\"", source.slug))
        .ok_or("the source row")?;
    let capabilities = row
        + units[row..]
            .find("capabilities: (")
            .ok_or("the source row's capabilities")?
        + "capabilities: (".len();
    let author = |into: &str| {
        format!(
            "{}morphs: [(into: \"{into}\", ticks: 12.5)], {}",
            &units[..capabilities],
            &units[capabilities..]
        )
    };
    std::fs::write(&units_path, author("no_such_row"))?;
    assert!(matches!(
        bundle.load(),
        Err(CatalogLoadError::Invalid {
            source: SimCoreError::CatalogInvalidValue { field, .. },
            ..
        }) if field == "morphs.into"
    ));
    std::fs::write(&units_path, author(&target.slug))?;
    let edited = bundle.load()?;
    let authored = edited
        .units
        .get(source.unit_type_id)?
        .capabilities
        .morphs
        .first()
        .cloned()
        .ok_or("the authored morph")?;
    assert_eq!(authored.whole_ticks(), 13);
    assert_eq!(authored.refund_percent, 75, "the default share");

    // Run it: a provider for the supply, the source, and the command.
    let provider = edited
        .units
        .archetypes()
        .find(|a| {
            matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.supply_provided >= Supply::whole(10)
        })
        .ok_or("a supply provider")?
        .unit_type_id;
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 5, edited.units, edited.upgrades)?;
    world.spawn_structure(provider, PlayerId(0), 20, 20)?;
    let unit = world.spawn_unit(
        source.unit_type_id,
        PlayerId(0),
        SimVec2::new(SimScalar::from_i32(6), SimScalar::from_i32(6)),
    )?;
    let command = sim_types::PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![unit],
        order: sim_types::UnitOrder::Morph {
            into: target.unit_type_id,
        },
        queue: false,
    };
    for tick in 1..=13_u32 {
        let commands = if tick == 1 {
            vec![command.clone()]
        } else {
            Vec::new()
        };
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands,
            state_checksum: None,
        });
        let expected = if tick < 13 {
            source.unit_type_id
        } else {
            target.unit_type_id
        };
        assert_eq!(world.entities[&unit].unit_type_id, expected, "tick {tick}");
    }
    world.validate_supply_ledger()?;
    bundle.finish()?;
    Ok(())
}

/// The slug of the first row of an authored catalog file.
fn first_slug(source: &str) -> Result<String, Box<dyn std::error::Error>> {
    let start = source.find("slug: \"").ok_or("a slug")? + "slug: \"".len();
    let end = start + source[start..].find('"').ok_or("its closing quote")?;
    Ok(source[start..end].to_owned())
}

/// Plan `2026-12-05-half-unit-supply` D-2: a unit row's supply authored as `0.5` loads as half a
/// supply and trains at that price with no recompilation; a structure's `7.5` loads; a quarter
/// is refused at load naming the row and the field.
#[test]
fn supply_is_read_in_half_units_at_run_time() -> TestResult {
    let bundle = Bundle::new("half-supply")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let structures = std::fs::read_to_string(bundle.directory.join(FILES[1]))?;
    let (unit, structure) = (first_slug(&units)?, first_slug(&structures)?);
    std::fs::write(
        bundle.directory.join(FILES[0]),
        replace_first_field(&units, "supply_cost", "0.5"),
    )?;
    std::fs::write(
        bundle.directory.join(FILES[1]),
        replace_first_field(&structures, "supply_provided", "7.5"),
    )?;
    let catalogs = bundle.load()?;
    let product = catalogs.units.get_by_slug(&unit).ok_or("the edited unit")?;
    assert_eq!(product.supply_cost, Supply::HALF);
    let provider = catalogs
        .units
        .get_by_slug(&structure)
        .ok_or("the edited structure")?;
    assert_eq!(provider.supply_provided, Supply::from_halves(15));
    let (product, provider) = (product.unit_type_id, provider.unit_type_id);
    let producer_type = catalogs
        .units
        .archetypes()
        .find(|a| a.trains_units.contains(&unit))
        .map(|a| a.unit_type_id)
        .ok_or("a producer of the edited unit")?;
    let mut world = SimWorld::with_catalogs(
        GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?,
        7,
        catalogs.units,
        catalogs.upgrades,
    )?;
    world.spawn_structure(provider, PlayerId(0), 4, 4)?;
    let producer = world.spawn_structure(producer_type, PlayerId(0), 16, 16)?;
    let before = world.player_resources[sim_types::PlayerSlot::ALL[0]].supply_used;
    world.try_queue_production(PlayerId(0), &[producer], product)?;
    assert_eq!(
        Some(world.player_resources[sim_types::PlayerSlot::ALL[0]].supply_used),
        before.checked_add(Supply::HALF),
        "the job takes half a supply"
    );
    world.validate_supply_ledger()?;
    for (value, refused) in [("0.25", true), ("0.3", true), ("-1", true), ("2.0", false)] {
        std::fs::write(
            bundle.directory.join(FILES[0]),
            replace_first_field(&units, "supply_cost", value),
        )?;
        match bundle.load() {
            Err(CatalogLoadError::Invalid {
                path,
                source:
                    SimCoreError::CatalogInvalidValue {
                        definition,
                        field,
                        reason,
                    },
            }) if refused => {
                assert_eq!(path, bundle.directory.join(FILES[0]));
                assert_eq!(
                    (definition.as_str(), field.as_str()),
                    (unit.as_str(), "supply_cost")
                );
                assert!(reason.contains("whole or half number of units"), "{reason}");
            }
            Ok(loaded) if !refused => {
                let row = loaded.units.get_by_slug(&unit).ok_or("the edited unit")?;
                assert_eq!(row.supply_cost, Supply::whole(2), "2.0 is exact");
            }
            other => return Err(format!("{value}: unexpected {other:?}").into()),
        }
    }
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-12-05-half-unit-supply` D-5, D-10: the units one egg hatches are data. A copied
/// `units.ron` whose larva morph makes three instead of two hatches three, each of half a
/// supply, with no recompilation.
#[test]
fn an_edited_morph_count_hatches_that_many() -> TestResult {
    let bundle = Bundle::new("morph-count")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let pair = "hatch_range: Some(4.0),\n                        count: 2,";
    assert_eq!(units.matches(pair).count(), 1, "one authored pair");
    std::fs::write(
        bundle.directory.join(FILES[0]),
        units.replace(pair, &pair.replace("count: 2", "count: 3")),
    )?;
    let catalogs = bundle.load()?;
    let by_analogue = |name: &str| {
        catalogs
            .units
            .archetypes()
            .find(|a| {
                a.sc2_analogue()
                    .and_then(|a| a.split(" (").next())
                    .is_some_and(|a| a == name)
            })
            .map(|a| a.unit_type_id)
            .ok_or_else(|| format!("the {name} analogue"))
    };
    let (hatchery, pool, overlord, zergling) = (
        by_analogue("Hatchery")?,
        by_analogue("Spawning Pool")?,
        by_analogue("Overlord")?,
        by_analogue("Zergling")?,
    );
    let mut world = SimWorld::with_catalogs(
        GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?,
        7,
        catalogs.units,
        catalogs.upgrades,
    )?;
    let spawner = world.spawn_structure(hatchery, PlayerId(0), 28, 38)?;
    world.spawn_structure(pool, PlayerId(0), 10, 10)?;
    world.spawn_unit(overlord, PlayerId(0), SimVec2::from_i32(8, 56))?;
    world.spawn_larva(spawner)?.ok_or("a larva")?;
    world.try_queue_production(PlayerId(0), &[spawner], zergling)?;
    let slot = sim_types::PlayerSlot::ALL[0];
    assert_eq!(
        world.player_resources[slot].supply_used,
        Supply::from_halves(3)
    );
    for tick in 1..=440 {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    }
    let made = world
        .entities
        .values()
        .filter(|e| e.unit_type_id == zergling)
        .count();
    assert_eq!(made, 3, "count 3 hatches three");
    assert_eq!(
        world.player_resources[slot].supply_used,
        Supply::from_halves(3)
    );
    world.validate_supply_ledger()?;
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-11-28-unified-crowd-horizon` §24.9 test 13 (rule `D-H8`, charter §3.3, C6): the
/// open-corner margin is read from `movement_rules.ron` at run time, so an edited value reaches
/// the world's corner rule without recompiling, and a value above 1000 is refused with a typed
/// error naming the file.
#[test]
fn an_edited_open_corner_margin_changes_the_loaded_corner_rule() -> TestResult {
    let bundle = Bundle::new("open-corner-margin")?;
    let margin = |catalogs: &RuntimeCatalogs| {
        catalogs
            .units
            .movement_rules()
            .contact()
            .open_corner_margin_permille
    };
    assert_eq!(margin(&bundle.load()?), 500);
    let path = bundle.directory.join(FILES[3]);
    let text = std::fs::read_to_string(&path)?;
    std::fs::write(
        &path,
        replace_first_field(&text, "open_corner_margin_permille", "250"),
    )?;
    let edited = bundle.load()?;
    assert_eq!(margin(&edited), 250);
    // `Horizon`'s routes read it.
    let horizon = sim_core::catalog::ContactRules {
        pipeline: sim_core::catalog::MovementPipeline::Horizon,
        ..edited.units.movement_rules().contact()
    };
    assert_eq!(
        horizon.corner_rule(),
        sim_map::CornerRule::Open {
            per_radius_permille: 250
        }
    );
    std::fs::write(
        &path,
        replace_first_field(&text, "open_corner_margin_permille", "1001"),
    )?;
    assert!(matches!(
        bundle.load(),
        Err(CatalogLoadError::Invalid { path: failed, source: SimCoreError::CatalogInvalidValue { .. } }) if failed == path
    ));
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-12-07-ability-no-deceleration` P-8: clearing Abduct's `stops_without_deceleration`
/// in a copied `units.ron` makes its caster brake into its reach, in the same binary: the cast
/// comes later, from a slower approach, than with the shipped catalog.
#[test]
fn an_edited_cast_flag_changes_the_approach() -> TestResult {
    let bundle = Bundle::new("cast-flag")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let abduct = units.find("name: \"Abduct\"").ok_or("the shipped Abduct")?;
    let flag = "stops_without_deceleration: true";
    let at = abduct + units[abduct..].find(flag).ok_or("Abduct's flag")?;
    let edited = format!(
        "{}stops_without_deceleration: false{}",
        &units[..at],
        &units[at + flag.len()..]
    );
    std::fs::write(bundle.directory.join(FILES[0]), edited)?;
    let mut casts = Vec::new();
    for catalogs in [
        RuntimeCatalogs::load_from_directory(catalog_directory())?,
        bundle.load()?,
    ] {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        let (caster_kind, index, stops) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let index = archetype.abilities.iter().position(|ability| {
                    matches!(&ability.effect, sim_types::AbilityEffectSpec::Effect(key) if key == "abduct")
                })?;
                let stops = archetype.abilities[index].stops_without_deceleration;
                Some((archetype.unit_type_id, u8::try_from(index).ok()?, stops))
            })
            .ok_or("a shipped Abduct caster")?;
        let victim_kind = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.max_hp > SimScalar::from_i32(30)
                    && archetype.default_locomotion.max_speed > SimScalar::ZERO
                    && archetype.weapon.is_none()
                    && !matches!(archetype.shape, ShapeKind::BuildingDome { .. })
            })
            .ok_or("an unarmed mobile unit")?
            .unit_type_id;
        let caster = world.spawn_unit(caster_kind, PlayerId(0), SimVec2::from_i32(8, 24))?;
        world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_i32(200);
        let victim = world.spawn_unit(victim_kind, PlayerId(0), SimVec2::from_i32(24, 24))?;
        world
            .entities
            .get_mut(&victim)
            .ok_or("victim")?
            .issue_order(sim_types::UnitOrder::HoldPosition, false)?;
        let mut commands = vec![sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![caster],
            order: sim_types::UnitOrder::CastAbility {
                ability_index: index,
                target_pos: None,
                target_entity: Some(victim),
            },
            queue: false,
        }];
        let mut cast = None;
        let mut peak = SimScalar::ZERO;
        let mut last = SimScalar::ZERO;
        for tick in 0..200 {
            world.step(&sim_types::TickBundle {
                tick: sim_types::Tick(world.current_tick),
                commands: std::mem::take(&mut commands),
                state_checksum: None,
            });
            let entity = &world.entities[&caster];
            if !matches!(
                entity.order_queue.front(),
                Some(sim_types::UnitOrder::CastAbility { .. })
            ) {
                cast = Some(tick);
                break;
            }
            last = entity.own_velocity.length();
            peak = peak.max(last);
        }
        casts.push((stops, cast.ok_or("no cast")?, last < peak));
    }
    let [(shipped_flag, shipped, shipped_slowed), (edited_flag, edited, edited_slowed)] = casts[..]
    else {
        return Err("two runs".into());
    };
    assert!(shipped_flag && !edited_flag, "the flag read from each file");
    assert!(!shipped_slowed, "the shipped Abduct approach never brakes");
    assert!(edited_slowed, "the edited approach brakes into its reach");
    assert!(
        edited > shipped,
        "the braked approach casts later: {casts:?}"
    );
    bundle.finish()?;
    Ok(())
}

/// P-13 (plan `2026-12-07-autocast-toggle` §6, charter §3.3, C6): an edited `units.ron` whose
/// Charge row is off at creation loads in the same binary, and in a world built from it a
/// researched dasher does not dash until `SetAutocast` switches it on; the shipped row dashes at
/// once.
#[test]
fn an_edited_autocast_default_changes_the_dash() -> TestResult {
    use sim_types::{AutocastKey, AutocastSource, PlayerCommand, Tick, TickBundle, UnitOrder};
    let bundle = Bundle::new("autocast-default")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let source = units
        .find("source: AttackDash")
        .ok_or("the shipped AttackDash autocast")?;
    let flag = "on_at_creation: true";
    let at = source + units[source..].find(flag).ok_or("its default")?;
    let edited = format!(
        "{}on_at_creation: false{}",
        &units[..at],
        &units[at + flag.len()..]
    );
    std::fs::write(bundle.directory.join(FILES[0]), edited)?;
    for (catalogs, edited) in [
        (
            RuntimeCatalogs::load_from_directory(catalog_directory())?,
            false,
        ),
        (bundle.load()?, true),
    ] {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        let (dasher_kind, slug, on) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let spec = archetype
                    .capabilities
                    .autocasts
                    .iter()
                    .find(|spec| spec.source == AutocastSource::AttackDash)?;
                Some((
                    archetype.unit_type_id,
                    archetype.slug.clone(),
                    spec.on_at_creation,
                ))
            })
            .ok_or("a shipped dasher")?;
        assert_eq!(on, !edited, "the edited file's default is read");
        let unlocks: Vec<String> = world
            .upgrade_catalog
            .upgrades()
            .filter(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, sim_types::UpgradeEffect::UnlockAbility {
                        target_slug, ability_slug
                    } if *target_slug == slug && ability_slug == "attack_dash")
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .collect();
        for upgrade in &unlocks {
            world.research_upgrade(PlayerId(0), upgrade)?;
        }
        let target_kind = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.default_locomotion.max_speed > SimScalar::ZERO
                    && archetype.weapon.is_none()
                    && archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                    && archetype.collision_radius < SimScalar::ONE
                    && !matches!(archetype.shape, ShapeKind::BuildingDome { .. })
            })
            .ok_or("an unarmed ground unit")?
            .unit_type_id;
        let dasher = world.spawn_unit(dasher_kind, PlayerId(0), SimVec2::from_i32(20, 24))?;
        let target = world.spawn_unit(
            target_kind,
            PlayerId(1),
            SimVec2::new(SimScalar::from_num(23.5), SimScalar::from_i32(24)),
        )?;
        world
            .entities
            .get_mut(&target)
            .ok_or("target")?
            .issue_order(UnitOrder::HoldPosition, false)?;
        world
            .entities
            .get_mut(&dasher)
            .ok_or("dasher")?
            .issue_order(UnitOrder::attack(target), false)?;
        let step = |world: &mut SimWorld, commands: Vec<PlayerCommand>| {
            world.step(&TickBundle {
                tick: Tick(world.current_tick + 1),
                commands,
                state_checksum: None,
            });
        };
        let mut dashed = false;
        for _ in 0..3 {
            step(&mut world, Vec::new());
            dashed |= world.entities[&dasher].is_attack_dashing();
        }
        assert_eq!(dashed, !edited, "edited {edited}: dashes only when on");
        if edited {
            step(
                &mut world,
                vec![PlayerCommand {
                    player_id: PlayerId(0),
                    entities: vec![dasher],
                    order: UnitOrder::SetAutocast {
                        ability: AutocastKey::AttackDash,
                        on: true,
                    },
                    queue: false,
                }],
            );
            assert!(
                world.entities[&dasher].is_attack_dashing(),
                "switched on, it dashes"
            );
        }
    }
    bundle.finish()?;
    Ok(())
}

/// A-10 (plan `2026-12-07-autocast-toggle` Amendment 1, charter §3.3, C6): an edited
/// `units.ron` whose Building Attack switch (the `AcquireExcluded` autocast) is on at creation
/// loads in the same binary, and in a world built from it the switch's unit acquires an enemy
/// structure beside it without a command; with the shipped file (off) it never does.
#[test]
fn an_edited_building_attack_default_acquires_structures() -> TestResult {
    use sim_types::{AutocastSource, Tick, TickBundle, UnitOrder};
    let bundle = Bundle::new("building-attack-default")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let source = units
        .find("source: AcquireExcluded")
        .ok_or("the shipped AcquireExcluded autocast")?;
    let flag = "on_at_creation: false";
    let at = source + units[source..].find(flag).ok_or("its default")?;
    let edited = format!(
        "{}on_at_creation: true{}",
        &units[..at],
        &units[at + flag.len()..]
    );
    std::fs::write(bundle.directory.join(FILES[0]), edited)?;
    for (catalogs, edited) in [
        (
            RuntimeCatalogs::load_from_directory(catalog_directory())?,
            false,
        ),
        (bundle.load()?, true),
    ] {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        let (kind, on) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let spec = archetype
                    .capabilities
                    .autocasts
                    .iter()
                    .find(|spec| spec.source == AutocastSource::AcquireExcluded)?;
                Some((archetype.unit_type_id, spec.on_at_creation))
            })
            .ok_or("a shipped Building Attack switch")?;
        assert_eq!(on, edited, "the edited file's default is read");
        let wall_kind = world
            .catalog
            .archetypes()
            .find(|archetype| {
                matches!(archetype.shape, ShapeKind::BuildingDome { .. })
                    && archetype.capabilities.power_user.is_none()
                    && archetype.ground_weapon.is_none()
                    && archetype.air_weapon.is_none()
                    && archetype.weapon.is_none()
            })
            .ok_or("an unarmed structure needing no power")?
            .unit_type_id;
        let wall = world.spawn_structure(wall_kind, PlayerId(1), 24, 22)?;
        let wall_at = world.entities[&wall].position;
        let wall_radius = world.catalog.get(wall_kind)?.collision_radius;
        let unit = world.spawn_unit(
            kind,
            PlayerId(0),
            SimVec2::new(wall_at.x - wall_radius - SimScalar::from_num(2), wall_at.y),
        )?;
        let mut acquired = false;
        for _ in 0..50 {
            world.step(&TickBundle {
                tick: Tick(world.current_tick + 1),
                commands: Vec::new(),
                state_checksum: None,
            });
            acquired |= world.entities.get(&unit).is_some_and(|entity| {
                matches!(
                    entity.order_queue.front(),
                    Some(UnitOrder::AttackTarget { target, .. }) if *target == wall
                )
            });
        }
        assert_eq!(
            acquired, edited,
            "edited {edited}: the structure is acquired only when on"
        );
    }
    bundle.finish()?;
    Ok(())
}

/// The steps, from an `UnloadAll` at step 0, on which a carrier of `catalogs` (the first air
/// carrier) sets down each of its three passengers on an open map.
fn unload_steps(catalogs: RuntimeCatalogs) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    let mut world = SimWorld::with_catalogs(empty_map()?, 9, catalogs.units, catalogs.upgrades)?;
    let find = |test: &dyn Fn(&sim_core::UnitArchetype) -> bool| {
        world
            .catalog
            .archetypes()
            .find(|arch| test(arch))
            .map(|arch| arch.unit_type_id)
    };
    let carrier_type = find(&|arch| {
        arch.capabilities.transport.is_some()
            && arch.default_locomotion.mover_type == sim_types::MoverType::Air
    })
    .ok_or("an air carrier")?;
    let walker_type = find(&|arch| {
        arch.default_locomotion.mover_type == sim_types::MoverType::Ground
            && arch.default_locomotion.max_speed > SimScalar::ZERO
            && !arch.is_immobile_by_default()
            && arch.capabilities.transport.is_none()
            && arch.supply_cost == Supply::whole(1)
    })
    .ok_or("a walker")?;
    let carrier = world.spawn_unit(
        carrier_type,
        PlayerId(0),
        SimVec2::new(SimScalar::from_num(8.5), SimScalar::from_num(8.5)),
    )?;
    for x in [2.5, 4.5, 6.5] {
        let walker = world.spawn_unit(
            walker_type,
            PlayerId(0),
            SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(2.5)),
        )?;
        world.try_load_unit_into_transport(walker, carrier)?;
    }
    let aboard = |world: &SimWorld| {
        world
            .entities
            .values()
            .filter(|e| e.transport_carrier() == Some(carrier))
            .count()
    };
    let mut steps = Vec::new();
    for step in 0..100 {
        let commands = if step == 0 {
            vec![sim_types::PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![carrier],
                order: sim_types::UnitOrder::UnloadAll,
                queue: false,
            }]
        } else {
            Vec::new()
        };
        let before = aboard(&world);
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(world.current_tick),
            commands,
            state_checksum: None,
        });
        if aboard(&world) < before {
            steps.push(step);
        }
    }
    Ok(steps)
}

/// Plan `2026-12-07-transport-unload-cadence` P-15 (charter §3.3, C6): the unload period is read
/// from `units.ron` at run time. An edited period of 5 on the carriers loads in the same binary
/// and sets passengers down 5 steps apart instead of the shipped period.
#[test]
fn an_edited_unload_period_changes_the_cadence() -> TestResult {
    let bundle = Bundle::new("unload-period")?;
    let shipped = bundle.load()?;
    let period = shipped
        .units
        .archetypes()
        .filter(|arch| arch.default_locomotion.mover_type == sim_types::MoverType::Air)
        .find_map(|arch| arch.capabilities.transport.clone())
        .ok_or("a shipped carrier")?
        .unload_period_ticks;
    assert_ne!(period, 5, "the edit differs from the shipped period");
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let marker = format!("unload_period_ticks: {period},");
    assert!(text.contains(&marker), "the shipped rows author the period");
    std::fs::write(&path, text.replace(&marker, "unload_period_ticks: 5,"))?;
    let edited = bundle.load()?;
    bundle.finish()?;
    let p = u32::from(period);
    assert_eq!(unload_steps(shipped)?, [0, p, 2 * p]);
    assert_eq!(unload_steps(edited)?, [0, 5, 10]);
    Ok(())
}

/// The outcome of a `Load` of four of the owner's workers into a fresh command hall, in a world
/// of `catalogs`: the hall and the workers found by capability (the carrier with a passenger
/// list, and its first listed type).
fn load_four_into_a_hall(
    catalogs: RuntimeCatalogs,
) -> Result<
    Result<sim_core::economy::GameCommandReceipt, sim_core::economy::GameCommandError>,
    Box<dyn std::error::Error>,
> {
    let map = GameMap::new(40, 40, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 9, catalogs.units, catalogs.upgrades)?;
    let (hall_type, worker_type) = world
        .catalog
        .archetypes()
        .find_map(|arch| {
            let spec = arch.capabilities.transport.as_ref()?;
            Some((arch.unit_type_id, *spec.passenger_types.first()?))
        })
        .ok_or("a carrier with a passenger list")?;
    let hall = world.spawn_structure(hall_type, PlayerId(0), 10, 10)?;
    let workers = (0..4)
        .map(|index| {
            world.spawn_unit(
                worker_type,
                PlayerId(0),
                SimVec2::new(
                    SimScalar::from_num(10.5 + f64::from(index)),
                    SimScalar::from_num(7.5),
                ),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    world.step(&sim_types::TickBundle {
        tick: sim_types::Tick(world.current_tick),
        commands: vec![sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: workers,
            order: sim_types::UnitOrder::Load { carrier: hall },
            queue: false,
        }],
        state_checksum: None,
    });
    let outcome = world
        .game_command_outcomes()
        .first()
        .ok_or("an outcome")?
        .result
        .clone();
    Ok(outcome)
}

/// Plan `2026-12-07-transport-unload-cadence` Amendment 1, P-A19 (charter §3.3, C6): the command
/// hall's capacity is read from `structures.ron` at run time. An edited `max_cargo_count` of 3 on
/// the first structure carrier loads in the same binary and refuses a fourth worker.
#[test]
fn an_edited_command_center_capacity_applies() -> TestResult {
    let bundle = Bundle::new("hall-capacity")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let marker = "max_cargo_count: 5,";
    assert!(text.contains(marker), "the shipped hall authors its count");
    std::fs::write(&path, text.replacen(marker, "max_cargo_count: 3,", 1))?;
    let edited = bundle.load()?;
    bundle.finish()?;
    assert_eq!(
        load_four_into_a_hall(shipped)?,
        Ok(sim_core::economy::GameCommandReceipt::Accepted { recipients: 4 })
    );
    let refused = load_four_into_a_hall(edited)?;
    assert!(
        matches!(
            refused,
            Err(sim_core::economy::GameCommandError::CarrierFull {
                free: 3,
                needed: 4,
                ..
            })
        ),
        "a fourth worker is refused: {refused:?}"
    );
    Ok(())
}

/// The archetype of the shipped catalogs `catalogs` whose `StarCraft` II analogue is `analogue`
/// (its `sc2_analogue` before the parenthesised role).
fn by_analogue<'a>(
    catalogs: &'a RuntimeCatalogs,
    analogue: &str,
) -> Result<&'a sim_core::UnitArchetype, Box<dyn std::error::Error>> {
    catalogs
        .units
        .archetypes()
        .find(|archetype| {
            archetype
                .sc2_analogue()
                .and_then(|text| text.split(" (").next())
                == Some(analogue)
        })
        .ok_or_else(|| format!("no {analogue} analogue").into())
}

/// The ability `name` of `archetype` and the upgrade of `catalogs` whose `UnlockAbility` gates it.
fn gated<'a>(
    catalogs: &'a RuntimeCatalogs,
    archetype: &'a sim_core::UnitArchetype,
    name: &str,
) -> Result<(&'a sim_types::AbilitySpec, &'a str), Box<dyn std::error::Error>> {
    let ability = archetype
        .abilities
        .iter()
        .find(|ability| ability.name == name)
        .ok_or_else(|| format!("{name}: no such ability"))?;
    let upgrade = catalogs
        .upgrades
        .upgrades()
        .find(|upgrade| {
            upgrade.effects.iter().any(|effect| {
                matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, ability_slug }
                    if *target_slug == archetype.slug && ability_slug == name)
            })
        })
        .ok_or_else(|| format!("{name}: no research unlocks it"))?;
    Ok((ability, upgrade.slug.as_str()))
}

/// `value` within 0.00001 of `expected`.
fn near(value: SimScalar, expected: f64) -> bool {
    (f64::from(value.to_f32()) - expected).abs() < 1e-5
}

/// Plan `2026-12-09-permanent-cloak-and-thor-modes` D-4, D-5 (rules 4 to 6): the Thor
/// analogue's `high_impact` stance and Smart Servos' Thor part load, through the runtime path,
/// with their 5.0.14 values: 45 ticks plus up to 4.4643 each way, scan 11, High Impact Payload
/// 25 +10 Massive at range 11 every 23 ticks (`swarmmulti` AbilData:138-204, `balancemulti`
/// :887-912; `voidmulti` WeaponData:128-132), Explosive Payload's four strikes 2, 4, 2 ticks
/// apart every 54 (`liberty` WeaponData:211-223, EffectData:2259-2270), and Smart Servos bringing
/// both switches to 18 ticks with no random extra (`balancemulti` UpgradeData:765-782).
#[test]
fn thor_stances_and_smart_servos_load_with_their_5_0_14_values() -> TestResult {
    let catalogs = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let thor = by_analogue(&catalogs, "Thor")?;
    let explosive = thor.air_weapon.as_ref().ok_or("Explosive Payload")?;
    assert_eq!(explosive.attacks_count, 4);
    assert_eq!(
        explosive
            .uneven_strike_intervals
            .map(|gaps| gaps.gaps().to_vec()),
        Some(vec![2, 4, 2])
    );
    assert_eq!(
        (explosive.period_ticks, explosive.damage_point_ticks),
        (54, 3)
    );
    assert!(explosive.channeled);
    assert_eq!(explosive.max_range, SimScalar::from_i32(10));
    assert!(near(explosive.projectile_speed.ok_or("a missile")?, 1.12));
    assert!(near(thor.scan_range, 10.5));
    let switch = thor
        .abilities
        .iter()
        .find(|ability| ability.name == "High Impact Payload")
        .ok_or("the switch")?;
    assert_eq!(switch.leave_name.as_deref(), Some("Explosive Payload"));
    let sim_types::AbilityEffectSpec::SwitchMode { mode_name } = &switch.effect else {
        return Err("the switch switches a mode".into());
    };
    let mode = thor.get_mode(mode_name).ok_or("the stance")?;
    assert_eq!((mode.cast_ticks, mode.leave_cast_ticks), (45, 45));
    assert!(near(mode.cast_random_delay_max_ticks, 4.4643));
    assert!(near(mode.leave_random_delay_max_ticks, 4.4643));
    assert!(!mode.is_immobile);
    assert!(mode
        .scan_range_override
        .is_some_and(|scan| near(scan, 11.0)));
    assert!(
        mode.ground_weapon_override.is_none(),
        "Thor's Hammer in both"
    );
    let lance = mode
        .air_weapon_override
        .as_ref()
        .and_then(Option::as_ref)
        .ok_or("High Impact Payload")?;
    assert_eq!(lance.name, "High Impact Payload");
    assert_eq!((lance.attacks_count, lance.period_ticks), (1, 23));
    assert_eq!(lance.max_range, SimScalar::from_i32(11));
    assert_eq!(lance.base_damage, SimScalar::from_i32(25));
    let retimes = catalogs.upgrades.mode_timings(&thor.slug);
    assert_eq!(retimes.len(), 1, "one research re-times it");
    let servos = &retimes[0];
    eprintln!(
        "DBG {} {} {}",
        mode.cast_random_delay_max_ticks.raw(),
        servos.cast_random_delay_max_delta.raw(),
        (mode.cast_random_delay_max_ticks + servos.cast_random_delay_max_delta).raw()
    );
    assert_eq!(servos.upgrade_slug, "smart_servos");
    assert_eq!(&servos.mode_name, mode_name);
    assert_eq!(i32::from(mode.cast_ticks) + servos.cast_ticks_delta, 18);
    assert_eq!(
        i32::from(mode.leave_cast_ticks) + servos.leave_cast_ticks_delta,
        18
    );
    assert_eq!(
        mode.cast_random_delay_max_ticks + servos.cast_random_delay_max_delta,
        SimScalar::ZERO
    );
    assert_eq!(
        mode.leave_random_delay_max_ticks + servos.leave_random_delay_max_delta,
        SimScalar::ZERO
    );
    Ok(())
}

/// Plan `2026-11-05-sc2-deviation-fixes` Amendment 31, P-15: each of the researches R1 to R6
/// loads, through the runtime path, with its 5.0.14 values (A31.2) and gated by its research.
#[test]
fn amendment_31_researches_load_with_their_5_0_14_values() -> TestResult {
    let catalogs = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let spells = catalogs.units.spells();

    // R1: Adaptive Talons re-times the Lurker analogue's burrow, 33 → 21 ticks, 4.4643 → 2.232143.
    let lurker = by_analogue(&catalogs, "Lurker")?;
    let burrow = lurker.modes.first().ok_or("the burrow")?;
    let retimes: Vec<_> = catalogs.upgrades.mode_timings(&lurker.slug).to_vec();
    assert_eq!(retimes.len(), 1, "one research re-times it");
    let retime = &retimes[0];
    assert_eq!(retime.upgrade_slug, "adaptive_talons");
    assert_eq!(retime.mode_name, burrow.mode_name);
    assert_eq!(i32::from(burrow.cast_ticks) + retime.cast_ticks_delta, 21);
    assert!(near(
        burrow.cast_random_delay_max_ticks + retime.cast_random_delay_max_delta,
        2.232_143
    ));
    assert_eq!(retime.leave_cast_ticks_delta, 0, "unburrowing unchanged");
    assert_eq!(retime.leave_random_delay_max_delta, SimScalar::ZERO);

    // R2, R3: the transient cloaks, 25 energy on, a drain of 2.0671 per 25 ticks.
    for (analogue, research) in [
        ("Ghost", "personal_cloaking"),
        ("Banshee", "cloaking_field"),
    ] {
        let unit = by_analogue(&catalogs, analogue)?;
        let (cloak, gate) = gated(&catalogs, unit, "Cloak")?;
        assert_eq!(gate, research);
        assert!(cloak.transient, "{analogue}: transient");
        assert_eq!(cloak.energy_cost, SimScalar::from_i32(25));
        assert_eq!(cloak.leave_name.as_deref(), Some("Decloak"));
        let sim_types::AbilityEffectSpec::SwitchMode { mode_name } = &cloak.effect else {
            return Err(format!("{analogue}: the cloak switches a mode").into());
        };
        let mode = unit.get_mode(mode_name).ok_or("the cloak mode")?;
        assert!(mode.is_cloaked);
        assert!(near(mode.energy_cost_per_second, 2.0671));
        assert!(near(unit.energy_regen_per_tick, 0.0315));
    }

    // R4, R5: Blink and Shadow Stride, 179 and 357 ticks, range and placement 8; Shadow
    // Stride's attack delay suppresses attacks for 17.857143 ticks.
    for (analogue, name, research, cooldown, after) in [
        ("Stalker", "Blink", "phase_blink", 179, None),
        (
            "Dark Templar",
            "Shadow Stride",
            "shadow_stride",
            357,
            Some("shadow_stride_attack_delay"),
        ),
    ] {
        let unit = by_analogue(&catalogs, analogue)?;
        let (ability, gate) = gated(&catalogs, unit, name)?;
        assert_eq!(gate, research);
        assert_eq!(ability.cooldown_ticks, cooldown, "{name}");
        assert_eq!(ability.cast_range, SimScalar::ZERO, "{name}: any distance");
        let sim_types::AbilityEffectSpec::BlinkTeleport {
            max_range,
            placement_range,
            after_effect,
            ..
        } = &ability.effect
        else {
            return Err(format!("{name}: a teleport").into());
        };
        assert_eq!(*max_range, SimScalar::from_i32(8));
        assert_eq!(*placement_range, SimScalar::from_i32(8));
        assert_eq!(after_effect.as_deref(), after, "{name}");
    }
    let delay = spells
        .status_id("shadow_stride_attack_delay")
        .and_then(|id| spells.status(id))
        .ok_or("the attack delay")?;
    assert!(delay.spec.suppress_attack && !delay.spec.stun);
    assert!(near(delay.spec.duration_ticks, 17.857_143));

    // R6: Lunge, 250 ticks, a factor 2 for 17.857143 ticks, on the caster.
    let hydralisk = by_analogue(&catalogs, "Hydralisk")?;
    let (lunge, gate) = gated(&catalogs, hydralisk, "Lunge")?;
    assert_eq!(gate, "nanomuscular_swell");
    assert_eq!(lunge.cooldown_ticks, 250);
    assert_eq!(lunge.energy_cost, SimScalar::ZERO);
    assert!(lunge.is_self_effect());
    let status = spells
        .status_id("lunge")
        .and_then(|id| spells.status(id))
        .ok_or("the lunge status")?;
    assert_eq!(status.spec.move_speed_factor, SimScalar::from_i32(2));
    assert!(near(status.spec.duration_ticks, 17.857_143));
    Ok(())
}

/// P-20 of plan `2026-12-08-liberator-defender-viking-landing` (charter §3.3, C6): an edited
/// `units.ron` whose Defender Mode zone has radius 3 loads in the same binary, and an enemy 4 from
/// the point is then never shot, while the shipped radius 5 shoots it.
#[test]
fn an_edited_zone_radius_changes_targets() -> TestResult {
    use sim_types::{ModeDirection, PlayerCommand, Tick, TickBundle, UnitOrder};
    let bundle = Bundle::new("zone-radius")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let zone = units.find("zone: Some((").ok_or("the shipped zone")?;
    let radius = "radius: 5.0,";
    let at = zone + units[zone..].find(radius).ok_or("its radius")?;
    let edited = format!(
        "{}radius: 3.0,{}",
        &units[..at],
        &units[at + radius.len()..]
    );
    std::fs::write(bundle.directory.join(FILES[0]), edited)?;
    for (catalogs, edited) in [
        (
            RuntimeCatalogs::load_from_directory(catalog_directory())?,
            false,
        ),
        (bundle.load()?, true),
    ] {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        let (kind, index) = world
            .catalog
            .archetypes()
            .find_map(|archetype| {
                let index = archetype.abilities.iter().position(|ability| {
                    matches!(&ability.effect, sim_types::AbilityEffectSpec::SwitchMode { mode_name }
                        if archetype.get_mode(mode_name).is_some_and(|mode| mode.zone.is_some()))
                })?;
                Some((archetype.unit_type_id, u8::try_from(index).ok()?))
            })
            .ok_or("a shipped zoned mode")?;
        let target_kind = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.default_locomotion.max_speed > SimScalar::ZERO
                    && archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                    && !matches!(archetype.shape, ShapeKind::BuildingDome { .. })
                    && archetype.modes.is_empty()
            })
            .ok_or("a ground unit")?
            .unit_type_id;
        let point = SimVec2::from_i32(24, 24);
        let defender = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(20, 24))?;
        let target = world.spawn_unit(target_kind, PlayerId(1), SimVec2::from_i32(24, 28))?;
        let entity = world.entities.get_mut(&target).ok_or("target")?;
        entity.issue_order(UnitOrder::HoldPosition, false)?;
        entity.max_hp = SimScalar::from_num(10_000);
        entity.hp = entity.max_hp;
        let life = entity.hp;
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands: vec![PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![defender],
                order: UnitOrder::SwitchMode {
                    ability_index: index,
                    direction: ModeDirection::Enter,
                    target: Some(point),
                },
                queue: false,
            }],
            state_checksum: None,
        });
        for _ in 0..200 {
            world.step(&TickBundle {
                tick: Tick(world.current_tick),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
        assert_eq!(world.entities[&defender].mode_zone, Some(point));
        let shot = world
            .entities
            .get(&target)
            .is_none_or(|target| target.hp < life);
        assert_eq!(shot, !edited, "edited {edited}: a unit 4 from the point");
    }
    Ok(())
}

/// How far the shipped unit whose mode lands walks in its landed stance over ten ticks of a
/// long walk, world units, under `catalogs`.
fn landed_walk(catalogs: RuntimeCatalogs) -> Result<SimScalar, Box<dyn std::error::Error>> {
    let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 11, catalogs.units, catalogs.upgrades)?;
    let (kind, ability) = world
        .catalog
        .archetypes()
        .find_map(|archetype| {
            // A flyer's landing leads into a locomotion; a burrow's placement is not a landing, even
            // where the burrowed stance moves (the Roach and Infestor analogues).
            let mode = archetype
                .modes
                .iter()
                .find(|mode| mode.landing.is_some() && mode.locomotion.is_some() && !mode.burrowed)?;
            let index = archetype.abilities.iter().position(|ability| {
                matches!(&ability.effect, sim_types::AbilityEffectSpec::SwitchMode { mode_name } if *mode_name == mode.mode_name)
            })?;
            Some((archetype.unit_type_id, u8::try_from(index).ok()?))
        })
        .ok_or("a shipped unit whose mode lands")?;
    let unit = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(10, 10))?;
    let order = |world: &mut SimWorld, order: Option<sim_types::UnitOrder>| {
        let commands = order
            .into_iter()
            .map(|order| sim_types::PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![unit],
                order,
                queue: false,
            })
            .collect();
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(world.current_tick),
            commands,
            state_checksum: None,
        });
    };
    order(
        &mut world,
        Some(sim_types::UnitOrder::SwitchMode {
            ability_index: ability,
            direction: sim_types::ModeDirection::Enter,
            target: None,
        }),
    );
    for _ in 0..60 {
        order(&mut world, None);
    }
    assert!(world.entities[&unit].active_mode.is_some(), "landed");
    order(
        &mut world,
        Some(sim_types::UnitOrder::Move {
            target: SimVec2::from_i32(40, 10),
        }),
    );
    for _ in 0..10 {
        order(&mut world, None);
    }
    let from = world.entities[&unit].position;
    for _ in 0..10 {
        order(&mut world, None);
    }
    Ok(world.entities[&unit].position.distance(from))
}

/// Plan `2026-12-08-liberator-defender-viking-landing` P-31: a landed speed of 0.2 in a copied
/// `units.ron` makes the landed unit walk at 0.2 per tick, with no recompilation.
#[test]
fn an_edited_landed_speed_changes_the_walk() -> TestResult {
    let bundle = Bundle::new("landed-speed")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    // The landed body is the locomotion authored inside the mode with a landing that is not a
    // burrow (the burrowed Roach and Infestor analogues author both, plan `2026-12-08-zerg-burrow`).
    let mode_body = units
        .match_indices("landing: Some(")
        .map(|(landing, _)| landing)
        .find_map(|landing| {
            let mode = units[..landing].rfind("mode_name:")?;
            let body = units[..landing].rfind("locomotion: Some((")?;
            (body > mode && !units[mode..landing].contains("burrowed: true")).then_some(body)
        })
        .ok_or("the landed body")?;
    let edited = format!(
        "{}{}",
        &units[..mode_body],
        replace_first_field(&units[mode_body..], "max_speed", "0.2")
    );
    std::fs::write(bundle.directory.join(FILES[0]), edited)?;
    let shipped = landed_walk(RuntimeCatalogs::load_from_directory(catalog_directory())?)?;
    let walked = landed_walk(bundle.load()?)?;
    for (distance, speed) in [(shipped, 0.126), (walked, 0.2)] {
        assert!(
            (distance.to_f32() - speed * 10.0).abs() < 0.01,
            "ten ticks walk {distance}, expected {}",
            speed * 10.0
        );
    }
    bundle.finish()?;
    Ok(())
}

/// The byte range of the row of `slug` in `units`: from its `slug:` field to the next row's.
fn row_of(units: &str, slug: &str) -> Result<std::ops::Range<usize>, Box<dyn std::error::Error>> {
    let start = units
        .find(&format!("slug: \"{slug}\""))
        .ok_or("the row exists")?;
    let end = units[start + 1..]
        .find("slug: \"")
        .map_or(units.len(), |next| start + 1 + next);
    Ok(start..end)
}

/// `units` with the first occurrence of `from` inside the row of `slug` replaced by `to`.
fn edit_row(
    units: &str,
    slug: &str,
    from: &str,
    to: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let row = row_of(units, slug)?;
    let at = row.start
        + units[row.clone()]
            .find(from)
            .ok_or("the row holds the text")?;
    Ok(format!("{}{to}{}", &units[..at], &units[at + from.len()..]))
}

/// The authored `cliff_traversal: Some(...)` entry of the row of `slug`, with its trailing comma.
fn cliff_entry(units: &str, slug: &str) -> Result<String, Box<dyn std::error::Error>> {
    let row = row_of(units, slug)?;
    let text = &units[row];
    let start = text
        .find("cliff_traversal:")
        .ok_or("the row authors a spec")?;
    let value = &text[start + "cliff_traversal:".len()..];
    let mut depth = 0_u32;
    let end = value
        .char_indices()
        .find_map(|(offset, character)| match character {
            '(' => {
                depth += 1;
                None
            }
            ')' => {
                depth -= 1;
                (depth == 0).then_some(offset + 1)
            }
            _ => None,
        })
        .ok_or("the spec closes")?;
    Ok(format!(
        "{},",
        &text[start..start + "cliff_traversal:".len() + end]
    ))
}

/// The slugs of the shipped cliff walker and cliff jumper, found by capability, and of a shipped
/// ground unit without one that is no hangar member, found by its mover.
fn cliff_rows() -> Result<(String, String, String), Box<dyn std::error::Error>> {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let find = |jumper: bool| {
        shipped
            .units
            .archetypes()
            .find(|a| {
                a.capabilities
                    .cliff_traversal
                    .is_some_and(|spec| spec.is_jumper() == jumper)
            })
            .map(|a| a.slug.clone())
    };
    let ground = shipped
        .units
        .archetypes()
        .find(|a| {
            a.default_locomotion().mover_type == sim_types::MoverType::Ground
                && a.capabilities.cliff_traversal.is_none()
                && a.selectable
                && !matches!(a.shape, ShapeKind::BuildingDome { .. })
        })
        .map(|a| a.slug.clone());
    Ok((
        find(false).ok_or("a walker")?,
        find(true).ok_or("a jumper")?,
        ground.ok_or("a ground unit")?,
    ))
}

/// The cliff traversal refusal a load of `bundle` fails with, or the outcome as text.
fn cliff_refusal(bundle: &Bundle) -> String {
    match bundle.load() {
        Err(CatalogLoadError::Invalid {
            source:
                SimCoreError::SpellCatalog(sim_core::catalog::CatalogError::InvalidCliffTraversal {
                    refusal,
                    ..
                }),
            ..
        }) => format!("{refusal:?}"),
        Err(other) => format!("other error: {other}"),
        Ok(_) => "loaded".to_owned(),
    }
}

/// Plan `2026-12-10-cliff-walkers-and-jumpers` P-13: a plain ground unit made a step-3 cliff
/// walker in a copied `units.ron` loads with that spec, and the world built from it has a mesh
/// for the new class; no code changes.
#[test]
fn a_ground_unit_given_cliff_traversal_by_data_gets_its_class() -> TestResult {
    let (_, _, ground) = cliff_rows()?;
    let bundle = Bundle::new("cliff-walker")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let edited = edit_row(
        &units,
        &ground,
        "mover_type: Ground",
        "mover_type: CliffWalker",
    )?;
    let edited = edit_row(
        &edited,
        &ground,
        "capabilities: (",
        "capabilities: (cliff_traversal: Some((max_level_step: 3)),",
    )?;
    std::fs::write(bundle.directory.join(FILES[0]), edited)?;
    let loaded = bundle.load()?;
    let spec = loaded
        .units
        .get_by_slug(&ground)
        .ok_or("the edited row")?
        .capabilities
        .cliff_traversal
        .ok_or("the authored spec")?;
    assert_eq!(spec.max_level_step, 3);
    assert_eq!(spec.jump, None);
    let classes = loaded.units.terrain_classes();
    assert!(classes.contains(&sim_map::TerrainClass::with_step(3)));
    let world = SimWorld::with_catalogs(empty_map()?, 7, loaded.units, loaded.upgrades)?;
    let built: Vec<_> = world.pathfinder.classes().collect();
    assert_eq!(built[0], sim_map::TerrainClass::GROUND);
    assert_eq!(&built[1..], classes.as_slice());
    // The behaviour half of P-13: by its data alone, the ground row now steps up a cliff.
    assert!(crosses_a_cliff(bundle.load()?, &ground)?);
    bundle.finish()?;
    Ok(())
}

/// Whether the unit of row `slug` in `catalogs`, ordered from the low side of a one-level
/// cliff with no ramp straight to the high side, reaches it within 300 ticks (plan
/// `2026-12-10-cliff-walkers-and-jumpers` P-13: a unit crosses cliffs by its data alone).
fn crosses_a_cliff(
    catalogs: RuntimeCatalogs,
    slug: &str,
) -> Result<bool, Box<dyn std::error::Error>> {
    let mut map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))?;
    for y in 12..24 {
        for x in 0..24 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    let kind = catalogs.units.id_by_slug(slug).ok_or("the row")?;
    let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
    world.vision_aware_pathfinding = false;
    let at = |x: f64, y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    let id = world.spawn_unit(kind, PlayerId(0), at(12.5, 7.5))?;
    let order = |tick| sim_types::TickBundle {
        tick,
        commands: vec![sim_types::PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![id],
            order: sim_types::UnitOrder::Move {
                target: at(12.5, 17.5),
            },
            queue: false,
        }],
        state_checksum: None,
    };
    world.step(&order(sim_types::Tick(world.current_tick)));
    for _ in 0..300 {
        if world.entities[&id].position.y >= SimScalar::from_num(12) {
            return Ok(true);
        }
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    }
    Ok(false)
}

/// Plan P-13: the shipped world builds a mesh for ground and for each shipped cliff step.
#[test]
fn the_shipped_world_builds_a_mesh_per_cliff_step() -> TestResult {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let classes = shipped.units.terrain_classes();
    assert_eq!(
        classes,
        [
            sim_map::TerrainClass::with_step(1),
            sim_map::TerrainClass::with_step(2)
        ]
    );
    let world = SimWorld::with_catalogs(empty_map()?, 7, shipped.units, shipped.upgrades)?;
    let built: Vec<_> = world.pathfinder.classes().collect();
    assert_eq!(
        built,
        [
            sim_map::TerrainClass::GROUND,
            sim_map::TerrainClass::with_step(1),
            sim_map::TerrainClass::with_step(2)
        ]
    );
    Ok(())
}

/// Plan P-13: the jumper's spec removed in a copied `units.ron` is refused while the row stays a
/// `CliffJumper`, and loads as a plain ground unit (no class of its own) once its mover is
/// `Ground` too; the walker's class stays.
#[test]
fn the_jumpers_spec_removed_by_data_makes_it_ground() -> TestResult {
    let (walker, jumper, _) = cliff_rows()?;
    let bundle = Bundle::new("cliff-jumper-removed")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let entry = cliff_entry(&units, &jumper)?;
    let without = edit_row(&units, &jumper, &entry, "")?;
    std::fs::write(bundle.directory.join(FILES[0]), &without)?;
    assert_eq!(cliff_refusal(&bundle), "MissingSpec");
    let ground = edit_row(
        &without,
        &jumper,
        "mover_type: CliffJumper",
        "mover_type: Ground",
    )?;
    std::fs::write(bundle.directory.join(FILES[0]), ground)?;
    let loaded = bundle.load()?;
    let row = loaded
        .units
        .get_by_slug(&jumper)
        .ok_or("the jumper's row")?;
    assert_eq!(row.capabilities.cliff_traversal, None);
    let walker_step = loaded
        .units
        .get_by_slug(&walker)
        .and_then(|a| a.capabilities.cliff_traversal)
        .ok_or("the walker's spec")?
        .max_level_step;
    assert_eq!(
        loaded.units.terrain_classes(),
        [sim_map::TerrainClass::with_step(walker_step)]
    );
    // The behaviour half of P-13: the former jumper walks as ground and stays below the cliff;
    // the walker still steps up it.
    assert!(!crosses_a_cliff(bundle.load()?, &jumper)?);
    assert!(crosses_a_cliff(bundle.load()?, &walker)?);
    bundle.finish()?;
    Ok(())
}

/// Plan D-1 and P-13: a spec on an air unit and a jump on a `CliffWalker` are refused at load
/// with their typed refusals.
#[test]
fn cliff_traversal_on_air_or_a_jump_on_a_walker_is_refused() -> TestResult {
    let (walker, jumper, _) = cliff_rows()?;
    let bundle = Bundle::new("cliff-refusals")?;
    let units = std::fs::read_to_string(bundle.directory.join(FILES[0]))?;
    let air = edit_row(
        &units,
        &jumper,
        "mover_type: CliffJumper",
        "mover_type: Air",
    )?;
    std::fs::write(bundle.directory.join(FILES[0]), air)?;
    assert_eq!(cliff_refusal(&bundle), "NotACliffMover");
    let jumper_entry = cliff_entry(&units, &jumper)?;
    let walker_entry = cliff_entry(&units, &walker)?;
    let jumping_walker = edit_row(&units, &walker, &walker_entry, &jumper_entry)?;
    std::fs::write(bundle.directory.join(FILES[0]), jumping_walker)?;
    assert_eq!(cliff_refusal(&bundle), "JumpOnWalker");
    bundle.finish()?;
    Ok(())
}

/// The authored worker whose shipped `BuilderSpec` has `peon`, and the first structure of its
/// faction it raises that is a gas extractor.
fn builder_and_extractor(
    catalog: &UnitCatalog,
    peon: sim_types::PeonRule,
) -> Result<(UnitTypeId, UnitTypeId), Box<dyn std::error::Error>> {
    let builder = catalog
        .archetypes()
        .filter(|arch| !catalog.factions().is_derived(arch.faction))
        .find(|arch| {
            arch.capabilities
                .builder
                .is_some_and(|spec| spec.peon == peon)
        })
        .ok_or("an authored builder with this rule")?;
    let extractor = catalog
        .archetypes()
        .find(|arch| arch.capabilities.is_gas_extractor && builder.can_raise(arch))
        .ok_or("its extractor")?;
    Ok((builder.unit_type_id, extractor.unit_type_id))
}

/// Plan `2026-12-10-faction-construction` P-14 (charter §3.3, C6): the construction model is the
/// worker's data. A `units.ron` with the Probe and Drone analogues' builder specs swapped loads
/// with no code change, and then the Probe analogue is consumed by the extractor it lays and the
/// Drone analogue is free once it lays its own.
#[test]
fn swapped_builder_specs_swap_the_construction_models() -> TestResult {
    use sim_types::PeonRule;
    let bundle = Bundle::new("swapped-builders")?;
    let shipped = bundle.load()?;
    let (probe, probe_gas) = builder_and_extractor(&shipped.units, PeonRule::Released)?;
    let (drone, drone_gas) = builder_and_extractor(&shipped.units, PeonRule::Consumed)?;
    let path = bundle.directory.join(FILES[0]);
    let text = std::fs::read_to_string(&path)?;
    let released = "builder: Some((peon: Released, approach: Edge))";
    let consumed = "builder: Some((peon: Consumed, approach: Centre))";
    assert_eq!(
        (
            text.matches(released).count(),
            text.matches(consumed).count()
        ),
        (1, 1)
    );
    let swapped = text
        .replace(released, "SWAP_MARKER")
        .replace(consumed, released)
        .replace("SWAP_MARKER", consumed);
    std::fs::write(&path, swapped)?;
    let edited = bundle.load()?;
    bundle.finish()?;
    let rule = |id| {
        edited
            .units
            .get(id)
            .ok()
            .and_then(|arch| arch.capabilities.builder)
            .map(|spec| spec.peon)
    };
    assert_eq!(rule(probe), Some(PeonRule::Consumed));
    assert_eq!(rule(drone), Some(PeonRule::Released));

    let side = 32_u32;
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (side * side) as usize];
    let gas = |x: u32| sim_map::ResourceNode {
        pos: SimVec2::new(
            SimScalar::from_num(x) + SimScalar::HALF,
            SimScalar::from_num(16.5),
        ),
        kind: sim_types::ResourceKind::Gas,
        remaining: 1_000,
        cell: (x, 16),
        placed: None,
    };
    let map = GameMap::from_cells(side, side, cells, vec![gas(8), gas(24)], Vec::new())?;
    let mut world = SimWorld::with_catalogs(map, 7, edited.units, edited.upgrades)?;
    let me = PlayerId(0);
    world.player_resources[sim_types::PlayerSlot::ALL[0]].minerals = 1_000;
    let point = |x: i32, y: i32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    let probe_unit = world.spawn_unit(probe, me, point(8, 8))?;
    let drone_unit = world.spawn_unit(drone, me, point(24, 8))?;
    let order = |unit, structure_type, cell_x| sim_types::PlayerCommand {
        player_id: me,
        entities: vec![unit],
        order: sim_types::UnitOrder::Build {
            structure_type,
            cell_x,
            cell_y: 15,
        },
        queue: false,
    };
    let tick = world.current_tick;
    world.step(&sim_types::TickBundle {
        tick: sim_types::Tick(tick),
        commands: vec![
            order(probe_unit, probe_gas, 7),
            order(drone_unit, drone_gas, 23),
        ],
        state_checksum: None,
    });
    for _ in 0..400 {
        let tick = world.current_tick;
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    }
    let laid = |kind| {
        world
            .entities
            .values()
            .find(|entity| entity.unit_type_id == kind)
            .map(|entity| entity.id)
    };
    let probe_site = laid(probe_gas).ok_or("the Probe analogue laid its extractor")?;
    assert!(
        laid(drone_gas).is_some(),
        "the Drone analogue laid its extractor"
    );
    assert_eq!(
        world.entities[&probe_unit].inside_foundation,
        Some(probe_site)
    );
    let free = &world.entities[&drone_unit];
    assert!(free.inside_foundation.is_none() && !free.is_hidden());
    assert!(free.order_queue.is_empty());
    Ok(())
}

/// Plan `2026-12-09-bunker-garrison` D-2, P-2 (B-64): `cargo_size` is read at run time. The first
/// unit row authored as 0 loads and is refused `NotCargo` by every carrier of the catalog, mobile
/// or structure, with no recompilation; a size above 8 and a `cargo_size` on a structure row are
/// refused at load naming the field.
#[test]
fn cargo_size_is_read_at_run_time() -> TestResult {
    use sim_core::economy::GameCommandError;
    use sim_types::{PlayerCommand, Tick, TickBundle, UnitOrder};

    let bundle = Bundle::new("cargo-size")?;
    let units_path = bundle.directory.join(FILES[0]);
    let structures_path = bundle.directory.join(FILES[1]);
    let units = std::fs::read_to_string(&units_path)?;
    let structures = std::fs::read_to_string(&structures_path)?;
    let unit = first_slug(&units)?;

    std::fs::write(&units_path, replace_first_field(&units, "cargo_size", "9"))?;
    assert!(matches!(
        bundle.load(),
        Err(CatalogLoadError::Invalid {
            source: SimCoreError::CatalogInvalidValue { field, .. },
            ..
        }) if field == "cargo_size"
    ));
    std::fs::write(&units_path, &units)?;
    let marker = "supply_provided:";
    let at = structures
        .find(marker)
        .ok_or("a structure's supply_provided")?;
    std::fs::write(
        &structures_path,
        format!("{}cargo_size: 1, {}", &structures[..at], &structures[at..]),
    )?;
    assert!(matches!(
        bundle.load(),
        Err(CatalogLoadError::Invalid {
            source: SimCoreError::CatalogInvalidValue { field, .. },
            ..
        }) if field == "cargo_size"
    ));
    std::fs::write(&structures_path, &structures)?;

    std::fs::write(&units_path, replace_first_field(&units, "cargo_size", "0"))?;
    let catalogs = bundle.load()?;
    let passenger_type = catalogs.units.get_by_slug(&unit).ok_or("the edited unit")?;
    assert_eq!(passenger_type.cargo_size, 0);
    let passenger_type = passenger_type.unit_type_id;
    let carriers: Vec<(UnitTypeId, bool)> = catalogs
        .units
        .archetypes()
        .filter(|a| a.capabilities.transport.is_some())
        .map(|a| {
            (
                a.unit_type_id,
                matches!(a.shape, ShapeKind::BuildingDome { .. }),
            )
        })
        .collect();
    assert!(carriers.len() >= 2, "the shipped catalog has carriers");
    for (carrier_type, structure) in carriers {
        let mut world = SimWorld::with_catalogs(
            GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?,
            7,
            catalogs.units.clone(),
            catalogs.upgrades.clone(),
        )?;
        let carrier = if structure {
            world.spawn_structure(carrier_type, PlayerId(0), 8, 8)?
        } else {
            world.spawn_unit(
                carrier_type,
                PlayerId(0),
                SimVec2::new(SimScalar::from_num(8), SimScalar::from_num(8)),
            )?
        };
        let passenger = world.spawn_unit(
            passenger_type,
            PlayerId(0),
            SimVec2::new(SimScalar::from_num(20), SimScalar::from_num(20)),
        )?;
        world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands: vec![PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![passenger],
                order: UnitOrder::Load { carrier },
                queue: false,
            }],
            state_checksum: None,
        });
        assert_eq!(
            world.game_command_outcomes()[0].result,
            Err(GameCommandError::NotCargo { carrier, passenger }),
            "{carrier_type:?}"
        );
    }
    bundle.finish()?;
    Ok(())
}

/// For every structure carrier of `catalogs` (by capability, in catalog order): whether a unit
/// of the first archetype it admits, loaded into it through the transport API, fires from
/// cargo (plan `2026-12-09-bunker-garrison` D-5).
fn garrisoned_carriers(catalogs: RuntimeCatalogs) -> Result<Vec<bool>, Box<dyn std::error::Error>> {
    // Room for ten carriers 9 cells apart: the Command Center and Bunker analogues and the
    // Nydus rows with their Coven twins are seven.
    let map = GameMap::new(96, 48, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 9, catalogs.units, catalogs.upgrades)?;
    let carriers: Vec<(UnitTypeId, sim_types::TransportSpec)> = world
        .catalog
        .archetypes()
        .filter(|arch| matches!(arch.shape, ShapeKind::BuildingDome { .. }))
        .filter_map(|arch| Some((arch.unit_type_id, arch.capabilities.transport.clone()?)))
        .collect();
    let mut fires = Vec::new();
    for (index, (kind, spec)) in carriers.into_iter().enumerate() {
        let passenger_kind = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.cargo_size >= 1
                    && arch.cargo_size <= spec.max_cargo_size
                    && spec.admits(arch.unit_type_id, arch.faction, arch.attributes)
            })
            .ok_or("an admitted passenger")?
            .unit_type_id;
        let cell = 4 + 9 * u32::try_from(index)?;
        let carrier = world.spawn_structure(kind, PlayerId(0), cell, 4)?;
        let passenger = world.spawn_unit(
            passenger_kind,
            PlayerId(0),
            SimVec2::new(SimScalar::from_num(cell), SimScalar::from_num(20)),
        )?;
        world.try_load_unit_into_transport(passenger, carrier)?;
        fires.push(world.entities[&passenger].fires_from_cargo());
    }
    Ok(fires)
}

/// Plan `2026-12-09-bunker-garrison` P-14 (charter §3.3, C6): the garrison is read from
/// `structures.ron` at run time. With the Bunker analogue's garrison removed, no passenger fires
/// from cargo; with a garrison given to the first structure carrier too, its passenger fires
/// from cargo; both load in the same binary.
#[test]
fn an_edited_garrison_applies() -> TestResult {
    let bundle = Bundle::new("garrison")?;
    let shipped = bundle.load()?;
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let garrison = "garrison: Some((\n                    weapon_range_bonus: 1.0,\n                    \
                    melee_weapons_fire: false,\n                    redirect_attack: true,\n                    \
                    redirect_stop: true,\n                    redirect_stim: true,\n                )),";
    assert!(
        text.contains(garrison),
        "the shipped Bunker authors its garrison"
    );
    std::fs::write(&path, text.replace(garrison, "garrison: None,"))?;
    let removed = bundle.load()?;
    std::fs::write(
        &path,
        text.replacen(
            "garrison: None,",
            "garrison: Some((weapon_range_bonus: 1.0, melee_weapons_fire: true, \
             redirect_attack: false, redirect_stop: false, redirect_stim: false)),",
            1,
        ),
    )?;
    let added = bundle.load()?;
    bundle.finish()?;
    let shipped = garrisoned_carriers(shipped)?;
    assert_eq!(
        shipped.iter().filter(|&&fires| fires).count(),
        1,
        "{shipped:?}"
    );
    let removed = garrisoned_carriers(removed)?;
    assert!(removed.iter().all(|&fires| !fires), "{removed:?}");
    let added = garrisoned_carriers(added)?;
    assert_eq!(added.iter().filter(|&&fires| fires).count(), 2, "{added:?}");
    assert_eq!(
        added.first(),
        Some(&true),
        "the first structure carrier fires"
    );
    Ok(())
}

/// The shared-hold carriers of `catalogs`, in catalog order: each one's slug, its hold's slug and
/// its unload period.
fn hold_carriers(catalogs: &RuntimeCatalogs) -> Vec<(String, String, u16)> {
    catalogs
        .units
        .archetypes()
        .filter_map(|arch| {
            let spec = arch.capabilities.transport.as_ref()?;
            let hold = catalogs.units.holds().get(usize::from(spec.hold?.0))?;
            Some((arch.slug.clone(), hold.clone(), spec.unload_period_ticks))
        })
        .collect()
}

/// Plan `2026-12-09-nydus-network` P-20, data half (charter §3.3, C6): a shared hold and its
/// periods are read from `structures.ron` at run time. With the unload period edited to 3 on
/// both Nydus rows, both specs carry 3; with a second hold slug on one row, that row opens on a
/// hold of its own, numbered by sorted slug; both load in the same binary. Each authored row's
/// Coven twin (`faction_derivations.ron`) carries its source's spec, hold slug included. The
/// cadence half: the edited period sets the hold's passengers down 3 steps apart.
#[test]
fn an_edited_shared_hold_applies() -> TestResult {
    let bundle = Bundle::new("shared-hold")?;
    let shipped = hold_carriers(&bundle.load()?);
    let shipped_steps = hold_unload_steps(bundle.load()?)?;
    let path = bundle.directory.join(FILES[1]);
    let text = std::fs::read_to_string(&path)?;
    let (period, hold) = ("unload_period_ticks: 9,", "hold: Some(\"nydus_hold\"),");
    assert_eq!(text.matches(period).count(), 2, "the two Nydus rows");
    assert_eq!(text.matches(hold).count(), 2, "the two Nydus rows");
    std::fs::write(&path, text.replace(period, "unload_period_ticks: 3,"))?;
    let faster = hold_carriers(&bundle.load()?);
    let faster_steps = hold_unload_steps(bundle.load()?)?;
    let at = text.rfind(hold).ok_or("a second hold row")?;
    let split = format!(
        "{}hold: Some(\"another_hold\"),{}",
        &text[..at],
        &text[at + hold.len()..]
    );
    std::fs::write(&path, split)?;
    let split_catalogs = bundle.load()?;
    bundle.finish()?;
    // The Network and Worm analogues and their twins, in ID order: the Network (144), its twin
    // (163), the Worm (166) and its twin (167).
    assert_eq!(shipped.len(), 4, "{shipped:?}");
    assert!(
        shipped
            .iter()
            .all(|(_, hold, period)| hold == "nydus_hold" && *period == 9),
        "{shipped:?}"
    );
    assert!(
        faster.iter().all(|(_, _, period)| *period == 3),
        "{faster:?}"
    );
    let split = hold_carriers(&split_catalogs);
    assert_eq!(split_catalogs.units.holds(), ["another_hold", "nydus_hold"]);
    assert_eq!(
        split
            .iter()
            .map(|(_, hold, _)| hold.as_str())
            .collect::<Vec<_>>(),
        ["nydus_hold", "nydus_hold", "another_hold", "another_hold"],
        "the last authored row, and its twin, open on a hold of their own"
    );
    // P-20, cadence half: the same binary sets the hold's passengers down at the edited period,
    // after the same initial delay.
    let delay = shipped_steps.first().copied().ok_or("a first drop")?;
    assert_eq!(shipped_steps, [delay, delay + 9, delay + 18]);
    assert_eq!(faster_steps, [delay, delay + 3, delay + 6]);
    Ok(())
}

/// The steps, from an `UnloadAll` at step 0 on the first shared-hold carrier of `catalogs` (the
/// Nydus Network analogue), on which it sets down each of three passengers on an open map.
fn hold_unload_steps(catalogs: RuntimeCatalogs) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 9, catalogs.units, catalogs.upgrades)?;
    let carrier_type = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities
                .transport
                .as_ref()
                .is_some_and(|spec| spec.hold.is_some())
        })
        .map(|arch| (arch.unit_type_id, arch.faction))
        .ok_or("a shared-hold carrier")?;
    let walker_type = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.faction == carrier_type.1
                && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && !arch.is_immobile_by_default()
                && arch.capabilities.transport.is_none()
                && arch.cargo_size == 1
        })
        .map(|arch| arch.unit_type_id)
        .ok_or("a walker of the carrier's faction")?;
    let carrier = world.spawn_structure(carrier_type.0, PlayerId(0), 10, 10)?;
    for x in [9.5, 11.5, 13.5] {
        let walker = world.spawn_unit(
            walker_type,
            PlayerId(0),
            SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(14.0)),
        )?;
        world.try_load_unit_into_transport(walker, carrier)?;
    }
    let aboard = |world: &SimWorld| {
        world
            .entities
            .values()
            .filter(|e| e.transport_carrier() == Some(carrier))
            .count()
    };
    let mut steps = Vec::new();
    for step in 0..100 {
        let commands = if step == 0 {
            vec![sim_types::PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![carrier],
                order: sim_types::UnitOrder::UnloadAll,
                queue: false,
            }]
        } else {
            Vec::new()
        };
        let before = aboard(&world);
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(world.current_tick),
            commands,
            state_checksum: None,
        });
        if aboard(&world) < before {
            steps.push(step);
        }
    }
    Ok(steps)
}

/// P-19 of plan `2026-12-08-zerg-burrow`: which burrows the Burrow research gates is catalog
/// data. Dropping one row's unlock from `upgrades.ron` frees that row's burrow, with nothing
/// researched, and leaves the others locked, without recompiling.
#[test]
fn an_edited_burrow_research_frees_a_burrow_without_recompiling() -> TestResult {
    let bundle = Bundle::new("burrow-unlock")?;
    let shipped = bundle.load()?;
    // The first unlock of a switch into a burrowed mode (the Burrow research's first row).
    let (slug, name) = shipped
        .upgrades
        .upgrades()
        .flat_map(|upgrade| &upgrade.effects)
        .find_map(|effect| {
            let sim_types::UpgradeEffect::UnlockAbility {
                target_slug,
                ability_slug,
            } = effect
            else {
                return None;
            };
            let arch = shipped.units.get_by_slug(target_slug)?;
            let ability = arch.abilities.iter().find(|a| a.name == *ability_slug)?;
            let sim_types::AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
                return None;
            };
            arch.get_mode(mode_name)?
                .burrowed
                .then(|| (target_slug.clone(), ability_slug.clone()))
        })
        .ok_or("an unlocked burrow")?;
    let path = bundle.directory.join(FILES[2]);
    let text = std::fs::read_to_string(&path)?;
    let unlock = text
        .match_indices("UnlockAbility(")
        .map(|(at, _)| at)
        .find(|&at| {
            let body = &text[at..text[at..].find(')').map_or(text.len(), |end| at + end)];
            body.contains(&format!("\"{slug}\"")) && body.contains(&format!("\"{name}\""))
        })
        .ok_or("the unlock in upgrades.ron")?;
    let end = unlock + text[unlock..].find("),").ok_or("the unlock's end")? + 2;
    std::fs::write(&path, format!("{}{}", &text[..unlock], &text[end..]))?;
    let edited = bundle.load()?;
    for (catalogs, locked) in [(&shipped, true), (&edited, false)] {
        assert_eq!(catalogs.upgrades.unlocks_ability(&slug, &name), locked);
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
        let world =
            SimWorld::with_catalogs(map, 3, catalogs.units.clone(), catalogs.upgrades.clone())?;
        let arch = world.catalog.get_by_slug(&slug).ok_or("the row")?;
        assert_eq!(
            world.is_ability_unlocked(arch, PlayerId(0), &name),
            !locked,
            "{slug}: {name} with nothing researched"
        );
    }
    // The research still gates the other rows.
    assert!(edited
        .upgrades
        .upgrades()
        .flat_map(|upgrade| &upgrade.effects)
        .any(|effect| matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, ability_slug }
            if *target_slug != slug && *ability_slug == name)));
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-12-10-weapon-and-ability-range-upgrades` P-13: a weapon change and a cast-range
/// change authored in `upgrades.ron` for archetypes the plan never names (found by capability: a
/// mode that overrides the ground weapon, an ability with a cast range) load and act with no
/// code change. The researched mode weapon reaches farther and scans farther, the archetype's own
/// weapon does not, and the ability's cast range grows.
#[test]
fn authored_weapon_and_cast_range_changes_act_on_any_archetype() -> TestResult {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let (moded, mode_name, mode_weapon) = shipped
        .units
        .archetypes()
        .find_map(|archetype| {
            let has_toggle = archetype.abilities.iter().any(|ability| {
                matches!(
                    ability.effect,
                    sim_types::AbilityEffectSpec::SiegeModeToggle { .. }
                )
            });
            archetype.modes.iter().find_map(|mode| {
                let weapon = mode.ground_weapon_override.clone().flatten()?;
                (!has_toggle && mode.zone.is_none() && archetype.weapon.is_some())
                    .then(|| (archetype.clone(), mode.mode_name.clone(), weapon))
            })
        })
        .ok_or("an archetype with a weapon and a mode that overrides it")?;
    let (caster, ability) = shipped
        .units
        .archetypes()
        .find_map(|archetype| {
            archetype.abilities.iter().find_map(|ability| {
                let unique = archetype
                    .abilities
                    .iter()
                    .filter(|other| other.name == ability.name)
                    .count()
                    == 1;
                let zoned_switch = matches!(
                    &ability.effect,
                    sim_types::AbilityEffectSpec::SwitchMode { mode_name }
                        if archetype.get_mode(mode_name).is_some_and(|mode| mode.zone.is_some())
                );
                (unique && !zoned_switch && ability.cast_range > SimScalar::ZERO)
                    .then(|| (archetype.clone(), ability.clone()))
            })
        })
        .ok_or("an ability with a cast range")?;
    let upgrade = shipped
        .upgrades
        .upgrades()
        .next()
        .ok_or("a shipped upgrade")?
        .slug
        .clone();
    let bundle = Bundle::new("range-upgrades")?;
    let upgrades = std::fs::read_to_string(bundle.directory.join(FILES[2]))?;
    let effects = format!(
        "effects: [\n                ModifyWeapon(target_slug: \"{}\", weapon: {:?}, mode: Some(\"{}\"), \
         range_delta: 1.5, scan_range_delta: 0.5),\n                ModifyAbilityRange(target_slug: \
         \"{}\", ability_name: \"{}\", cast_range_delta: 2.0),",
        moded.slug, mode_weapon.key.slot, mode_name, caster.slug, ability.name
    );
    std::fs::write(
        bundle.directory.join(FILES[2]),
        upgrades.replacen("effects: [", &effects, 1),
    )?;
    let catalogs = bundle.load()?;
    let mut world = SimWorld::with_catalogs(empty_map()?, 7, catalogs.units, catalogs.upgrades)?;
    let unit = world.spawn_unit(moded.unit_type_id, PlayerId(0), SimVec2::from_i32(4, 4))?;
    let cast_by = world.spawn_unit(caster.unit_type_id, PlayerId(0), SimVec2::from_i32(10, 10))?;
    let own = moded.weapon.clone().ok_or("the archetype's own weapon")?;
    let arch = world.catalog.get(moded.unit_type_id)?.clone();
    let read = |world: &SimWorld| {
        let entity = &world.entities[&unit];
        (
            world.entity_weapon_range(entity, &mode_weapon, &moded.slug),
            world.entity_weapon_range(entity, &own, &moded.slug),
            world.effective_scan_range(entity, &arch, &mode_weapon),
            world.effective_cast_range(&world.entities[&cast_by], &ability),
        )
    };
    let before = read(&world);
    world.research_upgrade(PlayerId(0), &upgrade)?;
    let after = read(&world);
    assert_eq!(
        after.0,
        before.0 + SimScalar::from_num(1.5),
        "the mode weapon"
    );
    assert_eq!(after.1, before.1, "the archetype's own weapon is untouched");
    assert_eq!(
        after.2,
        before.2 + SimScalar::from_num(0.5),
        "the scan with it"
    );
    assert_eq!(after.3, before.3 + SimScalar::from_i32(2), "the cast range");
    assert_eq!(before.3, ability.cast_range);
    bundle.finish()?;
    Ok(())
}

/// Plan `2026-12-12-sc2-mechanic-gaps` P-17 (D-8, R1, R2): the field is required on every
/// structure row (a row without it does not load), and every structure but the Nydus Worm
/// analogue (and its derived twin) disables its armour while built.
#[test]
fn every_structure_states_whether_it_is_armoured_while_built() -> TestResult {
    let catalogs = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let mut armoured = Vec::new();
    for arch in catalogs.units.archetypes() {
        if !matches!(arch.shape, ShapeKind::BuildingDome { .. }) {
            assert!(
                !arch.foundation.armor_disabled_while_constructing,
                "{}",
                arch.slug
            );
            continue;
        }
        if !arch.foundation.armor_disabled_while_constructing {
            armoured.push(arch.sc2_analogue().unwrap_or_default().to_owned());
        }
    }
    assert!(
        !armoured.is_empty(),
        "the Nydus Worm analogue keeps its armour"
    );
    assert!(
        armoured
            .iter()
            .all(|analogue| analogue.starts_with("Nydus Worm")),
        "{armoured:?}"
    );

    let bundle = Bundle::new("armor-disabled-required")?;
    let path = bundle.directory.join("structures.ron");
    let source = std::fs::read_to_string(&path)?;
    let first = source
        .find("armor_disabled_while_constructing: true,")
        .ok_or("a structure states the flag")?;
    let mut edited = source.clone();
    edited.replace_range(
        first..first + "armor_disabled_while_constructing: true,".len(),
        "",
    );
    std::fs::write(&path, edited)?;
    assert!(
        bundle.load().is_err(),
        "a row without the flag does not load"
    );
    bundle.finish()?;
    Ok(())
}

/// The rows whose weapons' `RangeSlop` is not 5.0.14's default 1 (evidence
/// `2026-12-13-sc2-ability-mode-and-slop-gaps` §1.1, the V-7 census): the row, whether only its
/// mode's ground override carries the value (the Liberator analogue's Defender weapon), and the
/// value.
const RANGE_SLOP_CENSUS: [(&str, bool, f32); 9] = [
    ("sonic_bat", false, 2.0),           // GlaiveWurm, liberty WeaponData:402
    ("prismatic_saucer", false, 2.0),    // VoidRaySwarm, void WeaponData:167
    ("stag_behemoth", false, 1.25),      // KaiserBlades, voidmulti WeaponData:126
    ("tripod_annihilator", false, 0.0),  // ThermalLances, liberty WeaponData:505
    ("sky_bastion", true, 0.0),          // LiberatorAGWeapon, balancemulti WeaponData:125
    ("flak_array_dome", false, 0.0),     // LongboltMissile, liberty WeaponData:308
    ("tesla_sentinel_dome", false, 0.0), // PhotonCannon, liberty WeaponData:537
    ("thorn_lasher_dome", false, 0.0),   // ImpalerTentacle, liberty WeaponData:372
    ("spore_spire_dome", false, 0.0),    // AcidSpew, liberty WeaponData:383
];

/// P-13 of plan `2026-12-13-sc2-ability-mode-and-slop-gaps` (D-9): every authored weapon, mode
/// overrides included, carries the `RangeSlop` of the V-7 census (1, 5.0.14's `CWeapon` default,
/// unless the census names another value); the derived rows copy their sources' weapons
/// (`coven_catalog_tests.rs`). A weapon row without `range_slop` fails to load.
#[test]
fn every_weapon_states_its_starcraft_range_slop() -> TestResult {
    let catalogs = sim_fixtures::authored_catalogs();
    let mut weapons = 0;
    for arch in catalogs.units.archetypes() {
        let census = RANGE_SLOP_CENSUS.iter().find(|row| row.0 == arch.slug);
        let expected = |override_weapon: bool| match census {
            Some(&(_, only_override, value)) if override_weapon || !only_override => value,
            _ => 1.0,
        };
        let base = [&arch.weapon, &arch.ground_weapon, &arch.air_weapon]
            .into_iter()
            .flatten()
            .map(|weapon| (weapon, false));
        let overrides = arch
            .modes
            .iter()
            .flat_map(|mode| {
                [
                    (&mode.ground_weapon_override, true),
                    (&mode.air_weapon_override, false),
                ]
            })
            .filter_map(|(weapon, ground)| {
                weapon
                    .as_ref()
                    .and_then(Option::as_ref)
                    .map(|w| (w, ground))
            });
        for (weapon, override_ground) in base.chain(overrides) {
            weapons += 1;
            assert_eq!(
                weapon.range_slop,
                SimScalar::from_num(expected(override_ground)),
                "{} '{}'",
                arch.slug,
                weapon.name
            );
        }
    }
    assert!(weapons >= 59, "the census covers {weapons} weapons");

    let bundle = Bundle::new("range-slop")?;
    let units = std::fs::read_to_string(bundle.directory.join("units.ron"))?;
    let line = units
        .lines()
        .find(|line| line.trim_start().starts_with("range_slop:"))
        .ok_or("a weapon states its slop")?;
    std::fs::write(
        bundle.directory.join("units.ron"),
        units.replacen(line, "", 1),
    )?;
    let refused = bundle.load();
    bundle.finish()?;
    let message = format!(
        "{:?}",
        refused.err().ok_or("a weapon without its slop loads")?
    );
    assert!(message.contains("range_slop"), "{message}");
    Ok(())
}
