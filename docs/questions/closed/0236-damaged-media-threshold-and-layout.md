# Q0236: When does a unit or building show its damaged clip, and where does the clip live?

- **Asked:** 2026-12-16
- **Blocking:** no
- **Default until answered:** (a) life below 1/3, back at 0.40; (b) one rule for every faction, units and
  structures; (c) the damaged clip in a separate companion atlas per identity, loaded for a match only when the memory budget
  allows (Amendment 1, 2026-12-16; the earlier default packed it into the identity's own atlas). Agents build this (plan
  [`2026-12-16-damaged-media-state`](../../plans/2026-12-16-damaged-media-state.md), D-2 and Amendment 1, D-5, D-6).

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

**(c) Where the damaged clip lives.** (Changed 2026-12-16 after your question on memory; plan
`2026-12-16-flipbook-media-memory` and [Q0237](0237-flipbook-memory-budget-and-frames.md).)
- **Default: a separate damaged atlas per identity**, which the game loads for the units of a match only when its
  memory budget allows (else those units show their undamaged clip). Your approved atlases keep their frames and are
  not re-baked for this. This relies on the compressed textures and per-match loading of the memory plan, which make
  room for it (about 1.1 GiB for the largest match with 24 frames per clip, against 4 GiB today).
- Alternative: the damaged clip inside the identity's own atlas (no extra memory, but every other clip of the
  identity is re-baked with fewer frames: most buildings 16 → 10 per clip, most units 10 → 8).

Either way you bake the media (plan §9 lists the exact steps and file names); the code switch is the same.

## Answer


Agreed (2026-12-17):
- **(a) Threshold:** Default — damaged below 1/3 of life, undamaged again at ≥ 0.40 (in `assets/catalog/damaged_look.ron`).
- **(b) Faction rule:** Default — same life rule for all four factions, units and structures.
- **(c) Layout:** Default — separate companion damaged atlas per identity, loaded per match only when the memory budget allows (paired with Q0237's 48-frame BC7/KTX2 pipeline).

## Resolution

The defaults stand, as built by plan [`2026-12-16-damaged-media-state`](../../plans/2026-12-16-damaged-media-state.md)
D-5, D-6 and Amendment 1. Amendment 2 of that plan (branch `plan-media-memory-a2`, 2026-12-17) follows Q0237:

- companions are baked at 48 frames;
- their masters live in the media repository;
- under the default 4096 MiB budget the largest match shows damaged clips at full resolution once the memory plan's
  trim (WP5) has landed;
- under a 2048 MiB budget, large matches leave them out.
