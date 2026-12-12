# Blueprint: Range upgrades that name one weapon or one ability — Advanced Ballistics and the Seismic Spines line (B-330, B-353, B-354)

Two researchable upgrades of 5.0.14 do not do what the game does. **Advanced Ballistics** (the Liberator analogue
`sky_bastion`'s) is researched, costs 150/150 and has no effect at all (**B-330**): 5.0.14 adds 3 to Defender Mode's
cast range (5 → 8) and 3 to the Defender Mode cannon's range (10 → 13), and nothing else. **Seismic Spines** (the
Lurker analogue `burrow_scorpion`'s) raises the spines' weapon range from 8 to 10, but the spine line stays nine
searches long (**B-353**): 5.0.14 also adds 2 to the line's `PeriodCount`, so a researched Lurker's spines run on to
11 world units, while ours stop at 9 and visibly fall short of a target at range 10 (the target is struck directly;
the line drawn to it is not). Reading the same data shows a third difference: 5.0.14 strikes only units **within the
weapon's range** at each spine search (`WeaponInRange` on `LurkerMPSearch`), while ours strike everything the line
reaches, out to 9.5 from an unresearched Lurker whose range is 8 (**B-354**).

The cause is shared. 5.0.14 upgrades name one weapon (`Weapon,LiberatorAGWeapon,Range`), one ability
(`Abil,LiberatorAGTarget,Range[0]`) or one effect (`Effect,LurkerMP,PeriodCount`). Our only range effect,
`UpgradeEffect::ModifyUnitStat::weapon_range_delta`, lengthens every weapon of an archetype and nothing else, which is
why the Liberator plan left Advanced Ballistics inert rather than lengthen its anti-air rockets too (that plan's §14
F-1; the error B-87 removed). This plan adds the two missing effect kinds — **a weapon's range and line length**, and
**an ability's cast range** — fixes the two upgrades with them, and adds the search validator.

A full plan is required (charter §6): a new mechanic in the upgrade system, work across `sim_types`, `sim_core`, the
catalog and a presentation reader, and a rule change (B-354) that may move matrix battle 21. No hashed field is
added and the checksum format does not change (§6).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-10 against `main` at
`351f8af7` (checksum schema 84). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; B-330, B-353, B-354 |
| Charter §3.3 / C5: no hardcoded identities | Standing rule | D-1, D-2 (an upgrade names its weapon by slot and mode, its ability by name, all data; no rule names a unit) |
| Charter §1.2: no fake media | Standing rule | D-9 (the existing spine and cannon effects are drawn; nothing new) |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162 and owner 2026-11-20: no fitting to test sets | Followed: every value is 5.0.14 data; no constant is tuned | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Applies to battle 21 (B-354) | §8, WP3 |
| Q0170 (b) (closed): Lurker spines reach every cliff level, as 5.0.14's `WeaponInRange` replaced `CliffLevelGE1` | Kept: B-354 adds the validator Q0170 found, not a cliff rule | D-7 |
| Q0052 (sanctioned deviations) | Read; nothing touches upgrades, Liberator zones or Lurker spines | — |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0204, 0205, 0206) | Read 2026-12-10; none touches this plan | — |
| Branches landing first: bunker-build, spells-build (schema 85), cloak-thor-build (86), burrow-build | All four edit `combat_resolution.rs`, `target_acquisition.rs` and `upgrades.ron`; burrow-build adds `UpgradeEffect::ModifyModeMotion`, cloak-thor-build edits `upgrade_stats.rs` and `weapon.rs`. This plan builds on their merged tree (§11) and takes **no schema number** (§6) | §6, §11 |
| New owner question | [Q0210](../questions/open/0210-range-upgrade-engine-details.md) (engine details U-34 to U-36); the plan proceeds on its defaults | §13 |

---

## 1. Summary

- **Effects.** `UpgradeEffect` gains `ModifyWeapon { target_slug, weapon, mode, range_delta, line_count_delta }`
  (5.0.14 `Weapon,<id>,Range` and `Effect,<line persistent>,PeriodCount`) and `ModifyAbilityRange { target_slug,
  ability_name, cast_range_delta }` (5.0.14 `Abil,<id>,Range[0]`). Both add no per-player state: the completed
  upgrade slug is the unlock, read where the value is used, as `ModifyModeTiming` and `ModifyTransport` already do.
- **Weapon identity.** Every resolved `WeaponSpec` carries the `WeaponKey` (slot and mode) it was authored under, set
  by the catalog loader, so every copy the combat phase steps still knows which weapon it is.
- **Readers.** Every reader of a weapon's range goes through one helper (the archetype-wide delta, then the
  weapon's own delta, then statuses); every reader of a cast range goes through one helper.
- **Line length.** `SplashLine` gains `count: Option<u16>` (5.0.14 `PeriodCount`); `offsets` becomes the whole
  authored `PeriodicOffsetArray`. A line runs its first `count + researched deltas` offsets.
- **Validator.** `SplashSpec` gains `requires_weapon_range` (5.0.14 `CValidatorUnitInWeaponRange` on the search):
  a search strikes only units within the attacker's effective range of that weapon.
- **Data.** Advanced Ballistics: cast range +3 on Defender Mode, range +3 on the Defender Mode cannon. Seismic
  Spines: range +2 and line +2 on the burrowed spines (replacing its `ModifyUnitStat`). The Lurker's spine line
  authors offsets 1 to 12 with count 9 and the validator.
- **Determinism.** No new hashed field, no format change, no schema number. Goldens stay byte-identical; battle 21
  may move (B-354) and is restated with a trace.

---

## 2. What StarCraft II does

### 2.1 Sources

`SC2GameData` `5444e12f13` ("SC2 5.0.14.94342"), <https://github.com/SC2Mapster/SC2GameData/tree/5444e12f13>, layered
core → liberty → swarm → void → voidmulti → balancemulti; local copies of the files read in
`~/scratch/plan-next/data/<layer>_<File>.xml`. Normal seconds convert to ticks by × 25 ÷ 1.4. The StarCraft Wiki
mirror (`~/scratch/sc2-wiki/`) is secondary and was not needed; nothing is copied from it.

| # | Fact | Source |
|---|---|---|
| R1 | `LiberatorAGRangeUpgrade` (Advanced Ballistics): `EffectArray Reference="Abil,LiberatorAGTarget,Range[0]" Value="3"` and `Reference="Weapon,LiberatorAGWeapon,Range" Value="3"`; a third entry, `Unit,LiberatorAG,Sight` +4, is commented out; `AffectedUnitArray` Liberator, LiberatorAG | `balancemulti` UpgradeData:142–152 (`voidmulti` :152–162 has 2 and 2; `balancemulti` loads last) |
| R2 | Researched at the Fusion Core for 150/150 in 110 s (`Research16`, requirement `LearnLiberatorRange`); ours is 150/150, 1964 ticks (110 × 25 ÷ 1.4 = 1964.3) | `balancemulti` AbilData:860–866; `assets/catalog/upgrades.ron` `advanced_ballistics` |
| R3 | `LiberatorAGTarget`: `Range[0]` 5, `Arc 0` | `balancemulti` AbilData:556–559; `voidmulti` :630–633 |
| R4 | `LiberatorAGWeapon`: `Range 10`, `RangeSlop 0` | `balancemulti` WeaponData:123–126 |
| R5 | The zone holds while the Liberator is within 9 of the point (`LiberatorAGNotOutOfRange`, `CValidatorLocationCompareRange`, `LE 9`); no upgrade names it | `void` ValidatorData:33–36, :655–657; R1 |
| R6 | `LurkerRange` (Seismic Spines): `Weapon,LurkerMP,Range` +2 and `Effect,LurkerMP,PeriodCount` +2; researched for 150/150 in 80 s | `balancemulti` UpgradeData:222–232, AbilData:1191–1195; `voidmulti` UpgradeData:241–249 |
| R7 | `LurkerMP` weapon `Range 8` | `balancemulti` WeaponData:131–133 (`swarm` :220 has 9) |
| R8 | `LurkerMP` persistent: `PeriodicOffsetArray` `0,-1,0` … `0,-10,0` in `swarm`, `0,-11,0` and `0,-12,0` appended in `balancemulti`; `PeriodCount` 10 in `swarm`, 9 in `voidmulti` and `balancemulti`; periods 0.125 s | `swarm` EffectData:3002–3020; `voidmulti` :797–814; `balancemulti` :699–714 |
| R9 | `LurkerMPSearch` (`CEffectEnumArea`): `AreaArray` radius 0.5; `ValidatorArray index 0` = `WeaponInRange`, replacing `swarm`'s `CliffLevelGE1` | `voidmulti` EffectData:820–823; `balancemulti` :720–723; `swarm` :3022–3025; Q0170 |
| R10 | `WeaponInRange` is a `CValidatorUnitInWeaponRange` with every field at its default | `liberty` ValidatorData:3041 |
| R11 | The other weapon-range upgrades name a single weapon: Extended Thermal Lance `ThermalLances` and `ThermalLanceAir` +2 (`MinScanRange` +2), Grooved Spines `NeedleSpines` +1 (`MinScanRange` +1), Anion Pulse-Crystals `IonCannons` +2, Hi-Sec Auto Tracking `LongboltMissile`, `TwinIbiksCannon`, `AutoTurret`, `PointDefenseLaser` +1 | `balancemulti` UpgradeData:133–136, :698–706; `swarm` :82–88; `liberty` :1070–1075 |

### 2.2 The rules that follow

1. **An upgrade names what it changes.** A range delta applies to one weapon; a cast-range delta to one ability; a
   `PeriodCount` delta to one persistent. Other weapons of the same unit are untouched (R1, R6, R11).
2. **Advanced Ballistics** makes Defender Mode castable 8 from the Liberator's edge and the cannon reach 13. With
   the zone's radius 5 the two still match: a Liberator placed at its full cast range reaches the far edge of its
   circle, before (5 + 5 = 10) and after (8 + 5 = 13). The leash stays 9, which a Liberator cast from 8 plus its own
   radius (0.75, **verify** against `void` UnitData `Liberator`) still satisfies (R1, R3–R5).
3. **Seismic Spines** makes the spines' range 10 and the line 11 searches long, reaching 11.5 (R6–R8).
4. **Every spine search strikes only units within the weapon's range** (R9, R10). Unresearched, the ninth search at
   9 (radius 0.5) therefore strikes nothing beyond the weapon's 8 plus both radii; researched, the eleventh at 11
   strikes nothing beyond 10. The exact measure of `CValidatorUnitInWeaponRange` (edge or centre, slop, which weapon)
   is not stated by any field: Q0210 U-34.
5. **`MinScanRange` deltas** of R11 need no new rule here: our acquisition already scans to the greater of the
   archetype's scan range and the effective weapon range (`scan_extent`, `scan_candidates`), so a weapon range delta
   raises the scan with it. WP0 confirms this on the two units (V-4).

---

## 3. Diagnosis (on `main` `351f8af7`, read from the code)

- `UpgradeEffect` (`sim_types/src/upgrades.rs`) has `WeaponDamageLevel`, `ArmorLevel`, `ShieldLevel`,
  `ModifyUnitStat`, `UnlockAbility`, `WeaponHitEffect`, `ModifyTransport`, `ModifyModeTiming`. Only
  `ModifyUnitStat::weapon_range_delta` changes a range; it accumulates into
  `PlayerUpgradeState::unit_stat_modifiers[slug]` (hashed, `checksum/encoding.rs`) and is added to **every** weapon
  of the archetype by `SimWorld::effective_range_from_upgrades` (`world/upgrade_stats.rs`).
- A weapon's range is read by `entity_weapon_range` / `effective_weapon_range` (acquisition: `scan_extent`,
  `scan_candidates`, `reaches_from_here`), by `resolve_weapon` in `combat_resolution.rs`, and **separately** by the
  movement phase (`movement/locomotion.rs`, the weapon band, which reads `unit_stat_modifiers` itself). Two code
  paths state one rule; D-3 joins them.
- A cast range is read as `ability.cast_range` by `cast_reach` (`world/casts.rs`), by `untargeted_in_range` and the
  negative-value check in `world/abilities.rs`. No upgrade can change it.
- `advanced_ballistics` has `effects: []` and is listed in `DEFERRED_INERT` of `research_unlocks_tests.rs` (P-14 of
  sc2-deviation-fixes Amendment 31) with the Liberator plan's F-1.
- `burrow_scorpion`'s burrowed weapon (`ground_weapon_override` of mode `burrowed`) has `max_range 8` and a
  `SplashShape::Line` with offsets `[1.0 … 9.0]`, `period_ticks 2`, zone radius 0.5. `seismic_spines` is
  `ModifyUnitStat(weapon_range_delta: 2.0)`, so a researched Lurker fires at 10 while `search_points` still places
  nine searches, the last at 9.
- `strike_area` strikes every unit within a search's reach except the primary (struck directly) and the attacker; it
  reads no weapon range. A unit at centre distance 9.4 from an unresearched Lurker on the line is struck, although
  the weapon reaches only 8 + 0.9375 + the unit's radius.
- `WeaponSpec` carries no identity. Presentation recovers the slot by pointer identity (`weapon_source_with_mode`,
  `world/presentation.rs`); `pending_line_weapon` and `resolve_weapon(...).to_spec()` work on copies, where identity
  fails.
- The client reads authored `max_range` only in the lab card (`lab_ui.rs`) and no cast range; the spine line view
  is built in `combat_resolution.rs` (`splash_line_view`, the `.offsets` reader near the pending-line code).

---

## 4. Design decisions

### D-1. Two upgrade effects

```rust
/// (sim_types/src/upgrades.rs, added to `UpgradeEffect`)

/// Changes one weapon of an archetype once its owner has completed the upgrade: 5.0.14's
/// `Weapon,<id>,Range` and, for a weapon whose area is a line, `Effect,<persistent>,PeriodCount`
/// (plan `2026-12-10-weapon-and-ability-range-upgrades` D-1). Adds no per-player state: the completed
/// upgrade slug is the unlock, read where the weapon's range or line is used.
ModifyWeapon {
    /// Target unit archetype slug.
    target_slug: String,
    /// The slot the weapon is authored in, as the archetype's presentation block names it.
    weapon: WeaponSlot,
    /// Name of the mode whose override of that slot is meant; `None` for the archetype's own weapon.
    #[serde(default)]
    mode: Option<String>,
    /// Added to the weapon's `max_range`, world units.
    #[serde(default)]
    range_delta: SimScalar,
    /// Added to the number of searches the weapon's line runs (`SplashLine::count`).
    #[serde(default)]
    line_count_delta: u16,
},
/// Changes the cast range of one ability of an archetype once its owner has completed the upgrade
/// (5.0.14 `Abil,<id>,Range[0]`). Adds no per-player state.
ModifyAbilityRange {
    /// Target unit archetype slug.
    target_slug: String,
    /// `AbilitySpec::name` of the ability; exactly one ability of the target has it.
    ability_name: String,
    /// Added to `AbilitySpec::cast_range`, world units.
    cast_range_delta: SimScalar,
},
```

- `UpgradeCatalog` indexes both by target slug in upgrade-id then effect order, beside `mode_timings_by_target`
  (`weapon_changes_by_target`, `cast_ranges_by_target`), resolving `mode` to its index into the archetype's `modes`
  at load. Research admission (`production/research.rs`) treats both like `ModifyModeTiming` (no state to stage).
- `ModifyUnitStat::weapon_range_delta` stays, for the four shipped single-weapon rows (D-8).

### D-2. A weapon knows where it is authored

- `WeaponSpec` gains `pub key: WeaponKey` (`sim_types::presentation::WeaponKey`, slot and mode index),
  `#[serde(skip)]`, `Default` (`Primary`, no mode). The catalog loader sets it when it resolves each
  `WeaponSpecDef`: `weapon` → `Primary`, `ground_weapon` → `Ground`, `air_weapon` → `Air`; a mode's
  `ground_weapon_override` → the archetype's ground slot as `ground_slot` names it (`Primary` when the archetype
  authored no separate `ground_weapon`, as `sky_bastion` and `burrow_scorpion` do) with the mode's index; a mode's
  `air_weapon_override` → `Air` with the mode's index. The convention is the presentation block's, so an upgrade
  row and an effects row name the same weapon the same way (`(weapon: Primary, mode: Some("defender_mode"))`).
- Catalog validation proves keys unique within an archetype.
- `WeaponSpec` is catalog data, not hashed; the field adds nothing to any checksum.
- Test constructors of `WeaponSpec` (about 57 struct literals) take `key: WeaponKey::default()`; mechanical.

### D-3. One effective range

`SimWorld::effective_range_from_upgrades(upgrades, weapon, unit_slug, owner)` becomes the only upgrade-range rule:

`range = weapon.max_range + unit_stat_modifiers[slug].weapon_range_delta + Σ range_delta of the owner's completed
ModifyWeapon entries for (slug, weapon.key)`, checked addition, an overflow or a negative result an error of the
existing kinds. Statuses then apply as today (`status_modifiers().weapon_range`).

- The movement phase's weapon band (`locomotion.rs`) calls the same helper instead of reading
  `unit_stat_modifiers` itself.
- Performance: the index lookup returns an empty slice for every archetype without an entry, so the cost elsewhere
  is one map probe; for the two targets it is one `completed_upgrade_slugs.contains` per entry. If the throughput
  bench regresses (S-R5), WP2 adds a derived, unhashed per-player cache rebuilt at research completion and load,
  with a `// PERFORMANCE RATIONALE:` block.

### D-4. One effective cast range

`SimWorld::effective_cast_range(caster: &Entity, ability: &AbilitySpec) -> SimScalar` returns `ability.cast_range`
plus the caster's owner's completed `ModifyAbilityRange` deltas for (the caster's archetype slug, `ability.name`).
`cast_reach`, `untargeted_in_range` and the negative check in `world/abilities.rs` read it; nothing else reads
`cast_range` for a placed cast. The zone's leash (`ModeZoneSpec::leash`, R5) is not changed.

### D-5. Catalog validation (load time)

1. `ModifyWeapon`: `target_slug` names a unit archetype; (`weapon`, `mode`) resolves to a weapon of it (D-2);
   `line_count_delta > 0` only on a weapon whose splash is a `Line` with `count: Some(_)`, and the count plus the
   sum of every upgrade's `line_count_delta` for that weapon is at most `offsets.len()`; the range plus every
   upgrade's delta (any sign) stays non-negative.
2. `ModifyAbilityRange`: exactly one ability of the target has `ability_name`; its `cast_range` is positive; the
   cast range plus the sum of all deltas stays non-negative.
3. **Zone coverage** (rule 2 of §2.2). For the switch into a zoned mode: each upgrade's `cast_range_delta` on that
   switch is matched by a `range_delta` at least as large, in the same upgrade, on that mode's ground override; and
   the switch's cast range plus every delta plus the archetype's collision radius is at most the zone's `leash`. A
   failing row is a `CatalogInvalidValue` naming the upgrade and field.
4. Unknown slugs, slots, modes or names are typed errors naming the upgrade (`SimCoreError`, no `String` errors).

### D-6. The line's count (B-353)

```rust
pub struct SplashLine {
    // origin, axis, offsets, period_ticks as today; `offsets` is now the whole authored array.
    /// How many of `offsets` a line runs, from the first (5.0.14 `PeriodCount`); `None` runs all.
    #[serde(default)]
    pub count: Option<u16>,
}
```

- `SplashLine::searched(extra: u16) -> &[SimScalar]` returns the first `count + extra` offsets (all when `count` is
  `None`); `search_points` and the line view take the `extra` the attacker's owner has researched for that weapon
  (`SimWorld::line_count_bonus(owner, slug, key)`), and every other `.offsets` reader (the line view in
  `combat_resolution.rs`, `client_diagnostics` effect stress, the client test support, `effect_snapshot_tests`)
  reads `searched(0)` or the researched value as it represents a fired line.
- The searches of one line are fixed when it is released (the pending line's points), so a research completing
  mid-line changes the next line, not the running one (the persistent reads `PeriodCount` when it is created,
  **verify** V-5).
- Validation: `count`, when set, is at least 1 and at most `offsets.len()`.

### D-7. The weapon-range validator on a search (B-354)

- `SplashSpec` gains `#[serde(default)] pub requires_weapon_range: bool` (5.0.14 `CValidatorUnitInWeaponRange` on
  the search effect, R9–R10). `false` everywhere except the Lurker's line.
- In `strike_area`, when it is set, a candidate in a search's reach is struck only if the attacker is alive and the
  candidate lies within the attacker's effective range of the firing weapon (D-3, statuses included), measured as
  the attack's own range test measures it (`is_in_weapon_range`: centre distance at most range plus both collision
  radii, no slop). With no attacker the search strikes nothing (Q0210 U-36). The primary is spared as today.
- Each pending search reads the range at its own tick (`pending_line_weapon` already resolves the weapon then;
  Q0210 U-35).
- The rule does not touch cliffs (Q0170 (b) stands) or the line's drawn length (D-9).

### D-8. The data

- `advanced_ballistics.effects`: `ModifyAbilityRange(target_slug: "sky_bastion", ability_name: "Defender Mode",
  cast_range_delta: 3.0)` and `ModifyWeapon(target_slug: "sky_bastion", weapon: Primary, mode:
  Some("defender_mode"), range_delta: 3.0)`, each with its R1 citation.
- `seismic_spines.effects`: `ModifyWeapon(target_slug: "burrow_scorpion", weapon: Primary, mode: Some("burrowed"),
  range_delta: 2.0, line_count_delta: 2)` replaces its `ModifyUnitStat` (R6). The burrowed weapon is the Lurker's
  only one, so the range change is the same; the line change is new.
- `burrow_scorpion`'s line: `offsets: [1.0, … 12.0]`, `count: Some(9)`, `requires_weapon_range: true` (R8, R9).
- The other range rows (Hi-Sec Auto Tracking ×2, Extended Thermal Lance, Anion Pulse-Crystals, Grooved Spines) keep
  `ModifyUnitStat`: each target has one 5.0.14 weapon (R11; `thorn_viper`'s two specs are the one `NeedleSpines`),
  so the result is identical; moving them is recorded as F-R2.

### D-9. Presentation

- The spine line view runs `searched(researched extra)`, so a researched Lurker's spines are drawn to 11, the
  length the simulation searches; an unresearched one's stay at 9 (5.0.14 draws the whole line even where the
  validator strikes nothing; the drawn length is the persistent's, R8). No new media; the existing `spine_line`
  effect is sized from the published line.
- The Defender Mode cannon's shots and the zone's circle need no change: the circle is the zone's radius, unchanged;
  the cannon's shots are drawn from the Liberator to the target wherever it is.
- The lab card keeps showing the authored range (F-R3).

### D-10. Alternatives considered

| Alternative | Why not |
|---|---|
| `ModifyUnitStat` with a weapon filter field | Mixes archetype-wide stats with weapon identity; every existing row would grow a field it does not use |
| Identify a weapon by `WeaponSpec::name` | Names are display text and not unique (`thorn_viper`'s ground and air specs are both "Needle Spines") |
| Identify a weapon by pointer identity, as presentation does | The combat phase and pending lines step copies (`to_spec()`); identity silently fails to "no upgrade" (charter §1.1) |
| Record the deltas in `PlayerUpgradeState` | A new hashed map and a schema step for a value derivable from the completed slugs, which are already hashed |
| Lengthen the Lurker's line by authoring offsets per research level | The game's data is one array and a count; a second array would restate it |
| Make the validator the Lurker's own rule | It is a general 5.0.14 validator on a search; a flag on `SplashSpec` serves any search that carries it |

---

## 5. What is published

- The spine line view (offsets used, count) follows D-6/D-9; its type is unchanged.
- `PlayerView`, `RenderSnapshot` and the command feed gain nothing. A Defender Mode order from 8 away is admitted
  and executed with no new error kind.

---

## 6. Determinism and checksum

- **No new hashed state.** The unlocks are the completed upgrade slugs (hashed today). The searches of a pending
  line are hashed today (`Entity::pending_line`); D-6 changes how many there are only in worlds that research
  Seismic Spines. Catalog values (`key`, `count`, `requires_weapon_range`, the effects) are not hashed.
- **No format change, no schema number.** The provisional 90 of the brief is **released**. If the build finds a
  field that must be hashed, that WP takes the next free number on its tree and re-records goldens for the schema
  only (S-R6).
- **Goldens.** No golden script, scenario or pinned world spawns `burrow_scorpion` or puts `sky_bastion` into
  Defender Mode, and none researches either upgrade (WP0 probe confirms), so every golden checkpoint and pinned
  checksum must be byte-identical after every WP (P-12).
- **Order independence:** the validator reads the attacker's range, a pure function of hashed state; strike order
  is unchanged.
- **wasm / dependencies:** none new; no float enters state (all deltas are `SimScalar` from the loader's checked
  conversion).

---

## 7. Acceptance: principled properties (fixed before implementation)

Every property is a test in `crates/sim_core/tests/range_upgrade_tests.rs` (new) unless another file is named.
Worlds are built through the public API on a flat map with the shipped catalog; no value is fitted.

| # | Property |
|---|---|
| P-1 | **Advanced Ballistics, cast.** Before research a Defender Mode order to a point at edge distance 5 + ε makes the Liberator analogue fly; at 5 it switches in place. After research the boundary is exactly 8: in place at 8, flies at 8 + one fixed-point step |
| P-2 | **Advanced Ballistics, cannon.** In Defender Mode with research, a ground unit inside the circle whose edge distance is 13 is engaged and struck; without research a unit at 10 + one step is not; the zone admits the same units in both cases |
| P-3 | **Rockets unchanged.** With research, the anti-air `Lexington Rockets` range is 5 (B-87's rule kept): an air unit at 5 + one step is not engaged |
| P-4 | **Zone holds.** A Liberator analogue cast from its full researched range (8 + its radius from the point) keeps its zone for 500 ticks against no enemy (leash 9) |
| P-5 | **Coverage.** For both research states, every point of the circle lies within the cannon's reach of a Liberator placed at its full cast range (closed-form check over the circle's far point, unit test of D-5's rule) |
| P-6 | **Seismic Spines, line.** A researched burrowed Lurker analogue attacking a target at range 10 runs 11 searches (the last at 11, two ticks apart as before) and strikes a second unit on the line at centre distance 10.5; unresearched, it runs 9 searches |
| P-7 | **Validator (B-354).** An unresearched Lurker analogue attacking a target at 6 strikes a second unit on the line whose centre lies exactly 8 + both radii away, and not one a fixed-point step farther (still inside the ninth search's reach, 9 + 0.5 + its radius); researched, the bound is 10 + both radii |
| P-8 | **Validator per tick.** A unit that walks into weapon range between two searches of the same line is struck by a later search that reaches it; one that leaves range is not |
| P-9 | **One range.** For every shipped archetype and weapon, in every research state of its range upgrades, acquisition (`entity_weapon_range`), the weapon step (`resolve_weapon`) and the movement band (`locomotion.rs`) return the same range (table test over the shipped catalog) |
| P-10 | **Validation.** Each D-5 rule refuses its broken catalog with its typed error (unit tests in `upgrades.rs` and the catalog tests): unknown slot or mode, a line delta on a circle, a count overflow, a duplicated ability name, a cast delta not matched by a weapon delta, a cast beyond the leash |
| P-11 | **Research admission.** Both upgrades are admitted, charged, timed and completed as any other (`research_unlocks_tests.rs`); `advanced_ballistics` leaves `DEFERRED_INERT`, and P-14 of that file passes with no inert research but the deferred ones |
| P-12 | **Determinism.** Every golden checkpoint and pinned checksum byte-identical (§6); rotations 0, 1, 7 identical on P-1 to P-8's worlds; the four builds agree (gate) |
| P-13 | **No identities.** C5 passes; `runtime_catalog_tests.rs` loads a catalog where a second archetype's ability and mode weapon carry these effects, with no code change |
| P-14 | **Catalog values.** `catalog_reference_values_tests.rs` pins both upgrades' deltas and the Lurker line's offsets, count and flag to R1, R6, R8, R9 |
| P-15 | **Presentation.** The published spine line of a researched Lurker spans 11 searches; an unresearched one's 9 (sim_core unit test on the line view) |

---

## 8. Worlds that move (predicted)

- **Goldens and scenarios: none** (§6). A static probe at WP0 (`~/scratch/range-upgrades/probe.sh`) lists every
  scenario, golden script, matrix battle, Horizon harness world and bench scenario that spawns `burrow_scorpion` or
  `sky_bastion`, enters `defender_mode` or researches either upgrade.
- **Matrix battle 21** (`21_lurker_vs_6_marines`, the only matrix battle with a Lurker) may move with B-354: the
  marines walk through the band between 8 + radii and the line's 9.5 while the Lurker fires. Its expectation
  (`blue (1, 1), red (0, 2)`) is not changed in advance. WP3 runs it on the 24 development seeds of F31 under every
  pipeline the matrix runs, before and after, and restates the battle's comment with the first differing tick and
  the survivors per seed (Q0190 (a)); a changed expectation is restated, not tuned.
- **Bench:** the `sky_bastion` throughput row (40 in fighter mode) runs the D-3 helper on every range read; its
  figure is reported (S-R5).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-R1 | Any golden checkpoint or pinned checksum moves | Stop; it is a bug of the build unless a hashed field was deliberately added (S-R6) |
| S-R2 | A matrix battle other than 21 moves | Stop; find which unit's range or line changed; it is a bug of D-3 unless the probe missed a Lurker or Liberator |
| S-R3 | P-9 finds two range readers that disagree on `main` before the change | Record it as a bug row, fix it in WP1 (it is the reason D-3 exists), and say so in As built |
| S-R4 | P-4 fails (a zone cast from full range breaks) | Stop; read the radius and the leash measure against R5; do not change the leash (it is data) |
| S-R5 | The throughput bench's `sky_bastion` or `64x64, 400` row slows by more than 2 % | Add D-3's derived cache with its rationale; if still slower, stop and report |
| S-R6 | A WP needs a hashed field after all | Take the next free schema number on its tree, re-record goldens for the schema only, record it in As built |
| S-R7 | A merged branch (bunker, spells, cloak-thor, burrow) changed `effective_range_from_upgrades`, `strike_area`, `cast_reach` or `SplashLine` beyond a rename | Re-read them and amend D-3, D-4, D-6 or D-7 before WP1 |
| S-R8 | A source read during the build contradicts a Q0210 default or a **verify** item | Stop that rule; the orchestrator amends Q0210 or this plan |

---

## 10. Client consequences

- None in the battle client beyond the spine line's length (D-9), which comes through the published line view.
- The lab card shows authored ranges (F-R3). The skirmish AI researches neither upgrade today (WP0 probe confirms).

---

## 11. Work packages (commit order)

**Ordering.** bunker-build, spells-build, cloak-thor-build and burrow-build edit the files this plan changes (§3).
WP1 starts once all four are merged into `main`, branches from that `main`, and re-reads the functions S-R7 names.
WP0 is docs only and can start at once.

### WP0: records and probe (XS; docs and scratch) — can start now
- Register B-353 and B-354 in `DESIGN.md` §4 and restate B-330 (planned here) (§15).
- Run the probe of §8 and a census of every 5.0.14 upgrade `EffectArray` naming `Weapon,`, `Abil,` or `Effect,`
  against our upgrade rows (the R11 list extended); record both in `docs/evidence/2026-12-10-range-upgrades.md`.
- Verify V-1 the Liberator's 5.0.14 radius (rule 2), V-2 that `Defender Mode` is the only ability name of
  `sky_bastion` that could collide, V-3 the census finds no other shipped upgrade naming one weapon of a
  multi-weapon unit, V-4 the scan rule of §2.2 rule 5 on `tripod_annihilator` and `thorn_viper`, V-5 when a
  persistent reads `PeriodCount` (editor or unit tester; default as D-6).

### WP1: effects, weapon keys, readers, validation (M; `sim_types`, `sim_core`)
- D-1 (variants, index, research admission), D-2 (`WeaponSpec::key`, loader, uniqueness), D-3 (one range helper;
  the movement band joined), D-4 (one cast-range helper), D-5 (validation). No data changes: every shipped world is
  unchanged. P-9, P-10, P-13; the 57 literal sites; rotations.

### WP2: Advanced Ballistics (S; data, tests; B-330)
- D-8's two rows; P-1 to P-5, P-11, P-14 (its half); the bench rows (S-R5).

### WP3: the spine line and the validator (M; `sim_types`, `sim_core`, `client_diagnostics`, data; B-353, B-354)
- D-6 (`count`, `searched`, readers), D-7 (`requires_weapon_range`, `strike_area`), D-8's Lurker rows, D-9's line
  view. P-6 to P-8, P-14 (its half), P-15; battle 21's before/after trace and restatement (§8).

### WP4: bookkeeping (XS; docs)
- As built; `DESIGN.md` (B-330, B-353, B-354 fixed); the Liberator plan's F-1 marked done; this plan's README row;
  evidence.

WP2 and WP3 each depend on WP1 only and may be built in either order. Each building agent finishes with
`git merge origin/main`, `cargo gate quick` and the targeted tests its WP names, commits, and hands back; a verifier
runs `cargo gate package` once on the package's final tree (Q0061).

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/upgrades.rs` (two variants), `weapon.rs` (`WeaponSpec::key`, `SplashLine::count`, `searched`, `SplashSpec::requires_weapon_range`), `presentation.rs` (no change; `WeaponKey` reused) | 1, 3 | D-1, D-2, D-6, D-7 |
| `crates/sim_core/src/upgrades.rs` (index, resolution of `mode`), `production/research.rs` | 1 | D-1 |
| `crates/sim_core/src/catalog.rs` (loader keys), `catalog/validation.rs`, `catalog/modes.rs` (zone coverage) | 1, 3 | D-2, D-5, D-6 |
| `crates/sim_core/src/world/upgrade_stats.rs`, `movement/locomotion.rs`, `target_acquisition.rs`, `combat_resolution.rs` | 1, 3 | D-3, D-6, D-7, D-9 |
| `crates/sim_core/src/world/casts.rs`, `world/abilities.rs` | 1 | D-4 |
| `crates/client_diagnostics/src/frame_budget/effect_stress.rs`, `crates/client/tests/support/effect_subjects.rs` | 3 | `searched` |
| `assets/catalog/upgrades.ron`, `units.ron` | 2, 3 | D-8 |
| `crates/sim_core/tests/range_upgrade_tests.rs` (new), `research_unlocks_tests.rs`, `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, `effect_snapshot_tests.rs`, `fixtures/matchup_matrix.ron` (battle 21's comment) | 1–3 | §7, §8 |
| `crates/gate/suites.ron` (the upgrade or combat rule gains `range_upgrade_tests`) | 1 | path rule |
| `DESIGN.md`, this plan, `docs/plans/README.md`, `docs/evidence/2026-12-10-range-upgrades.md`, the Liberator plan's §14 | 0, 4 | records |

---

## 13. Owner questions (filed)

- **[Q0210](../questions/open/0210-range-upgrade-engine-details.md): three engine details of the weapon-range
  validator and range upgrades that no data field states** (U-34 to U-36). Blocking: no; each default is one rule
  with its own test.
  - U-34: `WeaponInRange` measures as the attack's own range test does, edge to edge, with no slop (default), or
    from the attacker's centre.
  - U-35: each spine search reads the weapon's range at its own tick (default), or the range at release.
  - U-36: a search whose attacker has died strikes nothing (default); today a dead attacker's line already ends.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-R1 | Advanced Ballistics' commented-out `Unit,LiberatorAG,Sight` +4 | Commented out in 5.0.14 (R1): not a difference | — |
| F-R2 | Moving the five single-weapon range rows (D-8) to `ModifyWeapon` and retiring `ModifyUnitStat::weapon_range_delta` | Identical behaviour today; retiring the field changes the hashed `unit_stat_modifiers` encoding and needs a schema step | A cleanup note with a schema number |
| F-R3 | The lab card's range shows the authored value, not the researched one | Display only; the lab has no player state | A lab-card note |
| F-R4 | `MinScanRange` as its own field | Covered by the scan rule (§2.2 rule 5, V-4) | V-4 finding otherwise |
| F-R5 | Upgrades of units we have no analogue for (Cyclone `MagFieldLaunchers`, Adept range, Raven turrets' Hi-Sec entries, `RavagerRange` which no research ability offers) | No analogue or no research in 5.0.14 multiplayer | A roster plan |
| D-r1 | The validator is a flag on `SplashSpec`, not a general validator list | It is the only search validator 5.0.14 puts on a shipped weapon's search that we lack (WP0 census confirms) | A validator plan |
| D-r2 | The line's searches are fixed at release | Matches a persistent created once (V-5) | V-5 finding otherwise |
| D-r3 | Why this bug and not another: B-92 (`LateralAcceleration`) was measured as invisible (46 or 46.0625 for nearly every unit, `liberty` UnitData:127 default: a least turn radius of speed² ÷ 46, about 0.1 for the Marine's `Speed 2.25` and under 0.5 for the fastest ground unit; only the Mothership's 2.0625 is far off, `voidmulti` UnitData:1053); B-49/B-50 are WP16 research entangled with the Horizon trials in flight; B-281 is a recorded minor UI difference; B-64 and B-235 are planned elsewhere (bunker plan WP1; missile-throws plan WP4). B-330 and B-353 make two researches a player pays for do nothing visible or fall short on screen | — | — |

---

## 15. Bug rows (registered by WP0)

| ID | Deviation | Fixed by |
|---|---|---|
| B-330 (restated) | Advanced Ballistics has no effect: 5.0.14 adds 3 to Defender Mode's cast range and 3 to the Defender Mode cannon's range (`balancemulti` UpgradeData:142–150), and nothing to the anti-air rockets | WP2 (D-1, D-4, D-8) |
| B-353 | Seismic Spines raises the Lurker analogue's range to 10 but its spine line stays 9 searches long; 5.0.14 also adds 2 to `LurkerMP`'s `PeriodCount` (`balancemulti` UpgradeData:229–230), so the spines run to 11 | WP3 (D-6, D-8) |
| B-354 | The Lurker analogue's spine searches strike every unit the line reaches; 5.0.14's `LurkerMPSearch` carries `WeaponInRange` (`voidmulti` EffectData:820–823), so a search strikes only units within the weapon's range (8, or 10 researched) | WP3 (D-7, D-8) |
| B-356 (Amendment 1) | Extended Thermal Lance and Grooved Spines do not raise the scan range: 5.0.14 adds 2 and 1 to the weapon's `MinScanRange` (`balancemulti` UpgradeData:136, :705), so a researched Colossus scans to 9.5 and Hydralisk to 6.5; ours 9 and 6 | WP1, WP2 (Amendment 1 A1.2) |

---

## 16. Risks

- **Four branches land first** in the same files (S-R7); WP1 re-reads them.
- **The weapon key** is a second statement of where a weapon lives; its uniqueness validation and P-9's agreement
  test are what keep it honest. A loader path that forgets to set it gives `Primary`/no mode silently — P-9 covers
  every shipped weapon, and P-13 a synthetic catalog with an air override.
- **Battle 21** may change winner on some seeds (B-354); the restatement follows Q0190 (a).
- **The literal sites** of `WeaponSpec` are many; the change is mechanical but touches many test files at once.

---

## 17. Material (scratch, not committed)

- `~/scratch/plan-next/data/`: the 5.0.14 files read for §2.1 (`<layer>_<File>.xml`).
- `~/scratch/range-upgrades/`: WP0's `probe.sh`, census and outputs; WP3's battle 21 traces.

---

## Amendment 1 (orchestrator, 2026-12-10): WP0 results — probe, census, V-1 to V-5; B-356 and the scan delta join WP1/WP2

Recorded by the WP0 agent on `plan-next`. Evidence: [`docs/evidence/2026-12-10-range-upgrades.md`](../evidence/2026-12-10-range-upgrades.md)
(§1 probe, §2 census, §3 verify items); scripts and raw output in `~/scratch/range-upgrades/`.

### A1.1 What WP0 confirmed

- **Goldens and pinned checksums:** neither unit is spawned and neither upgrade is researched in any golden script or
  pinned world, so §6 and P-12 stand.
- **Matrix:** battle 21 is the only matrix battle with either unit; no matrix battle researches either upgrade, Extended
  Thermal Lance or Grooved Spines (§8 stands).
- **Skirmish AI:** no source but the player HUD issues a research order (§10 stands).
- **V-1:** `Liberator` and `LiberatorAG` `Radius 0.75` (`void` UnitData:3327, :3393), as `sky_bastion` authors; a
  Liberator cast from 8 stands 8.75 from the point, inside the leash 9 (rule 2, P-4 stand).
- **V-2:** `sky_bastion` has one ability, `Defender Mode` (`leave_name` `Fighter Mode`). D-5's uniqueness reads `name`
  only; WP1 states this in the rustdoc of `ModifyAbilityRange::ability_name`.
- **V-3:** holds. `advanced_ballistics` is the only shipped upgrade that names one weapon of a multi-weapon unit; the
  multiplayer Colossus carries `ThermalLances` only (`liberty` UnitData:4099), so Extended Thermal Lance's second
  reference (`ThermalLanceAir`) names a weapon no 5.0.14 multiplayer unit has. D-8 and F-R2 stand.
- **D-r1:** holds; the census finds no other offered upgrade that adds a search validator.
- **V-5:** no data field states when a persistent reads `PeriodCount`, and no editor or unit tester is available on
  this host. D-6 and D-r2 keep their default (read at creation); S-R8 is not triggered.

### A1.2 What WP0 found otherwise

1. **V-4 fails: B-356.** Extended Thermal Lance and Grooved Spines add their range delta to the weapon's
   `MinScanRange` too (`balancemulti` UpgradeData:136, :705). With `MinScanRange` 7.5 and 5.5 above `Range` 7 and 5
   (`balancemulti` WeaponData:226–228, :143; `core` WeaponData:12), a researched Colossus scans to 9.5 and a researched
   Hydralisk to 6.5. Ours scan to `max(scan_range, effective range)`, 9 and 6: 0.5 short each. §2.2 rule 5 is
   withdrawn; F-R4 is brought back as follows.
   - **D-1 addition (WP1):** `ModifyWeapon` gains `#[serde(default)] scan_range_delta: SimScalar` (5.0.14
     `Weapon,<id>,MinScanRange`), added to the archetype's scan range (`Entity::scan_range`, mode overrides included)
     when the scan is made with that weapon. `scan_candidates` reads `scan_range + scan delta(owner, slug,
     weapon.key)` before taking the maximum with the effective range; `scan_extent` takes the same per-weapon maximum
     over the weapons it folds. One helper (`effective_scan_range`) beside D-3's; D-5 gains the rule that the scan
     range plus every delta stays non-negative.
   - **D-8 addition (WP2):** `extended_thermal_lance` gains `ModifyWeapon(target_slug: "tripod_annihilator", weapon:
     Primary, scan_range_delta: 2.0)`; `grooved_spines` gains two rows on `thorn_viper` (`weapon: Primary` and
     `weapon: Air`, the two specs of 5.0.14's one `NeedleSpines`), `scan_range_delta: 1.0` each. Their
     `ModifyUnitStat` range rows stay (F-R2: the hashed `unit_stat_modifiers` is unchanged).
   - **P-16 (WP2, `range_upgrade_tests.rs`):** a researched `tripod_annihilator` acquires an enemy whose edge lies
     9.5 away and not one a fixed-point step farther; unresearched the bound is 7.5. The same for `thorn_viper` at 6.5
     and 5.5. P-9's table gains the scan column. P-14 pins the deltas to the census rows.
   - **Worlds:** no golden, pinned world or matrix battle researches either upgrade (A1.1), so nothing moves.
   - No owner question: it is 5.0.14 data with one reading.
2. **The `showcase_effects` scenario spawns two `burrow_scorpion`** (loadout `showcase_siege_line`), which §8 did not
   list. B-354 can change which raiders the spines strike. Its tests assert beats, not counts
   (`scenario_tests.rs` `the_showcase_effects_battle_anchors_burrows_and_fights`, `mode_switch_direction_tests.rs`
   `enter_modes_is_directional`), and the showcase capture's `effects` take times its `siege` scene on the raid
   ending inside 240 frames (`assets/captures/showcase.ron`). **WP3 addition:** rerun both tests, run the scenario
   headless before and after and record the first differing tick and the deaths per side in the evidence; if the raid
   no longer ends inside the `siege` scene, report it (the take is re-timed by a capture note, not by tuning the
   rule). S-R2 extends to this scenario: any other moved scenario stops the WP.
3. **Bug numbers.** B-356 is filed for item 1 (B-355 is faction-build's). On branch `faction-build` (`1eb807ea`)
   the Lurker Den price row is still written **B-353**, which collides with this plan's B-353; it renumbers to B-355
   when faction-build lands, as the brief assigns.

### A1.3 Scope for WP1–WP3 after WP0

| WP | Change |
|---|---|
| WP1 | Adds `ModifyWeapon::scan_range_delta`, `effective_scan_range`, its validation and the P-9 scan column (A1.2 item 1) |
| WP2 | Adds the Extended Thermal Lance and Grooved Spines scan rows and P-16 (B-356) |
| WP3 | Adds the `showcase_effects` before/after run (A1.2 item 2) |
| WP4 | Marks B-356 fixed with B-330, B-353, B-354 |

---

## As built

Built on branch `range-build` from `cloak-thor-build` `516c40b0` (`main` `52ed5f2a` with bunker-build `647ef9a6` and
cloak-thor-build, schema 86), in §11's commit order, after Amendment 1. Evidence:
[`docs/evidence/2026-12-10-range-upgrades.md`](../evidence/2026-12-10-range-upgrades.md) (§5 worlds that move, §6 the
build's decisions and pending runs).

- **Numbers.** No schema number (§6): `WeaponSpec::key`, `SplashLine::count` and `SplashSpec::requires_weapon_range`
  are unhashed catalog data and the unlocks are the hashed completed slugs, so S-R6 did not fire. Bugs B-330, B-353,
  B-354 and B-356 fixed; no bug row added under S-R3.
- **WP1** (`ad258b42`): `UpgradeEffect::ModifyWeapon` (range, scan and line deltas on one weapon named by slot and
  mode) and `ModifyAbilityRange`, indexed by target in `UpgradeCatalog`; `WeaponSpec::key`, set when the unit catalog
  registers an archetype and proven unique; one range rule (`world/range_research.rs`) read by acquisition, the
  weapon step and the movement band, with the scan delta (`effective_scan_range`) and `effective_cast_range` for
  `cast_reach`, `untargeted_in_range` and the negative check; D-5's validation in `catalog/range_upgrades.rs`. P-9,
  P-10, P-13. No data change.
- **WP2** (`ec57b04d`): Advanced Ballistics' two rows (B-330) and the Extended Thermal Lance and Grooved Spines scan
  rows (B-356). P-1 to P-5, P-11, P-14 (its half), P-16.
- **WP3** (`81fdc548`): `SplashLine::count` and `searched`, `SplashSpec::requires_weapon_range` in `strike_area`,
  the Lurker analogue's line (offsets 1 to 12, count 9, the validator) and `seismic_spines` as `ModifyWeapon` (range
  +2, line +2). P-6 to P-8, P-12 rotations, P-14 (its half), P-15. Q0210 stays open; U-34 to U-36 are built on their
  defaults (edge to edge with both radii, range read at each search's tick, no strike without a live attacker).
- **Decisions of the build.**
  1. *Copied weapons share a key.* A slot that defaults to the archetype's `weapon` is a copy of that weapon and
     carries its key (the ground slot's when `weapon` is also the ground weapon), so one `ModifyWeapon` row reaches
     every copy and uniqueness is proven over distinct weapons only (`assign_weapon_keys`, `validate_weapon_keys`).
  2. *Grooved Spines is one row, not Amendment 1 A1.2's two.* `thorn_viper`'s air spec is a copy of `weapon` and so
     carries `Primary`'s key (decision 1); one `ModifyWeapon(weapon: Primary, scan_range_delta: 1.0)` covers both
     specs of 5.0.14's one `NeedleSpines`; an `Air` row would name the same weapon a second time.
  3. *A weapon change on a legacy `SiegeModeToggle` target is refused at load.* Its sieged weapon is authored inside
     the ability, where no key names it, so D-5 refuses a `ModifyWeapon` whose target has a `SiegeModeToggle`
     ability (a typed catalog error) rather than apply it to the wrong weapon. No shipped upgrade names such a target.
  4. *The before arm of battle 21 and `showcase_effects`.* WP3's code is inert without its data (a line without
     `count` runs every offset; a splash without `requires_weapon_range` checks nothing), so the before arm runs the
     head binary on WP2's catalog (`ec57b04d`'s `units.ron` and `upgrades.ron`) and the after arm on the head
     catalog. Both worlds are tick-for-tick identical (evidence §5): battle 21's expectation `blue (1, 1), red (0, 2)`
     stands on all 28 seeds, the showcase's `siege` take is unaffected; S-R2 did not fire, and battle 21's matrix
     comment records it.
- **Checks.** S-R1: every golden checkpoint and pinned checksum unchanged after each WP. S-R4: P-4 holds. Clippy
  (`--workspace --all-targets -D warnings`) clean and the targeted tests of §7 green on `81fdc548`.
- **S-R5 fired; D-3's cache** (`61b067de`). The wall-clock bench was unreadable (run-to-run spread 12–21 % against
  a 2 % bar), so S-R5 was measured by callgrind instruction counts (Q0213's precedent): head `81fdc548` was +2.87 %
  per tick on the `64x64, 400` row and +2.85 % on the `sky_bastion` squad row, almost all in the slug-keyed index
  probe of every range read. D-3's derived, unhashed per-player cache (`world/range_research/cache.rs`, with its
  `// PERFORMANCE RATIONALE:`) is rebuilt at load (`with_catalogs`) and research completion (`research_upgrade`);
  a completed-slug count guards it and debug builds check every read against the uncached sum. Re-measured
  on `61b067de` with the same driver and bar: +0.44 % and +0.11 %, both pass (evidence §6).
- **Pending at hand-back.** `cargo gate quick` (`~/scratch/range-build/RUN-gate.sh`), the verifier's `cargo gate
  package`, and a re-merge onto `main` once bunker-build and cloak-thor-build land.
- **WP4** (this commit): `DESIGN.md` B-330, B-353, B-354 and B-356 fixed; the Liberator plan's §14 F-1 done; this
  section; the README row; the evidence file.
- **Merge onto the combined tree (Amendment 2).** `range-build` `b5b8519e` merged onto `137f1798` (`main`
  `cb1d0f79` with `nydus-wp4`, `b360-build` and `cliff-wp4`, schema 89) on branch `range-on-combo`; no schema number,
  goldens and pins unchanged at 89, battle 21 identical (evidence §7).

## Amendment 2 (2026-12-12): the merge onto the combined tree and the restatement at schema 89

`range-build` `b5b8519e` (package stamp `59fd7653` on its schema-86 base) is merged onto the combined integration tree
`137f1798`: `main` `cb1d0f79` (cloak/Thor, schema 86) with `nydus-wp4` (87), `b360-build` (containing `b348-build`)
and `cliff-wp4` (containing `faction-wp4`; 88, 89). Branch `range-on-combo`.

- **Conflicts** were resolved by keeping both sides: `DESIGN.md` keeps every row (B-353, B-354 and B-356 take this
  plan's fixed status), `catalog.rs` takes both imports, the README keeps every row. The C7 allowance of `catalog.rs`
  stays 122: this plan adds no float to `catalog.rs` (120 on its base, as on cloak/Thor's), and Nydus and cliff add
  the two.
- **Restatement at 89.** This plan moves no golden checkpoint and no pinned checksum (§As built, S-R1), so nothing is
  re-recorded. On the merged tree `golden_replay_tests` (all three fixtures), `checksum_state_tests`,
  `determinism_lockstep_tests`, the pocket, WP21 and WP23 pins and `sim_fixtures` (all targets, the
  target-acquisition and sandbox pins) pass against `137f1798`'s schema-89 values byte for byte. This agrees with
  (a) `range-build`, whose fixtures equal its base's, and (b) every other checkpoint equal to `137f1798`'s.
  Battle 21, re-run as in evidence §5 (before arm: the merged binary on `137f1798`'s catalog), is identical tick for
  tick (evidence §7).
- **Merge-only compile errors of `137f1798`** (found by the combined tree's package gate in clippy, fixed on this
  branch in their own commits): B-348's lib-test `MotionPolicy` lacked cliff's `route_class`, `step_class` and
  `jumps` (filled as ground, no jump, as cliff's own ground constructors do); main's glass-shadow and media-alpha
  `BubbleRenderInstance` records lacked faction's `raises_itself` and cliff's `cliff_jump` (filled `false`, `None`,
  as every other record does). `cargo clippy --all-targets --locked --workspace -- -D warnings` is clean afterwards.
- **Pending:** the package gate on the combined tree with this plan, then `Done`.
