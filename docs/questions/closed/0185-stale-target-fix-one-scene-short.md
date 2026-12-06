# Q0185: Ship the stale-target fix `D-B303` (B-303), which missed one pre-registered bar by one scene?

- **Asked:** 2026-12-06 (plan `2026-11-28-unified-crowd-horizon` §27, records §27.11; evidence §10.32)
- **Blocking:** no
- **Default until answered:** (b). The fix stays withheld; B-303 stays open. Other work goes on.

## Question

B-303: when a player gives a unit a new order (move, stop, a fresh attack-move) in place of an attack, the unit
keeps naming the old target. StarCraft II drops it: the target belongs to the attack order. Because of the stale
name, a unit stepping back in a stutter-step can still count as "engaged" and other units yield to it as if it
were fighting.

Rule `D-B303` clears the name with every new order except Hold Position. Hold Position keeps it because a holding
unit tracks its target. We built it and measured it against bars fixed before measuring:

- **Unchanged:** the showcase, every test battle's outcome, both golden replays, the speed figures, every test-scene
  family but one.
- **The stutter-step family, development scenes:** better or equal on every count. For example, units stuck with
  room to move fall 798 → 752 and resting overlaps fall 50 → 10. Stutter timing is identical.
- **The stutter-step family, extended scenes (10,000):**
  - Paths are 2 % shorter and slowdown is lower.
  - One count misses its bar: scenes whose final in-range unit count equals the expected count fall 9,269 → 9,220.
    The bar's interval starts at 9,221, so it misses by one scene: 251 scenes lost the match and 202 gained it, each
    by one unit.
  - Two counts are worse but inside their intervals: stuck with room 9,182 → 9,765, resting overlaps 1,293 → 1,479.
  - The stutter-step's own pass/fail check holds in all 10,000 scenes.

By our rules a missed bar stops the build. Shipping it anyway is your call, as in Q0184.

Options:

- **(a) Ship `D-B303` as measured.** Record the missed bar as accepted. The patches are ready
  (`~/scratch/hz-a23b/patches/0001-0003`), and need only the package gate.
- **(b) Keep it withheld (default).** B-303 stays open as a known minor difference.
- **(c) Withhold it and trace the extended scenes that lost the match first.** That means playing those scenes on
  the base as well, which the current rules allow only on a built arm. A variant, if any, gets its own
  pre-registered trial.

**Recommendation:** (a). The rule restores StarCraft II's behaviour exactly, changes no battle result, and the
missed count is a coarse one that moved by one scene past its interval while the harness's own stutter-step check
held everywhere.

## Answer

(a) Ship `D-B303` as measured — agreed. Accept the 1-scene miss on the coarse extended count (`9,220` vs `9,221` out of 10,000, while the stutter-step pass/fail check held in all 10,000 scenes), run the package gate, and land `D-B303` so stale attack targets are cleared on new non-Hold orders as in StarCraft II.

- Closed 2026-12-06: landed in `bfeb3d81` (the patches `05f68604`, `a2108d1a`, `bfeb3d81` on branch `hz-b303-land`
  from `main` `e6eeef1c`), the missed bar recorded as accepted by the owner in plan
  `2026-11-28-unified-crowd-horizon` §27.12; B-303 fixed.
