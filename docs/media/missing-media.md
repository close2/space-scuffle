# Missing media: what the media pipeline should make next

This page is the one list of media the game still lacks, for the agent that runs the owner's media pipeline (the media
repository `close2/space-scuffle-media-pipeline`, Google Flow with Nano Banana 3 and Omni 1.2 Flash, MatAnyone 2
matting). It says, for each missing item, which identity and state it is, how the files are named, what format they
must have, where they go, and which command takes them in. From now on that agent makes media on request of this
project; this page is the request.

Checked on 2026-12-16 against `main` at `5ff2d790` (catalog, atlases, `assets/media/interim_placeholders.ron`) and
the media repository at `e88bdb60`. Names were checked against the catalog (`assets/catalog/units.ron`,
`structures.ron` and the derived Nocturne Coven rows, loaded by the baker's own loader) and against the media
repository's files. Anything not checked is marked **unverified**; anything that cannot be taken in yet is marked
**not built yet**.

Faction slugs: `automaton_directorate` (Terran analogue), `cosmic_enclave` (Protoss analogue), `sylvan_swarm` (Zerg
analogue), `nocturne_coven` (a fourth faction derived from the Swarm rows).

## Contents

1. [The rules every clip follows](#1-the-rules-every-clip-follows)
2. [Mode atlases (sieged, burrowed, cloaked, ...)](#2-mode-atlases)
3. [Damaged clips](#3-damaged-clips)
4. [Interim placeholders](#4-interim-placeholders)
5. [Other known gaps](#5-other-known-gaps)
6. [Summary: what to make first](#6-summary-what-to-make-first)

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
| clip prompt | `prompts/clips_g3.json`: `{ "<stem>": { "prompt": "..." } }`; the prompt must end with the g3 sentence of `media_style.ron` |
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
| Attack, Cast | the **Idle** keyframe as start and end (no attack or cast keyframe) | plays once |

Prompt rules: every attack or cast prompt says close range or projectile, as the unit's weapon data say; flyers get no
speed lines or air streaks; the whole effect stays inside the frame (an effect touching a frame edge is refused at
matting, which is why `twin_soul_avatar_attack` failed, §4).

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

**Owner decision of 2026-12-16:** all of `assets/videos/` leaves the game repository (branch `repo-shrink`). The only
atlases baked from those clips are the two shipped mode atlases, `burrow_scorpion-burrowed` and
`railgun_crawler-siege_mode` (Veo, before g3, not grey-matted). They stay as sanctioned interim placeholders until
g3 mode clips replace them. Every other mode has no atlas at all today.

### 2.1 How a mode's clips chain (from `media_style.ron`, `modes`)

| Slice | File stem (proposed, as the old clips were named) | Start picture | End picture | Loop |
|---|---|---|---|---|
| mode keyframe | `<slug>-<mode>.png` | a transparent still made from the Idle keyframe (same design, size, view) | | |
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

What the plan fixes beyond the table:

- **The mode keyframe** `raw/keyframes_g3/<slug>-<mode>.png` is a transparent still made with Nano Banana from the
  Idle keyframe (as ingredient), not the enter clip's last frame: the matting seed mask needs a transparent picture
  (plan D-6, Q0239 (b)). An optional mid-stride mode keyframe for Walk is `<slug>-<mode>_walk.png`.
- **Two pictures in one log line.** The enter and leave clips start and end on different pictures. Their log line's
  picture column is `grey/<start>.png start, grey/<end>.png end` (comma, one space); enter is
  `grey/<slug>_idle.png start, grey/<slug>-<mode>.png end`, leave the reverse. Every other mode clip uses
  `grey/<slug>-<mode>.png start+end` (plan D-4, D-5).
- **A reframed mode** (today only `railgun_crawler`/`siege_mode`) uses `raw/keyframes_g3/<slug>-<mode>_reframed_idle.png`
  in place of the Idle keyframe. Make it with `asset_baker reframe-mode-picture --unit <slug> --mode <mode>
  --keyframes-dir raw/keyframes_g3` (a transparent margin; plan D-7), log it in `raw/keyframes_g3/log.md`, and make
  the mode keyframe from it, so both have the reframed scale.
- **Matting seed mask:** the clip's start keyframe: the Idle (or reframed Idle) keyframe for enter, the mode keyframe
  for every other slice.
- **Prompts** go in `prompts/clips_g3.json` under the stem and end with the g3 sentence, as for every clip.

### 2.2 Every mode and the slices it needs

Computed from the catalog with `required_mode_slices` on `5ff2d790`. Analogue names are from the catalog's
comments and the Coven derivation.

| # | Identity slug | Faction | Mode | Analogue | Slices needed | Status |
|---|---|---|---|---|---|---|
| 1 | `railgun_crawler` | automaton_directorate | `siege_mode` | Siege Tank, sieged | idle, attack, enter, leave | interim placeholder (old Veo clips leave the repo); **replace first** |
| 2 | `burrow_scorpion` | sylvan_swarm | `burrowed` | Lurker, burrowed | idle, attack, enter, leave | interim placeholder (same); **replace first** |
| 3 | `rhino_beetle` | sylvan_swarm | `burrowed` | Roach | idle, walk, attack, enter, leave | none; owed under B-378 |
| 4 | `nectar_worker` | sylvan_swarm | `burrowed` | Drone | idle, attack, cast, enter, leave | none; owed under B-378 |
| 5 | `razor_mantis` | sylvan_swarm | `burrowed` | Zergling | idle, attack, enter, leave | none; owed under B-378 |
| 6 | `volatile_tick` | sylvan_swarm | `burrowed` | Baneling | idle, attack, enter, leave | none; owed under B-378 |
| 7 | `mortar_stag` | sylvan_swarm | `burrowed` | Ravager | idle, attack, enter, leave | none; owed under B-378 |
| 8 | `thorn_viper` | sylvan_swarm | `burrowed` | Hydralisk | idle, enter, leave | none; owed under B-378 |
| 9 | `stag_behemoth` | sylvan_swarm | `burrowed` | Ultralisk | idle, attack, enter, leave | none; owed under B-378 |
| 10 | `hive_matron` | sylvan_swarm | `burrowed` | Queen | idle, enter, leave | none; owed under B-378 |
| 11 | `mycelium_shaman` | sylvan_swarm | `burrowed` | Infestor | idle, walk, enter, leave | none; owed under B-378 |
| 12 | `moss_seedpod_dome` | sylvan_swarm | `burrowed` | Creep Tumor (**unverified**) | idle, enter, leave | none |
| 13 | `ghoul_thrall` | nocturne_coven | `burrowed` | Drone | idle, attack, cast, enter, leave | none |
| 14 | `crypt_stalker` | nocturne_coven | `burrowed` | Zergling | idle, attack, enter, leave | none |
| 15 | `blighted_bloater` | nocturne_coven | `burrowed` | Baneling | idle, attack, enter, leave | none |
| 16 | `necro_mortar` | nocturne_coven | `burrowed` | Ravager | idle, attack, enter, leave | none |
| 17 | `bone_juggernaut` | nocturne_coven | `burrowed` | Roach | idle, walk, attack, enter, leave | none |
| 18 | `blood_spitter` | nocturne_coven | `burrowed` | Hydralisk | idle, enter, leave | none |
| 19 | `grave_burrower` | nocturne_coven | `burrowed` | Lurker | idle, attack, enter, leave | none |
| 20 | `abomination_behemoth` | nocturne_coven | `burrowed` | Ultralisk | idle, attack, enter, leave | none |
| 21 | `vampire_matriarch` | nocturne_coven | `burrowed` | Queen | idle, enter, leave | none |
| 22 | `necro_acolyte` | nocturne_coven | `burrowed` | Infestor | idle, walk, enter, leave | none |
| 23 | `grave_cairn` | nocturne_coven | `burrowed` | Creep Tumor (**unverified**) | idle, enter, leave | none |
| 24 | `colossus_mech` | automaton_directorate | `high_impact` | Thor, High Impact Payload | idle, walk, attack, enter, leave | none |
| 25 | `vector_interceptor` | automaton_directorate | `assault_mode` | Viking, landed | idle, walk, attack, enter, leave | none |
| 26 | `sky_bastion` | automaton_directorate | `defender_mode` | Liberator, Defender Mode | idle, attack, enter, leave | none |
| 27 | `stealth_eye_orb` | cosmic_enclave | `surveillance` | Observer, Surveillance Mode | idle, enter, leave | none |
| 28 | `specter_android` | automaton_directorate | `cloaked` | Ghost, cloaked | idle, walk, attack, enter, leave | none; probably not wanted (below) |
| 29 | `cloak_gunship` | automaton_directorate | `cloaked` | Banshee, cloaked | idle, walk, attack, enter, leave | none; probably not wanted (below) |

Notes:

- **Optional except rows 1 and 2.** Every row except 1 and 2 shows the default atlas today, which is allowed. Rows
  3 to 23 are the burrowed clips DESIGN.md's B-378 says are still owed. The burrowed stances are currently drawn from
  the unit's own clips with the burrow effects (dig, mound, emerge).
- **Cloaked (rows 28, 29):** the cloak is drawn by the client's shader on the default atlas, so separate cloaked clips
  probably add nothing. Make them only if the owner asks.
- **Burrowed structures (rows 12, 23):** a structure that sinks into the ground. Its burrowed Idle is a mound, as the
  scorpion's is.
- **No damaged mode slices.** The damaged-media plan leaves them out (its O-2), so none are needed.

---

## 3. Damaged clips

Plans: `docs/plans/2026-12-16-damaged-media-state.md` (branch `plan-damaged-media`, `cf2eeea9`; §9 is the owner's
hand-off, Amendment 1 the companion atlas) and `docs/plans/2026-12-16-flipbook-media-memory.md` (branch
`plan-media-memory`, `0abb622c`; §10 is the owner's hand-off). Both are merged together on branch `docs-media-plans`
and are not on `main` yet. Owner questions Q0236 (threshold and layout) and Q0237 (memory budget and frames) are open
on those branches, with defaults.

### 3.1 What a damaged clip is

One damaged clip per identity: a **damaged Idle**, a stationary loop of the identity burning and smoking ("Small
flickering fires burn, dark grey smoke rises, sparks and embers drift. It does not fire."), started and ended on its
own `<slug>_damaged.png` keyframe. No damaged walk, attack, cast or construct clip is asked for. A later plan may add
`<slug>_damaged_<state>.mp4`; do not make those now.

### 3.2 What exists

Every one of the 150 catalog identities has `raw/videos_g3/<slug>_damaged.mp4`, its keyframe, its log line and its
prompt. 135 have a damaged plate set. **15 have no damaged plate set:**

| Identity slug | Faction | Name | Kind | Plate sets they do have |
|---|---|---|---|---|
| `blighted_bloater_shroud` | nocturne_coven | Bloater Shroud | unit (cocoon) | idle |
| `burial_shroud` | nocturne_coven | Burial Shroud | unit (cocoon) | idle |
| `crypt_grub` | nocturne_coven | Crypt Grub | unit | idle, walk |
| `dread_nosferatu_shroud` | nocturne_coven | Nosferatu Shroud | unit (cocoon) | idle, walk |
| `grave_burrower_shroud` | nocturne_coven | Grave Wyrm Shroud | unit (cocoon) | idle |
| `grave_cairn` | nocturne_coven | Grave Cairn | structure | construct, idle |
| `moss_seedpod_dome` | sylvan_swarm | Moss Seedpod | structure | construct, idle |
| `napalm_brawler` | automaton_directorate | Pyre Brawler | unit | idle, walk, attack |
| `necro_mortar_shroud` | nocturne_coven | Plague Mortar Shroud | unit (cocoon) | idle |
| `shadow_maw` | nocturne_coven | Shadow Maw | structure | construct, idle |
| `soul_ferry` | nocturne_coven | Soul Ferry | unit | idle, walk |
| `soul_ferry_shroud` | nocturne_coven | Soul Ferry Shroud | unit (cocoon) | idle, walk |
| `star_dreadnought` | automaton_directorate | Star Dreadnought | unit | idle, walk, attack |
| `tunnel_maw_dome` | sylvan_swarm | Tunnel Maw Dome | structure | construct, idle |
| `twin_soul_avatar` | cosmic_enclave | Twin-Soul Avatar | unit | idle, walk |

### 3.3 What the pipeline can deliver now

1. **The 15 missing damaged plate sets.** Matte `raw/videos_g3/<slug>_damaged.mp4` with the seed mask
   `raw/keyframes_g3/<slug>_damaged.png`, exactly as §1, and commit each set to `plates/g3/<slug>_damaged/<id>/`.
   Push and report the commit. This needs nothing from this project.
2. **Nothing else is needed for damaged clips.** Clips stay 4 s, 96 frames, 1280×720. The **24 frames per state**
   and the **BC7 / KTX2** GPU files are made by the baker from the same clip and plate set: 24 frames is every fourth
   source frame, picked at bake time; KTX2 is encoded from the baked PNG. Do not change the clip format, frame count or
   resolution for them.

### 3.4 What is not built yet (so not usable now)

| Part | Planned in | State on `main` |
|---|---|---|
| `import-handin --clip <slug>_damaged` | damaged plan WP2 | **not built yet**: refused today ("names no animation state") |
| `bake-unit-videos --companion damaged --damaged <clip> --plates damaged=<set>`, writing the companion atlas `assets/textures/<slug>.damaged.png` / `.flipbook.ron` / `.provenance.ron` | damaged plan WP1, WP2 (Amendment 1) | **not built yet** |
| `SliceKey::Damaged`, the `damaged` map in manifest and provenance | damaged plan WP1 | **not built yet** |
| `assets/catalog/damaged_look.ron` (threshold, default: below 1/3 of life, back at 0.40, Q0236) and the client switch | damaged plan WP3 | **not built yet** |
| 24 frames per slice (`media_style.ron` `frame_budget`; `rebake --frames 24`) | memory plan WP1 | **not built yet**: atlases hold 8, 10 or 16 frames per state today |
| KTX2, BC7 sRGB with mips (`<slug>.ktx2`, `encode-gpu`), trimming, budget tiers (`media_budget.ron`) | memory plan WP1 to WP5 | **not built yet** |

Until these land, a damaged clip can be made and matted but not taken in or baked. When they land, the hand-in is
the same `import-handin --media … --clip <slug>_damaged` as for any clip, and the bake writes only the companion atlas.
The identity's own atlas, and its approved sheets, are not re-baked.

---

## 4. Interim placeholders

An interim placeholder is an identity whose atlas is a byte copy of another identity's (its donor), audited
`InterimPlaceholder` and labelled in the client. Each one is waiting for its own media.

**On `main` (`assets/media/interim_placeholders.ron`):**

| Identity slug | Faction | Shows (donor) | Authority | What is missing | What exists |
|---|---|---|---|---|---|
| `twin_soul_avatar` (Archon analogue) | cosmic_enclave | `colossus_mech` | Q0227 (b) | **Attack clip** `raw/videos_g3/twin_soul_avatar_attack.mp4` with its plate set; also its damaged plate set (§3) | idle and walk clips and plate sets (`fbf0bbbe`), damaged clip |

`twin_soul_avatar_attack` was rejected five times (three normal, two with the compact prompt of
`prompts/clips_g3_compact.json`): the psionic lightning reached the bottom or right edge of the frame. Its weapon is
close range. Retry with an effect held well inside the frame. Ideas: a smaller burst kept at the body, the start
picture reframed with more margin as the siege mode was, or the subject kept further from the lower right.
Start and end on the grey-flattened `twin_soul_avatar_idle` keyframe. Once it passes matting, this project bakes all three states, then
deletes the list entry (guide §1 step 10).

**Coming with `repo-shrink`:** `burrow_scorpion-burrowed` and `railgun_crawler-siege_mode` become placeholders
(their own pre-g3 atlases, kept because their clips leave the repository). They need the mode clips of §2, rows 1 and
2.

---

## 5. Other known gaps

| Item | Source | Who makes it | What is wanted | State |
|---|---|---|---|---|
| **Repair Shuttle Attack** `raw/videos_g3/repair_shuttle_attack.mp4` (automaton_directorate; Medivac analogue) | Q0238 (branch `heal-build`, `fa1f3968`), default (a): next media batch | media pipeline | One attack clip of its heal: "a concentrated emerald nanite healing beam", starting and ending on the grey-flattened `repair_shuttle_idle` keyframe. The beam must stay in the frame with **no second unit** in it; the catalog's old text "bathing allied combat android" breaks the one-subject rule and should not be sent as it is. Projectile vs. close range: a beam at range (**unverified** wording). Plus its plate set. | Not usable yet: `repair_shuttle` does not publish Attack on `main`, so `import-handin` refuses the clip until the heal follow-up (Q0238 (a)) publishes it. Make and matte it now; this project takes it in with that follow-up. |
| **Neutral map objects** `mineral_field`, `gas_geyser`, `observation_tower` (stills with real alpha) | plan `2026-12-16-neutral-images-with-alpha`, branch `neutral-build` (`f5bab48f`), Amendment 1 | **this project's agents**, through the Gemini API (Nano Banana 3, transparent background) | Done: 13 candidates in `~/scratch/neutral-build/raw/neutral_g3/` on the project VM (ledger lines 1940 to 1969). | Waiting for the **owner's pick** per object (review sheets in `~/scratch/neutral-build/sheets/`). The picked downloads must then go into the media repository under `raw/neutral_g3/` (with `log.md`, `prompts.json`, `picks.md`), pushed by the owner's side, before `bake-sprite --media-source` runs. Flow is the fallback only if the API result is refused. |
| **Map-look images**: 33 images (8 opaque tileable ground and cliff textures, 7 alpha decals, 18 alpha doodad sprites), names in plan `2026-12-16-map-look` D-11 | plan `2026-12-16-map-look`, branch `map-look-build` | **this project's agents**, through the Gemini API (route V of D-13) | Nothing from the pipeline unless the API's alpha fails its comparison (D-13): then the 25 alpha images come to the pipeline as a Flow hand-in (route F), and this page will list them. | Agents generate them; the raw images go to the media repository under `raw/map_look_v1/<name>/<attempt>.png`, and the media repository's owner pushes them. |

Nothing else is missing: on `main`, every state that each of the 150 identities publishes has a g3 clip and an
accepted plate set in the media repository, except `twin_soul_avatar` Attack (§4). DESIGN.md's media coverage row
says the same: 149 of 150 identities ship g3 atlases, and the mode atlases are not g3.

---

## 6. Summary: what to make first

| Priority | Item | Files per item | Can be taken in today? |
|---|---|---|---|
| 1 | `twin_soul_avatar_attack` (§4) | clip, log line, prompt, plate set | **yes** (`import-handin`, then bake the atlas, retire the placeholder) |
| 2 | 15 damaged plate sets (§3.2) | plate set | stored now; baked once the damaged plan's WP1 and WP2 land |
| 3 | Mode clips of `railgun_crawler`/`siege_mode` and `burrow_scorpion`/`burrowed` (§2, rows 1 and 2) | mode keyframe, 4 clips each, log lines, prompts, plate sets | **yes** (plan `2026-12-17-mode-handin-v2`, WP1–WP2: `import-handin`, `bake-mode-videos`, then retire the placeholder, WP4) |
| 4 | `repair_shuttle_attack` (§5) | clip, log line, prompt, plate set | once the heal follow-up publishes Attack |
| 5 | Burrowed mode clips, rows 3 to 23 (§2) | as row 3 | **yes** (mode hand-in v2; each mode also needs a bake-only `modes` entry, WP5) |
| 6 | Other modes, rows 24 to 27 (§2); cloaked rows 28 and 29 only on request | as row 3 | **yes** (as row 5) |

When an item is delivered, send the media repository commit. This project's agents import, bake and audit it, and
update this page.
