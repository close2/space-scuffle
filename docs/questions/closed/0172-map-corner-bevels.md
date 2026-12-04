# Q0172: Should the map's own outer corners keep their bevel (B-250)?

- **Asked:** 2026-12-03 (follows Q0146; bug B-250)
- **Blocking:** no
- **Default until answered:** (a). The map's corners stay bevelled, in the drawing and in the simulation, as your
  Q0146 answer has it. WP4b builds that way.

## Background

You answered Q0146 (b): units keep their radius from the short 45° bevel the drawing puts on every convex cliff
corner, so none is drawn hanging over the drop. Our maps are drawn as islands: past the map's edge there is void, and
the edge is drawn as a cliff falling into it. So each of the map's four corners is drawn as a convex cliff corner with
the same bevel, and so is each place where an abyss band meets the edge. All 8 bevels on `default_arena` are of this
kind. Your answer covered them ("update the `default_arena` goldens as needed"), and the plan builds them.

The build found one cost. A map with little terrain in the middle has very few mesh vertices, so the mesh's triangles
fan out from its four corners across the whole map. Moving those fan points half a cell, to the bevel's ends, nudges
routes that never come near a corner, on open test maps only. Plan `2026-12-02-diagonal-cliff-walkability`
Amendment 4 handles this without your input. It records such nudges and still refuses any route that gets worse into
a fallback.

StarCraft II has no such corner. Its playable area is a plain rectangle inside the map, "the actual area of a map in
which units can path" (Galaxy Editor guide, Map Properties and Creating a Map). The edge is a pathing limit, not a
cliff, and units walk right into its square corners.

## Options

- **(a) Keep the bevel at the map's corners (default).** The drawing and the simulation agree everywhere, as you
  asked. The open-map nudges described above remain.
- **(b) Draw the map's outer corners square and let units walk into them.** This is closer to StarCraft II, and it
  removes the corner fans' nudges on open maps. Only corners where both sides are the map's edge change. Abyss-band
  ends at the edge are real cliff corners and keep their bevel. This needs a small drawing package and a golden
  re-record.
- **(c) Keep drawing the bevel but let units stand in the map corner anyway.** Not recommended: it brings back the
  overhang over the void that your Q0146 answer removed.

**Recommendation: (a)**, since it is the rule you chose, with no exception to explain. (b) is a reasonable choice if
you prefer StarCraft II's square playable corners.

## Answer

(a) Keep the bevel at the map's outer corners — agreed. Keeping the 45° bevel everywhere a cliff meets void keeps visual and simulation rules uniform with no special case, and Amendment 4 already handles the open-map triangulation nudges.

## Resolution

Followed as answered: the map's outer corners keep their bevel in the drawing and in the simulation, like every other
convex cliff corner. Plan [`2026-12-02-diagonal-cliff-walkability`](../../plans/2026-12-02-diagonal-cliff-walkability.md)
Amendments 4 and 5, WP4b on branch `b250-wp4b`, built it that way from the start (A4.1's default), so no change was
needed. The triangulation changes the corner bevels cause on open maps are bounded by Lemma L-6 and guarded by T-BM3;
the worlds they move are classified (i-m) in the plan's evidence §14.
