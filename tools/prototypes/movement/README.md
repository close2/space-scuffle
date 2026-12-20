# Ground-movement prototype (Node.js)

A floating-point script prototype of the five-layer ground-movement design in
[`docs/research/movement-cleanroom/DESIGN.md`](../../../docs/research/movement-cleanroom/DESIGN.md): route fields on
a belief grid, intent (group spots, the melee engagement field), interval steering with side commitment,
state-based contact, terrain clamp. Every number marked *measured* in that design was produced here. It was
written by a clean-room design agent that was not shown the Rust implementation (owner, Q0260).

**It is not authoritative.** It uses floating point (state snapped to a 1/4096 lattice each tick, ties broken by
unit id or cell index, so repeat runs are bit-identical on one machine), runs a whole-map Dijkstra per goal, and
models no catalog. The simulation is the Rust code in `crates/sim_core`; plan
[`docs/plans/2026-12-20-cleanroom-movement.md`](../../../docs/plans/2026-12-20-cleanroom-movement.md) ports this
design to it and uses the numbers below as its bars. Charter §6 and
[`docs/guides/prototyping.md`](../../../docs/guides/prototyping.md) say when a prototype comes first.

## Files

| File | Contents |
|---|---|
| `sim.js` | The model: grid, fields, intent, steering, contact, clamp; tunables in `P` |
| `scenarios.js` | Scenario builders (`S`), the seeded scenario generator, the development set |
| `run.js` | Command line: scenario sets, summaries, adversarial list, ablations, operation counts |
| `ABLATIONS.md` | The ablation table of every tunable (P-0, 2026-12-20) and the tunables deleted; P-1 rows |
| `coarse.js` | P-1 coarse route level: arm (a) Delaunay channel (`mesh`), arm (b) 16×16-cell tile portal graph (`tile`), control `fullGroup`; corridor-limited fields from a per-tick cell budget |
| `bigmap.js` | P-1 large map: `assets/maps/showcase_canyon.scmap.ron` scaled 4× (256×256 units) and the scenes `big_choke`, `big_fog`, `big_multi` |
| `p1.js` | P-1 driver: per-case runs, the §9.4 check against the `full` reference, large-map runs, report table |
| `p1c.js` | P-1c driver: component labels from the tile graph checked against the whole-map flood (partition, cost) |
| `bars.js` | Plan Amendment 6 (a)'s bars for one seed set: `node bars.js <reference sum> <arm sum>` |
| `p3.js` | P-3 driver: per-case JSON lines of a set, and `cmp` for Amendment 12's criteria 1–3 |
| `mergecheck.js` | P-2 step 0: the arc merge variants against the Rust sweep on random arc sets |
| `render.js` | PNG snapshots of a scenario (Node built-ins `fs` and `zlib` only) |
| `viewer.html` | Browser viewer for any scenario |

No package installs: only Node.js built-ins. Used with **Node.js v20.19.2**.

## Running

From this directory:

```
node run.js sum dev          # development set, one line per scenario family (about 20 s)
node run.js sum held 12345   # 56 random cases from a seed
node run.js tricky           # adversarial situations
node run.js one t_xcross '{"n":40,"cols":5}'   # a single scenario with parameters
node run.js ablate           # ablation table: 43 variants, each on dev + held(777, 3) (about 20 minutes of CPU)
node run.js ablate look6,noSteering   # chosen variants only (add `baseline` to print it); each prints a FINGERPRINT
node run.js perf             # operation counts at 400 units
node render.js surround '{}' 300,600 /tmp/shot 18   # PNG snapshots
```

Open `viewer.html` in a browser to watch any scenario (blue = moving, red = attacking, yellow = waiting, white =
Hold Position, purple = enemy).

## Baseline (2026-12-20, P-2 step 0: exact arc merge; `node run.js sum dev`, Node.js v20.19.2)

```
blocked   cases=5 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.051 friendsDisplaced=0
choke     cases=3 incomplete=0 rev/1k=0.77 revMax=1 flips/1k=0.06 wall/1k=10.6 stuck/1k=0.4 maxOv=0.338 ovBig=14 enemyOv=0 pushedOut=0 holdMoved=0 flow=18.4,11.31,20.42 wallBefore=29 wallInside=300
surround  cases=2 incomplete=0 rev/1k=3.56 revMax=11 flips/1k=0.57 wall/1k=0.0 stuck/1k=6.2 maxOv=0.2 ovBig=1 enemyOv=0 pushedOut=0 holdMoved=0 fillSecs=5.3,4 att=58/100,0/100
firing    cases=1 incomplete=0 rev/1k=0.37 revMax=5 flips/1k=0.29 wall/1k=0.0 stuck/1k=5.9 maxOv=0.162 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=2 incomplete=0 rev/1k=0.20 revMax=1 flips/1k=0.71 wall/1k=0.0 stuck/1k=3.7 maxOv=0.168 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=13.9 stuck/1k=0.3 maxOv=0.126 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
FINGERPRINT 89455bd cases=17
```

P-2's step 0 (plan Amendment 11 (a)) replaced the fixpoint arc merge by the Rust sweep (`arcs::merge_connected_to_zero`):
every arc of the union adds its flags, nested ones included. Before it the fingerprint was `af45a318`; the validation
sets after it are in the evidence file §P-2.0. The adversarial list (`node run.js tricky`, now with the three parameter
variants the design cites; unchanged by step 0) and the five validation sets before step 0 are recorded verbatim in
`docs/evidence/2026-12-20-cleanroom-movement.md` §P-R; they are the
reference column of plan Amendment 6 (a). This tree is the design author's of 2026-12-20
(`docs/research/movement-cleanroom/REPLY-TO-SPACE-SCUFFLE.md`): one route field per group goal (`groupField`), the
exact arc merge, `mfFeas`, named `mergeTol` / `arcWiden`, the metrics `friendsDisplaced` and `wallBefore` /
`wallInside`, and no reservation path (`slots`, `mfield`, `closeUp`, `queueGap` deleted). It reproduces the author's
own `sum dev` and `tricky` output bit for bit with our P-1 files merged in (before step 0). The earlier baseline (P-0, per-spot
fields) is in git history. Environment variable `P_OVERRIDE='{"gapFill":false}'` overrides tunables for one-off runs;
`eps`, `rq`, `rqClamp` exist for measurement only (noise floor, radius-class rounding).

## Coarse route level (P-1, 2026-12-20)

`P.coarse` selects the route level: `full` (default, the reference above: whole-map fields, unbudgeted), `fullGroup`, `mesh`, `tile` (the arm the plan ports, Amendment 6 (b));
`P.budget` cells per tick (0 = unlimited). `P.routeRegion` and `P.attachEdge` (on) are WP-C4's channel-target and attach-walk rules (plan Amendment 9 A9-2, A9-11), ported back in the P-2/P-3 round. Examples:

```
P_OVERRIDE='{"coarse":"tile"}' node run.js sum dev
P_OVERRIDE='{"coarse":"tile"}' node p1.js cases held:20261219 /tmp/tile.json
node p1.js check <armDir> <fullDir>               # §9.4 rows per set (files named dev.json, tricky.json, held_<seed>.json)
P_OVERRIDE='{"coarse":"tile"}' node p1.js big big_choke /tmp/choke.json   # about 1 minute; 400 units on the 256×256 map
node p1.js report <dirOfBigJson>
```

Results and the arm choice: `docs/evidence/2026-12-20-cleanroom-movement.md` §P-1.

## Component labels from the tile graph (P-1c, 2026-12-20)

`P.compGraph` (on by default since the P-1c verdict) makes `route` and `Belief.nearest` read "same component?" from `coarse.js` `CompLabels` (per radius
class: a flood inside each 16×16-cell tile, a union–find over the portals, dirty tiles relabelled on a belief change)
instead of the whole-map flood; `P.compCheck` compares the two partitions after map load and every belief change.
`B.lab(r)` is the only reader. Examples:

```
node p1c.js check dev                                  # criterion 1 (also tricky, held:<seed>); prints checks and mismatches
node p1c.js check big_fog /tmp/fog.json                # large map (coarse 'tile'): criterion 1 and the cost per belief change
node p1c.js selftest                                   # the checker must report mismatches when the portals are dropped
P_OVERRIDE='{"compGraph":false}' node run.js sum dev   # criterion 2: same output and FINGERPRINT as the default
```

Results and verdict: `docs/evidence/2026-12-20-cleanroom-movement.md` §P-1c.

Column meanings are in DESIGN.md §6 and §9 (`rev/1k`: reversals per 1000 moving unit-ticks; `flips`: side flips;
`wall`: wall-contact unit-ticks; `stuck`: stalled unit-ticks; `maxOv`/`ovBig`: worst friendly overlap and pair-ticks
above 0.2 of the radius sum; `pushedOut`: attackers pushed out of range; `holdMoved`: Hold Position displacement).

## P-2 and P-3 (2026-12-20, plan Amendments 11 and 12)

- `TR(type)`: the terrain radius (`tr`, default `r`). Routes, line of sight, terrain feasibility and the clamp use it;
  contact and steering discs use `r`. `P.trSplit` gives blade, lancer, brute and slow their catalog analogues'
  terrain radii; `hulk50` / `hulk75` are brutes with terrain radius 0.5 / 0.75; `t_mixed` takes `gap` and `big`.
- Follow (`order kind 'follow'`, `P.followSlop`) and Patrol are composed from existing layers; scenes `p2_follow`,
  `p2_patrol`.
- `P.loco`: `'off'` (default), `'catalog'` (turn rate with `turn_before_move`, acceleration/deceleration with braking,
  B-92's lateral friction circle, all from `type.loco` in per-tick catalog units), or `'lat'` / `'accel'` / `'turn'`
  alone. Type `worker` (SCV analogue, slow acceleration).

```
P_OVERRIDE='{"trSplit":true}' node run.js sum held 20261219
P_OVERRIDE='{"loco":"catalog"}' node p3.js dev > catalog-dev.jsonl; node p3.js dev > off-dev.jsonl; node p3.js cmp off-dev.jsonl catalog-dev.jsonl
```

