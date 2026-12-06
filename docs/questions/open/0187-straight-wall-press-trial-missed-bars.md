# Q0187: Trial S (`D-H9`, a friend's press along a straight wall) missed three test-scene bars. Ship it anyway?

- **Asked:** 2026-12-06 (plan `2026-11-28-unified-crowd-horizon` §29.13; evidence §10.38; follows Q0184 (b), Q0186 (a))
- **Blocking:** no. Trial C (`D-H10`, cutting inside a bend) runs meanwhile on today's `main`.
- **Default until answered:** (b). `D-H9` stays withheld; B-300 stays open for it.

## Question

You asked in Q0184 (b) for a trial against friends pushing units onto a straight wall. Rule `D-H9`: when two
friends walk the same way beside a straight wall, the share of their push that would go into the wall is given to
the partner on the open side. The trial, measured against bars fixed beforehand, hit its target hard:

- Friend presses into a wall face: showcase 48 → 10 (your own ramp 43 → 10), battle 40 204 → 5.
- Showcase exact wall touches 61 → 32; contacts within 0.01 of a wall 98 → 75.
- Chokes did not deadlock (deadlocks plus give-ups in `gap` 12 → 10, `lanes` 8 → 8, `corner` 0 → 0).
- No test battle got worse in kind. Battle 40 seed 12 now misses its expectation, but only on the count: red
  still wins, with 1 tank left. The lane fight is still P0's.

It failed one bar, "no test-scene family worse", in three places in 1,000 development scenes:

- **`lanes`:** the largest friend overlap while moving rose 0.077 → 0.102, in one scene. The plan had predicted
  this.
- **`enemy-press`:** the largest friend overlap while moving rose 0.363 → 0.393, in one scene. Not predicted.
- **`corner`:** the extra distance units walk rose 918 → 1,108, above its 95 % range (803–1,045). It grew in 217
  scenes and fell in 166. Not predicted.

Each change begins at the rule's first hand-off. Six scenes newly gave up, but seven got better, so the deadlock
bar passed. Two of the three misses were not predicted, so the trial stopped before the extended scenes, speed
and goldens were measured.

Options:

- **(a) Accept the three misses and finish the build.** The code and tests are ready
  (`~/scratch/hz-a25s/patches/`). The remaining bars (extended scenes, speed, goldens, the showcase take) are still
  measured, and any further miss stops it again.
- **(b) Keep it withheld (default).** Trial C goes on. Straight-wall presses stay at today's level: showcase 48,
  battle 40 204.
- **(c) Withhold it and plan a variant.** One that also keeps the partner's extra walking down at corners. It gets
  its own pre-registered trial.

**Recommendation:** (a), with the remaining bars still binding. It removes almost all the straight-wall presses
you asked about without deadlocking chokes. The costs are one-scene overlaps and more walking round corners in
test scenes, with no stall. Choose (c) if the extra walking round corners matters to you more than the wall
presses.

## Answer

