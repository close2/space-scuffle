# Q0234: Run trial S″ for rule D-H24 with a lower canyon speed floor, or keep the straight-wall rules withheld?

- **Asked:** 2026-12-16
- **Blocking:** no
- **Default until answered:** (b), keep both rules withheld

## Question

Q0187's follow-up (c) asked for a variant of `D-H9` that keeps its straight-wall gains without the corner deadlocks and without the
extra contact-solver work. Horizon Amendment 50 (§54, evidence §10.66) found the corner deadlocks' cause and a fix, but the extra solver
work cannot be removed without losing the gain: the presses `D-H9` removes and the extra work are the same hand-offs (a probe that forbids
them restores the speed and loses the whole gain). The best variant, `D-H24`, measured once on development seeds:

| | main | D-H9 | D-H24 |
|---|---|---|---|
| Showcase face presses by a friend | 48 | 10 | 17 |
| Battle 40 face presses | 204 | 5 | 3 |
| Canyon row, projected ticks/s (your floor 54) | 55.2 | 51.5 | 52.9 |
| `lanes` deadlocks + give-ups | 8 | 8 | 10 |

Whether `D-H24` removes the two corner deadlocks can only be shown by the trial's built arm.

- **(a)** Run trial S″ with the canyon floor at 52 for this rule and `lanes` ≤ 10 accepted.
- **(b)** Keep both rules withheld: trial SC does not run and B-300 stays open. **Default.**
- **(c)** Something else.

## Answer

(a) Run trial S″ with the canyon floor at 52 for this rule and `lanes` ≤ 10 accepted — agreed (2026-12-16).
