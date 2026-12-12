# Evidence: melee reach to structures smaller than their cells (plan `2026-12-11-melee-reach-to-small-structures`)

This file records what was measured for plan
[`2026-12-11-melee-reach-to-small-structures`](../plans/2026-12-11-melee-reach-to-small-structures.md) (B-348).
Scratch material, never committed, is in `~/scratch/b348-build/`: the counter patch `counter.patch`, the heavy
run's script `RUN.sh` and log `RUN.log`, the base-tree P-1 run `p1-base.log`, and the callgrind outputs
`callgrind/`.

**Trees.** Base: `85fbf2c3`, branch `b348-build` before WP1 (`nydus-wp4` `06402829`, the Nydus package's final
tree, plus `plan-b348` `dda62a87` plus `origin/main` `52ed5f2a`). Head: WP1 `856120a8`, WP2 `6993428c`.

## 1. WP0: records and the counter

### 1.1 Records

- **B-348** restated in `DESIGN.md` §4 as the plan's §15 (it came with `plan-b348`; the merge with `nydus-wp4`, which
  marks B-347 and B-349 fixed, kept both sides).
- **Coven twins** (§2.3 **verify**), checked against the loaded catalog (`sim_fixtures::shipped_catalogs()`):
  exactly four rows have a pathing shape inside their cells, and the twins copy footprint, shape and radius from
  their source rows.

  | Row | Twin | Cells | Shape (hw, hh, c) | R | Attributes |
  |---|---|---|---|---:|---|
  | `spore_spire_dome` | `gargoyle_perch` | 2×2 | (0.5, 0.5, 0.25) | 0.875 | ARMORED, BIOLOGICAL, STRUCTURE |
  | `tunnel_maw_dome` | `shadow_maw` | 3×3 | (1, 1, 0.5) | 1.125 | ARMORED, BIOLOGICAL, STRUCTURE |

  §2.3's census holds as written.

### 1.2 The counter

A scratch patch on the base tree (`counter.patch`, one hunk in `reroute_pursuit`, never committed) appended one line
per event to a log: a re-route of a chase whose target is a **placed structure** that would give the chase up,
either case (a), a `Retargeted` point outside the band, or case (b), `Blocked`. Each line named the test thread,
tick, unit, target and the target's cells.

It ran, in release, over every test of `sim_core`, `sim_fixtures` and `client_diagnostics` (lib,
`showcase_tests`, `showcase_storyboard_tests`), 2,976 tests, all green, and then over the whole throughput bench
(`cargo bench -p sim_core --bench throughput`, 14 scenarios). The tests that run no world (the `#[ignore]`d ones:
a solver sweep, B-241's and B-103's red-first tests, the contact-solver T7 judgement and two GPU children) are
none of the pinned worlds.

**Result: zero events**, in every test and every bench scenario.

### 1.3 Prediction (S-MR1)

| Pinned world | Where it runs | Events | Prediction |
|---|---|---:|---|
| Goldens `golden_replay`, `golden_replay_coven`, `golden_replay_orders` (native debug and release, `wasm32-wasip1`) | `sim_core/tests/golden_replay_tests.rs` | 0 | byte-identical |
| The matrix | `sim_core/tests/sc2_who_wins_matchup_matrix_tests.rs` | 0 | byte-identical (places no structure) |
| The 14 Horizon harness families | `sim_fixtures/tests/harness_tests.rs` | 0 | byte-identical (place no structure) |
| The Horizon pins `horizon_pocket`, `wp21`, `wp23` | `horizon_pocket_tests.rs`, `horizon_wp21_tests.rs`, `horizon_wp23_tests.rs` | 0 | byte-identical |
| `SMALL_BATTLE_27_CHECKSUM`, `DEFAULT_SANDBOX_CHECKSUM` | `sim_core` lib (`target_acquisition` tests), `sim_fixtures/tests/fixture_tests.rs` | 0 | byte-identical |
| Scenarios (`default_battle`, `showcase`, `showcase_effects`, `skirmish`) | `sim_core/tests/scenario_tests.rs`, `scenario_placement_properties.rs` | 0 | byte-identical |
| Showcase storyboard checksums | `client_diagnostics` (`showcase_tests`, `showcase_storyboard_tests`) | 0 | byte-identical |
| Throughput bench (places structures) | `sim_core/benches/throughput.rs` (`throughput_scenarios.ron`) | 0 | byte-identical |

No pinned world is predicted to move, and no behaviour test outside the pinned worlds had an event either: on
the base tree no shipped test chases one of the four rows of §2.3 with a melee weapon (the Nydus tests strike the
Worm with ranged attackers, the B-348 report's own workaround).

## 2. WP2 and WP3: measurements

### 2.1 P-1 and P-1a on the base tree (the bug, measured)

WP2's test file, copied unchanged onto the base tree as a scratch test (`p1-base.log`):

- **P-1:** 7,280 cases (4 tests × 1,820: 910 pairs of a placed row and a melee attacker that may strike it, × 2
  bearings each). **320 fail on the base tree, 0 on the head.** Every failure is on the four rows of §2.3: 96 at
  `spore_spire_dome`, 96 at `gargoyle_perch`, 64 at `tunnel_maw_dome`, 64 at `shadow_maw`. 304 end
  `GivenUp` (at update 11 to 22) and 16 `Dropped` at update 1 (the Coven Dark Templar twin at `shadow_maw` from the
  four diagonals). The attackers that fail are the census's: every non-worker melee attacker except the Ultralisk
  analogues at all four rows, and the four workers at the two Spore rows only.
- **P-1a:** the attack-move past each row fails on the base tree for the same attackers (for example the SCV, Probe
  and Zergling analogues past `spore_spire_dome`) and passes on the head.
- **P-5:** the base tree's rotation test fails at its liveness assertion (0 of 3 Zergling analogues strike the
  Worm); on the head the three rotations give one checksum.
- P-4, P-6 and P-8 pass on both trees.

### 2.2 P-4: an unreachable unit target

The P-4 scenario (a Zergling analogue ordered at an enemy unit inside a closed cliff ring) runs identically on both
trees: one checksum, `16355556525223088671`, after 500 updates. The chase is **given up on the order's update, and
the attacker never moves** (plan `2026-12-11-unreachable-attack-target` §3.3 corrects this file's first reading,
"held, unmoved"). P-4's bar, "given up at the same tick as on the base tree", therefore holds, and the rule never
fires for a unit target. The test pins that no strike and no contact outcome occur; the give-up of an explicit
attack on an unreachable unit is B-360's (plan `2026-12-11-unreachable-attack-target`).

### 2.3 P-3: the pinned worlds on the head

| Run | Result |
|---|---|
| `sim_core`, `sim_fixtures` (release, every test) | all pass, unchanged |
| `client_diagnostics` lib, `showcase_tests`, `showcase_storyboard_tests` (release) | all pass, unchanged |
| `golden_replay_tests` (debug) | 5 of 5 pass |
| `golden_replay_tests` (`wasm32-wasip1`, release, under `wasmtime`) | 5 of 5 pass (rerun by hand: `RUN.sh` omitted `CARGO_TARGET_WASM32_WASIP1_RUNNER=wasmtime`, so its run could not execute the `.wasm` binary) |

2,999 tests on the head, all green (the 23 more than the base are WP1's and WP2's). Every pinned world is
byte-identical, as §1.3 predicted. S-MR1 does not fire.

### 2.4 P-10: throughput

**Callgrind**, the project's one-row driver (`~/scratch/b348-build/cgdriver`), row `64x64, 400`, 300 ticks less 0,
base `85fbf2c3` against head `6993428c`:

| Arm | Ir at tick 0 | Ir at tick 300 | Per tick | Checksum at 300 |
|---|---:|---:|---:|---|
| base | 169,626,126 | 25,399,143,168 | 84,098,390 | `74045861537b1c40` |
| head | 169,608,341 | 25,242,792,736 | 83,577,281 | `74045861537b1c40` |

Change **−0.62 %** (bar: head ≤ base × 1.005; S-MR4 does not fire). The checksum is the same on both arms. The
rule adds no work on a chase that does not reach the old give-up; the small gain is layout noise from the moved
helper.

**Native bench** on the head (`--floor 25`, machine load about 113): every scenario meets 25 ticks/s; the slowest
are `showcase_canyon.scmap.ron, 400` at 26 and `64x64, 6 creep sources, 400` at 31 (the base tree's run at load
about 60 gave 43 and 47; the wall clock follows the load, the callgrind count above is the comparison).

### 2.5 Gate

`cargo gate quick` on the head `6993428c`: green (430 s steps, 565 s tests).

### 2.6 Merge of `nydus-wp4` `59fcaa3c` and `origin/main` `afe089df`

`nydus-wp4` moved to `59fcaa3c` (cloak/Thor at schema 86, `main` `f133fb64`, Nydus restated at 87). It was merged
into the branch (`898b6d09`), then `origin/main` `afe089df` (plan-b360, `c1467d35`). Conflicts:

| File | Resolution |
|---|---|
| `DESIGN.md` (merge 1) | Transport row: this branch's (B-348 fixed, so no longer among its gaps); Abilities row: `nydus-wp4`'s cloak/Thor text |
| `docs/plans/README.md` (merge 2) | both 2026-12-11 rows kept (this plan's, then `2026-12-11-unreachable-attack-target`) |

B-348 adds no hashed state and takes no schema number: the schema stays at 87, and the golden fixtures, pins and
`assets/` are byte-identical to `nydus-wp4` `59fcaa3c` (`git diff` empty). Every pinned test passes unchanged on the
merged tree (P-3; logs `~/scratch/b348-build/m87/`):

| Run | Result |
|---|---|
| native release: `golden_replay`, `determinism_lockstep`, `horizon_pocket`, `horizon_wp21`, `horizon_wp23`, `movement_contact`, `checksum_state`, plus `melee_structure_reach`, `nydus`, `nydus_emergence`, `permanent_cloak`, `surveillance_mode`, `thor_modes` | 128 of 128 pass |
| native release: `sim_core` lib `melee_scope`; all of `sim_fixtures` | 2 of 2; 156 of 156 |
| native debug: `golden_replay`, `horizon_pocket`, `horizon_wp21`, `horizon_wp23`; lib `melee_scope`; `sim_fixtures` `fixture_tests` | 14 of 14; 2 of 2; 3 of 3 |
| `wasm32-wasip1` release under `wasmtime`: `golden_replay_tests` | 5 of 5 |

Also green on the merged tree: `cargo fmt --check`, workspace clippy `--all-targets -D warnings`, `workspace_checks`
and `client_diagnostics` `showcase_storyboard_tests`. The C7 allowances are `nydus-wp4`'s (this branch adds no float
to an allowance-listed file).
