# Guide: Tests and Test Gate Tiers

This guide holds the operating detail of charter §4 (`AGENTS.md`): the test subjects every crate covers, what each
`cargo gate` tier runs, and the full gate CI runs. The charter states the rules; this guide says how they are met,
and binds like the charter. The gate tool is `crates/gate`; its catalog is `crates/gate/suites.ron`. Check C15
reads the table of test subjects below, and check C16 reads the full gate list and every `cargo` command named here.

## Test subjects

Every crate has `#[cfg(test)]` unit tests and `tests/*.rs` integration tests that verify end-to-end subsystem
behaviour through public APIs. Each crate covers at least the subjects below, in the files named:

| Crate | Subject | Test files |
|---|---|---|
| `sim_types` | Fixed-point identities, overflow policy, trig, angle wrap, serialization; property tests | `math_identities.rs`, `overflow_policy_tests.rs`, `trig_determinism.rs`, `angle_extremes_tests.rs`, `scalar_serialization.rs`, `snapshot_serialization.rs`, `math_properties.rs` |
| `sim_map` | High-ground line of sight, air reveal, ramps, structure wall-offs, clearance field, navigation mesh, its segment predicate and reachability; property tests; the clean-room fields (plan `2026-12-20-cleanroom-movement` WP-C3): signed wall distance against brute force, belief reveal order (T-F3), radius classes and gaps, cost-field consistency, trace and chain round a wall, projection out of concave corners (T-F5); the route layer's coarse level (WP-C4): tile component labels equal the whole-map flood through belief changes (property), a repaired portal graph equals a fresh one, canyon corridor fields within 5 % of the whole-map field; the walls of a terrain class (WP-C6b): per step on straight, diagonal and bevelled cliffs | `vision_tests.rs`, `ramp_vision_tests.rs`, `wall_off_tests.rs`, `clearance_field_tests.rs`, `navmesh_tests.rs`, `reachability_tests.rs`, `pathfinding_properties.rs`, `validation_tests.rs`, `fields_tests.rs`, `route_graph_tests.rs`, `terrain_class_tests.rs` |
| `sim_core` | Weapon timing with cancelable backswing, turrets, shield and armour spillover, push priority versus Hold Position, a whole match through `PlayerCommand`, cross-target golden replay; the clean-room route layer (plan `2026-12-20-cleanroom-movement` WP-C4): same trace within a budget (T-F4), the budget never exceeded, the field cache keyed by belief version; the clean-room pipeline (WP-C5): every movement family against its bars, the order bridge, rules every contact and crowd keeps; WP-C5b (Amendment 14): one file per movement family, contact properties on generated crowds (a holder never moves, no displacement by an enemy, the first of two standing enemies never moved (Q0265), terrain penetration at most 1/64 after the clamp, pair order), units pushed into a concave corner with every layer live (T-F5) and a rotated processing order, the ablation of each `cleanroom` rules field (§8.4); its locomotion (WP-C6): B-92's lateral bound on every turn and inert where it cannot bind, acceleration and braking onto a goal, the `turn_before_move` gate, big bodies through the gaps their terrain radius fits, Follow's rest, resume and end, and the prototype's Follow and Patrol cases; the clean-room intent layer (WP-C7): surround and firing against their bars, melee attackers on distinct places of their order's target, the acquired chase's leash, an explicit attack never retargeted; air and cliff-crossing movers (WP-C6b): flyers over walls and cliffs, air contact caps, ground trajectories independent of flyers, strafe passes, cliff walkers and the ramp, jumpers against a recorded jump count, every shipped stance resolved; idle friendly flyers spreading to their separation radius while moving flyers overlap freely (Q0267); mixed air and ground crowds (no air–ground correction, partitioned passes equal one joint pass); every order (WP-C7b, Amendment 19): the ten `orders` scenes against the recorded reference (harvest income, builds, transport legs, casts, switches, an action lock, a wind-up, larva on creep, fog-lost orders, an embedded unit); the navmesh route rows on the clean-room route layer (WP-C8c): the partial-knowledge layout corpus walked as points against the exact oracle, and the exact-fit passage beside a wall | `stutter_step_tests.rs`, `turret_tracking_tests.rs`, `damage_and_shields_tests.rs`, `push_priority_tests.rs`, `full_match_tests.rs`, `golden_replay_tests.rs`, `cleanroom_route_tests.rs`, `cleanroom_family_tests.rs`, `cleanroom_skeleton_tests.rs`, `cleanroom_blocked_tests.rs`, `cleanroom_choke_tests.rs`, `cleanroom_headon_tests.rs`, `cleanroom_unreach_tests.rs`, `cleanroom_fog_tests.rs`, `cleanroom_property_tests.rs`, `cleanroom_live_tests.rs`, `cleanroom_ablation_tests.rs`, `cleanroom_locomotion_tests.rs`, `cleanroom_orders_tests.rs`, `cleanroom_intent_tests.rs`, `cleanroom_movers_tests.rs`, `cleanroom_order_scenes_tests.rs`, `cleanroom_route_rows_tests.rs`, `contact_behaviour_tests.rs`, `crowd_behaviour_tests.rs`, `cliff_ring_tests.rs`, `recruited_chase_tests.rs` |
| `opponent` | Script and slot validation; whole headless matches: every script meets its goals, beats an idle player, and duels end in a result, a further base is staffed, retaken and given up, a wave closes up, turns back when outmatched and finds a hidden last structure, workers beat a rush of workers and leave a scout alone, workers, hall and power come back after losses, a flyer nobody can hit does not hold the army, a newcomer beats the weakest level and loses to the strongest, equal checksums on replay, no use of hidden state | `script_tests.rs`, `match_tests.rs` |
| `lockstep` | The command encoding (property tests, malformed input); handshake, refusals, pace, pauses, outages and goodbyes over a simulated bad network; two real worlds kept equal and a forced desync named at its tick; nonsense orders against real worlds; a closed game that fetches the match's record from the other side, however often it crashes, and plays on; real UDP sockets | `encoding_properties.rs`, `session_tests.rs`, `match_tests.rs`, `hostile_tests.rs`, `rejoin_tests.rs`, `udp_tests.rs` |
| `asset_baker` | Fixture flipbooks, frame validation, manifest round trip, media integrity, procedural output kept out of runtime paths, pre-matted alpha plates import, media references and their verification, interim placeholder media (install, audit, list), neutral stills with real transparency (checks, import, generation, sprite bake and its re-bake), the doodad catalog, baked terrain decals and decoration sidecars, unit models' provenance, mode clip hand-in | `procedural_tests.rs`, `bake_integrity_tests.rs`, `manifest_tests.rs`, `media_tests.rs`, `plates_tests.rs`, `provenance_tests.rs`, `placeholder_tests.rs`, `sprite_bake_tests.rs`, `doodad_tests.rs`, `unit_model_tests.rs`, `handin_tests.rs`, `mode_media_tests.rs` |
| `client` | Shader validation, uniform packing, camera, scene transitions, a skirmish won through input alone, the glass shadow, the owner's colour on every bubble, a unit behind the edge of higher ground, terrain decals on a ramp and in the fog | `gpu_validation_tests.rs`, `round2_visual_tests.rs`, `camera_drag_tests.rs`, `lab_scene_tests.rs`, `skirmish_match_tests.rs`, `glass_shadow_gpu_tests.rs`, `team_colour_gpu_tests.rs`, `behind_terrain_gpu_tests.rs`, `terrain_decal_gpu_tests.rs` |
| `client_diagnostics` | Capture pipeline, one-way dependency on `client`, and the showcase storyboard, cards and a reproducible take | `runtime_capture_tests.rs`, `dependency_direction_tests.rs`, `showcase_tests.rs` |
| `sim_fixtures` | The embedded catalogs equal the shipped files; the battle sandbox is built whole; the clean-room scenes (plan `2026-12-20-cleanroom-movement` WP-C0): the prototype's sets and draws, every scene's world, a scene played end to end and the seed-tier guard | `fixture_tests.rs`, `cleanroom_tests.rs` |
| `workspace_checks` | The charter checks of charter §9 (listed in `docs/guides/charter-checks.md`) | `charter.rs` |
| `gate` | Selection, globs, scheduling, stamps, docs-only drift carry-over, delta full runs, catalog consistency | `selection_tests.rs`, `suite_catalog_tests.rs`, `delta_full_tests.rs` |

## Which tier to run

Charter §4 sets the policy; the rest of this guide is the tool's reference.

- **Before a push:** `cargo gate quick` on the tree you push, after merging `main`. It takes a few minutes.
- **After the push:** CI runs the full gate below. A red CI run is fixed forward or reverted the same day by
  whoever pushed.
- **Not required:** `cargo gate package`, `cargo gate merge <branch>` and a local `cargo gate full`, with their
  stamps. They remain for reproducing a CI failure and for a change so wide that waiting for CI would be slower
  than testing it locally.

## What each tier runs

- `cargo gate quick`: the required local gate: fmt, clippy on the changed crates, their fast tests, and the slow
  tests whose `triggers` in `crates/gate/suites.ron` the change matches (a client change costs 1 to 5 minutes
  more, a change of the network wiring about 6). Every test the gate starts, in any tier, sees the variables CI sets for
  its whole workflow (`CI_TEST_ENV` in `crates/gate/src/execute.rs`); a value you set yourself wins.
- `cargo gate package`: optional. Clippy on the
  whole workspace, `workspace_checks`, every test of the changed crates (GPU and valgrind tests when the change
  touches their triggers), the tests the catalog's path rules and downstream contracts select, and the golden
  replays in release and on `wasm32-wasip1` for simulation changes. A target marked `full_only: true` in
  `crates/gate/suites.ron` is left out of every `package` and `merge` selection, whatever selected it: today
  `crates/client/tests/sync_allocation_count_tests.rs` (valgrind, about 50 minutes), by the owner's decision of
  2026-12-19 (Q0252 item 4). It runs in `cargo gate full` and on CI.
- `cargo gate merge <branch>`: optional; tests a merge of a `package`-stamped branch by its delta.
- `cargo gate full`: the full gate, run by CI. It runs the
  `full_only` targets, so a `package` stamp of the same tree no longer lets it pass at once (a stamp stands in only if
  it holds them); on a tree with a green `package` or `merge` stamp it runs as a delta run instead (see "Test a tree
  once"), so a package-stamped tree costs only its `full_only` targets.
- **The boundary skip** (`package` and `merge` only; plan `2026-12-19-gate-boundary-and-sim-split`). The
  `boundary` section of `crates/gate/suites.ron` names the guarded simulation crates, the client-side crates whose
  targets may be pruned, and the digest test with its committed file. When every changed guarded crate keeps its
  public API token for token (body edits, private functions, comments, docs and `#[cfg(test)]` code do not count) and
  the digest file is unchanged, the gate prunes each client-side target that only a guarded crate's downstream
  contract selected, and adds the digest test, which replays fixed scenarios and compares the outputs the client
  reads with the committed digest. A target that any other reason selects (its own crate or file, a path rule, a
  trigger, another crate's contract) stays. Any doubt turns the skip off and runs everything: `quick` and `full`
  never prune, nor does a change that fails to parse, changes the API, the digest file or a guarded `build.rs`, or
  selects the complete suite. A `package` stamp that pruned never stands in for `full`, and a delta `full` runs
  the pruned targets. The gate's `explain` subcommand prints the verdict, its causes and each pruned target;
  `--no-boundary` or `SPACE_SCUFFLE_GATE_NO_BOUNDARY=1` turns the skip off. When the digest test fails and the
  output change is intended, it writes the new digest and prints its path: copy it over
  `crates/sim_core/tests/fixtures/boundary_digest.ron` in the same commit, as for the golden replays; that changed
  file turns the skip off for the commit, so the gate runs every client-side suite against the new outputs.
- Docs-only changes: `cargo gate package` runs fmt and `workspace_checks` only.

## The gate lock, its queue, and the build cache

Every tier waits for the gate lock in a priority queue: `merge`, then `quick`, then `package` and `full`, and one
`quick` gate may run beside a `package` or `full` gate while the slice's memory allows (owner decision Q0252). The
rules, their variables, and the gate tool's `lock` command, which runs a plain test run or measurement through the
same queue, are in [`gpu-and-disk.md`](gpu-and-disk.md), "Memory and concurrent test runs".

The `quick` tier may build through the `mbx` build cache (Q0252 item 3). The alias behind `cargo gate quick`
starts the tool through Cargo, which sets `$CARGO` to the real Cargo, so build the gate binary with plain Cargo
first and run it directly, with `CARGO` naming a shim that sends the build, check, clippy, test and run commands to
`mbx`: `CARGO=<shim> "$CARGO_TARGET_DIR"/debug/gate quick`. `package`, `merge` and `full` write the stamp
authority and refuse to start when `$CARGO` is the cache program or a script, or `RUSTC_WRAPPER` names `mbx`
(`crates/gate/src/build_cache.rs`).

## Test a tree once

A tier passes at once, without building or running anything, when its tree already has a green stamp of that tier
or a stricter one; a green `package` stamp counts for `merge`, and for `full` when it holds every `full_only` target, when the agent merged `main` right before
its gate and nothing landed since (the merged tree is the tested tree).

When no stamp lets `cargo gate full` pass at once but its clean tree has a green `package` stamp, or else a green
`merge` stamp, of exactly that tree, the full run is a delta run on it (Q0252 item 4) and prints which stamp it stands
on and what it still runs:
- On a `package` stamp it runs only the `full_only` targets the stamp did not pass, with fmt and no clippy, doc
  test or catalog command: a `package` stamp stands in for the rest of the suite as it did for `full` before
  `full_only` existed.
- On a `merge` stamp it runs every target the stamp did not pass, the catalog commands the stamp does not name,
  clippy on the whole workspace and the doc tests of the libraries it runs: a `merge` stamp vouches only for what it
  ran.
- Only a green delta run writes the `full` stamp; it lists the targets the delta run ran and names the stamp it stood
  on in its `reused` field. A red target, a `full_only` one included, writes no stamp. A stamp of another tree, a red
  stamp or a dirty working tree is never a base, and a shard, `--no-run` or `--no-reuse` runs the whole suite.

A green stamp also carries over across docs-only drift (owner decision Q0250 (a), 2026-12-18). When no stamp
names the tree of a clean `HEAD`, `merge` and `full` look through the 200 newest commits of `HEAD`'s history
(first parents and merged branches) for a tree S with a green stamp they accept (for `full`, a `package` stamp only when it holds every `full_only`
target, as for the exact reuse), checking the stamps first and
the drift only for a stamped tree. If the drift from S to `HEAD` selects, under the catalog's own `package`
selection, nothing more than a docs-only change does (fmt and the `always` targets: no clippy, no catalog
command, no other target), the tier runs only that docs-only work, prints the carried stamp and the drift's
files, and on green writes its own stamp of the new tree naming the carried one. A drift that touches the suite
catalog never carries, and a rename counts at both of its paths. `--no-reuse` turns the carry-over off with the
exact reuse. The rule is pinned by the drift tests in `crates/gate/tests/selection_tests.rs` and the unit tests
of `crates/gate/src/drift.rs`.

## The matting tool's tests

`cargo gate` runs no Python. The matting tool's pytest suite (`tools/matting/tests/`, no torch) runs in CI's job
`matting-tool` on every push and locally through `tools/matting/run pytest`; a change under `tools/matting/` also
selects the `asset_baker` integration tests `plates_tests.rs`, the Rust side of the plate record (`crates/gate/suites.ron`).

## The media verification

`cargo gate` stays offline. The media an atlas's provenance names in the media repository (plan
`docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7 §A7.5) is checked by CI's job `media-verify` on
every push and pull request, and locally by the same script, `tools/media_verify/run`: it clones the repository
named in `assets/media/media_repository.ron`, checks out each pinned commit sparsely, and runs
`asset_baker verify-media`, with a re-bake when the change touches the baker, the media style, the repository file
or the atlases. Offline, `plates_tests.rs` (T-M1, T-M2) proves the same path on the committed plates fixture, and
`provenance_tests.rs` the form of a reference, on every `cargo gate` run that selects them.

## The full gate

- **Full gate** (what CI runs on every push):
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings`
  - `cargo gate full`: every test executable and doc test of the workspace, each executable with its thread cap
    from `crates/gate/suites.ron` so that the run fits the runner's memory, and the golden replays.
- **Shards on CI.** CI runs the full gate as four parallel jobs, each `cargo gate full` with
  `SPACE_SCUFFLE_GATE_SHARD=<k>/4`. A target's `shard: Some(k)` in `crates/gate/suites.ron` assigns it to shard
  `k`; the last shard runs every unassigned target, clippy, the doc tests and the golden replays, so the shards
  together run the complete suite, each target once. A shard writes no stamp. Assign a long target to the lightest
  of shards 1 to 3 when it would push a shard past about 60 minutes of tests on CI's slower runners, or the last
  shard (which also lints and builds nearly everything) past about 35.
- **Memory on CI.** CI's runner has 16 GB. The full gate there runs one executable at a time with
  `SPACE_SCUFFLE_GATE_TARGET_MEMORY_GIB` set: the gate kills a test executable whose process tree passes that many
  GiB of anonymous plus shared memory and fails it with the advice to lower its `test_threads`, instead of losing
  the runner and its logs. A `lavapipe` child under Xvfb holds about as much shared memory as anonymous memory,
  and on `lavapipe` nothing serialises the children, so each parent test that runs at once with another and
  starts a whole client child adds a whole client; choose a GPU target's `test_threads` with that count. When a
  CI shard is red for memory, lower the target's `test_threads` in `crates/gate/suites.ron`, and keep the
  target's peak in the job's result table well below the limit.
