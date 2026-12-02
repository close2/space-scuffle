//! # Integration Test: `WP23`'s Rules on the Scenes That Exposed Them
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 12 (§16) traced two
//! mechanisms behind the rare `gap` T7 tail of `MovementPipeline::Horizon` (friend overlap above
//! 0.15 of the radius sum, about 3 in 1,000 one-wide `gap` scenes, §15.5), and `WP23` built one
//! general rule for each:
//! - **`D-H7m` (B-275, M9):** a body whose yield the solve cancelled through a contact with a body
//!   that cannot move is *backed*, and `A-2` hands its share to its partner, so a crowd walking
//!   into an idle chain held by a wall stops compressing it (XD 7,071,755, `mixed=0`).
//! - **`D-H7o` (B-276, M10):** the S13 wall-corner slide is bounded by the body's top speed and
//!   kept only if it lessens the body's deepest overlap (XD 7,065,557, `mixed=1`, where a light
//!   body slid 0.46 in one tick onto a walker).
//!
//! Each scene is the harness's own generated scene of the named seed, played through the
//! harness's scene player and meter exactly as the harness plays it. XD seeds (harness
//! 7,000,001–7,100,000) are development seeds (§14.2) and may be replayed. A last test plays the
//! same scenes under `Solver` and checks their world checksums against those recorded before
//! `WP23`, since both rules are `Horizon` rules.
//!
//! The unit tests of the rules live beside them: `movement/solver/horizon_pass.rs` (`D-H7m`) and
//! `movement/solver/horizon_band.rs` (`D-H7o`).
//!
//! # Invariants
//! - No shipped archetype is named (C5): the harness writes its own scratch archetypes.
//! - Overlap shares are the harness's `f64` meters, read for measurement only.

#![allow(clippy::expect_used, clippy::panic)]

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::corpus::{generate, Scenario};
use sim_fixtures::harness::{run_scenario, Family, RunOptions, ScenePlay};

/// The harness's T7 bar: the largest friend overlap share (moving or at rest) a scene may show.
const T7_BAR: f64 = 0.15;

fn scene(family: Family, seed: u64, params: &str) -> Scenario {
    let scenario = generate(family, seed, false);
    assert_eq!(
        scenario.params, params,
        "seed {seed} draws {:?}, not the traced layout",
        scenario.params
    );
    scenario
}

fn options(pipeline: MovementPipeline) -> RunOptions {
    RunOptions::with_pipeline(pipeline).expect("invariant: shipped rules load")
}

/// §16.7 item 9 (`D-H7m`, `D-H7o`): the two traced one-wide impassable `gap` crowds keep every
/// friend pair within T7. Before `WP23` the `mixed=0` crowd of 23 (7,071,755) built a 0.168
/// overlap behind its wall-held front over several ticks, and the `mixed=1` crowd (7,065,557)
/// reached 0.436 when a light body slid 0.46 along the gap's corner onto a walker.
#[test]
fn an_impassable_one_wide_gap_crowd_stays_within_t7() {
    let traced = [
        (7_071_755, "w=1;r=0.625;n=23;v=0.1875;mixed=0"),
        (7_065_557, "w=1;r=0.625;n=17;v=0.1875;mixed=1"),
    ];
    for (seed, params) in traced {
        let scenario = scene(Family::Gap, seed, params);
        let row = run_scenario(&scenario, &options(MovementPipeline::Horizon))
            .expect("invariant: the scene plays");
        let t7 = row.fo_move_max.max(row.fo_rest_max);
        assert!(t7 <= T7_BAR, "seed {seed}: friend overlap {t7:.3}");
    }
}

/// §16.7 item 9 (S-H7): both `WP23` rules are `Horizon` rules, so `Solver` plays a scene of each
/// traced mechanism, the worst development `gap` scene, a `cross` scene and an `enemy-press`
/// scene bit for bit as before. The checksums were recorded on `horizon-fix` `b45f1f49`, before
/// any `WP23` rule was built.
#[test]
fn solver_is_unaffected_by_wp23() {
    let scenes = [
        (Family::Gap, 7_071_755, SOLVER_GAP_A_CHECKSUM),
        (Family::Gap, 7_065_557, SOLVER_GAP_B_CHECKSUM),
        (Family::Gap, 759, SOLVER_GAP_DEV_CHECKSUM),
        (Family::Cross, 1, SOLVER_CROSS_CHECKSUM),
        (Family::EnemyPress, 311, SOLVER_ENEMY_PRESS_CHECKSUM),
    ];
    let played: Vec<_> = scenes
        .iter()
        .map(|&(family, seed, _)| {
            let scenario = generate(family, seed, false);
            let mut play = ScenePlay::new(&scenario, &options(MovementPipeline::Solver))
                .expect("invariant: the scene builds");
            for _ in 0..scenario.ticks {
                play.step();
            }
            (family, seed, play.world.compute_checksum())
        })
        .collect();
    assert_eq!(played, scenes.to_vec(), "under Solver");
}

/// `Solver`'s world checksum after `gap` XD 7,071,755, before `WP23`.
const SOLVER_GAP_A_CHECKSUM: u64 = 17_927_107_453_271_733_876;
/// `Solver`'s world checksum after `gap` XD 7,065,557, before `WP23`.
const SOLVER_GAP_B_CHECKSUM: u64 = 17_495_743_841_134_199_278;
/// `Solver`'s world checksum after `gap` development seed 759, before `WP23`.
const SOLVER_GAP_DEV_CHECKSUM: u64 = 7_691_248_819_742_959_456;
/// `Solver`'s world checksum after `cross` development seed 1, before `WP23`.
const SOLVER_CROSS_CHECKSUM: u64 = 9_571_430_913_692_959_962;
/// `Solver`'s world checksum after `enemy-press` development seed 311, before `WP23`.
const SOLVER_ENEMY_PRESS_CHECKSUM: u64 = 4_382_131_657_299_217_733;
