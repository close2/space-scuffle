# Evidence: permanent cloak, Surveillance Mode and the Thor analogue's payload modes

Plan: [`docs/plans/2026-12-09-permanent-cloak-and-thor-modes.md`](../plans/2026-12-09-permanent-cloak-and-thor-modes.md).
Package A's first half (WP0 and WP1) built on branch `cloak-thor-build` from `main` `3d0121e5` (checksum schema 83),
2026-12-09, on the shared VM. Scratch material lives under `~/scratch/cloak-thor-build/` (`RUN.sh`, `STATE.md`, the
logs, `run/` and `cg/` once `RUN.sh` has run; never committed). The data copy is `~/scratch/combat_wp3_data/`
(SC2GameData 5.0.14.94342); the wiki mirror `~/scratch/sc2-wiki/` is secondary.

## 1. WP0: verify items and records

### 1.1 Verify items (plan §2.3)

None contradicts §2, so S-6 does not apply.

| # | Answer | Reading |
|---|---|---|
| V-1 | **Confirmed.** No layer after `liberty` removes or clears `FlagArray Cloaked` on `DarkTemplar` or `Observer`. | `liberty` UnitData:3370 (`DarkTemplar`) and :3435 (`Observer`) set `Cloaked 1`. The later `CUnit` blocks, read in full: `DarkTemplar` at `libertymulti` :187–194 and `swarm` :1583–1590 (glossary only), `swarmmulti` :141–143 (`Collide Locust`), `voidmulti` :312–319 and `balancemulti` :252–259 (collide, subgroup priority, Shadow Stride and its button); `Observer` at `libertymulti` :368–379 and `swarm` :1753–1764 (glossary, costs, `AbilArray index="2" removed="1"`), `voidmulti` :1125–1138 (the morph, `UseLineOfSight`, speed 2.0156, vision height 15, shields 30) and `balancemulti` :1025–1034. No `FlagArray index="Cloaked"` appears in any layer after `liberty` with value 0. |
| V-2 | **Both kept.** The surveilling stance keeps `stop` (index 0) and `move` (index 1). | `liberty` UnitData:3443–3445 give `Observer` `stop`, `move`, `Warpable`; `libertymulti` :376 and `swarm` :1756 remove index 2 (`Warpable`); `voidmulti` :1126 and `balancemulti` :1026 append `ObserverMorphtoObserverSiege`; `ObserverSiegeMode` (parent `Observer`) writes only `AbilArray index="2"` (`ObserverSiegeMorphtoObserver`, `voidmulti` :1150, `balancemulti` :1046). Indices 0 and 1 are never written after `liberty`, under either reading of the removal (compacting or leaving a hole), so rule 2's stance orders (Stop, Hold Position) stand. |
| V-3 | **Confirmed.** The `liberty` block at UpgradeData:67–99 is `TerranVehicleWeapons`, the default parent of `TerranVehicleWeaponsLevel1`–`3` (:1161, :1172, :1183); its Javelin entries are its indices 1 (`Weapon,JavelinMissileLaunchers,Level`), 3 (`Effect,JavelinMissileLaunchersDamage,Amount` +1, :75) and 13 (`…,AttributeBonus[Light]` +1). | Every later indexed `EffectArray` of the three levels: `libertymulti` :104–127 (7, 8, 9), `swarm` :456–530 (7, 8, 9), `swarmmulti` :270–290 and `void` :394–423 (32), `voidmulti` :301–345 (7, 8, 9, 20, 21, 22, 34–40), `balancemulti` :279–308 (7, 8, 9, 20, 21, 22, 36). None is 1, 3 or 13, and none names a Javelin reference. The `TerranVehicleAndShipWeapons` blocks of `swarmmulti` :3 and `void` :3 are a separate parent (`TerranVehicleAndShipWeaponsLevel1`–`3`), not these upgrades'. T9's +1 and +1 Light per level stand. |
| V-4 | **Kept as shipped.** `SameCliff` (`core` EffectData:67, the `CEffectDamage` default; `DU_WEAP_SPLASH`, `core` :134–136, and `JavelinMissileLaunchersDamage`, `liberty` :2271–2282, do not clear it) applies, and under the shipped splash rule an air unit spans every cliff level (`combat_resolution::level_span`, owner answer Q0099 2(b)). Javelin's area searches `Air` only, so the flag excludes nothing. | Read. |
| V-5 | **Not settled by the data; no new row.** `ThorAPMode` and `ThorNormalMode` carry `Flags Interruptible 1` and a `Cancel` command button (`swarmmulti` AbilData:138–204, lines 145 and 179 for the flag). The data name the flag, not its engine semantics: whether an ordinary order given during the morph ends it is engine behaviour the XML does not state, and the wiki (`Thor.wikitext`) is silent. The data do not say "an order interrupts", so per V-5's rule nothing is built here and B-341 (cancel, with B-97) stands as filed; the question whether a non-cancel order also interrupts is recorded under B-341's research. | Read. |
| V-6 | **Disagreement recorded; the data win.** The wiki gives the Observer sight "11 (17 in Observation Mode)" (`Observer__StarCraft_II_.wikitext`:46); the data give `ObserverSiegeMode` `Sight 13.75` (`voidmulti` UnitData:1144, `balancemulti` :1040). WP4 ships 13.75. | Read. |

### 1.2 Numbers

- **Checksum schema:** `main` is at 83 (`crates/sim_core/src/checksum.rs`). 84 is `kprime-land`'s and 85
  `spells-build`'s, so this plan's schema step (WP2, Package B) takes **86**, renumbered from the plan's provisional 85.
  WP1 (this package) adds no hashed field.
- **Bug rows:** B-338 to B-341 are on `main` in `DESIGN.md` §4 as the plan filed them; no renumbering.
- **Questions:** Q0203 is closed (a): no media for this plan.

### 1.3 Base records

The release matrix, the movement harness (14 families, seeds 1 to 1000) and the callgrind rows of the throughput
benchmark run once, outside an agent session, by `~/scratch/cloak-thor-build/RUN.sh` (one heavy job, under the gate
lock), for the base `3d0121e5` and the WP1 head together. Results go to §2.3.

## 2. WP1: permanent cloak

### 2.1 The census of cloak writes (D-2)

Every `Entity` is built by `Entity::from_archetype`; its only production caller is `SimWorld::prepare_spawn`
(`production/mod.rs`), which every creation path calls: `spawn_unit` and `spawn_structure` (`world.rs`), production
exits (`production/lifecycle.rs`), warp-in (`production/warp.rs`), larva hatches and cocoons
(`production/larva.rs`, `larva.rs`), construction foundations (`production/construction.rs`), hangar launches
(`hangar/launch.rs`), death spawns (`world/death_spawns.rs`), impact spawns (`combat_resolution/impact_spawn.rs`)
and scenario spawns (`world/spawns.rs`). The other `from_archetype` calls are unit tests.

The writes of `Entity::is_cloaked` outside tests, classified:

| Writer | Before | After |
|---|---|---|
| `Entity::from_archetype` (creation, every path above) | `false` | `stance_cloak(archetype, None)` |
| `Entity::apply_mode_transition`, `SwitchMode` entering a mode | the mode's `is_cloaked` | `stance_cloak(arch, Some(mode))` |
| `Entity::leave_mode` (every return to the default stance: a toggle back, a finished leave channel, energy exhaustion, effects, landing) | `false` | `stance_cloak(arch, None)` |
| `Entity::rebind_archetype` (every morph: `production/morph.rs` stages, completion and cancel) | `false` | `stance_cloak(to, None)` |
| `toggle_cloak` (`world/abilities.rs`, a `CloakToggle` ability) | flips | unchanged; load refuses a `CloakToggle` on a permanently cloaked archetype (D-1) |

`SiegeModeToggle` does not write the cloak. The transport code does not write it either: a housed permanently cloaked
passenger keeps `is_cloaked`, and leaves the transport cloaked (`permanent_cloak_tests.rs`).

### 2.2 Tests (P-1 to P-6)

- `crates/sim_core/tests/permanent_cloak_tests.rs` (new): P-1 (spawned, trained at the Gateway analogue, warped in
  at the Warp Gate analogue, concealed on the first tick and while warping, B-339's default); P-2 (Marine analogues
  without detection never acquire it and an attack order at it lands no hit; an Observer analogue of theirs within
  its detection radius makes it a target; a sieged Siege Tank analogue's splash damages it undetected); P-3 (Shadow
  Stride, a Warp Prism analogue loaded and unloaded, Fungal Growth's reveal for its duration only).
- `crates/sim_core/src/entity.rs` `permanent_cloak_tests`: `stance_cloak`; P-3 with a scratch uncloaked stance
  entered and left; P-6 with a scratch archetype pair (rebind out of the flag ends the cloak, rebind into it starts
  it).
- `crates/sim_core/src/catalog/validation.rs` `permanent_cloak_tests`: P-4 (the shipped rows validate; a cloaked
  mode and a `CloakToggle` in `abilities` or `capabilities.abilities` are refused with typed `CatalogError`s naming
  the mode or the ability's path).
- `blinding_cloud_tests.rs`'s `cloaked` helper no longer sets the cloak by hand; it asserts the shipped row is
  cloaked.

### 2.3 Worlds predicted to move (P-5, S-1, S-3)

- **Matrix:** no battle of `matchup_matrix.ron` contains the Dark Templar or Observer analogue (`shadow_visitor`,
  `stealth_eye_orb`): **no battle moves**. WP5's pre-registered battle 43 will be the first.
- **Goldens, pins, showcase, skirmish, default battle, throughput rows:** no scenario, loadout or bench row contains
  either unit; the fixtures' role pickers (`sim_fixtures::sandbox`, the trace checks) choose other rows. **Unchanged.**
- **Movement harness:** the `mirror` family draws its armies from `harness::mirror::eligible`, which holds every
  mobile ground archetype with a ground weapon and supply 1 to 4, the Dark Templar analogue among them. A mirror
  seed whose draw holds it now fights with both sides' Dark Templar analogues concealed from each other (neither
  side has detection), so **those mirror seeds are predicted to move**, and no other family's rows.
  Of seeds 1 to 1000, **84** draw it (listed by a scratch probe over `mirror::generate`, kept as
  `~/scratch/cloak-thor-build/mirror-dt-seeds.txt`): 4, 21, 22, 28, 39, 79, 82, 86, 98, 110, 151, 173, 176, 177, 186, 194, 210, 216, 221, 223, 224, 242, 244, 246, 261, 282, 283, 298, 315, 317, 330, 342, 352, 367, 368, 398, 420, 480, 481, 482, 488, 521, 530, 534, 538, 540, 553, 571, 582, 591, 592, 615, 621, 643, 654, 671, 685, 691, 700, 713, 715, 717, 730, 751, 771, 774, 795, 806, 840, 842, 856, 860, 868, 871, 888, 908, 918, 935, 941, 960, 969, 979, 982, 993. The mirror rows that differ must be among
  these; a row outside them, or any other family's, is S-1.
- **Measured:** pending; `RUN.sh` records the base and the WP1 head together (§1.3).

## 3. WP4: Surveillance Mode

### 3.1 What was built (D-6)

- The stance sight is zerg-burrow WP1's (`Entity::stance_sight_radius`, read by `collect_sights`), merged from
  `burrow-build` (`8ae12a09`) before WP4; nothing of it was rebuilt.
- `UnitModeSpec::detection_radius_override: Option<SimScalar>` (catalog data, not hashed; `#[serde(default)]`),
  read through the new `Entity::stance_detection_radius` by `collect_sights` under the unchanged completion,
  suppression and power filters. Load checks: the mode's own range check (`sight`, at most the vision maximum), then
  `catalog/modes.rs`'s `stance_detection` on the resolved archetype (a detector only, above zero, at most the stance's
  sight). A structure's mode and a transient ability's mode refuse the field, as they refuse `sight_radius_override`.
- `stealth_eye_orb` gains the `surveillance` mode (13/13 ticks, no random extra, immobile, unpushable, sight and
  detection 13.75) and the `Surveillance Mode` / `Observer Mode` switch.
- **Decision (recorded, not an owner question):** the stance's `orders` are `(stop: true, hold_position: true,
  attack: None)`. The plan expected the default stance's A command (`ScanMove`), but the catalog rule of plan
  `2026-11-24-attack-orders` D-1 (pinned by `catalog_reference_values_tests.rs`'s
  `the_a_command_is_derived_for_every_archetype_but_the_lurker_analogue`) gives an unarmed anchored stance no A
  command; an unarmed scan move by an immobile unit would do nothing anyway. Stop and Hold Position stay (V-2).

### 3.2 Tests (P-14, P-15, P-3's Observer half)

- `crates/sim_core/tests/surveillance_mode_tests.rs` (new): both switches change the stance on the 13th tick and the
  unit stays concealed throughout (P-3); in the stance a move order leaves it in place and an ally flying through
  does not push it (the same ally pushes it in the default stance); a cloaked enemy 13 away is revealed to the owner
  only in the stance; a detection-suppressing scratch status silences it in both stances; an incomplete detector
  detects nothing in the stance; the loader refuses the override on a non-detector, at 0, above the stance's sight
  (13.8) and negative, naming `modes.surveillance.detection_radius_override`. Without the `collect_sights` change the
  three detection tests fail (checked).
- `catalog/modes.rs` unit test `a_stance_detection_radius_fits_its_archetype` (P-15 on a scratch stance).
- Gate: `sim_core/surveillance_mode_tests` joins the `burrow` rule's targets (same paths).

### 3.3 Worlds predicted to move (S-1)

- **None.** The Observer analogue is in no matrix battle, scenario, loadout, golden or throughput row, and it is
  outside the mirror pool (air, unarmed); no AI or fixture issues its switch. A spawned Observer analogue behaves
  as before WP4 until the switch is ordered. The `mirror` prediction of §2.3 is unchanged by WP4.
