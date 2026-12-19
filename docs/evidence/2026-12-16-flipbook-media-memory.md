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

## 4. WP1: BC7 against the PNG masters (D-7), stopped at S-1

Branch `media-memory-wp1` (from `main` `2c25b431`, with `damaged-media-wp1` `7f71beaf` and `media-memory-wp0`
`50d45651` merged), 2026-12-17. Raw output: `~/scratch/media-memory-wp1/run2/` (`encode.log`, `check.log`,
`report.md`, `sheet/sheet.png` and `sheet/sheet.md`); the encoder comparison in `~/scratch/media-memory-wp1/enc-cmp/`.

**Method.** `asset_baker encode-gpu --all --dir <copy of assets/textures> --jobs 8`, then `encode-gpu --all --check
--report report.md --sheet sheet` over a scratch copy of the shipped `assets/textures/`, so nothing under `assets/`
was written. Every shipped atlas (153: 150 default, 2 mode atlases, `concept_video`), every frame, mip 0, decoded
with `bcdec_rs` and compared with the PNG master's frame. The bars are D-7's, as registered: colour PSNR of
premultiplied sRGB bytes ≥ 40 dB and alpha PSNR ≥ 44 dB over texels with master alpha > 0, max alpha error ≤ 24 over
the whole frame. **Interpretation, fixed before the run:** each bar is judged per atlas over all its frames pooled
(the sums of squared errors of every frame); the worst single frame's colour PSNR is reported beside it. Run once;
nothing was tuned afterwards.

**Encoder** (D-2 lets WP1 pick): `texture-compressor` 0.2.4 (MIT OR Apache-2.0), BC7 `Quality` preset,
`AlphaPolicy::IgnoreTransparentColour`. Why not `intel_tex_2` 0.5.0, the plan's first candidate: its prebuilt
kernels link a C++ object (`ispc_texcomp_astc.o`) that needs the C++ runtime (`mold: undefined symbol:
__gxx_personality_v0`), so every binary linking `asset_baker`, the client included, would need a build script that
links `libstdc++`/`libc++` per target. `texture-compressor` is pure Rust, ten times faster here, and gives the same
bytes on every SIMD level and machine (crate's claim; on this machine two full encodes gave identical level data for
all 153 atlases), so a KTX2 is reproducible from its PNG and `encode-gpu --check --exact` holds anywhere. The alpha
policy: the masters store about 92 % of transparent texels as black (`abomination_behemoth`: 3,692,205 of 4,034,601)
and the mip chain stores them as black, so colour under alpha 0 is treated as undefined rather than scored.

**Encoder comparison, before the run** (`abomination_behemoth`, every 5th frame, mip 0; development probe, not the
measurement):

| Encoder | Colour PSNR (dB) | Alpha PSNR (dB) | Max alpha error | Time |
|---|---|---|---|---|
| `intel_tex_2` BC7 `alpha_slow` (linked with `libstdc++` in a scratch crate) | 41.19 | 37.80 | 114 | 21.9 s |
| `texture-compressor` BC7 `Quality`, straight | 41.27 | 37.89 | 108 | 2.2 s |
| `texture-compressor` BC7 `Quality`, `IgnoreTransparentColour` | 41.48 | 38.62 | 113 | 2.1 s |
| `texture-compressor` BC4 on alpha alone (best 4×4 block alpha) | – | 43.43 | 26 | – |
| `texture-compressor` BC3 alpha | – | 43.31 | 26 | – |

Both BC7 encoders land at the same alpha quality, so the miss below is BC7's, not the encoder's; even BC4 (8 alpha
levels per 4×4 block with 8-bit endpoints) misses the alpha bars on this atlas, so no 4×4 block-compressed alpha meets
44 dB / 24 on these mattes.

**Result: 150 of 153 atlases miss at least one bar; S-1 applies.** Only the three opaque atlases pass
(`concept_video`, `burrow_scorpion-burrowed`, `railgun_crawler-siege_mode`: alpha exact, colour 45.8–49.3 dB).

| Measure (153 atlases) | Min | Median | Max | Atlases missing the bar |
|---|---|---|---|---|
| Colour PSNR (dB), bar ≥ 40 | 34.64 | 39.04 | 49.30 | 108 |
| Alpha PSNR (dB), bar ≥ 44 (opaque atlases: exact) | 32.01 | 37.27 | 41.60 (straight-alpha atlases) | 150 |
| Max alpha error, bar ≤ 24 | 0 | 86 | 133 | 150 |

42 atlases miss only the alpha bars. The largest alpha errors sit on edge blocks where a sharp matte edge and varied
colour share a 4×4 block (probe: master alpha 0, 9, 63, 170, 209 in one block). The owner's comparison sheet (12 rows:
two identities per faction by a seeded draw, seed 237, then the four lowest colour PSNRs; PNG frame left, decoded BC7
right, over a checkerboard) is `~/scratch/media-memory-wp1/run2/sheet/sheet.png`, indexed in `sheet.md`.

**Sizes** (all 153, full square, no trim): 1,599.3 MiB of BC7 levels with mips (the GPU bytes), **335.9 MiB on disk**
with Zstandard (libzstd level 19 per level): **79.0 % saved**, far above D-2's 10 % threshold, so shipped files are
Zstandard-supercompressed. The trim rectangle D-3 computes ranges from 24 % to 100 % of the frame (`encode.log`).
Encoding all 153 atlases took about 10 minutes on 8 threads.

**What was not done, by S-1:** no KTX2 file is committed under `assets/`, and the shipped-set test of §7
(`media_tests.rs`: every shipped KTX2 names its PNG's digest, matches `total_frames` and meets the bars) is not added,
since it could only fail. Both land with the amendment that answers the stop.

Per-atlas measurements (`report.md`):

| Atlas | Colour PSNR (dB) | Alpha PSNR (dB) | Max alpha error | Worst frame | Its colour PSNR (dB) | D-7 |
|---|---|---|---|---|---|---|
| abomination_behemoth | 41.72 | 38.51 | 113 | 25 | 40.55 | miss |
| abomination_vault | 40.97 | 38.88 | 71 | 20 | 39.76 | miss |
| aerospace_hangar_dome | 40.32 | 40.54 | 87 | 26 | 39.65 | miss |
| alchemical_ossuary | 39.04 | 36.69 | 71 | 31 | 38.40 | miss |
| amber_ferry_cocoon | 38.56 | 36.17 | 78 | 28 | 38.21 | miss |
| amber_ferry_dome | 37.61 | 35.93 | 79 | 16 | 37.19 | miss |
| amber_pollen_dome | 38.51 | 35.53 | 84 | 26 | 37.49 | miss |
| ancient_tree_dome | 40.29 | 39.34 | 79 | 20 | 39.98 | miss |
| apex_spire_dome | 37.93 | 35.24 | 111 | 25 | 37.45 | miss |
| assembly_bay_dome | 39.47 | 39.74 | 72 | 29 | 38.92 | miss |
| astral_vagrant | 36.88 | 34.21 | 112 | 0 | 35.67 | miss |
| baneling_cocoon | 38.98 | 36.61 | 64 | 16 | 38.81 | miss |
| behemoth_den_dome | 39.56 | 38.70 | 80 | 25 | 38.85 | miss |
| belfry_spire | 38.42 | 34.43 | 73 | 21 | 37.44 | miss |
| blighted_bloater | 41.42 | 37.49 | 77 | 21 | 40.28 | miss |
| blighted_bloater_shroud | 41.24 | 37.65 | 79 | 19 | 41.00 | miss |
| blood_batling | 41.24 | 37.42 | 117 | 23 | 40.51 | miss |
| blood_belfry | 38.71 | 35.76 | 79 | 21 | 38.14 | miss |
| blood_spitter | 40.86 | 36.37 | 83 | 24 | 40.19 | miss |
| blood_well | 40.55 | 38.50 | 85 | 27 | 39.25 | miss |
| bone_juggernaut | 41.29 | 37.49 | 93 | 24 | 40.12 | miss |
| bone_turret | 37.40 | 34.98 | 87 | 9 | 37.01 | miss |
| brood_lord_cocoon | 38.26 | 35.78 | 91 | 8 | 37.81 | miss |
| brood_mite | 37.72 | 35.33 | 88 | 26 | 34.04 | miss |
| burial_shroud | 42.98 | 39.68 | 59 | 16 | 42.60 | miss |
| burrow_scorpion | 37.79 | 34.94 | 81 | 26 | 36.84 | miss |
| burrow_scorpion-burrowed | 47.56 | inf | 0 | 16 | 45.88 | pass |
| burrow_spire_dome | 39.47 | 38.17 | 83 | 21 | 39.26 | miss |
| canopy_grove_dome | 38.92 | 36.59 | 83 | 25 | 38.12 | miss |
| capacitor_dome | 39.11 | 40.20 | 124 | 11 | 38.84 | miss |
| carapace_mound_dome | 40.52 | 40.04 | 70 | 25 | 40.15 | miss |
| catacomb_shaft | 41.08 | 38.39 | 72 | 29 | 40.07 | miss |
| cathedral_of_night | 39.68 | 37.26 | 70 | 19 | 39.04 | miss |
| caustic_nursery_dome | 38.83 | 39.10 | 96 | 7 | 38.49 | miss |
| celestial_beacon_dome | 35.47 | 35.36 | 71 | 28 | 34.67 | miss |
| cerebral_elder | 38.69 | 36.52 | 128 | 2 | 38.00 | miss |
| chitin_spire_dome | 38.76 | 36.35 | 67 | 23 | 38.22 | miss |
| citadel_nexus_dome | 36.70 | 36.71 | 81 | 24 | 36.08 | miss |
| cloak_gunship | 39.02 | 37.47 | 105 | 23 | 37.50 | miss |
| colossus_mech | 37.65 | 36.11 | 86 | 22 | 36.54 | miss |
| concept_video | 45.82 | inf | 0 | 0 | 45.23 | pass |
| covert_ops_nexus_dome | 41.77 | 40.84 | 83 | 26 | 40.67 | miss |
| crypt_citadel | 41.17 | 38.76 | 68 | 8 | 40.24 | miss |
| crypt_grub | 42.38 | 38.34 | 97 | 21 | 42.07 | miss |
| crypt_stalker | 39.10 | 34.65 | 94 | 29 | 38.39 | miss |
| crystalline_forge_dome | 38.15 | 39.67 | 79 | 16 | 37.61 | miss |
| cybernetics_conduit_dome | 35.76 | 35.64 | 87 | 25 | 34.87 | miss |
| dread_gargoyle | 40.29 | 35.60 | 84 | 27 | 39.12 | miss |
| dread_nosferatu | 42.78 | 38.48 | 89 | 21 | 41.55 | miss |
| dread_nosferatu_shroud | 40.51 | 35.87 | 74 | 19 | 40.19 | miss |
| duplicator_module_pod | 38.86 | 38.55 | 79 | 26 | 38.26 | miss |
| flak_array_dome | 39.72 | 38.83 | 92 | 26 | 39.21 | miss |
| flesh_forge | 40.50 | 37.90 | 57 | 29 | 39.87 | miss |
| flying_saucer | 41.90 | 41.12 | 97 | 26 | 41.05 | miss |
| fortress_bunker_dome | 39.86 | 40.10 | 70 | 26 | 39.44 | miss |
| foundry_core_dome | 38.21 | 39.45 | 82 | 0 | 38.07 | miss |
| fusion_reactor_dome | 39.64 | 41.25 | 74 | 21 | 39.06 | miss |
| gargoyle_perch | 38.96 | 36.07 | 83 | 7 | 38.63 | miss |
| gargoyle_rookery | 40.03 | 37.22 | 85 | 25 | 39.24 | miss |
| ghoul_thrall | 40.23 | 35.54 | 99 | 20 | 38.94 | miss |
| grav_harvester | 40.41 | 37.84 | 98 | 18 | 39.18 | miss |
| grave_burrower | 38.32 | 35.16 | 74 | 22 | 37.15 | miss |
| grave_burrower_shroud | 42.16 | 37.99 | 76 | 28 | 41.89 | miss |
| grave_cairn | 39.17 | 35.99 | 81 | 29 | 37.85 | miss |
| graveyard_pit | 41.44 | 38.25 | 63 | 8 | 40.86 | miss |
| grove_larva | 41.07 | 37.33 | 95 | 16 | 40.46 | miss |
| grove_larva_egg | 40.80 | 37.42 | 89 | 17 | 40.32 | miss |
| harmonic_recharge_dome | 38.36 | 40.22 | 75 | 26 | 37.58 | miss |
| hive_matron | 36.32 | 34.10 | 68 | 25 | 35.31 | miss |
| infestation_nursery_dome | 39.63 | 39.19 | 68 | 26 | 38.73 | miss |
| jet_jumper | 36.04 | 34.30 | 87 | 25 | 35.39 | miss |
| lurker_egg | 42.00 | 39.00 | 88 | 19 | 41.51 | miss |
| machining_plant_dome | 39.67 | 38.83 | 87 | 28 | 39.17 | miss |
| mechanics_lab_dome | 38.75 | 38.45 | 133 | 25 | 38.01 | miss |
| metamorphic_chamber_dome | 40.61 | 39.68 | 75 | 26 | 40.01 | miss |
| mortar_stag | 37.39 | 34.06 | 80 | 21 | 35.95 | miss |
| moss_seedpod_dome | 38.61 | 36.10 | 71 | 25 | 38.18 | miss |
| mothership_carrier | 38.15 | 41.60 | 77 | 6 | 37.79 | miss |
| mycelium_shaman | 38.31 | 35.74 | 76 | 11 | 38.01 | miss |
| napalm_brawler | 40.01 | 38.16 | 128 | 10 | 39.55 | miss |
| napalm_wheeler | 38.99 | 38.57 | 109 | 22 | 38.38 | miss |
| necro_acolyte | 41.25 | 36.27 | 99 | 26 | 40.54 | miss |
| necro_mortar | 40.79 | 37.00 | 106 | 10 | 40.09 | miss |
| necro_mortar_shroud | 42.00 | 39.61 | 96 | 14 | 41.53 | miss |
| necromancy_sanctum | 40.27 | 37.16 | 89 | 9 | 40.12 | miss |
| nectar_worker | 37.52 | 34.57 | 80 | 20 | 35.49 | miss |
| omni_probe_drone | 38.18 | 37.18 | 90 | 6 | 37.62 | miss |
| orbital_relay_dome | 39.03 | 39.33 | 85 | 19 | 38.63 | miss |
| phase_gate_dome | 37.04 | 36.95 | 89 | 16 | 36.01 | miss |
| phase_prism_saucer | 39.58 | 37.33 | 106 | 16 | 39.23 | miss |
| plague_vat | 42.39 | 40.49 | 84 | 20 | 41.65 | miss |
| planetary_bulwark_dome | 39.26 | 39.45 | 71 | 27 | 38.62 | miss |
| plasma_siphon_dome | 38.65 | 38.25 | 90 | 27 | 37.75 | miss |
| primal_world_tree_dome | 39.05 | 37.72 | 76 | 6 | 38.71 | miss |
| prism_weaver | 39.02 | 37.20 | 113 | 22 | 38.51 | miss |
| prismatic_saucer | 40.90 | 38.96 | 102 | 27 | 40.52 | miss |
| psi_grey | 38.60 | 35.52 | 100 | 4 | 37.80 | miss |
| psi_pylon_dome | 35.01 | 34.13 | 113 | 27 | 34.38 | miss |
| psionic_archives_dome | 34.64 | 34.03 | 106 | 9 | 34.34 | miss |
| pulse_bot | 39.90 | 37.11 | 117 | 22 | 38.64 | miss |
| radar_beacon_dome | 39.31 | 38.95 | 95 | 20 | 38.72 | miss |
| railgun_crawler | 39.77 | 40.44 | 70 | 21 | 39.20 | miss |
| railgun_crawler-siege_mode | 49.30 | inf | 0 | 13 | 48.71 | pass |
| ravager_cocoon | 39.15 | 36.42 | 78 | 16 | 38.82 | miss |
| razor_mantis | 34.89 | 32.01 | 98 | 26 | 33.64 | miss |
| repair_shuttle | 38.18 | 37.57 | 100 | 9 | 37.51 | miss |
| rhino_beetle | 37.96 | 36.25 | 92 | 25 | 36.82 | miss |
| rift_siphon_dome | 38.38 | 38.53 | 71 | 30 | 37.50 | miss |
| robotic_assembly_bay_dome | 37.23 | 36.78 | 74 | 19 | 36.03 | miss |
| robotic_foundry_dome | 37.63 | 37.22 | 70 | 26 | 36.07 | miss |
| saucer_interceptor | 38.89 | 39.59 | 89 | 25 | 37.64 | miss |
| shadow_maw | 38.46 | 35.49 | 83 | 27 | 37.15 | miss |
| shadow_tunnel | 40.70 | 37.88 | 72 | 28 | 39.65 | miss |
| shadow_visitor | 37.50 | 35.89 | 127 | 22 | 36.44 | miss |
| shock_golem | 38.79 | 37.42 | 88 | 26 | 37.48 | miss |
| sky_bastion | 38.51 | 39.05 | 96 | 25 | 37.69 | miss |
| sky_leviathan | 39.58 | 36.52 | 81 | 27 | 38.18 | miss |
| sonic_bat | 37.50 | 34.47 | 79 | 21 | 36.67 | miss |
| soul_ferry | 37.13 | 33.72 | 88 | 7 | 36.69 | miss |
| soul_ferry_shroud | 38.78 | 34.18 | 64 | 27 | 38.18 | miss |
| soul_lantern | 40.97 | 37.28 | 92 | 28 | 40.49 | miss |
| spawning_hollow_dome | 39.90 | 39.21 | 64 | 26 | 39.66 | miss |
| specter_android | 37.10 | 35.51 | 91 | 25 | 36.58 | miss |
| spectral_lasher | 39.60 | 34.86 | 104 | 10 | 38.48 | miss |
| spine_den_dome | 38.41 | 37.15 | 70 | 7 | 38.00 | miss |
| spore_matriarch | 38.43 | 36.17 | 91 | 25 | 36.77 | miss |
| spore_spire_dome | 39.04 | 37.27 | 106 | 22 | 38.74 | miss |
| spore_vent_dome | 39.98 | 38.64 | 66 | 26 | 39.58 | miss |
| stag_behemoth | 38.39 | 36.23 | 117 | 22 | 36.02 | miss |
| star_dreadnought | 38.31 | 38.64 | 98 | 26 | 36.73 | miss |
| stealth_eye_orb | 40.56 | 39.61 | 111 | 16 | 40.22 | miss |
| stellar_portal_dome | 36.31 | 35.39 | 87 | 26 | 35.37 | miss |
| subterranean_network_dome | 39.35 | 37.97 | 70 | 24 | 39.07 | miss |
| tech_module_pod | 39.35 | 38.95 | 96 | 23 | 38.59 | miss |
| templar_conclave_dome | 36.53 | 36.15 | 82 | 30 | 35.75 | miss |
| tesla_sentinel_dome | 35.31 | 35.34 | 91 | 29 | 34.66 | miss |
| thorn_lasher_dome | 39.50 | 37.61 | 68 | 26 | 39.11 | miss |
| thorn_viper | 38.03 | 35.81 | 98 | 26 | 35.99 | miss |
| tongue_chameleon | 38.02 | 35.85 | 94 | 9 | 37.30 | miss |
| tripod_annihilator | 37.36 | 33.92 | 113 | 24 | 36.83 | miss |
| tunnel_maw_dome | 39.02 | 37.36 | 95 | 25 | 38.69 | miss |
| twin_soul_avatar | 37.65 | 36.11 | 86 | 22 | 36.54 | miss |
| vampire_bat_fiend | 40.54 | 35.60 | 96 | 2 | 40.09 | miss |
| vampire_keep | 40.87 | 38.31 | 67 | 19 | 40.39 | miss |
| vampire_matriarch | 39.46 | 35.16 | 92 | 10 | 39.02 | miss |
| vector_interceptor | 38.13 | 37.57 | 115 | 25 | 37.17 | miss |
| void_goliath | 39.70 | 37.32 | 103 | 24 | 39.15 | miss |
| void_sanctuary_dome | 37.34 | 36.70 | 89 | 22 | 36.27 | miss |
| volatile_tick | 37.96 | 35.34 | 76 | 26 | 33.90 | miss |
| warp_gate_dome | 36.49 | 36.05 | 65 | 16 | 35.26 | miss |
| warp_strider | 39.39 | 36.08 | 106 | 10 | 38.82 | miss |
| weapons_arsenal_dome | 39.79 | 39.90 | 94 | 19 | 39.42 | miss |
| welder_drone | 36.82 | 35.92 | 115 | 21 | 34.23 | miss |

## 5. WP1 under Amendment 1: D-7′ over the shipped atlases, stopped at S-1′

Branch `media-memory-wp1`, code `b2d5558b` (D-7′, the per-identity RGBA8 fallback, `--play-sheet`), with
`plan-media-memory-a1` (`8e104aa9`) and `origin/main` merged; 2026-12-17. Raw output:
`~/scratch/media-memory-wp1/run3/` (`run.sh`, `encode.log`, `encode-report.md`, `check.log`, `check-report.md`,
`play-sheet/`, `sheet/`).

**Method, as registered in §A1.2 and run once; nothing was tuned afterwards.** `asset_baker encode-gpu --all --dir
<copy of assets/textures> --jobs 12 --report encode-report.md --play-sheet play-sheet`, then `encode-gpu --all --check
--report check-report.md --sheet sheet`, over a scratch copy of the shipped `assets/textures/` (153 atlases, no
companion atlases yet; the two mode atlases are their own identities). Every atlas, every frame: the reference chain
from the PNG master by D-2's filter, the test chain the decoded BC7 of each level; levels 0–5; backdrops sRGB 0, 128,
255; composites in linear light rounded to 8-bit sRGB, then CIELAB (D65) and CIEDE2000 (checked against Sharma, Wu and
Dalal's 34 pairs to 1e-4). P1: the 99th percentile over the footprint (either alpha > 0, dilated by 1 px), pooled over
frames, per level and backdrop, from a histogram of 1/256-ΔE₀₀ bins (reported as the bin's upper edge). P2: per frame,
the largest 3×3 box mean at a footprint texel. P3: every 4th frame, the CPU trilinear sampler at 262, 58, 37 and 19 px,
five sub-pixel phases, over mid grey. **Interpretation fixed before the run:** P3 is judged per size on the mean
shimmer over the sampled frames; the sampler filters straight linear colour and alpha, as the hardware filters an sRGB
texture of straight alpha.

**Result: all 153 atlases miss D-7′, so all 153 fall back to RGBA8 and S-1′ fires** (more than 16 fall back, and the
three opaque atlases miss too). No KTX2 is committed under `assets/` and the shipped-set test is not added.

| Bar (153 atlases) | Worst value per atlas: min / median / max | Atlases meeting the bar | Where the worst place is |
|---|---|---|---|
| P1, 99th pct ΔE₀₀ ≤ 2.3 | 6.05 / 13.80 / 19.61 | 0 | mips 3–5 (150), mostly over black (108) or white (44) |
| P2, 3×3 box mean ΔE₀₀ ≤ 6.9 | 7.21 / 16.16 / 22.46 | 0 | mips 0–2 over black (122) |
| P3, shimmer T ≤ 1.10 R + 0.5 (margin) | margin 0.78 / 1.01 / 1.42 | **153** | 262 px (146) |

Every atlas's first missed bar, which `ss.fallback` records, is `P1 l=0 B=0`. The three opaque atlases
(`concept_video`, `burrow_scorpion-burrowed`, `railgun_crawler-siege_mode`; D-7 colour 45.8–49.3 dB, alpha exact) miss
P1 with worst values of 10.69, 6.05 and 6.83, so the miss is BC7's colour error, not the mattes. **A check of the
metric, after the run, on `concept_video` frame 0** (one opaque frame, BC7 of each level): ΔE₀₀ median 0.65, 99th
percentile 3.73 and largest channel error 20 at mip 0 (e.g. sRGB (0, 27, 49) → (0, 33, 33)); at mip 3 (64 px) median
1.44, 99th percentile 9.20, largest channel error 23. The errors are real colour shifts in the decoded blocks, and the
CIEDE2000 values follow them, so the metric measures what it claims. At small levels each 4×4 block holds more
detail, so the error grows with the level.

**Fallback list:** all 153 atlases (`encode-report.md`, column *Fallback*).

**Sizes.** As written (all RGBA8): **6,397.2 MiB** of levels (GPU bytes), **1,046.0 MiB on disk** with Zstandard
(83.7 % saved). As BC7, which no atlas may ship under D-7′: 1,600 MiB. With *p* = 1, option (c) is option (d): today
6,397 MiB for all 153; the largest match at 24 frames with damaged clips is 9.14 GiB before trim, which needs the `half`
tier and still exceeds the budget, so `half_without_damaged` at 1.62 GiB; after trim (WP5) it is 4.47 GiB, which needs
`half` at 1.12 GiB (§A1.3, row (d)).

**Look.** The play-scale sheet for the owner is `~/scratch/media-memory-wp1/run3/play-sheet/`: `sheet.md` (index),
`sheet.png` (all 12 rows natively), and per row `row_NN_<atlas>.png` (reference | BC7 at 262, 58 and 19 px over mid
grey, natively and magnified 4× nearest-neighbour) and `row_NN_<atlas>.mp4` (2 s, 24 fps, frame blending as D-8,
reference | BC7 at 262 px and at 58 px magnified 4×; H.264 at CRF 10, 4:2:0). The rows are the same 12 identities as
§4's sheet (seed 237 and the four lowest D-7 colour PSNRs). At 262 px `razor_mantis` (§A1.1's lowest alpha PSNR) shows no
difference to the eye; the owner's look (Q0237 (d)) decides whether the bars or the format change. The mip-0 sheet of
the check (`sheet/`, 8 seeded rows) now shows the RGBA8 files, identical by construction. ꟻLIP was not run:
`flip-evaluator` is not installed here, and installing it would have needed PyPI.

**Time:** the whole run took 2,084 s (encode and measurement of 153 atlases on 12 threads, the play-scale sheet, and
the check on 16 threads) on the shared machine.

## 6. BC7 diagnosis after S-1′: no pipeline bug, the D-7′ bars are stricter than any BC7 encoder reaches

Diagnosis agent, 2026-12-17, on the three branch inputs of §5 (nothing was run on the shipped set again, nothing
paid, nothing tuned). Raw output and tools: `~/scratch/bc7-diag/` (`REPORT.md`, `d7_chain.txt`, `d7_bc7e.txt`,
`harness/`, `py/`, `frames/`).

**Verdict.** The BC7 files are as good as BC7 gets on this content. §5's result (all 153 atlases miss P1 and P2) comes
from the bars, not from the pipeline.

**Tools (all built from source, no root).**

| Tool | Version | Used for |
|---|---|---|
| `texture-compressor` (the branch's encoder) | =0.2.4, Effort Quality / Balanced / Fast, both alpha policies | the pipeline under test |
| `bcdec_rs` (the branch's decoder) | =0.2.1 | decoding |
| `bc7enc_rdo` | git `b9438627`, `bc7enc.cpp` at `-u4` (its highest level) | independent encoder 1 |
| `bc7e.ispc` (same repository) | `-U -u6` (its highest level), ISPC v1.25.3, linear metrics and `-s` (perceptual) | independent encoder 2 |
| `py/d7.py` | numpy | an independent P1 and P2: composite in linear light over B ∈ {0, 128, 255}, round to sRGB8, CIEDE2000 (Sharma), footprint where either alpha > 0, dilated by 1 |
| `py/mips.py` | numpy | a 2×2 box mip chain on premultiplied linear colour |

Inputs: three frames cut from run3's masters, never used to tune anything: `concept_video` f0 (opaque),
`abomination_behemoth` f0 (alpha) and `astral_vagrant` f5 (alpha, sparse).

**Mip 0, PSNR over visible texels (alpha > 0), and the largest absolute error in sRGB bytes (r, g, b, a).**

| Frame | Encoder | RGB dB | Max abs error |
|---|---|---|---|
| `concept_video` (opaque) | texture-compressor Quality | 45.23 | 16, 14, 20, 0 |
| | texture-compressor Fast / Balanced | 43.86 / 45.17 | |
| | `bc7enc.cpp -u4` | 45.08 | 17, 21, 23 |
| | `bc7e.ispc -u6` | 45.49 | 13, 15, 15 |
| | `bc7e.ispc -u6 -s` | 44.17 | 16, 10, 28 |
| `abomination_behemoth` (alpha) | texture-compressor Quality, `IgnoreTransparentColour` | 38.86 | 84, 71, 90, 113 |
| | texture-compressor Quality, `Opaque` | 38.54 | 103, 76, 89, 66 |
| | `bc7enc.cpp -u4` | 37.40 | 102, 75, 101, 106 |
| | `bc7e.ispc -u6` | 38.65 | 107, 89, 94, 79 |

The decoder is correct: `bcdec_rs` reads `bc7enc`'s own DDS at exactly the PSNR `bc7enc` reports (45.08 and 38.90 dB).

**P1 (99th percentile ΔE₀₀, over black), independent metric; bar 2.3.** texture-compressor / `bc7enc.cpp` / `bc7e` /
`bc7e -s`:

| Frame | Mip 0 | Mip 3 | Mip 5 |
|---|---|---|---|
| `concept_video` | 3.73 / 3.73 / 3.69 / 4.33 | 9.14 / 9.33 / 8.38 / 9.09 | 9.82 / 12.07 / 9.35 / 9.65 |
| `abomination_behemoth` | 5.83 / 7.02 / 7.09 / 6.92 | 7.96 / 9.06 / 8.48 / 9.12 | 8.89 / 9.89 / 8.00 / 8.88 |
| `astral_vagrant` | 10.21 / 16.18 / 15.00 / 12.36 | 14.52 / 17.91 / 15.71 / 15.04 | 10.84 / 14.69 / 19.04 / 14.90 |

P2 (bar 6.9) is the same picture: 5 to 19. Every encoder, at its best setting, misses both bars on all three frames,
even on the opaque frame at mip 0 (3.7 against 2.3). The values match run3's `encode-report.md` (worst P1 9 to 17, at
mips 3–5). The branch's encoder is within about ±0.5 dB of the two references on the opaque frame and ahead of them on
the alpha frames.

**Candidate causes ruled out.**

- *sRGB against linear:* the encoder receives sRGB bytes for a BC7_SRGB file, which is correct; the metric decodes to
  sRGB bytes and compares against sRGB masters; no transfer is applied twice.
- *Premultiplied against straight:* the encoder input, the decode and the metric are all straight alpha, and
  compositing happens only in the metric. The `Opaque` and `IgnoreTransparentColour` policies differ by 0.3 dB on
  visible texels.
- *Quality mode:* the pipeline already uses Quality. Fast costs about 1.4 dB, Balanced about 0.05 dB.
- *Channel order or mip mix-up:* either would open a large PSNR gap to the reference encoders; there is none.
- *Mode subset:* `bc7e` (all modes, exhaustive at `-u6`) is no better.
- *The "errors of a few levels" premise:* on this content every encoder has maximum errors of 13 to 28 levels on the
  opaque frame and about 100 at alpha edges. The example `(0,27,49)` → `(0,33,33)` is a 16-level error in a dark
  saturated blue, which is typical for BC7; ΔE₀₀ weighs such chroma shifts heavily.

Why the bars cannot be met: they apply at mips 1–5, where every texel of a 4×4 block is detail (one endpoint pair and
one index per texel cannot reproduce it), and at the 99th percentile over the footprint, which collects exactly the
worst blocks. A bar of ΔE₀₀ 2.3 at the 99th percentile is below what BC7 reaches even on the opaque frame at mip 0.

**Side finding (a documentation error, fixed in this branch; not a cause of S-1′).** The doc comment of
`gpu_texture::ENCODER` said the colour of every texel is scored, while `encode_bc7` passes
`AlphaPolicy::IgnoreTransparentColour`: the colour of a texel with alpha 0 is not scored and decodes black. Mip levels
come from a premultiplied chain (D-2), so no dark fringe arises at the box filter; a sampler that filters straight-alpha
texels of different alpha without premultiplying would still pull the black in. The comment now says this. The policy
itself is unchanged (`Opaque` would cost 0.3 dB on visible texels and score the invisible ones).

**Options (owner decision, Q0240; nothing was measured on the shipped set for any of them).**

1. **RGBA8 under the current bars** (S-1′ as fired): 153 of 153 fall back, so option (c) is option (d).
2. **New bars, registered before any new measurement, and calibrated on frames outside the shipped set** (never on the
   shipped results; Q0162): for example P1 at mip 0 only, or a bar relative to an RGBA8-to-BC7 baseline measured on
   those frames.
3. **BC7 for mips 0–1, RGBA8 below.** Mips 0 and 1 hold 1 + ¼ = 1.25 of the chain's 1.333 texels per base texel, 94 % of
   them, so about 94 % of the texels are compressed; the levels below are small enough to keep exact. It needs the
   mips 0–1 bars of option 2 (the failing places of §5 are mips 3–5 for P1, but mip 0 still misses P1 on the three frames, by 1.6 to 4.4 times).
4. ASTC is not available on desktop and BC7 is already the best desktop block format, so a better format path does not
   exist; any further gain would have to come from the content, not the encoder.

No encoder, effort or policy change brings BC7 under the registered bars, so no re-run was made.

## 7. WP1 under Amendment 2: all 153 atlases as BC7, the owner's sheet for Q0241 (a)

Branch `media-memory-wp1`, code `72aeaf82` (Amendment 2 §A2.9: RGBA8 only for owner-named identities,
`ss.source_png_sha256`, 48 frames per slice with the composed-layer cap, `--owner-sheet`, D-7 and D-7′ reported only),
`origin/main` merged; 2026-12-17. Raw output: `~/scratch/media-memory-wp1/run4/` (`run.sh`, `encode.log`,
`encode-report.md`, `check.log`, `owner-sheet/`).

**Method, as `run.sh` and run once; nothing was tuned.** `asset_baker encode-gpu --all --dir textures --jobs 14
--report encode-report.md --owner-sheet owner-sheet`, then `encode-gpu --all --dir textures --jobs 14 --check --exact`,
over a scratch copy of the shipped `assets/textures/` (153 atlases, no companions, `gpu_format: (rgba8: [])` so no
identity is named). The measurements are those of §5 (D-7, D-7′ P1–P3); they are information only, no bar.

**Result: encode exit 0 and check exit 0; all 153 atlases are BC7_SRGB, 0 RGBA8, fallback column `-` throughout.**
`check --exact`: 153 atlases pass (each re-encode is byte-equal to the file written). No KTX2 is committed under
`assets/` (the shipped files come with the owner's go, Q0241 (a)).

**Sizes** (`encode.log`): "Encoded 153 atlas(es), 0 as RGBA8 (named by the owner): 335.9 MiB on disk, 1599.3 MiB of
levels (79.0 % saved by supercompression)." Against §5's RGBA8 6,397.2 MiB of levels and 1,046.0 MiB on disk.

**D-7 and D-7′ as information** (153 atlases; margin is to the retired bar, negative = the old bar would have missed):

| Measure | Worst value per atlas: min / median / max | Margin: min / median / max | Atlases that would have met the bar |
|---|---|---|---|
| P1, 99th pct ΔE₀₀ (bar 2.3) | 6.05 / 13.80 / 19.61 | −17.31 / −11.50 / −3.75 | 0 |
| P2, 3×3 box mean ΔE₀₀ (bar 6.9) | 7.21 / 16.16 / 22.46 | −15.56 / −9.26 / −0.31 | 0 |
| P3, shimmer (test value) | 0.78 / 1.01 / 1.42 (margin) | 0.78 / 1.01 / 1.42 | 153 |
| D-7 colour PSNR (dB) | 34.64 / 39.04 / 49.30 | | |
| D-7 alpha PSNR (dB) | 32.01 / 37.27 / ∞ | | |
| D-7 max alpha error | 0 / 86 / 133 | | |

**The 8 most-changed frames** (rank over every frame of the 153 atlases by 99th-percentile ΔE₀₀ at mip 0 over mid grey,
one per atlas; rows marked "sheet" in `encode-report.md`):

| Sheet row | Rank | Atlas | Frame | p99 ΔE₀₀ |
|---|---|---|---|---|
| 8 | 1 | razor_mantis | 11 | 8.370 |
| 9 | 6 | tesla_sentinel_dome | 2 | 8.164 |
| 10 | 9 | hive_matron | 0 | 8.103 |
| 11 | 22 | psi_pylon_dome | 0 | 7.884 |
| 12 | 32 | jet_jumper | 13 | 7.785 |
| 13 | 46 | psionic_archives_dome | 4 | 7.700 |
| 14 | 51 | burrow_scorpion | 10 | 7.670 |
| 15 | 60 | mortar_stag | 10 | 7.621 |

**The 8 seeded rows** (seed 237, two per faction, the middle frame): railgun_crawler (15, 5.620), mechanics_lab_dome
(16, 6.273), rift_siphon_dome (16, 5.517), shadow_visitor (15, 5.537), spine_den_dome (16, 6.096), moss_seedpod_dome
(16, 6.059), dread_nosferatu (15, 4.223), bone_juggernaut (15, 4.429); frame and p99 ΔE₀₀ in brackets. The p99 of every
seeded row is below that of every most-changed row (4.2–6.3 against 7.6–8.4).

**Owner sheet: `~/scratch/media-memory-wp1/run4/owner-sheet/sheet.md`** (index with the table of rows), one
`row_NN_<atlas>.png` per row (PNG master | KTX2 over a checkerboard and over mid grey at 512 px; the play-scale pair at
262, 58 and 19 px natively and magnified 4×; the ΔE₀₀ heat map on a fixed 0–10 scale) and, for rows 8–15,
`row_NN_<atlas>.mp4` (2 s, 24 fps, frame blending, master | KTX2 at 262 px and at 58 px magnified 4×).

**Time:** `encode-gpu --all` with the sheet 889 s (14 threads); `--check --exact` 436 s; the unit in all 1,325 s on the
shared machine.

## 8. WP1b: the converted set committed (Q0241 (a) accepted)

Branch `media-memory-wp1b`, code `444060c3` (the whole unlanded stack with `origin/main` merged; plan "As built:
WP1b"); 2026-12-19. Raw output: `~/scratch/media-memory-wp1b/run/` (`run.sh`, `encode.log`, `encode-report.md`,
`check.log`), comparator `~/scratch/media-memory-wp1b/compare/` and its output `compare.log`.

**Method, as `run.sh` and run once; nothing was tuned.** `asset_baker encode-gpu --all --dir textures --jobs 12 --report
encode-report.md`, then `encode-gpu --all --dir textures --jobs 12 --check --exact`, over a scratch copy of the shipped
`assets/textures/` (153 atlases, `gpu_format: (rgba8: [])`). The KTX2s were then copied into `assets/textures/`, all
but `concept_video`'s (no provenance record; plan "As built: WP1b").

**Result:** encode exit 0, all 153 BC7_SRGB, 0 RGBA8: "Encoded 153 atlas(es), 0 as RGBA8 (named by the owner): 336.4
MiB on disk, 922.5 MiB of levels (63.6 % saved by supercompression)." Shipped: 152 files, 329.2 MiB on disk (the PNG
masters beside them: 850.9 MiB). `--check --exact`: check exit 0, "153 atlas(es) pass" (each re-encode byte-equal to the file written; the committed copies are `cmp`-equal to them).

**Against the owner's sheet (§7, `run4`, untrimmed).** For every file, the BC7 blocks of levels 0–3 inside its
`ss.content_rect` were compared with the blocks at the same place in run4's file:

| Atlases | Levels 0–3 equal to the sheet's blocks | Byte-equal to WP5's scratch encode |
|---|---|---|
| 152 (every master unchanged since the sheet) | yes | yes |
| `twin_soul_avatar` (new g3 master on `main`, 2026-12-18) | no (another master) | no (another master) |

The comparator was validated before use: WP5's trimmed encode against run4, 153 of 153 equal; a copy with one flipped
byte, refused at the first differing block row.

**Time:** encode 1,289 s and check 665 s on 12 threads at `nice 15`, load average about 100 on the shared machine.
