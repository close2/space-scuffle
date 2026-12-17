# Grey-backdrop pilot: WP0 measurements and the Step 1 pilot in the client (WP-1)

- **Date:** 2026-12-09
- **Plan:** [`2026-12-09-grey-backdrop-ml-matting`](../plans/2026-12-09-grey-backdrop-ml-matting.md), WP0 and WP-1
  (Step 1), WP-Q (§7), WP-L (§8), WP-T1 (§9) and WP-T2 (§10). Amendments 1 and 2 of the plan record the inputs, the deviations and the
  limits; Amendment 3 §A3.6 re-specifies P-5 and P-6, and §A3.5 adds the plated scale lock.
- **Branch:** `t3/grey-backdrop-matting-plan`. Baker and client as built by WP-A (`ef0c07ce`, `918626ec`) and WP-C
  (`cc15c53a`).
- **Everything below is scratch.** The bundle, the atlases, the captures and the plate sets live under
  `~/scratch/grey-pilot/` and `~/scratch/media-plates/`. No pilot row, atlas or clip is in the repository (D-10,
  S-P6). The pilot's slugs, rows and loadouts exist only in the scratch bundle.
- **Host:** the owner's notebook: AMD Radeon 890M (`radv`, Mesa 26.3.1) and `lavapipe`. There is no RX 580, and
  `with-gpu-lock` cannot run because `/run/lock` is root-owned. Hand-run `radv` commands went through a copy of the
  lock script with its lock directory moved to `$XDG_RUNTIME_DIR` (`~/scratch/grey-pilot/bin/with-gpu-lock`). This
  host has no other GPU user.
- **Verdict:** none. Step 1 waits for the owner's review.

## 1. Inputs

| Set | Clips | Alpha source | Prompts |
|---|---|---|---|
| **v4** (primary) | `~/scratch/video-qa/pilot_v4_alpha/videos/`: 12 clips, 1280×720, 24 fps, 96 frames, Omni 1.2 Flash | MatAnyone 2 hybrid C2 (`matanyone2_haze`). S-Lab Licence 1.0, non-commercial (recorded) | `BRIEF.md`; hashed into each origin record |
| **v3** (comparison) | `~/scratch/video-qa/pilot_v3_grey/videos/`: the same 12 stems | BiRefNet with the pilot's haze pass (`birefnet_haze`) | Lost; origin records carry `prompt_sha256: None` |

The 12 states are as follows:
- Two units with `idle`, `walk` and `attack`: `aether_automaton` and `dread_gargoyle`.
- Their `damaged_idle` clips, as the scratch rows `<slug>_damaged`.
- Two buildings with `idle`: `siege_workshop` and `flesh_forge`.
- Their `damaged_idle` clips, as the scratch rows `<slug>_damaged`.

The scratch rows copy these shipped rows:

| Scratch row | Copied from |
|---|---|
| `aether_automaton` | `pulse_bot` |
| `dread_gargoyle` | `sonic_bat` |
| `siege_workshop` | `machining_plant_dome` |
| `flesh_forge` | `assembly_bay_dome` |

They were written by `scripts/make_rows.py`.

Plate sets are in `~/scratch/media-plates/<stem>/<plate-set id>/`, with `alpha/*.png` and `plates.ron`. They were
exported by `scripts/export_plates.py` from the tools' final alpha, after the choke, with `decoded_sha256: None`.

## 2. WP0: figures on all 24 plate sets

The figures were measured with the baker's own checks, `scripts/wp0_clip.sh` and `scripts/wp0_all.sh`. The table
is `~/scratch/grey-pilot/wp0/table.md`, written by `scripts/wp0_table.sh`.

The units are as follows:
- **P-3:** the difference between the baker's and the tool's backdrop, in sRGB steps.
- **Noise:** the band noise floor, in OKLab milli.
- **P-5:** transparent pixels far from the backdrop, in ppm.
- **P-6:** kept pixels outside the subject's reach that have the backdrop's colour, in ppm.
- **P-7:** opaque coverage per frame, in per mille.

| Clip | v4 P-3 | v4 noise | v4 P-5 | v4 P-6 | v4 P-7 | v3 P-3 | v3 noise | v3 P-5 | v3 P-6 | v3 P-7 |
|---|---|---|---|---|---|---|---|---|---|---|
| aether_automaton_idle | 0 | 3 | 30 | 4 | 89..90 | 1 | 2 | 2 | 5 | 100..106 |
| aether_automaton_walk | 1 | 0 | 4 | 0 | 82..90 | 0 | 7 | 16 | 10 | 96..111 |
| aether_automaton_attack | 0 | 8 | 107 | 1 | 76..89 | 2 | 11 | 1028 | 26 | 94..107 |
| aether_automaton_damaged_idle | 1 | 1 | 72 | 2 | 87..90 | 1 | 5 | 28 | 472 | 66..94 |
| dread_gargoyle_idle | 1 | 4 | **607** | 0 | 183..234 | 1 | 6 | 7 | 323 | 62..172 |
| dread_gargoyle_walk | 1 | 3 | 520 | 1 | 168..207 | 1 | 7 | 30 | **17330** | 87..175 |
| dread_gargoyle_attack | 1 | 3 | 51 | 0 | 143..209 | 0 | 9 | 11 | **8041** | 82..154 |
| dread_gargoyle_damaged_idle | 1 | 0 | 45 | 2 | 183..227 | 1 | 8 | 8 | 556 | 19..110 |
| siege_workshop_idle | 0 | 5 | 4 | **6** | 273..287 | 1 | 8 | 1 | 33 | 77..335 |
| siege_workshop_damaged_idle | 0 | 2 | 5 | 0 | 280..298 | 1 | 10 | 2 | 227 | 126..296 |
| flesh_forge_idle | 0 | 2 | 0 | 0 | 352..352 | 0 | 11 | 5 | 110 | 286..289 |
| flesh_forge_damaged_idle | 1 | 1 | 1 | 0 | 352..354 | 1 | 7 | 0 | 15 | 273..280 |

**Plate sizes.** The sizes are for 96 frames of 8-bit alpha at 1280×720, as PNG, FFV1 and lossless x264:
- v4: PNG 1.8 to 5.5 MB. FFV1 is 0.65 to 0.73 × the PNG size, and lossless x264 0.22 to 0.72 ×.
- v3: PNG 3.6 to 8.6 MB.

PNG stays the plate format: the import reads frames by index and checks each file's hash.

**Decode difference.** This compares the FFmpeg spline rgb48 decode the tools used with the baker's canonical
8-bit decode, at opaque interiors:
- 99th percentile: 1 to 4 levels;
- maximum: 4 to 24 levels;
- share of pixels more than 2 levels apart: 0 to 11 %.

This is why P-3 compares backdrops within `backdrop_agreement: 6` steps, and why the colour is unmixed from the
baker's own decode, not the tool's (D-5).

**Limits** (`assets/catalog/media_style.ron` `plates`, Amendment 2):

| Check | Limit | Worst v4 | Margin | v3 |
|---|---|---|---|---|
| P-3 `backdrop_agreement` | 6 steps | 1 | 6 × | worst 2, all pass |
| P-5 `max_far_transparent_ppm` | 2000 | 607 (gargoyle idle) | 3.3 × | worst 1028, all pass |
| P-6 `max_kept_backdrop_ppm` | 1000 | 6 (workshop idle) | 167 × | gargoyle walk 17330 and attack 8041 refused; next 556 passes |
| P-7 coverage | 5..800 ‰ | 76..354 | — | 19..335, all pass |

**Why P-6 refuses v3's gargoyle walk.** Its worst frame (86) has a blocky grey veil beside the right wing: low alpha
over pure backdrop, which the glass would show as a grey cloud. v4's worst frame (52) has only coloured motion
streaks, which P-6 rightly does not count. To see it, amplify the alpha 20 × in
`~/scratch/media-plates/dread_gargoyle_walk/1d7ecb6e9ca5cc02/alpha/000086.png` (v3) and in
`~/scratch/media-plates/dread_gargoyle_walk/684b990dc77015b8/alpha/000052.png` (v4).

## 3. WP-1: bake

**Bundle.** The scratch bundle `~/scratch/grey-pilot/bundle/` is a copy of the branch's `assets/`, with these
additions:
- the 8 scratch rows;
- `loops.overrides`: the plated `Idle` and `Walk` states use `scale_lock: false` and `crossfade_frames: 2`, because
  a plated state refuses a scale lock;
- `framing.overrides`: the four unit rows use `Letterbox(feather_permille: 30)`. Their attack clips and the
  gargoyle span 57 to 99 % of the 16:9 width. A plated letterbox pads with transparent pixels, not bars;
- four `grey_pilot_*` loadouts, the map `maps/grey_pilot.scmap.ron` and two scenarios:
  - `scenarios/grey_pilot.ron`: the healthy rows fight;
  - `scenarios/grey_pilot_damaged.ron`: the damaged rows idle on the top starts.

  The map is the default arena with four starts at (18,4), (36,4), (30,52) and (55,46).

The v3 comparison bundle `bundle_v3/` is the same copy with the v3 atlases.

**Bake.** Each identity was baked with `scripts/bake_v4.sh` (and `bake_v3.sh`), which runs:

```
asset_baker bake-unit-videos --assets <bundle> --unit SLUG --STATE <clip> \
  --external-origin STATE=origins/<clip>.origin.ron --plates STATE=<plate dir>
```

- Output: 512 px at 15 fps; non-strict.
- Logs: `~/scratch/grey-pilot/bake_logs/`.
- Time per identity: 9 to 27 s with the debug build, three states at most.

| Set | Baked | Refused |
|---|---|---|
| v4 | **12 of 12** | none |
| v3 | 10 of 12 | `dread_gargoyle` walk (P-6 17330 ppm, limit 1000) and attack (P-6 8041 ppm), each with the baker's message "re-matte or regenerate the clip". `bundle_v3`'s gargoyle atlas has `idle` only |

The figures in the bake logs and in the sheets' `summary.txt` equal §2's. The atlases are 2.4 to 5.9 MB and are
straight alpha (`alpha: Straight`). The v4 atlases were baked again after the limits changed. Only
`params_sha256` changed; the frames did not, and the captures below show those frames.

**Sheets.**
- `~/scratch/grey-pilot/sheets/v4/` and `sheets/v3/` hold one page per identity and a `summary.txt` with a "Plated
  states" section. Each frame is shown on the ground, on black, on a checker, as alpha, and recomposited on the
  measured backdrop.
- `sheets/v4/tool_vs_baked.png` shows, for each of the 12 states, the tool's own preview beside the baked frame 0
  on a checker (K-1). It was made by `scripts/tool_vs_baked.py`.

## 4. WP-1: the real client

**Setup.** The release `client` from `cc15c53a` ran in `--battle` mode on `radv`, under Xvfb at 1280×720 with
`MESA_VK_WSI_DEBUG=sw`, with `SPACE_SCUFFLE_ASSETS` set to the scratch bundle.

**Shots.** `scripts/shoot.sh` drives the camera with xdotool: a middle-button grab-scroll to the subject, then wheel
zoom. The zooms are:
- **default:** battle distance 22;
- **min:** distance 3, the closest the camera allows;
- **mid:** about 11.6, used for the flying gargoyles, which leave the frame at distance 3.

All captures are in `~/scratch/grey-pilot/captures/`; every one is a scratch capture.

| Capture | Shows |
|---|---|
| `fight_default_12s.png`, `fight_default_30s.png` | battle zoom: the gargoyles attack the workshop |
| `fight_min_aether_4s.png` | min zoom: the aether units walk and attack (with the effects' green impacts) |
| `fight_min_workshop.png` | min zoom: the siege workshop under fire |
| `fight_min_forge.png` | min zoom: the flesh forge |
| `fight_mid_gargoyles_30s.png` | mid zoom: a gargoyle attacking (cropped at the frame edge) |
| `dmg_default.png`, `dmg_default_forge.png` | battle zoom: the damaged rows idle on metal and on sand |
| `dmg_min_workshop.png`, `dmg_min_aether.png`, `dmg_min_forge.png` | min zoom: the damaged workshop (smoke, fire), the damaged automatons and the damaged forge |
| `dmg_mid_gargoyles.png` | mid zoom: a damaged gargoyle whole in its bubble, over sand |
| `fight_recording.mp4` | 10 s at 30 fps, mid zoom, from 3 s into the fight: aether walk and attack, then the gargoyles' attack (sha256 `bc0221c8…`) |
| `v3/*.png` | the same views with the v3 atlases (`bundle_v3`) |

**What the captures show (for the owner to judge, not a verdict).**
- Where the media is transparent, the ground shows through the glass at both zooms, on metal and on sand. The
  subject keeps its colour. The ink edges and the gargoyles' wings show no dark fringe.
- **The glass still casts a full, opaque shadow.** The bubble's shadow is the shadow of a solid sphere, so the
  ground seen through a building's dome lies in the dome's own shadow and reads dark. This is how today's glass
  behaves; O-9 judges it as is. A shadow that follows the media's alpha would be a change to the shadow pass, which
  no package of this plan includes.
- The v4 gargoyle sheets show a few specks near the feet in some frames. P-5 counts them (607 ppm, inside the
  limit).

## 5. WP-C: GPU checks

**G-2.** `media_alpha_gpu_tests` was run on `lavapipe` under the harness with
`SPACE_SCUFFLE_GPU_TEST_DRIVER=lavapipe cargo test -p client --test media_alpha_gpu_tests`:
- transparent texels more than 12 levels from the ground: **0 %** (the opaque path: 99.6 %);
- opaque texels: **0.000** levels apart between the alpha and opaque paths;
- dark edge pixels: **0 %**.

The test sphere casts no shadow (Amendment 1).

The harness cannot run `radv` on this host, because it takes `/run/lock/gpu.lock` itself. The `radv` evidence is
§4's hand-run client.

**G-1.** `client --swarm --max-frames 90` on `lavapipe` renders 200 opaque media bubbles. Its screenshots are
byte-identical with `main`'s `bubble_dome.wgsl` and with the new one (sha256 `16f68927…`). `--lab` and `--battle`
differ from run to run even with one shader, so they cannot judge G-1. The files are in `~/scratch/grey-pilot/g1/`.

**G-3.** All shader variants compose and validate; the test is in the same file.

**Frame time.** Not measured.

## 6. Open for the owner

1. **The Step 1 verdict** on the captures, the recording and the sheets. Is v4 with MatAnyone 2 (C2) good enough?
2. **The opaque glass shadow** (§4). Keep it, or plan an alpha-aware shadow?
3. **The scale lock on plated states.** Plated states refuse a scale lock (Amendment 1). Keep this, or let WP-H add
   a lock that moves colour and alpha together?
4. **The limits** of §2: P-5 2000 ppm and P-6 1000 ppm. The P-6 limit refuses v3's gargoyle walk and attack.
   Superseded by WP-Q (§7): P-5 cut subject 1000 ppm and P-6 stray veil 100 ppm.
5. **Host setup.** This notebook has no `with-gpu-lock` and no writable `/run/lock`, so the GPU harness runs
   `lavapipe` here. Should `/run/lock/gpu.lock` (with the queue directory) be created on this host?

## 7. WP-Q: P-5 and P-6 re-specified (Amendment 3 §A3.6)

**What changed.** P-5 (cut subject) now counts only transparent far pixels inside the subject's neighbourhood, the
silhouette dilated by `cut_reach_px = 6`, as a share of that neighbourhood in the worst frame. P-6 (stray veil)
counts kept pixels within the backdrop's noise outside the excuse zone, the silhouette and every evidenced kept pixel
dilated by `evidence_reach_px = 12`. Those pixels are grouped into 8-connected components, and the heaviest component
of any frame, by summed alpha in ppm of the frame, is the figure. The figures of §2 stay in every record as
diagnostics (`far_transparent_ppm`, `kept_backdrop_ppm`) and are not judged.

**How it was measured.**
- Baker: branch `t3/grey-backdrop-matting-plan` at `ed3419f3`, after the merge of `main` `9a80d910`.
- The 24 sets: `plates verify --report-only` through `scripts/wpq_measure.sh`. The outputs are in
  `~/scratch/grey-pilot/wpq/{v3,v4}/<clip>.txt`.
- The re-bakes of §7.3 print the same figures.
- The synthetic cases are the unit tests U-Q1 to U-Q3 in `crates/asset_baker/src/plates/checks.rs`: 1280×720 frames
  over the fixture's fitted backdrop (sRGB 130). Their codec noise is −1, 0 or +1 step, which gives the fixture's
  noise floor of 3 milli.
- T-Q1 and T-Q2 change temporary copies of the committed fixture.

### 7.1 The 24 pilot plate sets

P-5 is in ppm of the subject's neighbourhood, in its worst frame. P-6 is the heaviest stray component, in ppm of the
frame. The verdicts are under the limits of §7.2.

| Clip | v4 P-5 (frame) | v4 P-6 | v4 | v3 P-5 (frame) | v3 P-6 (frame) | v3 |
|---|---|---|---|---|---|---|
| aether_automaton_idle | 133 (41) | 0 | pass | 32 (60) | 0 | pass |
| aether_automaton_walk | 34 (17) | 0 | pass | 39 (68) | 1 (14) | pass |
| aether_automaton_attack | 70 (58) | 0 | pass | 262 (61) | 5 (23) | pass |
| aether_automaton_damaged_idle | 60 (20) | 0 | pass | 38 (69) | 0 | pass |
| dread_gargoyle_idle | 46 (32) | 0 | pass | 47 (68) | 1 (26) | pass |
| dread_gargoyle_walk | 122 (16) | 0 | pass | 101 (68) | **246 (86)** | **P-6 refused** |
| dread_gargoyle_attack | 62 (21) | 0 | pass | 60 (26) | **747 (49)** | **P-6 refused** |
| dread_gargoyle_damaged_idle | 19 (67) | 0 | pass | 60 (52) | 1 (23) | pass |
| siege_workshop_idle | 10 (86) | 0 | pass | 2 (13) | 0 | pass |
| siege_workshop_damaged_idle | 26 (86) | 0 | pass | 10 (0) | 17 (57) | pass |
| flesh_forge_idle | 2 (53) | 0 | pass | 25 (86) | 0 | pass |
| flesh_forge_damaged_idle | 15 (52) | 0 | pass | 6 (28) | 0 | pass |

- The v3 gargoyle walk's refused component is frame 86, x 747..=954, y 90..=262: the veil beside the right wing that §2
  names.
- The v3 gargoyle attack's is frame 49, x 785..=1068, y 0..=251.
- No v4 frame has a stray component at all, and every v4 P-3, P-7 and diagnostic equals §2.

### 7.2 The synthetic cases and the limits

| Case | P-5 | P-6 | Diagnostics (P-5 / P-6 of §2) | Verdict |
|---|---|---|---|---|
| Grey-black smoke from the subject to the top edge, tail at α 0.02 to 0.1 | 0 | 0 | 0 / **11300** | pass |
| Orange projectile streak crossing the left border | 0 | 0 | 0 / 0 | pass |
| Fire over 60 % of the frame | 0 | 0 | 0 / 0 | pass |
| Sparks the matte dropped, 200 px from the subject | 0 | 0 | 21 / 0 | pass |
| 120×80 block of backdrop at α 0.1, 60 px from the subject | 0 | **1062** | 0 / 50632 | P-6 refused |
| Vignette ring of backdrop at α 0.05, 40 px wide | 0 | **8496** | 0 / 460431 | P-6 refused |
| 30×30 hole cut in the subject | **5936** | 0 | **540** / 0 | P-5 refused |
| T-Q1: the fixture with a 120×80 veil at α 26 pasted in frame 40 (real decode) | 133 | **456** | 30 / **899** | P-6 refused |
| T-Q2: the fixture with a 40-px band of subject colour to the left edge | 106 | 0 | 31 / 3 | pass |

The old checks would have got four of these wrong:
- Their P-6 (limit 1000) would have refused the rising smoke (11300).
- It would also have passed the pasted veil on real data (899).
- Their P-5 (limit 2000) would have passed the hole in the subject (540).

On real decoded frames, codec noise marks a few veil pixels as evidenced. Their excuse zones split the block, so T-Q1's
veil weighs 456 ppm, not the 1062 of a clean frame.

**The limits** (`media_style.ron` `plates`):

| Limit | Value | Worst passing | Margin | Best refused | Margin |
|---|---|---|---|---|---|
| `max_cut_subject_ppm` (P-5) | 1000 | 262 (v3 aether attack); v4 worst 133 (aether idle); synthetic 0 | 3.8 × (7.5 × over v4) | 5936 (the hole) | 5.9 × |
| `max_stray_veil_ppm` (P-6) | 100 | 17 (v3 workshop damaged); v4 and synthetic 0 | 5.9 × | 246 (v3 gargoyle walk); then 456, 747, 1062, 8496 | 2.5 × |

- Both limits lie between every positive and every negative, so stop rule S-Q1 did not trigger.
- The P-6 limit sits nearer the negatives, as the owner asked: limits must not be too strict.
- The lighter gargoyle veil is still refused by 2.5 ×.

### 7.3 The scratch bundles re-baked

- **What was re-baked.** All four scratch bundles: `bundle` and its copies `bundle_after` and `bundle_diag` with v4,
  and `bundle_v3`. The scripts are `scripts/wpq_bake.sh` and `scripts/wpq_bake_all.sh`. Logs are in
  `~/scratch/grey-pilot/bake_logs/wpq/`.
- **Results.**
  - v4: 12 of 12 states baked in each bundle.
  - v3: 10 of 12. The gargoyle's walk and attack were refused by P-6, with the baker's message naming the frame and
    the box, e.g. "P-6: dread_gargoyle walk: the matte kept a stray veil of backdrop: 246 ppm of the frame at
    frame 86, x 747..=954, y 90..=262 (limit 100); re-matte or regenerate the clip".
- **Why a fresh bake, not `rebake`.** The records were written anew. `rebake --changed-only` cannot read the old
  format-4 records, because their `PlatesChecks` lacks the new fields. A3.6 expected this: no shipped record is
  format 4.
- **Pixels.** The colour stage did not change; T-P9's committed fixture atlas hash holds.
- **Catalogs.** The bundles' catalogs were refreshed to the branch's after the merge of `main`, and the pilot's
  scratch additions were re-applied by `scripts/wpq_refresh_bundle.py`. The old catalogs are in
  `~/scratch/grey-pilot/wpq/catalog_backups/` and `wpq/style_backups/`. On `main`:
  - Two pilot slugs, `dread_gargoyle` and `flesh_forge`, are now identities that the Nocturne Coven derives. Their
    scratch copies are dropped, and the derived rows carry the pilot atlases in the scratch bundles.
  - The faction derivation needs an entry for every Swarm row, so the scratch `dread_gargoyle_damaged` row, a copy of
    a Swarm unit, is moved to the Directorate. The faction changes no pixel of a bake.
  - The pilot rows' IDs moved to 81 to 84 and 166 to 169, past the derived rows.
- **Not refreshed.** The bundles' other directories (shaders, effects, media) were not refreshed. Before a client
  capture from these bundles, copy the branch's `assets/` over them again.

## 8. WP-L: the 12 v4 states with the default seam (Amendment 3 §A3.5)

**How it was run.**
- Baker: branch `t3/grey-backdrop-matting-plan` at `089b3a3d`.
- Bundles: `bundle`, `bundle_after` and `bundle_diag`. `bundle_v3` was not re-baked.
- `scripts/wpl_drop_seams.py` dropped the pilot's `loops.overrides` with `scale_lock: false`, so the plated rows take
  `media_style.ron`'s default seam (scale lock, cross-fade 2). The exceptions are the two gargoyle idles, which keep
  `scale_lock: false` after the first run refused them (below). The old style files are in
  `~/scratch/grey-pilot/wpl/catalog_backups/`.
- Fresh bakes by `scripts/wpl_bake.sh`, `scripts/wpl_bake_all.sh` and, after the override,
  `scripts/wpl_bake_gargoyle.sh`. Logs are in `~/scratch/grey-pilot/bake_logs/wpl/`, and the summaries in
  `~/scratch/grey-pilot/wpl/bake_all.log` and `wpl/bake_gargoyle.log`. The three bundles give the same figures.

**`scale_permille` per state.** "No seam" means the state does not loop, so it has no lock. All 12 states bake.

| State | Seam | `scale_permille` |
|---|---|---|
| aether_automaton idle | scale lock | 0 |
| aether_automaton walk | scale lock | 0 |
| aether_automaton attack | no seam | — |
| aether_automaton_damaged idle | scale lock | 0 |
| dread_gargoyle idle | `scale_lock: false` (override) | 0 |
| dread_gargoyle walk | scale lock | 0 |
| dread_gargoyle attack | no seam | — |
| dread_gargoyle_damaged idle | `scale_lock: false` (override) | 0 |
| siege_workshop idle | scale lock | 0 |
| siege_workshop_damaged idle | scale lock | 0 |
| flesh_forge idle | scale lock | 0 |
| flesh_forge_damaged idle | scale lock | 0 |

- **Every looping state with the lock measures under its 0.5 % threshold.** The lock applies nothing to them, so their
  frames are the unlocked ones (a lock that applies nothing changes no byte, T-L1). The plate figures they print equal
  the §7.3 logs line for line, the gargoyle's included.
- **The first run refused the two gargoyle idles by the lock**, not by a P-check. The baker's message reads, for
  example, "seam repair refused for dread_gargoyle idle: the scale of some frames departs from a steady zoom by more
  than 0.5 % (fitted growth -4.15 %, largest departure from the fitted line 9.46 %)". For the damaged idle the figures
  are −3.37 % and 11.30 %. The gargoyle's hover and wing beat read as an uneven zoom, as the opaque `repair_shuttle`'s
  hover bob does. The refused atlas left the bundles' §7.3 atlases in place.
- **The override.** By the orchestrator's decision (plan §A3.5, as built), both idles got `scale_lock: false`, as the
  opaque hovering units have. Both atlases were re-baked, and the records say `scale_lock: Some(false)` for the idles
  and `Some(true)` for the gargoyle's walk.

## 9. WP-T1: the matting tool's frame, end to end without a model (Amendment 3 §A3.9)

**How it was run.**
- The tool: `tools/matting/` on branch `t3/grey-backdrop-matting-plan`, commits `073692ef` and `5fc8399f`.
- The baker: a debug `asset_baker` built from the same tree.
- The environment: `tools/matting/run` with `MATTING_HOME=~/scratch/matting-env/`.
- The input: the committed fixture clip `aether_automaton_idle.mp4`.
- The source: the test double `ReplaySource` of `tools/matting/tests/conftest.py`. It returns the committed real
  MatAnyone 2 plate set `1895980a9adadc8a` as the subject alpha. The frame then runs its own steps over that alpha:
  canonical decode, backdrop fit, haze, connectivity, choke, plate writer and preview. It ends with
  `asset_baker plates verify` against the branch's `media_style.ron`.
- The scratch script is `smoke.py` in the session scratchpad and was not retained. The same run is
  `tests/test_round_trip.py`.

**The accepted set.**

| Figure | Fixture `1895980a9adadc8a` (pilot script, spline rgb48 input) | Tool `f5e9728232f4d225` (this frame, canonical 8-bit input) |
|---|---|---|
| `decoded_sha256` in the record | `None` | `a16c25ea…12c0f1`, equal to the baker's decode (P-2) |
| Backdrop: baker / tool sRGB | (130, 130, 130) / (130, 130, 130) | (130, 130, 130) / (130, 131, 130) |
| P-3 delta (limit 6) | 0 | 1 |
| P-5 cut subject (limit 1000 ppm) | 133 ppm, frame 41 | 126 ppm, frame 41 |
| P-6 stray veil (limit 100 ppm) | 0 | 0 |
| P-7 coverage | 89..90 ‰ | 85..85 ‰ |
| Verdict | passes | passes |

- **The frame's own effect on the replayed alpha.** The tool's haze pass and its 0.5 px choke ran again over an alpha
  the pilot had already hazed and choked:
  - mean |Δα| is 0.0015;
  - 1.66 % of the pixels changed, by at most 64 levels;
  - the summed alpha is 1.5 % lower, which is the second choke;
  - the solid interior, eroded by 2 px, is unchanged (asserted by the test).
- **Repeatability.** Two runs on this host gave the same plate-set id `f5e9728232f4d225`.
- **Time:** 28 s for the clip at `--threads 8`:
  - the decode, about 3 s;
  - the Python steps, about 15 s;
  - `plates verify` on the debug baker, about 9 s.
- **Peak memory:** 1.2 GiB resident in the Python process.

**The refused set.** The same alpha moved 300 px to the right (`np.roll`) is refused with P-6 stray veil 113 ppm
(frame 55, x 1025..=1068, y 122..=159; limit 100). The run's other figures:
- P-5 is 64 ppm, P-7 is 85 ‰, and the kept-backdrop diagnostic is 1222 ppm;
- P-5 stays low because the haze pass rebuilds the real subject: its colour is far from the backdrop, and its
  component touches the moved silhouette's 40 px reach;
- the moved solid over plain backdrop is the veil.

The set stayed in the work directory's staging area, and the plates root was never created.

**The environment.** `~/scratch/matting-env/` is 0.8 GiB:
- `python/` (uv-managed CPython 3.12.16), 108 MiB;
- `venv/`, 346 MiB;
- `uv-cache/`, 348 MiB;
- `pycache/`, 13 MiB.

After the runs, nothing new was found in `~/.cache/uv`, `~/.local/share/uv`, `~/.local/bin` or `~/.local/state`, and
the repository holds no `__pycache__` or `.pytest_cache`. The suite asserts that its own interpreter and environment
lie under `MATTING_HOME`.

**Not measured here (WP-T2):**
- S-P3, whether the canonical 8-bit input changes a model's edges;
- the model's time and memory through the tool;
- the fixture's plate set regenerated through the canonical decode.

## 10. WP-T2: the alpha sources through the tool (Amendment 3 §A3.9)

**How it was run.**
- The tool is `tools/matting/` at tree `937b6e06872ba20a3d0dd1822e02731abee516253faba780128fb234c59b3130` (lock
  `3b613895…cfe32`), on branch `t3/grey-backdrop-matting-plan` after commit `871462b6`.
- The baker is a release `asset_baker` built from the same tree.
- The source is `matanyone2_haze` with `--threads 20`, one model job at a time, on AC power, on this notebook (Ryzen
  AI 9 HX 370, 24 threads).
- The environment is `MATTING_HOME=~/scratch/matting-env/`. The run directories are `~/scratch/matting-env/runs/`,
  and the comparison and measuring scripts are kept in `runs/scripts/`.
- Wall time and peak memory come from `runs/scripts/measure.py`: the wall clock of the whole `tools/matting/run matte`,
  and the largest `ru_maxrss` of its processes.

### 10.1 The fixture regenerated

The fixture clip was matted with `--seed-mask aether_automaton_idle_seed.png`, its keyframe's alpha at 1280×720. That
mask is byte-identical to the pilot's mask `3d64304c…`; the tool's own keyframe loader reproduces it exactly from the
2720×1530 RGBA keyframe.

| Figure | Pilot `1895980a9adadc8a` (spline rgb48 input) | Tool `5bc0d22a67e542fd` (canonical 8-bit input) |
|---|---|---|
| `decoded_sha256` | `None` | `a16c25ea…12c0f1` (P-2 checked) |
| Backdrop: baker / tool sRGB | (130, 130, 130) / (130, 130, 130) | (130, 130, 130) / (130, 131, 130) |
| P-5 cut subject | 133 ppm, frame 41 | 133 ppm, frame 41 |
| P-6 stray veil | 0 | 0 |
| P-7 coverage | 89..90 ‰ | 89..90 ‰ |
| T-P9 atlas SHA-256 | `a0d59956…068ff` | `3da97fc2…de2f4` |

- **Determinism.** Two runs on two trees of the tool gave the same plate-set id and identical plates. The committed set
  is the second run, whose record names the committed tree.
- **Time and memory.** 336 s and 3.03 GiB (first run), 342 s and 2.96 GiB (second run).

### 10.2 S-P3: the canonical 8-bit input against the spline rgb48 input

Three pilot v4 clips were matted through the tool with keyframe seeds, and compared with the pilot's plate sets, which
were matted with MatAnyone 2 C2 on FFmpeg's spline rgb48 decode. The comparison script is
`runs/scripts/sp3_compare.py`:
- the edge flicker is the mean |α_t − α_{t−1}| on the soft band of either set, dilated 2 px, where the source is
  static (blurred luma change below 1.5/255, eroded 2 px);
- the soft band is the count of pixels with 0.02 < α < 0.98 per frame.

The sheets are in `~/scratch/matting-env/runs/sp3_sheets/<clip>.png`. Each shows 3 frames, cropped at the densest
edge area: the source, the pilot alpha, the tool alpha, each over dark, and |Δα|×4.

| Clip | Mean \|Δα\| | Pixels with \|Δα\| > 0.05 | Edge flicker pilot → tool | Soft band pilot → tool (px/frame) | Σα tool / pilot | Time, memory |
|---|---|---|---|---|---|---|
| `aether_automaton_idle` | 0.0001 | 0.02 % | 0.00138 → 0.00142 | 14,247 → 14,261 | 0.999 | 336 s, 3.03 GiB |
| `flesh_forge_idle` | 0.0001 | 0.01 % | 0.00107 → 0.00106 | 14,186 → 14,199 | 1.000 | 389 s, 3.05 GiB |
| `siege_workshop_idle` | 0.0036 | 0.76 % | 0.00127 → 0.00136 | 12,095 → 16,441 | 0.989 | 354 s, 2.90 GiB |

- **Two clips are unchanged.** On the fixture and on `flesh_forge_idle` the edges are the same on the sheets and in
  the figures.
- **`siege_workshop_idle` is worse with the canonical input.**
  - Frames 0–19 agree. From frame 20 a smoke puff drifts across the building's left wall. The pilot's matte keeps the
    puff as solid subject. The tool's matte drops it to haze and loses parts of the half-timbered wall behind it.
  - In the pilot's always-solid core, eroded 3 px, the tool's alpha falls below 0.5 on 257 px at frame 20, rising to
    4,984 px at frame 44.
  - A hole of about 590 px then stays in the wall from frame 52 to the end of the clip.
  - The P-checks do not catch it: P-5 is 21 ppm (frame 44) and P-6 is 0. The set passes `plates verify`.
- **The cause is the input, not the port.** All three runs below use the trial's own script (`ma2_run.py`, copied as
  `runs/scripts/ma2_run_diag.py`, which only also reads frames from a `.npy`), the trial's environment and 20 threads.
  The outputs are in `runs/diag/`.

  | Run | Input | Holes in the pilot's solid core |
  |---|---|---|
  | A | FFmpeg spline rgb48 (the trial's decode) | none; bit-identical to the pilot's raw alpha (max \|Δ\| 0), so the trial path is deterministic |
  | B | the canonical 8-bit decode | the same holes as the tool, e.g. 5,428 px at frame 40 and 589 px at frame 88 |
  | C | the spline rgb48 decode rounded to 8 bits | none |

  So the trial's loop reproduces the tool's matte when it is fed the canonical decode. And 8-bit quantisation alone
  does not cause it: run C has no holes. The difference lies in the canonical conversion itself (BT.601 matrix,
  bilinear chroma upsampling) against FFmpeg's spline. MatAnyone 2's memory then amplifies a small input difference
  into a different track while the smoke passes.
- **Stop rule S-P3 is triggered on 1 of the 3 clips.** It is brought to the orchestrator and the owner with the sheets.
  Note that the plan's foreseen remedy, a 16-bit canonical export, would not address what run C isolates. The
  candidates are the canonical conversion's chroma upsampling, or MatAnyone's sensitivity on smoke, which a
  regeneration without the passing puff avoids.

### 10.3 The g3 smoke test

`~/scratch/video-qa/videos_g3/welder_drone_idle.mp4` was matted with its keyframe
`~/scratch/video-qa/keyframes_g3/welder_drone_idle.png` (2720×1530 RGBA) as the seed, into the scratch plates root
`~/scratch/matting-env/runs/smoke_g3/plates/`, on the committed tree.

| Figure | Value |
|---|---|
| Plate set | `a4e80897fe031b13` |
| `decoded_sha256` | `4b9a6b06…771cb2` |
| Backdrop: baker / tool sRGB | (132, 132, 132) / (132, 132, 132); P-3 delta 0; noise 0 milli |
| P-5 cut subject | 5 ppm, frame 38 |
| P-6 stray veil | 0 ppm |
| P-7 coverage | 175..177 ‰ |
| Diagnostics | far transparent 0 ppm, kept backdrop 0 ppm |
| Verdict | `plates verify` passes. `plates verify --strict` passes with this branch's `accepted_tools`, and refuses with P-8 without the entry |
| Time | 338.5 s wall for the whole run (model about 5 min, at 1.25–1.4 s per step over 202 steps) |
| Peak memory | 3.04 GiB |

The preview sheet is `runs/smoke_g3/work/welder_drone_idle/preview/welder_drone_idle_a4e80897fe031b13_sheet.png`. It
shows a clean outline and keeps the thruster glow as haze.

### 10.4 The opt-in model test

`MATTING_MODEL_TESTS=1 tools/matting/run pytest tools/matting/tests/test_model_e2e.py`: 3 passed in 161 s, with a peak
of 3.32 GiB.

| Check | Measured | Bound |
|---|---|---|
| `matanyone2_haze` on the 8-frame lossless cut vs the fixture's frames 0–7, mean \|Δα\| | 0.00022 | ≤ 0.001 |
| `birefnet_haze` on the same cut vs the fixture, mean \|Δα\| | 0.00177 | ≤ 0.006 |
| BiRefNet's frame-0 seed vs the keyframe mask, IoU | 0.980 | ≥ 0.95 |

Both plate sets pass `plates verify`. The cut decodes to exactly the fixture's first 8 canonical frames.

### 10.5 The environment

With the model group and the weights, `~/scratch/matting-env/` holds:

| Part | Size |
|---|---|
| `python/` | 108 MiB |
| `venv/` | 1.3 GiB |
| `uv-cache/` | 1.3 GiB |
| `pycache/` | 92 MiB |
| `weights/` (MatAnyone 2, 135 MiB; BiRefNet, 844 MiB) | 979 MiB |
| Total, without the run directories | about 3.7 GiB |

The run directories, `runs/`, add about 0.55 GiB, mostly the diagnostic alphas of §10.2. The weights were imported
with `weights --import` from the trial's download and from the Hugging Face cache, after their hashes matched. Both
pinned URLs answer with the pinned sizes, checked by a `HEAD` request.

## 11. Amendment 5: the S-P3 remedy (owner 2026-12-11, option A)

**How it was run.** As in §10: release `asset_baker` of the branch, `matanyone2_haze` with `--threads 20`, keyframe
seeds, one model job at a time, on this notebook. The tool is `tools/matting/` at tree
`66e0bbaae8cd8e361ef0b1d9c7eab55e194585b96bd3ac667633ffa87ac89e5a` (lock `3b613895…cfe32`). The scripts are in
`~/scratch/matting-env/runs/scripts/`: `grid_probe.py` (the two decodes), `sp3_compare.py` (§10.2) and
`corehole.py`, `corehole_encl.py` (the P-9 design sweep). The P-9 figures below are `plates verify --report-only` of
the release baker.

### 11.1 The two decodes lie on one grid

The canonical decode (`asset_baker decode-frames`) and the model-input decode (FFmpeg's `scale` filter with BT.601
limited range in, full range out, `spline+accurate_rnd+full_chroma_int`, to `rgb48le` at the clip's size) give the
same frame count and size on every clip. Their BT.601 luma, per frame:

| Clip | Frames | Lowest own-frame correlation | Highest correlation with the next frame | Frames aligned with their own index |
|---|---|---|---|---|
| `aether_automaton_idle` (the fixture) | 96 / 96 | 0.999843 | 0.999721 | 96 of 96 |
| `siege_workshop_idle` | 96 / 96 | 0.999921 | 0.999878 | 96 of 96 |
| `flesh_forge_idle` | 96 / 96 | 0.999958 | 0.999912 | not measured |
| `welder_drone_idle` (g3) | 96 / 96 | 0.999930 | 0.999280 | 96 of 96 |

- The bound `MIN_LUMA_CORRELATION` 0.999 refuses another clip, crop, scale or a mirrored frame. A mirrored decode
  fails it in the test suite.
- On these slow idles a frame correlates almost as well with its neighbour, so the bound cannot see an index shift.
  The second condition can: at least 90 % of the frames must correlate at least as well with their own canonical
  frame as with either neighbour. All measured frames do; the decode rolled by one frame scores near 0 and is refused
  (`test_model_input.py`).
- The two decodes differ by at most a mean 0.77 8-bit luma steps per frame.

### 11.2 The three S-P3 clips re-matted

Pilot = the v4 pilot's sets (MatAnyone 2 C2 on the spline decode, the pilot's own frame code). Canonical = the WP-T2
tool on the canonical decode (§10.2). Model input = this amendment.

| Clip | Mean \|Δα\| to the pilot, canonical → model input | Pixels with \|Δα\| > 0.05 | Edge flicker pilot → model input | P-5 | P-9 | Set, time, memory |
|---|---|---|---|---|---|---|
| `aether_automaton_idle` | 0.0001 → 0.00005 | 0.02 % → 0.0003 % | 0.00138 → 0.00134 | 133 ppm, frame 41 | none | `400b43dc651d109b`, 341 s, 3.49 GiB |
| `flesh_forge_idle` | 0.0001 → 0.00003 | 0.01 % → 0.0001 % | 0.00108 → 0.00105 | 2 ppm, frame 53 | none | `fd28fc38d17105bd`, 349 s, 3.42 GiB |
| `siege_workshop_idle` | 0.0036 → 0.00003 | 0.76 % → 0.00005 % | 0.00131 → 0.00130 | 10 ppm, frame 16 | none | `182d5054d4bd5cee`, 342 s, 3.43 GiB |

- **`siege_workshop_idle` has lost its hole.** Its soft band is 12,037 px per frame (pilot 12,095, canonical 16,441),
  Σα is 1.000 of the pilot's, and its solid share equals the pilot's to 6 decimals. The canonical set held a hole
  through 47 frames; this one has no core hole at all.
- **The fixture and `flesh_forge_idle` stay within the earlier tolerance** and move closer to the pilot.
- The remaining differences from the pilot come from the frame's own steps (the haze and choke on the canonical
  frames), not from the models.
- Peak memory rose by about 0.4 GiB, the 16-bit frames of the whole clip.
- The edge flicker was measured afresh on both sets, so the pilot's figures differ slightly from §10.2's.
- The sheets are in `~/scratch/matting-env/runs/sp5_sheets/<clip>.png`, laid out as in §10.2.

**The fixture regenerated.** Its plates changed (`5bc0d22a67e542fd` → `400b43dc651d109b`), so it was regenerated
with the final tree. Two runs on two trees gave the same plate-set id; the committed record names the final tree.
P-5 is still 133 ppm at frame 41, P-6 0, P-7 89..90 ‰, P-9 none. T-P9's atlas SHA-256 is now `76bd76a4…cf5e8` (was `3da97fc2…de2f4`).

**The opt-in model test** passes on the new fixture: MatAnyone 2 on 8 frames, mean |Δα| 0.00025 (bound 0.001);
BiRefNet's frame-0 seed against the keyframe, IoU 0.979 (bound 0.95); `birefnet_haze` on 8 frames, mean |Δα| 0.00173
(bound 0.006).

### 11.3 P-9: the core definition, measured

The check follows holes inside the subject's core from frame to frame (`plates/checks/core_hole.rs`). The candidates
were swept on the 12 MatAnyone 2 v4 sets, the g3 smoke set (`a4e80897fe031b13`) and the canonical-input siege set
(`016f730bb88f7f7c`). The figure is the longest chain of overlapping holes of at least the size limit, in frames.

**First design: every core pixel below the silhouette counts.** The core is the per-pixel minimum of the silhouette
over the first W frames, eroded by r.
- It does not separate. Moving parts leave the frame-0 core, and the pixels they leave count as holes.
- With W = 1 and r = 8, at 200 px: the gargoyle's attack 58 frames and the automaton's attack 73, against the siege
  hole's 77.
- A longer window (W = 24) shrinks the moving parts' runs to at most 27 frames, but also cuts the siege hole to 23,
  because the hole opens at frame 49 and its pixels are then no longer in every window frame.

**Adopted: only enclosed holes count.** A hole's pixels must belong to a component of the frame's non-silhouette pixels
that touches no edge of the frame. Pixels a limb leaves open onto the backdrop around the subject; a hole in a wall
does not.

| Longest chain (frames) at a size limit of | 50 px | 100 px | 200 px | 400 px | 900 px |
|---|---|---|---|---|---|
| Worst of the 13 accepted sets, W = 1, r = 8 | 53 (automaton attack) | 16 | 16 (gargoyle attack) | 10 | 9 |
| Canonical siege set, W = 1, r = 8 | 52 | 52 | 47 | 47 | 1 |
| Worst accepted, W = 8, r = 8 | 31 | 16 | 16 | 10 | 6 |
| Worst accepted, W = 1, r = 4 | 58 | 19 | 16 | 16 | 9 |
| Worst accepted, W = 1, r = 12 | 16 | 16 | 16 | 10 | 9 |

- The window adds nothing measurable (W = 8 against W = 1), so the core is frame 0's silhouette, eroded: frame 0 is
  the seeded frame, and the seed mask itself is not in the plate set.
- At 50 px small enclosed gaps in the automaton's attack chain up for 53 frames. From 200 px every accepted set stays
  at 16 frames or less, for any erosion from 4 to 12 px; at 100 px too, except 19 frames with r = 4.

**The release baker's figures at the shipped limits** (`core_erode_px` 8, `min_core_hole_px` 200,
`min_core_hole_frames` 24):

| Set | Longest chain | Frames | Hole size | Bounding box |
|---|---|---|---|---|
| `dread_gargoyle_attack` | 16 | 31–46 | 372–1,263 px | x 791–836, y 345–414 |
| `aether_automaton_walk` | 10 | 51–60 | 709–5,765 px | x 603–655, y 381–560 |
| `dread_gargoyle_idle` | 4 | 92–95 | 229–241 px | x 973–996, y 215–243 |
| `dread_gargoyle_damaged_idle`, `dread_gargoyle_walk` | 2 | | | |
| the other 7 v4 sets and `welder_drone_idle` | none | | | |
| canonical `siege_workshop_idle` (`016f730bb88f7f7c`) | **47, refused** | 49–95 | 574–634 px | x 380–404, y 302–355 |
| model-input sets of §11.2 | none | | | |

**Margins.**
- Frames: 24 refuses the siege hole by 1.96 times (47 frames) and leaves 1.5 times the longest accepted chain (16).
- Size: 200 px lies 2.9 times below the siege hole's smallest frame (574 px); any limit from 100 to 400 px gives the
  same verdicts on every set.
- The synthetic cases (`core_hole.rs`, `checks.rs`, T-H1):
  - a persistent 30×30 hole is followed through every frame (900 px) and refused;
  - a one-frame flicker hole chains 1 frame;
  - a thin gap between limbs, open in frame 0, lies outside the core;
  - a limb that moves away leaves no hole;
  - a 196 px hole starts no chain;
  - a drifting hole keeps its chain, and a frame without it splits the chain;
  - in T-H1, the fixture with a 30×30 hole cut through frames 30–69 is refused with exactly those frames and that
    box.

## 12. Amendment 6: P-9 excuses backdrop that a moving part reveals

P-9 no longer counts a *revealed* core pixel as a hole pixel: one whose decoded colour lies within the clip's
`far_bin` of the backdrop and farther than `far_bin` from its decoded colour in frame 0 (plan Amendment 6 §A6.3).
`PLATES_ALGORITHM_VERSION` is 4. The figures below are this branch's release baker, `plates verify --report-only`,
with the commands of `~/scratch/matting-env/runs/corehole/cmds.sh` plus the g3 sets (script and outputs in
`~/scratch/p9-fix/verify/`). `far_bin` is 0.05 on every set. P-3 to P-7 are unchanged on every set.

**The release baker's figures at the shipped limits** (`core_erode_px` 8, `min_core_hole_px` 200,
`min_core_hole_frames` 24), against Amendment 5's:

| Set | Longest chain now | Frames | Hole size | Bounding box | Amendment 5 |
|---|---|---|---|---|---|
| g3 `abomination_behemoth_idle` (`abecdeff00d471a9`) | none, **passes** | | | | 33, refused |
| g3 `amber_ferry_cocoon_idle` (`ed44bae4d99b6255`) | none, **passes** | | | | 29, refused |
| canonical `siege_workshop_idle` (`016f730bb88f7f7c`) | **47, refused** | 49–95 | 572–631 px | x 380–404, y 302–355 | 47 (574–634 px) |
| `aether_automaton_walk` | 7 | 54–60 | 231–474 px | x 604–635, y 382–469 | 10 |
| `dread_gargoyle_attack` | 4 | 30–33 | 258–555 px | x 568–603, y 589–650 | 16 |
| `dread_gargoyle_idle` | 3 | 93–95 | 233–237 px | x 973–996, y 215–240 | 4 |
| `dread_gargoyle_damaged_idle`, `dread_gargoyle_walk` | none | | | | 2 |
| the other 7 v4 sets and `welder_drone_idle` (`a4e80897fe031b13`) | none | | | | none |
| g3 `amber_ferry_dome_idle` | none | | | | 1 |
| g3 `abomination_vault_idle`, `aerospace_hangar_dome_idle`, `alchemical_ossuary_idle`, `amber_pollen_dome_idle`, `ancient_tree_dome_idle` | none | | | | none |

- The two refused sets pass every check (`plates verify` without `--report-only`: "Every check passes"). The siege
  set is still refused by P-9 alone.
- No chain grew; every chain is the same or shorter, as the rule's monotonicity requires (§A6.3). The chains match
  the plan's numpy replay (§A6.2) to the frame: automaton walk 7, gargoyle attack 4, gargoyle idle 3.

**Margins.**
- Frames: 24 refuses the siege hole by 1.96 times (47 frames) and now leaves 3.4 times the longest accepted chain (7,
  the automaton's walk); it was 1.5 times (16).
- Size: 200 px lies 2.86 times below the siege hole's smallest frame (572 px).
- The thresholds' margins on the clips (numpy replay, §A6.3): the revealed gaps stay cleared with condition 2's
  threshold up to 0.10 and condition 1's down to 0.015; the siege hole stays refused with either condition alone
  (492 px and 553 px).

**Synthetic cases** (`core_hole.rs`, `checks.rs`, `plates_tests.rs`):
- U-H1 to U-H8 keep their figures: their cuts show the subject's colour, a lost subject.
- U-H9: a 30×30 occluder far from the backdrop in frame 0 that moves away and shows the backdrop leaves no hole.
- U-H10: the same with a frame-0 colour within `far_bin` of the backdrop (0.013) is still a hole, frames 1–39, 900 px.
- U-H11: a colour that changed but is not the backdrop (0.26 from it) is still a hole, frames 1–39, 900 px.
- U-H12: of a 60×30 cut, half revealed and half lost, the lost half is followed: frames 1–39, 900 px, x 100–129.
- U-H13: a revealed gap through the accumulator gives no core hole and no failure.
- T-H1: the fixture's cut square (x 598–627, y 150–179, frames 30–69) is refused with the same frames and box; its
  smallest hole is now 880 px, not 900. In some frames 20 of its pixels show colours within `far_bin` of the backdrop
  and farther than it from frame 0's (the automaton's grey metal moves), and P-9 excuses them.
- T-H2: the same square painted with the record's backdrop in the clip (re-encoded lossless) and dropped from the
  plates passes P-9 with no core hole and no failure. The plan asked for a square whose frame-0 colours all lie
  farther than 0.1 from the backdrop; the automaton's grey metal allows none (in the fixture's core, the best 30×30
  square's nearest pixel lies 0.0499 from the backdrop). The test takes the first square whose pixels within 0.1
  number fewer than `min_core_hole_px`, so the pixels P-9 might not excuse cannot form a qualifying hole.

## 13. Amendment 8: P-5 asks a cut pixel to imply the silhouette's alpha; P-9's core is frame 0's opaque subject

Two changes, no new parameter (plan Amendment 8 §A8.3, §A8.4). `PLATES_ALGORITHM_VERSION` is 5.
- **P-5:** a transparent pixel of the subject's neighbourhood farther than `far_bin` from the backdrop counts as cut
  only when `b·255 ≥ silhouette_alpha·s`, where `s` is the binned distance to the backdrop of the nearest silhouette
  pixel (squared Euclidean distance within the `cut_reach_px` window, ties to the first in row-major order).
- **P-9:** the core is frame 0's opaque pixels (alpha ≥ `opaque_alpha`) eroded by `core_erode_px`, in place of its
  silhouette.

The figures below are this branch's release baker, `plates verify --report-only`, against the baker of the tree
before it (version 4), on the 66 sets of `~/scratch/refused-triage/evalsets.txt`: the 9 production refusals (copies
in `~/scratch/refused-triage/sets/`), the canonical siege set, Amendment 6's two sets, the smoke set, the 12 v4 sets,
the 37 accepted g3 `*_attack` sets and the walks `sonic_bat`, `grav_harvester`, `vampire_bat_fiend` and `brood_mite`.
Script, outputs and the full table: `~/scratch/refused-triage/baker_eval/` (`run.sh`, `compare.py`, `table.md`).
P-3, P-6, P-7 and the diagnostic `far_transparent_ppm` are unchanged on every set.

**The refusals and the controls** (verdict at the shipped limits; plan prediction from §A8.3 and §A8.4):

| Set | P-5 v4 → v5 (ppm, frame) | P-9 v4 → v5 (frames) | Verdict v4 → v5 | Plan |
|---|---|---|---|---|
| `stag_behemoth_attack` (`d2cc8b269170dd9e`) | 10 094, f19 → **240**, f55 | 4 → 2 | P-5 → **passes** | 235 |
| `abomination_behemoth_attack` (`a1ebb2487cbc16bd`) | 3060, f63 → **288**, f59 | 2 → 2 | P-5 → **passes** | 293 |
| `psi_grey_attack` (`53f2cab86a6f8b93`) | 4420, f16 → **158**, f16 | 8 → 8 | P-5 → **passes** | 195 |
| `shock_golem_attack` (`7e7498361758f1d2`) | 1139, f57 → **13**, f32 | 15 → none | P-5 → **passes** | 13 |
| `dread_gargoyle_walk` (`3c603bfbb239aec0`) | 2758, f16 → **74**, f15 | none | P-5 → **passes** (clip to regenerate, §A8.5) | 77 |
| `welder_drone_attack` (`96d45ae63149301f`) | 18 078, f60 → **660**, f52 | 1 → 1 | P-5, P-6 → **P-6 only** (283 ppm, f21) | 830, P-6 |
| `shadow_tunnel_construct` (`4ad0e5ec3d3febc3`) | 15 → 0 | 25 (16–40) → **none** | P-9 → **passes** | none |
| `stellar_portal_dome_construct` (`0ebfb3fef66bd876`) | 8 → 8 | 24 (67–90) → **22** (55–76, 260–317 px) | P-9 → **passes** (owner's sheet, §A8.5) | 22, 260–317 px |
| `prism_weaver_attack` (`f2d9d1c15ab84ca6`) | 10 → 3 | 30 (66–95, 691–857 px) → **30** (same) | P-9 → **P-9** | 30 |
| canonical `siege_workshop_idle` (`016f730bb88f7f7c`) | 21 → 7 | 47 (49–95, 572–631 px) → **47** (same) | P-9 → **P-9** | 47 |

**The accepted sets** (56: Amendment 6's two, the smoke set, the 12 v4 sets and the 41 g3 sets). All pass under both
bakers. No P-5 figure and no P-9 chain grew on any of the 66 sets (`compare.py` checks it).
- P-5, worst accepted: `sonic_bat_walk` 850 → **149**, `vampire_bat_fiend_walk` 673 → 34, `rhino_beetle_attack` 851
  → **42** (the plan's flat-backdrop replay gave 324; the fitted surface lowers it, as §A8.3 expected),
  `grav_harvester_walk` 791 → 0, `ghoul_thrall_attack` 508 → 8, `thorn_viper_attack` 308 → 13. The 12 v4 sets at most
  26 (gargoyle walk; were up to 133). The fixture `aether_automaton_idle` 133 (frame 41) → 17 (frame 31).
- The limit 1000 now leaves **3.5 times** the worst correct set (`abomination_behemoth_attack`, 288) and 6.7 times
  the worst set accepted before (149). The welder's 660 (spark rims, a matte refused by P-6) is the closest.
- P-9, longest accepted chain: `grav_harvester_attack` 23 (unchanged; revealed gaps in a gem ring, inspected for the
  plan), then `sonic_bat_attack` 14; `brood_mite_walk` 14 → none, `necro_mortar_attack` 7 → 4.
  - Where the reported chain moved to another hole of the same length (`hive_matron_attack` 1 frame, frame 13 at
    264 px → frame 14 at 272 px), the frame-14 hole was there under version 4 as well and at least as large. The
    opaque core only removes pixels, and the earlier frame wins ties.

**Cost.** The slowest sets timed one at a time, each baker in turn (the parallel run of 66 sets, six at once on a
shared host, is too noisy to compare: 10.6 to 14.5 s for version 4 and 11.3 to 18.6 s for version 5): `brood_mite_attack` 10.1 s → 10.0 s, `colossus_mech_attack` 9.5 → 9.6, `welder_drone_attack`
9.6 → 9.9, `stag_behemoth_attack` 9.1 → 9.4. At most 1.03 times, below the plan's 1.5.

**Synthetic cases** (`checks.rs`, `core_hole.rs`, `plates_tests.rs`):
- U-R1: a 5×5 spark kept at alpha 255 with a ring 2 to 6 px out dropped at 20 % spark (bin 1017 against the spark's
  3550, beyond `far_min`) gives P-5 0, and the ring raises `far_transparent_ppm`.
- U-R2: beside a block at bin 1020, a transparent pixel at bin 512 (`512·255 = 128·1020`) counts. Beside one at 1022,
  a pixel at 513 (`513·255 = 128·1022 − 1`) does not.
- U-R3: between two silhouette pixels at equal distance, the left one (first in row-major order) decides. Equal
  pixels give the same figure mirrored; a faint left and a bright right count the pixel, and mirrored they do not.
- U-Q1 keeps its figures: the 30×30 hole carries the subject's colour and measures 5936 ppm, as before.
- U-H14: a 40×40 square at alpha 200 in frame 0 (silhouette, not opaque) that falls below the silhouette in frames
  1 to 39 leaves no core hole. U-H15, the same square opaque in frame 0, is refused: frames 1–39, 1600 px.
  U-H1 to U-H13 keep their figures.
- T-R1: the fixture with a 5×5 spark 40 px right of its frame-0 box in frames 30–39, ringed by a 4-px halo at 20 %
  spark over the record's backdrop, kept at 255 and dropped at 0 (re-encoded lossless, re-hashed), passes P-5 at
  17 ppm (the fixture's own). `far_transparent_ppm` is 47 against the fixture's 30.
- T-R2: the same halo in the spark's full colour is refused by P-5, 1295 ppm at frame 31. The region is the halo's
  box joined with the fixture's own two counted pixels of frame 31 (x 717–718, y 177), since frame 31 is also the
  fixture's worst frame. The plan asked for a region within the halo's box; the test asserts that exact union.
- T-H3: T-H1's square at alpha 200 in every frame and 100 in frames 30–69 (the clip unchanged) gives no core hole.
  T-H1 keeps its figures (frames 30–69, 880 px).

## 14. WP-H4a: the Automaton Directorate's production hand-in (Amendment 7 §A7.7)

Not scratch: the atlases of this section are committed under `assets/textures/` on `t3/wp-h4a-handin`. The clips and
plate sets stay in the media repository (A7.2, A7.3).

- **Inputs.** Media repository `close2/space-scuffle-media-pipeline` at
  `eea1fa54111174fc4d39c73dd207aa6dd9ed9519` (an ancestor of its `main`; it holds all 442 accepted g3 sets and the
  three clips regenerated by Amendment 8 at or after `cf374b0`), checked out at `~/scratch/media-pipeline`. Release
  baker of `bbf195de` (`PLATES_ALGORITHM_VERSION` 5).
- **Hand-in v2.** `import-handin --media ~/scratch/media-pipeline --clip <stem> --agent "owner (Flow pipeline of the
  media repository, flow/chain_g3.sh)"` for every published, non-`damaged` clip of the faction's 30 identities: **69
  `external_downloaded` lines**, none refused. The generation log does not name who ran Flow; the agent text says
  what is known (the owner's Flow pipeline and its driver).
- **Bake.** `bake-unit-videos --unit <slug> --<state> raw/videos_g3/<stem>.mp4 --plates <state>=plates/g3/<stem>/<id>
  … --videos-dir raw/videos_g3 --media-source ~/scratch/media-pipeline=eea1fa54… --ledger docs/evidence/veo/ledger.jsonl`
  (script `~/scratch/wp-h4a/bake.sh`, logs `~/scratch/wp-h4a/bake-logs/`). No `media_style.ron` change: every
  state baked with the existing `loops` treatment.

### 14.1 What ships: 26 identities, 59 states, 128.2 MB of PNG

Nine units (`railgun_crawler`, `shock_golem`, `jet_jumper`, `specter_android`, `napalm_wheeler`, `colossus_mech`,
`repair_shuttle`, `cloak_gunship`, `omni_probe_drone`) and all 17 structures. Each replaces its slate atlas in place,
except `colossus_mech`, which had none (`MissingAsset` before). Atlases 2.76 MB (`specter_android`) to 6.03 MB
(`weapons_arsenal_dome`), 4.93 MB mean (128 217 974 bytes); one commit, under the 300 MB line (S-5). The mode atlas
`railgun_crawler-siege_mode` is unchanged (A7.6).

P-figures of every shipped state as baked (P-3 in sRGB steps, P-5 and P-6 in ppm, P-7 in per mille, P-9 the longest
chain):

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `railgun_crawler` | idle | `6379326715c459db` | 0 | 0 | 0 | 333–337 | none |
| `railgun_crawler` | walk | `f865108cdc935c72` | 0 | 0 | 0 | 342–344 | none |
| `railgun_crawler` | attack | `0b623b47f7180e7a` | 0 | 2 | 0 | 321–338 | none |
| `shock_golem` | idle | `b349793db5d507d7` | 0 | 10 | 0 | 262–268 | none |
| `shock_golem` | walk | `5da29e7f92aa596e` | 0 | 8 | 0 | 230–255 | none |
| `shock_golem` | attack | `7e7498361758f1d2` | 1 | 13 | 0 | 260–272 | none |
| `jet_jumper` | idle | `bb3d6b6075b811b9` | 0 | 0 | 0 | 115–118 | none |
| `jet_jumper` | walk | `d66ca4a2ae6ec664` | 1 | 7 | 0 | 107–119 | 1 frames (16..=16, 423..423 px) |
| `jet_jumper` | attack | `c99fbd2240483b66` | 1 | 16 | 0 | 113–119 | 9 frames (14..=22, 234..642 px) |
| `specter_android` | idle | `82247266bef5c710` | 0 | 6 | 0 | 124–126 | none |
| `specter_android` | walk | `73d62ddf91036922` | 0 | 0 | 0 | 103–118 | 2 frames (76..=77, 239..273 px) |
| `specter_android` | attack | `42344d09983e0d36` | 0 | 0 | 0 | 123–135 | none |
| `napalm_wheeler` | idle | `783eb55dc9f235ba` | 1 | 0 | 0 | 298–303 | none |
| `napalm_wheeler` | walk | `d83c17959763ed4d` | 0 | 0 | 0 | 297–302 | none |
| `napalm_wheeler` | attack | `aff17fb0ce4f2a0a` | 1 | 3 | 0 | 294–320 | none |
| `colossus_mech` | idle | `09231d916d070bd1` | 0 | 0 | 0 | 212–215 | none |
| `colossus_mech` | walk | `d4ff099fcd400084` | 0 | 0 | 0 | 210–218 | none |
| `colossus_mech` | attack | `4498e4a48063d32b` | 0 | 6 | 0 | 214–223 | 3 frames (43..=45, 266..268 px) |
| `repair_shuttle` | idle | `fc95fd4254d1c814` | 0 | 3 | 0 | 293–295 | none |
| `repair_shuttle` | walk | `64ca3956e611260d` | 0 | 33 | 0 | 280–282 | none |
| `cloak_gunship` | idle | `27038d61e623b3e0` | 0 | 0 | 0 | 236–239 | none |
| `cloak_gunship` | walk | `9919118dfde11490` | 0 | 0 | 0 | 238–240 | none |
| `cloak_gunship` | attack | `92a17fd8de321a21` | 1 | 0 | 9 | 227–240 | 1 frames (43..=43, 411..411 px) |
| `omni_probe_drone` | idle | `213a1baeb161ee3d` | 0 | 0 | 0 | 182–182 | none |
| `omni_probe_drone` | walk | `36082e00c184bede` | 1 | 14 | 0 | 183–185 | none |
| `foundry_core_dome` | constructing | `87d15081d4605177` | 0 | 2 | 0 | 329–329 | none |
| `foundry_core_dome` | idle | `569b7fe798f3043c` | 0 | 3 | 0 | 319–319 | none |
| `orbital_relay_dome` | constructing | `d3fe3cf36b5a05f2` | 0 | 6 | 0 | 287–288 | none |
| `orbital_relay_dome` | idle | `40644f2a5a36a802` | 1 | 0 | 0 | 272–272 | none |
| `planetary_bulwark_dome` | constructing | `059bac282b9b0cfd` | 0 | 7 | 0 | 359–363 | none |
| `planetary_bulwark_dome` | idle | `3cb51b0bd95bd201` | 0 | 0 | 0 | 331–332 | none |
| `capacitor_dome` | constructing | `f2e418c8ad9deb14` | 0 | 3 | 0 | 319–320 | none |
| `capacitor_dome` | idle | `ca5d4d57650a9f6b` | 0 | 3 | 0 | 315–316 | none |
| `plasma_siphon_dome` | constructing | `0118341b27b4450c` | 1 | 18 | 0 | 307–310 | none |
| `plasma_siphon_dome` | idle | `8375b5b9d41a7a9d` | 0 | 3 | 0 | 284–286 | none |
| `assembly_bay_dome` | constructing | `720b758962302e9a` | 0 | 7 | 0 | 384–385 | none |
| `assembly_bay_dome` | idle | `7af2b3a2e92631aa` | 1 | 2 | 0 | 365–365 | none |
| `mechanics_lab_dome` | constructing | `fecb836bcafc3b46` | 0 | 2 | 0 | 305–308 | none |
| `mechanics_lab_dome` | idle | `2e78a5cbbbba1f0f` | 0 | 3 | 0 | 277–278 | none |
| `fortress_bunker_dome` | constructing | `f41019366481adfc` | 0 | 19 | 0 | 386–388 | none |
| `fortress_bunker_dome` | idle | `9d187a9f6af14515` | 0 | 2 | 0 | 361–361 | none |
| `radar_beacon_dome` | constructing | `d634c90203fe3e75` | 0 | 7 | 0 | 270–270 | none |
| `radar_beacon_dome` | idle | `4b9e1b11a7682961` | 0 | 3 | 0 | 252–253 | none |
| `flak_array_dome` | constructing | `03914577183fe465` | 0 | 38 | 0 | 316–319 | none |
| `flak_array_dome` | idle | `a7d664e0610a2579` | 0 | 0 | 0 | 302–302 | none |
| `machining_plant_dome` | constructing | `59b1ad96407896e9` | 0 | 3 | 0 | 312–314 | none |
| `machining_plant_dome` | idle | `d97e47db4705d23b` | 0 | 0 | 0 | 304–304 | none |
| `covert_ops_nexus_dome` | constructing | `a21c6d4a1e7c6c52` | 0 | 3 | 0 | 328–329 | none |
| `covert_ops_nexus_dome` | idle | `1c9ee278b6a0b7d7` | 1 | 0 | 0 | 313–313 | none |
| `aerospace_hangar_dome` | constructing | `b5efe834379c034f` | 1 | 29 | 0 | 339–340 | none |
| `aerospace_hangar_dome` | idle | `bbfe24ac6bee39a3` | 1 | 3 | 0 | 323–324 | none |
| `weapons_arsenal_dome` | constructing | `f4b384413d447992` | 0 | 2 | 0 | 379–382 | none |
| `weapons_arsenal_dome` | idle | `704a861eeb269c04` | 0 | 0 | 0 | 367–368 | none |
| `fusion_reactor_dome` | constructing | `69e4abfebb46428b` | 1 | 5 | 0 | 391–392 | none |
| `fusion_reactor_dome` | idle | `d675738d0cff5a99` | 0 | 2 | 0 | 377–377 | none |
| `tech_module_pod` | constructing | `213461faa46fcf14` | 0 | 11 | 0 | 320–322 | none |
| `tech_module_pod` | idle | `633b65763150aa68` | 1 | 10 | 0 | 284–288 | none |
| `duplicator_module_pod` | constructing | `6598e85cc42f4a80` | 0 | 2 | 0 | 331–334 | none |
| `duplicator_module_pod` | idle | `401aecbf5a392f8f` | 0 | 3 | 0 | 299–299 | none |

### 14.2 What does not ship, and why

An identity ships whole or not at all (A7.7). Four of the faction's 30 identities keep their slate atlases. Their
ledger lines stay: they record genuine hand-ins, and a later bake of the same clips cites them.

| Identity | Cause | Figures |
|---|---|---|
| `pulse_bot` | **Scale lock refuses a ground unit's Idle and Walk** (`SeamRepairRefused`). The subject stands on the ground and breathes; it does not hover, so §A3.9's hovering-state override does not apply. Stopped and reported, not overridden | Idle: fitted growth −1.35 %, largest departure 1.61 % (limit 0.5 %). Walk (probed alone, scratch output): growth −1.80 %, departure 13.35 %. Attack bakes (scratch probe; P-5 9 ppm, P-9 6 frames) |
| `welder_drone` | **Publishes Cast; the media repository has no g3 Cast clip.** Baked, its atlas lacks Cast and the strict audit refuses it (`PublishedActionMissing`, a required identity) | Idle was refused by the scale lock (growth 0.82 %, departure 0.54 %): a hover bob (log: "hovering in place"; checked by eye), so a `scale_lock: false` override is due when it ships; with it the three g3 states bake. Not committed, since the identity does not ship |
| `sky_bastion` | **Publishes Attack; no g3 Attack clip** | Idle and Walk bake |
| `vector_interceptor` | **Publishes Attack; no g3 Attack clip** | Idle and Walk bake |

### 14.3 Verification

- **`audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`**: 34 of 34 required identities verified, every
  shipped identity `Verified`. Against `bbf195de` the only change is `colossus_mech` (`MissingAsset` → `Verified`).
- **`tools/media_verify/run --rebake all`** against a blobless clone of the public repository at the pin
  (`~/scratch/wp-h4a/media-verify/`): **26 atlases with media, 26 passed, 0 failed**, every one re-baked byte for
  byte (59 slices; clip, `plates.ron`, P-1, P-2 and S-1 checked). Log `~/scratch/wp-h4a/media-verify.log`.
- **Review sheets for the owner (S-4)**, `~/scratch/wp-h4a/review/`: `matte-sheet/` (the baker's sheet: sand, black,
  checker, alpha and source per state) and `states/` (every frame of every state over `#141414` and `#ebebeb`). For
  the owner's eye: faint streaks beside `cloak_gunship`'s Walk on the dark ground (the clip's own motion lines, as
  Amendment 8 §A8.5 found on the gargoyle's old walk). Amendment 8's flagged `stellar_portal_dome_construct` belongs
  to the Cosmic Enclave (WP-H4b), not to this batch.
- **Tests.** `cargo gate quick` green. Also run: `handin_tests`, `ledger_tests`, and the client's
  `round2_visual_tests`, `mode_atlas_gpu_tests`, `lab_scene_tests`, `terrain_tests`, `runtime_assets_tests` and
  `sync_steady_state_tests` (lavapipe), all green. `smog_golden_tests`' four system goldens are re-recorded; with
  the previous atlases put back, all 19 tests pass on the old values. `matte_v2_tests` is green after the orchestrator's note (plan §A7.13):
  T-1 skips states with a media reference, and T-2 to T-8 exempt plated states from the opacity check. Neither scope
  may be empty.
- **Verdict:** none. The batch waits for the owner's sheet approval before it is merged (A7.7).

## 15. WP-H4a follow-up: the four held-back Directorate identities (plan §A7.14)

Not scratch: the two shipped atlases are committed under `assets/textures/` on `t3/wp-h4a2-handin`.

- **Inputs.** Media repository at `1f3b91c66206838bc186636049c191862acad5c9` (new clips `welder_drone_cast`,
  `sky_bastion_attack`, `vector_interceptor_attack`; regenerated `pulse_bot_idle` and `pulse_bot_walk`; their sets
  accepted at `PLATES_ALGORITHM_VERSION` 5), checked out at `~/scratch/media-pipeline`. Release baker of `fc33376b`.
- **Hand-in v2.** `import-handin --media … --clip <stem> --agent "owner (Flow pipeline of the media repository,
  flow/chain_g3.sh)"` for the five new clips: five `external_downloaded` lines, none refused.
- **Bake.** As §14, with `--media-source ~/scratch/media-pipeline=1f3b91c6…` (script `~/scratch/wp-h4a2/bake.sh`,
  logs `~/scratch/wp-h4a2/bake-logs/`). The welder's bake needed a `media_style.ron` override (Idle
  `scale_lock: false`), which is not committed because the welder is held back (15.2).
- **Review.** The owner waived the visual review for this follow-up (2026-12-15).

### 15.1 What ships: 2 identities, 6 states, 9.48 MB of PNG

`sky_bastion` 4.93 MB and `vector_interceptor` 4.56 MB (9 482 870 bytes; the slate atlases they replace were
9 090 645).

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `sky_bastion` | idle | `f1614575fcf455ae` | 1 | 3 | 0 | 298–307 | none |
| `sky_bastion` | walk | `dfff408c4b99c6f2` | 0 | 3 | 0 | 304–308 | none |
| `sky_bastion` | attack | `704b3ebabe2a1977` | 0 | 32 | 0 | 285–313 | none |
| `vector_interceptor` | idle | `b2dabd1d625a10c5` | 0 | 3 | 0 | 260–264 | none |
| `vector_interceptor` | walk | `12457b9a1cd49917` | 0 | 0 | 0 | 260–263 | none |
| `vector_interceptor` | attack | `2df0a6769f21d0b7` | 1 | 162 | 0 | 255–275 | none |

### 15.2 What does not ship

| Identity | Cause | Figures |
|---|---|---|
| `pulse_bot` | **Scale lock refuses the regenerated ground Idle and Walk** (`SeamRepairRefused`). A ground unit, so no hovering override | Idle: growth −0.97 %, departure 1.02 %. Walk (probed alone): growth −1.88 %, departure 10.99 %. Attack bakes (P-5 9 ppm, P-9 6 frames) |
| `welder_drone` | **Held back by the orchestrator (2026-12-15): `weld_sparks` reads faintly over bright ground** once the welder's bubble is see-through. `weapon_battle_gpu_tests`, wave 3 Above: 28 px changed against the 30 required (slate atlas: 59); against its blank run 23 px (slate: 47). Across 161, Below 86. The spark's glow fell on the slate atlas's opaque dark disc and now falls on bright concrete seen through clear glass. The atlas is not at fault (it does not draw the impact); the effect data needs a readability decision (brighter, larger or a darker core) before the plated welder lands | All four g3 states baked and verified (below); Idle needs `scale_lock: false` (hover bob: growth 0.81 %, departure 0.55 %, limit 0.5 %) |

The welder's g3 bake, as measured (not committed; `~/scratch/wp-h4a2/bake-logs/welder_drone.log`):

| State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---:|---:|---:|---|---|
| idle | `ff46a986037f7b2a` | 0 | 0 | 0 | 175–176 | none |
| walk | `f269e9f03de6cc15` | 1 | 0 | 0 | 175–176 | none |
| attack | `577f157055bc33db` | 0 | 16 | 1 | 140–178 | 1 frames (53..=53, 210..210 px) |
| cast | `bc611206bbe41d6b` | 0 | 0 | 0 | 176–180 | 1 frames (61..=61, 200..200 px) |

The welder keeps its slate atlas and `nectar_worker` stays the copy of that slate donor (Amendment 9). The ledger
lines of `pulse_bot`'s two regenerated clips and of `welder_drone_cast` stay as genuine hand-ins.

### 15.3 Verification

- `placeholders check`: 39 placeholders, every one installed; `nectar_worker` is again byte for byte `main`'s copy
  of the slate `welder_drone`.
- `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: 34 of 34 required identities verified;
  `sky_bastion` and `vector_interceptor` `Verified` on their g3 atlases, `pulse_bot` and `welder_drone` `Verified`
  on their slate atlases.
- **`tools/media_verify/run`**: with the welder's override and atlas, `--rebake auto --diff-base fc33376b` (a full
  re-bake, since `media_style.ron` had changed) passed 29 of 29 atlases byte for byte against a blobless clone of
  the public repository at both pins (`~/scratch/wp-h4a2/media-verify.log`). As committed, without the welder,
  `--rebake none` passes 28 of 28 (`~/scratch/wp-h4a2/media-verify2.log`); the two shipped atlases were among the
  29 re-baked byte for byte.
- **Tests.** `media_tests`, `placeholder_tests`, `matte_v2_tests`, `provenance_tests`, the gate crate's tests, and the
  client's `smog_golden_tests`, `runtime_media_tests`, `render_pool_gpu_tests`, `stance_gpu_tests` and
  `weapon_battle_gpu_tests` (lavapipe, one target at a time): green. `smog_golden_tests` keeps `main`'s goldens:
  `sky_bastion` and `vector_interceptor` move none of them.
- **Three GPU targets the package tier had not selected for WP-H4a** (orchestrator's notes, 2026-12-15):
  `render_pool_gpu_tests` was already red on `main` from WP-H4a's `cloak_gunship` (a clear-glass flyer changes 19.4 %
  of its footprint against a 20 % control; the control is now 10 %); `stance_gpu_tests` now judges only the pixels
  a unit draws under the furrow; `weapon_battle_gpu_tests` keeps its 30 px and holds `welder_drone` back (15.2).
  The gate catalog's new `shipped atlases` rule makes a change to `assets/textures/**` select every client and
  `client_diagnostics` target and every GPU binary.

## 16. WP-H4b: the Cosmic Enclave's production hand-in, and `pulse_bot` (plan §A7.15)

Not scratch: the atlases of this section are committed under `assets/textures/` on `t3/wp-h4b-handin`. The clips and
plate sets stay in the media repository (A7.2, A7.3).

- **Inputs.** Media repository at `1f3b91c66206838bc186636049c191862acad5c9` (every Enclave clip with an accepted
  set at `PLATES_ALGORITHM_VERSION` 5, including the regenerated `prism_weaver_attack` of §A8.5), checked out at
  `~/scratch/media-pipeline`. Release baker of `220cb88e`.
- **Hand-in v2.** `import-handin --media … --clip <stem> --agent "owner (Flow pipeline of the media repository,
  flow/chain_g3.sh)"` for every published, non-`damaged` clip of the faction's 31 identities: **74
  `external_downloaded` lines**, none refused.
- **Bake.** As §14, with `--media-source ~/scratch/media-pipeline=1f3b91c6…` (script `~/scratch/wp-h4b/bake.sh`,
  logs `~/scratch/wp-h4b/bake-logs/`). The faction needed no `media_style.ron` change; `pulse_bot` bakes with the
  owner's override (16.3).

### 16.1 What ships: 28 Enclave identities, 66 states, 177.9 MB of PNG

12 units (`astral_vagrant`, `cerebral_elder`, `mothership_carrier`, `phase_prism_saucer`, `prism_weaver`,
`prismatic_saucer`, `saucer_interceptor`, `shadow_visitor`, `stealth_eye_orb`, `tripod_annihilator`, `void_goliath`,
`warp_strider`) and all 16 structures. `mothership_carrier` and `saucer_interceptor` replace their slate atlases;
the other 26 had none (`MissingAsset` before). Atlases 2.75 MB (`psi_pylon_dome`) to 12.42 MB (`prism_weaver`),
6.35 MB mean. With the five re-copied placeholders (16.4) the commit holds 203.6 MB of PNG, under the 300 MB line
(S-5).

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `astral_vagrant` | idle | `b87803b162892427` | 1 | 7 | 0 | 89–90 | none |
| `astral_vagrant` | walk | `80c838d63b48d55a` | 0 | 21 | 0 | 149–185 | none |
| `astral_vagrant` | attack | `a22de4b795db7cd9` | 1 | 21 | 0 | 85–91 | 3 frames (53..=55, 260..375 px) |
| `cerebral_elder` | idle | `da993b440d54e80c` | 0 | 0 | 0 | 149–153 | none |
| `cerebral_elder` | walk | `5d6396da41df2f4b` | 0 | 0 | 0 | 205–211 | 2 frames (77..=78, 239..317 px) |
| `cerebral_elder` | attack | `9a9fbc638b081e8a` | 1 | 0 | 0 | 129–154 | 4 frames (45..=48, 268..531 px) |
| `mothership_carrier` | idle | `4165d3ada8988369` | 0 | 0 | 0 | 440–441 | none |
| `mothership_carrier` | walk | `e2cc739cde075c20` | 0 | 0 | 0 | 437–438 | none |
| `mothership_carrier` | attack | `318bc81482394519` | 0 | 0 | 0 | 439–452 | none |
| `phase_prism_saucer` | idle | `f01ce0b39185addf` | 0 | 0 | 0 | 234–238 | none |
| `phase_prism_saucer` | walk | `f7903fc5758798ad` | 1 | 0 | 0 | 227–229 | none |
| `prism_weaver` | idle | `195bf44d0f1dfe72` | 1 | 0 | 0 | 264–265 | none |
| `prism_weaver` | walk | `09e7ef00bcac595c` | 0 | 3 | 0 | 261–264 | none |
| `prism_weaver` | attack | `329c6c8439c5eeed` | 0 | 3 | 0 | 261–300 | none |
| `prismatic_saucer` | idle | `560df4cfa9a1f31a` | 1 | 0 | 0 | 285–285 | none |
| `prismatic_saucer` | walk | `95365c9651aa02fc` | 0 | 0 | 0 | 274–277 | none |
| `prismatic_saucer` | attack | `34fd07121d637b1b` | 1 | 0 | 0 | 281–304 | none |
| `saucer_interceptor` | idle | `07f79e08c0d2b26e` | 1 | 10 | 0 | 193–193 | none |
| `saucer_interceptor` | walk | `23bcd23ce9f720de` | 0 | 0 | 0 | 191–193 | none |
| `saucer_interceptor` | attack | `bd7ad45d56e78f57` | 0 | 0 | 0 | 183–197 | none |
| `shadow_visitor` | idle | `6cd7d3ec1001ec7d` | 1 | 13 | 0 | 126–133 | none |
| `shadow_visitor` | walk | `45efcb9487515d4d` | 1 | 128 | 0 | 117–128 | 2 frames (9..=10, 236..268 px) |
| `shadow_visitor` | attack | `68a2856f4e4d4d36` | 1 | 6 | 13 | 111–172 | 5 frames (47..=51, 329..729 px) |
| `stealth_eye_orb` | idle | `61ac550b6e40ba2d` | 0 | 0 | 0 | 235–236 | none |
| `stealth_eye_orb` | walk | `a3fe51679b4c2177` | 0 | 4 | 0 | 228–233 | none |
| `tripod_annihilator` | idle | `b5bcff176d45d73f` | 1 | 8 | 0 | 91–93 | none |
| `tripod_annihilator` | walk | `94687ce98e8a9659` | 0 | 8 | 0 | 83–93 | none |
| `tripod_annihilator` | attack | `6ad8476dcfd9f010` | 0 | 0 | 0 | 93–106 | none |
| `void_goliath` | idle | `64976c9fb63fdc30` | 0 | 0 | 0 | 226–231 | none |
| `void_goliath` | walk | `2b5d7ea704d9294b` | 0 | 8 | 0 | 219–229 | none |
| `void_goliath` | attack | `4359f45b83176352` | 0 | 0 | 0 | 213–233 | 1 frames (39..=39, 290..290 px) |
| `warp_strider` | idle | `bd938bcfd20a751f` | 0 | 0 | 0 | 146–152 | none |
| `warp_strider` | walk | `5fd8e6131c335b39` | 0 | 5 | 0 | 145–153 | none |
| `warp_strider` | attack | `a154e6c1150cc3a9` | 0 | 0 | 0 | 150–162 | none |
| `celestial_beacon_dome` | constructing | `fe80080fb12d06fe` | 0 | 0 | 0 | 117–121 | none |
| `celestial_beacon_dome` | idle | `ccac963bd6b25763` | 1 | 14 | 0 | 122–123 | none |
| `citadel_nexus_dome` | constructing | `a9292c7d6c2173ba` | 1 | 0 | 0 | 182–187 | none |
| `citadel_nexus_dome` | idle | `0fcd6376c338566f` | 1 | 0 | 0 | 249–250 | none |
| `crystalline_forge_dome` | constructing | `2f29e7bd9f8d9717` | 0 | 0 | 0 | 330–333 | none |
| `crystalline_forge_dome` | idle | `1086a95d9edec4b1` | 0 | 0 | 0 | 338–339 | none |
| `cybernetics_conduit_dome` | constructing | `1924f5366c5183e5` | 1 | 0 | 0 | 127–132 | none |
| `cybernetics_conduit_dome` | idle | `eeebd12f97280ebe` | 1 | 0 | 0 | 132–133 | none |
| `harmonic_recharge_dome` | constructing | `e5903dcc9063cc3e` | 0 | 0 | 0 | 340–348 | none |
| `harmonic_recharge_dome` | idle | `2625bd935c0e8a5d` | 0 | 0 | 0 | 343–343 | none |
| `phase_gate_dome` | constructing | `739ddf5704bf2318` | 0 | 0 | 0 | 160–164 | none |
| `phase_gate_dome` | idle | `fc9c50e14d9ed9f1` | 0 | 4 | 0 | 233–244 | none |
| `psi_pylon_dome` | constructing | `22d95a2f58a430aa` | 0 | 0 | 0 | 87–97 | none |
| `psi_pylon_dome` | idle | `745ab503df0c9f19` | 0 | 0 | 0 | 116–117 | none |
| `psionic_archives_dome` | constructing | `4af025ca10c4ff67` | 0 | 0 | 0 | 80–84 | none |
| `psionic_archives_dome` | idle | `d36c72416e58e1b3` | 0 | 14 | 0 | 110–111 | none |
| `rift_siphon_dome` | constructing | `574b0bb59b44797f` | 0 | 0 | 0 | 248–256 | 5 frames (46..=50, 222..231 px) |
| `rift_siphon_dome` | idle | `aa7114bd47d91f91` | 0 | 0 | 0 | 282–287 | none |
| `robotic_assembly_bay_dome` | constructing | `668a787ba9839670` | 0 | 0 | 0 | 300–305 | 5 frames (19..=23, 252..948 px) |
| `robotic_assembly_bay_dome` | idle | `bf77bf41535b2c40` | 0 | 0 | 0 | 313–314 | none |
| `robotic_foundry_dome` | constructing | `5461036aa26e85dd` | 0 | 0 | 0 | 311–313 | none |
| `robotic_foundry_dome` | idle | `d5f88c3fce20dc27` | 1 | 4 | 0 | 430–432 | none |
| `stellar_portal_dome` | constructing | `0ebfb3fef66bd876` | 0 | 8 | 0 | 169–176 | 22 frames (55..=76, 260..317 px) |
| `stellar_portal_dome` | idle | `923289786f5e7320` | 0 | 0 | 0 | 215–217 | none |
| `templar_conclave_dome` | constructing | `5a2bc9ee50014ae1` | 1 | 0 | 0 | 159–163 | none |
| `templar_conclave_dome` | idle | `ee5f37f1ac76b903` | 1 | 8 | 0 | 207–208 | none |
| `tesla_sentinel_dome` | constructing | `7e157323ea8c4a60` | 1 | 19 | 0 | 130–135 | none |
| `tesla_sentinel_dome` | idle | `0de2a92f44bd3b3b` | 1 | 6 | 0 | 134–136 | none |
| `void_sanctuary_dome` | constructing | `70c0e8c0e87effd1` | 0 | 3 | 0 | 190–201 | 4 frames (68..=71, 224..405 px) |
| `void_sanctuary_dome` | idle | `cfc88bcedbbf5889` | 1 | 0 | 0 | 283–284 | none |
| `warp_gate_dome` | constructing | `a6b82b3028bef2a4` | 1 | 0 | 0 | 146–149 | 1 frames (62..=62, 201..201 px) |
| `warp_gate_dome` | idle | `9a184b58ea1194f8` | 0 | 0 | 0 | 214–215 | none |

**`stellar_portal_dome_construct`** (§A8.5): P-9 chains 22 frames (55 to 76), under the limit of 24. Its review sheet
shows the atlas's 16 Constructing frames and, below them, every clip frame from 48 to 95, matted with the set's alpha
and unmixed against its backdrop, over both grounds (`~/scratch/wp-h4b/tools/clip_frames.py`).

### 16.2 What does not ship, and why

| Identity | Cause | Figures |
|---|---|---|
| `psi_grey` | **Scale lock refuses a ground unit's Idle** (`SeamRepairRefused`). It stands and breathes; no hovering override applies. Stopped and reported, not overridden. Keeps its slate atlas | Idle: fitted growth −1.62 %, largest departure 1.78 % (limit 0.5 %). Walk and Attack bake alone (scratch probe `~/scratch/wp-h4b/psi-probe/`): Walk P-5 77 ppm; Attack P-5 158 ppm, P-9 8 frames (43..=50) |
| `flying_saucer` | **Publishes Attack; the media repository has no g3 Attack clip** (`PublishedActionMissing`) | Idle and Walk bake |
| `grav_harvester` | **Publishes Cast; no g3 Cast clip** (`PublishedActionMissing`) | Idle, Walk and Attack bake |

Their ledger lines stay: they record genuine hand-ins, and a later bake of the same clips cites them.

### 16.3 `pulse_bot` (owner's decision, 2026-12-15)

The owner chose to "ignore the size-inconsistency of the pulse bot". `loops.overrides.pulse_bot` gives Idle and
Walk `scale_lock: false`; Idle keeps the cross-fade of 2, Walk takes 0 (a cross-fade of 2 doubled the robot at the
restart on the sheet). 8.55 MB of PNG, replacing the slate atlas.

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `pulse_bot` | idle | `01f8ceef4d974e08` | 0 | 0 | 0 | 171–172 | none |
| `pulse_bot` | walk | `92a6cc5a4250f705` | 1 | 16 | 0 | 157–173 | none |
| `pulse_bot` | attack | `6656df5813a03a04` | 0 | 9 | 0 | 159–172 | 6 frames (54..=59, 298..530 px) |

### 16.4 Verification

- `placeholders check`: 39 placeholders, every one installed. `amber_pollen_dome`, `amber_ferry_dome` and
  `amber_ferry_cocoon` are byte copies of the g3 `mothership_carrier`, `sonic_bat` and `tongue_chameleon` of the g3
  `saucer_interceptor` (Amendment 9).
- `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: 34 of 34 required identities verified; the 28
  Enclave identities and `pulse_bot` are `Verified`. Before `placeholders install`, the five placeholders were refused
  (`PlaceholderDonorChanged`), as Amendment 9 says.
- **`tools/media_verify/run --rebake auto --diff-base 220cb88e`** (a full re-bake, since `media_style.ron` changed)
  against a blobless clone of the public repository at both pins (`~/scratch/wp-h4b/media-verify/`): **57 atlases with
  media, 57 passed, 0 failed**, every one re-baked byte for byte. Log `~/scratch/wp-h4b/media-verify.log`.
- **Review sheets for the owner (S-4)**, `~/scratch/wp-h4b/review/`: `states/<identity>.png` (every frame of every
  state over `#141414` and `#ebebeb`, the format of §14) and `items.json`. For the owner's eye:
  - `stellar_portal_dome`'s Constructing, clip frames 48 to 95 (16.1);
  - the Walks of the 12 units end in the default cross-fade of 2 frames, which shows a faint double image at the
    restart (clearest on `warp_strider`); WP-H4a's units have the same default.
- **Tests** (one target at a time, GPU targets on lavapipe; logs `~/scratch/wp-h4b/tests/`):
  - `media_tests`, `placeholder_tests`, `matte_v2_tests`, `handin_tests` green. `plates_tests` green after the
    test-only fix of `31ab18a2`.
  - `provenance_tests`: `committed_records_without_framing_load_as_centre_crops` red, because `pulse_bot`'s slate
    record was the bundle's last format-1 record without framing. A proposed fix is handed back
    (`~/scratch/wp-h4b/provenance_format1-proposal.patch`); with it the target passes 43 of 43.
  - `smog_golden_tests` green on the re-recorded goldens; `runtime_media_tests` and `battle_card_tests` green.
  - `smog_golden_tests`' put-back proof: with `assets/textures` and the test file put back to `220cb88e`, all 19
    tests pass on the old values.
  - Client GPU targets run one by one on lavapipe, all green: `battle_hud_window_tests`,
    `battle_result_window_tests`, `capture_path_gpu_tests`, `combat_fx_slot_gpu_tests`, `concealment_gpu_tests`,
    `media_alpha_gpu_tests`, `glass_shadow_gpu_tests`, `burrow_mover_gpu_tests` and `attack_snapshot_gpu_tests`.
    The sweep stopped at `minimap_gpu_tests`: run with libtest's default thread count outside the gate, it filled
    the machine's memory (2026-12-15, 13:43). The remaining GPU targets are left to the verifier's `cargo gate
    package`, which runs them within the limits of `crates/gate/suites.ron`.
  - `cargo gate quick`: red only on the `provenance_tests` case above. Its first run also found
    `veo_reliability_tests` red: the tests named `pulse_bot`, whose new `loops` override kept Walk pinned and
    stopped the Gemini-path run at `LastFrameNeedsVertex`. A test-only commit (`d6062689`) picks the unit by
    property (no `loops` override); 19 of 19 pass.
- **Verdict:** none. The batch waits for the owner's sheet approval before it is merged (A7.7).

### 16.5 The orchestrator's decisions of 2026-12-15

- **`welder_drone` ships** (the owner: "just choose.. it really isn't that important. if it doesn't look good in the
  game, we will simply remake them"). The orchestrator chose a darker core for `weld_sparks`. As built: a first
  layer of the impact, an alpha-blended Radial `droplet` sprite on the new ramp `weld_backing` (near-black, opacity
  0.55 at its rim to 0.85 at its centre), size 0.44, duration 0.18, `sort_bias` −0.10, under the hot point; data
  only. `weapon_battle_gpu_tests` passes at its unchanged 30 px (5 of 5, lavapipe, `--test-threads=1`). The welder
  bakes as §15.2 measured (Idle `scale_lock: false`, cross-fade 0), 3.99 MB of PNG; `nectar_worker` is re-copied.
- **`psi_grey` ships** with `scale_lock: false` on its Idle (the owner's `pulse_bot` decision, extended by the
  orchestrator), cross-fade 2 judged on its sheet; 6.12 MB of PNG.
- `flying_saucer` and `grav_harvester` stay held for new Flow clips (shipped later, 16.6).

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `psi_grey` | idle | `bdeb176f26ec7c3f` | 0 | 15 | 0 | 104–106 | none |
| `psi_grey` | walk | `82495ac0119b4b9d` | 0 | 77 | 4 | 91–102 | none |
| `psi_grey` | attack | `53f2cab86a6f8b93` | 1 | 158 | 0 | 73–106 | 8 frames (43..=50, 547..1244 px) |
| `welder_drone` | idle | `ff46a986037f7b2a` | 0 | 0 | 0 | 175–176 | none |
| `welder_drone` | walk | `f269e9f03de6cc15` | 1 | 0 | 0 | 175–176 | none |
| `welder_drone` | attack | `577f157055bc33db` | 0 | 16 | 1 | 140–178 | 1 frames (53..=53, 210..210 px) |
| `welder_drone` | cast | `bc611206bbe41d6b` | 0 | 0 | 0 | 176–180 | 1 frames (61..=61, 200..200 px) |

### 16.6 `flying_saucer` and `grav_harvester` (media `118c1895`)

The media repository's commit `118c1895` added `flying_saucer_attack` and `grav_harvester_cast`. Both identities
bake whole from it (release baker, `--media-source` at `118c1895`; earlier references stay at `1f3b91c6`). The seam
treatment is the default for every looping state (scale lock 0 per mille, cross-fade 2); nothing was refused, so no
override is added. 19.07 MB of PNG in all, replacing their interim placeholders. `grav_harvester`'s Attack P-9 chain
is the 23-frame gem ring already inspected (Amendment 8). On the sheets, the subject is whole over both grounds, and
the Attack and Cast effects reach the cell's edge.

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `flying_saucer` | idle | `55b09a64b4d00413` | 0 | 0 | 0 | 242–242 | none |
| `flying_saucer` | walk | `1911baa8084ee01c` | 0 | 12 | 0 | 233–234 | none |
| `flying_saucer` | attack | `d3ab840ed2a0470c` | 0 | 0 | 0 | 233–250 | none |
| `grav_harvester` | idle | `340eed21f42feadc` | 0 | 0 | 0 | 198–199 | none |
| `grav_harvester` | walk | `4b254e250cda417f` | 1 | 0 | 0 | 205–208 | none |
| `grav_harvester` | attack | `93e8e519ef3944cc` | 0 | 0 | 0 | 187–226 | 23 frames (22..=44, 215..687 px) |
| `grav_harvester` | cast | `6047aa6aa9b54487` | 0 | 0 | 0 | 198–232 | none |

Their entries and the Enclave's now-empty grant leave `interim_placeholders.ron`; no placeholder uses either as a
donor. `placeholders check`: 82 placeholders, every one installed. `audit-media --strict`: 34 of 34 required
identities verified, both `Verified`.

- **Tests after the decisions** (one step at a time under `~/scratch/bin/heavy-run`): `provenance_tests` 43 of 43
  (with the format-1 fixture), `placeholder_tests`, `media_tests`, `matte_v2_tests` and `smog_golden_tests` (goldens
  re-recorded) green; `weapon_battle_gpu_tests` and `stance_gpu_tests` green. `stance_gpu_tests` needed a test-only
  fix: its clipless burrower stood in as `pulse_bot`, whose see-through atlas changes 228 pixels standing where the
  slate disc filled the bubble (burrowed 93, 40.8 % against 35 %); it now picks a stand-in with an opaque atlas.
- `audit-media --strict`: 34 of 34; `welder_drone` and `psi_grey` `Verified`; `placeholders check` passes.
- Review sheets `review/states/psi_grey.png` and `welder_drone.png` added; `items.json` lists 31 identities.
- **`tools/media_verify/run --rebake auto --diff-base 220cb88e`** on the final tree (a full re-bake): **59 atlases
  with media, 59 passed, 0 failed**, every one re-baked byte for byte, `welder_drone` and `psi_grey` included
  (`~/scratch/wp-h4b/media-verify2.log`). `cargo gate quick`: green.

## 17. WP-H4c: the Nocturne Coven's production hand-in (plan §A7.16)

Not scratch: the atlases of this section are committed under `assets/textures/` on `t3/wp-h4c-handin`. The clips and
plate sets stay in the media repository (A7.2, A7.3).

- **Inputs.** Media repository at `1f3b91c66206838bc186636049c191862acad5c9` (every Coven clip with its accepted set
  at `PLATES_ALGORITHM_VERSION` 5), checked out at `~/scratch/media-pipeline`. Release baker of `1429c811`.
- **Hand-in v2.** `import-handin --media … --clip <stem> --agent "owner (Flow pipeline of the media repository,
  flow/chain_g3.sh)"` for every non-`damaged` clip of the faction's 43 identities: **77 `external_downloaded`
  lines**, none refused.
- **Bake.** As §14, with `--media-source ~/scratch/media-pipeline=1f3b91c6…` (script `~/scratch/wp-h4c/bake.sh`,
  logs `~/scratch/wp-h4c/bake-logs/`). Ten units bake with the scale-lock overrides of 17.2.
- **Review.** The owner approved the sheets of the later WP-H4 packages in advance (2026-12-15, §A7.15). The sheets
  are in `~/scratch/wp-h4c/review/states/`, every frame of every state over `#141414` and `#ebebeb`, with
  `items.json`. For the owner's eye: a faint white wisp near `vampire_bat_fiend`'s tail in its late Walk frames
  (the clip's own motion line).

### 17.1 What ships: 30 Coven identities, 70 states, 196.3 MB of PNG

13 units (`abomination_behemoth`, `blighted_bloater`, `blood_batling`, `blood_spitter`, `bone_juggernaut`,
`crypt_stalker`, `dread_nosferatu`, `necro_acolyte`, `necro_mortar`, `soul_lantern`, `spectral_lasher`,
`vampire_bat_fiend`, `vampire_matriarch`) and 17 of the 19 structures. Each had been an interim placeholder (a copy
of a donor's atlas) and ships its first real atlas. Atlases 2.08 MB (`belfry_spire`) to 11.37 MB
(`spectral_lasher`), 6.54 MB mean (196 314 401 bytes); one commit, under the 300 MB line (S-5). The hand-in commit's
message says 196.4 MB: that was measured before `vampire_bat_fiend` was re-baked with no Walk cross-fade (17.2).

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `abomination_behemoth` | idle | `abecdeff00d471a9` | 0 | 0 | 0 | 248–252 | none |
| `abomination_behemoth` | walk | `368860802aea4651` | 1 | 4 | 0 | 224–271 | none |
| `abomination_behemoth` | attack | `a1ebb2487cbc16bd` | 0 | 288 | 0 | 199–252 | 2 frames (61..=62, 807..897 px) |
| `abomination_vault` | idle | `627f40333c236c12` | 1 | 0 | 0 | 363–364 | none |
| `abomination_vault` | constructing | `dd9dc5e395ddd8ec` | 0 | 0 | 0 | 338–340 | none |
| `alchemical_ossuary` | idle | `eb94028f8f0f07b7` | 0 | 3 | 4 | 240–242 | none |
| `alchemical_ossuary` | constructing | `5d50f650d34b9706` | 0 | 3 | 0 | 230–233 | none |
| `belfry_spire` | idle | `fb2246c0510e6a78` | 1 | 0 | 0 | 87–87 | none |
| `belfry_spire` | constructing | `76720e2944af0e21` | 0 | 19 | 0 | 78–79 | none |
| `blighted_bloater` | idle | `bb1d6ff7d50b37e3` | 0 | 0 | 0 | 221–225 | none |
| `blighted_bloater` | walk | `4ebdf3cc84cc3ac8` | 0 | 0 | 0 | 219–230 | none |
| `blighted_bloater` | attack | `7630c51910c3ffb3` | 0 | 16 | 0 | 164–226 | none |
| `blood_batling` | idle | `d136987ad675fe48` | 0 | 0 | 0 | 184–193 | none |
| `blood_batling` | walk | `abcf064b07be70a9` | 0 | 0 | 0 | 180–189 | none |
| `blood_batling` | attack | `dc2f260e84b73db5` | 0 | 4 | 0 | 122–188 | 1 frames (8..=8, 264..264 px) |
| `blood_belfry` | idle | `5381f297ccc0a30a` | 0 | 0 | 0 | 138–139 | none |
| `blood_belfry` | constructing | `9ae32e7d2e1b8b00` | 0 | 0 | 0 | 122–124 | none |
| `blood_spitter` | idle | `a748cc30cadf939d` | 0 | 0 | 0 | 201–207 | none |
| `blood_spitter` | walk | `a7b6a6b8839b8e3e` | 0 | 0 | 0 | 190–206 | none |
| `blood_spitter` | attack | `65ad49e358d1c12b` | 0 | 0 | 0 | 182–218 | 4 frames (21..=24, 203..373 px) |
| `blood_well` | idle | `37a665cc2ad88120` | 0 | 0 | 0 | 290–291 | none |
| `blood_well` | constructing | `d47bb98ad14ec63c` | 0 | 0 | 0 | 300–302 | none |
| `bone_juggernaut` | idle | `491dc38eb3a1e83e` | 0 | 0 | 0 | 217–218 | none |
| `bone_juggernaut` | walk | `57592213bf7a1369` | 0 | 4 | 0 | 190–203 | none |
| `bone_juggernaut` | attack | `eae9f571d84a5b01` | 0 | 0 | 0 | 133–217 | 4 frames (40..=43, 213..261 px) |
| `bone_turret` | idle | `d726b4686ea50891` | 1 | 0 | 0 | 143–143 | none |
| `bone_turret` | constructing | `aef8cba333d73d07` | 1 | 54 | 0 | 153–153 | none |
| `catacomb_shaft` | idle | `160961df202a9bd4` | 0 | 0 | 0 | 268–270 | none |
| `catacomb_shaft` | constructing | `b3b09e5ed693449e` | 0 | 0 | 0 | 257–259 | none |
| `cathedral_of_night` | idle | `4fac50824074a43d` | 1 | 4 | 0 | 191–192 | none |
| `cathedral_of_night` | constructing | `4d7513f3e492484c` | 1 | 9 | 0 | 176–177 | none |
| `crypt_citadel` | idle | `187b2746f41df701` | 0 | 0 | 0 | 314–316 | none |
| `crypt_citadel` | constructing | `6a687845e0060148` | 1 | 0 | 0 | 288–290 | none |
| `crypt_stalker` | idle | `0cce873c02c64010` | 1 | 0 | 0 | 119–123 | none |
| `crypt_stalker` | walk | `830e6fe910981458` | 0 | 6 | 0 | 108–119 | none |
| `crypt_stalker` | attack | `969790b5f2faf849` | 0 | 6 | 0 | 83–121 | none |
| `dread_nosferatu` | idle | `ba7e6053ef20e25b` | 0 | 0 | 0 | 219–283 | none |
| `dread_nosferatu` | walk | `c209e1204349e958` | 0 | 0 | 0 | 188–242 | none |
| `dread_nosferatu` | attack | `54e83dbc6a509a1b` | 0 | 0 | 0 | 230–295 | 2 frames (14..=15, 265..843 px) |
| `flesh_forge` | idle | `cd04e488c009ffb8` | 1 | 0 | 0 | 283–283 | none |
| `flesh_forge` | constructing | `8b2d6797351ee9db` | 0 | 0 | 0 | 295–296 | none |
| `gargoyle_perch` | idle | `a19e435983e52cff` | 1 | 0 | 0 | 139–139 | none |
| `gargoyle_perch` | constructing | `f6394c0bc7cee278` | 1 | 20 | 0 | 125–126 | none |
| `gargoyle_rookery` | idle | `26f5a33db02d9681` | 0 | 0 | 0 | 167–168 | none |
| `gargoyle_rookery` | constructing | `c1577b898d23135d` | 0 | 0 | 0 | 170–171 | none |
| `graveyard_pit` | idle | `314d98c82ab99da7` | 1 | 0 | 0 | 302–303 | none |
| `graveyard_pit` | constructing | `ca6e8c234d8bf45c` | 0 | 0 | 0 | 291–291 | none |
| `necro_acolyte` | idle | `a6bb222e4c9ff5e6` | 1 | 0 | 0 | 122–124 | none |
| `necro_acolyte` | walk | `965b9014ea5ee82b` | 0 | 48 | 0 | 119–131 | none |
| `necro_mortar` | idle | `689e71c2f773e194` | 0 | 0 | 0 | 207–210 | none |
| `necro_mortar` | walk | `574dd467bb02a5a6` | 0 | 0 | 0 | 201–211 | none |
| `necro_mortar` | attack | `ee0c26eb51c689df` | 1 | 0 | 0 | 192–223 | 4 frames (9..=12, 291..707 px) |
| `necromancy_sanctum` | idle | `c8c66ce6b9d9702b` | 0 | 0 | 0 | 303–304 | none |
| `necromancy_sanctum` | constructing | `abde7cccbf70a308` | 0 | 3 | 0 | 279–283 | none |
| `plague_vat` | idle | `4ee37a95df2263ee` | 0 | 5 | 0 | 348–348 | none |
| `plague_vat` | constructing | `d22c647b263491f0` | 1 | 11 | 0 | 336–343 | none |
| `shadow_tunnel` | idle | `541d84c307576def` | 0 | 0 | 0 | 259–260 | none |
| `shadow_tunnel` | constructing | `4ad0e5ec3d3febc3` | 0 | 0 | 0 | 227–229 | none |
| `soul_lantern` | idle | `24ae64e03d46b4bf` | 0 | 0 | 0 | 200–233 | 2 frames (6..=7, 241..287 px) |
| `soul_lantern` | walk | `c60710d61bb495bc` | 1 | 3 | 0 | 198–234 | 4 frames (54..=57, 317..394 px) |
| `spectral_lasher` | idle | `86f47894b5a39173` | 0 | 0 | 0 | 132–155 | 1 frames (10..=10, 216..216 px) |
| `spectral_lasher` | walk | `1f5cfe5b3525cdc4` | 0 | 153 | 0 | 172–204 | 2 frames (29..=30, 221..501 px) |
| `vampire_bat_fiend` | idle | `ef345d1350cc1326` | 0 | 0 | 0 | 151–174 | none |
| `vampire_bat_fiend` | walk | `2637bfcd2a79d9f0` | 0 | 34 | 0 | 133–169 | none |
| `vampire_bat_fiend` | attack | `814420d273c9292e` | 0 | 0 | 0 | 167–179 | 1 frames (13..=13, 202..202 px) |
| `vampire_keep` | idle | `23f623ea343c40af` | 0 | 0 | 0 | 257–257 | none |
| `vampire_keep` | constructing | `c50f8ad5f4cf240d` | 0 | 7 | 0 | 239–240 | none |
| `vampire_matriarch` | idle | `3415d004be0f00e2` | 0 | 0 | 0 | 170–174 | none |
| `vampire_matriarch` | walk | `9c77f7013ea062af` | 0 | 14 | 0 | 157–169 | none |
| `vampire_matriarch` | attack | `895390365ce056e8` | 0 | 4 | 0 | 167–183 | none |


### 17.2 Scale-lock overrides

The default lock refused these states' seam repair (fitted growth, largest departure from the fitted line, against
0.5 %). Each now has `scale_lock: false` in `loops.overrides` under the owner's `pulse_bot` decision as the
orchestrator extended it (§A7.16). The cross-fade was judged on the sheets' restart frames (the last three frames
and frame 0).

| Identity | State | Growth | Departure | Cross-fade | Why |
|---|---|---:|---:|---:|---|
| `crypt_stalker` | Idle | −2.55 % | 2.79 % | 2 | body single; an arm blends |
| `blighted_bloater` | Walk | 0.98 % | 5.10 % | 0 | ground Walk |
| `blood_spitter` | Walk | −1.64 % | 5.58 % | 0 | ground Walk |
| `vampire_bat_fiend` | Walk | −8.16 % | 16.29 % | 0 | a cross-fade of 2 doubled the whole body |
| `dread_nosferatu` | Idle | 10.36 % | 10.64 % | 2 | body single; the wings blend |
| `abomination_behemoth` | Walk | −2.34 % | 10.79 % | 0 | ground Walk |
| `vampire_matriarch` | Walk | 4.90 % | 8.21 % | 0 | ground Walk |
| `necro_acolyte` | Idle | −1.40 % | 1.27 % | 2 | body single |
| `spectral_lasher` | Idle | 3.86 % | 9.53 % | 2 | body single; the wings blend |
| `spectral_lasher` | Walk | −4.34 % | 12.33 % | 2 | body single; the wings blend |
| `blood_batling` | Idle | −1.02 % | 5.46 % | 2 | body single |
| `blood_batling` | Walk | −1.27 % | 1.65 % | 0 | ground Walk |

### 17.3 What does not ship

Each keeps its interim placeholder (Q0227 (b)).

| Identity | Cause | Figures |
|---|---|---|
| `ghoul_thrall` | No g3 Cast clip; it publishes Cast (`PublishedActionMissing`) | Walk also refused by the scale lock: growth −1.34 %, departure 8.23 % |
| `dread_gargoyle` | No g3 Attack clip | Idle refused by the scale lock: 5.80 %, 8.58 % |
| `grave_burrower` | No g3 Attack clip | Walk refused by the scale lock: −0.53 %, 1.04 % |
| `soul_ferry`, `crypt_grub`, `burial_shroud`, `blighted_bloater_shroud`, `necro_mortar_shroud`, `grave_burrower_shroud`, `dread_nosferatu_shroud`, `soul_ferry_shroud`, `grave_cairn`, `shadow_maw` | No g3 clip at all | — |

The ledger lines of the held identities' clips stay as genuine hand-ins.

### 17.4 Verification

- `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: 34 of 34 required identities verified; all 30 new
  atlases `Verified`. `placeholders check`: 80 placeholders, every one installed.
- **`tools/media_verify/run --rebake auto --diff-base 1429c811`** (a full re-bake, since `media_style.ron` changed)
  against a blobless clone of the public repository at both pins: **58 atlases with media, 58 passed, 0 failed**,
  every one re-baked byte for byte (`~/scratch/wp-h4c/media-verify.log`).
- **Tests** (lavapipe, one target at a time): `asset_baker` `matte_v2_tests`, `media_tests`, `placeholder_tests`,
  `handin_tests`, `plates_tests`, `provenance_tests`, and the client's `runtime_media_tests`, `battle_card_tests` and
  `smog_golden_tests`: green. `smog_golden_tests` passes 19 of 19 with `main`'s goldens; the Coven atlases move none
  of them. `cargo gate quick`: green. The client GPU targets are left to the package tier.

## 18. WP-H4d: the Sylvan Swarm's production hand-in (plan §A7.17)

Not scratch: the atlases of this section are committed under `assets/textures/` on `t3/wp-h4d-handin`. The clips and
plate sets stay in the media repository (A7.2, A7.3).

- **Inputs.** Media repository at `118c18950ca4da54edf50d5d0dbf0cbca133fa41` (every Swarm clip with its accepted set,
  one set per clip), checked out at `~/scratch/media-pipeline`. Release baker of `1429c811`.
- **Hand-in v2.** `import-handin --media … --clip <stem> --agent "owner (Flow pipeline of the media repository,
  flow/chain_g3.sh)"` for every non-`damaged` clip of the faction's 43 identities: **87 `external_downloaded`
  lines** for the 41 identities with clips, none refused.
- **Bake.** As §14, with `--media-source ~/scratch/media-pipeline=118c1895…` (script `~/scratch/wp-h4d/bake.sh`,
  logs `~/scratch/wp-h4d/bake-logs/`). Four units bake with the scale-lock overrides of 18.2, four with the framing
  overrides of 18.3.
- **Review.** The owner approved the sheets of the later WP-H4 packages in advance (2026-12-15, §A7.15). The sheets
  are in `~/scratch/wp-h4d/review/states/`, every frame of every state over `#141414` and `#ebebeb`, with
  `items.json`; `review/restart-idle-xf2.png` and `review/restart-letterbox.png` show the restarts judged in 18.2
  and the framing of 18.3.

### 18.1 What ships: 36 Swarm identities, 78 states, 173.7 MB of atlas PNG

19 units (`amber_ferry_dome`, `amber_pollen_dome`, `baneling_cocoon`, `brood_mite`, `grove_larva`, `grove_larva_egg`,
`hive_matron`, `lurker_egg`, `mortar_stag`, `mycelium_shaman`, `ravager_cocoon`, `razor_mantis`, `rhino_beetle`,
`sonic_bat`, `spore_matriarch`, `stag_behemoth`, `thorn_viper`, `tongue_chameleon`, `volatile_tick`) and the 17
structures with clips. 33 had been interim placeholders and ship their first real atlas; `brood_mite` and
`spore_matriarch` replace their format-1 Veo atlases, and `rhino_beetle` its legacy slate atlas, with its first
provenance record. Atlases 2.93 MB (`razor_mantis`) to 9.35 MB (`grove_larva_egg`), 4.82 MB mean (173 668 578
bytes). The hand-in commit also re-installs 14 placeholders (18.4): 222.0 MB of PNG in one commit, under the 300 MB
line (S-5).

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `amber_ferry_dome` | idle | `6c03ad3ccd6828b8` | 0 | 0 | 0 | 252–256 | none |
| `amber_ferry_dome` | walk | `7c5cee08a6cb60bf` | 0 | 43 | 0 | 259–268 | none |
| `amber_pollen_dome` | idle | `cfb04d15a43c5efd` | 0 | 0 | 0 | 210–216 | none |
| `amber_pollen_dome` | walk | `18f3a8d78271edef` | 0 | 11 | 0 | 218–241 | none |
| `ancient_tree_dome` | idle | `7ded3a9fb3485e25` | 0 | 0 | 0 | 337–341 | none |
| `ancient_tree_dome` | constructing | `0c6535fa3c11113f` | 1 | 0 | 0 | 327–329 | none |
| `apex_spire_dome` | idle | `6fc082eaa4f80f64` | 0 | 0 | 0 | 156–157 | none |
| `apex_spire_dome` | constructing | `d24f3d256c2f7431` | 1 | 5 | 0 | 161–163 | none |
| `baneling_cocoon` | idle | `d5bc5b2c9a63d41e` | 0 | 0 | 0 | 270–273 | none |
| `behemoth_den_dome` | idle | `2c74693d8f7b47a4` | 1 | 3 | 0 | 307–308 | none |
| `behemoth_den_dome` | constructing | `e69e7c0fd9f3fcd9` | 0 | 3 | 0 | 303–305 | none |
| `brood_mite` | idle | `6d07480cab67d8f3` | 0 | 0 | 0 | 148–150 | none |
| `brood_mite` | walk | `acede3b1b4b17286` | 0 | 0 | 0 | 145–149 | none |
| `brood_mite` | attack | `454ec1e07a4a1789` | 0 | 0 | 0 | 143–152 | none |
| `burrow_spire_dome` | idle | `396f185a49872672` | 0 | 13 | 0 | 273–274 | none |
| `burrow_spire_dome` | constructing | `5d5d0922384eee5a` | 1 | 0 | 0 | 271–272 | none |
| `canopy_grove_dome` | idle | `1d92eafa69589fed` | 0 | 0 | 0 | 223–226 | none |
| `canopy_grove_dome` | constructing | `e2eed4e77428fab5` | 0 | 0 | 0 | 218–219 | none |
| `carapace_mound_dome` | idle | `d628eca8a5e0c932` | 0 | 0 | 0 | 270–271 | none |
| `carapace_mound_dome` | constructing | `e19e48be37391954` | 0 | 0 | 0 | 263–265 | none |
| `caustic_nursery_dome` | idle | `7176ce0f465ad5aa` | 0 | 2 | 0 | 348–351 | none |
| `caustic_nursery_dome` | constructing | `31f7afc78dee235f` | 0 | 14 | 0 | 345–346 | none |
| `chitin_spire_dome` | idle | `e23ad44a061cca04` | 1 | 0 | 0 | 166–166 | none |
| `chitin_spire_dome` | constructing | `e0b23410832e991e` | 1 | 5 | 0 | 172–174 | none |
| `grove_larva` | idle | `c3fdbdc0d29d27a0` | 0 | 0 | 0 | 141–144 | none |
| `grove_larva` | walk | `345f5d9af572c6b6` | 0 | 0 | 0 | 138–147 | none |
| `grove_larva_egg` | idle | `4892832e31f7fca8` | 0 | 8 | 0 | 205–206 | none |
| `hive_matron` | idle | `4daca81441cad256` | 0 | 0 | 0 | 120–121 | none |
| `hive_matron` | walk | `b27777b2ad6ff611` | 0 | 0 | 0 | 119–126 | none |
| `hive_matron` | attack | `60999b0120de3eb5` | 0 | 0 | 0 | 107–131 | 1 frames (14..=14, 272..272 px) |
| `infestation_nursery_dome` | idle | `9c81fd7e83720460` | 0 | 0 | 0 | 293–295 | none |
| `infestation_nursery_dome` | constructing | `55404bf20a56556c` | 0 | 0 | 0 | 294–296 | none |
| `lurker_egg` | idle | `3e476c0bde86a27c` | 1 | 0 | 0 | 215–215 | none |
| `metamorphic_chamber_dome` | idle | `ed7bfa921bd120aa` | 0 | 0 | 0 | 340–342 | none |
| `metamorphic_chamber_dome` | constructing | `f1c0e45239f60eb0` | 1 | 0 | 0 | 343–345 | none |
| `mortar_stag` | idle | `6b741e2da9f144e9` | 0 | 0 | 0 | 160–164 | none |
| `mortar_stag` | walk | `4043971680219cdc` | 0 | 0 | 0 | 157–164 | none |
| `mortar_stag` | attack | `db6553fdad36906b` | 0 | 4 | 0 | 150–188 | 2 frames (51..=52, 270..402 px) |
| `mycelium_shaman` | idle | `6be8f0a7131740b5` | 0 | 0 | 0 | 209–210 | none |
| `mycelium_shaman` | walk | `5be4429cf751c6ca` | 0 | 4 | 0 | 209–216 | none |
| `primal_world_tree_dome` | idle | `6fbbf53f0d70dbd0` | 1 | 9 | 0 | 276–278 | none |
| `primal_world_tree_dome` | constructing | `b012c569845cb54d` | 1 | 0 | 0 | 283–284 | none |
| `ravager_cocoon` | idle | `4de507e88d4a5397` | 0 | 0 | 0 | 250–251 | none |
| `razor_mantis` | idle | `bf6b889ce89601c7` | 0 | 0 | 0 | 79–81 | none |
| `razor_mantis` | walk | `b5fdd37e696ecf83` | 0 | 8 | 0 | 77–81 | none |
| `razor_mantis` | attack | `89fb28ebb371f07f` | 0 | 23 | 0 | 66–83 | 2 frames (69..=70, 273..395 px) |
| `rhino_beetle` | idle | `be5fa2956af4ba41` | 1 | 3 | 0 | 288–291 | none |
| `rhino_beetle` | walk | `fe62f8cf7b63c46b` | 1 | 0 | 0 | 275–289 | none |
| `rhino_beetle` | attack | `9662db86a03d47b0` | 0 | 42 | 0 | 284–309 | 4 frames (53..=56, 313..962 px) |
| `sonic_bat` | idle | `c2a91584927c6383` | 0 | 3 | 0 | 202–206 | none |
| `sonic_bat` | walk | `3e81c51ad314f3f6` | 0 | 149 | 0 | 163–177 | none |
| `sonic_bat` | attack | `1fa278b8efd4a439` | 0 | 8 | 0 | 149–206 | 14 frames (51..=64, 245..566 px) |
| `spawning_hollow_dome` | idle | `729baa464d04dd80` | 0 | 0 | 0 | 256–256 | none |
| `spawning_hollow_dome` | constructing | `37ae897dbee7a6ea` | 0 | 0 | 0 | 249–252 | none |
| `spine_den_dome` | idle | `6dbfb014a331e191` | 1 | 10 | 0 | 259–261 | none |
| `spine_den_dome` | constructing | `452abb8df00a7f36` | 1 | 0 | 0 | 252–254 | none |
| `spore_matriarch` | idle | `10c52a4aaed93cfc` | 0 | 0 | 0 | 192–215 | none |
| `spore_matriarch` | walk | `0bd2537663e803cb` | 0 | 47 | 0 | 173–202 | 1 frames (94..=94, 276..276 px) |
| `spore_matriarch` | attack | `1f65bfc3ffa71bb7` | 0 | 4 | 0 | 190–225 | 2 frames (13..=14, 204..230 px) |
| `spore_spire_dome` | idle | `f2661ba72926d087` | 1 | 4 | 0 | 227–229 | none |
| `spore_spire_dome` | constructing | `0ff2f2ee5626d864` | 1 | 3 | 0 | 231–235 | none |
| `spore_vent_dome` | idle | `f14230cf46cdccc0` | 0 | 0 | 0 | 262–263 | none |
| `spore_vent_dome` | constructing | `ba051032a1f4c389` | 0 | 0 | 0 | 270–275 | none |
| `stag_behemoth` | idle | `bdbb43b7136acbbf` | 0 | 6 | 0 | 267–272 | none |
| `stag_behemoth` | walk | `cac2551556280736` | 0 | 0 | 0 | 260–283 | none |
| `stag_behemoth` | attack | `d2cc8b269170dd9e` | 0 | 240 | 0 | 223–279 | 2 frames (20..=21, 325..336 px) |
| `subterranean_network_dome` | idle | `efaee82d329612a9` | 0 | 0 | 0 | 300–301 | none |
| `subterranean_network_dome` | constructing | `96b5c9ae4ef77b6a` | 1 | 0 | 0 | 293–294 | none |
| `thorn_lasher_dome` | idle | `4705dab2e7b18f70` | 1 | 0 | 0 | 244–245 | none |
| `thorn_lasher_dome` | constructing | `44db457b3076b287` | 0 | 0 | 0 | 265–266 | none |
| `thorn_viper` | idle | `1ba823c9ec26baa0` | 0 | 0 | 0 | 176–178 | none |
| `thorn_viper` | walk | `7ee71a453d65b23d` | 0 | 4 | 0 | 182–198 | none |
| `thorn_viper` | attack | `62f9fb1491f41060` | 1 | 13 | 0 | 171–186 | none |
| `tongue_chameleon` | idle | `9f3b3ceefa6e7f1e` | 0 | 0 | 0 | 149–196 | none |
| `tongue_chameleon` | walk | `a3960a0bbeb72dfd` | 0 | 33 | 0 | 140–196 | 4 frames (30..=33, 250..550 px) |
| `volatile_tick` | idle | `ec7b5e4307ae4fc0` | 1 | 0 | 0 | 168–174 | none |
| `volatile_tick` | walk | `362bc3d176c478d4` | 0 | 0 | 0 | 168–173 | none |
| `volatile_tick` | attack | `0df7dd6f6c2773df` | 1 | 17 | 0 | 155–180 | none |

### 18.2 Scale-lock overrides

The Swarm's existing `loops.overrides` (Swarm media plan §5.3) already take the scale lock off every ground Walk and
every air Idle and Walk. The default lock refused four more states' seam repair (fitted growth, largest departure from
the fitted line, against 0.5 %). Each now has `scale_lock: false` under the owner's `pulse_bot` decision as the
orchestrator extended it (§A7.17). The cross-fade was judged on the restart frames (the last three frames and
frame 0).

| Identity | State | Growth | Departure | Cross-fade | Why |
|---|---|---:|---:|---:|---|
| `rhino_beetle` | Walk | −0.68 % | 1.40 % | 0 | ground Walk |
| `mortar_stag` | Idle | −0.54 % | 0.92 % | 2 | body single |
| `thorn_viper` | Idle | −0.79 % | 1.43 % | 2 | body single |
| `grove_larva` | Idle | −0.67 % | 1.86 % | 2 | body single |

### 18.3 Framing overrides

`rhino_beetle`, `baneling_cocoon`, `ravager_cocoon` and `amber_ferry_dome` render as `UnitSphere`, whose default
framing is `CenterCrop`. Their g3 clips show a wide creature at 3/4, and the crop cut it: the subject (alpha above 20)
touched the frame's left edge in every kept frame (30 of 30, 32 of 32, 32 of 32, 32 of 32), and the right edge in 30
of 30 (`rhino_beetle`), 32 of 32 (`baneling_cocoon`) and 31 of 32 (`amber_ferry_dome`); the sheets showed the
beetle's rear and horn, the cocoons' legs and the ferry's wings cut off. They get `Letterbox(feather_permille: 30)` in
`framing.overrides`, as every Swarm creature before them (Swarm media plan D-5). Re-baked, `ravager_cocoon`,
`baneling_cocoon` and `amber_ferry_dome` touch no edge, and `rhino_beetle` touches the right edge in 4 of its 30
frames (its Attack's acid spray, as the letterboxed `razor_mantis` and `brood_mite`). The other centre-cropped units
(`grove_larva`, `grove_larva_egg`, `lurker_egg`) touch no edge and keep the default.

### 18.4 Placeholder retirement and re-installation

The hand-in commit deletes the 33 shipped placeholders' entries from `interim_placeholders.ron` (Q0223 (b)); the bake
wrote their real files over the placeholder copies. `brood_mite` and `spore_matriarch` are donors, so
`placeholders install` (Amendment 9) re-copied the 14 placeholders that show them: `sky_leviathan`,
`brood_lord_cocoon`, `dread_gargoyle`, `dread_nosferatu`, `dread_nosferatu_shroud` (from `spore_matriarch`) and
`crypt_stalker`, `blighted_bloater`, `blood_batling`, `crypt_grub`, `burial_shroud`, `blighted_bloater_shroud`,
`prism_weaver`, `astral_vagrant`, `shadow_visitor` (from `brood_mite`), 48.3 MB of PNG. `placeholders check`: 77
placeholders, every one installed.

### 18.5 What does not ship

| Identity | Cause | Figures |
|---|---|---|
| `nectar_worker` | No g3 Cast clip; it publishes Cast (`PublishedActionMissing`) | its other states bake |
| `sky_leviathan` | No g3 Attack clip | its other states bake |
| `burrow_scorpion` | No g3 Attack clip | Idle also refused by the scale lock: growth −0.69 %, departure 0.83 % |
| `amber_ferry_cocoon` | No g3 Walk clip | its Idle bakes |
| `brood_lord_cocoon` | No g3 Walk clip | its Idle bakes |
| `moss_seedpod_dome`, `tunnel_maw_dome` | No g3 clip at all | — |

`burrow_scorpion` keeps its format-1 Veo atlas; the others keep their interim placeholders. Each bake that wrote files
for a held identity was undone (`git checkout`). The ledger lines of the held identities' clips stay as genuine
hand-ins. `amber_ferry_cocoon` and `brood_lord_cocoon` are wide cocoons like `baneling_cocoon` and `ravager_cocoon`;
when they ship they will likely need the same framing override.

### 18.6 Verification

- `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: 34 of 34 required identities verified; all 36 new
  atlases `Verified`. `placeholders check`: 77 placeholders, every one installed.
- **`tools/media_verify/run --rebake auto --diff-base 1429c811`** (a full re-bake, since `media_style.ron` changed)
  against a blobless clone of the public repository at its three pins: **64 atlases with media, 64 passed, 0
  failed**, every one re-baked byte for byte (`~/scratch/wp-h4d/media-verify.log`).
- **Tests** (lavapipe, one target at a time): `asset_baker` `matte_v2_tests`, `media_tests`, `placeholder_tests`,
  `handin_tests`, `plates_tests`, `provenance_tests`, and the client's `runtime_media_tests`, `battle_card_tests` and
  `smog_golden_tests`: green. `smog_golden_tests`' four system goldens are re-recorded in their own commit; with
  `assets` put back to `1429c811`, all 19 tests pass on the old values. `attack_snapshot_gpu_tests`, which stages
  `rhino_beetle` as its missile soldier, passes 3 of 3 on its new matted atlas. `cargo gate quick`: green. The other
  client GPU targets are left to the package tier.

### 18.7 Merge of `e657c39f`

- **Ledger.** Append-only: main's 153 new lines (WP-H4b, WP-H4c) first, this package's 87 after them (lines 1940 to
  2026). The 36 identities were baked again on the merged tree with the same clips, plate sets and command: 72 of 72
  atlases and manifests byte for byte the same; the 78 state records changed only in `ledger_line`, each by +153.
- **Textures.** This package's files for its 36 identities; main's for every other identity, so `crypt_stalker`,
  `blighted_bloater`, `blood_batling` and `dread_nosferatu` keep WP-H4c's atlases. The placeholder list is main's
  minus the 33 Swarm entries. `placeholders install` re-copied seven placeholders (`sky_leviathan`,
  `brood_lord_cocoon`, `dread_gargoyle`, `dread_nosferatu_shroud` from `spore_matriarch`; `crypt_grub`,
  `burial_shroud`, `blighted_bloater_shroud` from `brood_mite`); `placeholders check` passes with 22 placeholders,
  `audit-media --strict` with 34 of 34, all 36 Swarm atlases `Verified`.
- **Smog goldens.** With main's values the four system goldens fail on the merged tree; with `assets` put back to
  `e657c39f` all 19 tests pass on main's values. Re-recorded: startup `0xccc7_e96e_a35b_fffb`, Visual Lab
  `0xd29d_428d_888c_9652`, swarm `0x4300_2d6c_dbb7_b5fd`, live battle `0x2989_3e82_552d_10a7`; 19 of 19 pass.

## 19. WP-H4e: the final production hand-in (plan §A7.18)

Not scratch: the atlases of this section are committed under `assets/textures/` on `t3/wp-h4e-handin`. The clips and
plate sets stay in the media repository (A7.2, A7.3).

- **Inputs.** Media repository at `e88bdb60f90431d5db06463fd6a2888b78fb3588`, checked out at
  `~/scratch/media-pipeline`. It is the newest pushed commit and holds every clip and plate set this package uses
  (`napalm_brawler`'s Attack plate set landed in it). Release baker of `ac0b6e21`.
- **Hand-in v2.** `import-handin --media … --clip <stem> --agent "owner (Flow pipeline of the media repository,
  flow/chain_g3.sh)"` for every non-`damaged` clip of the 22 identities: **34 new `external_downloaded` lines**. The
  other 16 clips (the states WP-H4c and WP-H4d baked for these identities before holding them) were already recorded;
  `import-handin` refused them as such.
- **Bake.** As §14, with `--media-source ~/scratch/media-pipeline=e88bdb60…` (script `~/scratch/wp-h4e/bake.sh`,
  logs `~/scratch/wp-h4e/bake-logs/`). A first pass at `0f4bfe21` found the overrides of 19.2 and 19.3; when
  `napalm_brawler`'s Attack plate set landed, all 22 identities were baked again at `e88bdb60` with the same clips and
  plate sets, so every record names one pin.
- **Review.** The owner approved the sheets of the WP-H4 packages in advance (2026-12-15, §A7.15). The sheets are in
  `~/scratch/wp-h4e/review/states/`, every frame of every state over `#141414` and `#ebebeb`;
  `review/restart-overrides.png` and `review/restart-napalm.png` show the restarts judged in 19.2.

### 19.1 What ships: 22 identities, 50 states, 127.7 MB of atlas PNG

The Nocturne Coven's last 13 (`ghoul_thrall`, `dread_gargoyle`, `grave_burrower`, `soul_ferry`, `crypt_grub`,
`burial_shroud`, `blighted_bloater_shroud`, `necro_mortar_shroud`, `grave_burrower_shroud`, `dread_nosferatu_shroud`,
`soul_ferry_shroud`, `grave_cairn`, `shadow_maw`), the Sylvan Swarm's last 7 (`nectar_worker`, `sky_leviathan`,
`burrow_scorpion`, `amber_ferry_cocoon`, `brood_lord_cocoon`, `moss_seedpod_dome`, `tunnel_maw_dome`) and the
Directorate's `star_dreadnought` and `napalm_brawler`. 21 had been interim placeholders and ship their first real
atlas; `burrow_scorpion` replaces its format-1 Veo atlas. Atlases 3.21 MB (`moss_seedpod_dome`) to 11.38 MB
(`grave_burrower_shroud`), 5.80 MB mean (127 702 166 bytes), in one commit under the 300 MB line (S-5).

| Identity | State | Plate set | P-3 | P-5 | P-6 | P-7 | P-9 |
|---|---|---|---:|---:|---:|---|---|
| `amber_ferry_cocoon` | idle | `ed44bae4d99b6255` | 0 | 0 | 0 | 277–295 | none |
| `amber_ferry_cocoon` | walk | `da378f9ea75a30b3` | 0 | 0 | 0 | 278–295 | none |
| `blighted_bloater_shroud` | idle | `c1b30d5060d2ca35` | 0 | 0 | 0 | 208–216 | none |
| `brood_lord_cocoon` | idle | `5ac2bea04cf37f40` | 0 | 0 | 0 | 237–240 | none |
| `brood_lord_cocoon` | walk | `d8afb4a8034fc27d` | 0 | 3 | 0 | 220–224 | none |
| `burial_shroud` | idle | `edb6390d8e17e606` | 0 | 0 | 0 | 124–124 | none |
| `burrow_scorpion` | idle | `a55e8b0ed6425a6b` | 0 | 0 | 0 | 180–183 | none |
| `burrow_scorpion` | walk | `0630fe29d8a44cd0` | 0 | 0 | 0 | 176–183 | none |
| `burrow_scorpion` | attack | `f2dd11b0acc393d2` | 0 | 0 | 0 | 174–229 | 2 frames (22..=23, 212..440 px) |
| `crypt_grub` | idle | `dfdfc7df8c08bbe0` | 0 | 0 | 0 | 136–139 | none |
| `crypt_grub` | walk | `a31e02bd30361b7e` | 0 | 0 | 0 | 134–147 | none |
| `dread_gargoyle` | idle | `4e983e7d02bd1911` | 0 | 0 | 0 | 199–225 | none |
| `dread_gargoyle` | walk | `643ebbdad9496453` | 0 | 0 | 0 | 192–254 | none |
| `dread_gargoyle` | attack | `d110976d91da9e87` | 0 | 0 | 0 | 176–221 | none |
| `dread_nosferatu_shroud` | idle | `00f066536b242e13` | 0 | 0 | 0 | 204–221 | none |
| `dread_nosferatu_shroud` | walk | `330f8fd0e37903db` | 0 | 0 | 0 | 202–218 | none |
| `ghoul_thrall` | idle | `afc12152c790eff3` | 0 | 0 | 0 | 106–108 | none |
| `ghoul_thrall` | walk | `1a0a6b3ed11ee9f3` | 0 | 0 | 0 | 90–100 | 2 frames (22..=23, 280..333 px) |
| `ghoul_thrall` | attack | `bc24453e7633f930` | 1 | 8 | 0 | 88–110 | none |
| `ghoul_thrall` | cast | `1ace7b0d02fa65b1` | 0 | 0 | 0 | 82–109 | 2 frames (63..=64, 338..586 px) |
| `grave_burrower` | idle | `6eafb1b3c5a2eca4` | 0 | 0 | 0 | 231–236 | none |
| `grave_burrower` | walk | `2cd01a14b20d4753` | 0 | 0 | 0 | 260–267 | 1 frames (46..=46, 236..236 px) |
| `grave_burrower` | attack | `f6d2a8ef22ce847f` | 0 | 0 | 0 | 230–267 | 3 frames (15..=17, 224..494 px) |
| `grave_burrower_shroud` | idle | `f3608002c063e29f` | 1 | 0 | 0 | 223–224 | none |
| `grave_cairn` | idle | `2a4e40f36102f119` | 0 | 0 | 0 | 186–187 | none |
| `grave_cairn` | constructing | `503fb9110a2a5c33` | 1 | 13 | 0 | 181–191 | none |
| `moss_seedpod_dome` | idle | `aee7518348ec3907` | 1 | 5 | 0 | 148–149 | none |
| `moss_seedpod_dome` | constructing | `0b2ffe1ab2aca7dc` | 0 | 0 | 0 | 150–153 | none |
| `napalm_brawler` | idle | `92491e0039d4d818` | 0 | 0 | 0 | 198–201 | none |
| `napalm_brawler` | walk | `8a03670db60039c7` | 0 | 9 | 0 | 184–201 | none |
| `napalm_brawler` | attack | `f0203b33ec0b0138` | 0 | 0 | 0 | 198–201 | none |
| `necro_mortar_shroud` | idle | `816e520b83735ad1` | 1 | 0 | 0 | 219–221 | none |
| `nectar_worker` | idle | `afac0af001a28dd5` | 0 | 0 | 0 | 167–173 | none |
| `nectar_worker` | walk | `bbeb484bac71d812` | 0 | 5 | 0 | 163–171 | none |
| `nectar_worker` | attack | `09c144150073f91a` | 0 | 0 | 0 | 151–176 | 3 frames (51..=53, 438..615 px) |
| `nectar_worker` | cast | `bf37c1f0de596025` | 0 | 0 | 0 | 171–174 | none |
| `shadow_maw` | idle | `402cba536ead03e5` | 1 | 0 | 0 | 235–236 | none |
| `shadow_maw` | constructing | `bcc5f11da0c09f62` | 0 | 4 | 0 | 176–182 | none |
| `sky_leviathan` | idle | `8a00441f517264e0` | 0 | 0 | 0 | 208–258 | none |
| `sky_leviathan` | walk | `2571a40ef6dfce87` | 0 | 11 | 0 | 191–260 | none |
| `sky_leviathan` | attack | `32366fc4ed059674` | 0 | 0 | 0 | 205–281 | none |
| `soul_ferry` | idle | `71c171147c848f06` | 0 | 0 | 0 | 168–181 | none |
| `soul_ferry` | walk | `93db37a6213d5400` | 0 | 0 | 0 | 175–183 | none |
| `soul_ferry_shroud` | idle | `97d65dfcd6385216` | 0 | 0 | 0 | 181–191 | none |
| `soul_ferry_shroud` | walk | `9bf24990247fd986` | 0 | 0 | 0 | 177–199 | none |
| `star_dreadnought` | idle | `4de75cfadcb0b1b5` | 0 | 2 | 0 | 352–352 | none |
| `star_dreadnought` | walk | `896a59eab1e7553d` | 0 | 0 | 0 | 352–353 | none |
| `star_dreadnought` | attack | `78839f154a0e4fd5` | 1 | 4 | 0 | 351–359 | none |
| `tunnel_maw_dome` | idle | `9da97ebf40eb3532` | 0 | 74 | 0 | 209–218 | none |
| `tunnel_maw_dome` | constructing | `7875559d2ca8431c` | 1 | 0 | 0 | 202–203 | none |


### 19.2 Seam overrides

The default scale lock refused eight states' seam repair (fitted growth, largest departure from the fitted line,
against 0.5 %). Each now has `scale_lock: false` under the owner's `pulse_bot` decision as the orchestrator extended it
(§A7.15). The cross-fade was judged on the restart frames (the last three frames and frame 0).

| Identity | State | Growth | Departure | Cross-fade | Why |
|---|---|---:|---:|---:|---|
| `dread_gargoyle` | Idle | 4.72 % | 9.25 % | 2 | body single, only the wings blend |
| `crypt_grub` | Walk | −1.50 % | 2.88 % | 0 | ground Walk |
| `blighted_bloater_shroud` | Idle | −0.64 % | 2.06 % | 2 | body single |
| `grave_burrower_shroud` | Idle | 0.59 % | 1.36 % | 2 | body single |
| `dread_nosferatu_shroud` | Walk | −3.22 % | 10.82 % | 2 | air cocoon, body single |
| `soul_ferry_shroud` | Idle | −0.84 % | 5.72 % | 2 | air cocoon, body single |
| `soul_ferry_shroud` | Walk | −6.02 % | 13.33 % | 2 | air cocoon, only the wings blend |
| `burrow_scorpion` | Idle | −0.57 % | 0.75 % | 2 | body single |

`napalm_brawler`'s Walk passes the scale lock, but with the default cross-fade of 2 its restart showed a double image of
the whole walker; it takes `crossfade_frames: 0` with the lock kept, as the Directorate's other walkers and
`pulse_bot`. Re-baked, its restart shows one body.

### 19.3 Framing overrides

`dread_gargoyle`, `grave_burrower`, `soul_ferry`, `dread_nosferatu_shroud`, `soul_ferry_shroud`, `amber_ferry_cocoon`,
`brood_lord_cocoon` and `star_dreadnought` render as `UnitSphere`, whose default framing is `CenterCrop`. Their g3 clips
show a wide body or wide wings, and the crop cut them: the subject (alpha above 20) touched the frame's left and right
edges in nearly every kept frame (left, right: 27 and 29 of 30, 30 and 30 of 30, 29 and 28 of 32, 13 and 13 of 32, 32
and 31 of 32, 32 and 32 of 32, 32 and 32 of 32, 30 and 30 of 30); the gargoyle's sheet showed its wings and attack
flash cut off. They get `Letterbox(feather_permille: 30)` in `framing.overrides`, as WP-H4d's four. Re-baked, five
touch no edge, and `dread_gargoyle`, `grave_burrower` and `star_dreadnought` touch the right edge in 3, 4 and 5 frames,
their Attacks' effects toward the lower right, as the letterboxed `nectar_worker`, `sky_leviathan` and
`burrow_scorpion` (2, 3 and 3). The other centre-cropped identities touch no edge, or only with an attack effect
(`ghoul_thrall`, `napalm_brawler`), and keep the default.

### 19.4 Placeholder retirement

The hand-in commit deletes the 21 shipped placeholders' entries from `interim_placeholders.ron`; the bake wrote their
real files over the placeholder copies. The Sylvan Swarm's grant (Q0223 (b)), the Nocturne Coven's (Q0227 (b)) and the
Directorate's (Q0224 (b)) are empty and removed, as WP-H4b removed the Enclave's emptied entries. No re-baked identity
is the donor of a remaining placeholder (`burrow_scorpion`'s three recipients all ship), so `placeholders install`
changes no file. `placeholders check`: 1 placeholder (`twin_soul_avatar`, Q0227 (b)), installed.

### 19.5 What does not ship

`twin_soul_avatar` (the Archon analogue) publishes Attack, and no close-range Attack clip passed in 5 generations
(media repository `0f4bfe21`). An identity ships whole, so it stays the Enclave's interim placeholder
(`colossus_mech`); its Idle and Walk clips and plate sets (`fbf0bbbe`) are not imported until the Attack clip exists.
The burrowed mode atlas of `burrow_scorpion` and the sieged one of `railgun_crawler` have no g3 clips and keep their
Veo mode atlases.

### 19.6 Verification

- `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: 34 of 34 required identities verified; 149
  `Verified` (all 22 new atlases among them, every one a g3 plated atlas) and 1 `InterimPlaceholder`.
  `placeholders check`: 1 placeholder, installed.
- **`tools/media_verify/run --rebake auto --diff-base ac0b6e21`** (a full re-bake, since `media_style.ron` changed)
  against a blobless clone of the public repository at its pins: **149 atlases with media, 149 passed, 0 failed**,
  every one re-baked byte for byte (`~/scratch/wp-h4e/media-verify.log`).
- **Tests** (lavapipe; every client target alone in its own memory-capped unit with `--test-threads=1`):
  `asset_baker` `matte_v2_tests`, `media_tests`, `handin_tests`, `plates_tests`, `provenance_tests` green;
  `placeholder_tests` 8 of 8 after its test-only fix (A7.18); the client's `runtime_media_tests` 18, `battle_card_tests`
  39, `smog_golden_tests` 19 (goldens unchanged), `swarm_card_live_tests` 2, `stance_gpu_tests` 2, `lab_scene_tests` 10,
  `cliff_contact_gpu_tests` 1 and `attack_snapshot_gpu_tests` 3, all passed. `cargo gate quick`: green.
