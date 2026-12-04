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

## Answer

(b) Stop Swarm spending and wait — the owner is working on other videos and a new branch. Wait for the owner's new videos and branch, and assume you will receive a complete pipeline that prepares the generated videos. Keep the remaining $99.62 unspent and do not spend on Swarm video generation in the meantime.
