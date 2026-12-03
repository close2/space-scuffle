# Q0146: Should units also keep off the cut corners of square cliffs (B-250)?

- **Asked:** 2026-12-02
- **Blocking:** no
- **Default until answered:** (a) only diagonals are clipped; B-250 stays open

## Question

Following your answer to Q0139, plan `docs/plans/2026-12-02-diagonal-cliff-walkability.md` clips the walkable ground of 45°
diagonal cliffs to the drawn line, so no unit floats there. The same kind of overhang exists, smaller, at every
outer corner of a square plateau (B-250): the drawing trims each such corner with a short 45° cut (one eighth of
the cell), and a small unit standing right in the corner is drawn hanging 2.84 world units over the cut (5.84 on a
two-level corner). Both maps have these corners (20 on default_arena).

## Options

- **(a) Leave square corners as they are (default).** Only diagonals are clipped. B-250 stays an open presentation
  bug.
- **(b) Clip the corners in the simulation too**, the same mechanism: units keep their radius from the short 45°
  line, so they stop about 0.09 cells earlier in a corner. This changes movement near every plateau corner, so
  battles on default_arena (the golden replays) move; it would get its own package after the diagonal one.
- **(c) Draw square corners sharp instead** (no 45° trim on convex corners). No simulation change; plateaus get hard
  right-angled corners.

Recommendation: (b), since it is the rule you chose for diagonals applied to the remaining case, after the diagonal
package has landed; (c) if you prefer to keep movement untouched.

## Answer

- **Option (b): Clip convex square plateau corners in the simulation too** (using the same mechanism as diagonal cliffs, in its own follow-up package after the diagonal-cliff package lands), so units stop ~`0.09` cells earlier at a bevelled corner and never float over the drop. Keeps beveled plateau corners and aligns simulation and rendered cliff edges everywhere (updating `default_arena` golden replays as needed).

## Resolution

Built as the owner answered: plan [`2026-12-02-diagonal-cliff-walkability`](../../plans/2026-12-02-diagonal-cliff-walkability.md)
Amendments 3 and 4 bevel every convex plateau corner in the simulation along the drawn 45° toe (WP4a `e6757e5e`; WP4b
on branch `b250-wp4b`: `b401a63f`, `11661fca`, `31d8bf8c`, `60c0640e`). The navigation mesh walls the toe and blocks the
triangle beyond it, the clearance field, the traversal predicate, the swept-body test and placement follow. A unit now
stands at least its radius behind the drawn toe (radius 0.3125: 0.3135, was 0.0898), so none is drawn over the drop.
The bevelled look is unchanged, and the `default_arena` golden replays were re-recorded for the checksum only (schema
74, provisional): no golden replay's behaviour moved. The map's own corners stay bevelled, as you answered in
[Q0172](0172-map-corner-bevels.md) (a). Bug B-250 is fixed. One pathfinder defect the bevels expose (B-286, the plan's
evidence §13 and Amendment 5) is recorded and fixed separately.
