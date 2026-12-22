# Q0251: Land rule D-H29 although one cost row is +2.38 % against a +2 % bar?

- **Asked:** 2026-12-19
- **Blocking:** no
- **Default until answered:** the build stays reverted (option (a)), as stop rule S-H160 of Horizon Amendment 58 (§62.8) requires. Branch `hz-wp108` carries the revert; the built rule and its tests stay reachable at the local tag `hz-wp108-dh29-built`.

## Question

Trial U (rule `D-H29`: an automatic target choice takes a top-rank candidate inside weapon reach before one outside it;
plan `docs/plans/2026-11-28-unified-crowd-horizon.md` §62, evidence §10.74) passed every behaviour bar and missed one
cost bar:

- **Passed:** U0–U5 and U7. Battle 27's far share fell from 0.18 to about 0.005; `D29V` (an out-of-reach chase with a
  same-rank candidate in reach) is 0 on both pipelines; every moved battle was traced; the XD run (7,000,001–7,010,000,
  `Horizon`) found no family worse. The release benchmark stays at 33 ticks per second or more in every scenario.
- **Missed:** U6's C-0 cost bar on one row of 14: `salvo, 80+160` costs +2.38 % instructions per tick (22.958 → 23.505
  M) against the +2 % bar. The other 13 rows pass.

S-H160 says a U6 miss reverts the build and no optimisation follows inside the trial, so B-265 and B-398 are open again.

Options:

- **(a) Keep the revert.** Nothing lands. B-265 and B-398 stay open and battle 27's far-pick gap stays.
- **(b) Sanction +2.38 % on that row** as a recorded deviation from the +2 % bar and land the built rule from tag
  `hz-wp108-dh29-built`. An orchestrator note restores it, and the gates are re-run on the restored tree.
- **(c) A successor trial** that first profiles where `D-H29`'s instructions go (the in-reach check, `within_weapon_reach`
  in the scan loop) and tries a cheaper in-reach check, with bars pre-registered anew.

**Recommendation:** (c) if you value the behaviour fix, otherwise (a). (b) is cheapest but relaxes a bar after seeing the
result, which Q0162's no-fitting rule argues against.

## Note (2026-12-21)

The owner stopped all Horizon trials on 2026-12-20 (the cleanroom movement plan replaces Horizon), so the successor trial of answer (c) is not started. [Q0279](0279-dh29-successor-trial-under-cleanroom.md) asks whether it should still run on Horizon; by its default (a) it is deferred. This question stays open until Q0279 is answered.

## Answer


(c) A successor trial that first profiles where D-H29's instructions go and tries a cheaper in-reach check, with bars pre-registered anew (2026-12-21).

## Resolution

Moot (2026-12-22): no successor trial runs. It would have been a trial on the `Horizon` movement code, which was deleted
(WP-C10). B-265 and B-398 stay open against the present movement, where two ignored tests of `target_selection_tests.rs`
state the wanted behaviour ([Q0279](0279-dh29-successor-trial-under-cleanroom.md)). Branch `horizon-removal`.
