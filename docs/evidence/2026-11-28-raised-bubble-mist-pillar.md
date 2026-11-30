# Evidence: Raised Bubble on a Mist Pillar, the Logic Landed by WP-R

Verification record for plan [`2026-11-28-raised-bubble-mist-pillar`](../plans/2026-11-28-raised-bubble-mist-pillar.md)
as it lands on `main`: step (a), WP-R, of plan
[`2026-11-30-unit-matte-v2-and-glass-landing`](../plans/2026-11-30-unit-matte-v2-and-glass-landing.md) §7, on branch
`matte-wp-r`. The review this follows is
[`2026-11-29-raised-bubble-mist-pillar-review`](../reviews/2026-11-29-raised-bubble-mist-pillar-review.md).

## 1. Commits

| WP | On `matte-wp-r` | From the branch | Summary |
|---|---|---|---|
| WP1 | `c8d6b6e6` | `43ff71b9` (pre-rebase `3773c1da`) | `sim_core::catalog::raised_body` (`RaisedBody`, `PillarLook`, `MuzzleLook`), nine typed `CatalogError` variants, structure refusal. Its `units.ron` hunk (the Tripod's block) is undone by the fix-up |
| WP2 | `9cd06d35` | `ffa5fd0e` (pre-rebase `7c55f0f4`) | `client::raised::{looks,ground,lift}`, the lift at `battle_pipeline/driver.rs` and `session.rs`, the foot ring and hidden tether in `indicators.rs`, pillar-capsule picking and foot box selection in `battle_input/mod.rs` |
| WP3 | `85a4e741` | `8a2828dd` (pre-rebase `8e133bc5`) | `client::raised::{planes,ripple}`, foot placement in `effects/struck.rs` and `effects/systems.rs`, the underside muzzle in `effects/beams.rs` and `effects/struck.rs` |
| — | `3e1e28fe` | `2e50d595` | `bend: None` in U-6's `ProjectileVisual` literal |
| fix-up | the commit after `3e1e28fe` | — | `cargo fmt`; F-12; no raised archetype in `units.ron`, the owner-tuned block in `crates/client/tests/data/raised_body_fixture.ron`; U-1 and I-1 rewritten (plan Amendment 1) |

Not landed: WP4 (`e40ef757`, pre-rebase `7b4f6fc9`: the pillar shader, material, children, shell `body` lane and
GPU tests). It waits for step (d), WP-P: a raised unit with media and the F-6 rewrite.

## 2. Tests run on the WP-R tree

Run on 2026-11-29/30 on this server, tree of fix-up `3b1e5a06`, each `cargo test` under `flock -o ~/scratch/gate.lock`
(logs in `~/scratch/matte-wp-r/`):

| Command | Result |
|---|---|
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | green |
| `cargo test -p sim_core --lib` | 442 passed, 2 ignored. Includes U-1 (`catalog::raised_body::tests`, six tests, among them `shipped_catalog_has_no_raised_body_and_an_authored_block_loads` and `structures_refuse_raised_body`) |
| `cargo test -p sim_core --test golden_replay_tests` | 4 passed: every golden checkpoint unchanged |
| `cargo test -p sim_core --test runtime_catalog_tests` | 58 passed |
| `cargo test -p client --lib` | 635 passed. Includes U-2 (`raised::ground`), U-3 (`raised::lift`), U-5 (`raised::planes`), U-6 (`effects::struck`), U-7 (`raised::ripple`), U-8 (`indicators`), U-9 (`battle_input::raised_pick_tests`), U-10 (`effects::beams`, `effects::struck`) |
| `cargo test -p client --test runtime_assets_tests` | 11 passed, among them I-1 `i1_raised_looks_follow_catalog_files_and_shipped_catalog_raises_nothing` |
| `cargo test -p client --test sync_steady_state_tests` | 22 passed |
| `cargo test -p client --test sync_allocation_count_tests` (Valgrind) | 22 passed |
| `cargo test -p client --test render_pool_tests` | 12 passed |

**World identity.** The shipped catalog is unchanged (`units.ron` as on `main`), and `raised_body` is never copied
to an entity or hashed. Besides the goldens, `matchup_trace` (release) played `12a_colossus_vs_6_marines` (the
Tripod's battle) and `1a_stalker_vs_roach` on seeds 1 and 7 from builds of `main` (`d828222e`) and of WP-R: every
output file (`seed_*_ticks.csv`, `seed_*_units.csv`, the per-seed and summary reports) is byte-identical
(`diff -r`, output in `~/scratch/matte-wp-r-spot/`).

**Not run here:** GPU tests; the landed commits add none. `cargo gate quick` result: see the hand-back of WP-R;
`cargo gate package` is the verifier's.

## 3. Media (Q0157)

The owner answered the media question "Don't create new videos"
([Q0157](../questions/closed/0157-thermal-tripod-raised-media.md), filed on the branch as Q0153). No clip was
generated, and none stands in for the Tripod (charter §1.2). The Tripod is not raised in production data
(Amendment 1), so nothing about it changes on `main`.
