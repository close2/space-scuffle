# Blueprint: Mode Hand-in v2 (g3 Mode Clips: Hand-in, Bake, Audit and Placeholder Retirement)

- **Status:** Proposed (planning agent, 2026-12-17, branch `plan-mode-handin` from `main` `2c25b431`).
- **Owner request:** the owner removed `assets/videos/` from `main` (2026-12-16, branch `repo-shrink`). The two shipped
  mode atlases, `burrow_scorpion-burrowed` and `railgun_crawler-siege_mode`, are now interim placeholders until the
  owner's media pipeline (`close2/space-scuffle-media-pipeline`) delivers g3 mode clips. `docs/media/missing-media.md`
  §2 found that such clips cannot be taken in today. This plan builds the path.
- **Numbers:** question Q0239; bugs B-395 (registered by WP1) and B-396 (reserved, stop rule S-3); no checksum
  schema; no simulation change.
- **Plans it composes with:** grey matting [`2026-12-09-grey-backdrop-ml-matting`](2026-12-09-grey-backdrop-ml-matting.md)
  Amendment 7 (raw media in the media repository, `media` references, `verify-media`);
  [`2026-12-16-flipbook-media-memory`](2026-12-16-flipbook-media-memory.md) (BC7/KTX2, 24 frames per slice, working
  set); [`2026-12-16-damaged-media-state`](2026-12-16-damaged-media-state.md) Amendment 1 (the damaged companion
  atlas); [`2026-12-15-swarm-playable`](2026-12-15-swarm-playable.md) (interim placeholders, B-378).

## Contents

1. [What exists today](#1-what-exists-today)
2. [Requirements and charter mapping](#2-requirements-and-charter-mapping)
3. [Design decisions](#3-design-decisions)
4. [Names and formats](#4-names-and-formats)
5. [Composition with the memory and damaged-media plans](#5-composition-with-the-memory-and-damaged-media-plans)
6. [Tests](#6-tests)
7. [Work packages](#7-work-packages)
8. [Hand-off: what the media pipeline delivers](#8-hand-off-what-the-media-pipeline-delivers)
9. [Decisions for the owner](#9-decisions-for-the-owner)
10. [Out of scope and recorded decisions](#10-out-of-scope-and-recorded-decisions)
11. [Risks and stop rules](#11-risks-and-stop-rules)
12. [As built](#12-as-built)

---

## 1. What exists today

Checked on `main` at `2c25b431` and the media repository at `e88bdb60` (clone `~/scratch/media-pipeline`, read only).

### 1.1 Mode atlases

- A mode atlas is `<slug>-<mode>` (`asset_baker::mode_media::ModeAtlasId`): the slices of
  `required_mode_slices` (Idle always; Walk if the mode can move; Attack if armed in the mode; Cast for a harvester
  or builder) plus the morphs `enter` and `leave` (`SliceKey::Morph`). Its clip files are
  `<slug>-<mode>_<slice>.mp4` (`ModeAtlasId::clip_file`), its picture `<slug>-<mode>.png`
  (`ModeAtlasId::picture`), its reframed Idle picture `<slug>-<mode>_reframed_idle.png`.
- 29 catalog modes exist (missing-media.md §2.2). Two have atlases: `railgun_crawler-siege_mode` (Idle, Attack,
  enter, leave; reframed to 70 %) and `burrow_scorpion-burrowed` (same slices; `matte.per_clip` `Opaque`). Both were
  baked from paid Veo clips before g3; their clips left `main` with `assets/videos/`.
- `assets/media/interim_placeholders.ron` (format 2) lists both under `mode_atlases`. `audit-media` grades them
  `InterimPlaceholder`, checking everything but the absent clips' bytes (`media_audit::audit_mode_atlas`,
  `clips_retained`), and the client labels the unit (`client::media`).

### 1.2 Why a g3 mode clip cannot be taken in

| Step | Today | Why it refuses a g3 mode clip |
|---|---|---|
| Hand-in | `import-handin --media <checkout> --clip <stem>` (`handin_media.rs`, hand-in v2) | `clip_identity` splits the stem at its last `_` into `<catalog slug>_<state word>`; `burrow_scorpion-burrowed` is no catalog slug, and `enter`/`leave` are no `AnimState` |
| Ledger | `external_downloaded` (`LedgerEvent::ExternalDownloaded`) | it names `slug` and an `AnimState` `state`; it has no mode and cannot name a morph |
| Log | `raw/videos_g3/log.md`, picture column `text`, `<p> start` or `<p> start+end` | an enter or leave morph starts and ends on **different** pictures (Idle → mode keyframe, and back), which the grammar cannot say |
| Bake | `bake-mode-videos` (`mode_cli::run_bake`) | it finds each clip's origin only through `veo_origin_of_mode_clip`, a paid `mode_clip_downloaded` line |
| Audit | `verify_mode_provenance` → `check_mode_slice` | "a mode clip must have a Veo origin" |
| Reframe | `reframe-mode-picture` (`framing::reframe_picture`) | it measures an opaque backdrop on the picture's border; a g3 keyframe is RGBA with a transparent border |
| Style data | `media_style.ron` `modes.<slug>.<mode>`: `enter`, `leave`, `texts` required | a g3 clip's prompt lives in the media repository (`prompts/clips_g3.json`); the bake needs only `loops` and `reframe` from the entry |

### 1.3 What already works and needs no change

- `bake-mode-videos` already takes `--plates SLICE=DIR` and `--media-source ROOT=COMMIT` and records a `media`
  reference per slice (`bake_mode_with_provenance_with_matte` → `attach_media`); `--videos-dir` and
  `--keyframes-dir` already take any directory, so a media checkout's `raw/videos_g3` and `raw/keyframes_g3` work.
- `verify-media` and `rebake` iterate morphs (`rebake::slices`), so a mode atlas with `media` is re-verified by
  `tools/media_verify/run` and CI's `media-verify` once its record carries references.
- `audit-media` already audits every shipped mode atlas and checks a slice's `media` reference form.
- The client admits a mode atlas next to the default atlas and shows its morphs; nothing there changes.

### 1.4 The media repository

- Clips `raw/videos_g3/<slug>_<state>.mp4`, keyframes `raw/keyframes_g3/<slug>_<state>.png` (RGBA 2720×1530,
  transparent), plate sets `plates/g3/<stem>/<id>/`, logs `raw/videos_g3/log.md` and `raw/keyframes_g3/log.md`. A
  derived keyframe is logged with an ingredient (`burrow_scorpion_walk.png | Nano Banana 3 (…) | text +
  burrow_scorpion_idle.png ingredient`).
- No mode clip, mode keyframe or reframed picture exists yet. `railgun_crawler_idle.png` and
  `burrow_scorpion_idle.png` exist and are the Idle keyframes the mode clips start from.

## 2. Requirements and charter mapping

| # | Requirement | Charter |
|---|---|---|
| R1 | A g3 mode clip named as missing-media.md §2.1 proposes is taken in with one ledger line, at no cost, nothing copied under `assets/` | §1.2 (real media), grey matting A7.2 |
| R2 | Every check hand-in v2 makes of a unit clip (format, log entry, keyframes, prompt with the g3 sentence) is made of a mode clip, with picture rules per slice | §1.1 no silent failures |
| R3 | A mode atlas is baked from g3 clips and plate sets with `media` references; its record verifies under `audit-media --strict` and `verify-media --rebake` | §1.2 end-to-end verification |
| R4 | The two retained placeholders leave the list in the commit that installs their g3 atlases; nothing else is labelled or graded differently | §1.2 Q0223 (b) |
| R5 | Every committed ledger line, manifest and provenance record keeps its bytes; the paid Veo mode path keeps working | §1.1, determinism of records |
| R6 | No slug, mode or slice is named in Rust; modes, slices and pictures come from the catalog and `media_style.ron` | §3.3 (C5, C6) |
| R7 | Tests use temporary fixtures only (temp bundles, clips made by ffmpeg in a temp dir, the committed plates fixture) | §1.2, §4 |
| R8 | The path composes with 24 frames per slice and KTX2 (memory plan) and with the damaged companion | this plan §5 |

## 3. Design decisions

### D-1. A mode clip stem is `<slug>-<mode>_<slice>` (the names missing-media.md §2.1 proposes)

- Parsing (`handin_media::clip_identity`, generalised to return a `HandinSlot`): if the stem contains
  `MODE_ATLAS_SEPARATOR` (`-`), it is a mode clip. Split at the **first** `-` into the slug and the rest; split the
  rest at its **last** `_` into the mode name and the slice word. Catalog slugs and mode names are snake case
  (`mode_media` invariant), so neither split is ambiguous.
- The slice word is parsed by `SliceKey::parse` (`idle`, `walk`, `attack`, `cast`, `enter`, `leave`). The shortening
  rule of unit stems (`construct`) is **not** applied to mode stems: no mode slice is `Constructing`.
- The mode must be a catalog mode of the slug (`catalog_mode`), and the slice one of `required_mode_slices`; a mode
  without a `modes` entry in `media_style.ron` is refused (the bake needs its `loops`).
- A stem without `-` keeps today's rule exactly (unit and, once the damaged plan's WP2 lands, damaged stems).
- Refused: `<slug>-<mode>_damaged` (no damaged mode slices, damaged plan O-2; §5.3), and any slice word that is not
  one of the six.

### D-2. A new ledger event `external_mode_clip_downloaded`

Choice: a **new event**, not a field on `external_downloaded`.

- `ExternalDownloaded.state` is a required `AnimState` serialised by `state_name`; a morph has none, and making it
  optional would change the meaning of every existing line.
- The paid path already has its own family (`mode_clip_*`) keyed by `(slug, stance, slot)`; the accessor
  `LedgerEvent::mode_clip()` gains the new event, so `mode-reject` and `mode-withdraw-rejection` apply to hand-in
  clips with no new code, and the rejection fold (`mode_clip_rejection_stands`) covers them.

Fields (all present; no v1 field, because a mode hand-in v1 never existed):

| Field | Meaning |
|---|---|
| `slug`, `stance`, `slot` | catalog slug, catalog mode, slice (`slice_name` serializer, as `mode_clip_downloaded`) |
| `model`, `generator_environment`, `generator_agent`, `generated_utc` | as `external_downloaded` v2 (`generated_utc` is `GENERATED_UNRECORDED`) |
| `prompt`, `prompt_sha256`, `style_version` | the request list's text, as sent; the generation (`g3`) |
| `keyframe_sha256`, `last_frame_sha256` | SHA-256 of the start and end keyframe files (D-4) |
| `cost_usd_cents` | always 0 |
| `bytes`, `sha256`, `duration_seconds`, `frames`, `width`, `height` | as every download line |
| `path` | the clip's path relative to the checkout (`raw/videos_g3/<stem>.mp4`) |
| `media` | `MediaHandin` (clip, keyframe, keyframe size, prompts file and its hash, log entry), gaining `end_keyframe: Option<String>` (D-4) |

`MediaHandin.end_keyframe` is `#[serde(default, skip_serializing_if = "Option::is_none")]`, so every committed
`external_downloaded` line keeps its bytes (R5).

### D-3. The origin is `ClipOrigin::ExternalClip`, looked up by slot and bytes

- `provenance::external_origin_of_mode_clip(ledger, slug, stance, slot, sha256)`: the **last**
  `external_mode_clip_downloaded` line of those bytes for that slot, as `ClipOrigin::ExternalClip` with
  `ledger_line`. No new origin variant: `ExternalClip` already carries generator, model, prompt hash, pictures and
  style generation.
- `bake-mode-videos` looks up a clip's origin as: `veo_origin_of_mode_clip` (paid), else
  `external_origin_of_mode_clip`, else today's error, reworded to name both line kinds.
- `check_mode_slice` accepts `ExternalClip { ledger_line: Some(n), .. }` when line `n` is that slot's
  `external_mode_clip_downloaded` line of `clip_sha256`; `ExternalClip` with `ledger_line: None` is
  `ModeClipMismatch` (a scratch bake cannot ship). The Veo branch is unchanged. `style_problem` already handles
  `ExternalClip` (route `Plates` for `g3`).
- **Route agreement:** a g3 mode slice must be `StateMatte::Plates` with a `media` reference, as for a unit state;
  the existing route check of `audit-media --strict` applies once `check_mode_slice` calls it (it calls
  `style_problem` today; WP1 adds the matte-route check the unit path uses, **verify** its name in
  `provenance.rs`).

### D-4. Two pictures in the log: `<start> start, <end> end`

- The picture column grammar gains one form: `grey/<a>.png start, grey/<b>.png end` (comma and one space). `text`,
  `<p> start` and `<p> start+end` are unchanged; the parser (`parse_picture`) returns `start` and `end` stems.
- `<p> start+end` sets `end = start`, as today.
- The hand-in records `keyframe_sha256` = SHA-256 of `raw/keyframes_g3/<a>.png`, `last_frame_sha256` = that of
  `<b>.png` (or of `<a>.png` for `start+end`), `media.keyframe` = `<a>`'s path and `media.end_keyframe` = `<b>`'s
  path when it differs.
- A unit clip with the new form is refused (no unit state starts and ends on different pictures, missing-media.md
  §1).

### D-5. Picture rules per slice (the g3 mirror of `plan_mode_pictures`)

`I` is the unit's Idle keyframe `<slug>_idle`, or `<slug>-<mode>_reframed_idle` when the mode has a `reframe`;
`M` is the mode keyframe `<slug>-<mode>`; `W` is an optional mid-stride mode keyframe `<slug>-<mode>_walk`.

| Slice | Start | End | Rule |
|---|---|---|---|
| `enter` | `I` | `M` | both required (two-picture form) |
| `leave` | `M` | `I` | both required |
| `idle` | `M` | `M` | `start+end` required when `loops.Idle.pin_end` (the seamless loop) |
| `walk` | `M` or `W` | same as start | `start+end` required when pinned |
| `attack`, `cast` | `M` | `M` | `start+end` when pinned, else `start` |

- Every named keyframe must be a PNG in `raw/keyframes_g3/`; `M` must exist before any slice but `enter` is
  accepted, and `I` before `enter`/`leave` (typed `HandinError::MediaPicture` naming the missing file).
- The rule is computed from the catalog and the `modes` entry; nothing names a mode.

### D-6. The mode keyframe is a still made from the Idle keyframe, not the enter morph's last frame

- The Veo path made the mode picture by extracting the enter clip's last frame (`keyframe-from-clip`). That frame
  is opaque on the backdrop; a g3 matte needs an **RGBA seed mask** (`tools/matting/run matte --seed-mask`), which
  only a transparent keyframe gives.
- So `M` is a Nano Banana 3 still made with `I` as its ingredient (same design, size and view), logged in
  `raw/keyframes_g3/log.md` like every derived keyframe, and the enter morph is generated in Flow's Frames mode with
  `I` as first and `M` as last frame. This is what missing-media.md §2.1 already proposes. Q0239 (b) records it.
- **Seed masks** (matting): the clip's **start** keyframe, as for every g3 clip: `I` for `enter`, `M` for every other
  slice.

### D-7. `reframe-mode-picture` writes a transparent margin for an RGBA keyframe

- A mode with a `reframe` (today only `railgun_crawler`/`siege_mode`, 700 ‰) starts its morphs on `I` shrunk about
  its centre. `framing::reframe_picture` measures an opaque backdrop on the top and bottom bars; on a g3 keyframe the
  border is α = 0.
- New: when every border-band pixel of the source has α = 0 (the g3 keyframe contract), the margin is filled with
  α = 0 and no feather is applied (`picture_feather_permille` is recorded as given and has no effect; the plan's
  test pins that). An opaque source keeps today's path byte for byte (the existing
  `every_shipped_reframed_picture_is_what_reframe_mode_picture_writes` stays green while the old picture is shipped).
  A source with a partly transparent border is refused (typed `BakerError::ValidationFailed`).
- The media pipeline runs `asset_baker reframe-mode-picture --unit <slug> --mode <mode> --keyframes-dir
  <checkout>/raw/keyframes_g3` with the baker it already builds for matting (`MATTING_ASSET_BAKER`) and commits the
  result to the media repository; its keyframe log gets a line `<slug>-<mode>_reframed_idle.png | asset_baker
  reframe-mode-picture (<baker commit>) | <slug>_idle.png | - | scale 700 permille`. The hand-in checks that line's
  existence for a reframed `I` (it does not re-run the reframe).
- **Provenance:** `ReframeRecord` gains `picture: Option<String>`, the picture's path in the media repository,
  written when `--media-source` is given (`skip_serializing_if = "Option::is_none"`, so today's records keep their
  bytes). `verify-media` adds the path to the sparse checkout and checks `picture_sha256` at the pinned commit.
  `every_shipped_reframed_picture_is_what_reframe_mode_picture_writes` covers only records without `picture`;
  records with it are covered by `verify-media`.

### D-8. `modes` entries: prompt texts become optional

- `ModeMediaSpec.enter`, `.leave` and `.texts` become `#[serde(default)]` (`Option<String>` / empty map). `check`
  requires them, as today, only when **any** is given (an entry is either a full Veo entry or a bake-only entry).
  `mode-veo` refuses a slice whose text is missing (typed error before any credential is read). `bake-mode-videos`
  needs only the entry's `loops`, `reframe` and `look`-independent data.
- Why: a g3 mode clip's prompt is the media repository's request list, recorded as sent (hand-in v2 invariant);
  writing a second, unused prompt into `media_style.ron` for 25 modes would be dead data.
- The two existing entries keep their texts (they are the model for the media pipeline's prompts, missing-media.md
  §2.1). New entries added by the batch WPs (WP5) hold `loops` only, e.g.
  `"rhino_beetle": { "burrowed": (loops: { Idle: (pin_end: true, seam: Some((scale_lock: true, crossfade_frames: 0))), … }) }`,
  with `scale_lock` decided per state from the seam repair's result, as A3.9's hovering-state rule says.

### D-9. Placeholder retirement

In **the commit that installs** a re-baked g3 mode atlas (WP4), and only then:

1. Remove the atlas's entry from `mode_atlases` in `assets/media/interim_placeholders.ron`; remove a grant left with
   no `placeholders` and no `mode_atlases` (**verify** whether the loader accepts an empty grant; if it refuses one,
   removal is required, else it is still done for tidiness).
2. Remove `"burrow_scorpion-burrowed": Opaque` from `matte.per_clip` once no shipped record cites it. **Verify**
   whether the matte spec hash recorded by keyed atlases covers `per_clip`; if it does and a shipped keyed record
   would change verdict, keep the entry and record why in the plan's As-built section.
3. Delete `assets/ai_keyframes/<slug>-<mode>.png` and `<slug>-<mode>_reframed_idle.png` only if no shipped record
   or test reads them after the re-bake (**verify** with `grep`); otherwise leave them for WP-V of the grey matting
   plan (A7.9).
4. `DESIGN.md`: the media coverage row says the mode atlas is g3; B-395 is updated (§7 WP4).

Grading after retirement: the atlas is checked like any mode atlas (`clips_retained: false`; a slice with `media` is
checked by reference form here and by `verify-media` against the pinned commit). The client label disappears with
the list entry (the client reads the same list).

## 4. Names and formats

### 4.1 Media repository (made by the media pipeline)

| Thing | Path |
|---|---|
| mode keyframe `M` | `raw/keyframes_g3/<slug>-<mode>.png` (RGBA 2720×1530, transparent), keyframe log line with `<slug>_idle.png ingredient` |
| mid-stride mode keyframe `W` (optional) | `raw/keyframes_g3/<slug>-<mode>_walk.png` |
| reframed Idle `I` (reframed modes only) | `raw/keyframes_g3/<slug>-<mode>_reframed_idle.png`, written by `asset_baker reframe-mode-picture` (D-7) |
| clip | `raw/videos_g3/<slug>-<mode>_<slice>.mp4`, slice ∈ `enter`, `idle`, `walk`, `attack`, `cast`, `leave` |
| log line | `raw/videos_g3/log.md`: `<stem>.mp4 \| <model> (<generator>) \| <pictures> \| <time> \| <note>`; `<pictures>` per D-4/D-5 |
| prompt | `prompts/clips_g3.json`: `"<slug>-<mode>_<slice>": { "prompt": "…" }`, ending with the g3 sentence |
| plate set | `plates/g3/<slug>-<mode>_<slice>/<id>/`, seed mask = the clip's start keyframe (D-6) |

Clip format: as every g3 clip (H.264, 1280×720, 24 fps, 4 s, sound track, flat #808080, static camera).

### 4.2 Main

| Thing | Path / value |
|---|---|
| ledger | `docs/evidence/veo/ledger.jsonl`, `{"event":"external_mode_clip_downloaded", …}` |
| atlas | `assets/textures/<slug>-<mode>.png`, `.flipbook.ron`, `.provenance.ron` (and `.ktx2` once the memory plan's WP1 lands) |
| provenance | per slice: `origin: ExternalClip(…, ledger_line: Some(n))`, `matte: Some(Plates(…))`, `media: Some((commit, clip: "raw/videos_g3/<stem>.mp4", plates: Some("plates/g3/<stem>/<id>"), …))`; `reframe: Some((…, picture: Some("raw/keyframes_g3/<slug>-<mode>_reframed_idle.png")))` |
| style | `assets/catalog/media_style.ron` `modes.<slug>.<mode>` (D-8) |

### 4.3 Commands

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

## 5. Composition with the memory and damaged-media plans

### 5.1 Frames per slice (memory plan D-6)

- `bake-mode-videos` already uses `frames_per_state`. Once the memory plan's WP1 makes it
  `min(per_slice, source frames, max_per_atlas / slices)` from `media_style.ron`'s `frame_budget`, a mode atlas gets
  24 frames per slice like every other atlas: at most 5 slices (Idle, Walk, Attack, enter, leave; a worker's Cast
  replaces Walk), 120 frames, under `max_per_atlas: 256`. No code here.
- **Order:** whichever lands first, the mode bakes of WP4/WP5 are done **after** the memory plan's WP1 is on `main`
  when it is landed by then; if not, they bake with today's budget and are re-baked later with the memory plan's §10
  step 2 (`rebake --frames 24`), which works from the `media` references with no clip in `main`. WP4 records which.

### 5.2 KTX2 (memory plan D-2, §6.1)

- `<slug>-<mode>.ktx2` is already named in the memory plan's §6.1, and its `encode-gpu --all` covers every shipped
  atlas, mode atlases included. **Amendment to the memory plan's WP1, recorded here:** `bake-mode-videos` writes the
  KTX2 like `bake-unit-videos` and `rebake` (one call to the same `gpu_texture` function). If this plan's WP2 lands
  after the memory plan's WP1, WP2 adds that call; if before, the memory plan's WP1 adds it. The orchestrator copies
  this bullet into the memory plan as an amendment when either lands.
- Trim (memory plan D-3, WP5) is per atlas: a mode atlas has its own content rectangle; a reframed mode atlas has the
  default atlas's frame size and scale by construction (`ReframedLetterbox`), so nothing is shared or checked across
  the two textures.
- Working set (memory plan D-4): the mode atlases of the playing identities are in it already; nothing here.

### 5.3 Damaged companion (damaged plan Amendment 1)

- **No damaged mode slices** (damaged plan O-2; missing-media.md §2.2 notes). A damaged unit in a mode shows its mode
  atlas's undamaged slice; the companion `<slug>.damaged` is composed only into the identity's **default** array.
- Names cannot collide: the companion is `<slug>.damaged` (a dot), a mode atlas `<slug>-<mode>` (a dash), and a mode
  clip `<slug>-<mode>_<slice>`; the hand-in parses a dash first (D-1), so `<slug>_damaged` keeps the damaged plan's
  rule and `<slug>-<mode>_damaged` is refused.
- `SliceKey::Damaged` (damaged plan WP1): if it is on `main` before this plan's WP1, D-1's slice parse refuses a
  `Damaged` key for a mode with a typed error, and the mode bake's existing refusal (damaged plan WP2) stands; if
  after, the damaged plan's WP1 adds the arm to the code this plan adds (the compiler finds it).

## 6. Tests

All fixtures are temporary: a temp bundle (the existing `tests/common` helpers), a temp "media checkout" whose clips
are made by ffmpeg (`lavfi` test sources, 1280×720, 24 fps, 4 s, with a sine audio track, as `handin_tests.rs`'s
`make_clip` does) and whose keyframes are RGBA PNGs written by the test; the committed plates fixture
(`crates/asset_baker/tests/fixtures/plates/`) is the only real matte. Nothing is written under `assets/`. The temp
catalog's modes are those of the shipped catalog, picked at run time by the test (the first mode whose required
slices include a morph and Idle), never named.

| Id | File | Test | WP |
|---|---|---|---|
| T-MH1 | `handin_media.rs` unit | stem parse: mode stems for every slice word; `-` split first, `_` split last; `<slug>-<mode>_damaged`, an unknown mode, a slice the mode never shows, a shortened mode slice word are refused; unit stems unchanged | 1 |
| T-MH2 | `handin_media.rs` unit | picture column: the two-picture form parses; malformed variants (no comma, three pictures, `end` alone) are refused; a unit clip with the two-picture form is refused | 1 |
| T-MH3 | `handin_tests.rs` | `import-handin` of a mode `enter` clip in a temp checkout writes one `external_mode_clip_downloaded` line with both keyframe hashes, `end_keyframe`, the prompt and `style_version: g3`; a second hand-in of the same bytes is refused; nothing appears under the bundle's `assets/` | 1 |
| T-MH4 | `handin_tests.rs` | picture rules (D-5): `idle` that ends on `I`, `enter` that starts on `M`, `leave` without its end, a missing `M`, a reframed mode whose `I` is the plain Idle keyframe are each refused with a typed error | 1 |
| T-MH5 | `ledger_tests.rs` | the new event round-trips; every committed ledger line re-serialises to its exact bytes (existing test, stays green); `mode_clip()` returns its slot, so a `mode_clip_rejected` line of its bytes makes `mode_clip_rejection_stands` true | 1 |
| T-MH6 | `mode_media_tests.rs` | `bake-mode-videos` from a temp checkout with hand-in lines (no `mode_clip_downloaded`) writes `ExternalClip` origins with ledger lines and `media` references; the strict mode audit (`verify_mode_provenance`) verifies it; the same atlas whose line is removed, whose origin has no `ledger_line`, or whose clip has a standing rejection is refused with the named reason | 2 |
| T-MH7 | `plates_tests.rs` | a mode slice baked with `--plates` from the committed plates fixture: the fixture clip is copied into the temp checkout under the mode stem and handed in; the bake records `Plates` and `media`; `verify-media --rebake` on that temp checkout passes and fails on a changed clip byte. **Verify first** whether P-2 binds the plate set to the clip's file stem: if it does, this test instead asserts that P-2 refuses the renamed clip with its typed reason, and the positive plated mode bake is proved by WP4's `verify-media --rebake` on the real atlases (recorded in WP2's As-built) | 2 |
| T-MH8 | `framing_tests.rs` | `reframe_picture` of an RGBA source with a transparent border keeps α = 0 in the margin, scales the subject by the given per mille, and is deterministic (same bytes twice); a partly transparent border is refused; an opaque source gives today's bytes | 2 |
| T-MH9 | `provenance_tests.rs` | `ReframeRecord.picture` round-trips and is absent from records without it (every shipped record keeps its bytes); `verify-media`'s path list includes it; a wrong `picture_sha256` at the checkout fails `verify-media` | 2 |
| T-MH10 | `mode_media_tests.rs` | a bake-only `modes` entry (`loops` only) loads and bakes; a partial text set (`enter` without `leave`) is refused; `mode-veo --dry-run` of a slice without its text is refused before any credential is read | 2 |
| T-MH11 | `placeholder_tests.rs`, `media_tests.rs` | after WP4's list change: the shipped list loads, `audit-media --strict` passes on the shipped bundle with the two mode atlases `Verified`, and a temp bundle that still lists a re-baked mode atlas is reported (the existing "listed but not a placeholder" problem, **verify** its name) | 4 |
| — | `client/tests/runtime_media_tests.rs` | unchanged; stays green with the re-baked atlases (it loads the shipped mode atlases by catalog) | 4 |

`docs/guides/test-gates.md`: the `asset_baker` row gains the subject "mode clip hand-in" with `handin_tests.rs` and
`mode_media_tests.rs` (WP1). No new test target, so `crates/gate/suites.ron` is unchanged.

## 7. Work packages

Order: WP1 → WP2 → WP-O (the media pipeline) → WP3 (verifier) → WP4 → WP5. WP1 and WP2 touch `provenance.rs`, so
they run one after the other. Each is one builder (Opus), each verified by a `cargo gate package` verifier (Sonnet)
as the charter says. No golden or replay moves; no simulation crate changes.

### WP1: the mode hand-in (M; `asset_baker`, about 550 + 450 test lines)

- D-1 stem parse (`handin_media.rs`: `clip_identity` → a `HandinSlot` of unit state or mode slot), D-4 log grammar,
  D-5 picture rules, D-2 ledger event and `MediaHandin.end_keyframe` (`ledger.rs`), `import-handin` writes it
  (`handin_cli.rs`), `LedgerEvent::mode_clip()` and the history fold.
- D-3 origin lookup (`provenance.rs`: `external_origin_of_mode_clip`; `check_mode_slice` accepts it; route check).
- Typed errors in `HandinError` (`MediaModeClip`, `MediaPicture` with the slot and the file).
- Module docs of `handin_media.rs`, `mode_media.rs`; `docs/media/README.md` "Mode clips" section (commands of §4.3);
  `docs/guides/test-gates.md` subject.
- `DESIGN.md` §4: register **B-395** — "(Presentation, interim.) Mode atlases are not g3: the two shipped mode
  atlases are pre-g3 Veo bakes kept as interim placeholders (owner 2026-12-16), and 27 catalog modes have none; g3
  mode clips could not be taken in (missing-media.md §2.1). Plan `2026-12-17-mode-handin-v2`." Status: open until
  WP4 (rows 1 and 2) and WP5 (the rows Q0239 (a) wants).
- Tests T-MH1 to T-MH5. Done when `cargo gate quick` and those tests pass; every committed ledger line, manifest and
  record byte-identical.

### WP2: the mode bake from g3 media (M; `asset_baker`, about 400 + 450 test lines)

- `bake-mode-videos` origin order (D-3) and its error text; D-7 transparent reframe and `ReframeRecord.picture`;
  `verify-media` path list and the picture check; D-8 optional texts and `mode-veo`'s refusal.
- KTX2 call per §5.2 if the memory plan's WP1 is on `main`.
- **Verify** that `rebake_from_provenance` re-bakes a mode atlas with `ExternalClip` origins, a reframe and plates
  (it reads the record, not the ledger); if it does not, fix it here (T-MH7 covers it).
- `docs/media/missing-media.md` §2: "Not built yet" becomes "built by plan `2026-12-17-mode-handin-v2` WP1–WP2"
  with the commands; §6's rows 3, 5 and 6 say "yes".
- Tests T-MH6 to T-MH10.

### WP-O: the media pipeline's delivery (owner's pipeline, another machine)

§8. Agents of this project do not make media. Rows 1 and 2 of missing-media.md §2.2 first.

### WP3: check the delivery (S; verifier, Sonnet)

- On the pushed media commit: every expected file of §8 exists; each clip passes `import-handin --dry-run`
  (**verify** the flag exists; else run the hand-in into a scratch copy of the ledger in `~/scratch/<branch>/`);
  each plate set passes `asset_baker plates verify --report-only`. Report missing or refused items to the
  orchestrator for the pipeline; nothing is committed.

### WP4: take in and retire the two placeholders (M; data, `assets/`, `docs/`)

- `import-handin` of the 8 clips (4 per atlas); `bake-mode-videos` of `railgun_crawler-siege_mode` and
  `burrow_scorpion-burrowed` with `--media-source ~/scratch/media-pipeline=<commit>` and `--plates` per slice; seam
  refusals get a reviewed `scale_lock: false` override in the mode's `loops` (A3.9's rule).
- Contact sheets (`matte-sheet`) of both atlases to the owner in `~/scratch/<branch>/`; the owner's look is recorded
  in Q0239's answer or a chat note copied into the plan (stop rule S-4 of the grey matting plan).
- D-9 retirement in the same commit; `DESIGN.md` media coverage row ("the two mode atlases are g3"); B-395 updated
  (rows 1 and 2 done).
- `audit-media --strict`, `tools/media_verify/run --rebake all` (local, against the clone), `cargo gate package` by
  the verifier; captures of a sieged tank and a burrowed scorpion (`with-gpu-lock`, physical GPU) for the owner.
- T-MH11. Each commit ≤ 300 MB of PNG (S-5; two atlases are about 15 MB).

### WP5: further mode batches (S per batch; data)

As the pipeline delivers them, in the order of Q0239 (a): the Swarm burrowed rows 3 to 12, the Coven rows 13 to 23,
then rows 24 to 27. Per batch: bake-only `modes` entries (D-8), hand-in, bake, sheets, audit, `media-verify`, B-378's
and B-395's text, missing-media.md's rows. B-395 is fixed when the last wanted row ships.

## 8. Hand-off: what the media pipeline delivers

For each mode (rows of missing-media.md §2.2, first rows 1 and 2), in the media repository, with an `asset_baker`
built from a `main` that contains WP2:

1. **Mode keyframe `M`:** `raw/keyframes_g3/<slug>-<mode>.png`, Nano Banana 3 with `<slug>_idle.png` as ingredient,
   transparent background, same size and view as Idle; keyframe log line. For a reframed mode (today only the siege
   mode), first run `asset_baker reframe-mode-picture --unit <slug> --mode <mode> --keyframes-dir
   raw/keyframes_g3` and log it (D-7); `M` is then made from the reframed picture, so it has the reframed scale.
2. **Clips:** for each slice the mode needs, `raw/videos_g3/<slug>-<mode>_<slice>.mp4` in Flow's Frames mode, with
   the pictures of D-5 grey-flattened by `flow/flatten_g3.py`; the prompt in `prompts/clips_g3.json` under the stem,
   ending with the g3 sentence (the two `modes` entries in `media_style.ron` are models for the action text); one log
   line per attempt with the picture column of D-4.
3. **Plates:** `tools/matting/run matte --clip raw/videos_g3/<stem>.mp4 --source matanyone2_haze --plates-root
   <store>/g3 --seed-mask <the clip's start keyframe>` (`I` for `enter`, `M` otherwise), accepted sets copied to
   `plates/g3/<stem>/<id>/`.
4. Commit, push, and give this project the commit hash.

The whole mode ships at once: an atlas is baked only when every slice it needs has an accepted clip and plate set.

## 9. Decisions for the owner

[Q0239](../questions/closed/0239-g3-mode-clips-scope-and-keyframe.md), defaults in bold:

- (a) Which modes get g3 atlases, in what order: **rows 1–2, then the Swarm and Coven burrowed rows 3–23, then rows
  24–27; the cloaked rows 28–29 not (the shader draws the cloak)** / only rows 1–2 / a list.
- (b) The mode keyframe: **a Nano Banana still made from the Idle keyframe, and the enter morph made with both
  pictures (D-6)** / the enter morph's last frame matted into a keyframe (needs a matting change, not planned).
- (c) Until a mode's g3 atlas ships, the unit shows: **its retained placeholder (rows 1–2) or its default atlas
  (others), as today** / no change requested.

## 10. Out of scope and recorded decisions

- **O-1. Making media.** The media pipeline's (§8); this project's agents never generate mode clips (the paid
  `mode-veo` path stays available and unchanged, but is not used by this plan).
- **O-2. Damaged mode slices** (damaged plan O-2): refused by the hand-in and the bake.
- **O-3. Removing the paid Veo mode path** (`mode-veo`, `install-mode-clip`, `mode_clip_*` events): kept; it is
  history the ledger and the old records cite. A later retirement of the Veo path is its own plan.
- **O-4. Matting from the end frame** (seeding an enter morph with `M`, or matting a reversed clip) if forward seeding
  misses matter that appears mid-clip: only after S-3 fires, by an amendment.
- **O-5. A cloaked mode atlas** (rows 28, 29): not wanted by default (Q0239 (a)).
- **O-6. Moving `assets/ai_keyframes/`** (grey matting A7.9, WP-V): unchanged; D-9 step 3 removes only the mode
  pictures no record or test reads.
- **O-7. `docs/media/missing-media.md` (owner, Q0239, 2026-12-18).** It is a handover file for the owner's local notebook
  agent only. No new item is added to it; project agents make the media they need themselves, within the media budget
  and the paid-generation rules. (Q0239 (a)–(c) are answered as the defaults of §9.)

## 11. Risks and stop rules

| # | Risk | Mitigation |
|---|---|---|
| K-1 | Forward matting of an `enter` morph seeded with `I` misses earth or legs that appear later (burrow, siege legs) | WP3 checks plate verdicts first on rows 1–2; **S-3** below |
| K-2 | Flow's Frames mode does not hold the subject's scale between `I` and `M` (a morph that zooms) | the seam and scale checks of the bake refuse it; a refusal goes back to the pipeline, never forced through |
| K-3 | The reframed `M` drifts in scale from the reframed `I` (Nano Banana re-composes) | the hand-in records both hashes; WP3 compares the two pictures' subject bounding boxes (alpha > 0) and reports a difference above 3 % of the frame height to the pipeline |
| K-4 | The memory plan lands between WP2 and WP4 and changes the bake's frame count | §5.1: WP4 records which budget it baked with; a re-bake is the memory plan's §10 step 2 |
| K-5 | `per_clip` removal moves a keyed record's spec hash | D-9 step 2's verify |

**Stop rules.**

- **S-1.** Any committed ledger line, manifest or provenance record changes bytes in WP1 or WP2: stop, fix, never
  re-record.
- **S-2.** A g3 mode atlas fails `audit-media --strict` or `verify-media --rebake` in WP4: stop; do not retire its
  placeholder; report.
- **S-3.** If the `enter` or `leave` plate sets of **both** pilot modes are refused by P-1 to P-9 or show cut matter
  on the sheets, stop WP4 and register **B-396** (morph clips cannot be matted forward from their start keyframe)
  with the plate verdicts; the remedy is an amendment (O-4), not a looser P-check.
- **S-4.** The owner rejects a sheet: the atlas is not committed; the slice goes back to the pipeline.

## 12. As built

### WP2 (branch `mode-handin-wp2`, 2026-12-17)

- **Origin order (D-3).** `bake-mode-videos` looks a clip up as `veo_origin_of_mode_clip`, then
  `external_origin_of_mode_clip`; a clip with neither line is refused naming both line kinds. The bake also refuses a
  clip whose `mode_clip_rejected` stands (a hand-in clip has no install step that would refuse it earlier).
- **Transparent reframe (D-7).** `framing::reframe_border` classifies the source's border (the
  `measure_bar_rgb` band, `max(1, short_side / 64)` pixels, on all four sides): all α = 255 keeps the backdrop path
  byte for byte; all α = 0 shrinks the picture with alpha-premultiplied Lanczos onto a transparent canvas, with no
  feather (`picture_feather_permille` is range-checked and has no effect), `ReframedPicture.margin_rgb: None`; any
  other border is refused (`BakerError::ValidationFailed`, "partly transparent"). `reframe-mode-picture` saves a
  transparent result as RGBA and an opaque one as RGB, as before.
- **`ReframeRecord.picture`.** Written by `bake-mode-videos --media-source` as the picture's path relative to the
  checkout (`MediaSource::picture`; a picture outside it is `ProvenanceError::MediaPictureOutside`). The commit is
  that of the atlas's slices' `media`. `verify-media --print paths` lists it at every commit the slices name, and
  `verify-media` checks `picture_sha256` there (a failure is reported as `reframe: …`).
  `every_shipped_reframed_picture_is_what_reframe_mode_picture_writes` skips a record with `picture`, and
  `every_shipped_mode_atlas_records_its_reframe` takes the hash of such a picture from the record.
- **Optional texts (D-8).** `ModeMediaSpec.enter`/`leave` are `Option<String>` read from a plain string (a custom
  deserializer, so the shipped `media_style.ron` is unchanged), `texts` defaults to empty; `ModeMediaSpec::has_texts`
  decides whether `check` requires every slice's text. `mode-veo` of a slice without a text fails in
  `build_mode_prompt` (`BakerError::DataFile`) before the ledger, the budget or any credential is read.
- **Re-bake.** `rebake_from_provenance` re-bakes a mode atlas with `ExternalClip` origins and plates from the record
  alone (origins and the reframe record are copied, clips and plate sets read from the media checkout); T-MH7's
  `verify-media --rebake` proves it byte for byte. No change was needed.
- **T-MH7.** P-2 binds a plate set to its clip's bytes and canonical decode, not to its file name
  (`plates::verify_plate_set`), so the positive test was built as planned: the committed fixture clip, copied under
  each slice's mode stem with the fixture plate set, handed in, baked with `--plates` and verified with
  `verify-media --rebake`.
- **KTX2 (§5.2).** The memory plan's WP1 is not on `main` (paused on Q0240), so WP2 writes no KTX2. WP2 lands
  first, so by §5.2's rule the memory plan's WP1 adds the `gpu_texture` call to `bake-mode-videos`; the orchestrator
  copies the §5.2 bullet into the memory plan as its amendment when this branch lands.
- **Tests.** T-MH6 and T-MH10 (`mode_media_tests.rs`), T-MH7 (`plates_tests.rs`), T-MH8 (`framing_tests.rs`), T-MH9
  (`provenance_tests.rs`). No committed ledger line, manifest or provenance record changed (S-1).

### WP4 (branch `mode-handin-wp4`, 2026-12-19)

- **Base.** Branch `media-memory-wp1b` (`cae38dd5`, memory plan WP1/WP1b with the damaged-media hand-in), merged
  with `mode-handin-wp2` (`ae943da8`) and `origin/main`. The two hand-ins met in `handin_media.rs`: a stem without a
  dash is a unit or damaged clip (`HandinSlot::Unit` carries its `SliceKey`, `Action` or `Damaged`), a stem with one
  a mode clip, whose damaged slice stays refused (§5.3). `referenced_paths` keeps the memory plan's masters and adds
  the reframed picture (D-7).
- **Frames and KTX2 (§5.1, §5.2, K-4).** The memory plan's WP1 is in this tree, so the atlases were baked once with
  its `frame_budget` (`per_slice: 48`): 48 frames of each slice's 59–60 at 15 fps, 192 layers, and
  `bake-mode-videos` already writes the KTX2 (`gpu_cli::write_gpu_texture`, added by the memory plan's WP1, so §5.2
  needs no change here): BC7 sRGB, 7.6 MiB (`burrow_scorpion-burrowed`) and 11.6 MiB
  (`railgun_crawler-siege_mode`). PNG masters: 25.1 MB and 40.8 MB (S-5).
- **`modes` entries.** Rows 1 and 2 kept their full entries; both already pin Idle and Attack (`pin_end: true`), which
  the delivery's `start+end` log lines need (WP3 finding 2). No seam was refused, so no `scale_lock` override.
  WP4 also added the bake-only entries (D-8) of rows 3 to 27, which their hand-in needs first (WP3 finding 1): every
  state they list is pinned (finding 2), the looping states (Idle, Walk, Cast) take the default seam repair of
  `loops.states` (`scale_lock: true, crossfade_frames: 2`) and Attack none; WP5 overrides a seam its bake refuses.
  Tests of the paid Veo path pick a mode whose entry has texts (`shipped_veo_modes` in `mode_media_tests.rs`).
- **Row 1's reframed picture (Q0254, default (b); answered (b) by the owner 2026-12-21).** The keyframe log of media `239df1a4` has no
  `reframe-mode-picture` line for `railgun_crawler-siege_mode_reframed_idle.png`: the pipeline ran the tool on the
  grey-flattened Idle picture (what Flow received) and made the transparent file itself in Python with the tool's
  geometry, because the tool refuses the transparent Idle picture (partly transparent border). A log line would
  misstate its origin, so the hand-in now accepts an unlogged reframed picture when it has the tool's geometry
  (`handin_media::check_reframe_origin`): `framing::compare_transparent_reframe` computes the tool's transparent
  reframe of the Idle keyframe at the mode's scale, whatever the source's border, and the picture must have no α > 0
  in the margin, a mean premultiplied difference of at most 250 thousandths of a step and at most 1,000 ppm of
  pixels with alpha off by more than 32. Measured: the delivered copy 25 / 0 ppm; the siege keyframe (another
  picture of the unit) 6,730 / 37,746 ppm. A logged tool line is accepted as before. The picture's SHA-256 is in the
  enter and leave lines (`keyframe_sha256`, `last_frame_sha256`) and in the atlas's `ReframeRecord`
  (`picture_sha256`, `picture: raw/keyframes_g3/railgun_crawler-siege_mode_reframed_idle.png`), which `verify-media`
  checks at the pinned commit. Tests: `framing` unit test
  `a_twin_of_the_transparent_reframe_compares_equal_and_a_moved_one_does_not`, `handin_tests.rs`
  `an_unlogged_reframed_idle_keyframe_is_accepted_only_with_the_tools_geometry`.
- **Hand-in.** `import-handin --media <checkout of 239df1a4> --clip <stem> --agent "owner (Flow pipeline of the media
  repository, flow/clips_v2.py)"` for the 8 clips: ledger lines 2162–2169 (`external_mode_clip_downloaded`, cost 0).
- **Bake.** `bake-mode-videos --unit <slug> --mode <mode> --videos-dir <checkout>/raw/videos_g3 --keyframes-dir
  <checkout>/raw/keyframes_g3 --plates <slice>=<checkout>/plates/g3/<stem>/<id> … --media-source
  <checkout>=239df1a4d8a21bff88324479e13d3690b00e51f5`. Plate sets: siege idle `2168d87976f26d43`, attack
  `40d41a4b3e44ef6e`, enter `2fe8a615eebdc4a4`, leave `de8a6218bf9fd634`; burrowed idle `c41794f3e963ac74`, attack
  `fb805bddecc286e0`, enter `b90e6a8baf11e5a0`, leave `ba636346dc7e669d`. Every slice is `Plates` with its `media`
  and an `ExternalClip` origin citing its line. S-3 did not fire: every enter and leave plate set passed P-1 to P-9,
  and the sheets show no cut matter.
- **Sheets (S-4 of the grey matting plan).** `matte-sheet` pages of both atlases are in
  `~/scratch/mode-handin-wp4/sheets/` for the owner's look; a rejection takes the atlas out again and sends the
  slice back to the pipeline.
- **D-9.** (1) Both `mode_atlases` entries and their two grants left `assets/media/interim_placeholders.ron`; the
  loader accepts an empty `grants` list (`placeholder_tests.rs`, `media_tests.rs`). (2) `"burrow_scorpion-burrowed":
  Opaque` left `matte.per_clip`: no shipped record is keyed (every atlas is plated), so no recorded matte spec hash
  covers it (K-5). (3) `assets/ai_keyframes/burrow_scorpion-burrowed.png`, `railgun_crawler-siege_mode.png` and
  `railgun_crawler-siege_mode_reframed_idle.png` stay: the paid Veo mode path's tests (`mode-veo --dry-run` in
  `mode_media_tests.rs`, O-3) and `every_shipped_reframed_picture_is_what_reframe_mode_picture_writes` read them;
  they wait for WP-V of the grey matting plan (A7.9). (4) DESIGN.md's media coverage row says the mode atlases are
  g3; B-395 records rows 1–2 done; B-378 says the list is empty and still owes the Swarm burrowed atlases (WP5).
- **Tests (T-MH11).** `media_tests.rs`: every shipped mode atlas is `Verified`, with no placeholder authority and
  nothing unchecked. `placeholder_tests.rs`: `a_list_that_still_retains_a_g3_mode_atlas_is_reported` (the audit's
  "listed as a retained mode atlas, but every slice names its media; remove its entry" problem, and `Verified`
  unlisted); the two retained-atlas tests now pick a shipped mode atlas from the catalog and, for the audit test,
  drop its records' media references in the temporary bundle, as a pre-g3 retained atlas had none.
  `mode_media_tests.rs`: the reframe test accepts an `ExternalClip` enter origin. `client/tests/battle_card_tests.rs`:
  the placeholder label test's fixture list now also retains the first shipped mode atlas (the shipped list is empty).
- **Captures.** `showcase take --take effects` (radeon, `with-gpu-lock`, Xvfb): the `entrench` scene shows the
  burrowed mounds and sieged crawlers from the new atlases with no placeholder label; stills and the take in
  `~/scratch/mode-handin-wp4/capture/`. `verify-media --rebake --gpu-exact` of both atlases against the media
  checkout at `239df1a4`: 2 passed.

### WP5 batch 1 (branch `mode-handin-wp5`, 2026-12-19)

- **Scope.** Rows 3 to 12 of `missing-media.md` §2.2, the Sylvan Swarm burrowed atlases, from media `239df1a4`: 39
  clips (5 + 5 + 4 + 4 + 4 + 3 + 4 + 3 + 4 + 3; the brief's 41 was a miscount). Base: branch `mode-handin-wp4`
  (`5a0da9f7`). The bake-only `modes` entries of WP4 (D-8) were enough; `media_style.ron` is unchanged.
- **Hand-in.** `import-handin --media <checkout> --clip <slug>-burrowed_<slice> --agent …` for the 39 clips: 39
  `external_mode_clip_downloaded` lines (cost 0). The agent text names Flow (`flow/clips_v2.py`) for rows 3 and 4 and
  the Vertex Interactions API driver (`flow/omni_api.py`) for rows 5 to 12, as the owner's notes state.
- **Bake.** `bake-mode-videos` per row (170 to 410 s each) with `--plates <slice>=<checkout>/plates/g3/<stem>/<id>`
  and `--media-source <checkout>=239df1a4…`; 48 frames per slice, BC7 sRGB KTX2. **No seam was refused**, so no state
  needed the A3.9 `scale_lock: false` override. Plate sets (idle/walk/attack/cast/enter/leave as the row has them):
  rhino_beetle `ba7f1998`, `b5d99e9a`, `3b210f26`, —, `9005489c`, `a0816c17`; nectar_worker `a8e63d42`, —, `c3671998`,
  `5a3d23d2`, `77770de1`, `4eb5c7c0`; razor_mantis `e3f33d40`, `3c682ea8`, `48db6589`, `0e0bb183`; volatile_tick
  `b3ef7e61`, `aeaf38da`, `40b15cb7`, `d82c4b0d`; mortar_stag `f7b6ee9e`, `90ab3b41`, `485b108d`, `f17c105a`;
  thorn_viper `1e606c55`, `5e3d172a`, `4bd7c3a6`; stag_behemoth `b77e168a`, `04e07fb5`, `bce10c1d`, `665f4b66`;
  hive_matron `43add4d7`, `7ae100cd`, `7115a8e7`; mycelium_shaman `a11424e1`, `2db81371`, `bec5e47d`, `fe9cbf4d`;
  moss_seedpod_dome `137bd118`, `753ada4a`, `75581eb0`. Every slice is `Plates` with its `media`.
- **Sizes (S-5).** PNG masters 35, 41, 23, 30, 23 MB (rows 3–7, one commit, 152 MB) and 18, 41, 19, 28, 18 MB (rows
  8–12, a second commit, 124 MB); KTX2 5.5 to 14.5 MB each.
- **Sheets.** `matte-sheet` pages of the ten atlases are in `~/scratch/mode-handin-wp5/sheets/` for the owner's look
  (S-4); a rejection takes the atlas out again and sends the slice back to the pipeline.
- **Docs.** `missing-media.md` rows 3–12 are `shipped`, its retained-placeholder paragraph is corrected; DESIGN.md
  B-378 (presentation part fixed), B-395 (15 modes remain: rows 13–27) and the media coverage row; the plans README
  row.
- **Checks.** `verify-media --rebake --gpu-exact` of the ten atlases against the checkout at `239df1a4`: see the
  commit's verification line below.

### WP5 batch 2 (branch `mode-handin-wp5b`, 2026-12-19)

- **Scope.** Rows 13 to 23 of `missing-media.md` §2.2, the Nocturne Coven burrowed atlases, from media `239df1a4`: 43
  clips (5 + 4 + 4 + 4 + 5 + 3 + 4 + 4 + 3 + 4 + 3). Base: branch `mode-handin-wp5` (`fbcecd7a`). The bake-only `modes`
  entries of WP4 (D-8) were enough; `media_style.ron` is unchanged.
- **Hand-in.** `import-handin --media <checkout> --clip <slug>-burrowed_<slice> --agent …` for the 43 clips: 43
  `external_mode_clip_downloaded` lines (cost 0); the agent text names the Vertex Interactions API driver
  (`flow/omni_api.py`) for every row, as the owner's notes state.
- **Bake.** `bake-mode-videos` per row (184 to 320 s each), 48 frames per slice, BC7 sRGB KTX2. **No seam was
  refused**, so no state needed the A3.9 `scale_lock: false` override. Plate sets (idle/walk/attack/cast/enter/leave as
  the row has them): ghoul_thrall `2d3fd4e0`, `ecabcf49`, `b763e5ac` (cast), `66b4321c`, `b504302b`; crypt_stalker
  `5b11467b`, `1c7691c5`, `05c12dca`, `32e9bac3`; blighted_bloater `c8d87351`, `b9d32687`, `a5a3b32c`, `18ebbf83`;
  necro_mortar `ad1cb424`, `87acf780`, `39a7c885`, `48163264`; bone_juggernaut `15bcbce5`, `2359caf4`, `32bdd089`,
  `aa13a61a`, `2e027893`; blood_spitter `b5f63287`, `4cf16d7e`, `9286f303`; grave_burrower `7221fb01`, `22c7fad8`,
  `d9211720`, `cd826dae`; abomination_behemoth `9a565d01`, `5a08a91c`, `45bffae0`, `2d5ae109`; vampire_matriarch
  `de72577c`, `45a964fb`, `ad096266`; necro_acolyte `6affd89a`, `c8b9b71b`, `daf78dbe`, `c0430605`; grave_cairn
  `0ffd7aa0`, `e1c8e4bd`, `505d327a`. Every slice is `Plates` with its `media`.
- **Sizes (S-5).** PNG masters 47, 46, 53, 59 MB (rows 13–16, one commit, 205 MB), 70, 42, 31, 60 MB (rows 17–20, 203
  MB) and 39, 36, 14 MB (rows 21–23, 89 MB); KTX2 3.9 to 29 MB each.
- **Sheets.** `matte-sheet` pages of the eleven atlases are in `~/scratch/mode-handin-wp5b/sheets/` for the owner's look
  (S-4); a rejection takes the atlas out again and sends the slice back to the pipeline.
- **Docs.** `missing-media.md` rows 13–23 are `shipped`; DESIGN.md B-378, B-395 (4 modes remain: rows 24–27) and the
  media coverage row; the plans README row.
- **Checks (batch 2).** `verify-media --rebake --gpu-exact` of the eleven atlases against the checkout at `239df1a4`:
  11 passed, 0 failed (rc=0, frame-budget Notes only). `asset_baker` `mode_media_tests`, `placeholder_tests`,
  `media_tests` (8, 24 and 13 tests) and `client` `runtime_media_tests` (30) pass. The last test needed one change:
  `burrowed_stances_without_an_atlas_are_drawn_from_their_units_clips` required at least one burrowed stance without
  an atlas, and batch 2 gave the last such stances (the Coven's) theirs; it now requires that the catalog has burrowed
  stances with atlases and keeps the no-atlas rules for a future stance without media.

### WP5 batch 3 (branch `mode-handin-wp5c`, 2026-12-20)

- **Scope.** Rows 24 to 27 of `missing-media.md` §2.2, the four non-burrowed stances, from media `239df1a4`: 17 clips
  (the brief counted 14; the rows list 5 + 5 + 4 + 3): `colossus_mech` `high_impact` (idle, walk, attack, enter, leave),
  `vector_interceptor` `assault_mode` (idle, walk, attack, enter, leave), `sky_bastion` `defender_mode` (idle, attack,
  enter, leave) and `stealth_eye_orb` `surveillance` (idle, enter, leave). Base: branch `mode-handin-wp5b` (`cd721567`).
  The four catalog modes exist (`units.ron`) and the bake-only `modes` entries of WP4 name them, so the bake picked the
  right mode with no code change; `high_impact` accepted its Walk slice.
- **Hand-in.** `import-handin` for the 17 clips: 17 `external_mode_clip_downloaded` lines (cost 0); the agent text names
  the Vertex Interactions API driver (`flow/omni_api.py`) for every row.
- **Bake.** `bake-mode-videos` per row (183 to 561 s), 48 frames per slice, BC7 sRGB KTX2. **One seam was refused**: the
  Walk slice of `colossus_mech-high_impact` (fitted growth 0.57 %, largest departure from the fitted line 1.22 %, above the
  0.5 % steady-zoom limit). Per the A3.9 rule its seam is now `Some((scale_lock: false, crossfade_frames: 0))` in the
  `modes` entry of `media_style.ron` (a comment says why) and the row was re-baked. The other 16 clips needed no override.
  Plate sets: colossus_mech `d1524de0`, `744b4ba4`, `b52d2f57`, `2d8547f0`, `0111f96f`; vector_interceptor `8ff52af9`,
  `34012025`, `46c0cc4b`, `b1ec4b42`, `264ea7d9`; sky_bastion `fd923ac8`, `be2bce23`, `d643803e`, `27c5ea4b`;
  stealth_eye_orb `dbf439de`, `c807d69c`, `eaa6f5e2`. Every slice is `Plates` with its `media`.
- **Sizes (S-5).** PNG masters 32, 31, 32 and 51 MB (146 MB, one commit); KTX2 9, 10, 10 and 16 MB.
- **Sheets.** `matte-sheet` pages of the four atlases are in `~/scratch/mode-handin-wp5c/sheets/` for the owner's look (S-4).
- **Docs.** `missing-media.md` rows 24–27 are `shipped`; DESIGN.md B-395 is fixed (all 27 modes ship their own atlas),
  B-378 and the media coverage row (27 mode atlases); the plans README row.
- **Smog goldens (orchestrator's finding on the batch 2 quick gate).** `client/smog_golden_tests` was red on the four system
  goldens on the branch chain `mode-handin-wp4` → `wp5b`. The cause is **not** a mode atlas: with `assets` put back to
  the tree of `origin/main` all four pass on their recorded values; with the asset trees of `4201ae32` (the BC7 set,
  flipbook media memory WP1b, one `.ktx2` for every atlas), `07ba5e3d` (WP4), `85e869e5`, `bf781dc7`, `6824354c`,
  `c1cea9f0`, `11c0f45e` and `fdd8e2e1` (this batch) the four values are identical (startup `0xb16e_ff07_21c1_8b57`,
  Visual Lab `0x2921_7f79_334c_d264`, swarm `0xb165_d6c2_fd0f_f19f`, live battle `0x04d3_178e_f045_128d`); and with every
  `.ktx2` moved out of the final tree all four pass on the old values (so no smog code, shader or `media_style.ron`
  change moved them). Each of the four runs the production app on the real asset root, whose bubbles bind a
  `.ktx2` where one exists. They were re-recorded once, on the final tree, in a commit of their own (the old values are
  in the test's header); the branch that adds the BC7 set (`media-memory-wp1b`) did not re-record them, so any tree
  carrying it needs the same four values. Method and logs: `~/scratch/mode-handin-wp5c/logs/smog/`.
