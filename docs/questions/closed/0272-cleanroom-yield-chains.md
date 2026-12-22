# Q0272: How should the clean-room yield end, now that ending it without memory breaks a surround case?

- **Asked:** 2026-12-21 (building agent `cleanroom-wp15`, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 22)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room pipeline (not the default) breaks a deadlock between two friendly units in a gap they fit exactly
(B-414): after a second of standoff, the unit without precedence waits and lets the other through. In the 400-unit
choke scene this rule made the worst unit reverse 24 times, against 13 without it (B-425). Two causes were traced:

1. Units in a queue yielded to the friend ahead of them, although that friend was not blocked by them. This is fixed:
   a yield now begins only when each unit blocks the other. All other scene sets are unchanged.
2. A waiting unit keeps waiting for any friend of precedence that passes and blocks it, not only for the one it
   yielded to. In the choke scene one unit waited 78 ticks behind eleven different passers and was pushed back and
   forth in the crush (30 reversals, 28 of them while waiting). With fix 1 alone the choke reads worst 30, overlap 0.889.

A second round ended the wait as soon as the original standoff ended, without storing which friend it was. The choke
improved (worst 24, overlap 0.634), but in one validation surround scene 7 units were still moving at the end
(the limit is 2; before, 1). Under the pre-registered rule that round was reverted.

The clean fix is for the waiting unit to remember the friend it yields to. That adds hashed state (a checksum schema
step), so it needs its own plan step.

Options:

- **(a) Recommended:** keep fix 1 (no other scene moves), keep B-425 open, and plan a yield that remembers its friend
  as a schema step before WP-C8.
- **(b)** Keep fix 1 and also restore round 2 (the choke improves, one validation surround case misses its
  still-moving cap).
- **(c)** Revert fix 1 as well, back to the scene's earlier figures (worst 24, overlap 0.857), and leave B-425 to WP-C8.

## Answer

(a) (owner, 2026-12-21).

## Resolution

Carried out as (a): the queue fix is kept and a yield now remembers its friend (`63c2d55d8`).
