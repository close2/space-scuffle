# Step back on ground movement, 2026-12-23 (Node.js and Python prototype)

The first step back asked for by `docs/guides/prototyping.md` ("Step back (pathing and movement)"). It compares the
clean-room ground movement as it is shipped with two other algorithms on the motion-look scenes, the scenes the rules
of 22 and 23 December were written for.

**It is not authoritative.** Floating point (state snapped to 1/4096 each tick, every loop in id order, so repeat runs
are identical on one machine), no catalog, no terrain but rows of fixed discs, no deaths, no hull turning. The
simulation is the Rust code in `crates/sim_core`.

## What is compared

| Name | What it is | Where the numbers come from |
|---|---|---|
| main, stack | The shipped algorithm (interval steering with side commitment, give-way pass, contact), on `main` at 320135233 and with the branches block-rest, ring-stand and calm-hulls | Per-tick data of the Rust simulation, 20 runs a scene, recorded by the motion-look, calm-hulls, ring-stand and crossing-groups tasks (kept in `~/scratch`, not in the repository) |
| orca | Every unit, idle ones too, picks its velocity in velocity space with reciprocity (ORCA, van den Berg et al. 2011; linear programs as in the RVO2 library). Idle units take 80 % of the avoidance against a unit under orders | `sim.js`, `steer: 'orca'` |
| push | Units walk straight at their place; only fixed bodies are avoided; friends are parted by contact projection, idle ones are pushed and go back (how StarCraft II is reported to do it) | `sim.js`, `steer: 'push'` |
| places | With either of the two: every unit that will stand gets a distinct place when the order is given (move spots that keep the group's shape, firing rows and waiting rows round a target); idle units that were moved trade the block's places so that the longest way back gets shorter | `places: true` (default in the runs), `exchange`, `goHome` |

Not prototyped, judged from the literature only: continuum or density flow fields (Treuille et al. 2006), which answer
route finding for large groups with one goal and say nothing about where units stand.

## Files

| File | Contents |
|---|---|
| `scenes.js` | The motion-look scenes with the Rust recorder's generator: start places agree to five decimals |
| `sim.js` | Places, wished velocity, the velocity solve, contact, one tick; tunables in `P` |
| `run.js` | Runs scenes and writes per-tick CSV in the motion-look format; `cost` times 400 units |
| `metrics.py` | One set of measures, from places only, for the Rust data and the prototype alike (its head explains each) |
| `dbg.js`, `t1.js` | Units that have not arrived at given ticks; four elementary cases of the velocity solve |

Node.js v20.19.2 and Python 3 standard library; no installs.

```
node run.js out/orca orca 1 20                 # all 12 scenes, 20 runs each
node run.js out/np orca 0 20 ring_short,rally  # without places
node run.js out/stay orca 1 20 small25 '{"goHome":false}'
python3 metrics.py main=<dir of Rust CSVs> orca=out/orca
node run.js cost orca 1
```

## Result (2026-12-23, 20 runs a scene, median/worst run; full tables: `python3 metrics.py`)

**Keep the shipped algorithm.** Neither alternative beats it on the scenes its rules were written for.

| Scene, measure | main | stack | orca + places | push + places |
|---|---|---|---|---|
| small25: path zigzags / tick of rest / idle unit carried farthest | 42 / 264 / 3.4 | 19 / 252 / 3.3 | 6.5 / 480 (never) / 3.7 | 92 / 292 / 7.1 |
| twoturn: the same | 99 / 384 / 4.8 | 38 / 305 / 4.6 | 6.5 / 560 (never) / 4.4 | 212 / 398 / 12.4 |
| stop: ticks to rest after the last arrival / units setting off 3+ times / residents moved | 360 / 41 / 3.4 | 62 / 6.5 / 3.4 | 10.5 / 36 / 1.0 | 9 / 0 / 0.7 |
| rally: ticks to rest after the last arrival / length to width | 194 / 3.1 | 33 / 1.6 | 164 / 1.1 | 137 / 1.2 |
| cross: off the line / tick of rest | 5.1 / 256 | 1.05 / 217 (crossing-groups) | 4.4 / 328 | 3.6 / 252 |
| ring_short: firing / still roaming at the end / path zigzags | 16 / 12 / 55 | 16 / 0 / 65 (ring-stand) | 13 / 0 / 3 | 13 / 4 / 69 |
| ring_long: the same | 31 / 17 / 89 | 32 / 0 / 146 (ring-stand) | 25.5 / 0 / 2.5 | 23 / 1.5 / 54 |
| melee_open: striking / path zigzags | 6 / 20 | 6 / 20 | 5 / 2 | 7 / 17.5 |
| 400 units, tick in this script: median / worst | - | - | 63 ms / 1,225 ms | 44 ms / 162 ms |

- orca walks the smoothest paths by far (zigzags 2 to 9 a run against 19 to 146), but a packed block never comes to
  rest behind a group, arrival at close places is restless (reversals 86 to 136 a run against 6 to 32), fewer units
  reach a firing place, and its worst tick is 20 times its median (the dense case falls back to the third linear
  program). These are the failures the literature reports for it in dense crowds.
- push carries idle units 7 to 12 cells; that is the trail that the give-way rule of 22 December was written against.
- Crossing groups: the shipped steering with one change (the crossing-groups branch, its data as of this evening)
  gets 1.05 off the line; orca, which knows every velocity, gets 4.4.
- Places given out with the order are the one clear gain: a group sent into a block takes the free places at its
  edge, and the block rests 9 ticks after the last arrival with no unit setting off three times (stack: 62 ticks, 6.5
  units). Without places (`orca-noplaces`) the same scene takes 323 ticks and the ring has 9 of 28 firing.
- Limits: three hours of prototype against tuned Rust code; flat scenes and one corridor of discs; the 14 tunables
  in `P` of `sim.js` (6 of them added while repairing orca) are not ablated. The alternatives' numbers are a
  lower bound of what they could reach, the direction is not in doubt for the block and crossing scenes.
