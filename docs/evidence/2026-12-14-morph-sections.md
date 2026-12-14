# Evidence: morph sections (plan `2026-12-14-morph-sections`)

This file records what was read and measured for plan
[`2026-12-14-morph-sections`](../plans/2026-12-14-morph-sections.md) (B-331, B-332, B-342; B-367, B-368).
Scratch material, never committed, is in `~/scratch/morph-build/`: the census script `census.py` and its output
`census.txt`, the counter patch `counter.patch`, its run script `counter.sh`, log `counter-run.log` and event log
`counter-events.log`.

**Trees.** Base: `8b4b61e5`, branch `morph-build` before WP1: `batch2-build` `59e44554` (batch 2's round A end,
schema 90; the plan's §11 base, since `batch2-build` has not landed) plus `plan-morph` `2105be99` plus
`origin/main` `b9aa96bc` (already contained). Round A builds WP0–WP2 on it.

## 1. WP0: records, verify items and counters

### 1.1 Records

- **B-367** (casts do not face their target first; out of scope) and **B-368** (`Facing` and `Abils` sections, kept)
  registered in `DESIGN.md` §4 as the plan's §14 and §15 state them.
- **B-331** restated: its `WaitUntilStopped 0` clause is marked fixed by the gaps plan's D-6, and the row names the
  Smart Servos `Collide` delta (C14) and points at this plan's D-1 and D-2.
- **B-332** restated: its `Arc 0` clause now points at B-367; the row points at D-3 and D-4.
- **B-342** points at D-1 for its `Collide` clause; WP1 narrows it.

### 1.2 Verify items (§2.3)

| # | Finding | Holds |
|---|---|---|
| V-1 | Both contact pipelines form pairs by `CollisionClass::touches` alone, never by movement layer: the legacy phase (`movement/collision.rs`, the pair search over `grid.for_each_near` with `b.entry.policy.class.touches(policy.class)`), the solver (`movement/solver.rs`, `b.policy.class.touches(class)`), and Horizon's contact pass (`solver/horizon_pass.rs`, `class.touches(b.policy.class)`; `solver/horizon_band.rs` reads `same_class` the same way). The layer enters only the terrain test of a pair (`bodies_touch`, `legacy_pair_touches`: an air body always touches across terrain; a ground body asks ground connectivity) and the step rules. So a ground-layer body with an air class is passed by ground bodies and touched by air bodies; the lifting Viking's air contacts are modelled (no S-M5) | yes |
| V-2 | No per-pair or per-unit memory keyed by collision class survives a tick: the pair lists are rebuilt each tick from the classes `MotionPolicy::resolve` reports; the per-unit memory `forget_layer_memory` clears is the route, its funnel and the velocity, which an anchored channelling unit does not use. `apply_mode_transition` and `leave_mode` still compare the authored classes at the channel's end and forget there, as before. Behaviour test P-3 (`viking_releases_ground_at_collide`) passes | yes |
| V-3 | `landing.rs`'s `placing` counted `channel − (remaining − 1)` before this tick's countdown. The new `world::switch_clock` gives `completed = channel − remaining` (read after the countdown by the movement phase), and `placing` reads `completed + 1`; the arithmetic is identical. The clock's unit test pins `completed` across the random extra and the collide tick; P-7 (`landing_glide_unchanged`) and the batch-2 test `smart_servos_viking` pin the glided ticks (10 to 31 unresearched, 1 to 18 researched) | yes |
| V-4 | The census (`census.py` over `units.ron` and `structures.ron`, table below) | yes |
| V-5 | `hold_mode_zones` runs inside `update_production_and_buffs` (upkeep, phase 2), which precedes `step_weapons_and_projectiles` **in the same tick** (`world.rs` `step_into`: production and buffs, then tasks, vision, acquisition, movement, collisions, weapons). So a search at tick t is read by tick t's own launches, not tick t + 1's as the plan's V-5 words it. This bears only on WP3 (round B): with the search in upkeep, a mark set at tick t admits a launch at t; whether 5.0.14's periodic effect precedes the weapon check of the same game loop is not stated by the data. Recorded for round B; it does not contradict §2.2's rules, which fix the period and duration, not the phase | read; see note |
| V-6 | `zone_admits` reads `within_distance(point, target.position, radius)` and `passes_filter` with an `EffectContext`; the effect engine's `gather_search` (`effects/eval.rs`) is a linear scan of the entities with the same two tests. A zone search can run the same scan (or the spatial grid) without a new query type | yes |
| V-7 | The counters of §8 over the pinned worlds: §1.4 | §1.4 |

### 1.3 The census (V-4)

Every mode of `units.ron` and `structures.ron` on the base, with the plan's §2.1 source for its `Collide` section.
Collide ticks are 5.0.14 Normal seconds × 17.857, rounded half up.

| Row | Mode | Channel in / out | 5.0.14 `Collide` | Class changes? | Authors |
|---|---|---|---|---|---|
| `nectar_worker` (Drone) | `burrowed` | 21 / 8 | 0.8332 s → 15 (C5) | ground → burrowed | `collide_ticks: 15` |
| `razor_mantis` (Zergling) | `burrowed` | 18 / 9 | 0.5556 s → 10 (C7) | ground → burrowed | `collide_ticks: 10` |
| `volatile_tick` (Baneling) | `burrowed` | 18 / 18 | 0.5556 s → 10 (C4) | ground → burrowed | `collide_ticks: 10` |
| `thorn_viper` (Hydralisk) | `burrowed` | 21 / 4 | 0.5556 s → 10 (C6) | ground → burrowed | `collide_ticks: 10` |
| `hive_matron` (Queen) | `burrowed` | 12 / 8 | 0.5556 s → 10 (C8) | ground → burrowed | `collide_ticks: 10` |
| `stag_behemoth` (Ultralisk) | `burrowed` | 20 / 22 | 0.9375 s → 17 (C9) | ground → burrowed | `collide_ticks: 17` |
| `rhino_beetle` (Roach) | `burrowed` | 10 / 8 | = `Stats` (C10) | ground → burrowed | nothing |
| `mortar_stag` (Ravager) | `burrowed` | 10 / 8 | = `Stats` (C10) | ground → burrowed | nothing |
| `mycelium_shaman` (Infestor) | `burrowed` | 9 / 16 | = `Stats` (C10) | ground → `burrow_mover` | nothing |
| `burrow_scorpion` (Lurker) | `burrowed` | 33 / 11 | = `Stats`, before and after Adaptive Talons (C11) | ground → burrowed | nothing |
| `vector_interceptor` (Viking) | `assault_mode` | 42 / 42 | entering: none (C3); leaving: 1.5 s → 27 (C2) | air ↔ ground | `leave_collide_ticks: 27` |
| `stealth_eye_orb` (Observer) | `surveillance` | 13 / 13 | = every section (C12) | no (air) | nothing |
| `sky_bastion` (Liberator) | `defender_mode` | 73 / 28 | — | no (air) | nothing |
| `railgun_crawler` (Siege Tank) | `siege_mode` | 72 / 63 | — | no (ground) | nothing |
| `colossus_mech` (Thor) | `high_impact` | 45 / 45 | — | no (ground) | nothing |
| `specter_android`, `cloak_gunship` | `cloaked` | 0 / 0 | — | no | nothing |
| `moss_seedpod_dome` (Creep Tumor, structure) | `burrowed` | 18 / 0 | 0.5556 s of 1 s | a footprint, not a body (§14) | nothing |

Every burrow-up has no `Collide` section (C13) and authors nothing (U-52). The six Coven twins of the Swarm burrow
rows (`faction_derivations.ron`, sources `nectar_worker`, `razor_mantis`, `volatile_tick`, `thorn_viper`,
`hive_matron`, `stag_behemoth`) copy the field with their rows; the Coven has no Viking or Liberator twin. The census
matches §2.1 and D-1's data table: no B-369 or B-370 was needed.

### 1.4 The counters (V-7, §8)

A scratch patch on the base tree (`counter.patch`, one hunk in `world/abilities.rs` `start_mode_switch`, never
committed; run in a separate scratch worktree) appended one line per timed `SwitchMode` channel start: test thread,
row, mode, direction and unit. It ran, in release, over every test of `sim_core` and `sim_fixtures`, the
`client_diagnostics` library and `showcase_storyboard_tests`, and then the whole throughput bench
(`cargo bench -p sim_core --bench throughput`), with `--no-fail-fast`. One base test failed, as it does on
`batch2-build` `59e44554` without the patch: `catalog_reference_values_tests::burrowed_stances_follow_starcraft`
still expects the Infestor analogue's burrowed stance to keep no ability, which batch 2's WP3 (Neural Parasite
from burrow) changed; it is batch 2's to restate and does not touch this plan.

| Event (§8) | Starts | Where |
|---|---:|---|
| (a) a burrow-down of a row with a `Collide` section, or of its Coven twin | 1,339 | 25 behaviour tests in 9 files (`mechanic_gaps_tests`, `ability_mode_slop_gaps_tests`, `stance_orders_tests`, `range_upgrade_tests`, `effect_snapshot_tests`, `runtime_catalog_tests`, `burrow_research_tests`, `published_actions_tests`, `world::snapshot` unit tests) |
| (b) a lift-off of the Viking analogue | 47 | the same behaviour tests |
| (c) a Defender Mode channel | 126 | the same behaviour tests |

**No pinned world has any of the three.** The goldens, the matrix, the scenarios (`scenario_tests`,
`scenario_placement_properties`), the Horizon pins, the movement harness, `fixture_tests`, the showcase storyboard
and every bench scenario start only Siege Mode, the Lurker analogue's burrow and the Thor analogue's switch (whose
`Collide` equals `Stats` or which change no class). So WP1–WP2 predict no moved world (§8), and WP3 predicts
checksums changed by the schema only.

## 2. WP1–WP2: S-M1

On the head `5f5b1cd6` (WP2), in release with `--no-fail-fast`: the `sim_core` library (795 tests, including the
`SMALL_BATTLE_27_CHECKSUM` pin), `golden_replay_tests`, `sc2_who_wins_matchup_matrix_tests`, `scenario_tests`,
`scenario_placement_properties`, `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, every
`sim_fixtures` test (`fixture_tests`, `harness_tests`, `trace_tests`), and `client_diagnostics`' library and
`showcase_storyboard_tests`; and `golden_replay_tests` again in debug. **All pass: every golden checkpoint, pin,
matrix battle and scenario is unchanged at schema 90. S-M1 did not fire.** (`catalog_reference_values_tests`
keeps its base failure above.) The new tests, P-1 to P-7 and P-12, pass; with the `Collide` branch disabled
(scratch edit, reverted) P-1, P-2, P-3 and P-6 fail, so they measure the change.

## 3. Round B: WP3–WP5

**Tree.** `813e8357`: `morph-build` round A (`9dfb0468`) with `batch2-build` `8850f48a` (batch 2 final, schema 91)
merged; `origin/main` `8da6ac85` already contained. On it, before WP3: `catalog_reference_values_tests` 80/80 (the
round A base failure is gone with batch 2's restatement), `golden_replay_tests` 5/5 in debug, release and
`wasm32-wasip1` (wasmtime), and the charter 24/24. The goldens and pins are batch 2's (round A added none).

### 3.1 The V-5 note, applied

`hold_mode_zones` runs in upkeep, before the same tick's weapons, so a search at tick t is read by tick t's launches
(§1.2 V-5). WP3 keeps that order: a mark set by a search admits its target from that tick, for `mark_ticks` (6)
ticks, t to t + 5. A unit that leaves the circle stays a target for 3 to 6 ticks after it leaves (the last search
that found it was 0 to 3 ticks before), and one that enters is a target from the next search, 1 to 4 ticks later.

**Countdowns.** The zone's search clock is set with the point when the entering channel starts and counts down in
upkeep, as the channel's own countdown does. A zoned switch given by command whose point is already in reach commits
after that tick's upkeep (measured: its 73-tick channel settles on the 74th step from the command's), so its
channel's first countdown, and the zone's, run on the next tick. Both clocks start together, so the first search falls on the channel's countdown `delay + period` = 75, two
countdowns after a 73-tick channel settles (P-8 counts countdowns, not steps).

**Lost and broken zones (D-4).** A unit that is dead or hidden (carried) loses its zone at once and starts no
channel, as before. The plan's sentence that a zone broken in the entering channel "also waits 2 ticks" concerns the
same causes (only hiding or death break a zone in that channel) and a delay whose only effect would be to clear the
point two ticks later on a unit that starts no channel; the build ends it at once, which D-4's sentence on units that
die, are carried or hide in the delay also states.

### 3.2 WP3: the trace-identity probe at schema 91 (S-M2)

`91ed8107`: D-3 and D-4 built, `Entity::zone_marks` listed `unhashed`, schema 91. Native release
(`~/scratch/morph-build/wp3-probe.log`): `golden_replay_tests` 5/5, `determinism_lockstep_tests` 3/3,
`sc2_who_wins_matchup_matrix_tests` 4/4, `scenario_tests` 29/29, `horizon_wp21_tests` 5/5, `horizon_wp23_tests`
2/2, `horizon_pocket_tests` 2/2, the library's `battle_27_in_small_switches_as_before` pin, and `sim_fixtures`'
`fixture_tests` 3/3 (the default sandbox pin). **Every golden checkpoint and pin is identical: S-M2 did not fire.**
That matches the counter of §1.4, which finds no Defender Mode channel (event (c)) in any pinned world; WP3 changes no
event of it, so the counter is not run again. `12b1f075` then encodes the field at schema **92**.

### 3.3 WP5: the one re-record

On `12b1f075` (native release, `~/scratch/morph-build/rerecord-*.log`): the three goldens (`golden_replay` 20
checkpoints, `_coven` 12, `_orders` 60) and the 16 checksum pins (15 values: `horizon_wp21_tests` 8,
`horizon_wp23_tests` 5, one of which equals a `wp21` value, `horizon_pocket_tests` 1, `target_acquisition`'s small
battle 27, `fixture_tests`' default sandbox) re-recorded at schema 92. **No world moved beyond the schema:** the
probe of §3.2 showed every one identical at 91, so no restatement with a trace is needed (Q0190 (a)). The matrix,
the scenarios and the showcase worlds have no defending Liberator and are unchanged.

### 3.4 WP4, determinism and S-M8

On `0062e38d` (WP5):

- **WP4 (client).** `client` library `zone_rings` 1/1 and the stance tests 37/37, `battle_mode_tests` 22/22,
  `stance_gpu_tests` 2/2 (2 ignored by design) on the physical GPU through `gpu_run.rs`. No production change
  (S-M9 did not fire).
- **Determinism (P-13).** `golden_replay_tests` 5/5 in debug, release and `wasm32-wasip1`; `morph_sections_tests`
  10/10 (P-1, P-3, P-8, P-10 included) and `defender_zone_tests` 11/11 on `wasm32-wasip1`, the latter with the
  movement-order rotations 0, 1 and 7 where it runs them. The four-build determinism jobs run on CI.
- **Callgrind** (`64x64, 400`, B-348 WP3's driver; `~/scratch/morph-build/callgrind/`): base `batch2-build`
  `8850f48a` 0 ticks 202,474,598 Ir, 300 ticks 25,916,343,890 Ir, **85,712,898 Ir per tick** (checksum after 300
  ticks `81ca9210a23c4020`, schema 91); head 203,522,783 and 26,168,715,775 Ir, **86,550,643 Ir per tick**
  (`efffbb0574c8a944`, schema 92): **+0.98 %**, inside S-M8's +2 % bar. The scenario has no channelling unit and no
  zone, so round B adds one ordered scan for zoned units per tick and round A one integer test per body.
- **Throughput** (`cargo bench -p sim_core --bench throughput -- --floor 25`): every scenario meets 25 ticks/s; the
  slowest rows are `showcase_canyon` (43) and `64x64, 6 creep sources` (44).

**S-M8 did not fire. No stop rule fired in round B.**
