# Evidence: how a caster stops to cast, ability `NoDeceleration` and `AllowMovement` (B-283)

Plan: [`docs/plans/2026-12-07-ability-no-deceleration.md`](../plans/2026-12-07-ability-no-deceleration.md).
Measured on branch `b283-build` from `main` `74bbe140` (checksum schema 78, Horizon the shipped pipeline),
2026-12-07, on the shared VM. Scratch material lives under `~/scratch/b283-build/` (`bin-base/` and `bin-wp1/` tool
binaries, `base-matrix/`, `wp1-matrix/`, `base-harness/`, `wp1-harness/`, `wp0-base-trace.txt`,
`noflags-trace.txt`, `b283_base_trace.rs` the scratch trace test, `cg/` the callgrind runs; never committed).

## 1. WP0: base trace (S-2)

`b283_base_trace.rs`, a scratch test binary run on the base tree: a 64 × 64 flat map, seed `0xB283`, the Viper
analogue (`tongue_chameleon`, energy 200) at (8, 32) and an own holding `shock_golem` at (8 + d, 32); two ticks of
warm-up, then the cast ordered by player command (Abduct on the unit, Blinding Cloud on its point). Per tick it
records the position, the own motion (`Entity::own_velocity`, raw), the distance to the target, the step limit the
B-39 brake into the target's centre would give, and whether the cast order is still at the front. The digest is
FNV-1a over the raw position and own motion of every tick from the order to the cast, inclusive. Ticks are the
0-based index of the step after which the state holds.

| Ability | d | Cast tick | Own speed the tick before | Distance at the cast | Own motion on the cast tick | Digest |
|---|---:|---:|---:|---:|---|---|
| Abduct | 12 | 19 | 0.159936 | 10.560576 | (0, 0) | `0xa473184808946dc3` |
| Abduct | 16 | 44 | 0.165200 | 10.430576 | (0, 0) | `0x455077880f1b11cf` |
| Abduct | 24 | 92 | 0.165200 | 10.500977 | (0, 0) | `0x0536f5a7693742eb` |
| Blinding Cloud | 12 | 17 | 0.141120 | 10.871040 | (0, 0) | `0x5b8d88367d85fd61` |
| Blinding Cloud | 16 | 41 | 0.165200 | 10.926176 | (0, 0) | `0xb9e9386a4bca830a` |
| Blinding Cloud | 24 | 89 | 0.165200 | 10.996576 | (0, 0) | `0xbf48a4d6223da30e` |

- Every approach tick's own speed is `min(0.1652, previous + 0.009408)` (checked over every row by `awk`, tolerance
  1e-5): the brake never lowered a step before the range check passed.
- On the cast tick the caster stands: its position equals the tick before's and its own motion is zero.
- **S-2 does not fire.** Plan §3's reading holds: every shipped cast already halts at once. The values are pinned by
  P-10 (`ability_deceleration_tests::the_viper_analogue_casts_as_before`).
- For contrast, the rule of WP1 without the shipped flags (the same trace on the WP1 code before `units.ron` carried
  them, `noflags-trace.txt`): the approach brakes into the reach and the cast comes 5 to 9 ticks later (Abduct at 12:
  tick 26, arriving at 10.561597 with a last step of 0.006971, at rest by the glide law). This is the behaviour the
  flags turn off.
- Blinding Cloud's range (10 here, 11 in 5.0.14) is B-305, registered by plan `2026-11-10-spellcaster-mechanics`
  Amendment 10; this plan adds no row for it. The trace's Blinding Cloud rows are re-recorded by that plan's WP10a if
  it lands after this one.

### 1.1 Base of P-13

- Matrix, the seeds of record only (`matchup_trace --all-battles`, no `--seed`): 244 runs, 0 expectation failures;
  `base-matrix/matrix.csv` (md5 `636c24c49728d555d0626aae227a72ca`). It includes the caster battles
  `13_storm_vs_held_lings`, `36a_storm_turns_marines`, `37a_abduct_sieged_tank` and `38a_fungal_turns_zerglings`.
- Harness, `movement_harness --from 1 --count 1000`, all 14 families, original labelling: `base-harness/<family>.csv`.

No held-out set is played: every bar is byte identity (plan §7).

## 2. WP1: the flags and the rule

### 2.1 Tests

| Property | Test | Result |
|---|---|---|
| P-1 | `ability_deceleration_tests::no_deceleration_runs_to_its_reach_and_halts` | green |
| P-2, S-4 | `…::without_either_flag_a_caster_brakes_into_its_reach_and_casts_at_rest` (six distances and bearings) | green |
| P-3 | `…::allow_movement_casts_while_the_caster_still_glides` (from rest; on the move, backswing 0 and 5) | green |
| P-4 | `…::both_flags_behave_as_no_deceleration_alone` | green |
| P-5 | `…::an_instant_caster_is_unchanged_by_either_flag` | green |
| P-6, S-4 | `…::waiting_for_rest_keeps_the_order_and_pays_nothing` | green |
| P-7 | `catalog::validation::cast_stopping_flag_tests` (2) | green |
| P-8 | `runtime_catalog_tests::an_edited_cast_flag_changes_the_approach` | green |
| P-9 | `catalog_reference_values_tests::cast_stopping_flags_follow_starcraft` | green |
| P-10 | `ability_deceleration_tests::the_viper_analogue_casts_as_before` | green: all six base rows reproduce |
| P-11 | `world::casts::tests::the_braking_reach_is_the_reach_the_range_check_tests` | green |
| P-12 | every test of P-1 to P-6, rotations 0, 1 and 7 | green |

`spellcaster_pipeline_tests`, `abduct_tests`, `blinding_cloud_tests`, `psionic_storm_tests`, `fungal_growth_tests`,
`creep_tumor_tests`, `larva_tests`, `spells_and_abilities_tests` and `deceleration_attack_tests` run unchanged and
green.

P-12's worlds hold two casters and a holding bystander. Two casts of one tick run in the movement phase's visit
order, which the rotation probe changes, and the effects they start are numbered in that order; that is the base's
behaviour and not this plan's subject, so the second caster's point is a quarter further and the two casts never
share a tick.

### 2.2 P-13 and the stop rules

| Check | Result |
|---|---|
| `golden_replay_tests`, native debug and release | green, byte for byte |
| `golden_replay_tests`, `wasm32-wasip1` (wasmtime) debug and release | green |
| `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `determinism_lockstep_tests` | green |
| Matrix, seeds of record, 244 runs | `wp1-matrix/matrix.csv` byte-identical to the base (`cmp`) |
| Harness, seeds 1 to 1,000, 14 families | all 14 CSVs byte-identical to the base (`cmp`) |
| Throughput, 64x64, 400 row (callgrind, Ir at 300 measured ticks less at 0, over 300) | base 79.084 M, branch 79.071 M per tick: −0.015 % |

The throughput runs used a scratch copy of the benchmark (`cg/b283_cg.rs`, reading its one-row table from a file),
built in release on the base tree and on the branch, both counted in one session.

No stop rule fired: S-1 (no shipped world differs), S-2 (§1), S-3 (no shipped caster glides, and no gliding scratch caster
meets another unit), S-4 (P-2, P-6), S-5 (no cross-tick state: the waiting order is the queued order,
the glide is `own_velocity`), S-6 (four builds and three rotations agree), S-7 (−0.015 %).
