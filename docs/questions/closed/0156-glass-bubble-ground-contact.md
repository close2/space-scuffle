# Q0156: How should a glass unit bubble meet the ground?

- **Asked:** 2026-11-30
- **Blocking:** no
- **Default until answered:** (a) — unit bubbles keep today's shadow-map drop shadow; no glass-shadow decal.

## Question

The soap-film glass you chose (branch `feat/raised-bubble-mist-pillar-rebased`, plan
`2026-11-28-natural-soap-film-glass`) also changed shadows: unit bubbles stopped casting a shadow
(`NotShadowCaster`) and got a faint "glass" decal instead, a light disc with a bright ring, as a real soap bubble
would cast. The review (`docs/reviews/2026-11-29-raised-bubble-mist-pillar-review.md`, F-7, contact sheet row 2)
found that on light terrain the decal does not ground units: they seem to hover, and the army is harder to read.

Options:

- **(a) Keep the sphere shadows** of today: a dark drop shadow of the whole bubble. Grounded and readable, but
  physically a solid ball, not glass. No new cost.
- **(b) The branch's decal** as built: faint disc and caustic ring, no shadow-map shadow. Most natural, weakest
  grounding. One decal entity and material per bubble.
- **(c) A stronger contact shadow:** the decal's caustic ring kept, plus a darker, soft contact shadow under the
  unit's own silhouette (from the matted atlas), so the unit, not the glass, casts the shadow. Grounded and
  plausible; about the decal's cost.

Recommendation: (c) for its look, if the captures on the new atlases confirm it. Until you answer, (a) keeps the
battlefield as readable as today.

## Answer

- **Option (c): Stronger contact shadow (caustic ring + darker soft contact shadow under the unit's own silhouette from the matted atlas)**, provided the captures on the new atlases confirm clear grounding and battlefield readability on light terrain. Gives both transparent-glass plausibility and clear ground contact.

## Resolution

Acted on (c): recorded for the glass landing (WP-G1/WP-G2) of plan `2026-11-30-unit-matte-v2-and-glass-landing`: a caustic ring plus a darker soft contact shadow under the unit's own silhouette, taken from the matted atlas, confirmed on captures over the new atlases on light terrain. WP-G1/WP-G2 follow WP-M4. Closed 2026-11-30.
