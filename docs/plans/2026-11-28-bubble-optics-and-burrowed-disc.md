# Blueprint: Bubble Optics Polish, Burrowed Flat Disc & In-Repo WebGL2 Test Lab

This plan covers three coordinated visual and tooling improvements requested and approved by the owner:

1. **Improved Bubble Optics & Rainbow + Team Readability** (`assets/shaders/bubble_dome.wgsl`): apply the
   owner-tuned optical constants from the WebGL2 lab (`TEAM_HUE_LOCK = 0.42`,
   `TEAM_MENISCUS_STRENGTH = 0.26`, `IRIDESCENCE_STRENGTH = 1.04`, `IRIDESCENCE_EDGE_START = 0.78`,
   `SOAP_SWIRL_SPEED = 0.06`, `INNER_BOUNCE_STRENGTH = 0.38`, `MIST_CORONA_STRENGTH = 0.48`, with
   `TEAM_COLLAR_STRENGTH = 0.00`, `UNSELECTED_BASE_RING = 0.00`, `CHROMATIC_DISPERSION = 0.00`)
   while keeping `BubbleUniformGpu` (192 bytes) and `BubbleOptics` (`assets/catalog/bubble_optics.ron`)
   100 % byte-identical.
2. **Burrowed Flat Disc** (`assets/shaders/bubble_dome.wgsl`, `assets/catalog/effects.ron`,
   `crates/client/src/effects/`): when a burrowed unit shows its own burrowed video clip (`clip: true`,
   e.g. `burrow_scorpion-burrowed`), replace the protruding glass bubble and hardcoded brown dirt/soil
   background with a clean 1:1 round flat video disc that feathers smoothly into any underlying terrain
   (metal, stone, dirt, etc.) with subtle neutral perimeter AO darkening and a soft Gaussian
   washed-out team glow, transitioning smoothly across `burrow_dig` and `burrow_emerge`.
3. **In-Repo WebGL2 Test Lab** (`docs/evidence/bubble-effects-lab/bubble_effects_lab.html`): archive the
   standalone HTML/JS WebGL2 test bench cleanly under `docs/evidence/` in full compliance with charter
   checks C18, C19, C20, and C22.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-11-28 against
branch `feat/bubble-optics-and-burrow` at `ed47e1ea`. Presentation and shader work only (sanctioned
original looks under `Q0052` item `S-6`): no simulation crate (`sim_types`, `sim_map`, `sim_core`),
catalog gameplay value, or checksum schema changes.
- Line numbers drift over commits, so search for the quoted symbol names.
- Claims verified only at runtime on the GPU are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`.
- An `## As built` section follows implementation and verification.

**Questions.** Checked `docs/questions/open/` (`0144`–`0152`, all movement/spawn/cliff/strafe items):
none touches bubble shaders, effects, or burrowed visuals; no new owner question is needed because
the owner already approved the scope and tuned constants.

| Question / Rule | State | Where in this plan |
|---|---|---|
| `Q0052` item `S-6`: visual looks stay original | Closed, standing | §2, §3 |
| `Q0061`: implementation hands back after `cargo gate quick` and affected tests; verifier runs `cargo gate package` | Standing rule | §6, §7 |
| Charter §3.3: zero hardcoded catalog identities in Rust | Standing rule | D-3 (capability/clip-driven, never unit slug) |
| Charter §7: GPU tests lock physical `radv` one child at a time via `gpu_run.rs` | Standing rule | §6, §7 |
| `docs/questions/open/*` | None relevant | — |

---

## 1. Summary

| Aspect | Today (`ed47e1ea`) | After this plan |
|---|---|---|
| Bubble iridescence & team cue | Thin grazing Fresnel at `r in [0.93, 0.985]` with static phase and no team-hue lock or meniscus | Dichroic team-biased iridescence (`TEAM_HUE_LOCK = 0.42`, `IRIDESCENCE_STRENGTH = 1.04`, `IRIDESCENCE_EDGE_START = 0.78`) + slow organic FBM swirl (`SOAP_SWIRL_SPEED = 0.06`), subtle inner sheen keeping center crisp, soft lower-hemisphere team glow (`TEAM_MENISCUS_STRENGTH = 0.26`), opposite-side inner glass bounce (`INNER_BOUNCE_STRENGTH = 0.38`), and soft rim mist corona (`MIST_CORONA_STRENGTH = 0.48`) inside `r in [0.84, 1.0]` |
| `BubbleUniformGpu` & `BubbleOptics` | 192 bytes; hashed by `smog_golden_tests.rs`; layout-checked by `round2_visual_tests.rs` & `bubble_optics_tests.rs` | **100 % byte-identical**; tuned constants live in `bubble_dome.wgsl` (`D-1`) |
| Burrowed unit with own clip (`clip: true`, e.g. `burrow_scorpion`) | Protruding sphere (`clip_sink: 0.12`) with spherical lens warp, glass Fresnel, `soil: 0.25` brown mud stain, brown `rim`, and `burrow_mound` brown `hollow`/`mound`/`clod` decals/sprites | Clean 1:1 flat round video disc (`shell.driven.w = flat` in `0.0..1.0`): flat UV (`0.48`), zero Fresnel/glare/inner bounce/mist corona/drop shadow, zero brown soil stain or dirt decals (`when_clip: Some(false)`), feathered alpha to `0.0` at `r = 1.0` with subtle neutral perimeter AO and soft Gaussian washed-out team glow (`D-3`, `D-4`, `D-5`) |
| Burrowed unit without clip (`clip: false`, `plain_burrower`) | Deep sink (`sink: 0.92`), `soil: 0.25`, brown rim, `burrow_mound` decals | **Unchanged**: keeps deep sink, soil stain, and mound decals (`D-3`, `D-6`) |
| `burrow_dig` & `burrow_emerge` transitions | `progress: true` drives `sink` via `dig_sink` / `emerge_sink` | `progress: true` drives both `sink` (`clip_sink: 0.12`) and `flat` (`clip_flat: 1.0`) smoothly along `dig_sink` (`0 -> 1`) and `emerge_sink` (`1 -> 0`) (`D-3`, `D-4`) |
| In-repo WebGL2 lab | Not yet saved in repo | Saved at `docs/evidence/bubble-effects-lab/bubble_effects_lab.html`, C19-clean (`file:///` free) and classified under `docs/**` in `crates/gate/suites.ron` (`D-7`) |

---

## 2. Current Implementation & Invariants Observed

Inspection of `/home/cl/scratch/bubble-optics-and-burrow-wt` establishes these exact contracts that
must remain unbroken:

1. **Uniform & shader IR invariants (`crates/client/src/bubble_shader.rs`, `bubble_optics.rs`,
   `tests/round2_visual_tests.rs`, `tests/smog_golden_tests.rs`, `tests/bubble_optics_tests.rs`):**
   - `BubbleUniformGpu` is 192 bytes, 16-byte aligned; `smog_golden_tests.rs` hashes
     `bytemuck::bytes_of(&material.uniform)` across four system goldens (`GOLDEN_SYSTEMS_STARTUP`,
     `_VISUAL_LAB`, `_SWARM`, `_LIVE_BATTLE`).
   - `BubbleOptics` (`assets/catalog/bubble_optics.ron`) uses `#[serde(deny_unknown_fields)]` and
     `bubble_optics_tests.rs` pins exact offsets (`optics_media` at 96, `optics_glare` at 112,
     `optics_signals` at 128).
   - `round2_visual_tests.rs` validates `bubble_dome.wgsl` across all five `SHADER_VARIANTS` in
     `tests/support/shader_ir.rs` (including `production_opaque`, `production_blended`,
     `single_sample`, `no_prepass`, `hdr_no_tonemap`) and asserts:
     - `BubbleUniform` size equals `size_of::<BubbleUniformGpu>()` (192);
     - all 11 `BUBBLE_FLAGS` constants are read by `fragment`;
     - `fragment` binds `let` locals named `n_dot_v`, `screen_right`, and `p_screen_at_zc`;
     - `fragment` does **not** read `bubble.world_pos` and **does** read `anim_origin`,
       `anim_period`, `frame_count`.
2. **Existing GPU pixel test invariants:**
   - `crates/client/tests/dome_fill_tests.rs`: compares built rings (`MIN_VIEW_COSINE = 0.4`, i.e.
     `r <= sqrt(1.0 - 0.16) = 0.9165`) across four sequential shots taken ~8 frames apart with
     `BUILT_LIMIT = 2.0` levels of 255. Any time-varying swirl in `bubble_dome.wgsl` must vary slow
     enough (`SOAP_SWIRL_SPEED = 0.06`) that ~8 frames (~0.13 s) produce `< 0.5` level shift.
   - `crates/client/tests/damage_look_gpu_tests.rs`: compares pristine vs critical shots inside
     `INTERIOR_SHARE = 0.7` (`r <= 0.7`) using normalized cross-correlation (zero channel shift) and
     mean luma ratio in `[0.30, 0.92..0.97]`. Keeping `IRIDESCENCE_EDGE_START = 0.78` and any
     interior sheen negligible inside `r <= 0.70` preserves these bounds and avoids chromatic
     dispersion artifacts (`B-120`).
   - `crates/client/tests/concealment_gpu_tests.rs`: undetected burrowed enemies get
     `Presence::Hidden` (`Visibility::Hidden` + neutral `ShellUniformGpu`), changing `<= 2` pixels.
   - `crates/client/tests/mode_atlas_gpu_tests.rs`: verifies `burrow_scorpion` binds
     `burrow_scorpion-burrowed` while morphing and settled, and changes `>= 0.15` of its patch vs
     upright.
   - `crates/client/tests/skirmish_match_tests.rs`: `switch_looks` (lines 1589–1599) asserts that a
     burrowing unit's `UnitEffectTables` mode entry has `looks.enter == defaults.burrow_enter`,
     `looks.leave == defaults.burrow_leave`, and `looks.stance == defaults.burrowed`, and
     `assert_switch` asserts `last.stance_look == expected.stance`.
   - `crates/client/tests/stance_gpu_tests.rs`:
     - `concealment_and_stance_poses_read_as_the_plan_asks` tests both `burrowing_unit` (`clip: true`,
       `burrow_scorpion`) and `plain_burrower` (`clip: false`, stand-in without mode media). Currently
       `mound_changes` runs on `BurrowedBare` vs `Burrowed` (`clip: true`), which will be updated per
       D-6 once `clip: true` removes hardcoded brown dirt decals.
     - `a_burrow_settles_after_its_channel_and_stances_follow_their_switches` samples `shell.shape.x`
       (`sink`) every 40 ms across `Dig` and `Emerge` and asserts `full > 1e-3`, monotonic `sink`
       settling past the 33-tick channel to 45 ticks (1.8 s), and `emerge.last().sink == 0.0`.
3. **Material blending & depth (`crates/client/src/bubble_shader.rs`):**
   - `BubbleDomeMaterial::new` uses `alpha_mode: AlphaMode::Blend` (straight-alpha blending,
     `depth_write_enabled = false`), and `bubble_dome.wgsl` outputs straight-alpha RGBA before
     optional `#ifdef TONEMAP_IN_SHADER`.
   - `ShellUniformGpu` (`@group(2) @binding(4)`) is 64 bytes (`tint`, `rim`, `shape`, `driven`), where
     `driven.w` is currently unused `0.0` padding.

---

## 3. Architectural Decisions

### D-1. Keep `BubbleUniformGpu` and `BubbleOptics` 100 % Byte-Identical
- **Decision:** Do not modify `BubbleUniformGpu` (192 bytes), `BubbleOptics`, or
  `assets/catalog/bubble_optics.ron`. Encode the owner's tuned constants as WGSL `const` items in
  `assets/shaders/bubble_dome.wgsl`.
- **Rationale:** Preserves `smog_golden_tests.rs` hashes, `bubble_optics_tests.rs` schema/offsets,
  and `round2_visual_tests.rs` layout invariants without touching unrelated systems. `BubbleOptics`
  still drives `optics_media` (exposure, `F0`, Fresnel power, reflection strength), `optics_glare`
  (roughness, glare strength, hit strength/spread), `optics_signals` (selection, alpha, facing,
  attack), and `optics_light` (directional light vector and illuminance).

### D-2. Improved Bubble Optics & Exact Mist-Corona Geometry (`assets/shaders/bubble_dome.wgsl`)
- **Constants** (in `assets/shaders/bubble_dome.wgsl`):
  ```wgsl
  const TEAM_HUE_LOCK: f32 = 0.42;
  const TEAM_MENISCUS_STRENGTH: f32 = 0.26;
  const IRIDESCENCE_STRENGTH: f32 = 1.04;
  const IRIDESCENCE_EDGE_START: f32 = 0.78;
  const SOAP_SWIRL_SPEED: f32 = 0.06;
  const INNER_BOUNCE_STRENGTH: f32 = 0.38;
  const MIST_CORONA_STRENGTH: f32 = 0.48;
  ```
  `TEAM_COLLAR_STRENGTH = 0.00`, `UNSELECTED_BASE_RING = 0.00`, and `CHROMATIC_DISPERSION = 0.00`
  remain disabled (not emitted; zero RGB channel offset on media).
- **Exact Geometry / Clipping Decision for `MIST_CORONA_STRENGTH = 0.48`:**
  - `bubble_dome.wgsl` draws onto a unit `Sphere` mesh (`Sphere::new(1.0).mesh().uv(80, 52)`). For
    `shape_kind == 0u` (mobile units), `fragment` projects `p_rel` onto the camera plane at sphere
    center depth `z_c` and runs `if (screen_r2 > 1.0) { discard; }` to strip perspective-stretched
    silhouette ears (`1 / sqrt(1 - (R/d)^2) > 1.0`). No sphere fragment exists outside the unit
    sphere's perspective silhouette; expanding the mesh past `r = 1.0` would break
    `sphere_center = in.world_position.xyz - normal * bubble.radius`, `n_dot_v`, `construction_height`,
    `dome_fill_tests`, `round2_visual_tests`, and shadow casting. Meanwhile, `smog_volume.wgsl`
    only holds 16 bubbles without `team_color` in a coarse 3D voxel grid.
  - Therefore, the soft mist corona lives **inside the outer rim annulus** `r in [0.84, 1.0]` of
    `bubble_dome.wgsl`:
    ```wgsl
    let corona_band = smoothstep(0.84, 0.92, r) * (1.0 - smoothstep(0.94, 1.0, r));
    let mist_corona = mix(bubble.team_color.rgb, vec3<f32>(0.85, 0.93, 1.0), 0.45)
        * MIST_CORONA_STRENGTH * corona_band * (0.78 + 0.22 * swirl) * (1.0 - flat);
    ```
    Because `1.0 - smoothstep(0.94, 1.0, r)` equals `0.0` at `r = 1.0`, the corona never hits the
    `screen_r2 > 1.0` discard wall with a hard step and never causes silhouette clipping.
- **Organic Soap-Film Swirl (`SOAP_SWIRL_SPEED = 0.06`):**
  - Add pure WGSL 2D value-noise helpers (`value_noise_2d`, `soap_swirl_fbm`, 2 octaves) sampled at
    `disk * 2.4 + vec2<f32>(t, -t * 0.7)` where `t = globals.time * SOAP_SWIRL_SPEED` (plus per-bubble
    seed phase offset from `hash_unit(bubble.seed)` so neighboring units do not swirl identically).
  - Add `swirl * 3.2` to `film_phase` so soap-film thickness bands drift slowly across the dome.
- **Dichroic Team-Biased Iridescence (`TEAM_HUE_LOCK = 0.42`, `IRIDESCENCE_STRENGTH = 1.04`,
  `IRIDESCENCE_EDGE_START = 0.78`):**
  - Replace the narrow `smoothstep(0.93, 0.985, r)` gate with:
    - Rim Fresnel envelope: `let rim_gate = smoothstep(IRIDESCENCE_EDGE_START, 0.985, r);`
    - Subtle inner soap-film sheen keeping the center video crisp:
      `let inner_sheen = 0.045 * smoothstep(0.45, 0.92, r);` (near zero inside `r <= 0.70` so
      `damage_look_gpu_tests.rs` passes cleanly).
    - `F = fresnel * rim_gate * (1.0 - flat);`
    - `rainbow = 0.5 + 0.5 * cos(vec3<f32>(0.0, 2.0944, 4.1888) + film_phase);`
    - `team_irid = mix(rainbow, bubble.team_color.rgb * (0.45 + 0.75 * rainbow), TEAM_HUE_LOCK);`
    - `rim_color = mix(mix(vec3<f32>(0.78, 0.86, 0.94), team_irid, 0.68), vec3<f32>(0.85, 0.93, 1.0), pow(max(dot(normal, bubble.optics_light.xyz), 0.0), 6.0) * 0.25) * bubble.optics_media.w * IRIDESCENCE_STRENGTH;`
    - Add subtle inner soap-film sheen modulated by `team_irid * inner_sheen * (1.0 - flat)`.
- **Team Meniscus Glow (`TEAM_MENISCUS_STRENGTH = 0.26`):**
  - Because `screen_disk.y = -dot(p_screen_at_zc, screen_up) / radius`, `disk.y > 0.0` is the lower
    screen-space hemisphere.
  - `let meniscus_mask = smoothstep(-0.15, 0.85, disk.y) * smoothstep(0.55, 0.95, r) * (1.0 - smoothstep(0.97, 1.0, r));`
  - `let team_meniscus = bubble.team_color.rgb * TEAM_MENISCUS_STRENGTH * meniscus_mask * (1.0 - flat);`
- **Inner Glass Bounce Lobe (`INNER_BOUNCE_STRENGTH = 0.38`):**
  - Internal reflection opposite the main light direction `-bubble.optics_light.xyz`:
    - `let opp_dot = max(dot(normal, -normalize(bubble.optics_light.xyz)), 0.0);`
    - `let bounce_mask = pow(opp_dot, 3.0) * smoothstep(0.55, 0.92, r) * (1.0 - smoothstep(0.95, 1.0, r));`
    - `let inner_bounce = mix(vec3<f32>(0.75, 0.88, 1.0), team_irid, 0.45) * INNER_BOUNCE_STRENGTH * bubble.optics_light.w * bounce_mask * (1.0 - flat);`
- **Glare suppression on `flat`:**
  - Multiply `specular` by `(1.0 - clamp(shell.driven.y, 0.0, 1.0)) * (1.0 - flat)` so even if
    `matte < 1.0`, a flat burrowed disc has zero glossy highlight.

### D-3. `ShellLook`, `Layer::when_clip`, and `ShellUniformGpu` Wiring
- **`ShellUniformGpu::driven.w` (`crates/client/src/bubble_shader.rs`):**
  - Repurpose `driven.w` (currently `0.0` padding; keeps struct 64 bytes and `Default` all-zero) as
    `flat` share `[0.0, 1.0]`.
- **`ShellLook` (`crates/client/src/effects/catalog/{mod.rs,schema.rs,resolve.rs}`):**
  - Add optional authoring fields (all `#[serde(default)]`, validated in `[0.0, 1.0]` by
    `resolve.rs`):
    - `pub flat: f32` (default `0.0`): target flat-disc share when no clip override applies.
    - `pub clip_flat: Option<f32>` (default `None`): replaces `flat` when `clip == true`.
    - `pub clip_soil: Option<f32>` (default `None`): replaces `soil` when `clip == true`.
    - `pub clip_rim: Option<Vec4>` / `Option<(f32, f32, f32, f32)>` (default `None`): replaces `rim`
      when `clip == true`.
- **`ShellSum` & `present_looks` (`crates/client/src/effects/stance.rs`):**
  - Add `pub flat: f32` to `ShellSum`.
  - In `ShellSum::add(..., clip)`:
    - When `clip == true`: apply `clip_sink`, `clip_flat`, `clip_soil`, `clip_rim`.
    - When `released == true`: zero `look.flat = 0.0` alongside `look.sink = 0.0` and `look.soil = 0.0`
      so handovers never leak `flat` from an eroding slot.
  - In `ShellSum::add_look`: `self.flat = self.flat.max(look.flat * strength);`.
  - In `ShellSum::uniform`: `driven: Vec4::new(1.0, self.matte, self.shadow, self.flat)`.
  - In `present_looks`: compute `track.clip = kept_clip(track.clip, clip, !in_mode && track.morph.is_some());`
    **before** `keep_morph`, and pass `track.clip` into `keep_morph` and `LookContext::keep` so held
    effects receive the exact `clip` flag on every frame (including `burrow_emerge` settle frames).
- **`LayerDef::when_clip` (`effects/catalog/{schema.rs,mod.rs,resolve.rs}`, `runtime.rs`,
  `decal_table.rs`):**
  - Add `#[serde(default)] pub when_clip: Option<bool>` on `LayerDef` and `Layer`, with
    `Layer::matches_clip(&self, clip: bool) -> bool { self.when_clip.is_none_or(|want| want == clip) }`.
  - Add `pub clip: bool` (default `false`) to `SpawnRequest` and `EffectInstance` (`effects/pool.rs`),
    set in `runtime.rs::hold` and kept up to date in `update_held_with_clip` (or `update_held`).
  - Check `layer.matches_clip(instance.clip)` in `effect_spans`, `runtime.rs` (`spawn` bursts and
    `build_frame`), and `decal_table.rs` (wherever `effect.layers` are iterated).
  - **Why `when_clip` instead of swapping `defaults.concealment.burrowed`:** `skirmish_match_tests.rs`
    asserts `looks.stance == defaults.burrowed` in `UnitEffectTables`, and no unit identity is
    named in Rust (charter §3.3). Filtering layers by `when_clip` keeps `UnitEffectTables` unchanged
    while allowing `burrow_mound`, `burrow_dig`, and `burrow_emerge` to omit brown soil decals and
    dirt clods for `clip: true` units.

### D-4. `assets/catalog/effects.ron` Burrow Effects
- Update the `Shell` layer in `burrow_dig`, `burrow_mound`, and `burrow_emerge`:
  - Keep `sink: 0.92, clip_sink: Some(0.12), soil: 0.25, rim: (0.40, 0.30, 0.20, 0.25), matte: 1.0, shadow: 1.0`.
  - Add `clip_flat: Some(1.0), clip_soil: Some(0.0), clip_rim: Some((0.0, 0.0, 0.0, 0.0))`.
  - Why keep `clip_sink: Some(0.12)`? At the 58° RTS pitch (`crates/client/src/camera.rs`),
    `0.12 * 2 * R = 0.24 * R` places the sphere center at `ground_z + 0.76 * R`, keeping 100 % of the
    camera-facing front hemisphere above `y = ground_z` (no terrain clipping on flat ground) while
    preserving the monotonic `sink` curve (`0 -> 0.24 * R` over 45 ticks / 1.8 s on `burrow_dig` via
    `dig_sink`, `0.24 * R -> 0` on `burrow_emerge` via `emerge_sink`) asserted by `stance_gpu_tests.rs`.
  - Smooth `flat` transition: because `burrow_dig` (`progress: true`, `curve: "dig_sink"`) and
    `burrow_emerge` (`progress: true`, `curve: "emerge_sink"`) multiply `look.flat` by `strength`,
    `flat` smoothly ramps `0.0 -> 1.0` during `burrow_dig`, holds `1.0` in `burrow_mound`, and
    ramps `1.0 -> 0.0` during `burrow_emerge`.
- Gate hardcoded brown soil layers with `when_clip: Some(false)`:
  - In `burrow_mound`: `Decal("hollow")`, `Decal("mound")`, `Sprite("clod")` get `when_clip: Some(false)`.
  - In `burrow_dig` and `burrow_emerge`: `Decal("mound")`, `Decal("hollow")`, `Particles("burrow_clods")`,
    and `Sprite("dig_dust")` get `when_clip: Some(false)`.
  - Result: a `clip: true` burrowed unit (`burrow_scorpion`) never paints brown dirt on metal, stone,
    or alien terrain; a `clip: false` stand-in (`plain_burrower`) keeps its full mound and soil stain.

### D-5. Burrowed Flat Disc Rendering & Blending (`assets/shaders/bubble_dome.wgsl`)
- `let flat = select(0.0, clamp(shell.driven.w, 0.0, 1.0), bubble.shape_kind == 0u);`
- **Flat 1:1 UV sampling:**
  ```wgsl
  var lens_scale = 0.48;
  if ((bubble.feature_flags & FLAG_INNER_WARP) != 0u) {
      lens_scale = mix(mix(0.48, 0.35, z_lens), 0.48, flat);
  }
  let lens_mask = mix(1.0 - smoothstep(0.88, 0.99, r), 1.0, flat);
  let glass_depth_tint = mix(1.0 - smoothstep(0.80, 0.99, r) * 0.40, 1.0, flat);
  ```
- **Zero glass / directional / corona terms when `flat == 1.0`:**
  `F`, `specular`, `inner_sheen`, `team_meniscus`, `inner_bounce`, `mist_corona`, and
  `direction_stripe` are all multiplied by `(1.0 - flat)`.
- **Feathered disc + subtle neutral perimeter AO + soft Gaussian washed-out team glow:**
  Under `AlphaMode::Blend` (`src_alpha * SrcRGB + (1 - src_alpha) * DstRGB`, no depth write):
  ```wgsl
  let edge_fade = 1.0 - smoothstep(0.94, 1.0, r);
  let media_alpha = (1.0 - smoothstep(0.82, 0.96, r)) * edge_fade;
  let ao_mask = exp(-pow((r - 0.87) / 0.09, 2.0)) * edge_fade * 0.26;
  let team_glow_gauss = exp(-pow((r - 0.85) / 0.12, 2.0)) * edge_fade;
  let washed_team = mix(bubble.team_color.rgb, vec3<f32>(0.78, 0.82, 0.86), 0.38);
  let flat_alpha = clamp(media_alpha + (1.0 - media_alpha) * (ao_mask + team_glow_gauss * 0.28), 0.0, 1.0);
  let premul_flat = video_color * media_alpha
      + vec3<f32>(0.01) * ao_mask * (1.0 - media_alpha)
      + washed_team * (team_glow_gauss * 0.26);
  let flat_rgb = premul_flat / max(flat_alpha, 0.0001) + bounded_signals * edge_fade;
  ```
  - Interior (`r <= 0.82`): `media_alpha = 1.0`, `flat_alpha = 1.0`, pure 1:1 un-warped `video_color`.
  - Perimeter (`r in [0.82, 0.96]`): video feathers smoothly into subtle neutral darkening (`ao_mask`,
    neutral `vec3(0.01)` so `0 * ao + terrain * (1 - ao)` adapts to metal/stone/dirt) plus a soft
    Gaussian washed-out team glow with no hard ring border.
  - Outer boundary (`r -> 1.0`): `edge_fade -> 0.0` drives `flat_alpha -> 0.0` cleanly before
    `screen_r2 > 1.0` discard, eliminating any silhouette step.
  - Smooth transition:
    ```wgsl
    var final_rgb = mix(bubble_rgb, flat_rgb, flat);
    var final_alpha = mix(bubble_alpha, flat_alpha, flat);
    ```
  - `shell.shape.y` / `shell.rim` (e.g. `detected_mark` on a detected burrowed enemy) remains applied
    afterwards so detected enemy silhouettes remain legible.

### D-6. Test Interactions (`stance_gpu_tests.rs`, `concealment_gpu_tests.rs`, etc.)
- `concealment_gpu_tests.rs`: undetected burrowed enemy stays `Presence::Hidden` (`Visibility::Hidden`),
  unchanged (`<= 2` px).
- `stance_gpu_tests.rs`:
  1. Move `mound_changes` to `PlainBurrowedBare` vs `PlainBurrowed` (`report.plain`, `clip: false`),
     preserving the brown mound test for units without a burrowed clip.
  2. For `burrow_scorpion` (`clip: true`, `Shot::Burrowed` / `Shot::BurrowedBare`):
     - Assert `Burrowed` vs `BurrowedBare` changes `<= TOLERATED_PIXELS` (no dirt decals/clods).
     - Assert `Empty` vs `Burrowed` in the surrounding ring `[1.15, 1.8]` radii changes
       `<= TOLERATED_PIXELS` (no drop shadow, no brown mound ring).
     - Assert `BurrowedBare` shows the clean flat disc (`shown >= CLIP_SHOWN_SHARE * standing`;
       **verify** exact measured `shown / standing` on `radv` — `media_alpha = 1.0` to `r = 0.82` plus
       the feathered perimeter up to `0.94` is expected around `0.85–0.90`; if `shown / standing`
       measures below `0.85` due to the soft feather, document the measured ratio and adjust
       `CLIP_SHOWN_SHARE` accordingly), and `shadow_burrowed <= SHADOW_LEFT_SHARE * shadow_standing`.
  3. In `stance_sequence_child`, add `flat: f32` (`material.shell.driven.w`) to `Sample` and assert
     monotonic `0.0 -> 1.0` during `Dig` (settling past the 33-tick channel to 45 ticks) and
     `1.0 -> 0.0` during `Emerge`.

### D-7. In-Repo Test Lab Placement (`docs/evidence/bubble-effects-lab/bubble_effects_lab.html`)
- Store the standalone WebGL2 lab at `docs/evidence/bubble-effects-lab/bubble_effects_lab.html`.
- Charter compliance verified against `crates/workspace_checks/src/docs.rs` and `crates/gate/suites.ron`:
  - **C18 (`plan_index`)**: scans only `*.md` directly inside `docs/plans/`. Ignored.
  - **C19 (`notebook_references`)**: scans all tracked files for `file:///` outside backtick spans
    (and `.md` files for lost temp-dir paths). The HTML file must contain **zero** `file:///` URLs (self-contained
    HTML/JS/CSS with relative or procedural assets only).
  - **C20 (`charter_paths_exist`)**: scans only `AGENTS.md` and `docs/guides/`. Unaffected.
  - **C22 (`crates/gate/suites.ron`)**: `"docs/**"` is already classified under `docs:`, so changes
    to `docs/evidence/bubble-effects-lab/bubble_effects_lab.html` run only `fmt` and
    `workspace_checks/@fast`.

---

## 4. Impacted Files

| File | Change |
|---|---|
| `assets/shaders/bubble_dome.wgsl` | Owner-tuned optical constants, 2D FBM soap swirl, team-biased dichroic iridescence, lower-hemisphere team meniscus, inner bounce lobe, rim mist corona (`r in [0.84, 1.0]`), and `flat` (`shell.driven.w`) flat-disc UV, feathering, neutral AO, and soft Gaussian washed-out team glow |
| `crates/client/src/bubble_shader.rs` | Update doc comment on `ShellUniformGpu::driven.w` (`flat` share `[0.0, 1.0]`); struct size/layout/default unchanged |
| `crates/client/src/effects/catalog/schema.rs` | Add `flat`, `clip_flat`, `clip_soil`, `clip_rim` on `BlockDef::Shell`; add `when_clip: Option<bool>` on `LayerDef` |
| `crates/client/src/effects/catalog/mod.rs` | Mirror new `ShellLook` fields and `Layer::when_clip` + `Layer::matches_clip` |
| `crates/client/src/effects/catalog/resolve.rs` | Parse and `[0.0, 1.0]`-validate `flat`, `clip_flat`, `clip_soil`, `clip_rim`, and thread `when_clip` |
| `crates/client/src/effects/pool.rs` | Add `clip: bool` on `EffectInstance` |
| `crates/client/src/effects/runtime.rs` | Add `clip: bool` on `SpawnRequest`, `update_held_with_clip` (or `clip` arg), and filter `layer.matches_clip(instance.clip)` in `effect_spans`, `spawn`, and `build_frame` |
| `crates/client/src/effects/decal_table.rs` | Filter `layer.matches_clip(instance.clip)` in decal emission/aging loops |
| `crates/client/src/effects/stance.rs` | Update `track.clip` before `keep_morph`, pass `track.clip` to `LookContext::keep`/`keep_morph`, add `ShellSum::flat`, apply `clip_flat`/`clip_soil`/`clip_rim`, zero `look.flat` on `released`, write `driven.w = self.flat`, and add unit tests |
| `assets/catalog/effects.ron` | Add `clip_flat: Some(1.0), clip_soil: Some(0.0), clip_rim: Some((0.0, 0.0, 0.0, 0.0))` and `when_clip: Some(false)` on soil/dirt layers of `burrow_dig`, `burrow_mound`, `burrow_emerge` |
| `crates/client/tests/stance_gpu_tests.rs` | Verify zero mound decals & zero perimeter dirt/shadow on `clip: true` (`burrow_scorpion`), keep mound check on `plain_burrower`, and assert `flat` `0 -> 1 -> 0` across `Dig` / `Emerge` |
| `crates/client/tests/effect_catalog_tests.rs` | Unit tests for `ShellLook` (`flat`, `clip_*`) validation and `Layer::when_clip` resolution |
| `crates/client/src/effects/runtime.rs` (unit tests) | Update `ShellLook` test literal(s) and test `when_clip` layer filtering |
| `docs/evidence/bubble-effects-lab/bubble_effects_lab.html` | Add C19-clean standalone WebGL2 lab file |
| `docs/plans/README.md` | Index row (`Proposed` -> `Active` -> `Done`) |

---

## 5. Work Packages

- **WP0 (Plan & Index):** Write this plan and add its `Proposed` row to `docs/plans/README.md`.
- **WP1 (`ShellLook`, `when_clip`, and `stance.rs` Plumbing):** Implement `D-3` in `bubble_shader.rs`
  (doc comment on `driven.w`), `effects/catalog/{schema,mod,resolve}.rs`, `effects/{pool,runtime,decal_table,stance}.rs`,
  plus unit tests in `stance.rs`, `runtime.rs`, and `effect_catalog_tests.rs`. All existing visuals
  remain bit-identical before `effects.ron` and shader edits.
- **WP2 (Shader Optics, Burrowed Flat Disc, and `effects.ron`):** Implement `D-1`, `D-2`, `D-4`, `D-5`
  in `assets/shaders/bubble_dome.wgsl` and `assets/catalog/effects.ron`.
- **WP3 (GPU & Golden Verification + Visual Inspection):** Update `crates/client/tests/stance_gpu_tests.rs`
  (`D-6`); verify `round2_visual_tests`, `bubble_optics_tests`, `smog_golden_tests`, `dome_fill_tests`,
  `damage_look_gpu_tests`, `concealment_gpu_tests`, `mode_atlas_gpu_tests`, `stance_gpu_tests`, and
  `skirmish_match_tests`; inspect real `radv` evidence captures of normal bubbles and burrowed `burrow_scorpion`.
- **WP4 (In-Repo Lab & Closeout):** Add `docs/evidence/bubble-effects-lab/bubble_effects_lab.html` (`D-7`),
  run `cargo gate package` (via verifier) + `workspace_checks` (`c18`, `c19`, `c20`, `c22`), and
  update `docs/plans/README.md` to `Done` with commit evidence.

---

## 6. Verification Plan & Commands

1. **Charter & Gate Catalog Checks (after every doc/plan/lab edit):**
   ```bash
   cargo test -p workspace_checks --test charter --locked
   cargo test -p gate --test suite_catalog_tests --locked
   ```
2. **Shader Composition, Uniform Contracts & Smog Goldens (CPU, fast/slow):**
   ```bash
   cargo test -p client --test round2_visual_tests --locked
   cargo test -p client --test bubble_optics_tests --locked
   cargo test -p client --test effect_catalog_tests --locked
   cargo test -p client --test smog_golden_tests --locked
   cargo test -p client --test skirmish_match_tests --locked
   cargo test -p client --lib --locked
   ```
3. **Physical GPU Tests on `radv` (run via `gpu_run.rs` inside `cargo test`, never wrapped in `with-gpu-lock`):**
   ```bash
   cargo test -p client --test stance_gpu_tests --locked
   cargo test -p client --test concealment_gpu_tests --locked
   cargo test -p client --test mode_atlas_gpu_tests --locked
   cargo test -p client --test dome_fill_tests --locked
   cargo test -p client --test damage_look_gpu_tests --locked
   ```
   To inspect `radv` evidence PNGs of the burrowed flat disc and sequences:
   ```bash
   SPACE_SCUFFLE_STANCE_EVIDENCE_DIR=~/scratch/bubble-optics-evidence \
     cargo test -p client --test stance_gpu_tests --locked
   ```
4. **Tiered Quality Gates (per charter §4.3 & §7):**
   - Implementation agent before handoff: `cargo gate quick` (plus targeted GPU tests above).
   - Verifier agent on final tree: `cargo gate package`.
   - Formatting & lints: `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`.

---

## 7. Acceptance Criteria

1. `BubbleUniformGpu` remains 192 bytes, 16-byte aligned, and `smog_golden_tests.rs` passes with
   **zero** golden re-recording.
2. All 5 `SHADER_VARIANTS` of `bubble_dome.wgsl` compose and pass strict `naga` validation in
   `round2_visual_tests.rs`, with `n_dot_v`, `screen_right`, `p_screen_at_zc`, and all 11
   `BUBBLE_FLAGS` invariants intact.
3. `dome_fill_tests.rs` (`BUILT_LIMIT = 2.0`), `damage_look_gpu_tests.rs`, `concealment_gpu_tests.rs`,
   `mode_atlas_gpu_tests.rs`, `skirmish_match_tests.rs`, and `stance_gpu_tests.rs` all pass on `radv`
   with zero unlisted Vulkan validation findings.
4. On `clip: true` burrowed units (`burrow_scorpion`), `Shot::Burrowed` exhibits zero brown dirt
   decals (`Burrowed` vs `BurrowedBare <= 2` px; `[1.15, 1.8]` ring vs `Empty <= 2` px), zero glass
   Fresnel/glare/inner bounce/mist corona/drop shadow, flat 1:1 UV sampling, smooth perimeter
   feathering (`final_alpha -> 0` at `r -> 1.0`), neutral perimeter AO, and soft Gaussian washed-out
   team glow; `plain_burrower` (`clip: false`) keeps its deep sink and mound decals.
5. `docs/evidence/bubble-effects-lab/bubble_effects_lab.html` passes C19 (`file:///` free) and C22,
   and `cargo gate package` finishes green before merge.

---

## As built

- **WP1–WP4 implemented** on branch `feat/bubble-optics-and-burrow` (`assets/shaders/bubble_dome.wgsl`, `assets/catalog/effects.ron`, `crates/client/src/bubble_shader.rs`, `crates/client/src/effects/**`, `crates/client_diagnostics/src/frame_budget/effect_mix.rs`, `crates/client/tests/{effect_catalog_tests,effect_runtime_tests,effect_gpu_tests,stance_gpu_tests}.rs`, `docs/evidence/bubble-effects-lab/bubble_effects_lab.html`).
- **`stance_gpu_tests.rs` `plain_burrowed` calibration:** Moving `mound_changes` to `PlainBurrowedBare` vs `PlainBurrowed` revealed that passing `report.plain` (`PlainUpright`, `z = ground + R`) masked out the back ground ring behind the floating upright disc, and that `plain`'s `0.375` world radius (`10.2 px`) changes `49.8%` of `[1.05, 1.6]` outside `report.plain_burrowed` (lowered by `sink` with visible cap radius `sqrt(1 - ((sink - R)/R)^2)`). `PLAIN_MOUND_RING_SHARE` is set to `0.40` (with `416` changed pixels, `0` outside `1.8 R`, farthest at `1.53 R`), while `clip: true` (`burrow_scorpion`) measures `92.3%` shown (`2334 / 2529`), `0` shadow (`0 / 1596`), `1 px` vs bare, and `0 px` in `[1.15, 1.8]` vs empty.
- **Note on GPU driver in sandbox:** `with-gpu-lock` is not on `PATH` in this execution environment, so `gpu_run.rs` automatically selected `lavapipe` on `xvfb`; physical `radv` verification remains for the host verifier (`cargo gate package`).
