# Q0249: Should the leash fix D-H27 also change the Solver comparison pipeline?

- **Asked:** 2026-12-18
- **Blocking:** no
- **Default until answered:** (a): `Horizon` only; `Solver`'s narrower case stays recorded under bug B-400

## Question

A unit that picks its own target and chases it gives the chase up once it is more than 21 units from where the chase
began (StarCraft II 5.0.14's acquire leash). Under the shipped `Horizon` movement, a chaser can instead freeze: when
every free attack position around its target lies beyond that 21-unit limit and its own direct approach is blocked,
it stands still with its attack order, neither chasing nor giving up. The diagnosis found 21 such units in 200 test
scenes, standing for up to 460 ticks (bug B-400).

Rule `D-H27` (Horizon plan §63) turns that stand into a straight chase, so the existing leash ends the chase and the
unit goes back to its attack-move, as in StarCraft II. It adds no state and no constant.

The older `Solver` pipeline, kept for comparison, has the same flaw in a narrower case (only when its own approach
point is still inside the leash). It was not seen in the test scenes.

- **(a)** Change `Horizon` only. `Solver` stays byte-identical, which lets the trial prove that every change it sees
  comes from the rule. **(Recommended; default.)**
- **(b)** Change both pipelines. More consistent, but `Solver` runs can then move too, and they lose their role as a
  fixed comparison for this trial.

## Answer

(a) Change `Horizon` only; `Solver` stays byte-identical for the trial — agreed (2026-12-18).


## Resolution

(a) is carried out as the default already built into rule `D-H27` of the Horizon plan
([`2026-11-28-unified-crowd-horizon`](../../plans/2026-11-28-unified-crowd-horizon.md) §63): `Horizon` only; `Solver`
stays byte-identical, and its narrower case stays recorded under B-400. Closed 2026-12-19 (branch `q-close-1219`).
