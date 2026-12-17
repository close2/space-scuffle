# Evidence: flipbook media memory (plan `2026-12-16-flipbook-media-memory`)

Build records of plan [`2026-12-16-flipbook-media-memory`](../plans/2026-12-16-flipbook-media-memory.md), branch
`media-memory-wp0` (from `origin/main` `87797f01` with the plan branch `plan-media-memory` `0abb622c` merged). Scratch
outputs are in `~/scratch/media-memory-wp0/`.

## 1. WP0: on-screen bubble sizes

**Method.** The production capture (`battle_capture`, release build, the real client with the real flipbooks) now records,
for every checkpoint, the on-screen diameter of each visible bubble in physical pixels
(`bubble_diameter_px`: count, min, median, max, in the capture manifest). A bubble's diameter is twice the screen
distance between its projected centre and the projected point one radius to the camera's right
(`projected_diameter_px` in `runtime_capture/driver/verify.rs`). Bubbles are counted inside the script's gameplay region
(the right 58 % of the window, above the bottom panel; the left 40 % is the interface). Window 1920×1080, scale factor 1,
`radv` on the RX 580 under `with-gpu-lock` and `xvfb-run` (`MESA_VK_WSI_DEBUG=sw`, the harness's fallback display; the
render target is read back, so the display does not change the pixels). Scripts: `default_battle.ron` with every
distance set to 22 (the default `RtsCamera` distance, `client::RtsCamera::default`) or 48 (`MAX_CAMERA_DISTANCE`, the
farthest zoom), resolution 1920×1080.

| Capture | Scenario | Camera distance | Bubbles | Smallest | Median | Largest |
|---|---|---|---|---|---|---|
| `skirm48` overview, tick 0 | `skirmish.ron` | 48 | 7 | 18.8 px | 18.8 px | 128.1 px |
| `out22` overview, tick 0 | `skirmish.ron` | 22 | 7 | 37.4 px | 37.4 px | 262.1 px |
| `def22` overview | `default_battle.ron` | 22 | 13 | 37.4 px | 37.4 px | 262.1 px |
| `def22` ramp entry | `default_battle.ron` | 22 | 10 | 40.9 px | 41.7 px | 58.8 px |
| `def22` combat | `default_battle.ron` | 22 | 12 | 37.8 px | 41.3 px | 57.8 px |
| `def48` overview | `default_battle.ron` | 48 | 13 | 18.8 px | 18.8 px | 128.1 px |
| `def48` ramp entry | `default_battle.ron` | 48 | 10 | 19.6 px | 19.8 px | 27.1 px |
| `def48` combat | `default_battle.ron` | 48 | 20 | 18.8 px | 21.6 px | 30.7 px |

The two skirmish rows stop at the first checkpoint: `skirmish.ron` has no ramp for the script's second goal, so the
runs end there with an incomplete manifest, which holds the verified overview. The Visual Lab checkpoint (camera 9.5, 176 to
260 px) is a preview, not a battle, and is left out. The 262 px and 128 px bubbles are the largest structure dome; every
mobile unit is the 37 to 58 px (default zoom) or 19 to 31 px (farthest zoom) of the combat rows.

**Reading.** At the default zoom a unit's 512-px frame is drawn at 37 to 58 px, a minification of 9× to 14×; at the farthest
zoom, at 19 to 31 px, 17× to 27×. Only structures come near 256 px (at the default zoom, 262 px: a minification of 2×).
`texture_array` uploads one mip level and the bubble material uses the default linear sampler, so (Bevy's default image sampler: linear, one level) a draw at these sizes
reads 4 texels of 512 per pixel with no filtering of the rest. **The plan's condition (bubbles drawn below 256 px) holds:
B-392 is registered.**

**Does it alias?** A still frame hides it: the combat crop at the default zoom (`~/scratch/media-memory-wp0/crop22.png`,
`wide22.png`, `wide48.png`) is crisp and readable. Aliasing shows in motion, so it is measured on a real atlas frame
(`abomination_behemoth.png` and `colossus_mech.png`, frame 0, composited over mid grey, sRGB space) minified to the
measured sizes: a bilinear single-level sample (what the shader does) against the area-averaged reference a mip chain
approximates, at five sub-pixel phases (script `~/scratch/media-memory-wp0/alias.py`). RMS difference on a 0 to 255 scale:

| Atlas | Bubble | Minification | RMS error against the mip-equivalent | Change when the picture moves by a fraction of a pixel: bilinear, no mips | Same change, area-averaged |
|---|---|---|---|---|---|
| `abomination_behemoth` | 58 px | 8.8× | 15.6 | 29.7 | 14.6 |
| `abomination_behemoth` | 37 px | 13.8× | 18.6 | 33.8 | 15.6 |
| `abomination_behemoth` | 19 px | 26.9× | 23.6 | 42.0 | 15.8 |
| `colossus_mech` | 58 px | 8.8× | 8.9 | 16.3 | 7.8 |
| `colossus_mech` | 37 px | 13.8× | 10.8 | 19.3 | 8.5 |
| `colossus_mech` | 19 px | 26.9× | 13.5 | 22.9 | 8.1 |

Without mips the picture of a moving or zooming bubble changes about twice as much between sub-pixel positions as the
filtered one (shimmer), and the error against the filtered picture grows with the zoom-out. This is a proxy computed
offline, not a render of the shader; it supports the registration and the plan's mip chain (D-2, `BC7 + mips`), and
WP2's `media_alpha_gpu_tests` and WP6's capture comparison read the real result.

**Registered:** B-392 in `DESIGN.md` §4. Tracked by plan WP1 (mip chain in the KTX2 files) and WP2 (the client reads them).

## 2. WP0: device and driver facts

| Fact | Finding |
|---|---|
| Local drivers | `radv` (RX 580) and `lavapipe` both report `textureCompressionBC = true`, Mesa `25.0.7-2+deb13u1` (`vulkaninfo`, 2026-12-16), as plan §3.2 says |
| CI's Mesa | The latest `main` CI run with a finished test job (`49840085861`, 2026-12-16, job "Format, Clippy & Workspace Tests", shard 1/3): runner image `ubuntu-26.04`, `apt` installs **`mesa-vulkan-drivers` 26.2.4-1ubuntu1~26.04.1** with LLVM 23.1.5 |
| First Mesa release with BC on lavapipe | **Not established.** No Mesa source or release notes are on this host and no network source was read. What is established: lavapipe 25.0.7 (local) exposes BC, and CI's 26.2.4 is newer than that. The CI log does not run `vulkaninfo`, so BC on 26.2.4 is inferred, not observed. WP2 should therefore test the feature at run time (fail loudly when wgpu's `TEXTURE_COMPRESSION_BC` is missing) and the CI job could print `vulkaninfo`'s `textureCompressionBC`, so a CI run shows it; neither is done here |
| Relevant compatibility code | `client::render_compatibility::lavapipe_anisotropy_override` already branches on the lavapipe release (22.3 and 25.0 lower terrain anisotropy; 25.1 and later do not), so Mesa 25.0 and 26.2 differ in their sampler code, which a BC and mip sampler test has to cover on both releases |

## 3. Changes in this branch

| Change | Where |
|---|---|
| The capture manifest records each checkpoint's on-screen bubble diameters | `crates/client_diagnostics/src/runtime_capture/` (`artifacts.rs` `DiameterStats`, `driver/verify.rs` `projected_diameter_px`); unit test `diameter_stats_summarize_odd_even_empty_and_nonfinite_inputs` |
| B-392 registered | `DESIGN.md` §4 |
