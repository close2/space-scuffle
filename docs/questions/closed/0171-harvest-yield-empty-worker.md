# Q0171: Does an empty worker on its way to a mineral yield at once to a queued order, or mine once first?

- **Asked:** 2026-12-03
- **Blocking:** no
- **Default until answered:** (a) it mines once: it gathers, returns, delivers, and then carries out the queued order

## Question

Bug B-284: orders queued (Shift) behind a worker's harvest never run in Space Scuffle. Plan
`docs/plans/2026-12-03-harvest-yields-to-queued-orders.md` fixes it: the harvest ends at the worker's next delivery
when an order is queued behind it. That settles a carrying worker (it delivers, then goes). One case is not settled by
the sources we have:

> A worker is **empty** and walking to its mineral field (or waiting in line at it). You Shift-click a point. Does it
> (a) first mine, return and deliver, then walk to the point, or (b) leave for the point at once?

- For (a): the sc2mapster wiki's Harvest page says "If a worker is ordered to do another task while it is mining, it
  will try to at least mine once before doing that task", and that a worker keeps harvesting "unless it is queued
  another order" (a secondary source).
- For (b): the 5.0.14 multiplayer data (`voidmulti` AbilData:1890–1901) marks the worker harvests' `ApproachResource`
  and `WaitAtResource` stages `Cancelable`. The data does not say whether "cancelable" covers a queued order, so this
  reading is uncertain.

If you can try it in StarCraft II (5.0.14 or close), the answer is one Shift-click on an empty worker walking to a
mineral field. Either answer is a one-line change in the plan (D-1) and two tests.

Recommendation: (a), the default, unless the game shows (b).

## Answer

(a) It mines once first — agreed. An empty worker walking to or waiting at a mineral field finishes one full gather-and-return cycle (mines, returns, delivers) and then executes the Shift-queued order, matching StarCraft II behaviour.

## Resolution

Answered (a) by the owner on 2026-12-03 (`cbe31a6c`). Built as the default in plan
`2026-12-03-harvest-yields-to-queued-orders` WP1 (merged in `448a0a29`). An empty worker gathers, returns and delivers
once, then carries out the queued order (`SimWorld::yields_to_queue`, `harvest_queue_tests`). Closed 2026-12-03 by the
orchestrator.
