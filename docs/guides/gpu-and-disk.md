# Guide: GPU and Disk on the Shared Development Server

This guide holds the operating detail of charter §7 (`AGENTS.md`). The charter states the rules; this guide says
how to follow them, and binds like the charter. It was moved out of `AGENTS.md` word for word (Q0084, Q0085).

## The machine

Development runs on a shared VM. Its physical **AMD Radeon RX 580** (Ellesmere, `/dev/dri/renderD128`, driven by
`radv`) is shared with another autonomous agent user, and the machine also has software Vulkan (`lavapipe` /
`llvmpipe`).

## Using the GPU

- **Use the physical GPU.** It is the default for every GPU task: rendering, visual checks, validation runs and GPU
  tests. The other users need it only about 1% of the time, so do not avoid it.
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
- **Software Vulkan is the fallback, not the default.** Use `lavapipe` only where no physical GPU exists (CI) or to
  reproduce a CI result exactly. It needs no lock:
  ```bash
  WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json <command>
  ```
  `WGPU_BACKEND=vulkan` is required in both commands: `VK_ICD_FILENAMES` only filters Vulkan drivers, and without it
  wgpu may fall back to its OpenGL backend, which runs on the physical GPU through `radeonsi` with no lock. The ICD
  files are `radeon_icd.json` and `lvp_icd.json`; the `*.x86_64.json` names some distributions use do not exist on
  this server.
- **GPU tests lock the GPU themselves, one test child at a time.** `crates/client/tests/support/gpu_run.rs` runs
  each GPU test child on the physical GPU (`radv`). A child that only reads its own pictures renders offscreen,
  with no window and no display. A child that needs a window presents through a headless KWin
  (`kwin_wayland --virtual --xwayland`), which composites on the same GPU inside the child's lock; where KWin, Xwayland or
  `XDG_RUNTIME_DIR` is missing, the harness uses `xvfb-run` with `MESA_VK_WSI_DEBUG=sw` and says so. On `lavapipe` windowed children
  stay on Xvfb, because KWin would composite on the physical GPU without the lock.
  `SPACE_SCUFFLE_GPU_TEST_DISPLAY=kwin` or `=xvfb` forces the display and never falls back. The harness
  takes `/run/lock/gpu.lock` (or its fallback, above), the lock `with-gpu-lock` uses, just before the child
  starts, and releases it once the child and every process it started are gone, so other users get the GPU between children. Run `cargo test --workspace` as it is and never wrap it in
  `with-gpu-lock`; the harness detects that and fails. A child waits up to `GPU_LOCK_TIMEOUT` (default 290 s) for
  the lock and then has 120 s to finish. Where the radeon driver, a usable render node or `with-gpu-lock` is missing,
  as on CI, the harness uses `lavapipe` with no lock. `SPACE_SCUFFLE_GPU_TEST_DRIVER=lavapipe` reproduces CI on this
  server, and `=radv` fails instead of falling back.

## Memory and concurrent test runs

- **Gates take the gate lock by priority (owner decision Q0252, items 2 and 5).** `cargo gate` takes the gate lock
  (`~/scratch/gate.lock`, `crates/gate/src/gate_lock.rs`) itself. Waiters do not race: each writes a ticket into
  `~/scratch/gate.lock.queue/` and only the first in service order tries the lock, landings (`merge`) before
  `quick` before `package` and `full`, earliest arrival first within a priority (`crates/gate/src/gate_queue.rs`).
  A waiter that crashed leaves a ticket the next reader removes once its process is gone. The unit tests of
  `gate_lock.rs` and `gate_queue.rs` and `crates/gate/tests/gate_lock_tests.rs` pin the order, the admission below
  and the clean-up.
- **One `quick` gate may run beside a `package` or `full` gate.** It is admitted when the slice's `anon` is below
  the threshold when it starts: `SPACE_SCUFFLE_GATE_BESIDE_ANON_GIB` (default 70 GiB of the 90 GB slice limit; `0`
  turns it off), read from the `memory.stat` named by `SPACE_SCUFFLE_GATE_ANON_STAT` (default: the gate's own
  limited cgroup, here `/sys/fs/cgroup/user.slice/user-1002.slice/memory.stat`). Every `quick` and `merge` gate
  also holds the side lock `~/scratch/gate.lock.side`, so at most one `quick` gate runs and a landing runs alone.
  The admitted gate's lanes then follow the live reading as every gate's do. GPU tests still take the GPU lock one
  test child at a time.
- **Run other workspace `cargo test` runs and heavy measurements through the queue:** `cargo gate lock -- <command>`
  queues as a `package` gate (`--as quick` or `--as merge` for another priority) and exits with the command's
  status. A bare `flock ~/scratch/gate.lock …` still excludes gates but bypasses the queue, so a waiting `flock`
  can take the lock ahead of a landing; use it only where the gate tool cannot build. Before other heavy runs,
  check the `anon` line of the slice's `memory.stat` and keep it below about 70 GiB of the 90 GB limit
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
