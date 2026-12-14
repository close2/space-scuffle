# Evidence: cast facing (plan `2026-12-14-cast-facing`)

This file records what was read and measured for plan
[`2026-12-14-cast-facing`](../plans/2026-12-14-cast-facing.md) (B-367; B-371 found by WP0).
Scratch material, never committed, is in `~/scratch/facing-build/` (the plan's §17 names
`~/scratch/cast-facing-build/`; the build round's brief named this folder): the census test `census_test.rs` and
its output `census.tsv`, the counter patch `counter.patch`, its run script `counter.sh`, log `counter-run.log` and
event log `counter-events.log`, and the identity probe `sf1.sh` with its log `sf1.log`.

**Trees.** Base: `e9104087`, branch `facing-build` before WP1: `morph-build` `2c998e63` (schema 92; the plan's §11
base, since `morph-build` has not landed) plus `plan-facing` `c40cc33d` plus `origin/main` `8da6ac85` (already
contained). Round A builds WP0–WP2 on it: WP1 `3657c2e0`, WP2 `0f2696ce`.

## 1. WP0: records, verify items and counters

### 1.1 Records

- **B-367** points at this plan in `DESIGN.md` §4 (open until WP5).
- **B-371** registered (V-6, below): the teleports are outside the gate.

### 1.2 Verify items (§2.3)

| # | Finding | Holds |
|---|---|---|
| V-1 | Every start of a cast of the gated kinds runs through `try_cast_as` (`world/abilities.rs`). Its callers: `try_execute_ability_prevalidated` and `try_switch_prevalidated` (`world/abilities.rs`, `world/mode_switch.rs`), reached from (a) the command phase's cast at once (`world/commands.rs` `order_effect_cast`, after `casts_at_once`), (b) the movement phase's cast loop (`advance_checked_movement`), fed by `start_cast` (from the walking `CastAbility` arm once `cast_approach_goal` finds the target in range, and from `switch_motion`) and by `anchored_front_cast`, (c) `execute_switch_now` (`world/mode_switch.rs`: unzoned switches only; a zoned switch takes the order path and reaches `switch_motion`), (d) the immobile caster's direct cast (`order_effect_cast`, `is_immobile_caster`), (e) the automatic casts of upkeep (`world/upkeep.rs`, `usage.automatic`: `ToggleMode` switches with no target) and the autocast leave (`world/auto_leave.rs`, a leave switch with no point). (d) is reached only by an immobile caster; the census (§1.3) finds no immobile caster of a gated ability (only the Creep Tumor analogue's and the Nydus Network analogue's `PlaceStructure` casts, which the plan does not gate, F-F1). (e) casts nothing with a target. The re-executable re-cast (`world/channels.rs` `re_execute`) issues a `CastAbility` order, which reaches (b). So (a) and (b) are the only places the gate needs, as §2.3 says | yes |
| V-2 | `MotionProposal::commit` (`movement/locomotion.rs`) sets `hull_turn_budget = turn_rate` only when the committed position differs from the actor's, then calls `turn_hull_towards(proposal.heading)`, also for a zero velocity; the anchored branch of `walking_goal` commits its stand through the same `commit_motion`. `reset_hull_turn_budgets` runs immediately before `advance_checked_movement` (`world.rs` `step_into`), after the command phase, so the budget a caster's prepare reads is the one its commit spends. The helper's unit tests and P-1, P-4 to P-6 pin it | yes |
| V-3 | The gate predicts with `cast_facing::commit_budget` (`turn_rate` when the proposal's position moves, else the remaining `hull_turn_budget`) and `SimAngle::rotate_towards`, the same function `turn_hull_towards` applies. A halting caster that faces after its turn has that turn applied by `turn_hull_towards` just before the attempt (`PreparedCast::turn`), with the same budget. P-1 (halting), P-4 (a zoned switch), P-5 (anchored) and P-6 (gliding) assert, every tick, `heading after = heading before.rotate_towards(bearing, rate)`. One case is not exact by construction and is recorded: a holder that coasts (`stands_anchored` false) turns at the moving rate if its coast moves it, while the anchored gate predicts with the stationary budget; it can only start such a cast a tick late, never early | yes (note) |
| V-4 | The census (§1.3): every caster of a gated ability turns at 55.99° or 84° a tick in every stance that offers it | yes; S-F2 does not fire |
| V-5 | No caster of a gated ability is `turn_before_move` (census column) | yes |
| V-6 | The census against §1's data list: eight targeted effect casts (Graviton Beam, Psionic Storm, Inject Larva, Fungal Growth, Neural Parasite, Microbial Shroud, Abduct, Blinding Cloud) and one zoned switch (Defender Mode), plus the Coven twins of the Queen, Infestor and Viper analogues (`vampire_matriarch`, `necro_acolyte`, `spectral_lasher`). **Blink and Shadow Stride are not targeted casts**: they are `BlinkTeleport` effects, which `AbilitySpec::is_targeted_cast` excludes, which the command phase casts at once, and on which D-1's validation refuses a non-zero arc. For Blink (`Arc 360`) this changes nothing. For Shadow Stride, whose 5.0.14 row sets no `Arc` (A3), §2.2 rule 2 under U-58 would turn the Dark Templar analogue before it strides, and D-2 does not. Registered as **B-371**; it bears only on WP3, which must not author `facing_arc_deg: 360.0` on Blink (refused) and cannot gate Shadow Stride without an amendment (stop rule S-F8 before WP3) | contradiction recorded (B-371) |
| V-7 | The `PlaceStructure` casts are Spawn Creep Tumor (`hive_matron`, `vampire_matriarch`, `moss_seedpod_dome`, `grave_cairn`) and Summon Nydus Worm (`subterranean_network_dome`, `shadow_tunnel`): their rows cite `QueenBuild`/`CreepTumorBuild` and `BuildNydusCanal`, `CAbilBuild` abilities (A8) | yes |
| V-8 | The counters (§1.4) | §1.4 |

### 1.3 The census (V-4 to V-7)

A scratch integration test (`census_test.rs`, never committed) loaded the shipped catalog with the Coven derivation
and listed, for each ability of a gated kind and each stance that offers it (`stance_admits_ability`), the stance's
hull rates and `turn_before_move`.

| Row (analogue) | Ability | Kind | Stances | Moving / stationary rate (°/tick) | `turn_before_move` | 5.0.14 `Arc` (§2.1) |
|---|---|---|---|---|---|---|
| `flying_saucer` (Phoenix) | Graviton Beam | effect | default | 84 / 84 | no | default (A7) |
| `sky_bastion` (Liberator) | Defender Mode | zoned switch | default (enter); `defender_mode` (leave, no point) | 84 / 84 | no | 0 (A4) |
| `warp_strider` (Stalker) | Blink | teleport | default | 55.99 / 55.99 | no | 360 (A2) |
| `cerebral_elder` (High Templar) | Psionic Storm | effect | default | 55.99 / 55.99 | no | default |
| `shadow_visitor` (Dark Templar) | Shadow Stride | teleport | default | 55.99 / 55.99 | no | default (A3); B-371 |
| `hive_matron` (Queen), `vampire_matriarch` | Inject Larva | effect | default | 55.99 / 55.99 | no | default |
| `hive_matron`, `vampire_matriarch` | Spawn Creep Tumor | place | default | 55.99 / 55.99 | no | none (`CAbilBuild`) |
| `mycelium_shaman` (Infestor), `necro_acolyte` | Fungal Growth, Microbial Shroud | effect | default | 55.99 / 55.99 | no | default |
| `mycelium_shaman`, `necro_acolyte` | Neural Parasite | effect | default, `burrowed` | 55.99 / 55.99 | no | default |
| `tongue_chameleon` (Viper), `spectral_lasher` | Abduct, Blinding Cloud | effect | default | 55.99 / 55.99 | no | default |
| `moss_seedpod_dome`, `grave_cairn` (Creep Tumor) | Spawn Creep Tumor | place | default, `burrowed` | 0 / 0 (immobile) | no | none |
| `subterranean_network_dome`, `shadow_tunnel` (Nydus Network) | Summon Nydus Worm | place | default | 0 / 0 (immobile) | no | none |

### 1.4 The counters (V-8, §8)

A scratch patch on the base tree (`counter.patch`, one hook in `world/abilities.rs` `try_cast_as` after admission,
never committed; run in a separate scratch worktree of `e9104087`) appended one line per admitted cast of an effect
tree aimed at a point or a unit, a zoned switch, a teleport or a placed structure: test thread, row, ability, kind,
tick, the caster's heading's deviation from the bearing to its target (binary units) and the turn ticks at the
caster's stationary rate. It ran, in release with `--no-fail-fast`, over every test of `sim_core` and
`sim_fixtures`, the `client_diagnostics` library and `showcase_storyboard_tests`, and the whole throughput bench
(`cargo bench -p sim_core --bench throughput`). Every test passed (rc 0, 0, 0). Event (b) counts the gated casts
(effect trees and zoned switches) whose target bore off the heading, so outside the 5.0.14 half arc of 0 that every
gated catalog ability takes at WP3 (§1's data list); (c) sums their turn ticks.

| Where | (a) casts | (b) outside the arc | (c) turn ticks |
|---|---:|---:|---:|
| Throughput bench (thread `main`): Blinding Cloud 117, Fungal Growth 60, Psionic Storm 36, Inject Larva 24 | 291 | 237 | 330 |
| `horizon_guard_tests::no_battle_times_out_under_horizon_where_solver_resolves_it` (matrix battles under Horizon): Psionic Storm 47, Abduct 48, Fungal Growth 24, Blinding Cloud 22 | 144 | 141 | 141 |
| Matrix runner worker threads (unnamed; the matrix test's and `sim_fixtures`' scoped threads): Psionic Storm 7, Abduct 4, Fungal Growth 4, Blinding Cloud 3 | 20 | 18 | 18 |
| Behaviour tests (203 named test threads; scratch abilities included) | 530 | 101 | 177 |
| **All** | **985** | **497** | **666** |

Turn ticks per cast in (b): 1 tick 357, 2 ticks 76, 3 ticks 15, 4 ticks 12: never more than the 4 the plan predicts.
No cast event comes from `golden_replay_tests`, the scenario tests, the Horizon pins (`horizon_pocket_tests`,
`horizon_wp21_tests`, `horizon_wp23_tests`), the movement harness or the showcase storyboard. Every Defender Mode
switch of the shipped row (132, all in behaviour tests) already faced its point.

So: WP1 and WP2 predict no moved world (every shipped arc is `360`; S-F1). WP3 predicts moved matrix battles (those
with storms, fungals, abducts and blinding clouds), moved bench scenarios (not pinned) and moved behaviour tests;
the goldens and the Horizon pins are predicted unchanged by WP3, so the WP5 re-record should change no golden
checksum unless WP3's restatement shows otherwise.

## 2. WP1–WP2: S-F1

On the head `0f2696ce` (WP2; the working tree differed only by these records in `DESIGN.md`), `sf1.sh` ran, in
release with `--no-fail-fast`: every test of `sim_core` (its library with the `SMALL_BATTLE_27_CHECKSUM` pin and
every integration test, among them `golden_replay_tests`, `sc2_who_wins_matchup_matrix_tests`, `scenario_tests`,
`scenario_placement_properties`, `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`,
`horizon_guard_tests` and the new `cast_facing_tests`), every `sim_fixtures` test (`fixture_tests`,
`harness_tests`, `trace_tests`), `client_diagnostics`' library and `showcase_storyboard_tests`; then
`golden_replay_tests` again in debug and `sim_types`' tests. 189 test binaries, 3,395 tests passed, none failed
(rc 0 for all five runs). **Every golden checkpoint, pin, matrix battle and scenario is unchanged: S-F1 did not
fire.** With the gate disabled (scratch edit, reverted), P-1, P-4, P-5, P-6, P-8 and P-11 fail, so they measure
the gate; P-2 and P-3 pin that a facing or unrestricted cast is unchanged.

## 3. Amendment 1: teleports aimed at a point (B-371), S-F1

Built at the start of round B (`8ebbb035`). `AbilitySpec::is_point_teleport` (a `BlinkTeleport` with
`TargetPosition`) is read by the gate (`cast_facing_of`) and admitted by validation. The command phase casts a
teleport at once, as before, when its caster already faces the point; otherwise
`SimWorld::defers_unfaced_teleport` puts the cast order at the front of the caster's queue
(`Entity::issue_cast_at_front`, ahead of the orders it keeps), and the movement phase turns the caster through the
walking `CastAbility` arm or `anchored_front_cast`, teleports it once it faces and pops the order. The caster then
resumes its other orders, as after a teleport cast at once. While the order waits for its turn it waits like any
cast at the front: behind a weapon's wind-up and an active channel. This can only happen to a caster that has to
turn.

Blink and Shadow Stride carried `360` (latent), and so did every teleport literal in the tests. `sf1a1.sh` (the
round A probe on this tree, release, `--no-fail-fast`): 201 test binaries, 3,398 passed, 0 failed, rc 0 for all
five runs. **S-F1 did not fire.** The new tests `a_teleport_turns_to_its_point`,
`a_teleport_keeps_the_orders_behind_it` and `a_holding_teleporter_turns_in_place` fail with the teleport arm of the
gate disabled (scratch edit, reverted).

## 4. Round B: WP3–WP5

### 4.1 WP3: the arcs (`883eadb0`)

The eight targeted effect casts drop WP1's `360` and take the default `0` (Q0220 U-58), each with a comment citing
its source. Defender Mode authors `0` (`voidmulti` AbilData:630–633), Blink keeps `360` (`liberty` :3050–3063) and
Shadow Stride takes the default (Amendment 1). `the_shipped_arcs_are_the_5_0_14_arcs` pins the table of plan D-3
and the Coven twins' arcs, and checks that Blink is the only unrestricted ability in the shipped catalog. P-10 is
also asserted generically in `faction_derivation_tests` (every derived ability's arc equals its source's). The
shipped-row tests: P-1 (`the_shipped_storm_turns_then_casts`), P-4 (`defender_mode_faces_its_point`, now on the
shipped arc with no edit), P-5 (`the_shipped_parasite_turns_in_place`), P-6
(`the_shipped_graviton_beam_turns_to_its_target`) and `the_shipped_teleports_face_by_their_arcs`.

P-11 stays on its scratch ability. The shipped Graviton Beam's re-cast is always refused, because its target still
bears the lingering disable when the channel finishes (`graviton_beam_tests`
`p7_graviton_beam_does_not_re_execute_on_its_lingering_target`). So no shipped ability ever re-casts on a target.

### 4.2 Worlds that moved (§8, S-F4)

`wp3.sh` (the same suite, release, on `883eadb0`): every test of `sim_core` and `sim_fixtures` passed, among them
`golden_replay_tests` (release and debug), the `SMALL_BATTLE_27_CHECKSUM` pin, `sc2_who_wins_matchup_matrix_tests`,
`horizon_guard_tests`, the Horizon pins and the scenario tests. 3,402 passed and 2 failed. The 2 failures were
`client_diagnostics`' GPU test `shell_order_audit::gpu_tests::actual_loaded_scene_*`, whose child exited
non-zero. It passed when rerun alone on the same tree, and it passed in the Amendment 1 run. It is the
`shell_order_audit` flake that the orchestrator registers as B-373, and it is unrelated to this plan. **No golden
checkpoint, pin or recorded outcome moved**, as §1.4 predicted for the goldens and pins.

The whole matrix (`matchup_trace --all-battles`, 248 runs, its seeds of record and the jittered seeds) was played
on the WP3 code twice. The first run used the catalog of `8ebbb035` (every arc `360`) and the second the shipped
WP3 catalog (`--compare`). In both, expectations failed on 0 of the seeds of record and 0 over all seeds. Two
battles moved, both with the caster facing away when its cast came in range:

| Battle (claim holds on every seed) | Seed | Before: end tick, blue / red survivors | After | First difference (trace, `--battle`) |
|---|---|---|---|---|
| `37a_abduct_sieged_tank` | 3203386110 | 600, 1 / 4 | 600, 1 / 5 | tick 120, red health 514 → 522: the abduct lands after the Viper analogue's turn |
| | 11 | 600, 1 / 5 | 600, 1 / 4 | |
| | 33 | 600, 1 / 5 | 600, 1 / 4 | |
| `38a_fungal_turns_zerglings` | 11 | 216, 8 / 0 | 218, 8 / 0 | |
| | 33 | 211, 8 / 0 | 200, 9 / 0 | tick 88, red health 434.4 → 450.0: the fungal lands a tick later, after the Infestor analogue's turn |

Under Q0190 (a) both are restated as genuine 5.0.14 fixes (U-58's `Arc 0`). Neither claim changes: the abduct
still pulls the tank, and the fungal still turns the fight. No cast waited more than the turn ticks §8 predicted
(S-F4 did not fire: every behaviour test of a gated cast passes within its 4-tick bound). The throughput bench
scenarios are not pinned; their throughput floor and callgrind (S-F7) are checked by the package gate's
throughput job.

### 4.3 WP4: client check

On `883eadb0`, the `client` library's `battle_pipeline::commands` tests (56) and the integration tests
`battle_card_path_tests` (6), `battle_card_tests` (38), `battle_cast_tests` (6), `battle_context_order_tests`
(35) and `order_path_gpu_tests` (1, plus 1 child) all passed. No production change was needed.

### 4.4 WP5: the re-record

Nothing to re-record. No golden checkpoint, pin or recorded fixture outcome moved (§4.2), so the fixtures are
unchanged and the plan's one re-record is empty. B-367 and B-371 are closed with this evidence.

### 4.5 Determinism and S-F7

On `883eadb0` (the WP6 records were the only uncommitted change):

- **Determinism (P-13).** `golden_replay_tests` 5/5 and `cast_facing_tests` 16/16 on `wasm32-wasip1` (wasmtime,
  release). The suite of §4.2 covers debug and release. The four-build determinism jobs and the movement-order
  rotations run on CI.
- **Callgrind** (`64x64, 400`, B-348 WP3's driver; `~/scratch/facing-build/callgrind/`): base `morph-build`
  `2c998e63` 0 ticks 203,564,471 Ir, 300 ticks 26,168,697,081 Ir, **86,550,442 Ir per tick**; head 203,746,209
  and 26,172,068,247 Ir, **86,561,073 Ir per tick**: **+0.012 %**, inside S-F7's +2 % bar. Both checksums after
  300 ticks are `efffbb0574c8a944`. The scenario casts nothing, so its only cost is the gate's dispatch.
- **Throughput** (`cargo bench -p sim_core --bench throughput -- --floor 25`): every scenario meets 25 ticks/s.
  The slowest rows are `64x64, 6 creep sources` (34) and `showcase_canyon` (38); the run was unlocked on a shared
  machine.

**No stop rule fired in round B.**
