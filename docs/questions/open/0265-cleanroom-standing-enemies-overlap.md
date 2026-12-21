# Q0265: May two overlapping enemy units that are both standing still be pushed apart?

- **Asked:** 2026-12-20 (building agent cleanroom-wp7b, plan `docs/plans/2026-12-20-cleanroom-movement.md`
  Amendment 14, A14-2)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room pipeline's contact layer keeps the owner rule "enemies never push": a unit that is not moving is never
moved by an enemy, and since B-416 (fixed in the same round) that holds even when the moving enemy is held against a
wall. One case is left that the prototype resolves on purpose. When two enemy units **overlap and neither of them is
moving** (both idle, waiting or attacking in place, for example after one walked into the other and stopped, or after
both were placed overlapping), neither is pushing the other, but nothing would ever part them. The prototype then
separates them evenly, half each, and the Rust port does the same. No development or validation scene shows a
difference either way, because enemies rarely end up overlapping.

Options:

- **(a) Recommended:** keep the prototype's rule. Two standing, overlapping enemies separate evenly. Neither is
  pushing, and a permanent overlap would look like a bug.
- **(b)** Never move a standing unit because of an enemy, even then. The two stay overlapped until one of them moves.
- **(c)** Separate them, but only the unit that arrived last moves (this needs a new per-unit field).

## Answer

Owner (2026-12-21): try (c) first: the unit that arrived last backs out fully, and the unit already standing there is never moved. If (c) does not work out, (a) or (b) is acceptable; then add an item to the to-do list (`docs/milestone.md`, "Later") to investigate later.
