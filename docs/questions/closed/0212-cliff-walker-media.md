# Q0212: Should the Colossus analogue get its own Veo clip set?

- **Asked:** 2026-12-11 (plan [`2026-12-10-cliff-walkers-and-jumpers`](../../plans/2026-12-10-cliff-walkers-and-jumpers.md) WP5, As built; evidence [`2026-12-10-cliff-movers`](../../evidence/2026-12-10-cliff-movers.md) §WP4, decision WP4-d)
- **Blocking:** no.
- **Default until answered:** (a).

## Question

The Colossus analogue (`tripod_annihilator`) now walks up and down one-level cliffs, and the client draws its
height gliding down or up over a quarter second instead of snapping. It has no flipbook yet, and the client refuses
to present a unit without media. So the GPU capture that shows the glide uses a stand-in: a ground unit that already
has media, given the walker's cliff capability in the test's own catalog only. No asset is faked, but the capture
does not show the walker itself.

- **(a)** Keep the test-catalog stand-in until a media round makes the walker's flipbooks through the media pipeline
  (prompts from data, like every other unit); the capture then switches to the shipped walker. *Default.*
- **(b)** Run a media round for the walker now (its full clip set), so the walker can appear
  in battles and the capture shows it.

**Recommendation:** (a); fold the walker into the next media round for its faction.

Q0208 (engine details the data do not state) and Q0209 (a jump clip for the Reaper analogue) stay open on their
defaults; this question does not change them.

## Answer

(a) Keep the test-catalog stand-in until the next faction media round — agreed (2026-12-12).
