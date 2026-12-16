# Q0215: After two traced rules for B-359 missed, may a third rule be planned, or does B-359 stay deferred?

- **Asked:** 2026-12-12
- **Blocking:** no
- **Default until answered:** (a), B-359 stays deferred, with B-318 and B-310 deferred behind it

## Question

B-359 (`DESIGN.md` §4): under `Horizon`, a walker cannot step through a gap between a standing friend and a wall that
admits its disc by less than about 0.07 world units, where a StarCraft II 5.0.14 unit passes. Plan
`docs/plans/2026-11-28-unified-crowd-horizon.md` traced it and tried two pre-registered rules:

- **Trial Z, rule D-H19** (Amendment 42, §46; evidence §10.59): stopped. The `corridor` scenes stood longer, and
  `enemy-press` moved where it was predicted unchanged.
- **Trial Z′, rule D-H20** (Amendment 44, §48; evidence §10.61): stopped. The three `corridor` scenes now finish
  (stuck-with-room 0) and the red tests turn green. But `enemy-press` moved in 106 scenes and its enemy push changed
  (S-H130, S-H89): every firing there used a diagonal mesh segment across a corner of the map, which D-H20's
  "outer edge" exclusion did not cover.

Stop rule S-H128 defers B-359 after a second miss. The choices are:

- **(a)** B-359 stays deferred, and B-318 and B-310 stay deferred behind it. **Default.**
- **(b)** A third rule may be planned (for example D-H20 with the map's corner segments also left out), as one more
  pre-registered trial on development seeds only (Q0162).

## Answer

(b) Allow a third pre-registered rule for B-359 (e.g. `D-H20` with diagonal map-corner segments excluded) on development seeds — agreed (2026-12-16).
