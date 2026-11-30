# Re-review: `unified-crowd-horizon` at `469b4443` (is it merge ready?)

- **Date:** 2026-11-29
- **Reviewed:** `origin/unified-crowd-horizon` head `469b4443`, which merges `main` `27ac4f14` (checksum schema 68).
  Plan `2026-11-28-unified-crowd-horizon` (on the branch) with Amendment 4 (WP6–WP8)
  and Amendment 5 (the merge of `27ac4f14`); evidence `2026-11-28-unified-crowd-horizon` (on the branch).
- **Earlier review:** owner question [Q0153](../questions/closed/0153-unified-crowd-horizon-branch.md), answered (a):
  Horizon stays on its branch until it is judged. This review re-runs every check of Q0153's table and the checks Q0153
  left unrun.
- **Arms.** S is `Solver` on `main` `27ac4f14` (its own binary and catalog). H is the branch binary with the branch
  catalog (`pipeline: Horizon`). CS is the branch binary with the branch catalog switched to `pipeline: Solver`, to
  prove that the branch leaves `Solver` alone. PRE is the branch's own commit before the merge of `main`
  (`8d972572`, Amendment 4), measured only where H differs from the branch's evidence.
- **Seeds: development only.** Harness seeds 1 to 1,000 (13 families and the mirror). Matrix: 24 seeds per battle (the
  4 of record and the tool's first 20 others). Clashes: the seed of record and 4 more. No acceptance seed (300,001 to
  301,000) and no held-out seed (9,100,001 to 9,101,000, or the matrix's 45th to 68th) was played.
- **Lock and load.** Every test run and measurement held `~/scratch/gate.lock`. The host was shared and loaded (load
  average 15 to 380 during the runs). So throughput is judged by callgrind instruction counts, as plan
  `2026-12-02-contact-layer-acceptance` §4.4 prescribes.

## 1. Verdict: NOT READY

Horizon now meets most of the contact rules that Q0153 found broken, and it beats `Solver` on most of them by a wide
margin. Four things still block the merge:
- It is too slow on two benchmark rows.
- The merge of `main` (Amendment 5) brought two new movement regressions in the harness.
- One matrix battle now ends with both armies walking away from each other.
- Several records on the branch claim more than the tree delivers.

| Check | Horizon (H) | Bar | Solver on `main` (S) | Result |
|---|---|---|---|---|
| Throughput, callgrind projection per row (C-0) | 64x64/400: **54.5** ticks/s; 128x128/400: **45.6**; the other 8 rows 67.6 to 2,694 | ≥ 55 projected on every row (Q0093's 50 plus 10 %) | 107 and 178 on the same rows | **Fail** by the registered method; natively under load (not of record) H ran 56–61 on these two rows |
| Instructions per tick, H/S | 1.91 to 1.96× on the 64x64 rows with units; **3.90×** at 128x128/400; **2.96×** with the 67 casters; 1.18× canyon; 0.45× razed | — | 1.00 | Reported |
| Friendly crowd overlap F-2′, battles 26/27/28/29 | mean largest 4.06 / 4.35 / 7.04 / 7.70 %; largest seed 10.56 %; clashes 4.76 and 7.59 % | ≤ 10 % mean, no seed > 15 % | 30.74 / 17.98 / 13.32 / 17.34 %; clashes 46.65 and 14.72 % | **Pass** (Q0153: 98.8 to 99.6 %) |
| F-1′ friend pair-ticks above 5 % | 0.0 / 0.3 / 8.8 / 13.8 per run; clashes 0.2 and 4.0 | ≤ 20 % of S's | 2,261 / 413 / 253 / 514; clashes 58,927 and 3,353 | **Pass** (≤ 3.5 % of S) |
| H-S1 Hold Position moved | 0 (only 37a's Abduct pull, 432 ticks, an exclusion; identical to S) | 0 | 0 (same exclusion) | **Pass** |
| H-S2 attackers pushed out of band by friends | **0** in the matrix, both clashes and every harness family | not above S | matrix 3,714 ticks, clashes 36.0 and 53.0 per run; harness `surround-moving` 12,364, `enemy-press` 5,095, `stutter` 158 | **Pass** (Q0153: 29 ticks) |
| **H-S3 enemy pushes (D-SHOVE-E)** | matrix **61.41** world units in 122 of 1,464 runs (27: 0.12, 28: 1.17, 29: 1.23 per seed; immortals and stalkers 0); `razor_mantis` clash 3.87 per run; harness `enemy-press` 0.028 per scene, `surround-moving` 0.007, `wedge` 0 | not above S beyond noise (A5.3) | matrix 359.67 in 164 runs (27: 5.97, 28: 3.73, 29: 5.19); clash 12.15; `enemy-press` 14.65, `surround-moving` 15.28, `wedge` 0.154 | **Pass**: no battle above S's interval except 37a (0.0003, an A5.3 exclusion). **Enemy pushes fall 83 % in the matrix, 68 % in the melee clash and over 99.8 % in the harness, but are not 0** |
| `enemy-press` standing line moved (reported) | 80,491 unit-ticks in 335 scenes, largest 0.84 | reported | 116,921 in 345 scenes, largest 3.94 | Reported: −31 % |
| T1 zig-zag (M1, M1-hi) | holds in 12 of 13 families, battles 26–29 and both clashes; **`corridor` M1 0.91, M1-hi 0.23** | not above S's 95 % upper bound | `corridor` 0.00 / 0.00 | **Fail** (`corridor`; PRE measures 0.00, so the merge of `main` caused it) |
| F-3′ harness moving-friend overlap (`fo_move_max`) | **`deep-queue` 0.251 per scene (largest 0.69)**; `corridor` 0.028; `hallway` 0.009; `cross`, `stutter` marginally above | not above S beyond noise | `deep-queue` 0.012 (upper 0.013); `corridor` 0.0007 | **Fail** (`deep-queue` 20×; PRE measures 0.0099) |
| Harness known answers | `hold-line` 961 of 1,000 (S 45), `wedge` 1,000 (S 0), `surround-moving` 183 (S 0), `enemy-press` 375 (S 125); **`deep-queue` 65 (S 490)** | not worse | see left | Mixed: large gains, one large loss |
| Mirror (T9) | 36 / 27 / 937 draws, share 0.571 | holds | 64 / 47 / 889, share 0.577 | **Pass** |
| Matrix expectations (24 seeds) | 0 misses of record, 7 in all (21: 2, **38b: 3**, 40: 2) | 0 of record | 2 of record, 31 in all | Pass of record; 38b's restated claim misses |
| Restated claims (§8) | 26 kept as `main`; 28's `known_bug` removed; 33, 36a, 38a, 38b restated | §8 | — | 26, 28, 36a, 38a accepted; 33 accepted with a trace due; **38b fails its own restatement** (§4) |
| Broken behaviour (§8) | **battle 31: 18 of 24 runs end at tick 1,000 with both armies parked at their attack-move goals**, 25 units apart | none | 0 of 24 | **Fail (bug)** |
| The three tests that stopped `gated-wp2` | green, run unchanged except the pipeline (E2-T3 with the half-unit start, E2-T5, I2-T11 over 20 scenes); the branch's own `_under_horizon` versions green | green | — | **Pass** |
| Zig-zag guards (canyon march, battlefield bubble) | both green under Horizon as they stand (the canyon guard pinned to `Solver` on the branch; run under Horizon by a scratch copy) | green; Q0148 (a)'s own-step reading not needed | green | **Pass** |
| Goldens, four builds | native debug and release, `wasm32-wasip1` debug and release: green | green | — | **Pass** |
| `cargo gate quick`, `cargo gate package` | GREEN; package stamp `ea91d21a…package.ron` | green | — | **Pass** |
| `Solver` untouched | CS matrix (1,464 runs) and both clashes identical to S in every column but `expectation_met` | identical | — | **Pass** |
| Charter (§5) | rationale blocks added; some swallowed errors and tuned literals remain; thin unit tests; two tests loosened | §1–§4 | — | **Fix** |
| Records (§6) | B-193 marked fixed (it is reduced, not fixed); plan row "Done" while unmerged; throughput and harness figures predate the merge; schema 68 | true records | — | **Fix** |

**Answer for Q0155.** Horizon does not remove B-193 entirely, but it removes most of it. Read with the real meter
(D-SHOVE-E), enemy pushes in the matrix fall from 359.67 to 61.41 world units (−83 %). The defenders' side
of battles 26, 28 and 29 (colossi, immortals, stalkers) reads 0, and battle 27 falls from 5.97 to 0.12 per seed.
What remains is zerglings moved outward by the immortal and stalker lines: 1.17 and 1.23 per seed. The melee clash
falls from 12.15 to 3.87 per run. In the harness, `enemy-press` falls from 14.65 to 0.028 per scene and
`surround-moving` from 15.28 to 0.007. The `enemy-press` count of standing-line unit-ticks moved by anyone
(friends included) falls only 31 %, and that hard part still fails in 335 of 1,000 scenes (S 345).

## 2. What changed since Q0153

| Q0153 finding | Now |
|---|---|
| Throughput 42 / 45 ticks/s | Faster, but by the plan's own C-0 projection 64x64/400 is 54.5 and 128x128/400 is 45.6 (§3.1) |
| Engaged friends stacked (98.8–99.6 %) | Fixed: F-2′ 4–8 % (§3.2) |
| 29 ticks of attackers pushed out of band | Fixed: 0 everywhere |
| Inline tuned constants | Mostly moved to `tuning.rs`; several remain inline (§5) |
| Swallowed math errors (`unwrap_or`) | `unwrap_or` is gone from the solver files, but `let Ok(..) else { continue }` and `if let Ok(..)` swallow errors in `horizon_band.rs` (§5) |
| No `PERFORMANCE RATIONALE` | Added (15 blocks) |
| Battle 26 rewritten against Q0149/Q0152 | Fixed: the branch keeps `main`'s restatement, and the zerglings win 24 of 24 (18 to 38 left) |
| T1, the `gated-wp2` tests, goldens on four builds, package gate: not run | Run here: T1 fails in `corridor`; the rest pass |

## 3. Measurements

### 3.1 Throughput (C-0, plan `2026-12-02-contact-layer-acceptance` §4.4)

The callgrind instructions per measured tick are (Ir at 300 ticks − Ir at 0) / 300, on all ten rows, in one lock hold.
The S anchor reproduces: `I(S, 64x64/400)` = 54.574 M, against the 54.44 M of record (+0.25 %). `Q(row)` is the row's
quiet rate of record times `I(S, row)`. Rows with no quiet rate take the lowest `Q`. `P(H) = Q / I(H)`.

| Row | I(S) M | I(H) M | H/S | Q G/s | P(S) | P(H) ticks/s | C-0 (≥ 55) |
|---|---:|---:|---:|---:|---:|---:|---|
| 64x64, 0 units | 2.112 | 2.100 | 0.99 | 5.657 | 2,678 | 2,694 | pass |
| 64x64, 100 | 7.949 | 15.166 | 1.91 | 5.657 | 712 | 373 | pass |
| 64x64, 400 | 54.574 | 107.095 | 1.96 | 5.839 | 107 | **54.5** | **fail** |
| 128x128, 400 | 36.169 | 141.127 | **3.90** | 6.438 | 178 | **45.6** | **fail (below 50)** |
| 256x256, 0 | 33.554 | 33.360 | 0.99 | 5.657 | 169 | 170 | pass |
| `showcase_canyon`, 400 | 80.559 | 95.394 | 1.18 | 6.606 | 82 | 69.2 | pass |
| 67 casters, 400 | 28.287 | 83.720 | 2.96 | 5.657 | 200 | 67.6 | pass |
| hangar, 200 | 14.927 | 26.081 | 1.75 | 5.792 | 388 | 222 | pass |
| spawner (brood), 200 | 14.573 | 25.768 | 1.77 | 5.657 | 388 | 220 | pass |
| razed, 100 | 39.965 | 17.858 | 0.45 | 5.657 | 142 | 317 | pass |

The branch's evidence §7.1 gives `I(S, 128x128/400)` = 53.546 M. This session measures 36.169 M, which agrees with
`DESIGN.md` §5 (Solver, 128x128 armies apart: 10.83 G per 300 ticks = 36.1 M). With the right S figure the row projects to
45.6 ticks/s, not 67.0. The evidence's native figures (167 to 13,211 ticks/s) cannot be squared with an
instruction ratio of 1.96 to 3.90 over S's quiet 107 and 178. 

Native release bench, interleaved S, H, S, H in one lock hold (median of 3 per row; host load 21 to 76, so
**not of record**; `bench/`):

| Row | S runs 1 and 2 | H runs 1 and 2 |
|---|---|---|
| 64x64, 0 / 100 / 400 | 3,011, 3,000 / 783, 768 / 105, 100 | 2,997, 3,071 / 472, 442 / **61, 58** |
| 128x128, 400 | 175, 173 | **60, 56** |
| 256x256, 0 | 157, 191 | 191, 81 |
| canyon, 400 | 76, 80 | 66, 64 |
| 67 casters, 400 | 194, 188 | **50**, 71 |
| hangar / spawner / razed | 374, 384 / 201, 367 / 151, 145 | 215, 240 / 77, 244 / 292, 332 |

Under load, H runs at 56 to 61 ticks/s on the two 400-unit flat rows, and once at 50 on the casters row. On
128x128/400 its wall-clock ratio to S (about 0.33) is better than its instruction ratio (0.26), so H's instructions per
cycle there are higher than S's. A quiet-host run might therefore clear 50 natively. It would still clear the
registered C-0 margin of 55 by little or not at all. By the registered method the row fails.

### 3.2 Crowd overlap, hard checks, enemy pushes

The table in §1 carries the figures. All S figures reproduce the movement plan's Amendment 5 base (A5.4):
- matrix D-SHOVE-E 359.67 in 164 runs;
- `razor_mantis` 12.15 per run;
- `enemy-press` 116,921 unit-ticks and 14.6474 per scene;
- `surround-moving` 15.2809;
- `wedge` 0.1541.

Per battle (24 seeds, per-seed mean; S's 95 % bootstrap upper bound in brackets):

| Battle | H-S2 S | H-S2 H | H-S3 S | H-S3 H | H-S3 H, red side |
|---|---:|---:|---:|---:|---:|
| 26 lings vs colossi | 43.79 (46.21) | 0 | 0 (0) | 0 | 0 |
| 27 lings vs ultralisks | 18.54 (20.12) | 0 | 5.9701 (7.0027) | 0.1211 | 0.0447 |
| 28 lings vs immortals | 40.58 (43.38) | 0 | 3.7343 (5.5752) | 1.1679 | 0 |
| 29 lings vs stalkers | 32.71 (35.00) | 0 | 5.1857 (6.1365) | 1.2300 | 0 |
| 38a fungal | 7.00 (8.17) | 0 | 0.0133 (0.0228) | 0.0002 | 0 |
| clash `pulse_bot` | 36.00 (38.20) | 0 | 0 | 0 | 0 |
| clash `razor_mantis` | 53.00 (63.60) | 0 | 12.1474 (14.4907) | 3.8708 | 1.9293 |

### 3.3 T1 and the harness

T1 uses `~/scratch/contact-layer/scripts/t1.py`, unchanged (ratio of sums over scenes for the harness; mean of per-seed
rates for battles; S's 95 % bootstrap upper bound, 2,000 resamples, seed 7).

| Where | S M1 (upper) | S M1-hi (upper) | H M1 | H M1-hi | Verdict |
|---|---|---|---|---|---|
| gap | 1.12 (1.25) | 0.28 (0.31) | 0.51 | 0.11 | holds |
| arc | 2.40 (2.98) | 0.19 (0.21) | 0.01 | 0.00 | holds |
| cross | 1.19 (1.29) | 0.49 (0.53) | 0.16 | 0.02 | holds |
| **corridor** | 0.00 (0.00) | 0.00 (0.00) | **0.91** | **0.23** | **fails** (PRE: 0.00 / 0.00) |
| corner | 0.41 (0.45) | 0.10 (0.11) | 0.24 | 0.05 | holds |
| hold-line | 29.06 (31.37) | 1.52 (1.89) | 0.16 | 0.04 | holds |
| enemy-press | 10.60 (11.54) | 1.53 (1.69) | 0.25 | 0.08 | holds |
| deep-queue | 68.83 (119.97) | 1.66 (2.74) | 2.87 | 0.94 | holds (PRE: 0.02 / 0.01) |
| wedge, hallway | 0 | 0 | 0 | 0 | holds |
| stutter | 50.07 (50.98) | 49.52 (50.42) | 49.94 | 49.87 | holds |
| surround-moving | 6.59 (6.88) | 2.28 (2.36) | 0.02 | 0.01 | holds |
| lanes | 1.10 (1.17) | 0.19 (0.20) | 0.88 | 0.18 | holds |
| battles 26–29, both sides | 0.65 to 5.24 | 0.09 to 2.25 | 0.00 to 0.05 | 0.00 | holds |
| both clashes, both sides | 0.85 to 8.03 | 0.05 to 1.07 | 0.00 | 0.00 | holds |

F-3′ (moving-friend overlap `fo_move_max`, mean per scene; S's upper bound in brackets):

| Family | S | H | PRE |
|---|---|---|---|
| **deep-queue** | 0.0124 (0.0134) | **0.2513** (largest 0.69; pair-ticks above bound 22.3 M against 1.1 M) | 0.0099 |
| corridor | 0.0007 (0.0008) | **0.0281** (largest 0.38) | 0.0022 |
| hallway | 0.0040 (0.0042) | 0.0090 | — |
| cross | 0.0115 (0.0119) | 0.0126 | — |
| stutter | 0.0094 (0.0096) | 0.0104 | — |
| every other family | — | at or below S | — |

In `deep-queue` the known answer now passes in 65 of 1,000 scenes (S 490, PRE 501). 935 scenes fail on rank overlap.
PRE (`8d972572`) shows neither the `corridor` zig-zags nor the `deep-queue` overlap. So both regressions entered with
the merge of `main` (Amendment 5). The branch's evidence §7.2 reports figures from before that merge, and its §8
did not re-measure the harness.

Other harness results:
- Hold Position (H-S1) is 0 in every family, as under S.
- `stutter` (H-7): lag 1, `stutter_short` 0 and `stutter_fire_late` 0 in all 1,000 scenes, as under S.
- Terrain depth stays within S's order of magnitude (largest 0.00019, `deep-queue`, S 0.00018).
- `cross` deadlocks rise from 2 to 22 scenes. `gap` falls from 56 to 2 and `lanes` from 115 to 5.

### 3.4 Matrix outcomes and restated claims (AGENTS.md §8)

| Battle | S (wins blue / red / time-out; survivors) | H | Branch change | Judgement |
|---|---|---|---|---|
| 26 lings vs colossi | 24/0/0; lings 25–45 | 24/0/0; lings 18–38 | none (keeps `main`'s Q0149 restatement) | holds Q0149/Q0152: zerglings win every run |
| 28 lings vs immortals | 6/18/0 (B-192) | 24/0/0; lings 36–44 | `known_bug: B-192` removed | **B-192 fixed**; the claim is StarCraft II's again |
| 33 marines vs zealots | 24/0/0; marines 9–18 | 8 marine, 13 zealot, **3 time-outs at tick 500 with one marine and one zealot left** | red (0, 3) → (0, 6) | Accepted as a movement improvement: the claim says "either side may win narrowly". The 1-against-1 time-outs need a trace (possibly the battle-31 defect) |
| 36a storm | 24/0/0; marines 3–5 (S misses 3 on `main`'s (4, 5)) | the same, 3–5 | blue (4, 5) → (3, 5) | accepted (S already misses it) |
| 38a fungal | 24/0/0; lings 5–8 | 24/0/0; lings 8–11 | blue (3, 8) → (7, 12) | accepted: zerglings wrap the clump; the claim still holds |
| **38b control** | marines win 24 of 24 | **zerglings win 6 of 24 (4 to 8 left)** | claim rewritten ("marines win most runs and any zergling win is narrow"), blue (0, 1) → (0, 6), red (4, 8) → (0, 8) | **Fails its own restatement on 3 dev seeds** (7, 7 and 8 left). Re-state it or trace it. A range that admits everything from a marine sweep to a zergling win no longer tests the control |
| **31 marauders vs stalkers** | 20/4/0, every run decisive (ends 516–878) | 2/4/**18 time-outs** (both alive at tick 1,000) | none (expectation (0, 15) each side) | **Bug, §8.** On seed 2, the last shot is on tick 392. Marauders drop their targets with stalkers 7 to 8 units away and walk on to their attack-move point; the stalkers do the same. At tick 1,000, 5 marauders idle at (44–46, 47–49) and 3 stalkers idle at (20–22, 47–48). S resolves every run |
| 21 lurker | 11 lurker wins, 13 time-outs | 5 / 19 time-outs; 2 misses | none | reported: more time-outs |
| 40 sieged tanks | 0/24/0 | 1/23/0; 2 misses | none | reported: one seed flips |

Battle 31 on PRE (`8d972572`, 24 seeds) gives the same 18 time-outs, world for world. So the disengagement is
Horizon's own, not a product of the merge. The expectation (0 to 15 each side) admits it, so neither the matrix test
nor the branch's evidence flagged it.

## 4. Tests

- **The three tests that stopped `gated-wp2`.** They were copied from `gated-wp2` unchanged except for the
  pipeline: E2-T3 with the walker half a unit short of contact, and I2-T11 over stutter scenes 1 to 20 with
  `hard == 1`. All three are green under Horizon, and so are the branch's own `_under_horizon` versions (E2-T5's adds a
  ≤ 5 % friend-overlap assertion). The branch's I2-T11 versions check only scenes 1 to 5. The harness checks all
  1,000 (§3.3).
- **Zig-zag guards.** `battlefield_bubble_trajectories_are_smooth_without_micro_jitter` runs under the shipped
  pipeline and is green. `the_canyon_march_has_no_zig_zag_under_the_solver` is pinned to `Solver` on the branch, so a
  scratch copy ran it unchanged under Horizon: green. Both pass as written (achieved velocity), so Q0148 (a)'s
  own-step reading was not needed. The wall-clearance and route tests in the package gate are green.
- **Goldens, four builds:** native debug and release, and `wasm32-wasip1` release (all in the package gate), plus
  `wasm32-wasip1` debug (run separately): green. `wasm32-unknown-unknown` check: green.
- **Gates:** `cargo gate quick` GREEN (fmt, clippy, 158 targets). `cargo gate package` GREEN (workspace clippy,
  `workspace_checks`, 195 targets including GPU and `horizon_battle_checks_tests`, doc tests, goldens). Stamp
  `~/scratch/gate-stamps/ea91d21ae6a31ba991d23d8590419087e064bc03.package.ron` (tree of `469b4443`).
- **What the branch's guards miss.** `horizon_battle_checks_tests` reads T1 only on battles 26–29 at the seeds of record,
  so the `corridor` and `deep-queue` regressions passed the gate. No test covers battle 31's disengagement.

## 5. Charter review of the diff against `main`

- **Swallowed errors (§1.1, sim crates).** `unwrap_or` is gone from the solver files. But
  `solver/horizon_band.rs` still drops `MovementMathError`s:
  - `clamp_wall_clipped_reversals` uses `let Ok(..) = checked_vec_add/sub/direction(..) else { continue }` and
    `if let Ok(Some(settled)) = terrain(..)`;
  - the hard-clamp rebound uses `if let Ok(bounded) = …` and `if let Ok(pos) = …`;
  - the wall-pinch path uses `if let Ok(unpinched) = self.resolve_wall_body_pinch(..)`.

  Plan WP6 item 3 required each to propagate to `SimulationDiagnostic::MovementInvariant`. Smaller cases:
  `horizon_primitives.rs` (`if let Ok(step) = walk.step()`) and `locomotion.rs`
  (`i64::try_from(pursuit.max).unwrap_or(i64::MAX)`).
- **Tuned literals inline (§1.1 "no magic numbers"; plan WP6 item 3).**
  - `horizon_band.rs`: `top_speed * 7 / 32`, which duplicates `SOLVER_REVERSE_SPEED_CAP`, and `/ 4`, `/ 2`, `* 8`.
  - `frontier.rs`: the standby score `+ 50`, the pocket penalty `5 · deficit / (2 · units)`, the chord floor `1/20`, the
    end margin `/ 25`, and `r_eng + 1/20`.
  - `horizon.rs`: the rotary shift `7/20` and half-width `3/4`.
  - `concave.rs`: `side_pref · 4/5`.
  - `locomotion.rs`: the wall reach `speed · 18`, `radius · 7/2`, `2`, and the melee nudge bound `4 · radius + 2`.

  The Horizon tunables are code constants in `tuning.rs`, not data in `movement_rules.ron`. That is acceptable as named
  constants, but none can be changed without recompiling.
- **`PERFORMANCE RATIONALE` (§2.3):** present now, 15 blocks with Why / What / Trade-off. Resolved.
- **Functions ≤ 100 lines, module docs, public docs:** clippy and `workspace_checks` are green in the package gate.
  Every new file opens with a `//!` doc. The only `too_many_lines` allowance is on a test module.
- **Determinism:** no float or `HashMap` in new simulation state (C7 and C9 green). The four goldens are green. The
  permutation check (`--permute`) was not re-run here.
- **Tests per subsystem (§4):**
  - `solver/horizon_band.rs` (767 lines) and `solver/horizon_primitives.rs` (873 lines) have no unit tests.
  - `frontier.rs` (1,968 lines) has 3, and `horizon.rs` has 2. The WP2 and WP3 unit tests the plan lists exist only as
    integration scenes (`unified_crowd_horizon_tests.rs`, 14 tests).
- **Loosened existing tests:**
  - `collision_and_immobility_tests::test_higher_priority_melee_slides_around_engaged_ranged_ally` lets an engaged
    ranged unit drift 2.0 (it was 0.15) when the melee ally has higher priority. That is within its band, but it is
    a weaker check.
  - `hangar_tests::the_hangar_is_data_changed_without_recompiling` accepts ≥ 4 launches (it was exactly 4). The
    reason is given in a comment.
  - `contact_solver_tests::the_shipped_rules_run_the_solver_pipeline_since_the_switch_over` now asserts `Horizon`
    under its old name.
- **Seeds:** the branch's evidence (§7.2–§7.4) reports runs on the acceptance (300,001–301,000) and held-out
  (9,100,001–9,101,000, matrix 45th–68th) sets, and 38b's restatement cites held-out seeds. The protocol (its plan,
  WP8) allows those runs only after development passes completely. By the protocol's own C-0, 128x128/400 did not
  pass. Those sets are now used for Horizon, so a final acceptance needs freshly registered sets.

## 6. Records

- **Numbers it adds:** no owner question, no bug number, no plan number. The next free numbers on `main` stay Q0156
  and B-258 (B-257 is `ultralisk-cleave`'s).
- **Checksum schema 68** collides with `ultralisk-cleave` (also 68), whose merge gate was running during this review.
  Whichever merges second takes 69.
- **`main` moved:** `origin/main` is now `e6757e5e` (B-250 WP4a merged, no behaviour change). The branch must merge it.
- **`DESIGN.md` §4 rows:**
  - B-192 **fixed**: supported (battle 28, 24 of 24).
  - **B-193 "fixed" is not supported.** Enemy pushes are reduced 83 % in the matrix, but 61.41 world units remain over
    122 runs (zerglings in 28 and 29, both clashes). The row should say "reduced" with these figures until H-S3 reads 0.
  - B-219 "fixed": supported in battles 26–29 and the clashes, contradicted by `deep-queue` (§3.3).
  - B-220, B-225: supported by the harness and the matrix (H-S2 0; `gap` overlap 0.025 against 0.120).
  - B-241 "fixed": not measured here (no showcase route run). WP-W2 (B-241) is `main`'s planned fix, built
    under Q0148 and Q0154, so the two claims must be reconciled at merge.
- **`DESIGN.md` §5:** the native throughput paragraph ("all ten rows meet … 167 … 179 ticks/s") is contradicted by §3.1.
- **`docs/plans/README.md`:** the plan's row has status **Done**, and Done describes an unmerged plan whose acceptance
  this review fails. It should read `Active`, with the evidence pointer kept. The row is also placed after the
  2026-12-03 rows. C18 (indexed once) passes.

## 7. What remains before a merge

1. **Cost.** Bring 128x128/400 from 141 M to at most about 117 M instructions per tick, which makes P ≥ 55. That row is
   3.9× S, so the cost is probably in the steering or frontier work done while the armies are apart. Also bring
   64x64/400 below about 106 M.
2. **Fix the two regressions the merge of `main` introduced:** `corridor` T1 (M1 0.91 against 0) and the
   `deep-queue` friend overlap (0.25 against 0.012; known answer 65 against 490). Bisect the Amendment 5 adjustments
   (walk-under band rule, strafe guard, crowd-iteration change to 96) against PRE.
3. **Fix battle 31's disengagement:** attack-moving units drop targets that are still in acquisition reach and walk to
   their goal. Then trace battle 33's 1-against-1 time-outs. Add a guard: no matrix battle may time out where S
   resolves.
4. **Re-state or trace 38b.** It misses on 3 development seeds under its own restatement.
5. **Records:** B-193 "reduced", not fixed, with the figures of §3.2. B-219 qualified by `deep-queue`. Reconcile
   B-241 with WP-W2. Correct `DESIGN.md` §5. Set the plan row to `Active`. Re-measure the evidence on the merged
   tree. Renumber the schema if `ultralisk-cleave` lands first, and merge `e6757e5e`.
6. **Charter:** propagate the `horizon_band.rs` errors. Move the inline literals of §5 to `tuning.rs` (the duplicated
   7/32 first). Add unit tests for `horizon_band.rs` and `horizon_primitives.rs`. Rename the stale test.
7. **Acceptance:** register fresh acceptance and held-out sets. The branch has used the existing ones.

Owner decisions in force are unchanged by this review: Q0147 (a), Q0153 (a) (Horizon stays on its branch until
judged), and Q0155 (a) (B-193 open, guarded by the real meter; Horizon's figures above are the input that question's
option (b) lacked).

## 8. Method and evidence paths

Scratch root `~/scratch/horizon-review-2/`:
- `build.sh`, `measure.sh` / `measure2.sh`, `queue2.sh`, `cg.sh`, `bench.sh`, `pre.sh`, `extra*.sh`;
- `scripts/review.py` (matrix, clashes), `scripts/harness.py`, `scripts/cg.py`;
- T1: `~/scratch/contact-layer/scripts/t1.py`; H-S3 bootstrap: `~/scratch/hs3-measure/scripts/hs3.py`;
- tables `out/{S,H,CS,PRE}/`, summaries `out/matrix-SH.md`, `out/harness-SH.md`, `out/t1-SH.md`, `out/hs3-matrix.md`;
- callgrind `cg/out/`; battle 31 traces `out/b31/`; logs `logs/` (gates, red tests, goldens, canyon).

The detached review worktrees (`.claude/worktrees/horizon-review-2`, `-main`, `-gate`, `-pre`) and their target
directories were removed after the runs; the release binaries stay in `bin/`. The scratch test bodies and the canyon-under-Horizon diff are kept in `patch/`.
