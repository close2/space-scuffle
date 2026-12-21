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

## 5. WP-C6: locomotion under `Cleanroom` against Amendment 13 (a) (branch `cleanroom-wp8`, frozen build `bad96626`)

Harness `movement_harness --cleanroom <set> --pipeline cleanroom --loco off|catalog [--tr-split on] --jobs 4`; raw
outputs in `~/scratch/cleanroom-wp8/r1/`. Criteria scripts `~/scratch/cleanroom-wp8/tools/{compare,bars}.py`
(surround and firing excluded, as Amendment 10). Verdict: plan Amendment 13 (b).

### 5.1 W-0 identity

`--loco off` on `dev`: every case line equals WP-C5's `~/scratch/cleanroom-wp7/r1/dev.txt` (`diff` empty).

### 5.2 W-1, W-2, W-3 (dev and validation; per-set rows report only)

```
# dev  bars(catalog): | dev | 0.77 · 1 · 0.291 · 49.79 (11.31) · 57/448 | 1 · 6.65 · 52 · 18.0 · 0.000 · 0.287 · 23 | 0 · 0.37 · 2 | 0.20 · 1 | 0.00 · 0 | 1.107 · 0.000 |
  blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  choke      rev/1k 0.77->0.77  flips/1k 0.61->0.61  (per set, report)
  headon     rev/1k 0.25->0.20  flips/1k 2.95->3.43  (per set, report)
  unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  fog        rev/1k 0.00->0.00  flips/1k 0.28->0.28  (per set, report)
  worst tick ratio: (1.0128755364806867, 'headon', '{}')
# held-20261219  bars(catalog): | 20261219 | 0.52 · 2 · 0.316 · 122.64 (10.05) · 82/1255 | 8 · 5.81 · 248 · 139.9 · 0.004 · 0.321 · 63 | 0 · 0.68 · 6 | 0.72 · 4 | 0.48 · 2 | 1.148 · 0.000 |
  blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  choke      rev/1k 0.53->0.52  flips/1k 0.28->0.28  (per set, report)
  headon     rev/1k 0.72->0.72  flips/1k 3.27->3.27  (per set, report)
  unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  fog        rev/1k 0.56->0.48  flips/1k 0.20->0.20  (per set, report)
  worst tick ratio: (1.009478672985782, 'blocked', '{"n":6,"off":-0.4121299372985959,"gap":0.9838361311284826,"state":"hold","type":"brute","angle":0.08785551046021278}')
# held-9600001  bars(catalog): | 9600001 | 0.45 · 2 · 0.320 · 104.19 (9.20) · 211/2193 | 8 · 6.42 · 283 · 143.2 · 0.008 · 0.304 · 59 | 0 · 0.53 · 5 | 0.73 · 3 | 0.54 · 4 | 1.085 · 0.000 |
  blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  choke      rev/1k 0.45->0.45  flips/1k 0.62->0.61  (per set, report)
  headon     rev/1k 0.70->0.73  flips/1k 1.34->1.32  (per set, report)
  unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  fog        rev/1k 0.41->0.54  flips/1k 0.24->0.30  (per set, report)
  worst tick ratio: (1.0075566750629723, 'fog', '{"sight":4.451590675860643,"n":7,"type":"runner","seed":264653}')
# held-9600002  bars(catalog): | 9600002 | 0.58 · 2 · 0.287 · 114.25 (7.42) · 124/1471 | 7 · 6.47 · 235 · 165.0 · 0.000 · 0.316 · 58 | 2 · 0.57 · 6 | 0.60 · 3 | 0.26 · 2 | 1.082 · 0.000 |
  blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  choke      rev/1k 0.52->0.58  flips/1k 0.52->0.52  (per set, report)
  headon     rev/1k 0.64->0.60  flips/1k 2.89->2.98  (per set, report)
  unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  fog        rev/1k 0.37->0.26  flips/1k 0.30->0.37  (per set, report)
  worst tick ratio: (1.0414012738853504, 'headon', '{"n":30,"cross":true,"cols":5,"type":"rifle","typeB":"runner","seed":218072}')
# held-9600003  bars(catalog): | 9600003 | 0.69 · 3 · 0.323 · 79.77 (5.80) · 353/2026 | 8 · 7.26 · 242 · 147.0 · 0.099 · 0.292 · 80 | 0 · 0.46 · 4 | 0.72 · 3 | 0.66 · 2 | 1.125 · 0.000 |
  blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  choke      rev/1k 0.70->0.69  flips/1k 0.72->0.74  (per set, report)
  headon     rev/1k 0.74->0.72  flips/1k 2.80->2.85  (per set, report)
  unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  fog        rev/1k 0.59->0.66  flips/1k 0.41->0.41  (per set, report)
  worst tick ratio: (1.0064308681672025, 'headon', '{"n":28,"cross":false,"cols":6,"type":"runner","typeB":"blade","seed":902558}')
# held-9600004  bars(catalog): | 9600004 | 0.38 · 2 · 0.317 · 104.43 (8.87) · 262/2012 | 8 · 6.58 · 235 · 147.0 · 0.153 · 0.312 · 70 | 0 · 0.62 · 16 | 0.58 · 2 | 0.75 · 4 | 1.031 · 0.000 |
  blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  choke      rev/1k 0.38->0.38  flips/1k 0.46->0.46  (per set, report)
  headon     rev/1k 0.58->0.58  flips/1k 2.70->2.70  (per set, report)
  unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  fog        rev/1k 0.61->0.75  flips/1k 0.56->0.53  (per set, report)
  worst tick ratio: (1.0169491525423728, 'choke', '{"n":44,"gapW":2.0360553858801724,"cols":16,"len":4.113594563212246,"type":"runner","seed":456672}')
# W-1 sums over dev,held-20261219,held-9600001,held-9600002,held-9600003,held-9600004
  blocked    rev/1k 0.000->0.000  flips/1k 0.000->0.000  pass
  choke      rev/1k 0.530->0.536  flips/1k 0.534->0.536  pass
  headon     rev/1k 0.660->0.649  flips/1k 2.618->2.662  pass
  unreach    rev/1k 0.000->0.000  flips/1k 0.000->0.000  pass
  fog        rev/1k 0.512->0.546  flips/1k 0.347->0.364  pass
FAILS: none
```

### 5.3 W-4 and W-8 (Amendment 6 (a) bars per set; flow per case against §P-R)

```
# catalog
dev       choke rev 0.77 worst 1 maxOv 0.291 flow min ratio 0.982 | headon 0.20/1 | fog 0.00/0 | blocked detour 1.107 | pass
20261219  choke rev 0.52 worst 2 maxOv 0.316 flow min ratio 0.946 | headon 0.72/4 | fog 0.48/2 | blocked detour 1.148 | pass
9600001   choke rev 0.45 worst 2 maxOv 0.320 flow min ratio 0.938 | headon 0.73/3 | fog 0.54/4 | blocked detour 1.085 | pass
9600002   choke rev 0.58 worst 2 maxOv 0.287 flow min ratio 0.963 | headon 0.60/3 | fog 0.26/2 | blocked detour 1.082 | pass
9600003   choke rev 0.69 worst 3 maxOv 0.323 flow min ratio 0.919 | headon 0.72/3 | fog 0.66/2 | blocked detour 1.125 | pass
9600004   choke rev 0.38 worst 2 maxOv 0.317 flow min ratio 0.953 | headon 0.58/2 | fog 0.75/4 | blocked detour 1.031 | pass
FAILS: none
# split (--tr-split on)
dev       choke rev 0.77 worst 1 maxOv 0.291 flow min ratio 0.982 | headon 0.20/1 | fog 0.00/0 | blocked detour 1.107 | pass
20261219  choke rev 0.57 worst 2 maxOv 0.316 flow min ratio 0.946 | headon 0.72/4 | fog 0.36/2 | blocked detour 1.148 | pass
9600001   choke rev 0.41 worst 2 maxOv 0.320 flow min ratio 0.938 | headon 0.70/3 | fog 0.54/4 | blocked detour 1.085 | pass
9600002   choke rev 0.53 worst 2 maxOv 0.287 flow min ratio 0.963 | headon 0.59/3 | fog 0.52/2 | blocked detour 1.082 | pass
9600003   choke rev 0.75 worst 3 maxOv 0.323 flow min ratio 0.952 | headon 0.75/3 | fog 0.57/2 | blocked detour 1.125 | pass
9600004   choke rev 0.43 worst 2 maxOv 0.317 flow min ratio 0.953 | headon 0.58/2 | fog 0.62/3 | blocked detour 1.03 | pass
FAILS: none
```

### 5.4 W-5 adversarial (`tricky`, catalog against baseline)

```
  t_pocket         {}                           ticks 201->201 (1.00) revMax 0->0 complete True->True ok
  t_plug           {}                           ticks 900->900 (1.00) revMax 0->0 complete False->False ok
  t_corridor       {}                           ticks 273->273 (1.00) revMax 2->2 complete True->True ok
  t_sleeper        {}                           ticks 251->251 (1.00) revMax 0->0 complete True->True ok
  t_chase          {}                           ticks 700->700 (1.00) revMax 12->8 complete False->False REPORT
  t_mixed          {}                           ticks 453->465 (1.03) revMax 1->0 complete True->True ok
  t_drop           {}                           ticks 399->402 (1.01) revMax 1->0 complete True->True ok
  t_spam           {}                           ticks 250->250 (1.00) revMax 7->7 complete True->True ok
  t_enemies        {}                           ticks 306->306 (1.00) revMax 0->0 complete True->True ok
  t_holdchoke      {}                           ticks 267->267 (1.00) revMax 0->0 complete True->True ok
  t_rockgoal       {}                           ticks 167->167 (1.00) revMax 2->2 complete True->True ok
  t_rock           {}                           ticks 324->324 (1.00) revMax 0->0 complete True->True ok
  t_overtake       {}                           ticks 606->606 (1.00) revMax 0->0 complete True->True ok
  t_overtake_push  {}                           ticks 654->641 (0.98) revMax 37->37 complete True->True REPORT
  t_xcross         {}                           ticks 405->396 (0.98) revMax 3->3 complete True->True ok
  t_xcross         {"n":40,"cols":5}            ticks 388->403 (1.04) revMax 3->2 complete True->True ok
  t_xcross         {"n":12,"typeB":"brute"}     ticks 420->437 (1.04) revMax 1->5 complete True->True FAIL revMax
  t_overtake_push  {"w":4,"n":20}               ticks 635->635 (1.00) revMax 13->22 complete True->True REPORT
W-5 FAILS: ['t_xcross{"n":12,"typeB":"brute"}']
```

The miss traced: with the brutes' `turn_before_move` switched off in the fixture (diagnostic run, fixture restored),
`t_xcross {"n":12,"typeB":"brute"}` gives the baseline's 420 ticks and worst unit 1.

### 5.5 W-6 and W-7 (`p23` set)

```
# off
t_mixed {"gap":1.4,"big":"hulk50"} ticks=391 timedOut=false rev=15 revMax=4 flips=36 wallPen=0.024 small=10/10 big=4/4 bigWentAround=0 rev/1k=2.74
t_mixed {"gap":1.8,"big":"hulk75"} ticks=428 timedOut=false rev=18 revMax=6 flips=51 wallPen=0.023 small=10/10 big=4/4 bigWentAround=0 rev/1k=3.00
t_mixed {"gap":1.4,"big":"hulk75"} ticks=1200 timedOut=true rev=8 revMax=3 flips=25 wallPen=0.023 small=10/10 big=2/4 bigWentAround=0 rev/1k=0.48
t_mixed {"gap":1.8,"big":"brute"} ticks=443 timedOut=false rev=9 revMax=3 flips=31 wallPen=0.022 small=10/10 big=4/4 bigWentAround=0 rev/1k=1.45
p2_follow {} ticks=570 timedOut=false rev=16 revMax=8 flips=0 wallPen=0.018 legs=3/3 resting=6/6 farthest=2.89 rev/1k=4.01
p2_follow {"type":"blade"} ticks=573 timedOut=false rev=12 revMax=4 flips=0 wallPen=0.013 legs=3/3 resting=6/6 farthest=3.19 rev/1k=2.99
p2_follow {"n":12,"type":"rifle"} ticks=576 timedOut=false rev=20 revMax=5 flips=0 wallPen=0.023 legs=3/3 resting=12/12 farthest=3.79 rev/1k=2.67
p2_patrol {} ticks=986 timedOut=false rev=0 revMax=0 flips=0 wallPen=0.009 legs=4/4 rev/1k=0.00
p2_patrol {"type":"blade"} ticks=1332 timedOut=false rev=26 revMax=4 flips=2 wallPen=0.008 legs=4/4 rev/1k=1.63
p2_patrol {"n":24,"type":"rifle"} ticks=1277 timedOut=false rev=0 revMax=0 flips=0 wallPen=0.010 legs=4/4 rev/1k=0.00
choke {"type":"worker"} ticks=303 timedOut=false rev=7 revMax=2 flips=4 wallPen=0.024 through=40/40 rev/1k=0.58
headon {"type":"worker","typeB":"worker"} ticks=248 timedOut=false rev=0 revMax=0 flips=11 wallPen=0.000 arrived=40/40 rev/1k=0.00
p2_patrol {"type":"worker"} ticks=1034 timedOut=false rev=0 revMax=0 flips=0 wallPen=0.009 legs=4/4 rev/1k=0.00
# catalog
t_mixed {"gap":1.4,"big":"hulk50"} ticks=456 timedOut=false rev=18 revMax=4 flips=63 wallPen=0.021 small=10/10 big=4/4 bigWentAround=0 rev/1k=2.82
t_mixed {"gap":1.8,"big":"hulk75"} ticks=481 timedOut=false rev=38 revMax=11 flips=82 wallPen=0.023 small=10/10 big=4/4 bigWentAround=0 rev/1k=5.64
t_mixed {"gap":1.4,"big":"hulk75"} ticks=424 timedOut=false rev=13 revMax=7 flips=21 wallPen=0.023 small=10/10 big=4/4 bigWentAround=0 rev/1k=2.19
t_mixed {"gap":1.8,"big":"brute"} ticks=1200 timedOut=true rev=13 revMax=4 flips=33 wallPen=0.022 small=10/10 big=1/4 bigWentAround=0 rev/1k=0.77
p2_follow {} ticks=569 timedOut=false rev=7 revMax=3 flips=0 wallPen=0.005 legs=3/3 resting=6/6 farthest=3.04 rev/1k=1.76
p2_follow {"type":"blade"} ticks=573 timedOut=false rev=12 revMax=4 flips=0 wallPen=0.013 legs=3/3 resting=6/6 farthest=3.19 rev/1k=2.99
p2_follow {"n":12,"type":"rifle"} ticks=576 timedOut=false rev=20 revMax=5 flips=0 wallPen=0.023 legs=3/3 resting=12/12 farthest=3.79 rev/1k=2.67
p2_patrol {} ticks=986 timedOut=false rev=0 revMax=0 flips=0 wallPen=0.009 legs=4/4 rev/1k=0.00
p2_patrol {"type":"blade"} ticks=1332 timedOut=false rev=26 revMax=4 flips=2 wallPen=0.008 legs=4/4 rev/1k=1.63
p2_patrol {"n":24,"type":"rifle"} ticks=1277 timedOut=false rev=0 revMax=0 flips=0 wallPen=0.010 legs=4/4 rev/1k=0.00
choke {"type":"worker"} ticks=354 timedOut=false rev=14 revMax=2 flips=21 wallPen=0.023 through=40/40 rev/1k=0.99
headon {"type":"worker","typeB":"worker"} ticks=262 timedOut=false rev=0 revMax=0 flips=1 wallPen=0.000 arrived=40/40 rev/1k=0.00
p2_patrol {"type":"worker"} ticks=1105 timedOut=false rev=0 revMax=0 flips=8 wallPen=0.008 legs=4/4 rev/1k=0.00
```

W-6 as registered misses: the scene's walls lie on quarter cells (`to_quarter`, the prototype's own rounding), so
the gaps 1.4 and 1.8 are 1.5 and 2.0 wide and give exact clearances 0.75 and 1.0, which `hulk75` and `brute` fit
exactly (B-414). Worker scenes: choke 303 → 354 ticks (1.168×, W-3 miss), head-on 248 → 262 (1.056×), patrol
1034 → 1105 (1.069×).

### 5.6 W-9 test seed 9,700,005 (run once on `bad96626`, `--test-seed-once bad96626`; nothing changed afterwards)

```
# held-9700005  bars(catalog): | 9700005 | 0.96 · 3 · 0.262 · 102.58 (4.04) · 284/2479 | 8 · 6.46 · 301 · 133.0 · 0.019 · 0.284 · 69 | 0 · 0.39 · 3 | 0.73 · 3 | 0.32 · 2 | 1.129 · 0.000 |
  blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  choke      rev/1k 0.90->0.96  flips/1k 1.14->1.11  (per set, report)
  headon     rev/1k 0.83->0.73  flips/1k 3.45->3.01  (per set, report)
  unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  (per set, report)
  fog        rev/1k 0.32->0.32  flips/1k 0.15->0.15  (per set, report)
  worst tick ratio: (1.005, 'blocked', '{"n":2,"off":-0.25402289209887385,"gap":1.137205853080377,"state":"hold","type":"brute","angle":-0.14589572241529825}')
# W-1 sums over held-9700005
  blocked    rev/1k 0.000->0.000  flips/1k 0.000->0.000  pass
  choke      rev/1k 0.901->0.961  flips/1k 1.140->1.114  pass
  headon     rev/1k 0.831->0.728  flips/1k 3.452->3.011  pass
  unreach    rev/1k 0.000->0.000  flips/1k 0.000->0.000  pass
  fog        rev/1k 0.324->0.324  flips/1k 0.147->0.147  pass
FAILS: none
# bars (catalog)
| 9700005 | 0.96 · 3 · 0.262 · 102.58 (4.04) · 284/2479 | 8 · 6.46 · 301 · 133.0 · 0.019 · 0.284 · 69 | 0 · 0.39 · 3 | 0.73 · 3 | 0.32 · 2 | 1.129 · 0.000 |
```

## P-2. Prototype step P-2: radius split, Follow and Patrol (plan Amendment 11)

### P-2.0 Step 0: re-baseline (A9-2 / A9-11 ported, exact arc merge)

Arc-merge check (`mergecheck.js`, 200,000 random arc sets of 1–7 arcs split at ±π, join tolerance 0.02, compared with a
JavaScript transcription of `arcs::merge_connected_to_zero`): the fixpoint loop differs in 11,894 sets, in flags only
(bounds: 0 differences); the original two-pass scan differs in bounds in 3,155. After the change `sim.js` is the sweep.

Outputs after the change (`node run.js sum dev`, `sum held <seed>`; `coarse: "full"`), family lines verbatim:

```
# dev-full
blocked   cases=5 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.051 friendsDisplaced=0
choke     cases=3 incomplete=0 rev/1k=0.77 revMax=1 flips/1k=0.06 wall/1k=10.6 stuck/1k=0.4 maxOv=0.338 ovBig=14 enemyOv=0 pushedOut=0 holdMoved=0 flow=18.4,11.31,20.42 wallBefore=29 wallInside=300
surround  cases=2 incomplete=0 rev/1k=3.56 revMax=11 flips/1k=0.57 wall/1k=0.0 stuck/1k=6.2 maxOv=0.2 ovBig=1 enemyOv=0 pushedOut=0 holdMoved=0 fillSecs=5.3,4 att=58/100,0/100
firing    cases=1 incomplete=0 rev/1k=0.37 revMax=5 flips/1k=0.29 wall/1k=0.0 stuck/1k=5.9 maxOv=0.162 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=2 incomplete=0 rev/1k=0.20 revMax=1 flips/1k=0.71 wall/1k=0.0 stuck/1k=3.7 maxOv=0.168 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=13.9 stuck/1k=0.3 maxOv=0.126 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 89455bd cases=17
# held-20261219
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.148 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.61 revMax=2 flips/1k=0.09 wall/1k=8.2 stuck/1k=0.1 maxOv=0.261 ovBig=8 enemyOv=0 pushedOut=0 holdMoved=0 flow=15.48,19.44,18.64,13.57,11.88,13.27,21,10.16 wallBefore=38 wallInside=605
surround  cases=8 incomplete=0 rev/1k=2.66 revMax=30 flips/1k=0.33 wall/1k=0.0 stuck/1k=11.1 maxOv=0.35 ovBig=26 enemyOv=0.025 pushedOut=0 holdMoved=0 fillSecs=7.8,5,9.8,4.4,9.2,7.3,6.8,3.3 att=46/46,39/51,56/110,29/48,33/104,51/84,23/57,16/42
firing    cases=8 incomplete=0 rev/1k=0.83 revMax=10 flips/1k=0.34 wall/1k=0.0 stuck/1k=12.1 maxOv=0.292 ovBig=59 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.60 revMax=2 flips/1k=0.38 wall/1k=0.0 stuck/1k=15.5 maxOv=0.187 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.31 revMax=2 flips/1k=0.03 wall/1k=15.7 stuck/1k=2.0 maxOv=0.144 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 5000b643 cases=56
# held-9600001
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.085 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.62 revMax=2 flips/1k=0.01 wall/1k=14.2 stuck/1k=0.6 maxOv=0.335 ovBig=39 enemyOv=0 pushedOut=0 holdMoved=0 flow=14.18,17.5,14.02,12.69,9.64,9.87,17.22,11.25 wallBefore=126 wallInside=1278
surround  cases=8 incomplete=0 rev/1k=2.46 revMax=31 flips/1k=0.35 wall/1k=0.0 stuck/1k=8.7 maxOv=0.207 ovBig=8 enemyOv=0.003 pushedOut=0 holdMoved=0 fillSecs=8.2,6.8,6.2,2.8,7.8,5.5,8.6,5.3 att=62/119,38/114,80/89,16/104,24/51,70/101,25/57,62/62
firing    cases=8 incomplete=0 rev/1k=0.61 revMax=6 flips/1k=0.22 wall/1k=0.0 stuck/1k=8.0 maxOv=0.247 ovBig=42 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.60 revMax=3 flips/1k=0.26 wall/1k=0.0 stuck/1k=2.4 maxOv=0.204 ovBig=1 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.34 revMax=3 flips/1k=0.00 wall/1k=15.1 stuck/1k=2.5 maxOv=0.152 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 49f90d14 cases=56
# held-9600002
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.082 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.61 revMax=3 flips/1k=0.06 wall/1k=12.2 stuck/1k=0.4 maxOv=0.255 ovBig=3 enemyOv=0 pushedOut=0 holdMoved=0 flow=20.5,7.67,18.27,15.74,8.23,11.41,12.8,20.09 wallBefore=68 wallInside=987
surround  cases=8 incomplete=0 rev/1k=1.71 revMax=12 flips/1k=0.29 wall/1k=0.0 stuck/1k=11.9 maxOv=0.225 ovBig=4 enemyOv=0.007 pushedOut=0 holdMoved=0 fillSecs=3.7,12.6,3.2,5.2,11.9,3.8,7.3,3.5 att=16/57,46/91,20/107,40/48,54/54,13/60,44/64,42/44
firing    cases=8 incomplete=2 rev/1k=0.76 revMax=16 flips/1k=0.28 wall/1k=0.2 stuck/1k=10.8 maxOv=0.267 ovBig=73 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.60 revMax=3 flips/1k=0.53 wall/1k=0.0 stuck/1k=9.7 maxOv=0.191 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.37 revMax=2 flips/1k=0.04 wall/1k=15.5 stuck/1k=1.0 maxOv=0.172 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 8eb8c7e4 cases=56
# held-9600003
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.125 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.58 revMax=2 flips/1k=0.08 wall/1k=13.3 stuck/1k=1.1 maxOv=0.357 ovBig=30 enemyOv=0 pushedOut=0 holdMoved=0 flow=6.13,9.06,14.1,16.78,11.75,6.89,6.29,8.93 wallBefore=270 wallInside=1064
surround  cases=8 incomplete=0 rev/1k=4.77 revMax=108 flips/1k=0.52 wall/1k=0.0 stuck/1k=17.9 maxOv=0.372 ovBig=53 enemyOv=0.036 pushedOut=0 holdMoved=0 fillSecs=8.3,6.1,4.6,6,8.7,7.7,5.7,10.3 att=29/99,20/101,30/120,25/110,35/87,25/84,58/101,53/72
firing    cases=8 incomplete=0 rev/1k=0.49 revMax=18 flips/1k=0.11 wall/1k=0.0 stuck/1k=5.4 maxOv=0.265 ovBig=29 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.73 revMax=3 flips/1k=0.42 wall/1k=0.0 stuck/1k=10.7 maxOv=0.18 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.44 revMax=2 flips/1k=0.02 wall/1k=15.8 stuck/1k=3.6 maxOv=0.16 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT f2aebb21 cases=56
# held-9600004
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.031 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.44 revMax=2 flips/1k=0.03 wall/1k=13.4 stuck/1k=0.8 maxOv=0.265 ovBig=20 enemyOv=0 pushedOut=0 holdMoved=0 flow=14.33,10.54,8.25,10.66,15.57,9,17.57,16.28 wallBefore=188 wallInside=1186
surround  cases=8 incomplete=0 rev/1k=2.15 revMax=27 flips/1k=0.31 wall/1k=0.0 stuck/1k=8.6 maxOv=0.254 ovBig=10 enemyOv=0.007 pushedOut=0 holdMoved=0 fillSecs=4.2,6.2,4.2,7.8,9.4,5.4,4.2,7.7 att=22/70,19/53,13/102,52/69,45/94,61/61,29/63,48/48
firing    cases=8 incomplete=0 rev/1k=0.64 revMax=16 flips/1k=0.25 wall/1k=0.0 stuck/1k=8.6 maxOv=0.245 ovBig=25 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.56 revMax=3 flips/1k=0.38 wall/1k=0.0 stuck/1k=8.5 maxOv=0.158 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.45 revMax=2 flips/1k=0.08 wall/1k=16.1 stuck/1k=3.2 maxOv=0.186 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 433cea4c cases=56
# dev, coarse "tile"
blocked   cases=5 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.051 friendsDisplaced=0
choke     cases=3 incomplete=0 rev/1k=1.06 revMax=2 flips/1k=0.10 wall/1k=11.5 stuck/1k=0.3 maxOv=0.259 ovBig=12 enemyOv=0 pushedOut=0 holdMoved=0 flow=18.06,11.59,20.42 wallBefore=37 wallInside=324
surround  cases=2 incomplete=0 rev/1k=3.56 revMax=11 flips/1k=0.57 wall/1k=0.0 stuck/1k=6.2 maxOv=0.2 ovBig=1 enemyOv=0 pushedOut=0 holdMoved=0 fillSecs=5.3,4 att=58/100,0/100
firing    cases=1 incomplete=0 rev/1k=0.40 revMax=5 flips/1k=0.22 wall/1k=0.0 stuck/1k=8.1 maxOv=0.159 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=2 incomplete=0 rev/1k=0.20 revMax=1 flips/1k=0.71 wall/1k=0.0 stuck/1k=3.7 maxOv=0.168 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.1 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=13.0 stuck/1k=0.3 maxOv=0.126 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT ff2050b1 cases=17
```

Amendment 6 (a) bars (reference column of that amendment): choke rev/1k ≤ 1.0, worst ≤ 5, max overlap ≤ 0.45, flow
per case equal to the reference (unchanged by step 0); surround rev/1k ≤ 6 (worst 4.77), attackers summed 293 / 377 /
275 / 275 / 289 against 293 / 373 / 276 / 276 / 290 (≥ 0.95×), fill summed 53.6 / 51.2 / 51.2 / 57.4 / 49.1 against
53.6 / 50.9 / 54.3 / 59.1 / 48.5 (≤ 1.15×), enemy overlap ≤ 0.036, max overlap ≤ 0.372; firing unfinished ≤ 2 (the
saturated line on 9,600,002, as before), rev/1k ≤ 0.83; head-on and fog unchanged; blocked and unreachable rev 0.
`tricky`: byte-identical to §P-R (18 cases, `msPerTick` excluded). **All bars hold.**

### P-2.1 Criterion 1: gaps (`node run.js one t_mixed '<params>'`, frozen build `f58a7d1d`)

```
t_mixed {"gap":1.4,"big":"hulk50"}
ticks=377 timedOut=false rev=12 revMax=3 flips=1 wallTicks=115 stuckTicks=57 stillTravel=3.28 maxOv=0.287 ovAt=132:move/move ovBig=2 enemyOv=0 wallPen=0 small=10/10 big=4/4 bigWentAround=0 units=14 coarse=null
t_mixed {"gap":1.8,"big":"hulk75"}
ticks=360 timedOut=false rev=7 revMax=2 flips=7 wallTicks=186 stuckTicks=61 stillTravel=4.85 maxOv=0.251 ovAt=133:move/move ovBig=4 enemyOv=0 wallPen=0 small=10/10 big=4/4 bigWentAround=0 units=14 coarse=null
t_mixed {"gap":1.4,"big":"hulk75"}
ticks=457 timedOut=false rev=0 revMax=0 flips=0 wallTicks=119 stuckTicks=25 stillTravel=2.69 maxOv=0.199 ovAt=139:move/move ovBig=0 enemyOv=0 wallPen=0 small=10/10 big=4/4 bigWentAround=4 units=14 coarse=null
t_mixed {"gap":1.8,"big":"brute"}
ticks=452 timedOut=false rev=1 revMax=1 flips=0 wallTicks=80 stuckTicks=5 stillTravel=0.66 maxOv=0.139 ovAt=124:move/move ovBig=0 enemyOv=0 wallPen=0 small=10/10 big=4/4 bigWentAround=4 units=14 coarse=null
```

Pass: the big units with terrain radius 0.5 (gap 1.4) and 0.75 (gap 1.8) all take the gap (`bigWentAround=0`); with
0.75 at gap 1.4 and with `brute` (`tr` = `r` = 1.0) at gap 1.8 all four go round (`bigWentAround=4`); every unit
arrives; `wallPen=0`.

### P-2.2 Criterion 2: identity, and criterion 3: the split arm (`P.trSplit`)

Without `trSplit` (no type with `tr` ≠ `r` in use), dev, `tricky` and the five validation sets equal step 0's outputs
(§P-2.0) except the wall-clock field `msPerTick` inside two `INCOMPLETE` notes of 9,600,002: same fingerprints. The
measurement was made before the freeze and repeated on `f58a7d1d` with identical outputs. With `trSplit`
(`node bars.js <§P-R set> <arm>`, Amendment 6 (a) bars against its reference column):

| Set | Result | Changed family lines against step 0 |
|---|---|---|
| dev | PASS | none |
| 20261219 | PASS | choke firing unreach fog  |
| 9600001 | PASS | choke firing unreach fog  |
| 9600002 | PASS | choke firing headon unreach fog  |
| 9600003 | PASS | choke firing unreach fog  |
| 9600004 | PASS | blocked choke firing unreach fog  |

`tricky` with `trSplit`: every case has the same completion and worst unit; `t_mixed` (brutes now `tr` 0.75, gap 1.4)
453 → 457 ticks, all others byte-identical in ticks. **Criterion 3 passes.**

Split-arm family lines, verbatim:

```
# dev
blocked   cases=5 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.051 friendsDisplaced=0
choke     cases=3 incomplete=0 rev/1k=0.77 revMax=1 flips/1k=0.06 wall/1k=10.6 stuck/1k=0.4 maxOv=0.338 ovBig=14 enemyOv=0 pushedOut=0 holdMoved=0 flow=18.4,11.31,20.42 wallBefore=29 wallInside=300
surround  cases=2 incomplete=0 rev/1k=3.56 revMax=11 flips/1k=0.57 wall/1k=0.0 stuck/1k=6.2 maxOv=0.2 ovBig=1 enemyOv=0 pushedOut=0 holdMoved=0 fillSecs=5.3,4 att=58/100,0/100
firing    cases=1 incomplete=0 rev/1k=0.37 revMax=5 flips/1k=0.29 wall/1k=0.0 stuck/1k=5.9 maxOv=0.162 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=2 incomplete=0 rev/1k=0.20 revMax=1 flips/1k=0.71 wall/1k=0.0 stuck/1k=3.7 maxOv=0.168 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=13.9 stuck/1k=0.3 maxOv=0.126 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 89455bd cases=17
# 20261219
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.148 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.62 revMax=2 flips/1k=0.08 wall/1k=7.6 stuck/1k=0.1 maxOv=0.261 ovBig=8 enemyOv=0 pushedOut=0 holdMoved=0 flow=15.48,19.44,18.64,13.57,11.88,13.27,21,10.16 wallBefore=32 wallInside=569
surround  cases=8 incomplete=0 rev/1k=2.66 revMax=30 flips/1k=0.33 wall/1k=0.0 stuck/1k=11.1 maxOv=0.35 ovBig=26 enemyOv=0.025 pushedOut=0 holdMoved=0 fillSecs=7.8,5,9.8,4.4,9.2,7.3,6.8,3.3 att=46/46,39/51,56/110,29/48,33/104,51/84,23/57,16/42
firing    cases=8 incomplete=0 rev/1k=0.87 revMax=16 flips/1k=0.34 wall/1k=0.0 stuck/1k=10.9 maxOv=0.292 ovBig=59 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.60 revMax=2 flips/1k=0.38 wall/1k=0.0 stuck/1k=15.5 maxOv=0.187 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.3 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.33 revMax=2 flips/1k=0.06 wall/1k=14.1 stuck/1k=2.6 maxOv=0.144 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 693e4034 cases=56
# 9600001
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.085 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.63 revMax=2 flips/1k=0.03 wall/1k=13.4 stuck/1k=1.0 maxOv=0.335 ovBig=35 enemyOv=0 pushedOut=0 holdMoved=0 flow=14.18,17.5,14.02,12.69,10.13,10.04,17.22,11.25 wallBefore=119 wallInside=1194
surround  cases=8 incomplete=0 rev/1k=2.46 revMax=31 flips/1k=0.35 wall/1k=0.0 stuck/1k=8.7 maxOv=0.207 ovBig=8 enemyOv=0.003 pushedOut=0 holdMoved=0 fillSecs=8.2,6.8,6.2,2.8,7.8,5.5,8.6,5.3 att=62/119,38/114,80/89,16/104,24/51,70/101,25/57,62/62
firing    cases=8 incomplete=0 rev/1k=0.60 revMax=3 flips/1k=0.25 wall/1k=0.0 stuck/1k=7.3 maxOv=0.247 ovBig=42 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.60 revMax=3 flips/1k=0.26 wall/1k=0.0 stuck/1k=2.4 maxOv=0.204 ovBig=1 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.1 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.34 revMax=3 flips/1k=0.00 wall/1k=15.0 stuck/1k=3.0 maxOv=0.152 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT d39faafa cases=56
# 9600002
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.082 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.55 revMax=3 flips/1k=0.04 wall/1k=11.9 stuck/1k=0.3 maxOv=0.255 ovBig=2 enemyOv=0 pushedOut=0 holdMoved=0 flow=20.5,8.77,18.27,15.74,8.77,11.41,12.8,20.09 wallBefore=46 wallInside=973
surround  cases=8 incomplete=0 rev/1k=1.71 revMax=12 flips/1k=0.29 wall/1k=0.0 stuck/1k=11.9 maxOv=0.225 ovBig=4 enemyOv=0.007 pushedOut=0 holdMoved=0 fillSecs=3.7,12.6,3.2,5.2,11.9,3.8,7.3,3.5 att=16/57,46/91,20/107,40/48,54/54,13/60,44/64,42/44
firing    cases=8 incomplete=2 rev/1k=0.60 revMax=9 flips/1k=0.30 wall/1k=0.1 stuck/1k=10.8 maxOv=0.267 ovBig=71 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.61 revMax=3 flips/1k=0.53 wall/1k=0.0 stuck/1k=9.7 maxOv=0.191 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.3 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.37 revMax=1 flips/1k=0.00 wall/1k=14.5 stuck/1k=2.9 maxOv=0.172 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 9f6a7687 cases=56
# 9600003
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.125 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.66 revMax=3 flips/1k=0.07 wall/1k=11.2 stuck/1k=1.2 maxOv=0.357 ovBig=22 enemyOv=0 pushedOut=0 holdMoved=0 flow=6.63,9.06,14.1,16.78,11.75,8.33,6.82,8.93 wallBefore=187 wallInside=937
surround  cases=8 incomplete=0 rev/1k=4.77 revMax=108 flips/1k=0.52 wall/1k=0.0 stuck/1k=17.9 maxOv=0.372 ovBig=53 enemyOv=0.036 pushedOut=0 holdMoved=0 fillSecs=8.3,6.1,4.6,6,8.7,7.7,5.7,10.3 att=29/99,20/101,30/120,25/110,35/87,25/84,58/101,53/72
firing    cases=8 incomplete=0 rev/1k=0.47 revMax=18 flips/1k=0.14 wall/1k=0.0 stuck/1k=5.6 maxOv=0.265 ovBig=29 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.73 revMax=3 flips/1k=0.42 wall/1k=0.0 stuck/1k=10.7 maxOv=0.18 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.2 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.39 revMax=2 flips/1k=0.07 wall/1k=15.5 stuck/1k=4.7 maxOv=0.16 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 556e15f1 cases=56
# 9600004
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.032 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.44 revMax=2 flips/1k=0.03 wall/1k=13.0 stuck/1k=0.4 maxOv=0.265 ovBig=14 enemyOv=0 pushedOut=0 holdMoved=0 flow=14.33,10.54,9.48,10.66,15.57,10.04,17.57,16.28 wallBefore=139 wallInside=1180
surround  cases=8 incomplete=0 rev/1k=2.15 revMax=27 flips/1k=0.31 wall/1k=0.0 stuck/1k=8.6 maxOv=0.254 ovBig=10 enemyOv=0.007 pushedOut=0 holdMoved=0 fillSecs=4.2,6.2,4.2,7.8,9.4,5.4,4.2,7.7 att=22/70,19/53,13/102,52/69,45/94,61/61,29/63,48/48
firing    cases=8 incomplete=0 rev/1k=0.51 revMax=6 flips/1k=0.19 wall/1k=0.0 stuck/1k=7.1 maxOv=0.245 ovBig=25 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.56 revMax=3 flips/1k=0.38 wall/1k=0.0 stuck/1k=8.5 maxOv=0.158 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.3 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.54 revMax=2 flips/1k=0.11 wall/1k=15.2 stuck/1k=3.2 maxOv=0.186 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT c9c74667 cases=56
```

### P-2.3 Item 5: Follow and Patrol (information)

```
p2_follow {}
ticks=571 timedOut=false rev=7 revMax=4 flips=6 wallTicks=0 stuckTicks=1 stillTravel=7.14 maxOv=0.13 ovAt=417:move/move ovBig=0 enemyOv=0 wallPen=0 legs=3/3 resting=6/6 farthest=3.19 units=7 coarse=null
p2_follow {"type":"blade"}
ticks=576 timedOut=false rev=8 revMax=4 flips=3 wallTicks=6 stuckTicks=1 stillTravel=3.73 maxOv=0.133 ovAt=265:move/move ovBig=0 enemyOv=0 wallPen=0 legs=3/3 resting=6/6 farthest=3.61 units=7 coarse=null
p2_follow {"n":12,"type":"rifle"}
ticks=572 timedOut=false rev=37 revMax=6 flips=9 wallTicks=16 stuckTicks=5 stillTravel=13.26 maxOv=0.168 ovAt=270:move/move ovBig=0 enemyOv=0 wallPen=0 legs=3/3 resting=12/12 farthest=5.08 units=13 coarse=null
p2_patrol {}
ticks=986 timedOut=false rev=0 revMax=0 flips=0 wallTicks=174 stuckTicks=0 stillTravel=0 maxOv=0.126 ovAt=26:move/move ovBig=0 enemyOv=0 wallPen=0 legs=4/4 units=12 coarse=null
p2_patrol {"type":"blade"}
ticks=1335 timedOut=false rev=24 revMax=4 flips=0 wallTicks=172 stuckTicks=0 stillTravel=0.14 maxOv=0.125 ovAt=13:move/move ovBig=0 enemyOv=0 wallPen=0 legs=4/4 units=12 coarse=null
p2_patrol {"n":24,"type":"rifle"}
ticks=1277 timedOut=false rev=0 revMax=0 flips=0 wallTicks=465 stuckTicks=0 stillTravel=0 maxOv=0.124 ovAt=992:move/move ovBig=0 enemyOv=0 wallPen=0 legs=4/4 units=24 coarse=null
```

Every case completes (Follow: three leader legs, every follower at rest by the leader or by a resting follower, farthest
3.2–5.1 from the leader; Patrol: four legs through a 3-wide gap). Rev/1k (run.js's definition, all units): Follow 1.75
/ 1.98 / 4.98, Patrol 0 / 1.50 / 0. The Follow rows exceed the 1.2 information bar: the reversals are contact pushes
between followers in the stop-and-go of 5.0.14's rest rule behind a slower leader (rest on touch, resume after the
leader moves the slop 1.0; traced: every reversal is a follower behind the leader, five of seven at rest), not a
steering fault; recorded, not tuned (item 5 does not gate). Two rules had to match the Rust code before Follow worked
at all, both found on the development scene: a rest by a resting follower counts only while that rest is still valid
(`resting_on`), and the joining follower inherits that follower's anchor (`follow.rs`, the `joined` anchor); without
them resting followers chain-rest on one another and never resume.

### P-2.4 Criterion 4: test seed 9,700,003 (run once on `f58a7d1d`; nothing changed afterwards)

`node run.js sum held 9700003` without and with `P_OVERRIDE='{"trSplit":true}'`, verbatim:

```
# without trSplit
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.076 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.50 revMax=3 flips/1k=0.11 wall/1k=11.4 stuck/1k=2.0 maxOv=0.244 ovBig=16 enemyOv=0 pushedOut=0 holdMoved=0 flow=15.35,8.65,6.11,8.45,6.37,22.5,6.76,19.64 wallBefore=300 wallInside=954
surround  cases=8 incomplete=0 rev/1k=2.20 revMax=18 flips/1k=0.40 wall/1k=0.0 stuck/1k=10.4 maxOv=0.245 ovBig=5 enemyOv=0.028 pushedOut=0 holdMoved=0 fillSecs=8.6,3.9,5.7,6.3,5,5,6.1,6.6 att=30/61,29/45,23/87,29/64,17/90,56/56,21/67,23/96
firing    cases=8 incomplete=0 rev/1k=0.51 revMax=7 flips/1k=0.22 wall/1k=0.0 stuck/1k=8.9 maxOv=0.247 ovBig=27 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.66 revMax=5 flips/1k=0.53 wall/1k=0.0 stuck/1k=15.4 maxOv=0.19 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.30 revMax=2 flips/1k=0.00 wall/1k=14.5 stuck/1k=3.4 maxOv=0.158 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT cfe19b37 cases=56
# with trSplit
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.076 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.50 revMax=2 flips/1k=0.05 wall/1k=9.1 stuck/1k=1.2 maxOv=0.224 ovBig=11 enemyOv=0 pushedOut=0 holdMoved=0 flow=15.35,9.38,6.47,9.01,6.8,22.5,7.52,19.64 wallBefore=198 wallInside=796
surround  cases=8 incomplete=0 rev/1k=2.20 revMax=18 flips/1k=0.40 wall/1k=0.0 stuck/1k=10.4 maxOv=0.245 ovBig=5 enemyOv=0.028 pushedOut=0 holdMoved=0 fillSecs=8.6,3.9,5.7,6.3,5,5,6.1,6.6 att=30/61,29/45,23/87,29/64,17/90,56/56,21/67,23/96
firing    cases=8 incomplete=0 rev/1k=0.65 revMax=12 flips/1k=0.23 wall/1k=0.0 stuck/1k=9.8 maxOv=0.247 ovBig=27 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.66 revMax=5 flips/1k=0.53 wall/1k=0.0 stuck/1k=15.4 maxOv=0.19 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.1 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.47 revMax=2 flips/1k=0.05 wall/1k=13.9 stuck/1k=4.8 maxOv=0.158 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT c95141f6 cases=56
```

`node bars.js` (split against unsplit): every family passes (choke flow per case ≥ 1.000× the unsplit run, surround
attackers 228 / 228 and fill 47.2 / 47.2, firing rev/1k 0.65, head-on worst 5, fog rev/1k 0.47). **Verdict P-2: pass.**

## P-3. Prototype step P-3: turn rates, acceleration, B-92's lateral bound (plan Amendment 12)

### P-3.1 Development and validation (frozen build `5f3be3f9`; the model code is unchanged since `f58a7d1d`)

Two corrections were made on the development scenes before any criterion run, both matching the Rust code: units not
in mode `move` (arrived, resting, waiting, attacking) stand at once, as `MotionProposal::finish` does, instead of
decelerating (worker scenes slid past their goals and never went idle); the braking speed `√(2·decel·d)` caps the
desired speed in `goTo`, where the stall counter sees it, instead of after steering (braking was read as a stall).

`node p3.js <set>` per arm, `node p3.js cmp off-<set>.jsonl catalog-<set>.jsonl` (criteria 1–3):

```
# dev
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 645->645 (1.000)
choke      rev/1k 0.77->0.90  flips/1k 0.06->0.10  ticks 850->849 (0.999)
surround   rev/1k 3.56->4.13  flips/1k 0.57->0.59  ticks 1235->1244 (1.007)
firing     rev/1k 0.37->0.37  flips/1k 0.29->0.29  ticks 700->700 (1.000)
headon     rev/1k 0.20->0.30  flips/1k 0.71->1.01  ticks 494->494 (1.000)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1400->1400 (1.000)
fog        rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 758->758 (1.000)
FAIL: choke flips/1k 0.06->0.10; headon rev/1k 0.20->0.30; headon flips/1k 0.71->1.01
# tricky
tricky     rev/1k 1.73->1.73  flips/1k 0.40->0.35  ticks 5560->5597 (1.007)
PASS
# workers
choke      rev/1k 0.67->0.22  flips/1k 0.00->0.11  ticks 601->624 (1.038)
headon     rev/1k 0.34->0.19  flips/1k 0.93->0.81  ticks 513->527 (1.027)
p2_patrol  rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1035->1094 (1.057)
FAIL: choke flips/1k 0.00->0.11
# 20261219
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1402->1403 (1.001)
choke      rev/1k 0.61->0.61  flips/1k 0.09->0.09  ticks 2580->2584 (1.002)
surround   rev/1k 2.66->2.63  flips/1k 0.33->0.35  ticks 7200->7200 (1.000)
firing     rev/1k 0.83->0.79  flips/1k 0.34->0.33  ticks 5600->5600 (1.000)
headon     rev/1k 0.60->0.60  flips/1k 0.38->0.38  ticks 2900->2900 (1.000)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 5600->5600 (1.000)
fog        rev/1k 0.31->0.28  flips/1k 0.03->0.03  ticks 3942->3939 (0.999)
PASS
# 9600001
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1282->1282 (1.000)
choke      rev/1k 0.62->0.66  flips/1k 0.01->0.01  ticks 2771->2772 (1.000)
surround   rev/1k 2.46->2.43  flips/1k 0.35->0.34  ticks 7200->7200 (1.000)
firing     rev/1k 0.61->0.67  flips/1k 0.22->0.21  ticks 5600->5600 (1.000)
headon     rev/1k 0.60->0.57  flips/1k 0.26->0.26  ticks 2900->2898 (0.999)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 5600->5600 (1.000)
fog        rev/1k 0.34->0.24  flips/1k 0.00->0.00  ticks 3389->3391 (1.001)
PASS
# 9600002
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1328->1328 (1.000)
choke      rev/1k 0.61->0.60  flips/1k 0.06->0.07  ticks 2710->2709 (1.000)
surround   rev/1k 1.71->1.81  flips/1k 0.29->0.32  ticks 7200->7200 (1.000)
firing     rev/1k 0.76->0.56  flips/1k 0.28->0.31  ticks 5600->5600 (1.000)
headon     rev/1k 0.60->0.58  flips/1k 0.53->0.49  ticks 2764->2770 (1.002)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 5600->5600 (1.000)
fog        rev/1k 0.37->0.37  flips/1k 0.04->0.04  ticks 3791->3793 (1.001)
FAIL: choke flips/1k 0.06->0.07
# 9600003
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1361->1361 (1.000)
choke      rev/1k 0.58->0.58  flips/1k 0.08->0.08  ticks 2961->2961 (1.000)
surround   rev/1k 4.77->4.68  flips/1k 0.52->0.48  ticks 7200->7200 (1.000)
firing     rev/1k 0.49->0.44  flips/1k 0.11->0.13  ticks 5600->5600 (1.000)
headon     rev/1k 0.73->0.81  flips/1k 0.42->0.44  ticks 2906->2900 (0.998)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 5600->5600 (1.000)
fog        rev/1k 0.44->0.44  flips/1k 0.02->0.02  ticks 4057->4058 (1.000)
PASS
# 9600004
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1258->1258 (1.000)
choke      rev/1k 0.44->0.45  flips/1k 0.03->0.03  ticks 2867->2866 (1.000)
surround   rev/1k 2.15->2.15  flips/1k 0.31->0.30  ticks 7200->7200 (1.000)
firing     rev/1k 0.64->0.65  flips/1k 0.25->0.27  ticks 5600->5600 (1.000)
headon     rev/1k 0.56->0.56  flips/1k 0.38->0.38  ticks 2519->2518 (1.000)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 5600->5600 (1.000)
fog        rev/1k 0.45->0.45  flips/1k 0.08->0.08  ticks 3630->3630 (1.000)
PASS
```

Criterion 4 (`node bars.js <§P-R set> catalog-<set>.sum`): **PASS** on dev and all five validation sets.

**Noise floor.** The unchanged prototype with every start moved by `P.eps` 1 (Amendment 6 (a)'s method), compared the
same way:

```
# eps 1, dev
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 645->645 (1.000)
choke      rev/1k 0.77->0.99  flips/1k 0.06->0.13  ticks 850->857 (1.008)
surround   rev/1k 3.56->3.75  flips/1k 0.57->0.49  ticks 1235->1244 (1.007)
firing     rev/1k 0.37->0.29  flips/1k 0.29->0.22  ticks 700->700 (1.000)
headon     rev/1k 0.20->0.20  flips/1k 0.71->0.70  ticks 494->499 (1.010)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1400->1400 (1.000)
fog        rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 758->758 (1.000)
FAIL: choke rev/1k 0.77->0.99; choke flips/1k 0.06->0.13
# eps 1, workers
choke      rev/1k 0.67->0.61  flips/1k 0.00->0.06  ticks 601->600 (0.998)
headon     rev/1k 0.34->0.15  flips/1k 0.93->0.78  ticks 513->510 (0.994)
p2_patrol  rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1035->1035 (1.000)
FAIL: choke flips/1k 0.00->0.06
# eps 1, 9600002
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1328->1328 (1.000)
choke      rev/1k 0.61->0.57  flips/1k 0.06->0.08  ticks 2710->2695 (0.994)
surround   rev/1k 1.71->1.86  flips/1k 0.29->0.29  ticks 7200->7200 (1.000)
firing     rev/1k 0.76->0.73  flips/1k 0.28->0.35  ticks 5600->5600 (1.000)
headon     rev/1k 0.60->0.71  flips/1k 0.53->0.54  ticks 2764->2731 (0.988)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 5600->5600 (1.000)
fog        rev/1k 0.37->0.44  flips/1k 0.04->0.07  ticks 3791->3785 (0.998)
FAIL: choke flips/1k 0.06->0.08; firing flips/1k 0.28->0.35; fog rev/1k 0.37->0.44; fog flips/1k 0.04->0.07
```

The three rows the `catalog` arm misses (dev choke flips 0.06 → 0.10 and head-on 0.20 → 0.30 / 0.71 → 1.01; worker
choke flips 0 → 0.11, i.e. 2 flips in 18,400 unit-ticks; 9,600,002 choke flips 0.06 → 0.07, one flip) are of the size the
noise run produces on the same sets (dev choke flips 0.13, worker choke 0.06, 9,600,002 choke flips 0.08 and three more
rows). Summed over dev and the five validation sets the arm moves every family by less than 1.2× (below).

### P-3.2 Effect of each limit, summed over dev and the five validation sets (rev/1k, flips/1k, unit-ticks ratio)

```
lat     choke 0.58->0.60, 0.05->0.06, 1.000 | surround 2.91->2.91, 0.38->0.38, 1.000 | firing 0.67->0.62, 0.25->0.25, 1.000 | headon 0.61->0.61, 0.41->0.42, 1.000 | fog 0.38->0.36, 0.03->0.03, 1.000
accel   choke 0.58->0.58, 0.05->0.05, 1.000 | surround 2.91->2.91, 0.38->0.38, 1.000 | firing 0.67->0.67, 0.25->0.25, 1.000 | headon 0.61->0.61, 0.41->0.41, 1.000 | fog 0.38->0.38, 0.03->0.03, 1.000
turn    choke 0.58->0.58, 0.05->0.05, 1.000 | surround 2.91->2.91, 0.38->0.38, 1.000 | firing 0.67->0.67, 0.25->0.25, 1.000 | headon 0.61->0.61, 0.41->0.41, 1.000 | fog 0.38->0.38, 0.03->0.03, 1.000
catalog choke 0.58->0.60, 0.05->0.06, 1.000 | surround 2.91->2.91, 0.38->0.38, 1.000 | firing 0.67->0.62, 0.25->0.25, 1.000 | headon 0.61->0.61, 0.41->0.42, 1.000 | fog 0.38->0.36, 0.03->0.03, 1.000
workers lat     choke{"type":"worker"} ticks 300->300 rev 8->9 flips 0->0 | choke{"type":"worker","n":20,"gapW":1.75} ticks 301->301 rev 4->4 flips 0->0 | headon{"type":"worker","typeB":"worker"} ticks 244->244 rev 1->1 flips 0->0 | headon{"type":"worker","typeB":"worker","cross":true} ticks 269->265 rev 6->5 flips 19->16 | p2_patrol{"type":"worker"} ticks 1035->1035 rev 0->0 flips 0->0
workers accel   choke{"type":"worker"} ticks 300->298 rev 8->4 flips 0->1 | choke{"type":"worker","n":20,"gapW":1.75} ticks 301->325 rev 4->1 flips 0->1 | headon{"type":"worker","typeB":"worker"} ticks 244->256 rev 1->0 flips 0->0 | headon{"type":"worker","typeB":"worker","cross":true} ticks 269->276 rev 6->0 flips 19->21 | p2_patrol{"type":"worker"} ticks 1035->1094 rev 0->0 flips 0->0
workers turn    choke{"type":"worker"} ticks 300->300 rev 8->8 flips 0->0 | choke{"type":"worker","n":20,"gapW":1.75} ticks 301->301 rev 4->4 flips 0->0 | headon{"type":"worker","typeB":"worker"} ticks 244->244 rev 1->1 flips 0->0 | headon{"type":"worker","typeB":"worker","cross":true} ticks 269->269 rev 6->6 flips 19->19 | p2_patrol{"type":"worker"} ticks 1035->1035 rev 0->0 flips 0->0
workers catalog choke{"type":"worker"} ticks 300->298 rev 8->3 flips 0->1 | choke{"type":"worker","n":20,"gapW":1.75} ticks 301->326 rev 4->1 flips 0->1 | headon{"type":"worker","typeB":"worker"} ticks 244->256 rev 1->0 flips 0->0 | headon{"type":"worker","typeB":"worker","cross":true} ticks 269->271 rev 6->4 flips 19->17 | p2_patrol{"type":"worker"} ticks 1035->1094 rev 0->0 flips 0->0
```

- **B-92 (`lat`)** binds for the fast units (runner, lancer: the bound acts above about 61° of turn per tick) and is
  the only limit that changes the runner families; summed over the six sets it moves reversals by at most 8 % in any family (side flips by at most one hundredth per 1,000 unit-ticks)
  (choke rev/1k 0.58 → 0.60, firing 0.67 → 0.62, fog 0.38 → 0.36), completion times unchanged (≤ 0.1 %).
- **Acceleration** changes only the worker scenes (the only type with a finite rate, 0.00784 per tick²): completion
  +2.7–5.7 %, reversals down (choke 0.67 → 0.27, head-on 0.34 → 0), side flips 0 → 3 in the choke.
- **Turn rate** changes nothing measured: only `turn_before_move` types (brute, dummy, hulks) can be gated, and in these
  scenes their step direction never turns faster than 20.16° per tick after the first step.

### P-3.3 Test seed 9,700,004 (run once on `5f3be3f9`; nothing changed afterwards)

`node p3.js held 9700004` and `node run.js sum held 9700004`, without and with `P_OVERRIDE='{"loco":"catalog"}'`:

```
# p3.js cmp (criteria 1-3)
blocked    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 1446->1447 (1.001)
choke      rev/1k 0.76->0.76  flips/1k 0.01->0.01  ticks 2755->2756 (1.000)
surround   rev/1k 3.33->3.35  flips/1k 0.40->0.38  ticks 7200->7200 (1.000)
firing     rev/1k 1.02->0.68  flips/1k 0.27->0.20  ticks 5600->5600 (1.000)
headon     rev/1k 0.77->0.76  flips/1k 0.17->0.18  ticks 2778->2788 (1.004)
unreach    rev/1k 0.00->0.00  flips/1k 0.00->0.00  ticks 5600->5600 (1.000)
fog        rev/1k 0.26->0.30  flips/1k 0.00->0.00  ticks 3757->3758 (1.000)
PASS
# bars.js, catalog against off (criterion 4)
blocked   pass | pushedOut 0; holdMoved 0; rev 0; flips 0.00; detour 1.162 <= 1.20; friendsDisplaced 0 <= 0.05
choke     pass | pushedOut 0; holdMoved 0; incomplete 0; rev/1k 0.76 <= 1.0; worst 4 <= 5; flow min ratio 1.000 >= 0.85; maxOv 0.249 <= 0.45
surround  pass | pushedOut 0; holdMoved 0; incomplete 0 <= 1; rev/1k 3.35 <= 6; att 238/238 >= 0.95; fill 55.8/55.9 <= 1.15; enemyOv 0.01 <= 0.10; maxOv 0.23 <= 0.50
firing    pass | pushedOut 0; holdMoved 0; incomplete 0 <= 2; rev/1k 0.68 <= 1.2
headon    pass | pushedOut 0; holdMoved 0; incomplete 0; rev/1k 0.76 <= 1.2; worst 3 <= 8
unreach   pass | pushedOut 0; holdMoved 0; rev 0; incomplete 0
fog       pass | pushedOut 0; holdMoved 0; incomplete 0; rev/1k 0.3 <= 0.8; worst 3 <= 5
PASS
# sum, loco off
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.162 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.76 revMax=4 flips/1k=0.01 wall/1k=9.1 stuck/1k=1.0 maxOv=0.249 ovBig=11 enemyOv=0 pushedOut=0 holdMoved=0 flow=6.45,18.06,17.24,16.04,9.73,10.91,6.82,9.26 wallBefore=169 wallInside=621
surround  cases=8 incomplete=0 rev/1k=3.33 revMax=20 flips/1k=0.40 wall/1k=0.0 stuck/1k=12.8 maxOv=0.211 ovBig=3 enemyOv=0.01 pushedOut=0 holdMoved=0 fillSecs=6.8,3.9,12,4.7,7.6,4.6,6.5,9.8 att=22/86,30/89,29/117,13/56,49/51,13/110,50/50,32/56
firing    cases=8 incomplete=0 rev/1k=1.02 revMax=39 flips/1k=0.27 wall/1k=0.0 stuck/1k=12.1 maxOv=0.265 ovBig=119 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.77 revMax=3 flips/1k=0.17 wall/1k=0.0 stuck/1k=6.2 maxOv=0.169 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.26 revMax=3 flips/1k=0.00 wall/1k=15.2 stuck/1k=2.0 maxOv=0.16 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT a1b5b4e4 cases=56
# sum, loco catalog
blocked   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.1 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.162 friendsDisplaced=0
choke     cases=8 incomplete=0 rev/1k=0.76 revMax=4 flips/1k=0.01 wall/1k=9.1 stuck/1k=1.1 maxOv=0.249 ovBig=11 enemyOv=0 pushedOut=0 holdMoved=0 flow=6.45,18.06,17.24,16.04,9.73,10.91,6.82,9.26 wallBefore=169 wallInside=621
surround  cases=8 incomplete=0 rev/1k=3.35 revMax=20 flips/1k=0.38 wall/1k=0.0 stuck/1k=12.7 maxOv=0.23 ovBig=3 enemyOv=0.01 pushedOut=0 holdMoved=0 fillSecs=6.8,4.4,12,4.7,7.7,4.6,5.8,9.8 att=22/86,31/89,29/117,13/56,48/51,13/110,50/50,32/56
firing    cases=8 incomplete=0 rev/1k=0.68 revMax=7 flips/1k=0.20 wall/1k=0.0 stuck/1k=9.8 maxOv=0.265 ovBig=119 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=8 incomplete=0 rev/1k=0.76 revMax=3 flips/1k=0.18 wall/1k=0.0 stuck/1k=6.1 maxOv=0.169 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=8 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=8 incomplete=0 rev/1k=0.30 revMax=3 flips/1k=0.00 wall/1k=15.2 stuck/1k=2.0 maxOv=0.16 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT a64dc961 cases=56
```

**Verdict P-3:** criteria 2–6 pass everywhere, and criterion 1 passes on the test seed, on `tricky` and on four of
the five validation sets. Criterion 1 is missed on three low-count rows of the development scenes and one validation
set, which the noise run misses too. As pre-registered, that is a miss, not a pass: plan Amendment 12 (a) records it
and Q0263 asks whether criterion 1 is judged by Amendment 6 (a)'s principle.

## 6. WP-C7: the intent layer against the surround and firing bars (branch `cleanroom-wp9`, plan Amendment 15)

Harness `movement_harness --cleanroom <set> --pipeline cleanroom` (release), sets: development, `tricky`, validation
seeds 20261219 and 9,600,001 … 9,600,004 (never a test seed). One amendment round of S-C1 was spent, on validation
(development passed the first build): the first build missed three surround rows (9,600,002 fill 66.4 > 62.4 and enemy
overlap 0.175 > 0.10; 9,600,003 rev/1k 7.42 > 6; 9,600,004 fill 58.7 > 55.8). An experiment that ran every assignment
round in one tick (build not kept) met the fill and reversal rows (55.7, 58.0, 51.3; rev/1k 5.09), so the staging's
latency was the cause; A15-2 (a finished round's assignment is used at once; staleness is kept until the next build)
and A15-6 (immovable enemies) are the round's changes. The rows below are the final build's.

### 6.1 Bar rows (the harness's `## bars` row per set, verbatim)

| Set | Choke rev/1k · worst · maxOv · flow sum (min case) · wall before/inside | Surround unfinished · rev/1k · att sum · fill sum · enemyOv · maxOv · worst | Firing unfinished · rev/1k · worst | Head-on rev/1k · worst | Fog rev/1k · worst | Blocked detour · friends displaced |
|---|---|---|---|---|---|---|
| dev | 0.77 · 1 · 0.291 · 49.79 (11.31) · 57/448 | 0 · 4.47 · 64 · 10.3 · 0.000 · 0.261 · 15 | 0 · 0.26 · 1 | 0.25 · 2 | 0.00 · 0 | 1.051 · 0.000 |
| 20261219 | 0.53 · 2 · 0.316 · 122.64 (10.05) · 82/1255 | 0 · 3.18 · 293 · 52.5 · 0.009 · 0.253 · 31 | 0 · 0.50 · 4 | 0.72 · 4 | 0.56 · 3 | 1.148 · 0.000 |
| 9600001 | 0.45 · 2 · 0.320 · 104.19 (9.20) · 211/2193 | 0 · 2.44 · 369 · 50.3 · 0.000 · 0.250 · 23 | 0 · 0.64 · 5 | 0.70 · 3 | 0.41 · 4 | 1.085 · 0.000 |
| 9600002 | 0.52 · 2 · 0.287 · 114.25 (7.42) · 124/1471 | 0 · 2.96 · 269 · 49.9 · 0.011 · 0.394 · 21 | 2 · 0.69 · 9 | 0.64 · 3 | 0.37 · 2 | 1.082 · 0.000 |
| 9600003 | 0.70 · 3 · 0.323 · 79.77 (5.80) · 353/2029 | 1 · 5.55 · 268 · 55.3 · 0.075 · 0.281 · 55 | 0 · 0.40 · 5 | 0.74 · 4 | 0.59 · 2 | 1.125 · 0.000 |
| 9600004 | 0.38 · 2 · 0.317 · 104.43 (8.87) · 262/2012 | 0 · 2.60 · 283 · 55.4 · 0.013 · 0.420 · 29 | 0 · 0.49 · 5 | 0.58 · 2 | 0.61 · 4 | 1.031 · 0.000 |

### 6.2 Verdict (bars of Amendment 6 (a); prototype sums of §P-R)

| Row | dev | 20261219 | 9,600,001 | 9,600,002 | 9,600,003 | 9,600,004 |
|---|---|---|---|---|---|---|
| Surround unfinished ≤ 1 | 0 pass | 0 pass | 0 pass | 0 pass | 1 pass | 0 pass |
| Surround rev/1k ≤ 6 | 4.47 pass | 3.18 pass | 2.44 pass | 2.96 pass | 5.55 pass | 2.60 pass |
| Surround attackers ≥ 0.95× prototype | 64 ≥ 55.1 | 293 ≥ 278.4 | 369 ≥ 354.4 | 269 ≥ 262.2 | 268 ≥ 262.2 | 283 ≥ 275.5 |
| Surround fill ≤ 1.15× prototype | 10.3 ≤ 10.7 | 52.5 ≤ 61.6 | 50.3 ≤ 58.5 | 49.9 ≤ 62.4 | 55.3 ≤ 68.0 | 55.4 ≤ 55.8 |
| Surround enemy overlap ≤ 0.10, max overlap ≤ 0.50 | pass | pass | pass | pass | pass | pass |
| Firing unfinished ≤ 2, rev/1k ≤ 1.2 | pass | pass | pass | 2 (the saturated line, B-408, as the prototype) pass | pass | pass |
| All: pushed out 0, holder moved 0 | pass | pass | pass | pass | pass | pass |
| WP-C5 families (blocked, unreachable, choke, head-on, fog) | pass, unchanged | unchanged | unchanged | unchanged | unchanged | unchanged |

Every surround and firing row passes on development and on every validation seed. 9,600,004's fill sum is 0.4 s
inside its bar: the closest row. The WP-C5 families' numbers are identical to §3.1 except development's worst
blocked detour, 1.107 → 1.051 (the prototype's own): its attack case now takes its target from the intent layer.
`pushedOutAll` (every family, the meter's count) is 0 in all 99 cases after A15-9 (the first build counted 1 in each
development surround case: a walker crossing its target's band, which `run.js` does not count).

### 6.3 Adversarial list

Unchanged from §3.3 except `t_chase` (report only, B-410): rev 132 → 139, revMax 12 → 9, still timed out as in the
prototype.

### 6.4 Throughput rows (plan §10; CR-§8's estimate)

`cargo bench -p sim_core --bench throughput -- --scenario <label>`, 300 measured ticks, 3 repeats, 2026-12-21, while a
package gate ran on the same host (load from other work: the unchanged 400-unit row read 35 ticks/s against about 175
on a quiet host, so these are relative figures, not figures of record):

| Row | Units | Ticks/s |
|---|---:|---:|
| 64x64 (shipped pipeline, reference) | 400 | 35 |
| 64x64, Cleanroom | 400 | 55 |
| 64x64, 300 squad units (200 melee against 100), Cleanroom | 300 | 169 |
| 64x64, 6-wide choke (shipped pipeline) | 400 | 25 |
| 64x64, 6-wide choke, Cleanroom | 400 | 37 |

The clean-room pipeline is faster than the shipped one on both 400-unit rows (1.57× and 1.48× in the same runs). The
Q0261 instruction bar and the figures of record are WP-C8's (`perf stat -e instructions:u` on a quiet host).

## 7. B-414 and B-415 against Amendment 17 (c) (branch `cleanroom-wp10`, frozen build `324f0343`)

Every set ran once per arm with the release harness of `324f0343` (`movement_harness` example, `--jobs 4`). The
reference is WP-C6's frozen build `bad96626` (§5). Raw lines: `~/scratch/cleanroom-wp10/r1`.

### 7.1 X-1: `p23`'s `t_mixed` cases (gaps 1.5 and 2.0 on the quarter lattice)

```
# off
t_mixed {"gap":1.4,"big":"hulk50"} ticks=391 timedOut=false rev=15 revMax=4 flips=36
t_mixed {"gap":1.8,"big":"hulk75"} ticks=384 timedOut=false rev=7 revMax=2 flips=43
t_mixed {"gap":1.4,"big":"hulk75"} ticks=452 timedOut=false rev=8 revMax=3 flips=28
t_mixed {"gap":1.8,"big":"brute"} ticks=443 timedOut=false rev=9 revMax=3 flips=31
t_mixed cases=4 incomplete=0 rev/1k=1.67 revMax=4 flips/1k=5.90 wall/1k=45.6 stuck/1k=32.8 maxOv=0.458 ovBig=42 enemyOv=0.000 wallPen=0.024 pushedOut=0 holdMoved=0.0000
# catalog
t_mixed {"gap":1.4,"big":"hulk50"} ticks=517 timedOut=false rev=34 revMax=7 flips=71
t_mixed {"gap":1.8,"big":"hulk75"} ticks=420 timedOut=false rev=8 revMax=3 flips=53
t_mixed {"gap":1.4,"big":"hulk75"} ticks=424 timedOut=false rev=13 revMax=7 flips=21
t_mixed {"gap":1.8,"big":"brute"} ticks=462 timedOut=false rev=11 revMax=3 flips=37
t_mixed cases=4 incomplete=0 rev/1k=2.59 revMax=7 flips/1k=7.13 wall/1k=42.7 stuck/1k=50.5 maxOv=0.472 ovBig=96 enemyOv=0.000 wallPen=0.023 pushedOut=0 holdMoved=0.0000
```

All 14 units arrive in every case of both arms. `bigWentAround` is 0 in all eight, `small` 10/10 and `big` 4/4, and
`wallPen` is 0.022–0.024. **Pass.** Under `bad96626` the exact fits `hulk75` at 1.4 (`--loco off`) and `brute` at
1.8 (catalog) timed out at 1,200 ticks with 2 of 4 bigs through. Reported, not gating: the catalog arm's `hulk50` at
1.4 takes 517 ticks against 456 (rev 18 → 34), its `hulk75` at 1.8 takes 420 against 481, and `t_mixed`'s family
maxOv is 0.472 (catalog) and 0.458 (baseline) against 0.358 before. The bigs now squeeze into the gap one after
another instead of standing.

### 7.2 X-2: no regression against `bad96626`

Outside the surround family (WP-C7's, report only), every case line of `dev` and the five validation sets is byte
for byte WP-C6's, in the baseline, the catalog and the split arm. `tricky` is identical in both arms. In `p23`
only the `t_mixed` lines changed. So no case is newly incomplete, the worst tick ratio is 1.00, and the sums equal
§5.2's:

```
baseline: choke rev/1k 0.530 flips/1k 0.534 | headon 0.660 2.618 | fog 0.512 0.347 | blocked, unreach 0 0
catalog:  choke rev/1k 0.536 flips/1k 0.536 | headon 0.649 2.662 | fog 0.546 0.364 | blocked, unreach 0 0
```

Every Amendment 6 (a) bar holds per set under catalog and under split (the bars script of §5.3; the choke flow per case
is at least 0.919× the prototype under catalog and 0.938× under split). **Pass.**

### 7.3 X-3: W-5 re-judged

`tricky` is unchanged from §5.4, so W-5's one miss stands: `t_xcross {"n":12,"typeB":"brute"}` worst unit 1 → 5
reversals (cap 4), 420 → 437 ticks. The standoff yield does not reach the turn-before-move gate's cause.

### 7.4 Surround (report only) and B-420

Surround moves both ways across the sets: in `dev`, rev/1k 6.65 → 6.23 and the incomplete count is unchanged.
Across the 40 validation surround cases (catalog arm), the worst unit falls in 13, rises in 14 and is unchanged in
13. The outlier is
`surround {"n":44,"m":8,"sp":4.4976,"type":"runner","seed":576920}` (seed 9,600,002, catalog and split), with a
worst unit of 42 → 218. The trace (`zz_diag_surround.rs` in the scratch directory, not committed) shows unit 13
pursuing its attack target in `Move` mode from tick 436 to the limit. Its route direction alternates every tick
between (−0.99, −0.15) and (0.99, −0.12), and it steps ±0.165 a tick. It never waits, so the yield is not involved
directly: the crowd's layout changed, and the unit landed in a pursuit flip that WP-C6's line already shows at a
worst of 42. Recorded as **B-420** (pursuit approach, WP-C7).

### 7.5 X-4: test seed 9,700,200 (run once on `324f0343`, `--test-seed-once 324f0343`; nothing changed afterwards)

```
# W-1 sums over held-9700200
  blocked    rev/1k 0.000->0.000  flips/1k 0.000->0.000  pass
  choke      rev/1k 0.704->0.703  flips/1k 0.807->0.786  pass
  headon     rev/1k 0.618->0.646  flips/1k 1.535->1.570  pass
  unreach    rev/1k 0.000->0.000  flips/1k 0.000->0.000  pass
  fog        rev/1k 0.830->0.855  flips/1k 0.403->0.403  pass
FAILS: none
worst tick ratio 1.02 (headon {"n":21,"cross":true,"cols":5,"type":"runner","typeB":"blade","seed":221375})
bars(catalog): | 9700200 | 0.70 · 3 · 0.272 · 125.32 (6.18) · 263/1698 | 8 · 6.35 · 286 · 140.7 · 0.000 · 0.281 · 49 | 0 · 0.35 · 5 | 0.65 · 4 | 0.86 · 4 | 1.060 · 0.000 |
```

W-1 passes on that set's sums, W-2 passes (no non-surround case incomplete in either arm) and W-3 passes (worst 1.02×).
W-4 passes: choke rev/1k 0.70 ≤ 1.0, worst 3 ≤ 5, maxOv 0.272 ≤ 0.45; head-on rev/1k 0.65, worst 4 (≤ 1.2, ≤ 8); fog
0.86, worst 4; blocked detour 1.060 with no friend displaced. Firing (0 unfinished, 0.35, worst 5) and surround are
reported only. The prototype has no flow reference on test seeds.

### 7.6 On `cleanroom-int`: WP-C7, the B-414 yield and the large-map fix together (information, not a verdict)

The release harness of the merged tree (WP-C5b, WP-C6, WP-C7, Amendments 16 and 17) ran each set once in the
baseline, catalog and split arms: development, `p23`, `tricky` and validation seeds 20261219 and 9,600,001 …
9,600,004. The test seed was not run again (X-4 stands on `324f0343`). Nothing was tuned. Raw lines:
`~/scratch/cleanroom-int/r2/run`.

- **Amendment 6 (a) bars (WP-C5 families) and X-1, X-2:** every set passes in every arm. `p23` is byte for byte §7.1.
  Outside `surround` and `firing`, every case line equals `cleanroom-wp10`'s except development's two `blocked` attack
  cases (WP-C7's own change, §6.2).
- **WP-C7 bars (§6.2):** every validation seed passes in every arm. Development passes with locomotion off. With
  catalog locomotion (and split), development's `surround {"mortal":true}` has an enemy overlap of **0.143 > 0.10**.
  The first `cleanroom-int` round measured 0.000 there, and so did `cleanroom-wp10` without WP-C7. This is a
  combination effect, recorded as **B-417** and not tuned. Surround attacker and fill sums: development 64–65 and
  9.8–10.3; 9,600,004 fill 53.5–54.5 against its bar of 55.8.
- **X-3:** `t_xcross {"n":12,"typeB":"brute"}` is unchanged (worst unit 5 in the catalog arm, 1 with locomotion off),
  so W-5's miss stands. `t_chase` (report only) moves: catalog rev 95 → 165, worst unit 8 → 14.
- **B-420:** `surround {"n":44,"m":8,"sp":4.4976,"type":"runner","seed":576920}` (9,600,002) has a worst unit of
  2 reversals in the catalog and split arms (218 on `cleanroom-wp10`) and 4 with locomotion off. No surround case of any
  set exceeds 48. The pursuit flip does not reproduce with WP-C7's engagement field.
- **256×256 rows (§8):** both pipelines arrive in full. `Cleanroom`: `big_choke` 3,860 ticks, 400/400, rev/1k 0.55,
  worst unit 24, maxOv 0.857 (§8: 3,847, 13, 0.728), and `big_fog` 2,454 ticks, 120/120, as §8. With catalog
  locomotion: 3,862 ticks, 400/400, worst unit 17, maxOv 0.614, and 2,441 ticks, 120/120. `Horizon` is identical to §8.

## 8. WP-C5b-2: the large-map arrival gap (branch `cleanroom-wp7c`, plan Amendment 16)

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

## 9. WP-C6b: air and cliff-crossing movers against Amendment 18 (f) (branch `cleanroom-wp13`, frozen build `5ecee217`)

Plan Amendment 18 (i) records what was built and why. Every run below is of the frozen build, release harness
(`cargo build --release -p sim_core --example movement_harness`), `--pipeline cleanroom`, once per arm (off,
`--loco catalog`, `--loco catalog --tr-split on`); the `movers` report plays each case under `Horizon` with the same
arms too. Raw outputs: `~/scratch/cleanroom-wp13/run/` and `~/scratch/cleanroom-wp13/testseed/`.

### 9.1 M-0: every set but `movers` is byte-identical

dev, p23 and tricky (arms off and catalog), the five validation seeds 20261219, 9,600,001–9,600,004 (arms off,
catalog and split) and `big` are byte-identical to `cleanroom-int`'s round-2 outputs (`ac395f0d`, the previous
integrated build): 25 files compared with `cmp` (`big` under `Horizon` and under the catalog arm included), no
difference. Ground scenes reach no new code.

### 9.2 The `movers` set (arm off; `Cleanroom` / `Horizon`)

| Case | Ticks | Arrived | revMax | maxOv | wallPen | Scene columns (`Cleanroom`) |
|---|---|---|---|---|---|---|
| `m_air_wall` | 274 / 272 | 12/12 / 12/12 | 0 / 1 | 0.000 / 0.040 | 0.000 / 0.000 | pathMax 1.000 |
| `m_air_headon` | 171 / 161 | 24/24 / 24/24 | 0 / 2 | 0.134 / 0.040 | 0.000 / 0.000 | |
| `m_air_over_crowd` | 290 / 267 | 52/52 / 52/52 | 1 / 5 | 0.255 / 0.040 | 0.024 / 0.000 | ground digest `97a2336cbf0833c7` |
| `m_air_over_crowd {"flyers":false}` | 290 / 267 | 40/40 / 40/40 | 1 / 5 | 0.255 / 0.040 | 0.024 / 0.000 | ground digest `97a2336cbf0833c7` |
| `m_air_anchor` | 127 / 132 | (attack-move, anchored) | 0 / 0 | 0.132 / 0.010 | 0.000 / 0.000 | pushedOut 0 |
| `m_strafe` | 500 / 500 (on time) | — | 18 / 19 | 0.172 / 0.040 | 0.000 / 0.000 | fewest passes 16 |
| `m_walk_cliff` | 398 / 368 | 8/8 / 8/8 | 1 / 1 | 0.121 / 0.010 | 0.021 / 0.000 | pathMax 1.000, rampTaken 4/4, bigSteps 0 |
| `m_jump_canyon` | 43 / 77 | 6/6 / 6/6 | 0 / 2 | 0.000 / 0.207 | 0.367 / 0.367 | jumps 7 (`Horizon` 7), badLandings 0 |

Verdict lines of the report: M-1 … M-7 **pass** under every arm (the catalog and split arms change only the ground
units' locomotion; the M-4 digest becomes `f5452d4ed4712a93` with and without the flyers alike). Read with them:

- `Horizon`'s maxOv of 0.040 in every scene is its own contact allowance; `Cleanroom`'s figures are D-ε1's 12 %
  between moving friends (Q0267 default (a)).
- `m_air_over_crowd`'s 290 / 267 ticks are the ground choke's (the same with the flyers removed), the one M-3 ratio
  above 1.06 (1.09).
- `m_jump_canyon`'s wallPen 0.367 under both pipelines is the meter, not the bodies: a jumper in flight crosses the
  cliff edges its step (ground) does not, and the meter counts them as walls; M-6 reads jumps and landings only.

### 9.3 The development run (before the frozen build)

Three findings of the first `movers` run changed the build or the scene before it was frozen (Amendment 18 (i)
items 2 and 6):

- All flyers and walkers aimed at the bare commanded point (the shared route groups leave them out): `m_air_wall`
  path ratio 1.038 (M-1 miss), `m_air_headon` 1.22× `Horizon`'s ticks, `m_walk_cliff` path 1.059 (M-5 miss).
  Shared spot assignment for bodies routing alone fixed all three (1.000, 1.06×, 1.000).
- `m_jump_canyon`'s first leg on row 26 met the plateau's bevelled convex corner; the clean-room jumper stood at the
  face for 900 ticks (5/6 arrived, M-6 miss; `Horizon` walked along the cliff and jumped later). **B-426**; the leg
  moved to row 27.

### 9.4 M-8: test seed 9,700,300, run once

`--test-seed-once 5ecee217` (and `ac395f0d` for the previous build):

- `held(9,700,300)`, arm off: the frozen build's output is byte-identical to `cleanroom-int`'s (M-0).
- `movers` with spawn seed 9,700,300 (`Cleanroom` / `Horizon` ticks): `m_air_wall` 274 / 270, `m_air_headon` 172 /
  163, `m_air_over_crowd` 290 / 267 (both variants), `m_air_anchor` 127 / 147, `m_strafe` 500 / 500, `m_walk_cliff`
  398 / 368, `m_jump_canyon` 43 / 77. M-2: head-on maxOv 0.143, ovBig 0, enemyOv 0, pushedOut 0, holder 0; anchor
  maxOv 0.132, ovBig 0, enemyOv 0, pushedOut 0, holder 0. M-7: pushedOut 0 and no holder moved in every scene. (Every
  other criterion also passed: M-1 path 1.000, M-4 digests equal, M-5 wallPen 0.023, M-6 7 jumps against 7.)

Nothing was changed after this run.

### 9.5 On `cleanroom-int` `31e19210` (merge `e2cf65da`)

After merging `cleanroom-int` (B-417's fix, WP-C7c's members visitor) into `cleanroom-wp13`: dev, tricky and the five
validation seeds (arm off) are byte-identical to `cleanroom-int`'s round-3 outputs (§11's `id-after-*`), and the
`movers` report is byte-identical to the frozen build's (§9.2). The test seed was not run again.

## 10. WP-C7b: every order under `Cleanroom` (branch `cleanroom-wp14`, plan Amendment 19 (i), frozen build `6df8d112`)

The `orders` set (`movement_harness --cleanroom orders`, both pipelines, shipped catalog), frozen build:

```
o_harvest    cleanroom minerals=925 gas=276 unreachable=0
o_harvest    horizon   minerals=915 gas=280 unreachable=0
o_build      both      begun0=54 begun1=191 begun2=311 begun3=501
o_transport  cleanroom loaded1=51 unload1=- unload2=126   (flight: air mover, WP-C6b)
o_transport  horizon   loaded1=51 unload1=323 unload2=126
o_cast       both      cast0=1 spent0=false cast1=2 spent1=false cast2=78 spent2=true cast3=79 spent3=false
o_switch     both      foe_gone=214 entered=291 left=359 refused_dropped=true
o_stun       both      locked_moved_milli=0 order_kept=true arrived=308
o_windup     both      swing_ticks=7 swing_moved_milli=0
o_larva      both      larva=3 alive=3
o_fog        cleanroom ended=73 hunter_at=18892,30435 follower_at=18886,60596
o_fog        horizon   ended=74 hunter_at=18971,30434 follower_at=18965,60597
o_embedded   cleanroom rock=arrived rock_tick=195   (horizon: the unit stays, 201 domain diagnostics)
```

Before the two port fixes of this round: `o_harvest` 135 minerals, 0 gas, 10 `Unreachable` (B-428); `o_switch` never
entered its mode (B-429). Identity, O-9 and the bench are in the plan's A19-i7; raw files in `~/scratch/cleanroom-wp14/`.

### 10.1 On `cleanroom-int` with WP-C6b (merge `6d97261a`)

After merging `cleanroom-wp14` into `cleanroom-int` `28aa465a` (WP-C6b), one run each of the merged release harness:
`orders` meets every verdict, `o_transport` included: its carrier now flies under `Cleanroom` (WP-C6b's air movers),
and its line equals `Horizon`'s (loaded1 51, unload1 323, loaded2 396, unload2 126, unsupported 0). `movers` is
byte-identical to WP-C6b's merged output (§9.5; M-1 … M-7 pass). dev, tricky, p23, `big` and the five validation
seeds are byte-identical to WP-C7b's frozen-build outputs. The golden replays, `golden_replay_cleanroom` included,
did not move. Combining the two work packages changed no result. Raw files: `~/scratch/cleanroom-int/r4/`.

## 11. WP-C7c on the merged tree: the cost fix changes no result (branch `cleanroom-int`, plan Amendment 19 (h))

`cleanroom-wp11` (WP-C7c: `route_with_members`, group positions read only when a field starts) was built from
`plan-cleanroom-c6b`, before B-414, B-415 and B-417. It meets Amendment 19 (h)'s bar on its own tree (128x128 `Cleanroom`
63.8 to 46.2 M instructions per tick, 1.09x `Horizon`; the figures and the hot-spot trace are in (h)); this section only
shows that the merge keeps it behaviour-neutral. `cleanroom-wp12` (6ed42441) was fast-forwarded into `cleanroom-int`,
then `cleanroom-wp11` merged. One semantic conflict: the Follow route query still called
`ws.members.clear()` and the old five-argument `route_to`; it now passes the empty visitor. A query without a group
goal never read the members (`RouteLayer::route` takes `group.members` only when a group goal is set), so the cleared
list was dead.

Identity, harness `movement_harness --cleanroom <set> --pipeline cleanroom --jobs 4` (release, default locomotion arm),
once on the tree before the merge (binary of the wp12 fast-forward) and once on the merged tree; the output files are
compared byte for byte:

| set | lines | result |
|---|---|---|
| dev | 48 | identical |
| tricky | 60 | identical |
| validation 20261219 | 126 | identical |
| validation 9,600,001 | 126 | identical |
| validation 9,600,002 | 128 | identical |
| validation 9,600,003 | 126 | identical |
| validation 9,600,004 | 126 | identical |

The test seed is not run, and no figure of (h) is re-measured here (the instruction counts need a quiet host; they
are measured at the next round that builds a harness for cost, after WP-C6b and WP-C7b, where C-1 is judged again).

## 12. B-417: an immovable enemy is terrain in the pinned pass (branch `cleanroom-wp12`, plan Amendment 21, frozen build `3d4c77bb`)

Sections 9 and 10 are reserved for WP-C6b and WP-C7b (parallel branches); section 11 is WP-C7c's merge check. Reference: `cleanroom-int` round 2
(`ac395f0d`), whose lines are in `~/scratch/cleanroom-int/r2/run`. Each set ran once per arm (release harness, `--jobs 4`).
No test seed was run.

### 12.1 Trace (before the fix)

`surround {"mortal":true}` (development set, `--loco catalog`). The enemy overlap first passes 0.02 at tick 327 and peaks
at 0.143 at tick 331. The pair is always foe 3 (`dummy`, immobile) and runner 89. Runner 89 has been in mode `Wait`
since tick 322: it yields to runner 40, which stands behind it, Move, assigned to row 3 of another target. Its neighbours
at tick 330: foe 3 at 1.212 (sum 1.375), runner 40 at 0.744 (sum 0.75, Move), and two anchored attackers. Runner 89 moves
about 0.03 a tick towards the foe while waiting. This is contact displacement: it has no steering velocity of its own.

### 12.2 Y-1: bars

Amendment 6 (a) bars without surround and firing (`tools/bars.py` of `cleanroom-wp8`), all 18 set/arm pairs pass:

```
## off
dev       choke rev 0.77 worst 1 maxOv 0.291 flow min ratio 0.982 | headon 0.25/2 | fog 0.00/0 | blocked detour 1.051 | pass
20261219  choke rev 0.53 worst 2 maxOv 0.316 flow min ratio 0.946 | headon 0.72/4 | fog 0.56/3 | blocked detour 1.148 | pass
9600001   choke rev 0.45 worst 2 maxOv 0.320 flow min ratio 0.938 | headon 0.70/3 | fog 0.41/4 | blocked detour 1.085 | pass
9600002   choke rev 0.52 worst 2 maxOv 0.287 flow min ratio 0.963 | headon 0.64/3 | fog 0.37/2 | blocked detour 1.082 | pass
9600003   choke rev 0.70 worst 3 maxOv 0.323 flow min ratio 0.919 | headon 0.74/4 | fog 0.59/2 | blocked detour 1.125 | pass
9600004   choke rev 0.38 worst 2 maxOv 0.317 flow min ratio 0.953 | headon 0.58/2 | fog 0.61/4 | blocked detour 1.031 | pass
FAILS: none
## catalog
dev       choke rev 0.77 worst 1 maxOv 0.291 flow min ratio 0.982 | headon 0.20/1 | fog 0.00/0 | blocked detour 1.051 | pass
20261219  choke rev 0.52 worst 2 maxOv 0.316 flow min ratio 0.946 | headon 0.72/4 | fog 0.48/2 | blocked detour 1.148 | pass
9600001   choke rev 0.45 worst 2 maxOv 0.320 flow min ratio 0.938 | headon 0.73/3 | fog 0.54/4 | blocked detour 1.085 | pass
9600002   choke rev 0.58 worst 2 maxOv 0.287 flow min ratio 0.963 | headon 0.60/3 | fog 0.26/2 | blocked detour 1.082 | pass
9600003   choke rev 0.69 worst 3 maxOv 0.323 flow min ratio 0.919 | headon 0.72/3 | fog 0.66/2 | blocked detour 1.125 | pass
9600004   choke rev 0.38 worst 2 maxOv 0.317 flow min ratio 0.953 | headon 0.58/2 | fog 0.75/4 | blocked detour 1.031 | pass
FAILS: none
## split
dev       choke rev 0.77 worst 1 maxOv 0.291 flow min ratio 0.982 | headon 0.20/1 | fog 0.00/0 | blocked detour 1.051 | pass
20261219  choke rev 0.57 worst 2 maxOv 0.316 flow min ratio 0.946 | headon 0.72/4 | fog 0.36/2 | blocked detour 1.148 | pass
9600001   choke rev 0.41 worst 2 maxOv 0.320 flow min ratio 0.938 | headon 0.70/3 | fog 0.54/4 | blocked detour 1.085 | pass
9600002   choke rev 0.53 worst 2 maxOv 0.287 flow min ratio 0.963 | headon 0.59/3 | fog 0.52/2 | blocked detour 1.082 | pass
9600003   choke rev 0.75 worst 3 maxOv 0.323 flow min ratio 0.952 | headon 0.75/3 | fog 0.57/2 | blocked detour 1.125 | pass
9600004   choke rev 0.43 worst 2 maxOv 0.317 flow min ratio 0.953 | headon 0.58/2 | fog 0.62/3 | blocked detour 1.03 | pass
FAILS: none
```

Surround and firing rows (arm, set; surround unfinished · rev/1k · attackers (prototype) · fill sum (prototype) · enemyOv ·
maxOv · worst | firing unfinished · rev/1k · worst):

```
off     dev       sur 0 · 3.97 · 64 (proto 58) · 10.3 (proto 9.3) · 0.000 · 0.252 · 14 | fir 0 · 0.26 · 1 | pass
off     20261219  sur 0 · 2.79 · 288 (proto 293) · 52.8 (proto 53.6) · 0.017 · 0.253 · 25 | fir 0 · 0.50 · 4 | pass
off     9600001   sur 0 · 2.63 · 370 (proto 373) · 50.0 (proto 50.9) · 0.013 · 0.272 · 32 | fir 0 · 0.64 · 5 | pass
off     9600002   sur 0 · 2.56 · 269 (proto 276) · 51.6 (proto 54.3) · 0.000 · 0.288 · 27 | fir 2 · 0.69 · 9 | pass
off     9600003   sur 0 · 5.79 · 268 (proto 276) · 59.1 (proto 59.1) · 0.082 · 0.360 · 42 | fir 0 · 0.40 · 5 | pass
off     9600004   sur 0 · 2.46 · 285 (proto 290) · 55.9 (proto 48.5) · 0.013 · 0.226 · 27 | fir 0 · 0.49 · 5 | FAIL fill
catalog dev       sur 0 · 4.25 · 66 (proto 58) · 9.8 (proto 9.3) · 0.000 · 0.302 · 13 | fir 0 · 0.26 · 1 | pass
catalog 20261219  sur 0 · 2.81 · 283 (proto 293) · 52.2 (proto 53.6) · 0.017 · 0.233 · 25 | fir 0 · 0.56 · 6 | pass
catalog 9600001   sur 0 · 2.59 · 369 (proto 373) · 49.5 (proto 50.9) · 0.013 · 0.272 · 32 | fir 0 · 0.68 · 5 | pass
catalog 9600002   sur 0 · 2.63 · 271 (proto 276) · 52.3 (proto 54.3) · 0.000 · 0.217 · 27 | fir 2 · 0.76 · 10 | pass
catalog 9600003   sur 0 · 5.80 · 270 (proto 276) · 60.1 (proto 59.1) · 0.082 · 0.347 · 42 | fir 0 · 0.42 · 5 | pass
catalog 9600004   sur 0 · 2.36 · 285 (proto 290) · 55.6 (proto 48.5) · 0.013 · 0.226 · 27 | fir 0 · 0.47 · 6 | pass
split   dev       sur 0 · 4.25 · 66 (proto 58) · 9.8 (proto 9.3) · 0.000 · 0.302 · 13 | fir 0 · 0.26 · 1 | pass
split   20261219  sur 0 · 2.81 · 283 (proto 293) · 52.2 (proto 53.6) · 0.017 · 0.233 · 25 | fir 0 · 0.50 · 5 | pass
split   9600001   sur 0 · 2.59 · 369 (proto 373) · 49.5 (proto 50.9) · 0.013 · 0.272 · 32 | fir 0 · 0.69 · 6 | pass
split   9600002   sur 0 · 2.63 · 271 (proto 276) · 52.3 (proto 54.3) · 0.000 · 0.217 · 27 | fir 2 · 0.67 · 21 | pass
split   9600003   sur 0 · 5.80 · 270 (proto 276) · 60.1 (proto 59.1) · 0.082 · 0.347 · 42 | fir 0 · 0.45 · 5 | pass
split   9600004   sur 0 · 2.36 · 285 (proto 290) · 55.6 (proto 48.5) · 0.013 · 0.226 · 27 | fir 0 · 0.45 · 6 | pass
```

The development surround case now passes in every arm (0.143 → 0.000 under catalog and split). **One miss:** 9,600,004
`off`, fill 55.9 s against the cap of 55.8 s (1.15 × 48.5 s). The reference read 54.5 s.

### 12.3 Y-2: no regression

`dev` off, `p23`, `tricky` and `big` (off and catalog) are byte-identical to the reference. On every set, only surround
lines differ. No case finishes later and no case stops finishing. Every case's enemy overlap is equal or lower,
except for one case on 9,600,004 (`{"n":70,"m":4,…,"seed":285927}`, catalog and split, 0.004 → 0.007). That is a miss
of the pre-registered rule. Per-case list: `~/scratch/cleanroom-wp12/y2.txt`.

### 12.4 The two misses traced

Each case was run with the fix on, and again with it switched off by a temporary switch that was never committed.

- **Fill, `{"n":94,"m":6,"sp":5.47,"type":"blade","seed":154243}`, `off` (9.6 → 11.2 s).** Attackers every 25 ticks, without
  the fix → with it: equal up to tick 300; 32/31, 37/36 and 43/42 at ticks 325, 375 and 450; then 43/46, 44/46 and 45/46 at
  ticks 475 to 525, and 46/47 to the end. The fill time runs from first contact to 90 % of the end count. With one more
  attacker at the end, the mark moves from 42 to 43, and 43 is reached at tick 475 instead of 42 at tick 425. Units are not
  filling slower: from tick 475 the fixed build has more attackers at every sample. The case's enemy overlap falls from
  0.032 to 0.005. Without the fix, its maximum is a waiting runner pressed into an immobile foe at tick 307: B-417's
  mechanism again.
- **Overlap, `seed 285927`, catalog (0.004 → 0.007).** The new maximum is runner 45 in mode Move against an immobile foe
  at tick 210. A moving unit already gives way to an immovable enemy alone in every pass, and the new rule does not apply
  to it. The run reached that state by a different path after the fix changed an earlier tick.

### 12.5 Y-3 and checks

`sim_core` lib: 904 pass, 2 ignored. That count includes the new
`contact::a_friend_never_presses_a_still_unit_back_into_an_immovable_enemy`, which by hand computation leaves the unit about 0.11 deep inside the enemy without the fix.
All 18 `cleanroom_*` test files pass, and `golden_replay_tests` 9/9 pass unchanged, so nothing was re-recorded.

### 12.6 big_choke (information, B-425)

`big_choke`'s figures since `cleanroom-int` round 2 are 3,860 ticks, worst 24 and maxOv 0.857; WP-C5b-2 had 3,847, 13 and 0.728.
With the yield (`steer::yields_to`) switched off by a temporary switch, the scene gives exactly 3,847 ticks, rev 617, worst 13,
maxOv 0.728 and 400/400. `big_fog` does not change. So the yield alone causes it. This fix does not touch the scene (no
enemies; byte-identical), and the scene is recorded as B-425.

## 13. B-425 and B-426 (branch `cleanroom-wp15`, plan Amendment 22)

Reference: the release harness built at `cleanroom-int` `28aa465a`. Each set ran once per arm (`--jobs 4`); raw lines in
`~/scratch/cleanroom-wp15/` (`base/`, `after/` round 1, `after2/` round 2, `b426/` Z-6, `seed-*` and `seed2-*` the test
seeds, `trace*/` the temporary traces).

### 13.1 Trace before the fix (B-425)

`big_choke`, arm off, temporary print in `steer::yields_to`: 3,860 ticks, worst 24, maxOv 0.857 (the register's
figures). 3,380 yielding unit-ticks, 75 starts. By the friend's intent against the unit's and whether the unit blocks
the friend's own run: same way, not mutual 2,639; same way, mutual 640; across, not mutual 34; across, mutual 67;
head-on 0. Most of the yielding is a follower behind a friend ahead in the queue.

### 13.2 Round 1 (frozen build `a1612a03`)

| Check | Result |
|---|---|
| Z-1 | **miss**: `big_choke` off 3,862 ticks, worst 30, maxOv 0.889, 400/400 (catalog: worst 16, maxOv 0.850; reference 17 / 0.614) |
| Z-2, Z-3, Z-4 | pass: `dev`, `p23`, `tricky` and the five validation seeds byte-identical to the reference in off, catalog and split |
| Z-5 | pass: `m_jump_canyon` with the row-26 leg 6/6 arrive, 7 jumps (`Horizon` 7), 0 bad landings, 45 ticks; M-1 to M-7 pass in every arm; no other `movers` line moves |
| Z-6 | pass: B-426 alone, arm off: `dev`, `p23`, `tricky`, five validation seeds and `big` byte-identical |
| Z-7 | seed 9,700,500 once: `held` byte-identical (off, catalog); `movers` M-1 to M-7 pass |
| goldens | all pass unchanged |

Trace of the miss (temporary prints of yields, waits and per-unit reversals): yielding falls to 746 unit-ticks with 21
starts. The worst unit, entity 152, begins one yield to entity 106 (dot 0.14, a crossing) at tick 1,112 and waits 78
ticks, its wait renewed by eleven different friends streaming past; 28 of its 30 reversals (ticks 1,123–1,187) fall
inside the wait.

### 13.3 Round 2 (frozen build `5489db34`, reverted)

| Check | Result |
|---|---|
| Z-1 | **miss**: `big_choke` off 3,852 ticks, worst 24, maxOv 0.634; catalog 3,851 / 24 / 0.689 |
| Z-2 | pass: four `t_mixed` cases 14/14, `bigWentAround` 0, `wallPen` ≤ 0.024 (off, catalog) |
| Z-3 | **miss**: `held(9600003)` surround seed 633873 ends with `stillMoving` 7 (cap 2; reference 1) in off, catalog and split; worst 53 (reference 42). Family sums pass, worst tick ratio 1.080 (`dev` surround mortal, off). Bars (`bars.py`, `c7bars.py`) all pass on every set and arm |
| Z-4 | pass: `enemyOv` 0.000 (catalog, split) |
| Z-5 | pass: `movers` byte-identical to round 1 |
| Z-7′ | seed 9,700,501 once: `held` no case newly incomplete, worst ratio 1.00; `movers` M-1 to M-7 pass (off, catalog) |

Round 1 is kept (plan Amendment 22 (g)).

## 14. B-425 cause 2: the yield remembers its friend (branch `cleanroom-wp16`, plan Amendment 23)

Reference: Amendment 22's round-1 lines (`~/scratch/cleanroom-wp15/after/`, harness at `a1612a03`). Frozen build
`63c2d55d`; each set once per arm (`--jobs 4`); raw lines in `~/scratch/cleanroom-wp16/` (`after/`, `seed-*`,
`t1/` and `t2/` the temporary traces, `bars.txt`).

### 14.1 Why round 2 broke `held(9,600,003)` surround seed 633,873 (round-1 tree, arm off)

| `yields_to` true | mutual | not mutual |
|---|---|---|
| after a wait of the unit's own (hold starts) | 107 | 9 |
| continuing such a hold | 220 | 44 |
| a yield begun in the case | 0 | 0 |

Every continuation in the case is a hold of a wait the unit began for its own reason; round 2's standoff test cut the
53 non-mutual ones.

### 14.2 Frozen build

| Check | Result |
|---|---|
| Y′-1 | **miss**: `big_choke` off 3,861 ticks, worst 23, maxOv 0.870, 400/400 (catalog 3,849 / 22 / 0.872) |
| Y′-2 | pass: four `t_mixed` cases 14/14, `bigWentAround` 0, `wallPen` ≤ 0.024 (off, catalog) |
| Y′-3 | pass: only `p23` and two `held(9600002)` surround lines move; worst tick ratio 1.000; family sums and bars as the reference |
| Y′-4 | pass: goldens and pins unchanged with the field unhashed; re-recorded with it |
| Y′-5 | seed 9,700,600 once: `held` and `movers` (off, catalog) byte-identical to the reference |

Trace of Y′-1 (temporary prints): 117 yielding unit-ticks in 55 yields (longest 12, none at the bound, no hold);
the worst unit, entity 4, has 23 reversals over ticks 1,160–3,489 and 12 yield ticks, one reversal within two ticks
of a yield.

### 14.3 On `cleanroom-int` with WP-C7b (round int-5, merges `33945fb7`, `23c52d60`)

After merging `cleanroom-wp16` (with `cleanroom-wp15`) into `cleanroom-int` `0167f854` (WP-C6b + WP-C7b), one run each
of the merged release harness (`--pipeline cleanroom`, locomotion off):

- `movers`: byte-identical to `cleanroom-wp16`'s output (M-1 … M-7 pass, M-6 7 jumps as `Horizon`); against
  round 4 only `m_jump_canyon` moves (B-426's leg on row 26, §13).
- `orders`: byte-identical to round 4, all ten verdicts pass.
- dev, tricky and validation seeds 20261219, 9600001, 9600003, 9600004: byte-identical to round 4 (wp15/wp16 moved
  none of them either).
- p23 and `big`: round 4 plus exactly the two lines each that §13–§14 move (`big_choke` 3,861 / 23 / 0.870, as §14.2).
- `held(9600002)`: one surround line moves as in §14 (flips 94 → 95); the second line §14 moves (rev 40 → 42) does not
  move here: WP-C7b had already changed that case (round 4 differs from WP-C6b's run on that line), and the remembered
  yield does not alter the WP-C7b run. A combination effect, recorded, not tuned.
- Goldens: with `CleanroomMemory::yielding` left out of the hash, all five golden fixtures equal round 4's checkpoint
  for checkpoint, so the hashed field is the only difference; `golden_replay_cleanroom` re-recorded on the merged tip
  (`97cd3c03`), the other four fixtures and the checksum pins come from `cleanroom-wp16` and pass unchanged.

Raw files: `~/scratch/cleanroom-int/r5/`.

## 15. WP-C8a on the merged tree (branch `cleanroom-c8a`, plan Amendment 24 (e), tree `cleanroom-int` `1e6db9b5`)

Raw files: `~/scratch/cleanroom-c8a/` (`bars/`, `cost/`, `ta3.txt`, `tchase.txt`, `tchase-trace-u26-u33.txt`).
Binaries: release `movement_harness` and throughput bench, built from `1e6db9b5` (harness additions of this round
change no printed line: `off` arm byte-identical to int-5's `r5`).

### 15.1 Bar run (item 1): `dev`, `tricky`, `p23`, `movers`, `orders`, the five validation seeds and `big`, arms `off`, `catalog`, `catalog` + split

- `off`: every file byte-identical to int-5's `~/scratch/cleanroom-int/r5/` (dev, tricky, p23, movers, orders, big,
  five draws).
- Amendment 6 (a) rows (choke, head-on, fog, blocked, unreachable): **pass** on every set in every arm (choke flow min
  ratio ≥ 0.919).
- Surround and firing (sums against §P-R):

| Arm | 9,600,003 surround fill sum (bar 67.97) | 9,600,004 surround fill sum (bar 55.78) | other sets |
|---|---|---|---|
| off | 67.8, unfinished 1 (cap 1): pass | **56.2: miss (known, Q0269 (a))** | pass |
| catalog | **68.0: miss (new)** | 55.2 | pass |
| split | **68.0: miss (new)** | 55.2 | pass |

- Adversarial rows against `run.js tricky` (same completions, times ≤ 1.25×, worst ≤ max(2×, 4); `t_chase`,
  `t_overtake_push` report only): `off` pass; `catalog` `t_xcross {"n":12,"typeB":"brute"}` worst 5 (known, W-5 / X-3,
  Q0264 (a)); `split` the same, and **`t_mixed {}` worst unit 7 against the prototype's 0 (cap 4): miss (new; `tricky`
  had not been run in the split arm before this round)**.
- `p23` X-1: all four `t_mixed` cases 14 of 14, `bigWentAround` 0, in all three arms: pass.
- `movers` M-1 … M-7: pass in all three arms (M-6 7 jumps = Horizon).
- Firm rules: holder moved 0 and pushed out 0 in every case of every set and arm except `t_chase` (15 counts, §15.4).
- `big_choke` (B-425, report only): `off` maxOv 0.870, ovBig 11,105, revMax 23; catalog/split 0.872 / 10,649 / 22;
  `Horizon` 0.461 / 4,064 / 23.
- WP-C6's W-criteria (report only here): W-1 `off`→`split` fog flips/1k 0.347 → 0.438 (above 1.2×); W-3 / W-5 as known.

### 15.2 Cost C-1 (item 2): `perf stat -e instructions:u`, (300 − 100) / 200 ticks, every row under both pipelines

Load average about 60–90 (instruction counts unaffected). Rows sharing a label are divided by their count; the 64²
rows are separated with the bench's new `--units` filter. Ticks per second are derived at the benchmark host's
5.8 G instructions/s (A14-7).

| Row | Horizon M/tick | Cleanroom M/tick | ratio | Cleanroom ticks/s | C-1 |
|---|---:|---:|---:|---:|---|
| 64², 0 units | 2.42 | 2.36 | 0.98 | 2455 | met |
| 64², 100 | 11.98 | 9.33 | 0.78 | 622 | met |
| 64², 400 | 110.25 | 54.48 | 0.49 | 106 | met |
| 128², 400 | 42.36 | 47.57 | 1.12 | 122 | met |
| 256², 0 | 38.46 | 37.53 | 0.98 | 155 | met |
| showcase canyon, 400 | 142.29 | 80.75 | 0.57 | 72 | met |
| 64² choke gap 6, 400 | 104.39 | 57.81 | 0.55 | 100 | met |
| 64², 67 casters | 43.59 | 45.01 | 1.03 | 129 | met |
| 64², 12 hangar units | 13.28 | 12.85 | 0.97 | 451 | met |
| **64², 12 spawner units** | 13.14 | **18.88** | **1.44** | 307 | **miss (S-C4)** |
| 64², 12 razed structures | 29.76 | 15.45 | 0.52 | 375 | met |
| 64², 160 squad units | 19.60 | 14.25 | 0.73 | 407 | met |
| 64², 6 creep sources | 90.51 | 41.75 | 0.46 | 139 | met |
| 64², 20 power fields, 30 users | 18.09 | 17.00 | 0.94 | 341 | met |
| 64², 4 larva spawners, 30 eggs | 5.64 | 5.20 | 0.92 | 1115 | met |
| 64², 300 squad units | 10.98 | 13.07 | 1.19 | 444 | met |
| 64², 6-wide choke, 400 | 198.41 | 76.91 | 0.39 | 75 | met |

Hot spot of the spawner row (`perf record -e instructions:u`, Cleanroom): `int_sqrt` 13.7 % + `integer_sqrt` 8.1 %,
`cost_field::step_allowed` inside `portal_graph::tile_dijkstra` 11.0 % + `tile_dijkstra` 7.3 %, i.e. route-field
builds for the spawned timed units; `Horizon`'s top entry is `SimAngle::atan2` 13.6 %. Setup (not per tick): the
256² row's first 100 ticks cost 62.2 G instructions under `Cleanroom` against 4.9 G (about 10 s at 5.8 G/s), report
only.

**Structure spike (A14-7)**, bench `--structure-spike 50 --map-cells <side>` on the 400-unit battle row: a 3×3+
structure of the second player placed in the first army's path at measured tick 50 and destroyed at tick 100;
per-tick wall time on a loaded host (two rows per label), and the extra instructions of the run against the same run
without the structure (per row, both events):

| Map | Pipeline | median tick | tick after placing | tick after destroying | extra instructions |
|---|---|---:|---:|---:|---:|
| 128² | Horizon | 13 ms | 80–90 ms | 46–50 ms | 1.16 G |
| 128² | Cleanroom | 13–17 ms | 71–117 ms | 46–88 ms | 1.82 G |
| 256² | Horizon | 14–17 ms | 54–87 ms | 147–153 ms | 2.27 G |
| 256² | Cleanroom | 14–15 ms | 230–248 ms | 104–157 ms | 4.24 G |

Above 40 ms on maps of shipped size, so the figure is added to Q0261 (A24 (a)).

### 15.3 Deferred tests (item 3)

- `o_transport` compared whole (flight included): all five measures equal `Horizon`'s (`loaded1` 51, `unload1` 323,
  `loaded2` 396, `unload2` 126, `aboard` 0).
- O-5: `o_fog` is played a second time with each target moved to a far fogged corner on the first tick its cell is not
  visible to the pursuers' player; both targets are lost and moved, and the pursuers' per-tick positions are identical
  (`trajectory_kept=true`) under both pipelines.
- O-6: `o_embedded` gains a remembered dead structure: a scout sees a 3×3 structure of the other player, leaves, the
  structure dies unseen (still remembered: `belief_remembered=true`), and a walker placed at its footprint's centre is
  ordered out: `belief=arrived` in 112 ticks, outside the footprint after 29 (Horizon 111 / 29).
- T-A3 (re-registered before the run, A24 (e)): firing stuck/1k 4.95 → **8.39** at look-ahead 1.5 (T-A3a, rises:
  asserted) and → **2.75** at 6 (T-A3b, the prototype's rise is again a fall: recorded, not asserted); pushed out 0 in
  both arms.

### 15.4 `t_chase` (item 4)

The meter now records each pushed-out count with the attacker's own step and the target's step (each replays one
side's move of the tick with the other held still) and whether the attacker was still anchored. All 15 counts (`off`
9: units 26, 33, 40 at ticks 371–413; `catalog` and split 3 each: unit 19 at 348, 360, 372) have the target standing
(own step = final distance 1.23–1.24 against the band 1.10 + 0.12 slack) and the attacker walking (clean-room mode
`Move`). The per-tick trace (`tchase-trace-u26-u33.txt`): unit 33 is anchored in `Attack` with place row 0 during its
cooldown, at tick 371 it is given place 42 in row 2 and walks at 0.165 a tick away from its standing target, and at
tick 374 it is given place 9 in row 0 and walks back. **No count is a push (S-C6 does not fire); none is a target
leaving the band: K-2 is not met. Registered as B-435.**

### 15.5 B-420 (item 5)

On the merged tree the case `surround {"n":44,"m":8,"sp":4.4976,"type":"runner","seed":576920}` (9,600,002) has a
worst unit of 4 reversals with locomotion off and 2 in the catalog and split arms (WP-C6's line: 218). The worst
surround unit over the development and validation sets is 51 in every arm (9,600,003; Amendment 6 (a) reports it, no
bar). B-420 does not reproduce; it closes when `cleanroom-int` lands (WP-C8c writes the row).

### 15.6 Verdicts

- **K-1 not met:** two misses not on the known list, **S-C14**: 9,600,003 surround fill sum 68.0 s in `catalog` and
  split (bar 67.97; `off` 67.8), and `t_mixed {}` worst unit 7 in the split arm (cap 4). Known misses as recorded:
  9,600,004 `off` fill (now 56.2), W-5 / X-3.
- **K-2 not met:** B-435 (§15.4). S-C6 does not fire.
- **K-3 not met:** the 12-spawner row at 1.44× (**S-C4**). Every 400-unit row ≥ 72 ticks/s, every row ≥ 25.
- No switch. WP-C8b and WP-C8c (measurement and rows) may run; WP-C8d waits for the fixes.

## 16. WP-C8a round 2 (branch `cleanroom-c8a2`, plan Amendment 25, frozen build `83f0681d`)

Raw files: `~/scratch/cleanroom-c8a2/` (`proto/` prototype runs, `dbg/` temporary traces, `ident/` the cost change
alone, `bars/` and `costrun/` the repeated WP-C8a run, `t-core.txt`). Debug prints used for the traces are kept as
`debug.patch` there and were never committed.

### 16.1 The two S-C14 misses (Amendment 25 (a), (b))

Prototype, `node run.js sum held 9600003` (Node.js v20.19.2), surround fill seconds per case:

| Run | 8 cases | sum |
|---|---|---:|
| base | 8.3, 6.1, 4.6, 6.0, 8.7, 7.7, 5.7, 10.3 | 57.4 |
| `eps` 1 | 8.0, 6.1, 5.2, 7.5, 8.0, 6.8, 5.5, 9.2 | 56.3 |
| `eps` 2 | 8.0, 6.2, 4.5, 8.1, 8.7, 7.3, 5.6, 10.1 | 58.5 |
| `eps` 3 | 7.3, 6.2, 4.6, 6.4, 8.2, 5.8, 5.5, 10.6 | 54.6 |
| `loco catalog` | 8.3, 6.1, 4.7, 6.0, 8.7, 7.7, 5.4, 10.3 | 57.2 |
| Rust, `catalog` (WP-C8a) | 7.8, 6.9, 4.2, **16.5**, 9.1, 6.4, 5.5, 11.6 | 68.0 |

The fourth case is `{"n":110,"m":3,"type":"blade","seed":633873}`. Rust, arm `off`, anchored attackers first reaching
20 / 21 / 22 / 23 / 24 / 25 / 26 / 27 at ticks 287 / 328 / 330 / 342 / 434 / 585 / 609 / 866 (first contact 170).
Prototype peak 25 (threshold 23, Rust at 6.9 s); Rust peak 27 (threshold 25, 16.5 s). In the case: 0 ticks with a
leash abandonment, 3 swing holds of a walking unit.

`t_mixed {}` split arm: the Rust line equals `p23` `t_mixed {"gap":1.4,"big":"hulk75"}` in `catalog` (ticks 424,
revMax 7, `bigWentAround` 0). Its reversals: units 10–13 (the brutes) at ticks 126–159, x 26.5–29.0, y 18.0–21.0,
mode `Move`. Prototype, split arm, 30 `eps` runs: revMax 0 (9 runs) or 1 (21), `bigWentAround` 4 in each; the
prototype on `{"gap":1.4,"big":"hulk75"}`: revMax 0 (`off`) and 1 (`catalog`), `bigWentAround` 4.

### 16.2 B-435 (Amendment 25 (c))

`tricky`, arm `off`, tree `e762ebf7` with temporary prints: unit 26 anchors on target 1 at tick 379 with
`abandoned_target = 1`; from tick 380 the acquisition engages target 3 every tick (`held = None`: the abandoned target
has no scan rank) and the field's place writes target 1 back (`retarget 1`). 219 acquisition ticks of anchored units
have `held = None`, all with `abandoned_target` set. After A25-3, `t_chase`'s pushed-out count is 0 in every arm:

| Arm | pushed out (WP-C8a → now) | rev | revMax | flips | attackingAvgLast10s |
|---|---|---:|---:|---:|---:|
| off | 9 → **0** | 128 → 157 | 17 → 12 | 178 → 276 | 20 → 19.2 |
| catalog | 3 → **0** | 191 → 149 | 14 → 12 | 219 → 229 | 17.7 → 19.2 |
| split | 3 → **0** | 191 → 149 | 14 → 12 | 219 → 229 | 17.7 → 19.2 |

Both new assertions (`t_chase_counts_no_push` at 0, `a_melee_chaser_never_takes_back_the_target_its_leash_abandoned`)
fail without the rule (9 counts; entity 41 takes back entity 3 at tick 324) and pass with it.

### 16.3 Cost (Amendment 25 (d)) and identity

- **Identity (R-3).** The cost change alone (`733a5406`): `dev`, `p23`, `tricky`, `movers`, `big` and the five
  validation seeds in `off`, `catalog` and split are byte-identical to WP-C8a's files; `orders` (all arms) equal
  WP-C8a's `orders-new.txt`, the same harness revision (the bar run's `orders` files predate its O-5/O-6 fields).
  The frozen build passes all 27 golden replay tests and 9 checksum-state tests unchanged.
- **C-1 on the frozen build** (`perf stat -e instructions:u`, (300 − 100) / 200 ticks, M per tick; load average
  ≈ 100, instruction counts unaffected):

| Row | Horizon | Cleanroom | ratio | Cleanroom ticks/s |
|---|---:|---:|---:|---:|
| 64², 0 units | 2.42 | 2.36 | 0.98 | 2455 |
| 64², 100 | 11.98 | 9.32 | 0.78 | 622 |
| 64², 400 | 110.28 | 54.39 | 0.49 | 107 |
| 128², 400 | 42.37 | 47.49 | 1.12 | 122 |
| 256², 0 | 38.46 | 37.53 | 0.98 | 155 |
| showcase canyon, 400 | 142.29 | 80.58 | 0.57 | 72 |
| 64² choke gap 6, 400 | 104.39 | 57.61 | 0.55 | 101 |
| 64², 67 casters | 43.61 | 44.98 | 1.03 | 129 |
| 64², 12 hangar units | 13.29 | 12.85 | 0.97 | 451 |
| **64², 12 spawner units** | 13.14 | **13.59** | **1.03** (was 1.44) | 427 |
| 64², 12 razed structures | 29.79 | 14.15 | 0.47 | 410 |
| 64², 160 squad units | 19.60 | 11.74 | 0.60 | 494 |
| 64², 6 creep sources | 90.54 | 41.71 | 0.46 | 139 |
| 64², 20 power fields, 30 users | 18.10 | 17.00 | 0.94 | 341 |
| 64², 4 larva spawners, 30 eggs | 5.64 | 5.20 | 0.92 | 1115 |
| 64², 300 squad units | 10.99 | 11.17 | 1.02 (was 1.19) | 519 |
| 64², 6-wide choke, 400 | 198.46 | 76.77 | 0.39 | 76 |

The structure spike (A14-7) is unchanged: extra instructions of both events 3.64 G (128²) and 8.47 G (256²) under
`Cleanroom`, 2.31 G and 4.53 G under `Horizon`.

### 16.4 The repeated WP-C8a run (Amendment 25 (e))

Every file of `bars.sh` equals WP-C8a's except `tricky` (the `t_chase` line and its family summary, §16.2) and
`orders` (harness revision, §16.3). So every Amendment 6 (a) row, surround and firing row, `p23` X-1 and `movers`
M-1 … M-7 reads exactly as §15.1; the adversarial check gives W-5 / X-3 (`catalog`, split) and `t_mixed {}` (split).

| Criterion | Result |
|---|---|
| R-1 / K-2 | **met**: pushed out 0 and holder moved 0 in every case of every set and arm |
| R-2 | **met**: only `t_chase` (a scene with leash abandonments) moves |
| R-3 / K-3 | **met**: identity proven; worst row 1.12×; 400-unit rows ≥ 72 ticks/s; every row ≥ 25 |
| K-1 | **met under Q0275 (a)**: the misses are W-3, W-5 / X-3 (Q0264 (a)), 9,600,004 `off` fill (Q0269 (a)), 9,600,003 surround fill in `catalog` and split and `t_mixed {}` split (Q0275 (a)) |

## 17. WP-C8b tooling and the restatement runs (branch `cleanroom-c8b`, plan Amendment 24 (f), from `cleanroom-c8a` `e762ebf7`)

Raw files: `~/scratch/cleanroom-c8b/` (`RUN.sh`, `run-<sha>/`, `golden-fd.txt`, `smoke/`). Every figure below that
depends on `Cleanroom` behaviour is **provisional**: Amendment 25 (`cleanroom-c8a2`) changes that behaviour, and the
runs are repeated on its tree (`SRC=<tree> RUN.sh`, see Amendment 24 (f)).

### 17.1 Tools (test-support only)

- `sim_fixtures::trace::first_difference`: two plays of one script in lockstep (`Lockstep`: `BattleRun`, and the
  golden fixture script `ScriptPlay` of `golden_replay_tests.rs`). It records both checksums after every tick, the
  first tick whose checksums differ, and the **first visible difference**: the first tick on which some entity's
  life, position, velocity, front order or target differs, with every such entity in both plays.
- `matchup_trace --battle <b> --first-difference <arm H catalog>`: per seed `seed_<n>_first_difference.md` and
  `seed_<n>_checksums.csv`.
- `matchup_trace --all-battles --compare <arm H matrix.csv>` also writes `restate.csv` and `restate.md`
  (`trace::restate`): each battle whose claim breaks on a seed of record in the played arm, classed F3 (time-out
  where H finished), F2 (winner flip), F1 (same winners, figures out of range) or `mended`, with the restated ranges
  from the seeds of record and each arm's winner share over all seeds.
- `route_trace` also writes `story.md` and `deaths.csv` (`trace::story`): first damage tick, and every death as army
  unit, worker (harvesting capability) or structure (immobile), by owner and tick.

### 17.2 Golden fixtures, Horizon against Cleanroom (provisional; tree `ea909f71`)

`golden_fixtures_first_difference_horizon_against_cleanroom` (release, `--nocapture`). The checksums of every fixture
part on **tick 1** under any pair of pipelines, because `CleanroomMemory` is hashed from the first tick; the first
visible difference is the tick B-6 step 2 asks for.

| Fixture | Checksums differ | First visible difference | Entities there | Note for the reader's sentence |
|---|---|---|---|---|
| `golden_replay` | 1 (1,000 of 1,000 ticks) | **1** | 2 (33, 34) | two idle overlapping spawns of player 1 separate differently: contact layer |
| `golden_replay_orders` | 1 (599 of 600) | **11** | 1 (7) | sub-raw step difference of a `Move` walker (route/steer rounding) |
| `golden_replay_coven` | 1 (600 of 600) | **1** | 10 | idle spawned rows separate differently: contact layer |
| `golden_replay_swarm` | 1 (1,000 of 1,000) | **6** | 1 (16) | the Queen analogue walking to its cast point (steer) |
| `golden_replay_cleanroom` | 1 (1,000 of 1,000) | **6** | 15 | the attack-moving squad's first steps (steer/route) |

Each traced play under the fixture's own pipeline reproduces its recorded checkpoints, so the traced plays are the
golden plays. WP-C8d repeats the test on its tree and writes the sentence per fixture.

### 17.3 Matrix, showcase and census (queued `ss-run-cleanroom-c8b`)

Queued, not yet read: see `~/scratch/cleanroom-c8b/STATE.md`. Stages: arms H and C (copies of `catalog/`, `maps/`,
`scenarios/` differing only in the pipeline line, checked by `diff`), matrix H, matrix C with restate, traces of every
F2/F3 battle (seeds of record + 16, reversals, first difference), the showcase on the default seed and seeds 1–8 in
both arms with `story.md` tables, the census dry run (flip in a scratch commit, `cargo test --workspace
--no-fail-fast` under the gate lock, then each failing binary without the flip as the baseline).

## C8c. WP-C8c: the 27 superseded rows under arm C (branch `cleanroom-c8c`, plan Amendment 24 (C8c), tree `cleanroom-c8a` `e762ebf7`)

Rows marked "planned: cleanroom movement" in `DESIGN.md` §4. Each is measured on its own reproduction under arm C
(`Cleanroom`), with the recorded `Horizon` figure kept beside it. Raw outputs: `~/scratch/cleanroom-c8c/`. The tree
is WP-C8a's merged tree, which Amendment 25 will change. Results that depend on `Cleanroom`'s local movement are
therefore **provisional** until they are re-run on Amendment 25's tree (`RUN.sh <tree>`, below). The route rows read
layer 1 only, which Amendment 25's named work (B-435, the S-C14 traces, the spawner row's cost) does not touch; a
re-run of `cleanroom_route_rows_tests` confirms them.

### C8c.1 The nine navmesh route rows (B-141, B-146, B-149, B-154, B-255, B-258, B-259, B-267, B-397)

**Instrument** (`crates/sim_core/tests/cleanroom_route_rows_tests.rs`, release). A point is driven only by
`RouteLayer` answers, as layer 1 drives a `Cleanroom` unit. It moves one eighth of a unit per tick along the answer's
direction, with an unlimited budget and a layer per radius. Its walked length is compared with the exact shortest
route of the disc (`sim_map/tests/support/oracle.rs`, at `r − 10⁻⁵`) on the believed map. The requests are the rows'
own:

- the partial-knowledge layout corpus (`sim_map/tests/support/layouts.rs`), layouts 0–39, whole squares and whole
  5.0.14 contours;
- knowledge: the layout's known structures, or every structure known;
- a request counts when the disc fits at both ends under the layout's knowledge (`segment_is_passable`, as
  `partial_knowledge_routes_agree_with_the_oracle` counts).

A belief holds whole structures (`BeliefPassability`), so the corpus's per-cell kinds have no `Cleanroom`
counterpart. The oracle reads structures as full cells, so ratios are compared on squares only.

| Corpus | Fitting | Reached | Snapped / lost | ≤ 1.01 of oracle | ≤ 1.05 | Worst | Mean |
|---|---:|---:|---:|---:|---:|---:|---:|
| squares, partial knowledge | 489 | 489 | 0 / 0 | **467** (95.5 %) | 486 | 1.0765 (38 q 12) | 1.0022 |
| squares, all known | 461 | 461 | 0 / 0 | **431** (93.5 %) | 458 | 1.0765 (38 q 12) | 1.0025 |
| contours, partial knowledge | 489 | 489 | 0 / 0 | — | — | — | — |
| contours, all known | 461 | 461 | 0 / 0 | — | — | — | — |

- **Clearance.** The deepest walked point is 0.0646 inside the disc's clearance from a believed wall. This is
  within the route's own slack: the class tolerance `CLEARANCE_TOLERANCE` (3/64) plus the sphere trace's
  `TRACE_TOLERANCE` (2/64), 0.078. Layer 5's clamp holds the body at its radius. The test asserts the slack.
- **The worst case**, layout 38 q 12 (r 0.875, (43.5, 43.5) → (7.5, 28.5)): oracle 42.60, navmesh 42.68, walk 45.86.
  The walk follows the field about 5 units into the open (y ≈ 24), where the oracle and the navmesh hug the obstacle
  row (y ≈ 29). The cause is the corridor field's wall-proximity cost (CR-§3.1) and the bounded chain
  (`CHAIN_CELLS` 28, 7 world units). Every route above 1.01 is of this kind: there is no channel choice to get
  wrong, and the all-known figures are the same.
- **Constructed layout** of `free_vertices_beside_a_wall_stay_points`: eight symmetries, radii 3/8, 5/8 and 1, and
  every start, 504 in all. The belief holds no unknown structure, so no free vertex exists. **Radius 1: 168 of 168
  walk the exact-fit passage, at most 1.0042 times the navmesh's route on the same map. Radii 3/8 and 5/8: 168 of 168
  each refused** (the goal is snapped). That is **B-439** (C8c.2).

| Row | Defect as recorded | Arm C | Verdict |
|---|---|---|---|
| B-141 | funnel falls back between fitting endpoints (class E zero-room pinch, class M) | no funnel; 1,900 of 1,900 fitting requests reached; whole-cell exact pinches pass | **closes** for the default |
| B-146 | free vertices rounded under partial knowledge | no free vertex in a belief; partial is as close to the oracle as all-known | **closes** |
| B-149 | TA* settles on a channel round an unknown footprint (worst 1.134; fixed to 1.0193) | no TA*; 467 / 489 ≤ 1.01, worst 1.0765, from the field's wall cost | **restated** (bar ≤ 1.01 not met) |
| B-154 | the visit cap discards a better channel | no cap; 431 / 461 ≤ 1.01 all known, same cause as B-149 | **restated** |
| B-255 | a phantom corner from a free vertex beside a wall point | no free vertex; constructed layout r 1 ≤ 1.0042 | **closes** (odd-quarter exact fits: B-439) |
| B-258 | the clamp takes a far exit | no clamp; the three cases are in the 504 | **closes** (B-439 as above) |
| B-259 | a one-triangle straight leg without the predicate | every straight leg is sphere-traced; deepest aim within the 0.078 slack | **closes** |
| B-267 | later legs refused by the route check | no legs, no route check; corpus all reached | **closes** |
| B-397 | an exact gate split by a free vertex (+1.56 %) | the row's case (r 1) ≤ 1.0042; r 3/8, 5/8 refused (B-439) | **closes** |

"Closes" means "closes for the default pipeline at the switch (WP-C8d); holds for `Horizon` until WP-C10", as
Amendment 24 (c) words it. The rows are written that way in `DESIGN.md`.

### C8c.2 B-439 (new): odd-quarter exact fits are refused

The wall distance is stored on the quarter-cell lattice (A8-2). An axis-aligned gap `q` quarter cells wide stores at
best `16·⌊q/2⌋`/64 at its midline points, and a class is passable from `64r − 3`. For every shipped terrain radius
whose diameter is not a multiple of half a cell (0.3125, 0.375, 0.5625, 0.625, 0.875), the narrowest quarter-cell gap
that admits the disc (0.75, 0.75, 1.25, 1.25, 1.75) is therefore closed: 16 < 17 and 16 < 21; 32 < 33 and 32 < 37;
48 < 53. This contradicts "exact fits pass" (Amendment 17 (b), every pipeline). Only structure contours, with their
quarter-cell faces, make such gaps. Pinned by `B439_EIGHTHS`. Proposed in Q0277 (a): fix it before the switch. That is
the orchestrator's call, with Amendment 25 or a WP-C8e.

### C8c.3 B-420

Closed on WP-C8a's run of the merged tree (§15.5): the case's worst unit has 4 / 2 / 2 reversals, against 218
recorded. The row leaves the open list now; its code lands with `cleanroom-int` (L-1).

### C8c.4 B-400 (the frozen leashed chase)

`crates/sim_core/tests/cleanroom_frozen_chase_tests.rs` plays the first 200 idle `enemy-press` development scenes.
A frozen chase is a unit that, for at least 55 consecutive ticks:

- has an acquired `AttackTarget` at the front of its queue;
- does not fire;
- has its target, or itself, beyond the 21-unit leash from where the chase began;
- does not move.

The control is `Horizon`. A unit packed in the ring round its target is excluded: it must stand more than 3 units from the target. In the first meter, without that condition, `Cleanroom`'s 24 standing chases in 8 scenes were all such attackers (traced scene 114: 0.8–3.0 from the target, touching friends).

| Pipeline | Idle scenes | Frozen chases | Scenes | Longest |
|---|---:|---:|---:|---:|
| `Horizon` | 200 | 218 | 69 | 585 ticks |
| `Cleanroom` | 200 | **3** | **3** (127, 338, 481) | 375 ticks |

The meter has no open-ring condition, so under `Horizon` it reads 218 where the row's classifier read 21 in 9 scenes. It does not isolate the row's mechanism, and **B-400 is not decided here**. `Cleanroom` has no counterpart of that mechanism: a `Horizon` stand returns before the step stage that holds the leash give-up. Under `Cleanroom` the leash is checked in the order tick, before any step (`end_leashed_chase`), and measures the unit's own distance from where the chase began. The reading round traces the three `Cleanroom` scenes. Each is a chaser either boxed short of an enemy, which is the 5.0.14 behaviour, or standing with an open way, which is B-400. The row is written from that trace (provisional).

### C8c.5 The local-movement rows: the queued run (provisional)

`~/scratch/cleanroom-c8c/RUN.sh` builds the tree's release examples and makes arms H and C. Their catalogs differ
only in `pipeline`. It then plays each row's reproduction:

| Row | Reproduction (both arms / pipelines) | Read from `run/` |
|---|---|---|
| B-103 | showcase nine seeds; matrix seeds of record | reversals: `showcase-*/s-*/summary.md`, `matrix-*/matrix.csv` (`reversals`, `proposal_reversals`, `contact_reversals`; record rows only) |
| B-144 | the same | R-E class: `showcase-*/s-*/reversals.csv` last column, `matrix-*/reversal_classes.csv` |
| B-189 | harness `gap`, `cross`, `corner` 1–1,000 | `giveups`, `done` per family (`aggregate.txt`, CSVs) |
| B-193 | matrix 20 runs; harness `enemy-press`, `surround-moving`, `wedge` | `blue_shove_e` + `red_shove_e` (matrix), `shove_e` per scene (harness); battle 28 seed 1 |
| B-241 | showcase nine seeds, clearance meter on | `clearance_summary.md` (M-1 touching, M-3, M-4, M-5b held cutting legs), rhino beetle 13 at ramp W |
| B-272 | harness `corner` (`w=3; r=1` scenes) and named 7,010,061, 7,013,232 | `giveups` |
| B-275 | harness `gap` `w=1; mixed=0` scenes; named 7,071,755 | `fo_move_max` / `fo_rest_max` > 0.15 |
| B-294 | showcase nine seeds | pursuers' detours behind their own line: `units.csv` and `reversals.csv`, the skirmish |
| B-300 | showcase nine seeds | wall reversals while rounding a corner (`clearance_episodes.csv`) |
| B-310 | harness `arc`, `deep-queue`, `enemy-press` | `stuck_with_room`, `done`, answers; `fo_move_max` (`enemy-press`) |
| B-311 | harness `enemy-press` | scenes with `fo_move_max` > 0.3; seed 907 |
| B-312 | showcase (the skirmish) | P0 #7 rocking and `NoProgress` give-up (`units.csv`) |
| B-313 | battle 26, 24 seeds (`b26-*`) | engaged share (`*_engaged_ticks` over live unit-ticks) |
| B-318 | harness `corridor` 314 and 96 | `stuck_with_room`, `giveups` |
| B-328 | harness `enemy-press` 560 | `fo_move_max` |
| B-359 | harness `deep-queue` 601 | `done`, `stuck_with_room` |
| B-377 | harness `cross`, `gap` | give-ups: `Cleanroom` has no best-distance stall count (it never calls `check_progress`) |
| B-400 | `b400.log` (C8c.4) | frozen chases per pipeline |

The reading round fills C8c.6 from these outputs and rewrites the 18 rows' "planned" clauses as C8c.1 did. Each row
**closes** when arm C meets the row's statement of 5.0.14 behaviour, and is **restated** with arm C's figures
otherwise. Each verdict is marked provisional until Amendment 25's tree is re-run.
