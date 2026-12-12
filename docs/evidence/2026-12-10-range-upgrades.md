# Evidence: range upgrades that name one weapon or one ability (WP0–WP4)

Records for plan [`2026-12-10-weapon-and-ability-range-upgrades`](../plans/2026-12-10-weapon-and-ability-range-upgrades.md)
WP0 (§11): the static probe of §8, the census of 5.0.14 upgrade effects that name a weapon, an ability or an effect,
and the verify items V-1 to V-5. Read on branch `plan-next` at `d15851c1` (tree of `main` `351f8af7`, schema 84),
2026-12-10.

Sources are `SC2GameData` `5444e12f13` ("SC2 5.0.14.94342"), layered core → liberty → swarm → void → voidmulti →
balancemulti, cited as `<layer>` `<File>`:`<line>`; local copies in `~/scratch/plan-next/data/` (`liberty` and `swarm`
AbilData, `liberty` and `core` WeaponData were added for this census). Scripts and raw output: `~/scratch/range-upgrades/` (`probe.sh`,
`probe_out.txt`, `census.py`, `census_raw.tsv`). Nothing is copied from the StarCraft Wiki mirror.

## 1. Probe (plan §8)

`probe.sh <worktree>` lists every tracked file outside `units.ron`, `upgrades.ron`, `docs/` and `DESIGN.md` that
names `burrow_scorpion`, `sky_bastion`, `defender_mode`, `Defender Mode`, `advanced_ballistics` or `seismic_spines`
(36 files). Sorted by what they are:

| World | Names | Effect of this plan |
|---|---|---|
| Golden replays (`golden_replay.ron`, `golden_replay_orders.ron`) | Neither unit, neither upgrade (squads `pulse_bot`, `rhino_beetle`, `psi_grey`, `railgun_crawler`; research `overclock_stim` only) | None: byte-identical (§6, P-12 holds as predicted) |
| Pinned checksums | No pinned world spawns either unit (`git grep` of pinned constants finds none beside the goldens and the `sim_map` mesh digests) | None |
| Matrix (`matchup_matrix.ron`) | Battle 21 (`21_lurker_vs_6_marines`, line 712): one `burrow_scorpion`, no research. No matrix battle spawns `sky_bastion` or researches either upgrade | Battle 21 may move with B-354 (as §8 predicts) |
| Scenario `showcase_effects.ron` | Loadout `showcase_siege_line` (`start_loadouts.ron`:23): two `burrow_scorpion`, burrowed by `EnterModes`; no research | **Not predicted by §8.** B-354 changes which raiders the burrowed spines strike. Tests that read it (`scenario_tests.rs` `the_showcase_effects_battle_anchors_burrows_and_fights` and its neighbour, `mode_switch_direction_tests.rs` `enter_modes_is_directional`) assert beats (splash fired, deaths on both sides, directional orders), not counts; the showcase capture's `effects` take (`assets/captures/showcase.ron`:221) times its `siege` scene on the raid ending inside 240 frames. WP3 reruns both tests and checks the take's scene notes (S-R2 does not cover a scenario) |
| Other scenarios (`default_battle`, `showcase`, `skirmish`) | Neither unit | None |
| Throughput bench (`throughput_scenarios.ron`:71) | 40 `sky_bastion` (fighter mode, no research) | D-3's helper runs on every range read (S-R5) |
| Horizon harness worlds | No Horizon test or harness source names either unit | None beyond battle 21 if a harness replays the matrix |
| Skirmish AI | No source issues `UnitOrder::Research` except the player HUD (`battle_hud/actions.rs`:215); no AI researches anything | None (plan §10 confirmed) |
| Other tests naming the units | `burrow_attack_tests`, `defender_zone_tests`, `weapon_catalog_rules_tests`, `catalog_reference_values_tests`, `research_unlocks_tests` (`DEFERRED_INERT`), `runtime_catalog_tests`, `abduct_tests`, `fungal_growth_tests`, `missile_mover_tests`, `psionic_storm_tests`, `spells_and_abilities_tests`; client media and effect-catalog tests | WP2/WP3 rerun the sim_core ones that spawn a burrowed Lurker or a Defender Mode Liberator; the media tests read no range |

## 2. Census of 5.0.14 upgrade effects naming `Weapon,`, `Abil,` or `Effect,`

`census.py` lists every `EffectArray` of every `CUpgrade` in every layer whose reference names a weapon, ability or
effect, omitting `Level`/`Icon` fields and the per-level attack and armour upgrades (221 rows, 40 upgrades). A
research is counted as offered in 5.0.14 multiplayer when a research ability's `InfoArray` names it in the last layer
that defines that entry and a command card shows the button. The rows below are those that change a range, a radius
or a count; the others (timings, cargo, rate, damage, filters) are outside this plan.

| 5.0.14 upgrade | Reference(s) (last layer) | Offered in 5.0.14? | Our row | Target's weapons (5.0.14 / ours) | Finding |
|---|---|---|---|---|---|
| `LiberatorAGRangeUpgrade` (Advanced Ballistics) | `Abil,LiberatorAGTarget,Range[0]` +3; `Weapon,LiberatorAGWeapon,Range` +3 (`balancemulti` :144–145) | Yes (Fusion Core, `balancemulti` AbilData:860–866) | `advanced_ballistics`, `effects: []` | 2 / 2 (rockets; Defender Mode cannon) | B-330: **the only shipped upgrade that names one weapon of a multi-weapon unit** (V-3) |
| `LurkerRange` (Seismic Spines) | `Weapon,LurkerMP,Range` +2; `Effect,LurkerMP,PeriodCount` +2 (`balancemulti` :229–230) | Yes (Lurker Den `Research2`, `balancemulti` AbilData:1191) | `seismic_spines`, `ModifyUnitStat` range +2 | 1 / 1 | B-353 (count); range already right |
| `ExtendedThermalLance` | `Weapon,ThermalLances,Range` +2 (index 0); `Weapon,ThermalLanceAir,Range` +2 (index 1); `Weapon,ThermalLances,MinScanRange` +2 (`balancemulti` :134–136) | Yes (Robotics Bay, `liberty` AbilData:2166) | `extended_thermal_lance`, `ModifyUnitStat` range +2 | 1 / 1: the multiplayer Colossus carries `ThermalLances` only (`liberty` UnitData:4099); `ThermalLanceAir` (`void` WeaponData:122) is on no unit of these layers | Range right; **scan +2 missing (B-356, V-4)** |
| `EvolveGroovedSpines` | `Weapon,NeedleSpines,MinScanRange` +1; `Weapon,NeedleSpines,Range` +1 (`balancemulti` :705–706) | Yes (Hydralisk Den `Research1`, `balancemulti` AbilData:464) | `grooved_spines`, `ModifyUnitStat` range +1 | 1 / 2 specs (`weapon` and `air_weapon`), both 5.0.14's one `NeedleSpines` | Range right; **scan +1 missing (B-356, V-4)** |
| `HiSecAutoTracking` | `Weapon,LongboltMissile,Range`, `TwinIbiksCannon`, `AutoTurret`, `PointDefenseLaser` +1 (`liberty` :1072–1075); `Effect,PointDefenseSearch,AreaArray[0].Radius` +1 (`void` :158) | Yes (Engineering Bay, `liberty` AbilData:1689) | `hi_sec_auto_tracking`, `ModifyUnitStat` +1 on `flak_array_dome`, `planetary_bulwark_dome` | 1 / 1 each (air weapon, range 7, scan 7; ground weapon, range 6, scan 6) | Right; no MinScanRange delta, so the scan rule matches. Auto-Turret and Point Defense Drone have no analogue (F-R5) |
| `PhoenixRangeUpgrade` (Anion Pulse-Crystals) | `Weapon,IonCannons,Range` +2 (`swarm` :88) | Yes (Fleet Beacon `Research3`, `swarm` AbilData:1049; button face `AnionPulseCrystals`, `void` UnitData:1435) | `anion_pulse_crystals`, `ModifyUnitStat` +2 on `flying_saucer` | 1 / 1 | Right. The older `AnionPulseCrystals` upgrade id (`void` :449) is researched by nothing |
| `PsionicAmplifiers` (Adept range +1) | `Weapon,Adept,Range` +1 (`balancemulti` :37) | **No**: `TwilightCouncilResearch` `Research6` exists (`balancemulti` AbilData:939) but no command card lays out its button (no `UnitData` layout names it) | none | — | F-R5 stands (no research in multiplayer) |
| `hydraliskspeed` | `Weapon,NeedleSpines,Range` +1 (`liberty` :1870), `MinScanRange` +1 (`balancemulti` :510) | **No**: `HydraliskDenResearch` `Research3` is emptied (`Upgrade=""`, `balancemulti` AbilData) | none | — | Not a difference |
| `RavagerRange` | `Abil,RavagerCorrosiveBile,Range[0]` +4 (`balancemulti` :207) | No research ability names it | none | — | F-R5 stands |
| `CycloneLockOnRangeUpgrade`, `MagFieldLaunchers`, `CycloneAirUpgrade` | Lock On `Range[0]` +3, `TyphoonMissilePod` +2 | `void` only / none | none | No Cyclone analogue | F-R5 |
| `TempestRangeUpgrade`, `IncreasedRange`, `VikingJotunBoosters`, `CarrierLeashRangeUpgrade`, `AnionPulseCrystals` | various | Not in the 5.0.14 multiplayer command cards | none | — | Not a difference |
| `EnhancedShockwaves` | `Effect,EMPSearch,AreaArray[0].Radius` +0.5 (`balancemulti` :163) | Yes (Ghost Academy `Research3`, `balancemulti` AbilData:375, UnitData:592) | none | Our Ghost analogue (`specter_android`) has no EMP | An effect radius, not a range; the missing EMP is outside this plan (no row filed: the ability, not the upgrade, is what is absent) |
| `RavenEnhancedMunitions` | `Effect,RavenShredderMissile…,AreaArray[n].Radius` (`balancemulti` :830–833) | Yes (Starport Tech Lab `Research17`) | none | Our Raven analogue has no Anti-Armor Missile | As above: outside this plan |

Conclusions:

- **V-3 holds.** Every shipped range row but `advanced_ballistics` targets an archetype whose 5.0.14 unit has one
  weapon for that upgrade, so the archetype-wide `ModifyUnitStat::weapon_range_delta` gives the game's result (D-8,
  F-R2 stand).
- **D-r1 holds.** The census finds no other researchable upgrade that adds or changes a search validator.
- **New: `MinScanRange` deltas are not reproduced (B-356, V-4).**

## 3. Verify items

| # | Item | Finding | Plan rule |
|---|---|---|---|
| V-1 | The Liberator's 5.0.14 radius (rule 2) | `Liberator` `Radius 0.75` (`void` UnitData:3327), `LiberatorAG` `Radius 0.75` (:3393); not overridden in `voidmulti`/`balancemulti`. `sky_bastion` `collision_radius: 0.75`. A Liberator cast from its researched 8 stands 8.75 from the point, inside the leash 9 by 0.25 | Rule 2 and P-4 stand |
| V-2 | `Defender Mode` is the only ability name of `sky_bastion` that could collide | `sky_bastion` has one ability, `name: "Defender Mode"`, `leave_name: Some("Fighter Mode")`. D-5's uniqueness test reads `name`; no second ability exists | D-5 stands; WP1 states whether `leave_name` takes part in the match (it should not: the leave order has no cast range) |
| V-3 | No other shipped upgrade names one weapon of a multi-weapon unit | Holds (§2) | D-8, F-R2 stand |
| V-4 | The scan rule of §2.2 rule 5 on `tripod_annihilator` and `thorn_viper` | **Fails.** `scan_extent` and `scan_candidates` scan to `max(scan_range, effective weapon range)`. 5.0.14 adds the delta to `MinScanRange` too: Colossus `MinScanRange 7.5`, `Range 7` (`balancemulti` WeaponData:226–228) → researched 9.5 / 9; Hydralisk `MinScanRange 5.5` (:143), `Range 5` (the `CWeapon` default, `core` WeaponData:12; no layer sets `NeedleSpines` `Range`) → 6.5 / 6. Ours: `tripod_annihilator` `scan_range 7.5`, range 7 → 9 / 9; `thorn_viper` `scan_range 5.5`, range 5 → 6 / 6. Each researched unit scans 0.5 short | **B-356**; F-R4 brought back (Amendment 1) |
| V-5 | When a persistent reads `PeriodCount` | No data field states it; `PeriodCount` is a plain `uint32` of `CEffectCreatePersistent` (sc2mapster field list). No editor or unit tester is available on this host, so the item stays unverified | D-6 and D-r2 keep their default (read at creation); S-R8 not triggered |

## 4. Numbers

- Bugs: B-330 restated, B-353, B-354 (this plan's reservation), B-356 (V-4). B-355 is the faction-construction
  plan's (Lurker Den price; on branch `faction-build` it is still written as B-353 and renumbers when it lands).
- No schema number (plan §6).

## 5. WP3: worlds that move (plan §8, Amendment 1 A1.2 item 2)

Branch `range-build` (built on `cloak-thor-build` 516c40b0), head of WP3. Method: the WP3 code is inert without its
data (a line without `count` runs every offset, a splash without `requires_weapon_range` checks nothing), so the
"before" arm runs the head binary on the catalog of the WP2 commit (`ec57b04d`, `units.ron` and `upgrades.ron`) and
the "after" arm on the head catalog. Outputs in `~/scratch/range-build/`.

- **Battle 21** (`21_lurker_vs_6_marines`, the shipped pipeline the matrix runs): `matchup_trace --battle
  21_lurker_vs_6_marines --seeds 24 --no-unit-csv --catalog-dir <arm>` on the 4 seeds of record and 24 more. `seeds.csv`
  and every per-seed `ticks.csv` are byte-identical before and after: no first differing tick. The Lurker survives on
  every seed; red survivors 0 / 1 / 2 on 9 / 13 / 6 of the 28 seeds (the seeds of record: 3203386110 tick 439 red 0,
  11 tick 500 red 1, 22 tick 401 red 0, 33 tick 500 red 2). The expectation `blue (1, 1), red (0, 2)` stands: no
  marine in this battle stands on the line beyond the weapon's range plus both radii when a search reaches it.
- **`showcase_effects`** (two `burrow_scorpion`, loadout `showcase_siege_line`), 1,200 ticks headless: a digest of every
  entity's id, position and life per tick is identical before and after on every tick; deaths per side 4 / 16 at
  tick 1,200 in both. The capture's `siege` take is unaffected. `scenario_tests`
  (`the_showcase_effects_battle_anchors_burrows_and_fights`) and `mode_switch_direction_tests` pass.
- **Goldens and pinned checksums:** `golden_replay_tests` and `checksum_state_tests` pass unchanged after WP1, WP2 and
  WP3 (S-R1 not triggered).

## 6. WP1–WP4: the build's decisions and pending runs

Branch `range-build`: WP1 `ad258b42`, WP2 `ec57b04d`, WP3 `81fdc548`, WP4 the bookkeeping commit. The plan's
`## As built` states each decision in full.

- **Copied weapons share a key.** A slot that defaults to `weapon` carries that weapon's key; uniqueness is proven over
  distinct weapons (`assign_weapon_keys`, `validate_weapon_keys` in `crates/sim_core/src/catalog/range_upgrades.rs`).
- **Grooved Spines: one row.** `thorn_viper`'s air spec is a copy of `weapon`, so one `ModifyWeapon(weapon: Primary,
  scan_range_delta: 1.0)` row reaches both specs of 5.0.14's `NeedleSpines`, not Amendment 1 A1.2's two.
- **Legacy `SiegeModeToggle`.** A `ModifyWeapon` whose target has a `SiegeModeToggle` ability is refused at load (its
  sieged weapon has no key). No shipped upgrade names such a target.
- **Before arm (§5).** WP3's code is inert without its data, so the head binary on WP2's catalog is the before world;
  battle 21 and `showcase_effects` are identical in both arms.
- **No schema number**; goldens and pinned checksums unchanged after every WP (S-R1, S-R6 not fired).
- **S-R5, first measurement (wall clock unreadable).** Unit `ss-range-bench`, `cargo bench -p sim_core --bench
  throughput`, base `516c40b0` against head `81fdc548`, three runs each at loads 50–185 on 16 cores (ms per run,
  runs 1..3): `64x64, 400` base 66/61/52 (median 61), head 59/63/57 (median 59, −3.3 %); the `sky_bastion` row
  (`64x64, 160 squad units | 80`: Salvo squads, 40 `sky_bastion` in fighter mode, 40 `flying_saucer`, 20
  `spore_matriarch` against 60 `vector_interceptor`, 250 warm ticks) base 226/237/231 (median 231), head
  203/232/233 (median 232, +0.4 %). The run-to-run spread (12–21 %) is far above the 2 % bar, so the method
  changed to callgrind instruction counts, following Q0213's precedent (cliff plan Amendment 2 follow-up).
- **S-R5, callgrind (fired).** Driver `~/scratch/range-build/cgdriver/make.sh`: each tree's own throughput bench,
  one row (`CG_ROW` = `400` or `squad`), its warm ticks, then 0 or 300 ticks; per-tick Ir = (Ir at 300 − Ir at
  0) / 300, one run per arm. Bar fixed before the run: head ≤ base × 1.02 per row. Checksums equal in both arms
  at both tick counts. Result (`~/scratch/range-build/cg.log`):

  | Row | Base Ir/tick | Head Ir/tick | Change | Bar |
  |---|---:|---:|---:|---|
  | `64x64, 400` | 84,119,589 | 86,534,136 | +2.87 % | FAIL |
  | `sky_bastion` (squad) | 22,319,794 | 22,954,828 | +2.85 % | FAIL |

  The profiles' per-function difference puts the cost in `WeaponResearch::weapon_deltas` (+1.31 M Ir per tick on
  the 400 row, +0.39 M on the squad row) and `range_and_scan` (+0.52 M, +0.10 M): the upgrade catalog's index is
  keyed by archetype slug (`BTreeMap<String, _>`), and every range read probed it and filtered by completed
  slugs.
- **S-R5's remedy: D-3's derived cache** (`61b067de`). `ResearchedRangeCache`
  (`crates/sim_core/src/world/range_research/cache.rs`) holds, per player, a table indexed by `UnitTypeId` of every
  weapon key a completed `ModifyWeapon` names, with its checked sums; it is rebuilt in `with_catalogs` (load) and
  `research_upgrade` (completion), is not hashed, and carries a `// PERFORMANCE RATIONALE:` block. A player with
  no research reads nothing; a cache built from a different completed-slug count than its player now has is not
  read (the reader sums uncached), and debug builds check every read against the uncached sum. Unit tests: the
  cache equals the uncached sum for every player, archetype and weapon key over the shipped catalog after each
  research, and through a mid-battle research; the guard. Goldens and pinned checksums unchanged.
- **S-R5, re-measurement (passes).** The same driver, rows and bar, base `516c40b0` against head `61b067de`
  (`~/scratch/range-build/RUN-cg2.sh`, log `cg2.log`); the base arm reproduced the first run's per-tick counts
  exactly, and checksums are equal in both arms at both tick counts:

  | Row | Base Ir/tick | Head Ir/tick | Change | Bar |
  |---|---:|---:|---:|---|
  | `64x64, 400` | 84,119,589 | 84,491,365 | +0.44 % | PASS |
  | `sky_bastion` (squad) | 22,319,794 | 22,343,913 | +0.11 % | PASS |
- **Pending:** `cargo gate quick` (`~/scratch/range-build/RUN-gate.sh`, log `gate-quick.log`) and the verifier's
  `cargo gate package`.

## 7. The merge onto the combined tree `137f1798` (plan Amendment 2)

Branch `range-on-combo`: `range-build` `b5b8519e` merged onto `137f1798` (schema 89), then two merge-only fixes of
the combined tree (plan Amendment 2). Outputs in `~/scratch/range-on-combo/`.

- **Fixtures and pins.** `git diff 137f1798 HEAD` touches no golden fixture and no pin test (only the matchup
  matrix's battle 21 comment from WP3). Debug, on the merged tree: `golden_replay_tests` (3 fixtures),
  `checksum_state_tests`, `determinism_lockstep_tests`, `horizon_pocket_tests`, `horizon_wp21_tests`,
  `horizon_wp23_tests`, `sim_fixtures --all-targets`, `sim_core --lib`, this plan's behaviour tests
  (`range_upgrade_tests`, `catalog_reference_values_tests`, `weapon_catalog_rules_tests`, `weapon_validation_tests`,
  `research_unlocks_tests`, `runtime_catalog_tests`) and every test file naming `SplashLine`,
  `requires_weapon_range`, `ModifyWeapon` or `ModifyAbilityRange`, with the B-348 and B-360 (`melee_structure_reach`,
  `unreachable_attack`), Nydus (`nydus`, `nydus_emergence`), faction (`faction_*`, `construction_lifecycle`,
  `coven_cross_faction`) and cliff (`cliff_traversal`, `splash_cliff`) behaviour tests: all green
  (`tests.log`, `fixtures.log`).
- **Battle 21.** `matchup_trace --battle 21_lurker_vs_6_marines --seeds 24 --no-unit-csv --catalog-dir <arm>`, the
  merged release binary, before arm `137f1798`'s `assets/catalog`, after arm the merged catalog (`b21/`): every file
  identical but the summary's catalog-path line. The seeds of record and the 28-seed split (red survivors 0 / 1 / 2 on
  9 / 13 / 6 seeds) equal §5's, so the expectation `blue (1, 1), red (0, 2)` stands at schema 89.
- **Clippy.** `cargo clippy --all-targets --locked --workspace -- -D warnings` is clean (`clippy.log`).
