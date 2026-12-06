# Q0184: Wall bumping (B-300) after both probes: ship the wider corner margin anyway, plan a third rule, or stop here?

- **Asked:** 2026-12-06 (plan `2026-11-28-unified-crowd-horizon` §23.12 and §24.13; follows Q0181)
- **Blocking:** no
- **Default until answered:** (c). Nothing ships; B-300 stays open and is recorded as a known minor difference.
  Other work goes on.

## Question

You chose (c) in Q0181: first (b), a friend may not push a marching unit into the wall on the inner side of its turn,
then (a), a wider route margin round open corners. We built each as a one-off trial, wrote its pass bars down before
measuring, and tuned nothing. Both failed their bars:

- **(b)** removed every press onto the inner wall on the march (110 ticks to 0), but chokes deadlocked: the wall
  beside a gap is the inside of every unit's turn into it, and the crowd's push onto it is what gets the front units
  through (gap deadlocks 6 to 24, lane deadlocks 4 to 95 in 1,000 test scenes). It can't ship.
- **(a), rule `D-H8`**, does no structural harm. Chokes, lanes and corners are slightly better, no test battle gets
  worse, two battle-40 seeds now end as expected, and the lane fight is still yours (3 left instead of 4). On the
  showcase, wall contacts fell from 186 to 98 ticks and exact touches from 94 to 61. On the ramp of the other base
  they fell from 44 to 3. It failed three bars:
  - four units touch the cliff a few ticks more than before;
  - the corner gap at your own base's ramp and at the plateau corner grew less than the bar asked;
  - in battle 40, contacts near the ramp corner rose on 7 of 24 seeds, because the column arrives in a new order.

  What remains is not a route problem. On your ramp the units behind push the front units back onto the wall along
  the straight stretch. At the plateau corner a unit cuts inside the bend with its own step and walks the next stretch
  beside the wall.

Options:

- **(a) Ship `D-H8` as measured.** Record the three failed bars as accepted. It roughly halves the cliff contacts in
  the showcase, but you would still see some bumping at your ramp and the plateau corner. Shipping after a failed bar
  is your call, not ours, because the bars were fixed before measuring precisely to avoid fitting.
- **(b) Ship `D-H8` and plan a third rule for what remains.** Two small causes are left, a friend's push along a
  straight wall and a unit's own step cutting the bend. Each gets its own pre-registered trial.
- **(c) Stop here (default).** Keep today's movement and record B-300 as a minor known difference.

**Recommendation:** (b). `D-H8` is measured to help and to break nothing structural, and its code and tests are ready
(`~/scratch/hz-a20b/scripts/mkD.patch`). The rest needs different rules, which should be tried one at a time.

## Answer

(b) Ship `D-H8` and plan a third rule for what remains — agreed. Accept the three missed bars on `D-H8` to land the ~2x reduction in showcase wall contacts (`186 -> 98` ticks, enemy ramp `44 -> 3`) with no structural regressions, and follow up with separate pre-registered trials for straight-wall pushing and bend corner-cutting.

- Closed 2026-12-06 by the orchestrator: `D-H8` is built from the probe patch under plan `2026-11-28-unified-crowd-horizon` WP57–WP58 with the three missed bars recorded as accepted by the owner; the two remaining causes (a friend pressing a unit along a straight wall; a unit's own step cutting inside a bend) get their own pre-registered trials in a new amendment.
