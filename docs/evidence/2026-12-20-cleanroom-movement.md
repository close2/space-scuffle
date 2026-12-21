# Evidence: clean-room movement — the harness port of WP-C0 (2026-12-20)

Plan [`2026-12-20-cleanroom-movement`](../plans/2026-12-20-cleanroom-movement.md) WP-C0 ports the prototype's
scenario builders, unit types, generator and metrics (`tools/prototypes/movement/`) into
`sim_fixtures::harness::cleanroom` and `harness::metrics::cleanroom`. This file records every coordinate rounding
the port makes (§1), how each CR-§9 metric is read from world state (§1.2), and one information-only run of every
ported scene under `Horizon` next to the prototype's numbers (§2). Development set, the adversarial list and
validation seed 20261219 only; no test-tier seed (9,700,001+) and no forbidden held-out set was run.
Two prototype sections follow: §P-1 (prototype step P-1, the coarse route level; §P-1.4 is its one test-seed run,
9,700,001) and §P-R (the prototype reference after the design author's reply, plan Amendment 6 (a)).

## 1. Lattice: what the port rounds

Unit positions and goals need no rounding: the prototype snaps them to 1/4096 of a world unit (`q`), which a
`SimScalar` (Q32.32) holds exactly, and the port snaps with the same half-up rule. The prototype also rasterises every
wall on its fine grid with `Math.round(v / 0.25)` (`Grid.rect`); the port applies that same rule, so its walls lie
exactly where the prototype's do, on the quarter-cell lattice of plan D-6. A wall on whole cells becomes blocked map
cells; any other wall, a round rock and every structure becomes a structure entity whose pathing shape is the exact
outline (`sim_map::footprint`). The roundings below are therefore against the prototype's *nominal* values; against
its effective geometry only the border and the round rock differ.

| Scene | Prototype value | Lattice value | Why the purpose holds |
|---|---|---|---|
| every scene | half-unit border of blocked fine cells (`grid.border()`) | the map edge (no border cells) | the playable area is 0.5 wider on each side; no unit, goal or gap lies within 1.5 of the border, and every wall that reaches the border still closes against the map edge |
| `choke` (dev 2) `gapW: 1.75` | walls end at 15.125 and start at 16.875 | 15.25 and 17.0 (half-up), gap 1.75 kept | same width, shifted 1/8 north (the prototype's own raster) |
| `choke` (dev 3) `gapW: 3.25` | 14.375 and 17.625 | 14.5 and 17.75, gap 3.25 kept | as above |
| `choke` (held draws) | `16 ± gapW/2`, `32 + len` | quarter-cell half-up of each | identical to the prototype's raster |
| `t_mixed` gap | 19.3 .. 20.7 (1.4 wide) | 19.25 .. 20.75 (1.5 wide) | a runner (diameter 0.75) fits, a brute (2.0) does not |
| `t_holdchoke` `gapW: 2.6` | 14.7 .. 17.3 | 14.75 .. 17.25 (2.5 wide) | the holder (0.75) leaves 0.875 either side (prototype 0.925): single file for a runner (0.75), as intended |
| `t_overtake_push` `w: 3.6` | 13.2 .. 16.8 | 13.25 .. 16.75 (3.5 wide) | two slow units abreast (2.5) leave 1.0 in all, less than a runner's 0.75 on either side unless pushed aside |
| `t_rock` round rock, radius 4 | fine cells whose centre lies within 4 of (35, 20) | octagon on the quarter lattice: axis faces at 4.0, corners cut by 2.25 (diagonal faces at 4.07), 8 vertices | an outline has only axis and diagonal edges, so no 16-vertex circle exists; the octagon's reach matches the raster's within 0.07 |
| `t_corridor`, `t_sleeper`, `t_overtake` | walls at 13.5/16.5, 14.5/15.5, 12.5/17.5 | the same (structure outlines) | exact |
| `unreach`, `fog`, `t_plug`, `t_drop`, `t_rockgoal`, `crowd400` | whole-cell walls; `fog`'s 2×3 and `t_drop`'s 3×6 structures | the same | exact |
| `t_xcross` mixed-size variant | not recorded by the prototype (DESIGN.md §7.1 "small group against big units, 24/24") | `{"n":12,"typeB":"brute"}` | WP-C0's reading; the README's `{"n":40,"cols":5}` is the other variant |

Obstacle structures need an owner with a player slot (the simulation refuses `PlayerId::NEUTRAL` for an entity):
walls, rocks and `t_drop`'s structure belong to player 0, whose units only walk past them; `fog`'s structure belongs
to player 1, the prototype's `knownTo: [1]`. Wall cells are written into both players' `known_blocked_cells` at
once (terrain is known in the prototype); `fog`'s structure is learnt by sight, with every unit's sight radius set
to the scene's `sight`.

### 1.2 Metrics read from world state

The prototype's metrics read its own unit state. The Rust meter reads only the world, as follows
(`harness::metrics::cleanroom`, each with a unit test on a hand-built trace):

| Metric | Prototype (`run.js`, `sim.js`) | Rust |
|---|---|---|
| reversal | velocity turn with dot < 0, both ticks above 0.5/s | identical, from each tick's displacement |
| mode | `move`/`attack`/`wait`/`idle` | `Attack`: engaged target (current target or attack order's) within range + both radii; `Hold`; `Move`: any other order; `Idle`. The prototype's `wait` (a latched wait under an order) has no world state and reads as `Move` |
| stalled tick | `move` and speed < 0.25 × `want` | `Move` and speed < 0.25 × top speed |
| wall contact | the clamp moved the unit (`wallHit`) while `move` | terrain disc within 1/64 of a wall while `Move`; split before / inside the scene's gap x-range |
| side flip | change of the steering's committed side within `commitTtl` (12) | velocity deviates > 15° from the line to the goal to the other side than the last deviation, at most 12 ticks earlier |
| overlap, enemy overlap, `ovBig` | every live pair, share of the radius sum, > 0.2 counted | identical |
| terrain penetration | `r − wd` (signed EDT) | terrain radius − signed distance to blocked cells, structure outlines and the map edge |
| still travel | distance while not `move` | identical, split idle / anchored / holding |
| `pushedOut` | `attack` mode and distance > band + 0.12 | in band after the previous tick, same target, distance > band + 0.12 |
| arrived | `order.arrived` | had an order, has none, gave none up (`NoProgress`, `PursuitAbandoned`) |

## 2. Information run under `Horizon` (no bar)

`movement_harness --cleanroom dev|tricky|held --seed 20261219 --pipeline horizon --jobs 6` on the WP-C0 tree
(release build, 2026-12-20; full per-case lines in `~/scratch/cleanroom-wp1/hz-{dev,tricky,held}.txt`). This is
information only: `Horizon` is not the design these bars were set for, and no number here is a bar or a tuning
target. `--pipeline cleanroom` on the same binary exits with `Cleanroom is not built yet; plan WP-C5`.

### 2.1 Development set (`DEV`), `Horizon`

```
blocked   cases=5 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 wallBefore=0 wallInside=0 stuck/1k=0.0 maxOv=0.010 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000 detour=1 detour=1.018 detour=2.213 detour=1 detour=1.005
choke     cases=3 incomplete=0 rev/1k=3.28 revMax=5 flips/1k=8.91 wall/1k=30.1 wallBefore=288 wallInside=568 stuck/1k=5.6 maxOv=0.098 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000 flow=16.25 flow=10.11 flow=21.12
surround  cases=2 incomplete=1 rev/1k=4.11 revMax=17 flips/1k=11.79 wall/1k=0.1 wallBefore=0 wallInside=0 stuck/1k=143.8 maxOv=0.052 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000 fill=16 att=66/100 fill=6.6 att=0/100
firing    cases=1 incomplete=0 rev/1k=0.33 revMax=1 flips/1k=2.67 wall/1k=0.0 wallBefore=0 wallInside=0 stuck/1k=22.3 maxOv=0.102 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
headon    cases=2 incomplete=0 rev/1k=1.17 revMax=5 flips/1k=1.31 wall/1k=0.0 wallBefore=0 wallInside=0 stuck/1k=0.8 maxOv=0.039 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
unreach   cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 wallBefore=0 wallInside=0 stuck/1k=0.0 maxOv=0.000 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
fog       cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.29 wall/1k=17.1 wallBefore=0 wallInside=0 stuck/1k=0.3 maxOv=0.010 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
```

The `surround` default case is incomplete under `run.js`'s rule (34 attackers still moving at tick 900, more than 2);
time to 90 % of peak 16 s against the prototype's 5.5 s.

### 2.2 The prototype on the same set (`tools/prototypes/movement/README.md`, Node.js v20.19.2)

```
blocked   cases=5 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.051
choke     cases=3 incomplete=0 rev/1k=0.87 revMax=2 flips/1k=0.03 wall/1k=14.2 stuck/1k=0.2 maxOv=0.237 ovBig=18 enemyOv=0 pushedOut=0 holdMoved=0 flow=18.4,11.31,21.12
surround  cases=2 incomplete=0 rev/1k=4.48 revMax=16 flips/1k=0.66 wall/1k=0.0 stuck/1k=11.0 maxOv=0.31 ovBig=10 enemyOv=0.005 pushedOut=0 holdMoved=0 fillSecs=5.5,4 att=58/100,0/100
firing    cases=1 incomplete=0 rev/1k=0.40 revMax=4 flips/1k=0.04 wall/1k=0.0 stuck/1k=4.9 maxOv=0.148 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=2 incomplete=0 rev/1k=0.10 revMax=1 flips/1k=0.52 wall/1k=0.0 stuck/1k=3.3 maxOv=0.168 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=13.6 stuck/1k=0.3 maxOv=0.125 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
```

### 2.3 Validation seed 20261219 (`held(20261219, 8)`), `Horizon`

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 wallBefore=0 wallInside=0 stuck/1k=0.0 maxOv=0.009 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000 detour=1.118 detour=1 detour=1.091 detour=1 detour=1 detour=1 detour=1.076 detour=1.019
choke     cases=8 incomplete=0 rev/1k=1.46 revMax=5 flips/1k=4.75 wall/1k=22.5 wallBefore=632 wallInside=1015 stuck/1k=3.3 maxOv=0.040 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000 flow=14.13 flow=19.14 flow=23.91 flow=12.5 flow=13.19 flow=12.5 flow=22.83 flow=10.28
surround  cases=8 incomplete=8 rev/1k=2.24 revMax=18 flips/1k=6.39 wall/1k=1.0 wallBefore=0 wallInside=0 stuck/1k=123.2 maxOv=0.851 ovBig=317 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000 fill=25.1 att=34/46 fill=9.4 att=44/51 fill=14.3 att=35/110 fill=13.9 att=23/48 fill=20.7 att=45/104 fill=16.8 att=43/84 fill=16.9 att=34/57 fill=5.8 att=21/42
firing    cases=8 incomplete=4 rev/1k=1.30 revMax=10 flips/1k=7.00 wall/1k=0.0 wallBefore=0 wallInside=0 stuck/1k=28.1 maxOv=0.176 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
headon    cases=8 incomplete=0 rev/1k=0.85 revMax=4 flips/1k=2.27 wall/1k=0.0 wallBefore=0 wallInside=0 stuck/1k=1.4 maxOv=0.048 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 wallBefore=0 wallInside=0 stuck/1k=0.2 maxOv=0.000 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
fog       cases=8 incomplete=0 rev/1k=0.03 revMax=1 flips/1k=0.06 wall/1k=20.7 wallBefore=0 wallInside=0 stuck/1k=0.3 maxOv=0.039 ovBig=0 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
```

Incomplete: every `surround` draw (more than 2 attackers still moving at the bound) and 4 of 8 `firing` draws
(attackers still moving at tick 700). The prototype's numbers for this seed are evidence §P's (plan §9.3: the
prototype is run on the same seeds before WP-C8); its README records only the development baseline.

### 2.4 Adversarial list, `Horizon`

| Scene | Ticks | rev / worst | flips | maxOv | Scene columns |
|---|---|---|---|---|---|
| `t_pocket` `{}` | 900 (bound) | 0 / 0 | 16 | 0.000 | arrived=false detour=1.56 holdMoved=0 |
| `t_plug` `{}` | 900 (bound) | 143 / 39 | 172 | 0.010 | passed=0 travelAfter16s=50.43 revAfter16s=30 waiting=6/6 |
| `t_corridor` `{}` | 301 | 11 / 2 | 10 | 0.027 | arrived=24/24 |
| `t_sleeper` `{}` | 209 | 0 / 0 | 0 | 0.032 | arrived=5/5 sleepersOut=2/2 |
| `t_chase` `{}` | 700 (bound) | 357 / 20 | 765 | 0.049 | attackingAvgLast10s=18.9 foeProgress=40.3 |
| `t_mixed` `{}` | 376 | 6 / 2 | 9 | 0.010 | small=10/10 big=4/4 bigWentAround=1 |
| `t_drop` `{}` | 345 | 5 / 2 | 4 | 0.039 | arrived=20/20 frozenTicks=0 |
| `t_spam` `{}` | 252 | 229 / 10 | 1 | 0.065 | arrived=30/30 |
| `t_enemies` `{}` | 400 | 4 / 1 | 25 | 0.023 | arrived=32/32 |
| `t_holdchoke` `{}` | 282 | 44 / 6 | 75 | 0.039 | arrived=24/24 halfThroughTick=145 holdMoved=0 |
| `t_rockgoal` `{}` | 293 | 1 / 1 | 0 | 0.106 | settled=16/16 meanDistToRock=0 |
| `t_rock` `{}` | 313 | 11 / 2 | 11 | 0.040 | arrived=60/60 |
| `t_overtake` `{}` | 580 | 3 / 1 | 1 | 0.017 | arrived=18/18 fastDoneTick=417 freeRunTicks=406 |
| `t_overtake_push` `{}` | 578 | 1 / 1 | 0 | 0.039 | arrived=18/18 fastPassedInsideCorridor=12/12 fastDoneTick=416 fastFreeRunTicks=406 slowDoneTick=578 slowFreeRunTicks=600 |
| `t_xcross` `{}` | 420 | 10 / 4 | 20 | 0.039 | arrived=40/40 freeRunTicks=299 meanPathRatio=1.021 |
| `t_xcross` `{"n":40,"cols":5}` | 446 | 31 / 2 | 66 | 0.040 | arrived=80/80 freeRunTicks=299 meanPathRatio=1.061 |
| `t_xcross` `{"n":12,"typeB":"brute"}` | 401 | 0 / 0 | 0 | 0.014 | arrived=24/24 freeRunTicks=419 meanPathRatio=0.936 |

Against CR-§7.1's prototype outcomes: `t_pocket` does not arrive under `Horizon` in 900 ticks (prototype: 8 s,
0 reversals); `t_plug` keeps moving after 16 s (50.4 units, 30 reversals; prototype: none); the others arrive.
`crowd400` (the scale scene, `run.js perf`) is ported and builds but is not part of a set and was not run.

## P-1. Prototype step P-1: coarse route level (moved here from `2026-12-20-cleanroom-movement-p1.md`, plan Amendment 2)


### P-1.1 Pre-registration (written and committed before any arm was run)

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

### P-1.2 Development iterations (before the freeze)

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

### P-1.3 Results on the frozen build

#### Large map (`node p1.js report`; one row per run, 400 units in `big_choke`, 120 in `big_fog`, 200 in `big_multi`)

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

#### Existing scenarios (§9.4, `node p1.js check <arm> <full>`, 334 rows over dev, tricky and five validation seeds)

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

#### Criteria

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

### P-1.4 Test seed (run once on `a892069b`, after the choice; nothing changed afterwards)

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

## P-R. Prototype reference after the design author's reply (plan Amendment 6 (a), 2026-12-20)

Prototype as imported on branch `cleanroom-reply` (the author's 2026-12-20 tree with our P-1 files; `groupField: true`),
Node.js v20.19.2. Never run on test seeds. Output verbatim (`node run.js sum dev`, `node run.js sum held <seed>`).

### P-R dev

```
blocked   cases=5 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.051 friendsDisplaced=0
choke     cases=3 incomplete=0 rev/1k=0.77 revMax=1 flips/1k=0.06 wall/1k=10.6 stuck/1k=0.4 maxOv=0.338 ovBig=14 enemyOv=0 pushedOut=0 holdMoved=0 flow=18.4,11.31,20.42 wallBefore=29 wallInside=300
surround  cases=2 incomplete=0 rev/1k=3.79 revMax=13 flips/1k=0.55 wall/1k=0.0 stuck/1k=6.3 maxOv=0.22 ovBig=8 enemyOv=0 pushedOut=0 holdMoved=0 fillSecs=5.3,4 att=58/100,0/100
firing    cases=1 incomplete=0 rev/1k=0.40 revMax=5 flips/1k=0.40 wall/1k=0.0 stuck/1k=6.2 maxOv=0.162 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=2 incomplete=0 rev/1k=0.20 revMax=1 flips/1k=0.71 wall/1k=0.0 stuck/1k=3.7 maxOv=0.168 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=13.9 stuck/1k=0.3 maxOv=0.126 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT af45a318 cases=17
```

### P-R 20261219

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.148 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.61 revMax=2 flips/1k=0.09 wall/1k=8.2 stuck/1k=0.1 maxOv=0.261 ovBig=8 enemyOv=0 pushedOut=0 holdMoved=0 flow=15.48,19.44,18.64,13.57,11.88,13.27,21,10.16 wallBefore=38 wallInside=605
surround  cases=8 incomplete=0 rev/1k=2.68 revMax=30 flips/1k=0.34 wall/1k=0.0 stuck/1k=11.2 maxOv=0.35 ovBig=26 enemyOv=0.025 pushedOut=0 holdMoved=0 fillSecs=7.8,5,9.8,4.4,9.2,7.3,6.8,3.3 att=46/46,39/51,56/110,29/48,33/104,51/84,23/57,16/42
firing    cases=8 incomplete=0 rev/1k=0.68 revMax=11 flips/1k=0.31 wall/1k=0.0 stuck/1k=10.2 maxOv=0.292 ovBig=59 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.60 revMax=2 flips/1k=0.38 wall/1k=0.0 stuck/1k=15.5 maxOv=0.187 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.31 revMax=2 flips/1k=0.03 wall/1k=15.7 stuck/1k=2.0 maxOv=0.144 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 23b992b4 cases=56
```

### P-R 9600001

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.085 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.62 revMax=2 flips/1k=0.01 wall/1k=14.2 stuck/1k=0.6 maxOv=0.335 ovBig=39 enemyOv=0 pushedOut=0 holdMoved=0 flow=14.18,17.5,14.02,12.69,9.64,9.87,17.22,11.25 wallBefore=126 wallInside=1278
surround  cases=8 incomplete=0 rev/1k=2.44 revMax=31 flips/1k=0.34 wall/1k=0.0 stuck/1k=8.7 maxOv=0.207 ovBig=8 enemyOv=0.003 pushedOut=0 holdMoved=0 fillSecs=8.2,6.8,5.9,2.8,7.8,5.5,8.6,5.3 att=62/119,38/114,76/89,16/104,24/51,70/101,25/57,62/62
firing    cases=8 incomplete=0 rev/1k=0.67 revMax=5 flips/1k=0.22 wall/1k=0.0 stuck/1k=8.8 maxOv=0.247 ovBig=42 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.60 revMax=3 flips/1k=0.26 wall/1k=0.0 stuck/1k=2.4 maxOv=0.204 ovBig=1 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.34 revMax=3 flips/1k=0.00 wall/1k=15.1 stuck/1k=2.5 maxOv=0.152 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT f3d3c170 cases=56
```

### P-R 9600002

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.082 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.61 revMax=3 flips/1k=0.06 wall/1k=12.2 stuck/1k=0.4 maxOv=0.255 ovBig=3 enemyOv=0 pushedOut=0 holdMoved=0 flow=20.5,7.67,18.27,15.74,8.23,11.41,12.8,20.09 wallBefore=68 wallInside=987
surround  cases=8 incomplete=0 rev/1k=1.86 revMax=26 flips/1k=0.29 wall/1k=0.0 stuck/1k=12.2 maxOv=0.223 ovBig=3 enemyOv=0.007 pushedOut=0 holdMoved=0 fillSecs=3.7,13.1,4.1,5.2,11.9,5.5,7.3,3.5 att=16/57,47/91,19/107,40/48,54/54,14/60,44/64,42/44
firing    cases=8 incomplete=2 rev/1k=0.67 revMax=8 flips/1k=0.34 wall/1k=0.1 stuck/1k=10.5 maxOv=0.267 ovBig=71 enemyOv=0 pushedOut=0 holdMoved=0
     INCOMPLETE {"n":42,"foesN":10,"type":"lancer","seed":592050} -> ticks=700 timedOut=true rev=63 revMax=8 flips=31 wallTicks=14 stuckTicks=733 stillTravel=36.27 maxOv=0.267 ovAt=0:move/move ovBig=26 enemyOv=0 wallPen=0 attacking=31/42 pushedOut=0 holdMoved=0 stillMoving=7 msPerTick=2.593 units=53 coarse=null
     INCOMPLETE {"n":34,"foesN":10,"type":"lancer","seed":226415} -> ticks=700 timedOut=true rev=22 revMax=4 flips=16 wallTicks=14 stuckTicks=471 stillTravel=6.55 maxOv=0.248 ovAt=0:move/move ovBig=21 enemyOv=0 wallPen=0 attacking=31/34 pushedOut=0 holdMoved=0 stillMoving=3 msPerTick=0.771 units=45 coarse=null
headon    cases=8 incomplete=0 rev/1k=0.60 revMax=3 flips/1k=0.55 wall/1k=0.0 stuck/1k=9.8 maxOv=0.191 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.37 revMax=2 flips/1k=0.04 wall/1k=15.5 stuck/1k=1.0 maxOv=0.172 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 17978fa9 cases=56
```

### P-R 9600003

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.125 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.58 revMax=2 flips/1k=0.08 wall/1k=13.3 stuck/1k=1.1 maxOv=0.357 ovBig=30 enemyOv=0 pushedOut=0 holdMoved=0 flow=6.13,9.06,14.1,16.78,11.75,6.89,6.29,8.93 wallBefore=270 wallInside=1064
surround  cases=8 incomplete=0 rev/1k=5.03 revMax=108 flips/1k=0.52 wall/1k=0.0 stuck/1k=18.9 maxOv=0.372 ovBig=77 enemyOv=0.036 pushedOut=0 holdMoved=0 fillSecs=8.3,6.1,4.6,7.7,8.7,7.7,5.7,10.3 att=29/99,20/101,30/120,26/110,35/87,25/84,58/101,53/72
firing    cases=8 incomplete=0 rev/1k=0.48 revMax=17 flips/1k=0.12 wall/1k=0.0 stuck/1k=5.5 maxOv=0.265 ovBig=29 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.73 revMax=3 flips/1k=0.42 wall/1k=0.0 stuck/1k=10.7 maxOv=0.18 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.44 revMax=2 flips/1k=0.02 wall/1k=15.8 stuck/1k=3.6 maxOv=0.16 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT a43cb191 cases=56
```

### P-R 9600004

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.031 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.44 revMax=2 flips/1k=0.03 wall/1k=13.4 stuck/1k=0.8 maxOv=0.265 ovBig=20 enemyOv=0 pushedOut=0 holdMoved=0 flow=14.33,10.54,8.25,10.66,15.57,9,17.57,16.28 wallBefore=188 wallInside=1186
surround  cases=8 incomplete=0 rev/1k=2.20 revMax=26 flips/1k=0.33 wall/1k=0.0 stuck/1k=8.8 maxOv=0.232 ovBig=4 enemyOv=0.007 pushedOut=0 holdMoved=0 fillSecs=4.2,6.2,4.2,7.8,8.8,5.4,4.2,7.7 att=22/70,19/53,13/102,52/69,46/94,61/61,29/63,48/48
firing    cases=8 incomplete=0 rev/1k=0.49 revMax=5 flips/1k=0.21 wall/1k=0.0 stuck/1k=8.3 maxOv=0.245 ovBig=25 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.56 revMax=3 flips/1k=0.38 wall/1k=0.0 stuck/1k=8.5 maxOv=0.158 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.45 revMax=2 flips/1k=0.08 wall/1k=16.1 stuck/1k=3.2 maxOv=0.186 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT e0eeafa6 cases=56
```

### P-R tricky

```
t_pocket 
    ticks=200 timedOut=false rev=0 revMax=0 flips=0 wallTicks=0 stuckTicks=0 stillTravel=0 maxOv=0 ovAt=102:idle/move ovBig=0 enemyOv=0 wallPen=0 arrived=true detour=1.03 traps=0 holdMoved=0 units=18
t_plug 
    ticks=900 timedOut=true rev=0 revMax=0 flips=0 wallTicks=0 stuckTicks=21 stillTravel=0.11 maxOv=0.12 ovAt=98:move/move ovBig=0 enemyOv=0 wallPen=0 passed=0 travelAfter16s=0 revAfter16s=0 waiting=6/6 units=11
t_corridor 
    ticks=273 timedOut=false rev=4 revMax=2 flips=4 wallTicks=14 stuckTicks=23 stillTravel=0 maxOv=0.138 ovAt=112:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=24/24 units=24
t_sleeper 
    ticks=231 timedOut=false rev=0 revMax=0 flips=0 wallTicks=77 stuckTicks=0 stillTravel=16.92 maxOv=0.101 ovAt=123:idle/idle ovBig=0 enemyOv=0 wallPen=0 arrived=5/5 sleepersOut=2/2 units=7
t_chase 
    ticks=700 timedOut=true rev=176 revMax=19 flips=23 wallTicks=0 stuckTicks=81 stillTravel=19.06 maxOv=0.188 ovAt=318:move/move ovBig=0 enemyOv=0.038 wallPen=0 attackingAvgLast10s=15 foeProgress=31.4 units=43
t_mixed 
    ticks=453 timedOut=false rev=0 revMax=0 flips=0 wallTicks=125 stuckTicks=10 stillTravel=0.8 maxOv=0.199 ovAt=139:move/move ovBig=0 enemyOv=0 wallPen=0 small=10/10 big=4/4 bigWentAround=4 units=14
t_drop 
    ticks=397 timedOut=false rev=2 revMax=1 flips=0 wallTicks=137 stuckTicks=20 stillTravel=0.33 maxOv=0.168 ovAt=155:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=20/20 frozenTicks=0 units=20
t_spam 
    ticks=250 timedOut=false rev=210 revMax=7 flips=0 wallTicks=0 stuckTicks=0 stillTravel=0 maxOv=0 ovAt= ovBig=0 enemyOv=0 wallPen=0 arrived=30/30 units=30
t_enemies 
    ticks=306 timedOut=false rev=0 revMax=0 flips=0 wallTicks=0 stuckTicks=9 stillTravel=0 maxOv=0.144 ovAt=144:move/move ovBig=0 enemyOv=0.019 wallPen=0 arrived=32/32 units=32
t_holdchoke 
    ticks=269 timedOut=false rev=2 revMax=2 flips=0 wallTicks=53 stuckTicks=11 stillTravel=0 maxOv=0.162 ovAt=113:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=24/24 halfThroughTick=138 holdMoved=0 units=25
t_rockgoal 
    ticks=166 timedOut=false rev=3 revMax=1 flips=0 wallTicks=0 stuckTicks=2 stillTravel=8.6 maxOv=0.135 ovAt=135:move/move ovBig=0 enemyOv=0 wallPen=0 settled=16/16 meanDistToRock=1.79 units=16
t_rock 
    ticks=317 timedOut=false rev=0 revMax=0 flips=0 wallTicks=137 stuckTicks=0 stillTravel=0 maxOv=0.184 ovAt=144:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=60/60 units=60
t_overtake 
    ticks=606 timedOut=false rev=0 revMax=0 flips=0 wallTicks=82 stuckTicks=0 stillTravel=0 maxOv=0.142 ovAt=119:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=18/18 fastDoneTick=426 freeRunTicks=406 units=18
t_overtake_push 
    ticks=617 timedOut=false rev=51 revMax=39 flips=86 wallTicks=16 stuckTicks=167 stillTravel=0.74 maxOv=0.152 ovAt=176:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=18/18 fastPassedInsideCorridor=0/12 fastDoneTick=617 fastFreeRunTicks=406 slowDoneTick=609 slowFreeRunTicks=600 units=18
t_xcross 
    ticks=382 timedOut=false rev=9 revMax=2 flips=14 wallTicks=0 stuckTicks=80 stillTravel=0.21 maxOv=0.205 ovAt=275:move/move ovBig=2 enemyOv=0 wallPen=0 arrived=40/40 freeRunTicks=299 meanPathRatio=1.074 units=40
t_xcross {"n":40,"cols":5}
    ticks=386 timedOut=false rev=20 revMax=3 flips=41 wallTicks=0 stuckTicks=544 stillTravel=11.19 maxOv=0.174 ovAt=191:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=80/80 freeRunTicks=299 meanPathRatio=1.028 units=80
t_xcross {"n":12,"typeB":"brute"}
    ticks=424 timedOut=false rev=7 revMax=1 flips=0 wallTicks=0 stuckTicks=2 stillTravel=1.03 maxOv=0.125 ovAt=391:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=24/24 freeRunTicks=419 meanPathRatio=0.972 units=24
t_overtake_push {"w":4,"n":20}
    ticks=636 timedOut=false rev=37 revMax=11 flips=79 wallTicks=43 stuckTicks=337 stillTravel=2.05 maxOv=0.149 ovAt=280:move/move ovBig=0 enemyOv=0 wallPen=0 arrived=26/26 fastPassedInsideCorridor=0/20 fastDoneTick=636 fastFreeRunTicks=406 slowDoneTick=612 slowFreeRunTicks=600 units=26
```

## P-1c. Prototype step P-1c: component labels from the portal graph (plan Amendment 6 (d))

### P-1c.1 Pre-registration (written and committed before any measurement)

The criteria are Amendment 6 (d)'s, verbatim; this section fixes how each word is read in the prototype. It is committed
before the first run and is never changed afterwards; a later doubt is written as a note next to the result.

**What is built.** `coarse.js` gains `CompLabels`, one per (belief, radius class r), independent of `P.coarse` (so it
also runs under the `full` reference). The map is cut into the tile graph's tiles (`P.tile` = 16 fine cells square).
A cell is *passable for r* when `wd ≥ r − 0.05`, the predicate of both `Belief.comp` and the tile graph. Each tile is
labelled by a 4-neighbour flood restricted to the tile (local labels 1…k, 0 = not passable); a 4-neighbour flood is
used because the field's diagonal step needs both orthogonal cells passable, so 8-step and 4-step reachability are the
same relation. Across each tile edge, every maximal run of cell pairs passable on both sides is one portal (the tile
graph's portal definition); its two ends carry one local label each (a run is 4-connected along the edge inside each
tile). A union–find over all tile regions unites the two ends of every portal; a cell's component is the root of its
tile region. Every tile keeps its border cells' local labels, so the portals of an edge are found from the two tiles'
stored borders without reading a cell of a clean tile.
- `B.lab(r)` (new) returns the "label of cell c" function; `route` and `B.nearest` read labels only through it, by
  equality (`!==`, truthiness) and in cell-index order. With `P.compGraph` false (the default until the verdict) it
  reads the whole-map flood (`B.comp(r)`, unchanged); with it true, `CompLabels`. `B.comp(r)` itself stays the flood
  (scenario setup in `bigmap.js` and the point walker in `p1.js` keep using it).
- **Map load** = the belief's construction in `Sim.ready()`: labels are built there for every radius class of the
  unit types (`TYPES` radii after `P.rq` rounding; 0.375, 0.5, 0.625, 1.0 at `rq` 0), and lazily at the first
  `lab(r)` for any other class. They are built only when `P.compGraph` or `P.compCheck` is on.
- **Belief change** = every call of `Belief.rebuild` (a structure seen, a Hold Position change), whether or not a cell
  changed. Its dirty tiles are the tiles within `ceil((r + 0.5) / 0.25)` cells of any cell whose `b` changed (found
  by the existing whole-map diff of the old and new belief grids, as `TileGraph` does; in production the changed
  rectangles come with the event, so this diff is not counted). Only dirty tiles are relabelled; their edges'
  portals are rebuilt from the stored borders; then the region numbering (one pass over the tiles), the union over
  every portal (one pass over the portal list) and the roots (one pass over the regions) are redone.

**Criterion 1 (exact).** Checker mode `P.compCheck`: after the map-load build of each class and after every belief
change, for every class that has labels, a fresh whole-map 4-neighbour flood (not cached, not counted) is compared
with `CompLabels`: (i) a cell is passable in one exactly when it is in the other; (ii) the map flood label →
graph label and graph label → flood label are both functions over the passable cells (so the equivalence classes are
equal; label values may differ). One *mismatch* = one (belief, class, check) whose comparison fails; the count must
be 0. Cases: the development set (`DEV`, 17), `TRICKY` of `run.js` (18, with its three parameter variants), the
validation sets `held(seed, 8)` (56 each) for seeds 20261219, 9,600,001, 9,600,002, 9,600,003, 9,600,004, all under
the default parameters (the P-R reference, `coarse: 'full'`) with `compGraph` and `compCheck` on; and `big_fog`,
`big_multi` (defaults) with `coarse: 'tile'` (the route form WP-C4 ports), `compGraph` and `compCheck` on. Driver
`node p1c.js check <set>`; it prints checks, mismatches, classes, belief changes.

**Criterion 2 (behaviour unchanged).** `node run.js sum dev` and `node run.js sum held <seed>` for the five
validation seeds, each with `P_OVERRIDE='{"compGraph":true}'` and without: the whole stdout must be byte-identical,
FINGERPRINT line included. `node run.js tricky` has no fingerprint line; its whole stdout is compared after removing
the `msPerTick=` field (wall-clock). The run without `compGraph` must also equal §P-R's printed output (the reference
is unchanged by the new code path).

**Criterion 3 (cost).** A *cell visit* is one cell examined by the outer scan of a labelling pass (a tile's flood
pops only cells its scan also visits, so each cell counts once per pass); a *whole-map flood* is `w × h` cell visits
(the flood's outer scan). Map load, per class: labelling cell visits / (`w × h`) ≤ 1 (portal discovery from the stored
borders is the "portal scan", reported beside). Belief change: over all belief changes of `big_fog` and `big_multi`
together, the mean over (change, class) of cells relabelled / (`w × h`) ≤ 0.10; and for every (change, class), cells
relabelled ≤ the dirty tiles' cell count, and the union pass visits each portal exactly once (portals visited = portal
count). Tile count, region count and border cells read are reported beside, not added. Driver
`node p1c.js check big_fog|big_multi`.

**Criterion 4 (test seed).** After the build is frozen (its own commit), once: `node run.js sum held 9700002` with and
without `P_OVERRIDE='{"compGraph":true}'` (criterion 2) and `node p1c.js check held:9700002` (criterion 1), output
verbatim. Nothing is changed afterwards.

**Verdict.** Pass = criteria 1 and 2 hold on every listed set (criterion 4 reported); criterion 3 decides only between
"port" and "port when cheaper" (S-C7). Node.js v20.19.2.

### P-1c.2 Criterion 1 (exact) and criterion 3 (cost), frozen build `d1d63eee`

`node p1c.js check <set>` (Node.js v20.19.2; full JSON in `~/scratch/cleanroom-p1c/c1/`, not in the repository). A
*check* is one (belief, class) comparison after a map-load build or a belief change; a *change* row is one (belief
change, class).

| Set | Cases | Builds | Checks | Mismatches | Changes | Map-load visits / flood | Relabel / flood per change: mean, max | Every change within its dirty tiles; one portal pass |
|---|---|---|---|---|---|---|---|---|
| dev | 17 | 136 | 168 | 0 | 32 | 1.000 | 0.029, 0.053 | yes; yes |
| tricky | 18 | 144 | 176 | 0 | 32 | 1.000 | 0.047, 0.064 | yes; yes |
| held 20261219 | 56 | 448 | 608 | 0 | 160 | 1.000 | 0.029, 0.080 | yes; yes |
| held 9600001 | 56 | 448 | 608 | 0 | 160 | 1.000 | 0.029, 0.107 | yes; yes |
| held 9600002 | 56 | 448 | 624 | 0 | 176 | 1.000 | 0.032, 0.080 | yes; yes |
| held 9600003 | 56 | 448 | 592 | 0 | 144 | 1.000 | 0.025, 0.080 | yes; yes |
| held 9600004 | 56 | 448 | 616 | 0 | 168 | 1.000 | 0.029, 0.080 | yes; yes |
| `big_fog` (`coarse: 'tile'`) | 1 | 8 | 32 | 0 | 24 | 1.000 | **0.0114, 0.0227** | yes; yes |
| `big_multi` (`coarse: 'tile'`) | 1 | 8 | 8 | 0 | 0 | 1.000 | — (no belief change) | — |
| **all** | 317 | 2,536 | **3,432** | **0** | 896 | | | |

`big_fog` (1024×1024 fine cells, 4,096 tiles): six belief changes × four classes; the first changes no cell (0 cells
relabelled); the others relabel 93, 93, 36, 24 and 33 tiles (23,808 cells at most, 2.3 % of a flood). The union pass
visits about 7,400 portals, 3,900 regions and the 4,096 tiles per change. The small-map rows are reported only
(criterion 3 names `big_fog` and `big_multi`); their 80-tile maps make one dirty tile 1.3 % of a flood.
`node p1c.js selftest` (portals dropped) reports 8 mismatches of 8 checks, so the checker does see a wrong partition.

Notes (doubts, not new readings): `big_multi` has no belief change, so the belief-change mean is `big_fog`'s alone.
Map-load labelling is exactly one visit per cell (1.000 flood): it meets "≤ 1" at the bound, by construction.

### P-1c.3 Criterion 2 (behaviour unchanged)

`node run.js sum dev`, `sum held <seed>` (five validation seeds) and `tricky`, without and with
`P_OVERRIDE='{"compGraph":true}'` (outputs in `~/scratch/cleanroom-p1c/c2/`):

| Set | FINGERPRINT off = on | stdout |
|---|---|---|
| dev | af45a318 = af45a318 | byte-identical |
| held 20261219 | 23b992b4 = 23b992b4 | byte-identical |
| held 9600001 | f3d3c170 = f3d3c170 | byte-identical |
| held 9600002 | 17978fa9 = 17978fa9 | identical except `msPerTick=` in two `INCOMPLETE` lines |
| held 9600003 | a43cb191 = a43cb191 | byte-identical |
| held 9600004 | e0eeafa6 = e0eeafa6 | byte-identical |
| tricky | (none) | identical after removing `msPerTick=` |

The runs without `compGraph` equal §P-R's printed output on every set.

Notes: the pre-registration expected byte identity of `sum` output, but `sum` prints wall-clock `msPerTick` inside its
`INCOMPLETE` lines; 9,600,002's only differences are those two fields. §P-R's tricky block was recorded without the
`msPerTick=` and `coarse=null` fields; with both removed it equals this run's line for line.

### P-1c.4 Test seed 9,700,002 (run once on `d1d63eee`; nothing changed afterwards)

`node p1c.js check held:9700002`, verbatim:

```
{"set":"held:9700002","cases":56,"builds":448,"checks":600,"mismatches":0,"changes":152,"mismatchAt":[],"buildMaxRatio":1}
COST {"changeClassPairs":152,"meanRelabelRatio":0.02702,"maxRelabelRatio":0.08,"allWithinDirty":true,"allOnePortalPass":true,"meanDirtyTiles":3.4,"tiles":80,"meanPortals":267,"meanRegions":147}
```

`node run.js sum held 9700002` with `P_OVERRIDE='{"compGraph":true}'`, verbatim; the run without it is byte-identical
(`cmp` of the two outputs: no difference):

```
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.072 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.54 revMax=3 flips/1k=0.03 wall/1k=11.4 stuck/1k=0.6 maxOv=0.253 ovBig=19 enemyOv=0 pushedOut=0 holdMoved=0 flow=18.27,20,12.78,15.51,16.28,13.7,11.14,11.03 wallBefore=90 wallInside=1028
surround  cases=8 incomplete=1 rev/1k=4.26 revMax=48 flips/1k=0.40 wall/1k=0.0 stuck/1k=13.5 maxOv=0.566 ovBig=118 enemyOv=0.085 pushedOut=0 holdMoved=0 fillSecs=6.9,6.9,8.1,5.6,6.5,4.1,14.7,5.4 att=49/49,50/110,46/107,80/103,40/50,31/96,18/102,49/54
     INCOMPLETE {"n":102,"m":2,"sp":5.832117534987629,"type":"blade","seed":571498} -> ticks=900 timedOut=true rev=961 revMax=48 flips=15 wallTicks=0 stuckTicks=2266 stillTravel=434.88 maxOv=0.296 ovAt=522:wait/wait ovBig=28 enemyOv=0 wallPen=0 attacking=18 peak=18 t90=538 firstContact=171 fillSecs=14.7 stillMoving=11 waiting=73 dead=0 msPerTic
firing    cases=8 incomplete=0 rev/1k=0.57 revMax=7 flips/1k=0.26 wall/1k=0.0 stuck/1k=8.5 maxOv=0.252 ovBig=30 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.52 revMax=2 flips/1k=0.65 wall/1k=0.0 stuck/1k=5.2 maxOv=0.188 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.37 revMax=2 flips/1k=0.04 wall/1k=15.5 stuck/1k=3.0 maxOv=0.174 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT cd9a416e cases=56
```

**Verdict P-1c: pass.** Criterion 1: 0 mismatches in 3,432 checks (and in 600 more on the test seed). Criterion 2: the
same fingerprints and results on all seven outputs and the test seed. Criterion 3: map load 1.000 flood per class;
belief change mean 1.1 % of a flood (`big_fog`), every change within its dirty tiles plus one portal pass. WP-C4
ports the graph labels (plan Amendment 7); S-C7 does not fire. `P.compGraph` is now true by default (criterion 2 showed
identical fingerprints, so the README baseline is unchanged).

## 3. WP-C5: `Cleanroom` against the Amendment 6 (a) bars (branch `cleanroom-wp7`, plan Amendment 10)

Harness `movement_harness --cleanroom <set> --pipeline cleanroom` (release, `sim_core` example), commit `4da16505`;
sets: development, `tricky`, validation seeds 20261219 and 9,600,001 … 9,600,004 (never a test seed). Surround and
firing are WP-C7 (intent) and are **skipped by name**: their numbers are printed, not judged. One amendment round
(A10-7) was spent on development: the first build read choke rev/1k 1.0034 (bar ≤ 1.0); after A10-7 it reads 0.77,
the prototype's own value.

### 3.1 Bar rows (the harness's `## bars` row per set, verbatim)

| Set | Choke rev/1k · worst · maxOv · flow sum (min case) · wall before/inside | Surround (WP-C7, report) | Firing (WP-C7, report) | Head-on rev/1k · worst | Fog rev/1k · worst | Blocked detour · friends displaced |
|---|---|---|---|---|---|---|
| dev | 0.77 · 1 · 0.291 · 49.79 (11.31) · 57/448 | 1 · 6.14 · 54 · 24.9 · 0.004 · 0.429 · 28 | 0 · 0.37 · 2 | 0.25 · 2 | 0.00 · 0 | 1.107 · 0.000 |
| 20261219 | 0.53 · 2 · 0.316 · 122.64 (10.05) · 82/1255 | 8 · 5.85 · 239 · 146.8 · 0.006 · 0.220 · 63 | 0 · 0.82 · 30 | 0.72 · 4 | 0.56 · 3 | 1.148 · 0.000 |
| 9600001 | 0.45 · 2 · 0.320 · 104.19 (9.20) · 211/2193 | 8 · 6.97 · 286 · 148.8 · 0.008 · 0.290 · 59 | 0 · 0.50 · 5 | 0.70 · 3 | 0.41 · 4 | 1.085 · 0.000 |
| 9600002 | 0.52 · 2 · 0.287 · 114.25 (7.42) · 124/1471 | 8 · 6.47 · 228 · 154.1 · 0.000 · 0.252 · 58 | 2 · 0.71 · 13 | 0.64 · 3 | 0.37 · 2 | 1.082 · 0.000 |
| 9600003 | 0.70 · 3 · 0.323 · 79.77 (5.80) · 353/2029 | 8 · 7.26 · 245 · 145.8 · 0.099 · 0.271 · 80 | 0 · 0.42 · 4 | 0.74 · 4 | 0.59 · 2 | 1.125 · 0.000 |
| 9600004 | 0.38 · 2 · 0.317 · 104.43 (8.87) · 262/2012 | 8 · 6.52 · 241 · 157.4 · 0.000 · 0.246 · 70 | 0 · 0.60 · 14 | 0.58 · 2 | 0.61 · 4 | 1.031 · 0.000 |

### 3.2 Verdict per family (bars of Amendment 6 (a))

| Family | dev | 20261219 | 9,600,001 | 9,600,002 | 9,600,003 | 9,600,004 |
|---|---|---|---|---|---|---|
| All: pushed out 0, holder moved 0 | pass | pass | pass | pass | pass | pass |
| Blocked: rev 0, flips 0, detour ≤ 1.20, displaced ≤ 0.05 | pass | pass | pass | pass | pass | pass |
| Unreachable: rev 0, travel after rest 0 (all 0 incomplete) | pass | pass | pass | pass | pass | pass |
| Choke: complete, rev/1k ≤ 1.0, worst ≤ 5, flow/case ≥ 0.85×, maxOv ≤ 0.45 | pass | pass | pass | pass | pass | pass |
| Head-on: complete, rev/1k ≤ 1.2, worst ≤ 8 | pass | pass | pass | pass | pass | pass |
| Fog: complete, rev/1k ≤ 0.8, worst ≤ 5 | pass | pass | pass | pass | pass | pass |
| Surround, firing | skipped by name (WP-C7) | | | | | |

Choke flow per case against §P-R, smallest ratio per set: dev 0.982, 20261219 0.946, 9,600,001 0.938, 9,600,002
0.963, 9,600,003 0.919, 9,600,004 0.953. Blocked detours equal the prototype's to three places on every validation set.
Surround is unfinished in 8 of 8 validation cases (and 1 of 2 on dev): no engagement field yet; firing happens to meet
its row on every set (unfinished ≤ 2, rev/1k ≤ 0.82).

### 3.3 Adversarial list (`tricky`) against §P-R tricky

Every case completes exactly as the prototype (`t_plug` waits 6/6 with 0 travel after 16 s in both); ticks ratio at most
1.09 (`t_sleeper`), revMax within max(2×, 4) everywhere. `t_chase` and `t_overtake_push` (both variants) report only
(B-410): `t_chase` revMax 12 (prototype 19), `t_overtake_push` revMax 37 / 13 (prototype 39 / 11).

| Case | prototype ticks → ours | revMax prototype → ours |
|---|---|---|
| `t_pocket {}` | 200 → 201 (1.00) | 0 → 0 (pass) |
| `t_plug {}` | 900 → 900 (1.00) | 0 → 0 (pass) |
| `t_corridor {}` | 273 → 273 (1.00) | 2 → 2 (pass) |
| `t_sleeper {}` | 231 → 251 (1.09) | 0 → 0 (pass) |
| `t_chase {}` | 700 → 700 (1.00) | 19 → 12 (REPORT) |
| `t_mixed {}` | 453 → 453 (1.00) | 0 → 1 (pass) |
| `t_drop {}` | 397 → 399 (1.01) | 1 → 1 (pass) |
| `t_spam {}` | 250 → 250 (1.00) | 7 → 7 (pass) |
| `t_enemies {}` | 306 → 306 (1.00) | 0 → 0 (pass) |
| `t_holdchoke {}` | 269 → 267 (0.99) | 2 → 0 (pass) |
| `t_rockgoal {}` | 166 → 167 (1.01) | 1 → 2 (pass) |
| `t_rock {}` | 317 → 324 (1.02) | 0 → 0 (pass) |
| `t_overtake {}` | 606 → 606 (1.00) | 0 → 0 (pass) |
| `t_overtake_push {}` | 617 → 654 (1.06) | 39 → 37 (REPORT) |
| `t_xcross {}` | 382 → 405 (1.06) | 2 → 3 (pass) |
| `t_xcross {"n":40,"cols":5}` | 386 → 388 (1.01) | 3 → 3 (pass) |
| `t_xcross {"n":12,"typeB":"brute"}` | 424 → 420 (0.99) | 1 → 1 (pass) |
| `t_overtake_push {"w":4,"n":20}` | 636 → 635 (1.00) | 11 → 13 (REPORT) |

### 3.4 What the port does not measure yet

The 256×256 `bigmap.js` rows (A9-9), the §8.4 ablation tests and the throughput rows are not run in this round
(plan Amendment 10, A10-10); WP-C5's successor round runs them.

## 4. WP-C5b: large-map rows, ablations, throughput (branch `cleanroom-wp7b`, plan Amendment 14)

Harness `movement_harness --cleanroom big --pipeline <p> --jobs 2` (release, commit `6ca211ab`'s tree). Summary lines verbatim:

```
Cleanroom:
big_choke cases=1 incomplete=0 rev/1k=0.33 revMax=7 flips/1k=0.19 wall/1k=1.8 stuck/1k=0.1 maxOv=0.996 ovBig=1337 enemyOv=0.000 wallPen=0.024 pushedOut=0 holdMoved=0.0000
big_fog   cases=1 incomplete=0 rev/1k=0.61 revMax=13 flips/1k=0.37 wall/1k=1.7 stuck/1k=0.1 maxOv=0.995 ovBig=525 enemyOv=0.000 wallPen=0.025 pushedOut=0 holdMoved=0.0000
    ticks=2591 timedOut=false rev=344 revMax=7 flips=200 wallTicks=1864 wallBefore=0 wallInside=0 stuckTicks=68 stillTravel=1657.37 stillIdle=1657.37 stillAnchored=0.00 stillHold=0.00 maxOv=0.996 ovBig=1337 enemyOv=0.000 wallPen=0.024 pushedOutAll=0 arrived=288/400 units=400
    ticks=1771 timedOut=false rev=130 revMax=13 flips=78 wallTicks=354 wallBefore=0 wallInside=0 stuckTicks=19 stillTravel=364.21 stillIdle=364.21 stillAnchored=0.00 stillHold=0.00 maxOv=0.995 ovBig=525 enemyOv=0.000 wallPen=0.025 pushedOutAll=0 arrived=72/120 revealTick=0 frozenTicks=1 units=120
Horizon (information only):
big_choke cases=1 incomplete=1 rev/1k=0.88 revMax=54 flips/1k=0.36 wall/1k=290.6 stuck/1k=290.1 maxOv=0.785 ovBig=25474 enemyOv=0.000 wallPen=1.750 pushedOut=0 holdMoved=0.0000
big_fog   cases=1 incomplete=1 rev/1k=0.14 revMax=18 flips/1k=0.04 wall/1k=433.7 stuck/1k=433.3 maxOv=0.495 ovBig=662 enemyOv=0.000 wallPen=1.750 pushedOut=0 holdMoved=0.0000
ticks=9000 timedOut=true rev=3164 revMax=54 flips=1290 wallTicks=1046028 wallBefore=0 wallInside=0 stuckTicks=1044378 stillTravel=2668.90 stillIdle=2668.90 stillAnchored=0.00 stillHold=0.00 maxOv=0.785 ovBig=25474 enemyOv=0.000 wallPen=1.750 pushedOutAll=0 arrived=284/400 units=400
ticks=9000 timedOut=true rev=156 revMax=18 flips=41 wallTicks=468399 wallBefore=0 wallInside=0 stuckTicks=468011 stillTravel=258.61 stillIdle=258.61 stillAnchored=0.00 stillHold=0.00 maxOv=0.495 ovBig=662 enemyOv=0.000 wallPen=1.750 pushedOutAll=0 arrived=68/120 revealTick=0 frozenTicks=468002 units=120
INCOMPLETE {} -> ticks=9000 timedOut=true rev=3164 revMax=54 flips=1290 wallTicks=1046028 wallBefore=0 wallInside=0 stuckTicks=1044378 stillTravel=2668.90 stillIdle=2668.90 stillAnchored=0.00 stillHold=0.00 maxOv=0.785 ovBig=25474 enemyOv=0.000 wallPen=1.750 pushedOutAll=0 arrived=284/400 units=400
INCOMPLETE {} -> ticks=9000 timedOut=true rev=156 revMax=18 flips=41 wallTicks=468399 wallBefore=0 wallInside=0 stuckTicks=468011 stillTravel=258.61 stillIdle=258.61 stillAnchored=0.00 stillHold=0.00 maxOv=0.495 ovBig=662 enemyOv=0.000 wallPen=1.750 pushedOutAll=0 arrived=68/120 revealTick=0 frozenTicks=468002 units=120
```

Prototype reference (§P-1.3, tile arm, budget 8192): `choke_tile_b8192` 3,835 ticks, 400/400 through, rev/1k 0.34, revMax 14; `fog_tile` 2,444 ticks, 120/120 arrived, rev/1k 0.30, revMax 3. The port's arrival gap is an open finding (Amendment 14, A14-6).

Ablations (development set, `cleanroom_ablation_tests.rs --nocapture`, release):

```
T-A1: head-on stuck/1k 6.15 -> 8.51; choke ovBig 17 -> 0, stuck/1k 0.67 -> 2.08
T-A2: surround ovBig 24 -> 53; firing flips 11 -> 4
T-A3 look 1500: firing stuck/1k 5.97 -> 7.66, flips 11 -> 18
T-A3 look 6000: firing stuck/1k 5.97 -> 3.99, flips 11 -> 2
```

Throughput (`perf stat -e instructions:u`, bench `--scenario <row> --ticks 100|300 --repeats 1 [--pipeline P]`; raw counts, label|ticks|instructions):

```
64x64, choke gap 6|100|5499573641
64x64, choke gap 6, Cleanroom|100|13034471959
64x64, Horizon|100|5251415218
64x64, Cleanroom|100|17204454189
128x128, Horizon|100|4405553148
128x128, Cleanroom|100|20671518115
showcase_canyon.scmap.ron, Horizon|100|11039335662
showcase_canyon.scmap.ron, Cleanroom|100|12035999640
64x64, choke gap 6|300|26326134703
64x64, choke gap 6, Cleanroom|300|31274628253
64x64, Horizon|300|30161266358
64x64, Cleanroom|300|30315295382
128x128, Horizon|300|12854653802
128x128, Cleanroom|300|33402821684
showcase_canyon.scmap.ron, Horizon|300|39458429245
showcase_canyon.scmap.ron, Cleanroom|300|30782814823
```

Wall distance rebuild, 1,025² lattice (throwaway example, not committed): 1 build 383,652,948 instructions; 11 builds 4,215,893,790 (383.2 M per build).

## 5. WP-C5b-2: the large-map arrival gap (branch `cleanroom-wp7c`, plan Amendment 16)

**Trace (tree `12c7bf39` plus temporary prints, not committed).** At the end of each run, a per-unit dump gave
position, `ordered`, `idle` and `gave_up`. Under `Cleanroom` no unit gave up. All 160 non-arrivers (112 in
`big_choke`, 48 in `big_fog`) had `ordered = false`: their `Move` ended on tick 1. They sit in a staircase across the
start block, y − x ≥ 160 (for example `(45, 205)` … `(45, 216.4)`, `(48.8, 208.8)` …, `(56.4, 216.4)`). A print in
`travel()` showed the route answer `Stopped`, `snapped`, distance 0. A print at `RouteLayer::route`'s start lookup
showed no passable point within 2 steps, with the wall distance at the unit −64, −125, −186, −192 (1/64 units): the
units stood inside rock. The map file's cells there are open level 2. `MapDocument` row 0 is the file's last row
(row 0 of the decoded cells reads `2222…11####…`, the file's row 63), so the port was the prototype's scene mirrored
in y.

**After the fix** (`bigmap::file_cell`; harness `movement_harness --cleanroom big --pipeline <p> --jobs 2`,
release). Summary lines and rows verbatim:

```
Cleanroom:
big_choke cases=1 incomplete=0 rev/1k=0.40 revMax=13 flips/1k=1.02 wall/1k=10.8 stuck/1k=20.9 maxOv=0.728 ovBig=11135 enemyOv=0.000 wallPen=0.025 pushedOut=0 holdMoved=0.0000
big_fog   cases=1 incomplete=0 rev/1k=0.34 revMax=5 flips/1k=0.72 wall/1k=9.0 stuck/1k=2.3 maxOv=0.315 ovBig=23 enemyOv=0.000 wallPen=0.024 pushedOut=0 holdMoved=0.0000
    ticks=3847 timedOut=false rev=617 revMax=13 flips=1577 wallTicks=16678 wallBefore=0 wallInside=0 stuckTicks=32236 stillTravel=240.34 stillIdle=240.34 stillAnchored=0.00 stillHold=0.00 maxOv=0.728 ovBig=11135 enemyOv=0.000 wallPen=0.025 pushedOutAll=0 arrived=400/400 units=400
    ticks=2454 timedOut=false rev=101 revMax=5 flips=213 wallTicks=2652 wallBefore=0 wallInside=0 stuckTicks=691 stillTravel=45.82 stillIdle=45.82 stillAnchored=0.00 stillHold=0.00 maxOv=0.315 ovBig=23 enemyOv=0.000 wallPen=0.024 pushedOutAll=0 arrived=120/120 revealTick=1271 frozenTicks=9 units=120
Horizon (information only):
big_choke cases=1 incomplete=0 rev/1k=1.84 revMax=23 flips/1k=4.38 wall/1k=30.2 stuck/1k=3.5 maxOv=0.461 ovBig=4064 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
big_fog   cases=1 incomplete=0 rev/1k=6.32 revMax=67 flips/1k=10.25 wall/1k=63.4 stuck/1k=11.6 maxOv=0.412 ovBig=206 enemyOv=0.000 wallPen=0.000 pushedOut=0 holdMoved=0.0000
    ticks=2152 timedOut=false rev=1584 revMax=23 flips=3771 wallTicks=25988 wallBefore=0 wallInside=0 stuckTicks=3043 stillTravel=2883.91 stillIdle=2883.91 stillAnchored=0.00 stillHold=0.00 maxOv=0.461 ovBig=4064 enemyOv=0.000 wallPen=0.000 pushedOutAll=0 arrived=400/400 units=400
    ticks=2397 timedOut=false rev=1817 revMax=67 flips=2949 wallTicks=18237 wallBefore=0 wallInside=0 stuckTicks=3330 stillTravel=491.48 stillIdle=491.48 stillAnchored=0.00 stillHold=0.00 maxOv=0.412 ovBig=206 enemyOv=0.000 wallPen=0.000 pushedOutAll=0 arrived=120/120 revealTick=0 frozenTicks=715 units=120
```

Prototype reference (unchanged, §P-1.3 tile arm): `big_choke` 3,835 ticks, 400/400 through; `big_fog` 2,444 ticks,
120/120 arrived. The wall-clock times were 139 s (`Cleanroom`) and 254 s (`Horizon`) at a load of about 140.
