# Evidence: an explicit attack on a target it cannot reach (plan `2026-12-11-unreachable-attack-target`)

This file records what was measured for plan
[`2026-12-11-unreachable-attack-target`](../plans/2026-12-11-unreachable-attack-target.md) (B-360).
Scratch material, never committed, is in `~/scratch/b360-build/`: the counter patch `counter.patch`, the counter
run's script `RUN.sh`, log `RUN.log` and events `counter.log`, the measurement run's script `RUN2.sh` and log
`RUN2.log`, and the callgrind outputs `callgrind/`.

**Trees.** Base: `2095f1dc`, branch `b360-build` before WP1 (`b348-build` `9369eece` plus `plan-b360` `ced69c9f`
plus `origin/main` `f133fb64`). Head: WP1 `224ea883`, Amendment 1 `1ff8ade8`, WP1's arrival test `98b776bc`, WP2's
tests `796c01d1`. Amendment 2 (`cf4f2761`) restated P-9 (§2.2.1).

## 1. WP0: the counter

### 1.1 The counter

A scratch patch on the base tree (`counter.patch`, one hunk in `reroute_pursuit`'s `RouteSearch::Retargeted` arm,
never committed) appended one line per event to a log: a chase given up (`PursuitAbandoned` on that unit and tick)
after a `Retargeted` search whose reachable point lies outside the band, which B-348's contact step did not take.
Each line named the test thread, the chase's `AttackOrigin`, tick, unit, target, the distance from the reachable
point to the target and the band.

It ran, in release, over every test of `sim_core`, `sim_fixtures` and `client_diagnostics` (lib,
`showcase_tests`, `showcase_storyboard_tests`), 2,994 tests, all green (11 ignored: none is a pinned world), and
then over the whole throughput bench (`cargo bench -p sim_core --bench throughput`, 14 scenarios).

**Result: 63 events, 61 `Explicit` and 2 `Acquired`, all in behaviour tests; none in a pinned world or the bench.**

| Test | Origin | Events | Gap / band | What it is |
|---|---|---:|---|---|
| `melee_structure_reach_tests::a_walled_off_structure_is_still_given_up` | Explicit | 56 | 4.0–6.3 / 1.35–3.125 | B-348's P-6: every melee row against a walled-off structure |
| `melee_structure_reach_tests::an_unreachable_unit_target_is_never_chased_to_a_contact_point` | Explicit | 1 | 3.0 / 0.85 | B-348's P-4: the §3.1 field of this plan |
| `movement_contact_tests::explicit_attack_on_an_unreachable_target_ends_with_a_report` | Explicit | 1 | 12.0 / 0.95 | an explicit attack across a wall, expecting `PursuitAbandoned` |
| `terrain_radius_tests::a_charge_dash_path_is_tested_at_the_terrain_radius` | Explicit | 1 | 2.0 / 1.225 | a charge dash past terrain |
| `world::snapshot::tests::forgetting_launch_and_spell_images_changes_no_checksum` (lib) | Explicit | 2 | 5.845 / 5.0 | compares two runs of one world with each other; pins no value |
| `movement::frontier::tests::a_body_at_a_high_ground_slot_of_a_low_ground_target_shadows_that_slot` (lib) | Acquired | 1 | 6.783 / 6.125 | unit test of the frontier |
| `movement::frontier::tests::a_body_across_a_cliff_from_its_nearest_ring_slot_casts_no_ring_shadow` (lib) | Acquired | 1 | 6.871 / 6.125 | unit test of the frontier |

The `Acquired` events are D-5's case, which the rule leaves alone. No Horizon harness family or Horizon pin has an
event of either origin, so §32's `enemy-press` give-ups are not of this branch at all (they are `Blocked`, leash or
stall give-ups); D-5's reading of them needs no restatement and S-UA7 is not reached.

### 1.2 Prediction (S-UA1)

| Pinned world | Where it runs | Explicit events | Prediction |
|---|---|---:|---|
| Goldens `golden_replay`, `golden_replay_coven`, `golden_replay_orders` (native debug and release, `wasm32-wasip1`) | `sim_core/tests/golden_replay_tests.rs` | 0 | byte-identical |
| The matrix | `sim_core/tests/sc2_who_wins_matchup_matrix_tests.rs` | 0 | byte-identical |
| The 14 Horizon harness families | `sim_fixtures/tests/harness_tests.rs` | 0 | byte-identical (S-UA7 not reached) |
| The Horizon pins `horizon_pocket`, `wp21`, `wp23` | `horizon_pocket_tests.rs`, `horizon_wp21_tests.rs`, `horizon_wp23_tests.rs` | 0 | byte-identical |
| `SMALL_BATTLE_27_CHECKSUM`, `DEFAULT_SANDBOX_CHECKSUM` | `sim_core` lib, `sim_fixtures/tests/fixture_tests.rs` | 0 | byte-identical |
| Scenarios (`default_battle`, `showcase`, `showcase_effects`, `skirmish`) | `sim_core/tests/scenario_tests.rs`, `scenario_placement_properties.rs` | 0 | byte-identical |
| Showcase storyboard checksums | `client_diagnostics` (`showcase_tests`, `showcase_storyboard_tests`) | 0 | byte-identical |
| Throughput bench | `sim_core/benches/throughput.rs` | 0 | byte-identical |

No pinned world is predicted to move. The behaviour tests with `Explicit` events change behaviour by design: their
attackers now walk to the nearest reachable point before the order ends. Each still passes on the head (§2.1),
because each asserts the order's end (`PursuitAbandoned`, an idle unit, or no strike), not where it ends; the
snapshot test compares two runs of one world and pins no value.

## 2. WP2: results

### 2.0 Behaviour tests (P-1 to P-5, P-7, P-8, P-10)

`crates/sim_core/tests/unreachable_attack_tests.rs` (7 tests), base `2095f1dc` against head `796c01d1`, release:

| # | Base | Head |
|---|---|---|
| P-1 (as restated by Amendment 1) | FAIL: no row reports `Retargeted`; every melee row's order ends at update 0–3 at its start (13.5, 7.5) | pass: every row reports `Retargeted` and ends inside the reachable point's cell |
| P-2 | FAIL (as P-1) | pass |
| P-3 | FAIL (as P-1) | pass: the target is found once the closing structure is removed, and struck |
| P-4 | updates [3, 54] (pinned as `BASE_ACQUIRED_GIVE_UPS`) | [3, 54], identical |
| P-5 | pass | pass |
| P-7 | pass | pass |
| P-8 | pass | pass |

The head runs all 7 in 3.6 s (release) and 19.5 s (debug). The Ultralisk analogue and its Coven twin
(`stag_behemoth`, `abomination_behemoth`) get the reachable point (13.5, 9.5), because their wider body leaves the
cell next to the ring blocked; every other melee row gets (13.5, 10.5). Every row ends inside its point's cell.

P-10: `melee_structure_reach_tests.rs` 9/9 on the head, with B-348's P-4 doc comment restated (WP2).

### 2.1 Pinned worlds (P-6)

`RUN2.log` section B, head `796c01d1`: every test of `sim_core`, `sim_fixtures` and `client_diagnostics` (lib,
`showcase_tests`, `showcase_storyboard_tests`) in release, 3,002 tests, all pass; the goldens also in debug (5/5)
and on `wasm32-wasip1` release under `wasmtime` (5/5). Every pinned world of §1.2 is byte-identical, as predicted,
and every behaviour test with an §1.1 event passes. **P-6 holds; S-UA1 does not fire.**

### 2.2 Throughput (P-9): S-UA4 fired, then P-9 restated (Amendment 2): holds

Callgrind, the project's one-row driver (`64x64`, 400 units; B-348 WP3's `make.sh`), 300 ticks minus 0 ticks,
base `2095f1dc` against head `796c01d1`. Both arms end on the same checksum (`74045861537b1c40` after 300 ticks), so
the row's behaviour is identical.

| Arm | Ir per tick |
|---|---:|
| base | 83,577,732 |
| head | 84,088,396 |
| change | **+0.611 %** (bar: at most +0.5 %) |

**S-UA4 fires** on P-9 as first written (a scenario slower than +0.5 %). The build stopped here, as the rule
requires; Amendment 2 then restated P-9 (below, §2.2.1).

The diff by function (`callgrind_annotate --inclusive=no`, 300-tick runs, head minus base):

| Function | Base Ir | Head Ir | Change |
|---|---:|---:|---:|
| `movement::solver::horizon_pass::clamped_body_step_and_enemy` | 0 (inlined) | 140,649,155 | +140,649,155 |
| `movement::solver::horizon_pass::horizon_pair_action` | 0 (inlined) | 73,369,141 | +73,369,141 |
| `ContactSolver::solve_horizon` (its caller) | 2,632,766,712 | 2,573,631,335 | −59,135,377 |
| all other functions | | | −1,688,110 net |
| **program total** | 25,242,939,515 | 25,396,134,324 | **+153,194,809** (+0.611 %; 510,664 per tick, as above) |

(An `Option<EntityId>`/`Option<Tick>` encode function swaps names at equal cost: the linker folded identical
code under a different symbol.)

**Reading.** The whole cost is an inlining decision in the contact solver: in the head build, LLVM no longer
inlines `clamped_body_step_and_enemy` and `horizon_pair_action` into `solve_horizon`, and the call overhead is the
+0.6 %. Neither the solver's source nor any file it reads changed between the trees (the diff is
`locomotion.rs`, `movement/mod.rs`, tests, `suites.ron` and the plan); no function of `locomotion.rs`, where WP1's
code lives, changes its instruction count at all. The row has no explicit chase
that retargets (§1.1), so D-1's drift re-search (the cost S-UA4 was set against, remedy A2) never runs in it.
A2 does not address this cause. The likely mechanism is that `sim_core` grew, which moved its functions between
codegen units or changed LLVM's inlining budget there; this is not confirmed.

#### 2.2.1 P-9 under Amendment 2

Amendment 2 applies the +0.5 % bar to the instruction counts of the functions whose source the plan changes, and
to any function that newly appears in the profile; a change confined to functions whose source is unchanged, with
an identical checksum, is a code-layout effect and does not fire S-UA4.

| Function group | Source changed? | Change in Ir | Reading |
|---|---|---:|---|
| `locomotion.rs` (`reroute_pursuit`, `walk_to_reachable` and every other function there) | yes (WP1) | 0 | within the bar |
| `movement/mod.rs` (the `RouteOutcomeKind::Retargeted` doc comment only) | doc comment only | 0 | within the bar |
| `horizon_pass::clamped_body_step_and_enemy`, `horizon_pass::horizon_pair_action` | no | +140,649,155, +73,369,141 | newly out of line, not new code: both were inlined into `solve_horizon` on the base; layout |
| `ContactSolver::solve_horizon` | no | −59,135,377 | the inlined bodies left it; layout |
| all other functions | no | −1,688,110 net | layout (one identical-code-folded encode function renamed) |

The two `horizon_pass` functions appear in the head's profile only because LLVM no longer inlines them; their source
and their caller's are byte-identical on both trees, and the checksum after 300 ticks is the same
(`74045861537b1c40`). **On Amendment 2's reading P-9 holds and S-UA4 does not fire.** No bench scenario is below
real time (below). Option (b), `#[inline]` on the two `horizon_pass` functions, is not taken (Amendment 2).

Native bench (`RUN2.log` section D, `--floor 25`, a loaded machine): every scenario is at least real time (lowest:
`64x64`/400 at 69 ticks/s and `showcase_canyon`/400 at 52 ticks/s).

### 2.3 Gate

`cargo gate quick` on the head `796c01d1`: GREEN (the quick tier writes no stamp).

### 2.4 Merge check (b348-build `a9a5952a` and origin/main `cb1d0f79` merged, head `f9d2dd45`)

B-360 takes no checksum schema number, so after the merges every golden and pin must equal b348-build's. The
golden and pin sources (`crates/sim_core/tests/golden_replay_tests.rs`, `crates/sim_fixtures`) are unchanged
between `a9a5952a` and `f9d2dd45`; the only `sim_core` test changes are B-360's own (`unreachable_attack_tests.rs`,
the restated doc in `melee_structure_reach_tests.rs`).

| Run (`MERGECHK.log`, `MERGECHK2.log`) | Result |
|---|---|
| every test of `sim_core` and `sim_fixtures`, release | 181 test binaries, all pass (goldens 5/5, `unreachable_attack_tests` 7/7, `melee_structure_reach_tests` 9/9) |
| goldens, `unreachable_attack_tests`, `melee_structure_reach_tests`, debug | 5/5, 7/7, 9/9 |
| goldens on `wasm32-wasip1` under `wasmtime`, release and debug | 5/5, 5/5 |

Every golden checkpoint and pin equals b348-build's: **P-6 still holds on the merged tree.** `cargo fmt --check`,
`workspace_checks` (81 + 24) and `showcase_storyboard_tests` (7) pass on it. Workspace `cargo clippy --all-targets
-D warnings` waits for the gate lock (`RUN3.log`, queued as unit `ss-b360-clippy`).
