# Q0230: The look of the new mineral, gas and tower images

- **Asked:** 2026-12-16
- **Blocking:** no
- **Default until answered:** the defaults below; agents build the baker and the prompt pack, and wait for the owner's
  Flow run before anything ships.

## Question

Plan [`2026-12-16-neutral-images-with-alpha`](../../plans/2026-12-16-neutral-images-with-alpha.md) replaces the three
prototype billboards (mineral field, gas vent, watchtower) with new images. They are designed from scratch in the g3
unit style and generated with real transparency by Nano Banana 3 in Google Flow, through the media repository's
keyframe driver. What causes today's "shadow for the flat image": the prototypes are RGB (no alpha), so each square
quad casts its whole square as a shadow-map shadow (B-384; capture in the plan, §1.2). The new sprites are drawn
alpha-blended. Four choices are yours:

1. **Colours.** Default: minerals **sapphire-to-ice-blue** crystals on dark rock, gas a **gold-amber** vapour column
   from a rock crater. Neither colour is one of the four factions' glows (cyan-white, violet, acid green, blood red).
   Alternative: StarCraft-like blue minerals and **green** gas (close to the Sylvan Swarm's acid green).
2. **Shadow.** (a) **No engine shadow**; the object stands on its own painted footing (default). (b) A silhouette
   shadow from the sun, which turns with the camera because the sprite is flat. (c) A soft dark contact ellipse under
   its foot, like the bubbles' glass shadow.
3. **Candidates.** Default: **4 per object** (12 Nano Banana 3 images on your Flow plan), with at most one re-roll
   round. You pick one per object from contact sheets on real terrain.
4. **The Flow run.** The development VM has no signed-in Flow session, so it cannot generate. Default: **you run**
   `flow/kf_neutral.py` from the patch the agent prepares (about 15 minutes), on the notebook where the g3 keyframes
   were made, and commit the downloads to the media repository.

Recommendation: the defaults. Answering "default is fine" is enough.

## Answer


Defaults on all four choices (sapphire minerals + gold-amber gas, no engine shadow / painted footing only, 4 candidates per object, owner runs `flow/kf_neutral.py`) — agreed (2026-12-16).
