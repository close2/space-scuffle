# Q0263: Judge P-3's "reversals and side flips ≤ 1.2× per family" by the noise-floor principle of Amendment 6 (a)?

- **Asked:** 2026-12-20 (branch `cleanroom-p23`, plan `2026-12-20-cleanroom-movement` Amendment 12 (a))
- **Blocking:** no
- **Default until answered:** (a). WP-C6 builds the P-3 locomotion (turn rate with `turn_before_move`,
  acceleration/deceleration with braking, B-92's lateral friction circle), and P-3's criterion 1 is read as in (a).

## Question

Prototype step P-3 measured the catalog's turn rates, acceleration and B-92's lateral-acceleration bound in the
JavaScript prototype against the pre-registered criteria of plan Amendment 12 (evidence §P-3). Every criterion passes on
the one-time test seed 9,700,004, on the adversarial list and on four of the five validation sets. Criterion 1
(reversals and side flips per family at most 1.2× the baseline, at most 0.05 per 1,000 unit-ticks where the baseline is
0) is missed on three low-count rows: development choke flips 0.06 → 0.10 and head-on 0.20 → 0.30 reversals; worker
choke flips 0 → 0.11 (two flips in 18,400 unit-ticks); validation 9,600,002 choke flips 0.06 → 0.07 (one flip). The
unchanged prototype with its start positions moved by 1/4096 of a unit (the method you accepted for Amendment 6 (a))
misses the same rows by as much or more: dev choke flips 0.13, worker choke flips 0.06, 9,600,002 choke flips 0.08,
plus three further rows. Summed over development and all validation sets, the bound changes every family by less than
1.2×.

- **(a) Recommended:** read criterion 1 like the Amendment 6 (a) bars: a family's ratio counts only where it is
  above the noise floor measured by the `eps` run on the same set, and family sums over the development and validation
  sets decide. P-3 then passes, and WP-C6 ports the three limits.
- **(b)** Keep criterion 1 strict. P-3 has failed it, and WP-C6 ports the limits only after a further prototype step
  that reduces side flips in head-on and choke scenes (for example a steering search over velocities reachable within
  one tick, the B-92 plan's recorded follow-up), with fresh criteria and the next test seed.

## Answer


(a) (owner, 2026-12-21).

## Resolution

Carried out as (a): WP-C6 ported the three limits into the Cleanroom locomotion, now the default movement (`e033a1f26`, default since `8931f8d3b`).
