# Q0219: Six engine details of morph sections and the Liberator's zone that no data field states (U-52 to U-57)

- **Asked:** 2026-12-14 (plan [`2026-12-14-morph-sections`](../../plans/2026-12-14-morph-sections.md) §13; B-331,
  B-332, B-342)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, chosen as the closest reading of StarCraft II 5.0.14 (your Q0216
  answer). The build will make them.
- **State (2026-12-14):** every default is built on branch `morph-build` (plan As built, round B): U-52 to U-54 by
  WP1, U-55 and U-56 by WP3, U-57 recorded (not modelled, B-342). An answer of option (b) changes one rule each.

## Question

The plan times two things inside a mode switch, as the StarCraft II 5.0.14 game data do. The first is the moment a
morphing unit's collision changes: a burrowing Zergling stops blocking ground units at 0.56 s, before its burrow
completes at 1 s, and a Viking taking off releases the ground at 1.5 s of 2.33 s. The second is how the Liberator's
Defender Mode circle finds targets: a search every 0.25 s that marks units for 0.3125 s, and a 0.125 s wait before
the Liberator lifts off when its circle breaks. The data leave these details open:

- **U-52.** Some morphs have no `Collide` section (the Viking's landing, every unburrow). *Default: their collision
  changes when the morph completes (its `Stats` section), as today. Your answer to Q0197 read a missing `Stats`
  section the same way, by the next section that is there.* Option (b): it changes when the morph starts.
- **U-53.** A morph may add a random delay (up to 0.5 s for the Viking). *Default: the delay comes first, and the
  sections count from its end, as the landing glide already does.* Option (b): the sections count from the order and
  the delay comes last.
- **U-54.** A body past its `Collide` time has new collision flags. *Default: only which bodies touch it changes. A
  Viking taking off is still a ground target, and still has its ground weapon, until the morph completes.*
- **U-55.** The circle's search is a periodic effect of a persistent created 4 s after the cast. *Default: the first
  search comes one period (0.25 s) after the persistent's creation, so about 4.25 s after the cast, which is just
  after the 4.04 s morph completes.* Option (b): the first search comes at the creation.
- **U-56.** When the circle breaks (the Liberator is pulled more than 9 away, for example), it waits 0.125 s before
  lifting off. *Default: in that time it may still fire at units marked by the last search, since its weapon checks
  only the mark. The circle's vision ends at the break.* Option (b): it fires at nothing in that time.
- **U-57.** Most burrow morphs carry `SuppressMovement`; the Roach's, Ravager's and Infestor's do not, nor do the
  tank's unsiege or the Viking's, Liberator's and Observer's morphs. Every one of these units already stops before
  its morph starts, or glides to a stop. *Default: the flag is not modelled. No switching unit is pushed during its
  morph, and the difference stays recorded in bug B-342.* Option (b): a morph without the flag lets friendly units
  push the morphing unit.

**Proposed check in the editor's unit tester:** a Marine walking across a Zergling as it burrows, and across a Viking
as it takes off; a Liberator in Defender Mode with a Zergling walking in and out of its circle, logging each game loop
whether the Liberator fires; the same Liberator pulled out of range by an Abduct; a Roach burrowing among friendly
Roaches that are walking into it.

## Answer


Defaults (closest reading of StarCraft II 5.0.14) — agreed (2026-12-14).
