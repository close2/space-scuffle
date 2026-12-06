# Blueprint: Straight Diagonal Cliffs on the High Side (Q0136 (c); B-246)

The owner answered [Q0136](../questions/closed/0136-concave-cliff-corners.md) with **option (c)**: keep the
straight 45° diagonal cliff look and draw each diagonal through the low cells' corners, so that it lies entirely on
high ground. Plan [`2026-11-30-terrain-and-air-indicators`](2026-11-30-terrain-and-air-indicators.md) (the
"terrain plan" below) built the default (a), square inner corners. Its WP3 (`6c47fc4d`, goldens `aca9dc86`) is on
`main`, and it draws every 45° staircase as a sawtooth of chamfered teeth and square nooks. This plan replaces that
look on diagonals and keeps the terrain plan's guarantees.

- **B-246 (new, provisional):** since the terrain plan's WP3, a 45° staircase cliff draws as a toothed staircase,
  not the straight diagonal of plan 21b §5.3, the look the owner chose in Q0136 (c). The void-side diagonals, where
  no cell is walkable, are toothed as well, with no W1 reason (§1.2).

The design in one paragraph. On a staircase, the only straight line that enters no low cell runs through the
staircase's concave corners, the low cells' corners. It is the anti-diagonal of every high step cell, and it
passes through that cell's centre (§1.3). A **full cut** of a convex corner `C` of high cell `X` replaces the
half-cell 45° cut of today with a cut along `X`'s anti-diagonal, between `X`'s two corners next to `C`. A cut is
made only where it continues a diagonal: at least one of those two corners must be a concave corner with ground
below. It is also made only where `X` is backed by plateau, so a ridge one or two cells wide and any cell beside a
ramp keep today's drawing (D-1). A chain of full cuts is one straight chamfer. Its foot lies on the line through
the nooks, and its wall, rim and jitter stand behind that line with the profile of the terrain plan's D-1,
translated along the diagonal normal. Concave corners with no cut through them stay square (WP3). Void diagonals
return to the 45° line through the edge midpoints that they had before WP3, because no walkable cell lies beside
them (D-6). The decision for a cut reads a 3×3 block of cells, so a dual cell reads a 4×4 block, still bounded and
local. W1 holds by construction: a full cut removes rock from its own high cell only. The cost is stated in
figures (D-8). Half of every step cell on a ground diagonal is drawn at the low floor's height, so a ground unit at
the step's outer corner, or anywhere on that cell's outer half, is drawn hanging over the cliff by up to the full
cliff height. The terrain plan's D-4 brink check (limit 0.2, today 0.077) cannot hold there for any straight
diagonal on the high side. The owner's option text names this ("units on the high plateau stand up to half a cell
over the drawn edge"), and draft question **Q0139** (§13) asks the owner to confirm its measured size.

**Status of this document:** a stage 1 blueprint under charter §6, written against `main` at `0c16a3a9` on branch
`diagonal-cliffs-plan`. It is a full plan, because it changes cliff look across maps and spans two work packages.

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.
- **Numbers are provisional, next free at merge.** The new bug row is **B-246** (`DESIGN.md` §4 ends at B-245, and no
  open branch names B-246). The draft question is **Q0139**. Branch `wall-clearance-wp1` names Q0139 as the number
  its own draft would take "if it is ever filed", so whichever question is filed first takes Q0139 and the other
  takes the next free number.
- **No simulation change.** No file under `crates/sim_*` or `assets/` changes (§6). A change there is a stop (§9).

---

## Contents

1. Diagnosis
2. Requirements and charter mapping
3. Design decisions
4. Tests
5. Goldens and the owner's review capture
6. Proof that the simulation does not change
7. Acceptance
8. Work packages
9. Stop rules
10. Files
11. Out of scope and recorded decisions
12. Bug row
13. Question draft

---

## 1. Diagnosis

### 1.1 What `main` draws

The mesher (`crates/client/src/terrain/mesher.rs`) is the dual-grid marching squares of plan 21b §5.3. Dual cell
`(di, dj)` is centred on the shared corner of four cells, and its corners are their centres. For each threshold run
`ta..=tb` it looks up `MARCHING_CASES[case]` from the four corner levels (`dual_corner_levels`) and emits three
things:

- the high regions (`regions`), with contour vertices inset by `floor_inset`;
- the walls along `segments`, from `generate_wall_profile` rows set back by `edge_setback` (terrain plan D-1:
  `FOOT_WIDTH` = 0.22 on a ground edge, `WALL_JITTER_AMPLITUDE` = 0.06 on a void edge, 0 on a ramp edge, with the
  toe on the edge);
- the low region (`low_regions`) at `H(lo)`.

The terrain plan's WP3 changed the table:

| Corner | Cases | `main` (WP3) | Before WP3 (21b) |
|---|---|---|---|
| lone high (convex) | 1, 2, 4, 8 | 45° cut through the two edge midpoints (`CUT_BL` …), removing 1/8 of the high cell | same |
| lone low (concave) | 7, 11, 13, 14 | square nook: `nook(start, end)`, contour through `Centre`, `mitred_corner_profile` with `ProfileFrame.offset = d₁ + d₂`, L region star-shaped from the corner diagonal to the nook | 45° cut through the midpoints, entering the low cell up to 0.354 (B-245) |
| saddle | 5, 10 | low-connected: two convex cuts | high-connected hexagon |

Every decision reads only the dual cell's own four corners (2×2 cells). A 45° staircase alternates lone-high and
lone-low dual cells. Each step therefore draws as a 45° tooth (0.707 long), two half-edges (0.5 each) and a square
nook. That is the sawtooth of `~/scratch/terrain-indicators/review/wp3/contact_sheet.png`, column 3. It shows on the
level-1/2 diagonals of `showcase_canyon` (rows 0 to 25 and 38 to 49 of `levels`) and also on the two diagonal abyss
canyons (columns 0 to 23 of rows 0 to 23, and the mirror), where every low cell is void.

### 1.2 The void diagonals did not need the change

W1 constrains walkable cells only. The nook of a lone-low corner whose low cell is void lies in the void. The
terrain plan's T-B2 heat map (`tb2_heatmap_wp1.png`) counts no violation on the canyons for that reason. WP3
nevertheless squares every lone-low case, void or not. So the canyons lost their straight look for no W1 gain. On
`showcase_canyon` 86 of the 110 concave dual cells are void-side (§1.5).

### 1.3 Why option (c) is one line, and why it cannot be drawn from one dual cell

Take a staircase whose high cells are `i + j ≤ n` and whose low cells are `i + j ≥ n + 1`. Cell `(i, j)` spans
`[i, i+1] × [j, j+1]`. Its boundary vertices alternate:

- convex corners `C` of the high region, at `x + y = n + 2` (the outer corner of each step cell);
- concave corners `V`, at `x + y = n + 1` (a lone low corner, the lower-left corner of a low cell).

**Claim: `x + y = n + 1` is the only straight line in the run's direction that enters no low cell. Proof:** every
`V` lies on the boundary of a low cell, so a line `x + y = c` with `c > n + 1` passes inside the low cell at `V`.
For `c ≤ n + 1`, the open half-plane `x + y < c` contains no point of any low cell, because a low cell's points
satisfy `x + y ≥ n + 1`. The line `c = n + 1` is the one closest to the simulation's boundary. ∎

That line is the **anti-diagonal** of each step cell `X = (i, j)`, from `(i, j+1)` to `(i+1, j)`, and it passes
through `X`'s centre. In dual-grid terms, the cut of `X` at `C`:

- crosses three dual cells: the one at `C`, where `X`'s quadrant lies wholly beyond the line, and the ones at `X`'s
  two corners next to `C`, called `P₁` and `P₂`, each of which holds half the cut, from `X`'s centre (a dual
  corner) to its own centre;
- has a wall band behind the foot (`FOOT_WIDTH + RIM_WIDTH` = 0.37 deep) that reaches the dual cell at `X`'s
  opposite corner `O`. A point of the band at depth `δ ≤ 0.37` lies within `δ/√2 ≤ 0.262` of the anti-diagonal on
  each axis, so the band lies in the dual cells at `P₁`, `P₂` and `O` and nowhere else.

Whether `X` is cut depends on `X`'s eight neighbours (§3 D-1), so a dual cell needs the cells of the 3×3 blocks
around its four corner cells: a **4×4 block**. Q0136 said "a wider rule than one dual cell". This is that rule, and
it stays bounded and local.

### 1.4 What a straight line costs on the high side

The foot runs through the centre of every step cell. Behind it, the wall reaches its rim top 0.37 deeper, at
`x + y = n + 1 − 0.37·√2`, which is local `u + v = 0.477` in `X`. So 88.6 % of each step cell is drawn below its
plateau: half is drawn at the low floor, and the rest is drawn as wall and rim. The simulation lets a body stand
anywhere in `X` at clearance 0 from its two cliff edges, so a body's centre can lie over the drawn low floor. §3 D-8
gives the figures. No straight diagonal on the high side avoids this, by the claim of §1.3.

### 1.5 Counts on the shipped maps

From a scratch analysis (`~/scratch/straight-diagonals/analysis/cuts.py`, not committed). It applies D-1's
predicate to `levels`, `terrain` and `ramps` of each map file, so its figures are planning figures. WP0 re-measures
them with the production mesher's functions.

| | `showcase_canyon` | `default_arena` |
|---|---:|---:|
| convex corner instances (cell, corner, threshold) | 236 | 20 |
| full cuts (D-1) | **24** (two runs of 12 at t = 2; 20 between two concave corners, 4 run ends at a straight wall) | 0 |
| rectangle corners, half cut kept | 32 | 20 |
| corners of void-only runs, `main`'s half cut kept (D-6) | 180 | 0 |
| fallbacks: corner opposite `C` not interior / ramp in the 3×3 block | 0 / 0 | 0 / 0 |
| concave dual cells: ground with 2 cuts through / ground with none (square) / void | 22 / 2 / 86 | 0 |
| full-cut cell centres on a chunk seam (`x` or `y` ≡ 15.5 mod 16) | 4: `(15,39)`, `(23,47)`, `(39,15)`, `(47,23)` | 0 |

`default_arena` has no concave corner and no run, so its mesh must not change (§5.1). No shipped diagonal comes
within a 3×3 block of a ramp. The goldens' synthetic map and a new diagonal fixture (§4) cover that case.

---

## 2. Requirements and charter mapping

| Requirement | Where met |
|---|---|
| Diagnose the current mesher and plan 21b §5.3 | §1 |
| Diagonals and saddles become straight chamfers whose foot passes through the low cells' corners | D-1, D-2 |
| No drawn rock in a walkable cell: W1, `cliff_boundary_tests.rs` T-B1, T-B2 with their derived τ, ε | D-1 (cut is inside `X`), D-3, D-4; T-B on five maps |
| Keep T-A, the seams test, the 4×4 counts, the star polygon, no mitre beside a ramp, `dual_floor_level_beside` | D-3 (T-A's monotone argument extended), D-5, D-7; T-C unchanged |
| Isolated inner corners, saddles, diagonals meeting ramps or narrow plateaus | D-2 table, D-7 |
| Trade-off in high-ground area and brink overhang, measured like D-4 (limit 0.2, now 0.077) | D-8, T-K, Q0139 |
| Red-first CPU test that runs are straight, with a derived tolerance | T-S1 |
| Mesher golden re-records with reasons | §5.1 |
| Review capture under `~/scratch/straight-diagonals/review/`, four columns, physical GPU through `with-gpu-lock` | §5.2 |
| No simulation change, proved | §6 |
| Charter §1.2 (real assets in tests), §2 (docs, short functions), §3.3 (no steady-state allocation), §7 (GPU lock) | T-K loads the real catalog; D-9; §5.2 |

---

## 3. Design decisions

Notation. At threshold `t`, a cell is **high** if its marching level (`dual_corner_levels`' rule, void −1) is
`≥ t`, else **low**. For a cell `X` and a corner direction `(dx, dy) ∈ {±1}²`, `C` is `X`'s corner in that direction,
`L₁ = X + (dx, 0)`, `L₂ = X + (0, dy)`, `K = X + (dx, dy)` (diagonal through `C`), `P₁` is `X`'s corner shared with
`L₁` other than `C`, `P₂` the one shared with `L₂`, and `O` is `X`'s corner opposite `C`. The unit normal
`n = (dx, dy)/√2` points from `X` towards `C`, the low side.

### D-1. The full cut, a predicate on the 3×3 block around `X`

`full_cut(map, X, (dx, dy), t)` is true when all of these hold:

1. **Convex:** `X` is high, and `L₁` and `L₂` are low (`K` may be high: a saddle).
2. **Backed:** `O` is interior, meaning the cells `X − (dx, 0)`, `X − (0, dy)` and `X − (dx, dy)` are high. This keeps
   the half of `X` behind the cut as plateau. It also rules out a second cut in the same cell, because a second
   convex corner of `X` would need one of those cells low. So a cell has at most one full cut.
3. **Continues a diagonal:** `P₁` is a ground concave corner (`X + (dx, −dy)` high, and `L₁`'s level `≥ 0`), or `P₂`
   is one (`X + (−dx, dy)` high, `L₂ ≥ 0`). With neither, `C` is a rectangle's corner and keeps the half cut.
4. **No ramp:** no cell of the 3×3 block around `X` is a ramp. This is a simple rule, and it keeps every dual cell
   with a ramp corner exactly as `main` draws it (D-7).

It is a pure function of nine cells' surface classes, so every dual cell that asks about the same `(X, C, t)` gets
the same answer. Chunks and stacked runs then agree by construction, the same argument as the terrain plan's
setback. Its **cut run** is the maximal interval of `t` over which it holds. Every threshold in it satisfies
`max(L₁, L₂) < t ≤ level(X)`, and the interval is computed from the same nine cells.

The cut replaces, at threshold `t`, the triangle `C, P₁, P₂` of `X`, which `X` alone covers, with a chamfer whose
foot is the segment `P₂ → P₁`. **W1 holds by construction:** the chamfer's foot and everything behind it lie in
`X`'s closure or behind its edges (D-3, D-4), and the region it gives to the low side is part of `X`, drawn lower
than `X`'s surface.

### D-2. What each dual cell draws

An **effective case** for a dual cell at threshold `t` is the table entry modified by the cuts that touch it. It is
built on the stack (`EffectiveCase`, D-9) only for a dual cell that some cut touches or whose lone low corner is
void. Every other dual cell uses `MARCHING_CASES` unchanged. The table has one row per kind of corner point:

| Dual cell centred on | At threshold `t` | Drawing |
|---|---|---|
| `C` of a cut `X` | lone-high `X`, or a saddle | `X`'s bit cleared: lone-high → case 0 (all low); saddle → the other high corner's half cut (or its own full cut, if it has one). |
| `P` with two cuts through it | ground lone-low (a `V` inside a run) | contour `corner(X₁) → centre → corner(X₂)`, one straight line (both cuts share `n`, §1.3); high region the triangle on the far side of it; low region the rest. The centre's profile has offset `n`. |
| `P` with one cut through it | ground or void lone-low (a `V` where a run meets a long wall) | contour `corner(X) → centre → midpoint` (a chamfer half and an axis half); a junction profile at the centre (D-3); the high region is the WP3 L minus the cut's triangle, a 5-gon with one reflex vertex at the centre, fanned from the corner diagonal to the nook as WP3's L is. |
| `P` with one cut through it | a straight case (3, 6, 9, 12): the end of a run at a straight wall | contour `midpoint → centre → corner(X)`; a convex 135° junction at the centre; the high region is the half quad minus the cut's triangle. |
| `P` with two cuts through it, different `n` | a straight case: two runs meeting at a point of a wall | contour `corner(X₁) → centre → corner(X₂)`; a 90° apex. It does not occur on the shipped maps. |
| `O` of a cut | case 15 (interior) | full quad, clipped by the cut's rim-top line (D-4). |
| ground lone-low, no cut through it | 7, 11, 13, 14 | `main` (WP3): square, mitred, the L star polygon. **Isolated concave corners stay square:** no chamfer of a concave corner can stay out of its low cell. |
| void lone-low, no cut through it, no ramp corner | 7, 11, 13, 14 | the 45° cut through the midpoints, as before WP3, with the void setback (D-6) |
| lone-high, not cut | 1, 2, 4, 8 | `main`: the half cut. This covers rectangle corners, void runs, 1- and 2-wide ridges, and ramps. |
| saddle, neither high corner cut | 5, 10 | `main`: low-connected, two half cuts |

One example of each kind is in the diagonal fixture (§4.0). The dual cells along a run alternate `C` (all low) and
`P = V` (one straight chamfer through the centre). Together with the `O` cells' clipped floors they draw the run as
one straight wall. At a run's end the chamfer meets the straight wall either at a 135° junction on the wall's line
(the shipped case, §1.5) or at a 225° junction at a concave corner. A **one-step notch** (`C V` between two long
walls) draws as one 45° segment `√2` long, which is the diagonal look applied to a single step.

**Saddles** get no special rule. A saddle's high corner is cut when D-1 holds for it. On a diagonal channel between
two plateaus, both sides are cut, and the channel is drawn as the band between the two lines through the low cells'
corners. Otherwise the saddle stays low-connected. No cut passes *through* a saddle point: a cut through a corner
`P` of `X` needs `O` interior, and `O` is one of the saddle's low cells (checked in T-S2).

### D-3. Profiles: one mitre for every junction, the toe on the foot

`ProfileFrame` (`p`, `offset`, `facing`) already carries the mitre. Today's `mitre()` returns `d₁ + d₂` for a square
nook. It becomes the general mitre of two unit low-side normals:

```
m(n₁, n₂) = (n₁ + n₂) / (1 + n₁·n₂)          so that  m·n₁ = m·n₂ = 1
```

That gives `d₁ + d₂` for a square nook (`n₁·n₂ = 0`, unchanged bit for bit, so WP3's corners do not move), `n` for
a straight chamfer, `(n_axis + n)/(1 + 1/√2)` for both 135° and 225° junctions, and `n₁ + n₂` for a 90° apex. A row
at offset `k ≤ 0` lies at `p + m·k`, so its depth behind **both** lines is exactly `−k` in real arithmetic. The
toe (`k = 0`) is `p` itself, bit for bit, as in the terrain plan. `facing = normalize(n₁ + n₂)`, and beside a ramp
the frame stays unmitred (WP3 as-built deviation 4; D-7 makes it unreachable for cuts).

- **The profile at a cut cell's centre** (`X`'s centre, a dual corner shared by the dual cells at `P₁` and `P₂`) has
  frame `(centre(X), n, n)`, jitter keyed by that point, and the **cut's levels**: `la = level(X)` and
  `lb = max(level(L₁), level(L₂))`. These come from the nine cells, so both dual cells build it alike. It is built
  for the whole cut run. A dual cell whose own threshold run is shorter emits the rows of that profile within its
  height range, sampled at its ends with `sample_profile_at_height`, so the column at `X`'s centre has the same row
  set in both dual cells (D-5).
- **The profile at a `P`'s centre** is used only by that dual cell. It has the junction's mitre. Its levels follow
  the cut's levels on the chamfer side, and `corner_levels`' rule (the lower high side) where an axis wall joins.
  **Verify** with T-S4 that the strips meeting at a run end share their union of row heights. If they do not, the
  axis half takes the cut's levels.
- **Setback.** `lb ≥ 0` (D-1 condition 3 makes at least one low side ground), so every chamfer has setback
  `FOOT_WIDTH`, and every canonical row is behind the foot by `0.22 − 0.06 = 0.16` or more. The jitter amplitude
  premise (T-A2) is unchanged.

### D-4. Floors: clipped by the rim-top line, sharing its vertices with the wall

The high floor at `H(t)` must stop at the chamfer's rim top. That is the line `n·x = n·P − (FOOT_WIDTH + RIM_WIDTH)`
when the rim is present (`la == tb`), else `n·x = n·P − FOOT_WIDTH`, as `floor_inset`. It crosses the dual cells at
`P₁`, `P₂` and `O` (§1.3).

1. A touched dual cell builds its effective region polygon as `main` does. Contour vertices on axis walls are inset
   by `floor_inset`, a junction centre is inset along its mitre, and a dual corner on a cut is placed at its exact
   position. The polygon is then clipped with `FloorPolygon::clip` against each rim-top half-plane of the cuts
   that touch the cell: at most two different lines, since a cell has at most one cut (D-1), and a dual cell's
   corners are four cells.
2. **Crossings are computed from the line, not interpolated.** Write the rim-top line as `dx·x + dy·y = c`, with
   `c` computed once per cut by one function (the foot's integer constant minus `√2` times the inset). It crosses
   an axis-aligned dual edge `x = e` at `y = (c − dx·e)·dy`, and `y = e` at `x = (c − dy·e)·dx`. The new helper
   `chamfer_rim_point(cut, axis, e)` computes it, and both dual cells on that edge, in any chunk, compute the same
   bits. `clip` already snaps axis-aligned crossings; the diagonal crossing gets this closed form instead.
3. **No T-junction.** The chamfer strip in a `P` dual cell gets a profile **column** at every point where the
   rim-top line crosses a dual edge between its two ends. The column's rim-top row is that same
   `chamfer_rim_point`, and its other rows are offset from it along `n`. The floor polygons insert the cut's
   rim-top anchors (the end profiles' rim-top rows, from the same function) when they lie on a clipped edge. The
   low floor's edge along the foot inserts each column's toe. So every floor vertex on a rim-top line or on a foot
   is a wall vertex bit for bit (T-S3). Within one cut the crossings are the band's two passages from the `P`
   cells into `O` (§1.3), so a strip has at most three columns.
4. Capacity: a region has at most 6 vertices, and two clips add one each, so the result stays within
   `FLOOR_POLYGON_CAPACITY` (12). The clipped polygons are convex, except the one-cut `V`'s 5-gon. That 5-gon is
   fanned from the corner diagonal to the nook, which sees all of it (checked in planning: every fan triangle has
   positive area). T-S3 checks the fan's area against the polygon's.

### D-5. Seams, stacked runs and the cut run

Three things are shared between dual cells: the profile at `X`'s centre, the rim-top crossings and anchors, and
the toes. Each is a pure function of `(X, C, cut run)` and the nine cells. A touched dual cell groups thresholds by
**effective case**, meaning the case index together with the cuts that touch the cell at each threshold, where
`main` grouped by case index alone. So a run never spans a change in the cuts. Stacked levels need no rule of their
own. At a threshold `t' < t` where `X` is not cut (`L₁` or `L₂` is not low there), the dual cells draw `main`'s
geometry at `t'`, so the part of `X` beyond the cut is drawn at the highest lower floor, which is below `X`'s
surface (W1). The terrain plan's §1.3 rule, that a profile is a property of its edge, extends to the cut. Four
full-cut centres lie on chunk seams of `showcase_canyon` (§1.5), so the unchanged `test_chunk_borders_are_watertight`
covers the shared column. The diagonal fixture adds a seam through a run of a stacked staircase (T-S4).

### D-6. Void diagonals return to the midpoint line (scoping decision)

A lone-low dual cell whose low corner is void, has no cut through it and no ramp corner draws the 45° cut through
its edge midpoints. That is the table row of the WP1 tree (`aaa5d450`, `MARCHING_CASES` cases 7, 11, 13, 14: high
region `NOT_x` reversed, segment midpoint to midpoint), with the void setback of 0.06 at both midpoints. The nook it
covers lies in the void cell, so W1 is untouched (T-B1 and T-B2 ignore void cells). The canyons get back their
straight look along the midpoint line, as on `main` before WP3. A run whose low side changes from void to ground
along its length steps by 0.354 where it changes: the ground part is cut (D-1) and the void part keeps the midpoint
line. This does not occur on the shipped maps (§1.5). **Rejected:** applying the full cut to void runs too. That
would be one uniform rule, but it widens every abyss canyon by `0.707` (two sides × 0.354) and moves the void-side
brink 0.354 further onto the high plateau, for no W1 gain. The rejected option stays in §11, so it can come back.

### D-7. Fallbacks: ramps and narrow plateaus

- **Ramps.** D-1 condition 4 keeps every cut's touched dual cells free of ramp corners, because their corners are
  cells of the 3×3 block. So R1 to R6, the ramp pass, `dual_floor_level_beside` (WP3 deviation 5) and the unmitred
  corner beside a ramp (deviation 4) are untouched. D-6 also excludes dual cells with a ramp corner, so a void nook
  beside a ramp stays square, as R3's rule expects. A run that approaches a ramp ends at the last cut whose block is
  free of ramps. Past it, the uncut step draws `main`'s half cut and square nook. That is a short toothed stretch
  beside the ramp, recorded in §11.
- **One-cell-wide diagonal ridge** (high cells `(i, i)` only; their shared corners are saddles). `O` is never
  interior, so there are no cuts, and the ridge keeps `main`'s half cuts, a chain of tiles joined at points. A cut
  would put both sides' feet on the ridge's centre line and draw nothing of it.
- **Two-cell-wide diagonal band.** `O` is a concave corner, not interior, so there are no cuts and the band stays
  toothed. With cuts, the two feet would lie `1/√2 = 0.707` apart and the rim tops `2·0.37 = 0.74` deep, which is
  more than the distance between them. Bands three cells wide or more are cut, and their drawn top is
  `1.414 − 0.74 = 0.67` wide.
- **One-cell plateau ends and rectangle corners:** D-1 conditions 2 and 3, so the half cut stays.

### D-8. The trade-off, in figures

**High ground drawn below its surface, per staircase step** (one cell along the diagonal, a run's interior). It is
the area between the simulation's boundary and the drawn rim top, with the rim top `FOOT_WIDTH + RIM_WIDTH = 0.37`
behind the foot. For a polygon offset inward by `w`, the band is `L·w`, plus `w²` per reflex corner and minus
`w²·tan(θ/2)` per convex turn `θ`.

| Option | Foot of a ground diagonal | Per step | Of which drawn at the low floor | Drawn inside a low cell |
|---|---|---:|---:|---:|
| (b) 45° through midpoints (WP1 tree) | `x + y = n + 1.5` | 0.523 | 0.125 − 0.125 (C cut, nook) | 0.125 (the nook, B-245) |
| (a) square nooks (`main`) | sawtooth | 0.780 | 0.125 | 0 |
| **(c) this plan** | `x + y = n + 1` | **1.023** | **0.500** | **0** |

On `showcase_canyon` that is about 24.6 cells of high ground on its two ground diagonals (24 cuts), against 18.7
under (a). WP0 measures the exact figure on the mesh. The void canyons go back to (b)'s figure (D-6).

**The brink check (the terrain plan's D-4, limit 0.2, today's maximum 0.077).** A body of terrain radius `r` on a
step cell `X` may stand at clearance 0 from both of `X`'s cliff edges. Its centre is then at local `(1 − r, 1 − r)`.
That is the deepest reachable point, because a body at a concave corner `V` stays `r` behind it. Its signed
distance beyond the foot is `(1 − 2r)/√2`. The drop is the cell's surface minus the drawn surface under the centre:
0 behind the rim top; down the rim chamfer (`RIM_DROP` over `RIM_WIDTH`); down the foot slope (`FOOT_RISE` over
`FOOT_WIDTH`); and the whole cliff, `CLIFF_LEVEL_HEIGHT` = 3.0, beyond the foot. The catalog's ground terrain radii
(`assets/catalog/units.ron`, terrain radius else collision radius, 28 archetypes):

| `r` | Archetypes | Distance beyond the foot | Drop under the centre |
|---:|---:|---:|---:|
| 0.3125 | 3 | +0.265 | **3.0** |
| 0.375 | 13 | +0.177 | **3.0** |
| 0.5 | 8 | 0.000 | **3.0** (on the toe) |
| 0.5625 | 1 | −0.088 | **2.89** (foot slope) |
| 0.75 | 1 | −0.354 | 0.022 (rim chamfer) |
| 0.875, 1.0 | 2 | ≤ −0.530 | 0 |

So for 25 of 28 ground archetypes the drop is above 0.2: such a unit is drawn standing over the low floor, a full
level below. The cell's own centre lies on the foot, so a unit standing in the middle of a step cell already hangs
over the cliff. The claim of §1.3 shows that no straight diagonal on the high side avoids this, and Q0136 (c)'s text
states it ("units on the high plateau stand up to half a cell over the drawn edge"). The plan treats it as follows:

- The 0.2 limit **stays** for every cell that is not cut. T-K checks this on the mesh, and stop rule 6 enforces it.
- In cut cells, the figure is **reported**, not limited: T-K prints the table above, measured from the mesh.
- The owner confirms the size through draft Q0139 (§13). Until then the plan builds (c) as answered.

**On the low side**, no unit is cut by rock (W1). A low unit pressed against a step's outer corner `C` stands
`0.707` from the drawn foot, where today it touches it.

**Picking** (`picking.rs`) raycasts the cell grid at the simulation's heights, not the mesh, so its goldens do not
move. On the low half of a cut cell, a ray from the RTS camera meets `X`'s simulation surface before it meets the
drawn floor, so a click there picks a point about `3.0 / tan 58° = 1.9` world units nearer the camera than the
floor the player sees. That is the same mismatch the nook had under (b), but larger. It is recorded in §11 and needs
no code here.

### D-9. Cost and allocation

The mesher runs on chunk rebuilds, not every frame. A touched dual cell reads its 4×4 block once into a stack
array, `[[i32; 4]; 4]` plus a ramp mask: 16 `surface_class` lookups instead of 4. That happens only for dual cells
whose 2×2 corners hold a lone-high, lone-low, saddle or straight case, so flat ground does not pay. Each threshold
then evaluates at most 16 `(cell, corner)` predicates on that array. `EffectiveCase` and `FloorPolygon` are fixed
size on the stack, so the change adds no heap allocation. The existing `Vec`s of `wall_profile_rows` and
`emit_wall_strip` are the rebuild path's and are unchanged. A `// PERFORMANCE RATIONALE:` block on the 4×4 read
states this (charter §2.3). `sync_steady_state_tests` and `sync_allocation_count_tests` are not affected (no system
changes) and are not re-run beyond the gate. WP2 records `terrain_tests::test_incremental_rebuild_equals_full_rebuild`'s
time before and after. A slowdown above 2× of the full `showcase_canyon` build is a stop (§9).

---

## 4. Tests

Every new test is written in WP0 and fails on `main` for the stated reason, unless it is marked as a guard. Test
names are final unless an amendment changes them.

### 4.0 Shared support

`crates/client/tests/support/terrain_mesh.rs` gains:

- `diagonal_fixture()`: a 64×48 map with one example of each row of D-2's table, all at levels 0 to 2 with abyss
  where named:
  1. A long ground staircase run with both ends on straight walls.
  2. A run ending at a concave corner (the 225° junction).
  3. A one-step notch.
  4. An isolated concave corner, ground.
  5. An isolated concave corner, void.
  6. A rectangle.
  7. A one-cell and a two-cell diagonal ridge, and a three-cell diagonal band.
  8. A diagonal low channel between two plateaus (saddles).
  9. A void canyon.
  10. A run whose low side changes from void to ground.
  11. A two-level stacked staircase, 0/1/2.
  12. A run passing within one cell of a ramp.
  13. Two runs meeting at a wall point (the 90° apex).
  14. A run crossing the chunk seam `x = 15.5` with a cut cell's centre on it.
- `diagonal_runs(map) -> Vec<Run>`: an **independent** re-implementation of D-1, written from this plan and not
  calling the production predicate. A run is a maximal chain of full cuts at one threshold, linked through shared
  ground concave corners. It records the cuts, the foot line `n·x = c` (computed in `f64` from integer corners),
  the cut levels and the run's end kinds. The same module gets `void_runs(map)`: chains of void concave corners
  and their convex neighbours, with the midpoint line.

### 4.1 CPU tests

**T-S1 (integration, new `crates/client/tests/diagonal_cliff_tests.rs`): `diagonal_runs_are_straight_<map>`** for
`showcase_canyon`, `default_arena` (no runs; it asserts there are none) and the diagonal fixture. For each run of
`diagonal_runs`:

- **Corridor `K`:** the points whose position along the run lies within the run's interval shrunk by ½ cell at each
  end, which excludes the junctions, and whose depth `n·x − c` lies in `[−1, 1]`. The test takes every vertex of
  every non-horizontal triangle of `MapMesh` whose three vertices lie in `K` and between `H(lb)` and `H(la)`.
- **The measure, chamfer deviation:**
  - *foot:* every vertex at `y = H(lb)` has `|n·v − c| ≤ τ`;
  - *rim top:* every vertex at `y = H(t)` (rim present) has `|n·v − (c − FOOT_WIDTH − RIM_WIDTH)| ≤ τ`;
  - *face:* every vertex in between lies in `[c − FOOT_WIDTH − RIM_WIDTH − τ, c + τ]`, and every canonical row (a
    vertex with a horizontal normal) has `|n·v − (c − FOOT_WIDTH)| ≤ WALL_JITTER_AMPLITUDE + τ`;
  - *continuity:* the foot vertices' positions along the line leave no gap wider than `1/√2 + τ` (the largest
    column spacing, D-4) across the corridor's interval.
- **Void runs** (`void_runs`) are checked the same way against the midpoint line moved by the void setback:
  - foot at `c_mid − WALL_JITTER_AMPLITUDE/√2` (the bottom rows at `ABYSS_WALL_BOTTOM_Y`);
  - rim top at `c_mid − (WALL_JITTER_AMPLITUDE + RIM_WIDTH)/√2`;
  - the same continuity bound.
- **Tolerance τ, derived:** a vertex coordinate is at most a few `f32` operations on values below `M = max(width,
  height)`. So its projection carries at most `16·ulp(M)`, with `ulp(v) = 2^(⌊log₂ v⌋ − 23)`, the T-B figure: for a
  64-cell map `τ = 1.22e-4`. The line constant is exact in `f64`. The test asserts its premise, that every vertex
  lies within `[0, M]`.
- **Red on `main`:** the sawtooth's axis-wall toes lie at depths from 0 to `+0.707` in the corridor, so the foot
  assertion fails on every ground run. The void runs' square nooks put bottom rows on axis lines, so the void
  assertion fails too.

**T-S2 (unit, `mesher.rs` `#[cfg(test)]`): `full_cut_follows_the_block`.** A table of 3×3 blocks against the
production predicate, with the expected result and reason for each:

- a run cell (two ground `V`s);
- a run end (one `V`, one straight);
- a rectangle corner;
- a void-only run;
- an `O` that is not interior (the 1- and 2-wide ridges);
- a ramp in each of the nine positions;
- a saddle `K`;
- levels that make the cut run `max(L₁, L₂) < t ≤ level(X)`.

It also checks **one cut per cell**: no cell of the fixture has two cuts. And it checks **no cut through a
saddle**: every `P` of every cut has three high cells. It is red on `main` because the predicate does not exist
there; WP0 writes it against a stub that returns `false`, so it compiles and fails.

**T-A3 (unit, `mesher.rs`): `junction_rows_stay_behind_both_lines`.** It extends T-A to the mitre of D-3. It sweeps
the normal pairs: straight `(n, n)`, 135° and 225° junctions, the square nook, and the 90° apex. For each pair it
takes the level and run sweep of T-A (ground and void low corners) and 64 points. For every row and both lines it
asserts `n_i·(row − p) ≤ 4·ulp(M)`, evaluated in `f64` from the `f32` row. For a row other than the toe on a ground
side it asserts `≤ −(FOOT_WIDTH − WALL_JITTER_AMPLITUDE) + 4·ulp(M)`, that is, behind by 0.16. **Tolerance,
derived:** `p + m·k` is one multiply and one add per component on values below `M`, so its rounding is at most
`2·ulp(M)` per component, and the projection onto a unit normal adds at most `√2` times that. The axis-only
pairs keep T-A's exact argument. It also asserts that the toe equals `p` bit for bit. For the square-nook pair it asserts `m == d₁ + d₂` bit for bit, so WP3's
corners do not move. Red on `main`: no general mitre.

**T-S3 (integration, `diagonal_cliff_tests.rs`): `chamfer_floors_and_walls_share_their_edges_<map>`.** For each cut,
it takes every floor vertex within `τ` of a rim-top line or a foot line inside the cut's band and asserts that it is
also a wall vertex, bit for bit, so there is no T-junction (D-4). For every touched dual cell it asserts that the
area of its emitted fan equals the area of its clipped region within `τ·perimeter`. Red on `main`: there are no
chamfers, so it fails on the first run's missing rim-top line.

**T-S4 (integration, `diagonal_cliff_tests.rs`): `chunk_seams_through_a_run_are_watertight`.** This is
`terrain_tests::test_chunk_borders_are_watertight`'s comparison on the diagonal fixture, at every chunk seam. The
fixture's run 14 puts a cut centre on `x = 15.5`, and run 11 stacks two levels across the seam. Red on `main`: it is
not red, because `main` is watertight. **It is a guard** that must stay green through WP2.

**T-K (integration, `diagonal_cliff_tests.rs`): `brink_drop_under_a_body_is_bounded_<map>`.** This is a guard, and
it reports the figures of D-8. It reads every ground archetype's terrain radius (terrain radius, else collision
radius) from the real catalog through the runtime loader, as `runtime_catalog_tests.rs` does (charter §3.3, C6, no
slug named). For each distinct radius `r`, and each walkable plateau cell of `showcase_canyon` and the fixture, it
samples centres on a 1/16 lattice that keep clearance `r` from every cliff edge of the cell (an edge to a
different-level, non-ramp neighbour, using the simulation's rule, not the mesh). The drop is the cell's level
height minus `MapMesh::top_at` under the centre.

- It asserts a drop of at most 0.2 in every cell that `diagonal_runs` does not cut.
- In cut cells it asserts a drop of at most `CLIFF_LEVEL_HEIGHT·(level(X) − lb)`.
- It prints the per-radius maximum in cut and uncut cells.

It passes on `main` (uncut maximum 0.077). WP2 must keep the uncut bound and report the cut figures. The test lives
in `client` because `client` may read the catalog at run time; the `sim_*` crates are not touched.

**T-B1, T-B2 (`cliff_boundary_tests.rs`, unchanged code):** they gain `..._diagonal_fixture` functions only.
Everything else stays as it is: the four maps, `τ`, `ε`, and the corner/profile classes. Under (c) both must
pass on all five maps. The nook classification stays, and it now catches any chamfer that strays into a low cell's
corner triangle.

**T-C, unchanged files that must stay green:**

- `terrain_tests.rs`: the 4×4 counts (only void border walls and rectangle corners, so nothing is cut and nothing
  reverts), heights, the seams on `showcase_canyon` (four cut centres on seams), winding, unit normals,
  incremental rebuild and capacity reuse;
- `ramp_geometry_tests.rs` T0 to T3;
- `cliff_contact_gpu_tests.rs` G-1 (its wall `x = 26`, row 31, is the rectangular central plateau, untouched);
- `mesher.rs` T-A and T-A2;
- `smog_golden_tests.rs` (it reads no mesh).

### 4.2 Not tested on the GPU

Straightness and W1 are geometric properties of the CPU mesh. The real-shader path is unchanged, and G-1 and the
review capture cover it. No new GPU test is added. The brink figure is shown on the real shaders in the review
capture instead (§5.2).

---

## 5. Goldens and the owner's review capture

No golden is re-baselined until its package's review capture exists under `~/scratch/straight-diagonals/review/`,
and the re-record commit names that capture. If the owner rejects the look, the package's commits are reverted,
not patched over.

### 5.1 Which goldens move, and why

| Golden | Moves? | Reason and record |
|---|---|---|
| `mesher_golden_tests.rs`: `showcase_canyon` and synthetic full-mesh and ramp-free chunk hashes | **yes, twice** | WP1: the void lone-low dual cells go back to the 45° midpoint cut (D-6; 86 on `showcase_canyon`). WP2: the full cuts (D-1 to D-4; 24 on `showcase_canyon`, the synthetic map's count from WP0). Each re-record extends the test module's `# Invariants` history: "re-recorded at `<sha>`, plan `2026-12-01-straight-diagonal-cliffs` WP1: void concave corners drawn through the midpoints again (D-6)", and the same for WP2: "ground diagonals drawn as straight chamfers through the low cells' corners (Q0136 (c))". |
| `mesher_golden_tests.rs`: `default_arena` hashes | **no** | no concave corner and no run (§1.5). A change is a stop. |
| pick hashes, hit counts, texture-array hash | no | the picker reads the grid. A change is a stop. |
| `terrain_tests` 4×4 counts | no | a change is a stop |
| `smog_golden_tests`, effect stills, `render_pool_gpu_tests`, showcase self-comparisons | no | they read no terrain mesh, or compare two renders of one tree |
| `terrain_tests::test_terrain_preview_renders` | thresholds only | must pass; its PNGs feed the review capture |

### 5.2 Review capture

Under `~/scratch/straight-diagonals/review/`, with the same poses and layout as
`~/scratch/terrain-indicators/review/wp3/`. There are four columns:

| Column | Tree | Source |
|---|---|---|
| `main_before` | `cbd8a8e4` (pre-terrain-plan production code) | copied from `~/scratch/terrain-indicators/review/wp3/main/` |
| `wp1` | `aaa5d450` (45° nooks, set back) | copied from `.../wp3/wp1/` |
| `main` | `0c16a3a9` (WP3, square nooks) | copied from `.../wp3/wp3/`: `git diff --stat 6c47fc4d 0c16a3a9 -- crates/client/src crates/client_diagnostics/src assets` is empty (checked while planning), so WP3's renders are `main`'s |
| `diagonals` | this plan's WP1 tree (`wp1/`), then its WP2 tree (`wp2/`) | rendered fresh |

The copies are named as copies in `README.txt`, with their commits. The fresh column uses the same commands as the
terrain plan's `run_visuals.sh` and `run_wp3_gpu.sh`, so the poses match pixel for pixel. Every GPU command runs
once per lock:

```
WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.json with-gpu-lock <command>
```

The release builds go into `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, and the large outputs go
under `~/scratch/straight-diagonals/`.

Views, rows of `contact_sheet.png` (`montage`, as in the terrain plan's `contact_sheet.sh`):

1. `staircase_closeup_p0_base.png`, `staircase_closeup_overview.png` (the two ground diagonals);
2. `preview_p0_base.png`, `preview_overview.png` (the canyons are visible in the overview: D-6);
3. `take_terrain_f200.png`;
4. **new:** `brink_<r>.png` for `r` = 0.3125 and 0.5. A ground unit of that radius, staged by property (the local
   player's ground archetype with the smallest drawn radius equal to `r` and with media, never by slug), stands at
   the outer corner of a cut cell, and the same unit stands at the cell's centre. These are rendered by a review
   child, `diagonal_cliff_review_gpu_tests.rs`. It is a separate Gpu target with an ignored parent, as the terrain
   plan's `air_indicator_review_gpu_tests.rs`, so the gate never runs it by default. The `main` column of this row
   is rendered fresh from a `main` worktree with the same child added on a scratch branch that is never merged. If
   that is impractical, the row shows the `diagonals` column only, and `README.txt` says so.
5. **new:** `straightness_overlay.png`: a top-down plot of `showcase_canyon`'s and the fixture's wall vertices,
   coloured by T-S1's chamfer deviation, for the WP2 tree. Ground runs and void runs are on separate panels.

`README.txt` holds:

- what each image shows and which decision it concerns;
- the commits of each column;
- the figures: cuts per map, high ground per step and per map (D-8), T-K's per-radius drops in cut and uncut cells,
  and T-S1's largest chamfer deviation per run.

The owner reviews the WP2 sheet and answers Q0139 from it if it is filed.

---

## 6. Proof that the simulation does not change

1. **No file changes** under `crates/sim_types`, `crates/sim_map`, `crates/sim_core`, `crates/sim_fixtures` or
   `assets/`. Acceptance runs `git diff --stat main -- crates/sim_* assets` on the final tree, and it must print
   nothing. A change there is stop rule 1.
2. **No data path from the mesh to the simulation.** The mesher is in `client::terrain`. Its output, `Mesh`
   buffers, feeds only rendering. The picker reads `GameMap` cells and their simulation heights (pick goldens
   unchanged, §5.1), and commands go through `PlayerCommand` (charter §3.2). The dependency direction (`client` →
   `sim_*`, check C1) makes a reverse path impossible to compile.
3. **Therefore the golden replays, checksums and throughput figures are not re-run** by this plan: nothing they
   hash or time changed. The verifier's `cargo gate package` selects by changed paths (`crates/client/**`, `docs/**`)
   and runs what the catalog says. If it selects the replays, they must pass unchanged.

---

## 7. Acceptance

1. T-S1 (three maps), T-S2, T-A3, T-S3 and T-S4 are green, and T-K is green with its figures in the evidence file.
2. T-B1 and T-B2 are green on all five maps with the derived `τ` and `ε`. T-A, T-A2 and every T-C test are green with
   no edit to their files beyond the new fixture functions in `cliff_boundary_tests.rs`.
3. The mesher golden hashes are re-recorded only as §5.1 says, each after its review capture. `default_arena`'s
   hashes, the pick hashes and counts, and every other golden are identical.
4. §6.1's diff is empty.
5. The terrain plan's scratch mesher check (`~/scratch/terrain-indicators/mesher_check/`), re-run on the final tree,
   still counts 0 rows on the low side of their edge. The chamfer profiles are checked against their own line by
   T-A3 and T-S1.
6. `cargo gate package` is green on the final tree, run by the verifier agent (charter §4).
7. Records:
   - `DESIGN.md` §4: B-246 (§12), and B-245's evidence column, which now cites this plan as the look it ships with;
   - plan 21b §5.3: a superseded note on the "45° cuts … straight 45° cliff" sentence;
   - the terrain plan: an amendment pointing here, which records that its D-3 (a) is replaced on diagonals and void
     nooks;
   - the evidence file `docs/evidence/2026-12-01-straight-diagonal-cliffs.md`;
   - this plan's `## As built`;
   - the README row.

---

## 8. Work packages

One package (crate `client`, plus records) on branch `straight-diagonals` in its own worktree, with
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/straight-diagonals`. Large outputs go under
`~/scratch/straight-diagonals/`. WP1 is small and independent of WP2, so the owner can keep one and drop the other.

**WP0: measurements and red tests.**
1. Port the scratch analysis to a scratch Rust check (`~/scratch/straight-diagonals/mesher_check/`, never
   committed). It calls the client's `dual_corner_levels` and counts, per shipped map and on the synthetic map, the
   rows of §1.5's table, so the planning figures become measured ones.
2. Add `diagonal_fixture`, `diagonal_runs` and `void_runs` to `support/terrain_mesh.rs`, and the stub predicate in
   `mesher.rs`: `pub(crate) fn full_cut(...) -> bool { false }`, documented as the WP0 stub, with no TODO marker
   (charter §1.1). T-S2 is red against it.
3. Write T-S1 to T-S4, T-A3, T-K and the `..._diagonal_fixture` T-B functions. Add the `suites.ron` entries:
   `client/diagonal_cliff_tests` is a CPU class with triggers on `crates/client/src/terrain/**` (**verify** the
   rule for CPU files), and `client/diagonal_cliff_review_gpu_tests` is Gpu. Run each new target alone and record
   its red output. T-K and T-S4 pass as guards. Never run a workspace test or `cargo gate`.
4. Evidence §1: the figures and red outputs.

**WP1: void diagonals return to the midpoint line (D-6).**
1. The void row of the lone-low cases: the 45° segment and the `NOT_x` high region of `aaa5d450`, selected when the
   lone low corner's level is −1 and the dual cell has no ramp corner. Update the module documentation's
   **Corners** paragraph.
2. Green: T-S1 on the void runs, T-B1 and T-B2 on five maps, and T-C unchanged (the 4×4 counts and the seams in
   particular).
3. Review capture §5.2, `wp1/` column.
4. Then re-record the mesher golden hashes (`showcase_canyon`, synthetic) in their own commit.

**WP2: full cuts (D-1 to D-5, D-7, D-9).**
1. `full_cut` (replacing the stub), the 4×4 block read with its performance rationale, `EffectiveCase` and the
   grouping by effective case, the general mitre `m(n₁, n₂)` in `mitre()`, the cut-centre profile over the cut run,
   the junction profiles, the floor clip with `chamfer_rim_point`, the strip columns, and the toe and anchor
   insertion. Update the module documentation:
   - W1's **Corners** paragraph states the full cut and its fallbacks;
   - a new **Diagonals** paragraph states the predicate, the 3×3 block and the shared functions;
   - the marching table's comment says which cases an effective case overrides.

   Split helpers so that every function stays within 100 counted lines (charter §2.4).
2. Green: T-S1 (all), T-S2, T-A3 and T-S3. Still green: T-S4, T-K's uncut bound, T-B1 and T-B2 (five maps), T-A,
   T-A2, G-1 (radv, through its harness) and T-C. Record the rebuild time (D-9).
3. Review capture §5.2, the `wp2/` column, the brink row and the overlay.
4. Then the second mesher golden re-record, in its own commit.

**WP3: records.** Everything listed in §7.7. The hand-off follows `cargo gate quick` and the targets above, then
the verifier runs `cargo gate package`.

---

## 9. Stop rules

Stop and report to the orchestrator, with the evidence, when:

1. any file under `crates/sim_*` or `assets/` would change;
2. `default_arena`'s mesher hashes, the pick hashes and counts, the 4×4 count fixture, `smog_golden_tests`, an
   effect still or a showcase self-comparison changes;
3. T-S1 needs a tolerance above the derived `τ`, T-B one above `τ` or `ε`, or T-S3 finds a T-junction that needs a
   tolerance;
4. a chunk seam or stacked run stops being watertight (T-S4, `terrain_tests` seams, ramp T3), or T-S4 shows that
   the shared column at a cut's centre cannot match without per-dual-cell knowledge beyond the 4×4 block;
5. a dual cell with a ramp corner changes, or `dual_floor_level_beside` needs a change;
6. T-K finds a drop above 0.2 in a cell that is **not** cut, or above the cliff height in a cut cell;
7. the full `showcase_canyon` mesh build becomes more than 2× slower (D-9), or a new path allocates per frame;
8. a GPU child cannot get the physical GPU or a real shader fails to load. Fail loudly (charter §1.2) and never fall
   back silently;
9. the review capture shows a look that departs from "straight 45° diagonal through the low cells' corners" on a
   shipped map. The orchestrator then asks the owner before any re-record.

---

## 10. Files

| File | Change | WP |
|---|---|---|
| `crates/client/src/terrain/mesher.rs` | WP0: the stub `full_cut`, T-S2, T-A3. WP1: the void lone-low row (D-6). WP2: the predicate, the 4×4 read, `EffectiveCase`, grouping, the general mitre, cut and junction profiles, the floor clip with `chamfer_rim_point`, strip columns; module documentation | 0, 1, 2 |
| `crates/client/tests/support/terrain_mesh.rs` | `diagonal_fixture`, `diagonal_runs`, `void_runs` | 0 |
| `crates/client/tests/diagonal_cliff_tests.rs` (new) | T-S1, T-S3, T-S4, T-K | 0 |
| `crates/client/tests/diagonal_cliff_review_gpu_tests.rs` (new) | the brink review child (ignored parent) | 0 |
| `crates/client/tests/cliff_boundary_tests.rs` | `..._diagonal_fixture` T-B functions | 0 |
| `crates/client/tests/mesher_golden_tests.rs` | golden constants and history | 1, 2 |
| `crates/gate/suites.ron` | the two new targets | 0 |
| `DESIGN.md`, `docs/plans/21b-plan-map-editor.md`, `docs/plans/2026-11-30-terrain-and-air-indicators.md`, `docs/evidence/2026-12-01-straight-diagonal-cliffs.md`, this plan, `docs/plans/README.md` | records | 0, 3 |

---

## 11. Out of scope and recorded decisions

- **Void diagonals with the full cut** (D-6). This is rejected for now and can be brought back by one predicate
  change, condition 3's "ground".
- **Toothed stretches beside ramps and on two-cell diagonal bands** (D-7). Both fall back to `main`'s drawing. A
  ramp-aware chamfer would need the ramp pass to share the chamfer's lines (R1 to R6), and a two-cell band cannot
  hold two rim bands. No shipped map has either.
- **A shallower chamfer profile** (setback 0.06 and no foot on chamfers, which would cut the band from 0.37 to 0.21).
  This is rejected. It changes the cliff's look between axis walls and chamfers, and the brink drop stays 3.0 for
  `r ≤ 0.5`, because the centre still lies beyond the foot.
- **Moving drawn units up onto the drawn surface.** This is rejected. The client would draw units where the
  simulation does not hold them (charter §3.2).
- **Picking on the drawn mesh** (D-8). The picker stays on the grid. A mesh-based picker is a separate change with
  its own goldens.
- **Diagonals at other angles** (1:2 staircases and so on). The predicate's condition 3 needs a unit step, so other
  slopes keep `main`'s drawing. A general "straight line through the concave corners" rule would need a run
  detector over unbounded windows.

---

## 12. Bug row

For `DESIGN.md` §4. The number is provisional, next free at merge.

```
| B-246 | Since plan `2026-11-30-terrain-and-air-indicators` WP3 (`6c47fc4d`, Q0136's default (a)), a 45° staircase cliff draws as a sawtooth of 45° teeth and square nooks (`MARCHING_CASES` cases 7, 11, 13, 14 squared), not the straight diagonal of plan 21b §5.3; the owner chose straight diagonals through the low cells' corners (Q0136 (c)). The void-side diagonals (the abyss canyons of `showcase_canyon`) are squared too, with no walkable cell beside them. Found by plan `2026-12-01-straight-diagonal-cliffs` §1 (number provisional, next free at merge) | fixed by that plan: WP1 (void diagonals through the midpoints again, D-6), WP2 (ground diagonals as straight chamfers on the high side, D-1 to D-5) |
```

---

## 13. Owner question (filed as [Q0139](../questions/closed/0139-diagonal-cliff-overhang.md))

Not filed by this commit. Filing it is the orchestrator's call, and the default is what WP2 builds.

```
# Q0139: Straight diagonal cliffs draw high-ground units hanging over the cliff. Is that size acceptable?

- **Asked:** 2026-12-01
- **Blocking:** no
- **Default until answered:** (a) keep it; plan 2026-12-01-straight-diagonal-cliffs builds option (c) of Q0136 as
  answered

## Question

You chose straight 45° diagonal cliffs drawn through the low cells' corners (Q0136 (c)). Units on the low ground
are never drawn inside rock. The cost falls on the high side. The straight line runs through the middle of every
high step cell, so the outer half of each step is drawn as low floor, a full cliff level (3 world units) below
where the simulation holds units. A ground unit standing in the middle of such a cell, or at its outer corner, is
drawn hanging over the cliff edge. That is 25 of the 28 ground unit types: every type with a radius up to 0.56. The
other cliffs keep the 0.2 limit the terrain plan set (today 0.077). The review capture
`~/scratch/straight-diagonals/review/contact_sheet.png` (rows `brink_*`) shows a small unit at the corner and at the
centre of a step cell.

## Options

- **(a) Keep it (default).** The straight look as answered. The overhang is recorded as a sanctioned deviation of
  the drawn terrain.
- **(b) Square inner corners after all** (Q0136 (a), what `main` draws today): no overhang beyond 0.08, toothed
  diagonals.
- **(c) The 45° cut through the midpoints** (Q0136 (b)): straight diagonals half a cell further out. Units on the
  high side overhang by less, and units in the low nooks are drawn up to 0.2 inside the rock.

Recommendation: (a), since it is what you chose and the alternatives are the two looks you turned down; (b) if
units floating on diagonal plateaus look wrong in the capture.

## Answer
```

---

## Amendment 1 (orchestrator, 2026-11-27): T-K's convex half-cut quadrants are reported, not limited; B-250

**Finding.** Stop rule 6 fired on `main` itself. The plan said T-K passes on `main` with an uncut maximum of 0.077.
Sampled as written, it does not. At every convex corner whose low side is ground, a high-ground body at clearance 0
from both edges stands over the foot of `main`'s 45° half cut: 2.84 below its plateau for radius 0.3125, and 5.84 on
a two-level corner. This plan does not touch that drawing; the 0.077 figure came from the terrain plan's D-4 check,
which sampled only the straight brink.

**Decision.**
- T-K limits every uncut sample to 0.2 (largest 0.1987; 0.160 on `main`).
- T-K reports the convex half-cut quadrants. Their figures are identical on `main` and on this plan's tree.
- The pre-existing overhang at convex corners is registered as **B-250** in `DESIGN.md` §4. It is a presentation
  bug: units at a convex cliff corner on high ground are drawn hanging over the cut. It sits with Q0139, whose answer
  covers the same trade-off for cut cells. Its fix (for example, a rounded convex corner kept on the high side) is
  planned after Q0139 is answered.
- This is a correction of the plan's premise, not a change to any limit or constant.

## As built

Built on branch `diagonal-cliffs` (worktree `.claude/worktrees/diagonal-cliffs`, target
`~/cargo-target/diagonal-cliffs`), on `main` at `b2ba4621`. All figures are in the evidence file
[`2026-12-01-straight-diagonal-cliffs`](../evidence/2026-12-01-straight-diagonal-cliffs.md). The review capture is
`~/scratch/straight-diagonals/review/` (`contact_sheet.png`, `contact_sheet_wp1.png`, `README.txt`). Q0139 is filed and
open; its default (a) is what WP2 builds.

| Package | Commits | What |
|---|---|---|
| WP0 | `1c3b1e96` | The diagonal fixture, the independent D-1 analysis (`diagonal_cuts`, `diagonal_runs`, `void_runs`), T-S1 to T-S4, T-A3, T-K, the fixture's T-B functions, the review child, the `suites.ron` entry; stubs `full_cut` and `chamfer_mitre` |
| WP1 | `a786f902`, `ba9c159f` (golden re-record) | `VOID_NOOK_CASES` and `DualCell::marching_case` (D-6) |
| WP2 | `1fe78950`, `058435c4` (cheaper cut reads), `8649ce2d` (golden re-record) | module `terrain/mesher/diagonal.rs`: `full_cut`, `Cut`, `DualCuts` (4×4 read), `RunKey` (effective case), the side runs, low floors with toes, the `O` clip with closed-form crossings, anchors and the apex, the column chain; `chamfer_mitre`; `emit_dual_cell` split into `emit_marching_run` |
| WP3 | this commit | records |

Green: T-S1 on three maps, T-S2, T-A3, T-S3, T-S4, T-K, T-B1 and T-B2 on five maps, T-A, T-A2, G-1 on radv. Green and
unchanged: `terrain_tests` (the 4×4 counts, the seams, incremental rebuild), `ramp_geometry_tests`,
`smog_golden_tests`, `round2_visual_tests`, `effect_slice_gpu_tests`. The mesher's pick hashes, hit counts,
`default_arena`'s hashes and the texture-array hash never moved. No file under `crates/sim_*` or `assets/` changed.
The terrain plan's scratch mesher check still counts 0 rows on the low side of their edge.

Deviations, each recorded in its commit and in the evidence file:

1. **T-K reports the convex half-cut quadrants** (§4.1). On `main` a body at any convex corner whose low side is
   ground stands over the 45° half cut's foot (2.84 below its plateau for `r = 0.3125`), so T-K as written could not
   pass on `main`. It holds every other uncut sample to 0.2 and reports those quadrants, which this plan does not
   change. The sampling rule's "every cliff edge" is every cliff edge in the cell's 3×3 block (the simulation's walls
   are cell edges), so a body keeps its radius from a concave corner `V` of a neighbour.
2. **T-S1's corridor reaches half a cell beyond the line**, not one, so the opposite wall of a one-cell diagonal
   channel (fixture row 8, `1/√2` beyond) stays out; and **a void run's gap bound is `1/√2 + √2·0.06`**, derived from
   the void setback along each midpoint's own axis.
3. **T-S2 is split**: the 3×3 table is the unit test; the fixture checks (one cut per cell, no foot end at a saddle,
   agreement with the analysis) are `full_cut_holds_once_per_cell_and_never_through_a_saddle` in
   `diagonal_cliff_tests.rs`, since the fixture lives in the integration tests' support. T-S3 also asserts that the
   rim-top line carries a floor vertex, so it is red on `main` as §4.1 says.
4. **The `O` dual cell emits the wall between the crossing columns** (D-4, D-5): the centre column once, so a cut
   centre on a chunk seam has one vertex per dual cell round it, as the unchanged seam test's multiset comparison
   needs. Crossing columns exist at every cut but the apex's, at the cut run's top.
5. **Flat dual cells read the block behind a filter** (D-9): a flat dual cell can be a cut's `O`. Build cost 1.20× on
   `showcase_canyon`.
6. **The fixture's row 10 sits one cell east**, off the seam `x = 31.5`, where abyss beside two plateau levels makes
   `main` fail the seam comparison for a reason unrelated to diagonals.
7. **The `main` brink row** is rendered from this plan's WP1 tree (`a786f902`), whose ground diagonals are `main`'s,
   instead of a scratch branch off `main`.
8. **The module is a submodule** `terrain/mesher/diagonal.rs`, not part of `mesher.rs`, to keep both readable.

## Amendment 2 (2026-11-30, diagonal walkability WP3): T-K's cut cells are bounded; the predicate lives in `sim_map`

Plan [`2026-12-02-diagonal-cliff-walkability`](2026-12-02-diagonal-cliff-walkability.md) (B-251, owner answer
[Q0139](../questions/closed/0139-diagonal-cliff-overhang.md)) clipped the simulation to the drawn diagonal:

- **D-1's predicate moved, unchanged, to `sim_map::diagonal`** (`DiagonalCut::of_block`, `GameMap::diagonal_cut`;
  WP1, merged `1c0f922c`). The mesher's `Cut` is built from it; this plan's mesher golden hashes did not move.
- **T-K is T-K′** (WP2, merged `e20a8b30`): a centre is sampled where the simulation admits a body, and the 0.2 limit
  now holds in cut cells too. The largest drop in a cut cell is 0.0219 (radius 0.3125), against 3.0 under §5.2's
  `brink_*` poses; figures in that plan's evidence §11.
- **The convex half-cut quadrants (Amendment 1, B-250)** are still reported, not limited. That plan's Amendment 3
  (WP4) bevels them in the simulation; B-250 stays open until its WP4b lands.

## Amendment 3 (2026-12-03, diagonal walkability WP4b): T-K's convex quadrants are limited; B-250 fixed

Plan [`2026-12-02-diagonal-cliff-walkability`](2026-12-02-diagonal-cliff-walkability.md) Amendments 3 and 4 (owner
answer [Q0146](../questions/closed/0146-convex-cliff-corner-walkability.md) (b)) bevel every convex plateau corner in the
simulation along the toe this plan's mesher draws (`MARCHING_CASES`' lone-high half cuts), the map's own corners
included (Q0172's default).

- **T-K″** (`brink_drop_at_bevels_where_the_simulation_admits_a_body_*`) holds the convex half-cut quadrants to the same
  0.2 limit as every other cell: on `showcase_canyon` the largest drop under an admitted centre there is 0 (0.16 before),
  and only a dual cell with a ramp corner is still reported (3.0 on the diagonal fixture; that plan's A3.10).
- **T-BD** (`the_simulation_bevels_where_the_mesher_cuts_*`) holds the simulation's bevels equal to the mesher's half
  cuts on all four maps.
- Amendment 1's B-250 is fixed by that plan's WP4b (`DESIGN.md` §4). No drawing changed: the mesher goldens, pick hashes
  and terrain counts are unchanged.

## Amendment 4 (2026-12-06, planning): every admitted ground body stands on the drawn surface (B-299; B-302)

**Why this plan.** B-299 is a drawing defect: the simulation is right and must not move. Everything it touches was
designed here: the profile frame and mitre (D-3), the floors and their vertices on the wall (D-4), the seams and
stacked runs (D-5), the cut's junctions and apex (D-2), and T-K, which became T-K′ (Amendment 2) and T-K″
(Amendment 3). The walkability plan [`2026-12-02-diagonal-cliff-walkability`](2026-12-02-diagonal-cliff-walkability.md)
moved the simulation and is not touched. The setback itself comes from the terrain plan
[`2026-11-30-terrain-and-air-indicators`](2026-11-30-terrain-and-air-indicators.md) D-1, which is closed. This plan
already owns its successor rules, so its premises are restated here. **No file under `crates/sim_*` or `assets/`
changes** (§6, stop rule A4-S1).

Written on branch `b299-plan` at `main` `9b5e8a3d`. The measurements below come from probes on that tree. The probe
patch, kept as evidence and never merged, is `~/scratch/b299-logs/plan-probe.diff`, with its test file
`plan-probe-diagonal_cliff_tests.rs`. The logs are `plan-classify.log` and `plan-probe-diag.log`. The implementation
agent that stopped on B-299 left `tk-before.log`, `tk-probe088.log`, `probe-sb.log`, `probe-088-64-all.log`,
`probe1.log` and `probe-hacks.diff` in the same directory. The probes swapped `edge_setback`'s ground value through an
environment variable (`B299_SB`) and set T-K′'s lattice the same way (`B299_LAT`).

### A4.1 Findings (verified)

The stopped agent made three claims. Each was rechecked. One more cause was found, and it explains two of the three.

**F1. The setback breaks T-K′ for any body with `r < √2·FOOT_WIDTH = 0.311`.** The profile (`wall_profile_rows`)
starts at the toe, on the edge. Its foot top is `s` behind the edge (`s = edge_setback`, 0.22 on a ground edge). The
canonical rows stand `s ± 0.06` behind it, the rim bottom is at `s`, and the rim top is at `s + RIM_WIDTH`. The drop
under a point at depth `d` is about 2.8 for `d < s` (foot and wall) and at most `RIM_DROP = 0.2` for `d ≥ s` (rim
chamfer, then floor). An admitted body's centre is at least `r` from every simulation wall. On a straight edge that
means `d ≥ r`. At a concave corner the mitre puts the rim bottom `s·|m|` from the corner, with `|m| = √2` for the
square nook, the largest mitre (135° and 225° junctions have `|m| = 1.082`, the straight chamfer 1). A body whose
centre is `r` from the corner is therefore over the foot unless `r ≥ √2·s`, that is `s ≤ r/√2`.
`0.3125/√2 = 0.221 ≥ 0.22` is why the smallest radius before larva held. For the larva and the egg, `r = 0.125`
needs `s ≤ 0.0884`.

`tk-before.log` (main): 2529, 2585 and 10439 centres fail on `showcase_canyon`, its bevels and the diagonal fixture,
up to 5.76 down. With `s = 0.088` (`plan-classify.log`, 16 per cell), `showcase_canyon` keeps 2 failing dual cells,
the diagonal fixture 3 and the bevel fixture 2, all from F2 and F3. Every straight wall, nook, chamfer and bevel
passes. Confirmed.

**F2. A profile without a rim has no row at its run's top (new; root cause of two of the claims).**
`wall_profile_rows` emits rows only strictly below `y_top` when `rim_present` is false (`y_k < top_bound − 1e-4`).
It emits no top row either. `emit_wall_strip` then samples that profile at the rim heights of the other end. Because
`sample_profile_at_height` returns `profile[0]` above its first row, the strip's top edge droops to the first
canonical row: 0.75 below `y_top` at that column. A rimless profile is drawn wherever an edge's high corner is
higher than the run's top (`la > tb`), so wherever a dual cell's threshold runs split. Three effects follow, and all
three were measured:

- **Three-way junctions** (the agent's claim 2). Take a straight contour whose two high corners differ, for example
  `levels [2, 1, 0, 0]` at `t = 1`. At the rimless end the strip's top is the 2.25 row. At the rimmed end it is the
  rim top. Between them the strip lies under the high cell `(la = tb)` near the centre, and the floor edge, inset by
  `s` at one end and by `s + 0.15` at the other, recedes into that cell. Examples are the bevel fixture's
  `(11,10)/(11,8)`, the diagonal fixture's `(11,30)/(26,15)` and `showcase_canyon`'s `(37,39)` (void lows). The drop
  is up to 0.35 at 64 per cell with `s = 0.088`.
- **Slivers seen from above** (the agent's claim 3, the border wedges). At a rimless end the 2.25 row's jitter can
  lie on the low side of the floor's inset vertex. A thin triangle between the floor edge and the strip's top edge
  is then left open. `top_at` finds nothing there: `showcase_canyon` `(26,0)`, `(37,63)`, `(63,37)`, `(0,26)` and the
  bevel fixture's `(11,8)`. These are on `main` at `s = 0.22` too: `tk-before.log` has `no terrain under (26.375,
  0.1875)`. They are not caused by the map border. The border only makes the low corners void.
- **Column cracks seen from the side.** One edge midpoint's column is drawn by the two dual cells that share the
  edge, and their run splits can differ. On the bevel fixture's column `x = 10.5, z ∈ (10.7, 11]`, the dual cell with
  one run `1..=2` has the jittered canonical row at `y = 3.0` (`z = 10.7934`). The dual cell with runs `1` and `2`
  has an unjittered bottom row at `3.0` (`z = 10.7800`), an extra `3.28` row, and no `3.0` row in the lower run
  (`zz_column_b299` in the probe). The wedge between them is open.

At 64 per cell, ramp dual cells add the same droop through `DualCell::centre_profile` (R6: rimless, all rows at the
centre). Examples are `showcase_canyon`'s `(26,8)`, `(26,12)`, `(31,26)`, `(34,26)`, `(38,52)`, `(38,56)` and
`(55,11)` (drop 0.3056), and `(30,30)`, `(30,34)`, `(34,30)` and `(34,34)` (void lows, 0.2394). These are masked at
`r ≥ 0.3125`.

These defects come from the dual cell's run split, not from the setback, and they predate B-299. They are
registered as **B-302** (§A4.9).

**F3. The 90° apex leaves a hole once `s + RIM_WIDTH < 1/(2√2) = 0.354` (new; it is an effect of the fix, not
pre-existing).** Two side cuts meeting at a point `P` (D-2's "different n" row; the diagonal fixture's
`(53,43)/(54,43)`) draw their rim tops with `has_crossing` false and `high_position` dropping the cut corners. The
premise in `diagonal.rs` is that the rim-top lines meet inside the dual cell at `O`. Their intersection is
`√2·(s + RIM_WIDTH)` from `P`, which is `0.523 > 0.5` at `s = 0.22`, so the premise held. At `s = 0.088` the
distance is `0.337`: the apex lies inside the dual cell at `P`, whose floor then has no vertices.
`plan-probe-diag.log` shows the `O` floor stopping at `z = 43.5` while the rim top reaches `43.663`. There are 110
failing centres at 64 per cell. The shipped maps have no 90° apex (D-2).

**What is not wrong.** The simulation's admission (wall contact and the segment predicate) agrees with the
geometry: every failure is a drawing defect under a correctly admitted centre. The cut cells' rule (D-7 of the
walkability plan) holds for any `s ≤ r/1.082`. The bevel's compressed profile (A3.1 there) puts its foot top at
`s/√2` behind the toe, so the half cut never limits `s`. Triangle counts barely move with `s`:
`showcase_canyon` has 23 102 triangles at both 0.22 and 0.088, the diagonal fixture 26 072 → 26 074. The debug
`MapMesh` build takes about 64 ms either way (`zz_size_b299`).

### A4.2 Design

**D-A1. The setback is derived from the catalog (charter §3.3).** A new `Copy` value `CliffShape` in
`client::terrain::mesher` holds `ground_setback` and `jitter`. It is built by
`CliffShape::for_bodies(r_min: f32)`:

```
ground_setback = min(FOOT_WIDTH, r_min / √2 − SETBACK_MARGIN)
jitter         = min(WALL_JITTER_AMPLITUDE, ground_setback)
void_setback   = jitter                      (as today: no row of any edge on its low side)
```

`r_min` is the smallest `terrain_radius` over the catalog's archetypes with `mover_type != Air` and
`shape == UnitSphere`. That is T-K′'s own `ground_radii` filter, read by property and never by slug, and it is
computed in the client (`CliffShape::for_units(&UnitCatalog)`), so `sim_core` does not change. Catalog validation
already guarantees `0 < terrain_radius` (`validate_terrain_radius`). `SETBACK_MARGIN` keeps the nook's worst centre
off the exact `RIM_DROP = BRINK_LIMIT` boundary. That centre is `r` from the corner, exactly at the rim bottom when
`s = r/√2`, where `f32` mesh rounding and the simulation's fixed-point admission can decide either way. The margin
is a named constant with a rationale: it starts at `1/256` world units, and WP0 measures the smallest margin that
keeps the nook's worst drop ≤ 0.2 at the brink samples of D-A5 and records it. For the shipped catalog,
`r_min = 0.125` (larva, egg) and `s = 0.0845`. Without larva and eggs it would be `0.3125`, and `s` would stay at
`FOOT_WIDTH = 0.22`.

`FOOT_WIDTH` and `WALL_JITTER_AMPLITUDE` remain as the *largest* values, the look the terrain plan chose. The shape
is threaded as one value:

- `build_chunk_mesh(map, shape, chunk_x, chunk_y, scratch)` → `emit_dual_cell` → `DualCell` (a `shape` field, set
  in `dual_cell_corners`). `edge_setback` becomes `CliffShape::setback(level_b, suppressed)`.
- `wall_profile_rows(frame, shape, …)`: the jitter amplitude is `shape.jitter`.
- `generate_wall_profile` gains `shape` (it is `pub`).
- `diagonal.rs`: `Cut::inset`, `Junction::floor_point` and every `FOOT_WIDTH` read take the cut's shape.
- `TerrainState` holds the shape, so the rebuild system reads it. `spawn_terrain` and `spawn_terrain_owned` take it.
- Callers that build a shape: the battle scene (from its `BattleDefinition`'s units catalog), the editor (from
  `CatalogResource`), `terrain_preview` (it loads `catalog/units.ron` with the factions catalog through the same
  runtime loader the battle uses), and the tests (`support/terrain_mesh.rs` `MapMesh::build` uses the shipped
  catalog's shape; `mesher_golden_tests` and `terrain_tests` use it explicitly).

No per-frame path changes: the shape is read on chunk rebuilds only, so `sync_*` tests are unaffected. A shape that
equals today's (`r_min ≥ 0.3125`) draws today's bits; T-G1 checks this (D-A5).

**D-A2. A profile is a property of its edge across run splits (B-302, F2).** An edge midpoint's rows are the
profile of the whole edge, `wall_profile_rows(frame, la, lb, lb + 1, la)`, which is the same in every dual cell that
has the edge. A threshold run `ta..=tb` emits the rows within `[H(ta − 1), H(tb)]`. Its two boundary rows are the
whole profile's rows at those heights: `sample_profile_at_height`, which returns the canonical row itself, bit for
bit, at a level height, because `CLIFF_LEVEL_HEIGHT` is four `WALL_ROW_SPACING`s. Every run's column therefore has a
row at its top. Both dual cells of an edge emit the same vertices at the same heights, so no crack opens and the
strip has no droop.

- The high floor's vertex at a rimless top is that boundary row's `xz` (`floor_inset` becomes the row's offset), so
  the floor and the wall share it bit for bit (no sliver; T-S3's rule extended to axis walls).
- A rimmed top is unchanged: its rim top is the floor vertex as today. The foot and toe are unchanged.
- `centre_profile` (R6) and `mitred_corner_profile` get their top row the same way: the centre profile's rows are
  all at the centre with no jitter (R6), and its top row is at `H(tb)`. A void-low profile's bottom (the abyss
  wall's `ABYSS_WALL_BOTTOM_Y` run) is handled by the same rule.
- The cut's centre column already samples its run (D-3), so the rule now matches everywhere.

**D-A3. A straight contour whose ends differ in rim is split at the centre.** A straight segment (no ramp corner,
no cut, `are_opposite`) with exactly one end at `la == tb` is drawn as two strips meeting at a **junction column** at
the dual cell's centre. This is the shape of R6's split, but with a real profile: the rimmed end's levels
(`la = tb`, its `lb`), offset along the shared `d`, the same frame as the rimmed midpoint, and jitter keyed by the
centre (a point no other dual cell uses).

- The rimmed half then draws exactly a straight wall inside its own high cell's quadrant.
- The other half recedes from its rimless end to the centre's rim inside the quadrant of the higher cell.
- At `tb + 1` that higher cell is the dual cell's only high corner, a convex half cut (or a full cut's `C`), so the
  quadrant lies under its bevel. The simulation clips it (walkability A3), except beside a ramp, which this split
  excludes.
- The high floor polygon gains the junction column's rim-top vertex (the centre inset by `s + RIM_WIDTH` along
  `d`). The quad becomes a 5-gon, reflex at that vertex and star-shaped from the region's first corner, which
  `emit_dual_floor` fans from. T-S3's area check covers it.
- Why a split and not D-A2 alone: with D-A2 alone the floor edge still recedes up to `0.075` into the rimmed cell,
  and the drop under a body at depth `r` there depends on the rimless end's jitter (margin about 0.01 at
  `r = 0.125`). The split makes that cell's band exact.

Contours whose ends differ only in `lb` (void against ground) are not split. Both setbacks are ≤ `s ≤ r_min/√2`,
so the rim bottom stays within `r` everywhere along the strip.

**D-A4. The apex floor for a rim top inside `P` (F3).** Write `w = s + RIM_WIDTH` (the rim's absence gives
`w = s`). When `√2·w < 1/2`, the apex lies in the dual cell at `P`. That cell emits the floor triangle with vertices
at the two rim-top crossings of its dual edge to `O` (`Cut::rim_point`, the same closed form `O` uses, so the
vertices are shared) and the apex (`apex()`). The apex's junction rows already put their rim-top row there
(`Junction::rows`). The `O` cell's clip is unchanged: its polygon then meets the edge at the two crossings. When
`√2·w ≥ 1/2`, today's drawing stands. Both branches are reachable from a catalog, so both are tested (T-A4). The
other premises in `diagonal.rs` that are stated in `FOOT_WIDTH` are restated in terms of `shape`:

- `on_line_tolerance`'s "every other vertex lies at least 0.023 from the line" becomes the minimum over the
  allowed `s`. WP2 derives it and asserts it in a unit test.
- The crossing-column counts of D-4 item 3 are unchanged: the crossings move along their dual edges and stay on
  them.

**D-A5. Lattice and brink sampling.** T-K′ at 16 per cell missed most of what 64 per cell finds (2 against 10
dual cells on `showcase_canyon`). At 64 per cell it costs 133 s against 8 s. Instead of a denser lattice, T-K′ adds
**brink samples**, the analytic worst case for each radius. These are centres at distance `r + 2⁻¹²` (the
simulation's fixed-point step) from each cliff edge of the cell's block, every `1/64` along the edge, and on the arc
of radius `r + 2⁻¹²` round every concave corner and junction vertex, every `π/64`. A sample is still kept only if
the simulation admits it. The 16-per-cell lattice stays for the interior. Budget: at most 2× today's T-K′ time.

### A4.3 Tests (red first)

All of these live in `crates/client/tests/diagonal_cliff_tests.rs` unless named otherwise.

- **T-K′ and T-K″ with every ground body:** `ground_radii` loses its larva and egg exclusion, and its doc comment
  loses the B-299 note. The mesh is built with the shipped catalog's shape. Brink samples (D-A5) are added.
  - Red on `main` (2529 / 2585 / 10439 centres at 16 per cell).
  - Green after WP2 for every radius on `showcase_canyon`, the diagonal fixture and the bevel fixture.
  - Only T-K″'s ramp-corner quadrants are still reported (walkability A3.10, unchanged; at `r = 0.125` that is
    3.0 on the diagonal fixture, as for `r = 0.3125`).
  - Expected figures for straight walls after WP2: `r = 0.125` drop ≤ `0.2·(s + 0.15 − 0.125)/0.15 ≈ 0.146`;
    `r = 0.3125` drop 0 (today 0.077).
- **T-K‴ (`brink_drop_holds_for_a_smaller_catalog_body`):** the fixtures meshed with `CliffShape::for_bodies(r)`
  for `r ∈ {0.09, 0.06}`. That covers a jitter capped below 0.06 and the F3 branch, and proves the data-driven
  claim: a smaller body in the catalog needs no code change. Green after WP2.
- **T-C (`wall_columns_agree_across_run_splits_*`, B-302):** for every edge midpoint, the set of wall vertices
  `(y, xz)` at that column is the same in the two dual cells that share it, bit for bit. This generalises
  `terrain_tests`' chunk-seam comparison to every column, on four maps (the shipped two and both fixtures). Red on
  `main` (bevel fixture `x = 10.5`, F2). Green after WP1.
- **T-H (`no_hole_in_the_drawn_surface_*`, B-302 and F3):** for every non-abyss cell, every `1/64` lattice point
  farther than `void_setback + 2⁻¹²` from a void edge or the map border has a triangle under it (`MapMesh::top_at`).
  The band beside a void edge is open by design: the wall stands `void_setback` behind it. Red on `main` at
  `showcase_canyon (26,0)` and the bevel fixture `(11,8)`. Red at `s = 0.088` without D-A4 at the diagonal fixture
  `(54,44)`. Green after WP2.
- **T-A4 (`apex_floor_is_closed_for_any_setback`):** the diagonal fixture's apex meshed at `s ∈ {0.22, 0.2,
  0.088, 0.06}`, with no hole and the floor and walls sharing the apex vertex (T-S3's check).
- **Unit tests** in `mesher.rs`:
  - `CliffShape::for_bodies`: the formula, `r_min ≥ 0.3125` → today's constants bit for bit, and the jitter cap.
  - `wall_profile_rows` of a split run equals the whole edge profile's rows within the run's heights.
  - The junction column's rows (D-A3).
  - The restated `on_line_tolerance` premise.
  - The existing `jitter_amplitude_fits_behind_the_setback` is restated over `CliffShape`.
- **T-G1 (`mesher_golden_tests`, guard):** the shape for `r_min ≥ 0.3125` reproduces the WP1 goldens. That shows the
  threading in WP2 changes nothing but the value.
- **Regenerated, with the reason written into the file's invariants list:**
  - The three mesh hashes and the ramp-free chunk hashes of `mesher_golden_tests`: WP1 (B-302, columns), then WP2
    (setback 0.0845).
  - T-S1's line constants: `rim_depth = −(s + RIM_WIDTH)`, `row_depth = −s`, `row_jitter = shape.jitter`.
  - T-S3's `rim` (`s + RIM_WIDTH`) and the void run constants read the shape.
  - `cliff_contact_gpu_tests`' `BAND_WIDTH` comment (its 0.30 still covers `s + jitter`).
  - The pick hashes and hit counts must **not** move (picking reads simulation heights; stop rule A4-S5).
- **Unchanged and run:**
  - `cliff_boundary_tests` (W1) and `ramp_geometry_tests` (R1 to R6).
  - `terrain_tests` (seams, incremental rebuild), `smog_golden_tests` and `round2_visual_tests`.
  - `effect_slice_gpu_tests` and `cliff_contact_gpu_tests`, on radv.

### A4.4 The visual change and the owner's review

Ground cliffs on every map change, for the shipped catalog:

| Quantity | Today | After WP2 |
|---|---:|---:|
| Foot spread (toe to foot top) | 0.22 | 0.0845 |
| Foot slope (`FOOT_RISE` over spread) | 52° | 73° |
| Rim top behind the edge | 0.37 | 0.2345 |
| Nook mitre's rim top from the corner | 0.523 | 0.332 |
| Diagonal: high ground drawn below its surface per step (D-8) | 1.023 | 0.832 |

Void edges keep `0.06` (`jitter ≤ s`). The jitter amplitude is unchanged, 0.06 ≤ 0.0845. The cliffs read slightly
steeper at the base, and the plateau's lip sits closer to the edge.

The change is visible on every map, so the owner decides: **Q0183**
([`docs/questions/open/0183-narrower-cliff-foot-for-small-bodies.md`](../questions/open/0183-narrower-cliff-foot-for-small-bodies.md)).
Its default is (a): build it, show the stills, and revert or rescope if the owner dislikes it. The parameter makes
each option a choice of `r_min` source, not a redesign.

**Review capture (acceptance item, WP3).** It goes under `~/scratch/b299-cliff-foot/review/`, with the poses and
commands of the terrain plan's `~/scratch/terrain-indicators/run_visuals.sh`, as §5.2 used. The release builds go
into `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`. Every GPU command is wrapped on its own:

```
WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.json with-gpu-lock <command>
```

- **Columns:** `before` (`main` at WP2's base) and `after` (the WP2 tree), both rendered fresh.
- **Rows:** `preview_overview`, `preview_p0_base`, `staircase_closeup_*` (crops as in §5.2), `take_terrain_f200`,
  and a `nook_closeup` crop of a square concave corner.
- **One CPU figure:** a top-down heat map of T-K′'s drop at `r = 0.125` over `showcase_canyon`, before and after
  (red > 0.2).
- **What is left out:** no larva or egg pose. Swarm media is on hold (Q0174 (b), charter §1.2), and no placeholder
  model is drawn in its place. The heat map stands in for the pose.
- `README.txt` says what each image shows, the commits, the table above, and the measured T-K′ figures per radius.

### A4.5 Performance

- The setback changes no vertex count.
- D-A3 adds one column (about 8 vertices) per split junction.
- D-A2 adds at most one row per run boundary.
- D-A4 adds one triangle per apex.
- Measured while planning: triangles `showcase_canyon` 23 102 → 23 102 and the diagonal fixture 26 072 → 26 074 at
  `s = 0.088` (setback only).

WP1 and WP2 each record `terrain_tests::test_incremental_rebuild_equals_full_rebuild`'s time and `MeshStats`'
vertex and index totals on the four maps, before and after.

Bars:

- Full `showcase_canyon` build ≤ 1.2× (release).
- Vertices +2 % at most.
- No new heap allocation per dual cell: the junction column is one more `Vec` from the existing rebuild path's
  profile allocation pattern. The profile `Vec`s are the rebuild path's, as D-9 states.

### A4.6 Work packages

| WP | Size | What | Green at hand-back |
|---|---|---|---|
| **WP0** | S | Red tests: T-K′ and T-K″ with larva and brink samples, T-C, T-H, T-A4 and the unit test stubs (`#[ignore]` with the reason "red until WP1/WP2 of Amendment 4", removed in the WP that greens them; no `todo!`); the margin measurement (D-A1); before-figures of A4.5 | the existing suite; the new tests red as stated |
| **WP1** | M | B-302: D-A2 (edge profiles across run splits, top rows, floor vertex at a rimless top) and D-A3 (junction split); goldens re-recorded with the reason | T-C, T-H on `main`'s cases except the apex; T-K′/T-K″ for `r ≥ 0.3125` unchanged; W1, R1 to R6, seams |
| **WP2** | M | B-299: `CliffShape` (D-A1) threaded through every caller; D-A4; restated premises; T-S1/T-S3 constants; goldens re-recorded with the reason | T-K′, T-K″ with larva, T-K‴, T-A4, T-H, T-G1 |
| **WP3** | S | Review capture (A4.4) on the physical GPU; A4.5 figures; As built; `DESIGN.md` rows B-299 and B-302 | — |

- WP1 changes no look beyond hairline cracks closing, so it does not wait for Q0183.
- WP2 builds under Q0183's default. If the owner has answered (b) or (c) before WP2 merges, D-A1's `r_min` source
  changes to that answer and nothing else does.
- One implementation agent at a time.
- `cargo gate package` once per WP by the verifier.
- Client-only: no golden replay, no checksum, no throughput job.

### A4.7 Stop rules

- **A4-S1.** A change under `crates/sim_*` or `assets/` is needed. Stop: B-299 is client-only by decision.
- **A4-S2.** After WP2, T-K′ or T-K″ is red at an admitted centre whose dual cell is not of a class in A4.1, or the
  ramp-corner exception grows beyond walkability A3.10's cells. Stop and report the class with the probe output. Do
  not add a local fix.
- **A4-S3.** The margin D-A1 needs is more than `1/64`. That would mean the admission and the drawing disagree by
  more than rounding. Stop.
- **A4-S4.** W1 (`cliff_boundary_tests`), R1 to R6 (`ramp_geometry_tests`) or the chunk seams go red, or T-C fails
  at a column D-A2 should have made equal. Stop.
- **A4-S5.** A pick hash or hit count of `mesher_golden_tests` moves. Stop.
- **A4-S6.** The full build takes more than 1.2× as long, or the vertex count grows more than 2 %. Stop.
- **A4-S7.** The floor 5-gon of D-A3 is not star-shaped from its first vertex in some case (T-S3's fan area check).
  Stop and report. Do not reorder vertices ad hoc.

### A4.8 Decisions and out of scope (recorded)

- **Rejected: rounded nooks.** Offsetting the concave corner by an arc of radius `s` round the corner, instead of a
  sharp mitre, would allow `s = r_min = 0.125` instead of `0.0845`. It needs several columns per nook, a jitter rule
  along an arc and new T-S checks, for 0.04 of foot. It can come back if the owner wants more foot.
- **Rejected: keep `FOOT_WIDTH` and keep larva off brinks.** That is a simulation change (B-298's area), excluded
  by the task.
- **Rejected: draw the body at the mesh height.** A larva would then be drawn down the cliff face.
- **Rejected: a per-edge setback that keeps 0.22 where the high side is not walkable.** It mitres two different
  setbacks at a nook for little visible gain. It is Q0183's option (c)'s refinement, recorded here.
- **Not split:** contours whose ends differ only in `lb` (D-A3).
- **Unchanged:** walkability A3.10's ramp-corner bevel quadrants (still reported, not limited).
- **The other rim and foot constants** (`RIM_WIDTH`, `RIM_DROP`, `FOOT_RISE`) are unchanged.

### A4.9 Bug rows

- **B-299** stays open until WP2 merges. Its row in `DESIGN.md` §4 points here.
- **B-302 (new, this commit).** Wall columns differ between the dual cells that share them where threshold runs
  split. A rimless profile has no row at its run's top, so its strip's top droops by up to one row spacing, and a
  run's bottom row is unjittered where the neighbour's same-height row is jittered. The result is open slivers seen
  from above (`showcase_canyon` `(26,0)`, `(37,63)`, `(63,37)`, `(0,26)`; bevel fixture `(11,8)`), side cracks
  (bevel fixture column `x = 10.5`), and drops above 0.2 under small bodies at three-way junctions and ramp centre
  columns. Fixed by WP1.

### A4.10 Files

- `crates/client/src/terrain/mesher.rs` and `mesher/diagonal.rs`: `CliffShape`, D-A2 to D-A4, module docs (W1's
  **Setback** paragraph restated).
- `crates/client/src/terrain/mod.rs`: `TerrainState`, `spawn_terrain*`, the rebuild system.
- The battle scene's terrain spawn, `crates/client/src/editor/app.rs` and `crates/client/src/bin/terrain_preview.rs`.
- Tests: `diagonal_cliff_tests.rs`, `support/terrain_mesh.rs`, `mesher_golden_tests.rs`, `terrain_tests.rs`, and
  `cliff_contact_gpu_tests.rs` (comment).
- `DESIGN.md` §4.

### A4.11 As built (2026-12-06)

Built on branch `b299-cliffs` (worktree `~/scratch/b299-wt`, target `~/cargo-target/b299-wt`) on `main` `db88ae99`.
Figures are in the evidence file [`2026-12-01-straight-diagonal-cliffs`](../evidence/2026-12-01-straight-diagonal-cliffs.md)
§5; the review capture is `~/scratch/b299b/review/` (also reachable as `~/scratch/b299-cliff-foot/review/`, the path
A4.4 and Q0183 name), with `README.txt` and `contact_sheet.png`. Q0183 was unanswered at hand-back; WP2 builds its
default (a).

| Package | Commit | What |
|---|---|---|
| WP0 + WP1 | `3f57ff8d` | T-C and T-H (red on `main`'s mesher, logged), D-A2, D-A3, unit tests, goldens re-recorded (B-302) |
| WP2 | `8d97db36` | `CliffShape` (D-A1) through every caller, D-A4 with crossing columns at the apex, restated premises, T-K′/T-K″ with larva, egg and brink samples, T-K‴, T-A4, T-G1, goldens re-recorded (B-299) |
| WP3 | this commit | review capture, A4.5 figures, records, `DESIGN.md` rows |

No file under `crates/sim_*` or `assets/` changed. Pick hashes and hit counts never moved. W1, R1 to R6, the chunk
seams, `smog_golden_tests`, `cliff_contact_gpu_tests` and `effect_slice_gpu_tests` (radv) stayed green.

Deviations, each recorded in its commit and in the evidence file:

1. **WP0 is folded into WP1.** The new tests went in green with the fix; their red state was measured by running them
   against `main`'s mesher (`~/scratch/b299b/logs/wp0-red-base*.log`) instead of committing them `#[ignore]`d.
2. **T-C's equality** is bit for bit at every altitude both dual cells draw on a column. A vertex only one draws is
   `emit_wall_strip`'s sample of the column at a row height of the strip's other end; it is held to the other side's
   polyline (1e-5), since such samples exist wherever a strip's two ends differ in rows (a void-low end beside a
   ground-low one), with or without a run split.
3. **T-H** leaves out, besides the void band, the triangle beyond the 45° cut of a convex corner whose two edge
   neighbours are void (the abyss canyons' corners), which draws nothing by design.
4. **The D-A3 5-gon fans from the corner beside its rimless end**, not the region's first corner: at `s = 0.22` the
   corner beside the rimmed end loses sight of the reflex vertex once `s + 0.15 > 0.25 + s′/2`, which half the
   orientations reach (A4-S7's premise; the fan apex is derived, not reordered ad hoc, and unit-tested for every
   orientation and shape).
5. **`SETBACK_MARGIN = 2⁻¹¹`**, not `2⁻⁸`: the needed margin measured 0 (worst nook drop 0.1998 at margin 0), and
   `2⁻¹¹` keeps `FOOT_WIDTH` for every radius ≥ 0.3125, as A4.4 and Q0183 state. The shipped setback is 0.0879, not
   0.0845; Q0183's figures move by 0.0034.
6. **Rimless tops of cuts and junctions stay on their lines, unjittered** (D-A2 applies to axis edges): the cut's
   centre and crossing columns and a junction put their top row on the line behind the foot, so a chamfer stays
   straight; the floor meets them there.
7. **D-A4 adds crossing columns** on the apex dual cell's edge to `O`, so the new floor's crossings are wall vertices
   (T-S3), and its triangle is emitted at the cuts' run top.
8. **T-K‴ uses `r ∈ {0.085, 0.06}`**: with the smaller margin `r = 0.09` no longer caps the jitter.
9. **`on_line_tolerance`'s premise** is `|1/2 − √2·w|` (0.023 at the terrain plan's shape, 0.168 at the shipped one);
   only a setback within `4·10⁻⁵` of 0.2036 would bring a midpoint inside the tolerance, where keeping it on the line
   moves nothing further.
10. **No square ground nook is legible in the preview poses at full size**; `nook_closeup.png` crops the mesa's
    two-level square step, and `junction_closeup_p0_base.png` the chamfer meeting an axis wall.
