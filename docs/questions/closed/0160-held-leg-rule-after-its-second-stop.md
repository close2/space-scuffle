# Q0160: The ramp-corner fix stopped a second time. Continue it after the route-following rework, and judge re-routed units' zig-zags by their cause?

- **Asked:** 2026-11-30 (plan `2026-12-03-movement-work-on-solver`, WP-W2, Amendment 9)
- **Blocking:** no
- **Default until answered:** (b). WP-W2 ends under the plan's rule G-4 ("a second failure ends the package"), and
  B-241 (the beetle backing off the west ramp corner) stays open. The work found along the way goes on: WP-K (B-263)
  starts now, and WP-W3 (route following along arcs, B-242) goes on as planned. Nothing of the held-leg rule is built
  again.

## Background

This continues Q0148 and Q0154. Under your Q0154 (a) answer, the corner fix was rebuilt and passed every development
check. It then stopped on its held-out seeds: the harness's reversal count rose in two of the 13 crowd families,
"corner" (+0.09 per scene) and "gap" (+0.12), where the development seeds showed nothing beyond noise. Under the plan's
own rules that is a stop, and since it is the fix's second one, the package ends.

The two worst held-out scenes were traced to the tick. What the traces and 1,000 development scenes per family show:

- **The fix re-routes correctly.** When a unit's leg cuts a corner, the new route rounds it. No traced re-route was
  wrong.
- **A re-routed unit then meets the steering's own defects.** In the corner scene the new route points unit 8 across
  a friend walking in front of it. The side rule (the part of steering that picks a side to pass a body on) then
  flips the unit's step backward and forward every tick for 11 ticks (new bug B-264). In the gap scene, a unit queued
  before a narrow gap flips between neighbours as its "earliest threat" changes almost every tick. That is the known
  B-260. Your Q0147 answer closed the side rule to changes.
- **Some of the zig-zag is the route following itself.** A unit that follows a freshly planned curve round a corner
  aims at its points one by one and turns sharply as each is handed off. That is B-242, which the next package, WP-W3,
  replaces with following the whole arc. Re-routing mid-curve makes these hand-offs more frequent.
- **Over all units, the fix adds about 10 % own-step zig-zags in those two families** (by the marching tests' 8°
  rule), and 42 % to 54 % more route searches. The zig-zags the route and the aim make, with no side rule
  involved, rise most (+16 % and +31 %). The side rule's own rise less (+9 % and +7 %).
- **A defect of today's movement was found too, B-263.** The route check asks the true map, but the route planner asks
  only what the player has seen. A route through an enemy building nobody has seen yet is therefore dropped and
  planned again unchanged, every tick. In the benchmark with 12 enemy buildings this is 22 % of today's cost. The fix
  made it worse: that benchmark rose 31 %. Fixing it is an ordinary bug fix (package WP-K), and it needs no decision.

Your Q0154 (a) answer requires **zero** own-step zig-zags for every unit the fix acts on. The fix acts on about 5,600
units in 1,000 scenes of each family. With the side rule closed, every re-routed unit that walks into a crowd can
inherit the side rule's zig-zags. So, read literally, no version of this fix can pass on today's movement.

## Options

- **(a) Continue as WP-W2b, after WP-K and WP-W3 have merged, and judge a re-routed unit's zig-zag by its cause.**
  - Zero tolerance stays for zig-zags made by the route or the aim, on units the fix re-routed, from the re-route
    until the unit's next route.
  - Zig-zags that the side rule makes on those units are printed with their bug rows (B-260, B-264). They are judged
    over the 1,000 scenes, not worse than today, as Q0154 (a) already does for uninvolved units.
  - The fix gets fresh held-out seeds (HF), registered now, and no further amendment: its first failure ends it.
- **(b) End it here (default).** B-241 stays open until a side-rule fix is allowed. WP-K and WP-W3 go on.
- **(c) Continue, but keep zero tolerance for every zig-zag of a re-routed unit, whatever its cause.** In practice
  this waits for a side-rule fix, which Q0147 closed, so it behaves like (b) and keeps the door open.

**Recommendation: (a).** The re-route itself is right. Separating the route's own zig-zags (zero allowed) from the
side rule's (judged as for every other unit) is the same split you made in Q0148 and Q0154. Building on WP-W3 first
removes the part of the zig-zag the route following causes.

## Answer

Not answered; superseded by Q0159 (a) (2026-11-30).

## Resolution

Q0159 (a) moves the shipped movement to Horizon, so WP-W2b on `Solver` is not built (movement plan Amendment 9, W2b-1). The held-leg rule is reconsidered on Horizon in its plan's WP16, after WP-K, with Amendment 9's diagnosis (B-263, B-264, the route-and-aim term) as input. Closed 2026-11-30 by the orchestrator.
