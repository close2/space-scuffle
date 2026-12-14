# Evidence: partial-knowledge navigation (plan `2026-12-14-partial-knowledge-navigation`)

This file records what was read and measured for plan
[`2026-12-14-partial-knowledge-navigation`](../plans/2026-12-14-partial-knowledge-navigation.md) (B-154, B-258,
B-267, B-286; B-289 registered; B-374 and B-375 reserved). Scratch material, never committed, is in
`~/scratch/nav-build/`: the planning probe `~/scratch/plan-nav/probe.diff` applied to the base, the shadow-counter
patch `shadow.patch` and its run script `shadow.sh` with its outputs in `shadow/`, the corpus, golden and property
dumps (`corpus_cap{4,255}.txt`, `golden_{cap4,cap255,r255}.txt`, `property_r{4,255}.txt`, `b286_r255.txt`), the V-1
sweep crate `v1/`, and the callgrind outputs of V-4 and of D-3's `q` (`callgrind/`).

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
| V-4 | Measured in §1.6 | callgrind on the base |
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
