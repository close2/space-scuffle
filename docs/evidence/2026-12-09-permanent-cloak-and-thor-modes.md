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
- **Measured** (`RUN.sh`, 2026-12-10, base `3d0121e5` against the WP5 head `e2a6aaf1`, which carries WP1, the
  `burrow-build` merge, WP4, WP2 at schema 86, WP3 and WP5; release; `run/compare.txt`, `cg/report.txt`):
  - **Matrix** (seeds of record, every battle but 43, which the base lacks): `matrix.csv` **identical**; `matrix.md`
    differs only in its count line (62 battles and 248 runs against 61 and 244, both with 0 expectation failures).
  - **Harness** (14 families, seeds 1 to 1000): 13 families **identical**; in `mirror` exactly **84** rows differ,
    and they are exactly the 84 seeds listed above (`comm` of the two sorted lists is empty both ways). The
    prediction holds to the seed; S-1 and S-3 do not fire.
  - **Battle 14** (`14_thor_vs_ultralisk`, seeds of record plus 64): **identical** (`run/b14.diff` empty).
  - **Callgrind** (instructions per measured tick, 14 throughput rows): the largest rise is **+0.216 %** (row 05,
    `showcase_canyon`); every other row is +0.14 % or lower, most fall (to −8.6 %, the empty-map rows). S-4 (stop
    above +1 %) does not fire.
  - So WP4 and the `burrow-build` merge moved nothing beyond these mirror seeds, and WP2 and WP3 moved nothing at all
    in the measured worlds, as §3.3 and §5.3 predict.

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

## 4. WP2: uneven strike intervals and the schema

### 4.1 What was built (D-3, §6)

- `sim_types::StrikeIntervals` (a `len: u8` and `ticks: [u16; 7]`, `MAX_UNEVEN_STRIKE_GAPS = 7`; no heap) and
  `WeaponSpec::uneven_strike_intervals: Option<StrikeIntervals>` (after `strike_interval_ticks`, `#[serde(default)]`),
  with `WeaponSpec::interval_after(landed)` and `WeaponSpec::strikes_land_together()`. `begin_strikes` and
  `advance_pending_strikes` read only these two; the index is `attacks_count − remaining`, so `PendingStrikes` gains
  no field. A count outside the gaps (only a weapon changed under a running burst) reads the nearest gap.
- The catalog's `uneven_strike_intervals_ticks: Vec<u16>` (omitted or empty reads `None`); validation
  (`validate_uneven_gaps`) refuses gaps on a single strike, a length other than `attacks_count − 1`, more than 7, a
  gap of 0 and a nonzero `strike_interval_ticks` beside them, and the period bound uses the gaps' sum; a distance
  condition is allowed with gaps; a strike magazine refuses gaps as it refuses an interval. The trace tool's
  `strikes_on_release` reads `strikes_land_together`.
- **Attack-rate scaling (D-3's verify):** `resolved_weapon` / `ResolvedWeapon::to_spec` scale only range and period;
  `strike_interval_ticks` is never scaled, so the gaps are not either.
- **Schema 86:** `fields!(WeaponSpec)` encodes `uneven_strike_intervals` after `strike_interval_ticks` (option tag,
  then the count as a `u64` length and each gap's two bytes); `CHECKSUM_SCHEMA_VERSION = 86` and its paragraph; the
  encoding tests' headers read 86 and `uneven_strike_gaps_encode_their_tag_count_and_ticks` pins the bytes. 84
  (trial K′) and 85 (control-spells) are not on `main` yet.

### 4.2 Tests (P-7 to P-9)

- `multi_strike_timing_tests.rs`: `p7_uneven_gaps_land_each_strike_after_its_own_gap` (offsets 0, 2, 6, 8),
  `p7_a_delayed_uneven_burst_lands_every_strike_after_the_delay` (delays 1 and 3),
  `p7_an_uneven_projectile_burst_launches_one_missile_per_gap`, `p7_each_uneven_strike_is_validated_on_its_own`
  (the target leaves the follow-up distance for the third strike only), `p7_an_explicit_order_ends_a_channeled_uneven_burst`,
  `p8_every_shipped_weapon_without_gaps_keeps_its_even_interval`, `p9_catalog_rejects_uneven_gaps_it_cannot_honour`,
  `p9_catalog_accepts_uneven_gaps_that_end_within_the_period`. `sim_types` unit tests read the gaps and round-trip them.

### 4.3 Latency instead of the re-record (S-2)

The goldens and pins are **not** re-recorded on this branch: the base does not carry schemas 84 and 85 yet, so a
re-record now would be redone. The golden and pin targets fail at 86 by design meanwhile. Instead the trace-identity
probe (`~/scratch/cloak-thor-build/probe86/`: `probe.py` sets schema 83 and lists the gaps under `unhashed`;
`probe.sh <commit>` runs the golden and pin targets and `sim_fixtures` in release on an exported tree) shows the
new state latent; its result is recorded in §5.4.

## 5. WP3: the Thor analogue's stances and Smart Servos

### 5.1 What was built (D-4, D-5)

- `colossus_mech`: the default `air_weapon` is Explosive Payload (`Projectile`, range 10, 6 +6 Light, four strikes,
  gaps 2, 4, 2, channelled, period 54, damage point 3, backswing 9, missile 1.12, splash 0.5 fraction 1 among air
  enemies, vehicle weapons +1 and +1 Light); the `high_impact` mode (45/45 ticks, random extra 4.4643 each way,
  scan 11, `air_weapon_override` today's High Impact Payload unchanged, orders Stop, Hold Position and Attack) and the
  `High Impact Payload` / `Explosive Payload` switch. The archetype's scan range stays 10.5.
- **`RangeCheckLE15` (D-4's verify):** `MissileValidation` has no range check (only `ValidateWeapon` and
  `ValidateTeleport`); range 10 keeps every launch inside 15, so the default validation stands, noted in the row.
- `smart_servos` gains `ModifyModeTiming` on `high_impact`: −27 ticks each way and the random maxima to 0. **Value
  note:** the mode's 4.4643 is read through `f32` (`from_f32_lossy`, raw 19 174 023 168) while an upgrade's delta is
  read as `f64` (−4.4643 gives raw −19 174 022 500), leaving 668 raw (1.6 × 10⁻⁷ tick) of maximum; the deltas are
  therefore authored as the `f32` value, −4.4643001556396484375, so the researched maximum is exactly 0 as D-5 says.
- **P-12 erratum (recorded, not an owner question):** P-12 says the researched switch "draws no random number (RNG
  state equal to a world without a draw)". The shipped channel rule (plan `2026-11-05-sc2-deviation-fixes`
  Amendment 31, P-3, `mode_channel_ticks`) draws over the **authored** range and scales the draw to the researched
  maximum, precisely so a research leaves the generator's stream as it was. With Smart Servos the draw is scaled to 0
  (exactly 18 ticks), and the generator advances as in the same world without the research. The test asserts that
  (the twin world without the research has the equal generator state); the plan's wording is the error. D-5's "the
  random draw is skipped at 0" holds only for a mode whose authored maximum is 0.
- Tests adapted to the new row: `research_unlocks_tests.rs` drops `smart_servos` from `DEFERRED_INERT` (it now has
  an effect; the Viking part stays Amendment 31's WP-S); `weapon_catalog_rules_tests.rs` gains the Javelin delivery
  row (`Missile`), the uneven-gap table `SC2_UNEVEN_STRIKE_GAPS`, the Light bonus row and the zones, offset and impact
  rows of the fifth circular area; `catalog_reference_values_tests.rs` reads the Javelin damage, range, upgrade, arc
  and missile speed with their sources; `runtime_catalog_tests.rs`'s fizzle test picks the splash missile of the
  widest area (the Liberator analogue's, as before: Explosive Payload's 0.5 does not reach that test's bystander once
  the two scratch flyers separate) and gains `thor_stances_and_smart_servos_load_with_their_5_0_14_values`.

### 5.2 Tests (P-10 to P-13)

`crates/sim_core/tests/thor_modes_tests.rs` (new): range 10 not 10.5 under Hold Position; a lone Light target takes
four strikes 0, 2, 6, 8 ticks apart, 12 each (14 with vehicle weapons 1); a second enemy flyer within 0.5 takes the
same, an ally flyer, a ground enemy beneath and an enemy flyer 1.5 away take nothing; Enter and Leave take 45 to 49
ticks on 24 seeds (both 45 and more seen), anchored, and in the stance a Massive flyer 10.75 from the edge (spotted
by an ally) takes 35 a strike, which the default stance neither reaches nor scans; Smart Servos makes both of blue's
switches exactly 18 on 12 seeds while red's keep 45 to 49, the generator state as without the research; the movement
order rotation (0, 1, 7) leaves P-12's world's checksum unchanged; three packed Light flyers of 48 life die within
the first volley's period; High Impact kills a Massive flyer of 300 sooner than Explosive Payload.

### 5.3 Worlds predicted to move (S-1, S-3)

- **Matrix:** only battle 14 (`14_thor_vs_ultralisk`) holds the Thor analogue; it is ground against ground and the
  ground weapon, scan range, primary weapon and tie-break are unchanged: **identical**. `RUN.sh` now also plays it on
  its seeds of record plus 64 more (`run/b14.diff`).
- **Harness:** the mirror pool is ground units of supply 1 to 4 (`mirror::eligible`), so the Thor analogue (supply 6)
  is never drawn; no other family draws catalog units: **identical** (WP1's mirror DT seeds aside).
- **Throughput rows, goldens, scenarios:** none holds the Thor analogue: unchanged in state; callgrind ~0 %
  (WP2 adds one `Option` test per spaced strike).
- **Moves by design:** any world with the Thor analogue against air (none measured).

### 5.4 Measured

- **Latency probe (S-2), on `46936795` (WP2 + WP3):** schema 83 with `uneven_strike_intervals` under `unhashed`,
  release: `golden_replay_tests` (both replays), `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`,
  `determinism_lockstep_tests`, `movement_contact_tests`, `checksum_state_tests` and every `sim_fixtures` target
  (the sandbox checksum) pass: every golden checkpoint and pin equals `main`'s, so the new state is latent and WP3's
  data reach no golden world (`probe86/probe-release.log`, `probe-fixtures.log`).
- `missile_mover_tests`' T-1 table gains Explosive Payload's flight digests, recorded on `46936795` (a missile
  weapon new with WP3; T-1 found it missing).
- **Re-record for schema 86** (after merging `spells-build` `e130e425`, i.e. `main` with 84 and 85, at `cf47e2eb`):
  the latency probe re-run on `cf47e2eb` (`probe.py` at schema 85, the gaps under `unhashed`) passes every target
  named above, so S-2 holds on the new base. Then `golden_replay.ron` (20 checkpoints), `golden_replay_orders.ron`
  (60), the pocket pin, the WP21 pins (4 `Solver`, 4 `Horizon`), the WP23 pins (5), `SMALL_BATTLE_27_CHECKSUM` and
  `DEFAULT_SANDBOX_CHECKSUM` are restated at 86, bytes only. Green: those targets and `sim_fixtures` in native
  release, the goldens in native debug and on `wasm32-wasip1` (wasmtime) in debug and release
  (`~/scratch/cloak-thor-build/verify86.log`).
- **The Nocturne Coven's golden** (after merging `main` `aeb0a41a` at `0ebe9e33`): `main` added
  `golden_replay_coven.ron` at schema 85; it is the only golden or pin `main` added. No Sylvan Swarm row sets
  `permanently_cloaked`, a mode's `detection_radius_override` or `uneven_strike_intervals_ticks`, so the derived
  Coven rows take the defaults (the derivation's exhaustive walks now name these fields; none holds a cross-row
  reference). The latency probe on `0ebe9e33` (`probe.py`, schema 85, the gaps under `unhashed`) reproduces the
  Coven's schema-85 list (`probe86/probe-coven.log`), so S-2 holds; the list is restated at 86, bytes only. Green:
  the same targets as above, native release and debug and `wasm32-wasip1` (`verify86-coven.log`).
- `RUN.sh` (matrix, harness, battle 14 on 64 more seeds, callgrind rows): run on the WP5 head `e2a6aaf1`; results in
  §2.3 "Measured" (no stop rule fires) and battle 43 in §6.2.

## 6. WP5: card, looks and the matrix battle

### 6.1 What was built (§10)

- **Card:** no card code; the generic mode-toggle path covers both switches. Two card tests in
  `client/src/battle_hud/card.rs`: `a_payload_stance_switch_shows_enter_then_leave_with_attack_in_both` (the Thor
  analogue's `High Impact Payload` / `Explosive Payload`) and
  `a_detection_stance_switch_shows_enter_then_leave_with_no_a_command` (the Observer analogue's Surveillance Mode,
  whose stance orders carry no attack).
- **Looks:** the `colossus_mech` effects block gives Explosive Payload `rocket_trail` / `rocket_hit` and the
  `high_impact` stance's air weapon `cannon_tracer` / `rocket_hit` (High Impact Payload's look unchanged). No new
  effect, clip or media (Q0203 (a)).
- **Deviation from §10 (recorded, not an owner question):** §10 and F-6 say Explosive Payload's 0.5 splash gets no
  area look. `effect_catalog_tests` requires every splash weapon to name a splash look, so the row names the shipped
  `flak_burst` (the burst of the Liberator analogue `sky_bastion`'s rockets, the closest air-splash look);
  `effect_subjects::splash_subjects` binds a splash look shared by several weapons to the widest of their reaches,
  so at 0.5 it draws as a small burst. This reuses an existing look, adds no art, and leaves F-6 (a look made for
  this splash) in the client backlog. The plan's `## As built` records it.

### 6.2 The pre-registered battle (§8, S-7)

`43_cloaked_abductor_vs_4_marines` (one Dark Templar analogue against four Marine analogues, attack-moving towards
each other, 64 cells, 600 ticks, no detector), played once by `RUN.sh` on the WP5 head `e2a6aaf1` on 20 seeds (its four
seeds of record 3,203,386,110, 11, 22 and 33, and 16 more, 1 to 10 and 12 to 17; `run/final-b43/`) and in
the matrix's run on its four seeds of record:

- **Every one of the 20 seeds meets the bar:** `blue_survivors` 1, `red_survivors` 0, `blue_health` 120.0 (40 life
  and 80 shields, so no damage) and an empty `red_first_target_tick` (no marine ever acquired it); the battle ends
  between ticks 162 and 167. The Dark Templar analogue first acquires a target at tick 23 or 24 and fires four shots, one per marine.
- **Matrix row:** the `expect` recorded at WP5 (blue survivors 1 with lead hull 40, red 0) holds on all four seeds of
  record (`expectation_met` true). S-7 does not fire; nothing was tuned.
