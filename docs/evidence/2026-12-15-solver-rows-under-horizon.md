# Evidence: the `Solver`-only bug rows re-measured under `Horizon` (2026-12-15)

Proposal P-2 of the open-bug survey (`docs/evidence/2026-12-15-open-bug-survey.md`, branch `plan-batch3`, §2.2)
lists 13 rows of `DESIGN.md` §4 measured under the contact solver (`Solver`) or the older steering, with no
StarCraft II 5.0.14 data: B-103, B-144, B-145, B-152, B-158, B-188, B-189, B-190, B-191, B-193, B-220, B-225 and
B-264. `Horizon` is the shipped pipeline. This round measures each row again on `origin/main` `10c7d593` under
`Horizon`, with the row's own harness family, battle trace or test, and no change to code. It classifies each row:

- **(a)** the defect does not appear under `Horizon`: the row is closed with the measurement;
- **(b)** it appears: the row is restated with the `Horizon` figures;
- **(c)** it cannot be measured as written, and the reason is given.

The `Solver` pipeline is still selectable in data. Every figure below was also taken under `Solver` from the same
binary (the control). The control shows whether a meter still reads the recorded `Solver` figure, so a change is the
pipeline's and not the meter's.

## 1. Method

One release build of `sim_core`'s examples on `10c7d593` (scratch copies `sr_movement_harness`,
`sr_matchup_trace`, `sr_route_trace`). The runs were serialised under `~/scratch/gate.lock` in one transient unit.
Scratch outputs are in `~/scratch/solver-remeasure/`.

```sh
# Development range only (seeds 1 to 1,000); no held-out or acceptance range was played.
movement_harness --family <f> --from 1 --count 1000 --jobs 8 --pipeline horizon --out harness-horizon/<f>.csv
movement_harness --family <f> --from 1 --count 1000 --jobs 8 --pipeline solver  --out harness-solver/<f>.csv
#   f = gap, arc, cross, corridor, corner, enemy-press, surround-moving, wedge, hold-line
movement_harness --aggregate solver=harness-solver horizon=harness-horizon        # aggregate.txt
matchup_trace --all-battles --seeds 16 --jobs 8 --out matrix                         # 62 battles × 20 runs
route_trace --scenario scenarios/showcase.ron [--seed <s>] --ticks 3000 --out showcase/s-<s>   # default, 1 to 8
matchup_trace --battle 35_12_vikings_vs_6_colossi --seed 11 --out b35s11
cargo test --release -p sim_core --test second_line_tests --test crowd_edge_tests -- --include-ignored --nocapture
```

Per-scene counts that the aggregator does not print were read from the CSVs by a scratch script
(`scripts/rows.py`, not committed):
- T7's "scenes over" are rows whose larger of `fo_move_max` and `fo_rest_max` exceeds 0.15;
- `shove_e`, `attack_moved_ticks` and `attack_left_band_ticks` are summed over the rows.

The relabelled runs were not played; T8 is not judged here, and no row depends on it.

**Limits of comparison.**
- The 62-battle matrix holds more battles than the one of record when B-103 and B-144 were written. The figure
  over battles 26 to 31 and 35 is also given for those rows.
- The showcase scenario was re-authored since those rows: player 0 now wins six of the nine seeds, and three are
  still in progress at tick 3,000. Its reversal totals are read as the row's measure, not as a paired comparison.
- The 24-seed matrix (4 of record + 20) of B-193's `Horizon` statement was not run. It waited 11 minutes behind
  another agent's package gate and was cancelled. The 20-run matrix (4 of record + 16) is used instead.

## 2. The control: `Solver` on today's tree reads its recorded figures

| Figure (development range) | Recorded under `Solver` | `Solver` today | `Horizon` today |
|---|---:|---:|---:|
| gap M1 / M1-hi | 1.09 / 0.267 | 1.12 / 0.29 | **0.52 / 0.12** |
| arc M1 / M1-hi | 2.36 / — | 0.83 / 0.15 | **0.00 / 0.00** |
| cross M1 / M1-hi | 1.19 / 0.485 | 1.19 / 0.49 | **0.16 / 0.02** |
| corner M1 / M1-hi | — | 0.39 / 0.10 | **0.24 / 0.05** |
| gap give-ups, scenes complete | 50, 97.4 % | 46, 97.8 % | **6, 99.4 %** |
| cross give-ups, scenes complete | 2, 99.8 % | 2, 99.8 % | **22, 99.0 %** |
| corner give-ups, scenes complete | 7, 99.7 % | 0, 100.0 % | **0, 100.0 %** |
| arc give-ups (E1) | 309 | 144 | **0** |
| corridor give-ups (E1) | 20 | 2 | **0** |
| gap scenes with a friend pair > 15 % (T7) | 231 | 231 | **0** |
| corner scenes with a friend pair > 15 % (T7) | 9 | 7 | **0** |
| gap `fo_move_max` mean / max | 12.0 % / 95.8 % | 12.0 % / 95.8 % | **2.45 % / 10.7 %** |
| `enemy-press` `shove_e` per scene | 14.65 | 21.58 | **0.201** |
| `surround-moving` `shove_e` per scene | 15.28 | 31.06 | **0.234** |
| `wedge` `shove_e` per scene | 0.154 | 0.154 | **0** |
| `enemy-press` / `surround-moving` `attack_left_band_ticks` (H-1b) | — | 27,022 / 15,195 | **0 / 0** |

The control reproduces cross, gap T7 and gap overlap exactly, and gap M1 and give-ups within noise. Arc and
corridor read lower than recorded: `Solver`'s ring code has changed since Amendment 17 (B-190's chord is no longer
its only route). `shove_e` reads higher than recorded under both pipelines. The meter was redefined after those
figures were taken (H-S3, plan `2026-12-03-movement-work-on-solver` Amendment 5), so per-scene values are compared
only within this table's last two columns.

## 3. Rows

| Row | What the row measured | `Horizon` on `10c7d593` | Class | Applied |
|---|---|---|---|---|
| B-103 | Crowd-edge step reversals: showcase nine seeds 132 (default seed 8 / 5); matrix of record 4,659 (1,762 proposal-caused); class split R-B / R-C / R-D / walk start | Showcase nine seeds **34** (1 proposal + 33 contact; default seed 1, contact). Matrix of record (62 battles) **4,983**: **292** proposal, **4,691** contact. Battles 26 to 31 and 35: 4,898 (281 + 4,617), almost all in the 100-zergling battles 28 (2,069) and 29 (2,105). Give-ups 0. The class split needs the uncommitted class probe of `~/scratch/crowd-edge-2` (against `76a7ac67`, pre-`Horizon`); the probe was not ported. §4 has the test figures | **(b)** | Restated |
| B-144 | R-E: side flips for a crossing friend (showcase 26, matrix 166) | R-E is a proposal reversal. All proposal-caused reversals are an upper bound: showcase nine seeds **≤ 1**, matrix of record **≤ 292**. The class itself needs the probe. The side rule (`intent.rs`) still runs under `Horizon`: `MovementPipeline::runs_solver` is true for `Horizon` | **(c)** | Note added |
| B-145 | Aim flip (fixed); Viking walk-end residual in battle 35 (6 R-F events of record; seed 11, tick 230) | Battle 35 of record: 9 reversals (2 proposal, 7 contact); seed 11: 4 (2 proposal). The trace of seed 11 shows no chase-end walk at tick 230. Its blue velocity reversals fall at ticks 261 to 277 and 363 to 364, with the battle won by blue with 12 left. Whether any of them is the walk-end class needs the probe | **(c)** | Note added |
| B-152 | Reversals beside rounded obstacles at a narrow gap (F-3 prototype: up to 12 consecutive ticks); showcase with nodes 175 over nine seeds, none above 3 consecutive | F-3's geyser-at-exit layout exists only in that plan's prototype, so it cannot be replayed. The row's own harness family `corner` (a gap mouth bounded by rounded resource footprints) reads M1 **0.24**, M1-hi **0.05** (`Solver` 0.39 / 0.10), with 0 give-ups and 100 % complete. Showcase: 34 reversals over nine seeds, **0 within 1.5 of a node** (closest 2.49). The longest consecutive run is **4 ticks**, mid-canyon at (25.9, 38.4) on seed 1, unit 23, all contact-caused, not beside a node | **(a)** | Closed |
| B-158 | Give-ups with room, narrowed to gap 50 / cross 2 under `Solver` (the rest is B-189) | Gap **6** (99.4 %), cross **22** (99.0 %); see B-189 | **(b)** | Restated, pointing at B-189 |
| B-188 | M1 above T1 (gap 1.09 / 0.267, arc 2.36, cross 1.19 / 0.485) | Gap **0.52 / 0.12**, arc **0.00 / 0.00**, cross **0.16 / 0.02**, corner 0.24 / 0.05: **T1 holds** in every family (≤ 1.0 and ≤ 0.25) | **(a)** | Closed |
| B-189 | Give-ups and completion below T4 (gap 50, 97.4 %; cross 2, 99.8 %; corner 7, 99.7 %) | Gap **6** give-ups, 99.4 % (all six in `w=2; r=0.875` scenes, seeds 165, 237, 325, 481, 568, 738). Cross **22** give-ups in 10 scenes, 99.0 % (all at θ 135°: seeds 63, 71, 237, 254, 410, 420, 503, 560, 623, 895). Corner 0, 100 %. **T4 still fails for gap and cross.** Cross is worse than `Solver` (2) | **(b)** | Restated |
| B-190 | Ring give-ups with room, E1 (arc 309, corridor 20) | Arc **0**, corridor **0** (T4's E1 holds); arc fill 0.937 | **(a)** | Closed |
| B-191 | Friend overlap max above T7 (gap 231 scenes, corner 9) | Gap **0** (max 0.107), corner **0** (max 0.102) | **(a)** | Closed |
| B-193 | Enemy contact moves engaged units; open until D-SHOVE-E reads 0 | Matrix (20 runs each) D-SHOVE-E **53.64** world units in **117 of 1,240** runs; of record 10.75 in 19 of 248. Mostly zergling battles 28 (20.77), 29 (20.67) and 27 (10.84). Red side 0 in battles 26, 28 and 29; battle 27 red 0.097 per seed. Harness `shove_e` per scene: `enemy-press` **0.201** (`Solver` 21.58, −99.1 %), `surround-moving` **0.234** (31.06), `wedge` 0 | **(b)** | Restated |
| B-220 | Terrain-held friend share never resolved: gap `fo_move_max` 12.0 % mean, 95.8 % max | **2.45 % / 10.7 %** (`Solver` today 12.0 % / 95.8 %) | **(a)** | Closed; `Solver` note kept |
| B-225 | Allies move an in-band attacker radially (WP0b's scratch meter, not committed) | H-1b (`attack_left_band_ticks`, the meter the `Horizon` fix used) **0** in `enemy-press`, `surround-moving` and all 1,240 matrix runs (`Solver` 27,022 and 15,195). WP0b's radial meter cannot be replayed. `attack_moved_ticks` counts any displacement, enemy contact and the sanctioned in-band nudge included, so it is not that meter (`Horizon` 1,615,134 / 593,270, max 0.379 / 0.253) | **(a)** | Closed; `Solver` note kept |
| B-264 | Side-rule tangent flips under `Solver` (traced on WP-W2's candidate `8e4a6e5e`, never on `main`), judged by the harness's 1,000-scene zig-zag figures | The judging figures: corner M1 **0.24**, M1-hi **0.05** (`Solver` today 0.39 / 0.10), gap 0.52 / 0.12, cross 0.16 / 0.02: T1 holds. The traced scene needs the unmerged candidate and a seed outside the development range, so it was not replayed. The mechanism, the intent side rule, still runs under `Horizon` | **(a)** | Closed, with the mechanism noted |

## 4. B-103's own tests

The results of `second_line_tests` and `crowd_edge_tests` with ignored tests included are in §4.1. The figure that
matters to B-103 is `no_room_means_waiting_still`: two rear corridor units must stand on at least 95 % of their
ticks. It was 87 and 94.9 % when the row was written.

### 4.1 Results

The fixture worlds of these tests read the shipped movement rules (`pipeline: Horizon`). `crowd_edge_tests`: 9 of
9 pass. `second_line_tests`: 3 pass, and the three ignored B-103 tests fail as their `#[ignore]` reasons expect:
- **`no_room_means_waiting_still`** (corridor): 0 give-ups, 2 of 6 in range. Rear entities 3 to 7 stand on 332 of
  340, 331 of 332, **283 of 324 (87.3 %)**, 309 of 309 and **300 of 316 (94.9 %)** ticks. This is identical to the
  row's figures; the residual reproduces.
- **`no_room_means_no_reversals`** (corridor): 3 reversals (2 proposal, 1 contact), one each for entities 5, 6 and
  7. Identical to the row.
- **`showcase_crowd_edges_do_not_reverse`** (default seed, to tick 2,700): player 0 wins at tick 2,522. Blue has
  1 reversal (contact) and **1 give-up**; red has 0 and 0. The row recorded 8 and 5 reversals with 0 give-ups and
  player 1 winning. The test also fails on the give-up, a new failure.
- `showcase_parked_corner_aim_does_not_flip`, `ranged_block_reaches_the_arc` and
  `walkers_at_the_crowds_edge_do_not_toggle` pass.

## 5. Proposals for the orchestrator

- **Close** B-152, B-188, B-190, B-191, B-220, B-225 and B-264 under `Horizon`. Each row keeps its `Solver` figures
  as history, and says that they hold only if `Solver` is selected in data.
- **Restate** B-103, B-158, B-189 and B-193 with the figures above.
  - B-189's cross give-ups (22, all at θ 135°) are worse than `Solver`'s (2). They are a `Horizon` regression of
    the T4 figure, not a `Solver` row.
  - B-158 is B-189's gap and cross part and could be folded into B-189. This is left to the orchestrator.
- **B-144 and B-145 (c):** their class figures need the reversal-class probe ported to `Horizon`. Until then the
  proposal-reversal bounds (showcase ≤ 1, matrix ≤ 292) stand in the rows. A proposed question, default (a):
  should B-145's Viking residual be folded into B-103's walk-start/walk-end class, and B-145 closed for its fixed
  aim flip? Default (a): fold it and close B-145.
- **A note in place of the `Solver` rows' future** (P-2's alternative): `Solver` stays selectable only for
  comparison, and its figures are not bugs of the shipped game. This round applies that note to every closed row.
