//! # Integration Test: `WP21`'s Rules on the Scenes That Exposed Them
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 10 (§14) traced four defect
//! classes of `MovementPipeline::Horizon` on development and extended development (XD) harness
//! seeds, and `WP21` built one general rule for each:
//! - **`D-H7i` (B-270, M5):** a friend given a fresh non-attack order this tick no longer anchors
//!   the snapshot as a fighter holding ground, so walkers do not treat friends that walk away
//!   with them as walls (`stutter` XD 7,003,623 and 7,007,149).
//! - **`D-H7j` (B-271, M6):** a terrain-pinched crowd keeps relaxing past the pinch cap while it
//!   still converges and a friend pair with a moving body overlaps beyond the catalog's moving
//!   tolerance (`deep-queue` XD 7,002,909).
//! - **`D-H7k` (B-272, M7):** built, then reverted under stop rule S-H14: it fixed the two traced
//!   `corner` doorway scenes but gave up in two other `w=3; r=1` XD scenes (7,052,186 and
//!   7,095,064), so its acceptance row failed and B-272 stays open. No test of it remains.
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
//! (`D-H7i`'s anchor) and `movement/solver/horizon_pass.rs` (`D-H7j`'s continuation test and its
//! exact speed-up).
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
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `8_298_620_721_297_222_069`).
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
const SOLVER_STUTTER_CHECKSUM: u64 = 157_077_239_842_046_089;
/// `Solver`'s world checksum after `corner` XD 7,013,232, before `WP21`.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `1_324_475_380_743_987_783`).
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
const SOLVER_CORNER_CHECKSUM: u64 = 9_917_305_155_652_875_055;
/// `Solver`'s world checksum after `enemy-press` development seed 311, before `WP21`.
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
/// `Solver`'s world checksum after `deep-queue` XD 7,002,909, before `WP21`.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `2_469_264_159_903_040_561`).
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
/// turned off reproduces the previous value `17_271_708_045_863_126_838` (evidence §10.44).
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
const SOLVER_DEEP_QUEUE_CHECKSUM: u64 = 12_813_654_641_400_027_092;

/// §14.10 test 5.8: the exact speed-up built with `D-H7j` (an uncached pair farther apart than
/// its radius sum is rejected before the dead band is computed) changes no result. Each scene
/// is played under `Horizon` with the three kept `WP21` rules (`D-H7i`, `D-H7j`, `D-H7l`) and its
/// world checksum compared with the one recorded on the same rules before the speed-up (the
/// prototype's `proto-clean.diff` on `horizon-fix` `bd532878`, `D-H7k` switched off). The
/// `deep-queue` scene is a terrain-pinched crowd of 73 bodies that runs the extension `D-H7j`
/// lets continue; the others cover a firing line, a doorway and an enemy press.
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

/// `Horizon`'s world checksum after `deep-queue` XD 7,002,909 with the three kept rules, before
/// the speed-up.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `9_480_246_539_586_830_320`).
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
/// turned off reproduces the previous value `8_211_084_112_938_682_419` (evidence §10.44).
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
const HORIZON_DEEP_QUEUE_CHECKSUM: u64 = 3_056_882_638_985_065_761;
/// The same after `stutter` XD 7,003,623.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `13_414_548_796_357_779_484`).
/// Re-pinned for plan `2026-12-02-morphs-larva-warpin-power` WP6 (checksum schema 76 -> 77): the
/// warp-in state is hashed; behaviour unchanged (the latent form at schema 76 reproduces the
/// previous value).
/// Re-pinned for checksum schema 78 (plans `2026-12-02-morphs-larva-warpin-power` WP7 and
/// `2026-12-05-half-unit-supply` WP1): the larva state is hashed and supply is encoded in half
/// units; behaviour unchanged (the latent form at schema 77 reproduces `main`'s value).
/// Re-pinned for plan `2026-11-28-unified-crowd-horizon` Amendment 23 (`D-B303`, B-303, §27.6
/// item 8): the scene's stutterers walk back from the pillar with no `current_target`, as a
/// player's non-queued `Move` now takes the replaced attack's target with it, so contact no
/// longer reads them as engaged inside their band; behaviour moves by that rule alone (was
/// `15_030_052_946_999_501_916`). The test's claim is re-checked: the other three rows
/// reproduce, and the scene played on `D-B303` with the speed-up switched off gives this value.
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
const HORIZON_STUTTER_CHECKSUM: u64 = 14_557_306_952_523_554_099;
/// The same after `corner` XD 7,013,232.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `12_647_268_678_162_267_736`).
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
const HORIZON_CORNER_CHECKSUM: u64 = 16_413_369_525_496_544_645;
/// The same after `enemy-press` development seed 311.
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 4: the map's corner bevels
/// re-apex the corner fans (Lemma L-6); first difference tick 447 (`Solver`) / 500 (`Horizon`):
/// unit 1's goal in the bevelled corner cell (47, 0) answers (46.5, 0.5) for (47.5, 0.5)
/// (`Solver`), and `Horizon`'s wall-shadow query (`blocking_segments_within`) sees the toe of
/// (47, 0) (evidence §14, (i-m)); with the schema step 73 -> 74 (was `4_901_794_895_080_314_248`).
/// Re-pinned for plan `2026-12-02-morphs-larva-warpin-power` WP6 (checksum schema 76 -> 77): the
/// warp-in state is hashed; behaviour unchanged (the latent form at schema 76 reproduces the
/// previous value).
/// Re-pinned for plan `2026-11-28-unified-crowd-horizon` Amendment 16 `WP37` (`D-H7t`, a ring body's
/// shadow measured from the ring slot nearest it; behaviour, schema 77 unchanged; was
/// `2_547_311_565_115_122_606`): the pursuers' ring (radius 1.855) of unit 4 leaves out the shadow of
/// unit 7, which stands inside the ring connected to its centre but across the wall from its own
/// ring slot (evidence §10.20; `enemy-press` 311 is one of the 78 development scenes `D-H7t` moves).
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
/// turned off reproduces the previous value `8_032_508_329_433_219_797` (evidence §10.44).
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
const HORIZON_ENEMY_PRESS_CHECKSUM: u64 = 17_468_153_282_391_979_960;
