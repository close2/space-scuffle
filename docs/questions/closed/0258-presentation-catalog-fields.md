# Q0258: Should presentation-only catalog fields move out of the game catalog files?

- **Asked:** 2026-12-19
- **Blocking:** no
- **Default until answered:** (a), the fields stay where they are

## Question

You approved moving presentation-only code out of the simulation (Q0256, proposal 3). The audit in plan
[`2026-12-19-gate-boundary-and-sim-split`](../../plans/2026-12-19-gate-boundary-and-sim-split.md) §6 found that the
simulation already publishes everything the client draws through `RenderSnapshot` and `PlayerView`, and that
almost nothing presentation-only can leave the simulation crates without a checksum change or new hooks into
private combat code. One owner-visible option remains: the catalog files in `assets/catalog/` carry some fields that
only the client reads, next to the game data (unit and upgrade `display_name`, faction `display_name` and
`accent_srgb`, the raised-body `PillarLook`/`MuzzleLook` look data, `silhouette` overrides).

- **(a)** Keep them in the catalog files you edit today. A rename or colour change stays one edit in one file.
  **Default.**
- **(b)** Move them to a separate presentation catalog (for example `assets/catalog/presentation.ron`), read by the
  client and the baker only. A rename or colour change would then no longer count as a simulation data change for
  the gate, but every new unit needs an entry in two files.

## Answer


(a) Agreed (2026-12-21): the presentation fields stay in the catalog files.

## Resolution

2026-12-21. Option (a), as answered: the presentation fields (`display_name`, `accent_srgb`, `PillarLook`,
`MuzzleLook`, `silhouette`) stay in the catalog files `assets/catalog/*.ron`; no `presentation.ron`. Recorded in plan
[`2026-12-19-gate-boundary-and-sim-split`](../../plans/2026-12-19-gate-boundary-and-sim-split.md) §10 and the §6.1 table row. Closed.
