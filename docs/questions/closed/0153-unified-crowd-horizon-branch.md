# Q0153: What should happen with the `unified-crowd-horizon` movement branch?

- **Asked:** 2026-11-28
- **Blocking:** no
- **Default until answered:** (a) Horizon stays on its branch; work built on today's `Solver` continues

## Question

Branch `origin/unified-crowd-horizon` (3 commits on `cd11ec75`) adds a new movement pipeline, `MovementPipeline::Horizon`,
switches it on, and re-records the goldens and the matchup matrix. A review against the movement rules already in force
(review branch `horizon-review`, development seeds only; no acceptance or held-out seed touched) found:

| Check | Horizon | Bar | Result |
|---|---|---|---|
| Throughput, 64x64 with 400 units | 42 ticks/s (the branch's own figure) | ≥ 50 on every row (Q0093) | Fail |
| Throughput, the 67-caster row | 45 ticks/s | ≥ 50 | Fail |
| Friendly crowd overlap, battles 26/28/29 | mean largest overlap 98.8 / 99.3 / 99.6 % of the radius sum (bodies on top of each other) | ≤ 10 % mean, no seed > 15 % (F-2′) | Fail; Solver measures 10–28 % |
| Hold Position units moved | 0 | 0 | Pass |
| Attackers pushed out of their weapon band by friends | 29 ticks over battles 26–29 | 0 (owner rule, 2026-11-29) | Fail (small) |
| Enemy pushes | 0 | 0 | Pass |
| Matrix expectations | 10 failures in 1,464 runs | — | Better than Solver's re-base |

The cause of the stacking: two engaged friends of equal priority get contact shares (0, 0), so overlapping attackers
are never pulled apart (`horizon_pass.rs` around lines 193–195 and 766–771). The review also lists the charter issues:
- inline tuned constants that differ from the branch's own plan;
- swallowed math errors (`unwrap_or`);
- no `PERFORMANCE RATIONALE` blocks;
- battle 26's claim rewritten to "colossi mostly win", against the Q0149 restatement "zerglings win every run".

The zig-zag measure (T1), the three tests that stopped `gated-wp2`, the goldens on four builds and the package gate were
not run yet. Q0147 (a) said "no further solver redesign rounds"; this branch is one, so it needs your decision.

## Options

- **(a) Keep it on its branch (default).** Work on `Solver` continues (wall clearance WP2/WP3, the colossus walk-under,
  deleting `Gated`). Horizon can return later with the fixes and a full acceptance pass.
- **(b) Fix and re-judge now.** An implementation agent fixes the listed issues on the branch: separate engaged
  friends within their band, about +20 % throughput, the band clamp on every friend correction, the constants as data,
  the diagnostics and the rationale blocks. The full acceptance pass (T1 on the registered seeds, hard checks, overlap,
  cost, the three `gated-wp2` tests, the held-out seeds) then decides. Movement work on `Solver` pauses until the verdict.
- **(c) Something else.**

Recommendation: (b) only if Horizon's direction is what you want long term, since it supersedes Q0147 (a); otherwise (a).

## Answer

- **Option (a): Keep `Horizon` on its branch.** Continue movement work built on today's `Solver` (wall clearance WP2/WP3, Colossus walk-under, Interceptor strafing, deleting `Gated`). Another agent will take another look at the `unified-crowd-horizon` branch separately.

## Resolution

Closed (a) on 2026-11-28 by the orchestrator. `unified-crowd-horizon` and the review branch `horizon-review` stay
unmerged as the record; movement work continues on `Solver` (`docs/plans/2026-12-03-movement-work-on-solver.md`). The
owner's note that another agent will review the branch separately creates no package here.

Reopened in effect by the owner's request of 2026-11-30; see plan `2026-11-28-unified-crowd-horizon` Amendment 7.
