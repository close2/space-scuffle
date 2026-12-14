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
