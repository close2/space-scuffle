# Q0237: How much GPU memory may unit videos use, how many frames per clip, and where do the files live?

- **Asked:** 2026-12-16
- **Blocking:** no
- **Default until answered:** (a) a 2048 MiB budget, dropping damaged clips first, then resolution; (b) 24 frames
  per clip; (c) PNG masters and the new compressed files both in the game repository; (d) agents convert today's
  atlases to the compressed format and show you a comparison sheet before the client uses them. Agents build this
  (plan [`2026-12-16-flipbook-media-memory`](../../plans/2026-12-16-flipbook-media-memory.md), D-2, D-5, D-6).

## Question

You asked whether the game can check that there is enough GPU memory before loading the damaged videos, how other
games handle this, and whether 10 frames per clip can be improved. Short answers (plan §2, §3):

- **The game cannot reliably ask how much GPU memory is free.** The browser graphics standard (WebGPU) deliberately
  does not report it, our graphics library (wgpu) does not either, and where the operating system does report it the
  figure changes while the game runs. Games instead use a fixed budget per quality setting. The game can compute
  exactly how much a match needs and step down when that is more than the budget.
- **Other games compress textures on the GPU** (BC7: a quarter of today's memory, practically invisible), load only
  what the match can show (the two factions playing, about half of our units), drop the transparent border around
  each frame (about half again), and use a smaller copy of each frame when memory is short.
- Together these give **24 frames per clip plus a separate damaged clip** in about 1.1 GiB for the largest match,
  against 4 GiB of memory today with 10 to 16 frames. The video clips already have 96 frames each, so 24 needs no new
  generation or matting, only a re-bake. Attack and construction clips also get the smooth frame cross-fade that idle
  and walk loops already have.

Four details are yours:

**(a) The budget.** Default: 2048 MiB of video texture memory (half of a 4 GiB graphics card). If a match needs more,
the game first leaves out damaged clips (units then show their undamaged video, as you specified), then uses
half-resolution frames. The game shows which level it chose. Alternatives: another figure, or half resolution before
leaving out damaged clips. The values are in `assets/catalog/media_budget.ron`; a command-line flag forces a level.

**(b) Frames per clip.** Default: 24 (every fourth of the 96 source frames, about 6 a second, cross-faded).
Alternatives: 32 or 48 (more memory: 32 frames take a third more than 24, 48 twice as much).

**(c) Repository size.** The game repository then holds both the PNG originals (which the checks and re-bakes use)
and the compressed files the game loads: about 2 GB more after all units are re-baked at 24 frames with damaged clips.
Default: keep both here. Alternative: keep only the compressed files here and the PNG originals in the media
repository.

**(d) Converting today's approved videos.** Default: agents convert them to the compressed format and give you a
side-by-side sheet (original and compressed frames, including the eight that differ most) before the game switches.
Alternative: you convert them yourself.

## Answer

Agreed (2026-12-17):
- **(a) Budget:** Target 4096 MiB (4 GiB) so 48 frames + separate damaged clips (~2.25 GiB working set) load at full quality, while ensuring 2048 MiB (2 GiB) VRAM still works via the automatic step-down (dropping damaged clips first, then half-resolution).
- **(b) Frames per clip:** 48 frames per clip (combining BC7 + mips + transparent-border trim + per-match working set).
- **(c) Repository layout:** Alternative — keep only the compressed KTX2 files in the main game repository (`space-scuffle`), and store the PNG masters in the media repository (`space-scuffle-media-pipeline`).
- **(d) Converting existing approved atlases:** Default — agents convert today's approved atlases to BC7/KTX2 and provide a side-by-side comparison sheet (including the 8 most-changed frames) before switching.

## Resolution

Plan [`2026-12-16-flipbook-media-memory`](../../plans/2026-12-16-flipbook-media-memory.md), Amendment 2 (branch
`plan-media-memory-a2`, 2026-12-17):

- (a) `media_budget.ron`'s budget is 4096 MiB, with presets `4gib` and `2gib` (§A2.5). The largest match at 48 frames
  with damaged clips, trimmed, uses `full` (2.26 GiB) under 4096 and `full_without_damaged` (1.60 GiB) under 2048
  (§A2.2).
- (b) `frame_budget.per_slice` is 48, and the layer cap counts the damaged companion (§A2.1).
- (c) PNG masters move to the media repository's `masters/textures/`, cited per atlas by commit. Only KTX2 files and
  records stay here. These are WP-M1 to WP-M3 (§A2.6). A history rewrite is asked as Q0241 (b).
- (d) The sheet with the 8 most-changed frames is the acceptance before the switch (§A2.3). The owner's look is
  asked as Q0241 (a). This also closes Q0240.
