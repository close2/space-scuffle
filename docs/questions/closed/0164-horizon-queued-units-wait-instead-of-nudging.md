# Q0164: Under Horizon, queued ranged units behind a settled friend wait rather than nudge it. Keep that?

- **Asked:** 2026-12-02 (plan `2026-11-28-unified-crowd-horizon`, Amendment 11 §15.1 item 9; fourth independent review, note N4)
- **Blocking:** no
- **Default until answered:** (a). Horizon keeps the behaviour, recorded as a minor deviation, and goes on to its final check.

## Background

Your rule of 2026-11-29: allies may nudge an attacking unit, but only within its weapon band; Hold Position units never move; enemies never push.

In the harness scene `deep-queue`, a deep column of ranged attackers queues behind a full engagement ring. Under Horizon, a queued unit that can only reach a corner pocket held shut by a friend already firing there does not walk into that pocket (rule `D-H7h`). It waits in the queue.

- **Effect:** "stuck with room" unit-ticks in `deep-queue` are 5.6 times `Solver`'s (122,077 against 21,968 on 1,000 development scenes). Every such tick was classified as a zero-clearance slot or a corner slot behind a settled, in-band friend. No unit stalls with an open slot it could reach without pushing anyone.
- **What Horizon gains:** in the same family it knows the answer in 724 scenes against `Solver`'s 490, gives up 0 times, and two moving friends overlap at most 0.135 of their radii (`Solver` 0.190).
- **Why ask:** your rule *allows* the queued unit to nudge the settled friend within its band to make room. Horizon does not use that allowance, so it allows less than your rule. That is a smaller freedom than we were given, which the charter says the owner should confirm.

## Options

- **(a) Keep it (default).** Queued units wait rather than nudge; recorded as a minor deviation. Revisit after Horizon merges if you see it in play.
- **(b) Use the allowance.** A follow-up package lets a queued unit nudge a settled friend within its band to open a pocket. Planned after Horizon merges, on development seeds, with its own acceptance.
- **(c) Something else.**

**Recommendation: (a).** The waiting units are in a real queue, not stuck, and nudging firing units inside a dense column risks the overlap and zig-zag rows that Horizon has just fixed.

## Answer

(a) Keep it — agreed. The 2026-11-29 rule is a permission, not a requirement to shove settled firing allies; waiting in queue avoids oscillation and overlap regressions in dense ranged columns. Record as a minor deviation and revisit only if it is noticeable in real play.

## Resolution

Applied as option (a): Horizon's queued ranged units keep waiting behind a settled, in-band friend; recorded as a minor deviation (M3/M3b, plan `2026-11-28-unified-crowd-horizon` §15.1 item 9), to revisit only if noticeable in real play. Closed 2026-12-02 by the orchestrator.
