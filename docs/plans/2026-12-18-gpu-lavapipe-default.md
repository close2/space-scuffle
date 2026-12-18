# Note: the physical GPU only for speed or GPU performance (Q0250)

A short note under charter §6 (test infrastructure and a charter change across several files, no simulation change,
no golden, no schema). Owner, Q0250 (2026-12-18): "physical GPU is only to improve performance, or if real GPU
performance is needed. it shouldn't be a requirement otherwise."

## 1. What changes

- **Charter §7 and `docs/guides/gpu-and-disk.md`.** Correctness GPU work (GPU tests, visual checks, validation runs)
  may run on `lavapipe` without the GPU lock. The physical RX 580 is used where it makes a run faster or where real
  GPU performance is measured (frame budgets, performance captures, the tests that assert a GPU-time budget); those
  name it. Every rule about holding `with-gpu-lock` per command stays for physical-GPU use.
- **The GPU test harness** (`crates/client/tests/support/gpu_run.rs`):
  - D-1. A command states what it needs: `GpuUse::Correctness` (every existing builder) or `GpuUse::Physical`
    (new builders, for a test that measures real GPU time or exercises a path only the physical GPU has, such as
    the headless KWin present). The driver is chosen once per test process and use.
  - D-2. `SPACE_SCUFFLE_GPU_TEST_DRIVER` keeps its values. `radv` and `lavapipe` force a driver for every use and
    never fall back. `auto` (unset) picks, for correctness, the driver §4 measured faster when the host has it,
    and the other one otherwise; for physical use it picks `radv` when every `radv` prerequisite is present, and
    otherwise `lavapipe` with a `WARNING:` line saying that nothing is measured (CI has no physical GPU, so a
    budget is recorded there and not asserted, as before).
  - D-3. On `lavapipe` no child takes the lock, so a target's children run at once up to its `test_threads`; the
    catalog's caps bound the memory.
- **The gate** (`crates/gate`):
  - D-4. The GPU lane follows the driver. When the gate's environment forces `radv`, `gpu` targets keep their one
    dedicated lane (L-1, L-3a). Otherwise their children run on `lavapipe` by default and take no lock, so `gpu`
    targets are admitted on every lane like other targets, against the memory budget (`GpuLanes::Shared`).
  - D-5. A stamp records which lane policy produced its peaks (`gpu_lanes`, absent in older stamps, read as
    `Serial`). A `gpu` target's memory estimate is taken only from stamps of the current policy, because a
    `lavapipe` child keeps its textures in host memory; a `gpu` target with no estimate of its policy runs alone
    (L-2) once, and its peak is then recorded.
- **Tests that measure GPU time use `GpuUse::Physical`:** M-B2 (`minimap_gpu_tests`) and the KWin session tests of
  `gpu_validation_tests`.

## 2. Why

Under charter §7 every GPU test child ran on the RX 580 one at a time under the shared lock, so the GPU lane
serialised and windowed children timed out on the lock when the host was loaded (B-394). The owner removed the
requirement (Q0250). Plan `2026-11-17-gpu-test-readback` Amendment 6 estimated from bounds, not a run, that the
lane design of its D-9 would make the gate slower on `lavapipe`; this note measures the shared-lane design directly
before picking the default (§4).

## 3. How it is tested

- Harness unit tests (`gpu_validation_tests.rs`, pure functions, no GPU): the selection matrix for both uses and
  every request, the physical-use warning, and that a forced driver never falls back.
- Gate unit tests (`schedule.rs`): under `Shared`, `gpu` jobs run on general lanes beside other jobs within the
  budget, and no lane is reserved; under `Serial`, the existing lane rules are unchanged. Stamp tests: estimates
  are filtered by policy and an old stamp parses as `Serial`. CLI tests: the policy follows the variable.
- `cargo gate quick`, and the GPU targets of §4 on both drivers.

## 4. Measurement

Pending at the commit of this note; the result, the default it picks and the peak memory are recorded here in the
commit that implements D-2.

## 5. Out of scope

- `LP_NUM_THREADS` stays Mesa's default (one thread per CPU).
- CI keeps forcing `lavapipe` and one lane.
- Review captures and the frame-budget measurement (`frame_budget` binary, not its smoke test) stay on `radv`, as
  their own instructions say.
