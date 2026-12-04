# Q0177: What should a command hall show while it morphs into an Orbital or Planetary Fortress analogue?

- **Asked:** 2026-12-04 (morphs plan `2026-12-02-morphs-larva-warpin-power` WP3; its Q-B)
- **Blocking:** no
- **Default until answered:** (a). The structure keeps its own Idle clip while it morphs, the HUD shows the morph's
  progress (a row in the queue panel and a "Morphing into …" bar on the selected structure's card), and the bubble
  switches to the target's clips on the update the morph finishes. This is what WP3 builds.

## Background

The Foundry Core Dome (our Command Center analogue) now becomes the Orbital Relay Dome or the Planetary Bulwark Dome
by a morph: a job of its own production queue that keeps the same entity, takes 625 or 893 ticks (35 or 50 game
seconds) and can be cancelled for 75 % of the price. Both targets already ship two video clips each, Idle and
Constructing; no morph clip exists, and none is requested (charter §1.2: no fake media).

In StarCraft II the Command Center plays an upgrade animation on itself while the wireframe in the command card
fills; it switches to the Orbital Command or Planetary Fortress model when the upgrade finishes.

## Question

While the morph runs, what should the bubble show?

- **(a) Its own Idle clip, with the progress in the HUD (default).** Nothing in the world view changes until the
  morph finishes; then the same bubble switches to the target's clips, starting their Idle clip fresh. The progress
  is shown where production progress is shown today: the queue panel's row and the selected structure's card.
- **(b) The target's Constructing clip for the whole morph.** The bubble shows the target being assembled, its
  frames following the morph's progress as a foundation's do. This reads as "a new building", which it is not
  (the structure keeps its life, rally and supply), and it would show an enemy's morph progress in the world view,
  which today shows no production progress (the HUD plan's D-11).

Recommendation: (a). It needs no new media, keeps the world view free of production progress, and matches the game's
"same building, new model at the end".

## Answer

(a) Keep its own Idle clip with progress in the HUD — agreed. Needs no new media, avoids misreading as a new foundation or leaking enemy upgrade progress in the world view (HUD plan D-11), and can adopt a dedicated morph clip later if the new video pipeline provides one.

## Resolution

Answered (a) by the owner on 2026-12-04 (`2617d82b`). This was built as the default in morphs plan WP3: a morphing
structure keeps its own Idle clip, its progress shows in the HUD, and it switches to the target's clips when it
finishes. Closed 2026-12-04 by the orchestrator.
