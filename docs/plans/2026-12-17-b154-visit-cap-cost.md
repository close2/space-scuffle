# Blueprint: B-154, TA*'s visit cap — a cheaper re-attempt, withdrawn before any build

**Verdict: withdrawn, no rule proposed.** The brief asked for one rule that replaces or supplements TA*'s visit cap
(`NAV_TA_STAR_TRIANGLE_VISITS` = 4) and meets four bars at once (§4.1). The bars are: shorter routes where the uncapped
search finds them, no golden worsening, every throughput row within +2 % instructions per tick, and a stop rule.

The diagnosis of §3 shows why no rule of the families measured can meet them:
- The uncapped search's cost is spent **before** it finds its first route. It enumerates channels whose bounds are
  nearly equal, most of them variants through the same corridor.
- A tighter admissible bound does not remove that cost (×20.7 instead of ×24.0), and neither does a bounded-suboptimal
  stop (×19.2 at 3 %).
- Even with the tighter bound, every pass the cap cuts is uncertified (1,265 of 1,265), so a retry triggered by the
  certificate costs the retry's search on every such pass.
- Measured with the battle held fixed, the razed-structures row has room for TA* to grow by × 1.43 at most. The
  cheapest rule that shortens anything without worsening a golden route costs more than that (cap 8: +2.90 %).

So the plan stops at its diagnosis, as the brief allows. B-154 stays open, with this measurement in its row. The fix that
would make an exact search affordable needs the believed-world mesh of Q0242 (§5). Q0244 asks the owner how B-154 should
be held until then.

No code changes. No golden replay, pin, battle or checksum moves. No schema number is used; B-398 and B-399 are released.

As built (§10, Q0244 (c)): the shadow instrument of §3.5 is a measurement-only switch of the search. It moves no
route, golden or checksum.

---

## 1. The defect and the earlier attempts

**B-154** (`DESIGN.md` §4).
- **The search.** TA* (Demyen and Buro 2006) searches paths of triangles, not triangles. A triangle can be reached
  along many channels, never twice on one channel.
- **The cap.** To bound the work, each (triangle, entry edge) state expands only its first
  `NAV_TA_STAR_TRIANGLE_VISITS` = 4 arrivals in `f` order (`crates/sim_map/src/navmesh/search.rs`, `ta_star`). The
  rest are discarded.
- **The fault.** When arrivals have nearly equal bounds, the four survivors are arbitrary, and a channel whose pull is
  shorter can be among the discarded ones.
- **Restated on `origin/main` `79dce325`** (this plan, §3.2). Lifting the cap to 255 shortens:
  - 257 of the 7,680 layout requests, up to 28.93 %; 26 of them by more than 1 %;
  - 39 of the 1,000 golden requests (`PATH_GOLDEN` and `CONTOUR_PATH_GOLDEN`), up to 3.51 %;
  - it costs × 24.0 the expansions on the layout corpus and × 23.3 on the golden corpus.
  - The row's figures of `9866831a` were 254 requests and up to 7.16 %. The largest gains today are second-stage
    routes, after B-289's fix (`2026-12-16-refine-cycle-closure`) changed which retries produce a legal route.

**Attempt 1: plan [`2026-11-20-tastar-budget`](2026-11-20-tastar-budget.md).**
- Caps of 8, 16 and 64, a cap per state and funnel apex, and S11's once-per-triangle rule.
- Each was worse or cost × 1.6 to × 9 (§4.5, D-4).

**Attempt 2: plan [`2026-12-14-partial-knowledge-navigation`](2026-12-14-partial-knowledge-navigation.md) D-1 to D-4.**
- A clearance funnel per node and dominance between arrivals at a state, with a ceiling. The rule was built.
- Withdrawn in Amendment 4: on the `razed` row it cost +5.3 % to +81 % instructions per tick at every ceiling from 16
  to 512, against a +2 % bar (evidence §4.3).

## 2. Survey

- **TA\* and TRA\* (Demyen and Buro 2006).** TA* bounds its work with an anytime loop and the search's own termination:
  it stops when no open node's `f` is below the best route found. Demyen's thesis notes that in open areas many channels
  through the same corridor have nearly equal bounds. TRA* reduces them by abstracting degree-2 corridors into single
  edges.
- **Polyanya (Cui, Harabor and Grastien 2017).** An exact any-angle search for a point on a navigation mesh. Its nodes
  are (interval, root) pairs, not channels. **Root pruning**, which keeps the best `g` per root vertex, collapses every
  channel that reaches an interval through the same last bend. For a disc it needs a mesh of the configuration space, with
  obstacles inflated by the radius.
- **Anytime and bounded-suboptimal search** (weighted termination `f·(1+ε) ≥ L`, focal search). These give a route
  within `1+ε` of the best whenever `f` is admissible. They only help when the work lies between the first route and the
  last.
- **Admissible channel bounds.** The point geodesic through the channel is TA*'s bound today (`2026-11-20-tastar-budget`
  D-1). The point funnel through the channel's portals shrunk by `ρ` is a tighter one for a disc, measured here (§3.3).
- **Caching per region.** Goal-rooted distance fields and corridor caches (as in Recast/Detour's path corridor) cut the
  cost of repeated requests. They do not change how many channels one request has to enumerate.

The measurements of §3 test the four families that do not need a new mesh: a tighter bound, bounded-suboptimal
termination, a certificate-triggered retry, and a larger cap. Root pruning was attempt 2's dominance, carried over to a
disc.

## 3. Diagnosis (scratch, on `origin/main` `79dce325`)

### 3.1 Method

The probe is `~/scratch/plan-b154/probe.diff`, a copy of `main` that is never committed. It adds these environment
switches to `ta_star`:
- `B154_CAP`: the visit cap.
- `B154_SHRINK`: the shrunk-portal bound of §3.3.
- `B154_RETRY`: a second pass with a larger cap when the first is uncertified (§3.4).
- `B154_EPS`: termination at `f · (1 + ε) ≥ L`, with ε in thousandths.
- `B154_SHADOW` (§3.5): each TA* call runs the candidate first and throws its result away, then runs `main`'s search and
  returns its result. The world is then exactly `main`'s, which the checksum confirms, and the instruction difference is
  the candidate's search alone.

It also counts goal pulls, cap discards, uncertified passes (route longer than the least discarded `f`) and bound
violations (a goal pull shorter than its node's `f`).

The corpora and the driver:
- The corpora are those of the earlier plan: the 7,680 layout requests (`zz_b154_corpus.rs`, dumps `c_*.raw`) and the
  1,000 golden requests (`zz_golden_dump`, dumps `g_*.raw`).
- The comparison is `cmp.py`, and the tables are in `corpus_table.txt` and `golden_table.txt`.
- The razed row runs on the bench driver of the earlier plan's `make2.sh` (`drv/`), with `perf stat -e instructions:u`
  at 0 and 300 measured ticks after the row's warm ticks. Logs are in `razed/`.

### 3.2 Where the cost of the uncapped search goes

| Arm | Layout: shortened vs cap 4 | lengthened (max) | Golden: shortened | lengthened (max) | Expansions (layout, golden) |
|---|---:|---:|---:|---:|---:|
| Cap 255 (the oracle) | 257 | 2 (16.54 %) | 39 | 2 (0.29 %) | × 23.96, × 23.30 |
| Cap 255, termination at ε = 1 % | 193 | 140 | 33 | 18 (0.44 %) | × 20.57, × 20.51 |
| Cap 255 with the shrunk bound | 255 | 8 | 39 | 3 (0.29 %) | × 20.65, × 18.14 |
| The same, ε = 1 % | 167 | 227 | 34 | 30 (0.75 %) | × 19.36, × 16.41 |
| The same, ε = 3 % | 148 | 334 | 33 | 40 (2.73 %) | × 19.21, × 16.24 |

By layout kind, the uncapped search's expansions are × 27.7 on whole squares, × 32.7 on whole contours, × 11.8 on
per-cell squares and × 19.3 on per-cell contours. The blow-up therefore does not come from the lattice of an unknown
footprint (B-149), which only the per-cell kinds have.

Neither a tighter bound nor an ε-stop changes the cost much, so the work is done before the first route closes the
search. Uncapped TA* enumerates every channel whose `f` is below the best route's length. In a corridor that is a large
number of channels: one per sequence of triangles, all with nearly the same point geodesic. The disc's route is longer
than that geodesic by about `ρ·Σθ` (its arcs), so all of them stay open. Only a rule that merges arrivals at a state
removes them: the cap does so arbitrarily, dominance by proof.

### 3.3 A tighter admissible bound

- **The bound.** The point funnel through the channel's portals, each blocking end moved inwards by `ρ − ARC_CHORD_DIP`
  along its portal. This is the radius funnel's own `shrink` with the inscribed chords' allowance. Ends within `ρ` of the
  start or the goal are not moved. `g` and `h` are both measured to the shrunk entry edge.
- **Why it is admissible.** Every full-margin pull crosses each portal at least `ρ − ARC_CHORD_DIP` from each rounded
  end (`funnel.rs`, the inscribed emission's floor).
- **Violations.** A goal pull shorter than its node's `f` occurs only on requests whose pulls cross pinches narrower than
  `2ρ`: layout `ps 59 q9` and `pc 59 q9` (B-375's family), and golden contour 260 and contour 472. Contour 472 does so
  under `main`'s own point bound too. These pulls are not legal routes, and none is admitted in a legal-only pass.

At cap 4 (`s4`) the bound reorders the survivors:

| | Layout | Golden |
|---|---:|---:|
| Shortened vs cap 4 | 101 | 24 |
| Lengthened vs cap 4 | 40 (4 above 1 %, the largest `ps 59 q9` +43.05 %) | 9 |
| Longer than the oracle | 206 (`main`: 257) | 26 (`main`: 39) |
| Expansions | × 0.86 | × 0.79 |

- **New fallback.** Golden contour 260 becomes a fallback, +60.22 %, so `s4` fails the golden bar.
- **Cost on the row.** On the razed row, shadow-measured, it costs **+0.76 %**. It saves expansions but pays a square
  root and a fan walk per portal end.

### 3.4 The certificate stays vacuous, so retries cost a full search

- **Every cut pass is uncertified.** A pass the cap cuts is certified when its route is no longer than the least `f` it
  discarded (`2026-12-03-tastar-legal-retry-cap` D-1). On the layout corpus 1,447 requests are cut under `main`'s bound
  and 1,265 under the shrunk bound. **Every one is uncertified**; on the golden corpus, 227 and 210.
- **Why.** `h` is the straight distance to the goal, and a discarded arrival is cut in the middle of the channel. Its
  `f` ignores every detour still ahead of it, which the route has already paid.
- **The cost of a retry.** A retry with a larger cap when uncertified (`r_s16`, `r_s255`) therefore runs on every cut
  pass:

| Arm | Layout shortened | Longer than oracle | Golden lengthened (max) | Expansions (layout, golden) |
|---|---:|---:|---:|---:|
| Shrunk bound, retry at 16 | 228 | 76 | 7 (0.29 %) | × 3.09, × 2.74 |
| Shrunk bound, retry at 255 | 255 | 10 | 3 (0.29 %) | × 21.39, × 18.78 |

### 3.5 The razed row's budget, measured with the battle held fixed

The `razed` row (64 × 64, 100 units, 12 razed structures) is the only throughput row where the cap's arrivals matter;
the other three S-N5 rows were within the bar for attempt 2. Per measured tick, with `perf stat` instructions:

| Arm (shadow: world identical to `main`, checksum `9699ae7f…`) | Per tick | Against `main` | Candidate's search minus `main`'s |
|---|---:|---:|---:|
| `main` (no shadow) | 29,709,786 | — | — |
| `main` twice (`sh_base`) | 31,086,969 | +4.64 % | `main`'s own TA*: 1,377,183 |
| Shrunk bound, cap 4 | 31,313,058 | — | +226,089 (**+0.76 %**) |
| Cap 8 | 31,949,843 | — | +862,874 (**+2.90 %**) |
| Shrunk bound, retry at 16 | 35,204,243 | — | +4,117,274 (**+13.86 %**) |

- **The budget.** TA* is 1.38 M of the row's 29.71 M instructions a tick. The +2 % bar is 0.59 M, so TA* may grow by
  × 1.43 at most.
- **The opening is worse.** The opening (warm) routes are outside the bar but show the same shape: shadow retry at 255
  costs 345.6 G instructions against 23.8 G for `sh_base`, about × 36 the opening's TA*.

### 3.6 Where the dominance rule's cost went (attempt 2)

The evidence of attempt 2 (§4.3) split ceiling 16's +5.12 M a tick into three parts:
- the clearance funnel, about +0.9 M;
- the rest of the search on more and deeper channels, +2.2 M;
- the moved battle, about +2.0 M.

This plan adds two findings:
- **The search part.** On the razed row every request plans under partial knowledge, so nearly every clearance funnel is
  `relaxed` (Amendment 2 part 2) and never dominates. The ceiling, not dominance, then bounds the work: at 16 it is
  × 4 the cap, which matches TA*'s × 3.0 (callgrind: 1.58 M to 4.80 M a tick).
- **The battle part.** The row's per-tick count moves by several percent, in either direction, whenever any opening
  route changes:
  - the shrunk bound at cap 4 costs +0.76 % in its search, yet the moved row measures +5.2 %;
  - the retry at 16 costs +13.9 % in its search, yet the moved row measures −3.9 %;
  - attempt 2's non-monotone curve (+17.5 %, +9.1 %, +5.3 %, +54.6 %, +81.4 %, +32.7 %) is that variance on top of the
    search's cost.

  The shadow instrument of §3.5 separates the two parts. It is recorded here for any later plan (Q0244 (c)).

## 4. Bars, candidates and the stop rule

### 4.1 Bars (from the brief, fixed before any candidate was measured)

1. **Shortened.** The rule recovers at least half of the oracle's shortened requests on the layout corpus (≥ 129 of
   257) and on the golden corpus (≥ 20 of 39).
2. **Max excess.** No request comes out longer than `main`'s by more than 0.1 %, and no request that `main` routes
   legally becomes a fallback (no golden worsening).
3. **Throughput.** Every S-N5 row is within +2 % instructions per tick. For a rule that moves the razed row's world,
   the search's part is taken from the shadow measurement of §3.5.
4. **Stop rule.** If no candidate meets bars 1–3 on the scratch measurements, the plan is withdrawn before any build,
   with its reasons, and no constant is tuned (owner rule Q0162).

### 4.2 The candidates against the bars

| Candidate | Bar 1 (layout, golden) | Bar 2 | Bar 3 (razed, search part) |
|---|---|---|---|
| Shrunk bound, cap 4 | 101, 24: **fails** on layout | **fails**: contour 260 a new fallback, 40 lengthened | +0.76 %: meets |
| Cap 8 (attempt 2's §3.1 figures on `9866831a`) | 172 of 254: meets | **fails**: attempt 1 measured routes longer than cap 4 (B-154's row: "worse") | **+2.90 %: fails** |
| Shrunk bound, retry at 16 | 228, 34: meets | **fails**: 11 lengthened, `ps 59 q9` +43 % | **+13.86 %: fails** |
| Shrunk bound, retry at 255 | 255, 39: meets | **fails**: 8 lengthened | **× 21 expansions: fails** |
| Cap 255, ε = 1 % | 193, 33: meets | **fails**: 140 lengthened | **× 20.6 expansions: fails** |
| Dominance with a ceiling (attempt 2) | met (Amendment 2) | met, with two traced model gaps | **search ≈ +11 %: fails** |

No candidate meets bars 1–3. Bar 2 fails for every rule that changes which arrivals a state keeps, because the cap's
survivors are arbitrary at the margin. A rule that keeps more of them is not monotone; attempt 1 recorded the same for
caps 8, 16 and 64. Bar 3 fails for every rule that keeps enough arrivals to meet bar 1.

## 5. What would make an exact search affordable

Two things raise the cost of every exact rule measured here and in attempt 2:
1. channels through the same corridor stay distinct, since a state can only merge them by a cap or by dominance;
2. dominance cannot be used under partial knowledge, because a channel with a clampable free end is `relaxed`.

The believed-world mesh of Q0242 (plan `2026-12-17-b258-clamp-far-exit` §4) removes cause 2. It builds the mesh over
the obstacles the request knows, so free and clampable vertices, the clamp and `relaxed` funnels disappear. Attempt 2's
dominance rule then holds without its relaxed exception, which is what pruned nothing on the razed row.

Polyanya's root pruning on a radius-inflated believed-world mesh would remove cause 1 as well. That makes it the
literature's exact answer, and it needs a mesh per radius class.

Both are a new subsystem and a full plan. They are not a rule for TA*'s cap, and they are out of this plan's scope.

## 6. Stop rule applied, and what is recorded

- **Applied.** Seven arms were measured once each (§3.2–§3.5), and none meets bars 1–3. The plan is withdrawn before
  any build. No constant was tuned.
- **`DESIGN.md` §4, B-154.** Restated on `79dce325`: 257 layout requests up to 28.93 % and 39 golden requests up to
  3.51 %, at × 24.0. This third attempt and its reasons are added, the row points to Q0242 and Q0244, and its status
  stays open.
- **Q0244.** How B-154 is held until a believed-world mesh exists. Default: (a), keep the cap of 4 and B-154 as a named
  residual, with no further cap attempt before Q0242 is answered.
- **Q0244 answered (owner, 2026-12-18): (a) and (c).** The cap of 4 and B-154 stay as a named residual until a
  believed-world mesh is planned (Q0242 (b): none is planned now). (c) The shadow measurement of §3.5 (`B154_SHADOW`) is
  adopted as the instrument for a search's cost on rows whose battle a changed route moves. It is not yet built; the
  next build item is `b154-shadow-instrument` (the instrument as a test-only probe, with its own short plan note).
- **Released numbers.** B-398 and B-399 are not used. This plan uses no schema number.
- **Scratch.** Everything is in `~/scratch/plan-b154/`: `probe.diff`, `c_*.raw`, `g_*.raw`, `cmp.py`,
  `corpus_table.txt`, `golden_table.txt`, `razed/`, `run_arm*.sh`, `razed.sh` and `shadow.sh`. The probe tree,
  `tree/`, is deleted at hand-back.

## 7. Work packages

None. If Q0242 is answered "plan it", the believed-world mesh plan should include B-154's acceptance in its own
acceptance:
- the 257 layout and 39 golden requests of §3.2;
- the razed row measured with the shadow instrument of §3.5.

## 8. Golden-replay impact

None: no code changes. For reference, §1.10 of attempt 2's evidence showed that no golden replay, matrix battle at its
seeds of record or harness scene of the development range has a request whose route the cap decides. Every candidate
above would still move the razed throughput row's world and both golden route corpora (`PATH_GOLDEN`,
`CONTOUR_PATH_GOLDEN`), so each would need a pin re-record.

## 9. Numbers

Pre-assigned by the brief: Q0244 is used; B-398 and B-399 are released, unused. No schema number.

## 10. As built: the shadow instrument (Q0244 (c), branch `b154-shadow`)

The owner adopted §3.5's shadow measurement as an instrument (Q0244 (c), 2026-12-18). It is built as a measurement-only
switch of the search; B-154 stays open with the cap of 4 (Q0244 (a)).

**What is built.**
- `crates/sim_map/src/navmesh/shadow.rs`:
  - `SearchShadow`, the candidate: TA* with another visit cap (1 to 255). A cap of 0 is the typed error
    `ShadowError::ZeroVisitCap`.
  - `ShadowReport`, its tally, integers only. Per TA* pass it counts the expansions of both searches and whether the
    candidate's route is equal, shorter or longer (with the largest saving and excess in world units), or found only
    by one of them or by neither.
- `search.rs`:
  - `ta_star` runs production's capped search, as before, unless a shadow is set. With one set (`shadowed_ta_star`,
    `#[cold]`), it first runs the candidate, `capped_ta_star` with the shadow's cap, and throws its route away.
  - It then restores what the candidate leaves behind that outlives a pass: the last route's channel and the funnel's
    three refinement counters. The rest is reset by every pass.
  - Finally it runs production's search, returns that result and records both searches in the tally.
- `Pathfinder::set_search_shadow`, `search_shadow` and `search_shadow_report` give access to the switch. No simulation
  path sets it, so a world starts with it off.
- The throughput bench takes `--search-shadow <cap>`, plus `--scenario <label>`, `--ticks <n>` and `--repeats <n>`.
  With a shadow set it prints each row's tally.

**Scope.** The candidate differs from production in its visit cap only. Each of §3.1's other probes (the shrunk-portal
bound, the certificate retry and the ε-stop) would be a new candidate kind added to `SearchShadow` by the plan that
needs it. The `B154_*` diagnostic counters of the probe (bound violations, discards, uncertified passes) are not
built either.

**How to measure a candidate** (§3.5's method):
1. Run the row under `perf stat -e instructions:u` at two values of `--ticks` (0 and 300), with `--repeats 1`. The
   per-tick figure is the difference divided by the ticks.
2. Do this for the candidate's cap and for production's own cap, 4. The cap-4 arm runs production's search twice.
3. The candidate's search cost per tick is the candidate arm minus the cap-4 arm.

**Tests.**
- `navmesh::shadow::tests` cover the typed error, the tally's outcomes and its largest saving and excess.
- `sim_map/tests/search_shadow_tests.rs` routes 40 layouts of the corpus, unrestricted and in their own lane:
  - With the shadow at cap 255, every route, error and funnel diagnostic equals a plain pathfinder's.
  - At cap 4 the tally finds no difference and equal expansions.
  - At cap 255 it finds shorter channels at more expansions.
  - The shadow is off by default and clears.
- `sim_core/tests/golden_replay_tests.rs`, `golden_replays_reproduce_every_checkpoint_under_the_search_shadow`:
  - A fresh world has no shadow.
  - With the cap lifted to 255, all four golden fixtures reproduce every recorded checkpoint, and the shadow ran.

**Zero cost when off.**
- Every golden replay reproduces its recorded checksums unchanged; no pin or golden was re-recorded.
- The razed row (`64x64, 12 razed structures`, 250 warm and 300 measured ticks, one repeat) under `perf stat`:
  - `origin/main` `cc530ec3`: 23,363,137,872 instructions.
  - This branch, shadow off: 23,364,767,174, which is +0.007 %.

**The instrument on the razed row** (this branch, per measured tick, `(I(300) − I(0)) / 300`):

| Arm | Per tick | Candidate's search minus the cap-4 arm | Tally over the run (passes; shorter / longer; expansions) |
|---|---:|---:|---|
| Shadow off | 29,674,316 | — | — |
| Shadow at cap 4 (production twice) | 31,001,627 | production's own TA*: 1,327,311 (4.47 %) | 392; 0 / 0; × 1.00 |
| Shadow at cap 8 | 31,836,740 | +835,113 (**+2.81 %**) | 392; 63 / 4; × 1.78 |
| Shadow at cap 255 | 59,425,496 | +28,423,869 (**+95.8 %**, × 22.4 TA*) | 392; 112 / 0 (largest saving 0.416); × 29.15 |

- **Agreement with §3.5.** The figures match the scratch probe on `79dce325`: production's TA* is 1.33 M against
  1.38 M a tick, and cap 8 costs +2.81 % against +2.90 %.
- **The opening is warm-heavy.** At cap 255 the build and warm ticks cost 364.2 G instructions, against 22.8 G at
  cap 4.
- Logs and `run.sh` are in `~/scratch/b154-shadow/perf/`.
