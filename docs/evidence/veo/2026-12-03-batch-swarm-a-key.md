# Veo: the key-backdrop experiment A1.5 on `nectar_worker` (2026-12-03): bar P passed, bar C failed on R-4

Evidence for the paid experiment of plan [`2026-12-03-swarm-media`](../../plans/2026-12-03-swarm-media.md)
Amendment 1, A1.5 (owner answer [Q0173](../../questions/closed/0173-swarm-media-for-creep-play.md) (a)), run on
2026-12-03 (UTC) from branch `veo-exp` (cut from `veo-k0` `36ab719f`, which holds WP-K0 and `main`). It follows the
stopped WP1 batch ([evidence](2026-12-03-batch-swarm-a.md)), whose three text-to-video seeds on style generation g1
drew a dim mauve studio sweep 0.19 to 0.32 OKLab from the key.

**Result: the experiment failed bar C, so stop rule K-S1 fired and all Swarm spending is stopped.** The g2 style
generation and the image-model pin fixed the backdrop itself: both pins and the pinned Idle measure 0.037 to 0.046
OKLab from `#FF00AA` (limit 0.08) with a border p99 of 0.008 to 0.013 (limit 0.035), with no floor, shadow, gradient
or vignette, and the pinned clip did not push in (growth −0.50 %). But the scratch bake refused the Idle under **R-4
`KeyInUnit`** at frame 0: small pockets of backdrop enclosed between the ant's thin legs and its body are too small to
become holes (`hole_min_px` 64) and too close to the key to be unit (`separation_min` 0.09), 169 of 30,644 silhouette
pixels (limit share 0.001), largest blob 66 px (limit 64). A1.6 names a C-1 failure as a stop. Nothing is installed
or baked into `assets/`; the Swarm rows stay locked (`CardLock::NoMedia`, truthful). The orchestrator files Q0174.

## Scope and rules

A1.5 exactly as written, on `nectar_worker` (Idle only), at most $1.02: E1 at most two pins from the image model
(`generate-pin`, $0.11 each), E1′ one text-to-video seed only if both pins fail bar P, E2 one Idle pinned at both
ends. g2 tried once (K-S2); no threshold, `per_clip` entry, pin or clip edited (K-S3); audio on.

## Preflight and budget

- `git fetch origin`. The tree's ledger (1,614 lines) is `swarm-media`'s and `veo-key-plan`'s, byte for byte; no
  local or remote branch has more lines (`origin/main` and `origin/veo-media-requests` have 1,599, a prefix).
  `origin/veo-media-requests` (`fe58874c`) holds no hand-in for `nectar_worker`.
- `veo-preflight --credentials-dir <main checkout>`: Vertex AI Express, `veo-3.1-fast-generate-001`, HTTP 404,
  "Model visible: no" (Q0042's known result).
- `generate-pin --dry-run` before the first request: **$129.65 spent of $230.00, $100.35 remaining**; the composed
  pin prompt is 833 characters on g2. Start rule: 23000 − 12965 − 800 (holds for Q0144 and the tumor) = 9235 ≥ 400.
  `nectar_worker`'s row had $3.60 left.
- `effect-image-preflight --model gemini-nano-banana-2.1` (free `countTokens`): **`global` HTTP 200, callable;
  `us-central1` HTTP 404, not callable.** See request 1 below.

## Requests

Logs: `~/scratch/swarm-media/veo-logs/nectar_worker-pin-0{1,2,3}.log`, `nectar_worker-02.log`. No key-like string in
any log or new ledger line.

| # | Step | Request (ledger) | Seed | Ledger cost | Result |
|---|---|---|---|---:|---|
| 1 | E1 | `generate-pin`, `20261203T231726Z-268827/1`, location `us-central1` (the tool's default) | 1 | $0.11 | `image_request_failed`: HTTP 404, the model is not served at `us-central1` for this project. No image. The tool records any non-quota failure as paid (A1.4 invariant); Google does not bill a 404, so the real cost is $0. |
| 2 | E1 | `generate-pin`, `20261203T231802Z-314186/1`, `--location global` (where the effect rounds ran the same model) | 1 | $0.11 | 1376×768 PNG, SHA-256 `5f5994ce…`; fails P-4 by a hair (below) |
| 3 | E1 | `generate-pin`, `20261203T231956Z-342940/1`, `--location global` | 2 | $0.11 | 1376×768 PNG, SHA-256 `a093636c…`; **passes bar P**, installed as the pin |
| 4 | E2 | `generate-veo --states idle --max-generations 1`, `20261203T232032Z-347102/1`, operation `4109f88c`, `image` and `lastFrame` = the pin, g2 | none | $0.40 | 96 frames, 1280×720, H.264 with an AAC track; SHA-256 `83e74f09…`; **fails bar C-1** (R-4); `rejected_in_review` |

E1′ was not run (a pin passed). **Spent by the experiment: $0.73 in the ledger** (3 image starts × $0.11 + 1 Veo
generation × $0.40), of which $0.11 is the 404 that generated nothing. The tool after the last run: **$130.38 spent of
$230.00, $99.62 remaining.** `nectar_worker`'s row: $2.87 left; holds of $4.00 for Q0144 and the tumor untouched.

The location was not an edit to make anything pass: the tool exposes `--location us-central1 | global`, the module
documents `global` for the newest image models, and every earlier paid request of this model
(`docs/evidence/effects/review/texture_review.md`, rounds 2 to 5) used `global`. The free preflight above confirms it.
The prompt, seed rule and everything else were unchanged. A follow-up for WP-K0's tool: `generate-pin`'s default
location should be `global` (or the run should preflight first), so a 404 is not charged.

## Bar P (the pins)

`key-check --still` measures the native frame's border band; margins were measured on the subject's bounding box at
the matte's alpha-ramp end (`d ≥ t₁`, t₁ = noise + `soft_width` 0.05, OKLab to the measured key), by a scratch script,
in fractions of the frame height.

| Pin | Measured key | P-1 distance (≤ 0.08) | P-2 border p99 (≤ 0.035) | P-3 by eye | P-4 free margin (≥ 5 %) L / R / T / B | Verdict |
|---|---|---:|---:|---|---|---|
| seed 1, original 1376×768 | `#FD1392` | 0.0375 PASS | 0.0127 PASS | flat fill, no floor, shadow, reflection, gradient or vignette | 29.7 / 34.8 / 5.6 / **4.95** % | **fail P-4** (the front-left leg tip; 38 free rows where 5 % is 38.4) |
| seed 1, as installed 1280×720 (cover crop) | `#FD1392` | 0.0374 PASS | 0.0114 PASS | as above | 29.0 / 34.0 / 5.6 / **4.86** % | fail P-4 (35 free rows of 720; R-3's band is 36) |
| seed 2, original 1376×768 | `#FD068D` | 0.0433 PASS | 0.0119 PASS | flat fill, no floor, shadow, reflection, gradient or vignette | 33.9 / 36.5 / 8.2 / 7.2 % | **PASS** |
| seed 2, as installed 1280×720 | `#FD068D` | 0.0431 PASS | 0.0102 PASS | as above | 33.3 / 35.7 / 8.2 / 7.1 % | PASS |

Seed 1 was first installed (`pin_installed` at 23:19:38Z) before its cover-cropped margin was measured; measured, it
failed P-4 strictly, so E1's second image was taken and seed 2 replaced it (`install-pin --replace`, 23:20:25Z).

Both designs match the look (H-8): a dark iridescent green ant, a big head with broad curved mandibles, two short
amber-tipped antennae, an opaque amber nectar sac, six legs, three-quarter view toward the lower right. No pink, rose
or magenta on the unit, and no cyan part: the chitin has a teal iridescent sheen (the look asks for "iridescent
green"), not a cyan pod or glow; seed 2 shows less of it than seed 1. Sheets:
[`nectar_worker_pin_g2_seed1_20261203T231802Z-314186.jpg`](review/nectar_worker_pin_g2_seed1_20261203T231802Z-314186.jpg),
[`nectar_worker_pin_g2_seed2_20261203T231956Z-342940.jpg`](review/nectar_worker_pin_g2_seed2_20261203T231956Z-342940.jpg).
Seed 2's untouched original is kept as [`pins/nectar_worker_idle.original.png`](pins/nectar_worker_idle.original.png)
(SHA-256 `a093636c…`, as `install-pin` wrote it); seed 1's original is at
`~/scratch/swarm-media/pins/nectar_worker/20261203T231802Z-314186-1.pin.png`.

Bar P has no R-4 item; the pin carries the same enclosed pockets that later failed C-1 (below).

## Bar C (the pinned Idle, operation `4109f88c`)

| Item | Figure | Limit | Verdict |
|---|---|---|---|
| C-1 scratch bake (`bake-unit-videos --unit nectar_worker --idle … --output-dir ~/scratch/swarm-media/k-exp/textures --videos-dir ~/scratch/swarm-media/k-exp/videos`) | **R-4 `KeyInUnit` at frame 0: 169 of 30,644 silhouette pixels between the ramp start and `separation_min`; largest connected blob 66 px** | share 0.001; blob 64 px | **FAIL** |
| C-2 `key-check --clip` (96 frames) | key `#FE058C`, distance **0.0455**; border p99 **0.0077**; largest per-frame drift of the border median **0.0022** (frame 88) | 0.08; 0.035; the clip's noise 0.0077 | PASS |
| C-3 `loop-check` (pin, letterbox, 15 fps, 8 frames) | growth **−0.50 %** (frame 5); wrap raw 0.9613, repaired **0.9923** against step 0.8656; start fidelity 0.9947 | \|growth\| ≤ 2 %; wrap ≥ step − 0.03; fidelity ≥ 0.90 | PASS (the tool's overall verdict is FAIL on the worst inner step, 0.7965 at step 2→3, which is the soft criterion S-a about the ant's motion) |
| C-4 by eye (review sheets, every 16th frame) | flat key in every frame; no floor, shadow, reflection or light shaft; no cyan part; the head turns slightly and the antenna and eye glows pulse | | PASS |
| H-7 sound | AAC track present | | PASS |

What R-4 found: a scratch reconstruction (OKLab at the bake's 512-wide scale, not the matte's code) marks the
pixels within 0.09 of the key that are not connected to the frame border: the pockets of backdrop enclosed between
the left legs, the thorax and the sac, and behind the thorax. It finds 140 to 175 such pixels in frames 0, 24, 48, 72
and 95 and 174 in the pin, so the refusal is a property of the pose, not of one frame. They are key-coloured pockets
too small to be cut as holes (`hole_min_px` 64), so the matte must keep them opaque, which R-4 refuses: they would be
drawn as pink specks inside the unit. Sheet with the pockets marked (yellow near-key, cyan pure key):
[`nectar_worker_idle_4109f88c_r4_pockets_frame0.jpg`](review/nectar_worker_idle_4109f88c_r4_pockets_frame0.jpg).

Sheets: [`nectar_worker_idle_4109f88c.png`](review/nectar_worker_idle_4109f88c.png),
[`…_framed.png`](review/nectar_worker_idle_4109f88c_framed.png),
[`…_repaired.png`](review/nectar_worker_idle_4109f88c_repaired.png),
[`…_seam.png`](review/nectar_worker_idle_4109f88c_seam.png),
[`…_every16.jpg`](review/nectar_worker_idle_4109f88c_every16.jpg). Full-size sheets are in
`~/scratch/swarm-media/review/`; the clip is at
`~/scratch/swarm-media/veo-clips/nectar_worker/idle/4109f88c-8e69-46ad-8240-9fc8aa261c1a.mp4`. No `matte-sheet` was
made: the bake wrote no atlas.

## Verdict and what follows

- **Bar P: PASS** (seed 2; seed 1 failed P-4 by 0.05 % of the frame height).
- **Bar C: FAIL on C-1** (R-4); C-2, C-3 and C-4 pass.
- **K-S1 fires:** no further request on any Swarm row. The installed pin was removed from `assets/ai_keyframes/`;
  nothing was installed in `assets/videos/` or baked into `assets/textures/`; `required_set.ron` is unchanged. The
  ledger keeps every line, including the two `pin_installed` lines and the clip's `rejected_in_review` line with
  the figures above.
- **What the result says, for Q0174.** The backdrop problem that stopped WP1 is solved by g2 and a pin from the image
  model: the measured key, uniformity, drift and camera all pass with margin. The remaining refusal is not about
  the backdrop's colour but about the key showing through small gaps of a thin-legged subject, which matte v2
  refuses by design (R-4, D-6). A Swarm-only blue key (Q0174 (b)) would leave the same enclosed pockets and the same
  refusal, so the question's options and the draft's line of figures should be reread with this in mind. That is
  the orchestrator's and the owner's call; nothing was tuned or excepted here (K-S3).

## Files and checks

- Ledger: 13 new lines (3 `image_request_started`, 1 `image_request_failed`, 2 `image_downloaded`,
  2 `pin_installed`, `request_started`, `operation_named`, `operation_done`, `downloaded`, `rejected_in_review`).
- `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: "34 of 34 verified".
- `cargo test -p asset_baker`: every target green (28 test binaries, 0 failed), including `ledger_tests`'
  `the_committed_ledger_carries_every_style_generation_it_names` over the new lines.

## The free re-bake under matte v4 (matte plan A7.7, 2026-12-04): refused, S-16

Run on branch `swarm-media-2` from `main` `db0a8815`, which holds WP-K0, WP-M7 (`MATTE_ALGORITHM_VERSION` 4) and
WP-K1. Nothing was spent and no request was made. Q0174 is unanswered, so its default (a) applied: resume only if this
re-bake passes.

**Result: the re-bake refused the clip under R-4 `KeyInUnit`, so matte stop rule S-16 fires.** Spending stays
stopped (Swarm plan A2.1). The clip stays `rejected_in_review`, and no `rejection_withdrawn` line was written. The pin
was not re-installed, and nothing under `assets/` or in the ledger changed. No threshold, limit, `per_clip` entry or
clip was touched (K-S3).

### Steps

1. The clip `~/scratch/swarm-media/veo-clips/nectar_worker/idle/4109f88c-8e69-46ad-8240-9fc8aa261c1a.mp4` was copied
   to a fresh `~/scratch/swarm-media/k-exp-a7/videos/nectar_worker_idle.mp4`. Its SHA-256 is `83e74f09…c2eb84`, the
   same bytes as the experiment's clip.
2. Bar C-1: `bake-unit-videos --unit nectar_worker --idle <copy> --output-dir ~/scratch/swarm-media/k-exp-a7/textures
   --videos-dir ~/scratch/swarm-media/k-exp-a7/videos --ledger docs/evidence/veo/ledger.jsonl`, release build of
   `db0a8815`. `--ledger` is required: without it the bake stops before decoding ("no `downloaded` … line; its
   provenance is unknown"). It only names the clip's origin and does not affect the matte.
   - The bake kept 32 frames, evenly sampled from the 59-frame loop at 15 fps (letterbox, feather 30 ‰, seam repair
     scale lock and 2 cross-fade frames).
   - **The bake refused the clip:** "R-4 KeyInUnit: frame 5, 85 of 30551 silhouette pixels lie between the ramp
     start and separation_min away from the background (limit share 0.001), the largest connected blob 73 px (limit
     64)". Log: `~/scratch/swarm-media/k-exp-a7/bake.log`.
3. `matte-sheet` was not run because the refused bake wrote no atlas, so there was nothing to key into a sheet. The
   T-2 to T-7 figures therefore do not exist.

### Figures for every kept frame

The bake stops at its first refusal. To get the figures A7.7 step 4 asks for, a scratch diagnostic (not committed,
`~/scratch/swarm-media/k-exp-a7/diag/`) ran through every kept frame. It made the same decode call
(`decode_repaired_source` with the bake's frame spec, budget and seam) and the same `measure_key` and `frame_alpha`
calls as the bake, and carried on past each refusal.
- For a refused frame it called `frame_alpha` a second time with R-4's limits lifted, only to read the pixel
  classes. It then recounted R-4 with the real limits and definition (2 px clearance, 8-connected blobs).
- On frame 5 the recount equals the bake's refusal exactly (85 of 30,551, blob 73).
- Output: `~/scratch/swarm-media/k-exp-a7/diag/per_frame_1state.txt` and the marked frames in `out1/`.

Measured key `#FE058C`, noise 0.0062, so t₀ = 0.0100 (the floor) and t₁ = 0.0600.

| Kept frames | R-4 count / silhouette | Share (limit 0.001) | Largest blob (limit 64) | Hole px | Verdict |
|---|---|---:|---:|---:|---|
| 0, 1, 9, 24, 30, 31 | 0 | 0 | 0 | 143–154 | pass |
| 8, 15 | 1 | 0.00003 | 1 | 129–142 | pass |
| 2, 3, 4, 6, 7, 10, 11, 13, 14, 16–23, 25–29 | 6–24 | 0.00020–0.00079 | 6–24 | 92–151 | pass |
| **5** | **85 / 30,551** | **0.00278** | **73** | 65 | **refused** |
| **12** | **38 / 30,665** | **0.00124** | 28 | 103 | **refused** |

Under matte v3, frame 0 was refused with 169 px and a 66-px blob. Under v4, 30 of the 32 kept frames pass R-4:
their leg pockets become holes (92 to 154 px per frame), and the small slivers that stay forced opaque are within
the limits. Frames 5 and 12 are refused.

**What refuses, and by how much** (sheet
[`nectar_worker_idle_4109f88c_a7_rebake_r4.jpg`](review/nectar_worker_idle_4109f88c_a7_rebake_r4.jpg): red marks
forced-opaque R-4 pixels, yellow marks unit pixels in band, cyan marks holes):

- **Frame 5.** A 69-px pocket of backdrop enclosed between a left leg and the thorax. By eye it is plain
  backdrop.
  - H-1 holds: its closest pixel is 0.0020 from the key.
  - Its interior C° (more than 2 px from the unit) is a single pixel at **0.0102**. The p99 of one pixel is that
    pixel, and 0.0102 > t₀ 0.0100, so **H-2 fails by 0.0002** and the pocket is forced opaque.
  - With 4 unit pixels in band beside it, the pocket forms the 73-px blob.
- **Frame 12.** A 22-px pocket between the same leg and the thorax. Its closest pixel is **0.0105**, so **H-1 fails
  by 0.0005**. Its interior is empty. The pocket is forced opaque, and 38 px over the silhouette exceeds the share
  limit.

Both refused pockets are the backdrop seen between the leg and the body, the same kind of region that A7 keys as a
hole in the other 30 frames. They miss t₀ by 0.0002 and 0.0005 OKLab. A7.3 compares both H-1 and H-2 with t₀, and
when the interior is a single pixel, the p99 of H-2 is that pixel's value.

These figures are for the orchestrator and Q0174. Under S-16 nothing is adjusted for this clip. In line with the
owner's standing preference, the next step is a regenerated clip, which needs Swarm spending to resume, so it waits
for the orchestrator and the owner.

### What did not run

A2.2 item 3 did not run: no `rejection_withdrawn`, no `install-pin --from-ledger 20261203T231956Z-342940/1`, and no
install or bake into `assets/`. WP1 Tier A (the rest of `nectar_worker`, `ancient_tree_dome` and `amber_pollen_dome`)
did not run either. No paid request was made. The GPU capture of plan §11 was not taken, because no keyed atlas
exists.

- Ledger: unchanged, 1,627 lines. `generate-veo --dry-run`: "$130.38 spent of $230.00, $99.62 remaining".
- `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: "34 of 34 verified".
