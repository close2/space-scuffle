# Q0275: Accept two traced K-1 misses of the clean-room switch as known misses?

- **Asked:** 2026-12-21 (building agent `cleanroom-c8a2`, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 25 (a), (b))
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room pipeline becomes the default only if every pre-registered bar holds (Amendment 24 (d), K-1); misses
are allowed only under a question's default. WP-C8a's bar run found two new misses. Both were traced against the
JavaScript prototype (Amendment 25):

- **Validation seed 9,600,003, surround fill time summed over the set: 68.0 s against the bar 67.97 s.** One case
  decides it. Rust fills that surround to the prototype's level as fast as the prototype does (6.9 s; the prototype
  measures 6.0–8.1 s when its start positions are moved by a hair), then two more attackers join late from the
  standing rows (27 against 25). The meter measures the time to 90 % of the case's *own* peak, so the extra
  attackers push its fill time to 16.5 s.
- **Adversarial scene `t_mixed {}` with the P-2 terrain-radius arm: one unit reverses 7 times (cap 4).** In that arm
  the big units fit the gap exactly. The project admits exact fits (Amendment 17 (b)); the prototype does not and
  sends them round, so its figure measures another route. The run is identical to a `p23` case that the exact-fit
  bar X-1 already passes (all units arrive).

Options:

- **(a) Recommended:** accept both as known misses, like Q0264 (a) and Q0269 (a); the bars stay unchanged.
- **(b)** Hold the switch until the fill-time row is measured to the prototype's peak and the adversarial reference
  is re-recorded with exact fits admitted (a new prototype step).

## Answer

(a) (owner, 2026-12-21).

## Resolution

Carried out as (a): both misses are accepted as known and the bars are unchanged (plan `2026-12-20-cleanroom-movement` Amendment 25); Cleanroom became the default (`8931f8d3b`).
