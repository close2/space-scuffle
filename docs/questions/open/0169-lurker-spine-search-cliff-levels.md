# Q0169: Where may the Lurker's spines hit? StarCraft II says "cliff level 1 or higher"; our maps number levels differently

- **Asked:** 2026-12-03 (bug B-177; plan `2026-11-23-splash-cliff-levels` §14 F-1; triage in plan
  `2026-12-02-small-fixes-round`)
- **Blocking:** no
- **Default until answered:** (a). Nothing is built until a package is scheduled; when it is, it builds (a).

## Background

When a Lurker attacks, a line of spines bursts from the ground towards its target and damages ground units along the
line. In StarCraft II 5.0.14 each point of that line first checks the ground under it, and does nothing unless the
ground's **cliff level is 1 or higher** (`LurkerMPSearch` uses the check `CliffLevelGE1`; `swarm` EffectData:3022–3030,
`core` ValidatorData:671–675). Our Lurker analogue's spines hit at every point, whatever lies below (bug B-177).

The difficulty is the numbering. As far as we can tell (the game data does not say it; it is how the map editor
numbers its cliff levels), level 0 in StarCraft II is the bottom of the map, below the ground players walk on: the
empty space off the edge of a platform map, for example. Ordinary ground is level 1 or higher. So the check means, in
practice, "not over the void".

Our maps count from 0 for **ordinary ground**: every flat test map and every matrix battle is level 0, and our levels
go up to 3. The void is not a level for us; it is a terrain kind, `Abyss` (used on the showcase map). Copying the
rule's number literally would make the Lurker hit nothing on any flat map.

Who is affected: only the Lurker analogue (`burrow_scorpion`). Where it matters: a target standing within about
0.6 world units of the void's edge, when the spine point next to it lies over the void, and the spines' look over
the void.

## Options

- **(a) "Not over the void" (default).** A spine point hits only where the ground under it is walkable terrain of
  any of our levels; over `Abyss` or off the map it does nothing (and shows nothing). This reads the game's level 0
  as our `Abyss`, and the game's levels 1 and up as our levels 0 and up. Every flat map behaves as today.
- **(b) Copy the number.** A spine point hits only on our level 1 or higher. The Lurker would never hit on level-0
  ground, which is every flat test map and the matrix. Not recommended.
- **(c) No limit.** Keep today's behaviour and record the difference as sanctioned. Simplest, but it differs from
  StarCraft II at void edges.

**Recommendation: (a).** It keeps the rule's meaning (spines do not appear over the void) and changes nothing on
ordinary ground.

## Answer

(a) "Not over the void" — agreed. A spine point hits on walkable terrain of any of our levels (0..=3) and does nothing (and does not render) over `Abyss` or off-map, preserving StarCraft II's `CliffLevelGE1` intent without breaking flat level-0 maps.
