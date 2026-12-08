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
