# Evidence: Natural Soap-Film Glass with Baked Clip Mattes (WP1–WP5)

Verification and status record for plan [`2026-11-28-natural-soap-film-glass`](../plans/2026-11-28-natural-soap-film-glass.md) (including Amendment 1) on branch `feat/raised-bubble-mist-pillar`. The owner-tuned WebGL2 prototype lab is archived under [`raised-bubble-glass-lab/`](raised-bubble-glass-lab/).

## 1. Implementation commits (WP1–WP5)

| WP | Commit | Summary |
|---|---|---|
| WP1 | `49915b65` | `crates/asset_baker/src/matte.rs` (quadratic border backdrop fit, edge-seeded 4-connected background flood fill, island bridging, soft edge, boundary temporal median, despill, edge padding, quality gate), `MatteParams` in `assets/catalog/media_style.ron`, provenance v2 (`MatteRecord`, `MatteOutcome`), B-1..B-7, B-11. |
| WP2 | `66830d34` | Natural soap-film glass in `assets/shaders/bubble_dome.wgsl` (`env()`, thin-film interference, analytic back wall, `team_tint` and `team_lower_glow`, `lower_glass_hit_glow`, D-12 signal mapping), `FilmOptics` + `GlassStyleGpu` (`@group(2) @binding(5)`), `AlphaMode::Premultiplied`, retired `BubbleUniformGpu` lanes zeroed at 192 B, smog golden re-record (`C-3`), `soap_film_gpu_tests.rs` (`G-1`, `G-3`). |
| WP3 | `253d7541` | Re-baked all 36 provenance-tracked atlases with baked studio mattes (Amendment 1 thresholds + post-median padding fix), `bake_integrity_tests.rs` (`B-8..B-10`), `runtime_media_tests.rs` (`C-4`), G-4 GPU test adjustments. |
| WP4 | `a6923a0f` | `assets/shaders/glass_shadow.wgsl` light-projected glass-shadow decal (`35%` centre darkening + `0.6 R` caustic ring, faded by `1 - driven.z`), `NotShadowCaster` on unit spheres, `GlassShadowMarker` pool child, `C-5`, `C-6`, `G-5`. |
| WP5 | (this commit) | `G-2` (real shipped matted atlas no-holes check) and `G-6` (side-by-side `PlayerId(0)` / `PlayerId(1)` team readability at default and farthest zoom) in `crates/client/tests/soap_film_gpu_tests.rs`, plus `As built`, `DESIGN.md`, and this evidence record. |

## 2. WP3 re-bake summary (36 provenance atlases + 3 legacy/demo)

- **Scope:** All **36 provenance-tracked atlases** (`92` states/morphs) were re-baked from their recorded clips under `assets/videos/`, preserving each atlas's framing (`Letterbox`, `ReframedLetterbox`, `CenterCrop`) and `seam` setting. Three non-provenance atlases (`psi_grey`, `rhino_beetle`, `concept_video`) remain untouched and opaque.
- **Outcomes across the 92 states/morphs:**
  - **85 matted** (`MatteOutcome::Matted`)
  - **4 override skips** (`burrow_scorpion-burrowed`: `overrides: { "burrow_scorpion-burrowed": Off }`, keeping the dirt mound opaque)
  - **3 quality-gate skips** (`mothership_carrier`: border fit RMS `43.8–49.6` milli above `quality_max_rms: 0.035` due to studio floor gradient/shadow; within SR-3 limit of `<= 5`)
- **SR-2 RGB determinism (`ffmpeg 7.1.5 -> n9.1`):** interior opaque RGB delta `<= 1.0742` across all re-baked atlases.
- **B-9 enclosed dark pixels (`bake_integrity_tests`):** worst enclosed dark hole share across all 85 matted states is `0.0945%` (`< 0.5%`).
- **B-10 temporal boundary stability (`bake_integrity_tests`):** worst boundary-band mean `|Δα|` across consecutive frames is `67.69 / 255` (`saucer_interceptor Attack`, `< 72.0 / 255`).

## 3. Verified on this dev machine

- **`asset_baker` unit & integrity tests (`B-1..B-11`):**
  - `cargo test -p asset_baker --lib`: `110` passed.
  - `cargo test -p asset_baker --test bake_integrity_tests --test provenance_tests --test framing_tests`: `26` passed (`bake_integrity_tests`, `B-8..B-10`), `34` passed (`provenance_tests`, `B-11`), `11` passed (`framing_tests`).
- **`client` unit & integration tests (`C-1..C-6`):**
  - `cargo test -p client --lib`: `637` passed.
  - `bubble_optics_tests` (`C-1`): `8` passed (`FilmOptics` schema/validation, `BubbleUniformGpu` 192 B offsets, `GlassStyleGpu` 64 B naga reflection).
  - `round2_visual_tests` (`C-2`): `23` passed (`bubble_dome.wgsl` all variants, `glass_shadow.wgsl` compilation, premultiplied alpha mode).
  - `smog_golden_tests` (`C-3`): `19` passed.
  - `runtime_media_tests` (`C-4`): `15` passed (`Rgba8UnormSrgb` and alpha byte preservation).
  - `render_pool_tests` (`C-5`): `15` passed (`GlassShadowMarker` restyling and dome hiding).
  - `sync_steady_state_tests` (`C-6`): `23` passed (glass style buffer written once, zero steady-state mutations).
  - `sync_allocation_count_tests` (`C-6`, Valgrind DHAT): `25` passed (zero steady-state heap allocations).
- **Offscreen GPU pixel tests on `lavapipe` (`G-1..G-7`):**
  - `soap_film_gpu_tests` (`4` passed, `4` ignored child entrypoints):
    - **G-1 (`clear_glass`):** `corr = 0.983` (`>= 0.85`), `luma_ratio = 1.057` (`>= 0.80`), `core_diff = 58.64` (`>= 15.0`).
    - **G-2 (`real_atlas_no_dark_interior_holes` on `specter_android`):** `dark_px = 1939`, `media_luma = 38.1`, `matted_luma = 62.4`, `terrain_luma = 180.1`, `bg_leak_diff = 0.09` (`<= 2.5` vs black-backdrop ref), `terrain_diff = 114.7` (`>= 70.0`); `clear_px = 13153`, `clear_corr = 0.946` (`>= 0.85`), `clear_luma_ratio = 1.060` (`>= 0.80`).
    - **G-3 (`soap_film_swirl`):** `film_spread = 22.17` (`>= 4.0`) vs `schlick_spread = 19.46`, `diff_8frames = 0.10`, `diff_0.4s = 0.25` (`> 0.15`).
    - **G-5 (`glass_shadow_matches_spec`):** `centre_lin_ratio` `full = 0.650`, `half = 0.825` (`centre_srgb_ratio = 0.823`); `ring_lin_ratio` `full = 1.336`, `half = 1.187`; `zero_diff = (0.00, 0.00)`.
    - **G-6 (`team_readability_at_default_and_farthest_zoom` on `specter_android`, shipped `team_cue = 1.00`, `P0` target `212.0°`, `P1` target `4.3°`, chroma floor `0.04`):**
      - Default zoom (`distance = 22.0`, `r = 32.7 px`):
        - `full_rim` (`n = 1048`): `P0 hue = 210.9°` (`self_err = 1.1°`, `other_sep = 153.4°`, `chroma = 0.085`, `vec_chroma = 0.080`); `P1 hue = 2.2°` (`self_err = 2.0°`, `other_sep = 150.2°`, `chroma = 0.076`, `vec_chroma = 0.067`).
        - `lower_rim` (`n = 713`): `P0 hue = 214.4°` (`self_err = 2.4°`, `other_sep = 149.9°`, `chroma = 0.125`, `vec_chroma = 0.122`); `P1 hue = 355.9°` (`self_err = 8.3°`, `other_sep = 143.9°`, `chroma = 0.085`, `vec_chroma = 0.074`).
      - Farthest zoom (`distance = 48.0`, `r = 15.0 px`):
        - `full_rim` (`n = 220`): `P0 hue = 211.1°` (`self_err = 0.9°`, `other_sep = 153.2°`, `chroma = 0.087`, `vec_chroma = 0.082`); `P1 hue = 4.2°` (`self_err = 0.1°`, `other_sep = 152.2°`, `chroma = 0.073`, `vec_chroma = 0.066`).
        - `lower_rim` (`n = 150`): `P0 hue = 215.1°` (`self_err = 3.1°`, `other_sep = 149.2°`, `chroma = 0.129`, `vec_chroma = 0.126`); `P1 hue = 357.6°` (`self_err = 6.7°`, `other_sep = 145.6°`, `chroma = 0.080`, `vec_chroma = 0.071`).
  - **G-4 & G-7 existing GPU suites on `lavapipe`:** `concealment_gpu_tests` (`1` passed), `damage_look_gpu_tests` (`1` passed), `dome_fill_tests` (`4` passed), `mode_atlas_gpu_tests` (`1` passed), `stance_gpu_tests` (`2` passed).

## 4. Deferred to main machine before merge (G-8 & §6.4)

- **G-8 200-unit frame-time budget (`+2.0 ms` on AMD Radeon RX 580 at 1920×1080):** NOT run on this dev machine (per owner instruction, the main machine runs the physical RX 580 performance gate before merging).
- **§6.4 RX 580 visual captures:** NOT run on this dev machine (`~/scratch/soap-film-glass/` captures on two terrain themes at default/closest zoom, selected/cloaked/critical/burrowed/constructing/finished states remain to be captured and reviewed on the main machine before merging).
