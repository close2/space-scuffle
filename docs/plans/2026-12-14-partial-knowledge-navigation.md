# Blueprint: Partial-knowledge navigation — clearance-funnel dominance replaces TA*'s visit cap

This plan closes four open rows of the bug register (`DESIGN.md` §4) on the triangle A* search (TA*) and the radius
funnel. All four are algorithmic. No StarCraft II 5.0.14 data governs them. StarCraft II is the reference only for the
outcome: a unit takes a route it fits through, and never a longer route when a shorter one is known.

| Row | Gap | Found by |
|---|---|---|
| B-154 | The visit cap (`NAV_TA_STAR_TRIANGLE_VISITS`, 4 arrivals per (triangle, entry edge) state) discards a channel with a shorter route | [`2026-11-20-tastar-budget`](2026-11-20-tastar-budget.md) §4.5, D-4 |
| B-286 | The legal-only retry has the same cap. It keeps four channels whose pulls are refused, drops the one with a legal pull, and falls back to the portal midpoints | [`2026-12-03-tastar-legal-retry-cap`](2026-12-03-tastar-legal-retry-cap.md) §2 |
| B-267 | A route the search returns can hold legs the route check refuses under the same knowledge | [`2026-12-03-movement-work-on-solver`](2026-12-03-movement-work-on-solver.md) WP-K |
| B-258 | The radius funnel's clamp (D-2 of the partial-knowledge funnel) can take a disc's far exit, across an obstacle vertex | [`2026-11-19-partial-knowledge-funnel`](2026-11-19-partial-knowledge-funnel.md) Amendment 3, A3.1 kind B |

The diagnosis (§3) was rerun on today's code with scratch probes. Every row still reproduces, so none is dropped. The
diagnosis also traces two rows further than their texts do:
- **B-267's four routes are portal-midpoint fallbacks.** They come from the last attempt, the legal-only retry, so
  B-267 is B-286's symptom seen through the route check. All five refused routes of the route-check property
  (B-267's four and the B-286 case) become legal routes the check accepts once the retry's cap is lifted.
- **B-286 has two causes, not one.** The cap is one. The other is the refinement's oscillation at a wedged start,
  which the legal-retry plan's Amendment 3 found and which was registered as B-289 only on unmerged branches. On
  today's `main`, lifting the cap gives the B-286 request a legal route of 48.06. A converging refinement (prototype
  of that plan's Amendment 5) gives 32.99. This plan fixes the fallback (the correctness defect) and registers B-289
  on `main`, out of scope, for the remaining length.

The rows share one mechanism: **TA* keeps the first four arrivals at each state by order of a lower bound, not by a
rule that knows which channels it may discard.** The budget plan's D-4 left the cap "for a later plan with a dominance
rule that has a derivation". This is that plan. The rule (D-2) discards an arrival only when another arrival at the
same state gives every possible continuation a route that is no longer. It is derived from the sleeve property of
channels and evaluated on a **clearance funnel** (D-1): the funnel of the disc, not of a point. Each node carries it,
as each node carries the point funnel today. A ceiling derived from the throughput bar bounds the work. It is not
expected to bind on any corpus, and a pass where it binds is counted and certified (D-3). The legal-only retry defers
dominated arrivals instead of discarding them, so a channel is never lost because the channel that dominated it
pulled illegally (D-4). B-258's near-exit rule (D-5), measured by the partial-knowledge funnel plan, is the batch's
one other change. It is a separate rule in the funnel. It joins the batch because the only thing that blocked it, a
golden fallback where a legal channel exists, is the defect D-4 removes.

A full plan is required (charter §6). It changes the search algorithm, moves golden routes and replays, and spans
`sim_map` code, its tests, `sim_core` tests and the pinned worlds.

**Status of this document:** a stage 1 blueprint under charter §6. It was written on 2026-12-14 against `main` at
`9866831a` (checksum schema 92, `morph-build`'s, merged at `e6400ff2`; `facing-build` `2c910209` adds no step).
Code is read from `main`.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.3. WP0 settles them before any code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.
- **Base:** `origin/main` when the build starts. It touches no file of `morph-build` or `facing-build` except the
  golden fixtures, which the batch re-records once on its final tree (§6).

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14 | Read: no 5.0.14 datum governs a search's pruning rule. The reference is the outcome (§2) | §2 |
| Charter §3.1: determinism, no floats, no `HashMap` in the simulation crates | Followed: fixed point, `Vec` and sorted tables; the funnel's angles in `SimAngle` | D-1, D-2, §6 |
| Charter §2.3: a performance rationale on every non-idiomatic layout | Followed: the per-node clearance funnel and the signature table carry one each | D-1, D-2 |
| Q0002: scoping is the agent's call if written down | Followed | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Followed | §11 |
| Owner 2026-12-12: batch landings, one golden re-record, one package gate | Followed | §6, §11 |
| Q0162 and owner 2026-11-20: no fitting to test sets; rules and bars fixed before measuring | Followed: D-1 to D-5 and every bar are fixed here. The scratch figures of §3 are diagnosis, not tuning. No held-out set is read | §3, §7, §9 |
| Q0190 (a): good movement may flip a matrix battle; restate it with a trace | Followed: WP6 restates each moved world | §8, WP6 |
| Owner rules on contact (allies nudge only in band, Hold Position never moves, enemies never push) | Not touched: the plan changes which route is searched, not how bodies move | — |
| Legal-retry plan A5.8: no planning agent for B-286 or B-289 until new evidence | New evidence (A5.8's first kind): a trace not described in that plan's evidence §13 to §18. B-267's four routes are retry fallbacks that the uncapped retry makes legal (§3.2), and the cap's share of B-286 on today's `main` (§3.3). This plan does not plan B-289 | §3, §14 |
| Open questions in `docs/questions/open/` (read 2026-12-14: Q0144 to Q0220) | None bears on route search | — |
| New owner question | None. Every choice follows from a derivation or a standing rule. One proposed question is pre-written for stop rule S-N6 (§13) | §13 |

---

## 1. Summary

- **D-1, the clearance funnel.** Each search node already carries a point funnel (apex, path length, two sides) for
  its lower bound (budget plan D-1). It gains a **clearance funnel**, Kallmann's funnel with clearance: the shortest
  path of a disc of radius `ρ = r + CORNER_SAFETY_MARGIN` through the node's channel, round its bounding portal ends.
  Free ends count as points, and clampable ends are left out, as in the point funnel. Its apex is an anchor: the
  start, or a mesh vertex with a side. It carries `L`, the path's length to where it meets the apex circle, and the
  arrival direction there. It is advanced by one portal per child and re-read from the ancestors when its apex moves,
  as the point funnel is. It is not used in the bound: `f` stays exactly as it is.
- **D-2, dominance replaces the cap.** An arrival at state `σ` is **dominated** when an expanded arrival at `σ` has
  the same signature and a front entry that is no worse:
  - the same signature: the same apex anchor, and either the whole entry edge visible from the apex circle
    ("covered"), or the same channel since the apex;
  - no worse: the first arrival meets the apex circle no later in the side's sense (`α ≥ 0`, the turn from its
    arrival direction to the second's) and `L₁ + ρ·α ≤ L₂`.
  Derivation (§4, D-2): every distance from the start to a point of the entry edge is then no greater for the first
  arrival. Every channel crosses the entry edge once (the sleeve property), so every continuation of the second
  arrival has a continuation of the first that is no longer. A dominated arrival is not expanded. Every other arrival
  is.
- **D-3, a ceiling, not a cap.** `NAV_TA_STAR_STATE_EXPANSIONS` bounds the non-dominated expansions per state at a
  value derived at WP0 from the throughput bar, so the worst case is known in advance. A pass where the ceiling
  discards anything records `f_cut` (the least `f` it discarded). It is **certified** when its route is no longer
  than `f_cut`. The certificate is exact (the legal-retry plan's D-1). Uncertified passes are counted. The ceiling is
  predicted never to bind on any corpus (§8), and a binding is a reported residual, never a tuning target.
- **D-4, the legal-only retry defers.** In the retry, a dominated arrival is kept in a deferred list instead of being
  dropped. If the pass ends with no legal incumbent, the deferred arrivals are expanded in `f` order under the same
  rule. A channel is therefore dropped only for a channel whose pull is shown to be no longer, never for a channel
  whose pull turned out to be illegal. This closes B-286's fallback and B-267's four routes.
- **D-5, the clamp keeps to the near exit (B-258).** D-2 of the partial-knowledge funnel clamps a free end out of
  every obstacle disc that holds it. Its candidates become the **near exit** of each disc only, the exit on the free
  end's side of the disc centre's foot on the portal's line. When no near exit clears every disc, the end stays a
  point. This is the rule that plan measured (A3.3, `D2_NEAR`): it removes every B-258 case, and its one golden
  fallback has a legal channel, which D-4 now finds (S-N4 if not).
- **What stays.** The lower bound, S11's termination, the start and goal reach checks, the pinned, fitted and
  zero-room re-pulls, `refine` (B-289 stays open), the open-corner rule `D-H8`, the lane search's words and their
  pruning, `CORNER_SAFETY_MARGIN` and every other constant. `NAV_TA_STAR_TRIANGLE_VISITS` is removed.
- **Determinism.** The search is a pure function of the mesh and the request, as today. No hashed state is added, so
  there is **no schema step** (93 stays free). Routes change, so goldens, route pins and replays are re-recorded
  **once**, at WP6, on the final tree.
- **No media, no catalog change, no client change.**

---

## 2. What StarCraft II does

### 2.1 Sources

StarCraft II's pathfinder is not published, and 5.0.14's data carry no search parameter. The rows are judged on the
outcome the charter's §8 note on pathing sets ("good, natural pathing and movement take priority"), and on the
owner's restatement in this round's brief: a unit takes a route it can fit through, and never a worse one when a
better is known. Algorithmic sources:
- **S11**: Demyen and Buro, "Efficient Triangulation-Based Pathfinding", AAAI 2006 (TA*, the anytime termination,
  channel search).
- **K10**: Kallmann, "Shortest Paths with Arbitrary Clearance from Navigation Meshes", SCA 2010. It gives the funnel
  algorithm for a disc: a deque of circles with sides, tangents between circles, and arcs at the apex.
- **P17**: Cui, Harabor and Grastien, "Compromise-free Pathfinding on a Navigation Mesh", IJCAI 2017 (Polyanya). Its
  root-level pruning is the point-agent form of D-2's argument: the cost from a root onwards does not depend on how
  the root was reached.
- **LP84**: Lee and Preparata, "Euclidean Shortest Paths in the Presence of Rectilinear Barriers", Networks 1984. The
  funnel, and the sleeve property: in a sleeve (a simple chain of triangles) every portal separates the start from
  the goal, so a shortest path crosses each portal exactly once.
- **HNR68**: Hart, Nilsson and Raphael 1968: admissibility, and A*'s termination with an admissible `f`.

### 2.2 The rules that follow

| # | Rule |
|---|---|
| R-1 | A channel may be discarded only when another channel is shown to give every continuation a route no longer (D-2), or when the work bound is reached and the pass reports itself uncertified (D-3) |
| R-2 | A request whose channels include one with a legal pull never falls back to the portal midpoints, within the work bound (D-4) |
| R-3 | A clamped free end never crosses the obstacle vertex whose disc it leaves (D-5) |
| R-4 | No route is longer than today's except where a model gap (§4, D-2 "What the model leaves out") or a D-5 clamp explains it, traced request by request |

### 2.3 Verify items (settled by WP0 before any code)

| # | Item | Default if it does not hold |
|---|---|---|
| V-1 | `SimAngle::atan2` (`crates/sim_types/src/math.rs`) is deterministic on every target and monotone in the angle, with its error bound stated | D-2 compares arcs through the exact cross and dot products of the two arrival directions instead (`α ≥ 0` from the cross sign; arc length bounded through the chord). Stop rule S-N9 if neither is exact enough to pad |
| V-2 | `tangent_between` (`funnel.rs`) gives the clearance funnel's tangents unchanged for equal radii (its doc says bit for bit). Its degenerate case (`|d|² ≤ k²`) is the only one that returns `L = 0` | Degenerate pairs mark the node *pinched* (D-1), so they never enter a dominance test |
| V-3 | The lane-restricted search counts per (state, word) only through `LaneScratch::visit`. D-2's signature can be keyed by word as well | D-2 runs unrestricted only, and lanes keep the cap (§14 records it) |
| V-4 | The throughput share `s` of TA* (`ta_star` and `expand`, inclusive) in the `64x64, 400` row and in `showcase_canyon`, by callgrind on the base | — (the share is an input of D-3, not an assumption) |
| V-5 | B-286's request on today's `main`: 58-point fallback on both the bare and the corner map; legal with the retry uncapped (§3.3) | Re-trace before WP1 |

---

## 3. Diagnosis (on `main` `9866831a`, scratch probes, never committed)

The probes are in `~/scratch/plan-nav/`: `probe.diff` (the switches: `PN_CAP` and `PN_RCAP` override the cap of the
normal search and of the retry; counters of the stage that produced a route, of the arrivals the cap discards, of
uncertified passes and of `refine`'s round-bound hits; `PN_DOM`, a point-funnel form of D-2; `PN_HOMO`, a homotopy
key), the dumps `corpus_cap*.txt`, `dom_*.txt`, `homo_h*.txt` and `golden_*.txt`, and the comparison scripts
`cmp*.py` and `gcmp.py`. The corpus is the four layout kinds of `tests/support/layouts.rs` (whole squares, whole
contours, per-cell squares, per-cell contours), 120 layouts each and 16 requests per layout, **7,680 requests**. The
golden corpora are `PATH_GOLDEN`'s and `CONTOUR_PATH_GOLDEN`'s, **1,000 requests**.

### 3.1 B-154: the cap discards shorter channels, under any knowledge

| Cap (both searches) | Requests shorter than at 4 | of which > 1 % | Longest gain | Fallbacks | Expansions (× cap 4) |
|---|---:|---:|---:|---:|---:|
| 4 (`main`) | — | — | — | 5 (3 fitting) | 709,394 (1.0) |
| 8 | 172 | — | 7.16 % | 5 | 1.66 |
| 16 | 223 | — | 7.16 % | 3 | 2.80 |
| 64 | 249 | — | 7.16 % | 2 | 8.20 |
| 255 | 254 | 23 | 7.16 % | 3 (2 new) | 23.9 |

- At cap 255, 247 of the 254 gains are in the normal search's first pass (stage 1 to stage 1). 148 are below 0.1 %,
  83 below 1 %, 17 below 3 % and 6 at 3 % or more. 228 start where the disc fits.
- 1,450 requests at cap 4 discard at least one arrival, and **every** one of those passes is uncertified (its route
  is longer than the least `f` it discarded). That is why the legal-retry plan found its certificate "nearly vacuous"
  (its As built finding 1): a point bound under a disc pull certifies almost nothing. D-3 keeps the certificate only
  as the report of a binding ceiling. Exactness comes from D-2, not from the certificate.
- **Not only partial knowledge.** On the golden corpora, cap 255 shortens 19 `PATH_GOLDEN` requests (no knowledge
  mask, up to 0.81 %) and 24 `CONTOUR_PATH_GOLDEN` requests (up to 3.51 %). It lengthens 3 of the latter (+0.04 %,
  +0.07 %, +0.29 %), where a wider search finds a channel with a shorter bound whose pull is longer. Its expansions
  are 23× the base's. B-154's text ("under partial knowledge") is restated at WP0.

### 3.2 B-267: the four routes are the retry's fallbacks

The probe repeats `a_fresh_route_passes_the_route_check_under_its_own_knowledge` (`movement/locomotion.rs`, seed
`0x0B_0263`, 541 routes) and classifies each route:

| Pin | Start fits | Route | Stage | Points | `refine` bound hits | Retry cap 255 |
|---|---|---|---|---:|---:|---|
| B-267 #1 (property route 9) | yes | fallback | legal-only retry failed | 50 | 30 | legal, route check accepts |
| B-267 #2 (175) | yes | fallback | the same | 49 | 63 | legal, accepted |
| B-267 #3 (244) | yes | fallback | the same | 39 | 31 | legal, accepted |
| B-267 #4 (347) | no | fallback | the same | 38 | 55 | legal, accepted |
| B-286 (420) | no | fallback | the same | 58 | 55 | legal, accepted |

The route check refuses them because a portal-midpoint polyline is not checked against the disc by construction. With
the retry uncapped, all five become legal routes that the check accepts, and no other route of the property changes.
So B-267 is not a defect of the route check or of D-K. It is B-286's fallback, seen by a property that checks every
leg. Its row closes with B-286's fix, and `known_refused_routes()` becomes empty (P-6).

### 3.3 B-286: two causes

On today's `main` (B-250's bevels merged), the B-286 request falls back on the bare map too: 58 points, 63.70, 55
`refine` bound hits, 3,000 expansions, 2,545 arrivals discarded. With the retry's cap at 64: a legal 25-point route of
51.77. At 255: a legal 15-point route of 48.06. The legal-retry plan's WP-D1 prototype, whose `refine` closes its
cycles, gave a legal 11-point route of 32.99 on the first channel. So:
- **The cap** turns a request with legal channels into a fallback. That is this plan's defect: R-2, D-4.
- **The refinement's oscillation** (B-289 on the tastar branches) makes the shortest channel's pull illegal, so the
  retry's best legal channel is 46 % longer than the converged pull. That is a funnel defect with its own history
  (Amendments 3 to 5 of the legal-retry plan, all stopped). It is registered on `main` at WP0 and stays open (§14).

### 3.4 B-258: present

`b258_the_clamp_keeps_to_the_near_exit` (ignored, `funnel_tests.rs`) still fails on its first case, symmetry 2,
r 1.0, side 4, row 5: a 15-point fallback whose clamped end (5, 7) crosses the known contour's corner (6, 7).
`B258_CASES` holds the three cases. The partial-knowledge funnel plan's A3.3 measured the near-exit rule (`D2_NEAR`):
the property's failures go from 3 to 0 and the sweep's from 3 / 293 to 2 / 290. It adds one `CONTOUR_PATH_GOLDEN`
fallback from a wedged start (r 1.0, (63.75, 47.5) → (22.5, 28.5), legal 60.229 on that base) and lengthens one route
by 5.78 % (r 1.0, (1.75, 6.5) → (44.25, 61.5)). It was rejected there under that plan's D-8 rule 9 (no new fallback),
not on its own geometry.

### 3.5 Candidate rules, measured on the 7,680 requests

| Candidate | Expansions (× cap 4) | Shorter than cap 4 | Longer than cap 4 | Longer than cap 255 | Fallbacks |
|---|---:|---:|---:|---:|---:|
| Cap 4 (`main`) | 1.0 | — | — | 254 | 5 |
| Cap 255 | 23.9 | 254 | 1 | — | 3 |
| Cap 1 per (state, homotopy class among the known structures and the terrain) | 0.38 on 6,259 requests | 22 | 324 | 396 | — |
| The same, cap 4 per class | 1.07 on 6,259 requests | 20 | 0 | 195 | — |
| Point-funnel dominance, every other arrival expanded (`PN_DOM=1`, `PN_UCAP=255`) | 4.6 | 232 | 51 | 94 | 2 |
| The same, uncovered arrivals capped at 8 | 1.8 | 192 | 53 | 183 | 6 |
| The same, uncovered arrivals capped at 4 | 1.4 | 77 | 65 | 261 | 6 |

- **Homotopy keys** were tried because the lane search already counts per (state, word). Classes among the obstacles
  do not separate the channels that matter: most of B-154's gains are within one class. With no cap, the per-cell
  layouts did not finish one request in 10 minutes, so the run was stopped at 6,259 requests. Rejected.
- **The point-funnel form of D-2** (the apex and length of the existing point funnel, covered arrivals only) is exact
  for a point agent. It recovers 232 of the 254 gains at a fifth of the uncapped cost. It lengthens 51 routes,
  because for a disc the cost past the apex also depends on the arrival angle on the apex circle, which a point does
  not have. That gap is exactly what D-1's clearance funnel and the arc term of D-2 close. The figures above are
  therefore the evidence for the design's shape and cost, and P-3 and S-N2 hold the built rule to the uncapped
  search.
- Capping the uncovered arrivals keeps the cap's own defect (183 to 261 routes longer than uncapped). D-2's second
  signature (the same channel since the apex) replaces it.

---

## 4. Design decisions

### D-1. The clearance funnel (per node)

**What it is.** K10's funnel for a disc through the node's channel, start first, with the same portal ends as the
point funnel's `BoundPortal`:
- a bounding end is a circle of radius `ρ = r + CORNER_SAFETY_MARGIN` with the end's side (left ends passed on the
  left, right ends on the right);
- a free end (no edge at it blocks the request) is a circle of radius 0, a point;
- a clampable end is left out, exactly as the point funnel leaves it out (`MeshSearch::clampable`).

The radius is the one the shrunk pull of TA* uses (`rho` in `ta_star`), so the clearance funnel models the pull the
search makes. The fitted and zero-room retries use smaller radii. They re-pull the returned channel and do not search,
so they are unchanged.

**State per node** (`ClearanceFunnel`, beside `PointFunnel` in `Node`):
- `apex`: `Apex::Start` or `Apex::Vertex(v, side)`;
- `arrival`: the unit direction in which the path meets the apex circle (unused for `Start`);
- `length`: `L`, the length of the funnel path from the start to the point where it meets the apex circle (0 for
  `Start`);
- the two sides: the anchor and depth that bound each side, as in `PointFunnel`;
- `since_apex`: an interned id of the channel from the apex's portal to the node (D-2), from a trie keyed by
  (parent id, triangle), reset when the apex moves;
- `pinched`: set when a tangent the funnel needs is degenerate (`tangent_between`'s `|d|² ≤ k²`: two circles on
  opposite sides closer than `2ρ`). A pinched node never dominates and is never dominated. It is still expanded.

**Advance.** One child costs one funnel step, as for the point funnel. A new portal end narrows its side when the
tangent from the apex circle to it lies inside the cone of the two side tangents (cross products of tangent
directions, exact in fixed point). When it crosses the other side, the apex moves to that side's anchor:
- `L` grows by the arc on the old apex circle (from the old arrival angle to the tangent's departure angle) and by the
  tangent's length;
- the new arrival direction is the tangent's direction;
- the portals since the new apex are re-read from the ancestors, as `child_funnel` does for the point funnel.

Tangents come from `tangent_between` (V-2), the funnel's own closed form, so a clearance funnel and a pull of the same
channel use one geometry.

**Covered.** A node is *covered* when, after its entry portal, both sides are bounded by the entry edge's own two ends
at the node's depth. Then every point of the entry edge is reached by one tangent from the apex circle inside the
cone. This is the condition under which D-2's first signature applies.

**Performance rationale** (written on `ClearanceFunnel` at WP2 in the charter's format). Why: dominance compares the
cost of two channels to every point of an edge, and recomputing a disc funnel from the start costs O(depth) per child.
What: each node carries its clearance funnel and advances it by its one entry portal. Only the portals since the apex
are re-read, and only when the apex moves. The channel since the apex is an interned id, not a list. Trade-off: about
64 bytes more per node, a tangent per child, and one trie entry per node.

### D-2. Dominance replaces the visit cap

**Signature.** For a node at state `σ` (triangle, entry edge):
- covered: `(σ, apex)`;
- not covered: `(σ, apex, since_apex)`;
- pinched, or the start node: none (never compared).

**Front.** For each signature, the search keeps the front of `(L, arrival)` pairs of the arrivals it expanded. A
pair is on the front unless another pair is no worse (below).

**Rule.** When a node is popped for expansion (the place where `ta_star` counts visits today), with signature `S` and
pair `(L₂, a₂)`, it is **dominated** when some pair `(L₁, a₁)` on `S`'s front has:
- `apex = Start`: always (both lengths are 0 and both distance functions are equal); otherwise
- `α ≥ 0`, where `α` is the angle, in `(−π, π]` and in the side's turning sense, from `a₁` to `a₂`
  (`SimAngle::atan2` of their cross and dot products, V-1); and `L₁ + ρ·α ≤ L₂`, with the rounding pad of V-1 added
  on the left.

A dominated node is not expanded (D-4 defers it in the retry). Otherwise it is expanded, and its pair joins the front,
removing any pair it is no worse than. Ties break on the existing `(f, triangle, node)` order, so the first of two
equal arrivals is kept.

**Derivation.** Let `n₁` and `n₂` reach `σ` through channels `C₁` and `C₂`. Write `e` for the entry edge and `D_i(x)`
for the length of the clearance path from the start to `x ∈ e` through `C_i`.
1. **Covered, same apex circle and side.** Write `φ_i` for the angle at which path `i` meets the apex circle, and
   `θ(x)` for the angle at which the tangent to `x ∈ e` leaves it, both in the side's turning sense. Write `t(x)` for
   that tangent's length. `θ(x)` and `t(x)` do not depend on `i`. A path rounds its apex in the side's sense only, so
   `D_i(x) = L_i + ρ·(θ(x) − φ_i) + t(x)`, which needs `θ(x) ≥ φ_i`. Arrival 2 is covered, so `θ(x) ≥ φ₂` for every
   `x ∈ e`. With `α = φ₂ − φ₁ ≥ 0`, also `θ(x) ≥ φ₁`, and
   `D₁(x) − D₂(x) = L₁ − L₂ + ρ·(φ₂ − φ₁) = L₁ + ρα − L₂ ≤ 0`. So `D₁ ≤ D₂` on all of `e`. The condition is
   `k₁ ≤ k₂` for the arc-normalised length `k = L − ρφ`, so the front is a front in one number once the side's
   angle order is respected.
2. **Not covered, same apex and the same channel since the apex.** Past the apex the two paths follow the same
   portals, hence the same tangents and arcs after a common departure angle `θ₀ ≥ φ₂`. So
   `D₁(x) − D₂(x) = L₁ + ρ·(θ₀ − φ₁) − L₂ − ρ·(θ₀ − φ₂) = L₁ + ρα − L₂ ≤ 0` under the same rule.
3. **Sleeve concatenation (LP84).** Any continuation `X` of `C₂` beyond `σ` gives a channel `C₂X`, and its shortest
   clearance path crosses `e` once, at some `x*`. So its length is `D₂(x*) + R_X(x*)`, where `R_X` is the clearance
   distance from `x*` to the goal through `X`. Then `C₁X` has a clearance path of length at most
   `D₁(x*) + R_X(x*) ≤ D₂(x*) + R_X(x*)`. Every channel `n₂` could complete is matched by one through `n₁` that is no
   longer, and `n₁` is expanded. By induction over the search's pops (HNR68, with `f` unchanged and admissible), the
   search returns a channel whose clearance length is the least over all channels, within the ceiling (D-3).
4. **`C₁X` must be a channel.** TA* forbids a channel to enter a triangle twice (`on_channel`). If `X` enters a
   triangle of `C₁` that `C₂` does not hold, `C₁X` is not a channel, and the matching fails. Such an `X` leaves `σ` and
   comes back past `C₁`'s own triangles, so it winds round a region `C₁` bounds. WP0 counts it on every corpus (the
   counter `dominated_lost`: a dominated arrival whose dominator's subtree met `on_channel` at a triangle the dominated
   one lacked). The prediction is zero outside the lattice of an unknown footprint. A non-zero count is reported,
   with the request, and judged by S-N2 on the route it changes.

**What the model leaves out.** The clearance path through a channel is what the shrunk pull aims at, not what it
returns bit for bit:
- `refine` inserts obstacle vertices outside the channel that come within `ρ` of a leg;
- the clamp (D-5) moves free ends;
- `D-H8` widens open corners after the pull.

So dominance is exact for the model, and the returned route is the pull of the model's best channel. Where the pull of
a dominated channel would have been shorter than its dominator's pull, the route is longer than under the uncapped
search. That gap is measured request by request against the uncapped search (P-3), and every case is traced (S-N2).
The point-funnel prototype's 51 such routes (§3.5) are the gap of a point model. The clearance model is predicted to
remove those caused by the apex arc (§8).

**The lane search** (V-3). The restricted search keys its signature by the lane word as well:
`(σ, word, apex[, since_apex])`. Channels of different words are never compared, as today.

**What is removed.** `NAV_TA_STAR_TRIANGLE_VISITS`, the per-state `visits` counter and the cap argument of
`LaneScratch::visit`. The module doc's work bound is restated from D-3.

### D-3. The ceiling and its certificate

**Ceiling.** `NAV_TA_STAR_STATE_EXPANSIONS: u16`, the most non-dominated expansions per state (per (state, word) in a
lane search). The worst case of a pass is then `3 × NAV_TA_STAR_STATE_EXPANSIONS × T` expansions, as the module's
invariant states today for the cap.

**Derivation, before any acceptance run.** WP0 measures:
- `s`, TA*'s inclusive share of instructions in the throughput row where that share is largest (V-4);
- `w(c)`, the expansions of the 7,680-request corpus and of the two golden corpora under D-2 with ceiling `c`, for
  `c` in 16, 32, 64, 128, 256 and 512 (scratch flag).

`NAV_TA_STAR_STATE_EXPANSIONS` is the largest `c` in that list with `s × (w(c) / w_cap4 × q − 1) ≤ 1 %`, where
`w_cap4` is the base's expansions and `q` the cost of one expansion under D-1 relative to the base (measured by
callgrind on the same corpus). The 1 % is half the per-row bar (S-N5). The value and its derivation go into the
constant's doc comment and the evidence before WP3 runs any acceptance.

**Certificate.** A pass whose ceiling discards an arrival records `f_cut`, the least `f` discarded. It is certified when
its returned route is no longer than `f_cut`: then no discarded channel can be shorter (legal-retry plan D-1). Passes
whose ceiling discards anything are counted in `MeshSearch::ceiling_passes`, and the uncertified ones in
`MeshSearch::uncertified`, a diagnostic, not hashed. **Prediction:** the ceiling discards nothing on any corpus and in
any pinned world (§8). A binding is a residual to report (S-N3), never a reason to raise or lower the ceiling.

### D-4. The legal-only retry defers dominated arrivals

Dominance compares clearance lengths, not legality. A channel's pull can be illegal while a channel it dominates has
a legal one: an obstacle outside the channel, `refine`'s oscillation (B-289), or a clamp. The legal-only retry exists
for exactly that case. In the retry pass (`Query::legal_only`):
- a dominated arrival is pushed onto a deferred list, with its `f`;
- when the pass ends (the open list is empty, or its least `f` reaches the legal incumbent) and **no legal incumbent**
  was found, the deferred arrivals are moved back onto the open list in `f` order. The pass continues under the same
  rule, with the fronts as they stand. A deferred arrival dominated again is not deferred a second time but dropped:
  its dominator's whole subtree has already been searched with no legal route;
- the ceiling (D-3) bounds the pass as it bounds every pass, and its certificate is reported.

**Property.** In the retry, a channel is dropped only when the channel that dominates it has been searched to the end
with no legal route found, or at the ceiling (reported). So R-2 holds within the ceiling: a request with a legal
channel does not fall back. The normal search and its second pass do not defer. Their illegal results go to the retry
chain as today.

### D-5. The clamp keeps to the near exit (B-258)

`clamp` (`funnel.rs`) lists both exits `t₀ ± h` of every disc that holds the free end `F`, sorts them by `|t|`, and
takes the first that clears every disc. **Change:** each disc contributes only its **near exit**:
- `t₀ − h` when `t₀ > 0` (the disc's centre lies beyond `F` along the portal, away from the other end);
- `t₀ + h` when `t₀ < 0`;
- both when `t₀ = 0`, as today.

When no near exit clears every disc, `clamp` returns `None`, and `F` stays a point (`clamp_free_end`'s existing
`None` path).

**Derivation.** A far exit lies beyond the foot of the disc's centre on the portal's line. So the segment from `F` to
it passes the obstacle vertex's foot. The clamped point then sits on the vertex's far side, and the route through it
has to round the vertex the wrong way (A3.1 kind B: into the contour, or into another obstacle's band). A near exit
keeps `F` on its own side of every vertex whose disc it leaves (R-3). When none clears, `F` lies in a pinch narrower
than `2ρ` between obstacle vertices. A point anchor there imposes no side the disc could honour. Leaving `F` a point
leaves the decision to the pull and the route check, as for any free end. `CLAMP_PAD` and its derivation are
unchanged. TA*'s `clampable` is unchanged, since it asks only whether a disc holds `F`, so the bound stays admissible.

**Why in this batch.** A3.3 measured the rule and rejected it for one new golden fallback (§3.4). That request has a
legal channel (60.229 on that plan's base). Under D-4, a legal channel is not lost. S-N4 stops the batch before WP5's
commit if the request still falls back. D-5 is kept as its own work package so that it can be withdrawn without
touching D-1 to D-4.

### D-6. Determinism and state

- Fixed point only. Angles are `SimAngle` (V-1), with no float. Tables are `Vec`s sorted by key, or tries in index
  order. No `HashMap`, no `HashSet` (C7, C9).
- All new state is search scratch on `MeshSearch`, cleared or generation-stamped per pass like `clampable`. No hashed
  field, so **no schema step**.
- `ta_star` is at the 100-line limit. WP3 moves the pop-and-dominate step into its own function rather than suppress
  `clippy::too_many_lines`.

### D-7. Alternatives considered

| # | Alternative | Verdict |
|---|---|---|
| A | Raise the cap | 1.7× to 24× the expansions for at most the cap's own gains (§3.1); the cap is still a cap. Rejected |
| B | Widen only the retry's cap with a certificate (the legal-retry plan's D-1 to D-3, built on `tastar-cap`) | Fixes B-286 and B-267, not B-154. Its certificate is vacuous under a point bound (§3.1). Rejected as the batch's rule. Its certificate is reused for the ceiling (D-3) |
| C | Homotopy class per state (cuts among the request's obstacles) | Most B-154 gains are within one class; uncapped it explodes on per-cell knowledge (§3.5). Rejected |
| D | Point-funnel dominance (Polyanya's root pruning on TA*'s point funnel) | Exact for a point, 51 routes longer for a disc (§3.5). It is D-2 without D-1. Rejected; it is the prototype that sized D-2 |
| E | Polyanya on a configuration-space mesh | A mesh per radius and per knowledge state. Rejected (legal-retry plan §4 F) |
| F | A tangent visibility graph (the test oracle's method) | O(V²) segment tests per request, and a second emitter for lanes, turns and departures. Rejected (legal-retry plan §4 G) |
| G | Fix `refine`'s convergence first (B-289) | Three amendments stopped (legal-retry plan A3 to A5). It shortens B-286's route but does not stop the cap from discarding channels. Out of scope (§14) |
| H | Deferral in the normal search too | It would make an illegal shortest channel search on. That is the retry's job, and the retry runs only when every re-pull failed. Rejected for cost |

---

## 5. What is published

Nothing new to the client or the player view. `MeshRoute` keeps its fields. `expansions` keeps its meaning (nodes
expanded). The diagnostics `MeshSearch::ceiling_passes`, `MeshSearch::uncertified` and `MeshSearch::deferred` (D-4
revivals) are public on `MeshSearch` and read through `Pathfinder` accessors like `mesh_funnel_fallbacks`.

---

## 6. Determinism and checksum

- **No hashed addition. No schema step.** 93 stays free.
- **One re-record.** WP2 (D-1, latent) must leave every pin and golden bit-identical (S-N1). WP3 to WP5 move routes.
  Between WP3 and WP6 the route pins and goldens are red by design, so the round that builds WP3 to WP7 hands back
  only after WP7 (§11). WP6 re-records once, on the final tree:
  - `PATH_GOLDEN`, `CONTOUR_PATH_GOLDEN` (`validation_golden_tests.rs`);
  - `CONTOUR_ROUTE_CHECKSUM` (`determinism_tests.rs`);
  - the golden replays (`golden_replay_tests`) and every world pin that moves (§8);
  - `known_refused_routes()` (`locomotion.rs`), emptied;
  - `B258_CASES` and its ignored test (`funnel_tests.rs`): the list deleted and the test un-ignored.
- Each re-recorded value is identical in native debug, native release, `wasm32-wasip1` release and debug, and under
  the movement-order rotations (P-11).

---

## 7. Acceptance: principled properties (fixed before implementation)

| # | Property | Test (in `crates/sim_map/tests/navmesh_tests.rs` unless named) |
|---|---|---|
| P-1 | **D-2 is sound on the model.** On seeded maps of at most 24 × 24 with partial knowledge (the test's own RNG stream), the search's least clearance length equals that of an exhaustive search (no dominance, no ceiling, maps small enough that it ends), to one raw unit | unit test `dominance_keeps_the_least_clearance_channel`, `search.rs` |
| P-2 | **D-1 equals a recomputation.** Each node's clearance funnel equals the clearance funnel recomputed from the start through its channel (apex, `length`, arrival, sides, covered), on the P-1 maps | unit test `the_clearance_funnel_is_incremental`, `search.rs` |
| P-3 | **No worse than the uncapped search, request by request.** On the 7,680-request corpus and the two golden corpora, every route is no longer than the same tree's search with dominance off and the ceiling at its maximum (scratch flag), except routes traced to the model gap (D-2) and listed in the evidence | WP4 corpus compare (scratch scripts; evidence) |
| P-4 | **B-286 is legal.** The B-286 request (`retry_map.rs`, ported from `tastar-pull`) returns a route with `fallback` false on the bare and the corner map, every leg from the first fitting waypoint passing `segment_is_passable` | `a_legal_channel_is_never_given_up_for_a_fallback` |
| P-5 | **R-2 on the fallback corpora.** No request of the 7,680-request corpus, the golden corpora or the route-check property falls back while the same tree's uncapped retry finds a legal route | WP4 compare; property in `locomotion.rs` |
| P-6 | **B-267 closes.** `known_refused_routes()` is empty: every fresh route of the property passes the route check | `a_fresh_route_passes_the_route_check_under_its_own_knowledge` |
| P-7 | **B-258 closes.** The three `B258_CASES` pass. `free_vertices_beside_a_wall_stay_points` has no failing case | `funnel_tests.rs`: `b258_the_clamp_keeps_to_the_near_exit` un-ignored, `B258_CASES` deleted |
| P-8 | **D-5's derivation.** A clamped end never lies beyond the foot of a disc centre it was clamped out of, on every clamp of the P-1 maps and the sweep (`seed 0xb255`) | unit test `a_clamped_end_stays_on_its_side`, `funnel.rs` |
| P-9 | **The oracle tests hold.** `mesh_route_lengths_are_within_one_percent_of_the_oracle`, `exact_fit_routes_agree_with_the_oracle`, `partial_knowledge_routes_agree_with_the_oracle` and `…_per_cell` hold their bars, and none of their figures gets worse than the base's | `pathfinding_properties.rs` |
| P-10 | **The bound is untouched.** `channel_bounds_never_exceed_a_legal_pull` and `a_clamped_free_end_bounds_nothing` are green unchanged | `search.rs` |
| P-11 | **Determinism.** The four builds and the movement-order rotations give identical routes for P-4's requests and the corpus digests | determinism jobs; `determinism_tests.rs` |
| P-12 | **The ceiling's worst case.** On a constructed lattice map (a 16 × 16 unknown footprint, every request across it) no state exceeds the ceiling's expansions, and the pass's expansions are at most `3 × ceiling × T` | `the_ceiling_bounds_a_pass` |

---

## 8. Worlds that move (predicted)

WP0 runs a shadow counter on the base (scratch): in every pinned world, every route request is searched twice, by the
base and by the uncapped search (both arms of §3.1's switch). A world is **exposed** when any request's route differs.
The counter covers the goldens, the matrix at its seeds of record, the movement harness's development range, the
showcase scenarios and the throughput rows. Predictions, from the counters of §3:
- **Worlds without a structure or terrain obstacle between a unit and its goal do not move.** Their requests take the
  straight leg before TA* runs (`route`'s `segment_clear` check), so dominance never acts. This covers the flat
  throughput rows and the flat matrix battles. A move there is S-N1's kind: a bug.
- **Route corpora.** Expect about 3 % of the 7,680 requests to change, most shorter by under 0.1 % (§3.1), and the
  model gap's few longer ones (P-3). `PATH_GOLDEN` (about 19 of 500) and `CONTOUR_PATH_GOLDEN` (about 24 of 500) and
  `CONTOUR_ROUTE_CHECKSUM` move.
- **Fallbacks.** At least the five property routes and two of the corpus's fallbacks become legal (§3.2, §3.5).
  D-5's golden fallback stays legal (S-N4).
- **Battles.** Exposed worlds with structures or terrain (the showcase, the canyon goldens, any scenario with
  buildings in a unit's path) are expected to move where a unit's channel changes. Each moved world is restated at
  WP6 with its first divergent tick, entity and request, and the rule that changed it (Q0190 (a)). A unit that stalls
  instead of routing, or that falls back where it did not, is a bug (S-N2).
- **The ceiling** binds on no corpus and in no world (D-3). A binding is reported with its request.

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-N1 | WP2 (D-1 latent) changes any pin, golden or corpus route; or a world with no TA* call moves at any WP | Stop; the latent funnel or its counters read into the search |
| S-N2 | P-1 or P-3 fails beyond the model gap: an untraced route longer than the uncapped search's, or a gap case whose trace does not name `refine`'s outside vertex, a clamp or `D-H8`. Or a unit that routed before now stalls | Stop; report the request, both channels and both pulls |
| S-N3 | The ceiling binds in a pinned world, or on more than 0.1 % of any corpus's requests | Stop before WP6; report the requests. Never re-derive the ceiling from them |
| S-N4 | After WP5, D-5's golden request (r 1.0, (63.75, 47.5) → (22.5, 28.5)) or any other request falls back that does not fall back on the base | Stop; WP5 is withdrawn (its commit reverted), and B-258 stays open with the trace |
| S-N5 | Throughput: callgrind instructions per tick on the `64x64, 400` row above +2 % of the base; `showcase_canyon`, `128x128, 400` or the razed-structures row (`razed_structures: 12`) above +2 % instructions (each row alone, `perf stat -e instructions:u`, under the gate lock); or any row below 25 ticks/s | Stop; report the row and the share of D-1 and D-2. The proposed question of §13 applies |
| S-N6 | D-3's derivation gives a ceiling below 64 (the uncapped search's figures need more to hold P-3) | Stop before WP3; the orchestrator files §13's question |
| S-N7 | P-9 or P-10 fails | Stop; the bound or the oracle changed |
| S-N8 | Any determinism difference between the four builds or the rotations | Stop |
| S-N9 | V-1 or V-2 fails and neither default holds | Stop before WP2; amend D-1 |

No rule, constant or bar is changed after a failed run. A failure is a stop, and an amendment must derive any change
from geometry, not from a corpus.

---

## 10. Client consequences

None to build. Units follow the routes they are given. No published field changes. WP6's re-record covers the client
tests that pin simulation output, if any moves.

---

## 11. Work packages (commit order)

Branch `nav-build` from `origin/main`, worktree `.claude/worktrees/nav-build`,
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/nav-build`. Scratch flags and measurement patches stay in
`~/scratch/nav-build/`, never on the branch. Measurements run one at a time under `flock -o ~/scratch/gate.lock`.
Each implementation round hands back after `git merge origin/main`, `cargo gate quick` and its targeted tests. A
verifier runs `cargo gate package` once, on the final tree (Q0061, owner 2026-12-12).

**Rounds.** Round A builds WP0 to WP2. They change no route, so every pin stays identical (S-N1). Round B builds WP3
to WP7 in order and hands back only after WP7, because pins are red between WP3 and WP6 by design (§6). Then one
package gate.

### WP0: records, verify items, counters and the ceiling (S; docs and scratch)
- Settle V-1 to V-5 in `docs/evidence/2026-12-14-partial-knowledge-navigation.md` §1.
- Restate B-154 (any knowledge, §3.1), B-267 (the retry's fallbacks, §3.2) and B-286 (two causes, §3.3) in
  `DESIGN.md` §4, each pointing here. Register **B-289** (the refinement's oscillation; the legal-retry plan's
  Amendments 3 to 5 and their census) as open, out of scope.
- Port the probe of `~/scratch/plan-nav/probe.diff` to the base and dump every corpus request by request (§3, P-3's
  reference arm), the golden corpora, the property, and the §8 shadow counter.
- Measure `s` (V-4) and `w(c)` and `q` (D-3), and write `NAV_TA_STAR_STATE_EXPANSIONS`'s value and derivation into
  the evidence.
- Record D-2's and D-5's rules verbatim in the evidence before any code of WP2 exists.

### WP1: failing tests first (S; `sim_map` tests)
- Port `tests/support/retry_map.rs` from branch `tastar-pull` (`3b8e6532`).
- Add P-4, P-12 and the unit tests of P-1, P-2 and P-8. Mark each `#[ignore = "<WP>"]` where it is red on the base.

### WP2: D-1, the clearance funnel, latent (M; `sim_map`)
`ClearanceFunnel` on every node, advanced and re-read; `covered`, `pinched` and `since_apex`; the counters. Nothing
reads it yet. P-2 green. Every pin identical (S-N1).

### WP3: D-2 and D-3, dominance and the ceiling (M; `sim_map`)
The signature table and fronts, the rule at the pop, the ceiling and its certificate. `NAV_TA_STAR_TRIANGLE_VISITS`
removed; `LaneScratch::visit` keyed by signature (V-3). The module doc's invariants restated. P-1, P-12 green. Run the
corpus compare (P-3, P-9, P-10) and S-N2, S-N3, S-N5.

### WP4: D-4, the retry defers (S; `sim_map`)
The deferred list and its revival. P-4, P-5 green, and P-6 green (the property's pins still listed; WP6 empties
them).

### WP5: D-5, the near exit (S; `sim_map`)
`clamp`'s candidates. P-7 and P-8 green. S-N4 on every corpus.

### WP6: the one re-record and the restatement (S; fixtures, evidence)
Re-record every pin of §6 once, on the four builds. Restate each moved world with a trace (Q0190 (a)). Throughput
(S-N5), callgrind on `64x64, 400`, and the CI floor.

### WP7: bookkeeping (XS; docs)
`DESIGN.md` §4: B-154, B-258, B-267 and B-286 fixed; B-289 kept open with this plan's census of its bound hits. §5's
throughput figures if a row moved. `## As built`; README row status and evidence link. The budget plan's D-4 and the
legal-retry plan get one line each pointing here.

---

## 12. File ownership

| WP | Files |
|---|---|
| WP0 | `docs/evidence/2026-12-14-partial-knowledge-navigation.md` (new), `DESIGN.md` §4 |
| WP1 | `crates/sim_map/tests/{navmesh_tests.rs,support/retry_map.rs}`, `crates/sim_map/src/navmesh/{search.rs,funnel.rs}` (unit tests only) |
| WP2 | `crates/sim_map/src/navmesh/search.rs` (a new `navmesh/clearance.rs` if `search.rs` passes 2,600 lines of production code) |
| WP3 | `crates/sim_map/src/navmesh/{search.rs,lanes.rs,clearance.rs}`, `crates/sim_map/src/pathfinding.rs` (accessors) |
| WP4 | `crates/sim_map/src/navmesh/search.rs` |
| WP5 | `crates/sim_map/src/navmesh/funnel.rs`, `crates/sim_map/tests/funnel_tests.rs` |
| WP6 | `crates/sim_map/tests/{validation_golden_tests.rs,determinism_tests.rs}`, `crates/sim_core/src/movement/locomotion.rs` (the property's pins), golden replay fixtures, the evidence file |
| WP7 | `DESIGN.md`, `docs/plans/README.md`, this plan, one line each in `2026-11-20-tastar-budget.md` and `2026-12-03-tastar-legal-retry-cap.md` |

---

## 13. Owner questions

**None filed.** Every rule follows from a derivation (D-2, D-4, D-5) or from the throughput bar (D-3), and the owner's
standing rules settle the moved battles (Q0190 (a)).

**Proposed, filed only if S-N5 or S-N6 stops the build** (next free number at that time, Q0221 today): "Exact channel
choice costs more than the 2 % throughput bar on row X (figures). (a) Accept the cost up to Y % for routes that are
never longer than a known shorter one. (b) Keep the bar and the ceiling the bar allows, with its uncertified passes
reported as a kept deviation (default). (c) Keep today's cap." The build stops until the orchestrator decides.

---

## 14. Out of scope and decisions recorded (Q0002)

| Item | Reason |
|---|---|
| **B-289**, `refine`'s oscillation | A funnel defect with three stopped amendments (legal-retry plan A3 to A5). D-4 makes its symptom a longer legal route instead of a fallback. Registered at WP0, open |
| B-288, a persisted proptest case's fitting-start fallback | Not reproduced on `main` (legal-retry plan, As built (Amendment 3), finding (a)). Not registered |
| TA* admitting a pinch narrower than `2r` against an outside vertex | Legal-retry plan A4.8. D-1 marks such nodes pinched and never prunes them, so nothing here depends on it |
| An arrival rule for a goal inside a circle, later wedged legs | Legal-retry plan A3.7 |
| The fitted and zero-room retries' radii | They re-pull one channel and do not search |
| The lane search's word bound `K` | Unchanged; only its per-state cap becomes D-2's signature |
| A configuration-space mesh, a visibility graph, Local Clearance Triangulations | D-7 E and F; legal-retry plan §4 |
| Fallback polylines that depend on the triangulation | Legal-retry plan §5 D-6 |

---

## 15. Bug rows

At WP0: B-154, B-267 and B-286 restated (§3); **B-289** registered on `main` (its number from the legal-retry plan,
A3.5, used there only on unmerged branches). **B-374 and B-375 are reserved** for findings during the build (the
`dominated_lost` count, a binding ceiling). At WP7, B-154, B-258, B-267 and B-286 are fixed.

## 16. Risks

| Risk | Mitigation |
|---|---|
| D-1 costs more per child than the point funnel (a tangent instead of a cross product) | `q` enters D-3's ceiling; S-N5 |
| Dominance fronts grow with many arrival angles at one apex | A front holds only pairs no other pair dominates; the ceiling bounds expansions per state whatever the front |
| A model gap hides a longer route | P-3 holds every route to the uncapped search; S-N2 traces each |
| Deferral in the retry costs on a request with no legal channel at all (class N, wedged starts) | The retry pass is bounded by the ceiling; the retry's share of throughput was 0 in every row (legal-retry plan evidence §1); V-4 re-measures it |
| D-5 changes clamps on unrelated requests | P-8 on every clamp; P-3 on the corpora; WP5 can be withdrawn alone (S-N4) |
| The re-record moves many replays | One re-record at WP6, with traces; S-N1 for worlds that should not move |

## 17. Numbers (verified on `origin/main` `9866831a`, `facing-build` `2c910209` and every local branch, 2026-12-14)

- Checksum schema: `main` 92 (`morph-build`'s, merged at `e6400ff2`); `facing-build` `2c910209` stays at 92. This plan
  adds **no schema step**; 93 stays free.
- Bugs: B-373 is the orchestrator's (shell-order audit flake). B-374 and B-375 are reserved here. B-289 is registered
  at WP0 under the number the legal-retry plan gave it (B-288 and B-289 appear on `main` only in that plan's text).
- Question: none filed. The next free number is **Q0221** (Q0220 is the cast-facing plan's).
- Scratch: `~/scratch/plan-nav/` (planning probes and dumps), `~/scratch/nav-build/` (build records).

## As built (implementation agent, round A, 2026-12-14; before merge)

Branch `nav-build` from `origin/main` `9866831a` with `plan-nav` `8e83a648` merged. WP0–WP2, latent: the layout
corpus's 7,680 routes are byte-identical to the base's, and every `sim_map` test target, the golden replays, the
lockstep determinism tests and the matrix are green (S-N1 did not fire). **S-N6 fired at WP0's ceiling derivation**
(evidence §1.8), so the build stops before WP3: D-3's formula admits no `c`, since the corpora's expansions grow by × 1.88 at the smallest ceiling while the row's per-tick TA* share is 4.56 %. Measured on the row itself (§1.9), the prototype's ceiling never binds and costs no more than D-1's own +1.14 %. Evidence:
[`2026-12-14-partial-knowledge-navigation`](../evidence/2026-12-14-partial-knowledge-navigation.md) §1.

| WP | Commit | As built |
|---|---|---|
| WP0 | `8324a284` (records); measurements in the round's last commit | V-1, V-2, V-3, V-5 hold (evidence §1.2); V-1's bound is half a binary angle unit, so D-2's pad is one unit of arc (§1.3). B-154, B-267, B-286 restated; B-289 registered. The planning dumps reproduce on the build tree (§1.4); **correction to §3.2:** besides the five refused routes, three legal retry routes of the route-check property shorten with the retry uncapped. V-4: TA* is 0 % of `64x64, 400` and 4.56 % of `showcase_canyon` per tick (§1.5); `q` = 1.320 (§1.6); `w(c)` with a scratch D-2 prototype (§1.7). **The derivation admits no ceiling** (§1.8): S-N6. The prototype also shows the ceiling binding on 0.8 % to 11.2 % of the layout requests for every `c`, against §8's prediction of none (S-N3's kind). The canyon row measured directly with D-1 and the prototype: evidence §1.9. The §8 shadow counter: evidence §1.10 (no golden replay, matrix battle or harness scene exposed) |
| WP1 | `3945d8be` | `tests/support/retry_map.rs` ported unchanged. P-4 (red on the base, ignored for WP4), P-12 (green on the base against the visit cap; WP3 swaps in the ceiling and adds the per-state half as a unit test), P-8 (red on the base, ignored for WP5). **P-1 and P-2 moved:** they need the clearance funnel's types, so P-2 landed with WP2 and P-1 lands with WP3 (its exhaustive arm is the dominance-off, ceiling-at-maximum switch that WP3 builds for P-3). B-376 registered: a pre-existing `D-H8` proptest failure the base fails too, unrelated to this plan |
| WP2 | `a2e144fe`, `99c9b991` | D-1 as planned, in `navmesh/clearance.rs` (`ClearanceFunnel`, `Circle`, `Apex`) and `search.rs` (`child_clearance`, the apex trie, `reread_portals` shared with the point funnel). Tangents through `funnel::clearance_tangent`. The vertex stamp caches free as well as clampable (`MeshSearch::classify`); `BoundPortal` carries each end's vertex and offset sign. `pinched` is inherited by the children (a recorded choice: a pinched ancestor's `L` is not a disc's path). `Apex`, `apex_key` and `covered` are latent until WP3 (`expect(dead_code)` outside tests). The second commit keeps each side's tangent direction (one tangent per portal end instead of up to three; `q` 1.320 → 1.218, the canyon row's latent cost +1.97 % → +1.14 % per tick, evidence §1.6, §1.9). P-2 and a closed-form test of two corners green |

**Not run in this round:** no gate tier (the brief's instruction), the determinism jobs, and S-N5's wall-clock
throughput rows (WP6's).

## Amendment 1 (orchestrator, 2026-12-14): the ceiling is judged on the throughput rows (S-N6; Q0221 default (d))

S-N6 fired in round A (evidence §1.8–§1.9). D-3 projected the cost of the exact search from the request corpus and the bench's
TA* share; by that projection no ceiling of 16 or more stays within the 2 % bar (5.9 % at 16, 26.2 % at 512 on
`showcase_canyon`). Measured on the row itself, the prototype's ceiling never binds, routes and checksum are unchanged, and the
cost is the clearance funnel's alone, +1.14 % per tick. The corpus over-weights requests that the shipped rows never make, so it
is the wrong instrument for a per-row bar. Changing how a pre-registered bar is measured is the owner's call (Q0162's spirit,
Q0213's precedent), so Q0221 is filed with this amendment as its default; the build proceeds on it meanwhile.

Decision:
- **D-3, restated.** `NAV_TA_STAR_STATE_EXPANSIONS` is the largest value of {16, 32, 64, 128, 256, 512} whose measured cost stays
  within S-N5's +2 % per tick (callgrind for `64x64, 400`, `perf stat` instructions for the other three rows) on every row S-N5
  names, measured in WP3 on the WP3 tree. If even 16 exceeds the bar on a row, stop and report (S-N5).
- **S-N6 and S-N3, restated.** The ceiling may bind on corpus requests. Every corpus request where it binds is counted in WP3 and
  reported as an uncertified pass; that share is a kept deviation recorded in the As built, and B-154 is closed only for requests
  where the ceiling does not bind. A binding ceiling in any pinned world (goldens, matrix, harness scenes) is still a stop.
- **Nothing else changes:** the dominance rule (D-2), the legal-only retry's deferral (D-4) and the near-exit clamp (D-5) are
  built as planned.

## As built (implementation agent, round B, 2026-12-14; before merge)

Round B built WP3 and WP4, withdrew WP5, and stopped at **S-N2** before WP6
([evidence §2](../evidence/2026-12-14-partial-knowledge-navigation.md)). No pin was re-recorded. The route pins and
goldens on this branch are red by design (§6), as between WP3 and WP6, until a later round re-records them or WP3 and
WP4 are withdrawn.

| WP | Commit | As built |
|---|---|---|
| WP3 | `54450719`; the ceiling's value is still 512, pending the measurement queued as unit `ss-nav-ceil` | D-2 and D-3 as in evidence §1.3 (`clearance::Fronts`, `MeshSearch::admit`, `certify`; `ceiling_passes` and `uncertified` with `Pathfinder` accessors). `NAV_TA_STAR_TRIANGLE_VISITS` and the lane visit lists are removed; the table keys a lane search's states by word (V-3). P-1 green on 128 maps (553 decided requests, 0 differ). Its exhaustive arm cannot end where no goal channel is unpinched, so both arms run under one per-state guard (255) and a request the guard cuts is not decided (44): a recorded change to P-1's harness, not to the rule (evidence §2.1). P-12 green. The ceiling per Amendment 1: evidence §2.2; its throughput half runs in unit `ss-nav-ceil` (queued on the gate lock), and the next round sets the value from it. The share of corpus requests where the ceiling binds (kept deviation under Amendment 1): 0.81 % of the layout corpus and 2.8 % of the golden corpora at 512 (11.2 % and 14.6 % at 16) |
| WP4 | `58cfe6b7` | D-4. A revived arrival is expanded without being compared again, and its dominated descendants are deferred in turn: the reading under which D-4's "dominated again" clause is not a no-op (evidence §2.3). P-4 green (B-286 routes legally). P-5 holds on the corpora; one new fallback against the base, `pc 59 q9`, which the uncapped arm also has. **P-6 red:** B-267's and B-286's five routes now pass the route check, but a wedged-start route the base accepts is refused (evidence §2.3), B-267's wedged-leg mechanism on a channel dominance chose |
| WP5 | `9fbe9c79`, reverted by `d51fb1dc` | D-5 as planned. The B-258 cases pass, but P-8 (355 of 8,503 clamps beyond another disc's foot) and P-7 (six new cases over the 1.01 bound) fail. Withdrawn as S-N4 prescribes; B-258 stays open with the trace (evidence §2.4, `DESIGN.md` §4) |
| WP6, WP7 | — | Not built: S-N2 fired (evidence §2.5). P-3 finds 14 layout and 2 golden routes longer than the uncapped arm with no model-gap trace, among them `ps 8 q2` at +60.7 % (legal 74.74 against the uncapped retry's 46.50: the retry finds a longer legal channel, so D-4 never revives the shorter one). Only the bookkeeping of the stop is done (this section, evidence §2, the README row, B-258's row) |

## Amendment 2 (proposed, for the orchestrator): S-N2's cause and the smallest sound change

Proposed by the design round of 2026-12-14 after S-N2 fired in round B. Diagnosis:
[evidence §3](../evidence/2026-12-14-partial-knowledge-navigation.md) (scratch probes on a copy of `7d8111cf`, never
committed). Nothing below is built; the orchestrator accepts, changes or rejects it.

**Diagnosis, per failing route.**
- **The dominance rule is sound on its model.** For each of the thirteen first-pass layout routes and the two golden
  routes, the channel the reference returns was dominated at some state by an arrival whose continuation through the
  same triangles is a channel (D-2 step 4 never fails) with a model length no greater (equal in nine). The signature,
  the apex-length comparison and the ceiling are not the cause (§3.2).
- **The model is coarser than the pull.** The returned pull exceeds the model where the model leaves something out:
  a clampable end that the pull clamps or rounds (ten layout routes and `CONTOUR_PATH_GOLDEN` 139), `refine`'s
  outside vertex (`pc 58 q13`; `PATH_GOLDEN` 335, whose shorter illegal pull displaces a legal incumbent), a D-A3
  departure (`ps 44 q0`) and the inscribed emission of arcs (`ws 8 q6`, +0.004 %). The clamp dominates because under
  per-cell knowledge relaxed models (an end left out) are common and win comparisons against exact ones (§3.2, §3.3).
- **`ps 8 q2` is D-4's revival order:** the retry's shorter legal channel is dominated by an arrival whose every pull is
  illegal, and the retry finds a longer legal detour before it would revive anything (§3.1).
- **P-6 is not dominance:** the cap-255 search without dominance returns and refuses the same route. The route check
  holds a wedged leg after the first to the true map instead of the request's knowledge, against D-K (§3.4).

**Proposed change (three parts, each derived from geometry or from D-K, none from a corpus figure).**
1. **D-4, replaced: the legal-only retry does not apply dominance.** It runs TA* with the ceiling and the certificate
   only; `deferred_arrivals`, `revived` and the revival in `next_open` are removed. *Why sound:* dominance proves that a
   continuation of the dominator is no longer *in clearance length*; the retry ranks channels by legality first, and a
   dominated channel can be the only legal one (D-4's own premise). No deferral order restores `f` order once a legal
   incumbent stops the pass (§3.1, `PN_REVIVE=1`). The retry runs only after every re-pull failed, so its cost is
   bounded by the ceiling and off the throughput rows. Effect: `ps 8 q2` 74.74 → 46.504 (the reference's route).
2. **D-1/D-2, restricted: a relaxed funnel never dominates.** A clearance funnel that left out a clampable end, at its
   node or an ancestor's (a sticky flag `relaxed`, set where `portal_circle` returns `None`, inherited as `pinched`
   is), may be dominated but never joins a front. *Why sound:* a relaxed model is a lower bound on its channel's
   clearance length with the clamp, so `L₁ + ρα ≤ L₂` with a relaxed first arrival does not show that its
   continuations are no longer. An exact first arrival may still dominate a relaxed second one: the second's true
   length is at least its model, which is at least the first's. D-2's derivation then holds for the clamp as well as
   for the rest of the model (S-N2's clamp exception is no longer needed for dominance; the clamp remains a pull
   feature). Effect: layout routes longer than the reference 13 → 2, golden 2 → 0 (§3.5).
3. **The route check holds a wedged leg to the request's knowledge (D-K).** In `route_is_usable`
   (`sim_core/src/movement/locomotion.rs`), a leg from a waypoint where the disc does not fit is held to
   `known_leg_permits` (the centre line under the request's knowledge, inside the body's domain), as the first leg
   already is and as the search's `is_legal` holds it, instead of `MotionPolicy::route_permits_segment` on the true map.
   *Why sound:* D-K and B-263 refuse a route only for what its search could have avoided; an unseen structure is
   open ground to the search, and the step itself stays physical. Effect: P-6's refusals go to none (a2 and the
   reference); the base passes the property unchanged. This touches `sim_core` (outside §12's file list) and can move
   worlds where a wedged unit's later leg crosses an unseen structure; the §8 shadow counter is re-run for it at WP6.
   Proposed bug row **B-374** (reserved by this plan): "the route check holds wedged legs to the true map, not the
   request's knowledge".

**S-N2's model-gap list, restated (orchestrator's call).** After parts 1 and 2 two layout routes stay longer than the
reference: `ps 44 q0` (+0.20 %, the D-A3 departure: the start lies inside the first rounded vertex's circle, and the
pull departs along the start's own tangent, which the model does not draw) and `ws 8 q6` (+0.004 %, the reference's
pull is shorter than its own model by the inscribed chords of an extra rounded free vertex). Both are features of the
pull named in its construction (`depart_from_inside`, `Emission::Inscribed`), of the same kind as the three S-N2 lists
(`refine`'s outside vertex, the clamp, `D-H8`), so the proposal adds them to that list. That changes the text of a
pre-registered stop rule after a run; if the orchestrator does not accept it, the alternative is to mark a funnel
whose start lies within `ρ` of a bounding vertex of its channel as relaxed too (the derivation of part 2 applies; not
measured), and S-N2 stays as written for the emission case (+0.004 %), which would then stop the batch.

**Predicted effect on the acceptance properties** (a2 plus part 3 unless stated):
| # | Prediction | Basis |
|---|---|---|
| P-1 | Green: part 2 only removes dominators, so the pruned search's least model length cannot rise above the exhaustive one | §2.1's harness, rule unchanged otherwise |
| P-2 | Green once the recomputation sets `relaxed` the same way (a field of the funnel) | the flag is set in `advance`, which both paths call |
| P-3 | Layout: 2 routes longer than the reference (§3.5), both traced (departure, emission); golden: 0 | §3.5 |
| P-4 | Green | §3.5, measured |
| P-5 | Holds (no fallback where the reference is legal). New fallbacks against the base: `pc 59 q9`, `ps 59 q9`, which the reference also has, with its retry's ceiling binding. Proposed row **B-375**: "a wider legal-only retry falls back where cap 4 routed: the ceiling binds on shorter illegal channels" | §3.5 |
| P-6 | Green once `known_refused_routes()` is emptied at WP6 (no route refused) | §3.4, measured |
| P-7, P-8 | Unchanged: WP5 stays withdrawn, B-258 open | round B |
| P-9, P-10 | Predicted green (the bound is untouched); not run in this round | — |
| P-11 | Predicted green: one more `bool` of search scratch, fixed point only, no hashed state, no schema step | D-6 |
| P-12 | Green | §3.5, measured |

**Throughput.** On the probe build the three S-N5 rows other than `64x64, 400` (which never reaches TA*) keep their
checksums, and a2 differs from a0 by at most 0.01 % instructions per tick (§3.5): neither part 1 nor part 2 reaches a
throughput row. On the corpora part 2 costs: layout expansions × 11.1 of cap 4 (a0: × 5.58), golden × 30.3
(× 17.5), and the ceiling binds on 1.77 % of layout and 4.6 % of golden requests (0.81 %, 2.9 %), a kept deviation
under Amendment 1. The ceiling's value still waits for `ss-nav-ceil`, which should be measured on the amended tree.

**Work packages if accepted.** WP3a (part 2, `clearance.rs`, P-1 and P-2 extended to the flag), WP4′ (part 1, D-4's
code removed; `deferred` diagnostic removed), WP4b (part 3, `locomotion.rs`, B-374), then the ceiling measurement, then
WP6 as planned (re-record, `known_refused_routes()` emptied, shadow counter re-run for part 3), WP7.

**If rejected.** No sound change was found that keeps D-2 for relaxed funnels, so the alternative is to withdraw
WP3 and WP4 (revert `54450719`, `58cfe6b7`), keep the visit cap of 4, and leave B-154, B-267 and B-286 open with this
evidence. Part 3 (B-374) stands on its own and could land separately, though with the cap of 4 no property route
currently exercises it.

## Amendment 3 (orchestrator, 2026-12-14): Amendment 2 is accepted; S-N2's allowed causes gain two model gaps (Q0222)

Amendment 2, as proposed by the S-N2 diagnosis (evidence §3), is accepted in all three parts: the legal-only retry applies no
dominance (D-4's deferral removed); a funnel that left out a clampable end is `relaxed` and never dominates; and the route check
holds wedged legs to the unit's knowledge (`known_leg_permits`, B-374, a `sim_core` change added to this plan's file list).

S-N2 lists the causes by which a route may come out longer than the uncapped search (`refine`, the clamp, `D-H8`). With parts 1
and 2, two traced routes remain, each a gap of the funnel model rather than of dominance: the D-A3 departure (`ps 44 q0`, +0.20 %)
and the inscribed arc emission (`ws 8 q6`, +0.004 %). Adding them to S-N2's list after a run changes a pre-registered stop rule,
which is the owner's call; Q0222 is filed with this as its default, and the build proceeds on it. Any further route longer than
the uncapped search, not traced to one of the five named causes, still stops the build.

Kept deviations, recorded in WP7's As built: the share of requests where the ceiling binds (measured with Amendment 2: 1.77 % of
layout, 4.6 % of golden requests at ceiling 512, before Amendment 1's per-row choice of the ceiling); B-375 (`pc 59 q9`, `ps 59
q9` fall back where cap 4 routed; the uncapped search falls back too).

Order of work: WP3a and WP4′ (parts 1 and 2), WP4b (part 3, B-374), then Amendment 1's ceiling measurement on the amended tree
(`ss-nav-ceil`), then WP6 and WP7. WP5 stays withdrawn (B-258 open).

## As built (implementation agent, round C, 2026-12-14; before merge)

Round C built Amendment 2 (WP3a, WP4′, WP4b), confirmed the diagnosis figures, measured Amendment 1's ceiling on the
amended tree and stopped at **S-N5** before WP6 ([evidence §4](../evidence/2026-12-14-partial-knowledge-navigation.md)).
`origin/main` `a337a130` merged first (`993b8798`). No pin was re-recorded; the route pins and goldens stay red by design.

| WP | Commit | As built |
|---|---|---|
| WP3a | `84469ccc` | Amendment 2 part 2: `ClearanceFunnel::relaxed` (any portal with a clampable end, inherited); a relaxed arrival is compared but joins no front. P-1 and P-2 green (P-2 counts 65,746 relaxed nodes of 158,902) |
| WP4′ | `84469ccc` | Part 1: the legal-only pass compares nothing; D-4's deferral and its diagnostic (`MeshSearch::deferred`, `Pathfinder::mesh_deferred_arrivals`) removed, so §5's list loses `deferred`. `the_legal_only_pass_compares_nothing` green. P-4 green |
| WP4b | `911575dc` | Part 3, B-374: `route_is_usable` holds wedged later legs to `known_leg_permits`; `MotionPolicy::route_permits_segment` removed (no other caller). P-6: no route refused (the five pins are WP6's to empty) |
| Diagnosis | — | Confirmed exactly: the corpora equal the design round's a2 request by request; layout 2 routes longer than the uncapped search (`ws 8 q6`, `ps 44 q0`, Amendment 3's causes), golden 0; binds 1.77 % and 4.6 % at 512; new fallbacks `pc 59 q9`, `ps 59 q9` (B-375). S-N2 does not fire |
| Ceiling | — | **S-N5 fires.** `64x64, 400` +0.005 %, `showcase_canyon` +0.89 %, `128x128, 400` −0.01 % at every ceiling, worlds unchanged; the razed row is above +2 % at every ceiling (+5.31 % at 64 to +81.42 % at 256; +17.55 % at 16) and its world moves at each. At 16 the search's own cost (D-1 about +0.9 M, the rest of the search about +2.2 M instructions a tick) is about +11 % of the row before the moved battle's share. The constant stays 512, unset by measurement |
| WP6 | — | Prepared at 512 and shelved (patch in `~/scratch/nav-build/c/`): the two golden digests, `pc 58 q13`'s pin (48.192), `B258_CASES` (`(6, 8, 4, 5)` passes, its mirror `(5, 8, 4, 5)` fails by B-258's clamp, as without dominance), the property's pins emptied. No pinned world moves (golden replays, matrix, scenario and routing targets green) |
| WP7 | — | Not built: S-N5 stopped the round. The proposed question is in the round's report |

## Amendment 4 (orchestrator, 2026-12-14): S-N5 fired; exact channel choice is withdrawn, B-374 lands alone

Round C built Amendment 2 and matched the diagnosis route for route (S-N2 held), then measured the ceiling (evidence §4): on the
razed-structures row the search alone costs about +11 % per tick at ceiling 16 and the row costs +5.3 % to +81 % at every ceiling
from 16 to 512, against S-N5's +2 %. Amendment 1 says to stop if even 16 exceeds the bar.

Decision (the stop rule's own remedy; scoping is the orchestrator's call, charter §8):
- **Withdrawn:** WP2 (the clearance funnel, which nothing else reads), WP3 and WP3a (dominance and the ceiling), WP4 and WP4′ (the
  retry's deferral, then its removal). TA* keeps today's visit cap of 4. B-154, B-267 and B-286 stay open; their rows record this
  attempt and its cost (evidence §2–§4), so a later plan starts from the measurement, not from a guess. Q0221 and Q0222 become moot
  for this plan; they stay open for the owner, and an answer will be recorded if a later plan revives the approach.
- **Kept:** WP4b (B-374): the route check holds wedged later legs to the unit's knowledge (`known_leg_permits`), a fix of the
  knowledge rule D-K that stands on its own. WP0's records and WP1's tests stay where they test what is kept (ported `retry_map.rs`,
  B-374's tests); tests of withdrawn parts go with them. WP5 stays withdrawn (B-258 open; record the `(6,8,4,5)`/`(5,8,4,5)` note).
- **Bars for what lands:** S-N1 for B-374: every golden, pin and matrix battle identical unless B-374 itself moves a world, which is
  then restated with a trace (Q0190 (a)); S-N5's rows within +2 %.

## As built (implementation agent, round D, 2026-12-14; before merge)

Round D carried out Amendment 4 ([evidence §5](../evidence/2026-12-14-partial-knowledge-navigation.md)). The withdrawn
packages were reverted newest first, so `crates/sim_map/src/` is byte-identical to `origin/main`'s and TA* keeps
`NAV_TA_STAR_TRIANGLE_VISITS` = 4 exactly as there. `origin/main` `10c7d593` merged (`fa01658a`). No pin was re-recorded:
none moved.

| WP | Commit | As built |
|---|---|---|
| WP2, WP3, WP3a, WP4, WP4′ | reverted by `8d0ffeb9`, `114e5a1a`, `e8431905`, `7773ee03`, `65735d3c` | Withdrawn (Amendment 4). `navmesh/clearance.rs`, the dominance fronts, the ceiling and its certificate, the deferral and their accessors are gone. Q0221 and Q0222 stay open for the owner, moot for this plan |
| WP5 | reverted by `d51fb1dc` (round B) | Withdrawn. B-258 open, with the `(6, 8, 4, 5)` / `(5, 8, 4, 5)` note (evidence §4.4) in its row |
| WP0 | `8324a284`, `50849ed5` | Records kept: B-154, B-267, B-286 restated, B-289 registered, B-376 registered; WP0's measurements stay as evidence §1 |
| WP1 | `3945d8be`, adjusted in `b4564675` | Kept where it tests what is kept: `tests/support/retry_map.rs` (B-286's map; `b286s_request_starts_wedged_and_is_routed`) and P-12, renamed `the_visit_cap_bounds_a_pass`. Dropped with their parts: P-4 (D-4) and P-8 (D-5) |
| WP4b | `911575dc`, test in `b4564675` | B-374 fixed: the route check holds a wedged later leg to `known_leg_permits`. On the cap of 4 the route-check property draws no such leg, so its counter is removed and B-374 has a direct unit test, `a_wedged_later_leg_is_held_to_the_routes_knowledge` (red with the old rule). The property's five pins (B-267, B-286) stay |
| WP6 | — | Not needed: S-N1 holds for B-374. `sim_map` and `sim_core` in release (every target: goldens, route pins, matrix, lockstep, route tests, unit tests) green; the golden replays green in debug and in `wasm32-wasip1` debug and release. S-N5's rows against `origin/main` `10c7d593`: `64x64, 400` +0.005 % (callgrind), `showcase_canyon` +0.002 %, `128x128, 400` +0.001 %, razed +0.001 % (`perf stat` instructions), every checksum identical |
| WP7 | this round's last commit | `DESIGN.md` §4: B-374 registered fixed; B-154, B-267, B-286 open, each with this attempt and its cost (evidence §2–§4); B-258 open with the mirrored-pair note; B-289 and B-376 as registered. B-375 is not registered: it was a fallback of the dominance search, and with the search back to `main`'s the corpora are `main`'s. README row Done for B-374, the withdrawal stated |
