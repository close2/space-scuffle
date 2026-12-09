//! # Integration Test: The Contact Solver's Data and Shares (plan `2026-11-20-contact-solver` WP2)
//!
//! Pins, through public APIs, what the solver pipeline will rest on:
//! - the iteration count in the shipped `movement_rules.ron` is at least C-3's bound
//!   `⌈ln(δ_move / ρ) / ln(5/6)⌉`, `ρ` recomputed from the shipped catalog as the largest
//!   `(s_a + s_b) / (r_a + r_b)` over pairs of mobile ground archetypes, `s` the top speed times the
//!   archetype's largest speed multiplier (Overclock, attack dash), so a faster unit or a smaller
//!   radius in the catalog fails this test until the data follows;
//! - `contact_shares` answers C-2's table for the public cases;
//! - the shipped file runs the legacy pipeline until the plan's switch-over (WP6);
//! - the determinism probe of plan `2026-11-27-gated-movement` (`WP0a`, W0-T9 and W0-T10):
//!   rotating the processing order by offset 0 is the shipped world, and the offset never
//!   enters the checksum;
//! - the crowd extension C-3′ of plan `2026-11-26-friend-crowd-overlap` ships switched off
//!   (`crowd_iterations` equal to `iterations`, owner question Q0118), and a catalog that switches
//!   it on reaches the solver of a running world: a dense battle then runs ticks past K, and with
//!   it off none, every world equal to the shipped one (the solver-level properties P-1 to P-7
//!   are unit tests of `movement::solver`, whose solver is crate-private).

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use sim_core::catalog::{ContactRules, MovementPipeline, MovementRules, RuntimeCatalogs};
use sim_core::movement::solver::{contact_shares, ContactParty, PairShares, ShareRules};
use sim_core::{SimWorld, UnitCatalog};
use sim_fixtures::harness::corpus::{Lattice, ScratchArchetype, LATTICE};
use sim_fixtures::matchup::{BattleRun, Matrix, MATRIX_RON};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick,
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

#[test]
fn the_shipped_iteration_count_meets_the_catalogs_bound() {
    let catalogs = sim_fixtures::shipped_catalogs();
    let rules = catalogs.units.movement_rules().contact();
    let ground: Vec<(f64, f64, String)> = catalogs
        .units
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground && !a.is_immobile_by_default()
        })
        .map(|a| {
            let multiplier = [
                a.overclock.map(|o| o.speed_multiplier),
                a.capabilities.attack_dash.map(|d| d.speed_multiplier),
            ]
            .into_iter()
            .flatten()
            .map(|m| f64::from(m.to_f32()))
            .fold(1.0_f64, f64::max);
            (
                f64::from(a.default_locomotion.max_speed.to_f32()) * multiplier,
                f64::from(a.collision_radius.to_f32()),
                a.slug.clone(),
            )
        })
        .collect();
    let mut worst = (0.0_f64, String::new());
    for (i, a) in ground.iter().enumerate() {
        for b in &ground[i..] {
            let rho = (a.0 + b.0) / (a.1 + b.1);
            if rho > worst.0 {
                worst = (rho, format!("{} / {}", a.2, b.2));
            }
        }
    }
    let moving = f64::from(rules.moving_overlap_permille) / 1000.0;
    let bound = ((moving / worst.0).ln() / (5.0_f64 / 6.0).ln()).ceil();
    assert!(
        f64::from(rules.iterations) >= bound,
        "iterations {} below the bound {bound} of ρ {:.3} ({})",
        rules.iterations,
        worst.0,
        worst.1
    );
}

/// WP4 (`2026-11-28-unified-crowd-horizon`): the shipped rules run the `Horizon` pipeline, with
/// D-β (Q0092) and D-δ (Q0095) retained for `Solver` regression runs.
#[test]
fn the_shipped_rules_run_the_horizon_pipeline() {
    let rules = sim_fixtures::shipped_catalogs()
        .units
        .movement_rules()
        .contact();
    assert_eq!(rules.pipeline, MovementPipeline::Horizon);
    assert!(rules.moving_friends_push, "D-β is on by default (Q0092)");
    assert!(
        rules.nudge_engaged_along_ring,
        "D-δ is on by default (Q0095)"
    );
}

#[test]
fn contact_shares_answer_the_push_table() {
    let base = ContactParty {
        owner: PlayerId(0),
        push_priority: 10,
        fixed: false,
        holding: false,
        engaged: false,
        idle: false,
        moving: true,
        nudge: None,
    };
    let (zero, half, one) = (SimScalar::ZERO, SimScalar::HALF, SimScalar::ONE);
    let enemy = ContactParty {
        owner: PlayerId(1),
        ..base
    };
    let idle = ContactParty {
        idle: true,
        moving: false,
        ..base
    };
    let holding = ContactParty {
        holding: true,
        moving: false,
        ..base
    };
    assert_eq!(
        contact_shares(
            &base,
            &enemy,
            ShareRules {
                moving_friends_push: true
            }
        ),
        PairShares::Weights(half, half)
    );
    assert_eq!(
        contact_shares(
            &base,
            &idle,
            ShareRules {
                moving_friends_push: true
            }
        ),
        PairShares::Weights(zero, one)
    );
    assert_eq!(
        contact_shares(
            &base,
            &holding,
            ShareRules {
                moving_friends_push: true
            }
        ),
        PairShares::Weights(one, zero)
    );
    assert_eq!(
        contact_shares(
            &base,
            &base,
            ShareRules {
                moving_friends_push: false
            }
        ),
        PairShares::ByApproach
    );
}

/// WP1 (plan `2026-11-26-friend-crowd-overlap`): C-3′ ships latent, its cap equal to C-3's K.
#[test]
fn the_crowd_extension_ships_switched_off() {
    let rules = sim_fixtures::shipped_catalogs()
        .units
        .movement_rules()
        .contact();
    assert_eq!(rules.crowd_iterations, u16::from(rules.iterations));
    assert!(!rules.crowd_extension_on());
}

/// The shipped catalogs on `MovementPipeline::Solver` with C-3′'s cap set to `crowd_iterations`.
fn with_crowd_iterations(crowd_iterations: u16) -> Result<RuntimeCatalogs, Box<dyn Error>> {
    let mut catalogs = sim_fixtures::shipped_catalogs();
    let rules = catalogs.units.movement_rules();
    let contact = ContactRules {
        pipeline: MovementPipeline::Solver,
        crowd_iterations,
        ..rules.contact()
    };
    catalogs
        .units
        .set_movement_rules(rules.with_contact(contact)?);
    Ok(catalogs)
}

/// Plays the first `ticks` ticks of battle 26 (100 zergling analogues against 6 colossus
/// analogues, seed 15) with `catalogs`; returns each tick's solver iterations and checksum.
fn battle_26(catalogs: RuntimeCatalogs, ticks: u32) -> Result<Vec<(u16, u64)>, Box<dyn Error>> {
    let matrix = Matrix::from_ron_str(MATRIX_RON)?;
    let battle = matrix.battle("26_100_lings_vs_6_colossi")?;
    let mut run = BattleRun::new(battle, catalogs, 15, matrix.jitter_for(15))?;
    let mut out = Vec::new();
    while !run.is_finished() && run.ticks_played() < ticks {
        assert!(run.step().is_empty(), "no diagnostics");
        out.push((run.world.contact_iterations(), run.world.compute_checksum()));
    }
    Ok(out)
}

/// WP1 (plan `2026-11-26-friend-crowd-overlap`): the catalog's `crowd_iterations` reaches the
/// solver. With C-3′ switched off in a test catalog, battle 26's first 150 ticks never run past
/// K and every tick's checksum equals `Solver`'s default; switched on (cap 151, P-1's value
/// on this catalog), its crowd runs ticks past K, and only ticks that did so or followed one
/// differ.
#[test]
fn the_catalogs_crowd_cap_reaches_the_solver() -> Result<(), Box<dyn Error>> {
    let k = sim_fixtures::shipped_catalogs()
        .units
        .movement_rules()
        .contact()
        .iterations;
    let solver_default = battle_26(with_crowd_iterations(u16::from(k))?, 150)?;
    let off = battle_26(with_crowd_iterations(u16::from(k))?, 150)?;
    assert_eq!(off, solver_default);
    assert!(off
        .iter()
        .all(|&(iterations, _)| iterations <= u16::from(k)));
    let on = battle_26(with_crowd_iterations(151)?, 150)?;
    let first_extended = on
        .iter()
        .position(|&(iterations, _)| iterations > u16::from(k))
        .ok_or("battle 26's crowd runs a tick past K")?;
    assert!(on.iter().all(|&(iterations, _)| iterations <= 151));
    assert_eq!(on[..first_extended], solver_default[..first_extended]);
    assert_ne!(on[first_extended].1, solver_default[first_extended].1);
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

fn scratch_catalog(rules: MovementRules) -> Result<UnitCatalog, Box<dyn Error>> {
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
    let mut catalog =
        UnitCatalog::from_ron_str(&factions, &format!("(units: [{}])", entries.join(",")))?;
    catalog.set_movement_rules(rules);
    Ok(catalog)
}

fn rules_on(pipeline: MovementPipeline) -> Result<MovementRules, Box<dyn Error>> {
    let rules = sim_fixtures::harness::shipped_rules();
    Ok(rules.with_contact(ContactRules {
        pipeline,
        ..rules.contact()
    })?)
}

fn scratch_world(rules: MovementRules, seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::try_world(map, seed)?;
    world.catalog = scratch_catalog(rules)?;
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

/// E2-T3 under `Horizon` (`WP8`): a walker on `Move` due east that starts touching a standing
/// enemy post on its south-east slides past the post (`end.0 > CENTRE.0 + sum`), never moves the
/// post (`0` raw units), and keeps overlap within [`ROUNDING`] on every tick.
#[test]
fn a_grazing_walker_slides_along_an_enemy_under_horizon() -> TestResult {
    let mut world = scratch_world(rules_on(MovementPipeline::Horizon)?, 0x0E2_0003)?;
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
        "the walker did not get past under Horizon: {end:?}"
    );
    Ok(())
}

/// E2-T3 half-unit-short walker under `Horizon` (`WP11`): a walker on `Move` due east spawned
/// `0.5` world units west of grazing contact approaches and slides past the stationary enemy post
/// (`end.0 > CENTRE.0 + sum`) while moving the post `0` raw units and keeping overlap within
/// [`ROUNDING`] on every tick.
#[test]
fn walker_half_a_unit_short_passes_stationary_enemy_without_moving_it_under_horizon() -> TestResult
{
    let mut world = scratch_world(rules_on(MovementPipeline::Horizon)?, 0x0E2_0003)?;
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
        "the walker did not get past under Horizon: {end:?}"
    );
    Ok(())
}

/// E2-T5's scene under `Horizon` (`WP8`): both 2-cell corridor and open field.
fn press_through_a_friend_on_horizon(rows: Option<u32>) -> Result<f64, Box<dyn Error>> {
    let horizon = rules_on(MovementPipeline::Horizon)?;
    let mut world = match rows {
        Some(rows) => {
            let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
            let walkable = CORRIDOR_ROW..CORRIDOR_ROW + rows;
            for y in (0..64).filter(|y| !walkable.contains(y)) {
                for x in 0..64 {
                    map.cell_mut(x, y)?.flags = sim_map::CellFlags::empty();
                }
            }
            let mut w = sim_fixtures::try_world(map, 0x0E2_0005)?;
            w.catalog = scratch_catalog(horizon)?;
            w
        }
        None => scratch_world(horizon, 0x0E2_0005)?,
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
    let mut worst = 0.0_f64;
    for tick in 0..150 {
        step(&mut world, vec![]);
        assert_eq!(
            position(&world, post)?,
            start,
            "{rows:?}: the post moved at tick {tick}"
        );
        let gap = exact_distance(position(&world, idle)?, start) - (big + block);
        assert!(gap >= -ROUNDING, "{rows:?}: tick {tick}: overlap {}", -gap);
        let friends = exact_distance(position(&world, idle)?, position(&world, walker)?);
        worst = worst.max((2.0 * block - friends) / (2.0 * block));
    }
    let gap = exact_distance(position(&world, idle)?, start) - (big + block);
    assert!(
        gap <= 1.0 / 64.0,
        "{rows:?}: the idle friend stopped {gap} short of the post"
    );
    Ok(worst)
}

/// E2-T5 under `Horizon` (`WP8`): walker pushes idle friend up to standing enemy post (`gap <= 1/64`),
/// post moves `0`, and `held_by_enemy` transfer bounds friend overlap to `<= 5%` in both corridor
/// and open field.
#[test]
fn a_body_pressed_by_friends_stops_at_an_enemy_under_horizon() -> TestResult {
    let corridor = press_through_a_friend_on_horizon(Some(2))?;
    let open = press_through_a_friend_on_horizon(None)?;
    assert!(
        corridor <= 0.05,
        "corridor friend overlap exceeded 5%: {corridor:.4}"
    );
    assert!(open <= 0.05, "open friend overlap exceeded 5%: {open:.4}");
    Ok(())
}

/// A3-T1 under `Horizon` (`WP8`): neither a melee nor a ranged attacker whose target walks away is
/// pushed out of its weapon band by pressing allies (`left_band == false` on every tick).
#[test]
fn an_attacker_whose_target_steps_away_is_not_pushed_out_of_its_band_under_horizon() -> TestResult {
    use sim_fixtures::trace::contact_checks::{left_band, standing_of};
    for ranged in [false, true] {
        let mut world = scratch_world(rules_on(MovementPipeline::Horizon)?, 0x0A3_0001)?;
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
            let proposed = world.proposed_step(attacker).unwrap_or(SimVec2::ZERO);
            if held && proposed == SimVec2::ZERO {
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
