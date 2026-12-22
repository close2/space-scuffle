//! # Integration Test: A Queue Is Not Sent at a Pocket It Cannot Enter (B-268)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 9 (§13), rule `D-H7h`: under
//! `Horizon`, a free arc of a target's engagement ring that lies between terrain and the shadow
//! of a settled friend, and that no walker can enter under the contact rules while that friend
//! holds, is not offered to the pursuers. §13.7 tests 2 and 8 live here, because they play a
//! whole scene through the harness's scene player and meter; tests 1 and 3 to 7 are the unit
//! tests of `movement/frontier/pocket.rs`.
//!
//! The scene is the geometry of harness `deep-queue` development seed 655 (§13.2.2), written out
//! by hand rather than generated: a corridor six cells wide along a 64 × 16 map, an immobile
//! enemy pillar of radius 3 at (50, 8) that plugs it, and 66 attackers of radius 0.375
//! (weapon range 0.75, a melee weapon since the harness's `WP78`, speed 0.1875) in 11 ranks of 6 files, told to attack it. The pillar's
//! engagement ring (radius 4.105) leaves a corner pocket at about (46.84, 10.60), between the
//! north wall and the attacker that settles at about (46.39, 9.95) on its own bearing point; a
//! walker must pass that attacker 0.07 nearer the wall than it leaves.
//!
//! # Invariants
//! - The scratch archetypes are written here (C5); no shipped archetype is named.
//! - Positions are converted to `f64` for measurement only.

#![allow(clippy::expect_used, clippy::panic, clippy::cast_precision_loss)]

use sim_core::catalog::MovementPipeline;
use sim_fixtures::harness::corpus::{
    Answer, MapSpec, Role, Scenario, ScratchArchetype, Spawn, LATTICE,
};
use sim_fixtures::harness::metrics::ScenarioMeter;
use sim_fixtures::harness::{Family, RunOptions, ScenePlay};
use sim_types::{EntityId, SimVec2};

/// Ticks each scene is played: the column converges on the pocket from tick 28 and, before
/// `D-H7h`, its worst overlap came at tick 46 and the pocket was entered at tick 80.
const SCENE_TICKS: u32 = 160;

/// The largest moving friend overlap share any `deep-queue` scene shows under `Solver` on the
/// development seeds (§12.4's bar for `fo_move_max`).
const SOLVER_WORST_MOVING_OVERLAP: f64 = 0.190;

/// The pocket's point: where the ring of radius 4.105 round (50, 8) meets the line y = 10.625
/// that a centre of radius 0.375 may not cross, world units.
const POCKET: (f64, f64) = (46.84, 10.60);

/// A slot point this close to [`POCKET`] is the pocket's, world units.
const POCKET_TOLERANCE: f64 = 0.1;

/// The world checksum of the scene played [`SCENE_TICKS`] ticks under `Solver`, recorded on
/// `horizon-fix` `863cfd02`, before `D-H7h` was built. `D-H7h` is a `Horizon` rule, so `Solver`
/// plays this scene bit for bit as before (S-H7).
/// Re-pinned for plan `2026-12-02-diagonal-cliff-walkability` Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// hashed; behaviour unchanged (the latent form at schema 73 reproduces `2_023_076_820_431_114_303`).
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
/// Restated for plan `2026-11-28-unified-crowd-horizon` Amendment 28 `WP78` (§32.6): the scratch
/// weapon of reach 0.75 now carries the melee flag, so under `Solver` the Q0095 nudge
/// (`nudge_radial`) acts on the engaged attackers. Traced: the same tree with `nudge_radial`
/// turned off reproduces the previous value `1_172_208_847_974_885_067` (evidence §10.44); the
/// pocket rule is still not read under `Solver`.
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
const SOLVER_CHECKSUM: u64 = 5_661_055_943_715_600_299;

/// The attacker of the scene: radius 0.375, speed 0.1875, range 0.75, push priority 10.
const ATTACKER: ScratchArchetype = ScratchArchetype {
    radius: 24,
    speed: "0.1875",
    range: Some("0.75"),
    priority: 10,
};

/// The immobile pillar: radius 3, unarmed.
const PILLAR: ScratchArchetype = ScratchArchetype {
    radius: 192,
    speed: "0.0",
    range: None,
    priority: 10,
};

/// The seed-655 geometry of `deep-queue`, built by hand (see the module documentation).
fn sealed_corner_scene() -> Scenario {
    let (low, rows) = (5_u32, 6_u32);
    let blocked = (0..16_u32)
        .filter(|y| !(low..low + rows).contains(y))
        .flat_map(|y| (0..64_u32).map(move |x| (x, y)))
        .collect();
    let middle = i64::from(low) * LATTICE + 6 * 32;
    let pillar_at = (50 * LATTICE, middle);
    let pitch = 2 * ATTACKER.radius + 16;
    let front = pillar_at.0 - PILLAR.radius - ATTACKER.radius - 3 * LATTICE;
    let mut spawns = vec![Spawn {
        archetype: 1,
        owner: 1,
        at: pillar_at,
        role: Role::Pillar,
    }];
    let files = 6_i64;
    for rank in 0..11_i64 {
        for file in 0..files {
            spawns.push(Spawn {
                archetype: 0,
                owner: 0,
                at: (
                    front - rank * pitch,
                    middle + pitch * (2 * file - (files - 1)) / 2,
                ),
                role: Role::Attack,
            });
        }
    }
    Scenario {
        family: Family::DeepQueue,
        seed: 0,
        relabel: false,
        params: "hand-built: deep-queue seed 655's geometry".to_owned(),
        map: MapSpec {
            size: (64, 16),
            blocked,
            geysers: Vec::new(),
        },
        archetypes: vec![ATTACKER, PILLAR],
        spawns,
        ticks: SCENE_TICKS,
        expected: 7,
        answer: Answer::Ring,
        script: Vec::new(),
        known: None,
    }
}

fn xy(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// §13.7 test 2: in the seed-655 geometry no pursuer is aimed at the corner pocket while the
/// attacker that seals it holds its place, and the largest moving friend overlap stays at or
/// below `Solver`'s worst. Before `D-H7h` all 59 queued pursuers were aimed at the pocket from
/// tick 28 and two walking friends overlapped by 0.244 of their radii at tick 46.
#[test]
fn a_queue_does_not_converge_on_a_sealed_pocket() {
    let scenario = sealed_corner_scene();
    let options = RunOptions::with_pipeline(MovementPipeline::Horizon).expect("invariant: rules");
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    let mut meter = ScenarioMeter::new(&play.world, &scenario, &play.ids);
    // The north file's front-rank attacker (spawn 6: the pillar, then rank 0's six files) is the
    // one that settles on the ring by the north wall and seals the pocket.
    let sealer: EntityId = play.ids[6];
    let mut held_at: Option<(f64, f64)> = None;
    let mut worst_aimed = (0_usize, 0_u32);
    for _ in 0..scenario.ticks {
        play.step();
        meter.observe(&play.world);
        let world = &play.world;
        assert_eq!(world.diagnostics(), [], "tick {}", world.current_tick);
        let sealer_at = xy(world.entities[&sealer].position);
        let settled = world.entities[&sealer].velocity == SimVec2::ZERO;
        match held_at {
            None if settled && sealer_at.1 > 9.5 => held_at = Some(sealer_at),
            Some(at) if dist(at, sealer_at) > 1e-3 => break,
            _ => {}
        }
        if held_at.is_none() {
            continue;
        }
        let aimed = world
            .entities
            .values()
            .filter(|e| e.owner.0 == 0 && e.id != sealer)
            .filter(|e| {
                e.movement.slot.is_some_and(|slot| {
                    dist(xy(slot.point), POCKET) <= POCKET_TOLERANCE
                        && dist(xy(e.position), POCKET) > POCKET_TOLERANCE
                })
            })
            .count();
        if aimed > worst_aimed.0 {
            worst_aimed = (aimed, world.current_tick);
        }
    }
    assert!(
        held_at.is_some(),
        "premise: the north front attacker settles by the wall"
    );
    assert_eq!(
        worst_aimed.0, 0,
        "{} pursuers aimed at the sealed pocket at tick {}",
        worst_aimed.0, worst_aimed.1
    );
    let row = meter.finish();
    assert!(
        row.fo_move_max <= SOLVER_WORST_MOVING_OVERLAP,
        "moving friend overlap {:.4} above Solver's worst {SOLVER_WORST_MOVING_OVERLAP}",
        row.fo_move_max
    );
}

/// §13.7 test 8: `Solver` plays the sealed-pocket scene bit for bit as it did before `D-H7h`
/// (S-H7): its checksum after [`SCENE_TICKS`] ticks is the one recorded before the rule existed.
#[test]
fn solver_is_unaffected_by_the_pocket_rule() {
    let scenario = sealed_corner_scene();
    let options = RunOptions::with_pipeline(MovementPipeline::Solver).expect("invariant: rules");
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    for _ in 0..scenario.ticks {
        play.step();
    }
    assert_eq!(play.world.compute_checksum(), SOLVER_CHECKSUM);
}
