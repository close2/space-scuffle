# Q0254: May the siege mode's reframed start picture be the media pipeline's own copy of the tool's picture?

- **Asked:** 2026-12-19
- **Blocking:** no
- **Default until answered:** (b): the hand-in accepts the pipeline's copy when it has the tool's geometry, and the
  siege mode atlas ships from the delivered clips (plan `2026-12-17-mode-handin-v2`, WP4)

## Question

The crawler's siege mode (`railgun_crawler`, `siege_mode`) is the one mode whose clips start on a shrunk picture of
the unit (70 %, so the raised rails stay in frame). The plan (D-7) asked the media pipeline to make that picture with
this project's tool, `asset_baker reframe-mode-picture`, and to log it in its keyframe log; the hand-in refused the
enter and leave clips without that log line.

What was delivered (media commit `239df1a4`): the pipeline ran the tool on the **grey-flattened** Idle picture, and
that grey picture is what Flow received for the enter and leave clips. The transparent picture in
`raw/keyframes_g3/railgun_crawler-siege_mode_reframed_idle.png`, used as the clips' recorded start picture and as the
matting seed mask, is the pipeline's own copy made in Python with the tool's geometry, because the tool refuses the
transparent Idle picture itself (part of its border is half transparent). The keyframe log has only a note about it,
no line naming the tool, so a log line now would misstate where the file came from.

Measured on 2026-12-19: the pipeline's copy differs from what the tool computes of the transparent Idle picture by
0.025 of an 8-bit step on average, with no pixel's alpha off by more than 32 and nothing in the margin; a different
picture of the same unit (its siege keyframe) differs by 6.7 steps and 3.8 % of pixels.

Options:

- (a) The pipeline cleans the Idle picture's border, re-makes the reframed picture with the tool and logs it, and
  re-makes the siege keyframe, enter and leave clips and their plate sets if the picture changes. The siege atlas
  waits.
- **(b) (default, built):** the hand-in accepts an unlogged reframed picture when it has the tool's geometry: it is
  compared with the tool's own transparent reframe of the Idle picture (nothing in the margin, at most 0.25 step mean
  difference, at most 1 pixel in 1,000 with alpha off by more than 32). The picture's SHA-256 is recorded in each
  clip's ledger line and in the atlas's provenance record (`reframe.picture_sha256`, with its path in the media
  repository), and `verify-media` checks it at the pinned commit. A logged tool line is still accepted as before.
- (c) Something else.

Recommendation: (b). The clips were made from the tool's own grey picture; the recorded transparent copy matches the
tool's geometry to well under one step, and its bytes are pinned.

## Answer


(b) Agreed (2026-12-21): the hand-in accepts the pipeline's reframed picture when it has the tool's geometry; its SHA-256 is recorded and checked by `verify-media`.

## Resolution

2026-12-21. Option (b) is what branch `mode-handin-wp4` built (commits `07ba5e3d0`, `5a0da9f75`; on `main` through
`mode-handin-wp5c`'s merge `6b753254b`, batch landing `8555f74b6`), as recorded in plan
[`2026-12-17-mode-handin-v2`](../../plans/2026-12-17-mode-handin-v2.md) §12, WP4 "Row 1's reframed picture". Checked
against the code on `main`:

- the hand-in accepts an unlogged reframed Idle picture when it has the tool's geometry
  (`handin_media::check_reframe_origin`, which uses `framing::compare_transparent_reframe`: nothing in the margin, a
  mean premultiplied difference of at most 250 thousandths of a step, at most 1,000 ppm of pixels with alpha off by
  more than 32; the delivered copy measured 25 thousandths and 0 ppm, the siege keyframe 6,730 and 37,746 ppm);
- the picture's SHA-256 is in the enter and leave clips' ledger lines (`keyframe_sha256`, `last_frame_sha256`) and in
  the siege atlas's `ReframeRecord` (`picture_sha256` and `picture: raw/keyframes_g3/railgun_crawler-siege_mode_reframed_idle.png`),
  which `verify-media` checks at the pinned media commit;
- a logged tool line is still accepted as before;
- tests `framing`'s `a_twin_of_the_transparent_reframe_compares_equal_and_a_moved_one_does_not` and `handin_tests.rs`'s
  `an_unlogged_reframed_idle_keyframe_is_accepted_only_with_the_tools_geometry`.

The siege mode atlas ships from the delivered clips; nothing is left to do. Closed.
