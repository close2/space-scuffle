# Q0183: May every cliff's foot get narrower, so the smallest units (larva, eggs) stand on drawn ground?

- **Asked:** 2026-12-06 (plan [`2026-12-01-straight-diagonal-cliffs`](../../plans/2026-12-01-straight-diagonal-cliffs.md)
  Amendment 4; bug B-299)
- **Blocking:** no
- **Default until answered:** (a). WP1 (crack fixes, no look change) proceeds regardless. WP2 builds (a) and shows
  before/after stills under `~/scratch/b299-cliff-foot/review/`. If you dislike them, it is reverted or rescoped to
  (b) or (c), which only changes where one number comes from.

## Question

Every cliff is drawn with a sloped foot at its base, and the wall stands a little behind the cell edge, so that no
rock pokes into the lower cell. Today the foot is 0.22 world units deep, and the plateau's lip starts 0.37 behind the
edge. A unit on the high ground may stand anywhere its radius allows. For every unit until now (radius 0.3125 and
up), that kept it on the lip or the plateau.

The larva and the egg (radius 0.125, from 5.0.14) can stand closer to the edge than that. Today they would be drawn
hanging over the foot, up to a full cliff level below the plateau they stand on (B-299). No match shows them yet
(Q0182 (a)), but they will once Swarm is playable.

The fix makes the foot depth follow the smallest ground radius in the unit catalog: depth `min(0.22, r_min/√2 −
1/256)`, which is 0.0845 for larva. The catalog decides it, so adding a smaller unit later needs no code change.

What changes on screen, on every map:

- the foot narrows from 0.22 to 0.0845 (its slope from 52° to 73°);
- the plateau's lip moves from 0.37 to 0.23 behind the edge;
- on diagonal cliffs, the strip drawn below the plateau shrinks a little (D-8: 1.02 to 0.83 per step).

Abyss edges do not change. Cliffs look slightly steeper at the base.

Options:

- **(a) Narrower foot everywhere, from the whole catalog (default).** One look for every match. Larva and eggs are
  always drawn on ground.
- **(b) Narrower foot only in matches that can field such a unit.** `r_min` comes from the factions and start
  loadouts in the match. Today's matches keep exactly the current look, and the narrow foot appears in Swarm
  matches. Cliffs then look slightly different between matches, and the editor uses the whole catalog.
- **(c) Keep the 0.22 foot.** Larva and eggs are drawn slightly over the cliff foot near brinks, and B-299 becomes
  a recorded deviation. A variant keeps 0.22 only where the high side is not walkable, which changes little.

**Recommendation:** (a). The change is small, it is the same everywhere, and units of every size are shown standing
where the simulation holds them. Look at the stills before deciding.

## Answer

(a) Narrower foot everywhere from the whole catalog — agreed (yes, narrowing the foot from 0.22 to 0.0879 steepens the cliff foot slope from ~52° to ~72–73°). Keep the built `b299-cliffs` look consistently across all matches so larva and eggs (`r = 0.125`) always stand on drawn ground.


## Update (orchestrator, 2026-12-06)

The default (a) is built and merged (branch `b299-cliffs`, plan Amendment 4, As built A4.11). The shipped setback is
**0.0879**, not 0.0845: the measured margin needed is 0, so the plan keeps a 1/2048 margin instead of 1/256, and every
radius ≥ 0.3125 keeps the 0.22 foot. Before/after stills (real renders on the RX 580) and the r = 0.125 drop heat map
are in `~/scratch/b299b/review/` (`contact_sheet.png`, `heatmap_r0.125_showcase_canyon.png`); they were sent to you
on 2026-12-06. If you prefer (b) or (c), only the place r_min is read changes.

- Closed 2026-12-06 by the orchestrator: (a) was already built and shipped (`622213df`, straight-diagonal-cliffs Amendment 4, setback 0.0879 from the catalog); nothing further to do.
