# Evidence: clean-room movement — the harness port of WP-C0 (2026-12-20)

Plan [`2026-12-20-cleanroom-movement`](../plans/2026-12-20-cleanroom-movement.md) WP-C0 ports the prototype's
scenario builders, unit types, generator and metrics (`tools/prototypes/movement/`) into
`sim_fixtures::harness::cleanroom` and `harness::metrics::cleanroom`. This file records every coordinate rounding
the port makes (§1), how each CR-§9 metric is read from world state (§1.2), and one information-only run of every
ported scene under `Horizon` next to the prototype's numbers (§2). Development set, the adversarial list and
validation seed 20261219 only; no test-tier seed (9,700,001+) and no forbidden held-out set was run.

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
