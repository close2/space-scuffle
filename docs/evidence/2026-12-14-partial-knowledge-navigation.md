# Evidence: partial-knowledge navigation (plan `2026-12-14-partial-knowledge-navigation`)

This file records what was read and measured for plan
[`2026-12-14-partial-knowledge-navigation`](../plans/2026-12-14-partial-knowledge-navigation.md) (B-154, B-258,
B-267, B-286; B-289 registered; B-374 and B-375 reserved). Scratch material, never committed, is in
`~/scratch/nav-build/`: the planning probe `~/scratch/plan-nav/probe.diff` applied to the base, the shadow-counter
patch `shadow.patch` and its run script `shadow.sh` with its outputs in `shadow/`, the corpus, golden and property
dumps (`corpus_cap{4,255}.txt`, `golden_{cap4,cap255,r255}.txt`, `property_r{4,255}.txt`, `b286_r255.txt`), the V-1
sweep crate `v1/`, the scratch D-2 prototype `d2_prototype.patch` and its dumps `corpus_d2_*.txt` and
`golden_d2_*.txt`, the trees measured (`trees/`, `git archive`s) and the callgrind driver, runs and outputs (`cg/`).

**Trees.** Base: `origin/main` `9866831a` plus `plan-nav` `8e83a648` (documents only), branch `nav-build`. Round A
builds WP0 to WP2 on it.

## 1. WP0: records, verify items, counters and the ceiling

### 1.1 Records

- **B-154** restated in `DESIGN.md` §4: the cap discards shorter channels under any knowledge (§3.1 of the plan: 254
  of the 7,680 layout requests, 19 `PATH_GOLDEN` requests with no knowledge mask, 24 `CONTOUR_PATH_GOLDEN` requests),
  and the row points at D-1 and D-2.
- **B-267** restated: its four routes are portal-midpoint fallbacks of the legal-only retry (§1.4 below), so it is
  B-286's symptom seen through the route check; the row points at D-4.
- **B-286** restated with its two causes on `9866831a` (the cap; the refinement's oscillation, B-289) and the figures
  of V-5; the row points at D-4.
- **B-289** registered as open and out of scope (plan §14), from the legal-retry plan's Amendment 3 finding (b) and
  its row on branch `tastar-pull` `3b8e6532`, with this plan's figures for B-286's request (48.06 uncapped against
  32.99 for a converging refinement).
- B-374 and B-375 stay reserved; no finding has used them yet.

### 1.2 Verify items (plan §2.3)

| # | Result | How settled |
|---|---|---|
| V-1 | **Holds.** `SimAngle::atan2` uses integer arithmetic only (a 14-step binary search over the sine table with `i128` cross products), so it is identical on every target. A sweep of 3,200,008 directions (400,000 steps round each of eight circles of radius 0.001 to 1,000 world units, inputs quantised to `SimScalar` first) found no backward step (the angle is monotone round the circle) and a largest error of **0.5 binary units** (4.79 × 10⁻⁵ rad) against `f64::atan2` of the same quantised inputs. D-2's pad is therefore stated in binary units: an angle difference of two readings is within one unit of the exact one | scratch crate `~/scratch/nav-build/v1/` against `crates/sim_types` of the base |
| V-2 | **Holds.** `tangent_between` (`funnel.rs`) computes `k = sb·rb − sa·ra`; with equal radii `ρ` the two products are `±ρ` or 0 exactly, so `k` is `ρ (sb − sa)` bit for bit, and the clearance funnel calls the same function with the same arguments a pull would. `L = sqrt(max(|d|² − k², 0))` is zero exactly when `|d|² ≤ k²`: for `|d|² − k² ≥ 2⁻³²` (one raw unit) the Q32.32 square root is at least `2⁻¹⁶`, never zero. So the degenerate case is the only one with `L = 0`, and it includes coincident centres (`d = 0`), where the direction is the zero vector | code reading of `tangent_between`, `SimScalar::sqrt` |
| V-3 | **Holds.** The lane-restricted search counts per (state, word) only through `LaneScratch::visit` (its one caller is `ta_star`'s visit step); the word is on every `Node`. D-2's signature can be keyed by the word as well | `grep` of `visit(` in `navmesh/` |
| V-4 | **Measured** (§1.5): TA*'s inclusive share of the instructions per tick is 0 in `64x64, 400` (no request reaches TA*: every leg is straight) and **4.56 %** in `showcase_canyon`, the largest | callgrind on the base |
| V-5 | **Holds.** B-286's request (`retry_map.rs` of `tastar-pull` `3b8e6532`, byte-identical to the planning probe's copy) on the base: a 58-point fallback of 63.70 on both the bare and the corner map (stage 6, 55 refinement bound hits, 2,545 arrivals discarded); with the retry's cap at 64 a legal 25-point route of 51.77, at 255 a legal 15-point route of 48.06, on both maps | `zz_b286` of the probe, `PN_RCAP` 4, 64, 255 |

### 1.3 The rules, recorded before any code of WP2

**D-2, as built at WP3** (verbatim from the plan, with V-1's pad made concrete):
- Signature of a node at state `σ` (triangle, entry edge): covered, `(σ, apex)`; not covered, `(σ, apex,
  since_apex)`; pinched, or the start node: none (never compared). In a lane search the word is part of `σ`.
- For each signature the search keeps the front of `(L, arrival)` pairs of the arrivals it expanded.
- When a node is popped for expansion, with signature `S` and pair `(L₂, a₂)`, it is dominated when some pair
  `(L₁, a₁)` on `S`'s front has: `apex = Start` (always); a point apex (a free vertex, radius 0): `L₁ ≤ L₂` (the
  derivation's distance `D_i(x) = L_i + t(x)` has no arc term); a circle apex: `α ≥ 0`, where `α` is the angle in
  `(−π, π]`, in the apex side's turning sense, from `a₁` to `a₂` (`SimAngle::atan2` of their cross and dot
  products), and `L₁ + ρ·α + pad ≤ L₂`, with `ρ = r + CORNER_SAFETY_MARGIN` and `pad = ρ · 2π / 65536` (one binary
  unit of arc, V-1).
- A dominated node is not expanded (the legal-only retry defers it, D-4). Otherwise it is expanded and its pair
  joins the front, removing any pair it is no worse than. Ties break on the existing `(f, triangle, node)` order.

**D-5, as built at WP5** (verbatim from the plan): `clamp` (`funnel.rs`) takes from each disc that holds the free end
`F` only its near exit: `t₀ − h` when `t₀ > 0`, `t₀ + h` when `t₀ < 0`, both when `t₀ = 0`; of those, the first by
`|t|` that clears every disc. When none clears, `clamp` returns `None` and `F` stays a point. `CLAMP_PAD` and TA*'s
`clampable` are unchanged.

### 1.4 The reference arm and the planning figures, reproduced

The planning probe applies to the base unchanged. Its dumps on the build tree are identical to the planning dumps in
the columns that do not measure time (start, goal, knowledge, length, fallback, stage, expansions, points):
`corpus_cap4.txt` and `corpus_cap255.txt` (7,680 requests each, MD5 of the first nine columns equal),
`golden_cap4.txt`, `golden_cap255.txt` and `golden_r255.txt` (1,000 requests each, byte-identical). These are P-3's
reference arms for the base. §3.1's and §3.5's figures are therefore the build tree's.

**The route-check property** (`a_fresh_route_passes_the_route_check_under_its_own_knowledge`, seed `0x0B_0263`, 541
routes, 65 of which are not straight), with the legal-only retry's cap at 4 and at 255:

| Route | Start fits | Cap 4 | Retry cap 255 |
|---|---|---|---|
| 9 (B-267 #1) | yes | fallback, 50 points, 73.74, refused | legal, 30.91, accepted |
| 175 (B-267 #2) | yes | fallback, 49 points, 50.95, refused | legal, 29.54, accepted |
| 244 (B-267 #3) | yes | fallback, 39 points, 43.20, refused | legal, 28.19, accepted |
| 347 (B-267 #4) | no | fallback, 38 points, 69.07, refused | legal, 29.62, accepted |
| 420 (B-286) | no | fallback, 58 points, 63.70, refused | legal, 48.06, accepted |
| 203 | no | legal-only retry, 25.21 | legal-only retry, 20.56 |
| 239 | yes | legal-only retry, 33.47 | legal-only retry, 30.78 |
| 342 | yes | legal-only retry, 50.09 | legal-only retry, 46.47 |

The five refused routes are exactly §3.2's, and all five become legal routes the check accepts. **Correction to
§3.2's last sentence:** three other routes change too. They are legal routes of the legal-only retry on both arms,
and the uncapped retry finds a shorter legal channel (−18.5 %, −8.0 %, −7.2 %). No route's acceptance changes
except the five, so the conclusion (B-267 is B-286's fallback) stands, and P-3 and P-5 cover the three.

### 1.5 V-4: TA*'s share of the throughput rows

Scratch driver `~/scratch/nav-build/cg/make.sh` (B-348's `cgdriver/make.sh` with the row chosen by `$CG_ROW`): the
bench's `build_world` and `step_with` for one row, `$CG_TICKS` ticks, checksum printed; base tree `8e83a648`
(`git archive`), default release profile. One callgrind run at 0 and one at 300 ticks; per tick = (Ir@300 − Ir@0) /
300. TA* is `MeshSearch::ta_star` inclusive (it holds `expand`, the funnels and the pulls of goal channels).

| Row | Ir at 0 | Ir at 300 | Per tick | `ta_star` at 0 | `ta_star` at 300 | TA* per tick | Share | Checksum at 300 |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `64x64, 400` | 203,558,996 | 26,168,687,991 | 86,550,430 | — | — | 0 | **0** | `efffbb0574c8a944` |
| `showcase_canyon` | 3,832,517,999 | 40,076,031,049 | 120,811,710 | 3,169,049,729 | 4,822,664,431 | 5,512,049 | **4.56 %** | `4c680d8447855e43` |

The flat row never calls TA*, as §8 predicts. In the canyon, 83 % of the 0-tick run is TA* (the 400 opening
routes, outside the measured ticks); over the run as a whole TA*'s share is 12.0 %. D-3 takes the per-tick share,
since the throughput bar (S-N5) is per tick: **`s = 4.56 %`**. The `64x64, 400` checksum equals the one the
morph-sections evidence records for its head, so the base is that tree.

### 1.6 `q`: the cost of an expansion under D-1

The layout corpus's first 30 layouts of each kind (1,920 requests) under callgrind (scratch test `zz_nav_corpus.rs`,
never committed), base `8e83a648` against the WP2 trees (`git archive` into `trees/`). Every arm expands the same
nodes: the full 7,680-request dumps of the base and of both WP2 commits are byte-identical (709,394 expansions, the
plan's §3.1 figure), which also confirms S-N1 for WP2 on the corpus.

| Arm | Program total | `ta_star` inclusive | `q` |
|---|---:|---:|---:|
| Base | 10,711,981,991 | 5,259,250,074 | 1 |
| WP2 first commit `a2e144fe` (each side's tangent recomputed for every portal end) | 12,396,296,643 | 6,941,820,952 | 1.320 |
| WP2 `99c9b991` (each side keeps its tangent direction) | 11,858,947,812 | 6,404,917,253 | **1.218** |

The second WP2 commit keeps each side's tangent direction from when the side was set (it depends only on the apex
and the side), so a portal end costs one tangent (a square root and a normalisation) instead of up to three. D-3
takes **`q = 1.218`**, the cost of the tree as built.

### 1.7 `w(c)`: expansions under D-2 with ceiling `c`

A scratch prototype of D-2 and D-3 on WP2 (`~/scratch/nav-build/d2_prototype.patch`, never committed): the rule of
§1.3 at the pop (signature, front of every expanded pair, the start, point and circle cases, the pad), then a per-state
count against `c` in place of the visit cap; no deferral (D-4), no lane search (the corpora have none). Flag `PN_D2=c`;
P-3's reference arm is the base's cap 255 (§1.4).

**Layout corpus, 7,680 requests** (`w_cap4` = 709,394):

| `c` | `w(c)` | `w(c) / w_cap4` | Requests where the ceiling discards | Longer than cap 255 | Shorter than cap 4 | Fallbacks |
|---:|---:|---:|---:|---:|---:|---:|
| 16 | 1,330,654 | 1.88 | 862 (11.2 %) | 57 | 245 | 4 |
| 32 | 1,808,143 | 2.55 | 647 (8.4 %) | 34 | 251 | 4 |
| 64 | 2,333,264 | 3.29 | 425 (5.5 %) | 18 | 254 | 6 |
| 128 | 2,848,476 | 4.02 | 246 (3.2 %) | 14 | 256 | 5 |
| 256 | 3,390,796 | 4.78 | 136 (1.8 %) | 13 | 258 | 4 |
| 512 | 3,933,284 | 5.54 | 61 (0.8 %) | 14 | 258 | 3 |

**Golden corpora, 1,000 requests** (`w_cap4` = 139,882): `c` 16: 263,525 (× 1.88), 15 routes longer than cap 255, 32
shorter than cap 4; `c` 64: 611,833 (× 4.37), 7 longer, 36 shorter; `c` 512: 2,439,723 (× 17.4), 2 longer, 37 shorter.

Readings, none of them a tuning input:
- **The rule's choice is good.** At `c` ≥ 64 the prototype shortens as many layout requests against cap 4 as the
  uncapped search does (254 to 258, against its 254) and leaves 13 to 18 routes longer than uncapped, against the
  point-funnel prototype's 51 (§3.5). The worst at `c` ≤ 256 is 2.91 % (per-cell contours 85 q 12). At `c` 512 one
  route is 60.7 % longer (per-cell squares 8 q 2): a fallback on the base, which the uncapped retry routes legally at
  46.50 and the prototype, without D-4's deferral, routes at 74.74 (at `c` ≤ 256 it falls back as on the base). That is
  the case D-4 exists for.
- **The ceiling binds.** The plan predicted that it never binds (§8, D-3). It discards arrivals on 0.8 % to 11.2 %
  of the requests for every `c` measured; S-N3's threshold is 0.1 %. Arrivals that no front covers stay numerous:
  uncovered arrivals whose channels since the apex differ, and pinched ones (638 requests, 8.3 %, have pinched nodes;
  about 17 % of the nodes of P-2's maps are pinched). A variant that does not pass `pinched` to the children (scratch flag
  `PN_NOSTICKY`) changes little: at `c` 64, 401 binding requests instead of 425 and × 3.12 instead of × 3.29.
- `dominated_lost` (D-2 step 4) was not counted: S-N6 (§1.8) stops the build before WP3, which builds the rule it
  counts.

### 1.8 The ceiling's derivation: S-N6 fires

`NAV_TA_STAR_STATE_EXPANSIONS` is the largest `c` of §1.7 with `s × (w(c) / w_cap4 × q − 1) ≤ 1 %`. With
`s = 4.56 %` and `q = 1.218`, the condition is `w(c) / w_cap4 ≤ (1 + 0.01 / s) / q = 1.001`, and the smallest
measured ratio is 1.88 (`c` 16). **No `c` satisfies it.** D-1 alone, with no added expansion, gives
`4.56 % × 0.218 = 0.99 %`, at the limit. The derived costs are 5.9 % at `c` 16, 13.7 % at 64 and 26.2 % at 512.

**S-N6 fires** ("D-3's derivation gives a ceiling below 64"): the build stops before WP3, and the orchestrator files
§13's proposed question (next free number Q0221). Round A (WP0 to WP2) is complete and latent. Nothing was tuned: the
rule, the bar and the list of `c` are the plan's; the one change after a measurement (§1.6's tangent caching) changes
no result and was made because a side's tangent was being computed up to three times, not to meet the bar (the bar
is still missed).

### 1.9 The row itself: `showcase_canyon` with D-1 and with the prototype

D-3's formula reads the expansions of the route corpora, which are partial-knowledge requests, as a proxy for the
throughput row. Measured directly on the canyon row (the §1.5 driver, callgrind at 0 and 300 ticks):

| Arm | Per tick | Against the base | TA* per tick | Checksum at 300 |
|---|---:|---:|---:|---|
| Base `8e83a648` | 120,811,710 | — | 5,512,049 | `4c680d8447855e43` |
| WP2 `a2e144fe` (latent) | 123,188,530 | +1.97 % | 7,886,185 (× 1.43) | `4c680d8447855e43` |
| WP2 `a2e144fe` + the D-2 prototype, `c` 16, 64 or 512 | 123,034,458 | +1.84 % | 7,738,140 (× 1.40) | `4c680d8447855e43` |
| WP2 `99c9b991` (latent) | 122,191,984 | **+1.14 %** | 6,889,558 (× 1.25) | `4c680d8447855e43` |

- In the canyon the prototype's ceiling never binds: `c` 16, 64 and 512 give the same instruction counts, and fewer
  expansions than cap 4 (its 0-tick run, the 400 opening routes, is 5.8 % cheaper than WP2's). Its routes there give
  the base's checksum.
- The row's cost is D-1's price per expansion, not added expansions: the prototype on the first WP2 commit cost
  +1.84 %, below that commit's latent +1.97 %. With the tangent caching, WP2 alone costs +1.14 %; the prototype was
  not re-measured on it.
- So on the row S-N5 judges, dominance as prototyped would stay within S-N5's +2 % per-row bar, while D-3's
  derivation, which reads the corpora, admits no ceiling. Which reading governs is the orchestrator's (§13's question
  or an amendment); the build does not choose.

### 1.10 §8's shadow counter: which worlds the cap's removal can move

Scratch patch `~/scratch/nav-build/shadow.patch` (the planning probe plus a shadow arm): every route request that
reaches TA* is searched twice, first with the visit cap at 255 in both searches (the uncapped arm), then as on the
base (whose result is returned, with every scratch state restored, so each world runs exactly as on the base). A
request whose waypoints differ is logged with its test. Run by `shadow.sh` over every test target of `sim_map`,
`sim_core` and `sim_fixtures` (release), the throughput bench (`--bench`, every row, three repeats) and the movement
harness's development range (seeds 1 to 1,000 of the gap, arc, cross, corridor and corner families). The uncapped arm
is the upper reference: D-2's routes lie between it and the base's (§1.7).

| Where | Requests that differ | Tests or rows |
|---|---:|---|
| `sim_core/golden_replay_tests`, `sc2_who_wins_matchup_matrix_tests`, `determinism_lockstep_tests`, `full_match_tests`, `scenario_tests`, every `horizon_*` target | **0** | — |
| Movement harness, development range, five families × 1,000 seeds | **0** | — |
| `sim_fixtures` (trace, harness and fixture tests) | 0 | — |
| `sim_core/group_routing_tests` | 46 | `g4b_g5_the_g1_battle_is_deterministic_and_survives_its_leader` (33), `g1_the_q0079_split_closes` (13) |
| `sim_core/collision_and_immobility_tests` | 20 | `test_live_battle_scenario_dual_ramp_traversal` |
| `sim_core/route_following_tests` | 1 | `a_seen_structure_refuses_the_leg_and_the_route_goes_round_it` |
| `sim_core` unit tests | 61 | `a_fresh_route_passes_the_route_check_under_its_own_knowledge` (the route-check property, §1.4) |
| Throughput bench | 1,104 (1,074 shorter, 18 longer, 12 fallbacks on both arms) | not attributed to rows by the counter; their goals are (56, 56) and (8, 8), with radii 0.375 and 0.5 |
| `sim_map/validation_golden_tests` | 86 | `PATH_GOLDEN`, `CONTOUR_PATH_GOLDEN` and their digests (§3.1's 43 changed routes) |
| `sim_map/pathfinding_properties`, `funnel_tests`, `convex_bevel_tests` | 33, 12, 30 | the partial-knowledge oracle properties, `free_vertices_beside_a_wall_stay_points`, the bevel fixtures |

- **The prediction holds where it was made:** no golden replay, no matrix battle at its seeds of record and no
  harness scene of the development range has a request whose route the cap decides. Every exposed world has a
  structure or terrain between a unit and its goal.
- The flat `64x64, 400` row never reaches TA* (§1.5). The canyon row's routes are unchanged under the D-2 prototype
  (§1.9).
- Not covered: `sim_map`'s `diagonal_walkability_tests` (stopped after 14 minutes: the uncapped arm on its lattice
  fixtures does not finish, as the homotopy probe did not in §3.5), and `ramp_traversal_tests`, `wall_off_tests` and
  `navmesh_tests`, skipped with it to keep the run short; their routes are no pinned world.
- `pathfinding_properties` failed in this run on `open_corner_routes_keep_the_uniform_channel_and_their_guarantees`
  for a case proptest drew; the base fails it too, without the shadow (B-376, registered at WP1).

## 2. Round B: WP3 to WP5 (implementation agent, 2026-12-14)

**Tree.** `nav-build` with `origin/main` `2d223000` merged (`31e6cb73`; documents only since round A, so the base
of every comparison stays `8e83a648`'s code). WP3 `54450719`, WP4 `58cfe6b7`, WP5 `9fbe9c79` reverted by `d51fb1dc`.
Scratch: `~/scratch/nav-build/ceil/` (drivers `make2.sh`, build, run and corpus scripts, dumps, `cmp.py`), trees
`trees/wp3_{16,…,512}` (WP3 with each ceiling) and `trees/wp4_512`.

### 2.1 WP3 as built

D-2 as recorded in §1.3, in `navmesh/clearance.rs` (`Signature`, `Arrival`, `no_worse`, the table `Fronts`) and
`search.rs` (`admit` at the pop, `certify`, `begin`). The table keeps, per (triangle, entry edge) state and lane word,
the expansions (which the ceiling bounds) and per signature a front; the lane search's visit lists are gone, so V-3's
key is the table's (state, word) group. Unit tests: P-1 `dominance_keeps_the_least_clearance_channel`, P-12's
per-state half `no_state_exceeds_the_ceiling`, the rule's arc and sense and the table's bookkeeping in
`clearance.rs`. `the_ceiling_bounds_a_pass` (P-12) reads the ceiling.

**P-1, as built.** The plan's exhaustive arm (no dominance, no ceiling) does not end on a request none of whose goal
channels is unpinched: no model incumbent ever stops it, and it enumerates the simple channels of a 24 × 24 map (map
8 of the set, stopped after 40 minutes). So both arms run TA*'s search with S11's termination on the least model
length (the clearance path to the goal of an unpinched channel; `f` bounds it from below) under one per-state guard
of 255 expansions, and a request on which the guard discards an arrival in either arm is not decided. On 128 maps:
**553 decided requests, 0 differ** (to one raw unit), 44 undecided; 79,618 expansions with dominance, 139,667
without. D-2 is sound on the model wherever the comparison decides.

### 2.2 The ceiling (Amendment 1)

**Corpus counts per ceiling** (WP3 trees; `cmp.py`; reference arms §1.4: "uncapped" is the base's cap 255):

| `c` | Layout `w(c)` (× cap 4) | Layout requests where it binds (all uncertified) | Longer than uncapped | Shorter than cap 4 | New fallbacks | Golden binds | Golden longer than uncapped |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 16 | 1,332,181 (× 1.88) | 862 (11.22 %) | 57 | 245 | 0 | 146 (14.6 %) | 15 |
| 32 | 1,811,781 (× 2.55) | 648 (8.44 %) | 34 | 251 | 0 | 116 (11.6 %) | 8 |
| 64 | 2,340,075 (× 3.30) | 426 (5.55 %) | 18 | 254 | 2 | 93 (9.3 %) | 7 |
| 128 | 2,860,861 (× 4.03) | 246 (3.20 %) | 14 | 256 | 1 | 77 (7.7 %) | 3 |
| 256 | 3,410,635 (× 4.81) | 138 (1.80 %) | 13 | 258 | 1 | 47 (4.7 %) | 2 |
| 512 | 3,960,847 (× 5.58) | 62 (0.81 %) | 14 | 258 | 1 | 28 (2.8 %) | 2 |

The figures agree with the round A prototype (§1.7) within a few expansions. A first run gave identical figures for
every `c`: cargo hashes path packages relative to the workspace root, so six copied trees whose sources predate the
first build reused its artefacts. Each tree was then built in its own target directory; the table is that run.

**Throughput per ceiling:** queued as unit `ss-nav-ceil` (`~/scratch/nav-build/ceil/run.sh` under the gate lock: callgrind on `64x64, 400`, `perf stat -e instructions:u` on `showcase_canyon`, `128x128, 400` and the razed-structures row, at 0 and 300 measured ticks after each row's warm ticks, for the base and the six WP3 trees; outputs in `ceil/out/`, statuses in `ceil/run.status`, done marker `ceil/DONE`). The value of `NAV_TA_STAR_STATE_EXPANSIONS` is set from it, as Amendment 1 says, in the round that reads it.

### 2.3 WP4: the legal-only retry defers

D-4's text leaves one point open: "a deferred arrival dominated again is not deferred a second time but dropped".
Read literally (a revived arrival compared again with the fronts as they stand), every revived arrival is dropped,
since the pair that dominated it, or a better one, is still on its front, and the revival would do nothing. As
built: a revived arrival is expanded without a second comparison (so each arrival is deferred at most once), and its
own dominated descendants are deferred in turn and revived when the open list next empties with no legal incumbent.
The ceiling bounds the pass. This is the reading under which the plan's property (a channel is dropped only after its
dominator's subtree was searched with no legal route, or at the ceiling) has content.

- **P-4 green:** `a_legal_channel_is_never_given_up_for_a_fallback` (B-286, bare and corner maps).
- **P-5 on the corpora** (WP4 tree, ceiling 512, `trees/wp4_512`): the layout and golden figures equal WP3's at 512
  except one golden request that binds the ceiling once more (29 against 28). No request falls back while the
  uncapped arm routes it legally. One layout request falls back that the base (cap 4) routes, **`pc 59 q9`**: the
  base routes it legally at 53.66 (a retry, the probe's stage 4), the uncapped arm falls back too (41 points), and so does
  every ceiling from 64 up (WP3 and WP4 alike). So R-2 holds for it, but it is a new fallback against the base.
- **P-6 red.** In the route-check property (`a_fresh_route_passes_the_route_check_under_its_own_knowledge`, seed
  `0x0B_0263`, 48 × 48 map) the five pinned routes of B-267 and B-286 now pass the route check. One route that the
  base accepts is now refused: start (37.4109, 25.6184), goal (42.8857, 5.3800), radius 0.6330 (wedged start).
  - Base: 7 points, 21.4682, 399 expansions: (37.4109, 25.6184), (37.6334, 25.7556), (37.6793, 25.0707),
    (37.5000, 24.5347), (41.6459, 12.4720), (41.6729, 12.3668), (42.8857, 5.3800).
  - WP4: 5 points, 21.3377, 3,485 expansions, the ceiling binding (uncertified), no revival: (37.4109, 25.6184),
    (37.6334, 25.7556), (41.6538, 12.4475), (41.6729, 12.3668), (42.8857, 5.3800).
  - The disc does not fit at the first two waypoints, so leg 1, from (37.6334, 25.7556), is a wedged leg. The
    search's legality check holds a wedged leg to the request's knowledge at radius 0 (`is_legal`). The route check
    holds it to `MotionPolicy::route_permits_segment` on the true map, which refuses it. The base's channel steps
    out of the wedge by two more waypoints and never asks. This is one of B-267's mechanisms (one of its four routes
    starts wedged), met on a channel that dominance chose. With the ceiling raised to 65,535 the property did not
    finish within 42 minutes, so whether the ceiling or the rule chose this channel is not settled.
- **Cost seen in passing:** the route-check property runs in 2.1 s (release) on the base and in 161 s on WP4, and
  `the_ceiling_bounds_a_pass` (P-12's lattice) in 78 s. The per-cell knowledge maps are D-3's worst case.

### 2.4 WP5 withdrawn (D-5)

D-5 built as planned (`9fbe9c79`): the clamp lists only each disc's near exit and returns `None` when none clears.
The three B-258 cases pass (`b258_the_clamp_keeps_to_the_near_exit`, un-ignored, `B258_CASES` deleted) and
`the_clamp_clears_every_disc` holds with `None` allowed. Two acceptance properties fail:
- **P-8** (`a_clamped_end_stays_on_its_side`, seed `0xb255`): 355 of 8,503 clamps lie beyond the foot of a disc
  centre, e.g. `F` (25.0, 24.75), `u` (0.6508, 0.7593), disc at (25.25, 24.5) with `t₀` −0.027, clamped point
  (24.9049, 24.6390) at `t` −0.146. The near exit of a second disc (centre beyond `F`) lies behind this disc's foot,
  so D-5's derivation (a near exit keeps `F` on its own side of every vertex whose disc it leaves) holds per disc but
  not across two discs whose centres straddle `F`'s perpendicular.
- **P-7** (`free_vertices_beside_a_wall_stay_points`): six cases that pass on the base now fail, all symmetry 7,
  radius 1.0, side 3, rows 0 to 5, each route 1.088 times the structure-free route (14.7065 against 13.5167 at row 0),
  over the property's 1.01 bound. No case falls back.

S-N4 names fallbacks; these are failures of WP5's own acceptance (P-7, P-8), and §9's closing rule makes a failure a
stop. WP5 is withdrawn as S-N4 prescribes: reverted (`d51fb1dc`), B-258 stays open with this trace. Log:
`~/scratch/nav-build/wp5_failures.log`.

### 2.5 S-N2 fires: the build stops before WP6

P-3 on the WP4 tree (ceiling 512) against the uncapped arm: 14 layout routes and 2 golden routes are longer. None is
traced to `refine`'s outside vertex, a clamp or `D-H8` (S-N2 asks for that trace on every one); several are longer
than the base's cap 4 too:

| Request | Cap 4 | Uncapped | WP4 | Against uncapped | Ceiling binds |
|---|---:|---:|---:|---:|---|
| layout `ws 8 q6` | 46.397 | 46.397 | 46.399 | +0.004 % | no |
| layout `ws 28 q1` | 61.477 | 61.477 | 61.511 | +0.056 % | no |
| **layout `ps 8 q2`** | fallback 60.191 | 46.504 | 74.740 | **+60.717 %** | yes |
| layout `ps 44 q0` | 29.197 | 27.732 | 27.789 | +0.204 % | no |
| layout `ps 97 q1` | 36.830 | 36.830 | 37.172 | +0.930 % | no |
| layout `pc 16 q3` | 62.450 | 62.333 | 62.354 | +0.034 % | no |
| layout `pc 19 q4` | 65.187 | 65.136 | 65.423 | +0.441 % | no |
| layout `pc 50 q3` | 16.068 | 16.028 | 16.045 | +0.105 % | no |
| layout `pc 55 q5` | 52.069 | 50.601 | 51.003 | +0.794 % | yes |
| layout `pc 58 q13` | 48.591 | 48.192 | 48.591 | +0.828 % | no |
| layout `pc 67 q6` | 53.395 | 53.336 | 53.376 | +0.075 % | no |
| layout `pc 85 q12` | 56.067 | 56.067 | 57.698 | +2.909 % | no |
| layout `pc 98 q12` | 61.299 | 61.201 | 61.440 | +0.391 % | no |
| layout `pc 102 q2` | 58.224 | 58.224 | 58.399 | +0.300 % | no |
| golden `path 335` | 45.338 | 45.331 | 46.364 | +2.280 % | no |
| golden `contour 139` | 42.145 | 41.999 | 42.145 | +0.346 % | no |

`ps 8 q2` is the case §1.7 said D-4 exists for. D-4 does not reach it: the retry finds a legal channel (74.74) without
ever emptying its open list, so nothing is revived, while the shorter legal channel (46.50) was pruned by an arrival
whose own pull is illegal. D-4 revives only when no legal route is found at all. Together with P-6's refusal (§2.3), S-N2
stops the build before WP6: no pin is re-recorded, and the route pins and goldens are red on this branch by design
(§6), as between WP3 and WP6.

## 3. S-N2 diagnosed (design round, 2026-12-14; scratch probes, never committed)

**Tree and probe.** A copy of `nav-build` `7d8111cf` (`trees/wp4_512`, WP4 with ceiling 512) at
`~/scratch/nav-sn2/tree`, with the switches and traces of `~/scratch/nav-sn2/probe.diff`: `PN_NODOM` (dominance off),
`PN_CEIL` (the ceiling), `PN_REVIVE` (1: revive deferred arrivals whose `f` is below the legal incumbent before the
retry ends; 2: no dominance in the legal-only retry), `PN_CLAMPFLAG` (a clearance funnel that left out a clampable
end, here or in an ancestor, may be dominated but never joins a front), per-request traces of every goal arrival
(its pull, its model length, legality, anchors, channel) and of every dominance event on a watched channel, and in
`sim_core` `PN_WEDGED_KNOWN` (below). Outputs: `~/scratch/nav-sn2/out/`; scripts `~/scratch/nav-sn2/scripts/`.
The arms are runtime switches of one build: **a0** as built, **a1** `PN_REVIVE=2`, **a2** `PN_REVIVE=2 PN_CLAMPFLAG=1`;
the reference ("uncapped") is the base's cap 255 (§1.4), reproduced per traced request by `PN_NODOM=1 PN_CEIL=255`
on the same tree. a0's layout dump is identical to round B's `corpus_wp4_512.txt` (MD5 of the first nine columns).

### 3.1 `ps 8 q2` (+60.7 %): D-4's revival order

Every pass of the normal search returns the illegal 43.11 (channel `224, 90, 98, 95, …`). In the legal-only retry,
the reference's legal channel (`224, 90, 92, 114, …, 82, 36, …`, pull 46.50) reaches state (36 from 82) with
`L` 19.71 and is dominated there by an arrival of the illegal channel's family (`L` 18.53, covered, apex vertex 47,
right). Every goal pull of the dominator's subtree is illegal (43.11). The retry then finds a legal detour of 74.74
long before its open list empties, so D-4, which revives only when no legal incumbent exists, never revives the
deferred arrival (its `f` 35.76 lies far below 74.74).
- With revival before the retry ends (`PN_REVIVE=1`): 73.96. The revived arrivals arrive after the detour has spent
  the states' budgets, and the ceiling cuts them (`f_cut` 28.47).
- With no dominance in the retry (`PN_REVIVE=2`): **46.504**, the reference's route.

**Cause:** dominance compares model lengths; the retry asks for the shortest *legal* channel, a question the model
cannot answer (D-4's own premise: a dominator's pull can be illegal). Deferral reorders the retry away from `f`
order, and a legal incumbent stops it before the deferred channels return. Not the signature, not the ceiling.

### 3.2 The thirteen first-pass layout routes: the pull, not the rule

All thirteen are produced by the normal search's first pass in both arms (stage 1, legal). For each, the probe
watched the reference's channel `C₂X` in the as-built search, found the arrival where it was dominated (state `σ`,
dominator `C₁`), and looked up `C₁X`:
- **`C₁X` is a channel in every case** (no repeated triangle: D-2 step 4's loss never occurs), and the as-built search
  reached it as a goal channel.
- **Its model length is no greater than the reference's in every case** (equal in nine, smaller in four). So D-2 is
  sound on the model on all thirteen. None is an unsoundness of the signature, of the apex-length comparison or of
  the ceiling (`pc 55 q5` binds it, but its match was found anyway).
- **The excess is the pull's.** `C₁X`'s pull is longer than its model, or illegal, where `C₂X`'s is not:

| Request | Ref. pull / model | `C₁X` pull / model | What `C₁X`'s pull adds (its anchors) | Kind |
|---|---|---|---|---|
| `ws 8 q6` | 46.3973 / 46.4074 | 46.3992 / 46.4027 | none; the reference's pull is 0.010 below its own model (an extra rounded free vertex, inscribed chords) | emission |
| `ws 28 q1` | 61.4773 / 61.4888 | 68.0936 / 61.4861, illegal | five clamped ends (`Pass`) | clamp |
| `ps 44 q0` | 27.7322 / 27.7354 | 27.7887 / 27.7340 | a D-A3 departure: the start lies 0.707 from vertex 31, inside its circle (ρ 0.925) | departure |
| `ps 97 q1` | 36.8295 / 36.8296 | 37.1720 / 36.8296 | one clamped end | clamp |
| `pc 16 q3` | 62.3327 / 61.9012 | 63.5503 / 61.8486, illegal | two clamped ends | clamp |
| `pc 19 q4` | 65.1361 / 65.1384 | 65.4233 / 65.1384 | clampable vertex 24 rounded as a circle (left out of the model) | clamp |
| `pc 50 q3` | 16.0278 / 16.0293 | 16.1848 / 16.0293 | one clamped end | clamp |
| `pc 55 q5` | 50.6014 / 50.6060 | 51.1192 / 50.6060 | three clamped ends | clamp |
| `pc 58 q13` | 48.1922 / 48.1990 | 48.5913 / 48.0426 | vertex 92, not a portal end of the channel | `refine` outside vertex |
| `pc 67 q6` | 53.3359 / 53.3375 | 53.5661 / 53.3375 | clampable vertex 47 rounded as a circle | clamp |
| `pc 85 q12` | 56.0672 / 56.0767 | 57.7195 / 56.0767 | two clamped ends | clamp |
| `pc 98 q12` | 61.2007 / 61.3440 | 62.4571 / 61.3440, illegal | two clamped ends | clamp |
| `pc 102 q2` | 58.2238 / 58.2244 | 58.5606 / 58.2244 | three clamped ends | clamp |

Ten of the thirteen are the clamp: the clearance funnel leaves a clampable end out (D-1, as the point funnel does), so
its model of a channel holding one is a relaxation, while the pull clamps that end (a `Pass` anchor) or rounds it.
Under per-cell knowledge (`ps`, `pc`) free vertices beside known structures are common, so such channels are common,
and a relaxed model wins the comparison against a channel whose model is exact. The rule is sound on its model; the
model is too coarse exactly where partial knowledge makes clamps.

### 3.3 The two golden routes

- **`CONTOUR_PATH_GOLDEN` 139** (+0.35 %): two channels with the same model (42.0039); the as-built search keeps the
  first, whose pull clamps two ends (42.1636, then 42.1447 by another channel), and drops the reference's
  (41.9995, no clamp). **Clamp.**
- **`PATH_GOLDEN` 335** (+2.28 %, no knowledge mask): the as-built first pass finds the reference's legal 45.3311,
  then a channel whose pull (41.6288, model 46.46) runs through two vertices outside its channel and is illegal; being
  shorter, it replaces the legal incumbent, and the pinned retry returns 46.36. The reference's cap cuts that channel
  (`f_cut` 36.65) before it is reached. **`refine` outside vertex**, displacing a legal incumbent.

### 3.4 P-6: not dominance, the route check's wedged leg

With dominance off and the ceiling at 255 (`PN_NODOM=1 PN_CEIL=255`) the property returns the same 21.3377 route for
(37.4109, 25.6184) → (42.8857, 5.3800) and refuses it the same way, so the refusal comes from widening the search
(B-154's fix itself), not from D-2 to D-4. The ceiling does not bind on it (`f_cut` none). Leg by leg:
the refused leg (37.6334, 25.7556) → (41.6538, 12.4475) starts where the disc does not fit; it is clear at radius
0 under the request's knowledge (`is_legal`'s rule for a wedged leg) and blocked at radius 0 on the true map: it
crosses a structure the unit has not seen. `route_is_usable` (`movement/locomotion.rs`) holds a wedged leg after the
first to `MotionPolicy::route_permits_segment` on the true map, while its first leg goes to `known_leg_permits`, the
knowledge rule of D-K (B-263: "a route is refused only for what its search could have avoided"). The wedged branch's
own comment says it holds those legs "as the search held them", which it does not.

With wedged legs held to `known_leg_permits` (`PN_WEDGED_KNOWN=1`): the property refuses **no** route under a2 and
under the cap-255 reference (its assertion then fails only because `known_refused_routes()` still lists the five
pins that WP6 empties), and on the base (cap 4) it passes unchanged (the five B-267/B-286 refusals are fallbacks, not
wedged legs).

### 3.5 The arms on the corpora (against the uncapped reference)

| Arm | Layout longer | Layout `w` (× cap 4) | Layout binds | Golden longer | Golden `w` (× cap 4) | Golden binds | Fallbacks where the reference is legal |
|---|---:|---:|---:|---:|---:|---:|---:|
| a0 (as built) | 14 (worst +60.7 %) | × 5.58 | 0.81 % | 2 (+2.28 %) | × 17.5 | 2.9 % | 0 |
| a1 (no dominance in the retry) | 13 (worst +2.91 %) | × 5.58 | 0.81 % | 2 (+2.28 %) | × 17.5 | 2.9 % | 0 |
| a2 (a1 + clamped funnels never dominate) | **2** (`ws 8 q6` +0.004 %, `ps 44 q0` +0.20 %) | × 11.11 | 1.77 % | **0** | × 30.3 | 4.6 % | 0 |

- a2's two residuals are the emission and departure kinds of §3.2, neither a clamp nor `refine`.
- New fallbacks against the base (cap 4): a0 has `pc 59 q9`; a1 and a2 have `pc 59 q9` and `ps 59 q9`. The reference
  falls back on both too, with its ceiling binding in the retry (uncertified): the wider retry spends the states'
  budgets on shorter illegal channels before the legal channel cap 4 reached. R-2 (P-5) holds; the fallback against
  the base is a residual of the retry's ceiling, not of dominance.
- **P-4** (`a_legal_channel_is_never_given_up_for_a_fallback`) and **P-12** (`the_ceiling_bounds_a_pass`) pass under
  a0, a1 and a2.
- **Throughput rows** (the probe build, `perf stat -e instructions:u`, 300 ticks after the row's warm ticks, not under
  the gate lock; comparable between arms only, as the probe reads its switches per request): `showcase_canyon`
  120,902,124 / 120,902,037 / 120,900,742 per tick, `128x128, 400` 40,048,552 / 40,045,721 / 40,048,554, razed
  38,683,804 / 38,683,530 / 38,685,184 (a0 / a1 / a2), checksums identical across arms (canyon `4c680d8447855e43`, the
  base's). Neither change reaches a throughput row. The ceiling's own measurement (`ss-nav-ceil`) has still not run.

## 4. Round C: Amendments 2 and 3 built, the ceiling measured, S-N5 fires (implementation agent, 2026-12-14)

**Tree.** `nav-build` with `origin/main` `a337a130` merged (`993b8798`; cast facing, no `sim_map` change, so every
reference arm of §1.4 still applies). WP3a and WP4′ `84469ccc`, WP4b `911575dc`. Scratch: `~/scratch/nav-build/c/`
(`run.sh`, the queued unit `ss-nav-c`; `p3/` the corpus dumps; `out/` the ceiling runs; `razed/` the attribution;
`ceil.py`, `p3cmp.py`, `razed/attr.py`); trees `trees/am_{16,…,512}` (`911575dc` with each ceiling) and
`trees/main_c` (`a337a130`), each driver built in its own target directory (MD5s all differ).

### 4.1 As built

- **WP3a (Amendment 2 part 2).** `ClearanceFunnel::relaxed`, set in `advance` for every portal with a clampable end
  (whichever end the step reaches, so the incremental and the recomputed funnel set it alike) and inherited. `admit`
  compares a relaxed arrival but records it on no front. P-2: 158,902 nodes, 65,746 relaxed, 0 diverged. P-1
  unchanged: 553 decided requests, 0 differ, 44 undecided. Unit test
  `a_left_out_clampable_end_relaxes_the_funnel_for_good`.
- **WP4′ (part 1).** The legal-only pass compares nothing; `deferred_arrivals`, `revived`, `next_open`,
  `MeshSearch::deferred` and `Pathfinder::mesh_deferred_arrivals` are removed. Unit test
  `the_legal_only_pass_compares_nothing`: on 64 small maps, 308 requests whose legal-only pass expands the same nodes
  and reaches the same least model length with the rule on and off (the first pass prunes on 91 of them).
- **WP4b (part 3, B-374).** `route_is_usable` holds a wedged leg after the first to `known_leg_permits`.
  `MotionPolicy::route_permits_segment` had no other caller and is removed (`known_leg_permits` asks in the request's
  class, the body's route class, so a jumper's leg keeps its cliff). The route-check property refuses no route and
  counts at least one wedged later leg through an unseen structure.
- P-4 (`a_legal_channel_is_never_given_up_for_a_fallback`) green.

### 4.2 The diagnosis figures, confirmed (P-3)

On `trees/am_512` (ceiling 512), the layout corpus and the golden corpora are **identical, request by request (length
and fallback), to the design round's arm a2** (§3.5): 0 of 7,680 and 0 of 1,000 differ.

| Corpus | Longer than uncapped | Expansions (× cap 4) | Ceiling binds (uncertified) | New fallbacks against cap 4 | Fallbacks where uncapped is legal |
|---|---:|---:|---:|---:|---:|
| Layout, 7,680 | **2**: `ws 8 q6` +0.004 % (emission), `ps 44 q0` +0.204 % (D-A3 departure) | × 11.11 | 136 (1.77 %) | 2: `pc 59 q9`, `ps 59 q9` (B-375) | 0 |
| Golden, 1,000 | **0** | × 30.32 | 46 (4.60 %) | 0 | 0 |

13 → 2 layout and 2 → 0 golden, as Amendment 2 predicted; both remaining routes are the causes Amendment 3 admits.
P-5 holds. No other longer route exists, so S-N2 does not fire.

### 4.3 The ceiling (Amendment 1, on the amended tree): S-N5 fires on the razed row

Per measured tick (300 ticks minus 0, after each row's warm ticks): callgrind `Ir` for `64x64, 400`, `perf stat -e
instructions:u` for the others, run under the gate lock by `ss-nav-c`; against `main` `a337a130`; the world checksum
after the run's last tick.

| Ceiling | `64x64, 400` | `showcase_canyon` | `128x128, 400` | `razed` (12 razed structures) |
|---|---:|---:|---:|---:|
| `main` | 86,555,812, `efffbb05…` | 119,735,253, `4c680d84…` | 40,047,985, `72fbe53c…` | 29,092,445, `99f7f322…` |
| 16 | +0.005 %, same | +0.89 %, same | −0.01 %, same | **+17.55 %**, `2bddbb9c…` |
| 32 | +0.005 %, same | +0.89 %, same | −0.01 %, same | **+9.06 %**, `86970508…` |
| 64 | +0.005 %, same | +0.89 %, same | −0.01 %, same | **+5.31 %**, `c6dd8359…` |
| 128 | +0.005 %, same | +0.89 %, same | −0.01 %, same | **+54.59 %**, `9b8e7955…` |
| 256 | +0.005 %, same | +0.89 %, same | −0.01 %, same | **+81.42 %**, `ea3e1798…` |
| 512 | +0.005 %, same | +0.89 %, same | −0.01 %, same | **+32.72 %**, `2951a3d4…` |

- Three rows are within the bar at every ceiling and keep `main`'s world: the flat row never reaches TA*, the canyon
  row's cost is D-1's (as in §1.9, +1.14 % then; +0.89 % now), and the 128 row is unchanged.
- **The razed row exceeds +2 % at every ceiling, and its world moves at every ceiling, differently for each.** By
  Amendment 1 ("if even 16 exceeds the bar on a row, stop and report"), S-N5 fires. `NAV_TA_STAR_STATE_EXPANSIONS`
  stays 512 on the branch, unset by measurement.
- The cost is not monotone in the ceiling because each ceiling's battle is a different battle: the razed row's units
  route under partial knowledge round structures (WP-K made it the only world that moved then too, `DESIGN.md` §5),
  so a different channel at one request changes the fight that follows.

**Attribution** (callgrind on the razed row, self cost per measured tick by function, grouped; `razed/attr.py`):

| Group | `main` | ceiling 16 | Difference |
|---|---:|---:|---:|
| D-1, the clearance funnel (`ClearanceFunnel::*`, `clearance_tangent`, `tangent_between`, the apex trie) | 137,811 | 1,056,554 | +918,743 |
| D-2, the dominance table (`Fronts::*`, `admit`, `no_worse`) | 31,242 | 28,191 | −3,051 |
| The rest of the mesh search (TA*, pulls, segment predicates, `Access::open`) | 8,767,756 | 11,008,569 | +2,240,813 |
| The rest of `sim_map` (grid, vision, footprints) | 3,209,193 | 3,193,867 | −15,326 |
| Everything else (the battle; `SimAngle::atan2`, shared with the funnel's arcs) | 17,033,719 | 19,010,633 | +1,976,914 |
| Total (callgrind, per measured tick) | 29,179,722 | 34,297,813 | +5,118,091 (+17.54 %) |

The same breakdown at ceiling 512 was stopped after 55 minutes under callgrind (its warm ticks alone ran longer
than the whole of ceiling 16's run); the perf figure above stands for it.

At ceiling 16, of the +5.12 M a tick: D-1's funnel (`ClearanceFunnel::*`, `clearance_tangent`, `tangent_between`)
about +0.9 M; the rest of the mesh search (TA* itself, the pulls, the segment predicates and `Access::open` on more
and deeper channels) +2.2 M; D-2's table nothing measurable; the remainder, about +2.0 M, is the moved battle (and
`SimAngle::atan2`, which the funnel's arcs share with the game). The search's own share, about +3.2 M (+11 % of
the row), is over the bar before the battle moves; S-N5 is the search's cost, not only the moved world's.

### 4.4 WP6, prepared and shelved

Prepared on ceiling 512 to know what moves, then not committed, as the ceiling is unset (patch
`~/scratch/nav-build/c/wp6_provisional_512.patch`):
- `PATH_GOLDEN` `0xa22d_2028_ed1d_1295` → `0x33f9_be86_76f2_8e28` (19 of 500 requests change, all shorter, least
  0.928, request 332; each the reference arm's route except request 439, shorter than it; fallbacks unchanged, 2);
  `CONTOUR_PATH_GOLDEN` `0x826e_4103_790a_1b71` → `0x42db_c197_d405_48cc` (24 change: 21 shorter, least 0.965,
  request 302; 3 longer by at most 0.29 %, request 405, each the reference arm's own route; request 249 shorter
  than the reference; fallbacks unchanged, 6). Identical in native release and debug and in `wasm32-wasip1` release
  (the `wasm32-wasip1` debug run was stopped after the stop rule). `CONTOUR_ROUTE_CHECKSUM` does not move.
- `a_legal_channel_is_sought_before_the_midpoints` (`pc 58 q13`): 48.591 → 48.192, the reference arm's route.
- `free_vertices_beside_a_wall_stay_points`: B-258's case `(6, 8, 4, 5)` now passes and its mirror `(5, 8, 4, 5)`
  fails (8.414 against the structure-free 8.257). Traced: with dominance off at ceilings 255 and 4,000 the search
  returns the same 8.414 route, whose clamp kinks at (8.0, 5.0002) → (7.5001, 5.0) as B-258's case `(5, 8, 3, 6)`
  does; B-258 itself, on a channel the cap of 4 happened not to take. `B258_CASES` swaps the two.
- `known_refused_routes()` emptied: the property refuses no route.
- **No pinned world moves** on ceiling 512: `sim_core`'s golden replays, the matchup matrix, the lockstep, full-match,
  scenario, group-routing, collision-and-immobility and route-following targets and the unit tests are green apart
  from the route-check pins (`~/scratch/nav-build/c/sim_core_tests.log`); every other `sim_map` target is green
  (`sim_map_tests.log`).

## 5. Round D: Amendment 4, the withdrawal; B-374 lands alone (implementation agent, 2026-12-14)

**Tree.** `nav-build`: WP4′/WP3a `84469ccc`, WP4 `58cfe6b7`, WP3 `54450719` and WP2 `99c9b991`, `a2e144fe` reverted
newest first (`8d0ffeb9`, `114e5a1a`, `e8431905`, `7773ee03`, `65735d3c`); WP5 was already reverted (`d51fb1dc`).
`crates/sim_map/src/` is then byte-identical to `origin/main`'s: TA* keeps `NAV_TA_STAR_TRIANGLE_VISITS` = 4 and the
lane visit lists exactly as on `main`, and `navmesh/clearance.rs` is gone. What stays of the plan's code is WP4b
`911575dc` (B-374, `sim_core`'s route check) and WP1's tests of what is kept. `origin/main` `10c7d593` merged
(`fa01658a`). Scratch: `~/scratch/nav-build/d/` (`sn1.sh` and its logs, `meas.sh` and `out/`, `ceil_d.py`,
`ceil_d_table.txt`); trees `trees/main_d` (`10c7d593`) and `trees/kept_d` (`fa01658a`).

### 5.1 Tests

- Dropped with the parts they test: P-8 (`a_clamped_end_stays_on_its_side`, D-5) and P-4
  (`a_legal_channel_is_never_given_up_for_a_fallback`, D-4; red on the cap of 4, which is B-286, still open).
- Kept: `tests/support/retry_map.rs` (B-286's map, ported in WP1), now tested for what it reproduces
  (`b286s_request_starts_wedged_and_is_routed`: wedged start, the goal holds the disc, a route reaches it); P-12,
  renamed `the_visit_cap_bounds_a_pass`, bounds a pass by the cap's `3 × NAV_TA_STAR_TRIANGLE_VISITS × T`.
- **B-374's test.** On the cap of 4 the route-check property draws no route with a wedged later leg through an unseen
  structure (its round C counter reads 0 there; that leg came from a channel the dominance rule chose), so the counter
  is removed and B-374 gets a direct unit test, `a_wedged_later_leg_is_held_to_the_routes_knowledge`
  (`movement/locomotion.rs`): a 24 × 24 map with a known and an unknown 2 × 2 structure; a route whose first waypoint
  stands 0.3 east of the known one (radius 0.5, wedged) and whose next leg runs through the unknown one. The true
  map's rule refuses the leg; the check accepts it, and refuses it once the structure is known. Red with the old rule
  (`route_permits_segment`, checked by swapping it back on a scratch copy), green with `known_leg_permits`.
- The property's five pins (`known_refused_routes()`, B-267's four and B-286's one) stay: on the cap of 4 the same
  five routes are refused, no other.

### 5.2 S-N1 for B-374

On `fa01658a`, logs in `~/scratch/nav-build/d/`:
- `cargo test -p sim_map --release`: every target green (404 passed, the one ignored test `main`'s
  `b258_the_clamp_keeps_to_the_near_exit`), the route pins `PATH_GOLDEN`, `CONTOUR_PATH_GOLDEN` and the contour route
  checksum among them, unchanged.
- `cargo test -p sim_core --release`: every target green (2,916 passed), among them `golden_replay_tests`,
  `sc2_who_wins_matchup_matrix_tests`, `determinism_lockstep_tests` and the route-check property with its five pins.
- `golden_replay_tests` in debug, and under `wasmtime` for `wasm32-wasip1` in debug and in release: green.

B-374 moves no world, so nothing is re-recorded and no restatement is needed (Q0190 (a) does not apply).

### 5.3 S-N5's rows

Drivers as in §4.3 (`ceil/make2.sh`), built from `trees/main_d` and `trees/kept_d` in their own target directories and
run under the gate lock (unit `ss-nav-d-meas`); per-tick cost is (I@300 − I@0) / 300.

| Arm | `64x64, 400` (callgrind Ir) | `showcase_canyon` | `128x128, 400` | razed |
|---|---:|---:|---:|---:|
| `main` `10c7d593` | 86,555,811 | 119,735,246 | 40,047,945 | 29,092,447 |
| kept `fa01658a` | 86,559,809 (+0.005 %) | 119,737,602 (+0.002 %) | 40,048,239 (+0.001 %) | 29,092,681 (+0.001 %) |

Every row's checksum is identical on both arms (`efffbb05…`, `4c680d84…`, `72fbe53c…`, `99f7f322…`). Within S-N5's
+2 % on every row.

### 5.4 B-375

Not registered. `pc 59 q9` and `ps 59 q9` fell back under the dominance search where the cap of 4 routed (§4.2); with
`crates/sim_map/src/` back to `main`'s the search, and so every corpus route, is `main`'s request for request.
