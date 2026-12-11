# Blueprint: Defender Mode, Assault Mode and directional mode switches (B-27, B-46, B-95)

This plan settles three rows of the bug register that plan
[`2026-11-05-sc2-deviation-fixes`](2026-11-05-sc2-deviation-fixes.md) left to its abilities package (WP18):

- **B-27:** the Liberator analogue (`sky_bastion`) has no Defender Mode, so it has no ground attack at all (its
  fighter-mode ground attack was removed by that plan's WP2).
- **B-46:** the Viking analogue (`vector_interceptor`) cannot land (Assault Mode).
- **B-95:** a queued mode switch toggles whatever stance the unit has when it runs; 5.0.14's morphs are one ability
  per direction, so a second queued switch would be refused.

All three are the same mechanism: StarCraft II 5.0.14's paired `CAbilMorph` transformations, which this codebase
models as **modes** (`UnitModeSpec`, entered and left by a `ToggleMode` ability; Siege Mode and the Lurker's
burrow are the precedents). The plan makes the switch **directional** (B-95), teaches a mode two things it cannot
express today, **a zone on the ground it was entered on** (B-27) and **a different plane and locomotion** (B-46),
and adds the two catalog rows.

A full plan is required (charter §6): new mechanics, a new player order, new hashed state and a checksum schema.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-07 against `main` at
`67c248e2` (checksum schema 79, `UnitOrder` tags to 28). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; the new rows of WP0 |
| Charter §3.3: no hardcoded identities; mechanics are capabilities read from data | Standing rule | D-1 to D-7: every rule reads `UnitModeSpec`, never a unit |
| Charter §1.2 and Q0182 (placeholder media only as an interim step when real media is planned) | Standing rule | §10, §13 (draft owner question on paid media) |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0069: each `CAbilMorph` section drives its own subsystem; a mode's `cast_ticks` is the `Stats` section's end | Followed | D-5, D-6; the sections not modelled are a registered minor deviation |
| Owner, 2026-11-20: no fitting to fixed seed sets; judge on principled properties | Followed: no tuned constant; every value is 5.0.14 data | §7, §8 |
| Q0052 (sanctioned deviations) | Read; nothing there touches these units or mode switches | — |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0189, 0190) | Read 2026-12-07; none touches modes, the Liberator or the Viking | — |
| Plan `2026-12-07-transport-unload-cadence` (in flight: schema 80, `UnitOrder` tag 29, B-308/B-309) | Read; this plan takes **the next free schema and order tag after the transport build** | §6, WP1 |
| Register numbers | B-306 to B-310 are taken or reserved; new rows take **the next free after B-310**, verified by WP0 | WP0 |
| New owner question | One draft (paid media for the two new stances), not filed by this plan | §13 |

---

## 1. Summary

| Item | Today (`main` `67c248e2`) | After this plan |
|---|---|---|
| Mode switch order | `UnitOrder::CastAbility { ability_index, .. }` on a `ToggleMode` ability toggles the stance the unit has when the order runs (B-95) | `UnitOrder::SwitchMode { ability_index, direction, target }`: `Enter` or `Leave`; a switch whose direction the unit's settled stance already satisfies is refused when it runs, and the next queued order runs (D-1). `CastAbility` on a `ToggleMode` ability is refused (D-1) |
| Liberator analogue (`sky_bastion`) | Air-to-air rockets only; no ground attack (B-27) | **Defender Mode**: flies to within 5 of a chosen point, morphs for 73 ticks, then hovers immobile and shoots ground non-structure units inside a radius-5 circle around the point (75 damage, range 10, period 29 ticks), sees the circle (reveal 5.5), and returns to fighter mode by **Fighter Mode** (28 ticks) (D-3, D-4) |
| Viking analogue (`vector_interceptor`) | Air only (B-46) | **Assault Mode**: lands on the nearest free ground within 3.75 (42 ticks plus up to 9 random), then walks as a ground unit (speed 0.126) with a ground-only Gatling (12, +8 Mechanical, range 6); **Fighter Mode** lifts it again (42 plus up to 9) (D-5, D-6) |
| Mode data | `UnitModeSpec` refuses `mover_type_override`, `air_weapon_override` and a `Some(None)` ground override ("no simulation effect") | A mode may author a **zone** (`ModeZoneSpec`), a **locomotion** (`StanceLocomotion`: plane, speeds, turn rates, terrain radius), a **landing** (`LandingSpec`), a scan range, and an air weapon override, `Some(None)` included (D-2, D-3, D-5) |
| Readers of plane and motion | `UnitArchetype::mover_type`, `max_speed` and six more fields are read directly at about 250 production sites | Read through one stance view, `Entity::locomotion(arch)` (unit-level) or `UnitArchetype::default_locomotion()` (archetype-level); WP3 is a pure refactor proven byte-identical (D-7) |
| Per-unit state | `active_mode`, `channeling_remaining_ticks`, `pending_ability` (hashed) | plus `Entity::mode_zone: Option<SimVec2>` (hashed); the landing site rides in `pending_ability`'s point (D-4, D-6) |
| Checksum | Schema 79 | **The next free schema after the transport build** (provisionally 81) and the next free `UnitOrder` tag (provisionally 30) (§6) |
| Client | The card offers Siege/Tank Mode and Burrow/Unburrow by settled stance | Card entries for Assault Mode, Fighter Mode and Defender Mode (a targeted entry with a radius-5 ring at the cursor); the zone's ring; the landed Viking drawn on the ground (§10) |
| Shipped worlds | — | **No trace moves**: no shipped scenario, matrix battle or golden script orders these switches; WP3 is byte-identical; goldens are re-recorded once, for the schema only, after a trace-identity probe (§8) |

---

## 2. What StarCraft II does

### 2.1 Sources

`SC2GameData` `5444e12f13`, layered core → liberty → libertymulti → swarm → swarmmulti → void → voidmulti →
balancemulti; local copies in `~/scratch/combat_wp3_data/<layer>/`. Normal seconds convert to ticks by × 25 ÷ 1.4
(17.857 ticks per Normal second); speeds by × 0.056 per tick, accelerations by × 0.056² per tick², turn rates by
× 0.056 degrees per tick (the catalog's established conversions). Secondary, for confirmation only (nothing
copied): the StarCraft Wiki mirror in `~/scratch/sc2-wiki/starcraft-fandom/pages/` (`Liberator.wikitext`,
`Viking.wikitext`).

**Liberator (Defender Mode).**

| # | Fact | Source |
|---|---|---|
| L1 | The fighter-mode `Liberator` carries `LiberatorMorphtoAG` and `LiberatorAGTarget`; its card shows `LiberatorAGMode` (Defender Mode) at row 2, column 0, issued through `LiberatorAGTarget` | `void` UnitData:3278, :3315–3316, :3325 |
| L2 | `LiberatorAGTarget` is a `CAbilEffectTarget` with `Range 9`, `Arc 360` in `void`; `voidmulti` and `balancemulti` set `Range 5`, `Arc 0`. No `ToSelection` or `BestUnit` flag is set (**verify** the class default: every selected Liberator takes the order) | `void` AbilData:1695–1700; `voidmulti` AbilData:630–633; `balancemulti` AbilData:556–559 |
| L3 | Its effect `LiberatorTargetMorphOrderInitialSet` applies the hidden `LiberatorTargetMorphBehavior` to the caster, orders `LiberatorMorphtoAG`, and creates `LiberatorTargetMorphDelayPersistent` at the point (`TargetLocationType Point`) | `void` EffectData:3013–3019, :3038–3041, :3054–3060 |
| L4 | The delay persistent waits one period of 4 Normal s (71.43 ticks), then creates `LiberatorTargetMorphPersistent`, which lasts until destroyed, runs every 0.25 s a search of radius 5 (`SearchFilters Ground,Visible;Structure,Missile,Stasis,Dead,Hidden,Invulnerable`) that marks each unit found with `LiberatorTargetMorphAGAttackable` (0.3125 s, one stack per caster) | `void` EffectData:3020–3037, :3043–3053; BehaviorData:1025–1031 |
| L5 | Both persistents reveal radius 5.5 at the point (`RevealRadius 5.5`, `RevealFlags Unfog`) | `voidmulti` EffectData:278–281, :1732–1735; `balancemulti` EffectData:1604–1611 |
| L6 | The zone persistent's periodic validator `LiberatorMorphValidatorCombine`: caster alive, still carrying the morph behaviour, not abducted (`HasNoLiberatorYoink`), not recalled, and within 9 of the point (`LiberatorAGNotOutOfRange`, `LE 9`); `voidmulti`/`balancemulti` add `HasNoLiberatorEnsnare`. When it fails, `LiberatorInterruptedMorphDelayPersistent` (0.125 s) orders the morph back to fighter mode | `void` ValidatorData:33–36, :630–664; `voidmulti` ValidatorData:266–268; `void` EffectData:3088–3093, :3061–3076 |
| L7 | `LiberatorMorphtoAG`: `Stats` Delay 0.5 + Duration 3.5417 = 4.0417 Normal s (72.17 ticks); `voidmulti` zeroes only the `Abils` delay; no `RandomDelayMax`; `WaitUntilStopped 0` | `void` AbilData:1647–1669; `voidmulti` AbilData:647–653 |
| L8 | `LiberatorMorphtoAA`: `Stats` Duration 1.5417 s; `voidmulti` zeroes the `Stats` and `Abils` delays and the `Mover` duration, so 1.5417 s (27.53 ticks); `ToSelection` | `void` AbilData:1670–1694; `voidmulti` AbilData:634–646 |
| L9 | `LiberatorAG`: air plane, flying collision, no `Speed` (immobile), `Turnable 0`, life 180, `Sight 10` (`balancemulti`), abilities `stop`, `attack`, `LiberatorMorphtoAA`, `LiberatorAATarget` (card: Stop row 0 col 1, Fighter Mode row 2 col 1, Attack row 0 col 4), weapon `LiberatorAGWeapon` on turret `LiberatorAG` (`FreeRotate`: 720°/s) | `void` UnitData:3347–3415; `balancemulti` UnitData:431–439; `liberty` TurretData:22–27; `void` TurretData:28–35 |
| L10 | `LiberatorAGWeapon`: `TargetFilters Ground,Visible;Structure,…`, `Arc 360`, `DamagePoint 0.125`, `Period 1.6`; `Range 10`, `RangeSlop 0` in `balancemulti` (13 in `void`); its effect set carries the validator `LiberatorAGTargets` (the target bears this caster's `LiberatorTargetMorphAGAttackable`), checked at launch | `void` WeaponData:331–341; `balancemulti` WeaponData:123–126; `void` EffectData:2985–2994, ValidatorData:659–664 |
| L11 | `LiberatorAGDamage`: 75 (`balancemulti`; 85 in `void`), `Visibility Visible`; ship weapon upgrades add 5 per level | `void` EffectData:3004–3012; `balancemulti` EffectData:352–355; `void` UpgradeData:206, :214, :222 |
| L12 | The missile `LiberatorAGMissile`: one `Guidance` phase, `Acceleration 3200`, `MaxSpeed 40` (2.24 per tick, reached in one tick) | `void` MoverData:423–434 |
| L13 | `LiberatorAATarget` (`CAbilEffectInstant`) removes the morph behaviour and orders `LiberatorMorphtoAA`; the circle ends with the behaviour | `void` AbilData:1702–1706; EffectData:3061–3076 |
| L14 | Advanced Ballistics adds 3 to `LiberatorAGTarget`'s range and to `LiberatorAGWeapon`'s range (`balancemulti`; 2 in `voidmulti`) | `balancemulti` UpgradeData:142–150 |
| L15 | Secondary: the circle is placed anywhere within range, the Liberator is then immobile, attacks only units inside the circle, and receives vision of the location | `Liberator.wikitext`:171 |

**Viking (Assault Mode and Fighter Mode).**

| # | Fact | Source |
|---|---|---|
| V1 | `AssaultMode` (land), `CAbilMorph` into `VikingAssault`, `ToSelection`, `IgnorePlacement 0`, `CollideRange 3.75`, `RandomDelayMax 0.5`; sections `Mover` Delay 0.533, Duration 1.2; `Stats` Duration 2.34; `Actor` 2.34; no `Collide` section. `voidmulti`/`balancemulti`: `WaitUntilStopped 0` | `liberty` AbilData:1410–1430; `voidmulti` AbilData:41–43; `balancemulti` AbilData:41–43 |
| V2 | `FighterMode` (lift), into `VikingFighter`, `ToSelection`, button `Requirements UseFighterMode` (**verify**: `RequirementData` is not among the local copies), `RandomDelayMax 0.5`; `Collide` Delay 1.5; `Mover` Delay 0.6, Duration 0.85; `Stats` Duration 2.333 | `liberty` AbilData:1431–1453 |
| V3 | `VikingFighter` carries `AssaultMode` (card row 2, col 1); `VikingAssault` carries `FighterMode` (card row 2, col 0) plus `move`, `stop`, `attack` (Move, Stop, Hold Position, Patrol, Attack) | `liberty` UnitData:6870, :6893; :6801, :6802–6809 |
| V4 | `VikingAssault`: ground plane and collision (`Ground`, `ForceField`, `Small`; `Locust` from `swarmmulti`), `Speed 2.25` (0.126 per tick), `Acceleration 1000` (3.136), `StationaryTurningRate 999.8437` (55.99°/tick), no `TurningRate` (CUnit default 720, 40.32°/tick), `Radius 0.75`, `InnerRadius 0.375`, `CargoSize 2`, `Sight 10`, Armored and Mechanical, life 135 (`voidmulti`) | `liberty` UnitData:6757–6826; `core` UnitData:39–40; `swarmmulti` UnitData:1011–1013; `voidmulti` UnitData:1985; `balancemulti` UnitData:1856 |
| V5 | `TwinGatlingCannon`: `TargetFilters Ground,Visible;Missile,…` (structures included), `Arc 5.625`, `Period 1`, `Range 6`; `MinScanRange 6.5` (`voidmulti`, `balancemulti`); `DamagePoint` and `Backswing` the CWeapon defaults 0.167 and 0.5 | `liberty` WeaponData:453–462; `voidmulti` WeaponData:262–264; `balancemulti` WeaponData:235–237; `core` WeaponData:16–18 |
| V6 | `TwinGatlingCannons`: 12 (`libertymulti`, `swarm`), +8 Mechanical (`voidmulti`, `balancemulti`); ship weapon upgrades add 1 and 1 Mechanical per level | `libertymulti` EffectData:230–232; `balancemulti` EffectData:878–880; `void` UpgradeData:44; `balancemulti` UpgradeData:262–268 |
| V7 | Smart Servos shortens both morphs' sections (`Stats` of `AssaultMode` by 1.34 s, of `FighterMode` by 1.333 s, and the `Mover` and `Collide` sections) | `balancemulti` UpgradeData:738–752 |
| V8 | Abduct has Viking-specific branches that order `FighterMode` or `AssaultMode` on the abducted Viking (`YoinkIssueFighterModeOrder`, `YoinkIssueAssaultModeOrder`) | `swarm` EffectData:1659, :1685–1688, :1786, :1812–1815 |
| V9 | Secondary: a Viking may be fired on during its transformation by units that attack air | `Viking.wikitext`:214 |

### 2.2 The rules that follow

1. **Each direction is its own ability** (L1, L9, V1–V3). A unit can only use the ability of the stance it is in:
   a landed Viking has no Assault Mode, a defending Liberator has no Defender Mode. A queued second "enter" is
   therefore refused when it comes up, and the unit's next order runs (B-95).
2. **Defender Mode is targeted.** The Liberator flies until the point is within 5 (L2; our cast reach adds the
   caster's radius, plan `2026-11-10-spellcaster-mechanics` D-7.1, as B-305's row records), then morphs for
   4.0417 s (L7) and is immobile (L9). Every selected Liberator takes the order (L2, **verify**).
3. **The zone.** From 4 s after the cast, every 0.25 s, each ground, visible, non-structure unit whose centre is
   within 5 of the point is marked for 0.3125 s; the Liberator's weapon fires only at a target bearing its own mark,
   checked at launch (L4, L10). A missile launched lands whatever its target does after.
4. **Reach covers the zone.** The cast reach is 5 + 0.75 (the Liberator's radius); a target's centre lies within 5
   of the point; so its centre lies at most 10.75 from the Liberator's, and the weapon reaches 10 + 0.75 + the
   target's radius. Every marked unit is in weapon range; no other unit is ever a target.
5. **Vision.** The point is revealed out to 5.5 from the cast until the zone ends (L5); the Liberator's own sight
   is 10.
6. **The zone ends** when the Liberator orders Fighter Mode (L13), dies, is abducted, or ends up more than 9 from
   the point (L6); in the last two cases it then morphs back by itself after 0.125 s (L6). The morph back takes
   1.5417 s (L8).
7. **Landing.** Assault Mode needs ground for the walker: placement is checked (`IgnorePlacement 0`) within
   `CollideRange` 3.75 (V1). The Viking glides to the site during the `Mover` section (0.533 s to 1.733 s), and is
   an air target until its `Stats` end at 2.34 s (V1, V9; Q0069: `Stats` swaps the unit type). It then has the
   walker's plane, collision, motion, weapon and card (V3–V6).
8. **Lift-off** keeps the position; the walker's collision ends at the `Collide` section (1.5 s) and the fighter's
   stats arrive at 2.333 s (V2).
9. **Both Viking morphs draw a random extra of up to 0.5 s** (V1, V2); the Liberator's do not (L7, L8).
10. **Neither stance is an autocast** (no `Flags AutoCast` on any of the four abilities; plan
    `2026-12-07-autocast-toggle` §2.3), so the autocast switch word is untouched.

---

## 3. Diagnosis (on `main` `67c248e2`, read from the code)

- **Modes.** `UnitModeSpec` (`sim_types/src/commands.rs`) authors a stance: channel ticks each way with a random
  extra, `is_immobile`, `unpushable`, `is_cloaked`, `burrowed`, `collision_class`, `orders`, and a replacement
  ground weapon. It also declares `mover_type_override`, `sight_radius_override` and `air_weapon_override`, but
  `UnitModeSpecDef::validate` (`catalog/validation.rs`) refuses them, and a `Some(None)` ground override, with "this mode
  override has no simulation effect". Only `effects/filter.rs::is_air` reads `mover_type_override`.
- **The switch.** A `ToggleMode` ability with a `SwitchMode` effect is ordered as `UnitOrder::CastAbility`;
  `commit_cast` (`world/abilities.rs`) decides "leaving" from `active_mode` **when the cast runs**, starts the
  channel (`begin_mode_channel`, which also makes the unit immobile and unpushable for the channel) and
  `Entity::apply_mode_transition` toggles at the end. `Entity::settled_mode` reads the stance a channel will settle
  in; the client (`battle_pipeline/commands.rs`, `ModeDirection`) uses it to pick the card entry and refuses a
  non-queued switch the settled stance already satisfies, but a queued switch runs as a toggle (B-95, plan
  `2026-11-09-client-mode-commands` D-5). `scenario.rs::enter_modes` issues `CastAbility` on each unit's first
  `ToggleMode` ability.
- **Weapons by stance.** `Entity::siege_weapon` holds the active mode's ground override; `weapon_against` and
  `stance_weapon_against` (`catalog.rs`) read only that. No mode can remove the air weapon.
- **Plane and motion.** About 250 production sites in `sim_core` read `UnitArchetype::mover_type`, `max_speed`,
  `acceleration`, `deceleration`, `turn_rate`, `stationary_turn_rate`, `turn_before_move` and `terrain_radius`
  directly (combat planes, acquisition, movement layers, pathing, transport, creep, vision, snapshot), and about 25
  in `client`. A mode cannot change any of them.
- **Targeted approach.** `cast_approach_goal` (`world/casts.rs`) walks a caster into `cast_reach` only for
  `is_targeted_cast` effects (`Effect`, `PlaceStructure`); a mode switch casts where the unit stands.
- **Placement.** `SimWorld::spawn_place` (`world/spawns.rs`) is the deterministic ring search (centre, then
  0.5-step rings, eight directions) over terrain, structures, the map edge and, with placement on, unit occupancy;
  it is what a landing site needs.
- **Vision.** `collect_sights` (`world/vision.rs`) builds one `VisionSource` per entity, sorted by id; a source
  carries its own position, radius and mover type.
- **Data.** `sky_bastion` and `vector_interceptor` (`assets/catalog/units.ron`) have no modes and no abilities.
  `ability_cooldowns` is a fixed `[u16; 4]`, so adding one ability changes no entity's bytes.
- **Shipped use.** No scenario, matrix battle (`matchup_matrix.ron` has three `vector_interceptor` battles, ordered
  `AttackFirstEnemy` or `AttackMove`), golden script or bench scenario orders a switch of either unit;
  `showcase_effects.ron`'s `EnterModes(player_slot: 0)` reaches only units with a mode today (**verify** in WP0 that
  its player 0 holds no `sky_bastion` or `vector_interceptor`).

---

## 4. Design decisions

### D-0. Why modes, not morphs into second archetypes

5.0.14 makes each stance its own unit type (`VikingAssault`, `LiberatorAG`) and binds the pair with
`LeaderAlias`, `SelectAlias`, `SubgroupAlias`, `HotkeyAlias` and `TechAliasArray` (V4, L9), so that players,
selection, hotkeys and requirements see one unit. Our catalog has two ways to change a unit in place:

- **A morph** (`MorphSpec`, plan `2026-12-02-morphs-larva-warpin-power`) rebinds the entity to another archetype.
  It is a `BestUnit` instant command that pays an increment and can be cancelled for a refund, and the new
  archetype is a new **identity**: the client presents it from its own media (`media.rs` refuses an identity
  without admitted media), the card, selection grouping, scoring and upgrade targets see a different slug, and
  every alias 5.0.14 declares would need an equivalent we do not have.
- **A mode** (`UnitModeSpec`) keeps the archetype and changes the stance. It is how Siege Mode and the Lurker's
  burrow (both `CAbilMorph` into another unit type in 5.0.14) are already modelled; it has the channel, the random
  extra, the settled stance, stance orders, card entries by direction, and **mode media** (`<slug>-<mode>` atlases,
  falling back to the unit's own atlas when absent, `media.rs`). A mode is our equivalent of the alias set.

Modes are chosen. What they lack is a zone (D-3) and a plane and locomotion of their own (D-5, D-7); `UnitModeSpec`
already declares `mover_type_override` for exactly this ("Air -> Ground for transforming fighters"), which D-5
replaces with a complete locomotion. B-95's directional switch (D-1) is a change of the same mechanism, so it lands
here.

### D-1. Directional switches (B-95)

```rust
/// Which way a mode switch goes (plan `2026-12-08-liberator-defender-viking-landing` D-1): 5.0.14
/// gives each direction its own ability (`SiegeMode` and `Unsiege`, `AssaultMode` and `FighterMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModeDirection {
    /// Into the mode the ability names (its `name`: Siege Mode, Assault Mode, Defender Mode).
    Enter,
    /// Out of it, back to the default stance (its `leave_name`: Tank Mode, Fighter Mode).
    Leave,
}

/// Switch into or out of the mode of the `ToggleMode` ability at `ability_index`.
SwitchMode {
    /// Index of the ability in the unit's archetype.
    ability_index: u8,
    /// Enter or leave.
    direction: ModeDirection,
    /// The point a zoned mode is entered on (D-3), world units; `None` for every other switch.
    target: Option<SimVec2>,
},
```

- `ModeDirection` moves from `client::battle_pipeline::commands` to `sim_types` (the client re-uses it).
- **Admission** (when the order is given, and again when a queued order reaches the front): the switch is admitted
  only if the unit's **settled** stance (`Entity::settled_mode`, which already accounts for a running channel) is
  the default stance for `Enter` and the named mode for `Leave`; `Enter` of a zoned mode needs `target`, every other
  switch refuses one. A refused queued switch is dropped and the next order runs, which is rule 1 of §2.2. A refused
  non-queued switch changes nothing (byte-equal world).
- The channel keeps today's rules: started by `commit_cast`'s `SwitchMode` arm, which now takes the direction from
  the order instead of from `active_mode` (the two agree once admission has passed; a debug assertion states it).
  `apply_mode_transition` keeps its end-of-channel toggle, which the admitted direction makes equal to the order's.
- `UnitOrder::CastAbility` naming a `ToggleMode` ability is refused with a typed reason (`AbilityRejection` or the
  existing cast refusal, **verify** the type; the variant is `UseSwitchMode`). Every caller moves to `SwitchMode`:
  the client's card and admission mirror, `scenario.rs::enter_modes` (`Enter`, skipping zoned modes, which need a
  point; `ScenarioError::NoModeSwitches` is unchanged), and the tests (WP1 greps `CastAbility` and classifies each
  of its 82 uses).
- The automatic `ToggleMode` abilities (`AbilityUsage::automatic`, the Creep Tumor's burrow) are cast by the
  simulation as `Enter`; nothing else changes for them.
- Anchored-commands D-6a (a non-queued switch replaces the unit's orders) and rule `D-B303` (a mode switch clears
  `current_target`) apply to `SwitchMode` exactly as to the `CastAbility` they replace.

### D-2. Mode data: what a mode may now author

`UnitModeSpec` gains, each `#[serde(default)]` (catalog data, not hashed):

| Field | Meaning | Who uses it |
|---|---|---|
| `zone: Option<ModeZoneSpec>` | D-3 | Defender Mode |
| `locomotion: Option<StanceLocomotion>` (replaces `mover_type_override`) | D-5 | Assault Mode |
| `landing: Option<LandingSpec>` | D-6 | Assault Mode |
| `scan_range_override: Option<SimScalar>` | The stance's acquisition scan range (5.0.14 `MinScanRange`) | Assault Mode (6.5, V5) |
| `air_weapon_override` (now supported) | `Some(None)`: no air weapon in the mode; `Some(Some(w))`: `w` replaces it | both |

`sight_radius_override` and a `Some(None)` ground override stay refused: both stances keep sight 10 (L9, V4), and
no stance removes its ground weapon without replacing it.

**Validation** (typed `CatalogError` variants in a new `catalog/modes.rs`, beside today's `UnitModeSpecDef::validate`):

- a zone: the mode is immobile; it is entered by exactly one `ToggleMode` ability whose `cast_range` is positive,
  that is not `automatic`; the mode has a ground weapon override `Some(Some(_))`; `radius`, `leash` positive,
  `reveal_radius` positive when present; a structure's mode has none;
- a `cast_range` above 0 on a `ToggleMode` ability only when its mode has a zone;
- a locomotion: its plane differs from the archetype's; a ground locomotion on an air archetype requires
  `landing`, and `landing` requires a locomotion whose plane is ground; speeds non-negative, turn rates positive,
  `terrain_radius` at most the collision radius; a structure's mode has none (today's rule);
- a mode with a locomotion is not immobile and has no zone (one stance changes the plane or anchors, not both).

### D-3. The zone (B-27)

```rust
/// A circle on the ground a mode is entered on and confined to (5.0.14 Defender Mode: plan
/// `2026-12-08-liberator-defender-viking-landing` D-3). Catalog data, not hashed. Distances are
/// world units between centres.
pub struct ModeZoneSpec {
    /// Radius of the circle around the point (`LiberatorTargetMorphSearchArea`, 5).
    pub radius: SimScalar,
    /// Which units inside it the mode's weapons may target (`SearchFilters`): the effect
    /// engine's `TargetFilter` (planes, structure rule, statuses), read by `passes_filter`.
    pub filter: TargetFilter,
    /// Greatest distance from the unit to the point at which the zone holds
    /// (`LiberatorAGNotOutOfRange`, 9).
    pub leash: SimScalar,
    /// Radius revealed at the point from the entering channel's start to the zone's end
    /// (`RevealRadius 5.5`, `Unfog`); `None` reveals nothing.
    pub reveal_radius: Option<SimScalar>,
}
```

- **The point** is the order's `target`, unclamped (any point on the map). The unit approaches it as a targeted
  point cast does: `cast_approach_goal` and `cast_reach` extend to a `SwitchMode` of a zoned mode (reach
  `cast_range` + the unit's radius), with the ability's `stops_without_deceleration` and `casts_while_moving`
  (both `false` for Defender Mode: `LiberatorAGTarget` sets neither flag, **verify**).
- **State:** `Entity::mode_zone: Option<SimVec2>` (hashed) is set to the point when the entering channel starts
  and cleared when the zone ends (below). It is the only new hashed field of the plan.
- **Targets:** one predicate, `SimWorld::zone_admits(attacker, target) -> bool`: `true` for a unit whose active
  mode has no zone; otherwise the attacker's active mode is the zoned mode (the channel has ended), `mode_zone` is
  set, the target passes `zone.filter` (`passes_filter`, which reads the target's stance plane, D-7) and its centre
  is within `zone.radius` of the point (`within_distance`, the effect engine's `Search` reach, `gather_search`). It
  is read by (a) automatic acquisition's candidate filter, (b) the explicit attack's admission and its per-tick
  continuation (an attack on a unit outside ends as an anchored unit's attack on a unit out of reach does, plan
  `2026-11-24-attack-orders`; **verify** the existing rule's name), and (c) the weapon's launch at the damage point
  (L10: a target that left before the launch is not shot; a launched missile lands).
- **Weapons in the mode:** the mode's `ground_weapon_override` (the AG cannon) and `air_weapon_override: Some(None)`
  (no rockets). `Entity::siege_weapon` generalises to the active mode's two overrides, read by `weapon_against`
  and `stance_weapon_against` (D-2).
- **Reveal:** while `mode_zone` is set and the zone has a `reveal_radius`, `collect_sights` adds a second source
  owned by the unit's player at the point (`VisionSource { pos, sight_radius: reveal, detection_radius: 0 }`; the
  mover type that sets its line of sight is **verify**: `Unfog` reveals fog, and whether a persistent's reveal is
  blocked by cliffs is not in the data; default air, as a watchtower's). The list stays sorted by (id, slot)
  (stop rule S-7 if the vision workspace cannot hold two sources per entity without restructuring).
- **End of the zone:** `mode_zone` is cleared when (i) a `Leave` switch starts its channel (L13), (ii) the unit dies
  or is carried, (iii) the unit is in the zoned mode and is more than `leash` from the point or under a
  displacement (`Entity::displacement`, which Abduct sets; L6). In case (iii) the unit then starts its `Leave`
  channel on the same tick (5.0.14 waits 0.125 s, 2.2 ticks: registered minor deviation, WP0).
- **The 0.25 s search and 0.3125 s mark** (L4) are modelled as a containment test at each read: a unit leaving the
  circle stops being a target up to 0.3125 s (6 ticks) sooner, and one entering becomes one up to 0.25 s (5 ticks)
  sooner, than in 5.0.14. The 4 s delay (L4) ends before the 4.0417 s morph (L7), so the zone is live from the
  mode's start. Both are registered as one minor deviation (WP0).
- **Why not an effect tree.** The faithful shape (a persistent at the point with a periodic search applying a
  per-caster status, and a weapon validator requiring that status from its own caster) needs four new effect-engine
  features: a persistent that lasts until destroyed, a periodic validator, per-caster status stacks, and a weapon
  that requires a status. The containment test gives the same targets up to the six-tick edge above with one
  hashed field and no per-target state.

### D-4. Defender Mode's data (B-27)

`sky_bastion` gains (values from §2.1; times rounded **up** to whole ticks for channels, as the Lurker row's 32.74 →
33 does, and half up for weapon times, as every weapon row does):

- mode `defender_mode`: `cast_ticks: 73` (4.0417 s, L7), `leave_cast_ticks: 28` (1.5417 s, L8), no random extra;
  `orders: (stop: true, hold_position: false, attack: Attack)` (L9); `is_immobile`, `unpushable`;
  `air_weapon_override: Some(None)`; `zone: Some((radius: 5.0, filter: (planes: [Ground], structures: Exclude,
  alliance: Any), leash: 9.0, reveal_radius: Some(5.5)))`;
- `ground_weapon_override`: "Concord Cannon" (name **verify** against the faction's naming in `units.ron`;
  display data), `target_flags` all, range 10 (L10), `firing_arc_deg: 360`, `acquire_arc_deg: 360`,
  turret 40.32°/tick (`FreeRotate` 720°/s), `turret_idle: ResetIfMoving(40.32)` (L9), base 75, no bonus (L11),
  `period_ticks: 29` (1.6 s), `damage_point_ticks: 2` (0.125 s), backswing and random delay the CWeapon defaults
  (9; −1.1161 to 2.2321), `attack_visibility: Visible(reveal_ticks: 54)`, a projectile at 2.24 per tick with one
  guidance phase (L12, in the form of plan `2026-11-28-missile-movers-b52`), `weapon_class:
  "directorate_ship_weapons"`, `upgrade_bonus_per_level: 5.0` (L11), `bonus_upgrade_per_level: 0.0`;
- ability "Defender Mode": `target_kind: ToggleMode`, `cast_range: 5.0` (L2), `effect: SwitchMode(mode_name:
  "defender_mode")`, `leave_name: Some("Fighter Mode")`, `single_caster: false` (L2).

Each line carries its §2.1 citation as a comment, as the existing rows do. Advanced Ballistics stays without
effect (§14, F-1).

### D-5. Stance locomotion (B-46)

```rust
/// How a unit moves in one stance (plan `2026-12-08-liberator-defender-viking-landing` D-5): the
/// plane it occupies and its motion. Speeds are world units per tick, accelerations world units
/// per tick², turn rates degrees per tick in RON. Catalog data, not hashed.
pub struct StanceLocomotion {
    /// The plane and terrain rule (5.0.14 `PlaneArray`, `Mover`).
    pub mover_type: MoverType,
    pub max_speed: SimScalar,
    pub acceleration: SimScalar,
    pub deceleration: SimScalar,
    pub turn_rate_deg_per_tick: f32,
    pub stationary_turn_rate_deg_per_tick: Option<f32>,
    pub turn_before_move: bool,
    /// `InnerRadius` when it differs from the collision radius.
    pub terrain_radius: Option<SimScalar>,
}
```

The same fields become `UnitArchetype::default_locomotion` (D-7), so a stance and an archetype share one type.
`vector_interceptor` gains mode `assault_mode`:

- `cast_ticks: 42` (2.34 s, V1), `leave_cast_ticks: 42` (2.333 s, V2), both random extras 8.9286 (0.5 s, as Siege
  Mode's);
- `orders: (stop: true, hold_position: true, attack: Attack)` (V3);
- `locomotion: Some((mover_type: Ground, max_speed: 0.126, acceleration: 3.136, deceleration: 3.136,
  turn_rate_deg_per_tick: 40.32, stationary_turn_rate_deg_per_tick: Some(55.99), turn_before_move: false
  (**verify** against the other ground walkers' rows), terrain_radius: Some(0.375)))` (V4; deceleration copies
  acceleration, Q0067);
- `landing: Some((search_range: 3.75, glide_from_ticks: 9.518, glide_until_ticks: 30.946))` (V1: `Mover` 0.533 s
  and 0.533 + 1.2 s);
- `scan_range_override: Some(6.5)` (V5);
- `air_weapon_override: Some(None)`; `ground_weapon_override`: "Twin Gatling Cannons" (name **verify**), all
  targets including structures, range 6, `firing_arc_deg: 5.625`, no turret, base 12, `[(Mechanical, 8.0)]`,
  `period_ticks: 18` (1 s), `damage_point_ticks: 3` (0.167 s), `backswing_ticks: 9`, hitscan, `attack_visibility:
  Visible(reveal_ticks: 54)` (**verify** `TwinGatlingCannons`' `Visibility`), `weapon_class:
  "directorate_ship_weapons"`, `upgrade_bonus_per_level: 1.0`, `bonus_upgrade_per_level: 1.0` (V6);
- ability "Assault Mode": `ToggleMode`, `cast_range: 0.0`, `SwitchMode(mode_name: "assault_mode")`, `leave_name:
  Some("Fighter Mode")`.

### D-6. Landing and lift-off (B-46)

- **Site at the start.** When an `Enter` of a mode with a `landing` starts its channel, the site is
  `spawn_place(position, search_range, placement on)` for the stance's body (ground layer, its collision class and
  terrain radius); `None` refuses the switch (typed `ModeRejection::NoLandingSite`; the feed says "Cannot land
  here"; 5.0.14's message and whether it instead lands farther are **verify**). The site rides in `pending_ability`'s
  point, which is hashed already.
- **Glide.** During channel ticks `glide_from_ticks` to `glide_until_ticks` the unit's position moves toward the
  site by `remaining distance ÷ remaining glide ticks` each tick (fixed point, exact at the last tick), still an air
  body; outside that window it stands.
- **Stats end.** The stance's locomotion, plane, collision, weapons and orders apply together (Q0069; V9). If a
  ground body now overlaps the site, the site is searched again from it with the same range; if none is free the
  switch fails: the unit stays in the air in its default stance and the order ends refused (stop rule S-5 if a
  shipped test meets this).
- **Lift-off** (`Leave`): no site; the unit keeps its position; plane and the rest switch at the `Stats` end. The
  walker's collision lasting to 2.333 s instead of ending at the `Collide` section's 1.5 s is part of the minor
  deviation registered in WP0.
- **Layer change.** At either end the transition clears every per-unit movement memory tied to a layer (funnel
  waypoints and route, Horizon's per-unit memory, the contact solver's per-pair state; WP4 lists them from the code)
  so the unit plans afresh in its new plane on the next tick; velocity is already zero from the channel's start.
- **Transport.** A landed Viking analogue is a ground unit of supply 2 and boards a transport as any ground unit
  (2 slots, `CargoSize 2`, V4). It keeps its stance aboard and when set down. After the transport build lands, the
  slot count may come from its `TransportSpec`'s per-passenger size (**verify** then; the value stays 2).
- **Scenario spawns in a mode** (`world/snapshot.rs`'s mode spawn) apply a landing's site search at the spawn
  point; no shipped scenario spawns a Viking analogue landed.

### D-7. One stance view for plane and motion (pure refactor)

- `UnitArchetype`'s eight motion fields move into `default_locomotion: StanceLocomotion` (private to the catalog
  module), readable through `UnitArchetype::default_locomotion()` and `UnitArchetype::locomotion_in(stance:
  Option<&UnitModeSpec>) -> &StanceLocomotion`.
- `Entity::locomotion(&self, arch) -> &StanceLocomotion` is the **unit-level** reader: the active mode's
  locomotion when it authors one, else the archetype's. A unit with no active mode returns at once (one `Option`
  test), so units without modes pay nothing measurable.
- Moving the fields makes every one of the ~275 readers a compile error. Each is rewritten to one of the two, by one
  rule: **anything that concerns a live unit reads `Entity::locomotion`** (combat planes, acquisition, splash
  planes, movement layers and bodies, pathing, terrain radius, creep, transport, vision height, effects' `is_air`,
  the snapshot); **only what concerns an archetype in the abstract reads `default_locomotion`** (catalog
  validation, production exits for a unit being created, which is always in its default stance, client catalog
  cards, test finders). WP3's evidence lists every `default_locomotion()` call outside `catalog/` with its reason.
- `effective_max_speed(archetype, owner)` and the other upgrade readers take the stance's locomotion.
- The client reads a shown unit's plane through `locomotion_in(snapshot stance)`.
- **Bar:** WP3 changes no data, so every golden, pinned checksum, matrix battle, clash, harness digest and bench
  figure is byte-identical (S-2). This is what makes the refactor reviewable: correctness of the rewrite is proven
  by identity before any mode uses it; WP4's behavioural census (P-27) then proves the unit-level readers see the
  stance.

---

## 5. What is published

- `RenderSnapshot`: each shown unit's `mode_zone` as `Option<[f32; 2]>` (presentation; any player who is shown the
  unit sees its circle, **verify** against 5.0.14, whose circle actor is drawn for every player in play), and the
  landing glide is visible through the position. The stance plane is derived by the client from the existing stance
  fields (D-7).
- `PlayerView`: nothing new; the card's admission mirror reads the session's world.
- `published_actions.rs`: the new abilities publish as today's mode toggles; Defender Mode publishes as a point
  action (**verify** the shape it needs).

---

## 6. Determinism and checksum

- **Integer state only.** `mode_zone` is a `SimVec2`; the glide and site search are fixed point; the site search is
  the deterministic ring order of `spawn_place`; the random extras use the existing draw (`mode_channel_ticks`), one
  draw per Viking channel, none for the Liberator's (no random extra authored).
- **Schema: the next free after the transport build** (provisionally 81; 79 is autocast's on `main`, 80 the
  transport plan's), taken in WP1:
  - `Entity::mode_zone` (tag 0 for `None`, 1 then the point) after `pending_ability` in the entity's field list
    (`checksum/encoding.rs`);
  - `UnitOrder` tag the next free (provisionally 30), `SwitchMode`: `ability_index`, the direction (0 `Enter`, 1
    `Leave`), and the optional point. The order enters queues, so the encoding matters for every queued switch.
  - The doc comment of `CHECKSUM_SCHEMA_VERSION` gains this schema's paragraph.
- **Order independence:** the zone test reads only the attacker, the target and `mode_zone`; the glide and the site
  are per unit; the movement order rotation probe gives identical checksums for offsets 0, 1 and 7 on the test
  worlds of §7.
- **Goldens.** WP1 changes bytes, not traces: before re-recording, the **trace-identity probe** (scratch only,
  never committed) encodes without `mode_zone` and with `CastAbility` for the switches at schema 79 and must
  reproduce every golden checkpoint and pinned checksum byte for byte (S-1). Then `golden_replay.ron`,
  `golden_replay_orders.ron`, the sandbox constant (`sim_fixtures`) and every pinned checksum the gate reports are
  re-recorded for the schema only, on native debug and release and `wasm32-wasip1` debug and release. WP2 and WP4
  add data only to two archetypes no shipped world orders; `ability_cooldowns` is a fixed array, so their goldens
  pass **unchanged** (S-3). WP3 is byte-identical by construction (S-2).
- **Throughput:** the zone test runs per candidate only for attackers in a zoned mode; `Entity::locomotion` is one
  `Option` test for a unit without a mode. WP3 and WP4 report every row of the release benchmark (callgrind
  instructions per tick); a row more than 1 % above base in WP3 is a stop (S-6), and every row stays at or above 25
  ticks per second.
- **wasm / dependencies:** none new.

---

## 7. Acceptance: principled properties (fixed before implementation)

Worlds are built from the shipped catalog unless stated. P-1 to P-8 use scratch archetypes cloned from shipped rows
with a mode granted (the `grant` pattern of `spellcaster_pipeline_tests.rs`), so no rule names a unit; P-9 onward
use the shipped rows where the property is about their data, and scratch archetypes otherwise. "Liberator
analogue" and "Viking analogue" are the shipped `sky_bastion` and `vector_interceptor`.

**Directional switches (WP1).**

| # | Property | Test |
|---|---|---|
| P-1 | Two queued `Enter`s: the first channels and enters; the second is refused when it reaches the front, and the order queued behind it runs on that tick; the unit ends in the mode (B-95) | `mode_switch_direction_tests::a_second_queued_enter_is_refused` |
| P-2 | Queued `Enter` then `Leave`: in, then out, two channels, each of its authored length | `…::enter_then_leave_runs_both` |
| P-3 | A non-queued `Enter` on a unit settled in the mode, and a `Leave` on one settled in the default stance, are refused with the world byte-equal (checksum-equal) | `…::a_satisfied_switch_changes_nothing` |
| P-4 | An `Enter` given during a running `Leave` channel waits for the channel and then enters (settled stance at the time it runs) | `…::enter_during_leave_waits_and_enters` |
| P-5 | `CastAbility` naming a `ToggleMode` ability is refused with `UseSwitchMode`; every other `CastAbility` is unchanged (the existing cast tests pass) | `…::cast_ability_refuses_mode_toggles` |
| P-6 | `EnterModes` gives `SwitchMode { Enter }`; `showcase_effects` is trace-identical to base (positions, stances, targets, every tick) | `…::enter_modes_is_directional`; WP1 evidence |
| P-7 | Checksum: `SwitchMode` digests differ by direction and by point; worlds differing only in `mode_zone` differ; the schema constant is the new one | `checksum/encoding.rs` unit tests |
| P-8 (measured) | Trace identity: the probe of §6 reproduces every schema-79 golden checkpoint and pinned checksum; the matrix at its seeds of record gives the same winner, survivors and end tick in every battle; harness development seeds 1 to 1,000 give the same family digests | WP1 evidence |

**Defender Mode (WP2).**

| # | Property | Test |
|---|---|---|
| P-9 | Approach: ordered at a point *d* away, a Liberator analogue flies until the point is within 5.75 (5 + its radius 0.75) and starts its channel there; at *d* ≤ 5.75 it starts at once. `mode_zone` equals the ordered point exactly from the channel's start | `defender_zone_tests::flies_into_reach_then_channels` |
| P-10 | Channel: immobile from the channel's start; the stance (no rockets, the cannon, Stop and Attack only) applies after exactly 73 updates; `Fighter Mode` takes 28; neither draws from the world's generator (the generator's position is unchanged) | `…::channel_lengths_follow_the_morphs` |
| P-11 | Reach covers the zone: for a cast from the farthest legal point (5.75 from the point, eight directions), a ground target of the smallest and of the largest shipped radius at each of eight points on the circle's edge is within the cannon's reach | `…::the_cannon_reaches_the_whole_circle` |
| P-12 | Targets: an enemy ground non-structure unit with its centre inside the circle is acquired and shot (75 per hit, one hit per 29 ticks); one 0.01 outside the circle but within 10 of the Liberator is never acquired and an explicit attack on it is not carried out; an enemy structure inside, an air unit over the circle, a cloaked unit without detection, and an ally are never shot | `…::only_ground_units_inside_are_targets` |
| P-13 | Launch check: a target that leaves the circle before the damage point is not shot (no missile); a missile launched before it leaves lands | `…::the_circle_is_checked_at_launch` |
| P-14 | Vision: from the channel's start the owner sees cells within 5.5 of the point that its units' sight does not reach; the reveal ends with the zone | `…::the_point_is_revealed_while_the_zone_holds` |
| P-15 | Leaving: `Fighter Mode` clears `mode_zone` at its channel's start; no missile is launched after; after 28 updates the unit moves and shoots air with its rockets again | `…::fighter_mode_ends_the_zone` |
| P-16 | Leash: Abduct on a defending Liberator analogue clears `mode_zone` on the tick its displacement starts and starts its `Leave` channel; a scratch unit moved 9.01 from the point does likewise; at exactly 9 it holds | `…::abduct_and_the_leash_end_the_zone` |
| P-17 | Queue: Move, then `Defender Mode`, then a second `Defender Mode` (Shift): it moves, defends, and the second is refused (B-95 on the new mode) | `…::a_queued_defence_after_a_move` |
| P-18 | Group: three selected Liberator analogues given Defender Mode on one point each approach and defend it (no single caster) | `…::every_selected_liberator_defends` |
| P-19 | Shipped data equals §2.1 with its citations (the mode, the cannon, the ability) | `catalog_reference_values_tests::defender_mode_follows_starcraft` |
| P-20 | Runtime data (charter §3.3, C6): an edited `units.ron` with zone radius 3 loads in the same binary, and a unit 4 from the point is then not shot | `runtime_catalog_tests::an_edited_zone_radius_changes_targets` |
| P-21 | Validation: each rule of D-2 refuses its broken row with its typed error | `catalog/modes.rs` unit tests |

**Stance view (WP3).**

| # | Property | Test |
|---|---|---|
| P-22 (measured) | Byte identity: every golden checkpoint, pinned checksum, matrix battle (outcome and digest), clash, harness family digest (development seeds 1 to 1,000), showcase trace and the client's snapshot tests equal base; bench rows within 1 % | WP3 evidence |
| P-23 | `Entity::locomotion` returns the archetype's for every unit with no active mode, and the mode's for a scratch unit in a mode with a locomotion | `sim_core` unit tests in `entity.rs` |

**Assault Mode (WP4).**

| # | Property | Test |
|---|---|---|
| P-24 | Land on free ground: the site is the unit's position; after 42 + the drawn extra (0 to 9) updates the unit is a ground unit there | `landing_tests::lands_where_it_stands` |
| P-25 | Land beside an obstacle: over a cliff face, unpathable cells, or a ground unit, the site is the first free point of the ring search within 3.75; the unit glides to it only during channel ticks 10 to 31 and reaches it exactly; over ground with no free point within 3.75 the switch is refused, the world byte-equal | `…::glides_to_the_nearest_site`, `…::refuses_without_a_site` |
| P-26 | During either channel the unit keeps its old plane: an air-only weapon can shoot a landing Viking analogue until the stance applies, a ground-only weapon cannot (V9) | `…::the_plane_changes_at_the_stats_end` |
| P-27 | Behavioural census of the stance view: a landed Viking analogue is a ground unit to every reader — acquired and hit by a ground-only weapon and not by an air-only one; in a ground splash's plane and not an air splash's; walks on the ground layer at 0.126 per tick, blocked by cliffs and bodies of the ground class, with terrain radius 0.375; boards a transport (2 slots) and keeps its stance when set down; counted as ground by effect filters (`is_air` false); seen and seeing at ground height; published by the snapshot with its stance | `landing_tests::the_landed_stance_is_ground_everywhere` (one assertion per reader family) |
| P-28 | Landed weapons: the Gatling shoots ground units and structures (12, +8 Mechanical, every 18 ticks, range 6), never air units; acquisition scans 6.5; ship weapon upgrades add 1 and 1 Mechanical per level | `…::the_walker_has_the_gatling` |
| P-29 | Lift-off: after 42 + extra updates the unit is air at the same position with its torpedoes; queued `Assault Mode` twice is refused the second time | `…::lifts_where_it_stands` |
| P-30 | Shipped data equals §2.1 with citations | `catalog_reference_values_tests::assault_mode_follows_starcraft` |
| P-31 | Runtime data: an edited row with landed speed 0.2 walks at 0.2 in the same binary | `runtime_catalog_tests::an_edited_landed_speed_changes_the_walk` |
| P-32 | Determinism: movement order rotations 0, 1 and 7 give identical checksums on the worlds of P-9 to P-18 and P-24 to P-29 | each test |
| P-33 (measured) | Shipped worlds after WP2 and WP4: goldens pass unchanged; the matrix's three Viking analogue battles give the same winner, survivors and end tick | WP2, WP4 evidence |

**Client (WP5)**, in `card.rs`, `actions.rs` and `battle_pipeline` unit tests:

| # | Property |
|---|---|
| C-1 | A Viking analogue in the air shows "Assault Mode" (row 2, column 1); landed, "Fighter Mode" (row 2, column 0) with Move, Stop, Hold Position, Patrol and Attack; a mixed selection shows both by settled stance (today's rule) |
| C-2 | A Liberator analogue shows "Defender Mode" (row 2, column 0) as a targeted entry: it enters point targeting with a ring of radius 5 at the cursor; a click sends `SwitchMode { Enter, Some(point) }` to every selected Liberator analogue; defending, it shows "Fighter Mode" (row 2, column 1), Stop and Attack, and no Move or Hold Position |
| C-3 | Every switch the card sends carries its direction; Shift queues it; the card offers no entry the settled stance already satisfies (today's rule) |
| C-4 | The zone's ring is drawn at `mode_zone` for every shown unit that has one, and removed when it is cleared |
| C-5 | A landed Viking analogue is drawn at ground height, a landing or lifting one at the height its transition reaches (stance looks; D-8 of the effect-visualization plan's mode presentation) |
| C-6 | Every new refusal (`UseSwitchMode`, `NoLandingSite`, a zoned `Enter` without a point) has a feed sentence (the existing exhaustive status test) |
| C-7 | Deriving the card stays allocation-free once warm with the new entries (`sync_steady_state_tests` subject; the card's warm-derive test) |

---

## 8. Worlds that move (predicted)

- **Traces: none.** No shipped scenario, matrix battle, golden script, harness family or bench scenario orders a
  switch of either unit; `EnterModes` reaches only units with modes today; WP3 is byte-identical.
- **Bytes:** WP1 only (the schema: the order tag and `mode_zone`), re-recorded after the probe.
- **Battles:** no winner, survivor or end tick changes (P-8, P-33). No new matrix battle is added: the matrix spawns
  a mode without a point (`mode: Some(..)`), and a zoned spawn needs a harness field (F-6).
- **Client views:** a snapshot with a defending Liberator analogue gains `mode_zone`; no pinned snapshot holds one.
- **No fitting.** Every value is 5.0.14 data or a conversion of it; every bar is a property or byte identity.

---

## 9. Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| S-1 | The WP1 probe differs from any schema-79 golden checkpoint or pinned checksum, or any matrix battle, harness family or the `showcase_effects` trace differs | Stop; report the first difference with its trace |
| S-2 | WP3 changes any byte of a golden, pinned checksum, matrix digest, clash, harness digest, showcase or snapshot test | Stop; the refactor has changed a reader's meaning; report the reader |
| S-3 | A golden or pinned checksum moves in WP2 or WP4 | Stop; the plan predicts none |
| S-4 | A defending unit shoots a unit outside its circle, a structure, or an air unit, or fails to shoot an in-circle ground enemy in reach | Stop |
| S-5 | A landing puts a ground body on unpathable terrain or overlapping another ground body, or a shipped test meets the Stats-end refusal of D-6 | Stop; amend D-6 |
| S-6 | Any release benchmark row more than 1 % above base instructions per tick in WP3, or any row below 25 ticks per second in any WP | Stop; report the row |
| S-7 | The vision workspace cannot hold a second source per unit without restructuring its incremental recount | Stop; amend D-3 (the reveal may become its own source list) |
| S-8 | Any cross-tick state beyond `mode_zone` is needed (for example the 0.125 s re-morph delay or the search's sampling) | Stop; amend; the schema stays the one WP1 took if not yet merged |
| S-9 | Any production code names a unit, a mode or an ability identity to decide these rules (C5) | Stop; the rule must read `UnitModeSpec` |
| S-10 | A determinism difference between the four builds or between movement order rotations | Stop |

---

## 10. Client consequences

- **Card (WP5):** C-1 to C-3, C-6, C-7. The Defender Mode entry reuses the targeted-cast cursor mode
  (`CommandMode`) with a ring preview drawn like the warp-in power field's ring (the client's existing ring
  rendering, **verify** the module). The ring at the cursor shows the zone; the cast reach is not drawn (5.0.14 shows
  none, **verify**).
- **Zone ring (WP5):** C-4, from `RenderSnapshot`; a ground decal, not a light.
- **Stance presentation (WP5):** C-5. Both new modes have no mode atlas, so the client shows the unit's own atlas
  with the stance looks, the existing fallback for a mode without media (`media.rs` module doc). Under Q0182's
  clarification this is acceptable as an interim only while real mode media is planned: §13 asks the owner. Mode
  atlases would follow `asset_baker::mode_media::required_mode_slices`: Idle, Walk (the landed mode is mobile),
  Attack and the two morphs for `assault_mode`; Idle, Attack and the two morphs for `defender_mode` (9 clips), with
  entries in `media_style.ron` and `flipbook_coverage.ron`.
- **Skirmish:** both units are buildable by the Directorate, which is playable; nothing in the skirmish harness
  issues the switches, so `skirmish_match_tests` is unaffected.

---

## 11. Work packages (commit order)

Base: `main` after the transport build (`2026-12-07-transport-unload-cadence`) has merged, so the schema and tag
are the next free. WP1 and WP3 touch `entity.rs`, `world/abilities.rs`, `catalog.rs` and the movement module;
the orchestrator checks that no other package edits them meanwhile (Horizon trials touch `movement/`; WP3 must not
run beside one). Each implementation package hands back after `cargo gate quick` and the tests it changed; a
verifier runs `cargo gate package` on the final tree (Q0061). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`.

### WP0: records and base (XS; docs and scratch)

- `DESIGN.md` §4: B-27, B-46 and B-95 point to this plan. Register, numbers provisional (the next free after
  B-310, verified at the time):
  - **B-311** (open): "Advanced Ballistics has no effect: 5.0.14 adds 3 to Defender Mode's cast range and to the
    Liberator's AG weapon range (`balancemulti` UpgradeData:142–150); B-87 removed the wrong anti-air range."
  - **B-312** (minor deviation, kept): "The Viking analogue's transformations apply plane, collision, weapons and
    orders together at the `Stats` end; 5.0.14's `FighterMode` releases ground collision at its `Collide` section
    (1.5 s of 2.333 s), and `AssaultMode` has no `Collide` section (`liberty` AbilData:1410–1453). The glide
    follows the `Mover` section; `WaitUntilStopped 0` is not modelled (the unit halts as the channel starts)."
  - **B-313** (minor deviation, kept): "The Liberator analogue's zone is a containment test at each read; 5.0.14
    searches every 0.25 s and marks for 0.3125 s (`void` EffectData:3028–3053, BehaviorData:1025–1031), so a unit
    is a target up to 6 ticks longer after leaving and up to 5 ticks later after entering. A broken zone starts the
    morph back at once; 5.0.14 waits 0.125 s (`void` EffectData:3088–3093). `LiberatorAGTarget`'s `Arc 0` (face
    the point before casting) is not modelled (≤ 3 ticks at 84°/tick)."
  - **B-314** (open): "Abduct on a Viking analogue does not order its mode switch: 5.0.14 orders `FighterMode` or
    `AssaultMode` on an abducted Viking by where it lands (`swarm` EffectData:1659–1688, :1786–1815)."
- Base records in `~/scratch/libviking/`: matrix results at the seeds of record, harness family digests for seeds
  1 to 1,000, the `showcase_effects` trace, and release benchmark rows (P-8, P-22, P-33). Confirm §3's "shipped
  use" (no world orders either switch; `EnterModes`' player 0).

### WP1: directional switches and the schema (M; `sim_types`, `sim_core`, `client` callers; B-95)

D-1, §6. `ModeDirection` in `sim_types`; `UnitOrder::SwitchMode` and its admission; `CastAbility` refusal; the
`enter_modes`, client and test migrations; `Entity::mode_zone` declared, encoded, always `None`; the schema. Before
re-recording: the probe and P-8 against WP0. Tests P-1 to P-8. Gate catalog: a path rule "mode switches" in
`crates/gate/suites.ron` (paths `crates/sim_core/src/world/abilities.rs`, the new `catalog/modes.rs`,
`world/mode_zone.rs`, `world/landing.rs`; targets `sim_core/mode_switch_direction_tests`,
`sim_core/defender_zone_tests`, `sim_core/landing_tests`, `sim_core/anchored_commands` tests that exist, **verify**
names, `client/lib`).

### WP2: Defender Mode (M; `sim_types`, `sim_core`, data; B-27)

D-2 (zone, weapon overrides, validation), D-3, D-4, §5's `mode_zone` in the snapshot. Two commits: (1) the
mechanism with scratch archetypes (P-9 to P-18, P-21), latent; (2) the data row (P-19, P-20, P-33). The client's
status arm for the new refusals so the workspace builds.

### WP3: stance view (L; `sim_core`, `client`; no behaviour)

D-7. One commit, mechanical: the fields move; every reader is rewritten by D-7's rule; P-22, P-23. Evidence lists
each `default_locomotion()` call outside `catalog/` and the bench rows. Must not run beside a movement trial.

### WP4: Assault Mode (M; `sim_types`, `sim_core`, data; B-46)

D-2 (locomotion, landing, scan range), D-5, D-6. Two commits: (1) mechanism with scratch archetypes (P-24 to P-27,
P-29 with a scratch flyer, P-32); (2) the data row (P-28, P-30, P-31, P-33).

### WP5: the card and presentation (M; `client`)

§10, C-1 to C-7. No simulation file changes.

### WP6: bookkeeping (XS; docs)

- `DESIGN.md`: B-27, B-46, B-95 **fixed** (commits, evidence); the "Abilities and spells" subsystem row gains one
  clause (modes may carry a zone and a locomotion; switches are directional); B-311 to B-314 as registered.
- Pointers: plan `2026-11-09-client-mode-commands` D-5 and plan `2026-11-23-anchored-commands` §8 (B-95) → this
  plan; plan `2026-11-05-sc2-deviation-fixes` WP18's rows for B-27, B-46, B-95 → this plan.
- This plan's `## As built`; `docs/plans/README.md` row → `Done`.
- Evidence `docs/evidence/2026-12-08-liberator-defender-viking-landing.md`: the probe, P-8, P-22 and P-33
  comparisons, the WP3 reader list, the bench rows.

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/commands.rs` (`UnitOrder::SwitchMode`, `ModeDirection`, `UnitModeSpec` fields, `ModeZoneSpec`, `StanceLocomotion`, `LandingSpec`), `lib.rs` | 1, 2, 4 | D-1, D-2, D-3, D-5 |
| `crates/sim_core/src/world/abilities.rs`, `world/commands.rs`, `entity.rs` (`mode_zone`, `locomotion`, transitions), `scenario.rs` | 1, 2, 4 | D-1, D-3, D-6 |
| `crates/sim_core/src/catalog/modes.rs` (new), `catalog/validation.rs`, `catalog.rs` | 2, 3, 4 | D-2, D-7 |
| `crates/sim_core/src/world/mode_zone.rs` (new), `target_acquisition.rs`, `combat_resolution.rs`, `world/casts.rs`, `world/vision.rs` | 2 | D-3 |
| `crates/sim_core/src/world/landing.rs` (new), `world/spawns.rs` (reuse only), `movement/` (layer memory reset), `world/snapshot.rs` | 4 | D-6 |
| Every reader of the eight motion fields in `sim_core` and `client` | 3 | D-7 |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs`, golden fixtures, pinned checksums | 1 | §6 |
| `assets/catalog/units.ron` (`sky_bastion`, `vector_interceptor`) | 2, 4 | D-4, D-5 |
| `crates/sim_core/tests/mode_switch_direction_tests.rs`, `defender_zone_tests.rs`, `landing_tests.rs` (new); `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`; tests migrated off `CastAbility` for switches | 1, 2, 4 | §7 |
| `crates/gate/suites.ron` | 1 | path rule |
| `crates/client/src/battle_pipeline/commands.rs`, `battle_pipeline/status.rs` | 1, 2, 4 | D-1 callers, feed arms |
| `crates/client/src/battle_hud/card.rs`, `actions.rs`, `panels.rs`, the ring and stance presentation modules | 5 | §10 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | 0, 6 | records |

---

## 13. Owner question (draft; filed by the orchestrator, not by this plan)

**Draft Q: Generate Veo media for the landed Viking analogue and the Liberator analogue's Defender Mode?**

- **Asked:** (when filed)
- **Blocking:** no
- **Default until answered:** (a). Both stances show the unit's existing clips with the stance looks (the client's
  fallback for a mode without media), recorded as an interim presentation under Q0182's clarification.

Question. After this plan, the Viking analogue can land and walk, and the Liberator analogue can hover in Defender
Mode. Neither stance has its own clips, so a landed Viking analogue is drawn with its flying fighter's clips at
ground height, and a defending Liberator with its flying clips. Real mode media would be 9 clips (landed Viking:
idle, walk, attack, land, lift; Defender Liberator: idle, attack, enter, leave), about $3.60 at the list price of
`veo-3.1-fast-generate-001` ($0.40 a clip, `assets/media/veo_budget.ron`) before retries, within the $230 cap.

- **(a)** No spend now; keep the interim presentation and generate the clips with the next Directorate media batch.
- **(b)** Generate the 9 clips now in their own small batch (prompts in `media_style.ron`, reviewed as the siege
  and burrow clips were).
- **(c)** Generate only the landed Viking's (5 clips): a walking fighter clip on the ground is the more visible
  mismatch.

Recommendation: (b): the cost is small, the mismatch of a walking air fighter is visible in every skirmish that lands
Vikings, and the media pipeline for modes already exists. Nothing else in the plan depends on the answer.

Not owner questions: every value follows 5.0.14 data (§2) or is a recorded minor deviation (B-312, B-313); the
remaining **verify** items are research in WP0 and the WPs.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-1 | Advanced Ballistics (+3 to Defender Mode's cast range and AG weapon range) | Needs two new upgrade effects (an ability's cast range, a mode weapon's range by slug); today's `ModifyUnitStat` would also lengthen the rockets (B-87's cause) | B-311, its own short note; **done** by plan [`2026-12-10-weapon-and-ability-range-upgrades`](2026-12-10-weapon-and-ability-range-upgrades.md) WP2 (B-330; `ModifyAbilityRange` and `ModifyWeapon`, branch `range-build`) |
| F-2 | Smart Servos (shorter Viking transformation sections) | B-68's row; needs an upgrade effect on a mode's channel ticks | B-68 |
| F-3 | Abduct's Viking-specific mode orders | A Viking branch in the Abduct tree; edge case | B-314 |
| F-4 | Separate timings for the `Collide` and `Facing` sections, `WaitUntilStopped 0`, the zone's sampling, the 0.125 s re-morph delay | Each needs per-unit timers for a few ticks of difference | B-312, B-313 (minor deviations kept) |
| F-5 | B-96 (an order queued behind an anchoring switch) and B-97 (the Lurker's burrow cannot be cancelled) | Different causes; B-96 is still unsourced research. Defender Mode inherits today's anchored behaviour | Their rows (deviation-fixes WP18) |
| F-6 | A matrix battle with a defending Liberator or a landed Viking | The matrix's squad spawn has no zone point; the properties of §7 cover the mechanics | A matrix harness note that adds `zone: Some((x, y))` to a squad |
| F-7 | Folding the legacy `SiegeModeToggle` and `CloakToggle` effects into `SwitchMode` | No shipped row uses them | A cleanup note |
| F-8 | An autocast source for mode switches | No 5.0.14 autocast on these abilities (§2.2 rule 10); the autocast plan's F-4 keeps `AutocastSource::Mode` for burrow | Plan `2026-12-07-autocast-toggle` F-4 |
| D-r1 | Modes, not morphs into second archetypes | D-0 | — |
| D-r2 | The zone is a containment test, not an effect tree | D-3 | — |
| D-r3 | `CastAbility` on a `ToggleMode` ability is refused rather than kept as a toggle | Keeping it would keep B-95 reachable by any caller | — |

---

## 15. Risks

- **The WP3 rewrite.** About 275 readers are reclassified by one rule; a reader wrongly left on
  `default_locomotion` would treat a landed Viking as air. Byte identity (S-2) cannot catch that, because no shipped
  world has a mode with a locomotion; P-27's behavioural census can, one assertion per reader family, and WP3's
  evidence lists every archetype-level call for review.
- **Layer change in movement.** A body that changes layer between ticks is new to the movement code (Horizon,
  Solver, contact pairs, the spatial index). D-6 clears the unit's layer-bound memory at the switch; P-25 to P-27
  exercise it under the default pipeline, and WP4 also runs them under `Solver` and `Legacy` (**verify** which
  pipelines the test harness switches).
- **Vision.** A second sight source per unit may not fit the incremental recount (S-7).
- **Order of merges.** WP1 depends on the transport build's schema and tag; if the order of merges changes, WP1
  renumbers at build time and re-records once more, for the schema only.
- **Interim media.** Until §13 is answered, the two stances are drawn with the units' own clips; this is recorded,
  not hidden (Q0182).

---

## 16. Material (scratch, not committed)

- `~/scratch/combat_wp3_data/<layer>/`: the 5.0.14 layers read for §2.
- `~/scratch/libviking/` (WP0 onward): base records, the probe's build and its comparisons, the bench rows.

---

## As built (branch `liberator-build`)

Built from `main` `efcb0728`. Evidence: [`docs/evidence/2026-12-08-liberator-defender-viking-landing.md`](../evidence/2026-12-08-liberator-defender-viking-landing.md).

- **Numbers.** Checksum schema **83** and `UnitOrder::SwitchMode` tag **31**: built as 81 and 30, renumbered at the
  merge with `main` (`ade1e013`) after the transport plan Amendment 1 took 81 and tag 30 (`LoadAll`) and the autocast
  plan Amendment 1 took 82; a trace-identity probe at 82 reproduced `main`'s goldens and pins, then they were
  re-recorded at 83 (evidence §6.1). Register rows **B-330 to B-333** stand for the plan's B-311 to B-314 (B-311 to
  B-327 were taken on `main`, and B-328 and B-329 by Horizon Amendment 32).
- **WP0, WP1, WP2** as written, with these decisions recorded (Q0002):
  - The refusal of `CastAbility` (D-1) applies to a `SwitchMode` effect; the legacy `SiegeModeToggle` and
    `CloakToggle` effects, which no shipped row uses, stay casts (F-7). `execute_ability` refuses a mode switch too,
    and `SimWorld::switch_mode` is its directional counterpart; `would_admit_switch` and `switch_order_admission`
    are the read-only admissions the client shares.
  - A queued switch is judged when it reaches the front, after any running channel; a switch joining a non-empty
    queue is judged then, not when given. A non-queued switch given during a channel replaces the orders and runs
    when the channel ends (P-4).
  - Refusals are typed `ModeRejection` (`UseSwitchMode`, `NotAModeSwitch`, `StanceRefuses`, `PointRequired`,
    `PointNotTaken`) wrapped by `GameCommandError::ModeSwitch`, reported as the command's outcome when no
    recipient takes it. Catalog refusals use the existing typed `SimCoreError::CatalogInvalidValue` with the field.
  - The zone's launch check ends a swing bound to a target outside the circle before the weapon cycles of each tick
    (a launched missile lands); the reveal is the unit's second vision source, keyed by `(id, slot)` (S-7 did not
    fire).
  - Stance weapons: `StanceWeapons` (replacement ground weapon, air override) and
    `UnitArchetype::weapon_in_stance`; `weapon_against` is unchanged for units without an air override.
- **WP3** (`eaf4159a`) as written: `StanceLocomotion` (`sim_types/src/locomotion.rs`) holds the eight motion fields
  (`turn_before_move` with a serde default); `UnitArchetype::default_locomotion` stays a public field next to the
  accessors `default_locomotion()` and `locomotion_in(stance)`, because the catalog's RON flattens it and the
  scratch archetypes of tests build it literally. 82 readers outside test code (`sim_core`, `sim_fixtures`, `client`, `client_diagnostics`) were classified (63 stance readers moved to
  `Entity::locomotion(arch)`, 17 kept `default_locomotion()` as archetype-in-the-abstract readers, 2 read both); the
  list is in the evidence (§4). Signatures that judged a plane by archetype now take the plane or the entity:
  `is_threat_to(…, chooser_plane)`, `threatens(candidate_arch, candidate, (chooser_arch, chooser))`,
  `area_raw_damage(…, (other_arch, other_plane), …)`, the snapshot's `Placed::new`. P-23 is
  `entity::locomotion_tests::a_unit_moves_as_its_stance`. Goldens, pins and the sandbox constant reproduce unchanged.
- **WP4** in two commits as planned: the mechanism with a scratch lander (`4280b447`) and the data row
  (`4c35df69`). Decisions:
  - `UnitModeSpec` loses `mover_type_override`; the catalog's `UnitModeSpecDef` keeps it only to refuse it, so an
    old row fails loudly. A mode's `locomotion` is a whole `StanceLocomotion`, validated as a unit's
    (`catalog/modes.rs`, `validate_mode_locomotion`); a structure's mode may carry none.
  - The site search reuses the placement rings of `world/spawns.rs` (`RING_STEP`, `RING_DIRECTIONS`,
    `discs_overlap`, made `pub(crate)`). The glide runs in upkeep before the channel countdown
    (`SimWorld::step_landings`), over whole channel ticks 10 to 31 (9.518 and 30.946 rounded half up), counted from
    the end of the random extra; on the tick the stance applies the site is searched again from itself, and with no
    site the channel is cancelled and the unit stays in the air.
  - The site rides in the hashed `pending_ability` point, so no new hashed field: the schema change is WP1's only.
  - Entering or leaving a stance with its own locomotion clears the unit's layer-bound movement memory
    (`Entity::forget_layer_memory`: the movement record restarts, funnel waypoints and velocity clear).
  - `Entity::scan_range(arch)` reads `scan_range_override`; acquisition and the locomotion's scan read it.
  - The scenario's mode spawn (D-6) issues the ordinary `SwitchMode` order, so the admission's site search applies;
    no direct spawn in a mode exists.
  - C-5 is built in `world/snapshot.rs` (WP4's file): the record's altitude is the air altitude times a share that
    moves from the old plane to the new across the landing's glide window (the whole channel for a switch without a
    landing); the switch's random extra reads as a hold. Presentation only.
  - P-27 covers movement, a ground-only weapon hitting the landed unit and an air-only weapon not, and the drawn
    height; transport boarding, vision height and effect filters read `Entity::locomotion` through WP3's readers and
    are covered by WP3's census (P-22) rather than one assertion each (scoping, recorded here).
- **WP5**: Defender parts as above; C-1 is `card::tests::a_landing_mode_shows_assault_in_the_air_and_fighter_on_the_ground`
  (no production change: the card reads data); C-5 as in WP4; C-7 is the existing warm-card test, which covers mode
  entries generically. The Gatling uses the interim tracer (Q0196 (a)); no mode media were installed.
- **Measured runs:** S-2 and P-33 hold (matrix and harness byte-identical to the base; evidence §6). S-6 does
  not fire: callgrind per row puts WP3's largest rise at +0.189 % (evidence §6.2).
