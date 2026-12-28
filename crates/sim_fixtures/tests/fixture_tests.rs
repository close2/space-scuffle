//! Behaviour of the test fixtures: the sandbox scene and the embedded shipped data.
//!
//! # Responsibility
//! Pins that the battle sandbox is built whole or not at all, that its scene is unchanged from
//! the constructor it replaced, and that the embedded catalogs are the files the game loads.
//!
//! # How it fits
//! Every other crate's tests build worlds through `sim_fixtures`; these tests make sure those
//! worlds are what the shipped data and the former `sim_core` constructors produced.
//!
//! # Invariants
//! - The sandbox reports a spawn it cannot make; it never returns a world with entities missing.
//! - The embedded catalogs equal `RuntimeCatalogs::load_from_directory("assets/catalog")`.

use sim_core::catalog::RuntimeCatalogs;
use sim_fixtures::{default_battle_sandbox, default_battle_sandbox_on, SandboxError};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{PlayerId, ShapeKind};
use std::error::Error;
use std::path::PathBuf;

/// Checksum of the default sandbox's spawned state, recorded from
/// `SimWorld::new_default_battle_sandbox` before Phase 9 WP10 moved it here. Re-recorded for
/// checksum schema 10 (plan 2026-11-04-battle-flipbook-animation WP2), which stopped encoding
/// each entity's constant-zero `anim_progress`; the spawned state itself did not change.
/// Re-recorded for plan 2026-11-04-combat-sc2-alignment WP9: a new entity's hashed
/// `ticks_since_last_damage` starts at `u16::MAX` instead of 250; nothing else changed.
/// Re-recorded for checksum schema 11 (plan 2026-11-05-sc2-deviation-fixes WP4, B-11), which
/// encodes each entity's `previous_target_position`, `None` at spawn.
/// Re-recorded for checksum schema 12 (plan 2026-11-05-sc2-deviation-fixes WP5, B-2), which
/// encodes each weapon's strike spacing and each entity's `pending_strikes`, `None` at spawn.
/// Re-recorded for checksum schema 13 (WP6, B-14), which encodes each weapon's bonus against
/// every attribute in place of its Armored and Light bonuses.
/// Re-recorded for checksum schema 14 (work package 8a, B-16), which encodes each splash as its
/// list of zones in place of three fixed radii.
/// Re-recorded for checksum schema 15 (work package 8b, B-18), which encodes each splash's shape.
/// Re-recorded for checksum schema 16 (work package 9, B-82), which encodes each weapon's
/// structure strike.
/// Re-recorded for checksum schema 17 (work package 10, B-29), which encodes each weapon's
/// acquisition arc and each unit's engaged target.
/// Re-recorded for checksum schema 18 (work package 10, B-30), which encodes each weapon's turret
/// idle behaviour.
/// Re-recorded for checksum schema 19 (work package 11, B-3), which encodes each weapon's random
/// delay range and each unit's carried delay.
/// Re-recorded for checksum schema 20 (work package 13a, B-41), which encodes each unit's barrier
/// window, absorption left and cooldown.
/// Re-recorded for checksum schema 21 (work package 13c, B-43), which encodes each unit's attack
/// dash cooldown.
/// Re-recorded for checksum schema 22 (plan 2026-11-09-sc2-pathfinding WP2+WP3, B-100), which
/// encodes each unit's `corner_round`, 0 at spawn.
/// Re-recorded for checksum schema 23 (owner answer to Q0058), which encodes whether each weapon's
/// burst and each pending burst is channeled, and schema 24 (owner answer to Q0063), which encodes
/// whether each splash is centred on its target's edge.
/// Re-recorded for checksum schema 25 (plan 2026-11-09-friendly-blocking WP3, B-104, B-105), which
/// encodes each unit's surround-walk state, all at its defaults at spawn.
/// Re-recorded for checksum schema 26 (B-85), which encodes each splash line's search period
/// and each unit's pending line searches, none at spawn.
/// Re-recorded for checksum schema 27 (plan 2026-11-10-group-routing WP3), which encodes each
/// unit's count of route orders issued (0 at spawn) and the world's route groups (none).
/// Re-recorded for checksum schema 28 (plan `2026-11-10-spellcaster-mechanics`, package 1b), which
/// encodes each weapon's melee flag, each unit's cast lock and displacement (none) and the
/// world's effect state (empty).
/// Re-recorded for checksum schema 29 (the same plan, package 2b, D-12), which no longer encodes
/// the hazard zones (none), the next hazard id or each unit's last storm damage tick (none).
/// Re-recorded for checksum schema 30 (plan `2026-11-18-contour-footprints` WP2), which encodes
/// each placed structure's footprint shape; a scratch build that does not encode the shape and
/// keeps schema 29 reproduces `1_650_891_098_077_756_775`.
/// Re-recorded for plan `2026-11-18-contour-footprints` Amendment 4 (B-142), which hashes each
/// unit's leash origin; a scratch build that leaves it unhashed reproduces
/// `13_611_770_232_129_032_728`.
/// Re-recorded for plan `2026-11-18-contour-footprints` WP6 (B-134, B-138): the sandbox's
/// structures take their 5.0.14 footprint shapes, which are hashed and change their clearance.
/// Every entity stands where it stood; a scratch run with the full-square catalog reproduces
/// `17_544_490_958_066_995_222`.
/// Re-recorded for checksum schema 31 (plan `2026-11-19-crowd-edge-steering-2` WP3, B-103), which
/// encodes each unit's surround-walk retreat, 0 at spawn; a scratch build that does not encode
/// it and keeps schema 30 reproduces `15_355_001_956_314_655_944`.
/// Re-recorded for plan `2026-11-20-resource-footprints` WP3 and WP5 (B-147): `default_arena`'s
/// nodes are re-laid (node positions are hashed) and schema 32 hashes each node's placed
/// footprint and each cell's resource occupant, whose outlines also change the clearance. Every
/// entity is as before: the checksum ending after the route groups, with the schema number held
/// at 31 (a scratch switch, not committed), is `3_802_618_527_547_176_050` on `e58f1af1` and on
/// this tree.
/// Re-recorded for checksum schema 33 (plan `2026-11-22-harvest-timing` WP2, B-150, B-151), which
/// encodes each unit's return-delay countdown, 0 at spawn; a scratch build that does not encode it
/// and keeps schema 32 reproduces `6_458_594_406_894_179_644`.
/// Re-recorded for checksum schema 34 (plan `2026-11-23-production-queue` WP1, D-6), which
/// encodes each queued job's `in_production` and each entity's rally; the sandbox's town halls
/// rally themselves at creation (D-7). A scratch build that does not encode either field and keeps
/// schema 33 reproduces `3_827_951_643_646_962_361`.
/// Re-recorded for checksum schema 35 (plan `2026-11-20-contact-solver`, Amendment 10), which
/// encodes each unit's side-rule commitment and remembered gap (none under the legacy pipeline);
/// a scratch build that leaves them unhashed and keeps schema 34 reproduces
/// `16_199_664_925_193_234_964`.
/// Re-recorded for checksum schema 36 (plan `2026-11-23-splash-centres` WP1, D-6), which encodes
/// each splash's impact and target-radius condition; a scratch build that leaves them unhashed
/// and keeps schema 35 reproduces `14_665_724_469_072_757_732`.
/// Re-recorded for checksum schema 37 (plan `2026-11-23-splash-cliff-levels` WP2, D-5), which
/// encodes each splash's cliff rule and other-level target strike; a scratch build that leaves
/// them unhashed and keeps schema 36 reproduces `10_589_561_826_036_639_628`.
/// Re-recorded for checksum schema 38 (plan `2026-11-23-strike-delays` WP1, D-6), which encodes
/// each weapon's first-strike delay; a scratch build that leaves it unhashed and keeps schema 37
/// reproduces `18_404_512_489_137_112_834`.
/// Re-recorded for checksum schema 39 (plan `2026-11-23-harvest-handoff` WP1, D-3), which encodes
/// each resource node's release tick; a scratch build that leaves them unhashed and keeps schema
/// 38 reproduces `5_609_708_170_486_988_781`.
/// Re-recorded for checksum schema 40 (plan `2026-11-23-turret-wind-up` WP1, D-9), which encodes
/// each weapon's movement rule and whether it fires outside an attack order; a scratch build that
/// leaves them unhashed and keeps schema 39 reproduces `8_582_058_566_732_369_859`.
/// Re-recorded for checksum schema 41 (plan `2026-11-23-vision-and-detection` WP4, D-7), which
/// encodes each entity's attack-reveal counters and each weapon's attack visibility; a scratch
/// build that leaves them unhashed and keeps schema 40 reproduces `5_438_070_395_987_993_470`.
/// Re-recorded for checksum schema 43 (plan `2026-11-24-weapon-validation` WP1, D-7), which
/// encodes each entity's teleport count, each projectile's target teleport count and each
/// weapon's missile validation; a scratch build that leaves them unhashed and keeps schema 41
/// reproduces `1_550_645_596_559_574_539`.
/// Re-recorded for checksum schema 44 (plan `2026-11-24-hidden-harvesters` WP2, D-3, on its merge
/// with `main` `7dc356fc`), which encodes each unit task's housing structure; a build that leaves
/// it unhashed and keeps schema 43 reproduces `17_697_741_365_715_682_877`.
/// Re-recorded for checksum schema 45 (plan `2026-11-24-fire-rules` WP1, D-8, on its merge with
/// `main` `d92e40bb`), which encodes each weapon's two fire rules and each entity's own weapon
/// target; a scratch build that leaves them unhashed and keeps schema 44 reproduces
/// `8_410_876_910_713_629_694`. No turret moves in the sandbox, so the plan's other rules change
/// nothing here.
/// Re-recorded for checksum schema 46 (plan `2026-11-20-contact-solver` WP6, on its merge with
/// `main` `8a15bff9`), which encodes nothing new and marks the solver becoming the default
/// pipeline; the sandbox is checked before its first tick, so only the encoded schema number moves
/// it. A copy of the merged tree at schema 45 with the pipeline at Legacy reproduces
/// `6_724_706_104_475_870_814` on all four builds.
/// Re-recorded for checksum schema 47, provisional (plan `2026-11-24-weapon-validation` WP7,
/// Amendment 2, on its merge with `main` `a59368a3`), which encodes each unit's last seen point of
/// its attack order's target; a copy of the merged tree that leaves it unhashed and keeps schema
/// 46 reproduces `9_879_951_760_932_463_822` on all four builds.
/// Re-recorded for checksum schema 48, provisional (plan `2026-11-25-rallies` WP1), which encodes
/// each entity's rally as its routes; a copy of the WP1 tree that encodes slot 0's first waypoint
/// as the old rally and keeps schema 47 reproduces `16_195_585_963_966_674_183` on all four
/// builds.
/// Re-recorded for checksum schema 49, provisional (plan `2026-11-26-turret-tracking-weapon` WP3
/// and Amendment 1), which encodes whether each weapon's turret tracks any enemy and the world's
/// table of the enemies tracking turrets follow; a copy of the final tree that leaves both
/// unhashed and keeps schema 48 reproduces `601_552_017_353_564_848` on all four builds.
/// Re-recorded for checksum schema 50, provisional (plan `2026-11-26-follow-order` WP1), which
/// encodes each unit's follow rest and the follow order; a copy of the WP1 tree that leaves the
/// rest unhashed and keeps schema 49 reproduces `2_504_113_823_383_333_194` on all four builds.
/// Re-recorded for plan 2026-11-27-launch-and-spell-visibility (checksum schema 50 -> 53): each
/// weapon encodes its launch visibility; with the field left out at schema 50 a copy of the final
/// tree reproduces `13_849_945_286_125_516_044` on all four builds. Behaviour: none. (53 is
/// provisional, the next free at merge: 51 and 52 are reserved for the Gated movement plan.)
/// Re-recorded for plan 2026-11-27-weapon-delivery (checksum schema 53 -> 56): each weapon
/// encodes its missile movers and each projectile its mover, phase and path flown; with those
/// left out at schema 53 a copy of the final tree reproduces `1_324_710_836_022_737_298` on all
/// four builds. Behaviour: none. (56 is provisional, the next free at merge: 54 and 55 are
/// reserved for the Gated movement plan.)
/// Re-recorded for plan 2026-11-28-carrier-interceptors (checksum schema 56 -> 57): each entity
/// encodes its hangar and hangar link, each weapon its magazine launch; with those left out at
/// schema 56 a copy of the final tree reproduces `6_457_533_297_407_649_319` on all four builds.
/// Behaviour: none (no hangar unit appears).
/// Re-recorded for plan 2026-11-28-missile-movers-b52 (checksum schema 57 -> 60): each missile
/// phase's end is encoded as `MissilePhase::ends` with a variant tag; with the schema at 57 a copy
/// of the final tree reproduces `10_676_883_327_660_124_161` on all four builds. Behaviour: none
/// (no weapon of the plan fires). (60 is provisional, the next free at merge: 58 and 59 are
/// reserved for the Gated movement plan.)
/// Re-recorded for plan 2026-11-28-broodlings (checksum schema 60 -> 61): each entity encodes its
/// strike magazine and timed life, each weapon its impact spawn; with those left out at schema 60
/// a copy of the final tree reproduces `14_163_679_094_600_060_237` on all four builds.
/// Behaviour: none (no Brood Lord analogue appears). (61 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-01-death-spawns-and-hangar-commands WPA1 (checksum schema 61 ->
/// 62): the world encodes its pending death spawns; with the section left out at schema 61 a copy
/// of the WPA1 tree reproduces `15_139_787_397_984_595_262` on all four builds. Behaviour: none
/// (no Swarm structure appears). (62 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-01-death-spawns-and-hangar-commands WPB1 (checksum schema 62 ->
/// 63): each hangar encodes its auto-build switch; with the field left out at schema 62 a copy of
/// the WPB1 tree reproduces `2_323_604_560_490_998_891` on all four builds. Behaviour: none (no
/// hangar command is given). (63 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-03-movement-work-on-solver WP-T1 (checksum schema 63 -> 64): the
/// `LoadUnit` order encodes its tag and passenger; with its arm left unencoded at schema 63 a copy
/// of the WP-T1 tree reproduces `7_726_200_156_173_230_158` on all four builds. Behaviour: none (no
/// transport is told to pick a unit up). (64 is the next free at merge.)
/// Re-recorded for plan 2026-11-27-missile-throws-and-escorts WP1 (checksum schema 64 -> 65, on
/// merging `main`'s 64): each missile phase encodes its throw and turn rate, each projectile its
/// frame, heading and throw draw; with those left out at schema 64 a copy of the merged tree
/// reproduces `5_660_790_611_332_926_540` on all four builds. Behaviour: none (no throw row appears in the
/// sandbox). (65 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-02-diagonal-cliff-walkability WP2 (checksum schema 65 -> 66): the
/// checksum encodes the map's diagonal cuts (none on this flat map); with the section left out at
/// schema 65 a copy of the WP2 tree reproduces `2_003_385_666_676_532_727` on all four builds.
/// Behaviour: none (Lemma L-2). (66 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-03-movement-work-on-solver WP-I1 (checksum schema 66 -> 67, on
/// merging `main`'s 66): each unit's strafe exit and each weapon's strafe are encoded; with both
/// left out at schema 66 a copy of the merged WP-I1 tree reproduces `6_997_287_039_720_618_011` on
/// all four builds. Behaviour: none (no hangar unit appears in the sandbox). (67 is provisional,
/// the next free at merge.)
/// Re-recorded for plan 2026-11-05-sc2-deviation-fixes `WP8c` (checksum schema 67 -> 68): the splash
/// shape gains the arc's tag; with the schema left at 67 a copy of the `WP8c` tree reproduces
/// `17_655_688_719_100_597_720` on all four builds. Behaviour: none (no arc is authored yet). (68 is
/// provisional, the next free at merge.)
/// Re-recorded for plan 2026-11-05-sc2-deviation-fixes `WP8d` (checksum schema 68 -> 69): each
/// weapon's bounce chain and each missile's chain are encoded; with both left out at schema 68 a
/// copy of the `WP8d` tree reproduces `7_512_840_770_502_345_976` on all four builds. Behaviour: none
/// (no chain is authored yet). (69 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-11-28-unified-crowd-horizon WP9 / Amendment 6 (checksum schema
/// 68 -> 69, on merging `main`'s 68): each unit encodes `MovementMemory::side_pref` (`i16`,
/// initially `0` at tick 0) after `side_left`; tick-0 spawn placement is unchanged.
/// Re-recorded for plan 2026-11-28-unified-crowd-horizon Amendment 7 `WP13` (merge of `main`
/// `f7394bb2`; checksum schema 69 -> 70, `side_pref` numbered 70 after `main`'s `WP8d` 69): with the
/// schema left at 69 and `main`'s bounce chains unhashed, the merged tree reproduces
/// `14_080_881_444_822_235_362` (native debug). Behaviour: none.
/// Re-recorded for plan 2026-11-28-unified-crowd-horizon Amendment 7 `WP14` (schema 70 gains
/// `MovementMemory::left_target`, an option tag per unit): with it unhashed the tree reproduces
/// `3_473_756_760_037_533_059`. Behaviour: none at tick 0.
/// Re-recorded for plan 2026-12-02-creep WP2 (checksum schema 70 -> 71, on merging `main`'s
/// Horizon schema 70): the world's creep section is encoded; with it left out at schema 70 the
/// merged tree reproduces `1_467_594_746_845_474_088` (Linux debug). Behaviour: none (no shipped
/// row names a creep source). (71 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-03-slowing-and-no-deceleration WP1 (checksum schema 71 -> 72):
/// each entity's own motion and each weapon's `NoDeceleration` are encoded; with both unhashed at
/// schema 71 the tree reproduces `5_760_841_943_033_461_472` (native debug and release, wasm32-wasip1
/// debug and release). Behaviour: none. (72 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-02-creep WP6 (checksum schema 72 -> 73): each entity's creep
/// generation switch is encoded; with it unhashed at schema 72 the tree reproduces
/// `7_361_911_636_887_098_967` (native debug and release, wasm32-wasip1 debug and release).
/// Behaviour: none. (73 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-02-diagonal-cliff-walkability Amendment 3 `WP4b` (checksum schema
/// 73 -> 74; Amendment 4, A4.6): the map's convex bevels and the capped clearance field are
/// encoded; in the latent form at schema 73 the tree reproduces `8_268_859_528_980_207_438`.
/// Behaviour: none. (74 is provisional, the next free at merge.)
/// Re-recorded for plan 2026-12-02-morphs-larva-warpin-power WP1 (checksum schema 75 -> 76): each
/// entity's unit morph is encoded; with it unhashed at schema 75 the tree reproduces
/// `13_210_360_871_475_820_910` (native debug and release, wasm32-wasip1 debug and release).
/// Behaviour: none.
/// Re-recorded for plan 2026-12-02-morphs-larva-warpin-power WP6 (checksum schema 76 -> 77): each
/// entity's warp-in, warp charge and automatic-morph switch are encoded; with them unhashed at
/// schema 76 the tree reproduces `14_940_691_786_893_715_989` (native debug and release).
/// Behaviour: none.
/// Re-pinned for checksum schema 78 (plans `2026-12-02-morphs-larva-warpin-power` WP7 and
/// `2026-12-05-half-unit-supply` WP1, 77 -> 78): the larva state is hashed and supply is encoded
/// in half units; behaviour unchanged (with both switched off at schema 77 the tree reproduces
/// `main` `83d540bc`'s `5_914_798_419_035_761_667`).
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
/// Re-pinned for checksum schema 102 (plan `2026-12-20-cleanroom-movement` WP-C10, 101 -> 102): the state
/// only the deleted movement code wrote is no longer hashed; behaviour unchanged.
/// Re-pinned for checksum schema 103 (102 -> 103): how long an idle unit has been giving way is
/// hashed, and idle friends step aside for a moving one.
/// Re-pinned for checksum schema 104 (103 -> 104): an idle unit that gave way remembers where it
/// stood, steps sideways and walks back there.
/// Re-pinned for checksum schema 105 (104 -> 105): how far a unit has come on its `Move` is hashed.
/// Re-pinned for checksum schema 106 (105 -> 106): the point a unit arrived at is hashed in place
/// of a flag, and a crowd comes to rest once.
/// Re-pinned for checksum schema 107 (106 -> 107): whether a carrier waits for its passengers is
/// hashed; behaviour unchanged.
/// Re-pinned for checksum schema 108 (107 -> 108): whether a travel goal's spot is final is hashed,
/// and a group sent from afar onto resting friends takes free places at their edge.
/// Re-pinned for checksum schema 109 (108 -> 109): the production a producer has earned and not
/// counted is hashed; behaviour unchanged.
/// Re-pinned for checksum schema 110 (109 -> 110): the structure a module serves is hashed;
/// behaviour unchanged.
const DEFAULT_SANDBOX_CHECKSUM: u64 = 10_286_268_843_942_831_473;

fn shipped_catalog_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog")
}

#[test]
fn sandbox_on_a_map_too_small_for_its_scene_is_an_error() -> Result<(), Box<dyn Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let result = default_battle_sandbox_on(map);
    assert!(
        matches!(result, Err(SandboxError::Spawn { .. })),
        "a scene whose entities lie outside a 32x32 map must fail, got {:?}",
        result.map(|world| world.entities.len())
    );
    Ok(())
}

#[test]
fn default_sandbox_spawns_both_armies_and_bases_whole() -> Result<(), Box<dyn Error>> {
    let world = default_battle_sandbox()?;
    let count = |owner: PlayerId, structure: bool| {
        world
            .entities
            .values()
            .filter(|e| e.owner == owner)
            .filter(|e| {
                world
                    .catalog
                    .get(e.unit_type_id)
                    .is_ok_and(|a| matches!(a.shape, ShapeKind::BuildingDome { .. }) == structure)
            })
            .count()
    };
    assert_eq!(
        count(PlayerId(0), false),
        12,
        "ten ranged and two armoured units"
    );
    assert_eq!(
        count(PlayerId(1), false),
        10,
        "eight melee and two turreted units"
    );
    assert_eq!(
        count(PlayerId(0), true),
        3,
        "command, supply and production"
    );
    assert_eq!(
        count(PlayerId(1), true),
        3,
        "command, supply and production"
    );
    assert_eq!(world.last_checksum(), world.compute_checksum());
    assert_eq!(world.last_checksum(), DEFAULT_SANDBOX_CHECKSUM);
    Ok(())
}

#[test]
fn embedded_catalogs_are_the_shipped_files() -> Result<(), Box<dyn Error>> {
    let embedded = sim_fixtures::shipped_catalogs();
    let on_disk = RuntimeCatalogs::load_from_directory(shipped_catalog_dir())?;
    let slugs = |catalogs: &RuntimeCatalogs| {
        catalogs
            .units
            .archetypes()
            .map(|a| (a.unit_type_id, a.slug.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(slugs(&embedded), slugs(&on_disk));
    assert_eq!(
        embedded.units.movement_rules(),
        on_disk.units.movement_rules()
    );
    assert_eq!(
        embedded.units.placement_rules(),
        on_disk.units.placement_rules()
    );
    assert_eq!(embedded.units.creep_rules(), on_disk.units.creep_rules());
    assert_eq!(embedded.units.spells(), on_disk.units.spells());
    assert_eq!(
        embedded
            .upgrades
            .upgrades()
            .map(|u| u.upgrade_id)
            .collect::<Vec<_>>(),
        on_disk
            .upgrades
            .upgrades()
            .map(|u| u.upgrade_id)
            .collect::<Vec<_>>()
    );
    let loadouts = sim_core::scenario::StartLoadoutCatalog::load(
        shipped_catalog_dir().join("start_loadouts.ron"),
    )?;
    assert_eq!(sim_fixtures::shipped_loadouts(), loadouts);
    Ok(())
}
