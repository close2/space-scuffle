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
