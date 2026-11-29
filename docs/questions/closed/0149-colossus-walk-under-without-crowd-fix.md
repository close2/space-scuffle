# Q0149: The crowd fix will not come. Let ground units walk under the colossus anyway?

- **Asked:** 2026-11-28 (plan `2026-12-03-movement-work-on-solver`, WP-C1)
- **Blocking:** no
- **Default until answered:** (b). The one-line change is re-measured on today's movement. It merges only if every
  original check holds. Otherwise it stays parked, and B-209 stays open.

## Background

In StarCraft II, small ground units walk beneath a colossus (B-209). You answered Q0117 with (b): keep the change
parked until friend crowding is fixed, then switch it on cleanly. The crowding fixes have now ended: the crowd cap
C-3′ failed its checks, and the movement redesign stopped under your Q0147 rule. So that condition cannot be met
with today's movement.

When the change was tried (Q0117), only battle 26 moved (100 zerglings against 6 colossi):

| | Today | Walk under |
|---|---|---|
| Zergling wins | 20 of 24 | 24 of 24 |
| Zerglings left (mean) | 14.9 | 33.2 |
| Zerglings standing while an enemy has room (per run) | about 2,500–3,300 | 711 |
| Zergling friends overlapping by more than 5 % (per 1,000 zergling-ticks) | 54.8 | 124.1 |
| Unexplained target switches (per run) | 1.50–3.04 | 3.58 |

Nothing stood while it could fight, and nothing pushed an enemy. Three crowd checks failed because the zerglings pack
tighter round and under the colossi. That is the known crowd overlap of today's movement (B-219).

## Options

- **(a) Switch it on.** It merges once the change is re-measured on today's movement and the following hold:
  - no unit stands while able to fight;
  - no body is corrected by a body it should not touch;
  - every world without a colossus is byte-identical.

  The three crowd figures are reported and traced to B-219, whose row records battle 26. Battle 26 is restated
  (zerglings win every run).
- **(b) Keep it parked (default).** It switches on only if a re-measure passes every original check.
- **(c) Sanction today's rule.** Record "ground units cannot walk under a colossus" as a deviation and close B-209.

Recommendation: (a). It is StarCraft II's rule, the change is one line of data, and the extra overlap is the same
crowd behaviour every dense fight shows today.

## Answer

- **Option (a): Switch ground units walking under Colossi (`B-209`) on.** Merge once re-measured on today's movement with the three stated checks holding (no unit stands while able to fight, no cross-class contact correction, every non-Colossus world byte-identical), restating Battle 26 (zerglings win every run) and attributing the denser-crowd overlap figures to existing open bug `B-219`.

## Resolution

Carried out as **(a)** by plan `2026-12-03-movement-work-on-solver` WP-C1 (Amendment 2 item 2), on branch
`colossus-c1b`, with Q0152 (a). The data line (`tripod_annihilator`'s `collision_class: Some("tall_walker")`, tests A-11
and A-12) was re-measured on `main` `b28dc64c` against a fresh base, on the 24 development seeds and the held-out set
HD (evidence `docs/evidence/2026-11-25-collision-classes.md` §6). Every world measured is byte-identical to the earlier
measurement on `c0d17532`, and only battle 26 moves. The three checks hold: no unit stands while able to fight (B8: 0),
no body is corrected by a body of another class (B9: 0), and every world without a colossus is byte-identical; Hold
Position units are never moved and enemies never push (H-S1, H-S3: 0). Battle 26 is restated in the matchup matrix
and `DESIGN.md`: the zerglings win 24 of 24 with 25 to 45 left. B4, B6 and B7′ are recorded in B-219's row, which stays
open. B-209 is fixed.

**Correction (2026-11-29, movement plan Amendment 5):** the "enemies never push (H-S3: 0)" above was read from a
column that `Solver` never fills. With the real meter (D-SHOVE-E), battle 26's enemy pushes fall from 6.41 world units
per seed to 0 with the walk-under, so the answer stands. Enemy pushes elsewhere on `main` are not 0 (B-193, Q0155).
