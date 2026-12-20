# Problem: ground-unit movement for a real-time strategy simulation

You are asked to design (not yet implement) how ground units move in a deterministic real-time strategy
simulation whose gameplay targets StarCraft II (Legacy of the Void, patch 5.0.14) unit behaviour. Treat this as a
fresh design problem: survey established methods (game industry and robotics / crowd-simulation literature),
choose an architecture, and justify it. An implementation already exists in the project; you are deliberately not
shown it.

## The world

- 2D top-down plane in "world units" (StarCraft II scale: a small melee unit has radius about 0.375, a large one
  about 1.0; typical speeds 2.25–4.13 world units per second, some faster).
- Fixed time step: 25 ticks per second. Every tick, every unit decides and moves once.
- Terrain: impassable areas (cliffs, walls, structures with polygonal or circular footprints), ramps, narrow
  gaps and chokes. Static terrain is known ahead of time; structures appear and disappear during a match. A navigation
  mesh / pathfinding over static terrain can be assumed to exist (or be part of your design).
- Units are discs (centre + radius). Ground units must not overlap terrain. How much friendly units may overlap
  each other while moving is a design choice (see "Negotiable" below).
- Scale: battles of up to several hundred units, e.g. 100 small melee units against 6–10 large ones; a crowd of 400
  units must still simulate faster than real time on one CPU core.
- Partial knowledge: a player's units may only know terrain/structures they have seen (fog of war). A route may
  therefore turn out to be blocked when the unit gets close.

## Hard constraints (non-negotiable)

1. **Bit-exact determinism** across platforms (x86_64, ARM64, WebAssembly): no floating point in the simulation
   state or decisions — fixed-point arithmetic (deterministic trig via lookup tables or integer methods), no
   hash-order or wall-clock dependence, any randomness from one seeded generator.
2. **Fixed per-tick budget:** no unbounded searches per unit per tick; cost should scale roughly linearly with unit
   count (spatial partitioning is fine).
3. **Data-driven units:** behaviour may read per-unit-type parameters (radius, speed, acceleration, priority, weapon
   range) but never branch on specific unit identities.

## Product rules

Firm (keep):
- A unit holding position (Hold Position) is never moved by anyone.
- Enemies never push each other; enemy units are obstacles to each other.
- Match StarCraft II behaviour where it is known; good, natural movement wins over reproducing an exact outcome.
  StarCraft II's own engine bugs need not be copied.

Negotiable (the owner's earlier choices; propose changes if your design works better without them, and say why):
- **Overlap:** friendly units currently may overlap only briefly and by about 5 % of their radius sum. StarCraft II
  is believed to be looser (moving clumps overlap visibly). Choose the tolerance your design needs.
- **Push priority:** friendly contact is resolved by a per-unit-type priority, but nearly every unit type currently
  has the same priority (for firm firing lines). StarCraft II gives different unit types different priorities.
- **Units that are attacking:** an ally may currently nudge an attacking unit only within that unit's weapon range
  band (melee: sideways along its ring around the target), never out of range. Propose the rule that gives the best
  surround and firing-line behaviour.
- **Moving friends:** moving friendly units currently push each other by priority; yielding instead is allowed.

## Orders that move units

Move (to a point), Attack-move (move, engaging enemies met on the way), Attack (a specific target, chased),
Follow, Hold Position, Stop, Patrol; automatic target acquisition by idle or attack-moving units (with a leash:
an automatic chase is given up beyond 21 world units from where it began). Melee units must spread around a target
to attack it; ranged units stop when in range.

## Behaviour that must come out right (acceptance scenarios)

1. **Blocked by friends:** a single unit ordered to attack (or move) past a small group of friendly units standing
   between it and its goal (e.g. three units idle or attacking, in a short line) walks around them directly and
   smoothly. It must not step back and forth, oscillate between sides, or give up while a way around exists.
2. **Crowd through a choke:** 20–50 units ordered through a gap a few unit-widths wide pass with steady flow, no
   wall-grinding, no permanent jams. In particular, a wide formation marching towards a narrow section: the units on
   the outside must turn into the gap early and cleanly. They must not run into the wall beside the entrance, or
   scrape along it, because their neighbours pushed them off their route or because they aimed at the corner.
3. **Melee surround:** 100 small melee units attacking 6 large ones spread around and between targets, fill free
   attack slots quickly, and the rear units find free slots on other targets instead of queueing forever.
4. **Firing line:** ranged units on attack-move form a firing line; arriving units do not shove units that are
   already attacking out of range; a unit on Hold Position is a hard obstacle.
5. **Head-on and crossing groups:** two friendly groups crossing or meeting head-on pass without deadlock or
   ping-pong.
6. **Unreachable target:** a target that cannot be reached into weapon range (e.g. on a cliff) — the unit walks to
   the nearest reachable point, as StarCraft II does, and does not stand still or jitter.
7. **Surprise block under fog:** a route through an unseen gap that turns out closed is replanned when discovered,
   without the unit freezing.
8. **Stability:** no unit oscillates (reverses its direction tick after tick) while standing still would be wrong,
   and no unit moves while standing still would be right.

## What to deliver (this phase)

A design document:
- the survey (what established methods exist for each sub-problem — global routing, avoiding other units,
  contact resolution, melee slotting/surrounding, crowds in chokes — and how StarCraft II is known or believed to
  do it, with sources and how confident each claim is);
- the chosen architecture as layers with clear responsibilities and the data each layer reads and writes per tick;
- how each acceptance scenario above is handled, and which scenarios your design handles poorly (be explicit);
- how determinism and the fixed-point constraint are met (where the hard parts are);
- the per-tick cost model at 400 units;
- how you would measure success: which metrics per scenario (completion, time, oscillation/reversal counts,
  give-ups, overlap) and how to avoid tuning to the test scenes (separate development and held-out scenario sets).
