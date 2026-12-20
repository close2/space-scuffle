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
node run.js ablate           # ablation table: 39 variants, each on dev + held(777, 3) (about 20 minutes of CPU)
node run.js ablate look6,noSteering   # chosen variants only (add `baseline` to print it); each prints a FINGERPRINT
node run.js perf             # operation counts at 400 units
node render.js surround '{}' 300,600 /tmp/shot 18   # PNG snapshots
```

Open `viewer.html` in a browser to watch any scenario (blue = moving, red = attacking, yellow = waiting, white =
Hold Position, purple = enemy).

## Baseline (2026-12-20, `node run.js sum dev`, Node.js v20.19.2)

```
blocked   cases=5 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=0.0 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0 worstDetour=1.051
choke     cases=3 incomplete=0 rev/1k=0.87 revMax=2 flips/1k=0.03 wall/1k=14.2 stuck/1k=0.2 maxOv=0.237 ovBig=18 enemyOv=0 pushedOut=0 holdMoved=0 flow=18.4,11.31,21.12
surround  cases=2 incomplete=0 rev/1k=4.48 revMax=16 flips/1k=0.66 wall/1k=0.0 stuck/1k=11.0 maxOv=0.31 ovBig=10 enemyOv=0.005 pushedOut=0 holdMoved=0 fillSecs=5.5,4 att=58/100,0/100
firing    cases=1 incomplete=0 rev/1k=0.40 revMax=4 flips/1k=0.04 wall/1k=0.0 stuck/1k=4.9 maxOv=0.148 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
headon    cases=2 incomplete=0 rev/1k=0.10 revMax=1 flips/1k=0.52 wall/1k=0.0 stuck/1k=3.3 maxOv=0.168 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
unreach   cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=1.4 stuck/1k=0.0 maxOv=0 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
fog       cases=2 incomplete=0 rev/1k=0.00 revMax=0 flips/1k=0.00 wall/1k=13.6 stuck/1k=0.3 maxOv=0.125 ovBig=0 enemyOv=0 pushedOut=0 holdMoved=0
```

P-0 (2026-12-20) ablated every tunable and deleted `closeUp` and `queueGap`; the baseline above is unchanged (see
[`ABLATIONS.md`](ABLATIONS.md)). Environment variable `P_OVERRIDE='{"gapFill":false}'` overrides tunables for one-off runs.

## Coarse route level (P-1, 2026-12-20)

`P.coarse` selects the route level: `full` (default, the reference above, unchanged), `fullGroup`, `mesh`, `tile`;
`P.budget` cells per tick (0 = unlimited). Examples:

```
P_OVERRIDE='{"coarse":"tile"}' node run.js sum dev
P_OVERRIDE='{"coarse":"tile"}' node p1.js cases held:20261219 /tmp/tile.json
node p1.js check <armDir> <fullDir>               # §9.4 rows per set (files named dev.json, tricky.json, held_<seed>.json)
P_OVERRIDE='{"coarse":"tile"}' node p1.js big big_choke /tmp/choke.json   # about 1 minute; 400 units on the 256×256 map
node p1.js report <dirOfBigJson>
```

Results and the arm choice: `docs/evidence/2026-12-20-cleanroom-movement-p1.md`.

Column meanings are in DESIGN.md §6 and §9 (`rev/1k`: reversals per 1000 moving unit-ticks; `flips`: side flips;
`wall`: wall-contact unit-ticks; `stuck`: stalled unit-ticks; `maxOv`/`ovBig`: worst friendly overlap and pair-ticks
above 0.2 of the radius sum; `pushedOut`: attackers pushed out of range; `holdMoved`: Hold Position displacement).
