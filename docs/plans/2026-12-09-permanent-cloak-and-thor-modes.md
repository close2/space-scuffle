# Blueprint: permanent cloak, Surveillance Mode and the Thor analogue's payload modes (B-69's remainder; B-68's Smart Servos Thor part)

This plan settles three of the items the bug register still lists under B-69 after plan
[`2026-11-05-sc2-deviation-fixes`](2026-11-05-sc2-deviation-fixes.md) Amendment 31 (A31.10 kept "permanent cloak (Dark
Templar, Observer)" in B-69, because no research gates it, and left "the Thor's modes" there, so that R10's Thor part
of Smart Servos had nothing to act on), and the one item plan [`2026-12-08-control-spells`](2026-12-08-control-spells.md)
leaves to B-69 among the units it does not touch (its line 9: "permanent cloak, the Ghost's and the other casters'
spells"):

- **Permanent cloak:** the Dark Templar analogue (`shadow_visitor`) and the Observer analogue (`stealth_eye_orb`) are
  visible to every enemy today. In 5.0.14 both are cloaked from creation, for life, at no cost.
- **Surveillance Mode:** the Observer analogue's only ability in 5.0.14 (an immobile stance with sight and detection
  13.75) is missing. It is in scope because the Observer analogue's permanent cloak must survive a stance change, and
  the stance is the one place the two meet.
- **The Thor analogue's modes:** `colossus_mech` ships one anti-air weapon, High Impact Payload (`LanceMissileLaunchers`,
  5.0.14's `ThorAP` unit type). 5.0.14's Thor is created in Explosive Payload (`JavelinMissileLaunchers`: four guided
  missiles with a 0.5 splash) and switches between the two with a 2.5 Normal s morph each way.
- **Smart Servos, Thor part (B-68, R10):** the research shortens both Thor switches to 1.0 Normal s and drops their
  random extra.

A full plan is required (charter §6): a new mechanic (a burst with uneven strike periods), a checksum schema step, a
change to a shipped unit's default weapon, and work that spans `sim_types`, `sim_core`, `client` and data.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-09 against `main` at
`8d4daaec` (checksum schema 82, `UnitOrder` tags to 30), **built on plan
[`2026-12-08-liberator-defender-viking-landing`](2026-12-08-liberator-defender-viking-landing.md) as it stands on
branch `liberator-build` (`d73b7021`, schema 83, `SwitchMode` tag 31)**, which lands before this plan's packages.
Code is read from those trees.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.3; WP0 settles each before code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2; every D; bug rows B-338 to B-341 (§16) |
| Charter §3.3, C5: no hardcoded identities; mechanics are read from data | Standing rule | D-1 (an archetype flag), D-4 (mode data), D-6 (mode data); no slug in code (D-9) |
| Charter §1.2, Q0182 (interim presentation only while real media is planned), Q0174 (b) and Q0196 (a) (no further clip spend until the owner's media pipeline) | Standing rule | §10; owner question Q0203 (filed) |
| Q0190 (a): a genuine 5.0.14 fix may restate matrix battles, each with a trace | Standing rule | §8: no existing battle is predicted to move |
| Q0076: an undetected cloaked enemy shows as a shimmer, as in StarCraft II | Closed, followed | D-2: the permanent cloak reuses the concealment and its presentation |
| Q0069: a stance's stats arrive at the end of the morph's `Stats` section | Closed, followed | D-4, D-6: channel lengths are the `Stats` sections |
| Q0052 S-5: 25 ticks per Faster second, whole-tick rounding | Closed, followed | §2.2: every time in ticks |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162: no fitting to the test set | Followed: every value is 5.0.14 data; nothing is tuned; no held-out set is used | §7, §8 |
| Owner movement rules (allies nudge attackers only within their weapon band; Hold Position never moves; enemies never push) | Standing rule | Unchanged: a switching Thor and a surveilling Observer are anchored by the existing mode-channel and immobile-stance rules |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187) | Read 2026-12-09; none touches cloak, these units or mode switches | — |

---

## 1. Summary

| Topic | Today (`main` `8d4daaec` + `liberator-build`) | After this plan |
|---|---|---|
| Permanent cloak | No archetype is cloaked by itself; `Entity::is_cloaked` is set only by a mode (`UnitModeSpec::is_cloaked`) or a `CloakToggle`, and reset to `false` by `leave_mode`, `rebind_archetype` and entity creation | `UnitArchetype::permanently_cloaked` (catalog data); one function, `Entity::stance_cloak`, derives `is_cloaked` from the archetype and the settled stance at every write; the Dark Templar and Observer analogues carry it |
| Surveillance Mode | Missing; a mode cannot set its sight (refused) or its detection | The Observer analogue's `surveillance` mode: immobile, sight 13.75, detection 13.75, 13-tick switch each way; a mode may author `sight_radius_override` (as plan `2026-12-08-zerg-burrow` D-1) and the new `detection_radius_override` |
| Thor anti-air | High Impact Payload only (`LanceMissileLaunchers`, 25 +10 Massive, range 11, period 23) | Explosive Payload by default (`JavelinMissileLaunchers`: 4 guided missiles, 6 +6 Light each, splash 0.5 among air enemies, range 10, period 54, strikes 0/2/4/2 ticks apart); High Impact Payload as the `high_impact` mode (air weapon override, scan 11), 45-tick switch each way with a random extra up to 4.4643 ticks |
| Uneven burst | `WeaponSpec` spaces a burst's strikes evenly (`strike_interval_ticks`; plan `2026-11-23-strike-delays` F-2 deferred uneven periods) | `WeaponSpec::uneven_strike_intervals: Option<StrikeIntervals>` (fixed capacity, no heap); F-2 closed |
| Smart Servos | Thor part has nothing to act on | Data on rule M1 (`ModifyModeTiming`): the Thor's switches take 18 ticks with no random extra |
| Checksum | Schema 83 (after `liberator-build`; 84 is `kprime-land`'s) | **85 provisional** (WP2: the `WeaponSpec` encoding gains one field); the bunker plan may also claim 85, so the number is renumbered to the next free at WP0 |

---

## 2. What StarCraft II does

### 2.1 Sources

Primary: the SC2Mapster SC2GameData copy of 5.0.14.94342 (commit `5444e12f13`), in `~/scratch/combat_wp3_data/`,
layers `core` → `liberty` → `libertymulti` → `swarm` → `swarmmulti` → `void` → `voidmulti` → `balancemulti`; each
value is cited by layer, file and line, and the latest layer that sets it wins. Secondary:
`~/scratch/sc2-wiki/starcraft-fandom/pages/` (`Thor.wikitext`, `Observer__StarCraft_II_.wikitext`,
`Dark_templar__StarCraft_II_.wikitext`); where it disagrees, the data win and the disagreement is recorded. No wiki
text enters a shipped file.

**Permanent cloak**

| # | Fact | Source |
|---|---|---|
| C1 | The Dark Templar's unit carries `FlagArray Cloaked 1`; its card shows the passive `PermanentlyCloaked`. No later layer removes the flag (`libertymulti` :187–194, `swarm` :1583–1590, `swarmmulti` :141–143, `voidmulti` :312–319, `balancemulti` :252–259 add only Shadow Stride and stats) | `liberty` UnitData:3341–3409 (flag :3370, passive :3391) |
| C2 | The Observer's unit carries `FlagArray Cloaked 1` and the `Detector11` behaviour (detect 11); sight 11; card passive `PermanentlyCloakedObserver` | `liberty` UnitData:3410–3468 (flag :3435, sight :3442, detector :3446, passive :3454); BehaviorData:1175–1178 |
| C3 | The cloak is a unit flag, not a behaviour with a cost, a duration or an energy drain: nothing turns it off. (`core` BehaviorData:137–142 `PermanentlyCloaked`, a buff with `StateFlags Cloak`, exists for maps and is not on either unit) | C1, C2 |
| C4 | A cloaked unit is targetable only where its enemy has detection; detection, area damage and reveals work as for the Ghost's and Banshee's cloaks (plan `2026-11-23-vision-and-detection`) | Existing rules, unchanged |

**Surveillance Mode (the Observer's)**

| # | Fact | Source |
|---|---|---|
| O1 | The Observer gains `ObserverMorphtoObserverSiege` (a `CAbilMorph` into `ObserverSiegeMode`, `ToSelection`, `DisableAbils`, `IgnoreFacing`, `WaitUntilStopped 0`; every section 0.75 Normal s) | `balancemulti` UnitData:1026–1029, AbilData:1223–1248 (`voidmulti` AbilData:1362–1384 holds the same morph back) |
| O2 | `ObserverSiegeMode` (parent `Observer`, so still `Cloaked`): `Speed 0`, `Acceleration 0`, turning 0, `Sight 13.75`, `Detector13p75` replaces `Detector11` (detect 13.75), `Height 5`; its morph back is `ObserverSiegeMorphtoObserver`, 0.75 Normal s every section, no Cancel button | `voidmulti` UnitData:1139–1154 (speed :1140, sight :1144, detector :1146, height :1145); `balancemulti` UnitData:1035–1050, AbilData:1199–1222, BehaviorData:613–617 |
| O3 | Air armour upgrades list `ObserverSiegeMode` beside the Observer; Gravitic Boosters changes only the Observer's speed | `balancemulti` UpgradeData:105–117 |

**The Thor's modes**

| # | Fact | Source |
|---|---|---|
| T1 | The Thor is created as `Thor` with `WeaponArray` `JavelinMissileLaunchers` then `ThorsHammer`; `ThorAP` carries `LanceMissileLaunchers` (index 0 since `voidmulti`) and `ThorsHammer`. Both are radius 1, life 400, armour 1, the same mover | `liberty` UnitData:5201–5278 (weapons :5270–5271), :5279–5360 (weapons :5324–5325, `ThorNormalMode` :5329, :5336); `swarmmulti` :723–738; `voidmulti` :1884–1886; `balancemulti` :1767–1769 |
| T2 | `ThorAPMode` (into `ThorAP`) and `ThorNormalMode` (back): `CAbilMorph`, `ToSelection`, `Interruptible`, `IgnoreFacing`, `SuppressMovement`, a Cancel button; `Abils` delay, `Actor` duration and `Stats` delay **2.5 Normal s**, `RandomDelayMax` **0.25** | `swarmmulti` AbilData:138–204; `void` :561–620; `voidmulti` :1039–1064 and `balancemulti` :887–912 (2.5 and 0.25) |
| T3 | No requirement gates `ThorAPMode` (the card's button has none) | `swarmmulti` UnitData:725–728 |
| T4 | **Explosive Payload** (`JavelinMissileLaunchers`): `TargetFilters Air,Visible`; `Range 10`, `MinScanRange 10.5`, `Arc 5.625`, `Period 3` Normal s, `KeepChanneling`; `DamagePoint`, `Backswing` and random delays are the `CWeapon`/`CWeaponLegacy` defaults (0.167, 0.5; −0.0625 to 0.125) | `liberty` WeaponData:211–223; `voidmulti` :122–124; `core` WeaponData:17–18, :33–39 |
| T5 | Its effect `JavelinMissileLaunchersPersistent`: `Channeled`, `PeriodCount 4`, `PeriodicPeriodArray` **0, 0.125, 0.25, 0.125**, each period launching `JavelinMissileLaunchersLM` (a missile `ThorAAWeapon`, validator `RangeCheckLE15`) | `liberty` EffectData:2259–2270, :1424–1428 |
| T6 | The missile's mover `ThorAA`: `Guidance`, `MaxSpeed 20`, `Acceleration 3200` (top speed within 0.01 Normal s) | `liberty` MoverData:215–224, UnitData:2111–2115 |
| T7 | Each missile's damage `JavelinMissileLaunchersDamage` (parent `DU_WEAP_SPLASH`): **6 +6 Light** (`libertymulti`, unchanged by `swarm`; `swarmmulti` and `void` comment out a later rework), `AreaArray Radius 0.5 Fraction 1`, `SearchFilters Air; Self, Player, Ally, Neutral, …`, `ExcludeArray Target` (the struck target is not struck twice), `OffsetByUnitRadius 0` | `liberty` EffectData:2271–2282; `libertymulti` :134–137; `swarm` :312–315; `swarmmulti` :65–73 |
| T8 | **High Impact Payload** (`LanceMissileLaunchers`): 25 +10 Massive, `Range 11`, `Period 1.28`, instant (no missile line) — as shipped today | `voidmulti` WeaponData:128–132, EffectData:748–751; `balancemulti` WeaponData:118–122, EffectData:650–653 |
| T9 | Vehicle weapon upgrades: Javelin +1 and +1 Light per level; Lance +3 and +1 Massive per level (Lance as shipped) | `liberty` UpgradeData:73, :75, :88 (**verify** V-3); `balancemulti` :286–307 |
| T10 | **Smart Servos** subtracts 1.5 from both Thor morphs' `Abils` delay, `Actor` duration and `Stats` delay, and 0.25 from both `RandomDelayMax`; `AffectedUnitArray` lists `ThorAP` and `Thor` | `balancemulti` UpgradeData:738–784 (Thor lines :765–770, :773–774, :781–782); `voidmulti` :788–833 |

### 2.2 The rules that follow (ticks by S-5: Normal s ÷ 1.4 × 25, rounded half up)

1. **Permanent cloak** is a property of the unit type, active from the unit's first tick to its death, in every
   stance, with no cost and no switch (C1–C3). A stance cannot uncloak such a unit (O2: `ObserverSiegeMode` inherits
   `Cloaked`).
2. **Surveillance Mode** is an immobile stance: switch 0.75 Normal s = **13.39 → 13 ticks** each way, no random
   extra (O1, O2); sight **13.75**, detection **13.75**; the Observer's stance orders keep Stop and Hold Position
   (the morphed type keeps `stop` and `move`, O2, as anchored-commands D-1 derives) and movement is refused by
   immobility.
3. **The Thor's default stance** fires Explosive Payload at air; its ground weapon (Thor's Hammer) is the same in
   both stances (T1).
4. **The `high_impact` stance** fires High Impact Payload at air; its scan range is **11** (the greatest of its
   weapons' `Range` and `MinScanRange`, the rule of the catalog time audit's scan table: Lance 11, Hammer 7.5), the
   default stance's 10.5 (T4).
5. **Each switch** channels **45 ticks** (2.5 Normal s = 44.64) plus a random extra up to **4.4643 ticks** (0.25 Normal
   s), anchored (`SuppressMovement`), as every mode channel is today (T2). With Smart Servos: **18 ticks** (1.0
   Normal s = 17.86) and no random extra (T10), so `ModifyModeTiming` deltas −27 ticks and −4.464286 ticks, each way.
6. **An Explosive Payload volley:** after the weapon's damage point (0.167 → **3 ticks**), four strikes 0, 0.125,
   0.25, 0.125 Normal s apart → **0, 2, 4, 2 ticks** apart (each period converted alone, as `strike_interval_ticks`
   is; landing offsets 0, 2, 6, 8 against the data's 0, 2.23, 6.70, 8.93), each a guided missile at **1.12** world
   units per tick (20 × 1.4 ÷ 25); period 3 → **54 ticks**, backswing 0.5 → **9 ticks**, random delay −1.1161 to
   2.2321 ticks; each strike validated on its own and the burst channelled (`KeepChanneling`, Q0058).
7. **Each missile** deals 6 +6 Light (+1 +1 per vehicle weapons level) to its target and the same, unscaled
   (fraction 1), to every other enemy air unit within 0.5 of the target's centre (T7).

### 2.3 Verify items (settled by WP0 before any code)

| # | Item | How |
|---|---|---|
| V-1 | That no layer after `liberty` removes `FlagArray Cloaked` from `DarkTemplar` or `Observer` | Full-text read of every layer's `CUnit` block for both |
| V-2 | `ObserverSiegeMode`'s inherited `AbilArray` after `libertymulti`'s removal and `voidmulti`'s append: which of `stop` and `move` it keeps (rule 2's stance orders) | Resolve the array per the resolver the catalog audit used |
| V-3 | The `liberty` upgrade block at UpgradeData:60–90 that holds the Javelin lines is a vehicle weapons level, and no later layer's indexed `EffectArray` overwrites those entries | Resolve the three `TerranVehicleWeaponsLevel*` upgrades through every layer |
| V-4 | That `SameCliff` (default 1, `core` EffectData:67) applies to Javelin's air search as the shipped splash rule applies it (plan `2026-11-23-splash-cliff-levels`) | Read; if air units are exempt in the existing rule, keep it |
| V-5 | `Interruptible` on `ThorAPMode`: whether an order given during the morph ends it, or only Cancel does | Engine semantics of `CAbilMorph` `Interruptible` against the existing mode channel (anchored-commands D-6a: a non-queued switch replaces orders; orders given during a channel run after it). If the data say "an order interrupts", record a bug row with B-341 (cancel) rather than build it here |
| V-6 | The wiki's Observer sight in Surveillance Mode (17) against the data's 13.75 | Record the disagreement in the evidence; the data win |

---

## 3. Diagnosis (on `main` `8d4daaec` with `liberator-build`, read from the code)

- **Cloak writers.** `Entity::is_cloaked` (hashed, `checksum/encoding.rs`) is written in `entity.rs`
  `apply_mode_transition` (`self.is_cloaked = spec.is_cloaked`), `leave_mode` (`false`), `rebind_archetype`
  (`false`), the entity constructor (`false`), and `world/abilities.rs` `toggle_cloak` (`!is_cloaked`). No path reads
  an archetype default, because none exists. `is_concealed()` (`is_cloaked && !reveal`) is the only reader for
  targeting, vision and the snapshot, so a correct `is_cloaked` is all the rest needs.
- **Catalog.** `UnitArchetype` has `detection_radius` (`catalog.rs`) and no cloak field; `units.ron` rows for
  `shadow_visitor` and `stealth_eye_orb` carry no cloak. The DT row's `lore` and `sc2_analogue` already say
  "permanently cloaked".
- **Modes.** After `liberator-build`, `UnitModeSpec` supports `air_weapon_override`, `scan_range_override`,
  `locomotion`, `zone`, `landing`; `sight_radius_override` is declared but refused by validation
  (`catalog/validation.rs`), and no `detection_radius_override` exists. `collect_sights` (`world/vision.rs`) reads
  `arch.detection_radius` and `sight_radius_from_upgrades(arch)`. Plan `2026-12-08-zerg-burrow` D-1 (written, not
  built) plans the stance sight exactly; detection it leaves to the archetype.
- **Bursts.** `begin_strikes` and `advance_pending_strikes` (`combat_resolution.rs`) read one
  `strike_interval_ticks`; `PendingStrikes` keeps `remaining`, from which the index of the next strike follows.
  Validation (`validate_strikes`) bounds `delay + (n − 1) × interval` below the period. Plan `2026-11-23-strike-delays`
  F-2 rejected a heap `Vec` per weapon (every `WeaponSpec` is cloned into each projectile and hashed there) and named
  the Thor as the case that reopens it.
- **Splash.** `SplashSpec` already expresses T7: one zone `(0.5, 1.0)`, `offset_by_unit_radius: false`,
  `friendly_fire: false`, centred on the target; `area_raw_damage` keeps to the struck plane and the weapon's
  `target_flags`; the primary is excluded from the area search (`AreaStrike::primary`).
- **Mode timing research.** `UpgradeEffect::ModifyModeTiming` (A31 M1) carries entering and leaving deltas for the
  fixed and the random part; `smart_servos` in `upgrades.ron` has `effects: []` on `main` (WP-S of A31.7 will add the
  Viking's after the liberator plan lands).
- **Weapon looks.** The effects block already keys a look by `(weapon slot, mode)` (`WeaponKey`); a mode's air
  override can carry its own look.
- **Ability slots.** `ability_cooldowns`/`ability_uses` hold four slots. The Thor gains one ability, the Observer
  one; the DT has one (Shadow Stride). No row reaches four.

---

## 4. Design decisions

### D-0. Modes, not morphs into second archetypes

As the liberator plan's D-0: 5.0.14 makes `ThorAP` and `ObserverSiegeMode` separate unit types bound by aliases,
which is what our modes model (one identity, one media set, stance data). Both are modes.

### D-1. Permanent cloak is an archetype flag (C1–C3)

```rust
/// Whether every unit of this type is cloaked for its whole life, in every stance, at no cost
/// (5.0.14's unit flag `Cloaked`: the Dark Templar, `liberty` UnitData:3370, and the Observer,
/// :3435). A cloaked unit is concealed from enemies without detection (`Entity::is_concealed`).
/// Catalog data, not hashed.
pub permanently_cloaked: bool,
```

- `UnitArchetypeDef` gains it with `#[serde(default)]`; structures do not (no 5.0.14 structure carries the flag that
  the roster models; a structure row naming it fails to deserialize, `deny_unknown_fields`).
- **Validation** (typed `CatalogError`, `catalog/validation.rs`): a permanently cloaked archetype authors no mode
  with `is_cloaked: true` and no `CloakToggle` ability (each would be a switch that does nothing, or one that
  uncloaks a unit the data never uncloaks).
- Why a top-level flag and not a capability struct: it has no parameters, and 5.0.14 models it as a plain unit flag
  (`FlagArray Cloaked`), as `detection_radius` models the `Detector` behaviour. Charter §3.3 is met: it is read from data and no code names a unit.

### D-2. One derivation of `is_cloaked` (rule 1)

```rust
/// The cloak a unit of `archetype` has in the stance `mode` (`None` for the default stance): its
/// type's permanent cloak or the stance's (plan `2026-12-09-permanent-cloak-and-thor-modes` D-2).
#[must_use]
pub fn stance_cloak(archetype: &UnitArchetype, mode: Option<&UnitModeSpec>) -> bool {
    archetype.permanently_cloaked || mode.is_some_and(|m| m.is_cloaked)
}
```

- Every write of `is_cloaked` outside `toggle_cloak` uses it: entity creation (every path that builds an `Entity`
  for an archetype: `spawn_unit`, production exits, warp-in, larva and cocoon hatches, hangar launches, death spawns,
  scenario spawns; WP1 greps `Entity {` constructions and `is_cloaked` writes and classifies each in the evidence),
  `apply_mode_transition`, `leave_mode` and `rebind_archetype` (the new archetype's flag: a DT warping into an Archon
  analogue loses its cloak because the Archon's type has none).
- `toggle_cloak` is unreachable for a permanently cloaked archetype (D-1's validation).
- No new hashed state: `is_cloaked` is hashed already, and its value at every tick follows from the archetype and the
  hashed `active_mode`. Worlds without either unit are byte-identical (P-5).
- The reveal statuses, detection, area damage, attack reveal and transport rules read `is_concealed()` and need no
  change. A permanently cloaked passenger leaves a transport cloaked because its `is_cloaked` is never cleared while
  housed (WP1 confirms with a test; the transport code does not write it).
- **Warp-in and construction.** The DT analogue is concealed from the tick its entity exists, warp-in included. Whether
  5.0.14 conceals a warping-in Dark Templar is unsourced (B-339); the data put the flag on the unit type with no
  construction condition, so the default follows the data as read.

### D-3. Uneven strike intervals (T5, rule 6; closes strike-delays F-2)

```rust
/// The greatest number of gaps an uneven burst may author: one less than the greatest
/// `attacks_count` of any 5.0.14 burst the roster models (the Carrier analogue's salvo of 8).
pub const MAX_UNEVEN_STRIKE_GAPS: usize = 7;

/// The gaps between a burst's strikes when they are not equal (5.0.14's
/// `PeriodicPeriodArray` after its first entry; the Thor's Explosive Payload 0.125, 0.25, 0.125
/// Normal s → 2, 4, 2 ticks). Gap `i` is the ticks between strike `i + 1` and strike `i + 2`.
// PERFORMANCE RATIONALE:
// Why: every `WeaponSpec` is cloned into each projectile and pending strike and hashed there;
//      a `Vec` would allocate per shot and per clone in the hottest combat path.
// What: a fixed inline array with an explicit length.
// Trade-off: a hard cap of 7 gaps, enforced by catalog validation with a typed error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StrikeIntervals {
    len: u8,
    ticks: [u16; MAX_UNEVEN_STRIKE_GAPS],
}
```

- `WeaponSpec` gains `uneven_strike_intervals: Option<StrikeIntervals>` (after `strike_interval_ticks`, in the struct
  and in `fields!(WeaponSpec { … })`); the catalog's `WeaponSpecDef` gains `#[serde(default)]
  uneven_strike_intervals_ticks: Vec<u16>` (empty reads as `None`), converted with checked lengths.
- One accessor, used by both `begin_strikes` and `advance_pending_strikes` in place of `strike_interval_ticks`:

  ```rust
  /// Ticks from strike `landed` (1-based count of strikes already landed or lost) to the next:
  /// the uneven gap when one is authored, else the even interval.
  #[must_use]
  pub fn interval_after(&self, landed: u8) -> u16
  ```

  The index follows from the hashed `PendingStrikes::remaining` (`landed = attacks_count − remaining`), so
  `PendingStrikes` gains no field. "Strikes land together" stays `strike_interval_ticks == 0 &&
  uneven_strike_intervals.is_none()`.
- **Validation:** `Some` requires `attacks_count ≥ 2`, `len == attacks_count − 1`, every gap ≥ 1, and
  `strike_interval_ticks == 0` (one way to say it); the bound "last strike before the period ends" uses the gaps'
  sum; `followup_max_distance` is allowed with gaps as with an interval.
- Attack-rate changes scale nothing in the gaps beyond what they do to `strike_interval_ticks` today (**verify** in
  WP2 by reading `resolved_weapon`; if the interval is scaled, the gaps are scaled by the same function).
- Every shipped weapon keeps `None`; its behaviour is unchanged (P-8).

### D-4. The Thor analogue's stances (T1–T9, rules 3–7)

`colossus_mech` in `units.ron`:

- **Default `air_weapon`: Explosive Payload** (`name: "Explosive Payload"`): `visual_kind: Projectile`, `target_flags`
  as today's air weapon, `max_range: 10.0`, `firing_arc_deg` and `acquire_arc_deg` **as the shipped High Impact
  weapon's** (14.0625 and 2.8125: the audit's class E for this mount, catalog time audit §10.5; both 5.0.14 weapons
  have `Arc 5.625`, so one treatment serves both), `base_damage: 6.0`, `attribute_bonuses: [(Light, 6.0)]`,
  `attacks_count: 4`, `strike_interval_ticks: 0`, `uneven_strike_intervals_ticks: [2, 4, 2]`, `channeled: true`,
  `period_ticks: 54`, `damage_point_ticks: 3`, `backswing_ticks: 9`, `random_delay_ticks: (-1.1161, 2.2321)`,
  `projectile_speed: Some(1.12)`, `splash: Some(zones: [(radius: 0.5, fraction: 1.0)], offset_by_unit_radius: false,
  friendly_fire: false, …defaults)`, `weapon_class: Some("directorate_vehicle_weapons")`, `upgrade_bonus_per_level:
  1.0`, `bonus_upgrade_per_level: 1.0`; the `RangeCheckLE15` missile validator as the existing `missile_validation`
  expresses a range check (**verify** the variant in WP3; if none fits, the default and a note).
- **Mode `high_impact`**: `cast_ticks: 45`, `leave_cast_ticks: 45`, `cast_random_delay_max_ticks: 4.4643`,
  `leave_random_delay_max_ticks: 4.4643`, `is_immobile: false`, `air_weapon_override: Some(Some(<today's High Impact
  Payload weapon, unchanged>))`, `scan_range_override: Some(11.0)`, `orders: (stop: true, hold_position: true,
  attack: Attack)`; everything else default.
- **Ability** `(name: "High Impact Payload", target_kind: ToggleMode, energy_cost: 0.0, cooldown_ticks: 0,
  cast_range: 0.0, effect: SwitchMode(mode_name: "high_impact"), leave_name: Some("Explosive Payload"))`; not
  transient (a real channel), no unlock (T3).
- The archetype's `scan_range` stays 10.5 (it is now right for the default stance; B-338 records that it was 0.5 short
  for the shipped High Impact weapon).
- `primary_weapon: Air` and `acquire_tie_break` are unchanged (the first `WeaponArray` entry is an air weapon in both
  unit types, T1).

### D-5. Smart Servos' Thor part (T10, rule 5)

`smart_servos` in `upgrades.ron` gains:

```ron
ModifyModeTiming(
    target_slug: "colossus_mech",
    mode_name: "high_impact",
    cast_ticks_delta: -27,
    leave_cast_ticks_delta: -27,
    cast_random_delay_max_delta: -4.4643,
    leave_random_delay_max_delta: -4.4643,
),
```

with both seconds values in its comment. The delta is the shipped maxima to the tick, so the adjusted maximum is
exactly 0 (A31 P-2 rejects below 0; the random draw is skipped at 0, A31 P-3). The Viking part stays A31's WP-S; the
two effects are independent entries of one list. R10's Hellion part stays deferred (no Hellbat analogue, Q0194).

### D-6. Surveillance Mode (O1–O3, rule 2)

- `UnitModeSpec::sight_radius_override` becomes supported **exactly as plan `2026-12-08-zerg-burrow` D-1 specifies**
  (`collect_sights` reads the settled stance's sight, then applies sight upgrades; the transition recasts the
  source). If that plan's WP has landed when WP4 starts, WP4 reuses it; otherwise WP4 builds it to that text, and the
  burrow plan's WP reuses this one (the orchestrator notes which in the later plan's amendment).
- New `UnitModeSpec::detection_radius_override: Option<SimScalar>` (`#[serde(default)]`, catalog data, not hashed):
  `collect_sights` reads the settled stance's detection (override, else the archetype's) under the same completion,
  suppression and power filters. Validation: positive, at most the stance's sight, only on an archetype that is a
  detector (`detection_radius.is_some()`): a stance does not make a non-detector detect (no 5.0.14 unit does).
- `stealth_eye_orb` gains mode `surveillance`: `cast_ticks: 13`, `leave_cast_ticks: 13`, no random extra,
  `is_immobile: true`, `unpushable: true`, `sight_radius_override: Some(13.75)`, `detection_radius_override:
  Some(13.75)`, `orders` per V-2 (expected `(stop: true, hold_position: true, attack: <the default stance's>)`), and
  the ability `(name: "Surveillance Mode", target_kind: ToggleMode, …, effect: SwitchMode(mode_name: "surveillance"),
  leave_name: Some("Observer Mode"))`.
- The stance keeps the permanent cloak by D-2 (P-3 is the test that would catch today's `is_cloaked =
  spec.is_cloaked`).
- `Height 5` (the drawn altitude of the stance) is presentation and is not modelled (F-4). The Observer stops at once
  when the channel begins (`begin_mode_channel` clears velocity) where 5.0.14 lets it decelerate over its 0.75 s
  `Mover` section (`WaitUntilStopped 0`): a minor difference, recorded as B-340.

### D-7. Detection and the permanent cloak together

The Observer analogue is a cloaked detector: enemies need their own detection to target it; its detection reveals
enemy cloaked and burrowed units in 11 (13.75 surveilling). Nothing new: the vision phase already separates sight,
detection and concealment per player.

### D-8. Admission and orders

Both new abilities are `ToggleMode` switches given through `UnitOrder::SwitchMode` (liberator D-1): an admitted
`Enter` only from the default stance, `Leave` only from the mode; a queued switch already satisfied is dropped. A
non-queued switch replaces orders (anchored-commands D-6a). Cancelling a running switch is not built (B-341, with
B-97).

### D-9. No identity in code

No code names `shadow_visitor`, `stealth_eye_orb`, `colossus_mech`, a mode name or an ability name. Tests that need a
unit use the shipped rows by slug (allowed in tests) or scratch archetypes.

---

## 5. What is published

- `RenderSnapshot`: nothing new. A permanently cloaked unit is drawn as any concealed unit (Q0076: its owner sees it
  translucent, an enemy sees a shimmer where it has vision and the unit itself where it has detection); the Thor's
  and Observer's stances publish through the existing mode fields; Explosive Payload's missiles are ordinary
  projectiles.
- `PlayerView`: nothing new.
- `published_actions.rs`: the two switches publish as today's mode toggles.

---

## 6. Determinism and checksum

- **Integer state only.** The gaps are `u16` ticks; every new value is fixed point (`SimScalar`) or an integer.
- **Schema step (WP2 only): 85 provisional.** `fields!(WeaponSpec)` gains `uneven_strike_intervals` (tag 0 for `None`,
  1 then `len` and the `len` gaps), which changes the encoding of every hashed `WeaponSpec` (projectiles and
  pending strikes). 83 is `liberator-build`'s and 84 `kprime-land`'s; the bunker plan may also claim 85, so **WP0 takes
  the next free number on `main` and renumbers this plan**. The doc comment of `CHECKSUM_SCHEMA_VERSION` gains the
  paragraph.
- **Trace-identity probe (S-2):** before re-recording, a scratch build that omits the new field must reproduce every
  golden checkpoint and pinned checksum byte for byte at the previous schema. Then goldens, the sandbox constant and
  every pinned checksum are re-recorded for the schema only, native debug and release and `wasm32-wasip1` debug and
  release.
- **WP1, WP3 and WP4 add no hashed field** (`is_cloaked` and `active_mode` are hashed already) and no order tag.
  Golden worlds contain none of the three units, so their checksums do not move in those packages (S-1).
- **Order independence:** `stance_cloak` reads one entity and its archetype; the gaps are per weapon; the movement
  order rotation probe gives identical checksums for offsets 0, 1 and 7 on P-12's world.
- **Throughput:** `interval_after` is one `Option` test per strike; `stance_cloak` runs only at stance changes and
  creation. WP2 reports every release benchmark row (callgrind instructions per tick); more than 1 % above base on
  any row is a stop (S-4), and every row stays at or above 25 ticks per second.
- **wasm / dependencies:** none new.

---

## 7. Acceptance: principled properties (fixed before implementation)

Worlds are built from the shipped catalog unless stated; "scratch" archetypes are cloned from shipped rows in the
test.

| # | Property | Package |
|---|---|---|
| P-1 | A unit of a permanently cloaked archetype is concealed from its first tick when spawned by each creation path (scenario spawn, production exit, warp-in), with no energy or switch | WP1 |
| P-2 | An enemy without detection never acquires, targets or is ordered to attack it (attack order refused as for a hidden unit); an enemy detector within its radius makes it a normal target; an area strike damages it either way | WP1 |
| P-3 | It stays concealed through every stance change of its archetype (Shadow Stride for the DT; Surveillance Mode both ways for the Observer, after WP4), through loading into and unloading from a transport, and under a reveal status only for that status's duration | WP1, WP4 |
| P-4 | Load rejects `permanently_cloaked` with a cloaked mode or a `CloakToggle` (typed errors naming the field) | WP1 |
| P-5 | A world with neither archetype is byte-identical before and after WP1 (goldens and pins unchanged) | WP1 |
| P-6 | A morph out of a permanently cloaked archetype into one without the flag ends the cloak on the tick the morph applies (scratch pair) | WP1 |
| P-7 | A weapon with gaps `[a, b, c]` lands its strikes at release + `first_strike_delay` + 0, a, a+b, a+b+c ticks; each strike is validated on its own (a target that leaves the plane or becomes unavailable loses that strike only); an explicit order ends a channelled burst | WP2 |
| P-8 | Every shipped weapon resolves `interval_after` to its `strike_interval_ticks`; the matrix and harness are byte-identical in outcome to the base (WP0) | WP2 |
| P-9 | Load rejects gaps with `attacks_count < 2`, a length other than `attacks_count − 1`, more than 7 gaps, a zero gap, a nonzero `strike_interval_ticks` beside gaps, or a burst at or beyond the period (typed errors) | WP2 |
| P-10 | The default Thor analogue fires Explosive Payload at an air target in range 10, not at 10.5; four missiles; each deals 6 +6 Light (+1 +1 per vehicle weapons level) to its target and the same to each other enemy air unit within 0.5 of the target's centre, never to allies or ground units under it; a lone target takes exactly 4 hits per volley | WP3 |
| P-11 | `SwitchMode(Enter)` puts it in `high_impact` after 45 ticks plus a draw in 0..=4.4643 (rounded half up), anchored meanwhile; then it fires High Impact Payload (25 +10 Massive, range 11) and acquires at 11; `Leave` returns in the same time; its ground weapon fires the same in both stances | WP3 |
| P-12 | With Smart Servos completed for its owner, both switches take exactly 18 ticks and draw no random number (RNG state equal to a world without a draw); another player's Thor analogue keeps 45 | WP3 |
| P-13 | Explosive Payload kills a group of Light air scratch units (radius 0.375, packed within 0.5 of one another) in fewer volleys than its single-target damage alone would need; High Impact Payload kills one Massive air unit faster than Explosive Payload does (ticks to kill, fixed seed) | WP3 |
| P-14 | The Observer analogue in `surveillance` cannot move or be pushed, sees 13.75 and detects 13.75 (a cloaked enemy at 13 is revealed to its owner only in the stance); both switches take 13 ticks; detection keeps today's completion, suppression and power filters in both stances | WP4 |
| P-15 | Load rejects `detection_radius_override` on a non-detector archetype, non-positive, or above the stance's sight | WP4 |

---

## 8. Worlds that move (predicted)

- **Matrix:** only battle 14 (`14_thor_vs_ultralisk`) contains a changed unit; it is ground against ground, and the
  Thor's ground weapon, scan range and primary weapon are unchanged, so **no battle is predicted to move** in any
  package. If one moves, S-3 applies; a restatement follows Q0190 (a) with a trace.
- **Goldens, showcase, skirmish, default battle:** none contains the DT, the Observer or the Thor analogue
  (`assets/scenarios/*.ron` checked 2026-12-09): traces unchanged; checksums re-recorded for the schema in WP2 only.
- **Tests that set `is_cloaked` by hand** on a `shadow_visitor` (`blinding_cloud_tests.rs`'s `cloaked` helper) keep
  passing; WP1 removes the now-redundant write and its comment.
- **New matrix battle (WP5), pre-registered:** `43_cloaked_abductor_vs_4_marines` (the next free number on `main` today; renumbered if taken) — one DT
  analogue against four Marine analogues, both attack-moving towards each other on a 64-cell map, 600 ticks, no detector, the 20 matrix seeds. **Bar:** on every seed the DT
  analogue takes no damage and all four marines die (the mechanism: no undetected target can be acquired, and nothing
  splashes). The `expect` field is recorded from that one run; nothing is tuned. If the bar fails, S-7.

---

## 9. Stop rules (fixed in advance)

| # | Trigger | Action |
|---|---|---|
| S-1 | WP1, WP3 or WP4 changes a golden checkpoint, a pinned checksum, or a matrix or harness outcome against WP0's base | Stop; trace which unit and path; amendment |
| S-2 | WP2's trace-identity probe does not reproduce the previous schema's goldens and pins | Stop; the new field leaks into behaviour |
| S-3 | Any existing matrix battle changes outcome in any package | Stop; trace; restate only under Q0190 (a) with the orchestrator's amendment |
| S-4 | A release benchmark row rises more than 1 % (callgrind) or falls below 25 ticks per second | Stop |
| S-5 | A package needs a hashed field this plan does not name | Stop; amendment with the next free schema |
| S-6 | A WP0 verify item contradicts §2 | Stop; amendment before code |
| S-7 | The pre-registered DT bar fails on any seed | Stop; trace; do not change the battle or any value |
| S-8 | An ability row would make any unit hold more than four abilities | Stop; the slot arrays need a schema step first |

---

## 10. Client consequences, presentation and media

- **Command card (WP5):** the two switches appear from data as every mode toggle does (Enter label when in the default
  stance, the `leave_name` in the mode, by direction). `client/src/battle_hud/card.rs` needs no code if the generic
  path covers a mobile, channelled, non-zoned mode with an air override (the Viking's Assault Mode is the precedent);
  WP5 adds one card test per switch. The 5.0.14 cards' passive "permanently cloaked" and "detector" buttons are not
  shown (the card shows no passives today; F-5).
- **Weapon looks (WP5):** in the Thor row's effects block, `(weapon: Air, travel: Some("rocket_trail"), impact:
  Some("rocket_hit"))` for Explosive Payload (accepted looks, the closest existing missile pair) and `(weapon: Air,
  mode: Some("high_impact"), travel: Some("cannon_tracer"), impact: Some("rocket_hit"))` keeping High Impact
  Payload's current look. The 0.5 splash gets no area look (an impact look per missile; F-6).
- **Stance looks:** both modes use the effects catalog's `defaults.mode` looks (the Thor's switch is a non-anchoring
  mode, the Observer's an anchoring one), as the Viking's and Liberator's did under Q0196 (a).
- **Media (charter §1.2):** no new clip is generated or faked. Both stances fall back to the unit's own atlas
  (`media.rs`'s `<slug>-<mode>` lookup), the shipped interim behaviour. Whether to generate stance and transition
  clips for the Thor's High Impact stance and the Observer's Surveillance stance is owner question **Q0203** (filed,
  default: interim presentation, no spend, wait for the owner's pipeline, Q0174 (b) / Q0196 (a)). The DT analogue's
  shipped clips already show a translucent unit; the cloak needs no clip.
- **Tooltip text:** the units' `lore` strings already describe the cloak; no veo prompt changes.

---

## 11. Work packages (commit order)

Two implementation packages, each built by one agent that ends with `git merge origin/main`, `cargo gate quick` and
its targeted tests; a verifier runs `cargo gate package` (Q0061). **Package A** (WP1, WP4) needs no schema step and may
start once `liberator-build` is on `main`; **Package B** (WP2, WP3, WP5) follows A. WP0 runs once, before A.

### WP0: records and base (XS; docs and scratch)

- Settle V-1 to V-6 against the data copy; record each in the new evidence file
  `docs/evidence/2026-12-09-permanent-cloak-and-thor-modes.md` (§1). Any contradiction is S-6.
- Renumber: the next free checksum schema on `main` (85 provisional), bug rows B-338–B-341 and Q0203 if taken.
- Record the base on `main` with release `matchup_trace` and `movement_harness` into
  `~/scratch/cloak-thor-build/base/` (one heavy job at a time, never beside a gate, charter §7), and the callgrind
  benchmark rows.

### WP1: permanent cloak (S; `sim_core`, data; Package A)

Red tests P-1 to P-6 (`crates/sim_core/tests/permanent_cloak_tests.rs`, new), then `UnitArchetype::permanently_cloaked`
and its def, `stance_cloak` and every classified writer (D-2), validation (D-1), the two `units.ron` rows (with C1/C2
citations in comments). Remove the redundant hand-set cloak in `blinding_cloud_tests.rs`.

### WP4: Surveillance Mode (S; `sim_types`, `sim_core`, data; Package A)

Red tests P-14, P-15 and the Observer half of P-3, then `detection_radius_override` (`sim_types/src/commands.rs`,
validation in `catalog/modes.rs`), the stance sight per zerg-burrow D-1 if not on `main` yet, `collect_sights`, the
`surveillance` mode and ability on `stealth_eye_orb`.

### WP2: uneven strike intervals and the schema (M; `sim_types`, `sim_core`; Package B)

Red tests P-7 to P-9 (scratch weapons in `crates/sim_core/tests/strike_delay_tests.rs` or its successor), then
`StrikeIntervals`, `WeaponSpec::uneven_strike_intervals`, `interval_after`, `begin_strikes`/`advance_pending_strikes`,
the def and validation, the checksum field and schema; trace-identity probe (S-2); re-record for the schema only;
benchmark rows (S-4). No data row changes.

### WP3: the Thor analogue's stances and Smart Servos (S; data, tests; Package B)

Red tests P-10 to P-13 (`crates/sim_core/tests/thor_modes_tests.rs`, new), then D-4's row edits and D-5's upgrade
entry; `weapon_catalog_rules_tests.rs` gains the Javelin row and its delivery (`Missile`); `research_unlocks_tests.rs`
P-14 drops Smart Servos' Thor part from its deferred list; `catalog_reference_values_tests.rs` gains the new values with
their sources. The movement order rotation probe on P-12's world.

### WP5: card, looks and the matrix battle (S; `client`, `effects.ron`/`units.ron` effects blocks, matrix; Package B)

§10's card tests and weapon looks; the pre-registered battle of §8 (run once, record `expect`, S-7); the matrix and
harness against WP0's base (S-3).

### WP6: bookkeeping (XS; docs)

Evidence sections per WP; `DESIGN.md`: B-69 narrowed (permanent cloak, Surveillance Mode and the Thor's modes
shipped), B-68's Smart Servos row narrowed to its Hellion part, B-338 fixed, B-340/B-341 as filed; strike-delays plan
F-2 marked closed by this plan; this plan's `## As built`; `docs/plans/README.md` row → `Done`.

---

## 12. File ownership

| WP | Files |
|---|---|
| WP1 | `crates/sim_core/src/catalog.rs` (archetype and def), `crates/sim_core/src/catalog/validation.rs`, `crates/sim_core/src/entity.rs` (`stance_cloak`, writers), the creation paths WP1's census finds (`world.rs`, `production/*.rs`, `larva.rs`, `hangar/*.rs`, `scenario/*.rs`), `assets/catalog/units.ron` (two rows), `crates/sim_core/tests/permanent_cloak_tests.rs` (new), `crates/sim_core/tests/blinding_cloud_tests.rs` |
| WP4 | `crates/sim_types/src/commands.rs` (`UnitModeSpec`), `crates/sim_core/src/catalog/modes.rs`, `crates/sim_core/src/world/vision.rs`, `assets/catalog/units.ron` (`stealth_eye_orb`), `crates/sim_core/tests/surveillance_mode_tests.rs` (new) |
| WP2 | `crates/sim_types/src/weapon.rs`, `crates/sim_core/src/catalog.rs` (weapon def), `crates/sim_core/src/catalog/validation.rs`, `crates/sim_core/src/combat_resolution.rs`, `crates/sim_core/src/checksum.rs`, `crates/sim_core/src/checksum/encoding.rs`, goldens and pins, `crates/sim_fixtures` (sandbox constant), the strike tests |
| WP3 | `assets/catalog/units.ron` (`colossus_mech`), `assets/catalog/upgrades.ron` (`smart_servos`), `crates/sim_core/tests/thor_modes_tests.rs` (new), `weapon_catalog_rules_tests.rs`, `research_unlocks_tests.rs`, `catalog_reference_values_tests.rs` |
| WP5 | `crates/client/src/battle_hud/card.rs` (tests), `assets/catalog/units.ron` (effects blocks), `crates/sim_core/tests/fixtures/matchup_matrix.ron` |
| WP6 | `DESIGN.md`, `docs/evidence/2026-12-09-permanent-cloak-and-thor-modes.md`, `docs/plans/2026-11-23-strike-delays.md` (F-2 note), this plan, `docs/plans/README.md` |

---

## 13. Owner questions (filed)

- **Q0203** (`docs/questions/closed/0203-thor-observer-stance-media.md`): stance and transition clips for the Thor
  analogue's High Impact stance and the Observer analogue's Surveillance stance. Default: interim presentation (the
  units' own clips under the generic mode looks), no spend, until the owner's media pipeline (Q0174 (b), Q0196 (a)).
- **Q0204:** not needed; the number is released for the next plan.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Where it stays |
|---|---|---|---|
| F-1 | Cancelling a running Thor switch (5.0.14's Cancel button) | A cancel-a-channel command belongs with B-97 and plan `2026-12-08-control-spells`' `UnitOrder::CancelChannel`; when that lands, a mode channel may reuse it | B-341, B-97 |
| F-2 | The Hellion part of Smart Servos | No Hellbat analogue (Q0194) | B-68 |
| F-3 | The Archon analogue's merge from two DTs | No Archon Warp ability in the roster | B-69 |
| F-4 | The Observer's drawn height in Surveillance Mode (`Height 5`) | Presentation; no altitude per stance exists for air units | This plan |
| F-5 | Passive card buttons (permanently cloaked, detector) | The card shows no passives for any unit | Client backlog |
| F-6 | An area look for Explosive Payload's 0.5 splash | An art task; an impact look per missile reads clearly | Client backlog |
| F-7 | The deceleration into Surveillance Mode (`WaitUntilStopped 0`) | Minor; recorded | B-340 |

---

## 15. Risks

- **The Thor's anti-air changes in every client game.** Explosive Payload is weaker against single armoured or massive
  air and stronger against light groups; this is 5.0.14's default and the reason the switch exists. No scripted
  world has a Thor against air (§8).
- **A cloaked Observer and DT change client play at once:** a player without detection cannot fight them. That is the
  mechanic; the roster has detectors for every faction (Raven, Observer, Overseer analogues and the detector
  structures).
- **Creation-path census (WP1):** a missed path leaves a DT visible. P-1 covers the three common paths; the census
  is the guard for the rest and is recorded in the evidence.
- **Schema contention:** three plans claim 85; WP0 renumbers.

---

## 16. Proposed numbers (verified on `origin/main` `8d4daaec`; re-checked at WP0)

- Checksum schema: **85** provisional (82 on `main`; 83 `liberator-build`, 84 `kprime-land`; the bunker plan may claim
  85).
- Bug rows, filed in `DESIGN.md` §4 by this commit:
  - **B-338** — the Thor analogue acquires at 10.5 while its shipped anti-air weapon (High Impact Payload) reaches 11;
    5.0.14's `ThorAP` scans 11. Fixed by WP3 (D-4: the `high_impact` stance's scan override).
  - **B-339** (unsourced) — whether a permanently cloaked unit is concealed while it warps in. Default: from creation
    (D-2). Research item.
  - **B-340** — entering an immobile mode stops the unit at once; 5.0.14's Surveillance Mode morph does not wait to
    stop (`WaitUntilStopped 0`) and runs a 0.75 s `Mover` section. Minor.
  - **B-341** — the Thor's switches (`ThorAPMode`, `ThorNormalMode`: `Interruptible`, a Cancel button) cannot be
    cancelled; with B-97.
- Questions: **Q0203** filed; **Q0204** released.

---

## 17. Material (scratch, not committed)

- `~/scratch/combat_wp3_data/` (the data copy), `~/scratch/sc2-wiki/` (secondary).
- `~/scratch/cloak-thor-build/` for WP0's base and the packages' logs.

---

## As built

Built on branch `cloak-thor-build`, 2026-12-09 to 2026-12-10, from `main` `3d0121e5`; `burrow-build` merged at
`7c6153a8` (zerg-burrow WP0 and WP1, the stance sight WP4 builds on) and `spells-build` `e130e425` (`main` with
`kprime-land`'s schema 84 and control-spells' 85) at `cf47e2eb`. Evidence:
[`docs/evidence/2026-12-09-permanent-cloak-and-thor-modes.md`](../evidence/2026-12-09-permanent-cloak-and-thor-modes.md).

| WP | Commit | What |
|---|---|---|
| WP0 | `32af2157` | V-1 to V-6 settled (none contradicts §2); the schema step renumbered to **86**; B-338 to B-341 unchanged (evidence §1) |
| WP1 | `32af2157` | `UnitArchetype::permanently_cloaked`, `stance_cloak` at every cloak write, two typed load refusals, the two `units.ron` rows; P-1 to P-6 (evidence §2) |
| WP4 | `e21850a2` | `UnitModeSpec::detection_radius_override`, `Entity::stance_detection_radius`, `collect_sights`; the Observer analogue's `surveillance` mode and switch; P-14, P-15, P-3's Observer half (evidence §3) |
| WP2 | `c6ad157a` | `StrikeIntervals`, `WeaponSpec::uneven_strike_intervals`, `interval_after`; checksum schema 86; P-7 to P-9 (evidence §4) |
| WP3 | `46936795`, `a8469c32` | Explosive Payload as the Thor analogue's default, the `high_impact` mode and switch, Smart Servos' Thor part, B-338 fixed; P-10 to P-13 and the rotation probe; T-1's Explosive Payload digests (evidence §5) |
| WP5 | `e2a6aaf1` | The Thor analogue's looks, two card tests, matrix battle `43_cloaked_abductor_vs_4_marines` (evidence §6) |
| — | `cf47e2eb`, `18e9d536` | `spells-build` merged; goldens and pins re-recorded at schema 86 after the latency probe reproduced them at 85 (evidence §5.4) |
| WP6 | this commit | `DESIGN.md` (Abilities row, B-68 and B-69 narrowed, B-338 fixed), strike-delays F-2 closed, the index row, this section |

**Measured** (`RUN.sh`, base `3d0121e5` against `e2a6aaf1`; evidence §2.3, §6.2): the matrix is identical on every
battle but the new 43; 13 harness families are identical and `mirror` differs on exactly the 84 predicted Dark
Templar seeds; battle 14 is identical on 68 seeds; the largest callgrind rise is +0.216 %. Battle 43 meets its
pre-registered bar on all 20 seeds. No stop rule fired (S-1 to S-8).

**Deviations from this plan, recorded:**

- **§10, F-6 (splash look):** §10 says Explosive Payload's 0.5 splash gets no area look, but `effect_catalog_tests`
  requires every splash weapon to name one. The row names the shipped `flak_burst` (the Liberator analogue
  `sky_bastion`'s rocket burst), which `effect_subjects::splash_subjects` binds to the widest reach sharing it, so it
  draws at 0.5. No new effect, clip or art; F-6 (a look made for this splash) stays in the client backlog.
- **P-12 wording:** the researched switch draws over the authored range and scales the draw to 0 (the shipped
  channel rule), so the generator advances as without the research rather than not at all (evidence §5.1).
- **Smart Servos' deltas** are authored as the `f32` value of 4.4643 so the researched maximum is exactly 0
  (evidence §5.1).
- **Surveillance stance orders:** the Observer analogue's `surveillance` stance orders carry `attack: None`, not
  `ScanMove`, per the attack-orders D-1 catalog rule for an unarmed unit (evidence §3.1).

**Open after this plan:** B-339 (research), B-340 (minor), B-341 (a mode channel cannot be cancelled; with B-97).
**Pending:** the package gate; the index row moves to `Done` when it is green.
