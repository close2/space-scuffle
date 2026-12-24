# Q0286: Which takes show the workers carrying minerals and gas?

- **Asked:** 2026-12-23
- **Blocking:** no
- **Default until answered:** the workers keep today's look, without a load. The game shows the loads as soon as
  the chosen clips are cut out and taken in; each of the eight can come alone.

## Question

The clips asked for in `docs/media/missing-media.md` §0.7 are in the media repository under `compare/2026-12-23-carry/`: two
takes for each of the four workers, with minerals and with gas. `carry_compare_<worker>.mp4` there shows today's walk, minerals
and gas side by side, at normal size and about 50 pixels high.

Recommendation, from the log of the clips and still frames of each take:

| Worker | Minerals | Gas |
|---|---|---|
| `welder_drone` | take 1 (in take 2 the eye shines a beam at the crystals for a moment) | take 2 (take 1 is faulty: a gun barrel sticks out of the canister) |
| `grav_harvester` | take 2 (both are clean and nearly alike) | take 2 (take 1 is faulty: the ball starts empty) |
| `nectar_worker` | take 1 (larger leg movement) | take 2 (clearest stride) |
| `ghoul_thrall` | take 2 (legs kick further back) | take 2 (longer strides) |

The two runners, `nectar_worker` and `ghoul_thrall`, would play at double speed, like the runs chosen before.

- **(a)** Take the table as it is.
- **(b)** Take it with changes: name the worker, the load and the take.
- **(c)** Ask for new takes of some: say which and what is wrong.

After the answer, the agent that made the clips cuts out the chosen ones and commits them with their plates (§0.7, "Delivery").

## Answer

On 2026-12-23 the owner chose through the agent that makes the clips (media repository, commit `d112a22b` and
`compare/2026-12-23-carry/log.md`, which dates the choice 2026-12-24):

| Worker | Minerals | Gas |
|---|---|---|
| `welder_drone` | take 1 | take 2 |
| `grav_harvester` | take 2 | take 2 |
| `nectar_worker` | take 1, at double speed | take 2, at double speed |
| `ghoul_thrall` | take 2, at double speed | take 2, at double speed |

## Resolution

Six are taken in from media repository `d112a22b` as the loaded atlases `<slug>-minerals` and `<slug>-gas` of
`welder_drone`, `nectar_worker` and `ghoul_thrall` (commit "media: workers show the minerals and gas they carry"). The four
loaded runs of `nectar_worker` and `ghoul_thrall` play at 200 % (`assets/catalog/playback_rates.ron`).

`grav_harvester`'s two chosen clips are held back: its load lies outside the circle a bubble shows (about 250 px from the
centre of the 512 px frame, the circle ends near 240), so only a sliver is seen. Scaling the loaded art down would make the
drone jump at pick-up. New clips are asked for in `docs/media/missing-media.md` §0.7.
