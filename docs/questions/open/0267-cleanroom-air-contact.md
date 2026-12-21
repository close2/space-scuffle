# Q0267: How should flyers keep apart under the clean-room movement pipeline?

- **Asked:** 2026-12-21 (planning agent `plan-cleanroom-c6b`, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 18, A18-3)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room pipeline (not yet the default) is getting air units in its work package WP-C6b. Flyers ignore
terrain and touch only other flyers. StarCraft II 5.0.14 moves them with a separate *flocking* mover (`CMoverFlock
id="Fly"`, `liberty` MoverData:238–241), and every unit has a `SeparationRadius`. No game data says how strongly
flyers separate, or whether moving flyers of one side may overlap. Today every pipeline treats flyers as hard discs at
their radius, with the same push rules as ground units, and never reads `SeparationRadius` (bug B-422).

Options:

- **(a) Recommended:** flyers use the clean-room contact rules unchanged: friends moving together may overlap by up
  to 12 % (D-ε1); every other pair is resolved to touching; Hold Position never moves; enemies never push; distance =
  the unit's radius. Air spacing then matches ground spacing, and no battle shifts from the air rule alone.
- **(b)** A softer flock: moving friendly flyers may overlap freely and spread out only when they stop, at a fixed
  rate, using `SeparationRadius`. A guess at what the flocking mover does; its numbers are
  unsourced and would be tuned by eye; it would be recorded as a deviation.
- **(c)** Keep flyers on the shipped pipeline's air behaviour (hard discs, the shipped push rules) even under the
  clean-room pipeline. This needs the old air code kept after the old pipelines are retired.

## Answer


Flying units have no contact rules while they move: moving flyers may overlap freely. They spread out when they are idle (StarCraft II players use this, for example the "magic box" against splash damage). This is the owner's answer (2026-12-21), close to option (b); the separation when idle is to follow StarCraft II 5.0.14 (`SeparationRadius`) as closely as the data allows.
