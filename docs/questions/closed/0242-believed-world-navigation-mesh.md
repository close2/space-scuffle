# Q0242: Plan a believed-world navigation mesh, or keep B-258 and B-397 open as named residuals?

- **Asked:** 2026-12-17
- **Blocking:** no
- **Default until answered:** (b) — B-258 and B-397 stay open as named residuals; no fourth clamp attempt.

## Question

Units pathfind under partial knowledge on one mesh built over every structure, with unknown structures' corners
left as "free" vertices that bound nothing. Three plans have patched the radius funnel around those vertices
(clamps, arc rules, near exits). Plan `docs/plans/2026-12-17-b258-clamp-far-exit.md` shows the remaining two defects
cannot be fixed by another clamp rule: a rule strict enough to fix B-258 makes a golden route fall back, and the
gate family (B-397, a route 1.56 % longer than it should be at an exact-fit gate) comes from the pull, not the
clamp. Both are rare (constructed exact-fit cases and about one sweep case in 100,000) and neither produces an
illegal route in the shipped corpora.

Options:
- **(a) Plan a believed-world mesh:** each knowledge state routes on a mesh built over the obstacles it knows
  (incremental constraint insertion and removal, cached by knowledge version), as the standard literature does
  (Demyen and Buro; Kallmann). It removes free vertices and the patches around them, and fixes both bugs by
  construction. A large subsystem plan; it moves every partial-knowledge golden route.
- **(b) Keep both open as named residuals** (recommended for now): no further work until partial-knowledge routing
  shows a visible problem in play.

## Answer

(b) Keep B-258 and B-397 open as named residuals (2026-12-18).


## Resolution

(b) is carried out as the default already recorded in plan
[`2026-12-17-b258-clamp-far-exit`](../../plans/2026-12-17-b258-clamp-far-exit.md) §5: B-258 and B-397 stay open in
`DESIGN.md` §4 as named residuals, and no fourth clamp attempt is made. No believed-world mesh plan is written; it is
reopened only if partial-knowledge routing shows a visible problem in play. Closed 2026-12-19 (branch `q-close-1219`).
