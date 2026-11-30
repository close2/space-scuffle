# Q0159: When the fixed Horizon passes its review, does it replace `Solver` as the shipped movement?

- **Asked:** 2026-11-30
- **Blocking:** no
- **Default until answered:** (a) — Horizon ships, `Solver` stays selectable; WP-W2's route rules are carried onto
  Horizon.

## Question

You asked (2026-11-30) to fix `unified-crowd-horizon`. The fix is planned on our branch `horizon-fix` (cut from
`3cc363b0`; plan `2026-11-28-unified-crowd-horizon`, Amendment 7, WP13–WP20): merge `main` (schema 70), a target
commitment rule for the zergling target churn (the last review's blocker), queue completion, charter remnants,
records, and acceptance on fresh registered seeds, then a fourth independent review.

Planning measured (development seeds): Horizon clears most crowd-contact rules `Solver` fails (attackers pushed out
of band 0, enemy pushes −88 %, friendly overlap a tenth) and costs 0.45–3.3× `Solver`'s instructions per tick (every
row projected ≥ 55 ticks/s). It does **not** by itself fix the wall-clearance bug B-241 (longest held corner-cutting
leg on the showcases: `Solver` 122, Horizon 151, WP-W2 8), so WP-W2's route rules would be carried onto Horizon
(WP16): D-A3 first; the held-leg rule only after its re-plan jitter (WP-W2's held-out stop) is fixed.

## Options

- **(a) Yes (default).** Horizon merges as the shipped pipeline; `Solver` stays selectable in the catalog. WP-W2 and
  WP-W3 on `Solver` pause; their mechanisms move to Horizon.
- **(b) No.** Horizon merges latent (`pipeline: Solver` stays shipped); WP-W2/WP-W3 resume on `Solver`.
- **(c) Something else.**

Nothing ships before the fourth review passes, whichever you choose.

## Answer

Owner, in chat, 2026-11-30: "q0159 yes" — option (a).

## Resolution

When the fixed Horizon (branch `horizon-fix`, plan `2026-11-28-unified-crowd-horizon` Amendment 7) passes its fourth review, it merges as the shipped pipeline and `Solver` stays selectable in the catalog. WP-W2 and WP-W3 on `Solver` pause; their route mechanisms move to Horizon (Amendment 7, WP16). WP-K (B-263) proceeds on `main` because both pipelines use the route check. Q0160 is closed as superseded by this answer.
