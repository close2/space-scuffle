# Q0247: Should rule D-H29 (prefer a target already in weapon reach) cover every unit, or only melee units?

- **Asked:** 2026-12-17
- **Blocking:** no
- **Default until answered:** (a): every weapon and every automatic choice, with battle 27's guard floors restated
  under Q0190 (a) and a trace for each

## Question

When a unit picks its own target automatically, it ranks the candidates by threat, then attack priority, then a
tie-break (nearest, least turning, or nearest to the previous target). Weapon reach is not part of that ranking. So a
unit whose target is out of reach can walk past an enemy it could hit and chase one it cannot. Battle 27's ultralisks
do this on about 18 % of their live ticks (bug B-265). Ranged units and idle units picking their first target can do
the same thing, for example when enemies have different sizes (bug B-398).

In StarCraft II 5.0.14, a chase switches to a candidate as soon as one enters weapon range, and this applies to every
unit weapon. Rule `D-H29` (Horizon plan §62) brings that in: among candidates of the best rank, one already in reach
comes first. Rank still comes first, so a unit never trades a threat for a lower-priority target just because the
lower-priority one is closer. The rule adds no state and no constant, and it changes every movement pipeline the same
way. Battle 27's zerglings are predicted to fall from about 0.18 to about 0.07 engaged share, because the ultralisks
now kill the zerglings beside them. They already lose every run. The guard's floors would be restated with a trace.

- **(a)** Every weapon, every automatic choice (first pick and chase), every pipeline. Most faithful to 5.0.14. More
  battles may move, and each moved battle must be traced to the rule. **(Recommended; default.)**
- **(b)** Melee weapons only. Fixes B-265. Ranged units keep today's choice, and B-398 stays open as a recorded
  deviation.
- **(c)** Only units whose tie-break is least turning. This is the smallest change, which the diagnosis measured. The
  other cases stay open.
- **(d)** Do not build it. Keep today's choice and record B-265 and B-398 as deviations.

## Answer

(a) Every weapon, every automatic choice (first pick and chase), every pipeline — agreed (2026-12-18).


## Resolution

(a) is carried out as the default already built into rule `D-H29` of the Horizon plan
([`2026-11-28-unified-crowd-horizon`](../../plans/2026-11-28-unified-crowd-horizon.md) §62): every weapon, every
automatic choice (first pick and chase), every pipeline, with battle 27's floors restated under Q0190 (a) with a trace
for each moved battle. B-265 and B-398 are fixed by `WP108`, once it lands. Closed 2026-12-19 (branch `q-close-1219`).
