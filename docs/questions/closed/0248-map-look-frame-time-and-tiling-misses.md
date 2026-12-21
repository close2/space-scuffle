# Q0248: Accept the finished map look with its three measured misses, or re-measure frame time on a quiet host first?

- **Asked:** 2026-12-18
- **Blocking:** no
- **Default until answered:** the map look lands as built (plan `2026-12-16-map-look`, WP0–WP7 on branch
  `map-look-wp7`); frame time (T-4) is re-measured later on a quiet host, and the result is added to the evidence.

## Question

The map-look plan is finished: both shipped maps are decorated (288 and 297 placements, a few hand-placed landmarks),
and terrain variants, decals and doodads draw in battle and the editor. Sheet:
`~/scratch/map-look-wp7/sheet/map_look_wp7_owner_sheet.png`; evidence `docs/evidence/2026-12-16-map-look.md` §7.
Everything was measured once and nothing was tuned (Q0162). Three figures miss their bars:

- **Tiling (T-1)** on `showcase_canyon`: the plating's repetition score is 0.359 against ≤ 0.25 (it was about 1.0
  before; it does meet the plan's second bar of 40 % of the old value).
- **Ground variation (T-2)** on `showcase_canyon`: the dirt layer's variation is 0.0108 against a floor of 0.015
  (0.004 before). The other 10 of 12 tiling and variation figures hold.
- **Frame time (T-4, bar B-2):** at face value the terrain-and-doodad pass costs +1.05 ms with no units and +2.61 ms
  with 400, against a +1.0 ms bar. Both lie inside each side's own 5–6 ms run-to-run spread, because the shared
  machine was heavily loaded (frame intervals of one side alone ranged from 87 to 261 ms); B-1 and B-3 could not be
  decided at all.

Options:

- **(a) Land now, re-measure T-4 later (default).** The look ships; a quiet-host measurement follows and is recorded.
  If it confirms a cost over the bar, a follow-up trims the doodad pass.
- **(b) Hold the landing** until T-4 is re-measured on a quiet host.
- **(c) Also ask for a second look at the canyon's plating and dirt** (new variants or a stronger macro map), which
  would mean new images (paid, within the plan's remaining cap of about $15.73).

## Answer


(a) Land now; no quiet-host re-measure of T-4 necessary (accepted 2026-12-21).

## Resolution

Closed 2026-12-21 on option (a). Every map-look branch was already on `main` before the answer: WP0–WP1 (`map-look-build`) and WP2
(`map-look-wp2`, `c8dd9fe2`), WP3 (`439c28eb`, merged by `baa8f5a3`), WP4 (`53c6d478`), WP5 (`c1264e06`, `e28e3ea5`, `f608adf1`),
WP6 (`e53d1060`, `0477f278`) and WP7 (`f8418c72`, `cd55bacb`, merged into `batch-1218a` by `ce4102f1`), landed with the
batch merge `555d8e03` (batch-1219a, package stamp `193c285e`). Nothing remains to land and no quiet-host re-measure of T-4 is
scheduled. The tiling and ground-variation misses (T-1, T-2 on `showcase_canyon`) and the T-4 reading stay recorded under Q0162
in the plan ([`2026-12-16-map-look`](../../plans/2026-12-16-map-look.md) §17 item 4 and §12) and evidence §7.3–§7.4; the plan,
`DESIGN.md` §5 (map look) and the plans README row now say the look is final.
