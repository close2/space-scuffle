# Evidence: Deleting the Latent `Gated` Pipeline (WP-G0, Q0150 (a))

Package WP-G0 of plan [`2026-12-03-movement-work-on-solver`](../plans/2026-12-03-movement-work-on-solver.md)
(Amendment 2, item 3), under owner answer [Q0150](../questions/closed/0150-remove-latent-gated-pipeline.md) (a).
Branch `gated-delete-g0`, cut from `main` `e20a8b30` (checksum schema 66). Scratch material (the clean tree exports,
the measurement binaries, the worlds and the callgrind outputs) is under `~/scratch/gated-delete-g0/` and is never
committed.

## 1. What was deleted

About 3,700 lines, nearly all deletions (`git diff --diff-algorithm=patience --numstat` against `e20a8b30`).

| Where | What | Lines |
|---|---|---|
| `movement/solver.rs`, production | `ShareRules::gated` and C′'s rows of `contact_shares`; `SolverSettings::gated` and the `const G` copy of the solve; `Walk`, `EnemyPair`, `Reach`, `Limit`, `Ring`; the `Gated` buffers of `ContactSolver`; `gated_application`, `move_planned`, `move_body`, `keep_rings`, `keep_bands`, `plan_steps`, `place_committed`, `bound_enemy_steps`, `guard_enemy_steps`, `restore_bands`; the free functions of C′-3, E-2, the ring and the band | 2,283 → 930 |
| `movement/solver.rs`, unit tests | the `Gated` tests (E2-T4 to E2-T9, C1-T11 to C1-T14, A3a, A3b) and their helpers | 2,217 → 1,300 |
| `movement/collision.rs` | `gated_bodies`, `record_gated_probes` | −82 |
| `movement/locomotion.rs` | `attack_band` and the attacking-at-start snapshot | −43 |
| `movement/mod.rs` | `MovementProbes`, `AttackBand`, `movement_probes`, `enemy_pair_push`, `attack_band_at_tick_start` and their buffers | −76 |
| `catalog/movement_rules.rs`, `catalog.rs` | `MovementPipeline::Gated`, `GatedRules`, `solver_crowd_iterations`, the section's validation and its test | −122, +14 |
| `assets/catalog/movement_rules.ron` | the `gated` section and its comments | −18 |
| `tests/contact_solver_tests.rs` | the C′ section (C1-T1 to C1-T3, E2-T1 to E2-T5, A3-T1, the latent-section test) | −929 |
| `sim_fixtures` | the meters' reads of the deleted probes; two `Gated` tests of `harness_tests.rs` | −117, +68 |

**Kept, and why.**
- `Legacy`, as the tests' reference (Q0150).
- The determinism probe (`set_movement_order_rotation`), which every pipeline uses and the harness's permutation
  mode reads.
- `runs_solver()`, now true for `Solver` only. Its five call sites are unchanged.
- No intent-steering code was `Gated`-only on `main`: the gate's rays and the orbit (`gate_rays`, `orbit_refusals`)
  were never built here, and their probes always read 0.
- No code was shared between `Gated` and the Horizon work: the `unified-crowd-horizon` and `horizon-review` branches
  are not touched, and neither are the other kept branches.
- The measurement tables keep their columns (§4).

**Added.** `a_file_naming_the_deleted_gated_pipeline_is_refused`: a catalog that still names `Gated` or carries a
`gated` section is refused at load, not read as another pipeline. In `sim_fixtures`,
`the_retired_probe_cells_are_written_empty_and_ignored` covers the table format of §4.

## 2. Hashed state

Nothing the deleted code wrote was hashed: its state lived in the movement workspace and the probes, and neither
enters `compute_checksum`. So the schema stays at 66 and no golden is re-recorded. No latent proof is needed, and no
schema step is taken. `golden_replay_tests` and `fixture_tests` pass unchanged in `cargo gate quick`, and the
sandbox checksum did not move.

## 3. World identity

Base and candidate were built from clean exports of `e20a8b30` and of the candidate commit, in fresh target
directories, by the collision-classes scripts (by path, with this package's output directory). Each arm's worlds ran
in its own hold of `~/scratch/gate.lock`.

- **Worlds:** the matrix (every battle, 20 seeds and the seeds of record, 1,464 runs), battles 31 (100 seeds) and 33
  (64 seeds), the showcases (`showcase` and `showcase_effects`, default seed and 1 to 8, 1,500 ticks), and all
  fourteen harness families, seeds 1 to 1,000, original and relabelled. Each runs under both `Solver` and `Legacy`,
  except the mirror family, which is `Solver` only.
- **Result:** all 1,155 output files are byte-identical (`compare.py g0base g0cand`, paths normalised). Thirty-four
  of them are CSV tables that differ only in the retired cells of §4: base writes `0` there and the candidate writes
  an empty cell. Those cells were blanked on both sides before the comparison, and in the base the largest value in
  them is **0**, under both pipelines.
- **Re-base (§4.4).** While the package ran, `main` moved to `5d1656f9` (missiles WP5, which moves battle 20, and
  the movement plan's Amendment 3). The branch merged it, and the same worlds were run again on clean exports of
  `5d1656f9` and of the merged candidate (arms `g0mbase`, `g0mcand`). The result is the same: all 1,155 files are
  byte-identical, with the same 34 masked tables, whose base cells are all 0.

## 4. The deleted probes in the measurement tables (and a finding)

`matrix.csv` (and the clash table) carried `gate_rays`, `orbit_refusals`, `terrain_transfers` and
`blue_/red_shove_e_pair`. The harness's known-answer table carried `enemy_pair_moved_ticks` and
`enemy_pair_moved_max`. All of them read probes that only `Gated` filled. They keep their columns, but the cells
are now written empty and never read. So every table, written before or after this package, on `main` or on a kept
branch, still parses and compares (the `--compare` mode). The scoping is recorded here under charter §8: a column
format change would have cost every open package a re-measure of its base.

**Finding.** The plan's H-S3 ("engaged units moved by enemy contact", §4.2) was read from `*_shove_e_pair`. That is
D-SHOVE-E counted only on ticks on which `SimWorld::enemy_pair_push` was positive, and that probe was filled only
under `Gated`. Under `Solver` H-S3 was therefore **0 by construction**. §3 confirms this: the base's largest value in
those cells is 0 across the whole matrix, under both pipelines.

WP-C1's "H-S3 stays 0" (collision-classes evidence §6, B-225's row) holds no information. `B-225`'s row now says so.
A meaningful H-S3 under `Solver` needs another meter, such as the original D-SHOVE-E (`*_shove_e`, B-193's figure).
That is for the orchestrator to amend in §4.2, and the packages still to run (WP-W3, WP-I1, WP-T1) depend on it.

## 5. Throughput

Callgrind instructions of the single-scenario throughput binaries (400 `pulse_bot`, seed 7, 300 ticks, `Solver`),
base and candidate in one hold of the gate lock (`~/scratch/gated-delete-g0/scripts/callgrind.sh`).

| Scenario | Base `e20a8b30` | Candidate | Change |
|---|---|---|---|
| 64 × 64 | 16,557,538,794 | 16,477,265,440 | −0.485 % |
| Canyon | 27,345,185,370 | 27,238,786,204 | −0.389 % |

The prediction was "not worse". The small gain is the per-tick work the `Solver` path still did for `Gated`: clearing
the probes and the enemy-push and attacking-at-start buffers, and the pipeline test in the movement phase.

## 6. Tests

- Before `cargo gate quick`: `sim_core`'s `movement_rules`, `movement::solver` and `movement::collision` unit tests
  (33 passed), `contact_solver_tests` (7) and `solver_pipeline_tests` (12), and `sim_fixtures`' unit tests (99), all
  green under the gate lock.
- `cargo gate quick` on the tree merged with `5d1656f9` (`3e94c55d`): GREEN. It ran `golden_replay_tests`,
  `fixture_tests`, `workspace_checks/charter` and the changed crates' fast tests. The golden replays in release and
  on `wasm32-wasip1` belong to the package gate.
