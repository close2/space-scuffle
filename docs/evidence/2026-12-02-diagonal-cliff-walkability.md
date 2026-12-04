# Evidence: Diagonal Cliff Walkability, the Simulation Clipped to the Drawn Diagonal (B-251, Q0139)

Measurements of plan [`2026-12-02-diagonal-cliff-walkability`](../plans/2026-12-02-diagonal-cliff-walkability.md):
the census of WP0, the red runs of every new test, the WP1 proof that the predicate moved without change, and WP2's
green runs (§4), measured worlds (§5), latent proof and re-record (§6), throughput (§7) and four builds (§8), WP4a (§10), and
WP3's review capture and T-K′ figures (§11).
Scratch material (logs, the census probe) is under `~/scratch/diagonal-walk/`; none of it is committed.

## 1. WP0: the census (§7.4)

Base: `main` at `8ee093f1`, branch `diagonal-walk`. The probe (`~/scratch/diagonal-walk/census/diagonal_census.rs`,
run as a temporary `sim_fixtures` example and deleted) counts `GameMap::diagonal_cut` (the WP1 predicate, equal to the
independent rule by T-D2) over every map a measured set builds through its own constructor. Output `census.txt`.

| Measured set | Map | Cuts |
|---|---|---:|
| Golden replays (`golden_replay.ron`, `golden_replay_orders.ron`), the `default_arena` tests | `default_arena` | 0 |
| Showcase, effects showcase, skirmish and default-battle scenarios, the route traces of `measure.sh`, the canyon throughput row, the `sim_core` and `sim_map` tests that load the canyon | `showcase_canyon` | 24 |
| Matchup matrix (`sim_fixtures::matchup::arena`, 61 battles, 3 with terrain regions) | flat 0 plus rectangles | 0 |
| Sandbox (`DEFAULT_SANDBOX_CHECKSUM`), the flat throughput rows, the harness and held-out worlds, `mirror`, the crowd, clash, blocking and route-overlap traces | `GameMap::new` at one level (blocked cells by flags only) | 0 by construction |

- `showcase_canyon`: 24 cut cells, two runs of 12 at threshold 2, all `la 2, lb 1, t_hi 2`; 4 of them on a chunk seam
  (`(24, 15)`, `(15, 24)`, `(47, 40)`, `(40, 47)`), as the plan's §1.5 states.
- **Stop rule 5 holds.** No resource anchor, placed node cell, watchtower or start footprint of either shipped map
  lies on a cut cell, and neither shipped scenario order cell (`(52, 52)`, `(11, 11)`) is one. Map validation of both
  shipped maps reports 0 errors.
- Worlds with 0 cuts are predicted byte-identical by Lemma L-2 and are checked by digest in WP2. The worlds that may
  move are those on `showcase_canyon`.

## 2. WP0: red runs

Every new test was run alone on the WP0 tree (`4a90f380`, the predicate stubbed to `None` for T-D1 and T-D2; every
other test reads the cuts through the independent rule of `crates/sim_map/tests/support/diagonal.rs`, so the stub
does not affect it). Tests that need the clip are `#[ignore]`d with "diagonal-walk WP2" so the gate stays green until
WP2; the guards run. Logs: `~/scratch/diagonal-walk/red-*.log`.

| Test | Where | Result on `main` | Why red (or guard) |
|---|---|---|---|
| T-D1 `the_cut_follows_its_block` | `sim_map::diagonal` unit | red (stub), 8 expectations | the WP0 stub cuts nothing; green in WP1 |
| T-D2 `predicate_matches_the_plan` | `diagonal_walkability_tests` | red (stub): 105 fixture and 24 canyon cuts missing | guard after WP1 |
| T-W1 `no_disc_stands_beyond_the_foot_*` | same | red: fixture 427,665 of 2,784,810, canyon 97,752 of 636,528 centres closer than `r` to the foot stand free; 0 of the 118,650 / 27,120 centres that keep their radius from every wall are refused | the outer corner admits a body |
| T-W2 `no_route_lost_across_diagonals_*` | same | guard, recorded: fixture 501 samples in 21, 21, 21, 46, 87, 105, 105 classes for the seven radii; canyon 128 samples in 1 class each | — |
| T-W3 `routes_and_contact_agree_on_the_clip` | same | red: 387 goals in outer triangles answered with the cut cell's centre, on the foot; all 25,142 + 11,018 funnel legs pass | the cut cell's centre is reachable |
| T-M1 `the_foot_is_a_wall_and_beyond_is_blocked` | same | red: 510 failures (all 420 foot edges are no wall; the triangles beyond them are `Open`) | no diagonal terrain wall |
| T-L `lane_cuts_ignore_diagonal_walls` | same | guard, recorded (cut lists of the three maps, `max_edge_crossings` of `default_arena`) | — |
| T-T1 `segments_ending_beyond_the_foot_are_not_connected` | same | red: 387 segments ending in `T(X)` connected | no endpoint test |
| T-T1, guard half `segments_between_legal_points_answer_as_on_main` | same | guard, recorded: 1,977,462 fixture and 475,224 canyon segments | — |
| T-P1 `buildings_and_nodes_refuse_cut_cells` | same | red: 105 one-cell buildings and 105 mineral nodes on cut cells admitted; a canyon watchtower on cut cell `(25, 14)` adds no validation error | placement reads whole cells |
| T-C1 `cut_cells_never_overstate_clearance_*` | `clearance_field_tests` | red: all 105 + 24 cut cells claim 8 eighths, the closed half behind the foot holds at most 5 | the corner opposite `C` fits a disc of 1 on `main` |
| T-G1 `swept_bodies_refuse_the_outer_triangle` | `sim_core::movement::geometry` unit | red: 856 of 5,996 swept bodies wrongly admitted, 0 wrongly refused | the square envelope reads whole cells |
| T-G2 `a_unit_ordered_to_a_step_corner_stops_behind_the_foot` | `diagonal_cliff_movement_tests` | red: radii 0.3125, 0.375 and 0.5 stop at the cut cell's centre `(14.5, 25.5)`, on the foot | the order is clamped to the cut cell's centre |
| T-G3 `crowds_pressed_on_a_diagonal_stay_behind_it` | same | red: 1,029 body-ticks closer than `r − 2⁻²⁰` behind a foot | — |
| T-G4 `spawns_and_blinks_avoid_the_outer_triangle` | same | red: 407 violations (a Blink lands in `T(3, 8)`, the death spawn is placed there, egress units stand in it) | — |
| T-K′ `brink_drop_where_the_simulation_admits_a_body_*` | client `diagonal_cliff_tests` | red: canyon 1,920 and fixture 8,400 admitted centres over drops above 0.2, up to 3.0 | the simulation admits the drawn low floor |

Findings while writing the tests (none changes the plan's design):
- **T-W3, funnel fallbacks.** At radius 0.75 on the fixture, twelve legs of routes that fall back to portal midpoints
  fail the segment predicate on `main`: exact pinches of the diagonal bands, which B-141 keeps by design ("a diagonal
  exact pinch keeps the counted fallback"). T-W3 checks funnel routes only (`Pathfinder::mesh_funnel_fallbacks`
  unchanged across the search), and exempts legs from a point where the disc does not fit (pathfinding plan D-3).
- **T-G2's goal.** `C` is also the corner of the diagonal low cell, and a move to a blocked goal is clamped to the
  centre of the goal's cell (`nearest_reachable_point`), so an order to `C` exactly walks to the low side. The order
  goes an eighth of a cell inside `C`, in `T(X)`, which on `main` is clamped to the cut cell's centre.
- **T-K and T-K′.** The drawing plan's T-K stays as it is and keeps guarding the uncut cells until WP2; T-K′ is its
  measure with the simulation's admission and the 0.2 limit in cut cells, `#[ignore]`d until WP2 replaces T-K with it.
- **Radii in `sim_map`.** `sim_map` cannot depend on `sim_core`'s catalog loader (charter §5), so its tests read
  `assets/catalog/units.ron` through `ron` into the loader's fields, with its documented default (an omitted
  `terrain_radius` equals `collision_radius`): seven radii, 0.3125 to 1.0, the counts of the plan's table.

## 3. WP1: the predicate moved without change

- `sim_map::diagonal::DiagonalCut::of_block` is the client's `Cut::of_block` verbatim (same direction order, same
  `find_map`, same `t_hi` and `lb < t_hi`), on `i8` levels; `marching_level` is the client's `cut_level` with its
  `// PERFORMANCE RATIONALE:` block; `GameMap::diagonal_cut` reads the cell and its four 4-neighbours first and the
  3x3 block only when two perpendicular neighbours are lower (unit test `the_early_out_never_drops_a_cut`).
- The client builds its `Cut` from `DiagonalCut` (`Cut::from`), `DualCuts::read` hands each 3x3 window of its single
  4x4 read to `DiagonalCut::of_block`, and `cut_level` is gone; the drawing plan's T-S2 table moved to `sim_map` as
  T-D1.
- Green: T-D1, T-D2; `mesher_golden_tests` (6, hashes unchanged), `terrain_tests` (14, counts unchanged),
  `diagonal_cliff_tests` (9, and T-K′'s two ignored), `cliff_boundary_tests` (10), the mesher's unit tests (11). No simulation function reads
  the module yet, so no checksum and no world can change.
- Throughput (callgrind, §7.5's procedure, one session under one hold of the gate lock, load average 5.9 to 2.4):
  the 64x64, 400-unit row, release bench binaries, instructions at 300 measured ticks less those at 0, over 300.
  `main` `cd11ec75`: 54.454 M per tick; branch `7d8fc8cd`: 54.455 M per tick (+0.0008 %). No simulation path calls
  the new module in WP1, as expected.

## 4. WP2: the clip, green (§9.1 to §9.3)

Branch `diagonal-walk-wp2`, on `main` at `ed47e1ea` (Amendment 1: on the shipped `Solver`). Logs:
`~/scratch/diagonal-walk/wp2/`.

| Test | Result |
|---|---|
| T-D1, `a_level_zero_cell_is_never_cut` (new, the early-out's premise on all 65,536 blocks round a level-0 centre), `the_early_out_never_drops_a_cut` | green |
| T-D2 `predicate_matches_the_plan` | green: fixture 105, canyon 24, `default_arena` 0 cut cells |
| T-W1 `no_disc_stands_beyond_the_foot_*` | green, no tolerance: fixture 2,784,810 centres refused and 118,650 free, canyon 636,528 and 27,120, 0 failures |
| T-W2 `no_route_lost_across_diagonals_*` | green against `main`'s funnel-route record (see the finding below) |
| T-W3 `routes_and_contact_agree_on_the_clip` | green: 25,270 + 11,019 funnel legs pass, 735 + 168 goals in outer triangles answered behind the foot |
| T-M1 `the_foot_is_a_wall_and_beyond_is_blocked` | green: 420 foot edges, 758 triangles beyond the feet `Blocked` |
| T-L `lane_cuts_ignore_diagonal_walls` | green (record unchanged) |
| T-T1, both halves | green: 1,977,462 fixture and 475,224 canyon segments between legal points answer as on `main` |
| T-P1 `buildings_and_nodes_refuse_cut_cells` | green: 105 buildings and 105 nodes refused, the canyon watchtower on `(25, 14)` raises `EntityOnDiagonalCliff` |
| T-C1 `cut_cells_never_overstate_clearance_*` | green: 105 + 24 cut cells |
| T-G1 `swept_bodies_refuse_the_outer_triangle` | green (exact agreement with the half-plane reference, tangency included) |
| T-G2, T-G3, T-G4 | green: 7 radii stop behind the foot of `(14, 25)`; 20 bodies of radius 0.3125, 0 violations in any tick; the Blink, the death spawn and 3 egress units at cut `(3, 8)` stay behind it |
| T-K′ `brink_drop_where_the_simulation_admits_a_body_*` (replaces T-K) | green: the deepest drop under an admitted centre in a cut cell is 0.0219 (radius 0.3125, both maps), 0 for every larger radius; uncut cells at most 0.16; the convex half cuts (B-250) are reported, up to 3.0 on the fixture |
| `scenario_tests::cell_orders_refuse_cells_where_no_ground_unit_can_stand` | extended: a skirmish order cell on a cut cell is `OrderCellNotStandable` |
| Mesher goldens (6), pick hashes, `terrain_tests` (14), `cliff_boundary_tests` (10), `diagonal_cliff_tests` (9) | unchanged and green (stop rule 1 holds) |
| `sim_map`, `sim_core` packages whole (debug); workspace clippy | green; the matchup matrix and `sc2_battle_benchmarks_tests` green, outcomes unchanged |

Pinned values re-pinned on `showcase_canyon` only, each with a reason line: `SHOWCASE_MESH_DIGEST`,
`SQUARE_STRUCTURES_MESH_DIGEST`, `CONTOUR_STRUCTURES_MESH_DIGEST` (`navmesh_tests`), `SHOWCASE_RESOURCE_MESH_DIGEST`
(`resource_footprint_tests`), `PATH_GOLDEN` and `CONTOUR_PATH_GOLDEN` (`validation_golden_tests`). The two path
corpora route `default_arena` first: the hasher's state after its half is unchanged in both corpora
(`0x9e48_1e0b_f0b6_cfeb`, `0x1ef4_5821_1ccd_628d`), so only canyon routes moved. The validation corpus digest is
unchanged. One law changed: `navmesh_tests::check_labels` reads a cut cell an eighth of a cell behind its foot (its
centre lies on the foot, which the mesh resolves to either side, plan D-3 item 6) and checks `Blocked` beyond it.

Findings while making the tests green:
- **T-W2's record (stop rule 4, explained).** Against WP0's record, 28 pairs of fixture samples at radius 0.75
  lost a route, all in the two three-cell diagonal bands (`(40..46, 15..20)` and `(23..26, 17..18)`); no other
  radius and no canyon pair changed. Two causes, neither a lost passage: (a) WP0's classes joined samples through
  portal-midpoint fallback routes (B-141's kept fallbacks), which are no routes a body can walk and make the classes
  depend on the representatives' order; (b) a band is √2 wide behind its two feet, narrower than a disc of radius
  0.75, and on `main` such a disc stood in the band only by reaching into an outer triangle, the ground the clip
  removes. T-W2 now joins classes by funnel routes only, records whether the disc fits at each sample, and compares
  pairs where the disc fits on both trees; a sample whose disc the clip unseated must overlap an outer triangle,
  and none may gain a fit. The record was re-made on `main` (`ed47e1ea`) by the new test in record mode. Result: 12
  fixture samples unseated at radius 0.75, every one reaching an outer triangle; every other pair as on `main`.
  Recorded as a deviation of the test, for the orchestrator.
- **T-W3's start.** Its "cell behind the cut" could itself be a cut cell (stacked staircases), whose centre lies on
  its own foot; the walk may locate that point in the blocked triangle (`InvalidStart`). The start now skips cut
  cells.
- **Placement reasons.** A viewer hears `SiteRefusal::UnbuildableTerrain` for `PlacementFailureReason::DiagonalCliff`
  (no new `sim_types` variant); the client's reason text is "the site lies on a cliff edge".

## 5. WP2: measured worlds (§7.3, §7.4)

Release builds of `main` (`ed47e1ea`) and of the WP2 tree in its latent form (`0e57733b`: the clip, the checksum
without the section at schema 64), from `git archive` copies in their own target directories, run under the gate
lock in one session (`scripts/measure.sh`, `scripts/worlds.py`). Every output file is compared byte for byte.

| Measured set | Map (cuts) | Runs | Result |
|---|---|---:|---|
| Matchup matrix, 61 battles × 20 runs (seeds of record and 1 to 16) | flat and rectangles (0) | 1,220 | byte-identical (`matrix.csv`, `matrix.md`) |
| Battle 31, 100 seeds; battle 33, 64 seeds | flat (0) | 164 | byte-identical |
| `showcase`, `showcase_effects`, `skirmish`, `default_battle` route traces, default seed and seeds 1 to 8, 6,000 ticks | `showcase_canyon` (24) | 36 | byte-identical: `units.csv` (every unit every tick), passes, overlap, reversals, groups, the route-clearance meter |
| Golden replays, sandbox | `default_arena`, flat (0) | 3 | every checkpoint as recorded (§6) |

**No measured world moved.** A per-tick probe (`diag_probe.rs`, a scratch example) tested, exactly on raw
coordinates, every living ground body of the 36 canyon runs against every cut: on `main` no body's disc ever came
within its terrain radius of a foot or beyond it (0 of 164,015 body-ticks lists), and the nearest any unit's centre came
to a cut cell's centre was 2.52 cells (`default_battle` seed 1, tick 116). The clip never acts in these worlds, so
they move only by the checksum's bytes: the probe's per-tick world checksums differ from tick 0 because the hashed
clearance field marks the cut cells' centres (D-4), which is navigation state, not behaviour.

**For WP-W2** (`2026-12-03-movement-work-on-solver`): WP2 moved none of the measured worlds; its baselines need no
re-run for this package's behaviour, only for the checksum's bytes (schema 66, the `diagonal-cuts` section, the
clearance field on `showcase_canyon`).

## 6. WP2: checksum, latent proof and re-record (§7.1, §7.2)

- **Section `diagonal-cuts`** after the map's watchtowers: the count, then per cut its row-major cell index (`u32`),
  direction (two `i8`), `lb` and `t_hi` (`i8`), read from `Pathfinder::diagonal_cuts` (terrain only, built once
  with the pathfinder, as the lane cuts are), so the per-tick checksum costs O(cuts), not a scan of the cells.
- **Schema 64 -> 66, provisional:** `main` is at 64 (transport-load, `ed47e1ea`), the missiles package holds 65.
- **Latent proof** (`scripts/proof.sh latent 0e57733b`: the WP2 tree merged with `main`, every behaviour change in,
  the section left out, schema 64, a fresh target directory, `git archive` copy): both golden replays reproduce every
  recorded checkpoint on native debug and release and on `wasm32-wasip1` release and debug, **8 of 8**, and the
  sandbox (`DEFAULT_SANDBOX_CHECKSUM` `5_660_790_611_332_926_540`) on all four. The re-pinned `sim_map` mesh and path
  digests (`navmesh_tests`, `validation_golden_tests`, `resource_footprint_tests`) agree on all four builds too.
- **Re-record:** both fixtures under the header the plan gives (schema 64 -> 66, every checkpoint changed, no
  behaviour), the sandbox constant `6_997_287_039_720_618_011`, the encoding unit tests' header byte 66 and
  `the_schema_is_66`.

## 7. WP2: throughput (§7.5) and the mesh build time (T-P)

`scripts/cg.sh`: one hold of the gate lock, release bench binaries of `main` (`ed47e1ea`) and the branch
(`a5448821`), every row of `throughput_scenarios.ron` alone, `valgrind --tool=callgrind` instructions at 300 measured
ticks less those at 0, over 300 (counts do not depend on load).

| Row | `main` (M instr/tick) | branch | Change |
|---|---:|---:|---:|
| 64x64, 0 units | 2.100 | 2.100 | −0.003 % |
| 64x64, 100 | 7.904 | 7.909 | +0.058 % |
| **64x64, 400 (B1)** | 54.453 | 54.506 | **+0.097 %** |
| 128x128, 400 | 35.960 | 35.971 | +0.030 % |
| 256x256, 0 | 33.359 | 33.360 | +0.000 % |
| **showcase_canyon 64x64, 400 (B3)** | 79.761 | 80.570 | **+1.013 %** |
| 64x64, 400, spells | 28.203 | 28.226 | +0.082 % |
| 64x64, 200, hangars | 15.002 | 15.016 | +0.095 % |
| 64x64, 200, spawners | 14.436 | 14.450 | +0.093 % |
| 64x64, 100, razed | 39.926 | 39.947 | +0.053 % |

- **B1** (≤ 0.5 %) and **B2** (every flat row ≤ 0.5 %) hold; **B3** (≤ 2 %) holds, and the canyon row projects
  5.55 G instr/s (the 400-unit row's 54.453 M × 102 ticks/s, `main`, the least loaded native round) / 80.570 M =
  **69 ticks/s** (bar 50).
- **B4:** native ticks/s, two interleaved rounds per tree in the same session, load average 9.8 to 121 (the machine
  is shared): every row at least 38 (floor 25); the canyon row 38 to 76 on `main` and 65 to 72 on the branch.
- **How the bars were met.** The plan's design put the endpoint test (D-5) and the cut predicate on the hot path
  with a five-read early-out (D-9). Measured, that cost +4.1 % on the 100-unit row and +1.7 % on B1's, and +5.5 % on
  the canyon row once flat rows were fixed. The branch's answer, in three steps (each commit's tree measured): the
  predicate rejects a level-0, abyss or ramp cell from one read (`a_level_zero_cell_is_never_cut` proves no level-0
  cell is ever cut); `GameMap` keeps a **summary of its cut cells, a bit per cell**, built with the map and dropped by
  every mutable access to its cells (it only skips work whose answer it knows, so it cannot go stale:
  `the_cut_summary_never_hides_a_cut`); the traversal predicate clears both endpoint cells from their bits inline and
  runs the endpoint test out of line. No answer changed (the goldens, sandbox and pins reproduce, §6, §8). This
  departs from D-1's "never cached in `GameMap`" by keeping a derived summary that cannot be stale; recorded as a
  decision for the orchestrator. Stop rule 7's fallback (moving the test to callers) was not needed.
- **T-P, `NavMesh::build` of `showcase_canyon`** (`navmesh_measure`, release, three interleaved rounds per tree in one
  session at load 10, branch `7a2e2d0e`, whose mesh construction equals the final tree's): `main` 1,554 / 1,566 /
  1,566 µs, branch 1,799 / 1,810 / 1,808 µs, **1.155×** (stop rule 7: 1.2×); 256 → 260 vertices, 494 → 502 triangles.
  `default_arena`: 1,033 → 1,158 µs (1.12×; the cut table and contact-free scan run on every map). A repeat on the
  final tree ran at load 190 to 210 and is not used.

## 8. WP2: the four builds on the final tree

`scripts/proof.sh final a5448821` (fresh target directory, `git archive` copy): both golden replays at schema 66
reproduce every re-recorded checkpoint on native debug and release and `wasm32-wasip1` release and debug (8 of 8),
the sandbox reproduces `6_997_287_039_720_618_011` on all four, and the re-pinned `sim_map` mesh and path digests
agree on all four.

## 9. WP2 on `main` after the missiles package (schema 65 -> 66)

`main` moved to `6c5bb163` (missiles, schema 65, its throw fields hashed, goldens and sandbox re-recorded). The merge
`19110aef` takes `main`'s checksum, encoding tests, both golden fixtures and sandbox constant whole, so it is WP2's
latent form at schema 65; `13fde65b` adds the `diagonal-cuts` section again and steps the schema to 66 (provisional).

- **Latent proof** (`proof.sh latent2 19110aef`): `main`'s goldens and sandbox (`2_003_385_666_676_532_727`)
  reproduce on native debug and release and `wasm32-wasip1` release and debug.
- **Re-record and four builds** (`proof.sh final2 13fde65b`): both goldens under the header "schema 65 -> 66"
  and the sandbox `6_997_287_039_720_618_011` reproduce on the four builds.
- **Measured worlds**, `main` `6c5bb163` against the latent merge `19110aef`, the set of §5: every output file
  byte-identical, the matrix included (battles 20 and 35, which missiles moved, are not moved further), battles 31
  and 33 and the 36 canyon route traces. No ground body's disc reached an outer triangle on either tree (0 of
  164,015 tick lists); only the probes' per-tick checksums differ, by the clearance field.
- `cargo gate quick` green on `13fde65b`.

## 10. Amendment 3, WP4a: the convex-bevel census, predicate and red runs (B-250, Q0146 (b))

Base: `main` at `27ac4f14`, branch `b250-wp4a`. WP4a adds `ConvexBevel`, `BevelCorners`,
`ConvexBevel::corners_of_block` and `GameMap::convex_bevels` to `sim_map::diagonal`, which nothing in the simulation
reads yet, plus the tests of A3.6, their support (`crates/sim_map/tests/support/bevel.rs`) and their records. No world,
golden, checksum or route changes. Scratch material is under `~/scratch/b250-wp4a/` (census probe, logs); none of it
is committed.

### 10.1 The census (A3.2, A3.7)

The probe (`~/scratch/b250-wp4a/census/bevel_census.rs`, run as a temporary `sim_fixtures` example and deleted) counts
`GameMap::convex_bevels` (equal to the independent rule by T-BV2) over every map a measured set builds through its own
constructor. Output `census/census.txt`.

| Measured set | Map | Bevels | Border | Void side | Ground side |
|---|---|---:|---:|---:|---:|
| Golden replays, the `default_arena` tests | `default_arena` | 8 | 8 | 0 | 0 |
| Showcase, effects showcase, skirmish and default-battle scenarios, the 36 canyon route traces, the canyon throughput row | `showcase_canyon` | 110 | 16 | 86 | 8 |
| Matchup matrix (61 battles, battles 31 and 33 among them): the 59 without terrain regions | flat `GameMap::new` | 4 each | 4 | 0 | 0 |
| Matchup battles `40_sieged_tanks_above_a_ramp` (2 regions) and `41_void_ray_above_a_cliff_vs_hydras` (1 region) | 96x96 with raised regions | 6 each | 6 | 0 | 0 |
| Sandbox, flat throughput rows, harness and held-out worlds, `mirror` and the other traces on open ground | `GameMap::new` (blocked cells by flags only) | 4 by construction (checked at 16 to 128 cells a side) | 4 | 0 | 0 |

- **A3.2 is confirmed exactly** by the production predicate: `default_arena` 8 (all at the border), `showcase_canyon`
  110 (16 border, 86 void, 8 ground: the corners of the central level-3 and level-2 plateaus), 106 bevelled cells, 24
  cuts taking their own corners, no dual cell with a ramp corner (stop rule S-4 holds). Matrix total 248.
- The two terrain-region battles add 2 bevels each, not 4 per region as A3.7 expected: their raised regions reach the
  map border, so their corners there are border corners of the same plateau.
- **Stop rule S-6's census holds:** no resource anchor, placed node cell, watchtower or start footprint of either
  shipped map lies on a bevelled cell (so no shipped outline can cross a toe), neither scenario order cell
  (`(52, 52)`, `(11, 11)`) is bevelled, and both maps validate with 0 errors.
- No shipped or fixture map has a cut cell that also holds a bevel (`cut_cells_with_bevels` 0 everywhere).

### 10.2 The predicate (D-1′)

`ConvexBevel::corners_of_block` applies A3.1's three conditions to the 3x3 block; `GameMap::convex_bevels` reads the
block through `marching_level` with no summary (A3.9: the clip summary waits for WP4b, since T-BV2 does not need it;
`grid.rs` and `traversal.rs` are untouched). `beyond` compares `2·(dx·x + dy·y)` with `2κ·2³²` in `i128`.

- **T-BV1** (unit, `diagonal.rs`: `the_bevel_follows_its_block`, `a_flat_map_is_bevelled_at_its_four_corners`,
  `beyond_is_the_open_half_plane_past_the_toe`, `bevel_corners_are_four_bits_in_direction_order`): green.
- **T-BV2** `bevels_match_the_plan`: green; `convex_bevels` equals `independent_bevels` cell by cell on the four maps,
  and the census is pinned:

| Map | Bevels | Border | Void | Ground | Ramp-excluded corners | Cut corners | Cut cells with a bevel |
|---|---:|---:|---:|---:|---:|---:|---:|
| bevel fixture | 61 | 4 | 4 | 53 | 1 | 5 | 0 |
| diagonal fixture | 131 | 4 | 30 | 97 | 1 | 105 | 0 |
| `showcase_canyon` | 110 | 16 | 86 | 8 | 0 | 24 | 0 |
| `default_arena` | 8 | 8 | 0 | 0 | 0 | 0 | 0 |

- **T-BD** (client) `the_simulation_bevels_where_the_mesher_cuts_*`: green on all four maps. Every bevel is a corner
  the mesher draws as a lone-high half cut at some threshold, with no disagreement: 61, 131, 110 and 8 agree; one dual
  cell with a ramp corner draws a half cut on each fixture (counted, not compared); no full cut's corner draws a half
  cut above its run.

### 10.3 Red runs and guards

Each new target was run alone on the WP4a tree. Tests that need the clip are `#[ignore = "B-250: WP4b"]`. Logs:
`~/scratch/b250-wp4a/red/*.log` and `~/scratch/b250-wp4a/*.log`.

| Test | Where | Result on `main` | Why red (or guard) |
|---|---|---|---|
| T-BV1, T-BV2, T-BD | `diagonal.rs`, `convex_bevel_tests`, client `diagonal_cliff_tests` | green | the predicate is complete in WP4a |
| T-BW1 `no_disc_stands_beyond_a_bevel_*` | `convex_bevel_tests` | red: bevel fixture 10,187 of 410,164, canyon 18,370 of 739,640, arena 1,336 of 53,792 centres closer than `r` to a toe stand free; none of the 61 / 110 / 8 centres clear of every wall is refused | the whole-cell rule admits the corner |
| T-BW2 `no_route_lost_at_bevels_*` | same | guard, recorded (`fixtures/convex_bevel_reachability_<map>.ron`, one per map): bevel fixture 276 samples in 15 to 69 classes, canyon 378 samples in 4 to 37 classes, arena 32 samples in 1 to 6 classes over the seven radii | — |
| T-BW3 `routes_and_contact_agree_on_bevels` | same | red: 318 goals in `T_V` (fixture, canyon and arena; radii 0.375 and 0.5) answered with the bevelled cell's centre, 0.354 behind the toe; all 9,058 + 13,677 + 766 funnel legs pass | the answer is the cell's centre (finding 2) |
| T-BM1 `bevels_are_walls_and_beyond_is_blocked` | same | red: 358 failures (fixture 122, canyon 220, arena 16): no toe edge is a wall | no diagonal terrain wall at a bevel |
| T-BM2 `footprints_on_bevelled_cells_build_a_mesh` | same | red: all 64 shipped-footprint placements build a mesh, but T-BM1's toe walls and labels fail in each (7,985 failures), and an outline crossing the toe of `(3, 19)` towards `(-1, -1)` is admitted (`Ok(())`) | no toe wall, no crossing refusal |
| T-BL `lane_cuts_ignore_bevels` | same | guard, recorded (`fixtures/convex_bevel_lanes.ron`) | — |
| T-BT1 `segments_ending_beyond_a_bevel_are_not_connected` | same | red: all 537 segments from a bevelled cell's centre into `T_V`, back, and inside it are connected | no endpoint test |
| T-BT1, guard half `segments_between_legal_points_at_bevels_answer_as_on_main` | same | guard, recorded (`fixtures/convex_bevel_segments.ron`): 374,394 fixture, 632,833 canyon, 8,323 arena segments | — |
| T-BP1 `structures_and_nodes_may_cover_bevelled_cells` | same | guard, green: every shipped box footprint flush over a bevelled plateau corner is admitted; a canyon watchtower moved onto a bevelled cell adds no validation error | records A3.10 |
| T-BC1 `bevelled_cells_never_overstate_clearance_*` | `clearance_field_tests` | bevel fixture red: the pillar `(3, 3)` and the saddle cells `(3, 9)`, `(4, 10)` claim 4 eighths where 2 fit; canyon (106 cells) and arena (8) green, so they run as guards | the field ignores the toes |
| T-BG1 `swept_bodies_refuse_the_bevel_triangle` | `sim_core::movement::geometry` unit | red: 288 of 12,864 swept bodies wrongly admitted, 0 wrongly refused | the square envelope reads whole cells |
| T-BG2 `a_unit_ordered_into_a_plateau_corner_stops_behind_the_bevel` | `convex_bevel_movement_tests` | red: at the canyon corner `(29, 29)` towards `(-1, -1)`, radii 0.375 and 0.5 end at the cell's centre `(29.5, 29.5)`, 0.354 behind the toe | the order is clamped to the bevelled cell's centre |
| T-BG2, guard half `large_bodies_at_a_plateau_corner_move_as_on_main` | same | guard, recorded (`fixtures/convex_bevel_large_paths.ron`, radii 0.875 and 1.0 at both corners) | A3.3: the bevel does not bind them |
| T-BG3 `crowds_pressed_into_a_plateau_corner_stay_behind_the_bevel` | same | red: 381 body-ticks closer than `r − 2⁻²⁰` behind the toe of `(29, 29)` | — |
| T-BG4 `spawns_and_blinks_avoid_the_bevel_triangle` | same | red: 198 violations at the bevel fixture's corner `(12, 28)` towards `(1, 1)` (the Blink lands at `(12.6875, 28.6875)`, the death spawn is placed there, egress units stand at `(12.55, 28.55)`) | — |
| T-K″ `brink_drop_at_bevels_where_the_simulation_admits_a_body_*` | client `diagonal_cliff_tests` | green on `main` (canyon, diagonal fixture, bevel fixture), so it runs as a guard | see finding 1 |

### 10.4 Findings and deviations (recorded for WP4b and the orchestrator)

1. **T-K″ is not red on `main`.** At every bevel of the three maps, the largest drop under an admitted body centre is
   0.16 (radius 0.3125; 0.077 at 0.375; 0 above), within the 0.2 limit. The deepest legal centre on `main` stands on
   the bevel's foot or rim, not over the drop. The only larger drop (3.0 on the diagonal fixture at `(56.6, 10.9)`) lies
   in the dual cell with a ramp corner, which is reported, not limited (A3.10). A3.3's "2.84 → 0" for the smallest body
   on the ground side is therefore not what the mesher draws under that centre; the earlier stop of 0.224 cells (the
   geometric claim) stands. T-K″ is a guard the clip must keep, not a red test. Its tests are new (the T-K′ tests stay as
   they are), so the two run side by side until WP4b folds them.
2. **Move goals clamp to the bevelled cell's centre.** T-BG2's red run shows radii 0.375 and 0.5 ending at the cell's
   centre, which lies 0.354 behind every toe, so less than `r` for every radius above 0.354. A3.6 asks T-BG2 and T-BW3
   to end at least `r` behind the toe; with D-6′ item 3 keeping `standable_cell_centre` and
   `nearest_reachable_point` answering cell centres, WP4b must either move the answer for such radii or restate those
   two bounds. This is the orchestrator's call before WP4b builds.
3. **A cut and a bevel can share a cell** when the cut's backing is lower than the cell (`t_hi < level(X)`, T-BV1's
   case "a cut whose backing is lower than X": three bevels beside the cut). The module invariant is stated that way;
   D-3′ item 4's "a cut and a bevel never share a cell" holds on every shipped and fixture map (the census column is 0),
   but WP4b's constraint argument should not rely on it in general: such a cell's foot runs through a bevel's toe
   midpoint. Above such a cut's run the mesher also draws a half cut at the cut's own corner; T-BD counts that case
   (0 everywhere) and the simulation's outer triangle contains it.
4. **The square envelope binds at every radius.** T-BG1's reference, like T-G1's, models the swept body by its square
   (D-6′ item 1): the hexagon `T_V ⊕ (−r, r)²` contains `main`'s deepest corner point `C − r·(dx, dy)` for every radius,
   so egress, spawns and blinks will refuse the corner even for radii the disc model does not bind (A3.3's
   `r ≥ 0.875`). This is the design as written, recorded because T-BG2's guard half relies on ordinary movement only.
5. **Deviations from the letter of A3.6 and A3.12** (scoping, no behaviour): the branch is `b250-wp4a` (the brief's
   name); the clip summary is not built in WP4a (A3.9 lets it wait; WP4a's `convex_bevels` evaluates without it);
   T-BW2's record is one file per map (`convex_bevel_reachability_<map>.ron`), as WP0's were; T-K″ is three new tests
   beside T-K′ rather than an edit of it; T-BW1 samples the bevel's half-cell quadrant only, so it finds one free
   centre per bevel to check; T-BW3 starts from a cell behind the bevel (`nearest_reachable_point` answers `None` from
   the goal's own cell) and skips the pillar; T-BG2's "tick for tick as `main`" half is a recorded digest of each
   large body's path. The client test loads `sim_map`'s bevel and cut support by `#[path]`, so `suites.ron` gains the
   rule "bevel and cut test support" selecting `client/diagonal_cliff_tests` when either support file changes.

## 11. WP3: review capture and T-K′ figures (§7.6, §9.8)

Tree: `main` at `5ef53764` (WP2 merged at `e20a8b30`, then funnel WP6 and the other packages since). Capture under
`~/scratch/closing-wp/diagonal-review/` (`contact_sheet.png`, `README.txt`, columns `main/` and `wp2/`), rendered on
the RX 580 (`RADV POLARIS10`) by one offscreen child of `diagonal_cliff_review_gpu_tests.rs`, which `gpu_run.rs` runs
under `with-gpu-lock` (`SPACE_SCUFFLE_GPU_TEST_DRIVER=radv`).

**Staging.** The committed review child stages the drawing plan's poses (a unit at a cut cell's outer corner, which
the clip now refuses). For this capture it was edited on the worktree only and not committed (the patch is
`~/scratch/closing-wp/tools/diagonal_review_child.patch`): the unit stands at the deepest point on the cell's
diagonal that T-K′'s rule admits (`sim_map`'s wall contact and segment predicate for its terrain radius), and at the
admitted point nearest the next cut cell's centre (1/64 lattice). The `main` column is a copy of the drawing plan's
fresh `brink_*` renders (`~/scratch/straight-diagonals/review/diagonals_wp2/`, commit `1fe78950`), the same cut cells
`(44, 43)` and `(43, 44)` of `showcase_canyon`'s longest run.

| Row | `main` (drawing plan, before the clip) | `wp2` (this tree) |
|---|---|---|
| `brink_0.3125` (`welder_drone`) | both bodies drawn over the sand, 3.0 below the plateau | at 0.3135 and 0.3204 behind the foot, both on the plateau's rim, the drawn diagonal in front of them |
| `brink_0.5` (`rhino_beetle`) | both over the sand | at 0.5013 and 0.5082 behind the foot, on the plateau |
| `crowd_run0`, `crowd_run1` (T-G3's scene on the shipped map) | — | 20 bodies of radius 0.3125 ordered to a point a quarter diagonal behind the middle cut of each 12-cut run, 150 ticks: least depth behind a foot 0.3125 on both runs, 0 bodies beyond a foot, 0 below the plateau; the crowd packs against the drawn line |

Observation (not a fault): ordered to a goal **inside** the outer triangle (the cell centre plus 0.375 along the
diagonal), the crowd of the second run walked round by a ramp and lined up on the low side along the foot, since the
goal is nearer the low side's reachable ground than the plateau's. That is D-2's low-side rule as designed; the first
run stayed on the plateau. The kept capture orders the crowd behind the foot.

**T-K′** (`client/diagonal_cliff_tests`, `brink_drop_where_the_simulation_admits_a_body_*`, run alone on this tree,
log `~/scratch/closing-wp/tk-prime.log`): largest drop of the drawn terrain under an admitted body centre.

| Radius (archetypes) | Canyon: cut cells | Canyon: uncut cells | Fixture: cut cells | Fixture: uncut cells |
|---|---:|---:|---:|---:|
| 0.3125 (3) | 0.0219 | 0.0219 | 0.0219 | 0.1600 |
| 0.375 (13) | 0 | 0 | 0 | 0.0767 |
| 0.5, 0.5625 (8, 1) | 0 | 0 | 0 | 0 |
| 0.75, 0.875, 1.0 | no cut-cell sample | 0 | no cut-cell sample | 0 |

Every figure is within the 0.2 limit (stop rule 6 holds). The convex half cuts (B-250, Amendment 3's WP4) are
reported, not limited: canyon 0.16 at radius 0.3125, fixture 3.0 at the dual cell with a ramp corner (as §10.4
finding 1 records).

## 12. Amendment 3, WP4b: the clip, and its stop on S-2 (B-250)

Branch `b250-wp4b`, base `main` `5ddfd66b` (schema 72; Horizon shipped). Scratch material: `~/scratch/b250/`
(logs, probes, the caps work held back), the `main` worktree `~/scratch/b250-main`. **WP4b stopped on stop rule S-2**
(A3.11): a measured harness world moves with no body within its radius of any `T_V` on `main` before its first
difference. The behaviour is built and committed in its latent form (no `convex-bevels` section, no clearance caps,
schema 72) for the orchestrator; the checksum step, the re-record, the measured-world census, throughput and WP4c are
not done.

### 12.1 Step 0 and the base

- Funnel WP6 merged (`5ef53764`, 2026-11-30). WP-W2 stopped on G-5 (movement plan Amendment 9) and, with WP-W3, was
  paused by Q0159 (a) (Horizon ships; their route mechanisms move to Horizon's WP16). Neither is in flight, so A3.9
  item 2 was read as met ("merged or stopped"); recorded here for the orchestrator.
- WP4b step 1: the T-BW2 and T-BT1 records re-made on the base with `SPACE_SCUFFLE_RECORD_BEVEL=1` are byte-identical
  to WP4a's (no commit needed).

### 12.2 What was built (latent form)

- `sim_map::diagonal`: the clip summary (a bit per cell with a cut **or** a bevel, `may_be_clipped`; the flat-map
  early-out of `convex_bevels`); `ConvexBevel::contains` (the open triangle); `GameMap::outline_crosses_a_toe` (L-4).
- `navmesh/mod.rs`: `EdgeGrid::bevels`; `CutFoot` with the doubled constant; `diagonal_kind` walls toes; the toe ends
  `B`, `L` are vertices **inserted after every other vertex** (see 12.4); bevelled cells are not contact-free; a
  triangle beyond a foot or toe is `Blocked` before the occupant tests.
- `traversal.rs`: the endpoint test also refuses an endpoint in an open `T_V`. Deviation from D-5′'s letter
  (`ConvexBevel::beyond`): a point on a bevel's leg (the cliff edge from `C`) is not refused, because T-BT1's guard
  half (legal points answer as on `main`) counts leg points as legal; with `beyond` its connected answers fell by
  4,971 (fixture), 6,157 (canyon) and 438 (arena).
- `grid.rs`: `place_structure`, `place_structure_over_resource` and `place_resource_footprint` refuse an outline
  crossing a toe (`DiagonalCliff`). Map validation reports a node's crossing through `validate_resource_footprints`
  (`ResourceFootprintInvalid` / `DiagonalCliff`), not `EntityOnDiagonalCliff`: check 23 has no node shapes; starts are
  boxes and never cross. A deviation of D-6′ item 2's wording.
- `pathfinding.rs`: `Pathfinder::convex_bevels` (for the section). The caps of D-4′ are written and tested
  (`~/scratch/b250/caps/`: T-BC1 green on the bevel fixture, the brute-force clearance oracle extended with the corner
  toes) but held back with the checksum step, as A3.7 step 2 places them.
- `sim_core::movement::geometry`: `segment_meets_a_bevel` beside `segment_meets_outer_triangle`.

### 12.3 Tests

Green in release on the branch: every `sim_map` target (T-BW1, T-BW3, T-BM1, T-BM2, T-BT1 both halves, T-BV1/2, T-BL,
T-BP1, T-BC1 canyon and arena), T-BG1 (unit), T-BG2 to T-BG4 and the large-body guard, both golden replays and the
sandbox (**unchanged at schema 72 in the latent form**, native release), the matchup matrix test.
WP4a finding 2 resolved itself: with the toe a mesh wall, `nearest_reachable_point` skips a bevelled cell centre the
disc does not fit, so T-BG2 and T-BW3 hold with no change to the answer.

Test changes, each with its reason in the file: T-BM2's constructed crossing was an outline through the toe's middle
lattice point (a vertex by L-4, admitted); it now builds that one and refuses the true L-4 crossing; T-BM1/T-BM2's
expected labels follow the occupant's shape (a chamfered corner is open ground, as on `main`); T-M1 and T-W2 of
`diagonal_walkability_tests` accept toes and bevel triangles; the route oracle (`support/oracle.rs`) walls the toes;
`navmesh_tests` accepts toe runs and restates the open map (12 vertices, 10 triangles); `funnel_tests`'s zigzag goal
moves off the bevelled corner cell; `exact_fit_routes_agree_with_the_oracle` keeps `main`'s sample (corner pairs
skipped: 5; worst ratio 1.0443 as on `main`). Re-pinned (every map's corners are bevelled): `SHOWCASE_MESH_DIGEST`,
`SQUARE_STRUCTURES_MESH_DIGEST`, `CONTOUR_STRUCTURES_MESH_DIGEST`, `SHOWCASE_RESOURCE_MESH_DIGEST`, `PATH_GOLDEN`,
`CONTOUR_PATH_GOLDEN` (cornered paths and failures unchanged, 166/200 and 255/142), `RESTRICTED_ROUTES_DIGEST`,
`contour_route_checksum` (14 of 1,000 requests differ; 803 routes and 9 portal-midpoint fallbacks on both trees).

Red on the branch (not edited, they are the stop's evidence):
- `sim_core` `production::exits::tests::an_exit_cell_at_the_map_corner_admits_the_terrain_disc`: the corner cell is
  bevelled, so egress refuses it (expected; the test needs a non-corner edge cell).
- `sim_core` `movement::locomotion::tests::a_fresh_route_passes_the_route_check_under_its_own_knowledge`: a fifth
  refused route, start (41.388, 11.598), goal (35.472, 41.428), r 0.7327. On `main` a clean 11-point route; on the
  branch a 58-point portal-midpoint fallback (B-267's class). A movement file (S-8 if pinned).
- `sim_core` `horizon_wp21_tests::{solver_is_unaffected_by_wp21, the_extension_speed_up_is_bit_identical}`,
  `horizon_wp23_tests::solver_is_unaffected_by_wp23`: the `enemy-press` seed 311 scene's checksum moves under both
  pipelines.

### 12.4 The stop (S-2) and its cause

`enemy-press` seed 311 (48 × 48 open map, four corner bevels), per-tick probe of both trees (bodies within their
terrain radius of a `T_V`, exact on raw coordinates for `inside`, `f64` for distance):

| Pipeline | First differing tick | First body near a `T_V` on `main` |
|---|---:|---:|
| `Solver` | 447 | 463 (unit 1 at `(47, 0)` towards `(1, -1)`, 0.456) |
| `Horizon` | 500 | 698 (unit 1, same corner, 0.498) |

The world moves before any body reaches a bevel: class (iii), S-2. The goldens and the sandbox did not move.

Cause, as far as traced: the clip changes the triangulation of open ground far from the corners. On an open map the
corners' triangles fan across the whole map (on `default_arena` the corner `(0, 0)` holds 18 triangles reaching to
`(86, 32)` and `(256, 0)` in lattice units); with the toe the fans start at `B` and `L` instead of `C`. Inserting the
toe ends last keeps the rest of the triangulation as on `main` (a 16 × 16 map: only the corner triangles differ), but
the fans themselves are the corners' triangles. TA*'s channel choice, Demyen widths and the funnel's fallbacks depend
on the triangulation, so requests whose channel crosses a fan change: the contour corpus (above), the partial-knowledge
route that now falls back, and `enemy-press` 311 before its bodies reach the corner. These are the pre-existing
sensitivities (B-141's kept fallbacks, B-149, B-267), not a property of the bevel geometry.

Options for the orchestrator (none built): (a) accept such moves as explained by the mesh, which A3.7 (iii) names as
the example of an unexplained move, so an amendment; (b) keep the open map's fans, e.g. by also inserting the cell
corners' neighbours or other Steiner-free vertices so the corner region is triangulated locally (would need its own
proof that it removes the reach); (c) bevel only ground-side and void-side plateau corners but not the map's own
corners and border ends (the owner's answer and A3.10 include them).

## 13. Amendment 4, WP4b resumed: R0 to R3, and the stop on R3-b

Branch `b250-wp4b` with `b250-amend4` (`0f1d6175`) merged; `main` `7d773a3f` (schema 72) is its base. Scratch:
`~/scratch/b250/` (the base worktree `~/scratch/b250-base`).

- **R0.** The T-BW2 and T-BT1 records re-made on `7d773a3f` are byte-identical to the committed ones.
- **R1.** `NavMesh::build` inserts every vertex before any constraint, on `main` as on the branch, so Lemma L-6's
  premise holds. The module Invariants state L-6, and the comment on `vertices` cites it (no performance tag).
- **R2.** T-BM3 `the_bevels_change_only_their_cavities` (guard; `main`'s meshes recorded on `7d773a3f` in
  `fixtures/convex_bevel_cavities.ron`): green on every map. `|R|` per map: bevel fixture 135 of 158 triangles (354
  after), `showcase_canyon` 280 of 502 (914 after), `default_arena` 12 of 14 (34 after), 48 × 48 open map 2 of 2
  (10 after), the route-check property's contour map 49 of 518 (526 after). The latent proof on four builds was
  started (`~/scratch/b250/scripts/proof.sh latent 11661fca`, status in `~/scratch/b250/proof-latent/status`).
- **R3. The 58-point fallback: (R3-b), pre-existing.** Request: start raw `(177760017545, 49812353398)`, goal raw
  `(152348992770, 177930191072)`, radius raw `3147011907` (0.7327), on the property's map with its knowledge mask.
  Traced with scratch prints in `search::route` on both trees (`~/scratch/b250/r3_main.txt`, `r3_wt.txt`):
  - On both trees TA*'s first channel and its pinned, fitted and zero-room pulls are illegal (the same zigzag through
    (37.8, 25.8)); the start is wedged on both (its first leg fails `segment_is_passable` on both meshes).
  - On `main` the legal-only TA* (plan `2026-11-20-tastar-budget` D-3) finds an 11-point route of 32.99; on the
    branch it finds none, and the portal midpoints of the first channel are returned. The branch's first channel
    starts in the re-apexed fan of the map corner `(48, 0)` (portal `(164, 49)–(192, 2)`, `(192, 2)` a toe end).
  - **The legal-only search's visit cap decides it.** With `NAV_TA_STAR_TRIANGLE_VISITS` raised from 4 to 64 on the
    branch, the legal-only search finds a legal 25-point route of 51.77. Every leg of `main`'s route after its wedged
    start passes the segment predicate on the branch's mesh, so a legal channel exists that the capped search drops.
  - **Reproduced on `main` without bevels:** `main` at `7d773a3f`, the same map and request, plus one known 1 × 1
    structure in the map's corner cell `(47, 0)` with the outline `(2, 0), (0, −2), (2, −2)` (quarter cells from the
    cell's centre; it occupies exactly the bevel's triangle, 6.6 cells from the request's nearest point): the request
    is a 57-point portal-midpoint fallback. With all four corners so occupied: 58 points, as on the branch. With the
    cap at 32 or 64, the one-corner layout gives the same legal 51.77 route; at caps 8 and 16 it still falls back.
  - So the cause is pre-existing: the legal-only retry (and TA* generally) keeps only the first four nodes per
    (triangle, entry edge) state, and with near-equal bounds which four survive depends on the triangulation (B-149's
    mechanism, named there for the anytime budget and the visit cap). The bevel only changes the triangulation, as a
    structure in the same place does. Per A4.4 WP4b stops and reports; the fix is its own package.

## 14. Amendment 4, WP4b resumed: R4 to R7

Same branch and base as §13. Material: `~/scratch/b250/` (dumps, scripts, logs; `world-main/`, `world-latent/` the measured sets; `cls-*/` the per-tick traces of the moved harness scenes; `review/` the capture).

- **R4. Route corpora, request by request (A4.3).** Dumps and the classifier: `~/scratch/b250/corpus_*.txt`,
  `legal_*_on_*.txt`, `prop_*.txt`, `scripts/buckets.py`. A route is clean when it is no fallback and every leg
  passes `segment_is_passable` on its own mesh (the first leg exempt from a wedged start).
  - **Contour corpus** (`contour_route_checksum`, 1,000 requests): 14 answers differ. (q1) 4 (requests 45, 180,
    292, 738), each the same path with one collinear waypoint added or removed, length equal to 10⁻³; (q2) 0; (q3)
    0; (q4) 9 (109, 364, 392, 431, 452, 488, 757, 965, 997): portal-midpoint fallbacks on **both** trees, which hold
    every large length change (for example 109: 44.44 → 81.77, 452: 95.41 → 64.55); (q5) 0; request 917 the same
    path with one collinear waypoint, which the leg check refuses on both trees alike (a wedged-start check
    difference, not a route change). Sum of (q1) length changes 0.000. **A4.3's premise does not hold:** the ±30
    changes it read as clean routes switching channel are fallbacks on both trees, so no clean route changed its
    channel and **no new TA* bug row is registered** from this corpus.
  - **Route-check property** (`a_fresh_route_passes_the_route_check_under_its_own_knowledge`, 541 routes): 4
    differ. (q2) 1: R3's request, **pending the visit-cap fix** (its own plan; the one known (q2) member). (q4) 3:
    B-267's pinned starts (191068478800, …), (177475525724, …), (32671990361, …), fallbacks on both trees, lengths
    within 0.47. No other (q2): S-10 does not fire.
  - **T-BW2's pairs:** the guard is green on all three maps (only (q5) changes, by its unseated-sample rule).
  - **`exact_fit_routes_agree_with_the_oracle`:** worst ratio 1.0443, as on `main` (the gate holds); 5 corner pairs
    skipped.
  - **The exit test** moved to the map's left edge with a second assertion for the bevelled corner
    (`an_exit_cell_at_the_map_edge_admits_the_terrain_disc`, `production/exits.rs`; reason in its doc).
- **R5. The checksum step** (`31d8bf8c`): schema 72 → **74** (provisional; 73 is the creep plan's WP6), the section
  `convex-bevels` after `diagonal-cuts` (`encode_convex_bevels`: the count of bevelled cells, then each cell's
  row-major index and corner bits), and every clearance cap of D-4′ (`ClearanceWorkspace::caps`, `cap_bevel_rays`,
  `write_cell_clearance`'s `min(16·best, cap)`). T-BC1 runs on the bevel fixture, `showcase_canyon` and
  `default_arena`; the brute-force clearance oracle walls the four map-corner toes. Re-recorded under A3.7 step 2's
  header: both golden replays (20 and 60 checkpoints) and `DEFAULT_SANDBOX_CHECKSUM` (`7_361_911_636_887_098_967` →
  `18_303_579_381_671_582_462`). The scene pins of `horizon_pocket_tests`, `horizon_wp21_tests` and
  `horizon_wp23_tests` move by the schema step only (their latent form was green), except `enemy-press` 311 (R6).
- **R6. Census and classification** (A3.7 as restated by A4.3). Release builds of `main` (`7d773a3f`) and of the
  latent form (`11661fca`: the clip without the section and the caps, schema 72), from `git archive` copies, every
  output compared byte for byte (`scripts/measure.sh`, `scripts/compare.py`). Run without the gate lock, which was
  queued for hours; the comparisons are byte-for-byte and do not depend on load.

  | Measured set | Runs | Result |
  |---|---:|---|
  | Golden replays, sandbox | 3 | reproduce as recorded at schema 72 (native release; four builds queued, below) |
  | Matchup matrix (61 battles, seeds of record and 1 to 16), battles 31 (100 seeds) and 33 (64) | all | byte-identical (`matrix.csv`, `matrix.md`, the battles' trace files) |
  | Harness, 14 families, development seeds 1 to 1,000 | 14,000 | 231 differ: `enemy-press` 227, `gap` 1 (460), `surround-moving` 3 (144, 720, 795); every other family byte-identical |
  | Canyon route traces (`showcase`, `showcase_effects`, `skirmish`, `default_battle`; default seed and 1 to 8; 6,000 ticks) | 36 | 27 differ (`skirmish` identical); first difference at tick 0 |

  **Classification.** A per-tick trace of each moved world on both trees (`zz_cls`, positions, route hashes and each
  body's distance to the nearest toe; `scripts/classify.py`, output `classify.txt`):
  - **(i-g): 0.** In no moved world does a body come within its radius of a `T_V` on `main` at or before the first
    difference.
  - **(i-m) by a route or goal answer: 95** harness worlds and the 27 canyon traces. At the first differing tick some
    differing unit's route or goal differs. Canyon: every unit's position is identical at tick 0 and the routes across
    the map carry one more waypoint (`route_len` 15 → 16), the rounding of a plateau corner's toe (its `B` and `L`, 135°
    each, in place of `C`). `enemy-press` 311 (`Solver`, tick 447): unit 1's goal in the bevelled map-corner cell
    `(47, 0)` answers `(46.5, 0.5)` for `(47.5, 0.5)` (the cell's centre no longer admits its radius).
  - **(i-m) by `Horizon`'s wall-shadow query: 136** harness worlds. Positions differ with every route unchanged; the
    first differing units stand 1.48 to 6.09 (median 3.68) from the nearest toe, within the query's reach (the wall
    lookahead, top speed × 18 ticks or more, plus the terrain radius). `cast_wall_shadows` reads the mesh's blocking
    edges (`blocking_segments_within`), which now include the toe; traced for `enemy-press` 311 under `Horizon` (tick
    500: unit 1's route and goal `(46.597, 0.5)` are the same on both trees, its step differs). A4.3's list of
    navigation answers does not name this query; it is recorded here as a mesh read of the same kind.
  - **(ii) and (iii): none.** No moved world shows a stall at a corner: harness `enemy-press` (the moved 227) give-ups
    2,560 → 2,479, deadlocked unit-ticks 5,732 → 5,774 (+0.7 %), done 170 → 169; `gap` 460 and `surround-moving` keep
    their give-ups and done counts (`surround-moving` 795's moving-friend overlap rises 0.042 → 0.137). No funnel
    fallback on either tree in any moved harness world or canyon run (`mesh_funnel_fallbacks` 0 throughout).
    Canyon: player 0 wins every trace on both trees (one `main` trace of 6,000 ticks ends in progress and is won at
    tick 1,888 on the branch), stall give-ups 0 on both; battle lengths move both ways.
  - The horizon scene pins of `enemy-press` 311 are re-pinned with this classification (R5).
  - **Hand-off (A4.5):** these 231 harness worlds and 27 traces are the census list for whichever package later builds
    Horizon WP16 step 2 or another successor of WP-W2 or WP-W3.

  **Throughput (A3.8)**, callgrind instructions per tick (300 measured ticks less 0, over 300), `main` `7d773a3f`
  against the branch (`60c0640e`, with every cap):

  | Row | `main` (M instr/tick) | branch | Change |
  |---|---:|---:|---:|
  | 64×64, 0 | 2.101 | 2.101 | +0.005 % |
  | 64×64, 100 | 9.012 | 9.025 | +0.141 % |
  | **64×64, 400 (B1′)** | 82.522 | 82.612 | +0.109 % |
  | 128×128, 400 | 38.158 | 38.205 | +0.123 % |
  | 256×256, 0 | 33.376 | 33.375 | -0.004 % |
  | **`showcase_canyon`, 400 (B3′)** | 118.249 | 119.266 | +0.860 % |
  | 64×64, 400, spells | 57.168 | 57.279 | +0.195 % |
  | 64×64, 200, hangars | 17.345 | 17.368 | +0.132 % |
  | 64×64, 200, spawners | 16.984 | 17.005 | +0.126 % |
  | 64×64, 100, razed | 15.960 | 15.947 | -0.078 % |
  | 64×64, 80, squads | 18.370 | 18.379 | +0.051 % |
  | B5′ rebuild (`Pathfinder::new`: mesh and clearance), `showcase_canyon` | 22.818 | 27.217 | 1.193× |
  | B5′ rebuild (`Pathfinder::new`: mesh and clearance), `default_arena` | 18.189 | 19.903 | 1.094× |

  - **B1′** +0.109 % (≤ 0.5 %), **B2′** every flat row ≤ +0.195 %, **B3′** canyon +0.860 % (≤ 2 %), all held.
  - **B3′'s projection:** at the 400-unit row's native 70 ticks/s (`main`, the least loaded round) the canyon row
    projects 82.52 M × 70 / 119.27 M = **48.4** ticks/s, below Q0093's 50; `main` itself projects 48.9 (Horizon's
    cost since the bar was set). Measured natively in the same session the canyon row runs 51 ticks/s on both trees
    (`cg/native.txt`, load 12 to 94). Reported for the orchestrator; the bevels' own share is +0.86 %.
  - **B4′:** every row ≥ 51 ticks/s natively on both trees (floor 25).
  - **B5′:** 1.193× (canyon) and 1.094× (`default_arena`) instructions per rebuild, within 1.2×, after `60c0640e`. The
    first form (`31d8bf8c`) cost 1.367× and 1.247×: the clip summary now holds each cell's bevel bits and the edge grid
    packs cut and bevels in one byte, so an unclipped cell is answered in one read. The canyon mesh has 914 triangles
    (502 before); `default_arena` 34 (14).

- **R7. WP4c.**
  - **Review capture** `~/scratch/b250/review/` (`README.txt`, `contact_sheet.png`): physical GPU (radv), one offscreen
    child per tree, the review child replaced for the capture only (`scripts/review_child.py`, never committed).
    Ground-side bevel `(26, 26)` towards `(−1, −1)` and void-side bevel `(40, 1)` towards `(1, −1)` of
    `showcase_canyon`, picked by property; a unit at the deepest admitted point of the corner's diagonal. Radius
    0.3125: `main` 0.0898 behind the toe, branch 0.3135; radius 0.5: `main` 0.3549, branch 0.5013 (A3.3's figures:
    0.088 → `r`).
  - **T-BD and T-K″** (client `diagonal_cliff_tests`, 16 green): the simulation bevels exactly where the mesher cuts on
    all four maps; the deepest drop under an admitted centre in a convex half-cut quadrant of `showcase_canyon` is 0 at
    radius 0.3125 (0.16 before the clip), the fixture's ramp dual cell still reports 3.0 (A3.10).
  - Records: `DESIGN.md` B-250, the drawing plan's Amendment 3, this plan's As built and index row; Q0146 closed.

## 15. Amendment 5: B-286 recorded, WP4b on `main` `e6eedc14` (schema 73 -> 74)

- **Four-build proofs before the merge** (`scripts/proof.sh`; golden replays, sandbox, and `sim_map`'s mesh, route
  and determinism pins, on native debug and release and `wasm32-wasip1` release and debug): the latent form
  `11661fca` (schema 72) and the schema-74 tree `31d8bf8c` both 12 of 12 green (`proof-latent/status`,
  `proof-final/status`).
- **Merge of `origin/main` `e6eedc14`** (creep WP6 to WP8, schema 73): the checksum, its encoding tests, both golden
  fixtures, the sandbox constant and the horizon scene pins are taken from `main` whole. With the caps left out
  (`scripts/nocaps.py`), the merged tree reproduces `main`'s goldens, sandbox (`8_268_859_528_980_207_438`), pocket
  pin and every `horizon_wp21`/`wp23` scene pin except `enemy-press` 311's (native release; four builds in
  `proof-latent73/status`).
- **Schema 73 -> 74 again:** the section `convex-bevels` and the caps; both goldens re-recorded under A3.7 step 2's
  header, the sandbox `468_128_845_794_407_077`, the scene pins with their reasons (`enemy-press` 311's (i-m) trace
  kept); four builds in `proof-head74/status`.
- **B-286:** R3's request is the fifth entry of `known_refused_routes` in the route-check property, citing B-286, §13
  and the `main`-only reproduction; B-286's fix removes it (plan Amendment 5). Q0172 is closed with its answer (a).
