# Blueprint: The Visit Cap of TA*'s Legal-Only Retry (B-286)

This plan fixes bug **B-286** (`DESIGN.md` §4, number provisional): the legal-only retry of TA* (plan
[`2026-11-20-tastar-budget`](2026-11-20-tastar-budget.md) D-3) keeps only the first `NAV_TA_STAR_TRIANGLE_VISITS` (4)
arrivals at each (triangle, entry edge) state. When the triangulation changes, that cap can drop the only channel
whose pull is legal, and the request falls back to the portal midpoints although a legal route exists.

**Status of this document.** Stage 1 blueprint under charter §6, written on 2026-12-03 against `main` at `7d773a3f`
(checksum schema 72). Line numbers drift, so search for the quoted symbol. Claims not confirmed while planning are
marked **verify**. Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): …`.

**Why a full plan (charter §6).** The fix changes the routes of requests that fall back today. It can move golden
replays and battle outcomes wherever a unit's route falls back, and it re-pins up to three `sim_map` digests
(`PATH_GOLDEN`, `CONTOUR_PATH_GOLDEN`, `CONTOUR_ROUTE_CHECKSUM`). Plan `2026-12-02-diagonal-cliff-walkability`'s
WP4b (B-250) waits on it (its Amendment 4, A4.4 on branch `b250-amend4`).

**Inputs.**
- The B-250 WP4b builder's trace: evidence §13 (R3) of `docs/evidence/2026-12-02-diagonal-cliff-walkability.md` on
  branch `b250-wp4b` (`3dea716a`, `8e9c5cc2`), and its scratch `~/scratch/b250/` (`r3_main.txt`, `r3_wt.txt`,
  `routes_main.txt`, `routes_wt.txt`, `corpus_wt.txt`, `scripts/zz_r3.rs`, `scripts/zz_corpus.rs`). Read only.
- Plan [`2026-11-20-tastar-budget`](2026-11-20-tastar-budget.md): D-1 (the channel-geodesic bound and its
  admissibility, §4.3), D-2 (S11's termination; the work bound that the cap gives), D-3 (the legal-only retry), D-4
  (the cap kept, its residual B-154), D-8 (the measurement method this plan follows).
- Plan [`2026-11-19-funnel-fallbacks`](2026-11-19-funnel-fallbacks.md) (B-141: fallback classes E and M, the kept
  wedged-start fallbacks) and plan [`2026-11-19-partial-knowledge-funnel`](2026-11-19-partial-knowledge-funnel.md)
  (class N: no legal channel).
- Plan [`2026-12-03-movement-work-on-solver`](2026-12-03-movement-work-on-solver.md) WP-K (B-267, the four pinned
  routes the route check refuses) and its §4.5 and §4.8 (held-out sets).

**Questions.**

| Question | State | Where |
|---|---|---|
| Owner, 2026-11-20: no fitting to the test set; survey algorithms first; simpler deviations allowed | Standing | §4, D-3 |
| Owner, 2026-11-24: good movement beats a close matchup's winner (charter §8) | Standing | §8 S-6 |
| [Q0051](../questions/closed/0051-sc2-mechanics-standing-rule.md) and [Q0052](../questions/closed/0052-sanctioned-sc2-deviations.md) | Standing; no deviation touched | §2 |
| Q0061 hand back after `cargo gate quick`; a verifier runs `package` | Standing | §9 |
| Q0002 scoping is the agent's call if written down | Standing | §12 |
| `docs/questions/open/` (0144, 0146, 0170) | None on route search | — |

No owner question is filed: every choice below follows from a standing rule or a derivation.

---

## 1. Summary

1. **Defect (§2).** The legal-only retry is TA* with one change: a channel whose inscribed pull fails the segment
   predicate neither becomes the incumbent nor ends the search. Its visit cap is the normal search's, 4 arrivals per
   (triangle, entry edge) state, which the budget plan measured on routes, not on legality. The four arrivals that
   survive at a state are the four lowest bounds. In the legal-only search those can all lead to illegal pulls, and the
   fifth, whose pull would be legal, is discarded. Reproduced on `main` with no bevel (§2.2): a 57-point fallback; caps
   of 32 or 64 give a legal 25-point route of 51.77.
2. **The ±30 swing is the same family (§3).** Each of the nine contour-corpus requests whose length swings by about
   ±30 world units between `main` and the WP4b tree is a portal-midpoint fallback on the WP4b tree. They are not clean
   routes. A midpoint polyline follows the triangle edges, so its length moves with them. Those requests are in scope
   as would-be fallbacks. No separate row is registered. A residual that has no legal channel stays B-141's kept
   fallback.
3. **Survey (§4).** Eleven candidates, among them Pareto dominance over (`g`, entry interval) labels, Polyanya's
   interval search, an uncapped retry under an expansion budget, S11's TA*(F), a tangent visibility graph, Local
   Clearance Triangulations and TRA*.
4. **Design (§5): a certified, widening retry.**
   - **D-1, a certificate.** Every TA* pass records `f_cut`, the least `f` of any arrival the cap discarded. `f` is
     admissible for every channel through that arrival (budget plan D-1, §4.3). So a pass whose best legal route is no
     longer than `f_cut` has returned what an uncapped legal-only TA* returns. A pass that discards nothing and finds
     no legal route has proved that no channel's pull is legal.
   - **D-2, widening.** The retry runs with the cap at 4, then doubles it while the pass is uncertified, up to
     `NAV_TA_STAR_RETRY_VISITS_MAX`. It keeps the shortest legal route of any pass. The first pass is today's retry,
     so a result can only get shorter or turn from fallback to legal.
   - **D-3, the ceiling is derived from the cost bar, before the acceptance runs.** `c_max` is the largest power of two
     whose worst-case retry cost, `(c/2 − 1)` times today's retry share of the worst throughput scenario, stays within
     1 % of that scenario's instructions. With the budget plan's 0.02 % that is 64. It is not chosen from the repro.
   - **D-4.** The normal search, its second pass and the three re-pulls are unchanged. The certificate is also
     computed there, as a counter for B-154, and acts on nothing.
5. **Acceptance (§6), fixed now.** The main-only repro becomes legal. Every changed request of every corpus falls into
   bucket K1 (fallback to legal) or K2 (a retry's legal route gets shorter), and none into any other bucket. The oracle
   gates stand: `exact_fit_routes_agree_with_the_oracle` worst ≤ 1.0443, and the two other oracle tests no worse. Pins
   are identical on four builds. Results do not depend on movement order.
6. **Worlds expected to move (§7).** Only routes that fall back on `main` can change. Predicted: `CONTOUR_ROUTE_CHECKSUM`
   moves, and `PATH_GOLDEN` and `CONTOUR_PATH_GOLDEN` may move. Golden replays, the matrix, the showcase and the harness
   are predicted byte-identical, and each move is traced to a K1 or K2 route. The mesh digests do not move.

---

## 2. The defect

### 2.1 How the retry works on `main`

`crates/sim_map/src/navmesh/search.rs`, `route`: TA* runs (`two_pass`); its returned channel is re-pulled pinned,
fitted and zero-room; and only when all of these are illegal does `legal_only_retry` run `ta_star` with
`Query::legal_only`. In `ta_star`:

- A goal arrival is pulled (`radius_funnel`, inscribed, shrunk) and admitted as the incumbent only if `is_legal` holds.
- The loop ends when the least open `f` reaches the legal incumbent's length, or when the open list empties.
- **The cap.** The fifth and later arrivals at a `(triangle, entry edge)` state are discarded (`visits[state] >=
  NAV_TA_STAR_TRIANGLE_VISITS`; lanes count per `(state, word)` through `LaneScratch::visit`, which takes the cap as a
  parameter).
- The module doc says: "the first is always expanded, so no route is ever missed". That holds for the *existence* of a
  channel. It does not hold for the existence of a channel *with a legal pull*, which is the only question the retry
  asks.

### 2.2 The reproduction (on `main`, no bevel)

The route-check property's map (`movement::locomotion::tests::a_fresh_route_passes_the_route_check_under_its_own_knowledge`,
`partly_known_contours`, seed `0x0B_0263`: 48 × 48, twelve 5.0.14 contours, half their cells known). One more known
1 × 1 structure stands in corner cell (47, 0), outline `(2, 0), (0, −2), (2, −2)` in quarter cells from the cell's
centre. It occupies exactly the WP4b bevel's triangle, 6.6 cells from the request's nearest point.

| | Value |
|---|---|
| Start (raw) | `(177760017545, 49812353398)` ≈ (41.388, 11.598), wedged (the first leg fails `segment_is_passable`) |
| Goal (raw) | `(152348992770, 177930191072)` ≈ (35.472, 41.428) |
| Radius (raw) | `3147011907` (0.7327) |
| `main`, no corner structure | the retry finds an 11-point route of 32.99 (`r3_main.txt`) |
| `main`, corner structure | 57-point portal-midpoint fallback |
| `main`, all four corners occupied | 58 points (as on WP4b) |
| cap 8 or 16 (scratch) | still falls back |
| cap 32 or 64 (scratch) | legal 25-point route, 51.77 |

On both trees the first channel and its three re-pulls are the same illegal zigzag through (37.8, 25.8). On the
corner layout the first channel starts in the re-apexed fan of the map corner (48, 0). Its long thin triangles
funnel many channels through the same few states, and those states' four slots go to channels whose pulls are
illegal.

### 2.3 Relation to the open rows

- **B-149** (fixed). Its D-3 created the retry; its row names the cap as one of two cuts. That row is closed and stays
  closed.
- **B-154** (open). The same cap in the *normal* search discards a better channel (routes up to 4.3 % longer). Same
  mechanism, different symptom and scope. B-154 stays open for the normal search; its row gains a pointer to B-286.
  B-286 is a separate row because its symptom is a fallback where a legal route exists, a correctness bug, where
  B-154's is optimality.
- **B-141** (fixed, with kept fallbacks): wedged starts and diagonal exact pinches keep their counted fallback by
  design. Where no legal channel exists (D-1's proof case), this plan changes nothing for them.
- **B-267** (open). Its four pinned routes hold 35 to 49 points, so some may be fallbacks. If the retry makes one of
  them legal and the route check accepts it, the pin is restated test-only (§9 WP3). B-267 is not otherwise in scope.

---

## 3. Is the ±30 world-unit swing the same mechanism?

The WP4b builder saw clean routes of the contour corpus (`contour_route_checksum`'s 1,000 all-known requests) swing
by about ±30 world units between `main` and WP4b, for example (13.0, 11.5) → (34.0, 37.5) at r 0.9375, 44.44 →
81.77. Their reading was that TA* picks a different homotopy class.

**Check (this plan, from `~/scratch/b250/`).** `routes_main.txt` and `routes_wt.txt` (one line per request on
`main` and on WP4b) differ on 14 of the 1,000 requests. `corpus_wt.txt`, WP4b's dump with the fallback flag, flags 9
requests as fallbacks: 109, 364, 392, 431, 452, 488, 757, 965 and 997. These are exactly the 9 of the 14 whose length
changes:

| Request | `main` | WP4b | Fallback on WP4b |
|---|---:|---:|---|
| 109 (13.0, 11.5) → (34.0, 37.5), r 0.9375 | 44.44 | 81.77 | yes |
| 364 (26.0, 34.0) → (48.5, 61.75), r 0.875 | 54.45 | 54.21 | yes |
| 392 (57.25, 34.0) → (43.75, 27.75), r 0.8125 | 61.23 | 91.22 | yes |
| 431 (61.5, 34.0) → (60.0, 22.5), r 0.625 | 80.11 | 110.18 | yes |
| 452 (25.0, 34.0) → (46.25, 21.0), r 0.8125 | 95.41 | 64.55 | yes |
| 488 (40.0, 34.0) → (39.75, 26.75), r 0.75 | 59.55 | 89.29 | yes |
| 757 (6.75, 34.0) → (44.0, 4.5), r 0.375 | 110.09 | 79.48 | yes |
| 965 (13.5, 21.25) → (25.25, 48.0), r 0.875 | 79.58 | 65.69 | yes |
| 997 (43.0, 17.0) → (3.75, 9.0), r 1.0 | 59.61 | 59.21 | yes |

The other five changed requests (45, 180, 292, 738, 917) gain one waypoint at equal length and are clean. The `main`
routes of the swinging nine also look like midpoint polylines: lattice points such as (32.0, 30.0), (32.0, 32.0) and
(32.0, 34.0) on the central block's edges, and detours such as (15.0, 49.0) → (47.0, 49.0) → (32.0, 34.0). The WP4b
evidence counts 9 fallbacks on `main` too. That they are the same nine is **verify** at WP0, since `routes_main.txt`
carries no flag.

**Decision.** The swing is not TA*'s choice between two clean channels. Each swinging request is a fallback, and a
fallback's polyline is the portal midpoints of the first channel, so its length follows the triangle shapes by
construction. It is the same family as the repro: requests that reach the retry. Each one is classified at WP0:
- **(c1)** the widening retry finds a legal route: fixed by this plan (bucket K1);
- **(c2)** the certificate proves no legal channel (nothing discarded, none legal): a kept fallback (B-141's class, or
  class N), out of scope; its midpoint length may still swing with the triangulation, and B-250's bucket (q4)
  ("fallback on both trees") already admits it;
- **(c3)** uncertified at `c_max` and still no legal route: a residual of this row, reported by request.

So no new row is registered for the swing. B-250 A4.3's rule "register a new bug row if the shorter route is legal on
both meshes" is answered by this classification: a legal shorter route that the retry misses is B-286 itself.

**A second question this plan also classifies.** On the corner layout the widened retry finds 51.77, while `main`
without the corner structure finds 32.99. WP0 checks whether the 32.99 polyline's legs, from the first fitting
waypoint, pass `segment_is_passable` on the corner layout's mesh:
- if they do and the certified retry still returns 51.77, the 32.99 channel is refused before the cap (by the width
  test, the wedged-start rule of pathfinding D-3, which reads the start triangle's edges, or the reach checks of the
  second pass). That is triangulation-dependent admissibility, a separate defect, registered as a new row (next
  free) and not fixed here;
- if the certified retry returns about 33, the cap was the whole cause.

---

## 4. Survey

Sources: **S11** Demyen and Buro, "Efficient Triangulation-Based Pathfinding", AAAI 2006 (TA* and TRA*), and Demyen's
MSc thesis of the same title (University of Alberta, 2007; **verify** whether it bounds TA*'s per-triangle revisits);
**P** Cui, Harabor and Grastien, "Compromise-free Pathfinding on a Navigation Mesh", IJCAI 2017 (Polyanya); **K10**
Kallmann, "Shortest Paths with Arbitrary Clearance from Navigation Meshes", SCA 2010; **K14** Kallmann, "Dynamic and
Robust Local Clearance Triangulations", ACM TOG 2014; **LW** Lozano-Pérez and Wesley, "An Algorithm for Planning
Collision-Free Paths among Polyhedral Obstacles", CACM 1979 (visibility graphs); **C85** Chew, "Planning the Shortest
Path for a Disc in O(n² log n) Time", SoCG 1985; **HNR** Hart, Nilsson and Raphael 1968 (A*'s admissibility and
pruning); **M84** Martins, "On a Multicriteria Shortest Path Problem", EJOR 1984 (Pareto label setting); **LP** Lee
and Preparata, "Euclidean Shortest Paths in the Presence of Rectilinear Barriers", Networks 1984 (the funnel).

| # | Candidate | Exact? | Deterministic | Cost (where) | Verdict |
|---|---|---|---|---|---|
| A | Raise `NAV_TA_STAR_TRIANGLE_VISITS` for every search | No (a larger cap) | yes | × 1.6 to × 9 on the path-search corpus (budget plan §4.1), on every search, throughput scenarios included | Rejected: the cost lands on every request to fix a few would-be fallbacks |
| B | A fixed larger cap for the retry only (32 or 64) | No | yes | Only on would-be fallbacks | Rejected as stated: the number would be read off the repro (8 and 16 fail, 32 works), which is test-set fitting. D-3 keeps its cost profile but derives the number from the cost bar |
| C | Uncapped retry under an expansion budget | Only within the budget | yes | Exponential in channels without the budget. With it, f-ordered search spends the budget on near-equal channels at the first states (S11 p. 946: small obstacles make "a large number of paths to each node") | Rejected: the budget is a new number, and in fans and lattices it covers less per expansion than a cap |
| D | S11's TA*(F): budget F × the work to the first path | No | yes | — | Rejected, as by the budget plan: F is S11's empirical constant, and the retry has no "first path" until one is legal |
| E | **Pareto labels (`g`, entry interval)** (M84 label setting; the interval idea is P's): at a state keep every label that no other label beats over the whole entry edge, instead of the first N | Exact only where the dominance is exact | yes | Can be larger than the cap, with no bound beyond the number of labels | Rejected **for this plan**. Our `g` is a lower bound (point funnel, clampable ends skipped), not a path's cost. Dominance between lower bounds is unsound: label A's smaller bound does not make A's disc pull shorter or legal, so it can drop the only legal channel just as the cap does, by another criterion. Legality is a property of the whole pull, not of the label. The budget plan measured the nearest sound-looking form, a cap per (state, funnel apex), as worse (19 to 70 routes longer). A derivable dominance needs exact path costs, which brings in F |
| F | **Polyanya** (P): nodes are (interval, root) pairs on the mesh, root-level pruning, optimal and complete for a **point** agent | Yes, for points | yes | Polynomial in practice | Rejected for this plan: for a disc it needs a configuration-space mesh (obstacles inflated by `r`), which is a new search and a new mesh per radius, not a fix of the retry. It is the right long-term direction for B-154 and is recorded there |
| G | Tangent visibility graph for the disc (LW, C85): Dijkstra over tangents between `r`-circles at obstacle vertices, each tangent checked with the segment predicate. This is what the test oracle (`tests/support/oracle.rs`) does in `f64` | Yes, and independent of the triangulation | yes, in fixed point | O(V²) predicate calls per call, and a proof of "no route" (class N, wedged starts) explores everything reachable. It also bypasses channels, so lane restriction, `turns` and `departed` would need a second emitter | Rejected: the cost lands exactly on the class-N calls that repeat while a unit is wedged, and the scope is a new subsystem |
| H | Local Clearance Triangulations (K10, K14): refine the mesh so the per-triangle width test is exact for any radius, so a channel that passes it always has a legal disc path | Removes most illegal pulls at the source | yes | A mesh-wide refinement: more triangles, every route and every mesh digest moves | Rejected: out of scope, and far larger than the defect |
| I | TRA*'s reduced abstraction (S11): search over degree-3 decision triangles joined by corridors, so a fan's degree-2 chain is one edge | No | yes | Rebuilds the search's graph | Rejected: it changes every search, and the lattices of unknown footprints are degree-3 throughout, so they gain nothing |
| J | Keep the discarded arrivals in a second heap and resume from it in `f` order when the first search ends uncertified | Exact if run to the end | yes | Exponential to the end, so it needs a budget (C's problem) | Rejected: it is C ordered differently |
| K | **Certified widening of the retry's cap** (this plan): a certificate from admissibility (HNR), and passes at caps 4, 8, 16, … while uncertified, up to a ceiling derived from the cost bar | Exact whenever certified, and says so when not | yes | Only on would-be fallbacks; worst case `(c_max/2 − 1)` × today's retry | **Chosen** (§5) |

**Why K.** It is the smallest change that answers the retry's own question, whether a channel with a legal pull exists
and which is shortest, with a proof when it can. It needs no new search, no new bound and no change to any route
that does not fall back today. Its exactness rests on a property the code already relies on: `f` is admissible for
every completion through a node (budget plan D-1, tested by `channel_bounds_never_exceed_a_legal_pull`). Unlike B, its
number comes from the throughput bar and is fixed before any acceptance run. Unlike C and J, its work grows with
the cap, a bound the module already states per pass (`3 × cap × T`), so the worst case is known in advance. E and F
are the principled answers for the normal search (B-154) and are recorded there, not dropped.

---

## 5. Design decisions

### D-1. The certificate

**Rule.** `ta_star` tracks `f_cut`, the least `f` (raw `SimScalar`) among the arrivals it discards at the cap. A pass
is **certified** when:
- (a) it returned a route admitted as the incumbent (legal, in a legal-only pass) whose length is at most `f_cut`; or
- (b) it discarded nothing (`f_cut` unset). Then the pass is the uncapped search, and when it returns no route, no
  channel's pull is admissible.

**Derivation.** Take any channel the pass did not complete because of the cap. It extends a discarded arrival `n`, so
its pull's length is at least `g(n) + h(n) = f(n) ≥ f_cut`:
- `g(n)` bounds the length of every pull of `n`'s channel to `n`'s entry edge (budget plan D-1);
- `h(n)` is the distance from that edge to the goal.

Channels cut by S11's termination have `f` at or above the incumbent. So when the incumbent is at most `f_cut`, no
channel the pass skipped is shorter, and the pass returned what the uncapped TA* returns under the same query: the
same length, possibly another channel on an exact tie.

The admissibility caveats of the budget plan apply unchanged:
- the bound may exceed an *illegal* pull, which is harmless here because an illegal pull is never an incumbent of a
  legal-only pass;
- the one-raw-unit pad of D-6 there, if ever added, keeps the bound admissible.

**Where it acts.** Only in the retry (D-2). The normal passes compute it too, at one comparison per discard, and
count uncertified passes in `MeshSearch::uncertified` (diagnostic, not hashed) for B-154's later plan. No route
depends on it there.

### D-2. Widening the retry

**Rule.** `legal_only_retry` runs the legal-only pass at cap `c = NAV_TA_STAR_TRIANGLE_VISITS` (4). While the pass is
uncertified and `c < NAV_TA_STAR_RETRY_VISITS_MAX`, it doubles `c` and runs again. It keeps the shortest legal route of
all passes; on equal lengths it keeps the earlier pass's route, so ties never move a route. It ends with:
- a legal route: returned, `fallback` false; counted in `MeshSearch::uncertified_retries` if the last pass was
  uncertified;
- no legal route and a certified pass: today's fallback (the first channel's midpoints, `self.portals` restored);
- no legal route at the ceiling: today's fallback, counted in `uncertified_retries`. This is the residual (c3).

**Properties.**
- **Monotone.** The first pass is today's retry, byte for byte. Every later pass can only replace its result with a
  strictly shorter legal route, or give a legal route where today's gave none. No request that is legal today before
  the retry is touched (the normal search is unchanged), so bucket K3 (§6) is empty by construction. The test still
  asserts it.
- **Bounded.** A pass at cap `c` expands at most `3 × c × T` nodes (the module's invariant, `T` the mesh's
  triangles; for lanes the per-word bound of group-routing D-5 multiplies it). The retry therefore expands at most
  `3 × T × (4 + 8 + … + c_max) < 6 × c_max × T`.
- **Pure.** Each pass calls `reset` and `begin_clampable`, and no state crosses passes except the kept best route and
  its portals. The answer is a function of the mesh and the request, as today.

### D-3. The ceiling `NAV_TA_STAR_RETRY_VISITS_MAX`, derived from the cost bar

**Rule.** Let `s` be the share of instructions the legal-only retry takes today in the throughput scenario where that
share is largest (`cargo bench -p sim_core --bench throughput`, each scenario alone, `perf stat -e instructions:u`).
WP0 measures it on `main` before any acceptance run. The budget plan measured 0.02 % on the showcase scenario at
`e58f1af1`.

In the worst case every retry runs to the ceiling, and its cost is about `(c/2 − 1)` times today's: the sum of the
pass caps over 4, and work grows with the cap at most linearly. The constraint is:

> `c_max` = the largest power of two, at least 8 and at most 128 (the `u8` visit counter), with `s × (c_max/2 − 1) ≤
> 1 %`.

The 1 % is half of the budget plan's per-scenario bar of 2 %, and keeps the tightest projected row, `showcase_canyon`
at 55.8 ticks/s (`DESIGN.md` §5), above the 54 ticks/s floor even in the worst case (55.8 × 0.99 = 55.2). With
`s = 0.02 %`, `c_max = 64`.

The value is computed from `s` and written into the constant's doc comment with the derivation before WP1's repro
test is run against it. If `s` turns out large enough that `c_max` comes out at 32 or less and the repro stays a
fallback, that is stop rule S-7: the design fails, and the plan is amended. The ceiling is never raised to make the
repro pass.

### D-4. What does not change

- The normal TA* pass, its second pass with reach checks, the pinned, fitted and zero-room re-pulls, the bound, S11's
  termination and `NAV_TA_STAR_TRIANGLE_VISITS` (4).
- `MeshSearch::fallbacks` counts the same fallbacks minus those the retry now makes legal.
- The fallback polyline itself (the first channel's midpoints).

### D-5. Determinism and state

- Fixed point only: `f` is the raw `SimScalar` already pushed on the heap. No float, no `HashMap` (C7, C9).
- `f_cut`, the pass cap and the counters are derived search state, not hashed. The checksum schema does not change
  (72 at planning; whatever is current at merge).
- `ta_star` is near the 100-line limit (`clippy::too_many_lines`). WP2 moves the goal-arrival block into its own
  function rather than suppress the lint.

### D-6. Scope kept

- B-154 (the cap in the normal search) stays open. Its row gains: "The same cap in the legal-only retry turned legal
  requests into fallbacks: B-286, fixed by plan `2026-12-03-tastar-legal-retry-cap` with a certificate (D-1) that a
  later dominance plan can reuse."
- Kept fallbacks (wedged starts, class N, diagonal exact pinches) are out of scope. Their midpoint polylines depend on
  the triangulation by construction (§3 (c2)).
- Making fallback polylines independent of the triangulation is out of scope and recorded in §12.

---

## 6. Acceptance properties (fixed before implementation)

| # | Property | Where | Gate |
|---|---|---|---|
| A-1 | **The repro is legal.** §2.2's request on the property's map with the corner structure returns a route with `fallback` false, every leg from the first fitting waypoint passing `segment_is_passable`, under the request's knowledge | new test `a_legal_channel_beyond_the_visit_cap_is_found`, `crates/sim_map/tests/navmesh_tests.rs`. The map's twelve structures and its knowledge mask are written out as constants dumped at WP0 from the property's generator, not re-drawn, so the test does not depend on `sim_core` | red on `main`, green from WP2 |
| A-2 | **The certificate is sound.** On seeded small maps (≤ 24 × 24, development seeds of the test's own RNG stream, partial knowledge on), every certified legal-only pass returns the same length (±1 raw unit) as an uncapped legal-only pass (test-only cap `u8::MAX` on maps small enough that it never binds, asserted) | unit test `a_certified_retry_equals_the_uncapped_retry`, `search.rs` | green from WP2 |
| A-3 | **Monotone, request by request.** On every corpus of §7.1, each request falls in one bucket: **K0** unchanged; **K1** fallback on `main` → legal; **K2** legal retry route on `main` → strictly shorter legal route; **K3** any other change (a normal-search route changed, a longer route, a new fallback, a changed error). **K3 must be empty** | the WP3 corpus compare (scratch scripts, figures in the evidence); a unit test `the_widening_retry_never_lengthens_a_route` over the A-2 maps | stop rule S-1 |
| A-4 | **The oracle gates hold.** `exact_fit_routes_agree_with_the_oracle`: worst ratio ≤ **1.0443**, its counts (293 routes, 153 of 159 zero-room within 1 %) no worse. `partial_knowledge_routes_agree_with_the_oracle`: 489 of 489 within 1 %, worst ≤ 1.0054. `mesh_route_lengths_are_within_one_percent_of_the_oracle`: ≥ 522 of 523, worst ≤ 1.0220. No route shorter than the oracle by more than 10⁻³ | `pathfinding_properties.rs`, release, `--nocapture`, before and after | stop rule S-3 |
| A-5 | **No new fallback, fewer or equal fallbacks.** In every corpus the fallback set after is a subset of the set before | §7.1 corpora | stop rule S-2 |
| A-6 | **Determinism across builds.** Every re-recorded pin is identical in native debug, native release, `wasm32-wasip1` release and debug (`wasmtime --dir=<real path of the worktree>`) | `validation_golden_tests.rs`, `determinism_tests.rs` | stop rule S-5 |
| A-7 | **Determinism across request and movement order.** (i) `sim_map`: a property that routes the A-2 requests and §2.2's request in three permuted orders through one `Pathfinder` and gets identical routes (extends `repeated_queries_do_not_depend_on_buffer_history` to requests that reach the retry). (ii) `sim_core`: on the route-check property's map with the corner structure, eight ground units of the catalog's smallest radius ordered towards §2.2's goal from wedged and open starts, run at movement-order rotations 0 to 3 for 200 ticks, give bit-identical checksums (`SimWorld::set_movement_order_rotation`, as `movement_order_rotation_is_bit_for_bit_identical_with_mixed_priorities`) | `pathfinding_properties.rs`; `crates/sim_core/tests/unified_crowd_horizon_tests.rs` (beside the existing rotation test) | stop rule S-5 |
| A-8 | **Throughput.** Every scenario within +1 % instructions of `main`, and each scenario's projected ticks/s (`DESIGN.md` §5 method) at least 54 | `perf stat`, under `flock ~/scratch/gate.lock` | stop rule S-4 |

---

## 7. Worlds expected to move, and how each move is classified

### 7.1 Route corpora (all measured request by request, `main` against the tree, one release binary each)

| Corpus | Prediction |
|---|---|
| `contour_route_checksum`'s 1,000 all-known contour requests | 9 fallbacks on `main` (**verify** at WP0). Some become K1, so **`CONTOUR_ROUTE_CHECKSUM` moves** |
| `PATH_GOLDEN`'s corpus (174 routed) | 3 wedged fallbacks on the budget plan's tree; **may move** (K1 only) |
| `CONTOUR_PATH_GOLDEN`'s corpus (258 routed) | 5 wedged fallbacks; **may move** (K1 only) |
| The route-check property's 541 routes (`locomotion.rs`) | the repro's map without the corner; K1 or K0. B-267's four pins: classified (§7.3) |
| The same property map with §2.2's corner structure | the repro becomes K1 |
| The partial-knowledge layout corpora (whole squares, whole contours, per-cell squares, per-cell contours; 150 layouts) and the stress search: the budget plan's D-8 corpora, rebuilt from its §3.1 if `~/scratch/tab/` is gone | fitting-start fallbacks 0, 1, 1 and 2 on the budget plan's tree (class N); K0 or K1 |
| The all-known corpora (150, 1,000 and 2,000 flush layouts) | 0 fallbacks; K0 throughout |
| The three oracle tests | K0 or better (A-4) |

Each changed request is logged with its bucket, its two lengths, the pass cap that certified it (or "uncertified at
`c_max`") and, for K1, whether `main`'s retry had found a legal route at a lower cap (never: K1 means `main`'s retry
found none).

### 7.2 Battles and replays (development seeds only)

Expected **byte-identical** unless a unit's route falls back on `main`. The budget plan's D-3 moved no battle, and the
battles' fallbacks are mostly wedged starts that the certificate proves hopeless (c2). Measured:
- `golden_replay` and `golden_replay_orders` (native debug and release; `wasm32-wasip1` release and debug), and
  `DEFAULT_SANDBOX_CHECKSUM`;
- the matchup matrix, all battles, on the **24 development seeds** (the 4 of record and the tool's first 20 non-record
  seeds, `--seeds 20`);
- battle 31 and battle 33 on the same 24 seeds (not the budget plan's 100 seeds, which would reach held-out matrix
  ranges);
- the showcase, both scenarios, the default seed and seeds 1 to 8, to tick 3,000;
- `movement_harness --aggregate`, all families and the mirror, development seeds 1 to 1,000;
- the throughput benchmark's scenarios (A-8).

**Never run:** HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, seeds 500,001–500,016, and every held-out set registered in
`docs/plans/` (`Gated`'s 300,001–301,000 and 9,100,001–9,101,000, the 45th–68th matrix seeds, HB, HD).

**Classification of a moved world.**
1. Find the first divergent tick and entity (the checksum checkpoints, then the per-entity diff).
2. Log every route request of that entity at that tick on both trees, and name the request whose route differs.
3. Its bucket must be K1 or K2. A K3 request is stop rule S-1.
4. A control build, the tree with widening off (a scratch flag, never committed: cap ceiling = 4), must reproduce
   `main`'s world byte for byte.
5. A moved battle outcome is then judged by §8 S-6.

### 7.3 Pins and tests

| Pin or test | Expected |
|---|---|
| `CONTOUR_ROUTE_CHECKSUM` (`determinism_tests.rs`) | moves; re-recorded with a proof header (K1 and K2 requests listed with both lengths; old value reproduced with widening off) |
| `PATH_GOLDEN`, `CONTOUR_PATH_GOLDEN` (`validation_golden_tests.rs`) | may move; the same header rule |
| `VALIDATION_GOLDEN`, `DECODE_GOLDEN`, `SHOWCASE_MESH_DIGEST`, `EXPECTED_CHECKSUM`, `test_cross_platform_determinism_checksum` | must not move (the mesh and the decode are untouched) |
| `a_fresh_route_passes_the_route_check_under_its_own_knowledge` (B-267's four pins) | if a pinned case becomes a legal route that the route check accepts, it leaves the refused list. The pin is restated test-only in WP3 with the trace, and B-267's row notes it. If the route check still refuses it, the pin stays. If a new refusal appears, it is S-1 |
| `golden_replay` / `golden_replay_orders` | expected unchanged; re-recorded only with a §7.2 trace |

---

## 8. Stop rules

A breach stops the WP. Nothing beyond it is committed; the trace names the request (or the first divergent tick,
entity and request) and the rule that changed it.

- **S-1.** A K3 request in any corpus, or a moved world whose first changed route is not K1 or K2.
- **S-2.** A new fallback anywhere (A-5).
- **S-3.** Any oracle figure of A-4 worse than its gate.
- **S-4.** Any throughput scenario above +1 % instructions, or below 54 ticks/s projected.
- **S-5.** Any difference across the four builds, across request orders or across movement-order rotations (A-6, A-7).
- **S-6.** **Battles.** A winner flip in the matrix, the showcase default seed or battle 33 that is not traced to a K1
  or K2 route. A traced flip is better movement (a legal route instead of a midpoint walk). It is restated as a minor
  deviation under charter §8 and the owner's 2026-11-24 rule, not stopped on, unless the trace shows a unit stalling or
  otherwise misbehaving. Give-ups at most base + 1 on the matrix and on every showcase seed.
- **S-7.** The repro (A-1) is still a fallback at the derived `c_max`. The design has failed. Stop, report the
  certificate's state at each cap, and amend: the next candidate is a sound dominance for the retry (§4 E with exact
  costs), not a larger ceiling.
- **S-8.** A-2 fails: a certified pass and the uncapped pass disagree. The admissibility the certificate rests on is
  broken, which would also be a bug in the budget plan's D-1. Stop and trace.
- **S-9.** A test changed for a reason other than its WP's rule is restated first, test-only, with the trace. No bound
  is loosened. `NAV_TA_STAR_TRIANGLE_VISITS` stays 4, and `CORNER_SAFETY_MARGIN` stays 0.05.

---

## 9. Work packages (commit order)

Branch `tastar-legal-retry` from `main`. Implementation agents hand back after `cargo gate quick` and the tests their
change needs; a verifier runs `cargo gate package` on the final tree (Q0061). Each WP appends to a new evidence file,
`docs/evidence/2026-12-03-tastar-legal-retry-cap.md`. The measurement patch (switches, per-request logs) lives in
`~/scratch/tlr/`, never on the branch. Sizes: S ≤ 1 day, M 2 to 3 days.

### WP0: records and base (S, docs and scratch only)

- `DESIGN.md` §4: B-286's row (provisional number; the next free at merge) and B-154's pointer, both as committed with
  this plan. Check that the number is still free on `main` and on the open branches (B-284 is reserved by
  `harvest-queue`).
- Base measurements on `main`, recorded in the evidence:
  1. `s`, the retry's instruction share per throughput scenario (a scratch counter around `legal_only_retry`), and
     `c_max` computed by D-3. **This value is recorded and committed before WP1 runs A-1.**
  2. The §7.1 corpora's per-request dumps with fallback flags; check that `main`'s 9 contour fallbacks are §3's nine.
  3. §3's classification (c1, c2 or c3) of the nine with a scratch widening build, and the 32.99-against-51.77
     question of §3. If it finds triangulation-dependent admissibility, register its row (next free number, open) and
     record it as out of scope.
  4. The knowledge mask and structures of the property's map, dumped for A-1's constants.
- **Gate:** docs only.

### WP1: failing tests first (S, tests only)

- A-1 `a_legal_channel_beyond_the_visit_cap_is_found` (`navmesh_tests.rs`): red on `main`, `#[ignore = "B-286, WP2"]`
  until WP2.
- A-2 `a_certified_retry_equals_the_uncapped_retry` and A-3 `the_widening_retry_never_lengthens_a_route` (unit tests,
  `search.rs`): written against a test-only entry point that WP2 adds. They land with WP2, and their seeds and maps
  are fixed here in the evidence.
- A-7 (i) in `pathfinding_properties.rs` (green on `main`; it guards WP2); A-7 (ii) in
  `unified_crowd_horizon_tests.rs` (green on `main`).
- **Gate:** `quick`.

### WP2: D-1 to D-3 (M, `sim_map`)

- `search.rs`:
  - `ta_star` takes the pass cap and returns the route, the expansions and `f_cut`. The goal-arrival block moves into
    its own function (100-line limit).
  - The `visits` and `lanes.visit` calls take the pass cap.
  - `legal_only_retry` widens (D-2).
  - `NAV_TA_STAR_RETRY_VISITS_MAX`, with D-3's derivation and WP0's figure in its doc comment.
  - `MeshSearch::uncertified` and `MeshSearch::uncertified_retries`, `pub` counters beside `fallbacks`, with `///`
    docs.
  - The module doc's Invariants: the certificate, the retry's bound (`< 6 × c_max × T`), and "no route is ever
    missed" restated as "no channel is ever missed; a channel with a legal pull is missed only by an uncertified
    retry, which is counted".
- `pathfinding.rs`: expose the two counters as `fallbacks` is exposed (**verify** the accessor's name at
  `MeshSearch::fallbacks`' use).
- Un-ignore A-1; land A-2 and A-3.
- **Measure (scratch, recorded):** A-1's route (length, points, certifying cap); A-3 over every §7.1 corpus; A-4.
- **Gate:** `quick`; `package` by the verifier.

### WP3: worlds, pins and throughput (S to M, tests and records)

- §7.2's battles and replays with §7.2's classification; S-6 applied.
- Pins re-recorded with proof headers, identical on the four builds (A-6). B-267's pins restated if §7.3 says so.
- A-8 throughput (three runs per scenario, `perf stat`, base and tree interleaved, under the gate lock); a wall-clock
  run only at load below 8.
- **Gate:** `quick`; `package` by the verifier.

### WP4: bookkeeping (S, docs)

- `DESIGN.md` §4: B-286 **fixed** with figures (fallbacks made legal per corpus, the uncertified residual, cost); B-154
  pointer; B-267 note if WP3 restated a pin; §5 throughput line if any figure moved.
- `docs/plans/README.md`: this plan's row to `Done` (or `Partly done` naming the residual).
- B-250: one line in the diagonal-cliff plan (an amendment after `b250-amend4` merges, so it does not conflict) saying
  WP4b's A4.4 precondition is met, with this plan's merge commit.
- **Gate:** docs only.

---

## 10. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_map/src/navmesh/search.rs` | WP1 (unit tests), WP2 | the certificate, widening, ceiling, counters, invariants |
| `crates/sim_map/src/pathfinding.rs` | WP2 | counter accessors only |
| `crates/sim_map/tests/navmesh_tests.rs` | WP1 | A-1 |
| `crates/sim_map/tests/pathfinding_properties.rs` | WP1 | A-7 (i); A-4 read, not loosened |
| `crates/sim_map/tests/validation_golden_tests.rs`, `crates/sim_map/tests/determinism_tests.rs` | WP3 | re-recorded pins with headers |
| `crates/sim_core/tests/unified_crowd_horizon_tests.rs` | WP1 | A-7 (ii) |
| `crates/sim_core/src/movement/locomotion.rs` (tests module only) | WP3 | B-267 pin restated, only if §7.3 says so |
| `crates/sim_core/tests/golden_replay*` fixtures | WP3 | only with a §7.2 trace |
| `DESIGN.md`, `docs/plans/README.md`, `docs/evidence/2026-12-03-tastar-legal-retry-cap.md` | WP0, WP4 | records |

No new test target, so `crates/gate/suites.ron` is unchanged. No other crate is touched: the change is inside
`sim_map`, and `sim_core` gains tests only.

---

## 11. Determinism, checksum and throughput

- **Determinism.** The retry's passes are pure functions of the mesh and the request (D-2, D-5). The four builds and
  the rotation test guard them (A-6, A-7). `wasm32-unknown-unknown` builds are unaffected (no dependency change).
- **Checksum.** No new state; the schema does not move. Route waypoints are hashed through units' routes, so a K1 or
  K2 route in a battle moves that battle's checksums, traced by §7.2.
- **Throughput.** Prediction: normal searches unchanged; the retry's added cost is at most `s × (c_max/2 − 1)`,
  1 % or less by D-3's construction. In practice it is far less, because most retries certify at 4 (c2) or find their
  route at 8 to 32. The bar is A-8.

---

## 12. Out of scope and decisions recorded (Q0002)

- The cap in the normal search (B-154), and a sound dominance or Polyanya-style search for it (§4 E, F): left to
  B-154's later plan. This plan's certificate is reusable there.
- Kept fallbacks with no legal channel (wedged starts, class N, diagonal exact pinches). Making their midpoint
  polylines independent of the triangulation is recorded as a possible later row, not registered, since no movement
  defect has been traced to their length.
- Triangulation-dependent admissibility (the width test, the wedged-start rule, the reach checks), registered as its
  own row only if WP0's §3 check finds it.
- B-267 beyond the pin restatement of §7.3.
- The pointer in `docs/plans/2026-12-02-diagonal-cliff-walkability.md`: not added with this plan. Branch
  `b250-amend4` appends Amendment 4 at that file's end, so an appended line here would conflict. WP4 adds it after
  that branch merges.

---

## 13. Risks

| Risk | Mitigation |
|---|---|
| `s` is larger on today's `main` (Horizon changed the scenarios), so `c_max` comes out at 32 or less and A-1 fails | S-7: the design is amended, never the ceiling |
| Battles hit many uncertified retries (units wedged under partial knowledge), so the worst case is reached often | A-8 measures it; D-3's construction covers the worst case; `uncertified_retries` is reported per scenario |
| The certificate's admissibility fails through rounding | A-2 catches it (S-8); the budget plan's D-6 one-raw-unit pad is the derived remedy |
| Lane-restricted retries multiply the bound by the word count | The bound is stated with the factor (D-2); a lane retry that reaches `c_max` is counted like any other |
| The 32.99-against-51.77 gap is admissibility, not the cap | §3's check at WP0; a separate row; A-1 only asks for a legal route |
| B-250's corpora show (c3) residuals | Reported by request. B-250 A4.4 asks only for the repro (§2.2's request on its tree); a (c3) request on B-250's tree is B-250's S-10 to judge with this row's figures |

---

## Amendment 3 (planning agent for the orchestrator, 2026-12-04): the defect is the radius funnel's refinement at a wedged start, not the visit cap

**Status.** Stage 1 amendment under charter §6, written on branch `tastar-a3` from `main` at `ded1c612` (checksum
schema 76). It supersedes Amendments 1 and 2, which exist only on branches (A3.1), and replaces §5's design. §2.2's
reproduction, §3's classification of the ±30 swings, §4's survey and §7's corpora stand as records. The diagnosis is
scratch material in `~/scratch/pull-diag/` (read only): `prototype-instrumented.diff` (the prototype, with trace
switches), `zz_pull_diag.rs` (A-1's driver and the wedged-wall sweep), `batch*.sh`, `out*/`, `corner.log`,
`trace1.log`. **Its figures were measured on a base before B-250's bevels merged** (the pins it reports are not
`main`'s at `ded1c612`), so every figure below is a planning figure, re-measured on `main` at WP-B0 and WP-B2.

### A3.1 Amendments 1 and 2: not adopted

| Amendment | What it decided | Where | Why it is not adopted |
|---|---|---|---|
| **1** (orchestrator, 2026-12-03) | The legal-only retry widens its cap (4, 8, …, 128) only until a pass finds a legal route, within `NAV_TA_STAR_RETRY_EXPANSIONS` = 261 expansions per request, derived from 5 ms of a 25 ticks/s tick | branch `tastar-cap`, head `65cdc261` (`b014b88b`, `86e19ac4`); worktree `~/scratch/tastar-wt` | It failed: A-1 stayed red, since every K1 request needs widening passes of thousands of expansions (the branch's evidence §12) |
| **2** (planning agent, 2026-12-03) | The widening becomes a background job sliced over ticks (5 ms for all jobs, deterministic work units, a 250-tick deadline); immediate answers stay `main`'s; an owner question on what a unit does meanwhile | branch `tastar-amend2`, head `0b313cce`; worktree `~/scratch/tastar-amend2-wt` | Its premise is gone. It treated the refused arrivals as channels whose pulls are illegal and paid for searching past them. The diagnosis (A3.2) shows the pulls are wrong: the legal channel is the first channel, and its pull is refused because the refinement does not converge. Its question file was never filed on `main`. The number it used, Q0175, belongs to `main`'s burrowed-tumor question and is not reused |

Both amendments rest on WP0 to WP4 of `tastar-cap` (`2cefbbc3` to `3ad25726`), which built D-1 to D-3. Their fate:

| Item on `tastar-cap` | Fate | Reason |
|---|---|---|
| D-1's certificate (`Pass`, `f_cut`, `certified`, `MeshSearch::uncertified`, `Pathfinder::mesh_uncertified_passes`) | **Not kept** | As built finding 1: case (a) never fires, so the certificate is nearly vacuous. B-154's later plan can rebuild it from the branch if it wants it |
| D-2's widening loop, `NAV_TA_STAR_RETRY_VISITS_MAX`, `uncertified_retries`, the private `route`'s ceiling parameter, `MeshSearch::arrive` | **Not kept** | `main`'s single legal-only pass at cap 4 stays as it is (D-4 of §5 holds for the whole search) |
| A-2 `a_certified_retry_equals_the_uncapped_retry`, A-3 `the_widening_retry_never_lengthens_a_route` | **Not kept** | They test the code that is not kept |
| A-7 (i) `widened_retries_do_not_depend_on_request_order`, A-7 (ii) the rotation world | **Not kept** | The retry is unchanged, and the funnel change is a pure function of its inputs. A-7 (ii)'s units never reached the retry (As built 5). A3.4's A3-9 guards determinism instead |
| WP3's restatement of B-267's pins to an empty list (`5c2ac6f3`) | **Not kept** | Superseded by A3.5 |
| `crates/sim_map/tests/support/retry_map.rs` (A-1's map and request, as constants) | **Ported** at WP-B1, with its module doc restated (A3.4 A3-1) | Still valid: the property's map and the B-286 request, independent of `sim_core` |
| The A-1 test `a_legal_channel_beyond_the_visit_cap_is_found` and its helper `route_legally` | **Ported and restated** at WP-B1 as A3-1 | The assertion (a legal, non-fallback route) is still the right one. The name and doc change, because the cap was not the cause |
| `docs/evidence/2026-12-03-tastar-legal-retry-cap.md` as at `0b313cce` (§1 to §13) | **Ported as a record** at WP-B0, under a note that Amendments 1 and 2 were not adopted and that its "Q0175" is the branch's unfiled question. Amendment 3's measurements append from §14 | §1 (`s` = 0 in every throughput scenario), §2 (the corpora on `main`, request by request), §3 (the nine contour fallbacks are (c2)) and §13 (the profile, and the wrap beside the start that this amendment explains) remain true records |
| WP4's `DESIGN.md` texts and the diagonal-cliff note (`3ad25726`) | **Not kept**; rewritten at WP-B4 | They describe the widening |

Neither branch is merged. Both stay as they are, for reference, until WP-B4 merges. Then the orchestrator may delete
them and their worktrees (charter §7).

### A3.2 The diagnosis

**Mechanism** (`corner.log`, `trace1.log`; A-1's corner map; start S = (41.388, 11.598), r 0.7327, ρ = r +
margin = 0.7827; S is wedged).
1. The point funnel's first turns are S → V49 (41, 12.25) Left → …. The refinement inserts V47 (41, 12), whose circle
   contains S (|S − V47| = 0.559 < ρ).
2. **The degenerate tangent.** `tangent_between` (`funnel.rs`, `fn tangent_between`) from a point (σ = 0) to a circle
   that contains it has `L = 0`. Its direction is then the point's own tangent about the centre, and that part is
   right. But its `to` is `b + normal · ρσ_b`, the **radial projection** of S onto the circle. D-A3's emission
   (`depart_from_inside`) never walks that leg. It leaves along the direction to `P₁ = S + T · sqrt(ρ² − d²)`, where
   the tangent line meets the circle.
3. **The phantom violation.** `deepest_violation` tests the radial leg S → (41.54, 11.44). That leg comes within ρ of
   V32 (41, 11), an obstacle vertex in the middle of the straight wall that wedges S. S itself lies inside V32's
   circle (0.713 < ρ). V32 is inserted after S.
4. **The oscillation.** `turns_with_side` finds that the route does not turn round V32 on its side, and drops it.
   The next round inserts it again. `refine` runs to its bound, `4 · (items + outside) + 8` rounds. On A-1, 34 of the
   36 legal-only pulls hit the bound, at about 200 rounds each.
5. **The outcome is the stop state.** Whichever anchor list the bound cuts off is emitted. On most channels it wraps
   V32 by about 200° (the branch's evidence §13: 815 of the 1,145 refused arrivals fail within 2 units of S, on the
   loop round (41.05, 10.95)). On the corner map no channel within the cap stops in a legal state, so the request
   falls back. The cap was never the cause: the first channel is legal once its pull converges.

So §13's 8.6 M instructions per pull is inflated by the oscillation, and so is Amendment 1's 136 k "per expansion".

**What else the diagnosis found.** The 32.99 channel of the bare map is the same channel (§3's undetermined
32.99-against-48.06 question). The same oscillation explains B-267's one wedged pin. The ±30 swings of §3 are
unaffected: they are (c2) fallbacks with no legal channel.

### A3.3 Design: two corrections to the funnel, with no new constant

Both corrections change `crates/sim_map/src/navmesh/funnel.rs` (and one helper in `navmesh/mod.rs`) and nothing else.
The search, the retries, the visit cap (4), the margin (`CORNER_SAFETY_MARGIN` 0.05) and every constant stay as they
are.

#### D-3.1 (F1): the tangent from a point inside a circle ends where the point's tangent line meets the circle

**Rule.** In `tangent_between((a, sa), (b, sb), ρ)`, when `sa == 0`, `sb != 0` and `|d|² < k²` (`d = b − a`,
`k = ρ (sb − sa)`, so `|d| < ρ` strictly: the point lies strictly inside the circle), the tangent keeps its
`direction` and `from = a`, and sets:

> `to = a + direction · sqrt(ρ² − |d|²)`

(`SimScalar::sqrt`; when the radicand's root fails, `to` is `main`'s value, as the prototype does). Every other case
is unchanged: two circles, point to point, a point on or outside the circle, and **the circle-to-point end** (a goal
or point inside the circle it leaves). `main`'s radial `to` is kept there. Applying F1 at that end as well (prototype
switch `PD_F1BOTH`) regressed `free_vertices_beside_a_wall_stay_points` (`out5/funnel_f1both.log`). D-A3 defines a
departure and no arrival, so an arrival rule is out of scope (A3.7).

**Where it acts.** On every caller of `tangent` whose first anchor has σ = 0 (the start, an `Anchor::Pass`, or a free
vertex) and whose second is a circle containing it:
- the refinement's leg (`deepest_violation` and the `obstacle_vertices_near` flood along it);
- `emit_waypoints`' `enter` point, where D-A3's departure does not apply (a start more than a half turn behind the
  leave point; a σ = 0 anchor after the first);
- `emit_zero_room`'s `n_in` and its `enter` point.

`turns_with_side` reads only `direction`, which is unchanged.

**Invariants** (added to the module doc's D-A3 bullet):
- For a σ = 0 anchor strictly inside the circle it turns round, the tangent's `to` lies on the line through the
  anchor perpendicular to the radius, and on the circle up to `SimScalar::sqrt`'s rounding.
- At the start it is D-A3's `P₁` up to rounding. **The leg the refinement tests is the leg the emission walks.**
- The leg never comes nearer the circle's centre than the anchor: its distance from the centre grows from `|d|` to ρ.

#### D-3.2 (F2): a wedged start's first leg is not refined against a straight wall it already stands in

**Rule.** In `deepest_violation`, candidate `v` (centre `p`, after the existing `rounded` and `free` skips) is skipped
when **all** of these hold:
1. **The start is wedged:** `!start_fits`, the request's `Query::start_fits` (the disc of radius `r` does not fit at
   S, `segment_clear(S, S, r)` false);
2. **The leg is the first leg:** `j == 0`, and `anchors[0]` is `Anchor::Point(S)`, the start;
3. **S lies strictly inside v's circle:** `|S − p|² < ρ²`;
4. **The leg's nearest point to `p` is not under v's arc:** with `N` the clamped projection of `p` onto
   `[leg.from, leg.to]`, `NavMesh::arc_covers_point(v, N, open)` is false.

The skip sits before the `approached_at_an_end` test. It applies to channel and outside candidates alike, in every
emission and strategy.

**Derivation** (plan `2026-11-19-funnel-fallbacks` D-2.2; B-255's rule, plan `2026-11-19-partial-knowledge-funnel`
Amendment 2).
- Where N is not under v's arc, v is not N's nearest point of v's blocking edges. The clearance boundary there is a
  blocking edge's straight offset line, not v's circle. v's circle is no wall of the map at N (B-255's phantom
  corner, at the start instead of at a free vertex).
- S already stands inside that band (condition 3 and 1). The search's legality check (`is_legal`, pathfinding D-3)
  holds legs from a wedged start to the unit's centre until the first waypoint where the disc fits. So the segment
  predicate, not the refinement, is the judge of this leg, as D-2.2 already rules for approaches at an end.
- A vertex whose arc does cover N is a true corner of the clearance, and is still refined against.

**Why each condition, and none more.**
- *(1)* A fitting start inside ρ of a wall vertex is still at least `r` from the wall. Its margin is the refinement's
  to keep. The prototype without the gate (`out4/props_fix.log`) regressed `free_vertices_beside_a_wall_stay_points`
  (symmetries 0 and 4 at r 1.0 fell back): it dropped the margin from fitting starts.
- *(2)* D-A3's departure is the first leg only. Later legs of a wedged route are out of scope (A3.7).
- *(3)* and *(4)* are B-255's test, exact.

**`start_fits` reaches the pull through `Obstacles`.** `Obstacles` (the request context the refinement already reads:
`access`, `segment`, `scratch`) gains `pub start_fits: bool`, with a `///` doc: "whether the disc of the request's
radius fits at the start (`Query::start_fits`); `false` enables D-3.2's skip on the first leg".
- Every construction in `search.rs` passes `query.start_fits`: the TA* arrival pull, `pinned_retry`, `fitted_retry`,
  `zero_room_retry` and the audit helpers in its tests.
- The funnel's own unit tests pass `true`, so their pulls are unchanged.
- The flag is not a global (the prototype's atomics are scratch only), and it is not part of the hashed state.

**`NavMesh::arc_covers_point(o, p: SimVec2, open)`.** This is `arc_covers` for a point that is not on the lattice.
- `p − o` makes a strictly obtuse angle with every blocking edge at `o`. It is exact: the dot product is taken on raw
  Q32.32 values in `i128` (a vertex's lattice coordinates converted exactly), with no tolerance.
- The fan walk is shared with `arc_covers` through one private helper that takes the sign test as a closure. The walk
  is not duplicated.
- A unit test checks that the two agree on every lattice point of a seeded mesh.
- The prototype used a `SimScalar` dot product. If the exact form changes any figure of A3.4 against the prototype,
  that request is traced and listed, not tuned.

#### D-3.3 The convergence guard in `refine`: not added; the oscillation is made visible and registered

**Decision.** No general guard is added to `refine` in this amendment. Finding (b), a similar oscillation at a
clamped `Anchor::Pass` near (37, 25), is registered as its own row (A3.5).

**Why.**
- *A guard decides a stop state, and the stop state decides the route.* A3.2 item 5 shows this. A cycle detector that
  ends the loop early, or a rule that bars re-inserting a dropped vertex, would emit a different anchor list on every
  oscillating pull. Its effect on routes has not been measured, and it is not derived from the geometry of any one
  cause.
- *A guard would have hidden this defect.* The oscillation is the symptom that led to F1 and F2. Each cause should be
  removed where it arises. A guard would make the routes of an unknown cause depend on where it cuts.
- *The bound is a termination proof, not a convergence rule.* It stays as it is.

**What is added instead (diagnostic, not hashed).**
- `FunnelScratch` counts the pulls whose `refine` ends at the bound (`bound_hits`), and records the most rounds any
  pull used (`max_rounds`).
- `MeshSearch` accumulates them, and `Pathfinder::mesh_refine_bound_hits()` exposes the count, as
  `mesh_funnel_fallbacks()` exposes `fallbacks`.
- A3-2 and A3-10 read them. The (b) row gets its census from them.

**A candidate rule for that row's own plan** (recorded, not built). A repeated anchor list, the same list as two
rounds earlier, is an exact cycle test with no constant. What the funnel should emit on a detected cycle is the
question that row's plan must answer.

### A3.4 Acceptance properties (fixed before implementation)

Base: `main` at the commit WP-B0 records (`ded1c612` or later). Tree: the branch's final tree after merging `main`.
**Buckets**, request by request:
- **K0:** unchanged.
- **K1:** a fallback on `main` becomes legal.
- **K2:** a legal route on both that changes, is not longer, and is in the fix's reach.
- **K4:** a legal route on both that changes, is longer, and is in reach. Each one is listed and traced. It is
  admitted only if `main`'s route for it ended a pull at `refine`'s bound, or has a wedged leg deeper than its start.
- **K3:** anything else. A changed route out of reach, a new fallback, a changed error, or an untraced K4.

**In reach** means that, on `main` or on the tree, a pull of the request met F1's condition, met F2's condition, or hit
`refine`'s bound (scratch counters). The prototype's planning figures are given for orientation only; none of them is
a gate.

| # | Property | Where | Gate |
|---|---|---|---|
| A3-1 | **A-1 legal under today's rule.** On `retry_map`'s map with the corner structure, and on the bare map (on `main` the bare map carries B-250's bevel at (48, 0), so it is R3's request; WP-B0 confirms both, **verify**, and that the corner structure still places beside the bevel), §2.2's request returns `fallback` false. Every leg from the first waypoint where the disc fits passes `segment_is_passable` under the request's knowledge, and the wedged legs pass it for the centre. `main`'s single cap-4 retry, no widening. Planning: 13 points, 32.948 (corner); 10 points, 32.852 (bare, before the bevels) | `navmesh_tests.rs`, `a_wedged_start_beside_a_wall_pulls_its_legal_channel` (A-1 restated) | red on `main`; S-B1 |
| A3-2 | **`refine` converges on A-1's channels.** Routing A3-1's two requests leaves `Pathfinder::mesh_refine_bound_hits()` unchanged: no pull of any stage (TA*, its second pass, pinned, fitted, zero-room, legal-only retry) ends at the bound. Planning: 34 of 36 legal-only pulls hit it on the prototype's base | same file, `a_wedged_start_pull_converges_below_its_round_bound` | red on `main`; S-B1 |
| A3-3 | **Wedged-wall sweep.** The sweep of `zz_pull_diag.rs`, committed: a 24 × 24 map with three chamfered boxes, all known; starts 0.05 to 0.7 inside each face's clearance band of the 3 × 3 box, 9 along each face; six goals; r 0.7327; 1,080 routes. No fallback, and no leg from the start up to the first waypoint where the disc fits has less clearance than the start. Clearance is found by `SimScalar` bisection of the radius in 24 halvings, and "less" means by more than r · 2⁻²⁴. Also: no pull hits `refine`'s bound (recorded on `main` at WP-B1; asserted on the tree) | `pathfinding_properties.rs`, `wedged_starts_beside_a_wall_never_go_deeper` | green on `main` (guard; planning: 0 and 0 there too); S-B2 |
| A3-4 | **Corpora, request by request, K3 empty.** Every corpus of §7.1, the property's 541 routes with and without the corner structure, and A3-3's sweep. Each request is logged with bucket, lengths, point counts, fallback flags, `start_fits`, and whether F1, F2 or the bound acted on either tree. Planning (contour corpus): the same 9 fallbacks (§3's (c2)), and 2 wedged-start routes shorter | scratch dumps as the branch's evidence §2 (the prototype's `PD_DUMP` line format), figures in the evidence | S-B3 |
| A3-5 | **Oracle gates unchanged.** `exact_fit_routes_agree_with_the_oracle` worst 1.0443, 293 routes, 153 of 159; `partial_knowledge_routes_agree_with_the_oracle` 489 of 489, worst 1.0054; `mesh_route_lengths_are_within_one_percent_of_the_oracle` 522 of 523, worst 1.0220, 0 fallbacks. The per-cell oracle test, not a gate, is reported (planning: 457 routes, 1.0169, fallback (8, 2) as on `main`) | `pathfinding_properties.rs`, release, `--nocapture`, base and tree | S-B4 |
| A3-6 | **Funnel properties unchanged.** `free_vertices_beside_a_wall_stay_points` fails exactly `B258_CASES`, as on `main`. Every other funnel test is green. New unit tests in `funnel.rs`: F1's `to` is on the circle and on the anchor's tangent line, and at the start equals D-A3's `P₁` within 2⁻²⁰. F1 leaves every non-degenerate tangent bit-identical. F2 skips only under its four conditions (one case per condition false). `arc_covers_point` agrees with `arc_covers` on lattice points | `funnel_tests.rs`, `funnel.rs` tests, `navmesh/mod.rs` tests | S-B5 |
| A3-7 | **Golden replays and the sandbox byte-identical or traced.** `golden_replay`, `golden_replay_orders`, `DEFAULT_SANDBOX_CHECKSUM`. A move is traced by §7.2's method (first divergent tick, entity and request), and the request must be K1, K2 or an admitted K4 | `crates/sim_core/tests/` | S-B6 |
| A3-8 | **Measured worlds byte-identical or traced.** Development seeds only: the matrix on the 24 development seeds; battles 31 and 33 on the same seeds; both showcases, the default seed and seeds 1 to 8, to tick 3,000; `movement_harness --aggregate`, every family and the mirror, seeds 1 to 1,000. Same trace rule. A traced winner flip is judged by §8 S-6 (the owner's 2026-11-24 rule) | scratch runs, figures in the evidence | S-B6 |
| A3-9 | **Determinism.** Every re-recorded pin is identical on native debug and release and on `wasm32-wasip1` debug and release. `movement_order_rotation_is_bit_for_bit_identical_with_mixed_priorities` is green | `validation_golden_tests.rs`, `determinism_tests.rs`, the four builds | S-B7 |
| A3-10 | **No new oscillation.** In every corpus of A3-4, no request has a pull at `refine`'s bound on the tree unless it had one on `main`. The total of bound hits per corpus is reported before and after | scratch, from the counter | S-B8 |
| A3-11 | **Throughput.** Every scenario of `cargo bench -p sim_core --bench throughput` is within +1 % of `main`'s instructions (`perf stat -e instructions:u`, three runs each, interleaved, under `flock ~/scratch/gate.lock`), and projects at least 54 ticks/s (`DESIGN.md` §5's method). Recorded, not gated: the exact instructions per goal-arrival pull on A-1 (callgrind), base and tree, which restates the branch's §13 figure of 8.6 M | evidence | S-B9 |
| A3-12 | **Suites.** `cargo gate quick` per WP and `cargo gate package` on the final tree, which runs the whole `sim_core` suite on the final variant (not yet measured). Exception: the persisted proptest case of B-288 (A3.5), if WP-B0 finds it red on `main`. It must then fail identically on base and tree (same request, same fallback), and it is reported by name, not fixed or skipped here | gate | S-B10 |

### A3.5 Pins and records

**Pins** (re-recorded only at WP-B3, each with a proof header listing every changed request with its bucket and its
two lengths, and the old value reproduced on `main`; the cornered and failure counts must be unchanged):

| Pin | Expected | Planning |
|---|---|---|
| `CONTOUR_ROUTE_CHECKSUM` | moves | moved on the prototype's base; same 9 fallbacks |
| `PATH_GOLDEN` | moves | moved; 166 cornered, 200 failures unchanged |
| `CONTOUR_PATH_GOLDEN` | moves | moved; 255 cornered, 142 failures unchanged |
| `VALIDATION_GOLDEN`, `DECODE_GOLDEN`, `SHOWCASE_MESH_DIGEST`, `EXPECTED_CHECKSUM`, mesh digests | must not move (mesh untouched) | unchanged |
| golden replays, sandbox | A3-7 | not measured |

**`known_refused_routes()`** (`crates/sim_core/src/movement/locomotion.rs`, tests module):
- **R3's B-286 entry** (raw start `(177_760_017_545, 49_812_353_398)`, the fifth entry, added by B-250 under the
  diagonal-cliff plan's Amendment 5) is removed when the request is legal and the route check accepts it. That is
  A3-1's bare case on `main`'s mesh, and it is expected. If it is still refused, that is S-B1.
- **B-267's fourth pin** (raw start `(32_671_990_361, 121_935_450_270)`, ≈ (7.607, 28.390) → (9.020, 1.721), the one
  that starts wedged) became legal on the prototype (29.87) and the route check accepted it. If it does so on the
  tree, it is removed. The test's doc and the array's length are restated test-only (`[_; 3]`), and B-267's row notes
  that its wedged case was B-286's funnel defect. B-267 stays open for its other three.
- Any other change to the list (a pin that stays refused but changes, or a new refused route) is S-B3.

**New rows in `DESIGN.md` §4** (numbers provisional: the next free on `main` and the open branches at commit time.
B-287 is taken by branch `effect-slice-flake`, so B-288 and B-289 at planning):
- **B-288** (finding (a); open). `funnel_paths_are_legal_and_no_shorter_than_a_straight_line` fails on its persisted
  proptest case on `main`: a fallback from a **fitting** start under partial knowledge, (8.5, 14.5) → (6.5, 3.5),
  r 1.0 (`out3/props_base.log`, `out4/props_base.log`). F1 and F2 do not touch it, since its start fits. WP-B0 checks
  it on `main` at the base commit. If it is red there, the orchestrator is told at once (charter §4.3: fix forward or
  revert within an hour). Its fix is not this plan's.
- **B-289** (finding (b); open). `refine` oscillates to its round bound at a clamped `Anchor::Pass` near (37, 25) (A-1's
  map, the first channel's shrunk pull; `trace1.log`). The cause is not traced. A3.3 says why no general guard is
  added and gives the candidate rule. WP-B2's census (A3-10) gives the row its count. If WP-B2 finds that F1 or F2
  removes it, the row is registered as fixed with the trace, not left open.

**B-286's row.** On WP-B0: still open, now "plan Amendment 3: the radius funnel's degenerate tangent at a wedged start
(F1, F2)", with the diagnosis in one sentence. On WP-B4: fixed, with A3.4's figures. **B-154** gains a pointer only:
"B-286 was not the cap: plan `2026-12-03-tastar-legal-retry-cap` Amendment 3". The certificate is not claimed.

### A3.6 Work packages and stop rules

Implementation branch `tastar-pull` from `main` after this amendment merges, and its own worktree with
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/tastar-pull`. Implementation agents hand back after `cargo gate quick`
and the tests their change needs; a verifier runs `cargo gate package` on the final tree (Q0061). Measurement patches
(the prototype's switches and `PD_DUMP`) stay in `~/scratch/tastar-pull/`, never on the branch. Measurements run one at
a time under `flock ~/scratch/gate.lock`.

- **WP-B0: base and records (S; docs and scratch).**
  - Port the evidence file (A3.1).
  - On `main` at the base commit:
    - run the prototype's base variant (`PD_NOF1=1 PD_NOF2=1`, rebased onto `main`) for A3-1's two requests;
    - take the census of `refine`'s bound hits per corpus;
    - dump every A3-4 corpus request by request;
    - check B-288's case.
  - Record F1 and F2 exactly as A3.3 states them in the evidence **before** WP-B2 runs any corpus.
  - Commit the B-286, B-288 and B-289 rows (A3.5).
  - Gate: docs only.
- **WP-B1: the counter and the failing tests (S; `sim_map`).**
  - `bound_hits`, `max_rounds`, `Pathfinder::mesh_refine_bound_hits()`. These are diagnostic: no route changes, and
    every pin is unchanged.
  - `retry_map.rs` ported.
  - A3-1 and A3-2 (`#[ignore = "B-286, WP-B2"]`).
  - A3-3 (green).
  - F1's and F2's unit tests, ignored until WP-B2.
  - Gate: `quick`.
- **WP-B2: F1, F2, `arc_covers_point`, `Obstacles::start_fits` (M; `sim_map`).**
  - A3.3 as written, with the module-doc invariants (F1's three, F2's rule and derivation, the counter) and `///` docs.
  - Un-ignore the tests.
  - Measure A3-4, A3-5, A3-6 and A3-10 (scratch; evidence).
  - Gate: `quick`; `package` by the verifier.
- **WP-B3: pins, worlds, throughput (S to M; tests and records).**
  - A3.5's pins and `known_refused_routes()`.
  - A3-7, A3-8, A3-9, A3-11.
  - Gate: `quick`; `package` by the verifier.
- **WP-B4: bookkeeping (S; docs).**
  - `DESIGN.md` §4: B-286 fixed; B-154 pointer; B-267 note; B-289's census.
  - §5 throughput, if a figure moved.
  - `docs/plans/README.md`: this plan's row `Done`, with Amendment 3.
  - One line in `2026-12-02-diagonal-cliff-walkability.md` (an amendment at its end): R3's pin is removed, with the
    commit.
  - Gate: docs only.

**Stop rules.** A breach stops the WP. Nothing beyond it is committed, and the trace names the request (or the first
divergent tick, entity and request) and the rule that changed it. §8's S-1 to S-9 are replaced by these:
- **S-B1.** A3-1 or A3-2 fails on the tree: A-1 or R3 is not legal, or a pull hits the bound. Report the anchors of
  the pull's last rounds.
- **S-B2.** A3-3 fails: a fallback, or a wedged leg deeper than its start.
- **S-B3.** A K3 request in any corpus, an untraced K4, or a change to `known_refused_routes()` other than A3.5's two.
- **S-B4.** An oracle figure of A3-5 worse than its gate.
- **S-B5.** A3-6 fails. `B258_CASES` changes, or F1 changes a non-degenerate tangent.
- **S-B6.** A moved world whose first divergent route is not K1, K2 or an admitted K4. A traced flip is judged by §8
  S-6, not stopped on.
- **S-B7.** Any difference across the four builds or the rotations.
- **S-B8.** A new bound hit (A3-10).
- **S-B9.** Throughput above +1 % instructions in any scenario, or below 54 ticks/s projected.
- **S-B10.** Any gate target red other than B-288's case as A3-12 describes.

**No test-set fitting** (the owner's 2026-11-20 rule):
- F1 and F2 carry no number. Their conditions are fixed by A3.3 and committed at WP-B0 before WP-B2 measures any
  corpus.
- After that, a failing acceptance never changes them in place. It is a stop, and a new amendment must derive any
  change from the geometry, not from a corpus.
- The two variant choices already made (F1 at the point end only, F2 gated on `start_fits`) were each forced by a
  regression of a constructed property. A3.3 gives the principle behind each, and both regressions stay guarded
  (A3-6).

**Held-out sets are never run:** HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, seeds 500,001 to 500,016, and every held-out set
of §7.2's list.

### A3.7 Out of scope (Q0002)

- **An arrival rule** for a goal (or a circle-to-point end) inside a circle: F1 at that end regressed a property
  (D-3.1), and D-A3 has no arrival. Recorded, not registered, since no movement defect is traced to it.
- **Later wedged legs.** F2 acts on the first leg only. A wedged route whose second leg still lies inside a wall's band
  is judged by the segment predicate as today.
- **A general convergence rule for `refine`:** B-289's own plan (D-3.3).
- **B-288**, the fitting-start fallback of the persisted proptest case.
- **The visit cap** in the normal search (B-154) and in the retry. If a cap-driven fallback with a legal channel is
  ever found after this fix, it is a new row with its own trace. Amendments 1 and 2 remain the surveyed options.
- **B-267's other three pins.**
