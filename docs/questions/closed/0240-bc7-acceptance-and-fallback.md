# Q0240: May unit videos be compressed if the difference is invisible at play size, with uncompressed files where it is not?

- **Asked:** 2026-12-17
- **Blocking:** no
- **Default until answered:** (a) + (c) below. Agents measure the compressed videos the way they are seen in a
  battle and against any background. A unit whose compressed frames miss that bar keeps uncompressed frames. If more
  than 16 of the 153 videos would need that, agents stop and ask you again. Plan
  [`2026-12-16-flipbook-media-memory`](../../plans/2026-12-16-flipbook-media-memory.md), Amendment 1.

## Question

The plan compresses unit videos on the graphics card (BC7) to a quarter of their memory. It set strict quality bars on
the full-size frames, and 150 of 153 videos missed them. Side by side, the full-size frames look the same as the
originals. Only at 8× zoom are faint block specks visible on a few pixels. The bars were wrong for two reasons:

- They measured the full 512-px frame. In a battle, units are drawn at 19 to 58 px.
- They counted transparency errors that cannot be seen against the backdrop.

There is a sheet at `~/scratch/media-memory-wp1/run2/sheet/sheet.png`, and a play-size sheet with animation follows.

For the largest match at 24 frames with damaged clips, against the 2048 MiB budget:

| Option | Memory | Look |
|---|---|---|
| **(a) Compress, with new bars measured at play size against any background** | 1.13 GiB, full detail | identical to the eye if the bars hold |
| (b) Compress colour and transparency separately | 1.70 GiB | no better at the edges than (a) |
| **(c) Like (a), with uncompressed files only for units that miss** | 1.13 GiB plus 0.34 GiB per 10 % of units that miss | exact for those units |
| (d) No compression | 4.47 GiB; the game must use half-size frames | exact in a 1080p battle, blurrier in the Lab and on 4K screens |

Default: **(a) + (c)**. Alternatives: (d); (b); or accept compression everywhere without bars, judged only by your look.

**Update (2026-12-17, the measurement):** the new bars were measured once on all 153 units and buildings. Every one
misses them, including the three without transparency: compressed colour moves by up to about 20 of 255 in places, a
change the bars count as visible. So (a) + (c) would leave every file uncompressed, which is (d). Nothing was committed.
The play-size sheet and 2-second animations are at `~/scratch/media-memory-wp1/run3/play-sheet/` (start with
`sheet.md`). At 262 px the planner could not tell the two apart. The choice is now between (d), and (e): compression
everywhere, judged by your look at that sheet with bars changed by you. Default meanwhile: **(d)**, with nothing shipped
until you answer.

**Update (2026-12-17, the diagnosis):** A check found no fault in our compression: two independent BC7 encoders reach
the same quality (about 45 dB on opaque frames, about 38 dB with transparency) and miss the bars by the same margins.
The bars are stricter than any BC7 encoder can meet, so the choice is about the bars or the format, not a fix (numbers
in §6 of the plan's evidence file). One more option follows.

- **(f) BC7 for the two largest mip levels, uncompressed below.** Those two levels hold about 94 % of a file's texels,
  so it saves about 94 % of what (a) saves, and the small levels stay exact. It needs bars for mips 0–1 that you
  register before anything is measured, calibrated on frames outside the shipped set; its memory is not measured yet.

Default meanwhile is unchanged: **(d)**, no compression, with nothing shipped until you answer.

## Answer

Answered through [Q0237](0237-flipbook-memory-budget-and-frames.md) (owner, 2026-12-17; the owner had not seen this
question): 48 frames per clip "combining BC7 + mips + transparent-border trim + per-match working set" (Q0237 (b)), and
"agents convert today's approved atlases to BC7/KTX2 and provide a side-by-side comparison sheet (including the 8
most-changed frames) before switching" (Q0237 (d)). That is option **(e)**: compression everywhere, judged by the
owner's look at the sheet.

## Resolution

Plan [`2026-12-16-flipbook-media-memory`](../../plans/2026-12-16-flipbook-media-memory.md), Amendment 2 §A2.3
(branch `plan-media-memory-a2`, 2026-12-17):

- D-7 and D-7′ are still computed and reported, but they are no longer acceptance bars. S-1 and S-1′ are retired.
- The acceptance step before the game switches is the owner's look at a new side-by-side sheet: 8 seeded identities
  plus the 8 most-changed frames by a ranking fixed in advance. That look is asked as
  [Q0241](../open/0241-bc7-sheet-history-and-small-gpus.md) (a).
- The per-identity RGBA8 fallback stays, but only for identities the owner names (`media_style.ron`
  `gpu_format.rgba8`, empty by default).
- Option (d), no compression, cannot hold 48 frames: the largest match would need 9.0 GiB, so it is not taken.
  Option (f) is not needed.
