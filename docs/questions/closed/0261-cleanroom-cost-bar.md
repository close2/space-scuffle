# Q0261: What cost bar must the clean-room movement pipeline meet before it becomes the default?

- **Asked:** 2026-12-20 (planning agent, plan `docs/plans/2026-12-20-cleanroom-movement.md` §10, §15)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room movement design ([Q0260](0260-cleanroom-movement.md)) is ported to Rust as a new pipeline,
`Cleanroom`, beside today's `Horizon`, and becomes the default in the plan's WP-C8 once its bars pass. Charter §3.1
requires every throughput scenario (`cargo bench -p sim_core --bench throughput`) to run at least in real time,
25 ticks per second. The earlier contact solver had an owner bar on top ([Q0093](0093-contact-solver-cost-bar.md) (c): at most +60 %
instructions over the pipeline it replaced and at least 50 ticks per second). The design estimates 1.6–2.8 ms per
tick at 400 units plus 0.2–0.4 ms for the melee engagement field (its §8), i.e. comfortably faster than real time,
but it adds route fields that the current pipeline does not build.

Options:

- **(a) Recommended:** instructions at most `Horizon`'s + 25 % on every throughput row, and at least 50 ticks per
  second on the 400-unit rows.
- **(b)** The charter floor only (25 ticks per second on every row).
- **(c)** Stricter: no more instructions than `Horizon` on any row.

Measurement (2026-12-21, plan Amendment 19 (h), WP-C7c): after the cost round, every throughput row meets (a); the
128×128 battle costs 1.09× `Horizon`'s instructions (1.51× before), so (c) would fail on that row alone. The rows are
measured again after WP-C6b and WP-C7b.

## Answer


(b) The charter floor only (25 ticks per second on every row) (owner, 2026-12-21). If the measured results are worse than (a) would have allowed (instructions above `Horizon`'s + 25 % on any row, or under 50 ticks per second on a 400-unit row), re-ask this question with the actual results before `Cleanroom` becomes the default.

Measurement (2026-12-21, plan Amendment 24 (e), WP-C8a, merged tree `1e6db9b5`; evidence §15.2): every row meets (a)
except 64², 12 spawner units (1.44×), whose hot spot is route-field builds for spawned units; it gets one more cost
round. A structure placed in an army's path (the wall-distance rebuild of A14-7) costs one tick of 71–117 ms on a
128² map and 230–248 ms on 256² under `Cleanroom` (`Horizon`: 80–90 ms and 54–87 ms; loaded host), against a 40 ms
tick budget; the default (a) does not bound such single-tick spikes.

Deferred (owner, 2026-12-21): put it on the to-do list (`docs/milestone.md`, "Later") and do not look at it now. The open items are the 64², 12-spawner row at 1.44× `Horizon`'s instructions and the single-tick spike when a structure is placed in an army's path (71–117 ms on 128², 230–248 ms on 256², against a 40 ms tick).

## Resolution

Carried out (2026-12-22): the charter floor is the only bar; every row met it at the switch (lowest 36 ticks per second,
`DESIGN.md` §5). The comparison with `Horizon` ended with that code's deletion (WP-C10), and the two costs the owner
deferred are in [`docs/milestone.md`](../../milestone.md), "Later". Branch `horizon-removal`.
