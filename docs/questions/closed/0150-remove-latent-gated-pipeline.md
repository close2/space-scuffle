# Q0150: Delete the unused new-movement code (the `Gated` pipeline) now that the redesign has ended?

- **Asked:** 2026-11-28 (plan `2026-12-03-movement-work-on-solver` §4.3)
- **Blocking:** no
- **Default until answered:** (b). The code stays on `main`, switched off. Movement changes keep its tests green
  and do not judge it.

## Background

The redesign's contact layer was merged switched off (`contact.pipeline: Gated`, plan `2026-11-27-gated-movement`
WP1) so that it could be measured. Under your Q0147 answer it will not ship, and no further redesign round follows.
It still costs every movement change something:
- its tests (the `*_under_gated` tests and its catalog checks) must stay green;
- its `gated` section stays in `movement_rules.ron`;
- its paths sit beside today's in the solver.

The branches `gated-wp2`, `gated-wp2-eval` and `contact-layer-a` keep the full work either way.

## Options

- **(a) Delete it** in one package: the `Gated` variant, its code paths in the solver, the `gated` catalog section,
  its tests, and any checksum field only it uses. The kept branches and `main`'s history keep it recoverable.
  Every shipped world plays exactly as before, which the package proves. The older `Legacy` pipeline stays: many tests use it as a
  reference.
- **(b) Keep it switched off (default).**

Recommendation: (a). The project is a teaching reference, and a pipeline that cannot ship is a trap for readers. It
also makes every remaining movement change smaller to test.

## Answer

- **Option (a): Delete the unused `Gated` pipeline from `main`** (its variant, solver paths, `gated` catalog section, tests, and any `Gated`-only checksum fields) in one package, keeping `Legacy` as the test reference and relying on the kept branches and git history if ever revisited.

## Resolution

Done under option (a) by package WP-G0 of plan `2026-12-03-movement-work-on-solver` (Amendment 2, item 3), branch
`gated-delete-g0`; evidence [`2026-12-03-gated-deletion`](../../evidence/2026-12-03-gated-deletion.md).

- **Deleted:** the `Gated` variant of `MovementPipeline`, `GatedRules` and the `gated` section of
  `movement_rules.ron` with its validation; the solver's `Gated` paths (C′-1's rings and bands, E-2's enemy bound and
  application zero, C′-3's terrain transfer, the band restore) and their buffers, with the `const G` copy of the solve;
  the collision phase's `Gated` bodies and probes; the movement phase's attacking-at-start snapshot; the `Gated`-only
  probes `MovementProbes` and `SimWorld::enemy_pair_push`; and their tests (the C′ section of
  `contact_solver_tests.rs`, the `Gated` tests of `movement::solver` and `movement_rules`, and two `Gated` tests of
  `harness_tests.rs`). About 3,700 lines.
- **Kept:** `Legacy`, as the tests' reference; the determinism probe (`set_movement_order_rotation`), which every
  pipeline uses. The measurement tables keep the columns of the deleted probes, written empty, so tables written
  before and after line up. No intent code was `Gated`-only on `main`.
- **Worlds:** no hashed state was `Gated`-only, so the schema stays at 66 and no golden moved. Every `Solver` and
  `Legacy` world measured is byte-identical to `main` (evidence §3).
- A file that still names `Gated` or a `gated` section is now refused at load
  (`a_file_naming_the_deleted_gated_pipeline_is_refused`). The work stays on the branches `gated-wp2`,
  `gated-wp2-eval` and `contact-layer-a`.
