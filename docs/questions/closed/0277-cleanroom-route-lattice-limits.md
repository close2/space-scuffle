# Q0277: Two limits of the clean-room route found by WP-C8c: fix them before the switch, or record them?

- **Asked:** 2026-12-21 (building agent `cleanroom-c8c`, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 24 (C8c))
- **Blocking:** no
- **Default until answered:** (a)

## Question

WP-C8c measured the nine navmesh route rows of `DESIGN.md` §4 on the clean-room route, the route that WP-C8 makes
the default (evidence `docs/evidence/2026-12-20-cleanroom-movement.md` §C8c). Every request of the rows' layout
corpus whose unit fits is reached; seven rows close. The measurement found two differences from the shortest route
that 5.0.14's pathing takes:

1. **B-439, exact fits of odd width.** The clean-room route's wall distances live on a quarter-cell lattice. A
   straight gap exactly as wide as a unit (2 × its radius) whose width is an odd number of quarter cells, such as
   0.75 for a radius-0.375 unit or 1.25 for 0.625, has no lattice point in its middle. The route therefore treats
   the far side as unreachable and stops the unit short. The same holds for the narrowest such gap of every shipped
   radius whose diameter is not a multiple of half a cell. Map cells make only whole-cell gaps, so this happens only
   beside a structure's contour (a wall-off, a gap between buildings). The current pathing (`Horizon`) routes
   through all of them. The project's rule is "exact fits pass" (plan Amendment 17 (b)).
2. **Longer routes (B-149 and B-154 restated).** On the same corpus, 95.5 % of the clean-room routes are within 1 % of
   the exact shortest route; the worst is 7.7 % longer. The navmesh reaches 99.7 %, worst 1.9 %. The excess comes
   from the design's wall-proximity cost, which the owner accepted with the clean-room design (CR-§3.1, Q0260): a
   route keeps a margin from walls and does not hug every corner. Seven units ahead of each unit, its aim is pulled
   straight.

Options:

- **(a) Recommended:** treat B-439 as a bug and fix it before the switch, in Amendment 25's round or as WP-C8e:
  "exact fits pass" is the project's rule for every pipeline. Record item 2 as a minor deviation of the accepted
  design, with its figures, in the B-149 and B-154 rows. Do not block the switch on it.
- **(b)** Record both as deviations and switch with B-439 open. Units then go round, or stop at, odd-width exact
  gaps beside structures.
- **(c)** Fix both before the switch. Item 2 would need a route rule that hugs walls, which the accepted design does
  not have: a new prototype step.

## Answer

(a) (owner, 2026-12-21).

## Resolution

Carried out as (a) (2026-12-21, branches `cleanroom-b439` and `cleanroom-int`): B-439 is fixed (exact fits pass at every
radius), and the longer routes are recorded with their figures in the B-149 and B-154 rows of `DESIGN.md` §4. The old
pathing this question compares with was deleted on 2026-12-22 (WP-C10, branch `horizon-removal`).
