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

## 9. Amendment 1 (B-314, B-309's Command Center, Planetary Fortress and Overlord transports)

Built on branch `transport2-build` from `main` `91da0237`; `main` `712b7149` (B-68) merged before the records. Scratch
material lives under `~/scratch/transport2/` (`mt-base` and `mt-probe` the `matchup_trace` builds, `base-matrix/`,
`probe-matrix/`, `probe-src/` the probe tree) and `~/scratch/transport2-build/` (test logs); never committed.

### 9.1 WP-A0: research and base records

The research step settled none of Q-A's items (U-4 to U-9): no source in the 5.0.14 chain or the mirrors states what
ends a self-targeted Unload All, how a queued order behaves behind it, slot reuse, Load SCVs' choice, a death with no
room, or the period-0 unload. The orchestrator filed Q-A as [Q0195](../questions/open/0195-transport-engine-details-u4-u9.md);
the build follows its defaults (S-A9 does not fire). The local 5.0.14 copy (`~/scratch/combat_wp3_data/`) gave the
rows of the two new archetypes: `OverlordTransport` (`liberty` UnitData:906–972; `voidmulti` :2767–2777, `Speed` 0.914,
`Deceleration` 1.625) and `TransportOverlordCocoon` (`liberty` :1695–1742: `Biological` only, `TurningRate` 719.4726,
`Radius` 0.625, `Sight` 5, `AttackTargetPriority` 10).

Base on `main` `91da0237`, built from a separate checkout: `matchup_trace --all-battles` (release), 244 runs, 0
expectation failures; `base-matrix/matrix.csv` md5 `2402acbb0e50e16e727d5cac2e65228b`. The golden checkpoints and
pinned checksums of the base are the committed fixtures and constants.

### 9.2 The trace-identity probe (A1.8, S-A1, P-A23)

The probe is the amendment's whole simulation (WP-A1 to WP-A3, tree of `de6af1ed`) with the new state left
unencoded (`Entity::boarding_seq` and `Entity::unload_here` unhashed, `SimWorld::next_boarding_seq` not in the
clock section) at schema 80; only the `LoadAll` tag is encoded, which no shipped world issues.

| Check (probe, schema 80) | Result |
|---|---|
| `golden_replay_tests` (both fixtures), release | green: every checkpoint reproduces |
| `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `determinism_lockstep_tests`, release | green: every pinned checksum reproduces |
| `sim_fixtures` `fixture_tests` (sandbox constant), release | green |
| Matrix, seeds of record, 244 runs | `probe-matrix/matrix.csv` and `matrix.md` byte-identical to the base (`cmp`), md5 `2402acbb0e50e16e727d5cac2e65228b` |

**S-A1 does not fire.** No world moved, so nothing is restated under Q0190 (a). At schema 81 (`8db743f0`) the goldens
(`golden_replay.ron` 20 checkpoints, `golden_replay_orders.ron` 60) and the pins (`horizon_pocket_tests` 1,
`horizon_wp21_tests` 8, `horizon_wp23_tests` 5, `fixture_tests::DEFAULT_SANDBOX_CHECKSUM`) were re-recorded for the
schema only; the goldens are green on native debug and release and `wasm32-wasip1` (wasmtime) debug and release
(S-A6 does not fire). The client changes (WP-A4) touch no simulation state, so the probe's matrix is the final tree's
(P-A23).

### 9.3 Properties

| Property | Test | Result |
|---|---|---|
| P-A1, P-A2 | `unload_cadence_tests::passengers_leave_in_load_order`, `::same_tick_boardings_keep_their_commit_order` | green; drops at T, T + 18, T + 36 (S-A2 does not fire) |
| P-A3, P-A4 | `::a_move_does_not_cancel_unloading_here`, `::a_queued_move_starts_at_once_and_the_drops_continue` | green: drops at 0, 18, 36, 54 while the carrier accelerates, never slowing |
| P-A5 | `::a_move_still_cancels_unload_at` | green |
| P-A6 | `::what_ends_unloading_here` | green |
| P-A7 | `::a_flying_carrier_unloading_here_never_gives_up`; `load_orders_tests::a_carrier_over_nowhere_keeps_its_passengers_and_reports_it` | green |
| P-A8 | `::re_issuing_does_not_beat_the_period` | green |
| P-A9 | `::passengers_land_nearest_the_carrier`, `transport::orders` unit tests | green |
| P-A10, P-A11, P-A12, P-A13, P-A14, P-A15, P-A16, P-A17 | `structure_transport_tests` (new) | green |
| P-A18 | `catalog_reference_values_tests::transports_follow_starcraft` (five rows), `::neosteel_armor_adds_command_center_slots` | green |
| P-A19 | `runtime_catalog_tests::an_edited_command_center_capacity_applies` | green |
| P-A20 | `catalog::transport_validation` unit tests | green |
| P-A21 | `checksum::encoding` (`the_schema_is_81`, `load_all_encodes_its_tag`), `checksum_state_tests` | green |
| P-A22 | every scenario of P-A1 to P-A16 under rotations 0, 1 and 7 | one checksum each |
| P-A23 | §9.2 | byte identity |
| C-A1 | `battle_hud::card::a_command_hall_offers_load_all_and_a_direct_unload_all`, `::a_carrier_offers_unload_only_with_passengers` | green |
| C-A2 | `battle_input::context_order::a_worker_never_boards_its_town_hall_by_a_right_click` | green |
| C-A3 | `unload_cadence_tests::the_view_shows_a_carrier_still_unloading` | green |
| C-A4 | `battle_card_path_tests::a_town_hall_loads_and_unloads_its_workers_by_card`, `::a_carrier_unloading_on_itself_keeps_dropping_on_the_move` | green |
| C-A6 | `battle_pipeline::status::every_game_command_error_has_a_presentable_message` | green |

P-A17's morph takes 375 updates, the admitting one counted, as `ticks 375.0` states. No row requires the Overlord
analogue (`grep requires_structures` names structures only), so `meets_requirement`'s forward morphs change nothing.
