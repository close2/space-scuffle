# Q0280: Accept the two consequences of B-441's exact holder measure as known (a K-1 miss and a test no longer asserted)?

- **Asked:** 2026-12-21 (building agent `cleanroom-int`, round int-7, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 24 (C8c), A24-C8c-7)
- **Blocking:** no
- **Default until answered:** (a)

## Question

B-441 is fixed before the switch (orchestrator, on Q0277 (a)): a unit on Hold Position is now walled in the route's
belief at its full body radius, and the route measures the exact distance to its disc. Before, the belief walled
only the lattice points inside `radius − 0.04` (the prototype's rule) and measured to those points, so it could
believe in a gap between two holders that their bodies close (validation seed 20,261,219, `blocked`: posts 0.396
apart, believed open to a 0.375 runner, which then stood at the posts until the 500-tick cap; it now detours in
146 ticks, int-6 took 147). Two pre-registered checks move with it:

- **Adversarial `t_holdchoke` (one post, radius 0.375, in a 2.5-wide choke; 24 runners): the worst unit reverses 7
  times against the cap 4 (prototype 2), in all three arms.** Completions and time hold (24 of 24, tick 271
  against the prototype's 269 × 1.25). Each side of the post leaves 0.875 for a 0.75 body. The old belief read the
  best point of each side as 0.5 from the walls; the true distance, which the route now reads, is 0.375 (24/64,
  passable from 21/64). The route is right and narrower; the prototype's figure measures its thinner stamp.
- **Test T-A3a (look-ahead 1.5 raises firing stalls), asserted since WP-C8a.** Most of the rise it measured
  (4.95 → 8.39 stalled unit-ticks per 1,000) was attackers routed into gaps between holding foes that their bodies
  close. With the exact measure the shipped value falls to 4.07 and look-ahead 1.5 gives 4.03 (no rise). The
  exact measure at the old radius gives 4.18 → 5.24, so most of the effect was B-441 itself.

Options:

- **(a) Recommended:** accept the `t_holdchoke` worst-unit figure as a known K-1 miss, like Q0275 (a), and keep
  T-A3a recorded but not asserted, like T-A3b; the bars stay unchanged.
- **(b)** Hold the switch until the adversarial reference is re-recorded with a prototype that stamps holders at
  their body radius (a new prototype step), and re-register T-A3 on that build.

## Answer

(a) (owner, 2026-12-21).

## Resolution

Carried out as (a): the `t_holdchoke` miss is accepted and T-A3a is recorded, not asserted, in `cleanroom_ablation_tests.rs` (`162c7da34`).
