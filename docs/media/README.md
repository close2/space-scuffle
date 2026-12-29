# Media from an outside generator

The owner has an agent outside this repository generate Veo clips and start pictures (pins) with its own free
tokens. This page says how its work comes in, how `asset_baker` checks and records it, and how a clip then reaches
the game. The requests themselves are in the request documents on the branch `veo-media-requests`, which the outside
agent owns:

- `docs/media/veo-video-requests.md` (batch 1): the shared request parameters (§2), the hand-in format (§4), the
  acceptance criteria (§5) and the steps after hand-in (§6);
- `docs/media/veo-video-requests-batch-2.md` (batch 2): the pins and clips of the Cosmic Enclave and the Sylvan
  Swarm, the pin specification (§4) and the pin hand-in format (§7), with its machine-readable twin
  `docs/media/veo-video-requests-batch-2.json`.

**What is still missing** (mode clips, damaged clips, interim placeholders and other known gaps), with names, formats and
the hand-in for each, is listed in [`missing-media.md`](missing-media.md), the request list for the owner's media pipeline.

**What is missing in sound**: [`missing-audio.md`](missing-audio.md), the request list for audio effects. `tools/sounds/take_in.py` takes delivered clips in.

**Map objects as 3D models** (an idea, not decided; the sprites stay): [`map-objects-3d.md`](map-objects-3d.md).
**3D effects** (a proposal; nothing is built): how they are stored and how units ask for them: [`effects-3d.md`](effects-3d.md).

Charter §1.2 applies unchanged: every clip is the untouched file the service returned, and every pin is the untouched
output of an image model, its uniform scale and centre crop to 1280×720, or frame 0 of a real Veo clip.

## 1. The hand-in

The outside agent commits, on `veo-media-requests` and under `docs/media/veo-handin/` only:

```text
docs/media/veo-handin/<slug>/<state>/handin.json      every attempt of one clip, rejected ones included
docs/media/veo-handin/<slug>/<state>/<stem>.mp4       each proposed attempt (1 to 3 files)
docs/media/veo-handin/<slug>/pin/handin.json          every attempt of one start picture
docs/media/veo-handin/<slug>/pin/<slug>_idle.png      the proposed pin, 1280x720
docs/media/veo-handin/<slug>/pin/<slug>_idle.original.<ext>   an image model's original, if it was scaled and cropped
docs/media/veo-handin/<slug>/pin/<stem>.mp4           a Veo seed clip whose frame 0 is the pin
```

The fields of `handin.json` are those of batch 1 §4.3 (clips) and batch 2 §7 (pins). The importer reads them
strictly: an unknown or misspelt field is refused, so that no part of the record is silently ignored. It also reads
two optional fields the request documents do not show:

- **`prompt_variant`** (any attempt): one line saying why the prompt or negative prompt sent deliberately differs from
  the requested text. Without it, any difference is refused. With it, the variant's text, its SHA-256 and the reason
  are recorded, and `review` prints them in capitals beside the clip's contact sheets.
- **`operation_stem`** (a pin attempt of method `veo_seed`): the seed clip's file stem. Without it, the stem is the
  last segment of `operation`, else the `attempt_id`.

## 2. What happens here

Run from the repository root, on a tree with the hand-in merged in. Every command is free and offline: it reads local
files, runs ffprobe and FFmpeg, and appends to the ledger.

1. **Pins first.** For each identity whose pin was handed in:

   ```text
   asset_baker import-handin docs/media/veo-handin/<slug>/pin \
       --ledger docs/evidence/veo/ledger.jsonl \
       --requests docs/media/veo-video-requests-batch-2.json
   ```

   Review the picture against batch 2 §4.4, then install it:

   ```text
   asset_baker install-pin --unit <slug> --pin docs/media/veo-handin/<slug>/pin/<slug>_idle.png \
       --ledger docs/evidence/veo/ledger.jsonl
   ```

   It becomes `assets/ai_keyframes/<slug>_idle.png`. Rerun `asset_baker generate-veo --unit <slug> --dry-run ...`: it
   must show the pin as every clip's start and end.

2. **Clips.** For each clip folder:

   ```text
   asset_baker import-handin docs/media/veo-handin/<slug>/<state> --ledger docs/evidence/veo/ledger.jsonl
   ```

   It imports the attempt marked `proposed` (else the one marked `best_effort`); `--attempt <operation_stem>`
   imports a runner-up instead.

3. **Review, install, bake, audit**, exactly as for a clip of the pipeline (`DESIGN.md` §2, `asset_baker`):
   `asset_baker review --unit <slug> ...`, `asset_baker install-clip --unit <slug> --state <state> --clip
   docs/media/veo-handin/<slug>/<state>/<stem>.mp4 --ledger docs/evidence/veo/ledger.jsonl`,
   `asset_baker bake-unit-videos ... --ledger docs/evidence/veo/ledger.jsonl`, and
   `asset_baker audit-media --strict --ledger docs/evidence/veo/ledger.jsonl --report <file>`. A rejection in review
   is `asset_baker review --unit <slug> --reject <state> --reason "..."`, as for any download.

4. **Evidence.** A batch file `docs/evidence/veo/<date>-batch-<name>.md` lists every attempt of every `handin.json`,
   its verdict and reason, and that it came from an outside generator at no cost to the budget (batch 1 §6 step 7).

## 3. What `import-handin` checks

It refuses, with a typed error (`asset_baker::handin::HandinError`) and without writing anything, when:

- the folder is not `<slug>/<state>` (or `<slug>/pin`) of the identity the record names, the slug is not an exact
  catalog identity, or the identity does not publish the state;
- the record says the work cost this project anything (`cost_to_this_project_usd` other than 0);
- no attempt can be chosen, or the chosen one has no committed file;
- a file the attempt names is missing, or its SHA-256 differs from the recorded one (checked before anything else);
- a clip is not H.264, 1280×720, 24/1 fps, within 0.25 s of the requested duration (`media/veo_request.ron`), with a
  sound track;
- a pin is not a PNG of exactly 1280×720 that passes the pin rules (`check_pin`);
- the recorded `prompt_sha256` is not the hash of the recorded prompt;
- the prompt or negative prompt is not the one the pipeline would send, without a `prompt_variant`. For a clip and a
  seed pin, the requested texts are composed from the catalog and `media_style.ron` at run time, as `generate-veo`
  composes them (the seed's are the Idle clip's). For an image-model pin, the requested prompt is the pin entry of
  the request list given with `--requests` (pin image prompts are request data, not catalog data); the negative
  prompt may be absent, since an image model may take none;
- a clip's start picture is not the identity's installed pin (or is one when the clip is text to video), or an end
  picture was sent that is not that pin;
- an image-model pin that was scaled and cropped is not the scale and centre crop of its committed original, whose
  hash and size must be the recorded ones; or a seed pin is not frame 0 of its seed clip. Both are compared on a grid
  of 64×36 cells, within 8 levels per channel, so that resampling passes and a painted, pasted or recoloured region
  does not;
- the ledger already records the same bytes for the identity and state.

## 4. What is recorded

One ledger line per accepted attempt, appended to `docs/evidence/veo/ledger.jsonl`:

- **`external_downloaded`** (a clip): slug, state, model, prompt text and `prompt_sha256`, negative prompt,
  `prompt_variant`, seed, operation (if any), attempt id, the generator's environment and agent, the generation date,
  the request ID, the start and end pictures' SHA-256, the `handin.json` path and its SHA-256, `cost_usd_cents: 0`,
  and the file's size, SHA-256, duration, frames, size and path.
- **`external_pin_downloaded`** (a pin): the same fields of the request, the method (`image_model` or `veo_seed`), the
  original file's SHA-256, path and size, the transform command, and the pin's size, SHA-256 and path.

Neither is a start request, so neither counts against `assets/media/veo_budget.ron`. Rejected and failed attempts,
which have no committed file, get no ledger line; the batch evidence file lists them from `handin.json`.

A bake of an imported clip records its origin in `<slug>.provenance.ron` as `ExternalVeo` (model, operation, prompt
hash, prompt variant, pictures, generator and the cited ledger line); `audit-media --strict` verifies every field
against that line, as it verifies a `Veo` origin against its `downloaded` line.

## 5. Hand-in v2: grey clips from the media repository

The grey-backdrop clips (style generation `g3`) are made by the owner's Flow pipeline (Google Flow, Omni 1.2 Flash,
Frames mode, the keyframe as start and end frame) and kept with their keyframes, prompts and alpha plates in the
media repository `close2/space-scuffle-media-pipeline` (`assets/media/media_repository.ron` names it once WP-H2 has
landed). Raw media never enter this repository; only the baked atlases and their ledger lines do (plan
`docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7). Hand-in v2 records a clip where it lies, in a
checkout of the media repository.

**The checkout.** Clone the media repository anywhere (for example `~/scratch/media-pipeline`). For generation `<g>`
it holds:

```text
raw/videos_<g>/<slug>_<state>.mp4      the clips (immutable once committed)
raw/videos_<g>/log.md                  the generation log, one line per clip:
                                       <stem>.mp4 | <model> (<generator>) | <picture> start+end | <time> | <note>
raw/keyframes_<g>/<slug>_<state>.png   the keyframes (2K RGBA PNG) the start pictures were flattened from
prompts/clips_<g>.json                 the clip prompts, { "<stem>": { "prompt": "..." } }
plates/<g>/<stem>/<plate-set id>/      the accepted alpha plate sets (WP-H3)
```

The media repository writes `construct` for the Constructing state; any state word that only one state's stem
begins with is read as that state. `damaged` clips are the damaged variants of states (§7).

**1. Record each clip** (free and offline; no `install-clip`, nothing is copied into `assets/`):

```text
asset_baker import-handin --media ~/scratch/media-pipeline --clip <slug>_<state> \
    --agent "<who ran the Flow pipeline>" --ledger docs/evidence/veo/ledger.jsonl
```

`--style-version <g>` names the generation when it is not the current one. The command refuses, writing nothing,
when:

- the stem is not `<catalog slug>_<state word>` of a state the identity publishes;
- the clip is not H.264, 1280×720, 24/1 fps, within 0.25 s of the requested duration, with a sound track;
- the generation log has no entry for the clip, or its last entry (a regenerated clip appends one) does not name its
  model, its generator and its start picture;
- the start picture's keyframe is missing, is not a PNG, or belongs to another identity or another state than the
  clip's own or Idle (a Walk may start on its own mid-stride keyframe, an Attack starts on Idle);
- the prompt list has no prompt for the clip, or the prompt does not carry generation `<g>`'s sentence;
- the ledger already records the clip's bytes for the identity and state.

The `external_downloaded` line it writes has `generator: "other"`, the model and generator from the log, the prompt as
sent (Flow takes no negative prompt), `style_version: "<g>"`, the keyframe file's SHA-256 as the start (and, for
`start+end`, end) picture, `generated_utc: "unrecorded"` (the log keeps no time), the log's path and SHA-256 as the
hand-in record, and a `media` block with the clip's, keyframe's and prompt list's paths in the checkout, the keyframe's
size, the prompt list's SHA-256 and the log entry verbatim.

**2. Matte, bake, audit.** The clip's plate set comes from the matting tool (`tools/matting/README.md`) and is
committed to the media repository (WP-H3). Bake from the checkout:

```text
asset_baker bake-unit-videos --unit <slug> --idle ~/scratch/media-pipeline/raw/videos_g3/<slug>_idle.mp4 ... \
    --videos-dir ~/scratch/media-pipeline/raw/videos_g3 \
    --plates idle=~/scratch/media-pipeline/plates/g3/<slug>_idle/<set id> ... \
    --media-source ~/scratch/media-pipeline=<media repository commit> \
    --ledger docs/evidence/veo/ledger.jsonl
```

The bake finds each clip's line by its bytes and records its origin as `ExternalClip` (generator, model, prompt hash,
pictures, generation and the cited line). `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl` verifies the
origin against the line field for field, checks the plated state's tool (P-8), and checks that every state's matte
agrees with its generation's alpha route (`media_style.ron` `routes`: `g3` is `Plates`, so a g3 clip baked opaque or
keyed is refused).

`--media-source <checkout>=<commit>` records, in each state's `media`, the commit and the clip's and plate set's
paths in the media repository, and the SHA-256 of the set's `plates.ron` (plan Amendment 7 §A7.4); a clip or set
outside the checkout is refused. The commit must be the checkout's `HEAD`, pushed to the media repository's `main`:
the baker records it as given and never runs git. The audit then checks the reference's form instead of looking for
a clip in the bake's videos directory, which the bundle no longer has (§6); a plated state with neither is refused, so a bake that
forgot `--media-source` cannot ship.

**3. Verify the media.** `asset_baker verify-media --media-checkouts <dir> [--rebake] [--atlas <name>]`, where
`<dir>/<commit>/` is a checkout of each pinned commit, checks every referenced clip's and `plates.ron`'s hash, the
plate set (P-1, P-2) and the canonical decode, and with `--rebake` re-bakes each atlas into a temporary directory and
compares it byte for byte. `tools/media_verify/run` makes those checkouts from the repository's URL
(`assets/media/media_repository.ron`) and runs it, exactly as CI's job `media-verify` does; `rebake --media-source
<checkout>=<commit>` re-bakes such an atlas from a checkout.

### 5.1 Mode clips

A unit's catalog mode (a sieged tank, a burrowed scorpion) has its own atlas `<slug>-<mode>`, holding the states the
unit shows in the mode and the two morphs `enter` and `leave` (plan `docs/plans/2026-12-17-mode-handin-v2.md`). Its g3
clips are handed in like unit clips, from the same checkout:

```text
raw/videos_<g>/<slug>-<mode>_<slice>.mp4          slice: enter, idle, walk, attack, cast or leave
raw/keyframes_<g>/<slug>-<mode>.png                the mode keyframe M, made from the Idle keyframe as ingredient
raw/keyframes_<g>/<slug>-<mode>_walk.png           an optional mid-stride mode keyframe W
raw/keyframes_<g>/<slug>-<mode>_reframed_idle.png  a reframed mode's Idle keyframe, written by reframe-mode-picture
```

The generation log's picture column has one more form for a morph, which starts and ends on different pictures:
`grey/<a>.png start, grey/<b>.png end` (a comma and one space). `I` is the unit's Idle keyframe `<slug>_idle`, or
`<slug>-<mode>_reframed_idle` when the mode has a `reframe` in `media_style.ron`:

| Slice | Pictures |
|---|---|
| `enter` | `I` start, `M` end |
| `leave` | `M` start, `I` end |
| `idle`, `attack`, `cast` | `M start+end` when the state's loop is pinned (`loops.<State>.pin_end`), else `M start` |
| `walk` | as a state, starting on `M` or `W` |

**1. Record each clip:**

```text
asset_baker import-handin --media <checkout> --clip <slug>-<mode>_<slice> --agent "<who ran Flow>" \
    --ledger docs/evidence/veo/ledger.jsonl
```

Besides the checks of a unit clip (format, log entry, prompt with the generation's sentence, bytes not recorded
before), it refuses, writing nothing, a mode the unit's catalog entry does not have, a slice the mode's atlas never
holds, a damaged slice (a mode atlas has none), a mode without a `modes` entry in `media_style.ron`, pictures that
break the table above, a keyframe they name that is not a PNG in `raw/keyframes_<g>/`, and a reframed `I` whose line
in `raw/keyframes_<g>/log.md` does not say `asset_baker reframe-mode-picture` wrote it from `<slug>_idle.png`. A unit
clip sent the two-picture form is refused too.

It writes one `external_mode_clip_downloaded` line, keyed like the paid `mode_clip_*` lines by `slug`, `stance` and
`slot`, so `mode-reject` and `mode-withdraw-rejection` apply to it. The line records the model, generator, agent,
prompt, `style_version`, the SHA-256 of the start keyframe (`keyframe_sha256`) and of the end keyframe
(`last_frame_sha256`, none for an unpinned state), the clip's format and path, and a `media` block whose
`end_keyframe` names the end keyframe when it is another file than the start.

**2. Bake and audit.**

```text
asset_baker bake-mode-videos --unit <slug> --mode <mode> \
    --videos-dir <checkout>/raw/videos_g3 --keyframes-dir <checkout>/raw/keyframes_g3 \
    --plates idle=<checkout>/plates/g3/<slug>-<mode>_idle/<id> --plates enter=... --plates leave=... \
    --media-source <checkout>=<commit> --ledger docs/evidence/veo/ledger.jsonl
asset_baker audit-media --strict --ledger docs/evidence/veo/ledger.jsonl --report <file>
tools/media_verify/run --rebake all
```

A mode slice's origin is `ExternalClip` citing its `external_mode_clip_downloaded` line;
`audit-media --strict` checks that line field for field (an `ExternalClip` that cites no line is refused), a standing
`mode_clip_rejected` of its bytes, its style generation, and that its matte agrees with the generation's alpha route.
The bake's lookup of hand-in lines is plan WP2; until it lands, `bake-mode-videos` finds only paid
`mode_clip_downloaded` lines.

## 6. No clips in main (owner decision of 2026-12-16)

The owner removed `assets/videos/` (102 clips, 134 MiB) from main to shrink the repository, and will re-create those
clips; every clip now lives in the media repository (§5). What changed:

- **Bakes** read their clips from a checkout of the media repository (`--videos-dir <checkout>/raw/videos_<g>`,
  `--media-source <checkout>=<commit>`). The `--videos-dir`/`--videos` defaults (`assets/videos`) remain an input
  default; no command needs the directory to exist unless it is asked to read a clip from it. `install-clip` still
  creates it for the old Veo pipeline, but nothing installed there is committed.
- **`audit-media`** checks each media reference's form and says so in the report (`not_checked_here`): the
  referenced clips' bytes, plate sets and canonical decodes are verified by `verify-media` against the pinned commit
  (§5, step 3), not by the audit. `verify-media --rebake` needs no `assets/videos/` for an atlas whose every slice
  names its media.
- **Retained mode atlases.** `burrow_scorpion-burrowed` and `railgun_crawler-siege_mode` were baked from clips that
  lived only in `assets/videos/`. They are sanctioned interim placeholders (charter §1.2, Q0223 (b)): listed under
  `mode_atlases` in `assets/media/interim_placeholders.ron`, they keep their committed atlas PNG and manifest byte for
  byte as the placeholder image. The audit checks their atlas and manifest bytes, their record's identity, the ledger
  download lines, rejections and style generations, names their clips as unchecked (the mode entry's `unchecked` and
  a `not_checked_here` line) and grades them `InterimPlaceholder`; the client labels the unit ("Interim placeholder
  media: <mode> mode keeps its earlier atlas until its clips are re-created"). An unlisted mode atlas whose clip is
  missing still fails `audit-media --strict`. Remove an entry in the commit that installs the atlas re-baked from the
  re-created clips.
- **Tests** that decoded real clips from `assets/videos/` now make temporary H.264 fixtures with the real FFmpeg (a
  Veo-shaped `testsrc2` clip for the decoder tests, dark-backdrop clips for matte v2's T-1); none is written under
  `assets/`.

## 7. Damaged clips

Plan `docs/plans/2026-12-16-damaged-media-state.md` (WP2; Amendments 1 and 2). A damaged clip shows an identity
damaged; the client shows it in place of the state it varies once the identity is below the life threshold of
`assets/catalog/damaged_look.ron` (WP3). Only Idle, Walk, Attack and Cast have a damaged variant.

| Thing | Name |
|---|---|
| clip | `raw/videos_<g>/<slug>_damaged.mp4` (Idle); later variants `<slug>_damaged_<state>.mp4` |
| keyframe | `raw/keyframes_<g>/<slug>_damaged.png` (the clip's own word), or the identity's Idle keyframe |
| plate set | `plates/<g>/<slug>_damaged/<plate-set id>/` |
| slot (ledger, `--plates`, `--external-origin`) | `damaged`, `damaged_walk`, `damaged_attack`, `damaged_cast` |
| companion atlas | `<slug>.damaged` (`.png` master, `.flipbook.ron`, `.provenance.ron`, `.ktx2`) |

The steps, in order, for each identity (all free and offline; the bake needs the identity's own atlas already in
`assets/textures/`):

1. **Matte.** A plate set for `<slug>_damaged` in `plates/g3/<slug>_damaged/<id>/` of the media repository
   (`tools/matting/run matte`, as for every g3 clip); commit and push the media repository.
2. **Hand in.** `asset_baker import-handin --media <checkout> --clip <slug>_damaged --agent "<who>" --ledger
   docs/evidence/veo/ledger.jsonl` writes one `external_downloaded` line whose `state` is the slot `damaged`
   (`damaged_walk` for `<slug>_damaged_walk`). The stem is split at the last `_`: the word `damaged` is the Idle
   variant; `<slug>_damaged_<word>` is the variant of the state `<word>` names when `<slug>_damaged` is not itself a
   catalog slug. `damaged` is never shortened, the identity must publish the base state, and a state without a
   damaged variant (Constructing, Die) is refused.
3. **Bake the companion.** The identity's own atlas, its frames and the owner's approval stay as they are:

   ```text
   asset_baker --media-checkout <checkout> bake-unit-videos --unit <slug> --companion damaged \
       --damaged <checkout>/raw/videos_g3/<slug>_damaged.mp4 \
       --plates damaged=<checkout>/plates/g3/<slug>_damaged/<id> \
       --videos-dir <checkout>/raw/videos_g3 --ledger docs/evidence/veo/ledger.jsonl \
       --media-source <checkout>=<commit>
   ```

   It writes `<slug>.damaged.{flipbook.ron,provenance.ron,ktx2}` (with `damaged: { Idle: ... }`) and moves the PNG
   master to the checkout's `masters/textures/`; it re-encodes the identity's `.ktx2` too, since both share one content
   rectangle. The companion keeps `min(48, 256 / (identity slices + companion slices))` frames per slice, so the
   array the client composes holds at most 256 layers. It refuses state clips, a missing identity atlas, a base state
   the identity lacks, another frame size, and an identity that already packs damaged slices. Other variants are
   given with `--damaged-variant walk=<clip>` (repeatable) and `--plates damaged_walk=<set>`;
   `--external-origin damaged=<file>` replaces the ledger lookup for a clip made outside the hand-in.
4. **Pin and review.** `asset_baker masters pin --commit <media sha>`, then `matte-sheet --atlas <slug>.damaged`.
5. **Placeholders.** `asset_baker placeholders install` again for every interim placeholder whose donor gained a
   companion: it copies the donor's `<donor>.damaged` files as `<slug>.damaged` (PNG and GPU texture byte for byte,
   the manifest but for its name, a placeholder record) and removes a placeholder companion whose donor has none.
   `placeholders check` reports a companion that is not such a copy.
6. **Check.** `asset_baker audit-media --strict`, `encode-gpu --all --check` and `tools/media_verify/run`; commit the
   game repository.

**The packed form** (D-2 (a)) stays available for an identity re-baked as a whole: `bake-unit-videos --unit <slug>
--idle ... --damaged <clip> --plates damaged=<set> ...` without `--companion` packs the damaged slice after the
states in the identity's own atlas, every slice sharing the frame budget (`frames_per_state` counts the damaged
slices). A damaged slice needs its state's clip in the same bake. A mode atlas (`bake-mode-videos`, `--slice`,
`--plates`) never holds a damaged slice.

**What checks a companion.** `audit-media` gives every shipped companion its own entry (`companion_entries` in the
report, format 5): its record, manifest and PNG bytes, `validate_companion` against its identity's manifest, and each
damaged slice's clip, plates, ledger line and style generation; a placeholder's companion must copy its donor's, which
must be `Verified`. `--strict` fails on any companion that is not. `verify-media` reads a companion's record like any
other (its clips and plate sets at their commit, `--rebake`, its master and KTX2). `masters pin` of a donor's companion
refreshes the placeholder companions that copy it. The client composes a companion into its identity's array from the
GPU files when the budget tier includes damaged clips (an identity still decoded from its PNG master that ships a
companion is refused); it does not yet switch a bubble to its damaged clip (the damaged-media plan's WP3).
