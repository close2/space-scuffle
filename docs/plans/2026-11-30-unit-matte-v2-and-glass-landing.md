# Blueprint: Unit Matte v2 on a Declared Key Colour, and Landing the Raised Bubble and Soap-Film Glass

The owner's decision (chat, 2026-11-29, binding): the bubble look of branch
`origin/feat/raised-bubble-mist-pillar-rebased` lands: natural soap-film glass over unit atlases whose backdrop is
matted away. To make the matte sound:

- The owner **re-creates every unit video on one flat background colour** (or nearly one), with an outside
  generator at no cost to the project. Videos whose backgrounds are unsuitable are already being redone.
- We **improve the background-removal (matte) algorithm in one of the next rounds**. Where it still fails on a clip,
  the owner re-creates that video.
- The units must be clearly visible.

This plan turns that into:

- a background specification (one key colour chosen from measured unit colours),
- a matte algorithm v2 in `asset_baker` keyed on that declared colour, which refuses loudly when a clip cannot be
  keyed,
- tests that would have caught the failures of the review
  `docs/reviews/2026-11-29-raised-bubble-mist-pillar-review.md` (branch `bubble-review-doc`, `4b6e9c93`; findings
  F-1 to F-16),
- the landing order of the branch's salvage,
- a repository-size policy for atlases.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-11-30 against `main` at
`e6757e5e`. It covers presentation and baking only. No simulation crate, golden, checksum or catalog gameplay value
changes. Measurements were made on this server (ffmpeg `7.1.5-0+deb13u1`); the scripts and raw output are in
`~/scratch/matte-v2-plan/{scripts,data}/`.

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows each merge.
- Question numbers are the next free ones at filing. Today the highest is Q0155, and §11 gives the order.

---

## Contents

1. [What exists today](#1-what-exists-today)
2. [Requirements and charter mapping](#2-requirements-and-charter-mapping)
3. [The background specification](#3-the-background-specification)
4. [Survey: how to pull a matte, and the choice](#4-survey-how-to-pull-a-matte-and-the-choice)
5. [Design decisions: matte v2](#5-design-decisions-matte-v2)
6. [Tests](#6-tests)
7. [Landing order of the branch's salvage](#7-landing-order-of-the-branchs-salvage)
8. [Repository size](#8-repository-size)
9. [Work packages](#9-work-packages)
10. [Stop rules](#10-stop-rules)
11. [Owner questions and numbering](#11-owner-questions-and-numbering)
12. [Addendum for the Veo request documents (draft)](#12-addendum-for-the-veo-request-documents-draft)
13. [Out of scope and recorded decisions](#13-out-of-scope-and-recorded-decisions)
14. [Risks](#14-risks)

---

## 1. What exists today

**Clips.** `assets/videos/` holds 102 clips for 39 atlases (140.3 MB in the tree). `ffprobe` on all 102 gives
H.264, 1280×720, `yuv420p`, 24/1 fps. 74 of them are tagged `tv` range, `smpte170m` matrix, `bt709` primaries, and
28 are untagged. The branch did not change any clip (`git diff origin/main origin/feat/… -- assets/videos` is
empty), so "the branch's clips" and `main`'s are the same files.

**The backdrop prompt is not what came back.** `media_style.ron` asks for "plain flat uniform dark slate-indigo
studio backdrop (#0B101B)". The median border colour of six frames per clip, measured on 320×180 frames, was never
`#0B101B`. It ranges from `#1B212A` to `#3E3D59`, and 44 of 612 sampled frames are pure black (`pulse_bot`,
`rhino_beetle`, `psi_grey`, the `foundry_core_dome` walk). A generator treats a hex value as a hint, so the bake
must **measure** the key and check it against the declared one. It must never trust the declared one.

**Uniformity decides the outcome.** OKLab distance of the 16-pixel border band (native 1280×720, one frame) to its
median:

| Clip | p50 | p99 | Review verdict on its branch atlas |
|---|---:|---:|---|
| `welder_drone_idle` | 0.000 | 0.008 | acceptable |
| `specter_android_idle` | 0.004 | 0.013 | acceptable |
| `brood_mite_walk` | 0.003 | 0.027 | skeletal |
| `cloak_gunship_idle` | 0.022 | 0.072 | almost fully transparent |
| `shock_golem_idle` | 0.029 | 0.079 | hollowed torso |
| `pulse_bot_idle` | 0.000 | 0.082 | armour cut away |
| `sky_bastion_idle` | 0.034 | 0.102 | skeletal |
| `napalm_wheeler_walk` | 0.025 | 0.164 | skeletal, floor glow kept |
| `rhino_beetle_idle` | 0.018 | 0.239 | left unmatted |
| `fusion_reactor_dome_idle` | 0.005 | 0.280 | skeletal |

The clean clips have a border p99 ≤ 0.03. The failing ones carry vignettes, gradients or floor glows (p99 0.07 to
0.30). `brood_mite` is clean, yet it failed, most likely through the second cause: dark chitin close to a dark backdrop
(inferred from its atlas, not measured per pixel). **No algorithm can separate a dark unit from a dark backdrop by colour.** The branch's matte tried
it by topology (grow from the edges through backdrop-like pixels), and that is F-1: every dark plate touching the
silhouette edge was classed as background.

**The pipeline.** `ffmpeg_importer::extract_clip_frames` runs `ffmpeg -i clip -vf <crop/scale/fps> frame_%05d.png`.
The crop, scale (swscale, bicubic) and fps selection run inside FFmpeg, so the decoded RGB bytes depend on the FFmpeg
build. The branch's atlases came from `n9.1`. A re-bake here on `7.1.5` matched the outcomes, but alpha flipped
fully at isolated boundary pixels (F-10). The branch's `matte.rs` also uses `powf` for sRGB conversion (F-13).

**Atlases.** The 39 top-level unit atlases on `main` are 236.0 MB of PNG blobs, and the branch's are 257.1 MB. Each
is a 512-pixel-wide vertical RGBA strip (`pulse_bot.png` is 512×15360). `.git` packs are 1.10 GiB, and history
already holds 63 atlas blobs (302.7 MB on disk). The branch's re-bake adds 216.9 MB (review §3).

---

## 2. Requirements and charter mapping

| Requirement | Charter | Where |
|---|---|---|
| Matte pulled from the real clips; no runtime key; no faked or hand-painted alpha | §1.2 | D-3 to D-8 |
| A clip that cannot be keyed fails loudly with a typed error and is regenerated, never patched | §1.2, C14 | D-9 |
| Key colour, tolerances and per-clip declarations are data, not Rust constants | §1.1, §3.3, C5, C6 | D-2 |
| Bit-identical output on every host, whatever the FFmpeg build | §1.1 ("do it right"), F-10, F-13 | D-1, D-10 |
| Tests that catch edge-connected holes and interior holes on every atlas | §1.2, §4, C15 | §6 |
| No simulation change | §3.1 | every WP |
| Functions ≤ 100 lines, module docs, `PERFORMANCE RATIONALE` | §2 | every WP |
| Plan first; question file for the owner's shadow decision | §6, §8 | §11 |

---

## 3. The background specification

### 3.1 Method

For every one of the 102 clips, six evenly spaced frames were decoded with nearest-neighbour scaling to 320×180
(no blending, so every pixel is a real clip colour). A pixel counts as a **unit pixel** if its OKLab distance to
that frame's median border colour is above 0.06, which drops the backdrop. It also drops very dark unit pixels, but
every candidate key below is at least 0.43 from any dark colour (`#FF00AA` to black: 0.715, to `#2A3045`: 0.439), so
those pixels cannot decide the choice. Unit pixels were binned per atlas (6 bits per channel; 117,166 to 1,036,800
pixels per atlas).

- **Search:** every colour on the surface of the sRGB cube in steps of 17 (at least one channel 0 or 255; 1,352
  candidates), against the union of all atlases' 5-bit bins seen at least three times.
- **Per-atlas table:** for each candidate, the minimum distance to any of that atlas's colours, and the 0.1st
  percentile distance (robust to a few compression outliers).
- **Distance:** OKLab Euclidean (Ottosson 2020). A JND is about 0.02, and the matte's soft band (D-5) is about 0.05
  wide.

### 3.2 Results

Top of the search: `#0000FF` 0.118, then `#0011FF` and `#1100FF` (0.112), then the rose-magenta family
`#FF00AA` (0.104), `#FF0099` (0.102), `#FF00BB` (0.100). Reference keys: chroma green `#00FF00` 0.014, broadcast
green `#00B140` 0.021, cyan 0.008, yellow 0.018, pure magenta `#FF00FF` 0.075, red 0.068. (Black scores 0.107 only
because dark pixels were dropped; it is the failing key of today and is excluded.)

The current roster is only half the question. The owner is regenerating, and the batch-2 requests on
`veo-media-requests` add two factions. Their image prompts name green 24 times (the Sylvan Swarm's "dark green
chitin", "bright green acid sac", "emerald"), violet 26, cyan 19, amber and gold 37 each, and blue 5 ("deep blue
energy veil", "blue-violet energy", "blue muzzles"). Red, pink and magenta are named 0 times. Distances from those
named colours to the candidates:

| Named colour (typical sRGB) | `#0000FF` | `#FF00AA` | `#FF00FF` | `#00FF00` |
|---|---:|---:|---:|---:|
| violet `#8F00FF` | 0.206 | 0.270 | 0.222 | 0.659 |
| blue-violet `#8A2BE2` | 0.207 | 0.250 | 0.226 | 0.631 |
| deep blue `#1E3CFF` | **0.060** | 0.403 | 0.372 | 0.625 |
| navy blue `#0000CD` | **0.083** | 0.460 | 0.449 | 0.688 |
| cyan `#00FFFF` | 0.542 | 0.487 | 0.488 | 0.238 |
| emerald `#50C878` | 0.497 | 0.437 | 0.482 | 0.186 |
| acid green `#7FFF00` | 0.680 | 0.566 | 0.614 | **0.050** |
| amber `#FFBF00` | 0.622 | 0.381 | 0.449 | 0.253 |
| heat red-orange `#FF4500` | 0.538 | 0.201 | 0.317 | 0.471 |
| gold `#D4AF37` | 0.550 | 0.349 | 0.419 | 0.255 |

- **Green is out.** `rhino_beetle` carries bright green (`#3AFE12`, 0.011 from `#00FF00`), and the coming Sylvan
  Swarm is green.
- **Blue is out for the coming roster.** It wins on today's clips, but the Enclave's portals and gate are deep blue
  (0.06 to 0.08), and `psi_grey`'s violet glow is already at 0.077.
- **Pure magenta `#FF00FF`** sits on `psi_grey`'s glow (0.046).
- **Rose-magenta `#FF00AA`** keeps at least 0.10 from every measured atlas and at least 0.20 from every colour the
  batch-2 prompts name.

### 3.3 Recommendation: key `#FF00AA`, measured tolerance 0.08

**Key colour: `#FF00AA` (sRGB 255, 0, 170; OKLab L 0.660, a 0.271, b −0.049), called "rose-magenta"** in prompts,
with the hex value given too.

Per-atlas distance from each candidate key to the atlas's nearest unit colour, as min / 0.1st percentile in OKLab.
For `#FF00AA` the nearest colour is also given, and rows are sorted by that column.

| Unit (atlas) | Sampled px | `#FF00AA` min / p0.1 (nearest colour) | `#0000FF` min / p0.1 | `#00FF00` min / p0.1 | `#FF00FF` min / p0.1 |
|---|---:|---|---|---|---|
| `plasma_siphon_dome` | 186605 | 0.100 / 0.123 (`#CE4EAA`) | 0.143 / 0.181 | 0.216 / 0.253 | 0.094 / 0.118 |
| `psi_grey` | 726270 | 0.107 / 0.142 (`#D222CE`) | 0.077 / 0.161 | 0.243 / 0.287 | 0.046 / 0.114 |
| `specter_android` | 144375 | 0.115 / 0.160 (`#FE466E`) | 0.218 / 0.247 | 0.210 / 0.239 | 0.217 / 0.248 |
| `napalm_wheeler` | 486430 | 0.143 / 0.221 (`#CE6E9E`) | 0.244 / 0.260 | 0.206 / 0.237 | 0.222 / 0.257 |
| `covert_ops_nexus_dome` | 225811 | 0.163 / 0.177 (`#BA66DE`) | 0.189 / 0.222 | 0.221 / 0.239 | 0.154 / 0.180 |
| `burrow_scorpion-burrowed` | 632020 | 0.169 / 0.232 (`#D6727E`) | 0.263 / 0.270 | 0.155 / 0.199 | 0.239 / 0.274 |
| `foundry_core_dome` | 770361 | 0.171 / 0.215 (`#DA6666`) | 0.200 / 0.248 | 0.184 / 0.206 | 0.264 / 0.289 |
| `duplicator_module_pod` | 244639 | 0.172 / 0.236 (`#E65E56`) | 0.203 / 0.232 | 0.185 / 0.218 | 0.278 / 0.301 |
| `welder_drone` | 304858 | 0.179 / 0.214 (`#CE6E72`) | 0.129 / 0.160 | 0.188 / 0.215 | 0.257 / 0.287 |
| `machining_plant_dome` | 293569 | 0.191 / 0.218 (`#E66E5A`) | 0.214 / 0.238 | 0.162 / 0.198 | 0.279 / 0.302 |
| `burrow_scorpion` | 475976 | 0.199 / 0.224 (`#D27262`) | 0.257 / 0.267 | 0.162 / 0.194 | 0.279 / 0.299 |
| `jet_jumper` | 180424 | 0.199 / 0.226 (`#C67A7A`) | 0.178 / 0.205 | 0.191 / 0.207 | 0.267 / 0.293 |
| `vector_interceptor` | 176320 | 0.206 / 0.244 (`#AE7E9A`) | 0.216 / 0.237 | 0.234 / 0.256 | 0.247 / 0.270 |
| `brood_mite` | 247055 | 0.207 / 0.242 (`#CA7E76`) | 0.245 / 0.262 | 0.268 / 0.286 | 0.276 / 0.299 |
| `omni_probe_drone` | 117166 | 0.208 / 0.248 (`#BE726A`) | 0.256 / 0.265 | 0.236 / 0.255 | 0.278 / 0.298 |
| `cloak_gunship` | 444490 | 0.209 / 0.236 (`#D27E6E`) | 0.255 / 0.269 | 0.227 / 0.272 | 0.272 / 0.296 |
| `spore_matriarch` | 173880 | 0.210 / 0.230 (`#BE7A76`) | 0.235 / 0.259 | 0.213 / 0.230 | 0.276 / 0.293 |
| `rhino_beetle` | 1036800 | 0.211 / 0.257 (`#C2766A`) | 0.254 / 0.283 | **0.011** / 0.061 | 0.281 / 0.305 |
| `shock_golem` | 498019 | 0.213 / 0.245 (`#BA6E62`) | 0.214 / 0.240 | 0.201 / 0.235 | 0.287 / 0.309 |
| `sky_bastion` | 397010 | 0.215 / 0.246 (`#C67662`) | 0.191 / 0.209 | 0.219 / 0.264 | 0.283 / 0.306 |
| `weapons_arsenal_dome` | 189834 | 0.222 / 0.239 (`#CA826E`) | 0.241 / 0.261 | 0.183 / 0.220 | 0.283 / 0.302 |
| `repair_shuttle` | 136316 | 0.223 / 0.268 (`#AE7672`) | 0.201 / 0.226 | 0.147 / 0.210 | 0.278 / 0.304 |
| `tech_module_pod` | 215885 | 0.224 / 0.257 (`#A68296`) | 0.214 / 0.231 | 0.203 / 0.218 | 0.258 / 0.284 |
| `fortress_bunker_dome` | 269550 | 0.224 / 0.263 (`#B27266`) | 0.243 / 0.258 | 0.225 / 0.242 | 0.285 / 0.308 |
| `planetary_bulwark_dome` | 174547 | 0.229 / 0.249 (`#C28676`) | 0.197 / 0.225 | 0.198 / 0.227 | 0.290 / 0.307 |
| `radar_beacon_dome` | 156013 | 0.230 / 0.249 (`#C68A7A`) | 0.229 / 0.241 | 0.219 / 0.235 | 0.291 / 0.309 |
| `mechanics_lab_dome` | 218269 | 0.230 / 0.243 (`#AA8EAA`) | 0.253 / 0.265 | 0.240 / 0.257 | 0.264 / 0.281 |
| `fusion_reactor_dome` | 254595 | 0.232 / 0.248 (`#A6828A`) | 0.192 / 0.222 | 0.202 / 0.234 | 0.273 / 0.293 |
| `orbital_relay_dome` | 165276 | 0.232 / 0.250 (`#AE8A92`) | 0.181 / 0.202 | 0.173 / 0.206 | 0.274 / 0.291 |
| `flak_array_dome` | 141426 | 0.232 / 0.254 (`#D2968E`) | 0.212 / 0.238 | 0.183 / 0.207 | 0.285 / 0.307 |
| `railgun_crawler-siege_mode` | 643510 | 0.233 / 0.262 (`#B66E52`) | 0.208 / 0.242 | 0.219 / 0.258 | 0.290 / 0.316 |
| `assembly_bay_dome` | 244154 | 0.235 / 0.250 (`#AE8E9A`) | 0.228 / 0.252 | 0.218 / 0.234 | 0.272 / 0.289 |
| `colossus_mech` | 330856 | 0.236 / 0.261 (`#B67A62`) | 0.217 / 0.236 | 0.235 / 0.267 | 0.289 / 0.312 |
| `capacitor_dome` | 167330 | 0.236 / 0.259 (`#A66E62`) | 0.191 / 0.219 | 0.232 / 0.245 | 0.286 / 0.307 |
| `saucer_interceptor` | 408561 | 0.241 / 0.254 (`#D6865A`) | 0.277 / 0.297 | 0.187 / 0.217 | 0.299 / 0.316 |
| `mothership_carrier` | 717914 | 0.241 / 0.256 (`#A2766E`) | 0.232 / 0.287 | 0.221 / 0.255 | 0.282 / 0.306 |
| `aerospace_hangar_dome` | 259180 | 0.235 / 0.254 (`#BE826A`) | 0.220 / 0.241 | 0.230 / 0.256 | 0.272 / 0.297 |
| `railgun_crawler` | 607124 | 0.242 / 0.262 (`#9A8AA6`) | 0.206 / 0.240 | 0.215 / 0.253 | 0.284 / 0.305 |
| `pulse_bot` | 792931 | 0.243 / 0.277 (`#A27266`) | 0.172 / 0.195 | 0.202 / 0.238 | 0.288 / 0.316 |
| **Worst over all 39** | | **0.100** (`plasma_siphon_dome`) / **0.123** | 0.077 (`psi_grey`) / 0.160 | 0.011 (`rhino_beetle`) / 0.061 | 0.046 (`psi_grey`) / 0.114 |

These distances are measured on today's clips. The regenerated clips will differ in detail, which is why the bake
re-measures the separation per clip (D-9, R-4) and does not rely on this table.

**Tolerances (data, D-2):**

- `declared_tolerance: 0.08`. The measured border colour must lie within 0.08 OKLab of `#FF00AA`. That admits
  `#FF0080` (0.063), `#E0009A` (0.064) and `#FF33BB` (0.033), the drift a generator shows. It refuses `#FF00FF`
  (0.127), since pure magenta crowds `psi_grey`'s glow, and anything that is not this backdrop. The matte keys on the
  **measured** colour, not on the declared one.
- `uniformity_p99: 0.035`. The 99th percentile OKLab distance of the border band to the measured key, over every
  frame. The clean clips of today measure 0.008 to 0.027, and every clip that failed measures 0.07 or more (§1).
  The value is set from that physical split. It is not fitted to a matte output.
- `separation_min: 0.09`. The nearest unit colour must lie at least this far from the measured key, and every pixel
  in between is ambiguous (D-9 R-4). It equals the soft band's top (D-5) plus one JND, so a unit pixel cannot fall
  inside the band. Today's worst atlas, `plasma_siphon_dome` at 0.100, clears it.

**Lighting and framing guidance (for the owner and the outside generator):**

1. One flat, evenly lit rose-magenta `#FF00AA` backdrop from edge to edge. No gradient, vignette, darker corners,
   texture, noise pattern, banding or glow.
2. No floor, ground plane, horizon, pedestal, reflection or cast shadow. The unit floats in front of the colour, and
   the backdrop is lit separately so that the unit throws nothing onto it.
3. The unit is lit by neutral white key and fill light from the front. No coloured rim light, and no magenta
   reflection or spill on the unit: a soft white rim is fine.
4. The unit has no rose, pink or magenta parts, lights or effects. Violet, red and orange are fine. A unit whose
   design needs pink, or whose acceptance fails R-4 (D-9), gets a per-clip key instead (D-2, §13).
5. The whole unit, with weapons, legs, effects and muzzle flashes, stays inside the frame with a margin of at least
   5 % of the frame height on every side, in every frame.
6. Static camera; the start picture (pin) uses the same backdrop. Image-to-video keeps the pin's backdrop, so a pin
   on the old dark backdrop gives a dark-backdrop clip.
7. Effects that would add a colour cast to the backdrop (smoke clouds, light bloom, haze, lens flare) stay on the
   unit and do not reach the frame edge.

---

## 4. Survey: how to pull a matte, and the choice

| Approach | How it works | Fit for this project |
|---|---|---|
| **Luma or "backdrop-like" topology key** (the branch's matte) | Grow background from the frame edges through pixels near a fitted dark backdrop | **Rejected.** It fails by design when the unit shares the backdrop's colour (F-1), and no threshold fixes that. |
| **Colour-difference keying** (Vlahos, the blue/green-screen patents; Keylight, Primatte) | α from how much the pixel's dominant key channel exceeds the others, e.g. `G − max(R, B)` for green; despill by clamping the key channel | **Adopted as the independent reference** (D-11). It is simple and well understood, but tied to an RGB primary as key. `#FF00AA` is no primary, so production uses a general distance. |
| **Distance keying in a perceptual space** (keyers working in Lab, YCbCr or HSV) | α from the distance to a measured key colour, with a soft band; unmix `C_fg = (C − (1 − α)·K)/α` | **Adopted** (D-5, D-7). It works for any key colour, is deterministic, and is exact under the compositing model for a flat known backdrop (Smith and Blinn 1996, the known-background case). |
| **Difference (clean-plate) matting** | Subtract a shot of the empty backdrop | Not possible: the generator cannot shoot an empty plate with the same lighting, and a flat key makes the plate one colour anyway, which reduces to distance keying. |
| **Triangulation matting** (Smith and Blinn 1996, two backdrops) | Shoot the subject on two known backdrops and solve α exactly | Used for effect stills (`media_style.ron` `on_white_edit`). Not possible for video: a generator cannot repeat the same motion on a second backdrop. |
| **Bayesian, closed-form, KNN matting** (Chuang 2001; Levin, Lischinski and Weiss 2008; Chen 2013) | Solve α in an unknown band given a trimap, from local colour models or a sparse matting Laplacian | **Deferred** (§13). Better on hair and smoke. But it needs a trimap (which our key gives), a large sparse solve per frame, and an iterative floating-point solver whose result depends on summation order. Use it only if the contact sheet shows edge problems the key cannot fix. |
| **Learned matting** (MODNet, RobustVideoMatting, BiRefNet, SAM-based) | A neural net predicts α | **Rejected.** It needs downloaded weights (the owner's rule against running downloaded binaries), its results are not reproducible across GPUs and drivers, it can hallucinate, and a flat key makes it unnecessary. |

**Choice:** distance keying on a per-clip **measured** key colour in OKLab, with a soft band set from the clip's own
noise, exact unmixing and band-limited despill. A topology rule only ever **adds** opacity and never removes a pixel
that is not key-coloured. Temporal stability comes from per-clip constants, not filtering. A loud refusal covers
every clip that breaks the model. An independent colour-difference matte serves as the test reference.

---

## 5. Design decisions: matte v2

### D-1. Canonical decode: FFmpeg only decodes, Rust does the rest

H.264 decoding is bit-exact by specification: a conforming decoder gives identical YUV samples for a given stream.
Scaling and colour conversion are not specified, and swscale has changed across versions (F-10). So:

- `asset_baker` calls FFmpeg **only** to decode: `ffmpeg -nostdin -i <clip> -map 0:v:0 -an -sn -fps_mode passthrough
  -f rawvideo -pix_fmt yuv420p -` (the source format, so no conversion runs), with frame timestamps from
  `ffprobe -show_frames` (`pts_time`). A clip that is not 8-bit 4:2:0 H.264 at a constant rate is refused
  (`DecodeError::UnsupportedStream`). Converting a future format would need its own decision.
- **New module `canonical_decode.rs`:**
  - YUV to RGB in fixed-point integer arithmetic, using the clip's tagged matrix and range (`smpte170m` =
    BT.601, `bt709` = BT.709; untagged = BT.601 limited, which is what FFmpeg assumes, **verify** against the 28
    untagged clips' look). Chroma is upsampled from the 4:2:0 siting by a fixed integer filter.
  - Crop, letterbox and scale run on integer RGB with a fixed separable kernel (an area filter for downscaling, in
    `u32` accumulators). They replace the `crop`/`scale` filter strings of `BakeFraming::ffmpeg_filter` and
    `ffmpeg_filter_supersampled`, and keep their geometry.
  - Frame selection for the target fps happens in integer arithmetic on frame indices,
    `round(i · src_fps / dst_fps)`, replacing FFmpeg's `fps` filter. The seam repair, scale lock and frame budget
    keep their current inputs.
- **Provenance records the decode:** per clip, `decoded_sha256` (SHA-256 of the raw YUV stream) and the decoder
  version string. `bake_integrity_tests` re-decodes one clip per atlas and compares. A mismatch is a typed error
  that names both FFmpeg versions, never a silent re-bake (stop rule S-1).

```text
// PERFORMANCE RATIONALE:
// Why: scaling 1280×720 frames in Rust replaces SIMD swscale; a bake decodes about 10,000 frames.
// What: integer separable area filter with per-row u32 accumulators allocated once per clip.
// Trade-off: slower than swscale (bake time only, measured in WP-M1), but bit-identical on every host.
```

All later arithmetic uses only IEEE-exact operations (`+ − × ÷ sqrt`) on `f32` in a fixed order, or integers. The
sRGB→linear step is a 256-entry table and linear→sRGB a 4096-entry table, both **checked into source** as `const`
arrays, with a unit test that regenerates them in `f64` and checks every entry within one unit. OKLab's cube root is
a fixed three-step Newton iteration from a fixed bit-trick seed. No `powf`, `cbrt` or `exp` runs at bake time (F-13;
the same rule C23 enforces for smog math).

### D-2. The key is declared in data and measured in the clip

`assets/catalog/media_style.ron` replaces the branch's `matte` block with:

```ron
matte: (
    // Plan 2026-11-30-unit-matte-v2-and-glass-landing D-2. OKLab distances.
    key: (srgb: (255, 0, 170), declared_tolerance: 0.08),
    uniformity_p99: 0.035,      // border-band noise limit (D-4, R-2)
    separation_min: 0.09,       // nearest unit colour to the measured key (R-4)
    soft_width: 0.05,           // width of the alpha ramp above the noise floor (D-5)
    noise_floor_min: 0.01,      // the ramp never starts below this
    edge_margin_permille: 50,   // required free border, per mille of frame height (R-3)
    despill_band_px: 3,         // despill acts only this close to α < 1 (D-7)
    pad_px: 4,                  // edge-colour padding into α = 0 (D-7)
    hole_min_px: 64,            // an enclosed key region smaller than this stays opaque (D-6)
    // Atlas or clip stem -> a declared key of its own, or Opaque for media that is not a studio clip
    // (the burrowed dirt clips). Every entry is listed in provenance and in the contact sheet.
    per_clip: {
        "burrow_scorpion-burrowed": Opaque,
    },
),
```

- `MatteSpec::validate` checks every field (finite, in range, `soft_width > 0`, a key's sRGB in gamut) and returns
  one `MatteError` variant per rule (C14).
- The key appears nowhere in Rust: the catalog value is the only source (C5, C6).
- The house style sentence in `media_style.ron` (`style:`) changes from the dark backdrop to the §3.3 wording. That
  changes every prompt hash, so the orchestrator checks that `audit-media --strict` reads old prompt hashes from
  provenance and not from the live style string (**verify**). Clips in history keep their recorded prompts.

### D-3. Measuring the key

Per clip, over every decoded frame (not per frame, so that frames cannot disagree):

1. Take the border band (`short_side / BAND_DIVISOR`, as `framing.rs`) of the native frame, before letterboxing.
2. Convert to OKLab and take the per-component median: the **measured key** `K`.
3. Check `|K − declared| ≤ declared_tolerance`, or refuse (R-1).
4. Compute the distances `d` of all border pixels to `K`. Their p99 is the clip's **noise** `n`. If
   `n > uniformity_p99`, refuse (R-2).
5. Per frame, the median border colour must lie within `n` of `K`, so the backdrop cannot pulse or fade between
   frames (R-2).

Letterbox bars are synthesised by the framing, so they are written as α = 0 directly and never keyed.

### D-4. Distance and noise floor

Each pixel's distance is `d(p) = |OKLab(p) − K|`. The clip's ramp start is `t₀ = max(n, noise_floor_min)` and its
end `t₁ = t₀ + soft_width`. All three values come from the clip (`n`) and data, with no per-unit tuning. On today's
clean clips `t₁` would be 0.06 to 0.08. `separation_min` (0.09) sits above any `t₁` a clip can reach without being
refused, so R-4 guarantees that unit colours lie above the ramp.

### D-5. Soft alpha

`α_c(p) = clamp((d(p) − t₀) / (t₁ − t₀), 0, 1)`: the colour alpha. A linear ramp is used, not a smoothstep: unmixing
(D-7) assumes alpha is linear in the mix fraction. For a straight mix `C = α·F + (1 − α)·K` with `|F − K| ≥ t₁`, the
ramp reproduces α to within the OKLab non-linearity. The unit tests bound that error on synthetic mixes.

### D-6. Topology: it may only add opacity

The rule that replaces the branch's flood fill:

- A pixel with `d ≥ t₁` is **opaque, always**. No connectivity, darkness or position rule may lower it. This
  invariant is the direct fix of F-1, and a test pins it (T-4).
- The **background** is the set of pixels with `d < t₁` that are 8-connected to the frame border **through pixels
  with `d < t₁`**. Only key-coloured pixels conduct, so a dark plate or a shadowed joint can never carry background
  into the unit.
- An enclosed region of key-coloured pixels (not connected to the border) is a real hole the backdrop shows through,
  such as between legs. It keeps its colour alpha if it holds at least `hole_min_px` pixels **and** its median
  distance is at most `t₀`, so it is truly backdrop. Otherwise it becomes opaque: a few key-like pixels inside the
  unit are taken as unit colour. If such opaque-forced pixels exceed R-4's limits, the clip is refused.
- No morphological opening or closing changes a pixel with `d ≥ t₁`.

### D-7. Unmixing, despill and edge padding

- **Unmix** where 0 < α < 1: `F = clamp((C − (1 − α)·K_rgb) / α)` in linear RGB, with `K_rgb` the measured key. This
  is exact under the compositing model and removes the backdrop from edge pixels.
- **Despill** only within `despill_band_px` of a pixel with α < 1 (the rim, where the backdrop's light reflects).
  Remove the component of the pixel's OKLab chroma along the key's chroma direction `û = (a_K, b_K)/|…|`, by at most
  the amount that brings that component to 0: `c' = c − max(0, c·û)·û`, scaled by `(1 − d/separation_min)` clamped
  to [0, 1]. A pixel far from the key keeps its colour, so genuine red and violet parts are untouched. Pixels deeper
  in the unit are never despilled.
- **Padding:** α = 0 pixels within `pad_px` of a unit pixel take the nearest unit pixel's colour, so bilinear sampling
  does not pull in magenta. **Every other α = 0 pixel is written as (0, 0, 0, 0).** That canonical value makes the
  transparent area compress to almost nothing in the PNG (§8).

The atlas stores straight alpha, as the branch's shader expects (it premultiplies).

### D-8. Temporal stability without a fitted bound

Flicker comes from per-frame decisions. Here every threshold (`K`, `n`, `t₀`, `t₁`) is a constant per clip, so a
pixel whose colour does not change has the same alpha in every frame. No temporal median is applied: it smears
moving limbs and needed a fitted bound (F-15). The test (T-7) uses a bound derived from the clip's own noise: where
consecutive frames differ by less than `n` in colour, α may differ by at most `n / (t₁ − t₀)` (the ramp's
sensitivity), plus one quantisation step (1/255).

### D-9. Refusal: a clip that cannot be keyed fails loudly

Each rule is a `MatteError` variant naming the clip, frame, rule and measured numbers. It ends the bake of that atlas
with a non-zero exit, and the message tells the owner to re-create that video (charter §1.2). No state is left
"silently opaque" (the branch's `Skipped` outcome is removed; only `per_clip: Opaque` in data makes a state opaque,
and that is listed).

| Rule | Refused when | Typical cause |
|---|---|---|
| R-1 `KeyMismatch` | `|K − declared| > declared_tolerance` | Old dark backdrop; wrong colour |
| R-2 `BackdropNotUniform` | border p99 `n > uniformity_p99`, or a frame's border median is more than `n` from `K` | Vignette, gradient, floor glow, flicker |
| R-3 `UnitAtEdge` | any pixel with `d ≥ t₁` within `edge_margin_permille` of the frame edge, in any frame | Unit or effect leaves the frame |
| R-4 `KeyInUnit` | inside the silhouette (the filled opaque region), pixels with `t₀ < d < separation_min` that are not within 2 px of the background exceed 0.1 % of the silhouette, or form a connected blob of more than `hole_min_px` | Pink parts, magenta spill, a shadow of the key colour |
| R-5 `CoverageOutOfRange` | opaque share of a frame below 0.5 % or above 80 % | Empty frame; backdrop missing |

The four fixed limits (2 px, 0.1 %, 0.5 %, 80 %) are part of the rule's definition and live in `MatteSpec` with the
rest. Changing them needs an amendment (stop rule S-3).

### D-10. Provenance and determinism

- Provenance `format_version` 3:
  - per clip: `decoded_sha256` and `decoder`;
  - per state: `matte: Keyed { spec_sha256, key_oklab_milli, noise_milli, coverage_permille }` or
    `Opaque { reason: PerClipOpaque }`.
- The branch's provenance v2 reader is taken over (§7), and v1 and v2 records still read.
- `rebake --changed-only` (WP-M4) re-bakes an atlas only when its inputs change: clip bytes, spec hash, frame budget
  or baker matte version.
- Byte identity is a test (T-9): two bakes of one clip give identical PNG bytes, and a decode on this server matches
  the recorded `decoded_sha256`.

### D-11. The independent reference matte (tests only)

`crates/asset_baker/tests/common/reference_matte.rs` computes a **colour-difference** matte in linear RGB, written
independently of D-4 to D-6 (Vlahos style), for the declared key's dominant channels:

- The key score is `s(p) = min(R, B) − G` for a red-blue key like `#FF00AA`. In general it is the smaller of the
  key's two largest channels minus its third channel.
- `α_ref = clamp(1 − s(p) / s_K, 0, 1)`, where `s_K` is the median score of the same clip's border band.
- It has no connectivity rule, no OKLab and no per-clip noise floor at all.

It serves as the reference mask: binarised at 0.5, hole-filled (a pixel enclosed by the reference silhouette and not
key-coloured by the reference rule is inside), then eroded by 2 px for the interior. It is built from the clip, by a
different formula, with no hand-painted region and no per-unit parameter. That makes it a fair witness for the
review's failures, which were geometric.

---

## 6. Tests

All tests run on real clips from `assets/videos/` and the runtime atlas paths (charter §1.2), except the unit tests
marked as synthetic, which use temporary in-memory fixtures (never under `assets/`).

**Unit tests (`matte.rs`, `canonical_decode.rs`, `#[cfg(test)]`):**

- **U-1 decode determinism:** YUV→RGB of fixed sample triples equals hand-computed BT.601 and BT.709 values; the
  scaler's output on a fixed pattern equals a reference in exact integers.
- **U-2 tables:** the sRGB tables and the Newton cube root match `f64` references within one unit, and the Newton cube
  root uses no host transcendental (grep test in the style of C23).
- **U-3 synthetic straight mixes:** `C = α·F + (1 − α)·K` over a grid of F (dark, saturated, near-separation) and α
  recovers α within 2/255 and F within 2/255 after unmixing.
- **U-4 regression of F-1 (synthetic):** a dark-grey plate (`#202020`) touching the unit's silhouette edge and
  4-connected to the frame border through other dark pixels. On a `#FF00AA` backdrop every plate pixel is α = 255.
  The same frame through the branch's rule (grow through `d < 0.14` of a dark backdrop) is the documented failure;
  only the v2 assertion is kept.
- **U-5 holes:** an enclosed backdrop region of `hole_min_px` + 1 pixels is transparent, one of `hole_min_px` − 1 is
  opaque, and an enclosed near-key region at median distance > `t₀` is opaque.
- **U-6 every refusal:** one synthetic case per R-1 to R-5 returns its variant with the measured numbers.
- **U-7 despill:** a rim pixel tinted toward the key loses the tint, a red pixel 0.2 from the key keeps its colour
  within 1/255, and a pixel 4 px inside the unit is unchanged.

**Integration tests (`crates/asset_baker/tests/matte_v2_tests.rs`, new; and `bake_integrity_tests.rs`):**

- **T-1 refusal on today's clips:** run v2 on `pulse_bot`, `cloak_gunship`, `shock_golem`, `napalm_wheeler`,
  `sky_bastion` and `fusion_reactor_dome` as they are (dark backdrops), declaring the house key. Each must be refused
  with R-1. Declaring each clip's own measured dark key, each must be refused with R-2: their border p99 is 0.072 to
  0.280 (§1). `brood_mite` (border p99 0.027) is expected to be refused with R-4 for its dark chitin (**verify**). If it
  is not, T-2 to T-5 must hold on its matte. **No hollow atlas can come out of
  these clips.** This test needs no new video and runs from WP-M2 onward.
- **T-2 coverage against the reference, every atlas:** for every keyed state and every frame, the share of the
  reference interior (D-11) with α ≥ 250/255 is ≥ 99.5 %. For the hard units of the review (`cloak_gunship`,
  `shock_golem`, `pulse_bot`, `napalm_wheeler`, `jet_jumper`, `brood_mite`, `sky_bastion`,
  `fusion_reactor_dome`) it is also reported per frame in the test output.
- **T-3 interior holes:** inside the hole-filled reference silhouette, no 4-connected region of pixels with
  α < 128 that is not reference background exceeds 4 pixels. This is the `shock_golem` torso check.
- **T-4 edge holes:** within the reference silhouette's outer 6-pixel band, every pixel with `d ≥ t₁` has α = 255,
  which is the D-6 invariant on real data. Separately, every reference-interior pixel with OKLab L < 0.35 has
  α = 255 (dark armour, wheels and hulls: the `pulse_bot` and `napalm_wheeler` failure).
- **T-5 alpha mean and minimum per atlas:** the mean α of each frame lies within ±0.01 of the reference mask's
  coverage of that frame, and the minimum α over the reference interior is ≥ 250/255. The bounds come from the
  reference, so there is no per-unit number. `cloak_gunship`'s 0.034 would fail by an order of magnitude.
- **T-6 no backdrop kept:** pixels of the reference background farther than 8 px from the silhouette have α = 0. This
  catches a floor glow or shadow kept as an opaque patch, which on a v2 clip must already have been refused by R-2
  or R-4.
- **T-7 temporal:** the D-8 bound, on every keyed state.
- **T-8 provenance:** every atlas's provenance records `Keyed` or a `per_clip` `Opaque`, and the `spec_sha256`
  matches today's `media_style.ron`.
- **T-9 byte identity:** two bakes of one hard-unit clip in one process are identical, and a fresh decode matches
  `decoded_sha256`.
- **T-10 shader (client, GPU, through `gpu_run.rs`):** the branch's G-2 is rewritten to sample frame 0 of **every**
  unit atlas through the real shader. The centre pixel of the composited bubble over the reference interior must
  differ from the ground colour by at least the ΔE of an opaque unit. This replaces G-2's single-atlas check (F-4).

**The contact sheet (owner review before any PNG commit):** `asset_baker matte-sheet --out ~/scratch/<dir>/` writes,
per atlas:

- frames 0 and middle of each state, composited on the sand terrain colour, on black and on a checkerboard;
- the α channel;
- the reference-minus-matte difference, in red where the matte is more transparent.

It also writes one summary page with T-2 and T-5 numbers per atlas. It writes outside the repository, and the PNGs
are committed only after the owner has looked at the sheet (stop rule S-4). The approval is recorded in the evidence
file and the commit message.

All new targets are entered in `crates/gate/suites.ron` (C22). The bake-time tests read the clips once per process
and share decoded frames across tests. The full-roster tests (T-2 to T-7) are in the `package` tier, not `quick`.

---

## 7. Landing order of the branch's salvage

The reviewed branch is **never** merged or committed to. Each step takes commits into a new branch from `main`.

| Commit on the branch | What | How it lands | Step |
|---|---|---|---|
| `43ff71b9` pillar WP1 | `RaisedBody` catalog block, validation, structure refusal | **Cherry-pick**, then a fix-up commit: `cargo fmt`, F-12 (restore `validate_hull_turning`'s doc, call `UnitArchetype::drawn_radius`, drop the unreachable arm) | (a) |
| `ffa5fd0e` pillar WP2 | Lift pass, `body_ground`, capsule picking, foot box | **Cherry-pick** + fmt | (a) |
| `8a2828dd` pillar WP3 | `StrikePlanes`, `FootRippleState`, underside muzzle | **Cherry-pick** + fmt. Inert without a raised archetype in production data | (a) |
| `dff1f99e` plans + Q0153 | Raised-bubble plan and the Tripod question | **Rewritten:** question renumbered (§11) and the 8 citing files updated; plan rows and hashes corrected (F-5, F-11) | (a) |
| `bd8e5d0d` pillar docs, evidence | As built, evidence | **Rewritten** with the new hashes; the pillar rendering marked "waits for a production user" | (a) |
| `6d5a8fca` glass WP1 | Provenance v2, `MatteParams` plumbing, the matte | **Partly taken:** provenance v2 and the bake plumbing in `ffmpeg_importer.rs` and `provenance.rs` (path checkout, then edited). **`matte.rs` is rewritten** (D-3 to D-9), and `MatteParams` becomes `MatteSpec` | (b) |
| `8cec6eca` glass WP3 | 36 re-baked PNGs + `rebake-provenance` CLI + tests | **PNGs discarded.** The CLI (`main.rs`) is taken and extended to `rebake --changed-only`. B-9, B-10 and the quality gate are replaced by T-1 to T-9, and `runtime_media_tests.rs` additions are kept where they still apply | (b) |
| `f31a7e0d` soap-film plan | Plan + lab archive | Plan file landed with status `Partly done`, superseded for the matte by this plan; lab archive kept | (c) |
| `4041b2e8` optics + burrowed disc + lab | Burrowed flat disc, optics constants, WebGL2 lab | **Cherry-pick**, then: drop the unpinned `gstatic.com/antigravity` script and label the lab superseded (F-9); README row reworded (F-11) | (c) |
| `e0beb95f` glass WP2 | Soap-film shader, `GlassStyleGpu`, `film` block, premultiplied | **Cherry-pick** + fmt; judged on the v2 atlases | (c) |
| `9bbf6775` glass WP4 | Glass-shadow decal, `NotShadowCaster` | **Held** until the shadow question (§11) is answered. Default: sphere shadows stay, no decal. Answer (b) or (c) lands it as is or rewritten | (c) |
| `7a2a49c4` glass WP5 | G-2/G-6 GPU tests, evidence | **Rewritten:** G-2 becomes T-10 (every atlas); G-6 taken; evidence redone on the v2 atlases | (c) |
| `e40ef757` pillar WP4 | Mist pillar shader, material, children | **Rewritten** (F-6): pillar children spawned only for archetypes in `RaisedLooks`, materials shared where the uniform allows, the column made to read at battle zoom; lands only with a production user | (d) |
| `2e50d595` | `bend: None` fix-up | Folded into whichever step first compiles `struck.rs` | (a) |
| `e4180c6d` | Merge commit | Not taken | — |

**(a) Raised-body logic (WP-R).** No rendering change for any shipped unit, since no production archetype carries
`raised_body`, and no PNG. Gated as one package.

**(b) Matte v2 (WP-M1 to WP-M4).** Code and tests first, with no atlas change (WP-M1 to WP-M3). Then **one** re-bake
after the owner's new videos land and the contact sheet is approved (WP-M4). A later reshoot re-bakes only its own
atlas (`--changed-only`).

**(c) Soap-film glass (WP-G1, WP-G2).** On the v2 atlases, only when **every** unit atlas in the shipped roster is
`Keyed`. That avoids the two-looks army of the review (§4). Structures follow the same rule as a class: if the owner
does not re-create the dome videos, every dome is `per_clip: Opaque` and keeps today's media disc behind the film.
Shadows stay as on `main` until the question is answered.

**(d) Mist pillar (WP-P).** Only when a raised archetype has media framed for the raised bubble (upper body). That
needs the Tripod's prompt reconciled with `veo-media-requests` first (F-8): its batch-2 prompt asks for the walker
"whole from body to feet", which contradicts the raised design. Until then nothing of (d) lands.

---

## 8. Repository size

**Measured today:**

- 39 unit atlases on `main`: 236.0 MB of PNG blobs. The branch's 39: 257.1 MB (36 re-baked).
- Clips: 140.3 MB. `.git` packs: 1.10 GiB. Atlas blobs already in history: 63 (302.7 MB on disk).
- One full re-bake therefore adds about 200 to 260 MB to history, about a fifth of the repository.

**Policy (binding for this plan's packages):**

1. **Atlases are re-baked once per media generation, not per algorithm change.** A matte, framing or decode change
   is proven on scratch bakes (`~/scratch/`), with the contact sheet and the T-tests, and is committed as code only.
   Its PNGs wait for the next media generation, unless the owner approves an earlier re-bake for a visible defect,
   on a contact sheet.
2. **Incremental re-bakes.** `rebake --changed-only` re-bakes only atlases whose inputs changed (D-10), and T-9
   proves that unchanged inputs give unchanged bytes. A reshoot of one unit adds one atlas.
3. **Transparent pixels are canonical** (D-7: (0, 0, 0, 0) beyond the padding). WP-M3 measures the effect on three
   scratch bakes and records it. A keyed atlas is expected to be smaller than today's opaque one, since about two
   thirds of each frame becomes one constant value. The measurement replaces this expectation.
4. **A commit of more than 300 MB of PNGs needs the owner's approval first** (stop rule S-5).
5. Moving atlases out of git history (Git LFS, a release artifact, or baking at build time) is out of scope (§13).

---

## 9. Work packages

Sizes are production lines plus test lines, estimated.

| WP | Content | Size | Files | Depends on | Acceptance |
|---|---|---|---|---|---|
| **WP-R** | Step (a): cherry-picks and fix-ups of §7, question renumber, plans README rows, hashes | M (about 3,600 code lines carried; 300 new) | `crates/sim_core/src/catalog/{raised_body.rs,validation.rs,…}`, `crates/client/src/raised/{looks,ground,lift,…}.rs`, `crates/client/src/effects/struck.rs`, `assets/catalog/units.ron`, `crates/client/tests/data/raised_body_fixture.ron`, `docs/questions/closed/<renumbered>`, `docs/plans/2026-11-28-raised-bubble-mist-pillar.md`, `docs/plans/README.md`, `DESIGN.md` | — | `cargo gate package` green on the final tree; no PNG or shader in the diff; `raised_body` absent from every production archetype; F-5, F-11 and F-12 closed |
| **WP-M0** | Orchestrator: file the shadow question; the Veo addendum (§12) on `veo-media-requests`; `media_style.ron` `style:` wording (short note) | S (docs and data) | `docs/questions/open/…`, `docs/media/veo-video-requests*.md`, `assets/catalog/media_style.ron` | — | `audit-media --strict` still passes (**verify** D-2) |
| **WP-M1** | Canonical decode (D-1), tables and cube root, provenance `decoded_sha256`; matte not yet on | M (about 900 + 500 test lines) | `crates/asset_baker/src/{canonical_decode.rs (new), ffmpeg_importer.rs, framing.rs, provenance.rs, error.rs, lib.rs}`, `tests/{ffmpeg_tests.rs, framing_tests.rs, provenance_tests.rs}`, `crates/gate/suites.ron` | — | U-1, U-2, T-9 green. A scratch re-bake of three atlases is byte-identical across two runs. Its RGB differs from `main`'s atlases by a mean absolute error that is recorded, not asserted. Bake time is recorded. No PNG committed |
| **WP-M2** | Matte v2 (D-2 to D-10), `MatteSpec`, refusals, provenance v3; branch plumbing from `6d5a8fca` and `8cec6eca` taken as §7 says | L (about 1,400 + 900 test lines) | `crates/asset_baker/src/{matte.rs (new, rewritten), ffmpeg_importer.rs, provenance.rs, main.rs, mode_cli.rs, error.rs}`, `assets/catalog/media_style.ron`, `tests/{matte_v2_tests.rs (new), provenance_tests.rs}` | WP-M1 | U-3 to U-7 and T-1 green. T-1 shows every review hard unit refused on today's clips. No PNG committed |
| **WP-M3** | Reference matte (D-11), T-2 to T-8, `matte-sheet` CLI, size measurement (§8.3) | M (about 400 + 700 test lines) | `crates/asset_baker/src/{main.rs, matte_sheet.rs (new)}`, `tests/common/reference_matte.rs (new)`, `tests/{bake_integrity_tests.rs, matte_v2_tests.rs}`, `crates/gate/suites.ron` | WP-M2 | Tests compile and run. On today's atlases (all opaque, `per_clip` unchanged) they are skipped by data: a state that is not `Keyed` is listed, never silently passed. Proven on any owner-regenerated clip already available, or on the synthetic fixture. Sheet written to scratch |
| **WP-M2b** | Edge refinement (Amendment 2): rim foreground fit, alpha from the fit, donor-limited despill, unmixing in encoded sRGB; `MATTE_ALGORITHM_VERSION` 3 | M (about 450 + 650 test lines) | `crates/asset_baker/src/matte/{rim.rs (new), refine.rs, spec.rs}`, `matte.rs`, `matte_check.rs`, `matte_sheet.rs`, `assets/catalog/media_style.ron`, `tests/matte_v2_tests.rs`, `docs/evidence/2026-11-30-unit-matte-v2.md` | WP-M3 | Amendment 2's U-3 (encoded mixes), U-8 to U-10, E-1 to E-4 and T-11 green, red first against version 2; T-2 to T-8 green on WP-M3's fixture with T-5 below 0.0078; no PNG committed |
| **WP-M4** | The re-bake: the owner's new clips installed by the hand-in process, `rebake` of every changed atlas, contact sheet, owner approval, one PNG commit; `pulse_bot`'s `duration_ms` change (F-14) recorded | data (about 200 MB of PNG, measured before commit) | `assets/videos/*`, `assets/textures/*.{png,flipbook.ron,provenance.ron}`, `docs/evidence/2026-11-30-unit-matte-v2.md` (new) | WP-M2b, the owner's videos | Every unit atlas `Keyed` or listed `Opaque`; T-1 to T-10 green; owner approved the sheet; S-5 respected |
| **WP-G1** | Step (c): `4041b2e8` (fixed), `e0beb95f`, G-6, T-10; the plan file `2026-11-28-natural-soap-film-glass.md` landed with its README row | M (about 3,300 lines carried; 400 new) | `assets/shaders/bubble_dome.wgsl`, `crates/client/src/bubble_shader.rs`, `assets/catalog/bubble_optics.ron`, `crates/client/tests/{soap_film_gpu_tests.rs, …}`, smog goldens (re-recorded once, offsets pinned, as the branch's D-9), `docs/evidence/…` | WP-M4 | `cargo gate package` green; radv captures of scenario 200 at distances 22 and 9 show opaque units in clear glass, judged by the owner; frame time p50 within +0.5 ms of `main` under the gate lock |
| **WP-G2** | Shadow per the owner's answer (§11) | S (0 to 950 lines) | `crates/client/src/{bubble_shader.rs, scene_controller.rs}`, decal shader | WP-G1, answer | Per the answer; with the default, no change |
| **WP-P** | Step (d): pillar rendering rewritten (F-6) | M to L | `crates/client/src/raised/pillar.rs`, `scene_controller.rs`, `assets/shaders/mist_pillar.wgsl`, tests | WP-R, WP-G1, a raised unit with media | Children exist only for raised archetypes (an entity-count test over a 400-unit battle); pillar visible at battle zoom (owner capture); 12-raised-unit budget ≤ 1.5 ms measured |

Each WP hands back after `cargo gate quick` and its own tests. The verifier runs `cargo gate package` on the final
tree (charter §4.3). Builds go in `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, and bakes and sheets
in `~/scratch/`.

---

## 10. Stop rules

- **S-1 Decode drift.** If a fresh decode does not match a recorded `decoded_sha256`, stop and report both FFmpeg
  versions. Never re-bake over it. If H.264 decoding really differs between versions, the remedy is to pin the
  decoder (an owner question), not a tolerance.
- **S-2 A clip refuses.** The owner re-creates the video. The agent never tunes a threshold, adds a `per_clip`
  exception or edits the clip to make it pass. A `per_clip` key or `Opaque` entry needs the owner's word, recorded in
  the plan.
- **S-3 Thresholds are fixed.** `uniformity_p99`, `separation_min`, `soft_width` and R-4's limits change only by an
  amendment that cites a physical measurement, never because a test fails. If more than five of the owner's new
  clips refuse for the same rule, stop and bring the evidence (contact sheet and numbers) to the orchestrator.
- **S-4 Contact sheet first.** No atlas PNG is committed before the owner has seen its contact sheet.
- **S-5 Size.** A PNG commit above 300 MB, or a second full re-bake within one media generation, needs the owner's
  approval first.
- **S-6 Glass on a mixed roster.** WP-G1 does not land while any shipped unit atlas is neither `Keyed` nor a listed
  class-wide `Opaque`.
- **S-7 Reference disagreement.** If T-2 fails on an atlas and the contact sheet shows the reference is wrong (not
  the matte), stop. Do not loosen T-2: fix the reference by amendment, with the frame shown.
- **S-8 Simulation boundary.** Any diff under `crates/sim_*` other than WP-R's catalog block, or any golden change
  other than WP-G1's smog uniform re-record, stops the package.

---

## 11. Owner questions and numbering

Highest number today: Q0155 (`open/` and `closed/` share one sequence). Numbers are taken at filing, in this order:

1. **The shadow question**, filed by WP-M0. Today that is **Q0156**.
2. **The branch's Tripod question** (`closed/0153-thermal-tripod-raised-media.md`, colliding with `main`'s Q0153),
   renumbered when WP-R lands, to the next free number. That is **Q0157** if the shadow question was filed first,
   and all 8 citing files follow.

### Draft: Q0156 — How should a glass unit bubble meet the ground?

```markdown
# Q0156: How should a glass unit bubble meet the ground?

- **Asked:** 2026-11-30
- **Blocking:** no
- **Default until answered:** (a) — unit bubbles keep today's shadow-map drop shadow; no glass-shadow decal.

## Question

The soap-film glass you chose (branch `feat/raised-bubble-mist-pillar-rebased`, plan
`2026-11-28-natural-soap-film-glass`) also changed shadows: unit bubbles stopped casting a shadow
(`NotShadowCaster`) and got a faint "glass" decal instead, a light disc with a bright ring, as a real soap bubble
would cast. The review (`docs/reviews/2026-11-29-raised-bubble-mist-pillar-review.md`, F-7, contact sheet row 2)
found that on light terrain the decal does not ground units: they seem to hover, and the army is harder to read.

Options:

- **(a) Keep the sphere shadows** of today: a dark drop shadow of the whole bubble. Grounded and readable, but
  physically a solid ball, not glass. No new cost.
- **(b) The branch's decal** as built: faint disc and caustic ring, no shadow-map shadow. Most natural, weakest
  grounding. One decal entity and material per bubble.
- **(c) A stronger contact shadow:** the decal's caustic ring kept, plus a darker, soft contact shadow under the
  unit's own silhouette (from the matted atlas), so the unit, not the glass, casts the shadow. Grounded and
  plausible; about the decal's cost.

Recommendation: (c) for its look, if the captures on the new atlases confirm it. Until you answer, (a) keeps the
battlefield as readable as today.

## Answer

```

---

## 12. Addendum for the Veo request documents (draft)

The orchestrator adds this text on branch `veo-media-requests`, as a new section at the top of
`docs/media/veo-video-requests.md` §2 and `docs/media/veo-video-requests-batch-2.md` §2, and changes the "Camera,
view, background" row and acceptance criterion 5 to match. Every image prompt's "plain dark backdrop" and the house
style sentence change with it (the prompt hashes change, so the per-clip `prompt_sha256` values are recomputed
there).

```markdown
### Background colour (from 2026-11-30, replaces the dark slate-indigo backdrop)

Every clip and every start picture (pin) is made on **one flat rose-magenta backdrop, `#FF00AA`
(sRGB 255, 0, 170)**. The game removes this colour to show the unit inside a clear glass bubble, so the backdrop
must be easy to remove and the unit must contain none of it.

Prompt wording (replaces "plain flat uniform dark slate-indigo studio backdrop (#0B101B) …"):
"on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no
shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front".

Why this colour: it was measured against every colour of every existing unit clip and the colours named in the
batch-2 prompts. It keeps the largest distance from all of them. Green is used by the Sylvan Swarm and the Rhino
Beetle, blue by the Enclave's portals, and pure magenta (#FF00FF) by the Psi Grey's glow.

Rules (a clip that breaks one is refused by the baker and must be re-created):

1. One even colour to every edge, in every frame: no gradient, vignette, darker corners, texture, banding, flicker
   or glow. The baker measures the border; it must be within a small tolerance of #FF00AA (a near shade such as
   #FF0080 or #E0009A is accepted; pure magenta #FF00FF is not).
2. No floor, ground plane, horizon, pedestal, reflection or cast shadow. The unit floats in front of the colour.
3. The unit is lit by neutral white light. No pink or magenta rim light, reflection or spill on the unit.
4. The unit has no pink, rose or magenta parts, lights or effects. Violet, red and orange are fine.
5. The whole unit, with weapons, legs and effects, stays inside the frame with a margin of at least 5 % of the
   frame height on every side, in every frame. Smoke, bloom and haze stay on the unit and do not reach the edge.
6. The start picture (pin) uses the same backdrop. A clip made from an old dark-backdrop pin keeps the dark
   backdrop and is refused.

Everything else in this document is unchanged: model, 16:9, 720p, 4 s, 24 fps, audio, static camera, loop pinning,
hand-in format and attempt records. Criterion 5 of the acceptance list now reads: "Plain backdrop: one even
rose-magenta #FF00AA to every edge, as in the background rules above."
```

The Tripod's framing conflict (F-8) is settled separately before its clip is requested: the raised bubble needs the
upper body framed in the bubble's centre, and the batch-2 prompt asks for the whole walker.

---

## 13. Out of scope and recorded decisions

- **Closed-form or Bayesian refinement of the edge band:** deferred. Add it by amendment only if the contact sheet
  shows edge defects (hair, smoke, thin antennae) that distance keying cannot fix. The keyed trimap already exists
  for it.
- **Learned matting:** rejected (§4).
- **Per-clip keys:** supported by data (`per_clip`), used only with the owner's word (S-2). Example: a future unit
  that must be pink is shot on another key.
- **Structures:** keyed like units when the owner re-creates their videos. Otherwise they are all `Opaque` as a
  class, with no mix within the class (S-6).
- **Burrowed dirt clips** (`burrow_scorpion-burrowed`): `per_clip: Opaque`, as on the branch. The flat burrowed disc
  shows them as media.
- **Git LFS, release-artifact atlases, or baking at build time:** out of scope. Each changes the clone, CI and the
  charter's runtime-asset tests. If §8's policy proves insufficient, an owner question is the place for it.
- **The old atlases on `main`** stay opaque and in use until WP-M4. No v2 matte is ever applied to a dark-backdrop
  clip: T-1 proves it would be refused.
- **The bug register:** WP-R records B-261 (reserved by the orchestrator; B-258 and B-259 went to the funnel plan, B-260 to WP-W2): "baked matte hollows dark unit parts (branch
  only, never on `main`)", closed by WP-M4. This follows the review's note on charter §8.
- **`pulse_bot` `duration_ms`** (F-14): the re-bake records each clip's real length. WP-M4's evidence lists every
  playback period that changes.

---

## 14. Risks

| # | Risk | Mitigation |
|---|---|---|
| K-1 | The generator does not render a flat `#FF00AA` (gradient, vignette, wrong shade) | R-1 and R-2 refuse loudly; the owner re-creates. The tolerance admits normal drift. If most clips fail, S-3 applies |
| K-2 | Magenta spill on silver and gold units reads pink in the glass | Prompt rule 3; band-limited despill (D-7); the contact sheet on sand shows it before commit |
| K-3 | A coming unit has pink or magenta parts | R-4 refuses; a `per_clip` key with the owner's word |
| K-4 | Rust scaling looks softer or sharper than swscale | WP-M1 records the RGB difference and shows a sheet; the kernel is a design choice, fixed once |
| K-5 | The 28 untagged clips used a different matrix than assumed | WP-M1 compares both matrices on one untagged clip against today's atlas and records the choice; the new videos are re-checked |
| K-6 | T-2's reference is itself wrong on smoke or translucent effects | S-7; the reference is shown on the contact sheet next to the matte |
| K-7 | Bake time grows (Rust scaling, full-frame OKLab) | Measured in WP-M1 and WP-M2; bake time only, no runtime cost |
| K-8 | The owner's videos arrive piecemeal | `--changed-only` re-bakes; glass waits for the whole roster (S-6) |

---

## Amendment 1 (orchestrator, 2026-11-30): U-3 is replaced by what unmixing guarantees

WP-M2 showed U-3 (§6) contradicts D-5 and D-6: the ramp maps OKLab distance to alpha, and D-6 never lowers it, so a
straight mix `α·F + (1 − α)·K` with `|F − K| > t₁` is opaque once its distance reaches `t₁` and over-opaque below
that. Neither `α` nor `F` is recoverable for any colour R-4 admits, so U-3 as worded cannot pass for a correct matte.

- **U-3 now reads:** on a grid of at least seven foregrounds (dark, light, saturated, near separation) and at least
  21 mix fractions, (1) ramp alpha never falls as the mix fraction rises; (2) a mix the ramp calls backdrop lies
  within the noise floor `t₀`; (3) the pure foreground is opaque and exact; (4) the stored pixel composited over the
  measured key returns the observed colour within 2/255.
- **Why this is enough for now:** (4) means no edge pixel invents colour; the cost is an edge up to one ramp width
  more opaque than the true mix, carrying some key-ward tint that the D-7 despill band limits. WP-M4's contact sheet,
  over the game's own ground and the glass, is where the owner judges it.
- **Exact recovery** needs a local foreground estimate, which stays §13's deferred refinement. If the WP-M4 sheet
  shows magenta fringes the owner rejects, that refinement becomes a work package before WP-M4 commits atlases.
- WP-M2's other recorded decisions (measurement at the bake's scale, despill scale after unmixing, R-4 counting
  forced-opaque key pixels, the spec hash excluding `per_clip`) are accepted as built.

## Amendment 2 (orchestrator, 2026-11-30): edge refinement before the re-bake (WP-M2b)

**Decision.** Amendment 1 left the edge to the owner's WP-M4 sheet. WP-M3's synthetic sheet
(`~/scratch/matte-wp-m3/synthetic/sheet/pulse_bot.png`) already shows the cost: a one-pixel rose-magenta rim around
every silhouette and hole, over the ground, over black and over the checkerboard. The orchestrator does not send a
sheet with a visible defect to the owner. A new package, **WP-M2b**, comes after WP-M3 and before WP-M4. It replaces
D-7's handling of the edge band and turns §13's "closed-form or Bayesian refinement" into the simpler method below.
The method is a single-pass estimate, not the deferred solver. §13's solver stays deferred for what this method
cannot reach (A2.6).

### A2.1 Why the rim is magenta (three causes, measured or derived)

1. **Opaque mixed pixels are never unmixed.** The ramp maps distance to alpha (D-5), and D-6 makes every pixel at
   `d ≥ t₁` opaque. A grey edge pixel (`|F − K|` ≈ 0.35) that is only 20 % unit already lies past `t₁` ≈ 0.06. So
   the one-pixel transition layer, which the 2.5× area downscale and 4:2:0 chroma create, is stored as an opaque
   mix of unit and key.
2. **The despill skips these pixels.** The scale `clamp(1 − d / separation_min, 0, 1)` is 0 for every pixel at
   least 0.09 from the key, which includes these mixes. The scale protects genuine red parts by distance alone, and
   distance cannot tell a red part from a grey part tinted by the key.
3. **The unmixing space does not match the mixing space.** The canonical decode's area scaler (D-1) averages
   **encoded** sRGB bytes, and 4:2:0 chroma is averaged in encoded Y′CbCr, a linear transform of encoded R′G′B′. So
   every mix the bake itself creates is linear in encoded values. D-7 unmixes in linear light. Worked example: grey
   `#808080` at α = 0.5 over `#FF00AA`, mixed in encoded values, then unmixed in linear RGB with the **true** α,
   returns `(62, 90, 123)`, a violet-blue and not grey. Ramp pixels that are unmixed still carry a key-ward error.

The visible fringe is cause 1 with cause 2. Cause 3 adds a tint to the ramp pixels. A local foreground estimate
fixes 1 and 2, and changing the unmixing space fixes 3.

### A2.2 Survey: edge colour in production keyers

| Approach | How it treats the edge | Fit here |
|---|---|---|
| **Known-backdrop compositing equation** (Smith and Blinn 1996, "Blue Screen Matting", SIGGRAPH) | `C = αF + (1 − α)B` gives 3 equations in 4 unknowns per pixel, even with `B` known, so a prior on `F` is needed | This is the model. Our `B = K` is measured per clip (D-3), so only a prior on `F` is missing |
| **Bayesian matting** (Chuang, Curless, Salesin and Szeliski 2001, CVPR) | Local Gaussian colour clusters for F and B, solved iteratively per pixel | Iterative in floats, with clusters from a summation order: rejected for D-1 and D-10 |
| **Closed-form matting and its foreground reconstruction** (Levin, Lischinski and Weiss 2008, IEEE PAMI) | α from a sparse matting Laplacian; F and B then from a smoothness-regularised least-squares solve | A large sparse float solve per frame whose result depends on the solver's order: stays deferred (§13) |
| **Fast multi-level foreground estimation** (Germer, Uelwer, Conrad and Harmeling 2020, ICPR; `pymatting`) | Given α, F is found by a coarse-to-fine iterative smoothing solve | Needs α given, and ours is the biased ramp. Iterative in floats. Rejected |
| **Sample selection from known regions** (Wang and Cohen 2007, "Optimized Color Sampling for Robust Matting", CVPR; Gastal and Oliveira 2010, "Shared Sampling for Real-Time Alpha Matting", Eurographics) | For candidate F (and B) samples from nearby known regions: `α = (C − B)·(F − B) / ‖F − B‖²`. Keep the sample with the smallest chromatic distortion `‖C − (αF + (1 − α)B)‖` | **Adopted, simplified.** Our B is known exactly, so only F is sampled. One projection per candidate, in integers, with no iteration |
| **"Nearest opaque interior colour"** (edge extension: Nuke's IBK stack `IBKColour` and `EdgeExtend`, Photoshop's *Decontaminate Colors*) | Pushes interior colours outward over the edge and uses them as the edge's F | The zero-order form of the above. It is wrong across colour boundaries, so the best-fit selection replaces "nearest" |
| **Classic despill limiters** (Vlahos colour-difference patents, e.g. US 4,344,085, 1982; Brinkmann, *The Art and Science of Digital Compositing*, 2nd ed., 2008, spill suppression) | Clamp the key channel by the others: `G′ = min(G, max(R, B))` or `min(G, (R + B)/2)` for green, `B′ = min(B, G)` for blue. For a red-blue key like ours the analogue limits `min(R, B)` by G | Global: it would also clamp a genuine red or violet part (D-7). **Adopted in local form:** the key-ward chroma of an edge pixel is clamped to that of its **own sampled foreground** (Keylight's "screen replace" idea), so a red part is limited by red |

**Choice.** Sample selection with a known backdrop. Candidates are nearby opaque interior pixels, "donors". Alpha is
the exact integer projection onto the donor-key line, and the fit is accepted when it explains the observed colour
within the clip's noise plus one JND. After that, F is unmixed in encoded values, and the despill clamps the
key-ward chroma to the donor's. Everything is integer arithmetic, or the exact `f32` operations and tables of D-1.
Nothing iterates, so the result is bit-identical on every host. The cost is about 169 candidates per rim pixel at
bake time only.

### A2.3 Definitions (per frame, after D-6)

D-4 to D-6 run unchanged and give the **D-6 alpha** `α₆` and the classes. Distances are Chebyshev (8-connected), as
`grid::reach` measures them.

- **Edge set** `E = {p : α₆(p) < 255}`: the ramp pixels of the background and the holes, transparent or not.
  Unit and forced-opaque pixels have `α₆ = 255` and are never in `E`.
- **Depth** `δ(p)`: the Chebyshev distance from `p` to `E`, capped at `foreground_radius_px + 1`. Pixels of `E`
  have depth 0.
- **Rim** `R = {p : α₆(p) > 0 and δ(p) ≤ despill_band_px}`. This is exactly D-7's despill band, plus the ramp
  pixels themselves. It contains every pixel with `0 < α₆ < 255` and the opaque pixels up to `despill_band_px`
  deep. Nothing outside `R` changes: pixels deeper than `despill_band_px` keep their bytes exactly, as today.
- **Donors** `D = {q : class Unit, δ(q) ≥ 2, d(q) ≥ separation_min}`. These are opaque unit pixels that do not
  touch `E` (the layer at depth 1 is the mixed fringe WP-M3 saw) and that are clearly separated from the key (R-4's
  premise). Donors are read from the **observed** frame, before any change.
- **Candidates of** `p`: the donors inside the `(2·foreground_radius_px + 1)²` window centred on `p`.

### A2.4 The fit (integer, per rim pixel)

The pixel's observed encoded colour is `C`, a donor's is `Q`, and the clip's measured key in encoded bytes is
`K₈ = srgb_from_oklab(K)`, quantised once per clip. With integer vectors `w = C − K₈` and `v = Q − K₈` (each
component in −255 to 255):

- `vv = v·v`, `wv = w·v` and `ww = w·w` in `i64`. `vv > 0` always, since `d(Q) ≥ separation_min`.
- **Alpha:** `a = clamp(wv, 0, vv)` and `α_fit = ⌊(510·a + vv) / (2·vv)⌋`, which is `round(255·a/vv)` in exact
  integers.
- **Distortion:** the residual `‖w − (a/vv)·v‖²` times `vv`, that is `ww·vv − a·(2·wv − a)`. It is exact in `i64`,
  and all values stay below 2⁴¹. Candidates are compared by this distortion divided by `vv`, cross-multiplied in
  `i128`, so the comparison is exact.
- **Acceptance:** the fitted mix `M = K₈ + round(α_fit·v/255)`, per channel in integers, is converted to OKLab with
  the D-1 tables. The candidate is **acceptable** when `|OKLab(C) − OKLab(M)| ≤ t₀ + rim_fit_margin`, that is,
  when the two-colour model explains the observed pixel within the clip's own noise floor plus one JND.
- **Selection:** among acceptable candidates, take the one with the **largest depth** (purest), then the smallest
  distortion, then the smallest Chebyshev distance to `p`, then the lowest scan index. Each key is an integer or an
  exact rational, so the order is total and host-independent. Preferring depth means a soft clip's tinted pixels at
  depth 2 explain themselves only when no deeper donor explains them better.
- **Snap to the noise floor:** with `s = t₀ / d(Q)`, an exact `f32` division, `α_fit ≥ 255·(1 − s)` becomes 255
  and `α_fit ≤ 255·s` becomes 0. A mix fraction whose displacement along the donor-key line is within the clip's
  noise cannot be told from a pure pixel. So a rim pixel whose colour equals its donor's is always 255, which is the
  F-1 guarantee at the rim (U-9). The snap uses only the measured `t₀` and adds no constant.

### A2.5 Alpha, colour and despill of a rim pixel

Each rim pixel falls into exactly one of three cases. Each case is counted per frame, and the counts go to the
contact-sheet summary and `matte_check`'s output.

| Case | Alpha stored | Colour F stored (encoded, then despilled) |
|---|---|---|
| **Fitted:** an acceptable candidate exists | `α = min(α₆, α_fit)` | `F = clamp(K₈ + round((C − K₈)·255/α))` per channel; `F = C` at `α = 255`; nothing at `α = 0` (padding writes it) |
| **Unfitted:** candidates exist, none acceptable (three-colour junctions, 4:2:0 chroma at a colour boundary) | `α₆`, unchanged | the same encoded unmix with `α₆` |
| **No donor:** no candidate in the window (parts thinner than about 3 px at bake scale, wide translucent smoke or glow) | `α₆`, unchanged | the same encoded unmix with `α₆` |

**Despill (replaces D-7's distance scale in the rim).** With `û` the key's OKLab chroma direction (D-7) and
`κ(X) = (a_X, b_X)·û` the **key-ward chroma** of a colour:

- **Fitted and unfitted pixels:** the limit is `λ = max(0, κ(Q*))`. For a fitted pixel `Q*` is its selected
  donor. For an unfitted one it is the candidate with the smallest distortion, chosen by the same order without
  acceptance. When `κ(F) > λ`, the excess `(κ(F) − λ)·û` is subtracted from F's chroma in OKLab, and the result is
  converted back with `srgb_from_oklab`. There is **no distance scale**: a rim pixel is never more key-ward than
  the foreground it was sampled from, however far it lies from the key. A red part's rim is limited by red, so it
  keeps its red (D-7). A grey part's rim is limited by grey, so the magenta goes.
- **No-donor pixels:** D-7 as built in WP-M2, with the scale `clamp(1 − d(F) / separation_min, 0, 1)` on the
  unmixed colour. Without a foreground sample, nothing can tell spill from a red thin part, so the WP-M2 behaviour,
  which does not grey, stays. These pixels are counted, and §13 keeps the solver for them.
- Pixels outside `R` are never despilled. Donors deeper than the band keep their bytes, including any magenta
  light reflection on them (K-2 stays a prompt rule).

**Unmixing moves to encoded values everywhere.** The only unmixing left is the encoded one in the table above, since
every pixel with `0 < α₆ < 255` lies in `R`. `refine::unmix`'s linear form is removed. The game still composites the
stored straight `(α, F)` in linear light. That is correct, because `α` is coverage and `F` a colour, whatever space
the clip mixed them in. Only the **inverse** model has to match how `C` was formed (cause 3).

**Coverage.** R-5 still judges `α₆`, the rule's definition. The recorded `coverage_permille` counts the **stored**
opaque pixels after refinement, so WP-M3's check, that the atlas's opaque share equals the record, stays true.

### A2.6 D-6, T-2 to T-8 and U-3: what still holds

**D-6 is kept, and its scope is stated.** D-6 forbids *topology* (connectivity, darkness, position) from removing
opacity. That rule fixed F-1, where background was carried deep into the unit. Refinement adds no topology rule. It
may **lower** α only:

- on rim pixels, at most `despill_band_px` deep;
- where a donor of at least depth 2 is nearby;
- where the two-colour model with that donor explains the observed colour within `t₀ + rim_fit_margin`.

It never raises α (`min(α₆, α_fit)`), and it never touches a pixel deeper than `despill_band_px`. A pixel whose
colour equals its donor's snaps to 255 (A2.4), so a dark plate touching the edge keeps every pixel (U-9). D-6's
bullet "a pixel with `d ≥ t₁` is opaque, always" therefore now reads: "... opaque, always, **outside the rim**; on
the rim it is opaque unless an accepted foreground fit (Amendment 2) shows it is a mix with the key".

**Tests restated, not loosened.** Each change below follows from the definition above, not from a test result.

- **T-4, first part, now reads:** every pixel with `d ≥ t₁` farther than `despill_band_px` from every pixel with
  `d < t₁` is opaque. This is sound: `α₆ < 255` implies `d < t₁`, so such a pixel is outside `R`. The second part
  (every reference-interior pixel with L < 0.35 is opaque) is unchanged, so the F-1 guard on real data stays.
- **T-3 now reads:** the same check inside the reference silhouette **eroded by 1 px**. A pixel about half covered
  lies on both sides of 128 between two correct mattes. A refined straight edge whose coverage is near one half
  would otherwise be a long 4-connected run of "holes". The `shock_golem` torso hole (30 × 30 in WP-M3's tamper test)
  is still caught.
- **T-2, T-5 (minimum), T-6 and T-8:** unchanged. The reference interior is eroded by 2 px and lies deeper than the
  rim's lowered pixels whenever the matte's α = 0 boundary lies outside the reference's half-alpha boundary, which
  holds because `t₀` is far below a half mix. Stop rule S-11 covers the other case.
- **T-5 (mean):** unchanged bound. Refined edges are close to true coverage, which is what the binarised reference
  approximates, so the margin should grow. WP-M2b asserts strictly below WP-M3's 0.0078 on WP-M3's fixture and
  records the value.
- **T-7:** unchanged. A fitted alpha moves by `n / d(Q) ≤ n / separation_min` per noise step of colour, which is
  less than the ramp's `n / (t₁ − t₀)`, since `separation_min` (0.09) > `soft_width` (0.05). Donor changes from a
  moving edge come with colour changes of the pixel itself, which T-7 excludes. If T-7 fails anyway, S-11 applies.
- **U-3 (Amendment 1's form):** clauses (1) to (3) are unchanged. In clause (4) and in the construction of the
  straight mixes, the mix and the composite are taken **in encoded sRGB values**, the space the decode mixes in
  (A2.1, cause 3). Clause (4) holds before the despill, and for a straight two-colour mix the despill removes
  nothing, because F equals the donor colour and has no excess over it.

**What Amendment 1's "exact recovery stays deferred" now means.** Exact recovery, within quantisation, is delivered
by WP-M2b for every **fitted** rim pixel (U-8). It stays deferred, as §13's closed-form or Bayesian refinement, for:

- **no-donor** pixels: thin parts and wide translucent effects;
- **unfitted** pixels: three-colour junctions. These keep `α₆` with the donor-limited despill, so their colour is
  clean, but their alpha keeps up to one ramp width of excess.

§13's bullet stands for those cases, and its trigger is now the counts of A2.5 on the WP-M4 sheet.

### A2.7 Data, hash and provenance

Two fields join D-2's `matte` block. Both are global, validated and hashed; neither is fitted to a clip.

```ron
    foreground_radius_px: 6,   // donor search window radius around a rim pixel (Amendment 2)
    rim_fit_margin: 0.02,      // OKLab: a fit is accepted within t₀ plus this (one JND)
```

- **`foreground_radius_px: 6`.** A donor lies at depth 2 or more, and the rim reaches depth `despill_band_px` (3).
  Twice the band lets every rim pixel on a straight or convex edge, including a ramp pixel at depth 0, see at
  least five rows of donors (depths 2 to 6) on its own side. It is a geometric consequence of the band width, chosen
  before any measurement. `validate` refuses `foreground_radius_px ≤ despill_band_px` or above 16
  (`MatteError::SpecOutOfRange`; a new variant only if the ordering needs its own message, as
  `SpecCoverageOrder` does).
- **`rim_fit_margin: 0.02`.** One JND in OKLab (§3.1). The fit's residual is the colour the model fails to explain.
  Above the clip's own noise `t₀`, a residual below one JND cannot be seen. `validate` requires `0 < rim_fit_margin
  < separation_min`.
- **`MATTE_ALGORITHM_VERSION` 2 → 3**, and `HashedSpec` gains both fields. Every keyed `spec_sha256` changes. No
  committed record is keyed (WP-M3's survey: 0 keyed states), so no file in the repository changes. A scratch atlas
  baked by version 2 is re-baked by `rebake --changed-only` (D-10).
- **Provenance:** format 3 unchanged, with no new field. The A2.5 counts are diagnostics in the contact sheet and
  `matte_check`, not records.
- S-3 extends to both new fields. They change only by amendment, citing a physical measurement.

### A2.8 Tests (red first)

The tests are written first and run against algorithm version 2, and their failing values are recorded in the
evidence before the implementation starts. The commit that lands carries tests and implementation together.

**The edge fixture (new, synthetic, never under `assets/`).** It is a static 1280×720 frame on the house key, read
from the shipped style as WP-M3 reads it, with hard (binary) edges. It holds:

- the shaded grey body with a hole;
- the dark plate on the silhouette edge (F-1);
- a red part `(200, 40, 30)` and a violet part `(143, 0, 255)` that both **cross** the silhouette edge (WP-M3's red
  disc is interior);
- a 5-source-pixel (2 px at bake scale) grey antenna, the no-donor case.

Its **ground truth at bake scale** is known exactly. The coverage mask (255 unit, 0 key) and the premultiplied
encoded colour are run through `canonical_decode::area_scale::AreaScaler` with the bake's decode geometry (1280×720 to
512×288). That gives `α_t` and `F_t = scaled(mask·colour) / α_t`. It is built through two paths:

- **library:** `AreaScaler` output fed to `matte::key_clip` directly, with no codec, so every edge is an exact
  encoded-space two-colour mix;
- **bake:** the frame repeated as a lossless 4:2:0 H.264 clip (WP-M3's `encode_clip`) through `bake-unit-videos` at
  512 px, carrying real 4:2:0 chroma. A static clip makes the seam repair the identity (**verify**: blending
  identical frames returns them byte for byte; if not, the truth is taken from frame 0 and the test reads frame 0).

**Unit tests (`matte/rim.rs`, `matte.rs`):**

- **U-3:** Amendment 1's form with encoded mixes (A2.6).
- **U-8 exact recovery at the rim:** a frame with an interior of foreground F, a one-pixel rim of the encoded mix
  `αF + (1 − α)K` and the key beyond. It uses U-3's seven foregrounds and 21 fractions. Every rim pixel is fitted.
  Above the snap, `|α − α_true| ≤ 1` step and F is within 2/255 per channel. Below the snap, α = 0. Above `1 − s`,
  α = 255.
- **U-9 refinement never removes a pixel that is its own foreground:** U-4's dark plate and a grey box. Every pixel
  equal to a donor colour is 255. No pixel deeper than `despill_band_px` changes a byte. No pixel's α exceeds `α₆`.
- **U-10 integer fit and order:** hand-computed `α_fit` and distortion for three triples. A tie broken by depth, then
  distortion, then distance, then scan index. The alpha, distortion and order keys use no float (only the acceptance and the snap
  do, with D-1's exact operations), pinned by a grep test in the style of U-2.
- **Spec:** both fields validated (each refusal), `HashedSpec` changes with each field and with the version.

**Integration tests (`matte_v2_tests.rs`, `Slow`, selected as today):**

- **E-1 rim chroma bound (library and bake paths).** For every visible rim pixel with `α_t > 0`:
  `κ(F_stored) ≤ κ(F_t) + 0.01` (half a JND, which also covers one 8-bit quantisation step of the despilled
  colour). Version 2 fails this on the fringe. The largest excess is recorded.
- **E-2 composite against the ground truth.** Composite the stored `(α, F)` and the truth `(α_t, F_t)` in linear
  light, as the game does, over the sheet's ground colour and over black. The per-pixel OKLab difference over the
  rim band of the truth (pixels within `despill_band_px + 1` of a truth pixel with `α_t < 255`) has mean ≤ 0.01 and 99th percentile ≤ 0.04 (two JND). The ten worst pixels are printed. On the library
  path the 99th percentile must also be ≤ `t₀ + rim_fit_margin`, since every edge there is an exact two-colour mix.
  Version 2's value is recorded first and expected far above both bounds (the fringe).
- **E-3 genuine red and violet are not greyed (D-7).** For rim pixels of the red and violet parts with
  `α_t ≥ 0.5`: `κ(F_stored) ≥ κ(F_t) − 0.02`, and the OKLab chroma magnitude is at least 0.9 of the truth's.
- **E-4 the cases are counted and the no-donor case is confined.** On the bake path, no-donor pixels lie only within
  `foreground_radius_px` of the antenna, and fitted pixels are at least 90 % of the rim pixels away from the antenna
  and the plate junction. All three counts are printed and recorded in the evidence.
- **T-2 to T-8 (WP-M3's fixture and tamper cases):** green with T-3 and T-4 as restated (A2.6). T-5's worst mean
  error is strictly below 0.0078, and the value is recorded. Every tamper case is still caught.
- **T-11 rim chroma on every keyed atlas (`matte_check`, new, runs wherever T-2 runs).** Every visible pixel within
  `despill_band_px` of a stored α = 0 pixel has `κ ≤ λ_ref + 0.01`. `λ_ref` is the largest `κ` among the stored
  colours of reference-interior pixels within `foreground_radius_px`. A pixel with no reference-interior pixel in
  that window is not bounded by T-11. It is E-4's no-donor case, and it is counted and printed. This is the reference-side witness of E-1 for real clips, where no truth exists. With today's 0 keyed
  states it runs on the synthetic fixtures only, and on the owner's clips in WP-M4.
- **The contact sheet:** the summary adds per keyed state the counts fitted, unfitted and no-donor, and the T-11
  worst excess. The WP-M2b evidence carries before and after sheets of both fixtures, tile for tile.

### A2.9 Work package, order and stop rules

- **Order:** WP-M1 → WP-M2 → WP-M3 → **WP-M2b** → WP-M4. WP-M2b starts from `main` after WP-M3 merges, in worktree
  `matte-wp-m2b` with `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/matte-wp-m2b`. Fixture bakes and sheets go
  to `~/scratch/matte-wp-m2b/`.
- **Files and size:** §9's row. Expect about 450 production lines and 650 test lines. `matte/rim.rs` holds A2.3 and
  A2.4, and `refine.rs` keeps padding and calls the rim. Every function stays within 100 lines, and the window
  search carries a `PERFORMANCE RATIONALE` only if it departs from the plain loop over candidates.
- **Hand-back:** `cargo gate quick` plus `matte_v2_tests` and the `asset_baker` unit tests. The verifier runs
  `cargo gate package`. No PNG, record, clip or simulation file changes.
- **S-9 Red first.** If E-1 or E-2 does not fail on version 2, the fixture does not show the fringe: stop and report.
  A test that cannot go red proves nothing.
- **S-10 No tuning.** If E-1 to E-4 or T-2 to T-8 fail with the method as specified, report the numbers and the
  sheet. Do not change `foreground_radius_px`, `rim_fit_margin`, the donor depth 2, the snap or a test bound to make
  it pass. The orchestrator decides by amendment.
- **S-11 D-6 at the rim.** If T-2, T-4 (second part), T-5 (minimum) or T-7 fails on either fixture because a rim
  pixel was lowered, stop. That is the F-1 risk, which this amendment argues cannot occur.
- **S-12 (WP-M4).** If more than 5 % of an owner clip's rim pixels are no-donor or unfitted, the matte does not
  refuse (D-9's rules are unchanged). The orchestrator takes those sheet rows to the owner together with §13's
  deferred solver as the remedy.
- No bug number (no keyed atlas exists on `main`, so nothing shipped is wrong) and no owner question is needed: the
  method changes no owner decision, and the WP-M4 sheet is still the owner's review.

## As built

### WP-R (step (a)), branch `matte-wp-r`

- **Cherry-picked, authorship kept:** `43ff71b9` (pillar WP1), `ffa5fd0e` (WP2), `8a2828dd` (WP3) and `2e50d595`
  (the `bend: None` test fix), in that order, onto `main` at `d828222e`. All four applied without conflict and
  compile on today's `main`; none of them needs the pillar material, the shader or the glass.
- **Fix-up commit:** `cargo fmt`; F-12 (`validate_raised_body` moved onto the converted `UnitArchetype`, called
  after `into_archetype`, using `UnitArchetype::drawn_radius`, so the second copy of the rule and its unreachable
  `BuildingDome` arm are gone; `validate_hull_turning` has its doc comment back).
- **Decision: no production archetype carries `raised_body`** (this plan's WP-R acceptance). `43ff71b9` authored
  the Tripod's block in `units.ron`; WP-R leaves `units.ron` as on `main`, and the owner-tuned block moves into
  the new test fixture `crates/client/tests/data/raised_body_fixture.ron`. Two tests that read the block from the
  shipped catalog were rewritten: U-1's `shipped_catalog_has_no_raised_body_and_an_authored_block_loads`
  (`sim_core`, pins the absence, then loads the block on a shipped unit sphere through the loader and checks the
  loader's `drawn_radius` refusal) and I-1's
  `i1_raised_looks_follow_catalog_files_and_shipped_catalog_raises_nothing` (`client/tests/runtime_assets_tests.rs`,
  authors the fixture on a temporary catalog copy and edits it). The raised plan's Amendment 1 records this.
- **Left out (later steps):** everything of `e40ef757` (pillar shader, `MistPillarMaterial`, pillar children,
  `ShellUniformGpu::body`, `lower_glass_hit_glow`, `raised_body_gpu_tests.rs`, the raised S-1, S-2, I-2, I-5 tests
  and `support/raised_fixture.rs`), all glass and matte commits, the 36 PNGs and every lab. The branch's
  `raised_body_fixture.ron` format (host, small and attacker slugs for the GPU tests) is replaced by WP-R's,
  which holds the block itself; WP-P extends it.
- **Numbering:** the branch's `closed/0153-thermal-tripod-raised-media.md` is
  `closed/0157-thermal-tripod-raised-media.md`; on `main` it is cited by the raised plan, its README row and its
  evidence. The branch's other citing files (`2026-11-28-natural-soap-film-glass.md`, its evidence, and
  `docs/evidence/raised-bubble-glass-lab/README.md`) are not on `main` yet: WP-G1 renumbers them when it lands
  them. B-261 is recorded in `DESIGN.md` §4. No other bug or question number was taken.
- **Records:** the raised plan from the branch with Q0157, the rebased and landed hashes (F-11) and Amendment 1;
  its README row (`Partly done`); [`docs/evidence/2026-11-28-raised-bubble-mist-pillar.md`](../evidence/2026-11-28-raised-bubble-mist-pillar.md)
  rewritten for what landed; `DESIGN.md`'s bubble row.

### WP-M0 and WP-M1, branch `matte-wp-m1` (and `matte-wp-m0-veo-docs` for the request documents)

**WP-M0 (data and documents; short note, commit `61d1419f` on `matte-wp-m1`).**

- `media_style.ron` `style:` carries the §12 wording ("on a solid flat rose-magenta chroma-key background
  (#FF00AA), evenly lit from edge to edge, …; the subject lit by neutral white light from the front").
- **Decision (scope widened, recorded here):** five action texts and four authored Idle prompts (`units.ron`) said
  "The plain dark backdrop stays unchanged" or "plain dark backdrop", which would contradict the key colour inside
  the same prompt; they now say "plain backdrop".
- **Decision:** `max_prompt_chars` 1024 → 1200. The new sentence is 101 characters longer, and 1024 was a project
  choice (the model's own limit is unpublished); the longest composed prompt is now 1125 characters.
- **D-2 verified:** `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl` prints the same report before
  and after the change (34 of 34 verified). Provenance and the audit read a clip's `prompt_sha256` from its ledger
  line, never from the live style; `import-handin` compares a hand-in with the catalog prompt at import, so future
  hand-ins must send the new text. No recorded hash had to change on `main`. `unit_prompts_golden.txt` (the
  prompt-hash guard of `prompt_tests`) was re-taken from `build_action_prompt`.
- **The request documents do not exist on `main`.** `docs/media/veo-video-requests.md`, `…-batch-2.md` and its
  JSON twin live only on `veo-media-requests` (`f14edc0a`), whose catalog also carries the batch-2 prompts the
  documents quote. The addendum was therefore applied on a new local branch `matte-wp-m0-veo-docs` from
  `origin/veo-media-requests` (commit `fe58874c`, not pushed): the §12 section at the top of both §2s, batch 1's
  background row and criterion 5, batch 2's §4.3 backdrop rule, the same catalog edit as above, and every prompt
  and image prompt with its `prompt_sha256` and character count recomputed. All 144 clip prompts of the JSON twin
  and batch 1's `colossus_mech` Walk equal what `generate-veo --dry-run` prints on the edited catalog (the polish
  pass planned against an empty ledger and install folder, as its §8 did); the 59 image prompts and the escort
  prompt, which no code composes, got the same two substitutions. The orchestrator decides how that branch reaches
  `veo-media-requests`; when both reach `main`, `unit_prompts_golden.txt` is re-taken once more.
- Q0156 was already filed and answered; nothing was filed.

**WP-M1 (canonical decode; commit `71f55f5c`).** As D-1 and D-10, with these details:

- `canonical_decode` (`yuv`, `area_scale`, `colour`, `colour_tables`): `ffprobe` refuses anything but 8-bit 4:2:0
  H.264 (`yuv420p`, or `yuvj420p` as full range) and a stream whose packet timestamps leave the rate grid by more
  than half a tick of the time base (a Matroska millisecond clock rounds 1/15 s; that is not a variable rate).
  **Deviation:** the timestamps are the packets' (`-show_entries packet=pts`, sorted), not `-show_frames`, which
  would decode every clip twice (0.9 s per clip); the decode then checks that FFmpeg wrote exactly one frame per
  packet. Chroma is upsampled by a bilinear filter in quarters that honours `chroma_location` (all six sitings;
  unspecified = H.264's `left`).
- **Stills.** Review's framed sheet and `loop-check` frame the start picture (PNG or JPEG) through the bake's path,
  so a still is read by the `image` crate and cropped and scaled by the same Rust code (`DecodedSource::Still`).
  FFmpeg never touches it; no shipped atlas is baked from a still.
- The scaler's second pass accumulates in `u64` (the first in `u32`, as D-1's rationale says); the plan's
  `PERFORMANCE RATIONALE` block is in `AreaScaler::new`.
- The OKLab matrices and the tables are `f32` constants; the Newton cube root is within one ulp of the correctly
  rounded root on 1.3 million inputs (U-2), and scales subnormal and very large inputs by exact powers of two.
- Provenance keeps `format_version` 1: `StateProvenance.decode` (`decoded_sha256`, `decoder`, `source`) is
  defaulted and written only when present, like `seam`, so every committed record keeps its bytes. WP-M2 moves
  to v3 as D-10 says. `verify_decoded` is the S-1 check (`DecodeError::DecodedHashMismatch` names both decoders);
  `bake_integrity_tests`' per-atlas re-decode waits for WP-M3, since no committed record has a decode yet.
- `BakeFraming::ffmpeg_filter{,_supersampled}` became `crop_rect` and `decode_geometry{,_supersampled}`, with the
  filters' geometry kept and pinned by unit tests.
- Tests: U-1 and U-2 (unit tests in the modules), T-9 (`provenance_tests::t9`, `shock_golem_idle`: two bakes
  byte-identical, a fresh decode matches, a tampered record names both decoders), probe refusals and the rate
  grid, the real-clip geometry (`ffmpeg_tests::canonical`). The synthetic loop clips are now lossless 4:2:0 H.264
  instead of FFV1, and `states_without_a_seam_bake_byte_for_byte_as_before` compares against the canonical decode
  instead of FFmpeg's crop filter. `suites.ron`'s catalog rule now selects `veo_tests` and `veo_cli_tests`, which
  read `media_style.ron` and broke on WP-M0 without being selected.
- **Measurements** ([evidence](../evidence/2026-11-30-unit-matte-v2.md#wp-m1-canonical-decode-2026-11-30-branch-matte-wp-m1)):
  a scratch re-bake of `shock_golem`, `brood_mite` and `foundry_core_dome` is byte-identical across two runs, and
  `main`'s binary reproduces the committed atlases exactly; RGB mean absolute error against `main`'s atlases 1.93,
  1.83 and 1.73 levels (FFmpeg's default conversion is itself about 1.1 levels off an exact one); bake time 17.6 s
  against 11.6 s for the three (about 1.5×); K-5: BT.601 is closer than BT.709 on both untagged clips measured, so
  untagged stays BT.601 limited and is recorded as assumed. No PNG committed.

### WP-M2 (matte v2), branch `matte-wp-m2`

Built on `matte-wp-m1`. As D-2 to D-10, with these details and deviations:

- **Modules.** `asset_baker::matte` (`spec`, `measure`, `alpha`, `refine`, `record`, and a private `grid` of
  breadth-first searches) and `asset_baker::rebake`; `canonical_decode::colour` gained the inverse OKLab
  (`linear_from_oklab`, `srgb_from_oklab`, exact operations only) for the despill and the measured key's linear RGB.
- **Where the matte runs.** On the clip's own pixels at the decode geometry (512×288 for a letterbox, 512×512 for a
  centre crop), after the seam repair and before the square is completed (`ffmpeg_importer::prepare_slice`).
  **Decision:** "the native frame" of D-3 is read as the clip's kept region at the bake's scale, not the 1280×720
  source: the matte keys the frames the atlas keeps, and a second full-resolution conversion would be needed for the
  border alone. The border band, R-3's margin and every pixel size are pixels of that frame. The key is measured
  over the frames the atlas keeps, not every decoded frame. Keyed frames go on a transparent square
  (`framing::keyed_to_square`: bars `(0, 0, 0, 0)`, no feather, `bar_rgb: None`); the strip is packed with
  `imageops::replace` instead of `overlay` (from `8cec6eca`), so straight alpha reaches the PNG unblended.
- **`MatteSpec` (D-2, D-9).** The block of D-2 plus the four fixed limits of D-9 as data fields:
  `key_in_unit_clearance_px: 2`, `key_in_unit_max_share: 0.001`, `coverage_min: 0.005`, `coverage_max: 0.80`.
  `per_clip` keys are a clip stem (wins) or an atlas name. `validate` has one `MatteError` variant per rule, and also
  refuses a spec whose highest reachable ramp end `max(uniformity_p99, noise_floor_min) + soft_width` is not below
  `separation_min` (D-4's premise; 0.085 < 0.09 today). `spec_sha256` hashes the matte algorithm version
  (`MATTE_ALGORITHM_VERSION = 2`), the clip's effective key and every global parameter, but not `per_clip`, so a
  declaration for one clip does not change another's hash; the algorithm version folded in is D-10's "baker matte
  version".
- **D-6 and R-4.** Classes: unit (`d ≥ t₁`, opaque always), background, hole, forced opaque. **Decision:** R-4's
  ambiguous pixels are the silhouette's unit pixels with `t₀ < d < separation_min` **and** the forced-opaque
  pixels (D-6: "if such opaque-forced pixels exceed R-4's limits, the clip is refused"), in both cases only farther
  than `key_in_unit_clearance_px` (Chebyshev) from every background or hole pixel. The blob limit is `hole_min_px`
  (8-connected), the share limit is against the hole-filled silhouette.
- **D-7 despill. Decision:** the scale `clamp(1 − d / separation_min, 0, 1)` uses the distance of the pixel's colour
  **after unmixing** to the key. With the observed colour's distance, every unmixed edge pixel (observed near the
  key) would lose the key-ward chroma of its recovered colour, so the rim of a genuinely red or violet unit would be
  greyed, against D-7's "genuine red and violet parts are untouched". For an opaque pixel both readings agree.
- **Deviation, U-3 (the plan is inconsistent here; amendment needed).** U-3 asks the matte to recover a straight
  mix's `α` and `F` within 2/255. Under D-5 the ramp maps OKLab *distance* to alpha, so a mix of a colour farther
  than `t₁` from the key is opaque as soon as its distance reaches `t₁` (D-6 forbids lowering it), and below that its
  ramp alpha exceeds the mix fraction; neither `α` nor `F` can be recovered for `|F − K| > t₁`, which is every unit
  colour R-4 admits. U-3 as built checks what unmixing does guarantee: ramp alpha never falls as the mix fraction
  rises, a mix the ramp calls backdrop lies within the noise floor `t₀`, the pure colour is opaque and exact, and the
  stored pixel composited over the measured key returns the observed colour within 2/255 on a grid of seven
  foregrounds (dark, light, saturated, near separation) and 21 fractions. Exact recovery needs a local foreground
  estimate (§13's deferred refinement); the orchestrator decides by amendment.
- **D-9.** Every refusal names the clip and file, the frame where it applies, the rule and the measured numbers, and
  ends "re-create this video on the declared backdrop"; `BakerError::Matte` carries it, and the CLI exits non-zero
  with nothing written.
- **Provenance format 3 (D-10).** `StateProvenance.matte: Option<StateMatte>`: `Keyed { spec_sha256,
  key_oklab_milli, noise_milli, coverage_permille }` or `Opaque { reason: PerClipOpaque }`; `None` (not written)
  for a bake without a spec and for format 1 records. The branch's format 2 shape (`(params_sha256, outcome:
  Matted(…) | Skipped(…))`) reads as `StateMatte::LegacyV2` and writes back in its own shape; RON's self-describing
  reader drops struct-variant names, so the shapes are told apart by field names. The identity check accepts
  formats 1 to 3. The committed records stay format 1 (no PNG or record changed).
- **What was taken from the branch (§7).** From `6d5a8fca`: the bake plumbing (`*_with_matte` entry points of
  `ffmpeg_importer` and `provenance`, the `prepare_slice` split, `BakerError::Matte`, `MediaStyle.matte` validated in
  `load_for_catalog`, the CLI's per-state print), rewritten for `MatteSpec`; its `matte.rs`, `MatteParams` and its
  media-style block were not taken. From `8cec6eca`: `pack_strip`'s `replace`, the `rebake-provenance` CLI, renamed
  `rebake` and extended with `--changed-only` (clip bytes, matte treatment and spec hash, frame budget, seam
  repairs; `asset_baker::rebake::rebake_reasons`), seams derived from `media_style.ron` as the bakes derive them;
  and `runtime_media_tests`' C-4 (atlas format and alpha bytes on the GPU image), without its count of matted
  atlases, which waits for WP-M4. Not taken: the 36 PNGs and records, B-9, B-10 and the quality gate, the branch's
  framing-test and `bake_integrity_tests` additions.
- **The entry points without `_with_matte`** (`bake_slices`, `bake_repaired_action_videos`, `bake_with_provenance*`,
  `bake_mode_with_provenance`, the single-clip and fixture bakes) key nothing and record no matte, as before. The
  production commands (`bake-unit-videos`, the mode bake, `rebake`) always key with the shipped spec. **Consequence
  until WP-M4:** a re-bake of any of today's dark-backdrop clips through them is refused by R-1, as intended; the
  shipped atlases are untouched. Tests that bake fixture clips through the commands for framing, seams or hand-ins
  declare their unit `Opaque` in a bundle copy (`common::style_text::with_opaque_clips`).
- **Tests.** U-3 (as above) to U-7 and the spec, record and grid tests in the modules; `matte_v2_tests.rs`: T-1,
  a keyed bake through `bake-unit-videos` (canonical transparency, format 3 `Keyed` with the shipped spec hash),
  refusal and `per_clip: Opaque` through the command, transparent letterbox bars, and `rebake --changed-only`
  (unchanged inputs skipped, a full re-bake byte-identical, a parameter change re-baked with the new hash);
  `provenance_tests` reads formats 1, 2 and 3. `matte_v2_tests` is `Slow` in `suites.ron` and selected by the
  catalog and media rules.
- **T-1** ([evidence](../evidence/2026-11-30-unit-matte-v2.md#wp-m2-matte-v2-2026-11-30-branch-matte-wp-m2)): all
  23 clips of the eight review hard units are refused by R-1 under the house key (backdrops 0.395 to 0.611 from
  `#FF00AA`). With each clip's own measured dark key declared: R-2 for every clip of `cloak_gunship`,
  `shock_golem`, `pulse_bot`, `napalm_wheeler`, `sky_bastion` and `fusion_reactor_dome` (border p99 0.071 to
  0.697); R-4 for all three `brood_mite` clips (the plan's **verify** confirmed: 6,202 to 7,652 near-key pixels in a
  silhouette of about 38,000); R-3 for all three `jet_jumper` clips (a backdrop gradient at the top edge). No clip of
  these units yields an atlas.
- **Bake time (K-7).** A synthetic 1280×720, 4 s clip at 512 px letterbox, 32 kept frames: about 4.8 s keyed
  against 4.2 s opaque (`per_clip: Opaque`), so the matte adds about 0.6 s per clip.
- No PNG, record, clip or simulation file changed. No bug or question number was taken.

### WP-M3 (reference matte, T-2 to T-8, contact sheet), branch `matte-wp-m3`

Built on `main` at `6bba2d4f`. As D-11, §6 and §8.3, with these details and deviations:

- **Deviation: where the reference lives.** D-11 places it in `tests/common/reference_matte.rs`, but §6's contact
  sheet, a command of the baker binary, draws the reference-minus-matte difference and prints T-2 and T-5, and a
  binary cannot use test code. The reference is therefore the library module `asset_baker::matte_reference`,
  which no bake calls. Its independence is pinned by a unit test that reads its source: it imports nothing of
  `crate::matte` or `crate::canonical_decode` and names no OKLab; its sRGB decode is its own (`f64`, IEC
  61966-2-1). `tests/common/reference_matte.rs` was not created.
- **The reference as built (D-11).** Dominant channels are the key's channels above the midpoint of its largest and
  smallest sRGB byte: `{R, B}` against `{G}` for `#FF00AA`, which is D-11's `s = min(R, B) − G`, and the classic
  `G − max(R, B)` for a primary; a grey key and a border whose median score is not positive are refused
  (`ReferenceError`). `α_ref = clamp(1 − s / s_K, 0, 1)` with `s_K` the median score of the border band
  (`short_side / BAND_DIVISOR`, as D-3) over every kept frame. Binarised at one half; **outside** is the
  4-connected flood from the frame border through pixels below one half; every other pixel below one half is a
  **hole** (enclosed and key-coloured by the reference rule, reference background); every pixel at or above one
  half is **inside**. **Decision:** "hole-filled" is read as this split: the filled silhouette is inside plus
  holes, and reference background is outside plus holes. The **interior** is the inside eroded by 2 px
  (Chebyshev) from every background pixel and from the frame edge. For a neutral foreground mixed over the key,
  `α_ref` equals the mix fraction (unit test, within 0.01).
- **The checks (`asset_baker::matte_check`).** A keyed state is decoded again as the bake decoded it (record's
  size, rate, framing, the frame budget of all its slices, and the seam repair `media_style.ron` gives it, through
  `rebake::seams_for`, moved from the binary into the library; the record alone cannot tell a scale lock under
  its threshold). The re-measured key and noise must equal the record's (thousandths) and the frame count the
  record's, or the check fails (`MeasurementMismatch`, `FrameCount`). Per frame, on the clip's own region (the
  transparent bars are written by the framing and never keyed, so they are left out): T-2 share of the interior
  with α ≥ 250 ≥ 99.5 %; T-3 no 4-connected region of α < 128 inside the reference (not background) larger than
  4 px; T-4 every pixel of the inside within 6 px (Chebyshev) of the outside with `d ≥ t₁` is opaque, and every
  interior pixel with OKLab L < 0.35 is opaque; T-5 `|mean α − reference coverage| ≤ 0.01` and the least interior
  α ≥ 250; T-6 reference background farther than 8 px (Chebyshev) from the inside has α = 0. T-7: a pixel whose
  OKLab colour moves by at most `n` between consecutive frames (inclusive, so a clip with `n = 0` is checked on
  unchanged colours) moves in α by at most `n / (t₁ − t₀) · 255 + 1` steps. T-4 and T-7 use the production's
  distance and measured ramp, since they check its invariants (D-6, D-8). The bounds are named constants of
  `matte_check`, the §6 values.
- **T-8 and the listing.** `matte_check::survey` lists every state of every atlas (every `.flipbook.ron`, every
  record): `Keyed` with today's `spec_sha256`, or **not keyed** with its reason (no record; a record from before
  matte v2; `per_clip: Opaque` recorded and declared; the branch's format 2), or a T-8 problem (stale spec hash,
  keyed but declared opaque, opaque but keyed now, a format-3 record without a matte). Besides T-8 the check
  requires the atlas's opaque share to equal the recorded `coverage_permille`.
- **Skipped by data, never silently.** `t2_to_t8_hold_on_every_keyed_shipped_state_and_every_other_state_is_listed_and_opaque`
  prints every one of today's 95 states (92 recorded states of 36 records, and the three atlases without a
  record: `concept_video`, `psi_grey`, `rhino_beetle`) with its reason, and asserts what can be checked: every
  atlas is surveyed, no record contradicts today's spec, and every state that is not keyed is fully opaque in its
  atlas (α = 255 everywhere), so nothing transparent hides behind a missing record. It runs T-2 to T-7 on 0 keyed
  states today. `bake_integrity_tests::one_clip_per_atlas_decodes_to_its_recorded_hash` (WP-M1's deferred
  per-atlas re-decode, S-1) lists the 36 records that hold no canonical decode and decodes one clip of every record
  that does.
- **No owner clip on `#FF00AA` exists yet**: the corner colour of all 102 clips is dark (scanned on `main`), and no
  remote branch adds a clip. The proof is the synthetic fixture.
- **Proof on the synthetic fixture.** `t2_to_t8_and_the_contact_sheet_on_a_synthetic_keyed_atlas_and_each_failure_is_caught`:
  a 1280×720, 16-frame clip on the house key (lossless 4:2:0 H.264) of a shaded grey body with an enclosed hole, a
  dark plate on its silhouette edge (F-1) and a red part, swaying in a closed loop, is baked by `bake-unit-videos`
  at 512 px, 15 fps. It passes every bound: T-2 1.0000 on every frame (about 39,400 interior px), T-3 0 px, T-4 0
  px, T-5 0.0078 worst and least interior α 255, T-6 0 px, T-7 0 of 3,405,602 steady pairs over 1 step, coverage
  163/163 per mille. Each review failure done to the atlas by hand is caught by its test: a 30×30 hole in the torso
  (T-2, T-3, T-5 minimum), the dark plate cut away (T-4 both parts), a backdrop patch kept (T-6), one flickering
  pixel (T-7), an alpha divided by eight (T-5 mean, as `cloak_gunship`'s 0.034, and the recorded coverage).
  `matte-sheet` writes its page and a passing summary, and refuses an output directory inside the bundle.
- **The `matte-sheet` command** (`asset_baker::matte_sheet`): per keyed atlas, frames 0 and middle of each state
  as one row of five tiles: on the ground colour, on black, on a checkerboard, the alpha, and the difference (red
  where the matte is more transparent than the reference, blue where more opaque); `summary.txt` with each keyed
  state's numbers and every listed state. **Decision:** no terrain theme is sand; the ground colour is the mean,
  in linear light, of the first terrain theme's `dirt` albedo (the light regolith units stand on), read from data.
  It exits non-zero when a state breaks a bound or a record contradicts the spec.
- **Finding for the orchestrator (Amendment 1's cost, now visible).** The synthetic sheet shows a one-pixel
  rose-magenta fringe around every edge, on the ground and on black, also around the hole. Edge pixels mixing
  unit and key whose distance reaches `t₁` are opaque (D-6) and so are not unmixed, and the despill scale
  `1 − d / separation_min` is 0 for most of them because their distance exceeds `separation_min`; the difference
  tile shows them blue (more opaque than the reference), and T-5's 0.0078 on this unit is that edge. A real unit
  with more edge per area could exceed T-5's 0.01 for this reason and not for a hollow. Amendment 1 left the call
  to the WP-M4 sheet; this sheet already shows it, so the orchestrator may want the §13 refinement (a local
  foreground estimate) decided before WP-M4. No threshold was changed.
- **Repository size (§8.3).** No clip of today can be keyed on the house key, so the measurement is a scratch
  proxy: seven atlases keyed on their own measured dark backdrops in a scratch bundle with R-3 and R-4 relaxed
  (their mattes are wrong, partly hollow, but their transparent area is the backdrop's; nothing of it is shipped),
  against an opaque bake of the same frames (`per_clip: Opaque`) and today's committed atlases. Keyed atlases are
  0.812 of the same frames baked opaque (27.07 MB against 33.36 MB for the seven) and 0.831 of `main`'s; the same
  alpha over the opaque bake's colours (no canonical transparency) gives 0.971. Canonical transparency is
  therefore most of the saving. Table in the [evidence](../evidence/2026-11-30-unit-matte-v2.md#wp-m3-reference-matte-t-2-to-t-8-contact-sheet-2026-11-30-branch-matte-wp-m3).
- `suites.ron`: no new target; `matte_v2_tests` stays `Slow` and is selected by the catalog and media rules, which
  cover `terrain_themes.ron` and the dirt albedo the sheet reads (comment updated). No PNG, record, clip or
  simulation file changed. No bug or question number was taken.

### WP-M2b (edge refinement), branch `matte-wp-m2b` — stopped (S-10, S-11)

Built on `main` at `24627c01`. Amendment 2 implemented as written; the package stops because tests it names fail
with the method as specified. Numbers and findings in the
[evidence](../evidence/2026-11-30-unit-matte-v2.md#wp-m2b-edge-refinement-2026-11-30-branch-matte-wp-m2b--stopped-by-s-10-and-s-11).

- **Red first:** commit `6665a7e2` adds the edge fixture, E-1 to E-3, T-11, the restated T-3 and T-4, the two spec
  fields and the verify test; on version 2 E-1 and E-2 fail (S-9 satisfied). The implementation commit follows.
- **Modules.** `matte/rim.rs` (A2.3 to A2.5: depth, donors, selection, snap, the three cases, donor-limited and
  no-donor despill), `matte/rim/fit.rs` (A2.4's integer fit, unmix and order, no float, pinned by U-10),
  `refine.rs` (depth, rim loop, padding; linear `unmix` removed), `matte::key_frame_with_cases` (per-pixel cases
  for E-4), `KeyedClip.rim` and `StateCheck.rim` counts on the sheet summary; coverage counts stored opacity.
- **Decisions.** The unfitted despill reference is the donor with the smallest residual, ties by depth, reach,
  scan index. T-4's first part is checked over the whole frame (the restated sentence has no band). T-3 erodes the
  reference inside by 1 px from all reference background (outside and holes). The truth of E-1 to E-3 is the area
  filter evaluated without the final byte rounding. E-1/E-2's band leaves out pixels transparent in both truth and
  matte. The bake path uses a letterboxed identity found in data (centre crop makes the 5 px antenna 3.6 px), so
  both paths are 1280×720 to 512×288. T-11 reads `KeyedState.spec`.
- **Stop.** S-10: E-1 (both paths), E-2 (library over black p99 0.0358 > 0.030; bake p99 0.0676 and 0.6025),
  E-3 violet on the bake path, T-3 and T-11 on WP-M3's fixture, U-3 clause (4), U-8 colour on a dark foreground, and
  U-7's red clause fail. S-11: T-4 (second part), T-5 (minimum, 135) and T-7 fail on WP-M3's fixture because
  rim pixels of the seam cross-fade frames were lowered. Nothing was tuned; the orchestrator decides by amendment.
- No PNG, record, clip or simulation file changed. No bug or question number was taken.
