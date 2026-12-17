# Blueprint: The Grey-Backdrop Pilot in the Client, and ML Matting as a Bake-Time Alpha Source

The owner's decision (chat, 2026-12-09, binding): the old media pipeline is replaced. That pipeline is the
`#FF00AA` rose-magenta key backdrop with the Rust chroma-key matte v4 in `asset_baker`. The new one is a flat
neutral mid-grey backdrop (`#808080`) with ML matting. This plan covers two steps together:

- **Step 1: see the pilot in the game.** Bake the 12 matted pilot clips of `~/scratch/video-qa/pilot_v3_grey/` into
  atlases and show them in the real client, inside the glass bubble and at battle zoom. The owner then judges edges
  and effects.
- **Step 2: the architecture of the matting step.** The Python/PyTorch matting runs outside the Rust build and only
  at bake time, as a versioned tool in the repository. `asset_baker` imports its output, verifies its provenance,
  and never runs or depends on Python. The alpha source stays pluggable: BiRefNet today, and MatAnyone 2 or a Nano
  Banana keyframe mask tomorrow.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-09 against `main` at
`8d4daaec`. It covers presentation and baking only: no simulation crate, golden, checksum or gameplay value changes.
Measurements were made on this machine (24-core Ryzen AI 9 HX 370, 61 GiB, ffmpeg `n9.1`) by throwaway scripts
that were not retained; every figure is repeated here.

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows each merge.
- In this period the owner answers in chat. Every decision that is the owner's is in §12 with a default, and no file
  is filed under `docs/questions/`.

---

## Contents

1. [What exists today](#1-what-exists-today)
2. [Requirements and charter mapping](#2-requirements-and-charter-mapping)
3. [Where the split goes: survey and choice](#3-where-the-split-goes-survey-and-choice)
4. [Design decisions](#4-design-decisions)
5. [Step 1: the pilot in the client](#5-step-1-the-pilot-in-the-client)
6. [Tests](#6-tests)
7. [Work packages](#7-work-packages)
8. [Re-sequencing of the landing plan and the Swarm media plan](#8-re-sequencing-of-the-landing-plan-and-the-swarm-media-plan)
9. [Cost: CPU, disk and repository](#9-cost-cpu-disk-and-repository)
10. [Stop rules](#10-stop-rules)
11. [Risks](#11-risks)
12. [Decisions for the owner](#12-decisions-for-the-owner)
13. [Out of scope and recorded decisions](#13-out-of-scope-and-recorded-decisions)

---

## 1. What exists today

**Shipped media.** `assets/textures/` holds 39 atlas PNGs and 36 provenance records (286 MB), and
`assets/videos/` holds 135 MB of clips. All 36 records are `format_version: 1` and **none is `Keyed`**. Matte v2 to v4
has never produced a shipped atlas, because WP-M4 of plan `2026-11-30-unit-matte-v2-and-glass-landing` never ran.
Every shipped atlas is an opaque studio image on the old slate backdrop.

**The bubble ignores alpha.** In `assets/shaders/bubble_dome.wgsl`, `sample_media` returns
`textureSample(...).rgb`, and the media fills the disc (`video_color`, then `final_alpha = mix(optics_signals.y, 1.0,
F)`). A matted atlas shown today would draw its transparent pixels as the canonical `(0, 0, 0)`, a black disc around
the unit. **Step 1 therefore needs a client change** (D-8). The soap-film shader that composites premultiplied media
(`e0beb95f`, landing plan WP-G1) is held by that plan's stop rule S-6 until every shipped unit atlas is matted.

**Matte v4** (`crates/asset_baker/src/matte.rs`, `matte/`, `matte_check.rs`, `matte_reference.rs`,
`matte_sheet.rs`, `key_check.rs`, `tests/matte_v2_tests.rs`) is a distance keyer on a declared, measured key, with
five refusals. On real generated clips it refused:
- the Swarm worker ant (Q0174: 2 of 32 frames, pockets 0.0102 and 0.0105 against t₀ = 0.0100);
- 8 of 9 Liberator and Viking mode clips, on glow over the key (Q0196).

The owner answered both with "wait for the new pipeline". Parts of matte v4 are not keyer-specific and are reused
here:
- the canonical decode (`canonical_decode.rs`: bit-exact H.264 → 8-bit sRGB, chroma upsampled by a siting-aware
  bilinear filter);
- the checked-in colour tables and OKLab (`canonical_decode/colour.rs`);
- the grid searches (`matte/grid.rs`), the border-band measure (`matte/measure.rs`) and the edge padding (D-7 of the
  landing plan);
- framing, seam repair and `matte-sheet`.

**The pilot** (`~/scratch/video-qa/pilot_v3_grey/`, README there):

- **Clips.** 12 clips made in Google Flow by a browser agent: `Omni 1.2 Flash`, Frames mode, H.264 High
  1280×720 `yuv420p`, `tv`/`smpte170m`, 24/1 fps, 96 frames, with an AAC track; 26 MB in all. The start and end frame
  of each is the same keyframe.
  - Units: `aether_automaton` and `dread_gargoyle`, each with idle, walk, attack and damaged_idle.
  - Buildings: `siege_workshop` and `flesh_forge`, each with idle and damaged_idle.
- **Keyframes.** `Nano Banana 2.1`, JPEG at 1376×768 (not the 1280×720 PNG the hand-in rules require). Walk clips
  start on their own mid-stride keyframe, not on the Idle picture (owner, 2026-12-03). That contradicts
  `handin.rs`'s rule that every clip starts and ends on the identity's installed pin.
- **Prompts.** The per-clip action prompts are in the orchestrator conversation
  `1cca5278-fa20-4ee9-bf60-c5b038cb89d8`, not on disk.
- **Slugs.** None of the four slugs is a catalog identity. `~/scratch/video-qa/reviews.json` files them under the
  owner's prospective factions (`clockwork_artificers`, `nocturne_coven`), which the catalog does not have.
- **`damaged_idle`** is no `AnimState`. `sim_types::AnimState` is `Constructing, Idle, Walk, Attack, Cast, Die`, and
  the enum lives in a simulation crate.

**The matting run** (`~/scratch/video-qa/matting_v3/`, `REPORT.md`):

- **Script.** `pipeline.py` (sha256 `1e2048375e4a…`, 608 lines) runs in a venv with Python 3.12, torch
  `2.15.0+cpu`, transformers `4.57.6`, OpenCV `5.1.0` and NumPy `2.5.4`.
- **Model.** `ZhengPeng7/BiRefNet-matting` at Hugging Face revision `eccde0a8cbdce7ac5fecfeb06340fe7b949e85d9`,
  `model.safetensors` sha256 `a9875de5b1e6…` (845 MB). It is loaded with `trust_remote_code`, which runs that
  revision's `birefnet.py` (2,250 lines).
- **Steps:**
  1. decode to rgb48 by FFmpeg's spline scaler;
  2. a robust quadratic backdrop fit per frame, then a 9-frame temporal median;
  3. BiRefNet at 768² on a square subject crop, with motion-gated 3-tap smoothing;
  4. a "haze" alpha: the minimum alpha that explains the pixel as backdrop plus a colour, gated by OKLab
     distance, keeping only components connected to the subject;
  5. `α = max(subject, haze)`, then decontamination `F = (C − (1−α)·B)/α` in linear light, a hue clamp on a 3 px
     ring, a 0.5 px choke on grey, and a fill under transparent pixels.
- **Outputs per clip:**
  - a VP9 `yuva420p` webm (lossy);
  - premultiplied PNGs of only **4** frames, premultiplied in sRGB-encoded values;
  - `cache/rgba.npy`, straight 8-bit RGBA of all 96 frames (354 MB);
  - `cache/alpha_model.npy`, float16 model alpha (177 MB).
- **Time.** About 6.6 s per frame at 768² on 20 threads, about 10 min per clip; two jobs give 5 to 6 s per frame
  each. The 15 clips took 2 h 10 min. `matting_v3/` is 9.7 GB.
- **Edges.** No coloured fringe on grey. Black ink outlines are kept. Fire, sparks, steam and air streaks survive as
  soft alpha. Mid-grey smoke is lost, by physics. Generator smoke is clipped at the frame edge.
- **MatAnyone 2.** A separate experiment is running on the same 12 clips (`~/scratch/video-qa/matanyone2/`). Its
  licence is the S-Lab License 1.0, non-commercial only. This game is non-commercial, so that licence is acceptable,
  and it is recorded (D-3).

**Measured for this plan: the size of one clip's final alpha** (channel 3 of `rgba.npy`, 96 frames, 1280×720,
8 bits). Both codecs below decode back bit-exact.

| Clip | PNG per frame, total | FFV1 | x264 lossless (gray) | Straight RGBA8, PNG (12 sampled frames, ×96) |
|---|---:|---:|---:|---:|
| `aether_automaton_idle` | 3.73 MiB | 2.37 MiB | 1.75 MiB | ≈ 37 MiB |
| `dread_gargoyle_walk` | 6.86 MiB | 4.88 MiB | 5.15 MiB | ≈ 42 MiB |

The 16-bit model alpha (float16 source) is 97 to 303 KiB per frame, 9 to 28 MiB per clip, because its low bits are
noise.

---

## 2. Requirements and charter mapping

| Requirement | Charter | Where |
|---|---|---|
| The atlas shows real generated frames. Alpha comes from a real matting run and is never painted or faked. Opaque pixels are the clip's own colours | §1.2 | D-1, D-4 (P-checks) |
| A blocked tool, model or asset fails loudly. No fallback to another matte or to opaque | §1.2 | D-4, §10 |
| No Python, torch or model in any Rust crate's build or dependency graph | §3.1, §5, owner | D-1, D-3 |
| No identity named in Rust. Alpha-source ids, tool ids and parameters are data | §3.3, C5, C6 | D-2, D-5 |
| Bit-identical bake output from the same committed inputs on every host | §1.1, landing plan D-1 | D-1, D-5, T-P9 |
| CI tests the real import end to end without torch | §1.2, §4, C15 | D-13, §6 |
| Typed errors, functions ≤ 100 lines, module docs, `PERFORMANCE RATIONALE` | §1.1, §2 | every WP |
| Every new path covered by `crates/gate/suites.ron` | C22 | WP-T, WP-A |
| The pilot never ships, and no shipped catalog row or asset changes for it | §1.2, §3.3 | D-10 |
| Owner decisions written down with defaults | §8, memory note | §12 |

---

## 3. Where the split goes: survey and choice

The recommended direction puts the whole matte in Python: the tool writes premultiplied RGBA frames and `asset_baker`
packs them. Where the boundary between the Python tool and the Rust baker lies decides what can be tested,
reproduced and committed. Four places were considered.

| Option | Tool writes | Baker does | Assessment |
|---|---|---|---|
| **A. RGBA package** (the recommended direction) | Premultiplied RGBA per frame | Frame selection, seam, framing, scale, atlas | Simple, and fastest to Step 1. But:<br>- the colour comes from the tool's own FFmpeg spline decode, a second decoder beside the canonical one;<br>- a package is ≈ 37–42 MiB per clip as 8-bit, more at 16-bit, so it cannot be committed (§9);<br>- a re-bake or a CI byte-identity test then needs files outside the repository or a 10-minute torch run;<br>- every change to decontamination or despill means re-running Python;<br>- the colour physics (known-background unmixing) is untestable in CI. |
| **B. Alpha plates** (chosen) | The final alpha only (8-bit, one plane per frame), plus a record | The colour from the canonical decode of the committed clip and the plate: backdrop fit, unmixing in linear light, ring hue clamp, padding; then as A | The ML judgement (which pixel is subject, smoke or spark) stays in the tool. The physics (given α and a known backdrop, what colour is the foreground) is deterministic Rust:<br>- one decode, the canonical one;<br>- plates are 2–7 MiB per clip, which is committable (§9, O-4);<br>- re-bake and CI byte-identity from the repository alone;<br>- any alpha source plugs in at the narrowest seam: one α per pixel. |
| C. Subject alpha only; haze in Rust | Model alpha before haze | B plus the haze pass | Moves more physics into Rust, but the haze rule is tuned together with each alpha source (MatAnyone's alpha already holds soft effects), and its connectivity tracking is a heuristic, not physics. The 16-bit plates are 3–4× larger (§1). Recorded as a possible later amendment, not chosen. |
| D. Rust runs the model (ONNX Runtime, `tch`) | — | Everything | Rejected. It puts a native ML runtime and 845 MB of weights into a workspace crate's build, against the owner's direction and charter §5. Results also vary with the runtime build, which breaks the byte-identity of D-1. |

**Choice: B.** The tool writes **final alpha plates**: subject and haze combined, choked, at the clip's full
resolution, one 8-bit plane per source frame. `asset_baker` computes colour from those plates and the committed clip
by the same known-background equation the pilot used, in IEEE-exact Rust. This refines the recommended direction
rather than reversing it:
- Python still runs outside the build, only at bake time, versioned, with pinned dependencies and hashed weights;
- the baker still skips its own keying, verifies provenance, and never runs Python.

It changes one thing: the tool's output is the alpha, not the colour.

**Why 8 bits.**
- The atlas alpha is 8 bits.
- A premultiplied contribution `α·F = C − (1−α)·B` errs by at most `|B|·Δα ≤ 0.22/510` in linear light from alpha
  quantisation, under one 8-bit sRGB step at grey.
- The pilot's own `rgba.npy` alpha is already 8 bits.

**Why PNG per frame, not FFV1 or lossless x264.**
- The lossless codecs save only 25–55 % (§1).
- PNG is decoded by the `image` crate already in the baker, exactly and without FFmpeg.
- A plate set is a directory that a human can open.

WP0 re-measures the sizes on all 12 clips before the format is fixed (stop rule S-P1).

**What colour unmixing can't do, and so the tool must not leave to it.**
- Unmixing assumes `C = α·F + (1−α)·B` with B the backdrop. Where the generator lit the subject with the backdrop's
  colour (spill on magenta), α and F cannot both be recovered. That is why the hue clamp of the pilot's step 5 is
  kept (D-5) and why grey, which has no hue to spill, was chosen.
- Mid-grey smoke stays unrecoverable on any route (§13).

---

## 4. Design decisions

### D-1. The tool owns the alpha; the baker owns the colour

- **Tool (Python, `tools/matting/`).** Committed clip → `FrameAlpha` plates and a record (D-2). It may use any model
  and any heuristic. Its result is **not** claimed reproducible across hosts or library builds. It is fixed by the
  hashes of what it wrote, and a re-run is a new matte with a new record.
- **Baker (Rust).** Committed clip plus plates → atlas, deterministically: canonical decode, backdrop fit, unmixing,
  ring clamp, padding, seam repair, framing and area scaling. The same inputs give the same PNG bytes on every host
  (T-P9). Verification never re-runs the tool.
- **No Rust crate depends on the tool.** The baker reads its output files. The tool may call the baker binary
  (`asset_baker decode-frames`, D-3) and never the reverse.

### D-2. The plate set and its record

A plate set is one directory per clip:

```text
<plates-root>/<clip-stem>/<plate-set-id>/
    plates.ron            the record below
    alpha/000000.png      8-bit grayscale PNG, the clip's full frame size, one per source frame, in decode order
    alpha/000001.png
    ...
```

`plates.ron` (strict RON, `deny_unknown_fields`, `format_version: 1`):

```ron
(
    format_version: 1,
    source: (clip_file: "<stem>.mp4", clip_sha256: "...", decoded_sha256: Some("..."),
             decoder: "asset_baker decode-frames 0.x / canonical-bt601-bilinear", frames: 96,
             width: 1280, height: 720),
    tool: (id: "space-scuffle-matting", version: "1.0.0", tree_sha256: "...",   // hash of tools/matting/ at run time
           lock_sha256: "..."),                                              // hash of the dependency lock file
    alpha_source: (id: "birefnet_haze", models: [(id: "ZhengPeng7/BiRefNet-matting",
                   revision: "eccde0a8cbdce7ac5fecfeb06340fe7b949e85d9", weights_sha256: "a9875de5...",
                   licence: "MIT")],
                   seed_mask_sha256: None),                                  // e.g. a keyframe's real alpha
    params: { "res": "768", "choke_px": "0.5", "haze_margin": "0.012", ... },  // every parameter, as strings
    backdrop: (srgb8: (131, 131, 131), spatial_range_lin_milli: 5, noise_oklab_milli: 7),  // tool's own measure
    host: (cpu: "...", threads: 20, torch: "2.15.0+cpu"),                    // for the record only
    plates_sha256: "...",          // SHA-256 over the concatenated decoded 8-bit planes, frame order
    files_sha256: { "alpha/000000.png": "...", ... },
)
```

- `plate-set-id` is the first 16 hex digits of `plates_sha256`. Two runs that wrote the same alpha share a
  directory. Two different runs never overwrite each other.
- `alpha_source.id`, the model ids and the parameter names are opaque data to the baker. It records them and checks
  `alpha_source.id` against the accepted list of D-6 in strict mode only. No Rust code names a model.
- `seed_mask_sha256` covers the Nano Banana case. A keyframe with a real alpha channel, made by the image model, seeds
  the first-frame mask of a video matter (MatAnyone's input). The keyframe's bytes are then part of the record.

### D-3. The tool: `tools/matting/`

- **Layout.**
  - `pyproject.toml`, and `uv.lock` or `requirements.lock` with `--require-hashes`.
  - `matting/` package:
    - `cli.py`;
    - `decode.py`, which calls the baker's decode, see below;
    - `backdrop.py`, `haze.py` and `plates.py`, the model-free parts;
    - `sources/` with one module per alpha source (`birefnet_haze.py` first);
    - `vendor/birefnet/`, the model code copied from revision `eccde0a8` with its licence file and source
      commit.
  - `tests/`.
  - `README.md`, which states the licence of every source.
- **Pinned and hashed.**
  - Dependencies are installed only from the lock file, with hashes. torch is the CPU wheel.
  - Weights are fetched by revision and checked against `weights_sha256` **before** they are loaded. A mismatch is a
    hard error (S-P2).
  - Model code is the vendored copy and never `trust_remote_code`, so no downloaded Python runs.
- **Input.** `asset_baker decode-frames --clip <mp4> --out <dir>` (a new free baker subcommand, WP-A) writes the
  canonical 8-bit sRGB frames as PNG and prints `decoded_sha256`. The tool mattes exactly the pixels the baker will
  unmix, so there is one decoder of record.
  - The pilot's plates came from FFmpeg's rgb48 spline decode instead. Their record says so, and the P-checks below
    measure the difference.
  - Whether the 8-bit canonical input changes BiRefNet's edges visibly is checked in WP-T on 3 pilot clips (stop rule
    S-P3).
- **Alpha sources are plugins.** Each source module exposes `run(frames, backdrop, params, seed_mask) -> alpha
  planes`. The registry is a dict in `sources/__init__.py`. `birefnet_haze` is today's pipeline steps 3 and 4. A
  `matanyone2_haze` or `nanobanana_seeded_matanyone2` source is added by the experiment that proves it, with its
  licence in the README. Every source's output passes through the same choke and plate writer.
- **CPU only.** The RX 580 has no usable PyTorch backend (no ROCm for gfx803). Threads come from `--threads`. Memory
  per job is measured in WP-T and stated in the README, with the server headroom of the GPU-and-disk guide applied.
- **Never in CI's torch path.** The model-free modules and the plate writer are tested in CI by a light job (D-13).
  The model path is tested on the bake machine (`tests/test_model_e2e.py`, opt-in by `MATTING_MODEL_TESTS=1`), and
  the verifier of WP-T runs it.
- **Previews.** The tool keeps writing its preview and compare sheets (dark, bright, checker, 160 px bubble) to the
  output's `preview/` directory, never into the plate set.

### D-4. The baker's import checks (P-1 to P-8)

`bake-unit-videos` and `bake-mode-videos` gain `--plates <state>=<dir>` (one per state). A state baked with plates
skips the keyer entirely. Before any pixel is written, every state's plate set passes:

- **P-1 Integrity.** The `plates.ron` format is known. Every listed file exists and hashes as recorded.
  `plates_sha256` equals the hash of the decoded planes.
- **P-2 Identity.** `source.clip_sha256` equals the committed clip the bake names. Frame count and size equal the
  clip's, by `probe_stream` and the decode. When the record carries `decoded_sha256`, it equals the bake's own decode
  (S-1 of the landing plan applies).
- **P-3 Backdrop agreement.** The baker fits the backdrop itself (D-5). Its mean sRGB differs from the tool's
  `backdrop.srgb8` by at most `backdrop_agreement` (data). A plate set computed on another clip or another crop fails
  here.
- **P-4 Nothing invented.** Pixels with α ≥ `opaque_alpha` (data) at least `ring_px + 1` inside the silhouette keep
  the decoded colour exactly: unmixing with α = 1 is the identity, so this holds by construction and is asserted. The
  atlas's opaque colours are the clip's.
- **P-5 Transparent means backdrop.** Among pixels with α = 0, the share whose OKLab distance to the fitted backdrop
  exceeds `noise × k_far` (data) is at most `max_far_transparent_share`. This catches a matte that cut away part of
  the subject. Isolated sparks dropped by the haze connectivity rule land here, which is why it is a bounded share
  and not zero.
- **P-6 Backdrop means transparent.** Outside the silhouette dilated by `haze_reach_px`, the share of pixels with α > 0
  that lie within the backdrop's noise is at most `max_kept_backdrop_share`. This catches a matte that kept a floor,
  a vignette or a shadow.
- **P-7 Coverage.** The per-frame opaque share is within `[coverage_min, coverage_max]`, the same intent as R-5.
- **P-8 Accepted tool (strict only).** `tool.id`/`version`/`tree_sha256` and `alpha_source.id` with its weight
  hashes appear in the accepted list of D-6. A non-strict bake of a plate set from an unlisted tool (the pilot's
  scratch script) is allowed and recorded. `audit-media --strict` refuses its atlas.

Each refusal is a typed `PlatesError` variant carrying the measured numbers. WP0 measures P-3, P-5, P-6 and P-7 on
all 12 pilot clips **before** any threshold is written. The data values are set from those measurements with a
stated margin and never tuned to let a clip pass (S-P4). A clip that fails is regenerated or re-matted with another
alpha source, never patched (charter §1.2).

### D-5. The colour stage (Rust, deterministic)

New module `crates/asset_baker/src/plates/` (`record.rs`, `backdrop.rs`, `unmix.rs`, `checks.rs`), ported from
`pipeline.py`'s step 5 with the same physics:

1. **Backdrop fit.** Per frame, a robust quadratic surface `B(x, y)` in linear light is fitted to the border band
   (`border_px`, data). It is the least-squares solution of the 6-term basis by normal equations and Gaussian
   elimination in fixed order, with inliers by median + 5·σ_MAD of the OKLab distance. A temporal median of
   `backdrop_median_frames` (data, 9 in the pilot) follows, per coefficient. Only `+ − × ÷ sqrt` in a fixed order
   run, with the checked-in sRGB tables, as `canonical_decode::colour` already does (landing plan D-1 and F-13).
2. **Unmixing.** For α > 0: `F = (C − (1−α)·B)/α` in linear light, clamped to `[0, 1]`, encoded with the tables.
3. **Ring hue clamp.** On the ring of `ring_px` around α < 1, the backdrop-chroma component of F, relative to the
   nearest interior pixel (one `grid::reach` search per frame, as in WP-M7), is held within ±`ring_chroma_limit`
   (data), in both directions, as in the pilot. On grey the backdrop has no chroma, so this mainly removes the
   complementary fringe of over-subtraction.
4. **Padding and canonical transparency.** These are landing plan D-7, unchanged: colour padded `pad_px` into α = 0,
   and `(0, 0, 0, 0)` beyond.
5. **Then, as today:**
   - frame selection for the budget;
   - seam repair, with the cross-fade on **premultiplied** RGBA so edges do not darken (the landing plan's A3.2
     precedent: matte before cross-fade);
   - framing, where letterbox bars are transparent;
   - area scaling in premultiplied linear integers, then un-premultiplied to straight sRGB for the atlas (D-7).

The parameters live in a new `plates:` block of `media_style.ron` (D-6). A change of any of them, or of
`PLATES_ALGORITHM_VERSION`, changes the block's hash and makes `rebake --changed-only` re-bake (landing plan D-10
mechanism).

### D-6. Data: style generation `g3`, the `plates` block, the route per generation

`assets/catalog/media_style.ron`:

- **`style.versions."g3"`**, the grey backdrop. Its sentence is the pilot's clip suffix, adapted to the house rules:
  flat uniform neutral mid-grey `#808080` edge to edge, no floor, shadow, gradient or vignette, locked camera,
  subject whole with a margin, 3/4 view toward the lower right, effects fading before the frame edge, seamless loop.
  Its `negative_terms` drop g2's magenta-specific wording and add "smoke column, coloured backdrop".
  - `current` moves to `g3` only when WP-H lands.
  - g1 and g2 stay registered, because ledger lines cite them, and the ledger immutability test forbids editing used
    texts.
- **`pin_text_by_generation`**: g3's keyframe sentence is the pilot's image suffix, under the same rules (no
  franchise names, `deny_list`). The prompt golden files (`tests/fixtures/unit_prompts_golden.txt`) gain the g3
  composition only when `current` moves. Until then they are unchanged.
- **`routes`**: style generation → alpha route. `g1: Opaque` (the slate clips, as shipped), `g2: Keyed` (matte v4,
  until D-12 retires it), `g3: Plates`. The strict audit refuses a state whose route and provenance disagree, for
  example a g3 clip baked opaque.
- **`plates`**: the parameters of D-4 and D-5, and **`accepted_tools`**, a list of
  `(tool_id, version, tree_sha256, alpha_sources: [(id, models: [(id, revision, weights_sha256)])])`. Adding an
  alpha source to production is one reviewed data change after its experiment's evidence. Ids are opaque keys, so no
  Rust names them (C5).

### D-7. Atlas alpha convention

Atlases store **straight 8-bit alpha with sRGB colour**, padded under α = 0 (D-5 step 4), in the existing
`Rgba8UnormSrgb` upload:
- the GPU decodes sRGB per channel, then filters, and the padding keeps bilinear edges free of black;
- the shader premultiplies after decoding.

Premultiplied storage in an sRGB texture would decode `sRGB(α·F)` instead of `α·F` and darken every edge. The
pilot's 4 premultiplied PNGs used that encoding, which is one more reason they are not the interchange format.

`FlipbookAtlasMeta` gains `alpha: AtlasAlpha` (`Opaque` default, `Straight`), serialised only when not `Opaque`, as
`morphs` is. Every existing manifest therefore keeps its bytes. The baker writes `Straight` for a plates bake and
for a matte v4 bake.

### D-8. Client: a matted atlas in today's glass bubble

- `client::media` reads `alpha`. A bubble's uniform gains one feature flag, `FLAG_MEDIA_ALPHA`.
- `bubble_dome.wgsl`'s `sample_media` returns `vec4`. On the opaque path everything is computed exactly as today, so
  shipped atlases render the same pixels (G-1).
- With the flag:
  - the media is premultiplied after decode;
  - frame blending mixes premultiplied values;
  - the lens, tint, CRT and construction terms act on the premultiplied colour;
  - the media's coverage scales the disc's own opacity. Where α = 0, only the glass (Fresnel rim, specular, signals,
    selection) is drawn over the scene behind.
- The blend state of the bubble pipeline is read first. If it is straight-alpha blending, the shader returns straight
  colour, `rgb / alpha` where alpha > 0 (**verify** in `bubble_shader.rs`).
- Shadows are as on `main` (Q0156's default). A matted unit keeps the sphere's shadow.
- **This is not the soap-film shader of WP-G1.** It is the minimum that shows a matted atlas truthfully inside
  today's glass. WP-G1 later builds on the same flag (§8). The owner may ask instead for a scratch capture with the
  branch's soap-film look (O-9).

### D-9. Provenance format 4 and clip origins

- `StateMatte::Plates { plates_sha256, plate_set_id, tool, alpha_source, params_sha256, backdrop_srgb8,
  checks: PlatesChecks }`. `PlatesChecks` holds the P-3 and P-5 to P-7 figures in thousandths. The landing plan's
  `Keyed` and `Opaque` variants and their readers are unchanged until D-12.
- `ClipOrigin::ExternalClip { generator, model, prompt_sha256: Option, prompt_variant: Option, keyframe_sha256:
  Option, last_frame_sha256: Option, style_version: Option, ledger_line: Option }`. This is a clip made outside the
  pipeline by a generator other than Veo's API (Google Flow with Omni or Nano Banana).
  - The strict audit requires `ledger_line` (an `external_downloaded` line written by hand-in v2, WP-H) and a
    prompt.
  - A non-strict scratch bake may leave both `None`, and the record then says "unrecorded", as `LegacyVeo` does for
    Veo.
- The **ledger** gains no event for a matting run. The ledger records generation and spend, and matting costs
  nothing. The matting run is recorded in the plate set and the provenance. Hand-in v2 adds a `generator` field to
  `external_downloaded`, defaulting to Veo for old lines.

### D-10. The pilot identities: scratch-only rows, never shipped

The four pilot slugs are designs of factions the catalog does not have. Showing their media under existing slugs
would draw one creature's film for another identity, which is the substitution plan 39 removed (charter §1.2), even
in scratch. So:

- **A scratch bundle.** `~/scratch/grey-pilot/bundle/` is a copy of `assets/` made by `cp -a`, with
  `SPACE_SCUFFLE_ASSETS` pointing at it. Both the client (`assets.rs`) and the baker (`assets_root.rs`) honour that
  variable. Nothing is committed from it.
- **Its catalog** gains the four pilot rows under their own slugs. Each row copies the gameplay block of the shipped
  archetype closest in role and drawn size, chosen and recorded in WP-1:
  - a ground walker for `aether_automaton`;
  - an air unit for `dread_gargoyle`;
  - production structures for `siege_workshop` and `flesh_forge`.

  Each row's `veo_prompts` holds the pilot's real prompts (WP0 recovers them), and its faction is an existing one.
  The bundle's `media_style.ron` gets their framing (the gargoyle letterboxed: its wings span the frame width) and
  loop entries.
- **A scratch loadout and scenario** (`start_loadouts.ron` entry, `scenarios/grey_pilot.ron`):
  - two small opposing groups of the pilot units attack-move into each other, so Idle, Walk and Attack all play at
    battle zoom;
  - the pilot buildings stand finished at both bases;
  - the damaged variants (D-11) stand apart.
- **No production Rust names a pilot slug** (C5). Only the scratch data does. The scratch bundle is an ordinary
  bundle; no code path knows it is a pilot.

### D-11. `damaged_idle`: shown separately, not a new state

A damaged look per hit-point band would be a new presentation mechanic. It is not an `AnimState`, which the simulation
publishes. It would be a client choice by `hp_ratio`, with a data threshold, a new manifest slice key, and an
interaction with the shader's existing damage cracks and brown-out. That needs its own plan and the owner's view on
whether a units' damaged loop is wanted at all; StarCraft II has none for units, only burning structures.

For Step 1, each pilot identity gets a second scratch row, `<slug>_damaged`, whose **Idle** slice is the
`damaged_idle` clip. The row is unarmed and has no orders, so only Idle is ever requested. The owner sees healthy and
damaged side by side at the same zoom, and no code learns the word "damaged". Out of scope here (§13, O-2).

### D-12. Matte v4 and the existing atlases

- **The slate atlases stay** and remain the shipped media until each identity's grey clips are handed in, matted and
  baked. Then that identity's atlas is replaced by `rebake --changed-only` (landing plan §8 policy 2).
- **Matte v4 is frozen now** (no further amendments) and **removed by WP-X** once the owner has approved Step 1 and
  the first production plates atlas has shipped.
  - WP-X deletes the keyer, refusals, reference matte, `key_check`, the `matte` block of `media_style.ron`, the g2
    route and `matte_v2_tests.rs`, about 6,000 lines (**verify**).
  - It keeps what D-5 reuses: grid, measure, colour tables, padding and the sheet code.
  - It also keeps the format-3 `Keyed` **reader**, so evidence branches' records still parse. No shipped record has it
    (0 of 36).
- **The magenta scratch clips.** The Liberator and Viking mode clips (Q0196) and the Swarm ant (Q0174) could be
  re-matted free through the tool: the pilot's magenta comparison cut the edge ring's magenta share from 0.59–0.71 to
  0.02–0.03. They would sit on a different look from their identities' slate defaults. Default: hold, and regenerate
  them on grey with their identities (O-8).

### D-13. CI without torch, and real end to end

- **Rust (every push).**
  - Unit tests of the colour stage on synthetic mixes: `C = α·F + (1−α)·B` over grids of F, α and quadratic B.
  - Integration tests on a **committed real fixture**: one pilot clip (`aether_automaton_idle.mp4`, 2 MB) and its
    real plate set (3.7 MiB), under `crates/asset_baker/tests/fixtures/plates/`. They are real tool output, never
    under `assets/`, so charter §1.2's runtime rule is not touched, and no production code names them.
  - The fixture's plate set is the canonical-decode run of WP-T, so P-2's `decoded_sha256` is checked too.
  - Its atlas bytes are asserted equal across two bakes (T-P9) and equal to a committed hash.
- **Python (every push, light job).** `tools/matting/tests/` without torch: backdrop fit, haze, choke, the plate
  writer and the record schema. The test suite injects a stub alpha source (a test double), and a round-trip test
  feeds the tool's record to `asset_baker` (`plates verify`), so both ends agree on the format. The job installs
  NumPy and opencv-headless from the lock with hashes, in about 1 min. Its addition to `.github/workflows/ci.yml` is
  O-6. Without it, these tests run in the verifier's checklist.
- **Model path (bake machine, verifier).** `MATTING_MODEL_TESTS=1 pytest tools/matting/tests/test_model_e2e.py` mattes
  8 frames of the fixture clip and checks that the result is within the P-checks and close to the committed plates
  (mean |Δα| bound measured in WP-T). A run with the variable unset under `CI=true` fails loudly instead of skipping,
  as GPU opt-outs do.
- **Shipped atlases (from the first production plates atlas).** Production atlases are covered by the runtime and
  bake-integrity tests as today:
  - `runtime_media_tests` and `bake_integrity_tests` load them from runtime paths;
  - `audit-media --strict` verifies the plate hashes, accepted tools and P-check figures in provenance;
  - if the plates are committed (O-4), a `rebake` byte-identity test runs over every plates atlas in the `package`
    tier.

---

## 5. Step 1: the pilot in the client

| Step | What | Where |
|---|---|---|
| 1 | Recover the 12 clips' prompts from conversation `1cca5278-…` (`t3_thread_read`) and write them into the scratch catalog rows | WP0 |
| 2 | Export plate sets from the pilot's `cache/rgba.npy` alpha (final, after choke), with a `plates.ron` naming the scratch `pipeline.py` sha256, the FFmpeg spline decoder and `decoded_sha256: None`. No model re-run: about 1 min per clip | WP-1, small script in `~/scratch/grey-pilot/`, not committed |
| 3 | Build the scratch bundle (D-10) | WP-1 |
| 4 | Non-strict bake of each pilot identity, `--plates` per state, origin `ExternalClip` with `generator: "Google Flow"` and the recovered prompt hashes. P-1 to P-7 run. A failure is reported with its figures, not worked around | WP-1 |
| 5 | `matte-sheet` (now also for plates states): frames on sand, black and checker, alpha, and the tool's preview beside the baked frame | `~/scratch/grey-pilot/sheets/` |
| 6 | The client on the physical GPU, under `with-gpu-lock`, `WGPU_BACKEND=vulkan` and `VK_ICD_FILENAMES`. Scenario `grey_pilot`; captures at battle zoom (the default camera distance) and at the zoom-in limit, on the bundle's sand map; one 10 s recording | `~/scratch/grey-pilot/captures/` |
| 7 | The owner judges (O-1 gate). Findings become an amendment. Approval releases WP-T, WP-H and WP-X | chat |

Step 1 needs **WP-A and WP-C only**, both real production code. Nothing in Step 1 is thrown away: the same import,
checks, provenance and client path carry the production media.

---

## 6. Tests

**Unit tests (`plates/*.rs`, `#[cfg(test)]`).**

| Test | What it checks |
|---|---|
| U-P1 | Synthetic straight mixes over a quadratic B: unmixing recovers F within 2/255 for α ≥ 0.1, and the premultiplied `α·F` within 1/255 for all α |
| U-P2 | The backdrop fit recovers a known quadratic within 1/1000 in linear light with 5 % outliers (sparks) in the band. The temporal median ignores one frame with a flash |
| U-P3 | The ring clamp: a rim pixel over-subtracted toward the complementary hue is clamped, and a pixel `ring_px + 1` inside is unchanged |
| U-P4 | Each of P-1 to P-8 refuses its synthetic case with its typed variant and figures |
| U-P5 | The record parser: unknown fields, a bad hash, a missing frame and an id outside `[A-Za-z0-9_.-]` are each refused |
| U-P6 | The premultiplied cross-fade: two frames that differ only in α keep their colour |
| U-P7 | The determinism grep: no host transcendental in `plates/` (C23 style) |

**Integration tests (`crates/asset_baker/tests/plates_tests.rs`, new), on the committed fixture.**

| Test | What it checks |
|---|---|
| T-P1 | The fixture bakes with `--plates`; provenance format 4 records `Plates` with P-figures. The manifest says `alpha: Straight` |
| T-P2 | P-4 on real data: every opaque interior pixel of every kept frame equals the canonical decode |
| T-P3 | Swapping the plate set of another frame range or clip fails P-2 or P-3 |
| T-P4 | A plate set with one PNG altered by one byte fails P-1 |
| T-P5 | `audit-media --strict` refuses the fixture atlas if its tool is removed from `accepted_tools` (P-8), and accepts it otherwise |
| T-P6 | Canonical transparency: every α = 0 pixel beyond `pad_px` is `(0, 0, 0, 0)` |
| T-P7 | Seam repair: the loop wrap of the fixture's Idle is within the loop-check bounds, as for opaque clips |
| T-P8 | `rebake --changed-only` re-bakes when a `plates` parameter changes and leaves the atlas byte-identical when nothing changed |
| T-P9 | Two bakes give identical PNG bytes, equal to the committed hash |

`manifest_tests.rs` gains the `alpha` round trip, and a check that every existing manifest's bytes are unchanged.

**Client.**
- **G-1, opaque unchanged (`gpu_validation_tests.rs`).** A capture of an opaque atlas bubble before and after WP-C is
  byte-identical on lavapipe. The existing GPU tests and smog goldens stay unchanged.
- **G-2, alpha honoured (`runtime_media_tests.rs` or a new `media_alpha_gpu_tests.rs`, through `gpu_run.rs`).** A
  `Straight` atlas, the plates fixture baked to a temporary bundle:
  - the disc centre over the subject differs from the ground by at least the ΔE of an opaque unit;
  - a disc pixel where α = 0 equals the ground seen through the glass within the glass's own ΔE;
  - an edge ring has no pixel darker than both the subject and the ground (premultiplied correctness).
- **G-3.** A `Straight` atlas without `FLAG_MEDIA_ALPHA` support in the shader would fail admission: the shader is
  validated with the flag on and off.

**Tool (`tools/matting/tests/`).** These are pytest tests: backdrop fit, haze, choke, plate writer, record schema,
and the record round trip with `asset_baker plates verify`; plus the opt-in `test_model_e2e.py` (D-13).

**Gate catalog and guides.**
- `crates/gate/suites.ron`:
  - `asset_baker/plates_tests` is `fast`; the G-2 target is `gpu`;
  - a rule `tools/matting/**` → `asset_baker/plates_tests`, so C22 covers the path;
  - `media_style.ron`'s existing rule also selects `plates_tests`.
- `docs/guides/test-gates.md`, `asset_baker` row: the subject "pre-matted alpha plates import" with `plates_tests.rs`
  (C15).
- `docs/guides/gpu-and-disk.md`: a line on the matting tool's CPU and memory use on the shared server.

---

## 7. Work packages

Sizes are production lines plus test lines, estimated. Each WP hands back after `cargo gate quick` and its own tests;
the verifier runs `cargo gate package` on the final tree (charter §4.3). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, and bakes, sheets and captures go under `~/scratch/`.

| WP | Content | Size | Files | Depends on | Acceptance |
|---|---|---|---|---|---|
| **WP0** | Records and measurement:<br>- this plan's README row;<br>- recover the 12 prompts (§5 step 1);<br>- measure on all 12 pilot plate sets the P-3, P-5, P-6 and P-7 figures, the plate sizes (PNG, FFV1, x264 lossless) and the decode difference (spline rgb48 vs canonical 8-bit) at opaque interiors;<br>- propose the `plates` data values with margins | S (docs, scratch scripts) | `docs/evidence/2026-12-09-grey-pilot-matting.md` (new) | — | Figures table for 12 clips; each proposed threshold cites its measured worst case and margin; prompts on disk in scratch |
| **WP-A** | The plates import:<br>- `plates/` (record, backdrop, unmix, checks);<br>- `--plates` on `bake-unit-videos` and `bake-mode-videos`;<br>- `decode-frames` and `plates verify` subcommands;<br>- provenance format 4 (`StateMatte::Plates`, `ClipOrigin::ExternalClip`);<br>- the manifest `alpha` field;<br>- the `plates` and `routes` blocks in `media_style.ron` (no `g3` yet, `current` unchanged);<br>- `matte-sheet` for plates states;<br>- the committed fixture;<br>- U-P1 to U-P7, T-P1 to T-P9 | L (about 1,300 + 1,100 test lines; fixture 6 MB) | `crates/asset_baker/src/{plates/*.rs (new), plates.rs, provenance.rs, manifest.rs, ffmpeg_importer.rs, rebake.rs, matte_sheet.rs, media_audit.rs, main.rs, mode_cli.rs, error.rs, lib.rs}`, `assets/catalog/media_style.ron`, `tests/{plates_tests.rs (new), manifest_tests.rs, provenance_tests.rs}`, `tests/fixtures/plates/**`, `crates/gate/suites.ron`, `docs/guides/test-gates.md` | WP0 | Tests green; every existing manifest and provenance byte-identical; no atlas under `assets/` changed; `cargo clippy -p asset_baker --all-targets` clean |
| **WP-C** | The client alpha path (D-8): `FLAG_MEDIA_ALPHA`, the `vec4` sample, premultiplied composition, G-1 to G-3 | M (about 250 + 450 test lines) | `assets/shaders/bubble_dome.wgsl`, `crates/client/src/{bubble_shader.rs, media.rs}`, `crates/client/tests/{gpu_validation_tests.rs, media_alpha_gpu_tests.rs (new)}`, `crates/gate/suites.ron` | WP-A (manifest field) | G-1 byte-identical; G-2 green on lavapipe and on the RX 580 under the lock; frame time p50 within +0.2 ms of `main` in the 400-unit battle (`with-gpu-lock`) |
| **WP-1** | Step 1, the pilot (§5 steps 2 to 6): scratch export, bundle, bake, sheets, captures, recording; evidence with the P-figures and the captures' paths; **owner review** | data, scratch only | `docs/evidence/2026-12-09-grey-pilot-matting.md` | WP-A, WP-C | The 12 states baked or refused with figures; captures at two zooms; owner verdict recorded. No file under `assets/` or catalog changed in the repository |
| **WP-T** | The tool in the repository (D-3): lock with hashes, vendored BiRefNet code and licence, weight check, canonical decode input, plugin registry with `birefnet_haze`, plate writer, previews, pytest suite, opt-in model test, README with licences, time and memory; regenerate the fixture's plate set through it (canonical decode) | M (about 900 Python + 500 test lines) | `tools/matting/**`, `crates/asset_baker/tests/fixtures/plates/**` (replaced), `crates/gate/suites.ron`, `.github/workflows/ci.yml` (if O-6), `docs/guides/gpu-and-disk.md` | WP-A; owner O-5 | `pytest` green without torch; model test green on the bake machine; the fixture plates differ from the scratch ones by a measured, recorded mean \|Δα\|; S-P3 judged on 3 clips' sheets |
| **WP-H** | Production intake:<br>- hand-in v2 for Flow clips (generator, model, per-state keyframes: the Walk keyframe allowed, its own hash; 1376×768 originals with their scale-and-crop recorded as `handin_pin` does);<br>- `external_downloaded.generator`;<br>- `g3` and `pin_text_by_generation`;<br>- `routes.g3 = Plates`;<br>- `accepted_tools` with WP-T's tool;<br>- strict audit of plates (P-8, route agreement);<br>- `current` → `g3` with the prompt golden re-recorded;<br>- `docs/media/README.md` §: grey hand-in and matting steps | M (about 700 + 600 test lines) | `crates/asset_baker/src/{handin.rs, handin_pin.rs, ledger.rs, style_generations.rs, prompts.rs, provenance.rs, media_audit.rs}`, `assets/catalog/media_style.ron`, `tests/{handin_tests.rs, prompt_tests.rs, ledger_tests.rs}`, `tests/fixtures/unit_prompts_golden.txt`, `docs/media/README.md` | WP-T; owner approval of Step 1 | A synthetic hand-in of the fixture clip imports, bakes and passes `audit-media --strict`; ledger immutability test green; the golden changes only by the style sentence |
| **WP-X** | Retire matte v4 (D-12) | M (mostly deletions; about −6,000 lines, +200) | `crates/asset_baker/src/{matte.rs, matte/*, matte_check.rs, matte_reference.rs, key_check.rs, …}`, `tests/matte_v2_tests.rs`, `assets/catalog/media_style.ron`, `crates/gate/suites.ron`, the landing plan's README row | WP-H and the first production plates atlas on `main` | `cargo gate package` green; format-3 `Keyed` records still parse (test); no command references the keyer |
| **WP-R1** | Records: the amendments of §8 in the landing and Swarm plans, `DESIGN.md` §4 "Media coverage" note, B-261 re-pointed (closed by WP-X: the branch's matte can no longer land), README rows | S (docs) | the two plans, `DESIGN.md`, `docs/plans/README.md` | WP-1 verdict | C17, C18 green |

**Order.** WP0 → WP-A → WP-C → WP-1 (**Step 1, owner gate**) → WP-T → WP-H → production hand-ins → WP-X. WP-R1 follows
the gate. WP-T may start in parallel with WP-C, because it only needs WP-A's record format and `decode-frames`. At most
two building agents run at once (charter §4.3).

Amendment 3 (A3.10) adds WP-K, WP-GS, WP-P, WP-L, WP-Q and WP-O9, splits WP-T into WP-T1 and WP-T2, and gives
the order after Step 1's approval.

---

## 8. Re-sequencing of the landing plan and the Swarm media plan

**Landing plan `2026-11-30-unit-matte-v2-and-glass-landing`.** Its Amendment 8 (written by WP-R1) records the
following.

- **§4's rejection of learned matting** is superseded by the owner's decision of 2026-12-09. Its three reasons are
  answered here:
  - downloaded weights: hash-pinned, vendored code, owner rule O-5;
  - non-reproducibility: the ML output is fixed by hash and everything after it is bit-exact (D-1);
  - hallucination: P-4 to P-6 and the owner's sheet.
- **WP-M4** (one re-bake of the roster) becomes **per-identity re-bakes** as the owner's grey clips arrive: hand-in v2,
  then the tool, then `--plates`, then `rebake --changed-only`.
  - §8's policy is unchanged: a re-bake once per media generation, contact sheet first (S-4), and the 300 MB line
    (S-5) per commit.
  - Plate sets join that size count if committed (O-4).
- **WP-G1** (soap-film glass) is rebuilt on D-8's `FLAG_MEDIA_ALPHA`: the branch's premultiplied composite replaces
  this plan's minimal one for `Straight` atlases. S-6 is restated: WP-G1 lands when every shipped unit atlas is
  `Straight` (plates) or a listed class-wide `Opaque`. A mixed army under the old glass is tolerated during the
  transition, because D-8 keeps the opaque path identical.
- **WP-G2** (shadow) is unchanged and waits for WP-G1.
- **WP-P** (pillar) is unchanged in its dependencies: a raised unit with media framed for the raised bubble. Its media
  now comes through this pipeline.
- **WP-M2b's open items and Amendment 3's §13 residuals** are closed as "not pursued", because the keyer is retired.

**Swarm media plan `2026-12-03-swarm-media`.** Its Amendment 3 (WP-R1) records the following.

- §8 (budget), §9 steps 3–7 (paid Veo seeds, magenta, matte v2 bake) and WP1 to WP4's spend columns are **superseded**
  by Q0174 (b): the owner's pipeline generates the Swarm clips. No money is spent under this plan.
- WP0's data stays: the looks, action texts, framing and loops. The texts are recomposed on `g3` when WP-H moves
  `current`, and §5.2's house rules lose the magenta-specific ones.
- Rows are produced as: owner hands in (v2), the tool mattes, `--plates` bakes, the sheet goes to the owner, then the
  atlas is committed. §7's review criteria H-3 and H-4 (matte refusals) read as P-1 to P-8.
- WP-TM (tumor) and WP-S (playable Swarm, Q0182 (b)) keep their order. They wait for media, not for code.

**Plan 39 (truthful provenance)** is unaffected in principle and extended: `ExternalClip` and `Plates` are new truthful
records, never relabelings.

---

## 9. Cost: CPU, disk and repository

**CPU (the tool).**
- About 6.6 s per frame at 768² on 20 threads, so ≈ 10.5 min per 96-frame clip; two jobs give about 5–6 s per frame
  each. `--res 1024` for wide subjects doubles that.
- The roster is 103 catalog identities (52 units, 51 structures). At about 3 states per identity, that is about 300
  clips, or ≈ 53 CPU hours single-job and ≈ 27–30 h wall-clock with two jobs. The run is spread over hand-in batches,
  not done at once.
- The colour stage in Rust adds seconds per clip (measured in WP-A).
- On the shared server, two jobs must stay inside the memory headroom of the GPU-and-disk guide. WP-T measures the
  peak per job.
- Where the tool runs is O-11.

**Disk (scratch).** Per clip:
- the model-alpha cache (float16, 177 MB), kept for re-tuning the haze in seconds and deletable;
- the plate set (2–7 MiB);
- the previews (≈ 3 MB).

The tool no longer writes `rgba.npy` (354 MB), because the colour is the baker's. Roster: ≈ 53 GB of caches (optional)
plus ≈ 1.5 GB of plates. `~/scratch` has 353 GB free. `matting_v3/variants` and `dbg` (part of its 9.7 GB) may be
deleted once WP0 has measured.

**Repository.**
- An atlas per identity is about 3–6 MB, as before. Matted atlases compress better, because two thirds of each frame
  is one constant value.
- Plates:
  - **(a) committed:** about 5 MiB per clip, ≈ 1.5 GB for a full roster generation, five times today's atlas total;
  - **(b) outside git (default):** a content-addressed store `~/scratch/media-plates/<plates_sha256>/`, backed up by
    the owner, with the hash in provenance; only the fixture is committed.

  Under (b), a re-bake from a fresh clone needs the store or a tool re-run, and the strict audit still verifies every
  committed byte against provenance. O-4 decides, and Git LFS stays out of scope (§13).

---

## 10. Stop rules

- **S-P1 Plate size.** If WP0's sizes exceed 10 MiB per clip at the median, stop and bring the codec table. Do not
  switch the format silently.
- **S-P2 Weights or lock mismatch.** A weight hash, lock hash or vendored-code hash that differs from the record stops
  the run. Never re-pin to whatever was downloaded.
- **S-P3 Canonical input degrades edges.** If WP-T's sheets show worse edges with the canonical 8-bit input than with
  the spline rgb48 input, stop and bring the sheets. The remedy, a 16-bit canonical export, is an amendment, not a
  tool-side decoder.
- **S-P4 Thresholds are measured, not tuned.** P-thresholds change only by amendment, citing measurements on a set of
  clips that includes those already accepted. If more than three clips of one batch fail the same P-check, stop and
  bring the figures.
- **S-P5 No fallback.** A clip whose plates fail is never baked opaque, keyed by matte v4, or given a hand-edited
  plate. It is re-matted with another alpha source (a new plate set) or regenerated (charter §1.2).
- **S-P6 Pilot never ships.** Any diff that adds a pilot slug, clip, plate or atlas under `assets/` (other than the
  test fixture under `crates/asset_baker/tests/fixtures/`) stops the package.
- **S-P7 Opaque look unchanged.** If G-1 shows any pixel change for an opaque atlas, WP-C stops.
- **S-P8 Simulation boundary.** Any diff under `crates/sim_*` stops the package. That includes `AnimState`
  (D-11).
- The landing plan's S-1 (decode drift), S-4 (contact sheet first) and S-5 (size) apply unchanged.

---

## 11. Risks

| # | Risk | Mitigation |
|---|---|---|
| K-1 | The Rust unmixing differs visibly from the pilot's Python colour (different decode, 8 vs 16 bits) | WP0 measures the decode difference; WP-1's sheet puts the tool's preview beside the baked frame; S-P3 |
| K-2 | P-5 and P-6 cannot separate good from bad mattes on effects-heavy clips | WP0 measures all 12; the thresholds are bounded shares, not zero; the owner's sheet stays mandatory (S-4) |
| K-3 | BiRefNet's soft alpha thins black ink outlines over bright ground | Already handled in the pilot (min-alpha haze, choke 0.5); WP-1's captures include a bright terrain |
| K-4 | Frame-edge clipping of generator smoke shows as hard lines in the bubble | Prompt rule in g3; smoke on damaged buildings is out of scope (§13); P-7 does not hide it, the sheet shows it |
| K-5 | Temporal shimmer of thin haze (sparks, wisps) | Visible in WP-1's recording; a temporal alpha source (MatAnyone 2) is the planned remedy, plugged in by data |
| K-6 | torch or transformers wheels disappear or change | The lock with hashes; vendored model code removes the transformers remote-code path; weights by revision and hash; plate sets already made stay valid forever |
| K-7 | A pilot capture is mistaken for shipped media | Scratch bundle only (D-10, S-P6); the evidence says "scratch" in every caption |
| K-8 | The glass composite for alpha looks wrong next to opaque bubbles in a mixed army | Opaque path unchanged (G-1); WP-G1 later replaces both looks at once (§8) |
| K-9 | Plates outside git are lost | Content-addressed store with the hash in provenance; the owner backs it up; plates can be regenerated from committed clips by the tool (a new matte, recorded as such); O-4 (a) removes the risk at a repository cost |

---

## 12. Decisions for the owner

Each item has the default this plan follows until the owner says otherwise.

| # | Decision | Options | Recommended default |
|---|---|---|---|
| **O-1** | How the pilot maps onto catalog rows | (a) scratch-only rows under the pilot's own slugs, gameplay copied from analogues, in a scratch bundle (D-10); (b) shown under existing slugs with a similar look | **(a).** (b) draws one creature's film for another identity, which plan 39 forbids |
| **O-2** | `damaged_idle` | (a) shown as separate scratch identities `<slug>_damaged` (D-11), mechanic deferred to its own plan; (b) build an hp-band damaged presentation now | **(a).** Also: do you want damaged loops at all, for units, buildings or neither, given the shader's cracks and brown-out? |
| **O-3** | Where the Python/Rust split goes | (a) the tool writes final **alpha plates**, Rust computes colour (§3 B); (b) the tool writes premultiplied RGBA (your suggested direction, §3 A) | **(a).** One decoder, CI-testable physics, plates ≈ 10× smaller than RGBA, deterministic re-bakes |
| **O-4** | Where plate sets live | (a) committed in git (≈ 5 MiB per clip, ≈ 1.5 GB per roster generation); (b) a content-addressed store outside git, hash in provenance, one real fixture committed | **(b)**, revisited if the store proves fragile |
| **O-5** | Your standing rule against running downloaded binaries | Allow for `tools/matting/` only: PyPI wheels (torch CPU, NumPy, OpenCV) and Hugging Face weights, all hash-pinned, model code vendored, run only on the bake machine, never in CI or the Rust build | **Allow as stated.** You ran this stack for the pilot; this asks you to confirm it as policy |
| **O-6** | A light Python CI job for the tool's model-free tests | (a) yes, about 1 min per push; (b) no, the verifier runs them | **(a)** |
| **O-7** | Matte v4 | (a) frozen now, removed by WP-X after Step 1's approval and the first production plates atlas; (b) kept as a second route | **(a)** |
| **O-8** | The magenta scratch clips (Liberator, Viking, Swarm ant) | (a) hold, regenerate on grey with their identities; (b) re-matte them free through the tool now | **(a).** Their identities' default clips are slate, so the look would jump at each stance change |
| **O-9** | The look in which you judge the pilot | (a) today's glass with the alpha path (D-8), the real client on `main`; (b) additionally a scratch capture through the branch's soap-film shader | **(a)**; (b) on request |
| **O-10** | Swarm media | Your Flow pipeline makes the Swarm clips; the Swarm plan's paid parts are superseded (§8) | **Confirm** (follows Q0174 (b)) |
| **O-11** | Where matting runs | (a) this 24-core machine (measured figures); (b) the shared server under the memory rules | **(a)** for throughput; (b) is possible with two jobs if WP-T's memory figure fits |
| **O-12** | Alpha sources in production | `birefnet_haze` first; MatAnyone 2 (S-Lab, non-commercial, acceptable because the game is non-commercial, recorded) and a Nano Banana–seeded source join by data after their experiments' evidence | **As stated.** The winner of the running experiment becomes the default source by one data change |

**State after Amendment 3 (owner, chat, 2026-12-09).**

| # | State |
|---|---|
| O-1 | Answered (a) (Amendment 1). Step 1 is **approved**: MatAnyone 2 with haze (C2) is the production default alpha source |
| O-2 | Answered (a) for the pilot (Amendment 1). Damaged loops are **wanted for units and buildings**; the mechanic gets its own later plan |
| O-3 | Answered (a) (Amendment 1) |
| O-4 | Answered **(c)** (owner, chat, 2026-12-14; Amendment 7): raw media (clips, keyframes, plate sets, matting logs) live in the media repo `close2/space-scuffle-media-pipeline`; main holds the baked atlases, whose provenance names the media repo commit and paths. This replaced (a), committed plates under `assets/plates/` (Amendment 3, A3.9), which had replaced Amendment 1's default (b) |
| O-5 | Answered: allowed, and the tool runs **contained in a `uv`-managed environment**; nothing is installed into the owner's user environment (A3.9) |
| O-6 | Answered **(a)** (owner, chat, 2026-12-09): the light Python CI job for the tool's model-free tests, added by WP-T1 |
| O-7 | Answered **(a)** (owner, chat, 2026-12-09): the magenta keyer (matte v4) is frozen now and removed by WP-X after the first production plates atlas |
| O-8 | Answered (a) in effect: the magenta scratch clips are **discarded** (deleted by WP-R1), not re-matted |
| O-9 | Answered (a) (Amendment 1), and **(b) is requested too**: WP-O9 (A3.8) |
| O-10 | Answered: **confirmed** (owner, chat, 2026-12-09); the Swarm clips come from the owner's Flow pipeline |
| O-11 | Answered **(a)** (owner, chat, 2026-12-09): matting runs on this notebook |
| O-12 | Answered as stated (Amendment 1); the winner is `matanyone2_haze` |
| O-13 to O-16 | New and open, with defaults in Amendment 3, A3.11 |

---

## 13. Out of scope and recorded decisions

- **Smoke on damaged buildings:** out of scope while the owner reviews prompts. This includes generator smoke, the
  Mantaflow plume, particles and the "no smoke, small embers only" prompt rule. g3's sentence keeps the generic
  "effects fade before the frame edge" only.
- **Regenerating the roster:** out of scope. This plan builds the pipeline and shows the pilot. Production clips
  arrive through hand-in v2 at the owner's pace.
- **Spending money:** none. No Veo or Omni API call is made, and the ledger total does not change.
- **A damaged presentation mechanic** (D-11, O-2): its own plan.
- **The pilot's factions** (`clockwork_artificers`, `nocturne_coven`): not added to the catalog. Rows exist only in the
  scratch bundle.
- **Haze in Rust** (§3 option C) and **Bayesian or closed-form refinement** are not pursued. Either returns as an
  amendment if the sheets show a need.
- **Git LFS or release-artifact atlases:** out of scope, as in the landing plan §13.
- **Mid-grey smoke** at the backdrop's luminance is unrecoverable by any single-backdrop method, and is recorded as a
  limit, not a defect.
- **Projectile media** (`pilot_v2/MISSILE_SPEC.md`) is not covered here. When it comes, it uses the same plates route.
- **The bug register:** no new bug. B-261 is re-pointed to WP-X by WP-R1.

---

## Amendment 1 (orchestrator, 2026-12-09): owner defaults, changed pilot inputs, and WP-A/WP-C deviations

**Owner decisions.** Owner, 2026-12-09: defaults accepted for O-1 (scratch-only rows under the pilot's own slugs),
O-2 (damaged clips as separate `<slug>_damaged` scratch rows, no mechanic), O-3 (the tool writes alpha only, Rust
computes colour), O-4 (plate sets outside git in a hash-keyed store, one committed fixture), O-9 (judged in today's
glass on `main`) and O-12 (alpha sources pluggable). The owner answers in chat; no file goes under `docs/questions/`.

**Changed inputs.**
- **Primary pilot: `~/scratch/video-qa/pilot_v4_alpha/`.** Ten Nano Banana 3 keyframes with real transparency
  (`keyframes_alpha/`), flattened on exact `#808080` (`keyframes_grey/`), and 12 Omni 1.2 Flash clips (`videos/`,
  1280×720, 24 fps, 96 frames, start frame = end frame). The prompts are in its `BRIEF.md` (keyframe and clip
  prompts, each with its fixed ending), the per-file log in `log.md`. The damaged clips contain real fire and
  grey/black smoke on purpose (owner: this round is a test), so §13's smoke exclusion does not apply to them.
- **Alpha source for v4: MatAnyone 2 hybrid "C2"** (`matanyone2_haze`): MatAnyone 2 subject alpha, two passes round
  the loop, plus the pilot's haze pass and decontamination (trial report
  `~/scratch/video-qa/matanyone2/REPORT.md`). Code `pq-yang/MatAnyone2` at `0079197a…`, weights
  `matanyone2.pth` sha256 `5e9821e4…af5914`. **Licence: S-Lab License 1.0, non-commercial use only**, acceptable
  because the game is non-commercial (owner, 2026-12-09); the licence is recorded in every plate set's
  `alpha_source.models[].licence`. If the game ever becomes commercial, this dependency and the assets baked with
  it must be revisited.
- **Comparison set: `pilot_v3_grey/`** with BiRefNet (`birefnet_haze`) plates from `matting_v3/out_grey/`. **The v3
  prompts are lost** (§5 step 1 cannot be done for v3); the v3 rows carry `prompt_sha256: None`.
- The import accepts plate sets from either source and records which (`alpha_source.id`); nothing hard-wires one.

**Deviations in WP-A (as built, to be confirmed in `## As built`).**
- *No divisor floor in the unmixing.* D-5's `max(α, 0.05)` floor biased the premultiplied colour `α·F` of every pixel
  below α = 0.05 (U-P1 failed on it). The exact division is kept; the clamp to [0, 1] bounds the result. The
  `min_unmix_alpha` parameter does not exist.
- *U-P1 bounds are quantisation bounds.* 2/255 straight and 1/255 premultiplied cannot hold for 8-bit input and
  8-bit alpha at small α. The test asserts the bounds the 8-bit inputs allow: premultiplied ≤ 0.0046·(1 + α),
  straight linear ≤ 0.0046/α + 0.0046 for α ≥ 26/255.
- *P-5's far distance has a floor.* `far = max(k_far · noise, far_min)`, with `far_min = 0.05` (OKLab) in data:
  codec ringing near a subject sits 0.005 to 0.03 from the backdrop while the band noise is 0.002, so 3 × noise
  flagged 4.5 % of a clean clip's transparent pixels.
- *Limits in ppm.* P-5 and P-6 limits are parts per million (`max_far_transparent_ppm`, `max_kept_backdrop_ppm`),
  coverage in per mille. Their values follow WP0 (Amendment 2).
- *A plated state refuses a scale lock* (`PlatesError::ScaleLock`): plates are matted on the clip's unmoved frames,
  and the lock would move them. `media_style.ron`'s default loop seam asks for `scale_lock: true`, so a plated state
  needs a `loops` override with `scale_lock: false` (the pilot's scratch rows and the tests have one). Whether
  production keeps this or WP-H adds a scale lock that moves colour and alpha together is for the owner at WP-H.
- *The backdrop band uses only α = 0 pixels*, and the silhouette dilation of P-6 is a square (separable) one.
- *Format 4 only when needed.* A record is written as format 4 only if a state is plated or has an `ExternalClip`
  origin; every other record stays format 3, so no existing provenance file changes. `PROVENANCE_FORMAT_VERSION`
  stays 3, the new constant is `PLATES_PROVENANCE_FORMAT_VERSION = 4`.
- *The committed fixture* is the v4 `aether_automaton_idle` clip (1.8 MB) and its MatAnyone 2 plate set
  `1895980a9adadc8a` (2.3 MB), not the v3 BiRefNet one; its record has `decoded_sha256: None` until WP-T regenerates
  it from the canonical decode. T-P9's committed hash is of a 128 px, 12 fps bake.
- *T-P5 checks P-8 through the audit's verification* (`verify_provenance`, filtered to `PlatesNotAccepted`): a
  scratch `ExternalClip` with no ledger line stays unverified for its origin until hand-in v2 (WP-H).
- *T-P7 judges the wrap* (`wrap ≥ step − LOOP_STEP_MARGIN`), not the whole loop check: the fixture's own mid-cycle
  gesture fails the loop check's worst-step and zoom terms with or without plates.
- *The plated contact sheet* shows ground, black, checker, alpha, and the frame composited back on the fitted
  backdrop (which must look like the clip as shot). The tool's own preview is not in a plate set; WP-1 places it
  beside the baked frame in a scratch sheet.

**Deviations in WP-C.**
- `AlphaMode::Blend` is straight-alpha blending in Bevy 0.15 (`BlendState::ALPHA_BLENDING`, no `PREMULTIPLY_ALPHA`
  def; verified in `bevy_pbr-0.15.3/src/render/mesh.rs`), so the alpha path computes premultiplied light and returns
  it divided by its opacity. Where the media is transparent, the glass's glare and signals keep a coverage of their
  own peak (× shell alpha), so they stay visible there; at full coverage the result equals the opaque path's.
- This machine (the owner's notebook) has no `with-gpu-lock` on `PATH` and `/run/lock` is not writable, so the GPU
  test harness runs on `lavapipe` with no lock; physical-GPU runs (Radeon 890M, `radv`) are made by hand outside the
  harness, the only GPU user on this machine. There is no RX 580 here.
- *G-2's reference ground has no shadow.* The test sphere carries `NotShadowCaster`: with its shadow, half of the
  transparent texels showed the shadowed ground (about 30 levels darker), which the sphere-less `empty` shot cannot
  contain. On `lavapipe`: 0 % of the transparent texels beyond 12 levels of the ground (opaque path 99.6 %), opaque
  texels 0.000 levels apart, 0 % dark edge pixels. The harness takes `/run/lock/gpu.lock` itself, so `radv` cannot
  run under it on this machine.
- *G-1 by capture.* `client --swarm --max-frames 90` on `lavapipe` (200 opaque media bubbles) gives byte-identical
  screenshots with `main`'s `bubble_dome.wgsl` and the new one (sha256 `16f68927…`). `--lab` and `--battle` are not
  reproducible run to run even with one shader (they animate by the wall clock), so they cannot judge G-1.

## Amendment 2 (orchestrator, 2026-12-09): WP0 limits and WP-1 as run

The figures, paths and captures are in
[the evidence file](../evidence/2026-12-09-grey-pilot-matting.md). No verdict is recorded; Step 1 waits for the
owner's review.

**Limits (WP0, stop rule S-P4).** `plates.max_far_transparent_ppm` is 2000 and `plates.max_kept_backdrop_ppm` is
1000, replacing the provisional 20000 and 20000.
- *P-5.* The worst v4 (MatAnyone 2) figure is 607 ppm, so the limit leaves 3.3 times; every v3 (BiRefNet) set passes
  (worst 1028).
- *P-6.* The worst v4 figure is 6 ppm. The limit refuses v3's `dread_gargoyle` walk (17330) and attack (8041), whose
  mattes keep a blocky backdrop veil; the next v3 set (556) passes.
- The other limits keep their values; the measured worst cases are within them (P-3 2 of 6 steps, P-7 19..354 ‰).

**WP-1 as run.**
- *Bake.* v4: 12 of 12 states baked. v3: 10 of 12; its gargoyle walk and attack are refused with their P-6 figures
  and not worked around.
- *Scratch catalog fixes.* The structure rows lose `rally`, because only a structure that trains units may have one.
- *Framing.* The four unit rows are letterboxed through `framing.overrides`: their attack clips and the gargoyle span
  57 to 99 % of the 16:9 width. A plated letterbox pads with alpha 0, not bars.
- *Map.* The pilot map moves the second start to (36,4), because `MIN_START_SEPARATION_CELLS` is 16.
- *Second scenario.* A second scenario puts the damaged rows on the top starts, so they idle in reach of the default
  camera.
- *Captures* come from the release client in `--battle` mode on `radv` under Xvfb, with the camera driven by
  xdotool (`client_diagnostics`' capture profiles cover only the shipped battles):
  - default zoom: distance 22;
  - minimum zoom: distance 3;
  - flying gargoyles: about 11.6, because at 3 they leave the frame.
- *Not done.* The frame-time comparison was not measured.

## Amendment 3 (orchestrator, 2026-12-09): Step 1 approved; glass shadow, mist pillar, plated scale lock, looser P-5/P-6, GPU lock fallback

The owner reviewed Step 1 in chat on 2026-12-09. This amendment turns the review into decisions (A3.1) and work
packages (A3.2 to A3.9), and gives their order (A3.10). Each package is sized for one implementation agent and hands
back as §7 says: after `cargo gate quick` and its own tests, with `cargo gate package` run by a verifier.

### A3.1 Owner decisions (2026-12-09, chat, binding)

- **Step 1 approved (the O-1 gate).** MatAnyone 2 with the haze pass ("C2", `matanyone2_haze`) is good enough and
  becomes the **production default alpha source**. WP-T, WP-H and WP-R1 are released. WP-X waits as before (WP-H
  and the first production plates atlas on `main`).
- **Glass shadow.** Today each bubble casts the shadow of a solid sphere whatever its media shows, so the ground
  under a building's dome reads dark. Port the glass shadow of branch `feat/raised-bubble-mist-pillar-rebased`
  (`9bbf6775`: a faint darkening disc and a caustic ring, `NotShadowCaster` on the sphere) onto today's renderer.
  Keep the burrow and cloak fades working, and improve it where it does not fit: the shadow follows the media's alpha.
  This is Q0156's answer (c), closed 2026-11-30, which the landing plan's WP-G2 would have built after WP-G1. It now
  lands without waiting for WP-G1 (A3.3).
- **Mist pillar.** Port the raised-bubble mist pillar (`e40ef757` on the same branch, plan
  `2026-11-28-raised-bubble-mist-pillar`) so it can be judged in game and replaced later if it does not work out.
  This supersedes the landing plan's rule §7 (d) that WP-P lands only with a production user. The code lands on
  `main`, inert while no shipped archetype carries `raised_body`, and is judged in a scratch bundle (A3.4).
- **Seam repair on plated loops.** A plated looping state must not refuse the scale lock. The lock moves colour and
  alpha together (A3.5). The `loops.overrides` with `scale_lock: false` that the pilot needed then go away.
- **P-5 and P-6 must not be too strict.** These must still pass:
  - smoke rising high;
  - a projectile or effect touching the frame border;
  - large fire and smoke.

  They can look good. The checks refuse only backdrop residue and junk far from the subject (A3.6). The two v3
  gargoyle veils stay the negative examples that must be refused, and the 12 v4 clips are positives.
- **GPU lock fallback.** On a host where `/run/lock` is not writable (the owner's notebook, which has no shared
  GPU), `with-gpu-lock` falls back to a lock in `$XDG_RUNTIME_DIR`. The harness, the test
  `the_host_lock_tool_uses_the_harness_lock_file` and `docs/guides/gpu-and-disk.md` agree with that fallback (A3.7).
- **O-9 (b) is requested:** a scratch capture of the pilot through the soap-film shader of the branch, beside
  today's glass (A3.8).
- **O-2:** damaged loops are wanted for **units and buildings**. The mechanic gets its own later plan (§13 stays).
- **O-4 changed to (a):** plate sets are **committed in git** (A3.9).
- **O-5, restated:** the matting tool runs contained in a `uv`-managed environment. Nothing is installed into the
  owner's user environment (A3.9).
- **O-8:** the magenta scratch clips (Liberator and Viking mode clips of Q0196, the Swarm ant of Q0174) are
  **discarded**. They are not re-matted. WP-R1 deletes them (A3.9).

§12 lists every O item with its state after this amendment.

### A3.2 What exists, checked for this amendment

**Shadows on today's renderer** (this branch, `59f1addd`).
- `assets/shaders/bubble_shadow.wgsl` is the bubble material's prepass **vertex** shader
  (`BubbleDomeMaterial::prepass_vertex_shader`). The blended bubble skips the depth prepass, so in practice it runs
  only in the shadow maps. It binds only the shell (`@binding(4)`).
- **The shadow lane** is `shell.driven.z`, the share of the shadow taken away. As it rises, the caster shrinks
  toward the sphere's foot by `1 − fade` and sinks by `shape.x`.
  - `effects/stance.rs` drives the lane (`ShellSum.shadow`), written by `present_stances`, so burrow and cloak fade
    the shadow without popping.
  - `casts_own_shadow` adds `NoAutomaticBatching` only while the shell moves the caster. Bevy 0.15 bins shadow
    draws by pipeline and mesh, so a batch casts with one representative material.
- **Tests of the lane:**
  - `stance.rs::only_a_shell_that_moves_the_shadow_caster_casts_unbatched`;
  - `stance_gpu_tests.rs::concealment_and_stance_poses_read_as_the_plan_asks` (`SHADOW_LEFT_SHARE`, a neutral
    neighbour's shadow unchanged);
  - `battle_fog_tests.rs` (cloak, burrow and emerge frame counts);
  - `concealment_gpu_tests::an_undetected_burrowed_enemy_changes_no_pixel`.
- **The render entity pool** (`render_pool.rs`) parks bubbles with their materials and indicator children.
  `reuse_live_instance` and `rebind_live_instance` re-dress a parked entity through `IndicatorWriter::restyle`.

**The branch's glass shadow** (`9bbf6775`, 947 lines changed in 12 files).
- **Shader.** `glass_shadow.wgsl` takes one `vec4` (strength, decal scale 1.2, caustic gain 0.22). It draws a
  darkening of at most 0.35 over the disc and a ring at 0.6 R, output premultiplied, and discards at zero strength.
  It does not read the media.
- **Strength** is `1 − shell.driven.z`.
- **Placement.** `GlassShadowPose::of` puts the decal on the ground along the light, at `centre − L·(h/L_up)` with
  `L_up ≥ 0.15`. It hides the decal on domes and when fog hides the bubble.
- **Spawning and materials.** One child per bubble is spawned in `spawn_bubble`, with its own
  `GlassShadowMaterial` (premultiplied, `depth_bias` −6). `NotShadowCaster` is switched by shape on spawn and reuse.
- **Writes** compare before they write, so nothing allocates per frame.
- **Tests:**
  - the unit test `glass_shadow_pose_projects_along_light_onto_ground_and_hides_domes`;
  - `render_pool_tests::c5_…`;
  - the steady-state test `c6_…`;
  - G-5 `glass_shadow_matches_spec`: centre ratio in [0.63, 0.92), ring ratio > 1.03.
- **Divergence from `main`.**
  - `IndicatorWriter` now has only `assets` and `parts`, and `restyle` replaces the branch's sync method.
  - `GlassStyleGpu` and `soap_film_gpu_tests.rs` do not exist.
  - The branch's long `Without<…>` filters name pillar markers that do not exist.
  - `support/reuse_stage.rs` has no `Arrival::Dome`.

**The branch's mist pillar** (`e40ef757`, +3,903/−48 lines in 21 files).
- **New files:**
  - `mist_pillar.wgsl` (421 lines);
  - `raised/pillar.rs` (986);
  - `raised_body_gpu_tests.rs` (1,416);
  - `support/raised_fixture.rs` (155).
- **The volume.** A ray-marched fbm mist on two cylinder proxies, a column and a ground sheet: 24 and 16 jittered
  steps, clipped by the depth prepass. The ground comes from a 9×9 height grid. A foot hit runs a ripple up the
  column.
- **The material.** `MistPillarMaterial` has a 448-byte uniform. It uses front-face culling, no depth write and
  premultiplied blending.
- **The shell hook.** `ShellUniformGpu` gains a `body` row (64 → 80 bytes) for `lower_glass_hit_glow`.
- **Review findings** (`docs/reviews/2026-11-29-raised-bubble-mist-pillar-review.md`, `4b6e9c93`):
  - **F-6:** two children with their own materials for **every** bubble, structures too, which makes about 800
    hidden materials in a 400-unit battle.
  - **F-3:** no production user.
  - **About 35 shader constants** cannot be tuned without a recompile.
  - **On `radv`:** "reads mostly as a grey, shadow-like disc … hard to see at game zoom".
- **Divergence from `main`.**
  - `ShellUniform.driven.w` is now fog darkening, not the branch's `flat` share, and the shell has no `body` row.
  - `stance.rs` lost its clip and flat layers.
  - `bubble_shader.rs` gained `FLAG_MEDIA_ALPHA` and the fog buffer at binding 5.
  - `scene_controller.rs` gained the `rebind_live_instance` path.
  - `effects/struck.rs` and `effects/systems.rs` changed.
  - The fixture `crates/client/tests/data/raised_body_fixture.ron` has a different shape: `host_slug:
    "tripod_annihilator"` and an inline block.
- **Performance.** The branch plan's budget is ≤ 1.5 ms for 12 raised units at 1920×1080. It has never been
  measured.

**The plated bake** (`plates.rs::bake_plated_clip`).
- The order is: refuse a scale lock, measure, check, unmix the kept frames at the clip's own size
  (`decode_native`), scale premultiplied to the decode geometry, pad, then cross-fade
  (`keyed_crossfade`).
- The opaque path's lock (`decode_repaired_source`) runs on a twice-size decode:
  - `plan_scale_lock` measures luma zoom against frame 0;
  - `apply_scale_lock` resamples bilinear in **straight sRGB bytes**, repeating edge pixels;
  - `downsample_half` brings the frames back to size.

**P-5 and P-6** (`plates/checks.rs`) are whole-clip shares.
- **P-5** counts transparent pixels farther than `max(k_far·noise, far_min)` from the backdrop, **anywhere** in the
  frame.
- **P-6** counts kept pixels within the noise outside the silhouette (`α ≥ 128`) dilated by `haze_reach_px = 40`.
- Neither knows about the border, about effects or about where the residue lies. Smoke higher than 40 px above the
  silhouette, with a colour near the backdrop, is counted by P-6 like a veil. Effects the matte dropped at the border
  are counted by P-5 like a cut-away subject.

**The GPU lock.** `gpu_run.rs` names `/run/lock/gpu.lock`, `/run/lock/gpu.queue` and `/run/lock/gpu-lock.log` as
constants (`GPU_LOCK_PATH`, `GPU_QUEUE_DIR`, `LOCK_TOOL_LOG`).
- The test passes when `with-gpu-lock` is not on `PATH` (it prints and returns). Otherwise it asserts that the script
  contains `flock` and the literal `/run/lock/gpu.lock`.
- On the notebook the harness therefore cannot run `radv` under a fallback lock: it would take `/run/lock/gpu.lock`,
  which it cannot create.
- The hand-run copy `~/scratch/grey-pilot/bin/with-gpu-lock` hard-codes `/run/user/1000/gpu-lock/`.

### A3.3 WP-GS: the glass shadow that follows the media (D-14 ported, Q0156 (c))

**The design.** A bubble whose atlas is `Straight` stops casting a shadow-map shadow and draws one ground decal. The
decal holds three terms, darkening and light added in one premultiplied output:
1. **The glass disc.** The branch's faint darkening of the bubble's projected disc. It keeps the branch's shape
   (`smoothstep` over the disc, at most `glass_darkening`), but the value is data, not 0.35 in the shader.
2. **The caustic ring.** The branch's focusing ring (`caustic_gain`, ring radius and width as data). It is
   premultiplied light, added to the ground.
3. **The media's contact shadow (new).** This term is the media's coverage cast along the light.
   - The media is modelled as a vertical plane through the bubble's centre, facing the camera's yaw, which is the
     plane the bubble shows it on (**verify** against `lens_uv` in `bubble_dome.wgsl`; if the media is mapped
     otherwise, the plane follows that mapping).
   - For a ground point `p`, the light ray from `p` is intersected with that plane. The hit gives an atlas `uv` in the
     bubble's frame layout.
   - The atlas alpha of the current flipbook frame is sampled there, through the same layer and frame arithmetic as
     `flipbook_sample` and with a mip bias (`contact_softness`, data), so the edge is soft and needs no extra pass.
   - That alpha darkens the ground by up to `contact_darkening` (data), stronger than the glass disc.

   The unit, not the glass, casts the dark part of the shadow: Q0156 (c). Where the media is transparent, only the
   faint disc and the ring remain, so the ground under a dome stays light.

**Which bubbles get it.**
- **`Straight` atlases, spheres and domes alike.** The owner's complaint is about domes, so the branch's "hide on
  domes" is dropped. A dome is a hemisphere on the ground: its disc term is the footprint plus its light-side
  stretch, and its contact term uses the same plane construction.
- **`Opaque` atlases keep today's shadow-map shadow, unchanged.** The opaque path stays byte-identical (G-1, S-P7).
  Their media fills the disc, so a solid shadow matches what is drawn. Whether opaque bubbles also get the glass
  shadow is O-13 (default: no).
- **Raised bubbles** (A3.4) project from the lifted centre, as air units do, and their pillar casts no shadow.
- **Air units** keep the air shadow they have today, if their atlas is opaque. With a `Straight` atlas they get the
  decal at the ground under them, projected the same way.

**The shadow lane stays the source of truth.** The decal reads the same shell values as the shadow caster.
- **Strength** is `1 − driven.z`.
- **The burrow sink:** the decal's disc and contact terms shrink toward the foot by `1 − fade` and move with
  `shape.x`, as `bubble_shadow.wgsl` does for the caster. A burrowing matted unit's shadow then fades exactly as an
  opaque unit's does.
- **Fog:** the decal is hidden when `presence_of(fog).draws_bubble()` is false, as in the branch.

**Data, not constants.** `assets/catalog/bubble_optics.ron` gains a `glass_shadow` block:
- `glass_darkening`;
- `caustic_gain`, `ring_radius` and `ring_width`;
- `contact_darkening` and `contact_softness`;
- `decal_scale`;
- `min_light_up` (the branch's 0.15).

The starting values are the branch's (0.35, 0.22, 0.6 R, 0.15, 1.2). `contact_darkening` and `contact_softness` are
chosen from captures on sand and metal and stated in the evidence. Every value is parsed with a typed error and a
range check.

**Entities, materials and batching.**
- **One decal child per bubble**, spawned in `spawn_bubble` and re-dressed in `IndicatorWriter::restyle`. It is
  hidden, never despawned, for `Opaque` atlases, so every pooled child set stays the same shape across reuse.
- **`NotShadowCaster`** is switched in the same places (`spawn_bubble`, `reuse_live_instance`,
  `rebind_live_instance`, `spawn_swarm`) by the atlas's alpha mode, not by shape.
- **The material.** `GlassShadowMaterial` binds the bubble's atlas, its flipbook clock and a small uniform, which
  holds the strength, the burrow sink, the light-side plane and the `glass_shadow` block.
  - The uniform is per bubble, because strength and frame are per bubble.
  - The atlas handle and the clock buffer are the ones the bubble material already holds, so a reuse or a morph
    that swaps the bubble's texture swaps the decal's in the same `restyle`.
- **Writes compare before they write** (`set_if_neq`, `get_mut` only on a changed uniform). The steady state writes
  nothing.
- **The shadow pass gets lighter, not heavier.** `NotShadowCaster` spheres leave it, and `casts_own_shadow` stays
  for opaque bubbles.

**What is not done.**
- No discard or dither in the shadow pass by the media alpha. The light's `view` would project `lens_uv` from the
  light, each bubble's texture would force `NoAutomaticBatching` on every matted unit (one shadow draw per cascade
  per unit, which `stance.rs` avoids for 400 units), and a dithered silhouette is not soft.
- No change to `bubble_dome.wgsl`'s colour path. No soap-film glass (WP-G1).

**Tests.**

| Test | Where | What it checks |
|---|---|---|
| U-GS1 | `indicators.rs` `#[cfg(test)]` | The pose: the decal lies on the ground along L for spheres, domes and lifted bubbles; it is hidden for `Opaque` atlases and when fog hides the bubble; the uniform's size and alignment match the WGSL struct (naga reflection) |
| U-GS2 | `stance.rs` `#[cfg(test)]` | The decal's strength and sink follow `driven.z` and `shape.x` exactly as the caster's do, frame for frame, over a burrow, unburrow, cloak and decloak sequence |
| U-GS3 | `bubble_optics` loader tests | The `glass_shadow` block: each field outside its range is refused with its typed error; the shipped values parse |
| I-GS1 | `render_pool_tests.rs` | Reuse across `Straight` → `Opaque` → `Straight` and across sphere ↔ dome: decal visibility, `NotShadowCaster` and the decal's texture follow the atlas. Needs `Arrival::Dome` in `support/reuse_stage.rs` |
| S-GS1 | `sync_steady_state_tests.rs` | The new material is in `watched()`; a 300-frame steady window adds no asset or entity and writes no decal uniform after the first frame |
| S-GS2 | `sync_allocation_count_tests.rs` | The decal system allocates nothing in the steady battle window (Valgrind) |
| G-GS1 | `glass_shadow_gpu_tests.rs` (new, through `gpu_run.rs`) | On a sand ground, a `Straight` sphere over the plates fixture atlas: the ground at the disc centre, where the media is transparent, is darkened by at most `glass_darkening` plus 0.03; the ground under the media's projected silhouette is darker than that by at least half of `contact_darkening`; the ring is brighter than the bare ground; at zero strength no pixel changes |
| G-GS2 | same file | A `Straight` **dome**: the ground seen through the dome where the media is transparent is within 12 levels of the same ground without the dome (the owner's complaint, as a test) |
| G-GS3 | `stance_gpu_tests.rs` | Today's burrow assertions (`SHADOW_LEFT_SHARE`, the neutral neighbour) still hold for opaque units, and gain a `Straight` twin judged on the decal: at the burrowed pose the shadow left is within the same share |
| G-GS4 | `gpu_validation_tests.rs` | `glass_shadow.wgsl` composes and validates, single-sampled and multisampled |

The G-1 capture of D-8 (`--swarm`, 200 opaque bubbles, byte-identical on `lavapipe`) is repeated after WP-GS
(S-P7).

**Acceptance.**
- All the tests above are green, with the G tests on `lavapipe` and on `radv` under the lock.
- `crates/gate/suites.ron` selects `glass_shadow_gpu_tests` (tier `gpu`) for `glass_shadow.wgsl`, `indicators.rs`
  and `bubble_optics.ron`. `docs/guides/test-gates.md`'s `client` row names the subject "glass shadow from media
  alpha".
- In the 400-unit battle, frame time p50 is within +0.3 ms of the tree before WP-GS, under `with-gpu-lock`. The
  battle's atlases are opaque, so this measures the hidden decals' cost.
- On the grey-pilot bundle (all `Straight`) the cost is measured too and stated.
- **Scratch captures** go to `~/scratch/grey-pilot/captures/glass-shadow/`. They are the §4 views of the evidence on
  sand and metal at the default and minimum zoom, beside the earlier captures, for the owner's judgement.
- **Size:** about 650 production lines (WGSL 120, Rust 530) and 900 test lines. Files:
  - `assets/shaders/glass_shadow.wgsl` (new);
  - `assets/catalog/bubble_optics.ron`;
  - `crates/client/src/{indicators.rs, scene_controller.rs, bubble_optics.rs, lib.rs, effects/stance.rs}`;
  - the tests above;
  - `crates/gate/suites.ron` and `docs/guides/test-gates.md`.

**Stop rules.**
- **S-GS1.** If the decal cannot match the shadow lane's fade frame for frame (U-GS2), stop and bring the
  difference. Never fade the decal by its own timer.
- **S-GS2.** If p50 rises by more than 0.3 ms in the opaque 400-unit battle, stop and bring the profile. The hidden
  decals must cost close to nothing.

### A3.4 WP-P: the mist pillar, ported, inert in production, judged in a scratch bundle

**The port.** The branch's WP4 is rewritten onto today's renderer, following the review.
- **F-6, children only where needed.** Pillar children (column and sheet) are spawned only for archetypes present in
  `RaisedLooks`, when a bubble first takes a raised identity (spawn, reuse or rebind). A bubble that takes a
  non-raised identity hides them.
  - Pool reuse keeps the child set of a parked raised entity. A parked raised entity is preferred for a raised
    arrival, so a 400-unit battle with no raised archetype has **zero** pillar entities and materials.
  - The entity-count test below pins that.
- **F-6, shared materials.** One `MistPillarMaterial` per raised archetype and part holds what is per look. What
  varies per unit (centre, lean, height grid, ripple, tint) moves into a per-instance storage buffer indexed by a
  per-entity slot.
  - If that indexing does not fit Bevy 0.15's material binning, it falls back to one material per raised unit,
    which is bounded by the number of raised units, not of bubbles. The package records which one it built.
- **Constants become data.** The about 35 shaping constants of `mist_pillar.wgsl` move into a `mist_pillar` block
  of `assets/catalog/bubble_optics.ron`, typed and range-checked. Per-archetype values stay in `raised_body`'s
  `PillarLook`. The shader receives them in the uniform, and each value cites its `proto.wgsl` line in a `//`
  comment of the RON file.
- **Readable at battle zoom.** The review saw "a grey, shadow-like disc". The column's density and the sheet's
  extent get a zoom-dependent term:
  - `battle_zoom_density_gain`, data, applied with the camera distance the bubble material already receives;
  - chosen from captures at distance 22, so the column reads as a column. Whether the bubble material already
    receives the camera distance is **verify**; if not, the uniform gains it.
- **The shell `body` row** (64 → 80 bytes) is added after today's rows. `driven.w` stays fog darkening.
  - `lower_glass_hit_glow` drops the branch's `(1 − flat)` factor, which has no source on `main`.
  - The stance writer writes its rows only, so it never overwrites `body`.
- **The glass shadow** (A3.3) of a raised bubble projects from the lifted centre. The pillar casts no shadow.
- **Hooks re-fitted.** The struck and beam hooks (`effects/struck.rs`, `effects/systems.rs`) are re-fitted to
  today's code, and the pillar state is reset in `rebind_live_instance` as in `reuse_live_instance`.

**The fixture.** `crates/client/tests/support/raised_fixture.rs` is rebuilt on today's
`raised_body_fixture.ron` shape (`host_slug` plus the inline block). The hosts are units with media; the branch used
`shock_golem`, `brood_mite` and `rhino_beetle`. The fixture authors the block on a temporary catalog copy, as
`runtime_assets_tests::stage_raised_catalog` does. No shipped archetype gains `raised_body`, and U-1's test of its
absence stays.

**Tests.** The branch's tests are taken and re-fitted, with their plan names:
- **Unit:** U-4 (lean), U-11 (height grid), U-12 (uniform and material layout, naga reflection);
- **Integration:** I-2 (shader variants, 80-byte shell, glow hook), I-3 (smog goldens unchanged), I-4
  (determinism unchanged), I-5 (pool reuse hides the pillar and resets its state, now also through
  `rebind_live_instance`);
- **Steady state:** S-1 (300 frames, no new asset or entity, a standing pillar writes nothing after frame 1), S-2
  (Valgrind, no allocation);
- **GPU:** G-1 to G-8 (`raised_body_end_to_end_g1_to_g8`).

New:

| Test | Where | What it checks |
|---|---|---|
| E-P1 | `render_pool_tests.rs` or `sync_steady_state_tests.rs` | A 400-unit battle with no raised archetype has zero pillar entities and zero `MistPillarMaterial` assets; with 12 raised units, exactly 24 pillar children and at most 2 materials per raised archetype (or 24 under the fallback) |
| U-PL1 | loader tests | The `mist_pillar` block: refusals per field; shipped values parse and equal the branch's constants |
| G-P9 | `raised_body_gpu_tests.rs` | At battle zoom (distance 22), the column's pixels differ from the ground behind it by at least the ΔE of a selection ring, over sand and metal |

**Judged in game (scratch).**
- `~/scratch/grey-pilot/bundle/` gains a scratch row `aether_automaton_raised`. It copies the pilot's
  `aether_automaton` row with the fixture's `raised_body` block, and the bundle gets a scenario `grey_pilot_raised`
  where four of them fight the gargoyles.
- The pilot's media is framed whole-body, not for a raised bubble (F-8). The captures say so in their captions. The
  owner judges the pillar, not the framing.
- Which host to raise is O-14.
- Captures at distances 22 and 3 and a 10 s recording go to `~/scratch/grey-pilot/captures/pillar/`.
- Nothing of this is committed (D-10, S-P6).

**Acceptance.**
- The tests above are green, with G on `lavapipe` and on `radv` under the lock.
- The 12-raised-unit budget is ≤ 1.5 ms at 1920×1080 on `radv`, **measured** with `with-gpu-lock` and stated.
- `crates/gate/suites.ron` gets `client/raised_body_gpu_tests` (tier `gpu`) for `mist_pillar.wgsl`, `raised/**` and
  `bubble_optics.ron`'s rule. `test-gates.md`'s `client` row names the subject "raised bubble and mist pillar".
- The plan `2026-11-28-raised-bubble-mist-pillar` gets its `## As built` for WP4 and its README row.
- **Size:** about 1,200 production lines (WGSL 430, Rust 770) and 1,700 test lines. Files:
  - `assets/shaders/{mist_pillar.wgsl (new), bubble_dome.wgsl, bubble_shadow.wgsl}`;
  - `assets/catalog/bubble_optics.ron`;
  - `crates/client/src/{raised/pillar.rs (new), raised/{mod,ground}.rs, bubble_shader.rs, effects/{stance,struck,systems}.rs, indicators.rs, scene_controller.rs, lib.rs}`;
  - the tests;
  - `crates/gate/suites.ron`.

**Stop rules.**
- **S-PP1.** If the budget is over 1.5 ms, stop and bring the profile. Do not cut the march steps silently; a step
  count is data, changed by amendment.
- **S-PP2.** Any diff that adds `raised_body` to a shipped archetype stops the package.

### A3.5 WP-L: a scale lock that moves colour and alpha together

**The order in `bake_plated_clip` becomes:**
1. Measure and check the plates on the clip's unmoved frames (P-1 to P-8), as today. The plates are matted on those
   frames, and the P-checks stay on them.
2. Unmix the kept frames at the clip's own size, as today. P-4 is checked there.
3. **The lock (new).** When the seam asks for `scale_lock`:
   - `plan_scale_lock` runs on the **decoded** kept frames at the clip's own size, the same luma zoom measure as the
     opaque path. The flat grey backdrop gives it nothing to track, so the subject drives it.
   - The plan is applied to the unmixed frames **premultiplied in linear light**. One resampling moves colour and
     alpha by the same map, so they stay registered.
   - It uses the same bilinear map as `apply_scale_lock` (`c + (M_k/M_t)(q − c − D_t) + D_k`).
   - A sample beyond the frame repeats the edge pixel, as for opaque frames. A subject or effect touching the border
     extends at the edge, as in an opaque lock.
4. Scale premultiplied to the decode geometry, pad and cross-fade, as today.

**The code.**
- `PlatesError::ScaleLock` is removed.
- `loop_metrics.rs` gains `apply_scale_lock_premultiplied` beside `apply_scale_lock`. It shares the per-frame column
  table, and its `// PERFORMANCE RATIONALE:` block is extended.
- The supersampled decode is not needed. The plated path already resamples from the clip's full 1280×720 frames,
  which are larger than any decode geometry, so the lock loses no detail.
- `SeamRecord.scale_permille` records the enlargement, as for opaque states.
- `rebake.rs::seam_matches` needs no change: it already compares `scale_lock` with the recorded `scale_permille`.
- The pilot bundle's `loops.overrides` with `scale_lock: false` are dropped in scratch. The plated rows then use
  `media_style.ron`'s default seam.

**Tests.**

| Test | Where | What it checks |
|---|---|---|
| U-L1 | `loop_metrics.rs` `#[cfg(test)]` | A synthetic push-in (a disc of colour F and alpha ramp over transparent, magnified 4 % over 16 frames): after the premultiplied lock, the alpha centroid and the colour centroid coincide within 0.25 px in every frame, and the disc's radius is constant within 0.5 px |
| U-L2 | same | Premultiplied resampling: an edge between an opaque red subject and α = 0 shows no pixel whose straight colour is darker than the subject (no dark fringe), unlike the straight-byte resample |
| U-L3 | same | A plan that applies nothing leaves the frames byte-identical |
| T-L1 | `plates_tests.rs` | The fixture bakes with `scale_lock: true`: no refusal; provenance records `scale_permille`; P-figures equal those of the `scale_lock: false` bake (the checks run before the lock) |
| T-L2 | same | A synthetic zooming clip made from the fixture (an ffmpeg `zoompan` push-in of the fixture clip into a temporary directory, with the plate set warped by the same map in the test) bakes, and its wrap passes as T-P7 asks |
| T-L3 | `rebake` tests | `rebake --changed-only` re-bakes a plated state whose seam changes from `scale_lock: false` to `true`, and leaves it untouched when nothing changed |

T-P9's committed hash is of a `scale_lock: false` bake and stays. If the fixture's measured zoom is under
`SCALE_LOCK_MIN_GROWTH`, T-L1 asserts `scale_permille = 0`, and T-L2 carries the zoom case.

**Acceptance and size.**
- Tests green.
- The 12 v4 pilot states re-bake in scratch with the default seam, and the evidence gets their `scale_permille`.
- **Size:** about 200 production lines and 450 test lines. Files:
  - `crates/asset_baker/src/{plates.rs, loop_metrics.rs, error.rs}`;
  - `tests/plates_tests.rs` and the rebake tests.

**As built (WP-L, 2026-12-11, implementation agent).** WP-L is built on `t3/grey-backdrop-matting-plan` in
`089b3a3d`, on top of WP-Q. The scratch figures are in the evidence file, §8.

**What was built, as specified.**
- `bake_plated_clip` runs the P-checks on the unmoved frames, unmixes the kept frames (P-4), and then, when the seam
  asks for `scale_lock`, plans the lock on the decoded kept frames at 1280×720 and applies it to the unmixed ones.
  Scaling, padding and the cross-fade follow as before.
- `apply_scale_lock_premultiplied` sits beside `apply_scale_lock` in `loop_metrics.rs`. Both build each frame's map
  through one `BilinearMap` (the per-frame column table and the row map, with the same expressions as before, so opaque
  bakes keep their bytes). It converts each source pixel once to premultiplied linear `f32` and returns straight sRGB
  bytes. Its `// PERFORMANCE RATIONALE:` block is the extended one of `resample`.
- `PlatesError::ScaleLock` is removed. `SeamRecord.scale_permille` records the enlargement.
- Tests: U-L1 to U-L3 in `loop_metrics.rs`, T-L1 to T-L3 in `plates_tests.rs` (T-L3 sits beside T-P8, the plated
  rebake test). T-P9's committed hash is unchanged.

**Deviations.**
- **`SeamRecord.scale_lock` (new, optional).** T-L3 asks `rebake --changed-only` to re-bake a plated state whose seam
  changes from `scale_lock: false` to `true`. `seam_matches` cannot see that from `scale_permille`: a lock that measures
  no zoom records 0, as no lock does, and the fixture's lock measures 0. So `SeamRecord` gains
  `scale_lock: Option<bool>` (serde default, skipped when absent). Plated bakes write it; opaque and keyed bakes do not,
  so their records keep their bytes. `seam_matches` compares it when present and keeps the old rule otherwise. The old
  rule's blind spot for opaque states (false to true with a real zoom is not re-baked) is unchanged and out of scope.
- **T-L2's zoom.** The plan proposed an ffmpeg `zoompan` push-in with the plates warped "by the same map". The test
  instead pushes in each decoded frame and its plate with one bilinear map in Rust (6 % over the 96 frames), then
  encodes the clip with lossless x264, as T-Q2 does. `zoompan`'s own filter cannot be matched exactly on the plates. The
  lock records 61 per mille, and the wrap passes.
- **Determinism.** A state whose lock applies adds `loop_metrics`' zoom fit and `ln`/`exp`, so its bytes are the same
  on one platform, as for opaque states. `plates.rs`'s invariant says so. A lock that applies nothing changes no byte
  (T-L1).

**The 12 v4 states with the default seam (evidence §8).**
- Every accepted looping state measures **0 per mille**: the aether automaton's idle and walk, its damaged idle, and the
  four structure idles. The attacks have no seam.
- **The gargoyle's idle and its damaged idle are refused by the lock** (`SeamRepairRefused`): their scale departs from
  a steady zoom by 9.46 % and 11.30 % (limit 0.5 %). Their motion (wings, hover) is not a camera zoom, like the opaque
  `repair_shuttle`'s hover bob. The refusal fails the whole gargoyle atlas, so the gargoyle's and the damaged
  gargoyle's WP-Q atlases (no lock) stay in the scratch bundles. The gargoyle's walk, baked alone, measures 0 per mille.
- **Decision (orchestrator, 2026-12-11, scoping).** The two gargoyle idles get a `scale_lock: false` seam override in
  the scratch bundles, as the opaque hovering units have: a hover or a wing beat is not a camera zoom. With it, all 12
  v4 states bake (evidence §8).

**Decision: plated hovering states.** Plated clips of hovering or flying states whose bob reads as an uneven zoom get
`scale_lock: false` per state, in `loops.overrides`, as opaque hovering units do. WP-H's production hand-in sets it
from the lock's refusal: the refusal names the state, and the override is added to the data. A refusal is never
silently skipped (§A3.9, WP-H).

### A3.6 WP-Q: P-5 and P-6 refuse only residue and junk far from the subject

**What each check is for.**
- **P-5** guards against a matte that **cut away the subject**.
- **P-6** guards against a matte that **kept backdrop**: a veil, floor, vignette or shadow with no subject or
  effect behind it.

Neither is meant to judge effects or border contact. The owner's sheet judges those (S-4).

**P-5′, cut subject.** Count only transparent far pixels (as today: `α = 0`, distance > `max(k_far·noise,
far_min)`) that lie inside the **subject's neighbourhood**: the silhouette (`α ≥ silhouette_alpha`) dilated by
`cut_reach_px` (data, starting at 6 px).
- The share is taken over the pixels of that neighbourhood, not of the whole frame.
- The refused figure is the **worst frame's** share. A hole in a limb in one frame is caught, which a whole-clip
  average would dilute.
- Dropped effects are **recorded, not refused**: sparks, smoke rising beyond the neighbourhood, an effect clipped at
  the border. The whole-frame figure of today stays in provenance as `far_transparent_ppm`.

**P-6′, stray veil.** A kept pixel is **unexplained** when `α > 0` and its colour lies within the noise of the
backdrop. Such a pixel carries no colour evidence of anything. Real smoke and fire carry evidence in most of their
pixels; a model veil over pure backdrop carries none.
- **The excuse zone.** It is the silhouette together with every **evidenced** kept pixel (`α > 0`, distance >
  noise), dilated by `evidence_reach_px` (data, starting at 12 px). Unexplained pixels inside it are the faint parts
  of real smoke, fire or edges, and are never counted.
- **Components.** Unexplained pixels outside the zone are grouped into 8-connected components per frame. A union-find
  in scan order keeps it deterministic.
- **The figure.** A component's weight is its summed alpha (in pixel-equivalents). The refused figure is the
  **largest component weight in any frame**, in ppm of the frame's area.
- **Border contact excuses nothing and condemns nothing.** Components are not treated differently at the frame
  edge, and the backdrop band already ignores `α > 0`.
- Today's whole-clip `kept_backdrop_ppm` stays in provenance, recorded and not refused.

**Why this separates the examples.**
- A veil beside the gargoyle's wing is a block of low alpha over pure backdrop. It is one large component with no
  evidence near its far side.
- Smoke rising high is mostly evidenced: grey-black smoke over mid-grey differs from it, and fire does too. Its
  faint parts lie within `evidence_reach_px` of evidenced ones, so they are excused.
- A projectile at the border is evidenced.

Mid-grey smoke at the backdrop's own luminance stays unrecoverable (§13). If a matte keeps such smoke as a large
evidence-free block far from anything, P-6′ refuses it like a veil. The sheet then decides, by regeneration
(S-P5).

**Setting the limits (S-P4 applies).** The package measures before it writes any value:
- **The 24 pilot plate sets.** v4's 12 must pass. v3's gargoyle walk (frame 86) and attack must be refused. v3's
  other 10 are reported.
- **Synthetic positives** in unit tests, built from real backdrop statistics (the fixture's fitted backdrop and
  noise):
  - a plume of grey-black smoke from the subject to the top edge, its faint tail at `α` 0.02 to 0.1;
  - a projectile streak crossing the left border;
  - a fire covering 60 % of the frame;
  - sparks that the matte dropped, 200 px from the subject.
- **Synthetic negatives:**
  - a 120×80 block at `α` 0.1 over pure backdrop, 60 px from the silhouette;
  - a vignette ring at `α` 0.05;
  - a hole of 30×30 px inside the silhouette.

The limits `max_cut_subject_ppm` and `max_stray_veil_ppm` are placed between the worst positive and the best
negative. The evidence table states both margins. If no value separates them, stop (S-Q1).

**Records.**
- `PlatesChecks` gains `cut_subject_ppm` and `stray_veil_ppm`. The two old figures stay as recorded diagnostics.
- Only format-4 records change: those of the scratch bundles and the committed fixture, which is re-baked. No shipped
  record is format 4.
- `media_style.ron` replaces `max_far_transparent_ppm` and `max_kept_backdrop_ppm` with the two new limits and adds
  `cut_reach_px` and `evidence_reach_px`. Its comment cites the measurements.
- `PlatesError` gains `CutSubject` and `StrayVeil` with their figures, frame and the component's bounding box, and
  loses the two old variants.

**Tests.**

| Test | Where | What it checks |
|---|---|---|
| U-Q1 | `plates/checks.rs` | Each synthetic positive passes, and each negative is refused with its variant, frame and bounding box |
| U-Q2 | same | The component labelling is order-independent: the same frame flipped horizontally gives the same figures |
| U-Q3 | same | The excuse zone: an unexplained pixel 11 px from an evidenced one is excused, at 13 px it counts (with `evidence_reach_px = 12`) |
| T-Q1 | `plates_tests.rs` | The committed fixture passes with recorded figures; a fixture plate set with a pasted 120×80 veil at `α` 26 (in a temporary copy, re-hashed) is refused by P-6′ |
| T-Q2 | same | Border contact: the fixture's plate set with its alpha extended to the frame's left edge over a 40-px band of real subject colour copied from its interior (temporary copy) passes P-5′ and P-6′ |

The figures of the 24 sets go into the evidence file as a new table beside §2's.

**Acceptance and size.**
- Tests green.
- The 24 sets measured, with the v3 gargoyle walk and attack refused and all 12 v4 states passing.
- The scratch bundles re-baked.
- **Size:** about 350 production lines and 600 test lines. Files:
  - `crates/asset_baker/src/plates/{checks.rs, mod or plates.rs}`, `error.rs`;
  - `assets/catalog/media_style.ron`;
  - `tests/plates_tests.rs`;
  - `docs/evidence/2026-12-09-grey-pilot-matting.md`.

**Stop rule S-Q1.** If no pair of limits passes every positive and refuses both gargoyle veils, stop and bring the
figures. Do not keep a check that refuses real effects.

**g3's prompt sentence (WP-H)** keeps "effects fading before the frame edge" as a wish, not a rule. A clip whose
effect touches the border is accepted.

**As built (WP-Q, 2026-12-11, implementation agent).** WP-Q is built on `t3/grey-backdrop-matting-plan` in
`ed3419f3`, after the merge of `main` `9a80d910` (`cdc174e2`). The figures are in the evidence file, §7.

**Limits.** These were measured before they were set (S-P4).
- `max_cut_subject_ppm` is 1000. Passing sets reach at most 262 (v3; v4's worst is 133), so the margin is 3.8 ×. The
  30×30 hole measures 5936, which it refuses by 5.9 ×.
- `max_stray_veil_ppm` is 100. Passing sets reach at most 17 (v3; v4 and every synthetic positive measure 0), so the
  margin is 5.9 ×. The v3 gargoyle walk measures 246 and the attack 747, so the closer negative is refused by 2.5 ×.
- `cut_reach_px` is 6 and `evidence_reach_px` is 12, as specified.
- All 12 v4 states pass. The v3 gargoyle walk (frame 86) and attack (frame 49) are refused by P-6, and v3's other 10
  pass. S-Q1 did not trigger.

**Deviations from §A3.6.** All of them are recorded here and none moves a figure the section fixes:
- **Regions in the record.** `PlatesChecks` also records `cut_subject_region` and `stray_veil_region` (frame and
  bounding box, `FrameRegion`). The record therefore says where its worst figure lies, not only the refusal.
- **Region of a zero figure.** A frame whose heaviest stray component rounds to 0 ppm still names its region when no
  earlier frame had one. Earlier frames win ties.
- **A third decode.** The noise floor is measured in its own decode pass (`NoiseAccumulator`), so the per-frame
  checks know it: each measurement decodes the clip three times, not twice.
- **Algorithm version.** `PLATES_ALGORITHM_VERSION` is 2, so a plated atlas re-bakes and re-records its figures.
- **Holes are not filled.** The neighbourhood is the silhouette dilated by `cut_reach_px` and nothing more. A hole
  wider than twice that reach counts only its ring within 6 px of the silhouette: the 30×30 hole counts 576 of its 900
  pixels.
- **Tests.** U-P4's P-5 and P-6 cases are replaced by U-Q1. Two more tests pin the component labelling (joining
  through corners, two labels merged, ties to the first in scan order). The synthetic frames model the fixture's codec
  noise as −1, 0 or +1 step, which gives its noise floor of 3 milli.

**Scratch bundles.** All four were re-baked with fresh bakes. `rebake` cannot read the old format-4 records, which lack
the new fields, as expected. Their catalogs were refreshed to the branch's after the merge with `main`. On `main`,
`dread_gargoyle` and `flesh_forge` are now the Nocturne Coven's derived identities, so the derived rows carry the
pilot atlases in the scratch bundles. Evidence §7.3 has the details.

### A3.7 WP-K: the GPU lock's fallback directory

**One resolution for the harness, the test and the guide.** `gpu_run.rs` replaces the three `/run/lock` constants
with a resolved `GpuLockPaths { lock, queue, log }`:
1. If `/run/lock` is a writable directory, use `/run/lock/gpu.lock`, `/run/lock/gpu.queue` and
   `/run/lock/gpu-lock.log`, as today. The shared server keeps exactly its current lock.
2. Otherwise, if `$XDG_RUNTIME_DIR` is set to an existing directory, use `$XDG_RUNTIME_DIR/gpu-lock/` with the same
   three names. The directory is created with mode 0700, because it is per user and the notebook has one GPU user.
3. Otherwise there is no lock directory. A `radv` child fails loudly, naming both places, and never runs unlocked.
   `lavapipe` needs no lock, as today.

**Where the paths are read.** The lock, the fair queue, the log scan that detects a run wrapped in `with-gpu-lock`,
and every message read the resolved paths. `GpuLockPaths::resolve` is a pure function of `(is_writable(/run/lock),
XDG_RUNTIME_DIR)`, so tests can drive it.

**The test `the_host_lock_tool_uses_the_harness_lock_file`.**
- When `with-gpu-lock` is on `PATH`, the script must use `flock` and must name the lock file the harness resolves on
  this host.
- On the fallback, the script may name it as the expanded path or as `$XDG_RUNTIME_DIR/gpu-lock/gpu.lock` (or
  `${XDG_RUNTIME_DIR}/…`). Both spellings are listed as constants beside the resolver.
- When the tool is absent, the test still prints and passes, as today. The harness then runs `lavapipe` as on CI.
- A new unit test `the_lock_paths_follow_the_host` covers the three cases of the resolver.

**`docs/guides/gpu-and-disk.md`.** The lock bullet states:
- the fallback;
- that it is meant only for a single-user host without a shared GPU;
- that the shared server's `/run/lock` is writable and keeps the shared lock.

The command lines stay the same.

**The script itself is not in the repository.** It is deployed on the server by the host's own configuration, and on
the notebook the owner installs it (O-15). This package does not install it and does not touch the owner's `PATH`.

**Acceptance and size.**
- The unit tests are green.
- On the notebook, with a fallback-capable `with-gpu-lock` on `PATH`, `cargo test -p client --test
  media_alpha_gpu_tests` runs on `radv` under the fallback lock. Without one, it runs on `lavapipe`, as today.
- **Size:** about 120 production lines and 150 test lines. Files:
  - `crates/client/tests/support/gpu_run.rs`;
  - `crates/client/tests/gpu_validation_tests.rs`;
  - `docs/guides/gpu-and-disk.md`.

### A3.8 WP-O9: the pilot through the soap-film shader (scratch)

**The set-up.**
- A throwaway worktree is made from this branch, `scratch/soap-film-pilot`, and is never pushed or merged.
- `e0beb95f`'s soap-film shader and `GlassStyleGpu` are ported into it by hand onto `FLAG_MEDIA_ALPHA`: its
  premultiplied composite replaces D-8's for `Straight` atlases.
- The branch's glass shadow is left as `9bbf6775` built it, unless WP-GS has landed, in which case WP-GS's is used.

**The captures.**
- The client runs on the grey-pilot bundle with the §4 views of the evidence, at the default and minimum zoom, on
  `radv` under the lock.
- The output goes to `~/scratch/grey-pilot/captures/soap-film/`: each view beside its `captures/` twin from today's
  glass, as one side-by-side sheet per view.

**Acceptance.**
- The sheets exist.
- The evidence file gets a §7 "Soap-film comparison (scratch)" with the paths and with the port's divergences from
  `e0beb95f`.
- No commit outside the evidence, and the worktree and its target directory are removed afterwards.

**Size.** S (scratch code, not reviewed for `main`). The landing plan's WP-G1 remains the production route.

### A3.9 Changes to WP-T, WP-H, WP-R1 and the decisions

**WP-T is split in two (it grew with C2).**
- **WP-T1: the tool's frame.** Size M, about 700 Python lines and 450 test lines.
  - `tools/matting/` with `pyproject.toml` and `uv.lock` (hashes), `decode.py` (through `asset_baker decode-frames`),
    `backdrop.py`, `haze.py`, `plates.py`, the plugin registry, the previews, the pytest suite with a stub source and
    the `plates verify` round trip.
  - The README states licences, time and memory.
  - **The contained environment (O-5).** A wrapper `tools/matting/run` (shell) sets everything to live under one root,
    `MATTING_HOME` (default `~/scratch/matting-env/`):
    - `UV_PROJECT_ENVIRONMENT`, `UV_CACHE_DIR`, `UV_PYTHON_INSTALL_DIR` and `UV_PYTHON_PREFERENCE=only-managed`;
    - `HF_HOME` and `TORCH_HOME`;
    - `PIP_NO_INPUT`.

    It then runs `uv run --locked --no-config`.
  - **Nothing is installed elsewhere:** no `pip --user`, no `uv tool install`, no change to shell profiles or
    `PATH`. A test asserts the wrapper's variables point under `MATTING_HOME`.
  - `uv` itself is the system one (`/usr/bin/uv` 0.13.13 on the notebook). If it is missing, the tool fails loudly
    and asks.
- **WP-T2: the production source `matanyone2_haze`.** Size M, about 500 Python lines and 300 test lines.
  - The MatAnyone 2 model code vendored from `pq-yang/MatAnyone2` at `0079197a…`, with its S-Lab licence file. The
    weights `matanyone2.pth` are checked against `5e9821e4…af5914` before loading.
  - The two-pass loop of the trial (`~/scratch/video-qa/matanyone2/scripts/ma2_run.py`).
  - **The first-frame mask** is the keyframe's real alpha when the hand-in has one (`seed_mask_sha256`, Nano Banana 3
    keyframes). Otherwise it is BiRefNet's frame-0 alpha above 0.5, as in the trial. `birefnet_haze`'s model code is
    therefore vendored too, as the seeder, and stays selectable as a source.
  - The opt-in model test `test_model_e2e.py`. The fixture's plate set is regenerated through the canonical decode
    (S-P3).
  - **`accepted_tools`** lists the tool with `matanyone2_haze` as the source that WP-H's `current` route uses.

**As built (WP-T1, 2026-12-11, implementation agent).** WP-T1 is built on `t3/grey-backdrop-matting-plan` in
`073692ef` (the environment), `5fc8399f` (the frame), `0dd3ddef` (the CI job and the gate rule) and `02019ba3`
(C3 and C4). The figures are in the evidence file, §9.

**What was built, as specified.**
- `tools/matting/` holds `pyproject.toml` and `uv.lock`. The lock pins NumPy 2.5.4, SciPy 1.18.1,
  opencv-python-headless 5.1.0.95 and pytest 9.2.0, with SHA-256 hashes for every artifact.
- The `matting/` package:
  - `decode.py` reads the frames through `asset_baker decode-frames` and records `decoded_sha256`;
  - `backdrop.py`, `haze.py` and `plates.py` hold the frame logic;
  - `preview.py` writes the review sheets;
  - `sources/` holds the plugin registry;
  - `pipeline.py` runs the steps and `cli.py` is the command line.
- The frame logic is ported from the pilot's `pipeline_alpha.py`: the backdrop fit, the haze and its connectivity
  round the loop, the edge fade, the holes rule for coloured keys, the choke and the automatic choices by backdrop
  chroma.
- The contained environment: `tools/matting/run` sets every variable of the list above under `MATTING_HOME` and runs
  `uv run --locked --no-config`. `tests/test_environment.py` asserts the paths, and also that the test process itself
  runs from an interpreter and an environment under `MATTING_HOME`.
- The pytest suite, 45 tests without torch:
  - the stub source is a test double that replays the committed fixture's real alpha;
  - the round trip goes through the real `plates verify`, positive and refused.
- The README states the licences, the time and the memory.
- O-6: the CI job `matting-tool`.

**Deviations.**
- **The registry is empty.** The sources are WP-T2's. Until then, `matte` stops with "no alpha source", and the frame
  is exercised by the tests' injected source.
- **The tool verifies before it installs.** `matte` writes the set into `<work>/<clip-stem>/staging/` and runs
  `plates verify` (P-1 to P-7, judged). Only an accepted set is copied into the plates root. A refused set stays in
  staging until the next run of that clip, and the error carries the baker's figures (S-P5).
- **Previews go to the work directory** (`<work>/<clip-stem>/preview/`), not to an output `preview/` beside the plates.
  Under O-4 (a) the plates root is `assets/plates/`, and previews must not land there.
- **Preview colour.** The preview unmixes with the plain known-background equation, with no ring hue clamp. The clamp
  is a no-op on grey, and the baker's colour, clamp included, is the colour of record.
- **More variables than §A3.9 lists.** The wrapper also sets:
  - `UV_PYTHON_BIN_DIR`, `UV_TOOL_DIR` and `UV_TOOL_BIN_DIR`, so nothing can land in the user's bin or tool
    directories;
  - `XDG_CACHE_HOME` and `PYTHONPYCACHEPREFIX`, so no cache or byte code lands in `~/.cache` or the repository;
  - `UV_NO_CONFIG`, `PYTHONNOUSERSITE`, `PYTHONSAFEPATH` and `UV_PYTHON_DOWNLOADS=automatic`.

  It also unsets an active virtual environment. `MATTING_UV` names a `uv` other than `/usr/bin/uv`; CI uses it,
  because `setup-uv` installs elsewhere. The default stays the system `uv`, and a missing one stops the script with
  status 3.
- **The baker binary is named explicitly** (`--asset-baker` or `MATTING_ASSET_BAKER`), with no search for a build that
  might be stale. When the variable is unset, the tests build the binary with cargo.
- **`tree_sha256`** is the SHA-256 of `<relative path> <file sha256>` lines over `tools/matting/`, sorted. Hidden
  entries and byte code are excluded. `tools/matting/run hashes` prints it with `lock_sha256`, for WP-H's
  `accepted_tools`.
- **`host.libraries`.** The record names Python, NumPy, SciPy and OpenCV, plus whatever a source reports (torch in
  WP-T2). This is the baker's `HostRecord` as built, not D-2's `torch` field.
- **The charter checks read the tool.** C3 also covers `tools/matting/`, and C4 requires a module docstring in every
  Python file under `tools/` (`docs/guides/charter-checks.md`). `crates/gate/suites.ron` maps `tools/matting/**` to
  `asset_baker/plates_tests`, the Rust side of the record. `cargo gate` runs no Python.
- **The backdrop on 8-bit input.** The tool measures (130, 131, 130) on the fixture where the pilot measured
  (130, 130, 130) from rgb48. The baker fits (130, 130, 130), so P-3 is 1 step against a limit of 6.

**For WP-T2 (verify).** `uv run --no-config` skips the configuration of `[tool.uv]`. If the CPU torch index is declared
there, check whether the lock and `--no-config` still resolve torch from it, or declare the index where `--no-config`
reads it. The CI job must keep installing no model group.

**As built (WP-T2, 2026-12-11, implementation agent).** WP-T2 is built on `t3/grey-backdrop-matting-plan` in
`237a029a` (the model group), `eb443bce` (C4 and vendored trees), `ef1a4394` (the vendored code and the pins),
`0fd1e085` (the sources), `d03616aa` (the opt-in model test), `871462b6` (the README), `cbc5da86` (the fixture) and
`a4c910af` (`accepted_tools`). The figures are in the evidence file, §10.

**What was built, as specified.**
- **Vendored code.** `tools/matting/matting/vendor/matanyone2/` holds `pq-yang/MatAnyone2` at `0079197a…`: the
  inference closure of the package, its configuration and the S-Lab licence. `vendor/birefnet/` holds
  `ZhengPeng7/BiRefNet-matting` at `eccde0a8…`: `birefnet.py` and `BiRefNet_config.py`, with the MIT licence. Both are
  verbatim, and each has a `SOURCE.txt`.
- **Pins.** `matting/models.py` pins each tree's hash and each weights file's size and SHA-256. It checks them before
  any import or load (S-P2). The weights live in `MATTING_HOME/weights/`, never in git, and `weights --fetch` or
  `--import` puts them there.
- **`matanyone2_haze`.** The trial's C2 loop (`ma2_run.py`), ported unchanged: the mask closed by a 10 px ellipse, 10
  warm-up steps, two passes keeping the last, fp32 at full size.
  - The first-frame mask is the keyframe's alpha when `--seed-mask` names one. That is the RGBA keyframe itself,
    resized to the clip by area averaging, and its hash is `seed_mask_sha256`.
  - Otherwise it is BiRefNet's frame-0 alpha above 0.5.
- **`birefnet_haze`.** The pilot's BiRefNet steps. It is selectable on its own, and it is the seeder.
- **The opt-in test.** `tests/test_model_e2e.py` (`MATTING_MODEL_TESTS=1`) runs both sources through `matte` and
  `plates verify` on an 8-frame lossless cut of the fixture, and checks the BiRefNet seed. It is green on this
  notebook.
- **The fixture** is regenerated through the canonical decode: plate set `5bc0d22a67e542fd`, with `decoded_sha256`.
  T-P9's hash is re-recorded.
- **`accepted_tools`** lists the tool at its committed tree with `matanyone2_haze`.
- **The smoke test.** The g3 clip `welder_drone_idle` was matted from its keyframe into a scratch plates root, and
  `plates verify` (strict too) accepts it. The run took 338 s with a peak of 3.04 GiB.

**Deviations.**
- **BiRefNet's code depends on `transformers`.** The vendored `birefnet.py` subclasses `transformers`' `PreTrainedModel`
  and imports `timm`, `kornia` and `einops`. So the model group carries them, at the pilot's versions. The model is
  built directly (`BiRefNet(config=BiRefNetConfig(bb_pretrained=False))`) and loaded from the safetensors file with a
  strict state dict. `from_pretrained` and `trust_remote_code` are never used.
- **The licence file of BiRefNet** comes from the code's home repository (`ZhengPeng7/BiRefNet`, MIT), because the
  Hugging Face repository holds none. Its model card declares MIT.
- **C4 skips vendored trees.** Third-party Python under `tools/**/vendor/<name>/` with a `SOURCE.txt` keeps its upstream
  form, without our module docstrings (`docs/guides/charter-checks.md`). C3 still reads it.
- **The model group and the wrapper.** torch is the non-default dependency group `model`. `tools/matting/run` adds it
  only for `matte`, `--sync-model` and `MATTING_MODEL_TESTS=1`.
  - The WP-T1 note is answered: `--no-config` reads the project's own `[tool.uv]` index and sources, and the lock
    records the CPU index for torch and torchvision (asserted).
  - CI's job runs `pytest -m "not model"`: the model test fails under `CI=true` when collected without its opt-in.
- **Two `accepted_tools` model lists.** P-8 matches a source's models exactly, so `matanyone2_haze` is listed twice:
  keyframe-seeded (MatAnyone 2 alone) and BiRefNet-seeded (MatAnyone 2 and BiRefNet).
- **The fixture's seed is committed as a mask**, `aether_automaton_idle_seed.png` (7.6 KB, 1280×720). The keyframe
  itself is 8.6 MB. The mask is byte-identical to what the tool derives from the keyframe.
- **The 8-frame model test cuts the clip losslessly** and asserts that the cut decodes to the fixture's frames, so
  `plates verify` (which needs the clip's own frame count) can judge an 8-frame set.
- **`rehashed_set` in `plates_tests.rs`** now records the new clip's canonical decode when a test makes one (T-Q2,
  T-L2), because the fixture's record now carries `decoded_sha256`.
- **The conftest finds the fixture's plate-set id on disk**, so the id is not part of the tool's own tree hash, which
  the fixture's record carries.

**S-P3 is triggered on 1 of 3 clips (evidence §10.2): brought to the owner.**
- The fixture and `flesh_forge_idle` are unchanged by the canonical input (mean |Δα| 0.0001).
- On `siege_workshop_idle`, a passing smoke puff makes MatAnyone 2 lose parts of the building's wall from frame 20. A
  hole of about 590 px stays to the end. P-5 and P-6 pass it.
- The trial's own script reproduces it on the canonical decode, and not on the spline rgb48 decode rounded to 8 bits.
  So the cause is the canonical conversion, not the port and not the bit depth, and the foreseen remedy (a 16-bit
  export) would not address it.
- The tool, the fixture and `accepted_tools` are committed as specified, because the fixture is clean and the decision
  belongs to the owner:
  - accept the canonical input, with such clips regenerated or re-matted (S-P5);
  - or amend the canonical conversion's chroma upsampling;
  - or add a P-check for a hole that persists in a solid core.

  Until then, WP-H's production hand-ins should judge the sheets of smoke-crossing clips by eye.

**WP-H with committed plates (O-4 (a)).**
- **Where they live.** Plate sets are committed under `assets/plates/<clip-stem>/<plate-set-id>/`, beside the clips
  in `assets/videos/` they were matted from. They are bake inputs, as the clips are.
  - The client never reads them. Whether a release bundle copies them is **verify** in the packaging. If it does,
    WP-H excludes them.
  - Charter §1.2's rule on procedural assets is not touched: plates are real tool output.
- **The re-bake test.** The strict audit verifies every plate set against provenance. A `rebake` byte-identity test
  over every plates atlas joins the `package` tier, as D-13 foresaw.
- **Size per commit.** It is about 5 MiB per clip, about 1.5 GB per roster generation. Hand-ins are committed per
  identity batch so that each commit stays under the landing plan's 300 MB line (S-5).
- **Replacing a plate set.** A re-matte replaces it in the same commit as its re-bake, and history keeps the old
  one.
- **The scratch store** `~/scratch/media-plates/` stays the working area of scratch bakes only.
- **Hovering states and the scale lock (§A3.5, as built).** A plated state whose bake the scale lock refuses
  (`SeamRepairRefused`, which names the state) because its hover or wing beat reads as an uneven zoom gets
  `scale_lock: false` in `loops.overrides` for that state, as opaque hovering units do. The override is added to the
  data with the hand-in; a refusal is never silently skipped.

**WP-R1 additions.**
- **The landing plan's Amendment 8** also records:
  - WP-G2 is delivered by this plan's WP-GS ahead of WP-G1, for `Straight` atlases only;
  - WP-P is delivered by this plan's WP-P without a production user (owner, 2026-12-09), while §7 (d)'s production
    rule still governs when a shipped archetype is raised;
  - WP-G1 builds on WP-GS's decal.
- **The raised-bubble plan** gets an amendment pointing at A3.4.
- **O-8: the magenta scratch clips are deleted.** The package first lists every path and size in the evidence file:
  - `~/scratch/liberator-media/` (Q0196);
  - the Swarm ant clips of Q0174, whose path the package finds and states;
  - the magenta comparison of the pilot.

  It then deletes them. Q0174 and Q0196 are closed questions and are not edited. D-12's last bullet now reads
  "discarded (owner, 2026-12-09)".

**§13 changes.**
- **A damaged presentation mechanic:** wanted for units and buildings (O-2). It gets its own plan, which states that
  StarCraft II shows burning only on structures, so a units' damaged loop is a presentation addition, not a mechanic
  deviation.
- **Smoke on damaged buildings** is no longer out of scope for clips: P-5′ and P-6′ accept it. Generator smoke cut
  at the frame edge (K-4) is judged on the sheet.

### A3.10 Order and parallelism

1. **WP-K first.** It is small, and it lets this notebook run the G tests on `radv` for the packages after it.
2. **Then two lanes, one building agent each** (charter §4.3):
   - **Baker lane:** WP-Q, then WP-L. Both touch `plates.rs`, `media_style.ron` and `plates_tests.rs`, so they never
     run at once. Then WP-T1, WP-T2, WP-H, the production hand-ins and WP-X, as in §7.
   - **Client lane:** WP-GS, then WP-P. Both touch `indicators.rs`, `scene_controller.rs`, `lib.rs` and the pool and
     sync tests.
3. **WP-O9** is scratch only. It runs when the GPU is free, after WP-GS if the owner wants the new shadow in it.
4. **WP-R1** may run at any time after this amendment. The O-8 deletion is in it.

**Owner gates.** Before each package's merge, the owner sees:
- WP-GS's captures;
- WP-P's captures and recording;
- WP-Q's figures table;
- WP-O9's sheets.

### A3.11 Decisions still open

O-6, O-7, O-10 and O-11 were answered by the owner in chat on 2026-12-09 as their defaults; §12's state table
records them. The decisions below remain open.

| # | Decision | Default followed meanwhile |
|---|---|---|
| **O-13** (new) | Glass shadow for **opaque** atlases too | **No.** Only `Straight` atlases get it; opaque bubbles keep today's shadow (their media fills the disc) |
| **O-14** (new) | Which unit to raise in the scratch bundle for judging the pillar | A raised copy of the pilot's `aether_automaton` (whole-body framing, captioned as such) |
| **O-15** (new) | The fallback-capable `with-gpu-lock` on the notebook | You install it (for example the scratch copy, changed to resolve `/run/lock` first, then `$XDG_RUNTIME_DIR/gpu-lock/`); the repository does not carry the script |
| **O-16** (new) | Real clips with smoke reaching the border or a projectile crossing it, as P-5′/P-6′ positives | Synthetic positives plus the 12 v4 clips; any real clip you hand in is added to WP-Q's measurement |

## Amendment 4 (orchestrator, 2026-12-10): the glass shadow is the bubble's own, for every bubble

The owner answered in chat on 2026-12-10. These decisions are binding and change WP-GS (A3.3); A3.4 and A3.6 keep
their design and only their open decisions close.

### A4.1 Owner decisions (2026-12-10, chat, binding)

- **No shadow from the media's alpha.** The owner: "Just make a shadow of the bubble itself (as if there was nothing
  inside)." A3.3's third term, the media's contact shadow (the plane construction, the atlas sample,
  `contact_darkening` and `contact_softness`), is dropped. The shadow is the glass sphere's own: the faint darkening
  disc and the caustic focusing ring of `9bbf6775` (`glass_shadow.wgsl`, `indicators.rs` on
  `feat/raised-bubble-mist-pillar-rebased`).
- **O-13 answered: every bubble gets the glass shadow,** units and structures, opaque media included. A3.3's split by
  the atlas's alpha mode is dropped.
- **O-14 answered as its default:** the mist pillar (WP-P) is judged on a raised copy of the pilot's
  `aether_automaton`.
- **O-16 answered as its default:** WP-Q is tested with the synthetic cases and the 12 v4 clips now; a real clip the
  owner hands in later joins WP-Q's measurement.

### A4.2 WP-GS as changed

**One shadow for every bubble.** No bubble casts a shadow-map shadow any more. `BubbleInstance` requires
`NotShadowCaster`, so every path that draws a bubble (the battle's spawn, reuse and re-bind, the swarm, the smog
showcase, the fog's snapshot images and the lab scenes) is covered by one rule, not by a switch per path. One decal
child per bubble is attached by one system to every new `BubbleInstance`, so the pool's child sets keep one shape.

**The decal is the exact shadow of a glass sphere.** For a ground point `p`, the light ray from `p` is tested
against the bubble's sphere (a dome is the same sphere, centred on the ground). The ray's closest distance to the
centre, as a share `q` of the radius, drives both terms:
1. **the glass disc:** `glass_darkening · (1 − smoothstep(0.1, 0.9, q))`;
2. **the caustic ring:** `caustic_gain · exp(−((q − ring_radius) / ring_width)²)`, premultiplied light added to the
   ground.

The shadow of a lifted sphere is therefore an ellipse stretched along the light, a dome's covers its footprint, and a
sunk sphere's shrinks to the cap above the ground, all from one test. The quad is turned to the light and sized to
the ellipse (`decal_scale` is its margin).

**The uniform changes only when the shadow's shape does.** It is written in units of the shadowing radius, relative
to the quad: the centre's height in radii, the light in the quad's frame, the strength and the profile. A ground unit
walking writes no uniform (its transform moves the quad); only a change of altitude, of the shell's shadow lane or
sink, of the light or of the optics writes it.

**The shadow lane stays the source of truth.** As `bubble_shadow.wgsl` did for the caster, the shadowing sphere
shrinks towards the foot by `1 − driven.z` and sinks by `shape.x`; the strength is also `1 − driven.z`. Fog needs no
rule of its own: a bubble the fog hides is hidden, and its decal with it.

**What goes away.** `bubble_shadow.wgsl`, `BubbleDomeMaterial::prepass_vertex_shader`, `casts_own_shadow` and the
`NoAutomaticBatching` switching in `stance.rs` and the snapshot pool existed only because a bubble cast through the
shadow maps; with no bubble in them they are removed. The tests that pinned the switching
(`the_batching_marker_follows_the_shell_on_every_frame`, `only_a_shell_that_moves_the_shadow_caster_casts_unbatched`)
become tests that the decal follows the lane on every frame.

**Data.** `bubble_optics.ron` gains `glass_shadow: (glass_darkening, caustic_gain, ring_radius, ring_width,
decal_scale, min_light_up)`, starting at the branch's values (0.35, 0.22, 0.6, 0.15, 1.2, 0.15), each parsed with a
typed error and a range check.

**Tests (replacing A3.3's table).**

| Test | Where | What it checks |
|---|---|---|
| U-GS1 | `glass_shadow.rs` `#[cfg(test)]` | The pose: the quad lies on the ground under the centre projected along L, turned to the light, for spheres, domes and lifted bubbles; uniform size and alignment; a ground unit's uniform does not depend on its position or its ground |
| U-GS2 | same | The shrink and sink follow `driven.z` and `shape.x` as the caster's did; a fully faded shadow is hidden |
| U-GS3 | `bubble_optics.rs` tests | Each `glass_shadow` field outside its range is refused; the shipped values parse |
| I-GS1 | `render_pool_tests.rs` | Every bubble, fresh or reused, has one decal child and `NotShadowCaster` |
| I-GS2 | `battle_fog_tests.rs` | Through a cloak and a burrow and emerge, on every frame, the decal's strength and shrink equal the shell's lane |
| S-GS1 | `sync_steady_state_tests.rs` | A steady window adds no asset or entity and writes no decal uniform |
| G-GS1 | `glass_shadow_gpu_tests.rs` | Over the ground: the disc's centre is darkened by at most `glass_darkening` plus 0.03, the ring is brighter than the bare ground, and at zero strength no pixel changes |
| G-GS2 | same | A dome: the ground under it reads as lit ground, within the disc's darkening |
| G-GS3 | `stance_gpu_tests.rs` | The burrow assertions hold on the decal |
| G-GS4 | `gpu_validation_tests.rs` | `glass_shadow.wgsl` composes and validates |

The acceptance, the frame-time limit (S-GS2) and the captures of A3.3 stand, except that the 400-unit battle now
measures the decals it draws, not hidden ones, and the opaque bubbles' G-1 capture is no longer byte-identical by
design. The captures for the owner go to `~/scratch/grey-pilot/shadow/`: before and after, at battle zoom and at the
closest zoom, with a building dome and a few units.

### A4.3 Decisions still open

O-13, O-14 and O-16 are answered above. O-15 stays at its default: the repository does not carry the script, and
the fallback-capable copy in `~/scratch/grey-pilot/bin/` is put on `PATH` only for a physical-GPU capture, never
under `cargo gate`.

### A4.4 package fix (2026-12-12)

`cargo gate package` on 7102ac54 failed two targets; both pass on `origin/main` 52ed5f2a (run alone, lavapipe), so
WP-GS broke them. Neither is fixed by changing the shadow, whose look the owner approved.

**`client_diagnostics` `actual_loaded_scene_validates_temporary_and_synchronized_proxy_lifecycles`.** Nothing
animates: the two ready frames differed only in the render IDs of the two glass shadow decals. The audit admits a
temporary render proxy, whose ID changes every frame, only through a typed material adapter (shell, standard); the
decal's `GlassShadowMaterial` had none, so its proxy was `Unsupported` and its ID was compared exactly. Fix: a third
adapter, `DrawAdapter::GlassShadow` with `MaterialSource::GlassShadow { id, uniform }` (the 48-byte uniform),
inventoried in `source.rs`, matched to its registered draw tuple in `association.rs`, and checked prepared in
`phase.rs`. A changed decal uniform or a wrong tuple still fails. The GPU test now also requires every transparent
draw in the scene to be admitted, and one decal per shell. New unit test:
`a_glass_shadow_decal_is_admitted_only_through_its_own_material_tuple`.

**`client` `weapon_looks_fire_in_a_staged_battle`, `none+weld_sparks (Below)`.** The decal is not what changed the
count: run and blank start from byte-identical baselines, and the blank's count barely moved (36 on main, 34 here).
What changed is the ground. Before WP-GS the struck bubble's opaque shadow-map shadow covered the zone beside it on
the attacker's side (mean luminance 109). The faint glass shadow leaves it nearly bare floor (156). A glow such as
the weld's moves fewer pixels by 32 levels over bright ground. Measured beside the struck bubble on lavapipe, run
against baseline / blank against baseline / run against blank frame for frame:

| Subject | main 52ed5f2a | branch |
|---|---|---|
| weld_sparks (Below) | 112 / 36 / 75 | 72 / 34 / 38 |
| gauss_tracer+bullet_hit (Below) | 122 / 13 / 106 | 70 / 12 / 58 |
| needle_volley+needle_hit (Across), the lowest elsewhere | 38 / 0 / 39 | 38 / 0 / 39 |

The old rule (run ≥ 2 × blank + 20) used the factor 2 to cancel the units' animations, which change those pixels
in both runs. The test's own invariant is that a run and its blank show the same battle frame for frame. Fix:
compare each run frame with the same blank frame (`seen_against` with a reference) and require at least
`IMPACT_MARGIN` (20) px. The animations then cancel exactly, and the factor had nothing else to do. 20 is what the
old rule already asked of an impact whose blank changed nothing. An impact drawn inside the struck bubble, or not
at all, still changes 0 px and fails. The new rule needs the frame-for-frame invariant, so the test now fails a
subject whose two baselines differ by `SEEN_LEVEL` anywhere. The blank-against-baseline counts are still printed,
and the cross-plane `UNDER_ALLOWANCE` check is unchanged.

## Amendment 5: S-P3 remedy (owner 2026-12-11, option A)

WP-T2 triggered stop rule S-P3 on `siege_workshop_idle` (evidence §10.2). With the canonical 8-bit input, MatAnyone 2
lost part of the wall behind a passing smoke puff and kept a hole of about 590 px open through the end of the clip.
P-5 and P-6 passed the set. The owner chose option A with both remedies on 2026-12-11 (chat, binding). This note
records what changed and how it is tested; the figures are in evidence §11.

### A5.1 Remedy 1: the models read the trial's decode, on the canonical grid

- **What changes.**
  - The alpha source's models read FFmpeg's `scale` filter output (BT.601 limited range in, full range out,
    `spline+accurate_rnd+full_chroma_int`, `rgb48le` at the clip's own size, read as `value / 65535`). This is the
    trial's command, byte for byte. It covers MatAnyone 2, BiRefNet and the seeding.
  - The new module is `tools/matting/matting/model_input.py`, and `SourceInput` gains a field, `model_frames`.
  - The backdrop fit, the haze, the colour and every P-check stay on the canonical `asset_baker decode-frames`
    output. D-3's one decoder of record is unchanged for everything the baker judges or colours.
- **Why.** The S-P3 diagnostic isolated the canonical conversion itself (BT.601 matrix, bilinear chroma), not the bit
  depth: the spline decode rounded to 8 bits keeps the wall (§10.2, run C). So a 16-bit canonical export, the plan's
  foreseen remedy, would not help.
- **One grid, checked.** Before any model runs, `check_grid` refuses the run unless:
  - the two decodes have the same frame count and size;
  - every frame's luma correlates at least 0.999 with the canonical frame of its index (measured 0.99984 or more);
  - at least 90 % of the frames correlate best with their own index (measured 100 %).

  A shifted, mirrored or truncated decode is refused (`test_model_input.py`, on the fixture).
- **Record.**
  - `plates.ron`'s `source` gains `model_input_decoder` and `model_input_sha256`, the SHA-256 of the raw `rgb48le`
    stream, beside `decoded_sha256`.
  - `params` gains the decode's parameters under `model_input.`.
  - The baker parses both fields as optional provenance (`plates/record.rs`; absent in older records).
- **Results.**
  - Re-matted, `siege_workshop_idle` has no hole: mean |Δα| to the pilot fell from 0.0036 to 0.00003, and P-9 finds
    no core hole.
  - The fixture and `flesh_forge_idle` stay within the earlier tolerance (0.00005 and 0.00003).
  - The fixture's plates changed, so it was regenerated (`400b43dc651d109b`) and T-P9 re-recorded.
  - `accepted_tools` names the new tree `66e0bbaa…89e5a` in place of `937b6e06…3130`, whose sets carry the S-P3
    defect.

### A5.2 Remedy 2: P-9, persistent core hole

- **Definition.** It sits with P-5 and P-6 in `crates/asset_baker/src/plates/checks/core_hole.rs`.
  - **Core:** frame 0's silhouette (α ≥ `silhouette_alpha`), eroded by `core_erode_px`. Frame 0 is the seeded frame,
    and the clips are locked-camera, in-place loops. A per-pixel minimum over a window of frames was measured and
    added nothing, and the seed mask itself is not in the plate set.
  - **Hole:** an 8-connected component of core pixels below the silhouette's alpha that is also *enclosed*: its
    component of the frame's non-silhouette pixels touches no frame edge. This condition is a deviation from the
    brief's "connected component of α below a threshold inside that core". Without it, the pixels a moving limb leaves
    count as holes, and the walks and attacks chain for up to 73 frames against the siege hole's 77, so no limit
    separates them (S-P4 measurement, evidence §11.3).
  - **Persistence:** a hole of at least `min_core_hole_px` continues the longest chain of the previous frame's
    qualifying holes it overlaps.
  - **Refusal:** a chain of at least `min_core_hole_frames` frames refuses the set.
- **Limits** (`media_style.ron`): `core_erode_px` 8, `min_core_hole_px` 200, `min_core_hole_frames` 24.
  - The 12 v4 sets and the smoke set chain at most 16 frames. The canonical siege set chains 47 frames (49 to 95) at
    574 to 634 px.
  - Margins: 1.5 times and 1.96 times in frames, 2.9 times in size.
- **Record and refusal.**
  - `PlatesChecks.core_hole` records the longest chain: its frames, smallest and largest hole, and bounding box.
  - `PlatesError::CoreHole` carries it with the limits, and `plates verify` prints it.
  - `PLATES_ALGORITHM_VERSION` is 3, so plated atlases re-bake and re-record their figures.
- **Tests.**
  - U-H1 to U-H7 (`core_hole.rs`) cover: a persistent 30×30 hole; a drifting hole and a split chain; a one-frame
    flicker; a thin gap between limbs; a limb that moves away; a hole below the size limit; and a merge that continues
    the longer chain.
  - U-H8 (`checks.rs`) sends 26 rendered frames through the accumulator and the verdict.
  - T-H1 (`plates_tests.rs`): the fixture passes with no core hole, and a 30×30 hole cut into its core through frames
    30 to 69 is refused with exactly those frames and that box.

### A5.3 Out of scope, recorded

- P-9 is not measured on the 12 BiRefNet pilot sets. `birefnet_haze` is a selectable source, not the production
  route.
- The full 442-clip run waits for the owner, as before.

## Amendment 6 (planning, 2026-12-12): P-9 excuses backdrop that a moving part reveals

Two clips of the g3 production run, `abomination_behemoth_idle` and `amber_ferry_cocoon_idle`, were refused by P-9
although their mattes are right. This amendment changes what P-9 counts as a hole: backdrop that a moving part
uncovers inside the frame-0 core no longer counts. The S-P3 siege hole stays refused. The figures were measured for
this amendment and are repeated here; the implementation re-measures them with the release baker (§A6.5).

### A6.1 The false positives

| Clip, plate set (tool tree `7102ac54`, `matanyone2_haze`, keyframe seed) | P-9 as refused | Other checks |
|---|---|---|
| `abomination_behemoth_idle`, `abecdeff00d471a9` | 33 frames (30 to 62), 228 to 887 px, x 783 to 841, y 415 to 461 | P-3 0 steps, noise 2 milli, P-5 7 ppm, P-6 0, P-7 248 to 252 ‰ |
| `amber_ferry_cocoon_idle`, `ed44bae4d99b6255` | 29 frames (37 to 65), 241 to 3,181 px, x 458 to 511, y 385 to 483 | P-3 0 steps, noise 0 milli, P-5 3 ppm, P-6 0, P-7 277 to 295 ‰ |

- **Why they are wrong.** Both holes are real grey backdrop, enclosed by the subject, in places a moving part covered
  in frame 0. Frame 0 defines the core, so these places lie in the eroded core, and A5.2 counts them as holes.
  - *Behemoth:* below the chin, the tip of the tusk touches the fist and closes a loop around a patch of backdrop.
    In frame 0 the tusk and fist covered that patch.
  - *Cocoon:* in frame 0 the lower wing covers the space between a hanging tendril and the egg pods. The wing beats
    up from frame 37, and the tendril and pods enclose the backdrop it uncovers. The same space chains 20 frames
    (5 to 24) on the previous beat.
  - Both mattes are correct in every frame, inspected on the source and the alpha.
- **What separates them from S-P3.** In the siege hole the subject stays where it was and only the matte loses it
  (a wall behind passing smoke). In these gaps the subject moved away and the source shows the backdrop. So the
  source pixels tell them apart, not the alpha. In a revealed gap the decoded colour has changed from frame 0's and
  now matches the backdrop. In a lost subject it stays close to frame 0's.

### A6.2 What was measured

**Inputs P-9 has at verify time.**
- `CheckAccumulator::add_frame` already receives each frame's canonical decode (`rgb`, 8-bit sRGB, the decode every
  P-check uses, D-3) and its smoothed backdrop fit.
- `measure_distances` already computes P-5's binned OKLab distance to the backdrop (`bins`) for every pixel below
  the silhouette.
- The clip's `far_bin` (`max(noise·k_far, far_min)`) is in `NoiseFloor`.
- Only frame 0's decode is new state.

**How.** `~/scratch/p9-fix/measure_p9.py` decodes each clip with `asset_baker decode-frames` (the decode P-9 sees),
replays P-9 in numpy and tests candidate rules. Its backdrop is flat (the record's `srgb8`), not the baker's fitted
surface. Its chains without a rule equal the release baker's on every set: the 12 v4 sets, the smoke set, the siege
set and both refusals. `far_bin` is 0.05 on every set measured. Their noise is 0 to 13 milli, so `noise·k_far` is at
most 0.039, below `far_min`.

**Sets.**
- The two refusals.
- The canonical siege set `016f730bb88f7f7c` (S-P3).
- The 12 MatAnyone 2 v4 sets of §11.3 and the smoke set `a4e80897fe031b13`.
- The g3 production sets accepted so far. `abomination_vault_idle`, `aerospace_hangar_dome_idle` and
  `alchemical_ossuary_idle` were replayed (no chain). `amber_ferry_dome_idle` (1 frame) and `amber_pollen_dome_idle`
  (none) finished later and have only the release baker's figures; the rule cannot lengthen them (monotone, §A6.3).
- "Accepted" below means the 16 replayed accepted sets: the 12 v4 sets, the smoke set and the three g3 sets.

**Features of the hole pixels**, per frame of the refused chain. All are OKLab distances. The per-frame figure is a
percentile over that frame's hole pixels, and the table gives its range over the chain's frames.
- `d0`: the source at frame t against the source at frame 0, same pixel;
- `dbt`: the source at frame t against the backdrop.

| Set | Chain | `d0` median | `d0` p90 | `dbt` median | `dbt` p10 |
|---|---|---|---|---|---|
| `abomination_behemoth_idle` (revealed) | 33 frames | 0.156 to 0.227 | 0.325 to 0.399 | 0.008 to 0.017 | 0.003 to 0.006 |
| `amber_ferry_cocoon_idle` (revealed) | 29 frames | 0.148 to 0.282 | 0.278 to 0.383 | 0.006 to 0.016 | 0 to 0.006 |
| canonical `siege_workshop_idle` (lost wall) | 47 frames | 0.009 to 0.020 | 0.026 to 0.044 | 0.073 to 0.087 | 0.043 to 0.050 |

Revealed against lost, the medians differ by at least 7.5 times in `d0` (0.148 against 0.020) and 4.4 times in
`dbt` (0.017 against 0.073), each in the expected direction.

**Candidate rules.** Each is a per-pixel test that removes *revealed* pixels from the holes before they are
labelled. The figures are the longest chain at the shipped limits: frames, then the smallest and largest hole in px.
"Worst accepted" is the longest chain among the 16 replayed accepted sets.

| Rule: a hole pixel is revealed when | Behemoth | Cocoon | Siege | Worst accepted |
|---|---|---|---|---|
| never (A5.2) | 33, refused | 29, refused | 47, refused | 16 (gargoyle attack) |
| (a) `d0` > 0.05 | none | none | 47 (553 to 623) | 6 (automaton walk) |
| (a′) `d0` > 0.015 | none | none | 47 (217 to 438) | 0 |
| (a″) `d0` > 0.01 | none | none | 8, passes | 0 |
| (b) `dbt` ≤ 0.05 | none | none | 47 (492 to 565) | 4 (gargoyle attack) |
| **(c) `dbt` ≤ 0.05 and `d0` > 0.05** | **none** | **none** | **47 (572 to 631)** | **7 (automaton walk)** |
| per hole: half its pixels `d0` > 0.06 | none | none | 47 (574 to 634) | 4 (gargoyle idle) |

- **(a) `d0` alone** separates at 0.05. On the siege side it rests on the residual size: at 0.015 the siege keeps
  only 217 px, 1.09 times the size limit, and at 0.01 it passes.
- **(b) the backdrop alone** separates on these sets, but the siege wall's median lies only 1.5 times above it
  (0.073 against 0.05). The module documents why a wall seen through haze comes close to the backdrop, and a
  noisier clip raises `far_bin` with its noise.
- **(c) both** separates with margins on both sides. Each condition alone already keeps the siege hole refused, so
  the rule stays safe if either is fooled.
- **Per-hole rules** separate as well: behemoth and cocoon none for every threshold from 0.02 to 0.10, siege 47
  frames for all. They were rejected because a lost-subject hole that merges with a larger revealed gap would be
  excused whole. The per-pixel rule still sees the lost part (U-H12).
- The rule also shortens two accepted chains that were revealed backdrop: the gargoyle's attack from 16 to 4 frames
  (its wing against its body) and the automaton's walk from 10 to 7.

### A6.3 The rule

**Revealed pixel.** A core pixel below the silhouette in frame t is *revealed* when both hold:
1. its decoded colour lies within `far_bin` of the frame's backdrop: `bins[i] ≤ far_bin`, P-5's own distance;
2. its decoded colour lies farther than `far_bin` from its decoded colour in frame 0: the binned OKLab distance
   `> far_bin`. It uses the same `bin()`, `oklab_distance` and `oklab_from_linear(srgb_to_linear(·))` as P-5.

**Hole**, changed from A5.2: an 8-connected component of the pixels that are inside the core, below the silhouette,
enclosed, **and not revealed**.
- The enclosure is computed on the silhouette as before. A revealed pixel is still a non-silhouette pixel, so it
  still links its neighbours to the frame edge, or does not.
- Persistence, chaining and refusal are unchanged.

**No new parameter.** Both conditions use `far_bin`, the clip's threshold for "distinguishable beyond codec noise".
Condition 2 asks that question of two decodes of one pixel, condition 1 of a decode and the backdrop.
- `media_style.ron` keeps `core_erode_px` 8, `min_core_hole_px` 200 and `min_core_hole_frames` 24, and gains no
  field. Its P-9 comment is rewritten with the figures of §A6.5.
- The coupling is recorded in that comment: a change of `far_min`, `k_far` or `noise_k` moves P-9 too, and whoever
  changes them re-runs P-9's evidence sets.

**Monotone.** Revealed pixels are only removed from holes, so every hole of the new rule lies inside a hole of the
old one.
- By induction over the frames, no chain can grow.
- So a set that A5.2 accepted is still accepted; only a refusal can turn into an acceptance.
- The tests below pin the cases where it must not.

**Margins**, at `far_bin` 0.05:
- **The revealed gaps are cleared**: no chain on either clip.
  - Condition 2's threshold could rise to 0.10, twice `far_bin`, and both would still pass (cocoon 1 frame,
    behemoth none). At 0.15 the cocoon is refused (26 frames).
  - Condition 1's threshold could fall to 0.015, a third of `far_bin`, and both would still pass (cocoon 20 frames,
    behemoth 9). At 0.01 the cocoon is refused (28 frames).
- **The siege hole stays refused**: 47 frames at 572 to 631 px, 2.86 times the size limit and 1.96 times the frame
  limit.
  - Condition 1 alone keeps 492 px (2.46 times); condition 2 alone keeps 553 px (2.8 times).
  - It stays refused, at 561 px or more, with condition 1's threshold raised to 0.10.
  - Its `d0` p90 stays below `far_bin` in every frame (at most 0.044).
- **Accepted sets**: the longest chain falls from 16 to 7 frames, so 24 frames now leaves 3.4 times the longest
  accepted chain (was 1.5).

### A6.4 Implementation

The code changes are in `crates/asset_baker/src/plates/checks/core_hole.rs` and `checks.rs`, plus the version in
`plates.rs`, the comment in `assets/catalog/media_style.ron`, the tests and the evidence. There is no tool change and
no record field. One package, one implementation agent.

- **`CoreFrame<'a>`** (new, `core_hole.rs`, `pub`, documented), the per-frame input of the tracker:
  - `index: u32`, the source frame (from 0);
  - `size: (u32, u32)`;
  - `silhouette: &'a [bool]` (alpha ≥ `silhouette_alpha`);
  - `rgb: &'a [u8]`, the canonical decode, 3 bytes per pixel in row order;
  - `backdrop_bins: &'a [u16]`, P-5's binned distance to the backdrop for every pixel below the silhouette
    (`NOT_MEASURED` in the silhouette);
  - `far_bin: usize`, the clip's far threshold.
- **`CoreHoleTracker::add_frame(&mut self, frame: &CoreFrame<'_>, spec: &PlatesSpec)`** replaces the current
  signature. On frame 0 it also keeps a copy of `rgb` as `reference: Vec<u8>` (2.8 MB at 1280×720; one copy per
  clip, not per frame).
- **`core_holes`** takes the frame and the reference, and a pixel is a hole pixel when it is in the core, enclosed,
  and not `revealed`. `revealed` is a private function evaluated only for pixels that are already core, enclosed and
  below the silhouette (at most a few thousand per frame on the measured sets, against 921,600 pixels), so the two
  OKLab conversions per such pixel cost nothing measurable and need no lookup table or `PERFORMANCE RATIONALE`.
- **`checks.rs`:** `bin` and `NOT_MEASURED` become `pub(super)`; `CheckAccumulator::add_frame` builds the
  `CoreFrame` from `rgb`, `bins`, the silhouette and `self.floor.far_bin` (it already computes all of them; `bins` is
  passed by reference, not recomputed).
- **Docs:** `core_hole.rs`'s module doc gains a **Revealed** definition, the changed **Hole** definition, the reason
  (the behemoth's and the cocoon's gaps) and the monotonicity; "P-9 judges the alpha's shape alone" becomes "P-9 judges the alpha's
  shape, and the source only to excuse revealed backdrop". `checks.rs`'s module line on P-9 says the same in one
  clause.
- **`PLATES_ALGORITHM_VERSION` becomes 4** (doc line: "Version 4: P-9 excuses revealed backdrop (Amendment 6)"). The
  import checks' algorithm changed, so, as for version 3, every plated atlas re-bakes and re-records its figures. If
  any test pins a `params_sha256` or a provenance text containing it, re-record it in the same commit.
- **`accepted_tools` does not change.** The tool tree is unchanged. The two refused sets become acceptable under
  the new baker without re-matting (§A6.5).

**Unit tests.** In `core_hole.rs`, the helper `track` builds `CoreFrame`s: `rgb` paints the subject `[150, 80, 45]`
over the backdrop `[130, 130, 130]`, with per-test colours for the cut rectangles, and `backdrop_bins` comes from the
same binned distance against a flat backdrop of 130 (`far_bin` 500, i.e. 0.05). U-H1 to U-H7 keep their figures:
their cuts show the subject's colour (a lost subject). New:
- **U-H9, a revealed gap is no hole:** frame 0 is the solid subject with a 30×30 occluder of colour
  `[230, 220, 190]` at `HOLE` (0.29 from the backdrop); frames 1 to 39 cut `HOLE` and show the backdrop there.
  `longest()` is `None`.
- **U-H10, a lost part that was already backdrop-grey is still a hole:** as U-H9, but the frame-0 colour at `HOLE`
  is `[134, 134, 134]` (0.013 from the backdrop, below `far_bin`). Refused: frames 1 to 39, 900 px.
- **U-H11, a changed colour that is not the backdrop is still a hole:** as U-H9, but frames 1 to 39 show
  `[60, 60, 200]` at `HOLE` (0.26 from the backdrop). Refused: frames 1 to 39, 900 px.
- **U-H12, the lost half of a half-revealed hole is followed:** frames 1 to 39 cut `[70, 65, 129, 94]` (60×30).
  Its left half `[70, 65, 99, 94]` was the occluder of U-H9 in frame 0 and shows the backdrop; its right half
  `[100, 65, 129, 94]` keeps the subject's colour. The chain spans frames 1 to 39 at exactly 900 px, with box
  x 100..=129, y 65..=94.

In `checks.rs`:
- **U-H8** keeps its figures (the `hole()` scene shows the subject's colour).
- **U-H13, a revealed gap through the accumulator:** frame 0 is `Scene::with_subject()` with the square
  625..=654 × 385..=414 painted `[230, 220, 190]` at alpha 255; frames 1 to 25 set that square to alpha 0 with the
  backdrop colour (not `dropped`). `core_hole` is `None` and `failures(&spec)` is empty.

**Integration test** (`plates_tests.rs`):
- **T-H1** is unchanged: the cut keeps the clip's colours, so it is a lost subject and is refused with the same
  frames and box.
- **T-H2, a revealed gap in a real clip passes P-9:** the fixture's square is chosen as in T-H1, with one more
  condition: every pixel of the square in frame 0's canonical decode lies farther than 0.1 OKLab (2 × `far_min`)
  from the record's backdrop `srgb8`. In frames 30 to 69 the clip's pixels of the square are painted with the
  record's backdrop `srgb8` and the plates' set to 0. The clip is re-encoded lossless as T-Q2 does, and the set
  re-hashed with `rehashed_set(.., Some(&clip))`. `measure_plates` gives `core_hole == None` and
  `failures(&spec)` empty. Move T-Q2's ffmpeg encode into a helper `encode_lossless(frames_dir, clip)` that both use.

### A6.5 Verification and stop rules

The implementer runs this branch's release baker, `plates verify --report-only`, with the commands of
`~/scratch/matting-env/runs/corehole/cmds.sh`, on these sets:
- **The two refused sets**, copied to `~/scratch/p9-fix/sets/<clip>/<id>/` (the tool clears a clip's staging when it
  re-runs the clip), with their clips in `~/scratch/video-qa/videos_g3/`: both must
  report **P-9 core hole none** or a chain below 24 frames, and pass.
- **The canonical siege set `016f730bb88f7f7c`:** still refused, 47 frames, 49 to 95.
- **The 12 v4 sets, the smoke set `a4e80897fe031b13` and the g3 sets accepted by then:** the same verdicts, and no
  chain longer than before. The expected chains are those of §A6.2 (gargoyle attack 4, automaton walk 7, gargoyle
  idle 3, the rest 1 or none). The baker's fitted backdrop may move them by a frame or two.

The figures go into a new evidence §12 in `docs/evidence/2026-12-09-grey-pilot-matting.md` (laid out as §11.3) and
into the `media_style.ron` comment.

**Stop and report** if:
- either refused set is still refused;
- the siege set passes;
- any accepted set's chain grows, which would break the monotonicity.

**Scripts.** The measurement scripts of this amendment are in `~/scratch/p9-fix/`:
- `measure_p9.py` replays P-9 and the candidate rules;
- `measure_bt.py` sweeps condition 1's threshold;
- `run_all.sh` runs the sets, with results in `results.jsonl`, `bt.jsonl` and `log/`.

**The two clips afterwards.** The tool has no import of a staged set, and none is added. Once this lands and
`~/scratch/matting-env/bin/asset_baker` is rebuilt from it, the g3 batch re-mattes them: it skips clips that have a
set, so it re-runs only refused clips. Until then the batch keeps running on the old baker, and every P-9 refusal it
logs is checked against this rule.

### A6.6 Out of scope, recorded

- **A revealed gap whose occluder in frame 0 was close to the backdrop** (within `far_bin`) stays a hole and can
  still be refused. No such case is known; it is the conservative side, and it would show up as a P-9 refusal whose
  sheet shows a correct matte.
- **A revealed gap seen through haze or smoke** (`dbt` above `far_bin`) is not excused either, for the same reason.
- **A per-pixel minimum over a frame window for the core** (rejected in A5.2) is not revisited: the window cuts the
  siege hole and adds a parameter.
- **No new record field.** The number of revealed pixels is not recorded in `PlatesChecks`; the evidence scripts
  measure it.
- **Production refusals after these two.** The batch had matted 8 clips when this was measured (2 refused by P-9,
  6 accepted). Further P-9 refusals are judged by the rule above; one that the rule does not clear and whose matte
  is correct reopens this amendment, with its figures.

## Amendment 7 (planning, 2026-12-14): raw media in the media repo, baked assets in main

The owner decided in chat on 2026-12-14 (binding): "Raw data goes into the media repository and the actual usable
assets into the main repo." This reverses O-4 (a) of Amendment 3 (A3.1, A3.9 "WP-H with committed plates"): plate
sets are **not** committed under `assets/plates/`. It also moves the g3 source clips out of main, because they are raw
data that the client never reads. This amendment says what lives where (A7.2, A7.3), how main references and
verifies media it no longer holds (A7.4, A7.5), what happens to the clips main already holds (A7.6), and replaces
WP-H (A7.7). Everything else of A3.9 (WP-T1, WP-T2, the hovering-state rule) stands.

### A7.1 What was checked for this amendment

On `main` at `2d223000`, the media repo at `09dbebf`, and the plates store on 2026-12-14.

**What reads what.**
- **The client** reads `assets/textures/<name>.png` and `<name>.flipbook.ron` and nothing under `assets/videos/`
  (no `videos` path in `crates/client/src` or `crates/client_diagnostics/src`). The only client test that lists
  `assets/videos/` is `runtime_media_tests.rs`' burrowed-stance test, and it asserts that a clip is *absent*.
- **The baker** reads clips from a `--videos-dir` (default `<assets>/videos`) by file name, and plate sets from
  `--plates <state>=<dir>` (bake) or `--plates-store <store>/<clip stem>/<plate-set id>/` (`rebake`). Both already
  take directories outside the bundle; no code change is needed to bake from a media checkout.
- **The audit** (`verify_provenance`): `check_clip` hashes `<videos_dir>/<record.clip>` for every state and reports
  `ClipUnreadable` when it is missing; `check_plates` (P-8) needs only the `plates` spec, not the plates.
- **Tests that read shipped clips in `assets/videos/`:**
  - `bake_integrity_tests.rs` `one_clip_per_atlas_decodes_to_its_recorded_hash` (S-1): for every atlas whose record
    holds a canonical decode, which every plated atlas does;
  - `provenance_tests.rs` `every_shipped_provenance_file_verifies` (through `check_clip`) and T-9
    (`shock_golem_idle.mp4` as a fixture);
  - `ffmpeg_tests.rs` (`pulse_bot_idle.mp4`) and `matte_v2_tests.rs` (the review's hard units).
- **The plates fixture** (`crates/asset_baker/tests/fixtures/plates/`: the v4 `aether_automaton_idle.mp4`, its seed
  mask and plate set `400b43dc651d109b`, 3.2 MB) is what T-P1 to T-P9, T-H1, T-H2 and the tool's pytest suite bake
  and verify. It is real tool output under a test directory, never under `assets/` (D-13, S-P6).
- **No charter check limits size.** The 300 MB line is the landing plan's stop rule S-5, a procedure.

**What the provenance already records** for a plated state (format 4, `StateMatte::Plates`, as baked today):
`clip`, `clip_sha256`, `origin: ExternalClip`, `decode` (`decoded_sha256`, decoder, matrix and range),
`plates_sha256`, `plate_set_id`, `tool` (id, version, `tree_sha256`, `lock_sha256`), `alpha_source` (id, models
with revision, weights SHA-256 and licence, `seed_mask_sha256`), `params_sha256` (which hashes
`PLATES_ALGORITHM_VERSION` with the parameters), `backdrop_srgb8` and the P-figures; `bake` holds the FFmpeg
version. Missing: where the clip and plates are, `plates.ron`'s own hash (so `model_input_sha256`, the host and the
tool's parameters are not pinned by the atlas), `model_input_sha256` itself, and `PLATES_ALGORITHM_VERSION` in
plain.

**The media.**
- **The media repo** `~/scratch/media-pipeline` (`github.com/close2/space-scuffle-media-pipeline`, public, `main`
  even with `origin/main` at `09dbebf`) holds `prompts/`, `flow/`, `matting/` (the MatAnyone 2 trial scripts) and
  `raw/`: `raw/videos_g3/` (442 clips, 949 MB) and `raw/keyframes_g3/` (3.0 GB). Its tree is 3.9 GB.
- **The clips are 135 identities × states**: idle 135, damaged 135, construct 67, walk 62, attack 43. Every one of
  the 135 slugs is a catalog identity on `main` (68 units, 67 structures, in four factions: Sylvan Swarm 41,
  Nocturne Coven 33, Cosmic Enclave 31, Automaton Directorate 30).
- **The plates store** `~/scratch/media-plates/g3/<clip stem>/<plate-set id>/` holds **431 accepted sets**, one per
  clip, 1.4 GB, about 3.2 MB each. All 431 name tool tree `66e0bbaa…89e5a` (the accepted one) and
  `matanyone2_haze`, keyframe-seeded. Every set's `source.clip_sha256` equals the media repo's clip of that name (all
  431 checked).
- **The 11 clips without a set** (refused or failed; triage and the redo unit `matting-g3-redo` are running):
  `abomination_behemoth_attack`, `abomination_behemoth_idle`, `amber_ferry_cocoon_idle`, `dread_gargoyle_walk`,
  `prism_weaver_attack`, `psi_grey_attack`, `shadow_tunnel_construct`, `shock_golem_attack`,
  `stag_behemoth_attack`, `stellar_portal_dome_construct`, `welder_drone_attack`. They touch **10 identities**.
- **The run logs**: `~/scratch/matting-env/runs/g3_batch.log` (16 KB), `g3_batch_out/<clip>.log` (1.8 MB),
  `g3_batch.sh`, `g3_redo.sh`. The tool's work directory (previews and staging, 2.4 GB) is derived and regenerable.
- **`damaged` is no `AnimState`** (D-11): the 135 damaged clips and sets are raw material for the later damaged
  mechanic and are never baked by this amendment. Baked states are idle, walk, attack and construct
  (`Constructing`): **307 clips, 296 with an accepted set**.

**Atlas sizes, measured.** Four identities baked with the release baker `~/scratch/matting-env/bin/asset_baker`
(the batch's build) from the media repo's clips and the store's sets into `~/scratch/media-split-bake/out/`, with
the catalog of the batch's worktree (the binary predates `main`'s catalog):

| Identity | States | Frames (512²) | Framing | Atlas PNG |
|---|---|---:|---|---:|
| `astral_vagrant` (unit) | idle, walk, attack | 3 × 10 | centre crop | 8.26 MB |
| `bone_juggernaut` (unit) | idle, attack | 2 × 16 | letterbox | 11.24 MB |
| `abomination_vault` (structure) | idle, constructing | 2 × 16 | letterbox | 5.54 MB |
| `aerospace_hangar_dome` (structure) | idle, constructing | 2 × 16 | letterbox | 5.12 MB |

- Mean 7.5 MB per atlas, 3.35 MB per state, 160 to 350 KB per frame. The texture budget fills about 30 to 32 frames
  per atlas whatever the state count, so the per-atlas figure is the better estimate.
- **The g3 roster in main is about 1.0 GB of PNG** (135 atlases × 7.5 MB; range 0.7 to 1.5 GB at the smallest and
  largest measured). The 125 identities with every state accepted are about **0.94 GB**. Manifests are under 1 KB and
  provenance records 7 to 11 KB each (about 1.3 MB in all).
- **This is not smaller than today's opaque atlases** (236 MB for 39 atlases, 6.1 MB mean), against §9's
  expectation: 71 % of a matted atlas's texels are α = 0, but the padded colour and the alpha plane cost as much as
  the slate backdrop saved. `PIL` with `optimize` saves 11 % on `astral_vagrant`. PNG recompression is out of scope
  (A7.9).
- The atlases replace the slate atlases of the same names in place, so the *tree* grows by about 0.75 GB; the
  history by about 1.0 GB.
- **Seam repair refused 2 of 3 walks tried** (`blood_spitter`, `blighted_bloater`: the scale lock's departure from a
  steady zoom 5.6 % and 5.1 % against 0.5 %). A3.9's hovering-state rule governs (a reviewed `scale_lock: false`
  override per state, never a silent skip), and WP-H4 below budgets for it.

### A7.2 What lives in main

Only what the client loads, its records, and what CI needs to test the code:

- `assets/textures/<name>.png`, `<name>.flipbook.ron` and `<name>.provenance.ron` per atlas, as today.
- The ledger lines of the hand-ins (`docs/evidence/veo/ledger.jsonl`, `external_downloaded` with `generator`,
  written by hand-in v2): a generation record, not media.
- `assets/catalog/media_style.ron` (`g3`, `routes`, `plates`, `accepted_tools`) and the new
  `assets/media/media_repository.ron` (A7.4).
- `tools/matting/` (the tool, as today), whose tree hash the plate sets cite.
- The test fixtures that exist today, unchanged, including the plates fixture.
- Charter §1.2 holds: every shipped atlas is a bake of a real clip and a real matte, and its provenance names both
  by hash and by location. Nothing is faked or replaced in main by a stand-in.

Not in main: g3 clips, keyframes, plate sets, matting logs and previews. **S-P6 is widened**: any diff that adds a
clip, plate, keyframe or matting log under `assets/` stops the package, except the existing legacy clips of A7.6.

### A7.3 What lives in the media repo

The repo keeps its layout and gains two directories:

```text
raw/videos_g3/<slug>_<state>.mp4            exists: the clips (immutable once committed)
raw/keyframes_g3/...                        exists: keyframes, prompts used, generation log
plates/g3/<clip stem>/<plate-set id>/       new: plates.ron + alpha/000000.png …, exactly as the store holds them
matting/runs/g3/                            new: batch.log, batch.sh, redo.sh, clips/<clip>.log
```

- `plates/g3/` is laid out as `rebake --plates-store` expects (`<store>/<clip stem>/<plate-set id>/`), so
  `--plates-store plates/g3` and `--videos-dir raw/videos_g3` work unchanged.
- A plate-set directory is content-addressed and never edited. A re-matte adds a new id beside the old one; the old
  one stays while any atlas in main's history cites it.
- **All 431 accepted sets go in, the 135 damaged ones included** (raw material for the damaged mechanic). The 11
  missing ones are added when the triage produces accepted sets.
- The previews and the tool's work directory stay in scratch.
- **Pushes.** Never force-push; history is append-only. GitHub refuses a push above 2 GB, so the 1.4 GB of plates
  go in three commits by first letter (a–f, g–o, p–z), each pushed alone. The repo then holds about 5.3 GB, above
  GitHub's recommended 5 GB (risk K-10).
- The media repo's `README.md` gets a section on `plates/` and `matting/runs/`, and names the main repo's plan.
- **The archive repo** (`~/scratch/media-archive`) is unchanged by this amendment: it holds the old versions that a
  later purge of main's history may remove.

### A7.4 How main references the media: `media` per state

**Data.** `assets/media/media_repository.ron`:

```ron
(
    url: "https://github.com/close2/space-scuffle-media-pipeline",
)
```

The URL is data, so no Rust names it. The strict audit refuses a reference to any other repository.

**Provenance.** `StateProvenance` gains an optional field. It is serialised only when present, so every existing
record keeps its bytes, as `decode` and `seam` did. The format stays 4: only format-4 records (plated or
`ExternalClip`) carry it.

```ron
media: Some((
    commit: "<40 lowercase hex: the media repo commit that holds both files>",
    clip: "raw/videos_g3/abomination_vault_construct.mp4",
    plates: Some("plates/g3/abomination_vault_construct/dd9dc5e395ddd8ec"),
    plates_record_sha256: Some("<SHA-256 of that set's plates.ron>"),
)),
```

`StateMatte::Plates` gains `model_input_sha256: Option<String>` (from the record's `source`) and
`algorithm_version: Option<u32>` (`PLATES_ALGORITHM_VERSION` at bake time). Both are optional and skipped when
`None`, so the fixture's and the pilot's records parse unchanged. Together with `plates_record_sha256`, which pins
the whole `plates.ron` (parameters, host, seed, every file's hash), the atlas's record now names every input of the
item list: clip SHA-256, plate-set id, `model_input_sha256`, the tool and its tree, `PLATES_ALGORITHM_VERSION` and
the media repo commit.

**Baker.**
- `bake-unit-videos`, `bake-mode-videos` and `rebake` gain `--media-source <ROOT>=<COMMIT>`.
- `ROOT` is a checkout of the media repo. The baker records each clip's and plate set's path relative to `ROOT`, and
  refuses a clip or plate set outside it (typed `ProvenanceError::MediaPathOutside`).
- It records `COMMIT` as given. It never runs git; the verification of A7.5 checks the commit's contents.
- Without `--media-source`, nothing changes (the fixture tests, scratch bakes).
- `rebake` of an atlas whose states carry `media` reads clips and sets from `ROOT/<path>` and needs no
  `--videos-dir` or `--plates-store` for them.

### A7.5 How the atlas is verified without the plates in main

**Choice: both checks run from main.** A well-formedness check runs in every test run. A media job in main's CI
checks out the media repo at each pinned commit and re-bakes.

The alternative, a re-bake job in the media repo's CI, is rejected:
- the baker, the catalog and `media_style.ron` live in main, and a baker change that moves atlas bytes is made in
  main, so only a job in main sees it on the push that causes it;
- the media repo would have to clone and build main to run it;
- main is where `cargo gate` and the charter's CI live.

**(1) Well-formedness, every test run, no media needed.**
- `verify_provenance`: a state with `media` is not looked up in `assets/videos/`. `check_clip` checks instead:
  - `commit` is 40 lowercase hex;
  - `clip` is a relative path of normal components whose file name equals `record.clip`;
  - `plates` is present exactly when the matte is `Plates`, and equals `plates/<generation>/<clip stem>/<plate_set_id>`,
    where `<generation>` is the origin's `style_version`;
  - `plates_record_sha256` is 64 lowercase hex, with `plates`.

  A failure is `UnverifiedReason::MediaReferenceInvalid { state, message }`.
- **What stays as today:** `check_files` (atlas and manifest hashes), `check_origin` (ledger line, prompt, generation),
  `check_plates` (P-8 accepted tool, today's `params_sha256`).
- A plated state **without** `media` and without its clip in `assets/videos/` stays `ClipUnreadable`, so a bake that
  forgot `--media-source` cannot ship.

**(2) `asset_baker verify-media`, a new free subcommand.** `verify-media --media-checkouts <DIR> [--rebake]
[--atlas <name>…]`, where `<DIR>/<commit>/` is a checkout of each pinned commit. For every state with `media`, it
checks:
- the clip's SHA-256 equals `clip_sha256`;
- `plates.ron`'s SHA-256 equals `plates_record_sha256`;
- the set passes P-1 (integrity, `plates_sha256`) and P-2 (identity), with `plates verify`'s own code;
- the decode equals `decode.decoded_sha256` (S-1, which no longer runs in main for these atlases).

With `--rebake` it also re-bakes each atlas through `rebake_from_provenance` into a temporary directory. The PNG and
manifest must equal `atlas_sha256` and `manifest_sha256` byte for byte. It writes nothing under `assets/`.

**(3) CI job `media-verify` in `.github/workflows/ci.yml`**, on every push and pull request:
1. `git clone --filter=blob:none --no-checkout` of the URL in `media_repository.ron`.
2. For each distinct pinned commit, a sparse `git worktree` holding only the paths the records name. The commit must
   be an ancestor of the media repo's `main`, which catches a rewritten or unpushed media history.
3. Build the release baker and run `verify-media`.
4. **Re-bake when it matters.** `--rebake` covers every atlas with `media` when the push's diff touches
   `crates/asset_baker/**`, `assets/catalog/media_style.ron` or `assets/media/media_repository.ron`. It covers only
   the touched atlases when the diff touches only `assets/textures/**`. Otherwise it is off, and the checks of step 3
   still run in full.
   - The full re-bake is about 2 CPU hours (about 25 s per state, measured).
   - It runs in a 4-shard matrix (`--atlas` lists by name order), about 30 min a shard.
   - With `--rebake` off, the job fetches about 0.3 MB of records plus the clips (about 650 MB, cached by commit with
     `actions/cache`).
- **Why this keeps §1.2 and §4.** The job reads the real clips and real plates at the pinned commits and runs the real
  baker; it never skips: a missing commit, path or file fails it. The fixture tests (T-P1 to T-P9) still prove the
  plates path on every `cargo gate` run without network.
- **Why it is not in `cargo gate`.** `cargo gate` stays offline; the network and two CPU hours belong to CI and to
  the WP-H4 verifier. That verifier runs `verify-media --rebake` locally on the batch's atlases against
  `~/scratch/media-pipeline`, and records the stamp-like result in the evidence.

This replaces D-13's last bullet ("a `rebake` byte-identity test runs over every plates atlas in the `package` tier")
and A3.9's "The re-bake test".

**Existing tests that change (in WP-H2).**
- `bake_integrity_tests.rs` `one_clip_per_atlas_decodes_to_its_recorded_hash`: it chooses a state whose clip is in
  `assets/videos/`. An atlas whose states all carry `media` is counted as "decoded by `media-verify`" and listed in
  the output, and the final count includes it. S-1 for them is `verify-media`'s decode check.
- `provenance_tests.rs` `every_shipped_provenance_file_verifies`: unchanged in its assertions. It now exercises the
  `media` path once g3 atlases ship. Before then, a test in the same file builds a bundle with a record carrying
  `media` (the fixture's), and checks:
  - it verifies;
  - each malformed field yields `MediaReferenceInvalid`;
  - the same record without `media` and without the clip yields `ClipUnreadable`.
- `plates_tests.rs` gains:
  - **T-M1:** `--media-source` records the paths, and refuses a clip outside the root;
  - **T-M2:** `verify-media --rebake` on a temporary "media checkout" made of the committed fixture passes, and fails
    on a changed clip byte, a changed `plates.ron`, and a changed atlas byte.

  T-M2 runs with the fixture's real clip and plates, offline.
- `crates/gate/suites.ron`: no new target (the tests live in existing files). `docs/guides/test-gates.md`'s
  `asset_baker` row gains the subject "media references and their verification" with `plates_tests.rs` and
  `provenance_tests.rs`.
- `runtime_media_tests.rs`, `ffmpeg_tests.rs`, `matte_v2_tests.rs` and T-9: unchanged while `assets/videos/` holds
  their clips (A7.6).

### A7.6 The clips already in main's `assets/videos/`

`assets/videos/` holds 102 clips (135 MB), the sources of the slate and mode atlases. They are raw data too, but
they **stay for now; their move is deferred** (WP-V, A7.9), because:
- the slate atlases that cite them stay shipped until each identity's g3 atlas replaces them (D-12), and so do the
  mode atlases (`railgun_crawler-siege_mode`, `burrow_scorpion-burrowed`), for which no g3 media exist;
- four test files use them as real-clip fixtures (A7.1);
- `matte_v2_tests.rs`, one of those four, is deleted by WP-X anyway.

Meanwhile:
- **no clip is added to `assets/videos/`** (S-P6 as widened);
- a clip whose atlas a g3 bake replaced is no longer cited. It stays in place until WP-V moves the folder as a whole,
  so that its tests move in one package.

### A7.7 WP-H, replaced

A3.9's "WP-H with committed plates" and §7's WP-H row are replaced by four packages. Each is sized for one agent and
hands back as §7 says. WP-H1 and WP-H2 touch `provenance.rs` and `media_audit.rs`, so they run one after the other;
WP-H3 runs in parallel with either.

| WP | Content | Size | Files | Depends on | Acceptance |
|---|---|---|---|---|---|
| **WP-H1** | §7's WP-H code, unchanged in scope:<br>- hand-in v2 for Flow clips;<br>- `external_downloaded.generator`;<br>- `g3` and `pin_text_by_generation`;<br>- `routes.g3 = Plates`;<br>- strict audit of plates (P-8, route agreement);<br>- `current` → `g3`.<br>**Changed:** hand-in v2 reads the clip, keyframes and prompts from a media checkout (`raw/videos_g3`, `raw/keyframes_g3`, `prompts/clips_g3.json`). It writes only the ledger line, and `install-clip` is not used for g3. `docs/media/README.md` describes the media checkout | M (about 700 + 600 test lines) | as §7's WP-H | WP-T2 (built) | As §7's WP-H; no file under `assets/videos/` added |
| **WP-H2** | Media references and verification (A7.4, A7.5):<br>- `media_repository.ron`;<br>- `StateProvenance.media`;<br>- `Plates.model_input_sha256` and `algorithm_version`;<br>- `--media-source` on the three commands;<br>- `MediaReferenceInvalid` and `MediaPathOutside`;<br>- `verify-media`;<br>- the test changes of A7.5;<br>- the `media-verify` CI job;<br>- `test-gates.md` | M (about 600 + 550 test lines, 90 lines of workflow) | `crates/asset_baker/src/{provenance.rs, matte/record.rs, plates.rs, rebake.rs, rebake_cli.rs, mode_cli.rs, main.rs, media_audit.rs, error.rs, lib.rs, media_verify.rs (new)}`, `assets/media/media_repository.ron` (new), `tests/{plates_tests.rs, provenance_tests.rs, bake_integrity_tests.rs, manifest_tests.rs}`, `.github/workflows/ci.yml`, `docs/guides/test-gates.md` | WP-H1 | Every existing record and manifest byte-identical; T-M1, T-M2 green; `media-verify` green on the branch's push; with no g3 atlas yet it prints 0 atlases with `media`, and T-M2 proves the path on the fixture |
| **WP-H3** | The media repo (data, no main change), in `~/scratch/media-pipeline`:<br>- copy the 431 sets to `plates/g3/` with `cp -a`, then check every `files_sha256` and `plates_sha256` there with `asset_baker plates verify --report-only`;<br>- copy the run logs and scripts to `matting/runs/g3/`;<br>- update the README;<br>- commit in three letter batches and push each alone (A7.3);<br>- never force | S (data, about 1.4 GB) | media repo only | — | `git status` clean; `origin/main` contains the three commits; the set count in `plates/g3` is 431; each pushed commit hash is recorded for WP-H4 |
| **WP-H4a–d** | Production hand-in, **one package per faction**, in order Automaton Directorate, Cosmic Enclave, Nocturne Coven, Sylvan Swarm:<br>- `import-handin` (v2) of each state's clip, giving its ledger line;<br>- bake each identity with `--media-source ~/scratch/media-pipeline=<WP-H3 commit>` and `--plates` per state from `plates/g3`;<br>- seam refusals get a reviewed `scale_lock: false` override in `loops.overrides` (A3.9);<br>- contact sheets (`matte-sheet`) to the owner (S-4), then commit the atlases;<br>- the verifier runs `verify-media --rebake` on the batch and `audit-media --strict` | data (about 230 to 300 MB of PNG each) | `assets/textures/*`, `assets/catalog/media_style.ron` (overrides), `docs/evidence/veo/ledger.jsonl`, evidence file §13 (new) | WP-H1, WP-H2, WP-H3; owner's sheet approval per batch | Every baked identity verified by `audit-media --strict` and `media-verify`; no clip or plate in main; each commit ≤ 300 MB of PNG |

**Per-commit size (S-5).** A commit holds at most 300 MB of PNG, measured before committing.
- At 7.5 MB per atlas, a faction is 30 to 41 atlases, so about 225 to 310 MB.
- Sylvan Swarm (39 identities to ship) is split into a units commit and a structures commit.
- Any batch whose measured total exceeds 300 MB is split by kind the same way. It is never compressed or downsized
  to fit (A7.9).
- Pushes to main are batched as the charter says, at most one faction a day, after `cargo gate full`.

**The 10 identities with a refused or failed clip are excluded** from hand-in until the running triage gives every
published state an accepted set:
- `abomination_behemoth`, `amber_ferry_cocoon`, `dread_gargoyle`, `prism_weaver`, `psi_grey`, `shadow_tunnel`,
  `shock_golem`, `stag_behemoth`, `stellar_portal_dome`, `welder_drone`.
- An identity ships whole or not at all. A g3 idle beside a slate attack would mix looks within one bubble, and
  `PublishedActionMissing` would fail the strict audit.
- `shock_golem`, `psi_grey` and `welder_drone` keep their slate atlases meanwhile. The others ship no media, as
  today.
- When the triage gives a re-matted set (a new plate-set id, or an accepted set from the redo), it goes into the
  media repo as in WP-H3. The identity then joins the next faction batch, or a small follow-up batch after WP-H4d.
- A regenerated clip is a new clip with a new hand-in, never a patched one (S-P5).

### A7.8 Decisions

- **O-4 is answered (c)** (owner, chat, 2026-12-14): plate sets, clips, keyframes and matting logs live in the media
  repo. Main holds the baked atlases with provenance that references them by repo, commit and path. §12's state row
  is updated.
- §9's "Repository" option (b) store and K-9 ("plates outside git are lost") are superseded. The plates are in a git
  repository with a public remote, append-only. `~/scratch/media-plates/` remains the matting tool's working plates
  root.
- **A3.9 bits superseded:**
  - "Previews … under O-4 (a) the plates root is `assets/plates/`": the plates root is the scratch store, and WP-H3
    copies it to the media repo;
  - "Size per commit … plate sets": plates no longer count against S-5 in main.

### A7.9 Out of scope, recorded

- **WP-V: moving `assets/videos/` to the media repo** (`legacy/videos/`), with:
  - `media` references added to the slate and mode records that still cite clips;
  - the four test files re-pointed to small committed fixtures;
  - the burrowed-stance test reading the catalog instead of the folder.

  It follows WP-X and needs its own short note.
- **`assets/ai_keyframes/` (25 MB) and `assets/source_art/` (8.3 MB)**: also raw inputs. They are read by the Veo
  path (`validate-prompts`, `generate-veo`, the pin commands), and they move with WP-V or the Veo path's retirement.
- **Purging main's history** of old media (the archive repo's `purge-main-history.sh`): the owner's call, not
  scheduled here.
- **Atlas compression** (a better PNG encoder, a smaller frame size, a GPU texture codec): A7.1 shows matted atlases
  are no smaller than opaque ones. Any change of encoding or size is a separate plan with sheets, because it changes
  every atlas's bytes and look.
- **Git LFS** stays out of scope, as §13 says.
- **The 12 pilot plate sets** (`~/scratch/media-plates/<pilot clip>/`) stay in scratch: the pilot never ships
  (S-P6). They may be added to the media repo under `plates/pilot_v4/` at the owner's wish.
- **Damaged clips** are committed as raw media (A7.3) and baked by the damaged-mechanic plan (O-2).

### A7.10 Risks

| # | Risk | Mitigation |
|---|---|---|
| K-10 | The media repo passes GitHub's recommended 5 GB (about 5.3 GB after WP-H3) and GitHub asks to shrink it | Pushes stay under 2 GB each. If GitHub objects, `raw/keyframes_g3/unused_attack/` and the 2K keyframe originals move to the archive repo first, by an amendment, never by rewriting history |
| K-11 | A pinned media commit becomes unreachable (rewrite, deleted branch) | Append-only rule; `media-verify` requires every pinned commit to be an ancestor of the media repo's `main` on every push |
| K-12 | `media-verify` is slow or flaky on the network | Clips cached by commit; a fetch failure fails the job loudly, and the job is re-run, never skipped |
| K-13 | Main grows by about 1 GB of PNG | Batches ≤ 300 MB (S-5); recorded in A7.1 so that the owner can ask for A7.9's compression plan before WP-H4 |

### A7.11 As built: WP-H1 (2026-12-14, implementation agent)

**What was built, as specified.**
- **Hand-in v2** is `asset_baker import-handin --media <checkout> --clip <stem> --agent <who>`
  (`crates/asset_baker/src/handin_media.rs`). It reads the clip, the generation log, the keyframe and the prompt from
  the checkout's `raw/videos_<g>/`, `raw/keyframes_<g>/` and `prompts/clips_<g>.json`, where `<g>` is the current
  style generation or `--style-version`. It writes one `external_downloaded` line and nothing else: no
  `install-clip`, and no file under `assets/`.
- **`external_downloaded.generator`**: `veo` (the default, never written, so v1 lines keep their bytes) or `other`.
  An `other` line gives a bake a `ClipOrigin::ExternalClip` that cites the line. The strict audit checks it against
  the line field for field, as it checks `ExternalVeo`.
- **`g3`** is registered and `current`, `routes.g3 = Plates`, and the prompt golden is re-recorded: every line moves,
  and composed on g2 the prompts still give the previous list exactly.
- **`pin_text_by_generation`** lives in the `style:` block. g3's text ends a start picture's prompt in place of
  `pin_text` and the clip sentence. The ledger check reads it for image lines.
- **The strict audit's route agreement**: `UnverifiedReason::RouteMismatch`. A state's matte must match the route of
  its clip's generation. A plated state needs a generation whose route is `Plates`. Clips that name no generation
  predate the routes and are not checked. P-8 was already built by WP-A.
- **Acceptance.** T-V1 (`plates_tests.rs`) hands in the fixture clip from a temporary checkout, bakes it with its
  plates and the ledger, and passes `audit-media --strict`; with the route changed, the audit refuses it.

**Choices the plan left open.**
- **The request a v2 clip is checked against is the media repository's prompt list, not the catalog's composition.**
  The Flow prompts were written by the media pipeline (`prompts/states_g3.py`), and no g3 clip prompt equals the
  catalog's composed prompt. The line records the prompt as sent, with no `prompt_variant`. It also records the
  prompt list's path and SHA-256, and the import requires the prompt to carry g3's sentence.
- **g3's sentence is `CLIP_END` of `prompts/states_g3.py` word for word.** Every one of the 442 g3 prompts ends with
  it, so `check_sent` holds for every g3 line. g3's pin text is `SUFFIX` of `prompts/kf_g3.py`, which ends all 135
  idle keyframe prompts.
- **Model, generator and start picture come from the generation log** (`raw/videos_<g>/log.md`). The clip's last
  entry counts, because the log is append-only and a regenerated clip (Amendment 8's three) appends one. The entry
  is recorded verbatim. `--agent` is required, because the log does not name who ran Flow.
- **The keyframe hash is the hash of the keyframe file in `raw/keyframes_<g>/`.** The picture actually uploaded was
  its flattening on `#808080`, which is not in the media repository; the log entry records that. A clip may start
  on its own state's keyframe or on Idle's, and on no other identity's.
- **State words.** The media repository writes `construct`. A word is read as the state whose stem it is, else as
  the only state whose stem begins with it. `damaged` matches none and is refused.
- **`generated_utc` is `unrecorded`**, because the log keeps no time.
- **Which `clips_g3.json` is read.** `prompts/clips_g3.json` and `raw/keyframes_g3/clips_g3.json` hold identical
  prompts, but the first still names the set-aside attack keyframes as `frame`. Only `prompt` is read; the start
  picture comes from the log, which names the Idle keyframe for attacks.

**Deviations.**
- **g3 has no `negative_terms`.** D-6 asked for "smoke column, coloured backdrop", but Flow takes no negative prompt
  and none was sent. With terms, every g3 line would fail the generation check.
- **The v1 end-to-end test hands in on the opaque-route generation.** It bakes its opaque test patterns on g1
  instead of the current one, and also proves that the same atlas is refused once that generation's route is
  `Plates`.
- **Not done: the Nocturne plan's typed "prompt not recorded"** (its D-9). Its owner answers regenerate the Coven on
  grey, so every Coven clip has a recorded prompt.

### A7.12 As built: WP-H2 (2026-12-14, implementation agent)

**What was built, as specified.**
- `assets/media/media_repository.ron` holds the URL. `StateProvenance.media` is a `MediaReference` (`commit`,
  `clip`, `plates`, `plates_record_sha256`), written only when present. `StateMatte::Plates` gains
  `model_input_sha256` (the set's `source.model_input_sha256`) and `algorithm_version`
  (`PLATES_ALGORITHM_VERSION`), both written only when present. A bake with `media` writes format 4. No shipped
  record or manifest changes.
- `bake-unit-videos`, `bake-mode-videos` and `rebake` take `--media-source ROOT=COMMIT`. A clip or plate set
  outside ROOT is `ProvenanceError::MediaPathOutside`, raised before anything is written.
- The audit (`check_clip`, and a mode slice's check) judges a state with `media` by its reference
  (`UnverifiedReason::MediaReferenceInvalid`), never by `assets/videos/`. A state without `media` and without its
  clip is still `ClipUnreadable`.
- `asset_baker verify-media --media-checkouts <DIR> [--rebake] [--atlas <name>…]` (`media_verify.rs`) checks, for
  each state with `media`, the clip's hash, the `plates.ron` hash, P-1 and P-2 (`plates::verify_plate_set`: the
  same `load_plate_set`, clip-file and stream checks that `plates verify` and the bake run, in one decode), that the
  set is the matte's, and S-1. With `--rebake` it re-bakes through `rebake_from_provenance` into a temporary
  directory and compares the PNG and manifest hashes with the record. It prints `N atlas(es) with media`; on `main`
  today N is 0.
- The CI job `media-verify` (4 shards) runs `tools/media_verify/run`, which anyone can run locally. The job does a
  blobless clone of the URL, an ancestor check against `origin/main`, and one sparse worktree per pinned commit
  holding only the recorded paths. The re-bake rule follows the push's or pull request's diff. The clone and
  checkouts are cached per shard, keyed by the records' hash.
- Tests: T-M1 and T-M2 (`plates_tests.rs`); in `provenance_tests.rs`, a referenced state that verifies without its
  clip, each malformed field, an undeclared repository and the `ClipUnreadable` case, and a plated reference to
  the fixture's set under `plates/g3/…`; unit tests of the reference's form, the path checks and the
  serialisation; the S-1 test in `bake_integrity_tests.rs` as A7.5 says. `test-gates.md` names the subject.
  `crates/gate/suites.ron` gains no target. It gains one path rule, `media verification`
  (`tools/media_verify/**` → `asset_baker/plates_tests`), because C22 requires every tracked path to be covered.

**Choices the plan left open.**
- **"The strict audit refuses a reference to any other repository."** A7.4's reference carries no URL, so it
  cannot name another repository. As built, a reference is well formed only when the bundle declares its media
  repository: `media_repository.ron` must load and name `https://github.com/<owner>/<name>`. `verify-media` and
  the CI job take the URL from that file alone.
- **The reference types live in `provenance/media_reference.rs`**, a submodule of `provenance.rs`, which A7.7's file
  list did not name.
- **`verify-media` also checks that the committed PNG and manifest hash as recorded.** Without this check, T-M2's
  changed atlas byte would go unseen, because the re-bake is compared with the record. It also requires a recorded
  canonical decode for every state with `media`, since S-1 cannot be skipped.
- **`verify-media --print repository|atlases|paths`** gives the script the URL, the atlas names (for the shards,
  contiguous by name) and the `<commit> <path>` list (for the sparse patterns). The script parses no RON itself.
- **`rebake` with media.** `--media-source` gives one checkout for every slice that names its media, and the new
  record names its commit. `verify-media` gives `<DIR>/<commit>/` per recorded commit and keeps each slice's
  recorded reference. A slice with `media` and no checkout is `ProvenanceError::MediaSourceRequired`. Without
  `--media-source`, a slice without `media` is re-baked from `--videos-dir` and `--plates-store` as before.
- **New typed errors** beside `MediaPathOutside`: `MediaSourceInvalid` (not `ROOT=COMMIT` with 40 lowercase hex),
  `MediaSourceRequired`, `MediaRepositoryInvalid`; `MediaVerifyError` for the command itself.
- **`manifest_tests.rs` is unchanged.** The 36 shipped records are formats 1 and 2. A format-1 record does not
  re-serialise to its own bytes even on `main`, because `framing` and `bar_rgb` are written with defaults. So
  "every existing record byte-identical" holds because no record is rewritten and the new fields are skipped when
  absent. A unit test covers that.

**Run locally (WP-H2's acceptance, scratch only).**
- `tools/media_verify/run` on this branch printed `0 atlas(es) with media`.
- On a scratch bundle (`~/scratch/wp-h2-g3/`, never committed), with `--rebake all`, `verify-media` passed and
  re-baked both atlases byte for byte. The bundle holds two real g3 atlases, `astral_vagrant` (idle, walk, attack)
  and `aerospace_hangar_dome` (idle, constructing). Both were baked from `~/scratch/media-pipeline` with
  `--media-source ~/scratch/media-pipeline=eea1fa54111174fc4d39c73dd207aa6dd9ed9519` and checked against a clone
  of the public repository at that commit.
- A record pinned to a commit the repository does not have failed the run.

### A7.13 As built: WP-H4a, the Automaton Directorate (2026-12-14, implementation agent)

Evidence §14 has the figures. The media pin is `eea1fa54111174fc4d39c73dd207aa6dd9ed9519`.

**What was built, as specified.**
- 69 hand-in v2 ledger lines: every published, non-`damaged` g3 clip of the faction's 30 identities.
- 26 identities baked from the checkout with `--media-source` and `--plates` and committed: 59 states, 128.2 MB of
  PNG in one commit. They are nine units and all 17 structures.
- `audit-media --strict` passes, with 34 of 34 required identities.
- `tools/media_verify/run --rebake all` passes against the public repository at the pin.
- The review sheets are in `~/scratch/wp-h4a/review/`. The batch waits for the owner's approval.

**Not shipped (an identity ships whole).**
- **`pulse_bot`.** The scale lock refuses its ground Idle (departure 1.61 %) and its ground Walk (13.35 %). §A3.9's
  override is for hovering states only, so this is stopped and reported, with no override. The owner decides between
  a regenerated clip and a ground-state override.
- **`welder_drone`, `sky_bastion` and `vector_interceptor`** publish a state with no g3 clip: Cast for the welder,
  Attack for the other two. The media pipeline made no such clip, and the strict audit refuses an atlas without
  it. They keep their slate atlases until the clips exist.
- The welder's g3 Idle needs `scale_lock: false` when it ships. It is a hover bob, with a departure of 0.54 %. The
  override is not committed now, because it would change the seam treatment of the shipped slate atlas.

**Choices the plan left open.**
- **The `--agent` text** is "owner (Flow pipeline of the media repository, flow/chain_g3.sh)", because the log
  names no person or agent.
- **The evidence is §14**, because Amendment 8 took §13.

**Tests the hand-in needed.**
- `media_tests.rs`: the strict audit of the shipped bundle now passes the plates block, the routes and the declared
  media repository, as `audit-media` does. Without the repository, a g3 record's `media` cannot be judged well
  formed.
- `crates/client/tests/data/flipbook_coverage.ron` gains `colossus_mech`, its first flipbook.
- `smog_golden_tests.rs`: the four system goldens are re-recorded, because the app they run reads the real atlases.
  The proof is the same as for the Veo batches: with `assets/textures` put back to `bbf195de`, all 19 tests passed
  on the old values.
- `matte_v2_tests.rs` (orchestrator's decision note, 2026-12-14): T-1 bakes only the hard units' states that have
  no media reference, and T-2 to T-8 exempt plated states from the opacity check. Each asserts that its scope is not
  empty. WP-X still deletes the file.

### A7.14 As built: WP-H4a follow-up, the four held-back identities (2026-12-15, implementation agent)

Evidence §15 has the figures. The media pin is `1f3b91c66206838bc186636049c191862acad5c9`, which adds
`welder_drone_cast`, `sky_bastion_attack` and `vector_interceptor_attack` and regenerates `pulse_bot_idle` and
`pulse_bot_walk`. **The owner waived the visual review (S-4) for this follow-up (2026-12-15)**; no sheets were made.

- **Five hand-in v2 ledger lines**, one per new clip, none refused.
- **Shipped:** `sky_bastion` and `vector_interceptor` (idle, walk, attack), 6 states, 9.48 MB of PNG.
  `audit-media --strict` passes, 34 of 34 required identities.
- **Held back: `welder_drone`** (orchestrator's decision, 2026-12-15). Its four g3 states bake and verify (the
  hovering Idle with a `scale_lock: false` override, §A3.5: fitted growth 0.81 %, departure 0.55 %, limit 0.5 %),
  but `weapon_battle_gpu_tests` finds that its `weld_sparks` impact reads faintly over bright ground once the
  welder's bubble is see-through. Wave 3 Above changes 28 px against the 30 required; with the slate atlas, whose
  opaque dark disc sat behind the spark, it was 59. **The effect data of `weld_sparks` needs a readability decision
  (brighter, larger or a darker core) before the welder's plated atlas can land.** Until then the welder keeps its
  slate atlas, the override is not committed, and `nectar_worker` stays the copy of that slate donor (Amendment 9;
  `placeholders check` passes). The welder's Cast ledger line stays as a genuine hand-in.
- **Still not shipped: `pulse_bot`.** The regenerated ground Idle and Walk are refused by the scale lock as well
  (Idle growth −0.97 %, departure 1.02 %; Walk growth −1.88 %, departure 10.99 %). The unit stands on the ground, so
  the hovering rule does not apply; it is held back with no override, and keeps its slate atlas. Its two new ledger
  lines stay as genuine hand-ins.

### A7.15 As built: WP-H4b, the Cosmic Enclave, `pulse_bot` and `welder_drone` (2026-12-15, implementation agent)

Evidence §16 has the figures. The media pin is `1f3b91c66206838bc186636049c191862acad5c9`.

**What was built, as specified.**
- 74 hand-in v2 ledger lines: every published, non-`damaged` g3 clip of the faction's 31 identities, none refused.
  The `--agent` text is WP-H4a's.
- 28 identities baked from the checkout with `--media-source` and `--plates` and committed: 12 units and all 16
  structures, 66 states, 177.9 MB of PNG. `mothership_carrier` and `saucer_interceptor` replace their slate atlases;
  the other 26 ship their first flipbook. No `media_style.ron` change for the faction.
- **Amendment 9:** `mothership_carrier` and `saucer_interceptor` are placeholder donors, so `placeholders install`
  re-copied five placeholders in the same commit (203.6 MB of PNG with them). `placeholders check` passes.
- `audit-media --strict` passes, with 34 of 34 required identities.
- The review sheets are in `~/scratch/wp-h4b/review/`. The batch waits for the owner's approval.
- `stellar_portal_dome_construct` (§A8.5) passes P-9 at 22 frames (55 to 76). Its sheet shows the clip's frames 48
  to 95 under the atlas rows, so the owner sees the frames §A8.5 names.

**`pulse_bot` ships (owner's decision, 2026-12-15).** The owner chose to "ignore the size-inconsistency of the pulse
bot": the ground-state override that §A7.13 left open. `loops.overrides.pulse_bot` gives Idle and Walk
`scale_lock: false`, with a comment citing the decision. Idle keeps the default cross-fade of 2. Walk takes none,
as the other ground Walks, because a cross-fade of 2 showed a double image of the whole robot at the restart. All
three states ship from the regenerated clips (8.55 MB of PNG). This override is for `pulse_bot` only; it does not
widen §A3.9's hovering-state rule.

**Shipped after the orchestrator's decisions (2026-12-15).**
- **`welder_drone`.** The owner said: "just choose.. it really isn't that important. if it doesn't look good in the
  game, we will simply remake them". The orchestrator chose a **darker core** for `weld_sparks`, because only a dark
  core adds contrast over bright ground. As built, in data only (`effects.ron`, no code path): a first layer, an
  alpha-blended Radial sprite on a new ramp `weld_backing` (near-black, opacity 0.55 to 0.85), size 0.44, under the
  hot point (`sort_bias` −0.10). The hot point, the halo and the sparks are unchanged. `weapon_battle_gpu_tests`
  passes at its unchanged 30 px. The welder ships idle, walk, attack and cast as WP-H4a2 baked them, with the hover
  Idle's `scale_lock: false` (cross-fade 0). `placeholders install` re-copied `nectar_worker`.
- **`psi_grey`.** The orchestrator extended the owner's `pulse_bot` decision to its ground Idle (growth −1.62 %,
  departure 1.78 %): `scale_lock: false`, with the default cross-fade of 2, judged on its sheet. All three states ship.

**Held, then shipped.** `flying_saucer` (Attack) and `grav_harvester` (Cast) published a state with no g3 clip in
the media repository, and the strict audit refuses an atlas without it (`PublishedActionMissing`). They were held
until the media repository's `118c1895` added both clips (below).

**Owner's approval (2026-12-15).** The owner said: "consider all sheets approved. as mentioned I can always
recreate them". That approves this package's review sheets (S-4), and the sheets of later WP-H4 packages in advance.

**Merging `main` at `1429c811` (placeholders-ce, Q0227 (b)).** Main made every Enclave identity without verified
media an interim placeholder. As the list's header and the Swarm plan's D-5 say ("the same commit deletes the
entry"), the merge removes the 26 Enclave entries whose identities this package bakes, and keeps their real atlases,
records and manifests. `flying_saucer` and `grav_harvester` stay placeholders. Per Amendment 9, `placeholders
install` re-copied the eight placeholders whose donors this package re-baked (`grav_harvester` and `ghoul_thrall` on
`welder_drone`; `flying_saucer`, `vampire_bat_fiend` and `spectral_lasher` on `saucer_interceptor`; `soul_lantern`,
`soul_ferry` and `soul_ferry_shroud` on `mothership_carrier`). The list holds 84 placeholders.

**`flying_saucer` and `grav_harvester` (2026-12-15, after the merge).** The media repository's commit `118c1895`
added the two missing clips (`flying_saucer_attack`, `grav_harvester_cast`). Both identities are handed in whole,
every state baked with the default seam treatment; the scale lock refused none, so neither takes a `loops`
override. Their `media` references use `118c1895`; every earlier reference stays at `1f3b91c6`. Their entries leave
`interim_placeholders.ron` in the commit that installs their atlases, and with them the Enclave's grant (Q0227 (b)),
which lists nothing more. No placeholder uses either as a donor. The list holds 82 placeholders.

**Tests the hand-in needed.**
- `crates/client/tests/data/flipbook_coverage.ron` gains the 26 new flipbooks.
- `smog_golden_tests.rs`: the four system goldens are re-recorded. With `assets/textures` put back to `220cb88e`,
  all 19 tests passed on the old values.
- `plates_tests.rs` (test-only commit): `Work` picked `pulse_bot` by being the first armed mobile unit and declared
  its own Idle override, which `pulse_bot`'s new entry overrode. It now picks the first such unit with no `loops`
  override.
- `veo_reliability_tests.rs` (test-only commit): it named `pulse_bot`, and the new override's `pin_end` survived the
  tests' unpinning of the style's states. It now picks its unit by the same property.
- `provenance_tests.rs` `committed_records_without_framing_load_as_centre_crops`: `pulse_bot`'s slate record was the
  bundle's last format-1 record without framing, so the test had no subject. Orchestrator's decision (2026-12-15):
  that record is kept byte for byte as a test fixture, so the compatibility test keeps a real input.
- `stance_gpu_tests.rs` (test-only commit): its clipless burrower stood in as `pulse_bot`, whose see-through atlas
  changes only the pixels the robot draws (228) where the slate disc filled the bubble. It now picks a stand-in with
  an opaque atlas; the 35 % share is unchanged.

### A7.16 As built: WP-H4c, the Nocturne Coven (2026-12-15, implementation agent)

Evidence §17 has the figures. The media pin is `1f3b91c66206838bc186636049c191862acad5c9`.

**What was built, as specified.**
- 77 hand-in v2 ledger lines: every non-`damaged` g3 clip of the faction's 43 identities in the media repository,
  none refused. The `--agent` text is WP-H4a's.
- 30 identities baked from the checkout with `--media-source` and `--plates` and committed: 13 units and 17 of the
  19 structures, 70 states, 196.3 MB of PNG in one commit. Each is the identity's first real atlas.
- `audit-media --strict` passes, with 34 of 34 required identities; all 30 new atlases audit `Verified`.
- **The owner's approval.** The owner said on 2026-12-15: "consider all sheets approved. as mentioned I can always
  recreate them" (§A7.15). So this package had no review stop. The sheets are in `~/scratch/wp-h4c/review/`, one PNG
  per identity under `states/`, with `items.json`.

**Scale-lock overrides (owner's decision, 2026-12-15, extended by the orchestrator).** The default scale lock
refused the seam repair of 12 states of 10 shipped units. The owner chose to "ignore the size-inconsistency" of
`pulse_bot` (§A7.15), and the orchestrator extended that decision to every scale-lock seam refusal of the WP-H4
packages. `loops.overrides` gives each refused state `scale_lock: false`, with a comment citing the decision and
every figure: the Idles of `crypt_stalker`, `dread_nosferatu`, `necro_acolyte`, `spectral_lasher` and
`blood_batling`, and the Walks of `blighted_bloater`, `blood_spitter`, `vampire_bat_fiend`, `abomination_behemoth`,
`vampire_matriarch`, `spectral_lasher` and `blood_batling`. The cross-fade was chosen from the sheets:
- the ground Walks take none, as the Swarm twins' Walks (a cross-fade doubles the legs at the restart);
- `vampire_bat_fiend`'s Walk takes none either, because a cross-fade of 2 showed a double image of its whole body;
- the other states keep the default of 2: their body stays single, and only an arm or the wings blend.

**Placeholder retirement.** Main's `1429c811` made every Coven identity an interim placeholder (Q0227 (b)). As the
list's header and the Swarm plan's D-5 prescribe, the hand-in commit deletes the 30 shipped identities' entries from
`interim_placeholders.ron`; the bake wrote each identity's real atlas, record and manifest over the placeholder's
copy. No Coven identity is a donor, so Amendment 9's `placeholders install` had nothing to re-copy. `placeholders
check` passes with 80 placeholders.

**Not shipped (an identity ships whole); each keeps its placeholder.**
- `ghoul_thrall` publishes Cast, and `dread_gargoyle` and `grave_burrower` publish Attack, with no g3 clip for that
  state in the media repository. The strict audit refuses an atlas without it (`PublishedActionMissing`). Their
  other states would also need overrides: the scale lock refuses `ghoul_thrall`'s Walk (growth −1.34 %, departure
  8.23 %), `dread_gargoyle`'s Idle (5.80 %, 8.58 %) and `grave_burrower`'s Walk (−0.53 %, 1.04 %).
- Ten identities have no g3 clip at all: `soul_ferry`, `crypt_grub`, `burial_shroud`, the five shrouds
  (`blighted_bloater_shroud`, `necro_mortar_shroud`, `grave_burrower_shroud`, `dread_nosferatu_shroud`,
  `soul_ferry_shroud`) and the structures `grave_cairn` and `shadow_maw`.
- Their ledger lines stay as genuine hand-ins.

**Tests the hand-in needed.** None changed. The flipbook coverage list already named every Coven identity (the
placeholders' flipbooks), and the four smog system goldens do not move: `smog_golden_tests` passes 19 of 19 on the
new atlases with `main`'s values.

**Merging `main` at `7ee0f855` (WP-H4b and the hellbat-archon-battlecruiser merge).** A format-4 record names its
clip's hand-in by `ledger_line`. The ledger is append-only, so the merge keeps `main`'s 76 new lines first and this
package's 77 after them, and every Coven line moved by 76. With the old numbers the strict audit read the 30 atlases
as `LegacyUnverified` ("it recorded another clip"). The 30 identities were therefore baked again on the merged tree
with the same command, clips and plate sets. Atlases and manifests came out byte for byte the same; the records
changed only in `ledger_line`. The 30 entries stay off the placeholder list, and main's grants (Q0224 (b) among
them) are kept. Per Amendment 9 `placeholders install` re-ran and found every one of the 55 placeholders already a
copy of its donor (main's merge of WP-H4b had re-copied the Coven placeholders of re-baked donors).

### A7.17 As built: WP-H4d, the Sylvan Swarm (2026-12-15, implementation agent)

Evidence §18 has the figures. The media pin is `118c18950ca4da54edf50d5d0dbf0cbca133fa41`.

**What was built, as specified.**
- 87 hand-in v2 ledger lines: every non-`damaged` g3 clip of the faction's 43 identities in the media repository,
  none refused. The `--agent` text is WP-H4a's.
- 36 identities baked from the checkout with `--media-source` and `--plates` and committed: 19 units and the 17
  structures with clips, 78 states, 173.7 MB of atlas PNG. 33 were interim placeholders and ship their first real
  atlas; `brood_mite` and `spore_matriarch` replace format-1 Veo atlases, and `rhino_beetle` its legacy slate atlas.
- `audit-media --strict` passes, with 34 of 34 required identities; all 36 new atlases audit `Verified`.
- **The owner's approval.** The owner said on 2026-12-15: "consider all sheets approved. as mentioned I can always
  recreate them" (§A7.15). So this package had no review stop. The sheets are in `~/scratch/wp-h4d/review/`, one PNG
  per identity under `states/`, with `items.json`.

**Scale-lock overrides (owner's decision, 2026-12-15, extended by the orchestrator).** The Swarm's `loops.overrides`
already free its ground Walks and air Idles and Walks (Swarm media plan §5.3). The default scale lock refused four
more states: `rhino_beetle`'s Walk and the Idles of `mortar_stag`, `thorn_viper` and `grove_larva`. Under the owner's
`pulse_bot` decision (§A7.15), which the orchestrator extended to every scale-lock seam refusal of the WP-H4 packages,
each gets `scale_lock: false`, with a comment citing the decision and every figure. `rhino_beetle`'s ground Walk takes
no cross-fade, as every Swarm ground Walk; the three Idles keep the default of 2, because their body stays single at
the restart.

**Framing overrides (a decision of this package, recorded).** `rhino_beetle`, `baneling_cocoon`, `ravager_cocoon`
and `amber_ferry_dome` render as `UnitSphere`, so their g3 clips were centre-cropped, and the crop cut off the
beetle's rear and horn, the cocoons' legs and the ferry's wings in every kept frame. They get
`Letterbox(feather_permille: 30)` in `framing.overrides`, the treatment every Swarm creature before them has (Swarm
media plan D-5) and the remedy of every earlier batch whose subject the crop cut. Re-baked, all four stay whole. No
check changed.

**Placeholder retirement and donors.** As the list's header and the Swarm plan's D-5 prescribe, the hand-in commit
deletes the 33 shipped placeholders' entries from `interim_placeholders.ron`; the bake wrote each identity's real
atlas, record and manifest over the placeholder's copy. Two re-baked identities are donors (`brood_mite`,
`spore_matriarch`), so the same commit re-runs `placeholders install` (Amendment 9), which re-copied the 14
placeholders that show them (five Swarm or Coven placeholders of `spore_matriarch`, nine Coven or Enclave
placeholders of `brood_mite`). `placeholders check` passes with 77 placeholders. Four of the re-copied Coven
placeholders (`crypt_stalker`, `blighted_bloater`, `blood_batling`, `dread_nosferatu`) ship real atlases on
`t3/wp-h4c-handin`, which merges first: there the merge keeps WP-H4c's atlases and list, and `placeholders install`
re-runs on the merged tree.

**Not shipped (an identity ships whole).**
- `nectar_worker` publishes Cast, `sky_leviathan` and `burrow_scorpion` publish Attack, and `amber_ferry_cocoon` and
  `brood_lord_cocoon` publish Walk, with no g3 clip for that state in the media repository. The strict audit refuses
  an atlas without it (`PublishedActionMissing`). `burrow_scorpion`'s Idle would also need an override: the scale
  lock refuses it (growth −0.69 %, departure 0.83 %). `burrow_scorpion` keeps its format-1 Veo atlas, the others
  their placeholders.
- `moss_seedpod_dome` and `tunnel_maw_dome` have no g3 clip at all.
- Their ledger lines stay as genuine hand-ins.

**Tests the hand-in needed.** The four smog system goldens are re-recorded in their own commit: with `assets/` put
back to `1429c811`, all nineteen tests passed on the previous values. The flipbook coverage list already named every
Swarm identity.

**Verification.** `audit-media --strict` 34 of 34; `placeholders check` 77; `tools/media_verify/run --rebake auto
--diff-base 1429c811` 64 of 64 atlases re-baked byte for byte; the hand-in targets, `attack_snapshot_gpu_tests` and
`cargo gate quick` green.

**Merge of `e657c39f` (WP-H4b, WP-H4c on main).** Main's new ledger lines come first, so every Swarm line moved by
153; the 36 identities were baked again on the merged tree with the same clips, plate sets and command, and their
atlases and manifests came out byte for byte the same (the records changed only in `ledger_line`). The four Coven
identities WP-H4c ships keep its atlases, and the Enclave's placeholders main's own state. `placeholders install`
re-copied the seven remaining placeholders of `brood_mite` and `spore_matriarch`; `placeholders check` passes with 22,
`audit-media --strict` with 34 of 34. The smog system goldens moved again and are re-recorded in the merge (evidence
18.7).

### A7.18 As built: WP-H4e, the final hand-in (2026-12-16, implementation agent)

Evidence §19 has the figures. The media pin is `e88bdb60f90431d5db06463fd6a2888b78fb3588`.

**What was built, as specified.**
- 34 new hand-in v2 ledger lines: every non-`damaged` g3 clip of the 22 identities below that the ledger did not yet
  hold. The 16 clips WP-H4c and WP-H4d recorded for these identities before holding them were refused as already
  recorded. The `--agent` text is WP-H4a's.
- 22 identities baked from the checkout with `--media-source` and `--plates` and committed: the Nocturne Coven's last
  13, the Sylvan Swarm's last 7 and the Directorate's `star_dreadnought` and `napalm_brawler`, 50 states, 127.7 MB of
  atlas PNG. 21 were interim placeholders and ship their first real atlas; `burrow_scorpion` replaces its format-1 Veo
  atlas. Every catalog identity but `twin_soul_avatar` now ships a g3 plated atlas: 149 of 150.
- `audit-media --strict` passes, with 34 of 34 required identities; all 22 new atlases audit `Verified`.
- **The owner's approval.** The owner approved the sheets of the WP-H4 packages in advance (§A7.15), so this package had
  no review stop. The sheets are in `~/scratch/wp-h4e/review/`.

**Scale-lock overrides (owner's decision, 2026-12-15, extended by the orchestrator).** The default scale lock refused
eight states: the Idles of `dread_gargoyle`, `blighted_bloater_shroud`, `grave_burrower_shroud`, `soul_ferry_shroud`
and `burrow_scorpion`, and the Walks of `crypt_grub`, `dread_nosferatu_shroud` and `soul_ferry_shroud`. Under the
owner's `pulse_bot` decision (§A7.15), which the orchestrator extended to every scale-lock seam refusal of the WP-H4
packages, each gets `scale_lock: false`, with a comment citing the decision and every figure. `crypt_grub`'s ground
Walk takes no cross-fade; the Idles and the air cocoons' Walks keep the default of 2, because their body stays single
at the restart.

**Cross-fade override (a decision of this package, recorded).** `napalm_brawler`'s Walk passes the scale lock, but the
default cross-fade of 2 showed a double image of the whole walker at the restart. It takes `crossfade_frames: 0` with
the lock kept, as the Directorate's other walkers and `pulse_bot`.

**Framing overrides (a decision of this package, recorded).** `dread_gargoyle`, `grave_burrower`, `soul_ferry`,
`dread_nosferatu_shroud`, `soul_ferry_shroud`, `amber_ferry_cocoon`, `brood_lord_cocoon` and `star_dreadnought` render
as `UnitSphere`, so their g3 clips were centre-cropped, and the crop cut their wide bodies or wings in nearly every
kept frame (§A7.17 foresaw it for the two cocoons). They get `Letterbox(feather_permille: 30)` in `framing.overrides`,
as WP-H4d's four. Re-baked, they stay whole. No check changed.

**Placeholder retirement and donors.** The hand-in commit deletes the 21 shipped placeholders' entries; the Swarm's,
the Coven's and the Directorate's grants are empty and removed, as WP-H4b removed the Enclave's emptied entries. No
re-baked identity is the donor of a remaining placeholder, so `placeholders install` changes nothing; `placeholders
check` passes with one placeholder.

**Not shipped (an identity ships whole).** `twin_soul_avatar` publishes Attack, and no close-range Attack clip passed
in 5 generations. It stays the Enclave's interim placeholder; its Idle and Walk clips and plate sets wait in the media
repository, unimported, for the Attack clip. The two catalog modes keep their Veo mode atlases.

**Tests the hand-in needed.** `placeholder_tests` took their two factions from the shipped list's first two grants and
wanted candidates that ship no atlas; with one grant left and every other identity shipping, they found none. A
test-only commit makes them choose by property from the catalog (a candidate is outside the required set; the
temporary bundle holds only the donors' files), with every assertion unchanged. The smog system goldens did not move,
and the flipbook coverage list already named every identity.

**Verification.** `audit-media --strict` 34 of 34 and 149 `Verified`; `placeholders check` 1; `tools/media_verify/run
--rebake auto --diff-base ac0b6e21` 149 of 149 atlases re-baked byte for byte; the hand-in targets, the client GPU targets of the WP-H4d package round
(`swarm_card_live_tests`, `stance_gpu_tests`, `lab_scene_tests`, `cliff_contact_gpu_tests`) and
`attack_snapshot_gpu_tests`, each run alone with one test thread, and `cargo gate quick` green.

**Merge of `4c95473f` (media-docs on main).** Main gained only documentation; the merge is clean. The `DESIGN.md`
Media coverage row is recounted from this package's tree, and B-378 names the one remaining placeholder.

## Amendment 8 (planning, 2026-12-14): triage of the production refusals

The g3 production run refused nine clips that Amendment 6's rule does not clear: six by P-5 (cut subject, one of them
also by P-6) and three by P-9 (persistent core hole). This amendment looks at each matte, sorts the refusals into
real defects and check misjudgements, and changes P-5 and P-9 so that the two misjudgement families measured here
pass while every real defect, the S-P3 siege hole included, stays refused. Neither change adds a parameter. The
figures were measured for this amendment; the implementation re-measures them with the release baker (§A8.6).

### A8.1 The refusals and the verdicts

**How it was judged.** Each refused set was copied to `~/scratch/refused-triage/sets/<clip>/<id>/` (the batch clears
a clip's staging when it re-runs it) and its clip decoded with `asset_baker decode-frames`. At the flagged frame and
region, `~/scratch/refused-triage/img/` holds, side by side: the source, the alpha, the composite over a dark and over
a light ground, and the counted pixels in red (P-5) or the hole in red on the alpha with frame 0's source beside it
(P-9). Every verdict below was taken on those images, not on the figures alone.

| Clip, staged set (g3 batch, release baker of `6c93c7a2`, algorithm version 4) | Refused by | Verdict | Evidence |
|---|---|---|---|
| `stag_behemoth_attack`, `d2cc8b269170dd9e` | P-5 10 094 ppm, f19 | **misjudgement** (F1) | The counted pixels are 1 to 3 px rims around green sparks and the burst's halo, 4 to 8 px from the silhouette; the sparks themselves are kept. `stag_behemoth_attack_f19_crop.png`, `_f52_strong.png` |
| `welder_drone_attack`, `96d45ae63149301f` | P-5 18 078 ppm, f60; P-6 283 ppm, f21 | **real defect** (P-6); P-5 is F1 | Frames 13 to 33 keep a veil over plain backdrop in the bottom-right corner: at frame 21 the corner's source equals frame 0's (mean sRGB 128/130/129, the backdrop 130/132/132) while its alpha averages 88. Grey smudge on the light composite. `welder_drone_attack_f21_veil.png`; P-5's pixels are spark rims, `_f58_strong.png` |
| `abomination_behemoth_attack`, `a1ebb2487cbc16bd` | P-5 3060 ppm, f63 | **misjudgement** (F1) | Rims of red sparks and of the dark ground cracks. `abomination_behemoth_attack_f63_crop.png` |
| `psi_grey_attack`, `53f2cab86a6f8b93` | P-5 4420 ppm, f16 | **misjudgement** (F1) | Rims of the purple shock ring and the beam's tinted spill between the legs. `psi_grey_attack_f16_crop.png`, `_f16_I.png` |
| `shock_golem_attack`, `7e7498361758f1d2` | P-5 1139 ppm, f57 | **misjudgement** (F1) | Rims of small sparks at the frame's right edge; the lightning and its glow are kept. `shock_golem_attack_f57_crop.png` |
| `dread_gargoyle_walk`, `3c603bfbb239aec0` | P-5 2758 ppm, f16 | **misjudgement** (F1); **the clip is flawed** | The counted pixels are the light-grey speed-line streaks painted into the source's backdrop, where they pass the wings. The gargoyle is whole. The matte keeps the streaks elsewhere at alpha 0.1 to 0.3, visible as grey streaks on the dark composite (`dread_gargoyle_walk_f16_dark_full.png`). That is a content flaw of the clip, not a cut, and not a P-5 matter (§A8.5). |
| `prism_weaver_attack`, `f2d9d1c15ab84ca6` | P-9 30 frames (66 to 95), 691 to 857 px | **real defect**, refused for the right set but the wrong frames | The hole is a gap between the outer ring and the inner rings that shows backdrop: hole pixels at `dbt` median 0.015, and already backdrop in frame 0 (`db0` median 0.023 to 0.026). In frames 0 to 65 the matte keeps that gap **opaque**: 610 backdrop-coloured pixels (`dbt` ≤ 0.03) at alpha ≥ 128 in frame 0, a grey sliver on the dark composite. From frame 66 it opens it. Frames 66 to 95 are right; frames 0 to 65 keep backdrop, and the change pops. `prism_weaver_attack_p9_early.png`, `_p9.png` |
| `shadow_tunnel_construct`, `4ad0e5ec3d3febc3` | P-9 25 frames (16 to 40), 201 to 394 px | **misjudgement** (F2) | The "hole" is a translucent red mist inside the portal. Its alpha is 0.40 to 0.43 (median 102 to 109) against 0.57 to 0.85 in frame 0 (median 146 to 216), and its colour is mist, not backdrop (`dbt` 0.075 to 0.080). Both composites show a smooth mist and no hole. `shadow_tunnel_construct_p9.png` |
| `stellar_portal_dome_construct`, `0ebfb3fef66bd876` | P-9 24 frames (67 to 90), 246 to 537 px | **borderline, accepted** (F2 at its edge) | A faceted glass crystal with a moving inner glow. The matte keeps the upper facets translucent throughout. In frames 67 to 90 a band of the middle facets falls from alpha 255 to 0.43 to 0.47, on colours close to frame 0's (`d0` median 0.015 to 0.017, `dbt` 0.13 to 0.15). That is the S-P3 signature in the source, but over green and dark the crystal reads as glass with its light drained, not as a hole (`stellar_portal_dome_construct_green.png`, `_dark_timeline.png`). It sits exactly on the limit (24 frames). Under §A8.4 it chains 22 frames and passes; the owner's sheet looks at it (§A8.5). |

**The S-P3 siege hole, for comparison** (`016f730bb88f7f7c`, frames 49 to 95): an opaque wall in frame 0, alpha
median 52 to 55 (0.21) in the hole, `d0` below `far_bin`.

### A8.2 Family F1: P-5 counts the faint fringe of kept effects

**Cause, measured** (`~/scratch/refused-triage/tools/`, flat backdrop at the record's `srgb8`; the replay is within
10 % of the baker on these frames, except where noted). P-5′ counts a pixel of the subject's neighbourhood (the
silhouette dilated by `cut_reach_px` 6) when its alpha is 0 and its colour lies farther than `far_bin` from the
backdrop. The silhouette includes every spark, ring and burst the matte keeps. Around each one, the matte's soft ramp
falls to alpha 0 a few pixels out, while the effect's light still tints the backdrop a little farther. On the six
flagged frames:
- the counted pixels lie just beyond `far_bin`: `dbt` median 0.053 to 0.071, p90 0.058 to 0.096;
- they lie 3 to 8 px from the silhouette (p10 3.3 to 4.8, median 5.1 to 6.4), past a ramp of kept soft pixels (alpha
  median 101 at 1 px, 0 by 5 px on the stag);
- they form rims: 28 to 263 components per frame.

So P-5 reads the end of a correct glow ramp as a cut, and an attack with many sparks has a lot of rim.

**What separates a real cut.** In a cut the transparent pixels carry the subject's own colour: their distance to the
backdrop is about that of the silhouette beside them. In a fringe they carry a small part of it: the stag's rims
reach 0.05 to 0.10 against spark cores at 0.3 and more. Read as compositing, a pixel's colour against the backdrop
and against the subject next to it *implies* an alpha. A cut pixel implies about 1, a fringe pixel 0.2 or so.

**Rules tried** (worst frame, ppm of the neighbourhood, on the refusals; limit 1000):

| Rule: a transparent far pixel counts when also | Gargoyle | Abomination | Psi | Shock | Stag | Welder |
|---|---|---|---|---|---|---|
| nothing (today) | 2612 | 3359 | 3967 | 1652 | 8163 | 16 593 |
| weighted by `min(1, (dbt − far)/far)` | 406 | 333 | 461 | 132 | 2284 | 9549 |
| `dbt > 2·far` | 0 | 0 | 0 | 18 | 244 | 4439 |
| its component of transparent far pixels holds a 13-px square (thickness) | 1296 | 1180 | 1030 | 0 | 3659 | 11 565 |
| **I: implied alpha ≥ `silhouette_alpha`/255** | **77** | **293** | **195** | **13** | **235** | **830** |

- Thresholds on `dbt` alone fail: the welder's cyan rims and the stag's burst rims are bright (above 0.1), and a
  lower-contrast real cut (the siege wall reads 0.073 to 0.087) would vanish with them.
- Thickness fails: a dropped glow haze is a wide region joined to the rims.
- Silhouette components above a size, and contact with the silhouette within 2 or 3 px, were tried too. The first
  fails because bursts join the body. The second fails because a soft-edged real cut reaches alpha 0 about 3 px out,
  where the fringe starts.

### A8.3 The P-5 rule: a cut pixel must imply the silhouette's alpha

**P-5″, cut subject.** A pixel of the subject's neighbourhood counts as cut when all three hold:
1. its alpha is 0 (as today);
2. its binned distance to the backdrop `b` exceeds `far_bin` (as today);
3. **new:** `b · 255 ≥ silhouette_alpha · s`. Here `s` is the binned distance to the backdrop of the **nearest
   silhouette pixel**: nearest by squared Euclidean distance within the pixel's `(2·cut_reach_px + 1)²` window, ties
   to the first in row-major order of the window. One always exists, because the neighbourhood is the silhouette
   dilated by that square. The binned distance is P-5's own (`pixel_bin`: the canonical decode against the fitted
   backdrop at that pixel).

Condition 3 reads: the pixel's colour carries at least the silhouette's share (128/255) of the subject's contrast
beside it, so the alpha its colour implies is at least the silhouette threshold. It is integer arithmetic on bins,
so it is deterministic. It uses `silhouette_alpha` and `cut_reach_px`, and **adds no parameter**.

- The share stays over all pixels of the neighbourhood, and the worst frame counts, as in §A3.6.
- **Monotone:** condition 3 only removes pixels, so no figure grows and every set accepted today stays accepted.
- **Where it is conservative.** A silhouette pixel on a soft edge has less contrast than the subject's interior, so a
  cut pixel compared with it implies more alpha and is counted more readily.

**Margins** (64 sets: the 9 refusals, the siege set, Amendment 6's two sets, the smoke set, the 12 v4 sets, all 37
accepted g3 `*_attack` sets, and the accepted walks with the highest P-5 or P-9 figures. Table in
`~/scratch/refused-triage/summary.md`, one JSON line per set in `results2.jsonl`):
- **Correct mattes pass.** F1's five refusals fall to 13 to 293 ppm. The worst accepted set is `rhino_beetle_attack`
  at 324: the flat-backdrop replay gives it 7197 against the baker's 851, so its fitted surface matters, and the
  baker will measure it lower still. Then come `sonic_bat_walk` at 116 and the v4 sets at no more than 26. The limit
  1000 leaves **3.1 times** the worst correct set (was below 1 for these clips).
- **The welder** keeps 830 ppm (1.2 times below the limit). It stays refused by P-6, its real defect.
- **Real cuts stay refused.** Each set was cut synthetically, with the alpha softened at the edge
  (`α·(1 − blur_σ=1(mask))`), and only the cut's own pixels were counted (within 6 px of the mask):
  - a 60×60 hole in the frame-0 body's middle (N3) is refused on **66 of 66** sets both today and under P-5″. Rule I
    keeps 0.80 to 1.00 of today's figure (median 0.94), and its smallest figure is 1220 (`mothership_carrier_attack`;
    today 1416);
  - the outer 40 columns of the subject's right side (N2, a limb tip) are refused on 58 of 66 today and 57 under P-5″.
    The one that slips is `abomination_behemoth_idle` (1010 to 849); the ratio is 0.64 to 1.00 (median 0.92);
  - a 30×30 hole (N1) is borderline already today (refused on 49 of 66, at 594 to 2391). Under P-5″ it is refused on
    45; the four that slip went from 1014 to 1097 to 937 to 976.

  So P-5″ keeps about 92 % of today's sensitivity to a cut and removes 90 % or more of the fringe. A single-frame cut
  near the limit can slip by about 10 %. A persistent one is P-9's (the siege hole is unaffected, §A8.4).

### A8.4 Family F2 and the P-9 rule: the core is frame 0's opaque subject

**Cause.** A5.2's core is frame 0's *silhouette* (alpha ≥ 128) eroded by 8. A translucent effect that frame 0 holds
at alpha 0.57 to 0.85, such as the portal's mist, is in the silhouette, and a broad one survives the erosion. When
the mist thins to 0.40, the alpha crosses 128 and the core shows a "hole" that is a thinner mist.

**The rule.** The **core is frame 0's opaque pixels, alpha ≥ `opaque_alpha` (254), eroded by `core_erode_px`**, in
place of its silhouette. Everything else of A5.2 and A6.3 stays: holes, enclosure on the silhouette, revealed pixels,
chaining and limits.
- `opaque_alpha` already means "the matte says this pixel is solid subject" (the colour stage keeps its decoded
  colour), which is what A5.2 calls the solid core. **No new parameter.**
- **Monotone:** the new core lies inside the old one, so no chain can grow.

**Rules tried.** Two more were measured and set aside:
- **A hole size weighted by `(128 − α)/128`.** It clears the mist, but weighs the siege hole at 312 to 351 instead of
  572 to 631 (1.56 times the size limit).
- **The same core with frame 0 opaque checked per pixel** (old core ∩ alpha ≥ 254). Its figures equal the chosen
  rule's on every set measured; the chosen rule is the simpler statement.

**Margins** (same 64 sets):

| Set | P-9 today | Opaque core |
|---|---|---|
| `shadow_tunnel_construct` | 25 frames, 201 to 394 px, refused | **none** |
| `stellar_portal_dome_construct` | 24 frames, 246 to 537 px, refused | 22 frames, 260 to 317 px, passes |
| `prism_weaver_attack` (real defect) | 30 frames, 691 to 857 px | **30 frames, 691 to 857 px, refused** |
| canonical `siege_workshop_idle` (S-P3) | 47 frames, 572 to 631 px | **47 frames, 572 to 631 px, refused** (1.96 times in frames, 2.86 times in size, as before) |
| `shock_golem_attack`, `brood_mite_walk` | 15, 14 frames | none, none |
| longest accepted (`grav_harvester_attack`, revealed gaps in a gem ring, inspected) | 23 frames | 23 frames |

The stellar crystal passes by 2 frames only. Its source has the S-P3 signature, and only the eroded opaque core
moves it below the limit. It is therefore on the owner's sheet (§A8.5) rather than called clean.

### A8.5 Clips to regenerate, and what the owner's sheet sees

The tool and its input are unchanged, so a re-run of the batch reproduces a refused set. A defective matte is
therefore fixed by a **new clip**, not by re-running.

| Clip | Action | What is wrong |
|---|---|---|
| `welder_drone_attack` | **regenerate** | The matte keeps a veil of plain backdrop in the bottom-right corner, frames 13 to 33, alpha up to about 0.35 (P-6 283 ppm at frame 21, x 1247 to 1279, y 684 to 719). The burst's cyan haze and hundreds of sparks in the same corner make it hard to matte. The new clip should keep the sparks off the frame's lower edge. |
| `prism_weaver_attack` | **regenerate** | Frames 0 to 65 keep the backdrop gap between the outer and inner rings opaque (about 610 px of grey at frame 0); frame 66 opens it. The seed's frame-0 alpha filled an enclosed backdrop gap, which no check measures directly (§A8.8). |
| `dread_gargoyle_walk` | **regenerate** (default; the sheet may keep it) | The matte is right, but the clip paints light-grey speed lines into its backdrop. The matte keeps them as translucent grey streaks (alpha 0.1 to 0.3) that show on a dark ground. Under P-5″ the set would pass (77 ppm). So the batch must not accept it silently: mark the clip for regeneration before the re-run, or put it on the sheet. |
| `stellar_portal_dome_construct` | accept under §A8.4; **the sheet looks at frames 60 to 95** | Passes at 22 frames. The middle facets turn translucent for frames 67 to 90 on unchanged colours. |
| `stag_behemoth_attack`, `abomination_behemoth_attack`, `psi_grey_attack`, `shock_golem_attack`, `shadow_tunnel_construct` | none: the batch re-mattes them with the new baker | Correct mattes, refused by F1 or F2. |

### A8.6 Implementation

One package, one implementation agent. It touches the following, and changes no tool and no record field:
- `crates/asset_baker/src/plates/checks.rs` and `checks/core_hole.rs`;
- `PLATES_ALGORITHM_VERSION` in `plates.rs`;
- the comments in `assets/catalog/media_style.ron`;
- the tests;
- evidence §13 in `docs/evidence/2026-12-09-grey-pilot-matting.md`.

**P-5″ in `checks.rs`.**
- `CheckAccumulator::cut_subject` gains `rgb: &[u8]` and `backdrop: &Backdrop`, already at hand in `add_frame`.
- For each candidate (neighbourhood, alpha 0, `bins[i] > far_bin`), a private `nearest_silhouette(silhouette, size,
  (x, y), reach) -> usize` searches Chebyshev rings `d = 1..=reach` around the pixel.
  - When the first silhouette pixel turns up at ring `d0`, it keeps searching through ring
    `min(reach, ceil(d0·√2))`, computed in integers as the smallest `d` with `d² ≥ 2·d0²`. Every pixel at Euclidean
    distance `d0` or less lies within that ring.
  - It returns the pixel of least `dx² + dy²`, ties to the first in row-major order of the window.
- The pixel counts when `u64::from(bins[i]) * 255 >= u64::from(spec.silhouette_alpha) * s as u64`, with
  `s = pixel_bin(rgb, j, (xj, yj), backdrop)`. Compute `s` on demand: `bins` is `NOT_MEASURED` inside the silhouette.
- Cost: the candidates are the few thousand rim pixels of a frame, and the ring search stops early, so no lookup
  table and no `PERFORMANCE RATIONALE` are needed.
  - In the worst case a frame transparent around a whole subject costs ring searches of at most 169 pixels for each
    of some 10⁵ candidates: well below the frame's three decodes.
  - The implementer times the slowest of the 64 sets' `plates verify`, against today's, and reports it.
- The module doc's P-5 line and `cut_subject`'s doc state the third condition and why (A8.2's fringe).
- The doc comment of `cut_reach_px` in `PlatesSpec` notes that it also bounds the nearest-silhouette search.

**P-9 in `core_hole.rs`.**
- `CoreFrame` gains `opaque: &'a [bool]`, documented as alpha ≥ `opaque_alpha` and read on frame 0 only.
- `CoreHoleTracker::add_frame` builds the core as `erode(frame.opaque, size, spec.core_erode_px)`.
- `checks.rs` builds `opaque` from `alpha` and `spec.opaque_alpha` beside `silhouette`.
- The module doc's **Core** definition becomes "frame 0's opaque pixels (alpha ≥ `opaque_alpha`) eroded by
  `core_erode_px`". It adds the reason (the portal mist of A8.4) and the monotonicity against Amendment 6.

**Version and data.**
- `PLATES_ALGORITHM_VERSION` becomes **5** ("Version 5: P-5 counts a cut pixel only when its colour implies the
  silhouette's alpha; P-9's core is frame 0's opaque subject (Amendment 8)").
- As for versions 3 and 4, plated atlases re-bake and re-record. Re-record any pinned `params_sha256` or provenance
  text in the same commit.
- `media_style.ron` keeps every value. Its P-5 and P-9 comments are rewritten with the figures of §A8.7.
- `accepted_tools` does not change.

**Unit tests** (`checks.rs`, on the `Scene` helpers):
- **U-R1, a spark's fringe passes:**
  - a 5×5 spark `[255, 240, 180]` at alpha 255, 200 px right of the subject;
  - around it a ring 2 to 6 px out at alpha 0, whose colour is 20 % spark and 80 % backdrop (above `far_bin`, below
    half the spark's contrast). Assert that it is above `far_bin`, so today's rule would count it.
  - `cut_subject_ppm` is 0, and the ring is reported in `far_transparent_ppm`.
- **U-R2, the boundary is exact:** a transparent pixel beside the subject, with its bin set so that
  `b·255 = 128·s`, counts; at `b·255 = 128·s − 1` it does not. Build it from two hand-picked colours whose bins are
  asserted first.
- **U-R3, the nearest pixel is chosen deterministically:** two silhouette pixels of different contrast at equal
  Euclidean distance; the earlier one in row-major order decides. The horizontally flipped scene (U-Q2's helper) gives
  the same figure when the two pixels are equal, and the documented asymmetric one when they are not.
- **U-Q1** keeps its figures: the 30×30 `hole()` carries the subject's own colour, so it implies alpha 1 and is still
  refused with the same region.

**Unit tests** (`core_hole.rs`): `track` gains an `opaque` mask, by default equal to the silhouette.
- **U-H14, a thinning translucent region is no hole:** frame 0's silhouette is solid, but a 40×40 square has alpha
  200, so it is silhouette and not opaque. Frames 1 to 39 put it below the silhouette. `longest()` is `None`.
- **U-H15, the control:** the same square opaque in frame 0. Refused, frames 1 to 39, with the hole of the core's
  eroded square.
- U-H1 to U-H13 keep their figures.

**Integration tests** (`plates_tests.rs`):
- **T-R1, a halo the matte drops passes P-5 in a real clip.**
  - In frames 30 to 39 of the fixture, paint into the clip a 5×5 spark 40 px right of the subject's frame-0 bounding
    box, plus a 4-px halo at 20 % spark and 80 % backdrop colour (the record's `srgb8`).
  - Set the plates to 255 on the spark and 0 on the halo.
  - Encode with `encode_lossless` and rehash with `rehashed_set(.., Some(&clip))`.
  - `cut_subject_ppm ≤ max_cut_subject_ppm`, and `far_transparent_ppm` is above the fixture's.
- **T-R2, the control:** the same, with the halo painted in the spark's full colour. Refused by P-5 at a frame from
  30 to 39, the region within the halo's box.
- **T-H3, a translucent frame-0 region passes P-9.** In the fixture's plates (the clip unchanged, `rehashed_set(..,
  None)`), give the square of T-H1 alpha 200 in every frame and alpha 100 in frames 30 to 69. `core_hole` is `None`.
  T-H1 keeps its figures.

### A8.7 Verification and stop rules

The implementer runs this branch's release baker, `plates verify --report-only`, on:
- the 9 refused sets in `~/scratch/refused-triage/sets/` with their clips in `~/scratch/video-qa/videos_g3/`;
- the canonical siege set and Amendment 6's two sets;
- the smoke set and the 12 v4 sets (commands in `~/scratch/matting-env/runs/corehole/cmds.sh`);
- the 37 accepted g3 `*_attack` sets, `rhino_beetle_attack`, `sonic_bat_walk`, `grav_harvester_walk`,
  `vampire_bat_fiend_walk` and `grav_harvester_attack` under `~/scratch/media-plates/g3/`.

The list is `~/scratch/refused-triage/evalsets.txt`. Expected verdicts:
- stag, abomination, psi, shock, gargoyle walk and shadow tunnel pass;
- the stellar crystal passes at about 22 frames;
- the welder is refused by P-6 only;
- prism weaver is refused by P-9, 30 frames;
- the siege set is refused, 47 frames, 49 to 95;
- no accepted set's P-5 or P-9 figure grows.

The figures go into evidence §13 (laid out as §12) and the `media_style.ron` comments. The baker's fitted backdrop
moves the replay's P-5 figures; `rhino_beetle_attack` is the known case.

**Stop and report** if:
- the siege set or prism weaver passes;
- any of the five F1 sets is still refused by P-5;
- shadow tunnel is still refused by P-9;
- any accepted figure grows (monotonicity broken);
- T-R2 or U-H15 passes;
- the slowest `plates verify` takes more than 1.5 times today's.

**Afterwards.** Rebuild `~/scratch/matting-env/bin/asset_baker` from the landed tree, after the batch that is running
has finished, never during it. Mark the three clips of §A8.5 for regeneration so the batch does not re-matte them.
The batch then re-mattes the remaining refused clips.

**Scripts** (`~/scratch/refused-triage/tools/`):
- `panel.py` and `p9panel.py` draw the images;
- `measure2.py` replays P-5 (today and I, with the N1, N2 and N3 negatives) and P-9 (today and the opaque core) for
  one set;
- `run_eval.sh` runs the list;
- `summarize.py` writes `summary.md`;
- `implied.py`, `holefeat.py` and `p9core.py` are the single-frame probes used above.

### A8.8 Out of scope, recorded

- **Opaque kept backdrop inside the subject** (prism weaver, frames 0 to 65). P-6 looks only below the silhouette,
  and P-9 only at holes, so no check measures backdrop-coloured pixels at alpha ≥ 128 that are enclosed by the
  subject. That would be a new check, P-10, with its own measurements; the sheet catches it meanwhile. The prism clip
  was refused here only because the matte corrected itself later.
- **Content flaws of a clip** (speed lines in the backdrop) are judged by the owner's sheet, not by P-5 or P-6.
- **P-5's sensitivity to small single-frame cuts.** Already today a soft-edged 30×30 hole in a large subject measures
  near the limit (594 to 2391 ppm), because the share is over the whole neighbourhood. Rule I lowers it by about
  5 % (median). Making P-5 a per-component figure would be a separate change.
- **Translucent subjects, glass and crystal.** A matte that varies a glass's opacity on unchanged colours has the
  S-P3 signature. The opaque core clears the stellar crystal only narrowly. A further case of this kind goes to the
  sheet and, if it is correct, reopens this amendment with its figures.

## Amendment 9 (pointer, 2026-12-15): interim Swarm placeholders hand over to WP-H4

Filed by plan [`2026-12-15-swarm-playable`](2026-12-15-swarm-playable.md) WP8 (its §10 and D-5), so the media
packages here keep the Swarm's interim placeholders exact. It changes no rule of this plan.

- **Every WP-H4 package that re-bakes a donor** (an identity named as `donor` in `assets/media/interim_placeholders.ron`)
  re-runs `asset_baker placeholders install --ledger docs/evidence/veo/ledger.jsonl` in the same commit, so each listed
  placeholder stays a byte copy of its donor; `audit-media --strict` refuses a changed donor
  (`PlaceholderDonorChanged`) until it does.
- **WP-H4d deletes the list entry of each Swarm identity it bakes**, with that identity's placeholder files, in the
  commit that adds its own atlas; the loader refuses an entry whose slug has a real atlas. B-378 closes when the list is
  empty.

## Amendment 10 (owner decision, 2026-12-16): unit keyframes on the API path use Nano Banana 3

The owner decided on 2026-12-16, on the media pipeline guide's comparison of Flow and the API: "then it should be
stated, that the Api should also use banana 3". It is a documented requirement and a known gap, not work of any
package here; it changes no rule of this plan for the Flow path.

- **The requirement.** An API path that makes unit keyframes (idle and state keyframes) uses the same image model as
  Flow: Nano Banana 3, which the media repository's `flow/kf_g3.py` and `flow/kf_states.py` use.
- **Until it exists, keyframes come from Flow only.** `asset_baker generate-pin` makes idle start pictures with
  `gemini-nano-banana-2.1` by default, and the image models priced in `assets/media/veo_budget.ron` are
  `gemini-nano-banana-2.1` and `gemini-3.1-flash-image`, used for effects. Neither is acceptable for unit
  keyframes. No `asset_baker` command makes state keyframes.
- **The model id.** This amendment names the model, not a Vertex AI model id. Whoever builds the API keyframe path
  checks the exact id of Nano Banana 3 against Google's model list at that time.
- Plan [`2026-12-16-neutral-images-with-alpha`](2026-12-16-neutral-images-with-alpha.md) Amendment 1 plans an API
  call of Nano Banana 3 for neutral map objects (WP-G0 compares it with Flow first); it makes no unit keyframes.
- The guide [`docs/guides/media-pipeline.md`](../guides/media-pipeline.md) §5.3 states the gap.
