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
