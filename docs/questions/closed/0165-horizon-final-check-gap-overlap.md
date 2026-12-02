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

## Diagnosis (added 2026-12-02, development seeds only)

We reproduced the miss on development seeds of the same layout (plan §15.5). No fix has been built.
- **It is a rare tail that was there before both fix rounds.**
  - About 0.3 scenes per 1,000 `gap` scenes go over 0.15, all at an impassable one-wide gap with 20 or more fast walkers.
  - The trees before both fix rounds give byte-identical results on these scenes.
  - Development's 0 and HZ-B2's 2 are draws from the same tail. The held-out set just happened to hit it.
- **Mechanism.** At a goal nobody can reach, the front of the crowd stops and the units at the wall cannot move. Walkers behind keep walking in, and the contact solver asks the stopped units in between to make way into bodies that cannot. The leftover overlap builds up behind the front for a few ticks.
- **A second, rarer cause in mixed crowds.** A wall-corner correction can slide a unit up to 0.46 in one tick onto a neighbour.
- **Fix directions** follow from the mechanism, not from the failing scenes: treat a unit that is backed up against units that cannot move as unable to move itself, let units stop when they bump a squadmate that has already arrived, and limit the corner slide.
- This supports either option. (a) ships a known, rare, pre-existing defect that `Solver` has far worse. (b) fixes it, with HZ-C2 still unspent to confirm the fix.

## Answer

(b) Fix once more — agreed. The diagnosis isolated clean, general physics mechanisms (propagating immobility through units backed up against immovable blockers, stopping on bumping an already-arrived squadmate, and clamping the wall-corner slide). Implement the general fix on development seeds, re-check all development rows, and run the unspent fresh seed set HZ-C2 once as the final check before merging.

## Resolution

Carried out as option (b) under plan `2026-11-28-unified-crowd-horizon` Amendment 12 (§16, `WP23`): rules `D-H7m` (a backed body is held for A-2), `D-H7o` (the S13 corner slide bounded and re-checked) and the optional `D-H7n` (arrival on a backed squadmate), built and accepted on development and extended-development seeds only, with bars fixed before the build; then HZ-C2 is played once as the final check under S-H17. Closed 2026-12-02 by the orchestrator.
