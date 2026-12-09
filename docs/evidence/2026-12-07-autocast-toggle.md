# Evidence: the autocast switch (B-94)

Plan: [`docs/plans/2026-12-07-autocast-toggle.md`](../plans/2026-12-07-autocast-toggle.md). Measured on branch
`autocast-build` from `main` `bc378b95` (checksum schema 78 before, 79 after), 2026-12-07, on the shared VM. Scratch
material lives under `~/scratch/autocast-build/` (`bin-base/` and `bin-probe/` tool binaries, `base-matrix/`,
`probe-matrix/`, `base-harness/`, `probe-harness/`, `base-tree/` the exported base, `probe.py` the probe's two edits,
`golden79.log`, `cg/` the callgrind runs, `census.txt`; never committed).

## 1. Census (plan §2.3)

`~/scratch/autocast-plan/census.py` over `SC2GameData` `5444e12f13` (`~/scratch/combat_wp3_data/<layer>/AbilData.xml`):
every `Flags AutoCast` and `AutoCastOn` entry, as layer, ability, class, the ability's line and the flag's line. The
dispositions are plan §2.3's; only Charge and `UpgradeToWarpGate` have a modelled analogue that uses them.

```text
liberty	MULERepair	CAbilEffectTarget	507	511	AutoCast=1
liberty	Siphon	CAbilEffectTarget	770	779	AutoCast=1
liberty	SapStructure	CAbilEffectTarget	915	919	AutoCast=1
liberty	Repair	CAbilEffectTarget	1136	1142	AutoCast=1
liberty	MedivacHeal	CAbilEffectTarget	1272	1281	AutoCast=1
liberty	MedivacHeal	CAbilEffectTarget	1272	1282	AutoCastOn=1
liberty	BurrowBanelingUp	CAbilMorph	2578	2588	AutoCast=1
liberty	BurrowHydraliskUp	CAbilMorph	2665	2675	AutoCast=1
liberty	BurrowRoachUp	CAbilMorph	2711	2721	AutoCast=1
liberty	BurrowZerglingUp	CAbilMorph	2758	2768	AutoCast=1
liberty	BurrowInfestorTerranUp	CAbilMorph	2804	2814	AutoCast=1
liberty	BurrowQueenUp	CAbilMorph	2999	3009	AutoCast=1
liberty	BurrowUltraliskUp	CAbilMorph	3210	3217	AutoCast=1
liberty	Charge	CAbilAugment	3825	3829	AutoCast=1
liberty	Charge	CAbilAugment	3825	3830	AutoCastOn=1
liberty	TowerCapture	CAbilInteract	3836	3838	AutoCast=1
liberty	HerdInteract	CAbilEffectTarget	3846	3847	AutoCast=1
liberty	HerdInteract	CAbilEffectTarget	3846	3848	AutoCastOn=1
liberty	Shatter	CAbilEffectTarget	3889	3890	AutoCast=1
liberty	Shatter	CAbilEffectTarget	3889	3891	AutoCastOn=1
swarm	XelNagaHealingShrine	CAbilEffectInstant	363	365	AutoCast=1
swarm	XelNagaHealingShrine	CAbilEffectInstant	363	366	AutoCastOn=1
swarm	LocustTrain	CAbilTrain	533	545	AutoCast=1
swarm	LocustTrain	CAbilTrain	533	546	AutoCastOn=1
swarm	SwarmHostSpawnLocusts	CAbilEffectInstant	684	686	AutoCast=1
swarm	SwarmHostSpawnLocusts	CAbilEffectInstant	684	687	AutoCastOn=1
swarm	SpawnInfestedTerran	CAbilTrain	934	941	AutoCast=1
swarm	SpawnInfestedTerran	CAbilTrain	934	942	AutoCastOn=1
swarm	PickupScrapSmall	CAbilEffectTarget	1356	1357	AutoCast=1
swarm	PickupScrapSmall	CAbilEffectTarget	1356	1358	AutoCastOn=1
swarm	PickupScrapMedium	CAbilEffectTarget	1373	1374	AutoCast=1
swarm	PickupScrapMedium	CAbilEffectTarget	1373	1375	AutoCastOn=1
swarm	PickupScrapLarge	CAbilEffectTarget	1390	1391	AutoCast=1
swarm	PickupScrapLarge	CAbilEffectTarget	1390	1392	AutoCastOn=1
swarm	PickupPalletGas	CAbilEffectTarget	1407	1408	AutoCast=1
swarm	PickupPalletGas	CAbilEffectTarget	1407	1409	AutoCastOn=1
swarm	PickupPalletMinerals	CAbilEffectTarget	1424	1425	AutoCast=1
swarm	PickupPalletMinerals	CAbilEffectTarget	1424	1426	AutoCastOn=1
swarm	MassiveKnockover	CAbilEffectTarget	1441	1442	AutoCast=1
swarm	MassiveKnockover	CAbilEffectTarget	1441	1443	AutoCastOn=1
swarm	WidowMineAttack	CAbilEffectTarget	1504	1505	AutoCast=1
swarm	WidowMineAttack	CAbilEffectTarget	1504	1506	AutoCastOn=1
swarm	TornadoMissile	CAbilAugment	1560	1564	AutoCast=1
swarm	TornadoMissile	CAbilAugment	1560	1565	AutoCastOn=1
swarm	CritterFlee	CAbilEffectTarget	1770	1771	AutoCast=1
swarm	CritterFlee	CAbilEffectTarget	1770	1772	AutoCastOn=1
void	BurrowRavagerUp	CAbilMorph	360	367	AutoCast=1
void	LockOn	CAbilEffectTarget	419	430	AutoCast=1
void	LockOn	CAbilEffectTarget	419	431	AutoCastOn=1
void	LockOnAir	CAbilEffectTarget	446	457	AutoCast=1
void	LockOnAir	CAbilEffectTarget	446	458	AutoCastOn=1
void	PulsarBeam	CAbilEffectTarget	759	763	AutoCast=1
void	PulsarBeam	CAbilEffectTarget	759	764	AutoCastOn=1
void	PulsarCannon	CAbilEffectTarget	776	779	AutoCast=1
void	PulsarCannon	CAbilEffectTarget	776	780	AutoCastOn=1
void	DefilerMPUnburrow	CAbilMorph	1430	1437	AutoCast=1
void	OracleStasisTrapActivate	CAbilEffectInstant	1542	1544	AutoCast=1
void	OracleStasisTrapActivate	CAbilEffectInstant	1542	1545	AutoCastOn=1
swarmmulti	PulsarBeam	CAbilEffectTarget	280	284	AutoCast=1
swarmmulti	PulsarBeam	CAbilEffectTarget	280	285	AutoCastOn=1
swarmmulti	PulsarCannon	CAbilEffectTarget	297	300	AutoCast=1
swarmmulti	PulsarCannon	CAbilEffectTarget	297	301	AutoCastOn=1
voidmulti	Corruption	CAbilEffectTarget	285	286	AutoCast=1
voidmulti	Corruption	CAbilEffectTarget	285	287	AutoCastOn=1
voidmulti	ImmortalOverload	CAbilEffectInstant	585	586	AutoCast=1
voidmulti	ImmortalOverload	CAbilEffectInstant	585	587	AutoCastOn=1
voidmulti	LockOn	CAbilEffectTarget	654	665	AutoCast=0
voidmulti	LockOn	CAbilEffectTarget	654	666	AutoCastOn=0
voidmulti	ShieldBatteryRechargeEx5	CAbilEffectTarget	881	883	AutoCast=1
voidmulti	ShieldBatteryRechargeEx5	CAbilEffectTarget	881	884	AutoCastOn=1
voidmulti	UpgradeToWarpGate	CAbilMorph	1133	1134	AutoCast=1
voidmulti	UpgradeToWarpGate	CAbilMorph	1133	1135	AutoCastOn=1
voidmulti	BypassArmor	CAbilEffectTarget	1225	1230	AutoCast=1
voidmulti	BypassArmor	CAbilEffectTarget	1225	1231	AutoCastOn=1
voidmulti	RavenRepairDroneHeal	CAbilEffectTarget	1497	1501	AutoCast=1
voidmulti	RavenRepairDroneHeal	CAbilEffectTarget	1497	1502	AutoCastOn=1
voidmulti	NexusShieldRecharge	CAbilEffectTarget	1570	1572	AutoCast=1
voidmulti	ShieldBatteryRechargeChanneled	CAbilEffectTarget	1617	1619	AutoCast=1
voidmulti	ShieldBatteryRechargeChanneled	CAbilEffectTarget	1617	1620	AutoCastOn=1
voidmulti	NexusShieldOvercharge	CAbilEffectInstant	1643	1646	AutoCast=1
voidmulti	NexusShieldOvercharge	CAbilEffectInstant	1643	1647	AutoCastOn=1
balancemulti	Corruption	CAbilEffectTarget	256	257	AutoCast=1
balancemulti	Corruption	CAbilEffectTarget	256	258	AutoCastOn=1
balancemulti	ImmortalOverload	CAbilEffectInstant	514	515	AutoCast=1
balancemulti	ImmortalOverload	CAbilEffectInstant	514	516	AutoCastOn=1
balancemulti	LockOn	CAbilEffectTarget	560	564	AutoCast=0
balancemulti	LockOn	CAbilEffectTarget	560	565	AutoCastOn=0
balancemulti	ShieldBatteryRechargeEx5	CAbilEffectTarget	737	739	AutoCast=1
balancemulti	ShieldBatteryRechargeEx5	CAbilEffectTarget	737	740	AutoCastOn=1
balancemulti	UpgradeToWarpGate	CAbilMorph	975	976	AutoCast=1
balancemulti	UpgradeToWarpGate	CAbilMorph	975	977	AutoCastOn=1
balancemulti	BypassArmor	CAbilEffectTarget	1064	1069	AutoCast=1
balancemulti	BypassArmor	CAbilEffectTarget	1064	1070	AutoCastOn=1
balancemulti	RavenRepairDroneHeal	CAbilEffectTarget	1334	1338	AutoCast=1
balancemulti	RavenRepairDroneHeal	CAbilEffectTarget	1334	1339	AutoCastOn=1
balancemulti	NexusShieldRecharge	CAbilEffectTarget	1407	1409	AutoCast=1
balancemulti	ShieldBatteryRechargeChanneled	CAbilEffectTarget	1454	1456	AutoCast=1
balancemulti	ShieldBatteryRechargeChanneled	CAbilEffectTarget	1454	1457	AutoCastOn=1
balancemulti	NexusShieldOvercharge	CAbilEffectInstant	1480	1483	AutoCast=1
balancemulti	NexusShieldOvercharge	CAbilEffectInstant	1480	1484	AutoCastOn=1
```

## 2. WP0: base records (P-17)

On `main` `bc378b95`, release tools built from that tree and run from its exported copy:

- Matrix, seeds of record (`matchup_trace --all-battles`): 244 runs, 0 expectation failures;
  `base-matrix/matrix.csv` (md5 `636c24c49728d555d0626aae227a72ca`).
- Harness, `movement_harness --from 1 --count 1000`, all 14 families: `base-harness/<family>.csv`.

No held-out set is played: every bar is byte identity.

## 3. WP1: the trace-identity probe (plan §5, S-1)

The probe is the WP1 tree with two scratch edits (`probe.py`, applied and reverted, never committed): the switch word
encodes as the legacy `bool` (`false`), at schema 78, and a finished back morph that would clear a bit panics. Only a
finished back morph ever set the legacy `bool`, so where the probe does not panic its bytes are the base's.

| Check (probe, schema 78) | Result |
|---|---|
| `golden_replay_tests` (both fixtures), native debug and release | green: every checkpoint reproduces |
| `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `checksum_state_tests`, `determinism_lockstep_tests`, release | green: every pinned checksum reproduces |
| `sim_fixtures` (the sandbox constant and the harness pins), release | green |
| Matrix, seeds of record, 244 runs | `probe-matrix/matrix.csv` and `matrix.md` byte-identical to the base (`cmp`) |
| Harness, seeds 1 to 1,000, 14 families | all 14 CSVs byte-identical to the base (`cmp`) |

**S-1 does not fire.** Then, at schema 79, the goldens (`golden_replay.ron` 20 checkpoints, `golden_replay_orders.ron`
60) and the pinned checksums (`horizon_pocket_tests`, `horizon_wp21_tests` 8, `horizon_wp23_tests` 5,
`fixture_tests::DEFAULT_SANDBOX_CHECKSUM`) were re-recorded for the schema only; the goldens are green on native debug
and release and `wasm32-wasip1` (wasmtime) debug and release.

## 4. WP1 and WP2: properties

| Property | Test | Result |
|---|---|---|
| P-1 | `autocast_tests::units_start_with_their_archetypes_defaults` (spawned unit, spawned structure, trained unit) | green |
| P-2, S-2 | `…::a_dasher_switched_off_never_dashes` | green |
| P-3 | `…::switching_on_dashes_at_the_next_window` | green |
| P-4 | `…::switching_off_does_not_end_a_running_dash` | green |
| P-5, S-3 | `…::an_automatic_morph_waits_for_its_switch` | green |
| P-6 | `…::a_back_morph_switches_off_and_the_player_switches_on`; `warp_in_tests::a_morph_back_switches_the_autocast_off` re-keyed | green |
| P-7 | `sim_types::autocast` unit tests; `entity::rebind_tests::rebind_carries_the_autocast_switches_by_source` | green |
| P-8 | `autocast_tests::admission_switches_only_declaring_units` | green |
| P-9 | `…::a_switch_acts_in_its_own_tick` | green |
| P-10 | `checksum::encoding` tests (`an_entity_hashes_its_autocast_switches`, `the_autocast_switch_encodes_its_tag`, `the_schema_is_79`) | green |
| P-11 | `catalog::autocasts::tests::each_rule_refuses_its_case` | green |
| P-12 | `catalog_reference_values_tests::autocasts_follow_starcraft` | green |
| P-13 | `runtime_catalog_tests::an_edited_autocast_default_changes_the_dash` | green |
| P-14 | `attack_dash_tests` (12), `warp_in_tests` (17), `morph_tests` (9), `structure_radius_tests` and `terrain_radius_tests` (their scratch dashers declare the switch) | green |
| P-15 | `autocast_tests::the_view_lists_the_viewers_switches`; `player_view::tests::a_view_without_autocasts_keeps_its_bytes` | green |
| P-16 | P-2 to P-6 under movement order rotations 0, 1 and 7 | green: one checksum each |
| C-1 to C-4, C-6 | `battle_hud::card::tests::c1_…` to `c4_…`, `c6_…`; `hc11` and its siblings unchanged | green |
| C-5, S-7 | `battle_hud::panels::tests::c5_a_right_click_asks_the_secondary_action_once_and_stays_in_the_panel` | green |
| C-7 | `battle_pipeline::status::tests::every_game_command_error_has_a_presentable_message` | green |

## 5. Throughput (S-6)

Callgrind on a scratch copy of the release benchmark reading its one-row table (`64x64, 400`, `pulse_bot`, seed 7)
from a file, built in release on the base tree and on the branch and counted in one session: instructions at 300
measured ticks less those at 0, over 300.

| Build | Ir per tick |
|---|---:|
| base `bc378b95` | 79.071 M |
| branch | 79.138 M (+0.084 %) |

No stop rule fired: S-1 (§3), S-2 and S-3 (§4), S-4 (no state beyond the mask; the 2 s window stays B-307), S-5
(four builds and three rotations agree), S-6 (+0.084 %), S-7 (C-5), S-8 (no production code names a unit; the dash
reads `AutocastSource::AttackDash`, the morph `AutocastSource::Morph`).

## 6. Amendment 1: the Building Attack switch (B-306)

Plan Amendment 1 (A1.x). Measured on branch `b306-build` from `main` `0b3b6c2c` (checksum schema 80 before, 81
after), 2026-12-08, on the shared VM. Scratch material lives under `~/scratch/b306-build/` (`base-tree/` the exported
base, `bin-base/` and `bin-probe/` tool binaries, `base-matrix/`, `probe-matrix/`, `base-harness/`,
`probe-harness/`, `probe-tree/` the probe's tree, `probe.py` its edits, `schema81-*.log` and `golden81*.log` the
re-recording, `cg/` the callgrind runs; never committed).

### 6.1 WP-A0: base records

On `main` `0b3b6c2c`, release tools built from that tree and run from its exported copy:

- Matrix, seeds of record (`matchup_trace --all-battles`): 244 runs, 0 expectation failures; `base-matrix/matrix.csv`
  (md5 `2402acbb0e50e16e727d5cac2e65228b`), the three battles with Baneling analogues (`11a`, `11b`, `32`) among them.
- Harness, `movement_harness --from 1 --count 1000`, all 14 families: `base-harness/<family>.csv`.

No held-out set is played: every bar is byte identity.

### 6.2 WP-A1: the trace-identity probe (A1.5, SA-1)

The probe is the WP-A1 tree with two scratch edits (`probe.py`, applied to a copy, never committed): the weapon's
`acquire_excludes` is listed `unhashed` in `fields!(WeaponSpec …)` and the schema states 80. `AutocastKey` tag 2 is
encoded only by a `SetAutocast` with the new key, which no recorded world carries.

| Check (probe, schema 80) | Result |
|---|---|
| `golden_replay_tests` (both fixtures), native debug and release | green: every checkpoint reproduces |
| `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `checksum_state_tests`, `determinism_lockstep_tests`, release | green: every pinned checksum reproduces |
| `sim_fixtures` (the sandbox constant and the harness pins), release | green |
| Matrix, seeds of record, 244 runs | `probe-matrix/matrix.csv` and `matrix.md` byte-identical to the base (`cmp`) |
| Harness, seeds 1 to 1,000, 14 families | all 14 CSVs byte-identical to the base (`cmp`) |

**SA-1 does not fire** (A-13): no world moves, and the three Baneling battles keep their winner, survivors and end
tick at every seed of record. Then, at schema 81, the goldens (`golden_replay.ron` 20 checkpoints,
`golden_replay_orders.ron` 60) and the pinned checksums (`horizon_pocket_tests` 1, `horizon_wp21_tests` 8,
`horizon_wp23_tests` 5, `fixture_tests::DEFAULT_SANDBOX_CHECKSUM`) were re-recorded for the schema only; the goldens
are green on native debug and release and `wasm32-wasip1` (wasmtime) debug and release, and the simulation crates
check for `wasm32-unknown-unknown`.

**Renumbered at the merge with `main` `d24eefad`** (the transport plan's Amendment 1, schema 81, `UnitOrder` tag 30):
this change becomes schema **82**. The probe repeated on the merged tree (the exclusions unhashed, at schema 81)
reproduces `main`'s goldens, Horizon pins and sandbox constant (release; `probe81-release.log`); then the goldens
and the same 15 pins were re-recorded once at 82 for the schema only (`schema82-*.log`), and the goldens are green on
native and `wasm32-wasip1`, debug and release (`golden82-4.log`).

### 6.3 Properties

| Property | Test | Result |
|---|---|---|
| A-1, SA-2 | `autocast_tests::an_excluder_switched_off_ignores_structures` (idle and attack-moving, 500 ticks) | green |
| A-2 | `…::an_excluder_takes_the_unit_over_the_structure` (the structure nearer and of priority 50 against 20) | green |
| A-3, SA-2 | `…::an_explicit_attack_on_a_structure_detonates` (80, life armour 3 ignored; the order kept every tick) | green |
| A-4 | `…::switched_on_it_acquires_structures` (and the same first choice as a weapon without the exclusion) | green |
| A-5 | `…::switching_off_drops_an_automatic_structure_attack` (attack-move resumes in the switch's own tick; the best unit replaces it; an explicit attack goes on) | green |
| A-6 | `…::help_is_answered_only_when_switched_on` | green |
| A-7 | `catalog::validation::acquire_exclusion_tests::exclusions_must_be_a_subset_of_the_target_flags`; `catalog::autocasts::tests::the_acquisition_switch_and_the_toggle_are_validated` | green |
| A-8 | `catalog_reference_values_tests::the_building_attack_switch_follows_starcraft`; `autocasts_follow_starcraft` gains the Baneling row | green |
| A-9 | `swarm_morph_tests::a_morphed_baneling_starts_off` | green |
| A-10 | `runtime_catalog_tests::an_edited_building_attack_default_acquires_structures` | green |
| A-11 | `checksum::encoding` tests `the_acquisition_switch_encodes_its_key_tag`, `a_weapon_hashes_its_acquisition_exclusions`, `the_schema_is_81` (`the_schema_is_82` after the merge) | green |
| A-12, SA-6 | A-1 to A-6 under movement order rotations 0, 1 and 7 | green: one checksum each |
| A-13 | §6.2 | identical |
| C-A1, C-A4 | `battle_hud::card::tests::ca1_a_toggle_names_its_action` | green |
| C-A2 | `…::ca2_a_mixed_toggle_selection_enables_all` | green |
| C-A3 | `…::ca3_a_warm_card_with_a_toggle_allocates_no_new_text` | green |

A mutation check (not committed): with `SimWorld::acquire_lifted` forced to `true`, A-1, A-2, A-5 and A-6 fail.

### 6.4 Throughput (SA-4)

Callgrind on scratch copies of the release benchmark (`benches/throughput.rs`, its only edit reading the table from a
file, `cg/patch_bench.py`), built in release on the base `0b3b6c2c` and on the branch, each reading its own tree's
assets. Every row of `throughput_scenarios.ron` ran alone (one-row tables `cg/rowNN-t{0,100}.ron`, repeats 1, warm
ticks as authored): instructions at 100 measured ticks less those at 0, over 100. Run under the gate lock in the
orchestrator's session (`cg/results.txt`).

| Row | base Ir/tick | branch Ir/tick | Δ |
|---|---:|---:|---:|
| `64x64, 0` | 2.116 M | 2.116 M | −0.001 % |
| `64x64, 100` | 7.773 M | 7.782 M | +0.112 % |
| `64x64, 400` | 36.397 M | 36.430 M | +0.092 % |
| `128x128, 400` | 37.687 M | 37.722 M | +0.093 % |
| `256x256, 0` | 33.577 M | 33.577 M | −0.000 % |
| `showcase_canyon, 400` | 71.562 M | 71.592 M | +0.042 % |
| `64x64, 400`, spells | 74.507 M | 74.521 M | +0.018 % |
| `64x64, 200`, 12 hangar units | 30.930 M | 30.937 M | +0.022 % |
| `64x64, 200`, 12 spawner units | 28.569 M | 28.574 M | +0.019 % |
| `64x64, 100`, 12 razed structures | 28.615 M | 28.626 M | +0.038 % |
| `64x64, 80`, air squads | 26.902 M | 26.911 M | +0.032 % |
| `64x64, 400`, 6 creep sources | 107.516 M | 107.527 M | +0.010 % |
| `64x64, 100`, 20 power sources, 30 users | 40.973 M | 40.984 M | +0.027 % |
| `64x64, 0`, 4 larva spawners, 30 eggs | 4.719 M | 4.724 M | +0.103 % |

Every row is within +0.112 % of base, far inside SA-4's 0.5 %. No stop rule fired: SA-1 to SA-6.
