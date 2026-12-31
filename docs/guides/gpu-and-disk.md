# Guide: GPU and Disk on the Shared Development Server

This guide holds the operating detail of charter §7 (`AGENTS.md`). The charter states the rules; this guide says
how to follow them, and binds like the charter. It was moved out of `AGENTS.md` word for word (Q0084, Q0085).

## The machine

Development runs on a shared VM. Its physical **AMD Radeon RX 580** (Ellesmere, `/dev/dri/renderD128`, driven by
`radv`) is shared with another autonomous agent user, and the machine also has software Vulkan (`lavapipe` /
`llvmpipe`).

## Using the GPU

- **The physical GPU is for speed and GPU performance (Q0250).** Correctness work (GPU tests, visual checks,
  validation runs, review renders whose timing does not matter) may run on `lavapipe` with no GPU lock. Use the RX 580
  where it makes a run faster, or where real GPU performance is measured: the frame-budget measurement, performance
  captures, and tests that assert a GPU-time budget. Those name the physical GPU (`radv`) and never report a
  `lavapipe` time as a GPU time. The other users need the GPU only about 1% of the time, so do not avoid it when it
  is the faster choice.
- **Hold the GPU lock per command, never for hours.** Wrap each command that runs on the physical GPU in
  `with-gpu-lock`, and release it between tasks so the other users get a short slot. Lock one test process or one
  capture at a time, not a whole test suite or session. A wait of a few seconds for the lock is normal. Unlocked use
  risks VRAM contention, driver resets, and skewed timings. This includes running `client` or any other binary with
  no driver selected, because Vulkan may then pick the physical GPU.
  ```bash
  WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.json with-gpu-lock <command>
  ```
- **The lock's timeout is 600 seconds by default.** `with-gpu-lock` takes an exclusive `flock` on
  `/run/lock/gpu.lock` and releases it when the command exits. It no longer passes the lock to the command it runs,
  so a process the command leaves behind cannot hold it, and it logs every acquisition, timeout and release to
  `/run/lock/gpu-lock.log` (Q0060). Raise it with `GPU_LOCK_TIMEOUT=1200` only for a single long command, such as a
  frame-budget measurement.
- **The lock directory falls back only on a single-user host.** The shared server's `/run/lock` is writable, so the
  shared lock stays `/run/lock/gpu.lock`, with its queue and log beside it. Where `/run/lock` is not writable, as on
  the owner's notebook, which has no shared GPU and one GPU user, the GPU test harness
  (`crates/client/tests/support/gpu_run.rs`, `GpuLockPaths`) uses `$XDG_RUNTIME_DIR/gpu-lock/gpu.lock`, with the
  queue `$XDG_RUNTIME_DIR/gpu-lock/gpu.queue` and the log `$XDG_RUNTIME_DIR/gpu-lock/gpu-lock.log` beside it, and
  creates that directory with mode 0700. The host's `with-gpu-lock` must resolve the same directory; it may name the
  fallback lock expanded or by the variable, as above. The repository does not carry the script. Where neither directory is usable,
  a GPU test child on the physical GPU fails, naming both places, and never runs unlocked.
- **Takers are served in order of arrival.** `with-gpu-lock` and the GPU test harness
  (`crates/client/tests/support/gpu_run.rs`) each take a ticket in `/run/lock/gpu.queue`, and only the earliest live
  ticket tries the lock, so a series of holds cannot starve a waiting test child (B-136 fixed, Q0088). Exclusion is
  still the `flock` on `/run/lock/gpu.lock`, so no pause between holds is needed.
- **Software Vulkan needs no GPU lock.** `lavapipe` is CI's only driver and serves every correctness run here
  (`/run/lock/gpu.lock` is never taken for it, because no shared hardware is used):
  ```bash
  WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json <command>
  ```
  `WGPU_BACKEND=vulkan` is required in both commands: `VK_ICD_FILENAMES` only filters Vulkan drivers, and without it
  wgpu may fall back to its OpenGL backend, which runs on the physical GPU through `radeonsi` with no lock. The ICD
  files are `radeon_icd.json` and `lvp_icd.json`; the `*.x86_64.json` names some distributions use do not exist on
  this server.
- **GPU tests choose their driver per use.** `crates/client/tests/support/gpu_run.rs` runs every GPU test child.
  A child is a *correctness* child (every builder but the `physical_*` ones) or a *physical* child
  (`physical_gpu_command`, for a test that asserts a GPU-time budget, such as the minimap's M-B2, or that tests a
  present path only the physical GPU has, the headless KWin). `SPACE_SCUFFLE_GPU_TEST_DRIVER` decides the driver:
  - unset or `auto`: correctness children run on `lavapipe` (the driver measured faster for the gate's GPU targets,
    note `docs/plans/2026-12-18-gpu-lavapipe-default.md` §4) with no GPU lock, and on `radv` only where `lavapipe` is
    missing; physical children run on `radv` where the radeon driver, a usable render node and `with-gpu-lock`
    exist, and on `lavapipe` otherwise (CI), where the harness prints a `WARNING:` line and the test records its
    figures without asserting a budget;
  - `radv`: every child on the physical GPU, failing instead of falling back;
  - `lavapipe`: every child on `lavapipe`, exactly as CI runs.
- **On `lavapipe` a test process runs as many children at once as libtest runs tests,** and that is one unless
  `--test-threads` or `RUST_TEST_THREADS` says more (B-407). Each software child renders on every core, so a plain
  `cargo test`, whose libtest default is one thread per core, would run several at once, each several times slower,
  and overrun the 300 s run limit on a loaded host. The harness therefore queues `lavapipe` children in the test
  process (`SoftwareSlots` in `gpu_run.rs`, in order of arrival, no file and never `/run/lock/gpu.lock`) and sizes
  the queue by the explicit thread count, so a target that `crates/gate/suites.ron` caps at `test_threads: Some(4)`
  keeps its four children at once, each a whole client in host memory; those caps keep a target within the memory
  headroom below. The wait for a slot comes before the child starts, so it never eats the child's run limit; it is
  at most `GPU_LOCK_TIMEOUT` (default 1800 s), and an expired wait names the children that hold the slots. The
  ledger records it as `software_wait_s` (`lock=software-slot`), apart from `lock_wait_s`, the shared lock's wait. A child that only reads its own pictures renders offscreen, with no window and no display. A windowed
  child on `lavapipe` presents under Xvfb (`xvfb-run`), never under KWin, which would composite on the physical GPU
  without the lock.
- **Physical children lock the GPU one at a time.** On `radv` a windowed child presents through a headless KWin
  (`kwin_wayland --virtual --xwayland`), which composites on the same GPU inside the child's lock; where KWin,
  Xwayland or `XDG_RUNTIME_DIR` is missing, the harness uses `xvfb-run` with `MESA_VK_WSI_DEBUG=sw` and says so.
  `SPACE_SCUFFLE_GPU_TEST_DISPLAY=kwin` or `=xvfb` forces the display and never falls back. The harness takes
  `/run/lock/gpu.lock` (or its fallback, above), the lock `with-gpu-lock` uses, just before a `radv` child starts,
  and releases it once the child and every process it started are gone, so other users get the GPU between
  children. Run `cargo test --workspace` as it is and never wrap it in `with-gpu-lock`; the harness detects that and
  fails. A child waits up to `GPU_LOCK_TIMEOUT` (default 290 s) for the lock and then has 120 s to finish (300 s on
  `lavapipe`).
- **The harness writes the lock log like `with-gpu-lock` (B-413).** For each `radv` child it appends to the lock
  directory's `gpu-lock.log` (`/run/lock/gpu-lock.log` on this server) an `ACQUIRE` line once it holds the lock, a
  `RELEASE` line when the child is gone and a `TIMEOUT` line when a wait expires, in the script's format
  (`<UTC time> ACQUIRE user=<u> pid=<pid> wait_ms=<n> cmd=<cmd>`, `RELEASE ... rc=<n> dur_ms=<n> ...`, `TIMEOUT ...
  timeout=<n>s ...`), so the other users see a test child in the shared log. `pid` is the test process's, which holds
  the lock for the child's run; `cmd=` reads `[<test binary>: <label>] <the child's command line>`. A test process
  killed mid-run leaves an `ACQUIRE` with no `RELEASE`. A failed write is said on stderr and does not fail the test.
  `lavapipe` children take no physical lock and write nothing.
- **The gate follows the driver.** `cargo gate` reads `SPACE_SCUFFLE_GPU_TEST_DRIVER` once: with `radv` its `gpu`
  targets keep one GPU lane, because their children wait for the lock anyway; otherwise they share every lane
  within the memory budget, and a `gpu` target's memory estimate comes only from stamps of the same lane policy
  (a target with none runs alone once and is measured).

## Memory and concurrent test runs

- **Gates take the gate lock by priority (owner decision Q0252, items 2 and 5).** `cargo gate` takes the gate lock
  (`~/scratch/gate.lock`, `crates/gate/src/gate_lock.rs`) itself. Waiters do not race: each writes a ticket into
  `~/scratch/gate.lock.queue/` and only the first in service order tries the lock, landings (`merge`) before
  `quick` before `package` and `full`, earliest arrival first within a priority (`crates/gate/src/gate_queue.rs`).
  A waiter that crashed leaves a ticket the next reader removes once its process is gone. The unit tests of
  `gate_lock.rs` and `gate_queue.rs` and `crates/gate/tests/gate_lock_tests.rs` pin the order, the admission below
  and the clean-up.
- **One `quick` gate may run beside a `package` or `full` gate.** It is admitted when the slice's `anon` is below
  the threshold when it starts: `SPACE_SCUFFLE_GATE_BESIDE_ANON_GIB` (default 50 GiB of the 70 GiB slice limit; `0`
  turns it off), read from the `memory.stat` named by `SPACE_SCUFFLE_GATE_ANON_STAT` (default: the gate's own
  limited cgroup, here `/sys/fs/cgroup/user.slice/user-1002.slice/memory.stat`). Every `quick` and `merge` gate
  also holds the side lock `~/scratch/gate.lock.side`, so at most one `quick` gate runs and a landing runs alone.
  The admitted gate's lanes then follow the live reading as every gate's do. GPU tests still take the GPU lock one
  test child at a time.
- **Run other workspace `cargo test` runs and heavy measurements through the queue:** `cargo gate lock -- <command>`
  queues as a `package` gate (`--as quick` or `--as merge` for another priority) and exits with the command's
  status. A bare `flock ~/scratch/gate.lock …` still excludes gates but bypasses the queue, so a waiting `flock`
  can take the lock ahead of a landing; use it only where the gate tool cannot build. Before other heavy runs,
  check the `anon` line of the slice's `memory.stat` and keep it below about 50 GiB of the 70 GiB limit
  (`memory.current` also counts reclaimable page cache).
- **The matting tool runs on the CPU only, inside its own environment.** `tools/matting/run` keeps its Python, packages
  and caches under `MATTING_HOME` (default `~/scratch/matting-env/`): about 0.8 GiB for the model-free frame, about
  3.7 GiB with the model group and the weights. The model-free frame needs about 1.2 GiB per clip. `matanyone2_haze`
  needs about 3 GiB per job and the threads it is given (`--threads`, all of them for about 6 min per clip), so run one
  job at a time and check the headroom above before starting one; `tools/matting/README.md` states the measured
  figures.
- **The media pipeline's memory rules** (GPU test loops, gate runs, matting jobs, memory-capped units) are in
  [`docs/guides/media-pipeline.md`](media-pipeline.md) §4.

## Disk

- **Hot build output goes on the home disk; large files go on `~/scratch`.** The home disk (NVMe, with a per-user
  quota; check it with `quota -s`) holds the repository, active worktrees and hot build output. The main checkout's
  own `target/` stays in the checkout, and every agent worktree builds into a separate target directory,
  `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree-name>`. Large logs, captures, rendered sheets, corpora
  and gate stamps belong under `~/scratch`, a slow spinning disk for cold, large, sequential files. Remove a worktree
  and its target directory once its branch is merged.
