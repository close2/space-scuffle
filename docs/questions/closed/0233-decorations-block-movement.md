# Q0233: Should map decorations (trees, rocks, ruins) ever block movement or sight?

- **Asked:** 2026-12-16
- **Blocking:** no
- **Default until answered:** (a), decorations are presentation only, and tall ones stand only where the map is
  already unpathable or a line-of-sight blocker

## Question

You asked for a better map look with "visual stuff (like trees)". Plan `docs/plans/2026-12-16-map-look.md` adds
decorations (doodads): trees, rocks, shrubs, grass tufts, crystals, ruins and ground decals, placed by the map
editor and by a seeded scatter. A tall tree drawn on open ground would hide units walking "through" it, so the plan
lets tall decorations stand only on cells where units cannot walk, or on line-of-sight blocker cells (StarCraft II's
tall grass, which units walk through). Today's two maps have almost no such cells: 27 line-of-sight blocker cells
in all, and every other non-abyss cell is walkable. So trees will be few until maps make room for them.

- **(a) Decorations never block anything (recommended, default).** They are drawn only and are not part of the
  simulation. Small decorations (tufts, small rocks, decals) may lie on walkable ground. Tall ones go only on
  unwalkable or line-of-sight blocker cells, which a map author can flag in the editor. No battle, replay or test
  result changes.
- **(b) A "tree brush" in the editor also marks the cells under a tall decoration as not walkable and not buildable
  (optionally as a line-of-sight blocker).** This uses map flags the simulation already has, so no new simulation
  machinery is needed. Used on the shipped maps it changes their pathing, so recorded battles move and are
  re-recorded once, in a later amendment.
- **(c) Decorations become simulation objects with their own footprints**, like StarCraft II's doodad footprints. This
  is the most faithful option. It needs a new map entity type, a checksum format step and its own plan.

Everything in the plan is built under (a). (b) can be added later without redoing anything.

## Answer

(a) Decorations never block movement or sight (presentation-only; tall decorations only on unwalkable or line-of-sight blocker cells) — agreed (2026-12-16).
