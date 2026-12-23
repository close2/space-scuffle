# Free places: where a group stops when friends already stand on its goal (Node.js prototype)

The prototype charter §6.4 asks for before `crates/sim_core/src/movement/cleanroom/free_places.rs`. It comes out of the
first step back on movement (2026-12-23), which found one part worth changing: a group sent to a point where friends
stand walked into the crowd, and four rules repaired what that stirred up.

**It is not authoritative.** Floating point, and the movement model of [`../movement`](../movement/README.md), which
has no idle friends that step aside and walk back: an idle friend in the way is pushed and stays where it ends. The
"walks in" rows therefore show the fault more mildly than the game does; the bars are measured on the Rust simulation.

## The algorithm

1. A travel order gives its group the spots it would take on empty ground, as before (`../movement/sim.js` `order()`).
2. When the first unit of the group comes within 10 world units of the commanded point, the places become final. Every
   friend outside the group **holds** a place: where it rests, or the final place of one that is on its way.
3. A unit whose spot no holder's body touches keeps it. The others take **free places** (`places.js`): points of the
   hexagonal lattice fixed to the commanded point that are clear of walls and touch no holder. A unit walks straight
   to its place, and a resting friend in its way would have to step aside for it; so a point in the **shadow** of a
   holder, seen from where the group comes from, is taken only when no other is left. The rest are taken in the order
   of `|p - point| - (p - point) · u / 2`, `u` pointing at the group: nearest first, those towards the group before
   those beside the crowd. The crowd grows on the side the group comes from, about as far as it grows wide.

No timer, no threshold of fullness, nothing remembered but one flag (the place is final).

The first version found the places by a flood over free lattice points from the rim of the crowd ("can be walked to").
On the Rust simulation that was not enough: a place beside or behind the crowd can be walked to, but the unit walks to
it straight through the friends in between, who step aside and walk back (rally: 82 ticks to rest against 32 before
the change). The shadow replaces the flood; it also keeps a walled-in gap empty (`{"noShadow":true}` gives it away).

## Decisions the scenes were written for

| Case (scene) | What happens |
|---|---|
| The goal lies in a corridor or against a wall (`narrow`, `wall`) | Places are tested against walls and must be reachable from the point in a straight line; the group stops on its own side of the crowd |
| Two groups, one point, one after the other (`twogroups`) | The first group's final places are held, the second stands round them; nobody is pushed |
| The crowd leaves while the group is on its way (`leaves`) | Places are final only near the goal, so the group stands on the point. With places given at the order (`{"atOrder":true}`) it stopped 3.7 to 4.2 units short of an empty point |
| A free gap walled in by friends (`gap`) | It lies in the shadow of the friends before it: it stays empty unless no other place is left |
| A single unit; a rally (`rally`) | The same rule with a group of one |

## Running (Node.js v20.19.2, no installs)

```
node run.js 20                         # every scene, 20 runs, as shipped ("in") and with free places ("free")
node run.js 20 leaves '{"atOrder":true}'
node run.js show stop 1                # a character picture of the end of one run
node run.js cost                       # one order with 400 units
```

## Result (2026-12-23, 20 runs a scene, median/worst run)

| Scene | Places | Rest after the last arrival (ticks) | Resident moved farthest | Farthest unit from the point |
|---|---|---|---|---|
| stop | in / free | 5/8 → 0/0 | 1.64/2.96 → 0.00/0.06 | 2.80/3.03 → 4.19/4.88 |
| rally | in / free | 3/5 → 0/0 | - | 2.10/2.33 → 3.84/4.33 |
| narrow | in / free | 21/33 → 0/1 | 1.30/1.73 → 0.02/0.03 | 2.58/2.73 → 3.86/4.38 |
| wall | in / free | 7/12 → 0/0 | 1.36/1.90 → 0.00/0.00 | 2.65/3.20 → 3.85/3.91 |
| twogroups | in / free | 0/4 → 0/0 | - | 2.46/2.71 → 3.67/3.67 |
| leaves | in / free | 50/51 → 50/51 | - | 1.37/1.41 → 1.37/1.41 |
| gap | in / free | 2/5 → 0/0 | 1.59/3.02 → 0.00/0.00 | 2.15/2.44 → 4.20/4.89 |
| small25, twoturn | in / free | identical: nobody rests on their goals | | |

The price is the last column: the units stand up to 1.7 units farther from the point, at the edge of the crowd, on
the side they came from.

Cost of making one group's places final, in this script (which tests every lattice point against every holder for
the shadow; the Rust code walks along each shadow instead): 100 units onto 300 that rest 20 ms (3,481 lattice points),
one unit onto 399 8 ms, 400 units onto empty ground 0.3 ms.

## Ablations (10 runs a scene, median/worst; `node run.js 10 stop,rally,leaves,gap '<options>'`)

| Tunable | Value | What changes |
|---|---|---|
| `bias`, the pull towards the side the group comes from | 1/2 (chosen) | The table above |
| | 0 | stop: the last unit arrives at tick 113/129 instead of 86/97 (places on the flanks of the block), a resident is leant on by 0.25 in the worst run |
| | 1 | The crowd grows as a tongue towards the group: the farthest unit stands 23/27 from a rally point, 8.8/9.2 in stop |
| `near`, how near the point the places become final | 10 (chosen) | The table above |
| | 4 | The group is already steering into the crowd: a resident moved 0.45 (stop) and 2.0 (gap) in the worst runs |
| | 25, or at the order | leaves: the group stops 3.7/4.2 short of the empty point |
| The shadow | on (chosen) | The table above |
| | off (`noShadow`) | gap: the walled-in place is given, a resident moves 1.3/3.1; in the Rust simulation a rally crowd is stirred by every arrival |
| `fit`, how near a holder a place may lie, in touching distances | 1 (chosen) | Not ablated: below 1 the bodies overlap and contact moves the residents, above 1 the crowd gets gaps |

Not prototyped: units of several sizes in one crowd (the lattice uses the largest unit of the group; a larger resting
unit only blocks more points), air units, and the give-way pass of the Rust simulation, which is why the shadow was
found there and not here.
