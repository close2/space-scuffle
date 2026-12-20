# Q0256: Would splitting the game into parts speed up development?

- **Asked:** 2026-12-19 (by the owner, in chat)
- **Blocking:** no
- **Default until answered:** none needed (the owner asked and answered in the same session)

## Question

The owner asked whether splitting the game into parts would speed up development. The orchestrator's analysis: the
crates are already layered (charter §5) and `cargo gate` already selects tests by changed path. The real costs are
the 4–5 h package gates on one shared host behind one lock (addressed separately by Q0252: batch gates, lock
priority, `full_only` targets), and the fact that any `sim_core` change counts as touching the client, so client and
GPU suites re-run even when nothing the client sees has changed. Three proposals were put to the owner:

1. **Boundary-stable skip:** when a change to the simulation crates leaves the simulation→client boundary unchanged
   (the public API of the boundary types, and the golden replay and snapshot outputs byte-identical), the gate does
   not re-run the `client`, `asset_baker` and `client_diagnostics` suites that only the simulation change selected.
2. **Movement crate:** move movement (the Horizon pipeline, steering, the contact solver) out of `sim_core` into its
   own layer crate, as a pure move with byte-identical goldens, timed so that the Horizon trials in flight are not
   broken.
3. **Presentation out of the simulation:** audit the simulation crates for presentation-only code and move what can
   move without breaking charter §3.2.

## Answer

Yes to all 3 (owner, 2026-12-19, in chat; copied here by the planning agent `plan-gate-boundary`).

## Resolution

Planned in [`docs/plans/2026-12-19-gate-boundary-and-sim-split.md`](../../plans/2026-12-19-gate-boundary-and-sim-split.md)
(branch `plan-gate-boundary`, 2026-12-19): proposal 1 is WP-B1–WP-B4, proposal 2 is WP-M1–WP-M3 (crate
`sim_motion`), and proposal 3 is the audit in §6 and WP-P1. The audit and inventory raised two follow-up owner
questions with defaults: Q0257 (the movement crate takes the pure half of the movement code first) and Q0258
(presentation-only catalog fields stay in the authoritative catalog files).
