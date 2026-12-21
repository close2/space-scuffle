# Blueprint: Boundary-Stable Gate Selection, the `sim_motion` Crate and the Presentation Audit

- **Status:** Proposed (planning agent `plan-gate-boundary`, 2026-12-19, branch `plan-gate-boundary` from `main`
  `732139d9`).
- **Owner decision:** Q0256 (2026-12-19, "yes to all 3"): (1) a boundary-stable skip in `cargo gate`, (2) movement
  in its own layer crate, (3) presentation-only code out of the simulation.
- **Numbers:** questions Q0256 (closed), Q0257 (movement crate scope), Q0258 (presentation catalog fields); no bug
  (B-404 and B-405 released); no checksum schema; no golden re-recording.
- **Plans it composes with:** the gate blueprint [`2026-11-04-tiered-test-gates`](2026-11-04-tiered-test-gates.md)
  and [`2026-11-11-faster-gates`](2026-11-11-faster-gates.md) (selection, `@callers`, content-judged files, stamps);
  the Q0252 branches `gate-priority` (lock priority) and `gate-full-reuse` (`full` as a delta run on a stamped tree);
  the Horizon plan [`2026-11-28-unified-crowd-horizon`](2026-11-28-unified-crowd-horizon.md) (trials L, G″, M, O in
  flight on `hz-wp106`, `hz-wp111`, `hz-wp113`, `hz-wp115`).

## Contents

1. [What exists today](#1-what-exists-today)
2. [Requirements and charter mapping](#2-requirements-and-charter-mapping)
3. [Design decisions](#3-design-decisions)
4. [Part 1: the boundary-stable skip](#4-part-1-the-boundary-stable-skip)
5. [Part 2: the `sim_motion` crate](#5-part-2-the-sim_motion-crate)
6. [Part 3: the presentation audit](#6-part-3-the-presentation-audit)
7. [Tests](#7-tests)
8. [Numbers: what each part saves](#8-numbers-what-each-part-saves)
9. [Work packages and sequencing](#9-work-packages-and-sequencing)
10. [Decisions for the owner](#10-decisions-for-the-owner)
11. [Out of scope and recorded decisions](#11-out-of-scope-and-recorded-decisions)
12. [Risks and stop rules](#12-risks-and-stop-rules)

## 1. What exists today

### 1.1 How the gate selects

`crates/gate/src/select.rs` is one pure function: from the catalog `crates/gate/suites.ron`, the workspace's
targets, their source files and the changed paths it computes a `Selection` per tier, with a `Reason` per target.
A path under `crates/<c>/` selects `<c>`'s `fast` and `slow` targets and `downstream[<c>]`; rules and GPU/valgrind
triggers add more; `full` selects everything. Some files are judged by their content (the catalog, member
manifests, `Cargo.lock`): both versions arrive in a `Change` filled from Git by the runner, so selection still reads
no file. A stamp (`crates/gate/src/stamp.rs`, under `~/scratch/gate-stamps/`) records a tier's result per tree; a
green stamp of a tier or a stricter one lets that tier pass at once.

The downstream contracts of the simulation crates (`suites.ron`, `downstream`) name these client-side targets:

| Changed crate | Client-side targets selected by the contract alone |
|---|---|
| `sim_types` | `client/headless_tests`, `client/pipeline_presentation_tests`, `client/player_presentation_tests`, `client/simulation_diagnostics_tests`, `asset_baker/runtime_catalog_tests` |
| `sim_map` | `client/editor_core_tests`, `client/editor_entity_placement_tests`, `client/mesher_golden_tests`, `client/runtime_battle_tests` (GPU) |
| `sim_core` | `asset_baker/runtime_catalog_tests`, `client/{pipeline_presentation,player_presentation,simulation_diagnostics,battle_result,skirmish_match (GPU),battle_flipbook,battle_mode,battle_cast}_tests` |

`cargo gate explain` on three recent simulation-only commits (`88125f81`, `bcbbe270`, `03a101c8`; output in
`~/scratch/plan-gate-boundary/explain-*.txt`) selects exactly these: 9 client-side targets for a `sim_core` change,
4 for a `sim_map` change. Curated path rules (for example "mode switches", "morph model", "burrow") add further
client targets for named simulation files; they are not touched by this plan.

### 1.2 What the client reads from the simulation

The client owns the authoritative `SimWorld` (charter §3.2) and reads it through `RenderSnapshot` and `PlayerView`
(`sim_types`), through the catalog and map APIs, and directly through `SimWorld`'s public fields (`entities`, `map`,
`vision_maps`; for example `world.map.terrain_altitude_at` in `client/src/battle_input/order_path_marker.rs`). The
items the client names span about 150 public items of `sim_types`, `sim_map` and `sim_core` (§6.4). The boundary is
therefore not a short list of types: it is the public API of the three simulation crates plus what the simulation
computes.

### 1.3 The movement code

`crates/sim_core/src` has 119,957 lines; `movement/` and `steering.rs` hold about 40,800 of them. Pathfinding (the
navigation mesh, triangle A*, the radius funnel, lanes) is already in `sim_map`. §5.1 lists every file.

### 1.4 Presentation in the simulation

`RenderSnapshot`, `PlayerView` and the effect-display records live in `sim_types`; their writers
(`sim_core/src/world/snapshot.rs`, `world/presentation.rs`, `player_view.rs`) live in `sim_core` and read
crate-private state. §6 is the audit.

## 2. Requirements and charter mapping

| Id | Requirement | Charter |
|---|---|---|
| R-1 | A skip happens only when the boundary is provably unchanged; any doubt runs the suites (P3 of the gate blueprint: uncertain means more) | §1.1 no silent failures, §4.3 |
| R-2 | `gate` stays standalone: no workspace dependency in either direction | §5 |
| R-3 | `full` never skips; CI's full gate is unchanged | §4.3 |
| R-4 | The movement move is a pure move: every golden checksum, every checkpoint, byte-identical; wasm32 builds; throughput in real time | §3.1 |
| R-5 | The new crate is a simulation crate: no floats in authoritative state (C7), no `HashMap`/clocks (C9), no engine dependency (C2), in the layer list (C1), typed errors (C14), docs (C4, `missing_docs`), unit and integration tests (C15) | §2, §3.1, §4, §5 |
| R-6 | Horizon trials in flight keep their pre-registered hashed diffs valid | §8 (owner rule Q0162) |
| R-7 | Nothing moves out of the simulation that would make floats flow back into state or the client compute authoritative results | §3.2 |
| R-8 | Every new test runs through the real gate binary or the real simulation; no mocked boundary | §1.2 |

## 3. Design decisions

### D-1. The boundary is two facts: an unchanged public API and an unchanged committed output digest

A change to the simulation crates is **boundary-stable** when (a) the public API of every changed simulation crate
is token-identical between base and head, and (b) the committed boundary digest file
`crates/sim_core/tests/fixtures/boundary_digest.ron` is unchanged between base and head **and** the target
`sim_core/boundary_digest_tests`, which recomputes the digest on the head tree and compares it with that file, runs
in the same gate and passes.

Fact (a) is static and computed by the gate from Git blobs. Fact (b) needs no build of the base: the digest is a
committed golden, exactly like the golden replay checksums. If the change moved any output, the head's digest
differs from the committed file, the digest test fails, and the gate is red; the author then re-records the file,
which changes it, which turns the skip off. A stale digest can never produce a green skip.

*Alternatives rejected:* computing the base digest by building the base tree in a scratch worktree (a second
simulation build per gate, and a cache keyed by tree that can go stale); `cargo public-api` or rustdoc JSON for (a)
(both need a nightly toolchain or `RUSTC_BOOTSTRAP`, and the JSON format is unstable); a hand-written list of
boundary types (the client reads `SimWorld`'s fields and about 150 items, §1.2; a list would drift).

### D-2. The API fingerprint covers the whole public surface of a crate, not only the items the client names

The fingerprint of a crate is the SHA-256 of the sorted list of `(file path, normalized item token text)` for every
item of `crates/<c>/src/**/*.rs` that is public or shapes the public surface:

- every item declared `pub` (exactly `pub`; `pub(crate)`, `pub(super)` and `pub(in …)` are excluded), wherever its
  module sits (an item in a private module counts: conservative);
- for a `pub` struct, enum or union: every field and variant, public or not, with its attributes (a private field
  added to a `Serialize` type changes its serialized form);
- for a `pub fn` or a `pub` method of an inherent `impl`: the signature only, with attributes; the body is excluded;
- for a trait `impl` block: its header and the signatures of its items (adding or removing `impl Default` is an API
  change; the bodies are not);
- for a `pub const` or `pub static`: the type **and the initializer** (`TICKS_PER_SECOND` changing is a boundary
  change);
- every `pub use`, every `mod` declaration, every `#[macro_export] macro_rules!` in full;
- `#[doc]` attributes and doc comments are dropped; `#[cfg(test)]` modules are skipped; tokens are printed with
  `proc_macro2`'s `to_string`, so whitespace and comments do not count.

A file path is part of the entry, so an added, removed or renamed file always changes the fingerprint (the
`sim_motion` move itself never skips). Narrowing the fingerprint to the items the client names is recorded out of
scope (§11): it needs path resolution through re-exports, and the whole surface is cheap and safer.

### D-3. The digest covers outputs, catalog and map reads, and the admission queries

`sim_core/boundary_digest_tests` computes, on the shipped assets the binary uses:

1. **Golden replays:** for each of the four golden fixtures, at each golden checkpoint: the world checksum, the
   SHA-256 of the RON-serialized `RenderSnapshot`, and of each player's RON-serialized `PlayerView`. (The golden
   tests compare checksums only; the snapshot and view are the client's input and are not hashed today.)
2. **Shipped scenarios:** each `assets/scenarios/*.ron` (seven files today), started as the client starts it and
   played with no input to ticks 0, 250, 500, 1000 and 2000: the same three digests.
3. **Catalog read:** the SHA-256 of the `{:#?}` text of the `RuntimeCatalogs` loaded from `assets/catalog/` (the
   text is stable within one toolchain; a toolchain change is `global` and selects the complete suite anyway).
4. **Map read:** for each shipped map, the SHA-256 of a sweep of the `sim_map` queries the client calls
   (`terrain_altitude_at`, cell flags and cliff levels, pathability per movement layer, ramp profile) over every
   cell centre.
5. **Admission queries:** at each scenario checkpoint, for every unit of each player, the results of the
   admission functions the client calls before it sends a command (`would_admit_cast`, `would_accept_cast_order`,
   `settled_mode`, `cast_states`, `preview_site` for each structure type the player can build, on a coarse grid of
   every eighth cell). The list is the client's own call list; WP-B2 derives it by `grep` of `crates/client/src`
   for `SimWorld` and catalog query methods and records it in the test's module doc.

The file is RON: one entry per section, fixture or scenario, and checkpoint, so a failing comparison names what
moved. The test writes the recomputed file to `$CARGO_TARGET_TMPDIR/boundary_digest.ron` and prints that path on a
mismatch; re-recording is copying that file over the committed one, as the golden replays are re-recorded by
pasting the printed list. Bar: the test takes at most 90 s on the development server (debug test profile,
`sim_core` at opt-level 2); over 10 s it is classed `slow` in `suites.ron`.

### D-4. The skip prunes by reason, never by crate alone

After the normal selection, a target is **pruned** only when all three hold:

1. its package is one of the catalog's `boundary.pruned` crates (`client`, `asset_baker`, `client_diagnostics`);
2. every one of its reasons is `Downstream(g)` or `Callers(g)` for a guarded crate `g` (the simulation crates);
3. every guarded crate in the change is boundary-stable (D-1).

A target that any other reason selects stays: its own file changed, a trigger matched, a curated path rule named
it, the change touched its crate, or a non-guarded crate's contract names it (for example `asset_baker`'s). So a
change to `sim_core/src/world/mode_switch.rs` still runs `client/battle_mode_tests` through the "mode switches"
rule even when the boundary is stable, and a change that also touches the client runs the client's suites as
today. The curated rules are the hand-written statement "this simulation file is a crossing point"; the skip never
overrides them.

### D-5. The tiers

| Tier | Boundary skip |
|---|---|
| `quick` | no effect (quick runs no downstream targets) |
| `package` | applies |
| `merge` | applies (the base is `main` before the merge) |
| `full` | never (complete suite, R-3) |

A stamp gains `boundary_skipped: Vec<String>` (the pruned targets, `#[serde(default)]` so older stamps parse).
Stamp reuse is unchanged: a `package` stamp of the same tree stands for `merge` and `full` as today, and
`gate-full-reuse`'s delta `full` must run every target in `boundary_skipped` (they were selected but never ran).
WP-B3 adds the test that proves this on the real binary.

### D-6. The catalog gains a `boundary` section; the gate stays standalone

```ron
boundary: Some((
    guarded: ["sim_types", "sim_map", "sim_core"],
    pruned: ["client", "asset_baker", "client_diagnostics"],
    digest_target: "sim_core/boundary_digest_tests",
    digest_file: "crates/sim_core/tests/fixtures/boundary_digest.ron",
)),
```

The crate names are data in the catalog, not imported from `workspace_checks` (charter §5). The catalog test
(`suite_catalog_tests.rs`, C22) checks that `guarded` equals the crates under `SIMULATION_CRATES` read from
`crates/workspace_checks/src/checks.rs` as text (as it already reads other files), that `pruned` crates exist, and
that the digest target and file exist. `boundary: None` (or the section absent) disables the skip. A change to the
section is a catalog change judged by `catalog_diff.rs`: any change to `boundary` selects the complete suite.

### D-7. Fail-safe: every doubt runs the suites

The skip is off, and `explain` prints why, when any of these holds:

| Id | Condition |
|---|---|
| F-1 | `boundary` is `None`, or `--no-boundary` / `SPACE_SCUFFLE_GATE_NO_BOUNDARY=1` is set |
| F-2 | the tier is `full` or `quick` |
| F-3 | either version of any `.rs` file under a guarded crate's `src/` fails to parse with `syn` (for example syntax newer than the `syn` release) |
| F-4 | a guarded crate's public-API fingerprint differs between base and head |
| F-5 | the digest file is missing at base or head, or differs between them |
| F-6 | the digest target is not a workspace target (renamed, removed) |
| F-7 | a guarded crate has a `build.rs` that changed, or any guarded manifest change outside its dev sections (already the complete suite) |
| F-8 | the change selects the complete suite for any other cause |
| F-9 | the base revision cannot be read (shallow clone, unknown base) |
| F-10 | a Git or I/O error while reading either version |

The verdict is a value (`BoundaryVerdict::Stable` or `Unstable(Vec<Cause>)`), computed by a pure function over the
two versions of the guarded crates' source files, so every row has a unit test on synthetic sources. When a
verdict is `Stable`, the gate always adds the digest target with reason `Boundary` (even where no contract would
select it, for example a `sim_types`-only change, whose contract names `sim_core/@fast` but not a `slow` target).

### D-8. The movement crate is `sim_motion`, with the pure half only (Q0257 answered (a), owner 2026-12-21)

The crate takes the movement code that uses no `SimWorld`, `Entity` or catalog: the contact solver, the Horizon
passes and primitives, steering, contact, intent, geometry, tuning, grid, structure reach, terrain predicates and the
movement rules (§5.1). It is named `sim_motion`, not `sim_nav`: navigation (the mesh, A*, the funnel, lanes) is in
`sim_map` and stays there, and the new crate owns local motion, not routes. The world-bound half (locomotion,
frontier, collisions, route groups, cliff jumps) stays in `sim_core` (§5.4, Q0257).

Layer list (charter §5): `sim_types` → `sim_map` → `sim_motion` → `sim_core` → `asset_baker` → `client` →
`client_diagnostics`.

### D-9. The move is scripted, deterministic and replayable, and lands between trials

The move is a committed script, `tools/moves/sim_motion/move.py` (Python 3 standard library, run as
`python3 -I tools/moves/sim_motion/move.py`), that performs every step (§5.3) and is idempotent and deterministic:
run on any tree derived from the same base, it produces the same file layout and the same edits. A branch in flight
replays it as one commit before merging the post-move `main`; Git's rename detection then carries the branch's own
edits onto the moved files. It lands in the first window in which no Horizon trial is between a hashed `PREREG`
and its landed verdict (§9.2).

### D-10. Presentation: move only what reads catalog data alone; keep the writers in the simulation

The audit (§6) finds that the snapshot and view writers read crate-private state and that the presentation fields
in entity state are in the checksum or read by gameplay. Moving them would need hooks into private combat code or a
checksum schema bump, for no gate gain: a change to a writer is by definition a boundary change. Only
`sim_core/src/published_actions.rs` (which animation states an archetype publishes, read from catalog data, used
only by the client's media loading and an `asset_baker` test) moves, to `asset_baker` (WP-P1).

## 4. Part 1: the boundary-stable skip

### 4.1 Where it plugs into the gate

| Module | Change |
|---|---|
| `catalog.rs` | `SuiteCatalog.boundary: Option<BoundarySpec>` (D-6), parsed with `#[serde(default)]` |
| `catalog_diff.rs` | a changed `boundary` section selects the complete suite |
| `boundary.rs` (new) | `api_fingerprint(files: &BTreeMap<String, String>) -> Result<Fingerprint, BoundaryError>` and `verdict(spec, change, base_files, head_files) -> BoundaryVerdict`; pure; `syn` with features `full`, `parsing`, `printing` (both already in `Cargo.lock` through `serde_derive` and `thiserror`, so no new package) |
| `changes.rs` | `Git::files_at(rev, prefix)` reads every `.rs` blob under a prefix at a revision (`git ls-tree -r` + `git cat-file --batch`, one process each) |
| `select.rs` | `Inputs` gains `boundary: Option<&BoundaryVerdict>`; after the normal selection, `prune_boundary` applies D-4 and fills `Selection.boundary_skipped: BTreeMap<TargetId, BTreeSet<Reason>>`; a new `Reason::Boundary` for the digest target |
| `runner.rs` | for `package` and `merge`, computes the verdict when any changed crate is guarded (reading both versions only then), passes it to selection, records `boundary_skipped` in the stamp |
| `explain.rs` | prints the verdict, each `Unstable` cause, and every pruned target with the reasons it had |
| `stamp.rs` | `Stamp.boundary_skipped`, `#[serde(default)]` |
| `cli.rs` | `--no-boundary` on `package`, `merge` and `explain` |

The fingerprint reads about 120,000 lines of `sim_core` twice; `syn` parses that in about a second. Bar: the
verdict adds at most 5 s to `explain` on the development server (measured in WP-B1).

### 4.2 Charter and guide text

- `docs/guides/test-gates.md`, "What each tier runs": one paragraph on the boundary skip (D-1, D-4, D-5) and how
  to re-record the digest. No new `cargo` command is named (C16 reads the commands named there).
- `docs/guides/charter-checks.md`: C22's row adds "and the `boundary` section's crates and digest target".
- Charter text: no change. §4.3 says the gate selects tests from the catalog; the boundary section is part of the
  catalog.
- `crates/gate/suites.ron` header comment: a paragraph on `boundary`, and a path rule "boundary digest" (paths
  `assets/catalog/**`, `assets/maps/**`, `assets/scenarios/**`, target `sim_core/boundary_digest_tests`) so that a
  data change that moves the digest is caught in the same gate, not by the next simulation change.

## 5. Part 2: the `sim_motion` crate

### 5.1 Inventory (main `732139d9`; lines include in-file tests)

**Moves to `sim_motion` (pure: no `SimWorld`, `Entity` or catalog in production code):**

| File today (`crates/sim_core/src/…`) | Lines | Path in `sim_motion` (`crates/sim_motion/src/…`) |
|---|---:|---|
| `movement/solver.rs` | 2285 | `solver.rs` |
| `movement/solver/horizon_pass.rs` | 1626 | `solver/horizon_pass.rs` |
| `movement/solver/horizon_band.rs` | 1411 | `solver/horizon_band.rs` |
| `movement/solver/horizon_primitives.rs` | 1540 | `solver/horizon_primitives.rs` |
| `movement/horizon.rs` | 2447 | `horizon.rs` |
| `movement/concave.rs` | 900 | `concave.rs` |
| `movement/contact.rs` | 600 | `contact.rs` |
| `movement/intent.rs` | 502 | `intent.rs` |
| `movement/geometry.rs` | 624 | `geometry.rs` |
| `movement/math.rs` | 321 | `math.rs` |
| `movement/tuning.rs` | 516 | `tuning.rs` |
| `movement/grid.rs` | 144 | `grid.rs` |
| `movement/structure_reach.rs` | 342 | `structure_reach.rs` |
| `movement/frontier/terrain.rs` | 769 | `terrain.rs` |
| `steering.rs` (all but `resolve_push_interaction`) | 1625 | `steering.rs` |
| `catalog/movement_rules.rs` | 786 | `rules.rs` |
| **Total** | **16,438** | |

**Helpers that move with them (extracted from world-bound files first, step 1 of §5.3):**
`locomotion::slide_target` (used by `solver.rs`), `locomotion::on_connected_ground` (used by `terrain.rs`),
`frontier::{is_unpushable_by_obstacle, obstacle_holds_ground}` (used by `horizon.rs`), and the types
`MovementLayer`, `MovementMathError` and `checked_distance` (used by the pure files and by about 20 `sim_core`
files). `catalog/movement_rules.rs` imports only `crate::error`, `sim_map::CornerRule` and `sim_types`; it gets its
own error enum `MotionRulesError` (C14), and `sim_core`'s catalog error gains a `#[from]` variant.

**Stays in `sim_core` (world-bound: `impl SimWorld` or state stored in `SimWorld`/`Entity`/checksum):**
`movement/mod.rs` (1759), `locomotion.rs` (6183) with `locomotion/{follow,cast_facing}.rs`, `frontier.rs` (3150)
with `frontier/pocket.rs`, `collision.rs`, `ring.rs`, `groups.rs`, `cliff_jump.rs`, `flee.rs`, `strafe.rs`, and
`steering::resolve_push_interaction` (it takes `&Entity`; it moves to `movement/push.rs`). About 24,400 lines.

### 5.2 The API between `sim_motion` and `sim_core`

- `sim_motion` depends on `sim_types`, `sim_map`, `thiserror`, `serde` (for the rules' RON form), and nothing else;
  it has no randomness (it draws nothing from `ChaCha8Rng`; C-check `rng_draws` covers it anyway).
- `sim_core` keeps every public path it has today by re-export, so no caller outside `sim_core` changes and
  `world_api_surface_tests.rs` stays green unmodified:
  - `sim_core::steering` becomes `pub mod steering { pub use sim_motion::steering::*; }` plus
    `resolve_push_interaction` re-exported from `movement::push`;
  - `sim_core::movement::{solver, MovementMathError, MovementLayer, checked_distance, CollisionClass}` are
    `pub use sim_motion::…`;
  - `sim_core::catalog::{MovementPipeline, ContactRules, MovementRules}` are `pub use sim_motion::rules::…`.
- Inside `sim_core`, `use crate::movement::solver::…` lines become `use sim_motion::solver::…`; the script makes
  these edits (§5.3).
- Items of the moved files that were `pub(crate)` and are used by `sim_core` become `pub` in `sim_motion` with
  `///` docs (they become part of a crate API). The script lists them; WP-M1 writes their docs. Their number is
  measured by WP-M1's dry run (stop rule S-M2 if it exceeds 120).
- Cross-crate inlining: in release, `rustc` inlines small leaf functions across crates by itself; a non-generic hot
  function that is no longer inlined after the move gets `#[inline]` with a `// PERFORMANCE RATIONALE:` block only
  if the throughput bar (§7.3) fails without it. Workspace-wide LTO is not changed (recorded, §11).

### 5.3 The move script, step by step

`tools/moves/sim_motion/move.py`, with `tools/moves/sim_motion/README.md` and the path map
`tools/moves/sim_motion/pathmap.tsv` (old path → new path, one line per file):

1. **Extract** the helpers of §5.1 from `locomotion.rs` and `frontier.rs` into the pure files that use them
   (item-boundary cut by brace matching on the `fn` item named, with its doc comment and attributes; the script
   fails loudly if an item is not found exactly once).
2. **Split** `steering.rs`: `resolve_push_interaction` and its private helpers to `movement/push.rs`.
3. **`git mv`** every file of `pathmap.tsv`.
4. **Rewrite paths** in the moved files (`crate::movement::X` → `crate::X`, `crate::steering::` unchanged,
   `crate::catalog::movement_rules` → `crate::rules`) and in `sim_core` (`crate::movement::<moved>` →
   `sim_motion::<new>`), by a fixed table of whole-path replacements; the script fails if a `crate::` path in a moved
   file is not in the table.
5. **Write** `crates/sim_motion/{Cargo.toml, clippy.toml, src/lib.rs}`: the manifest (`[lints] workspace = true`),
   `clippy.toml` byte-identical to `sim_core`'s (C9), and `lib.rs` with the `//!` architecture doc,
   `#![forbid(unsafe_code)]`, `#![warn(missing_docs)]` and the module list.
6. **Edit** the workspace: root `Cargo.toml` (member, `[profile.dev.package.sim_motion] opt-level = 2`);
   `crates/sim_core/Cargo.toml` (dependency); `DESIGN.md` §2 graph (node and edges `ST→SMO`, `SM→SMO`, `SMO→SC`);
   charter §5 layer list; `crates/workspace_checks/src/checks.rs` `SIMULATION_CRATES` and `LIBRARY_CRATES`,
   `rng_draws.rs` `DRAW_CHECKED_CRATES`; C7's float allowlist entries in `crates/workspace_checks/tests/charter.rs`
   for moved files (path rewrite); `.github/workflows/ci.yml` (`-p sim_motion` in the determinism and wasm lines);
   `crates/gate/suites.ron` (`downstream["sim_motion"]` = `sim_core/@fast`, `sim_core/@slow`,
   `sim_fixtures/@fast`; the command globs `crates/{sim_types,sim_map,sim_motion,sim_core,sim_fixtures}/**`; the
   wasm check's `-p sim_motion`; the triggers and rule paths that name moved files, rewritten by `pathmap.tsv`;
   `boundary.guarded` gains `sim_motion`).
7. **Verify** (the script's last step, also run by CI's charter checks): no file of `pathmap.tsv` remains at its old
   path; every new path exists; `cargo metadata` lists `sim_motion` with exactly the dependencies of §5.2.

The script does not format; the WP that runs it runs `cargo fmt --all` as a separate commit, so a replay produces
the same tree.

### 5.4 Tests of the new crate (charter §4.2)

- **Unit tests:** every moved file's in-file `#[cfg(test)]` module moves with it, unchanged.
- **Integration tests** through `sim_motion`'s public API, written in WP-M1 (they cannot be moved: every movement
  test in `sim_core/tests` drives `SimWorld`):
  - `crates/sim_motion/tests/contact_solver_api_tests.rs`: the solver on synthetic bodies (two bodies overlapping,
    a fixed body, a ring of eight), deterministic output pinned as fixed-point raw values;
  - `crates/sim_motion/tests/horizon_api_tests.rs`: the Horizon primitives and one pass on a synthetic band;
  - `crates/sim_motion/tests/rules_tests.rs`: the movement rules parse from the shipped catalog file, and a bad
    value is a typed `MotionRulesError`.
- `docs/guides/test-gates.md` gains a `sim_motion` row (C15): subject "the contact solver, the Horizon passes and
  the movement rules through the public API", files the three above.
- The `sim_core` movement tests stay in `sim_core/tests` (they test `SimWorld` behaviour).

### 5.5 What does not move

- The throughput bench (`crates/sim_core/benches/throughput.rs`) stays: it runs `SimWorld::step`.
- The Horizon trial harness stays: `crates/sim_fixtures/src/{harness,trace}/` and the examples
  `crates/sim_core/examples/{movement_harness,crowd_trace,route_trace,matchup_trace}.rs` all drive `SimWorld`; trial
  scripts (`mkrule*.py`) that patch movement files use the new paths from `pathmap.tsv` for every trial registered
  after the move.

## 6. Part 3: the presentation audit

### 6.1 What is presentation-only, and where

| Item | Where | Lines | Reads | Verdict |
|---|---|---:|---|---|
| `RenderSnapshot` and its records | `sim_types/src/snapshot.rs` | 659 | plain data, not hashed | stays: it is the published boundary contract (§3.2) |
| `PlayerView` and ~30 `*View` records | `sim_types/src/player_view.rs` | 1628 | plain data, not hashed | stays (same) |
| Effect-display records | `sim_types/src/presentation.rs` | 469 | plain data, not hashed | stays (same) |
| Snapshot writer (tick phase 10) | `sim_core/src/world/snapshot.rs` | 1702 | `pub(crate)` `world.effects`, `world.presentation`, combat's weapon resolution | stays: would need new public accessors into private state |
| `PresentationWorkspace` | `sim_core/src/world/presentation.rs` | 690 | written from inside combat, effects and vision (`pub(crate)` hooks) | stays: needs hooks into private sim code |
| `write_player_view`, `preview_site` | `sim_core/src/player_view.rs` | 1025 | private `Knowledge::Player`, admission rules | stays: fog and admission are simulation rules (headless tests reach them) |
| Visual events (`pending_events.push`) | `combat_resolution.rs` (5), `transport/lifecycle.rs` (3), `world.rs` (2), `world/snapshot.rs` (2) | — | built inside private combat code | stays: no event hook without a redesign |
| `current_anim`, `last_hit_angle`, hit-flash counters | `sim_core/src/entity.rs:795-801` | — | hashed (`checksum/encoding.rs:472-475`); `current_anim` read by locomotion | stays: removal is a checksum schema bump, and `current_anim` is gameplay |
| `published_actions.rs` (`ActionSet`) | `sim_core/src/published_actions.rs` | 239 | catalog data only; used by `client/src/media.rs` and `asset_baker/tests/veo_cli_tests.rs` | **moves to `asset_baker`** (WP-P1) |
| Catalog display fields (`display_name`, `accent_srgb`, `PillarLook`/`MuzzleLook`, `silhouette`) | `sim_core/src/catalog*.rs`, `assets/catalog/*.ron` | — | not hashed; `get_by_name` matches `display_name` | stays (Q0258 answered (a), owner 2026-12-21) |
| `AIR_UNIT_ALTITUDE: f32` | `sim_core/src/world.rs:77` | 1 | used by the snapshot writer and combat's event sites | stays (C7 boundary, presentation output) |

No camera, audio, flipbook-key or minimap code exists in the simulation crates.

### 6.2 Why little moves

Charter §3.2 has the simulation publish `RenderSnapshot` and `PlayerView`, with floats only on the way out. The
writers are where that conversion happens, and they need the simulation's private state; moving them out would
either widen `sim_core`'s public API by dozens of accessors (making the boundary larger, which works against Part 1)
or move authoritative reads to the client (against §3.2). For the gate, a writer change is a boundary change and
should run the client suites, so moving writers buys nothing.

### 6.3 WP-P1: `published_actions` to `asset_baker`

`ActionSet` and its functions move to `crates/asset_baker/src/published_actions.rs` (the baker owns the media
contract); `sim_core`'s `pub use published_actions::ActionSet` and `world_api_surface_tests.rs`'s line for it are
removed; `client/src/media.rs` imports from `asset_baker`; `sim_core/tests/published_actions_tests.rs` moves to
`crates/asset_baker/tests/published_actions_tests.rs`. Gate effect: a change to which clips an archetype publishes
no longer runs the golden replays and the wasm check.

### 6.4 The client's simulation imports (for the boundary)

By frequency: IDs and math (`PlayerId`, `EntityId`, `UnitTypeId`, `SimScalar`, `SimVec2`, `Tick`, …); visual enums
(`ShapeKind`, `AnimState`, `WeaponVisualKind`, `SilhouetteClass`, …); snapshot and presentation records; `PlayerView`
records; commands (`PlayerCommand`, `UnitOrder`, `TickBundle`, …); core (`SimWorld`, `Entity`, the catalogs,
`WeaponSpec`, placement and production types, the ability slugs); map (`GameMap`, `SimMap`, `MapCell`, map format
and validation, vision, footprints). About 150 items across the three crates, which is why D-2 fingerprints the
whole public surface.

## 7. Tests

### 7.1 Part 1 (gate)

Unit tests in `crates/gate/src/boundary.rs` (synthetic sources):

1. A body-only edit of a `pub fn` gives an equal fingerprint; a signature edit does not.
2. A private field added to a `pub struct` changes the fingerprint; a private `fn` edit does not.
3. A `pub const` initializer edit changes it; a doc-comment edit does not; whitespace and comments do not.
4. `pub(crate)` items are excluded; a `#[cfg(test)] mod tests` edit does not count.
5. A trait `impl` added or removed changes it; a trait impl body edit does not.
6. A renamed file changes it.
7. A file that does not parse gives `Unstable(Parse)` (F-3).
8. Every F-row of D-7 yields `Unstable` with its own cause.

Unit tests in `select.rs`: pruning by reason (D-4) on a synthetic catalog: a downstream-only client target is
pruned; the same target also named by a rule, a trigger, its own file or a non-guarded crate's contract stays; the
digest target is added with `Reason::Boundary`; `full` and `quick` never prune.

Integration tests `crates/gate/tests/boundary_tests.rs`, with the **real gate binary** on a temporary Git
repository built from a small three-crate workspace fixture (`tests/fixtures/boundary_ws/`: `sim_a`, `client_b`
depending on it, a catalog with `boundary`), as `lane_run_tests.rs` builds its fixtures:

- T-B1: a body-only change of `sim_a` → `cargo gate explain --tier package` lists `client_b`'s downstream target
  as pruned and the digest target as selected;
- T-B2: a signature change → no pruning, cause "API of sim_a changed";
- T-B3: a changed digest file → no pruning, cause F-5;
- T-B4: `--no-boundary` → no pruning;
- T-B5: `package` run on T-B1's change writes a stamp whose `boundary_skipped` lists the pruned target, and a
  following `full` on the same tree runs that target (with `gate-full-reuse` landed; before it lands, `full` runs
  everything and the test asserts that);
- T-B6: `explain` on the real repository at `main` with a synthetic body-only change to `sim_core`
  (a commit in a scratch clone) prunes exactly the 9 targets of §1.1 and keeps the rule-selected ones.

`suite_catalog_tests.rs` (C22): the `boundary` section's checks of D-6.

### 7.2 Part 1 (simulation digest)

`crates/sim_core/tests/boundary_digest_tests.rs`: computes D-3's digest from the shipped assets and compares it
with the committed file; a second test proves the digest is sensitive: it plays the skirmish with one extra move
command at tick 100 and asserts that its scenario section differs (so a no-op digest cannot pass); a third asserts
that every `assets/scenarios/*.ron` file has a section (a new scenario without a digest fails).

### 7.3 Part 2 (move)

The move changes no behaviour, so the proof is that everything stays equal:

- every golden replay checkpoint byte-identical (`golden_replay_tests` in debug, release and on `wasm32-wasip1`),
  and the boundary digest file unchanged;
- the full gate green on the move commit's tree (it selects the complete suite: root `Cargo.toml` is `global`);
- `cargo check --target wasm32-unknown-unknown -p sim_types -p sim_map -p sim_motion -p sim_core`;
- throughput: `cargo bench -p sim_core --bench throughput` on the move tree and on its parent, alternated three
  times each under the gate lock; bar: every scenario's median within 3 % of the parent's (and in real time, as the
  charter requires);
- the charter checks with the new crate in every list (C1, C2, C7, C9, C14, C15);
- a replay test: `move.py` run twice on the same base produces identical trees (`git write-tree` equal), and run on
  a copy of `hz-wp115`'s tip it completes without error (it may then conflict on merge; that is measured, not
  required to be zero).

### 7.4 Part 3

WP-P1: `published_actions_tests` passes from `asset_baker`; `world_api_surface_tests` updated; the client builds;
the boundary digest unchanged.

## 8. Numbers: what each part saves

Measured from the 60 most recent package stamps in `~/scratch/gate-stamps/` (median wall per target) and the
`explain` outputs of §1.1:

| Change kind | Client-side targets pruned | Their test time (median, serial) | Also saved |
|---|---|---:|---|
| `sim_core` only, boundary stable | 9 | about 11.5 min (`battle_mode` 225 s, `skirmish_match` 148 s on the GPU lane, `battle_result` 142 s, `battle_flipbook` 109 s, `battle_cast` 53 s, the rest under 10 s each) | building 9 client test executables (each links Bevy); measured in WP-B4 |
| `sim_map` only, boundary stable | 4 | about 1 min (`runtime_battle_tests` 62 s, GPU) | 4 client test builds |
| `sim_types` only, boundary stable | 5 | about 25 s | 5 client test builds |

Added cost: the digest test (bar ≤ 90 s, runs on every simulation or data change) and the fingerprint (bar ≤ 5 s).

**Where it applies, honestly.** Under Q0252 the package gate runs on a daily batch tip that usually also changes the
client; then the client's own targets are selected by the client change and the skip saves nothing. The skip pays
on the `merge` gate of each simulation-only branch (Horizon landings, simulation bug fixes) and on batches made
only of simulation branches. Recommendation for the orchestrator (procedure, not code): when a day has several
simulation-only branches, batch them apart from client branches. In the 15 latest package stamps the client side
held 65–80 % of target minutes, but those were mixed trees.

**Part 2 saves little gate time:** a `sim_motion` change still selects all of `sim_core`'s tests downstream. Its
value is structural: a 16,400-line pure crate with an API tested without `SimWorld`, and an incremental `sim_core`
rebuild that no longer recompiles the solver when only world code changed (about 14 % of `sim_core`'s lines).
**Part 3 saves almost nothing** beyond WP-P1's golden runs for media-rule changes.

### 8.1 Amendment 1 (WP-B4, 2026-12-20): `explain` with and without the skip over the last 60 simulation-only commits

**Method.** The window is the 60 newest non-merge commits of `origin/main` (`e253f2eb`) that change `sim_types`,
`sim_map` or `sim_core` and none of `client`, `asset_baker`, `client_diagnostics` (2026-12-13 to 2026-12-19, back to
`3b4f5b1b`), plus the three simulation-only landings among the last 60 first-parent merges (`9cba5539`, `2acbe298`,
`55fb917a`). For each commit *C* with parent *P*, a scratch tree takes *P* (and, on the other side, *C*) and adds
the WP-B3 `boundary` section and the WP-B2 digest test with its committed fixture, identically on both sides, so
F-5 never fires; then `cargo gate explain P'..C' --tier package` runs once as is and once with `--no-boundary`
(the gate binary of `gate-boundary-wp3` `0ab339e2`; no test ran). In all 63 pairs the target counts differ by exactly
the pruned count. The digest file is therefore **assumed unchanged**: the skip counts below are an upper bound, which
the next table narrows by what each commit touched. Times are the medians of the 60 newest package stamps
(`~/scratch/gate-stamps/`), summed serially as in §1.1 and CPU in brackets; a gate overlaps lanes, so wall in a real
run is lower. Raw outputs: `~/scratch/gate-boundary-wp4/out/`, tables `analysis.txt`, `rows.json`.

| Of the 60 commits | Commits | Pruned targets per commit | Summed median test time saved |
|---|---:|---:|---:|
| API of a guarded crate changed (F-4: `sim_map` 10, `sim_core` 6, `sim_types` 3, several 8); nothing pruned | 27 | 0 | 0 |
| Public API unchanged (`Boundary: stable`) | 33 | 4 to 13 (mean 7.2) | 262 min (551 CPU) |
| ... of which a golden fixture, catalog, map or scenario file changed: the digest moves and is re-recorded, so F-5 says unstable | 8 | 5 (mean) | 50 min, **not** saved |
| ... of which no simulation `src` and no data file changed: the digest cannot move | 5 | 4 to 9 (mean 8) | **47 min** (100 CPU), sure skips |
| ... of which only `src` changed, subject `test`/`docs`/`style`/nav test removal (outputs very likely unchanged) | 11 | 4 to 13 | **124 min**, plausible skips |
| ... of which only `src` changed, subject `fix`/`feat`/revert of a movement change (digest unknown without running it) | 9 | mostly 9 or 4 | 40 min, unknown |

So **5 of 60 commits (8 %) are sure skips, up to 16 (27 %) are plausible, at most 25 (42 %) if every src-only commit
left the digest alone**; the 27 commits that change an API (45 %) and the 8 that re-record data never skip. The
plausible-skip saving is about 171 min of median serial test time over the 16 commits (mean 10.7 min each; a
`sim_core`-only commit prunes 9 targets, `sim_map` 4, `sim_types` 5, and 13 when a map change selects more). Targets
pruned, by number of the 33 stable commits: `pipeline_presentation_tests` 27, `simulation_diagnostics_tests` 27,
`battle_result_tests` 26, `player_presentation_tests` 24, `battle_mode_tests` 23, `battle_flipbook_tests` 21,
`runtime_catalog_tests` 19, `battle_cast_tests` 18, `skirmish_match_tests` 18, `editor_core_tests`,
`editor_entity_placement_tests`, `mesher_golden_tests`, `runtime_battle_tests` 8 each, `headless_tests` 1. Of the
three simulation-only landings, one (`9cba5539`, 9 targets, 11.6 min) is stable and two change an API: the
`merge` gate of a landing skips in about one landing in 60 first-parent merges (3 of 60 are simulation-only at all),
which confirms §8's "where it applies": the skip pays on per-branch gates and on batches of simulation branches only.

**Client build time saved** (one warm target, debug profile, `nice -n 15`, `CARGO_BUILD_JOBS=6`, the machine at load
average 57 to 105 under other agents' gates, so wall times are noisy; CPU is steadier). After a body-only edit of
`sim_core/src/lib.rs`, rebuilding exactly what the gate would build for the nine pruned targets
(`cargo test --locked --no-run -p client --test` of the eight client targets, and `-p asset_baker --test
runtime_catalog_tests`):

| Run | `sim_core` test build (shared, kept) | 8 client targets (saved) | `runtime_catalog_tests` (saved) |
|---|---|---|---|
| 1 (load about 105) | 11.7 s wall, 11.3 s user | 33.8 s wall, 26.0 s user, 8.8 s sys | 100.8 s wall, 287 s user (first `-p asset_baker` build: rebuilt dependencies for its feature set) |
| 2 (load 57 and falling) | 14.2 s wall, 9.3 s user | 84.1 s wall, 36.6 s user, 10.5 s sys | 27.5 s wall, 18.3 s user |

The saving is **about 45 to 55 s of CPU, 1 to 2 min of wall, per skipped package or merge run** (run 2 and run 1's
client figure; the 287 s of run 1 is a one-time feature rebuild and not counted). It is small beside the 11.5 min of
test time; the real saving is the tests.

**S-B2 (CI check, read-only `gh`).** CI runs only on pushed tips, so there is no per-commit result: the 63 commits are
covered by the first completed run on a tip that contains them. Run `49991776846` (tip `3c65d190`, 2026-12-17) covers
55, `50477809611` (`9cba5539`) 6, `50220705763` (`7e21f12b`) 2; all three are red.
- `49991776846`: ten client targets failed, **two of them pruned ones** (`client/battle_flipbook_tests`,
  `client/skirmish_match_tests`). All ten, and `client/editor_app_tests`, `lab_scene_tests` and
  `sync_allocation_count_tests` in its other shards, were killed by the per-target memory limit (13.0 to 13.8 GiB, "its
  process tree held ... past the per-target limit of 13.0 GiB", also on the alone-rerun): B-388's client-memory failure,
  which hit dozens of client targets in earlier runs of unrelated commits too (for example `49886832749` on 2026-12-16
  fails `battle_cast_tests`, `battle_mode_tests`, `battle_result_tests`, `battle_flipbook_tests`, ...). No assertion
  failed.
- `50477809611`: `sim_map/pathfinding_properties` (a `sim_map` target, never pruned). `50220705763`: memory kills of
  `sync_allocation_count_tests`, `editor_app_tests`, `lab_scene_tests` (none pruned).
- CI on `732139d9` (`50499654758`, 2026-12-19) is green and contains all 63 commits, so every pruned target passed on
  the final tree.

**Verdict: S-B2 does not trigger.** No pruned target failed on an assertion for any of the 63 commits; the only failures
of pruned targets (two, in one run) were the CI memory kills that fail those targets whatever the commit holds, and
they passed on the later green tip. `boundary: Some` stays on. Caveats for the orchestrator: CI resolves batches, not
commits, so this is evidence on tips only; and the digest could not be computed without running tests, so the skip
counts are bounds (5 sure, 16 plausible, 25 at most). The first real merge gates with the skip on (`explain` prints
`Boundary:` and the pruned list) are the next evidence; any later red pruned target adds a rule or digest section (R-1).

## 9. Work packages and sequencing

### 9.1 Work packages

| WP | What | Size | Depends on | Model |
|---|---|---|---|---|
| WP-B1 | Gate: `boundary` catalog section (disabled: `None`), `boundary.rs` fingerprint and verdict, reason-based pruning, `Reason::Boundary`, `explain`, stamp field, `--no-boundary`; tests §7.1 (T-B5's `full` half as "runs everything" until `gate-full-reuse` lands) | M (about 700 + 700 test lines; `crates/gate` only) | `gate-priority` and `gate-full-reuse` landed or merged in (both edit `runner.rs`, `stamp.rs`) | Opus |
| WP-B2 | Simulation digest: `boundary_digest_tests.rs`, shared golden driver as `crates/sim_core/tests/support/golden.rs` (loaded with `#[path]` by both tests), the committed `boundary_digest.ron`, the "boundary digest" path rule | M (about 500 + 150 lines; `sim_core` tests, `suites.ron`) | none (parallel with WP-B1) | Opus |
| WP-B3 | Turn on: `boundary: Some(…)` in `suites.ron`, guide text (§4.2), C22 row, T-B5 with the delta `full` | S | WP-B1, WP-B2 | Sonnet |
| WP-B4 | Evidence: `explain` with and without the skip on the last 60 simulation-only commits of `main` (how many would skip, which targets), the client build time saved on one warm target; numbers into §8 as an amendment (done 2026-12-20, §8.1) | S (no code) | WP-B3 | Sonnet |
| WP-M1 | Move script and dry run: `tools/moves/sim_motion/{move.py,pathmap.tsv,README.md}`, run on a scratch branch from `main`, the new crate's integration tests and docs, all §7.3 checks on the scratch branch; **not landed** | L (script about 400 lines; about 400 test and doc lines) | Q0257 answered (a) (2026-12-21); **scheduled after cleanroom WP-C8** (orchestrator's order, §10) | Opus |
| WP-M2 | Landing: run `move.py` on the window's tip (§9.2), `cargo fmt` commit, full gate, throughput bar, land as the first commit of the next batch | M | WP-M1, the window | Opus |
| WP-M3 | Clean-up: replay `move.py` on every branch still in flight that touches moved files; after the last replay, remove `tools/moves/sim_motion/move.py` (the README and `pathmap.tsv` stay as the record) | S | WP-M2 | Sonnet |
| WP-P1 | `published_actions` to `asset_baker` (§6.3) | S | none (avoid batches with WP-M2) | Sonnet |

### 9.2 When the move lands (R-6)

Trials L (`hz-wp106`), G″ (`hz-wp111`), M (`hz-wp113`) and O (`hz-wp115`) each run against a `git archive` of a
hashed `BASE` and land, if they pass, a hashed diff written against `main`'s movement paths. A move between `PREREG`
and landing would make that diff inapplicable without rewriting it, which breaks its hash.

- **The window opens** when each of the four has its verdict read and either its passed code landed on `main` or its
  trial stopped or withdrawn, and no other Horizon trial has hashed a `PREREG`. The orchestrator checks this from the
  Horizon plan's WP table.
- **In the window**, WP-M2 runs `move.py` on the then-current `main` (or batch tip), lands it as the first commit of
  that day's batch, and the orchestrator announces the new paths in `common.md` (the `pathmap.tsv` link).
- **Planning rounds for later trials** register their `BASE` after WP-M2 lands; a planning round that must start
  earlier registers against the pre-move tree, and the window then waits for it.
- **WP-M1 runs at any time** (it lands nothing), so the window costs one landing day, not a build round.
- **Other branches in flight** that edit moved files (any non-trial movement work) replay with
  `python3 -I tools/moves/sim_motion/move.py && git commit -am "replay sim_motion move"` and then `git merge
  origin/main` (WP-M3; `tools/moves/sim_motion/README.md` states this).

### 9.3 Order

WP-B1 ∥ WP-B2 ∥ WP-M1 ∥ WP-P1 → WP-B3 → WP-B4; WP-M2 in the window (§9.2), after WP-B3 if both are ready (so the
move's `suites.ron` edit adds `sim_motion` to `boundary.guarded`); WP-M3 after WP-M2. Charter §6: at most two
building agents at once; WP-B1 and WP-B2 first.

## 10. Decisions for the owner

Both answered by the owner on 2026-12-21 and closed (`docs/questions/closed/0257-sim-motion-scope.md`,
`0258-presentation-catalog-fields.md`; bookkeeping round `q-close-1221b`):

- **Q0257 (a), decided:** `sim_motion` takes the pure half now; the world-bound half stays in `sim_core`, and its
  redesign is planned only if a later need appears (not (b)'s separate plan). D-8 stands as written. **Order
  (orchestrator, 2026-12-21):** WP-M1 (the move script and its dry run) is scheduled **after the clean-room plan's
  WP-C8** (`Cleanroom` becomes the default), not before. The plan's start gate still holds: the §9.2 window opens when
  each Horizon trial has its verdict or is stopped. The clean-room plan's §12.1 stops trials L, G″, M and O, and trial
  O is also **cancelled** by the owner's answer to Q0255 (b) (Horizon Amendment 62's `S-H174`), so no Horizon trial
  is left between a `PREREG` and its verdict. The clean-room plan's D-14 (new pure files go to `sim_motion` if the move landed first, otherwise the
  path map gains them) applies unchanged.
- **Q0258 (a), decided:** the presentation-only catalog fields (`display_name`, `accent_srgb`, `PillarLook`,
  `MuzzleLook`, `silhouette` overrides) stay in the catalog files `assets/catalog/*.ron`; no
  `presentation.ron` is created, and a rename or colour change stays one edit in one file (§6.1's table row).

## 11. Out of scope and recorded decisions

- **Narrowing the API fingerprint** to the items the client names (path resolution through re-exports): deferred;
  the whole-surface fingerprint is conservative and cheap (D-2).
- **A boundary between `sim_motion` and `sim_core`** (skipping `sim_core`'s suites when `sim_motion`'s API and the
  goldens are unchanged): deferred; the same machinery could serve it, but `sim_core`'s tests are where movement
  behaviour is proved.
- **The world-bound movement half** (a world-context redesign): Q0257 (b), not planned here.
- **Moving the snapshot and view writers, the visual events or the hashed presentation fields** (§6.1): not planned;
  a checksum schema bump or new private hooks for no gate gain.
- **Workspace LTO** for cross-crate inlining: not changed; `#[inline]` with a rationale only if the bar fails.
- **Building the base tree to compute its digest:** rejected (D-1).
- **A presentation crate** for `RenderSnapshot`/`PlayerView`: not planned; the types are the boundary contract in
  `sim_types`, and a crate move would add a layer without moving any selection.
- **B-404, B-405:** not needed, released.

## 12. Risks and stop rules

| Id | Risk | Mitigation |
|---|---|---|
| R-1 | A client test would have failed on a skipped target although API and digest are unchanged (behaviour the digest does not sample, for example a command sequence only a client test issues) | The curated rules keep the known crossing points (D-4); `full` on `main` before every push and CI run everything (R-3); WP-B4 measures how often a skip would have hidden a red CI run in the last 60 commits; any such miss adds a rule or a digest section in the same commit (the gate blueprint's step 4) |
| R-2 | `syn` cannot parse syntax of the pinned toolchain | F-3: no skip, the verdict says why; `syn` updated in a separate change |
| R-3 | The digest test is slow or flaky | Bar ≤ 90 s; it plays fixed scenarios with no input, so it is as deterministic as the golden replays |
| R-4 | Every catalog or map data change now needs a digest re-record | Same burden as the golden replays, which already re-record on such changes; the failing test prints the file to copy |
| R-5 | The move loses inlining and throughput | §7.3 bar; `#[inline]` with a rationale where measured |
| R-6 | An in-flight branch cannot replay the move cleanly | The script is deterministic and run on the branch before the merge; conflicts remain only where the branch and the move edited the same `use` lines |
| R-7 | `gate-full-reuse` counts a pruned target as passed | T-B5 on the real binary |

Stop rules:

- **S-B1:** WP-B2's digest test exceeds 120 s, or two runs on one tree differ: stop, report, amend (D-3's sections
  are narrowed by an amendment, never silently).
- **S-B2:** WP-B4 finds a commit whose skipped target failed in CI: the skip stays off (`boundary: None`) until the
  missing rule or digest section is added and the study re-run.
- **S-M1:** a golden checkpoint or the digest changes in WP-M1's dry run: the move is not pure; stop and report the
  file that caused it.
- **S-M2:** the pure set needs any item that takes `SimWorld`, `Entity` or a catalog type, or more than 120
  `pub(crate)` items must become `pub`: stop and amend the inventory (§5.1) rather than widen the crate.
- **S-M3:** the throughput bar fails after `#[inline]` on the measured hot functions: stop; the move does not land.

## Amendment 1 (2026-12-19, orchestrator scoping under charter §8): WP-P1 is not a pure file move

**What was found.** `sim_core/src/published_actions.rs` holds, besides `ActionSet`, the inherent methods
`UnitCatalog::publishable_actions`, `UnitArchetype::can_ever_move` and `UnitArchetype::can_ever_be_armed`. A crate
cannot add inherent methods to another crate's types, and two `sim_core` tests used the rule
(`full_match_tests.rs`, `coven_catalog_tests.rs` T-C4) although `sim_core` cannot depend on `asset_baker`
(charter §5, C1). §6.3 assumed a plain move.

**Decision (option A).**

- `ActionSet` and the rule move to `crates/asset_baker/src/published_actions.rs`; the three methods become free
  functions `publishable_actions(&UnitCatalog, &UnitArchetype)`, `can_ever_move(&UnitArchetype)` and
  `can_ever_be_armed(&UnitArchetype)`, re-exported at the crate root with `ActionSet`. Every call site (baker
  `placeholders`, `media_audit`, `prompts`, `veo_plan` and their tests; `client/src/media.rs`,
  `runtime_media_tests.rs`, `round2_visual_tests.rs`) calls the free functions. The rule's text is unchanged.
- `sim_core`'s `pub mod published_actions`, `pub use published_actions::ActionSet` and the `ActionSet` lines of
  `world_api_surface_tests.rs` are removed.
- `published_actions_tests.rs` moves to `crates/asset_baker/tests/`, and T-C4 joins it, loading
  `sim_core/tests/support/twin_map.rs` with `#[path]`.
- The skirmish driver of `full_match_tests.rs` (constants, catalog loading, `Script`, `Played`, `Plays`, `advance`,
  `play`, `play_pairs`) is extracted unchanged to `crates/sim_core/tests/support/full_match.rs` (items made `pub`,
  `dead_code` allowed), loaded with `#[path]` by `full_match_tests.rs` and by the new
  `crates/asset_baker/tests/published_actions_match_tests.rs`, which keeps the containment check over the scripted
  match for both seeds. `full_match_tests.rs` keeps its other assertions.
- `asset_baker` gains the dev-dependency `sim_map` (a layer before it, so C1 holds); `sim_fixtures` was one already.
- `crates/gate/suites.ron` gains the path rule "full-match and twin-map test support": a change to either support
  file selects the two `asset_baker` targets that load it.

**Tests.** Pure move: golden replays, `full_match_tests` and `coven_catalog_tests` unchanged in outcome; the moved and
new `asset_baker` tests pass; `world_api_surface_tests` passes without `ActionSet`. Rejected: option B (drop the
full-match containment, losing harvest and construction coverage); keeping the rule in `sim_core` with only the type
moved (impossible, the rule returns it).
