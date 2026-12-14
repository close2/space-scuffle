# Q0218: Seven engine details of the ability, mode and weapon-slop batch that no data field states (U-45 to U-51)

- **Asked:** 2026-12-13 (plan [`2026-12-13-sc2-ability-mode-and-slop-gaps`](../../plans/2026-12-13-sc2-ability-mode-and-slop-gaps.md) §13;
  B-6, B-68, B-69, B-307, B-324, B-362)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, chosen as the closest reading of StarCraft II 5.0.14 (your Q0216
  answer). The build will make them.

## Question

The plan gives every weapon its own range slop, adds Smart Servos to the Viking, lets the burrowed Infestor cast
Neural Parasite, makes Graviton Beam re-cast itself, makes the Drone stop before it burrows, and blocks the Gateway's
automatic morph for 2 seconds after a Warp Gate morphs back. All of it comes from the StarCraft II 5.0.14 game data.
The data leave these details open:

- **U-45.** Each weapon has a `RangeSlop` (1 by default; the Mutalisk 2, the Ultralisk 1.25, the Colossus 0, …). It
  replaces our single 0.5. *Default: it is read where the 0.5 is read today: a swing whose target has moved beyond
  range plus slop by the moment of firing is cancelled.* Option (b): the slop also widens the range at which a unit
  keeps attacking instead of chasing.
- **U-46.** Graviton Beam is re-executable: "cast again on the same target as soon as possible unless ordered
  otherwise". *Default: it re-casts only when the beam ends by itself (not after Cancel or a break), only when no
  order is queued behind it, and only if every normal check (energy, range, target) passes.* Option (b): it also
  re-casts with orders queued, before running them.
- **U-47.** The Drone now slows to a stop before it burrows. *Default: a new order (not queued) given while it is
  slowing replaces the burrow, since the burrow has not started.* Option (b): the burrow is kept and the order
  waits.
- **U-48.** The Warp Gate's back morph puts a 2-second hidden buff on the Gateway that keeps switching its automatic
  morph off. The buff's period is not in the data. *Default: every tick, so the switch stays off for the whole 2
  seconds.* Option (b): once, at the buff's end.
- **U-49.** Smart Servos also shortens parts of the Viking's take-off (movement and collision delays) that our model
  does not separate. *Default: those parts change nothing; only the switch's length and the landing glide change.*
- **U-50.** A burrowed Infestor channelling Neural Parasite is ordered to unburrow. *Default: an unqueued order ends
  the channel, as any other order does; a queued one waits for it.*
- **U-51.** A Graviton Beam re-cast whose target has drifted out of range. *Default: the Phoenix moves into range and
  casts, as for a new cast.* Option (b): the order ends.

**Proposed check in the editor's unit tester:** a Marine chasing a fleeing Zergling at the edge of range; a Phoenix
holding a Marine until the beam ends, with and without a queued move; a moving Drone told to burrow, then to move;
a Warp Gate morphed back with the autocast switched on at once; an Infestor burrowed under Neural Parasite told to
unburrow.

## Answer


Defaults (closest reading of StarCraft II 5.0.14) — agreed (2026-12-14).
