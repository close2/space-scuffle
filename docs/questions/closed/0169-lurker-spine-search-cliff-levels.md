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

**Owner note (local SC2 wiki mirror, 2026-12-03):** A local read-only StarCraft II wiki mirror is now available on this machine at `~/scratch/sc2-wiki/` for checking engine/editor/unit mechanics that are not stated explicitly in the 5.0.14 XML game data:
- `~/scratch/sc2-wiki/sc2mapster/` (916 pages, `INDEX.tsv`) — SC2Mapster Wiki (editor, data fields, validators, effects, behaviors, terrain)
- `~/scratch/sc2-wiki/starcraft-fandom/` (455 pages, `INDEX.tsv`) — StarCraft Wiki (SC2 Terran/Protoss/Zerg units, buildings, attributes, gameplay)
- Refresh/extend via `~/scratch/sc2-wiki/mirror_sc2_wiki.py` (MediaWiki API; Liquipedia is currently gated by Cloudflare Turnstile 429 on this IP).
Use it as a secondary reference alongside SC2 5.0.14 game data (which remains authoritative where it speaks); content is CC-BY-SA-3.0 local reference only — never copy wiki text into shipped game files.

## Resolution

Answered (a) by the owner on 2026-12-03 (`12a25245`). B-177 in `DESIGN.md` §4 now records the answer and stays open
until it is built: a Lurker spine point acts on walkable terrain of every level (0 to 3) and does nothing, and draws
nothing, over `Abyss` or off the map. The work belongs to plan `2026-11-23-splash-cliff-levels` §14 F-1, which
now has its level mapping. The owner's note on the local wiki mirror (`~/scratch/sc2-wiki/`, a secondary reference
behind the 5.0.14 game data) applies to all agents. Closed 2026-12-03 by the orchestrator.

**Correction (orchestrator, 2026-12-03).** The B-177 builder found that this question's background is incomplete:
`voidmulti` EffectData:820–823 overrides `LurkerMPSearch`'s validator at index 0 with `WeaponInRange`, replacing
`swarm`'s `CliffLevelGE1`. In 5.0.14, the Lurker's spines therefore have **no** cliff-level limit, and option (c) is
the game's behaviour. Nothing was built under (a). The owner is asked again in Q0170.
