# Evidence: Raised Bubble on a Mist Pillar (WP1–WP6)

Verification and status record for plan [`2026-11-28-raised-bubble-mist-pillar`](../plans/2026-11-28-raised-bubble-mist-pillar.md) on branch `feat/raised-bubble-mist-pillar`. The owner-tuned WebGL2 prototype lab is archived under [`raised-bubble-glass-lab/`](raised-bubble-glass-lab/).

## 1. Implementation commits (WP1–WP4)

| WP | Commit | Summary |
|---|---|---|
| WP1 | `3773c1da` | `sim_core::catalog::raised_body` (`RaisedBody`, `PillarLook`, `MuzzleLook`, typed `CatalogError` validation) and `tripod_annihilator` `raised_body` block in `assets/catalog/units.ron` (no snapshot schema, golden, or simulation change). |
| WP2 | `7c55f0f4` | `client::raised::{looks,ground,lift}` (`RaisedLooks`, 25-sample `body_ground`, per-snapshot `lift_raised_records` and `lift_attack_snapshots` at `battle_pipeline/driver.rs`), `indicators.rs` foot ring / hidden tether, pillar-capsule picking and foot box-selection in `battle_input/mod.rs`. |
| WP3 | `8e133bc5` | `client::raised::{planes,ripple}` (`StrikePlanes`, `FootRippleState`), `effects/struck.rs` foot-circle placement, `effects/beams.rs` and `launch_from_shooter` underside muzzle origins, `effects/systems.rs` foot-hit ripple recording. |
| WP4 | `7b4f6fc9` | `assets/shaders/mist_pillar.wgsl` and `client::raised::pillar` (`MistPillarMaterial`, split column/sheet proxies, critically damped lean filter, `9 × 9` terrain height grid, presence scaling, `ShellUniformGpu::body` 80-byte layout, `lower_glass_hit_glow` in `bubble_dome.wgsl`), render-pool children/reset, steady-state, valgrind allocation, and `raised_body_gpu_tests.rs` (`G-1..G-8`). |

## 2. Verified on this dev machine

- **Unit tests (`U-1..U-12`):** catalog `raised_body` parsing/validation and structure rejection (`crates/sim_core/src/catalog/raised_body.rs`); `body_ground`, snapshot/attack-snapshot lift, critically damped lean filter, `StrikePlanes`, foot placement, ripple glow, indicator poses, pillar-capsule picking, underside muzzle, `9 × 9` height grid, and `MistPillarUniformGpu` / `ShellUniformGpu` (80 B) naga reflection (`crates/client/tests/round2_visual_tests.rs`).
- **Integration & steady-state tests (`I-1..I-5`, `S-1`, `S-2`):**
  - `I-1`: `i1_shipped_catalog_drives_raised_looks_and_reacts_to_file_edits` (`crates/client/tests/runtime_assets_tests.rs`).
  - `I-2`: `test_every_shipped_shader_composes_and_validates_in_every_variant` and `test_mist_pillar_and_shell_uniform_naga_reflection` (`crates/client/tests/round2_visual_tests.rs`).
  - `I-3` / `I-4`: `BubbleUniformGpu` (192 B) and simulation determinism / snapshot schema unchanged.
  - `I-5`: `i5_parked_raised_entity_reused_by_ground_hides_pillar_and_resets_state_and_reverse` (`crates/client/tests/render_pool_tests.rs`).
  - `S-1`: `raised_units_steady_state_and_standing_pillar_writes_nothing` (`crates/client/tests/sync_steady_state_tests.rs`).
  - `S-2`: `raised_combat_frames_allocate_nothing` under Valgrind DHAT (`crates/client/tests/sync_allocation_count_tests.rs`).
- **Offscreen GPU pixel tests (`G-1..G-8` on `lavapipe`):** `raised_body_end_to_end_g1_to_g8` (`crates/client/tests/raised_body_gpu_tests.rs`) passed on `lavapipe` using the test overlay `crates/client/tests/data/raised_body_fixture.ron` (copying `tripod_annihilator`'s authored `raised_body` block onto a fixture archetype with installed media):
  - `G-1` raised centroid altitude above ground marker
  - `G-2` mist column present and tinted toward owner colour
  - `G-3` cliff-straddling foot mist and smoothed bubble height
  - `G-4` downward mist flow cross-correlation shift over 0.4 s
  - `G-5` walking foot lean trailing bubble motion
  - `G-6` foot-hit ripple luminance peak and decay on lower glass
  - `G-7` hidden presence suppresses pillar pixels
  - `G-8` split column/sheet depth sorting against small units in front of and behind the foot
- **Charter & workspace checks:** `cargo test -p workspace_checks` (C1–C24, including C18–C22) passes on the final docs commit.

## 3. Deferred to main machine before merge (§6.5)

- **Physical RX 580 visual captures (`G-1..G-8` on `radv` and §6.5 captures):** NOT run on this dev machine (no physical RX 580 gate run here; per owner instruction, the main machine will run the physical GPU verification and visual inspection before merging).
- **Frame-time budget gate (§6.5):** the `<= 1.5 ms` per frame delta at 1920×1080 with 12 raised units on the RX 580 was NOT measured on this dev machine and remains to be checked on the main machine before merging.

## 4. Media scope (WP6 / Q0153)

- Per closed owner question Q0153 ("Don't create new videos"), **no Veo clips were generated** in WP6.
- `tripod_annihilator` retains no production Veo media and stays unavailable in production battle admission (`ClientMediaError::Unavailable`), with **no stand-in clip or procedural asset under `assets/`** (charter §1.2).
