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

## P-1.2 Development iterations (before the freeze)

The large scenes and the validation seeds are development and validation tiers (§9.3); changes made after looking at
them are listed here with the numbers that drove them. The criteria and their readings (P-1.1) did not change.

- **Iteration 0** (first run of both arms; working tree before `a892069b`, which differs only by Changes 1–3): `big_choke` cells per order / full-map field:
  tile **0.128** (109,766 / 857,792; 167 corridor tiles at the start, 80 extensions adding 162 tiles), mesh **0.512**;
  route length 0.995 / 0.993; worst tick = budget. Extension then meant a new channel search from the goal to the stray
  unit, which often laid a parallel lane.
- **Change 1, both arms (`P.extAttach` = 4):** a unit outside the corridor is first joined to the nearest corridor
  element by a breadth-first walk over element adjacency (at most 4 steps); only if none is found is a channel searched
  from the goal. Tile: 0.128 → **0.077**; mesh: 0.512 → 0.512 (its extensions were few). Kept as the default.
- **Change 2, both arms:** field heap keys `dist × 2^20 + cell`, so equal costs settle in cell order as in
  `sim.js buildField` (the guide's tie-break rule). No metric changed on the diagnostic seeds.
- **Change 3, both arms:** with a group field, the remaining distance the stall rule compares with the group's arrival
  area is the walking distance to the **group goal** (it was that distance minus the goal–spot offset). No metric changed.
- **Diagnosis of criterion 3** (validation seeds 20261219, 9,600,001, 9,600,002): the same regression rows appear with
  `fullGroup` at unlimited budget, with fields built synchronously on request (`P.sync`), with the own spot's field
  inside the arrival radius (`spotNear`, deleted: identical numbers) and with Change 2 or 3. The cause is the **group-goal
  field** itself (one field per group, CR-§8): all units descend the same field and lose the lane spread that per-spot
  fields gave through chokes (choke flow, one firing case's reversals). It is not caused by the corridor, the budget or
  the one-tick "not ready" delay.

Frozen build: **`a892069b`** (`tools/prototypes/movement/`, defaults `budget` 8192, `tile` 16, `dil` 4, `extAttach` 4).
Raw outputs: `~/scratch/cleanroom-p1/F/` (not in the repository; every number below re-runs with the README commands).

## P-1.3 Results on the frozen build

### Large map (`node p1.js report`; one row per run, 400 units in `big_choke`, 120 in `big_fog`, 200 in `big_multi`)

| run | ticks | done | orders: cells / full-map field (ratio) | worst tick / budget | not-ready unit-ticks | route sum arm/full (worst unit) | rev/1k, revMax | ext (attached) | abstract nodes | maint cells | load-time (tile init cells / mesh points, ms) |
|---|---|---|---|---|---|---|---|---|---|---|---|
| choke_fullGroup_b0 | 3766 | 400/400 | 857792/857792 (1) | 857792 / ∞ | 400 | 1.0001 (1.0004) | 0.16, 10 | 0 (0) | 0 | 0 | 0 / 0 |
| choke_fullGroup_b8192 | 3807 | 400/400 | 857792/857792 (1) | 8192 / 8192 | 42000 | 1.0001 (1.0004) | 0.28, 17 | 0 (0) | 0 | 0 | 0 / 0 |
| choke_mesh_att0 | 3823 | 400/400 | 438922/857792 (0.5117) | 8192 / 8192 | 21609 | 0.9934 (0.9938) | 0.43, 12 | 9 (0) | 13950 | 0 | 5904 / 688 |
| choke_mesh_b0 | 3793 | 400/400 | 435513/857792 (0.5077) | 435513 / ∞ | 400 | 0.9934 (0.9938) | 0.26, 9 | 0 (0) | 3622 | 0 | 5904 / 683 |
| choke_mesh_b2048 | 3944 | 400/400 | 451355/857792 (0.5262) | 2048 / 2048 | 88065 | 0.9934 (0.9938) | 1.07, 22 | 33 (13) | 19459 | 0 | 5904 / 752 |
| choke_mesh_b32768 | 3804 | 400/400 | 435513/857792 (0.5077) | 32768 / 32768 | 5600 | 0.9934 (0.9938) | 0.28, 10 | 0 (0) | 3622 | 0 | 5904 / 739 |
| choke_mesh_b8192 | 3823 | 400/400 | 438922/857792 (0.5117) | 8192 / 8192 | 21609 | 0.9934 (0.9938) | 0.43, 12 | 9 (8) | 4786 | 0 | 5904 / 645 |
| choke_mesh_dil0 | 3783 | 400/400 | 418024/857792 (0.4873) | 8192 / 8192 | 20408 | 0.9916 (0.9921) | 0.36, 12 | 8 (7) | 3638 | 0 | 5904 / 635 |
| choke_mesh_dil8 | 3827 | 400/400 | 454110/857792 (0.5294) | 8192 / 8192 | 22400 | 0.9951 (0.9955) | 0.40, 12 | 0 (0) | 3622 | 0 | 5904 / 660 |
| choke_tile_att0 | 3698 | 400/400 | 109766/857792 (0.128) | 8192 / 8192 | 2880 | 0.9947 (0.9975) | 0.37, 12 | 80 (0) | 369543 | 0 | 3740468 / 0 |
| choke_tile_b0 | 3800 | 400/400 | 66456/857792 (0.0775) | 42231 / ∞ | 469 | 0.9947 (0.9977) | 0.37, 23 | 69 (66) | 12073 | 0 | 3740468 / 0 |
| choke_tile_b2048 | 3795 | 400/400 | 70350/857792 (0.082) | 2048 / 2048 | 9288 | 0.9947 (0.9977) | 0.39, 12 | 78 (71) | 12087 | 0 | 3740468 / 0 |
| choke_tile_b32768 | 3832 | 400/400 | 67757/857792 (0.079) | 32768 / 32768 | 864 | 0.9947 (0.9977) | 0.28, 10 | 64 (59) | 12066 | 0 | 3740468 / 0 |
| choke_tile_b8192 | 3835 | 400/400 | 66198/857792 (0.0772) | 8192 / 8192 | 2473 | 0.9947 (0.9977) | 0.34, 14 | 73 (71) | 12078 | 0 | 3740468 / 0 |
| fog_mesh | 2576 | 120/120 | 1060051/857792 (1.2358) | 8192 / 8192 | 15840 | — | 0.35, 4 | 0 (0) | 10682 | 0 | 24444 / 3008 |
| fog_mesh_stale | 2530 | 120/120 | 1012789/857792 (1.1807) | 8192 / 8192 | 6480 | — | 0.15, 3 | 0 (0) | 8237 | 0 | 18208 / 2131 |
| fog_tile | 2444 | 120/120 | 140747/857792 (0.1641) | 8192 / 8192 | 2090 | — | 0.30, 3 | 46 (38) | 35507 | 35524 | 3740468 / 0 |
| fog_tile_stale | 2428 | 120/120 | 134716/857792 (0.157) | 8192 / 8192 | 526 | — | 0.26, 3 | 45 (41) | 35145 | 35524 | 3740468 / 0 |
| multi_mesh | 3362 | 200/200 | max 0.517 over 11 keys | 8192 / 8192 | 18185 | — | 0.42, 14 | 57 (10) | 45806 | 0 | 5904 / 652 |
| multi_mesh_b2048 | 3941 | 200/200 | max 0.4572 over 11 keys | 2048 / 2048 | 97600 | — | 0.38, 13 | 231 (35) | 38979 | 0 | 5904 / 643 |
| multi_tile | 3229 | 200/200 | max 0.0543 over 10 keys | 8192 / 8192 | 1397 | — | 0.41, 7 | 169 (168) | 77535 | 0 | 7387714 / 0 |
| multi_tile_b2048 | 3264 | 200/200 | max 0.0617 over 10 keys | 2048 / 2048 | 5183 | — | 0.51, 9 | 176 (161) | 77424 | 0 | 7387714 / 0 |

Notes: `fullGroup` is the no-corridor control. Tile-arm load-time work (portal scan + intra-tile costs for every tile,
per radius class) is 3.74 M cells per radius class, i.e. about 4.4 whole-map fields, done once per map; mesh load
time is 5,904 outline points (645–750 ms in JavaScript). In `big_fog` every reveal bumps the belief version: the tile
arm's dirty-tile maintenance (35,524 cells) runs from the budget; the mesh is re-triangulated whole (3 s in total). Both
arms rebuild the component labels per version (whole map; a WP-C4 item for either arm). Mesh corridors stay large
because a Delaunay triangulation with points only on obstacle outlines has a few huge triangles over open ground
(largest 41,574 cells); dilation 0 or 8 moves the ratio only between 0.487 and 0.529.

### Existing scenarios (§9.4, `node p1.js check <arm> <full>`, 334 rows over dev, tricky and five validation seeds)

The `full` reference fails 4 rows against itself (absolute bars on seeds 9,600,002–9,600,003: firing incomplete 2,
surround enemyOv 0.033 and maxOv 0.43, fog revMax 3). Rows beyond those:

| Arm | Fails | Rows the reference passes but the arm fails |
|---|---|---|
| tile | 10 | 20261219 choke flow case 3 18.64/22 (0.847); 9,600,001 firing revMax 21 vs 4; 9,600,002 choke ovBig 22 vs 8; 9,600,003 choke maxOv 0.353; 9,600,004 choke flow case 5 15.57/18.33 (0.849), fog revMax 3 |
| mesh | 10 | 9,600,001 firing revMax 26 vs 4; 9,600,002 choke ovBig 19 vs 8, fog revMax 3; 9,600,003 choke maxOv 0.363; 9,600,004 choke flow case 5 0.849, firing revMax 20 vs 10 |
| fullGroup (control) | 7 | 20261219 choke flow 0.847; 9,600,001 firing revMax 26 vs 4; 9,600,003 choke maxOv 0.388 (+ 9,600,004 fog revMax 3 counted with the reference rows) |

Development set and adversarial list: no failing row for either arm. Budget ablation on the development set: tile and
mesh at 2048, 32768 and unlimited all pass every row; worst tick 2048 at budget 2048; unlimited needs at most 7,036
(tile) and 32,742 (mesh) cells in one tick. Worst tick over every existing case at the default budget: 8,192 for both.

### Criteria

| Criterion | arm (a) mesh | arm (b) tile |
|---|---|---|
| 1. cells per order ≤ 10 % (`big_choke`) | **0.512 — fail** | **0.077 — pass** (big_fog 0.164, big_multi max 0.054: reported) |
| 2. worst tick ≤ budget | pass (8,192 / 8,192 everywhere) | pass |
| 3. existing scenarios within §9.4 | **fail** (6 rows) | **fail** (6 rows) |
| 4. route length ≤ 1.05 × full | pass (0.9934, worst unit 0.9938) | pass (0.9947, worst unit 0.9977) |

**Choice by the pre-registered rule: neither arm passes all four → arm (a).** Arm (b) passes three of four criteria, and
arm (a) passes two. Criterion 3 fails for both arms and for the control for the same shared reason (P-1.2). The rule is
applied as written. [Q0262](../questions/open/0262-cleanroom-coarse-route-arm.md) asks the owner whether to keep that
result (default) or port arm (b) (recommended).

## P-1.4 Test seed (run once on `a892069b`, after the choice; nothing changed afterwards)

`node run.js sum held 9700001`, verbatim. Reference (`full`):

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.09
choke     cases=8 incomplete=0 rev/1k=0.54 revMax=2 flips/1k=0.02 wall/1k=12.9 stuck/1k=0.6 maxOv=0.276 ovBig=25 enemyOv=0 pushedOut=0 holdMoved=0 flow=7.47,16.98,8.33,14.39,12.81,10.98,9.12,13.64
surround  cases=8 incomplete=0 rev/1k=2.53 revMax=18 flips/1k=0.27 wall/1k=0.0 stuck/1k=6.8 maxOv=0.279 ovBig=33 enemyOv=0.004 pushedOut=0 holdMoved=0 fillSecs=5.7,5.3,7.3,4.4,4,4.6,7.2,4.5 att=58/92,39/73,37/98,18/62,30/106,13/116,44/76,49/97
firing    cases=8 incomplete=0 rev/1k=0.81 revMax=19 flips/1k=0.15 wall/1k=0.0 stuck/1k=8.5 maxOv=0.251 ovBig=60 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.55 revMax=3 flips/1k=0.61 wall/1k=0.0 stuck/1k=10.9 maxOv=0.158 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.47 revMax=3 flips/1k=0.07 wall/1k=15.8 stuck/1k=4.2 maxOv=0.172 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 41e8f393 cases=56
```

Chosen arm (a) (`P_OVERRIDE='{"coarse":"mesh"}'`):

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.09
choke     cases=8 incomplete=0 rev/1k=0.45 revMax=3 flips/1k=0.02 wall/1k=9.7 stuck/1k=0.4 maxOv=0.22 ovBig=7 enemyOv=0 pushedOut=0 holdMoved=0 flow=7.18,17.65,8.2,13.57,12.97,10.47,9.45,12.77
surround  cases=8 incomplete=0 rev/1k=2.53 revMax=18 flips/1k=0.27 wall/1k=0.0 stuck/1k=6.8 maxOv=0.279 ovBig=33 enemyOv=0.004 pushedOut=0 holdMoved=0 fillSecs=5.7,5.3,7.3,4.4,4,4.6,7.2,4.5 att=58/92,39/73,37/98,18/62,30/106,13/116,44/76,49/97
firing    cases=8 incomplete=0 rev/1k=0.81 revMax=14 flips/1k=0.17 wall/1k=0.0 stuck/1k=8.5 maxOv=0.252 ovBig=59 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.55 revMax=3 flips/1k=0.61 wall/1k=0.0 stuck/1k=10.9 maxOv=0.158 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.9 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.42 revMax=2 flips/1k=0.02 wall/1k=15.0 stuck/1k=5.3 maxOv=0.157 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 848c0999 cases=56
```

Against the §9.4 rows: no regression. Choke flow is 0.94–1.04 × the reference per case, ovBig 7 vs 25, firing revMax
14 vs 19, fog revMax 2 vs 3; surround, headon and blocked are unchanged. Arm (b) was not run on the test seed (the
pre-registration names the chosen arm only). The next prototype step rotates to seed 9,700,002.
