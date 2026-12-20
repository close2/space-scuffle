//! Behaviour of the movement harness of plan `2026-11-20-contact-solver` (WP1).
//!
//! # Responsibility
//! Pins what the harness's verdicts rest on: the generator is a pure function of `(family, seed)`
//! on the 1/64 lattice and a relabelled scene differs only in its spawn order; the metrics count
//! what §6.3 defines on synthetic tracks a test writes into a world by hand (M1's amplitude and
//! cosine floors, M2's and M3's waste); the gap family's potential falls along the way through
//! the gap; the sign test and the Wilson interval give known values; and five seeds of every
//! family play without a simulation diagnostic and give the same CSV twice.
//!
//! # How it fits
//! The harness only reads the simulation, so these tests drive its meter with positions set
//! directly on a world's entities, and its runner with real scenes.
//!
//! # Invariants
//! - Expected values are worked out by hand from the definitions of §6.3, not copied from a run.

use sim_fixtures::harness::corpus::{
    generate, is_melee_reach, Answer, Role, ScratchArchetype, RADII, SPEEDS,
};
use sim_fixtures::harness::metrics::{reverses, ScenarioMeter};
use sim_fixtures::harness::report::{aggregate, parse_csv, sign_test, verdicts, wilson, Run};
use sim_fixtures::harness::{build_world, run_range, Family, RunOptions};
use sim_types::{SimScalar, SimVec2, Tick, TickBundle};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const SCENES: [Family; 5] = [
    Family::Gap,
    Family::Arc,
    Family::Cross,
    Family::Corridor,
    Family::Corner,
];

#[test]
fn the_generator_is_a_pure_function_of_family_and_seed_on_the_lattice() {
    for family in SCENES {
        for seed in 1..=40 {
            let scene = generate(family, seed, false);
            assert_eq!(scene, generate(family, seed, false), "{family:?} {seed}");
            for arch in &scene.archetypes {
                assert!(
                    RADII.contains(&arch.radius) || arch.speed == "0.0" || family == Family::Gap,
                    "{family:?} {seed}: radius {}",
                    arch.radius
                );
                assert!(SPEEDS.contains(&arch.speed) || arch.speed == "0.0");
            }
            for spawn in &scene.spawns {
                // A lattice coordinate converts to Q32.32 exactly: shifting back loses nothing.
                for value in [spawn.at.0, spawn.at.1] {
                    assert_eq!((value << 26) >> 26, value);
                    assert!(value > 0, "{family:?} {seed}: {spawn:?}");
                }
            }
            assert!(
                scene.ticks > 0 && !scene.spawns.is_empty(),
                "{family:?} {seed}"
            );
        }
        assert_ne!(generate(family, 1, false), generate(family, 2, false));
    }
}

#[test]
fn a_relabelled_scene_differs_only_in_spawn_order() {
    for family in SCENES {
        let mut permuted = 0;
        for seed in 1..=20 {
            let original = generate(family, seed, false);
            let relabelled = generate(family, seed, true);
            assert!(relabelled.relabel);
            let mut a = original.spawns.clone();
            let mut b = relabelled.spawns.clone();
            permuted += usize::from(a != b);
            a.sort_by_key(|s| (s.at, s.owner, s.archetype));
            b.sort_by_key(|s| (s.at, s.owner, s.archetype));
            assert_eq!(a, b, "{family:?} {seed}");
            assert_eq!(original.params, relabelled.params);
            assert_eq!(original.map, relabelled.map);
            assert_eq!(original.archetypes, relabelled.archetypes);
            assert_eq!(
                (original.ticks, original.expected),
                (relabelled.ticks, relabelled.expected)
            );
        }
        assert!(permuted >= 18, "{family:?}: only {permuted} of 20 permuted");
    }
}

#[test]
fn m1_counts_a_reversal_only_above_a_quarter_speed_and_below_cosine_minus_one_half() {
    let v = 0.2;
    // Straight back, both steps a quarter of the speed: counts.
    assert!(reverses((0.05, 0.0), (-0.05, 0.0), v / 4.0, -0.5));
    // Both steps just short of a quarter speed: does not.
    assert!(!reverses((0.049, 0.0), (-0.049, 0.0), v / 4.0, -0.5));
    // One long, one short: does not.
    assert!(!reverses((0.2, 0.0), (-0.04, 0.0), v / 4.0, -0.5));
    // Cosine −0.6 counts; cosine −0.4 does not.
    let angle = (-0.6_f64).acos();
    assert!(reverses(
        (0.1, 0.0),
        (0.1 * angle.cos(), 0.1 * angle.sin()),
        v / 4.0,
        -0.5
    ));
    let angle = (-0.4_f64).acos();
    assert!(!reverses(
        (0.1, 0.0),
        (0.1 * angle.cos(), 0.1 * angle.sin()),
        v / 4.0,
        -0.5
    ));
}

/// A cross scene's world, with the meter on it, and the first walker's id; nobody has an order.
fn still_scene() -> Result<(sim_core::SimWorld, ScenarioMeter, EntityId), Box<dyn Error>> {
    let scene = generate(Family::Cross, 3, false);
    let (world, ids) = build_world(&scene, &RunOptions::default())?;
    let meter = ScenarioMeter::new(&world, &scene, &ids);
    Ok((world, meter, ids[0]))
}

fn place(world: &mut sim_core::SimWorld, id: EntityId, x: f64, y: f64) -> TestResult {
    let entity = world.entities.get_mut(&id).ok_or("unit")?;
    entity.position = SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    world.current_tick += 1;
    Ok(())
}

#[test]
fn the_meter_counts_reversals_and_waste_on_a_synthetic_track() -> TestResult {
    let (mut world, mut meter, id) = still_scene()?;
    let start = world.entities[&id].position;
    let (x0, y0) = (f64::from(start.x.to_f32()), f64::from(start.y.to_f32()));
    // One second forth and back along x by 0.1 a tick (the scene's speed is 0.1): 12 steps out,
    // 13 back. Every turn is one reversal of steps of a full speed.
    let mut x = x0;
    for tick in 0..25 {
        x += if tick < 12 { 0.1 } else { -0.1 };
        place(&mut world, id, x, y0)?;
        meter.observe(&world);
    }
    let row = meter.finish();
    assert_eq!(row.rev_amp, 1, "{row:?}");
    assert_eq!(row.rev_amp_hi, 1);
    assert_eq!(row.moving_ticks, 25);
    // E4 (plan Amendment 7): the unit has no order, so its reversal and its moving ticks are all
    // idle ones.
    assert_eq!(row.rev_amp_idle, 1);
    assert_eq!(row.moving_ticks_idle, 25);
    // M2: 25 steps of 0.1 walked, net displacement 0.1: 2.4 wasted of 2.5.
    assert!((row.path - 2.5).abs() < 1e-6, "{}", row.path);
    assert!((row.wasted - 2.4).abs() < 1e-6, "{}", row.wasted);
    Ok(())
}

#[test]
fn standing_waste_counts_only_the_last_250_ticks() -> TestResult {
    let scene = generate(Family::Cross, 3, false);
    let (mut world, ids) = build_world(&scene, &RunOptions::default())?;
    let mut meter = ScenarioMeter::new(&world, &scene, &ids);
    let id = ids[0];
    let start = world.entities[&id].position;
    let (x0, y0) = (f64::from(start.x.to_f32()), f64::from(start.y.to_f32()));
    let ticks = scene.ticks;
    for tick in 0..ticks {
        // Jitters by 0.01 back and forth every tick: 0.01 of path a tick, no net displacement over
        // an even number of ticks.
        let x = if tick % 2 == 0 { x0 + 0.01 } else { x0 };
        place(&mut world, id, x, y0)?;
        meter.observe(&world);
    }
    let row = meter.finish();
    // The tail starts after tick `ticks − 250`; 250 jitter steps of 0.01, net 0 or 0.01.
    assert!(
        row.standing_wasted > 2.48 && row.standing_wasted <= 2.5 + 1e-6,
        "{}",
        row.standing_wasted
    );
    Ok(())
}

#[test]
fn the_gap_potential_falls_along_the_straight_path_through_the_gap() -> TestResult {
    let scene = generate(Family::Gap, 4, false);
    let Answer::Wall { opening, .. } = scene.answer else {
        return Err("a gap scene has a wall".into());
    };
    let Role::GroupMove { goal } = scene.spawns[0].role else {
        return Err("gap walkers share a move".into());
    };
    let (world, ids) = build_world(&scene, &RunOptions::default())?;
    let meter = ScenarioMeter::new(&world, &scene, &ids);
    let start = scene.spawns[0].at;
    let lattice = |v: i64| f64::from(i32::try_from(v).unwrap_or(i32::MAX)) / 64.0;
    let points = [start, opening, goal];
    let mut previous = f64::INFINITY;
    for leg in points.windows(2) {
        for step in 0..=20 {
            let t = f64::from(step) / 20.0;
            let at = (
                lattice(leg[0].0) + t * (lattice(leg[1].0) - lattice(leg[0].0)),
                lattice(leg[0].1) + t * (lattice(leg[1].1) - lattice(leg[0].1)),
            );
            let phi = meter.potential_of(0, at);
            assert!(phi <= previous + 1e-9, "{phi} after {previous} at {at:?}");
            previous = phi;
        }
    }
    assert!(previous < 1e-9, "Φ at the goal is {previous}");
    Ok(())
}

#[test]
fn the_sign_test_and_wilson_interval_give_known_values() {
    let rows = |values: &[u32]| {
        parse_csv(&format!(
            "rev_amp\n{}",
            values
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        ))
    };
    // Ten positive differences, none negative: p = 2 · 2^-10.
    let (p, pos, neg) = sign_test(&rows(&[5; 10]), &rows(&[1; 10]), "rev_amp");
    assert_eq!((pos, neg), (10, 0));
    assert!((p - 2.0 / 1024.0).abs() < 1e-12, "{p}");
    // Five each way and ties: p = 1.
    let a = rows(&[1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 3]);
    let b = rows(&[0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 3]);
    assert_eq!(sign_test(&a, &b, "rev_amp"), (1.0, 5, 5));
    // Six to two: p = 2 · (1 + 8 + 28) / 256 = 0.2890625.
    let a = rows(&[1, 1, 1, 1, 1, 1, 0, 0]);
    let b = rows(&[0, 0, 0, 0, 0, 0, 1, 1]);
    assert!((sign_test(&a, &b, "rev_amp").0 - 0.289_062_5).abs() < 1e-12);
    // Wilson, 5 of 10 at 95 %: 0.5 [0.2366, 0.7634].
    let (share, low, high) = wilson(5, 10);
    assert!((share - 0.5).abs() < 1e-12);
    assert!(
        (low - 0.236_6).abs() < 1e-4 && (high - 0.763_4).abs() < 1e-4,
        "{low} {high}"
    );
}

#[test]
fn five_seeds_of_every_family_play_without_diagnostics_and_repeat_exactly() -> TestResult {
    for family in [SCENES.as_slice(), &[Family::Mirror]].concat() {
        let first = run_range(family, (1, 5), false, 2, &RunOptions::default())?;
        let again = run_range(family, (1, 5), false, 3, &RunOptions::default())?;
        assert_eq!(first, again, "{family:?}");
        for row in parse_csv(&first) {
            assert_eq!(
                row.get("diagnostics").map(String::as_str),
                Some("0"),
                "{family:?} {row:?}"
            );
        }
        if family != Family::Mirror {
            let relabelled = run_range(family, (1, 5), true, 2, &RunOptions::default())?;
            assert_eq!(parse_csv(&relabelled).len(), 5);
        }
    }
    Ok(())
}

#[test]
fn a_harness_world_steps_like_any_world() -> TestResult {
    let scene = generate(Family::Arc, 2, false);
    let (mut world, ids) = build_world(&scene, &RunOptions::default())?;
    assert_eq!(ids.len(), scene.spawns.len());
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands: Vec::new(),
        state_checksum: None,
    });
    assert_eq!(world.diagnostics(), []);
    Ok(())
}

/// E1 and E4 of plan Amendment 7 on hand-written rows: M1 splits into ticks under an order and
/// idle ticks, and in the ring families a single give-up fails T4 (the pillar lives and a route
/// reaches range in every such scene).
#[test]
fn ring_give_ups_fail_t4_and_m1_splits_by_order() {
    let header = "family,seed,expected,in_range,units,giveups,rev_amp,moving_ticks,rev_amp_idle,\
                  moving_ticks_idle";
    let rows = |giveups: u32| {
        parse_csv(&format!(
            "{header}\narc,1,4,4,4,{giveups},6,3000,4,1000\narc,2,4,4,4,0,0,1000,0,0\n"
        ))
    };
    let split = aggregate("arc", &rows(0));
    // Under an order: 2 reversals in 3,000 moving ticks; idle: 4 in 1,000.
    assert!((split.get("M1_order") - 2.0 / 3.0).abs() < 1e-9);
    assert!((split.get("M1_idle") - 4.0).abs() < 1e-9);
    let run = |label: &str, giveups: u32| {
        let mut run = Run {
            label: label.to_owned(),
            ..Run::default()
        };
        run.scenes.insert("arc".to_owned(), rows(giveups));
        run
    };
    let held = verdicts(&[run("today", 0), run("new", 0)]);
    assert!(held.contains("| T4 | arc | holds |"), "{held}");
    let failed = verdicts(&[run("today", 0), run("new", 1)]);
    assert!(failed.contains("| T4 | arc | **fails** |"), "{failed}");
}

/// D-S (plan Amendment 11): an attacker under its order that makes no progress for ten seconds
/// while its ring is empty counts as stuck with room, from the 250th tick on; an attacker
/// without an order never counts.
#[test]
fn an_attacker_held_short_of_an_empty_ring_is_stuck_with_room() -> TestResult {
    let scene = generate(Family::Arc, 3, false);
    let (mut world, ids) = build_world(&scene, &RunOptions::default())?;
    let mut idle = ScenarioMeter::new(&world, &scene, &ids);
    for _ in 0..260 {
        idle.observe(&world);
    }
    assert_eq!(idle.finish().stuck_with_room, 0);
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands: sim_fixtures::harness::opening_commands(&scene, &ids),
        state_checksum: None,
    });
    // Held where it stands: the world is not stepped again, so no attacker moves.
    let mut meter = ScenarioMeter::new(&world, &scene, &ids);
    for _ in 0..260 {
        meter.observe(&world);
    }
    let attackers = u32::try_from(ids.len() - 1)?;
    // Progress is set on the first tick observed (tick 1), so ticks 251 to 260 count: ten per
    // attacker.
    assert_eq!(meter.finish().stuck_with_room, attackers * 10);
    Ok(())
}

/// Plan `2026-11-28-unified-crowd-horizon` §32.6, test 4 of §32.7: a scratch weapon of reach at
/// most one world unit carries the melee flag, as every 5.0.14 weapon of `Range` ≤ 1 that a
/// playable unit uses carries `Options Melee` (§32.2), and a longer one does not. Read back
/// through the catalog loader, as the harness's worlds read it.
#[test]
fn a_scratch_weapon_of_touch_reach_parses_as_melee() -> TestResult {
    let cases = [
        ("0.1", true),
        ("0.25", true),
        ("0.5", true),
        ("0.75", true),
        ("1", true),
        ("2", false),
        ("4", false),
    ];
    let factions = sim_fixtures::shipped_factions();
    let faction = factions
        .factions()
        .next()
        .map(|f| f.slug.clone())
        .ok_or("the shipped catalog has no faction")?;
    for (range, melee) in cases {
        let arch = ScratchArchetype {
            radius: RADII[1],
            speed: SPEEDS[0],
            range: Some(range),
            priority: 10,
        };
        let ron = format!("(units: [{}])", arch.ron("scratch_reach", 1, &faction));
        let catalog = sim_core::UnitCatalog::from_ron_str(&factions, &ron)?;
        let archetype = catalog.get(sim_types::UnitTypeId(1))?;
        let weapon = archetype
            .weapon
            .as_ref()
            .ok_or("an armed scratch archetype")?;
        assert_eq!(weapon.melee, melee, "range {range}");
        assert_eq!(is_melee_reach(range), melee, "range {range}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Plan `2026-11-27-gated-movement` WP0a: the eight new families, their known answers, the
// meters those answers read, and the permutation mode. The known answers are stated by the
// plan (§5.2) before any `Gated` code; these tests pin that each meter counts what its answer
// names, on tracks written by hand, and that a scene that breaks the answer is judged broken.
// ---------------------------------------------------------------------------------------------

use sim_fixtures::harness::answers::{judge, KnownAnswer, LaneUse};
use sim_fixtures::harness::corpus::{CueOrder, Lattice};
use sim_fixtures::harness::metrics::known::{KnownMeter, KnownRow};
use sim_fixtures::harness::metrics::ScenarioRow;
use sim_fixtures::harness::{permutation_range, PermutationRow};
use sim_fixtures::trace::contact_checks::moved_by_others;
use sim_types::{EntityId, UnitOrder};

/// A world point from sixty-fourths, in world units as `f64`.
fn lattice_point(at: (Lattice, Lattice)) -> (f64, f64) {
    let world = |v: Lattice| f64::from(i32::try_from(v).unwrap_or(i32::MAX)) / 64.0;
    (world(at.0), world(at.1))
}

/// A scene, its world, its units' ids in spawn order, and the known-answer meter on it.
type KnownScene = (
    sim_fixtures::harness::corpus::Scenario,
    sim_core::SimWorld,
    Vec<EntityId>,
    KnownMeter,
);

/// The scene of `family` and `seed` built into a world, with the known-answer meter on it.
fn known_scene(family: Family, seed: u64) -> Result<KnownScene, Box<dyn Error>> {
    let scene = generate(family, seed, false);
    let (world, ids) = build_world(&scene, &RunOptions::default())?;
    let meter = KnownMeter::new(&world, &scene, &ids).ok_or("a new family has a known answer")?;
    Ok((scene, world, ids, meter))
}

/// The spawn indices whose role satisfies `pick`.
fn spawns_where(
    scene: &sim_fixtures::harness::corpus::Scenario,
    pick: impl Fn(&Role) -> bool,
) -> Vec<usize> {
    scene
        .spawns
        .iter()
        .enumerate()
        .filter(|(_, spawn)| pick(&spawn.role))
        .map(|(index, _)| index)
        .collect()
}

/// W0-T1: every new family is a pure function of family and seed on the 1/64 lattice, and a
/// relabelled scene differs from it only in its spawn order.
#[test]
fn new_families_are_pure_functions_of_family_and_seed() {
    for family in Family::NEW {
        for seed in 1..=20 {
            let scene = generate(family, seed, false);
            assert_eq!(scene, generate(family, seed, false), "{family:?} {seed}");
            assert!(scene.known.is_some(), "{family:?} {seed}: no known answer");
            assert!(scene.ticks > 0 && !scene.spawns.is_empty(), "{family:?}");
            for spawn in &scene.spawns {
                for value in [spawn.at.0, spawn.at.1] {
                    assert_eq!((value << 26) >> 26, value);
                    assert!(value > 0, "{family:?} {seed}: {spawn:?}");
                }
                let (x, y) = lattice_point(spawn.at);
                let (w, h) = scene.map.size;
                assert!(x < f64::from(w) && y < f64::from(h), "{family:?} {seed}");
            }
            let relabelled = generate(family, seed, true);
            let mut a = scene.spawns.clone();
            let mut b = relabelled.spawns.clone();
            a.sort_by_key(|s| (s.at, s.owner, s.archetype));
            b.sort_by_key(|s| (s.at, s.owner, s.archetype));
            assert_eq!(a, b, "{family:?} {seed}");
            assert_eq!(
                (&scene.map, &scene.archetypes, &scene.script, scene.known),
                (
                    &relabelled.map,
                    &relabelled.archetypes,
                    &relabelled.script,
                    relabelled.known
                )
            );
        }
        assert_ne!(generate(family, 1, false), generate(family, 2, false));
        assert_eq!(Family::parse(family.name()), Some(family));
    }
}

/// W0-T2: a holder displaced by others counts (its unit-tick and its displacement), a holder
/// that only turns does not, and a walker's displacement is never a holder's.
#[test]
fn held_moved_counts_a_displaced_holder_and_not_a_turning_one() -> TestResult {
    let (scene, mut world, ids, mut meter) = known_scene(Family::HoldLine, 3)?;
    let holder = ids[*spawns_where(&scene, |r| *r == Role::Hold)
        .first()
        .ok_or("a holder")?];
    let walker = ids[*spawns_where(&scene, |r| matches!(r, Role::GroupMove { .. }))
        .first()
        .ok_or("a walker")?];
    let entity = world.entities.get_mut(&holder).ok_or("unit")?;
    entity.order_queue.push_back(UnitOrder::HoldPosition);
    meter.observe(&world);
    // The holder turns in place.
    let entity = world.entities.get_mut(&holder).ok_or("unit")?;
    entity.heading = sim_types::SimAngle::from_raw(16_384);
    world.current_tick += 1;
    meter.observe(&world);
    // The walker moves a whole unit: not a holder.
    let start = world.entities[&walker].position;
    let (wx, wy) = (f64::from(start.x.to_f32()), f64::from(start.y.to_f32()));
    place(&mut world, walker, wx + 1.0, wy)?;
    meter.observe(&world);
    // The holder is displaced by 0.25.
    let start = world.entities[&holder].position;
    let (hx, hy) = (f64::from(start.x.to_f32()), f64::from(start.y.to_f32()));
    place(&mut world, holder, hx, hy + 0.25)?;
    meter.observe(&world);
    let row = meter.finish();
    assert_eq!(row.held_moved_ticks, 1, "{row:?}");
    assert!((row.held_moved_max - 0.25).abs() < 1e-6, "{row:?}");
    let base = ScenarioRow {
        done: scene.expected,
        expected: scene.expected,
        ..Default::default()
    };
    let verdict = judge(scene.known.ok_or("known")?, &base, &row);
    assert!(
        !verdict.hard && verdict.failed.contains(&"held_moved"),
        "{verdict:?}"
    );
    Ok(())
}

/// W0-T3: an enemy that proposed no motion and is displaced counts; the same enemy walking under
/// an order of its own does not.
#[test]
fn enemy_moved_by_others_ignores_the_enemys_own_step() -> TestResult {
    let mut seed = 1;
    let (scene, mut world, ids, mut meter) = loop {
        let candidate = known_scene(Family::EnemyPress, seed)?;
        if matches!(
            candidate.0.known,
            Some(KnownAnswer::EnemyPress {
                stance: sim_fixtures::harness::answers::Stance::Idle
            })
        ) {
            break candidate;
        }
        seed += 1;
    };
    let enemy = ids[*spawns_where(&scene, |r| *r == Role::Stand)
        .iter()
        .find(|&&i| scene.spawns[i].owner == 1)
        .ok_or("an idle enemy")?];
    meter.observe(&world);
    let start = world.entities[&enemy].position;
    let (x, y) = (f64::from(start.x.to_f32()), f64::from(start.y.to_f32()));
    place(&mut world, enemy, x - 0.125, y)?;
    meter.observe(&world);
    // Under a move of its own the next step is its own.
    let entity = world.entities.get_mut(&enemy).ok_or("unit")?;
    entity.order_queue.push_back(UnitOrder::Move {
        target: SimVec2::new(SimScalar::from_num(x + 5.0), SimScalar::from_num(y)),
    });
    meter.observe(&world);
    place(&mut world, enemy, x, y)?;
    meter.observe(&world);
    let row = meter.finish();
    assert_eq!(row.enemy_moved_ticks, 1, "{row:?}");
    assert!((row.enemy_moved_max - 0.125).abs() < 1e-6, "{row:?}");
    let verdict = judge(scene.known.ok_or("known")?, &ScenarioRow::default(), &row);
    assert!(
        !verdict.hard && verdict.failed.contains(&"enemy_moved"),
        "{verdict:?}"
    );
    // The pure rule: a unit standing still at the tick start with no proposed step counts all
    // its displacement; one that proposed a step, or was walking, counts none.
    assert!((moved_by_others(true, None, (0.3, 0.4)) - 0.5).abs() < 1e-12);
    assert!((moved_by_others(true, Some((0.0, 0.0)), (0.3, 0.4)) - 0.5).abs() < 1e-12);
    assert!(moved_by_others(true, Some((0.1, 0.0)), (0.3, 0.4)).abs() < 1e-12);
    assert!(moved_by_others(false, None, (0.3, 0.4)).abs() < 1e-12);
    Ok(())
}

/// WP-H3 (plan `2026-12-03-movement-work-on-solver` Amendment 5): the scene's D-SHOVE-E
/// (`shove_e`, H-S3 in every family) counts a standing, not holding unit that an enemy body in
/// contact corrects away from it, and nothing when the unit's own friend presses it from behind
/// toward that enemy. The column is the last of the row, so a table written before it still
/// parses and reads 0.
#[test]
fn shove_e_counts_an_enemy_correction_and_not_a_friend_press() -> TestResult {
    let mut seed = 1;
    let (scene, mut world, ids, mut meter) = loop {
        let candidate = known_scene(Family::EnemyPress, seed)?;
        if matches!(
            candidate.0.known,
            Some(KnownAnswer::EnemyPress {
                stance: sim_fixtures::harness::answers::Stance::Idle
            })
        ) {
            break candidate;
        }
        seed += 1;
    };
    // The standing unit, a friend of its line and an attacker of the other side, moved together
    // to an empty corner of the 48 × 48 scene: friend, unit and enemy touching along x.
    let line = spawns_where(&scene, |r| *r == Role::Stand);
    let (unit, friend) = (
        ids[*line.first().ok_or("a unit")?],
        ids[*line.get(1).ok_or("a friend")?],
    );
    let enemy = ids[scene
        .spawns
        .iter()
        .position(|s| s.owner == 0)
        .ok_or("an attacker")?];
    let radius = |id: EntityId| -> Result<f64, Box<dyn Error>> {
        let entity = world.entities.get(&id).ok_or("unit")?;
        Ok(f64::from(
            world
                .catalog
                .get(entity.unit_type_id)?
                .collision_radius
                .to_f32(),
        ))
    };
    let (ru, rf, re) = (radius(unit)?, radius(friend)?, radius(enemy)?);
    let (x, y) = (40.0, 6.0);
    let put = |world: &mut sim_core::SimWorld, id: EntityId, at: f64| -> TestResult {
        let entity = world.entities.get_mut(&id).ok_or("unit")?;
        entity.position = SimVec2::new(SimScalar::from_num(at), SimScalar::from_num(y));
        Ok(())
    };
    put(&mut world, friend, x - ru - rf)?;
    put(&mut world, unit, x)?;
    put(&mut world, enemy, x + ru + re)?;
    meter.observe(&world);
    let shove = |meter: &KnownMeter| meter.clone().finish().shove_e;
    let set_up = shove(&meter);
    // The friend presses the unit an eighth toward the enemy: no part of it points away.
    place(&mut world, unit, x + 0.125, y)?;
    meter.observe(&world);
    assert!(
        (shove(&meter) - set_up).abs() < 1e-12,
        "a friend's press counted: {}",
        shove(&meter) - set_up
    );
    // The enemy pair is corrected apart: the unit, overlapping its enemy, moves an eighth back.
    place(&mut world, unit, x, y)?;
    meter.observe(&world);
    let counted = shove(&meter) - set_up;
    assert!(
        (counted - 0.125).abs() < 1e-6,
        "an enemy correction counted {counted}"
    );
    // The column ends the row; a table written before it parses, and reads 0.
    let row = meter.finish();
    assert!(KnownRow::HEADER.ends_with(",shove_e"));
    let verdict = judge(scene.known.ok_or("known")?, &ScenarioRow::default(), &row);
    let cells = row.cells(&verdict);
    assert_eq!(
        cells.rsplit(',').next(),
        Some(format!("{:.9}", row.shove_e).as_str())
    );
    let old_header = KnownRow::HEADER.trim_end_matches(",shove_e");
    let old_cells = cells.rsplit_once(',').ok_or("cells")?.0;
    let old = parse_csv(&format!("{old_header}\n{old_cells}\n"));
    let first = old.first().ok_or("a row")?;
    assert!(!first.contains_key("shove_e"));
    assert!(sim_fixtures::harness::report::number(first, "shove_e").abs() < 1e-12);
    assert!(first.contains_key("attack_left_band_ticks"));
    Ok(())
}

/// W0-T4: a walker whose centre crosses between the two bodies has passed the narrow gap, and
/// the scene fails its answer; one that goes round has not.
#[test]
fn the_wedge_answer_fails_a_pass_through_the_narrow_gap() -> TestResult {
    for through in [true, false] {
        let (scene, mut world, ids, mut meter) = known_scene(Family::Wedge, 5)?;
        let Some(KnownAnswer::Wedge { bodies, .. }) = scene.known else {
            return Err("a wedge scene names its bodies".into());
        };
        let walker = ids[*spawns_where(&scene, |r| matches!(r, Role::OwnMove { .. }))
            .first()
            .ok_or("the walker")?];
        let (a, b) = (lattice_point(bodies[0]), lattice_point(bodies[1]));
        let middle = (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1));
        // Round: well clear of both bodies' outer sides.
        let detour = if through {
            0.0
        } else {
            (a.1 - b.1).abs() + 6.0
        };
        meter.observe(&world);
        for x in [
            middle.0 - 2.0,
            middle.0 - 0.5,
            middle.0 + 0.5,
            middle.0 + 2.0,
        ] {
            place(&mut world, walker, x, middle.1 + detour)?;
            meter.observe(&world);
        }
        let row = meter.finish();
        assert_eq!(row.wedge_passed, u32::from(through), "{row:?}");
        let base = ScenarioRow {
            done: 1,
            expected: 1,
            ..Default::default()
        };
        let verdict = judge(scene.known.ok_or("known")?, &base, &row);
        assert_eq!(verdict.holds, !through, "{verdict:?}");
        assert_eq!(verdict.failed.contains(&"wedge_passed"), through);
    }
    Ok(())
}

/// W0-T5: the stutter lag is counted from the tick whose bundle carried the order: a unit whose
/// first step along the order shows two observations after that bundle has lag 2, and the hard
/// check (lag 1) fails.
#[test]
fn stutter_lag_is_read_from_the_order_tick() -> TestResult {
    let (scene, mut world, ids, mut meter) = known_scene(Family::Stutter, 2)?;
    let cue = scene
        .script
        .iter()
        .find(|cue| matches!(cue.order, CueOrder::MoveBy { .. }))
        .copied()
        .ok_or("a move cue")?;
    let CueOrder::MoveBy { offset } = cue.order else {
        return Err("a move cue".into());
    };
    let attackers: Vec<EntityId> = spawns_where(&scene, |r| *r == Role::Attack)
        .into_iter()
        .map(|i| ids[i])
        .collect();
    let direction = lattice_point(offset);
    let length = direction.0.hypot(direction.1);
    let unit = (direction.0 / length, direction.1 / length);
    // Observations 1 ..= cue.tick are before the cue; the bundle of tick `cue.tick` is played by
    // the step observed as observation `cue.tick + 1`.
    for _ in 0..cue.tick {
        world.current_tick += 1;
        meter.observe(&world);
    }
    world.current_tick += 1;
    meter.observe(&world);
    for id in &attackers {
        let at = world.entities[id].position;
        let (x, y) = (f64::from(at.x.to_f32()), f64::from(at.y.to_f32()));
        let entity = world.entities.get_mut(id).ok_or("unit")?;
        entity.position = SimVec2::new(
            SimScalar::from_num(x + 0.1 * unit.0),
            SimScalar::from_num(y + 0.1 * unit.1),
        );
    }
    world.current_tick += 1;
    meter.observe(&world);
    let row = meter.finish();
    assert_eq!(row.stutter_lag_max, 2, "{row:?}");
    let verdict = judge(scene.known.ok_or("known")?, &ScenarioRow::default(), &row);
    assert!(
        !verdict.hard && verdict.failed.contains(&"stutter_lag"),
        "{verdict:?}"
    );
    Ok(())
}

/// W0-T6: the fill time of surround-moving runs from the first tick an attacker stands in its
/// band of the target, not from the scene's start.
#[test]
fn surround_fill_time_starts_at_first_contact() -> TestResult {
    let (scene, mut world, ids, mut meter) = known_scene(Family::SurroundMoving, 4)?;
    let Some(KnownAnswer::SurroundMoving { capacity, band }) = scene.known else {
        return Err("a surround scene names its capacity".into());
    };
    let target = ids[*spawns_where(&scene, |r| matches!(r, Role::Circle { .. }))
        .first()
        .ok_or("the target")?];
    let attackers: Vec<EntityId> = spawns_where(&scene, |r| *r == Role::Attack)
        .into_iter()
        .map(|i| ids[i])
        .collect();
    let wanted = attackers.len().min(usize::try_from(capacity)?);
    let centre = world.entities[&target].position;
    let (cx, cy) = (f64::from(centre.x.to_f32()), f64::from(centre.y.to_f32()));
    let ring = lattice_point((band, 0)).0 - 0.01;
    for _ in 0..10 {
        world.current_tick += 1;
        meter.observe(&world);
    }
    // Tick 11: the first attacker reaches its band; 20 ticks later all `wanted` stand in it.
    for (index, id) in attackers.iter().enumerate().take(wanted) {
        let angle = std::f64::consts::TAU * f64::from(u32::try_from(index)?)
            / f64::from(u32::try_from(wanted)?);
        let entity = world.entities.get_mut(id).ok_or("unit")?;
        entity.position = SimVec2::new(
            SimScalar::from_num(cx + ring * angle.cos()),
            SimScalar::from_num(cy + ring * angle.sin()),
        );
        if index == 0 {
            world.current_tick += 1;
            meter.observe(&world);
            for _ in 0..19 {
                world.current_tick += 1;
                meter.observe(&world);
            }
        }
    }
    world.current_tick += 1;
    meter.observe(&world);
    let row = meter.finish();
    assert_eq!(row.first_contact, Some(11), "{row:?}");
    assert_eq!(row.fill_time, Some(20), "{row:?}");
    assert_eq!(row.fill_max, u32::try_from(wanted)?);
    Ok(())
}

/// W0-T7, as plan Amendment 2 corrects it: the lanes meter counts the walkers through each gap,
/// and the answer does not judge the split (group routing, D-7, gives the group its leader's
/// lane), so a group through one gap holds as one through both; the clump is still judged.
#[test]
fn lanes_answer_reports_the_gaps_and_judges_the_clump() -> TestResult {
    let (scene, mut world, ids, mut meter) = known_scene(Family::Lanes, 6)?;
    let Some(KnownAnswer::Lanes { wall, gaps, .. }) = scene.known else {
        return Err("a lanes scene names its gaps".into());
    };
    let walkers: Vec<EntityId> = spawns_where(&scene, |r| matches!(r, Role::GroupMove { .. }))
        .into_iter()
        .map(|i| ids[i])
        .collect();
    meter.observe(&world);
    let x_before = f64::from(wall) - 1.0;
    let x_after = f64::from(wall) + 2.0;
    let lane_y = |lane: usize| f64::from(gaps[lane].0) + 1.5;
    // Everyone through the first gap.
    for &id in &walkers {
        place(&mut world, id, x_before, lane_y(0))?;
    }
    meter.observe(&world);
    for &id in &walkers {
        place(&mut world, id, x_after, lane_y(0))?;
    }
    meter.observe(&world);
    let row = meter.finish();
    let group = u32::try_from(walkers.len())?;
    assert_eq!(row.lanes, LaneUse([group, 0]), "{row:?}");
    let known = scene.known.ok_or("known")?;
    let packed = KnownRow {
        hull_ratio: 1.0,
        ..row.clone()
    };
    let one_gap = judge(known, &ScenarioRow::default(), &packed);
    let both = judge(
        known,
        &ScenarioRow::default(),
        &KnownRow {
            lanes: LaneUse([group / 2, group - group / 2]),
            ..packed.clone()
        },
    );
    assert!(one_gap.holds && both.holds, "{one_gap:?} {both:?}");
    let spread = judge(
        known,
        &ScenarioRow::default(),
        &KnownRow {
            hull_ratio: 2.5,
            ..packed
        },
    );
    assert_eq!(spread.failed, vec!["clump"], "{spread:?}");
    Ok(())
}

/// The deep-queue answer reads friend overlap per rank: an overlap between two units of the
/// second rank counts in rank 1's columns and in no other.
#[test]
fn deep_queue_overlap_is_reported_per_rank() -> TestResult {
    let (scene, mut world, ids, mut meter) = known_scene(Family::DeepQueue, 7)?;
    let Some(KnownAnswer::DeepQueue { ranks, .. }) = scene.known else {
        return Err("a deep-queue scene names its ranks".into());
    };
    let attackers = spawns_where(&scene, |r| *r == Role::Attack);
    // The second rank: the second-highest spawn x among the attackers.
    let mut columns: Vec<Lattice> = attackers.iter().map(|&i| scene.spawns[i].at.0).collect();
    columns.sort_unstable();
    columns.dedup();
    let second = columns[columns.len() - 2];
    let pair: Vec<usize> = attackers
        .iter()
        .copied()
        .filter(|&i| scene.spawns[i].at.0 == second)
        .take(2)
        .collect();
    if pair.len() < 2 {
        return Err("the scene's second rank holds two units".into());
    }
    meter.observe(&world);
    let (a, b) = (
        lattice_point(scene.spawns[pair[0]].at),
        lattice_point(scene.spawns[pair[1]].at),
    );
    // Move the second unit onto the first, half-way: a deep overlap.
    let mid = (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1));
    place(&mut world, ids[pair[1]], mid.0, mid.1)?;
    meter.observe(&world);
    let row = meter.finish();
    assert_eq!(row.rank_fo_max.len(), usize::try_from(ranks)?);
    assert!(row.rank_fo_max[1] > 0.2, "{row:?}");
    for (rank, max) in row.rank_fo_max.iter().enumerate() {
        if rank != 1 {
            assert!(*max <= 0.0, "rank {rank}: {row:?}");
        }
    }
    Ok(())
}

/// The hallway answer counts a pair that changes the side it passes on.
#[test]
fn hallway_side_changes_count_a_pair_that_swaps_sides() -> TestResult {
    let (scene, mut world, ids, mut meter) = known_scene(Family::Hallway, 1)?;
    let east = ids[*spawns_where(
        &scene,
        |r| matches!(r, Role::OwnMove { goal } if goal.0 > 32 * 64),
    )
    .first()
    .ok_or("an east walker")?];
    let west = ids[*spawns_where(
        &scene,
        |r| matches!(r, Role::OwnMove { goal } if goal.0 < 32 * 64),
    )
    .first()
    .ok_or("a west walker")?];
    meter.observe(&world);
    // Head to head at x = 32, the east walker first above, then below, then above the other.
    for (dx, side) in [(0.2, 0.3), (0.1, -0.3), (0.0, 0.3), (-0.1, 0.3)] {
        place(&mut world, east, 32.0 + dx, 8.0 + side)?;
        place(&mut world, west, 32.0 - dx, 8.0)?;
        meter.observe(&world);
    }
    let row = meter.finish();
    assert_eq!(row.side_changes, 2, "{row:?}");
    let verdict = judge(scene.known.ok_or("known")?, &ScenarioRow::default(), &row);
    assert!(verdict.failed.contains(&"side_changes"), "{verdict:?}");
    Ok(())
}

/// W0-T11: five seeds of every new family play without a simulation diagnostic and give the
/// same CSV whatever the number of threads; their rows carry the known-answer columns.
#[test]
fn five_seeds_of_each_new_family_play_without_a_diagnostic_and_repeat() -> TestResult {
    for family in Family::NEW {
        let first = run_range(family, (1, 5), false, 2, &RunOptions::default())?;
        let again = run_range(family, (1, 5), false, 3, &RunOptions::default())?;
        assert_eq!(first, again, "{family:?}");
        let rows = parse_csv(&first);
        assert_eq!(rows.len(), 5, "{family:?}");
        for row in rows {
            assert_eq!(
                row.get("diagnostics").map(String::as_str),
                Some("0"),
                "{family:?} {row:?}"
            );
            assert!(
                row.contains_key("answer") && row.contains_key("hard"),
                "{row:?}"
            );
        }
    }
    Ok(())
}

/// The old families' CSV keeps its header: the new columns belong to the new families only, so
/// a run of an old family is byte-identical to one written before them.
#[test]
fn old_families_keep_their_csv_columns() -> TestResult {
    let text = run_range(Family::Cross, (1, 1), false, 1, &RunOptions::default())?;
    let header = text.lines().next().ok_or("a header")?;
    assert_eq!(header, ScenarioRow::HEADER);
    Ok(())
}

/// The permutation mode: at offset 0 the two plays are the same play, so no tick differs; a row
/// names the family, seed and offset and classifies what it found.
#[test]
fn the_permutation_mode_finds_nothing_at_offset_zero() -> TestResult {
    let rows: Vec<PermutationRow> =
        permutation_range(Family::Arc, (1, 2), 0, 2, &RunOptions::default())?;
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(
            (row.offset, row.first_difference, row.differing_unit_ticks),
            (0, None, 0)
        );
        assert_eq!(row.class(), "identical");
    }
    let text = sim_fixtures::harness::permutation_csv(&rows);
    assert!(text.starts_with(PermutationRow::HEADER), "{text}");
    assert_eq!(parse_csv(&text).len(), 2);
    Ok(())
}

/// The crowd-cap selector of plan `2026-11-27-gated-movement` `WP0b` (arm R: `Solver` with
/// C-3′'s cap at 151): it sets `contact.crowd_iterations` and no other rule, reaches the worlds
/// the harness builds, and is refused, as the catalog refuses it, outside
/// `iterations ..= 1000`.
#[test]
fn the_crowd_cap_selector_sets_the_cap_and_nothing_else() -> TestResult {
    use sim_core::catalog::{ContactRules, MovementPipeline};
    let shipped = RunOptions::default();
    let r = RunOptions::with_pipeline(MovementPipeline::Solver)?.with_crowd_iterations(151)?;
    assert_eq!(r.rules.contact().crowd_iterations, 151);
    assert_eq!(
        r.rules.contact(),
        ContactRules {
            crowd_iterations: 151,
            pipeline: MovementPipeline::Solver,
            ..shipped.rules.contact()
        }
    );
    assert_eq!(r.order_rotation, shipped.order_rotation);
    let scene = generate(Family::Gap, 1, false);
    let (world, _) = build_world(&scene, &r)?;
    assert_eq!(
        world.catalog.movement_rules().contact().crowd_iterations,
        151
    );
    let iterations = u16::from(shipped.rules.contact().iterations);
    assert!(shipped.with_crowd_iterations(iterations - 1).is_err());
    assert!(shipped.with_crowd_iterations(1001).is_err());
    Ok(())
}

/// The shipped cap through the selector is the shipped rules (`MovementPipeline::Horizon`)
/// exactly, so a run with it is byte-identical to a run without it while staying within
/// `Horizon`'s adaptive C-3′ ceiling (`96` iterations, `SOLVER_HORIZON_CROWD_ITERATIONS`); and
/// under `MovementPipeline::Solver` (arm R of plan `2026-11-27-gated-movement` §6.1),
/// `crowd_iterations == iterations` bounds the solve to `iterations` while raising C-3′'s cap
/// extends the solve where a crowd presses (seed 2).
#[test]
fn the_shipped_crowd_cap_plays_identically_and_a_raised_cap_extends_the_solve() -> TestResult {
    use sim_core::catalog::MovementPipeline;
    let shipped = RunOptions::default();
    let same = shipped.with_crowd_iterations(shipped.rules.contact().crowd_iterations)?;
    assert_eq!(same, shipped);
    let plain = run_range(Family::Gap, (2, 1), false, 1, &shipped)?;
    assert_eq!(run_range(Family::Gap, (2, 1), false, 1, &same)?, plain);

    let solver = RunOptions::with_pipeline(MovementPipeline::Solver)?;
    let solver_plain = run_range(Family::Gap, (2, 1), false, 1, &solver)?;
    let raised = run_range(
        Family::Gap,
        (2, 1),
        false,
        1,
        &solver.with_crowd_iterations(151)?,
    )?;
    let longest = |text: &str| -> usize {
        parse_csv(text)
            .iter()
            .filter_map(|row| row.get("iteration_ticks"))
            .map(|cell| cell.split('/').count())
            .max()
            .unwrap_or(0)
    };
    let cap = usize::from(shipped.rules.contact().iterations);
    let horizon_crowd_cap = 96_usize;
    assert!(longest(&plain) <= horizon_crowd_cap + 1, "shipped: {plain}");
    assert!(
        longest(&solver_plain) <= cap + 1,
        "solver plain: {solver_plain}"
    );
    assert!(longest(&raised) > cap + 1, "raised: {raised}");
    Ok(())
}

/// `--crowd-iterations` and `--pipeline horizon` parse into the play command, and a non-numeric
/// cap is refused.
#[test]
fn the_command_line_takes_a_crowd_cap() -> TestResult {
    use sim_core::catalog::MovementPipeline;
    use sim_fixtures::harness::cli::{parse, Command, PipelineArg};
    let args = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
    match parse(&args(
        "--family arc --from 3 --count 2 --pipeline solver --crowd-iterations 151 --out a.csv",
    ))? {
        Command::Play {
            crowd_iterations,
            range,
            ..
        } => assert_eq!((crowd_iterations, range), (Some(151), (3, 2))),
        Command::Aggregate(_) | Command::Cleanroom { .. } => return Err("a play command".into()),
    }
    match parse(&args("--family arc --pipeline horizon --out a.csv"))? {
        Command::Play {
            pipeline,
            crowd_iterations,
            ..
        } => assert_eq!(
            (pipeline, crowd_iterations),
            (Some(PipelineArg::Built(MovementPipeline::Horizon)), None)
        ),
        Command::Aggregate(_) | Command::Cleanroom { .. } => return Err("a play command".into()),
    }
    assert!(parse(&args("--family arc --crowd-iterations many --out a.csv")).is_err());
    Ok(())
}

/// Plan `2026-11-27-gated-movement` Amendment 3, item 6: two bodies that overlap beyond the dead
/// band when first observed (a spawn) form a first-contact pair until they part; two bodies that
/// first meet after both were observed do not.
#[test]
fn first_contact_pairs_hold_a_spawn_overlap_until_it_parts() -> Result<(), Box<dyn Error>> {
    use sim_fixtures::trace::contact_checks::FirstContactPairs;
    let map = sim_map::GameMap::new(
        32,
        32,
        sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
    )?;
    let mut world = sim_fixtures::try_world(map, 0x0A3_0006)?;
    let kind = world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == sim_types::MoverType::Ground
                && !a.is_immobile_by_default()
        })
        .map(|a| (a.unit_type_id, a.collision_radius))
        .ok_or("a mobile ground archetype")?;
    let r = kind.1;
    let at = |x: SimScalar, y: f64| SimVec2::new(x, SimScalar::from_num(y));
    let centre = SimScalar::from_num(16.0);
    let one = world.spawn_unit(kind.0, sim_types::PlayerId(0), at(centre, 16.0))?;
    let two = world.spawn_unit(kind.0, sim_types::PlayerId(0), at(centre + r, 16.0))?;
    let far = world.spawn_unit(kind.0, sim_types::PlayerId(0), at(centre, 24.0))?;
    let mut pairs = FirstContactPairs::new();
    pairs.observe(&world);
    assert!(pairs.involves(one) && pairs.involves(two) && !pairs.involves(far));
    // A body that first meets another after both were seen forms no pair.
    if let Some(entity) = world.entities.get_mut(&far) {
        entity.position = at(centre - r, 16.0);
    }
    pairs.observe(&world);
    assert!(!pairs.involves(far));
    // Once the spawned pair stops overlapping, it leaves the set for good.
    if let Some(entity) = world.entities.get_mut(&two) {
        entity.position = at(centre + r * 4, 16.0);
    }
    pairs.observe(&world);
    assert!(!pairs.involves(one) && !pairs.involves(two));
    if let Some(entity) = world.entities.get_mut(&two) {
        entity.position = at(centre + r, 16.0);
    }
    pairs.observe(&world);
    assert!(!pairs.involves(two));
    Ok(())
}

/// Plan `2026-11-27-gated-movement` Amendment 3a, H-1b: a unit others displaced has left its band
/// when it is out of it where it ended but would have been in it where it started (against its
/// target where the target ended); a target that walks out of the band itself is not the push's.
#[test]
fn left_band_blames_the_push_and_not_the_target() -> Result<(), Box<dyn Error>> {
    use sim_fixtures::trace::contact_checks::left_band;
    let map = sim_map::GameMap::new(
        32,
        32,
        sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
    )?;
    let mut world = sim_fixtures::try_world(map, 0x0A3A_0001)?;
    let (kind, radius, range) = world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == sim_types::MoverType::Ground
                && !a.is_immobile_by_default()
                && a.weapon
                    .as_ref()
                    .is_some_and(|w| w.min_range == SimScalar::ZERO)
        })
        .and_then(|a| {
            Some((
                a.unit_type_id,
                a.collision_radius,
                a.weapon.as_ref()?.max_range,
            ))
        })
        .ok_or("an armed mobile ground archetype")?;
    let y = SimScalar::from_num(16.0);
    let edge = radius + radius + range;
    let target_at = SimVec2::new(SimScalar::from_num(16.0), y);
    let start = SimVec2::new(target_at.x - edge, y);
    let attacker = world.spawn_unit(kind, sim_types::PlayerId(0), start)?;
    let target = world.spawn_unit(kind, sim_types::PlayerId(1), target_at)?;
    if let Some(unit) = world.entities.get_mut(&attacker) {
        unit.order_queue.push_back(UnitOrder::AttackTarget {
            target,
            origin: sim_types::AttackOrigin::Explicit,
        });
    }
    let nudge = SimScalar::from_num(0.25);
    let set = |world: &mut sim_core::SimWorld, id, p| {
        if let Some(unit) = world.entities.get_mut(&id) {
            unit.position = p;
        }
    };
    // Pushed outward by a quarter: out of the band, which it stood in.
    set(&mut world, attacker, SimVec2::new(start.x - nudge, y));
    assert!(left_band(&world, attacker, start));
    // The target walked away instead: the attacker, back where it started, was not pushed out.
    set(&mut world, attacker, start);
    set(&mut world, target, SimVec2::new(target_at.x + nudge, y));
    assert!(!left_band(&world, attacker, start));
    Ok(())
}

/// The mirror pool is pinned to the roster of record: every shipped archetype that fits the
/// mirror and has an id at most `RECORDED_ROSTER_LAST_ID` is drawn, and the shipped archetypes
/// added after it (plan `2026-12-15-hellbat-archon-battlecruiser`) that fit by their properties
/// alone are left out by the pin, not by a property, so a catalog addition moves no
/// development world.
#[test]
fn the_mirror_pool_is_pinned_to_the_roster_of_record() {
    use sim_fixtures::harness::mirror;
    let catalog = sim_fixtures::shipped_catalogs().units;
    let fitting: Vec<sim_types::UnitTypeId> = catalog
        .archetypes()
        .filter(|a| mirror::fits_mirror(&catalog, a))
        .map(|a| a.unit_type_id)
        .collect();
    let (mut recorded, mut later): (Vec<_>, Vec<_>) = fitting
        .into_iter()
        .partition(|id| id.0 <= mirror::RECORDED_ROSTER_LAST_ID);
    recorded.sort_unstable();
    later.sort_unstable();
    assert_eq!(mirror::eligible(&catalog), recorded);
    assert!(
        !later.is_empty(),
        "a shipped archetype added after the roster of record fits the mirror, so the pin is exercised"
    );
    for id in &later {
        assert!(!mirror::eligible(&catalog).contains(id), "{id:?} is drawn");
    }
}

/// Plan `2026-12-05-half-unit-supply` D-8: the mirror harness keeps its pool and army sizes on
/// whole supply rounded up, so half-supply rows change no mirror battle. The eligible ids and
/// each seed's army (type and count, in spawn order) for seeds 0 to 23 equal the list recorded
/// on `c694ba4e`, before supply was counted in halves.
#[test]
fn the_mirror_armies_are_those_recorded_before_half_supply() -> TestResult {
    use sim_fixtures::harness::mirror;
    const ELIGIBLE: [u16; 18] = [
        2, 3, 4, 5, 11, 13, 14, 22, 23, 24, 25, 26, 27, 34, 35, 36, 37, 43,
    ];
    const ARMIES: [&[(u16, usize)]; 24] = [
        &[(35, 7)],
        &[(13, 2)],
        &[(36, 4)],
        &[(5, 3), (13, 2)],
        &[(26, 7)],
        &[(24, 3), (3, 4)],
        &[(22, 2)],
        &[(3, 2), (23, 7)],
        &[(3, 5), (25, 5)],
        &[(43, 4), (4, 5)],
        &[(35, 6)],
        &[(37, 4)],
        &[(35, 10)],
        &[(5, 4), (24, 5)],
        &[(27, 3), (13, 5)],
        &[(22, 5)],
        &[(13, 2), (14, 6)],
        &[(37, 2), (5, 3)],
        &[(35, 8)],
        &[(3, 2)],
        &[(34, 10), (14, 3)],
        &[(26, 4), (27, 1)],
        &[(26, 7)],
        &[(35, 11), (43, 4)],
    ];
    let catalog = sim_fixtures::shipped_catalogs().units;
    let eligible: Vec<u16> = mirror::eligible(&catalog).iter().map(|id| id.0).collect();
    assert_eq!(eligible, ELIGIBLE);
    for (seed, expected) in (0_u64..).zip(ARMIES) {
        let scene = mirror::generate(seed, &catalog)?;
        let mut counts: Vec<(u16, usize)> = Vec::new();
        for (kind, _) in &scene.blue {
            match counts.iter_mut().find(|(k, _)| *k == kind.0) {
                Some(entry) => entry.1 += 1,
                None => counts.push((kind.0, 1)),
            }
        }
        assert_eq!(counts, expected, "seed {seed}");
    }
    Ok(())
}
