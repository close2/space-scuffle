//! # Integration Test: What Bodies Do to Each Other
//!
//! Pins, through public APIs, what contact between units must give in play, whatever computes it:
//! - a walker that grazes a standing enemy slides past it, never moves it and never overlaps it;
//! - friends pressing an attacker never push it out of its weapon's band;
//! - an idle friend in the way is never overlapped, a head-on pair passes on the right, converging
//!   friends settle without vibrating, and a body set down in a crowd leaves it within a second
//!   and never through a wall;
//! - a mirrored pair reaches range and fires on the same tick;
//! - every walker to a shared point arrives, and a walker that gave up is no witness of arrival;
//! - the determinism probe (`SimWorld::set_movement_order_rotation`): offset 0 is the shipped
//!   world, and the offset never enters the checksum.
//!
//! Tests marked `#[ignore]` state a behaviour the movement does not have yet; the reason names the
//! measured gap.
//!
//! Worlds use the shipped catalog or scratch archetypes; positions are converted to `f64` for
//! measurement only.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::expect_used
)]

use sim_core::movement::cleanroom::memory::CleanroomMode;
use sim_core::{SimWorld, UnitCatalog};
use sim_fixtures::harness::corpus::{self, Lattice, ScratchArchetype, LATTICE};
use sim_fixtures::harness::report::{aggregate, parse_csv, Aggregates};
use sim_fixtures::harness::{run_range, Family, RunOptions, ScenePlay};
use sim_fixtures::matchup::{BattleRun, Matrix, MATRIX_RON};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, PlayerId, SimAngle, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The battle the probe tests play: battle 28, a 110-unit melee crowd round a ring.
const PROBE_BATTLE: &str = "28_100_lings_vs_10_immortals";

/// Ticks of battle 28 the probe tests play.
const PROBE_TICKS: u32 = 150;

/// Battle 28 on its first seed of record, with the processing order rotated by `offset` when
/// one is given and the probe left untouched otherwise.
fn probe_run(offset: Option<u32>) -> Result<BattleRun, Box<dyn Error>> {
    let matrix = Matrix::from_ron_str(MATRIX_RON)?;
    let battle = matrix.battle(PROBE_BATTLE)?;
    let seed = *matrix
        .seeds
        .first()
        .ok_or("the matrix has seeds of record")?;
    let mut run = BattleRun::new(
        battle,
        sim_fixtures::shipped_catalogs(),
        seed,
        matrix.jitter_for(seed),
    )?;
    if let Some(offset) = offset {
        run.world.set_movement_order_rotation(offset);
    }
    Ok(run)
}

/// Every living body's id and position, in id order.
fn positions(world: &SimWorld) -> Vec<(EntityId, SimVec2)> {
    world
        .entities
        .iter()
        .filter(|(_, entity)| entity.is_alive())
        .map(|(&id, entity)| (id, entity.position))
        .collect()
}

/// W0-T9: battle 28's first 150 ticks with the rotation set to 0 give, tick by tick, the
/// checksums of the world no probe touched.
#[test]
fn order_rotation_zero_is_the_identity() -> Result<(), Box<dyn Error>> {
    let mut shipped = probe_run(None)?;
    let mut probed = probe_run(Some(0))?;
    assert_eq!(probed.world.movement_order_rotation(), 0);
    for tick in 0..PROBE_TICKS {
        assert!(shipped.step().is_empty() && probed.step().is_empty());
        assert_eq!(
            shipped.world.compute_checksum(),
            probed.world.compute_checksum(),
            "tick {tick}"
        );
    }
    Ok(())
}

/// W0-T10: the same world under two offsets gives equal checksums on every tick on which its
/// bodies stand at the same positions (the offset is unhashed); and the probe is live: the
/// rotated world is played with its offset.
#[test]
fn order_rotation_never_enters_the_checksum() -> Result<(), Box<dyn Error>> {
    let mut plain = probe_run(Some(0))?;
    let mut rotated = probe_run(Some(37))?;
    assert_eq!(rotated.world.movement_order_rotation(), 37);
    assert_eq!(
        plain.world.compute_checksum(),
        rotated.world.compute_checksum(),
        "before the first tick"
    );
    let mut equal_ticks = 0;
    for _ in 0..PROBE_TICKS {
        assert!(plain.step().is_empty() && rotated.step().is_empty());
        if positions(&plain.world) == positions(&rotated.world) {
            equal_ticks += 1;
            assert_eq!(
                plain.world.compute_checksum(),
                rotated.world.compute_checksum(),
                "tick {}",
                plain.ticks_played()
            );
        }
    }
    assert!(equal_ticks > 0, "no tick had equal positions to compare");
    Ok(())
}

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

const SMALL: Lattice = 24;
const LARGE: Lattice = 48;
const MELEE: f64 = 0.1;
const CENTRE: (f64, f64) = (32.0, 32.0);
const CORRIDOR_ROW: u32 = 31;

const ATTACKER: u16 = 1;
const FIGHTER: u16 = 2;
const DUMMY: u16 = 3;
const WALKER: u16 = 4;
const POST: u16 = 5;
const RUNNER: u16 = 6;
const BLOCK: u16 = 7;

const ROUNDING: f64 = 160.0 / 4_294_967_296.0;

fn world_units(lattice: Lattice) -> f64 {
    lattice as f64 / LATTICE as f64
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn xy(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

fn exact_distance(a: SimVec2, b: SimVec2) -> f64 {
    let dx = (a.x.raw() - b.x.raw()) as f64 / 4_294_967_296.0;
    let dy = (a.y.raw() - b.y.raw()) as f64 / 4_294_967_296.0;
    dx.hypot(dy)
}

fn scratch_catalog() -> Result<UnitCatalog, Box<dyn Error>> {
    let factions = sim_fixtures::shipped_factions();
    let faction = factions
        .factions()
        .next()
        .map(|f| f.slug.clone())
        .ok_or("a faction")?;
    let kind = |radius, range| ScratchArchetype {
        radius,
        speed: "0.125",
        range,
        priority: 10,
    };
    let entries = [
        ScratchArchetype {
            speed: "0.1875",
            ..kind(SMALL, Some("0.1"))
        }
        .ron("c1_attacker", ATTACKER, &faction)
        .replace(
            "bonus_upgrade_per_level: 0.0))",
            "bonus_upgrade_per_level: 0.0, melee: true))",
        ),
        kind(LARGE, Some("3.0")).ron("c1_fighter", FIGHTER, &faction),
        ScratchArchetype {
            speed: "0",
            ..kind(SMALL, None)
        }
        .ron("c1_dummy", DUMMY, &faction),
        kind(SMALL, None).ron("c1_walker", WALKER, &faction),
        kind(LARGE, None).ron("c1_post", POST, &faction),
        ScratchArchetype {
            speed: "0.25",
            ..kind(SMALL, None)
        }
        .ron("c1_runner", RUNNER, &faction),
        kind(LATTICE, None).ron("c1_block", BLOCK, &faction),
    ];
    Ok(UnitCatalog::from_ron_str(
        &factions,
        &format!("(units: [{}])", entries.join(",")),
    )?)
}

fn scratch_world(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::try_world(map, seed)?;
    world.catalog = scratch_catalog()?;
    Ok(world)
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

fn order(player: PlayerId, units: &[EntityId], order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: player,
        entities: units.to_vec(),
        order,
        queue: false,
    }
}

fn position(world: &SimWorld, id: EntityId) -> Result<SimVec2, Box<dyn Error>> {
    Ok(world.entities.get(&id).ok_or("a unit")?.position)
}

/// A walker on `Move` due east that starts touching a standing
/// enemy post on its south-east slides past the post (`end.0 > CENTRE.0 + sum`), never moves the
/// post (`0` raw units), and keeps overlap within [`ROUNDING`] on every tick.
#[test]
fn a_grazing_walker_slides_along_an_enemy() -> TestResult {
    let mut world = scratch_world(0x0E2_0003)?;
    let sum = world_units(SMALL) + world_units(LARGE);
    let post = world.spawn_unit(UnitTypeId(POST), RED, at(CENTRE.0, CENTRE.1))?;
    let lane = CENTRE.1 + sum / 3.0;
    let west = (sum * sum - (sum / 3.0) * (sum / 3.0)).sqrt();
    let walker = world.spawn_unit(UnitTypeId(WALKER), BLUE, at(CENTRE.0 - west, lane))?;
    let start = position(&world, post)?;
    step(
        &mut world,
        vec![order(
            BLUE,
            &[walker],
            UnitOrder::Move {
                target: at(CENTRE.0 + 6.0, lane),
            },
        )],
    );
    for tick in 0..100 {
        step(&mut world, vec![]);
        assert_eq!(
            position(&world, post)?,
            start,
            "the post moved at tick {tick}"
        );
        let gap = exact_distance(position(&world, walker)?, start) - sum;
        assert!(gap >= -ROUNDING, "tick {tick}: overlap {}", -gap);
    }
    let end = xy(position(&world, walker)?);
    assert!(
        end.0 > CENTRE.0 + sum,
        "the walker did not get past: {end:?}"
    );
    Ok(())
}

/// A walker on `Move` due east spawned
/// `0.5` world units west of grazing contact approaches and slides past the stationary enemy post
/// (`end.0 > CENTRE.0 + sum`) while moving the post `0` raw units and keeping overlap within
/// [`ROUNDING`] on every tick.
#[test]
fn walker_half_a_unit_short_passes_stationary_enemy_without_moving_it() -> TestResult {
    let mut world = scratch_world(0x0E2_0003)?;
    let sum = world_units(SMALL) + world_units(LARGE);
    let post = world.spawn_unit(UnitTypeId(POST), RED, at(CENTRE.0, CENTRE.1))?;
    let lane = CENTRE.1 + sum / 3.0;
    let west = (sum * sum - (sum / 3.0) * (sum / 3.0)).sqrt();
    let walker = world.spawn_unit(UnitTypeId(WALKER), BLUE, at(CENTRE.0 - west - 0.5, lane))?;
    let start = position(&world, post)?;
    step(
        &mut world,
        vec![order(
            BLUE,
            &[walker],
            UnitOrder::Move {
                target: at(CENTRE.0 + 6.0, lane),
            },
        )],
    );
    for tick in 0..100 {
        step(&mut world, vec![]);
        assert_eq!(
            position(&world, post)?,
            start,
            "the post moved at tick {tick}"
        );
        let gap = exact_distance(position(&world, walker)?, start) - sum;
        assert!(gap >= -ROUNDING, "tick {tick}: overlap {}", -gap);
    }
    let end = xy(position(&world, walker)?);
    assert!(
        end.0 > CENTRE.0 + sum,
        "the walker did not get past: {end:?}"
    );
    Ok(())
}

/// A walker heading through an idle friend that stands before an enemy post, in a corridor of
/// `rows` cells or in the open; returns the friends' worst overlap share.
fn press_through_a_friend(rows: Option<u32>) -> Result<f64, Box<dyn Error>> {
    let mut world = match rows {
        Some(rows) => {
            let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
            let walkable = CORRIDOR_ROW..CORRIDOR_ROW + rows;
            for y in (0..64).filter(|y| !walkable.contains(y)) {
                for x in 0..64 {
                    map.cell_mut(x, y)?.flags = CellFlags::empty();
                }
            }
            let mut w = sim_fixtures::try_world(map, 0x0E2_0005)?;
            w.catalog = scratch_catalog()?;
            w
        }
        None => scratch_world(0x0E2_0005)?,
    };
    let (big, block) = (world_units(LARGE), 1.0);
    let centre = f64::from(CORRIDOR_ROW) + 1.0;
    let post = world.spawn_unit(UnitTypeId(POST), RED, at(CENTRE.0, centre))?;
    let idle = world.spawn_unit(
        UnitTypeId(BLOCK),
        BLUE,
        at(CENTRE.0 - big - block - 1.0, centre),
    )?;
    let walker = world.spawn_unit(
        UnitTypeId(BLOCK),
        BLUE,
        at(CENTRE.0 - big - 3.0 * block - 2.0, centre),
    )?;
    let start = position(&world, post)?;
    let home = position(&world, idle)?;
    step(
        &mut world,
        vec![order(
            BLUE,
            &[walker],
            UnitOrder::Move {
                target: at(CENTRE.0 + 12.0, centre),
            },
        )],
    );
    // The walls have the last word: they hold a body to the 1/64 field, and that much sideways,
    // round a post 1.75 away, is at most (1/64)^2 / (2 * 1.75) < 1/8192 nearer to it.
    let rounding = if rows.is_some() {
        1.0 / 8192.0
    } else {
        ROUNDING
    };
    let mut worst = 0.0_f64;
    let mut nearest = f64::MAX;
    for tick in 0..150 {
        step(&mut world, vec![]);
        assert_eq!(
            position(&world, post)?,
            start,
            "{rows:?}: the post moved at tick {tick}"
        );
        let gap = exact_distance(position(&world, idle)?, start) - (big + block);
        assert!(gap >= -rounding, "{rows:?}: tick {tick}: overlap {}", -gap);
        let friends = exact_distance(position(&world, idle)?, position(&world, walker)?);
        nearest = nearest.min(gap);
        worst = worst.max((2.0 * block - friends) / (2.0 * block));
    }
    if rows.is_some() {
        assert!(
            nearest <= 1.0 / 64.0,
            "{rows:?}: the idle friend stopped {nearest} short of the post"
        );
    } else {
        // With room beside it the friend is not pressed at all: it steps aside and walks back.
        let from_home = exact_distance(position(&world, idle)?, home);
        assert!(from_home <= 0.05, "the friend stands {from_home} off");
    }
    Ok(worst)
}

/// A walker pushes the idle friend in its way up to a standing enemy post (`gap <= 1/64`): the post
/// never moves, and the two friends overlap by at most 5 %, in a corridor and in the open field.
#[test]
fn a_body_pressed_by_friends_stops_at_an_enemy() -> TestResult {
    let corridor = press_through_a_friend(Some(2))?;
    let open = press_through_a_friend(None)?;
    assert!(
        corridor <= 0.05,
        "corridor friend overlap exceeded 5%: {corridor:.4}"
    );
    assert!(open <= 0.05, "open friend overlap exceeded 5%: {open:.4}");
    Ok(())
}

/// Neither a melee nor a ranged attacker whose target walks away is
/// pushed out of its weapon band by pressing allies (`left_band == false` on every tick).
#[test]
fn an_attacker_whose_target_steps_away_is_not_pushed_out_of_its_band() -> TestResult {
    use sim_fixtures::trace::contact_checks::{left_band, standing_of};
    for ranged in [false, true] {
        let mut world = scratch_world(0x0A3_0001)?;
        let attacker_kind = if ranged { FIGHTER } else { ATTACKER };
        let r_small = world_units(SMALL);
        let r_att = if ranged { world_units(LARGE) } else { r_small };
        let reach = if ranged { 3.0 } else { MELEE };
        let target = world.spawn_unit(UnitTypeId(WALKER), RED, at(CENTRE.0, CENTRE.1))?;
        let x = CENTRE.0 - r_att - r_small - reach + MELEE / 2.0;
        let attacker = world.spawn_unit(UnitTypeId(attacker_kind), BLUE, at(x, CENTRE.1))?;
        let pressers: Vec<EntityId> = (0..3)
            .map(|k| {
                let p = at(x - r_att - r_small - 0.01 - 0.8 * f64::from(k), CENTRE.1);
                world.spawn_unit(UnitTypeId(WALKER), BLUE, p)
            })
            .collect::<Result<_, _>>()?;
        step(
            &mut world,
            vec![
                order(
                    BLUE,
                    &[attacker],
                    UnitOrder::AttackTarget {
                        target,
                        origin: AttackOrigin::Explicit,
                    },
                ),
                order(
                    BLUE,
                    &pressers,
                    UnitOrder::Move {
                        target: at(CENTRE.0 + 12.0, CENTRE.1),
                    },
                ),
            ],
        );
        let mut stepped_out = 0_u32;
        for tick in 0..120 {
            let arch = world
                .catalog
                .get(UnitTypeId(attacker_kind))
                .map_err(|e| e.to_string())?
                .clone();
            let unit = world.entities.get(&attacker).ok_or("the attacker")?;
            let held = standing_of(&world, unit, &arch).held;
            let before = unit.position;
            let cmds = if tick == 10 {
                let away = at(CENTRE.0 + 20.0, CENTRE.1);
                vec![order(RED, &[target], UnitOrder::Move { target: away })]
            } else {
                vec![]
            };
            step(&mut world, cmds);
            let unit = world.entities.get(&attacker).ok_or("the attacker")?;
            if held && unit.own_velocity == SimVec2::ZERO {
                assert!(
                    !left_band(&world, attacker, before),
                    "ranged={ranged}, tick {tick}: a friend pushed the attacker out of its band"
                );
                stepped_out += u32::from(!standing_of(&world, unit, &arch).held);
            }
        }
        assert!(
            stepped_out > 0,
            "ranged={ranged}: no tick began in band and ended out of it"
        );
    }
    Ok(())
}

/// The shipped catalog on a flat 64 × 64 map.
fn flat_world(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    Ok(sim_fixtures::world(map, seed))
}

fn move_to(unit: EntityId, x: f64, y: f64) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![unit],
        order: UnitOrder::Move { target: at(x, y) },
        queue: false,
    }
}

fn smallest_walker(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == sim_types::MoverType::Ground
                && !a.is_immobile_by_default()
                && a.harvester.is_none()
                // A larva walks only on creep and touches only larva (plan
                // `2026-12-02-morphs-larva-warpin-power` WP7): no subject of contact.
                && a.capabilities.larva_body.is_none()
        })
        .min_by_key(|a| (a.collision_radius, a.unit_type_id))
        .map(|a| a.unit_type_id)
        .ok_or("a mobile ground archetype")?)
}

fn radius(world: &SimWorld, id: EntityId) -> f64 {
    f64::from(
        world
            .catalog
            .get(world.entities[&id].unit_type_id)
            .expect("invariant: a spawned unit's archetype is in the catalog")
            .collision_radius
            .to_f32(),
    )
}

fn gap(world: &SimWorld, a: EntityId, b: EntityId) -> f64 {
    let d = f64::from(
        world.entities[&a]
            .position
            .distance(world.entities[&b].position)
            .to_f32(),
    );
    d - radius(world, a) - radius(world, b)
}

/// Two identical units placed point-symmetrically, each attacking the other,
/// reach range on the same tick and start firing on the same tick. A pursuit reads its target's
/// tick-start position, so the unit processed second does not see where the first went this tick.
#[test]
fn a_mirrored_pair_reaches_range_and_fires_on_the_same_tick() -> TestResult {
    let mut world = flat_world(0x5EED_0005)?;
    let unit = smallest_walker(&world)?;
    let blue = world.spawn_unit(unit, PlayerId(0), at(20.0, 32.0))?;
    let red = world.spawn_unit(unit, PlayerId(1), at(44.0, 32.0))?;
    let attack = |player: u8, unit: EntityId, target: EntityId| PlayerCommand {
        player_id: PlayerId(player),
        entities: vec![unit],
        order: UnitOrder::AttackTarget {
            target,
            origin: AttackOrigin::Explicit,
        },
        queue: false,
    };
    step(&mut world, vec![attack(0, blue, red), attack(1, red, blue)]);
    let (mut stopped, mut fired) = ([None; 2], [None; 2]);
    for _ in 0..400 {
        step(&mut world, vec![]);
        let tick = world.current_tick;
        for (slot, id) in [blue, red].into_iter().enumerate() {
            let Some(entity) = world.entities.get(&id) else {
                continue;
            };
            if stopped[slot].is_none() && entity.velocity == SimVec2::ZERO {
                stopped[slot] = Some(tick);
            }
            if fired[slot].is_none() && entity.current_anim == sim_types::AnimState::Attack {
                fired[slot] = Some(tick);
            }
        }
        if fired.iter().all(Option::is_some) {
            break;
        }
    }
    assert!(fired[0].is_some(), "the pair never fired: {fired:?}");
    assert_eq!(stopped[0], stopped[1], "reached range on different ticks");
    assert_eq!(fired[0], fired[1], "fired on different ticks");
    Ok(())
}

/// An idle friend that a mover presses on gives way ahead along the line of centres, never across
/// the mover's lane, and the two never overlap.
#[test]
fn an_idle_friend_gives_way_along_the_line_of_centres() -> TestResult {
    let mut world = flat_world(0x1111_2222)?;
    let unit = smallest_walker(&world)?;
    let mover = world.spawn_unit(unit, PlayerId(0), at(10.0, 10.0))?;
    let r = radius(&world, mover);
    let idle = world.spawn_unit(unit, PlayerId(0), at(10.0 + 2.0 * r + 0.02, 10.05))?;
    let before = world.entities[&idle].position;
    for tick in 0..6 {
        step(
            &mut world,
            if tick == 0 {
                vec![move_to(mover, 20.0, 10.0)]
            } else {
                vec![]
            },
        );
        assert!(
            gap(&world, mover, idle) >= -0.01 * 2.0 * r - 1e-6,
            "tick {tick}: overlap"
        );
    }
    let after = world.entities[&idle].position;
    assert!(after.x > before.x, "pushed ahead along the line of centres");
    assert!(after.y >= before.y, "never across the mover's lane");
    assert_eq!(world.diagnostics(), []);
    Ok(())
}

/// Two friends walking the same way in one file overlap by at most 5 % of their radius sum.
#[test]
fn friends_in_file_stay_apart() -> TestResult {
    let mut world = flat_world(0x5151)?;
    let unit = smallest_walker(&world)?;
    let a = world.spawn_unit(unit, PlayerId(0), at(10.0, 10.0))?;
    let r = radius(&world, a);
    let b = world.spawn_unit(unit, PlayerId(0), at(10.0 + 2.0 * r + 0.3, 10.0))?;
    // Both walk east; A, faster from behind, closes on B.
    step(
        &mut world,
        vec![move_to(a, 30.0, 10.0), move_to(b, 30.0, 10.0)],
    );
    for _ in 0..40 {
        step(&mut world, vec![]);
        assert!(
            gap(&world, a, b) >= -0.05 * 2.0 * r,
            "{}",
            gap(&world, a, b)
        );
    }
    assert_eq!(world.diagnostics(), []);
    Ok(())
}

/// Two bodies
/// exactly head-on each pass on their own right, and so to opposite world sides, without contact.
#[test]
fn an_exact_head_on_pair_passes_right_to_right() -> TestResult {
    let mut world = flat_world(0x4E4E)?;
    let unit = smallest_walker(&world)?;
    let a = world.spawn_unit(unit, PlayerId(0), at(10.0, 20.0))?;
    let b = world.spawn_unit(unit, PlayerId(0), at(22.0, 20.0))?;
    step(
        &mut world,
        vec![move_to(a, 30.0, 20.0), move_to(b, 2.0, 20.0)],
    );
    let mut min_gap = f64::INFINITY;
    let (mut a_side, mut b_side) = (0.0_f64, 0.0_f64);
    for _ in 0..200 {
        step(&mut world, vec![]);
        min_gap = min_gap.min(gap(&world, a, b));
        let (pa, pb) = (world.entities[&a].position, world.entities[&b].position);
        if (f64::from(pa.x.to_f32()) - f64::from(pb.x.to_f32())).abs() < 0.5 {
            a_side = f64::from(pa.y.to_f32()) - 20.0;
            b_side = f64::from(pb.y.to_f32()) - 20.0;
        }
    }
    // A heads east and passes on its right (south); B heads west and passes north.
    assert!(a_side < 0.0 && b_side > 0.0, "a {a_side}, b {b_side}");
    assert!(min_gap > -0.05, "they met: {min_gap}");
    Ok(())
}

/// A pair converging on one point and then standing in contact has no
/// visible reversal (both steps at least a quarter speed, cosine below
/// −0.5) once it stands.
#[test]
fn converging_units_do_not_vibrate() -> TestResult {
    let mut world = flat_world(0xC0C0)?;
    let unit = smallest_walker(&world)?;
    let a = world.spawn_unit(unit, PlayerId(0), at(10.0, 10.0))?;
    let b = world.spawn_unit(unit, PlayerId(0), at(14.0, 10.0))?;
    let speed = f64::from(
        world
            .catalog
            .get(unit)?
            .default_locomotion
            .max_speed
            .to_f32(),
    );
    step(
        &mut world,
        vec![move_to(a, 12.0, 10.0), move_to(b, 12.0, 10.0)],
    );
    let mut last: [Option<(f64, f64)>; 2] = [None, None];
    let mut reversals = 0;
    for _ in 0..200 {
        step(&mut world, vec![]);
        for (k, id) in [a, b].into_iter().enumerate() {
            let v = world.entities[&id].velocity;
            let now = (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()));
            if let Some(before) = last[k] {
                let (n0, n1) = (f64::hypot(now.0, now.1), f64::hypot(before.0, before.1));
                let cos = (now.0 * before.0 + now.1 * before.1) / (n0 * n1).max(1e-12);
                if n0 >= speed / 4.0 && n1 >= speed / 4.0 && cos < -0.5 {
                    reversals += 1;
                }
            }
            last[k] = Some(now);
        }
    }
    assert_eq!(reversals, 0);
    assert!(gap(&world, a, b) >= -0.01 * 2.0 * radius(&world, a) - 1e-6);
    Ok(())
}

/// A body spawned onto a standing crowd leaves the overlap within 25 ticks, and
/// never into the wall beside the crowd.
#[test]
fn a_body_spawned_into_a_crowd_leaves_it_within_a_second_and_never_through_a_wall() -> TestResult {
    let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..64 {
        map.cell_mut(12, y)?.flags = CellFlags::empty();
    }
    let mut world = sim_fixtures::world(map, 0x0B0D);
    let unit = smallest_walker(&world)?;
    let mut crowd = Vec::new();
    for row in 0..4 {
        for column in 0..4 {
            crowd.push(world.spawn_unit(
                unit,
                PlayerId(0),
                at(10.0 - f64::from(column), 20.0 + f64::from(row)),
            )?);
        }
    }
    let r = radius(&world, crowd[0]);
    let late = world.spawn_unit(unit, PlayerId(0), at(10.5, 21.5))?;
    let mut cleared = None;
    for tick in 0..50 {
        step(&mut world, vec![]);
        let x = f64::from(world.entities[&late].position.x.to_f32());
        assert!(x + r <= 12.0 + 1e-3, "tick {tick}: into the wall at x {x}");
        let worst = crowd
            .iter()
            .map(|&c| gap(&world, late, c))
            .fold(f64::INFINITY, f64::min);
        if cleared.is_none() && worst >= -0.01 * 2.0 * r - 1e-6 {
            cleared = Some(tick);
        }
    }
    assert!(cleared.is_some_and(|t| t < 25), "cleared at {cleared:?}");
    assert_eq!(world.diagnostics(), []);
    Ok(())
}

/// B-158: in the mixed-priority gap scenes of development seeds 12, 15 and 16, lower-priority
/// walkers reach the clump of higher-priority arrivals at the shared point; each of them arrives,
/// none gives its `Move` up.
#[test]
fn mixed_priority_walkers_all_arrive_at_the_shared_point() -> TestResult {
    let options = RunOptions::default();
    for seed in [12, 15, 16] {
        let csv = run_range(Family::Gap, (seed, 1), false, 1, &options)?;
        let a = aggregate(Family::Gap.name(), &parse_csv(&csv));
        assert_eq!(a.get("giveups"), 0.0, "seed {seed}: give-ups");
        assert_eq!(a.get("deadlocks"), 0.0, "seed {seed}: deadlocks");
        assert_eq!(a.get("complete_scen"), 100.0, "seed {seed}: complete");
    }
    Ok(())
}

/// Arrival spreads only through arrivals. A walker that gave its `Move` up in front
/// of a closed way (here a line of friends on Hold Position across a corridor) is no witness, so a
/// second walker to the same point that touches it keeps its order instead of ending it short of
/// the way through.
#[test]
fn a_give_up_is_no_witness_of_the_arrival_chain() -> TestResult {
    let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    for x in 0..64 {
        for y in (0..64).filter(|y| !(30..33).contains(y)) {
            map.cell_mut(x, y)?.flags = CellFlags::empty();
        }
    }
    let mut world = sim_fixtures::world(map, 0x6A7E);
    let unit = smallest_walker(&world)?;
    let r = f64::from(world.catalog.get(unit)?.collision_radius.to_f32());
    let mut holders = Vec::new();
    // Holders edge to edge across the whole opening, so no walker squeezes past them.
    let mut y = 30.0 + r;
    loop {
        holders.push(world.spawn_unit(unit, PlayerId(0), at(30.5, y))?);
        if y + r >= 33.0 {
            break;
        }
        y = (y + 2.0 * r - 0.01).min(33.0 - r);
    }
    let first = world.spawn_unit(unit, PlayerId(0), at(20.0, 31.5))?;
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: PlayerId(0),
            entities: holders,
            order: UnitOrder::HoldPosition,
            queue: false,
        }],
    );
    step(&mut world, vec![move_to(first, 45.0, 31.5)]);
    let mut gave_up = false;
    for _ in 0..600 {
        step(&mut world, vec![]);
        if world.entities[&first].order_queue.is_empty() {
            gave_up = true;
            break;
        }
    }
    assert!(gave_up, "the first walker gives its blocked move up");
    let first_at = world.entities[&first].position;
    assert!(
        first_at.x < SimScalar::from_num(30.5),
        "it never got through: {first_at:?}"
    );
    let second = world.spawn_unit(unit, PlayerId(0), at(22.0, 31.5))?;
    step(&mut world, vec![move_to(second, 45.0, 31.5)]);
    for tick in 0..60 {
        step(&mut world, vec![]);
        assert!(
            !world.entities[&second].order_queue.is_empty(),
            "tick {tick}: the second walker ended its move on a give-up"
        );
    }
    assert!(gap(&world, first, second) <= 0.15, "the walkers touch");
    assert_eq!(world.diagnostics(), []);
    Ok(())
}

/// The aggregates of `family` over development seeds 1 to 20.
fn twenty(family: Family) -> Result<Aggregates, Box<dyn Error>> {
    let csv = run_range(family, (1, 20), false, 4, &RunOptions::default())?;
    Ok(aggregate(family.name(), &parse_csv(&csv)))
}

/// On 20 development seeds of the corridor family nobody queued behind the front rank gives its
/// target up, the queue does not oscillate (at most one visible reversal per thousand moving
/// unit-ticks, M1), nobody without room jitters (M3 ≤ 0.5), and every scene has somebody in
/// strike reach.
#[test]
fn ring_attackers_aim_for_gaps_and_the_rest_stand() -> TestResult {
    let csv = run_range(Family::Corridor, (1, 20), false, 4, &RunOptions::default())?;
    let rows = parse_csv(&csv);
    let corridor = aggregate(Family::Corridor.name(), &rows);
    assert_eq!(corridor.get("giveups"), 0.0, "corridor E1");
    let (m1, m3) = (corridor.get("M1"), corridor.get("M3"));
    assert!(m1 <= 1.0, "corridor T1 {m1}");
    assert!(m3 <= 0.5, "corridor M3 {m3}");
    for row in &rows {
        assert_ne!(row["in_range"], "0", "nobody reached: seed {}", row["seed"]);
    }
    Ok(())
}

/// On 20 development seeds of the arc family nobody without room at the ring jitters or circles
/// it (M3 ≤ 0.5).
#[test]
fn attackers_without_room_at_a_ring_stand() -> TestResult {
    let m3 = twenty(Family::Arc)?.get("M3");
    assert!(m3 <= 0.5, "arc M3 {m3}");
    Ok(())
}

/// Thirty ranged units attack one enemy whose ring has room for about eighteen. Those without a
/// place stand still. When an attacker on the near side dies, its place is taken within two
/// seconds; when one on the far side dies, one unit sets out at once, walks there round the
/// others and carries none of them along.
#[test]
fn a_place_that_opens_at_a_full_ring_is_taken_and_the_rest_stand() -> TestResult {
    let mut world = scratch_world(0x416E_0001)?;
    let target = world.spawn_unit(UnitTypeId(POST), RED, at(CENTRE.0, CENTRE.1))?;
    let mut units = Vec::new();
    for column in 0..5 {
        for row in 0..6 {
            let spot = at(20.0 - 1.6 * f64::from(column), 28.0 + 1.6 * f64::from(row));
            units.push(world.spawn_unit(UnitTypeId(FIGHTER), BLUE, spot)?);
        }
    }
    let attack = UnitOrder::AttackTarget {
        target,
        origin: AttackOrigin::Explicit,
    };
    let hold = order(RED, &[target], UnitOrder::HoldPosition);
    step(&mut world, vec![hold, order(BLUE, &units, attack)]);
    for _ in 0..600 {
        step(&mut world, vec![]);
    }
    let firing = |world: &SimWorld| -> Vec<EntityId> {
        let fires = |id: &&EntityId| {
            let entity = world.entities.get(id);
            entity.is_some_and(|e| e.is_alive() && e.cleanroom.mode == CleanroomMode::Attack)
        };
        units.iter().filter(fires).copied().collect()
    };
    let full = firing(&world).len();
    assert!((17..30).contains(&full), "{full} fire");
    let before = positions(&world);
    for _ in 0..50 {
        step(&mut world, vec![]);
    }
    for (id, was) in &before {
        let moved = exact_distance(world.entities[id].position, *was);
        assert!(moved < 0.01, "{id:?} stands, but went {moved}");
    }

    let x = |world: &SimWorld, id: &EntityId| world.entities[id].position.x;
    for (far, patience) in [(false, 50), (true, 200)] {
        let mut ring = firing(&world);
        ring.sort_by_key(|id| (x(&world, id), *id));
        let dies = if far { ring.last() } else { ring.first() };
        let dies = *dies.ok_or("an attacker")?;
        let before = positions(&world);
        world.entities.get_mut(&dies).ok_or("the attacker")?.hp = SimScalar::ZERO;
        for _ in 0..3 {
            step(&mut world, vec![]);
        }
        let walks = |id: &&EntityId| {
            let entity = world.entities.get(id);
            entity.is_some_and(|e| e.cleanroom.mode == CleanroomMode::Move)
        };
        assert!(units.iter().any(|id| walks(&id)), "far {far}: one sets out");
        let mut taken = None;
        for tick in 3..patience {
            step(&mut world, vec![]);
            if taken.is_none() && firing(&world).len() == full {
                taken = Some(tick);
            }
        }
        assert!(taken.is_some(), "far {far}: the place is still open");
        let fires = firing(&world);
        for (id, was) in before.iter().filter(|(id, _)| units.contains(id)) {
            // Who waited still waits near where it stood; who fired has not moved.
            if *id != dies && !fires.contains(id) {
                let moved = exact_distance(world.entities[id].position, *was);
                assert!(moved < 2.0, "far {far}: {id:?} went {moved}");
            }
        }
    }
    Ok(())
}

/// Eight melee units in a corridor one body wide, one at the enemy: the seven behind stand still,
/// facing it. When the first dies the next strikes within a second, and the whole queue has
/// moved up a place and stands again within two.
#[test]
fn a_queue_stands_and_moves_up_when_its_first_dies() -> TestResult {
    let scene = corpus::generate(Family::Corridor, 9, false);
    let mut play = ScenePlay::new(&scene, &RunOptions::default())?;
    for _ in 0..500 {
        play.step();
    }
    let (&pillar, units) = play.ids.split_first().ok_or("a pillar and its attackers")?;
    let mut queue = units.to_vec();
    queue.sort_by_key(|id| play.world.entities[id].position.x);
    let first = queue.pop().ok_or("an attacker")?;
    let strikes = |world: &SimWorld, id: EntityId| {
        world.entities[&id].cleanroom.mode == CleanroomMode::Attack
    };
    assert!(strikes(&play.world, first), "the first is at the enemy");
    let x = |world: &SimWorld| -> Vec<SimScalar> {
        queue
            .iter()
            .map(|id| world.entities[id].position.x)
            .collect()
    };
    let before = x(&play.world);
    for _ in 0..50 {
        play.step();
    }
    assert_eq!(x(&play.world), before, "the queue stands still");
    for id in &queue {
        let entity = &play.world.entities[id];
        let to = play.world.entities[&pillar].position - entity.position;
        let off = SimAngle::atan2(to.y, to.x).diff(entity.heading);
        assert!(off.abs() < 200, "{id:?} faces the enemy, off by {off}");
    }

    play.world.entities.get_mut(&first).ok_or("the first")?.hp = SimScalar::ZERO;
    for _ in 0..25 {
        play.step();
    }
    let next = *queue.last().ok_or("a second attacker")?;
    assert!(strikes(&play.world, next), "the next one strikes");
    for _ in 0..25 {
        play.step();
    }
    let after = x(&play.world);
    let place = SimScalar::from_num(1.5);
    for (id, (was, is)) in queue.iter().zip(before.iter().zip(&after)) {
        assert!(*is - *was > place, "{id:?} moved up only {:?}", *is - *was);
    }
    for _ in 0..25 {
        play.step();
    }
    assert_eq!(x(&play.world), after, "the queue stands again");
    Ok(())
}

/// A unit heading as a unit vector, `f64` for measurement only.
type Heading = (f64, f64);
/// A turn between two headings: the tick, its sign and its size in degrees.
type Turn = (u32, f64, f64);

/// The showcase army marches down the canyon without a zig-zag: no unit turns by more than 8° one
/// way and then more than 8° the other on consecutive ticks.
#[test]
#[ignore = "not the movement's behaviour yet: 4 of the 12 marchers zig-zag once each"]
fn the_canyon_march_has_no_zig_zag() -> TestResult {
    use sim_core::scenario::{PlayerSetup, StartLoadoutCatalog};
    use sim_map::MapFile;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let doc = MapFile::load(&dir.join("../../assets/maps/showcase_canyon.scmap.ron"))?.decode()?;
    let loadouts = StartLoadoutCatalog::load(dir.join("../../assets/catalog/start_loadouts.ron"))?;
    let players: Vec<PlayerSetup> = (0..2)
        .map(|player_slot| PlayerSetup {
            player_slot,
            loadout_slug: "battle_automaton".to_string(),
        })
        .collect();
    let mut world = sim_fixtures::scenario_world(&doc, &loadouts, &players, 1_592_639_215)?;
    // The march is judged over open ground, not round the hall.
    sim_fixtures::start_south(&mut world, PlayerId(0));
    let mut marchers = Vec::new();
    let mut fastest = SimScalar::ZERO;
    for (&id, entity) in &world.entities {
        let arch = world.catalog.get(entity.unit_type_id)?;
        let armed =
            arch.ground_weapon.is_some() || arch.air_weapon.is_some() || arch.weapon.is_some();
        if entity.owner == PlayerId(0)
            && !entity.is_immobile
            && arch.capabilities.harvester.is_none()
            && armed
        {
            marchers.push(id);
            fastest = fastest.max(arch.default_locomotion.max_speed);
        }
    }
    // The kept test's window: 16.2 world units at the fastest marcher's speed.
    let window = SimScalar::from_num(16.2)
        .checked_div(fastest)
        .ok_or("a mobile marcher")?
        .saturating_ceil()
        .saturating_to_u32();
    let target = at(52.5, 52.5);
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: PlayerId(0),
            entities: marchers.clone(),
            order: UnitOrder::AttackMove { target },
            queue: false,
        }],
    );
    // Per unit: the last heading and the last turn (tick, sign, degrees), as the kept test counts.
    let mut last: std::collections::BTreeMap<EntityId, (Heading, Option<Turn>)> =
        std::collections::BTreeMap::new();
    let mut zig_zags = Vec::new();
    for tick in 1..=window {
        step(&mut world, vec![]);
        for &id in &marchers {
            let Some(entity) = world.entities.get(&id) else {
                continue;
            };
            let (vx, vy) = (
                f64::from(entity.velocity.x.to_f32()),
                f64::from(entity.velocity.y.to_f32()),
            );
            let speed = vx.hypot(vy);
            if speed < 0.01 {
                continue;
            }
            let heading = (vx / speed, vy / speed);
            let turn = last.get(&id).map(|&((px, py), _)| {
                let angle = (heading.0 * px + heading.1 * py)
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees();
                let cross = px * heading.1 - py * heading.0;
                let sign = if cross > 0.02 {
                    1.0
                } else if cross < -0.02 {
                    -1.0
                } else {
                    0.0
                };
                (tick, sign, angle)
            });
            if let (Some((_, sign, angle)), Some((_, Some((prev_tick, prev_sign, prev_angle))))) =
                (turn, last.get(&id))
            {
                if *prev_tick == tick - 1
                    && tick > 3
                    && prev_sign * sign < 0.0
                    && angle > 8.0
                    && *prev_angle > 8.0
                {
                    zig_zags.push((id, tick));
                }
            }
            let kept = turn.or_else(|| last.get(&id).and_then(|entry| entry.1));
            last.insert(id, (heading, kept));
        }
    }
    assert_eq!(
        zig_zags,
        [],
        "velocity zig-zags (> 8° each way on consecutive ticks)"
    );
    assert_eq!(world.diagnostics(), []);
    Ok(())
}
