# Evidence: clean-room movement, prototype step P-1 (coarse route level)

Plan [`docs/plans/2026-12-20-cleanroom-movement.md`](../plans/2026-12-20-cleanroom-movement.md) §6 row P-1, D-4, D-5.
This file holds the P-1 section of the plan's evidence file `docs/evidence/2026-12-20-cleanroom-movement.md`, which
exists only on branch `cleanroom-wp1` when P-1 starts; whoever merges both moves this section there as §P-1.
Prototype: `tools/prototypes/movement/` (Node.js v20.19.2, no packages). Nothing here is authoritative.

## P-1.1 Pre-registration (written and committed before any arm was run)

The criteria are the plan's (§6, P-1). The interpretations below fix what each word means in the prototype. They were
committed before the first measurement of either arm and are not changed afterwards; any later doubt is written as a
note next to the result, never as a new reading.

**Arms.** `P.coarse` selects the route level; `full` (the default) is the unchanged prototype (one whole-map Dijkstra
per destination spot, unbudgeted), so the README baseline and every §9.4 reference number stay reproducible.

- `mesh` — arm (a): a Delaunay triangulation of the belief grid's obstacle outlines (outline lattice points at every
  outline corner and every second lattice point along straight outline runs; points are integers, so the orientation
  and in-circle tests are exact in doubles). It is a *conforming* stand-in for the CDT (no constrained-edge
  recovery); triangles are classified free when they hold a passable cell. Channel search: Dijkstra over free
  triangles from the goal triangle, cost = distance between successive edge midpoints, an edge usable by radius r when
  the largest wall clearance sampled along it is ≥ r. Corridor cells = the channel triangles' cells, dilated by
  `P.dil` = 4 fine cells (1 world unit).
- `tile` — arm (b): 16×16 fine-cell tiles (4×4 world units, CR-§3.1's "16×16 cells" read as cells of the 1/4-unit
  grid the fields use); one portal per maximal run of cell pairs passable for r across a tile edge, nodes on both
  sides; intra-tile edge costs by Dijkstra inside the tile with the field's own cost; per radius class. Channel
  search: Dijkstra over portal nodes from the goal tile until every target's best entry is fixed (stop when the popped
  key ≥ every target's best `node cost + 10 × octile distance`). Corridor cells = the cells of the channel tiles.
- Both: one field per **group goal** (not per destination spot), cached by (belief version, goal cell, radius class);
  the corridor is the union of the channels from every unit of the ordering group; the Dijkstra runs only on corridor
  cells; a unit outside a ready field's cells asks for an extension (its own channel added; the settled border cells
  re-expanded). All field, search-cell and tile-maintenance work runs from a per-tick budget counted in **cells
  expanded** (`P.budget` = 8192 by default, chosen before any measurement as roughly 0.3 ms at CR-§8's estimated
  30–40 ns per cell); a field that is not ready makes the unit steer straight at its goal (D-5). `fullGroup` (whole-map
  field per group goal, same budget) is the control that separates "group goal + budget" from "corridor".

**Large-map scenarios** (`bigmap.js`): `assets/maps/showcase_canyon.scmap.ron` read at run time and scaled 4× to 256×256
world units (1024×1024 fine cells): unpathable cells are rock, level changes are 1-unit cliff walls except along ramps.
- `big_choke` — the criterion scene: 400 runners in the south-west high ground ordered to the north-east high ground;
  the route crosses both ramps, the middle ground past the plateau, and the north-east ramp is closed by the 400-unit
  choke of `crowd400` (a 3-unit wall with a 6-unit gap).
- `big_fog` — 120 runners on the same route with three structures the player has not seen standing on it, so the
  belief version changes during the order.
- `big_multi` — eight groups of 25 (six of runners, two of radius-1 brutes: two radius classes) ordered at tick 1 to
  eight different goals, re-ordered at tick 500 (budget contention).

**Criteria, as measured.**
1. *Cells expanded per order ≤ 10 % of a full-map field:* for each order, the cells expanded for all fields of its
   (player, goal cell, radius class) over the order's life — every belief version, every extension, plus the tile
   arm's goal-tile search cells — divided by the cells one whole-map field from the same goal settles on the initial
   belief grid. Must hold for every order of `big_choke` (the criterion scene) and is reported for `big_fog` and
   `big_multi`. Tile-graph maintenance during play, triangulation rebuilds, component labels and abstract nodes are
   reported beside it, not added (both arms' load-time builds are excluded alike).
2. *Worst tick ≤ budget:* the largest number of cells expanded in one tick (fields + search cells + tile maintenance)
   ≤ `P.budget`, in every large scene and every existing scene.
3. *Every existing scenario within §9.4:* the development set, the adversarial list and each validation seed of §9.3
   (20261219 and 9,600,001–9,600,004, `held(seed, 8)`), run with the arm, checked row by row against the §9.4 bars with the `full` run as the prototype reference
   (`node p1.js check <arm>`); rows whose metric `run.js` does not compute (friends displaced, wall contact *before*
   the gap) are checked on the nearest computed metric and say so.
4. *Route length within 5 % of the full-map field's:* in `big_choke`, every 8th unit by id walks as a point (0.25-unit
   steps, terrain clamp, no other units) from its start to the group goal following the route query, once with the
   whole-map field and once with the arm's field; the sum of the arm's lengths ≤ 1.05 × the sum of the full field's.
   The worst unit's ratio is reported.

**Choice.** An arm passes when all four hold. Exactly one passes → that arm. Both pass, or neither → (a) (the plan's
tie rule), with the failures reported. **Ablations** (reported, not deciding): arm (a) vs (b); budget 2048 / 8192 /
32768 / unlimited; `fullGroup`; arm (a) dilation 0 and 8; stale-field fallback (`P.stale`: keep the previous belief
version's field until the new one is ready, instead of steering straight).

**Seeds.** Development and validation as §9.3 (validation seeds 20261219 and 9,600,001–9,600,004). The single test-seed
run on the frozen build uses seed **9,700,001** (`node run.js sum held 9700001` with the chosen arm and with `full`),
run once after the choice, reported verbatim, nothing fixed afterwards.
