# Q0232: Four engine details of Heal and Repair that the StarCraft II data do not state

- **Asked:** 2026-12-16 (plan [`2026-12-16-heal-and-repair`](../../plans/2026-12-16-heal-and-repair.md) §13)
- **Blocking:** no
- **Default until answered:** U-69 (a), U-70 (a), U-71 (a), U-72 (a).

## Question

Bug B-382 records that no unit can heal or repair: the Repair Shuttle (the Medivac analogue) only carries, and the
Welder Drone (the SCV analogue) does not repair. The plan gives the Repair Shuttle the Medivac's Heal (on by itself
from creation; 0.504 life per tick for 0.33 energy per point) and the Welder Drone the SCV's Repair (Auto-Repair off
at creation; the target's own build rate, a quarter of its cost for a full repair, paid as it goes). The 5.0.14
data give those numbers but leave four details to the engine. Each default below is one rule with its own test, so
another answer changes one rule.

- **U-69. A repair's fractional cost.** Repair costs fractions of a mineral per tick, and banks hold whole minerals.
  - **(a) default:** each repairer takes a whole mineral (or gas) from the bank as soon as its running cost reaches
    one; when the repair ends, the part under one is dropped. A repair stops when the bank cannot pay the next
    whole unit.
  - (b) The remainder is rounded up and taken when the repair ends.
- **U-70. When Heal and Repair look for a target by themselves** (with their autocast switched on).
  - **(a) default:** while the unit is idle, holding position, or attack- or scan-moving; never while it moves,
    harvests or builds.
  - (b) Also while it moves.
  - (c) Only while attack- or scan-moving, as workers' weapons do.
- **U-71. A heal or repair ordered on a unit already at full life.**
  - **(a) default:** refused; a right click on such a unit follows it instead.
  - (b) Accepted: the healer follows it and restores it once it is damaged.
- **U-72. A healed unit that walks out of reach.**
  - **(a) default:** the healer follows it and resumes when back in reach.
  - (b) The heal ends.

## Answer


Defaults — U-69 (a), U-70 (a), U-71 (a), U-72 (a) — agreed (2026-12-16).
