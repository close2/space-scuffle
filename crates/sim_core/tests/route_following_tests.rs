//! Walking round a corner: units pass a corner directly, with their whole body clear of it, and
//! round a body parked on it.
//!
//! # Responsibility
//! A column of eight walks round a corner as directly as plan `2026-11-09-sc2-pathfinding` §3.6.1
//! measured (B-99); a unit whose corner has a body parked on it steers past the body on the outside
//! of the turn and keeps that side while it rounds it (D-9 A3, B-100); and a wide body keeps its
//! disc clear of the corner (B-102).
//!
//! # How it fits
//! Runs whole ticks through `SimWorld::step` with scratch archetypes written in this file, so a
//! rebalance of the shipped catalog cannot move these results. The trajectory metrics are those of
//! the route trace tool (`sim_fixtures::trace::route`).
//!
//! # Invariants
//! - Every test ends with no simulation diagnostic.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::uninlined_format_args,
    clippy::doc_markdown,
    clippy::too_many_lines
)]

use sim_core::catalog::UnitCatalog;
use sim_core::SimWorld;
use sim_fixtures::trace::route::{first_pass, RouteBox, RouteSample};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The scratch walker: radius 0.375, 0.126 world units per tick, instant acceleration.
const WALKER: &str = "route_walker";
/// The wide scratch walker: radius 0.5, otherwise the same as [`WALKER`].
const WIDE: &str = "route_wide";
const BLUE: PlayerId = PlayerId(0);

/// One unarmed scratch ground unit of `radius` in the catalog's RON form.
fn scratch_unit(slug: &str, id: u16, radius: f32) -> String {
    format!(
        r#"(
            slug: "{slug}",
            unit_type_id: {id},
            faction: "automaton_directorate",
            display_name: "{slug}",
            lore: "Scratch archetype of route_following_tests.rs.",
            sc2_analogue: "None",
            showcase_hero: false,
            showcase_order: None,
            shape: UnitSphere,
            silhouette: LightProngs,
            mover_type: Ground,
            attributes: (bits: 1),
            max_hp: 100.0,
            max_shields: 0.0,
            max_energy: 0.0,
            start_energy: 0.0,
            life_armor: 0.0,
            shield_armor: 0.0,
            hp_regen_per_tick: 0.0,
            shield_regen_per_tick: 0.0,
            energy_regen_per_tick: 0.0,
            max_speed: 0.126,
            acceleration: 1.0,
            deceleration: 1.0,
            turn_rate_deg_per_tick: 180.0,
            turn_before_move: false,
            collision_radius: {radius:.3},
            separation_radius: {radius:.3},
            push_priority: 10,
            sight_radius: 8.0,
            scan_range: 8.0,
            attack_target_priority: 20,
            primary_weapon: Either,
            acquire_tie_break: Closest,
            mineral_cost: 50,
            gas_cost: 0,
            supply_cost: 1,
            supply_provided: 0,
            cargo_size: 1,
            build_time_ticks: 100,
            weapon: None,
        )"#
    )
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn point(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

/// A 32×32 map whose south-west quadrant, cells x 0–15 and y 0–15, is solid: one convex corner
/// at (16, 16). The world holds the scratch walker.
fn corner_world() -> Result<SimWorld, Box<dyn Error>> {
    let mut map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..16 {
        for x in 0..16 {
            map.cell_mut(x, y)?.flags = CellFlags::empty();
        }
    }
    world_on(map)
}

fn world_on(map: GameMap) -> Result<SimWorld, Box<dyn Error>> {
    let mut world = sim_fixtures::world(map, 0x5c2_9a7);
    let units = format!(
        "(units: [{}, {}])",
        scratch_unit(WALKER, 1, 0.375),
        scratch_unit(WIDE, 2, 0.5)
    );
    world.catalog = UnitCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &units)?;
    Ok(world)
}

fn spawn(world: &mut SimWorld, position: SimVec2) -> Result<EntityId, Box<dyn Error>> {
    let kind = world.catalog.id_by_slug(WALKER).ok_or("walker")?;
    Ok(world.spawn_unit(kind, BLUE, position)?)
}

fn tick(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

fn order(world: &mut SimWorld, units: &[EntityId], order: UnitOrder) {
    tick(
        world,
        vec![PlayerCommand {
            player_id: BLUE,
            entities: units.to_vec(),
            order,
            queue: false,
        }],
    );
}

/// A column of eight, two cells apart from the wall, walking east and round the corner at
/// (16, 16) to a goal south-east of it.
const COLUMN_GOAL: (f64, f64) = (24.5, 6.5);

fn column(world: &mut SimWorld) -> Result<Vec<EntityId>, Box<dyn Error>> {
    (0..8)
        .map(|index| spawn(world, at(2.0 + 0.8 * f64::from(index), 19.5)))
        .collect()
}

/// The column rounds the corner as directly as plan §3.6.1 measured without the rewrite and the
/// empty-leg rule (worst 1.113 and 148°), with margin: every unit's walked/chord through the
/// corner box is at most 1.15 and its total turn at most 180°.
#[test]
fn a_column_rounds_a_shared_corner_directly() -> TestResult {
    let mut world = corner_world()?;
    let units = column(&mut world)?;
    order(
        &mut world,
        &units,
        UnitOrder::Move {
            target: at(COLUMN_GOAL.0, COLUMN_GOAL.1),
        },
    );
    let mut samples = Vec::new();
    for _ in 0..500 {
        tick(&mut world, Vec::new());
        for unit in &units {
            let entity = &world.entities[unit];
            samples.push(RouteSample {
                tick: world.current_tick,
                entity: unit.0,
                owner: 0,
                unit: WALKER.to_owned(),
                position: point(entity.position),
                first_waypoint: entity.current_funnel_waypoints.first().copied().map(point),
                route_len: entity.current_funnel_waypoints.len(),
            });
        }
    }
    let area = RouteBox {
        name: "corner".into(),
        min: (13.0, 12.0),
        max: (20.0, 20.0),
    };
    let mut report = Vec::new();
    for unit in &units {
        let pass = first_pass(&samples, unit.0, &area).ok_or("every unit passes the corner")?;
        let ratio = pass.ratio().ok_or("a pass has length")?;
        report.push((unit.0, ratio, pass.total_turn_degrees));
    }
    assert!(
        report
            .iter()
            .all(|&(_, ratio, turn)| ratio <= 1.15 && turn <= 180.0),
        "(unit, walked/chord, total turn): {report:?}"
    );
    assert_eq!(world.diagnostics(), []);
    Ok(())
}

/// The most ticks rounding a parked body may take: one second.
const ROUNDING_TICKS: u32 = 25;

/// A3: with a body held exactly on its corner, a unit rounds it on the outside of the turn within
/// one second of reaching it, turning at most 120° in all and never swinging back to the
/// other side.
#[test]
fn a_unit_rounds_a_body_parked_on_its_corner_on_the_outside() -> TestResult {
    let mut world = corner_world()?;
    let goal = at(COLUMN_GOAL.0, COLUMN_GOAL.1);
    let unit = spawn(&mut world, at(10.5, 19.5))?;
    // On the corner's diagonal, the walkers' radius and 0.05 from the vertex (16, 16).
    let parked = spawn(&mut world, at(16.3, 16.3))?;
    order(&mut world, &[parked], UnitOrder::HoldPosition);
    order(&mut world, &[unit], UnitOrder::Move { target: goal });
    let centre = point(world.entities[&parked].position);
    // The circle the unit rounds: both radii and the handoff margin, with a little slack.
    let reach = 0.375 + 0.375 + 0.1 + 0.05;
    let (mut contact, mut passed) = (None, None);
    let mut trajectory = Vec::new();
    let mut angles: Vec<f64> = Vec::new();
    for _ in 0..200 {
        tick(&mut world, Vec::new());
        let position = point(world.entities[&unit].position);
        trajectory.push(position);
        let offset = (position.0 - centre.0, position.1 - centre.1);
        let near = offset.0.hypot(offset.1) <= reach;
        if near && contact.is_none() {
            contact = Some(world.current_tick);
        }
        if contact.is_some() && passed.is_none() {
            angles.push(offset.1.atan2(offset.0));
            // Passed: the unit is beyond the body on the way to its goal.
            let onward = (point(goal).0 - centre.0, point(goal).1 - centre.1);
            let beyond = offset.0 * onward.0 + offset.1 * onward.1 >= 0.0;
            if beyond {
                passed = Some(world.current_tick);
            }
        }
    }
    let contact = contact.ok_or("the unit reaches the parked body")?;
    let passed = passed.ok_or("the unit passes the parked body")?;
    assert!(
        passed - contact <= ROUNDING_TICKS,
        "rounded in {} ticks",
        passed - contact
    );
    // The outside of this right turn is north-east of the body: the unit goes clockwise round
    // it, so the angle of its offset from the body only falls, give or take steering jitter.
    let mut lowest = f64::INFINITY;
    for angle in &angles {
        assert!(*angle <= lowest + 0.2, "swung back: angles {angles:?}");
        lowest = lowest.min(*angle);
    }
    let pass =
        sim_fixtures::trace::route::measure_pass(&trajectory, &vec![None; trajectory.len()], 0)
            .ok_or("a trajectory")?;
    assert!(
        pass.total_turn_degrees <= 120.0,
        "total turn {}",
        pass.total_turn_degrees
    );
    assert_eq!(world.diagnostics(), []);
    Ok(())
}

/// B-102: a body of radius 0.5 rounding a corner keeps its whole disc clear of it, to the wall
/// field's precision at a convex corner (1/32): on every tick of the walk its centre stays that
/// close to its radius from the corner vertex, and it arrives.
#[test]
fn a_wide_unit_keeps_its_body_clear_of_the_corner_it_rounds() -> TestResult {
    let mut world = corner_world()?;
    let goal = at(COLUMN_GOAL.0, COLUMN_GOAL.1);
    let kind = world.catalog.id_by_slug(WIDE).ok_or("scratch unit")?;
    let unit = world.spawn_unit(kind, BLUE, at(10.5, 19.5))?;
    order(&mut world, &[unit], UnitOrder::Move { target: goal });
    let mut closest = f64::INFINITY;
    for _ in 0..200 {
        let p = point(world.entities[&unit].position);
        closest = closest.min((p.0 - 16.0).hypot(p.1 - 16.0));
        tick(&mut world, Vec::new());
    }
    assert!(
        closest >= 0.5 - 1.0 / 32.0,
        "the body came {closest} from the corner"
    );
    let end = point(world.entities[&unit].position);
    assert!(
        (end.0 - COLUMN_GOAL.0).hypot(end.1 - COLUMN_GOAL.1) < 0.1,
        "arrived at {end:?}"
    );
    assert_eq!(world.diagnostics(), []);
    Ok(())
}
