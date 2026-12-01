# Q0154: The corner fix's re-plan no longer zig-zags, but a third unit's ordinary dodge now crosses the test's 8° line. Ship it?

- **Asked:** 2026-11-28 (plan `2026-12-03-movement-work-on-solver`, WP-W2, Amendment 3)
- **Blocking:** no
- **Default until answered:** (b). WP-W2 is rebuilt with Amendment 3 and measured in full. It merges only if both
  marching-column tests are green under the reading you gave in Q0148 (a). If they are red only on another unit's
  own steering dodge, as planning measured, the package stops with all its figures before merging, and B-241 stays
  open.

## Background

This continues Q0148. You chose (a) there: the two marching-column tests judge each unit's **own** steering turns,
and contact bumps are judged across the 1,000-scene suite.

The ramp-corner fix (B-241) was rebuilt under that answer and stopped again. This time the unit's own step
zig-zagged:
- the rhino beetle at the west ramp top is pushed into the corner's safety margin;
- the fix makes it re-plan;
- the pathfinder's new route started with a 0.05-long step straight out from the corner, then turned about 90° on
  round it.

That first step is a pathfinder defect. A unit starting inside a corner's rounding margin was always sent radially
outward first. Amendment 3 fixes it in the pathfinder: such a unit leaves along the curve it is already on and
rounds the corner, with no step out. No constant is tuned. The fix is checked on constructed geometry, and every
route that starts outside a margin is unchanged.

**Planning measured it in a scratch build** (`~/scratch/w2-plan/`):
- the beetle's own zig-zag is gone in both tests: its proposals turn once, from −32° to −75°, and then change
  by under 6° a tick;
- both tests are still red, on a different marcher, unit 7, a few ticks later (tick 123 in one test, 124 in the
  other);
- unit 7 is acted on by neither fix: no re-plan and no new route;
- its own step dodges a neighbour, the ordinary steering of today's movement: 17° → 8° → −1° → 17°;
- the same dodge exists without Amendment 3 (17° → 7° → −3° → −7° → 18°), but there its one middle turn is 3.6°,
  under the test's 8° line;
- with the beetle walking on instead of standing, the timing shifts a little, and the dodge's turns become 9.1°,
  8.8° and 18°. That is a zig-zag by the test's rule.

Under the plan's rules (D-W2a), an own-step zig-zag from steering, on a unit the fix did not act on, is a bug in
today's movement. That means a bug row and a stop (G-1). The steering code is closed to changes by your Q0147 answer.

## Options

- **(a) Ship with Amendment 3, and judge steering dodges on uninvolved units across the 1,000 scenes.** Both tests
  still require **zero** own-step zig-zags of every unit that either fix acted on (re-plan or new route). An own-step
  zig-zag of a unit that neither fix touched is printed with its trace and judged by the 1,000-scene zig-zag figures,
  not worse than base, as Q0148 (a) did for contact bumps. The dodge is recorded as a steering bug row. Every other
  check binds: the depth limit, Hold Position, nudge and no-enemy-push, battles and held-out seeds.
- **(b) Keep the tests as they stand (default).** WP-W2 is built and measured with Amendment 3. It stops before
  merging if any own-step zig-zag remains. B-241 stays open, and WP-W3 goes on without it.
- **(c) Allow a single-cause steering fix** under charter §6 (the plan's §4.1 last bullet), traced on unit 7's dodge,
  as its own short note before WP-W2. This is solver-area work that Q0147 otherwise closed.

Recommendation: (a). The visible defect you reported, the beetle backing off the corner, is fixed at its two causes,
the held leg and the radial first step. What remains is a dodge that today's movement makes on its own, measured at
3.6° below the line without the fix and 0.8° above it with it. Option (a) still catches any zig-zag the fix itself
causes.

## Answer

- **Option (a): Ship WP-W2 with Amendment 3, and judge steering dodges on uninvolved units across the 1,000-scene suite.** Require zero own-step zig-zags for every unit acted on by either fix (re-plan or new route), log unit 7's uninvolved steering dodge as a bug row, and judge uninvolved steering dodges by the 1,000-scene zig-zag suite (not worse than base). All other checks (depth limit, Hold Position, nudge/enemy-push bounds, battles, held-out seeds) remain binding.

## Resolution

Applied: WP-W2 was rebuilt and measured under this answer (movement plan `2026-12-03-movement-work-on-solver`, Amendments 3 and 9). It stopped on G-5 for other causes (B-263, B-264, the route-and-aim term), and Q0159 (a) then paused WP-W2 on `Solver` and moved its mechanisms to Horizon (plan `2026-11-28-unified-crowd-horizon` WP16). The same reading applies there if Horizon's held-leg rule meets the two marching-column tests. Closed 2026-12-01 by the orchestrator.
