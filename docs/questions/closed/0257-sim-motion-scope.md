# Q0257: The movement crate: move only the pure half of the movement code now?

- **Asked:** 2026-12-19
- **Blocking:** no
- **Default until answered:** (a), the pure half moves; the world-bound half stays in `sim_core`

## Question

You approved moving movement out of `sim_core` into its own crate (Q0256, proposal 2). The inventory in plan
[`2026-12-19-gate-boundary-and-sim-split`](../../plans/2026-12-19-gate-boundary-and-sim-split.md) §5 found that the
movement code (about 41,000 lines) is two halves:

- a **pure half** (about 16,400 lines: the contact solver, the Horizon passes and primitives, steering, contact,
  geometry, tuning, the movement rules) that uses no `SimWorld`, `Entity` or catalog; it can move as a pure,
  scripted move with byte-identical goldens;
- a **world-bound half** (about 25,000 lines: locomotion, the frontier, collisions, route groups, cliff jumps,
  flee, strafe) written as methods on `SimWorld`, whose types are stored inside `SimWorld`, `Entity`, the checksum
  and `SimCoreError`. Moving it below `sim_core` needs a redesign (a world-context trait or struct in place of
  `SimWorld`, and `MovementInvariant` untangled from the transport and production errors). That is a new subsystem
  design, not a move, and it would touch the files every Horizon trial edits.

Options:

- **(a)** Move the pure half now (crate `sim_motion`, between `sim_map` and `sim_core`); keep the world-bound half
  in `sim_core`, and plan its redesign only if a later need appears. **Default.**
- **(b)** Move the pure half now and plan the world-bound redesign as a separate full plan after the Horizon trials.
- **(c)** Do not split movement at all (the gate gain of a split is small; see the plan's §8 numbers).

## Answer


(a) Agreed (2026-12-21): move the pure half into `sim_motion`; the world-bound half stays in `sim_core`.

## Resolution

2026-12-21. Option (a), as answered: `sim_motion` takes the pure half of the movement code; the world-bound half stays
in `sim_core`. Recorded in plan [`2026-12-19-gate-boundary-and-sim-split`](../../plans/2026-12-19-gate-boundary-and-sim-split.md)
D-8 and §10. By the orchestrator's order, WP-M1 (the move script and dry run) is scheduled **after the clean-room
plan's WP-C8**. Closed.
