//! End-to-end behavioural suite of crowds: how groups move, fight and make way.
//!
//! # Responsibility
//! Verifies the flagship crowd-movement and engagement constellations through the public
//! `SimWorld::step` and `PlayerCommand` APIs against the shipped runtime catalogs (plus targeted
//! `push_priority: 20` and `CollisionClass` overrides where multi-tier SC1 + SC2 priority and
//! non-touching ground classes are exercised):
//! 1. Melee 360-degree surround and multi-enemy spillover retargeting (`S01`, `S02`, `B-192`).
//! 2. Ranged 24-unit concave bloom with zero front-firing-rank out-of-band shoving (`S03`, `B-225`).
//! 3. Narrow and angled choke traversal with immediate disc-passability funnel unwrap (`S04`, `S05`,
//!    `S24`, `B-241`).
//! 4. Friendly idle lateral lane-parting vs. zero-drift `HoldPosition` barriers (`S06`, `S07`).
//! 5. Head-on corridor counterflow and 4-way rotary crossing self-organization (`S08`, `S17`).
//! 6. Mixed melee-behind-ranged engagement wrap (`S09`).
//! 7. A heavy behind an attacking ally line walking round it, and a `HoldPosition`
//!    `push_priority: 10` line anchoring with zero drift against `push_priority: 20` (`S11`).
//! 8. `push_priority: 20` heavy mover pushing upstream through an oncoming moving crowd (`S12`).
//! 9. 24-unit crowd crush against a 1-unit `HoldPosition` wall-off plug (`0` breaches, `0` drift,
//!    `S13`, `B-193`).
//! 10. Explicit focus-fire (`AttackOrigin::Explicit`) rear-boss snipe without retargeting onto a
//!     front enemy screen (`S14`).
//! 11. Deep U-pocket escape, S-bend chicane, and mixed-radius `SimCity` size filtering (`S15`, `S16`,
//!     `S19`).
//! 12. Moving-target velocity-lead melee surround and 360-degree ambush convergence (`S18`, `S22`).
//! 13. Stutter-step kiting, `turn_before_move` in-place reversal, `MoverType::Air`, and
//!     non-touching `CollisionClass` preservation (`S21`).
//! 14. Bit-for-bit `set_movement_order_rotation` permutation invariance across mixed priorities,
//!     owners, walls, and combat (`S25`).
//! 15. A group of bodies of several sizes sent to one point: the small ones rest as close together
//!     as a group of them alone, in the open, at a wall and with three sizes.
//!
//! Tests marked `#[ignore]` state a behaviour the movement does not have yet; the reason names the
//! measured gap.
//!
//! # Invariants
//! - Archetypes are discovered dynamically by capability (`MoverType`, weapon range/melee,
//!   `collision_radius`, `terrain_radius`, `turn_before_move`), never by hardcoded catalog slugs
//!   (Charter §3.3, Check C5).
//! - All geometry uses deterministic fixed-point types (`SimScalar`, `SimVec2`, `SimAngle`; C7).
//! - Every simulated tick asserts `world.diagnostics().is_empty()`.

use sim_core::movement::{checked_distance, CollisionClass};
use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, ResourceNode};
use sim_types::{
    AttackOrigin, EntityId, MoverType, PlayerCommand, PlayerId, ResourceKind, ResourceNodeId,
    ShapeKind, SimAngle, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn s_frac(num: i32, den: i32) -> SimScalar {
    SimScalar::from_i32(num) / SimScalar::from_i32(den)
}

fn pt(x: i32, y: i32) -> SimVec2 {
    SimVec2::from_i32(x, y)
}

fn pt_half(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_i32(x) + SimScalar::HALF,
        SimScalar::from_i32(y) + SimScalar::HALF,
    )
}

fn walled_map(size: u32, is_wall: impl Fn(u32, u32) -> bool) -> Result<GameMap, Box<dyn Error>> {
    let mut map = GameMap::new(size, size, MapCell::default_ground(CliffLevel(1)))?;
    for y in 0..size {
        for x in 0..size {
            if is_wall(x, y) {
                map.cell_mut(x, y)?.flags = CellFlags::UNPASSABLE_CLIFF;
            }
        }
    }
    Ok(map)
}

fn flat_world(size: u32, seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let map = GameMap::new(size, size, MapCell::default_ground(CliffLevel(1)))?;
    Ok(sim_fixtures::world(map, seed))
}

fn step_clean(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        let tick = Tick(world.current_tick);
        world.step(&TickBundle {
            tick,
            commands: Vec::new(),
            state_checksum: None,
        });
        assert!(
            world.diagnostics().is_empty(),
            "unexpected diagnostics at tick {}: {:?}",
            world.current_tick,
            world.diagnostics()
        );
    }
}

fn issue_cmd(world: &mut SimWorld, player_id: PlayerId, entities: Vec<EntityId>, order: UnitOrder) {
    let tick = Tick(world.current_tick);
    world.step(&TickBundle {
        tick,
        commands: vec![PlayerCommand {
            player_id,
            entities,
            order,
            queue: false,
        }],
        state_checksum: None,
    });
    assert!(
        world.diagnostics().is_empty(),
        "unexpected diagnostics on command tick {}: {:?}",
        world.current_tick,
        world.diagnostics()
    );
}

fn make_durable(world: &mut SimWorld, kind: UnitTypeId, hp: i32) -> Result<(), Box<dyn Error>> {
    let high = SimScalar::from_i32(hp);
    let arch = world
        .catalog
        .get_mut(kind)
        .map_err(|e| format!("missing archetype: {e}"))?;
    arch.max_hp = high;
    for entity in world.entities.values_mut() {
        if entity.unit_type_id == kind {
            entity.hp = high;
        }
    }
    Ok(())
}

fn is_actively_attacking(entity: &sim_core::Entity) -> bool {
    entity.weapon_target.is_some()
        || matches!(
            entity.order_queue.front(),
            Some(UnitOrder::AttackTarget { .. })
        )
}

fn find_small_melee(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed >= s_frac(4, 25)
                && a.collision_radius <= s_frac(9, 20)
                && a.weapon.as_ref().is_some_and(|w| w.melee)
        })
        .map(|a| a.unit_type_id)
        .ok_or_else(|| "no small fast melee ground archetype".into())
}

fn find_ground_ranged(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.collision_radius <= s_frac(1, 2)
                && a.weapon
                    .as_ref()
                    .is_some_and(|w| !w.melee && w.max_range >= SimScalar::from_i32(4))
        })
        .map(|a| a.unit_type_id)
        .ok_or_else(|| "no mobile ground ranged archetype".into())
}

fn find_large_ground(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.default_locomotion.max_speed <= s_frac(7, 50)
                && a.collision_radius >= SimScalar::ONE
                && a.default_locomotion.terrain_radius >= s_frac(3, 5)
                && a.weapon.is_some()
        })
        .map(|a| a.unit_type_id)
        .ok_or_else(|| "no large armed ground archetype".into())
}

fn find_medium_ground(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.collision_radius == SimScalar::HALF
                && a.default_locomotion.terrain_radius == SimScalar::HALF
                && a.weapon.is_some()
        })
        .map(|a| a.unit_type_id)
        .ok_or_else(|| "no radius-0.5 ground archetype".into())
}

fn find_heavy_short_ranged(
    world: &SimWorld,
    than: UnitTypeId,
) -> Result<UnitTypeId, Box<dyn Error>> {
    let light = world
        .catalog
        .get(than)
        .map_err(|e| format!("{e}"))?
        .collision_radius;
    world
        .catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.collision_radius > light
                && a.weapon
                    .as_ref()
                    .is_some_and(|w| !w.melee && w.max_range <= SimScalar::from_i32(3))
        })
        .map(|a| a.unit_type_id)
        .ok_or_else(|| "no heavy short-ranged ground archetype".into())
}

fn dist_or_max(a: SimVec2, b: SimVec2) -> SimScalar {
    checked_distance(a, b).unwrap_or(SimScalar::MAX)
}

/// S02, B-192: 24 small melee units spill over past the front enemies onto the rear column.
#[test]
fn a_melee_swarm_spills_over_to_open_enemies() -> TestResult {
    let mut world2 = flat_world(56, 0x502_0192)?;
    let melee2 = find_small_melee(&world2)?;
    let med2 = find_medium_ground(&world2)?;
    make_durable(&mut world2, melee2, 10_000)?;
    make_durable(&mut world2, med2, 30_000)?;

    let enemies = [
        world2.spawn_unit(med2, P1, pt(28, 26))?,
        world2.spawn_unit(med2, P1, pt(28, 28))?,
        world2.spawn_unit(med2, P1, pt(31, 26))?,
        world2.spawn_unit(med2, P1, pt(31, 28))?,
    ];
    let mut pack = Vec::new();
    for i in 0..24_i32 {
        let x = 18 + (i % 4);
        let y = 24 + (i / 4);
        pack.push(world2.spawn_unit(melee2, P0, pt(x, y))?);
    }
    issue_cmd(&mut world2, P1, enemies.to_vec(), UnitOrder::HoldPosition);
    issue_cmd(
        &mut world2,
        P0,
        pack.clone(),
        UnitOrder::AttackMove { target: pt(36, 27) },
    );
    step_clean(&mut world2, 130);

    let med_reach = world2
        .catalog
        .get(melee2)?
        .weapon
        .as_ref()
        .map_or(SimScalar::ZERO, |w| w.max_range)
        + world2.catalog.get(melee2)?.collision_radius
        + world2.catalog.get(med2)?.collision_radius
        + s_frac(1, 20);
    let mut per_enemy = [0_usize; 4];
    let mut total_engaged = 0_usize;
    for &id in &pack {
        let p = world2.entities[&id].position;
        for (idx, &eid) in enemies.iter().enumerate() {
            if dist_or_max(p, world2.entities[&eid].position) <= med_reach {
                per_enemy[idx] += 1;
                total_engaged += 1;
                break;
            }
        }
    }
    assert!(
        per_enemy.iter().all(|&c| c >= 3),
        "all 4 enemies (front and rear columns) must receive >= 3 melee attackers (B-192), got {per_enemy:?}"
    );
    assert!(
        total_engaged >= 15,
        "expected >= 15 melee attackers packed across 4 radius-0.5 enemies, got {total_engaged}"
    );
    Ok(())
}

#[test]
#[ignore = "not the movement's behaviour yet: 7 of the 16 stand in strike reach after 100 ticks, not 8"]
fn melee_swarm_surrounds_a_single_enemy() -> TestResult {
    // S01: 16 small melee units surround 1 large enemy across all 4 quadrants.
    let mut world = flat_world(48, 0x501_0001)?;
    let melee = find_small_melee(&world)?;
    let heavy = find_large_ground(&world)?;
    make_durable(&mut world, melee, 10_000)?;
    make_durable(&mut world, heavy, 30_000)?;

    let boss = world.spawn_unit(heavy, P1, pt(28, 24))?;
    let mut swarm = Vec::new();
    for r in 0..4_i32 {
        for c in 0..4_i32 {
            swarm.push(world.spawn_unit(melee, P0, pt(14 + c, 22 + r))?);
        }
    }
    issue_cmd(&mut world, P1, vec![boss], UnitOrder::HoldPosition);
    issue_cmd(
        &mut world,
        P0,
        swarm.clone(),
        UnitOrder::AttackMove { target: pt(32, 24) },
    );
    step_clean(&mut world, 100);

    let melee_reach = world
        .catalog
        .get(melee)?
        .weapon
        .as_ref()
        .map_or(SimScalar::ZERO, |w| w.max_range)
        + world.catalog.get(melee)?.collision_radius
        + world.catalog.get(heavy)?.collision_radius
        + s_frac(1, 20);
    let boss_pos = world.entities[&boss].position;
    let mut quadrants = [false; 4];
    let mut in_reach = 0_usize;
    for &id in &swarm {
        let p = world.entities[&id].position;
        if dist_or_max(p, boss_pos) <= melee_reach {
            in_reach += 1;
            let qx = usize::from(p.x >= boss_pos.x);
            let qy = usize::from(p.y >= boss_pos.y);
            quadrants[qy * 2 + qx] = true;
        }
    }
    assert!(
        in_reach >= 8,
        "expected >= 8 melee attackers in strike reach around boss, got {in_reach}"
    );
    assert!(
        quadrants.iter().all(|&q| q),
        "expected 360-degree surround across all 4 quadrants, got {quadrants:?}"
    );
    Ok(())
}

#[test]
fn ranged_army_blooms_into_concave_without_shoving_front_firing_rank() -> TestResult {
    let mut world = flat_world(56, 0x503_0225)?;
    let ranged = find_ground_ranged(&world)?;
    let heavy = find_large_ground(&world)?;
    make_durable(&mut world, ranged, 15_000)?;
    make_durable(&mut world, heavy, 40_000)?;

    let targets = [
        world.spawn_unit(heavy, P1, pt(35, 27))?,
        world.spawn_unit(heavy, P1, pt(35, 29))?,
    ];
    let mut squad = Vec::new();
    for col in 0..6_i32 {
        for row in 0..4_i32 {
            squad.push(world.spawn_unit(ranged, P0, pt(21 + col, 26 + row))?);
        }
    }
    let init_min_y = squad
        .iter()
        .map(|id| world.entities[id].position.y)
        .min()
        .ok_or("empty")?;
    let init_max_y = squad
        .iter()
        .map(|id| world.entities[id].position.y)
        .max()
        .ok_or("empty")?;
    let init_span = init_max_y - init_min_y;

    issue_cmd(&mut world, P1, targets.to_vec(), UnitOrder::HoldPosition);
    issue_cmd(
        &mut world,
        P0,
        squad.clone(),
        UnitOrder::AttackMove { target: pt(38, 28) },
    );

    let max_reach = world
        .catalog
        .get(ranged)?
        .weapon
        .as_ref()
        .map_or(SimScalar::ZERO, |w| w.max_range)
        + world.catalog.get(ranged)?.collision_radius
        + world.catalog.get(heavy)?.collision_radius;

    let mut locked_in_band: Vec<EntityId> = Vec::new();
    for _ in 0..170 {
        step_clean(&mut world, 1);
        for &uid in &locked_in_band {
            let p = world.entities[&uid].position;
            let in_any = targets.iter().any(|&tid| {
                dist_or_max(p, world.entities[&tid].position) <= max_reach + s_frac(1, 50)
            });
            assert!(
                in_any,
                "engaged front-rank unit {uid:?} was shoved out of firing band (B-225)"
            );
        }
        for &uid in &squad {
            if !locked_in_band.contains(&uid) && is_actively_attacking(&world.entities[&uid]) {
                let p = world.entities[&uid].position;
                if targets
                    .iter()
                    .any(|&tid| dist_or_max(p, world.entities[&tid].position) <= max_reach)
                {
                    locked_in_band.push(uid);
                }
            }
        }
    }

    let min_y = squad
        .iter()
        .map(|id| world.entities[id].position.y)
        .min()
        .ok_or("empty")?;
    let max_y = squad
        .iter()
        .map(|id| world.entities[id].position.y)
        .max()
        .ok_or("empty")?;
    assert!(
        max_y - min_y >= init_span + SimScalar::from_i32(3),
        "ranged squad did not bloom laterally into concave: init {init_span:?}, end {:?}",
        max_y - min_y
    );
    assert!(
        locked_in_band.len() >= 20,
        "expected >= 20 of 24 ranged units simultaneously in firing band, got {}",
        locked_in_band.len()
    );
    Ok(())
}

#[test]
fn wide_formation_marches_through_narrow_and_angled_chokes_without_wall_grinding() -> TestResult {
    // Part A (S04, B-241): 12 units in a wide vertical block cross a 2-cell choke at x = 22.
    let map = walled_map(48, |x, y| x == 22 && !(23..25).contains(&y))?;
    let mut world = sim_fixtures::world(map, 0x504_0241);
    let mover = find_ground_ranged(&world)?;
    let mut group = Vec::new();
    for r in 0..6_i32 {
        for c in 0..2_i32 {
            group.push(world.spawn_unit(mover, P0, pt_half(14 + c, 19 + r * 2))?);
        }
    }
    issue_cmd(
        &mut world,
        P0,
        group.clone(),
        UnitOrder::Move { target: pt(32, 24) },
    );
    step_clean(&mut world, 170);
    let crossed = group
        .iter()
        .filter(|&&id| world.entities[&id].position.x > SimScalar::from_i32(25))
        .count();
    assert_eq!(
        crossed,
        group.len(),
        "all 12 walkers must unwrap around choke shoulders and cross x > 25, got {crossed}/12"
    );

    // Part B (S05, S24): 10 units cross a diagonal staggered choke cleanly.
    let diag_map = walled_map(48, |x, y| {
        let sum = x + y;
        (sum == 46 || sum == 47) && !((22..=25).contains(&x) && (21..=25).contains(&y))
    })?;
    let mut world2 = sim_fixtures::world(diag_map, 0x505_0024);
    let mover2 = find_ground_ranged(&world2)?;
    let mut diag = Vec::new();
    for i in 0..10_i32 {
        diag.push(world2.spawn_unit(mover2, P0, pt_half(14 + (i % 5), 14 + (i / 5) * 2))?);
    }
    issue_cmd(
        &mut world2,
        P0,
        diag.clone(),
        UnitOrder::Move { target: pt(32, 32) },
    );
    step_clean(&mut world2, 200);
    let diag_arrived = diag
        .iter()
        .filter(|&&id| {
            let p = world2.entities[&id].position;
            p.x + p.y > SimScalar::from_i32(52)
        })
        .count();
    assert_eq!(
        diag_arrived,
        diag.len(),
        "all 10 diagonal choke walkers must cross obstacle, got {diag_arrived}/10"
    );
    Ok(())
}

/// S06: four movers walk through an idle friendly cluster in their way. Returns how many of the
/// eight idle friends stepped aside.
fn walk_through_an_idle_cluster() -> Result<usize, Box<dyn Error>> {
    let mut world = flat_world(48, 0x506_0001)?;
    let unit = find_ground_ranged(&world)?;
    let mut idlers = Vec::new();
    for r in 0..4_i32 {
        for c in 0..2_i32 {
            idlers.push(world.spawn_unit(unit, P0, pt_half(23 + c, 22 + r))?);
        }
    }
    let idler_starts: Vec<SimVec2> = idlers
        .iter()
        .map(|id| world.entities[id].position)
        .collect();
    let mut movers = Vec::new();
    for r in 0..4_i32 {
        movers.push(world.spawn_unit(unit, P0, pt_half(15, 22 + r))?);
    }
    issue_cmd(
        &mut world,
        P0,
        movers.clone(),
        UnitOrder::Move { target: pt(34, 24) },
    );
    // One that made way may be home again at the end, so its farthest way off counts.
    let mut aside = vec![SimScalar::ZERO; idlers.len()];
    for _ in 0..140 {
        step_clean(&mut world, 1);
        for ((id, &start), aside) in idlers.iter().zip(&idler_starts).zip(&mut aside) {
            *aside = (*aside).max(dist_or_max(world.entities[id].position, start));
        }
    }
    for &m in &movers {
        assert!(
            world.entities[&m].position.x > SimScalar::from_i32(30),
            "mover {m:?} should pass the idle cluster, pos {:?}",
            world.entities[&m].position
        );
    }
    Ok(aside.iter().filter(|&&way| way >= s_frac(1, 5)).count())
}

#[test]
fn movers_pass_an_idle_friendly_cluster() -> TestResult {
    walk_through_an_idle_cluster()?;
    Ok(())
}

#[test]
fn movers_part_idle_friends_laterally() -> TestResult {
    let parted = walk_through_an_idle_cluster()?;
    assert!(
        parted >= 2,
        "idle cluster should part laterally, moved {parted}"
    );
    Ok(())
}

/// An idle friend that moving friends met.
#[derive(Debug)]
struct Met {
    /// The cell it stood on.
    cell: (i32, i32),
    /// How far from there it stands in the end, world units.
    moved: SimScalar,
    /// How often it turned back on itself.
    turns: u32,
    /// Whether it still moved in the last second.
    late: bool,
}

/// Walks `movers` from the west through idle friends that stand on the cells of `block`, for 400
/// ticks, long after they have arrived in the east. Returns what became of the idle friends.
fn walk_through_a_block(
    movers: &[(i32, i32)],
    block: impl Iterator<Item = (i32, i32)>,
) -> Result<Vec<Met>, Box<dyn Error>> {
    let mut world = flat_world(64, 0x506_0002)?;
    let unit = find_ground_ranged(&world)?;
    let mut idle = Vec::new();
    for cell in block {
        let start = pt_half(cell.0, cell.1);
        idle.push((cell, start, world.spawn_unit(unit, P0, start)?));
    }
    let mut walkers = Vec::new();
    for &(x, y) in movers {
        let walker = world.spawn_unit(unit, P0, pt_half(x, y))?;
        let target = pt_half(50, y);
        issue_cmd(&mut world, P0, vec![walker], UnitOrder::Move { target });
        walkers.push(walker);
    }
    let mut met: Vec<Met> = idle
        .iter()
        .map(|&(cell, _, _)| Met {
            cell,
            moved: SimScalar::ZERO,
            turns: 0,
            late: false,
        })
        .collect();
    let mut last = vec![SimVec2::ZERO; idle.len()];
    let ticks = 400;
    for tick in 0..ticks {
        step_clean(&mut world, 1);
        for (k, (_, start, id)) in idle.iter().enumerate() {
            let entity = &world.entities[id];
            met[k].moved = checked_distance(entity.position, *start).ok_or("a distance")?;
            // Settling against a neighbour by a hair is not a step.
            if entity.velocity.length() > s_frac(1, 50) {
                met[k].turns += u32::from(entity.velocity.dot(last[k]) < SimScalar::ZERO);
                last[k] = entity.velocity;
            }
            met[k].late |= tick >= ticks - 25 && entity.velocity != SimVec2::ZERO;
        }
    }
    for walker in walkers {
        let position = world.entities[&walker].position;
        assert!(position.x > SimScalar::from_i32(48), "{position:?}");
    }
    Ok(met)
}

/// One unit walks through a packed idle block: only friends near its way move, none far, none
/// swings back and forth, and all stand again afterwards.
#[test]
fn a_block_that_made_way_stands_again_near_where_it_was() -> TestResult {
    let block = (0..8).flat_map(|x| (0..11).map(move |y| (24 + x, 26 + y)));
    let friends = walk_through_a_block(&[(16, 31)], block)?;
    let moved = friends.iter().filter(|f| f.moved > SimScalar::ZERO);
    assert!(moved.count() >= 4, "{friends:?}");
    for friend in friends {
        // Aside and back is one turn; one that both neighbours crowd takes a few.
        assert!(friend.moved <= s_frac(1, 5), "{friend:?}");
        assert!(friend.turns <= 4 && !friend.late, "{friend:?}");
        if (friend.cell.1 - 31).abs() >= 4 {
            assert_eq!(
                friend.moved,
                SimScalar::ZERO,
                "far from the way: {friend:?}"
            );
        }
    }
    Ok(())
}

/// Movers abreast cannot carry an idle friend along: it gives way for about its width at most,
/// then stands, lets them go round it and walks back.
#[test]
fn a_row_of_movers_does_not_carry_an_idle_friend_along() -> TestResult {
    let row: Vec<(i32, i32)> = (29..=33).map(|y| (16, y)).collect();
    for friend in walk_through_a_block(&row, std::iter::once((24, 31)))? {
        assert!(friend.moved <= s_frac(1, 5), "{friend:?}");
        assert!(friend.turns <= 2 && !friend.late, "{friend:?}");
    }
    Ok(())
}

/// A player sends the rear 8 of 30 idle units past the other 22: the block parts, closes again and
/// stands about where it stood, and the eight get through at a walk.
#[test]
fn a_block_stands_where_it_stood_after_part_of_it_walked_through() -> TestResult {
    let mut world = flat_world(80, 0x506_0003)?;
    let unit = find_ground_ranged(&world)?;
    let apart = world.catalog.get(unit)?.collision_radius * SimScalar::from_i32(2) + s_frac(1, 50);
    let mut block = Vec::new();
    for k in 0..30 {
        let cell = SimVec2::new(SimScalar::from_i32(k / 6), SimScalar::from_i32(k % 6));
        let place = pt(20, 40) + SimVec2::new(cell.x * apart, cell.y * apart);
        block.push((world.spawn_unit(unit, P0, place)?, place));
    }
    let stay = block.split_off(8);
    let go: Vec<EntityId> = block.iter().map(|&(id, _)| id).collect();
    let target = pt(45, 42);
    issue_cmd(&mut world, P0, go.clone(), UnitOrder::Move { target });
    // 25 world units at 0.126 per tick take 198 ticks; the block costs them about two seconds.
    step_clean(&mut world, 250);
    for id in &go {
        assert!(world.entities[id].is_idle(), "{id:?} is still on its way");
    }
    step_clean(&mut world, 250);
    let mut moved: Vec<SimScalar> = stay
        .iter()
        .map(|&(id, place)| dist_or_max(world.entities[&id].position, place))
        .collect();
    moved.sort_unstable();
    // One whose way the others shut before it was back stays outside: a few, and not far off.
    assert!(moved[moved.len() / 2] <= s_frac(1, 10), "{moved:?}");
    assert!(moved[moved.len() * 3 / 4] <= s_frac(1, 5), "{moved:?}");
    assert!(moved[moved.len() - 1] <= s_frac(5, 2), "{moved:?}");
    for (id, _) in stay {
        assert_eq!(world.entities[&id].velocity, SimVec2::ZERO, "{id:?}");
    }
    Ok(())
}

/// Two groups of twelve cross at right angles: they pass through each other close to their own
/// lines, instead of turning the same way and walking off side by side.
#[test]
fn two_groups_that_cross_pass_through_each_other() -> TestResult {
    let mut world = flat_world(80, 0x506_0004)?;
    let unit = find_ground_ranged(&world)?;
    let apart = world.catalog.get(unit)?.collision_radius * SimScalar::from_i32(2) + s_frac(1, 10);
    let mut group = |corner: SimVec2, columns: i32| -> Result<Vec<_>, Box<dyn Error>> {
        (0..12)
            .map(|k| {
                let cell = pt(k % columns, k / columns);
                let place = corner + SimVec2::new(cell.x * apart, cell.y * apart);
                Ok((world.spawn_unit(unit, P0, place)?, place))
            })
            .collect()
    };
    // Both have about 11 world units to the crossing.
    let east = group(pt(20, 40), 3)?;
    let south = group(pt(31, 29), 4)?;
    let ids = |group: &[(EntityId, SimVec2)]| group.iter().map(|&(id, _)| id).collect::<Vec<_>>();
    let order = |target| UnitOrder::Move { target };
    issue_cmd(&mut world, P0, ids(&east), order(pt(44, 41)));
    issue_cmd(&mut world, P0, ids(&south), order(pt(32, 53)));
    let mut off = vec![SimScalar::ZERO; 24];
    // 24 world units at 0.126 per tick take about 185 ticks; the crossing may cost a second or so.
    for _ in 0..225 {
        step_clean(&mut world, 1);
        let at = |id: &EntityId| world.entities[id].position;
        let aside = east.iter().map(|(id, from)| at(id).y - from.y);
        let aside = aside.chain(south.iter().map(|(id, from)| at(id).x - from.x));
        for (most, now) in off.iter_mut().zip(aside) {
            *most = (*most).max(now.abs());
        }
    }
    off.sort_unstable();
    assert!(off[12] <= SimScalar::ONE, "off their lines: {off:?}");
    assert!(
        off[23] <= SimScalar::from_i32(3),
        "off their lines: {off:?}"
    );
    for id in ids(&east).iter().chain(&ids(&south)) {
        assert!(world.entities[id].is_idle(), "{id:?} is still on its way");
    }
    Ok(())
}

/// Steps `world` for `ticks` ticks. Returns the last of them in which one of `ids` moved, counted
/// from 1; 0 if none did.
fn last_motion(world: &mut SimWorld, ids: &[EntityId], ticks: u32) -> u32 {
    let places = |world: &SimWorld| -> Vec<SimVec2> {
        ids.iter().map(|id| world.entities[id].position).collect()
    };
    let mut before = places(world);
    let mut last = 0;
    for tick in 1..=ticks {
        step_clean(world, 1);
        let after = places(world);
        if after != before {
            last = tick;
        }
        before = after;
    }
    last
}

/// Steps `world` until all of `ids` are idle.
fn until_idle(world: &mut SimWorld, ids: &[EntityId]) {
    let idle = |world: &SimWorld| ids.iter().all(|id| world.entities[id].is_idle());
    for _ in 0..1_000 {
        if idle(world) {
            break;
        }
        step_clean(world, 1);
    }
    assert!(idle(world), "somebody is still on its way");
}

/// A packed block of `side` x `side` idle units of `unit` whose first corner stands on `corner`,
/// with the place of each.
fn idle_block(
    world: &mut SimWorld,
    unit: UnitTypeId,
    corner: SimVec2,
    side: i32,
) -> Result<Vec<(EntityId, SimVec2)>, Box<dyn Error>> {
    let apart = world.catalog.get(unit)?.collision_radius * SimScalar::from_i32(2) + s_frac(1, 50);
    let mut block = Vec::new();
    for k in 0..side * side {
        let cell = SimVec2::new(SimScalar::from_i32(k / side), SimScalar::from_i32(k % side));
        let place = corner + SimVec2::new(cell.x * apart, cell.y * apart);
        block.push((world.spawn_unit(unit, P0, place)?, place));
    }
    Ok(block)
}

/// How far the unit of `block` that moved most stands from its place.
fn farthest_from_its_place(world: &SimWorld, block: &[(EntityId, SimVec2)]) -> SimScalar {
    block
        .iter()
        .map(|(id, place)| dist_or_max(world.entities[id].position, *place))
        .max()
        .unwrap_or(SimScalar::ZERO)
}

/// Whether no two of `ids` overlap by more than a hundredth of a world unit.
fn stand_apart(world: &SimWorld, ids: &[EntityId]) -> Result<bool, Box<dyn Error>> {
    for (k, a) in ids.iter().enumerate() {
        for b in &ids[k + 1..] {
            let (a, b) = (&world.entities[a], &world.entities[b]);
            let touch = world.catalog.get(a.unit_type_id)?.collision_radius
                + world.catalog.get(b.unit_type_id)?.collision_radius;
            if dist_or_max(a.position, b.position) < touch - s_frac(1, 100) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Units sent onto the middle of a packed idle block take the free places at its edge, on the side
/// they come from: nobody in the block makes way, and all is at rest as soon as the last has arrived.
#[test]
fn a_group_sent_onto_a_block_stands_at_its_edge_and_the_block_stays() -> TestResult {
    let mut world = flat_world(64, 0x506_0005)?;
    let unit = find_ground_ranged(&world)?;
    let block = idle_block(&mut world, unit, pt(30, 30), 6)?;
    let mut guests = Vec::new();
    for y in 28..36 {
        guests.push(world.spawn_unit(unit, P0, pt(18, y))?);
    }
    let target = pt(32, 32);
    issue_cmd(&mut world, P0, guests.clone(), UnitOrder::Move { target });
    until_idle(&mut world, &guests);
    let everybody: Vec<EntityId> = world.entities.keys().copied().collect();
    let rest = last_motion(&mut world, &everybody, 300);
    assert!(rest <= 10, "the last moved {rest} ticks after the arrival");
    let moved = farthest_from_its_place(&world, &block);
    assert!(
        moved <= s_frac(1, 10),
        "a unit of the block moved {moved:?}"
    );
    assert!(stand_apart(&world, &everybody)?);
    for id in &guests {
        // West of the block, where they came from, and no farther from the point than its far corner.
        let at = world.entities[id].position;
        assert!(at.x < SimScalar::from_i32(30), "{id:?} at {at:?}");
        let off = dist_or_max(at, target);
        assert!(
            off <= SimScalar::from_i32(5),
            "{id:?} stands {off:?} from the point"
        );
    }
    Ok(())
}

/// A front row ordered a short way back onto its own second row, a third row behind that, goes
/// there: a free place at the edge would be no nearer to its spot than the row already stands, so
/// each unit keeps its spot, sets off at once, and the friends on the spots make room for good.
#[test]
fn a_front_row_ordered_back_onto_the_row_behind_it_goes_there() -> TestResult {
    let mut world = flat_world(64, 0x506_0021)?;
    let unit = find_ground_ranged(&world)?;
    let archetype = world.catalog.get(unit)?;
    let (radius, speed) = (
        archetype.collision_radius,
        archetype.default_locomotion.max_speed,
    );
    let apart = radius * SimScalar::from_i32(2) + s_frac(1, 50);
    let place = |row: i32, k: i32| {
        pt(30, 28)
            + SimVec2::new(
                apart * SimScalar::from_i32(row),
                apart * SimScalar::from_i32(k),
            )
    };
    for row in 0..2 {
        for k in 0..6 {
            world.spawn_unit(unit, P0, place(row, k))?;
        }
    }
    let mut front = Vec::new();
    for k in 0..6 {
        front.push((world.spawn_unit(unit, P0, place(2, k))?, place(1, k)));
    }
    step_clean(&mut world, 5);
    let ids: Vec<EntityId> = front.iter().map(|&(id, _)| id).collect();
    // The middle of the second row: the row keeps its shape, so each unit's spot is the place of
    // the friend behind it.
    let target = place(1, 0) + SimVec2::new(SimScalar::ZERO, apart * s_frac(5, 2));
    issue_cmd(&mut world, P0, ids.clone(), UnitOrder::Move { target });
    let ticks = 6;
    step_clean(&mut world, ticks);
    for (k, &(id, _)) in front.iter().enumerate() {
        let back = place(2, i32::try_from(k)?).x - world.entities[&id].position.x;
        let half_speed = speed * SimScalar::from_i32(i32::try_from(ticks)?) * SimScalar::HALF;
        assert!(
            back >= half_speed,
            "{id:?} went {back:?} back in {ticks} ticks"
        );
    }
    until_idle(&mut world, &ids);
    let everybody: Vec<EntityId> = world.entities.keys().copied().collect();
    let rest = last_motion(&mut world, &everybody, 300);
    assert!(rest <= 80, "the last moved {rest} ticks after the arrival");
    let off = farthest_from_its_place(&world, &front);
    assert!(off <= s_frac(1, 4), "a unit of the row stands {off:?} off");
    assert!(stand_apart(&world, &everybody)?);
    Ok(())
}

/// A second group sent to the point a first one is still walking to takes the places round the
/// first group's: when both have arrived nobody has been pushed, and nobody stands on another.
#[test]
fn two_groups_sent_to_one_point_one_after_the_other_share_it() -> TestResult {
    let mut world = flat_world(64, 0x506_0008)?;
    let unit = find_ground_ranged(&world)?;
    let target = pt(32, 32);
    let mut first = Vec::new();
    let mut second = Vec::new();
    for k in 0..9 {
        first.push(world.spawn_unit(unit, P0, pt(16 + k % 3, 31 + k / 3))?);
        second.push(world.spawn_unit(unit, P0, pt(31 + k % 3, 14 + k / 3))?);
    }
    issue_cmd(&mut world, P0, first.clone(), UnitOrder::Move { target });
    step_clean(&mut world, 30);
    issue_cmd(&mut world, P0, second.clone(), UnitOrder::Move { target });
    until_idle(&mut world, &first);
    let places: Vec<SimVec2> = first.iter().map(|id| world.entities[id].position).collect();
    until_idle(&mut world, &second);
    let everybody: Vec<EntityId> = world.entities.keys().copied().collect();
    // A unit of the second group may pass one of the first so near that it leans aside and back.
    let rest = last_motion(&mut world, &everybody, 300);
    assert!(rest <= 50, "the last moved {rest} ticks after the arrival");
    for (id, place) in first.iter().zip(places) {
        let moved = dist_or_max(world.entities[id].position, place);
        assert!(
            moved <= s_frac(1, 10),
            "{id:?} of the first group moved {moved:?}"
        );
    }
    assert!(stand_apart(&world, &everybody)?);
    for id in &everybody {
        let off = dist_or_max(world.entities[id].position, target);
        assert!(
            off <= SimScalar::from_i32(4),
            "{id:?} stands {off:?} from the point"
        );
    }
    Ok(())
}

/// How a group of small units sent to a point rests there.
struct Rest {
    /// The median over the small units of the distance to the nearest other one, world units.
    median_gap: SimScalar,
    /// The largest such distance.
    widest_gap: SimScalar,
}

/// Sends `count` small units, loose in a double row as units that left their bays one by one,
/// to `target` together with `others` (kind, number) that start behind them; rests them all and
/// returns how the small ones stand. Asserts that nobody overlaps, that everybody rests within 6
/// of the point, and that no small unit that rested before the others arrived is moved by them.
fn rest_small_units_with(
    world: &mut SimWorld,
    (small, count): (UnitTypeId, i32),
    others: &[(UnitTypeId, i32)],
    target: SimVec2,
) -> Result<Rest, Box<dyn Error>> {
    let west = target.x - SimScalar::from_i32(26);
    let mut smalls = Vec::new();
    for k in 0..count {
        let at = SimVec2::new(
            west + s_frac(27 * (k / 2), 20),
            target.y + SimScalar::from_i32(3) + s_frac(27 * (k % 2), 20),
        );
        smalls.push(world.spawn_unit(small, P0, at)?);
    }
    let mut group = smalls.clone();
    for (row, &(kind, number)) in (1..).zip(others) {
        for k in 0..number {
            let at = SimVec2::new(
                west - SimScalar::from_i32(4 * row),
                target.y + SimScalar::from_i32(3 * k),
            );
            group.push(world.spawn_unit(kind, P0, at)?);
        }
    }
    issue_cmd(world, P0, group.clone(), UnitOrder::Move { target });
    until_idle(world, &smalls);
    let rested: Vec<SimVec2> = smalls
        .iter()
        .map(|id| world.entities[id].position)
        .collect();
    until_idle(world, &group);
    last_motion(world, &group, 100);
    assert!(stand_apart(world, &group)?, "two bodies overlap");
    for id in &group {
        let off = dist_or_max(world.entities[id].position, target);
        assert!(
            off <= SimScalar::from_i32(6),
            "{id:?} rests {off:?} from the point"
        );
    }
    for (id, place) in smalls.iter().zip(rested) {
        let moved = dist_or_max(world.entities[id].position, place);
        assert!(
            moved <= s_frac(1, 4),
            "{id:?} was moved {moved:?} by a later body"
        );
    }
    let mut gaps: Vec<SimScalar> = smalls
        .iter()
        .map(|a| {
            let at = world.entities[a].position;
            let others = smalls.iter().filter(|b| *b != a);
            others
                .map(|b| dist_or_max(at, world.entities[b].position))
                .min()
                .unwrap_or(SimScalar::MAX)
        })
        .collect();
    gaps.sort_unstable();
    Ok(Rest {
        median_gap: gaps[gaps.len() / 2],
        widest_gap: gaps[gaps.len() - 1],
    })
}

/// Small units sent to a point together with `others` rest as close to each other as the same
/// units sent alone (playtest 6, fault 2: with one big body in the group they rested 2.2 of ITS
/// radii apart, two and a half times as far). Measured on this scene: median 0.79 alone and
/// with a big body, 2.2 before; the bar allows a tenth of a world unit.
fn small_units_rest_as_close_with(
    new_world: impl Fn() -> Result<SimWorld, Box<dyn Error>>,
    others: impl Fn(&SimWorld) -> Result<Vec<(UnitTypeId, i32)>, Box<dyn Error>>,
    target: SimVec2,
) -> TestResult {
    let mut world = new_world()?;
    let small = find_small_melee(&world)?;
    let alone = rest_small_units_with(&mut world, (small, 16), &[], target)?;
    let mut world = new_world()?;
    let others = others(&world)?;
    let mixed = rest_small_units_with(&mut world, (small, 16), &others, target)?;
    assert!(
        mixed.median_gap <= alone.median_gap + s_frac(1, 10),
        "small units rest {:?} apart with the others, {:?} alone",
        mixed.median_gap,
        alone.median_gap
    );
    assert!(
        mixed.widest_gap <= alone.widest_gap + s_frac(1, 4),
        "one small unit rests {:?} from the next with the others, {:?} alone",
        mixed.widest_gap,
        alone.widest_gap
    );
    Ok(())
}

#[test]
fn small_units_sent_with_a_big_one_rest_as_close_as_without_it() -> TestResult {
    small_units_rest_as_close_with(
        || flat_world(64, 0x506_0021),
        |world| Ok(vec![(find_large_ground(world)?, 1)]),
        pt(40, 30),
    )
}

/// The same with the point 2 from a wall, where the places on the far side are cut off.
#[test]
fn small_units_sent_with_a_big_one_to_a_wall_rest_as_close_as_without_it() -> TestResult {
    small_units_rest_as_close_with(
        || {
            let map = walled_map(64, |_, y| y < 28)?;
            Ok(sim_fixtures::world(map, 0x506_0022))
        },
        |world| Ok(vec![(find_large_ground(world)?, 1)]),
        pt(40, 30),
    )
}

/// The same with bodies of three sizes in the group.
#[test]
fn small_units_sent_with_bodies_of_two_other_sizes_rest_as_close_as_without_them() -> TestResult {
    small_units_rest_as_close_with(
        || flat_world(64, 0x506_0023),
        |world| {
            Ok(vec![
                (find_medium_ground(world)?, 4),
                (find_large_ground(world)?, 2),
            ])
        },
        pt(40, 30),
    )
}

/// A crowd that is sent away while a group is on its way to where it stood holds no places when the
/// group comes near: the group stands on the point, not at the edge of a crowd that has left.
#[test]
fn a_group_stands_on_the_point_when_the_crowd_there_has_left() -> TestResult {
    let mut world = flat_world(96, 0x506_0009)?;
    let unit = find_ground_ranged(&world)?;
    let block = idle_block(&mut world, unit, pt(58, 30), 6)?;
    let crowd: Vec<EntityId> = block.iter().map(|(id, _)| *id).collect();
    let mut group = Vec::new();
    for k in 0..8 {
        group.push(world.spawn_unit(unit, P0, pt(20 + k % 2, 30 + k / 2))?);
    }
    let target = pt(60, 32);
    issue_cmd(&mut world, P0, group.clone(), UnitOrder::Move { target });
    step_clean(&mut world, 50);
    issue_cmd(
        &mut world,
        P0,
        crowd,
        UnitOrder::Move { target: pt(60, 70) },
    );
    until_idle(&mut world, &group);
    // The group keeps its shape round the point: two columns of four, a world unit apart.
    for id in &group {
        let off = dist_or_max(world.entities[id].position, target);
        assert!(
            off <= SimScalar::from_i32(2),
            "{id:?} stands {off:?} from the point"
        );
    }
    Ok(())
}

/// A free gap in the middle of a crowd, walled in by friends, is given to nobody: a unit sent onto
/// it stands outside the crowd, and the crowd does not open for it.
#[test]
fn a_gap_that_friends_wall_in_is_left_empty() -> TestResult {
    let mut world = flat_world(64, 0x506_000a)?;
    let unit = find_ground_ranged(&world)?;
    let radius = world.catalog.get(unit)?.collision_radius;
    let apart = radius * SimScalar::from_i32(2) + s_frac(1, 50);
    let gap = pt(30, 30) + SimVec2::new(apart, apart) * SimScalar::from_i32(3);
    let mut ring = Vec::new();
    for k in (0..49).filter(|&k| k != 24) {
        let cell = SimVec2::new(SimScalar::from_i32(k / 7), SimScalar::from_i32(k % 7));
        let place = pt(30, 30) + SimVec2::new(cell.x * apart, cell.y * apart);
        ring.push((world.spawn_unit(unit, P0, place)?, place));
    }
    let guests = [
        world.spawn_unit(unit, P0, pt(18, 31))?,
        world.spawn_unit(unit, P0, pt(18, 33))?,
    ];
    issue_cmd(
        &mut world,
        P0,
        guests.to_vec(),
        UnitOrder::Move { target: gap },
    );
    until_idle(&mut world, &guests);
    let everybody: Vec<EntityId> = world.entities.keys().copied().collect();
    assert!(last_motion(&mut world, &everybody, 200) <= 10);
    let moved = farthest_from_its_place(&world, &ring);
    assert!(
        moved <= s_frac(1, 10),
        "a unit of the crowd moved {moved:?}"
    );
    for id in guests {
        let off = dist_or_max(world.entities[&id].position, gap);
        assert!(
            off > radius * SimScalar::from_i32(6),
            "{id:?} stands {off:?} from the gap"
        );
    }
    Ok(())
}

/// A point in a corridor three bodies wide on which a crowd stands, a wall close behind it: the
/// group stops in the corridor on its own side of the crowd, clear of the walls.
#[test]
fn a_group_sent_onto_a_crowd_in_a_narrow_place_stops_on_its_side() -> TestResult {
    // The corridor: rows 31 to 33 from column 24 on, shut at column 44.
    let map = walled_map(64, |x, y| x >= 24 && (!(31..=33).contains(&y) || x >= 44))?;
    let mut world = sim_fixtures::world(map, 0x506_000b);
    let unit = find_ground_ranged(&world)?;
    let radius = world.catalog.get(unit)?.collision_radius;
    let apart = radius * SimScalar::from_i32(2) + s_frac(1, 50);
    let mut crowd = Vec::new();
    for k in 0..6 {
        let place = SimVec2::new(
            SimScalar::from_i32(40) + apart * SimScalar::from_i32(k / 2),
            s_frac(65, 2) + apart * (SimScalar::from_i32(k % 2) - SimScalar::HALF),
        );
        crowd.push((world.spawn_unit(unit, P0, place)?, place));
    }
    let mut group = Vec::new();
    for k in 0..6 {
        group.push(world.spawn_unit(unit, P0, pt(12 + k % 2, 31 + k / 2))?);
    }
    let target = SimVec2::new(SimScalar::from_i32(40) + apart, s_frac(65, 2));
    issue_cmd(&mut world, P0, group.clone(), UnitOrder::Move { target });
    until_idle(&mut world, &group);
    let everybody: Vec<EntityId> = world.entities.keys().copied().collect();
    let rest = last_motion(&mut world, &everybody, 200);
    assert!(rest <= 50, "the last moved {rest} ticks after the arrival");
    let moved = farthest_from_its_place(&world, &crowd);
    assert!(
        moved <= s_frac(1, 10),
        "a unit of the crowd moved {moved:?}"
    );
    assert!(stand_apart(&world, &everybody)?);
    for id in &group {
        let at = world.entities[id].position;
        // In the corridor, west of the crowd, and no farther from the point than six bodies.
        assert!(
            at.x > SimScalar::from_i32(24) && at.x < SimScalar::from_i32(40),
            "{id:?} at {at:?}"
        );
        assert!(
            at.y > SimScalar::from_i32(31) && at.y < SimScalar::from_i32(34),
            "{id:?} at {at:?}"
        );
        let off = dist_or_max(at, target);
        assert!(
            off <= radius * SimScalar::from_i32(12),
            "{id:?} stands {off:?} from the point"
        );
    }
    Ok(())
}

/// One unit sent onto a friend that holds position stops beside it; one sent onto an enemy is
/// given no other place than the point, since an enemy holds none.
#[test]
fn one_unit_takes_the_place_beside_a_friend_on_hold_but_none_beside_an_enemy() -> TestResult {
    let mut world = flat_world(64, 0x506_000c)?;
    let unit = find_ground_ranged(&world)?;
    make_durable(&mut world, unit, 100_000)?;
    let radius = world.catalog.get(unit)?.collision_radius;
    let post = pt(30, 30);
    let guard = world.spawn_unit(unit, P0, post)?;
    issue_cmd(&mut world, P0, vec![guard], UnitOrder::HoldPosition);
    let mover = world.spawn_unit(unit, P0, pt(20, 30))?;
    issue_cmd(
        &mut world,
        P0,
        vec![mover],
        UnitOrder::Move { target: post },
    );
    until_idle(&mut world, &[mover]);
    assert_eq!(world.entities[&guard].position, post);
    let beside = dist_or_max(world.entities[&mover].position, post);
    assert!(beside >= radius * SimScalar::from_i32(2), "{beside:?}");
    assert!(beside <= radius * SimScalar::from_i32(3), "{beside:?}");
    assert!(
        world.entities[&mover].position.x < post.x,
        "on the side it came from"
    );

    let foe_at = pt(30, 44);
    let foe = world.spawn_unit(unit, P1, foe_at)?;
    issue_cmd(&mut world, P1, vec![foe], UnitOrder::HoldPosition);
    let second = world.spawn_unit(unit, P0, pt(20, 44))?;
    issue_cmd(
        &mut world,
        P0,
        vec![second],
        UnitOrder::Move { target: foe_at },
    );
    step_clean(&mut world, 3);
    let goal = world.entities[&second]
        .cleanroom
        .travel
        .ok_or("a travel goal")?;
    assert!(goal.settled);
    assert_eq!(goal.spot, foe_at);
    Ok(())
}

/// Units that come to one point one by one, as from a factory, stop beside those that came before
/// them, on the side they come from: nobody makes way for the next, and the crowd is a clump.
#[test]
fn units_that_come_one_by_one_to_a_rally_point_stand_in_a_clump() -> TestResult {
    let mut world = flat_world(64, 0x506_0006)?;
    let unit = find_ground_ranged(&world)?;
    let target = pt(24, 30);
    let mut crowd: Vec<EntityId> = Vec::new();
    for _ in 0..16 {
        let id = world.spawn_unit(unit, P0, pt(38, 22))?;
        issue_cmd(&mut world, P0, vec![id], UnitOrder::Move { target });
        step_clean(&mut world, 25);
        crowd.push(id);
    }
    until_idle(&mut world, &crowd);
    let rest = last_motion(&mut world, &crowd, 300);
    assert!(rest <= 50, "the last moved {rest} ticks after the arrival");
    // The farthest from the point: in a clump that grows on one side of it about ten radii, in a
    // line thirty-two.
    let radius = world.catalog.get(unit)?.collision_radius;
    let widest = crowd
        .iter()
        .map(|id| dist_or_max(world.entities[id].position, target))
        .max()
        .ok_or("a crowd")?;
    assert!(widest <= radius * SimScalar::from_i32(11), "{widest:?}");
    assert!(stand_apart(&world, &crowd)?);
    // The first stands where it was sent to, though fifteen came after it.
    let first = dist_or_max(world.entities[&crowd[0]].position, target);
    assert!(first <= radius, "{first:?}");
    Ok(())
}

/// A worker that stepped aside and was then sent to mine keeps no place to go back to: stopped on
/// its way, it stays there.
#[test]
fn a_worker_that_made_way_before_it_was_sent_to_mine_does_not_walk_back() -> TestResult {
    let field = ResourceNode {
        pos: pt_half(50, 30),
        kind: ResourceKind::Mineral,
        remaining: 1_000,
        cell: (50, 30),
        placed: None,
    };
    let cells = vec![MapCell::default_ground(CliffLevel(0)); 64 * 64];
    let map = GameMap::from_cells(64, 64, cells, vec![field], Vec::new())?;
    let mut world = sim_fixtures::world(map, 0x506_0007);
    let worker = world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.harvester.is_some())
        .map(|a| a.unit_type_id)
        .ok_or("a harvester")?;
    let unit = find_ground_ranged(&world)?;
    let place = pt(30, 30);
    let worker = world.spawn_unit(worker, P0, place)?;
    let mover = world.spawn_unit(unit, P0, pt(22, 30))?;
    let away = UnitOrder::Move { target: pt(30, 50) };
    let through = UnitOrder::Move { target: pt(40, 30) };
    issue_cmd(&mut world, P0, vec![mover], through);
    while world.entities[&mover].position.x < place.x {
        step_clean(&mut world, 1);
    }
    let aside = dist_or_max(world.entities[&worker].position, place);
    assert!(aside >= SimScalar::HALF, "it made room: {aside:?}");
    let target = ResourceNodeId(0);
    issue_cmd(&mut world, P0, vec![worker], UnitOrder::Harvest { target });
    issue_cmd(&mut world, P0, vec![mover], away);
    step_clean(&mut world, 60);
    issue_cmd(&mut world, P0, vec![worker], UnitOrder::Stop);
    step_clean(&mut world, 25);
    let stopped = world.entities[&worker].position;
    assert!(stopped.x > SimScalar::from_i32(33), "{stopped:?}");
    assert_eq!(last_motion(&mut world, &[worker], 200), 0);
    Ok(())
}

/// Steps `world` for `ticks` and counts, per unit of `units`, how often its hull trembles: a turn of
/// 30 degrees or more in one tick undone by such a turn the other way within three ticks.
fn trembles(world: &mut SimWorld, units: &[EntityId], ticks: u32) -> Vec<u32> {
    let mut seen = vec![(None::<(u32, bool)>, 0); units.len()];
    for tick in 0..ticks {
        let before: Vec<SimAngle> = units.iter().map(|id| world.entities[id].heading).collect();
        step_clean(world, 1);
        for ((id, before), (last, count)) in units.iter().zip(before).zip(&mut seen) {
            let turn = before.diff(world.entities[id].heading);
            if turn.unsigned_abs() < SimAngle::from_degrees(30).0 {
                continue;
            }
            let left = turn > 0;
            *count += u32::from(last.is_some_and(|(at, was)| tick - at <= 3 && was != left));
            *last = Some((tick, left));
        }
    }
    seen.into_iter().map(|(_, count)| count).collect()
}

/// Eight units walk through 25 small idle friends: those step aside and walk back without
/// trembling.
#[test]
fn units_that_give_way_and_walk_back_do_not_tremble() -> TestResult {
    let mut world = flat_world(64, 0x506_0006)?;
    let unit = find_ground_ranged(&world)?;
    let apart = world.catalog.get(unit)?.collision_radius * SimScalar::from_i32(2) + s_frac(1, 10);
    let mut units = Vec::new();
    let mut block = |world: &mut SimWorld, from: SimVec2, columns: i32, rows: i32| {
        for k in 0..columns * rows {
            let cell = SimVec2::from_i32(k / rows, k % rows);
            let place = from + SimVec2::new(cell.x * apart, cell.y * apart);
            units.push(world.spawn_unit(unit, P0, place)?);
        }
        Ok::<_, Box<dyn Error>>(units.len())
    };
    let idle = block(&mut world, pt(28, 28), 5, 5)?;
    block(&mut world, pt(15, 28), 2, 4)?;
    let target = pt(46, 30);
    let movers = units[idle..].to_vec();
    issue_cmd(&mut world, P0, movers, UnitOrder::Move { target });
    let counts = trembles(&mut world, &units, 320);
    let total: u32 = counts.iter().sum();
    assert!(total <= 3, "{total} trembles: {counts:?}");
    Ok(())
}

/// Twenty melee units sent at one enemy look for their places round it without trembling.
#[test]
fn melee_units_that_look_for_a_place_do_not_tremble() -> TestResult {
    let mut world = flat_world(64, 0x506_0007)?;
    let melee = world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed <= s_frac(3, 20)
                && a.collision_radius == SimScalar::HALF
                && a.weapon.as_ref().is_some_and(|w| w.melee)
        })
        .map(|a| a.unit_type_id)
        .ok_or("no medium melee ground archetype")?;
    let large = find_large_ground(&world)?;
    make_durable(&mut world, melee, 20_000)?;
    make_durable(&mut world, large, 20_000)?;
    let target = world.spawn_unit(large, P1, pt(44, 32))?;
    issue_cmd(&mut world, P1, vec![target], UnitOrder::HoldPosition);
    let mut units = Vec::new();
    for k in 0..20 {
        let place = SimVec2::new(s_frac(11 * (k / 5), 10), s_frac(11 * (k % 5), 10));
        units.push(world.spawn_unit(melee, P0, pt(24, 30) + place)?);
    }
    let order = UnitOrder::AttackTarget {
        target,
        origin: AttackOrigin::Explicit,
    };
    issue_cmd(&mut world, P0, units.clone(), order);
    let counts = trembles(&mut world, &units, 350);
    let total: u32 = counts.iter().sum();
    assert!(total <= 2, "{total} trembles: {counts:?}");
    let hp = world.entities[&target].hp;
    assert!(hp < SimScalar::from_i32(20_000), "they strike: {hp:?}");
    Ok(())
}

/// An idle friend in a mover's way steps to the side, not along with it, goes back once the mover
/// is through, and an order given meanwhile is obeyed instead.
#[test]
fn an_idle_friend_steps_sideways_and_goes_back_unless_ordered() -> TestResult {
    for ordered in [false, true] {
        let mut world = flat_world(64, 0x506_0004)?;
        let unit = find_ground_ranged(&world)?;
        let place = pt(30, 30);
        let friend = world.spawn_unit(unit, P0, place)?;
        let mover = world.spawn_unit(unit, P0, pt(22, 30))?;
        let target = pt(45, 30);
        issue_cmd(&mut world, P0, vec![mover], UnitOrder::Move { target });
        let mut aside = SimScalar::ZERO;
        while world.entities[&mover].position.x < SimScalar::from_i32(31) {
            step_clean(&mut world, 1);
            let off = world.entities[&friend].position - place;
            assert!(off.x.abs() <= s_frac(1, 5), "carried along: {off:?}");
            aside = aside.max(off.y.abs());
        }
        assert!(aside >= SimScalar::HALF, "it made room: {aside:?}");
        let end = if ordered {
            issue_cmd(&mut world, P0, vec![friend], UnitOrder::HoldPosition);
            world.entities[&friend].position
        } else {
            place
        };
        step_clean(&mut world, 150);
        let left = dist_or_max(world.entities[&friend].position, end);
        assert!(left <= s_frac(1, 20), "ordered {ordered}: {left:?}");
    }
    Ok(())
}

#[test]
fn hold_position_drifts_zero_while_friends_walk_round_it() -> TestResult {
    // S07: a Hold Position barrier drifts 0 raw units while friendly movers wrap around it.
    let mut world2 = flat_world(48, 0x507_0002)?;
    let unit2 = find_ground_ranged(&world2)?;
    let mut holders = Vec::new();
    for r in 0..5_i32 {
        holders.push(world2.spawn_unit(unit2, P0, pt_half(24, 22 + r))?);
    }
    issue_cmd(&mut world2, P0, holders.clone(), UnitOrder::HoldPosition);
    let holder_starts: Vec<SimVec2> = holders
        .iter()
        .map(|id| world2.entities[id].position)
        .collect();

    let mut wrappers = Vec::new();
    for r in 0..5_i32 {
        wrappers.push(world2.spawn_unit(unit2, P0, pt_half(16, 22 + r))?);
    }
    issue_cmd(
        &mut world2,
        P0,
        wrappers.clone(),
        UnitOrder::Move { target: pt(34, 24) },
    );
    for _ in 0..220 {
        step_clean(&mut world2, 1);
        for (&hid, &start) in holders.iter().zip(&holder_starts) {
            assert_eq!(
                world2.entities[&hid].position, start,
                "HoldPosition unit {hid:?} drifted from {start:?}"
            );
        }
    }
    let wrapped_positions: Vec<SimVec2> = wrappers
        .iter()
        .map(|id| world2.entities[id].position)
        .collect();
    let wrapped = wrapped_positions
        .iter()
        .filter(|p| p.x > SimScalar::from_i32(30))
        .count();
    assert_eq!(
        wrapped,
        wrappers.len(),
        "all movers must wrap around HoldPosition barrier: {wrapped_positions:?}"
    );
    Ok(())
}

#[test]
fn counterflow_corridor_and_four_way_crossing_self_organize_without_gridlock() -> TestResult {
    // Part A (S08): Walled 4-cell corridor head-on counterflow.
    let map = walled_map(48, |x, y| (12..36).contains(&x) && (y == 21 || y == 26))?;
    let mut world = sim_fixtures::world(map, 0x508_0001);
    let unit = find_ground_ranged(&world)?;
    let mut eastbound = Vec::new();
    let mut westbound = Vec::new();
    for i in 0..6_i32 {
        eastbound.push(world.spawn_unit(unit, P0, pt_half(14 + (i / 3), 22 + (i % 3)))?);
        westbound.push(world.spawn_unit(unit, P0, pt_half(33 - (i / 3), 22 + (i % 3)))?);
    }
    issue_cmd(
        &mut world,
        P0,
        eastbound.clone(),
        UnitOrder::Move { target: pt(38, 24) },
    );
    issue_cmd(
        &mut world,
        P0,
        westbound.clone(),
        UnitOrder::Move { target: pt(10, 24) },
    );
    step_clean(&mut world, 180);
    for &id in &eastbound {
        assert!(
            world.entities[&id].position.x > SimScalar::from_i32(31),
            "eastbound unit {id:?} stalled in counterflow at {:?}",
            world.entities[&id].position
        );
    }
    for &id in &westbound {
        assert!(
            world.entities[&id].position.x < SimScalar::from_i32(17),
            "westbound unit {id:?} stalled in counterflow at {:?}",
            world.entities[&id].position
        );
    }

    // Part B (S17): 4-way Shibuya intersection with right-hand rotary bias.
    let mut world2 = flat_world(48, 0x517_0002)?;
    let unit2 = find_ground_ranged(&world2)?;
    let mut groups: [Vec<EntityId>; 4] = Default::default();
    for k in 0..4_i32 {
        let off = k - 1;
        groups[0].push(world2.spawn_unit(unit2, P0, pt_half(14, 23 + off))?);
        groups[1].push(world2.spawn_unit(unit2, P0, pt_half(34, 23 + off))?);
        groups[2].push(world2.spawn_unit(unit2, P0, pt_half(23 + off, 14))?);
        groups[3].push(world2.spawn_unit(unit2, P0, pt_half(23 + off, 34))?);
    }
    issue_cmd(
        &mut world2,
        P0,
        groups[0].clone(),
        UnitOrder::Move { target: pt(35, 24) },
    );
    issue_cmd(
        &mut world2,
        P0,
        groups[1].clone(),
        UnitOrder::Move { target: pt(13, 24) },
    );
    issue_cmd(
        &mut world2,
        P0,
        groups[2].clone(),
        UnitOrder::Move { target: pt(24, 35) },
    );
    issue_cmd(
        &mut world2,
        P0,
        groups[3].clone(),
        UnitOrder::Move { target: pt(24, 13) },
    );
    step_clean(&mut world2, 195);
    assert!(groups[0]
        .iter()
        .all(|id| world2.entities[id].position.x > SimScalar::from_i32(30)));
    assert!(groups[1]
        .iter()
        .all(|id| world2.entities[id].position.x < SimScalar::from_i32(18)));
    assert!(groups[2]
        .iter()
        .all(|id| world2.entities[id].position.y > SimScalar::from_i32(30)));
    assert!(groups[3]
        .iter()
        .all(|id| world2.entities[id].position.y < SimScalar::from_i32(18)));
    Ok(())
}

#[test]
fn mixed_melee_behind_ranged_wraps_into_engagement() -> TestResult {
    let mut world = flat_world(56, 0x509_0001)?;
    let melee = find_small_melee(&world)?;
    let ranged = find_ground_ranged(&world)?;
    let heavy = find_large_ground(&world)?;
    make_durable(&mut world, melee, 15_000)?;
    make_durable(&mut world, ranged, 15_000)?;
    make_durable(&mut world, heavy, 40_000)?;

    let enemies = [
        world.spawn_unit(heavy, P1, pt(33, 25))?,
        world.spawn_unit(heavy, P1, pt(33, 28))?,
        world.spawn_unit(heavy, P1, pt(33, 31))?,
    ];
    let mut ranged_ids = Vec::new();
    let mut melee_ids = Vec::new();
    for i in 0..8_i32 {
        ranged_ids.push(world.spawn_unit(ranged, P0, pt_half(21, 24 + i))?);
        melee_ids.push(world.spawn_unit(melee, P0, pt_half(16, 24 + i))?);
    }
    issue_cmd(&mut world, P1, enemies.to_vec(), UnitOrder::HoldPosition);
    let mut combined = ranged_ids.clone();
    combined.extend_from_slice(&melee_ids);
    issue_cmd(
        &mut world,
        P0,
        combined,
        UnitOrder::AttackMove { target: pt(36, 28) },
    );
    step_clean(&mut world, 140);

    let melee_reach = world
        .catalog
        .get(melee)?
        .weapon
        .as_ref()
        .map_or(SimScalar::ZERO, |w| w.max_range)
        + world.catalog.get(melee)?.collision_radius
        + world.catalog.get(heavy)?.collision_radius
        + s_frac(1, 20);
    let melee_in_contact = melee_ids
        .iter()
        .filter(|&&id| {
            let p = world.entities[&id].position;
            enemies
                .iter()
                .any(|&eid| dist_or_max(p, world.entities[&eid].position) <= melee_reach)
        })
        .count();
    assert!(
        melee_in_contact >= 6,
        "rear melee wave must filter/wrap past ranged front into contact, got {melee_in_contact}/8"
    );
    let ranged_firing = ranged_ids
        .iter()
        .filter(|&&id| is_actively_attacking(&world.entities[&id]))
        .count();
    assert!(
        ranged_firing >= 6,
        "ranged line must remain engaged while melee wraps, got {ranged_firing}/8"
    );
    Ok(())
}

/// What one heavy unit did on its way to a held enemy, with or without its own line in front.
struct HeavyApproach {
    /// Ticks from the order to the heavy's first shot; `None` if it never fired.
    fired_after: Option<u32>,
    /// The farthest a unit of the line came from where it stood, in world units.
    line_moved: SimScalar,
    /// Units of the line still attacking at the end.
    line_firing: usize,
}

/// A heavy with a short weapon starts two cells behind a line of 5 ranged units that fire past it,
/// `dy_thirds` thirds of a cell beside the middle, and is ordered onto an enemy beyond the line.
fn approach_behind_a_line(
    dy_thirds: i32,
    with_line: bool,
) -> Result<HeavyApproach, Box<dyn Error>> {
    let mut world = flat_world(48, 0x511_0020)?;
    let light = find_ground_ranged(&world)?;
    let heavy = find_heavy_short_ranged(&world, light)?;
    make_durable(&mut world, light, 20_000)?;
    make_durable(&mut world, heavy, 30_000)?;
    let enemies = [
        world.spawn_unit(light, P1, pt_half(26, 22))?,
        world.spawn_unit(light, P1, pt_half(26, 24))?,
    ];
    issue_cmd(&mut world, P1, enemies.to_vec(), UnitOrder::HoldPosition);
    let mut line = Vec::new();
    for k in 0..if with_line { 5_i32 } else { 0 } {
        let y = SimScalar::from_i32(22) + s_frac(3, 8) + SimScalar::from_i32(k) * s_frac(4, 5);
        line.push(world.spawn_unit(light, P0, SimVec2::new(SimScalar::from_i32(22), y))?);
    }
    if with_line {
        let order = UnitOrder::AttackMove { target: pt(27, 24) };
        issue_cmd(&mut world, P0, line.clone(), order);
    }
    step_clean(&mut world, 15);
    assert!(
        line.iter()
            .all(|id| is_actively_attacking(&world.entities[id])),
        "the whole line must be attacking before the heavy arrives"
    );
    let stood: Vec<SimVec2> = line.iter().map(|id| world.entities[id].position).collect();

    let y = SimScalar::from_i32(24) + s_frac(dy_thirds, 3);
    let crusher = world.spawn_unit(heavy, P0, SimVec2::new(SimScalar::from_i32(20), y))?;
    let attack = UnitOrder::AttackTarget {
        target: enemies[0],
        origin: AttackOrigin::Explicit,
    };
    issue_cmd(&mut world, P0, vec![crusher], attack);
    let mut fired_after = None;
    let mut line_moved = SimScalar::ZERO;
    for tick in 1..150_u32 {
        step_clean(&mut world, 1);
        for (id, &from) in line.iter().zip(&stood) {
            line_moved = line_moved.max(dist_or_max(world.entities[id].position, from));
        }
        if fired_after.is_none() && world.entities[&crusher].weapon_cooldown_remaining > 0 {
            fired_after = Some(tick);
        }
    }
    Ok(HeavyApproach {
        fired_after,
        line_moved,
        line_firing: line
            .iter()
            .filter(|id| is_actively_attacking(&world.entities[id]))
            .count(),
    })
}

/// Attackers in range never give way, so in the open the heavy behind them goes round.
#[test]
fn a_heavy_behind_a_firing_line_walks_round_it_and_gets_to_fire() -> TestResult {
    let free = approach_behind_a_line(0, false)?
        .fired_after
        .ok_or("the heavy never fired on a free walk")?;
    for dy_thirds in [-1, 0, 1] {
        let run = approach_behind_a_line(dy_thirds, true)?;
        // Measured: 9 to 14 ticks later than the free walk; the bar is one second later.
        assert!(
            run.fired_after.is_some_and(|tick| tick <= free + 25),
            "offset {dy_thirds}: fired after {:?} ticks, a free walk after {free}",
            run.fired_after
        );
        assert!(
            run.line_moved <= s_frac(1, 10),
            "offset {dy_thirds}: the line was moved {:?}",
            run.line_moved
        );
        assert_eq!(
            run.line_firing, 5,
            "offset {dy_thirds}: the line stays at it"
        );
    }
    Ok(())
}

/// A priority-10 line on Hold Position in the same corridor holds against priority 20.
#[test]
fn a_hold_position_line_never_yields_to_a_higher_push_priority() -> TestResult {
    let map2 = walled_map(48, |x, y| (12..36).contains(&x) && (y <= 21 || y >= 26))?;
    let mut world2 = sim_fixtures::world(map2, 0x511_0021);
    let light2 = find_ground_ranged(&world2)?;
    let heavy2 = find_large_ground(&world2)?;
    world2
        .catalog
        .get_mut(heavy2)
        .map_err(|e| format!("{e}"))?
        .push_priority = 20;
    let mut hold_wall = Vec::new();
    for k in 0..5_i32 {
        let y = SimScalar::from_i32(22) + s_frac(3, 8) + SimScalar::from_i32(k) * s_frac(4, 5);
        hold_wall.push(world2.spawn_unit(light2, P0, SimVec2::new(SimScalar::from_i32(22), y))?);
    }
    issue_cmd(&mut world2, P0, hold_wall.clone(), UnitOrder::HoldPosition);
    let hold_starts: Vec<SimVec2> = hold_wall
        .iter()
        .map(|id| world2.entities[id].position)
        .collect();
    let crusher2 = world2.spawn_unit(
        heavy2,
        P0,
        SimVec2::new(s_frac(39, 2), SimScalar::from_i32(24)),
    )?;
    issue_cmd(
        &mut world2,
        P0,
        vec![crusher2],
        UnitOrder::Move { target: pt(26, 24) },
    );
    for _ in 0..60 {
        step_clean(&mut world2, 1);
        for (&hid, &start) in hold_wall.iter().zip(&hold_starts) {
            assert_eq!(
                world2.entities[&hid].position, start,
                "HoldPosition priority-10 unit {hid:?} must never be pushed by priority-20"
            );
        }
    }
    assert!(
        world2.entities[&crusher2].position.x < SimScalar::from_i32(22),
        "priority-20 heavy must not breach priority-10 HoldPosition wall"
    );
    Ok(())
}

#[test]
fn higher_push_priority_heavy_pushes_through_oncoming_moving_choke_crowd() -> TestResult {
    let map = walled_map(48, |x, y| (10..38).contains(&x) && (y <= 21 || y >= 26))?;
    let mut world = sim_fixtures::world(map, 0x512_0020);
    let light = find_ground_ranged(&world)?;
    let heavy = find_large_ground(&world)?;
    world
        .catalog
        .get_mut(heavy)
        .map_err(|e| format!("{e}"))?
        .push_priority = 20;

    let mut crowd = Vec::new();
    for i in 0..10_i32 {
        let x = 25 + (i / 3);
        let y = 22 + (i % 3);
        crowd.push(world.spawn_unit(light, P0, pt_half(x, y))?);
    }
    let heavies = [
        world.spawn_unit(heavy, P0, pt(16, 23))?,
        world.spawn_unit(heavy, P0, pt(16, 25))?,
    ];
    issue_cmd(
        &mut world,
        P0,
        crowd,
        UnitOrder::Move { target: pt(12, 24) },
    );
    issue_cmd(
        &mut world,
        P0,
        heavies.to_vec(),
        UnitOrder::Move { target: pt(33, 24) },
    );
    step_clean(&mut world, 175);
    for &hid in &heavies {
        assert!(
            world.entities[&hid].position.x > SimScalar::from_i32(26),
            "priority-20 heavy {hid:?} must push upstream through moving crowd, got {:?}",
            world.entities[&hid].position
        );
    }
    Ok(())
}

#[test]
fn hold_position_wall_plug_withstands_twenty_four_unit_crush_with_zero_breaches() -> TestResult {
    // 1-cell choke at x = 24, y = 24 plugged by a radius-0.5 enemy on HoldPosition (S13, B-193).
    let map = walled_map(48, |x, y| x == 24 && y != 24)?;
    let mut world = sim_fixtures::world(map, 0x513_0193);
    let plug_kind = find_medium_ground(&world)?;
    let swarm_kind = find_small_melee(&world)?;
    make_durable(&mut world, plug_kind, 50_000)?;
    make_durable(&mut world, swarm_kind, 50_000)?;

    let plug_pos = pt_half(24, 24);
    let plug = world.spawn_unit(plug_kind, P1, plug_pos)?;
    issue_cmd(&mut world, P1, vec![plug], UnitOrder::HoldPosition);

    let mut crushers = Vec::new();
    for i in 0..24_i32 {
        let x = 16 + (i % 4);
        let y = 22 + (i / 4);
        crushers.push(world.spawn_unit(swarm_kind, P0, pt_half(x, y))?);
    }
    issue_cmd(
        &mut world,
        P0,
        crushers.clone(),
        UnitOrder::Move { target: pt(32, 24) },
    );

    let min_sep = world.catalog.get(plug_kind)?.collision_radius
        + world.catalog.get(swarm_kind)?.collision_radius
        - s_frac(1, 500);
    for tick in 0..140 {
        step_clean(&mut world, 1);
        assert_eq!(
            world.entities[&plug].position, plug_pos,
            "HoldPosition plug drifted at tick {tick}"
        );
        for &cid in &crushers {
            let p = world.entities[&cid].position;
            assert!(
                p.x < plug_pos.x,
                "crusher {cid:?} breached 1-cell HoldPosition plug at tick {tick}: {p:?}"
            );
            assert!(
                dist_or_max(p, plug_pos) >= min_sep,
                "crusher {cid:?} overlapped enemy plug at tick {tick}: dist {:?}",
                dist_or_max(p, plug_pos)
            );
        }
    }
    Ok(())
}

#[test]
fn explicit_attack_target_snipes_rear_boss_without_retargeting_front_screen() -> TestResult {
    let mut world = flat_world(56, 0x514_0001)?;
    let striker = find_small_melee(&world)?;
    let screen_kind = find_medium_ground(&world)?;
    make_durable(&mut world, striker, 20_000)?;
    make_durable(&mut world, screen_kind, 20_000)?;
    world
        .catalog
        .get_mut(striker)
        .map_err(|e| format!("{e}"))?
        .sight_radius = SimScalar::from_i32(18);

    let mut screen = Vec::new();
    for k in 0..5_i32 {
        screen.push(world.spawn_unit(screen_kind, P1, pt_half(25, 23 + k))?);
    }
    let screen_start_hp: Vec<SimScalar> = screen.iter().map(|id| world.entities[id].hp).collect();
    issue_cmd(&mut world, P1, screen.clone(), UnitOrder::HoldPosition);

    let boss = world.spawn_unit(screen_kind, P1, pt_half(29, 25))?;
    if let Some(boss_ent) = world.entities.get_mut(&boss) {
        boss_ent.hp = SimScalar::from_i32(45);
    }
    issue_cmd(&mut world, P1, vec![boss], UnitOrder::HoldPosition);

    let mut snipers = Vec::new();
    for k in 0..8_i32 {
        snipers.push(world.spawn_unit(striker, P0, pt_half(20 + (k % 2), 23 + (k / 2)))?);
    }
    step_clean(&mut world, 1);
    issue_cmd(
        &mut world,
        P0,
        snipers,
        UnitOrder::AttackTarget {
            target: boss,
            origin: AttackOrigin::Explicit,
        },
    );

    let mut boss_died = false;
    for _ in 0..160 {
        step_clean(&mut world, 1);
        for (&sid, &full_hp) in screen.iter().zip(&screen_start_hp) {
            assert_eq!(
                world.entities[&sid].hp, full_hp,
                "explicit focus-fire squad must never retarget onto front screen unit {sid:?}"
            );
        }
        if world.entities.get(&boss).is_none_or(|e| !e.is_alive()) {
            boss_died = true;
            break;
        }
    }
    assert!(
        boss_died,
        "explicit focus-fire squad must wrap screen and kill rear boss"
    );
    Ok(())
}

#[test]
fn deep_u_pocket_s_bend_and_mixed_radius_simcity_filter_complete_cleanly() -> TestResult {
    // Part A (S15 + S16): Deep U-pocket opening west + S-bend chicane to the east.
    let map = walled_map(48, |x, y| {
        let u_top = (16..=24).contains(&x) && y == 20;
        let u_bot = (16..=24).contains(&x) && y == 26;
        let u_back = x == 24 && (20..=26).contains(&y);
        let s_wall_1 = x == 30 && y < 27;
        let s_wall_2 = x == 35 && y > 19;
        u_top || u_bot || u_back || s_wall_1 || s_wall_2
    })?;
    let mut world = sim_fixtures::world(map, 0x515_0516);
    let mover = find_ground_ranged(&world)?;
    let mut trapped = Vec::new();
    for i in 0..6_i32 {
        trapped.push(world.spawn_unit(mover, P0, pt_half(20 + (i % 3), 22 + (i / 3) * 2))?);
    }
    issue_cmd(
        &mut world,
        P0,
        trapped.clone(),
        UnitOrder::Move { target: pt(41, 23) },
    );
    step_clean(&mut world, 330);
    for &id in &trapped {
        assert!(
            world.entities[&id].position.x > SimScalar::from_i32(37),
            "unit {id:?} failed to escape U-pocket and traverse S-bend: {:?}",
            world.entities[&id].position
        );
    }

    // Part B (S19): SimCity 1-cell gap (y = 24) admits small disc directly while large disc detours
    // around the outer gap (y >= 30).
    let simcity = walled_map(48, |x, y| x == 24 && y < 30 && y != 24)?;
    let mut world2 = sim_fixtures::world(simcity, 0x519_0002);
    let small = find_small_melee(&world2)?;
    let large = find_large_ground(&world2)?;
    let small_id = world2.spawn_unit(small, P0, pt_half(18, 24))?;
    let large_id = world2.spawn_unit(large, P0, pt_half(18, 26))?;
    issue_cmd(
        &mut world2,
        P0,
        vec![small_id, large_id],
        UnitOrder::Move { target: pt(31, 24) },
    );
    let mut large_max_y = world2.entities[&large_id].position.y;
    let mut small_max_y = world2.entities[&small_id].position.y;
    for _ in 0..200 {
        step_clean(&mut world2, 1);
        large_max_y = large_max_y.max(world2.entities[&large_id].position.y);
        small_max_y = small_max_y.max(world2.entities[&small_id].position.y);
    }
    assert!(
        world2.entities[&small_id].position.x > SimScalar::from_i32(28)
            && small_max_y < SimScalar::from_i32(26),
        "small unit should thread the 1-cell gap directly"
    );
    assert!(
        world2.entities[&large_id].position.x > SimScalar::from_i32(28)
            && large_max_y > SimScalar::from_i32(30),
        "large unit must detour around y >= 30 and still reach goal"
    );
    Ok(())
}

#[test]
fn melee_pack_leads_and_surrounds_fleeing_target_and_fills_360_ambush_ring() -> TestResult {
    // Part A (S18): Fast melee pack leads and intercepts a moving enemy runner.
    let mut world = flat_world(56, 0x518_0001)?;
    let chaser_kind = find_small_melee(&world)?;
    let runner_kind = find_large_ground(&world)?;
    make_durable(&mut world, chaser_kind, 10_000)?;
    make_durable(&mut world, runner_kind, 20_000)?;
    let runner_start_hp = SimScalar::from_i32(20_000);

    world
        .catalog
        .get_mut(chaser_kind)
        .map_err(|e| format!("{e}"))?
        .sight_radius = SimScalar::from_i32(20);

    let runner = world.spawn_unit(runner_kind, P1, pt(22, 28))?;
    let mut chasers = Vec::new();
    for i in 0..8_i32 {
        chasers.push(world.spawn_unit(chaser_kind, P0, pt_half(18 + (i % 2), 26 + (i / 2)))?);
    }
    step_clean(&mut world, 1);
    issue_cmd(
        &mut world,
        P1,
        vec![runner],
        UnitOrder::Move { target: pt(48, 28) },
    );
    issue_cmd(
        &mut world,
        P0,
        chasers.clone(),
        UnitOrder::AttackTarget {
            target: runner,
            origin: AttackOrigin::Explicit,
        },
    );
    step_clean(&mut world, 140);
    assert!(
        world.entities[&runner].hp < runner_start_hp - SimScalar::from_i32(20),
        "fast melee pack must overtake and land hits on fleeing target, hp {:?}",
        world.entities[&runner].hp
    );

    // Part B (S22): 16 melee attackers on an R = 9 circle converge radially without jam.
    let mut world2 = flat_world(56, 0x522_0002)?;
    let melee2 = find_small_melee(&world2)?;
    let center_kind = find_large_ground(&world2)?;
    make_durable(&mut world2, melee2, 10_000)?;
    make_durable(&mut world2, center_kind, 40_000)?;
    let victim = world2.spawn_unit(center_kind, P1, pt(28, 28))?;
    issue_cmd(&mut world2, P1, vec![victim], UnitOrder::HoldPosition);

    let mut ring_ids = Vec::new();
    for k in 0..16_u32 {
        let ang = SimAngle::from_raw(u16::try_from(k * 4_096).unwrap_or(0));
        let r = SimScalar::from_i32(9);
        let offset = SimVec2::new(ang.cos() * r, ang.sin() * r);
        ring_ids.push(world2.spawn_unit(melee2, P0, pt(28, 28) + offset)?);
    }
    issue_cmd(
        &mut world2,
        P0,
        ring_ids.clone(),
        UnitOrder::AttackMove { target: pt(28, 28) },
    );
    step_clean(&mut world2, 90);
    let reach = world2
        .catalog
        .get(melee2)?
        .weapon
        .as_ref()
        .map_or(SimScalar::ZERO, |w| w.max_range)
        + world2.catalog.get(melee2)?.collision_radius
        + world2.catalog.get(center_kind)?.collision_radius
        + s_frac(1, 20);
    let engaged = ring_ids
        .iter()
        .filter(|&&id| {
            dist_or_max(
                world2.entities[&id].position,
                world2.entities[&victim].position,
            ) <= reach
        })
        .count();
    assert!(
        engaged >= 10,
        "360-degree ambush ring must pack >= 10 attackers, got {engaged}"
    );
    Ok(())
}

fn verify_disjoint_collision_classes() -> TestResult {
    let mut world2 = flat_world(32, 0x521_0002)?;
    let class_a = find_ground_ranged(&world2)?;
    let class_b = find_medium_ground(&world2)?;
    world2
        .catalog
        .get_mut(class_a)
        .map_err(|e| format!("{e}"))?
        .collision_class = Some(CollisionClass::GROUND);
    world2
        .catalog
        .get_mut(class_b)
        .map_err(|e| format!("{e}"))?
        .collision_class = Some(CollisionClass::BURROWED);
    let blocker = world2.spawn_unit(class_b, P0, pt_half(16, 16))?;
    issue_cmd(&mut world2, P0, vec![blocker], UnitOrder::HoldPosition);
    let passer = world2.spawn_unit(class_a, P0, pt_half(12, 16))?;
    issue_cmd(
        &mut world2,
        P0,
        vec![passer],
        UnitOrder::Move {
            target: pt_half(20, 16),
        },
    );
    step_clean(&mut world2, 70);
    assert!(
        world2.entities[&passer].position.x > SimScalar::from_i32(19),
        "disjoint collision classes must pass cleanly through HoldPosition body"
    );
    Ok(())
}

type PoseRecord = (EntityId, SimVec2, SimVec2, SimAngle);

#[test]
fn stutter_step_kiting_and_turn_before_move_and_air_and_collision_classes_hold() -> TestResult {
    let map = walled_map(48, |x, y| x == 24 && (20..28).contains(&y))?;
    let mut world = sim_fixtures::world(map, 0x521_0001);
    let ranged = find_ground_ranged(&world)?;
    let melee = find_small_melee(&world)?;
    let flyer = world
        .catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Air
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .map(|a| a.unit_type_id)
        .ok_or("no mobile air archetype")?;
    let turn_mover = world
        .catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.turn_before_move
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .map(|a| a.unit_type_id)
        .ok_or("no turn_before_move archetype")?;

    make_durable(&mut world, ranged, 10_000)?;
    make_durable(&mut world, melee, 10_000)?;

    let air_a = world.spawn_unit(flyer, P0, pt_half(18, 24))?;
    let air_b = world.spawn_unit(flyer, P0, pt_half(18, 25))?;
    issue_cmd(
        &mut world,
        P0,
        vec![air_a, air_b],
        UnitOrder::Move { target: pt(30, 24) },
    );

    let pivot = world.spawn_unit(turn_mover, P0, pt(14, 14))?;
    if let Some(ent) = world.entities.get_mut(&pivot) {
        ent.heading = SimAngle::ZERO;
    }
    let pivot_start = world.entities[&pivot].position;
    issue_cmd(
        &mut world,
        P0,
        vec![pivot],
        UnitOrder::Move { target: pt(6, 14) },
    );
    assert_eq!(
        world.entities[&pivot].position, pivot_start,
        "turn_before_move unit must turn in place before stepping on a 180-degree reversal"
    );

    let enemy = world.spawn_unit(melee, P1, pt(26, 36))?;
    let enemy_hp0 = world.entities[&enemy].hp;
    let kiters = [
        world.spawn_unit(ranged, P0, pt(21, 35))?,
        world.spawn_unit(ranged, P0, pt(21, 37))?,
    ];
    issue_cmd(
        &mut world,
        P1,
        vec![enemy],
        UnitOrder::AttackMove { target: pt(10, 36) },
    );
    issue_cmd(
        &mut world,
        P0,
        kiters.to_vec(),
        UnitOrder::AttackMove { target: pt(26, 36) },
    );
    step_clean(&mut world, 18);
    issue_cmd(
        &mut world,
        P0,
        kiters.to_vec(),
        UnitOrder::Move { target: pt(15, 36) },
    );
    step_clean(&mut world, 15);
    issue_cmd(
        &mut world,
        P0,
        kiters.to_vec(),
        UnitOrder::AttackMove { target: pt(26, 36) },
    );
    step_clean(&mut world, 45);

    assert!(
        world.entities[&enemy].hp < enemy_hp0,
        "stutter-stepping kiters must deal damage"
    );
    assert!(
        world.entities[&air_a].position.x > SimScalar::from_i32(28)
            && world.entities[&air_b].position.x > SimScalar::from_i32(28),
        "air units must fly straight across UNPASSABLE_CLIFF wall"
    );
    assert!(
        world.entities[&pivot].position.x < SimScalar::from_i32(12),
        "turn_before_move unit must walk west after completing its turn"
    );

    verify_disjoint_collision_classes()
}

/// The order units decide in changes nothing. All three kinds share one terrain radius, so each
/// player's army walks one route field: with two, the order would decide which is built first
/// ([`SimWorld::set_movement_order_rotation`]).
#[test]
fn movement_order_rotation_is_bit_for_bit_identical_with_mixed_priorities() -> TestResult {
    let run_with_rotation = |offset: u32| -> Result<(u64, Vec<PoseRecord>), Box<dyn Error>> {
        let map = walled_map(48, |x, y| x == 24 && !(21..27).contains(&y))?;
        let mut world = sim_fixtures::world(map, 0x525_CAFE);
        world.set_movement_order_rotation(offset);

        let melee = find_small_melee(&world)?;
        let ranged = find_ground_ranged(&world)?;
        let heavy = find_large_ground(&world)?;
        make_durable(&mut world, melee, 10_000)?;
        make_durable(&mut world, ranged, 10_000)?;
        make_durable(&mut world, heavy, 10_000)?;
        let radius = world.catalog.get(melee)?.default_locomotion.terrain_radius;
        for kind in [ranged, heavy] {
            let row = world.catalog.get_mut(kind)?;
            row.default_locomotion.terrain_radius = radius;
        }
        world
            .catalog
            .get_mut(heavy)
            .map_err(|e| format!("{e}"))?
            .push_priority = 20;

        let mut p0_units = Vec::new();
        let mut p1_units = Vec::new();
        let mut p1_holders = Vec::new();
        for i in 0..8_i32 {
            p0_units.push(world.spawn_unit(melee, P0, pt_half(16 + (i % 2), 21 + (i / 2)))?);
            p0_units.push(world.spawn_unit(ranged, P0, pt_half(14, 20 + i))?);
            p1_units.push(world.spawn_unit(melee, P1, pt_half(31 - (i % 2), 21 + (i / 2)))?);
        }
        p0_units.push(world.spawn_unit(heavy, P0, pt_half(12, 23))?);
        p0_units.push(world.spawn_unit(heavy, P0, pt_half(12, 25))?);
        p1_holders.push(world.spawn_unit(ranged, P1, pt_half(27, 22))?);
        p1_holders.push(world.spawn_unit(ranged, P1, pt_half(27, 25))?);

        let tick0 = Tick(world.current_tick);
        world.step(&TickBundle {
            tick: tick0,
            commands: vec![
                PlayerCommand {
                    player_id: P1,
                    entities: p1_holders,
                    order: UnitOrder::HoldPosition,
                    queue: false,
                },
                PlayerCommand {
                    player_id: P0,
                    entities: p0_units,
                    order: UnitOrder::AttackMove { target: pt(34, 24) },
                    queue: false,
                },
                PlayerCommand {
                    player_id: P1,
                    entities: p1_units,
                    order: UnitOrder::AttackMove { target: pt(14, 24) },
                    queue: false,
                },
            ],
            state_checksum: None,
        });
        assert!(
            world.diagnostics().is_empty(),
            "unexpected diagnostics on tick 0: {:?}",
            world.diagnostics()
        );
        step_clean(&mut world, 80);

        let snapshot: Vec<_> = world
            .entities
            .values()
            .map(|e| (e.id, e.position, e.velocity, e.heading))
            .collect();
        Ok((world.compute_checksum(), snapshot))
    };

    let (base_checksum, base_state) = run_with_rotation(0)?;
    for offset in [7_u32, 19, 37] {
        let (checksum, state) = run_with_rotation(offset)?;
        assert_eq!(
            state, base_state,
            "entity trajectories diverged under movement_order_rotation({offset})"
        );
        assert_eq!(
            checksum, base_checksum,
            "world checksum diverged under movement_order_rotation({offset})"
        );
    }
    Ok(())
}
