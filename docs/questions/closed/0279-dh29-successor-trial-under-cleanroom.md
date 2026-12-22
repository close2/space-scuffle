# Q0279: Should the D-H29 successor trial still run on Horizon, now that Cleanroom is to replace Horizon?

- **Asked:** 2026-12-21
- **Blocking:** no
- **Default until answered:** option (a): the successor trial is deferred. No Horizon trial runs while Cleanroom replaces
  Horizon, the `D-H29` build stays reverted (tag `hz-wp108-dh29-built` stays reachable), and B-265 and B-398 stay open
  against Horizon. If the owner keeps Horizon, this question is reopened and the trial starts as Q0251 (c) describes.

## Question

[Q0251](0251-dh29-cost-bar.md) asked whether to land rule `D-H29` (an automatic target choice takes a top-rank candidate
inside weapon reach before one outside it) although one cost row, `salvo, 80+160`, missed its +2 % instruction bar at
+2.38 %. On 2026-12-21 the owner answered (c): a successor trial that first profiles where `D-H29`'s instructions go
(the in-reach check, `within_weapon_reach` in the scan loop), tries a cheaper in-reach check, and pre-registers its bars
anew.

On 2026-12-20 the owner stopped all Horizon trials: the cleanroom movement plan
(`docs/plans/2026-12-20-cleanroom-movement.md`, on the cleanroom branches until its landing) replaces Horizon. WP-C8 makes
Cleanroom the default movement pipeline and WP-C10 retires Horizon. A successor trial for `D-H29` would be built and
measured on Horizon code that is due to be removed, and its result (a Horizon rule and its cost bar) would not carry
over to Cleanroom unchanged.

Options:

- **(a) Defer (default).** No Horizon trial while Cleanroom replaces Horizon. Q0251 stays open, answered (c) but not
  started. Battle 27's far-pick gap (B-265, B-398) is looked at again under Cleanroom once WP-C8 has landed, where the
  same behaviour (an in-reach candidate before an out-of-reach one) is a Cleanroom target-choice question, not a
  Horizon rule.
- **(b) Run the successor trial on Horizon anyway,** as Q0251 (c) says. It costs one profiling round and one trial
  round, and its result is lost if WP-C10 retires Horizon.
- **(c) Drop Q0251 (c) and close the question with the revert as final** (Q0251 (a)); B-265 and B-398 are re-examined
  under Cleanroom only if the same gap shows there.

**Recommendation:** (a): it keeps Q0251 (c) available if the owner keeps Horizon, and spends nothing on code that is
being retired.

## Answer


(a) (owner, 2026-12-21).

## Resolution

Carried out as (a) (2026-12-22): no trial ran on `Horizon`, which is now deleted (WP-C10). The behaviour, an in-reach
candidate before an out-of-reach one, is a target-choice question of the present movement: B-265 and B-398 stay open and
name the two ignored tests of `target_selection_tests.rs` that show it. Branch `horizon-removal`.
