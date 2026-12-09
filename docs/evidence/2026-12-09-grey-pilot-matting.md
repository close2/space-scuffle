# Grey-backdrop pilot: WP0 measurements and the Step 1 pilot in the client (WP-1)

- **Date:** 2026-12-09
- **Plan:** [`2026-12-09-grey-backdrop-ml-matting`](../plans/2026-12-09-grey-backdrop-ml-matting.md), WP0 and WP-1
  (Step 1). Amendments 1 and 2 of the plan record the inputs, the deviations and the limits.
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
5. **Host setup.** This notebook has no `with-gpu-lock` and no writable `/run/lock`, so the GPU harness runs
   `lavapipe` here. Should `/run/lock/gpu.lock` (with the queue directory) be created on this host?
