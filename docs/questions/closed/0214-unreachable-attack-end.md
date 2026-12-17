# Q0214: When an ordered attacker reaches the nearest point to a target it cannot reach, does the order end?

- **Asked:** 2026-12-11
- **Blocking:** no
- **Default until answered:** (a), the order ends there

## Question

A player orders a unit to attack an enemy it cannot reach, for example a Zergling analogue ordered at a unit inside
a ring of cliffs. Today the order ends at once and the attacker does not move (bug B-360). Plan
`docs/plans/2026-12-11-unreachable-attack-target.md` makes the attacker walk to the nearest point it can reach, as a
move order to an unreachable point already does (S-4, Q0006). No StarCraft II 5.0.14 data settles what happens once
it arrives and the target is still out of reach:

- **(a)** The order ends, and the unit stops there. It may then attack anything that comes into range, as any idle
  unit does. This is what S-4 does for moves. **Recommended.** It needs no new state.
- **(b)** The unit stands there and keeps the attack order. It attacks the target if the target comes within reach,
  and it ignores other enemies until the player gives a new order. This needs a stored "resting" flag (a checksum
  schema change) and an exemption from the 10-second stall rule. It would be a later amendment.

## Answer


(a) The order ends at the nearest reachable point and the unit stops there (matching S-4) — agreed (2026-12-16).
