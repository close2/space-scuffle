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
