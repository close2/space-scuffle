# Fourth review: `horizon-fix` at `8bcefaa6` (is it merge ready?)

- **Date:** 2026-12-02
- **Reviewer:** an agent that built no package of this plan (plan `2026-11-28-unified-crowd-horizon` §11.6 `WP20`
  item 4, §14.13 step 2).
- **Reviewed:** branch `horizon-fix` at `8bcefaa6` (`WP21` and Stage A′, with the orchestrator's rulings). The diff
  base is `origin/main` `196c5efa`, which is also the merge base, so a merge is clean.
- **Earlier reviews:**
  - [third review](../reviews/2026-11-30-unified-crowd-horizon-third-review.md) (NOT READY on `3cc363b0`; its table
    is re-run in §2);
  - the re-review of `469b4443`;
  - Q0153.
- **Arms.** Every arm was rebuilt from source for this review; no figure of `WP20`, `WP21` or Stage A′ is reused.
  - **S** is `Solver` on `main` `196c5efa`, with `main`'s binaries and catalog.
  - **H** is `8bcefaa6`'s binaries with the branch catalog (`pipeline: Horizon`).
  - **CS** is H's binaries with the branch catalog switched to `pipeline: Solver`.
- **Seeds: development only.**
  - Harness 1–1,000 (13 families and the mirror), with `--permute 7` for H.
  - Matrix: 24 seeds per battle (`--seeds 20`). Clashes: `--seeds 4`.
  - XD 7,000,001–7,010,000 (`stutter`, `deep-queue`, `corner`, `enemy-press`), and the 3,358 `corner` `w=3; r=1`
    scenes of 7,010,001–7,100,000.
  - Not played: HZ-B2, HZ-C2, HZ-A, HZ-H, HF, HE, HC, HA–HD, Amendment 6's Stage B/C sets and 500,001–500,016.
- **Lock and load.** Every measurement ran inside one `~/scratch/gate.lock` hold. The host was shared (1-min load
  14–33). Cost is judged by callgrind instruction counts, as in reviews 2 and 3.
- **Scratch:** `~/scratch/horizon-fix/review4/`.
  - `scripts/`: `build.sh`, `measure.sh`, `queue.sh`, `cg.sh`, `acc.py`, `mat.py`.
  - The third review's own `review.py`, `harness.py`, `outcomes.py` and `cg.py`, and `t1.py`, were used unchanged.
  - Outputs are in `out/{S,H,CS}/`, with the summaries `out/*.md` and `out/agg-SH.txt`.

## 1. Verdict: READY WITH NOTES

- **The third review's blocker is resolved in the sense the orchestrator restated, and it is honestly recorded.**
  - Battle 27's zerglings now engage at 0.176 and strike 17.2 per 1,000 unit-ticks, against 0.073 / 7.1 on
    `3cc363b0`. `Solver` reads 0.222 / 20.5 (both measured the third review's way, from the matrix columns).
  - The remaining gap is B-265: part of it comes from the owner's contact rules, and the rest is unlocated.
  - The `WP18` guard (its own trace metric) passes in the package gate.
- **Every other row of the third review's table passes or is recorded** (§2).
- **Every acceptance row of Amendments 8–10 reproduces on my rebuilt binaries**, except as §3 notes. My H harness
  CSVs are byte-identical to Stage A′'s, so their figures are reproducible.
- **`Solver` is untouched on the matrix and clashes, but not on the harness.**
  - The matrix and both clashes give CS = S.
  - The harness gives CS ≠ S in `gap`, `corner` and `lanes` (233, 366 and 295 scenes), through the D-A3 port in
    `sim_map`. That contradicts S-H7's literal text. It is recorded in the evidence but not reconciled with S-H7
    (finding S2).
- **Nothing found is a blocker.** Four should-fix items:
  - S1: `held_by_terrain` now means "held by anything" for five consumers;
  - S2: the S-H7 exception;
  - S3: stale `DESIGN.md` §5 cost table;
  - S4: an unrecorded `surround-moving` give-up regression.

  They can land before the final check (HZ-B2/HZ-C2) without changing behaviour, except S1 if it is fixed rather
  than documented. If S1 changes code, the development rows must be re-measured before the final check.
- **The package gate on this tree was RED.** Two client GPU tests (`status_gpu_tests`, `skirmish_match_tests`) timed
  out waiting for `/run/lock/gpu.lock`, which another user's process held (PID 2009133, `pdf-viewer-postmerge`). Both
  passed on rerun.
  - The gate records them as FLAKY, and a flake is not green.
  - Every `sim_*`, `gate` and `workspace_checks` target passed, including all Horizon tests, the guards, the goldens
    (native debug and release, `wasm32-wasip1` release), the `wasm32-unknown-unknown` check and the charter checks.
  - The tree needs a green stamp before the push (charter §4.3). The failures are environmental, not the branch's.

## 2. The third review's table, re-run on `8bcefaa6`

| Check | Horizon (H, `8bcefaa6`) | Bar | Solver (S, `196c5efa`) | Result |
|---|---|---|---|---|
| **1. Throughput, C-0 callgrind projection, 11 rows** | lowest: `showcase_canyon` **55.7** (118.540 M/tick), `64x64/400` 70.6, casters 97.2; `128x128/400` 168.6 | ≥ 55 on every row (owner: 54 acceptable) | canyon 81.8, `64x64/400` 107.9 | **Pass**, 1.3 % above the bar on the canyon row (was 67.5 on `3cc363b0`) |
| Instructions per tick, H/S | 0.36–1.53×, casters 2.06×, canyon 1.47× | reported | 1.00 | reported (casters down from 3.34×) |
| **2a. T1 zig-zag (M1, M1-hi)** | holds in all 13 families, battles 26–29 and both clashes; `corridor` 0.00 / 0.00, `deep-queue` 0.00 / 0.00, `enemy-press` 0.26 / 0.07 | not above S's 95 % upper bound | `corridor` 0.00 / 0.00 | **Pass** |
| **2b. F-3′ moving-friend overlap (`fo_move_max` mean)** | `deep-queue` 0.0121 (S upper 0.0134); `corridor` 0.0030, `hallway` 0.0090, `cross` 0.0126, `stutter` 0.0101 | not above S beyond noise | `corridor` 0.0007 (upper 0.0008), `hallway` 0.0040 (0.0042), `cross` 0.0115 (0.0119), `stutter` 0.0094 (0.0096) | **Partly**, as before. `corridor` is 4× S and `hallway` 2× S, at 0.3 % and 0.9 % absolute. No registered bar; per-family maxima are all below S's except `corridor` 0.029 / 0.010 and `hallway` 0.026 / 0.010 |
| **2c. `deep-queue` known answer** | **724** of 1,000 | not worse | 490 | **Pass** (was 501) |
| **3a. Battle 31** | 0 time-outs; 16 / 8 / 0; ends ticks 427–824 (mean 568) | none broken | 20 / 4 / 0 (mean 638) | **Pass.** The split is recorded as a minor deviation (`DESIGN.md` §4) |
| **3b. Battle 33** | 15 / 8 / 1 (seed 1 undecided) | traced | 24 / 0 / 0 | recorded as a minor deviation; seed 1 is on the guard's list |
| **3c. General time-out guard** | exists (`horizon_guard_tests.rs` `no_battle_times_out_under_horizon_where_solver_resolves_it`), green; my matrix finds exactly its 18 runs (21 ×10, 38b ×7, 33 seed 1) | guard | — | **Resolved** |
| **4. 38b** | marines hold 4–8 on 24 / 24, the caster alive (undecided by the column's rule), no zergling left | restated claim | 0 / 7 / 17 | **Pass** |
| 5. Charter | both swallowed errors of review 3 now report (`horizon_primitives.rs:165`, `:193`; `horizon_pass.rs:681`); the literals moved to `tuning.rs`; the 1/1 ratio deleted; WP9 values adopted | §1–§4 | — | **Pass with notes** (§4: S1, N1–N6) |
| 6. Records | B-265–B-273, the deviations note, Q0162's resolution | true records | — | **Partly**: `DESIGN.md` §5 is stale (S3); `surround-moving` give-ups are unrecorded (S4); the XD `corner` "S" figure is mislabelled (N7) |
| 7. Fresh final-check sets | HZ-B2/HZ-C2 (700,001–701,000; 9,500,001–9,501,000; matrix 261st–308th; clashes 501–505 / 601–605) registered in `0bdd1ebb` before `WP21`; `git grep` over 185 refs finds them only in this plan | registered before use, fresh | — | **Pass** |
| F-2′ friend overlap, 26–29 | mean largest 4.10 / 5.07 / 6.48 / 6.50 %; largest seed 10.24 %; clashes 6.58 / 6.02 % | ≤ 10 % mean, no seed > 15 % | 30.74 / 18.03 / 13.32 / 17.34 % | **Pass** |
| F-1′ friend pair-ticks above 5 % | 0.0 / 0.8 / 5.2 / 6.1 per run; clashes 10.0 / 0.8 | ≤ 20 % of S | 2,261 / 464 / 253 / 514 | **Pass** (≤ 2.1 % of S) |
| H-S1 Hold Position moved | 432 (37a Abduct, as S); harness 0 | 0 | 432 | **Pass** |
| H-S2 attackers pushed out of band | **0** in the matrix, both clashes and every harness family | not above S | matrix 4,257; `surround-moving` 12,364; `enemy-press` 5,095 | **Pass** |
| H-S3 enemy pushes | matrix + clashes 74.54 in 138 runs (27: 0.57/seed, 28: 0.98, 29: 1.00); `razor_mantis` 2.45/run; `enemy-press` 0.024/scene | not above S beyond noise | 514.78 in 169 runs; clash 12.15; `enemy-press` 14.65 | **Pass** (−86 %). Only 37a is above S's interval (0.0003, the A5.3 exclusion). Not 0, so B-193 stays open |
| Mirror (T9) | 30 / 37 / 933, 0.448 [0.335, 0.566] | holds | 64 / 47 / 889 | **Pass** |
| **Target churn**: battle 27 zergling engaged share / strikes per 1,000 unit-ticks | **0.176 / 17.2** | not broken (charter §8); restated floor 0.1768 / 17.62 (guard metric) | 0.222 / 20.5 | **Recorded (B-265).** The guard passes on its trace metric. Read the third review's way (matrix columns), H is 0.4 % / 2.5 % below the guard's floor figures. The two metrics differ (live vs all unit-ticks), so this is not a guard failure; but a later package should cite which metric the floor is (N8). Battle 26: 0.331 / 27.9 against S 0.310 / 26.2, above S |
| Battle 26, 28, 29 | 24 / 0 / 0 each; 28 is B-192 fixed | — | 24/0/0; 6/18/0; 24/0/0 | **Pass** |
| Matrix expectations | 0 misses of record; 4 over all seeds (16b ×2 as `main` restated, 40 ×2) | 0 of record | 2 of record, 33 in all | **Pass** |
| Horizon test files | `horizon_guard_tests` (1,540 s), `horizon_battle_checks_tests`, `horizon_pocket_tests`, `horizon_wp21_tests`, `unified_crowd_horizon_tests`: PASS in the package gate | green | — | **Pass** |
| Goldens, four builds | native debug and release, `wasm32-wasip1` release (package gate), `wasm32-wasip1` debug (this review, §3.4); `wasm32-unknown-unknown` check green | green | — | **Pass** |
| `cargo gate package` | RED: two client GPU tests FLAKY on GPU-lock contention by another user; every simulation target green | green | — | **Re-run needed** for the stamp (environmental) |
| `Solver` untouched (CS = S) | matrix 1,464 rows: 0 differences outside `expectation_met` (3 rows differ in that column only); both clashes byte-identical. Harness: 11 families identical; `gap` (233 scenes), `corner` (366) and `lanes` (295) differ | identical | — | **Partly** (S2) |
| Merge with `main` | `origin/main` `196c5efa` is the merge base | clean | — | **Pass** |

## 3. Acceptance rows of Amendments 8–10, recomputed

### 3.1 Amendment 10 (§14.11 A), development and XD

| Row | Bar | H (`8bcefaa6`) | S (`196c5efa`) | Verdict |
|---|---|---|---|---|
| `stutter` H-7 | 1,000 / 1,000; XD 10,000 / 10,000 | 1,000; 10,000 | 1,000; 10,000 | **pass** |
| `deep-queue` `fo_move_max` worst | ≤ 0.19038 everywhere; XD scenes > 0.145 ≤ 9 | development 0.13544 (412); XD 0.14687 (7,004,056), > 0.145: 1, > 0.19038: 0 | 0.19038 (852); XD 0.19038, > 0.145: 31 | **pass** |
| `corner` | 0 give-ups / deadlocks on development, XD, XD `w=3; r=1` | 0 / 0; 0 / 0; **2 in 2 scenes** (7,010,061; 7,013,232) | —; 30 in 13; **312 in 124** | development and XD pass. The XD `w=3; r=1` row fails as registered and is settled by the B-272 ruling (B-272 open) |
| B-269 | development `enemy-press` scenes > 0.3 ≤ 3; 311 / 632 / 929 / 372 ≤ 0.3 | **4** (59, 146, 472, 874; worst 0.529); 0.251 / 0.040 / 0.189 / 0.049 | 276 scenes; 0.999 / 1.000 / 0.663 / 0.579 | the count fails as registered (4 > 3) and is settled by the `D-H7l` ruling. The traced seeds pass |

### 3.2 Amendment 10 (§14.11 B), broad improvement

- **Harness verdicts (`--aggregate`, H against S).** The 81 T/K/T9 verdicts are identical to Stage A′'s list.
  - `hold-line` T7 "fails" (0.185).
  - `stutter` T1 "fails" on both arms' own figures (49.24 against S 50.07).
  - T8 "fails" with p NaN in every family, as in every stage.
- **Development (H; S's 95 % bootstrap in brackets):**
  - `enemy-press`: done 252 (H's own interval [163, 357]), give-ups 3,186, deadlocked 32,792, answers 513, reversal
    amplitude 3,748.
  - `deep-queue`: done 3,658, give-ups 0, stuck-with-room 122,077, answers 724.
  - `corridor`: done 1,597 ≥ 1,571, give-ups 4 ≤ 29, `rev_amp` 0, none completing nobody.
- **XD (H):**
  - `enemy-press`: done 2,347 (H's interval [2,051, 2,686]), give-ups 29,274, answers 5,257, worst 0.598, 47 scenes
    above 0.3 (S: 3,421; 2,675 scenes above 0.3).
  - `deep-queue`: done 37,018, give-ups 0 (S 36,154 and 1,873).
- **H-3 permutation:** 0 non-identical of 14,000.
- **Not reproduced independently: every "not worse than H" comparison against the pre-`WP21` tree, and the
  per-switch attributions.** I did not rebuild `WP15c`/`7037d534` or the switched prototypes.
  - My point figures equal the recorded F/Stage A′ figures exactly: my H harness CSVs are byte-identical to Stage
    A′'s, file for file.
  - The comparison against H rests on H's recorded figures (evidence §10.12–§10.13), not on my run.
- **B-241 meters (showcases and crowd scenes): not re-run.**

### 3.3 Amendments 8 and 9 (§12.4, §13.8), development

| Row | Bar | H | Verdict |
|---|---|---|---|
| `corridor` in slot | ≥ 1,571 | 1,597 (S 1,636) | pass |
| `corridor` T1, reversals | 0.00 / 0.00, `rev_amp` 0 | 0.00 / 0.00, 0 | pass |
| `corridor` give-ups | ≤ 29 | 4 (in 2 scenes) | pass |
| `corridor` stuck-with-room, M3/M3b excluded | ≤ 4,951 | 14,034 raw (S 2,502) | not reclassified here; the classifier is scratch code of `WP15b`. The raw figure equals the recorded one |
| `deep-queue` in slot / give-ups / T1 | ≥ 3,424 / ≤ 187 / ≤ 119.97, 2.74 | 3,658 / 0 / 0.00, 0.00 | pass |
| `deep-queue` `fo_move_max` | ≤ 0.190 in every scene | 0.135 | pass |
| `deep-queue` answers | ≥ W (71.7 %) | 72.4 % | pass |
| `deep-queue` stuck-with-room, M3/M3b excluded | ≤ 30,389 | 122,077 raw (S 21,968) | not reclassified (as `corridor`); raw is 5.6× S (N4) |
| none completing nobody | 0 / 0 | 0 / 0 | pass |
| `enemy-press` | completions ≥ 257, answers ≥ 51.3 %, give-ups ≤ 3,500, T1 in [0.19, 0.33] | 252, 51.3 %, 3,186, 0.26 | completions 252 < 257 as registered by §13.8. §14.11 re-judged it inside H's interval [166, 364], and `WP21` reports it so. Accepted under §14.11 B's reading |
| C-0 | ≥ 55 | lowest 55.7 | pass |

### 3.4 Other reproductions

- **Callgrind (S and H, one session).**
  - `I(S)` equals `WP20`'s S on every row to the third decimal, so main's crates are unchanged.
  - `I(H)` equals Stage A′'s to ±0.001 M.
- **Goldens.** `wasm32-wasip1` debug (`cargo test -p sim_core --test golden_replay_tests --target wasm32-wasip1`,
  `wasmtime` runner): 4 / 4 pass.
- **CS on the XD `corner` `w=3; r=1` scenes:** 264 give-ups in 112 scenes, byte-identical to the evidence's "S" file; `main`'s S gives 312 in 124 (N7).

## 4. Findings

### Blockers

None.

### Should-fix

- **S1. `D-H7l` silently widens a flag five other rules read.** Severity: should-fix.
  - **The change.** `crates/sim_core/src/movement/solver/horizon_primitives.rs:495–509` now sets
    `held_by_terrain[slot]` whenever the body ended short of half its step, whatever refused it: terrain, the
    enemy limit or the band.
  - **Plan §14.7 scoped the rule to A-2's share transfer.** The same vector is also read in four other places, none
    of which the plan discusses:
    - as `terrain_pinched`'s "held by walls" count (`horizon_pass.rs:615–617`, doc at `:72`), so the pinch cap
      and `D-H7j`'s extension now also fire for crowds held by enemies or bands;
    - as `bound_friendly_horizon_step`'s `near_wall` (`horizon_band.rs:141`, `:200`, `:528`), which changes the
      reversal bound;
    - as the restore-pass skip at `horizon_band.rs:306`;
    - by `horizon_pass.rs:932–933`.
  - **Measured effect.** The tree's measured outputs (matrix byte-identical to H) show this mostly inert on
    development seeds.
  - **What is wrong.** The field's name, its doc (`solver.rs:377–378` was updated, `horizon_pass.rs:72` was not) and
    `B-271`'s description ("at least four held by walls", `DESIGN.md` B-271) are now wrong. This is the kind of
    hidden coupling a teaching codebase should not have.
  - **Fix.** Either:
    - split the flag: `held` for A-2, `held_by_terrain` for the wall logic, with one per-consumer test; or
    - rename it and record the wider reading at each consumer.

    If the split changes results, re-measure the development rows before HZ-B2/HZ-C2.
- **S2. `pipeline: Solver` is not byte-identical to `main`.** Severity: should-fix (records).
  - **Measured.** CS ≠ S in harness `gap` (233 scenes; give-ups 56 → 46), `corner` (366; reversal amplitude 1,553
    → 1,476) and `lanes` (295; give-ups 115 → 121). The cause is D-A3 (`crates/sim_map/src/navmesh/funnel.rs`,
    `depart_from_inside`), a pipeline-independent route rule ported in `WP16`.
  - **Conflict with the plan.** S-H7 (§11.9) says "Any change to `Solver`'s behaviour (CS ≠ S): stop".
  - **Where it is recorded.** The evidence (§10.11, §10.13) records the difference as "as recorded since `WP16`".
  - **What is missing.** No amendment states the exception. §11.5 proposed landing D-A3 on `main` first, which
    would have kept CS = S.
  - **Fix.** Amend S-H7 with the D-A3 exception, or land D-A3 on `main` separately. Either way, state in the merge
    note that `Solver`'s route emission changes.
- **S3. `DESIGN.md` §5's Horizon cost table is stale.** Severity: should-fix (records).
  - **Where.** `DESIGN.md` ~lines 526–540.
  - **What it shows.** `WP10`'s figures: canyon P(H) 66.1, casters 59.3 at 3.35× S.
  - **The built tree.** It reads canyon 55.7 (118.54 M/tick, 1.47× S) and casters 97.2 (2.06×), which this review
    reproduces. The row that now sets the margin is the canyon, at 1.3 % above the bar, after `D-H7j`.
  - **Fix.** Update the table and name `D-H7j`'s cost.
- **S4. `surround-moving` give-ups: H 1,177 in 828 scenes, `Solver` 0.** Severity: should-fix (records).
  - **The figures.** S's 95 % interval is [0, 0]. H's known answer is better (167 against 0). Completion is 0 under
    both arms, by the family's design.
  - **Where it appears.** Plan §12.3 shows it only as H's own trend (1,470 → 1,177), with S as "—".
  - **What is missing.** No bug, deviation or bar covers it.
  - **Why it matters.** A give-up is an abandoned order. Under charter §8 it needs either a trace showing it is the
    right reaction to an unreachable moving ring, or a bug number.

### Notes

- **N1. The new rules are principled.** Their doc comments state the mechanism and a general (StarCraft II or
  geometric) reason, and they add no constant, as the owner asked (Q0162):
  - `D-H7i` (`locomotion.rs:972–1003`);
  - `D-H7j` (`horizon_pass.rs:79–126`);
  - `D-H7l`;
  - `D-H7h` (`frontier/pocket.rs`);
  - `D-H7f` (`frontier/terrain.rs`).

  `D-H7j`'s exact speed-up is sound: an early reject at the radius sum is implied by the dead-band test, which is
  never negative. It is proved by a predicate sweep and checksums.
- **N2. Fitting smells remain in older constants, documented by the scene that motivated them.** They predate the
  owner's Q0162 rule and are not changed by `WP21`. A later clean-up should restate each by mechanism or move it to
  the catalog:
  - `HORIZON_FIRING_LINE_MAX_TURN` ("battle 31's marauders");
  - `HORIZON_CONCAVE_FOCUS_SPAN` ("S01/S02 against battle 31");
  - `HORIZON_ASSIST_CLEAR_MARGIN` ("deep-queue queues and battle 40's ramp crest");
  - `HORIZON_IDLE_PART_SHELL` ("battle 38b's idle caster");

  all in `movement/tuning.rs`. The assist (`engaged_ally_assist_goal`) is honestly recorded as a deviation with no
  StarCraft II source.
- **N3. Inline literals.**
  - `horizon_pass.rs:617`: `>= 64` bodies and `>= 4` held, the pinch trigger `D-H7j` now depends on;
  - `horizon_pass.rs:122`: flat caps `1` / `4`;
  - `frontier.rs:1683`: `SimScalar::ONE / 8` in the spill lower bound.

  Charter §1.1 asks for no magic numbers; these should be named constants with their reason.
- **N4. Queueing replaces stalling at a large raw cost.**
  - **The figures.** `deep-queue` stuck-with-room is 122,077 unit-ticks against S's 21,968 (5.6×), and `corridor`
    14,034 against 2,502.
  - **The reading.** These are classed M3/M3b and ruled "natural queueing" by the orchestrator (plan §13.1).
    `D-H7g`'s exemption (`locomotion.rs:3699–3732`) counts any non-yielding friend in the forward half-plane within
    one step, so a unit behind a friend that never moves never gives up.
  - **Possible conflict with the owner's rule.** `D-H7h` deliberately ignores the in-band nudge the owner's rule
    permits, so a pocket that an allowed nudge would open is left empty. Three `deep-queue` scenes (515, 532, 929)
    hold fewer than their known answer where `Solver` holds more.
  - **Status.** The M3/M3b deviation is recorded honestly in `DESIGN.md` §4. Because it allows less, not more, it
    should be confirmed by the owner rather than by an orchestrator ruling.
- **N5. Bars moved after results, each with a stated reason.**
  - `D-H7l`'s registered count bar (≤ 3) is met at 4 and ruled a pass, because the prototype's 3 included
    `D-H7k`. The reason is sound; the count is 4 against H's 13.
  - B-272's final-check bar became "≤ 2 give-up scenes and ≤ S units" on 2026-12-01, after HZ-H's result (1 scene,
    2 units) was known, and the ruling cites that result. The Poisson derivation from 14,358 development scenes is
    correct (P(≥3 | λ = 0.503) ≈ 1.4 %). "No more units than S" is nearly vacuous, since S gives up in about 3.7 %
    of `w=3; r=1` scenes. The bar is fixed before HZ-B2/HZ-C2 are played, which is what matters.
- **N6. Tests pinned to traced seeds.**
  - `horizon_wp21_tests.rs` checks `D-H7l` only through harness seeds 311, 632, 929 and 372 (`:130–140`), and
    `D-H7j` through XD 7,002,909. They are regression pins of the scenes that exposed the bugs.
  - `D-H7l` has no unit test of `move_body`'s flag in `horizon_primitives.rs`. `D-H7i` and `D-H7j` have unit tests
    (`locomotion.rs` tests, `horizon_pass.rs` tests).
  - Add a constructed `move_body` test.
- **N7. A mislabelled evidence figure (confirmed).**
  - **What it says.** Evidence §10.12/§10.13, plan §14.5 and `DESIGN.md` B-272 give `Solver` "264 give-ups in 112"
    of the 3,358 XD `corner` `w=3; r=1` scenes.
  - **What `main`'s `Solver` gives.** 312 in 124 (my S, `196c5efa`).
  - **Where the 264 comes from.** It is CS: my CS run (branch binary, `pipeline: Solver`) gives 264 in 112, and its
    CSV is byte-identical to `wp21/out/XDc/S.csv`. `corner` is a family where CS ≠ S (S2).
  - **Fix.** Relabel it. No verdict changes; B-272's "H ≤ S" final-check bar should say which `Solver` it means.
- **N8. The battle-27 floor depends on its metric.**
  - The guard's floor (0.1768 / 17.62) is in the guard's live-unit-tick metric.
  - The matrix-column metric of review 3 reads 0.176 / 17.17 on this tree.
  - Name the metric next to the floor in `DESIGN.md` B-265.
- **N9. Production `#[expect(clippy::too_many_arguments)]`: six.** Allowed by clippy and justified by reasons, but
  carrier structs would read better in a teaching codebase:
  - `frontier.rs` (2);
  - `frontier/pocket.rs` (1);
  - `horizon.rs` (3).
- **N10. A garbled doc comment.**
  - `target_acquisition.rs:1274–1277`: `engage_remembering`'s doc begins "Commits an acquired target to `unit`
    according to its front order. [`Self::engage`], and under the horizon pipeline…" (a sentence lost in an edit).
  - `engage` (`:1292`) lost its doc.
- **N11. Owner rules: covered by tests, with one rule not yet met.**
  - **Allies nudge attackers only within their band.**
    - `an_attacker_whose_target_steps_away_is_not_pushed_out_of_its_band_under_horizon`
      (`contact_solver_tests.rs:602`);
    - `horizon_battle_checks_tests.rs` asserts `attack_left_band_ticks == 0` per side and seed on battles 26–29;
    - H-S2 = 0 everywhere in this review;
    - `a_fresh_attack_order_keeps_the_anchor` (`D-H7i`).
  - **Hold Position never moves.**
    - `hold_position_wall_plug_withstands_twenty_four_unit_crush_with_zero_breaches` and
      `movers_part_idle_friends_laterally_while_hold_position_drifts_zero` (`unified_crowd_horizon_tests.rs`);
    - `hold_moved_clean_ticks == 0` in `horizon_battle_checks_tests.rs`;
    - `hold_position_anchors_through_a_fresh_command`;
    - H-S1 432 = S (37a, the Abduct exclusion).
  - **Enemies never push.** The rule is **not met and not proven**. H-S3 is 74.5 over the matrix (−86 % against
    `Solver`), not 0. The guards assert only "not above S" and `shove_e ≈ 0` for ranged defenders in 26/28/29.
    `push_priority_tests.rs` `enemies_never_push` tests the legacy push table, not Horizon. This is honestly open as
    B-193 (and B-273 for `enemy-press`).
- **N12. Charter checks pass** (package gate):
  - no `unwrap` or `todo` added;
  - two `expect`s, both `invariant:`-prefixed;
  - no `let _ =`;
  - no float, `HashMap` or clock in the simulation diff;
  - module docs, `PERFORMANCE RATIONALE` blocks in the C11 format, and functions ≤ 100 lines;
  - C1–C16 green.

## 5. Records checked

- **B-269 / B-270 / B-271 fixed; B-272 / B-273 open.** The figures agree with this review: XD `deep-queue` worst
  0.14687; `enemy-press` 4 scenes above 0.3; `stutter` 10,000; `corner` 2 in 2.
- **B-265 open** with the restated floor.
- **The deviations note.** Its four items are present and honest:
  - the assist "with no StarCraft II rule found";
  - spill-over;
  - M3/M3b;
  - battles 31/33.

  Battle 31 (16/8) and 33 (15/8/1) reproduce exactly.
- **D-H7e** is recorded in plan §11.13 as a deviation from D-H7a's text, and in the deviations note.
- **Missing:** S3, S4, N7, and the S-H7 exception of S2.

## 6. What remains before the final check (HZ-B2/HZ-C2)

1. A green package stamp (re-run; the RED was GPU-lock contention).
2. S1: split or document `held_by_terrain`. If code changes, re-measure the development rows of §3 first.
3. S2: amend S-H7 for D-A3, or land D-A3 on `main`.
4. S3 and S4: update `DESIGN.md` §5, and trace or register the `surround-moving` give-ups.
5. Notes at the orchestrator's discretion. N4's M3/M3b deviation should go to the owner, since it allows less.
