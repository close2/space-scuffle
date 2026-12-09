# Evidence: Defender Mode, Assault Mode and directional mode switches (B-27, B-46, B-95)

Plan: [`docs/plans/2026-12-08-liberator-defender-viking-landing.md`](../plans/2026-12-08-liberator-defender-viking-landing.md).
Built on branch `liberator-build` from `main` `efcb0728` (checksum schema 80 before, 81 after, provisional), 2026-12-08,
on the shared VM. Scratch material lives under `~/scratch/liberator-build/` (`base-tree/` the exported base,
`bin-base/` and `bin-probe/` the tool binaries, `base-matrix/`, `probe-matrix/`, `base-harness/`, `probe-harness/`,
`probe.py` the probe's edits, `probe.sh`, `records.sh`, the logs; never committed). A detached checkout of the WP1
commits (`.claude/worktrees/liberator-build-t`, target `cargo-target/liberator-build-t`) ran the WP1 tests and the
probe while WP2 was written.

## 1. WP0: records and base

- Register rows: B-27, B-46 and B-95 point to the plan. The plan's provisional rows B-311 to B-314 were taken on
  `main`, and B-328 and B-329 are Horizon Amendment 32's (branch `a32-plan`, in flight), so this plan registers
  **B-330** (Advanced Ballistics, open), **B-331** (the Viking analogue's transformation timing, minor deviation),
  **B-332** (the zone's containment test and immediate morph back, minor deviation) and **B-333** (Abduct's Viking
  orders, open).
- Shipped use (§3), confirmed on `efcb0728`: no scenario, golden script or matrix battle orders a switch of either
  unit. `matchup_matrix.ron` has three `vector_interceptor` battles (attack orders only); the throughput bench's
  salvo row attack-moves `sky_bastion` and `vector_interceptor`; `showcase_effects.ron`'s `EnterModes(player_slot:
  0)` reaches `railgun_crawler` and `burrow_scorpion` only (loadout `showcase_siege_line`).
- Base records, release tools built from the exported base tree: matrix at the seeds of record
  (`matchup_trace --all-battles`, 244 runs, 0 expectation failures, `base-matrix/matrix.csv` md5
  `2402acbb0e50e16e727d5cac2e65228b`); harness `movement_harness --from 1 --count 1000`, all 14 families
  (`base-harness/<family>.csv`).

## 2. WP1: the trace-identity probe (plan §6, S-1, P-8)

The probe is the WP1 tree (`479ac4c0`) with `probe.py`'s scratch edits (applied, run, reverted; never committed):
`Entity::mode_zone` moved to the unhashed fields, `SwitchMode` encoded as the `CastAbility` it replaced (tag 11, the
ability, the point, no unit), schema 80.

| Check (probe, schema 80) | Result |
|---|---|
| `golden_replay_tests` (both fixtures), release | green: every checkpoint reproduces |
| `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `determinism_lockstep_tests`, `movement_contact_tests`, release | green: every pinned checksum reproduces |
| `sim_fixtures` (the sandbox constant and the harness pins), release | green |
| Matrix, seeds of record, 244 runs | `probe-matrix/matrix.csv` and `matrix.md` byte-identical to the base (`cmp`) |
| Harness, seeds 1 to 1,000, 14 families | all 14 CSVs byte-identical to the base (`cmp`) |

**S-1 does not fire.** At schema 81 the goldens (`golden_replay.ron` 20 checkpoints, `golden_replay_orders.ron` 60)
and the pins (`horizon_pocket_tests` 1, `horizon_wp21_tests` 8, `horizon_wp23_tests` 5,
`fixture_tests::DEFAULT_SANDBOX_CHECKSUM`) were re-recorded for the schema only (`a7725176`), green on native release.

## 3. WP1 and WP2: properties

| Property | Test | Result |
|---|---|---|
| P-1 | `mode_switch_direction_tests::a_second_queued_enter_is_refused` (rotations 0, 1, 7) | green |
| P-2 | `…::enter_then_leave_runs_both` | green |
| P-3 | `…::a_satisfied_switch_changes_nothing` | green |
| P-4 | `…::enter_during_leave_waits_and_enters` | green |
| P-5 | `…::cast_ability_refuses_mode_toggles` | green |
| P-6 | `…::enter_modes_is_directional`; `scenario_tests` (the showcase's switches are `SwitchMode` `Enter`) | green |
| P-7 | `checksum::encoding` tests `the_schema_is_81`, `a_mode_switch_encodes_its_direction_and_point`, `an_entity_hashes_its_mode_zone` | green |
| P-8 | §2 | S-1 does not fire |
| P-9 to P-18 | `defender_zone_tests` (11 tests; P-12, P-17, P-18 under rotations 0, 1 and 7) | green |
| P-19 | `catalog_reference_values_tests::defender_mode_follows_starcraft` | green |
| P-20 | `runtime_catalog_tests::an_edited_zone_radius_changes_targets` | green |
| P-21 | `catalog::modes::tests::each_zone_rule_refuses_its_broken_row`, `…::a_cast_range_needs_a_zone` | green |

## 4. WP3: the stance view (D-7, P-22, P-23)

Built at `eaf4159a` on the tree that had merged `main` `73cd343b` (B-68, Amendment 33's records); no Horizon merge
landed on `main` before or after WP3 (checked with `git log origin/main` both times). 82 readers outside test code
were classified by D-7's rule; the per-line list (file, line, class, source) is
`~/scratch/liberator-build/wp3/readers.tsv`. By file:

| File | Stance readers (`Entity::locomotion`) | Abstract readers (`default_locomotion()`) | Both |
|---|---:|---:|---:|
| `crates/client/src/battle_input/context_order.rs` | 1 |  |  |
| `crates/client/src/battle_pipeline/commands.rs` | 2 |  |  |
| `crates/client/src/lab_ui.rs` |  | 1 |  |
| `crates/client/src/terrain/mesher.rs` |  | 2 |  |
| `crates/client_diagnostics/src/runtime_capture/driver.rs` | 1 |  |  |
| `crates/client_diagnostics/src/runtime_capture/transport.rs` | 1 |  |  |
| `crates/sim_core/src/catalog/hangar_validation.rs` |  | 2 |  |
| `crates/sim_core/src/catalog/strike_validation.rs` |  | 2 |  |
| `crates/sim_core/src/catalog/transport_validation.rs` |  | 1 |  |
| `crates/sim_core/src/combat.rs` | 2 |  |  |
| `crates/sim_core/src/combat_resolution.rs` | 5 |  |  |
| `crates/sim_core/src/combat_resolution/bounce.rs` | 1 |  |  |
| `crates/sim_core/src/creep/effects.rs` | 1 |  |  |
| `crates/sim_core/src/economy/mod.rs` | 1 |  |  |
| `crates/sim_core/src/effects/filter.rs` | 1 |  |  |
| `crates/sim_core/src/entity.rs` | 1 | 3 |  |
| `crates/sim_core/src/movement/frontier.rs` | 1 |  |  |
| `crates/sim_core/src/movement/locomotion.rs` | 1 |  |  |
| `crates/sim_core/src/movement/mod.rs` | 3 |  |  |
| `crates/sim_core/src/movement/strafe.rs` | 1 |  |  |
| `crates/sim_core/src/production/construction.rs` | 2 |  |  |
| `crates/sim_core/src/production/exits.rs` | 1 | 2 |  |
| `crates/sim_core/src/production/lifecycle.rs` | 1 |  |  |
| `crates/sim_core/src/target_acquisition.rs` | 7 |  |  |
| `crates/sim_core/src/transport/orders.rs` | 6 |  |  |
| `crates/sim_core/src/world.rs` | 1 |  |  |
| `crates/sim_core/src/world/attack_dash.rs` | 2 |  |  |
| `crates/sim_core/src/world/commands.rs` | 1 |  |  |
| `crates/sim_core/src/world/snapshot.rs` | 2 |  |  |
| `crates/sim_core/src/world/upgrade_stats.rs` |  |  | 1 |
| `crates/sim_core/src/world/vision.rs` | 2 |  |  |
| `crates/sim_fixtures/src/harness/metrics.rs` |  | 2 |  |
| `crates/sim_fixtures/src/harness/metrics/known.rs` |  | 1 |  |
| `crates/sim_fixtures/src/harness/mirror.rs` | 1 | 1 |  |
| `crates/sim_fixtures/src/trace/contact_checks.rs` | 5 |  |  |
| `crates/sim_fixtures/src/trace/mod.rs` | 4 |  | 1 |
| `crates/sim_fixtures/src/trace/route_clearance.rs` | 3 |  |  |
| `crates/sim_fixtures/src/trace/route_overlap.rs` | 2 |  |  |

The abstract readers are catalog validation (hangar, strike, transport), production exits (the footprint a
trained unit needs), the client's terrain mesher and lab, and the harness's per-archetype metrics; every other
reader asks about a unit now and reads its stance. Test code finds archetypes by `default_locomotion` (the field)
and needed no classification. After WP3 the release goldens, the pins and the sandbox constant reproduced unchanged;
P-23 is `entity::locomotion_tests::a_unit_moves_as_its_stance`. The matrix, harness and bench comparisons (S-2,
S-6) are §6.

## 5. WP4 and WP5: properties

| Property | Test | Result |
|---|---|---|
| P-24 | `landing_tests::lands_where_it_stands` (rotations 0, 1, 7) | green |
| P-25 | `…::glides_to_the_nearest_site`, `…::refuses_without_a_site` | green |
| P-26 | `…::the_plane_changes_at_the_stats_end` | green |
| P-27 | `…::the_landed_stance_is_ground_everywhere` (walk at 0.126, an air-only weapon does not hit it, a ground-only weapon does, drawn at ground height) | green |
| P-28 | `…::the_walker_has_the_gatling` | green |
| P-29 | `…::lifts_where_it_stands` | green |
| P-30 | `catalog_reference_values_tests::assault_mode_follows_starcraft` | green |
| P-31 | `runtime_catalog_tests::an_edited_landed_speed_changes_the_walk` (ten ticks walk 1.26, edited 2.0) | green |
| P-32 | rotations 0, 1 and 7 in P-24, P-25 and P-29 | green |
| C-1 | `battle_hud::card::tests::a_landing_mode_shows_assault_in_the_air_and_fighter_on_the_ground` | green |
| C-5 | `world::snapshot::tests::a_landing_unit_descends_through_its_glide_window`; P-27's drawn height | green |
| C-7 | `battle_hud::card::tests::a_warm_card_with_mode_entries_allocates_no_new_text` | green |

At `13939045`: `cargo test -p sim_core --release` (154 binaries) green; `cargo test -p client --lib` (745) green;
`cargo clippy --workspace --all-targets -D warnings` clean. One failure on the way was a test's own error: P-27
first compared hit points only, and the scratch lander's shields took the hit.

## 6. Measured runs (S-2, S-6, P-33)

`~/scratch/liberator-build/RUN.sh` ran with the gate lock held, 2026-12-09 07:56 to 08:30, on release tools built from
the exported trees of the base `3f95c0c5` (after WP1, WP2 and the Defender parts of WP5, before WP3) and the final
tree `c678a4b1` (WP3 to WP6). An earlier attempt at 06:11 died when its systemd scope stopped.

| Check | Result |
|---|---|
| S-2 (WP3 and WP4): matrix at the seeds of record (`matchup_trace --all-battles`, 244 runs, 0 expectation failures) | `matrix.csv` and `matrix.md` byte-identical to the base (`cmp`); `matrix.csv` also identical to the WP0 base `efcb0728` (md5 `2402acbb0e50e16e727d5cac2e65228b`) |
| S-2: harness, seeds 1 to 1,000, 14 families | all 14 CSVs byte-identical to the base and to the WP0 base |
| P-33: the matrix's three Viking analogue battles (`12c_viking_vs_colossus`, `19_viking_vs_brood_lord`, `35_12_vikings_vs_6_colossi`) | identical winners, survivors and end ticks (inside the byte-identical matrix) |
| S-6: release benchmark rows, instructions per tick | not measured by RUN.sh: the per-row bench build found no binary, so every row read "missing". Re-run with callgrind per row (`RUN2.sh`, below) |

**S-2 does not fire; P-33 holds.**

### 6.1 The merge with `main` (schema 83, tag 31)

`main` took schema 81 (transport Amendment 1, `LoadAll` tag 30) and 82 (the Baneling switch, `eeee930e`). The merge
`ade1e013` renumbers this plan to **schema 83** and **`SwitchMode` tag 31**. The Baneling switch's new readers
(the acquisition exclusion of an answering unit and of a candidate) read the stance (`weapon_in_stance`,
`Entity::locomotion`); `main`'s new test finders read `default_locomotion`.

Trace-identity probe on the merged tree (`probe83.py`: `Entity::mode_zone` unhashed, `SwitchMode` encoded as the
`CastAbility` it replaced, schema 82): `golden_replay_tests` (both fixtures), `horizon_pocket_tests`,
`horizon_wp21_tests`, `horizon_wp23_tests`, `determinism_lockstep_tests`, `movement_contact_tests` and `sim_fixtures`
(the sandbox constant, the harness pins), release, all green against `main`'s schema-82 values. **S-1 does not
fire.** Goldens (20 and 60 checkpoints) and pins (pocket 1, WP21 8, WP23 5, sandbox 1) were then re-recorded at 83
for the schema only.

### 6.2 S-6

`~/scratch/liberator-build/RUN2.sh cb3cf04a` ran under the gate lock as a systemd unit on 2026-12-09, finishing at about
10:09. It counts callgrind instructions for every row of the release benchmark table, at ticks 100 and at ticks 0,
and reports (Ir100 − Ir0) / 100, so setup cost cancels. The rows are taken from the final tree's table.

| Row | Scenario | WP3: `3f95c0c5` → `eaf4159a` (M instr/tick) | Change | Branch: `main` `eeee930e` → `cb3cf04a` (M instr/tick) | Change |
|---|---|---|---|---|---|
| 0 | `map_cells: 64, units: 0` | 2.116 → 2.116 | -0.025 % | 2.115 → 2.116 | +0.023 % |
| 1 | `map_cells: 64, units: 100` | 7.785 → 7.790 | +0.067 % | 7.789 → 7.819 | +0.382 % |
| 2 | `map_cells: 64, units: 400` | 36.453 → 36.480 | +0.073 % | 36.598 → 36.587 | -0.032 % |
| 3 | `map_cells: 128, units: 400` | 37.734 → 37.757 | +0.060 % | 37.778 → 37.876 | +0.259 % |
| 4 | `map_cells: 256, units: 0` | 33.577 → 33.576 | -0.002 % | 33.576 → 33.576 | +0.001 % |
| 5 | `map_cells: 64, units: 400, map_file: Some("showcase_canyon.scmap.ron")` | 71.600 → 71.626 | +0.036 % | 71.731 → 71.517 | -0.299 % |
| 6 | 64 cells, 400 units, spells (`tongue_chameleon` …) | 74.849 → 74.967 | +0.159 % | 74.564 → 74.986 | +0.565 % |
| 7 | `map_cells: 64, units: 200, warm_ticks: 250, hangar_units: 12` | 31.064 → 31.116 | +0.166 % | 30.947 → 31.165 | +0.703 % |
| 8 | `map_cells: 64, units: 200, warm_ticks: 250, spawner_units: 12` | 28.709 → 28.760 | +0.180 % | 28.569 → 28.799 | +0.806 % |
| 9 | `map_cells: 64, units: 100, warm_ticks: 250, razed_structures: 12` | 28.654 → 28.672 | +0.063 % | 28.594 → 28.689 | +0.333 % |
| 10 | 64 cells, 80 units, squads (`sky_bastion` …) | 27.029 → 27.080 | +0.189 % | 26.919 → 27.106 | +0.694 % |
| 11 | `map_cells: 64, units: 400, warm_ticks: 250, creep_sources: 6` | 107.816 → 107.918 | +0.095 % | 107.820 → 107.956 | +0.126 % |
| 12 | 64 cells, 100 units, 20 power sources, 30 power users | 41.007 → 41.024 | +0.040 % | 40.933 → 41.045 | +0.273 % |
| 13 | 64 cells, 0 units, 4 larva spawners, 30 larva eggs | 4.732 → 4.735 | +0.062 % | 4.720 → 4.756 | +0.742 % |

WP3's largest rise is **+0.189 %** (row 10), under the 1 % bar, so **S-6 does not fire**. The whole branch against
`main` rises at most **+0.806 %** (row 8). That comparison is for information; S-6's bar applies only to WP3's.
The release benchmark's 25-ticks-per-second floor is checked by CI's throughput job on the merged tree.

_Filled by the orchestrator from `cg/report.txt`._
