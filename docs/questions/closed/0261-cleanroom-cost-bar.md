# Q0261: What cost bar must the clean-room movement pipeline meet before it becomes the default?

- **Asked:** 2026-12-20 (planning agent, plan `docs/plans/2026-12-20-cleanroom-movement.md` §10, §15)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room movement design ([Q0260](../closed/0260-cleanroom-movement.md)) is ported to Rust as a new pipeline,
`Cleanroom`, beside today's `Horizon`, and becomes the default in the plan's WP-C8 once its bars pass. Charter §3.1
requires every throughput scenario (`cargo bench -p sim_core --bench throughput`) to run at least in real time,
25 ticks per second. The earlier contact solver had an owner bar on top ([Q0093](../closed/0093-contact-solver-cost-bar.md) (c): at most +60 %
instructions over the pipeline it replaced and at least 50 ticks per second). The design estimates 1.6–2.8 ms per
tick at 400 units plus 0.2–0.4 ms for the melee engagement field (its §8), i.e. comfortably faster than real time,
but it adds route fields that the current pipeline does not build.

Options:

- **(a) Recommended:** instructions at most `Horizon`'s + 25 % on every throughput row, and at least 50 ticks per
  second on the 400-unit rows.
- **(b)** The charter floor only (25 ticks per second on every row).
- **(c)** Stricter: no more instructions than `Horizon` on any row.

## Answer


(b) The charter floor only (25 ticks per second on every row) (owner, 2026-12-21). If the measured results are worse than (a) would have allowed (instructions above `Horizon`'s + 25 % on any row, or under 50 ticks per second on a 400-unit row), re-ask this question with the actual results before `Cleanroom` becomes the default.

## Resolution

2026-12-21. Option (b), as answered: the charter floor only (25 ticks/s on every row of the throughput bench).
Recorded in plan [`2026-12-20-cleanroom-movement`](../../plans/2026-12-20-cleanroom-movement.md) §15 (decision), §9's
bars and stop rule S-C4. The owner's condition is kept: WP-C8 records instructions against `Horizon` and ticks/s on
the 400-unit rows, and if either is worse than (a) would have allowed (instructions above `Horizon`'s + 25 % on any
row, or under 50 ticks/s on a 400-unit row) it files a new question with the actual results, and `Cleanroom` does not
become the default until that is answered. Closed.
