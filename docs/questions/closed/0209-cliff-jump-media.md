# Q0209: Should the Reaper analogue get its own jump clip?

- **Asked:** 2026-12-10 (plan [`2026-12-10-cliff-walkers-and-jumpers`](../../plans/2026-12-10-cliff-walkers-and-jumpers.md) D-9, §13)
- **Blocking:** no.
- **Default until answered:** (a).

## Question

When the Reaper analogue (`jet_jumper`) jumps a cliff, it flies along a short arc that the simulation computes.
Which clip should it play in the air?

- **(a)** Its existing Walk clip, played along the arc (no new media). *Default.*
- **(b)** A new Veo `Jump` clip (thrusters firing), made through the media pipeline like every other clip.

The Colossus analogue needs nothing new: it walks over the cliff with its Walk clip, and its drawn height glides.

**Recommendation:** (a) now; (b) whenever a media round runs for the Directorate.

## Answer


(a) Reuse the existing Walk clip along the jump arc for now (no new Veo spend) — agreed (2026-12-16).
