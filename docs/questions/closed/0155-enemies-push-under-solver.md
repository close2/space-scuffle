# Q0155: Today's movement lets enemies push each other in big melee fights, which breaks your rule. Keep working around it or plan a fix?

- **Asked:** 2026-11-29 (plan `2026-12-03-movement-work-on-solver`, Amendment 5)
- **Blocking:** no
- **Default until answered:** (a). Movement packages go on. None of them may make enemy pushing worse than it is on
  `main` today (check H-S3, read as Amendment 5 now defines it). B-193 stays open as a known break of your rule.

## Background

Your contact rules (2026-11-29) include "enemies never push each other". In StarCraft II, enemies block each other
and do not shove.

Q0149 and Q0152 told you that enemy pushes were **0** both before and after the colossus change. That was wrong.
The figure came from a column that only the experimental `Gated` movement ever filled, so under today's movement
(`Solver`) it read 0 whatever happened. Read with a meter that does see today's movement, enemy pushes on `main`
are:

| Where | Enemy pushes on `main` today |
|---|---|
| Matchup matrix, 24 seeds | 360 world units in all, in 164 of 1,464 runs; nearly all in the 100-zergling fights: battle 27 (ultralisks) 6.0 per run, 29 (stalkers) 5.2, 28 (immortals) 3.7; under 0.05 per run elsewhere |
| 400-unit melee clash (`razor_mantis`) | 12.1 per run |
| 400-unit ranged clash (`pulse_bot`), showcases | 0 |
| Harness `enemy-press` (attackers walk into a standing line) | a standing enemy moved on 116,921 unit-ticks, in 345 of 1,000 scenes (at most 3.9 world units in one tick) |

A scratch probe confirms that about 98 % of the matrix figure comes from ticks on which an enemy body's correction
moved the unit. This is B-193. Today's movement moves both bodies of an overlapping enemy pair evenly by design. So
a zergling crowd pressing an immortal line slides the front immortals back.

The colossus decision does not change. With zerglings walking under the colossi, battle 26's enemy pushes fell from
6.4 per run to 0. Your Q0149 and Q0152 answers stand on the corrected figures too.

Fixing B-193 is a change to the contact solver. Your Q0147 answer closed further solver redesign, and the movement
plan keeps the solver closed (§4.1).

## Options

- **(a) Keep working; nothing may get worse (default).** Every movement package is checked with the real meter:
  enemy pushes not above `main`'s figure beyond noise, in the matrix, the clashes and `enemy-press`. B-193 stays
  open and recorded as breaking your rule. A fix waits until you ask for one.
- **(b) Plan a B-193 fix now.** Enemies block instead of being moved: an engaged unit that is not holding is never
  moved by an enemy body, and the pressing side slides or waits. This is a solver change, outside Q0147's stop.
  It needs its own plan, and it will move every crowded battle, so the 100-zergling claims (battles 27 to 29) would
  be re-measured and may be restated. Other movement packages carry on under (a) meanwhile.
- **(c) Hold the rule at 0 now.** Stop every movement package until B-193 is fixed as in (b).

Recommendation: (a), with (b) when you want the zergling fights to look right. The pushes are concentrated in
dense melee crowds, and no package in the movement plan can remove them without touching the solver.

## Answer

- **Option (a): Keep `B-193` open and continue movement work under `Solver`, guarding with the real meter so nothing makes enemy pushing worse than `main`.** Consistent with `Q0147` (no further solver redesign on `main`) and `Q0153` (where `unified-crowd-horizon` is being reviewed separately).

## Resolution

Acted on (a): movement work continues under `Solver` with the real enemy-push meter (D-SHOVE-E) as a not-worse guard: movement plan `2026-12-03-movement-work-on-solver` Amendment 5 and WP-H3 (merged `27ac4f14`); B-193 stays open in `DESIGN.md` §4. Every later movement package (WP-W2 in progress) reads H-S3 against its own base. Closed 2026-11-30.
