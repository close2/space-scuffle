# Evidence: Unit Matte v2 (plan `2026-11-30-unit-matte-v2-and-glass-landing`)

Plan: [`docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`](../plans/2026-11-30-unit-matte-v2-and-glass-landing.md).
This file collects the measurements of each work package; WP-M4 adds the contact sheet approval and the re-bake.

## WP-M1: canonical decode (2026-11-30, branch `matte-wp-m1`)

Measured on this server (ffmpeg `7.1.5-0+deb13u1`, the version that baked every atlas below), release build.
Scratch output, scripts and the comparison sheet are in `~/scratch/matte-wp-m1/` (not committed; no PNG is
committed by WP-M1).

### Method

`scripts/rebake.py` rebuilds each atlas's `bake-unit-videos` call from its committed provenance (clips, origins,
the ledger) and runs it with a given binary into a scratch directory; the bake takes framing and seam repair from
`media_style.ron` as a production bake does. Three atlases cover the three cases: `shock_golem` (unit, letterbox
override, two scale-locked seams, tagged BT.601), `brood_mite` (unit, letterbox, untagged stream) and
`foundry_core_dome` (structure, letterbox, one seam). `pulse_bot` was tried first and is refused by **both**
binaries: its legacy atlas predates the seam policy, and today's policy's scale lock refuses its Walk.

- **Old:** `asset_baker` of `main` (`b3f2f719`), the FFmpeg filter pipeline.
- **New:** `asset_baker` of `matte-wp-m1`, run twice (`new1`, `new2`).

### Determinism

| Atlas | Old re-bake = committed PNG | `new1` = `new2` (PNG) | Manifests | Provenance apart from `decode` |
|---|---|---|---|---|
| `shock_golem` | yes (`23f1a86b…`) | yes (`b5353b46…`) | identical, old = new | identical |
| `brood_mite` | yes (`b579fe9d…`) | yes (`6c152ccd…`) | identical, old = new | identical |
| `foundry_core_dome` | yes (`07cdd665…`) | yes (`b18af69a…`) | identical, old = new | identical |

The old pipeline reproduces the committed atlases byte for byte on this server, so "old" below is also "main's
atlases". Both new runs give the same bytes, and T-9 (`provenance_tests::t9`) proves the same in one process and
that a fresh decode matches the recorded `decoded_sha256`. Frame counts, durations and seam records do not change.

### RGB difference from main's atlases (recorded, not asserted; risk K-4)

`compare -channel RGB` (ImageMagick) of the new atlas against the committed one, on 0 to 255:

| Atlas | Pixels | Mean absolute error | Pixels off by more than 8 | Off by more than 32 | Largest |
|---|---:|---:|---:|---:|---:|
| `shock_golem` | 7,864,320 | 1.93 | 143,903 (1.8 %) | 9,985 (0.13 %) | 213 |
| `brood_mite` | 7,864,320 | 1.83 | 65,331 (0.8 %) | 12,918 (0.16 %) | 226 |
| `foundry_core_dome` | 8,388,608 | 1.73 | 164,065 (2.0 %) | 10,383 (0.12 %) | 232 |

Two causes, both expected:

- **Colour conversion.** FFmpeg's default swscale conversion is not exact: on `shock_golem_idle` frame 0 at native
  size, our conversion differs from FFmpeg's default by a mean of about 1.1 levels (green about one level darker in
  FFmpeg), and from FFmpeg with `accurate_rnd+full_chroma_int` by about 0.25. The letterbox bars measured from the
  border move by 1 to 2 levels for the same reason (`shock_golem` Idle `(38, 41, 55)` → `(39, 43, 57)`).
- **Kernel.** The area filter is softer than bicubic at sharp edges; the large differences sit on edges and on
  fine regular detail (the foundry's grille slats show a moiré in the ×8 difference). Side by side the frames are
  indistinguishable: `~/scratch/matte-wp-m1/sheet/k4-old-new-diffx8.png` (old, new, difference ×8; frame 0 of each
  atlas).

### Untagged clips: the matrix (risk K-5)

28 of the 102 clips name no colour matrix (`brood_mite`, `burrow_scorpion`, `colossus_mech`, `mothership_carrier`,
`napalm_wheeler`, `railgun_crawler-siege_mode`, `saucer_interceptor`, `spore_matriarch`). Frame 0 of two of them was
decoded with both matrices at 512×288 and compared with the committed atlas's frame 0 (the content band, 20 rows
in from each feathered edge) and with FFmpeg's accurate conversion of the same frame (FFmpeg's automatic choice):

| Clip | BT.601 vs atlas | BT.709 vs atlas | BT.601 vs FFmpeg accurate | BT.709 vs FFmpeg accurate |
|---|---:|---:|---:|---:|
| `brood_mite_idle` | 1.48 | 2.02 | 0.44 | 0.92 |
| `napalm_wheeler_idle` | 1.63 | 1.74 | 0.70 | 1.20 |

BT.601 is the closer in every comparison, so an untagged stream is converted as BT.601 limited range, the
assumption FFmpeg made; the provenance record says `matrix_tagged: false`. The owner's new clips are re-checked when
they arrive (their tags are recorded per clip).

### Bake time (risk K-7)

Wall time of `bake-unit-videos`, release, this server, three atlases (eight clips):

| Atlas | Old | New (run 1) | New (run 2) |
|---|---:|---:|---:|
| `shock_golem` | 5.18 s | 5.49 s | 6.29 s |
| `brood_mite` | 3.39 s | 6.17 s | 6.25 s |
| `foundry_core_dome` | 3.07 s | 5.92 s | 5.10 s |
| **Total** | **11.64 s** | **17.57 s** | **17.64 s** |

About 1.5 times the old bake, or roughly 0.7 s more per clip: the decode now writes the raw stream through a pipe
and hashes all of it (about 133 MB per 4-second clip), and the conversion and scale run in Rust on the kept frames
only. A full re-bake of 39 atlases stays in minutes. No runtime cost.

## WP-M2: matte v2 (2026-11-30, branch `matte-wp-m2`)

### T-1 on today's clips

`cargo test -p asset_baker --test matte_v2_tests t1_ -- --nocapture`. Each clip is baked alone through
`bake_slices_with_matte` with its record's frame size (512), rate (15), framing and seam repair, and the shipped
`media_style.ron` matte. First with the house key `#FF00AA`, then with the clip's own measured key declared as a
`per_clip` key (same tolerance). Distances are OKLab.

| Clip | Measured backdrop | Distance to `#FF00AA` (R-1) | Own key declared |
|---|---|---:|---|
| `cloak_gunship_idle` | `#2f3c4d` | 0.416 | R-2, border p99 0.071 |
| `cloak_gunship_walk` | `#2f3c4d` | 0.416 | R-2, 0.071 |
| `cloak_gunship_attack` | `#323d4e` | 0.410 | R-2, 0.380 |
| `shock_golem_idle` | `#272b39` | 0.458 | R-2, 0.081 |
| `shock_golem_walk` | `#2b2e3c` | 0.446 | R-2, 0.081 |
| `shock_golem_attack` | `#2a2b3a` | 0.452 | R-2, 0.144 |
| `pulse_bot_idle` | `#02040e` | 0.611 | R-2, 0.125 |
| `pulse_bot_walk` | `#070d15` | 0.575 | R-2, 0.697 |
| `pulse_bot_attack` | `#030611` | 0.603 | R-2, 0.354 |
| `napalm_wheeler_idle` | `#2b3245` | 0.435 | R-2, 0.165 |
| `napalm_wheeler_walk` | `#2b3245` | 0.435 | R-2, 0.162 |
| `napalm_wheeler_attack` | `#2c3245` | 0.435 | R-2, 0.533 |
| `jet_jumper_idle` | `#3a3c50` | 0.398 | R-3, frame 0, (248, 12) at 0.084 inside the 14 px margin |
| `jet_jumper_walk` | `#3b3c50` | 0.397 | R-3, frame 0, (248, 12) at 0.073 |
| `jet_jumper_attack` | `#3b3c50` | 0.396 | R-3, frame 0, (248, 12) at 0.085 |
| `brood_mite_idle` | `#292b3e` | 0.451 | R-4, frame 0: 6,202 of 37,911 silhouette px, largest blob 2,568 |
| `brood_mite_walk` | `#292b3f` | 0.449 | R-4, frame 0: 6,498 of 38,800, blob 3,329 |
| `brood_mite_attack` | `#2a2b3f` | 0.448 | R-4, frame 0: 7,652 of 39,827, blob 2,553 |
| `sky_bastion_idle` | `#353f52` | 0.403 | R-2, 0.098 |
| `sky_bastion_walk` | `#364053` | 0.400 | R-2, 0.225 |
| `sky_bastion_attack` | `#384154` | 0.395 | R-2, 0.230 |
| `fusion_reactor_dome_constructing` | `#2e3448` | 0.427 | R-2, 0.315 |
| `fusion_reactor_dome_idle` | `#2c3448` | 0.431 | R-2, 0.276 |

(`fusion_reactor_dome` has two states.) The border p99 here is measured on the kept frames at the bake's scale,
over every kept frame, so it differs from §1's single native frame; every clip §1 lists as failing measures above
0.035 again. `brood_mite`'s backdrop is uniform enough, but its dark chitin lies near the dark key: R-4, as the plan
expected. `jet_jumper`'s top edge carries a gradient that reaches `t₁` inside the edge margin. No hollow atlas can
come out of these clips; the test asserts R-1 for every clip, R-2 for §1's six clips, R-4 for `brood_mite`, and a
refusal for every clip. It took 98 s for the 46 bakes.

### Bake time (K-7)

A synthetic clip (`color=0xFF00AA`, 1280×720, 24 fps, 4 s, a 300×320 grey box, libx264 CRF 18) baked as
`sky_bastion`'s Idle (letterbox, 512 px, 32 kept frames) with the debug-profile binary (asset_baker at opt-level 2),
three runs each while other builds ran: keyed 5.37, 4.78 s (one outlier of 22.9 s under load), opaque through a
`per_clip: Opaque` bundle 4.40, 4.04, 4.31 s. The matte adds about 0.6 s per clip at bake time; nothing at run time.
The keyed record: measured key OKLab (0.660, 0.271, −0.049), noise 0, 105 per mille opaque.
