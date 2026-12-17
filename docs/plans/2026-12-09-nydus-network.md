# Blueprint: Nydus Network and Nydus Worm — a per-player shared hold with summoned exits (B-309 F-A2)

This plan builds the last transport of B-309: StarCraft II 5.0.14's `NydusCanalTransport` on the Nydus Network
analogue `subterranean_network_dome` and `NydusWormTransport` on a new Nydus Worm analogue, summoned by the Network
anywhere its owner can see. Every Network and Worm of a player is an **exit** of one **shared hold** (5.0.14 flag
`PlayerHold`): a unit that walks into one exit can leave by any other, passengers leave one every 0.5 Normal s after
a 0.5 s delay, they board one every 0.25 s per exit, and they die only when the player's **last** exit dies.

Plan [`2026-12-07-transport-unload-cadence`](2026-12-07-transport-unload-cadence.md) built the carrier machinery
(`TransportSpec`, structure carriers, load order, self-targeted unload streams, the release of cargo on death) and
deferred the Nydus (its §14 F-1, Amendment 1 A1.3 and A1.13 F-A2) because a hold shared across structures is a
subsystem of its own. Plan [`2026-12-09-bunker-garrison`](2026-12-09-bunker-garrison.md) lands first and supplies
`cargo_size` (B-64) and the immobile carrier's targeted Load (B-335); this plan builds on both.

A full plan is required (charter §6): a new mechanic (a hold shared across entities), a new structure, a summon, new
hashed state and a checksum schema bump, across `sim_types`, `sim_core`, `client` and the catalog. No shipped world has
a Nydus, loads or unloads, so no battle, golden trace or pinned checksum except the schema re-record is expected to
move (§8).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-09 against `main` at
`3d0121e5` (checksum schema 83, `UnitOrder` tag 31 the last taken; the bunker plan not yet built). Code is read from
that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; B-346, B-347 |
| Charter §3.3 / C5: no hardcoded identities; capabilities read from data | Standing rule | D-1 (the hold is a slug in data, shared by the specs that name it; no rule names a unit or structure) |
| Charter §1.2: no fake media | Standing rule | D-12 (no clip is drawn that does not exist); Q0206 |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162 and owner 2026-11-20: no fitting to test sets; judge on principled properties | Followed: every value is 5.0.14 data or an existing rule | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Read; no matrix battle has a Nydus or a transport | §8 |
| Q0195 (closed, (a)): transport engine defaults U-4 to U-9 | Kept: load order out, `Stop` ends a stream, a passenger with no ground at a release dies (U-8) | D-4, D-6 |
| Q0173 (answered (a)): Swarm media is generated under the `asset_baker` rules; Q0182: Swarm stays unplayable until it exists | Followed: the Worm row carries prompts and no clip; this plan generates nothing | D-12, Q0206 |
| Q0052 (sanctioned deviations) | Read; nothing touches transports or the Nydus | — |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0201, 0202, 0203) | Read 2026-12-09; only 0173 touches this plan (media) | D-12 |
| Plans landing first: bunker-garrison (cargo size, `admits`, B-335; no schema), cloak/Thor (schema 86), spells (85), K′ (84), liberator (83, merged) | This plan takes **schema 87 provisionally** and renumbers at WP0; it needs **no new order tag** (§6) | §6, §11 |
| New owner questions | [Q0205](../questions/open/0205-nydus-engine-details.md) (engine details U-15 to U-20), [Q0206](../questions/open/0206-nydus-worm-media.md) (media); the plan proceeds on their defaults | §13 |

---

## 1. Summary

- **Data.** `TransportSpec` gains `hold: Option<HoldId>` (5.0.14 `PlayerHold`, keyed by the ability set `ULdS` the
  two Nydus abilities share), `load_period_ticks` (`LoadPeriod`) and `initial_unload_delay_ticks`
  (`InitialUnloadDelay`). The Network row gains its transport and rally and a **Summon Nydus Worm** ability (a
  `PlaceStructure` with a cost and a cooldown); a new Worm row (`tunnel_maw_dome`, provisional) carries the same
  transport, a creep source, a rally, full life from its first tick, +2 armour while it emerges, no cancel and an
  alert to opponents when it emerges.
- **Shared hold.** Exits of one hold are the owner's live entities whose spec names that hold. A passenger is linked
  to the exit it entered; **membership, capacity and load order are the hold's**: any completed exit sets down the
  hold's passengers in boarding order. When an exit dies its passengers are re-linked to a surviving exit of the
  hold, and die (`CargoDeath`) only when none survives.
- **Cadence.** An exit boards at most one passenger per `load_period_ticks` (4 ticks); an Unload All waits
  `initial_unload_delay_ticks` (9) and then sets one down per `unload_period_ticks` (9), within 4 of the exit's edge.
  An Unload All empties only the passengers aboard when it was given.
- **Rally.** A passenger set down by a structure carrier with a rally takes the carrier's rally route, as a unit it
  produces would (also closes the bunker plan's B-337 when the Bunker row gains its rally).
- **Summon.** The Worm is laid by the Network's ability anywhere on the map that its owner sees, pays 75/75, emerges
  for 357 ticks with full life and armour 3, cannot be cancelled, and alerts every opponent when it completes. It is
  **not invulnerable**: 5.0.14 defines `NydusWormInvuln` but no unit carries it (§2.2 rule 9).
- **Determinism.** Two hashed fields (`Entity::load_cooldown`, `UnloadHere::boarded_before`); schema 87
  provisional; goldens re-recorded for the schema only after a trace-identity probe.
- **No new media.** The Worm row has prompts for Idle and Constructing and no clip; Q0206.

---

## 2. What StarCraft II does

### 2.1 Sources

Data: StarCraft II 5.0.14.94342, the catalog-time copy in `~/scratch/combat_wp3_data/` (`core` AbilData from
`~/scratch/triage1207/data/core_AbilData.xml`; footprints from `~/scratch/footprint-flags/dl-footprint/`). Chain
`core → liberty → swarm → void → voidmulti`, as in the transport plan §2.1; `balancemulti` is not in it. `liberty
AbilData:N` is line N of that layer's file. Time: 1 Normal s = 25 / 1.4 = 17.857 ticks, whole-tick periods rounded
half up (S-5 of the deviation-fixes plan).

| # | Source | What it says |
|---|---|---|
| N1 | `liberty` AbilData:3022–3049 (`NydusCanalTransport`, the Network's) | `MaxCargoCount 255`, `MaxCargoSize 8`, `TotalCargoSpace 1020` (:3024–3026); `InitialUnloadDelay 0.5` (:3027), `LoadPeriod 0.25` (:3028), `UnloadPeriod 0.5` (:3029); `Load` face `NydusCanalLoad`; `UnloadAll` face `NydusCanalUnloadAll`, `ToSelection` (:3030–3033); `UnloadAt`, `UnloadUnit`, `LoadAll` hidden (:3034–3042); `LoadValidatorArray NotSpawnling` (:3043); `CargoDeath 1` (:3044), **`PlayerHold 1`** (:3045), `ShowCargoSize 0`; `AbilSetId ULdS` (:3047); `Range 0.5` (:3048) |
| N2 | `swarm` AbilData:182–184 | `NydusCanalTransport` gains `LoadValidatorArray NotWidowMineTarget` |
| N3 | `void` AbilData:707–742 (`NydusWormTransport`, the Worm's); `void` UnitData:1917–1923 | A second ability with N1's values field for field (`AbilSetId ULdS` :715, `CargoDeath`, `PlayerHold` :731, `Range 0.5` :733, 255/8/1020, 0.5/0.25/0.5, `NotSpawnling` and `NotWidowMineTarget` :740–741); the Worm's `AbilArray` index 2 becomes it, card Load (2, 0) and Unload All (2, 1) |
| N4 | `voidmulti` AbilData:798–811 | Both abilities: `MaxUnloadRange 4`; `UnloadCargoEffect PurificationNovaTargettedCasterRB` (the Disruptor nova removal, transport plan F-5); the faster periods are commented out (:800–802, :807–809) |
| N5 | `core` AbilData:1192–1212 (`CAbilTransport default="1"`) | `AllowSmartCmd 1`, `AllowPassengerSmartCmd 1` (not overridden by N1 or N3), `TargetFilters Visible;Ally,Neutral,Enemy,Buried,Dead,Hidden` (own units only), `TargetSorts` |
| N6 | `liberty` UnitData:9885–9953 (`NydusNetwork`); `voidmulti` UnitData:1112–1124 | 850 life, armour 1, `Radius 1.5`, sight 9, `Footprint3x3CreepContour` (already our row); `AbilArray` `stop`, `Rally`, `BuildInProgress`, `NydusCanalTransport`, `BuildNydusCanal` (:9929–9933); card Summon Nydus Worm (2, 0), Load (2, 1), Unload All (2, 2), Set Rally Point (1, 4), Stop (0, 1) (:9937–9943); `voidmulti` moves Load and Unload All to columns 0 and 1 and adds the passive `NydusWormIncreasedArmorPassive` (2, 2); `voidmulti` sets `Vespene 150` (costs 200/150 less the Drone's 50 = our row's 150/150) |
| N7 | `liberty` AbilData:3799–3807 (`BuildNydusCanal`); `swarm` :774–784; `void` :141–148; `voidmulti` :90–94 | `Range 500` (:3801); `Build1` `NydusCanal`, `Time 20` (:3802), `Requirements HaveNydusNetwork`; `Cancelable 0` (:3805); `EffectArray Start NydusAlertDummy`; `swarm` adds Build2/Build3 (the campaign Attacker and Creeper), which `void` empties; **`voidmulti` `Build1` `Cooldown TimeUse 20`** |
| N8 | `liberty` AbilData:764–769 (`BuildinProgressNydusCanal`) | `Cancelable 0`; **`VitalStartFactor Life 1`**, `Shields 1`: the Worm starts its emergence with full life |
| N9 | `liberty` UnitData:9135–9200 (`NydusCanal`, the Worm); `swarm` UnitData:1739–1742; `voidmulti` UnitData:1098–1111 | `LifeArmor 1`, `LifeRegenRate 0.2734`, `AttackTargetPriority 11`, `Radius 1`, `Footprint`/`PlacementFootprint` `Footprint3x3IgnoreCreepContour`, Armored, Biological, Structure, `PreventDefeat 1`, sight 10, `AbilArray` `Rally`, `BuildinProgressNydusCanal`, `NydusCanalTransport`, `stop`; `swarm` adds `BehaviorArray NydusDetect`; `voidmulti`: `BehaviorArray` index 0 `NydusCreepGrowth` (replacing `makeCreep4x4`) and `NydusWormArmor`, **cost 75/75** (:1104–1105), `ArmorDisabledWhileConstructing 0` (:1106), **life 300** (:1107–1108) |
| N10 | `voidmulti` BehaviorData:320–337 (`NydusWormInvuln`, `NydusWormArmor`) | `NydusWormInvuln`: invulnerable, unselectable, untargetable while constructing. **No unit in the chain carries it** (grep of `NydusWormInvuln` over every layer finds only the two definitions in `voidmulti` and `balancemulti`). `NydusWormArmor`: `LifeArmorBonus 2`, `RemoveValidatorArray IsConstructing`: +2 armour while it emerges, removed when it completes |
| N11 | `voidmulti` BehaviorData:49–55 (`NydusCreepGrowth`); FootprintData `voidmulti`:3–28 (`CreepGrowthMediumNydusCreepSourceStart`); `liberty` Footprint:1374–1455 (`Footprint4x4CreepSourceGrown`) | A creep source: `Period 0.63`, `Start` and `Grown` the 4×4 grown mask (the Creep Tumor's), `Birth` a 5×5 mask (Place layer rows `ooooo`, `ooooo`, `ooooo`, `.oooo`, `..ooo`, Area −2,−2,3,3) |
| N12 | `void` BehaviorData:637–641 (`NydusDetect`); `void` EffectData:1833–1836 | A hidden buff removed when construction ends (`RemoveValidatorArray IsConstructing`), whose `FinalEffect` creates a persistent effect with `Alert NydusDetect`: the opponents' alert when a Worm emerges |
| N13 | `liberty` FootprintData:1243–1260 (`Footprint3x3IgnoreCreepContour`, parent `Footprint3x3`) | `Check` set: `Creep 0` (neither required nor refused), **`Fogged 1` refused**; Shape `Radius 1.1181`, offsets ±1 with corners cut at 0.5 |
| N14 | `liberty` ValidatorData:1327–1330 (`NotSpawnling`); `swarm` ValidatorData:122–125 (`NotWidowMineTarget`) | `NotSpawnling` excludes the unit type `InfestedTerran` (no analogue in our catalog); `NotWidowMineTarget` excludes a unit carrying the Widow Mine's `MineDroneCountdown` (not modelled, transport plan F-5) |
| N15 | `voidmulti` UpgradeData:94–110 (`SecretedCoating`); AbilData:1687–1693 | Sets the Nydus periods to 0.25/0.125/0.25. `EditorCategories UpgradeType:Talents`, button `State Restricted` behind `LearnEvolveSecretedCoating`, and no card names `evolutionchamberresearch,Research10` in any layer: not researchable in 5.0.14 multiplayer |
| N16 | `liberty` UnitData CargoSize (bunker plan G14 and its census); `liberty` :11430 (Queen 2), :8025 (Ultralisk 8); `swarm` :1201 (Swarm Host 4); Broodling and Locust none | With the bunker plan's `cargo_size`, any own ground unit with a `CargoSize` of at most 8 may enter; Broodling and Locust analogues author 0 and cannot |
| N17 | SC2Mapster mirror `Data__Abilities__Transport` (`~/scratch/sc2-wiki/sc2mapster/pages/`, secondary) | `Player Hold`: "all units of the player with the same Transport ability share a common cargo hold, e.g. Nydus network"; `InitialUnloadDelay` is the time before the transport begins unloading; `LoadPeriod` the rate of loading |
| N18 | starcraft-fandom mirror `Nydus_worm`, `Nydus_network` (secondary) | Spawns on any 3×3 patch clear of the fog of war; creep optional. Loaded units cannot be attacked and are lost only when all networks and worms are destroyed. Air units, uprooted crawlers and allies cannot enter. Units leave one by one in the order they entered, all taking the same time; **an Unload All does not affect units that enter while it runs**. Each exit has a rally point for exiting units. Opponents get a sound and text alert when a Worm finishes; the owner does not. One Worm at a time per Network. Build time 14 Faster s (= 20 Normal s); 75/75; 300 life. The text "invincible while emerging" describes the 2014 announcement, superseded by N10 |

Not stated by any source read (Q0205, U-15 to U-20): which exit holds the cargo when an exit dies and whether an
emerging Worm keeps the hold alive; whether several exits may unload the hold at once; whether a load into the hold
ends an exit's unload; whether exiting units take the exit's rally as move or attack-move; whether the summon's
cooldown is per Network or per player.

### 2.2 The rules that follow

1. **One hold per player.** Every Network and Worm of a player opens on one hold (N1, N3, N17, N18). The two 5.0.14
   abilities are distinct but share the ability set `ULdS` and every value, and the game shares their hold (N18);
   the plan keys the hold by that set.
2. **Who enters.** The owner's ground units with a cargo size of at most 8 (N1, N5, N16; air units have none), up to
   255 passengers and 1,020 slots in the hold (N1). In our catalog that is every Swarm ground unit but the Broodling
   and Locust analogues, and any other faction's ground unit the player owns.
3. **Loading** from a gap of 0.5 (`Range`, N1), by the card's targeted Load (N6) or a right click (N5); each exit
   admits one passenger per `LoadPeriod` 0.25 s = 4.46 → **4 ticks** (N1).
4. **Unloading.** The card's untargeted Unload All (N1, N6), at the exit; the first passenger after
   `InitialUnloadDelay` 0.5 s = 8.93 → **9 ticks**, then one per `UnloadPeriod` 0.5 s → **9 ticks** (N1), each on
   ground within 4 of the exit's edge (`MaxUnloadRange`, N4; transport plan D-A7), in the order they entered (N18;
   transport plan D-A1). Units that enter while it runs stay (N18).
5. **Protection.** Passengers are hidden: no weapon, search or effect reaches them (the project's `is_hidden`).
6. **Death.** `CargoDeath 1` (N1), but the hold outlives any one exit: passengers die only with the player's last
   exit (N18).
7. **Rally.** Each exit has a rally; units it sets down go there (N6, N9, N18).
8. **The summon.** The Network's `BuildNydusCanal` lays a Worm at any point in `Range 500` (the whole map) whose 3×3
   site is not fogged for its owner, creep or not (N7, N13), for 75/75 (N9); the Network may summon again 20 s =
   **357 ticks** later (`Cooldown TimeUse 20`, N7); the Worm emerges for `Time 20` = **357 ticks** (N7).
9. **Emergence.** The Worm starts with full life (N8), has +2 armour (3 in all) until it completes (N10), cannot be
   cancelled (N7, N8) and can be attacked: it is **not invulnerable** in 5.0.14 (N10). It spreads creep (N11), and
   when it completes every opponent gets an alert (N12, N18).
10. **Not in multiplayer:** Secreted Coating's faster periods (N15), the campaign Attacker and Creeper worms (N7).

---

## 3. Diagnosis (on `main` `3d0121e5`, read from the code)

- `subterranean_network_dome` (`structures.ron`, `structure_type_id` 144) has no `transport`, no `rally` and no
  ability; no Worm row exists (B-309, B-347).
- **The link is per carrier.** `Entity::transport_carrier` is the one authoritative passenger-side link
  (`transport/mod.rs` module doc); `carrier_passenger_count`, `carrier_slots_used` and
  `collect_passengers_in_load_order` (`transport/orders.rs`) scan entities for that one carrier. Nothing can share
  cargo between entities.
- **Death kills by link.** `reap_transport_groups` (`transport/lifecycle.rs`) puts every passenger of a dead carrier
  into its death group, after `release_cargo_of_dead_carriers` has set down the cargo of carriers without
  `CargoDeath`.
- **Validation** (`validate_transport_links`) refuses a link to an incomplete carrier ("linked participant is
  incomplete").
- **Boarding has no period.** `board_at_the_door` boards on the first tick in reach; nothing times a carrier's
  boardings. `unload_cooldown` times only drops; nothing delays the first drop.
- **A stream ends on any load.** D-A2 rule 4 (`end_unload_here`) ends a carrier's unload-here stream when a load
  order involving it is admitted; an `UnloadHere` empties whoever is aboard, including newcomers.
- **Set-down passengers have no orders.** `unload_transport_prevalidated` clears the passenger's orders; the
  carrier's `rallies` are read only by production (`production/rally.rs` `give_rally_order`).
- **Laid structures cost nothing.** `PlaceStructure` (`production/placed.rs`, plan `2026-12-02-creep` D-10) admits a
  laid structure only with no cost (catalog validation); `place_foundation` already pays an archetype's cost.
- **Foundations start at a tenth of their life** (`FOUNDATION_HP_DIVISOR` 10, `construction.rs`), and every
  foundation may be cancelled; no row says otherwise.
- **Construction does not change armour**, for any structure: 5.0.14's `ArmorDisabledWhileConstructing`, set on 155
  rows of the chain (liberty 102, swarm 39, void 14), is not modelled (**B-346**, out of scope, §14).
- **No completion alert** reaches an opponent; the minimap's alert log (`client/src/minimap/alerts.rs`) shows attack
  alerts only.
- The match rule counts every registered structure (`match_state.rs`), so a Worm keeps its owner in the match, as
  5.0.14's `PreventDefeat` does (N9). No change.

---

## 4. Design decisions

### D-1. The data: a hold, a load period and an initial delay

In `sim_types/src/transport.rs`, `TransportSpec` gains three fields:

```rust
/// The shared hold this carrier opens on (5.0.14 `Flags PlayerHold`, keyed by the ability set
/// its transport ability belongs to); `None` for a carrier with a hold of its own. Every
/// carrier of one owner whose spec names the same hold shares one cargo (plan
/// `2026-12-09-nydus-network` D-2).
pub hold: Option<HoldId>,
/// Ticks from one passenger boarding this carrier to the next (`LoadPeriod`, Normal seconds ×
/// 25 / 1.4, rounded half up); 0 boards every passenger at the door at once.
pub load_period_ticks: u16,
/// Ticks from the start of an unload to its first drop (`InitialUnloadDelay`); 0 for none.
pub initial_unload_delay_ticks: u16,
```

- `HoldId(u16)` is a new id type in `sim_types/src/ids.rs`. The catalog authors `hold: Some("nydus_hold")` (a data
  slug, like a status or creep-source name) and resolves it at load to a `HoldId`, numbered in ascending slug order
  so the numbering does not depend on row order. The slug names a 5.0.14 ability set, not a unit (charter §3.3).
- **Validation** (`catalog/transport_validation.rs`, typed `CatalogError` variants):
  - every spec naming one hold agrees on `cargo_space`, `max_cargo_count`, `max_cargo_size`, `cargo_death`,
    `passenger_types`, `passenger_factions` and `passenger_attributes` (the hold's admission is the hold's, not an
    exit's): `HoldSpecMismatch { hold, field }`;
  - a hold carrier is a structure and has no garrison (5.0.14 has neither a mobile nor a firing hold; D-2's re-link
    and D-5's landing read a fixed exit);
  - no `ModifyTransport` targets a hold carrier (no 5.0.14 upgrade does, N15; it would break the agreement):
    `ModifyTransportOnHold`.
- Every existing transport row gains `hold: None, load_period_ticks: 0, initial_unload_delay_ticks: 0`, each cited
  to its ability (no `PlayerHold`, `LoadPeriod` or `InitialUnloadDelay`: transport plan S2, S3, S14, S17; bunker
  plan G1).
- **Rows** (`structures.ron`, each value cited):

  ```ron
  // subterranean_network_dome and the Worm row alike (N1, N3, N4, N5):
  transport: Some((
      cargo_space: 1020, max_cargo_count: 255, max_cargo_size: 8,   // N1 :3024-3026
      load_range: 0.5,                                              // Range, N1 :3048
      max_unload_range: 4.0,                                        // N4
      unload_period_ticks: 9,                                       // UnloadPeriod 0.5, N1 :3029
      load_period_ticks: 4,                                         // LoadPeriod 0.25, N1 :3028
      initial_unload_delay_ticks: 9,                                // InitialUnloadDelay 0.5, N1 :3027
      cargo_death: true,                                            // N1 :3044 (D-6: the hold outlives an exit)
      smart_load: true,                                             // N5, not overridden
      load_all_radius: None,                                        // LoadAll hidden, N1 :3040-3042
      passenger_types: [], passenger_factions: [], passenger_attributes: [],
      targeted_unload: false,                                       // UnloadAll shown, N1 :3031
      garrison: None,
      hold: Some("nydus_hold"),                                     // PlayerHold, AbilSetId ULdS (N1, N3)
  )),
  ```

- The fields are general: a later carrier with a load period or an initial delay is a row, not code.

### D-2. The shared hold: exits, membership and the link

- **Exits.** The exits of hold `h` for player `p` are the live entities owned by `p` whose effective spec has
  `hold == Some(h)`, completed or not. `SimWorld::same_hold(a, b) -> bool`: `a == b`, or both are exits of one hold
  of one owner.
- **The link stays per passenger.** A passenger's `transport_carrier` names the exit it entered through (or the exit
  it was re-linked to, D-6). It is still the one authoritative fact that the unit is aboard; the hold is a relation
  between carriers derived from catalog data and ownership, so no second authority is added.
- **Membership.** The passengers of a carrier `c` are those whose carrier `same_hold`s `c`. Every inverse query reads
  through one function, `hold_passengers(c)`, which replaces the per-carrier filter of `carrier_passenger_count`,
  `carrier_slots_used`, `collect_passengers_in_load_order` and `CarrierView`'s counts. For a carrier without a hold it
  is exactly today's filter.
- **Capacity** (`room_refusal`, the door) counts the hold: 255 passengers and 1,020 slots across every exit.
- **Load order** is the hold's: `collect_passengers_in_load_order(c)` gathers the hold's passengers and sorts them by
  `boarding_seq`, so whichever exit unloads, the first in is the first out (N18).
- **Validation** (`validate_transport_links`): a link to an **incomplete** carrier is accepted when the carrier is a
  hold exit (an emerging Worm may hold re-linked cargo, D-6); admission still refuses loading into or unloading from
  an incomplete exit (`IncompleteEntity`). Every other rule is unchanged.

### D-3. Loading: the door's period

- `Entity::load_cooldown: u16` (hashed): ticks until this carrier may take the next passenger; 0 when it may. Set to
  the spec's `load_period_ticks` on each boarding through it, decremented by one in `upkeep.rs` beside
  `unload_cooldown`. Zero at creation.
- `board_at_the_door` boards only while the carrier's `load_cooldown` is 0. A passenger in reach while it is not
  keeps its `Load` order and waits (no new event; it stands at the door as a walker at its goal). With the tick order
  of the transport plan §3 (upkeep before tasks), boardings through one exit fall at T, T + 4, T + 8 …
- Passengers waiting at one door board in ascending `EntityId` (the task phase's order); exits are independent: two
  exits each take one passenger per period.
- The other admission rules are the bunker plan's `admits` and `cargo_size`, unchanged: an air unit cannot board
  (`can_board`), a Broodling or Locust analogue authors cargo size 0 and is refused `NotCargo`.
- **The card's Load** (5.0.14 `NydusCanalTransport,Load`, a unit target) is the bunker plan's B-335 path: the
  structure carrier's `LoadUnit` gives the chosen unit a non-queued `Load { carrier }`. A right click on an own exit
  boards (`smart_load: true`).

### D-4. Unloading: the delay, the period and the snapshot

- **Unload All** on an exit is the transport plan's self-targeted stream (D-A2): `UnloadAll` reaching the front sets
  `unload_here` and finishes. Two changes, both general:
  1. **Initial delay.** When `unload_here` goes from `None` to `Some`, the carrier's `unload_cooldown` becomes
     `max(unload_cooldown, initial_unload_delay_ticks)`. So the first drop is 9 ticks after the order and the next
     ones 9 apart. A re-issued Unload All while a stream runs changes nothing (the period still outlives orders, D-3
     of the transport plan). An `UnloadAt` takes the same delay on its first tick in reach (no shipped carrier has
     both; stated for completeness).
  2. **Snapshot.** `UnloadHere` gains `boarded_before: u64` (hashed): `next_boarding_seq` when the stream started.
     The stream sets down only passengers with `boarding_seq < boarded_before`; when none of those is left aboard
     the stream ends (D-A2 rule 1, restated). Units that board while it runs stay aboard (N18). A re-issued Unload
     All while a stream runs **raises** the bound to the current counter, so the newcomers are included (the player
     asked again).
- **Landing:** around the unloading exit, within `max_unload_range` 4 of its edge (D-A7's search), whichever exit
  the passenger entered.
- **Several exits** may each run a stream on one hold; each has its own countdown and bound. In a tick, exits step in
  ascending id (the existing `step_unload_here` order), and each takes the first passenger in load order within its
  bound that has ground, so no passenger is set down twice (Q0205 U-16).
- **Loading does not end a hold exit's stream.** D-A2 rule 4 ends a stream on a load order involving the carrier;
  for a hold exit it does not, since the snapshot already keeps newcomers aboard and 5.0.14 keeps loading and
  unloading independent (N18; Q0205 U-17). The rule is unchanged for every other carrier (Q0195 U-4).
- `Stop` on the exit ends its stream (D-A2 rule 2; the Network and Worm have `stop`, N6, N9).

### D-5. Rally of set-down passengers (closes the bunker plan's B-337 when its row gains a rally)

- After a passenger is set down by a **structure** carrier that has a rally route (`Entity::rallies`, the rallies
  plan), the passenger takes that route through the existing `give_rally_order(carrier, passenger)`, exactly as a
  unit the structure produced would (move, harvest or follow by target, per the rallies plan D-4). A carrier with no
  route leaves it idle, as today.
- Mobile carriers are unchanged (5.0.14 gives them no rally).
- The Network and the Worm rows gain `rally: Some((max_waypoints: 32, slots: [(label: "Set Rally Point")]))` (N6,
  N9; `liberty` AbilData Rally as cited by the Command Center row). This fixes **B-347**. The Bunker row's rally
  (bunker plan F-B2, B-337) becomes one data line with no code; WP3 adds it only if the bunker plan has merged and
  its owner agrees, else it stays F-B2.
- Release on death (D-6's last exit) does not rally: a dying carrier's route is gone with it.

### D-6. When exits die

- **Re-link before the reap.** A new pass `relink_hold_cargo` runs in `reap_transport_groups` before
  `release_cargo_of_dead_carriers`. For each dead hold exit in ascending id, its passengers (living and dead awaiting
  reap) are re-linked to the hold's **successor**: the live exit of the same owner and hold with the lowest
  `EntityId`, completed exits first, then incomplete ones (an emerging Worm, Q0205 U-15; **superseded by Amendment 4: only a completed exit is a successor**). `boarding_seq` is kept, so
  the load order is unchanged.
- **The last exit.** If no live exit remains, the passengers stay linked to the dead exit and join its death group:
  `cargo_death: true` (N1) kills them, as today's reap does for a Medivac. Their supply is released by the group.
- **Same tick.** Exits dying on the same tick are all dead when the pass runs, so cargo moves straight to a
  survivor, or dies once with the last.
- A dead exit's stream (`unload_here`) and countdowns die with it. A passenger walking to a dead exit has its `Load`
  order end as for any vanished target (existing behaviour).
- No release on death: with `cargo_death: true` a hold never sets cargo down around a dying exit. (The field remains
  general: a hold with `cargo_death: false` would release around its last exit through the existing pass.)

### D-7. The summon: a laid structure that costs and cools down

- The Network row gains one ability (5.0.14 `BuildNydusCanal` Build1, N7):

  ```ron
  (
      name: "Summon Nydus Worm",
      target_kind: TargetPosition,
      energy_cost: 0.0,
      cooldown_ticks: 357,                 // voidmulti Cooldown TimeUse 20 (N7)
      cast_range: 500.0,                   // Range 500 (N7): the whole map
      effect: PlaceStructure((structure: "tunnel_maw_dome", site_excludes: [])),
      usage: (),
  ),
  ```

- **Cost.** Catalog validation today requires a laid structure to cost nothing; it is relaxed to any cost.
  Admission of the cast (when the order is given) and the cast itself refuse an unaffordable structure with the
  existing `NotEnoughMinerals` / `NotEnoughGas`; `place_foundation` pays (it already does). The cooldown starts at the
  cast, as for every ability. A cast refused at run time costs nothing and starts no cooldown (as today for a
  refused `PlaceStructure`).
- **Site.** The Worm's own placement rules decide it, as for the Creep Tumor: `placement_excludes: [Fogged]` (N13:
  the structure's footprint refuses fog, so the flag is the row's, not the ability's), no `Creep` in either list
  (N13: creep neither required nor refused), judged with the player's knowledge at the order and the truth at the
  cast (`check_placed_site`); no ground body may stand on it.
- **Queueing.** Shift-queued summons wait for the cooldown at the front of the queue, as any ability order does: one
  Worm at a time per Network (N18).
- The Network must be complete to cast (abilities of a foundation are refused today).

### D-8. The Worm row and its emergence

`tunnel_maw_dome` (display "Tunnel Maw Dome", `sc2_inspiration: Some("Nydus Worm")`; slug provisional, the build may
rename it within the Swarm theme), `structure_type_id` the next free at build (148 on `3d0121e5`), faction
`sylvan_swarm`:

| Field | Value | Source |
|---|---|---|
| `footprint`, `footprint_shape` | (3, 3); `(half_width: 1.0, half_height: 1.0, chamfer: 0.5)` (**verify** against the shape convention of `2026-11-18-contour-footprints` with the offsets ±1 / ±0.5) | N13 |
| `radius` | 1.1181 (= max(`Radius 1`, Shape 1.1181), the engine-radius convention of the Network row) | N9, N13 |
| `placement_excludes`, `placement_requires` | `[Fogged]`, `[]` | N13 |
| `off_creep_damage`, `death_spawn` | `None` (no `ZergBuildingNotOnCreep`, no `ZergBuildingDies6` on the Worm) | N9 |
| `mineral_cost`, `gas_cost` | 75, 75 | N9 (`voidmulti` :1104–1105) |
| `build_time_ticks` | 357 | N7 (`Time 20`) |
| `max_hp`, `life_armor`, `hp_regen_per_tick` | 300.0, 1.0, 0.01531 | N9 |
| `sight_radius`, `attack_target_priority`, `attributes` | 10.0, 11, `[Armored, Biological, Structure]` | N9 |
| `placed_by_ability` | `true` (only the summon lays it; it raises itself) | N7 |
| `creep_source` | `Some("nydus_creep_growth")`, a new source in `creep_rules.ron`: `period_ticks` 11.25 (0.63 s), `birth_mask` N11's 5×5 rows copied row for row, `grown_mask` and `start_mask` those of `make_creep_4x4` (`Footprint4x4CreepSourceGrown`), no `build_mask` | N11 |
| `rally` | as D-5 | N9 |
| `transport` | as D-1 | N1, N3, N4 |
| `requires_structures`, `supply_provided` | `[]`, 0 | N7 (the requirement is the caster's own existence) |
| **`build_vital_start`** (new structure field, default 0.1) | 1.0 | N8 |
| **`cancelable`** (new structure field, default `true`) | `false` | N7, N8 |
| **`constructing_armor_bonus`** (new structure field, default 0.0) | 2.0 | N10 |
| **`completion_alert`** (new structure field, default `false`) | `true` | N12 |
| `veo_prompts` | Idle and Constructing, in the Network row's style (Q0206) | Q0173 |

The four new structure fields, each general:

- `build_vital_start` (5.0.14 `VitalStartFactor` of the buildable ability): the fraction of life a foundation starts
  with. `FOUNDATION_HP_DIVISOR` becomes this field read per archetype; every existing row keeps 0.1 by default
  (**verify** that 0.1 is the 5.0.14 default `BuildInProgress` factor; WP0 cites it or files the gap). With 1.0 the
  foundation starts at full life and gains none per worked tick (`hp_per_tick` 0, residue 0).
- `cancelable` (`Cancelable`): `CancelConstruction` on a foundation whose row says `false` is refused with a new
  `GameCommandError::NotCancelable { entity }` (feed sentence); the card hides Cancel.
- `constructing_armor_bonus` (a buff removed by `IsConstructing`): added to life armour while `!is_completed`, read
  where armour is read (`combat_resolution.rs`'s armour term, through the existing per-entity armour reader;
  **verify** the single reader). The Worm's 3 while emerging is 1 + 2 whether or not B-346 is fixed, since 5.0.14
  keeps the Worm's base armour while it emerges (`ArmorDisabledWhileConstructing 0`, N9).
- `completion_alert` (`NydusDetect`'s final effect): when the foundation completes, the world pushes a presentation
  record `StructureAlert { owner, unit_type, position }` (D-11). Not hashed.

**Not invulnerable.** No status, flag or filter hides or protects an emerging Worm: it is struck, splashed and
targeted as any foundation (N10). The brief's "invulnerability" is the 2014 announcement; 5.0.14 replaced it with the
armour bonus.

### D-9. What does not change

The transport plan's unload search, period-0 rule, boarding order, D-A2's stream rules other than D-4's two changes
and rule 4's hold exemption, `UnloadAt`, Load All, the garrison and every movement file. A carrier without a hold
behaves byte for byte as before (P-17).

### D-10. Admission rules that change

- `room_refusal` and the door count the hold (D-2).
- `admit_load` and B-335's targeted Load: refused `IncompleteEntity` for an emerging exit (existing rule).
- `CancelConstruction`: `NotCancelable` (D-8).
- The summon's cast: the laid structure's cost (D-7).

### D-11. Presentation (client and player view)

- **Hold view.** `CarrierView` gains `hold: bool`; `slots_used` and `capacity` are the hold's (so every exit shows the
  same count). The view builds the counts in **one pass** over the viewer's entities, accumulating per (hold) in a
  small retained array, instead of one scan per exit (PERFORMANCE RATIONALE at the site). 5.0.14 hides the cargo
  size (`ShowCargoSize 0`, N1): the card shows the passenger count rather than slots for a hold (client rule).
- **Alert.** `PlayerView` gains `structure_alerts: Vec<StructureAlertView { unit_type, position }>` for the
  presented tick: the `StructureAlert` records of every **other** player's structures (5.0.14: the owner gets none,
  N18), with no vision granted. The client logs each in the minimap's alert log with the `ping` style of
  `minimap.ron` (`AlertData` default; the `NydusDetect` alert entry is not in the local data copy, **verify** its ping
  time and colour at WP0 and cite or keep the default) and one feed sentence ("A Tunnel Maw has emerged."). The
  retained buffer is cleared per tick; no allocation once warm.
- **Summon targeting.** The client's existing point-ability mode of `PlaceStructure` (the Creep Tumor's), with the
  structure's placement ghost; the minimap takes the point (**verify** the tumor mode's minimap rule and follow it).
- **No new media** (D-12).

### D-12. Media

The Worm row carries `veo_prompts` for `Idle` and `Constructing` (its emergence) in the Network row's wording style,
with the house negative prompt of `media_style.ron` for the faction. **No clip is generated or drawn by this plan.**
Swarm structures have no clips today and Swarm is not selectable (Q0182); Q0173's answer schedules Swarm media under
the `asset_baker` rules. Q0206 asks whether the Worm and Network join that batch now; the default is that they join
it when it runs, and that the build adds nothing to `assets/videos/` or `required_set.ron`. A media or showcase check
that demands a clip for the new row stops the build (S-N5); no stand-in is authored.

### D-13. Alternatives considered

- **A hidden hold entity per player** (passengers link to an invisible carrier): rejected. It would be a fake world
  entity that snapshots, views, checksums and every entity scan would have to exclude, a leaky abstraction for a
  relation the catalog already states.
- **Link passengers to the hold (`CarrierRef::Hold(player, hold)`)**: rejected for now. It changes the type of the
  authoritative link that every transport path, validator and the death grouping read, for no behaviour the re-link
  cannot give. Kept as the path if a future hold has no exit (none in 5.0.14).
- **Kill the dead exit's cargo and keep the rest:** contradicts N18 ("lost only when all are destroyed").
- **Unload everyone aboard, newcomers included:** contradicts N18; the snapshot costs one `u64`.
- **Invulnerable emergence** (`NydusWormInvuln`): defined but unused in 5.0.14 (N10); building it would be a
  deviation.

---

## 5. What is published

- `CarrierView::hold` and hold-wide counts (D-11).
- `PlayerView::structure_alerts` (D-11).
- New feed sentences: `NotCancelable`, the alert line.
- No new combat event.

---

## 6. Determinism and checksum

- **New hashed state:** `Entity::load_cooldown` (`u16`), encoded after `unload_cooldown`; `UnloadHere::boarded_before`
  (`u64`), encoded after `idle_ticks` inside the presence-tagged `unload_here`. The re-link (D-6) writes the existing
  hashed `transport_carrier`. The summon's cooldown, payment and foundation are existing hashed state. Catalog values
  (the new spec and structure fields, `HoldId`, the rows, the creep source) are not hashed. `StructureAlert` is
  presentation, not hashed.
- **No new order tag:** the summon is a `CastAbility`; Load and Unload All exist.
- **Schema: 87 provisional** (84 K′, 85 spells, 86 cloak/Thor are taken); WP0 takes the next free number on its base
  and the `CHECKSUM_SCHEMA_VERSION` doc comment gains the paragraph.
- **Order independence:** boardings are committed in the task phase's ascending order and stamped with the global
  `boarding_seq`; streams step exits in ascending id; the re-link visits dead exits in ascending id and picks the
  successor by (completed first, lowest id); the hold scan is one pass in `BTreeMap` order. Movement-order rotations
  0, 1 and 7 give identical checksums on P-1 to P-12's worlds.
- **Goldens.** No golden script, matrix battle, scenario, benchmark or sandbox world has a Network, a Worm or a load
  (static probe, §8). WP1 runs the **trace-identity probe** (new state committed unencoded, old schema number) on the
  whole build's simulation packages; every golden checkpoint and pinned checksum must be byte-identical. Then the
  schema commit hashes the state and re-records goldens and pins for the schema only, on native debug and release
  and `wasm32-wasip1` debug and release.
- **Throughput:** one saturating decrement per entity in upkeep; hold scans only on admission, at the door and per
  stream drop (O(N) each, as today's per-carrier scans); the view's single pass. No benchmark scenario has a carrier;
  WP2 reports the `64x64, 400` row.
- **wasm / dependencies:** none new; no float enters state (`load_range`, `max_unload_range` and
  `constructing_armor_bonus` are converted with the loader's checked conversion; `build_vital_start` is applied
  through `SimScalar` at foundation creation).

---

## 7. Acceptance: principled properties (fixed before implementation)

Every property is a test in `crates/sim_core/tests/nydus_tests.rs` (new) unless another file is named. Worlds are built
through the public API on a flat map with the shipped catalog (the Swarm rows load though Swarm is not selectable),
or with scratch archetypes edited into a loaded catalog (the `grant` pattern) where a property is about the general
rule; values are read back from the spec, never typed into the test.

| # | Property |
|---|---|
| P-1 | **Shared hold.** Units loaded through Network A leave by Worm B (Unload All on B), around B, within 4 of B's edge, on legal ground; `CarrierView` of A and B shows the same count throughout |
| P-2 | **Load order across exits.** Units entering A, B, A (ids chosen against the order) leave in the order they entered, from either exit |
| P-3 | **Load period.** Five units reach one exit's door on one tick: they board at T, T + 4, T + 8, T + 12, T + 16 (the spec's period), never two in a tick; two exits each take one per period |
| P-4 | **Unload cadence.** Unload All at T with 4 aboard: drops at T + 9, T + 18, T + 27, T + 36 (delay and period from the spec); re-issuing at T + 10 does not move the next drop earlier |
| P-5 | **Snapshot.** A unit boarding through another exit while a stream runs stays aboard when the stream ends; a re-issued Unload All then includes it |
| P-6 | **Two exits unloading** one hold: no passenger is set down twice; together they empty the hold in load order, each at its own period |
| P-7 | **Capacity.** With a scratch hold of `max_cargo_count` 3 and `cargo_space` 4 on both exits, a fourth passenger, or a 2-slot one after three 1-slot ones, is refused `CarrierFull` whichever exit it enters by; the shipped rows' 255/1020 are pinned by P-19 |
| P-8 | **Exit death.** Kill A with 10 aboard through A while B lives: all 10 are re-linked to B, alive, `boarding_seq` unchanged; kill B too: all die, their supply is released, their death is recorded once |
| P-9 | **Same-tick death** of every exit kills the cargo once; of all but one keeps it |
| P-10 | ~~**Emerging exit keeps the hold** (Q0205 U-15 default): kill the Network while a Worm emerges: the cargo is re-linked to the Worm, survives, and can be unloaded once the Worm completes; the Worm refuses Load and Unload All while emerging (`IncompleteEntity`)~~ **superseded by P-10′ (Amendment 4)**: an emerging Worm never keeps the hold; with only emerging Worms left the cargo dies, with a completed exit also present it goes there; the Worm still refuses Load and Unload All while emerging |
| P-11 | **Summon.** The Network casts the summon at a visible point anywhere on the map: 75/75 paid, a foundation at full life (300) with armour 3, completing after 357 updates with armour 1; a second cast is refused until 357 ticks after the first; a fogged site, an obstructed site and an unaffordable cast are refused with their typed errors and cost nothing; `CancelConstruction` on the Worm is refused `NotCancelable` |
| P-12 | **Not invulnerable.** An enemy unit in range attacks and damages the emerging Worm; it dies under enough damage before completing |
| P-13 | **Alert.** On completion the opponent's view lists one `StructureAlertView` at the Worm's position for that tick; the owner's lists none; the opponent gains no vision of it |
| P-14 | **Rally.** An exit with a rally sends each unit it sets down along the route (the rallies plan's orders); without a rally the unit stays idle; a mobile carrier's passengers are unchanged |
| P-15 | **Creep.** The completed Worm grows creep from the N11 birth mask toward the 4×4 grown mask at the source's period (`creep_rules_tests.rs` gains the source's mask census) |
| P-16 | **Who enters.** A ground unit of each Swarm role boards; a flying unit and a Broodling analogue are refused (`NotCapable` / `NotCargo`); an ally's or enemy's unit is refused `DifferentOwners` |
| P-17 | **No regression.** Every test of the transport and bunker plans passes unchanged; a carrier without a hold has the same drops on the same ticks as before (the P-1 and P-A1 worlds of the transport plan replayed) |
| P-18 | **Validation.** `HoldSpecMismatch`, a hold on a unit row, a hold with a garrison, `ModifyTransportOnHold`, `build_vital_start` outside (0, 1] and a negative `constructing_armor_bonus` are refused with typed errors (`catalog/transport_validation.rs` and structure validation unit tests) |
| P-19 | **Shipped data.** The Network's and Worm's specs, the Worm row, the summon and the creep source equal §2's values with their citations (`catalog_reference_values_tests.rs`) |
| P-20 | **Runtime data (C6).** An edited `structures.ron` with `unload_period_ticks: 3` on both rows changes the cadence in the same binary; a catalog where a second hold slug is added to a scratch row gives that row a hold of its own (`runtime_catalog_tests.rs`) |
| P-21 | **Checksum.** Worlds differing only in one `load_cooldown` or one `boarded_before` differ; the schema constant is the new one (`checksum/encoding.rs` unit tests, `checksum_state_tests.rs`) |
| P-22 | **Determinism.** Rotations 0, 1, 7 identical on P-1 to P-12's worlds; the four builds agree (gate) |
| P-23 (measured) | Every shipped world is trace-identical at the old schema (§6 probe); the matrix at its seeds of record gives the same winner, survivors and end tick in every battle |

**Client (WP4)**, in `card.rs`, `context_order.rs`, `player_view` and minimap unit tests and
`battle_card_path_tests.rs`:

| # | Property |
|---|---|
| C-1 | A selected Network shows Summon (targeted, placement ghost), Load (targeted), Unload All (direct, while the hold has anyone) and Set Rally Point; a selected Worm shows Load, Unload All, Set Rally Point and Stop; an emerging Worm shows no Cancel |
| C-2 | A ground unit's right click on an own exit orders `Load`; an air unit's does not |
| C-3 | The card and the selection panel show the hold's passenger count on every exit (no slot sizes) |
| C-4 | An opponent's Worm completion adds one minimap alert with the `ping` style and one feed line; the owner gets neither |
| C-5 | Card derivation, battle sync and the alert log stay allocation-free once warm with a hold unloading (`sync_steady_state_tests`, `sync_allocation_count_tests` subjects unchanged) |
| C-6 | `NotCancelable` and the alert have feed sentences (the exhaustive status test) |
| C-7 | No clip is requested for the Worm or the Network that does not exist (S-N5); the presentation falls back as for every Swarm row today |

---

## 8. Worlds that move (predicted)

- **Probe (static, run while planning on `3d0121e5`):** no file under `assets/scenarios/`, `crates/*/tests/`,
  `crates/sim_fixtures/` or the benches names `subterranean_network_dome`; WP0 re-runs it as
  `~/scratch/nydus-plan/probe.sh` (also counting `Load`, `UnloadAll`, `CancelConstruction` on placed structures and
  `PlaceStructure` casts) on the merged base and records the output.
- **Traces: none.** No battle's winner, survivors or end tick, and no golden position, life or event, can change: no
  world has a hold exit, the new fields are zero on every existing row, and `build_vital_start` 0.1 reproduces
  `FOUNDATION_HP_DIVISOR` exactly (**verify** bit for bit: `max_hp / 10` and `max_hp × 0.1` differ in fixed point;
  the field is applied as a divisor-equivalent exact ratio, or the probe catches it — S-N1).
- **Goldens and pins** are re-recorded for the schema only.
- **Tests that change by design:** the transport plan's `what_ends_unloading_here` (rule 4 gains the hold
  exemption; its non-hold cases unchanged), catalog census tests that count structure rows, carriers or laid
  structures, the laid-structure cost validation test, and `card.rs` tests of the Network's (empty) card.
- **Skirmish play:** none until Swarm is selectable (Q0182).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-N1 | The trace-identity probe differs from any golden checkpoint or pin at the old schema, or a matrix battle differs | Stop; report the first differing tick and entity with a trace. The plan predicts none |
| S-N2 | A passenger is set down twice, by two exits or one, or a hold's count differs between two of its exits | Stop; the hold query is wrong |
| S-N3 | Any change is needed in a movement file (`movement/**`, locomotion, steering) | Stop; amend D-3 (waiting at the door must ride the walker's existing arrival) |
| S-N4 | Any production code names a unit, structure or the hold slug to decide a rule (C5) | Stop; the rule must read the spec |
| S-N5 | A media, prompt or showcase check requires a clip for the new row, or the client requests one that does not exist | Stop and escalate (charter §1.2); author no stand-in |
| S-N6 | A determinism difference between the four builds or between movement-order rotations | Stop |
| S-N7 | Throughput below the release benchmark's bar on any row | Stop; report the row |
| S-N8 | The bunker plan's `cargo_size`, `admits` or B-335 path is not on the base when WP2 starts, or differs from its plan | Stop; rebase or amend D-3 |
| S-N9 | A source read during the build contradicts a Q0205 default or §2's reading (in particular N10's unused invulnerability or N15's unavailable upgrade) | Stop before the affected WP; the orchestrator amends |
| S-N10 | Making `build_vital_start` data changes any existing foundation's life on any tick | Stop; keep the divisor exact for 0.1 (§8) |

---

## 10. Client consequences

D-11 and the cards (C-1 to C-7). The skirmish AI is untouched (Swarm is not selectable). The minimap gains one alert
kind; its style is data (`minimap.ron`). No asset, flipbook, shader or media changes.

---

## 11. Work packages (commit order)

Base: `main` with the bunker plan merged (S-N8), at or after `3d0121e5`. Spells (85), cloak/Thor (86) and K′ (84)
touch `checksum.rs` and the goldens: the orchestrator merges in order, and this plan's schema commit takes the next
free number on its tree. Each implementation package hands back after `cargo gate quick` and its tests; a verifier
runs `cargo gate package` on the final tree (Q0061). Builds use `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`;
workspace-scale cargo runs under `flock ~/scratch/gate.lock`. As in the transport plan's As built, the new state is
committed unencoded first and hashed in one schema commit after the trace-identity probe over all simulation
packages.

### WP0: records, research and base (XS; docs and scratch)

- `DESIGN.md` §4: B-309's Nydus clause points here; B-346 and B-347 registered (§15).
- Research: the 5.0.14 `BuildInProgress` `VitalStartFactor` default (D-8), the `NydusDetect` alert entry, the
  Worm's shape convention, the summon cooldown's location (Q0205 U-20); record in the evidence file. A finding that
  contradicts a default fires S-N9.
- Static probe (§8) and base records in `~/scratch/nydus/`: matrix results at seeds of record, golden checkpoints and
  pins. Renumber schema 87 if needed.

### WP1: data and catalog (M; `sim_types`, `sim_core` catalog, data)

`HoldId`, the three `TransportSpec` fields and their validation (D-1); the four structure fields with their defaults
and validation (D-8); the relaxed laid-structure cost rule; the Network's transport, rally and summon; the Worm row;
the creep source. No behaviour reads the new fields yet beyond the catalog. Tests P-18, P-19, P-20 (data half),
creep census of P-15.

### WP2: the hold (L; `sim_types`, `sim_core`)

Two commits. (1) `load_cooldown`, `boarded_before` committed unencoded; `same_hold`, `hold_passengers` and every
reader moved to it (D-2); the door's period (D-3); the delay, snapshot, several streams and the rule 4 exemption
(D-4); the re-link (D-6); the relaxed validator; `CarrierView` (D-11, sim side). Tests P-1 to P-10, P-16, P-17, P-22
for those worlds. (2) after WP3's simulation commit, the trace-identity probe over WP1–WP3 and the schema commit
(P-21, P-23's goldens half); goldens and pins for the schema only.

### WP3: summon, emergence, rally and alert (M; `sim_core`, data)

The summon's cost and cooldown (D-7), `build_vital_start`, `cancelable` and `NotCancelable`, the constructing armour
bonus (D-8), set-down rally (D-5), `StructureAlert` and `PlayerView::structure_alerts` (D-11, sim side). Tests
P-11 to P-15, P-20's cadence half. The Bunker's rally line only under D-5's condition.

### WP4: client (M; `client`)

D-11's cards, counts, summon targeting, minimap alert and feed lines. C-1 to C-7; a GPU capture of the cards and
the alert under `with-gpu-lock` per command, if any Swarm entity can be drawn without media; otherwise the unit tests
alone (S-N5 forbids a stand-in). Then the final tree's matrix comparison (P-23) and the `64x64, 400` throughput row.

### WP5: bookkeeping (XS; docs)

`DESIGN.md`: B-309 closed (its last transport), B-347 fixed, B-337 fixed or left open per D-5, B-346 open; the
Transport row gains "shared holds"; this plan's `## As built`; `docs/plans/README.md` row; the evidence file
`docs/evidence/2026-12-09-nydus-network.md` (probe, research, trace-identity probe, P-3/P-4 tick tables, P-23).

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/transport.rs`, `ids.rs` (`HoldId`), `commands.rs` (`NotCancelable`), `player_view.rs` (`CarrierView::hold`, `structure_alerts`) | 1, 2, 3 | D-1, D-8, D-11 |
| `crates/sim_core/src/catalog.rs`, `catalog/transport_validation.rs`, the structure-row validation, the laid-structure cost rule (`catalog/validation.rs`) | 1 | D-1, D-7, D-8 |
| `crates/sim_core/src/transport/mod.rs`, `transport/orders.rs`, `transport/lifecycle.rs`, `transport/tests.rs` | 2 | D-2 to D-6 |
| `crates/sim_core/src/entity.rs`, `world/upkeep.rs`, `checksum.rs`, `checksum/encoding.rs`, golden fixtures, pins, `sim_fixtures` sandbox constant | 2 | D-3, D-4, §6 |
| `crates/sim_core/src/production/construction.rs`, `production/placed.rs`, `production/rally.rs` (a `pub(crate)` entry for set-down units), `world/casts.rs` (cost admission), the armour reader, `player_view.rs` | 3 | D-5, D-7, D-8, D-11 |
| `assets/catalog/structures.ron`, `creep_rules.ron` | 1 | data |
| `crates/sim_core/tests/nydus_tests.rs` (new), `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, `checksum_state_tests.rs`, `creep_rules_tests.rs`, the transport and bunker test files touched by §8 | 1–3 | §7 |
| `crates/gate/suites.ron` | 2 | the "transport" path rule gains `nydus_tests` |
| `crates/client/src/battle_hud/card.rs`, `battle_hud/catalog.rs`, `battle_input/context_order.rs`, `battle_pipeline/status.rs`, `minimap/alerts.rs`, `assets/catalog/minimap.ron` (if a distinct style is cited); `crates/client/tests/battle_card_path_tests.rs` | 4 | D-11 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | 0, 5 | records |

No movement file and no shader, video or flipbook is in the list.

---

## 13. Owner questions (filed)

- **[Q0205](../questions/open/0205-nydus-engine-details.md): six engine details of the Nydus hold that no data field
  states** (U-15 to U-20). Blocking: no; each default is one rule with its own test.
  - U-15: ~~when an exit dies, its cargo moves to another exit, completed exits first, and an emerging Worm keeps the
    hold alive (default).~~ **Answered (b) 2026-12-16, see Amendment 4**: only a completed exit keeps the hold.
  - U-16: several exits may unload the hold at once, each at its own pace (default).
  - U-17: loading through any exit never ends an exit's Unload All (default).
  - U-18: units leaving an exit with a rally follow the rally as a produced unit would (default; the wiki says
    attack-move).
  - U-19: a re-issued Unload All while one runs also takes the units that entered since (default).
  - U-20: the summon's 20 s cooldown is per Network (default), not per player.
- **[Q0206](../questions/open/0206-nydus-worm-media.md): media for the Nydus Worm and Network analogues.** Blocking:
  no. Default: no media from this plan; both join Q0173's Swarm batch when it runs.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-N1 | Secreted Coating (N15: faster Nydus periods) | Not researchable in 5.0.14 multiplayer (a talent, restricted, on no card) | Never in 5.0.14 multiplayer |
| F-N2 | The campaign Nydus Destroyer (`NydusCanalAttacker`) and Creeper, `NydusWormInvuln` | Campaign units; the buff is unused (N7, N10) | Never in 5.0.14 multiplayer |
| F-N3 | `NotSpawnling` (Infested Terran) and `NotWidowMineTarget` load validators (N14) | No Infested Terran analogue; Widow Mine targeting not modelled (transport plan F-5, bunker plan F-B4) | A type-exclusion field when either exists |
| F-N4 | `PurificationNovaTargettedCasterRB` on unload (N4) | The Disruptor nova's cargo rule, transport plan F-5 | The plan that models it |
| F-N5 | `ArmorDisabledWhileConstructing` for every structure (B-346) | 155 rows; a combat change for every foundation, not Nydus-specific; the Worm is right without it | Its own small fix (registered) |
| F-N6 | The alert's sound | No game audio policy for alerts beyond Q0042's | The audio plan |
| F-N7 | Showing each passenger in the hold's UI (5.0.14 shows the first few per supply level, N18) | Presentation detail; the count is shown | A card plan |
| F-N8 | The Network's passive card button `NydusWormIncreasedArmorPassive` (N6) | A tooltip-only passive; its effect is D-8's armour bonus | The card plan |
| D-r1 | The hold keyed by a data slug naming the ability set, not by "same ability" | The two 5.0.14 abilities differ yet share a hold and the set `ULdS` (N1, N3) | — |
| D-r2 | Passengers linked to an exit and re-linked on its death rather than to the hold | Keeps one link type for every path (D-13) | A hold with no exit |
| D-r3 | Hold specs must agree on admission fields; no `ModifyTransport` on a hold | 5.0.14's two abilities agree; no upgrade touches them | A future hold that differs |
| D-r4 | Set-down rally applies to every structure carrier | 5.0.14 gives every structure carrier a rally (Network, Worm, Bunker, Command Center) | Q0205 U-18 |

---

## 15. Bug rows (registered by WP0)

| ID | Deviation | Fixed by |
|---|---|---|
| B-346 | Structures keep their full armour while under construction; 5.0.14 disables it on most (`FlagArray ArmorDisabledWhileConstructing 1`: 102 `liberty`, 39 `swarm`, 14 `void` rows; the Worm clears it, `voidmulti` UnitData:1106) | Open, F-N5 |
| B-347 | The Nydus Network analogue has no rally; 5.0.14 gives it `Rally` (`liberty` UnitData:9930, card :9941) | WP1 (D-5) |
| B-309 (restated) | The Nydus Network and Worm transports (`NydusCanalTransport`, `NydusWormTransport`, `PlayerHold`) and the Worm itself are missing | WP1–WP4; B-309 closes at WP5 |

B-348 and B-349 are reserved for findings during the build.

---

## 16. Risks

- **The hold query is a second reading of the link.** Every inverse query must go through `hold_passengers`; a reader
  left on the old per-carrier filter would undercount (S-N2; P-1's equal counts and P-6 catch it).
- **The relaxed validator** admits a link to an incomplete carrier; it is narrowed to hold exits, and P-10 checks that
  nothing loads into or unloads from one.
- **`build_vital_start` exactness** (§8, S-N10): the 0.1 default must reproduce today's division bit for bit.
- **The bunker plan's interfaces** (`cargo_size`, `admits`, B-335) are assumed as planned; S-N8 guards a drift.
- **Alerts leak information** by design (5.0.14 does); the view must not add vision (P-13).

---

## 17. Material (scratch, not committed)

- `~/scratch/nydus-plan/`: planning notes; WP0 adds `probe.sh` and its output.
- `~/scratch/nydus/`: base records, the trace-identity probe and build logs.

## Amendment 1 (orchestrator, 2026-12-10): the emergence alert reaches enemies only and draws no minimap ping (WP0 F-1)

WP0's research (evidence §1.2, R-2) shows that 5.0.14's `NydusDetect` alert inherits `Display Enemy 1`, `Self 0`,
`Other 0` from `Global`, and that neither it nor its parents set `Flags Ping`; only the observers' twin
`NydusDetectObserver` pings the minimap. Unit mechanics follow 5.0.14 (charter §8), so:

- **A1.1 (D-11).** `StructureAlert` is delivered in `PlayerView::structure_alerts` to every player who is an
  **enemy** of the Worm's owner. Allied players do not get it, and neither does the owner. The record is still not hashed.
- **A1.2 (C-4).** C-4 now reads: an enemy's Worm completion adds one feed line and one minimap alert drawn in the
  non-pinging alert style (a marker without the `ping` animation). Allies and the owner get neither. The game has no
  observer seat, so the observer ping is out of scope (§14).
- **A1.3 (tests).** WP3's sim-side test asserts the enemy-only delivery: an ally and the owner get nothing. WP4's test
  asserts that the minimap alert does not use the `ping` style.
- WP1 and WP2 are unchanged.

## Amendment 2 (orchestrator, 2026-12-11): four decisions from WP2 (1), the shared hold

1. **D-9 is narrowed for one edge case.** D-4's rule, that an Unload All sets down only units that were aboard when
   it was ordered, applies to every carrier. So on an ordinary carrier, a unit whose Load was given before an Unload
   All, and which boards during it, now stays aboard instead of being set down. This matches 5.0.14. No shipped world
   loads a carrier, so no recorded world moves; D-9's byte-for-byte claim holds for every recorded world.
2. **Unload All At on a structure with an initial delay** hands over to Unload All once the structure is in reach.
   The drops are the same, and the delay applies. A new catalog check, `DelayOnUnit`, lets only structures author an
   unload delay.
3. **`CarrierView::passengers`** is added in WP2, because the WP4 client needs it for C-3.
4. **P-16's refusals use the existing errors.** A flyer gets `NotACarrier`, and another player's units get
   `ForeignRecipient` (or `DifferentOwners` through LoadUnit), instead of the `NotCapable` the plan named.

WP2 (1) skips its separate `cargo gate quick`; the package gate after WP4 covers it (charter §4: quick is optional).

## Amendment 3 (orchestrator, 2026-12-11): WP4's decisions and B-349, the exits' Stop

WP4 (`c97b667b`) built C-1 to C-7 with four decisions the text above did not make, and found that C-1's Stop could
not be shown. Recorded here (Q0002); none adds hashed state or moves a world.

1. **The cargo line is on every carrier (C-3).** The selection panel's cargo line is not limited to hold exits: a
   shared-hold exit shows "Passengers N" (the hold's count from `CarrierView::passengers`, no slot sizes, as 5.0.14's
   `ShowCargoSize 0`), and every other carrier the viewer owns shows "Cargo used / capacity". One rule for every
   carrier is simpler than a Nydus-only line, and the numbers were already in `CarrierView`. One retained buffer
   (`hud.cargo_line`); no per-frame allocation (C-5).
2. **The Creep Tumor gains the Summon's placement ghost.** The Summon's ghost is drawn by the cast's own site rule,
   which every structure-laying cast shares, so the Creep Tumor analogue's spawn cast gets the same ghost. No rule
   names either row (S-N4).
3. **Four read-only `SimWorld` queries are added for the client.** `placed_site_corner` and `preview_placed_site`
   give the ghost's corner and the cast's site verdict (the same rule `check_placed_site` applies, with the ability's
   `site_excludes`; cost and units standing on the site are not judged in the preview). `raised_structure_alerts`
   lists the tick's completion alerts, and `structure_alert_reaches` is the one rule (Amendment 1's enemy-only
   delivery) that the player view and the client share. The session collects alerts every tick, so a frame that steps
   several ticks loses none.
4. **No GPU capture (S-N5).** No Swarm entity has media, so the cards and the alert are proven by unit and
   integration tests only. Nothing requests a clip.

**B-349: the exits' Stop.** C-1 gives the Worm (and N6 the Network) a Stop. 5.0.14 keeps `stop` on both through every
layer: the Network's `AbilArray` `stop` and card `Stop` at Row 0, Column 1 (`liberty` UnitData:9929, :9943), and
the Worm's (`liberty` UnitData:9184, :9186). The `swarm`, `void` and `voidmulti` layers only replace the Worm's
transport (index 2), move the Load and Unload All buttons, and add the Summon buttons and a passive. Our rows are
unarmed and immobile, so `UnitArchetype::stance_orders` derives no Stop for them. A structure row could not author
`default_stance_orders` either: the loader set it to `None`. So the simulation refused Stop on both exits, and the
card showed none. The fix keeps the rule data-driven:

- **A1.** `StructureArchetypeDef` gains `default_stance_orders: Option<StanceOrders>` (serde default `None`), read
  exactly as a unit row's. Validation refuses a structure's authored set that carries Hold Position or Scan Move,
  since both are commands of `move`, which no structure has (`CatalogInvalidValue`, field `default_stance_orders`).
  The derivation's typed walk names the field; the Coven twins inherit it.
- **A2.** Both Nydus rows author `default_stance_orders: Some((stop: true, hold_position: false, attack: None))`, with
  the citations above. Stop on an exit then ends its stream (D-4, D-A2 rule 2), through the existing
  `issue_plain_order`. The client card's Stop follows the same `stance_orders` rule, so no client code changes.
- **A3. Tests.** `nydus_tests.rs` `stop_on_either_exit_ends_its_stream` (both exits; with the authored line removed
  in the catalog, Stop is refused and the stream runs on); `runtime_catalog_tests.rs`
  `a_structure_reads_its_authored_stop_at_run_time` (C6: removing the two lines from `structures.ron` at run time
  derives no Stop; Hold Position authored on a structure is refused); the card test
  `a_shared_hold_exit_offers_summon_load_rally_and_unload` asserts Stop and no Hold on both exits. The census tests
  `the_a_command_is_derived_for_every_archetype_but_the_lurker_analogue` (authored rows: the Lurker, the Nydus
  Network and the Nydus Worm) and `the_default_stance_takes_stop_when_mobile_or_armed_and_hold_when_mobile` (authored
  rows read their set) are restated.
- **Worlds.** Catalog data, not hashed, and no world, golden script, scenario or bench has a Network or a Worm (§8).
  No world moves.

## As built (branch `nydus-wp4`, before the package gate)

Built WP0 to WP5: WP0 `b7495481` (and Amendment 1 `eb448c7e`); WP1 `3edf9cb3`, `ae5f2d41`; WP2 (1) `edc8da28`
(and Amendment 2 `3159a5c0`); WP3 `a1ee3d4c`; WP2 (2) `83335e60` (schema 87 hashes `load_cooldown` and
`boarded_before`); B-348's registration `5ee54f1f`; WP4 `c97b667b`; B-349 and this record in WP5. Evidence:
[`2026-12-09-nydus-network`](../evidence/2026-12-09-nydus-network.md) §1 to §6. Differences from the text above
are Amendments 1 to 3 and the evidence's decision tables (§2.2, §3 to §5), in short:

- **WP1:** the Worm's radius is 1.125 (W1-1); a laid structure's affordability is checked in WP1 (W1-2); a
  structure carrier may author a rally (W1-3); the four foundation fields are one `FoundationSpec` (W1-5); the Worm
  has a Coven twin, `shadow_maw` (W1-6).
- **WP2:** Amendment 2 (D-9's edge case on every carrier, Unload All At with a delay, `CarrierView::passengers`,
  P-16's existing errors).
- **WP3:** a summon ordered while the ability cools down is refused at the order; `cancelable` gives
  `GameCommandError::NotCancelable`; `rally_ability_of` admits a row that authors a rally without training. The
  Bunker's rally line was not added (D-5's condition, owner agreement, is absent): B-337 stays open.
- **WP4:** Amendment 3 items 1 to 4.
- **WP5:** B-349 (Amendment 3).

Schema-87 restatement (evidence §7): the trace-identity probe on `a1ee3d4c` (state unhashed, schema 85) reproduces
every golden checkpoint and pin, so P-23's goldens half holds and S-N1 does not fire; goldens and pins restated at 87,
bytes only, on `nydus-wp2` `769a7aa0`. Merged `origin/main` `9a80d910` (schema 85, so Nydus keeps 87) and
`bunker-build` `647ef9a6`; WP1's three red census tests (`footprint_flag_tests`, `splash_centre_tests`,
`creep_placement_tests`) were real and are fixed in the tests (the Worm row is as planned). Final tree `06402829` against
`647ef9a6` (evidence §7): the matrix is byte-identical in all 244 battles and the movement harness in all 14 families,
so P-23 holds and S-N1 does not fire; every throughput row of both trees stays above 25 ticks/s under heavy host load
(`64x64, 400`: base 55/62/51, head 57/65/65) and callgrind gives +0.02 % per-tick Ir on that row, so S-N7 does not
fire; `cargo gate quick` green. Then (evidence §7.1, 2026-12-12) `cloak-thor-build`
`0299dc34` (schema 86) merged as `9d220ea4` and `origin/main` `f133fb64` as `84bd3bd8`, both features kept; the
trace-identity probe at 86 with Nydus's state unhashed reproduces cloak's goldens and every pin, so S-N1 does not fire;
Nydus restated at 87 on top of 86 (pins identical to the earlier 87 values, goldens re-recorded), green on native
release and debug and `wasm32-wasip1`; C7's `catalog.rs` allowance is 122. `cargo gate quick` was skipped on
`84bd3bd8`; the package gate runs once cloak/Thor has landed on `main`.

Fixed: B-309 (its last transports), B-347, B-349. Open: B-346 (F-N5), B-348 (movement; plan
`2026-12-11-melee-reach-to-small-structures` on branch `plan-b348`), B-337 (the Bunker's rally, F-B2).

## Amendment 4 (orchestrator, 2026-12-17): Q0205 U-15 answered (b) — only completed exits keep the hold

The owner answered [Q0205](../questions/closed/0205-nydus-engine-details.md) U-15 with option (b) (2026-12-16). The
rule, replacing the default of D-6 and §2.2:

- When a Nydus Network or Worm analogue dies with units in the shared hold, the cargo moves only to another
  **completed** exit (the live completed exit with the lowest `EntityId`). An emerging (incomplete) Worm no longer
  keeps the hold alive. If only emerging Worms remain, no successor exists: the passengers stay linked to the dead
  exit and die with its death group (`cargo_death`, N1), exactly as when no exit remains at all, with the same death
  and kill attribution and one release of their supply.
- **P-10 is replaced by P-10′** (history kept above, marked superseded): (1) kill the Network while the only other
  exit is an emerging Worm: the cargo dies once and its supply is released once; the Worm still refuses Load and
  Unload All while it emerges (`IncompleteEntity`). (2) With a completed exit and a lower-id emerging Worm both left,
  the cargo goes to the completed exit, keeps its load order and can be unloaded there.
- No state layout changes and no checksum schema bump: only the choice made by `hold_successor` changes (it filters
  on `is_completed` instead of ordering by it). No float, no hashed collection.
- **Tests:** `nydus_tests.rs`: `an_emerging_exit_does_not_keep_the_hold` and
  `a_completed_exit_is_chosen_before_an_emerging_one` (both also under the P-22 rotation sweep); the unit test
  `the_successor_is_completed_first_then_lowest_id` in `transport/hold.rs` asserts `None` when only an emerging exit
  is left. Golden replays are checked by the package gate; any change would be recorded in the branch's STATE.md.
