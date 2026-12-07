# Evidence: the transport unload cadence (B-65, B-308, B-309)

Plan: [`docs/plans/2026-12-07-transport-unload-cadence.md`](../plans/2026-12-07-transport-unload-cadence.md). Measured on
branch `transport-build` from `main` `67c248e2` (checksum schema 79 before, 80 after), 2026-12-07, on the shared VM.
Scratch material lives under `~/scratch/transport-build/` (`bin-base/`, `bin-probe/`, `bin-final/` the
`matchup_trace` builds, `base-matrix/`, `probe-matrix/`, `final-matrix/`, `probe.py` the probe's edits,
`probe-base.txt` the static probe, `tables.log` the tick tables, `bench.log`; never committed).

## 1. Census and static probe (plan §2.3, §8)

The census is plan §2.3's; nothing in it changed on this base. `~/scratch/b65-plan/probe.sh` on `main` `67c248e2`:

```text
== carriers in the catalog (transport_capacity > 0)
assets/catalog/units.ron:1430:                transport_capacity: 8,
assets/catalog/units.ron:2630:                transport_capacity: 8,
== carrier slugs or transport orders in goldens, matrix, scenarios, benches, sandbox
2 crates/sim_core/benches/throughput.rs
1 crates/sim_core/tests/fixtures/golden_replay_orders.ron
1 crates/sim_core/tests/fixtures/golden_replay.ron
0 (every other golden, matrix, scenario, bench and sandbox file)
```

The three hits are the struct name `SquadLoad` and the fixtures' re-record comments about the `LoadUnit` tag. No
scripted world spawns a carrier or issues a transport order; only the client's card and right click do.

## 2. WP0: research (U-1 to U-3)

Read again: the SC2Mapster mirror (`Data/Abilities/Transport`, `Triggers/Events/Unit Loads-Unloads Cargo`,
`Data/Effects/Iterate Transport`, `Data/Validators/Unit Compare Cargo`) and the starcraft-fandom mirror (`Medivac
dropship`, `Warp prism`, `Overlord (StarCraft II)`, `Bunker`). Liquipedia was not fetched (owner's download rule).

- `UnloadPeriod` is "Rate at which several units are unloaded from the cargo"; `MaxUnloadRange` is "Range at which
  units can be unloaded from the cargo; also range of the Unload Target command"; the `Unload Target` and `Unload Unit`
  commands are marked "(Unsure)". The fandom page says the Medivac drops "units quickly one at a time" with "a delay
  between every dropped unit" (beta-era).
- Nothing read says whether a later Move ends an unload (U-1), whether Unload All At stops at its range or flies on,
  or from where the range is measured (U-2), or the order cargo leaves in and whether a transport gives up (U-3).

No source contradicts D-3, D-4 or D-5, so S-5 does not fire and the plan's defaults stand. The draft question of
plan §13 is handed to the orchestrator to file.

## 3. WP0: base records

On `main` `67c248e2`, `matchup_trace --all-battles` (release): 244 runs, 0 expectation failures;
`base-matrix/matrix.csv` md5 `636c24c49728d555d0626aae227a72ca` (the same file as the autocast build's base). The
golden checkpoints and pinned checksums of the base are the committed fixtures and constants.

## 4. WP1: no hashed state

WP1 changes the capability type, admission and the boarding reach only. `golden_replay_tests` (release) passes with
the fixtures unchanged at schema 79.

## 5. WP2: the trace-identity probe (plan §6, S-1, P-18)

The probe is the WP2 part 1 tree with `probe.py`'s scratch edits (applied, run, reverted; never committed):
`Entity::unload_cooldown` moved to the unhashed fields, the `UnloadAt` arm encoding nothing, schema 79.

| Check (probe, schema 79) | Result |
|---|---|
| `golden_replay_tests` (both fixtures), release | green: every checkpoint reproduces |
| `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `determinism_lockstep_tests`, release | green: every pinned checksum reproduces |
| `sim_fixtures` (sandbox constant and harness pins), release | green |
| Matrix, seeds of record, 244 runs | `probe-matrix/matrix.csv` and `matrix.md` byte-identical to the base (`cmp`) |

**S-1 does not fire.** At schema 80 the goldens (`golden_replay.ron` 20 checkpoints, `golden_replay_orders.ron` 60)
and the pins (`horizon_pocket_tests` 1, `horizon_wp21_tests` 8, `horizon_wp23_tests` 5,
`fixture_tests::DEFAULT_SANDBOX_CHECKSUM`) were re-recorded for the schema only; the goldens are green on native debug
and release and `wasm32-wasip1` (wasmtime) debug and release (S-6 does not fire).

Merging `main` `5acd3df4` (Horizon WP78, which restated six pins at schema 79: the pocket pin, and in `wp21` and
`wp23` the Solver and Horizon enemy-press and deep-queue pins) was checked the same way: under the probe the merged
tree reproduces each of WP78's restated values and every other pin's schema-79 value; the five distinct values were
then re-pinned for schema 80 (merge commit `02e839ac`).

After WP2's rules (the final simulation), the matrix at its seeds of record is again byte-identical to the base
(`final-matrix/`, `cmp`): no winner, survivor or end tick moved (P-18).

## 6. WP2: tick tables (P-1, P-4)

Shipped Medivac analogue spec read back: period 18 ticks, unload reach 3, radius 0.75 (reach of an `UnloadAt` 3.75).

P-1, a carrier at rest at (20.5, 20.5) with four passengers, `UnloadAll` at step 0:

| Step | Passenger | Landed | Gap to carrier |
|---:|---|---|---:|
| 0 | #2 | (20.5, 20.5) | 0 |
| 18 | #3 | (20.5, 19.5) | 1 |
| 36 | #4 | (21.5, 20.5) | 1 |
| 54 | #5 | (20.5, 21.5) | 1 |

P-4, a carrier at (12.5, 32.5) given `UnloadAt` (32.5, 32.5), 20 away; distance and speed when the step began:

| Step | Distance | In reach | Speed | Drop |
|---:|---:|---|---:|---|
| 125 | 3.819 | no | 0.1400 | — |
| 126 | 3.679 | yes | 0.1400 | #2 at (28.821, 32.5), below the carrier |
| 144 | 1.168 | yes | 0.1320 | #3 at (31.332, 32.5) |
| 162 | 0.000 | yes | 0.0042 | #4 at (32.5, 32.5) |
| 180 | 0.000 | yes | 0.0000 | #5 at (32.5, 31.5) |

The first three drops fall while the carrier moves, as plan §8 predicted (drops at 0 and 18 ticks in reach at speed,
"likely the one at 36"); it brakes from step 142 and rests on the point.

## 7. Properties

| Property | Test | Result |
|---|---|---|
| P-1 to P-9, P-12, P-17 | `unload_cadence_tests` (P-1 to P-6 under rotations 0, 1 and 7) | green; S-2, S-3, S-4 do not fire (no movement file changed) |
| P-5 | `transport::orders` unit tests `unload_spot_is_the_carriers_position_on_open_ground`, `unload_spot_is_the_nearest_legal_cell_centre` | green |
| P-10 | `load_orders_tests::boarding_reach_is_the_carriers_load_range`, `::cargo_count_and_size_are_checked` | green |
| P-11 | `transport_ownership_tests::carrier_death_mid_unload_kills_only_those_aboard` | green |
| P-13 | `catalog/transport_validation` unit tests | green |
| P-14 | `catalog_reference_values_tests::transports_follow_starcraft` | green |
| P-15 | `runtime_catalog_tests::an_edited_unload_period_changes_the_cadence` | green |
| P-16 | `checksum/encoding` (`the_schema_is_80`, `unload_at_encodes_its_tag_and_point`), `checksum_state_tests` | green |
| P-18 | §5 | byte identity |
| D-7 | `unload_cadence_tests::the_view_shows_the_unload_point_and_the_falling_slots` | green |
| C-1, C-2 | `battle_hud::card` (`a_carrier_offers_unload_only_with_passengers`), `battle_input::command_mode` (`unload_at_aims_at_the_ground_and_needs_a_carrier`) | green |
| C-3 | `battle_card_path_tests::load_and_unload_through_right_click_and_the_card` (GPU, radv) | green: two passengers land exactly one period apart |
| C-6 | `battle_pipeline::status` (`every_game_command_error_has_a_presentable_message`) | green |

## 8. Throughput (S-7)

`cargo bench -p sim_core --bench throughput` on the final tree, while other agents' builds shared the machine: every
row at or above the 25 ticks per second floor (lowest `showcase_canyon`, 400 units, 54); the `64x64, 400` row 75 ticks
per second, below `DESIGN.md` §5's 173 to 177. No benchmark scenario has a carrier and the per-tick addition is one
saturating decrement per entity; the run was not paired with a base run under the same load, so the gap is not
attributed here. S-7 (the floor) does not fire.
