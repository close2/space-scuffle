//! No ground unit ends up, or stays, where no ground unit may stand, and one in such a place
//! never fails the tick.
//!
//! # Responsibility
//! - The walls the movement keeps units out of are those the map refuses them, for the outline of
//!   every shipped building and resource node, star-shaped ones included.
//! - A mining crew that stops all at once in the one spot it works from pushes itself apart, and
//!   nobody is pushed into the node, whichever side of it they stood on.
//! - A building placed on top of a crowd, a builder let out of a cancelled building over a gas
//!   node (`faction_construction_tests.rs` has that one), or any unit another phase leaves inside
//!   terrain is set on the nearest ground it fits on, reported as an outcome of the unit, and its
//!   order goes on.
//! - Where no such ground exists the unit stands, whatever it is ordered, until some opens.
//!
//! # How it fits
//! Worlds are shipped catalogs on flat maps, the clean-room movement being the shipped one; the
//! contact layer's own tests are `cleanroom_property_tests.rs`.
//!
//! # Invariants
//! - No test meets a diagnostic: `step` checks after every tick.

use sim_core::catalog::UnitArchetype;
use sim_core::movement::RouteOutcomeKind;
use sim_core::SimWorld;
use sim_map::fields::{FineLattice, WallMask};
use sim_map::{
    CellFlags, CliffLevel, GameMap, MapCell, PlacedFootprint, ResourceNode, StructureFootprint,
};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, ResourceKind, ShapeKind, SimScalar, SimVec2,
    Tick, TickBundle, UnitOrder, UnitTypeId,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ME: PlayerId = PlayerId(0);

/// The gas node's cell; its outline lies within the 3 x 3 cells round it.
const NODE: (u32, u32) = (16, 20);

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn world(nodes: Vec<ResourceNode>) -> TestResult<SimWorld> {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); 40 * 40];
    let map = GameMap::from_cells(40, 40, cells, nodes, Vec::new())?;
    Ok(sim_fixtures::try_world(map, 3)?)
}

/// A node of `kind`, gas at [`NODE`] and minerals well away from it.
fn node(kind: ResourceKind) -> ResourceNode {
    let cell = match kind {
        ResourceKind::Gas => NODE,
        ResourceKind::Mineral => (NODE.0 + 10, NODE.1),
    };
    ResourceNode {
        pos: at(f64::from(cell.0) + 0.5, f64::from(cell.1) + 0.5),
        kind,
        remaining: 5_000,
        cell,
        placed: None,
    }
}

fn find(world: &SimWorld, test: impl Fn(&UnitArchetype) -> bool) -> TestResult<UnitTypeId> {
    let found = world.catalog.archetypes().find(|a| test(a));
    Ok(found.ok_or("an archetype")?.unit_type_id)
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(world.current_tick);
    world.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    assert_eq!(world.diagnostics(), [], "{tick:?}");
}

fn order(entities: &[EntityId], order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: ME,
        entities: entities.to_vec(),
        order,
        queue: false,
    }
}

/// Every unit of `ids` that stands where no ground unit may.
fn misplaced(world: &SimWorld, ids: &[EntityId]) -> Vec<(EntityId, SimVec2)> {
    ids.iter()
        .filter_map(|id| Some((*id, world.entities.get(id)?.position)))
        .filter(|&(_, at)| !SimWorld::is_position_pathable(&world.map, at, at))
        .collect()
}

/// The units set elsewhere, and those left standing, on the last tick.
fn relocations(world: &SimWorld) -> (usize, usize) {
    let count = |test: fn(&RouteOutcomeKind) -> bool| {
        let outcomes = world.route_outcomes().iter();
        outcomes.filter(|o| test(&o.kind)).count()
    };
    (
        count(|kind| matches!(kind, RouteOutcomeKind::Relocated { .. })),
        count(|kind| matches!(kind, RouteOutcomeKind::Stranded)),
    )
}

/// Every lattice point of every shipped outline is a wall exactly where the outline holds it.
#[test]
fn the_wall_mask_holds_every_shipped_outline() -> TestResult {
    let shipped = sim_fixtures::shipped_catalogs().units;
    let mut outlines: Vec<PlacedFootprint> = shipped
        .archetypes()
        .filter_map(|a| match a.shape {
            ShapeKind::BuildingDome {
                footprint_w: width,
                footprint_h: height,
                shape,
            } => Some(StructureFootprint {
                width,
                height,
                shape,
            }),
            ShapeKind::UnitSphere => None,
        })
        .map(|footprint| PlacedFootprint::new((4, 4), footprint))
        .collect();
    let kinds = [ResourceKind::Gas, ResourceKind::Mineral];
    let nodes = world(kinds.map(node).to_vec())?;
    outlines.extend(
        nodes
            .map
            .resources()
            .iter()
            .filter_map(|n| Some(n.placed?.footprint)),
    );
    assert!(outlines.len() > 20, "{} outlines", outlines.len());
    let lattice = FineLattice::with_points(4 * 40 + 1, 4 * 40 + 1)?;
    for outline in outlines {
        let mut mask = WallMask::open(lattice);
        mask.stamp_footprint(&outline);
        for index in 0..u32::try_from(lattice.len())? {
            let at = lattice.position(index);
            assert_eq!(
                mask.is_wall(index),
                outline.segment_meets(at, at),
                "{at:?} {outline:?}"
            );
        }
    }
    Ok(())
}

/// Six workers in one spot, touching the gas node as its miners do, become bodies at once.
#[test]
fn a_crew_that_stops_in_one_spot_is_not_pushed_into_its_node() -> TestResult {
    // Along the south side from the corner to the middle, and the same along the west side.
    for step_along in 0..8 {
        for west in [false, true] {
            let along = 0.2 * f64::from(step_along);
            let spot = if west {
                at(14.68, 19.1 + along)
            } else {
                at(15.1 + along, 18.68)
            };
            let mut world = world(vec![node(ResourceKind::Gas)])?;
            let worker = find(&world, |a| a.capabilities.harvester.is_some())?;
            let mut crew = Vec::new();
            for i in 0..6 {
                let id = world.spawn_unit(worker, ME, at(5.0 + f64::from(i), 5.0))?;
                world.entities.get_mut(&id).ok_or("a worker")?.position = spot;
                crew.push(id);
            }
            for _ in 0..50 {
                step(&mut world, Vec::new());
                assert_eq!(misplaced(&world, &crew), [], "from {spot:?}");
                assert_eq!(relocations(&world), (0, 0), "from {spot:?}");
            }
        }
    }
    Ok(())
}

/// Nine units find themselves under a building: every one is outside it on the next tick, says so,
/// and walks on.
#[test]
fn units_under_a_new_building_are_set_beside_it() -> TestResult {
    let mut world = world(Vec::new())?;
    let soldier = find(&world, |a| {
        a.capabilities.harvester.is_none()
            && a.default_locomotion.mover_type == MoverType::Ground
            && a.default_locomotion.max_speed > SimScalar::ZERO
    })?;
    let hall = find(&world, |a| {
        a.is_resource_dropoff && a.requires_structures.is_empty()
    })?;
    let mut crowd = Vec::new();
    for i in 0..9 {
        crowd.push(world.spawn_unit(soldier, ME, at(5.0 + f64::from(i), 5.0))?);
    }
    world.spawn_structure(hall, ME, 20, 20)?;
    for (i, id) in (0..9).zip(&crowd) {
        let inside = at(21.0 + f64::from(i % 3), 21.0 + f64::from(i / 3));
        world.entities.get_mut(id).ok_or("a soldier")?.position = inside;
    }
    assert_eq!(misplaced(&world, &crowd).len(), 9, "all inside the hall");
    let away = UnitOrder::Move {
        target: at(8.0, 8.0),
    };
    step(&mut world, vec![order(&crowd, away)]);
    assert_eq!(relocations(&world), (9, 0));
    for _ in 0..400 {
        assert_eq!(misplaced(&world, &crowd), []);
        step(&mut world, Vec::new());
        assert_eq!(relocations(&world), (0, 0));
    }
    for id in &crowd {
        let end = world.entities.get(id).ok_or("a soldier")?.position;
        assert!(
            (end - at(8.0, 8.0)).length() < SimScalar::from_i32(4),
            "{end:?}"
        );
    }
    Ok(())
}

/// All ground closes round a unit under orders: it stands, once reported, and walks once it opens.
#[test]
fn a_unit_with_no_ground_to_go_to_stands_until_some_opens() -> TestResult {
    let mut world = world(Vec::new())?;
    let worker = find(&world, |a| a.capabilities.harvester.is_some())?;
    let id = world.spawn_unit(worker, ME, at(20.0, 20.0))?;
    let flags = |world: &mut SimWorld, flags: CellFlags| -> TestResult {
        for y in 0..40 {
            for x in 0..40 {
                world.map.cell_mut(x, y)?.flags = flags;
            }
        }
        Ok(())
    };
    let open = world.map.cell(20, 20)?.flags;
    let go = UnitOrder::Move {
        target: at(30.0, 20.0),
    };
    step(&mut world, vec![order(&[id], go)]);
    flags(&mut world, CellFlags::empty())?;
    let stood = world.entities.get(&id).ok_or("the worker")?.position;
    step(&mut world, Vec::new());
    assert_eq!(relocations(&world), (0, 1));
    for _ in 0..20 {
        step(&mut world, Vec::new());
        assert_eq!(relocations(&world), (0, 0), "reported once");
        let now = world.entities.get(&id).ok_or("the worker")?.position;
        assert_eq!(now, stood);
    }
    flags(&mut world, open)?;
    for _ in 0..200 {
        step(&mut world, Vec::new());
    }
    let end = world.entities.get(&id).ok_or("the worker")?.position;
    assert!((end - at(30.0, 20.0)).length() < SimScalar::ONE, "{end:?}");
    Ok(())
}
