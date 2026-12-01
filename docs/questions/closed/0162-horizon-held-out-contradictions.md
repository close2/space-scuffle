# Q0162: Horizon's held-out check found four small regressions. Fix them first, or ship Horizon now?

- **Asked:** 2026-12-01 (plan `2026-11-28-unified-crowd-horizon`, WP20, stop rule S-H6)
- **Blocking:** no
- **Default until answered:** (a). Horizon does not merge yet. One more fix round (Amendment 10, WP21) is planned and built on fresh development seeds. Horizon is then checked once more on two new, unused seed sets, and merges if they agree with development.

## Background

You asked us to fix the Horizon movement branch, and in Q0159 you chose (a): the fixed Horizon replaces `Solver` as the shipped movement, with `Solver` still selectable. The fixes are built on our branch `horizon-fix` (Amendment 7 WP13–WP19, plus B-266 and B-268 fixed in WP15b/WP15c). Your branch `unified-crowd-horizon` is untouched.

The final check (WP20) has three stages:
- **Stage A, development seeds:** every row passes.
- **Stage B and Stage C, two seed sets kept back for this:** each was played once, with no tuning afterwards. Both agree with development on almost every row. Horizon keeps every big gain:
  - attackers never give up or deadlock in the harness;
  - friend overlap is a fraction of `Solver`'s;
  - matrix stalls drop from 4,131–4,318 under `Solver` to 0.

Four rows go against what development showed. The plan's stop rule S-H6 says: stop before merging and ask.

| Row | Development | Stage B | Stage C | `Solver` |
|---|---|---|---|---|
| `stutter` scenes without a stutter (of 1,000) | 1,000 | 999 | 998 | 1,000 |
| Worst overlap of two moving friends, `deep-queue` (bar 0.190) | 0.145 | **0.194** | 0.146 | 0.190 |
| Units giving up in `corner` | 0 | 0 | **2** (one scene, two deadlocks) | 3 / 12 |
| `enemy-press` completions (no bar) | 257 | 301 | **156** | 282 / 292 |

Details:
- All three `stutter` failures share one scene layout: six attackers, small units, a slow target.
- The `corner` give-ups are still fewer than `Solver`'s 12 on the same seeds.
- Held-out scenes may not be traced, so the causes are not known yet.

**Battles.** Two close battles flip, the same way on all three seed sets:
- battle 31: blue 11–13 and 12–12 under Horizon, against 18–6 and 15–9 under `Solver`;
- battle 33: zealots now win some fights.

The behaviour check finds nothing broken: no stalls, no reversals, and units engage more. Under the charter's rule (movement beats close-matchup winners), these are recorded as minor deviations, not bugs.

**Separately, B-269 (traced, not fixed):** a fleeing idle defender can walk into a friend pinned against the map edge, and they overlap up to 0.94 for a few ticks. `Solver` does the same, up to 1.0.

## Options

- **(a) Fix first (default).**
  - One more round (WP21) reproduces the four rows on new development seeds of the same layouts, fixes their causes and B-269, and re-checks everything.
  - Horizon then gets one final check on two new seed sets and merges if they agree.
  - Cost: about a day or two more on the branch.
- **(b) Ship now.** Horizon merges as the shipped movement with the four rows filed as open bugs, and WP21 fixes them on `main` afterwards. `Solver` stays selectable.
- **(c) Something else.**

**Recommendation: (a).** Horizon's gains are large, and these regressions are small. But the stop rule exists so that a held-out miss is understood before shipping. One of the four rows, the `deep-queue` overlap, crosses a bar we fixed this week. Shipping first would also mean re-recording goldens twice.

## Answer

- **Option (a): fix first.** "please be careful not to over fit the test set, but genuinely improve the algorithm" (owner, 2026-12-01, in chat).

## Resolution

Carried out as plan `2026-11-28-unified-crowd-horizon` Amendment 10 (WP21). Each fix rule must follow from its traced mechanism and from general geometry or StarCraft II behaviour, never from the failing scenes. No constant is chosen to pass a figure. Acceptance checks broad development scenes, not only the reproduced cases. Horizon then gets one final check on two fresh, unused seed sets. Closed 2026-12-01 by the orchestrator.
