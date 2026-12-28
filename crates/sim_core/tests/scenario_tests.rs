//! # Scenario Builder Integration Tests
//!
//! Verifies end-to-end scenario construction, map document conversion, start loadout
//! parsing, deterministic entity placement, and comprehensive error paths.
//!
//! ## Subsystem Invariants Tested
//! 1. **Complete Entity Spawning:** Two-player setup spawns exactly 2 dome town halls and 12 welder drones.
//! 2. **Exact Positioning:** Town hall center matches the start location footprint center.
//! 3. **Placement Validity:** Units are placed strictly on ground-pathable, non-ramp, non-abyss cells, on
//!    rings 1..=3 around the town hall first and on outer rings 4, 5, … of the hall's ground region only
//!    when those are full; a loadout the region cannot hold is a typed error.
//! 4. **Deterministic Checksums:** Stepping two identically initialized worlds for 200 ticks yields bit-for-bit identical checksums.
//! 5. **Error Coverage:** Every typed [`ScenarioError`] variant is explicitly verified with negative test cases.
//! 6. **Catalog Integrity:** Authoritative starting loadouts file on disk resolves fully against the starter unit roster.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::doc_markdown,
    clippy::too_many_lines,
    clippy::cast_possible_wrap
)]

use std::path::{Path, PathBuf};

use sim_core::scenario::{
    apply_initial_orders, load_scenario_battle, load_scenario_world, ring_perimeter, InitialOrder,
    PlayerSetup, ScenarioError, ScenarioManifest, StartLoadoutCatalog,
};
use sim_map::validation::validate_map;
use sim_map::{
    CellFlags, CliffLevel, MapCellSpec, MapDocument, MapFile, MapMetadata, PathRequest, RampDir,
    ResourceKind, TerrainKind,
};
use sim_types::UnitOrder;
use sim_types::{PlayerId, PlayerSlot, ShapeKind, SimScalar, SimVec2, Tick, TickBundle};

fn empty_bundle(tick: u32) -> TickBundle {
    TickBundle {
        tick: Tick(tick),
        commands: Vec::new(),
        state_checksum: None,
    }
}

fn resolve_path(rel: &str) -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.join(rel)
}

/// Helper to build a minimal valid 32x32 document with two start locations.
fn base_valid_doc() -> MapDocument {
    let width = 32;
    let height = 32;
    let total = (width * height) as usize;

    let cells = vec![
        MapCellSpec {
            level: CliffLevel(0),
            ramp: None,
            terrain: TerrainKind::Grass,
            flags: CellFlags::BUILDABLE | CellFlags::GROUND_PATHABLE,
        };
        total
    ];

    let mut doc = MapDocument {
        metadata: MapMetadata {
            title: "Test Map".to_string(),
            author: "Tester".to_string(),
            description: "Minimal test map".to_string(),
            theme: "orbital_foundry".to_string(),
        },
        width,
        height,
        cells,
        resources: Vec::new(),
        watchtowers: Vec::new(),
        start_locations: Vec::new(),
    };

    let start_0_id = doc.next_entity_id();
    doc.start_locations.push(sim_map::MapStartLocation {
        id: start_0_id,
        player_slot: 0,
        cell: (4, 4),
        footprint: (5, 5),
    });

    let start_1_id = doc.next_entity_id();
    doc.start_locations.push(sim_map::MapStartLocation {
        id: start_1_id,
        player_slot: 1,
        cell: (22, 22),
        footprint: (5, 5),
    });

    let report = validate_map(&doc);
    assert!(
        report.is_playable(),
        "base_valid_doc must be playable: {:?}",
        report.errors
    );
    doc
}

#[test]
fn showcase_two_players_spawns_expected_entities() {
    let map_path = resolve_path("../../assets/maps/showcase_canyon.scmap.ron");
    let file = MapFile::load(&map_path).expect("failed to load showcase_canyon.scmap.ron");
    let doc = file
        .decode()
        .expect("failed to decode showcase_canyon.scmap.ron");

    let loadouts_path = resolve_path("../../assets/catalog/start_loadouts.ron");
    let loadouts =
        StartLoadoutCatalog::load(&loadouts_path).expect("failed to load start loadouts");

    let players = vec![
        PlayerSetup {
            player_slot: 0,
            loadout_slug: "standard_automaton".to_string(),
        },
        PlayerSetup {
            player_slot: 1,
            loadout_slug: "standard_automaton".to_string(),
        },
    ];

    let world = sim_fixtures::scenario_world(&doc, &loadouts, &players, 42)
        .expect("build_world should succeed");

    // Exactly 2 structures + 12 units = 14 entities.
    assert_eq!(world.entities.len(), 14);

    let mut structures = Vec::new();
    let mut units = Vec::new();
    for entity in world.entities.values() {
        let arch = world
            .catalog
            .get(entity.unit_type_id)
            .expect("archetype exists");
        if matches!(arch.shape, ShapeKind::BuildingDome { .. }) {
            structures.push(entity);
        } else {
            units.push(entity);
        }
    }

    assert_eq!(structures.len(), 2);
    assert_eq!(units.len(), 12);

    // Verify Player 0 town hall center: cell (6, 6) + 2.5 = (8.5, 8.5)
    let p0_th = structures
        .iter()
        .find(|e| e.owner == PlayerId(0))
        .expect("Player 0 town hall must exist");
    assert_eq!(
        p0_th.position,
        SimVec2::new(SimScalar::from_num(8.5), SimScalar::from_num(8.5))
    );

    // Verify Player 1 town hall center: cell (53, 53) + 2.5 = (55.5, 55.5)
    let p1_th = structures
        .iter()
        .find(|e| e.owner == PlayerId(1))
        .expect("Player 1 town hall must exist");
    assert_eq!(
        p1_th.position,
        SimVec2::new(SimScalar::from_num(55.5), SimScalar::from_num(55.5))
    );

    // Verify all units are on valid pathable, non-ramp, non-abyss cells
    // and are within Chebyshev distance 1..=3 from their player's town hall footprint.
    for entity in &units {
        let ux = entity.position.x.0.to_num::<u32>();
        let uy = entity.position.y.0.to_num::<u32>();
        let cell = world.map.cell(ux, uy).expect("unit cell in bounds");

        assert!(
            cell.flags.contains(CellFlags::GROUND_PATHABLE),
            "unit cell must be GROUND_PATHABLE"
        );
        assert_ne!(
            cell.terrain_kind,
            TerrainKind::Abyss,
            "unit cell must not be Abyss"
        );
        assert!(cell.ramp.is_none(), "unit cell must not be a ramp");
        assert!(
            !cell.flags.contains(CellFlags::RAMP),
            "unit cell must not have RAMP flag"
        );

        let (fp_min_x, fp_min_y) = if entity.owner == PlayerId(0) {
            (6, 6)
        } else {
            (53, 53)
        };
        let fp_max_x = fp_min_x + 4;
        let fp_max_y = fp_min_y + 4;

        let ix = ux as i32;
        let iy = uy as i32;
        let dx = if ix < fp_min_x {
            fp_min_x - ix
        } else if ix > fp_max_x {
            ix - fp_max_x
        } else {
            0
        };
        let dy = if iy < fp_min_y {
            fp_min_y - iy
        } else if iy > fp_max_y {
            iy - fp_max_y
        } else {
            0
        };
        let chebyshev = dx.max(dy);
        assert!(
            (1..=3).contains(&chebyshev),
            "unit at ({ix}, {iy}) has chebyshev distance {chebyshev} which is outside 1..=3"
        );
    }
}

#[test]
fn build_world_is_deterministic() {
    let map_path = resolve_path("../../assets/maps/showcase_canyon.scmap.ron");
    let file = MapFile::load(&map_path).expect("failed to load showcase_canyon.scmap.ron");
    let doc = file
        .decode()
        .expect("failed to decode showcase_canyon.scmap.ron");

    let loadouts_path = resolve_path("../../assets/catalog/start_loadouts.ron");
    let loadouts =
        StartLoadoutCatalog::load(&loadouts_path).expect("failed to load start loadouts");

    let players = vec![
        PlayerSetup {
            player_slot: 0,
            loadout_slug: "standard_automaton".to_string(),
        },
        PlayerSetup {
            player_slot: 1,
            loadout_slug: "standard_automaton".to_string(),
        },
    ];

    let seed = 0x5CA1_AB1E;
    let mut world1 =
        sim_fixtures::scenario_world(&doc, &loadouts, &players, seed).expect("build world 1");
    let mut world2 =
        sim_fixtures::scenario_world(&doc, &loadouts, &players, seed).expect("build world 2");

    assert_eq!(
        world1.compute_checksum(),
        world2.compute_checksum(),
        "initial checksums must match"
    );

    for tick in 1..=200 {
        let bundle = empty_bundle(tick);
        world1.step(&bundle);
        world2.step(&bundle);

        assert_eq!(
            world1.compute_checksum(),
            world2.compute_checksum(),
            "checksums diverged at tick {tick}"
        );
    }
}

#[test]
fn error_invalid_map() {
    let mut doc = base_valid_doc();
    // Invalidate map by clearing start locations (requires at least MIN_START_LOCATIONS = 2).
    doc.start_locations.clear();

    let loadouts_path = resolve_path("../../assets/catalog/start_loadouts.ron");
    let loadouts =
        StartLoadoutCatalog::load(&loadouts_path).expect("failed to load start loadouts");
    let players = vec![PlayerSetup {
        player_slot: 0,
        loadout_slug: "standard_automaton".to_string(),
    }];

    let res = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1);
    assert!(
        matches!(res, Err(ScenarioError::InvalidMap(ref errors)) if !errors.is_empty()),
        "expected non-empty InvalidMap error"
    );
}

#[test]
fn error_missing_start_location() {
    let doc = base_valid_doc();
    let loadouts_path = resolve_path("../../assets/catalog/start_loadouts.ron");
    let loadouts =
        StartLoadoutCatalog::load(&loadouts_path).expect("failed to load start loadouts");

    let players = vec![
        PlayerSetup {
            player_slot: 0,
            loadout_slug: "standard_automaton".to_string(),
        },
        PlayerSetup {
            player_slot: 7, // Slot 7 does not exist on doc
            loadout_slug: "standard_automaton".to_string(),
        },
    ];

    let res = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1);
    assert!(
        matches!(res, Err(ScenarioError::MissingStartLocation { slot: 7 })),
        "expected MissingStartLocation for slot 7"
    );
}

#[test]
fn error_unknown_loadout() {
    let doc = base_valid_doc();
    let loadouts_path = resolve_path("../../assets/catalog/start_loadouts.ron");
    let loadouts =
        StartLoadoutCatalog::load(&loadouts_path).expect("failed to load start loadouts");

    let players = vec![PlayerSetup {
        player_slot: 0,
        loadout_slug: "non_existent_faction".to_string(),
    }];

    let res = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1);
    assert!(
        matches!(res, Err(ScenarioError::UnknownLoadout(ref slug)) if slug == "non_existent_faction"),
        "expected UnknownLoadout for non_existent_faction"
    );
}

#[test]
fn error_unknown_slug() {
    let doc = base_valid_doc();
    let raw_ron = r#"
    (
        loadouts: [
            (
                slug: "custom_loadout",
                display_name: "Custom",
                editor_default: true,
                town_hall: "ghost_building_slug",
                units: [],
            ),
        ],
    )
    "#;
    let loadouts = StartLoadoutCatalog::from_ron_str(raw_ron).expect("valid RON");
    let players = vec![PlayerSetup {
        player_slot: 0,
        loadout_slug: "custom_loadout".to_string(),
    }];

    let res = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1);
    assert!(
        matches!(res, Err(ScenarioError::UnknownSlug(ref slug)) if slug == "ghost_building_slug"),
        "expected UnknownSlug for ghost_building_slug"
    );
}

#[test]
fn error_town_hall_not_a_dome() {
    let doc = base_valid_doc();
    // Point town_hall to "welder_drone", which is a mobile unit (ShapeKind::UnitSphere), not a dome.
    let raw_ron = r#"
    (
        loadouts: [
            (
                slug: "unit_as_hall",
                display_name: "Unit as Hall",
                editor_default: true,
                town_hall: "welder_drone",
                units: [],
            ),
        ],
    )
    "#;
    let loadouts = StartLoadoutCatalog::from_ron_str(raw_ron).expect("valid RON");
    let players = vec![PlayerSetup {
        player_slot: 0,
        loadout_slug: "unit_as_hall".to_string(),
    }];

    let res = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1);
    assert!(
        matches!(res, Err(ScenarioError::TownHallNotADome(ref slug)) if slug == "welder_drone"),
        "expected TownHallNotADome for welder_drone"
    );
}

#[test]
fn error_town_hall_does_not_fit() {
    let mut doc = base_valid_doc();
    // Reduce footprint of slot 0 to 3x3, which is smaller than 5x5 foundry_core_dome.
    doc.start_locations[0].footprint = (3, 3);

    let loadouts_path = resolve_path("../../assets/catalog/start_loadouts.ron");
    let loadouts =
        StartLoadoutCatalog::load(&loadouts_path).expect("failed to load start loadouts");
    let players = vec![PlayerSetup {
        player_slot: 0,
        loadout_slug: "standard_automaton".to_string(),
    }];

    let res = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1);
    assert!(
        matches!(res, Err(ScenarioError::TownHallDoesNotFit { slot: 0 })),
        "expected TownHallDoesNotFit for slot 0"
    );
}

#[test]
fn error_not_enough_spawn_cells() {
    let doc = base_valid_doc();
    // The hall's ground region is enclosed by the map's edges: the 32x32 map less slot 0's 5x5
    // hall and slot 1's footprint grown by three cells (11x11, reserved) holds
    // 1024 - 25 - 121 = 878 cells. Requesting 900 units exhausts it.
    let raw_ron = r#"
    (
        loadouts: [
            (
                slug: "swarms_overflow",
                display_name: "Too Many Units",
                editor_default: true,
                town_hall: "foundry_core_dome",
                units: [
                    (slug: "welder_drone", count: 250),
                    (slug: "welder_drone", count: 250),
                    (slug: "welder_drone", count: 250),
                    (slug: "welder_drone", count: 150),
                ],
            ),
        ],
    )
    "#;
    let loadouts = StartLoadoutCatalog::from_ron_str(raw_ron).expect("valid RON");
    let players = vec![PlayerSetup {
        player_slot: 0,
        loadout_slug: "swarms_overflow".to_string(),
    }];

    let res = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1);
    assert!(
        matches!(res, Err(ScenarioError::NotEnoughSpawnCells { slot: 0, .. })),
        "expected NotEnoughSpawnCells for slot 0"
    );
    assert!(
        matches!(
            res,
            Err(ScenarioError::NotEnoughSpawnCells {
                requested: 900,
                placed: 878,
                ..
            })
        ),
        "expected 878 of 900 placed, got {:?}",
        res.err()
    );
}

/// The loadout that overflowed rings 1 to 3 before outer rings existed now loads: 96 units on
/// rings 1 to 3 as before, and the last 4 on ring 4.
#[test]
fn hundred_units_load_with_four_on_ring_four() {
    let doc = base_valid_doc();
    let raw_ron = r#"
    (
        loadouts: [
            (
                slug: "hundred",
                display_name: "One Hundred Units",
                editor_default: true,
                town_hall: "foundry_core_dome",
                units: [
                    (slug: "welder_drone", count: 100),
                ],
            ),
        ],
    )
    "#;
    let loadouts = StartLoadoutCatalog::from_ron_str(raw_ron).expect("valid RON");
    let players = vec![PlayerSetup {
        player_slot: 0,
        loadout_slug: "hundred".to_string(),
    }];
    let world = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1).expect("100 units load");

    let hall = world
        .map
        .structures()
        .values()
        .next()
        .expect("one town hall");
    let x0 = hall.top_left.0 as i32;
    let y0 = hall.top_left.1 as i32;
    let x1 = x0 + i32::from(hall.width) - 1;
    let y1 = y0 + i32::from(hall.height) - 1;
    let mut by_distance = std::collections::BTreeMap::new();
    for entity in world.entities.values() {
        if world.map.structures().contains_key(&entity.id) {
            continue;
        }
        let x = i32::try_from(entity.position.x.saturating_to_u32()).unwrap_or(i32::MAX);
        let y = i32::try_from(entity.position.y.saturating_to_u32()).unwrap_or(i32::MAX);
        let distance = (x0 - x).max(x - x1).max(y0 - y).max(y - y1);
        *by_distance.entry(distance).or_insert(0u32) += 1;
    }
    let units: u32 = by_distance.values().sum();
    assert_eq!(units, 100);
    let inner: u32 = (1..=3).filter_map(|d| by_distance.get(&d)).sum();
    assert_eq!(inner, 96, "rings 1 to 3 hold 96 units: {by_distance:?}");
    assert_eq!(
        by_distance.get(&4),
        Some(&4),
        "four units on ring 4: {by_distance:?}"
    );
}

#[test]
fn error_ron_syntax() {
    let raw_invalid_ron = "( loadouts: [ broken ron syntax ... ";
    let res = StartLoadoutCatalog::from_ron_str(raw_invalid_ron);
    assert!(
        matches!(res, Err(ScenarioError::Ron(_))),
        "expected Ron error"
    );
}

#[test]
fn error_io_on_missing_file() {
    let missing_path = PathBuf::from("assets/catalog/non_existent_loadouts_file_12345.ron");
    let res = StartLoadoutCatalog::load(&missing_path);
    assert!(
        matches!(res, Err(ScenarioError::Io(ref err)) if err.kind() == std::io::ErrorKind::NotFound),
        "expected NotFound Io error"
    );
}

#[test]
fn real_loadout_file_resolves() {
    let loadouts_path = resolve_path("../../assets/catalog/start_loadouts.ron");
    let loadout_catalog =
        StartLoadoutCatalog::load(&loadouts_path).expect("start_loadouts.ron must be valid");

    assert_ne!(loadout_catalog.loadouts.len(), 0);

    let unit_catalog = sim_fixtures::shipped_catalogs().units;

    for loadout in &loadout_catalog.loadouts {
        // Town hall slug must resolve in the unit catalog.
        let th_arch = unit_catalog
            .get_by_slug(&loadout.town_hall)
            .expect("town hall slug must resolve in catalog");
        assert!(
            matches!(th_arch.shape, ShapeKind::BuildingDome { .. }),
            "town hall '{}' must have BuildingDome shape",
            loadout.town_hall
        );

        // Every starting unit slug must resolve in the unit catalog.
        for unit_entry in &loadout.units {
            assert!(
                unit_entry.count > 0,
                "unit count for '{}' must be positive",
                unit_entry.slug
            );
            assert!(
                unit_catalog.get_by_slug(&unit_entry.slug).is_some(),
                "unit slug '{}' must resolve in catalog",
                unit_entry.slug
            );
        }
    }
}

#[test]
fn ring_perimeter_order_and_len() {
    let x0 = 5;
    let x1 = 11;
    let y0 = 5;
    let y1 = 11;

    let cells: Vec<(i32, i32)> = ring_perimeter(x0, x1, y0, y1).collect();

    // Exactly 2 * (x1 - x0 + y1 - y0) = 2 * (6 + 6) = 24
    assert_eq!(cells.len(), 24);

    // Order verification:
    // South edge: (5..=11, 5) -> 7 cells
    for (i, x) in (x0..=x1).enumerate() {
        assert_eq!(cells[i], (x, y0));
    }
    // East edge: (11, 6..=11) -> 6 cells
    for (i, y) in ((y0 + 1)..=y1).enumerate() {
        assert_eq!(cells[7 + i], (x1, y));
    }
    // North edge: (10 down to 5, 11) -> 6 cells
    for (i, x) in (x0..x1).rev().enumerate() {
        assert_eq!(cells[13 + i], (x, y1));
    }
    // West edge: (5, 10 down to 6) -> 5 cells
    for (i, y) in ((y0 + 1)..y1).rev().enumerate() {
        assert_eq!(cells[19 + i], (x0, y));
    }

    // All coordinates must be unique
    let mut unique = std::collections::BTreeSet::new();
    for c in &cells {
        assert!(unique.insert(*c), "duplicate coordinate in ring: {c:?}");
    }
    assert_eq!(unique.len(), 24);

    // Minimal 1x1 perimeter test (surrounding a single cell at (1, 1))
    let mini_cells: Vec<(i32, i32)> = ring_perimeter(0, 2, 0, 2).collect();
    assert_eq!(mini_cells.len(), 8);
}

#[test]
fn units_never_spawn_on_other_cliff_level() {
    let mut doc = base_valid_doc();

    // Set the upper area (y >= 4) to CliffLevel(1).
    // The southern row band (y < 4) remains CliffLevel(0).
    // Start 0 at (4, 4) with footprint (5, 5) is at CliffLevel(1),
    // and its south edge at distance 1 is at y = 3 (CliffLevel(0)).
    for y in 4u32..32 {
        for x in 0u32..32 {
            let idx = (y * 32 + x) as usize;
            doc.cells[idx].level = CliffLevel(1);
        }
    }

    let report = validate_map(&doc);
    assert!(
        report.is_playable(),
        "modified cliff map must be playable: {:?}",
        report.errors
    );

    let loadouts_path = resolve_path("../../assets/catalog/start_loadouts.ron");
    let loadouts =
        StartLoadoutCatalog::load(&loadouts_path).expect("failed to load start loadouts");

    let players = vec![
        PlayerSetup {
            player_slot: 0,
            loadout_slug: "standard_automaton".to_string(),
        },
        PlayerSetup {
            player_slot: 1,
            loadout_slug: "standard_automaton".to_string(),
        },
    ];

    let world = sim_fixtures::scenario_world(&doc, &loadouts, &players, 123)
        .expect("build_world must succeed");

    let p0_units: Vec<_> = world
        .entities
        .values()
        .filter(|e| {
            e.owner == PlayerId(0)
                && !matches!(
                    world.catalog.get(e.unit_type_id).unwrap().shape,
                    ShapeKind::BuildingDome { .. }
                )
        })
        .collect();

    assert_eq!(p0_units.len(), 6, "all 6 welder drones must be spawned");

    for u in &p0_units {
        let ux = u.position.x.0.to_num::<u32>();
        let uy = u.position.y.0.to_num::<u32>();
        let cell = world.map.cell(ux, uy).expect("unit cell in bounds");
        assert_eq!(
            cell.cliff_level,
            CliffLevel(1),
            "unit at ({ux}, {uy}) spawned on level {:?}, expected level 1",
            cell.cliff_level
        );
        // Explicitly assert that no units spawned on the lower cliff (y < 4)
        assert!(
            uy >= 4,
            "unit spawned at y = {uy} which is on the lower cliff"
        );
    }
}

fn assets_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

#[test]
fn the_skirmish_scenario_is_a_playable_start_from_real_files() {
    let world = load_scenario_world(&assets_root(), Path::new("scenarios/skirmish.ron"))
        .expect("shipped skirmish scenario builds");
    assert_eq!(world.current_tick, 0);
    assert_eq!(world.match_state.participants.count_ones(), 2);
    for slot in [0_u8, 1] {
        let owned: Vec<_> = world
            .entities
            .values()
            .filter(|e| e.owner == PlayerId(slot))
            .collect();
        let archetypes: Vec<_> = owned
            .iter()
            .map(|e| world.catalog.get(e.unit_type_id).expect("shipped identity"))
            .collect();
        assert_eq!(
            archetypes.iter().filter(|a| a.is_resource_dropoff).count(),
            1,
            "one depot"
        );
        assert_eq!(
            archetypes
                .iter()
                .filter(|a| a.capabilities.harvester.is_some() && a.capabilities.can_construct())
                .count(),
            6,
            "six workers who can also build"
        );
        let player =
            PlayerSlot::new(slot).expect("invariant: scenario start slots are player slots");
        let bank = world.player_resources[player];
        assert_eq!((bank.minerals, bank.gas), (50, 0));
        assert_eq!(
            (bank.supply_used, bank.supply_max),
            (sim_types::Supply::whole(6), sim_types::Supply::whole(15))
        );

        let home = owned
            .iter()
            .find(|e| e.is_immobile)
            .expect("depot")
            .position;
        let nearby = |kind| {
            world
                .map
                .resources()
                .iter()
                .filter(|n| n.kind == kind && n.pos.distance(home) < SimScalar::from_num(12))
                .count()
        };
        assert_eq!(nearby(ResourceKind::Mineral), 8);
        assert_eq!(nearby(ResourceKind::Gas), 2);
    }
    assert_eq!(world.diagnostics(), []);
}

#[test]
fn a_loadout_without_a_bank_keeps_the_default() {
    let loadouts = StartLoadoutCatalog::load(assets_root().join("catalog/start_loadouts.ron"))
        .expect("shipped loadouts");
    assert_eq!(
        loadouts
            .get("battle_automaton")
            .expect("shipped loadout")
            .starting_resources,
        None
    );
}

#[test]
fn an_unknown_scenario_version_is_refused() {
    let text = r#"(format_version: 2, map: "m", seed: 1, players: [])"#;
    assert!(matches!(
        ScenarioManifest::from_ron_str(text),
        Err(ScenarioError::UnsupportedVersion(2))
    ));
}

#[test]
fn a_missing_scenario_file_is_a_typed_failure() {
    assert!(matches!(
        load_scenario_world(&assets_root(), Path::new("scenarios/absent.ron")),
        Err(ScenarioError::Io(_))
    ));
}

/// D-12 (Phase 9 WP12): the map editor's default loadout is data, so the catalog must name
/// exactly one; none or several is a typed load error, not a silent first-entry fallback.
#[test]
fn start_loadouts_mark_exactly_one_editor_default() {
    let shipped = std::fs::read_to_string(resolve_path("../../assets/catalog/start_loadouts.ron"))
        .expect("shipped loadouts");
    let catalog = StartLoadoutCatalog::from_ron_str(&shipped).expect("shipped loadouts parse");
    let default = catalog.editor_default().expect("one editor default");
    assert!(default.editor_default);
    assert_eq!(
        catalog.loadouts.iter().filter(|l| l.editor_default).count(),
        1
    );

    let flag = "editor_default: true,";
    assert_eq!(
        shipped.matches(flag).count(),
        1,
        "the flag is authored once"
    );
    let none = shipped.replace(flag, "");
    assert!(matches!(
        StartLoadoutCatalog::from_ron_str(&none),
        Err(ScenarioError::EditorDefaultLoadout { count: 0 })
    ));
    let every = none.replace("display_name:", &format!("{flag} display_name:"));
    let count = catalog.loadouts.len();
    assert!(count > 1, "the shipped catalog has several loadouts");
    assert!(matches!(
        StartLoadoutCatalog::from_ron_str(&every),
        Err(ScenarioError::EditorDefaultLoadout { count: found }) if found == count
    ));

    let mut edited = catalog.clone();
    edited
        .loadouts
        .iter_mut()
        .for_each(|l| l.editor_default = false);
    assert!(matches!(
        edited.editor_default(),
        Err(ScenarioError::EditorDefaultLoadout { count: 0 })
    ));
}

/// Plan 2026-11-09-sc2-pathfinding WP1 and Amendment 5: the showcase battle starts with every
/// mobile armed unit attack-moving to the centre-facing corner of the other base's ring, the start
/// the client gives it, and the two targets are images of each other under the map's point
/// symmetry about its centre.
#[test]
fn the_showcase_battle_starts_with_its_initial_orders() {
    let scenario = Path::new("scenarios/showcase.ron");
    let manifest = ScenarioManifest::from_ron_str(
        &std::fs::read_to_string(assets_root().join(scenario)).expect("shipped showcase"),
    )
    .expect("showcase parses");
    assert_eq!(manifest.initial_orders.len(), 2);
    let world = load_scenario_battle(&assets_root(), scenario).expect("showcase battle starts");
    let document = MapFile::load(&assets_root().join(&manifest.map))
        .expect("showcase map")
        .decode()
        .expect("showcase map decodes");
    let size = (document.width, document.height);
    let mut targets = std::collections::BTreeMap::new();
    for order in &manifest.initial_orders {
        let (player_slot, cell) = match *order {
            InitialOrder::AttackMoveToCell { player_slot, cell } => Some((player_slot, cell)),
            InitialOrder::AttackMoveToStart { .. } | InitialOrder::EnterModes { .. } => None,
        }
        .expect("the showcase names its targets by cell");
        targets.insert(
            PlayerId(player_slot),
            SimVec2::new(
                SimScalar::from_num(cell.0) + SimScalar::HALF,
                SimScalar::from_num(cell.1) + SimScalar::HALF,
            ),
        );
    }
    let (first, second) = (targets[&PlayerId(0)], targets[&PlayerId(1)]);
    assert_eq!(
        (first.x + second.x, first.y + second.y),
        (SimScalar::from_num(size.0), SimScalar::from_num(size.1)),
        "the targets mirror each other about the map's centre"
    );
    let mut ordered = [0_usize; 2];
    for entity in world.entities.values() {
        let archetype = world.catalog.get(entity.unit_type_id).expect("shipped");
        let armed = archetype.ground_weapon.is_some()
            || archetype.air_weapon.is_some()
            || archetype.weapon.is_some();
        let combatant = !entity.is_immobile && archetype.capabilities.harvester.is_none() && armed;
        let expected = combatant.then(|| UnitOrder::AttackMove {
            target: targets[&entity.owner],
        });
        assert_eq!(entity.order_queue.front().cloned(), expected);
        ordered[usize::from(entity.owner.0)] += usize::from(combatant);
    }
    assert!(ordered.iter().all(|&count| count > 0), "{ordered:?}");
    assert_eq!(world.last_checksum(), world.compute_checksum());
}

/// An order for a player without combatants, or for a base that is not in the match, is a typed
/// failure, never a silent start without orders.
#[test]
fn initial_orders_without_a_target_or_combatants_are_refused() {
    let scenario = Path::new("scenarios/skirmish.ron");
    let manifest = ScenarioManifest::from_ron_str(
        &std::fs::read_to_string(assets_root().join(scenario)).expect("shipped skirmish"),
    )
    .expect("skirmish parses");
    let document = MapFile::load(&assets_root().join(&manifest.map))
        .expect("skirmish map")
        .decode()
        .expect("skirmish map decodes");
    let mut world = load_scenario_world(&assets_root(), scenario).expect("skirmish builds");
    let order = |player_slot, target_player_slot| InitialOrder::AttackMoveToStart {
        player_slot,
        target_player_slot,
    };
    assert!(matches!(
        apply_initial_orders(&mut world, &document, &manifest.players, &[order(0, 7)]),
        Err(ScenarioError::NoStartApproach { slot: 7 })
    ));
    // The skirmish fields only workers, which harvest, so no unit is a combatant.
    assert!(matches!(
        apply_initial_orders(&mut world, &document, &manifest.players, &[order(0, 1)]),
        Err(ScenarioError::NoCombatants { slot: 0 })
    ));
}

/// A cell order whose cell is off the map, not free ground, or cut by a diagonal cliff (whose centre
/// lies on the cut's foot; plan `2026-12-02-diagonal-cliff-walkability` D-6 item 4) is refused with
/// the order's slot and cell; a standable cell is accepted up to the combatant check.
#[test]
fn cell_orders_refuse_cells_where_no_ground_unit_can_stand() {
    let scenario = Path::new("scenarios/skirmish.ron");
    let manifest = ScenarioManifest::from_ron_str(
        &std::fs::read_to_string(assets_root().join(scenario)).expect("shipped skirmish"),
    )
    .expect("skirmish parses");
    let document = MapFile::load(&assets_root().join(&manifest.map))
        .expect("skirmish map")
        .decode()
        .expect("skirmish map decodes");
    let mut world = load_scenario_world(&assets_root(), scenario).expect("skirmish builds");
    let order = |cell| InitialOrder::AttackMoveToCell {
        player_slot: 0,
        cell,
    };
    let off_map = (document.width, 0);
    assert!(matches!(
        apply_initial_orders(&mut world, &document, &manifest.players, &[order(off_map)]),
        Err(ScenarioError::OrderCellNotStandable { slot: 0, cell }) if cell == off_map
    ));
    let cells: Vec<(u32, u32)> = (0..document.height)
        .flat_map(|y| (0..document.width).map(move |x| (x, y)))
        .collect();
    let flags = |(x, y): (u32, u32)| world.map.cell(x, y).expect("on the map").flags;
    let blocked = *cells
        .iter()
        .find(|&&cell| !flags(cell).contains(CellFlags::GROUND_PATHABLE))
        .expect("the skirmish map has unpathable cells");
    let structure = *cells
        .iter()
        .find(|&&cell| flags(cell).contains(CellFlags::OCCUPIED_BY_STRUCTURE))
        .expect("the town halls cover cells");
    let cut = *cells
        .iter()
        .find(|&&(x, y)| world.map.diagonal_cut(x, y).is_some())
        .expect("the skirmish map has diagonal cuts");
    let free = *cells
        .iter()
        .find(|&&cell| {
            flags(cell).contains(CellFlags::GROUND_PATHABLE)
                && !flags(cell)
                    .intersects(CellFlags::OCCUPIED_BY_STRUCTURE | CellFlags::UNPASSABLE_CLIFF)
                && world.map.diagonal_cut(cell.0, cell.1).is_none()
        })
        .expect("the skirmish map has free ground");
    for refused in [blocked, structure, cut] {
        assert!(matches!(
            apply_initial_orders(&mut world, &document, &manifest.players, &[order(refused)]),
            Err(ScenarioError::OrderCellNotStandable { slot: 0, cell }) if cell == refused
        ));
    }
    // The skirmish fields only workers, so a standable cell reaches the combatant check.
    assert!(matches!(
        apply_initial_orders(&mut world, &document, &manifest.players, &[order(free)]),
        Err(ScenarioError::NoCombatants { slot: 0 })
    ));
}

/// The battle of the showcase's effects take (plan `2026-11-09-effect-visualization`, WP14 and
/// Amendment 31), played headless from the shipped files. Player 0's `EnterModes` settles every
/// unit with a mode switch in its mode before the raiders' first shot; every such archetype then
/// fires its mode's splash; the raiders fire a splash of their own default stance; units die on
/// both sides. The take's `effects` scenes rely on each of these beats.
#[test]
fn the_showcase_effects_battle_anchors_burrows_and_fights() {
    use sim_types::snapshot::CombatEventVisual;
    use std::collections::{BTreeMap, BTreeSet};
    let scenario = Path::new("scenarios/showcase_effects.ron");
    let mut world = load_scenario_battle(&assets_root(), scenario).expect("effects scenario");
    let switching: Vec<_> = world
        .entities
        .values()
        .filter(|entity| entity.owner == PlayerId(0) && toggles(&world, entity.unit_type_id))
        .map(|entity| (entity.id, entity.unit_type_id))
        .collect();
    assert!(!switching.is_empty(), "the siege line has mode switches");
    let mut settled: BTreeMap<sim_types::EntityId, u32> = BTreeMap::new();
    let mut first_shot = None;
    let mut splashes: BTreeSet<(u8, sim_types::UnitTypeId, Option<u8>)> = BTreeSet::new();
    let mut deaths = [0_u32; 2];
    for _ in 0..1_200 {
        let snapshot = world.step(&empty_bundle(world.current_tick));
        let tick = world.current_tick;
        for (id, _) in &switching {
            if let Some(entity) = world.entities.get(id) {
                if entity.active_mode.is_some() && entity.channeling_remaining_ticks == 0 {
                    settled.entry(*id).or_insert(tick);
                }
            }
        }
        for event in &snapshot.combat_events {
            match event {
                CombatEventVisual::SplashVisual { source, owner, .. } => {
                    splashes.insert((owner.0, source.unit_type, source.weapon.mode));
                }
                CombatEventVisual::BubbleShatter { owner, .. } => {
                    if let Some(count) = deaths.get_mut(usize::from(owner.0)) {
                        *count += 1;
                    }
                }
                CombatEventVisual::HitscanTracer { .. }
                | CombatEventVisual::ProjectileVisual { .. }
                | CombatEventVisual::BeamVisual { .. }
                | CombatEventVisual::MeleeSlashVisual { .. } => {
                    first_shot.get_or_insert(tick);
                }
                CombatEventVisual::SpellImpact { .. } | CombatEventVisual::Teleport { .. } => {}
            }
        }
    }
    let first_shot = first_shot.expect("the raiders reach the siege line");
    for (id, _) in &switching {
        let at = settled.get(id).copied();
        assert!(
            at.is_some_and(|tick| tick < first_shot),
            "{id:?} settled at {at:?}, the first shot was at tick {first_shot}"
        );
    }
    for (_, unit_type) in &switching {
        assert!(
            splashes
                .iter()
                .any(|&(owner, source, mode)| owner == 0 && source == *unit_type && mode.is_some()),
            "{unit_type:?} fires no splash of its mode: {splashes:?}"
        );
    }
    assert!(
        splashes
            .iter()
            .any(|&(owner, _, mode)| owner == 1 && mode.is_none()),
        "the raiders fire no splash: {splashes:?}"
    );
    assert!(deaths.iter().all(|&count| count > 0), "deaths {deaths:?}");
}

/// Whether `unit_type` has a mode-switch ability.
fn toggles(world: &sim_core::SimWorld, unit_type: sim_types::UnitTypeId) -> bool {
    world.catalog.get(unit_type).is_ok_and(|archetype| {
        archetype.abilities.iter().any(|ability| {
            matches!(
                ability.target_kind,
                sim_types::AbilityTargetKind::ToggleMode
            )
        })
    })
}

/// `EnterModes` queues the mode switch behind the orders a unit already has, gives it at once to
/// a unit without orders, and tells no other unit anything; a player with no mode switch is a
/// typed failure.
#[test]
fn enter_modes_queues_behind_earlier_orders() {
    let scenario = Path::new("scenarios/showcase_effects.ron");
    let manifest = ScenarioManifest::from_ron_str(
        &std::fs::read_to_string(assets_root().join(scenario)).expect("shipped scenario"),
    )
    .expect("scenario parses");
    let document = MapFile::load(&assets_root().join(&manifest.map))
        .expect("map")
        .decode()
        .expect("map decodes");
    let mut world = load_scenario_world(&assets_root(), scenario).expect("world builds");
    // Every shipped mode unit has an A command (the burrowing one authors Attack, plan
    // `2026-11-24-attack-orders` D-1), so an attack-move takes them all along. To keep a unit
    // that gets its switch at once, the units unarmed in their default stance are authored here
    // without one, as a run-time catalog edit may.
    let unarmed_moded: Vec<_> = world
        .catalog
        .archetypes()
        .filter(|arch| !arch.modes.is_empty() && !arch.stance_armed(None))
        .map(|arch| arch.unit_type_id)
        .collect();
    assert!(!unarmed_moded.is_empty(), "a mode unit unarmed by default");
    for kind in unarmed_moded {
        let arch = world.catalog.get_mut(kind).expect("shipped");
        arch.default_stance_orders = Some(sim_types::StanceOrders {
            attack: sim_types::AttackCommand::None,
            ..arch.stance_orders(None)
        });
    }
    apply_initial_orders(
        &mut world,
        &document,
        &manifest.players,
        &[
            InitialOrder::AttackMoveToCell {
                player_slot: 0,
                cell: (11, 11),
            },
            InitialOrder::EnterModes { player_slot: 0 },
        ],
    )
    .expect("orders apply");
    let (mut queued, mut at_once) = (0, 0);
    for entity in world
        .entities
        .values()
        .filter(|entity| entity.owner == PlayerId(0))
    {
        let archetype = world.catalog.get(entity.unit_type_id).expect("shipped");
        let queue: Vec<_> = entity.order_queue.iter().cloned().collect();
        let Some(index) = archetype.abilities.iter().position(|ability| {
            matches!(
                ability.target_kind,
                sim_types::AbilityTargetKind::ToggleMode
            )
        }) else {
            assert!(
                !queue
                    .iter()
                    .any(|order| matches!(order, UnitOrder::SwitchMode { .. })),
                "a unit without a mode switch is not told to switch: {queue:?}"
            );
            continue;
        };
        let cast = UnitOrder::SwitchMode {
            ability_index: u8::try_from(index).expect("small index"),
            direction: sim_types::ModeDirection::Enter,
            target: None,
        };
        if let [UnitOrder::AttackMove { .. }, last] = queue.as_slice() {
            assert_eq!(last, &cast);
            queued += 1;
        } else {
            assert_eq!(queue.as_slice(), std::slice::from_ref(&cast));
            at_once += 1;
        }
    }
    // The anchoring units have an A command and walk first; the burrowing ones, without one
    // here, take no attack-move and switch at once.
    assert!(
        queued > 0 && at_once > 0,
        "queued {queued}, at once {at_once}"
    );
    // The skirmish fields only workers, none of which switches modes.
    let skirmish = Path::new("scenarios/skirmish.ron");
    let skirmish_manifest = ScenarioManifest::from_ron_str(
        &std::fs::read_to_string(assets_root().join(skirmish)).expect("shipped skirmish"),
    )
    .expect("skirmish parses");
    let skirmish_document = MapFile::load(&assets_root().join(&skirmish_manifest.map))
        .expect("skirmish map")
        .decode()
        .expect("skirmish map decodes");
    let mut workers = load_scenario_world(&assets_root(), skirmish).expect("skirmish builds");
    assert!(matches!(
        apply_initial_orders(
            &mut workers,
            &skirmish_document,
            &skirmish_manifest.players,
            &[InitialOrder::EnterModes { player_slot: 1 }],
        ),
        Err(ScenarioError::NoModeSwitches { slot: 1 })
    ));
}

/// Every shipped map document under `assets/maps/`, with its file name.
fn shipped_maps() -> Vec<(String, MapDocument)> {
    let mut maps: Vec<(String, MapDocument)> = std::fs::read_dir(resolve_path("../../assets/maps"))
        .expect("the maps directory")
        .map(|entry| entry.expect("a map entry").path())
        .filter(|path| path.to_string_lossy().ends_with(".scmap.ron"))
        .map(|path| {
            let doc = MapFile::load(&path)
                .expect("a shipped map loads")
                .decode()
                .expect("a shipped map decodes");
            (path.display().to_string(), doc)
        })
        .collect();
    maps.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(maps.len(), 4, "every shipped map");
    maps
}

/// The part of `assets/maps/skirmish.ron` that says on which maps no skirmish is offered.
#[derive(serde::Deserialize)]
struct SkirmishOffer {
    not_offered: Vec<String>,
}

/// The shipped maps two people can pick in the setup screens, with their file names.
fn offered_maps() -> Vec<(String, MapDocument)> {
    let file = resolve_path("../../assets/maps/skirmish.ron");
    let text = std::fs::read_to_string(file).expect("the offer reads");
    let offer: SkirmishOffer = ron::from_str(&text).expect("the offer parses");
    let mut maps = shipped_maps();
    maps.retain(|(name, _)| {
        !offer
            .not_offered
            .iter()
            // By path components: Windows lists the directory with backslashes.
            .any(|left_out| Path::new(name).ends_with(left_out))
    });
    assert!(maps.len() >= 2, "a choice of maps");
    maps
}

/// Every start of a shipped map has the same number of mineral nodes beside its hall, and the
/// farthest of them about as far away as another player's: `default_arena` once gave the player a line
/// 16 cells away and the opponent one 7 cells away, which halved the player's income.
#[test]
fn every_shipped_start_mines_as_near_as_the_others() {
    const BESIDE_THE_HALL: f64 = 10.0;
    for (name, doc) in shipped_maps() {
        let lines: Vec<(usize, f64)> = doc
            .start_locations
            .iter()
            .map(|start| {
                let hall = |cell: u32, side: u8| f64::from(cell) + f64::from(side) / 2.0;
                let (x, y) = (
                    hall(start.cell.0, start.footprint.0),
                    hall(start.cell.1, start.footprint.1),
                );
                // A mineral node is two cells wide and named by its west one.
                let near: Vec<f64> = doc
                    .resources
                    .iter()
                    .filter(|node| node.kind == ResourceKind::Mineral)
                    .map(|node| {
                        (f64::from(node.cell.0) + 1.0 - x).hypot(f64::from(node.cell.1) + 0.5 - y)
                    })
                    .filter(|distance| *distance < BESIDE_THE_HALL)
                    .collect();
                let farthest = near.iter().copied().fold(0.0, f64::max);
                (near.len(), farthest)
            })
            .collect();
        for &(count, distance) in &lines {
            assert_eq!(count, lines[0].0, "{name}: {lines:?}");
            assert!(count >= 8, "{name}: {lines:?}");
            assert!((distance - lines[0].1).abs() < 2.0, "{name}: {lines:?}");
        }
    }
}

/// Plan `2026-11-19-footprint-flags` WP4 (guard, D-7): start town halls are placed without the
/// flag check, so every shipped map keeps each start's town hall cells (every town hall
/// analogue, centred in the start footprint as scenario setup places it) out of every resource
/// node's ring, read from the shipped `placement_rules.ron`.
#[test]
fn every_shipped_start_clears_every_resource_reach() {
    let catalogs = sim_fixtures::shipped_catalogs();
    let rules = catalogs.units.placement_rules();
    // The authored halls: a derived faction's are their sources' (`coven_catalog_tests.rs`).
    let halls: Vec<(u32, u32)> = catalogs
        .units
        .archetypes()
        .filter(|arch| !catalogs.units.factions().is_derived(arch.faction))
        .filter(|arch| {
            arch.placement_excludes
                .has(sim_types::PlacementFlag::NearResources)
        })
        .filter_map(|arch| match arch.shape {
            ShapeKind::BuildingDome {
                footprint_w,
                footprint_h,
                ..
            } => Some((u32::from(footprint_w), u32::from(footprint_h))),
            ShapeKind::UnitSphere => None,
        })
        .collect();
    assert_eq!(halls.len(), 7, "the seven town hall analogues");
    let mut checked = 0;
    for (name, doc) in shipped_maps() {
        for start in &doc.start_locations {
            for &(width, height) in &halls {
                let left = start.cell.0 + (u32::from(start.footprint.0) - width) / 2;
                let bottom = start.cell.1 + (u32::from(start.footprint.1) - height) / 2;
                for y in bottom..bottom + height {
                    for x in left..left + width {
                        for node in &doc.resources {
                            let reach = rules.reach(node.kind);
                            let dx = i64::from(x) - i64::from(node.cell.0);
                            let dy = i64::from(y) - i64::from(node.cell.1);
                            assert!(
                                !reach.is_some_and(|reach| reach.covers(dx, dy)),
                                "{name}: start {} hall cell ({x}, {y}) lies in the reach of the {:?} node at {:?}",
                                start.player_slot,
                                node.kind,
                                node.cell
                            );
                        }
                    }
                }
                checked += 1;
            }
        }
    }
    assert!(checked >= 6, "every start of every map was checked");
}

/// Plan `2026-11-19-footprint-flags` WP4: every gas node of every shipped map still takes each
/// extractor analogue centred on it, on a fresh world of that map.
#[test]
fn every_shipped_gas_node_takes_an_extractor() {
    let mut checked = 0;
    for (name, doc) in shipped_maps() {
        let map = doc.to_game_map().expect("a shipped map converts");
        let world = sim_fixtures::world(map, 1);
        let extractors: Vec<_> = world
            .catalog
            .archetypes()
            .filter(|arch| arch.capabilities.is_gas_extractor)
            .map(|arch| arch.unit_type_id)
            .collect();
        let factions = world.catalog.factions().factions().count();
        assert_eq!(
            extractors.len(),
            factions,
            "one extractor analogue per faction"
        );
        for node in doc
            .resources
            .iter()
            .filter(|node| node.kind == ResourceKind::Gas)
        {
            for &extractor in &extractors {
                assert_eq!(
                    world.preview_site(PlayerId(0), extractor, node.cell.0 - 1, node.cell.1 - 1),
                    Ok(()),
                    "{name}: gas node at {:?}",
                    node.cell
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0);
}

/// The cells a node takes on its map by the shipped resource footprints (plan
/// `2026-11-20-resource-footprints` D-1): `(left, bottom, width, height)`.
fn node_cells(
    footprints: &sim_map::ResourceFootprints,
    kind: ResourceKind,
    anchor: (u32, u32),
) -> (i64, i64, i64, i64) {
    let footprint = footprints
        .get(kind)
        .expect("every resource kind has a footprint");
    let (dx, dy, width, height) = footprint.cells;
    (
        i64::from(anchor.0) + i64::from(dx),
        i64::from(anchor.1) + i64::from(dy),
        i64::from(width),
        i64::from(height),
    )
}

/// Whether two cell rectangles `(left, bottom, width, height)` share a cell.
fn rectangles_meet(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Plan `2026-11-20-resource-footprints` WP3 (guard, D-4, D-10), checked by
/// `sim_map::validate_resource_footprints` from WP4: every node of every shipped map fits its
/// 5.0.14 footprint (in bounds, on open buildable ground of its anchor's level, overlapping no
/// other node and no start footprint, with a walkable cell beside it), and no start footprint
/// lies in a node's ring, all read from the shipped catalog.
#[test]
fn every_shipped_resource_footprint_fits() {
    let catalogs = sim_fixtures::shipped_catalogs();
    let rules = catalogs.units.placement_rules();
    let in_ring = |kind: ResourceKind, dx: i64, dy: i64| {
        rules.reach(kind).is_some_and(|reach| reach.covers(dx, dy))
    };
    let mut checked = 0;
    for (name, doc) in shipped_maps() {
        let errors =
            sim_map::validate_resource_footprints(&doc, rules.resource_footprints(), in_ring);
        assert_eq!(errors, Vec::new(), "{name}");
        checked += doc.resources.len();
    }
    assert!(checked >= 100, "every node of every map was checked");
}

/// Half a turn about its middle gives every offered map again, with the two players swapped.
#[test]
fn every_offered_map_is_the_same_from_both_starts() {
    for (name, doc) in offered_maps() {
        assert_is_its_own_turned_image(&name, &doc);
    }
}

fn assert_is_its_own_turned_image(name: &str, doc: &MapDocument) {
    let turned = |(x, y): (u32, u32), (width, height): (u32, u32)| {
        (doc.width - x - width, doc.height - y - height)
    };
    let opposite = |ramp: RampDir| match ramp {
        RampDir::North => RampDir::South,
        RampDir::South => RampDir::North,
        RampDir::East => RampDir::West,
        RampDir::West => RampDir::East,
        diagonal => diagonal,
    };
    for y in 0..doc.height {
        for x in 0..doc.width {
            let (tx, ty) = turned((x, y), (1, 1));
            let mut there = doc.cell(tx, ty).expect("on the map").clone();
            there.ramp = there.ramp.map(opposite);
            assert_eq!(doc.cell(x, y), Some(&there), "{name} ({x}, {y})");
        }
    }
    // Slot 1's nodes come in the order of slot 0's, so no list order favours a side.
    let (own, others) = doc.resources.split_at(doc.resources.len() / 2);
    assert_eq!(own.len(), others.len(), "{name}");
    for (one, other) in own.iter().zip(others) {
        let width = match one.kind {
            ResourceKind::Mineral => 2,
            ResourceKind::Gas => 1,
        };
        assert_eq!(
            (one.kind, one.amount, turned(one.cell, (width, 1))),
            (other.kind, other.amount, other.cell),
            "{name}"
        );
    }
    let starts: &[_; 2] = doc.start_locations[..].try_into().expect("two starts");
    let [one, other] = starts;
    assert_eq!((one.player_slot, other.player_slot), (0, 1), "{name}");
    assert_eq!(turned(one.cell, (5, 5)), other.cell, "{name}");
    let towers: &[_; 2] = doc.watchtowers[..].try_into().expect("two watchtowers");
    let [one, other] = towers;
    assert_eq!(turned(one.cell, (1, 1)), other.cell, "{name}");
}

/// There is a way between the two starts, and between the two natural expansions, there and
/// back, for the smallest and the largest ground body.
///
/// Until the mesh route search was removed this compared the mesh's route with its own image
/// under half a turn (an obstacle on the middle of the map has two equally long ways round it;
/// route finding takes the same one for both players, their armies then meet lopsided). No unit
/// walked that route any more; `route_fairness_tests.rs` asks the same of the route layer's
/// ways, by their lengths.
#[test]
fn the_starts_of_every_offered_map_reach_each_other() {
    /// The middle of slot 0's natural expansion on each map, in world units (`NATURAL` and the
    /// turned `SECOND` in the maps' scripts).
    const NATURALS: [(&str, (f64, f64)); 2] = [
        ("Sunken Quarry", (11.5, 46.5)),
        ("Twin Terraces", (10.5, 16.5)),
    ];
    for (name, doc) in offered_maps() {
        let (x, y) = doc.start_locations[0].cell;
        let start = (f64::from(x) + 2.5, f64::from(y) + 2.5);
        let (_, natural) = NATURALS
            .into_iter()
            .find(|(title, _)| *title == doc.metadata.title)
            .expect("a natural expansion in the list for every offered map");
        assert_ways_exist_both_ways(&name, &doc, &[start, natural]);
    }
}

/// A way from each of `places`, in world units, to its turned place and back, for the smallest
/// and the largest ground body.
fn assert_ways_exist_both_ways(name: &str, doc: &MapDocument, places: &[(f64, f64)]) {
    let map = doc.to_game_map().expect("the map converts");
    let mut world = sim_fixtures::world(map, 1);
    let radii: Vec<SimScalar> = world
        .catalog
        .archetypes()
        .filter(|arch| arch.shape.footprint().is_none())
        .filter(|arch| arch.default_locomotion.mover_type == sim_types::MoverType::Ground)
        .map(|arch| arch.collision_radius)
        .collect();
    let radii = [radii.iter().min(), radii.iter().max()].map(|radius| *radius.expect("units"));
    let size = SimVec2::new(
        SimScalar::from_num(doc.width),
        SimScalar::from_num(doc.height),
    );
    for &(x, y) in places {
        for radius in radii {
            let from = SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
            let request = PathRequest {
                start: from,
                goal: size - from,
                radius,
            };
            let back = PathRequest {
                start: request.goal,
                goal: request.start,
                radius,
            };
            for request in [request, back] {
                assert_eq!(
                    world.pathfinder.reaches(&world.map, &request.into()),
                    Ok(true),
                    "{name}: from {:?} at {radius:?}",
                    request.start
                );
            }
        }
    }
}

/// Every resource field of every offered map has a place for every town hall within reach of its
/// nodes, and the smallest and the largest ground body can walk from each such place to every
/// other.
#[test]
fn every_field_of_every_offered_map_takes_a_base_that_every_body_can_reach() {
    for (name, doc) in offered_maps() {
        assert_fields_take_bases(&name, &doc);
    }
}

fn assert_fields_take_bases(name: &str, doc: &MapDocument) {
    /// Eight mineral nodes and two gas nodes, one after the other in the file.
    const FIELD_NODES: usize = 10;
    let map = doc.to_game_map().expect("the map converts");
    let mut world = sim_fixtures::world(map, 1);
    let halls: Vec<_> = world
        .catalog
        .archetypes()
        .filter(|arch| arch.capabilities.is_resource_dropoff)
        .filter_map(|arch| Some((arch.unit_type_id, arch.shape.footprint()?)))
        .collect();
    let nodes: Vec<SimVec2> = world.map.resources().iter().map(|node| node.pos).collect();
    let mut places = Vec::new();
    for field in nodes.chunks(FIELD_NODES) {
        for &(hall, (width, height)) in &halls {
            let place = (0..doc.height)
                .flat_map(|y| (0..doc.width).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let centre = SimVec2::new(
                        SimScalar::from_num(x)
                            + SimScalar::from_num(width) / SimScalar::from_i32(2),
                        SimScalar::from_num(y)
                            + SimScalar::from_num(height) / SimScalar::from_i32(2),
                    );
                    ((x, y), centre)
                })
                .find(|&((x, y), centre)| {
                    field
                        .iter()
                        .all(|node| node.distance(centre) < SimScalar::from_i32(9))
                        && world.preview_site(PlayerId(0), hall, x, y).is_ok()
                });
            let (_, centre) = place.expect("a town hall fits beside every field");
            if !places.contains(&centre) {
                places.push(centre);
            }
        }
    }
    assert!(
        places.len() >= nodes.len() / FIELD_NODES,
        "a place a field, and a town hall to ask for"
    );
    let radii: Vec<SimScalar> = world
        .catalog
        .archetypes()
        .filter(|arch| arch.shape.footprint().is_none())
        .filter(|arch| arch.default_locomotion.mover_type == sim_types::MoverType::Ground)
        .map(|arch| arch.collision_radius)
        .collect();
    let (small, large) = (radii.iter().min().expect("units"), radii.iter().max());
    for radius in [*small, *large.expect("units")] {
        for &start in &places {
            for &goal in places.iter().filter(|goal| **goal != start) {
                let request = PathRequest {
                    start,
                    goal,
                    radius,
                };
                let way = world.pathfinder.reaches(&world.map, &request.into());
                assert_eq!(way, Ok(true), "{name}: {start:?} to {goal:?} at {radius:?}");
            }
        }
    }
}

/// The structures a golden replay fixture spawns before it starts.
#[derive(serde::Deserialize)]
struct FixtureStructures {
    structures: Vec<FixtureStructure>,
}

/// One spawned structure of a fixture.
#[derive(serde::Deserialize)]
struct FixtureStructure {
    slug: String,
    cell: (u32, u32),
}

/// Plan `2026-11-20-resource-footprints` WP3 (guard, T8, D-10): no structure the golden replays
/// spawn on `default_arena` stands on a node's cells. (Fixture structures are spawned without the
/// flag check; `golden_replay`'s hall at (6, 6) lies in the 8 × 7 ring of the field at (4, 3),
/// recorded in the WP3 commit.)
#[test]
fn no_golden_structure_stands_on_a_node() {
    let catalogs = sim_fixtures::shipped_catalogs();
    let rules = catalogs.units.placement_rules();
    let arena = MapFile::load(&resolve_path("../../assets/maps/default_arena.scmap.ron"))
        .expect("the arena loads")
        .decode()
        .expect("the arena decodes");
    let mut checked = 0;
    for fixture in ["golden_replay.ron", "golden_replay_orders.ron"] {
        let text = std::fs::read_to_string(resolve_path(&format!("tests/fixtures/{fixture}")))
            .expect("the fixture reads");
        let spawns: FixtureStructures = ron::from_str(&text).expect("the fixture parses");
        for spawn in spawns.structures {
            let arch = catalogs
                .units
                .archetypes()
                .find(|arch| arch.slug == spawn.slug)
                .expect("a fixture structure is in the catalog");
            let (width, height) = arch.shape.footprint().expect("a structure has a footprint");
            for y in spawn.cell.1..spawn.cell.1 + u32::from(height) {
                for x in spawn.cell.0..spawn.cell.0 + u32::from(width) {
                    for node in &arena.resources {
                        let rect = node_cells(rules.resource_footprints(), node.kind, node.cell);
                        assert!(
                            !rectangles_meet(rect, (i64::from(x), i64::from(y), 1, 1)),
                            "{fixture}: {} cell ({x}, {y}) on the node at {:?}",
                            spawn.slug,
                            node.cell
                        );
                    }
                }
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 2, "golden_replay's two halls");
}

/// B-390 (owner report 2026-12-16: the showcase's siege line started with its Siege Tank and
/// Lurker analogues overlapping): in every shipped scenario, no two mobile units of the same
/// movement layer start overlapping. Discs are the archetypes' collision radii; discs that only
/// touch are allowed. Read after the initial orders, at tick 0.
#[test]
fn no_two_units_of_any_shipped_scenario_start_overlapping() {
    let root = assets_root();
    let mut scenarios: Vec<PathBuf> = std::fs::read_dir(root.join("scenarios"))
        .expect("shipped scenarios directory")
        .map(|entry| entry.expect("scenario entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "ron"))
        .collect();
    scenarios.sort();
    assert!(!scenarios.is_empty(), "the game ships scenarios");
    for path in scenarios {
        let relative = path.strip_prefix(&root).expect("under the assets root");
        let world = load_scenario_battle(&root, relative).expect("every shipped scenario builds");
        let bodies: Vec<_> = world
            .entities
            .values()
            .filter_map(|entity| {
                let arch = world.catalog.get(entity.unit_type_id).ok()?;
                matches!(arch.shape, ShapeKind::UnitSphere).then(|| {
                    let layer = sim_core::movement::MovementLayer::from_mover(
                        entity.locomotion(arch).mover_type,
                    );
                    (
                        entity.id,
                        &arch.slug,
                        entity.position,
                        arch.collision_radius,
                        layer,
                    )
                })
            })
            .collect();
        assert!(!bodies.is_empty(), "{} fields units", relative.display());
        for (i, a) in bodies.iter().enumerate() {
            for b in bodies[i + 1..].iter().filter(|b| b.4 == a.4) {
                let reach = a.3 + b.3;
                assert!(
                    a.2.distance_sq(b.2) >= reach * reach,
                    "{}: {} {:?} at {:?} overlaps {} {:?} at {:?}",
                    relative.display(),
                    a.1,
                    a.0,
                    a.2,
                    b.1,
                    b.0,
                    b.2
                );
            }
        }
    }
}
