# Q0165: Horizon's final check missed one bar by a little: ship it, or fix once more?

- **Asked:** 2026-12-02 (plan `2026-11-28-unified-crowd-horizon` §15.4, stop rule S-H17)
- **Blocking:** no
- **Default until answered:** Horizon does not merge. We reproduce the miss on new development seeds of the same layout to find its cause, but we build no fix until you answer. The second fresh seed set (HZ-C2) stays unplayed.

## Background

After Q0162 (a), we ran one more fix round (WP21), had a fourth independent review (no blockers), and made its small fixes (WP22). Horizon then played the first of two fresh seed sets, HZ-B2, once.

- **Every row agrees with development except one.** Horizon still beats `Solver` (the shipped movement) on almost every row:

  | Row | `Solver` | Horizon |
  |---|---|---|
  | `stutter`, scenes without a stutter | — | 1,000 of 1,000 |
  | `corner`, units giving up | 7 | 0 |
  | `deep-queue`, worst overlap of two moving friends | 0.168 | 0.128 |
  | Units pushed by allies out of their weapon band (battles) | 4,255 | 0 |
  | Enemy pushes (battles) | 478.8 | 75.4 |
  | Battles 26–29, largest friend overlap | 14.5–47.4 % | 4.1–6.9 % |

- **The miss.** In the harness scene type `gap` (one-wide gap, 23 units), the "friends never overlap more than 0.15 of their radii" check (T7) failed. Two scenes of 1,000 reached 0.174 and 0.158. On development seeds the worst was 0.107. `Solver` reaches 0.834 in the same set, with 243 scenes above 0.15.
- **Also worse than development, but within their bars:**
  - battles missing their expected outcome: 13 under Horizon against 4 on development (`Solver` 29);
  - battle 33: 3 time-outs;
  - one new unresolved run in battle 39a.

Our rule S-H17 says a held-out contradiction stops the merge, and that you decide whether there is another fix round. The two `gap` scenes were not traced, because held-out scenes may not be.

## Options

- **(a) Ship now.** Horizon merges as the shipped movement. The `gap` overlap is registered as a bug and fixed on `main` afterwards on development seeds; `Solver` stays selectable. HZ-C2 stays unplayed for a later check.
- **(b) Fix once more (default).**
  1. Reproduce the `gap` overlap on new development seeds of the same layout, find its mechanism and fix it, with no fitting to the failing scenes.
  2. Re-check every development row.
  3. Play HZ-C2 once as the final check, and merge if it agrees.

  Cost: about a day.
- **(c) Something else.**

**Recommendation: (b).**
- The miss is small, and Horizon is still five times better than `Solver` on the same row.
- But it is a bar we registered in advance, and HZ-C2 is still unspent to confirm a fix honestly.
- If you'd rather have Horizon's large gains in play now, (a) is reasonable too.

## Answer

## Resolution
