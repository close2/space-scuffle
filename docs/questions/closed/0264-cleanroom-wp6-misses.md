# Q0264: Accept clean-room WP-C6 with its three recorded misses?

- **Asked:** 2026-12-21 (branch `cleanroom-wp8`, plan `2026-12-20-cleanroom-movement` Amendment 13 (b), evidence §5)
- **Blocking:** no
- **Default until answered:** (a). WP-C6 lands with the next batch as built; `Cleanroom` stays a non-default
  pipeline, and the three items below are carried as inputs of WP-C7 / WP-C8.

## Question

WP-C6 put the catalog's locomotion under the clean-room pipeline: B-92's lateral friction circle (with its catalog
field `lateral_acceleration` from the B-92 plan's census), acceleration and deceleration with braking, the
`turn_before_move` gate, Follow, and the terrain/collision radius split. Measured against criteria pre-registered
before any result (Amendment 13 (a)), reversals and side flips, completions, every movement bar and the one-time test
seed 9,700,005 pass. Three items miss:

1. **Worker choke slower:** 40 worker-type units (5.0.14 SCV acceleration, 2.5 → 0.00784 per tick²) take 1.168× the
   ticks of instant acceleration through a choke; the bar was 1.15× (the prototype paid 1.04×).
2. **One adversarial worst unit:** in a crossing scene with Ultralisk-like brutes, one brute reverses 5 times (cap 4).
   Switching its `turn_before_move` off removes it: the brute stands to turn while crossing units shove it.
3. **Exact-fit gaps (bug B-414):** a big body whose terrain radius exactly equals half a gap's width is routed through
   and can stall there (2–3 of 4 stuck after 48 s). The pre-registered gap cases turned out to be exact fits in the
   simulation's quarter-cell walls; clear fits and clear misfits behave correctly and are pinned by tests.

- **(a) Recommended:** accept. The limits are 5.0.14's data, the misses are small and traced, `Cleanroom` is not the
  default, and WP-C8 must restate every battle with traces anyway. B-414 is fixed in a later clean-room round.
- **(b)** Hold WP-C6 back from the batch until a further round brings the worker choke within 1.15×, the brute case
  within its cap, and B-414 fixed, with fresh criteria and the next test seed (9,700,006).

## Answer

(a) (owner, 2026-12-21).

## Resolution

Carried out as (a): WP-C6 landed as built and the two remaining misses stay recorded in plan `2026-12-20-cleanroom-movement`; B-414 was fixed afterwards (`324f03430`).
