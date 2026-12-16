# Plan: the radius funnel's refinement closes its cycles (B-289; B-286)

**Status.** Done (built on branch `refine-cycles`, 2026-12-16; see the As built). Stage 1 plan under charter §6, at full plan level: it moves four `sim_map` route pins and the
route-check property's pin list. A design agent for the orchestrator wrote it on branch `nav-fixes-plan` from
`origin/main` `1274885e` (checksum schema 94).

**Bugs.**
- B-289 (open): `refine` can oscillate to its round bound and emit whatever anchor list the bound cuts off.
- B-286 (open): its second cause is B-289; this plan closes it if P-1 holds.
- B-267: one of its four pins is expected to become legal. The row stays open for the other three.

**Inputs.**
- Plan [`2026-12-03-tastar-legal-retry-cap`](2026-12-03-tastar-legal-retry-cap.md) Amendment 3, on `main`.
- That plan's Amendments 4 and 5 and their As built sections, on branches `tastar-a4`, `tastar-a5`, `tastar-c` and
  `tastar-d` (head `7932c6c8`). They are cited by section and are not merged.
- Plan [`2026-12-14-partial-knowledge-navigation`](2026-12-14-partial-knowledge-navigation.md) §14, which put
  B-289 out of its scope.
- `~/scratch/tastar-d/` (`sd3_trace_11953.log`, `wp-d1-uncommitted.diff`).
- This plan's probe, `~/scratch/nav-fixes-plan/` (`probe.diff`, sha256 `46f820f9ba2247f3…`; `b289/corpora.sh`,
  `b289/census.py`, `b289/m0/` to `b289/m4/`).

## 1. Summary

`refine` (`crates/sim_map/src/navmesh/funnel.rs`) is a deterministic map on a finite set of anchor lists. When the
channel has no taut string, because an end lies inside a candidate's circle or the channel has a pinch narrower than
2ρ, the map has no reachable fixed point. Its trajectory then cycles. Today the round bound cuts the cycle at a phase
set by the channel's item count, and that list is emitted.

On `main` this happens to 4,699 of 117,034 pulls in this plan's corpora (§2.1). Every one of them is a cycle of
period 2 or 4, and each costs about 200 wasted rounds. Plan `2026-12-03`'s Amendment 5 designed the fix and its WP-D1
built it:
- **cycle closure (C):** detect the cycle exactly; keep its well-turned list with the shortest emitted route; bar
  that list's insertion; continue.

WP-D1 stopped on S-D3 for one reason. The bound counted the rounds of every closure, so a pull with many closures
was cut in a new epoch, and the bound again chose the list. This plan keeps C as Amendment 5 states it and changes
one thing:
- **the bound applies per epoch:** the round count restarts at each closure (D-2). Termination then needs no new
  constant. There are finitely many bars and each epoch is bounded, so the pull ends (Theorem T).

On `main`'s code the probe of exactly this rule gives:
- no pull at the bound in any corpus;
- refinement rounds down by 69 % (581,416 to 179,481);
- A-1 legal on both maps (11 points, 32.987);
- golden replays unchanged;
- four `sim_map` route pins moved, and two of the route-check property's five refused routes now accepted (B-286's
  pin and B-267's first).

## 2. Diagnosis on `main` `1274885e`

### 2.1 Census (probe mode 0: passive cycle detection, behaviour unchanged)

The probe's `refine` keeps every list of the pull and records the first repeat's period, the bound hit and the
rounds. The tests' outcomes are `main`'s, and the golden and contour digests pass. The corpora are those of plan
`2026-12-03` A3-4, driven by its scratch drivers. The route-check property, in `sim_core`, is read separately in §2.3.

| Corpus | Pulls | At the bound | Cycling | Periods |
|---|---|---|---|---|
| A-1 (`retry_map`, bare and corner) | 110 | 110 | 110 | 2: 110 |
| wedged-wall sweep | 1,837 | 1,376 | 1,376 | 2: 1,367, 4: 9 |
| `contour_route_checksum` | 687 | 60 | 60 | 2: 60 |
| `PATH_GOLDEN` corpus | 464 | 35 | 35 | 2: 35 |
| `CONTOUR_PATH_GOLDEN` corpus | 806 | 87 | 87 | 2: 87 |
| oracle: mesh / exact fit / partial / per cell | 601 / 1,082 / 733 / 658 | 0 / 64 / 0 / 5 | same | 2 |
| layouts 0–3, 0 all known | 14,368 | 455 | 455 | 2: 440, 4: 15 |
| stress | 37,820 | 742 | 742 | 2: 739, 4: 3 |
| all known 150 / 1,000 / 2,000 flush | 57,868 | 1,765 | 1,765 | 2: 1,737, 4: 28 |
| **Total** | **117,034** | **4,699** | **4,699** | **2: 4,644, 4: 55** |

**Every pull at the bound is a cycle, and no cycle ends below the bound.** No pull reaches the bound on a transient.
The bound's derivation in `refine`'s doc ("each candidate may be inserted and dropped a bounded number of times") is
false for exactly these pulls. Without the bound they never end, and with it the stop state is `(bound − μ) mod λ`.

### 2.2 Why `refine` cycles (restated from plan `2026-12-03` A4.2 and A5.2; still `main`'s code)

`refine` is unchanged since those traces. One round, `R`, on list `A` does the first of these that applies:
1. drop an implied clamped point;
2. drop the first anchor that turns against its side;
3. insert the deepest candidate of the first violated leg;
4. otherwise, converge.

`R` is a pure function of `A`, and the reachable lists are finite, so every trajectory is eventually periodic. A
fixed point is a taut string over the candidate discs. None is reachable when, for a candidate that is not exempt,
either of these holds:
- **(E1)** an end lies inside its circle (a wedged start: A-1's V30; the corner pocket of plan `2026-12-03` S-D3);
- **(E2)** two candidates on opposite sides are closer than 2ρ (B-289's families at (37, 25)).

Each list then fails a test:
- without the circle, a leg violates it;
- with it, a degenerate tangent turns the circle against its side.

So the pull alternates.

### 2.3 What C changes, and why WP-D1 stopped

C is Amendment 5's D-5.1: closure at a repeated well-turned list, selection, an exact-list bar, and continuation.
Its Theorem C1 shows that a pull which converges on `main` is bit-identical under C. Only cycling pulls change.

WP-D1 built C and stopped on S-D3. That was all-known 2,000 flush request #11953, (8.5, 56.5) → (11.5, 44.5) with r
0.875, from a corner pocket where the start lies inside the circles of the wall vertices of both walls. Its pull
closes one cycle per wall vertex and list (`sd3_trace_11953.log`: 11 closures in 52 rounds). The bound counted those
rounds and cut the pull in a new epoch. The probe reproduces this. Variants on `main`'s code, all with C
(selection by the inscribed emission at the pull's ρ; see §4 D-1 for the built key):

| Probe mode | Bound | Pulls at bound | Closures | Rounds, all corpora | Longest pull / epoch |
|---|---|---|---|---|---|
| 0 (`main`) | `4 (items + outside) + 8`, whole pull | 4,699 | — | 581,416 | 396 |
| 1 (WP-D1) | same, closures counted | **14** (all known 2,000 flush) | 7,780 | 180,326 | 254 |
| 2 | closed cycle's rounds refunded | **1** | 7,592 | 179,600 | 334 |
| 3 | none | 0 | 7,559 | 179,481 | 459 (121 closures) |
| **4 (this plan, D-2)** | **same formula, per epoch** | **0** | 7,559 | 179,481 | **epoch: 16** |

- Mode 4's outputs are bit-identical with mode 3's on every corpus compared: A-1, the sweep, all-known 2,000 flush,
  stress, the three route digests and layout 3. So the per-epoch bound never binds; it only caps cost.
- Mode 1's residual hits are S-D3's family. Mode 2 still cuts one such pull, because refunding only the cycle's own
  rounds leaves the transient rounds between closures counted against the whole pull.

Outcomes under mode 4, against `main`:

| Outcome | `main` | Mode 4 |
|---|---|---|
| A-1 (bare, corner) | 58-point fallback, 63.697 | 11 points, 32.987, legal |
| fallbacks, all known 2,000 flush | 11 | 5 |
| exact fit within 1 % | 148 of 154 | 149 of 154 |
| other oracle figures | — | identical |
| wedged-wall sweep | no fallback, no deepening | same |
| `golden_replay_tests` (6) | — | green, unchanged |
| `sim_core` movement unit tests (216) | — | green except the route-check property, whose refused list loses (44.4866, 22.4956) → (17.4828, 35.9049) (B-267's first pin) and (41.3880, 11.5978) → (35.4715, 41.4276) (B-286); the other three stay refused |
| `sim_map` tests | — | red only: `contour_route_checksum`, `find_path_with_vision_matches_the_recorded_corpus_digest`, `find_path_with_vision_on_contours_matches_the_recorded_corpus_digest`, `wall_off_tests::a_channel_with_room_for_the_margin_keeps_its_route` |

## 3. Survey

- **Cycle detection** on a deterministic map:
  - Floyd's and Brent's algorithms find a cycle in O(μ + λ) with O(1) memory. They do not give the cycle's members
    in one pass, and the selection needs them.
  - A history of the epoch's well-turned lists (Lemma 2 of Amendment 5) gives the members directly. The lists are
    short (a few dozen anchors) and the epochs shorter (16 rounds at most in §2.3), so the history is chosen.
- **The termination alternatives** are Amendment 5's A5.3. A monotone potential is rejected because it changes
  converging pulls. F2 with G1 is rejected because it cannot reach fitting starts and covers only the period-2 shape.
  Sticky drops are rejected because they bar legitimate re-insertions. Nothing found since changes those verdicts.
- **The bound's role** in classical refinement loops (the string-pulling of Mononen; Kallmann's funnel) is a guard
  against non-termination, not a part of the answer. D-2 returns it to that role.

## 4. Design decisions

### D-1. Cycle closure (C), as Amendment 5 D-5.1 states it

This is restated so this plan stands alone; Amendment 5's text and proofs (C1, C2, C4, Lemmas 1, 2 and S) govern
where they agree. Steps 1 and 2 of a round are `main`'s. Step 3, on a well-turned list `A` (no implied clamped
point, no wrong turn), becomes:
- **(C-a) Closure.** If `A` equals, anchor for anchor, a list in the epoch's history `H`, the lists from that entry
  to the last are the cycle's well-turned lists. From them, `A*` is chosen by the key below. The list becomes `A*`,
  and the bar `(A*, v*)` is added, where `v*` is the vertex `A*`'s entry inserted. `H` is emptied, which starts a new
  epoch.
- **(C-b) Insertion.** Otherwise legs are scanned in order, and each leg's candidates deepest first, with ties to
  the earlier candidate as on `main`. The first candidate not barred at `A` is chosen. `(A, v)` is appended to `H`,
  and `v` is inserted.
- **(C-c) Convergence.** If no unbarred violation is left, `A` is returned.

The key is lexicographic, and every part of it is a function of the list alone:
1. the emitted length of the list's route under **the pull's own emission**: `Emission::Inscribed { dip }` or
   `Emission::ZeroRoom { radius }`, exactly as `radius_funnel` emits it;
2. the anchor count;
3. the canonical anchor order: `Point` < `Pass` < `Vertex`; points by raw `(x, y)` then side; vertices by index then
   side; `Left` < `Right`.

Every comparison is in Q32.32. A bar applies only where the whole list equals its own. Bars and `H` last one pull.

The emission must reach `refine`, so `string_pull` and `refine` take it. This is the one interface change.
`radius_funnel` already has it, and the other callers pass theirs. The probe used the inscribed emission for every
pull. So the zero-room pulls' selections can differ from §2.3's, and P-3 classifies every change whatever its source.

### D-2. The round bound applies per epoch

The bound keeps `main`'s formula, `4 (items + outside) + 8`. It counts the rounds since the pull began or since its
last closure; (C-a) resets the count. At the bound the current list is emitted and counted in `bound_hits`, as on
`main`.

> **Theorem T (termination without a new constant).** `refine` under D-1 and D-2 ends.
> *Proof.* Every closure adds a bar `(A*, v*)` that was not present: `A*`'s entry inserted `v*`, so it was unbarred
> at `A*`. Bars are pairs from the finite set of reachable lists and the finite candidate pool, so a pull makes
> finitely many closures. Between closures an epoch lasts at most the bound's rounds. ∎

**Why per epoch, and not refunds or no bound.**
- *Mode 1* is WP-D1's stop. The bound chose a list again, in exactly the pulls C exists to fix.
- *Mode 2* still lets the transients between closures, which are not cycles, sum against one budget.
- *Mode 3* (no bound) is correct by Theorem T, but leaves no cost cap on an epoch.

D-2 is the only form in which the bound is what its doc says it is: a cap on a run of rounds with no repeated state.
Within an epoch the derivation "each candidate is inserted and dropped a bounded number of times" holds for a
trajectory with no repeat, and the census shows the bound is never reached there.

**Cost.** Closures are bounded by Theorem T but not by a small polynomial in general. The worst pull measured is 121
closures in 459 rounds, against `main`'s 344 for the same corpus. The total falls by 69 %. P-7 is the gate.

### D-3. Diagnostics (not hashed)

- `FunnelScratch` counts `bound_hits`, `closures` and the longest epoch.
- `MeshSearch` sums them.
- `Pathfinder::mesh_refine_bound_hits()` and `Pathfinder::mesh_refine_closures()` expose them, as
  `mesh_funnel_fallbacks()` does.
- None enters `SimWorld` or a checksum.

### D-4. Storage

- `H` is one flat arena of anchors with per-entry offsets, the inserted vertex and the entry round.
- The bars are a second arena of the same shape.
- The emission used by the selection writes into a reused waypoint buffer.
- All of them live in `FunnelScratch` and are cleared per pull, so steady state allocates nothing.
- The compare-first layout (entry length, then anchors) carries a `// PERFORMANCE RATIONALE:` block (charter §2.3).

### D-5. Docs

- `refine`'s doc and the module doc state the round function, the fixed points, E1 and E2, C, D-2 and Theorem T.
- The false bound derivation is removed.

## 5. Acceptance properties (fixed before implementation)

**Base:** `main` at WP0's commit. **Tree:** the branch's final tree after merging `main`. The probe's figures are
planning figures, not gates.

**Buckets, request by request:**
- **K0:** unchanged.
- **K1:** a fallback becomes legal.
- **K2:** changed and not longer.
- **K4:** changed and longer. Admitted only if a pull of that request cycled on the base; listed and traced.
- **K3:** anything else, or any change in a request with no cycling pull on the base (against Theorem C1).

| # | Property | Where | Stop |
|---|---|---|---|
| P-1 | A-1 (`retry_map`, bare and corner) gives a legal, non-fallback route, and its legs pass `segment_is_passable` as A3-1 states. Planning: 11 points, 32.987 on both | `navmesh_tests.rs`, `a_wedged_start_beside_a_wall_pulls_its_legal_channel` | S-1 |
| P-2 | **No pull at the bound** in any corpus of §2.1: `mesh_refine_bound_hits()` stays 0 per test. Planning: 0 | the oracle tests read the counter; the census in scratch | S-2 |
| P-3 | **Theorem C1 request by request:** every changed request had a cycling pull on the base, and K3 is empty. Planning: changed routes only in the digests of §2.3 | scratch dumps (`probe.diff` mode 0 against the tree's counters), figures in the plan's As built | S-3 |
| P-4 | Oracle gates no worse than the base: exact fit worst 1.0443 and at least 148 of 154; mesh 564 of 565, 1.0220, 0 fallbacks; partial knowledge 489 of 489, 1.0064 | `pathfinding_properties.rs`, release | S-4 |
| P-5 | **Unit tests in `funnel.rs`:** (a) the period-2 case gives G1's outcome (Corollary C2); (b) Lemma S on the sweep pair of plan `2026-12-03`'s evidence §17.3 (branch `tastar-c`), (13.20, 10.80) → (20.5, 20.5), converges on `[S, G]`; (c) entering a constructed cycle at each of its lists selects the same `A*`; (d) S-D3's corner pocket (8.5, 56.5) → (11.5, 44.5), r 0.875, on a map with that pocket alone converges below the per-epoch bound; (e) a converging channel's pull is bit-identical with the closure machinery present | `funnel.rs` tests | S-5 |
| P-6 | **Route-check property:** `known_refused_routes()` loses exactly B-286's pin and B-267's first pin and keeps the other three, restated `[_; 3]`. Any other change is S-6 | `sim_core` `locomotion.rs` tests | S-6 |
| P-7 | **Throughput:** every scenario of `cargo bench -p sim_core --bench throughput` within +1 % of the base's instructions (`perf stat -e instructions:u`, three interleaved runs each, under `flock ~/scratch/gate.lock`), and projecting at least 54 ticks/s | evidence in the As built | S-7 |
| P-8 | **Worlds:** `golden_replay_tests`, `DEFAULT_SANDBOX_CHECKSUM`, the matrix on the 24 development seeds, both showcases (default seed and seeds 1–8, to tick 3,000), and `movement_harness --aggregate` (seeds 1–1,000) byte-identical, or traced to a K1, K2 or admitted K4 request (first divergent tick, entity, request). A traced winner flip is restated with its trace (Q0190 (a)). Planning: golden replays unchanged | scratch runs | S-8 |
| P-9 | **Determinism:** every re-recorded pin is identical on native debug and release and on `wasm32-wasip1` debug and release | the four builds | S-9 |
| P-10 | **Suites:** `cargo gate quick` per WP; `cargo gate package` by the verifier on the final tree | gate | S-10 |

## 6. Pins (re-recorded once, at WP3)

Each pin gets a proof header that lists every changed request with its bucket and both lengths, and the old value
reproduced on the base.

| Pin | File | Expected |
|---|---|---|
| `CONTOUR_ROUTE_CHECKSUM` | `crates/sim_map/tests/determinism_tests.rs` | moves |
| `PATH_GOLDEN` | `crates/sim_map/tests/validation_golden_tests.rs` | moves |
| `CONTOUR_PATH_GOLDEN` | same | moves |
| `ROUTES_WITH_ROOM_FOR_THE_MARGIN` | `crates/sim_map/tests/wall_off_tests.rs` | moves (WP-D1 saw it move and did not classify it; P-3 does) |
| `known_refused_routes()` | `crates/sim_core/src/movement/locomotion.rs` | `[_; 5]` → `[_; 3]` (P-6) |
| mesh digests, `VALIDATION_GOLDEN`, `DECODE_GOLDEN`, `SHOWCASE_MESH_DIGEST`, `EXPECTED_CHECKSUM`, golden replays | — | must not move (mesh untouched; replays unchanged in planning) |

## 7. Stop rules

A breach stops the WP. Nothing beyond it is committed, and the trace names the request and rule. C and D-2 are fixed
by this plan. A failing property never changes them in place (owner rule Q0162): a successor amendment must derive
any change.

- **S-1** P-1 fails. **S-2** a pull at the bound. **S-3** a K3 request or an untraced K4. **S-4** an oracle figure
  worse than the base.
- **S-5** a P-5 unit test fails. **S-6** a route-check change other than P-6's two. **S-7** throughput above +1 % or
  below 54 ticks/s.
- **S-8** a moved world not traced to K1, K2 or an admitted K4. **S-9** a difference across the four builds.
- **S-10** any other gate target red.

If S-2 or S-7 fires, the fallback is **not** a different bound. The WP stops, and the orchestrator decides from the
trace.

## 8. Work packages (branch `refine-cycles`, from `main` after this plan merges)

Build with `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/refine-cycles`; scratch goes in
`~/scratch/refine-cycles/`. The measurement patches (`probe.diff`'s census and dumps) stay in scratch.

- **WP0 (S; docs and scratch).**
  - Rerun §2.1's census on the base and record it in the As built.
  - Dump every corpus request by request (base).
  - Commit the `DESIGN.md` rows' pointer to this plan.
- **WP1 (S; `sim_map`).**
  - D-3's counters.
  - P-1, P-2 and P-5, each `#[ignore = "B-289, WP2"]` where red on the base.
  - No route changes.
  - Gate: `quick`.
- **WP2 (M; `sim_map`).**
  - D-1, D-2, D-4, D-5, and the emission passed to `refine`.
  - Un-ignore the tests.
  - Measure P-2, P-3 and P-4.
  - Gate: `quick`.
- **WP3 (S to M; tests and records).**
  - §6's pins in one re-record.
  - P-6, P-7, P-8, P-9.
  - Gate: `quick`; `package` by the verifier.
- **WP4 (S; docs).**
  - `DESIGN.md` §4: B-289 and B-286 fixed, with figures; B-267 restated to its three pins.
  - §5 throughput, if a figure moved.
  - `docs/plans/README.md`: this row `Done`, and plan `2026-12-03-tastar-legal-retry-cap`'s row `Superseded` by
    this plan for B-286 and B-289.

## 9. File ownership

| File | WPs |
|---|---|
| `crates/sim_map/src/navmesh/funnel.rs` | WP1, WP2 |
| `crates/sim_map/src/navmesh/search.rs` (counter sums, emission argument) | WP1, WP2 |
| `crates/sim_map/src/pathfinding.rs` (the two accessors) | WP1 |
| `crates/sim_map/tests/navmesh_tests.rs`, `pathfinding_properties.rs` | WP1 |
| `crates/sim_map/tests/determinism_tests.rs`, `validation_golden_tests.rs`, `wall_off_tests.rs` | WP3 |
| `crates/sim_core/src/movement/locomotion.rs` (tests module only) | WP3 |
| `DESIGN.md`, `docs/plans/README.md`, this plan | WP0, WP4 |

## 10. Determinism, checksum and throughput

- Every new comparison is on raw Q32.32 values or anchor indices. There is no float, no hash map, and no state
  outside the pull's scratch.
- The checksum format does not change, so there is **no schema step**.
- Routes move only in pulls that cycle on `main`. Worlds are measured by P-8.
- Throughput is gated by P-7. Planning predicts a fall, since 69 % fewer refinement rounds are run.

## 11. Out of scope and decisions recorded (charter §8)

- **F1′ and F2** (plan `2026-12-03` Amendments 3 and 4), which remove E1 at a wedged start where it arises, are not
  built. C ends those pulls on their shortest well-turned list (S-D3's pocket included), and nothing measured needs
  more. They remain drafted in `~/scratch/tastar-d/edits/`.
- **B-267's other three pins** are out of scope; they stay refused on the probe.
- **The visit cap** (B-154) is out of scope. B-286's cap cause is moot once its request routes legally at cap 4.
- **TA* reaching pinch channels narrower than 2r** (A4.2, E2) is out of scope. Their pulls now end on a well-turned
  list and are still refused by the segment predicate.
- **No owner question.** This is a defect fix inside the funnel's own objective.

**Numbers.** No schema step, bug number or question is taken. B-289 and B-286 close at WP4. Stop rules S-1 to S-10
and properties P-1 to P-10 are local to this plan.

## As built (branch `refine-cycles`)

### WP0 — census and dumps on the base

**Base:** `nav-fixes-plan` `f5fe4d3d` merged with `origin/main` `7ee0f855` (commit `c2ca1b83`); `sim_map`'s sources
are `main` `1274885e`'s. The census reran §2.1 with the plan's probe (`probe.diff` mode 0; the B-376 probe file left
out) and a per-request dump of every mesh route (`find_route` and `find_route_in_lane`: request, outcome, fallback and
zero-room flags, point count, raw length, waypoint digest, and the cycling and bound-hit pulls of that request). The
scripts and dumps are in `~/scratch/refine-cycles/` (`tools/`, `base/`). One corpus is added to §2.1's:
`wall_off_tests::a_channel_with_room_for_the_margin_keeps_its_route`, the pin `ROUTES_WITH_ROOM_FOR_THE_MARGIN`, so
P-3 classifies all four moved `sim_map` pins.

| Corpus | Pulls | At the bound | Cycling | Periods |
|---|---|---|---|---|
| §2.1's corpora | 117,034 | 4,699 | 4,699 | 2: 4,644, 4: 55 |
| `wall_off_tests` pin corpus | 46 | 18 | 18 | 2: 18 |
| **Total** | **117,080** | **4,717** | **4,717** | **2: 4,662, 4: 55** |

§2.1 reproduces exactly, corpus by corpus, as do the base outcomes of §2.3 (A-1: 58-point fallback, 63.697; all
known 2,000 flush: 11 fallbacks; exact fit 148 of 154, worst 1.0443; mesh 564 of 565, 1.0220; partial knowledge 489
of 489, 1.0064). The dumps hold 124,551 requests.

### WP1 — counters and failing properties

D-3's counters are `FunnelScratch::{bound_hits, closures, longest_epoch}`, summed by `MeshSearch::refine_bound_hits`,
`refine_closures` and `refine_longest_epoch`, and exposed as `Pathfinder::mesh_refine_bound_hits` and
`mesh_refine_closures`. On the base they read 110 bound hits for A-1's two requests, 64 for the exact-fit oracle and
5 for the per-cell oracle, as the census does. P-1 and P-2 (A-1's two tests in `navmesh_tests.rs`, and the bound-hit
assertion added to the four oracle tests) were committed with the red ones ignored. **Recorded decision:** P-5's unit
tests read WP2's closure machinery (the history, the bars and a test-only log of closed cycles), so they could not
compile on the base and land with WP2 instead of ignored at WP1.

### WP2 — cycle closure with the bound per epoch

Built as D-1 to D-5 state. Details recorded here:
- **Bars and `H` hold vertex indices,** `v*` as a mesh vertex, as the probe did; a candidate's side follows from the
  list and the leg, so the index names it.
- **`H` stores no entry round** (D-4 names one): no rule reads it, since the period is not a key.
- **The emission reaches `refine`** through `string_pull`; `radius_funnel` and the selection emit through one helper
  (`emit`), so key 1 is exactly the length the pull would return. The inscribed emission writes into a reused point
  buffer and a reused tangent buffer (`emit_waypoints_into`); the zero-room emission takes the same buffers.
- **Tie-break:** the canonical order (key 3) replaces the probe's earliest-entry tie-break.

Measured on the WP2 tree (scratch, `~/scratch/refine-cycles/tree/`, the same drivers and dumps as WP0):

| Figure | Base | WP2 tree |
|---|---|---|
| Pulls at the bound, §2.1's corpora (P-2) | 4,699 | **0** (and 0 of 84 in the wall-off pin's corpus) |
| Closures | — | 7,556 in 3,668 pulls (and 40 in the wall-off corpus) |
| Refinement rounds, §2.1's corpora | 581,416 | 179,435 (−69.1 %) |
| Longest pull / longest epoch | 396 / — | 459 / **16** |
| A-1, bare and corner (P-1) | 58-point fallback, 63.697 | 11 points, 32.987, legal |
| Fallbacks: all known 2,000 flush; layouts 1, 2, 3 | 11; 1, 2, 2 | 5; 1, 1, 1 |
| Exact fit within 1 % (P-4) | 148 of 154, worst 1.0443 | 149 of 154, worst 1.0443 |
| Mesh; partial knowledge; per cell (P-4) | 564 of 565, 1.0220, 0 fallbacks; 489 of 489, 1.0064; 457, 1.0169 | identical |
| Wedged-wall sweep | 1,080 routes, no fallback, no deepening | same |

**P-3, request by request** (`buckets.py`, 124,551 requests): K0 124,144; K1 10; K2 229; K4 168; **K3 0**. Every
changed request had a cycling pull on the base. The K1 requests are A-1's two, six of all known 2,000 flush
(51.11 → 32.20 twice, 107.50 → 41.32, 79.96 → 37.86, 98.47 → 37.86, 38.79 → 17.03), and one each of layouts 2 and 3
(32.80 → 16.55, 61.68 → 46.56). The 168 K4 requests are admitted (each cycled on the base) and listed with both
lengths in `~/scratch/refine-cycles/tree/buckets-full.txt`. Their median growth is 0.028; 56 of them leave a zero-room
route for one that keeps the corner margin. The largest are layout 3's request 279 (14.748 → 16.142) and layout 2's
request 2280 (16.375 → 17.527, a zero-room route before). Their traces (scratch, `trace_lay3_279_*.txt`,
`trace_lay2_2280_*.txt`):
- **Layout 3, 279** (layout 17, (23.5, 52.5) → (10.5, 56.5), r 0.875): the start lies in a corner pocket, inside the
  circles of (23, 52.5), (23, 53) and (24, 52). On the base both full-margin pulls end at the bound; the first is cut on
  `[S, (23, 52.5) Right, G]`, whose emission departs round that one vertex (14.748). On the tree the first pull closes
  three cycles and converges on `[S, (23, 53) Right, (24, 52) Left, (23, 52.5) Right, G]`, which rounds the pocket's
  three vertices before it leaves (16.142). The bar of the first closure sends the continuation to the next candidate,
  so the pull ends on a longer list than the bound happened to cut. The route is legal; its first legs wind about
  0.3 inside the pocket.
- **Layout 2, 2280** (layout 142, (21.5, 50.5) → (15.5, 39.5), r 0.875): on the base every full-margin pull ends at
  the bound and the request falls to the zero-room retry (16.375, no margin). On the tree the pulls converge and the
  first legal one keeps the corner margin, `[S, (22, 50) Right, (21, 51) Left, (20, 51) Left, (18, 47) Right, G]`
  (17.527).

`sim_map`'s suite in release is red only on the four pins §6 names (`contour_route_checksum`, both
`find_path_with_vision…_corpus_digest` tests, `a_channel_with_room_for_the_margin_keeps_its_route`).

### WP3 — pins, route check, determinism

- **Pins (§6), one re-record** (`55274998`), each with a proof header that lists every changed request with its
  bucket and both lengths; the base reproduces every old value (WP0's runs):

| Pin | Before | After | Changed requests |
|---|---|---|---|
| `CONTOUR_ROUTE_CHECKSUM` | `0x189b_ff04_8cea_09b9` | `0x3a86_838e_d98c_13e1` | 3 of 1,000: K2 52.934 → 47.353, K2 30.005 → 23.795, K4 32.651 → 32.652 |
| `PATH_GOLDEN` | `0xa22d_2028_ed1d_1295` | `0x7678_7e44_6220_27d3` | 2: K2 fallback 64.794 → fallback 58.004, K4 83.277 → 83.350 |
| `CONTOUR_PATH_GOLDEN` | `0x826e_4103_790a_1b71` | `0x98d1_54df_1d88_673d` | 3: K4 57.881 → 57.960, K4 zero-room 70.212 → 70.260 with the margin, K2 zero-room 52.071 → 51.445 with the margin |
| `ROUTES_WITH_ROOM_FOR_THE_MARGIN` | `0xfeff_042e_30b7_7389` | `0xa908_57a9_893e_2229` | 10 of 42: 2 K2 (21.412 → 21.410), 8 K4 (+0.010 to +0.051) |

  Cornered paths and failures of both golden corpora are unchanged (166 and 200; 255 and 142).
- **P-6:** `known_refused_routes()` is `[_; 3]`; it lost exactly B-267's first pin and B-286's. The route-check property
  and `sim_core`'s movement unit tests are green in release (200 passed, 1 ignored as on the base).
- **P-9:** the four re-recorded `sim_map` pins and the route-check property pass on native debug and release and on
  `wasm32-wasip1` debug and release (wasmtime).
- **P-8, first part:** `golden_replay_tests` (6) and `sim_fixtures`'s `fixture_tests` (`DEFAULT_SANDBOX_CHECKSUM`)
  are green on the tree, unchanged.
- **P-7 and P-8's runs** ran on 2026-12-16 (`~/scratch/refine-cycles/p78/`: `run.sh`, `showcase.sh`, `out/`), base
  `c2ca1b83` against tree `55274998` (whose crates are the final tree's, bar the one test pin below), release binaries,
  each heavy command alone under the gate lock.
- **P-7 holds.** `perf stat -e instructions:u`, median of three interleaved runs per scenario, one scenario per bench
  binary:

| # | Scenario | Base | Tree | Change |
|---:|---|---:|---:|---:|
| 0 | 64x64, 0 | 2.429 G | 2.428 G | −0.03 % |
| 1 | 64x64, 100 | 9.979 G | 9.978 G | −0.01 % |
| 2 | 64x64, 400 | 77.995 G | 77.993 G | −0.00 % |
| 3 | 128x128, 400 | 38.343 G | 38.343 G | −0.00 % |
| 4 | 256x256, 0 | 37.500 G | 37.488 G | −0.03 % |
| 5 | `showcase_canyon`, 400 | 118.255 G | 118.086 G | −0.14 % |
| 6 | 67 casters, 400 | 118.338 G | 118.337 G | −0.00 % |
| 7 | 12 hangar units, 200 | 39.799 G | 39.798 G | −0.00 % |
| 8 | 12 spawner units, 200 | 38.973 G | 38.973 G | +0.00 % |
| 9 | 12 razed structures, 100 | 69.830 G | 69.951 G | +0.17 % |
| 10 | 160 squad units, 80 | 41.542 G | 41.540 G | −0.00 % |
| 11 | 6 creep sources, 400 | 181.737 G | 183.538 G | +0.99 % |
| 12 | 20 power fields and 30 users, 100 | 97.041 G | 97.004 G | −0.04 % |
| 13 | 4 larva spawners and 30 eggs, 0 | 14.534 G | 14.539 G | +0.04 % |

  Every row is within +1 %; the `creep` row is the closest (+0.99 %). The 54 ticks/s bar reads the load-independent
  projection of `DESIGN.md` §5 (`P = Q / I`), scaled by these ratios: `showcase_canyon` 55.8 → 55.9, the `creep` row
  65 → 64.4, every other row well above. Raw ticks/s at load average 60 to 85 do not measure it: the base's own
  `showcase_canyon` runs read 34 to 43, the tree's 42 to 47.
- **P-8 holds; every moved world is traced.**
  - The matrix (1,656 runs: the 24 development seeds, 4 of record and 20 more) is byte-identical, as is its summary:
    0 expectation failures on the seeds of record, 2 over all seeds, on both arms. No winner flips.
  - Both showcases (default seed and seeds 1–8, 3,000 ticks, `route_trace`) are byte-identical. `run.sh` passed the
    scenario path relative to the repository; `showcase.sh` reran them with the path relative to the assets.
  - Golden replays and `DEFAULT_SANDBOX_CHECKSUM` are unchanged (above).
  - `movement_harness`, seeds 1–1,000 of all 13 families: 12 of 13,000 scenes move, corner 483, 489, 588, 676, 755
    and 767 and gap 226, 247, 460, 507, 874 and 950. The aggregate's metrics are identical at the precision it prints.
    Each scene was replayed on both arms with the per-request dump (`~/scratch/refine-cycles/wp23/`), and its first
    changed request is one whose pull cycled to the bound on the base: K2 in corner 755 and 767 (same length, other
    points); admitted K4 in the other ten (+0.001 to +0.041), of which five (corner 483, 489, 588 and 676 and gap
    874) leave a zero-room route for one that keeps the corner margin.
  - **One gate pin moved that §6 did not list:** `horizon_wp23_tests::solver_is_unaffected_by_wp23`, the `Solver`
    world of `gap` XD 7,065,557 (`SOLVER_GAP_B_CHECKSUM`, 11,022,451,649,859,830,792 → 50,044,502,843,295,941;
    `7ffc47aa`). `cargo gate quick` found it red; the base reproduces the old value. Five of the scene's opening
    routes to (40, 22) at r 0.46875 change, each K4 (+0.037 to +0.038), each a pull at the bound in a cycle on the
    base; every later change follows from them. It is re-recorded with that proof header. P-9 holds for it (native
    debug and release, `wasm32-wasip1` debug and release).
- **P-10:** `cargo gate quick` on the final tree (below); `package` is the verifier's.

### WP4 — bookkeeping

- `DESIGN.md` §4: B-289 and B-286 **fixed** with their figures; B-267 restated to its three pins. §5: a paragraph
  with P-7's instruction changes and projections.
- `docs/plans/README.md`: this row `Done`; plan `2026-12-03-tastar-legal-retry-cap`'s row `Superseded` for B-286 and
  B-289.
