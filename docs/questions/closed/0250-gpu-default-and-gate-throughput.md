# Q0250: Physical GPU as a requirement, and how to cut gate time

- **Asked:** 2026-12-18 (orchestrator, in the session chat)
- **Blocking:** no
- **Default until answered:** none; answered in the session

## Question

1. Charter §7 makes the physical RX 580 the default for every GPU task, so GPU tests run one child at a time under
   the shared GPU lock, and the windowed GPU tests time out when the host is loaded. Should that stay?
2. A package gate takes 4–5 hours and every branch gets one, and its merge gate re-runs the same targets after
   `main` moved only in docs. The orchestrator proposed:
   - (a) a green stamp stays valid when everything that landed since touches no test trigger (docs-only drift);
   - (b) one package gate per batch (integration branch) instead of one per branch;
   - (c) package gates only on the tips of stacked branches;
   - (d) one automatic `--resume` of a red package gate, the flake recorded;
   - (e) builders build at low priority and fewer jobs while a gate runs;
   - (f) GPU tests on `lavapipe` where the physical GPU is not needed;
   - (g) adopt `mbx` (shared Cargo build cache) if its trial passes.

## Answer

Owner, 2026-12-18: "physical GPU is only to improve performance, or if real GPU performance is needed. it shouldn't
be a requirement otherwise. apply all your proposals."

So: the physical GPU is used where it makes a run faster or where real GPU performance is measured (frame budgets,
performance captures); it is no longer required for correctness tests, which may run on `lavapipe` without the GPU
lock. Proposals (a)–(f) are adopted; (g) is decided by the bars of the `mbx` trial (Q0243).
