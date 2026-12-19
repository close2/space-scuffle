# Q0252: Gate throughput — batch gates, lock priority, build cache, shorter and concurrent gates

- **Asked:** 2026-12-19 (owner, in a side chat; filed by the orchestrator so the decision lives in the questions system)
- **Blocking:** no
- **Default until answered:** none; the owner decided in the chat

## Question

The lanes-and-gates setup of Q0250 still left builder lanes idle for hours and a gate backlog of about 20–30 hours
(one package gate per branch, first-come lock, one gate at a time). What should change?

## Answer (owner, 2026-12-19)

1. **Batch gates.** Stop the separate per-branch package gates. Green branches are merged into one batch branch
   (`batch-<date>`) with `origin/main`; one quick and one package gate run on that tip, then one landing. At most one
   batch package gate per day. Agents queue the quick gate only; the package gate runs only on the orchestrator's batch
   tip.
2. **Lock priority.** Landings (merge gates) and quick gates are served before package gates (merge > quick > package),
   not first come, first served; the gate tool and its lock wrapper change accordingly. `gate-docs-drift` (stamps carry
   over docs-only drift) lands first, so docs-only landings become near-free.
3. **Build cache (mbx).** Adopt mbx without finishing its trial; revert if it misbehaves. Partial trial results
   (plain workspace clippy 1,590 s, mbx cold 206 s) are recorded. Safety limit: mbx for agent builds, clippy and quick
   gates only; package, merge and full gates (the stamp authority) stay on plain cargo until mbx has a clean record
   (risk: ext4 hard links into the store — a write through a target link corrupts it and could give a false green).
4. **Shorter gates.** Land `gpu-lavapipe-default` (in the batch). Move `client/sync_allocation_count_tests` (valgrind,
   ~50 min) and `sim_core/horizon_guard_tests` (~40 min) from the package tier to the full tier in
   `crates/gate/suites.ron`; the full tier still runs on `main` and on CI.
5. **Concurrent gates.** A quick gate may run beside a package gate while the slice's anonymous memory stays below
   ~70 GiB (gates peak at 9–46 GiB of the 90 GB limit). This amends charter §7's "one gate at a time"; charter §7,
   `docs/guides/gpu-and-disk.md` and the gate lock change accordingly.
6. **Lanes.** Never declare builder lanes idle while owner-free work exists that needs no gate (resume paused stacks
   whose question was answered, measurements, plans, diagnoses). Build agents keep building and add to the next batch.

## Resolution

Recorded by the orchestrator on 2026-12-19. Items 1, 3 and 6 are orchestration procedure (agent briefs); items 2, 4
and 5 are built by a gate-tooling branch that also amends charter §7 and the GPU-and-disk guide, landing in the next
batch. Item 1's first batch is `batch-1219a` (hz-wp99, hz-wp108, hz-plan61, gpu-lavapipe-default).
