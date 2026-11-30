# Third review: `unified-crowd-horizon` at `3cc363b0` (is it merge ready?)

- **Date:** 2026-11-30
- **Reviewed:** `origin/unified-crowd-horizon` head `3cc363b0` (Amendment 6, `WP9`–`WP12`). It follows `c23a24e6`
  (the plan's Amendment 6) and `476b8ee7` (the merge of `main` `d828222e`, schema 69).
- **Earlier reviews:** [Q0153](../questions/closed/0153-unified-crowd-horizon-branch.md) and the re-review of
  `469b4443` ([2026-11-29](2026-11-29-unified-crowd-horizon-re-review.md), NOT READY). This review re-runs every check
  of that review's table on the new head.
- **Arms.**
  - **S** is `Solver` on `main` `d828222e`, the base the branch merged, with its own binary and catalog.
  - **H** is the branch binary with the branch catalog (`pipeline: Horizon`).
  - **CS** is the branch binary with the branch catalog switched to `pipeline: Solver`. It shows whether the branch
    leaves `Solver` alone.
  - `main` has since moved to `8c95c46f` (the Mutalisk glaive). That matters only for the merge (§6).
- **Seeds: development only.**
  - Harness: seeds 1 to 1,000 (13 families and the mirror).
  - Matrix: 24 seeds per battle (the 4 of record and the tool's first 20 others).
  - Clashes: the seed of record and 4 more.
  - Not played here: the branch's new Stage B and Stage C sets (harness 400,001 to 401,000 and 9,300,001 to 9,301,000;
    matrix `--seed 96..119` and `--seed 120..143`; clashes 101 to 105 and 201 to 205). The older acceptance and
    held-out sets were not played either.
- **Lock and load.** Every test run and measurement held `~/scratch/gate.lock`. The host was shared (load average 10 to
  190), so throughput is judged by callgrind instruction counts, as before (plan
  `2026-12-02-contact-layer-acceptance` §4.4).

## 1. Verdict: NOT READY (narrowly)

Amendment 6 resolves every blocker of the re-review:
- All eleven benchmark rows clear the C-0 projection. 128x128/400 now costs 40.1 M instructions per tick, down from
  141 M.
- The `corridor` zig-zags and the `deep-queue` overlap are gone.
- Battle 31 resolves on all 24 seeds.
- 38b's marines win on all 24 seeds.
- `horizon_band.rs` propagates its errors, and the subsystem files have unit tests.
- The records say what the tree does.

Both gates are green, the goldens pass on four builds, and `Solver` is untouched.

**One behaviour defect blocks the merge: target churn in zergling crowds against large targets.**
- In battle 27 (100 zerglings against 8 ultralisks), Horizon's zerglings switch targets 807 times on seed 1, against
  `Solver`'s 126.
- At most 16 fight at once (S 33). They fire 116 strikes (S 452), and the ultralisks lose 337 HP (S 1,328).
- Over the 24 seeds, the zerglings' engaged share is 0.073 against 0.222, and they fire 7.1 strikes per 1,000
  unit-ticks against 20.5.
- The ultralisks win every run under both arms, so no expectation catches it. This is still the charter §8 case of
  units "stalling instead of engaging reachable targets".
- It is the same mechanism that costs battle 26 its seed 16 (item 2).
- The previous head already showed it (engaged share 0.062); the re-review did not look at it.

The other items below need a commit or a recorded owner decision before the merge:
1. **The merge of current `main` (`8c95c46f`) collides on schema 69.** It conflicts in five files, needs schema 70, a
   golden re-record and a new sandbox checksum, and battle 16b (main's glaive restatement, made under `Solver`) must
   be re-measured under Horizon (§6).
2. **Battle 26 has one development seed lost (seed 16: the colossi win with 4 left).** `Solver` wins all 24 seeds.
   The previous Horizon head won all 24, and the claim says the zerglings overwhelm the colossi. On that seed Horizon's
   zerglings switch targets 677 times against `Solver`'s 85 (§3.4).
3. **Ranged units reach their firing slots less often in single-file queues.** In `corridor`, 1,366 of 1,803
   attackers reach their slot against `Solver`'s 1,636 (−16 %); 213 scenes are worse and 6 better. `deep-queue` falls
   from 3,525 to 3,290 (−7 %). This is the price of restoring the saturated-ring standby (PRE reads exactly the same).
   No registered check covers it, so it has to be recorded and accepted, or improved (§3.3).
4. **Charter remnants:**
   - `place_committed` still drops a `walk.step()` error, which WP11 item 1 named explicitly.
   - `record_initial_enemy_holds` drops a `checked_vec_sub` error.
   - Tuned literals remain in `horizon_pass.rs` and in one `frontier.rs` formula.
   - The WP9 tuning differs from the plan's values without an amendment.
   - The general "no time-out where `Solver` resolves" guard was not written.

   See §5.
5. **Seed sets.** The Stage B matrix set (the tool's 93rd to 116th non-record seeds) is wall-clearance's registered
   held-out set HB. HB is reserved, unused, for `2026-12-03-movement-work-on-solver` WP-W3. The branch has now played
   it under both `Solver` and Horizon. The plan said its sets were "verified unused repo-wide". WP-W3 needs a fresh
   matrix set, or the owner accepts the overlap (§4).

| Check | Horizon (H) | Bar | Solver (S, `d828222e`) | Result |
|---|---|---|---|---|
| **1. Throughput, C-0 callgrind projection, 11 rows** | lowest: 67 casters **59.9**, 64x64/400 **63.6**, canyon 67.5; 128x128/400 **160.4** (40.142 M per tick, 1.11× S) | ≥ 55 projected on every row | 107 and 178 on 64x64/400 and 128x128/400 | **Pass** (was 54.5 and 45.6). **Resolved** |
| Instructions per tick, H/S | 0.45 to 1.68×, except **3.34×** with the 67 casters | reported | 1.00 | reported |
| **2a. T1 zig-zag (M1, M1-hi)** | `corridor` **0.00 / 0.00**; all 13 families, battles 26–29 and both clashes hold | not above S's 95 % upper bound | `corridor` 0.00 / 0.00 | **Pass** (was 0.91 / 0.23). **Resolved** |
| **2b. F-3′ moving-friend overlap** | `deep-queue` **0.0100** (largest per family below S); `corridor` 0.0022, `hallway` 0.0090, `cross` 0.0126, `stutter` 0.0100 | not above S beyond noise | `deep-queue` 0.0124 (upper 0.0134); `corridor` 0.0007 (upper 0.0008); `hallway` 0.0040 | `deep-queue` **resolved** (was 0.251). `corridor` is still 3× S, at PRE's level and 0.2 % absolute; the other three are marginally above S, as before. **Partly** |
| **2c. `deep-queue` known answer** | **501** of 1,000 | not worse | 490 | **Pass** (was 65). **Resolved** |
| **3a. Battle 31** | **0 of 24 time-outs**; marauders 15, stalkers 9, every run ends on ticks 422 to 811 | none broken | 20 / 4 / 0 | **Pass. Resolved.** The split moves from 20/4 to 15/9: a close-battle shift, to be restated or recorded as a minor deviation (charter §8) |
| **3b. Battle 33 time-outs** | 1 of 24 (seed 18: 3 marines and 1 zealot at tick 500, both engaged, zealot hit on tick 498 at 27 HP); 10 marine and 13 zealot wins | trace | 24 / 0 / 0 | **Resolved as traced**: a photo-finish, not a disengagement |
| **3c. Guard: no matrix battle times out where S resolves** | only battle 31's guard exists (`battle_31_resolves_decisively_…`); 33 seed 18 would trip a general one | guard | — | **Not resolved** (WP11 item 4c asked for it) |
| **4. 38b** | marines win **24 of 24** (4 to 8 left, caster alive, every zergling dead); 0 misses | the restated claim holds | marines 7 of 24 outright, 17 with the caster alive | **Pass. Resolved.** The range was widened from red (4, 8) to (2, 8), although the runs read 4 to 8 |
| 5. Charter | `horizon_band.rs` propagates all errors; unit tests in all five Horizon modules; stale name fixed; I2-T11 over 20 scenes; the melee/ranged test tightened; literals moved to `tuning.rs` | §1–§4 | — | **Partly** (§5) |
| 6. Records | B-193 "open (reduced)"; B-219 qualified by `deep-queue`; B-241 open and reconciled; `DESIGN.md` §5 callgrind table within 2 % of this review's; plan row `Active` | true records | — | **Resolved**, except the matrix comment that says "B-192 and B-193 fixed" (§7) |
| 7. Fresh acceptance and held-out sets | registered in `c23a24e6` before `3cc363b0`; harness ranges and the Stage C matrix fresh | registered before use, fresh | — | **Partly**: the Stage B matrix set is wall-clearance's HB (§4) |
| F-2′ friend overlap, battles 26–29 | mean largest 4.27 / 4.84 / 6.26 / 6.99 %; largest seed 11.87 %; clashes 6.15 and 5.03 % | ≤ 10 % mean, no seed > 15 % | 30.74 / 18.03 / 13.32 / 17.34 %; clashes 46.65 and 14.72 % | **Pass** |
| F-1′ friend pair-ticks above 5 % | 0.2 / 0.6 / 6.5 / 6.4 per run; clashes 6.0 and 1.2 | ≤ 20 % of S's | 2,261 / 464 / 253 / 514; clashes 58,927 and 3,353 | **Pass** (≤ 2.6 % of S) |
| H-S1 Hold Position moved | 0 (37a's Abduct, 432 ticks, an exclusion, as under S) | 0 | 0 (same) | **Pass** |
| H-S2 attackers pushed out of band by friends | **0** in the matrix, both clashes and every harness family | not above S | matrix 4,256 ticks; `surround-moving` 12,364; `enemy-press` 5,095 | **Pass** |
| H-S3 enemy pushes (D-SHOVE-E) | matrix **55.21** world units in 124 runs (27: 0.17, 28: 1.05, 29: 1.03 per seed; colossi, immortals, stalkers 0); `razor_mantis` clash 2.40 per run; harness `enemy-press` 0.022, `surround-moving` 0.0002, `wedge` 0 | not above S beyond noise | matrix 454.04 in 164 runs; clash 12.15; `enemy-press` 14.65; `surround-moving` 15.28 | **Pass** (−88 % matrix, −80 % clash). Only 37a is above S's interval (0.0003, the A5.3 exclusion). **Not 0**, so B-193 stays open |
| Mirror (T9) | 31 / 32 / 937 | holds | 64 / 47 / 889 | **Pass** |
| **Target churn (new)**: battle 27 zergling engaged share / strikes per 1,000 unit-ticks | **0.073 / 7.1**; seed 1: 807 switches, 116 strikes | not broken (charter §8) | 0.222 / 20.5; seed 1: 126 switches, 452 strikes | **Fail (behaviour)**: same mechanism as battle 26 seed 16 (§3.4) |
| Matrix expectations | 0 misses of record, 4 in all (26: 1, 36a: 1, 40: 2) | 0 of record | 2 of record, 31 in all | Pass of record; 26 and 36a below |
| `gated-wp2` tests and the zig-zag guards | the branch's `_under_horizon` versions (I2-T11 now over 20 scenes, E2-T3's half-unit walker, the canyon guard under Horizon) green in the package gate | green | — | **Pass** |
| Goldens, four builds | native debug and release, `wasm32-wasip1` release (package gate), `wasm32-wasip1` debug (separate): green; `wasm32-unknown-unknown` check green | green | — | **Pass** |
| `cargo gate quick`, `cargo gate package` | GREEN; package stamp `6975921f…package.ron` | green | — | **Pass** |
| `Solver` untouched | CS matrix (1,464 runs) identical to S in every column but `expectation_met`; both clash tables byte-identical | identical | — | **Pass** |
| Trial merge with `main` `8c95c46f` | 5 conflicted files, all schema 69 against the glaive's 69 | clean | — | **Fix at merge** (§6) |

## 2. What changed since the re-review

| Re-review item (2026-11-29) | Now |
|---|---|
| 1. Cost: 64x64/400 54.5, 128x128/400 45.6 ticks/s | **Resolved**: 63.6 and 160.4. The three WP10 fixes are clean: short-circuiting `leg_blocked`, gating `unwrap_horizon_walk_leg` on `wall_within_horizon`, and the O(1) point check plus local-span guard in `segment_is_passable`. CS == S confirms they change nothing under `Solver` |
| 2. `corridor` T1, `deep-queue` F-3′ and known answer | **Resolved** by restoring PRE's `stand_now: true`. Side effect: completion in single-file queues drops to PRE's level (§3.3) |
| 3. Battle 31 time-outs; battle 33 trace; time-out guard | 31 **resolved**; 33 **resolved as traced**; the general guard is **not written** |
| 4. 38b fails its restatement | **Resolved** (24 of 24) |
| 5. Charter | **Partly** (§5) |
| 6. Records | **Resolved**, except one fixture comment (§7) |
| 7. Fresh seed sets | **Partly** (§4) |

## 3. Measurements

### 3.1 Throughput (C-0)

The method and the quiet rates `Q` are the re-review's. Instructions per measured tick are
(Ir at 300 ticks − Ir at 0) / 300, with both arms in one lock hold. `salvo` has no quiet rate of record, so it takes the
lowest `Q`. The S anchor reproduces: `I(S, 64x64/400)` = 54.683 M against the 54.44 M of record (+0.45 %).

| Row | I(S) M | I(H) M | H/S | Q G/s | P(S) | P(H) ticks/s | C-0 (≥ 55) |
|---|---:|---:|---:|---:|---:|---:|---|
| 64x64, 0 units | 2.128 | 2.100 | 0.99 | 5.657 | 2,658 | 2,693.5 | pass |
| 64x64, 100 | 7.956 | 9.611 | 1.21 | 5.657 | 711 | 588.6 | pass |
| 64x64, 400 | 54.683 | 91.760 | 1.68 | 5.839 | 107 | **63.6** | pass |
| 128x128, 400 | 36.197 | 40.142 | 1.11 | 6.438 | 178 | **160.4** | pass |
| 256x256, 0 | 33.816 | 33.360 | 0.99 | 5.657 | 167 | 169.6 | pass |
| `showcase_canyon`, 400 | 80.646 | 97.869 | 1.21 | 6.606 | 82 | 67.5 | pass |
| 67 casters, 400 | 28.288 | 94.418 | **3.34** | 5.657 | 200 | **59.9** | pass |
| hangar, 200 | 14.937 | 22.842 | 1.53 | 5.792 | 388 | 253.6 | pass |
| spawner (brood), 200 | 14.583 | 22.018 | 1.51 | 5.657 | 388 | 256.9 | pass |
| razed, 100 | 39.981 | 17.867 | 0.45 | 5.657 | 141 | 316.6 | pass |
| `salvo`, 80 + 160 | 13.828 | 23.268 | 1.68 | 5.657 | 409 | 243.1 | pass |

The branch's `DESIGN.md` §5 table agrees with these figures to within 2 % on every row. The casters row is now the
tightest, at 3.3× S and 9 % above the bar, so the next feature that adds steering cost there should be measured
against it.

### 3.2 Matrix and clashes

The hard checks, H-S3 and the F-2′/F-1′ figures are in the table of §1. Per battle (24 seeds, per-seed mean; S's 95 %
bootstrap upper bound in brackets; H-S2 bounds from `review.py`, H-S3 bounds from `hs3.py`):

| Battle | H-S2 S | H-S2 H | H-S3 S | H-S3 H |
|---|---:|---:|---:|---:|
| 26 lings vs colossi | 43.79 (46.21) | 0 | 0 | 0 |
| 27 lings vs ultralisks | 22.58 (25.54) | 0 | 9.9020 (11.0816) | 0.1669 |
| 28 lings vs immortals | 40.58 (43.38) | 0 | 3.7343 (5.4676) | 1.0506 |
| 29 lings vs stalkers | 32.71 (35.00) | 0 | 5.1857 (6.1002) | 1.0347 |
| clash `razor_mantis` | 53.00 (63.60) | 0 | 12.1474 (14.4907) | 2.3972 |

Outcomes that differ from S (24 seeds; wins blue / red / undecided at the time limit):

| Battle | S | H | Judgement |
|---|---|---|---|
| 21 lurker | 11 / 0 / 13 | 4 / 0 / 20 | reported, as before (more time-outs, no misses) |
| **26 lings vs colossi** | 24 / 0 / 0 (25–45 left) | **23 / 1 / 0** (0–38; seed 16: colossi 4 left) | **fix**: the previous head won 24 of 24 (§3.4) |
| 28 lings vs immortals | 6 / 18 / 0 (B-192) | 24 / 0 / 0 (36–42) | B-192 fixed |
| 31 marauders vs stalkers | 20 / 4 / 0 | 15 / 9 / 0 | decisive; restate the split or record it as a minor deviation |
| 33 marines vs zealots | 24 / 0 / 0 | 10 / 13 / 1 | inside the restated claim; seed 18 traced |
| **36a storm** | 24 / 0 / 0 | **23 / 1 / 0** (seed 21: one marine left at tick 569) | a miss, not of record; the zealots switch targets 18 times against 3 |
| 38b control | marines win every run | marines 24 / 24 (4–8 left) | passes |
| 40 sieged tanks | 0 / 24 / 0 | 1 / 23 / 0 | reported, as before |

### 3.3 Harness

T1 holds in every family and battle (`out/t1-SH.md`). Per family (1,000 scenes; S / H):

| Family | known answer | `fo_move_max` mean | attackers in their slot (`done`, of `expected`) | scenes with all in their slot | deadlocked unit-ticks |
|---|---|---|---|---|---|
| hold-line | 45 / **952** | 0.380 / 0.039 | 7,868 / 18,147 | — | 10,378 / 100 |
| enemy-press | 125 / **496** | 0.292 / 0.048 | 282 / 229 | — | 24,553 / 32,551 |
| deep-queue | 490 / 501 | 0.0124 / 0.0100 | **3,525 / 3,290** of 3,809 | 630 / 515 | 0 / 0 |
| **corridor** | — | 0.0007 / 0.0022 | **1,636 / 1,366** of 1,803 | **761 / 564** (H worse in 213, better in 6) | 0 / 0 |
| wedge | 0 / **1,000** | 0.0052 / 0 | 549 / 1,000 | — | 451 / 0 |
| surround-moving | 0 / 167 | 0.053 / 0.025 | — | — | — |
| lanes | 944 / 995 | 0.078 / 0.035 | 29,354 / 29,463 | 934 / 995 | 115 / 6 |
| gap | — | 0.120 / 0.025 | 14,388 / 14,442 | — | 56 / 2 |
| cross | — | 0.0115 / 0.0126 | 17,974 / 17,954 | 998 / 990 | 2 / 22 |
| stutter (H-7) | 1,000 / 1,000 | 0.0094 / 0.0100 | 3,225 / 3,436 | 831 / 935 | 0 / 0 |

- The `corridor` and `deep-queue` completion figures equal PRE's (`8d972572`) exactly, so WP9's restored
  `FrontierAim::Stand` brings them back. The previous head reached 1,817 in `corridor` with the zig-zags.
- When an engagement ring counts as full, queued ranged attackers stand where `Solver` would bring more of them into
  range. Most of those are reachable slots: the family's `expected` is its own capacity estimate, and S fills 91 % of
  it against H's 76 %.
- No registered check covers this (`corridor` has no known answer). It is the charter §8 question of "units stalling
  instead of engaging reachable targets", so it needs a recorded decision.
- Also reported: `enemy-press` deadlocked unit-ticks rise 33 %, and `cross` deadlocks rise from 2 to 22 scenes (as
  before).

### 3.4 Battle 26, seed 16, and target switching

Traces of seed 16 (`out/trace/{S,H}/26_100_lings_vs_6_colossi/`):

| Arm | Ends | Zerglings mean / max engaged | Zergling target switches | Mean focus |
|---|---|---|---|---|
| S | tick 321, 31 zerglings left | 18.8 / 36 | 85 | 23.1 per target |
| H | tick 397, colossi 4 left | 13.6 / 30 | **677** | 11.8 |

The spill-over retargeting spreads the zerglings over more colossi and switches them eight times as often. Fewer
zerglings fight at once, and no colossus dies before tick 240 (S: two by tick 200).

The same pattern shows on battle 33 seed 18 (zealots switch 47 times against 2) and on 36a seed 21 (18 against 3).
Over the whole matrix the engaged share is unchanged in the median (H/S 1.00 over 114 battle sides). The outlier is
battle 27 (zerglings against ultralisks): **0.073 against 0.222** engaged, 7.1 against 20.5 shots per 1,000
unit-ticks. The previous head read the same (0.062), and the ultralisks win every run under both arms.

Trace of battle 27, seed 1 (`out/trace/{S,H}/27_100_lings_vs_8_ultralisks/`; zergling activity every 30 ticks):

| Arm | Ends | Zerglings mean / max engaged | Switches | Zergling strikes | Ultralisk HP left (of 4,000) | Tick 120 | Tick 180 |
|---|---|---|---|---|---|---|---|
| S | 347 | 17.8 / 33 | 126 | 452 | 2,672 | 23 engaged, 37 flanking, 18 approaching, 12 blocked | 27 engaged, 22 blocked |
| H | 198 | 8.9 / 16 | **807** | **116** | 3,663 | 11 engaged, 15 flanking, **43 approaching** | 8 engaged (the rest dead) |

Under Horizon most zerglings are still approaching or flanking when the cleave kills them. The spill-over
retargeting (B-192's fix) keeps moving them to another ultralisk's open arc instead of letting them close on the
nearest. Battle 28 (immortals, where it fixes B-192) gains from this. Battles 26 and 27, with large-ring targets, lose.

### 3.5 Showcase route (B-241)

`route_trace scenarios/showcase.ron` reproduces the branch's figures:
- reversals fall from 184 to 8;
- overlapping unit-ticks fall from 8 to 4;
- M-5b held cutting ticks rise from 213 (9 episodes) to 248 (10).

So B-241 stays open, as the branch now records.

## 4. Seeds

- **Registered before use:** yes. Stage B and Stage C are in `c23a24e6` (21:51), before `3cc363b0` (00:31), which
  reports them.
- **Fresh:** the harness ranges (400,001 to 401,000 and 9,300,001 to 9,301,000), the clash seeds and the Stage C
  matrix (the tool's 117th to 140th) appear nowhere else on `main` or any branch.
- **Not fresh: the Stage B matrix set** (the tool's 93rd to 116th non-record seeds, `--seed 96..119`).
  - It is the matrix part of **HB**, registered by `2026-11-29-wall-clearance` §6.4 (on `main` since `e2ff5c9f`,
    2026-11-26).
  - `2026-12-03-movement-work-on-solver` reserves it for WP-W3, "unused".
  - Amendment 6 §10.2 item 8 excluded HA and HD but missed HB.
  - The branch played HB under both arms. Its `Solver` arm is `main`'s behaviour, so WP-W3's held-out matrix set is
    no longer unseen. The owner should either let WP-W3 register a fresh matrix range, or accept the overlap.
- **Stage A before B/C:** the plan's hard gate lists checks that this review confirms, so the order was kept. Two
  items outside that list are open (the general time-out guard; battle 26's miss), so a later amendment that changes
  behaviour needs new sets again.

## 5. Charter review of the diff since `469b4443`

The diff is commit `3cc363b0` plus the merge resolution of `476b8ee7`.

- **Swallowed errors (§1.1).**
  - `horizon_band.rs` now reports every `MovementMathError` as `MovementInvariant::Arithmetic`, and `pursuit_max_scalar`
    replaces the `unwrap_or`. Two cases remain:
    - `solver/horizon_primitives.rs` `place_committed` (`let Ok(step) = walk.step() else { self.planned.push(None);
      continue; }`, and `walk.step().ok() != Some(step)` below it). WP11 item 1 named this one explicitly.
    - `solver/horizon_pass.rs` `record_initial_enemy_holds` (`if let Ok(taken) = checked_vec_sub(..)`).
- **Tuned literals.**
  - Every literal the re-review listed has moved to `tuning.rs`. Still inline:
    - `horizon_pass.rs`: the Jacobi damping `(95 * c).max(100)` and `125`; `mover_top_speed / 10` and `ONE / 64` in
      the lateral parting; `* 4 / 5` of `moving_overlap_permille`; `ONE / 8` top-speed default; `/ 64` excess step.
    - `frontier.rs`: `(s + 1/4) · 5 / 3 + r_eng + 5`.
  - `HORIZON_IDLE_PART_RADIUS_NUM` and `_DEN` are both 1, a ratio that does nothing.
  - WP9's lone-idle values differ from the plan without an amendment:
    - radius: plan 3/4 of r, built 1;
    - half-angle: plan 30°, built 70°;
    - shell: plan 1.5, built 2.
  - Several new constants are documented by the battle they make pass (`HORIZON_CONCAVE_FOCUS_SPAN` "Battle 31",
    `HORIZON_ASSIST_CLEAR_MARGIN` "deep-queue, 40"). The owner's rule against test-set fitting (2026-11-20) asks
    for the mechanism to be stated, not the battle.
- **New mechanic.** `engaged_ally_assist_goal` walks an unengaged attack-moving unit to the target of a nearby
  engaged ally when the allies' targets lie within 3.25. That is an assist response beyond the unit's own scan range.
  It should be cited against StarCraft II's behaviour or recorded as a deviation (charter §8).
- **Suppressions.** Three new `#[expect(clippy::too_many_arguments)]` in production code (`horizon.rs` twice,
  `locomotion.rs` once). They are allowed by clippy, but are a design smell for a teaching codebase.
- **Tests (§4).**
  - Unit tests now exist in `horizon_band.rs` (5), `horizon_primitives.rs` (4), `horizon_pass.rs` (5), `horizon.rs` (4)
    and `frontier.rs` (5). **Resolved.**
  - The stale name is fixed (`the_shipped_rules_run_the_horizon_pipeline`), and I2-T11 runs 20 scenes.
  - `test_higher_priority_melee_slides_around_engaged_ranged_ally` now checks the band on every tick, but its doc says
    "axial drift `< 0.25`" while it asserts `axial_drift <= r_melee`.
  - `hangar_tests.rs` is identical to `main`'s. New guards: `corridor` T1 and overlap, `deep-queue` overlap and answer
    parity, battle 31 decisive.
  - Missing: the general time-out guard (WP11 4c).
- **`PERFORMANCE RATIONALE`** blocks with Why / What / Trade-off accompany the WP10 changes in `sim_map` and
  `locomotion.rs`; C11 is green.
- **Determinism:** goldens green on four builds; CS == S; no float or hash map in new state (C7, C9 green).

## 6. Merge with current `main` (`8c95c46f`)

A trial merge (`git merge --no-commit origin/main` on `3cc363b0`, then aborted) conflicts in five files:
- `checksum.rs` and `checksum/encoding.rs`, where both sides add schema 69 and its test;
- `golden_replay.ron` and `golden_replay_orders.ron`;
- `sim_fixtures/tests/fixture_tests.rs` (`DEFAULT_SANDBOX_CHECKSUM`).

`main`'s WP8d took schema 69 first, so Horizon takes **70**, re-records both goldens and the sandbox checksum,
and states both additions in the schema comment.

`matchup_matrix.ron` and `units.ron` merge cleanly. But `main` restated battle 16b for the glaive bounce under
`Solver`, so 16b (and 34, which `main` says holds) must be re-measured under Horizon on the merged tree. The
merge needs the package gate again.

## 7. Records

- `DESIGN.md` §4:
  - B-192 fixed: supported (28: 24 of 24).
  - B-193 "open (reduced, not fixed)": supported (55.21 against 454.04).
  - B-219: qualified by `deep-queue`.
  - B-220 and B-225: supported (H-S2 0).
  - B-241: open, reconciled with WP-W2.
- **The fixture comment on battle 28** (`matchup_matrix.ron`) still says "B-192 and B-193 fixed by plan
  2026-11-28-unified-crowd-horizon". B-193 is not fixed.
- `DESIGN.md` §5: correct within 2 %. Its quiet native figures were taken on "the newer server", not on this host, and
  have no S beside them. They are marked as reported, which is acceptable.
- `docs/plans/README.md`: `Active`. **Resolved.**
- The evidence (§9.3) gives battle 33 as 10 / 13 / 1 on Stage A, as measured here. It does not mention battle 26's
  seed-16 loss or 36a's seed-21 loss. Its total of 4 misses includes them silently.
- Numbers: the branch adds no owner question or bug number. The next free on `main` are unchanged by this review.

## 8. What remains before a merge

0. **Blocker:** trace and fix the target churn of §3.4 (battle 27: 807 switches against 126, a quarter of the
   strikes; battle 26 seed 16). Add a guard on zergling strikes or engaged share in 26 and 27 against `Solver`.
1. Merge `main` `8c95c46f`: schema 70, goldens, sandbox checksum, re-measure 16b and 34 under Horizon, and package
   gate.
2. Battle 26 seed 16: trace the target switching. Either reduce the switching or restate the claim with the owner (the
   claim is Q0149/Q0152's). Look at 36a seed 21 alongside it.
3. Record or improve the queue completion of §3.3 (`corridor` −16 %, `deep-queue` −7 % against `Solver`), and record
   battle 31's 20/4 → 15/9 split (charter §8).
4. Propagate the two remaining swallowed errors. Move the `horizon_pass.rs` and `frontier.rs` literals. Amend the
   plan with the built WP9 values, and drop the 1/1 ratio. Cite or record the assist goal. Fix the test doc.
5. Add the general guard: no matrix battle times out where `Solver` resolves on the development seeds (battle 33 needs
   an explicit, documented exception if its photo-finish stays).
6. Correct battle 28's fixture comment (B-193 is open).
7. Owner decision on HB (§4): WP-W3 registers a fresh matrix set, or the overlap is accepted.

Owner decisions in force are unchanged: Q0147 (a), Q0153 (a), Q0155 (a).

## 9. Method and evidence paths

Scratch root `~/scratch/horizon-review-3/`:
- scripts: `build.sh`, `measure.sh`, `queue.sh`, `cg.sh`, `gates.sh`, `extra.sh`;
- analysis: `scripts/review.py`, `scripts/harness.py`, `scripts/outcomes.py`, `scripts/cg.py`;
- T1: `~/scratch/contact-layer/scripts/t1.py`; H-S3: `~/scratch/hs3-measure/scripts/hs3.py`;
- tables `out/{S,H,CS}/` (matrix, clash, harness), summaries `out/review-SH.md`, `out/harness-SH.md`, `out/t1-SH.md`,
  `out/hs3-matrix.md`, `out/cg-SH.md`, `out/engaged-SH.md`;
- traces `out/trace/{S,H}/` (battles 26 seed 16, 27 seed 1, 33 seed 18, 36a seed 21), routes `out/route/{S,H}/`;
- callgrind `cg/out/`; gate and golden logs in `logs/`.

The stamp is `~/scratch/gate-stamps/6975921fd09c015c03b05b15da50a3ac50c996f2.package.ron` (the tree of
`3cc363b0`). The detached review worktrees and their target directories were removed after the runs. The release
binaries stay in `bin/`.
