# Blueprint: Morphs, Larva, Warp-In and Power (B-86, B-63 without creep)

**Status:** stage 1 blueprint under charter §6, written 2026-12-02 by a planning agent against `main` `d99ebdcf`,
committed by the orchestrator. Schema 69 on `main`. Every bug and question number is provisional, next free at merge
(B-265–B-276 are taken on `horizon-fix`; B-277–B-279 by the fog plan; Q0166 and Q0167 are filed). Claims not settled
while planning are marked **verify**; WP0 settles them. Game data read from `~/scratch/combat_wp3_data/`
(`5444e12f13`), layered core → liberty → libertymulti → swarm → swarmmulti → void → voidmulti → balancemulti. Times
convert as Normal s × 25 / 1.4; stored times round half up to whole ticks (Q0052 S-5) except where noted.

Closes the open part of **B-86** (structure morphs and the Zergling pair; the trained-whole totals of the Brood Lord,
Ravager, Lurker and Baneling, B-239, Q0135 (a), become morph increments) and **B-63** larva, warp-in and power.
**Creep** is plan [`2026-12-02-creep`](2026-12-02-creep.md); hooks in §11. Also fixes the Warp Gate Technology part
of B-68 and a new data bug N-1 (§3).

---

## 1. Summary

| | Today (`d99ebdcf`) | After this plan |
|---|---|---|
| Structure morphs | Orbital Command, Planetary Fortress, Lair, Hive and Greater Spire analogues are placed fresh by a worker at the increment cost | A queue job on the source structure: pays the increment, runs the morph time, keeps the same `EntityId`, cancel refunds 75 %; the target is reachable only by morph |
| Unit morphs | Ravager: no structure trains it. Lurker, Brood Lord, Baneling trained whole at tech structures | `UnitOrder::Morph` on the source unit: cocoon archetype, increment cost and supply, morph time, heal on finish, cancel back to the source |
| Larva | None; Zerg units train from tech-structure queues | The Hatchery family spawns larva (cap 3, one per 268 ticks, at most 19); larva become eggs, eggs hatch; a Queen inject adds 3 larva after 714 ticks |
| Power | None | Pylon fields (6.5, same or lower level); unpowered Protoss structures pause production and research and lose detection and attack; placement needs power |
| Warp-in | None; `warp_gate_tech` has no effect (B-68) | Research turns Gateways into Warp Gates (179-tick morph); a Warp Gate warps units into a power field in 286 ticks (slow) or 89 (fast); the warping unit dies if its field is lost |

---

## 2. What StarCraft II 5.0.14 does

| # | Fact | Source |
|---|---|---|
| S1 | Morph defaults: `RefundFraction` −0.75 (75 % refund, same as `CONSTRUCTION_CANCEL_REFUND_PERCENT`), rally kept, queue disabled | `core` AbilData:505–527; :89–101, :166–181 |
| S2 | Unit morphs carry `SuppressMovement`, `DisableAbils`, `Interruptible`, `Produce`; Brood Lord also enables move/stop; `PostMorphHeal` fills life and shields at finish | `MorphToBaneling` voidmulti AbilData:1695–1722 (20 s); `MorphToRavager` void :216–240, voidmulti :732–746 (17); `MorphToLurker` void :245–269, voidmulti :712–726 (25.25); `MorphToBroodLord` liberty :2524–2550 (33.8332); `PostMorphHeal` liberty EffectData:2311–2319 |
| S3 | Cocoons are unit types with priority 10: `BanelingCocoon` 50 life, armour 2; `RavagerCocoon` 100, armour 5, radius 0.75; `LurkerMPEgg` 100, armour 1; `BroodLordCocoon` 200, armour 2, flying, speed 1.4062 | liberty UnitData:7313, :1086, :7958; void UnitData:778 |
| S4 | `UpgradeToOrbital` 35 s (`HaveBarracks`, `HasNoCargo`); `UpgradeToPlanetaryFortress` 50 (`HaveEngineeringBay`); `UpgradeToLair` 80 (`HaveSpawningPool`); `UpgradeToHive` 100 (`HaveInfestationPit`); `UpgradeToGreaterSpire` 100 (`HaveHive`); none heals | liberty AbilData:3230–3249, :3143–3162, :2293–2316, :2319–2342, :2345–2370 |
| S5 | Totals: CC 400 → OC 550, PF 550/150; Hatchery 325 → Lair 475/100 → Hive 675/250 (incl. the Drone's 50); Spire 250/200 → Greater Spire 350/350; Roach 75/25 → Ravager 100/100; Hydralisk 100/50 → Lurker 150/150; Corruptor 150/100 → Brood Lord 300/250; Zergling 25, `Food` −0.5 → Baneling 50/25 | liberty UnitData:10374, :10520, :10657–8; voidmulti :650, :936, :697; liberty :9062–3, :9131–2, :7231–2, :1002–3, :7719–20, :721–2, :11266–7, :11155–6, :7600, :7558, :9365–6 |
| S6 | `SpawnLarva`: natural spawn to `MaxCount 3` every 15 s; inject entries to 19, one per 0.25 s via `LarvaRelease`; offsets on a ring (−3,−3)…(3,3) around `Center 0,-3`. `LarvaWander`: leash 1, range 0.6, delay 2 | liberty BehaviorData:996–1036, :990–995 |
| S7 | Larva 25 life, armour 10, speed 0.5625, `Mover Creep`, radius 0.125, collides with larva only, `DeathOffCreep`. Egg 200 life, armour 10, `Rally`. `LarvaTrain`: `MorphUnit Egg`, `KillOnCancel`, `KillOnFinish`, `WaitForFood 0`; Train2 makes two Zerglings | liberty UnitData:6931–6973, :6994–7019; voidmulti :525–529; liberty AbilData:2472–2489 |
| S8 | Inject: 25 energy, range 0.1, timer 40 s, 3 larva, queued injects stack | liberty AbilData:964–976; voidmulti :922–924; liberty BehaviorData:590–599; voidmulti EffectData:866–868, :1400–1427; BehaviorData:610–615 |
| S9 | Pylon `PowerSource` radius 6.5 (libertymulti), not higher ground (swarm). `PowerUserQueue`: placement needs level 1; unpowered: `DisableAbils` (attack and queue), `SuppressDetection`, `SuppressThreat`, construction and rally kept. Users: Gateway, Warp Gate, Forge, Twilight Council, Templar Archives, Dark Shrine, Robotics Facility, Stargate, Fleet Beacon, Robotics Bay, Cybernetics Core, Shield Battery, Photon Cannon | liberty BehaviorData:890–966; libertymulti :18–20; swarm :740–743; liberty UnitData:1606, 4364, 4427, 4501, 4567, 4635, 4698, 9539, 9599, 9672, 9739, 9868, 10848, 11086 |
| S10 | Fast power: a Pylon's `PowerSourceFast` (6.5, level 2) turns on inside a `FastEnabler` field: Nexus 7 (also under construction), Warp Gate 6.5, a morphing Gateway 6.5; an enabler does not reach lower ground | void BehaviorData:1116–1176; balancemulti :199–201, :559–568; voidmulti UnitData:387, 1081, 1295–6, 2038 |
| S11 | Warp-in `Time 16`; ×3.2 at level 2; `KillIfUnpowered`; not cancelable; life and shields start at 0.1 (**verify**); gate charges (Normal s) Zealot 28, Stalker 32, High Templar 45, Dark Templar 45, Sentry 32, Adept 28; `TimeStart 30` on Train1 (**verify**); ramps allowed | voidmulti AbilData:1157–1164; balancemulti BehaviorData:282–288; liberty :915–924; core AbilData:1213–1230; void AbilData:917ff |
| S12 | `UpgradeToWarpGate` 10 s (`UseWarpGate`), autocast on; `MorphBackToGateway` 10, turns autocast off | liberty AbilData:3255–3296; voidmulti :1133–1139, :700–705 |

**Ticks:** Baneling 357; Ravager 304; Lurker 451; Brood Lord 604; Orbital 625; Planetary Fortress 893; Lair 1429;
Hive 1786; Greater Spire 1786; Warp Gate and back 179 each; larva spawn 267.857; inject 714; larva release 4.464;
wander delay 35.7; warp-in slow 285.714, fast 89.286; gate charges 500 / 571 / 804. Speeds: larva 0.0315 per tick,
Brood Lord cocoon 0.0787. Mixed-rate counters keep exact `SimScalar` progress, as the statuses do.

**Verify in WP0** (one written finding each; default used otherwise): (V1) vitals carry across a morph as a fraction
of maximum; (V2) cancelling an egg returns the larva and refunds 100 %; (V3) the supply increment (target − source)
is charged at the start; (V4) a unit morph ordered to a selection morphs every selected source, a structure morph one
producer; (V5) warp-in vitals per S11; (V6) a structure keeps giving supply and taking drop-off while it morphs.

---

## 3. Diagnosis

- **Catalog.** Morph targets are separate rows placed by builders at the increment price (`orbital_relay_dome`
  150/0/625). `mortar_stag` (Ravager) is in no `trains_units`. `burrow_spire_dome` trains `burrow_scorpion`,
  `apex_spire_dome` trains `spore_matriarch`, `caustic_nursery_dome` trains `volatile_tick`. Zerg combat units train
  from tech structures; the Hatchery family trains `nectar_worker`, `hive_matron`, `amber_pollen_dome`. No larva,
  egg or cocoon rows. `warp_gate_dome` is the **Gateway** analogue; no Warp Gate row. `warp_gate_tech` (upgrade 42)
  has `effects: []`.
- **Code.** `production/mod.rs` has `ProductionItem::{Unit, Research}`, admission via `select_producer` /
  `charge_job` / `commit_job`, supply only on the running job; `construction.rs` refunds 75 %;
  `Entity::unit_type_id` never changes after spawn; modes change stance, not archetype.
- **N-1 (new bug):** `planetary_bulwark_dome` requires `weapons_arsenal_dome` (Armory); 5.0.14 requires the
  Engineering Bay, `mechanics_lab_dome` (S4). Fixed in WP2.
- **Measured worlds.** Goldens hold no `Produce`, `Build` or `Research`; no fixture, scenario or loadout names a
  morph target, Pylon or Gateway except `weapon_catalog_rules_tests.rs` and `client/tests/data/flipbook_coverage.ron`;
  every loadout is Directorate; no Swarm or Enclave structure is in `assets/media/required_set.ron`.

---

## 4. Design decisions

- **D-1 Morph is a capability on the source.** `ArchetypeCapabilities::morphs: Vec<MorphSpec>` with `into`, `via:
  Option<slug>` (cocoon or egg), `ticks` (exact `SimScalar`), `refund_percent` (75), `requires_structures`,
  `mobile_while_morphing`, `heal_on_finish`, `queue: bool` (structures: a production-queue job), `autocast:
  Option<AutoMorphSpec>` (D-11). No code names a unit (C5).
- **D-2 Rows carry totals; increments are derived** at load (target − source, validated ≥ 0; supply likewise).
  Re-authored totals: `orbital_relay_dome` 550; `planetary_bulwark_dome` 550/150; `canopy_grove_dome` (Lair)
  425/100; `primal_world_tree_dome` (Hive) 625/250; `apex_spire_dome` 300/350 (our Hatchery is 275 = 325 − the
  Drone's 50, so increments match S5).
- **D-3 Morph-only targets.** Row field `morph_only: bool`, validated against some `MorphSpec`. Never in
  `trains_units`, never raised by a builder (`BuildRejection::MorphOnly`; the client's `build_entries` skips it).
  Not derived from "is a morph target" (the Gateway is `MorphBackToGateway`'s target and stays buildable). Scenarios
  may pre-place these rows.
- **D-4 Identity continuity.** A morph keeps `EntityId`, owner, position, heading, rally, statuses, upgrades and
  kill credit; orders are cleared at start (`DisableAbils`). Selection is keyed by `EntityId`, so it survives.
  Larva → egg is a morph (same id); the egg hatching is a spawn (new ids; the egg removed without a death event).
- **D-5 Unit morph state machine.** `UnitOrder::Morph { into }`, each selected source in `EntityId` order as its own
  transaction (V4). Admission checks before any write (completed, not carried, not morphing, requirements, cost,
  supply increment), then: pay; take supply; set `unit_type_id = via` (vitals by fraction); clear orders and weapon
  state; set `Entity::morph = Some(MorphProgress { source, target, remaining, total, paid_minerals, paid_gas,
  supply_delta })`. Each production tick counts down; at 0 the archetype becomes `target`, vitals by fraction, heal
  if `heal_on_finish`, start energy if the source had none; the new unit takes the source's rally order.
  `UnitOrder::CancelMorph` reverts to `source`, refunds `refund_percent`, returns supply. Death loses everything. A
  cocoon cannot attack, cast or load; it moves only if `mobile_while_morphing`.
- **D-6 Structure morph is a queue job.** `ProductionItem::Morph(UnitTypeId)`: admitted like a train job, only at the
  back of a queue, nothing admitted behind it; at the front it starts and records the refund base. While it runs
  the structure trains and researches nothing, but keeps rally, supply provided, drop-off and larva spawning (V6).
  Cancelling a running morph refunds 75 %. Stats switch at finish (life by fraction, no heal), `start_energy` applies
  (the Orbital's 50). Refused while the structure carries passengers (`HasNoCargo`).
- **D-7 Supply ledger.** `captured_supply_used` moves by the delta at morph start and back on cancel;
  `validate_supply_ledger` gains the morph term.
- **D-8 Larva are a producer capability.** `ArchetypeCapabilities::larva: Option<LarvaSpec>` (Hatchery family):
  `larva_unit`, `egg_unit`, `natural_cap: 3`, `period_ticks: 267.857`, `limit: 19`, `release_ticks: 4.464`,
  `spawn_offsets` (S6 ring), `trains: Vec<LarvaProduct { unit, count, ticks }>` (Drone, Overlord, Zergling per
  Q-A, Roach, Hydralisk, Mutalisk, Corruptor, Infestor, Ultralisk, Viper at their `LarvaTrain` times). These leave the
  tech structures' `trains_units`, and the tech structure moves into the unit's `requires_structures`. The Queen stays
  a Hatchery queue job. Hashed per hatchery `LarvaState { spawn_progress, inject_queue: u8, inject_progress,
  pending_release: u8, larva: Vec<EntityId> }`; each larva records `larva_of`. A natural spawn counts only below 3.
  If the hatchery dies its larva stay and wander leashed (**verify**).
- **D-9 Eggs.** `UnitOrder::Produce { product }` on a hatchery consumes its lowest-id idle larva (a larva may also be
  commanded directly). Cost and supply charged at once (`WaitForFood 0`: refused, never waiting). The larva morphs
  into the egg (D-5 machinery, immobile) for the product's time; at finish `count` products spawn through
  `prepare_spawn` and the exit search, take the hatchery's rally, and the egg is removed. Egg cancel per V2.
- **D-10 Inject.** An `AbilitySpec` on `hive_matron` with a new effect node `QueueLarvaInject { count: 3,
  delay_ticks: 714.286 }` on a completed own target with `larva` (validated by capability); 25 energy, range 0.1;
  stacking increments `inject_queue`; at expiry 3 larva enter `pending_release`, one per 4.464 ticks up to `limit`.
- **D-11 Warp Gate.** New row `phase_gate_dome` (`morph_only`, `power_user`, `warp_train`). `warp_gate_dome` gains a
  `MorphSpec` into it (179 ticks, requires the upgrade) with `autocast: Some(AutoMorphSpec { requires_upgrade:
  "warp_gate_tech" })`: each tick a completed idle Gateway with an empty queue whose owner has the upgrade morphs for
  free. The morph back (179) sets a hashed `auto_morph_disabled`. Autocast reads the researched set, which gives
  `warp_gate_tech` its effect (B-68 part). `Produce` on a Warp Gate is refused (no queue).
  (The automatic morph is now the Gateway's `AutocastSource::Morph` autocast, a per-unit switch the player toggles:
  plan [`2026-12-07-autocast-toggle`](2026-12-07-autocast-toggle.md) D-1, D-5.)
- **D-12 Power is derived, not stored.** `power_sources: Vec<PowerSourceSpec { network, radius, level, reach:
  CliffReach, while_under_construction, requires: Option<(network, level)>, only_while_morphing }>` on Pylon, Nexus,
  Warp Gate and Gateway rows; `power_user: Option<PowerUserSpec { network, place_level, unpowered }>` on the 13 S9
  rows; `network` an authored string resolved at load. A point's level is the highest level of any own completed (or
  flagged) source covering it under its cliff reach, `requires` evaluated in a second pass. The power phase builds
  this once per tick before production into a reused scratch (per player, bucketed on `SpatialHashGrid` cells),
  excluded from the checksum. An unpowered user does not count down its front job, refuses admission
  (`ProductionAdmissionError::Unpowered`), does not detect, threaten or attack, keeps construction and rally.
  `check_build` refuses a site whose centre lacks `place_level` (`BuildRejection::Unpowered`) at admission (from the
  player's knowledge) and on arrival.
- **D-13 Warp-in.** `UnitOrder::WarpIn { product, point }` on Warp Gates picks the lowest-id gate with a charge.
  Admission requires a charge, requirements, cost and supply (no waiting), level ≥ 1 at the point on the gate's
  network, the point visible, a free disc there (collision-class aware), ramps allowed. It pays, spends the charge
  (hashed `WarpCharge { remaining }`, recharge per product), spawns the unit at once with `is_completed: false` and
  `Entity::warp: Some(WarpProgress { progress, total: 285.714 })`, vitals from 10 % rising with progress (V5).
  Targetable and damageable, cannot act or be ordered. Gains 1 per tick, 3.2 at level 2; dies at level 0; no cancel.
- **D-14 Larva movement.** A new collision class `larva` (touches only `larva`), authored as `tall_walker` is. Wander:
  every 35.7 ticks draw a point within 0.6 of the current spot and within leash 1 of the spawn point from the world's
  `ChaCha8Rng`, only for larva. `Mover Creep` and `DeathOffCreep` wait for creep (§11).
- **D-15 Deviations recorded in WP0:** the hatchery command stands in for larva's conjoined selection; larva walk
  plain ground until creep exists.

---

## 5. Determinism, checksum, goldens

| WP | New hashed state | Schema |
|---|---|---|
| WP1 | `Entity::morph`, `ProductionItem::Morph` tag | +1 |
| WP5 | none (power derived per tick; scratch unhashed) | none |
| WP6 | `Entity::warp`, `WarpCharge`, `auto_morph_disabled` | +1 |
| WP7 | `LarvaState`, `larva_of` | +1 |

No golden produces, builds or owns a Swarm or Enclave structure. Each schema step re-records both goldens once with
the repo's proof (the new fields excluded reproduce the old checksums at every checkpoint, four targets, debug and
release). The matrix (61 × 24), battles 31 and 33 and the showcase on nine seeds stay byte-identical in every
package. Only the larva wander draws randomness, only where larva exist. The power phase runs before production;
morph and warp counters inside production in `EntityId` order; larva spawn and release after production, before
movement.

---

## 6. Work packages (one building round each)

- **WP0 Records, verification, census** (XS): settle V1–V6 and S11's `TimeStart` (Liquipedia, Blizzard guides; saved
  under `~/scratch/morphs-plan/`), register N-1 and D-15, census on the then-current `main`; findings appended as
  Amendment 1; a flipped default becomes an amendment before WP1.
- **WP1 Morph model, latent** (M): `MorphSpec`, `MorphProgress`, `ProductionItem::Morph`, `UnitOrder::{Morph,
  CancelMorph}`, `MorphAdmissionError`; load validation (increment ≥ 0, `via`/`into` exist, `morph_only`
  consistent, no cycles except declared back-morphs); ledger term; schema +1; no shipped row authors a morph. Tests
  `morph_tests.rs` on a test catalog: refusals leave state byte-equal; pay, supply, countdown, archetype switch with
  `EntityId` kept; vitals by fraction, heal; cancel 75 % and revert; death refunds nothing; structure job last-only,
  blocks the queue, keeps supply provided; cocoon cannot attack; mobile cocoon moves. Unit tests for derivation and
  validation; `runtime_catalog_tests.rs` (a morph in a copied catalog, no rebuild); `crates/gate/suites.ron` entry.
- **WP2 Directorate structure morphs** (S): `foundry_core_dome` gains morphs to `orbital_relay_dome` (625, requires
  `assembly_bay_dome`) and `planetary_bulwark_dome` (893, requires `mechanics_lab_dome`: N-1 fixed); targets
  `morph_only` at 550 and 550/150. Tests: reference values (S4, S5); the Orbital starts with 50 energy; the
  Planetary Fortress gains its weapon at finish; a builder can no longer raise either.
- **WP3 Client for morphs** (M): card entries per `MorphSpec` (positional keys, Q0115); progress in the queue panel
  and card; cancel; the render entity re-binds its media when `unit_type_id` changes on a live `EntityId` (R-3);
  look per Q-B. Tests: card, HUD, a pool re-bind unit test; steady-state allocation unchanged. No new media.
- **WP4 Swarm morphs** (S): Lair from `ancient_tree_dome` (1429), Hive from Lair (1786), Greater Spire from
  `chitin_spire_dome` (1786); Ravager from `rhino_beetle` (304), Lurker from `thorn_viper` (451), Brood Lord from
  `sky_leviathan` (604, mobile); cocoon rows from S3 (non-showcase); Lurker and Brood Lord leave `trains_units`;
  Baneling waits for Q-A. Tests: reference values; per-row morph tests; a Lurker morph refused without its den.
- **WP5 Power** (M): `power_sources`, `power_user`, network index, power phase, gating per D-12; data on Pylon, Nexus
  and the 13 users. Tests `power_tests.rs`: radius 6.5 boundary both ways; higher ground unpowered; unpowered
  countdown stands and resumes (production and research); an unpowered cannon neither fires nor detects;
  construction continues; placement refused unpowered (admission and arrival); Nexus, Pylon and Assimilator need no
  power; a Pylon dying mid-job pauses at once; fast-level fields (Nexus 7; a lower-level enabler ignored).
- **WP6 Warp Gate and warp-in** (M): `phase_gate_dome`, `warp_train` (285.714, ×3.2, S11 charges), auto-morph and
  back, `UnitOrder::WarpIn`, schema +1. Tests `warp_in_tests.rs`: research makes idle gates morph (busy ones after
  their queue); morph back disables autocast; slow 286 / fast 89, a mid-warp level change changes the rate; losing
  power kills; damage during warp; vitals rise; charges recharge per product; refusals (no power, no vision,
  occupied, no charge, supply) leave state byte-equal; ramps accepted.
- **WP7 Larva, eggs, inject, Zergling pair** (L): larva and egg rows, `LarvaSpec` on three rows, products moved,
  `larva_of`, wander, release, inject ability and effect node, schema +1. Tests `larva_tests.rs`: cap 3 at 268-tick
  spacing, timer standing when full; limit 19 with inject; inject +3 after 714; stacked injects back to back; an egg
  consumes the lowest-id larva, charges at once, refuses without supply; hatches at its time on the rally; egg cancel
  per V2; wander within leash 1 and lockstep-identical; a larva touches no other unit; a Lair keeps spawning while it
  morphs. `determinism_lockstep_tests.rs`: a larva world under two command orders. Zergling pair and Baneling per
  Q-A.
- **WP8 Client for power, warp-in and larva** (M): power-field ring while placing a power user or warping in (a UI
  decal); warp-in targeting; larva count and inject timer on the hatchery card; egg and cocoon cards. Headless tests
  only (Q-C).
- **WP9 Records** (XS): `DESIGN.md` B-86 and B-63 (except creep) closed, B-68's Warp Gate part, N-1, Production row,
  §5 throughput; evidence; As built.

**Common acceptance:** `cargo gate quick` and the WP's tests, then the verifier's `package`; C5 and C6; measured
worlds byte-identical (§5); throughput (§8).

**Scheduling.** WP1, WP2 and WP5 touch `production/` and `construction.rs`; the creep plan's WP3 touches
`construction.rs` too, so they are not built at the same time. WP7's larva movement waits for Horizon's merge
(movement files) and for creep's `has_creep_near` (§11).

---

## 7. Presentation and media (no requests)

| Item | Media needed? | Default |
|---|---|---|
| Orbital and Planetary Fortress morphs | No: both targets have Idle and Constructing clips | Source Idle clip plus progress; target clips at finish (Q-B) |
| Lair, Hive, Greater Spire, cocoons, larva, egg | Yes if shown (about 9 identities plus all Swarm units) | Not shown: no client match fields Swarm (Q-C); sim and headless card only |
| Warp Gate, Pylon, Gateway | Yes if shown | Not shown (Q-C) |
| Warp-in shimmer | A shader effect in `effects.ron` (real rendering) | With WP8 only if Q-C makes Enclave playable |
| Power-field ring | UI overlay | WP8 |

---

## 8. Throughput

New per-tick work is O(morphing) counters, an O(sources + users) power phase per player owning any (grid-bucketed,
retained buffers), and O(hatcheries + larva) larva with one draw per larva per 35.7 ticks. Shipped benchmark
scenarios contain none, so no §5 figure may move beyond noise. WP7 adds a `swarm_macro` scenario (4 hatcheries × 19
larva, 4 Queens injecting, 30 eggs); WP5 an `enclave_grid` scenario (20 Pylons, 30 users, Pylons dying). Both run at
least in real time; more than 5 % over their own baseline stops and amends.

---

## 9. Risks and stop rules

- **R-1** Changing `unit_type_id` breaks archetype-keyed caches (weapon state, `siege_weapon`, `active_mode`, hangar,
  strike magazine): a morph start resets every archetype-derived field through one function,
  `Entity::rebind_archetype`, unit-tested field by field. Stop if a field cannot be classified.
- **R-2** The supply ledger: `validate_supply_ledger` runs in every morph test.
- **R-3** The client's render-entity pool assumes a fixed archetype per id: WP3 re-binds, with a pool test.
- **R-4** Creep lands first and changes `Mover`: WP7 rebases and uses its query.
- **R-5** A measured world moves: stop, find the cause, amend before merging.
- **R-6** A V finding contradicts a default: amendment, no silent choice.

---

## 10. Out of scope (Q0002)

Overlord → Overseer and the transport Overlord; Archon merge; Hellion/Hellbat; Warp Prism phasing power; Nexus
Recall, Chrono Boost, overcharges; Orbital abilities (B-69); lift-off; per-faction construction (B-62); Queen creep
tumor and Transfuse; larva's conjoined selection; the queue limit of five (B-58); spawn-larva AI.

---

## 11. Creep hooks (plan `2026-12-02-creep`)

Larva `Mover Creep` and `DeathOffCreep`: WP7 leaves `LarvaSpec::requires_creep: bool` (false until creep); the creep
plan turns it on via `CreepField::has_creep_near` and confines the wander. The Hatchery family's creep source is the
creep plan's. Cocoon and egg rows carry no creep rule.

---

## 12. Owner questions (filed when the WP that needs them is scheduled; defaults meanwhile)

- **Q-A Zergling pair and half supply.** (a, default) one Zergling per egg at 50/1, the Baneling trained whole at its
  nest (Q0135), the pair part of B-86 open; (b) half-unit supply across the ledger (two Zerglings at 25/0.5, Baneling
  a 25/25 morph; schema change); (c) two Zerglings at 1 supply each for 50.
- **Q-B Structure-morph look.** (a, default) the source's Idle clip plus progress; (b) the target's Constructing clip.
- **Q-C Should a Swarm or Enclave start be playable in the client?** Default no (sim and headless card only); yes
  needs about 30 Swarm and 25 Enclave identities' media — flagged as a need, not a request.
- **Q-D Unit morph on a multi-selection.** Default every selected source morphs (V4); the agent's call unless the
  owner wants one per press.

## 13. Records

`DESIGN.md`: B-63 (split, creep pointing to its plan), B-86, B-68 (Warp Gate Technology), B-239 (cross-reference),
N-1, the Production row, §5 for the two new benchmark scenarios.

---

## Amendment 1 (WP0 records agent, 2026-12-02): verification, records, census

Settled against the game data (`~/scratch/combat_wp3_data/`, `5444e12f13`) and the web. Liquipedia refused every
direct fetch with HTTP 429 and the StarCraft Wiki with HTTP 402, so the web statements below are search-engine
excerpts of the named pages; each one agrees with the data cited beside it. Excerpts and notes:
`~/scratch/morphs-plan/game-data-excerpts.md` and `~/scratch/morphs-plan/web-sources.md`.

### A1.1 Records

- **N-1 is B-280** in `DESIGN.md` §4 (fixed by WP2). **D-15 is B-281** (the hatchery command stands in for larva's
  conjoined selection, `SpawnLarva` `ConjoinedLink SpawnLarvaConjoined`) and **B-282** (larva walk plain ground and
  live off creep until the creep plan supplies `has_creep_near`). B-279 was the highest number on `origin/main` and
  every branch; B-280 to B-282 were free.
- B-63 was already split into B-63a (creep) and B-63b–d (larva, warp-in, power) by the creep plan's WP0; this plan
  closes B-63b–d. The §13 "B-63 (split)" entry is done.

### A1.2 Verify items

| Item | Verdict | Source |
|---|---|---|
| V1 vitals by fraction | **Holds** for unit morphs, start and cancel. Holds by default for structure morphs: no text found; the data switches `Stats` only at the end and heals no structure morph | Liquipedia *Cocoon*: a cocoon "will be as damaged as the unit that created it, based on percentage of total life", and the percentage carries over on cancel; `liberty` AbilData:2293–2318 (`SectionArray Stats` Delay = duration, no `Finish` effect) |
| V2 egg cancel returns the larva | **Flipped.** Cancelling an egg refunds 100 % of the cost and returns its supply, but the egg dies and **no larva comes back** | `LarvaTrain` `KillOnCancel 1` (`liberty` AbilData:2476); `CAbilTrain` default has no `RefundFraction` (100 %, `core` AbilData:1028–1040); Liquipedia *Larva (LotV)*: cancelling "will kill the Egg and does not refund the larva"; *Cocoon*: larva-based cocoon 100 %, the larva is killed |
| V3 supply increment at start | **Holds**, returned on cancel | Real morphs never set `IgnoreFood`/`IgnoreUnitCost` (only the burrow morphs do, `voidmulti` AbilData `BurrowBaneling*`, `BurrowRavager*`), so cost and food difference are charged when the morph executes; Lurker "total supply of three ... the last one coming from the lurker morph" (TL.net *Legacy of the Week: Lurker*) |
| V4 unit morph on a selection | **Flipped.** One command morphs **one** source, unit and structure alike; a player morphs several by repeating the command (rapid fire) | `Flags BestUnit 1` on every `MorphTo*` and `UpgradeTo*` (`voidmulti` AbilData:1699, `void` :220, :250, `liberty` :2529, :3235, :2299), absent on `SiegeMode` (which sieges every tank); TL.net rapid-fire threads: "a banelings morph starts on each press" |
| V5 warp-in vitals | **Holds**: life and shields start at 10 %, energy at 100 %, and rise with progress; damage taken during the warp stays taken. **Addition:** a warp killed by losing power refunds 100 % of the cost and restores the gate's charge | `CAbilWarpable` `VitalStartFactor` Life 0.1, Shields 0.1, Energy 1 (`core` AbilData:1213–1219); `CAbilWarpTrain` `RefundFraction` −1 on resources, `Charge` and `Cooldown` (`core` AbilData:1221–1230); Liquipedia *Warp Gate (LotV)*: "gradually gains health and shields, but if attacked ... less health and/or shields"; "If the Pylon ... is destroyed, the unit warping in is instantly destroyed, and its mineral and vespene costs are fully refunded, and the Warp Gate cooldown is reset" |
| V6 supply and drop-off during a structure morph | **Holds**, and larva keep spawning | Source and target both carry `ResourceDropOff` and the town halls' `SpawnLarva` (`liberty` UnitData:10387–10390 and :10533–10536; :8218–8221, :8250 and :8300–8303, :8332); `Stats` switch only at the end of the morph |
| S11 `TimeStart 30` | **Inert.** The shared `WarpGateTrain` charge has `CountStart 1` = `CountMax 1`, so a new Warp Gate holds a ready charge; `TimeStart` would time only a regeneration that birth never needs. `WarpCharge` starts ready | `void` AbilData:921–932; Liquipedia *Warp Gate (LotV)*: Warp Gates "can warp in units immediately once the ... conversion from a Gateway is complete, with no cooldown timer activated" |
| D-8 larva after the hatchery dies | **Holds**: they stay and wander; they die off creep once creep recedes (B-282, creep plan) | Liquipedia *Larva (LotV)*: larvae "will die if they are not on the Creep"; StarEdit thread: an orphan larva "will meander about (and die if it touches non-creep)" |

### A1.3 Defaults changed (R-6)

- **D-5** (V4), replacing its first sentence: "`UnitOrder::Morph { into }` given to a selection morphs **one**
  source, chosen as `select_producer` chooses a producer: the first selected recipient that passes admission;
  invalid recipients refuse the whole command as they do for `Produce`. It is one transaction." WP1's tests add:
  a morph ordered to three eligible sources morphs exactly one and leaves the others byte-equal; a second command
  morphs the next. WP3's card issues one command per press. Q-D's default changes to match (A1.5).
- **D-9** (V2), replacing "Egg cancel per V2": "Cancelling an egg refunds 100 % of the product's cost and returns its
  supply; the egg dies (a `TrainingCancel` death, `CAbilTrain` `DeathTypeOnCancel`) and no larva returns." The
  egg is not a D-5 morph for cancel purposes: `MorphSpec::refund_percent` 100 and a `cancel_kills: bool` (true on
  the larva's egg morph) carry this as data. WP7's egg-cancel test asserts the refund, the supply and the larva
  count lowered by one.
- **D-13** (V5 addition), replacing "dies at level 0; no cancel": "dies at level 0 with a full refund of its cost,
  its supply returned and the gate's `WarpCharge` made ready; a warping unit killed by damage refunds nothing; no
  cancel." WP6's power-loss test asserts the refund and the ready charge.
- **D-13** (`TimeStart`): `WarpCharge` is ready when a gate finishes its morph into a Warp Gate, including after a
  morph back and forth.

### A1.4 Census on `main` `69623f12` (schema 69, unchanged since `d99ebdcf`)

- §3 catalog facts hold: `orbital_relay_dome` 150/0, 625 ticks, requires `assembly_bay_dome`;
  `planetary_bulwark_dome` 150/150, 893, requires `weapons_arsenal_dome` (B-280); `canopy_grove_dome` 150/100,
  `primal_world_tree_dome` 200/150, `apex_spire_dome` 100/150, `ancient_tree_dome` 275, `chitin_spire_dome`
  200/200 (so D-2's totals are right); `mortar_stag` is in no `trains_units`; `warp_gate_tech` is upgrade 42 with
  `effects: []`; `ProductionItem::{Unit, Research}`; `CONSTRUCTION_CANCEL_REFUND_PERCENT` 75; the Hatchery family
  provides 6 supply.
- The creep plan's WP1 is on `main`: every structure row now has `placement_requires`, and
  `crates/sim_core/tests/creep_rules_tests.rs` names `canopy_grove_dome` and `primal_world_tree_dome` (creep
  sources). WP4 keeps both rows valid there.
- **Correction to §3 "Measured worlds".** Morph-target unit rows are named well beyond the two files listed; all of
  them spawn the unit directly, so none moves as long as the target rows' stats stay as they are (D-2 changes only
  structure costs; WP4 removes `burrow_scorpion` and `spore_matriarch` from `trains_units` only):
  the loadout `showcase_siege_line` (`burrow_scorpion` ×2, so the showcase spawns a morph target);
  `crates/sim_core/tests/fixtures/matchup_matrix.ron` (`burrow_scorpion`, `spore_matriarch`, `volatile_tick`);
  `crates/sim_core/benches/throughput_scenarios.ron` (`spore_matriarch`); sim tests `missile_mover_tests.rs`
  (`mortar_stag`, `spore_matriarch`), `burrow_attack_tests.rs`, `abduct_tests.rs`, `fungal_growth_tests.rs`,
  `psionic_storm_tests.rs`, `spells_and_abilities_tests.rs` (`burrow_scorpion`); `catalog_reference_values_tests.rs`
  (`warp_gate_tech`, which WP6 changes); client `effect_catalog_tests.rs`, `tests/data/effect_lab_blocks.ron`; and
  `asset_baker/tests/fixtures/unit_prompts_golden.txt` (clips of all four unit targets). Goldens still hold no
  `Produce`, `Build` or `Research`; every loadout's town hall is `foundry_core_dome`; `assets/media/required_set.ron`
  names no Swarm or Enclave structure.
- Owner questions Q0166–Q0168 are answered and concern creep and Horizon; none bears on this plan.

### A1.5 Owner questions, drafted for the orchestrator to file

- **Q-A Zergling pair and half supply** — first needed by **WP4** (the Baneling morph waits for it), then WP7.
  "5.0.14's larva makes two Zerglings for 50 minerals and 1 supply (0.5 each), and the Baneling is a 25/25 morph of
  one Zergling. Our supply is whole units. (a, default) One Zergling per egg at 50/1, the Baneling trained whole at
  its nest (Q0135), the pair part of B-86 left open; (b) half-unit supply across the ledger, two Zerglings at 25/0.5
  each and the Baneling a 25/25 morph (a checksum schema change); (c) two Zerglings for 50 at 1 supply each (a
  supply deviation)."
- **Q-B Structure-morph look** — first needed by **WP3**. "While a Command Center analogue morphs into an Orbital or
  Planetary Fortress analogue, what should it show? (a, default) its own Idle clip with a progress bar, switching
  to the target's clips at finish; (b) the target's Constructing clip for the whole morph."
- **Q-C Playable Swarm or Enclave start** — first needed by **WP8** (WP3 shows Directorate morphs only). "Should a
  player be able to start a match as Swarm or Enclave in the client? (a, default) no: their larva, morphs, power and
  warp-in run in the simulation and the headless card only; (b) yes, which needs media for about 30 Swarm and 25
  Enclave identities (flagged as a need, not a request)."
- **Q-D Unit morph on a multi-selection** — first needed by **WP1** (admission semantics). Changed by V4: "With
  several Roach analogues selected, should one Morph command turn (a, default, as 5.0.14's `BestUnit`) one of them
  into a Ravager analogue, the player repeating the command for more, or (b) every selected one (a recorded
  deviation that allows more)?"

---

## As built: WP1 (branch `morphs-wp1`, 2026-12-04)

The latent morph model. No shipped row authors a morph or is `morph_only`; every behaviour is proved on a test catalog
(the shipped one with a morph authored in memory) and on a copied `units.ron`.

### What was built

- `sim_types::morph::MorphSpec` (D-1): `into`, `via` (slugs, resolved per command as `trains_units` are), `ticks`
  (exact `SimScalar`), `refund_percent` (omitted: 75, `DEFAULT_MORPH_REFUND_PERCENT`), `requires_structures`,
  `mobile_while_morphing`, `heal_on_finish`, `queue`, `cancel_kills` (Amendment 1 D-9) and `back_morph`;
  `whole_ticks()` (⌈ticks⌉, at least 1) and `refund_of(paid)` (rounded down). `ArchetypeCapabilities::morphs`; units
  author it under `capabilities`, structures at the top level of their row. `UnitArchetype::morph_only` (D-3) on both
  files.
- `sim_core::catalog::morphs`: `MorphIncrement` and `UnitCatalog::morph_increment` (D-2: target totals less source
  totals, `None` when any is negative), `UnitCatalog::morph_spec`, and `validate_morphs`, run from
  `validate_production_references` once both files are loaded. It refuses, naming `morphs.<field>`: an unresolved or
  duplicate target, cocoon or required structure (requirements must be structures); a target or cocoon equal to the
  source, or a cocoon equal to the target; `ticks ≤ 0`; `refund_percent > 100`; `queue` not equal to "the source is a
  structure"; a structure morph into another shape, or with `via`, `mobile_while_morphing` or `cancel_kills`; a unit
  morph into a structure or through a structure; a negative increment; a hangar on the source, target or cocoon; a
  `back_morph` whose target has no forward morph back; a cycle of forward morphs. A `morph_only` row must be some
  morph's target and in no `trains_units`.
- `sim_core::production::morph`: `MorphProgress` (on `Entity::morph`: source, target, exact remaining and total
  ticks, paid minerals and gas, supply increment), `MorphAdmissionError`, `admit_morph`, `cancel_morphs`,
  `advance_morphs`, `complete_structure_morph`. `ProductionItem::Morph`; `UnitOrder::{Morph { into }, CancelMorph}`
  routed as instant game commands (`GameCommandError::Morph`); `Entity::rebind_archetype` (R-1), `Entity::morph()`,
  `Entity::is_morphing()`; `BuildRejection::MorphOnly`; `QueuedItem::Morph` in the player view.
- Client: only what the new variants require: feed sentences for every `MorphAdmissionError`, `MorphingRecipient`
  and `MorphOnly`; the queue panel labels a morph job with its target; the command filter sends `Morph` to members
  with a morph into the target and `CancelMorph` to members that morph. Card entries are WP3.
- Gate: rule "morph model" in `crates/gate/suites.ron` (the three morph files select `sim_core/morph_tests`,
  `sim_core/runtime_catalog_tests` and `client/lib`, whose feed tests match every refusal).
- Q-D filed as [Q0176](../questions/closed/0176-unit-morph-on-a-multi-selection.md), default (a), which WP1 builds.

### Decisions (as built)

- **AB-1 One source, selection order (Amendment 1 D-5).** The source is the first recipient, in the command's order,
  that is completed, has a morph into the target and is free; every recipient must exist, be owned, alive and not
  carried, or the command is refused as for `Produce`. Not free, in this order: already morphing or its queue ends in
  a morph (`AlreadyMorphing`), carries passengers (`CarriesPassengers`, 5.0.14 `HasNoCargo`, applied to units too), in
  a mode, sieged or channelling (`InMode`), stunned, cast-locked or displaced (`ActionLocked`). When an eligible
  recipient exists but none is free, the first one's reason is returned. Then the requirements, minerals, gas and the
  supply taken now.
- **AB-2 Increments are derived on use, not stored.** Admission and cancel read the rows through `morph_increment`;
  loading checks it is representable. A row edited in memory therefore prices its morph at once.
- **AB-3 Ledger term (D-7).** A unit morph's supply increment stays in `MorphProgress::supply_delta`, counted by
  `validate_supply_ledger` as its own term, until it finishes (moved into `captured_supply_used`), is cancelled
  (returned) or the unit is reaped (released with it). This is D-7's "moves `captured_supply_used` at start" with the
  same totals, but keeps a cancel exact. A structure's morph job holds it as `reserved_supply`, as a training job does,
  and takes it when it starts.
- **AB-4 Timing.** Unit morphs count down in `advance_morphs`, right after the queues advance, in `EntityId` order;
  the admitting tick counts, and the unit becomes the target on the update the exact remainder reaches zero or below,
  ⌈ticks⌉ updates after admission. A structure's job counts `whole_ticks()` in the queue's `u32` countdown and
  finishes on the same update.
- **AB-5 Cancel.** A unit morph returns `refund_of` its payment and its supply and reverts to the source (vitals by
  fraction); with `cancel_kills` the unit's life and shields go to zero after the refund and the tick's reap removes
  it. A structure's morph job returns all while queued and `refund_of` while running, through `CancelProduction` or
  `CancelMorph`. `CancelMorph` acts on every selected morphing unit and every selected structure whose queue ends in a
  morph, in id order, and answers `Refunded` with the sum. Death returns nothing.
- **AB-6 A morphing unit.** Its weapon does not step, it acquires, casts, dashes and boards nothing
  (`steps_weapon`, `acquires_for`, ability casts, the attack dash and `passenger_busy` read `is_morphing`). Commands
  drop it like a housed unit (`GameCommandError::MorphingRecipient` when none is left) except `CancelMorph`, and a
  move, a follow or a stop when its morph lets it walk. Admission clears its orders (through `rebind_archetype`) and
  sets `is_immobile`/`unpushable` unless `mobile_while_morphing` and the stage archetype moves. Every archetype
  switch (start, finish, cancel, a structure's finish) also releases the entity's entry in the hashed turret tracking
  table, which belongs to the old archetype's weapon.
- **AB-7 Vitals and energy (V1).** Life and shields scale as the same fraction of the new maximum, rounded down in
  Q32.32; a living unit keeps at least the smallest positive life; a vital whose old maximum is zero starts full.
  `heal_on_finish` fills both at the end. Energy is not scaled: a source without an energy pool gets the target's
  start energy at the end (the Orbital's 50); otherwise the energy is kept, capped at the target's maximum. A cocoon
  without an energy pool clamps energy to zero in upkeep, so a source with energy would lose it; no 5.0.14 morph source
  has energy (Roach, Hydralisk, Corruptor, Zergling, Command Center, Hatchery, Lair, Spire, Gateway), so this is
  recorded, not handled.
- **AB-8 Structures.** A structure morph keeps the footprint and map record (validation requires the same shape),
  rallies and drop-off; its supply provision becomes the target's at the end (`captured_supply_provided` and the
  economy move together). Upgrades apply to the new type's life maximum.
- **AB-9 Out of WP1.** D-11's `autocast` (WP6, with the research gate); D-5's "the new unit takes the source's rally
  order", which concerns hatching (WP7); the client's `build_entries` skip of `morph_only` rows and card entries (WP3).

### Checksum schema 76

`Entity::morph` after `ability_uses` (an option tag, then source, target, remaining, total, paid minerals, paid gas,
supply increment); `ProductionItem` tag 2 (`Morph`, then the target); `UnitOrder` tags 25 (`Morph`, then the target)
and 26 (`CancelMorph`). Built first at a provisional 76 on `main` `85584a4d` (schema 73), then merged with `main`
`26019f26` (schema 75: B-250's convex bevels, 74; the creep plan's `ability_uses`, 75), where 76 is the next number.

**Latency proof (against `26019f26`).** With `Entity::morph` unhashed and the schema at 75, `golden_replay` and
`golden_replay_orders` reproduce `main`'s lists at every checkpoint and `DEFAULT_SANDBOX_CHECKSUM` reproduces
`13_210_360_871_475_820_910`, on native debug and release and wasm32-wasip1 debug and release; the 14 pinned checksums of
`horizon_pocket_tests`, `horizon_wp21_tests` and `horizon_wp23_tests`, and `movement_contact_tests`, reproduce on
native debug and release. Then the morph was hashed and both goldens, the sandbox constant
(`14_940_691_786_893_715_989`) and the 14 Horizon values (tick counts identical) were re-recorded for the schema bytes
only; the new values reproduce on all four builds. No world moved for any other reason. (The same proof was made
before the merge against `85584a4d`.) `rebind_archetype` also resets `ability_uses`, which is slot-indexed by the
archetype's abilities.

### Tests

- `crates/sim_core/tests/morph_tests.rs` (9): refusals leave the checksum unchanged (unknown target, no eligible
  source, nothing to cancel, missing structure, minerals, gas, supply, a foreign recipient); a unit morph pays 50/75,
  takes 1 supply, is its cocoon, counts 20.25 ticks down and is the target with the same id on its 21st update;
  vitals by fraction through the cocoon (40 → 20 of 50 → 80 of 200) and the heal (200); a cancel returns 37/56 and
  the supply and reverts at the same fraction; a `cancel_kills` cancel returns all and the unit dies, a death while
  morphing returns nothing but the supply; one command morphs one of three sources, the others' state unchanged, and
  a second the next; a structure morph is the last job, closes the queue (`Produce` refused, a second morph
  `AlreadyMorphing`), keeps the supply provided, returns all queued and 75 % (112/112) running, and becomes the target
  (life 500/1000 → 1000/2000, energy 50, supply provided 22); a cocoon does not attack and an attack order to it is
  refused while an unmorphing twin hits; only a mobile cocoon walks. `validate_supply_ledger` and an empty diagnostic
  list are checked after every step.
- Unit tests: `catalog::morphs` (increment derivation; the shipped catalog authors no morph; valid morphs load;
  every validation rule refuses naming its field; a cycle needs a declared reverse; `morph_only` reached and not
  trained); `entity::rebind_tests` (every field kept, scaled or reset; vital scaling edges); `checksum::encoding`
  (the progress's bytes, tags 2, 25 and 26, an entity hashes its morph: red until the morph was hashed);
  `sim_types::morph` (whole ticks, refunds, RON defaults and unknown fields) and the morph commands' RON round trip;
  the order classification tables.
- `runtime_catalog_tests::an_authored_morph_loads_and_runs_without_recompiling`: a morph written into a copied
  `units.ron` loads (default refund 75, 13 whole ticks) and morphs the unit through a command on its 13th update; one
  naming no row is refused at load as `morphs.into`.

---

## As built: WP2 (branch `morphs-wp2`, 2026-12-04)

The Directorate's command-hall morphs, as shipped data on top of WP1's model. No code names a unit (C5).

### What was built

- `foundry_core_dome` authors two structure morphs (`queue: true`, refund omitted so the default 75 %):
  - into `orbital_relay_dome`, `ticks: 625.0` (35 Normal s, exact), requires `assembly_bay_dome` (`HaveBarracks`);
  - into `planetary_bulwark_dome`, `ticks: 892.857142857` (50 Normal s, exact; `whole_ticks` 893), requires
    `mechanics_lab_dome` (`HaveEngineeringBay`): **B-280 fixed**.
- Both targets are `morph_only` and carry the 5.0.14 totals, 550/0 and 550/150 (D-2), so the increments are 150/0
  and 150/150 with no supply. Their own `requires_structures` are emptied: the requirement belongs to the morph
  (5.0.14 puts it on `UpgradeToOrbital` / `UpgradeToPlanetaryFortress`, not on the unit), and a morph-only row is
  never built. Their `build_time_ticks` (625, 893) are kept; nothing reads a morph-only row's build time.
- `PlayerView::options` no longer offers a `morph_only` row to raise (`SimWorld::record_options` skips it), so the
  view keeps agreeing with admission (`BuildRejection::MorphOnly`).
- Tests: `crates/sim_core/tests/command_hall_morph_tests.rs` (4, written red first): reference values (S4, S5: time,
  whole updates, requirement, refund, queue, no heal, totals and increments, no trainer); the Orbital analogue
  refused without the Barracks analogue, paying 150 and becoming the target with the same id and 50 energy on its
  625th update; the Planetary Fortress analogue refused with the Armory analogue alone (B-280), paying 150/150, not
  firing while it morphs and firing at a held enemy in range once it has finished (893 updates); a builder refused
  `MorphOnly` for both targets and admitted for the Command Center analogue at the same site. Rule "morph model" in
  `crates/gate/suites.ron` selects the new target.

### Tests changed because a morph-only row is no longer buildable (no world moved)

Each of these picked rows by data and now meets the two targets, which a builder may no longer raise; each change
excludes `morph_only` rows from "what a builder raises" and leaves the row the test used before unchanged:

- `construction_lifecycle_tests::a_foundation_can_be_destroyed_for_no_refund_and_does_not_fight` chose the first armed
  dome without a requirement; with the Planetary Fortress analogue's requirement emptied it chose that row and was
  refused `MorphOnly`. It skips morph-only rows and chooses the same row as on `main`.
- `creep_placement_tests::a_row_refusing_creep_is_refused_on_creep` and
  `footprint_flag_tests::a_town_hall_is_refused_within_reach_of_minerals` admitted every raisable row with the flag;
  the two targets keep the flags (their placement previews are still checked) but are skipped for admission, and the
  town-hall test asserts five raised rows of the seven that check `NearResources`.
- `player_view_tests::can_raise_matches_admission_for_every_catalog_pair` accepts `MorphOnly` for a morph-only row.
- WP1's tests author their own morphs on the shipped catalog: `morph_tests.rs` and `catalog::morphs`'s unit tests
  now start from the shipped catalog less its morphs (otherwise replacing the Command Center analogue's list would
  leave a morph-only row unreached); `the_shipped_catalog_authors_no_morph` became
  `the_shipped_morphs_validate_and_reach_every_morph_only_row`.

### Measured worlds

No shipped scenario, loadout or golden has a builder raising either row (Amendment 1 A1.4: goldens hold no `Build`),
so §3's rule needed no scenario edit. The catalog is not hashed and no world builds either row, so no checksum
moved: `golden_replay_tests` pass unchanged (native debug; release and `wasm32-wasip1` are the package gate's). The
only behaviour that moved is admission of a `Build` of either target, now `MorphOnly`.

---

## As built: WP3 (branch `morphs-wp2`, 2026-12-04)

The client for morphs. Directorate structure morphs are the only shipped morphs; everything is driven by
`MorphSpec` data and the viewer's `PlayerView`, so WP4's Swarm morphs need no client change for their card entries.

### What was built

- **View.** `CommandSubject::Morph(target)` (declared last, so it sorts after every train, raise and research):
  `SimWorld::record_options` offers each authored morph of a completed type once, priced at the increment
  (`UnitCatalog::morph_increment`, supply included) and locked by the morph's own `requires_structures`
  (`OptionLock::MissingStructure`). Not hashed; the view is derived output.
- **Card.** `ArchetypeCommands::morphs` lists each archetype's targets in authored order, and `raises` leaves out
  `morph_only` rows, so the build list never offers them (D-3). The root list gains one `CardLabel::Morph(target)`
  entry per offered morph after the train and research entries and before the rally entries; it sends
  `UnitOrder::Morph { into }` to the selection, one command per press (Q0176 default (a)), is captioned "Morph into
  <target>", priced at the increment, locked by the missing structure, and `NoMedia`-locked when the target has no
  presentable media (the client's existing rule for a product without media). Keys follow positions (Q0115).
  A structure whose queue ends in a morph is busy (D-6): it contributes no train, research or morph entry, and the
  card shows `CardLabel::CancelMorph` ("Cancel morph", `UnitOrder::CancelMorph`) instead; rally entries stay.
- **Progress.** The queue panel already lists a structure's morph job (WP1) with its progress bar and the target's
  name. The focused structure's card (the selection column) adds `FocusedUnit::morph` (`MorphFocus { target,
  progress }`, own structures only) with a cached `HudModel::morph_line`, "Morphing into <target>", rewritten only when
  the target changes, and a progress bar; `HudGeometry::morph_line` records where it was drawn.
- **Look (Q-B, filed as [Q0177](../questions/closed/0177-structure-morph-look.md), default (a)).** The morphing
  structure keeps its own Idle clip; progress is shown only in the HUD (the world view shows no production progress,
  the HUD plan's D-11); the bubble switches to the target's clips on the update the morph finishes. No media was made
  or requested (§1.2).
- **Re-bind (R-3).** `RenderEntityMap::rebinds(drawn, record)` says whether a live entity's record names another
  archetype than the one it drew, and counts it in `RenderPoolStats::rebound`. The live synchroniser then rebuilds the
  bubble's frame with no previous flipbook phase (the target's clips start on that frame), updates it in place (atlas,
  uniform, mesh, record) and restyles its indicator children from the new record as an arrival's are. Membership does
  not change (no park, no spawn, no reuse), and the unit's looks, stance track and foot ripple are kept: it is the same
  unit.

### Decisions (as built)

- **AB3-1 Unit morph presentation waits for WP8.** No Directorate unit morphs, and no Swarm start is playable (Q-C),
  so a morphing *unit*'s progress (a cocoon or an egg) has no card or queue row yet: `PlayerView` carries no unit morph
  progress. WP8's "egg and cocoon cards" adds it; the card's cancel entry already reads structures only.
- **AB3-2 A busy structure hides its production entries** rather than showing them locked: admission refuses every
  job behind a morph, and 5.0.14's card shows only the cancel while a structure upgrades.

### Tests

- `client::battle_hud::card` unit tests: a morph source offers each morph after its trains and before its rally,
  with its position's key, the increment as price, the missing structure as lock and "Morph into <target>" as caption,
  all enabled once the structures stand; a morphing structure offers its cancel and its rally only, and a twin that is
  not morphing still offers the morph; a builder's list never offers a morph-only row and still offers the source.
- `client::battle_hud::catalog`: targets in authored order; no morph-only row raised.
- `client::render_pool`: `a_morphed_unit_is_rebound_in_place_and_counted` (the pool re-bind unit test).
- `sim_core/player_view_tests`: `the_view_offers_each_morph_at_its_increment`; the view/admission agreement issues each
  morph option alone (cancelling an accepted one) so a source's second morph is judged by its own lock.
- `client/battle_card_tests` (headless, real input): the morph key sends one `Morph`, the increment is paid, the queue
  row and the card's line and bar show the progress, the card offers only cancel and rally, the cancel entry returns
  75 % and clears the row, line and bar; the build list offers no morph-only row.
- `client/render_pool_tests::a_morphed_structure_keeps_its_bubble_and_draws_its_target` (headless): the same entity,
  one re-bind, no spawn or reuse, the target's atlas, the clock started on the re-bind frame and kept after.
- Steady state: `client/sync_steady_state_tests` and `client/sync_allocation_count_tests` unchanged and green (a frame
  without a type change takes the old update path; the comparison of two ids is the only new per-record work).

---

## As built: WP4 (branch `morphs-wp4`, 2026-12-04)

The Swarm's morphs, as shipped data on WP1's model, and one rule WP2 already needed: a morphed structure meets
its source's requirements. No code names a unit (C5). The Swarm is not playable in the client (Q-C), so these rows
stay latent in shipped play; no media was made, requested or faked (Q0174 (b)).

### What was built

- **Structure morphs** (`queue: true`, refund omitted so 75 %, no heal), exact ticks:
  - `ancient_tree_dome` → `canopy_grove_dome` (Lair), 1428.571 (1429 updates), requires `spawning_hollow_dome`;
  - `canopy_grove_dome` → `primal_world_tree_dome` (Hive), 1785.714 (1786), requires `infestation_nursery_dome`;
  - `chitin_spire_dome` → `apex_spire_dome` (Greater Spire), 1785.714 (1786), requires `primal_world_tree_dome`.
  The three targets are `morph_only` at D-2's totals (425/100, 625/250, 300/350; increments 150/100, 200/150,
  100/150) with their own `requires_structures` emptied (the requirement is the morph's, as in WP2).
- **Unit morphs** (`capabilities.morphs`, `heal_on_finish` per `PostMorphHeal`):
  - `rhino_beetle` → `mortar_stag` (Ravager) via `ravager_cocoon`, 303.571 (304), requires `carapace_mound_dome`
    (5.0.14 `HaveBanelingNest2`, the Roach's own requirement, i.e. the Roach Warren); increment 25/75, 1 supply;
  - `thorn_viper` → `burrow_scorpion` (Lurker) via `lurker_egg`, 450.893 (451), requires `burrow_spire_dome`;
    50/100, 1 supply;
  - `sky_leviathan` → `spore_matriarch` (Brood Lord) via `brood_lord_cocoon`, 604.164 (**605** updates),
    `mobile_while_morphing`, requires `apex_spire_dome`; 150/150, 2 supply.
  The three targets are `morph_only`; their totals were already 5.0.14's (B-239). Lurker and Brood Lord left
  `trains_units` (`burrow_spire_dome` now trains nothing and, like `LurkerDenMP`, has no rally).
- **Cocoon rows (S3)**, unit ids 49–51, `sylvan_swarm`, not showcase, no weapon, no cost, no prompts or media:
  `ravager_cocoon` (100 life, armour 5, radius 0.75, inner radius 0.5, ground, immobile), `lurker_egg` (100,
  armour 1, radius 0.5, ground, immobile), `brood_lord_cocoon` (200, armour 2, radius 0.625, air, 0.0787 per tick,
  Biological + Massive, `swarm_flyer_carapace` per `ZergFlyerArmors`); all sight 5, `AttackTargetPriority` 10.
- **Tech aliases** (`UnitCatalog::meets_requirement`, `catalog/morphs.rs`): a completed structure meets a
  requirement of its own type and of every type that reaches it by forward morphs (never through a `back_morph`).
  This is 5.0.14's `TechAliasArray` for every morphable structure (Lair and Hive alias the Hatchery, Hive the
  Lair, Greater Spire the Spire, Orbital and Planetary Fortress the Command Center, Warp Gate the Gateway).
  Admission (`missing_prerequisite`), the player view's locks (`prerequisite_lock`) and `TechTreeValidator` use it.
- **Kept cards.** The Lair and Hive analogues research the Hatchery analogue's `pneumatized_carapace`; the Greater
  Spire analogue trains (`sonic_bat`, `sky_leviathan`) and researches (flyer attacks and carapace 1–3) what the
  Spire analogue does.
- **Q-A filed** as [Q0178](../questions/closed/0178-zergling-pair-and-half-supply.md), default (a): the Baneling
  stays trained whole (Q0135 (a)); no Baneling morph or cocoon.
- Gate: rule "morph model" selects `sim_core/swarm_morph_tests`.

### Decisions (as built)

- **AB4-1 Brood Lord 605 updates, not 604.** Times are stored exact, as WP2's: 33.8332 × 25 / 1.4 = 604.164
  ticks, which WP1's countdown (AB-4) finishes on update 605. The plan's "604" is the rounded value.
- **AB4-2 Requirements follow morphs (a WP2 gap).** Without the alias rule, morphing a Lair into a Hive (or a
  Command Center into an Orbital) would relock everything that requires the source. The rule is derived from the
  morphs rather than authored as a new `tech_aliases` field: every 5.0.14 alias of a morphable structure has this
  form, and it needs no data duplicated.
- **AB4-3 A morphed structure keeps its source's card** until WP7 moves Zerg production to larva: the Greater
  Spire analogue trains the Spire analogue's units (5.0.14's larva are gated by `HaveSpire`, which the Greater Spire
  meets), and the Lair and Hive analogues research the Hatchery analogue's upgrade (the same card in 5.0.14).
- **AB4-4 Cocoon details not in the data.** No `Acceleration` is authored on any cocoon: authored instant (3.136,
  as the game's 1000). Immobile cocoons have speed 0 (no `Speed`, or the move ability removed); their immobility is
  the morph's in any case (WP1 AB-6). The Lurker egg's radius and inner radius are the core defaults, 0.5.

### Tests

- `crates/sim_core/tests/swarm_morph_tests.rs` (9, written red first): reference values of the six morphs
  (time, whole updates, requirement, refund, queue, heal, movement, cocoon, increments, totals, morph-only, no
  trainer); the S3 cocoon rows; every unit morph pays, takes its supply, is its cocoon and becomes its target with
  the same id at full life on its last update; every structure morph runs as a queue job to its target; only the
  Brood Lord cocoon walks; the Lurker morph refused `MissingPrerequisite(Lurker Den)` with the world equal to one
  that never asked, then admitted with the den; a Hive analogue meets a Lair requirement (a first-level upgrade
  researched with a Hive and no Lair); the morphed structures keep their sources' cards; each cocoon keeps its
  source's layer.
- `catalog::morphs` unit tests: `a_morph_target_meets_its_sources_requirements` (transitive, one way, not through a
  reverse) and `the_shipped_morph_targets_meet_their_sources_requirements`.

### Tests restated (rows picked by data; no world moved)

- `catalog_reference_values_tests`: the three cocoons gain rows in the unit attribute, vitals, sight, radius,
  terrain-radius and acceleration tables (the tables cover every unit row); the count of units with a smaller inner
  radius goes 17 → 18 (the Ravager cocoon).
- `weapon_catalog_rules_tests::b8_…`: the cocoons' `AttackTargetPriority` 10 is listed (S3); every other unit
  stays 20.
- `creep_placement_tests::a_row_requiring_creep_is_refused_off_creep`: a morph-only row (the Greater Spire
  analogue) keeps its preview checks and is skipped for builder admission, as WP2 did elsewhere.
- `creep_rules_tests::one_shipped_unit_generates_creep`: the creep generation switch's upgraded town halls are the
  morph-only creep sources (their requirements moved to the morphs).
- `footprint_flag_tests::a_town_hall_is_refused_within_reach_of_minerals`: three raised rows of the seven (Lair and
  Hive are morph-only now).
- `regeneration_tests`: foundations are laid only of rows a builder raises (morph-only rows skipped).
- `asset_baker/prompt_tests::actions_every_unit_prompt_matches_the_golden_list` lists every mobile row's composed
  prompt hash: the cocoons' four lines (their fallback prompts from name and lore) were added to
  `unit_prompts_golden.txt`; no other line moved. These are prompt texts only, never sent; no media was requested.
- `client::battle_hud::catalog::…morph_only_rows_are_never_raised`: "the source itself is still raised" now picks
  the first built structure-morph source (the first morph source by catalog order is now a unit, which is trained).

### Measured worlds

No golden, scenario or loadout builds, trains or morphs a Swarm row (Amendment 1 A1.4); the loadout and matrix rows
that spawn `burrow_scorpion`, `spore_matriarch` or `mortar_stag` spawn them directly, which `morph_only` does not
affect, and their stats are unchanged. `golden_replay_tests`, the matchup tests and the determinism test pass
unchanged (native debug); no checksum moved. The behaviour that moved: a builder can no longer raise the Lair, Hive
or Greater Spire analogues (`MorphOnly`), no structure trains the Lurker or Brood Lord analogues, and a morphed
structure now meets its source's requirements.

## As built: WP5 (branch `morphs-wp5`, 2026-12-04)

Power fields and power users (D-12), as shipped data on a derived, unhashed power phase. No checksum schema change:
nothing new is hashed. No code names a unit (C5).

### What was built

- `sim_types::power`: `PowerNetworkId`, `CliffReach` (`Any`, `NotHigher`, `NotLower`: 5.0.14 `CliffLevelFlags`),
  `PowerSourceSpec` (`network`, `radius`, `level`, `reach`, `while_under_construction`, `requires:
  Option<PowerRequirement { network, level }>`, `only_while_morphing`) and `PowerUserSpec` (`network`, `place_level`,
  `min_level`). `ArchetypeCapabilities::{power_sources, power_user}`.
- `sim_core::catalog::power`: structure rows author `power_sources` and `power_user` with network names; the loader
  extends `UnitCatalog::power_networks` with each batch's new names (ids in order of first appearance) before
  converting rows, and `validate_power` (run from `validate_production_references`) refuses, naming row and field: a
  radius not finite and positive, a level below 1, an unknown or blank network, power on a unit, a user or a
  requirement on a network nobody provides, a requirement on a network that has conditional fields (so one second
  pass settles every requirement), and `only_while_morphing` on a structure with no structure morph.
- `sim_core::power`: the power phase `SimWorld::update_power`, run **first in every tick, before commands**, so
  admission, production, construction, acquisition, vision and weapons all read the power of the state the
  previous tick left. Active fields go into a retained vector sorted by (owner, network, bucket row, bucket column),
  buckets as wide as the largest active radius (so a point's fields lie in the 3 × 3 buckets around it, found by
  binary search; `// PERFORMANCE RATIONALE`); conditional fields are switched on in a second pass; each power user's
  level at its centre is recorded in `EntityId` order. Queries: `is_unpowered`, `user_power`, `power_level_at`,
  `threatens`. A field covers a point at distance ≤ radius (inclusive), on a cliff level its reach admits, judged
  by the cliff level of the cell under each centre.
- Gating (D-12, 5.0.14 `PowerUserQueue`): a completed user below `min_level`
  - does not start or count down its front job (production, research, a structure morph job): `advance_production`;
  - admits nothing: `select_producer` returns `ProductionAdmissionError::Unpowered(first)` when every permitting
    completed recipient is unpowered (a powered one in the selection is chosen instead);
  - neither acquires nor steps its weapon (its weapon phase is kept) nor casts;
  - detects nothing (`SuppressDetection`; the vision source is recast when its detection radius changes);
  - is no threat to enemies' target ranking (`SuppressThreat`: `SimWorld::threatens` replaces `is_threat_to` in
    acquisition, the frontier's pursuit ranking and `sim_fixtures`' contact checks);
  - keeps construction (foundations are never unpowered) and rally.
- Placement: `check_site_excluding` refuses a power user whose site centre lacks `place_level`
  (`BuildRejection::Unpowered`, `SiteRefusal::Unpowered`), so the preview, admission and the builder's arrival all
  judge power; a player always knows its own fields.
- Data (`structures.ron`, cited per row): the Pylon analogue's `PowerSource` (6.5, level 1, `NotHigher`) and
  `PowerSourceFast` (6.5, level 2, `NotHigher`, requires `fast_enabler` level 2); the Nexus analogue's
  `FastEnablerPowerSourceNexus` (7, level 2, `NotLower`, on under construction); `power_user` (network `power`, place
  and min level 1) on the 12 users of S9 that exist: Gateway, Forge, Photon Cannon, Shield Battery, Cybernetics
  Core, Twilight Council, Stargate, Robotics Facility, Templar Archives, Dark Shrine, Robotics Bay, Fleet Beacon
  analogues. The Nexus, Pylon and Assimilator analogues author no user.
- Client: feed sentences for `ProductionAdmissionError::Unpowered` ("the structure is unpowered") and
  `BuildRejection::Unpowered` / `SiteRefusal::Unpowered` ("must be placed in a power field", 5.0.14's wording).
- Benchmark: the `enclave_grid` row of plan §8 (`power_sources: 20, power_users: 30`, 100 units, 250 warm ticks;
  the lowest-id field provider and armed user, found by property) and its mean of unpowered users per tick.
- Gate: rule "power" in `crates/gate/suites.ron`.
- `SimWorld` keeps its size: the power workspace and the hangar scratch are boxed (the hangar phases take the box's
  contents, never the box, so no allocation was added); `hull_turning_tests` holds two worlds in a stack array.

### Decisions (as built)

- **AB5-1 Power runs before commands, not just before production.** D-12 places the phase before production; running
  it first also gives command admission the current power. A field that comes into being during a tick's production
  (a Pylon completing) powers from the next tick; a Pylon reaped at the end of tick N leaves its users unpowered on
  tick N + 1's first production update ("pauses at once").
- **AB5-2 No `unpowered` field on `PowerUserSpec`.** The structures' only 5.0.14 behaviour is `PowerUserQueue`'s,
  which the code applies; the warping unit's `KillIfUnpowered` (`PowerUserWarpable`) is WP6's rule on the warp
  state, not a structure user. `min_level` stands for the stage array's `MinPowerLevel 1`.
- **AB5-3 The Gateway's morphing enabler and the Warp Gate's enabler wait for WP6**, with the Warp Gate row and the
  Gateway's morph: validation refuses `only_while_morphing` on a structure without a structure morph.
- **AB5-4 Morph admission is not yet gated on power.** No shipped power user authors a morph until WP6; an unpowered
  structure's morph job already stands in the queue. WP6 adds `MorphAdmissionError::Unpowered` with the Warp Gate
  morph.
- **AB5-5 The unpowered Shield Battery** has no authored ability, so the cast gate has nothing to stop on it yet.
- **AB5-6 Cliff levels** are the cell's plateau under each centre; a ramp cell counts as its lower level (warp-in
  onto ramps is WP6's).

### Measured worlds (no world moved)

Census on `4d2f7033`: every shipped loadout's town hall is `foundry_core_dome` and no loadout names a structure
otherwise; the scenarios name only loadouts; the goldens place only `foundry_core_dome`; the matchup matrix spawns
units only; the benchmark's razed and creep rows place Swarm structures. No shipped world holds a power source or a
power user, so the power phase derives nothing in any of them and no checksum or outcome can change (power state is
unhashed in any case). The only behaviour that moved is that of Protoss-analogue power users wherever a test or a
player places them.

### Tests

- `crates/sim_core/tests/power_tests.rs` (12): the shipped rows (S9, S10); the field's edge at exactly 6.5 in four
  directions and one 1/1024 beyond, and a user's centre at 6 (powered) and 7 (unpowered), then powered by a second
  Pylon and unpowered again when it dies; higher ground unpowered, lower ground powered; an unpowered production
  countdown stands for 41 updates, admission is refused `Unpowered`, and under a new Pylon it resumes and the unit
  arrives after exactly its remaining time; the same for a Forge research; a Pylon dying mid-job pauses it on the next
  update; an unpowered cannon neither fires nor detects for 100 updates, and does both once powered; construction
  continues after the Pylon dies and the completed Gateway is unpowered; placement refused at admission and on
  arrival (the Pylon dies while the builder walks: `BuildAbandoned(Unpowered)`, no foundation); the Nexus, Pylon and
  Assimilator need no power (raised and training unpowered); fast level 2 within 7 of the Nexus, level 1 beyond, a
  Nexus foundation under construction enables, a Nexus on higher ground does not; a level-1 enabler is ignored.
  **Red first:** with the gates disabled (`is_unpowered` false, placement always powered) 8 of the 12 fail; the 4
  that pass read only data and derived levels.
- Unit tests: `sim_types::power` (reach table, RON default); `catalog::power` (shipped networks and 12 users;
  network table; every row and catalog refusal names its field); `power` (bucket keys; highest covering level across
  buckets, inclusive edge, cliff reach, owner and network separation; empty workspace).
- Client: `unpowered_refusals_say_so`; `Unpowered` added to the build-rejection sentence list and the preview /
  arrival agreement table.

### Tests changed because a power user now needs power (no world moved)

Each of these placed a shipped power user (the Photon Cannon analogue, the only detector structure that hits air,
or picked by data) with no Pylon, to test another rule. Each change keeps the row and geometry the test used:

- A Pylon analogue now powers the named cannon: `blinding_cloud_tests::a_structure_loses_every_weapon_range_and_its_detection`
  and `spells_and_abilities_tests::test_cloak_invisibility_and_detector_reveal`.
- The test's scratch copy of the structure carries no `power_user` (power is `power_tests`' subject):
  `attack_reveal_tests`, `attack_snapshot_tests`, `launch_and_spell_visibility_tests`, `detection_circle_tests`
  (the detector copies), `missile_mover_tests::shipped_duel` (so the recorded flight digests stand unchanged),
  `structure_radius_tests::scratch_structure`.
- The test lifts power with the other rules it lifts: `player_view_tests::can_raise_matches_admission_for_every_catalog_pair`
  and `creep_placement_tests::creeped_world` (next to prerequisites and required flags), and
  `player_view_tests::revealed_lists_an_attack_revealed_detected_attacker` (its detector).
- The Pylon's fast field and the Nexus's field are each authored on one RON line, so
  `catalog::validation::structure_radius_tests` (which drops every line starting `radius:` to edit a row's own
  radius) still sees one radius line per row.

The whole `sim_core`, `sim_types`, `sim_map` and `sim_fixtures` suites pass, the golden replays included (native
debug; release and `wasm32-wasip1` are the package gate's).


## As built: WP6 (branch `morphs-wp6`, 2026-12-05)

The Warp Gate and warp-in (D-11, D-13 and Amendment 1), with WP5's two deferred items (AB5-3, AB5-4).
No code names a unit (C5); the Enclave is not playable in the client (Q-C), so no media was made or requested.

### What was built

- **`sim_types::warp`**: `WarpTrainSpec { network, ticks, fast_level, fast_rate, vital_start, products }` and
  `WarpProduct { unit, charge_ticks }` on `ArchetypeCapabilities::warp_train`; `UnitOrder::WarpIn { product,
  point }`. `MorphSpec` gains `requires_upgrades` (5.0.14's button `Requirements UseWarpGate`) and `autocast`.
- **Catalog** (`catalog/warp.rs`): a structure row authors `warp_train` with its network by name and its
  products by slug, resolved at load; refused, naming the field: a duration or charge time not finite and
  positive, a fast rate below 1, a fast level below 1, a start fraction outside (0, 1], no product, an unknown
  or repeated product; on the complete catalog, a warp ability on a unit, on a network nobody provides, or a
  product that is a structure or provides supply (a warping unit is not completed). A morph's
  `requires_upgrades` must resolve in the upgrade catalog; `autocast` only on a structure's forward morph.
- **Data** (`structures.ron`, cited per row):
  - the Gateway analogue (`warp_gate_dome`) morphs into the new row `phase_gate_dome` (structure 147, the Warp
    Gate analogue): 178.571 ticks (179 updates), a queue job, requires `warp_gate_tech`, `autocast`; and gains
    `FastEnablerGatewayMorphingPowerSource` (6.5, level 2, `NotLower`, only while morphing): **AB5-3 done**;
  - `phase_gate_dome`: `morph_only`, the Gateway's totals (150; the morph is free) and stats (500/500, armour 1,
    sight 9, the same footprint), a power user, the declared reverse `MorphBackToGateway` (179 updates),
    `FastEnablerPowerSource` (6.5, level 2, `NotLower`), and `warp_train`: network `power`, 285.714 ticks, ×3.2
    from level 2, vitals from 0.1, the Gateway's four products with charges Zealot 500, Stalker 571.429, Sentry
    571.429, Adept 500. The High and Dark Templar analogues are trained by nothing in the catalog, so the Warp
    Gate does not list them: **B-297** registered.
- **Warp-in** (`production/warp.rs`): admission picks the lowest-id selected gate that warps the product and is
  free (powered, not morphing, charge ready); then the product's structures, the point (level ≥ 1 on the
  gate's network, seen by the owner, free for the unit's body through `SimWorld::point_takes_unit`, ramps
  allowed), minerals, gas and supply (refused, never waiting). It pays, spends the charge, and spawns the unit
  at the point, not completed, immobile and unpushable, at a tenth of its life and shields, with
  `Entity::warp: Some(WarpProgress { gate, gate_type, progress, total, paid_minerals, paid_gas })`.
- **Countdown** (in `advance_morphs`' walk, `EntityId` order, after the queues): every gate charge falls by
  one tick; a warping unit reads its owner's level at its centre: 0 loses the warp (after the walk: full refund,
  the unit's life and shields to zero for this tick's reap, its supply released there, the gate's charge
  ready), 1 adds 1, the fast level 3.2. Life and shields rise as the start fraction plus the rest in proportion
  to progress (the differences telescope, so an undamaged unit completes at its maxima; damage stays taken). At
  the total the unit is completed and mobile.
- **Autocast** (upkeep walk, then `start_auto_morphs`): a living, completed, powered structure with an empty
  queue, not stunned or in a mode, its switch not off, whose archetype has an `autocast` morph whose upgrades
  its owner has researched, is admitted exactly as `UnitOrder::Morph` for it alone; a refusal waits for a later
  tick. This gives `warp_gate_tech` its effect (B-68's Warp Gate part).
- **Morph admission** (**AB5-4 done**): `MorphAdmissionError::{MissingUpgrade, Unpowered, Recharging}`; a gate
  whose charge recharges cannot morph back (5.0.14 `MorphBackToGateway` `Cost Cooldown Link WarpGateTrain`).
  A finished declared reverse sets `Entity::auto_morph_disabled` (5.0.14 `UpgradeToWarpGateAutoCastDisabler`
  on `MorphBackToGateway`'s finish). `rebind_archetype` readies the warp charge and keeps the switch.
- **Commands**: a warping unit is dropped from every command like a housed unit
  (`GameCommandError::WarpingRecipient` when none is left); `GameCommandError::WarpIn` wraps
  `WarpInAdmissionError`.
- **Client**: feed sentences for every new refusal and the command filter's `WarpIn` arm only (targeting is
  WP8).
- **Scratch**: the production phase's self-driven lists (`raising`, `automatic` and the new `auto_morphs`,
  `lost_warps`) moved into one boxed `SelfDriven`, so `SimWorld` shrinks (the inline lists pushed it past the
  stack-array bound of `hull_turning_tests`).
- Gate: rule "warp-in" in `crates/gate/suites.ron`; "morph model" and "power" also select `warp_in_tests`.

### Decisions (as built)

- **AB6-1 The upgrade requirement belongs to the morph**, `MorphSpec::requires_upgrades`, and `autocast` is a
  switch, instead of D-11's `AutoMorphSpec { requires_upgrade }`: 5.0.14 puts `UseWarpGate` on the morph's
  button, so a manual morph needs it too (refused `MissingUpgrade`).
- **AB6-2 Timing.** A warp counts from the admitting tick: 286 updates slow (285.714), **90** fast (285.714 ÷ 3.2
  = 89.29; the plan's "89" is the rounded value), the rate read each update from that update's power phase. A
  charge of c ticks lets the gate warp again on update ⌈c⌉ counting the admitting one (Zealot 500, Stalker 572).
  An automatic morph starts in the upkeep of the tick after the research completes and finishes 179 updates
  later; a manual one counts from its command's tick as WP1's do.
- **AB6-3 Vision** is the owner's vision of the previous tick (the vision phase runs after commands): a Pylon
  placed between two ticks powers at once (power runs first) but its point is refused `NotVisible` for that tick.
- **AB6-4 Charges count while the gate is unpowered** (the cooldown is not an ability `PowerUserQueue`
  disables); an unpowered gate refuses warp-in (`Unpowered`).
- **AB6-5 The Warp Gate authors no rally**: warped units appear at their point and take no rally order
  (5.0.14's Warp Gate has a rally button; whether warped units follow it is not settled here: **verify**, WP8).
  Settled by WP8 (AB8-1): the Warp Gate has no rally ability, so warped units take none.
- **AB6-6 The autocast switch is never turned back on**: 5.0.14's autocast toggle command is out of scope; a
  manual morph still works. *Superseded by plan [`2026-12-07-autocast-toggle`](2026-12-07-autocast-toggle.md)
  (B-94): `auto_morph_disabled` became the per-unit `Entity::autocast` mask, a finished morph back clears the morph's
  bit, and `UnitOrder::SetAutocast` turns it on again (its P-6).*
- **AB6-7 An enemy may attack a warping unit**; it is not completed, so it neither attacks, acquires, casts,
  dashes nor boards (the existing `is_completed` gates). One killed by damage refunds nothing and leaves the
  gate recharging.

### Checksum schema 77

`Entity::warp` (an option tag, then gate, gate type, exact progress and total, minerals and gas paid),
`Entity::warp_charge` (exact remaining ticks) and `Entity::auto_morph_disabled` (a `bool`), after `morph`;
`UnitOrder` tag 27 (`WarpIn`, product and point).

**Latency proof (against `main` `d5a831bc`; `db0403fe`, merged, changes docs only).** Built with the three
fields unhashed and the schema at 76 (commit `18792109`): `golden_replay` and `golden_replay_orders` reproduce
`main`'s lists at every checkpoint on native debug and release and `wasm32-wasip1` debug and release;
`DEFAULT_SANDBOX_CHECKSUM` (`14_940_691_786_893_715_989`) and the 14 pinned checksums of `horizon_pocket_tests`,
`horizon_wp21_tests` and `horizon_wp23_tests`, and `movement_contact_tests`, reproduce on native debug and
release. Then the fields were hashed and both goldens, the sandbox constant (`5_914_798_419_035_761_667`) and
the 14 values (seeds and tick counts identical) re-recorded for the schema bytes only; the new values reproduce
on all four builds. No world moved for any other reason. **Census:** no shipped scenario, loadout, golden,
matchup-matrix row or benchmark row places a Gateway, Warp Gate, Cybernetics Core or Pylon analogue or
researches `warp_gate_tech` (the benchmark's power grid picks a `power`-network source and an armed user, which
the new fast-enabler fields do not match), so no shipped behaviour changed.

### Tests

- `crates/sim_core/tests/warp_in_tests.rs` (15): the shipped Gateway and Warp Gate rows (S10–S12); research
  makes an idle Gateway morph at once (free, 179 updates) and a busy one after its five queued units, and
  without the upgrade the morph is refused `MissingUpgrade`; a morph back is refused `Recharging`, then
  switches the autocast off (a Gateway for 400 more updates), a manual morph still works with a ready charge;
  an unpowered Gateway neither morphs nor autocasts until powered (AB5-4); slow 286 / fast 90; a Nexus
  analogue arriving at progress 50 finishes in 74 more updates; vitals from a tenth, rising with progress, 20
  damage stays taken; three enemies kill a warping unit for no refund, the gate still recharging; a Pylon dying
  kills the warp, refunds 125/50 and the supply, readies the charge; a warping unit refuses a move
  (`WarpingRecipient`); charges per product (500, 572); refusals (no power, a footprint, a unit, not a product,
  not a gate, minerals, supply, recharging, an unpowered gate) leave the checksum unchanged and the lowest-id
  free gate is used; an unseen point is refused with the world equal to one that never asked; a ramp takes a
  warp. **Red first:** with the rules disabled (no field loss, rate 1, no power or vision check, full vitals,
  no charge, no autocast, no unpowered refusal, no autocast switch, warping units ordered) 12 of the 15 fail;
  the reference-value test and the ramp test pass.
- Unit tests: `sim_types::warp` (rate, product lookup) and the `WarpIn` RON round trip; `catalog::warp` (every
  row rule names its field); `catalog::morphs::an_automatic_morph_is_a_structures_forward_morph`;
  `production::warp` (vitals telescope to the maximum, share, charge readiness);
  `entity::rebind_tests::rebind_readies_the_warp_charge_and_keeps_the_autocast_switch`;
  `checksum::encoding` (the warp's, the charge's and tag 27's bytes; an entity hashes all three; schema 77).
- Client: `every_game_command_error_has_a_presentable_message` covers the 16 new refusals.

### Tests restated (rows picked by data; no world moved)

- `catalog_reference_values_tests`: the Warp Gate analogue joins the seven structure tables (vitals, sight,
  attributes, harvesters, radius, engine radius, footprint) and the flag-set count (51 structures).
- `creep_placement_tests::the_rows_follow_the_5_0_14_footprints`: 31 rows refuse creep (the Warp Gate's).
- `power_tests::the_shipped_power_rows_follow_starcraft` and `catalog::power`: 13 power users.
- `morph_tests::rows` and `catalog::morphs::without_morphs` strip morph-switched power fields with the morphs
  (a field switched on by a morph needs one).

## As built: WP7 (branch `morphs-wp7`, 2026-12-05)

Larva, eggs and the Queen's inject (D-8 to D-10, D-14, §11, Amendment 1 D-9), on `main` `3c361f48` (schema 77).
Owner defaults followed: Q0178 (a) (one Zergling analogue per egg at 50 minerals and 1 supply; the Baneling analogue
stays trained whole at its nest; the pair part of B-86 open), Q0176 (a), Q0177 (a). No code names a unit (C5). The
Swarm is not playable in the client (Q-C), so no media was made, requested or faked (Q0174 (b)). Creep had landed
(R-4), so WP7 uses its `CreepField::has_creep_near` (§11) directly.

### What was built

- **`sim_types::larva`**: `LarvaSpec` (the spawner's rule: larva type, natural cap, period, limit, release time,
  spawn points, slop) on `ArchetypeCapabilities::larva`, and `LarvaBodySpec` (the larva's own rule: wander leash,
  range and delay, `requires_creep`, creep radius bonus) on `ArchetypeCapabilities::larva_body`.
  `MorphSpec::hatch_range`; the effect node `QueueLarvaInject { count, delay_ticks, stack_gap_ticks }`; the target
  filter `spawns_larva` (a completed archetype with the larva capability, 5.0.14 `IsHatcheryLairOrHive` without
  `UnderConstruction`).
- **Catalog** (`catalog/larva.rs`): a structure row's `larva` with the larva's slug, centre, offsets (in the game's
  whole units), range and slop; each offset is scaled so the ring's Chebyshev radius is the range (multiplied before
  the division, so whole ratios are exact) and added to the centre. Refused, naming the field: a cap of 0 or above
  the limit, a period, release, range or slop not finite and positive, no or a zero offset, an unknown larva; on the
  complete catalog a spawner that is no structure, a larva that is a structure or has no body, a body on a structure
  or with a non-positive leash, range or delay or a negative bonus. Morph validation: a `hatch_range` is positive,
  only on a unit morph through a cocoon. Flatten refuses an inject with no larva, no positive delay or a negative gap
  (`CatalogError::InvalidLarvaInject`).
- **Data** (cited per row): the larva (`grove_larva`, unit 52: 25 life, armour 10, speed 0.0315, radius 0.125,
  sight 5, priority 10, collision class `larva`) and the egg (`grove_larva_egg`, unit 53: 200 life, armour 10,
  immobile, radius 0.125, the larva's class, as `LarvaTrain`'s `DisableCollision` lets nothing touch it); the
  larva's body (leash 1, range 0.6, delay 35.714, creep required, bonus 0.365); `larva` on the Hatchery, Lair and
  Hive analogues (cap 3, 267.857 ticks, limit 19, 4.464 ticks, centre (0, -3), the 24 offsets, range 1, slop 1);
  the larva's ten morphs through the egg, each `refund_percent: 100`, `cancel_kills`, `hatch_range: 4.0`
  (`LarvaTrain` `Range 4`) with its `LarvaTrain` time and button requirement: Drone 17, Overlord 25, Zergling 24
  (Spawning Pool), Roach 27 (Roach Warren), Hydralisk 33 (Hydralisk Den), Mutalisk 33 and Corruptor 40 (Spire),
  Infestor 50 (Infestation Pit), Ultralisk 55 (Ultralisk Cavern), Viper 40 (Hive). The town halls queue only the
  Queen analogue; the Spawning Pool, Roach Warren, Hydralisk Den, Spire, Greater Spire, Infestation Pit and Ultralisk
  Cavern analogues train nothing and lose their rally (5.0.14 gives them none). The Queen analogue gains "Inject
  Larva" (25 energy, range 0.1, backswing 41, filter own completed spawner) running `inject_larva` (3 larva, 714.286
  ticks, stack gap 1.116).
- **State** (`crate::larva`): `Entity::larva: Option<LarvaState>` on every spawner (natural accumulator, queued
  injects, waiting larva, release accumulator, standing larva in spawn order), kept by `rebind_archetype` between two
  spawners (V6) and dropped into a row without the capability; `Entity::larva_of: Option<LarvaLink>` (spawner,
  anchor, wander accumulator) on every larva and the egg it becomes. Both hashed (schema 78).
- **Larva phase** (`SimWorld::update_larva`, after creep, before unit tasks; §5): each completed spawner, in id
  order, prunes its list, runs the natural accumulator while fewer than the cap stand (standing still at the cap),
  counts its front inject down (the excess carried into the next, which starts after the gap), and releases one
  waiting larva per release period while fewer than the limit stand (one that would pass it is lost). Then each
  larva body (`larva/wander.rs`, its own module; no steering change): off creep (no creep within radius + bonus) it
  dies; its wander accumulator draws, when idle, a point (a direction uniform over the binary angle, a distance
  uniform in 0..=range, two draws from the world's generator) pulled onto the leash's circle when beyond it, skipped
  when it has no creep, and walks there under an ordinary `Move` admitted by movement admission.
  `SimWorld::spawn_larva` is the setup spawn (tests, the benchmark, a future Swarm start); `larva_phase_stats` the
  derived counts.
- **Eggs** (`production/larva.rs`): `UnitOrder::Produce` to a selection holding a spawner whose larva hatch into the
  product consumes the lowest-id standing larva of the first completed living such spawner, admitted exactly as
  `UnitOrder::Morph` to that larva (which a player may also send directly); refusals `ProductionAdmissionError::
  NoLarva` and `Larva(MorphAdmissionError)`. The receipt's producer is the egg, its job the egg's morph. At the end of
  the egg's morph (`advance_morphs` notes it, `hatch_eggs` runs after the walk) the egg leaves the world without a
  death, the product is created at the first free place within the hatch range (the production spawn transaction;
  the egg's captured supply and increment move into it, its provider contribution leaves) and takes the spawner's
  rally when the spawner stands; with no free place the egg waits for the next update. Cancel is WP1's: 100 %
  refund, supply returned, the egg dies.
- **Client**: feed sentences for the two refusals; the effect catalog's node match. Card entries for larva are WP8.
- **Benchmark**: the `swarm_macro` row of §8 (`larva_spawners: 4, larva_eggs: 30`, no armies, 500 warm ticks; the
  spawner, Queen, supply unit and egg product found by property); it prints the mean larva bodies per measured tick.
- **Gate**: rule "larva" in `crates/gate/suites.ron`.

### Decisions (as built)

- **AB7-1 Products are the larva's morphs, not a `LarvaSpec::trains` list.** 5.0.14's `LarvaTrain` is the larva's
  ability with `MorphUnit Egg`; authoring the products once as the larva's morphs (with `hatch_range`) gives the
  egg WP1's admission, countdown, supply ledger and Amendment 1's cancel (`refund_percent` 100, `cancel_kills`) with
  no second machinery, and a larva takes `Morph` directly as D-9 asks. D-8's `count` is not authored: under Q0178
  (a) every egg makes one unit; Q0178 (b) or (c) would add it with the supply rule they choose. Superseded by plan
  [`2026-12-05-half-unit-supply`](2026-12-05-half-unit-supply.md) D-5 (Q0178 (b)): `MorphSpec::count` is authored, 2 on
  the Zergling egg.
- **AB7-2 Requirements are the morph's** (5.0.14 puts them on `LarvaTrain`'s buttons), as WP2 and WP4 did for
  morph targets; the unit rows' own `requires_structures` stay empty. The Greater Spire meets the Spire's through
  WP4's tech aliases.
- **AB7-3 Hatching creates a new unit** (D-4: new id, the egg removed without a death event) at the first free
  place within 4 of the egg, not through the structure's exit search: 5.0.14 creates the product at the egg
  (`KillOnFinish`), and an orphan egg has no structure to exit from. The exit search stays the queue's.
- **AB7-4 The spawner's and the larva's rules sit where 5.0.14 puts them**: `SpawnLarva` on the town halls,
  `LarvaWander` and `DeathOffCreep` on the larva (D-8's `requires_creep` is `LarvaBodySpec::requires_creep`), so an
  orphan larva keeps its rules (Amendment 1 D-8).
- **AB7-5 Creep is on** (§11, R-4): creep landed before WP7, so the shipped larva require it; a completed town hall
  applies its creep mask at once and larva spawn inside it. The mover itself is not confined to creep (B-282, partly
  fixed; the wander keeps to creep since As built: B-282 fix).
- **AB7-6 Spawn points.** The 24 `Offset`s at Chebyshev distance 3 are scaled to `Range 1` around `Center 0,-3`
  (taken literally, offsets of ±3 would place larva at the structure's centre); the `n`-th standing larva takes point
  `n` modulo 24, then the first free place within `Slop 1` (the shared placement search; larva block only larva).
- **AB7-7 Inject stacking** follows `voidmulti`'s `QueenSpawnLarvaHiddenStack`: a queued inject starts 1.116 ticks
  (`SpawnLarvaDelay` 0.0625 Normal s) after the one before it expires, the plan's "back to back". A release that
  would pass 19 is lost at once (5.0.14 lets the `QueenSpawnLarva` stack lapse after 1.5 s).
- **AB7-8 Timing.** The natural spawn counts from the spawner's completion: larva on updates 268, 536 and 804. An
  inject queued by a cast expires on its 715th update and releases on the 4th, 8th and 13th updates after. A larva
  product hatches on update ⌈ticks⌉ counting the admitting one (Overlord analogue 446.429: 446 updates after the
  admitting tick).
- **AB7-9 Slugs `grove_larva` and `grove_larva_egg`**, so no catalog slug equals a Rust identifier (`larva` names
  the module, the capability and the fields; C5).
- **AB7-10 Not done:** larva cannot be refused player orders (B-298, since fixed: As built: B-298 fix); the client's brink bound for a 0.125 body
  (B-299); larva's conjoined selection and
  `LarvaPauseWander` (out of scope, §10); the High and Dark Templar analogues remain untrained (B-297).

### Checksum schema 78

`Entity::larva` (an option tag, then the natural accumulator, the injects as a count and each inject's larva and
exact remainder, the waiting larva `u16`, the release accumulator, the standing larva as a count and their ids) and
`Entity::larva_of` (an option tag, then spawner, anchor and wander accumulator), after `auto_morph_disabled`.

**Latency proof (against `main` `3c361f48`).** Built with both fields unhashed and the schema at 77 (commit
`df7b9fc9`): `golden_replay` and `golden_replay_orders` reproduce `main`'s lists at every checkpoint on native debug
and release and `wasm32-wasip1` debug and release; `DEFAULT_SANDBOX_CHECKSUM` (`5_914_798_419_035_761_667`) and the 14
pinned checksums of `horizon_pocket_tests`, `horizon_wp21_tests` and `horizon_wp23_tests`, and `movement_contact_tests`,
reproduce on native debug and release. Then the fields were hashed (`a349ef14`) and both goldens, the sandbox constant
(`8_535_968_635_344_829_272`) and the 14 values (seeds and tick counts identical) re-recorded for the schema bytes
only; the new values reproduce on all four builds. **After merging `main` `6081c7e1`** (Horizon Amendment 16, which
re-recorded `golden_replay` and one Horizon pin at schema 77) the proof was made again: with both fields unhashed and
the schema at 77, the merged tree reproduces `6081c7e1`'s goldens, sandbox constant and 14 pins on all four builds
(native debug and release, `wasm32-wasip1` debug and release, the pins native); then both goldens and the 14 pins were
re-recorded for the schema bytes only and reproduce on all four builds. **Census:** no shipped scenario, loadout, golden or matchup row
places a town hall of the Swarm or a Queen analogue; the benchmark's `creep` row places six town halls, which now
spawn larva (see Throughput). Adding the collision class `larva` renumbers `tall_walker` (classes are sorted by
name); class tables are indexed, never iterated in order, and every pinned world reproduced.

### Tests

- `crates/sim_core/tests/larva_tests.rs` (14): the shipped spawner, larva and egg rows; the ten products and the
  inject (S6–S8); three larva on updates 268, 536, 804 and the timer standing at the cap, then running on from where
  it stood (the 268th update after an egg); an inject's three larva 719, 723 and 728 updates after it was queued;
  stacked injects expiring 715 and 1430 updates after the first was queued; the limit of 19 (setup stops there; one
  release of three spawns and two are lost); only an own completed spawner takes an inject (a Spawning Pool
  analogue and an enemy's Hatchery analogue: no energy spent, no inject queued); an egg takes the lowest-id larva
  and charges 50 and 1 supply at once, is refused `Larva(Supply)` with nothing charged or consumed, a larva takes
  `Morph` directly (refused without the pool, admitted with it), and an empty spawner refuses `NoLarva`; an egg
  hatches on time on the rally, the egg gone, the Overlord analogue's 8 supply arriving; a cancel refunds 75/25 and
  2 supply, the egg dies and no larva returns; six larva wander within the leash (plus a fellow larva's nudge, at
  most its radius) for 1000 updates, more than 60 walks, identically in two worlds; a unit on a larva's spot is not
  pushed; a larva carried off creep dies, and after its spawner dies the other keeps its leash; a Hatchery analogue
  morphing into a Lair analogue spawns its three larva meanwhile and keeps them.
- `determinism_lockstep_tests::a_larva_world_runs_in_lockstep_under_two_command_orders`: two worlds per order (eggs
  then injects, injects then eggs) agree on every tick's checksum and every larva state for 1200 ticks, and the two
  orders end equal (the commands commute).
- **Red first:** with the rules disabled (no larva phase, no larva path for `Produce`, no hatch, the
  `spawns_larva` filter passing everything) 11 of the 14 fail; the two reference-value tests and the contact test
  (which reads the authored collision class) pass. The first run against the built code also failed three tests on
  my own wrong expectations (release updates 720/724/729 for 719/723/728, a leash bound without the nudge, exact
  equality of authored decimals), corrected from the arithmetic in AB7-8.
- Unit tests: `sim_types::larva` (spawn point cycling; body RON defaults and unknown fields); `catalog::larva`
  (resolution and exact scaling; every row rule names its field); `larva` (natural timer carry and stand; injects
  back to back, releases per period); `larva::wander` (the leash pull); `entity::rebind_tests` (larva state kept,
  dropped, recreated; the link kept by the egg); `checksum::encoding` (the state's and link's bytes; an entity
  hashes both; schema 78); client `larva_refusals_say_so`.

### Tests restated (rows picked by data; no world moved)

- `catalog_reference_values_tests`: the larva and egg join the unit attribute, vitals, sight, radius, terrain
  radius and acceleration tables; `weapon_catalog_rules_tests::b8_…`: both have priority 10.
- `solver_pipeline_tests`: its smallest mobile ground body is now chosen among non-larva (the larva, radius 0.125,
  touches only larva).
- `rally_tests`: the Hatchery analogue's worker and army unit are its larva's products (larva given by the setup
  spawn, requirements read from the morph); `the_exit_faces_the_products_slot` became
  `larva_products_hatch_at_their_eggs_and_take_their_slots` (AB7-3: larva products hatch at the egg).
- `runtime_catalog_tests::rally_slots_are_read_at_run_time`: the non-worker is the larva product without a
  requirement.
- `launch_and_spell_visibility_tests`: the node walk covers `QueueLarvaInject`.
- `asset_baker/prompt_tests::actions_every_unit_prompt_matches_the_golden_list`: the larva's and the egg's three
  composed prompt lines (fallbacks from name and lore) were added to `unit_prompts_golden.txt`; no other line moved.
  Prompt texts only, never sent; no media was requested.
- `client/diagonal_cliff_tests` (T-K′): its ground radii leave out the larva and the egg (radius 0.125), whose
  brink drop near cliff edges exceeds the bound: **B-299** registered (no client match shows them, Q-C).
- `sim_map/diagonal_walkability_tests` and `convex_bevel_tests` (T-W2, T-BW2, "one record per radius"): the larva's
  terrain radius 0.125 is a new catalog ground radius, so each reachability corpus gained one record. Each was made
  on its corpus' own recording base with the current `units.ron`: the diagonal corpora at `c6a9aed7^` (pre-clip) with
  `c6a9aed7`'s test code, the bevel corpora at `499ab83f` (WP4a, pre-bevel-clip). At both bases the seven existing
  records reproduce byte for byte, and the new 0.125 record equals the one inserted (which is also today's
  behaviour on these maps); the existing records are kept unchanged.
- `client::battle_hud::card::tests::spawn_creep_tumor_shows_on_the_queen_and_on_a_burrowed_unspent_tumor`: the Queen
  analogue now has a second cast (the inject, a unit cast), so the test checks its one point cast among its casts.

### Throughput

`cargo bench -p sim_core --bench throughput` (release, medians of three), two runs of this tree alternated with two
of `main` `3c361f48`, each run under the gate lock on the shared server at load average 15 to 25 (noisy: `main`'s own
two runs differ by up to 2.9x on the 64x64/100 row). Ticks per second, WP7 runs then `main` runs:

| Scenario | WP7 | `main` |
|---|---:|---:|
| 64x64, 0 | 3046, 2784 | 2442, 3037 |
| 64x64, 100 | 662, 558 | 224, 647 |
| 64x64, 400 | 67, 65 | 65, 36 |
| 128x128, 400 | 156, 162 | 158, 152 |
| 256x256, 0 | 187, 190 | 183, 189 |
| showcase_canyon, 400 | 51, 48 | 49, 52 |
| 67 casters | 95, 89 | 82, 96 |
| 12 hangar units | 309, 319 | 273, 296 |
| 12 spawner units | 319, 322 | 337, 319 |
| 12 razed structures | 347, 359 | 323, 311 |
| 160 squad units | 283, 279 | 268, 235 |
| 6 creep sources | 65, 64 | 62, 63 |
| 20 power fields, 30 users | 177, 184 | 165, 187 |
| **swarm_macro**: 4 spawners, 30 eggs | **1202, 1241** | – |

No row moved beyond the noise; the slowest scenario runs at about twice real time on this loaded host. The new
`swarm_macro` row steps 48.7 larva bodies per measured tick at about 1200 ticks per second, far above the floor of
25; it is its own baseline. Two rows now hold larva: the `creep` row's six town halls spawn three each from tick 268,
and the `razed` row's structures (Swarm town halls, found by property) spawn larva before they die, which moves its
printed mean of spawned units alive from 0.9 to 1.0 (larva are not counted, but they take part in the fight around
the structures). Neither is a golden or a measured outcome.

## As built: WP8 (branch `morphs-wp8`, 2026-12-05)

The client for power, warp-in and larva, on `main` `228572b4` (schema 78). Q-C was never filed; its default (a) is
followed: no Swarm or Enclave start is playable, so no client match presents these rows, and every client test is
headless (the rows ship no media, and the tick driver stops a live world that publishes an identity without media, so
the skirmish harness cannot hold them). No media was made, requested or faked, and no warp-in shimmer was built (§7:
only if Q-C makes the Enclave playable). No code names a unit (C5). Nothing hashed changed: no schema step, no world
moved.

### What was built

- **View** (`sim_types::player_view`, written by `sim_core::player_view`; derived output, unhashed, each list skipped
  when empty so older records keep their bytes):
  - `power_fields: Vec<PowerFieldView { source, network, level, centre, radius }>`: the viewer's active fields of the
    latest power phase, sorted by source, network and level (`SimWorld::record_power_fields`; the power workspace's
    placed fields now also carry their source, network and radius). Centre and radius are presentation floats
    (C7 allowance of `player_view.rs` 2 → 4).
  - `warp_gates: Vec<WarpGateView { entity, charge_ticks, unpowered }>`: completed gates with a warp ability, the
    charge in whole ticks rounded up (0 = ready).
  - `larva_spawners: Vec<LarvaSpawnerView { entity, larva, natural_cap, injects, inject_larva,
    inject_remaining_ticks, releasing }>`: standing larva (`standing_count`), the running inject's larva and whole
    ticks, injects queued and larva waiting for release.
  - `unit_morphs: Vec<UnitMorphView { entity, target, remaining_ticks, total_ticks, count, hatches }>`: every own unit
    in a unit morph (a cocoon, or an egg: `hatches` when the morph has a hatch range; `count` from the spec, so a
    Zergling analogue's egg says 2). This closes AB3-1.
  - `CommandSubject::Warp(unit)` (declared last): one option per product of a completed gate's warp ability, at the
    unit's own price, locked by its `requires_structures` (what warp-in admission checks). A spawner also offers its
    larva archetype's morphs (`Morph(product)`, priced at the egg, with `count`) whether or not a larva stands; equal
    subjects of a standing larva merge as before.
- **Card** (`battle_hud::card`, from `ArchetypeCommands::{hatching, larva_products, warps}`):
  - A spawner shows one `CardLabel::Hatch { product, count }` entry per larva product, captioned with the product's
    name and "×2" for a pair, priced at the egg; `CardAction::Hatch` sends `UnitOrder::Produce` to the selected
    spawner with the most larva left after the products still on their way (`hatch_recipient`, lowest ID on a tie;
    UI policy, as the shortest queue is for training). Locked `NoMedia`, then by the missing structure, then
    `CardLock::NoLarva` ("No larva") while no selected spawner has a larva. A spawner that morphs (Hatchery into
    Lair) keeps these entries (V6).
  - A selected larva shows the same products as its own morphs (`Morph { into }`), named as products.
  - A gate shows one `CardLabel::WarpIn(unit)` entry per product, "Warp in <unit>", priced at the unit, arming
    `CommandMode::WarpIn(unit)`; locked by media, then the missing structure, then `CardLock::Unpowered` when every
    selected gate that warps it is unpowered, otherwise `CardLock::Recharging` while none is free (charged, powered,
    not morphing).
  - An egg or a cocoon shows `CancelMorph` (the card's `morphing` now reads `unit_morphs` too) and nothing else of its
    own.
- **Focus** (`battle_hud::model`, drawn in the selection column): `FocusedUnit::morph` now also holds a unit's morph
  (`MorphFocus { target, progress, count, hatches }`), its line "Morphing into <target>" for a cocoon and "Hatching
  <product>" or "Hatching 2 × <product>" for an egg, with the progress bar; `FocusedUnit::larva` and the cached
  `HudModel::larva_line`, "Larva 2 · inject +3 in 13 s (+1 queued) · releasing 2" (match seconds rounded up),
  rewritten only when a number changes; `HudGeometry::larva_line`.
- **Warp-in targeting** (`battle_input::command_mode`): `CommandMode::WarpIn(unit)`: a left click on the ground
  submits `UnitOrder::WarpIn { product, point }` to the selection (the command filter sends it to every selected gate
  that warps the unit, the simulation uses one); Shift keeps the mode for the next unit, as for every targeting mode;
  the mode lives while a selected gate warps the unit; refusals reach the feed through WP6's sentences.
- **Power-field rings** (`battle_hud::power_rings`, a UI decal): while `Place` of a structure with a `power_user` is
  armed, every field of the viewer on its network at the place level or above, and while `WarpIn` is armed, every
  field on the network of the first selected gate that warps the unit, is outlined by a band 0.18 wide inside its
  edge, meshed onto the ground under it (the map's presentation altitude, as the placement ghost stands on it); a
  fast field (level 2 and up) is drawn brighter. One ring per source, at its highest level. Ring entities are pooled
  and a ring is meshed only when the shown set changes.

### Decisions (as built)

- **AB8-1 Warped units take no rally (AB6-5 settled).** 5.0.14's `WarpGate` unit lists only `BuildInProgress`,
  `WarpGateTrain` and `MorphBackToGateway` in its `AbilArray` (`liberty` UnitData:4498–4500; no layer adds one),
  while the Gateway lists `Rally` (`liberty` UnitData:4425); the Warp Gate's card layout keeps a
  `Rally,Rally1` button (:4507) for an ability it does not have, so it is never shown, and `CAbilWarpTrain` has no
  rally field (`core` AbilData:1221–1331). So the Warp Gate has no rally and a warped unit stays at its point, as WP6
  built; `phase_gate_dome` authors no rally and its card shows no rally entry.
- **AB8-2 The minimap takes no warp-in** (5.0.14 `CAbilWarpTrain` buttons `AllowMinimap 0`, `core`
  AbilData:1231–1245): a left press there does nothing and the mode stays armed.
- **AB8-3 The spawner carries the products** (B-281's stand-in for larva's conjoined selection), so the view offers
  them on the spawner even with no larva, and the card locks them `NoLarva` rather than hiding them (a lock is shown,
  D-8 of the HUD plan). Which spawner gives the larva is UI policy, as the training queue's is.
- **AB8-4 Rings do not judge cliffs.** A ring is the field's full circle; the field does not reach higher ground
  (`NotHigher`), which the placement ghost's verdict and warp-in admission judge. A ring per source at its highest
  level keeps a Pylon's plain and fast fields (same centre and radius) one ring.
- **AB8-5 No warp-in point preview.** The cursor shows no legal/refused verdict for a warp-in point: a preview would
  need a knowledge-scoped point query (occupancy must not reveal a hidden unit), which the simulation does not have;
  the rings show where power is and the feed says why a click is refused. Can be brought back with such a query.
- **AB8-6 Labels.** An egg's or cocoon's cancel is the same "Cancel morph" entry as a structure's.

### Tests

- `crates/sim_core/tests/morph_view_tests.rs` (4): the viewer's fields only (a Pylon analogue's level-1 field of
  radius 6.5 at its centre, a Pylon beside a Nexus analogue at levels 1 and 2 and the Nexus's enabler of radius 7 on
  another network, sorted by source, no enemy field, a dead Pylon's field gone); a Warp Gate analogue listed ready and
  powered, its four warp-in options at the unit's price locked by the required structure, its charge after a warp-in
  at most the product's whole charge and one less after the next update, unpowered after its Pylon dies; a Hatchery
  analogue listed with 0 larva of cap 3 offering every larva product with its count, then 2 larva, then a Queen
  analogue's inject listed with 3 larva and 700 to 715 ticks, one less after the next update; a Drone analogue's egg
  (count 1) and a Zergling analogue's pair egg (count 2) hatching, counting down and gone at the end, and a Ravager
  cocoon (not hatching) whose total is the morph's whole ticks.
- `sim_core::power::fields_of_an_owner_are_exactly_that_owners`; `sim_types::player_view`: the new lists round-trip
  and an empty one is skipped, `WarpGateView::is_ready`.
- Client unit tests: `battle_hud::card` (a spawner's products priced at the egg, captioned with the pair, locked by
  structure then `NoLarva`, unlocked by a larva; a selected larva morphs into them; the recipient with the most larva
  left; an egg's and a cocoon's cancel; a gate's warp-ins captioned, priced, locked by structure, `Recharging` after a
  warp-in and `Unpowered` without power); `battle_hud::catalog` (hatching, larva products and warps listed by
  capability); `battle_hud::model` (the larva line, the cocoon and egg morph lines, seconds and progress);
  `battle_input::command_mode` (the warp-in order at the ground point, the mode kept by a gate and ended without one,
  no minimap); `battle_hud::power_rings` (which modes ask for rings, one ring per source at its highest level, the
  band on the field's edge and on the ground, and a headless Bevy app: placing a power user rings the viewer's two
  fields and not the enemy's, an unchanged frame meshes nothing, leaving the mode hides them, the pool is reused).

## As built: B-297 fix (branch `b297-templar`, 2026-12-05)

A data-only fix (decision note of the orchestrator, charter §6). The Gateway analogue (`warp_gate_dome`) now trains
the High and Dark Templar analogues (`cerebral_elder`, `shadow_visitor`) after its four, as 5.0.14's `GatewayTrain`
`Train4` and `Train5` (liberty AbilData:2000–2007, Time 55 = the rows' 982 ticks), and the Warp Gate analogue
(`phase_gate_dome`) warps both with a charge of 45 Normal s, authored as `803.571428571` ticks in the nine-decimal
form of the other products (void AbilData:943–966; 804 updates). Their requirements `HaveTemplarArchives` and
`HaveDarkShrine` are each unit row's `requires_structures` (`psionic_archives_dome`, `void_sanctuary_dome`), which
queue admission and warp admission both read, so one entry gates both paths and no code changed. `warp_in_tests.rs`
proves the charges in the shipped row, an 804-update recharge for each, and that each Templar analogue is refused at
the Gateway and the Warp Gate (checksum unchanged) until its own structure stands, the other Templar's structure not
sufficing, and then trains and warps. No golden or pinned number moved. Found meanwhile: the Stalker, Sentry and
Adept analogues lack 5.0.14's `HaveCyberneticsCore` (B-301).

## As built: B-301 fix (branch `b301-wp9`, 2026-12-05)

A data-only fix (decision note of the orchestrator, charter §6). 5.0.14 requires `HaveCyberneticsCore` for the
Stalker, Sentry and Adept at the Gateway (`GatewayTrain` `Train2` liberty AbilData:1996–1999, `Train6` :2008–2011;
`Train7` void AbilData:1806–1809) and at the Warp Gate (`WarpGateTrain` `Train2` liberty AbilData:2958–2961, `Train6`
:2970–2973; `Train7` void AbilData:975–986); no later layer (libertymulti, swarm, voidmulti, balancemulti) touches
these `Requirements`. The three unit rows (`warp_strider`, `prism_weaver`, `astral_vagrant`) now carry
`requires_structures: ["cybernetics_conduit_dome"]`, which queue admission and warp admission both read, as B-297 did
for the Templar analogues. The B-297 comments' `WarpGateTrain` lines were off by one and now read 2962–2965 and
2966–2969. `warp_in_tests.rs` proves each of the three refused with `MissingPrerequisite` and the checksum unchanged
at the Gateway and the Warp Gate without the core, then trained and warped with it; the three tests that warp a
Stalker analogue (`vitals_rise_with_progress_and_damage_stays_taken`,
`losing_the_field_kills_refunds_and_readies_the_charge`, `charges_recharge_per_product`) now place the core first.
**Census:** every shipped start loadout is the Directorate's; scenarios name only loadouts; the goldens hold no
`Produce` or `WarpIn`; the matchup matrix, `sim_fixtures`' traces and the battle benchmarks spawn the three directly;
client tests choose a product by data and use one without a requirement. No golden or pinned number moved.

## As built: WP9 Records (branch `b301-wp9`, 2026-12-05)

- `DESIGN.md` §4: B-63b (larva, WP7 and WP8), B-63c (warp-in, WP6 and WP8) and B-63d (power, WP5 and WP8) **fixed**,
  each pointing to its tests and to the differences kept as their own rows (B-281, B-282, B-298) and to Q0182 (no
  Swarm or Enclave start is playable: owner answer (a) now, (b) once media exists); B-86 was already closed by plan `2026-12-05-half-unit-supply`;
  B-68 narrowed to 11 upgrades (Warp Gate Technology has its effect since WP6); N-1 is B-280, closed by WP2; B-239
  cross-references the unit morphs of WP3; B-301 closed (above). The Production and research row names morphs,
  larva, power and warp-in and their test files, with the Q0182 gap.
- `DESIGN.md` §5: one paragraph for the two new benchmark rows, `enclave_grid` (WP5) and `swarm_macro` (WP7), with
  WP7's native figures (177 and 184, 1202 and 1241 ticks/s). No new measurement: WP8, B-297, B-301 and WP9 change no
  simulation work the benchmark runs.
- Evidence: [`docs/evidence/2026-12-02-morphs-larva-warpin-power.md`](../evidence/2026-12-02-morphs-larva-warpin-power.md)
  (register entries and their tests, measured worlds, throughput).
- Plan README row: `Done`.
- **Left open:** B-281, B-282 (partly fixed) and B-298 (since fixed: As built: B-298 fix), recorded as their own rows; playable Swarm and Enclave
  starts (Q0182) and the warp-in shimmer (§7, only with a playable Enclave); everything of §10.

## As built: B-298 fix (branch `b298-larva-orders`, 2026-12-05)

A single-cause fix (decision note of the orchestrator, charter §6). 5.0.14's larva has one command, `LarvaTrain`
(Liquipedia *Larva (LotV)*: "Larvae cannot be directly controlled"); ours took a move, a stop, a hold and every other
order.

- **Capability, not identity** (charter §3.3): `ArchetypeCapabilities::morph_orders_only: bool` (`sim_types`,
  default `false`), read from a unit row's `capabilities` and authored `true` on the larva row (`units.ron`, cited
  there). No code names the larva.
- **Command admission** (`world/commands.rs`): such a unit is a dropped recipient of every order other than `Morph`
  and `CancelMorph`, exactly as a housed, warping or morphing one is: a mixed selection's other members still take
  the order, and a command left with no recipient is refused with the new
  `GameCommandError::MorphOrdersOnlyRecipient(EntityId)` (checked after the housed, warping and morphing reasons). A
  refused order changes nothing. The egg keeps WP1's rule (a morphing unit takes only `CancelMorph`).
- **Stance** (`UnitArchetype::stance_orders`): the default stance of such a unit has no Stop, Hold Position or A
  command, so the plain-order admission, the scenario's attack-move of combatants and the client's card and A mode
  read the same rule; an authored `default_stance_orders` still wins.
- **Wander untouched**: `larva/wander.rs` admits its walk through `issue_movement_prevalidated` directly, never as a
  `PlayerCommand`, so it never passes command admission; no movement or steering code changed.
- **Client**: `can_execute` refuses such orders at submission (`SubmissionError::Capability`, "Order rejected: a
  selected unit cannot perform this order"; a selection of larva alone `EmptySelection`), so selecting a larva and
  pressing move or stop shows a refusal and sends nothing; the card shows no Stop or Hold for it. The feed sentence of
  the simulation's refusal is "a selected unit takes no order but its morphs".
- **Checksum**: catalog data is not hashed; no schema bump, no golden or pinned value moved (no shipped scenario,
  golden or matchup places a larva).
- **Tests**: `larva_tests.rs` `a_larva_refuses_every_order_but_its_morphs` (14 non-morph orders, immediate and
  queued, each refused `MorphOrdersOnlyRecipient` with the checksum equal on every tick to a twin world given no
  command; a mixed move reaches the other unit alone; 400 further ticks of wander within the leash, identical to the
  twin; the morph and the egg's cancel still admitted) and `a_refused_larva_order_and_its_morph_commute` (a move and
  a morph to one larva in one tick, in both orders, give the same checksum on every one of 300 ticks); the existing
  wander, egg and `determinism_lockstep_tests` larva tests pass unchanged. Client: `a_larva_takes_only_its_morphs`
  (submission refusals and sentence, the selection path, the morph sent and run) and `a_morph_orders_only_refusal_says_so`.
- **Tests restated** (rows picked by data; no world moved): `stance_orders_tests::the_default_stance_takes_stop_…`
  and `catalog_reference_values_tests::the_a_command_is_derived_…` add the capability to the derived rule;
  `player_view_tests::can_raise_matches_admission_for_every_catalog_pair` accepts the larva's
  `MorphOrdersOnlyRecipient` for a build (it raises nothing either way); client
  `card::tests::every_unarmed_mobile_unit_has_its_a_slot_first` leaves such a unit out, and the new
  `a_unit_that_takes_only_its_morphs_shows_no_a_slot_stop_or_hold` proves its card.

## As built: B-282 fix (branch `b282-larva-creep`, 2026-12-06)

A single-cause fix (decision note of the orchestrator, charter §6). 5.0.14's larva move only on creep (`Mover Creep`)
and die off it (`DeathOffCreep`, `liberty` UnitData:6931–6973). Ours died off creep and drew wander points only where
creep is, but the straight walk to such a point could cross ground without creep, where the larva died. Larva take no
player move orders (B-298), so the wander is the only mover of a larva.

- **The rule** (`larva/wander.rs`, `walk_stays_on_creep`): with `requires_creep`, a drawn point is taken only when it
  has creep (as before) and every point of the straight segment from where the larva stands to it lies within the
  larva's reach of creep, the death test's radius (collision radius plus `creep_radius_bonus`, 0.49 for the shipped
  larva). The segment is cut into equal steps of at most `step` = min(1/32, reach) world units and each sample is
  tested with `CreepField::has_creep_near` at `reach − step / 2`; every point of the segment lies within `step / 2`
  of a sample, so an accepted walk never passes a point the death test would reject. The price is a margin of
  1/64: a larva standing within the last 1/64 of its reach takes no walk and waits for its next draw (it stays
  alive there). A refused point is skipped exactly as a point without creep was: the larva waits for its next draw.
- **Why walks crossed before**: a walk from a creep cell to a creep cell within the wander range (0.6) never strays
  more than 0.3 from creep, so the crossing needed a larva standing near the edge of its reach, or one beyond its
  leash whose draws are pulled onto the leash's circle, which makes a long walk back towards its anchor (a larva
  carried or nudged there). Either may cross a strip without creep.
- **Determinism**: no extra draw; the generator advances exactly as before (two draws per idle wander period), and
  the test reads only the creep bits and fixed-point arithmetic. A larva world differs from `main` only where a walk
  is now refused.
- **Not changed (residual, B-282 row)**: movement, steering and pathing stay general. A body moved off its segment
  (a fellow larva's push, at most its radius) or carried off creep is not held to it and dies where the death test
  says; a walk around an obstacle follows the path the mover chooses, which for a wander point within 0.6 on open
  creep is the segment.
- **Checksum and goldens**: no hashed field or schema change; no golden, pinned checksum or matchup moved (no shipped
  scenario, golden or matchup places a larva). The `swarm_macro` and `creep` benchmark rows step larva; they are no
  golden.
- **Tests**: `larva_tests::a_larva_never_wanders_across_ground_without_creep`: two Hatchery analogues whose grown creep
  leaves a strip two cells wide on the anchor row (asserted from the creep field), a larva carried onto the far patch
  0.4 from its creep; for 600 ticks no larva dies off creep and every larva stays within its reach of creep, while
  the one at home still wanders. **Red first** on `main` `622213df`: the carried larva walked back across the strip
  and failed the reach assertion at (45.5086, 40.4759). Unit tests in `larva::wander`: walks taken and refused on
  fields with one and two empty columns (a walk with both ends on creep across one empty column is refused at reach
  0.49 and taken at 0.6; a start within the last half step of the reach is refused), and soundness: over a fan of
  1 728 walks on three fields, every taken walk (more than 300) lies within the reach at every 1/1024 of its length.
  Unchanged and green: the wander, leash, egg and B-298 tests of `larva_tests.rs` and
  `determinism_lockstep_tests::a_larva_world_runs_in_lockstep_under_two_command_orders`.
