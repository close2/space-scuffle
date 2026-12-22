//! # Integration Test: `WP23`'s Rules on the Scenes That Exposed Them
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 12 (§16) traced two
//! mechanisms behind the rare `gap` T7 tail of `MovementPipeline::Horizon` (friend overlap above
//! 0.15 of the radius sum, about 3 in 1,000 one-wide `gap` scenes, §15.5), and `WP23` built one
//! general rule for each:
//! - **`D-H7o` (B-276, M10):** the S13 wall-corner slide is bounded by the body's top speed and
//!   kept only if it lessens the body's deepest overlap (XD 7,065,557, `mixed=1`, where a light
//!   body slid 0.46 in one tick onto a walker). Kept.
//! - **`D-H7m` (B-275, M9):** built, then reverted under stop rule S-H18: a body whose yield the
//!   solve cancelled through a contact with a body that cannot move was *backed*, and `A-2`
//!   handed its share to its partner. It took the XD tail from 29 scenes to 1 but moved the
//!   development `gap` seed 228 from 0.069 to 0.108, above the registered worst of 0.107, so
//!   B-275 stays open. No test of it remains; its traced scene (XD 7,071,755, `mixed=0`, 0.168)
//!   is not asserted here.
//!
//! Each scene is the harness's own generated scene of the named seed, played through the
//! harness's scene player and meter exactly as the harness plays it. XD seeds (harness
//! 7,000,001–7,100,000) are development seeds (§14.2) and may be replayed. A last test plays the
//! same scenes under `Solver` and checks their world checksums against those recorded before
//! `WP23`, since both rules are `Horizon` rules.
//!
//! The unit tests of the kept rule live beside it in `movement/solver/horizon_band.rs`.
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

/// §16.7 item 9 (`D-H7o`): the traced one-wide impassable `gap` crowd of mechanism B keeps every
/// friend pair within T7. Before `WP23` the `mixed=1` crowd (7,065,557) reached 0.436 when a
/// light body slid 0.46 along the gap's corner onto a walker.
#[test]
fn an_impassable_one_wide_gap_crowd_stays_within_t7() {
    let traced = [(7_065_557, "w=1;r=0.625;n=17;v=0.1875;mixed=1")];
    for (seed, params) in traced {
        let scenario = scene(Family::Gap, seed, params);
        let row = run_scenario(&scenario, &options(MovementPipeline::Horizon))
            .expect("invariant: the scene plays");
        let t7 = row.fo_move_max.max(row.fo_rest_max);
        assert!(t7 <= T7_BAR, "seed {seed}: friend overlap {t7:.3}");
    }
}

/// §16.7 item 9 (S-H7): `WP23`'s rules are `Horizon` rules, so `Solver` plays a scene of each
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
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `14_962_540_920_955_002_148`).
/// Re-pinned for plan `2026-12-02-morphs-larva-warpin-power` WP6 (checksum schema 76 -> 77): the
/// warp-in state is hashed; behaviour unchanged (the latent form at schema 76 reproduces the
/// previous value).
/// Re-pinned for checksum schema 78 (plans `2026-12-02-morphs-larva-warpin-power` WP7 and
/// `2026-12-05-half-unit-supply` WP1): the larva state is hashed and supply is encoded in half
/// units; behaviour unchanged (the latent form at schema 77 reproduces `main`'s value).
/// Re-pinned for checksum schema 79 (plan `2026-12-07-autocast-toggle` §5, 78 -> 79): each
/// entity's autocast switches replace the automatic-morph switch and the schema number is
/// hashed; behaviour unchanged (the trace-identity probe at schema 78 reproduces the previous
/// value).
/// Re-pinned for checksum schema 80 (plan `2026-12-07-transport-unload-cadence` §6, 79 -> 80):
/// each entity's unload countdown and the schema number are hashed; behaviour unchanged (the
/// trace-identity probe at schema 79 reproduces the previous value).
/// Re-pinned for checksum schema 81 (plan `2026-12-07-transport-unload-cadence` Amendment 1,
/// A1.9, 80 -> 81): each entity's boarding place and unload here, the world's next boarding
/// place and the schema number are hashed; behaviour unchanged (the trace-identity probe at
/// schema 80, the amendment's whole simulation with that state unencoded, reproduces the
/// previous value).
/// Re-pinned for checksum schema 82 (plan `2026-12-07-autocast-toggle` Amendment 1, §A1.5,
/// 81 -> 82): each weapon's acquisition exclusions and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe at schema 81 reproduces the previous value).
/// Re-pinned for checksum schema 83 (plan `2026-12-08-liberator-defender-viking-landing` §6,
/// 82 -> 83): each entity's zone point, the `SwitchMode` tag 31 and the schema number are hashed;
/// behaviour unchanged (the trace-identity probe at schema 82 reproduces the previous value).
/// Re-pinned for checksum schema 84 (plan `2026-11-28-unified-crowd-horizon` Amendment 28, `D-H11′`,
/// re-landed under Q0200 (a), 83 -> 84): each unit's `MovementMemory::chase_in_reach` and the schema
/// number are hashed; behaviour unchanged (the flag written but unhashed at schema 83, the rule off,
/// reproduces the previous value; the rule leaves this value as it is).
/// Re-pinned for checksum schema 85 (plan `2026-12-08-control-spells` §6, 84 -> 85): each entity's
/// spell channel and controlling owner, each projectile's attacker plane, the `UnitOrder` tag 32
/// (`CancelChannel`) and the schema number are hashed; behaviour unchanged (the trace-identity
/// probe, that state unhashed at schema 84, reproduces the previous value).
/// Re-pinned for checksum schema 87 (plan `2026-12-09-nydus-network` §6, 86 -> 87): each carrier's load
/// countdown (`Entity::load_cooldown`), each unload here's boarding bound (`UnloadHere::boarded_before`) and
/// the schema number are hashed; behaviour unchanged (the trace-identity probe, that state unhashed at
/// schema 86, reproduces the previous value).
/// Re-pinned for checksum schema 88 (plan `2026-12-10-faction-construction` §6, 87 -> 88,
/// provisional, on plan `2026-12-09-nydus-network`'s 87): each construction record's raiser, hidden
/// builder and shield gain, each entity's foundation and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe, that state unhashed at schema 87, reproduces the previous
/// value).
/// Re-pinned for checksum schema 89 (plan `2026-12-10-cliff-walkers-and-jumpers` §6, 88 -> 89): each
/// entity's cliff jump and the schema number are hashed; behaviour unchanged (the latency probe,
/// the jump unhashed at schema 88, reproduces the previous value).
/// Re-pinned for checksum schema 90 (plan `2026-12-12-sc2-mechanic-gaps` §6, 89 -> 90): each
/// entity's salvage countdown and the schema number are hashed; behaviour unchanged (WP5's
/// trace-identity probe reproduces the previous value at schema 89, and the plan's §8 counters
/// find no event of WP6 or WP7 here; evidence §3, §4).
/// Re-pinned for checksum schema 91 (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` §6, 90 -> 91):
/// the autocast disabler's countdown, a spell missile's flight state, each weapon's release slop
/// and the schema number are hashed; behaviour unchanged (WP6's trace-identity probe reproduces
/// the previous value at schema 90, and WP7's (e) counter finds no release here that the
/// per-weapon slop decides differently; evidence §4, §5).
/// Re-pinned for checksum schema 92 (plan `2026-12-14-morph-sections` §6, 91 -> 92): each
/// entity's zone search state and the schema number are hashed; behaviour unchanged (WP3's
/// trace-identity probe reproduces the previous value at schema 91, and no Defender Mode channel
/// starts here; evidence §1.4, §3).
/// Re-pinned for checksum schema 93 (plan `2026-12-15-swarm-playable` §6, 92 -> 93): each placed
/// structure's open footprint, each player's placement-only memory and the schema number are hashed;
/// behaviour unchanged (WP4's trace-identity probe reproduces the previous value at schema 92, and no
/// tumor burrows here; evidence §5).
/// Re-pinned for checksum schema 94 (plan `2026-12-15-hellbat-archon-battlecruiser` WP8, 93 -> 94):
/// each entity's merge and cast holds, each effect context's cast point and the merge command's
/// tag are hashed; behaviour unchanged (WP5's trace-identity probe, all of them unhashed at
/// schema 93, reproduces the previous value).
/// Re-pinned for checksum schema 98 (plan `2026-12-20-cleanroom-movement` WP-C2, 94 -> 98, with heal-repair's healing (95) also hashed, re-pinned in batch-1220a): each
/// entity's clean-room memory is hashed; behaviour unchanged (the probe with the memory unhashed
/// at schema 94 reproduces the previous value).
/// Re-pinned for checksum schema 99 (plan `2026-12-20-cleanroom-movement` landing L-1, 98 -> 99):
/// the clean-room memory in its built shape (WP-C5 to WP-C7c, Amendment 23's remembered yield) is
/// hashed; behaviour unchanged (the default pipeline was `Horizon`; the first-difference trace of
/// landing L-1 moves no position, order or target).
/// Re-pinned for checksum schema 100 (owner answer Q0265, 99 -> 100): where each unit stands and
/// since when is hashed; behaviour unchanged (only the `Cleanroom` pipeline writes or reads it).
/// Re-pinned for checksum schema 101 (100 -> 101): the stalemate and reveal state of the match is
/// hashed; behaviour unchanged (that state unhashed at schema 100 reproduces the previous value).
const SOLVER_GAP_A_CHECKSUM: u64 = 8_477_349_364_552_659_558;
/// `Solver`'s world checksum after `gap` XD 7,065,557, before `WP23`.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `17_424_220_143_165_260_150`).
/// Re-pinned for plan `2026-12-02-morphs-larva-warpin-power` WP6 (checksum schema 76 -> 77): the
/// warp-in state is hashed; behaviour unchanged (the latent form at schema 76 reproduces the
/// previous value).
/// Re-pinned for checksum schema 78 (plans `2026-12-02-morphs-larva-warpin-power` WP7 and
/// `2026-12-05-half-unit-supply` WP1): the larva state is hashed and supply is encoded in half
/// units; behaviour unchanged (the latent form at schema 77 reproduces `main`'s value).
/// Re-pinned for checksum schema 79 (plan `2026-12-07-autocast-toggle` §5, 78 -> 79): each
/// entity's autocast switches replace the automatic-morph switch and the schema number is
/// hashed; behaviour unchanged (the trace-identity probe at schema 78 reproduces the previous
/// value).
/// Re-pinned for checksum schema 80 (plan `2026-12-07-transport-unload-cadence` §6, 79 -> 80):
/// each entity's unload countdown and the schema number are hashed; behaviour unchanged (the
/// trace-identity probe at schema 79 reproduces the previous value).
/// Re-pinned for checksum schema 81 (plan `2026-12-07-transport-unload-cadence` Amendment 1,
/// A1.9, 80 -> 81): each entity's boarding place and unload here, the world's next boarding
/// place and the schema number are hashed; behaviour unchanged (the trace-identity probe at
/// schema 80, the amendment's whole simulation with that state unencoded, reproduces the
/// previous value).
/// Re-pinned for checksum schema 82 (plan `2026-12-07-autocast-toggle` Amendment 1, §A1.5,
/// 81 -> 82): each weapon's acquisition exclusions and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe at schema 81 reproduces the previous value).
/// Re-pinned for checksum schema 83 (plan `2026-12-08-liberator-defender-viking-landing` §6,
/// 82 -> 83): each entity's zone point, the `SwitchMode` tag 31 and the schema number are hashed;
/// behaviour unchanged (the trace-identity probe at schema 82 reproduces the previous value).
/// Re-pinned for checksum schema 84 (plan `2026-11-28-unified-crowd-horizon` Amendment 28, `D-H11′`,
/// re-landed under Q0200 (a), 83 -> 84): each unit's `MovementMemory::chase_in_reach` and the schema
/// number are hashed; behaviour unchanged (the flag written but unhashed at schema 83, the rule off,
/// reproduces the previous value; the rule leaves this value as it is).
/// Re-pinned for checksum schema 85 (plan `2026-12-08-control-spells` §6, 84 -> 85): each entity's
/// spell channel and controlling owner, each projectile's attacker plane, the `UnitOrder` tag 32
/// (`CancelChannel`) and the schema number are hashed; behaviour unchanged (the trace-identity
/// probe, that state unhashed at schema 84, reproduces the previous value).
/// Re-pinned for checksum schema 87 (plan `2026-12-09-nydus-network` §6, 86 -> 87): each carrier's load
/// countdown (`Entity::load_cooldown`), each unload here's boarding bound (`UnloadHere::boarded_before`) and
/// the schema number are hashed; behaviour unchanged (the trace-identity probe, that state unhashed at
/// schema 86, reproduces the previous value).
/// Re-pinned for checksum schema 88 (plan `2026-12-10-faction-construction` §6, 87 -> 88,
/// provisional, on plan `2026-12-09-nydus-network`'s 87): each construction record's raiser, hidden
/// builder and shield gain, each entity's foundation and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe, that state unhashed at schema 87, reproduces the previous
/// value).
/// Re-pinned for checksum schema 89 (plan `2026-12-10-cliff-walkers-and-jumpers` §6, 88 -> 89): each
/// entity's cliff jump and the schema number are hashed; behaviour unchanged (the latency probe,
/// the jump unhashed at schema 88, reproduces the previous value).
/// Re-pinned for checksum schema 90 (plan `2026-12-12-sc2-mechanic-gaps` §6, 89 -> 90): each
/// entity's salvage countdown and the schema number are hashed; behaviour unchanged (WP5's
/// trace-identity probe reproduces the previous value at schema 89, and the plan's §8 counters
/// find no event of WP6 or WP7 here; evidence §3, §4).
/// Re-pinned for checksum schema 91 (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` §6, 90 -> 91):
/// the autocast disabler's countdown, a spell missile's flight state, each weapon's release slop
/// and the schema number are hashed; behaviour unchanged (WP6's trace-identity probe reproduces
/// the previous value at schema 90, and WP7's (e) counter finds no release here that the
/// per-weapon slop decides differently; evidence §4, §5).
/// Re-pinned for checksum schema 92 (plan `2026-12-14-morph-sections` §6, 91 -> 92): each
/// entity's zone search state and the schema number are hashed; behaviour unchanged (WP3's
/// trace-identity probe reproduces the previous value at schema 91, and no Defender Mode channel
/// starts here; evidence §1.4, §3).
/// Re-pinned for checksum schema 93 (plan `2026-12-15-swarm-playable` §6, 92 -> 93): each placed
/// structure's open footprint, each player's placement-only memory and the schema number are hashed;
/// behaviour unchanged (WP4's trace-identity probe reproduces the previous value at schema 92, and no
/// tumor burrows here; evidence §5).
/// Re-pinned for checksum schema 94 (plan `2026-12-15-hellbat-archon-battlecruiser` WP8, 93 -> 94):
/// each entity's merge and cast holds, each effect context's cast point and the merge command's
/// tag are hashed; behaviour unchanged (WP5's trace-identity probe, all of them unhashed at
/// schema 93, reproduces the previous value).
/// Re-pinned for plan `2026-12-16-refine-cycle-closure` (B-289; P-8, bucket K4): behaviour moves,
/// traced request by request (the base `c2ca1b83` reproduces the previous value). The scene's
/// opening orders give five changed routes to (40, 22) at r 0.46875, and on the base each one's
/// pull reached the refinement's round bound in a cycle: from (11.25, 23) twice, 29.405 -> 29.443;
/// (9.75, 24.5) 30.694 -> 30.733; (11.25, 26) 29.169 -> 29.206; (12.75, 24.5) 27.704 -> 27.742.
/// Every later change follows from those, from tick 0 on.
/// Re-pinned for checksum schema 98 (plan `2026-12-20-cleanroom-movement` WP-C2, 94 -> 98, with heal-repair's healing (95) also hashed, re-pinned in batch-1220a): each
/// entity's clean-room memory is hashed; behaviour unchanged (the probe with the memory unhashed
/// at schema 94 reproduces the previous value).
/// Re-pinned for checksum schema 99 (plan `2026-12-20-cleanroom-movement` landing L-1, 98 -> 99):
/// the clean-room memory in its built shape (WP-C5 to WP-C7c, Amendment 23's remembered yield) is
/// hashed; behaviour unchanged (the default pipeline was `Horizon`; the first-difference trace of
/// landing L-1 moves no position, order or target).
/// Re-pinned for checksum schema 100 (owner answer Q0265, 99 -> 100): where each unit stands and
/// since when is hashed; behaviour unchanged (only the `Cleanroom` pipeline writes or reads it).
/// Re-pinned for checksum schema 101 (100 -> 101): the stalemate and reveal state of the match is
/// hashed; behaviour unchanged (that state unhashed at schema 100 reproduces the previous value).
const SOLVER_GAP_B_CHECKSUM: u64 = 7_153_995_451_433_180_223;
/// `Solver`'s world checksum after `gap` development seed 759, before `WP23`.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `16_220_664_801_413_579_429`).
/// Re-pinned for plan `2026-12-02-morphs-larva-warpin-power` WP6 (checksum schema 76 -> 77): the
/// warp-in state is hashed; behaviour unchanged (the latent form at schema 76 reproduces the
/// previous value).
/// Re-pinned for checksum schema 78 (plans `2026-12-02-morphs-larva-warpin-power` WP7 and
/// `2026-12-05-half-unit-supply` WP1): the larva state is hashed and supply is encoded in half
/// units; behaviour unchanged (the latent form at schema 77 reproduces `main`'s value).
/// Re-pinned for checksum schema 79 (plan `2026-12-07-autocast-toggle` §5, 78 -> 79): each
/// entity's autocast switches replace the automatic-morph switch and the schema number is
/// hashed; behaviour unchanged (the trace-identity probe at schema 78 reproduces the previous
/// value).
/// Re-pinned for checksum schema 80 (plan `2026-12-07-transport-unload-cadence` §6, 79 -> 80):
/// each entity's unload countdown and the schema number are hashed; behaviour unchanged (the
/// trace-identity probe at schema 79 reproduces the previous value).
/// Re-pinned for checksum schema 81 (plan `2026-12-07-transport-unload-cadence` Amendment 1,
/// A1.9, 80 -> 81): each entity's boarding place and unload here, the world's next boarding
/// place and the schema number are hashed; behaviour unchanged (the trace-identity probe at
/// schema 80, the amendment's whole simulation with that state unencoded, reproduces the
/// previous value).
/// Re-pinned for checksum schema 82 (plan `2026-12-07-autocast-toggle` Amendment 1, §A1.5,
/// 81 -> 82): each weapon's acquisition exclusions and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe at schema 81 reproduces the previous value).
/// Re-pinned for checksum schema 83 (plan `2026-12-08-liberator-defender-viking-landing` §6,
/// 82 -> 83): each entity's zone point, the `SwitchMode` tag 31 and the schema number are hashed;
/// behaviour unchanged (the trace-identity probe at schema 82 reproduces the previous value).
/// Re-pinned for checksum schema 84 (plan `2026-11-28-unified-crowd-horizon` Amendment 28, `D-H11′`,
/// re-landed under Q0200 (a), 83 -> 84): each unit's `MovementMemory::chase_in_reach` and the schema
/// number are hashed; behaviour unchanged (the flag written but unhashed at schema 83, the rule off,
/// reproduces the previous value; the rule leaves this value as it is).
/// Re-pinned for checksum schema 85 (plan `2026-12-08-control-spells` §6, 84 -> 85): each entity's
/// spell channel and controlling owner, each projectile's attacker plane, the `UnitOrder` tag 32
/// (`CancelChannel`) and the schema number are hashed; behaviour unchanged (the trace-identity
/// probe, that state unhashed at schema 84, reproduces the previous value).
/// Re-pinned for checksum schema 87 (plan `2026-12-09-nydus-network` §6, 86 -> 87): each carrier's load
/// countdown (`Entity::load_cooldown`), each unload here's boarding bound (`UnloadHere::boarded_before`) and
/// the schema number are hashed; behaviour unchanged (the trace-identity probe, that state unhashed at
/// schema 86, reproduces the previous value).
/// Re-pinned for checksum schema 88 (plan `2026-12-10-faction-construction` §6, 87 -> 88,
/// provisional, on plan `2026-12-09-nydus-network`'s 87): each construction record's raiser, hidden
/// builder and shield gain, each entity's foundation and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe, that state unhashed at schema 87, reproduces the previous
/// value).
/// Re-pinned for checksum schema 89 (plan `2026-12-10-cliff-walkers-and-jumpers` §6, 88 -> 89): each
/// entity's cliff jump and the schema number are hashed; behaviour unchanged (the latency probe,
/// the jump unhashed at schema 88, reproduces the previous value).
/// Re-pinned for checksum schema 90 (plan `2026-12-12-sc2-mechanic-gaps` §6, 89 -> 90): each
/// entity's salvage countdown and the schema number are hashed; behaviour unchanged (WP5's
/// trace-identity probe reproduces the previous value at schema 89, and the plan's §8 counters
/// find no event of WP6 or WP7 here; evidence §3, §4).
/// Re-pinned for checksum schema 91 (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` §6, 90 -> 91):
/// the autocast disabler's countdown, a spell missile's flight state, each weapon's release slop
/// and the schema number are hashed; behaviour unchanged (WP6's trace-identity probe reproduces
/// the previous value at schema 90, and WP7's (e) counter finds no release here that the
/// per-weapon slop decides differently; evidence §4, §5).
/// Re-pinned for checksum schema 92 (plan `2026-12-14-morph-sections` §6, 91 -> 92): each
/// entity's zone search state and the schema number are hashed; behaviour unchanged (WP3's
/// trace-identity probe reproduces the previous value at schema 91, and no Defender Mode channel
/// starts here; evidence §1.4, §3).
/// Re-pinned for checksum schema 93 (plan `2026-12-15-swarm-playable` §6, 92 -> 93): each placed
/// structure's open footprint, each player's placement-only memory and the schema number are hashed;
/// behaviour unchanged (WP4's trace-identity probe reproduces the previous value at schema 92, and no
/// tumor burrows here; evidence §5).
/// Re-pinned for checksum schema 94 (plan `2026-12-15-hellbat-archon-battlecruiser` WP8, 93 -> 94):
/// each entity's merge and cast holds, each effect context's cast point and the merge command's
/// tag are hashed; behaviour unchanged (WP5's trace-identity probe, all of them unhashed at
/// schema 93, reproduces the previous value).
/// Re-pinned for checksum schema 98 (plan `2026-12-20-cleanroom-movement` WP-C2, 94 -> 98, with heal-repair's healing (95) also hashed, re-pinned in batch-1220a): each
/// entity's clean-room memory is hashed; behaviour unchanged (the probe with the memory unhashed
/// at schema 94 reproduces the previous value).
/// Re-pinned for checksum schema 99 (plan `2026-12-20-cleanroom-movement` landing L-1, 98 -> 99):
/// the clean-room memory in its built shape (WP-C5 to WP-C7c, Amendment 23's remembered yield) is
/// hashed; behaviour unchanged (the default pipeline was `Horizon`; the first-difference trace of
/// landing L-1 moves no position, order or target).
/// Re-pinned for checksum schema 100 (owner answer Q0265, 99 -> 100): where each unit stands and
/// since when is hashed; behaviour unchanged (only the `Cleanroom` pipeline writes or reads it).
/// Re-pinned for checksum schema 101 (100 -> 101): the stalemate and reveal state of the match is
/// hashed; behaviour unchanged (that state unhashed at schema 100 reproduces the previous value).
const SOLVER_GAP_DEV_CHECKSUM: u64 = 10_085_767_231_032_671_598;
/// `Solver`'s world checksum after `cross` development seed 1, before `WP23`.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `12_428_393_032_599_569_700`).
/// Re-pinned for plan `2026-12-02-morphs-larva-warpin-power` WP6 (checksum schema 76 -> 77): the
/// warp-in state is hashed; behaviour unchanged (the latent form at schema 76 reproduces the
/// previous value).
/// Re-pinned for checksum schema 78 (plans `2026-12-02-morphs-larva-warpin-power` WP7 and
/// `2026-12-05-half-unit-supply` WP1): the larva state is hashed and supply is encoded in half
/// units; behaviour unchanged (the latent form at schema 77 reproduces `main`'s value).
/// Re-pinned for checksum schema 79 (plan `2026-12-07-autocast-toggle` §5, 78 -> 79): each
/// entity's autocast switches replace the automatic-morph switch and the schema number is
/// hashed; behaviour unchanged (the trace-identity probe at schema 78 reproduces the previous
/// value).
/// Re-pinned for checksum schema 80 (plan `2026-12-07-transport-unload-cadence` §6, 79 -> 80):
/// each entity's unload countdown and the schema number are hashed; behaviour unchanged (the
/// trace-identity probe at schema 79 reproduces the previous value).
/// Re-pinned for checksum schema 81 (plan `2026-12-07-transport-unload-cadence` Amendment 1,
/// A1.9, 80 -> 81): each entity's boarding place and unload here, the world's next boarding
/// place and the schema number are hashed; behaviour unchanged (the trace-identity probe at
/// schema 80, the amendment's whole simulation with that state unencoded, reproduces the
/// previous value).
/// Re-pinned for checksum schema 82 (plan `2026-12-07-autocast-toggle` Amendment 1, §A1.5,
/// 81 -> 82): each weapon's acquisition exclusions and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe at schema 81 reproduces the previous value).
/// Re-pinned for checksum schema 83 (plan `2026-12-08-liberator-defender-viking-landing` §6,
/// 82 -> 83): each entity's zone point, the `SwitchMode` tag 31 and the schema number are hashed;
/// behaviour unchanged (the trace-identity probe at schema 82 reproduces the previous value).
/// Re-pinned for checksum schema 84 (plan `2026-11-28-unified-crowd-horizon` Amendment 28, `D-H11′`,
/// re-landed under Q0200 (a), 83 -> 84): each unit's `MovementMemory::chase_in_reach` and the schema
/// number are hashed; behaviour unchanged (the flag written but unhashed at schema 83, the rule off,
/// reproduces the previous value; the rule leaves this value as it is).
/// Re-pinned for checksum schema 85 (plan `2026-12-08-control-spells` §6, 84 -> 85): each entity's
/// spell channel and controlling owner, each projectile's attacker plane, the `UnitOrder` tag 32
/// (`CancelChannel`) and the schema number are hashed; behaviour unchanged (the trace-identity
/// probe, that state unhashed at schema 84, reproduces the previous value).
/// Re-pinned for checksum schema 87 (plan `2026-12-09-nydus-network` §6, 86 -> 87): each carrier's load
/// countdown (`Entity::load_cooldown`), each unload here's boarding bound (`UnloadHere::boarded_before`) and
/// the schema number are hashed; behaviour unchanged (the trace-identity probe, that state unhashed at
/// schema 86, reproduces the previous value).
/// Re-pinned for checksum schema 88 (plan `2026-12-10-faction-construction` §6, 87 -> 88,
/// provisional, on plan `2026-12-09-nydus-network`'s 87): each construction record's raiser, hidden
/// builder and shield gain, each entity's foundation and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe, that state unhashed at schema 87, reproduces the previous
/// value).
/// Re-pinned for checksum schema 89 (plan `2026-12-10-cliff-walkers-and-jumpers` §6, 88 -> 89): each
/// entity's cliff jump and the schema number are hashed; behaviour unchanged (the latency probe,
/// the jump unhashed at schema 88, reproduces the previous value).
/// Re-pinned for checksum schema 90 (plan `2026-12-12-sc2-mechanic-gaps` §6, 89 -> 90): each
/// entity's salvage countdown and the schema number are hashed; behaviour unchanged (WP5's
/// trace-identity probe reproduces the previous value at schema 89, and the plan's §8 counters
/// find no event of WP6 or WP7 here; evidence §3, §4).
/// Re-pinned for checksum schema 91 (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` §6, 90 -> 91):
/// the autocast disabler's countdown, a spell missile's flight state, each weapon's release slop
/// and the schema number are hashed; behaviour unchanged (WP6's trace-identity probe reproduces
/// the previous value at schema 90, and WP7's (e) counter finds no release here that the
/// per-weapon slop decides differently; evidence §4, §5).
/// Re-pinned for checksum schema 92 (plan `2026-12-14-morph-sections` §6, 91 -> 92): each
/// entity's zone search state and the schema number are hashed; behaviour unchanged (WP3's
/// trace-identity probe reproduces the previous value at schema 91, and no Defender Mode channel
/// starts here; evidence §1.4, §3).
/// Re-pinned for checksum schema 93 (plan `2026-12-15-swarm-playable` §6, 92 -> 93): each placed
/// structure's open footprint, each player's placement-only memory and the schema number are hashed;
/// behaviour unchanged (WP4's trace-identity probe reproduces the previous value at schema 92, and no
/// tumor burrows here; evidence §5).
/// Re-pinned for checksum schema 94 (plan `2026-12-15-hellbat-archon-battlecruiser` WP8, 93 -> 94):
/// each entity's merge and cast holds, each effect context's cast point and the merge command's
/// tag are hashed; behaviour unchanged (WP5's trace-identity probe, all of them unhashed at
/// schema 93, reproduces the previous value).
/// Re-pinned for checksum schema 98 (plan `2026-12-20-cleanroom-movement` WP-C2, 94 -> 98, with heal-repair's healing (95) also hashed, re-pinned in batch-1220a): each
/// entity's clean-room memory is hashed; behaviour unchanged (the probe with the memory unhashed
/// at schema 94 reproduces the previous value).
/// Re-pinned for checksum schema 99 (plan `2026-12-20-cleanroom-movement` landing L-1, 98 -> 99):
/// the clean-room memory in its built shape (WP-C5 to WP-C7c, Amendment 23's remembered yield) is
/// hashed; behaviour unchanged (the default pipeline was `Horizon`; the first-difference trace of
/// landing L-1 moves no position, order or target).
/// Re-pinned for checksum schema 100 (owner answer Q0265, 99 -> 100): where each unit stands and
/// since when is hashed; behaviour unchanged (only the `Cleanroom` pipeline writes or reads it).
/// Re-pinned for checksum schema 101 (100 -> 101): the stalemate and reveal state of the match is
/// hashed; behaviour unchanged (that state unhashed at schema 100 reproduces the previous value).
const SOLVER_CROSS_CHECKSUM: u64 = 13_530_923_991_580_204_180;
/// `Solver`'s world checksum after `enemy-press` development seed 311, before `WP23`.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 4: the map's corner bevels
/// re-apex the corner fans (Lemma L-6); first difference tick 447 (`Solver`) / 500 (`Horizon`):
/// unit 1's goal in the bevelled corner cell (47, 0) answers (46.5, 0.5) for (47.5, 0.5)
/// (`Solver`), and `Horizon`'s wall-shadow query (`blocking_segments_within`) sees the toe of
/// (47, 0) (evidence §14, (i-m)); with the schema step 73 -> 74 (was `5_066_423_614_762_366_698`).
/// Re-pinned for plan `2026-12-02-morphs-larva-warpin-power` WP6 (checksum schema 76 -> 77): the
/// warp-in state is hashed; behaviour unchanged (the latent form at schema 76 reproduces the
/// previous value).
/// Re-pinned for checksum schema 78 (plans `2026-12-02-morphs-larva-warpin-power` WP7 and
/// `2026-12-05-half-unit-supply` WP1): the larva state is hashed and supply is encoded in half
/// units; behaviour unchanged (the latent form at schema 77 reproduces `main`'s value).
/// Re-pinned for checksum schema 79 (plan `2026-12-07-autocast-toggle` §5, 78 -> 79): each
/// entity's autocast switches replace the automatic-morph switch and the schema number is
/// hashed; behaviour unchanged (the trace-identity probe at schema 78 reproduces the previous
/// value).
/// Restated for plan `2026-11-28-unified-crowd-horizon` Amendment 28 `WP78` (§32.6): the
/// scene's scratch weapons of reach at most 1 now carry the melee flag, so the Q0095 nudge
/// (`nudge_radial`) acts on its engaged attackers. Traced: the same tree with `nudge_radial`
/// turned off reproduces the previous value `6_159_500_853_109_177_174` (evidence §10.44).
/// Re-pinned for checksum schema 80 (plan `2026-12-07-transport-unload-cadence` §6, 79 -> 80):
/// each entity's unload countdown and the schema number are hashed; behaviour unchanged (the
/// trace-identity probe at schema 79 reproduces the previous value).
/// Re-pinned for checksum schema 81 (plan `2026-12-07-transport-unload-cadence` Amendment 1,
/// A1.9, 80 -> 81): each entity's boarding place and unload here, the world's next boarding
/// place and the schema number are hashed; behaviour unchanged (the trace-identity probe at
/// schema 80, the amendment's whole simulation with that state unencoded, reproduces the
/// previous value).
/// Re-pinned for checksum schema 82 (plan `2026-12-07-autocast-toggle` Amendment 1, §A1.5,
/// 81 -> 82): each weapon's acquisition exclusions and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe at schema 81 reproduces the previous value).
/// Re-pinned for checksum schema 83 (plan `2026-12-08-liberator-defender-viking-landing` §6,
/// 82 -> 83): each entity's zone point, the `SwitchMode` tag 31 and the schema number are hashed;
/// behaviour unchanged (the trace-identity probe at schema 82 reproduces the previous value).
/// Re-pinned for checksum schema 84 (plan `2026-11-28-unified-crowd-horizon` Amendment 28, `D-H11′`,
/// re-landed under Q0200 (a), 83 -> 84): each unit's `MovementMemory::chase_in_reach` and the schema
/// number are hashed; behaviour unchanged (the flag written but unhashed at schema 83, the rule off,
/// reproduces the previous value; the rule leaves this value as it is).
/// Re-pinned for checksum schema 85 (plan `2026-12-08-control-spells` §6, 84 -> 85): each entity's
/// spell channel and controlling owner, each projectile's attacker plane, the `UnitOrder` tag 32
/// (`CancelChannel`) and the schema number are hashed; behaviour unchanged (the trace-identity
/// probe, that state unhashed at schema 84, reproduces the previous value).
/// Re-pinned for checksum schema 87 (plan `2026-12-09-nydus-network` §6, 86 -> 87): each carrier's load
/// countdown (`Entity::load_cooldown`), each unload here's boarding bound (`UnloadHere::boarded_before`) and
/// the schema number are hashed; behaviour unchanged (the trace-identity probe, that state unhashed at
/// schema 86, reproduces the previous value).
/// Re-pinned for checksum schema 88 (plan `2026-12-10-faction-construction` §6, 87 -> 88,
/// provisional, on plan `2026-12-09-nydus-network`'s 87): each construction record's raiser, hidden
/// builder and shield gain, each entity's foundation and the schema number are hashed; behaviour
/// unchanged (the trace-identity probe, that state unhashed at schema 87, reproduces the previous
/// value).
/// Re-pinned for checksum schema 89 (plan `2026-12-10-cliff-walkers-and-jumpers` §6, 88 -> 89): each
/// entity's cliff jump and the schema number are hashed; behaviour unchanged (the latency probe,
/// the jump unhashed at schema 88, reproduces the previous value).
/// Re-pinned for checksum schema 90 (plan `2026-12-12-sc2-mechanic-gaps` §6, 89 -> 90): each
/// entity's salvage countdown and the schema number are hashed; behaviour unchanged (WP5's
/// trace-identity probe reproduces the previous value at schema 89, and the plan's §8 counters
/// find no event of WP6 or WP7 here; evidence §3, §4).
/// Re-pinned for checksum schema 91 (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` §6, 90 -> 91):
/// the autocast disabler's countdown, a spell missile's flight state, each weapon's release slop
/// and the schema number are hashed; behaviour unchanged (WP6's trace-identity probe reproduces
/// the previous value at schema 90, and WP7's (e) counter finds no release here that the
/// per-weapon slop decides differently; evidence §4, §5).
/// Re-pinned for checksum schema 92 (plan `2026-12-14-morph-sections` §6, 91 -> 92): each
/// entity's zone search state and the schema number are hashed; behaviour unchanged (WP3's
/// trace-identity probe reproduces the previous value at schema 91, and no Defender Mode channel
/// starts here; evidence §1.4, §3).
/// Re-pinned for checksum schema 93 (plan `2026-12-15-swarm-playable` §6, 92 -> 93): each placed
/// structure's open footprint, each player's placement-only memory and the schema number are hashed;
/// behaviour unchanged (WP4's trace-identity probe reproduces the previous value at schema 92, and no
/// tumor burrows here; evidence §5).
/// Re-pinned for checksum schema 94 (plan `2026-12-15-hellbat-archon-battlecruiser` WP8, 93 -> 94):
/// each entity's merge and cast holds, each effect context's cast point and the merge command's
/// tag are hashed; behaviour unchanged (WP5's trace-identity probe, all of them unhashed at
/// schema 93, reproduces the previous value).
/// Re-pinned for checksum schema 98 (plan `2026-12-20-cleanroom-movement` WP-C2, 94 -> 98, with heal-repair's healing (95) also hashed, re-pinned in batch-1220a): each
/// entity's clean-room memory is hashed; behaviour unchanged (the probe with the memory unhashed
/// at schema 94 reproduces the previous value).
/// Re-pinned for checksum schema 99 (plan `2026-12-20-cleanroom-movement` landing L-1, 98 -> 99):
/// the clean-room memory in its built shape (WP-C5 to WP-C7c, Amendment 23's remembered yield) is
/// hashed; behaviour unchanged (the default pipeline was `Horizon`; the first-difference trace of
/// landing L-1 moves no position, order or target).
/// Re-pinned for checksum schema 100 (owner answer Q0265, 99 -> 100): where each unit stands and
/// since when is hashed; behaviour unchanged (only the `Cleanroom` pipeline writes or reads it).
/// Re-pinned for checksum schema 101 (100 -> 101): the stalemate and reveal state of the match is
/// hashed; behaviour unchanged (that state unhashed at schema 100 reproduces the previous value).
const SOLVER_ENEMY_PRESS_CHECKSUM: u64 = 12_994_326_015_735_595_504;
