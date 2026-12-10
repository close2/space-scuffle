# Q0201: Five engine details of Bunker garrison fire that no data field states (U-10 to U-14)

- **Asked:** 2026-12-09 (plan [`2026-12-09-bunker-garrison`](../../plans/2026-12-09-bunker-garrison.md) §13; B-309)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, as the build will make them.

## Question

The Bunker plan makes units inside the Bunker analogue fire out with +1 range, as 5.0.14 does
(`BunkerWeaponRangeBonus`). The game data say the bonus is +1 and that the cargo is hidden, but not these details:

- **U-10.** Where is a garrisoned unit's range measured from? *Default: from the unit itself, standing at the
  Bunker's centre with its own radius (a Marine reaches a target whose edge is 6.375 from the Bunker's centre).*
  Option (b): from the Bunker's edge (6 + 1.8125 from the centre).
- **U-11.** Does a unit inside turn to face its target before it fires? *Default: yes, at its own turning rate, as
  it would outside (infantry turn about 56° per tick, so at most a few ticks).* Option (b): it fires in any direction
  at once.
- **U-12.** When a unit inside the Bunker hits an enemy, whom does the enemy (and the allies it calls for help)
  answer? *Default: the Bunker.* Option (b): nobody (the shooter cannot be targeted), so an idle victim only flees.
- **U-13.** You order the Bunker to attack something out of its passengers' reach. *Default: the order is dropped at
  the next step and the passengers pick their own targets again.* Option (b): they hold the order until the target
  dies or leaves vision. Attacking a point on the ground is refused either way.
- **U-14.** Does a Bunker with units inside count as a "threat" when enemies rank targets (enemies prefer units that
  can hit them)? *Default: no; the Bunker itself has no weapon in the data.* Option (b): yes, while anyone inside can
  hit the ranking unit.

**Recommendation:** the defaults. Proposed check in the editor's unit tester: a Marine in a Bunker against a
stationary Zergling placed at 6.3 and 6.5 from the Bunker's centre; a Marine in a Bunker facing away from an enemy
that steps into range (count the frames to the first shot); an idle Roach hit by the Bunker; an Attack order from
the Bunker on a unit at range 9; a mixed Zergling group meeting a loaded Bunker and a Marine.

## Answer

(b) Correct U-10 and U-14 to match StarCraft II 5.0.14; keep defaults for U-11, U-12, and U-13 — agreed.

- **U-10:** Option (b) — measure garrisoned range (+1) from the **Bunker's outer edge** (`6 + 1.8125 = 7.8125` from centre for a Marine), not from a Marine's radius at the Bunker centre.
- **U-11:** Default — garrisoned units turn to face their target at their own turn rate.
- **U-12:** Default — enemies / call-for-help target the Bunker.
- **U-13:** Default — an out-of-reach Attack order on the Bunker drops at the next step and passengers re-acquire.
- **U-14:** Option (b) — a **loaded** Bunker counts as a threat in enemy target priority (an empty Bunker does not).


## Resolution (orchestrator, 2026-12-09)

Acted on: plan `2026-12-09-bunker-garrison` Amendment 1 measures a garrisoned passenger's reach from the Bunker's edge (U-10 (b)) and ranks a loaded Bunker as a threat (U-14 (b)); U-11, U-12 and U-13 keep the plan's defaults.
