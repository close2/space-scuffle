# Q0236: When does a unit or building show its damaged clip, and where does the clip live?

- **Asked:** 2026-12-16
- **Blocking:** no
- **Default until answered:** (a) life below 1/3, back at 0.40; (b) one rule for every faction, units and
  structures; (c) the damaged clip in the identity's own atlas. Agents build this (plan
  [`2026-12-16-damaged-media-state`](../../plans/2026-12-16-damaged-media-state.md), D-2, D-5, D-6).

## Question

You asked that clips switch to the "damaged" version below a threshold, falling back to the undamaged clip where no
damaged version exists. Every one of the 150 identities has one damaged clip, a stationary loop with fire and smoke
(a "damaged Idle"); so a damaged unit that walks or attacks keeps its undamaged walk or attack clip, and a building
under construction keeps its construction clip. Three details are yours:

**(a) The threshold.** StarCraft II 5.0.14 stages a Terran or Zerg structure's damage look by life: light smoke below
2/3, heavy smoke below 1/2, **fire below 1/3** (`BurnDownFire`, `ZergBleedProfusely`). Your clips show fire, so the
default is: damaged below 1/3 of life, undamaged again at 0.40 or more (a small band so that a unit healed and hit
around the threshold does not flicker). Alternatives: below 1/2, or below 2/3. The values are in
`assets/catalog/damaged_look.ron` and can be changed without a rebuild at any time.

**(b) One rule for everyone?** Default: the same life rule for all four factions and for units as well as
structures. In 5.0.14 the Protoss structures' fire needs shields below 1/4 *and* life below 3/4, and units have no
such stage at all. Alternative: give the Cosmic Enclave the shields-and-life rule.

**(c) Where the damaged clip lives.** An atlas holds at most 32 frames of 512 pixels, shared evenly by its clips.
- **Default: in the identity's own atlas.** No extra memory (atlas memory just turned CI red, B-388), but every
  other clip of the identity is re-baked with fewer frames: most buildings 16 → 10 per clip, most units 10 → 8.
- Alternative: a second, separate damaged atlas per identity. The existing atlases keep their frames, but texture
  memory grows by about 2.3 GiB (on top of today's 4.65 GiB).

Either way you bake the media (plan §9 lists the exact steps and file names); the code switch is the same.

## Answer

