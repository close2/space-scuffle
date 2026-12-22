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

## Resolution

Built on branch `cleanroom-c8d` (2026-12-21), ahead of WP-C8d's switch of the default: it acts in the game once
`Cleanroom` is the default pipeline (Q0274). Under the clean-room pipeline a moving flyer has no contact rules: the contact layer's pair passes skip every pair with a flyer
in it, and a flyer's steering sees no neighbours, so moving flyers overlap freely, friend or enemy. Idle friendly
flyers (neither wants to move) spread apart to the sum of their `separation_radius` values (StarCraft II 5.0.14
`SeparationRadius`, already in `assets/catalog/units.ron`): each overlapping pair asks for its full overlap, shared
evenly (a unit on Hold Position takes none, an anchored attacker only rotates about its target), and each flyer moves
at most `air_idle_spread_milli_per_tick` per tick (new field of the `cleanroom` section of
`assets/catalog/movement_rules.ron`, 100 = 2.5 world units per second). 5.0.14 data gives the distance but no rate, so
the rate is a recorded, unsourced value. Enemies never spread each other (enemies never push). No unit-specific code:
the rule reads the body's layer (air) and its archetype's data. Tests: `contact.rs` unit tests (moving flyers overlap,
idle friends spread to the radius sum at the capped rate, enemies do not, Hold Position, anchored rotation, ground
ignores the separation radius), the rules bounds in `catalog/cleanroom_rules.rs`, and the property test
`a_moving_flyer_is_never_corrected_and_an_idle_one_moves_at_most_the_spread_rate` in `cleanroom_property_tests.rs`.
`Horizon` and `Solver` keep their hard-disc air contact until WP-C10 retires them.
