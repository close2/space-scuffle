# AGENTS.md — Charter

Binding rules for everyone working on **Space Scuffle**, a deterministic real-time strategy game in Rust. Section
numbers are stable because code and data cite them. `[CI: …]` names the check that enforces a rule
([`docs/guides/charter-checks.md`](docs/guides/charter-checks.md)); untagged rules are for judgement. Read a guide
under `docs/guides/` only when the task touches its subject.

## 1. Quality

### 1.1 No shortcuts in code
- No `todo!()`, `unimplemented!()`, `TODO`/`FIXME`/`XXX`, `.unwrap()` or global mutable state. [CI: clippy, C3, C13]
- Library crates return typed `thiserror` enums; an `expect` message starts with `invariant:`; the simulation
  crates never discard a fallible result with `let _ =`. [CI: C10, C12, C14]
- Never read, print or commit the .env files or the tmp directory in the repository root: they hold credentials.

### 1.2 No faked media or systems
- Never pass off code-drawn shapes, a moved still or dummy data as real media or a real service. When a key, tool
  or asset is missing, say so and stop that task; do not write a silent fallback.
- Interim placeholders are allowed only when listed in `assets/media/interim_placeholders.ron` (Q0223).
  [CI: `placeholder_tests.rs`]

## 2. Code clarity
1. Every file begins with a `//!` comment saying what the module owns. [CI: C4]
2. Public items have `///` docs that give units and coordinate spaces. [CI: missing_docs]
3. Code that trades clarity for speed carries a `// PERFORMANCE RATIONALE:` block with `Why:`, `What:` and
   `Trade-off:` lines ([`docs/guides/performance-rationale.md`](docs/guides/performance-rationale.md)). [CI: C11]
4. No production function exceeds 100 lines. [CI: clippy, C8]

## 3. Determinism and data

### 3.1 Simulation crates (`sim_types`, `sim_map`, `sim_core`)
- Bit-identical results on Linux, Windows, macOS ARM64 and `wasm32`. Authoritative state uses `SimScalar`,
  `SimVec2` and `SimAngle`, never floats; no `HashMap`, `HashSet` or clocks; all randomness comes from the seeded
  `ChaCha8Rng` in `SimWorld`. [CI: C7, C9, C25, determinism jobs]
- No dependency, even transitive, on `bevy`, `wgpu`, `winit`, `egui`, `naga`, windowing or audio. [CI: C2]
- Every benchmark scenario runs at least in real time (25 ticks per second). [CI: throughput job]

### 3.2 Client (`client`, `asset_baker`)
- `client` changes the `SimWorld` only by submitting `PlayerCommand`s, and presents it from `RenderSnapshot` and
  `PlayerView`. Fixed-point values become `f32` only on the way to presentation.

### 3.3 Data-driven catalog
- No Rust code names a unit, structure, faction, weapon class or armour class; they live in `assets/catalog/` and
  `assets/scenarios/` and are read at run time. [CI: C5, C6]
- Mechanics are optional capability components on `UnitArchetype`, never branches on a `UnitTypeId`.
- Battle and preview synchronization allocates nothing in steady state. [CI: `sync_allocation_count_tests.rs`]

## 4. Testing
1. **Test what can break.** A new algorithm or mechanic gets unit tests for its edge cases and one integration test
   through the public API; a bug fix gets the test that would have caught it. Do not write tests that restate the
   implementation, and do not add a test file per work step. [CI: C15 for the subjects in
   [`docs/guides/test-gates.md`](docs/guides/test-gates.md)]
2. **Local gate: `cargo gate quick`,** on the tree you push, after merging `main`. When the simulation changed,
   also run the golden replay test (`golden_replay_tests.rs`) and re-record it in the same commit if the change
   is meant to move it.
3. **Everything else runs on CI:** `cargo gate full` with the GPU, valgrind, cross-platform and throughput jobs
   runs on every push to `main`. [CI: C16, C22] When CI is red, whoever pushed fixes forward or reverts the same
   day; nobody stacks unrelated work on a red `main` for longer than that.
4. Do not run `cargo gate full` or the heavy suites locally unless you are reproducing a CI failure.

## 5. Crate graph

The crate graph is acyclic, and every crate is in exactly one of three lists: [CI: C1]

- **Layers:** `sim_types` → `sim_map` → `sim_core` → `opponent` → `lockstep` → `asset_baker` → `client` → `client_diagnostics`.
  A crate depends, normally or for tests, only on crates before it.
- **Test support:** `sim_fixtures` and `workspace_checks` are never a normal dependency of another crate.
- **Standalone:** `gate` has no workspace dependency in either direction.

`DESIGN.md` §2 draws the graph and says what each crate owns.

## 6. How work is done
1. **One agent per task.** The agent that takes a task reads the code, decides the design, implements, tests and
   pushes. There is no separate planning, verifying or orchestrating agent, and no always-on session; a coordinator,
   when one is used, only picks the next task and writes a brief of at most 50 lines.
2. **Plans are short and optional.** Write a plan (at most 200 lines, in `docs/plans/`, with one row in
   `docs/plans/README.md`) only for a new subsystem or a change of the checksum format. Everything else is
   explained in the commit message: what changed, why, how it is tested. Plans are not amended; a changed decision
   goes in the commit that changes it. [CI: C18]
3. **Existing plans and evidence are history.** Nothing under `docs/plans/` or `docs/evidence/` dated before
   2026-12-21 is required reading or kept up to date, and no new files are added to `docs/evidence/`; measurements
   and captures stay under `~/scratch`.
4. **Prototype a new algorithm first** under `tools/prototypes/<name>/`, then port the chosen design. **Step back from pathing
   and movement** after every third added rule, at least weekly: would another algorithm make the rules unnecessary? No
   new rule before that is answered. [`docs/guides/prototyping.md`](docs/guides/prototyping.md) has both.
5. **Trunk-based.** Short branch, merge `main`, local gate, push to `main`. No batches, no stamps, no branch over two days old.
6. **Keep context small.** One landable change per task; a brief names the files and line ranges to read. Read ranges and log
   tails, not whole files. At about 400k tokens, write a state file of at most 40 lines and let a fresh session go on. Use
   the cheapest model that can do the task.

## 7. Shared server
Development runs on a shared VM. The commands and limits are in
[`docs/guides/gpu-and-disk.md`](docs/guides/gpu-and-disk.md); read it before the first build or GPU run.

- Each worktree builds into `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree-name>`. Remove the worktree
  and its target directory when the branch is merged. Large files go under `~/scratch`.
- `cargo gate` takes the gate lock itself; never run two heavy builds or test runs beyond the guide's memory
  headroom.
- Correctness GPU work may use software Vulkan (`lavapipe`). The physical GPU is for speed and GPU measurements,
  one command at a time under `with-gpu-lock`; GPU tests lock it themselves through
  `crates/client/tests/support/gpu_run.rs`.

## 8. Scope and the owner
- **Work serves the current milestone** in [`docs/milestone.md`](docs/milestone.md), or fixes something the owner
  reported. Each week ends with something the owner can play or watch.
- **Agents decide; the owner is asked rarely.** File a question in `docs/questions/open/`
  ([`docs/questions/README.md`](docs/questions/README.md)) only for money, the look and feel of the game, or the
  scope of a milestone, always with the default you follow meanwhile, and never wait for the answer. Every other
  decision is the agent's and is recorded in the commit message.
- **StarCraft II is the starting point, not a test suite.** New mechanics start from patch 5.0.14 values and
  behaviour. Closing differences is low priority: one is fixed when the owner notices it in play or when it blocks the
  milestone; nobody searches for differences, and the bug register in `DESIGN.md` §4 takes no new entries for unobserved ones.
  Good, natural movement outranks keeping the winner of a close matchup. The owner's sanctioned deviations are in
  `docs/questions/closed/0052-sanctioned-sc2-deviations.md`.

## 9. How this charter is checked
`[CI: …]` names a clippy lint, a job of `.github/workflows/ci.yml`, a test, or a check `Cn` of
`crates/workspace_checks/tests/charter.rs`. A rule without a tag is applied by judgement. Keep this file under 120
lines: detail belongs in a guide, and a rule nobody would miss gets deleted.
