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
