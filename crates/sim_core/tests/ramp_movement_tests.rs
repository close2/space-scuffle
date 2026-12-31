//! Exercises real world movement over loaded ramp terrain and hostile side faces.
//! Catalog capabilities select mobile ground units; deterministic runs must reach
//! the opposite landing without steering or collision movement crossing a cliff.

use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, MapFile, RampDir};
use sim_types::{EntityId, MoverType, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn center(x: u32, y: u32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(x) + SimScalar::HALF,
        SimScalar::from_num(y) + SimScalar::HALF,
    )
}

#[test]
fn physical_motion_rejects_ramp_side_exits_and_intermediate_obstacles() -> TestResult {
    let mut map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(1)))?;
    for y in 5..8 {
        let ramp = map.cell_mut(7, y)?;
        ramp.ramp = Some(RampDir::North);
        ramp.flags = CellFlags::GROUND_PATHABLE | CellFlags::RAMP;
    }
    map.cell_mut(7, 8)?.cliff_level = CliffLevel(2);
    assert!(SimWorld::is_position_pathable(
        &map,
        center(7, 4),
        center(7, 8)
    ));
    assert!(SimWorld::is_position_pathable(
        &map,
        center(7, 8),
        center(7, 4)
    ));
    for level in 0..=3 {
        map.cell_mut(8, 6)?.cliff_level = CliffLevel(level);
        assert!(!SimWorld::is_position_pathable(
            &map,
            center(7, 6),
            center(8, 6)
        ));
        assert!(!SimWorld::is_position_pathable(
            &map,
            center(8, 6),
            center(7, 6)
        ));
    }
    map.place_structure(
        EntityId(1),
        (4, 2),
        sim_map::StructureFootprint::square(1, 1),
    )?;
    assert!(!SimWorld::is_position_pathable(
        &map,
        center(2, 2),
        center(6, 2)
    ));
    Ok(())
}

fn loaded_world() -> Result<(SimWorld, EntityId), Box<dyn std::error::Error>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/default_arena.scmap.ron");
    let map = MapFile::load(&path)?.decode()?.to_game_map()?;
    let mut world = sim_fixtures::world(map, 417);
    let archetype = world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == MoverType::Ground && !a.is_immobile_by_default()
        })
        .ok_or("catalog must supply a mobile ground archetype")?
        .unit_type_id;
    world.vision_aware_pathfinding = false;
    let id = world.spawn_unit(archetype, PlayerId(0), center(31, 28))?;
    world
        .entities
        .get_mut(&id)
        .ok_or("spawned entity must exist")?
        .issue_order(
            UnitOrder::Move {
                target: center(31, 37),
            },
            false,
        )?;
    Ok((world, id))
}

#[test]
fn real_move_orders_cross_loaded_ramps_deterministically() -> TestResult {
    let (mut first, id) = loaded_world()?;
    let (mut second, second_id) = loaded_world()?;
    assert_eq!(id, second_id);
    let mut previous = first.entities.get(&id).ok_or("entity missing")?.position;
    let mut crossed = false;
    for tick in 0..2048 {
        let bundle = TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        };
        first.step(&bundle);
        second.step(&bundle);
        assert_eq!(first.last_checksum(), second.last_checksum(), "tick {tick}");
        let position = first.entities.get(&id).ok_or("entity missing")?.position;
        assert!(SimWorld::is_position_pathable(
            &first.map, previous, position
        ));
        if position.y >= SimScalar::from_num(30) && position.y < SimScalar::from_num(34) {
            assert!(
                position.x >= SimScalar::from_num(30) && position.x < SimScalar::from_num(34),
                "unit crossed a forbidden side wall"
            );
        }
        crossed |= position.y >= SimScalar::from_num(34);
        previous = position;
    }
    assert!(crossed, "real movement must reach the upper landing");
    assert!(previous.distance(center(31, 37)) < SimScalar::ONE);
    Ok(())
}

/// Units walking over a ramp and flying past it are seen from the same cells again and again,
/// which the vision phase remembers instead of casting anew. A twin world whose map is touched
/// before every tick counts every source afresh, rays and all: both see the same every tick.
#[test]
fn remembered_sight_casts_equal_a_recount_every_tick() -> TestResult {
    let (mut remembering, id) = loaded_world()?;
    let (mut recounting, _) = loaded_world()?;
    let flyer = remembering
        .catalog
        .archetypes()
        .find(|a| a.default_locomotion.mover_type == MoverType::Air && !a.is_immobile_by_default())
        .ok_or("catalog must supply a mobile air archetype")?
        .unit_type_id;
    let walker = remembering.entities.get(&id).ok_or("entity missing")?;
    let walker = walker.unit_type_id;
    for world in [&mut remembering, &mut recounting] {
        for (kind, owner, from, to) in [
            (walker, PlayerId(0), center(32, 28), center(31, 37)),
            (walker, PlayerId(1), center(31, 38), center(31, 27)),
            (flyer, PlayerId(1), center(34, 38), center(30, 26)),
        ] {
            let unit = world.spawn_unit(kind, owner, from)?;
            let unit = world.entities.get_mut(&unit).ok_or("entity missing")?;
            unit.issue_order(UnitOrder::Move { target: to }, false)?;
        }
    }
    let mut seen_cells_changed = 0;
    let mut before = remembering.vision_maps[sim_types::PlayerSlot::ALL[0]].clone();
    for tick in 0..400 {
        let bundle = TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        };
        recounting.map.cell_mut(0, 0)?;
        remembering.step(&bundle);
        recounting.step(&bundle);
        assert_eq!(
            remembering.last_checksum(),
            recounting.last_checksum(),
            "tick {tick}"
        );
        for slot in sim_types::PlayerSlot::ALL {
            let (left, right) = (
                &remembering.vision_maps[slot],
                &recounting.vision_maps[slot],
            );
            assert_eq!(left.visible_counter(), right.visible_counter(), "{tick}");
            assert_eq!(left.detector_counter(), right.detector_counter(), "{tick}");
            assert_eq!(left.states(), right.states(), "tick {tick}");
        }
        let now = &remembering.vision_maps[sim_types::PlayerSlot::ALL[0]];
        if now.visible_counter() != before.visible_counter() {
            seen_cells_changed += 1;
            before = now.clone();
        }
    }
    assert!(
        seen_cells_changed >= 10,
        "the units moved from cell to cell"
    );
    Ok(())
}

#[test]
fn arrival_snaps_cannot_cross_a_ramp_side_wall() -> TestResult {
    let mut map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(1)))?;
    for y in 5..8 {
        let ramp = map.cell_mut(7, y)?;
        ramp.ramp = Some(RampDir::North);
        ramp.flags = CellFlags::GROUND_PATHABLE | CellFlags::RAMP;
    }
    map.cell_mut(7, 8)?.cliff_level = CliffLevel(2);
    // Isolate the side neighbor from every legal ramp entrance. The requested
    // target is physically close but belongs to a disconnected terrain surface.
    for y in 0..16 {
        for x in 0..16 {
            if x != 7 && (x, y) != (8, 6) {
                map.cell_mut(x, y)?.flags = CellFlags::UNPASSABLE_CLIFF;
            }
        }
    }
    let mut world = sim_fixtures::world(map, 418);
    world.vision_aware_pathfinding = false;
    let archetype = world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == MoverType::Ground && !a.is_immobile_by_default()
        })
        .ok_or("catalog must supply a mobile ground archetype")?;
    let unit_type = archetype.unit_type_id;
    let epsilon =
        archetype.default_locomotion.max_speed.min(SimScalar::ONE) / SimScalar::from_num(8);
    let start = SimVec2::new(
        SimScalar::from_num(8) - epsilon,
        SimScalar::from_num(6) + SimScalar::HALF,
    );
    let target = SimVec2::new(SimScalar::from_num(8) + epsilon, start.y);
    let id = world.spawn_unit(unit_type, PlayerId(0), start)?;
    world
        .entities
        .get_mut(&id)
        .ok_or("entity missing")?
        .issue_order(UnitOrder::Move { target }, false)?;
    for tick in 0..32 {
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        let position = world.entities.get(&id).ok_or("entity missing")?.position;
        assert!(
            position.x < SimScalar::from_num(8),
            "arrival snap crossed the ramp side"
        );
    }
    Ok(())
}
