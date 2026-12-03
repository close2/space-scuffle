# Blueprint: Diagonal Cliff Walkability, the Simulation Clipped to the Drawn Diagonal (Q0139; B-251)

The owner answered [Q0139](../questions/closed/0139-diagonal-cliff-overhang.md) with a fourth option: keep the
straight 45° diagonal cliffs that plan [`2026-12-01-straight-diagonal-cliffs`](2026-12-01-straight-diagonal-cliffs.md)
(the "drawing plan" below) put on `main`, and clip the **walkable** high-ground half cell along the same 45° line, as
StarCraft II does, so that no high-ground unit floats over the low floor and no low-ground unit is drawn in rock. The
current overhang stays an open bug until this plan lands.

- **B-251 (new, provisional):** the simulation's walkable high ground of a 45° staircase step cell reaches the cell's
  outer corner, half a cell beyond the drawn diagonal. A ground body at the step's outer corner or centre stands
  over the drawn low floor, 3.0 world units below its plateau (25 of 28 ground archetypes; drawing plan D-8).

The design in one paragraph. The drawing plan's predicate D-1 already decides, from a cell's 3×3 block alone, which
step cells are cut and along which line: the cell's anti-diagonal through the staircase's concave corners, the
foot `dx·x + dy·y = k` with integer `k`. This plan moves that predicate, unchanged, into `sim_map`, so the drawing
and the simulation read one function (D-1). The simulation then treats the open triangle of a cut cell beyond its
foot as **terrain no ground unit enters**, from either level (D-2). It does so in the one place every ground rule
already shares: the navigation mesh gets the foot as a diagonal `Wall` constraint and labels the triangles beyond
it `Blocked` (D-3). The mesh already supports diagonal unit lattice edges for chamfered footprints, so routes, the
radius funnel, the segment predicate, wall contact and the nearest reachable point need no change of their own. The
clearance field, the grid traversal predicate and the placement checks learn the same triangle (D-4 to D-6). A body
then stands at least its terrain radius behind the drawn foot, which is exactly the position it holds at an
axis-aligned cliff: the brink drop under the smallest body becomes 0.077, the figure every other cliff has (D-7). No
cell changes level, and nothing on the low side changes. Maps with no cut (every flat test map, `default_arena`)
are byte-identical except for the checksum's new section and schema number (§7).

**Status of this document:** a stage 1 blueprint under charter §6, written against `main` at `2516a068` on branch
`diagonal-walk-plan`. It is a full plan, because it changes authoritative state, moves showcase worlds and the
checksum format, and spans `sim_map`, `sim_core` and `client`.

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.
- **Numbers are provisional, next free at merge.**
  - Bug row **B-251**: `main` ends at B-250; branches `rallies` and `minimap` hold B-247 to B-249, and
    `missile-throw-plan` names B-251 as the next free number but registers none. Whichever registers first takes
    B-251.
  - Question **Q0146**: Q0144 and Q0145 are taken by `missile-throw-plan`.
  - Checksum schema **65**: `main` is at 62, `hangar-commands` takes 63 and `missile-throw-plan` 64.

---

## Contents

1. Diagnosis
2. What StarCraft II does
3. Survey: how to represent a clipped half cell
4. Requirements and charter mapping
5. Design decisions
6. Tests
7. Determinism, checksum, goldens, measured worlds and throughput
8. Coordination with the movement work
9. Acceptance
10. Work packages
11. Stop rules
12. Files
13. Out of scope and recorded decisions
14. Bug rows
15. Owner question

---

## 1. Diagnosis

### 1.1 What the simulation holds on a diagonal

Take a staircase whose high cells are `i + j ≤ n` and whose low cells are `i + j ≥ n + 1` (the drawing plan's §1.3).
Every rule of the simulation that decides where a ground body may stand reads whole cells:

- **Navigation mesh** (`sim_map/src/navmesh/mod.rs`). `EdgeGrid::new` makes every cell edge between two levels a
  `Wall` (`edge_kind`), and `ConstraintGraph::terrain_kind` documents "diagonal edges are never terrain". Triangles
  are labelled by the cell of their centroid (`label_triangle`), so the whole step cell `X` is `Open`.
- **Segment predicate and wall contact** (`navmesh/segment.rs`). A disc keeps `r` from blocking edges only, so a
  body may stand anywhere in `X` at clearance 0 from `X`'s two cliff edges. Its deepest point is local
  `(1 − r, 1 − r)`, beyond the drawn foot by `(1 − 2r)/√2`.
- **Grid traversal** (`traversal.rs`): `terrain_step_is_connected` and `ground_segment_is_connected` decide by cell
  edges, so every point of `X` is connected to every other.
- **Clearance field** (`pathfinding.rs`, `ClearanceWorkspace::mark_terrain_walls`): walls on cell edges only.
- **Placement** (`sim_core/src/movement/geometry.rs`, `ground_footprint_connected`; `GameMap::can_place_building`):
  whole cells.

### 1.2 What is drawn

The drawing plan cuts `X` along its anti-diagonal: the foot of the chamfer is the line `x + y = n + 1`, through `X`'s
centre and the staircase's concave corners `V`. Its wall rises behind the foot (`FOOT_WIDTH` 0.22, then the rim,
`RIM_WIDTH` 0.15). The half of `X` beyond the foot is drawn at the low floor. Its T-K measured the consequence
(drawing plan D-8):

| `r` | Archetypes | Centre beyond the foot | Drop under the centre |
|---:|---:|---:|---:|
| 0.3125 | 3 | +0.265 | 3.0 |
| 0.375 | 13 | +0.177 | 3.0 |
| 0.5 | 8 | 0.000 | 3.0 |
| 0.5625 | 1 | −0.088 | 2.89 |
| 0.75 | 1 | −0.354 | 0.022 |
| 0.875, 1.0 | 2 | ≤ −0.530 | 0 |

### 1.3 Why the foot is the right line to clip at

At an axis-aligned cliff the drawing puts the toe of the foot exactly on the cell edge, and the simulation's wall is
that edge (the terrain plan's D-1, invariant W1). A body at clearance 0 stands with its centre `r` behind the toe:
for `r = 0.3125` that is on the rim chamfer, a drop of `RIM_DROP · (0.37 − r)/RIM_WIDTH = 0.2 · 0.0575/0.15 =
0.077`, the terrain plan's figure. If the simulation's wall on a diagonal is the drawn foot, a body at clearance 0
stands `r` behind the foot along the normal, with the same profile below it: **the same 0.077**, and 0 for
`r ≥ 0.37`. No other line gives that. A line further out leaves part of the overhang; a line further in keeps bodies
off ground that is drawn as plateau.

### 1.4 What is not wrong

- **The low side.** The triangle beyond the foot is part of `X`, which no low unit could enter before; the low cells'
  walls stay where they are. The drawing plan's W1 holds and nothing low changes.
- **Rectangle and void convex corners** (`main`'s 45° half cut, B-250). The drawing plan keeps them, and so does this
  plan; draft Q0146 (§15) asks whether the same mechanism should clip them too.
- **Ridges, two-cell bands, cells beside ramps.** The predicate makes no cut there (drawing plan D-7), so the drawing
  and the simulation already agree.

### 1.5 Counts

From the drawing plan's WP0, measured with the production mesher (its evidence
[`2026-12-01-straight-diagonal-cliffs`](../evidence/2026-12-01-straight-diagonal-cliffs.md)):

| | `showcase_canyon` | `default_arena` | flat test maps |
|---|---:|---:|---:|
| full cuts (cells clipped by this plan) | 24, two runs of 12 at threshold 2 | 0 | 0 |
| walkable area removed | 12 cells (half of each cut cell) | 0 | 0 |
| cut cells whose centre lies on a 16-cell chunk seam | 4 | 0 | 0 |

WP0 re-measures every map the measured sets build (§7.4), with the `sim_map` predicate.

---

## 2. What StarCraft II does

Tags as in the precedent plans: **[DOC]** Blizzard material; **[DATA]** SC2GameData 5.0.14 (`5444e12f13`, layer chain
`core → liberty → swarm → void → voidmulti`); **[COMM]** community or editor observation; **[2ND]** second-hand
account; **[INF]** this plan's inference; **verify** where nothing confirms it. Data files were fetched on 2026-11-27
from `https://raw.githubusercontent.com/SC2Mapster/SC2GameData/5444e12f13/mods/<layer>.sc2mod/base.sc2data/GameData/`
into `~/scratch/diagonal-walk-plan/data/`.

| # | Source | What it says |
|---|---|---|
| S1 | `core` CliffData.xml:3–7; `liberty` CliffData.xml (191 lines) | `CCliff` carries only `CliffMesh`, `CliffMaterial` and `EditorIcon` [DATA]. No pathing field |
| S2 | `core` CliffMeshData.xml:3–21; `liberty` CliffMeshData.xml | `CCliffMesh` carries `ModelPath`, `WeldNormals` and `CliffHeights` (2.0 world units per level, index 2 = 2.0 to index 15 = 28.0) [DATA]. Cliff geometry is a model, and its pathing is not in data: the engine or the editor derives it [INF] |
| S3 | s2client-proto `raw.proto` (the pathfinding plan's S6), <https://github.com/Blizzard/s2client-proto> | The API exposes a 1-bit `pathing_grid` raster [DOC]; it is an export, not the navigation representation (pathfinding plan §2.1) |
| S4 | Y. Miyake, IGDA Japan GDC 2011 AI report, slides 39–40 (the pathfinding plan's S2) | The navmesh is a Delaunay triangulation whose regions are tagged ground, **cliff**, building or none [2ND] |
| S5 | s2editor-guides, "Custom Footprints", <https://s2editor-guides.readthedocs.io/New_Tutorials/04_Data_Editor/074_Custom_Footprints/> | Pathing types are None, No Building, Unpathable Terrain, Ground and **Cliff**; "multiple pathing types are supported within a single cell"; the brush sizes are "Triangle: 1 cell, Sub-cell: 4 cells, and Cell: 16 cells" [COMM]. So pathing is painted at sub-cell resolution with triangles: the engine's walkable set is not whole cells |
| S6 | sc2mapster forum, search snippet only (Terraining FAQ thread 147300 and a footprint thread) | Cliffs have natural pathing that custom pathing overwrites; cliff pathing lets cliff scalers over and is otherwise unpathable [COMM, **verify**: the pages themselves could not be fetched] |
| S7 | `liberty` FootprintData.xml (e.g. `Shape` with `Radius` and `Borders`, lines 22–26) | Footprints carry contour shapes finer than cells; plan `2026-11-18-contour-footprints` built them on the quarter lattice [DATA] |
| S8 | The owner's answer to Q0139 | StarCraft II's diagonal cliffs are straight "with neither floating high-ground units nor low-ground rock clipping" [owner] |

**Reading.** StarCraft II's cliff is a band of its own pathing class (S4, S5, S6) under the drawn face, with
sub-cell, triangular pathing (S5), so neither side's walkable ground reaches the drawn face [INF, **verify** in the
editor's pathing overlay]. Our cliffs have no thickness: a cliff is a cell edge, and the drawn wall stands wholly on
the high side (terrain plan D-1). The equivalent here is the one line of §1.3, the drawn foot, as the high side's
boundary. The low side keeps its cell edges, so it stays `0.707` from the foot at a step's outer corner, where the
drawing shows low floor. That gap is the analogue of StarCraft II's band on the low side, and it is recorded as a
minor deviation of detail (D-2, §13): no unit stands in rock or over a drop, which is what the owner asked for.

---

## 3. Survey: how to represent a clipped half cell

The owner's rule (Q0091 follow-up, 2026-11-20): survey the algorithms first, prefer a simpler sound design, and fit
nothing to a test set.

| Option | How | For | Against | Verdict |
|---|---|---|---|---|
| **A. Diagonal wall in the constrained Delaunay mesh** | The foot becomes a chain of diagonal unit lattice edges of kind `Wall`; triangles beyond it are `Blocked` | The mesh is the one geometry routes and movement share (pathfinding plan D-7). Demyen and Buro's TA* and radius funnel (pathfinding plan S11) and Kallmann's clearance triangulations (S12) take any polygonal obstacle. Diagonal unit edges already exist for chamfered footprints (contour-footprints D-3, D-4), with exact `i128` predicates. Comparable to Recast's convex-area marking (`rcMarkConvexPolyArea`), which marks a polygon unwalkable inside a cell-based heightfield | Every rule outside the mesh that reads whole cells must learn the triangle (D-4 to D-6) | **Chosen** |
| B. Sub-cell grid (quarter cells or triangles, as StarCraft II's editor paints, S5) | Walkability per triangle of each cell | Closest to the editor's data model | Rewrites every per-cell rule (vision, splash `SameCliff`, altitude, placement, fog, clearance, traversal) for an effect on 24 cells | Rejected: cost out of proportion |
| C. Give the outer triangle to the low level | The triangle beyond the foot becomes walkable low ground | Matches the drawing exactly: low units could walk to the foot | A cell with two levels: altitude, vision height, `SameCliff` splash, cliff-level vision rules and every `cell.cliff_level` reader would need sub-cell answers | Rejected; recorded in §13 so it can come back |
| D. Move drawn units onto the drawn surface | Presentation lifts or shifts sprites | No simulation change | Draws units where the simulation does not hold them (charter §3.2); rejected already by the drawing plan §11 | Rejected |
| E. Route margin near diagonals | Routes keep away from cut corners; contact unchanged | Small change | Not a guarantee: crowd pushes put bodies on walls (Q0134's evidence), and the corner stays reachable | Rejected: it does not meet the requirement |

---

## 4. Requirements and charter mapping

| Requirement | Where met |
|---|---|
| Clip the walkable high-ground half cell along the drawn 45° line (Q0139) | D-1, D-2, D-3 |
| Neither floating high-ground units nor low-ground rock clipping | D-7 (drop ≤ 0.077 under the smallest body in cut cells), D-2 (low side unchanged); T-K in cut cells, review capture |
| One rule for drawing and simulation | D-1: the predicate moves to `sim_map`, the mesher calls it; WP1 proves the mesh unchanged |
| Fixed-point determinism (charter §3.1) | D-8: integer predicate, exact `i128` half-plane tests, no float, no hashed collection |
| Golden re-record with the four-build proof; schema bump, next free at merge | §7.1, §7.2 |
| Matrix and harness effects | §7.3, §7.4 (census; worlds without cuts byte-identical by Lemma L-2) |
| Throughput by callgrind instructions against the 400-unit row (54.44 M per tick) | §7.5 |
| No fitting to the test set; simpler deviations allowed; algorithms surveyed | §3; acceptance on principled properties (§6), not on battle winners (§7.4) |
| Coordination with the contact-layer acceptance and wall-clearance WP1 | §8 |
| Charter §1.1 (no `unwrap`, typed errors), §2 (docs, 100-line functions, performance rationale), §3.3 (no per-frame allocation), §4 (tests), §7 (GPU lock) | D-8, D-9, §6, §10 |

---

## 5. Design decisions

Notation as in the drawing plan. For a cut of cell `X = (i, j)` with corner direction `(dx, dy) ∈ {±1}²`: `C` is
`X`'s corner towards the low side, `L₁ = X + (dx, 0)` and `L₂ = X + (0, dy)` are the low neighbours, and the
**foot** is the line `dx·x + dy·y = k`, with `k = dx·Cx + dy·Cy − 1` an integer (`Cut::foot_constant` today). The
**outer triangle** `T(X)` is the open triangle of `X` beyond the foot: `dx·x + dy·y > k` inside `X`. Its three sides
are the foot and the two cell edges `X|L₁` and `X|L₂`.

### D-1. One predicate, in `sim_map`

New module `crates/sim_map/src/diagonal.rs`, re-exported as `sim_map::diagonal`:

- `DiagonalCut { cell: (u32, u32), dir: (i8, i8), la: i8, lb: i8, t_hi: i8 }`, the fields of the client's `Cut`
  (levels are marching levels: plateau level, −1 for the void).
- `DiagonalCut::of_block(cell, block: &[[Option<i8>; 3]; 3]) -> Option<DiagonalCut>`: the client's `Cut::of_block`,
  moved verbatim (the same order of directions, the same `find_map`, the same `t_hi = min(la, backed, reach)` and
  `lb < t_hi` test). `None` in the block is a ramp cell, as today.
- `marching_level(map, x, y) -> Option<i8>`: the client's `cut_level`, moved with its `// PERFORMANCE RATIONALE:`
  block (abyss and off-map −1, ramp `None`, else the cliff level).
- `GameMap::diagonal_cut(x, y) -> Option<DiagonalCut>`: reads the 3×3 block through `marching_level` and calls
  `of_block`. It returns `None` early, after two reads, unless `X` is at least one level above some 4-neighbour
  (D-9).
- `DiagonalCut::foot_constant() -> i32`, and `DiagonalCut::beyond(p: SimVec2) -> bool`: whether `p` lies in the
  open half-plane beyond the foot, evaluated exactly as `dx·x_raw + dy·y_raw > k · 2³²` in `i128`.

**The client delegates.** `client::terrain::mesher::diagonal::Cut` keeps its presentation methods (`normal`,
`centre`, `rim_point`, …) and is built from `DiagonalCut` (`Cut::from(DiagonalCut)`); `DualCuts` keeps its single
4×4 read and hands each 3×3 sub-block to `DiagonalCut::of_block`. The unit test `cut_level_classifies_as_surface_class`
stays in the client and compares `sim_map::diagonal::marching_level` with `surface_class`. WP1 proves the move by
the mesher golden hashes, which must not change.

**Why `sim_map`.** The cut is terrain (levels, abyss, ramps), a pure function of nine cells. `client` depends on
`sim_map` (charter §5), so the drawing reads the simulation's rule, never the other way round, and the two cannot
drift apart.

**When it is evaluated.** On demand, never cached in `GameMap`: `GameMap::cells_mut` and `cell_mut` are public (the
editor and tests mutate terrain), and a stored table could go stale. The mesh computes its cut table in
`NavMesh::build` from the map it is given (D-3), so it stays "a pure function of the map's cells and structures".

### D-2. What a cut means: the outer triangle is a wall region for every ground unit

`T(X)` is terrain no ground unit stands on or crosses, at any level. **High side:** `X`'s walkable region becomes the
closed half of `X` behind the foot. **Low side:** unchanged; `T(X)` was part of `X` and closed to low units, and
stays so. **Air:** unchanged (air movement does not read ground terrain). **Per-cell rules stay per cell:** `X`
keeps its level, altitude, vision height, `SameCliff` splash membership and fog cell, because those rules describe
the cell, not where a body may stand, and no body stands in `T(X)`.

Recorded deviation (minor, detail): a low body at `C` stands 0.707 from the drawn foot, on drawn low floor that it
cannot enter. StarCraft II's cliff band keeps low units back from the face as well (§2), and the alternative
(option C of §3) splits a cell's level. It is in §13 so it can come back.

### D-3. The mesh: a diagonal `Wall` along the foot, `Blocked` beyond it

In `navmesh/mod.rs`:

1. `EdgeGrid` gains `cuts: Vec<u8>`, one code per cell (0 none, else the direction), filled in `EdgeGrid::new` from
   `GameMap::diagonal_cut`. `contact_free_cells` marks a cut cell not contact-free (its foot blocks).
2. `ConstraintGraph::terrain_kind` returns `Some(EdgeKind::Wall)` for a diagonal unit lattice edge that lies on the
   foot of the cut of the cell containing it: the edge's direction is `NorthWest` for `dx·dy = 1` and `NorthEast`
   for `dx·dy = −1`, and its midpoint lies in that cell's interior on the foot (an exact integer test on the quarter
   lattice: `dx·(2x + sx) + dy·(2y + sy) = 2·LATTICE_PER_CELL·k`). Its doc comment ("diagonal edges are never
   terrain") is replaced by the rule.
3. `is_vertex` needs no change: the foot's ends `P₁`, `P₂` are cell corners, which are candidates already, and
   three or more incident constraints make them vertices. The quarter points strictly inside the foot carry one
   straight pair of one kind and stay non-vertices.
4. **No crossing:** the foot lies in the open interior of `X` except its ends. No terrain constraint enters a cell's
   interior, and D-6 keeps structures and resource footprints off cut cells, so no other constraint meets the foot
   inside `X`. The module invariant "no two constraints cross" holds; `NavMeshError::ConstraintRecovery` still
   guards it.
5. `label_triangle`: after the structure and resource tests and before `Open`, a triangle whose centroid cell has a
   cut and whose centroid lies beyond the foot (exactly, on three times the centroid:
   `dx·sx + dy·sy > 3·LATTICE_PER_CELL·k`) is `Blocked`. A centroid never lies on a constraint, so the test is never
   on the line.
6. Unchanged and inherited: `width_at` and the TA* widths (diagonal walls are segments like any other), the radius
   funnel (its diagonal gate class already exists, `GateAxis::Diagonal`), `segment_clear`, `nearest_blocking_point`,
   `obstacle_vertices_near`, `locate` and `walk` (the cell-centre index is a hint; a cut cell's centre lies on the
   foot and the walk resolves either side), and the knowledge rules (a `Blocked` triangle is closed to every
   request).
7. **Lanes are unchanged by construction.** `LaneCuts::build` reads only `EdgeGrid::east`, `north` and
   `classify_cell(..).usable`; the foot's ends are already on the same wall component (both lie on the L-shaped
   wall `P₁ → C → P₂`), and `X` stays usable. T-L asserts equality.

So `Pathfinder::find_path*`, `segment_is_passable`, `wall_contact`, `wall_contact_exhaustive` and
`nearest_reachable_point` see the clip with no code of their own, and `sim_core`'s movement, contact and the Gated
contact layer, which reach terrain only through these, see it too (§8).

### D-4. The clearance field

`ClearanceWorkspace::mark_terrain_walls` marks, for every cut cell, the half-cell lattice point at its centre
`(2i + 1, 2j + 1)`. Every lattice point of the closed `T(X)` is then a wall: `C` and the two edge midpoints lie on
the cliff edges `X|L₁`, `X|L₂` (already marked), and `P₁`, the centre and `P₂` lie on the foot. The field keeps its
invariant (it may underestimate, never claim a disc that does not fit). Structures cannot stand on cut cells (D-6),
so `mark_structure_walls` is unchanged.

### D-5. The grid traversal predicate

**Lemma L-1.** Let `p` and `q` lie outside every `T(X)` (closed half of a cut cell, or any uncut point). Then the
segment `[p, q]` meets some `T(X)` only if it crosses a cell edge `X|L₁` or `X|L₂`. *Proof:* a segment enters the
open triangle `T(X)` through one of its sides. If it enters through the foot it lies, after the entry, in the open
half-plane beyond the foot, so it cannot leave through the foot again (a line crosses a line once); since `q` is not
in `T(X)` it leaves through `X|L₁` or `X|L₂`. If it enters through `X|L₁` or `X|L₂` it crosses that edge. ∎ Those
edges join levels `level(X) > lb ≥ level(L)` with no ramp in the block (D-1 condition 4), so
`cardinal_edge_is_connected` is false on them, and `ground_segment_is_connected` already refuses the segment.

So the predicate needs only an **endpoint test**: `ground_segment_is_connected` returns `false` when `start` or `end`
lies in some `T(X)` (the endpoint's cell has a cut and `DiagonalCut::beyond` holds). Interior points need no test by
L-1. This keeps `traversal.rs`'s invariant that navigation and physical movement share one walkable set. The test
costs the early-out of D-9 per endpoint on flat ground. `terrain_step_is_connected` is a cell predicate and is
unchanged.

### D-6. Placement

1. **Bodies** (`sim_core/src/movement/geometry.rs`, `ground_footprint_connected`): for each cell the square envelope
   touches, a cut cell also refuses the swept body when the segment `[start, end]` meets the open convex region
   `T(X) ⊕ (−r, r)²`. Since `T(X)`'s legs are axis-aligned, that region is exactly the open box `X ⊕ (−r, r)²`
   (the one `touches` already builds) intersected with the open half-plane `dx·x + dy·y > k − 2r`, the foot moved
   towards the plateau by the square's reach along the diagonal. The test is `segment_overlaps_open_box` with one
   more slab, the diagonal one, in the same exact rational form on raw `i128` coordinates; tangency is not overlap,
   as for the box. Blink, unload, spawns, production egress and effect placement
   reach terrain through this function, so they all inherit it. The function's `// PERFORMANCE RATIONALE:` block
   gains a line for the cut test.
2. **Structures and resource footprints** (`GameMap::can_place_building_where`, `place_one_resource_footprint`): a
   footprint that covers a cut cell is refused with the new `PlacementFailureReason::DiagonalCliff`. StarCraft II
   marks cliff edges unbuildable [COMM, S6]; here it also keeps the mesh free of crossings (D-3 item 4).
3. **Map validation** (`validation.rs`, `check_entity_placement` and `check_start_placement`): a resource node,
   watchtower or start footprint on a cut cell is an error of a new variant. WP0's census says whether a shipped map
   has one; if so, stop rule 5.
4. **Scenario order cells** (`scenario.rs`, `standable_cell_centre`): a cut cell's centre lies on the foot, so it is
   not standable for a body of any radius. It is refused with the existing `OrderCellNotStandable` when the cell has
   a cut. WP0's census lists any shipped scenario that names one (stop rule 5).

### D-7. The brink after the clip

A body of terrain radius `r` in a cut cell stands at least `r` behind the foot (D-3, the disc keeps `r` from blocking
edges). Under its centre the drawn surface is, by the drawing plan's profile (D-3 there: rows at `p + m·k`, depth
exactly `−k` behind the foot along the run): the rim chamfer for `0.22 ≤ r < 0.37`, the plateau for `r ≥ 0.37`.

| `r` | Archetypes | Depth behind the foot | Drop under the centre |
|---:|---:|---:|---:|
| 0.3125 | 3 | 0.3125 | 0.077 |
| 0.375 | 13 | 0.375 | 0 |
| ≥ 0.5 | 12 | ≥ 0.5 | 0 |

This is the axis-cliff figure, so the drawing plan's T-K limit of 0.2 now holds in cut cells too (T-K′, §6). At the
two kinds of run end (the 135° junction on a straight wall, the 225° junction at a concave corner) the drawing mitres
the two profiles with `m(n₁, n₂)`, so a point at depth at least `r` behind both lines has the same bound; T-K′
measures them and stop rule 6 enforces 0.2. **Verify** in WP0 on the diagonal fixture: the 225° junction is the
case where a body's centre can lie off both lines' normals (in the wedge round the junction vertex).

### D-8. Determinism

- The predicate reads `u8` levels and flags, compares integers, and runs in a fixed direction order.
- `beyond`, the mesh tests and the hexagon test are exact integer comparisons on Q32.32 raw values or lattice
  integers in `i128`, with the same overflow argument as `segment_overlaps_open_box` (raw values below `2⁶³`, products
  below `2¹²⁷`).
- No float, no hashed collection, no clock; `Vec`s in index order. The `sim_map` and `sim_core` crates build for
  `wasm32-unknown-unknown` as before (C2).

### D-9. Cost

- `GameMap::diagonal_cut` early-out: `X` must be higher than `L₁` and `L₂` for some direction, so the function first
  reads `X` and its four 4-neighbours' levels (five reads) and returns `None` unless some pair of perpendicular
  neighbours is lower. On flat ground that is five reads and no 3×3 block.
- `ground_segment_is_connected` (hot: body pairs in the solver, steering and locomotion): one early-out per endpoint,
  only when the endpoint's own cell is not on flat ground. It reads the cell it already reads first, so the flat-map
  cost is one comparison per endpoint after the first neighbour read. **Verify** by callgrind (§7.5); the fallback is
  stop rule 7's.
- `NavMesh::build`: one `diagonal_cut` per cell per rebuild (rebuilds follow structure changes), small against the
  triangulation. Recorded by T-P.
- No new allocation in steady state: `EdgeGrid` is built in the rebuild path that already allocates its grids; the
  per-tick predicates allocate nothing.

---

## 6. Tests

Every new test is written in WP0 and fails on `main` for the stated reason, unless it is marked as a guard.

**Support.** `crates/sim_map/tests/support/` gains `diagonal_fixture()`, a copy in the simulation's terms of the
client fixture's rows (runs with both end kinds, a one-step notch, ridges one and two cells wide, a three-cell band,
a saddle channel, a void run, a void-to-ground run, a stacked staircase, a run within one cell of a ramp, two runs
meeting at a wall point, a run crossing a chunk seam). It also gains `independent_cuts(map)`, a re-implementation of
the drawing plan's D-1 from the plan text, not calling `sim_map::diagonal` (it may share code with the client
support's `diagonal_runs` only by copying the rule, never by import, since `sim_map` cannot depend on `client`).

### 6.1 `sim_map`

- **T-D1 (unit, `diagonal.rs`): `the_cut_follows_its_block`.** The drawing plan's T-S2 table, moved with the
  predicate: a run cell, a run end, a rectangle corner, a void-only run, unbacked `O` (ridges), a ramp in each of
  nine positions, a saddle, and the cut run's levels. Plus `beyond` at the foot (false), one raw unit beyond (true)
  and one behind (false), in all four directions. Red on `main`: the module does not exist (WP0 writes it against a
  stub returning `None`).
- **T-D2 (integration, new `crates/sim_map/tests/diagonal_walkability_tests.rs`): `predicate_matches_the_plan`.**
  On the fixture, `showcase_canyon` and `default_arena`: `GameMap::diagonal_cut` equals `independent_cuts` cell by
  cell; `default_arena` has none. A guard.
- **T-W1: `no_disc_stands_beyond_the_foot_<map>`.** For each cut and each catalog ground terrain radius (read from
  the real catalog's distinct values through the runtime loader, charter §3.3, C6), samples centres on a 1/64
  lattice in `X` and asserts: `Pathfinder::wall_contact(map, request(r), p)` reports contact or
  `segment_is_passable(p, p)` is false for every centre closer than `r` to the foot on the high side or beyond it;
  and both report free for every centre at least `r + 1/64` behind the foot and `r` from `X`'s other walls. Red on
  `main`: the outer corner admits a body.
- **T-W2: `no_route_lost_across_diagonals_<map>`.** For every radius of T-W1 and every pair of walkable sample cells
  (cell centres, or the nearest legal point of a cut cell) on the fixture and `showcase_canyon`, whether a route
  exists is the same as on `main`. WP0 records `main`'s answers, from the same test in a record mode that is never
  the default, into `crates/sim_map/tests/fixtures/diagonal_reachability.ron`; the test compares against that file,
  so no production seam is needed. Expected: equal, because a diagonal band's narrowest pinch is between the
  concave corners on both sides, which the clip does not move (a three-cell band is `√2` wide before and after). A
  difference is stop rule 4. A guard that must stay green.
- **T-W3: `routes_and_contact_agree_on_the_clip`.** Every route of T-W2 passes `segment_is_passable` leg by leg, and
  `nearest_reachable_point` of a goal in `T(X)` lands behind the foot by at least `r`. Red on `main` for the second
  half.
- **T-M1: `the_foot_is_a_wall_and_beyond_is_blocked`.** On the fixture: every diagonal constraint run of kind `Wall`
  lies on a cut's foot and every foot is covered; every triangle with its centroid in some `T(X)` is `Blocked`;
  every other triangle carries the label `main`'s rule gives its centroid cell (a reference labelling written in
  the test from the pathfinding plan's D-2). Red on `main`.
- **T-L: `lane_cuts_ignore_diagonal_walls`.** `LaneCuts::build` on the fixture and `showcase_canyon` equals the
  recorded `main` value (cut list and `max_edge_crossings` on a map with no cut). A guard.
- **T-C1 (`clearance_field_tests.rs`): `cut_cells_never_overstate_clearance`.** For each cut cell, `clearance_at` is
  at most the largest disc (in eighths) inside its closed half behind the foot, by an exact enumeration on the
  1/64 lattice. Red on `main` where the corner quadrant admitted more.
- **T-T1 (`ramp_traversal_tests.rs` neighbour, new file section in `diagonal_walkability_tests.rs`):
  `segments_ending_beyond_the_foot_are_not_connected`.** Endpoints in `T(X)` refuse; segments between legal points
  agree with `main` (L-1) over a dense sample. Red on `main` for the first half.
- **T-P1: `buildings_and_nodes_refuse_cut_cells`.** `can_place_building` on a footprint covering a cut cell returns
  `DiagonalCliff`; resource placement and map validation refuse likewise. Red on `main`.
- **T-P (performance record, `#[ignore]`d measurement in an example, not a test):** `NavMesh::build` time of
  `showcase_canyon` before and after, recorded in the evidence (stop rule 7 at 1.2×).
- Existing files that must stay green unedited, except for pinned values on maps with cuts (re-recorded with a
  reason line, §7.1): `navmesh_tests`, `funnel_tests`, `wall_contact_tests`, `lane_tests`, `ramp_*`,
  `reachability_tests`, `pathfinding_properties`, `validation_tests`, `validation_golden_tests`, `map_gate_tests`,
  `wall_off_tests`, `resource_footprint_tests`, `determinism_tests`.

### 6.2 `sim_core`

- **T-G1 (`movement/geometry.rs` unit): `swept_bodies_refuse_the_outer_triangle`.** The hexagon test against a
  brute-force reference on a sample of segments and radii, in all four directions, including tangency (not overlap)
  on the foot. Red on `main`.
- **T-G2 (integration, new `crates/sim_core/tests/diagonal_cliff_movement_tests.rs`):
  `a_unit_ordered_to_a_step_corner_stops_behind_the_foot`.** On `showcase_canyon`, a ground unit of each distinct
  catalog radius (found by property, never by slug) ordered to a cut cell's outer corner ends at least `r` behind
  the foot (exact, `beyond` of the shifted line false) and never stands beyond it in any tick. Red on `main`.
- **T-G3: `crowds_pressed_on_a_diagonal_stay_behind_it`.** Twenty units of the smallest radius attack-move along a
  ground diagonal of the fixture map in a crowd; every tick, every body's centre is at least `r − ε` behind every
  foot, with `ε` the contact layer's documented penetration bound of the default pipeline (the same bound the
  existing wall tests use; **verify** its name in `wall_contact_tests.rs`). Red on `main`.
- **T-G4: `spawns_and_blinks_avoid_the_outer_triangle`.** Production egress, a death spawn and a Blink aimed at
  `C` place no body beyond the foot. Red on `main`.

### 6.3 `client`

- **T-K′ (`diagonal_cliff_tests.rs`, edited): `brink_drop_under_a_body_is_bounded_<map>`.** The sampling rule becomes
  the simulation's own: a centre is admitted when `sim_map`'s wall contact for that radius reports it free (the
  `Pathfinder` of the map). The test then asserts a drop of at most 0.2 in cut cells too, keeps 0.2 elsewhere, and
  keeps reporting the convex half-cut quadrants (B-250) as the drawing plan's Amendment 1 does. Red on `main` (3.0 in
  cut cells). The drawing plan's independent `diagonal_runs` stays the test's reference for where cuts are.
- **Mesher goldens (`mesher_golden_tests.rs`) unchanged** through WP1 and WP2: the proof that the predicate moved
  without change and that the simulation change reaches no drawing.
- **Review capture** (§7.6): the `brink_<r>` rows re-rendered with the unit at its deepest legal point.

---

## 7. Determinism, checksum, goldens, measured worlds and throughput

### 7.1 Checksum section and schema

- **New section `diagonal-cuts`**, after the map section and before the clearance field: the number of cuts, then
  per cut in row-major order its cell index (`u32`), direction (two `i8`) and `lb`, `t_hi` (`i8`). The cuts are a
  pure function of the hashed cells, as the clearance field is of cells and structures, and the checksum already
  hashes exposed navigation state; the section makes the walkable rule a hashed fact, so a replay recorded under the
  whole-cell rule fails at its first checkpoint with a schema mismatch instead of diverging mid-battle, and a
  predicate disagreement between two builds shows at tick 0.
- **Schema 65**, provisional, next free at merge. The `CHECKSUM_SCHEMA_VERSION` doc gains: "Schema 65 adds the
  map's diagonal cuts, a section `diagonal-cuts` (their count, then each cut's cell index, direction, foot level
  and highest threshold), after the map (plan `2026-12-02-diagonal-cliff-walkability` D-1, §7.1). The number is the
  next free at merge."

### 7.2 Goldens and the four-build proof

Both golden replays (`golden_replay.ron`, `golden_replay_orders.ron`) fight on `default_arena`, which has no cut
(§1.5), and `DEFAULT_SANDBOX_CHECKSUM`'s map is flat (**verify** in the census).

**Lemma L-2.** On a map with no cut, every function this plan changes returns what it returned on `main`: the edge
grid has no diagonal wall, no label changes, the clearance marks nothing new, the endpoint test and the placement
tests are false, and the section is the count 0. So such a world's state evolves byte-identically, and only the
checksum's bytes change (the schema number and the empty section).

The procedure of the vision plan's §5, as the death-spawns plan ran it:

1. **Latent proof.** With the section left out of the encoding and the schema at `main`'s number, both goldens and the
   sandbox reproduce every recorded checkpoint on native debug and release and on `wasm32-wasip1` debug and release
   (`CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime --dir=<real tree path>"`): **8 of 8**, plus the sandbox on four.
2. Then the section goes in, the schema steps to the next free number, and the checkpoints are re-recorded under
   "Re-recorded for plan 2026-12-02-diagonal-cliff-walkability WP2 (checksum schema M -> N): the checksum also
   encodes the map's diagonal cuts (empty on this map), so every checkpoint changed. No behaviour did: with the
   section left out at schema M, both fixtures reproduce as recorded for <the previous header>." The four builds
   reproduce the new values.
3. If `main` takes the number first, the merge repeats step 2 with the next one.

A golden that moves in step 1 is stop rule 2.

### 7.3 Matrix

`sc2_who_wins_matchup_matrix_tests` and `sc2_battle_benchmarks_tests` build flat 64×64 maps (`GameMap::new` with one
level); `sim_fixtures::matchup` adds rectangular level regions, which have no concave corner and so no cut
(**verify** in the census). By L-2 their outcomes are byte-identical; the matrix is run once in WP2 to show it.

### 7.4 Measured worlds and the harness census

**Census (WP0).** A scratch probe (`~/scratch/diagonal-walk/census/`, never committed) prints the cut count of every
map that a measured set builds, through the same constructors: the harness battles and held-out worlds
(`sim_fixtures::harness`, `mirror`), the traces (`trace::*`, including wall-clearance's crowd scenes if merged), the
sandbox, the matchup regions, the throughput rows, the golden maps, `sim_core` and `sim_map` tests that load
`showcase_canyon`, and the client scenarios (`showcase`, `showcase_effects`, `skirmish`, `default_battle`, all on
`showcase_canyon`). Worlds with 0 cuts are predicted byte-identical (L-2) and checked by digest in WP2.

**Worlds that may move** are those on `showcase_canyon` whose units reach a cut cell's half: the showcase seeds, the
effects showcase, the skirmish run, and the `showcase_canyon` throughput row. For each, WP2 records the first tick
whose world differs and the first body that stood in some `T(X)` on `main` at that tick (a trace probe reading
`beyond` per body). A move without such a body is unexplained and stops the package (stop rule 3). A battle whose
winner flips through this is restated under the owner's rule of 2026-11-24 (movement over matchup claims) and is not
a bug unless a unit's behaviour is broken (charter §8). No layout or rule is chosen to keep a winner (owner,
2026-11-20).

### 7.5 Throughput

Measured as the death-spawns plan's Amendment 1 did: `valgrind --tool=callgrind` instructions at 0 and at 300
measured ticks per row, the difference over 300, on `main` and on the branch in **one** session under one hold of
`~/scratch/gate.lock`, release benchmark binaries, one scenario each. Bars:

- **B1.** The 64×64, 400-unit row (54.44 M per tick at `08f73156`; re-measured on `main` in the session) rises by at
  most 0.5 %. It has no cut, so this measures only the endpoint test's early-out (D-9).
- **B2.** Every flat row rises by at most 0.5 %.
- **B3.** The `showcase_canyon` row rises by at most 2 %, and its instructions per tick, converted with the session's
  instructions per second of the 400-unit row, project at least 50 ticks per second (Q0093's bar).
- **B4.** Native ticks per second of every row stay at least 25 (CI's `--floor`), reported with the load average.

A bar missed is stop rule 7.

### 7.6 Review capture

Under `~/scratch/diagonal-walk/review/`, the drawing plan's layout (`contact_sheet.png`, `README.txt`):

- the `brink_0.3125` and `brink_0.5` rows: the same staging by property, the unit now at its deepest legal point
  in a cut cell (the corner direction, `r` behind the foot) and at the nearest legal point to the cell's centre;
  columns `main` (the drawing plan's capture, copied and named as a copy) and `wp2`;
- one overview of each `showcase_canyon` diagonal with a crowd pressed against it (T-G3's scene on the shipped map).

Every GPU command runs once per lock:
`WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.json with-gpu-lock <command>`.

---

## 8. Coordination with the movement work

Two movement packages are in flight on 2026-11-27:

- **Wall clearance WP1** (branch `wall-clearance-wp1`, plan `2026-11-29-wall-clearance`): edits
  `movement/locomotion.rs`, `locomotion/follow.rs`, `sim_fixtures::trace` and the golden fixtures.
- **The contact layer's acceptance** (Q0143 (c), plan not yet written): ships the Gated contact layer C′
  (merged latent at `a5a3df79`) without WP2's gated intent, after a full acceptance run.

**Files.** This plan edits terrain and geometry queries only: `sim_map` (`diagonal.rs`, `navmesh/mod.rs`,
`pathfinding.rs`, `traversal.rs`, `grid.rs`, `validation.rs`), `sim_core/src/movement/geometry.rs`, `scenario.rs`,
`checksum.rs` and `checksum/encoding.rs`, and the client mesher's `diagonal.rs`. It edits no file under
`movement/` other than `geometry.rs`, no steering, solver, contact or locomotion file. Neither movement branch
touches those files (checked at `2516a068`); `checksum.rs` conflicts only in the schema line and doc, as every schema
package does.

**Interfaces.** Movement reaches the clip through `Pathfinder::{segment_is_passable, wall_contact,
nearest_reachable_point, find_path*}` and `GameMap::ground_segment_is_connected`, whose signatures do not change. A
diagonal wall gives wall contact a diagonal normal, which chamfered footprints already give, so the contact
solver's and C′'s terrain transfer (B-220) need no change. **Verify** in WP2 that C′'s terrain rule has no axis
assumption (its tests on chamfered footprints, if any, or T-G3 under the Gated pipeline value).

**Order.**

1. **WP0 and WP1 may land at any time.** WP1 changes no behaviour (mesher goldens unchanged, no simulation file's
   behaviour changes, no schema).
2. **WP2 lands after wall-clearance WP1 and after the contact-layer acceptance package** merge to `main`, one at a
   time, and re-bases on them. Reason: both measure showcase worlds and re-record goldens. Landing WP2 first would
   move their showcase baselines mid-acceptance; landing it after makes WP2's own census and measured-world
   comparison run against the movement that ships. Their measured worlds without cuts are unaffected either way
   (L-2).
3. **If either package stalls for more than a week**, WP2 may land first. The census then hands that package the list
   of its measured worlds with cuts, which must be re-baselined on the merged tree before its acceptance runs.
   The orchestrator decides.
4. WP3 follows WP2.

---

## 9. Acceptance

1. T-D1, T-D2, T-W1, T-W3, T-M1, T-C1, T-T1, T-P1 (`sim_map`), T-G1 to T-G4 (`sim_core`) and T-K′ (`client`) green;
   guards T-W2 and T-L green.
2. Every existing test green; pinned values move only on maps with cuts, each with a reason line naming this plan.
3. Mesher golden hashes, pick hashes and `terrain_tests` counts unchanged through WP1 and WP2.
4. The latent proof 8 of 8 (plus the sandbox), the re-record with its header, and the four builds reproduce it.
5. The census lists every measured world; those with 0 cuts byte-identical; those with cuts explained per §7.4.
6. Throughput bars B1 to B4 hold, figures in the evidence file.
7. `cargo gate package` green on the final tree, run by the verifier agent (charter §4).
8. Records: `DESIGN.md` §4 (B-251 fixed; B-246's status points here; B-250 unchanged unless Q0146 says otherwise),
   §5 if a throughput figure is restated, the evidence file
   `docs/evidence/2026-12-02-diagonal-cliff-walkability.md`, the drawing plan's Amendment 2 (T-K's cut cells now
   bounded; the predicate lives in `sim_map`), this plan's `## As built`, the README row.

---

## 10. Work packages

One package per branch in its own worktree, `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, large
outputs under `~/scratch/diagonal-walk/`. Never run a workspace test outside `cargo gate`; the verifier runs
`cargo gate package` on each package's final tree.

**WP0: census and red tests** (branch `diagonal-walk-wp0`; may merge with WP1).
1. The census probe (§7.4), output in evidence §1.
2. `sim_map::diagonal` with the stub `of_block` returning `None` (documented as the WP0 stub, no TODO marker,
   charter §1.1) and `beyond`; the fixture and `independent_cuts` in `sim_map` test support.
3. T-D1, T-D2, T-W1 to T-W3, T-M1, T-L, T-C1, T-T1, T-P1, T-G1 to T-G4, T-K′; new `suites.ron` entries:
   `sim_map/diagonal_walkability_tests` and `sim_core/diagonal_cliff_movement_tests`, CPU class, triggered by
   `crates/sim_map/src/**` and `crates/sim_core/src/movement/**` (**verify** the rule form against neighbouring
   entries). Run each new target alone; record red outputs in evidence §2. Guards pass.

**WP1: the predicate moves to `sim_map`** (no behaviour change).
1. `DiagonalCut::of_block`, `marching_level`, `GameMap::diagonal_cut` with the early-out (D-9) and its
   `// PERFORMANCE RATIONALE:` block; module `//!` docs (responsibility, how it fits, invariants: pure function of
   nine cells, at most one cut per cell, no ramp in the block).
2. The client's `Cut` built from `DiagonalCut`; `cut_level` removed from the client; its module docs point to
   `sim_map::diagonal`.
3. Green: T-D1, T-D2; mesher golden hashes, `terrain_tests`, `diagonal_cliff_tests`, `cliff_boundary_tests`
   unchanged. No simulation file changes behaviour; no checksum changes (golden replays run unchanged).

**WP2: the clip** (after §8's order).
1. D-3 (mesh), D-4 (clearance), D-5 (endpoint test), D-6 (placement, validation, scenario order cells), D-8; split
   helpers so every function stays within 100 counted lines; update module docs of `navmesh/mod.rs` (Invariants:
   constraints now include each cut's foot; triangles beyond it are `Blocked`), `traversal.rs`, `pathfinding.rs`'s
   clearance model and `geometry.rs`.
2. Green: everything of §9.1. Matrix run once (§7.3).
3. Checksum section and schema (§7.1); the latent proof, re-record and four builds (§7.2), in their own commit.
4. Census comparison of measured worlds (§7.4) and throughput (§7.5); evidence §3 to §5.

**WP3: client review and records.**
1. Review capture §7.6; T-K′ figures in the evidence.
2. Records of §9.8.

---

## 11. Stop rules

Stop and report to the orchestrator, with the evidence, when:

1. The mesher golden hashes, pick hashes or `terrain_tests` counts change in WP1 or WP2.
2. A golden or the sandbox moves in the latent step (§7.2), or a world with 0 cuts is not byte-identical.
3. A measured world moves with no body in an outer triangle on `main` before its first difference (§7.4).
4. T-W2 finds a route lost or gained for some radius.
5. A shipped map, scenario or start loadout places a node, watchtower, structure or order cell on a cut cell, or
   map validation of a shipped map fails.
6. T-K′ finds a drop above 0.2 in a cut cell (a run end included), or T-W1 needs a tolerance.
7. A throughput bar of §7.5 fails, or `NavMesh::build` on `showcase_canyon` is more than 1.2× slower. The fallback
   for B1 and B2 (the endpoint test on the hot path) is to move the endpoint test from
   `ground_segment_is_connected` into the callers whose endpoints are not body positions, listed by audit, with L-1
   as the argument for the rest; that is an amendment, not an agent's choice.
8. The mesh fails `ConstraintRecovery` on any map, or a diagonal wall crosses another constraint.
9. A movement file beyond `geometry.rs` would need an edit.
10. A GPU child cannot get the physical GPU or a real shader fails to load (charter §1.2).

---

## 12. Files

| File | Change | WP |
|---|---|---|
| `crates/sim_map/src/diagonal.rs` (new), `lib.rs` | `DiagonalCut`, `of_block`, `marching_level`, `GameMap::diagonal_cut`, `beyond`; T-D1 | 0, 1 |
| `crates/sim_map/src/navmesh/mod.rs` | cut table in `EdgeGrid`, diagonal `Wall`s, `Blocked` labels, contact-free cells, docs | 2 |
| `crates/sim_map/src/pathfinding.rs` | clearance marks the cut cell's centre; docs | 2 |
| `crates/sim_map/src/traversal.rs` | endpoint test in `ground_segment_is_connected`; docs | 2 |
| `crates/sim_map/src/grid.rs`, `error.rs` | `PlacementFailureReason::DiagonalCliff`; building and resource placement | 2 |
| `crates/sim_map/src/validation.rs` | node, watchtower and start footprints off cut cells | 2 |
| `crates/sim_map/tests/diagonal_walkability_tests.rs` (new), `support/` | §6.1 | 0 |
| `crates/sim_map/tests/clearance_field_tests.rs` | T-C1 | 0 |
| `crates/sim_core/src/movement/geometry.rs` | the hexagon test; T-G1 | 0, 2 |
| `crates/sim_core/src/scenario.rs` | order cells on cut cells refused | 2 |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs` | section `diagonal-cuts`, schema | 2 |
| `crates/sim_core/tests/diagonal_cliff_movement_tests.rs` (new) | T-G2 to T-G4 | 0 |
| `crates/sim_core/tests/fixtures/golden_replay*.ron`, sandbox constant | re-record (§7.2) | 2 |
| `crates/client/src/terrain/mesher/diagonal.rs` | `Cut` from `DiagonalCut`; `cut_level` removed | 1 |
| `crates/client/tests/diagonal_cliff_tests.rs` | T-K′ | 0 |
| `crates/gate/suites.ron` | two new targets | 0 |
| `DESIGN.md`, `docs/evidence/2026-12-02-diagonal-cliff-walkability.md`, drawing plan, this plan, `docs/plans/README.md` | records | 0, 3 |

---

## 13. Out of scope and recorded decisions

- **The outer triangle walkable by the low side** (§3 option C). Rejected for now: it splits a cell's level for every
  per-cell rule. A low body stands 0.707 from the drawn foot at a step's outer corner (D-2), recorded as a minor
  deviation of detail. It can come back as its own plan.
- **Convex half-cut corners (B-250), ground and void.** Not clipped here; draft Q0146 asks the owner. The mechanism
  generalises: the half cut's foot through the edge midpoints is a diagonal of the quarter lattice, so a second cut
  kind in `sim_map::diagonal` would clip it the same way. It would move `default_arena` (20 rectangle corners) and
  so the goldens' behaviour, which is why it is a question and not a scoping decision.
- **Picking** stays on the grid (drawing plan §11). On the low half of a cut cell a click now lands on terrain no unit
  can reach; the order's goal is clamped by `nearest_reachable_point`, as for any wall.
- **Cliff movers.** No ground mover crosses cliffs today (`MoverType::CliffWalker` moves as ground). A future cliff
  mover would treat the foot as it treats a cliff edge, since both are mesh `Wall`s with level tags on either side.
- **Diagonals at other slopes** keep whole-cell walkability, as their drawing keeps `main`'s geometry (drawing plan
  §11).

---

## 14. Bug rows

Registered in `DESIGN.md` §4 by this commit (owner: "track the current overhang as an open bug until it lands"):

```
| B-251 | The simulation's walkable high ground of a 45° staircase step cell reaches the cell's outer corner, half a cell beyond the straight diagonal cliff drawn since plan `2026-12-01-straight-diagonal-cliffs` (B-246, Q0136 (c)): a ground body at the step's outer corner or centre stands over the drawn low floor, 3.0 below its plateau for terrain radius up to 0.5 (25 of 28 ground archetypes; that plan's D-8 and T-K). The owner answered Q0139 with a fourth option: keep the straight look and clip the walkable half cell along the same line, as StarCraft II shows straight diagonal cliffs with neither floating high-ground units nor low-ground rock clipping. On `showcase_canyon`, 24 cells (number provisional, next free at merge) | open; planned by [`2026-12-02-diagonal-cliff-walkability`](docs/plans/2026-12-02-diagonal-cliff-walkability.md): the cut predicate moves to `sim_map`, the navigation mesh walls each cut's foot and blocks the triangle beyond it, and clearance, traversal and placement follow |
```

B-246's status column ends "a unit at a step's outer corner or centre is drawn over the low floor (owner question
Q0139, default keep)"; it now ends "…over the low floor: B-251 (Q0139 answered: clip the simulation to the drawn
line)". B-250 is unchanged, with a pointer to Q0146.

---

## 15. Owner question (filed as [Q0146](../questions/closed/0146-convex-cliff-corner-walkability.md))

```
# Q0146: Should units also keep off the cut corners of square cliffs (B-250)?

- **Asked:** 2026-12-02
- **Blocking:** no
- **Default until answered:** (a) only diagonals are clipped; B-250 stays open

## Question

Following your answer to Q0139, plan 2026-12-02-diagonal-cliff-walkability clips the walkable ground of 45°
diagonal cliffs to the drawn line, so no unit floats there. The same kind of overhang exists, smaller, at every
outer corner of a square plateau (B-250): the drawing trims each such corner with a short 45° cut (one eighth of
the cell), and a small unit standing right in the corner is drawn hanging 2.84 world units over the cut (5.84 on a
two-level corner). Both maps have these corners (20 on default_arena).

## Options

- **(a) Leave square corners as they are (default).** Only diagonals are clipped. B-250 stays an open presentation
  bug.
- **(b) Clip the corners in the simulation too**, the same mechanism: units keep their radius from the short 45°
  line, so they stop about 0.09 cells earlier in a corner. This changes movement near every plateau corner, so
  battles on default_arena (the golden replays) move; it would get its own package after the diagonal one.
- **(c) Draw square corners sharp instead** (no 45° trim on convex corners). No simulation change; plateaus get hard
  right-angled corners.

Recommendation: (b), since it is the rule you chose for diagonals applied to the remaining case, after the diagonal
package has landed; (c) if you prefer to keep movement untouched.

## Answer
```

## Amendment 1 (orchestrator, 2026-11-28): WP2's order after the movement redesign ended

- **§8 order 2 is met.** Wall clearance WP1 merged (`edbac56b`). The contact-layer acceptance package will not land:
  the owner's stop rule closed Q0143 and Q0147 as (a), so `Solver` stays shipped (evidence
  `docs/evidence/2026-12-02-contact-layer-acceptance.md` §5). WP0 and WP1 merged at `1c0f922c`. WP2 builds now,
  against the shipped `Solver`.
- **§8's "verify C′'s terrain rule"** is withdrawn: C′ does not ship. The latent `Gated` and `Legacy` pipeline values
  keep their tests green and are reported, not judged.
- **Ordering with movement work on `Solver`.** Per `2026-12-03-movement-work-on-solver` WP-W2 (§8.3 of this plan),
  diagonal WP2 goes before WP-W2. Its census hands WP-W2 the list of measured worlds it moved.
- **Schema:** the next free at merge (main 63; `transport-load` holds 64 and missiles the next after it). WP2 marks
  its number provisional.
- **Q0146 (b)** (clip convex cliff corners in the simulation) stays a separate package after WP2. WP2 does not build
  it.

## Amendment 2 (orchestrator, 2026-11-28): WP2's two deviations, accepted

From the WP2 evidence (`docs/evidence/2026-12-02-diagonal-cliff-walkability.md` §4 to §8).

1. **Guard T-W2 (stop rule 4).** Against WP0's record, 28 pairs at radius 0.75 lost a route, all inside the fixture's
   two three-cell diagonal bands. WP0's record had joined samples through funnel fallback routes no body can walk, and
   counted a disc of radius 0.75 as fitting in a √2-wide band only by reaching into the outer triangles the clip
   removes, which is exactly the overhang B-251 forbids. The guard now counts funnel routes only and compares pairs
   where the disc fits on both trees. Every sample the clip unseated (12) must overlap a removed outer triangle, and
   none may newly fit. The record is re-made on `main` with the new test. Accepted: the change measures the guard's
   stated purpose (no legal route lost) and is not fitted to the clip's output, since every unseated sample is
   explained by the geometry the plan removes.
2. **D-1, the cut summary in `GameMap`.** The five-read early-out cost +1.7 % on B1 and +5.5 % on the canyon, beyond
   bars B1 and B3. `GameMap` keeps one bit per cell marking its cut cells. It is built with the map and dropped by
   every mutable access to the cells, so it cannot go stale, and a unit test checks that it never hides a cut.
   Accepted as a performance deviation with its `PERFORMANCE RATIONALE`; D-1's "never cached" is amended to "never
   cached beyond the cells' immutable lifetime".
3. The other deviations listed in the evidence (separating axes instead of the Liang–Barsky slab, the hashed
   `Pathfinder::diagonal_cuts`, the T-W3 start cell, `check_labels`, the new error variants and the site refusal) are
   accepted as recorded there.

## Amendment 3 (orchestrator, 2026-11-29): WP4, convex corners bevelled in the simulation (Q0146 (b); B-250)

The owner answered [Q0146](../questions/closed/0146-convex-cliff-corner-walkability.md) **(b)**: clip the convex
corners of square plateaus in the simulation too, with the same mechanism as diagonal cliffs, in its own package after
WP2 (merged at `e20a8b30`). Units keep their radius from the drawn 45° bevel line, so none floats over the drop. The
bevelled look stays. Simulation and drawn cliff edges must agree everywhere, and the `default_arena` goldens are
re-recorded as needed. This amendment is that package, **WP4**. It is written against `main` at `6830f910`; line
numbers drift, so search for the quoted symbol. Claims not confirmed while planning are marked **verify**.

### A3.1 The drawn bevel, read from the mesher

The geometry below is taken from the code (`crates/client/src/terrain/mesher.rs`), not assumed.

- **Where it is drawn.** Dual cell `(di, dj)` is centred on grid point `C = (di, dj)`, the shared corner of its four
  cells (`dual_corner_cells`). `dual_corner_levels` gives each corner cell its marching level: plateau level, `-1` for
  abyss or off the map (`surface_class`), and for a ramp corner the level of its neighbours (rule R4). The dual cell
  draws `MARCHING_CASES[case]` at every threshold `t` of its run. A **lone high** corner (cases 1, 2, 4, 8, and each
  high corner of saddles 5 and 10) draws the region `CUT_BL = [CBL, B, L]` (and the rotations): the corner cell's
  centre and the two dual-edge midpoints next to it. `DualCell::marching_case` replaces only lone-**low** void cases
  (`VOID_NOOK_CASES`), and a full cut's `C` clears its cell's bit (module docs, **Diagonals**). Nothing else changes a
  lone-high corner.
- **The line.** For cell `X` with corner `C` in direction `(dx, dy)`, the two midpoints are `B = C − (0, dy/2)` on the
  cell edge `X|L₁` and `L = C − (dx/2, 0)` on `X|L₂` (`p_b`, `p_l`, … in `dual_cell_corners`). The removed triangle
  `{C, B, L}` has legs ½ and area ⅛ of the cell. The contour segment `seg(B, L)` carries the wall. `wall_profile_rows`
  puts every row at `p + d·k` with `k ≤ 0` along each **midpoint's own axis** `d` (`midpoint_d`), and the toe at
  `k = 0` is the midpoint itself. So the toe of the bevel's wall is exactly the segment `B → L`, on the line
  `dx·x + dy·y = dx·Cx + dy·Cy − ½`, at `1/(2√2) = 0.354` from `C`. The low floor is drawn up to it.
- **The profile behind it.** A row at axis offset `k` behind both midpoints lies on `dx·x + dy·y = (…) − ½ − k`, so at
  depth `k/√2` behind the toe along the normal `(dx, dy)/√2`. On a ground low side the foot ends at
  `k = FOOT_WIDTH = 0.22` (depth 0.156) and the rim top at `k = 0.37` (depth 0.262). On a void low side the setback is
  `WALL_JITTER_AMPLITUDE = 0.06`, so the rim top is at `k = 0.21` (`edge_setback`, `floor_inset`). The bevel's wall is
  therefore the axis profile compressed by `1/√2` along the normal.
- **Every threshold draws the same line.** A corner that is lone-high at several thresholds (a two-level drop) draws
  the same `B → L` toe at each of them, so one line serves the whole drop.

**The rule, stated in `sim_map`'s terms (D-1′).** Cell `X` has a **convex bevel** at corner direction `(dx, dy)` when:
1. the four cells of the dual cell at `C` (`X`, `L₁ = X + (dx, 0)`, `L₂ = X + (0, dy)`, `K = X + (dx, dy)`) are not
   ramps (their `marching_level` is `Some`). A dual cell with a ramp corner is excluded: see A3.10;
2. `level(X) > max(level(L₁), level(L₂))` in marching levels (convex, at some threshold; `K` may be high, a saddle);
3. `X` has no full cut in direction `(dx, dy)` (`DiagonalCut::of_block`). At a full cut's `C` the mesher clears `X`'s
   bit and draws the full chamfer, whose outer triangle contains `{C, B, L}`.

Walkability flags play no part, as in D-1: the drawing reads levels, abyss and ramps only.

### A3.2 Counts (planning figures)

From a scratch census (`~/scratch/b250-plan/convex.py`, never committed). It applies A3.1's rule to each map file's
`levels`, `terrain` and `ramps`, and its full-cut test follows `~/scratch/straight-diagonals/analysis/cuts.py`. WP4a
re-measures every figure with the production predicate.

| | `default_arena` | `showcase_canyon` | any `GameMap::new` map |
|---|---:|---:|---:|
| bevelled corners | **8** | **110** | **4** (the map's corners) |
| low side ground | 0 | 8 (corners of the central level-3 and level-2 plateaus, e.g. `(29, 26)`, `(26, 29)`) | 0 |
| low side void (abyss) | 0 | 86 | 0 |
| at the map border (an off-map neighbour) | 8 (the 4 map corners and the 4 abyss-band ends at the border) | 16 | 4 |
| dual cell with a ramp corner (excluded) | 0 | 0 | 0 |
| a full cut's `C` (no bevel, the cut covers it) | 0 | 24 | 0 |

These counts are per corner. The drawing plan's "20 on `default_arena`" counted (cell, corner, threshold) instances:
four level-2 corners at 3 thresholds plus four level-1 corners at 2. On `default_arena` every bevel lies at the map's
border, where the low side is off-map void. The 2.84 overhang of the Q0146 text does not occur there; the void-side
overhang does.

### A3.3 What a body loses, and the stop figure restated

Take corner `C` and the local frame with `X = [0, 1]²` and `C = (1, 1)`. On `main` a body of terrain radius `r` keeps
`r` from `X`'s two cliff edges only, so its deepest centre is `(1 − r, 1 − r)`, at depth `d₀ = (2r − ½)/√2` behind the
bevel's toe. Its disc reaches `r − d₀` beyond the toe. After WP4 the deepest centre is `r` behind the toe, while
`r ≤ 1/(2 − √2) = 0.854`; above that radius the two edges bind first and nothing changes. A body stops
`max(0, r − d₀) = max(0, 0.354 − 0.414·r)` cells earlier along the corner's diagonal:

| `r` | Archetypes | `main`: centre behind the toe | Earlier stop (diagonal) | Drop under the centre, `main` → WP4 (ground side) |
|---:|---:|---:|---:|---:|
| 0.3125 | 3 | 0.088 | 0.224 | 2.84 → 0 |
| 0.375 | 13 | 0.177 | 0.198 | on the foot or wall → 0 |
| 0.5 | 8 | 0.354 | 0.146 | on the wall → 0 |
| 0.5625 | 1 | 0.442 | 0.121 | rim → 0 |
| 0.75 | 1 | 0.707 | 0.043 | 0 → 0 |
| 0.875, 1.0 | 2 | ≥ 0.884 | 0 | 0 → 0 |

The wall is compressed by `1/√2` (A3.1), so a centre at depth `r ≥ 0.3125` behind the toe lies at axis offset
`r·√2 ≥ 0.442`, behind the rim top at 0.37. Every body at a bevel then stands on plateau, at drop 0, which beats the
axis cliff's 0.077. Q0146's "about 0.09 cells" is the smallest body's centre depth on `main` (0.088). The earlier stop
itself is the table's: 0.224 cells for the smallest body. This is a restatement of a figure, not a change to the
answered rule.

### A3.4 Design: the bevel through the existing clip (D-2′ to D-8′)

Notation: a bevel `V` of cell `X` with direction `(dx, dy)` has corner `C`, the toe line
`dx·x + dy·y = κ` with `κ = dx·Cx + dy·Cy − ½` (a half-integer, so `2κ` is an odd integer), and the open triangle
`T_V = {C, B, L}` beyond it, inside `X`. A cell can hold up to four bevels, one per corner. A one-cell pillar draws as a
diamond and walks as one. A cell with a full cut holds no bevel: the cut's "backed" condition (D-1 item 2) makes every
other corner of `X` non-convex.

- **D-1′ (the predicate, `sim_map/src/diagonal.rs`).** New `ConvexBevel { cell: (u32, u32), dir: (i8, i8) }` with:
  - `foot_constant_doubled() -> i64`: the odd integer `2κ`;
  - `beyond(p: SimVec2) -> bool`: `2·(dx·x_raw + dy·y_raw) > 2κ·2³²` in `i128`, with the overflow argument of
    `DiagonalCut::beyond`;
  - `BevelCorners`, a `Copy` 4-bit set in `DIRECTIONS` order with an iterator, and
    `ConvexBevel::corners_of_block(block: &BlockLevels) -> BevelCorners`, which applies A3.1's three conditions to the
    centre cell of a 3×3 block. It reads only the four cells of each corner's dual cell, and for condition 3 it calls
    `DiagonalCut::of_block` once.

  `GameMap::convex_bevels(x, y) -> BevelCorners` reads the block through `marching_level`. The cut summary of
  Amendment 2 becomes a **clip summary**: one bit per cell set when the cell has a cut **or** a bevel. It is built in
  `with_cut_summary` and dropped as before. `may_be_cut` is renamed `may_be_clipped`, and both `diagonal_cut` and
  `convex_bevels` return early on a clear bit. Amendment 2's one-read rejection of level-0 cells does **not** carry
  over: a level-0 cell is bevelled beside the void and at the map's corners, so the summary bit is the whole
  flat-ground early-out. Every map has at least its four corner bevels, so `CutSummary::any` is always true; the
  per-cell bit test does the work. The `// PERFORMANCE RATIONALE:` blocks of `with_cut_summary` and `diagonal_cut`
  are restated for the clip summary.
- **D-2′ (meaning).** `T_V` is terrain no ground unit enters, from any level. It is D-2 exactly, with `T_V` for
  `T(X)`: `X` keeps its level, vision, altitude and fog cell, and the low side is unchanged. The recorded minor
  deviation of D-2 extends to bevels: a low body stays out of `T_V`, which is drawn as low floor (at most 0.354 from
  `C`).
- **D-3′ (the mesh, `navmesh/mod.rs`).**
  1. `EdgeGrid` gains `bevels: Vec<u8>`, the `BevelCorners` bits per cell, filled in `EdgeGrid::new` from
     `GameMap::convex_bevels`. `contact_free_cells` marks a bevelled cell not contact-free.
  2. `CutFoot` stores the doubled constant (`k2 = 2k` for a cut, `2κ` for a bevel), and `side` compares
     `2·(dx·X + dy·Y)` with `scale·LATTICE_PER_CELL·k2`. `EdgeGrid::diagonal_kind` returns `Wall` for a diagonal unit
     lattice edge in the direction perpendicular to `(dx, dy)` whose doubled midpoint lies on the cell's cut foot **or**
     on one of its bevels' toes. A bevel is two unit diagonal edges on the quarter lattice (`LATTICE_PER_CELL` is 4):
     `(4Cx, 4Cy − 2dy) → (4Cx − dx, 4Cy − dy) → (4Cx − 2dx, 4Cy)`. Inside `X` the toe line is exactly the segment
     `B → L`, so "the midpoint lies in `X` on the line" is the whole test.
  3. `is_vertex` needs no change. `B` and `L` carry the axis wall straight through plus the bevel, so three incident
     constraints make them vertices. The quarter point between them carries one straight pair and stays a non-vertex.
     Where two bevels of one cell meet at an edge midpoint (the tip of a one-wide ridge), four constraints meet there.
  4. **No crossing.** `T_V` and its toe lie in `X`'s quadrant at `C`, and `B` and `L` lie on cliff edges. No terrain
     constraint enters a cell's interior. Two bevels of one cell lie in different quadrants and meet at most at an
     edge midpoint. A cut and a bevel never share a cell. Unlike a full cut, **structures and resource nodes may stand
     on bevelled cells** (A3.10), so footprint outlines can meet a toe. **Lemma L-4.** A footprint's outline is a chain
     of quarter-lattice unit edges (`FootprintShape::Box` with any half extents and chamfer, or `Outline`). Such an
     edge crosses one of the toe's two unit diagonal edges at an interior point only when it is the perpendicular
     diagonal of the same quarter square. *Proof:* an axis unit edge lies on a quarter line, and no quarter line
     passes strictly inside a diagonal unit edge's span, so they meet only at lattice points, which become vertices. A
     parallel diagonal is either disjoint or the same edge. ∎ The same edge is both a terrain `Wall` and a structure
     edge, which `stronger(terrain, structure)` in `ConstraintGraph::kind` already merges, keeping `Wall` (its rank is
     the highest). So the one case the mesh cannot take, a perpendicular diagonal across the toe, is refused at placement
     (D-6′ item 2), and `NavMeshError::ConstraintRecovery` still guards the invariant.
  5. `label_triangle`: a triangle whose centroid cell has a bevel whose `side((sx, sy), 3) > 0` is `Blocked`. The test
     runs **before** the resource and structure tests. Terrain is known to every player, so a bevel triangle under an
     unknown structure stays closed to a request that does not know the structure (the knowledge rules), which an
     `Open`-under-structure label would not guarantee. **Verify** that no consumer expects every triangle under a
     footprint to carry its occupant's label (search `TriangleKind::Structure` and `TriangleKind::Resource`). A
     centroid never lies on a constraint.
  6. Inherited with no code of their own: widths, TA*, the radius funnel (the bevel adds two obstacle corners, `B` and
     `L`, each of 135°, in place of `C`'s 90°), `segment_clear`, `nearest_blocking_point`, `obstacle_vertices_near`,
     `locate` and `walk`. A bevelled cell's centre lies 0.354 behind every bevel, so the cell-centre hint stays in an
     open triangle. The lanes are unchanged: `LaneCuts::build` reads axis edges and `usable` only, and `B` and `L`
     lie on the wall component of `C`.
- **D-4′ (the clearance field, `pathfinding.rs`).** `T_V`'s lattice points `C`, `B` and `L` lie on cliff edges, which
  are already marked. The field still overstates beside a bevel, because the nearest point of `T_V` to a lattice point
  can be the toe's interior. On a one-cell pillar `main` claims 4 eighths, but the diamond holds a disc of
  `0.354` (2 eighths). The invariant "never claim a disc that does not fit" needs a cap.
  - **Lemma L-3.** For a half-cell lattice point `p`, the nearest point of the closed `T_V` is `C`, `B`, `L` (marked
    walls) or the perpendicular foot on the toe. The foot lies strictly inside `B → L` only when `p` lies on the
    diagonal through `C` in direction `(dx, dy)`, because the along-line coordinate `dx·a − dy·b` is an integer
    strictly between those of `B` and `L`. On the outer side of that diagonal the nearest point is `C`. On the inner
    ray, the points `p_j = C − j·(dx, dy)/2` for `j ≥ 1` (`p₁` is `X`'s centre) lie at `(2j − 1)/(2√2)` cells from
    the toe's midpoint, which is `8·(2j − 1)²` in squared eighths. ∎
  - `ClearanceWorkspace` gains `caps: Vec<u32>` (squared eighths, `u32::MAX` for none). `mark_terrain_walls` fills
    them for every bevel by walking the inner ray from `j = 1` until the first marked wall point or the lattice edge.
    Past a wall on the ray the cap cannot bind: that wall is nearer than the toe. `write_cell_clearance` takes
    `min(16·best, cap)` before `isqrt`. The caps are terrain-only and stay valid when structures add walls, so both
    writes use them. The cost is one ray per bevel per terrain mark (rebuilds only), and the steady state allocates
    nothing.
  - The field is read only by the checksum (no behaviour reads `clearance_at`; checked: its only non-test callers are
    in `checksum.rs`). So the caps change hashed bytes, never a world's evolution. A3.7's latent form leaves them out.
- **D-5′ (traversal, `traversal.rs`).** **Lemma L-1′.** If `p` and `q` lie outside every `T_V`, the segment `[p, q]`
  meets `T_V` only if it crosses `X|L₁` between `B` and `C`, crosses `X|L₂` between `L` and `C`, or passes through
  `C`. *Proof:* L-1's argument with `T_V`'s three sides. The extra case is the vertex `C`, which the grid walk takes as
  one diagonal step `X → K` (or from `L₁` to `L₂`). `terrain_step_is_connected` refuses a diagonal step unless all
  four cardinal edges around it are connected, and `X|L₁` is not: `X` is higher than `L₁` with no ramp in the dual
  cell (A3.1 conditions 1 and 2), or `L₁` is void. ∎ So `endpoint_beyond_a_foot` also tests each endpoint against its
  cell's bevels (`ConvexBevel::beyond`). It stays out of line behind the clip-summary bits, as Amendment 2 left it.
  The module docs' "Diagonal cuts" section names bevels and L-1′.
- **D-6′ (placement).**
  1. **Bodies** (`sim_core/src/movement/geometry.rs`, `ground_footprint_connected`). For a touched cell's bevels, the
     segment is refused when it meets the open hexagon `T_V ⊕ (−r, r)²`. `T_V`'s legs are axis-aligned, so that region
     is the open **half-cell box at `C`** (`x` between `Cx − dx/2` and `Cx`, `y` likewise) widened by `r`, intersected
     with `dx·x + dy·y > κ − 2r`. `segment_overlaps_open_cut_box` takes it unchanged, with the box and the threshold
     `2κ·2³¹ − 2r` (raw, an integer). Its clipping vertices stay integers because the normal is `(±1, ±1)`. A new
     sibling `segment_meets_a_bevel` beside `segment_meets_outer_triangle` builds the box. Blink, unload, spawns,
     egress and effect placement inherit the test. The function's `// PERFORMANCE RATIONALE:` gains a line: bevels are
     read only on clip-summary cells.
  2. **Structures and resource nodes** (`GameMap::can_place_building_where`, `place_one_resource_footprint`) may cover
     bevelled cells (A3.10). The one refusal, `PlacementFailureReason::DiagonalCliff`, applies only when an outline
     unit edge crosses a toe unit edge (L-4). Map validation (`check_entity_placement`, `check_start_placement`) refuses
     the same case for shipped nodes and starts with the existing `EntityOnDiagonalCliff`. The census confirms that no
     shipped map or scenario has one; if one does, that is stop rule S-6. A footprint lies on cells of `X`'s level and cannot
     reach the lower `L₁` or `L₂`. So a `Box` reaches `X`'s quadrant at `C` with its own corner on `C`'s side, whose
     chamfer is parallel to the toe. The exception is a box small enough to lie inside the quadrant, which is
     **verify**. The vespene geyser's `Outline` (`placement_rules.ron`) has diagonal edges in both directions, so a
     geyser with one of its notches over a bevel is the realistic crossing. T-BM2 enumerates every catalog shape at
     every admitted quarter offset.
  3. **Scenario order cells are unchanged.** A bevelled cell's centre is 0.354 behind its bevels, so
     `standable_cell_centre` stays as it is.
- **D-7′ (the brink).** A3.3: drop 0 under the centre at every bevel, ground or void. At `B` and `L` the bevel's rim
  meets the axis rims, so samples near the ends read the axis profile's figures, at most the uncut 0.2 limit.
- **D-8′ (determinism).** Integer predicate in a fixed corner order. Exact `i128` half-plane and separating-axis tests,
  integer caps, no float, no hashed collection. `sim_map` and `sim_core` still build for `wasm32-unknown-unknown`.

### A3.5 Checksum section and schema

- **Section `convex-bevels`**, directly after `diagonal-cuts`: the count of bevelled cells, then per cell in
  row-major order its index (`u32`) and its `BevelCorners` bits (`u8`). It is read from `Pathfinder::convex_bevels`,
  built once with the pathfinder as `diagonal_cuts` is, so each checkpoint costs O(bevelled cells). As in §7.1, a
  replay recorded under the old rule then fails at its first checkpoint, and a predicate disagreement between builds
  shows at tick 0.
- **Schema: one step, the next free number at merge.** `main` is at 67. Another branch may take 68, and WP-W3
  (`leg_from`) takes one. WP4b marks its number provisional, and the `CHECKSUM_SCHEMA_VERSION` doc gains: "Schema N
  adds the map's convex bevels, a section `convex-bevels` (the count of bevelled cells, then each one's cell index and
  corner bits), after the diagonal cuts, and caps the clearance field beside them (plan
  `2026-12-02-diagonal-cliff-walkability` Amendment 3, A3.4, A3.5). The number is the next free at merge." If `main`
  takes the number first, the merge repeats A3.7 step 2 with the next one.

### A3.6 Tests (red first, constructed geometry)

Every test below is written in WP4a and fails on `main` for the stated reason unless it is marked as a guard. A test
that needs the clip is `#[ignore = "convex-bevel WP4b"]` until WP4b, as WP0 did.

**Support.** `crates/sim_map/tests/support/` gains `bevel_fixture()`, built cell by cell. It has:
- a one-cell pillar (four bevels, a diamond) and a 2×2 plateau;
- a one-wide ridge with a tip (two bevels meeting at an edge midpoint), a one-wide L turn and a one-wide jog;
- a saddle (two bevels at one point);
- a two-level corner (`X` = 2, `L₁` = 1, `L₂` = 0);
- a void-side corner and a map corner;
- a convex corner whose dual cell has a ramp corner (excluded), and a full cut's `C` (no bevel);
- one bevelled cell under each shipped footprint shape (square, and the chamfered contours found by property in the
  catalog, never by slug), and one under a mineral node.

It also gains `independent_bevels(map)`, A3.1's rule written from this text and never calling `sim_map::diagonal`.
New files: `crates/sim_map/tests/convex_bevel_tests.rs` and `crates/sim_core/tests/convex_bevel_movement_tests.rs`.
They get `suites.ron` entries if the crate defaults do not select them (**verify** against WP0's entries). The
catalog rule "diagonal cut rule" (`crates/sim_map/src/diagonal.rs` → `client/diagonal_cliff_tests`) already covers
the drawing side.

`sim_map`:
- **T-BV1 (unit, `diagonal.rs`): `the_bevel_follows_its_block`.** A table covers a lone-high corner, the saddle, a
  two-level corner, a corner with `K` high, a ramp in each of the four dual-cell positions (none), a ramp elsewhere in
  the 3×3 block (bevel kept, cut refused), a full cut's `C` (none), a void `X` (none), and all four directions.
  `beyond` is false on the toe, true one raw unit beyond and false one behind, in every direction. Green in WP4a: the
  predicate is complete there, since nothing in the simulation reads it yet.
- **T-BV2: `bevels_match_the_plan`.** `GameMap::convex_bevels` equals `independent_bevels` on the bevel fixture, WP0's
  diagonal fixture and both shipped maps. It pins A3.2's counts as re-measured by WP4a. A guard.
- **T-BW1: `no_disc_stands_beyond_a_bevel_<map>`.** This is T-W1 over each bevel's half-cell quadrant at the catalog's
  ground radii, on a 1/64 lattice. A centre closer than `r` to the toe on the high side, or beyond it, is refused by
  `wall_contact` or `segment_is_passable(p, p)`. Every centre at least `r + 1/64` behind the toe and `r` from the other
  walls is free. Red on `main`.
- **T-BW2: `no_route_lost_at_bevels_<map>`.** The route-loss guard of Amendment 2's form, on the bevel fixture,
  `showcase_canyon` and `default_arena`, for every radius:
  - classes are joined by funnel routes only;
  - pairs are compared only where the disc fits at both samples on both trees;
  - every sample the bevels unseat must overlap some `T_V`;
  - no sample may newly fit.

  The record `crates/sim_map/tests/fixtures/convex_bevel_reachability.ron` is made by the test in record mode, which
  is never the default. **It is re-made on WP4b's own base, in its own commit before the clip lands**, because funnel
  WP6 changes funnel routes (A3.9). **Expected:** no pair changes. A bevel removes only the tip of a protrusion. The
  pinch of a one-wide L turn, from the inner corner to the bevel's toe, is `3/(2√2) = 1.06 > 1`, so a one-wide passage
  keeps width 1. The expected unseated samples are the pillar's and the ridge tip's, at `r > 0.354`. A guard.
- **T-BW3: `routes_and_contact_agree_on_bevels`.** Every T-BW2 funnel leg passes `segment_is_passable`, and
  `nearest_reachable_point` of a goal in `T_V` lands at least `r` behind the toe. Red on `main` for the second half.
- **T-BM1: `bevels_are_walls_and_beyond_is_blocked`.** On the bevel fixture and both maps, every diagonal `Wall` run
  lies on a cut's foot or a bevel's toe, and every toe is covered. Every triangle whose centroid lies in some `T_V` is
  `Blocked`, including those under a structure or node. Every other triangle carries the label `main`'s rule gives
  it. Red on `main`.
- **T-BM2: `footprints_on_bevelled_cells_build_a_mesh`.** Every shipped footprint shape (the catalog's structures and
  node kinds, by property) is placed at every quarter offset where placement admits it over each corner orientation
  of a bevelled cell. `NavMesh::build` succeeds and T-BM1's labels hold. A constructed `Outline` with a perpendicular
  diagonal across a toe is refused with `DiagonalCliff`. Red on `main` for the refusal. On WP4b it is the proof of
  D-3′ item 4.
- **T-BL: `lane_cuts_ignore_bevels`.** `LaneCuts::build` on the three maps equals the recorded `main` value. A guard.
- **T-BC1 (`clearance_field_tests.rs`): `bevelled_cells_never_overstate_clearance`.** For each bevelled cell,
  `clearance_at` is at most the largest disc, in eighths, that stands in the cell outside every `T_V` and the other
  walls, found by exact enumeration on the 1/64 lattice. Red on `main` (the pillar claims 4, the true value is 2).
- **T-BT1: `segments_ending_beyond_a_bevel_are_not_connected`.** Endpoints in `T_V` are refused. Guard half
  `segments_between_legal_points_at_bevels_answer_as_on_main`: L-1′ over a dense sample, recorded on `main`. Red on
  `main` for the first half.
- **T-BP1: `structures_and_nodes_may_cover_bevelled_cells`.** Placement and map validation admit every catalog box
  shape on bevelled cells, as on `main` (A3.10). A guard that records the decision.

`sim_core`:
- **T-BG1 (unit, `movement/geometry.rs`): `swept_bodies_refuse_the_bevel_triangle`.** The hexagon test is checked
  against a brute-force reference in all four directions, including tangency on the shifted toe. Red on `main`.
- **T-BG2: `a_unit_ordered_into_a_plateau_corner_stops_behind_the_bevel`.** On one of `showcase_canyon`'s ground-side
  bevels and on a `default_arena` map corner, found by property, a ground unit of each distinct catalog radius is
  ordered an eighth of a cell inside `C`. It ends at least `r` behind the toe (exactly: `beyond` of the shifted line is
  false) and is never beyond it in any tick. For `r ≥ 0.875` its path equals `main`'s tick for tick (A3.3: the bevel
  does not bind). Red on `main` for the small radii.
- **T-BG3: `crowds_pressed_into_a_plateau_corner_stay_behind_the_bevel`.** Twenty bodies of the smallest radius
  attack-move into a ground-side corner. Every tick, every centre is at least `r − WALL_CONTACT_TOLERANCE` behind every
  toe (T-G3's bound). Red on `main`.
- **T-BG4: `spawns_and_blinks_avoid_the_bevel_triangle`.** T-G4's three cases, aimed at `C` of a bevel. Red on `main`.

`client` (`crates/client/tests/diagonal_cliff_tests.rs`):
- **T-BD: `the_simulation_bevels_where_the_mesher_cuts_<map>`.** For every dual cell of the bevel fixture, the
  diagonal fixture and both maps, and every threshold of its run: the mesher draws a lone-high half cut at corner `k`
  (`dual_corner_levels`, the corner's bit not cleared by a `full_cut`) exactly when `sim_map::GameMap::convex_bevels`
  reports a bevel there. The one exception is a dual cell with a ramp corner, which is counted and printed (0 on the
  shipped maps). It is the drawing-side twin of T-BV2 and stays green from WP4a on. A guard.
- **T-K″ (edits `brink_drop_where_the_simulation_admits_a_body_*`).** The convex half-cut quadrants are held to the
  same 0.2 limit as every other cell. Only ramp dual cells are still reported. Red on `main` (up to 3.0 on the
  fixture, per §4's row).
- **Mesher goldens, pick hashes and `terrain_tests` counts unchanged** throughout. WP4 changes no drawing.

### A3.7 Determinism, goldens and measured worlds (pre-registered)

**Census (WP4a).** WP2's probe (`~/scratch/diagonal-walk/census/`) gains bevel counts. Re-run it over every measured
set of §7.4 and of WP2's evidence §5: the goldens, the sandbox, the matrix including its three terrain-region battles
(each raised rectangle adds four corners), battles 31 and 33, the 36 canyon route traces, the throughput rows and the
harness worlds. Output goes to the evidence file.

**Prediction.** A world in which no ground body's swept square comes within its radius of any `T_V` on `main`
evolves identically, except for the checksum's bytes. Every function WP4 changes then answers as on `main`; the mesh
only adds constraints in bevelled cells. The probe extends WP2's per-tick probe: every living ground body against
every bevel, exactly on raw coordinates. Predicted:
- **Goldens and sandbox:** byte-identical behaviour. Their bevels lie only at map corners and border abyss ends.
- **Matrix, battles 31 and 33:** byte-identical, unless the probe lists a body at a map corner or a region corner.
- **Canyon traces:** may move where bodies reach the central plateaus' eight ground-side corners.

**The latent proof and the re-record.** This is the vision plan's §5 procedure, as WP2 ran it.
1. **Latent form:** every behaviour change in; the `convex-bevels` section and the clearance caps (D-4′, hashed but
   read by no behaviour) left out; the schema at `main`'s number. Both goldens and the sandbox must reproduce every
   recorded checkpoint on native debug and release and on `wasm32-wasip1` debug and release
   (`CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime --dir=<real tree path>"`): **8 of 8**, plus the sandbox on four.
   - **If a golden moves here**, the owner's answer allows it ("update the goldens as needed"), but only explained. On
     `main`, before or at the first differing checkpoint's tick, the probe must list a body within its radius of a
     `T_V`. The golden is then re-recorded under a behaviour header: "Re-recorded for plan
     2026-12-02-diagonal-cliff-walkability Amendment 3 WP4b: convex plateau corners are bevelled in the simulation
     (Q0146 (b)); <unit, tick, corner> first entered a bevel triangle on `main`." Its four builds must agree. A golden
     that moves with no such body is stop rule S-2.
2. **Then the section and the caps go in**, the schema steps to the next free number, and the checkpoints are
   re-recorded under: "Re-recorded for plan 2026-12-02-diagonal-cliff-walkability Amendment 3 WP4b (checksum schema
   M -> N): the checksum also encodes the map's convex bevels and the capped clearance field, so every checkpoint
   changed. No behaviour did: in the latent form at schema M, both fixtures reproduce as recorded for <the previous
   header>." The second sentence is replaced by step 1's explanation if step 1 moved a golden. The four builds
   reproduce the new values.
3. If `main` takes the number first, the merge repeats step 2.

**Measured worlds and their classification.** Release builds of `main` and of WP4b's latent form are compared byte
for byte on the set above (WP2's `scripts/measure.sh`, `scripts/worlds.py`), one session under the gate lock. Every
world that differs is classified as one of three kinds:
- **(i) explained.** The probe lists a body within its radius of a `T_V` on `main`, at or before the first differing
  tick. The world is recorded with its first tick, unit and corner. A battle whose winner changes is **restated** under
  charter §8 and the owner's rule of 2026-11-24 (movement over matchup claims): a minor deviation, not a bug, and no
  rule or layout is chosen to keep a winner (owner, 2026-11-20).
- **(ii) broken.** The first affected units are traced from the first differing tick. They may not stall at a bevelled
  corner, oscillate there, or give up on a reachable goal: give-ups per showcase seed may rise by at most 1 over
  `main`, as H-W6. A failure here is a bug row and stop rule S-3, never a restatement.
- **(iii) unexplained.** No such body. This is stop rule S-2. Example: a route that differs because the mesh's triangle
  indices shifted and a tie broke another way. The builder reports the trace and the orchestrator decides.

### A3.8 Throughput and mesh build

This is the procedure of §7.5: callgrind instructions at 300 and 0 measured ticks, on `main` and on the branch in one
session under one hold of the gate lock.
- **B1′.** The 64×64, 400-unit row rises by at most 0.5 %. It now has four corner bevels, so this measures the clip
  summary's bit test with `any` always true.
- **B2′.** Every flat row rises by at most 0.5 %.
- **B3′.** The `showcase_canyon` row rises by at most 2 %, and projects at least 50 ticks per second (Q0093's bar).
- **B4′.** Native ticks per second of every row stay at least 25, reported with the load average.
- **B5′ (T-P).** `NavMesh::build` with the clearance rebuild, on `showcase_canyon` and `default_arena`, at most 1.2×
  `main`'s instructions per rebuild (callgrind, load-independent), with vertex and triangle counts.

A bar missed is stop rule S-5. Its fallback (moving the bevel test off the hot path, as stop rule 7's) is an amendment,
not the builder's choice.

### A3.9 Order

WP4 edits `sim_map` (`diagonal.rs`, `grid.rs`, `navmesh/mod.rs`, `pathfinding.rs`, `traversal.rs`, `validation.rs`),
`sim_core/src/movement/geometry.rs`, `checksum.rs` and `checksum/encoding.rs`, the goldens and the sandbox constant. It
edits no other movement file, no steering, solver, contact or locomotion file, and no client source (tests only).

- **WP4a (census, predicate and red tests) may land at any time.** It adds `ConvexBevel`, `BevelCorners` and
  `GameMap::convex_bevels`, which nothing in the simulation reads yet, plus the tests, their support and the census.
  It extends the summary in `grid.rs` only if T-BV2 needs it. Otherwise that waits for WP4b, so WP4a changes no
  behaviour and no checksum. Its only overlap with in-flight work is `diagonal.rs`, which no other package edits.
- **WP4b (the clip) builds after these, one at a time:**
  1. **Funnel WP6 (B-255, plan `2026-11-19-partial-knowledge-funnel` Amendment 2, branch `funnel-wp6`).** It edits
     `navmesh/mod.rs` (+239 lines) and `funnel.rs`, and changes which free vertices keep an obstacle corner's circle.
     Every bevel adds two obstacle corners, exactly the vertices that rule reads. WP4b's route guard (T-BW2 record),
     its measured worlds and its throughput must be taken on the funnel that ships. **This order is not waivable.**
  2. **Movement WP-W2 and WP-W3 (plan `2026-12-03-movement-work-on-solver`) merged or stopped.** Neither edits a file
     WP4b edits (**verify** with `git diff --name-only` at WP4b's base), but both measure the showcase worlds and
     re-record goldens, and WP-W3 steps the schema. WP4b moves canyon worlds at the central plateaus' corners, which
     would shift their baselines mid-acceptance. Landing after them makes WP4b's census and classification run
     against the movement that ships.
  3. **Stall rule.** WP-W2 is stopped on Q0148/Q0154 today. If WP-W2 or WP-W3 has neither merged nor stopped within
     a week of funnel WP6's merge, WP4b may go first. Its census then hands that package the list of measured worlds
     WP4b moved, to be re-baselined on the merged tree before that package's acceptance runs. The orchestrator
     decides.
- **WP4c (review and records)** follows WP4b, or rides in its last commit.

### A3.10 Decisions and out of scope (recorded, so they can come back)

- **Dual cells with a ramp corner keep whole-cell walkability.** There the mesher still draws a half cut, with the
  ramp's edge suppressed (rule R6). L-1′ needs both legs to be unconnected cliff edges, which a ramp edge need not be.
  None occurs on the shipped maps (A3.2). T-BD counts them, and T-K″ reports them instead of limiting them.
- **Structures and resource nodes may cover bevelled cells**, unlike cut cells. StarCraft II builds against plateau
  edges (wall-offs at ramp tops), and refusing every plateau corner cell would change placement on every map. The only
  refusal is L-4's crossing case. The bevel triangle under a footprint is `Blocked` either way (D-3′ item 5), and T-BM2
  proves the mesh builds.
- **The void lone-low nook** (`VOID_NOOK_CASES`) draws plateau over a void cell's corner quadrant, where no unit walks.
  That is drawn ground without a body, not a body without ground. It is out of scope, like D-2's low-side deviation.
- **Map-corner bevels are included**, since the drawing bevels them (off-map is void). That is "everywhere" in the
  owner's answer.
- **No owner question is needed.** The answer fixed the rule; the choices above are scoping, recorded here.

### A3.11 Stop rules (WP4)

Stop and report to the orchestrator, with the evidence, when:
- **S-1.** Mesher golden hashes, pick hashes or `terrain_tests` counts change.
- **S-2.** A golden, the sandbox or a measured world moves with no body within its radius of a `T_V` on `main` before
  its first difference (A3.7 (iii)).
- **S-3.** A moved world shows broken behaviour (A3.7 (ii)).
- **S-4.** T-BW2 finds a pair that changes outside the unseated-sample rule. Or T-BD disagrees outside ramp dual cells.
  Or the census finds a ramp-corner bevel on a shipped map.
- **S-5.** A bar of A3.8 fails.
- **S-6.** `ConstraintRecovery` fails on any map or footprint placement (T-BM2), or a coinciding toe and chamfer edge
  loses its `Wall` kind.
- **S-7.** T-K″ finds a drop above 0.2 outside ramp dual cells, or T-BW1 or T-BC1 needs a tolerance.
- **S-8.** A movement file other than `geometry.rs` would need an edit.
- **S-9.** A GPU child cannot get the physical GPU, or a real shader fails to load (charter §1.2).

### A3.12 Work packages

One branch per package, each in its own worktree with `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`
and large outputs under `~/scratch/convex-bevel/`. The verifier runs `cargo gate package` on each final tree
(charter §4).

**WP4a: census, predicate, red tests** (branch `convex-bevel-wp4a`; any time).
1. The census (A3.7), in the evidence file's new §10.
2. D-1′'s `ConvexBevel`, `BevelCorners`, `corners_of_block`, `foot_constant_doubled`, `beyond` and
   `GameMap::convex_bevels` (evaluating the rule without the summary), with module `//!` docs covering the rule,
   A3.1's reading of the mesher and the invariants (a pure function of the 2×2 dual cell plus the cut test; at most
   four bevels per cell; none in a cut cell or a ramp dual cell).
3. The tests of A3.6, with T-BV1, T-BV2, T-BD and the guards green and the rest `#[ignore]`d, plus the suites
   entries. Each new target is run alone, and the red outputs go in evidence §10.

**WP4b: the clip** (branch `convex-bevel-wp4b`; after A3.9).
1. Re-make the T-BW2 and T-BT1 records on the base, in their own commit.
2. D-1′ summary, D-3′, D-4′, D-5′, D-6′ items 1 and 2, and the docs of `navmesh/mod.rs` (Invariants: the constraints include
   each bevel's toe, and the triangles beyond it are `Blocked`), `traversal.rs`, `pathfinding.rs`'s clearance model
   and `geometry.rs`. Every function stays within 100 counted lines.
3. Every A3.6 test green. The matrix is run once.
4. The section, the caps in the hash, the schema step, the latent proof, the re-record and the four builds (A3.5,
   A3.7), in their own commit.
5. The measured-world classification (A3.7) and throughput (A3.8), in evidence §11 and §12.

**WP4c: review and records.**
1. **Review capture** under `~/scratch/convex-bevel/review/`, in the drawing plan's layout: a `showcase_canyon`
   ground-side corner and a void-side corner, with `brink_0.3125` and `brink_0.5` bodies at their deepest legal point,
   columns `main` and `wp4b`. Every GPU command runs once per lock:
   `WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.json with-gpu-lock <command>`.
2. **Records:**
   - `DESIGN.md` §4: B-250 fixed, with A3.3's figures and the commit.
   - §5, if a throughput figure is restated.
   - The evidence file, §10 to §13.
   - The drawing plan `2026-12-01-straight-diagonal-cliffs` gets its next amendment: T-K's convex quadrants are now
     limited (T-K″), and B-250 is fixed by this amendment.
   - This plan's `## As built`, and its row in `docs/plans/README.md`.
   - **Close Q0146:** add `## Resolution` (what changed, in which commits, pointing to this amendment), then
     `git mv docs/questions/closed/0146-convex-cliff-corner-walkability.md docs/questions/closed/`. Then point the
     Q0146 links in `DESIGN.md` (B-250) and in this plan to `closed/`.

### A3.13 Acceptance (WP4)

1. All A3.6 tests green, guards included. Every existing test green. Pinned values move only for a reason this
   amendment names, each with a reason line. These are mesh and path digests on maps with bevels, which is every map,
   so the pins of `navmesh_tests`, `validation_golden_tests` and `resource_footprint_tests` are expected to move.
2. Mesher goldens, pick hashes and `terrain_tests` counts unchanged.
3. The latent proof 8 of 8 plus the sandbox, or every move explained (A3.7). Then the re-record and the four builds.
4. The census covers every measured set. Every moved world is classified (i), with nothing in (ii) or (iii).
5. Bars B1′ to B5′.
6. `cargo gate package` green on WP4b's final tree, run by the verifier agent.
7. The records of WP4c, Q0146 closed.

### A3.14 Files

| File | Change | WP |
|---|---|---|
| `crates/sim_map/src/diagonal.rs` | `ConvexBevel`, `BevelCorners`, `corners_of_block`, `GameMap::convex_bevels`; T-BV1 | 4a |
| `crates/sim_map/src/grid.rs` | the clip summary (`may_be_clipped`) | 4b |
| `crates/sim_map/src/navmesh/mod.rs` | `EdgeGrid::bevels`, `CutFoot` doubled constant, `diagonal_kind`, `contact_free_cells`, `label_triangle` order; docs | 4b |
| `crates/sim_map/src/pathfinding.rs` | clearance caps (L-3); `Pathfinder::convex_bevels`; docs | 4b |
| `crates/sim_map/src/traversal.rs` | endpoint test reads bevels; docs (L-1′) | 4b |
| `crates/sim_map/src/grid.rs`, `validation.rs` | the L-4 crossing refusal (`DiagonalCliff`, `EntityOnDiagonalCliff`) | 4b |
| `crates/sim_core/src/movement/geometry.rs` | `segment_meets_a_bevel`; T-BG1 | 4a (test), 4b |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs` | section `convex-bevels`, schema | 4b |
| `crates/sim_core/tests/fixtures/golden_replay*.ron`, sandbox constant | re-record (A3.7) | 4b |
| `crates/sim_map/tests/convex_bevel_tests.rs` (new), `support/`, `fixtures/convex_bevel_reachability.ron`, `clearance_field_tests.rs` | A3.6 `sim_map` | 4a, 4b (record) |
| `crates/sim_core/tests/convex_bevel_movement_tests.rs` (new) | T-BG2 to T-BG4 | 4a |
| `crates/client/tests/diagonal_cliff_tests.rs` | T-BD, T-K″ | 4a |
| `crates/gate/suites.ron` | new targets, if needed | 4a |
| `DESIGN.md`, evidence, drawing plan, this plan, `docs/plans/README.md`, `docs/questions/` | records, Q0146 closed | 4c |

## Amendment 4 (orchestrator, 2026-12-03): WP4b after its stop on S-2, the map's corners, the mesh's reach and the schema

WP4b (branch `b250-wp4b`, head `befbcf26`, base `5ddfd66b`) built the clip in its latent form and stopped on stop
rule S-2 (its evidence §12; its `## As built` note). The `enemy-press` harness world, seed 311, moves at tick 447 under
`Solver` and at tick 500 under `Horizon`. Its first body comes within its radius of a `T_V` only at ticks 463 and 698.
The cause the builder traced: the toe's ends `B` and `L` change the triangles that fan out from each bevel's corner
`C`, and on a map with few vertices those fans reach across the whole map. TA*, Demyen's widths and the funnel's
fallbacks read the triangulation, so requests whose channel crosses a fan change. In the contour corpus, 14 of 1,000
requests change. One partial-knowledge route of the `locomotion.rs` property becomes a 58-point portal-midpoint
fallback (B-267's class). The map-corner exit test is refused, as designed. The builder offered three options: (a)
count triangulation-driven moves as explained; (b) keep the open maps' fans local; (c) exclude the map's own corners
and border ends. This amendment chooses and restates WP4b. It is written against `main` at `7d773a3f` (schema 72).

**Decision, in short.**
1. The map's own corners and the abyss-band ends at the border **stay bevelled** (A3.10 stands). Excluding them would
   be a deviation that needs the owner, not a reading of Q0146. Q0172 is filed with default "keep", and WP4b follows
   that default (A4.1).
2. Option (b) in its strong form, "the triangulation outside the bevelled cell is byte-identical", is impossible for
   any conforming mesh (Lemma L-5). Its attainable form, **cavity locality**, is what WP4b already built. It becomes a
   proved invariant with a guard test, T-BM3 (A4.2).
3. Option (a) is adopted in a bounded, checkable form. A3.7 gains a class **(i-m) mesh-explained**: the first
   difference is traced to a navigation answer whose triangles lie in T-BM3's changed set. Every changed route is
   compared request by request. A clean route on `main` that becomes a fallback, a route-check refusal or no route on
   WP4b is a regression and is never restated. The 58-point route is such a regression. It is fixed before WP4b
   merges, not pinned (A4.3, A4.4).
4. A3.9 item 2 is met: WP-W2 and WP-W3 are paused by Q0159 (a), and their successor, Horizon WP16 step 2, is not
   built (A4.5).
5. Schema **74** (creep WP6 holds 73). The section `convex-bevels` and every held-back clearance cap of D-4′ go in
   (A4.6).

### A4.1 Are the map's corners convex cliff corners in Q0146's sense?

**What our mesher draws at the border.** `surface_class` returns `SurfaceClass::Void` (marching level −1) for a cell
off the map, the same class as `TerrainKind::Abyss` (`crates/client/src/terrain/mesher.rs`). An edge whose low side is
void, "the abyss or the map's border", is drawn as a cliff wall set back by `WALL_JITTER_AMPLITUDE` (module docs,
**Setback**), and "unwalkable abyss drops fade into the void backdrop" (`terrain/mod.rs`). So every map is drawn as an
island. Its edge is a cliff falling into the void, and a corner cell whose two outer neighbours are off the map is a
lone-high corner of its dual cell. It draws the 45° half cut `[C, B, L]`, exactly as an abyss-side plateau corner
does (A3.1). On `main` a body of radius 0.3125 standing in a map corner reaches `0.224` cells past the drawn toe, over
the void backdrop: the void-side overhang that A3.2 already recorded. Both shipped maps have this:
- `default_arena` has an abyss band (terrain `A`, rows 30 to 33, with a 4-wide bridge at columns 30 to 33) that reaches
  both borders. Its 8 bevels are the 4 map corners and the 4 band ends at the border, as A3.2 counts. The handover
  note "the arena has none" (no abyss) is corrected here.
- `showcase_canyon` has 16 border bevels among its 110.
- Every `GameMap::new` map, which means every harness and test map, has its 4 corner bevels.

**What 5.0.14 does at the map's edge.**
- The Galaxy Editor's playable area is a rectangle inside the full map, offset by a fixed buffer. Its "Playable Size"
  is "the actual area of a map in which units can path" (s2editor-guides, *Creating a Map*,
  <https://s2editor-guides.readthedocs.io/New_Tutorials/01_Introduction/005_Creating_a_Map/>). The buffer is
  "unplayable area around the map" (*Map Properties*,
  <https://s2editor-guides.readthedocs.io/New_Tutorials/01_Introduction/008_Map_Properties/>) [DOC].
- The edge is a pathing bound, not a cliff. Nothing in the data bevels it: the bounds are rectangles, and CliffData
  carries no pathing (§2 S1) [DATA, INF].
- Units walk into its square corners, and the buffer's terrain is drawn darkened, not as a drop [COMM, **verify** in
  the editor; no page found states it].

So 5.0.14 has no convex cliff corner at the map's edge, and our game has one because it draws the edge as a cliff.

**Reading.** Q0146 asks about "a small unit standing right in the corner … drawn hanging … over the cut". The map
corner is exactly that, with the void below instead of low ground. The question's own count, "20 on default_arena",
was all border instances: A3.2 shows every `default_arena` bevel lies at the border. The answer also accepted
"updating `default_arena` golden replays as needed", which only border bevels can cause. Q0146 (b) therefore covers the
map's corners.
- **Option (c), excluding them from the simulation only**, would bring back the drawn overhang the owner removed. It
  would break "simulation and drawn cliff edges agree everywhere". It is a deviation, not a faithful reading.
- **The faithful alternative to the bevel** changes the drawing: square map corners, walked square, as in 5.0.14. That
  is a change of look, and the answer said "the bevelled look stays". It is the owner's call.
- **Filed:** [Q0172](../questions/closed/0172-map-corner-bevels.md), not blocking, with default (a): keep the map's
  corners bevelled in drawing and simulation. Its option (b) is square map corners, only where both legs are the
  map's edge, since an abyss-band end is a real cliff corner. Its option (c), exclusion in the simulation only, is
  listed as not recommended.
- **WP4b follows the default.** If the owner answers (b), it becomes its own small package: the mesher stops cutting a
  dual cell whose high corner's two outer neighbours are both off the map; `corners_of_block` gains the same
  condition; T-BD keeps them equal; the goldens are re-recorded. It is not built into WP4b.
- Excluding the map's corners would not have removed the stop anyway. The interior bevels (94 on the canyon) re-apex
  their own fans too (A4.2), so A3.7 needs the class of A4.3 either way.

### A4.2 Option (b): local fans. The strong form is impossible; the attainable form is cavity locality

**Survey.**
- The mesh is a constrained Delaunay triangulation (`navmesh/cdt.rs`): incremental insertion with Lawson flips (the
  Bowyer–Watson cavity expressed as flips), constraint recovery by Sloan's edge flipping (S. W. Sloan, 1993), and a
  final Lawson pass. On a lattice, cocircular point sets are common, so ties go by insertion order.
- Inserting a point into a constrained Delaunay triangulation changes exactly its **cavity**: the triangles whose open
  circumcircle contains the point and which the point can see past constraints (L. P. Chew, "Constrained Delaunay
  triangulations", *Algorithmica* 4, 1989; Bowyer 1981 and Watson 1981 for the unconstrained cavity).
- Inserting a constraint segment changes only the triangles the segment crosses, which are then re-triangulated on
  each side.
- Delaunay refinement with Steiner points bounds triangle size, so every insertion would be local (J. Ruppert, *J.
  Algorithms* 18, 1995; J. R. Shewchuk, *Comput. Geom.* 22, 2002). Kallmann's local clearance triangulations refine
  the mesh for the same reason: path answers depend on triangle shape (M. Kallmann, "Dynamic and robust local clearance
  triangulations", *ACM ToG* 33(5), 2014).
- TA* itself searches the triangle graph, and its answers depend on the triangulation (D. Demyen and M. Buro,
  "Efficient triangulation-based pathfinding", AAAI 2006). StarCraft II's own mesh is a Delaunay triangulation (§2 S4),
  so it shares this property [INF].

**Lemma L-5 (no conforming mesh keeps the outside byte-identical).** Let `C` be a bevel's corner and `t` a triangle of
`main`'s mesh with vertex `C` whose wedge at `C` meets `X`'s quadrant and which has a vertex strictly behind the toe.
Then `t` is not a triangle of any mesh that walls the toe `B → L`. *Proof:* every ray from `C` into `X`'s quadrant
meets the segment `B → L`, at most ½ from `C`. Take a ray from `C` towards `t`'s vertex behind the toe. Close to that
ray inside the wedge, `t` contains points of `T_V` near `C` and points behind the toe, so the open segment `B → L`
crosses the interior of `t`. A constrained edge cannot cross a triangle, so `t` must be split. ∎ The hypothesis fails
only for a triangle lying wholly inside `T_V`, which needs footprint quarter points inside the bevel triangle; such a
triangle is `Blocked` and small, and does not reach outside the cell.

On an open map these triangles reach across the map: on the builder's 16 × 16 probe map (`~/scratch/b250/m58_*.txt`)
the corner fans are the only triangles that differ, and on `default_arena` the corner `(0, 0)` holds 18, reaching to
lattice point `(256, 0)`. Any conforming mesh, Steiner points
or not, therefore changes triangles far outside the bevelled cell. Splitting them at the cell's boundary would leave
T-junctions, which break the triangle adjacency TA* walks, or would need non-lattice Steiner points, which break the
mesh's exact integer predicates.
- Option (b)'s strong proof obligation cannot be met, and (b) is **rejected** in that form.
- Steiner refinement of open ground would make every fan local, but it changes every mesh and every route on every
  map. It is out of scope and recorded in A4.8.

**The attainable form: Lemma L-6 (cavity locality).** WP4b inserts the toe ends after every other vertex, in
row-major order, and then the toe constraints. Let `M` be `main`'s mesh and `M′` WP4b's. Let `R` be the set of
triangles of `M` that lie in the cavity of some toe end (open circumcircle containing it, visible from it) or are
crossed by some toe. Then every triangle of `M` not in `R` is a triangle of `M′`, with the same vertices and the same
label. `M′` re-triangulates exactly the region covered by `R`.
- *Proof sketch:* up to the last non-toe vertex, the insertion sequence is `main`'s, so the intermediate mesh equals
  `M` before constraints. WP4b must **verify** that `main` inserts its constraints after all vertices too. If it
  interleaves them, the lemma is restated with the toe ends inserted after `main`'s constraint pass.
- Each toe-end insertion flips only its cavity (Chew). Each toe recovery flips only the triangles it crosses (Sloan).
- The final Lawson pass flips only edges that are not locally Delaunay, and every edge outside the changed region was
  locally Delaunay in `M`. Strict `incircle` does not flip a cocircular tie. ∎
- Lemma L-6 is what the builder's 16 × 16 observation ("only the corner triangles differ") already shows. It is now a
  stated invariant and has a guard (A4.4, T-BM3).
- The `// PERFORMANCE RATIONALE:` block on `vertices` (`navmesh/mod.rs`) justifies an ordering for determinism and
  locality, not for performance. It becomes an ordinary comment that cites L-6, since the charter reserves that tag
  for performance (§2.3).

### A4.3 A3.7 restated: what explains a move, and what a move may not do

A3.7's census, prediction, latent proof and re-record stand, with these changes.

**Classes.** A moved golden, sandbox or measured world is classified by its first differing tick:
- **(i-g) geometry-explained:** A3.7's (i), unchanged. The probe lists a body within its radius of a `T_V` on `main`
  at or before the first differing tick.
- **(i-m) mesh-explained (new).** All three hold:
  1. at the first differing tick, the first differing unit (lowest entity id) received a navigation answer that
     differs between the trees: a path request, a re-plan, a route check, `nearest_reachable_point`, or a
     `segment_is_passable` or `locate` call that reads the mesh;
  2. that request's TA* channel, or the triangles it read, include on `main` a triangle of T-BM3's set `R` for that
     map;
  3. the route-quality rule below holds for that request.

  The trace is recorded in the evidence: the request, both answers and the first triangle of `R` in the channel.
- **(ii) broken** and **(iii) unexplained:** as A3.7. A move matching neither (i-g) nor (i-m) is (iii), which is stop
  rule S-2′. A3.7's example of (iii), "a route that differs because the mesh's triangle indices shifted and a tie broke
  another way", stays (iii) **unless** the shift is inside `R`.
- A battle whose winner changes under (i-m) is restated as under (i): charter §8, the owner's rule of 2026-11-24. No
  layout, seed or rule is chosen to keep a winner (owner, 2026-11-20).

**Route-quality rule (per request, never net).** On every route corpus WP4b measures, each request whose answer
differs is put in one of five buckets:
- **(q1)** a clean funnel route on both trees;
- **(q2)** clean on `main`, and on WP4b a portal-midpoint fallback, a route-check refusal or no route: a **regression**;
- **(q3)** the reverse of (q2): an improvement, recorded;
- **(q4)** a fallback on both trees;
- **(q5)** the answer changes because a sample now lies in or within `r` of a `T_V`: the clip itself, as T-BW2's
  unseated-sample rule.

The corpora are:
- the contour corpus of `contour_route_checksum`, 1,000 requests;
- the `locomotion.rs` property `a_fresh_route_passes_the_route_check_under_its_own_knowledge`, 541 routes;
- T-BW2's pairs;
- `exact_fit_routes_agree_with_the_oracle`;
- every route request the harness probe logs in a moved world.

**(q2) must be empty**, request by request. That a corpus keeps the same number of fallbacks (the contour corpus has 9
on both trees) does not excuse a request that moved from clean to fallback. A (q2) request is stop rule **S-10**. It is
handled as in A4.4.

**(q1) length changes.** Over its first 14 changed requests, the contour corpus shows clean routes whose length moves
by about ±30 world units in both directions. For example, `(13.0, 11.5) → (34.0, 37.5)` at r 0.9375 goes from 44.44
to 81.77, and `(25.0, 34.0) → (46.25, 21.0)` at r 0.8125 goes from 95.41 to 64.55 (`~/scratch/b250/routes_*.txt`).
This is TA*'s channel choice changing between homotopy classes when triangle shapes change. B-149's fix left the
choice sensitive to the triangulation, and the bevel only perturbs the triangulation.
- For each such request, WP4b checks whether the shorter of the two routes passes `segment_is_passable` leg by leg on
  **both** meshes and stays clear of every `T_V`.
- If it does, the longer answer was available-but-missed. WP4b registers a **new bug row**, "TA*'s channel choice
  misses a channel up to N world units shorter when triangle shapes change far from the route", with the requests and
  both lengths. Its number is the next free at merge, marked provisional.
- (q1) changes are then recorded and do not stop WP4b. They are neither better nor worse movement from the bevel: they
  are a pre-existing search defect, measured in both directions. Gating B-250 on TA*'s optimality would make this
  package fix a different bug.
- The sum of (q1) length changes per corpus is reported, not gated. A gate on a corpus total would be fitting to the
  corpus.
- The oracle-backed corpus (`exact_fit_routes_agree_with_the_oracle`) keeps its existing bound (worst ratio ≤
  `main`'s 1.0443), and that is a gate.

**Stop rules.**
- **S-2′** replaces S-2: a golden, the sandbox or a measured world moves and its first difference is neither (i-g)
  nor (i-m), or T-BM3 fails on any map.
- **S-10** is new: a (q2) request on any corpus.
- S-1 and S-3 to S-9 stand.

### A4.4 The 58-point fallback: fixed before WP4b merges; and the other reds

**Request.** Start `(41.388, 11.598)`, goal `(35.472, 41.428)`, r `0.7327`, on the property's 48 × 48 map with twelve
5.0.14 contours and half its cells known. On `main` it is an 11-point funnel route that the route check accepts. On
WP4b it is a 58-point portal-midpoint fallback that the route check refuses (`~/scratch/b250/dbgroute_*.txt`). Neither
endpoint is near a corner, so the change is (i-m)-explainable, and it is bucket (q2).

**It must be fixed. It is not pinned as B-267.**
- B-267's four pinned cases exist on `main` without bevels, and that pin records a defect that is already there.
  Pinning a fifth would record a regression this package introduces, which the route-quality rule forbids.
- The cause is a funnel or route-check defect that the new triangle shapes expose. It is B-267's class by its
  symptom. Whether it is B-267's **cause** is what the trace decides.

**WP4b resume step R3 (diagnosis, before any other new work).** Trace the request on both trees: TA*'s channel, the
funnel stage that gives up (fitted retry, zero-room retry of B-141's D-2, or refinement), and the obstacle vertices it
read. Two outcomes:
- **(R3-a) The cause is WP4b's own code.** Examples: the toe ends `B` and `L` entered as obstacle corners where funnel
  WP6's free-vertex rule should not keep their circle; a bevel corner treated as 90° instead of 135°; a `Blocked`
  label wrong in the fan. WP4b fixes it on its branch. A constructed red-first test pins the mechanism, not this
  request, and the property goes green with its four B-267 pins unchanged.
- **(R3-b) The cause is pre-existing.** The funnel or route check fails on this channel shape whatever made it.
  - *Shown by:* a constructed mesh without bevels that reproduces the failure on `main`. A different structure layout
    is acceptable; perturbing the request is not.
  - WP4b **stops and reports**. The orchestrator files the cause under B-267, or under a new row if the cause
    differs, and has it fixed as its own package. That is a short note if it is single-cause with an obvious test,
    otherwise a plan (charter §6).
  - WP4b rebases on that fix, and its merge waits for it. WP4b's other resume steps (R4 to R7) may run in the
    meantime, on the branch.

**The other reds.**
- **`production::exits::tests::an_exit_cell_at_the_map_corner_admits_the_terrain_disc`.** The refusal is correct: the
  corner cell's centre is `0.354` behind its bevel, less than the test's terrain radius 0.5 (D-6′).
  - The test's subject, inherited from the inner-radius plan, is that the terrain disc and not the collision ring
    decides the map's bounds. It moves to an edge cell that is not a corner: the rally at the middle of the left edge,
    `(0, 16)` on its 32 × 32 map.
  - It gains a second assertion: for that rally at the corner, the corner cell is refused for r 0.5 and the next
    candidate is taken.
  - Its name and doc state the bevel, with a reason line (A3.13 item 1). This is a test edit in `production/`, not a
    movement file, so S-8 is not touched.
- **`horizon_wp21_tests::{solver_is_unaffected_by_wp21, the_extension_speed_up_is_bit_identical}` and
  `horizon_wp23_tests::solver_is_unaffected_by_wp23`** pin `enemy-press` seed 311 checksums. Once the world is
  classified (i-m), and (ii)'s checks pass for its first affected units, they are re-pinned with the reason "plan
  `2026-12-02-diagonal-cliff-walkability` Amendment 4: the map's corner bevels re-apex the corner fans (Lemma L-6);
  first difference tick 447 (`Solver`) / 500 (`Horizon`), request <…>, triangle <…> of `R`".
  - Each test still compares the two pipelines or the two code paths it exists to compare, on the same tree.

**Accepted deviations of §12.2** (they follow from A3.6's guards, not from the results):
1. The endpoint test refuses the **open** `T_V`. Points on a bevel's legs stay legal, because T-BT1's guard counts
   them legal on `main`, and bodies are kept `r` away by D-6′ either way.
2. Map validation reports a node's toe crossing through `validate_resource_footprints` (`ResourceFootprintInvalid` /
   `DiagonalCliff`), since check 23 has no node shapes.

### A4.5 A3.9 item 2 for WP-W2 and WP-W3

A3.9 item 2 asks that WP-W2 and WP-W3 be "merged or stopped". Its stated reason is that WP4b's census and
classification should run against the movement that ships, and should not shift those packages' baselines while they
are being accepted.
- WP-W2 stopped on G-5 (movement plan Amendment 9).
- WP-W2 and WP-W3 were then paused by Q0159 (a) (closed): Horizon ships and their route mechanisms move to Horizon
  Amendment 7 WP16.
- WP16 step 1 (D-A3) is on `main` (`f5cc04fd`). WP16 step 2 (the held-leg rule) is **not built**, per the
  orchestrator. Its diagnosis is the movement plan's Amendment 9, and no package is scheduled.

Neither package, nor its successor, is measuring or re-recording, and WP-W3's schema step will not come. So the item
is **met**: "paused, with the mechanisms moved to another plan" reads as "stopped" here. What carries over is the stall
rule's hand-off (A3.9 item 3): WP4b's census list of moved measured worlds is handed to whichever package later builds
WP16 step 2, or any other successor of WP-W2 or WP-W3, to re-baseline on the merged tree before that package's
acceptance runs. The builder's reading in evidence §12.1 is confirmed.

### A4.6 The checksum step: schema 74 and the held-back caps

- **Schema 74**, provisional. `main` is at 72 and creep WP6 (branch `creep-wp6`) holds 73. If `main` passes 73 before
  WP4b merges, WP4b takes the next free number and repeats A3.7 step 2. If WP4b is ready before creep WP6, the
  orchestrator decides the merge order and renumbers whichever lands second. Schema numbers on `main` only rise.
- **What goes in, from `~/scratch/b250/caps/`.** The files are taken as diffs against `befbcf26` and re-applied after
  the base merge, not copied over files that `main` has changed.
  1. `pathfinding_with_caps.rs` → `crates/sim_map/src/pathfinding.rs`, the whole of D-4′:
     - `ClearanceWorkspace::caps`;
     - `cap_bevel_rays`, called after every terrain mark, with its `// PERFORMANCE RATIONALE:`;
     - `write_cell_clearance`'s `min(16·best, cap)`;
     - the module docs' Lemma L-3 paragraph.

     Every cap goes in. None is partial or held back, because they are read only by the checksum (D-4′).
  2. `clearance_field_tests_full.rs` → `crates/sim_map/tests/clearance_field_tests.rs`: T-BC1 loses its
     `#[ignore = "B-250: WP4b step 4 …"]` and runs on the bevel fixture, `showcase_canyon` and `default_arena`.
  3. `pathfinding_properties_full.rs` → `crates/sim_map/tests/pathfinding_properties.rs`: the brute-force clearance
     oracle gains the four map-corner toes (`corner_toes`, `toe_distance_eighths`), and the property's corner cells
     require 2 eighths.
  4. `apply_checksum.py <tree> 74`. It adds:
     - `encode_convex_bevels` and the `"convex-bevels"` section after `"diagonal-cuts"`;
     - the `CHECKSUM_SCHEMA_VERSION` doc and value;
     - the header bytes and `the_schema_is_74` in `checksum/encoding.rs`.

     The script asserts that each anchor occurs once. If `main`'s text has moved, the edit is made by hand to the same
     effect.
- **Then A3.7 step 2:** the four builds re-record both goldens and the sandbox under step 2's header, at schema 72 →
  74. The step-1 sentence ("No behaviour did: in the latent form at schema 72, both fixtures reproduce as recorded …")
  is true for the goldens and the sandbox, which did not move. Step 1 must still be completed on all four builds
  (A4.7 R2): only native release was run.

### A4.7 WP4b resumed: the steps, in order

On branch `b250-wp4b`, worktree `~/scratch/b250-wt`, `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/b250-wt`,
large outputs under `~/scratch/b250/`.
- **R0. Base.** Merge `origin/main` (`7d773a3f` or later) into `b250-wp4b`. Check the conflicts first, and do not
  chain a gate after the merge. Confirm `main`'s schema is still 72. Re-make the T-BW2 and T-BT1 records on the new
  base in their own commit, if they differ.
- **R1. Records and comment.**
  - The `vertices` comment becomes an ordinary comment citing L-6 (A4.2).
  - Verify L-6's premise about `main`'s order of constraints and vertices, and restate the lemma in the module docs'
    Invariants.
- **R2. T-BM3 `the_bevels_change_only_their_cavities_<map>`** (`convex_bevel_tests.rs`, guard). It covers the bevel
  fixture, both shipped maps, a 48 × 48 `GameMap::new` map and the property's 48 × 48 contour map.
  - A record mode (`SPACE_SCUFFLE_RECORD_BEVEL=1`, never the default) writes `main`'s triangles from the base commit
    to `crates/sim_map/tests/fixtures/convex_bevel_cavities.ron`: the vertex triples, sorted, with labels.
  - The test computes `R` on the recorded `M` from first principles: `incircle` against each toe end, the visibility
    rule, and the crossing test against each toe. It asserts L-6: `M \ R ⊆ M′`, and `M′ \ M` covers exactly the union
    of `R`'s area.
  - It prints `|R|` per map for the evidence. It also serves A4.3's (i-m) traces, since `R`'s triangles are what the
    traces look up.
  - Then complete A3.7 step 1's latent proof on all four builds: native debug and release, `wasm32-wasip1` debug and
    release (8 of 8, plus the sandbox on four).
- **R3. The 58-point fallback** (A4.4). The outcome (R3-a) fixes it on the branch. The outcome (R3-b) stops and
  reports, and the steps below continue on the branch while the fix is made elsewhere.
- **R4. Route corpora** (A4.3), request by request, with the five buckets:
  - (q2) must be empty apart from R3's request, which is handled there;
  - (q1) length changes are checked and get the bug row if confirmed;
  - the oracle gate holds;
  - the exit-test edit (A4.4).
- **R5. The checksum step** (A4.6), its own commit: schema 74, the section, every cap, re-record, four builds.
- **R6. Census and classification** (A3.7 as restated):
  - every measured set of A3.7, with `enemy-press` 311 among the first classified;
  - the horizon pins re-pinned only after their world is classified (i-m) and passes (ii);
  - throughput and mesh build to A3.8's bars. B5′ now includes `cap_bevel_rays`.
- **R7. WP4c** as A3.12, plus:
  - the new TA* bug row (if R4 confirms it);
  - this amendment's As-built line;
  - B-250's row: "WP4b lands after funnel WP6; A3.9 item 2 met (Amendment 4 A4.5)".

  Q0146 closes as A3.12 says. Q0172 stays open until it is answered and is not a merge condition.

Stop rules for the resumed package: A4.3's S-2′ and S-10, and S-1 and S-3 to S-9 of A3.11.

### A4.8 Decisions and out of scope (recorded)

- **The map's corners stay bevelled.** Q0172 asks the owner whether he prefers square map corners. The default is
  followed, and an answer of (b) is its own package (A4.1).
- **Steiner refinement of open ground** (Ruppert or Chew style), which would make every corner fan local and steady
  TA*'s channel choice on open maps, is out of scope. It changes every mesh and every route on every map, and it is a
  candidate fix for the new TA* row, not for B-250.
- **TA*'s channel-choice sensitivity** (A4.3 (q1)) is registered, not fixed here.
- **B-267's four pinned cases** are untouched. The fifth case is a regression of this package and is fixed (R3-a) or
  becomes a prerequisite (R3-b). It is never pinned.

### A4.9 Acceptance (WP4b) restated

A3.13 stands with these changes:
- **Item 3:** the latent proof on four builds (8 of 8 plus the sandbox), then schema 74 with the section and every cap
  of D-4′, re-recorded on four builds.
- **Item 4:** every moved world is (i-g) or (i-m), with nothing in (ii) or (iii).
- **New item 8:** T-BM3 green on every map it covers.
- **New item 9:** the route-quality rule. (q2) is empty on every corpus, R3's request included, with the property
  green and its B-267 pins unchanged. The oracle gate holds, and (q1) is reported, with the new bug row if R4
  confirms it.
- **New item 10:** the exit test and the horizon pins edited with reason lines, as A4.4 says.

## Amendment 5 (orchestrator, 2026-12-03): WP4b merges with R3's request as a known B-286 case

A4.4 made WP4b's merge wait for a fix of the request R3 traced (the 58-point portal-midpoint fallback of WP-K's
route-check property). R3 found its cause pre-existing (R3-b): the legal-only retry of TA* keeps only the first
`NAV_TA_STAR_TRIANGLE_VISITS` arrivals per state and drops the only channel whose pull is legal, and `main` at
`7d773a3f` fails the same request the same way with a known structure in the map's corner cell `(47, 0)` instead of the
bevel (evidence §13). The defect is registered as **B-286**; its fix needs a redesign of the retry, which its own plan
surveys.

- **A4.4's merge condition is replaced.** WP4b may merge with R3's request recorded as a known B-286 case in
  `a_fresh_route_passes_the_route_check_under_its_own_knowledge` (`movement/locomotion.rs`,
  `known_refused_routes`), beside B-267's four, with a comment citing B-286, evidence §13 and the `main`-only
  reproduction. The property stays strict for every other request: any other refused route fails it.
- **B-286's plan removes that entry**: its work package adds the check that the request is no longer refused and
  deletes it from the list. The entry is a record of a defect the bevels expose, not an accepted behaviour.
- A4.3's route-quality rule otherwise stands: (q2) stays empty on every corpus apart from this one request.
- The orchestrator's other two decisions on WP4b's R6 report: `Horizon`'s wall-shadow query
  (`blocking_segments_within`) counts as a navigation read for (i-m); B3′'s projected 48.4 ticks/s is Horizon's
  existing cost (`main` projects 48.9; the canyon row measures 51 natively on both trees), recorded, not a stop.

## As built (WP0 to WP3)

Built on branches `diagonal-walk` (WP0, WP1), `diagonal-walk-wp2` and `closing-wp` (WP3). Figures are in the evidence
file [`2026-12-02-diagonal-cliff-walkability`](../evidence/2026-12-02-diagonal-cliff-walkability.md).

| Package | Commits | What |
|---|---|---|
| WP0 | `4a90f380` (merged `1c0f922c`) | census, `sim_map::diagonal` stub, the red tests and their `suites.ron` entries |
| WP1 | `52acdae1` (merged `1c0f922c`) | the cut predicate in `sim_map`; the client's `Cut` built from `DiagonalCut`; no behaviour, golden or schema change |
| WP2 | merged `e20a8b30` (final `13fde65b`) | the clip: foot walls and `Blocked` triangles in the mesh, clearance, the endpoint test, placement and validation, the `GameMap` cut summary; checksum section `diagonal-cuts`, schema 66; Amendment 2's two deviations |
| WP3 | branch `closing-wp` | review capture (evidence §11, `~/scratch/closing-wp/diagonal-review/`) and the records of §9.8 |

Records: B-251 fixed and B-246's status pointing here (`DESIGN.md` §4); the drawing plan's Amendment 2; no
throughput figure of `DESIGN.md` §5 was restated (WP2's bars held, evidence §7). The review capture's brink poses
needed the review child staged at legal points; that edit was made for the capture only and not committed (evidence
§11). Amendment 3's WP4 (B-250): WP4a merged (`e6757e5e`); WP4b and WP4c are open, so this plan stays `Partly done`.

**WP4b (branch `b250-wp4b`, base `5ddfd66b`): stopped on S-2.** The clip is built in its latent form (no
`convex-bevels` section, no clearance caps, schema 72): every A3.6 test is green, the goldens and the sandbox reproduce
unchanged (native release), and the `sim_map` mesh and route pins are re-pinned with reasons. The `enemy-press` seed
311 harness world moves at tick 447 (`Solver`) and 500 (`Horizon`), before any body comes within its radius of a
`T_V` (first at 463 and 698): the toe ends change the corner triangles, which fan across open maps, and TA* and the
funnel read the triangulation. A partial-knowledge route in `locomotion.rs`'s property now falls back (B-267's class),
and the map-corner exit test is refused, as designed. Deviations recorded: the endpoint test refuses the open `T_V`
(not the closed half-plane: T-BT1's guard), node crossings are reported by `validate_resource_footprints`. The checksum
step (next free schema; 73 is creep WP6's, so 74), the census, throughput and WP4c wait for the orchestrator's decision
(evidence §12).

**WP4b resumed under Amendment 4 (R0 to R7; branch `b250-wp4b`, base `7d773a3f`).** R1, R2 `11661fca` (Lemma L-6 in
the mesh's invariants; T-BM3 green on five maps); R3 the 58-point fallback traced to the legal-only TA*'s visit cap,
reproduced on `main` with a structure in the map's corner cell (R3-b; its own plan); R4 `f47713ca` (contour
corpus: no (q2), the large length changes are fallbacks on both trees, so no TA* channel-choice row; the property's one
(q2) is R3's request, pending; the exit test moved to the map's edge); R5 `31d8bf8c` (schema 74, section
`convex-bevels`, every cap, goldens, sandbox and scene pins re-recorded); R6 (231 harness worlds and 27 canyon traces
moved, every one (i-m), none (ii) or (iii); matrix and battles 31, 33 byte-identical; `60c0640e` brought the rebuild to
1.193× `main`'s instructions); R7 review capture and records, Q0146 closed. Evidence §13, §14. Open: the four-build
proofs (queued on the gate lock) and the visit-cap fix, which WP4b's merge waits for.
