# Blueprint: Bunker Garrison — passengers fire out of a structure carrier (B-309 F-A1)

This plan builds the last transport of B-309 that fires: StarCraft II 5.0.14's `BunkerTransport` on the Bunker
analogue `fortress_bunker_dome`. A Bunker holds four slots of its owner's Terran biological infantry (six with
Neosteel Armor), its passengers cannot be targeted, and they **fire out of it with +1 range**. Plan
[`2026-12-07-transport-unload-cadence`](2026-12-07-transport-unload-cadence.md) built the carrier machinery
(`TransportSpec`, structure carriers, the release of cargo on death, `UpgradeEffect::ModifyTransport`) and deferred
the Bunker (its §14 F-1, Amendment 1 A1.3 and A1.13 F-A1): a Bunker that only held units would misrepresent it
(charter §1.2). This plan adds what was missing: a **garrison** capability on the transport spec, the rule by which
a garrisoned passenger acquires and fires from where the Bunker stands, the Bunker's redirected Attack, Stop and Stim
commands, the one 5.0.14 effect that reaches cargo (Blinding Cloud), and the presentation of fire coming out of the
dome. On the way it fixes cargo size (**B-64**: the Ghost analogue, 3 supply, has 5.0.14 `CargoSize 2` and would
otherwise never fit a Bunker) and registers **B-334 to B-337**.

A full plan is required (charter §6): a new mechanic, a combat-rule change and work across `sim_types`, `sim_core`,
`client` and the catalog. No hashed field is added and the checksum format does not change (§6); no shipped world
garrisons or loads, so no battle, golden replay or pinned checksum is expected to move (§8).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-09 against `main` at
`8d4daaec` (checksum schema 82, `UnitOrder` tag 30 the last taken). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; B-64, B-334 to B-337 |
| Charter §3.3 / C5: no hardcoded identities; capabilities read from data | Standing rule | D-1, D-2 (the passenger rule is factions and attributes in data; the garrison is a spec field; no rule names a unit) |
| Charter §1.2: no fake media | Standing rule | D-11 (no new clip; the passengers' own weapon effects are drawn); Q0202 |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162 and owner 2026-11-20: no fitting to test sets; judge on principled properties | Followed: every value is 5.0.14 data or an existing rule | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Read; no matrix battle has a Bunker or a transport | §8 |
| Q0195 (closed, (a)): transport engine defaults U-4 to U-9 | Kept: period 0 empties a structure carrier in one tick (U-9); a passenger with no ground dies with the carrier (U-8) | D-9 |
| Q0052 (sanctioned deviations) | Read; nothing touches transports or garrisons | — |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187) | Read 2026-12-09; none touches this plan | — |
| Plans landing first: liberator-build (schema 83, `UnitOrder` tag 31 `SwitchMode`), kprime-land (schema 84) | This plan takes **no schema number and no order tag** (§6); it is built on their merged tree (§11 ordering) | §6, §11 |
| New owner questions | [Q0201](../questions/closed/0201-bunker-garrison-engine-details.md) (engine details of garrison fire), [Q0202](../questions/closed/0202-bunker-garrison-media.md) (media); the plan proceeds on their defaults | §13 |

---

## 1. Summary

- **Data.** `TransportSpec` gains a passenger rule by faction and attributes (5.0.14 `RequiresTerran` and the
  ability's `TargetFilters Biological`) and `garrison: Option<GarrisonSpec>` (5.0.14 `LoadCargoBehavior
  BunkerWeaponRangeBonus` and the Bunker's redirect abilities). Every unit row gains `cargo_size` (5.0.14
  `CargoSize`; B-64). The Bunker's row and Neosteel Armor's +2/+2 are data.
- **Firing.** A passenger of a garrison carrier stands at the carrier's centre (set when it boards), keeps its own
  radius, weapons, upgrades and statuses, gains the garrison's range bonus through the status fold every range
  reader already uses, and is to acquisition what an immobile unit is: it engages only what it reaches from where it
  stands and never chases. Melee weapons do not fire from inside. Passengers still cannot be seen, targeted, struck
  or splashed.
- **Commands.** Attack, Stop and Stim given to a garrison carrier are redirected to its passengers. The targeted Load
  on a structure carrier calls the unit in (B-335).
- **Effects.** A new effect node enumerates a carrier's passengers; Blinding Cloud over a Bunker reaches its cargo
  (B-334).
- **Death and unload** reuse what the transport plan built: everyone out in one tick, alive.
- **Presentation.** The passengers' own tracers and missiles leave from the dome's drawn rim toward the target; the
  struck-by and snapshot records name the Bunker. No new media (Q0202).
- **Determinism.** No new hashed field, no format change, no schema number; goldens must stay byte-identical.

---

## 2. What StarCraft II does

### 2.1 Sources

Data: StarCraft II 5.0.14.94342, the catalog-time copy in `~/scratch/combat_wp3_data/` (`core` AbilData from
`~/scratch/triage1207/data/core_AbilData.xml`). Chain `core → liberty → swarm → void → voidmulti`, as in the
transport plan §2.1. `liberty AbilData:N` is line N of that layer's file. Time: 1 Normal s = 25 / 1.4 = 17.857 ticks.

| # | Source | What it says |
|---|---|---|
| G1 | `liberty` AbilData:1454–1477 (`BunkerTransport`) | `Range 0` (:1456); `MaxCargoCount 4`, `MaxCargoSize 2`, `TotalCargoSpace 4` (:1457–1459); `LoadCargoBehavior BunkerWeaponRangeBonus` (:1460); `Load` face `BunkerLoad` (:1461); `UnloadAll` face `BunkerUnloadAll`, `ToSelection` (:1462–1464); `UnloadAt`, `UnloadUnit`, `LoadAll` hidden (:1465–1473); `LoadValidatorArray RequiresTerran` (:1474); `TargetFilters Biological,Visible;Ally,Neutral,Enemy,Dead,Hidden` (:1475): own, visible, biological units only. No `UnloadPeriod`, no `CargoDeath`, no `MaxUnloadRange`, no smart-command flags |
| G2 | `core` AbilData:1192–1212 (`CAbilTransport default="1"`) | `MaxUnloadRange 3`, `AllowSmartCmd 1`, `AllowPassengerSmartCmd 1`, `TargetSorts` `TSInterruptible`, `TSDistance`; no period, no `CargoDeath` |
| G3 | `liberty` BehaviorData:1087–1097 (`BunkerWeaponRangeBonus`, `CBehaviorBuff`, `InfoFlags Hidden`) | `Modification WeaponRange="1"` (:1090): +1 to every weapon's range; `AbilLinkEnableArray` `Stimpack`, `heal`, `stop`, `HoldFire` (:1091–1094): the only abilities cargo may use; `WeaponDisableArray FusionCutter` (:1095): the SCV's weapon does not fire |
| G4 | `liberty` WeaponData:195–201 (`FusionCutter`) | `Range 0.1`, `Options Melee 1`: the one melee weapon among units that may enter |
| G5 | `liberty` ValidatorData:1335–1339 (`RequiresTerran`) | `CValidatorUnitCompareField Race = Terr` |
| G6 | `swarm` AbilData:69–72; ValidatorData:901 (`IsNotHellionTank`); `void` UnitData:1079, :1087 | `swarm` adds `NotWidowMineTarget` and `IsNotHellionTank` to the Bunker's load validators; the Hellbat is `Biological` with `CargoSize 4`, so the type validator is what keeps it out |
| G7 | `liberty` UnitData:6140–6224 (`Bunker`) | `LifeMax 400` (:6147), `Radius 1.25` (:6154), `Sight 10` (:6184); `AbilArray` `BuildInProgress`, `BunkerTransport`, `SalvageShared`, `SalvageBunkerRefund`, `Rally`, `StimpackRedirect`, `StimpackMarauderRedirect`, `StopRedirect`, `AttackRedirect` (:6185–6193); card: Attack (row 0, col 4), Stop (0, 1), Stim (2, 0), Set Bunker Rally Point (1, 4), Load (2, 1), Unload All (2, 2), Salvage (2, 3) (:6197–6208) |
| G8 | `voidmulti` UnitData:157–174 (`Bunker`) | `AbilArray` index 2 becomes `SalvageEffect`, indices 3–7 `Rally`, the two Stim redirects, `StopRedirect`, `AttackRedirect`, index 8 removed; card button 7 `SalvageEffect,Execute` |
| G9 | `liberty` AbilData:3606–3611 (`AttackRedirect`), :3612–3618 (`StimpackRedirect`, `Requirements UseStimpack`), :3633–3638 (`StopRedirect`); `swarm` AbilData:470–472 | `CAbilRedirectTarget` / `CAbilRedirectInstant` passing `attack`, `Stimpack` and `stop` to the cargo, each `ToSelection`; `swarm` gives `AttackRedirect` `Alignment Negative` |
| G10 | `voidmulti` AbilData:1851–1862 (`SalvageEffect`, parent `Refund`); EffectData:2489–2499 (`SalvageCombatAB`, `SalvageCombatRB`) | Salvage applies and removes its behaviour only under `ValidatorArray HasNoCargo`: a Bunker with cargo cannot be salvaged |
| G11 | `voidmulti` UpgradeData:254–271 (`TerranBuildingArmor`, Neosteel Armor) | `Abil,BunkerTransport,MaxCargoCount` and `TotalCargoSpace` +2 (:265–266); the Command Center's +5 (built). `liberty` UpgradeData:886–887 (the Bunker's +2 armour, already `upgrades.ron`). `liberty` UpgradeData:964–971 (`NeosteelFrame`, the old +2) is not researchable in multiplayer: `voidmulti`'s Engineering Bay card (UnitData:530–543) shows only the building armour, Hi-Sec and infantry armour (**verify** that the removed index 12 is the Neosteel Frame button) |
| G12 | `voidmulti` ValidatorData:105–109 (`HasBunkerRangeBonus`), :838–851, :877–881; EffectData:348 | The Reaper's damage validates the target within 7 of the caster, or within **8** while the caster has `BunkerWeaponRangeBonus` |
| G13 | `swarm` EffectData:3–12, :249–258; ValidatorData:111–113 (`IsBunker`) | Blinding Cloud's switch sends a structure to `BlindingCloudStructureSet`, which applies the structure buff and `BlindingCloudTransportIterateTransport`, a `CEffectEnumTransport` validated `IsBunker` whose effect is `BlindingCloudAB` (the unit buff) on each passenger. The only other `CEffectEnumTransport` in the chain (`swarm` :842–846, `BuildingStasisIterateTransport`) belongs to a campaign ability |
| G14 | `liberty` UnitData CargoSize: SCV :4746 (1), Marine :4840 (1), Reaper :4913 (1), Ghost :5008 (2), Marauder :10983 (2); `voidmulti` UnitData:603 (Ghost `Food -3`) | The Ghost costs 3 supply but fills 2 cargo slots |
| G15 | SC2Mapster mirror `Data__Abilities__Transport`, `Data__Effects__Iterate_Transport` (`~/scratch/sc2-wiki/sc2mapster/pages/`, secondary) | Field meanings as in the transport plan S11, S22; the iterate-transport effect runs its effect on each unit in the target's cargo |
| G16 | starcraft-fandom mirror `Bunker` (secondary) | SC1 and SC2: occupants cannot be harmed by enemy fire, fire out with +1 range, emerge unharmed when it is destroyed; Marines and Marauders inside can Stim from the Bunker's card; a Ghost and a Marauder take two slots |

Not stated by any source read (Q0201, U-10 to U-14): where a passenger's range is measured from; whether cargo turns
to face its target; whom a unit struck by Bunker fire answers; what a redirected attack on an out-of-reach target
does; whether a loaded Bunker counts as a threat in target ranking.

### 2.2 The rules that follow

1. **Who boards.** Own, completed, visible units that are Terran and Biological (G1, G5), not on a type exclusion
   (G6), whose `CargoSize` ≤ 2 (G1), up to 4 slots and 4 passengers (G1), 6 and 6 with Neosteel Armor (G11). In our
   catalog: the SCV, Marine, Marauder, Reaper and Ghost analogues (`welder_drone`, `pulse_bot`, `shock_golem`,
   `jet_jumper`, `specter_android`; sizes 1, 1, 2, 1, 2 by G14).
2. **Loading** from touching (`Range 0`, G1), by right click (G2) or the card's targeted Load (G7).
3. **Fire.** While aboard, each passenger's weapons gain +1 range (G3) and fire out; the SCV's melee weapon does
   not (G3, G4). The Reaper's follow-up bound grows from 7 to 8 with it (G12).
4. **Protection.** Passengers are `Hidden`: no weapon, acquisition or search finds them (the project's `is_hidden`
   rule, plan `2026-11-24-hidden-harvesters`), except an effect that enumerates the cargo: Blinding Cloud (G13).
5. **Commands.** The Bunker passes Attack, Stop and Stim to its cargo (G7–G9); the cargo may use no other ability
   (G3).
6. **Unload.** Untargeted Unload All (G1), no period (U-9 of Q0195: everyone out in one tick), within 3 of the edge
   (G2, transport plan D-A7).
7. **Death.** No `CargoDeath` (G1): the occupants come out alive (G16; transport plan D-A10).
8. **Salvage** is refused while anyone is aboard (G10); Salvage is not modelled (B-336).

---

## 3. Diagnosis (on `main` `8d4daaec`, read from the code)

- `fortress_bunker_dome` (`structures.ron`, `structure_type_id` 105) has no `transport`; `neosteel_armor`
  (`upgrades.ron`) gives it only `ModifyUnitStat` armour +2.
- `TransportSpec` (`sim_types/src/transport.rs`) admits by `passenger_types` only (`accepts`); nothing reads a
  faction or attribute.
- A passenger's slots are its supply rounded up (`passenger_slots_of`, `transport/orders.rs`; B-64): the Ghost
  analogue (`specter_android`, supply 3) would fill 3 slots and be refused `PassengerTooLarge` by a Bunker.
- `load_transport_prevalidated` (`transport/mod.rs`) leaves the passenger's position where it boarded and clears its
  orders, targets and tracked turret target.
- `Entity::is_hidden` (loaded or housed) stops a unit's weapon (`steps_weapon`, `advance_pending_strikes`,
  `combat_resolution.rs`) and its acquisition (`acquires_for`, `target_acquisition.rs`); it keeps it out of the
  spatial hash, every weapon filter, effect search (`effects/filter.rs`), vision and the attack-presentation records.
- Range readers both go through the entity's status fold: `resolve_weapon` (`combat_resolution.rs`) and
  `entity_weapon_range` (`world/upgrade_stats.rs`) call `entity.status_modifiers().weapon_range(..)`; the fold
  (`effects/modifiers.rs`) is an unhashed cache refreshed whenever a status changes.
- Acquisition treats `entity.is_immobile` units as stationary (`decide_acquisition`, `without_candidate`,
  `decide_weapon_target`): they scan only what they reach and abandon attacks they cannot reach.
- `Entity::issue_order` returns `Ok(false)` for a loaded unit; no command reaches a passenger.
- `admit_load_unit`'s `pickup_refusal` refuses an immobile carrier with `NotACarrier`.
- The effect filter (`effects/filter.rs`) refuses hidden targets; no effect node reaches cargo. `ability_effects.ron`
  says so at `blinding_cloud_search` ("no bunker analogue exists").
- Retaliation (`apply_combat_retaliation_prevalidated`) treats a hidden attacker as invisible: no call for help, and
  an idle mobile victim flees from the attacker's stored position.
- Instant hit visuals start at `shot.origin` (the attacker's position) and name `StrikeEnds::attacker`; the snapshot
  and reveal records skip hidden attackers.
- `release_cargo_of_dead_carriers` and the period-0 unload (transport plan D-A8, D-A10) already do what a Bunker
  needs on death and unload.

---

## 4. Design decisions

### D-1. The data: passenger rule and garrison

In `sim_types/src/transport.rs`:

```rust
/// What a carrier's passengers do aboard it beyond riding (`StarCraft` II 5.0.14
/// `LoadCargoBehavior BunkerWeaponRangeBonus` and the Bunker's redirect abilities; plan
/// `2026-12-09-bunker-garrison` D-1). Distances are world units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GarrisonSpec {
    /// Added to every weapon's range of a passenger aboard (`Modification WeaponRange`).
    pub weapon_range_bonus: SimScalar,
    /// Whether a passenger's melee weapons fire from inside (`WeaponDisableArray`; the Bunker
    /// disables its one melee passenger weapon, `FusionCutter`).
    pub melee_weapons_fire: bool,
    /// Whether an attack order on the carrier passes to its passengers (`AttackRedirect`).
    pub redirect_attack: bool,
    /// Whether a stop order on the carrier passes to its passengers (`StopRedirect`).
    pub redirect_stop: bool,
    /// Whether a stim order on the carrier passes to its passengers (`StimpackRedirect`).
    pub redirect_stim: bool,
}
```

`TransportSpec` gains three fields:

```rust
/// Factions whose units may board (a `CValidatorUnitCompareField Race` load validator); empty
/// means any.
pub passenger_factions: Arc<[FactionId]>,
/// Attributes every passenger must have (the ability's `TargetFilters` required set); empty
/// means none required.
pub passenger_attributes: AttributeFlags,
/// What passengers do aboard; `None` for a carrier that only carries.
pub garrison: Option<GarrisonSpec>,
```

- `accepts(kind)` is replaced by `admits(kind, faction, attributes) -> bool`: the type list, the faction list and
  the attribute set all pass. It is the one predicate admission, the door, `LoadAll`, the morph check and the
  client's right-click rule call (charter §3.3: no caller names a unit).
- `passenger_factions` is authored as faction slugs and resolved at load (an unknown slug is a typed
  `CatalogError`, as `passenger_types` is); `passenger_attributes` is authored as attribute names, as
  `structures.ron` authors attributes.
- **Validation** (`catalog/transport_validation.rs`, typed errors): a garrison only on a **structure** carrier (the
  passenger's firing position is set once at boarding, D-3; 5.0.14 has no mobile garrison), `weapon_range_bonus ≥
  0`. Every existing rule stays.
- **Rows.** Every existing transport row gains `passenger_factions: []`, `passenger_attributes: []`, `garrison:
  None`, each cited to its 5.0.14 ability (S2, S3, S14, S17 of the transport plan). `fortress_bunker_dome` gains:

  ```ron
  transport: Some((
      cargo_space: 4, max_cargo_count: 4, max_cargo_size: 2,      // G1 :1457-1459
      load_range: 0.0,                                            // G1 Range 0, :1456
      max_unload_range: 3.0,                                      // G2 core default
      unload_period_ticks: 0,                                     // no UnloadPeriod (G1), Q0195 U-9
      cargo_death: false,                                         // no CargoDeath (G1)
      smart_load: true,                                           // G2 defaults, not overridden
      load_all_radius: None,                                      // LoadAll hidden, :1471-1473
      passenger_types: [],
      passenger_factions: ["automaton_directorate"],              // RequiresTerran, G5
      passenger_attributes: [Biological],                         // TargetFilters, :1475
      targeted_unload: false,                                     // UnloadAll shown, :1462
      garrison: Some((weapon_range_bonus: 1.0, melee_weapons_fire: false,
                      redirect_attack: true, redirect_stop: true, redirect_stim: true)),  // G3, G7-G9
  )),
  ```

- `upgrades.ron`, `neosteel_armor`: `ModifyTransport(target_slug: "fortress_bunker_dome", cargo_space_delta: 2,
  max_cargo_count_delta: 2)` (G11). The `transport_spec` query already applies it.

### D-2. Cargo size is data (B-64)

- Every unit row gains `cargo_size: u32`, the 5.0.14 `CargoSize` of its counterpart resolved through the chain
  (G14; the transport plan's census script extended). A unit whose counterpart sets none authors **0**, which means
  it cannot board: admission and the door refuse it with a new `GameCommandError::NotCargo { carrier, passenger }`
  (with its feed sentence), checked before the size rule.
- `passenger_slots` reads `cargo_size`; `passenger_slots_of` and the supply rule are removed. Catalog validation
  checks `cargo_size ≤ 8` (5.0.14's largest, the Thor and Ultralisk; **verify** in the census) and that no
  structure row has one.
- Values that change against today's rule (the census in WP1 lists all): the Ghost analogue 3 → 2, the Baneling
  analogue 1 → 2 (B-64's known case). WP1 stops on any unit that boards today and would author 0 (S-B2).

### D-3. Boarding a garrison: the firing position

- When a passenger boards a carrier whose effective spec has a garrison, `load_transport_prevalidated` also sets its
  `position` to the carrier's position (hashed state; no new field). The carrier is a structure (D-1 validation),
  so the position stays right for as long as it is aboard. Other carriers keep today's rule (the position is not
  read while hidden).
- Its heading, weapon phase, cooldown, statuses (Stim included) and upgrades are kept; a burst in progress ends at
  boarding, as today.
- The passenger's **garrison cache** `Entity::garrison: Option<GarrisonSpec>` is set at the boarding commit from the
  carrier's spec and cleared at the unload commit (both transactions in `transport/mod.rs`). It is a derived cache,
  like the status fold, **not hashed**: `validate_transport_links` checks that it equals what the carrier link and
  catalog give (a typed `TransportInvariant::Link` if not), so a stale cache is reported, never trusted silently.
- The status fold is refreshed at both commits (D-4).

### D-4. The range bonus is part of the status fold

- `StatusModifiers::of` folds the garrison cache with the statuses: `weapon_range_delta += weapon_range_bonus`
  (5.0.14 `Modification WeaponRange`, every weapon). Both range readers (`resolve_weapon`, `entity_weapon_range`)
  and therefore acquisition, the weapon step, the scan extent and the snapshot pick it up with no further change.
- Stacking with Blinding Cloud (−20 ranged, floor 0.1) follows the fold's existing sum-then-floor rule, as 5.0.14
  sums modifications of buffs on a unit.
- `StatusModifiers` gains `suppress_melee_weapons: bool` (from `!melee_weapons_fire`). `resolve_weapon` returns
  `None` for a melee weapon under it, and acquisition's `reaches_from_here` treats such a weapon as absent, so the
  SCV analogue aboard neither engages nor swings.
- A weapon's `followup_max_distance` grows by the same bonus while garrisoned (the Reaper analogue's 7 → 8, G12).
  Among units that may board, only the Reaper analogue has a follow-up bound, so the general rule reproduces 5.0.14
  exactly (D-r3).

### D-5. Who fires: a garrisoned passenger is an immobile attacker

- New `Entity::fires_from_cargo(&self) -> bool`: alive, loaded and `garrison.is_some()`.
- `steps_weapon` and `advance_pending_strikes` (`combat_resolution.rs`) and `acquires_for`
  (`target_acquisition.rs`) read `!is_hidden() || fires_from_cargo()` instead of `!is_hidden()`. Nothing else that
  reads `is_hidden` changes: the passenger is still never a candidate, target, splash victim or search result, and
  it still sees and detects nothing (the Bunker's sight 10 covers every passenger's reach, the longest 7 + radii,
  G7).
- Acquisition's stationary rule reads `stands_fast(entity) = entity.is_immobile || entity.fires_from_cargo()` where
  it reads `is_immobile` today (`decide_acquisition` twice, `without_candidate`, `decide_weapon_target`): a
  garrisoned passenger engages only targets its weapon reaches from the Bunker's centre, abandons an automatic or
  redirected attack it cannot reach, and never chases. Movement never steps it (it does not `take_part_in_movement`).
- Range and band are measured as for any unit: centre distance against weapon range + the passenger's radius + the
  target's radius (Q0201 U-10 default; **superseded by Amendment 1**: the owner chose option (b), the Bunker's edge). A Marine analogue (range 5 + 1, radius 0.375) aboard reaches a target whose
  edge is 6.375 from the Bunker's centre, 4.56 beyond the Bunker's 1.8125 engine radius.
- **Facing.** A garrisoned passenger turns toward its swing target at its own turn rate in the movement phase's
  standing-attacker facing step, which today skips units that do not take part in movement; the step admits
  `fires_from_cargo` units for **facing only** (Q0201 U-11 default; **verify** the helper's name after
  liberator-build's stance-view refactor, its WP3). The hull weapon's firing arc then applies unchanged.

### D-6. Redirected commands

- In `dispatch_command`, before routing, each recipient that is a carrier whose effective spec has a garrison is
  replaced for three orders by its live passengers, in boarding order:
  - `AttackTarget { target }` with `redirect_attack`: each passenger whose usable weapon (D-4) can attack the
    target's plane and attributes takes an explicit `AttackTarget`; a point-targeted attack or an attack-move is
    refused for the carrier with `NotCapable`, as for any unarmed structure (Q0201 U-13 default: the passengers
    then keep their own targets).
  - `Stop` with `redirect_stop`: each passenger's orders, target and weapon target are cleared (it re-acquires next
    tick).
  - `UseStim` with `redirect_stim`: each passenger with an unlocked overclock stims through `apply_world_overclock`
    (cost and duration unchanged; **verify** it applies to a loaded unit).
- Passenger orders go through a new `Entity::issue_cargo_order(order)`, admitted only while `fires_from_cargo`;
  `issue_order`'s loaded guard is unchanged for every other caller. The recipients of the rewritten command are
  computed into a retained buffer (`SimWorld::garrison_recipients`), so admission allocates nothing once warm.
- A redirected `AttackTarget` out of reach is abandoned at the next acquisition (D-5), so the passengers fall back to
  acquiring for themselves (Q0201 U-13 default).
- Admission outcome: `Accepted { recipients }` counts the passengers that took the order; none → the carrier's
  refusal (`NotCapable`), so the feed says why.

### D-7. Loading a structure carrier by the card (B-335)

- `admit_load_unit` (the carrier's targeted Load) admits an **immobile** carrier: instead of pursuing, it gives the
  passenger a non-queued `Load { carrier }`, as Load All's call-in does (transport plan D-A6), after the same
  admission (`passenger_refusal`, room). A mobile carrier keeps its pursuit. 5.0.14's `BunkerLoad` is the transport's
  `Load` command on a unit target (G1, G7).
- A passenger walking to a structure carrier approaches it as a worker approaches a depot (built, transport plan As
  built WP-A2) and boards at a gap of 0 (`Range 0`): touching the chamfered contour (**verify** that the approach's
  contact gap is ≤ 0 within the scalar tolerance; S-B3 if not).

### D-8. Effects that reach cargo (B-334)

- New effect node `EnumPassengers((child, require))` (5.0.14 `CEffectEnumTransport`): on its target carrier, if the
  target passes `require`, runs `child` on each live passenger in boarding order. The filter field `garrison:
  Only|Exclude|Include` joins the capability filters (`structures`, `spawns_larva`) and stands for 5.0.14's
  `IsBunker` validator (a carrier whose spec has a garrison).
- A target reached through `EnumPassengers` is exempt from the effect filter's hidden test for that child only (the
  enumeration is the one 5.0.14 path to `Hidden` cargo, G13); every other filter applies.
- `ability_effects.ron`, `blinding_cloud_search`: the structure branch becomes a set of the structure status and
  `EnumPassengers((require: Some((garrison: Only)), child: ApplyStatus((status: "blinding_cloud")))))`, each node
  cited (G13). The passengers' ranged weapons fall to the floor while the cloud refreshes them.
- The node is catalog data, not hashed; its walk reads the passengers through the inverse the transport code already
  derives (stable entity order, then boarding order) with a retained buffer.

### D-9. Damage, death and unload

- **Damage:** the Bunker is struck, splashed and searched like any structure; its passengers are not (rule 4).
- **Death:** unchanged code: `release_cargo_of_dead_carriers` sets every passenger down in the tick, in boarding
  order, around the dead structure's footprint (transport plan D-A10, As built); a passenger with no ground dies
  with it (Q0195 U-8). The unload commit clears each passenger's garrison cache and refreshes its fold.
- **Unload:** the untargeted Unload All of a period-0 structure carrier, unchanged (D-A8). The unload commit also ends
  a passenger's wind-up (weapon back to `Ready`, no cooldown charged) and a burst in progress; the cooldown is kept,
  as 5.0.14 keeps a weapon's cooldown through a transport.
- **Retaliation:** in `apply_combat_retaliation_prevalidated` and `apply_spell_responses`, an attacker that
  `fires_from_cargo` is replaced by its carrier: the victim flees from, and calls help against, the Bunker (Q0201
  U-12 default). Kill credit and the strike's source stay the passenger's.
- **Threat ranking:** unchanged; the Bunker has no weapon and does not threaten (Q0201 U-14 default). **Superseded by Amendment 1:** the owner chose U-14 (b), a loaded Bunker threatens.

### D-10. Admission rules that change

- `admits` (D-1) everywhere `accepts` was read; a passenger refused by faction or attribute gets the existing
  `PassengerNotAccepted`.
- A garrison carrier under construction admits nobody (built: `IncompleteEntity`).
- No morph and no Salvage exist for the Bunker analogue; when Salvage is built (B-336) it must refuse a carrier with
  cargo (G10).

### D-11. Presentation (client and render snapshot)

- **Shots.** For a shot whose attacker `fires_from_cargo`, the instant-hit and projectile visuals start at the
  carrier's drawn rim toward the target (the carrier's centre + the unit direction × its drawn radius, half the
  footprint, the convention of plan `2026-11-18-structure-radius` D-6), and `StrikeEnds::attacker` names the
  carrier, so the client anchors the shot on the dome it draws. The `EffectSource` stays the passenger's weapon, so
  the tracer, missile and impact are the passenger's own looks.
- **Records.** The attack snapshot and reveal (`record_attack_presentation`) take the carrier for a garrisoned
  attacker: a player struck from an unseen Bunker gets a snapshot of the Bunker.
- **Occupancy** is already published (`CarrierView::slots_used`, `capacity`); the card shows it as for every
  carrier.
- **No new media.** The Bunker keeps its Idle and Constructing clips; it gets no attack clip (Q0202). WP5 verifies
  that the client requests no attack clip for an entity named by `StrikeEnds::attacker` that has none (S-B5).

### D-12. The card (client)

5.0.14's card (G7): Attack (0, 4), Stop (0, 1), Stim (2, 0), Load (2, 1), Unload All (2, 2). The client's card
fills positions in order (transport plan As built WP-A4); for a selected garrison carrier it adds, after its existing
entries: **Attack** (targeted, unit targets only, `UnitOrder::AttackTarget`), **Stop**, **Stim** (shown while any
passenger has an unlocked overclock), **Load** (targeted on an own unit, `UnitOrder::LoadUnit`), and **Unload All**
(direct, while it holds anyone; built). The right-click rule (`context_order.rs`) uses `admits` and the
`smart_load` flag: a Marine analogue right-clicking an own Bunker with room boards. Rally (B-337) and Salvage
(B-336) are not shown.

### D-13. Alternatives considered

- **A status applied at boarding** (5.0.14's literal `LoadCargoBehavior`): statuses carry a positive duration and
  live in the hashed status table; an indefinite one would change the status machinery and the checksum format for
  one buff. The cache-plus-fold rule gives the same modifier through the same reader with no hashed state.
- **Measuring from the Bunker's edge** (the passenger takes the carrier's radius): it would give the Marine analogue
  6 + 1.8125 from the centre, a reach 5.0.14's +1 was not built for; kept as Q0201 U-10's option (b).
- **Syncing every passenger's position to its carrier each tick:** needed only for a mobile garrison, which 5.0.14
  does not have; validation forbids one instead.
- **A per-carrier list of firing passengers:** a second authority beside the passenger link; the cache is validated
  against the link instead.

---

## 5. What is published

- `CarrierView` unchanged; `capacity` reads the effective `cargo_space` (6 with Neosteel Armor).
- `CombatEventVisual` shapes unchanged; their `from` point and `ends.attacker` follow D-11 for garrison shots.
- No new event or feed sentence except `NotCargo` (D-2), which gets one feed line.

---

## 6. Determinism and checksum

- **No new hashed state.** The passenger's position (D-3) and its orders, targets and weapon state (D-5, D-6) are
  existing hashed fields. The garrison cache and the fold are derived caches, validated against the hashed carrier
  link (D-3). Catalog values (the spec fields, `cargo_size`, the effect node) are not hashed.
- **No format change, no schema number.** The provisional 85 named in the brief is **released**. If review during the
  build finds a field that must be hashed, that WP takes the next free number on its tree and re-records goldens for
  the schema only (S-B6 records it).
- **Goldens.** No golden script or pinned world loads a unit (transport plan §8, A1.8), and none has a Bunker with a
  transport today, so every golden checkpoint and pinned checksum must be **byte-identical** after every WP. This is
  the plan's strongest acceptance check (P-12); a moved checksum stops the build (S-B1).
- **Order independence:** boarding and unload commits are already ordered; redirects walk passengers in boarding
  order; `EnumPassengers` walks them in boarding order; the weapon phase walks entities in id order as today.
  Movement-order rotations 0, 1 and 7 give identical checksums on the worlds of P-2 to P-9.
- **Throughput:** `fires_from_cargo` is a field read; the fold adds one optional term. No benchmark scenario has a
  carrier. WP3 reports the `64x64, 400` row.
- **wasm / dependencies:** none new; no float enters state (`weapon_range_bonus` is a `SimScalar` from the loader's
  checked conversion).

---

## 7. Acceptance: principled properties (fixed before implementation)

Every property is a test in `crates/sim_core/tests/garrison_tests.rs` (new) unless another file is named. Worlds are
built through the public API on a flat map with the shipped catalog; no value is fitted.

| # | Property |
|---|---|
| P-1 | **Admission.** The five analogues of rule 1 board an own completed Bunker; a mechanical, another faction's, an enemy's and an incomplete-Bunker case are refused with their typed errors; a fifth slot is refused `CarrierFull`; with Neosteel Armor, six slots and six passengers fit (`CarrierView::capacity` 6) |
| P-2 | **Cargo size (B-64).** The Ghost analogue fills 2 slots, the Marauder analogue 2, the others 1; a unit authoring 0 is refused `NotCargo` by every carrier; unit tests in `transport/orders.rs` replace the supply rule's |
| P-3 | **Reach.** A garrisoned Marine analogue engages a standing enemy whose centre distance is exactly 5 + 1 + both radii and not one fixed-point step beyond; the same unit outside, at the same centre, does not engage at 5 + 1 + radii (range exactly +1) |
| P-4 | **Firing.** Over 200 ticks against a stationary dummy in reach, a garrisoned passenger deals the damage its weapon period predicts from its first swing (the facing turn included), equal to the same unit standing at the Bunker's centre with +1 range |
| P-5 | **Protection.** Enemies in range of the Bunker never target, strike or splash a passenger (a splash centred on the Bunker damages only the Bunker); a Blinding Cloud over the Bunker applies `blinding_cloud` to every passenger (B-334) and their ranged weapons fall to the floor until it expires |
| P-6 | **Immobile rule.** A passenger never leaves the Bunker's centre while aboard; an automatic attack it cannot reach is abandoned next acquisition; a redirected attack on an out-of-reach target is abandoned next acquisition and the passengers re-acquire |
| P-7 | **Melee.** The SCV analogue aboard never swings, with an enemy touching the Bunker |
| P-8 | **Redirects.** Attack on the Bunker → each armed passenger holds an explicit attack on that target; Stop clears them; Stim stims every passenger with the research and costs each its life; none reaches a passenger without the capability; a point attack on the Bunker is refused `NotCapable` |
| P-9 | **Death and unload.** A Bunker killed with four passengers sets all four down alive in its death tick around its footprint, their garrison caches cleared; Unload All sets all down in one tick; a passenger winding up at unload ends its swing with no cooldown charged and keeps a running cooldown |
| P-10 | **Retaliation.** A unit struck by a garrisoned passenger calls for help against the Bunker; an idle mobile victim flees from the Bunker's position |
| P-11 | **Follow-up bound.** The Reaper analogue's second strike lands on a target that moved to centre distance 7.5 while garrisoned and is lost at 7.5 outside (G12) |
| P-12 | **Determinism.** Every golden checkpoint and pinned checksum byte-identical (§6); rotations 0, 1, 7 identical on P-3 to P-10's worlds; the four builds agree (gate) |
| P-13 | **Cache invariant.** A test that corrupts a passenger's garrison cache gets a `TransportInvariant::Link` from `validate_transport_links` (unit test, `transport/tests.rs`) |
| P-14 | **No identities.** C5 passes; no rule names a unit or structure; `runtime_catalog_tests.rs` loads a catalog whose Bunker row is removed and one where a second structure has a garrison, with no code change |
| P-15 | **Catalog values.** `catalog_reference_values_tests.rs` pins the Bunker's spec, Neosteel Armor's +2/+2 and the five cargo sizes to G1, G11, G14 |
| P-16 | **Client.** The card of a selected garrisoned Bunker shows Attack, Stop, Stim, Load, Unload All in that order after its existing entries (unit test, `card.rs`); a Marine analogue's right click on an own Bunker with room orders `Load` (`context_order.rs` unit test); a garrison shot's visual starts on the dome's drawn rim and names the Bunker (sim_core unit test, `combat_resolution.rs`) |

---

## 8. Worlds that move (predicted)

None. A static probe at WP0 (`~/scratch/bunker-plan/probe.sh`) re-confirms on the merged base that no scenario,
golden script, matrix battle, horizon harness world or benchmark spawns `fortress_bunker_dome`, issues a load, or
has a unit whose cargo size changes aboard a carrier. If a world moves anyway, the build stops (S-B1); a genuine
5.0.14 change that moves a matrix battle is restated with a trace under Q0190 (a).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-B1 | Any golden checkpoint or pinned checksum moves | Stop; find the cause; it is a bug of the build unless a hashed field was deliberately added (S-B6) |
| S-B2 | The cargo-size census finds a unit that can board today and has no 5.0.14 `CargoSize` | Stop WP1; propose the value as an owner question |
| S-B3 | A passenger walking to the Bunker cannot board at `load_range 0` | Stop; record the measured gap; do not raise the range (it is data) |
| S-B4 | A passenger fires through a carrier that is incomplete, dead or not a garrison | Stop; the cache or its validation is wrong |
| S-B5 | The client requests an attack clip for the Bunker, or draws anything for it that is not existing media | Stop WP5 (charter §1.2); fix the request, never add a stand-in |
| S-B6 | A WP needs a hashed field after all | Take the next free schema number on its tree, re-record goldens for the schema only with the trace-identity probe, record it in As built |
| S-B7 | Liberator-build's or kprime-land's merge changes the acquisition, facing or weapon-step functions D-5 names beyond a rename | Re-read them and amend D-5 before WP3 |
| S-B8 | A source read during the build contradicts a Q0201 default | Stop; the orchestrator amends Q0201 |

---

## 10. Client consequences

- Card entries for a garrison carrier (D-12), the right-click rule (D-12), the feed line for `NotCargo`.
- Shot visuals already read `from` and `ends`; nothing changes in the client's shot drawing if D-11 is honoured in
  the simulation. WP5 checks the anchoring on a capture (GPU lock per command).
- The skirmish AI is untouched: it builds no Bunker today (WP0 probe confirms).

---

## 11. Work packages (commit order)

**Ordering.** liberator-build (schema 83, `SwitchMode` tag 31) and kprime-land (schema 84) land first. Both touch
files this plan changes (`target_acquisition.rs`, `combat_resolution.rs`, `world/commands.rs`, `world/vision.rs`,
the stance-view refactor of the motion fields). WP0 starts only once both are merged into `main`, branches from that
`main`, and re-reads the functions D-5 and D-6 name (S-B7). This plan takes no schema number, so their numbers do not
shift it, and none of its WPs can shift theirs.

### WP0: records, research and base (XS; docs and scratch)
- Register B-334 to B-337 in `DESIGN.md` §4 (§15) and restate B-64 and B-309 (the Bunker now planned here).
- Run the probe of §8 and the cargo-size census (`~/scratch/bunker-plan/census.sh`, the transport plan's probe
  extended with `CargoSize` through the chain); record both in the evidence file.
- Verify the **verify** items of D-5 (facing helper), D-6 (overclock on a loaded unit), D-7 (contact gap) and G11.

### WP1: cargo size (S; `sim_types`, `sim_core`, data; B-64)
- `cargo_size` on every unit row (D-2), `NotCargo`, `passenger_slots` reads it; P-2; `catalog_reference_values_tests`
  for the five sizes.

### WP2: the spec and the Bunker row (M; `sim_types`, `sim_core`, `client` compile, data)
- `GarrisonSpec`, the three `TransportSpec` fields, `admits`, validation, every row migrated, the Bunker row and
  Neosteel Armor's delta (D-1, D-10); `LoadUnit` for structure carriers (D-7, B-335). P-1, P-14, P-15.
- The Bunker now holds units; passengers do not fire yet. This WP and WP3 merge together (the orchestrator merges
  the package after WP4), so `main` never has a Bunker that only holds (charter §1.2).

### WP3: garrison fire (L; `sim_core`)
- D-3 (position, cache, validation), D-4 (fold, melee, follow-up), D-5 (stepping, acquisition, facing), D-9 (unload
  wind-up, retaliation). P-3, P-4, P-6, P-7, P-9 to P-13; rotations; the throughput row.

### WP4: redirects and cargo effects (M; `sim_types`, `sim_core`, data)
- D-6 (redirects), D-8 (`EnumPassengers`, the filter field, Blinding Cloud's data; B-334). P-5, P-8.

### WP5: presentation and card (M; `sim_core` presentation, `client`)
- D-11, D-12, the feed line. P-16; one capture of a garrisoned Bunker firing (GPU lock, `~/scratch/bunker-build/`).

### WP6: bookkeeping (XS; docs)
- As built, `DESIGN.md` (B-309 fixed for the Bunker, B-64 fixed, B-334 and B-335 fixed, the Transport row), this
  plan's README row, evidence.

Each building agent finishes with `git merge origin/main`, `cargo gate quick` and the targeted tests its WP names,
commits, and hands back; a verifier runs `cargo gate package` once on the package's final tree (Q0061).

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/transport.rs` (`GarrisonSpec`, fields, `admits`), `effects.rs` (`EnumPassengers`, filter field), `lib.rs` | 2, 4 | D-1, D-8 |
| `crates/sim_core/src/catalog.rs` (unit and structure rows), `catalog/transport_validation.rs`, the catalog error enum | 1, 2 | D-1, D-2 |
| `crates/sim_core/src/transport/mod.rs` (commits, cache, validation), `transport/orders.rs` (`admits`, slots, `LoadUnit`), `transport/tests.rs` | 1, 2, 3 | D-2, D-3, D-7, D-9 |
| `crates/sim_core/src/entity.rs` (`garrison`, `fires_from_cargo`, `issue_cargo_order`) | 3, 4 | D-3, D-5, D-6 |
| `crates/sim_core/src/effects/modifiers.rs`, the fold's refresh, `effects/filter.rs`, the effect node's runner | 3, 4 | D-4, D-8 |
| `crates/sim_core/src/combat_resolution.rs`, `target_acquisition.rs`, the movement phase's facing step | 3, 5 | D-4, D-5, D-9, D-11 |
| `crates/sim_core/src/world/commands.rs` | 4 | D-6 |
| `crates/sim_core/src/economy` error and feed (`NotCargo`) | 1 | D-2 |
| `assets/catalog/units.ron` (`cargo_size`, transport rows), `structures.ron`, `upgrades.ron`, `ability_effects.ron` | 1, 2, 4 | data |
| `crates/sim_core/tests/garrison_tests.rs` (new), `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, `structure_transport_tests.rs` | 1–4 | §7 |
| `crates/gate/suites.ron` (the `transport` rule gains `garrison_tests` and the effect files) | 3 | path rule |
| `crates/client/src/battle_hud/card.rs`, `battle_input/context_order.rs`, `battle_pipeline/status.rs` (feed) | 5 | D-12 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, `docs/evidence/2026-12-09-bunker-garrison.md` | 0, 6 | records |

---

## 13. Owner questions (filed)

- **[Q0201](../questions/closed/0201-bunker-garrison-engine-details.md): five engine details of garrison fire that no
  data field states** (U-10 to U-14). Blocking: no; each default is one rule with its own test.
  - U-10: range measured from the passenger at the Bunker's centre with its own radius (default), or from the
    Bunker's edge.
  - U-11: cargo turns to face its target at its own rate (default), or fires in any direction.
  - U-12: a unit hit by Bunker fire answers the Bunker (default), or nothing.
  - U-13: a Bunker attack on something out of reach is dropped and the passengers pick their own targets (default).
  - U-14: a loaded Bunker does not rank as a threat (default: it has no weapon).
- **[Q0202](../questions/closed/0202-bunker-garrison-media.md): an attack clip for the Bunker analogue?** Blocking: no.
  Default: no new media; the passengers' tracers and missiles leave the dome's rim.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-B1 | Salvage (`SalvageEffect`, refund, refused with cargo) | Not modelled for any structure; B-336 | A Salvage plan, which must honour G10 |
| F-B2 | The Bunker's rally (`Rally1`, units set down walk to it) | A carrier rally is a new rule for the unload; the card leaves it out; B-337 | A small amendment to this plan |
| F-B3 | `HoldFire` and `heal` among cargo abilities (G3) | No Hold Fire command and no Medic analogue exist | Their own plans |
| F-B4 | `IsNotHellionTank`, `NotWidowMineTarget` load validators (G6) | No Hellbat analogue; Widow Mine targeting not modelled | A Hellbat or Widow Mine plan adds a type exclusion field |
| F-B5 | `BuildingStasisIterateTransport` (G13) | Campaign ability | Never in 5.0.14 multiplayer |
| F-B6 | The Nydus Network and Worm (B-309 F-A2) | A per-player hold | Its own plan |
| F-B7 | `AttackRedirect` on a point (attack-move for cargo) | 5.0.14's redirect is unit-targeted on the card; Q0201 U-13 | Q0201 answer |
| D-r1 | Garrison cache + status fold instead of a timed status | §4 D-13 | — |
| D-r2 | Melee weapons silenced by a general flag instead of a weapon list | Our weapons have no slugs; the only melee passenger weapon in the chain is `FusionCutter` (G3, G4) | A weapon-slug plan |
| D-r3 | The follow-up bound grows by the bonus for every weapon | Only the Reaper analogue among possible passengers has one (G12) | — |
| D-r4 | A garrison only on a structure | 5.0.14 has no mobile garrison; keeps D-3's position fixed | A mobile garrison would need a per-tick position sync |

---

## 15. Bug rows (registered by WP0)

| ID | Deviation | Fixed by |
|---|---|---|
| B-334 | Blinding Cloud over a garrisoned Bunker does not reach its passengers (5.0.14 `BlindingCloudTransportIterateTransport`, `swarm` EffectData:3–12); no effect node reaches cargo | WP4 (D-8) |
| B-335 | The carrier's targeted Load (`LoadUnit`) refuses an immobile carrier; 5.0.14's Bunker card loads a chosen unit (`BunkerTransport,Load`, `liberty` UnitData:6202) | WP2 (D-7) |
| B-336 | Salvage is not modelled (the Bunker's `SalvageEffect`, `voidmulti` AbilData:1851–1862, refused with cargo by `HasNoCargo`, EffectData:2489–2499) | Open, F-B1 |
| B-337 | The Bunker's rally (`Rally,Rally1`, `liberty` UnitData:6201) is not modelled: units it sets down stay where they land | Open, F-B2 |
| B-64 (restated) | Cargo size equals supply: the Baneling analogue 1 where 5.0.14 says 2, and the Ghost analogue 3 where 5.0.14 says 2 (`liberty` UnitData:5008, `voidmulti` :603) | WP1 (D-2) |

---

## 16. Risks

- **Liberator-build's acquisition and stance changes** may move the code D-5 edits (S-B7); WP0 re-reads it.
- **The facing step** is the one movement-phase edit; it admits garrisoned units for facing only and must not let them
  into collision, steering or locomotion (P-6 checks the position never changes).
- **The garrison cache** is a second statement of the carrier link; its validation (P-13) is what keeps it honest.
- **Cargo sizes** touch every unit row; the census and S-B2 guard against a unit silently losing the ability to
  board.
- **Ranking interplay:** with no threat from the Bunker, a mixed enemy force may prefer other targets over a Bunker
  firing at it, as 5.0.14's data say; if the owner answers U-14 otherwise, it is one rule in the threat test.

---

## 17. Material (scratch, not committed)

- `~/scratch/bunker-plan/`: planning notes; WP0 adds `probe.sh`, `census.sh` and their outputs.
- `~/scratch/bunker-build/`: build logs and the WP5 capture.

## Amendment 1 (orchestrator, 2026-12-09): the owner's answers to Q0201 and Q0202

The owner answered Q0201 (`docs/questions/closed/0201-bunker-garrison-engine-details.md`): U-10 and U-14 take option
(b) to match 5.0.14; U-11, U-12 and U-13 keep their defaults. Q0202 (a): no paid media. This amendment changes D-5 and
D-9's threat line; everything else stands.

- **A1.1 Range from the Bunker's edge (U-10 (b)).** A garrisoned passenger's reach is measured as if its body were
  the carrier's: centre distance from the Bunker's centre against weapon range + the garrison's range bonus + the
  **carrier's** radius + the target's radius. A Marine analogue (5 + 1) aboard a Bunker of radius 1.8125 reaches a
  target whose edge is 7.8125 from the Bunker's centre. The passenger's own radius is not used while it fires from
  cargo. The same radius serves every reader of a fire-from-cargo unit's reach: acquisition's stationary rule
  (`stands_fast`), the weapon band, the swing's range check and the follow-up bound (the Reaper analogue's 7 → 8
  bound is measured the same way). One helper returns that radius (`fires_from_cargo` → the carrier's radius), so
  no reader computes it by hand. §14's out-of-scope line "Measuring from the Bunker's edge" is withdrawn.
- **A1.2 A loaded Bunker threatens (U-14 (b)).** In enemy target priority, a Bunker carrying at least one passenger
  that `fires_from_cargo` ranks as a threat, as an armed unit does. An empty Bunker, or one whose passengers cannot
  fire out (melee only), does not. The test reads the carrier's cargo at ranking time; no new hashed state.
- **A1.3 Tests.** WP3's range property (P- rows on reach) is restated to the edge: a target at 7.8125 − ε from the
  centre is engaged and one at 7.8125 + ε is not, for the Marine analogue. WP4 adds the threat rows: a loaded Bunker
  outranks an unarmed structure for an enemy choosing among them; an empty one does not; a Bunker holding only an
  SCV analogue does not.
- **A1.4 Media (Q0202 (a)).** Unchanged from §10: each passenger's own tracer or missile leaves the dome's rim; no
  new clip.


## Amendment 2 (orchestrator, 2026-12-09): WP0's findings and S-B2

- **A2.1 S-B2 (Broodling and Larva analogues).** 5.0.14 gives neither a `CargoSize`, so neither can be loaded; the
  charter's rule (§8: mechanics follow 5.0.14) settles it with no owner question. WP1 builds D-2's default:
  `cargo_size: 0` for `brood_mite` and `grove_larva`, refused with `GameCommandError::NotCargo`. The old supply rule
  that let the Broodling analogue board was a deviation, now fixed with B-64.
- **A2.2 D-5's facing bullet is replaced.** There is no standing-attacker facing step in the movement phase: the
  weapon step turns the hull (`hull_aimed_by_weapon`). WP3 lets that step turn a `fires_from_cargo` passenger at its
  own turn rate (Q0201 U-11 default) and does not touch the movement phase.
- **A2.3 D-6's Stim note.** `apply_world_overclock` returns early for hidden units today, so a loaded unit cannot
  Stim. WP4 admits a `fires_from_cargo` passenger there; the redirect test covers it.
- **A2.4 D-7's outline.** The Bunker footprint's farthest point is 1.803 from its centre, under the boarding radius
  1.8125: a unit touching the Bunker boards at range 0. WP2 still walks the footprint (S-B3).

## As built (branch `bunker-build`, before the package gate)

Built WP0 to WP6 on `bunker-build`: WP0 and WP1 (earlier commits), WP2 and WP3 `d80eef54`, WP4 and WP5's
simulation `cde0e0c4`, WP5's client `19c6193f`, WP6 this record. Evidence: [`2026-12-09-bunker-garrison`](../evidence/2026-12-09-bunker-garrison.md)
§1 to §6. No hashed field was added (S-B6 did not fire); the checksum schema stays at `main`'s. Differences from
the text above, each recorded in the evidence:

- **D-5 facing** follows Amendment 2 A2.2 (the weapon step's `hull_aimed_by_weapon`), not the movement phase.
- **D-6 refusal.** A redirect that no passenger takes, with no other recipient named, is refused with the new
  `GameCommandError::NoCapablePassenger(carrier)` (5.0.14's `NotCapable` is a task event here, not a command
  error). `Entity::can_attack` reads `weapon_usable`, so the SCV analogue aboard takes no attack.
- **A1.2 threat** is a per-tick list of carriers whose cargo fires, built while acquisition fills the spatial
  grid, with the attributes the cargo's usable weapons target per plane; a carrier threatens a chooser its
  cargo can target. A1.3's unarmed structure in the tests is a second, empty Bunker (equal priority).
- **D-8** adds `CatalogError::NestedEnumPassengers` (one passenger buffer, as `NestedSearch` keeps one search
  buffer). `effect_tree_allocation_tests` records 256 stack frames (the catalog parse of the deeper tree
  records 162).
- **D-11** records the carrier for the attack reveal as well as the snapshot; `launch_projectile`'s mover
  choice reads `firing_radius` (A1.1).
- **D-12** publishes `CarrierView::cargo_stim` for the Stim entry and adds `CommandMode::LoadUnit` for the
  targeted Load; a garrison entry is left out when another selected unit already shows the command. Client
  admission sends `LoadUnit` to a structure carrier (B-335) and a right click's `Load` only to a unit the
  carrier `admits`.
- **WP5 capture** is the ignored review test `garrison_review_gpu_tests` (no assertion on pixels; the
  simulation's claims are `garrison_tests`).

Fixed: B-64 (WP1), B-309 for the Bunker, B-334, B-335. Open: B-336 (Salvage, F-B1), B-337 (the Bunker's rally,
F-B2), B-309 for the Nydus Network and Worm (F-A2).
