# Q0170: Lurker spines over the void — keep your Q0169 choice as a deliberate deviation, now that StarCraft II has no such limit?

- **Asked:** 2026-12-03 (follows Q0169; bug B-177)
- **Blocking:** no
- **Default until answered:** (b) no change. The spines keep hitting at every point, which is what 5.0.14 does. Nothing is built.

## Background

In Q0169 you chose (a): Lurker spines should hit only over walkable ground, never over the void (`Abyss`) or off the
map. That question said StarCraft II has this rule, citing `swarm` EffectData:3023 (`CliffLevelGE1`).

That source was incomplete. The later `voidmulti` data layer, which 5.0.14 also loads, overrides the same entry:

```xml
<CEffectEnumArea id="LurkerMPSearch">
    <AreaArray index="0" Radius="0.5"/>
    <ValidatorArray index="0" value="WeaponInRange"/>
</CEffectEnumArea>
```

(`voidmulti` EffectData:820–823.) The indexed entry replaces the cliff-level check with a weapon-range check. So in
5.0.14 the spines have **no** cliff-level limit. They hit over the void too, which is what our game does today. We
already use the 0.5 radius from the line just above.

Who is affected: only the Lurker analogue, and only at a void edge (for example on the showcase map). Building (a)
would add a field to the checksum, so the recorded replays would need a re-record and a full plan.

## Options

- **(a) Keep "not over the void" as a sanctioned deviation.** It looks cleaner at void edges, but differs from 5.0.14.
  It needs a small plan and a checksum schema step.
- **(b) No change (default).** This matches 5.0.14; B-177 is closed as not a bug.

**Recommendation: (b)**, because unit mechanics follow 5.0.14 unless you name a deviation.

## Answer

(b) No change — agreed. Matches StarCraft II 5.0.14 (`voidmulti` EffectData:820–823 replaces `CliffLevelGE1` with `WeaponInRange`). Close B-177 as not a bug and avoid any checksum schema change.

## Resolution

Answered (b) by the owner on 2026-12-03 (`5ec0faef`). Nothing is built: Lurker spines keep acting at every point, as
5.0.14 does. B-177 is closed as not a bug in `DESIGN.md` §4. The unbuilt design in `~/scratch/b177/` is not used.
Closed 2026-12-03 by the orchestrator.
