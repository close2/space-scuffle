# Blueprint: StarCraft II 5.0.14 mechanic gaps — one batch closing ten bug rows

This plan closes ten open rows of the bug register (`DESIGN.md` §4), each left open by the plan that found it:

| Row | Gap | Found by |
|---|---|---|
| B-336 | Bunker and Sensor Tower Salvage (`SalvageEffect`) | [`2026-12-09-bunker-garrison`](2026-12-09-bunker-garrison.md) F-B1 |
| B-337 | The Bunker's rally (`Rally,Rally1`) | the same plan, F-B2; [`2026-12-09-nydus-network`](2026-12-09-nydus-network.md) D-5 |
| B-344 | The Baneling analogue's Explode command (`Explode`) | [`2026-12-08-zerg-burrow`](2026-12-08-zerg-burrow.md) F-3 |
| B-343 | The unburrow autocast of seven burrowing rows | the same plan, F-2; [`2026-12-07-autocast-toggle`](2026-12-07-autocast-toggle.md) F-4 |
| B-346 | Foundations keep their full armour (`ArmorDisabledWhileConstructing`) | [`2026-12-09-nydus-network`](2026-12-09-nydus-network.md) F-N5 |
| B-340 | Entering an immobile or plane-changing mode stops at once (`WaitUntilStopped 0`) | [`2026-12-09-permanent-cloak-and-thor-modes`](2026-12-09-permanent-cloak-and-thor-modes.md) F-7 |
| B-341 | A mode channel cannot be cancelled (Thor payload switches) | the same plan, F-1 |
| B-97 | A burrow cannot be cancelled while it runs (same cause as B-341) | deviation-fixes WP18; zerg-burrow F-1 |
| B-333 | Abduct on a Viking analogue does not order its mode switch | [`2026-12-08-liberator-defender-viking-landing`](2026-12-08-liberator-defender-viking-landing.md) F-3 |
| B-326 | A unit under Neural Parasite cannot build, warp or morph | [`2026-12-08-control-spells`](2026-12-08-control-spells.md) §16 |

and one found while planning it:

| Row | Gap |
|---|---|
| **B-361** (new) | A Baneling analogue that is killed does not burst: 5.0.14's `BanelingExplode` runs `VolatileBurst` on death (`liberty` BehaviorData:1141–1149) |

The rows are small and independent, but each touches the checksum, the goldens or a matrix battle, so the owner's
rule of 2026-12-12 applies: they land as **one batch**, with **one schema step** (90), **one golden re-record** and
**one package gate**. The work packages are ordered for that: latent mechanics first (commands, toggles off by
default and admission rules that no shipped world exercises), then the one hashed field, then the rows that move
battles, then a single re-record.

A full plan is required (charter §6): new mechanics (Salvage, detonation, a mode-leave autocast, cancellable and
gliding mode channels), new hashed state and a checksum schema bump, changes that move battle outcomes, across
`sim_types`, `sim_core`, `client` and the catalog.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-12 against `main` at
`d370752f` (checksum schema 89; `UnitOrder` tag 32 `CancelChannel` the last taken). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.3; WP0 settles them before any code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; B-361 |
| Charter §3.3 / C5: no hardcoded identities; capabilities read from data | Standing rule | Every D names a data field; D-12 lists them. No rule names a unit, structure, mode or ability |
| Charter §1.2: no fake media | Standing rule | D-11: no clip is added or requested; Salvage and Explode reuse existing looks or none |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Owner 2026-12-12: batch landings, one golden re-record, one package gate | Followed | §11 (round structure), §6 |
| Q0162 and owner 2026-11-20: no fitting to test sets; judge on principled properties | Followed: every value is 5.0.14 data or an existing rule | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Followed | §8, WP9 |
| Owner 2026-11-29: allies nudge attackers only in their band; Hold Position never moves; enemies never push | Read; the glide (D-6) adds no push | D-6 |
| Nocturne Coven (plan [`2026-12-09-nocturne-coven-faction`](2026-12-09-nocturne-coven-faction.md)): derived rows copy every mechanic of their Swarm twin | Followed: every Swarm change reaches the twin through `faction_derivations.ron`; every new field is carried by `catalog/derivation.rs` | D-12, P-20 |
| Q0052 (sanctioned deviations) | Read; none touches these mechanics | — |
| Q0195 (closed): transport engine defaults | Kept (Bunker drops everyone at once; rally per Nydus D-5) | D-2 |
| Q0205 U-18 (open, default): set-down passengers take a structure carrier's rally as produced units do | Followed for the Bunker | D-2 |
| Open questions in `docs/questions/open/` (read 2026-12-12) | Only Q0205 (U-18) touches this plan | D-2 |
| New owner question | [Q0216](../questions/open/0216-mechanic-gaps-engine-details.md) (engine details U-37 to U-44); the plan proceeds on its defaults | §13 |

---

## 1. Summary

- **Mode channels (B-341, B-97, B-340).** `UnitModeSpec` gains `interruptible_enter` / `interruptible_leave`
  (5.0.14 `Flags Interruptible` with a Cancel button) and `glides_to_rest` (5.0.14 `WaitUntilStopped 0`). The
  existing `UnitOrder::CancelChannel` and a non-queued order end an interruptible mode channel, returning the unit to
  the stance it was leaving. A gliding mode channel keeps the unit's velocity and decelerates it to rest instead of
  zeroing it. Data: the burrow-downs of nine rows and both directions of the Thor switch are interruptible; the Observer's
  Surveillance Mode, the Viking's Assault Mode and the Liberator's Defender Mode glide.
- **Detonation (B-344, B-361).** A new capability `detonation: Option<DetonationSpec>` names the weapon whose area a
  unit releases at its own position with no target, and whether it does so on death. A new ability effect
  `Detonate` (the Baneling's `Explode`, on both stances) releases it and kills the caster; a death by any cause but
  its own detonation releases it once, unless the unit is hidden (loaded). Chain bursts resolve in one reap pass in
  `EntityId` order.
- **Unburrow autocast (B-343).** `AutocastSource::LeaveMode(name)` and `UnitModeSpec::auto_leave` (range, planes,
  whether structures count): a settled unit in that mode whose switch is on leaves it by itself when a visible enemy
  that matches is within range. Off at creation; seven rows.
- **Neural Parasite (B-326).** `neural_parasite`'s `suppress_morph` becomes `false` (5.0.14 disables only
  `CAbilSpecialize`, the spray loadout, the Archon merge and transport): a controlled unit may build, warp in a
  structure and morph, as its current owner. A structure it lays belongs to its controller for good; a Drone-like
  builder returned by a cancel returns to its original owner.
- **Salvage (B-336) and the Bunker's rally (B-337).** A new ability effect `Salvage(SalvageSpec)` on a structure:
  refused while it carries cargo, it starts a 5 Normal s (89-tick) countdown during which the structure's abilities,
  loading and attacks are suppressed; damage taken ends it with no refund; at zero the structure is removed and 75 %
  of its cost is refunded. Data: the Bunker and Sensor Tower analogues. The Bunker row gains its rally (one line; the
  Nydus plan's D-5 code already sends set-down passengers along it).
- **Foundation armour (B-346).** `FoundationSpec::armor_disabled_while_constructing` (required on every structure
  row): while a foundation is under construction its life armour, upgrades included, is 0. True on 50 of the 51
  structure rows; false on the Nydus Worm analogue (5.0.14 sets 0 on the Worm alone).
- **Abduct on a plane-changing unit (B-333).** `EffectNode::CancelOrders` gains `restore_plane`: a unit whose modes
  change its plane is ordered back to the stance of the plane it holds at contact (5.0.14's `FighterMode` /
  `AssaultMode` orders), queued after a switch that is running. Abduct's contact node sets it.
- **Determinism.** One hashed field, `Entity::salvage_remaining_ticks`; schema **90** provisional; goldens and pins
  re-recorded once, at WP9, after the trace-identity probe at WP5 and the matrix restatement.
- **No new media.** Card buttons and a countdown bar only; no clip, prompt or shader.

---

## 2. What StarCraft II does

### 2.1 Sources

Data: StarCraft II 5.0.14.94342, the SC2Mapster SC2GameData copy (commit `5444e12f13`) in
`~/scratch/combat_wp3_data/`, layers `core` → `liberty` → `libertymulti` → `swarm` → `swarmmulti` → `void` →
`voidmulti` → `balancemulti`; the latest layer that sets a value wins; an element redefined without `parent` in a
later layer merges into the earlier one. `liberty AbilData:N` is line N of that layer's file. Time: 1 Normal s =
25 / 1.4 = 17.857 ticks, whole-tick periods rounded half up (S-5 of the deviation-fixes plan). Secondary:
`~/scratch/sc2-wiki/` (never copied into a shipped file). The armour census script is
`~/scratch/plan-gaps/armor_census.py` (scratch, not committed).

**Salvage and the Bunker's rally (B-336, B-337)**

| # | Source | What it says |
|---|---|---|
| G1 | `voidmulti` AbilData:1851–1862 (`SalvageEffect`, parent `Refund`) | A `CAbilEffectInstant` whose effect is `SalvageCombatAB`; `Transient`, `BestUnit`, `RequireTargetVision 0`, `<Cost/>` (no cost, and none of `liberty`'s −100 `SalvageBunkerRefund` cost) |
| G2 | `liberty` AbilData:143–153 (`Refund`, the parent) | `UninterruptibleArray` every stage; button face `Salvage` |
| G3 | `voidmulti` EffectData:2489–2494 (`SalvageCombatAB`) | Applies the behaviour `SalvageShared` to the caster; **`ValidatorArray HasNoCargo`** |
| G4 | `liberty` ValidatorData:1045–1048 (`HasNoCargo`) | `CValidatorUnitCompareCargo Type Load`, error `NotWhileOccupied` |
| G5 | `liberty` BehaviorData:9–30 (`Salvage`, the default `SalvageShared` inherits, :1197–1199) | **`Duration 5`**, `ExpireEffect ##id##` (= `SalvageShared`); `ModifyFlags DisableAbils`, `SuppressMoving`, `SuppressTurning`; `StateFlags SuppressAttack`, `SuppressCloak`, `SuppressDetection`, `SuppressRadar`; `BehaviorLinkDisableArray SensorTowerRadar` |
| G6 | `voidmulti` BehaviorData:1077–1088 (`SalvageShared`, merged) | **`DamageResponse Handled SalvageCombatRB`**, `ExcludeEffectArray BurndownDamage`, `Chance 1`: damage removes the behaviour (its `ExpireEffect` does not run: no refund) |
| G7 | `voidmulti` EffectData:2495–2500 (`SalvageCombatRB`) | Removes `SalvageShared` from the caster |
| G8 | `liberty` EffectData:2507–2516 (`SalvageShared`, the expire effect) | `ModifyFlags Salvage 1`, **`SalvageFactor` −0.75** on every resource: the unit is removed and 75 % of its cost is refunded |
| G9 | `voidmulti` UnitData:157–173 (Bunker) and :1528–1540 (Sensor Tower) | The Bunker's `AbilArray index 2` becomes `SalvageEffect` (replacing `liberty`'s toggle `SalvageShared` and so its `Off` Cancel button), index 3 `Rally`; card index 7 `SalvageEffect,Execute`. The Sensor Tower gains `SalvageEffect` and a Salvage button; costs 100/50 (:1534–1535) |
| G10 | `liberty` UnitData:6180–6208 (Bunker) | Card `SetBunkerRallyPoint` `Rally,Rally1` (:6201); cost 100 minerals |
| G11 | `swarm` BehaviorData:645–655 (a disabling buff) | Lists `SalvageShared` among behaviours it disables: confirms the link name, nothing more |
| G12 | `starcraft-fandom` `Sensor_tower` (secondary) | "With Patch 5.0.14, the sensor tower can be salvaged" |

**Explode and the death burst (B-344, B-361)**

| # | Source | What it says |
|---|---|---|
| E1 | `liberty` AbilData:460–464 (`Explode`) | `CAbilEffectInstant`, effect **`VolatileBurst`**, button `Explode`; no cost, cooldown, range or validator |
| E2 | `liberty` UnitData:9346, :9355 (`Baneling`); :9411, :9418 (`BanelingBurrowed`); `libertymulti` UnitData:104 | Both unit types carry `Explode` with a card button (2, 0) |
| E3 | `liberty` BehaviorData:1141–1149 (`BanelingExplode`), UnitData:9413 | A hidden buff on both unit types: **`DeathResponse Chance 1 Effect VolatileBurst`** |
| E4 | `liberty` EffectData:1739–1752; `voidmulti` :2333–2336 | `VolatileBurst` set: **`ValidatorArray CasterIsNotHidden`**; first `BanelingDontExplode` (removes `BanelingExplode`, so the burst never runs twice), then the friendly-target switch, `VolatileBurstU2` (structures, 80), `VolatileBurstU` (units, 16 +19 Light), `voidmulti`'s other-level fallback set, then `Suicide` |
| E5 | `liberty` EffectData:1753–1759; plan [`2026-11-23-splash-centres`](2026-11-23-splash-centres.md) S3–S6 | `VolatileBurstU`: `ImpactLocation CasterUnit`, area 2.2, `SearchFilters Ground;Player,Ally,Structure,…`. The weapon `VolatileBurst` runs the same set (`liberty` WeaponData:463–475): the attack, the command and the death share one effect |

**Unburrow autocast (B-343)**

| # | Source | What it says |
|---|---|---|
| A1 | `liberty` AbilData:2578–2597 (`BurrowBanelingUp`); `swarm` :1742–1744 | `Flags AutoCast 1` (no `AutoCastOn`: off at creation); `AutoCastRange 1`, `AutoCastCountMin 1`; filters `Ground,Visible;Player,Ally,Neutral,Missile,Stasis,Dead,Hidden`, to which `swarm` adds `Structure`; `AutoCastValidatorArray TargetNotChangeling` |
| A2 | `liberty` AbilData:2665–2686 (`BurrowHydraliskUp`) | `AutoCast`; range **5**; filters `Visible;Player,Ally,Neutral,Missile,Stasis,Dead,Hidden` (ground and air, structures count) |
| A3 | `liberty` AbilData:2711–2732 (`BurrowRoachUp`); `swarm` :73–75 | `AutoCast`; range **2**; filters `Ground,Visible;…,Air,…`, `swarm` adds `Structure` |
| A4 | `liberty` AbilData:2758–2779 (`BurrowZerglingUp`); `swarm` :79–81 | As A3 |
| A5 | `liberty` AbilData:2999–3020 (`BurrowQueenUp`) | As A2 (range 5, ground and air, structures count) |
| A6 | `liberty` AbilData:3210–3228 (`BurrowUltraliskUp`); `swarm` :76–78 | As A3 |
| A7 | `void` AbilData:360–382 (`BurrowRavagerUp`) | `AutoCast`; range 2; filters `Ground,Visible;Player,Ally,Neutral,Structure,…` |
| A8 | `liberty` AbilData:2622–2639 (`BurrowDroneUp`), :3087–3107 (`BurrowInfestorUp`); `swarm` :1675 (`BurrowLurkerMPUp`) | **No `AutoCast` flag** (the Infestor's carries filters and a range but no flag): no switch |
| A9 | `voidmulti` AbilData:102–280, `balancemulti` :102–240 | Re-time the unburrows; none changes `AutoCast`, its range or its filters |

**Mode channels (B-341, B-97, B-340)**

| # | Source | What it says |
|---|---|---|
| M1 | `liberty` AbilData:2554–2562, 2598–2606, 2641–2649, 2688–2696, 2734–2742, 2975–2983, 3064–3072; `void` :336–345; `swarm` :1651–1659 | `BurrowBanelingDown`, `…DroneDown`, `…HydraliskDown`, `…RoachDown`, `…ZerglingDown`, `…QueenDown`, `…InfestorDown`, `…RavagerDown`, `BurrowLurkerMPDown`: **`Flags Interruptible 1`** and a `Cancel` button |
| M2 | `liberty` AbilData:3194–3232 (`BurrowUltraliskDown`) | No `Interruptible` (B-97 notes it) |
| M3 | `liberty` AbilData:2578–3232 (every `Burrow*Up`) | No `Interruptible`, no Cancel |
| M4 | `swarmmulti` AbilData:138–204; `void` :561–620 (`ThorAPMode`, `ThorNormalMode`) | `Interruptible 1` and a Cancel button, both directions |
| M5 | `liberty` AbilData:1410–1453 (`AssaultMode`, `FighterMode`); `core` AbilData:505–515 (`CAbilMorph` default) | No `Interruptible`. The default `CAbilMorph` has **`WaitUntilStopped 1`** |
| M6 | `voidmulti` AbilData:41–42, `balancemulti` :41–42 (`AssaultMode`) | **`WaitUntilStopped 0`** (the Viking lands without first stopping) |
| M7 | `void` AbilData:1652 (`LiberatorMorphtoAG`) | **`WaitUntilStopped 0`**; not overridden later |
| M8 | `voidmulti` AbilData:1393, `balancemulti` :1223–1248, :1230 (`ObserverMorphtoObserverSiege`) | **`WaitUntilStopped 0`**; every section 0.75 Normal s; a `Mover` section (cloak/Thor plan O1) |
| M9 | `liberty` AbilData siege, unsiege, `LiberatorMorphtoAA`, `ObserverSiegeMorphtoObserver`, `FighterMode` | No `WaitUntilStopped 0` override: they wait to stop |

**Abduct on a Viking (B-333)**

| # | Source | What it says |
|---|---|---|
| Y1 | `swarm` EffectData:1440–1446 (`YoinkStartSwitch`) | Cases `IsVikingAir` → the Viking-air tree, `IsVikingGround` → the Viking-ground tree, default → the common tree |
| Y2 | `swarm` ValidatorData:863–872; `liberty` :789–799, :1781–1784 | `IsVikingAir` = a Viking (`SelectAlias` of `VikingAssault`) whose **mover is `Fly`**; `IsVikingGround` = a Viking whose mover is `Ground` |
| Y3 | `swarm` EffectData:1654–1690 (`YoinkSetVikingAir`) | Cancels orders (`Count 32`, `Uninterruptible`), unburrows, then **`YoinkIssueFighterModeOrder`** (`IssueOrder Abil FighterMode` on the target, not queued), then the abducted behaviour and the delayed flight |
| Y4 | `swarm` EffectData:1784–1816 (`YoinkSetVikingGround`) | The same with **`YoinkIssueAssaultModeOrder`** (`AssaultMode`) |
| Y5 | M5 | Neither Viking morph is `Interruptible`: an order issued while one runs takes effect after it |
| Y6 | `swarm` EffectData:1498–1531 (`YoinkSet`, the common tree) | Cancels orders and unburrows; issues no morph (the control-spells plan D-8 keeps a running mode channel) |

**Neural Parasite (B-326)**

| # | Source | What it says |
|---|---|---|
| N1 | `liberty` BehaviorData:557–576 (`NeuralParasite`) | `Player Caster`; disables **only** `AbilClassDisableArray CAbilSpecialize` and `CAbilTransport`, the links `ArchonWarp` and three `Spray*`, and `SuppressPassenger`; `Channeled`; removed when the unit is hidden (`RemoveValidatorArray NotHidden`) |
| N2 | `core` AbilData:907–1012; `liberty` :185–386 (`LoadOutSpray`) | `CAbilSpecialize` is the spray loadout class: **builds (`CAbilBuild`), morphs (`CAbilMorph`) and trains are not disabled** |
| N3 | `liberty` EffectData:965–995; BehaviorData:1442–1457; ValidatorData:884–886, :2999–3003 | `NeuralParasitePersistentSet` first applies `NeuralParasiteDrone` to a Drone (`IsDrone`): the same control with **no channel and no hidden check**, removed only once the unit is **not hidden and no longer under `NeuralParasite`**. So a controlled Drone that hides inside a structure it starts stays controlled; the structure is the controller's; a Drone returned by a cancel, visible and free of the parasite, goes back to its owner |
| N4 | `starcraft-fandom` `Infestor`:129 (secondary) | "Workers taken by neural parasite can construct buildings while under the parasite's control" |

**Foundation armour (B-346)**

| # | Source | What it says |
|---|---|---|
| R1 | `liberty` UnitData (census by `armor_census.py`) | **`FlagArray ArmorDisabledWhileConstructing 1`** on every 5.0.14 unit type our 51 structure rows stand for (Command Center … Ultralisk Cavern, Creep Tumor, Creep Tumor Burrowed), none overridden to 0 by a later layer |
| R2 | `voidmulti` UnitData:1106; `balancemulti` :1010 (`NydusCanal`) | `ArmorDisabledWhileConstructing 0`: the Nydus Worm keeps its armour (and its +2 emergence buff, Nydus plan N10) |
| R3 | The flag's name | It names armour, not shield armour: *verify* V-6, Q0216 U-43 |

Not stated by any source read (Q0216, U-37 to U-44): how a fractional refund rounds; which damage ends a Salvage;
how the unburrow autocast measures range and how often it checks; whether a non-queued order ends an interruptible
mode channel; who pays and who is charged supply for a controlled unit's morph; how an abducted Viking that is
mid-switch ends; whether the disabled armour includes upgrades and shield armour; how a gliding unit decelerates.

### 2.2 The rules that follow

1. **Salvage** (G1–G9): an own completed structure with the ability and no cargo may salvage, at once. For
   5 s = 89.29 → **89 ticks** it cannot use abilities (load, unload, rally, produce, research), attack, detect or
   cloak. If it takes damage in that time the salvage ends with no refund. At zero it is removed (no death effect;
   its cargo is empty by rule) and **75 %** of its cost is refunded to its owner: the Bunker analogue 100 → **75**
   minerals; the Sensor Tower analogue 100/50 → **75 minerals, 37 gas** (U-37 default, rounding down). There is no
   Cancel button.
2. **The Bunker's rally** (G9, G10): the Bunker has a rally; passengers it sets down take it (Nydus plan D-5).
3. **Explode** (E1, E2): a Baneling, burrowed or not, may detonate at once by command: its burst at its own position
   strikes the area (units 16 +19 Light, structures 80, Melee and level rules as the attack), then it dies.
4. **The death burst** (E3, E4): a Baneling that dies, by any cause other than its own burst, bursts once where it
   dies, unless it is hidden (in a transport or hold). A Baneling killed by another's burst bursts in turn.
5. **Unburrow autocast** (A1–A9): off at creation; when on, a burrowed unit unburrows by itself when at least one
   visible enemy that the filters admit is within range: Baneling 1 (ground, no structures), Roach, Zergling,
   Ultralisk, Ravager 2 (ground, no structures), Hydralisk, Queen 5 (ground and air, structures count). Drone,
   Infestor and Lurker have no switch.
6. **Cancel and interrupt** (M1–M4): an interruptible mode channel (the nine burrow-downs, both Thor switches) ends
   on Cancel or on a non-queued order (U-40), and the unit stays in the stance it was leaving. Unburrows, the
   Ultralisk's burrow, siege, landing and take-off are not interruptible.
7. **Gliding into a mode** (M5–M9): the Observer's Surveillance Mode, the Viking's Assault Mode and the Liberator's
   Defender Mode begin while the unit still moves; it decelerates to rest during the channel. Every other mode waits
   until stopped.
8. **Abduct on a Viking** (Y1–Y6): after the order cancel, an abducted Viking is ordered into the stance of the plane
   it is on at contact; a switch already running finishes first (it is not interruptible), so a Viking caught
   mid-landing lands, then takes off again; a Viking already in that stance is unchanged.
9. **Neural Parasite** (N1–N4): a controlled unit may build, warp in a structure and morph as its controller; it
   still cannot board, load or unload, or merge. A structure it starts is its controller's. A builder that hides
   inside its structure stays controlled while hidden; when a cancel returns it, it returns to its original owner.
10. **Foundation armour** (R1–R3): every structure but the Nydus Worm has 0 life armour while under construction.

### 2.3 Verify items (settled by WP0 before any code)

| # | Item | How |
|---|---|---|
| V-1 | `apply_splash` with an attacker-impact area and no target strikes structures with `structure_strike` exactly as the attack does (B-82) | Read `combat_resolution.rs` `resolve_instant_shot`, `area_at_attacker`, `combat.rs` `structure_strike_against`; a scratch test |
| V-2 | Where an entity's death is detected and reaped, and whether a burst there can add deaths in the same pass deterministically | Read the reap phase (`world/` reap, `apply_damage`); record the order |
| V-3 | A structure row's `abilities` accept an `InstantSelf` cast through `CastAbility` (only `TargetPosition` and `ToggleMode` are on structures today) | Read the cast admission for structures |
| V-4 | How a Consumed builder (faction-construction plan) hides and returns, and which owner its structure takes | Read `production/construction.rs`, the builder's hide and cancel paths |
| V-5 | The morph admission's resource and supply readers for a controlled unit (`supply_owner`) | Read `production/morph.rs` admission |
| V-6 | Shield armour under `ArmorDisabledWhileConstructing`: the 5.0.14 engine reads the flag for life armour only | No data states it: U-43's default |
| V-7 | Every mode with a finite deceleration whose 5.0.14 morph waits to stop (M5's default): whether today's instant stop differs from "decelerate, then channel" by more than one tick | Census of `units.ron` modes against their stance's deceleration; register a bug if any differs |
| V-8 | The client card already shows `CastAbility` buttons for structure abilities and `InstantSelf` unit abilities from data, and the Cancel button from `channel_is_cancelable` | Read `battle_hud/card.rs`, `battle_hud/catalog.rs` |

A finding that contradicts §2.2 or a Q0216 default fires S-G9.

---

## 3. Diagnosis (on `main` `d370752f`, read from the code)

- **Mode channels.** `Entity::begin_mode_channel` (`entity.rs`) sets `channeling_remaining_ticks`, `is_immobile`,
  `unpushable` and `pending_ability`; `start_mode_switch` and the `SiegeModeToggle` arm of `commit_cast`
  (`world/abilities.rs`) then zero `velocity`. `upkeep_entity` (`world/upkeep.rs`) counts the channel down and
  applies the transition. Nothing ends it early: `UnitOrder::CancelChannel` (`world/channels.rs`
  `admit_cancel_channel`) reads only `Entity::channel`, the spell channel; a non-queued order waits while the unit is
  action-locked. Hence B-341, B-97 and B-340.
- **Detonation.** `WeaponSpec::suicide_on_attack` kills the attacker in `dispatch_shot` after `resolve_instant_shot`
  has applied the attacker-impact splash. No path releases a weapon without a target or on death; the burrowed
  stance has `ground_weapon_override: Some(None)` and `abilities: Only([])`. Hence B-344 and B-361.
- **Autocast.** `AutocastSource` has `AttackDash`, `Morph`, `AcquireExcluded`; the mask is hashed (one `u8`). No
  source names a mode. Hence B-343.
- **Neural Parasite.** `statuses.ron` sets `suppress_morph: true` on `neural_parasite` (its comment reads
  `CAbilSpecialize` as a morph class, which N2 corrects); `status_suppresses` (`world/commands.rs`) then refuses
  `Morph`, `WarpIn`, `Build`, `Construct`, `Produce`, `Research`, and `upkeep` skips the automatic morph. Hence
  B-326.
- **Salvage.** No ability effect removes a structure with a refund; structure rows have `abilities` (the Creep Tumor,
  the Nydus Network) but no instant one. The Bunker row has no `rally`; `give_rally_order(carrier, passenger)` after
  a set-down already exists (Nydus D-5). Hence B-336 and B-337.
- **Foundation armour.** `combat.rs` `constructing_armor` adds `FoundationSpec::constructing_armor_bonus` while under
  construction (the Nydus Worm's +2); nothing removes the archetype's armour. Hence B-346.
- **Abduct.** `ability_effects.ron` `abduct_contact` is `CancelOrders((force_unburrow: true))`, then the status and
  the flight; the comment records that a mode channel continues (control-spells D-8). No order to the matching
  stance is issued. Hence B-333.

---

## 4. Design decisions

### D-1. Salvage: an ability effect with a hashed countdown (B-336)

- New `AbilityEffectSpec::Salvage(SalvageSpec)` in `sim_types::commands`:
  `SalvageSpec { duration_ticks: u16, refund_fraction: SimScalar, ended_by_damage: bool }`, catalog data, not hashed.
  Valid only on an `InstantSelf` ability of a **structure** row (catalog validation: positive duration, fraction in
  (0, 1]). Rows: `fortress_bunker_dome` and `radar_beacon_dome` gain
  `(name: "Salvage", target_kind: InstantSelf, energy_cost: 0.0, cooldown_ticks: 0, cast_range: 0.0,
  effect: Salvage((duration_ticks: 89, refund_fraction: 0.75, ended_by_damage: true)))` with G1–G9 cited.
- **Admission** (the existing `CastAbility` path, V-3): refused with a new `GameCommandError::CarrierOccupied` while
  the structure carries any passenger (`HasNoCargo`, G3, G4); refused while under construction, while a salvage runs,
  and for another player's structure. No resources change at admission.
- **State:** `Entity::salvage_remaining_ticks: u16` (hashed, §6), set to `duration_ticks` at commit.
- **While it runs** (G5): `Entity::is_salvaging()` is read by the cast admission (every ability refused), the
  transport admission (Load, Load All, Unload refused), production and research admission (refused; a queue already
  running keeps running, as 5.0.14's `DisableAbils` stops issuing, not progress: *verify* with V-3, else record),
  rally (`SetRally` refused), target acquisition and firing (no attack: `SuppressAttack`), detection
  (`collect_sights` gives it no detection: `SuppressDetection`) and the Sensor Tower's radar (none modelled; nothing
  to suppress). It does not hide the structure, change its targetability or its vision.
- **Damage ends it** (G6, U-38 default): any strike or effect damage that reaches it (its life or shields drop, or the
  strike lands and is fully absorbed by armour to the 0.5 floor) sets `salvage_remaining_ticks = 0` with no refund.
  There is no burn-down damage in the project, so `ExcludeEffectArray BurndownDamage` has nothing to exclude (F-G4).
- **Completion** (G8): `upkeep` counts it down; on the tick it reaches 0 from 1, the structure is removed by the reap
  path that removes a cancelled foundation (no death effects, no death spawns, no kill credit, its supply provided
  released), and its owner gains `floor(refund_fraction × cost)` of each resource (U-37: 75, and 75/37). The record
  `SalvageRecord { entity, player, refund }` is published for the feed (§5).
- **No cancel** (G9): the Bunker's `liberty` `Off` button is gone in `voidmulti`; `ended_by_damage` is the only early
  end.

### D-2. The Bunker's rally (B-337)

One data line on `fortress_bunker_dome`: `rally: Some((max_waypoints: 32, slots: [(label: "Set Rally Point")]))`,
citing G9/G10. The Nydus plan's D-5 code sends each passenger the Bunker sets down along the route
(`give_rally_order`), as a produced unit (Q0205 U-18 default). No code.

### D-3. Detonation: one capability for the command and the death (B-344, B-361)

- New `ArchetypeCapabilities::detonation: Option<DetonationSpec>`:
  `DetonationSpec { weapon: WeaponSlot, on_death: bool }` (`WeaponSlot::Ground` / `Air`, the archetype's authored
  default-stance weapon), catalog data. Validation: the named weapon exists on the default stance, is
  `suicide_on_attack`, and has an attacker-impact `splash` (the only shape whose area does not need a target).
- New `AbilityEffectSpec::Detonate` on an `InstantSelf` ability; valid only on an archetype with `detonation`.
  Admission: the caster is alive, not hidden, not stunned; it is allowed while moving, burrowed or in a mode channel
  (5.0.14's `CAbilEffectInstant` has no stage that waits). Commit: the **detonation** runs (below).
- **The detonation** (`combat_resolution.rs`, one new function `resolve_detonation(unit)`): builds the shot of the
  named weapon from the archetype (with the owner's upgrades, as an attack would), at the unit's position and level,
  with **no target**, and calls the existing attacker-impact path (`area_at_attacker` without an aim,
  `apply_splash(…, None)`); the other-level fallback, which needs a target, is skipped. It then marks the unit
  `detonated` and sets its life and shields to 0, exactly as `dispatch_shot` does for a suicide. The weapon's splash
  presentation (`acid_burst`) is emitted as for the attack.
- **The death burst** (`on_death: true`): in the reap phase, before removal, each dead unit with `detonation.on_death`
  that is not `detonated` and not hidden runs the detonation once (E3, E4). Bursts run in `EntityId` order; a burst
  that kills further such units adds them to the same pass, which repeats until no new burst arises (bounded by the
  entity count; V-2). `Entity::detonated: bool` is set by every detonation and by the suicide of an attack; it lives
  only between a death and its reap in the same tick, so it is never seen by the checksum (§6).
- **Data.** `volatile_tick` gains `detonation: Some((weapon: Ground, on_death: true))`, an ability
  `(name: "Explode", target_kind: InstantSelf, …, effect: Detonate)` after Burrow, and its burrowed stance's
  `abilities: Only(["Explode"])` (E2). The Coven twin inherits all three.
- `on_death` is authored `false` until WP7 so that WP2 moves no battle (§11).

### D-4. Unburrow autocast: a mode-leave source (B-343)

- `AutocastSource::LeaveMode(String)` and `AutocastKey::LeaveMode { mode: ModeIndex }` (the mode's index on the
  archetype; the derivation copies it). `same_capability` compares the mode names.
- `UnitModeSpec::auto_leave: Option<AutoLeaveSpec>`:
  `AutoLeaveSpec { range: SimScalar, ground: bool, air: bool, structures: bool }` (5.0.14 `AutoCastRange`,
  `AutoCastFilters`). Validation: an archetype that declares `LeaveMode(m)` has a mode `m` with `auto_leave`, and
  vice versa; range positive.
- **Rule** (`world/upkeep.rs` beside the automatic morph, before acquisition): a unit whose switch is on, settled in
  mode `m` (no channel running, alive, not hidden, not stunned, no order queued) leaves `m` by itself — the same
  leave a player's toggle starts, through `start_mode_switch` with the leave timing — when at least one unit is
  within `range` of it edge to edge (U-39) that is an enemy of its owner, visible to its owner (detected if cloaked
  or burrowed), not hidden, alive, on an admitted plane, and a structure only if `structures`. The search uses the
  existing spatial query, so the cost is proportional to burrowed units with the switch on (none in shipped worlds).
- **Data** (A1–A7): `rhino_beetle` (2, ground), `razor_mantis` (2, ground), `volatile_tick` (1, ground),
  `mortar_stag` (2, ground), `stag_behemoth` (2, ground), all with `structures: false`; `thorn_viper` and
  `hive_matron` (5, ground and air, `structures: true`). Each row's `autocasts` gains
  `(source: LeaveMode("burrowed"), name: "Unburrow", on_at_creation: false)`. `nectar_worker`, `burrow_scorpion`
  and `mycelium_shaman` get none (A8). The Coven twins inherit.
- `TargetNotChangeling` has nothing to exclude (no changeling analogue; F-G5).

### D-5. Interruptible mode channels (B-341, B-97)

- `UnitModeSpec` gains `interruptible_enter: bool` and `interruptible_leave: bool` (`#[serde(default)]` false),
  catalog data.
- `channel_is_cancelable(unit)` (`world/channels.rs`) also answers true for a unit in a mode channel whose direction
  is interruptible; `admit_cancel_channel` then **ends the mode channel at once** in the command phase (no teardown
  exists for a mode channel): `channeling_remaining_ticks = 0`, `pending_ability = None`, and `is_immobile`,
  `unpushable` restored to the stance it was leaving (the same restore `leave_mode`/the stance flags use). The unit
  stays in, or returns to, the stance it was leaving; nothing was paid, so nothing is refunded.
- A **non-queued order** given to a unit in an interruptible mode channel also ends it this way before the order is
  committed (U-40 default, as the control-spells V-1 rule for spell channels); a queued order waits, as today.
- **Data** (M1, M4): `interruptible_enter: true` on the burrowed mode of `nectar_worker`, `razor_mantis`,
  `volatile_tick`, `rhino_beetle`, `thorn_viper`, `hive_matron`, `mycelium_shaman`, `mortar_stag`,
  `burrow_scorpion`; **not** on `stag_behemoth` (M2); `interruptible_enter: true` and `interruptible_leave: true` on
  `colossus_mech`'s `high_impact` (M4). No leave direction of a burrow (M3).

### D-6. Gliding into a mode (B-340)

- `UnitModeSpec::glides_to_rest: bool` (`#[serde(default)]` false; 5.0.14 `WaitUntilStopped 0`).
- When a channel into such a mode begins, `start_mode_switch` does **not** zero `velocity`. During the channel the
  unit has no goal: each tick its velocity shrinks by the deceleration of the stance it is leaving (U-44) toward
  zero, and the position integrates through the existing movement step with collision against terrain and units
  (`is_immobile` is set as today, so it gains no new goal and no push). A `landing` glide (the Viking) starts at its
  `glide_from_ticks` from wherever the coast has brought it.
- Rows (M6–M8): `stealth_eye_orb` `surveillance`, `vector_interceptor` `assault_mode`, `sky_bastion`
  `defender_mode`. B-340 is restated to cover the three.
- Modes that wait to stop (M5, M9) keep today's instant stop; V-7 checks that the difference is at most one tick on
  every such row (all have instant deceleration or are already at rest when ordered), else a bug row is registered.

### D-7. Neural Parasite builds, warps and morphs (B-326)

- `statuses.ron` `neural_parasite`: `suppress_morph: false`, its comment corrected (N1, N2). The field and its
  readers stay (no other status sets it today; it remains for a future status that disables morphs).
- What follows from existing rules, and is tested (P-14 to P-16):
  - Admission reads the **current owner** for resources, tech and placement, as every order does. A structure
    laid by a controlled worker is created for the current owner and keeps it when the parasite ends.
  - A **Consumed** builder (V-4) that hides inside its foundation: the parasite's channel ends as for any hidden
    bearer (5.0.14 `NotHidden`), but the builder stays its controller's while hidden (N3). No new status flag is
    needed: the hide path records the builder's original owner (`controlled_from`) with the foundation, so a
    cancel returns it **to its original owner** (N3: removed once visible and free of the parasite). *Verify* V-4; if the hide path cannot carry it, record a
    one-field amendment.
  - A **morph** of a controlled unit is paid by the current owner; the supply delta is charged to the supply owner
    (`controlled_from`), as V-4 of the control-spells plan makes every supply reader do (U-41). The morphed unit
    keeps the status (morph keeps statuses, `rebind_archetype`) and returns to its owner when it ends.
  - Merge (no Archon analogue) and transport stay refused.

### D-8. Foundation armour (B-346)

- `FoundationSpec::armor_disabled_while_constructing: bool`, **required** in every structure row's foundation (no
  serde default, so a new row must state it; the Coven derivation copies it).
- `combat.rs`: `constructing_armor` becomes `constructing_armor(archetype, under_construction) -> ArmorDuring`
  returning either the bonus (today) or `Disabled`; `mitigate_strike` reads life armour as 0 when `Disabled`
  (archetype armour, armour-class upgrade levels and stat modifiers alike; U-43), leaving shield armour and
  `ignores_armor` as they are. Every armour reader (weapon strikes, effect `Damage` nodes, splash) goes through it;
  WP6 lists them and P-18 strikes each.
- Data (R1, R2): `true` on 50 rows, `false` on `tunnel_maw_dome` (whose `constructing_armor_bonus: 2.0` stays).

### D-9. Abduct restores the plane (B-333)

- `EffectNode::CancelOrders` gains `restore_plane: bool` (`#[serde(default)]`).
- When set and the target has a `SwitchMode` ability whose mode's `locomotion` changes the mover type (a capability
  read from data, never a unit), the node notes the plane the target occupies **now** (its settled stance's mover; a
  unit mid-channel occupies the plane of the stance it is leaving). After the cancel, if the switch the unit will end
  in (the running channel's result, else its stance) is on another plane, the node **queues** `UnitOrder::SwitchMode`
  toward the stance of the noted plane; a running channel is not interrupted (Y5). A unit already in that stance gets
  nothing (Y3/Y4 on a settled Viking are no-ops).
- `ability_effects.ron` `abduct_contact`: `CancelOrders((force_unburrow: true, restore_plane: true))`, citing Y1–Y4.
- U-42: the noted plane is the settled stance's, where 5.0.14 reads the mover, which changes at the morph's `Mover`
  section; the two differ only inside a landing's glide window.

### D-10. What does not change

- Spell channels, their pass and `ChannelEnd` (D-5 adds no reason: a mode channel ends at once).
- The suicide attack, its timing and its splash (D-3 only adds callers of the same splash).
- Transport rules other than the salvage refusal; the Nydus D-5 rally code.
- Movement and steering: D-6 reuses the movement step with no goal; S-G3 guards it.

### D-11. Presentation (client and player view)

- Card (V-8): Salvage on the Bunker and Sensor Tower cards; Explode on the Baneling and its burrowed stance; the
  Cancel button for an interruptible mode channel (the existing spell-channel button, whose predicate D-5 widens);
  the Unburrow autocast's right-click switch (the existing autocast button path); the Bunker's Set Rally Point.
- `PlayerView` / `RenderSnapshot`: `salvage_remaining_ticks` on own structures (a countdown bar, the existing
  progress-bar drawing); `SalvageRecord` and `DetonationRecord` for the feed.
- No new clip, prompt, flipbook or shader: the detonation reuses `acid_burst`; a salvaged structure disappears as a
  cancelled foundation does (S-G6).

### D-12. No identity in code; the derived rows

Every rule reads a field: `SalvageSpec`, `DetonationSpec`, `AutoLeaveSpec`, `interruptible_*`, `glides_to_rest`,
`armor_disabled_while_constructing`, `restore_plane`, and the existing status flag `suppress_morph`. `catalog/derivation.rs` destructures
archetypes exhaustively; each new field gets its arm there (copied unchanged), and P-20 loads the Coven and checks
each twin.

### D-13. Alternatives considered

- **Detonate as an effect tree** (Search + Damage + a new kill-caster node): rejected; it would duplicate the
  weapon's damage, upgrades, structure strike and level rules that the attack already resolves (B-82, B-83, B-306).
- **Salvage as a timed status** with an expire effect, as 5.0.14 builds it: rejected for now; the effect system has
  no refund or remove-without-death node, and a structure-only countdown is one field. Recorded as D-r1.
- **Interruptible mode channels through `Entity::channel`** (the spell channel): rejected; mode channels have no
  persistent to tear down, and the spell channel's target link does not apply.
- **A Viking-specific Abduct branch**: forbidden by C5; D-9 reads the plane change from data.

---

## 5. What is published

| Item | Where | Hashed |
|---|---|---|
| `Entity::salvage_remaining_ticks` | state | yes (§6) |
| `Entity::detonated` | state, set and read within one tick | no (never alive at a checksum) |
| `EntityView::salvage_remaining_ticks: Option<u16>` (own structures) | `PlayerView`, `RenderSnapshot` | no |
| `SalvageRecord { entity, player, refund: [u32; 2] }`, `DetonationRecord { entity, player, cause: Command \| Death }` | per-tick records, cleared at tick start | no |
| `AutocastKey::LeaveMode` | commands, views | via the existing mask |

---

## 6. Determinism and checksum

- **One hashed field:** `salvage_remaining_ticks` (`u16`), encoded after the last entity field of schema 89.
- **Schema 90 provisional** (the next free number on `origin/main` `d370752f`); it renumbers at WP5 if another plan
  lands first.
- Every other change adds no state: the autocast bit lives in the hashed mask (a new spec appended after existing
  autocasts keeps every existing bit; the Baneling's `Building Attack` stays bit 0), mode cancel and glide change
  existing fields (`channeling_remaining_ticks`, `velocity`), `restore_plane` queues an existing order.
- **One re-record.** WP5 commits the field unencoded first, runs the trace-identity probe over WP1–WP5 (every golden
  checkpoint and pin identical at schema 89), then encodes it at 90. Goldens and pins are **not** re-recorded there;
  WP6–WP7 move battles; WP9 re-records once, after the matrix restatement. Between WP5 and WP9 the golden tests are
  expected red; the round that builds WP5–WP9 hands back only after WP9 (§11).
- Bursts and auto-leaves run in `EntityId` order; the reap pass repeats to a fixed point; nothing reads a hash map.

---

## 7. Acceptance: principled properties (fixed before implementation)

| # | Property | Test (file `crates/sim_core/tests/mechanic_gaps_tests.rs` unless named) |
|---|---|---|
| P-1 | Salvage: a Bunker analogue with no cargo is removed exactly 89 ticks after the command and its owner gains 75 minerals; a Sensor Tower analogue 75 and 37 gas | `salvage_removes_and_refunds` |
| P-2 | Salvage is refused with a passenger aboard (`CarrierOccupied`), under construction, for an enemy's structure, and while one runs | `salvage_admission` |
| P-3 | During a salvage the Bunker refuses Load, Unload All, Set Rally and every ability; its passengers cannot be added; it does not fire | `salvaging_structure_is_inert` |
| P-4 | One strike during a salvage ends it: no refund, the structure stays, a later Salvage starts afresh | `damage_ends_salvage` |
| P-5 | A passenger set down by a Bunker with a rally walks to the rally; one with no rally stays (Nydus D-5 unchanged) | `garrison_tests.rs` `bunker_rally_sends_set_down_units` |
| P-6 | Explode: a Baneling analogue, moving, burrowed or idle, bursts at its position on the command's tick with the attack's damage to units (16 +19 Light), structures (80) and none to air; then it is dead | `explode_command_bursts` |
| P-7 | The death burst: a Baneling killed by a Marine analogue bursts once where it died; one that attacked bursts once (no second burst); one killed in an Overlord transport analogue does not burst | `death_burst_once` |
| P-8 | Chain: three Banelings in a row, the first detonated, all burst in one tick, in `EntityId` order, with the same result for every insertion order of the entity map | `death_burst_chain_is_deterministic` |
| P-9 | Unburrow autocast: off at creation; switched on, a burrowed Zergling analogue unburrows when a visible enemy ground unit comes within 2 edge to edge, not at 2.01, not for an air unit, a structure, an ally or an undetected cloaked enemy; a Hydralisk analogue's 5 counts air and structures | `unburrow_autocast` |
| P-10 | Cancel: a Zergling analogue burrowing receives `CancelChannel` on tick k and is unburrowed, mobile and pushable at tick k; an Ultralisk analogue's burrow and any unburrow refuse it (`NoCancelableChannel`); a Thor analogue's switch is cancellable both ways and keeps its weapon | `cancel_mode_channel` |
| P-11 | Interrupt: a non-queued move to a burrowing Roach analogue ends the burrow and it moves on the same tick; a queued move waits for the burrow | `interrupt_mode_channel` |
| P-12 | Glide: an Observer analogue at full speed ordered into Surveillance Mode keeps moving, with speed falling by its deceleration each tick, and is at rest before the channel ends; a Siege Tank analogue still stops at once | `glide_into_mode` |
| P-13 | Abduct on an air Viking analogue mid-landing: it lands, then takes off, ending in the air; on a settled Viking: no order; on a Siege Tank analogue mid-siege: unchanged (D-8 of control-spells) | `abduct_restores_plane` |
| P-14 | A controlled SCV analogue builds a Supply Depot analogue paid by the controller; the depot is the controller's after the parasite ends | `neural_parasite_builds` |
| P-15 | A controlled Drone analogue starts a foundation; it hides, the parasite ends, the foundation is the controller's; cancelled, the Drone returns to its original owner | `neural_parasite_drone_build_and_cancel` |
| P-16 | A controlled Zergling analogue morphs into a Baneling analogue paid by the controller, supply charged to its supply owner; the Baneling returns to the original owner when the parasite ends | `neural_parasite_morph` |
| P-17 | Every structure row states `armor_disabled_while_constructing`; all but the Worm analogue are `true` | `runtime_catalog_tests.rs` |
| P-18 | A foundation of a Barracks analogue (armour 1) takes `raw − 0` from a strike, a spell and a splash while under construction, with armour upgrades researched; the completed one `raw − 1 − level`; a Nydus Worm analogue emerging keeps 1 + 2 | `foundation_armor` |
| P-19 | Catalog validation rejects: `Salvage` on a unit or a non-instant ability, a fraction of 0 or above 1; `Detonate` without `detonation`; a `detonation` naming a weapon that is not a suicide with an attacker area; `LeaveMode` without `auto_leave` or the reverse | `catalog_validation_tests.rs` |
| P-20 | The Coven twins of every changed Swarm row carry the same `detonation`, abilities, autocasts, mode fields and foundation flag | `faction_derivation_tests.rs` |
| P-21 | The checksum encodes `salvage_remaining_ticks`; schema 90; the trace-identity probe at WP5 shows every golden checkpoint and pin identical at 89 | `checksum_state_tests.rs`; evidence |
| P-22 | Determinism: the four builds and the movement-order rotations give identical results for P-6 to P-13 worlds | determinism jobs |

---

## 8. Worlds that move (predicted)

WP0 counts, on every pinned world (goldens, the matrix at its seeds of record, the movement harness), the events that
the battle-moving WPs change: (a) a strike on a foundation with armour > 0; (b) a non-suicide death of a
`volatile_tick` or its twin; (c) a mode channel begun with non-zero speed on the three gliding rows; (d) an Abduct
contact on a unit with a plane-changing mode. Prediction:

- WP1–WP4: no event exists (commands nobody issues, a switch off by default, a status nobody casts on a worker):
  **no pinned world moves** (S-G1).
- WP5: checksums change by the schema only (trace-identity probe).
- WP6: worlds with (a), (c), (d) events move. The skirmish AI orders Defender Mode and Assault Mode in its scripted
  matrix battles (verify with the counter), so Liberator and Viking battles may move by a glide; foundations are
  struck in economy goldens. Each moved matrix battle is restated with a trace (Q0190 (a)).
- WP7: worlds with (b) move; any matrix battle with Banelings is expected to move, since every killed Baneling now
  bursts. Restated with a trace; a winner change is allowed (Q0190 (a)); a Baneling that stalls or bursts twice is a
  bug (S-G4).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-G1 | Any golden checkpoint, pin or matrix battle differs after WP1–WP4 | Stop; report the first differing tick and entity with a trace. The plan predicts none |
| S-G2 | The trace-identity probe at WP5 differs at schema 89 | Stop; the field is read before it is hashed |
| S-G3 | D-6 needs a change in `movement/**` or steering beyond calling the existing step with no goal | Stop; amend D-6 |
| S-G4 | A Baneling bursts twice, a burst misses a structure B-82 strikes, or a unit stalls instead of engaging after WP6–WP7 | Stop; that is a broken behaviour, not a matchup shift |
| S-G5 | `resolve_detonation` cannot reuse the attack's splash path without copying combat code | Stop; amend D-3 |
| S-G6 | A media, prompt or showcase check requires a clip (a salvage or detonation look), or the client requests one that does not exist | Stop and escalate (charter §1.2); author no stand-in |
| S-G7 | Any production code names a unit, structure, mode or ability to decide a rule (C5) | Stop; read the spec |
| S-G8 | A determinism difference between the four builds or the rotations, or a throughput row below 25 ticks/s, or callgrind `64x64, 400` above +2 % Ir per tick against the base | Stop; report the row |
| S-G9 | A verify item (§2.3) or a source read during the build contradicts §2.2 or a Q0216 default | Stop before the affected WP; the orchestrator amends |

---

## 10. Client consequences

D-11's buttons, bar and feed lines, through the existing card, autocast and progress-bar paths (V-8). The skirmish
AI is not taught to salvage, explode, cancel or toggle (F-G6). No asset, flipbook, shader or media changes.

---

## 11. Work packages (commit order)

Base: `origin/main` `d370752f` or later. Each implementation round hands back after `git merge origin/main`,
`cargo gate quick` and its targeted tests; a verifier runs `cargo gate package` once, on the final tree (Q0061, owner
2026-12-12). Builds use `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`; workspace `cargo test` runs
under `flock -o ~/scratch/gate.lock`.

**Rounds.** Round A (one agent, branch `gaps-build`): WP0–WP4, latent; goldens and pins must stay identical
(S-G1). Round B (one agent, same branch): WP5–WP10, in order, handing back only after WP10, because the golden tests
are red between WP5 and WP9 by design (§6). Then one package gate.

### WP0: records, verify items and counters (XS; docs and scratch)

- `DESIGN.md` §4: B-361 registered; B-340 restated to the three gliding rows; B-97 points here (§15).
- Settle V-1 to V-8; record in `docs/evidence/2026-12-12-sc2-mechanic-gaps.md`. A contradiction fires S-G9.
- The §8 counters (scratch instrumentation, not committed) and base records in `~/scratch/gaps-build/`: matrix
  results at the seeds of record, golden checkpoints, pins, callgrind `64x64, 400`.
- Renumber schema 90 if taken.

### WP1: interruptible mode channels (S; `sim_types`, `sim_core`, data)

D-5: the two fields and validation, the widened `channel_is_cancelable`, the immediate end in `admit_cancel_channel`
and before a non-queued order, the data on ten modes. Tests P-10, P-11, the P-19 and P-20 parts.

### WP2: detonation and Explode (M; `sim_types`, `sim_core`, data)

D-3: `DetonationSpec`, `AbilityEffectSpec::Detonate`, validation, `resolve_detonation`, the reap-phase burst with
its fixed-point pass and `Entity::detonated` (built and tested on a scratch archetype with `on_death: true`), the
Baneling row with `on_death: false`, its Explode ability on both stances. Tests P-6, P-8 (scratch archetype), P-19,
P-20 parts.

### WP3: unburrow autocast (S; `sim_types`, `sim_core`, data)

D-4: the source, key, spec, validation, the upkeep rule, seven rows. Tests P-9, P-19, P-20 parts.

### WP4: Neural Parasite builds and morphs (S; data, `sim_core` if V-4 requires)

D-7: the status flag, the builder's control record if needed. Tests P-14 to P-16. Round A ends: merge `origin/main`,
quick gate, hand back; goldens identical (S-G1).

### WP5: Salvage, the Bunker's rally and the schema (M; `sim_types`, `sim_core`, data)

D-1, D-2: the effect, admission, inert-while-salvaging readers, damage end, removal and refund, records; two rows'
abilities; the Bunker's rally. Two commits: (1) unencoded, tests P-1 to P-5; the trace-identity probe over WP1–WP5
(S-G2); (2) the encoding at schema 90, P-21. Goldens not re-recorded.

### WP6: battle movers I (M; `sim_core`, data)

D-8 (foundation armour, every reader, 51 rows), D-6 (glide, three rows), D-9 (`restore_plane`, Abduct's node).
Tests P-12, P-13, P-17, P-18.

### WP7: battle movers II (XS; data)

`volatile_tick` `on_death: true`. Test P-7.

### WP8: client (M; `client`)

D-11's card buttons, countdown bar and feed lines. Unit tests on the card catalog; a GPU capture of the Bunker card
with Salvage and the countdown under `with-gpu-lock` per command (Terran and Protoss media exist; Swarm cards only
in unit tests, S-G6).

### WP9: the one re-record and the restatement (S; fixtures, evidence)

Goldens and pins re-recorded at schema 90 on the final simulation tree; every moved matrix battle restated with a
trace (§8); callgrind `64x64, 400` and the release throughput rows (S-G8); P-22.

### WP10: bookkeeping (XS; docs)

`DESIGN.md`: B-326, B-333, B-336, B-337, B-340, B-341, B-343, B-344, B-346, B-97, B-361 fixed; the Transport and
Combat rows gain a clause each; this plan's `## As built`; `docs/plans/README.md` row; evidence complete.

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/commands.rs` (`UnitModeSpec` fields, `AutoLeaveSpec`, `AbilityEffectSpec::{Salvage, Detonate}`, `SalvageSpec`, `DetonationSpec`, `ArchetypeCapabilities::detonation`), `autocast.rs` (`LeaveMode`) | 1–3, 5 | D-1, D-3–D-5 |
| `crates/sim_core/src/catalog.rs`, `catalog/validation.rs`, `catalog/derivation.rs`, `catalog/foundation.rs`, `catalog/spells.rs` (`restore_plane`) | 1–3, 5, 6 | validation, derivation, D-8, D-9 |
| `crates/sim_core/src/world/channels.rs`, `world/abilities.rs`, `world/commands.rs`, `entity.rs` | 1, 6 | D-5, D-6 |
| `crates/sim_core/src/combat_resolution.rs` (`resolve_detonation`), the reap phase, `combat.rs` (`constructing_armor`) | 2, 6 | D-3, D-8 |
| `crates/sim_core/src/world/upkeep.rs` (auto-leave, salvage countdown) | 3, 5 | D-4, D-1 |
| `crates/sim_core/src/production/construction.rs` (if V-4), `production/morph.rs` (reads only) | 4 | D-7 |
| `crates/sim_core/src/transport/mod.rs` (salvage refusal), cast and production admission, `effects/eval.rs` (`restore_plane`) | 5, 6 | D-1, D-9 |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs`, golden fixtures, pins | 5, 9 | §6 |
| `crates/sim_core/src/player_view.rs`, `world/snapshot.rs` | 5, 8 | §5 |
| `assets/catalog/units.ron`, `structures.ron`, `statuses.ron`, `ability_effects.ron` | 1–7 | data |
| `crates/sim_core/tests/mechanic_gaps_tests.rs` (new), `garrison_tests.rs`, `runtime_catalog_tests.rs`, `catalog_validation_tests.rs`, `faction_derivation_tests.rs`, `checksum_state_tests.rs` | 1–7 | §7 |
| `crates/gate/suites.ron` | 1 | a rule for `mechanic_gaps_tests` on the touched paths |
| `crates/client/src/battle_hud/card.rs`, `battle_hud/catalog.rs`, `battle_pipeline/status.rs`, the feed | 8 | D-11 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence, Q0216 | 0, 10 | records |

No shader, video or flipbook is in the list.

---

## 13. Owner questions (filed)

- **[Q0216](../questions/open/0216-mechanic-gaps-engine-details.md): eight engine details no data field states**
  (U-37 to U-44). Blocking: no; each default is one rule with its own test.
  - U-37: a fractional Salvage refund rounds down (the Sensor Tower's 37.5 gas → 37).
  - U-38: any damage that reaches a salvaging structure ends the salvage, even when armour absorbs it to the floor.
  - U-39: the unburrow autocast measures range edge to edge and checks every tick.
  - U-40: a non-queued order ends an interruptible mode channel (burrowing, a Thor switch); a queued one waits.
  - U-41: a controlled unit's morph is paid by its controller and its supply delta charged to its original owner.
  - U-42: an abducted Viking's plane is read from its settled stance (5.0.14 reads the mover mid-morph).
  - U-43: disabled foundation armour is life armour and its upgrades; shield armour is unchanged.
  - U-44: a gliding unit decelerates with the deceleration of the stance it leaves.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-G1 | Salvage of other 5.0.14 structures in campaign or co-op data (`SalvageDrone`, `SalvageZergling`, …) | Not on a multiplayer row (G9 names the Bunker and Sensor Tower only) | Never in 5.0.14 multiplayer |
| F-G2 | The Baneling's friendly-target switch (`SuicideTargetFriendlySwitch`) | splash-centres F-3, unchanged | Its own switch |
| F-G3 | The cosmetic `Spray*` disables of Neural Parasite and the Archon merge | No spray and no Archon analogue | The Archon plan |
| F-G4 | `ExcludeEffectArray BurndownDamage` | No burn-down in the project | A burn-down plan |
| F-G5 | `TargetNotChangeling` on the unburrow autocast | No changeling analogue | A changeling plan |
| F-G6 | Teaching the skirmish AI to salvage, explode, cancel or toggle the autocast | AI behaviour, not a mechanic | An AI plan |
| F-G7 | The Sensor Tower's radar suppression while salvaging | No radar is modelled | A radar plan |
| D-r1 | Salvage is a structure countdown, not a timed status with an expire effect | §4 D-13 | An effect-system refund node |
| D-r2 | B-97 joins this plan though not in the brief's list | Same cause and fix as B-341 (D-5) | — |
| D-r3 | B-361 (the death burst) is planned here though found while planning | It shares D-3's detonation; leaving it would leave a known 5.0.14 difference in every Baneling battle | — |
| D-r4 | B-340 widened to the Viking's and Liberator's modes | Same flag (`WaitUntilStopped 0`, M6, M7) | — |

No row of the brief is dropped.

---

## 15. Bug rows (registered by WP0)

| ID | Deviation | Fixed by |
|---|---|---|
| B-361 | A Baneling analogue that is killed does not burst: 5.0.14's `BanelingExplode` (`liberty` BehaviorData:1141–1149) runs `VolatileBurst` on death, unless hidden (`CasterIsNotHidden`, EffectData:1740) | WP2, WP7 (D-3) |
| B-340 (restated) | Entering a mode whose 5.0.14 morph has `WaitUntilStopped 0` stops the unit at once: the Observer's Surveillance Mode, the Viking's Assault Mode, the Liberator's Defender Mode (`balancemulti` AbilData:1230, `voidmulti` :42, `void` :1652) | WP6 (D-6) |
| B-97 (restated) | Points to this plan's WP1 (D-5) | WP1 |

B-362 and B-363 are reserved for findings during the build.

---

## 16. Risks

- **Chain bursts** can cascade through a Baneling ball in one tick; the fixed-point pass must be bounded and ordered
  (P-8, S-G4).
- **The glide** may push a coasting unit into others; it uses the movement step's collision, and S-G3 guards scope.
- **Armour readers** are several (strike, effect damage, splash); a missed reader would leave foundations armoured
  for spells only. P-18 strikes each.
- **One re-record** means WP5–WP9 run with red golden tests; the round hands back only after WP9 (§11).
- **Matrix churn** from the death burst is expected; S-G4 separates broken behaviour from a matchup shift.

---

## 17. Numbers (verified on `origin/main` `d370752f` and every branch, 2026-12-12)

- Checksum schema **90** provisional (main at 89).
- Bugs: **B-361** registered; B-362, B-363 reserved.
- Question: **Q0216**; engine details **U-37 to U-44**.
- No new `UnitOrder` tag (Salvage and Detonate are ability effects; `CancelChannel` is reused).
- Scratch: `~/scratch/plan-gaps/` (census script), `~/scratch/gaps-build/` (build records).

## As built (implementation agent, round A, 2026-12-12; before merge)

Branch `gaps-build`, on `origin/main` `b9aa96bc` (merged). WP0–WP4, latent: every golden checkpoint and pin unchanged
(S-G1 did not fire; evidence §2). Q0216 was answered on `main` during the round: U-39, U-40 and U-41, the defaults
round A builds, are confirmed; **U-37 is option (b), round half up (the Sensor Tower's gas refund 38, not 37)**,
which WP5 must build in place of §2.2 rule 1's 37 (D-1's `floor`).

| WP | Commit | As built |
|---|---|---|
| WP0 | `83df6861` | V-1 to V-8 settled (evidence §1); B-362 registered (V-7: the Drone analogue's burrow stops at once where 5.0.14 waits to stop). The §8 counters and base records were not run in this round (decision R-A1 below) |
| WP1 | `caadbc81` | D-5 as planned. `UnitModeSpec::interruptible(leaving)`; `mode_switch::mode_channel_interruptible`, `SimWorld::interrupt_mode_channel` (reuses landing's restore, renamed `stay_in_leaving_stance`) and `interrupt_for_order`, called from `route_command` before the non-queued orders that replace a unit's orders (`interrupts_mode_channel`: move, attack-move, follow, stop, hold, attack, cast, build, construct, harvest, return, load, morph). A non-queued switch back ends the channel and is taken (evidence F-W1). A zoned mode may not be interruptible (validation) |
| WP2 | `2c45a34c` | D-3. `DetonationSpec { weapon: WeaponSlot, on_death }` names the existing `WeaponSlot` (`Primary` for the Baneling row's `weapon`), not a new `Ground`/`Air` pair (decision R-A2). `combat_resolution/detonation.rs` (`resolve_detonation`, `release_death_bursts`), `catalog/detonation_validation.rs`, `UnitArchetype::weapon_in_slot`. `admit_cast` lets a `Detonate` through a mode channel. `DetonationRecord` is not built (WP8's feed) |
| WP3 | `a637ccc5` | D-4. `AutocastKey::LeaveMode { mode }` encodes as tag 3 (rides schema 90). `UnitCatalog::autocast_key` takes the archetype. `world/auto_leave.rs`: noted in the upkeep walk, acted on after the automatic morphs; the enemy test walks the entities (the spatial hash holds the previous tick's positions at upkeep; PERFORMANCE RATIONALE in the code). The switch unlocks with the mode's switch (player view, client card) |
| WP4 | `ea6da564` | D-7. `neural_parasite` drops `suppress_morph`; `admit_morph` charges the supply to the supply owner (evidence V-5). No hide-path field (V-4) |
| Fixes | `2fc2ad1f` | The quick gate's first run found four suites that WP1–WP3 change by design (evidence §2): `stance_orders_tests` P-1 and P-2 (an immediate order in an interruptible channel, U-40), `runtime_catalog_tests` (a target-centred area cannot carry a detonation), `sim_fixtures` `matchup` (a standing order after an interruptible switch ends it) and the charter's C7 count |

**Decisions recorded (Q0002).**

| # | Decision | Why | Brought back by |
|---|---|---|---|
| R-A1 | The WP0 §8 counters and base records move to round B, before WP6 | They count events only WP6–WP7 change; round A's S-G1 check is the golden and pin suites themselves, run green on every package | Round B |
| R-A2 | `DetonationSpec::weapon` is the existing `WeaponSlot` (`Primary`, `Ground`, `Air`) | The Baneling row authors `weapon`, which only `Primary` names; one enum for one meaning | — |
| R-A3 | Two catalog test tables learn WP2's and WP3's data in WP4's commit (`catalog_reference_values_tests` `burrowed_stances_follow_starcraft`, `the_building_attack_switch_follows_starcraft`) | Found when WP4 ran the whole file; the commits of WP2 and WP3 fail those two tests | — |

## Amendment 1 (orchestrator, 2026-12-12): Q0216 answered; Salvage rounds half up; Q0217 filed

- **Q0216 is closed on `main`.** U-37 is option **(b)**: a fractional Salvage refund **rounds half up**. U-38 to
  U-44 confirm the defaults this plan builds.
- **D-1, Completion** reads: its owner gains `round_half_up(refund_fraction × cost)` of each resource, that is
  `floor(refund_fraction × cost + 1/2)` in `SimScalar` arithmetic (U-37 (b)): the Bunker analogue 100 → **75**
  minerals; the Sensor Tower analogue 100/50 → **75 minerals, 38 gas**.
- **§2.2 rule 1** reads "… **75 minerals, 38 gas** (U-37 (b), rounding half up)". P-1's Sensor Tower refund is 75
  and **38** gas. §13's U-37 line records the default as superseded by (b).
- **Q0217 filed** ([`0217`](../questions/open/0217-controlled-morph-cancel-refund.md), evidence F-W4): a cancelled
  morph of a controlled unit refunds the original owner although the controller paid. Default **(a) keep**: fixing
  it needs a recorded payer, a new hashed field outside this batch. The build proceeds on (a).

## As built (implementation agent, round B, 2026-12-12; before merge)

Branch `gaps-build`, round A's tree `2815d1a5` plus Amendment 1. WP5–WP10 in order; evidence §3–§6.

| WP | Commit | As built |
|---|---|---|
| Amendment 1 | `7547f50f`, `ff865380` | Q0216 U-37 (b) and Q0217 (default (a), keep); the plan text landed in the second commit, which the first left out |
| Base records | (scratch) | The §8 counters and base records before WP6 (R-A1; evidence §3): no golden, pin or matrix battle holds an (a), (c) or (d) event; (b) occurs in matrix battles 11a and 32 and one Horizon battle-check test. Callgrind base 86,222,859 Ir per tick |
| WP5 | `a793ebb1`, `9c138ce3` | D-1, D-2. `world/salvage.rs` (`count_down_salvage`, `SimWorld::complete_salvages`, `SalvageRecord`, `salvage_share`), `catalog/salvage_validation.rs`. The probe at schema 89 left every golden and pin identical (S-G2 did not fire, evidence §4); schema 90 encodes `Entity::salvage_remaining_ticks` after `larva_of` and carries WP3's `LeaveMode` key |
| WP6 | `ab7e154c` | D-8 (`ArmorDuring`, one weapon-strike reader; spell damage takes no armour already), D-6 (`glides_to_rest`; see F-W6), D-9 (`restore_plane`, `restore_plane_order`) |
| WP7 | `3939a8d7` | `on_death: true` on the Baneling analogue |
| WP8 | `a057b746` | Explode and Salvage as instant casts on the card; Cancel for an interruptible mode channel through `channel_states`; `PlayerView::salvages` and the queue column's Salvaging bar. See R-B6 |
| WP9 | `6f52df7d` | The one re-record at schema 90 (three goldens, eight Horizon pins, battle 27, the default sandbox); matrix battles 11a (seed 11) and 32 (every seed) restated with their first difference (tick 2); evidence §5–§6 |
| WP10 | this commit | `DESIGN.md` rows, this section, the index row, evidence |

**Findings.**

| # | Finding | Decision |
|---|---|---|
| F-W6 | D-6's glide needed two lines in `movement/locomotion.rs`: the anchored branch calls the existing `coast` for a channel into a gliding mode (`stands_anchored`), and a movement-path switch into a gliding mode starts with the existing `CastStart::CastGliding` instead of `WaitForRest` (the Liberator's zoned Defender Mode reaches its switch only through that path). No new motion law or steering: both reuse existing steps | Judged inside S-G3 ("calling the existing step with no goal"); recorded for the orchestrator to confirm |
| F-W7 | The landing glide sets `own_velocity` to 0 on each of its steps, so a coast into Assault Mode stops where the landing glide takes over (D-6's hand-off) | No change for any landing that starts at rest |

**Decisions recorded (Q0002).**

| # | Decision | Why | Brought back by |
|---|---|---|---|
| R-B1 | `SalvageSpec` has no `ended_by_damage` | 5.0.14 has one salvage behaviour, always ended by damage (G6); a field with one legal value is dead data | A salvage that survives damage |
| R-B2 | A salvaging structure is dropped from every command at routing (`GameCommandError::Salvaging` when none is left); Load into it is refused by `admit_load`, boarding at the door with `TransportAdmissionError::Busy` | 5.0.14's `DisableAbils` disables every ability; one rule instead of one refusal per admission path | — |
| R-B3 | The countdown counts the command's tick (the upkeep runs after commands): removal at the end of the 89th tick counting the command's, as production jobs count | One convention for countdowns started by a command | — |
| R-B4 | `CarrierOccupied` refuses a command only when every recipient is an occupied salvager; in a mixed selection the occupied ones skip the cast | As other per-recipient cast refusals | — |
| R-B5 | P-21's encoding test is a unit test in `checksum/encoding.rs` beside the other field tests | Where every encoding test lives | — |
| R-B6 | WP8 builds the card buttons, the Cancel entry and the countdown bar; it does not build feed lines for `SalvageRecord` (published by `SimWorld::salvages`) or a `DetonationRecord`, nor the GPU capture of the Bunker card | No feed reads per-tick records of this kind yet; the records are the simulation's half. The capture needs the physical GPU and a showcase scene with a salvaging Bunker | A feed plan; the next HUD capture round |
