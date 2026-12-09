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
