# Evidence: stopping to attack, `AllowedMovement Slowing` and `NoDeceleration` (B-178, B-181)

Plan: [`docs/plans/2026-12-03-slowing-and-no-deceleration.md`](../plans/2026-12-03-slowing-and-no-deceleration.md).
Measured on branch `slowing` from `main` `b773eaaf` (Horizon the shipped pipeline, checksum schema 71), 2026-12-03, on
the shared VM. Scratch material lives under `~/scratch/slowing/` (`bin-<label>/` tool binaries, `<label>-matrix/`,
`<label>-harness/`, `wp*-measure.csv`, `slowing_measure.rs`, the measurement example, never committed).

## 1. WP0: records and baseline

### 1.1 Seed sets, recorded before any run

| Set | Use | Seeds |
|---|---|---|
| Development, matrix | WP0 base, WP2 and WP3 comparisons | the matrix's seeds of record only (`3203386110`, 11, 22, 33; `matchup_trace --all-battles` with no `--seed`/`--seeds`), 62 battles, 244 runs |
| Development, harness | WP0 base, WP2 and WP3 comparisons | `movement_harness --from 1 --count 1000`, all 14 families, original labelling |
| Held-out, matrix (`SL-M`) | played once, WP4, arms base and candidate (Horizon only) | the 309th to 332nd positive integers that are not seeds of record: 312 to 335 (`--seed 312 … --seed 335`, 24 seeds × 62 battles) |
| Held-out, harness (`SL-H`) | played once, WP4, arms base and candidate | `movement_harness --from 9600001 --count 1000`, all 14 families, original labelling |

No other range is played. The sets the orchestrator named as read by earlier plans are neither played, traced nor
read here.

### 1.2 Sources repeated (plan §2.1 S6, S7)

`awk` over `~/scratch/combat_wp3_data/<layer>/WeaponData.xml` (SC2GameData `5444e12f13`, all eight layers), each
`NoDeceleration` or `AllowedMovement` line mapped to its `CWeapon` id; the output is
`~/scratch/slowing/wp0-census.txt`. It matches S6 and S7 line for line:

- `LegacyOptions NoDeceleration 1`: `FusionCutter` (`voidmulti`:103), `ParticleBeam` (`voidmulti`:195), `Spines`
  (`voidmulti`:218), `GlaiveWurm` (`liberty`:400), `VolatileBurst` (`liberty`:473, no later layer overrides it);
  not modelled: `VolatileBurstDummy` (`liberty`:42), `VolatileBurstBuilding` (`libertymulti`:55, `swarm`:211),
  `RepulsorCannon` (`swarm`:269), `Oracle` (`swarmmulti`:66, `void`:101), `ScourgeMPWeapon` (`void`:300),
  `OracleDisplayDummy` (`voidmulti`:185, `balancemulti`:170).
- `InterceptorLaunch` `AllowedMovement Slowing` at `liberty`:608; no later layer names `InterceptorLaunch`.

The forum thread naming the three editor values (S1, **verify**) was not fetched again; nothing in this plan depends
on the editor's wording, only on the data's values.

### 1.3 Golden replays and the sandbox

| Fixture | Units | Finite-deceleration attacker |
|---|---|---|
| `golden_replay.ron` | `pulse_bot`, `rhino_beetle`, `psi_grey`, `railgun_crawler`, two `foundry_core_dome` | none: expected not to move in WP2 and WP3 |
| `golden_replay_orders.ron` | `pulse_bot`, `flying_saucer` (`blue_spotter`), `rhino_beetle`, `psi_grey` | `flying_saucer` (deceleration 0.010192 < top speed 0.238, `Moving`): expected to move in WP2 if it attacks |
| `sim_fixtures` sandbox | no worker, air or Carrier analogue named in `crates/sim_fixtures/src/` | none |

### 1.4 Base: from order to first swing at 12 world units

`slowing_measure` (scratch example): for each shipped archetype with `deceleration < max_speed` and a weapon, per
plane its weapons reach, the unit at (8, 24) attacks a still, unarmed, holding target at (20, 24) on a flat
64 × 48 map. Ticks are the 0-based index of the step after which the state holds; the band is the weapon's reach
plus both radii (centre separation).

| Analogue | Plane | Enters band | First swing | Own speed at swing | Separation at swing | Band |
|---|---|---|---|---|---|---|
| `cloak_gunship` | Ground | 45 | 45 | 0.00791 | 7.1241 | 7.1250 |
| `flying_saucer` | Air | 46 | 46 | 0.00529 | 6.2487 | 6.2500 |
| `grav_harvester` | Ground | 89 | 89 | 0.00199 | 0.9493 | 0.9500 |
| `mothership_carrier` | Ground | 52 | no swing state (launches) | — | — | 9.6250 |
| `mothership_carrier` | Air | 49 | no swing state (launches) | — | — | 9.8750 |
| `nectar_worker` | Ground | 89 | 89 | 0.00199 | 0.9493 | 0.9500 |
| `prismatic_saucer` | Ground | 53 | 53 | 0.00371 | 7.3742 | 7.3750 |
| `prismatic_saucer` | Air | 51 | 51 | 0.00610 | 7.6249 | 7.6250 |
| `sky_bastion` | Air | 46 | 46 | 0.00004 | 6.3750 | 6.3750 |
| `sky_leviathan` | Air | 44 | 44 | 0.00218 | 7.2492 | 7.2500 |
| `sonic_bat` | Ground | 55 | 55 | 0.00759 | 3.8738 | 3.8750 |
| `sonic_bat` | Air | 54 | 54 | 0.00630 | 4.1237 | 4.1250 |
| `spore_matriarch` | Ground | 26 | 26 | 0.00136 | 11.3746 | 11.3750 |
| `vector_interceptor` | Air | 27 | none in 600 ticks | — | — | 10.3750 |
| `welder_drone` | Ground | 89 | 89 | 0.00199 | 0.9493 | 0.9500 |

The anticipating brake of B-39 is visible in every row: each unit reaches its band's edge at a crawl (0.00004 to
0.00791 per tick against top speeds of 0.105 to 0.238) and its swing starts on the tick it enters.
`vector_interceptor`'s air weapon never swings at this scratch target; the row is recorded as measured, and the
candidates are compared with it as they are.

### 1.5 Base: matrix and harness

- Matrix, seeds of record: 244 runs, 0 expectation failures; `~/scratch/slowing/base-matrix/matrix.csv`.
- Harness, development range: 14 families × 1000 seeds, `~/scratch/slowing/base-harness/<family>.csv`.

## 2. WP2: stopping to attack inside the band, and `NoDeceleration`

Tree: WP2's commit (on WP1 `2e665077`). Tools rebuilt from it into `~/scratch/slowing/bin-wp2/`.

### 2.1 From order to first swing at 12 world units (§1.4's measurement)

| Analogue | Plane | Enters band (base → WP2) | First swing | Own speed at swing | Separation at swing | Band |
|---|---|---|---|---|---|---|
| `cloak_gunship` | Ground | 45 → 38 | 45 → 38 | 0.15400 | 7.0810 | 7.1250 |
| `flying_saucer` | Air | 46 → 35 | 46 → 35 | 0.23800 | 6.0930 | 6.2500 |
| `grav_harvester` | Ground | 89 → 79 | 89 → 79 | 0.15750 | 0.9036 | 0.9500 |
| `mothership_carrier` | Ground | 52 → 37 | (launches) | — | — | 9.6250 |
| `mothership_carrier` | Air | 49 → 35 | (launches) | — | — | 9.8750 |
| `nectar_worker` | Ground | 89 → 79 | 89 → 79 | 0.15750 | 0.9036 | 0.9500 |
| `prismatic_saucer` | Ground | 53 → 41 | 53 → 41 | 0.15400 | 7.3464 | 7.3750 |
| `prismatic_saucer` | Air | 51 → 40 | 51 → 40 | 0.15400 | 7.5004 | 7.6250 |
| `sky_bastion` | Air | 46 → 37 | 46 → 37 | 0.18880 | 6.3559 | 6.3750 |
| `sky_leviathan` | Air | 44 → 34 | 44 → 34 | 0.18880 | 7.1923 | 7.2500 |
| `sonic_bat` | Ground | 55 → 45 | 55 → 45 | 0.22400 | 3.8710 | 3.8750 |
| `sonic_bat` | Air | 54 → 44 | 54 → 44 | 0.22400 | 4.0950 | 4.1250 |
| `spore_matriarch` | Ground | 26 → 18 | 26 → 18 | 0.06331 | 11.3669 | 11.3750 |
| `vector_interceptor` | Air | 27 → 19 | none → 23 | 0.12107 | 9.7506 | 10.3750 |
| `welder_drone` | Ground | 89 → 79 | 89 → 79 | 0.15750 | 0.9036 | 0.9500 |

Each unit now reaches its band at its top speed (the swing's own speed is the chase's step), about `v ÷ (2d)` ticks
sooner, as §7 expected: 10 ticks for the workers and the Mutalisk analogue (`sonic_bat`). The swing still starts on the
entry tick for every analogue except `vector_interceptor`, whose air weapon now swings at all (it never did on the
base; its unit now stands inside its band). The glide after entry is cut by the wind-up's hold in WP2 for every
`Slowing` weapon (WP3 lets it run); `NoDeceleration` halts the workers and `sonic_bat`.

### 2.2 Matrix, seeds of record (244 runs)

0 expectation failures (base 0). Moved runs, all on worlds with a finite-deceleration attacker; every ground-only
battle is byte-identical (S-6 holds):

| Battle | Seed | Winner | Change |
|---|---|---|---|
| `34_20_hydras_vs_12_mutas` | 11 | blue → blue | end 206 → 191, blue survivors 19 → 18 |
| `34_20_hydras_vs_12_mutas` | 22 | blue → blue | end 206 → 196, blue survivors 19 → 20 |
| `34_20_hydras_vs_12_mutas` | 33 | blue → blue | end 201 → 202, blue survivors 18 → 19 |
| `22a_reaper_vs_2_workers` | all four | unchanged | `blocked_attacker_ticks` lower (51 → 42, 49 → 38, 38 → 28, 50 → 34); seed 22: the attacking workers nudged 4 unit-ticks, at most 0.0089 |
| `35_12_vikings_vs_6_colossi` | 3203386110, 22, 33 | unchanged | `blocked_attacker_ticks` 84 → 81, 215 → 207, 181 → 180; seed 33: one attacking Viking nudged once, 0.0042 |

Hard checks: `hold_moved_clean_ticks` (H-1, holding units) 0 on both sides of every run, as on the base (S-1);
`attack_left_band_ticks` 0 everywhere (S-3); the nudges above are of attacking units within their band, which the
owner's rule allows. No winner changed (S-7), no stall (S-4: no run's shots or blocked ticks grew where its winner
held; `blocked_attacker_ticks` fell in every moved run).

### 2.3 Harness, development range

All 14 families × 1000 seeds byte-identical to the base CSVs. Every scene family uses scratch archetypes whose
deceleration is instant, and the mirror family's armies stop at once too, so nothing in them moves (P-4, S-6).

### 2.4 Goldens and the sandbox

`golden_replay`, `golden_replay_orders` and `DEFAULT_SANDBOX_CHECKSUM` reproduce WP1's values: the orders fixture's
`flying_saucer` spotter never stops to attack in it. Not re-recorded.

### 2.5 Cost (C-0)

Callgrind `Ir` of `ticks = 300` minus `ticks = 0` (scratch copy of the throughput benchmark reading a one-row table,
`slowing_c0.rs`), projected as `P = Q ÷ I` with the Horizon evidence's calibrated `Q`:

| Row | `I` base (M/tick) | `I` WP2 | Change | `Q` (G/s) | `P` WP2 (≥ 55) |
|---|---:|---:|---:|---:|---:|
| `64x64, 400` | 83.078 | 82.481 | −0.7 % | 5.839 | 70.8 |
| `hangar, 200` | 16.659 | 17.335 | +4.1 % (the Carrier's fight moved) | 5.792 | 334.1 |

S-8 holds. Measured on the WP2 tree before §2.6's animation condition in `coast`, which adds one comparison
per coasting unit; the benchmark's armies are instant-deceleration units, which never glide.

### 2.6 Found while building: the walk animation still ends momentum

Reading only `own_velocity` in `coast` (the plan's D-2 "instead of the animation proxy") glided units that a phase
outside movement had stopped: a worker entering the extractor it gathers in (`hidden_harvester_tests` P-7: it came out
0.018 from where it went in) and workers trained at a hall that glided onto a resource node
(`resource_footprint_tests::nothing_spawns_on_a_node`). Those phases end a unit's walk by its animation (task arrival
and end set `Idle`, a housed worker `Cast`) and live outside this plan's files (§11). `coast` therefore glides only a
unit whose animation is still `Walk`, along its own motion (not its achieved velocity, so P-10 holds); the stop inside
the band (`stop_to_attack`) does not read the animation. Recorded in the plan's As built.

`hangar_tests::the_hangar_is_data_changed_without_recompiling` asserted exactly 4 launches in 600 ticks with
`max_count: 4`; the Carrier now chases back into its band at speed after its fleeing target, so its 4 members launch
again (14 launches, 0 builds). Restated as "nothing is built, at least 4 launches", with a comment citing D-2.

## 3. WP3: `Slowing` glides through the wind-up, `Stopped` waits for rest

Tree: WP3's commit (on WP2). Tools in `~/scratch/slowing/bin-wp3/`.

### 3.1 From order to first swing (§1.4's measurement)

Identical to §2.1 on every row: every measured analogue's weapon is `Slowing` or `Moving` (or the Carrier's launch,
now `Slowing`), so each still starts on its entry tick. WP3 changes what follows the start: a `Slowing` unit without
`NoDeceleration` glides through its wind-up (pinned by P-5 on a scratch unit), where WP2 held it. No shipped weapon is
`Stopped` on a finite-deceleration unit, so D-6's wait is pinned by the constructed tests only (P-6, P-8, P-12 and
the `combat` unit tests).

### 3.2 Matrix, seeds of record

0 expectation failures. Against WP2 only `35_12_vikings_vs_6_colossi` moved (all four seeds): the Viking analogue's
`Slowing` wind-up now glides. Against the base, the moved runs are those of §2.2 plus:

| Battle | Seed | Winner | Change (base → WP3) |
|---|---|---|---|
| `35_12_vikings_vs_6_colossi` | 22 | unchanged | blue shots 86 → 89, blocked ticks 215 → 199; one attacking Viking nudged once, 0.076 (within its band) |
| `35_12_vikings_vs_6_colossi` | 33 | unchanged | attacking Vikings nudged 2 unit-ticks, at most 0.0058 |

Hard checks: `hold_moved_clean_ticks` totals 72 over the matrix on the base, WP2 and WP3 alike, all in
`37a_abduct_sieged_tank` (the abducted tank, unchanged by this plan; S-1 holds); `attack_left_band_ticks` 0 in every
run (S-3); no winner changed (S-7); no stall (S-4).

### 3.3 Harness, development range

All 14 families × 1000 seeds byte-identical to the base CSVs (as in WP2).

### 3.4 Goldens and the sandbox

Unchanged (WP1's values reproduce). Not re-recorded.

### 3.5 Cost (C-0)

| Row | `I` base (M/tick) | `I` WP3 | Change | `Q` (G/s) | `P` WP3 (≥ 55) |
|---|---:|---:|---:|---:|---:|
| `64x64, 400` | 83.078 | 82.469 | −0.7 % | 5.839 | 70.8 |
| `hangar, 200` | 16.659 | 17.335 | +4.1 % | 5.792 | 334.1 |

Instruction delta WP3 against WP2: −0.012 M/tick and −0.0004 M/tick, within noise. S-8 holds.

## 4. WP4: the held-out sets, played once

Arms: base (`main` `b773eaaf`, `bin-base/`) and candidate (WP3 `bf931502`, `bin-wp3/`), both under Horizon. Played
once each, exactly as registered in §1.1, after every development measurement above.

### 4.1 SL-M, matrix seeds 312 to 335 (61 battles × 24 seeds, 1,464 runs per arm)

| Measure | Base | Candidate |
|---|---:|---:|
| Expectation failures | 11 | 11, the same runs (`16b_muta_vs_2_marines` 322, 328, 332, 335; `32_30_marines_vs_15_banelings` 326; `40_sieged_tanks_above_a_ramp` 317, 320, 327, 331, 332, 333) |
| Runs moved | — | 71: `22a_reaper_vs_2_workers` 24, `34_20_hydras_vs_12_mutas` 24, `35_12_vikings_vs_6_colossi` 23 |
| Winner changes | — | 0 |
| `hold_moved_clean_ticks` (blue + red) | 0 + 432 | 0 + 432 |
| `attack_left_band_ticks` | 0 | 0 |

Every moved run fields a finite-deceleration attacker; no ground-only battle moved (S-6). `blocked_attacker_ticks` fell
in all 24 `22a` runs (for example 57 → 48, 46 → 27) and in 18 of 24 `34` runs (for example 609 → 341); `34`'s end
ticks moved by −19 to +14 and its blue survivors by ±1 or 2, blue winning every run in both arms. `35` moved red
survivors by one in four runs (both directions) with no winner. The 432 holding unit-ticks are the base's own, in the
same runs, unchanged by this plan.

### 4.2 SL-H, harness seeds 9,600,001 to 9,601,000 (14 families)

All 14 families byte-identical between the arms, as on the development range.

### 4.3 Verdict

The held-out sets reproduce the development findings: only worlds with a finite-deceleration attacker move, no winner
changes, the owner's contact checks are unchanged, and no stop rule fires.
