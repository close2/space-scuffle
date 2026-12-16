# Q0211: Trial G (`D-H12`, a ranged attacker keeps a straight approach) cut the long walks away but added switching back and forth. Build it anyway?

- **Asked:** 2026-12-10 (plan `2026-11-28-unified-crowd-horizon` §31.13, Amendment 38 §42; evidence §10.55)
- **Blocking:** no. The other Horizon work (trial Y, B-312) goes on.
- **Default until answered:** (b). `D-H12` is not built; `main` keeps `D-H11′` alone; B-294's cause 1 stays open.

## Question

B-294's cause 1 is about ranged units that walk away from the enemy they are fighting. A unit picks a target whose
approach takes it round its own rank, and it walks far from the fight to get there. Rule `D-H12` makes a ranged
attacker prefer a target it can approach in a straight line. The trial was measured against bars fixed beforehand,
on development seeds only, with nothing tuned.

**What improved (G1, passed):**
- Ranged walks that end farther from the target than its own width fell from 456 to 150 (bar ≤ 304).
- By battle: 30 fell from 76 to 3, 31 from 262 to 46, and 34 from 83 to 65.
- Battle 31's total distance walked away fell from 759 to 370.

**What got worse (G2, failed):**
- Ranged units now switch target and then switch back more often: 165 flip-flops and 116 two-step cycles, against
  41 and 36 on the base before K′ (and 0 on today's `main`, where `D-H11′` removed them).
- Most are in battle 30 (138). Every one traced is the rule's own choice.
- The planning prototype predicted this almost exactly (166 / 117).

Every other bar passed:
- no battle got worse in kind, and no stall appeared where the base was decisive;
- 13 of 14 test-scene families are byte-identical;
- the bench stays above real time (lowest 28 ticks/s);
- the Solver and Legacy pipelines are unchanged.

**One visible change to report (S-H51):** in the showcase's lane fight, the winner flips from P0 (4 units left) to
P1 (2 left), as the plan predicted.

Options:

- **(a) Accept the churn and build `D-H12`.** The walks away become about a third as common; units visibly switch
  targets more often in battle 30-type fights. The lane fight's winner flips (recorded as a minor deviation).
- **(b) Do not build it (default).** Today's `main` stays: no switching churn, but the long walks away (456) remain.
  B-294's cause 1 stays open.
- **(c) Re-plan a variant** that keeps the straight-approach choice but holds the first pick, so it doesn't switch
  back. That needs a new pre-registered trial (a new amendment, not a change to this one).

## Answer

(c) Re-plan a variant of `D-H12` that keeps the straight-approach preference but holds its first pick so it does not flip-flop (new pre-registered trial) — agreed (2026-12-16).

## Resolution

Carried out by plan `2026-11-28-unified-crowd-horizon` Amendment 51 (§55, evidence §10.67, branch `hz-plan51`): rule
`D-H25`, `D-H12` with a held pick (the enemy a detour switch picks is kept while it stays the chase's target; released
only by another change of target or a new order; no new constant), and a new pre-registered trial, trial G′
(`WP102`–`WP103`), whose bars are trial G's, the churn bar G2 included. Trial G′ started only if the planning
prototype (§55.5) met that reading. **Read 2026-12-16: no sound variant within (c).** The held pick cured the churn
(3 flip-flops, 3 two-cycles, no return out of a held pick) but missed G1′ on battle 31's summed walk-away (531.33
against at most 505.73); trial G′ is withdrawn, `D-H25` is not built, and B-294's cause 1 stays open with a follow-up
owner question drafted in §55.10.
