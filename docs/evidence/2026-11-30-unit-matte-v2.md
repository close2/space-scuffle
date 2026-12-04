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

## WP-M3: reference matte, T-2 to T-8, contact sheet (2026-11-30, branch `matte-wp-m3`)

Measured on this server (ffmpeg `7.1.5-0+deb13u1`), debug profile (asset_baker at opt-level 2). Scratch output is in
`~/scratch/matte-wp-m3/` (not committed; no PNG is committed by WP-M3).

### Owner clips on the key

None yet: the mean corner colour (8×8 at (4, 4), frame 0) of all 102 clips in `assets/videos/` is dark, from
`(29, 34, 44)` to `(61, 67, 90)`; no clip is near `#FF00AA`, and no remote branch adds a clip.

### Today's atlases: skipped by data, listed

`cargo test -p asset_baker --test matte_v2_tests t2_to_t8_hold -- --nocapture` lists 95 of 95 states as not keyed:
92 states of 36 records "format 1 record from before matte v2 (opaque)" (`burrow_scorpion-burrowed`'s four
included: its record predates the `per_clip: Opaque` entry) and three atlases with no record (`concept_video`,
`psi_grey`, `rhino_beetle`). Each listed atlas is fully opaque; no record contradicts today's spec; 0 keyed states.
`matte-sheet` on the shipped bundle writes the same list to `~/scratch/matte-wp-m3/sheet-shipped/summary.txt`.

### Synthetic keyed atlas

`MATTE_V2_KEEP_DIR=~/scratch/matte-wp-m3/synthetic cargo test -p asset_baker --test matte_v2_tests synthetic -- --nocapture`
(clip, atlas, record and sheet kept in that directory; `sheet/pulse_bot.png`, `sheet/summary.txt`). The test borrows
the first combat unit's name for a synthetic clip; the unit's framing is a centre crop.

| Test | Bound | Measured (15 kept frames) |
|---|---|---|
| T-2 interior opaque share | ≥ 0.995 | 1.0000 every frame (39,398 to 39,586 interior px) |
| T-3 largest transparent region inside | ≤ 4 px | 0 |
| T-4 unit colour in the 6 px band / dark interior not opaque | 0 | 0 / 0 |
| T-5 \|mean α − reference coverage\| / least interior α | ≤ 0.01 / ≥ 250 | 0.0078 / 255 |
| T-6 far backdrop kept | 0 | 0 |
| T-7 steady pairs over the bound (1.00 step, `n` = 0) | 0 | 0 of 3,405,602 |
| Coverage recorded / in the atlas | equal | 163 / 163 per mille |

Each failure done to the atlas by hand is caught: a 30×30 transparent square in the torso (T-2, T-3, T-5
minimum), the dark plate made transparent (T-4 band and dark parts), a 10×10 opaque patch of backdrop (T-6), one
pixel's alpha changed between frames 0 and 1 (T-7), frame 2's alpha divided by eight (T-5 mean, coverage).

**The fringe.** The sheet shows a one-pixel rose-magenta rim around the body, the plate and the hole, on the ground
colour and on black. Its pixels are blue in the difference tile (the matte is more opaque than the reference): mixes
of unit and key at least `t₁` from the key are opaque and not unmixed, and the despill does not reach them (their
distance exceeds `separation_min`). T-5's 0.0078 is this edge. See the plan's WP-M3 As built.

### Repository size (§8.3), a scratch proxy

No clip of today keys on the house key, so seven atlases were keyed on their own measured dark backdrops in a
scratch bundle with R-3 (`edge_margin_permille: 0`) and R-4 (`key_in_unit_max_share: 1.0`, `hole_min_px:
1000000`) relaxed, `rebake` from their records; the 36 atlases were tried and these seven keyed in every state
(`~/scratch/matte-wp-m3/size/probe.log`). Their mattes are wrong (dark parts near the dark key), but their
transparent area is the backdrop and bars, as on a keyed clip. Compared with the same frames baked opaque
(`per_clip: Opaque`, same binary), with `main`'s committed atlas, and with the keyed alpha over the opaque bake's
colours (no canonical transparency, written by ImageMagick). Bytes as written by the baker (`nc`: ImageMagick).

| Atlas | `main` | Opaque, new decode | Keyed | Keyed alpha, opaque colours (`nc`) | α = 0 share |
|---|---:|---:|---:|---:|---:|
| `brood_mite` | 4,348,275 | 4,617,845 | 3,386,118 | 4,471,695 | 0.827 |
| `repair_shuttle` | 4,777,328 | 4,858,974 | 3,829,599 | 4,590,557 | 0.862 |
| `capacitor_dome` | 5,275,437 | 5,233,478 | 4,392,781 | 5,219,277 | 0.817 |
| `covert_ops_nexus_dome` | 4,350,295 | 4,435,540 | 4,014,141 | 4,291,152 | 0.782 |
| `flak_array_dome` | 4,594,946 | 4,672,179 | 3,427,676 | 4,434,382 | 0.842 |
| `jet_jumper` | 4,470,571 | 4,532,113 | 3,796,907 | 4,480,284 | 0.871 |
| `orbital_relay_dome` | 4,779,691 | 5,010,592 | 4,226,484 | 4,913,446 | 0.818 |
| **Sum** | **32.60 MB** | **33.36 MB** | **27.07 MB** | **32.40 MB** | |

Re-encoded alike by ImageMagick (`png:compression-level=9`), keyed is 0.76 to 0.92 of opaque and `nc` 1.04 to
1.05 (an alpha channel without canonical colours costs bytes). A keyed atlas is about 0.81 of the same frames opaque and 0.83 of `main`'s; without canonical
transparency it would be 0.97, so canonical `(0, 0, 0, 0)` is most of the saving. The share of α = 0 pixels (0.78
to 0.87, bars included) overstates a correct matte's, since these mattes are partly hollow; a correct keyed atlas is
expected between the two columns. A full re-bake of the 39 atlases at this ratio is about 195 MB, within S-5's
300 MB.

## WP-M2b: edge refinement (2026-11-30, branch `matte-wp-m2b`) — stopped by S-10 and S-11

Amendment 2 as specified was implemented (`matte/rim.rs`, `matte/rim/fit.rs`, `refine.rs`,
`MATTE_ALGORITHM_VERSION` 3, `foreground_radius_px: 6`, `rim_fit_margin: 0.02`). Several tests the amendment
names fail with the method as specified, so the package stops (S-10, S-11); no constant or bound was changed.
Raw logs: `~/scratch/matte-wp-m2b/red_*.log`, `after_all.log`.

### Red first (version 2, commit `6665a7e2`)

| Test | Library path | Bake path (lossless 4:2:0, letterboxed identity) |
|---|---|---|
| E-1 rim pixels over `κ_t + 0.01` | 540 of 3,790, worst 0.2395 | 872 of 3,812, worst 0.2350 |
| E-2 over ground: mean / p99 | 0.0168 / 0.1983 | 0.0353 / 0.2141 |
| E-2 over black: mean / p99 | 0.0250 / 0.3464 | 0.0715 / 0.6267 |
| E-3 red: failing px, κ loss, chroma ratio | 0 of 287, 0.0000, 1.000 | 0 of 287, 0.0058, 0.958 |
| E-3 violet | 0 of 283, 0.0000, 0.940 | 4 of 283, 0.0158, 0.874 |

WP-M3's synthetic fixture on version 2: T-2 1.0000, T-3 (eroded) 0 px, T-4 (restated) 0+0 px, T-5 worst mean
0.0078, least interior α 255, T-6 0, T-7 0, **T-11 worst excess 0.2477, 43,236 px over, 19 px unbounded**. E-1 and
E-2 fail on version 2 as S-9 requires.

### Version 3 (after)

| Test | Library path | Bake path |
|---|---|---|
| E-1 | 2 of 3,790 over, worst 0.0809 at (222, 197) — **fails** | 20 of 3,812, worst 0.0692 — **fails** |
| E-2 over ground: mean / p99 | 0.0005 / 0.0114 — passes | 0.0077 / **0.0676** — fails p99 |
| E-2 over black: mean / p99 | 0.0023 / **0.0358** — fails the library bound `t₀ + rim_fit_margin` = 0.030 (passes 0.04) | **0.0322 / 0.6025** — fails |
| E-3 red | 0 of 287 (loss 0.0007, ratio 0.990) | 0 of 287 (0.0058, 0.958) |
| E-3 violet | 0 of 283 (0.0011, 0.982) | **4 of 283** (loss 0.0219, ratio 0.862) — fails |
| E-4 (bake) | — | rim fitted 2,689 / unfitted 160 / no donor 0; away from antenna and plate junction 2,468 / 70 / 0, fitted share 0.9724 — passes |

WP-M3's fixture (sheet summary): T-2 0.9977 (passes), **T-3 47 px**, **T-4 0+47 px (second part)**, T-5 worst mean
**0.0029** (below 0.0078) but **least interior α 135**, T-6 0, **T-7 46 of 3,405,602 steady px**, **T-11 worst
0.2049, 10,511 px over**, 18 unbounded; rim fitted 65,034 / unfitted 5,205 / no donor 0; coverage 157/157. The
T-3, T-4, T-5-minimum and T-7 failures are in frames 13 and 14, the seam cross-fade frames: a cross-fade blends
the moved unit over frame 0, so its ghost edges are genuine unit-key mixes that the refinement lowers as fitted
rim pixels inside the reference interior (S-11).

Unit tests: U-9, U-10 and the spec tests pass. **U-8** fails only for the dark foreground `#101010` at fractions
0.05 to 0.25: α within 0.5 step everywhere, colour off by 3 to 6 levels (8-bit rounding of the observed colour
magnified by `255/α`). **U-3** (encoded) fails clause (4) for three mixes (`#C8C8C8` at 0.10, the near-separation
colour at 0.20 and 0.25): near the key the ramp alpha (3, 4, 15) lies below the encoded mix fraction, so the
encoded unmix clamps. **U-7** (a WP-M2 test the amendment does not restate) fails its red-pixel clause: a single
`#FF4500` pixel on a grey body's rim has only grey donors, so the A2.5 despill limits it to grey's κ
(stored `(198, 131, 0)`).

### Findings

1. **4:2:0 chroma bleed widens the fringe beyond depth 1.** On the bake path, backdrop pixels next to a part keep the
   key's luma but lose chroma; they lie on no key-donor line, are 2 px or more deep, and so are themselves donors
   (pulse_bot hole edge: observed `(199, 34, 140)`, stored `(169, 54, 125)` α 171, fitted). This causes most T-11
   failures, E-2 bake over black (light halo along the antenna and the plate, worst 0.60) and the antenna having
   donors (no-donor count 0 on the bake path).
2. **The cross-fade breaks A2.6's argument** that a lowered rim pixel cannot reach the reference interior.
3. **The reference matte misreads violet `(143, 0, 255)`** as backdrop (`min(R, B) − G` = 143 against the key's
   170 gives α_ref 0.16), so the edge fixture's T-6 reports 365 px "backdrop kept" per frame on both versions
   (S-7's territory; T-2 to T-8 are asserted on WP-M3's fixture only).
4. Visually (sheets below), the magenta rim is gone over the ground on both fixtures.

### Seam repair verify

`the_cross_fade_of_identical_frames_is_the_identity`: blending identical frames returns them byte for byte for every
byte value and every allowed length; the static clip's kept frames are all equal (centre-crop bake with scale lock
and a 2-frame cross-fade, scale 0 ‰). Verified.

### Contact sheets (scratch, not committed)

Before: `~/scratch/matte-wp-m2b/before/{synthetic,edge}/sheet/`; after: `~/scratch/matte-wp-m2b/after/{synthetic,edge}/sheet/`.

## WP-M2b continued under Amendment 3 (2026-11-30, branch `matte-wp-m2b`) — stopped by S-13

A3.10 was built on the branch (keyed-then-cross-faded seams with D-1 tables, `n_Y` and the decode's luma weights,
the chroma-reach rule with the `Bleed` case, fitted alpha replacing `α₆`, the gamut floor, the reference's gamut
term, `matte_check` on re-keyed source frames with T-12, the sheet's `Bleed` marking). Asserted A3 tests still fail
(U-7, U-8, T-7, T-11), so the package stops on S-13. No constant, bound, `r_c` or `n_Y` floor was changed.
Logs: `~/scratch/matte-wp-m2b/red_a3_on_815d2ffb.log`, `after_a3.log`, `asset_baker_all_a3.log`.

### Red first against `815d2ffb` (commit `18b19443`)

| Test | Library | Bake |
|---|---|---|
| E-1 strict / donor bound (px over, worst) | 0 / 0 (0.0077 / 0.0068) | 3 of 3,137 strict (0.0497, reported); donor 0 (0.0090) |
| E-2 ground restated mean / p99 | 0.0004 / 0.0111 | 0.0053 / 0.0669 (raw p99 0.0676) |
| E-2 black restated mean / p99 | 0.0024 / **0.0587** (> 0.030) | **0.0303** (> 0.01) / 0.6025 (raw 0.6025) |
| E-3 red / violet failing | 0 / 0 | 0 / 0 |
| **E-5** backdrop px kept | 0 | **317** |

**T-12:** frames 13 and 14 of WP-M3's fixture differ from the keyed cross-fade of the keyed source frames by
5,448 and 4,607 px. T-2..T-8 on the edge fixture fail (T-6 365 px per frame, T-11). U-7 fails (the lone red pixel
is stored `(198, 131, 0)`). U-8 fails (ring pixels left transparent by `min(α₆, α_fit)`). U-3 clause (4) fails. E-5
bake and T-12 fail there, as A3.10 requires.

### Version 3 with Amendment 3 (after; A3.9's prototype predictions beside them)

| Test | Library (predicted) | Bake (predicted) |
|---|---|---|
| E-1 strict | 0 of 3,104 (2 px, both in junction windows) | 3 of 3,124, worst 0.0497, reported (17) |
| E-1 donor bound | 0 of 668 (worst 0.0068) | 0 of 674 (worst 0.0090) |
| E-2 ground restated mean / p99 | 0.0003 / 0.0058 (0.0003 / 0.0059) | 0.0040 / 0.0528 (0.0037 / 0.0479) |
| E-2 black restated mean / p99 | 0.0020 / 0.0098 (0.0021 / 0.0102) | 0.0064 / 0.0896 (0.0059 / 0.0933) |
| E-2 raw p99 ground / black (bake: no regression on 0.2141 / 0.6267) | 0.0087 / 0.0642 | 0.0564 / 0.1343 |
| E-3 red / violet failing | 0 / 0 | 0 / 0 (violet κ loss 0.0100, chroma ratio 0.963) |
| E-4 (bake) | — | fitted 2,405, unfitted 102, no donor 0, bleed 342; away from antenna and plate junction fitted share 0.9748 |
| E-5 | 0 (0) | 0 (0) |

All E bounds pass. T-12 passes on WP-M3's fixture (the atlas equals the keyed cross-fade of the re-keyed source
frames). The verify of A2.8 still holds.

**T-2 to T-8 and T-11 (S-13):**
- WP-M3's fixture: T-2 1.0000, T-3 0, T-4 0+0, T-5 worst mean 0.0010 and least interior α 255, T-6 0. **T-7: 45 of
  3,427,714 steady px.** **T-11: 7,248 px over, worst 0.1750**, 0 unbounded. Rim fitted 53,289 / unfitted 4,078 /
  no donor 0 / bleed 12,282.
- Edge fixture: T-2 1.0000, T-3 0, T-4 0+0, T-5 0.0003 / 255, T-6 0 (violet fixed), T-7 0. **T-11: 350 px over,
  worst 0.0520**, 602 unbounded. Rim fitted 16,835 / unfitted 714 / no donor 0 / bleed 2,394.

**Unit tests:** U-3 (with the floor), U-9 (restated), U-10, U-11, U-12, the spec, reference (violet) and
measure tests pass. **U-7 (b):** the lone `#FF4500` pixel is stored `(198, 131, 0)`, κ 0.0158 against grey's 0.0000:
the donor clamp removes the excess in OKLab, and `srgb_from_oklab`'s gamut clamp puts 0.016 back. **U-8:**
- the gamut floor, computed on the rounded observed colour, raises α 1.25 to 1.5 steps above the true fraction
  (`#0090FF`-like blue at 0.1 to 0.9, near-separation at 0.45 to 0.55, `(255, 160, 0)` at 0.85);
- the colour is 2 > 1.66 levels off for violet `(130, 20, 200)` at 0.5;
- blue and violet ring mixes at 0.05 are `Bleed` (their luma lies within `n_Y` of the key's next to a luma edge:
  the iso-luminant cost of A3.3);
- grey `#C8C8C8` at 0.05 (true 12.75 steps) and the near-separation colour at 0.15 (true 38.25 steps, snap 26.8)
  have `α₆ = 0`, so they are not rim pixels and stay transparent above the snap.

### Causes of the S-13 failures

1. **T-7.** All 45 pixels are fitted or unfitted rim pixels whose observed colour is identical in two frames (for
   example `(176, 110, 146)`: α 200, then 255). Their donor set moves with the unit, so the fitted alpha changes.
   A2.6's argument that "donor changes come with colour changes of the pixel itself" fails on a moving clip. The
   bound is 1 step here because this synthetic clip's noise `n` is 0.
2. **T-11.** The WP-M3 fixture is centre-cropped (`r_c` 2). Its worst pixels sit on the hole's edge: pixels like
   `(181, 67, 138)` mix grey and key in luma (13 levels above the key's), so they are no bleed candidates. They lie
   at depth ≥ 2 and serve as their own donors, keeping key-ward chroma. On the edge fixture, 350 rim pixels exceed
   their reference-interior bound by up to 0.052. This is A3.8's residual: chroma bleed that luma cannot prove.
3. **U-8 and U-7.** See the unit-test list above. All are 8-bit or gamut quantisation effects, or pixels the
   ramp calls backdrop (`α₆ = 0`), which A3.4 does not reach.

### Sheets

Before Amendment 3 (Amendment 2 as built): `~/scratch/matte-wp-m2b/after/{synthetic,edge}/sheet/`. After
Amendment 3: `~/scratch/matte-wp-m2b/after-a3/{synthetic,edge}/sheet/`, with `Bleed` pixels orange on the alpha tile.
Over ground, black and the checkerboard the edge fixture shows no magenta and no halo.

## WP-M2b final: full refinement on, four tests reported (Q0158 (a), Amendment 5)

The owner answered Q0158 with (a): turn the full refinement on. Plan Amendment 5 restates T-7, T-11, U-7 (b) and
the failing clauses of U-8 as **reported measurements**. Each still runs and prints its figure and its bound, but
none fails the build. Every other test of Amendments 2 and 3 stays asserted, and no constant or bound changed.

**Final reported figures** (the algorithm is unchanged since `ac518b9e`; log `~/scratch/matte-wp-m2b/after_a5.log`):

| Test | Bound held to | WP-M3 fixture | Edge fixture |
|---|---|---|---|
| T-7 | `n/(t₁ − t₀)·255 + 1` = 1.00 step | 45 of 3,427,714 steady px over | 0 of 884,736 |
| T-11 | `κ ≤ λ_ref + 0.01` | 7,248 px over, worst 0.1750, 0 unbounded | 350 px over, worst 0.0520, 602 unbounded |

| Unit test | Bound | Figure |
|---|---|---|
| U-7 (b) | `κ ≤ κ(grey) + 0.01` = 0.0100 | 0.0158, lone pixel stored `(198, 131, 0)` |
| U-8 alpha | ≤ 1 step | 540 px over, worst 1.5 steps (gamut floor) |
| U-8 colour | `(½·255 + |F − K|)/α + ½` | 60 px over (violet at 0.5: 2 > 1.66 levels) |
| U-8 fitted | every rim pixel fitted | 120 px `Bleed` (blue and violet at 0.05) |
| U-8 off rim | α within 1 step above the snap | 120 px with `α₆ = 0` above the snap (grey at 0.05, near-separation at 0.15) |

**Every asserted test passes:**
- the edge fixture's E-1 to E-5, with the figures of the Amendment 3 section above;
- T-2 to T-6, T-8 and T-12 on both fixtures;
- U-3, U-7 (a) and (c), U-8's snap clauses, U-9 to U-12;
- all other `asset_baker` targets.

Contact sheets (scratch, not committed):
- After: `~/scratch/matte-wp-m2b/after-a5/sheet/` (WP-M3's fixture) and `~/scratch/matte-wp-m2b/after-a5/edge/sheet/`.
- Before: `~/scratch/matte-wp-m2b/before/` (version 2) and `~/scratch/matte-wp-m2b/after/` (Amendment 2 as built).

The summaries mark the reported findings as "pass; reported (Amendment 5)".

## WP-M7: enclosed key pockets keyed by evidence, not by size (Amendment 7, 2026-12-04, branch `matte-m7`)

### Red first against version 3 (commit `cc04ea53`)

| Test | Version 3 |
|---|---|
| U-5 restated | the 1×1 pure-key region (and every region below 64 px) is `ForcedOpaque` |
| U-13 ring fixture | refused: R-4, 104 of 836 silhouette pixels, largest blob 45 px |
| U-14 (c) textured key region | keyed (a 400 px region with the key as its median was a hole) |
| U-15 (b) seven noisy interior pixels | keyed (hole by its median) |
| E-6 six-legged fixture through the bake | refused: R-4 at frame 0, 179 of 6,966 silhouette pixels, largest blob 52 px |

U-14 (a), (b) and (d), U-15 (a) and T-13 passed on version 3, as A7.4 expects.

### Version 4 (after)

- Every A7.4 test passes. E-6: T-2 1.0000, T-3 to T-6 0 px, T-7 84 of 2,007,749 steady px reported, T-11
  reported; every reference-hole pixel 2 px or more from the unit is α 0 in the atlas, about 70 such pixels per
  frame; `matte-sheet` exits zero.
- **Unchanged outputs (S-15 did not fire).** With `MATTE_V2_KEEP_DIR`, the WP-M3 synthetic atlas
  (`pulse_bot.png`, SHA-256 `b46310c1…3567`) and the edge fixture's bake (`welder_drone.png`, `7c276dff…0726`)
  are byte-identical on versions 3 and 4, as are their manifests. Their records differ only in `spec_sha256`
  (`dd7c58bd…5e4e` on version 3, `0ecd0354…3c5e` on version 4).
- **T-13.** The reference class planes hash to `7101b11f…e346` (WP-M3's 16 synthetic frames) and `bc3e4d39…ae04`
  (the edge fixture) on both versions. The frames are reduced by the decode's own area scaler, not taken from the
  H.264 encode, so the hashes do not depend on the host's FFmpeg.
- **T-1 (S-17 did not fire).** All 23 clips are refused by the same rule on both versions: R-1 under the house key,
  and R-2 or R-4 under their own dark keys. Only `brood_mite`'s R-4 numbers move (recorded, not asserted):

  | Clip | Version 3: ambiguous / silhouette, largest blob | Version 4 |
  |---|---|---|
  | `brood_mite_idle` | 6,202 / 37,911, 2,568 px | 6,039 / 37,911, 2,563 px |
  | `brood_mite_walk` | 6,498 / 38,800, 3,329 px | 6,156 / 38,800, 3,213 px |
  | `brood_mite_attack` | 7,652 / 39,827, 2,553 px | 6,942 / 39,827, 1,661 px |

### A7.6's four checks (identical before and after)

1. `git diff` of `assets/textures/` and `assets/videos/` against `matte-a7`: empty.
2. `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: "34 of 34 verified" on both versions; the
   printed report and the JSON report are byte-identical.
3. The survey of `t2_to_t8_hold_on_every_keyed_shipped_state_and_every_other_state_is_listed_and_opaque`: the same
   95 lines ("skipped by data for 95 of 95 states", "run on 0 keyed states").
4. `rebake --changed-only`: the command has no `--dry-run`, so it was run per atlas
   (`--atlas <name> --output-dir ~/scratch/matte-m7-out/<version>/rebake-out`), keeping each reason line and the
   refusal that ends it. The two transcripts are byte-identical (SHA-256 `c3663ae1…6b02`): 92 "matte changed"
   reasons and `pulse_bot`'s two "seam repair changed" reasons, then R-1 `KeyMismatch` for 35 atlases. The one
   per-clip `Opaque` atlas, `burrow_scorpion-burrowed`, re-bakes into the scratch directory.

Transcripts: `~/scratch/matte-m7-out/v3/` and `~/scratch/matte-m7-out/v4/` (scratch, not committed).
