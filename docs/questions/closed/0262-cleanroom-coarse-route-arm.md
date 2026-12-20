# Q0262: Which coarse route level should the clean-room movement port, now that neither prototype arm met every criterion?

- **Asked:** 2026-12-20 (prototyping agent, plan `docs/plans/2026-12-20-cleanroom-movement.md` §6 row P-1, Amendment 2)
- **Blocking:** no (WP-C3, the field layer, does not depend on it; only WP-C4 does)
- **Default until answered:** (a)

## Question

Before porting, the plan prototyped two ways to keep route fields small on large maps
(evidence `docs/evidence/2026-12-20-cleanroom-movement.md` §P-1):

- **arm (a)**: a corridor made of navmesh triangles (the kind of mesh the game already has);
- **arm (b)**: a corridor made of 4×4-unit tiles joined by portals.

The rules were written down before any run. Each arm had to pass four criteria. If neither arm passed all four, or both
did, the rule picked arm (a).

| Criterion (400 units on a 256×256 map) | arm (a) | arm (b) |
|---|---|---|
| 1. Route work per order ≤ 10 % of a whole-map field | **fails: 51 %** (open-ground triangles are huge) | passes: 7.7 % |
| 2. No tick goes over the work budget | passes | passes |
| 3. Existing test scenes stay within their tolerances | **fails** (6 rows) | **fails** (6 rows) |
| 4. Routes no more than 5 % longer than the whole-map field's | passes (0.993) | passes (0.995) |

Criterion 3 fails for both arms, and also for a control run that has no corridor at all. The cause is shared: one
route field per group instead of one per unit. So criterion 3 does not separate the two arms. By the written rule, the
result is arm (a), even though arm (b) did better on every criterion where the two differ.

Options:

- **(a)** Follow the rule as written: port arm (a). WP-C4 will need its own fix for the corridor size (for example,
  limiting the field to a band around the channel), which has not been prototyped.
- **(b) Recommended:** Port arm (b), the tile portal graph. It passes criteria 1, 2 and 4, and its criterion-3 failures are
  the shared group-field cost, also seen in the control. The group-field cost (choke flow, firing reversals) becomes a
  WP-C3/WP-C4 item with its own bars.
- **(c)** Change nothing now: run a prototype step P-1b. It would re-register criterion 3 against the group-field
  control and try a fix for the group-field cost first.

## Answer

## Owner instruction (2026-12-20, chat; recorded by the orchestrator)

"Don't prototype or change anything now, but describe all problems in a markdown file for the other agent, which
will take a look." The problems are written up for the clean-room design's author in
`/scratch/spacescuffle/movement-cleanroom/FEEDBACK-FROM-SPACE-SCUFFLE.md` (group-field spread, mesh corridor size,
unmentioned costs, the prototype arc-merge bug, open choices). Until that review comes back: no P-1b, no WP-C4, and
no arm is chosen; the default (a) is suspended. Answer here when the review is in.

## Answer (owner, 2026-12-20, chat)

**(b), the tile portal graph.** The design's author answered the feedback in
[`REPLY-TO-SPACE-SCUFFLE.md`](../../research/movement-cleanroom/REPLY-TO-SPACE-SCUFFLE.md) §1b ("Agreed. The design
specifies tiles (§3.1), not a mesh; port arm (b)."), and the owner accepted that reply: "please read
REPLY-TO-SPACE-SCUFFLE.md from the other agent. loosening the checks as specified is accepted by me."

## Resolution

2026-12-20, branch `cleanroom-reply`, plan `docs/plans/2026-12-20-cleanroom-movement.md` **Amendment 6**: arm (b) is
the route form; WP-C4 ports the 16×16-cell tile portal graph per radius class with dirty-tile repair. Component labels
come from the portal graph (per-tile regions, union–find over portal nodes, dirty-tile relabel), prototyped first as
step P-1c. Criterion 3's failures were the group field's cost, which the author measured as choke flow −2.4 % in total
and accepted; the §9.4 reference column is re-recorded from the current prototype (`groupField: true`) and the bars
are replaced (Q0260 addendum).
