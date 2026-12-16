# Blueprint: the Hellbat, Archon and Battlecruiser analogues (Q0224 (b)) — a two-way vehicle morph, a psionic merge, and a capital ship with a charged cannon and a fold jump

The owner answered [Q0224](../questions/closed/0224-hellbat-archon-battlecruiser-analogues.md) (b): add all three
analogues. Three rows of the bug register (`DESIGN.md` §4) stay open only because the roster has no unit their
StarCraft II rule applies to:

| Row | What is missing | What closes it |
|---|---|---|
| B-68 | Smart Servos' Hellbat part (its Thor and Viking parts shipped) | The Hellbat analogue and its two morphs, re-timed by Smart Servos (D-1, D-2) |
| B-69 | The Archon merge (every other clause shipped) | The merge capability on the High Templar and Dark Templar analogues (D-4, D-5) |
| B-223 | The Battlecruiser's `BattlecruiserMove` has no `FollowRangeSlop` (verify) | The Battlecruiser analogue; the slop it follows with is an engine default the data do not state (D-9, U-68) |

This plan adds three archetypes, each built from mechanisms that already exist wherever one fits, and four new
mechanisms where none does:

- **The Hellbat analogue** (Directorate, ground): its own archetype, reached from the Hellion analogue by a two-way
  unit morph (the existing `MorphSpec`, `back_morph` widened to units), with the morph's random extra and a research
  that re-times it. Infernal Pre-Igniter gains its Hellbat line.
- **The Archon analogue** (Enclave, ground): reached only by merging two High Templar or Dark Templar analogues in
  any mix. The merge is a **new capability** (`MergeSpec`) and a **new order** (`UnitOrder::Merge`, tag 33).
- **The Battlecruiser analogue** (Directorate, air): two laser batteries that fire while moving and share one
  cooldown (**new**: `WeaponSpec::cooldown_link`), a charged cannon whose cast has a prep phase (**new**:
  `AbilitySpec::prep_ticks`), and a fold jump built from the effect engine with three **new** pieces: status flags
  `invulnerable` and `untargetable`, a status `expire_effect`, and a `Teleport` effect node, plus an ability
  `finish_ticks` hold.

A full plan is required (charter §6): new units, new mechanics, new hashed state and a checksum schema step, new
matrix battles, and work across `sim_types`, `sim_core`, `sim_fixtures`, `asset_baker`, `client` and the catalog.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-15 against `main` at
`f409bdea` (checksum schema 93). Code is read from that commit.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.5; WP0 settles them before any code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.
- **Base:** the build starts after branch `placeholders-ce` (swarm-playable Amendment 2, Q0227 (b): per-faction
  authority in `assets/media/interim_placeholders.ron`) is on `main`, because WP6 adds entries in that format. If
  it is not, the builder branches from `origin/main` for round A (which touches no media file) and states it.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Q0224 (b): add the Hellbat, Archon and Battlecruiser analogues | Answered 2026-12-15 | Whole plan |
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D |
| Charter §3.3 / C5: no hardcoded identities; capabilities read from data | Standing rule | Every rule reads a field (`MergeSpec`, `cooldown_link`, `prep_ticks`, `finish_ticks`, status flags, `Teleport`); no slug, name or id decides a rule (S-R7) |
| Charter §1.2 and Q0223 (b) / Q0227 (b): interim placeholders are byte copies of verified donor atlases, listed, audited `InterimPlaceholder`, labelled | Followed; the Archon falls under Q0227 (b) (Enclave). The Directorate has no grant yet: Q0228 (default (a), D-11) | D-11, WP6 |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Owner 2026-12-12: batch landings, one golden re-record, one package gate | Followed | §6, §11 |
| Q0069: each `CAbilMorph` section drives its own subsystem | Read: the Hellion morphs' `Collide` equals `Stats` (H3), so nothing is timed inside the morph | D-1 |
| Q0162 and owner 2026-11-20: no fitting to test sets; judge on principled properties | Followed: every value is 5.0.14 data; the new battles' claims are fixed in §7 before any run; no held-out set is read | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Followed; no existing battle is predicted to move (§8) | WP8 |
| Owner 2026-11-29: allies nudge attackers only in their band; Hold Position never moves; enemies never push | Followed: merging units approach by ordinary movement; nothing pushes a body | D-5 |
| Q0216 answer: "use the closest-to-SC2 behaviour for every item" | Followed as the guide for every Q0228 default | §13 |
| Nocturne Coven: derived rows copy every mechanic of their Swarm twin | Read: the Coven derives from the Sylvan Swarm only (`faction_derivations.ron`); none of the three units, nor the rows they change, is a Swarm row. No twin applies. P-20 pins that the derivation output is unchanged | D-12 |
| Q0052 (sanctioned deviations) | Read; none touches these units | — |
| Open questions in `docs/questions/open/` (read 2026-12-15: Q0144, Q0187, Q0204–Q0211, Q0214, Q0215) | None bears on these units | — |
| New owner question | [Q0228](../questions/closed/0228-hellbat-archon-battlecruiser-details.md): the Directorate's placeholder grant and engine details U-65 to U-68; the plan proceeds on its defaults | §13 |

---

## 1. Summary

- **Hellbat analogue `napalm_brawler` ("Pyre Brawler", unit type 81; Amendment 1).** 135 life, Light + Biological + Mechanical,
  speed 0.126 per tick, cargo 4, vehicle weapons and plating. Weapon "Napalm Cone": 18 damage, range 2, a 45° arc
  of radius 2 from the attacker (the existing `SplashShape::Arc`), period 36 ticks, ground only. Trained at the
  Factory analogue (`machining_plant_dome`) with the Armory analogue (`weapons_arsenal_dome`).
- **The morphs (D-1).** `napalm_wheeler` gains `morphs: [(into: "napalm_brawler", ticks: 71.428571428, …)]`, and
  `napalm_brawler` gains the reverse with `back_morph: true`; both need the Armory analogue, cost nothing, keep the
  entity, carry life as a fraction, and stand while they morph. `MorphSpec` gains `random_delay_max_ticks`
  (4.4643 here; drawn once at the morph's start and added to its countdown, so **no new state**). Validation lets a
  unit morph be a declared reverse.
- **Smart Servos and Infernal Pre-Igniter (D-2, B-68).** A new upgrade effect `ModifyMorphTiming` re-times a unit
  morph: Smart Servos takes both Hellion morphs from 4 s to 2 s (−35.714 ticks) and their random extra to 0.
  Infernal Pre-Igniter gains `ModifyUnitStat` +12 vs Light on the Brawler. B-68 closes.
- **Archon analogue `twin_soul_avatar` ("Twin-Soul Avatar", unit type 82, D-3).** 10 life, 350 shields (regen
  0.112 per tick after 179 ticks), Psionic + Massive, speed 0.1575, radius 1, cargo 4, supply 4. Weapon
  "Twin-Soul Pulse": 25 (+10 vs Biological), range 3, ground and air, period 31, splash 0.25 / 0.5 / 1 at
  1 / 0.5 / 0.25 on every cliff level. `morph_only`-like: no structure trains it (`merge_only: true`).
- **The merge (D-4, D-5, B-69).** `cerebral_elder` and `shadow_visitor` gain `merge: Some(MergeSpec { into:
  "twin_soul_avatar", ticks: 214.285714285, partners: ["cerebral_elder", "shadow_visitor"] })`. A new order
  `UnitOrder::Merge { partner: Option<EntityId> }` (tag 33): with a partner it merges the pair; without one, a
  group command pairs the selected units (U-65). The pair walk to each other; on contact both leave the world
  without dying and a new Archon entity appears at their midpoint (U-66) in a merging state for 215 updates, with
  full vitals and targetable, unable to act or take orders (U-67). B-69 closes.
- **Battlecruiser analogue `star_dreadnought` ("Star Dreadnought", unit type 83, D-6–D-9).** 550 life, armour 3,
  Armored + Mechanical + Massive, air, speed 0.105, radius 1.25, supply 6, 400/300, trained at the Starport
  analogue (`aerospace_hangar_dome`) with the Fusion Core analogue (`fusion_reactor_dome`). Two laser batteries
  ("Broadside Lasers" 8 vs ground, "Flak Lasers" 5 vs air), range 6, period 4 ticks, firing while moving, in any
  order and at any target, sharing one cooldown (`cooldown_link`), silent while the cannon is ordered.
- **"Singularity Cannon" (D-7).** Targeted, range 10 (slop 10), prep 54 ticks during which the caster may move, then
  a missile of 240 damage; cooldown 1786 ticks; needs research "Dreadnought Refit" (upgrade 114, 150/150, 2500
  ticks, at `fusion_reactor_dome`).
- **"Fold Jump" (D-8).** Any point on the map; cooldown 1786 ticks; a 25-tick channel that holds the ship and
  silences its lasers, then 11 ticks invulnerable and untargetable, the teleport to the point, 86 ticks in transit
  (invulnerable, untargetable, silent) and 11 ticks arriving; the order holds the ship to the end (133 ticks).
- **B-223 (D-9).** The ship follows with the world's slop of 1 (U-68 (a)); the row closes as a kept minor deviation
  whose engine default is unsourced.
- **Media (D-11).** Each identity gets an interim placeholder by swarm-playable D-1–D-5: the Archon under Q0227 (b),
  the Brawler and the Dreadnought under a Directorate grant whose authority is Q0224 (b) pending Q0228 (default (a)).
  No clip, look or shader is made.
- **Determinism.** New hashed state: `Entity::merge_with`, `Entity::merging_remaining`, the ability prep and finish
  countdowns, and the new order tag. Schema **94** provisional, one step (WP5) after a trace-identity probe at 93.
  One golden re-record (WP8), one package gate.
- **Battles.** Seven new matrix battles, 44–50 (§7.2), exercise the Brawler, its morph, the Archon, the merge, the
  lasers, the cannon and the jump.

---

## 2. What StarCraft II does

### 2.1 Sources

The data are StarCraft II 5.0.14.94342, from the SC2Mapster SC2GameData copy (commit `5444e12f13`) in
`~/scratch/combat_wp3_data/`. The layers run `core` → `liberty` → `libertymulti` → `swarm` → `swarmmulti` → `void` →
`voidmulti` → `balancemulti`; the latest layer that sets a value wins. `balancemulti` repeats `voidmulti`'s multiplayer
entries; as for Smart Servos' Thor and Viking lines (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-2), an entry
repeated in both is read once. `liberty AbilData:N` is line N of that layer's file. Time: 1 Normal s = 25 / 1.4 =
17.857 ticks. Morph and merge durations stay exact (`MorphSpec::ticks`, plan `2026-12-02-morphs-larva-warpin-power`
D-5); weapon periods, ability times and status durations round half up to whole ticks, as every catalog row does.
The wiki mirror `~/scratch/sc2-wiki/` is secondary and is never copied into a shipped file.

### 2.2 The Hellion and the Hellbat

| # | Source | What it says |
|---|---|---|
| H1 | `swarm` UnitData:924–990; `void` :1078–1086; `swarmmulti` :336–345 (`HellionTank`) | Life 135, armour 0 (`TerranVehiclePlating`), speed 2.25, acceleration 1000, `Radius` 0.625, `InnerRadius` 0.5, `SeparationRadius` 0.75, sight 10, food 2, 100 minerals; `Light`, `Mechanical`, and `Biological` from `void`; `CargoSize` 4 (`swarmmulti`); weapon `HellionTank`; abilities `stop`, `attack`, `move`, `MorphToHellion` |
| H2 | `swarm` WeaponData:132–139, `swarmmulti` :147–149 (`HellionTank`) | `TargetFilters Ground,Visible;Missile,Stasis,Dead,Hidden,Invulnerable`, `Range 2`, `Period 2` (35.71 → **36** ticks), `AcquirePrioritization ByAngle` |
| H3 | `swarm` AbilData:583–603 (`MorphToHellion`), :737–756 (`MorphToHellionTank`) | `RandomDelayMax 0.25` (4.4643 ticks); `Stats` 0.33 + 3.67 = **4 s** (71.4286 ticks); `Collide` `Delay 4` (equal to `Stats`, nothing timed inside); `Actor` 4 s; button `Requirements HaveArmory`, `Flags ToSelection`, `IgnoreFacing`. The `CAbilMorph` defaults (`core` AbilData:505–530) hold: `WaitUntilStopped 1` |
| H4 | `swarm` EffectData:2082–2115, `swarmmulti` :53–58, `balancemulti` :696–698 (`HellionTank` set, `HellionTankSearch`, `HellionTankDamage`) | `CEffectEnumArea` at the source unit, `Arc 45`, `Radius 2`, `ExtendByUnitRadius`, `OffsetByUnitRadius`, search filters `Ground;Self,Player,Ally,Missile,Dead,Hidden,Invulnerable`; damage `Amount 18`, `AttributeBonus Light 0` |
| H5 | `swarmmulti` UpgradeData:159, 179, 199; `void` :229, 258, 287; `void` :107–108 | Vehicle (and ship) weapons +2 per level on `HellionTankDamage`; vehicle plating +1 armour per level |
| H6 | `voidmulti` UpgradeData:236–240, `balancemulti` :218–221 (`HighCapacityBarrels`, Infernal Pre-Igniter) | Hellbat: `AttributeBonus Light` **+12** (the Hellion keeps its +5, `libertymulti` :278–281) |
| H7 | `balancemulti` UpgradeData:738–784 (`SmartServos`; `voidmulti` :788–833) | On both `MorphToHellionTank` and `MorphToHellion`: `Stats` `Delay` −0.33 and `Duration` −1.67 (4 → **2 s**, −35.714 ticks), `Collide` `Delay` −2 (still equal to `Stats`), `Actor` the same, `RandomDelayMax` −0.25 (→ 0). Affected units `Hellion`, `HellionTank` |
| H8 | `liberty` UnitData:11544–11610 (`Hellion`; our `napalm_wheeler`) | Life 90, 100 minerals, food 2; `MorphToHellionTank` (`swarm` UnitData:1636–1645) |

### 2.3 The Archon and the merge

| # | Source | What it says |
|---|---|---|
| A1 | `liberty` UnitData:3606–3650; `libertymulti` :78–84; `swarm` :1400–1407; `swarmmulti` :5–10; `voidmulti` :36–41 (`Archon`) | Life 10, shields 350, `ShieldRegenRate 2` (0.112 per tick), `ShieldRegenDelay 10` (179 ticks, as every Enclave row), armour 0, speed 2.8125 (0.1575 per tick), acceleration 1000, `Radius 1`, `InnerRadius 0.5625`, `SeparationRadius 0.75`, sight 9, food 4, cost 100/300, `CargoSize 4`; `Psionic`, `Massive`; ground; abilities `stop`, `attack`, `move`, `Mergeable`; weapon `PsionicShockwave` |
| A2 | `liberty` WeaponData:171–182; `libertymulti` :6–8 (`PsionicShockwave`) | `TargetFilters Visible;Missile,Stasis,Dead,Hidden,Invulnerable` (ground and air), `Range 3`, `Period 1.754` (31.32 → **31**) |
| A3 | `swarm` EffectData:1204–1217; `swarmmulti` :597–599 (`PsionicShockwaveDamage`) | `Amount 25`, `AttributeBonus Biological 10`, `AreaArray` 0.25 / 0.5 / 1 at 1 / 0.5 / 0.25, `ExcludeArray Outer, Target`, `SameCliff 0` |
| A4 | `liberty` UpgradeData:258, 262 (verify later layers) | Ground weapons +3 per level, +1 vs Biological per level |
| A5 | `liberty` AbilData:3788–3798; `libertymulti` :60–66 (`ArchonWarp`, `CAbilMerge`) | Command buttons `SelectedUnits` (merge the selection) and `WithTarget` (merge with a target); `Info Unit Archon Time 12` (**214.2857** ticks); `IgnoreUnitCost`, resources 0; on the `HighTemplar` (`liberty` UnitData:3294) and `DarkTemplar` (:3381) |
| A6 | `core` AbilData:491–504; `liberty` :2944–2947 (`CAbilMerge` defaults; `Mergeable`) | `Flags BestUnit`; the merged unit's `VitalStartFactor` Life, Shields and Energy **1**; `Mergeable` `Cancelable 0` |

No source read states how a `SelectedUnits` merge pairs an odd or mixed selection, where the merged unit appears,
or whether it can be struck while it forms. These are Q0228's U-65 to U-67.

### 2.4 The Battlecruiser

| # | Source | What it says |
|---|---|---|
| B1 | `liberty` UnitData:5498–5568; `swarmmulti` :778–783; `voidmulti` :110–136 (`Battlecruiser`) | Life 550, armour 3 (`TerranShipPlating`), no energy (`voidmulti` sets 0), `Mover Fly`, speed 1.875 (0.105 per tick), `Acceleration 1`, height 3.75, `Radius 1.25`, `SeparationRadius 1.25`, sight 12, food 6, 400/300; `Armored`, `Mechanical`, `Massive`; abilities `BattlecruiserStop`, `BattlecruiserAttack`, `BattlecruiserMove`, `Yamato`, `Hyperjump`; weapon `BattlecruiserWeaponSwitch` (the visible batteries are equipment) |
| B2 | `liberty` WeaponData:276–299; `voidmulti` :21–41 (`ATSLaserBattery`, `ATALaserBattery`) | Ground and air filters, `Range 6`, `Period 0.225` (4.02 → **4** ticks), `Arc 360`, `AllowedMovement Moving`, `RandomDelay` 0, `OnlyFireWhileInAttackOrder 0`, `OnlyFireAtAttackOrderTarget 0`; the air battery's `Cooldown Link Weapon/ATSLaserBattery Location Unit`: **one cooldown** for both |
| B3 | `libertymulti` EffectData:65–67; `voidmulti` :6–8 (`ATSLaserBatteryU`, `ATALaserBatteryU`) | Ground **8**, air **5**; launched as missiles (`ATSLaserBatteryLM`, `ATALaserBatteryLM`) with validator `BattlecruiserIsNotYamatoing` (`voidmulti` EffectData:3–11) |
| B4 | `voidmulti` ValidatorData:26–29 (`BattlecruiserIsNotYamatoing`); `void` (`BattlecruiserIsYamatoing`, `CValidatorUnitOrderQueue AbilLink Yamato`) | No laser launches while a `Yamato` order is in the ship's queue |
| B5 | `voidmulti` WeaponData:42–70 (`BattlecruiserWeaponSwitch`), EffectData:124–128 | A hidden switch weapon, range 6, period 0.225, fires while moving, with acquisition sorts `TSTrackedByBattlecruiser`, `TSThreatenBattlecruiser`, `TSPriorityDesc`, `TSTransientBattlecruiser`, `GroundTarget`, dispatching to the batteries (verify V-7) |
| B6 | `liberty` AbilData:1391–1409; `voidmulti` :1326–1339 (`Yamato`) | `Range 10`, `RangeSlop 10`, `PrepTime 3` (53.57 → **54** ticks), uninterruptible in every phase, `Flags AllowMovement`, `NoDeceleration`; cost energy 0 and `Cooldown TimeUse 100` (**1786** ticks), also charged if the prep is cancelled (`CancelEffect Prep BattlecruiserYamatoCD`); button `Requirements UseBattlecruiserSpecializations` |
| B7 | `liberty` EffectData:1845–1860; `voidmulti` :1032–1034 (`Yamato`, `YamatoU`); `liberty` MoverData:568–575 | A missile (`MaxSpeed 20`, 1.12 per tick) of **240** damage; validators `IsNotWarpBubble`, `YamatoTargetFilters` (`liberty` ValidatorData:1305, verify V-8) |
| B8 | `liberty` AbilData:3359–3363; `voidmulti` :417–418 (`FusionCoreResearch` `Research1`, Weapon Refit) | 150/150, `Time 140` (**2500** ticks) |
| B9 | `void` AbilData:490–508; `voidmulti` :569–584 (`Hyperjump`) | `Range 500`, `RequireTargetVision 0`, `AllowMovement`, `NoDeceleration`; cost `Cooldown TimeUse 100` (1786 ticks); `InterruptCost` 120; `CastOutroTime 1.4`, `FinishTime 6`; `Prep` and `Finish` uninterruptible; effect `HyperjumpInitialCP` |
| B10 | `voidmulti` EffectData:255–277 (`HyperjumpInitialCP`), BehaviorData:119–125 | A channelled persistent, one period of **1.4 s** (25 ticks), with validators (not fungalled, not abducted, placement); while it runs the ship may not move, turn, attack or cloak; then `HyperjumpCreatePrecursor` at the target point (`SpawnRange 10`) |
| B11 | `void` EffectData:1031–1080; BehaviorData:307–360; `voidmulti` BehaviorData:114–118 | `HyperjumpTeleportOut` **0.6 s** (11 ticks): invulnerable, untargetable, stasis, no moving, turning or attacking; at its expiry `HyperjumpTeleport` (`PlacementRange 15` around the precursor) and `HyperjumpTeleport` **4.8 s** (86 ticks): invulnerable, untargetable, stasis, no attacking; at its expiry `HyperjumpTeleportIn` **0.6 s** (11 ticks), as `TeleportOut` |
| B12 | `core` AbilData:1371–1374 (`move`); `voidmulti` AbilData:70–73 (`BattlecruiserMove`); `core` `CAbilMove default` | `move` sets `FollowRangeSlop 1`; `BattlecruiserMove` and the class default set none (B-223) |

### 2.5 Verify items (settled by WP0 before any code)

| # | Item | How settled |
|---|---|---|
| V-1 | The Hellbat's weapon timing (`DamagePoint`, `Backswing`, random delay) from the `CWeaponLegacy` default chain, and whether `OffsetByUnitRadius` and `ExtendByUnitRadius` map onto `SplashShape::Arc` as the existing 180° arc reads them | Read `core` WeaponData, `weapon.rs` `SplashSpec::reach_distance` |
| V-2 | Hellbat training: `FactoryTrain` lists `HellionTank` with `Time 30` and `HaveArmory` | Read `FactoryTrain` in every layer |
| V-3 | Weapon upgrade lines of the Hellbat (H5) and the Archon (A4) in the latest layers, including any per-level Light or Biological bonus | Read `UpgradeData` |
| V-4 | `MorphSpec` validation, admission and finish for a unit morph without a cocoon: the `back_morph` rule, cost 0, `requires_structures`, a group command, and the life fraction carried | Read `catalog/morphs.rs`, `production/morph.rs` |
| V-5 | `Infernal Pre-Igniter`'s `ModifyUnitStat` applies to the archetype named, so a Brawler line is a second effect, and a morphed unit reads its new archetype's stat at once | Read `upgrades.rs` |
| V-6 | The cocoonless morph keeps the entity, its id, selection, control groups and upgrades, and its weapon cooldown is reset by the archetype swap | Read the morph finish |
| V-7 | The Battlecruiser's switch weapon and tracker (B5): what of `BattlecruiserDamageSwitch` and `BattlecruiserAttackTrackerCP` is observable beyond "the batteries fire at the target chosen". If the "tracked" and "threatens" sorts change which target is taken, B-381 records them (§15) | Read `voidmulti` EffectData and the sort definitions |
| V-8 | `YamatoTargetFilters` and the laser missiles' speeds (`ATSLaserBatteryLMWeapon`, `ATALaserBatteryLMWeapon`) | Read `ValidatorData`, `MoverData` |
| V-9 | The jump's precursor placement for an air unit: any point within the map's playable area fits; a point outside it is moved to the nearest playable point within `SpawnRange` 10, else the cast is refused | Read `HyperjumpCreatePrecursor`, `BattlecruiserPlacementCheck`; the existing `BlinkTeleport` placement |
| V-10 | No existing world (golden, pin, matrix battle, showcase, movement harness) contains a Hellion morph, a templar merge, or a Battlecruiser analogue, so round A moves nothing (S-R1) | Census script in `~/scratch/roster-build/` |
| V-11 | `Entity` already carries everything a merging Archon needs except the countdown and partner, and the effect engine's statuses run an expiry point where `expire_effect` can run | Read `entity.rs`, `effects/status.rs` |
| V-12 | The client's command card shows a morph from the archetype's `morphs`, and an ability's prep can reuse the channel progress bar | Read `battle_hud::card` |

---

## 3. Diagnosis (on `main` `f409bdea`, read from the code)

- **No Hellbat.** `napalm_wheeler` (unit type 14) has no morph. `MorphSpec::back_morph` is accepted only where the
  target has a forward morph into the source; the structure pair (Gateway ↔ Warp Gate) is its only use.
  `MorphSpec` has no random extra and no research modifies a morph's time (`UpgradeEffect` has
  `ModifyModeTiming` for modes only).
- **No merge.** Nothing removes two units and makes one. `UnitOrder` ends at `CancelChannel` (tag 32).
- **No Battlecruiser.** Every weapon has its own cooldown. An ability has a backswing (`cast_backswing_ticks`) and an
  optional spell channel, but no prep before its effect and no hold after it. Statuses have no invulnerable or
  untargetable flag and no expiry effect; the effect engine has no teleport node (Blink's teleport is an ability
  effect, `AbilityEffectSpec::BlinkTeleport`).
- **B-223.** Every follow uses `movement_rules.ron` `pursuit.follow_range_slop` 1.

---

## 4. Design decisions

### D-1. The Hellbat analogue and its two morphs

The Hellbat is its own unit type in 5.0.14 (H1), reached by `CAbilMorph` both ways (H3). Life, attributes, speed,
radius, cargo size and weapon all differ from the Hellion's. It becomes **its own archetype**, `napalm_brawler`, and
the switch is the existing **unit morph** (`MorphSpec`), which already swaps the archetype on the same entity,
carries life as a fraction of the maximum (`heal_on_finish: false`, as 5.0.14 morphs do), charges the target's totals
less the source's (0 here: both cost 100 minerals and 2 supply), checks `requires_structures`, and stands the unit
(`mobile_while_morphing: false`, `WaitUntilStopped 1`).

```ron
// napalm_wheeler
morphs: [(
    into: "napalm_brawler",
    via: None,
    ticks: 71.428571428,                 // MorphToHellionTank Stats 0.33 + 3.67 s (swarm AbilData:737-756)
    random_delay_max_ticks: 4.4642857142, // RandomDelayMax 0.25 s
    requires_structures: ["weapons_arsenal_dome"], // HaveArmory
    heal_on_finish: false,
)],
// napalm_brawler: the same with into: "napalm_wheeler" and back_morph: true (MorphToHellion, :583-603)
```

Changes:
1. **`MorphSpec::random_delay_max_ticks: SimScalar`** (serde default 0). When positive, the morph's start draws one
   value uniformly in `0..=max` from the world's seeded generator, exactly as a mode's random extra is drawn, and
   adds it to the countdown it starts. The countdown is already hashed; **no new field**, and no draw when 0, so no
   existing world changes.
2. **`back_morph` on units.** Validation accepts a declared reverse on a unit morph by the same rule as on a
   structure: the target must have a forward morph into the source. The forward edges stay acyclic.
3. **Training.** `machining_plant_dome` trains `napalm_brawler` too, with `requires_structures:
   ["weapons_arsenal_dome"]` (V-2).
4. **Group command.** A morph command given to a selection is admitted per unit (H3 `ToSelection`), as the existing
   morph command does (V-4).

`napalm_brawler` reads H1–H2, with `weapon_class: "directorate_vehicle_weapons"` (+2 per level, H5),
`armor_class: "directorate_vehicle_plating"`, splash `Arc(arc_deg: 45.0)` of one zone radius 2, fraction 1,
`origin: Attacker`, `cliff: Any` (a `CEffectEnumArea`, as the Hellion's line, V-1), target flags ground only,
`acquire_tie_break: LeastTurning` (H2 `AcquirePrioritization ByAngle`). The Repair Shuttle analogue heals it (Biological) and the worker
analogue repairs it (Mechanical); both follow from attributes with no change.

### D-2. Smart Servos' Hellbat part and Infernal Pre-Igniter (B-68)

A new upgrade effect re-times a unit morph:

```rust
/// Changes the duration and random extra of a unit morph once the owner has completed the upgrade
/// (5.0.14 `EffectArray` on a `CAbilMorph`'s `Stats` and `RandomDelayMax`, Smart Servos on the Hellion
/// morphs). Read when a morph starts; a morph already running keeps its countdown.
ModifyMorphTiming { source_slug: String, into_slug: String, ticks_delta: SimScalar, random_delay_max_delta: SimScalar },
```

Smart Servos gains two lines (H7): each Hellion morph `ticks_delta: -35.714285714` (4 s → 2 s), and
`random_delay_max_delta: -4.4642857142` (→ 0). Validation refuses a delta that leaves the ticks at or below 0 or the
random maximum below 0. The `Collide` and `Actor` lines change nothing: `Collide` equals `Stats` before and after,
and the client times the morph's look from the countdown.

Infernal Pre-Igniter gains `ModifyUnitStat(target_slug: "napalm_brawler", bonus_damage_delta: 12.0)` beside the
Hellion's +5 (H6, V-5). With both lines B-68 has no clause left and closes.

### D-3. The Archon analogue

`twin_soul_avatar` reads A1–A3: `max_hp` 10, `max_shields` 350, `shield_regen_per_tick` 0.112,
`shield_regen_delay_ticks: Some(179)`, `attributes` Psionic | Massive, `max_speed` 0.1575, `collision_radius` 1.0,
`terrain_radius: Some(0.5625)`, `separation_radius` 0.75, `sight_radius` 9, `supply_cost` 4, cost 100/300 (the score
value; nothing pays it, A5), `cargo_size` 4, `weapon_class: "enclave_ground_weapons"` (A4, V-3). Weapon: 25,
`attribute_bonuses: [(Biological, 10.0)]`, range 3, period 31, ground and air, a circle splash of three zones with
`origin: Target` (the struck unit takes the full amount and the area spares it, `ExcludeArray Target`) and
`cliff: Any`. No structure trains it and no builder raises it: it carries **`merge_only: true`**, checked at load
like `morph_only` (some archetype's `MergeSpec` must name it).

### D-4. The merge capability

```rust
/// Two units that merge into one (5.0.14 `CAbilMerge`, the templars' Archon Warp; plan
/// `2026-12-15-hellbat-archon-battlecruiser` D-4). Catalog data, not hashed.
pub struct MergeSpec {
    /// The archetype the pair becomes; its row carries `merge_only`.
    pub into: String,
    /// Exact ticks from the pair's contact to the merged unit's readiness (`Info Time`).
    pub ticks: SimScalar,
    /// Archetypes this unit may merge with (itself included where allowed).
    pub partners: Vec<String>,
}
```

`ArchetypeCapabilities::merge: Option<MergeSpec>`. `cerebral_elder` and `shadow_visitor` both carry `into:
"twin_soul_avatar"`, `ticks: 214.285714285`, `partners: ["cerebral_elder", "shadow_visitor"]`. Validation: both
ends of every partner pair must name the same `into`, `into` must be `merge_only`, and the merged unit's supply must
equal the pair's (so a merge never changes supply). No resources move (A5 `IgnoreUnitCost`).

### D-5. The merge order and the merging state

**Order.** `UnitOrder::Merge { partner: Option<EntityId> }`, **tag 33**.
- `Some(p)` (A5 `WithTarget`): admitted when both units are the owner's, completed, not loaded, not already merging,
  and each lists the other's archetype in `partners`. Both units take the order, each naming the other.
- `None` (A5 `SelectedUnits`): the command's units are paired by **U-65 (a)**: repeatedly take the eligible pair at
  the least distance (centre to centre), the lower ids first on a tie; a unit left over keeps its current order.
  Each pair then receives `Some` orders as above.
- A unit merging is commandable until contact (any new order cancels its half, and its partner's order then ends as
  well, at its next tick). A queued merge waits behind earlier orders like any order.

**Approach.** Each unit moves toward its partner's current position by ordinary movement, with no new movement rule.
**Contact** is edge distance ≤ 0 under the contact solver's tolerance, or the two being within each other's
`separation_radius` (**verify** against what the movement code calls touching, V-11). Movement never pushes for the
merge.

**Contact.** On the tick of contact, in the upkeep phase after movement:
1. Both units leave the world without a death (no death effect, no kill, no score loss), like a hatching morph's
   source (`hatch_range`), with their supply released;
2. a new entity of `into` is created at the midpoint of their positions (**U-66 (a)**), facing the first unit's
   facing, with full life and shields (A6 `VitalStartFactor 1`; **U-67 (a)**), its supply taken in the same tick;
3. it carries `merging_remaining: Some(ticks)` and counts down by one per update; while `Some` it does not move,
   attack, acquire, take orders or appear in a selection command's admission, but it is a target for enemy weapons
   and spells, collides as its archetype, and is drawn; at `None` it is an ordinary unit, idle;
4. a merging unit cannot be cancelled (A6 `Cancelable 0`).

**Hashed state.** `Entity::merge_with: Option<EntityId>` (the partner while approaching; the order already carries it,
but the pair's mutual cancellation needs it after a re-order) and `Entity::merging_remaining: Option<SimScalar>`.

### D-6. The Battlecruiser analogue and its batteries

`star_dreadnought` reads B1: life 550, `life_armor` 3, `attributes` Armored | Mechanical | Massive, air,
`max_speed` 0.105, acceleration from `Acceleration 1` by the conversion every air row uses (V-10 census), radius
1.25, separation 1.25, sight 12, supply 6, 400/300, `build_time_ticks` 1607 (`StarportTrain Train4 Time 90`),
`armor_class: "directorate_vehicle_plating"` (5.0.14 combines vehicle and ship plating; every Directorate air row uses it), trained at `aerospace_hangar_dome` with `requires_structures:
["fusion_reactor_dome"]` (`HaveAttachedStarportTechLabAndFusionCore`; the tech-lab half reads as the existing
Starport rows do).

**Batteries (B2, B3).** `ground_weapon` "Broadside Lasers" 8 and `air_weapon` "Flak Lasers" 5, each range 6,
period 4, firing arc 360, `allowed_movement: Moving`, `fires_outside_attack_order: true`,
`fires_at_other_targets: true`, no random delay, projectiles at the speeds of V-8, `weapon_class:
"directorate_ship_weapons"` (+1 a level).

**Shared cooldown (new).** `WeaponSpec::cooldown_link: Option<WeaponSlot>`: a weapon with `Some(Ground)` reads and
starts the ground weapon's cooldown instead of its own. The air battery carries it (B2 `Cooldown Link`). So the ship
fires one battery every 4 ticks, at whichever target acquisition gives the free battery. No new state; validation
refuses a link to a missing weapon, to itself, or a chain.

**Silence while the cannon is ordered (B4).** `AbilitySpec::silences_weapons: bool`: while an order of such an
ability is the unit's current order (approach, prep, launch), no weapon of the unit launches. Read from the order, no
new state.

### D-7. The Singularity Cannon

```ron
(
    name: "Singularity Cannon",
    target_kind: TargetEntity,
    cooldown_ticks: 1786,          // Cooldown TimeUse 100 (voidmulti AbilData:1326-1339)
    cast_range: 10.0,              // Range 10 (liberty AbilData:1393)
    range_slop: 10.0,              // RangeSlop 10
    prep_ticks: 54,                // PrepTime 3 Normal s
    casts_while_moving: true,      // Flags AllowMovement, NoDeceleration
    uninterruptible: true,
    silences_weapons: true,
    effect: Effect("singularity_cannon"), // LaunchMissile (speed 1.12) -> Damage 240
)
```

**Prep (new).** `AbilitySpec::prep_ticks: u16` (default 0): once the cast commits (in range, target admitted, cost
paid), the caster holds the cast for `prep_ticks` before the effect runs; the cooldown starts at the commit
(`CancelEffect Prep` charges it even if the prep ends early, B6). During the prep the target must stay within
`cast_range + range_slop` (else the cast ends, cooldown kept). With `casts_while_moving` the caster keeps its motion
toward the order's goal and may be ordered to move without cancelling (**verify** B6's `AllowMovement` reading, V-12).
**Hashed:** `Entity::ability_prep: Option<(ability index, target, remaining)>`.

The research `dreadnought_refit` (upgrade 114, 150/150, 2500 ticks, at `fusion_reactor_dome`, B8) unlocks it through
the existing `UnlockAbility` effect.

### D-8. The Fold Jump

Built in `ability_effects.ron` and `statuses.ron` from B9–B11:

```text
Fold Jump (TargetPosition, any distance, cooldown 1786, finish_ticks 108, uninterruptible)
└ ApplyStatus fold_charge (25 ticks: stun-like hold, suppress_attack)          // HyperjumpInitialCP 1.4 s
    expire → ApplyStatus fold_out (11 ticks: invulnerable, untargetable, hold, suppress_attack)
        expire → Set[ Teleport(to: cast point, placement_range: 15, spawn_range: 10),
                      ApplyStatus fold_transit (86 ticks: invulnerable, untargetable, suppress_attack) ]
            expire → ApplyStatus fold_in (11 ticks: invulnerable, untargetable, hold, suppress_attack)
```

New pieces:
1. **`StatusSpec::invulnerable: bool`** — damage to the unit is 0 and no effect node targets it except its own
   status chain. **`StatusSpec::untargetable: bool`** — no weapon, acquisition or ability admits it as a target;
   attacks already in flight at it are lost as for a vanished target (`target_loss_behavior`). Catalog data; the
   statuses' timers are already hashed.
2. **`StatusSpec::expire_effect: Option<String>`** — an effect run on the unit, as target, when the status runs out
   by itself (not when removed). Validation: the chain must be acyclic.
3. **`EffectNode::Teleport(TeleportDef { placement_range, spawn_range })`** — moves the target unit to the cast's
   target point (the root cast's point, carried by the effect context) by the placement rules of
   `AbilityEffectSpec::BlinkTeleport`, for the unit's plane (V-9). Clears no orders (B11 `ClearQueuedOrders 0`).
4. **`AbilitySpec::finish_ticks: u16`** — after its effect runs, the caster's order stays this ability's for
   `finish_ticks` (B9 `FinishTime 6` from the end of the cast's channel: the 108 ticks of out, transit and in); with
   `uninterruptible`, no order replaces it before the end. **Hashed:** `Entity::ability_finish: Option<u16>`.
5. **Hold.** `fold_charge`, `fold_out` and `fold_in` set the existing `stun` flag's movement half only (a new
   `suppress_moving: bool`, since `stun` also stops channels); `fold_transit` does not (B11), but the finish hold keeps
   the ship's order, so it does not move either.

The 1.4-s channel's validators (B10: not fungalled, not abducted) map onto existing breaks: a stun ends a channel
that is not uninterruptible, and the cast is refused while the caster is held by a control spell. **Stasis** (B11)
has no further effect here beyond what invulnerable and untargetable give (§14 F-R3).

### D-9. B-223: the ship's follow slop

`BattlecruiserMove` and the `CAbilMove` class default set no `FollowRangeSlop` (B12); the engine's built-in default
is not in the data. **U-68 (a):** the ship follows with the world's 1, like every unit. B-223 closes as a kept
minor deviation (unsourced engine default) with the plan as its record. Option (b) would add
`UnitArchetype::follow_range_slop: Option<SimScalar>` and set 0 on the ship.

### D-10. What does not change, and identity

No existing archetype's numbers change except `napalm_wheeler` (its morph), `cerebral_elder` and `shadow_visitor`
(their merge), `machining_plant_dome`, `aerospace_hangar_dome` and `fusion_reactor_dome` (training and research
lists), `smart_servos` and `infernal_preigniter` (new lines). Every rule reads a field. No production code names a
slug, ability or upgrade (S-R7). Unit types 81–83 and upgrade 114 are new and unused (Amendment 1: 57–80 and 113 are the Coven's derived rows).

### D-11. Media: interim placeholders (charter §1.2)

Each new identity gets an interim placeholder under swarm-playable D-1–D-5 and its Amendment 2: a byte copy of a
strict-verified real donor atlas, the manifest renamed only, a format-5 provenance record, audited
`InterimPlaceholder`, labelled "interim placeholder" in the client, replaced when the owner's pipeline delivers.

| Identity | Authority | Donor rule |
|---|---|---|
| `twin_soul_avatar` | Q0227 (b) (Enclave grant) | An Enclave ground donor with every state the row publishes (Idle, Walk, Attack), not a templar (its neighbours in a merge) |
| `napalm_brawler` | **Directorate grant, Q0224 (b)**, pending Q0228 (default (a)) | A Directorate ground donor other than `napalm_wheeler`, so a morph is seen to change the unit |
| `star_dreadnought` | the same Directorate grant | A Directorate air donor of the largest footprint, never the Enclave's capital ship (the opponent's look) |

The donors are the builder's visual call (Q0020), recorded in the As built section. Q0224 (b)'s answer asked for these
units "with media under charter §1.2", whose sanctioned route is the interim placeholder; Q0228 asks the owner to
confirm the Directorate grant. With (b) the Directorate rows stay in the catalog, the simulation and the matrix, but
the client's train cards and the skirmish loadouts leave them out until real media land; (c) is Veo spending.
No clip, prompt, look or shader is made (S-R6). Weapon looks reuse keys already in `effects.ron`.

### D-12. The Nocturne Coven

The Coven derives from the Sylvan Swarm only. None of the three units, nor any row this plan changes, is a Swarm row,
so no twin applies and `catalog/derivation.rs` needs no new field. `MergeSpec` and the new `MorphSpec` and
`AbilitySpec` fields are added to its exhaustive destructuring as copied fields, so a later Swarm row that uses them
reaches its twin (P-20).

### D-13. Alternatives considered

- **Hellbat as a mode of the Hellion (`UnitModeSpec`)**, the brief's first suggestion and the route of the Viking,
  Thor and Siege Tank. Rejected: those pairs share life, attributes, speed, radius and cargo, which a mode cannot
  change. The Hellbat would need per-stance overrides of maximum life, attributes, speed, cargo size and separation,
  each read at every call site of those fields, a leaky abstraction. The unit morph already swaps the whole
  archetype on the same entity and carries life as a fraction; the cost is two small fields and one upgrade effect.
- **The merge as a morph with a cocoon.** Rejected: a morph keeps one entity; a merge consumes two.
- **The cannon as a spell channel (`ChannelSpec`).** Rejected: the prep precedes the effect and the channel follows a
  persistent; the data name a `PrepTime`, not a channelled effect.
- **The jump as a new ability effect kind** like `BlinkTeleport`. Rejected: its five timed stages are statuses and a
  teleport, which the effect engine expresses once it has the four general pieces of D-8, each reusable.
- **Modelling the switch weapon and tracker literally (B5).** Rejected unless V-7 shows a visible difference; the two
  batteries with the shared cooldown give the same launches (B-381 records any remainder).

---

## 5. What is published

- `RenderSnapshot` / `PlayerView`: a merging unit's progress (`merging_fraction: Option<f32>`, from
  `merging_remaining` over `ticks`), shown as the morph progress is; an ability prep's progress beside the existing
  channel progress; a unit with an `untargetable` status is flagged so the client does not offer it as a target.
- No new looks.

---

## 6. Determinism and checksum

- **Hashed additions**, encoded after the existing entity fields in this order: `merge_with` (option tag, id),
  `merging_remaining` (option tag, fixed point), `ability_prep` (option tag, ability index, target, remaining),
  `ability_finish` (option tag, remaining); and `UnitOrder::Merge` as tag 33 with its option.
- The morph's random extra is drawn into the existing hashed countdown. `cooldown_link`, status flags, `expire_effect`,
  `Teleport`, `silences_weapons`, `merge_only` and `MergeSpec` are catalog data.
- **Schema 94 provisional** (93 on `main`). It renumbers at WP5 if another plan lands first.
- **One step, one re-record.** WP1–WP4 add every field unencoded. WP5 runs the trace-identity probe over WP1–WP4 at
  schema 93 (every golden checkpoint and pin identical: no pinned world has one of the new units, V-10), then encodes
  all at 94. Goldens and pins are re-recorded once, at WP8. Between WP5 and WP8 the golden tests are red by design,
  so round B hands back only after WP9.

---

## 7. Acceptance: principled properties (fixed before implementation)

### 7.1 Behaviour tests

File `crates/sim_core/tests/hellbat_archon_battlecruiser_tests.rs` unless named.

| # | Property | Test |
|---|---|---|
| P-1 | A Hellion analogue with the Armory analogue morphs to the Brawler in 72 to 76 updates (71.43 plus its draw), keeps its id, and has 135 × its life fraction; it does not move or fire while it morphs | `hellion_morphs_to_brawler` |
| P-2 | The reverse morph returns it with 90 × its fraction; without the Armory analogue both are refused before any change | `brawler_morphs_back`, `morph_needs_arsenal` |
| P-3 | With Smart Servos completed both morphs take 36 updates and draw nothing; a morph started before the research completes keeps its countdown | `smart_servos_halves_the_morph` |
| P-4 | The Brawler's cone strikes ground enemies within 45° and 2 of its edge, not air units, not behind it; 18 vs a Zergling analogue, 30 with Infernal Pre-Igniter; the Hellion analogue keeps its +5 | `brawler_cone_and_preigniter` |
| P-5 | A Repair Shuttle analogue heals a damaged Brawler and not a damaged Hellion analogue | `shuttle_heals_brawler_only` |
| P-6 | Two Mind-Storm Elders ordered to merge walk together; on contact both leave without a death, an Archon analogue appears at their midpoint with 10 / 350, supply unchanged, and acts after 215 updates; struck meanwhile, it loses shields | `templars_merge` |
| P-7 | Elder + Cloaked Abductor and Abductor + Abductor merge; an Elder and a Brawler cannot; a group of five pairs into two merges by least distance and leaves one unit with its order (U-65) | `merge_pairs_and_partners` |
| P-8 | Re-ordering one half before contact ends both halves; after contact nothing cancels the merge | `merge_cancel_rules` |
| P-9 | Validation refuses a `MergeSpec` whose partners disagree on `into`, an `into` without `merge_only`, or a supply mismatch | `catalog` unit tests in `catalog/merges.rs` |
| P-10 | The Archon analogue's pulse deals 35 to a Biological target and 25 to a non-Biological one, reaches air units, and splashes 0.25 / 0.5 / 1 around the target on every cliff level | `archon_pulse` |
| P-11 | A Dreadnought moving past ground and air enemies fires without stopping, one battery every 4 ticks in total, 8 to ground and 5 to air | `dreadnought_batteries_share_a_cooldown` |
| P-12 | With the refit, the Cannon commits in range, holds 54 ticks (the ship moving if ordered), launches 240 at its target, starts a 1786-tick cooldown at commit, and no battery launches from the order's start to the launch | `singularity_cannon` |
| P-13 | Without the refit the Cannon is refused; a target leaving range plus slop during the prep ends the cast with the cooldown spent | `singularity_cannon_refusals` |
| P-14 | The Fold Jump: 25 ticks held and silent (damage taken), then 11 invulnerable and untargetable, the teleport to the point, 86 in transit, 11 arriving; total 133; enemies lose it as a target on tick 26; cooldown 1786 | `fold_jump_timeline` |
| P-15 | A jump to a point off the playable area lands at the nearest playable point within 10, or is refused (V-9) | `fold_jump_placement` |
| P-16 | `expire_effect` runs only on natural expiry, not on removal; the status chain validation refuses a cycle | `catalog` and effect unit tests |
| P-17 | `cooldown_link` validation refuses a missing, self or chained link | `catalog` unit tests |
| P-18 | A follow order on a Dreadnought uses the world's slop (U-68 (a)) | `dreadnought_follows_with_world_slop` |
| P-19 | The checksum encodes the four fields and tag 33; schema 94; the WP5 probe shows every golden checkpoint and pin identical at 93 | `checksum_state_tests.rs`; evidence |
| P-20 | The Coven derivation's output is byte-identical to the base's | `faction_derivation_tests.rs` |
| P-21 | Determinism: the four builds and the movement-order rotations agree on the P-1, P-6, P-11, P-12 and P-14 worlds | determinism jobs |
| P-22 | The three placeholders are listed, installed as byte copies of verified donors, audited `InterimPlaceholder`, and labelled in the focus card; every shipped loadout stays presentable | `placeholder_tests.rs`, `media_tests.rs`, swarm-playable P-7 |

### 7.2 Matrix battles (added to `crates/sim_core/tests/fixtures/matchup_matrix.ron`)

Each claim is fixed now; survivors and leads are recorded from the first run with a trace, and a battle that breaks
its claim is investigated as behaviour, never tuned (Q0162). Tick limits follow from the arithmetic given.

| Battle | Setup | Claim |
|---|---|---|
| `44_brawlers_vs_zerglings` | 4 Brawlers vs 16 Razor Mantis (400 vs 400 minerals), attack-move | The Brawlers win on every seed: an 18-damage cone two-shots a 35-life Zergling analogue and strikes several |
| `45_hellions_morph_then_hold_zerglings` | 4 Hellion analogues with the Armory analogue ordered to morph at tick 0; 16 Razor Mantis attack-move from 40 cells (≈ 175 ticks away) | The morph ends before contact and the Brawlers win, as in 44 |
| `46_archon_vs_3_marines` | 1 Archon analogue vs 3 Aegis Pulse Bots | The Archon wins, losing shields only (two pulses kill a 45-life Marine analogue; three Marines deal at most ~220 before they die) |
| `47_templars_merge_then_fight` | 2 Mind-Storm Elders ordered to merge at tick 0, then attack-move at tick 240; 3 Aegis Pulse Bots on Hold Position 20 cells away | The merge completes and the Archon wins, as in 46 |
| `48_dreadnought_vs_6_marines` | 1 Star Dreadnought vs 6 Aegis Pulse Bots | The ship wins with more than half its life |
| `49_cannon_kills_a_sieged_tank_in_time` | A refit Dreadnought 8 cells from a sieged Railgun Crawler (175 life, armour 1); Cannon cast at tick 0; limit = 54 + missile flight + 10 ticks | The tank dies within the limit, which the batteries alone (silent during the prep) could not do |
| `50_dreadnought_jumps_onto_workers` | A Dreadnought at one corner jumps at tick 0 onto 6 Forager Ants in the opposite corner | The workers die and the ship lives; no worker is struck before tick 133 |

The matchup script (`sim_fixtures::matchup`) gains a `morph` entry (by target archetype) and a `merge` entry (pairs
by U-65), each on its own tick, so 45 and 47 are expressed as commands (WP7).

---

## 8. Worlds that move (predicted)

WP0 counts, on every pinned world (goldens, the matrix at its seeds of record, the movement harness's development
range, the showcase scenarios, the skirmish starts): (a) a unit of the three new archetypes; (b) a morph of
`napalm_wheeler`; (c) a merge; (d) a research of Smart Servos or Infernal Pre-Igniter (whose new lines touch only the
new archetype and the Hellion morph). All are expected zero except (d), whose worlds change nothing because no
Hellion in them morphs. So **no pinned world moves** in WP1–WP4 (S-R1), and WP5 changes checksums by the schema
only. The new battles 44–50 are added, not restated.

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-R1 | Any golden checkpoint, pin or existing matrix battle differs after any of WP1–WP4 | Stop; report the first differing tick and entity with a trace. The plan predicts none |
| S-R2 | The probe at WP5 differs at schema 93 | Stop; a field is read before it is hashed |
| S-R3 | A new battle breaks its §7.2 claim | Stop; trace it. Broken behaviour (a unit stalling, a merge that never meets, a battery that never fires) is a bug to fix; a correct trace with a different winner goes to the orchestrator, who amends the claim with the trace (Q0190 (a)) |
| S-R4 | The merge needs a movement rule beyond ordinary moves (a push, a forced overlap) | Stop; amend D-5 |
| S-R5 | V-7 shows the tracker sorts change which target is taken in a way the existing acquisition cannot express without a new acquisition mode | Stop before WP3's batteries; the orchestrator decides between B-381 (kept) and an amendment |
| S-R6 | A media, prompt or showcase check requires a clip or look not in the interim rule | Stop and escalate (charter §1.2); author no stand-in |
| S-R7 | Any production code names a unit, ability, upgrade or status to decide a rule (C5) | Stop; read the spec |
| S-R8 | A determinism difference between the four builds or the rotations, a throughput row below 25 ticks/s, or callgrind `64x64, 400` above +2 % Ir per tick against the base | Stop; report the row |
| S-R9 | A verify item (§2.5) or a source read during the build contradicts §2 or a Q0228 default | Stop before the affected WP; the orchestrator amends |
| S-R10 | Q0228 is answered (b) or (c) before WP6 | Build WP6 to the answer; it changes only the registry and the card gating |

---

## 10. Client consequences

- **Command card.** The morph buttons come from `morphs` (V-12). A Merge button on units with `merge` (group:
  `SelectedUnits`; with a target: `WithTarget`). The Cannon and the Jump are ordinary ability buttons; the Jump's
  target cursor accepts any point.
- **Selection.** When a merge completes, the new unit replaces either source in the selection and control groups that
  held it (client only; 5.0.14's `BestUnit` behaviour).
- **Progress.** The merging unit's progress and the Cannon's prep use the existing progress bar.
- **Targets.** An untargetable unit is not offered as a click target.
- **Labels.** The three placeholders carry the "interim placeholder" label (swarm-playable D-6).
- **Skirmish AI** is not taught to morph, merge, cast or jump (F-R1).

---

## 11. Work packages (commit order)

Base: `origin/main` (with `placeholders-ce` landed before WP6). Each implementation round hands back after
`git merge origin/main`, `cargo gate quick` and its targeted tests. A verifier runs `cargo gate package` once, on the
final tree (Q0061, owner 2026-12-12). Builds use `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, and
any workspace `cargo test` runs under `flock -o ~/scratch/gate.lock`.

**Rounds.** Round A (one agent, branch `roster-build`) builds WP0–WP4, which add no encoded state; goldens, pins and
existing battles must stay identical (S-R1). Round B (one agent, the same branch) builds WP5–WP9 in order and hands
back only after WP9, because golden tests are red between WP5 and WP8 by design (§6). Then one package gate and the
batch landing.

### WP0: records, verify items and counters (XS; docs and scratch)
Settle V-1 to V-12 into `docs/evidence/2026-12-15-hellbat-archon-battlecruiser.md` §1, with the §8 census. Register
B-381 if V-7 requires it (§15). Point B-68, B-69 and B-223 at this plan in `DESIGN.md` §4.

### WP1: the Brawler and its morphs (M; `sim_types`, `sim_core`, data)
D-1, D-2: the archetype row, `random_delay_max_ticks`, `back_morph` on units, `ModifyMorphTiming`, the two upgrade
lines, the Factory's list. P-1–P-5. Close B-68.

### WP2: the Archon and the merge (M–L; `sim_types`, `sim_core`, data)
D-3–D-5: the archetype row, `merge_only`, `MergeSpec`, `UnitOrder::Merge` (tag 33, unencoded), pairing, approach,
contact, the merging state (unencoded). P-6–P-10. Close B-69.

### WP3: the Dreadnought, its batteries and the Cannon (M; `sim_types`, `sim_core`, data)
D-6, D-7: the archetype row, `cooldown_link`, `silences_weapons`, `prep_ticks` (unencoded state), the Cannon's
effect, `dreadnought_refit`, the Starport and Fusion Core lists. P-11–P-13, P-17.

### WP4: the Fold Jump and the slop (M; `sim_types`, `sim_core`, data)
D-8, D-9: status flags and `expire_effect`, `suppress_moving`, `EffectNode::Teleport`, `finish_ticks` (unencoded
state), the four statuses and the ability. P-14–P-16, P-18. Close B-223 (kept, U-68).

### WP5: the schema (S; `sim_core` checksum)
The trace-identity probe at 93 over WP1–WP4 (S-R2), then encode §6's fields at **94**. P-19.

### WP6: media and client (M; `assets/media`, `asset_baker` run only, `client`)
D-11: the three registry entries and the Directorate grant (per Q0228), `asset_baker placeholders install`, the
audit; §10's card, selection, progress and target changes; §5's published fields. P-22 and the client tests of §10.

### WP7: matrix battles (S; `sim_fixtures`, fixtures)
The `morph` and `merge` script entries; battles 44–50 with §7.2's claims; record survivors and leads from the first
run with traces in the evidence. S-R3.

### WP8: the one re-record (S; fixtures, evidence)
Re-record goldens and pins once (schema only, §8). Restate nothing unless a world moved (then S-R1 had to fire).

### WP9: bookkeeping (XS; docs)
`DESIGN.md` §4 rows closed, `## As built`, README row status and evidence link, Q0228's state.

---

## 12. File ownership

| WP | Files |
|---|---|
| WP0 | `docs/evidence/2026-12-15-hellbat-archon-battlecruiser.md` (new), `DESIGN.md` §4 |
| WP1 | `crates/sim_types/src/{morph.rs,upgrades.rs}`, `crates/sim_core/src/{catalog/morphs.rs,catalog/derivation.rs,production/morph.rs,upgrades.rs}`, `assets/catalog/{units.ron,structures.ron,upgrades.ron}` |
| WP2 | `crates/sim_types/src/{commands.rs,merge.rs (new)}`, `crates/sim_core/src/{catalog.rs,catalog/merges.rs (new),catalog/derivation.rs,entity.rs,world/merge.rs (new),world/upkeep.rs,world/commands.rs}`, `assets/catalog/units.ron` |
| WP3 | `crates/sim_types/src/{weapon.rs,commands.rs}`, `crates/sim_core/src/{combat/**,world/abilities.rs,catalog/weapons.rs}`, `assets/catalog/{units.ron,ability_effects.ron,upgrades.ron,structures.ron}` |
| WP4 | `crates/sim_types/src/effects.rs`, `crates/sim_core/src/{effects/**,world/abilities.rs}`, `assets/catalog/{statuses.ron,ability_effects.ron,units.ron}` |
| WP5 | `crates/sim_core/src/{checksum.rs,checksum/encoding.rs}` |
| WP6 | `assets/media/interim_placeholders.ron`, installed atlases and records, `crates/sim_core/src/snapshot*`, `crates/client/src/**` (card, selection, progress), client tests |
| WP7 | `crates/sim_fixtures/src/matchup.rs`, `crates/sim_core/tests/fixtures/matchup_matrix.ron`, the evidence file |
| WP8 | golden and pin fixtures, the evidence file |
| WP9 | `DESIGN.md`, `docs/plans/README.md`, this plan, `docs/questions/closed/0228-hellbat-archon-battlecruiser-details.md` |

---

## 13. Owner questions (filed)

[Q0228](../questions/closed/0228-hellbat-archon-battlecruiser-details.md). Blocking: no. Each default is one rule with
its own test, chosen as the closest reading of 5.0.14 (the owner's Q0216 answer):

- **Main: the Directorate's placeholder grant.** (a) default: the Brawler and the Dreadnought get interim
  placeholders like the Swarm, Coven and Enclave identities. (b) They stay out of the client's train cards and the
  loadouts until real media land. (c) Veo spending for them.
- **U-65.** A group merge pairs by least distance, lower ids first on a tie; a unit left over keeps its order (D-5).
  (b) Pair in selection order.
- **U-66.** The merged unit appears at the pair's midpoint at contact (D-5). (b) At the first unit's position.
- **U-67.** The merging unit has full vitals (`VitalStartFactor 1`) and can be struck (D-5). (b) It is invulnerable
  until ready.
- **U-68.** The Dreadnought follows with the world's slop of 1; B-223 closes as a kept minor deviation (D-9). (b) It
  follows with slop 0 (a new archetype field).

---

## 14. Out of scope and decisions recorded (Q0002)

| Item | Reason left out |
|---|---|
| The Battlecruiser's Weapon Refit as two specializations (`BattlecruiserBehemothReactor`, energy) | Not in 5.0.14 multiplayer (`voidmulti` sets the ship's energy to 0); the refit unlocks the Cannon only |
| The switch weapon and tracker (B5), if V-7 finds a visible remainder | Recorded as B-381 (kept) rather than an acquisition mode built for one unit; S-R5 governs |
| Stasis (B11) beyond invulnerable and untargetable | No other observable in this roster: the ship has no energy, no regeneration to pause, and nothing can cast on an untargetable unit |
| The Archon's `MassiveVoidRayVulnerability` | Removed in `swarmmulti` and `void` |
| Hallucinated Archons, the Sentry's Hallucination | No Hallucination in the roster |
| A jump or merge look, a morph clip | Media are the owner's pipeline (D-11); no stand-in |

**Decisions.**
- F-R1: the skirmish AI is not taught to morph, merge, cast the Cannon or jump.
- F-R2: the Archon analogue joins `enclave_ground_weapons` and the Enclave shield level as every Enclave ground row.
- F-R3: stasis is read as invulnerable plus untargetable for this roster (above).
- F-R4: the Brawler is trained directly as well as morphed (V-2), as in 5.0.14.

---

## 15. Bug rows

**B-381 is reserved** for V-7 (the switch weapon and tracker, kept), registered at WP0 only if V-7 finds a
remainder. **B-382 and B-383 are reserved** for findings during the build. B-68 closes at WP1, B-69 at WP2, B-223 at
WP4 (kept minor deviation under U-68 (a)).

## 16. Risks

| Risk | Mitigation |
|---|---|
| Removing two entities and adding one mid-tick disturbs iteration order or the spatial index | The contact step runs in upkeep after movement, on a sorted list of pairs; P-21's rotations |
| The shared cooldown changes the fire pipeline for every weapon | One branch taken only when `cooldown_link` is `Some`; S-R8's callgrind bar |
| Untargetable units break acquisition invariants (a target that vanishes without dying) | Reuse the vanished-target path of cloaked or loaded units; P-14 checks enemies drop it |
| A unit-morph `back_morph` admits a morph cycle the autocast reads | The autocast reads only structure morphs (`queue`); P-2 |
| Prep and finish holds interact with existing cast admission (queued orders, stuns) | Both are uninterruptible here and tested by P-12–P-14 |

## 17. Numbers (verified on `origin/main` `f409bdea` and every local branch, 2026-12-15)

- Checksum schema **94** provisional (`main` at 93; no branch ahead of `main` holds a higher one).
- Bugs: **B-381 reserved** (V-7), **B-382–B-383 reserved** (build). B-378 is swarm-playable's; B-379–B-380 are its
  reservations.
- Question: **Q0228**; engine details **U-65 to U-68** (Q0227 ends at U-64).
- `UnitOrder` tag **33** (`Merge`); `CancelChannel` is 32.
- Unit types **81, 82, 83**; upgrade id **114** (Amendment 1: 57–80 and 113 are the Nocturne Coven's derived rows, which the
  census of planning missed).
- Scratch: `~/scratch/plan-roster/` (planning), `~/scratch/roster-build/` (build records).

## Amendment 1 (orchestrator, 2026-12-15): round A's numbers and the far Fold Jump

Recorded by the round B builder on the orchestrator's brief.
- **Numbers.** Unit types 57–80 and upgrade 113 are the Nocturne Coven's derived rows (`faction_derivations.ron`),
  which the planning census missed. The orchestrator accepts round A's renumbering: the Brawler is unit type **81**,
  the Archon analogue **82**, the Dreadnought **83**, and `dreadnought_refit` upgrade **114**. §1, D-7, D-10 and §17
  are corrected to match.
- **A Fold Jump far off the map.** P-15's "or is refused" is not built: a jump to a point more than `spawn_range` (10)
  off the map is accepted at the order (admission knows nothing of the tree's teleport), its stages run, and the
  ship stays where it was (evidence V-9). The orchestrator keeps this default; it is recorded as a minor detail.

## As built (rounds A and B, branch `roster-build`, 2026-12-15)

**Round A (WP0–WP4)**, `ee03d701`, `cbec7d35`, `aae6de0b`, `c4164afe`, `e35f08de`; evidence §1–§3. Departures from the
blueprint, each recorded in the evidence:
1. Unit types 81–83 and upgrade 114 (Amendment 1).
2. V-4: a morph command to a selection morphs every unit only where the morph says so, `MorphSpec::to_selection`
   (default `false`, so every existing morph keeps 5.0.14's `BestUnit`); both Hellion morphs set it.
3. V-7: `WeaponSpec::cooldown_link` is **not built**. An entity already has one weapon cooldown for all its weapons and
   acquisition ranks one target across both slots, so the two batteries share the cooldown as 5.0.14's switch weapon
   does; P-11 proves one battery every 4 ticks, and P-17 has nothing to refuse. The `GroundTarget` sort is B-381 (kept,
   minor).
4. V-9: the far Fold Jump is accepted and the ship stays (Amendment 1).
5. V-11: `EffectContext::cast_point` carries the root cast's point to the `Teleport` node.
6. P-5 narrowed: the roster has no heal or repair (B-382 registered).
7. The Fold Jump's hold counts from the commit (`finish_ticks: 133`), and its statuses carry no attack suppression:
   the hold action-locks the ship, which silences both batteries.
8. The Cannon's silence also drops a swing already winding up when it starts.
The Brawler's cone is an attacker-centred `SplashShape::Arc` of radius 2.625 (the search's 2 extended by its own
radius; V-1).

**Round B (WP5–WP9).**
- **WP5** (`0e1f0e23`; evidence §4): the trace-identity probe at schema 93, on round A with `placeholders-ce`
  `1953f06f` and `origin/main` merged, reproduced every golden checkpoint and pin (S-R2 did not fire). Schema **94**
  encodes `Entity::merge` (partner, forming countdown) and `Entity::holds` (prep: ability, target point, target unit,
  ticks; finish: ability, ticks) after `autocast_block_ticks`, `EffectContext::cast_point` after `target`, and
  `UnitOrder::Merge` as tag 33 with its partner (P-19).
- **WP6** (`83636f96`): donors (the builder's visual call, Q0020): `twin_soul_avatar` ← `colossus_mech` under the
  Enclave's `Q0227 (b)` grant (the Enclave's only verified ground donors, `burrow_scorpion` and `brood_mite`, are the
  templars' it merges from, so the next tier, the Directorate's ground unit of its radius 1); a new Directorate grant
  with authority `Q0224 (b)` (Q0228 default (a)): `napalm_brawler` ← `shock_golem` (a Directorate ground donor, not the
  Hellion analogue's), `star_dreadnought` ← `sky_bastion` (the Directorate's largest air footprint, radius 0.75, tied
  with three; never the Enclave's capital ship). `placeholders install` and `check`: 113 listed, all installed and
  `InterimPlaceholder`. Published (§5): `PlayerView::forming` and `::ability_preps` (ticks left and whole; the client
  derives the share), `StatusFlags::untargetable`, and `SimWorld::completed_merges` (`MergedView`, offered on the merge's
  tick) for the client's selection. Client (§10): one Merge entry, the instant pairing when two or more selected units
  merge (`SelectedUnits`) and the targeted `CommandMode::MergeWith` with one (`WithTarget`); "Merging" and "Preparing"
  bars on the focus card; an untargetable unit is no click target for a right click, a targeted mode or the minimap,
  but stays selectable; a merged unit takes its sources' places in the selection and control groups
  (`BattleSelection::take_merged`). Tests: `a_merge_and_its_forming_are_published`,
  `a_prep_and_an_untargetable_ship_are_published`, the encoding units of P-19, the card's
  `units_that_merge_offer_merge_alone_targeted_and_together_paired` and the selection's
  `a_merged_unit_takes_its_sources_places`.
- **WP7** (`672ed38e`; evidence §5): the script gained `structures`, `order_tick`, `morphs` and `merges`; the run and
  the trace tool follow merges. Battles 44–50 hold their claims on every seed of record (S-R3 did not fire). Battle 49
  casts on tick 1 (a first-tick cast sees no target); battle 50's no-strike clause is the test
  `battle_50_strikes_no_worker_before_the_arrival`.
- **WP8** (`50aa41e8`; evidence §6): the four goldens and every checksum pin re-recorded for the schema's bytes only; no
  world moved, nothing restated.
- **WP9**: B-68 and B-69 **fixed**, B-223 **kept** (minor, U-68 (a)) in `DESIGN.md` §4; this section; the README row;
  Q0228 stays open with its state noted (every default built).
- **S-R8** (evidence §7): callgrind `64x64, 400` −0.73 % Ir per tick against the base; every throughput row meets
  25 ticks/s. The determinism builds of P-21 run in the package gate.
- **S-R7** held: no production code names a unit, ability, upgrade or status.

**Round C (integration fixes, 2026-12-15).**
- `placeholders-ce` `5ac3ccd4` merged (each byte-identical atlas decoded and uploaded once through `SharedAtlases`;
  its 71 placeholders listed in `flipbook_coverage.ron`); `origin/main` `220cb88e` was already in round B.
- `crates/client/tests/data/flipbook_coverage.ron` lists the roster's three placeholders, `napalm_brawler`,
  `star_dreadnought` and `twin_soul_avatar`, under `catalog_units`.
- Donor re-baked (swarm plan D-5): `star_dreadnought`'s donor `sky_bastion` was re-baked by `220cb88e`, and WP6
  (`83636f96`) installed the copy after that merge. `placeholders install` re-run reports every entry `unchanged`
  (PNG SHA-256 equal to the donor's, the manifest differing only in `name`); `placeholders check` (113 listed, all
  installed), `audit-media --strict` (required set 34 of 34) and `placeholder_tests` (8) pass.
- The client integration tests OOM-killed in round B were run one file at a time (GPU children on the RX 580, radv,
  through `gpu_run.rs`), all green: `battle_card_tests` 39, `battle_cast_tests` 6, `battle_hud_tests` 36,
  `battle_input_tests` 42, `battle_mode_tests` 22, `runtime_media_tests` 18, `runtime_assets_tests` 11,
  `sync_steady_state_tests` 25, `swarm_card_live_tests` 2, `minimap_tests` 27, `battle_context_order_tests` 35,
  `effect_catalog_tests` 42, `smog_golden_tests` 19, `round2_visual_tests` 22, and the GPU files that failed on
  `placeholders-ce`: `render_pool_gpu_tests`, `stance_gpu_tests`, `attack_snapshot_gpu_tests`,
  `cliff_contact_gpu_tests`, plus `status_gpu_tests`.

**Owner confirmation (2026-12-16).** The owner answered [Q0228](../questions/closed/0228-hellbat-archon-battlecruiser-details.md)
with every default this plan was built on: main choice (a), the Pyre Brawler and the Star Dreadnought keep their
interim placeholders under the Directorate grant `Q0224 (b)` (WP6), and U-65 (a), U-66 (a), U-67 (a) and U-68 (a)
(each already under its own test; B-223 kept, minor). Nothing changes in code, data or media; S-R10 does not fire, and
Q0228 is closed.
