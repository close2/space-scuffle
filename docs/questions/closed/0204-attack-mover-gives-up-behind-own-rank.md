# Q0204: Should an attack-mover stuck behind its own firing rank give its order up, or keep waiting?

- **Asked:** 2026-12-09 (plan [`2026-11-28-unified-crowd-horizon`](../../plans/2026-11-28-unified-crowd-horizon.md) Amendment 35, §39.12)
- **Blocking:** no. Trial W′ (rule `D-H16′`) keeps today's behaviour meanwhile.
- **Default until answered:** (a).

## Question

An attack-moving unit sometimes reaches its own side's firing line and cannot get past: the friends ahead are
standing and shooting, and there is no gap. Today (rule `D-B304′`, and the planned `D-H16′`) it stands still behind
them, and after 250 stalled ticks (10 seconds) it gives its attack-move order up and stands idle where it is. It still
fights anything that comes into its own range, but it no longer walks on when the line moves forward or its target dies.

- **(a) Keep giving the order up after 10 seconds (default).** This is how the game behaves today; nothing changes.
- **(b) Keep waiting.** Count the ticks spent behind a friend that is holding its ground as queued, not stalled, so
  the unit keeps its order and walks on once the rank moves or its target dies. This would be its own rule and its
  own measured trial.

**Recommendation:** (a) for now. (b) is closer to how StarCraft II players expect a blob to flow forward, but it is a
separate behaviour change and needs its own trial.

## Answer


(b) Keep waiting — count ticks spent behind a holding friend as queued rather than stalled so the unit keeps its attack-move order and flows forward once the rank moves (new rule + measured trial) — agreed (2026-12-16).

## Resolution

Planned as plan [`2026-11-28-unified-crowd-horizon`](../../plans/2026-11-28-unified-crowd-horizon.md) Amendment 52
(§56): rule `D-H26` clause 1 queues a `Horizon` attack-move walk that waits behind a friend it may not push, in one
pre-registered trial (trial Q, `WP104`–`WP105`) together with B-377's fix (clause 2). The trace found that the
existing queue for attack-move walks (D-4, Q0089) never runs under `Horizon` (§56.1). (Design agent, 2026-12-16.)
