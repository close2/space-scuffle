# Missing media: what the media pipeline should make next

This page is the one list of media the game still lacks, for the agent that runs the owner's media pipeline (the media
repository `close2/space-scuffle-media-pipeline`, Google Flow with Nano Banana 3 and Omni 1.2 Flash, MatAnyone 2
matting). It says, for each missing item, which identity and state it is, how the files are named, what format they
must have, where they go, and which command takes them in. From now on that agent makes media on request of this
project; this page is the request.

**Open now: §0.7, the Levitation Drone's two loads** (2026-12-24). §0.1 to §0.6 are delivered and taken in (`ad53bb80` in the media repository), and the other three workers' loads of §0.7 too (`d112a22b`). The rest of the page was checked on 2026-12-18 and lists almost only delivered work.
Checked on 2026-12-18 against `main` at `facc46ab` (catalog, atlases, `assets/media/interim_placeholders.ron`) and
the media repository at `239df1a4` (its `main`); every media commit named below was checked to exist there with the
subject this page gives it. The first version of this page was checked on 2026-12-16 against `main` at `5ff2d790` and
the media repository at `e88bdb60`. Names were checked against the catalog (`assets/catalog/units.ron`,
`structures.ron` and the derived Nocturne Coven rows, loaded by the baker's own loader) and against the media
repository's files. Anything not checked is marked **unverified**; anything that cannot be taken in yet is marked
**not built yet**.

Faction slugs: `automaton_directorate` (Terran analogue), `cosmic_enclave` (Protoss analogue), `sylvan_swarm` (Zerg
analogue), `nocturne_coven` (a fourth faction derived from the Swarm rows).

## Contents

0. [The demo's two units](#0-the-demos-two-units-owner-2026-12-21) (taken in) and
   [§0.7: workers that carry minerals or gas](#07-workers-that-carry-minerals-or-gas-owner-2026-12-23) — **do the `grav_harvester` again**
1. [The rules every clip follows](#1-the-rules-every-clip-follows)
2. [Mode atlases (sieged, burrowed, cloaked, ...)](#2-mode-atlases)
3. [Damaged clips](#3-damaged-clips)
4. [Interim placeholders](#4-interim-placeholders)
5. [Other known gaps](#5-other-known-gaps)
6. [Summary: what is still open](#6-summary-what-is-still-open)

---

## 0. The demo's two units (owner, 2026-12-21)

**Taken in (2026-12-23), media repository `ad53bb80`.** The owner chose: for `rhino_beetle` and `razor_mantis` the galloping
run (variant I of the second round), played at double speed (`assets/catalog/playback_rates.ron`); for the attacks of
`pulse_bot` and `rhino_beetle` version V2, the raised weapon with its own keyframe `<slug>_attack.png`; for
`spore_matriarch` (§0.6) the clips with the two broods hanging in front. All four units are baked at 48 pictures per state.
Nothing of §0.1 to §0.6 is open; the text below stays as the record of the request. §0.7 is the work to do now.

The demo (the showcase video) fields two fighting units: `pulse_bot` (Aegis Pulse Bot,
automaton_directorate) and `rhino_beetle` (Bombardier Rhino-Beetle, sylvan_swarm, the Zerg analogue). The owner saw
two faults in it:

- the beetle's **walk** is far too slow and barely visible. After watching the clips the owner said it should rather be a
  **run**, and that a Zergling (`razor_mantis`), for instance, never walks. Wanted: several differently made clips to
  compare, so that the owner can give better instructions for later clips;
- both units seem to **fire into the ground**. The owner's main reason: the weapons point down. Wanted: new attack clips
  for both, with level aim above all.

`walk` stays the name of the state and of the files; what it shows is a run.

**Use Google Flow with the owner's free credits only.** Do not use the Vertex or Gemini API for this request: it costs
money. The request is 22 clips and 3 keyframes, about 264 Flow credits at the 12 credits per 4 s clip that the g3 log
records; make the keyframes in Flow too (Nano Banana, as for g3). If credits run out, do §0.3 first, then §0.2 in the order listed.

### 0.1 What is wrong with today's clips

Checked on the clips in the media repository at `239df1a4`.

| Clip | What it shows |
|---|---|
| `rhino_beetle_walk` | The legs hardly leave their starting pose in 4 s; almost only the dust moves. The prompt asks for "a clear striding gait" but gives no number of steps, no leg lift and no speed. The same prompt gives small steps on the other insects too (`mortar_stag`, `nectar_worker`, `razor_mantis`) and a clear stride on the two-legged `pulse_bot`. |
| `rhino_beetle_attack` | The cannons point down, the acid leaves at foot height and runs out of the frame at the right edge, and drops land on an imagined floor. Two shots or more in one clip. |
| `pulse_bot_attack` | The rifle is held at the hip and points down, so the shot falls toward the feet and leaves the frame. Two shots in one clip. |

The attack prompts say "fires toward the lower right", which the generator reads as firing downward.

### 0.2 Run comparison: `rhino_beetle` (5 variants) and `razor_mantis` (2 variants), 2 takes each

Every variant is a run. Change one thing at a time, so that the owner sees what each change does. Today's clip is
variant A; do not remake it. A *stride* below is one full cycle, in which every leg has moved once.

| Variant | Units | Mode and pictures | Prompt |
|---|---|---|---|
| A | both | (today's `<slug>_walk`) | (today's) |
| B: run, 2 strides a second | both | Frames, `<slug>_walk` keyframe start+end | R1 |
| C: free end | `rhino_beetle` | Frames, `rhino_beetle_walk` keyframe as start only, no end picture | R1 |
| D: mid-stride picture | `rhino_beetle` | Frames, new keyframe K1 start+end | R1 |
| E: sprint, 3 strides a second | both | Frames, `<slug>_walk` keyframe start+end | R2 |
| F: animate command | `rhino_beetle` | Flow's `/animate` command on the `rhino_beetle_walk` keyframe | R1 |

C may not loop. That is fine: it shows whether the pinned end picture is what holds the legs still. Do not go above 3
strides a second: the game keeps at most 12 pictures of each second, and faster legs would only flicker.

**K1** (new keyframe, made from `raw/keyframes_g3/rhino_beetle_walk.png` as the reference): "The same beetle, same
design, size, position and 3/4 view, caught in the middle of a fast stride: the front and rear legs on its near side and
the middle leg on its far side are lifted high off the ground and reach forward; the other three legs push back,
stretched." Transparent background, as every g3 keyframe.

**R1** for `rhino_beetle`:

> The Bombardier Rhino-Beetle runs at full charge on the spot, as if on a fast treadmill, toward the lower right. This
> is a run, never a walk: eight full strides in the clip, two every second, at an even pace from the first frame to
> the last. Its six legs move in two groups of three: while one group lifts high off the ground and swings far
> forward, the other group kicks back hard. Every stride is large and clearly visible from far away, and the heavy
> shell bounces with it. Almost no dust. It never fires. Static locked-off camera, no camera movement, no zoom, no
> cuts. The background stays a perfectly flat uniform neutral mid-grey (#808080) throughout: no floor, no shadows, no
> gradient, no lighting changes. The subject stays in place, keeps its size and its 3/4 view toward the lower right.
> Stylized hand-painted game art exactly like the start frame. Seamless loop: the last frame matches the first.

**R1** for `razor_mantis`: the same text, with its first and third sentences replaced by:

> The mantis dashes at full speed on the spot, as if on a fast treadmill, toward the lower right, its body low and
> stretched forward.
>
> Its running legs gallop: they reach far forward, hit the ground and kick back hard, while its blade arms stay
> folded, ready to strike.

and "the heavy shell bounces" by "the slender body bounces".

**R2:** as R1, with "eight full strides in the clip, two every second" replaced by "twelve full strides in the clip, three
every second, a frantic sprint".

### 0.3 New attack clips: `pulse_bot` and `rhino_beetle`, 2 versions each, 2 takes each

How the game uses an attack clip decides what it must show:

- **One shot per clip.** The game plays the whole clip once for every shot, squeezed into the weapon's cycle: 0.6 s for
  `pulse_bot` (about 7 times faster than filmed) and 1.44 s for `rhino_beetle` (about 3 times). Two shots in the clip show
  as two flashes for one shot.
- **The shot comes at once, and slowly.** The clip starts at the moment the weapon fires. The flash must begin within the
  first 3 frames, and flash and recoil must unfold in slow motion over the first 2 s, or they pass too fast to be seen.
- **The game draws the flying projectile itself.** The clip needs the muzzle flash, a short burst in front of the muzzle
  and the recoil, not a shot crossing the frame.
- **Level aim.** The barrel is level with the ground at chest height (robot) or above the head (beetle). On screen the
  flash goes to the right and at most slightly down, never toward the feet. No impact, drops, puddles or sparks on the
  ground. Nothing touches a frame edge.

| Version | Start and end picture | Can be taken in today? |
|---|---|---|
| V1 | the unit's Idle keyframe | yes |
| V2 | a new aiming keyframe: K2 (`pulse_bot`), K3 (`rhino_beetle`) | not yet: `import-handin` accepts only the Idle keyframe for Attack. This project changes that if the owner prefers V2. |

V2 is expected to look better in sustained fire, because the weapon stays up between shots instead of rising again for
every shot.

**K2** (from `pulse_bot_idle.png`): "The same robot, same design, size, position and 3/4 view, in a firing stance: the
rifle raised to the shoulder and held in both hands, the barrel level with the ground and pointing the way the robot
faces." **K3** (from `rhino_beetle_idle.png`): "The same beetle, same design, size, position and 3/4 view, braced to
fire: legs planted wide, both back cannons raised so that their barrels are level with the ground and point forward over
its head." Transparent backgrounds.

**`pulse_bot` prompt** (V2: leave out the second sentence):

> The Aegis Pulse Bot fires exactly one shot, shown in slow motion. It snaps its rifle up to its shoulder with both
> hands at once. The barrel is level with the ground at chest height and points straight ahead, the way the robot
> faces, never down. A bright electric cyan-white muzzle flash bursts from the barrel right at the start, with a short
> glowing burst just in front of it that stays close to the muzzle and fades in the air. The recoil pushes the
> shoulder and upper body back, then it settles slowly into its starting pose and holds still until the end. Only one
> shot. Nothing hits or lands on the ground, and nothing reaches the edge of the frame. Static locked-off camera, no
> camera movement, no zoom, no cuts. The background stays a perfectly flat uniform neutral mid-grey (#808080)
> throughout: no floor, no shadows, no gradient, no lighting changes. The subject stays in place, keeps its size and
> its 3/4 view toward the lower right. Stylized hand-painted game art exactly like the start frame. Seamless loop: the
> last frame matches the first.

**`rhino_beetle` prompt** (V2: leave out the second sentence):

> The Bombardier Rhino-Beetle fires exactly one shot from its two back cannons, shown in slow motion. It raises both
> cannons at once. The barrels are level with the ground, above its head, and point straight ahead, the way the beetle
> faces, never down. A bright acid-green flash bursts from both muzzles right at the start, with a short glowing burst
> of acid just in front of them that stays close to the muzzles and fades in the air. The recoil rocks the heavy body
> back on its legs, then it settles slowly into its starting pose and holds still until the end. Only one shot. No
> drops, no puddles, nothing lands on the ground, and nothing reaches the edge of the frame. Static locked-off camera,
> no camera movement, no zoom, no cuts. The background stays a perfectly flat uniform neutral mid-grey (#808080)
> throughout: no floor, no shadows, no gradient, no lighting changes. The subject stays in place, keeps its size and
> its 3/4 view toward the lower right. Stylized hand-painted game art exactly like the start frame. Seamless loop: the
> last frame matches the first.

### 0.4 Delivery

**First, everything for the owner to look at.** Put it in the media repository under `compare/2026-12-21-demo/`, not under
`raw/videos_g3/`, so that nothing is taken in by mistake. No matting yet.

- `clips/<slug>_walk_<B..F>_take<1|2>.mp4`, `clips/<slug>_attack_<V1|V2>_take<1|2>.mp4`, and `keyframes/` with
  K1 to K3. Same clip format as §1. Keep failed and ugly takes: they are part of the comparison.
- `log.md` with one line per clip in §1's log format, and the exact prompt of each clip.
- `walk_compare_<slug>.mp4`: that unit's variants side by side, labelled, looped three times, once at normal size and once with the
  unit about 90 pixels high (our estimate of its size in battle). `attack_compare.mp4`: old and new attacks side by side,
  labelled, at filmed speed and again at game speed (`pulse_bot` 6.7 times, `rhino_beetle` 2.8 times faster).

Send the commit hash, then wait for the owner's choice.

**Then, the chosen attack clips only.** Matte each and commit it as a retake of `raw/videos_g3/<slug>_attack.mp4` with its
new log line, prompt and plate set (§1). A chosen V2 also needs its keyframe as
`raw/keyframes_g3/<slug>_attack.png`. The old clips stay in the git history, which the shipped atlases pin by commit.
The walk clips stay in `compare/` until the owner asks for a replacement.

### 0.5 What this project does (not the pipeline)

- Bake the new attacks in, and bake `rhino_beetle` and `pulse_bot` with 48 pictures per state. Their atlases still hold 10,
  so a 4 s walk shows 2.5 pictures a second; this makes the walk look worse than the clip.

### 0.6 Second job: the Brood Lord analogue with its escorts (owner, 2026-12-21, Q0144)

Do this after §0.2 and §0.3. `spore_matriarch` (Spore Matriarch, sylvan_swarm, the Brood Lord analogue) carries two small
creatures that it throws at its target. The owner decided that they are part of its own clips, not clips of their own:
regenerate its **Idle, Walk and Attack** with the two escorts in them. Google Flow with free credits only: 3 clips, 2 takes
each, about 72 credits, and 2 keyframes.

**Placing.** The escorts are small copies of `brood_mite` (reference `raw/keyframes_g3/brood_mite_idle.png`), each about a
third as wide as the Matriarch's body without wings, flying with their legs tucked in. They hover behind the Matriarch, one
at the left and one at the right of its tail, each about 30 degrees off the line straight back. It faces the lower right, so
both are in the upper left half of the picture. They touch neither the Matriarch nor a frame edge. The Matriarch keeps the
size it has in today's keyframes if the escorts fit; otherwise make the whole group smaller, equally in all three clips.

**Keyframes** (from today's `spore_matriarch_idle.png` and `spore_matriarch_walk.png`, transparent background): "The same
creature, same design, position and 3/4 view, now with two small brood creatures like the second reference hovering behind it,
one on each side of its tail." Idle and Attack start and end on the new Idle keyframe, Walk on the new Walk keyframe.

**Idle:**

> The Spore Matriarch hovers calmly in place with slow gentle wing movements and a slight bob. Two small brood
> creatures hover behind it, one on each side of its tail, always the same two at the same distance. They bob a
> little, each in its own rhythm. Nothing is thrown. No firing, no flashes. Static locked-off camera, no camera
> movement, no zoom, no cuts. The background stays a perfectly flat uniform neutral mid-grey (#808080) throughout: no
> floor, no shadows, no gradient, no lighting changes. The subject stays in place, keeps its size and its 3/4 view
> toward the lower right. Stylized hand-painted game art exactly like the start frame. Seamless loop: the last frame
> matches the first.

**Walk:**

> The Spore Matriarch flies fast toward the lower right while holding its place in the frame, its wings beating in
> strong thrusting strokes. Two small brood creatures hover behind it, one on each side of its tail, always the same
> two at the same distance. They fly along with it and keep their places. No speed lines and no air streaks. Nothing
> is thrown. No firing, no flashes. Static locked-off camera, no camera movement, no zoom, no cuts. The background
> stays a perfectly flat uniform neutral mid-grey (#808080) throughout: no floor, no shadows, no gradient, no lighting
> changes. The subject stays in place, keeps its size and its 3/4 view toward the lower right. Stylized hand-painted
> game art exactly like the start frame. Seamless loop: the last frame matches the first.

**Attack** (one throw per clip: the game plays the whole clip in 1.8 s, about twice as fast as filmed, and draws the flying
creature itself):

> The Spore Matriarch throws exactly one of the two small brood creatures that hover behind it, one on each side of
> its tail. Right at the start the left one darts forward past its body, level and not downward, and is gone from the
> picture within the first second without reaching the edge of the frame. The Matriarch jerks with the throw and
> settles. Then a new small creature grows out of a glowing green bud at the empty place, until both hover there again
> exactly as at the start. The right one stays in its place the whole time. No fireball, no muzzle flash, no smoke,
> nothing falls to the ground. Static locked-off camera, no camera movement, no zoom, no cuts. The background stays a
> perfectly flat uniform neutral mid-grey (#808080) throughout: no floor, no shadows, no gradient, no lighting
> changes. The subject stays in place, keeps its size and its 3/4 view toward the lower right. Stylized hand-painted
> game art exactly like the start frame. Seamless loop: the last frame matches the first.

If "gone without reaching the edge" does not work, let the thrown creature dissolve in a short green glow just in front of the
Matriarch's head.

**Delivery** as §0.4: first both takes of each clip, the new keyframes and a labelled side-by-side video with today's clips
under `compare/2026-12-22-brood/`; after the owner's choice, matte the chosen ones and commit them as retakes under their
usual names, keyframes included. The damaged clip stays as it is.

### 0.7 Workers that carry minerals or gas (owner, 2026-12-23)

**Delivered and taken in** for `welder_drone`, `nectar_worker` and `ghoul_thrall` (media repository `d112a22b`, takes in Q0286):
their atlases `<slug>-minerals` and `<slug>-gas`, shown while a worker carries and walks.

**Open: `grav_harvester`, both loads.** The delivered clips are not taken in: the load sits below and right of the drone,
outside the circle a bubble shows, so in the game only a sliver of it is seen. Wanted: two new keyframes and two clips
(2 takes each), the drone at the same size and place as before, the load **in front of the eye and overlapping the hull**, the
whole load within 1,000 px of the centre of the 2720 × 1530 keyframe (37 % of its width, also throughout the clip). This
replaces the `grav_harvester` cell of the table below ("just in front of and below the eye"): the eye may be partly hidden.

When this was asked, a worker looked the same with and without a load. Wanted: each of the four workers moving with a
load of minerals and with a load of gas. Google Flow with free credits only: 8 keyframes and 8 clips with 2 takes each, about
192 credits. If they run out, do `welder_drone` and `nectar_worker` first.

**The load must be read at a glance.** A worker is only some 40 to 60 pixels high in battle (our estimate), so the load is large, bright
and of one simple shape: about a third as wide as the body, in front of it or above it, never hidden behind it.
- **Minerals:** one cluster of three or four thick, glowing **cyan-blue crystals**, as the mineral fields in the game.
- **Gas:** one round container full of glowing **bright green gas**, as the geysers in the game.

The two must differ in shape as well as in colour: spiky against round.

| Worker | Minerals | Gas |
|---|---|---|
| `welder_drone` (Welder Drone) | the claw arm holds the crystals up in front of the chest | the claw arm holds a round metal canister with a large green window at the same place |
| `grav_harvester` (Levitation Drone) | the crystals float just in front of and below the eye, held by a thin violet beam | a green ball of gas in a clear shell floats at the same place |
| `nectar_worker` (Forager Ant) | the crystals held high between the mandibles | a round, clear, green glowing drop held high between the mandibles; the amber sac on its back stays as it is |
| `ghoul_thrall` (Ghoul Thrall) | hugs the crystals to its chest with both arms, the pickaxe hangs on its belt | hugs a round glass flask in an iron cage, glowing green, to its chest |

**Keyframes** (8, from `raw/keyframes_g3/<slug>_walk.png` as the reference, transparent background), named `<slug>-minerals.png` and
`<slug>-gas.png`: "The same creature (robot), same design, size, position and 3/4 view, now carrying a load: *(the cell of the table)*. The
load is large, bright and clearly visible from far away, about a third as wide as the body. Nothing else changes." If the load does
not fit, make worker and load smaller together, equally in both keyframes of a worker. Nothing touches a frame edge.

**Clips** (Flow Frames mode, the load's keyframe as start and end, §1's clip format), named `<slug>-minerals_walk` and `<slug>-gas_walk`:

> The *(name)* *(movement)* on the spot toward the lower right, carrying *(the load, in the words of the table)*. The load
> stays in the same place on the body the whole time, whole and never dropped, thrown, eaten or used up. It moves only a
> little with each step. *(glow)* No firing, no tools at work, no speed lines. Static locked-off camera, no camera movement,
> no zoom, no cuts. The background stays a perfectly flat uniform neutral mid-grey (#808080) throughout: no floor, no
> shadows, no gradient, no lighting changes. The subject stays in place, keeps its size and its 3/4 view toward the lower
> right. Stylized hand-painted game art exactly like the start frame. Seamless loop: the last frame matches the first.

- *(movement)*: the drones "flies fast, leaning into its flight, thrusters burning steadily"; the ant "runs fast, its six legs in two
  groups of three, eight full strides in the clip, lifted high and kicking back hard"; the ghoul "runs bent forward under the weight,
  eight full strides in the clip". A run, not a walk, as in §0.2; use what worked in the chosen variant I.
- *(glow)*: minerals "The crystals glow steadily." Gas "The green gas swirls slowly inside its container and none leaks out."

**Not wanted now:** Idle with a load. After the owner's choice we ask for it from the same keyframes. No attack, cast or damaged clips
with a load.

**Delivery** as §0.4: both takes of each clip, the keyframes and `log.md` under `compare/2026-12-23-carry/`, and one labelled video for each worker
with today's walk, minerals and gas side by side, once at normal size and once with the worker about 50 pixels high. After the owner's
choice, matte the chosen ones (the plates must keep the load and its glow whole) and commit clips, keyframes, log lines, prompts and
plate sets under the names above. Taking them in, and showing them while a worker carries, is this project's work (done).

---

## 1. The rules every clip follows

These are the rules the g3 run already follows; [`../guides/media-pipeline.md`](../guides/media-pipeline.md) and
[`README.md`](README.md) §5 are the full text.

**Files in the media repository** (generation `g3`):

| What | Path |
|---|---|
| clip | `raw/videos_g3/<slug>_<state>.mp4` |
| keyframe (2K RGBA PNG, 2720×1530 for the g3 run) | `raw/keyframes_g3/<slug>_<state>.png` |
| grey-flattened start picture (what Flow was given) | not committed: `flow/flatten_g3.py` remakes it from the keyframe pixel for pixel (`raw/keyframes_g3/README_grey.md`); the log names it `grey/<slug>_<state>.png` |
| generation log, one line per attempt | `raw/videos_g3/log.md`: `<stem>.mp4 \| <model> (<generator>) \| <picture> start+end \| <time> \| <note>` |
| clip prompt | `prompts/clips_g3.json`: `{ "<stem>": { "prompt": "..." } }`; the prompt must end with the g3 sentence of `media_style.ron`, or with one its `state_texts` registers for the clip's state (Walk: a gallop, whose body moves) |
| plate set | `plates/g3/<stem>/<plate-set id>/` with `plates.ron` and `alpha/000000.png` … (one 8-bit plane per frame) |
| matting script and log | `matting/runs/g3/` |

State words in file names: `idle`, `walk`, `attack`, `cast`, `construct` (the Constructing state), `damaged`.

**Clip format** (checked by `import-handin`; refused otherwise): H.264, 1280×720, 24 fps, 4 s (96 frames, within
0.25 s), with a sound track; flat #808080 backdrop; static camera; the subject keeps its size and place; 3/4 view toward
the lower right.

**Start and end pictures (Flow Frames mode):**

| State | Start and end picture | Loop |
|---|---|---|
| Idle, Walk, Damaged | the state's own grey keyframe as start and end | seamless loop: last frame matches the first |
| Construct | the construct keyframe as start and end | plays once over the build, holds its last frame |
| Attack | the **Idle** keyframe as start and end, or the unit's own `<slug>_attack` keyframe as both when its weapon stays raised between shots | plays once |
| Cast | the **Idle** keyframe as start and end (no cast keyframe) | plays once |

Prompt rules: every attack or cast prompt says close range or projectile, as the unit's weapon data say; flyers get no
speed lines or air streaks; the whole effect stays inside the frame (an effect cut at a frame edge is refused, which
is why the first six `twin_soul_avatar_attack` clips failed, §4).

**Minor edge contact (owner decision of 2026-12-17).** A mode clip in which only debris, sparks or a flash touch a
frame edge for a few frames, and which passes matting, is kept. The media repository's `raw/videos_g3/log.md` lists
the edge contact of every kept clip (for example "Earth touches the edges in enter (top 8)"). A clip whose subject or
main effect is cut at an edge is still rejected, unless the owner accepts that clip by name: `spore_matriarch` idle, walk
and attack of `ad53bb80`, whose wing tip touches the top edge and whose thrown brood leaves at the right edge (Q0144).

**Matting:** `tools/matting/run matte --clip <media>/raw/videos_g3/<stem>.mp4 --source matanyone2_haze
--plates-root <plates store>/g3 --seed-mask <the clip's start keyframe>` (run from a checkout of this repository, with
`MATTING_ASSET_BAKER` set to a built `asset_baker`), then copy the accepted set with `cp -a` to
`<media>/plates/g3/<stem>/<id>/`, as `matting/runs/g3/redo11.sh` did. The set must pass `asset_baker plates verify`
(P-1 to P-9).

**Delivery:** commit the clip, keyframe, log line, prompt, plate set and matting log to the media
repository, push it to its `main`, and give this project the commit hash. That is the whole hand-off. This project's
agents then run, for each clip:

```text
asset_baker import-handin --media <checkout> --clip <slug>_<state> --agent "<who ran Flow>" \
    --ledger docs/evidence/veo/ledger.jsonl
asset_baker bake-unit-videos --unit <slug> --idle <checkout>/raw/videos_g3/<slug>_idle.mp4 [--walk …] [--attack …] \
    [--constructing …] [--cast …] --videos-dir <checkout>/raw/videos_g3 \
    --plates idle=<checkout>/plates/g3/<slug>_idle/<id> … \
    --media-source <checkout>=<commit> --ledger docs/evidence/veo/ledger.jsonl
asset_baker audit-media --strict --ledger docs/evidence/veo/ledger.jsonl --report <file>
tools/media_verify/run
```

An identity ships whole: every state it publishes needs an accepted clip and plate set before its atlas is baked.

---

## 2. Mode atlases

A unit with a catalog mode can show a separate **mode atlas** `<slug>-<mode>` while it is in that mode: the states it
shows in the mode plus two morphs, `enter` (default stance into the mode) and `leave` (back). Without one the client
shows the unit's default atlas in the mode (`client::media`); with one, the atlas must hold every slice its mode
needs (`asset_baker::mode_media::required_mode_slices`):

- `Idle` always; `Walk` if the mode can move; `Attack` if the unit is armed in the mode; `Cast` if it harvests or
  builds;
- `Enter` and `Leave` always.

**Owner decision of 2026-12-16:** all of `assets/videos/` left the game repository. The only atlases baked from
those clips are the two shipped mode atlases, `burrow_scorpion-burrowed` and `railgun_crawler-siege_mode` (Veo,
before g3, not grey-matted). They are sanctioned interim placeholders (`mode_atlases` in
`assets/media/interim_placeholders.ron`) until atlases baked from their g3 mode clips replace them. Every other mode
has no atlas on `main` today.

**Delivered (2026-12-17):** the media repository holds the mode keyframes, clips, prompts and plate sets of rows 1 to
27 below (107 slices, each with an accepted plate set); the status column names each row's commit. None of them can
be taken in yet (hand-in v2 for mode slices, below).

### 2.1 How a mode's clips chain (from `media_style.ron`, `modes`)

| Slice | File stem (proposed, as the old clips were named) | Start picture | End picture | Loop |
|---|---|---|---|---|
| mode keyframe | `<slug>-<mode>.png` | made from the Idle keyframe (same design, size, view) | | |
| enter | `<slug>-<mode>_enter` | Idle keyframe | mode keyframe | once, holds last frame |
| idle | `<slug>-<mode>_idle` | mode keyframe | mode keyframe | seamless loop |
| walk | `<slug>-<mode>_walk` | mode keyframe (or a mid-stride mode keyframe) | same | seamless loop |
| attack | `<slug>-<mode>_attack` | mode keyframe | mode keyframe | once |
| cast | `<slug>-<mode>_cast` | mode keyframe | mode keyframe | once |
| leave | `<slug>-<mode>_leave` | mode keyframe | Idle keyframe | once, holds last frame |

Prompt texts exist in `assets/catalog/media_style.ron` (`modes`) only for `railgun_crawler`/`siege_mode` and
`burrow_scorpion`/`burrowed`; they are a good model for the others. The siege mode needs extra room above the hull
(its prompt reframes the start picture to 70 %, `reframe`); a mode whose pose leaves the frame needs the same.

**Built by plan [`2026-12-17-mode-handin-v2`](../plans/2026-12-17-mode-handin-v2.md) WP1–WP2: the hand-in and
bake of g3 mode clips.** `import-handin --media` takes a `<slug>-<mode>_<slice>` stem and writes one
`external_mode_clip_downloaded` ledger line; `bake-mode-videos` finds each clip's origin in that line, bakes from
the checkout with its plate sets and records where the clips, plate sets and reframed start picture are in the
media repository; `verify-media` checks them at the pinned commit. The names above are kept; the plan's §4 and §8
are the full request. The commands, run from this repository against a checkout of the media repository at the
delivered commit:

```text
asset_baker import-handin --media <checkout> --clip <slug>-<mode>_<slice> --agent "<who ran Flow>" \
    --ledger docs/evidence/veo/ledger.jsonl
asset_baker bake-mode-videos --unit <slug> --mode <mode> \
    --videos-dir <checkout>/raw/videos_g3 --keyframes-dir <checkout>/raw/keyframes_g3 \
    --plates idle=<checkout>/plates/g3/<slug>-<mode>_idle/<id> --plates enter=… --plates leave=… [--plates attack=…] \
    --media-source <checkout>=<commit> --ledger docs/evidence/veo/ledger.jsonl
asset_baker audit-media --strict --ledger docs/evidence/veo/ledger.jsonl --report <file>
tools/media_verify/run --rebake all
```

**How they were made.** Rows 1 to 4 were made in Flow (Omni 1.2 Flash, Flow's `/animate` command, `flow/clips_v2.py`).
Rows 5 to 27 were made through the Vertex AI Interactions API with Omni 1.2 Flash (the media repository's
`flow/omni_api.py`, which sends the request of this repository's `omni_client.rs`) while Flow had no credits: 98
paid starts of 45 cents, $44.10, listed one per row with their interaction ids in the media repository's
`raw/videos_g3/api_spend.md` (one start, `grave_burrower-burrowed_leave` attempt 1, failed on Google's side and was
charged). They are recorded in this repository's ledger as `external_paid_start` lines (`asset_baker
record-external-spend`), so the total budget of `assets/media/veo_budget.ron` counts them: $181.10 spent of $230.00
on 2026-12-18. The mode keyframes and mode prompts are commit `ab0125b0`.

### 2.2 Every mode and the slices it needs

Computed from the catalog with `required_mode_slices` on `5ff2d790` (the catalog's modes are unchanged on
`facc46ab`). Analogue names are from the catalog's comments and the Coven derivation. "Delivered" names the media
commit that holds the row's clips and plate sets; the mode hand-in v2 (plan `2026-12-17-mode-handin-v2`) takes them
in, rows 1 and 2 first (WP4), then the rest in batches (WP5).

| # | Identity slug | Faction | Mode | Analogue | Slices needed | Status |
|---|---|---|---|---|---|---|
| 1 | `railgun_crawler` | automaton_directorate | `siege_mode` | Siege Tank, sieged | idle, attack, enter, leave | delivered `01de620a` (Flow); **shipped** (mode hand-in v2 WP4, pinned `239df1a4`), the retained placeholder retired |
| 2 | `burrow_scorpion` | sylvan_swarm | `burrowed` | Lurker, burrowed | idle, attack, enter, leave | delivered `f07b4e2c` (Flow); **shipped** (mode hand-in v2 WP4, pinned `239df1a4`), the retained placeholder retired |
| 3 | `rhino_beetle` | sylvan_swarm | `burrowed` | Roach | idle, walk, attack, enter, leave | delivered `d1685076` (Flow); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 4 | `nectar_worker` | sylvan_swarm | `burrowed` | Drone | idle, attack, cast, enter, leave | delivered `05decda7` (Flow); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 5 | `razor_mantis` | sylvan_swarm | `burrowed` | Zergling | idle, attack, enter, leave | delivered `8afad7af` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 6 | `volatile_tick` | sylvan_swarm | `burrowed` | Baneling | idle, attack, enter, leave | delivered `514b4bc6` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 7 | `mortar_stag` | sylvan_swarm | `burrowed` | Ravager | idle, attack, enter, leave | delivered `a811074f` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 8 | `thorn_viper` | sylvan_swarm | `burrowed` | Hydralisk | idle, enter, leave | delivered `2b10ded3` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 9 | `stag_behemoth` | sylvan_swarm | `burrowed` | Ultralisk | idle, attack, enter, leave | delivered `115e7243` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 10 | `hive_matron` | sylvan_swarm | `burrowed` | Queen | idle, enter, leave | delivered `64e01f3a` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 11 | `mycelium_shaman` | sylvan_swarm | `burrowed` | Infestor | idle, walk, enter, leave | delivered `5285f608` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 12 | `moss_seedpod_dome` | sylvan_swarm | `burrowed` | Creep Tumor (**unverified**) | idle, enter, leave | delivered `7d6549e4` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 1, pinned `239df1a4`) |
| 13 | `ghoul_thrall` | nocturne_coven | `burrowed` | Drone | idle, attack, cast, enter, leave | delivered `fd04d911` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 14 | `crypt_stalker` | nocturne_coven | `burrowed` | Zergling | idle, attack, enter, leave | delivered `239df1a4` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 15 | `blighted_bloater` | nocturne_coven | `burrowed` | Baneling | idle, attack, enter, leave | delivered `1ff2ec8f` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 16 | `necro_mortar` | nocturne_coven | `burrowed` | Ravager | idle, attack, enter, leave | delivered `2206f57c` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 17 | `bone_juggernaut` | nocturne_coven | `burrowed` | Roach | idle, walk, attack, enter, leave | delivered `1c3d3c04` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 18 | `blood_spitter` | nocturne_coven | `burrowed` | Hydralisk | idle, enter, leave | delivered `3c2399da` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 19 | `grave_burrower` | nocturne_coven | `burrowed` | Lurker | idle, attack, enter, leave | delivered `99cba7f0` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 20 | `abomination_behemoth` | nocturne_coven | `burrowed` | Ultralisk | idle, attack, enter, leave | delivered `58bae6a4` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 21 | `vampire_matriarch` | nocturne_coven | `burrowed` | Queen | idle, enter, leave | delivered `547a2258` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 22 | `necro_acolyte` | nocturne_coven | `burrowed` | Infestor | idle, walk, enter, leave | delivered `1a60e6a7` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 23 | `grave_cairn` | nocturne_coven | `burrowed` | Creep Tumor (**unverified**) | idle, enter, leave | delivered `f5071b93` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 2, pinned `239df1a4`) |
| 24 | `colossus_mech` | automaton_directorate | `high_impact` | Thor, High Impact Payload | idle, walk, attack, enter, leave | delivered `65ff1824` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 3, pinned `239df1a4`) |
| 25 | `vector_interceptor` | automaton_directorate | `assault_mode` | Viking, landed | idle, walk, attack, enter, leave | delivered `7446c9bc` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 3, pinned `239df1a4`) |
| 26 | `sky_bastion` | automaton_directorate | `defender_mode` | Liberator, Defender Mode | idle, attack, enter, leave | delivered `b8638a70` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 3, pinned `239df1a4`) |
| 27 | `stealth_eye_orb` | cosmic_enclave | `surveillance` | Observer, Surveillance Mode | idle, enter, leave | delivered `64dbb86d` (Vertex API); **shipped** (mode hand-in v2 WP5 batch 3, pinned `239df1a4`) |
| 28 | `specter_android` | automaton_directorate | `cloaked` | Ghost, cloaked | idle, walk, attack, enter, leave | not made: the owner has not asked for it (below) |
| 29 | `cloak_gunship` | automaton_directorate | `cloaked` | Banshee, cloaked | idle, walk, attack, enter, leave | not made: the owner has not asked for it (below) |

Notes:

- **Optional except rows 1 and 2.** Rows 1 to 27 are shipped (rows 1 and 2 in WP4, the Swarm burrowed rows 3 to 12 in
  WP5 batch 1, the Coven burrowed rows 13 to 23 in WP5 batch 2, the Directorate and Enclave stances of rows 24 to 27
  in WP5 batch 3). No catalog mode is without its own atlas any more.
- **Cloaked (rows 28, 29):** the cloak is drawn by the client's shader on the default atlas, so separate cloaked clips
  probably add nothing. They are not made; make them only if the owner asks.
- **Burrowed structures (rows 12, 23):** a structure that sinks into the ground. Its burrowed Idle is a mound, as the
  scorpion's is.
- **No damaged mode slices.** The damaged-media plan leaves them out (its O-2), so none are needed.

---

## 3. Damaged clips

Plans: [`../plans/2026-12-16-damaged-media-state.md`](../plans/2026-12-16-damaged-media-state.md) (§9 is the owner's
hand-off, Amendment 1 the companion atlas) and
[`../plans/2026-12-16-flipbook-media-memory.md`](../plans/2026-12-16-flipbook-media-memory.md) (§10 is the owner's
hand-off, Amendment 1 the play-scale bars and the BC7 fallback). Both are on `main`. The owner answered Q0236
(threshold and layout: the defaults, a separate companion atlas) and Q0237 (memory budget and frames: 4096 MiB
target, 48 frames per clip, KTX2 only in this repository and PNG masters in the media repository) on 2026-12-17;
Q0240 (BC7 acceptance and fallback) is open with its default.

### 3.1 What a damaged clip is

One damaged clip per identity: a **damaged Idle**, a stationary loop of the identity burning and smoking ("Small
flickering fires burn, dark grey smoke rises, sparks and embers drift. It does not fire."), started and ended on its
own `<slug>_damaged.png` keyframe. No damaged walk, attack, cast or construct clip is asked for. A later plan may add
`<slug>_damaged_<state>.mp4`; do not make those now.

### 3.2 What exists

Every one of the 150 catalog identities has `raw/videos_g3/<slug>_damaged.mp4`, its keyframe, its log line, its
prompt and a damaged plate set `plates/g3/<slug>_damaged/<id>/`. The last 15 plate sets (`blighted_bloater_shroud`,
`burial_shroud`, `crypt_grub`, `dread_nosferatu_shroud`, `grave_burrower_shroud`, `grave_cairn`,
`moss_seedpod_dome`, `napalm_brawler`, `necro_mortar_shroud`, `shadow_maw`, `soul_ferry`, `soul_ferry_shroud`,
`star_dreadnought`, `tunnel_maw_dome`, `twin_soul_avatar`) are media commit `aa67ea03`.

### 3.3 What the pipeline can deliver now

**Nothing more is needed for damaged clips.** All 150 are delivered; none can be taken in or baked until the
damaged plan's WP1 and WP2 land (§3.4). Clips stay 4 s, 96 frames, 1280×720. The frames per state and the **BC7 /
KTX2** GPU files are made by the baker from the same clip and plate set, picked and encoded at bake time. Do not
change the clip format, frame count or resolution for them.

### 3.4 What is not built yet (so not usable now)

| Part | Planned in | State on `main` |
|---|---|---|
| `import-handin --clip <slug>_damaged` | damaged plan WP2 | **not built yet**: refused today ("names no animation state") |
| `bake-unit-videos --companion damaged --damaged <clip> --plates damaged=<set>`, writing the companion atlas `assets/textures/<slug>.damaged.png` / `.flipbook.ron` / `.provenance.ron` | damaged plan WP1, WP2 (Amendment 1) | **not built yet** |
| `SliceKey::Damaged`, the `damaged` map in manifest and provenance | damaged plan WP1 | **not built yet** |
| `assets/catalog/damaged_look.ron` (threshold, default: below 1/3 of life, back at 0.40, Q0236) and the client switch | damaged plan WP3 | **not built yet** |
| More frames per slice (`media_style.ron` `frame_budget`; the plan's text says 24, the owner's answer to Q0237 (b) is 48) | memory plan WP1 | **not built yet**: atlases hold 8, 10 or 16 frames per state today |
| KTX2, BC7 sRGB with mips (`<slug>.ktx2`, `encode-gpu`), trimming, budget tiers (`media_budget.ron`) | memory plan WP1 to WP5 | **not built yet** |

Until these land, a damaged clip is made and matted but cannot be taken in or baked. When they land, the hand-in is
the same `import-handin --media … --clip <slug>_damaged` as for any clip, and the bake writes only the companion atlas.
The identity's own atlas, and its approved sheets, are not re-baked.

---

## 4. Interim placeholders

An interim placeholder is an identity whose atlas is a byte copy of another identity's (its donor), audited
`InterimPlaceholder` and labelled in the client. Each one is waiting for its own media.

**On `main` (`assets/media/interim_placeholders.ron`): none.** The last one, `twin_soul_avatar` (the Archon analogue,
cosmic_enclave, which showed `colossus_mech` under Q0227 (b)), was retired on 2026-12-18. Its Attack clip and plate set
are media commit `81b17f12`: after six rejected generations (the psionic lightning left the frame at the bottom or
right), the seventh, made with Flow's `/animate` command and a new prompt (a compact violet pulse ring held around its
own body), passed matting. Its Idle and Walk plate sets are `fbf0bbbe`. Its atlas was baked from the media repository
at `239df1a4` (Idle, Walk, Attack), its entry and the Cosmic Enclave's grant left the list in the same commit, and
`audit-media --strict` grades it `Verified`. It donated to no one, so no placeholder was reinstalled.

**Retained mode atlases.** None remain: `burrow_scorpion-burrowed` and `railgun_crawler-siege_mode` were pre-g3
atlases kept on the list (owner decision of 2026-12-16) until mode hand-in v2 WP4 replaced them with g3 bakes of
their delivered clips (§2, rows 1 and 2).

---

## 5. Other known gaps

| Item | Source | Who makes it | What is wanted | State |
|---|---|---|---|---|
| **Repair Shuttle Attack** `raw/videos_g3/repair_shuttle_attack.mp4` (automaton_directorate; Medivac analogue) | Q0238 (branch `heal-build`, `fa1f3968`), default (a): next media batch | media pipeline | One attack clip of its heal: "a concentrated emerald nanite healing beam", starting and ending on the grey-flattened `repair_shuttle_idle` keyframe. The beam must stay in the frame with **no second unit** in it; the catalog's old text "bathing allied combat android" breaks the one-subject rule and should not be sent as it is. Projectile vs. close range: a beam at range (**unverified** wording). Plus its plate set. | **Delivered and shipped** (media commit `81b17f12`, the second Flow `/animate` attempt; the first was rejected because a beam ran to the bottom edge). Owner answered Q0238 (b) on 2026-12-21: recorded by `import-handin` and baked into `repair_shuttle`'s atlas from media commit `239df1a4` (branch `media-q0238`, heal plan Amendment 3); every mobile healer now publishes Attack. |
| **Neutral map objects** `mineral_field`, `gas_geyser`, `observation_tower` (stills with real alpha) | plan `2026-12-16-neutral-images-with-alpha`, branch `neutral-build` (`f5bab48f`), Amendment 1 | **this project's agents**, through the Gemini API (Nano Banana 3, transparent background) | Done: 13 candidates in `~/scratch/neutral-build/raw/neutral_g3/` on the project VM (ledger lines 1940 to 1969). | **Done and shipped** (2026-12-28): mineral c1 to c4 as four variants, gas c3, tower c1, baked by `bake-sprite` into `assets/textures/map_entities/`. Open for the **media repository's owner**: file the 13 downloads of `~/scratch/neutral-build/raw/neutral_g3/` unchanged under `raw/neutral_g3/`, with `prompts/neutral_g3.json` as `prompts.json` (patch: `~/scratch/neutral-build/media-repo.patch`). Until then the six records say `commit: None` and `verify-media` reports them as not re-baked; after it, an agent runs `bake-sprite --media-source` again, which gives the same bytes. |
| **Map-look images**: 33 images (8 opaque tileable ground and cliff textures, 7 alpha decals, 18 alpha doodad sprites), names in plan `2026-12-16-map-look` D-11 | plan `2026-12-16-map-look`, branch `map-look-build` | **this project's agents**, through the Gemini API (route V of D-13) | Nothing from the pipeline unless the API's alpha fails its comparison (D-13): then the 25 alpha images come to the pipeline as a Flow hand-in (route F), and this page will list them. | Agents generate them; the raw images go to the media repository under `raw/map_look_v1/<name>/<attempt>.png`, and the media repository's owner pushes them. |

Nothing else is missing: on `main`, every state that each of the 150 identities publishes has a g3 clip and an
accepted plate set in the media repository, and every identity ships its own g3 atlas. DESIGN.md's media coverage
row says the same: 150 of 150 identities ship g3 atlases, and so do the two shipped mode atlases.

---

## 6. Summary: what is still open

Every item of §2 to §5 asked of the media pipeline is delivered except the cloaked mode clips, which were not asked for.
What remains:

| Item | Who | State |
|---|---|---|
| Demo units: 14 run clips to compare (`rhino_beetle`, `razor_mantis`), 8 new attack clips (§0) | media pipeline, Flow credits only | **taken in** (`ad53bb80`, 2026-12-23) |
| `spore_matriarch` Idle, Walk and Attack with its two escorts, 6 clips (§0.6, Q0144) | media pipeline, Flow credits only | **taken in** (`ad53bb80`, 2026-12-23) |
| Cloaked mode clips, rows 28 and 29 (§2) | media pipeline | **only on the owner's request**; not made |
| Mode clips of rows 1 to 27 (§2) | this project | delivered (`01de620a` … `64dbb86d`, keyframes `ab0125b0`); rows 1 and 2 shipped by the **mode hand-in v2**'s WP4 (the two retained mode atlases retired); rows 3 to 27 are taken in by its WP5 batches |
| 150 damaged clips and plate sets (§3) | this project | delivered (last plate sets `aa67ea03`); waiting for the damaged plan's WP1 and WP2 |
| Neutral map objects (§5): shipped | the media repository's owner | file the 13 downloads under `raw/neutral_g3/` |
| Map-look images (§5) | this project's agents | generated through the Gemini API; nothing from the pipeline unless the API's alpha fails (route F) |

When a new item is delivered, send the media repository commit. This project's agents import, bake and audit it, and
update this page.
