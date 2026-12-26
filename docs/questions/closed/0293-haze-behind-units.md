# Q0293: Should moving units keep trailing coloured haze?

- **Asked:** 2026-12-26
- **Blocking:** no
- **Default until answered:** (a), the haze stays as it is

## Question

Moving units leave a haze behind them, pink behind one and green or yellow behind the next. In playtest 9 it looked
like a stain on the grey floor. It still does in the solid look that a match now starts in: least behind a small army
on the march, most behind a pack that runs into a fight.

**What it says today:** only "something moved here a moment ago". It was made to show off bubbles stirring smoke. Its
plan of 2026-10-28 wanted the faction's colour, but the colour comes from each unit's running number: two equal
units of one player get different colours, and an enemy can trail the same pink as your own unit.

- **(a) As it is now.**
- **(b) Half as strong.** Calmer, but still random colours.
- **(c) Neutral dust.** Just as long and dense, but pale sand-coloured for everyone. It shows movement without
  suggesting a meaning, and nearly disappears on sand.
- **(d) None behind units (recommended).** Shots, acid, deaths and spells keep their own flashes, splashes and clouds,
  which are drawn separately. The floor stays clean, so colour on it means that something happened.

I recommend (d), and (c) if you miss a sense of movement. (d) also saves computing time: the haze cost about 6 ms a
frame with 400 units fighting when last measured (November), and less with fewer. (b) and (c) cost the same as now.

Pictures on the development server, one row for each option, same moment and same view of one match on Sunken Quarry:

- `/home/spacescuffle/scratch/haze-ask/compare-fight.png` (a pack runs in; the clearest difference)
- `/home/spacescuffle/scratch/haze-ask/compare-one-unit.png`
- `/home/spacescuffle/scratch/haze-ask/compare-march.png`
- `/home/spacescuffle/scratch/haze-ask/compare-fight-shots-and-deaths.png` (the acid stays in all four)
- `/home/spacescuffle/scratch/haze-ask/march-all-four.mp4` (6 s; each option alone: `march-a.mp4` to `march-d.mp4`)

For the agent who carries it out: `/home/spacescuffle/scratch/haze-ask/patches/` holds `b.patch`, `c.patch` and
`d.patch`; (d) may move tests that expect haze in a battle (not run).

## Answer

Make it configurable (a client setting so the player can toggle/choose trailing movement haze; off by default is fine) (2026-12-26).

## Resolution

The *Menu* of a match has a choice *Haze behind units* beside the bubbles: *Off* (what a match starts with), *Dust* (c)
or *Coloured* (a). It acts at once, also in a paused match, and is remembered like the look of the bubbles;
`--unit-haze` names one for a single run. Off is (d), so shots, acid, deaths and spells keep their clouds in all three,
and the computing time is saved, not only the picture. Done in the commit that moved this file here.
