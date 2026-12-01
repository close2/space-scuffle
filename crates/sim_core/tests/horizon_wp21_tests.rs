//! # Integration Test: `WP21`'s Four Rules on the Scenes That Exposed Them
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 10 (§14) traced four defect
//! classes of `MovementPipeline::Horizon` on development and extended development (XD) harness
//! seeds, and `WP21` builds one general rule for each:
//! - **`D-H7i` (B-270, M5):** a friend given a fresh non-attack order this tick no longer anchors
//!   the snapshot as a fighter holding ground, so walkers do not treat friends that walk away
//!   with them as walls (`stutter` XD 7,003,623 and 7,007,149).
//! - **`D-H7j` (B-271, M6):** a terrain-pinched crowd keeps relaxing past the pinch cap while it
//!   still converges and a friend pair with a moving body overlaps beyond the catalog's moving
//!   tolerance (`deep-queue` XD 7,002,909).
//! - **`D-H7k` (B-272, M7):** a blocked non-pursuit walker steers round a stopped friend it
//!   touches, so two blocked walkers no longer lock head-on in a doorway (`corner` XD 7,013,232
//!   and 7,010,061).
//! - **`D-H7l` (B-269, M8):** "held" is judged by where a body ended up, so a step refused by an
//!   enemy limit or a weapon band hands the separation back to the partner (`enemy-press`
//!   development seeds 311, 632, 929 and 372).
//!
//! Each scene is the harness's own generated scene of the named seed, played through the
//! harness's scene player and meter exactly as the harness plays it; the tests assert the row
//! that traced the defect. XD seeds (harness 7,000,001–7,100,000) are development seeds (§14.2)
//! and may be replayed. A last test (§14.10 item 5.9, S-H7) plays the same scenes under `Solver`
//! and checks their world checksums against those recorded before `WP21`, since every rule is a
//! `Horizon` rule.
//!
//! The unit tests of the rules' own predicates live beside them: `movement/locomotion.rs`
//! (`D-H7i`'s anchor), `movement/horizon.rs` (`D-H7k`'s shadow gate) and
//! `movement/solver/horizon_pass.rs` (`D-H7j`'s continuation test and its exact speed-up).
//!
//! # Invariants
//! - No shipped archetype is named (C5): the harness writes its own scratch archetypes.
//! - Positions are converted to `f64` for measurement only.

#![allow(clippy::expect_used, clippy::panic, clippy::cast_precision_loss)]

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::corpus::{generate, CueOrder, Role, Scenario};
use sim_fixtures::harness::{run_scenario, Family, RunOptions, ScenePlay};

/// `Solver`'s worst moving friend overlap share in any `deep-queue` scene of the development
/// set and of XD 7,000,001–7,010,000 (§14.4; acceptance §14.11 A's bar).
const SOLVER_WORST_DEEP_QUEUE_OVERLAP: f64 = 0.190_38;

/// The `enemy-press` bar of §14.11 A for B-269's four traced seeds: each scene's largest moving
/// friend overlap share at or below this.
const B269_OVERLAP_BAR: f64 = 0.3;

/// The largest eastward (toward the pillar) displacement, world units, an attacker may show on
/// the tick it receives a move-back: rounding of the contact solve, far below one step (0.1875).
const NO_STEP_TOWARD_THE_TARGET: f64 = 1.0e-3;

fn scene(family: Family, seed: u64, params: &str) -> Scenario {
    let scenario = generate(family, seed, false);
    assert!(
        scenario.params.starts_with(params),
        "seed {seed} draws {:?}, not the traced layout {params:?}",
        scenario.params
    );
    scenario
}

fn horizon() -> RunOptions {
    RunOptions::with_pipeline(MovementPipeline::Horizon).expect("invariant: shipped rules load")
}

fn solver() -> RunOptions {
    RunOptions::with_pipeline(MovementPipeline::Solver).expect("invariant: shipped rules load")
}

/// §14.10 test 5.1 (`D-H7i`, B-270): in the traced `stutter` layout (`a=6; r=0.375; R=4;
/// v=0.1875; m=8`), no attacker steps toward the pillar on the tick its move-back is given, and
/// the scene meets H-7 (lag at most one tick, no move-back short). Before `D-H7i` unit 17 of
/// XD 7,003,623 stepped (+0.1195, −0.0453) on the fourth move-back, boxed by two firing
/// friends read as anchored, and the scene failed H-7 with lag 3 and one move-back short.
#[test]
fn a_fresh_move_order_releases_the_anchor_of_a_firing_friend() {
    for seed in [7_003_623, 7_007_149] {
        let scenario = scene(Family::Stutter, seed, "a=6;r=0.375;R=4;v=0.1875;m=8");
        let options = horizon();
        let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
        let attackers: Vec<_> = scenario
            .spawns
            .iter()
            .zip(&play.ids)
            .filter(|(spawn, _)| spawn.role == Role::Attack)
            .map(|(_, &id)| id)
            .collect();
        let cues: Vec<u32> = scenario
            .script
            .iter()
            .filter(|cue| matches!(cue.order, CueOrder::MoveBy { .. }))
            .map(|cue| cue.tick)
            .collect();
        for tick in 0..scenario.ticks {
            let before: Vec<_> = attackers
                .iter()
                .map(|&id| play.world.entities[&id].position)
                .collect();
            play.step();
            if !cues.contains(&tick) {
                continue;
            }
            for (&id, start) in attackers.iter().zip(before) {
                let now = play.world.entities[&id].position;
                let east = f64::from(now.x.to_f32()) - f64::from(start.x.to_f32());
                assert!(
                    east <= NO_STEP_TOWARD_THE_TARGET,
                    "seed {seed}: unit {id:?} stepped {east:.4} toward the target on the \
                     move-back given at tick {tick}"
                );
            }
        }
        let row = run_scenario(&scenario, &options).expect("invariant: the scene plays");
        let (_, known) = row.known.expect("invariant: stutter has a known answer");
        assert!(
            known.stutter_lag_max <= 1 && known.stutter_short == 0,
            "seed {seed}: H-7 lag {} short {}",
            known.stutter_lag_max,
            known.stutter_short
        );
    }
}

/// §14.10 test 5.4 (`D-H7k`, B-272): in the `corner` layout `w=3; r=1`, whose opening of 2.5
/// between geyser lobes admits one radius-1 walker at a time, every walker passes without a
/// give-up or a deadlock. Before `D-H7k` two blocked walkers steered into each other at the
/// mouth of XD 7,013,232 until a third gave up at tick 463, and XD 7,010,061 gave up once.
#[test]
fn a_doorway_lock_of_two_blocked_walkers_resolves() {
    for seed in [7_013_232, 7_010_061] {
        let scenario = scene(Family::Corner, seed, "w=3;r=1;");
        let row = run_scenario(&scenario, &horizon()).expect("invariant: the scene plays");
        assert_eq!(
            (row.giveups, row.deadlocked, row.done),
            (0, 0, row.expected),
            "seed {seed}: give-ups, deadlocks and completions"
        );
    }
}

/// §14.10 test 5.6 (`D-H7l`, B-269): a fleeing defender walks into an idle friend boxed by the
/// map edge, a second friend and an enemy; the friend's step is refused by the enemy limit, so
/// it is held, and the walker takes the separation back. Before `D-H7l` the refused step left
/// the friend unflagged and the pair's overlap grew to 0.940 of the radius sum on seed 311 (632:
/// 0.502, 929: 0.497, 372: 0.476).
#[test]
fn a_step_refused_by_an_enemy_limit_marks_the_body_held() {
    for seed in [311, 632, 929, 372] {
        let scenario = generate(Family::EnemyPress, seed, false);
        let row = run_scenario(&scenario, &horizon()).expect("invariant: the scene plays");
        assert!(
            row.fo_move_max <= B269_OVERLAP_BAR,
            "seed {seed}: moving friend overlap {:.3}",
            row.fo_move_max
        );
    }
}

/// §14.10 test 5.7 (`D-H7j`, B-271), whole scene: a column of 72 attackers queued in a corridor
/// against a pillar's ring (73 bodies, at least four held by walls) relaxes while it converges,
/// so no moving friend pair overlaps by more than `Solver`'s worst scene. Before `D-H7j` the pass
/// stopped at 22 iterations every tick from 61 to 80 and the pair 17–23 reached 0.194 at tick 77.
/// The plateau half of the rule is the unit test in `movement/solver/horizon_pass.rs`.
#[test]
fn a_pinched_crowd_relaxes_while_it_converges() {
    let scenario = scene(
        Family::DeepQueue,
        7_002_909,
        "w=6;ranks=12;files=6;R=0.25;r=0.375;v=0.125;",
    );
    let row = run_scenario(&scenario, &horizon()).expect("invariant: the scene plays");
    assert!(
        row.fo_move_max <= SOLVER_WORST_DEEP_QUEUE_OVERLAP,
        "moving friend overlap {:.5}",
        row.fo_move_max
    );
}

/// §14.10 test 5.9 (S-H7): every `WP21` rule is a `Horizon` rule, so `Solver` plays a scene of
/// each rule bit for bit as before. The checksums were recorded on `horizon-fix` `bd532878`,
/// before any `WP21` rule was built.
#[test]
fn solver_is_unaffected_by_wp21() {
    let scenes = [
        (Family::Stutter, 7_003_623, SOLVER_STUTTER_CHECKSUM),
        (Family::Corner, 7_013_232, SOLVER_CORNER_CHECKSUM),
        (Family::EnemyPress, 311, SOLVER_ENEMY_PRESS_CHECKSUM),
        (Family::DeepQueue, 7_002_909, SOLVER_DEEP_QUEUE_CHECKSUM),
    ];
    let played: Vec<_> = scenes
        .iter()
        .map(|&(family, seed, _)| {
            let scenario = generate(family, seed, false);
            let mut play =
                ScenePlay::new(&scenario, &solver()).expect("invariant: the scene builds");
            for _ in 0..scenario.ticks {
                play.step();
            }
            (family, seed, play.world.compute_checksum())
        })
        .collect();
    assert_eq!(played, scenes.to_vec(), "under Solver");
}

/// `Solver`'s world checksum after `stutter` XD 7,003,623, before `WP21`.
const SOLVER_STUTTER_CHECKSUM: u64 = 15_451_226_772_856_706_042;
/// `Solver`'s world checksum after `corner` XD 7,013,232, before `WP21`.
const SOLVER_CORNER_CHECKSUM: u64 = 9_195_635_046_969_478_047;
/// `Solver`'s world checksum after `enemy-press` development seed 311, before `WP21`.
const SOLVER_ENEMY_PRESS_CHECKSUM: u64 = 4_382_131_657_299_217_733;
/// `Solver`'s world checksum after `deep-queue` XD 7,002,909, before `WP21`.
const SOLVER_DEEP_QUEUE_CHECKSUM: u64 = 1_532_680_234_649_778_990;

/// §14.10 test 5.8: the exact speed-up built with `D-H7j` (an uncached pair farther apart than
/// its radius sum is rejected before the dead band is computed) changes no result. Each scene
/// is played under `Horizon` with all four `WP21` rules and its world checksum compared with the
/// one recorded on the same rules before the speed-up (the prototype's `proto-clean.diff` on
/// `horizon-fix` `bd532878`). The `deep-queue` scene is a terrain-pinched crowd of 73 bodies that
/// runs the extension `D-H7j` lets continue; the others cover a firing line, a doorway and an
/// enemy press.
#[test]
fn the_extension_speed_up_is_bit_identical() {
    let scenes = [
        (Family::DeepQueue, 7_002_909, HORIZON_DEEP_QUEUE_CHECKSUM),
        (Family::Stutter, 7_003_623, HORIZON_STUTTER_CHECKSUM),
        (Family::Corner, 7_013_232, HORIZON_CORNER_CHECKSUM),
        (Family::EnemyPress, 311, HORIZON_ENEMY_PRESS_CHECKSUM),
    ];
    let played: Vec<_> = scenes
        .iter()
        .map(|&(family, seed, _)| {
            let scenario = generate(family, seed, false);
            let mut play =
                ScenePlay::new(&scenario, &horizon()).expect("invariant: the scene builds");
            for _ in 0..scenario.ticks {
                play.step();
            }
            (family, seed, play.world.compute_checksum())
        })
        .collect();
    assert_eq!(played, scenes.to_vec(), "under Horizon");
}

/// `Horizon`'s world checksum after `deep-queue` XD 7,002,909 with the four rules, before the
/// speed-up.
const HORIZON_DEEP_QUEUE_CHECKSUM: u64 = 1_426_169_647_264_811_567;
/// The same after `stutter` XD 7,003,623.
const HORIZON_STUTTER_CHECKSUM: u64 = 11_358_241_925_534_865_831;
/// The same after `corner` XD 7,013,232.
const HORIZON_CORNER_CHECKSUM: u64 = 2_633_604_341_591_509_849;
/// The same after `enemy-press` development seed 311.
const HORIZON_ENEMY_PRESS_CHECKSUM: u64 = 11_864_904_496_225_759_458;
