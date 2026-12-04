# Q0174: The Swarm backdrop is fixed; the matte needs one fix for gaps between thin legs. Build it, then resume?

- **Asked:** 2026-12-04
- **Blocking:** no
- **Default until answered:** (a). We build the matte fix (free) and re-bake the existing ant clip (free). Swarm
  spending resumes only if that re-bake passes. Until then nothing is spent on the Swarm rows.

## Question

The rose-magenta key backdrop now works with our own Veo pipeline. A new prompt wording and a start picture from the
image model gave a clean, flat key for the Swarm worker ant (`nectar_worker`): measured `#FE058C`, 0.046 from
`#FF00AA` (limit 0.08), edge noise 0.008 (limit 0.035), no floor, shadow or vignette, and no camera push-in. The
experiment cost $0.73; $130.38 of the $230 is spent and $99.62 remains.

The clip was still refused, and the refusal is about how the matte handles small gaps, not about the backdrop.
Between the ant's thin legs and its body the backdrop shows through small enclosed pockets of about 10 to 65
pixels, roughly 150 pixels in every frame. The matte keeps any enclosed backdrop region under 64 pixels opaque,
so those pockets would be drawn as pink specks, and a safety rule then refuses the clip. Every thin-legged unit
would hit the same refusal, whoever makes its video and whatever the key colour, so regenerating would not help.

The fix (matte plan Amendment 7) changes the test. An enclosed region is cut out as backdrop when it actually holds
backdrop-coloured pixels and is flat beyond its edges, whatever its size. This is how professional keyers treat
gaps. Unit parts coloured near the key are still refused as before, and no threshold changes. A rough
reconstruction suggests the ant clip would then pass, but only the real re-bake decides. If it still fails, the
clip is regenerated, not worked around.

- **(a) Build the fix, re-bake the ant for free, and resume Swarm spending if it passes** (default, recommended).
  If it fails, we stop again and report the figures here.
- **(b) Stop Swarm spending; your outside generator makes the Swarm clips.** The fix is built either way, because
  hand-in clips of thin-legged units have the same gaps. The remaining $99.62 stays unspent.
- **(c) As (a), but resume only after you have looked at the re-keyed ant's contact sheet** (the composite on the
  ground, on black and on a checkerboard, with the alpha). This costs a round-trip with you but nothing else.

The earlier idea of a blue key only for the Swarm is dropped, because a blue backdrop would leave the same gaps.

## Update (2026-12-04): the free re-bake after the fix

The matte fix is built and merged (matte algorithm version 4). The free re-bake of the ant's Idle clip came close but
was still refused, so under default (a) Swarm spending stays stopped. Nothing was spent: $130.38 of $230 is used.

- 30 of 32 frames now key cleanly. The pockets between the legs are cut out (92–154 pixels per frame), and under 25
  pixels per frame are left for the safety rule to count.
- Two frames are refused, both on one pocket between a left leg and the thorax that is plain backdrop by eye:
  - **Frame 5:** the pocket's inside is a single pixel, at 0.0102 from the key colour against a limit of 0.0100.
  - **Frame 12:** a 22-pixel pocket whose closest pixel is 0.0105 against 0.0100.
- Evidence: `docs/evidence/veo/2026-12-03-batch-swarm-a-key.md` ("The free re-bake under matte v4") and
  `docs/evidence/veo/review/nectar_worker_idle_4109f88c_a7_rebake_r4.jpg`.

We did not loosen the limits or touch the clip, because those choices are yours. The options now are:

- **(a′) Regenerate the ant clip** (about $0.40 to $0.80). A new pose may avoid the pocket, or it may land on the same
  boundary.
- **(d) A second matte refinement, free.** Judge a pocket's flatness only when its inside has enough pixels to measure,
  instead of on a single pixel. This needs another plan amendment, and then a free re-bake.
- **(b)** Stop Swarm spending; your outside generator makes the clips.

Until you answer, nothing more is spent on Swarm rows and no further matte change is made.

## Answer

(b) Stop Swarm spending and wait — the owner is working on other videos and a new branch. Wait for the owner's new videos and branch, and assume you will receive a complete pipeline that prepares the generated videos. Keep the remaining $99.62 unspent and do not spend on Swarm video generation in the meantime.

## Resolution

Answered (b) by the owner on 2026-12-04 (`e79df2a0`). Swarm video spending is stopped; the ledger stays at $130.38 of
$230, and the remaining $99.62 is unspent. The matte fix of Amendment 7 (algorithm version 4) stays on `main`. The
free re-bake's figures (30 of 32 frames keyed; two near-miss pockets) are recorded in
`docs/evidence/veo/2026-12-03-batch-swarm-a-key.md`. No further matte change is made. Swarm media waits for the
owner's new videos and the branch with the complete preparation pipeline. Swarm media plan WP1 onwards is on hold
until then. Closed 2026-12-04 by the orchestrator.
