# Blueprint: Zerg burrow, the Burrow research and Tunneling Claws (B-38, R9)

This plan settles the rows that plan [`2026-11-05-sc2-deviation-fixes`](2026-11-05-sc2-deviation-fixes.md)
Amendment 31 (A31.10) deferred to "a Zerg burrow plan":

- **B-38:** the Roach analogue (`rhino_beetle`) has no burrowed mode, so it has neither its burrowed regeneration
  (plan [`2026-11-23-regeneration`](2026-11-23-regeneration.md) §14 F-1) nor Tunneling Claws.
- **R9** (B-68's row): Tunneling Claws (`tunneling_claws`, upgrade 72) can be researched and does nothing.

Both need what 5.0.14 calls **Burrow**: a research at the Hatchery that lets nine Zerg units morph into a burrowed
unit type (`BurrowRoachDown` and its siblings, `Requirements="UseBurrow"`). The catalog has neither the research
nor any burrow but the Lurker analogue's (`burrow_scorpion`), which needs no research. This plan adds the research,
gives the nine analogues their burrowed stance as a **mode** (the Lurker's machinery), teaches a mode the four facts
a burrowed unit type differs by (no weapons, its own sight, its own regeneration, its own ability list), lets a
burrowed stance **move** under its own locomotion and collision class, and gives Tunneling Claws and Glial
Reconstitution their effect on it.

A full plan is required (charter §6): a new mechanic for many units, new catalog data and a new upgrade effect.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-08 against `main` at
`63c02a2a` (checksum schema 80, `UnitOrder` tags to 29). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; the register rows of WP0 |
| Charter §3.3 and C5: no hardcoded identities; mechanics are capabilities read from data | Standing rule | D-1 to D-6: every rule reads `UnitModeSpec`, `AbilityUsage` or an upgrade effect, never a unit |
| Charter §1.2 and Q0182 (placeholder media only as an interim step when real media is planned) | Standing rule | §10, D-8 |
| Q0174 (b): Swarm media spending is on hold | Standing rule | §10, D-8: no clip is generated or requested |
| Q0173 (a), Q0175 (a): Swarm media and walkable burrowed tumors, scheduled with Swarm media (WP-S) | Read | §14 F-6 (the tumor is a structure footprint, not this plan's mode) |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0069: each `CAbilMorph` section drives its own subsystem; a mode's `cast_ticks` is the `Stats` section's end | Followed | §2.3, D-7; the sections not modelled are a registered minor deviation (B-342) |
| Q0190 (a): a genuine 5.0.14 fix may restate a matrix battle, each with a trace | Standing rule | §8: no world is predicted to move; any that does is a stop first (S-2) |
| Owner rules on movement (allies nudge only within the weapon band; Hold Position never moves; enemies never push) | Standing rule | D-5, P-10, P-11 |
| Q0162: no fitting to the test set; held-out sets are forbidden | Followed | §7: every bar is a property fixed here; no constant is tuned |
| Q0052 (sanctioned deviations) | Read; nothing there touches burrow | — |
| Open questions (0144, 0173, 0175, 0187, 0194, 0195, 0196) | Read 2026-12-08; only 0173 and 0175 touch Swarm units (above) | — |
| Plan `2026-12-08-liberator-defender-viking-landing` (WP1 to WP5 on `main`, `cd523e16`, schema 83) | **This plan builds on it** (§3.4, §11): its WP1 (directional `SwitchMode`), WP2 (`catalog/modes.rs`, `air_weapon_override: Some(None)`), WP3 (stance view) and WP4 (`StanceLocomotion` on a mode) come first | §3.4, §11 |
| Register numbers | B-320 was taken (B-68's); WP0 renumbered this plan's four rows to **B-342 to B-345** (Amendment 1) | WP0 |
| Owner question Q0197 (unburrow timing when a morph has no `Stats` section) | **Answered (a)**: the Lurker's precedent for all four (`docs/questions/closed/0197-unburrow-without-stats-section.md`) | §13, D-7, Amendment 1 |

---

## 1. Summary

| Item | Today (`main` `63c02a2a`) | After this plan |
|---|---|---|
| Burrow research | Absent | `burrow` (upgrade 83, the next free): 100/100, 1,786 ticks (100 Normal s), at the Hatchery analogue (`ancient_tree_dome`); one `UnlockAbility` per burrowing unit (D-6) |
| Units that burrow | The Lurker analogue only (no research) | Also the Drone, Zergling, Baneling, Roach, Ravager, Hydralisk, Queen, Infestor and Ultralisk analogues, each with a `burrowed` mode and a "Burrow" ability whose timings are 5.0.14's (§2.3, D-6) |
| What a mode may author | Immobility, cloak, `burrowed`, collision class, a ground weapon override `Some(Some(_))`; after the liberator plan also a locomotion (another plane), an air weapon override and a scan range | Also a **disarmed stance** (`ground_weapon_override: Some(None)`), a **sight** (`sight_radius_override`), a **life regeneration** (`hp_regen_per_tick`), an **ability list** (`abilities: StanceAbilities`), and a locomotion **on the same plane** for a burrowed stance (D-1 to D-4) |
| Burrowed movement | None (the Lurker is immobile) | The Infestor analogue moves burrowed at 0.112 per tick; the Roach analogue at 0 until Tunneling Claws (0.078747), plus Glial Reconstitution's 0.04704; a stance at zero speed takes no movement order and is not pushed (D-4, D-5) |
| Burrowed collision | One class, `BURROWED` (5.0.14 `Burrow`, `Land1`): ground units walk over it (B-93) | Unchanged for stationary burrowed units; a second, authored class `burrow_mover` (5.0.14 `RoachBurrow`, `Land7`) for the burrowed Infestor and the burrowed Roach with Tunneling Claws, so movers pass under ground crowds and over stationary burrowed units (D-5) |
| Upgrade effects | `ModifyUnitStat` changes speed in every stance | New `ModifyModeMotion { target_slug, mode_name, max_speed_delta, acceleration_delta, collision_class }`: Tunneling Claws (+0.078747, +3.136, `burrow_mover`), Glial Reconstitution's burrowed part (+0.04704) (D-4) |
| Burrowed regeneration | — | The burrowed Roach analogue regenerates 0.28 per tick (5.0.14 `LifeRegenRate 5`); every other burrowed stance keeps its archetype's 0.01531 (D-3) |
| Checksum | Schema 80 | **No hashed field planned**: the burrowed stance is the hashed `active_mode`, research is the hashed upgrade set, every new rule is derived. No schema step and no order tag unless stop rule S-5 fires (§6) |
| Client | Burrow/Unburrow entries for the Lurker by settled stance | The same shared entry pair for every burrowing unit, locked by research until Burrow is done; the research button at the Hatchery analogue; the burrowed look on every burrowed unit and the existing `burrow_trail` look on a moving one; media through the mode fallback (interim under Q0182) (§10) |
| Shipped worlds | — | **No trace moves**: no scenario, matrix battle, golden or harness world researches Burrow or orders a burrow (§8) |

---

## 2. What StarCraft II does

### 2.1 Sources

`SC2GameData` chain `core → liberty → swarm → void → voidmulti`, local copies in `~/scratch/combat_wp3_data/<layer>/`
(`libertymulti`, `swarmmulti` and `balancemulti` are not 5.0.14: catalog time audit §2.2, deviation-fixes A31.1).
Normal seconds become ticks by × 25 ÷ 1.4 (17.857 per Normal s); a speed per Normal s becomes per tick by × 1.4 ÷ 25;
an acceleration per Normal s² by × (1.4 ÷ 25)² (1000 → 3.136); a turn rate in degrees per Normal s by × 1.4 ÷ 25.
Channel ticks round to the nearest whole tick, as the Lurker row's 32.74 → 33 and 11.16 → 11 do. Secondary, for
confirmation only and never copied into shipped files: `~/scratch/sc2-wiki/starcraft-fandom/pages/Roach.wikitext`
(burrowed speed 3.14 Faster with both upgrades, regeneration "5 (burrowed)") and `Infestor.wikitext` (burrowed speed
2.8 Faster, burrowed sight 8).

| # | Fact | Source |
|---|---|---|
| S1 | The Burrow research: `LairResearch` `Research4`, `Time="100"`, 100 minerals, 100 gas, `Upgrade="Burrow"`; `LairResearch` is the Hatchery's, Lair's and Hive's research ability (as Pneumatized Carapace's is). No later layer of the chain overrides it | `liberty` AbilData:2391–2398 |
| S2 | `Burrow`'s affected units: Zergling, Queen, Baneling, Drone, Ultralisk, Roach, Infested Terran, Infestor, Hydralisk and their burrowed forms (`swarm`), then Swarm Host and Ravager (`voidmulti`) | `swarm` UpgradeData:12–31, `voidmulti` :59–64 |
| S3 | Every burrow-down morph of those units carries `Requirements="UseBurrow"`; the Lurker's (`BurrowLurkerMPDown`) carries none | `liberty` AbilData:2558, 2602, 2645, 2692, 2738, 2979, 3068, 3192; `void` :340; `voidmulti` :750 (Swarm Host); `swarm` :1657 (Lurker) |
| S4 | Burrowed unit types are `Cloaked` and `Buried`, ground plane, `Mover Burrowed`; detection reveals them as any cloaked unit | e.g. `liberty` UnitData:7273–7278 (Roach), 7642–7647 (Zergling) |
| S5 | Collision: `Burrow` is `Land1`, `RoachBurrow` is `Land7`, `Ground` is `Land2`. The burrowed Drone, Zergling, Baneling, Hydralisk, Queen, Ultralisk and Lurker collide with `Burrow` only; the burrowed Ravager and Roach (before Tunneling Claws) with `Burrow` only (`voidmulti` sets `Burrow 1`, `RoachBurrow 0`); the burrowed Infestor with `RoachBurrow` only. No burrowed type shares a flag with a ground unit, so ground units walk over every burrowed unit | `core` UnitData:4, 13, 18; `liberty` :7171, 7657, 9422, 7775, 11535, 8124, 775, 10171; `voidmulti` :1441–1442, 1500–1501 |
| S6 | Tunneling Claws (final): `RoachBurrowed` `Speed` +1.4062, `LifeRegenRate` +0 (the `swarm` layer's +5 is set to 0), `Acceleration` +1000, `Collide[Land1]` 0, `Collide[Land7]` 1 | `liberty` UpgradeData:778–787, `swarm` :318–323, `voidmulti` :552–559 |
| S7 | Glial Reconstitution (final): `Roach` `Speed` +0.75; `RoachBurrowed` `Speed` +0.84 | `liberty` UpgradeData:1922–1931, `voidmulti` :233–235 |
| S8 | `RoachBurrowed`: no `Speed` (0), `Acceleration 0` (`voidmulti`), turn rates the `CUnit` default 720°/s, `SpeedMultiplierCreep 1.3`, `LifeRegenRate 5`, `Sight 5`; abilities `BurrowRoachUp`, `stop`, `move`; its Stop button requires `PlayerHasTunnelingClaws`; the Attack slot is `move,AcquireMove` | `liberty` UnitData:7250–7310, `core` :39–40; `voidmulti` :1468–1501; `liberty` AbilData:3628 |
| S9 | `InfestorBurrowed`: `Speed 2` (`swarm`), `Acceleration 1000`, turn rates 999.8437°/s, `SpeedMultiplierCreep 1.3`, `Sight 8` (`voidmulti`), radius 0.625; abilities `stop`, `move`, `BurrowInfestorUp`, `NeuralParasite` (card), `InfestorEnsnare` and `AmorphousArmorcloud` (no card button); no `FungalGrowth` | `liberty` UnitData:10133–10199, `swarm` :1690–1692, `voidmulti` :838–874 |
| S10 | Other burrowed types have no weapon and these abilities only: Drone `BurrowDroneUp`; Zergling `BurrowZerglingUp`; Baneling `Explode`, `BurrowBanelingUp` (+`VolatileBurstBuilding`); Hydralisk, Ultralisk, Ravager their `…Up` only; Queen `stop`, `BurrowQueenUp` | `liberty` UnitData:7163, 7649, 9411–9412, 7766, 8115, 1067, 11523–11524; `voidmulti` :2197 |
| S11 | Burrowed sight: Drone 4, Zergling 4, Baneling 8, Roach 5, Ravager 5, Hydralisk 5, Queen 5, Infestor 8, Ultralisk 5 (unburrowed 8, 8, 8, 9, 9, 9, 9, 10, 9). Life, armour and radius equal the unburrowed type's | `liberty` UnitData:7162, 7648, 9410, 7279, 1061, 7765, 11522, 8114; `voidmulti` :874 |
| S12 | Burrowed regeneration: `LifeRegenRate 0.2734` on every burrowed type (as unburrowed) except `RoachBurrowed`'s 5 | `liberty` UnitData:7142, 7262, 7630, … |
| S13 | Loading: the default `CAbilTransport` target filter excludes `Buried`, as do the Overlord's, Warp Prism's and Medivac's | `core` AbilData:1202; `void` :291, 989, 1514; `voidmulti` :698 |
| S14 | Unburrow autocast: `BurrowBanelingUp`, `…HydraliskUp`, `…RoachUp`, `…ZerglingUp`, `…QueenUp`, `…UltraliskUp`, `…RavagerUp` carry `Flags AutoCast` but not `AutoCastOn`: off by default | plan `2026-12-07-autocast-toggle` §2 table; `liberty` AbilData:2578–2597 |
| S15 | Abduct unburrows its target (`InstantUnburrow`) | `swarm` EffectData:222–225; already built (`CancelOrders((force_unburrow: true))`, `ability_effects.ron`) |

### 2.2 The morphs, section by section

`CAbilMorph` sections in Normal seconds (Down: `Actor` duration, `Collide` delay, `Stats` delay; Up: `Actor` duration,
`Stats` duration), with the layer that sets each final value. Every down morph is `Interruptible` with a Cancel
button except the Ultralisk's; every down morph but the Roach's and Ravager's (and the Infestor's) has
`SuppressMovement`.

| Unit (analogue) | Down `Actor` / `Collide` / `Stats`, `RandomDelayMax` | Up `Actor` / `Stats`, `RandomDelayMax` | Sources |
|---|---|---|---|
| Drone (`nectar_worker`) | 1.333 / 0.8332 / 1.1665, 0.25 | 1 / 0.4443, 0.25 | `liberty` AbilData:2598–2640 |
| Zergling (`razor_mantis`) | 1.333 / 0.5556 / 1, 0.3703 | 0.5 / —, 0.1125 (`Abils` delay 0) | `liberty` :2734–2780, `voidmulti` :263–273 |
| Baneling (`volatile_tick`) | 1 / 0.5556 / 1, 0.3703 | 1 / —, 0.5 | `liberty` :2554–2597 |
| Roach (`rhino_beetle`) | 0.5556 / 0.5556 / 0.5556, 0.1 | 0.4443 / 0.4443, 0.1 | `liberty` :2688–2733 |
| Ravager (`mortar_stag`) | 0.5556 / 0.5556 / 0.5556, 0.1 | 0.4443 / 0.4443, 0.1 | `void` :337–382 |
| Hydralisk (`thorn_viper`) | 1.333 / 0.5556 / 1.166, 0.3703 | 0.5 / 0.2221, 0.1125 | `liberty` :2641–2687, `voidmulti` :130–144 |
| Queen (`hive_matron`) | 0.8332 / 0.5556 / 0.6665, 0.25 | 1 / 0.4443, 0.5 | `liberty` :2975–3021 |
| Infestor (`mycelium_shaman`) | 0.5 / 0.5 / 0.5, 0.3703 | 0.875 / 0.875, 0.125 | `liberty` :3064–3110, `voidmulti` :166–180 |
| Ultralisk (`stag_behemoth`) | 1.25 / 0.9375 / 1.1457, 0.25 | 1.25 / —, 0.5 | `liberty` :3188–3232, `voidmulti` :218–260 |

### 2.3 The channels this plan builds (Q0069)

A mode's `cast_ticks` is the `Stats` section's end; where an up morph has no `Stats` section, the `Actor` section's
end, as the Lurker analogue's unburrow (0.625 s → 11 ticks, plan deviation-fixes Amendment 22) already does
(**the open point of the draft question Q0197**, §13). Random extras are the `RandomDelayMax` in ticks, unrounded,
as the Lurker row's 4.4643.

| Analogue | `cast_ticks` | `cast_random_delay_max_ticks` | `leave_cast_ticks` | `leave_random_delay_max_ticks` |
|---|---|---|---|---|
| `nectar_worker` | 21 (20.83) | 4.4643 | 8 (7.93) | 4.4643 |
| `razor_mantis` | 18 (17.86) | 6.6125 | 9 (8.93, `Actor`) | 2.0089 |
| `volatile_tick` | 18 (17.86) | 6.6125 | 18 (17.86, `Actor`) | 8.9286 |
| `rhino_beetle` | 10 (9.92) | 1.7857 | 8 (7.93) | 1.7857 |
| `mortar_stag` | 10 (9.92) | 1.7857 | 8 (7.93) | 1.7857 |
| `thorn_viper` | 21 (20.82) | 6.6125 | 4 (3.97) | 2.0089 |
| `hive_matron` | 12 (11.90) | 4.4643 | 8 (7.93) | 8.9286 |
| `mycelium_shaman` | 9 (8.93) | 6.6125 | 16 (15.63) | 2.2321 |
| `stag_behemoth` | 20 (20.46) | 4.4643 | 22 (22.32, `Actor`) | 8.9286 |

### 2.4 The stances this plan builds

| Analogue | Sight | Regen per tick | Weapons | Orders (stop, hold, A) | Abilities kept | Motion and class |
|---|---|---|---|---|---|---|
| `nectar_worker` | 4 | archetype | none | (false, false, None) | none | immobile; `BURROWED` |
| `razor_mantis` | 4 | archetype | none | (false, false, None) | none | immobile; `BURROWED` |
| `volatile_tick` | 8 (= archetype, no override) | archetype | none | (false, false, None) | none (no `Explode` exists, B-344) | immobile; `BURROWED` |
| `rhino_beetle` | 5 | **0.28** | none | (true, true, ScanMove) once mobile | none | speed 0, acceleration 0, turn 40.32°/tick; `BURROWED`; Tunneling Claws: +0.078747, +3.136, `burrow_mover`; Glial: +0.04704 |
| `mortar_stag` | 5 | archetype | none | (false, false, None) | none (bile is not on `RavagerBurrowed` in the chain) | immobile; `BURROWED` |
| `thorn_viper` | 5 | archetype | none | (false, false, None) | none | immobile; `BURROWED` |
| `hive_matron` | 5 | archetype | none | (true, false, None) | none | immobile; `BURROWED` |
| `mycelium_shaman` | 8 | archetype | none | (true, true, ScanMove) | none (Neural Parasite is R8, deferred) | 0.112, 3.136, turn 55.99°/tick; `burrow_mover` |
| `stag_behemoth` | 5 | archetype | none | (false, false, None) | none | immobile; `BURROWED` |

All are `is_cloaked: true`, `burrowed: true`. The Roach's regeneration is 5 × 1.4 ÷ 25 = 0.28 (regeneration plan §14
F-1); the others' 0.2734 equals the archetype's 0.01531. Every burrowed creep multiplier (1.3) equals the
archetype's.

---

## 3. Diagnosis (on `main` `63c02a2a`, read from the code)

### 3.1 What exists and is reused

- **Modes.** `UnitModeSpec` (`sim_types/src/commands.rs`) with `cast_ticks`, `leave_cast_ticks`, the random extras,
  `is_immobile`, `unpushable`, `is_cloaked`, `burrowed`, `collision_class`, `ground_weapon_override`, `orders:
  StanceOrders`; the RON mirror `UnitModeSpecDef` (`sim_core/src/catalog.rs`). The Lurker analogue's `burrowed` mode
  (`units.ron`, `burrow_scorpion`) is the precedent row.
- **Switch.** `UnitOrder::CastAbility` on a `ToggleMode` ability; `admit_cast`, `commit_cast` and
  `mode_channel_ticks` (`world/abilities.rs`), `Entity::begin_mode_channel`, `apply_mode_transition`, `leave_mode`,
  `settled_mode`, `is_burrowed` (`entity.rs`); the channel counts down in `upkeep_entity` (`world/upkeep.rs`).
  Hashed: `active_mode`, `channeling_remaining_ticks`, `pending_ability`, `is_immobile`, `unpushable`, `is_cloaked`
  (`checksum/encoding.rs`).
- **Research gate.** `UpgradeEffect::UnlockAbility { target_slug, ability_slug }`: an ability is locked while any
  upgrade unlocks it for the unit and its owner has not researched one (`is_ability_unlocked`,
  `world/upgrade_stats.rs`). The view publishes locks (`PlayerView::ability_locks`) and the card shows
  `CardLock::NeedsResearch`.
- **Concealment and detection.** `is_concealed()`; `is_cloak_revealed`, `shown_to`, `is_entity_targetable`
  (`target_acquisition.rs`); `presentation::concealment` returns `Concealment::Burrowed` for a concealed unit in a
  burrowed mode. Nothing in targeting reads "burrowed"; it reads concealment. Reused unchanged (D-9).
- **Collision.** `collision_class_of` (`movement/mod.rs`): the mode's authored class, else `BURROWED` when
  `is_burrowed`, else the archetype's, else the layer's. `CollisionClass::touches` is equality; authored class names
  take indices from 3 (`sim_types/src/ids.rs`, plan `2026-11-25-collision-classes`). Every pair search, grid, ring
  and Horizon pass is per class. So a burrowed Lurker already does not block ground units (B-93).
- **Card.** `mode_holders`, `mode_side`, `mode_entry` (`client/src/battle_hud/card.rs`): modes of one name share one
  `ModeId` and one entry pair across archetypes; an entry is locked by research only when every contributor is.
- **Looks.** `client/src/effects/stance.rs` draws `burrow_dig`, `burrow_emerge`, `burrow_mound` from the snapshot's
  concealment and stance; `burrow_trail` exists (`effects.ron`) and no unit uses it yet.
- **Force unburrow.** `cancel_orders_by_effect(…, force_unburrow)` (Abduct).

### 3.2 What is missing

1. **A disarmed stance.** `catalog/validation.rs` refuses `ground_weapon_override: Some(None)` ("no simulation
   effect"); the liberator plan's D-2 enables `air_weapon_override: Some(None)` but keeps the ground refusal.
2. **A stance sight.** `sight_radius_override` is refused; `collect_sights` (`world/vision.rs`) reads the archetype
   (through `sight_radius_from_upgrades`).
3. **A stance regeneration.** `upkeep_entity` reads `arch.hp_regen_per_tick` only.
4. **A stance ability list.** `AbilityUsage::in_mode` limits an ability *to* one mode; nothing limits a mode to
   some abilities, so a burrowed Queen analogue could Inject Larva and a burrowed Infestor analogue cast Fungal
   Growth.
5. **Mobility in a burrowed stance, changed by research.** The liberator plan's `StanceLocomotion` (D-5) gives a mode
   its own motion, but its validation requires a different plane, no upgrade reaches a stance's motion
   (`effective_max_speed` reads the archetype and `ModifyUnitStat`, which applies in every stance), and no upgrade
   changes a collision class.
6. **Zero speed as immobility.** A stance whose speed is zero must take no movement order and not be pushed, and
   start moving when the research completes while it is settled (5.0.14 changes the unit type's speed live).
7. **Loading refuses buried units** (S13): **verify** what `TransportSpec`'s admission reads today (plan
   `2026-12-07-transport-unload-cadence`); it must refuse a burrowed unit.
8. **The data**: the research row, nine modes and abilities, Tunneling Claws' and Glial's effects.

### 3.3 Shipped use

No scenario, start loadout, matrix side or harness world researches Burrow (the matrix sides research by explicit
slug, `sim_fixtures/src/matchup.rs`), and `EnterModes` is used only by `showcase_effects.ron` for player 0, whose
loadout (`showcase_siege_line`) has no unit that gains a mode. Only the Roach analogue among the nine has media
(`assets/videos/rhino_beetle_*.mp4`); the others are refused by the client (`CardLock::NoMedia`) and no shipped match
fields a Swarm side (Q0182 (a)). **WP0 confirms each.**

### 3.4 Order against plan `2026-12-08-liberator-defender-viking-landing`

That plan (Proposed) changes the same machinery first, and this plan builds on what it adds instead of adding a
second version of it:

| Liberator WP | What it gives this plan | This plan's WP that needs it |
|---|---|---|
| WP1 | `UnitOrder::SwitchMode` with `ModeDirection` (B-95); `enter_modes` and the client on `SwitchMode` | WP1 (the burrow switches are `SwitchMode`; no new order tag) |
| WP2 | `catalog/modes.rs` (mode validation), `air_weapon_override: Some(None)`, `Entity::siege_weapon` generalised to both overrides | WP1 (the disarmed stance extends it to the ground override) |
| WP3 | The stance view `Entity::locomotion(arch)`, every plane and motion reader through it | WP2 (a burrowed stance's motion is read there) |
| WP4 (mechanism commit) | `StanceLocomotion` on a mode; the layer-memory reset at a transition | WP2 |
| WP5 | Card entries by direction for new stances | WP4 (client) |

**If the liberator plan is withdrawn or reordered**, this plan's WP1 and WP2 stop (S-7) and an amendment restates
them against `main` (the mechanisms would then be added here, with the liberator plan's designs).

---

## 4. Design decisions

### D-0. Burrowed stances are modes, not morphs

5.0.14 makes each burrowed form its own unit type bound by `LeaderAlias` and friends (S8, S9), exactly as the
Lurker's, Siege Tank's, Liberator's and Viking's stances, which this codebase already models as **modes**
(liberator plan D-0). A mode keeps the archetype's identity, media, selection and supply; the channel, random extra,
settled stance, card pair by direction and mode media fallback already exist. Burrow is the ninth to twelfth user of
that machinery; nothing here is specific to a unit.

### D-1. A disarmed stance and a stance sight (mode data)

`UnitModeSpec` accepts, in `catalog/modes.rs` (the liberator plan's file):

- `ground_weapon_override: Some(None)`: the stance has no ground weapon. Together with `air_weapon_override:
  Some(None)` (liberator D-2) the stance is **disarmed**: `stance_armed` is false, acquisition skips it, an attack
  order is refused as for any unarmed unit, and its `orders.attack` must not be `Attack` (validation). A mode that
  removes the ground weapon and keeps an air one is allowed (no shipped row does).
- `sight_radius_override: Some(r)` (now supported; `r` positive, world units): `collect_sights` reads the settled
  stance's sight (the active mode's override, else the archetype's), then applies sight upgrades as today. The
  change at a transition recasts the source exactly as a sight upgrade does (`sees_the_same` compares
  `sight_radius`). Detection radius stays the archetype's (no burrowed detector exists).

The stance's weapons, sight and everything below switch together at the channel's end (Q0069; B-342).

### D-2. A stance ability list

```rust
/// Which of its archetype's abilities a unit may use in one stance (plan `2026-12-08-zerg-burrow`
/// D-2): 5.0.14 gives each morphed unit type its own `AbilArray` (`QueenBurrowed` carries `stop` and
/// `BurrowQueenUp` only, `liberty` UnitData:11523–11524). Catalog data, not hashed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StanceAbilities {
    /// Every ability the archetype has (today's behaviour for every mode).
    #[default]
    All,
    /// Only the named abilities (by `AbilitySpec::name`), plus the `ToggleMode` ability that leaves
    /// this mode and any ability whose `AbilityUsage::in_mode` names this mode.
    Only(Vec<String>),
}
```

- `UnitModeSpec::abilities: StanceAbilities`, `#[serde(default)]`, so every existing mode is unchanged.
- **One predicate**, `UnitArchetype::stance_admits_ability(stance: Option<&UnitModeSpec>, index) -> bool`, read
  by `admit_cast` (player casts, queued casts when they reach the front), by the autocast engine (plan
  `2026-12-07-autocast-toggle`; **verify** that autocast already passes through `admit_cast`), and by the client's
  card and admission mirror. A refused ability gets the typed refusal `CastRejection::NotInThisStance` (**verify**
  the enum's name).
- Validation: every name in `Only` names an ability of the archetype that is not a `ToggleMode`; a mode's own leave
  toggle is always admitted.
- All nine burrowed modes author `abilities: Only([])` (S9, S10: none of their kept abilities exists in our roster).

### D-3. A stance regeneration (regeneration plan §14 F-1)

`UnitModeSpec::hp_regen_per_tick: Option<SimScalar>`, `#[serde(default)]` (life per tick, `None` keeps the
archetype's). `upkeep_entity` reads the **active** mode's rate (the mode the unit is in, not the one it will settle
in): a unit regenerates at its burrowed rate from the end of its burrow channel to the end of its unburrow channel,
which is when 5.0.14 swaps the unit type (`Stats`). The delay stays the archetype's (`hp_regen_delay_ticks`; Zerg has
none, regeneration plan S7). Docked hangar members (`regenerate_docked`) have no modes and are untouched.
Validation: non-negative; a structure's mode has none.

### D-4. Motion in a burrowed stance, and research that changes it

1. **Locomotion on the same plane.** A mode with `burrowed: true` may author a `StanceLocomotion` (liberator D-5)
   whose plane is the archetype's own (ground). The liberator validation "its plane differs from the archetype's"
   becomes "differs, unless the mode is `burrowed`"; a burrowed mode's locomotion must be `Ground` and the archetype
   ground. Such a mode has `is_immobile: false`. Its `max_speed` and `acceleration` may be zero.
2. **`UpgradeEffect::ModifyModeMotion`** (new; `sim_types/src/upgrades.rs` and the RON mirror):

   ```rust
   /// Changes how a unit type moves in one stance (plan `2026-12-08-zerg-burrow` D-4): 5.0.14
   /// upgrades that name a morphed unit type's `Speed`, `Acceleration` or `Collide` (Tunneling
   /// Claws on `RoachBurrowed`, `voidmulti` UpgradeData:552–559). Speeds world units per tick,
   /// accelerations world units per tick².
   ModifyModeMotion {
       /// Archetype slug.
       target_slug: String,
       /// The mode whose locomotion changes; it must author one (validated).
       mode_name: String,
       /// Added to the stance's `max_speed`.
       max_speed_delta: SimScalar,
       /// Added to the stance's `acceleration` (and its `deceleration`, Q0067).
       acceleration_delta: SimScalar,
       /// The collision class the stance takes instead of its own; `None` keeps it.
       collision_class: Option<String>,
   },
   ```

   Validation: the archetype and its mode exist, the mode authors a locomotion; deltas non-negative; at most one
   effect per (archetype, mode) sets a class.
3. **The effective stance motion.** One reader, `SimWorld::stance_motion(entity, arch) -> StanceMotion { max_speed,
   acceleration, deceleration, collision_class }`: the stance locomotion (`Entity::locomotion`, liberator D-7) plus
   the owner's researched `ModifyModeMotion` deltas for the active mode (and `ModifyUnitStat` speed deltas for the
   **default stance only**, as today), and the class override if any. `effective_max_speed` and
   `MotionPolicy::resolve` (`movement/mod.rs`, which today calls `collision_class_of`) take it. Units with no active
   mode return at once.

   ```
   // PERFORMANCE RATIONALE:
   // Why: MotionPolicy::resolve runs per body per tick; a scan of the owner's upgrades for every
   //   body would multiply its cost.
   // What: the catalog precomputes, per (archetype, mode), the list of ModifyModeMotion effects
   //   that name it (usually empty); resolve reads it only for a unit in such a mode and tests the
   //   owner's researched set by upgrade id (a BTreeSet lookup) for each entry.
   // Trade-off: a small per-catalog table and one more indirection in the catalog.
   ```
4. **`ModifyUnitStat` and stances.** Its `move_speed_delta` applies to the default stance (unchanged for every
   shipped row: no unit with a locomotion-authoring mode has a speed upgrade today, so no world moves). Its other
   deltas (life, armour, sight, range, cooldown, bonus) still apply in every stance, as 5.0.14 lists both unit types
   in those upgrades (Chitinous Plating names `UltraliskBurrowed`'s armour beside the Ultralisk's, `liberty`
   UpgradeData:992–1004).

**Data.** Tunneling Claws: `ModifyModeMotion(target_slug: "rhino_beetle", mode_name: "burrowed", max_speed_delta:
0.078747, acceleration_delta: 3.136, collision_class: Some("burrow_mover"))` (S6). Glial Reconstitution keeps its
`ModifyUnitStat` (+0.042, default stance) and gains `ModifyModeMotion(…, max_speed_delta: 0.04704,
acceleration_delta: 0.0, collision_class: None)` (S7). Tunneling Claws' regeneration add is 0 in 5.0.14 (S6), so it
authors none.

### D-5. Burrowed bodies in collision and the `Horizon` pipeline

- **Classes.** Stationary burrowed stances keep `BURROWED` (5.0.14 `Burrow`). The burrowed Infestor analogue authors
  `collision_class: Some("burrow_mover")` (5.0.14 `RoachBurrow`); the burrowed Roach analogue is `BURROWED` until
  Tunneling Claws gives it `burrow_mover` (S5, S6). This is 5.0.14's flag sets exactly: the three sets (`Ground`,
  `Burrow`, `RoachBurrow`) are disjoint for these units, so one class per body suffices.
- **Consequences, all by the existing per-class rule:** ground units walk over every burrowed unit and every
  burrowed mover passes under ground crowds; a burrowed mover passes over stationary burrowed units; burrowed movers
  steer round, push and block each other. Structures and terrain still block a burrowed mover (they are terrain and
  footprints, not bodies), through the ground layer's navigation mesh with the stance's terrain radius.
- **`Horizon` and the other pipelines** need no change: a burrowed mover is a ground-layer body of class
  `burrow_mover`; every pass reads its class's grid and steering lists (`horizon_pass.rs`, `horizon_band.rs`,
  `frontier.rs`, `ring.rs`, `locomotion.rs`, `follow.rs`, the solver). Ally nudges, stall rules and press rules apply
  among `burrow_mover` bodies only. **P-9** proves the separation as identity: a ground crowd's trace is byte-equal
  with and without burrowed movers crossing it. If a pass turns out to read the ground class directly, it is a
  Horizon defect, not a burrow rule: stop rule S-3 and a Horizon amendment (numbers at WP0, 2026-12-09: Amendment 35,
  §39, WP90, S-H116, evidence §10.52; verify at the time).
- **Zero speed (rule M).** A unit whose settled stance is not `is_immobile` but whose effective `max_speed` is zero
  (the burrowed Roach before Tunneling Claws) is treated as anchored for movement: it takes no Move, Patrol, Scan
  Move, smart move or Stop (typed refusal `OrderRejection::StanceCannotMove`, **verify** the enum; 5.0.14 gates the
  Stop button on `PlayerHasTunnelingClaws`, S8, and its `move` does nothing at speed 0), its Hold Position is
  accepted and does nothing, and it is not pushed (the push admission, `movement/mod.rs`'s displacement and contact
  passes, read `stance_motion` instead of the hashed `unpushable` for such a stance). When the owner completes the
  research, the next tick's `stance_motion` gives the speed: a settled burrowed Roach moves without re-burrowing.
- **The layer memory reset** of the liberator plan (D-6) is applied at every transition that **changes the class**
  (burrow and unburrow, and the class change a completed research causes for a settled unit), so no per-unit
  movement memory (funnel, Horizon's per-unit memory, contact pair state) survives into the other class. **Verify**
  in WP0 what the Lurker's transition does today; it changes class already.
- **Burrowing on top of a burrowed body** (5.0.14 `IgnorePlacement 0` on the down morphs) and **emerging into a
  crowd**: at the channel's end the body appears in its new class, possibly overlapping bodies of that class. The
  existing contact rules resolve the overlap as for an unloaded or produced unit (**verify** in WP0 which rule the
  transport plan's unload uses: the newcomer is moved, never an enemy, owner rule). **P-10** and **P-11** bound
  the time an overlap may last; if the existing rules leave one, stop rule S-4.

### D-6. The Burrow research and the nine rows

- **Upgrade row** `burrow` (`upgrade_id: 83`, the next free; WP0 verifies): `faction: "sylvan_swarm"`, `level: 1`,
  100/100, `research_ticks: 1786`, `researched_at: "ancient_tree_dome"` (the Hatchery analogue, as Pneumatized
  Carapace; the Lair and Hive analogues research it by the same rule that row uses, **verify**),
  `requires_structures: []` (5.0.14's `LearnBurrow` requirement is not in the data copies; **verify** against the
  requirement data in WP0, default none). Effects: one `UnlockAbility(target_slug, ability_slug: "Burrow")` for each
  of the nine slugs. The Lurker analogue is not listed (S3), so its burrow stays free.
- **Per row**: an ability `(name: "Burrow", target_kind: ToggleMode, effect: SwitchMode(mode_name: "burrowed"),
  leave_name: Some("Unburrow"))` appended **after** the existing abilities (indices of existing abilities and their
  hashed cooldown slots do not move), and a mode `burrowed` with §2.3's timings and §2.4's stance. Each line carries
  its §2 citation as a comment, as the Lurker row does. The four-slot limit of `Entity::ability_cooldowns` holds (the
  Queen analogue reaches 3, the Infestor analogue 2; S-8).
- **Not stated per row**: `burrowed: true` implies nothing by itself; every row authors `is_cloaked: true`,
  `is_immobile` (true except the Roach and Infestor analogues), `unpushable` (same), the weapons `Some(None)` for
  each weapon the archetype has, `abilities: Only([])`.

### D-7. Timing and the sections not modelled

Weapons, sight, cloak, collision, regeneration, orders and abilities switch together at the channel's end (Q0069).
5.0.14 switches collision earlier on several down morphs (`Collide` 0.5556 s against `Stats` 1 s for the Zergling:
a ground unit may walk through a burrowing Zergling 8 ticks sooner) and lets the Roach, Ravager and Infestor keep moving
into their burrow (no `SuppressMovement`); ours halt at the channel's start. Registered as one minor deviation (B-342).
The up morphs without a `Stats` section follow the Lurker's precedent (the `Actor` end), as the owner answered Q0197
(a): an unburrowing Zergling, Baneling or Ultralisk stays hidden until its unburrow animation ends, which keeps
unburrow stealth (Baneling mines, for example).

### D-8. Media

- No clip is generated or requested (Q0174 (b)). A burrowed stance without its own atlas is drawn from the unit's
  default atlas with the stance looks (`burrow_dig`, `burrow_mound`, `burrow_emerge`) through the existing mode
  fallback (`client/src/media.rs`); a moving burrowed unit also draws `burrow_trail`. This is the interim
  presentation the owner allows under Q0182's clarification, recorded here and in the register (B-345), not hidden.
- Of the nine analogues only `rhino_beetle` has media today, so only its burrow is visible in a match; the others
  are built and tested in the simulation and stay unplayable in the client (`CardLock::NoMedia`) until Swarm media
  exists (Q0182 (a)).
- When Swarm media resumes, each burrowing unit's `<slug>-burrowed_{enter,idle,leave}` (and `walk` for the two
  movers) joins that batch; the mode media pipeline exists (the Lurker's four clips).

### D-9. Visibility and detection

- Every burrowed stance is `is_cloaked: true`; the existing rules make an undetected burrowed enemy invisible and
  untargetable, a detected one a normal ground target, and an area still strikes it (cloak rules, unchanged). The
  snapshot's `Concealment::Burrowed` and the fog rule (an undetected burrowed enemy draws nothing) are reused.
- **Loading (S13):** a burrowed unit cannot board a transport: the transport admission refuses a unit whose active
  mode is `burrowed` (typed, **verify** the enum), a property of the mode, not of a unit.
- **Abduct** already unburrows (S15); a generic burrowed scratch unit joins its test.
- Not modelled: whether 5.0.14 shows any trace of a moving burrowed unit to an enemy (F-11).

---

## 5. What is published

- `RenderSnapshot`: nothing new. Concealment and stance already carry the burrowed state; a moving burrowed unit's
  velocity is in the snapshot, which the client reads for `burrow_trail`.
- `PlayerView`: the existing `ability_locks` carry the Burrow lock per (unit type, ability index); `mode_states`
  carry the settled stance. A refused movement order (rule M) reaches the feed through the existing refusal path.
- `published_actions.rs`: the "Burrow" abilities publish as today's mode toggles (the Lurker's precedent).

---

## 6. Determinism and checksum

- **No new hashed state.** The burrowed stance is `active_mode` and the channel; research is the player's upgrade
  set; the stance's sight, regeneration, abilities, motion and class are derived from the catalog and those. The
  random extras use the existing draw (`mode_channel_ticks`), one per channel.
- **No schema step and no order tag** are planned: the switches are `SwitchMode` (liberator WP1). If a package finds
  it must hash a field (stop rule S-5), the schema is the **next free at merge** (at WP0: `main` is at 83, the
  liberator plan's; 84 and 85 are claimed by other branches, so 86 provisionally), with a trace-identity probe before
  re-recording, as the liberator plan §6.
- **Goldens and pinned checksums pass unchanged**: no shipped world researches Burrow; appended abilities do not
  move existing indices; catalog data is not hashed. A changed byte is stop rule S-2.
- **Order independence:** `stance_motion`, the stance predicates and the regeneration read only the unit, its owner's
  research and the catalog; the movement order-rotation probe gives identical checksums for offsets 0, 1 and 7 on
  the worlds of P-9 and P-16.
- **Throughput:** `MotionPolicy::resolve` gains one `Option` test for units without a mode; WP2 and WP3 report every
  release benchmark row (callgrind instructions per tick); a row more than 1 % above base is S-6.

---

## 7. Acceptance: principled properties (fixed before implementation)

Mechanism properties use scratch archetypes in the tests (no shipped row), so WP1 and WP2 are latent.

| # | Property | WP |
|---|---|---|
| P-1 | A disarmed stance (both overrides `Some(None)`) acquires nothing, refuses an attack order, is not counted armed by `stance_armed`; leaving the mode restores the weapons | 1 |
| P-2 | A stance sight takes effect at the channel's end and is restored at the leave channel's end; a sight upgrade adds to it; the vision recast happens on the transition tick (cell counts before and after) | 1 |
| P-3 | A stance regeneration applies from the burrow channel's end to the unburrow channel's end, not before or after; the archetype's rate otherwise; full life is not exceeded | 1 |
| P-4 | `abilities: Only([])` refuses every other ability, typed, for a player cast, a queued cast reaching the front and an autocast; the leave toggle and an `in_mode` ability are admitted; `All` changes nothing (every existing mode test unchanged) | 1 |
| P-5 | Validation: each new refusal (attack command `Attack` on a disarmed stance, unknown name in `Only`, a non-burrowed same-plane locomotion, `ModifyModeMotion` on a mode without locomotion, two class overrides) is a typed `CatalogError` | 1, 2 |
| P-6 | Ground units cross a stationary burrowed unit's cell without steering (same path and ticks as on an empty map, under `Horizon` and `Solver`); a burrowed mover crosses a stationary burrowed unit likewise; two burrowed movers steer round each other | 2 |
| P-7 | Rule M: a burrowed stance at speed 0 refuses Move, Patrol, Scan Move, smart move and Stop (typed), is not displaced by a pushing ally of its class, and after the owner's research completes while it is settled it moves at the new speed on the next tick | 2 |
| P-8 | `ModifyModeMotion` changes speed, acceleration and class in the named mode only; the default stance's speed is unchanged; the creep multiplier applies to the stance speed; `ModifyUnitStat` speed applies to the default stance only | 2 |
| P-9 | **Separation as identity:** 40 ground units walking through a lane are byte-identical (positions every tick) with and without 8 burrowed movers crossing the lane; every mover reaches its goal within 1.5 × its straight-line time at its speed, and none stalls (no tick at zero speed while it has a path) | 2 |
| P-10 | Emerging: a burrowed unit unburrowing under an allied crowd and under an enemy crowd leaves no overlap after 25 ticks; no enemy body is moved by it (owner rule) | 2 |
| P-11 | Burrowing onto a stationary burrowed body leaves no overlap after 25 ticks and moves neither body farther than the sum of their radii | 2 |
| P-12 | A burrowed unit cannot board a transport (typed); a force unburrow (Abduct) works on a scratch burrowed unit | 1 |
| P-13 | A burrowing harvester drops its harvest task and carries its cargo; while burrowed it takes no harvest or build order; unburrowed it is idle | 1 |
| P-14 | Each of the nine rows: Burrow is locked before the research (view and admission), admitted after; the channel lasts §2.3's ticks plus a draw in `[0, max]` in each direction; the Lurker analogue's burrow is never locked | 3 |
| P-15 | The burrowed Roach analogue regenerates 0.28 per tick, unburrowed 0.01531; Tunneling Claws does not change it | 3 |
| P-16 | The burrowed Roach analogue: immobile without Tunneling Claws; 0.078747 per tick with it; 0.125787 with Glial too; × 1.3 on creep; class `BURROWED` then `burrow_mover` | 3 |
| P-17 | The burrowed Infestor analogue moves at 0.112 per tick with only Burrow researched and cannot cast Fungal Growth | 3 |
| P-18 | §2.4's sight, orders and kept abilities per row, as a table test against the catalog (reference values with citations, `catalog_reference_values_tests.rs`) | 3 |
| P-19 | Catalog: `runtime_catalog_tests.rs` (no recompilation for a new burrow row); C5 and C6 green | 3 |
| P-20 | **Worlds unchanged:** every golden checkpoint, pinned checksum, matrix battle (outcome and digest), clash, harness family digest (development seeds 1 to 1,000), showcase trace and client snapshot test equal WP0's base | 1, 2, 3 |
| P-21 | Movement order rotation (offsets 0, 1, 7) gives identical checksums on P-9's and P-16's worlds | 2, 3 |
| P-22 | Release benchmark: every row within 1 % of base, every row at or above 25 ticks per second | 2, 3 |

Client properties (WP4) are C-1 to C-6 in §10.

---

## 8. Worlds that move (predicted)

**None.** No shipped world researches Burrow, orders a burrow or contains a stance whose motion changes
(`ModifyUnitStat` speed rows touch no archetype with a locomotion mode; Glial's new effect acts only in a burrowed
stance). Catalog tests that count abilities, modes or upgrades change by design and are updated in WP3 with the new
counts: `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, the client's catalog and card tests that
select a Swarm unit (they gain a locked Burrow entry; **WP0 lists them by name**). Any measured world that moves is
stop rule S-2 first; only if the orchestrator then rules it a genuine 5.0.14 fix is it restated with a trace under
Q0190 (a).

---

## 9. Stop rules (fixed in advance)

| # | Trigger | Action |
|---|---|---|
| S-1 | WP1 or WP2 (latent mechanisms) changes any byte of a golden, pinned checksum, matrix digest, clash, harness digest, showcase or snapshot test | Stop; a default changed a reader's meaning; report the reader |
| S-2 | WP3 (data) moves any measured world | Stop; report the world, the first differing tick and the unit; no restatement without the orchestrator (Q0190 (a)) |
| S-3 | P-9 fails (a ground trace differs, or a mover stalls) | Stop; do not tune any movement constant; report the pass that reads across classes, for a Horizon amendment |
| S-4 | P-10 or P-11 leaves an overlap past 25 ticks, or moves an enemy | Stop; report the rule; a placement search at the transition (the liberator plan's landing search) is the candidate, decided by amendment |
| S-5 | A package must hash a new field | Stop; amendment takes the next free schema at merge, with a trace-identity probe |
| S-6 | A release benchmark row more than 1 % above base instructions per tick, or below 25 ticks per second | Stop; report the row |
| S-7 | Liberator WP1 or WP2 is not on `main` when this WP1 starts, or WP3 and WP4's mechanism commit when this WP2 starts | Stop; do not re-implement them here |
| S-8 | A burrowing row would hold more than four abilities | Stop; the slot arrays (`ability_cooldowns`, `ability_uses`) need a schema step first |

---

## 10. Client consequences

| # | Property | How it is checked |
|---|---|---|
| C-1 | A selection of burrowing units shows one Burrow entry, locked "needs research" until Burrow is researched, enabled after; settled burrowed units show Unburrow; a mixed selection with the Lurker analogue is enabled by the Lurker alone and sends the switch only to units that admit it | `card.rs` unit tests with scratch catalogs (the existing mode-entry tests' form) |
| C-2 | The Hatchery analogue's card offers the Burrow research with its cost and time | the research card tests (**verify** the file) |
| C-3 | A burrowed own unit draws the mound look; a moving one also the trail; a burrowing and an emerging one the dig and emerge looks | `effects/stance.rs` tests; one radv picture check of the Roach analogue, burrowed still and moving (the only analogue with media) |
| C-4 | An undetected burrowed enemy draws nothing; a detected one draws | the existing fog tests, extended to a moving burrowed unit |
| C-5 | Refused movement orders of rule M show the feed's refusal text; a burrowed unit's card has no attack entry when disarmed, and Move/Stop/Hold/Scan Move only as its stance takes them | `battle_pipeline/status.rs` and card tests |
| C-6 | The burrowed Roach analogue is drawn from its own clips with the stance looks (the mode fallback), and no new media file exists under `assets/` | `runtime_media_tests.rs` (the fallback is admitted only for modes, as today) |

Hotkeys stay positional (`COMMAND_CARD_KEYS`); the Burrow entry takes its position by the existing order of mode
entries.

---

## 11. Work packages (commit order)

Base: `main` with the liberator plan's WP1 and WP2 merged (this WP1), and its WP3 and WP4 mechanism commit merged
(this WP2); this WP4 after its WP5. Each implementation package hands back after `cargo gate quick` and the tests
it changed; a verifier runs `cargo gate package` on the final tree (Q0061). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`. WP2 touches `movement/`: the orchestrator runs it
only when no Horizon trial is running.

### WP0: records and base (XS; docs and scratch)

- `DESIGN.md` §4: B-38 and B-68's R9 point to this plan. Register (renumbered at WP0 from the draft's B-320
  to B-323, Amendment 1):
  - **B-342** (minor deviation, kept): "Burrow morphs switch collision, weapons, sight, cloak, regeneration, orders
    and abilities together at the `Stats` section's end; 5.0.14 switches collision at the `Collide` section
    (earlier on the Drone, Zergling, Baneling, Hydralisk, Queen and Ultralisk analogues' burrow, `liberty`
    AbilData:2554–3232, `voidmulti` :218–260) and lets the Roach, Ravager and Infestor analogues move into their burrow (no
    `SuppressMovement`, `liberty` :2688–2710, :3064–3086, `void` :337–359); ours halt at the channel's start."
  - **B-343** (open): "No unburrow autocast: 5.0.14's `BurrowBanelingUp`, `…HydraliskUp`, `…RoachUp`,
    `…ZerglingUp`, `…QueenUp`, `…UltraliskUp` and `…RavagerUp` can be set to unburrow by themselves near an enemy
    (`Flags AutoCast`, off by default; `liberty` AbilData:2578–3232, `void` :360–382). The default behaviour is the
    same; the toggle is missing (plan `2026-12-07-autocast-toggle` F-4)."
  - **B-344** (open): "The Baneling analogue has no Explode command: 5.0.14 carries `Explode` on `Baneling` and
    `BanelingBurrowed` (`liberty` UnitData:9411), so a burrowed Baneling analogue cannot detonate."
  - **B-345** (interim, Q0182): "Burrowed stances have no clips of their own; they are drawn from the unit's clips
    with the burrow looks. Swarm media is on hold (Q0174 (b))."
  - B-97 gains a sentence: the new burrows are `Interruptible` with a Cancel button too, except the Ultralisk's.
- Base records in `~/scratch/burrow/`: matrix results at the seeds of record, harness family digests for seeds 1 to
  1,000, the `showcase_effects` trace, clash digests, release benchmark rows (P-20, P-22).
- Confirm §3.3 (shipped use), the four **verify** items of D-5 and D-9 (Lurker's class change at transition, the
  overlap rule for a newcomer, the transport admission, the enum names), the research row's `researched_at` rule,
  and the list of tests §8 expects to change.

### WP1: stance data (M; `sim_types`, `sim_core`, client callers; latent)

D-1, D-2, D-3, D-9's loading rule, validation (P-5's WP1 rows). Mechanism with scratch archetypes; no shipped row
changes. Tests P-1 to P-5, P-12, P-13, P-20. Gate catalog: a path rule "burrow" in `crates/gate/suites.ron` (paths
the new and changed files of §12; targets `sim_core/burrow_stance_tests`, `sim_core/burrowed_motion_tests`,
`sim_core/burrow_research_tests`, the `catalog` unit tests, `client/lib`; **verify** the target syntax).

### WP2: burrowed motion (M; `sim_types`, `sim_core`; latent)

D-4, D-5. `ModifyModeMotion`, `stance_motion`, rule M, the class-change memory reset, the same-plane burrowed
locomotion validation. Scratch archetypes and a scratch upgrade. Tests P-5's WP2 rows, P-6 to P-11, P-20 to P-22,
each under `Horizon` (default) and `Solver` (**verify** how the harness switches pipelines).

### WP3: the data (M; data and tests; B-38 and R9)

D-6, D-4's data. The `burrow` upgrade, nine abilities and modes, Tunneling Claws' and Glial's effects. Tests P-14 to
P-22; the catalog tests §8 names, updated with their new counts.

### WP4: the card and presentation (M; `client`)

§10, C-1 to C-6. No simulation file changes.

### WP5: bookkeeping (XS; docs)

- `DESIGN.md`: B-38 **fixed** (commits, evidence); B-68's R9 **fixed**; the "Abilities and spells" subsystem row
  gains one clause (a mode may disarm, set sight, regeneration and abilities, and move burrowed under research);
  B-342 to B-345 as registered.
- Pointers: plan `2026-11-23-regeneration` §14 F-1 and plan `2026-11-05-sc2-deviation-fixes` A31.10 (B-38, R9) →
  this plan; plan `2026-12-07-autocast-toggle` F-4 → B-343.
- This plan's `## As built`; `docs/plans/README.md` row → `Done`.
- Evidence `docs/evidence/2026-12-08-zerg-burrow.md`: the WP0 base, the P-20 and P-22 comparisons, P-9's traces,
  the radv picture of C-3.

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/commands.rs` (`UnitModeSpec::abilities`, `hp_regen_per_tick`; `StanceAbilities`), `lib.rs` | 1 | D-2, D-3 |
| `crates/sim_types/src/upgrades.rs` (`ModifyModeMotion`), `crates/sim_core/src/upgrades.rs` (RON mirror, validation) | 2 | D-4 |
| `crates/sim_core/src/catalog/modes.rs`, `catalog/validation.rs`, `catalog.rs` (`UnitModeSpecDef`, `stance_admits_ability`, the per-(archetype, mode) motion table) | 1, 2 | D-1 to D-4 |
| `crates/sim_core/src/world/abilities.rs` (`admit_cast`), `world/autocast.rs` (if it bypasses `admit_cast`), `world/upkeep.rs` (regeneration), `world/vision.rs` (`collect_sights`), the transport admission | 1 | D-1 to D-3, D-9 |
| `crates/sim_core/src/world/upgrade_stats.rs` (`stance_motion`, `effective_max_speed`), `movement/mod.rs` (`MotionPolicy::resolve`, push admission), `world/commands.rs` (rule M refusals), the class-change reset site | 2 | D-4, D-5 |
| `assets/catalog/units.ron` (nine rows), `assets/catalog/upgrades.ron` (`burrow`, `tunneling_claws`, `glial_reconstitution`) | 3 | D-6 |
| `crates/sim_core/tests/burrow_stance_tests.rs`, `burrowed_motion_tests.rs`, `burrow_research_tests.rs` (new); `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`; existing Lurker and Abduct tests extended | 1, 2, 3 | §7 |
| `crates/gate/suites.ron` | 1 | path rule |
| `crates/client/src/battle_hud/card.rs`, `battle_pipeline/status.rs`, `effects/stance.rs`, the research card | 4 | §10 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | 0, 5 | records |

No file of `crates/sim_map` changes. `movement/` files beyond `mod.rs` change only if WP0 finds a reader of the
ground class that bypasses the policy (then S-3).

---

## 13. Owner question (filed as Q0197; answered (a), see Amendment 1)

**Q0197 (filed 2026-12-08): When an unburrow has no `Stats` section, when does the unit come up?**

- **Asked:** (when filed)
- **Blocking:** no
- **Default until answered:** (a). The unit stays burrowed (hidden, unarmed, in the burrowed collision class) until
  the `Actor` section ends, as the Lurker analogue does today: Zergling 9 ticks, Baneling 18, Ultralisk 22, Lurker
  11.

Question. StarCraft II 5.0.14 describes a morph in sections, each driving one subsystem (Q0069). The Zergling's,
Baneling's, Ultralisk's and Lurker's unburrow morphs have no `Stats` section, the one that swaps the unit type: only
an `Actor` section (the animation: 0.5, 1, 1.25 and 0.625 s), and the Zergling's has an `Abils` section with delay 0
(`voidmulti` AbilData:267–273, `liberty` :2578–2597, `voidmulti` :218–260, `voidmulti` :181–187). Read by Q0069's rule,
a missing `Stats` section swaps the type at once: the unit is visible and solid as soon as it starts to unburrow,
and acts when the animation ends (or at once, for the Zergling). Our Lurker analogue instead stays burrowed until the
animation ends.

- **(a)** Keep the Lurker's precedent for all four (default): everything switches at the `Actor` end.
- **(b)** Swap the stance at the channel's start and let the unit act at the `Actor` end. This changes the Lurker
  analogue too (it becomes visible and loses its spines 11 ticks sooner); no shipped world unburrows a Lurker
  analogue (**verify**), so no world is predicted to move.
- **(c)** As (b), but the Zergling acts at once (`Abils` delay 0).

Recommendation: (b), which follows Q0069's rule; (c) if you want the Zergling's `Abils` section honoured too. Each is
a data and one-rule change, so the default is cheap to change later.

Not owner questions: every other value is 5.0.14 data (§2) or a registered minor deviation (B-342); media is decided
by Q0174 (b) and Q0182.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-1 | Cancelling a running burrow (B-97, now for ten units) | A new cancel command (and probably a hashed field); the liberator plan's F-5 keeps it out too | B-97 |
| F-2 | The unburrow autocast toggle | Off by default in 5.0.14, so default play is identical; needs `AutocastSource::Mode` and hashed toggle state | B-343; plan `2026-12-07-autocast-toggle` F-4 |
| F-3 | A burrowed Baneling's detonation | The Baneling analogue has no `Explode` at all | B-344 |
| F-4 | Neural Parasite while burrowed | R8 (deferred); the Infestor analogue's burrowed `Only` list gains it then | R8 |
| F-5 | Separate `Collide` and `Actor` timings; moving into a Roach, Ravager or Infestor burrow | A few ticks each; per-unit section timers | B-342 |
| F-6 | A walkable burrowed Creep Tumor (Q0175 (a)) | A structure footprint, not a unit mode; scheduled with Swarm media | Q0175's package |
| F-7 | Production exits blocked by burrowed bodies | Pre-existing (B-212) | B-212 |
| F-8 | Swarm Host, Infested Terran and Widow Mine burrows | No analogue in the roster (Q0194) | A roster plan |
| F-9 | Burrowed clips | Q0174 (b); interim per Q0182 | B-345; the Swarm media batch |
| F-10 | Corrosive Bile while burrowed | Not on `RavagerBurrowed` in the 5.0.14 chain (only in `balancemulti`, which is not 5.0.14): not a deviation | — |
| F-11 | Any trace a moving burrowed unit shows an enemy | Not in the data read; nothing drawn for an undetected enemy (today's fog rule) | A **verify** note if a source is found |
| F-12 | A matrix battle with burrowed Roaches | The matrix squads cannot order a burrow; §7's properties cover the mechanics | A matrix harness note that lets a side burrow at a tick |
| D-r1 | Modes, not morphs into second archetypes | D-0 | — |
| D-r2 | One class per body, switched by research, instead of flag sets | 5.0.14's three sets are disjoint for these units (D-5) | Plan `2026-11-25-collision-classes` §14 if a unit needs two flags |
| D-r3 | Zero effective speed as immobility (rule M) instead of a hashed flag updated at research | 5.0.14 changes the unit type's speed live; a derived rule needs no state | — |

---

## 15. Risks

- **The liberator plan's order.** This plan stands on its WP1 to WP5; if those change, S-7 stops this plan and an
  amendment re-bases it.
- **A movement pass that reads the ground class directly.** P-9's identity bar catches it; S-3 routes it to a Horizon
  amendment rather than a burrow rule.
- **Overlaps at a transition.** The Lurker has rarely burrowed in crowds in shipped worlds; ten units that burrow and
  emerge under armies will. P-10 and P-11 bound it; S-4 stops before a teleporting fix is invented.
- **Ability slots.** The four-slot arrays hold today's rows; a fifth ability on a burrowing unit needs a schema step
  first (S-8).
- **Interim media.** Until Swarm media resumes, burrowed stances are drawn from the units' own clips; this is
  recorded (B-345, Q0182), not hidden.

---

## 16. Material (scratch, not committed)

- `~/scratch/combat_wp3_data/<layer>/`: the 5.0.14 layers read for §2.
- `~/scratch/burrow-plan/resolve.sh`, `burrowed_units.txt`: the layer resolver and the burrowed unit fields
  extracted while planning.
- `~/scratch/burrow/` (WP0 onward): base records, comparisons, bench rows.

---

## Amendment 1 (orchestrator's brief, WP0 and WP1, 2026-12-09): register numbers, Q0197, the liberator names, the verify items and WP1 as built

Written by the implementation package of branch `burrow-build` on `main` `b7faf1cd` (checksum schema 83, the
liberator plan's WP1 to WP5 merged at `cd523e16`), as the orchestrator's brief for WP0 and WP1 asked.

**A1.1 Register numbers.** B-320 was taken (B-68's row). This plan's four rows are renumbered B-320 → **B-342**,
B-321 → **B-343**, B-322 → **B-344** and B-323 → **B-345** everywhere above, and registered in `DESIGN.md` §4 with
this plan as their home. B-38 and B-68's Tunneling Claws (R9) point to this plan; B-97 gains the sentence of WP0.
B-344 (no Explode) is still needed: no `Explode` ability exists in the catalog.

**A1.2 Q0197 answered (a).** The owner kept the Lurker's precedent for all four unburrows without a `Stats` section:
the unit stays burrowed (hidden, unarmed, in its burrowed class) until the unburrow animation's end, because an
unburrowing Zergling, Baneling or Ultralisk stays hidden until then in StarCraft II and an earlier swap would break
unburrow stealth (Baneling mines, for example). §2.3's `leave_cast_ticks` stand as written; D-7 records it.

**A1.3 The liberator plan's names, checked on `main`.** The burrow switches are `UnitOrder::SwitchMode
{ ability_index, direction, target }` with `ModeDirection::{Enter, Leave}` (tag 31); mode validation lives in
`catalog/modes.rs` (`validate_mode_zones`, `validate_mode_locomotion`); the stance view is `Entity::locomotion(arch)`
over `UnitModeSpec::locomotion: Option<StanceLocomotion>` (`sim_types/src/locomotion.rs`); the layer memory reset is
`Entity::forget_layer_memory`, run by `apply_mode_transition` and `leave_mode` only for a mode that authors a
locomotion. One difference from §3.4: `Entity::siege_weapon` was not generalised to both overrides; the air override
is read from the mode (`UnitArchetype::air_override`) into `StanceWeapons::air`. WP1 follows that split (A1.5).

**A1.4 The verify items of WP0.**

1. **§3.3 shipped use: confirmed.** No `burrow` upgrade exists (upgrade ids run to 82, so 83 is the next free on
   `main`; WP3 verifies it again, since other branches add upgrades). `EnterModes` appears only in
   `assets/scenarios/showcase_effects.ron`. Of the nine analogues only `rhino_beetle` has clips under
   `assets/videos/`.
2. **The Lurker's transition today** changes the class (`collision_class_of` reads `is_burrowed`) but resets no
   movement memory: `forget_layer_memory` runs only for a mode with a locomotion. WP2 widens the reset to every
   transition that changes the class (D-5), and to the class change a completed research causes.
3. **The overlap rule for a newcomer:** the transport's unload places the passenger by a placement search
   (`unload_spot`: the nearest legal cell centre within a bound, judged by
   `validate_displacement_destination_prevalidated`), so the newcomer is placed and nothing is moved. A burrow
   transition has no such search: the body takes its new class where it stands. P-10 and P-11 (WP2) measure what the
   contact rules then do; S-4 applies.
4. **The transport admission** (`can_board`, `transport/orders.rs`) refused immobile units and units off the ground
   layer only. WP1 adds "not burrowed" (`Entity::is_burrowed`), refused with the existing typed
   `GameCommandError::NotACarrier(carrier)`, as for an immobile unit (no new variant).
5. **Enum names.** No `CastRejection` exists: a cast is refused untyped (`admit_cast` returns `Ok(None)`,
   `would_admit_cast` false), as an `in_mode` ability outside its mode already is. WP1's stance refusal is that same
   refusal, inside `Entity::ability_ready` beside the `in_mode` test, so player casts, casts at the front of the
   queue and automatic casts (upkeep → `try_cast_as(Caster::Itself)` → `admit_cast`) share it; the autocast switch
   (`UnitOrder::SetAutocast`) drives only morph and acquisition autocasts, never an ability index, so nothing
   bypasses it. No `OrderRejection::StanceCannotMove` exists either: a plain order a stance lacks is not taken, with
   no diagnostic (`issue_plain_order`, plan `2026-11-23-stance-checked-orders` D-1); WP2 applies rule M through that
   rule, and the feed text of C-5 follows the existing refusal path.
6. **The research site.** Research is admitted at a structure whose archetype lists the slug in
   `researches_upgrades` (`structures.ron`); `researched_at` is only checked to name a structure. Pneumatized
   Carapace is listed by the three hall analogues (`ancient_tree_dome` and the two it morphs into). WP3 adds
   `"burrow"` to the same three lists, so §12 gains `assets/catalog/structures.ron` for WP3.
7. **Tests §8 expects to change in WP3**, found by grep (WP3 confirms each): `sim_core/runtime_catalog_tests`,
   `sim_core/catalog_reference_values_tests`, `sim_core/research_unlocks_tests` (P-14's list of upgrades without an
   effect drops Tunneling Claws), `sim_core/upgrades_and_tech_tree_tests`, `client/effect_catalog_tests` and
   `client/editor_app_tests` (they name Swarm slugs) and `client/tests/data/flipbook_coverage.ron` (mode media).
   The card tests of `client/src/battle_hud/card.rs` use scratch catalogs and are WP4's.

**A1.5 WP1 as built.**

- `sim_types::StanceAbilities` (`All` by default, `Only(names)`) and `UnitModeSpec::{abilities, hp_regen_per_tick}`,
  both `#[serde(default)]`; the RON mirror reads them. Catalog data, not hashed; no schema step.
- **D-1.** `ground_weapon_override: Some(None)` and `sight_radius_override` load (only `mover_type_override` is still
  refused as having no effect). `StanceWeapons::ground` became `Option<Option<&WeaponSpec>>`, as `air` is, built by
  `Entity::stance_weapons_from` (the active replacement weapon, else `Some(None)` when the active mode removes the
  ground weapon, `UnitArchetype::removes_ground_weapon`); `weapon_in_stance`, `stance_weapon_against` and
  `stance_armed` read a removed ground weapon as none. The readers that list every archetype weapon for side rules
  (turret tracking, the scan extent, `acquire_lifted`) are unchanged: every weapon choice passes through
  `weapon_in_stance`, which yields none in a disarmed stance (P-1). Sight: `Entity::stance_sight_radius` (the active
  mode's override, else the archetype's) is the base of `sight_radius_from_upgrades` in `collect_sights`;
  `effective_sight_radius` (public) stays the default stance's.
- **D-2.** `UnitArchetype::stance_admits_ability(stance, index)`, read by `Entity::ability_ready` with the active
  mode. The client's card is WP4's.
- **D-3.** `Entity::hp_regen_per_tick(arch)` (the active mode's rate, else the archetype's) in `upkeep_entity`.
- **D-9 and P-13.** Boarding as A1.4 item 4. A harvest or build order is not taken by a unit whose settled stance is a
  burrowed or immobile mode (`Entity::settled_stance_goes_to_work`, read by `admit_harvest` and by
  `nearest_recipient`, so by Build and Construct; Return Cargo likewise): refused with the existing typed
  `NoCapableHarvester`, `NoCargo` and `NoCapableBuilder`. The burrow switch itself already drops the harvest task and keeps the cargo
  (`replace_orders_after_mode_switch`).
- **Validation (P-5's WP1 rows).** `UnitModeSpecDef::validate`: `hp_regen_per_tick` finite and not negative. A
  structure's mode authors no regeneration; a transient ability's mode authors no sight, regeneration or ability
  list. On the resolved archetype, `catalog/modes.rs::validate_stances`: a mode that removes a weapon and leaves the
  unit unarmed has no Attack command; each `Only` name is an ability of the archetype that is not a `ToggleMode`.
  All are typed `SimCoreError::CatalogInvalidValue` naming the field.
- **Tests.** `sim_core/tests/burrow_stance_tests.rs` (P-1 to P-4, P-12 with Abduct on a scratch burrowed unit, P-13)
  and `catalog/modes.rs` unit tests (P-5). The S-11 test of `weapon_catalog_rules_tests.rs` now proves a stance sight
  loads. Gate catalog: path rule `burrow` in `crates/gate/suites.ron`; `burrowed_motion_tests` and
  `burrow_research_tests` join it when WP2 and WP3 create them (the catalog check refuses a target that does not
  exist).
- **Base records** (P-20, P-22) are scripted, not run by the package: `~/scratch/burrow-build/RUN.sh` records
  `main` `b7faf1cd` and the WP1 head (matrix at the seeds of record, harness families for seeds 1 to 1,000, the clash
  digests, the showcase scenario tests, callgrind instructions per tick of every throughput row) into
  `~/scratch/burrow-build/run/` (the brief's scratch folder, in place of §11's `~/scratch/burrow/`), with
  `STATE.md` saying how to read it.

## Amendment 2 (WP2 as built, 2026-12-10): burrowed motion, and stop rule S-4 on P-10 and P-11

Written by the implementation package of branch `burrow-build` (WP2, on WP1 `8ae12a09` merged with `main`
`edfef2b3`). WP2 is latent: no shipped row authors a burrowed locomotion or a `ModifyModeMotion`.

**A2.1 As built.**

- **D-4 items 1 and 2.** `validate_mode_locomotion` (`catalog/modes.rs`) admits a locomotion on the archetype's own
  plane for a `burrowed` mode only, and then only a ground one on a ground archetype. `UpgradeEffect::ModifyModeMotion`
  (`sim_types/src/upgrades.rs`, RON mirror `sim_core/src/upgrades.rs`) adds no per-player state: the completed slug
  is the unlock. `UpgradeCatalog::mode_motions(target_slug)` indexes the effects by target slug, as
  `mode_timings` does (`ModeMotionUnlock`). Validation (`catalog/mode_motion.rs`, run by
  `validate_upgrade_references`): target and mode exist, the mode authors a locomotion, deltas non-negative, the
  class names an authored class of the stance's plane (`UnitCatalog::collision_class_named`), at most one effect per
  (archetype, mode) sets a class, the summed deltas stay representable. All typed `CatalogInvalidValue` naming
  `ModifyModeMotion.<field>`.
- **D-4 item 3.** `world/stance_motion.rs`: `StanceMotion { max_speed, stance_speed, acceleration, deceleration,
  collision_class }` and `SimWorld::stance_motion(entity)`. `stance_speed` is the stance's own speed with its
  researched deltas; `max_speed` adds `ModifyUnitStat`'s speed delta only in a stance that reads the default
  locomotion (D-4 item 4; a mode without a locomotion keeps receiving it, as before). **Decision:** the acceleration
  and braking rules (`accelerated_speed`, the deceleration test of the motion entry) compare against
  `stance_speed`, as they compared against the authored speed (not the upgraded one) before, so no world moves.
  `StanceResearch` (two borrows: upgrade states and upgrade catalog) lets phases holding the entities mutably ask.
  The motion entry, both Overclock admissions and the research staging read it; `MotionPolicy::resolve` and
  `collision_class_of` take it (step 0: the researched class), and so do the spawn, exit and landing occupancy tests.
  The readers that ask whether a unit can walk at all (helpless flee, the acquisition release, a carrier's pickup
  and unload) read `SimWorld::stance_speed_positive` (the authored speed for every stance without a researched
  locomotion, so unchanged).
- **D-5 rule M.** `SimWorld::stance_cannot_move` (settled stance not immobile, has a locomotion, researched speed
  zero). Move and Scan Move recipients and follows are filtered out of the selection (`takes_move`,
  `takes_attack_move`, `takes_follow`), Stop is not taken (`takes_order`), Hold Position is. **Decision:** "not
  pushed" is read through the existing `unpushable` flag, set by `SimWorld::settle_stance_anchor` at the end of
  every switch into a mode (upkeep's channel end, an instant or transient switch) and for the owner's settled units
  when a research completes (`settle_researched_stances`, called by `research_upgrade`), instead of a new read of
  `stance_motion` inside the contact passes: the flag is what every pipeline's contact already reads, so no pass of
  `Horizon` or the solver changes (the brief's Horizon condition), and the speed only changes at those two moments.
- **D-5 memory reset.** `Entity::apply_mode_transition` and `leave_mode` forget the layer memory when the mode has
  a locomotion (as before) or the stance's authored class changes (`movement::authored_collision_class` before and
  after); a completed research that changes a settled stance's researched class does the same
  (`settle_researched_stances`). The Lurker analogue's burrow now resets its memory: battle
  `21_lurker_vs_6_marines` traced on the base binary and on WP2 for the seeds of record plus 20 gives identical
  per-tick and per-unit files on every seed.
- **Not changed (recorded):** `combat::at_rest` reads the authored locomotion: every 5.0.14 stance that moves by
  research (`RoachBurrowed`, `InfestorBurrowed`) is unarmed, so no weapon reads its glide; an armed moving burrowed
  stance would need it to read `stance_motion` (follow-up for the owner of such a row). The client's card (`capable`
  reads `locomotion.max_speed`) is WP4's: it must read `SimWorld::stance_motion` / `stance_cannot_move`.
- **Tests.** `sim_core/tests/burrowed_motion_tests.rs` (P-5's WP2 rows, P-6, P-7, P-8 with creep, P-9 under
  `Horizon` and `Solver`, P-21), unit tests in `upgrades.rs` and `world/stance_motion.rs`. The harness switches
  pipelines through `ContactRules::pipeline` in the catalog's movement rules. P-9 holds: the forty walkers' positions
  are equal every tick with and without the eight movers under both pipelines, and every mover arrives within
  1.5 × its straight-line time without a standing tick. Gate rule `burrow` gains the new files and targets.

**A2.2 Stop rule S-4 (P-10, P-11).** Measured on the WP2 tree with the pre-registered scenes (scratch anchored
burrowed body, radius 0.5, a 3 × 3 crowd at spacing 1 over it; overlap bound 0.005, `sim_fixtures`' T7 bound):

| Scene | Horizon | Solver |
|---|---|---|
| P-10 emerge under allies: deepest overlap after leave + 25 ticks | 0.0082 (between two pushed allies) | 0.0078 |
| P-10 emerge under enemies: farthest enemy moved | 1.0 | 0.50 |
| P-10 emerge under enemies: deepest overlap | 0.0081 (enemy pair) | 0.0036 |
| P-11 burrow onto a burrowed body (0.3 apart): overlap after 25 ticks | 0.70 | 0.70 |

The rule: at the channel's end the body takes its new class where it stands (A1.4 item 3); the contact passes then
push enemies apart from an emerging unit (owner rule: enemies never push), and two anchored (`is_immobile`,
`unpushable`) burrowed bodies are never separated. The shipped Lurker analogue already unburrows by this rule on
`main`. Per S-4 the package stops here: P-10 and P-11 are not in the committed test file (kept in
`~/scratch/burrow-build/wp2probe/p10_p11_tests.rs`), and the candidate fix (a placement search at the transition,
the liberator plan's landing search, or 5.0.14's `IgnorePlacement 0` refusal of the down morph) is for an amendment.

## Amendment 3 (orchestrator, 2026-12-10): S-4 decided — both burrow transitions take the landing search

WP2 fired S-4 (A2.2): at a transition's end the body takes its new class where it stands, so an unburrowing unit
pushes enemies (owner rule: enemies are never pushed) and two anchored burrowed bodies stay overlapped. Decision:

- **A3.1 One placement rule for both directions.** A burrow or unburrow switch places its body with the existing
  landing search (`SimWorld::landing_site`, `world/landing.rs`; plan `2026-12-08-liberator-defender-viking-landing`
  D-6): from the unit's position, the first point (itself, then rings 0.5 apart) where the new stance's body fits
  clear of terrain, structures and every unit its new collision class touches. Only the switching unit is placed;
  no other body moves, so the owner rule holds by construction. 5.0.14's `IgnorePlacement 0` on the down morphs
  (placement is checked, not ignored) is the source for burrowing; emerging follows the same rule, as the
  transport plan's unload places a newcomer and never moves an enemy.
- **A3.2 Search range and refusal.** The range is a mode datum (`LandingSpec::search_range` on the burrow modes),
  authored as the down and up morphs' footprint radius plus 0.5 (one ring) in `units.ron`'s burrow rows (WP3);
  scratch archetypes in WP2's tests author it directly. When no point fits, the switch is **refused at its start**
  with the landing refusal the liberator plan uses (D-6), and the unit stays in its stance; nothing is invented
  past the range.
- **A3.3 When the search runs.** Once, when the switch commits (as Defender and Assault landing do), and the body
  glides to the site as the landing does. An unburrow refused for want of a site is re-ordered by the player; no
  automatic retry (no new state). This is a minor deviation from 5.0.14 where its engine would nudge friends aside;
  it is recorded in B-342's row (the transition-section deviation) at WP0's registration.
- **A3.4 Tests.** P-10 and P-11 (kept in `~/scratch/burrow-build/wp2probe/p10_p11_tests.rs`) join
  `burrowed_motion_tests.rs` unchanged in their bars: no overlap after 25 ticks and no enemy moved. Add P-11b: a
  burrow whose ring has no free point within range is refused and the unit stays unburrowed. The shipped Lurker
  analogue's switches take the same rule: its matrix battles (`21_lurker_vs_6_marines` and any other) are
  re-measured by WP2's comparison run; a moved world is traced to a site that differs from the unit's position, or
  S-2 applies.


## Amendment 4 (WP2 completion as built, 2026-12-10): the burrow placement of Amendment 3

Written by the implementation package of branch `burrow-build` (on `a17e864a`, no rebase).

**A4.1 As built.**

- **One placement for every placing switch** (`world/landing.rs`). `SimWorld::landing_site` takes the
  stance the switch leads to (`Option<&UnitModeSpec>`: the mode when entering, `None` for the default
  stance when leaving) and searches for that stance's ground body, as before. `SimWorld::switch_landing`
  (mode, `leaving`) returns `Ok(None)` when the mode authors no landing **or the stance it leads to is
  not a ground one** (the Viking analogue taking off places nothing), `Ok(Some(site))` when it places the
  unit, `Err(())` when no point fits. `abilities.rs` (`switch_landing_site`, renamed from
  `entering_landing_site`) asks it for both directions at admission, so a refused placement refuses the
  switch at its start with `ModeRejection::NoLandingSite`, through the cast and through
  `switch_order_admission` alike (A3.2).
- **The glide and the end check in both channels.** `step_landings` reads the placing switch of any
  channel (`placing`: a `SwitchMode` of a mode with a landing and a site in `pending_ability`); the
  channel's fixed length is `cast_ticks` entering and `leave_cast_ticks` leaving. On the tick the
  stance applies the site is checked again (a burrowed mover may have taken it); with none, an entering
  switch returns to the default stance (as a landing did) and a leaving one stays in its mode with the
  mode's anchoring and rule M re-applied (`fail_placement`). A switch that applies at once (no channel)
  stands on its site at commit (`commit_switch`).
- **Catalog rule.** `validate_mode_locomotion` admits a landing on a mode with a ground locomotion (as
  before) or on a burrowed mode of a ground archetype; anything else is refused naming
  `modes.<name>.landing` (unit test `a_burrow_may_author_a_landing`).
- **Data.** The Lurker analogue's `burrowed` mode authors `landing: (search_range: 1.4375,
  glide_from_ticks: 0.0, glide_until_ticks: 10.0)`: footprint radius 0.9375 plus one ring (A3.2).
  **Decision (glide window):** 5.0.14 gives the burrow morphs no `Mover` section to read, so the glide
  runs from the channel's start and ends one tick before the shorter (unburrow, 11-tick) channel's last
  tick, so the glide arrives exactly before the stance applies in both directions. WP3 authors the other
  burrow rows by the same rule.
- **Lookups that meant "the flyer that lands"** (snapshot test, `landing_tests`, `runtime_catalog_tests`,
  the client card's C-1 test) now find a mode with a landing *and* a locomotion, since a burrow's
  placement also carries a `LandingSpec`.
- **Register.** B-342's row records the deviation of A3.3 (no nudging of friends; a refused unburrow is
  not retried).

**A4.2 Tests.** `burrowed_motion_tests.rs` gains P-10 and P-11 (from `wp2probe/p10_p11_tests.rs`, bars
unchanged) and P-11b (a nester, search range radius + 0.5, over the middle of a burrowed 3 × 3 block at
spacing 1: refused with `NoLandingSite`, stays unburrowed where it stood). Scratch sitter: search range 3.0
(authored directly, A3.2), glide 0 to 3 ticks. Red without the landing authored (A2.2's numbers again:
P-10 Horizon overlap 0.0082, P-11 overlap 0.70, P-11b not refused); green with it: 12/12 (release).

**A4.3 The shipped Lurker analogue.** Battle `21_lurker_vs_6_marines` traced with the A4 build against
WP0's base records on the seeds of record plus 1–20: identical per-tick and per-unit files on all 24
seeds: every switch in those battles found its site at the unit's own position, so no world moved
(S-2 not reached). S-1 pins (golden replay, checksum
state, Horizon pocket, WP21, WP23, `sim_fixtures`) green in release. WP2's comparison run (P-20, P-22)
still has to run on this head.

## Amendment 5 (WP3 as built, 2026-12-10): the Burrow research and the nine rows

Written by the implementation package of branch `burrow-build` (WP3, on `3d28b7f3` merged with `main` `351f8af7`,
trial K′, schema 84; no rebase). WP3 is data and tests; no production Rust changes but one test-only predicate in
`world/snapshot.rs`.

**A5.1 Data as built.**

- `upgrades.ron`: `burrow` (upgrade id 83, still the next free on `351f8af7`), 100/100, 1786 ticks, researched at
  `ancient_tree_dome`, `requires_structures: []`, nine `UnlockAbility(<slug>, "Burrow")`. Tunneling Claws gains
  `ModifyModeMotion(rhino_beetle, burrowed, +0.078747, +3.136, Some("burrow_mover"))` (so it leaves P-14's list of
  inert researches); Glial Reconstitution gains `ModifyModeMotion(rhino_beetle, burrowed, +0.04704, +0.0, None)`
  beside its `ModifyUnitStat`.
- `structures.ron`: the three hall analogues list `"burrow"` after `"pneumatized_carapace"` (A1.4 item 6).
- `units.ron`: each of the nine rows gains a `burrowed` mode (§2.3's ticks and extras, §2.4's stance, each line with
  its §2 citation) and a `Burrow` `ToggleMode` ability appended after its existing abilities (the Hydralisk
  analogue's Burrow is index 1, the Queen analogue's 2, the Infestor analogue's 1; at most three abilities, S-8 not
  reached). Weapons: `ground_weapon_override: Some(None)` for every row with a ground weapon, and
  `air_weapon_override: Some(None)` for the two with an air weapon (Hydralisk and Queen analogues); the Infestor
  analogue has none to remove. The burrowed Roach analogue authors a ground locomotion at speed 0, acceleration and
  deceleration 0, turn 40.32° per tick, terrain radius its collision radius (the archetype's own), regeneration
  0.28; the burrowed Infestor analogue a ground locomotion 0.112, 3.136, 3.136, 55.99° per tick, terrain radius 0.5
  (the archetype's), class `burrow_mover`. The other seven are `is_immobile` and `unpushable`.
- **Landing (A3.2, A4.1).** `search_range` = collision radius + 0.5; `glide_from_ticks` 0, `glide_until_ticks` the
  shorter of the two channels' base ticks minus one (Drone 7, Zergling 8, Baneling 17, Roach 7, Ravager 7,
  Hydralisk 3, Queen 7, Infestor 8, Ultralisk 19).

**A5.2 Decisions.**

- **The authored class `burrow_mover` is a new name in the sorted class table** (`collision_classes`), sorting
  before `flying_escorts`, `larva` and `tall_walker`, so those three classes' indices rise by one. Class indices are
  not hashed (§6), and every pass reads a body's class through its index; any order a pass takes over class indices
  would show in P-20 (`RUN-wp3.sh`). If P-20 moves a world containing one of those classes, it is S-2 with this as
  the first suspect.
- **Lookups that mean "the flyer that lands"** (A4.1) also exclude a burrowed mode (`!mode.burrowed`), since the
  burrowed Roach and Infestor analogues author a landing and a locomotion: `landing_tests`, `runtime_catalog_tests`,
  the snapshot unit test and the client card's C-1 test.
- **Runtime catalog edits anchored by row.** Two `runtime_catalog_tests` edited "the first `mode_name`" of
  `units.ron`; that is now a burrowed mode. The unarmed-mode test anchors at its archetype's row; the invalid-number
  test inserts into the first mode definition that does not already author the field.
- **Finders that took "the first unit with a mode" or "the first burrowed mode"** now take one whose switch needs
  no research (the shipped burrows are locked in a world that researched nothing): `effect_snapshot_tests`,
  `player_view_tests`, the client card's `mode_unit` and the command tests' `moder`, and `sim_fixtures`'
  `a_mode_that_takes_hold_position`; `stance_orders_tests` researches every switch unlock for its player instead,
  and its Stop expectation applies rule M (the burrowed Roach analogue at speed 0 takes no Stop, D-5). Its claim
  "every anchoring mode keeps Stop" now holds for the modes that are not burrowed (`DroneBurrowed` has no `stop`,
  `QueenBurrowed` has); its armed check reads `weapon_in_stance` (a removed weapon counts). The unit tests
  `catalog::modes` (stance fields inserted into a burrowed mode that authors none) and `entity::locomotion_tests`
  (a first mode without a locomotion) likewise.
- **The A command of a mode** (`catalog_reference_values_tests`): an unarmed mode with a burrowed locomotion has
  Scan Move (as an unarmed mobile unit); every other unarmed mode is still anchored with none.

**A5.3 Tests (P-14 to P-19, P-21).** `sim_core/tests/burrow_research_tests.rs` (new; gate rule `burrow`): P-14's
channels on all nine rows over twelve seeds (the authored ticks to the authored ticks + round(max), counting the order's tick, and the draws vary), the Lurker
analogue's free burrow; P-15; P-16 (rule M at speed 0, built-in burrowed class, then `burrow_mover` and 0.078747,
0.125787 with Glial, × 1.3 on creep); P-17; P-21. P-14's lock and admission per row (view and order) are
`research_unlocks_tests`' P-13, which runs over every shipped `UnlockAbility`. P-18 is
`catalog_reference_values_tests::burrowed_stances_follow_starcraft` (with `burrow` in the research cost table);
P-19 is `runtime_catalog_tests::an_edited_burrow_research_frees_a_burrow_without_recompiling`. P-20 and P-22 are
`~/scratch/burrow-build/RUN-wp3.sh` (base `351f8af7`), run by the orchestrator; §8 predicts no world moves.

## Amendment 6 (WP4 and WP5 as built, 2026-12-10): the card, the presentation and the records

Written by the implementation package of branch `burrow-build` (on WP3 `23bbf5b7`, no rebase). No simulation
behaviour changes; the one `sim_core` edit renames a local (A6.3).

**A6.1 WP4 as built (§10).**

- **Rule M reaches the card through the selection** (C-5). `SelectedFact` gains `stance_cannot_move`, filled by
  `battle_hud::model::stance_anchored` from `SimWorld::stance_cannot_move` whenever the HUD summarizes the
  selection (every tick and on a selection change, the world being at hand in both callers); `PlayerView` gains
  nothing (§5). A fact rule M anchors contributes no Stop (`derive_fixed`) and no Scan Move (the A slot); Hold,
  and Attack on a unit for a stance that has it, are unchanged. **Decision:** the flag rides on the fact rather
  than a new view field, so the card keeps reading one rule with admission and no hashed or published state
  changes.
- **Client admission** (`battle_pipeline/commands.rs::capable`). Mobility is `mobile_when_settled`: not
  `immobile_after_channel`, not rule-M-anchored, and either a settled mode with a locomotion of its own (its
  researched speed is then positive) or a default locomotion with a positive speed. It replaces the authored
  speed of the current stance (A2.1's note): a burrowed Roach analogue under Tunneling Claws is mobile though its
  authored speed is zero, and an unburrowing one counts as mobile like any unit leaving an anchoring mode. Stop
  also asks `!stance_cannot_move`, as the simulation's `takes_order` does; without it client admission sent a Stop
  the simulation drops (found by the new agreement test).
- **The feed.** `ModeRejection::NoLandingSite` reads "there is no room here for that stance": a burrow and an
  unburrow share the landing's refusal (A3.2), so the sentence names neither. A Move that reaches only anchored
  units is refused before sending with the selection's refusal ("select units that can perform this order").
- **C-1 and C-2** needed no production change: mode entries are interned by mode name (`ModeId`), so the nine
  burrows and the Lurker analogue's share one entry, locked by `ability_locks` until every contributor is
  unlocked, and the switch goes only to the units whose admission takes it. The hall analogue's card offers the
  research with its price; **decision:** no card entry shows a research or training time today, so C-2's "time"
  is not shown either (a card-wide feature, out of scope).
- **Presentation (C-3).** The two burrowed stances that move under research (the Roach and Infestor analogues)
  name `burrow_trail` in their presentation blocks (`units.ron`, `modes: [(mode: "burrowed", moving: …)]`); the
  dig, mound and emerge looks come from the concealment defaults for every burrowed mode. The lab-only entry that
  carried the trail is removed (`tests/data/effect_lab_blocks.ron` is empty; its rule forbids an effect both
  lab-only and shipped).
- **Test finders.** The Roach analogue (type 3) now precedes the Lurker analogue (type 38) in catalog order and its
  burrow is locked, so the finders that took "the first burrowed or mode unit" took a locked switch: as A5.2 did for
  the others, `battle_harness::burrower` (new helper `free_burrow`), `stance_gpu_tests`' `burrowing_unit` and
  `plain_burrower`, `skirmish_match_tests`' `mode_unit` and `battle_mode_tests`' `mode_of` take a switch no
  research locks.

**A6.2 Tests (C-1 to C-6).** Card unit tests `c1_burrowing_units_share_one_burrow_entry_locked_until_researched`,
`c1_a_free_burrower_enables_the_shared_entry_alone`, `c2_the_hall_offers_the_burrow_research_with_its_price`,
`c5_a_burrowed_unit_shows_stop_and_scan_move_only_once_it_can_move`,
`c5_an_anchored_burrowed_unit_does_not_hide_a_mobile_members_orders`; commands unit tests (admission and card
agree on rule M, the simulation walks the researched unit underground; an anchored unit unburrows and is mobile
meanwhile; a mixed Burrow reaches only the free unit); the status sentence; the fog's moving burrowed enemy (C-4);
`effect_catalog_tests::every_shipped_burrowed_stance_digs_stands_emerges_and_trails_when_it_moves` (C-3);
`runtime_media_tests::burrowed_stances_without_an_atlas_are_drawn_from_their_units_clips` (C-6); and the new GPU
target `client/burrow_mover_gpu_tests` (class `Gpu`, rule `burrow`): standing, burrowed by a real command, moving by
a real Move after research, checked by what was published and by the unit's screen patch. The radv picture and the
numbers are in the evidence file §3.

**A6.3 The C5 rename.** WP3's slug `burrow` made the local `burrow` of `validate_mode_locomotion` a catalog
identity for charter check C5; it is `places_burrow` now (`7c94b726`).

**A6.4 Follow-up, not a WP4 result.** On radv at the default battle camera the five trails a moving burrowed unit
laid are barely visible on the skirmish's light ground: the scar is faint and the dust (0.35 unit radii) falls
below the 6 px minimum screen size (evidence §3). The look was made on the effect lab's stage; its legibility at
battle zoom is for the effect review (plan `2026-11-09-effect-visualization`), with the Swarm media batch.

**A6.5 WP5.** `DESIGN.md`: the "Abilities and spells" row gains the stance clause and the burrow tests; B-38 and
B-68's R9 **fixed** (commits, evidence); B-97's sentence states the built burrows are not cancellable; B-345 says
which analogue is playable. Pointers: plan `2026-11-23-regeneration` §14 F-1 and plan `2026-11-05-sc2-deviation-fixes`
A31.10 and R9 point here; plan `2026-12-07-autocast-toggle` F-4 points to B-343 and its F-A1's Explode to B-344.
Evidence [`docs/evidence/2026-12-08-zerg-burrow.md`](../evidence/2026-12-08-zerg-burrow.md). The index row stays
`Active` until the package gate is green and the WP2–WP3 comparison run reports.

## Amendment 7 (package gate fix and the comparison run, 2026-12-10): a GPU test's subject, P-20 and P-22

Written by the implementation agent of branch `burrow-build` after the package gate on `0e49556e` failed on one
target. Test-only; no shipped code or data changes.

**A7.1 The failure.** `client/status_gpu_tests::the_outer_shell_is_drawn_only_while_the_barrier_has_absorption_left`
failed on radv, twice: "no outer shell once the barrier is down: 6" (at most 2 tolerated). It is deterministic: the
same 6 ring pixels, by 9 to 11 levels, on every run, and 5 pixels on lavapipe.

**A7.2 Cause.** The test gives a barrier to the first presentable mobile ground unit without modes
(`presentable_ground`, filter `modes.is_empty()`). On `main` that is `rhino_beetle`; WP3 gives it a burrow stance,
so the burrow tree picks `napalm_wheeler` instead (both found by a probe on each catalog). The test counts changed
pixels in a ring 1.08 to 1.30 screen radii round the unit, standing before the barrier against the barrier down.
The larger wheeler's own shadow lies in that ring just under its outline, and its own look there differs slightly
between the two shots, so 6 of its own shadow pixels change. No shell lingers: every later shot with all effect
layers hidden shows the same change in the same pixels, the creature the "down" shot also spawns is not the cause (the run without
it is the same), and with `main`'s catalog and the subject forced to `napalm_wheeler` the test fails the same way on
`main`'s code. So `main`'s test held only because of which unit it picked: not burrow's defect, and not a bug of the
shipped game, but it reproduces on `main` with that subject.

**A7.3 Fix.** The two "nothing may be drawn" counts of the test (barrier down, and barrier up with its layers
hidden) count only ring pixels the unit itself leaves as bare ground: those where the standing shot differs from the
empty shot by at most the change level (`ring_changed_pixels_off_unit`). A lingering shell would show all round the
ring (the raised one changes 563 of its 576 pixels), so the check keeps its power; the presence checks (barrier at
0.5 and at 0.05) still count the whole ring. The diagnostic that lists the "down" pixels now prints before the
assertions, with the counted pixels and all of them. Results: radv and lavapipe pass on the burrow catalog (off the
unit 0; all 6 and 5, the wheeler's own shadow), and radv passes on `main`'s catalog (`rhino_beetle`, 0 and 0); the
whole `status_gpu_tests` target passes on lavapipe (3 of 3). Logs `~/scratch/burrow-build/gpufix/`.

**A7.4 P-20 and P-22 (WP2 and WP3).** `RUN-wp3.sh 23bbf5b7` against `main` `351f8af7`: every matrix, harness and
clash output identical and both showcase runs green (P-20 met; S-1 and S-2 not reached); the largest callgrind rise
per tick is +0.584 % (row 00), every row within 1 % (P-22's bar met; S-6 not reached). Evidence §2.

## Amendment 8 (merge of the Nocturne Coven, 2026-12-11): the derivation walk, the Burrow research's ID and its twin

Written by the implementation agent of branch `burrow-build` when merging `main` `f7b38c25`, which carries the
Nocturne Coven (plan [`2026-12-09-nocturne-coven-faction`](2026-12-09-nocturne-coven-faction.md)): a fourth faction
derived at load from the Swarm's rows by an exhaustive typed walk. That plan's R-2 makes this plan, merging after its
WP2, map its own rows.

**A8.1 The walk.** `catalog/derivation.rs` names every field it visits. The stance fields of A1.5 hold no reference
to remap: `hp_regen_per_tick` is a value, and a stance's `abilities` names abilities of its own row, keys the twin
inherits (the same wording as branch `cloak-thor-build`'s merge). `UpgradeEffectDef::ModifyModeMotion` remaps its
`target_slug` as every other per-archetype effect does; its `mode_name` is a key of the target row and its
`collision_class` a class name shared by every faction.

**A8.2 The Burrow research's ID.** Upgrade 83 (A5) is now the first of the Coven's block 83 to 111 (Coven plan D-5),
so the load refused a duplicate ID. The research takes **112**, the next free; IDs are never reused, and no golden,
fixture or test names the research by ID.

**A8.3 Its twin.** The total map refused the research without a Coven twin (`UnmappedSourceRow`). The derivation
names it: `grave_rest`, upgrade **113**, display name "Grave Rest", unlocking the Coven twins' burrow as the Swarm's
unlocks theirs. `coven_catalog_tests.rs` checks 30 upgrades: the D-5 block and 113. The Coven twins of the nine
burrowing rows carry the burrow stances unchanged (the mechanical projection of T-C1 compares every mode field,
`abilities` and `hp_regen_per_tick` among them, and every upgrade effect, `ModifyModeMotion` among them, with
references mapped to the Coven).

## As built (branch `burrow-build`)

Built from `main` `b7faf1cd`, merged with `main` `edfef2b3` (WP2) and `351f8af7` (WP3). Evidence:
[`docs/evidence/2026-12-08-zerg-burrow.md`](../evidence/2026-12-08-zerg-burrow.md).

| WP | Commits | What |
|---|---|---|
| WP0, WP1 | `8ae12a09` | Register rows, verify items (A1); stance data: disarm, sight, regeneration, ability list, boarding and work rules (A1.5) |
| WP2 | `28a0ac02`, `3d28b7f3` | Burrowed motion, `ModifyModeMotion`, `stance_motion`, rule M (A2); the landing search for both burrow directions (A3, A4) |
| WP3 | `23bbf5b7` | The Burrow research (upgrade 83, 112 since A8), nine burrow rows, Tunneling Claws and Glial as `ModifyModeMotion` (A5) |
| WP4 | `7c94b726`, `c3a173c9`, `1cab6cd8` | Card and admission read rule M; the trail on the two movers; C-1 to C-6 tests and the radv check (A6) |
| WP5 | `0e49556e` | `DESIGN.md`, pointers, evidence (A6.5) |
| Gate fix | `6bc3977f` | The barrier ring test counts only pixels off its unit; P-20 and P-22 recorded (A7) |
| Coven merge | this commit | The derivation walk names the stance fields and `ModifyModeMotion`; Burrow is upgrade 112 with its Coven twin 113 (A8) |

Open at hand-back: the package gate on the final tree; then the index row becomes `Done`.
