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

## Update (orchestrator, 2026-12-06): trial C failed too

Trial C (`D-H10`, a unit may skip a bend's waypoint early only if its line to the next one keeps the route's
margin; plan §29.14, evidence §10.39) also removed what it targets and also missed bars:

- **What it fixed:** at the plateau corner, ticks spent within 0.05 of the wall fell from 26 % to 0. Battle 40's
  own-step contacts fell from 37 to 21. Every corner site improved.
- **Predicted miss:** showcase exact touches rose 61 → 75. Without `D-H9`, the changed arrival order sends P1's
  column onto its ramp wall (cause 1 again). In planning, both rules together gave 8.
- **Not predicted:**
  - narrow-gap and lane scenes gave up more often (deadlocks plus give-ups: `gap` 12 → 14, `lanes` 8 → 10);
  - the largest moving overlap rose in `corner` (0.102 → 0.119) and `lanes` (0.077 → 0.080).
- **Unchanged:** the lane fight is still P0's. No battle got worse; battle 40's misses fell from 4 to 3.

The choke give-ups are the more serious miss: they are the failure that sank the first wall-bumping probe.

Revised options covering both rules:

- **(a) Ship `D-H9` (trial S) as described above.** `D-H10` stays withheld.
- **(b) Keep both withheld (default).**
- **(c) Ship `D-H9`, then trial both rules together as one new pre-registered arm.** `D-H10` would ship only if
  the pair passes, choke give-ups included.

**Recommendation now:** (c). `D-H9` alone removes nearly all straight-wall presses without deadlocking chokes.
`D-H10` raises choke give-ups on its own and should be judged only alongside `D-H9`.

## Answer

(c) Ship `D-H9`, then trial both `D-H9` and `D-H10` together as one new pre-registered arm — agreed. Accept `D-H9`'s three development-scene misses (subject to the remaining extended-scene, speed, golden, and showcase bars), and judge `D-H10` only alongside `D-H9` (including choke give-ups).


## Update (implementation agent, 2026-12-07): the landing stopped on two remaining bars

Your answer was carried out up to its own stop condition (plan §29.15, evidence §10.42). `D-H9` was built on today's
`main` (with B-283) and reproduced trial S exactly: showcase wall touches 61 → 32, battle 40 face presses 204 → 5,
no battle worse, the lane fight still P0's, the goldens re-recorded and traced, the showcase take complete with the
same winner, and the release benchmark at or above 25 ticks per second everywhere. Two of the remaining bars you kept
binding failed:

- **Extended scenes, `corner`:** two of 10,000 scenes now end with a walker that gives up deadlocked (none did
  before), and the extra walking round corners rose 8,458 → 9,920, above its 95 % range (8,064–8,834). Both new
  give-ups start at the rule's first hand-off.
- **Speed (C-0):** the showcase canyon row fell from 55.3 to 51.4 projected ticks per second, below the floor of 54.
  The extra cost is the contact solver doing more work in that crowd, not the rule's own bookkeeping.

So the build was reverted, as the plan requires (S-H75), with its patches kept for a later decision; nothing was
tuned. The orchestrator will put the choice back to you (accept these two misses as well, or keep `D-H9` withheld);
trial SC (Amendment 26) waits on it. This file stays open until then.

## Follow-up question (orchestrator, 2026-12-07)

The landing you approved in (c) stopped on two of the bars you kept binding. Which way now?

- **(a) Accept both misses and land `D-H9`.** The patches apply unchanged and reproduce trial S. Costs: 2 new
  deadlocked walkers in 10,000 corner scenes, more walking round corners, and the showcase canyon at 51.4 projected
  ticks per second (your floor is 54; real time is 25). Trial SC then runs as planned.
- **(b) Keep `D-H9` withheld (default).** Trial SC does not run. B-294's trial K (Amendment 27) starts on today's
  `main` instead of waiting, with its base re-measured as its premise rule requires.
- **(c) Withhold it and plan a variant** that keeps the straight-wall gains without the new corner deadlocks and the
  extra solver work. It gets its own pre-registered trial; trial SC would then be re-based on it.

**Recommendation:** (c). The deadlocks are the failure that sank the first wall-bumping probe, and the speed floor is
yours. Meanwhile, trial K goes ahead under (b) or (c), since it changes target choice, not wall contact.

## Follow-up Answer

(c) Withhold `D-H9` and plan a variant that keeps the straight-wall gains without the new corner deadlocks and extra solver work (pre-registered trial; Trial SC re-based on it) — agreed (2026-12-16).
