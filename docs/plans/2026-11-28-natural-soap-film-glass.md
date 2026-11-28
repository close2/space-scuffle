# Blueprint: Natural Soap-Film Glass with Baked Clip Mattes

The owner's decision (chat, 2026-11-28, binding): the bubbles adopt the **natural soap-film glass** prototyped in the
WebGL2 lab, replacing the glass of branch `feat/bubble-optics-and-burrow` ("looks much better"). Its parts:

1. **The unit floats in clear glass.** The clip's flat studio backdrop is removed, so what shows behind the unit is
   the battlefield through the bubble, not a dark disc.
2. **Thin-film reflectance.** Soap-film interference (water film, n = 1.33, at 650/532/450 nm), drained thinner at
   the top, with slow swirls. Schlick Fresnel sets its strength.
3. **Both walls reflect a simple environment** (sky, key-light window, fill window, ground). The back wall's inner
   reflection shows through wherever the unit does not cover it.
4. **A team cue.** The reflections are tinted toward the owner's colour, with a soft team glow on the lower glass.
5. **A natural shadow.** A soap bubble barely shadows: a faint disc (the unit inside) with a light-focusing ring.
6. **Mattes are baked, not keyed.** The lab removes the backdrop with a per-pixel chroma key in the shader (threshold
   0.14 against the measured border colour). The owner noted that units go partly transparent where their own dark
   pixels resemble the backdrop, and said that belongs in the pre-compile step. So `asset_baker` bakes a real alpha
   matte into each flipbook frame from the real clips, and the shader only reads that alpha.
7. **No new videos** (owner, Q0153). Re-baking existing clips is allowed.

Owner-tuned values (final, 2026-11-28, `owner_tuned_values.json`): film thickness **380 nm**, swirl variation
**0.5**, reflection strength **1.65**, team cue **1.0** (the lab slider's maximum; the authored range must allow
more), lens warp **0.1**. The lab defaults the owner accepted: thin film n = 1.33 at 650/532/450 nm, drained from
0.45× at the top to 1.5× at the bottom, Schlick F0 0.04 with film gain ×4, back-wall inner reflection ×0.85, media
coverage edge `smoothstep(0.86, 0.97, r)`. The lab's key threshold 0.14 is replaced by the baked matte. The tint
`#ff643d` was only a preview colour; owner colours come from the player palette.

The design in one paragraph:
- **Bake.** `asset_baker` gains a matte stage. Per state it fits a smooth backdrop surface to the frame border and
  grows the background region from the frame edges through backdrop-like pixels, so dark pixels enclosed by the
  unit stay opaque. It then softens the edge, despills the colour, steadies the matte over neighbouring frames and
  writes the result into the RGBA strip's alpha. Provenance records the matte; integrity tests check it. A state
  whose border is not a clean flat backdrop is left opaque and the reason is recorded.
- **Shader.** `bubble_dome.wgsl` replaces the glass terms with the lab's `naturalGlass()`. It reads the baked alpha
  as media coverage, computes the back-wall hit analytically and evaluates `env()` and the film for both walls. It
  writes **premultiplied** output, so reflections add light over the battlefield seen through clear glass.
- **Kept from the optics branch.** Its burrowed flat disc, flags, damage, cloak and selection signals keep their
  meaning, re-expressed on the film.
- **Authored values.** These go into a new `film` block of `assets/catalog/bubble_optics.ron`, delivered through
  one shared storage buffer (the `FlipbookClock` pattern). `BubbleUniformGpu` keeps its 192-byte layout.
- **Shadow.** Unit bubbles stop casting shadow-map shadows. A light-projected glass-shadow decal draws the faint
  disc and its caustic ring instead.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-11-28 against `main` at
`6c5bb163` (branch `feat/raised-bubble-mist-pillar`). Inputs: the lab in the orchestrator's scratch directory
(`colossus-mist/`: `index.html`, `proto.frag.glsl` with `naturalGlass()`, `env()`, `filmRGB()`,
`filmThickness()`, `filmReflect()`, `schlick()` and the `NATURAL` branch of `shadeGround()`; `proto.wgsl`;
`owner_tuned_values.json`), and branch `feat/bubble-optics-and-burrow` at `4041b2e8` with its plan
`2026-11-28-bubble-optics-and-burrowed-disc`. Presentation and baking only, under Q0052 `S-6` (original looks). No
simulation crate, catalog gameplay value or checksum changes.

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.
- **Prerequisite and merge order:** `feat/bubble-optics-and-burrow` merges to `main` first; this plan's WP2 onward
  rebase on it (§9).
- **Numbers are provisional, next free at merge.** No owner question is filed now. One is drafted for the case
  where team readability fails its check (§14).

---

## Contents

1. [What exists today](#1-what-exists-today)
2. [Requirements and charter mapping](#2-requirements-and-charter-mapping)
3. [The lab and what carries over](#3-the-lab-and-what-carries-over)
4. [Design decisions: the baked matte](#4-design-decisions-the-baked-matte)
5. [Design decisions: the glass](#5-design-decisions-the-glass)
6. [Tests](#6-tests)
7. [Acceptance](#7-acceptance)
8. [Work packages](#8-work-packages)
9. [Sequencing and what of the optics branch is superseded](#9-sequencing-and-what-of-the-optics-branch-is-superseded)
10. [Stop rules](#10-stop-rules)
11. [Files](#11-files)
12. [Out of scope and recorded decisions](#12-out-of-scope-and-recorded-decisions)
13. [Risks](#13-risks)
14. [Owner questions](#14-owner-questions)

---

## 1. What exists today

**Flipbooks.** All 39 atlases in `assets/textures/` are vertical-strip **RGBA** PNGs (512-pixel frames), each with a
`.flipbook.ron` manifest and a `.provenance.ron`. The provenance records `atlas_sha256`, `manifest_sha256`, the bake
(frame size, fps, frame budget, FFmpeg version, framing) and, per state, the source clip with its `clip_sha256`,
its origin (Veo operation, prompt hash, ledger line), the measured letterbox `bar_rgb` and the seam repair. Every
atlas names a source clip in `assets/videos/` (102 clips). The alpha channel carries nothing today (**verify**:
opaque everywhere). `ffmpeg_importer.rs` decodes the frames, `framing.rs` composes the square
(`measure_bar_rgb` picks one border colour per clip, `frame_to_square` letterboxes with a feather) and
`provenance.rs` writes the record. `bake_integrity_tests.rs` checks atlases against provenance.

**The backdrop is specified.** `assets/catalog/media_style.ron` prompts every clip for a "plain flat uniform dark
slate-indigo studio backdrop (#0B101B) with no pattern, no rays, no stripes and no gradient". So a matte from the
border is well posed for nearly every clip. Veo still adds mild vignettes and compression noise.

**The glass.** `bubble_dome.wgsl` on `main` and, changed, on the optics branch: a screen-space 1:1 circle for unit
spheres (it discards outside it; `screen_disk`, `p_screen_at_zc`) and a hemisphere projection for domes. The media
is sampled from a `texture_2d_array` by flipbook clock (`flipbook_select`, `sample_media`). Iridescent Fresnel rim,
studio glare, team meniscus and collar, inner bounce, mist corona, Voronoi cracks, critical brown-out, shield sheen,
hull hit flare, facing stripe, attack aperture and speed-boost pulse are all drawn as **straight-alpha** blending
(`AlphaMode::Blend`) with `alpha = mix(shell_alpha, 1, F) + …`. Eleven `FLAG_*` bits gate the parts.
`BubbleUniformGpu` is 192 bytes: four `optics_*` lanes are filled from `BubbleOptics`
(`assets/catalog/bubble_optics.ron`, 12 fields, `deny_unknown_fields`), and the smog goldens hash its bytes.
`ShellUniformGpu` (64 bytes) carries the effects' tint, rim, sink/veil/soil, concealment drive, matte, shadow
share and, on the optics branch, `driven.w` = the flat-disc share. Bubbles cast shadow-map shadows through
`bubble_shadow.wgsl` (the prepass vertex stage, whose caster shrinks with `driven.z`).

**The optics branch** (`4041b2e8`) sets owner-tuned glass constants as WGSL `const`s, adds the **burrowed flat
disc** (a `clip: true` burrowed unit shows a flat round video disc feathered into the terrain) with
`ShellLook::{flat, clip_flat, clip_soil, clip_rim}`, `LayerDef::when_clip` and burrow effects, and archives its lab
under `docs/evidence/bubble-effects-lab/`.

---

## 2. Requirements and charter mapping

| Requirement | Charter | Where |
|---|---|---|
| Mattes are baked from the real clips, with provenance; no runtime key; no new videos | §1.2, Q0153 | D-1 to D-7 |
| Tests load the real atlases and compile the real shaders | §1.2, `bake_integrity_tests.rs`, `runtime_media_tests.rs` | §6 |
| Authored values in RON, validated; no magic numbers | §1.1, §3.3 | D-9 |
| Typed errors in `asset_baker` | C14 | D-1, D-6 |
| No catalog identity in Rust; the matte is per atlas by data | C5, C6 | D-6 |
| Presentation only: no simulation, golden or checksum change | §3.1 | A-1 |
| Zero steady-state allocations; `PERFORMANCE RATIONALE` where needed | §3.3, §2.3 | D-2, D-15 |
| Functions ≤ 100 lines, module docs | §2 | every WP |

---

## 3. The lab and what carries over

| Lab (`proto.frag.glsl`) | Production |
|---|---|
| Runtime key `smoothstep(0.45·KEY, KEY, ‖m − backdrop‖)`, despill `m − backdrop·(1 − key)` | **Removed.** Baked alpha and despilled colour in the atlas (D-1 to D-5) |
| `ma = key · (1 − smoothstep(0.86, 0.97, r))` | `ma = atlas_alpha · (1 − smoothstep(edge_inner, edge_outer, r))`, edges authored (D-9) |
| Lens `uv = 0.5 + disk · mix(0.48, mix(0.48, 0.35, z), LENS)` | Same, `lens_warp` authored (0.1); gated by `FLAG_INNER_WARP` |
| `env(d)`: sky/ground gradient, key-light sun (`pow(s, 900)·30` and a window `smoothstep(0.965, 0.985)·2`), fill window | Same function, with the key direction from `optics_light` (the scene's light) instead of the lab's constant |
| `filmRGB(cosI, d)`: `sin²(2π·n·d·cosT/λ)` at λ = (650, 532, 450) nm, n = 1.33 | Same; n and λ are named physical `const`s (water film, display primaries) |
| `filmThickness(n, seed)`: two 3-octave fbm swirls (scrolls 0.05, 0.11 per s), `drain = mix(0.45, 1.5, smoothstep(1, −1, n.y))`, `d·drain·max(1 + var·(…), 0.05)` | Same, with thickness, variation and drain authored; the bubble's `seed` is the entity id (already in the uniform) |
| `filmReflect = clamp(4 · schlick(cosI, 0.04) · filmRGB, 0, 1)` | Same, with gain and F0 authored |
| Front: `env(reflect(rd, n)) · filmReflect(n, cosF)`; back: `env(reflect(rd, −nb)) · filmReflect(nb, cosB, seed + 0.5) · 0.85` | Same; the back hit is analytic (D-11); 0.85 authored |
| `teamTint = mix(1, team·1.4 + 0.15, cue·0.7)`, `glow = team·(cue·0.22·lower + flash·1.6·…)` | Same with the mix factor clamped to 1 so a cue above 1.43 keeps raising the glow without overshooting the tint (D-13); the flash term is the mist plan's `lower_glass_hit_glow` hook |
| `col = media·ma + (back·(1 − ma) + front)·teamTint·ENV + glow`, `alpha = ma`, composited premultiplied | Same; `AlphaMode::Premultiplied` (D-10) |
| `shadeGround` NATURAL: `col *= 1 − smoothstep(0.9R, 0.1R, sd)·0.35; col += base·0.22·exp(−((sd − 0.6R)/0.15R)²)` around the light-projected centre | A glass-shadow decal per bubble with this profile (D-14) |

---

## 4. Design decisions: the baked matte

### D-1. Where: a matte stage in the bake, after framing

`crates/asset_baker/src/matte.rs` (new) runs inside the identity and mode bakes (`bake_framed_action_videos`,
`bake_repaired_action_videos`, the mode-media bake) after `frame_to_square`. It runs over each state's kept frames,
in order, before the strip is assembled. It is a pure function of the frames and the authored parameters
(`MatteParams`, D-6). The same input bytes and parameters give the same alpha bytes: no randomness, no
thread-order dependence, integer-exact flood fill. It returns a typed `MatteError` (C14).

### D-2. The backdrop estimate: a smooth surface fitted to the border

Per frame, take the border band (the band `measure_bar_rgb` uses, `BAND_DIVISOR`), robustly fitted: two passes of
least squares of a **quadratic surface** per linear-RGB channel, `B(x, y) = c₀ + c₁x + c₂y + c₃x² + c₄xy + c₅y²`, the
second pass dropping border pixels more than 3 MAD from the first fit (a unit touching the border, a letterbox
feather). A quadratic absorbs Veo's mild vignette; the prompt forbids real gradients. For a letterboxed state the
bars (exactly `bar_rgb`) are part of the border and fit trivially. The fit's residual RMS over the kept border
pixels is the state's **backdrop quality**.

```text
// PERFORMANCE RATIONALE:
// Why: a 6×6 normal-equation solve per frame per channel is enough for a quadratic surface; a general
//      least-squares crate would allocate per call.
// What: the border band's moments are accumulated in fixed arrays and solved with a fixed-size Cholesky.
// Trade-off: a bake-time-only routine written lower level than idiomatic; it is unit-tested against a
//      reference fit.
```

### D-3. The background region: grown from the frame edges

The lab's mistake was keying every pixel independently. The bake marks a pixel **backdrop-like** when its distance
to the fitted backdrop, `d(p) = ‖lin(p) − B(p)‖` in linear RGB (the lab's metric), is below `grow_threshold`. The
**background** is the set of backdrop-like pixels **4-connected to the frame edge**, found by one breadth-first
flood fill seeded from every edge pixel that is backdrop-like. A backdrop-like pixel the fill does not reach is
enclosed by the unit (a dark visor, a shadowed joint) and stays **opaque**. This is the owner's fix.

Then, in order:
- **Islands:** background components smaller than `min_hole_px` that the fill reached only through a gap of at
  most `bridge_px` are closed (a morphological closing of radius `bridge_px` on the unit mask before the fill), so
  a one-pixel crack between two limbs does not let the background leak into the body.
- **Soft edge:** inside the background, `α = smoothstep(alpha_low, alpha_high, d)` (the lab's 0.45× and 1× of its
  key, 0.063 and 0.14, become the authored defaults). Outside it, α = 1.
- **Feather:** a 3×3 binomial blur of α, restricted to the band within `feather_px` of the unit/background
  boundary.

The fill runs on a reusable `VecDeque` and a bit mask allocated once per bake, not per frame.

### D-4. Temporal stability

A matte that flickers frame to frame reads as boiling edges. After per-frame mattes:
`α_t ← median(α_{t−1}, α_t, α_{t+1})`, per pixel, only inside the boundary band. A looping state wraps around (its
seam repair already makes the last frame meet the first). A one-shot state clamps at its ends. The integrity test
bounds the remaining flicker (B-4).

### D-5. Colour: despill and edge padding

Where 0 < α < 1, the colour is unmixed from the backdrop: `C_fg = clamp((C − (1 − α)·B) / α, 0, 1)`. This is the
lab's despill, done once and exactly. The atlas stores **straight** alpha. Fully transparent pixels take the colour
of the nearest unit pixel (a dilation of up to `pad_px`), so bilinear sampling at the edge never pulls in backdrop
colour.

### D-6. Parameters and the quality gate are data

`assets/catalog/media_style.ron` gains a `matte` section (all authored, validated by `MatteParams::validate` with
one `MatteError` variant per rule):

```ron
matte: (
    // Plan 2026-11-28-natural-soap-film-glass D-2 to D-6. Linear-RGB distances.
    grow_threshold: 0.14,     // the lab's key threshold: backdrop-like below this
    alpha_low: 0.063,         // 0.45 × 0.14: fully transparent below
    alpha_high: 0.14,         // fully opaque above
    bridge_px: 1,
    min_hole_px: 24,
    feather_px: 2,
    pad_px: 4,
    quality_max_rms: 0.03,    // backdrop fit residual above this: the state is left opaque
    coverage_min: 0.10,       // background share of a frame, below or above which: left opaque
    coverage_max: 0.95,
    // Exact atlas name -> Off, for a state whose clip has no clean backdrop by design.
    overrides: {},
),
```

**Quality gate.** A state is matted only if its backdrop quality is under `quality_max_rms` and the background
covers between `coverage_min` and `coverage_max` of each frame. Otherwise its alpha stays 255, and provenance says
why (`MatteOutcome::Skipped { reason }`). A burrowed mode clip (dirt, not studio) is the expected case: the flat
disc then shows its media as today. A skipped state is reported on stderr and listed in the evidence. It is never
silent (§1.2).

### D-7. Provenance, re-bake and integrity

- `provenance.ron` gains, per state, `matte: Some((params_sha256, outcome: Matted { quality_rms_milli,
  coverage_permille } | Skipped { reason }))` (format version +1). Older records read as `None` = opaque, and the
  loader accepts both.
- **Re-bake:** every one of the 39 atlases is re-baked from its recorded source clip with today's framing, frame
  budget and seam repair. The only intended difference is the alpha channel and the despilled edge colour. WP1
  proves this with a bake of the current tree that gives the committed bytes before the matte is switched on
  (**verify** bake determinism on this machine's FFmpeg version, recorded in provenance; if the decoder build
  differs, WP1 records the new version and compares RGB under a tolerance, R-1).
- No clip is generated, edited or replaced (Q0153).

---

## 5. Design decisions: the glass

### D-8. One glass model for units and domes

Domes adopt the same film glass. A structure's clip has the same studio backdrop and is matted the same way, and one
model keeps the battlefield coherent. The dome's back wall is its inner hemisphere, and below the rim its
foundation plate (unchanged). Construction (`construction_height`, the build band) and the foundation keep their
looks. WP5's captures check that buildings stay readable as buildings. If they do not, Amendment: domes keep the
current media disc behind the film (`matte` override `Off` per building by data, D-6). No code path is identity
specific.

### D-9. Authored glass values: a `film` block and one shared buffer

`BubbleOptics` gains a required `film` block in `assets/catalog/bubble_optics.ron`:

```ron
film: (
    // Plan 2026-11-28-natural-soap-film-glass; owner-tuned 2026-11-28 (docs/evidence/raised-bubble-glass-lab/).
    thickness_nm: 380.0,
    variation: 0.5,          // swirl variation, 0..1
    drain_top: 0.45,         // thickness factor at the top
    drain_bottom: 1.5,       // and at the bottom
    reflectance: 0.04,       // Schlick F0
    gain: 4.0,               // film reflectance gain
    reflection_strength: 1.65,
    back_reflection: 0.85,   // inner (back-wall) reflection factor
    team_cue: 1.0,           // validated 0..3: readability may need more than the lab's slider
    lens_warp: 0.1,          // 0..1
    media_edge: (0.86, 0.97),// coverage fades between these radii of the disc
    swirl_speeds: (0.05, 0.11), // the two swirl layers' scroll, per second
),
```

The fields the new glass no longer reads are **removed** from `BubbleOptics`: `reflectance` and
`reflection_strength` move into `film`, and `fresnel_power`, `glare_roughness`, `glare_strength` and `shell_alpha`
go. Kept: `media_exposure_stops`, `hit_strength`, `hit_spread_radians`, `selection_strength`, `facing_strength`,
`attack_strength` and the light lane.

**GPU path.** `GlassStyleGpu` (std430, 64 bytes) is written **once** at load and on hot reload into one shared
`ShaderStorageBuffer` bound read-only at `@group(2) @binding(5)` of every bubble material. This is the
`FlipbookClock` pattern (`binding(3)`). **Why not more `optics_*` lanes:** the values are global, `BubbleUniformGpu`
has no free vec4, and growing it would change every material's uniform for constants. `BubbleUniformGpu` keeps its
192-byte layout and offsets. Its `optics_*` lanes are refilled from the kept fields, and the lanes of removed
fields are written zero. **The smog goldens therefore change** (they hash the uniform's bytes). WP2 re-records them
once, with a test that pins every offset and a note listing exactly the lanes whose values changed (A-4).

### D-10. Premultiplied output

The film adds reflected light where the glass is clear (α = 0). Straight-alpha blending cannot express that, so the
material moves to `AlphaMode::Premultiplied`. The fragment returns `(col, ma)` with `col` already weighted, and
`TONEMAP_IN_SHADER` maps `col` before output (**verify** Bevy's premultiplied tonemapping order for the variant list
in `tests/support/shader_ir.rs`). Sorting is unchanged (blended, no depth write).

### D-11. The back wall: analytic second hit

For unit spheres the fragment already reconstructs the sphere centre. It solves the view ray against the sphere once
for both roots: the front hit (the fragment) and the back hit `t₁`, giving the back-wall normal `n_b`. The screen
1:1 circle and its discard stay as they are. For domes, the back hit is the inner hemisphere, or none where the ray
leaves through the base (the plate). Cost: one square root and a few multiply-adds per pixel.

### D-12. The composite and how today's signals map onto it

```text
ma    = atlas_alpha(uv) · (1 − smoothstep(edge.x, edge.y, r)) · (1 − veil)          // coverage
front = env(reflect(rd, n))   · film(n,  cosF, seed)
back  = env(reflect(rd, −n_b)) · film(n_b, cosB, seed + 0.5) · back_reflection
col   = media·ma + (back·(1 − ma) + front) · team_tint · reflection_strength
        + team_lower_glow + lower_glass_hit_glow(…) + signals
out   = mix((col, ma), flat_disc, flat)                                              // optics branch D-5
```

| Signal | Today | On the film |
|---|---|---|
| `FLAG_FRESNEL` | iridescent rim | film reflectance on (off: plain Schlick reflection, for tests) |
| `FLAG_GLARE` | studio crescent | `env()`'s key and fill windows on |
| `FLAG_INNER_WARP` | lens warp | `lens_warp` applied |
| Selection (`selected`, `selection_strength`) | rim glow, base ring | team-coloured brightening of the film rim band (`r > edge.x`) × strength; the ground ring is unchanged |
| Cloak (legacy shimmer, `driven.x`, shell tint and veil) | shimmer and veil on media | veil scales `ma`; the shimmer perturbs film thickness; the film stays faintly visible (a cloaked bubble reads as a bare film) |
| Damage (`FLAG_CRACKS`, `FLAG_CRT_GLITCH`) | cracks, brown-out | cracks drawn as dark film seams over both media and film; brown-out on the media only (as B-120 asks) |
| Shield sheen and hit, hull hit flare | additive | additive, unchanged (`hit_strength`, `hit_spread_radians`) |
| Facing stripe, attack aperture, speed boost | rim additive | unchanged, rim-confined |
| Construction band (domes) | build clip | unchanged |
| Flat disc (`driven.w`, optics branch) | disc replaces glass | unchanged; the film terms are scaled by `1 − flat` |
| Matte lane (`driven.y`) | matte | scales the specular windows of `env()` |
| Shadow share (`driven.z`) | caster shrink | the glass-shadow decal's strength (D-14) |

All eleven flags stay read by `fragment` (the `round2_visual_tests.rs` invariant).

### D-13. Team readability

The film is colourless, so team identity is carried by:
1. the reflections' tint, `mix(1, team·1.4 + 0.15, min(team_cue·0.7, 1))`;
2. the lower-glass team glow, `team·team_cue·0.22·lower`, which keeps rising above cue 1.43 (validated up to 3);
3. the selection ring and the health-bar colour (unchanged).

**Check (G-6).** Two units in the default player colours side by side, at the default and the farthest zoom, over
the shipped terrain: the mean hue of each bubble's rim band must lie within 30° of its own team hue, at least 60°
from the other's, with a chroma floor. If the check fails at `team_cue` up to 3, WP stops and the drafted question
(§14) offers the owner an always-on ground team ring for every unit. No fallback is built unasked.

### D-14. The natural shadow: a glass-shadow decal

Unit spheres become `NotShadowCaster`: a shadow map cannot draw a 35 % disc with a bright ring. Every bubble render
entity gets one more child, a ground decal (`glass_shadow.wgsl`). Each frame it is placed at the light-projected
point of the bubble's centre on its ground (`centre − L·(h / L_up)`, the lab's `k`). The decal draws the lab's
profile: darkening `0.35·(1 − smoothstep(0.9R, 0.1R, sd))` and a caustic ring `0.22·exp(−((sd − 0.6R)/0.15R)²)`
on the terrain colour (multiplicative and additive in one blend, `common.wgsl`'s `darkening_factor` style). Its
strength is `1 − driven.z`, so digging in and cloaking fade it as they faded the caster. Domes keep their
shadow-map shadow: a building's mass reads through its foundation plate, and the decal is drawn for unit spheres
only (render-pool identical children: hidden on domes). The indicators' air shadow under the centre (an altitude
cue) is unchanged.

### D-15. Performance

Per covered pixel: two film thickness evaluations (four 3-octave fbm, 96 hashes) and two `env()` calls, against
today's glass, which costs about one fbm and a Voronoi.

**Budget (G-8):** the 200-unit battle frame on the RX 580 at 1920×1080 grows by at most 2.0 ms over today's glass.

Fallbacks, in order, each measured:
1. Evaluate the second swirl layer (`sw2`) on the front wall only.
2. Sample a shared 32³ tileable noise texture generated at startup (as `smog_noise_texel` does, not an asset)
   instead of the analytic fbm.
3. Skip the back wall below a projected radius of 12 pixels.

Each one taken carries a `PERFORMANCE RATIONALE` block. The GPU side allocates nothing per frame. The glass-shadow
decal's pose is written compare-first.

### D-16. Lab archive

The lab, at its owner-tuned state, is archived in **WP0** under `docs/evidence/raised-bubble-glass-lab/`:
- the four owner-named files: `index.html` (renamed `raised_bubble_glass_lab.html`), `proto.frag.glsl`,
  `proto.wgsl` and `owner_tuned_values.json` (the final version: reflection 1.65, team cue 1.0, lens 0.1);
- the three frame grabs and one screenshot;
- a `README.md` that says what the lab is and how to open it.

It is shared with plan `2026-11-28-raised-bubble-mist-pillar` (its D-15 points here). The HTML loads clips by the
relative path `../../../assets/videos/`: no `file:///` URL and no symlink (C19). The stand-in clip selector is a lab
control, never production media. C18 scans only `docs/plans/*.md`, C20 only `AGENTS.md` and `docs/guides/`, and
`docs/**` is classified in `crates/gate/suites.ron` (C22).

---

## 6. Tests

GPU tests run through `crates/client/tests/support/gpu_run.rs`, never wrapped in `with-gpu-lock` (charter §7).

### 6.1 Bake (asset_baker)

- **B-1 backdrop fit** (unit): reproduces a known quadratic within 1e-4; robust to a unit touching one border
  (MAD pass); reports residual RMS.
- **B-2 grown background** (unit, test fixtures generated in the test, never under `assets/`): a dark ring
  enclosed by a bright body stays α = 1, though its colour equals the backdrop; the same ring open to the edge
  becomes background; a one-pixel crack is bridged.
- **B-3 soft edge and despill** (unit): α follows the smoothstep; unmixed colour is within 1/255 of the fixture's
  foreground; transparent pixels carry padded foreground colour.
- **B-4 temporal** (unit): a fixture with a one-frame alpha spike loses it; a steady edge is unchanged; loops wrap.
- **B-5 determinism** (unit): the same input gives the same bytes twice, and with frames given in chunks.
- **B-6 parameters** (unit): each `MatteParams` rule refuses with its own variant; overrides parse.
- **B-7 quality gate** (unit): a noisy-border fixture is skipped with a reason; coverage outside the bounds is
  skipped.
- **B-8 integrity** (`bake_integrity_tests.rs`, real atlases): every atlas's sha equals its provenance; every
  matted state has α = 0 over most of its border band and α = 255 over most of its centre; skipped states are
  fully opaque; the provenance `params_sha256` equals the shipped `media_style.ron` matte section's.
- **B-9 enclosed dark pixels on real media** (`bake_integrity_tests.rs`): for every matted state, the share of
  pixels darker than the backdrop + `grow_threshold` that lie inside the unit's outer contour and have α < 1 is
  below 0.5 %. This catches the lab's failure on the real clips.
- **B-10 flicker** (`bake_integrity_tests.rs`): mean |Δα| between consecutive frames inside the boundary band is
  below a bound measured in WP1 and recorded.
- **B-11 provenance compatibility** (`provenance_tests.rs`): format v1 reads as `matte: None`.

### 6.2 Client unit and integration

- **C-1 optics schema** (`bubble_optics_tests.rs`): the `film` block parses and validates (ranges of D-9); removed
  fields are refused (`deny_unknown_fields`); `BubbleUniformGpu` is 192 bytes with its offsets unchanged;
  `GlassStyleGpu` matches the WGSL struct (naga reflection).
- **C-2 shader IR** (`round2_visual_tests.rs`): `bubble_dome.wgsl` compiles in every `SHADER_VARIANTS` entry;
  `fragment` reads all eleven flags, binds `n_dot_v`, `screen_right`, `p_screen_at_zc`, reads `glass_style`, does
  not read `bubble.world_pos`; `glass_shadow.wgsl` compiles; the bubble material's alpha mode is premultiplied.
- **C-3 smog goldens** (`smog_golden_tests.rs`): re-recorded once in WP2 with the lane note; stable after.
- **C-4 runtime media** (`runtime_media_tests.rs`): every admitted atlas loads with its alpha channel intact (not
  dropped by the loader's format conversion, **verify** the texture format is `Rgba8UnormSrgb`).
- **C-5 render pool** (`render_pool_tests.rs`): the glass-shadow child is restyled with its entity; hidden on
  domes.
- **C-6 steady state** (`sync_steady_state_tests.rs`, `sync_allocation_count_tests.rs`): no new allocation, asset
  or entity over the live-battle window; the glass style buffer is written once.

### 6.3 GPU pixel tests (real shaders, real atlases)

- **G-1 clear glass:** a matted unit over a bright terrain patch: pixels inside the disc where α = 0 show the
  terrain (correlation with a no-bubble render above a bound), not a dark disc.
- **G-2 no holes:** over the unit's own dark regions (from the atlas α = 1 mask), the rendered colour matches the
  media sample (no terrain leaks through), the owner's complaint.
- **G-3 film:** the rim band shows wavelength-dependent colour (channel spread above a bound) that moves slowly
  (two shots 0.4 s apart differ, and differ little at 8 frames).
- **G-4 existing GPU tests:** `dome_fill_tests.rs`, `damage_look_gpu_tests.rs`, `concealment_gpu_tests.rs`,
  `mode_atlas_gpu_tests.rs`, `stance_gpu_tests.rs` keep their bounds, or each changed bound is justified in the
  As built section (the film is a different look; the invariants each test protects must still hold).
- **G-5 shadow:** the decal darkens at most 35 % at its centre and brightens a ring at 0.6 R; it fades with
  `driven.z`.
- **G-6 team readability:** D-13's check.
- **G-7 flat disc:** a `clip: true` burrowed unit still shows the optics branch's disc (its tests pass unchanged).
- **G-8 performance:** D-15's budget, measured with the capture procedure below, recorded in evidence.

### 6.4 Visual capture procedure

On the physical GPU, one capture per command:
`WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.json with-gpu-lock <capture command>`,
writing to `~/scratch/soap-film-glass/`. Capture a mixed battle at the default and the closest zoom, a selected unit,
a cloaked unit seen by its owner, a critically damaged unit, a burrowed unit, a building under construction and a
finished one, all on two terrain themes. The orchestrator shows them to the owner beside the lab screenshot.

---

## 7. Acceptance

- **A-1** No simulation crate, golden replay, checksum or determinism result changes.
- **A-2** Every atlas is re-baked from its recorded clip with a matte or a recorded skip; no clip is new (Q0153).
- **A-3** B-1 to B-11, C-1 to C-6, G-1 to G-8 pass; `cargo gate package` is green on the final tree.
- **A-4** `BubbleUniformGpu`'s layout is unchanged; the smog golden re-record lists exactly the changed lanes.
- **A-5** The shader has no runtime key; the only matte is the atlas alpha.
- **A-6** The optics branch's burrowed flat disc works as its plan specifies.
- **A-7** The captures of §6.4 are recorded and shown to the owner; team readability passes D-13's check.

---

## 8. Work packages

Each package hands back after `cargo gate quick` and its own tests; a verifier runs `cargo gate package` (charter
§4). One building agent at a time.

| WP | Content | Depends on |
|---|---|---|
| WP0 | This plan, its README row; the lab archive (D-16) | — |
| WP1 | `asset_baker` matte stage: `matte.rs`, `MatteParams` in `media_style.ron`, provenance v2, determinism proof of today's bake, B-1 to B-7, B-11 | WP0 |
| WP2 | Glass: `bubble_dome.wgsl` film model, `GlassStyleGpu` and binding 5, `film` block, removed fields, premultiplied alpha, back wall, signal mapping, `lower_glass_hit_glow` call; smog golden re-record; C-1 to C-3, G-1 (on a re-baked fixture atlas), G-3, G-4, G-7 | WP1; optics branch on `main` |
| WP3 | Re-bake all 39 atlases with mattes; B-8 to B-10, C-4; evidence of skips | WP1 (may run beside WP2) |
| WP4 | Glass-shadow decal (`glass_shadow.wgsl`), `NotShadowCaster` for unit spheres, pool child; C-5, C-6, G-5 | WP2 |
| WP5 | G-2, G-6, G-8 on the re-baked atlases; captures §6.4; As built | WP3, WP4 |

---

## 9. Sequencing and what of the optics branch is superseded

**Merge order:**
1. `feat/bubble-optics-and-burrow` (`4041b2e8`).
2. This plan's WP2 onward, rebased on it.

WP0, WP1 and WP3's bake code touch no file of that branch.

**Superseded by this plan** (removed from `bubble_dome.wgsl` in WP2): `TEAM_HUE_LOCK`, `TEAM_MENISCUS_STRENGTH`,
`IRIDESCENCE_STRENGTH`, `IRIDESCENCE_EDGE_START`, `SOAP_SWIRL_SPEED`, `INNER_BOUNCE_STRENGTH`,
`MIST_CORONA_STRENGTH`, `TEAM_COLLAR_STRENGTH`, `UNSELECTED_BASE_RING`, `CHROMATIC_DISPERSION`, the `dichroic`
rim, the studio glare lobe, the inner bounce and the mist corona.

**Kept from the optics branch:**
- the burrowed flat disc (its D-5) and `driven.w`;
- `ShellLook::{flat, clip_flat, clip_soil, clip_rim}`, `LayerDef::when_clip` and the burrow effects (its D-3,
  D-4);
- its test adjustments (its D-6);
- its lab under `docs/evidence/bubble-effects-lab/`, as history.

Its D-1 ("keep `BubbleUniformGpu` and `BubbleOptics` byte-identical") is superseded for `BubbleOptics` (D-9). The
uniform's layout stays.

**Plan `2026-11-28-raised-bubble-mist-pillar`:** its lower-glass hook is glass-agnostic. WP2 calls
`lower_glass_hit_glow` where the film's emissive terms are summed (the lab's `flash · 1.6 · smoothstep(−0.3, 0.9,
down)`), whichever plan lands first. If the mist plan's WP4 lands first, WP2 moves the call. If this WP2 lands
first, it adds the hook with a zero lane until the mist plan fills it. Both plans share the lab archive (D-16).

---

## 10. Stop rules

- **SR-1** Any simulation, golden-replay or checksum difference: stop.
- **SR-2** The re-bake's RGB differs from the committed atlases beyond the despilled edge band (R-1): stop and
  report before committing any atlas.
- **SR-3** More than five matted-candidate states skipped by the quality gate: stop and report the list (the
  thresholds may be wrong); do not loosen them silently.
- **SR-4** G-6 fails at `team_cue` up to 3: stop and file the drafted question (§14).
- **SR-5** G-8 over budget after the fallbacks: stop and report figures.
- **SR-6** A shader fails in any variant: fail loudly, no fallback material (§1.2).

---

## 11. Files

| File | Change |
|---|---|
| `crates/asset_baker/src/matte.rs` | new: backdrop fit, grown background, soft edge, temporal, despill, quality gate |
| `crates/asset_baker/src/{ffmpeg_importer,mode_media,provenance,error}.rs` | call the stage; provenance v2; errors |
| `assets/catalog/media_style.ron` | `matte` section |
| `assets/textures/*.png`, `*.provenance.ron` (39 atlases) | re-baked alpha and edge colour; matte records |
| `assets/catalog/bubble_optics.ron`, `crates/client/src/bubble_optics.rs` | `film` block; removed fields; `GlassStyleGpu` buffer |
| `crates/client/src/bubble_shader.rs` | binding 5, premultiplied alpha, zeroed retired lanes |
| `assets/shaders/bubble_dome.wgsl` | film glass; superseded constants removed |
| `assets/shaders/glass_shadow.wgsl`, `crates/client/src/indicators.rs`, `render_pool.rs`, `scene_controller.rs` | glass-shadow decal; `NotShadowCaster` for unit spheres |
| tests named in §6 | new and extended |
| `docs/evidence/raised-bubble-glass-lab/` | lab archive (WP0) |
| `docs/evidence/2026-11-28-natural-soap-film-glass.md` | bake skips, figures, captures (WP5) |

---

## 12. Out of scope and recorded decisions

- **New or edited clips** (owner, Q0153).
- **Refraction of the terrain through the bubble:** the lab draws the background straight through clear glass, and
  so does production. A refracted backdrop needs a scene-colour copy pass.
- **A real environment map:** `env()` is the lab's analytic environment. A captured or baked cube map would be a new
  asset pipeline.
- **Per-team film colours:** the team cue is the tint and the glow (D-13); the film itself stays physical.
- **Domes without the film:** possible by data (D-8) if the captures ask for it; not planned.
- **Matte editing tools:** the matte is computed only; there is no manual paint-over (the quality gate decides).

---

## 13. Risks

- **R-1 Bake determinism:** a different FFmpeg build may decode slightly different RGB. Mitigation: WP1 proves
  today's bake first, and SR-2 compares RGB outside the edge band under a recorded tolerance.
- **R-2 Matte errors on real clips:** glows, sparks and smoke near the backdrop colour can be cut. Mitigation:
  `grow_threshold` with soft edges, B-9 and B-10, the per-atlas override, and captures. Thin emissive beams inside
  the clip may lose their outer halo.
- **R-3 Premultiplied switch:** every additive term must be weighted correctly, or bubbles brighten. Mitigation:
  G-4's existing bounds, and a pixel test of a neutral shell against the expected premultiplied result.
- **R-4 Readability:** a clear bubble shows less team colour than the old meniscus. Mitigation: D-13, G-6, SR-4.
- **R-5 GPU time:** D-15's fallbacks and SR-5.
- **R-6 Smog golden churn:** the re-record is deliberate and isolated in WP2 (A-4).
- **R-7 Unit shadows read weaker:** intended by the owner (lab). The capture review confirms units still sit on the
  ground.
- **R-8 Domes floating:** a matted dome shows terrain through the glass. The foundation plate anchors it. The D-8
  override exists.

---

## 14. Owner questions

None filed now. **Draft** (filed only if SR-4 triggers): "With the clear soap-film glass, enemy units are not
readable enough by colour even at team cue 3. Add an always-on team-coloured ground ring under every unit?
Default: (a) yes, for enemy units only; (b) for all units; (c) no ring, raise the lower-glass glow further."

---

## Amendment 1 (orchestrator, 2026-11-28): WP3 re-bake thresholds, padding fix, and legacy atlas scope

WP3's dry-run over `assets/textures/` hit SR-3 and SR-2 and clarified the inventory of the 39 PNG atlases:

1. **Atlas inventory (39 PNGs = 36 provenance-tracked + 3 legacy/demo):** 34 identity atlases and 2 mode atlases (`burrow_scorpion-burrowed`, `railgun_crawler-siege_mode`) carry `.provenance.ron` records and source clips in `assets/videos/`. Two catalog atlases (`psi_grey`, `rhino_beetle`) have no `.provenance.ron` (`LegacyUnverified`, required by `media_tests.rs`, with early 30-frame center-crops whose heads/edges touch the border) and `concept_video` is the Visual Lab demo with no clip. **Scope:** WP3 re-bakes all **36 provenance-tracked atlases** (`92` states/morphs) from their recorded clips, preserving each atlas's existing framing (`Letterbox`, `ReframedLetterbox`, `CenterCrop`) and `seam` setting (`pulse_bot` keeps `seam: None`), and leaves the 3 non-provenance atlases (`psi_grey`, `rhino_beetle`, `concept_video`) untouched and opaque. `provenance_tests.rs`'s `committed_records_without_framing_load_as_centre_crops` is moved to an in-test v1 fixture now that `pulse_bot.provenance.ron` is upgraded to format v2.
2. **`media_style.ron` `matte` thresholds (SR-3):**
   - `coverage_max: 0.985` (was `0.95`): 16:9 `Letterbox` framing adds ~44% backdrop bars around the subject, so slim studio-backdrop units legitimately reach 95.1%–97.9% background coverage (18 false skips across 7 atlases).
   - `quality_max_rms: 0.035` (was `0.03`): `napalm_wheeler` `Attack` has border RMS `0.0320` where its flame reaches the frame edge while `Idle`/`Walk` are `< 0.030`; raising to `0.035` mats all three states consistently instead of flashing opaque during attack. Only `mothership_carrier` (3 states, RMS `0.0438..0.0496` from a studio floor gradient + shadow) stays skipped by the quality gate (`3 <= 5`, within SR-3).
   - `overrides: { "burrow_scorpion-burrowed": Off }`: its border is uniform enough to pass RMS `< 0.035` and coverage `0.958..0.982`, so an explicit `Off` override keeps the burrowed dirt mound opaque as D-6 specifies.
3. **`matte.rs` post-median padding fix (SR-2):** `pad_transparent_pixels` previously checked `pixel[3] == 0 || (fm.bg_mask[idx] && fm.dist[idx] <= params.alpha_low)` against pre-temporal-median masks, overwriting pixels that `apply_temporal_median` restored to `alpha == 255`. Fix `pad_transparent_pixels` to seed from `pixel[3] > 0` and pad ONLY `pixel[3] == 0`.
4. **B-10 flicker bound:** measured worst boundary-band mean `|Δα|` across all 85 matted states is `67.69 / 255` (`saucer_interceptor Attack`), enforced with bound `72.0 / 255` in `bake_integrity_tests.rs`.
5. **G-4 GPU test adjustments on matted atlases:**
   - `damage_look_gpu_tests.rs`: `NEVER_ABOVE` `0.97 -> 0.99` (measured `0.978` on a bright `0.90` beat because D-12 brown-out dims media only while clear-glass terrain and film reflections stay full light; `darkest = 0.897 < 0.92`, spread `0.081 >= 0.02`).
   - `dome_fill_tests.rs`: added `TimeUpdateStrategy::ManualDuration(1/60s)` in `windowed_dome_child` so 4-shot soap-film swirl drift does not depend on wall-clock render speed, and raised `BUILT_LIMIT` `4.0 -> 6.5` (`4.88` measured at `dome share = 0.1` across clear-glass front+back swirls vs `19.49+` unbuilt).
   - `stance_gpu_tests.rs`: `BURROW_AREA_SHARE` `0.35 -> 0.40` (with matted clear glass, the small upright unit changes `263` pixels instead of the full disc, making the deeply-sunk cap `93/263 = 35.4%`).
   - `raised_body_gpu_tests.rs`: `verify_g1_raised` tolerance `10% -> 25%` plus `observed_lift_px > unraised_lift_px * 2.0` (`118.7 px` measured vs `147.7 px` sphere center because matted upper clear glass + `team_lower_glow` + mist pillar top inside `1.15 * br` shift the luminance centroid downward, still >3x `38.6 px` unraised).

---

## As built

Built on branch `feat/raised-bubble-mist-pillar` across WP1–WP5 (with Amendment 1):

- **WP1 (`49915b65`):** Added `crates/asset_baker/src/matte.rs` (quadratic border fit, 4-connected edge flood fill, island bridging, soft edge, boundary-band temporal median, despill, edge padding, quality gate), `MatteParams` in `assets/catalog/media_style.ron`, provenance v2 (`MatteRecord` / `MatteOutcome`), and unit/compatibility tests `B-1..B-7`, `B-11`.
- **WP2 (`66830d34`):** Replaced the bubble glass in `assets/shaders/bubble_dome.wgsl` with natural soap-film interference and analytic front/back `env()` reflections, `AlphaMode::Premultiplied`, `FilmOptics` (`assets/catalog/bubble_optics.ron`) + 64 B `GlassStyleGpu` storage buffer at `@group(2) @binding(5)`, retired `BubbleUniformGpu` lanes zeroed at 192 B, `lower_glass_hit_glow` integration, smog golden re-record (`C-3`), `C-1`/`C-2`, and `crates/client/tests/soap_film_gpu_tests.rs` (`G-1`, `G-3`).
- **WP3 (`253d7541`):** Re-baked all 36 provenance-tracked atlases (`92` states/morphs: `85` matted, `4` `burrow_scorpion-burrowed` `Off` overrides, `3` `mothership_carrier` quality-gate skips `43.8–49.6` milli RMS; 3 legacy/demo atlases `psi_grey`, `rhino_beetle`, `concept_video` untouched) under Amendment 1's `coverage_max: 0.985`, `quality_max_rms: 0.035`, and post-median padding fix; added `B-8..B-10` (`bake_integrity_tests.rs`) and `C-4` (`runtime_media_tests.rs`).
- **WP4 (`a6923a0f`):** Added `assets/shaders/glass_shadow.wgsl`, `NotShadowCaster` for unit spheres, `GlassShadowMarker` render-pool child (`C-5`), steady-state & Valgrind allocation tests (`C-6`), and `G-5` (`glass_shadow_matches_spec`).
- **WP5 (this commit):** Added `G-2` (`real_atlas_no_dark_interior_holes` on `specter_android`) and `G-6` (`team_readability_at_default_and_farthest_zoom` at shipped `team_cue = 1.00`, passing without triggering SR-4) in `crates/client/tests/soap_film_gpu_tests.rs`; updated `DESIGN.md`, `docs/plans/README.md`, and recorded full verification in [`docs/evidence/2026-11-28-natural-soap-film-glass.md`](../evidence/2026-11-28-natural-soap-film-glass.md).
- **Pending main-machine gate:** Physical RX 580 `G-8` (200-unit `+2.0 ms` budget at 1920×1080) and `§6.4` visual captures were not run on this dev machine and remain for the main machine before merging.
