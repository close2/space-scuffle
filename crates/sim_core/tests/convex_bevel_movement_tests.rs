//! Convex bevels in the running world: no ground body stands beyond the drawn 45° bevel of a
//! convex plateau corner (plan `docs/plans/2026-12-02-diagonal-cliff-walkability.md` Amendment 3,
//! A3.6; bug B-250; owner question Q0146 (b)).
//!
//! # Responsibility
//! These tests play `SimWorld::step` on the shipped maps and on the bevel fixture of `sim_map`'s
//! test support, and read every body's centre against the bevels that support finds with its
//! independent statement of the rule:
//! - **T-BG2** (`a_unit_ordered_into_a_plateau_corner_stops_behind_the_bevel`): a ground unit of
//!   each distinct catalog terrain radius ordered an eighth of a cell inside `C`, at a ground-side
//!   bevel of `showcase_canyon` and at a `default_arena` map corner, never stands beyond the toe
//!   and ends at least its terrain radius behind it if it ends in the corner's quadrant. Its guard
//!   half, `large_bodies_at_a_plateau_corner_end_as_near_as_on_main`, holds the bodies the bevel
//!   does not bind (`r ≥ 0.875`, A3.3) to ending as near to the corner as before it was cut.
//! - **T-BG3** (`crowds_pressed_into_a_plateau_corner_stay_behind_the_bevel`): twenty of the
//!   smallest bodies attack-moving into a ground-side corner stay, every tick, at least their
//!   terrain radius less the contact rule's rounding allowance behind every toe.
//! - **T-BG4** (`spawns_and_blinks_avoid_the_bevel_triangle`): a Blink aimed at `C` or at the
//!   deepest point the whole-cell rule admits, a death spawn there, and production egress towards
//!   a rally inside the corner place no body beyond the toe.
//!
//! T-BG2 to T-BG4 need the clip: they are written red first (`WP4a`) and `#[ignore]`d until it
//! lands (`WP4b`); their red outputs are in the plan's evidence file, §10.
//!
//! Units are chosen from the shipped catalog by property (mover, shape, speed, radii, what a
//! structure trains), never by name (charter §3.3). Bevels are chosen by property too.
//!
//! # Records
//! The guard compares against `tests/fixtures/convex_bevel_large_paths.ron`, recorded on `main`.
//! Setting `SPACE_SCUFFLE_RECORD_BEVEL=1` writes it instead; it is never the default.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    reason = "a broken law must fail the test loudly"
)]

#[path = "../../sim_map/tests/support/bevel.rs"]
mod bevel;
#[path = "../../sim_map/tests/support/diagonal.rs"]
mod diagonal;

use sim_types::Supply;
use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sim_core::SimWorld;
use sim_map::{ConvexBevel, GameMap, MapFile};
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, DeathSpawnSpec, EntityId, MoverType,
    PlayerCommand, PlayerId, PlayerSlot, RallyTarget, ShapeKind, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};

use bevel::{
    at_least_behind_toe, bevel_corner_point, bevel_fixture, in_bevel_triangle, in_corner_quadrant,
    independent_bevels, FOOTPRINT_PLATEAUS,
};
use diagonal::{cell_centre, raw_point, usable};

type TestResult = Result<(), Box<dyn Error>>;

/// The contact rule's rounding allowance (`WALL_CONTACT_TOLERANCE`, 2⁻²⁰ world units).
const TOLERANCE: SimScalar = SimScalar::from_raw(1 << 12);

/// Environment variable that switches the guard from comparing to recording.
const RECORD_ENV: &str = "SPACE_SCUFFLE_RECORD_BEVEL";

/// The smallest terrain radius the bevel does not bind: above `1/(2 − √2) ≈ 0.854` (A3.3).
const UNBOUND_RADIUS: SimScalar = SimScalar::from_raw(7 << 29);

const ME: PlayerId = PlayerId(0);

/// A shipped map, through the real map loader.
fn shipped(file: &str) -> Result<GameMap, Box<dyn Error>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps")
        .join(file);
    Ok(MapFile::load(&path)?.decode()?.to_game_map()?)
}

/// Every mobile ground-class archetype's terrain radius, with the lowest archetype id that has it.
fn ground_bodies(world: &SimWorld) -> BTreeMap<SimScalar, UnitTypeId> {
    let mut bodies = BTreeMap::new();
    for a in world.catalog.archetypes() {
        // Ground-class bodies only: a cliff walker's class opens a bevel that faces a cliff it
        // crosses (plan `2026-12-10-cliff-walkers-and-jumpers` D-2), so it may stand there.
        if matches!(a.shape, ShapeKind::UnitSphere)
            && a.default_locomotion.mover_type != MoverType::Air
            && a.default_locomotion.max_speed > SimScalar::ZERO
            && a.capabilities.cliff_traversal.is_none()
        {
            let slot = bodies
                .entry(a.default_locomotion.terrain_radius)
                .or_insert(a.unit_type_id);
            if a.unit_type_id < *slot {
                *slot = a.unit_type_id;
            }
        }
    }
    bodies
}

/// The terrain radius of `kind`.
fn terrain_radius(world: &SimWorld, kind: UnitTypeId) -> SimScalar {
    world
        .catalog
        .get(kind)
        .expect("invariant: a registered archetype")
        .default_locomotion
        .terrain_radius
}

/// The bevels of `map`, by cell.
fn bevels_by_cell(map: &GameMap) -> BTreeMap<(u32, u32), Vec<ConvexBevel>> {
    let mut by_cell: BTreeMap<(u32, u32), Vec<ConvexBevel>> = BTreeMap::new();
    for bevel in independent_bevels(map) {
        by_cell.entry(bevel.cell).or_default().push(bevel);
    }
    by_cell
}

/// Every way the body of terrain radius `r` at `p` breaks the bevel: standing in a bevel
/// triangle, or in a bevel's quadrant closer than `r − slack` behind its toe.
fn violation(
    bevels: &BTreeMap<(u32, u32), Vec<ConvexBevel>>,
    p: SimVec2,
    r: SimScalar,
    slack: SimScalar,
) -> Option<String> {
    let cell = (
        u32::try_from(p.x.raw() >> 32).ok()?,
        u32::try_from(p.y.raw() >> 32).ok()?,
    );
    bevels.get(&cell)?.iter().find_map(|bevel| {
        if in_bevel_triangle(bevel, p) {
            Some(format!(
                "in the bevel triangle of {:?} {:?}",
                bevel.cell, bevel.dir
            ))
        } else {
            (in_corner_quadrant(bevel, p) && !at_least_behind_toe(bevel, p, r - slack)).then(|| {
                format!(
                    "closer than r behind the toe of {:?} {:?}",
                    bevel.cell, bevel.dir
                )
            })
        }
    })
}

/// One tick of `world` with `commands`.
fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(world.current_tick);
    world.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
}

/// `order` from player 0 to `entities`, on the next tick.
fn command(world: &mut SimWorld, entities: Vec<EntityId>, order: UnitOrder) {
    step_with(
        world,
        vec![PlayerCommand {
            player_id: ME,
            entities,
            order,
            queue: false,
        }],
    );
}

/// The cell `steps` cells behind `bevel`'s cell along its diagonal, if it is usable, of the
/// bevelled cell's level and carries no bevel of its own.
fn cell_behind(map: &GameMap, bevel: &ConvexBevel, steps: i64) -> Option<(u32, u32)> {
    let x = i64::from(bevel.cell.0) - steps * i64::from(bevel.dir.0);
    let y = i64::from(bevel.cell.1) - steps * i64::from(bevel.dir.1);
    let (ux, uy) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    let level = map.cell(ux, uy).ok()?.cliff_level;
    let own = map.cell(bevel.cell.0, bevel.cell.1).ok()?.cliff_level;
    (usable(map, x, y) && level == own && map.convex_bevels(ux, uy).is_empty()).then_some((ux, uy))
}

/// Whether both of `bevel`'s neighbours towards `C` are on the map and usable ground: a
/// ground-side bevel.
fn ground_side(map: &GameMap, bevel: &ConvexBevel) -> bool {
    let (x, y) = (i64::from(bevel.cell.0), i64::from(bevel.cell.1));
    let (dx, dy) = (i64::from(bevel.dir.0), i64::from(bevel.dir.1));
    usable(map, x + dx, y) && usable(map, x, y + dy)
}

/// Whether one of `bevel`'s neighbours towards `C` is off the map: a map-corner or border bevel.
fn at_border(map: &GameMap, bevel: &ConvexBevel) -> bool {
    let (x, y) = (i64::from(bevel.cell.0), i64::from(bevel.cell.1));
    let (dx, dy) = (i64::from(bevel.dir.0), i64::from(bevel.dir.1));
    let off = |i: i64, j: i64| {
        i < 0 || j < 0 || i >= i64::from(map.width()) || j >= i64::from(map.height())
    };
    off(x + dx, y) && off(x, y + dy)
}

/// A property a bevel is picked by.
type Pick = fn(&GameMap, &ConvexBevel) -> bool;

/// One of T-BG2's corners: the map's name, the map, the bevel and the unit's start cell.
type Corner = (&'static str, GameMap, ConvexBevel, (u32, u32));

/// T-BG2's corners: the first ground-side bevel of `showcase_canyon` and the first map-corner
/// bevel of `default_arena` with a cell three steps behind, each with that start cell.
fn t_bg2_corners() -> Result<Vec<Corner>, Box<dyn Error>> {
    let mut corners = Vec::new();
    let picks: [(&'static str, &str, Pick); 2] = [
        ("showcase_canyon", "showcase_canyon.scmap.ron", ground_side),
        ("default_arena", "default_arena.scmap.ron", at_border),
    ];
    for (name, file, pick) in picks {
        let map = shipped(file)?;
        let (bevel, start) = independent_bevels(&map)
            .into_iter()
            .filter(|b| pick(&map, b))
            .find_map(|b| cell_behind(&map, &b, 3).map(|start| (b, start)))
            .ok_or("premise: a bevel of the map has a cell three steps behind it")?;
        corners.push((name, map, bevel, start));
    }
    Ok(corners)
}

/// The goal of T-BG2's order: an eighth of a cell inside `bevel`'s corner `C`, along its
/// diagonal, so in `T_V`.
fn corner_goal(bevel: &ConvexBevel) -> SimVec2 {
    let c = bevel_corner_point(bevel);
    let eighth = 1_i64 << 29;
    raw_point(
        c.x.raw() - i64::from(bevel.dir.0) * eighth,
        c.y.raw() - i64::from(bevel.dir.1) * eighth,
    )
}

/// The positions, tick by tick, of a unit of `kind` started at `start` on `map` and ordered to
/// `bevel`'s corner goal, over `ticks` ticks.
fn corner_walk(
    map: &GameMap,
    kind: UnitTypeId,
    start: (u32, u32),
    bevel: &ConvexBevel,
    ticks: u32,
) -> Result<Vec<SimVec2>, Box<dyn Error>> {
    corner_walk_in(
        sim_fixtures::world(map.clone(), 0xBE_7E),
        kind,
        start,
        bevel,
        ticks,
    )
}

/// [`corner_walk`] in `world`.
fn corner_walk_in(
    mut world: SimWorld,
    kind: UnitTypeId,
    start: (u32, u32),
    bevel: &ConvexBevel,
    ticks: u32,
) -> Result<Vec<SimVec2>, Box<dyn Error>> {
    world.vision_aware_pathfinding = false;
    let id = world.spawn_unit(kind, ME, cell_centre(start.0, start.1))?;
    command(
        &mut world,
        vec![id],
        UnitOrder::Move {
            target: corner_goal(bevel),
        },
    );
    let mut path = Vec::new();
    for _ in 0..ticks {
        step_with(&mut world, Vec::new());
        path.push(world.entities[&id].position);
    }
    Ok(path)
}

#[test]
fn a_unit_ordered_into_a_plateau_corner_stops_behind_the_bevel() -> TestResult {
    let mut failures = Vec::new();
    for (name, map, bevel, start) in t_bg2_corners()? {
        let bevels = bevels_by_cell(&map);
        let bodies = ground_bodies(&sim_fixtures::world(map.clone(), 0xBE_7E));
        for (&r, &kind) in &bodies {
            let path = corner_walk(&map, kind, start, &bevel, 300)?;
            if let Some((tick, p, why)) = path.iter().enumerate().find_map(|(tick, &p)| {
                violation(&bevels, p, SimScalar::ZERO, SimScalar::ZERO).map(|why| (tick, p, why))
            }) {
                failures.push(format!(
                    "{name} r {}: tick {tick} at {p:?}: {why}",
                    r.to_f32()
                ));
            }
            let end = *path.last().ok_or("premise: the walk has ticks")?;
            if let Some(why) = violation(&bevels, end, r, SimScalar::ZERO) {
                failures.push(format!("{name} r {}: ends at {end:?}: {why}", r.to_f32()));
            }
        }
        println!(
            "{name}: {} radii ordered into the corner of {:?} {:?} from {start:?}",
            bodies.len(),
            bevel.cell,
            bevel.dir
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

/// One recorded walk of T-BG2's guard half.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct WalkRecord {
    map: String,
    radius_raw: i64,
    /// The raw position the walk ended at.
    end: (i64, i64),
}

/// T-BG2, the guard half: bodies of terrain radius at least `0.875`, which the bevel does not bind
/// (A3.3), ordered into T-BG2's corners end at least as near to the corner as they did on `main`
/// before the bevel was cut (the record).
#[test]
fn large_bodies_at_a_plateau_corner_end_as_near_as_on_main() -> TestResult {
    let mut records = Vec::new();
    let mut goals = Vec::new();
    for (name, map, bevel, start) in t_bg2_corners()? {
        let bodies = ground_bodies(&sim_fixtures::world(map.clone(), 0xBE_7E));
        for (&r, &kind) in bodies.range(UNBOUND_RADIUS..) {
            let world = sim_fixtures::world(map.clone(), 0xBE_7E);
            let path = corner_walk_in(world, kind, start, &bevel, 300)?;
            let end = path.last().ok_or("premise: the walk has ticks")?;
            goals.push(corner_goal(&bevel));
            records.push(WalkRecord {
                map: name.to_owned(),
                radius_raw: r.raw(),
                end: (end.x.raw(), end.y.raw()),
            });
        }
    }
    assert!(
        !records.is_empty(),
        "premise: the catalog has large ground bodies"
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/convex_bevel_large_paths.ron");
    if std::env::var_os(RECORD_ENV).is_some() {
        let text = ron::ser::to_string_pretty(&records, ron::ser::PrettyConfig::default())?;
        std::fs::write(&path, text + "\n")?;
        println!("recorded {}", path.display());
        return Ok(());
    }
    let recorded: Vec<WalkRecord> = ron::from_str(&std::fs::read_to_string(&path)?)?;
    assert_eq!(records.len(), recorded.len());
    for ((walk, record), goal) in records.iter().zip(&recorded).zip(goals) {
        let left = |end: (i64, i64)| raw_point(end.0, end.1).distance(goal);
        assert!(
            (&walk.map, walk.radius_raw) == (&record.map, record.radius_raw)
                && left(walk.end) <= left(record.end),
            "{walk:?} ends farther from {goal:?} than {record:?}"
        );
    }
    Ok(())
}

// -------------------------------------------------------------------------------------------------
// T-BG3
// -------------------------------------------------------------------------------------------------

/// The twenty cells T-BG3's crowd starts on, behind `bevel`: `X − (a·dx, b·dy)` for `a` in
/// `1..=5` and `b` in `1..=4`, if every one is usable at the bevelled cell's level with no bevel.
fn crowd_cells(map: &GameMap, bevel: &ConvexBevel) -> Option<Vec<(u32, u32)>> {
    let own = map.cell(bevel.cell.0, bevel.cell.1).ok()?.cliff_level;
    let mut cells = Vec::new();
    for b in 1..=4_i64 {
        for a in 1..=5_i64 {
            let x = i64::from(bevel.cell.0) - a * i64::from(bevel.dir.0);
            let y = i64::from(bevel.cell.1) - b * i64::from(bevel.dir.1);
            let (ux, uy) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
            let fits = usable(map, x, y)
                && map.cell(ux, uy).ok()?.cliff_level == own
                && map.convex_bevels(ux, uy).is_empty()
                && map.diagonal_cut(ux, uy).is_none();
            if !fits {
                return None;
            }
            cells.push((ux, uy));
        }
    }
    Some(cells)
}

#[test]
fn crowds_pressed_into_a_plateau_corner_stay_behind_the_bevel() -> TestResult {
    let map = shipped("showcase_canyon.scmap.ron")?;
    let bevels = bevels_by_cell(&map);
    let (bevel, cells) = independent_bevels(&map)
        .into_iter()
        .filter(|b| ground_side(&map, b))
        .find_map(|b| crowd_cells(&map, &b).map(|cells| (b, cells)))
        .ok_or("premise: a ground-side bevel of the canyon has room for a crowd behind it")?;
    let mut world = sim_fixtures::world(map, 0xC0_4E);
    world.vision_aware_pathfinding = false;
    let (&r, &kind) = ground_bodies(&world)
        .iter()
        .next()
        .ok_or("premise: the catalog has ground bodies")?;
    let mut crowd = Vec::new();
    for (x, y) in cells {
        crowd.push(world.spawn_unit(kind, ME, cell_centre(x, y))?);
    }
    command(
        &mut world,
        crowd.clone(),
        UnitOrder::AttackMove {
            target: corner_goal(&bevel),
        },
    );
    let mut failures = Vec::new();
    for tick in 0..400 {
        step_with(&mut world, Vec::new());
        for &id in &crowd {
            let p = world.entities[&id].position;
            if let Some(why) = violation(&bevels, p, r, TOLERANCE) {
                failures.push(format!("tick {tick}: {id:?} at {p:?}: {why}"));
            }
        }
    }
    println!(
        "{} bodies of terrain radius {} into {:?} {:?}: {} violations",
        crowd.len(),
        r.to_f32(),
        bevel.cell,
        bevel.dir,
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{} violations, e.g.:\n{}",
        failures.len(),
        failures
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    Ok(())
}

// -------------------------------------------------------------------------------------------------
// T-BG4
// -------------------------------------------------------------------------------------------------

/// A Blink of range 8 for archetype `kind` of `world`.
fn author_blink(world: &mut SimWorld, kind: UnitTypeId) -> TestResult {
    let range = SimScalar::from_num(8);
    world.catalog.get_mut(kind)?.abilities = vec![AbilitySpec {
        name: "Blink".to_owned(),
        target_kind: AbilityTargetKind::TargetPosition,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 0,
        cast_range: range,
        effect: AbilityEffectSpec::BlinkTeleport {
            max_range: range,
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
    Ok(())
}

/// Every living body of `world` that breaks a bevel, as text.
fn bodies_beyond(world: &SimWorld, bevels: &BTreeMap<(u32, u32), Vec<ConvexBevel>>) -> Vec<String> {
    world
        .entities
        .values()
        .filter(|e| e.is_alive())
        .filter_map(|e| {
            let r = terrain_radius(world, e.unit_type_id);
            violation(bevels, e.position, r, SimScalar::ZERO)
                .map(|why| format!("{:?} at {:?}: {why}", e.id, e.position))
        })
        .collect()
}

/// A producer and the mobile ground non-harvester it trains, both from the shipped catalog.
fn producer_and_product(world: &SimWorld) -> Option<(UnitTypeId, UnitTypeId, (u32, u32))> {
    let mut found = Vec::new();
    for producer in world.catalog.archetypes() {
        let ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } = producer.shape
        else {
            continue;
        };
        for slug in &producer.trains_units {
            if let Some(product) = world.catalog.get_by_slug(slug).filter(|p| {
                matches!(p.shape, ShapeKind::UnitSphere)
                    && p.default_locomotion.mover_type == MoverType::Ground
                    && p.capabilities.harvester.is_none()
            }) {
                found.push((
                    producer.unit_type_id,
                    product.unit_type_id,
                    (u32::from(footprint_w), u32::from(footprint_h)),
                ));
            }
        }
    }
    found.sort();
    found.into_iter().next()
}

/// The deepest point the whole-cell rule admits for a body of terrain radius `r` at `bevel`:
/// `r` from both of its cliff edges, `C − r·(dx, dy)`.
fn deepest_point(bevel: &ConvexBevel, r: SimScalar) -> SimVec2 {
    let c = bevel_corner_point(bevel);
    raw_point(
        c.x.raw() - i64::from(bevel.dir.0) * r.raw(),
        c.y.raw() - i64::from(bevel.dir.1) * r.raw(),
    )
}

/// A producer site of footprint `size` on the plateau `(x0, y0, side)` of the bevel fixture whose
/// corner `bevel` is, two cells behind the corner cell along the plateau's edge at `C`'s `y` side,
/// flush with that edge, so the rally runs along the edge into the corner.
fn site_beside(map: &GameMap, bevel: &ConvexBevel, size: (u32, u32)) -> Option<(u32, u32)> {
    let (w, h) = (i64::from(size.0), i64::from(size.1));
    let (x, y) = (i64::from(bevel.cell.0), i64::from(bevel.cell.1));
    let ox = if bevel.dir.0 > 0 {
        x - 2 - w + 1
    } else {
        x + 2
    };
    let oy = if bevel.dir.1 > 0 { y - h + 1 } else { y };
    let (ux, uy) = (u32::try_from(ox).ok()?, u32::try_from(oy).ok()?);
    let (uw, uh) = (u8::try_from(w).ok()?, u8::try_from(h).ok()?);
    map.can_place_building(ux, uy, uw, uh)
        .is_ok()
        .then_some((ux, uy))
}

#[test]
fn spawns_and_blinks_avoid_the_bevel_triangle() -> TestResult {
    let map = bevel_fixture();
    let bevels = bevels_by_cell(&map);
    let (x0, y0, side) = FOOTPRINT_PLATEAUS[0];
    let corner = (x0 + side - 1, y0 + side - 1);
    let bevel = ConvexBevel {
        cell: corner,
        dir: (1, 1),
    };
    assert!(
        map.convex_bevels(corner.0, corner.1).contains(bevel.dir),
        "premise: the plateau's corner is bevelled"
    );
    let start = cell_behind(&map, &bevel, 2).ok_or("premise: a cell two steps behind")?;
    let mut failures = Vec::new();
    let probe = sim_fixtures::world(map.clone(), 0xB1_4D);
    let (&r, &kind) = ground_bodies(&probe)
        .iter()
        .next()
        .ok_or("premise: the catalog has ground bodies")?;

    // Blink, aimed at C and at the deepest point the whole-cell rule admits.
    for target in [bevel_corner_point(&bevel), deepest_point(&bevel, r)] {
        let mut world = sim_fixtures::world(map.clone(), 0xB1_4D);
        author_blink(&mut world, kind)?;
        let id = world.spawn_unit(kind, ME, cell_centre(start.0, start.1))?;
        let landed = world.execute_ability(id, 0, Some(target), None);
        for why in bodies_beyond(&world, &bevels) {
            failures.push(format!("Blink at {target:?} (landed {landed}): {why}"));
        }
    }

    // A death spawn at the deepest point: the host dies there and its units are placed.
    let mut world = sim_fixtures::world(map.clone(), 0xDE_A8);
    world.catalog.get_mut(kind)?.capabilities.death_spawn = Some(DeathSpawnSpec {
        unit: kind,
        count: 3,
        delay_ticks: 0,
        search_range: SimScalar::from_num(2),
        timed_life: None,
        disabled_while_constructing: false,
    });
    let host = world.spawn_unit(kind, ME, cell_centre(start.0, start.1))?;
    world
        .entities
        .get_mut(&host)
        .ok_or("the host exists")?
        .position = deepest_point(&bevel, r);
    world.entities.get_mut(&host).ok_or("the host exists")?.hp = SimScalar::ZERO;
    for _ in 0..3 {
        step_with(&mut world, Vec::new());
        for why in bodies_beyond(&world, &bevels) {
            failures.push(format!("death spawn: {why}"));
        }
    }

    // Production egress beside the corner, rallied into it.
    let mut world = sim_fixtures::world(map.clone(), 0xE6_E6);
    world.vision_aware_pathfinding = false;
    let (producer_type, product, size) =
        producer_and_product(&world).ok_or("premise: a producer of a ground soldier")?;
    let site =
        site_beside(&map, &bevel, size).ok_or("premise: a producer site beside the corner")?;
    {
        let arch = world.catalog.get_mut(product)?;
        arch.build_time_ticks = 1;
        arch.mineral_cost = 0;
        arch.gas_cost = 0;
        arch.supply_cost = Supply::ZERO;
    }
    let bank = &mut world.player_resources[PlayerSlot::ALL[0]];
    bank.minerals = 100_000;
    bank.gas = 100_000;
    let producer = world.spawn_structure(producer_type, ME, site.0, site.1)?;
    command(
        &mut world,
        vec![producer],
        UnitOrder::SetRally {
            target: RallyTarget::Point(corner_goal(&bevel)),
            slot: None,
        },
    );
    for _ in 0..3 {
        command(
            &mut world,
            vec![producer],
            UnitOrder::Produce { unit_type: product },
        );
    }
    let mut made = 0_usize;
    for tick in 0..200 {
        step_with(&mut world, Vec::new());
        for why in bodies_beyond(&world, &bevels) {
            failures.push(format!("egress tick {tick}: {why}"));
        }
        made = world
            .entities
            .values()
            .filter(|e| e.unit_type_id == product && e.is_alive())
            .count();
    }
    println!(
        "bevel {:?} {:?}, radius {}, producer at {site:?}: {made} units made",
        bevel.cell,
        bevel.dir,
        r.to_f32()
    );
    assert!(made > 0, "premise: the producer made units");
    failures.dedup();
    assert!(
        failures.is_empty(),
        "{} violations, e.g.:\n{}",
        failures.len(),
        failures
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    Ok(())
}
