# Blueprint: Damaged Media State (Units and Buildings Show Their Damaged Clip Below a Life Threshold)

The owner (chat, 2026-12-16): "I have created videos of damaged buildings but also of damaged units. Please implement
that videos switch to the 'damaged' version below a threshold (use the 'undamaged' video if no 'damaged' version
exists)." And, the same day, after the round was briefed: the owner prepares the game assets (matting, plate sets,
baked atlases) on another machine as soon as the code can use them; agents do not create or bake damaged media.

This plan therefore covers the **code side only**: the atlas and provenance format that carries a damaged clip, the
baker's support for it (hand-in, bake, re-bake, audit, verification, placeholders), the client rule that switches a
bubble to its damaged clip below a life threshold read from data, with hysteresis and a fallback to the undamaged
clip, and tests that use temporary fixtures only. §9 states exactly what the owner delivers.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-16 against `main` at `27a14f66`
and the media repository (`close2/space-scuffle-media-pipeline`) at `0f4bfe21`. Presentation and tooling only: no
simulation crate, golden replay, checksum schema or gameplay value changes (§7).

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows each merge.
- Owner decisions are in §10 and in [Q0236](../questions/open/0236-damaged-media-threshold-and-layout.md), each with
  the default agents build meanwhile.
- Numbers: Q0236 and bugs **B-391** (pre-assigned; used for the recorded minor deviation of D-6) and **B-392**
  (pre-assigned, not used: released). No schema number.

---

## Contents

1. What exists today
2. Census of the damaged media (information for the owner)
3. Requirements and charter mapping
4. Design decisions
5. Data formats
6. Tests
7. Determinism, goldens and replays
8. Work packages
9. Hand-off: what the owner delivers
10. Decisions for the owner
11. Out of scope and recorded decisions
12. Risks and stop rules

---

## 1. What exists today

### 1.1 Atlases and slices

- An identity's media is one **atlas**: `assets/textures/<slug>.png` (a vertical strip of square frames),
  `<slug>.flipbook.ron` (`asset_baker::manifest::FlipbookAtlasMeta`) and `<slug>.provenance.ron`
  (`asset_baker::provenance::MediaProvenance`). The client uploads it as one `Texture2DArray`, one layer per frame
  (`client::media::texture_array`).
- A manifest maps each `AnimState` (`Constructing`, `Idle`, `Walk`, `Attack`, `Cast`, `Die`; `sim_types::enums`) to
  an `ActionSlice` (`start_frame`, `frame_count`, `looping`, `hold_last_frame`, `duration_ms`). A **mode atlas**
  `<slug>-<mode>` (plan `2026-11-09-effect-visualization.md` WP13) adds a second map, `morphs`, absent from every
  default atlas so committed manifests keep their bytes. The provenance record mirrors it (`states`, `morphs`).
- What one slice of an atlas holds is named by `asset_baker::manifest::SliceKey` (`Action(AnimState)` or
  `Morph(Morph)`); its `stem()` is the file-name word (`idle`, `enter`, ...), and the ledger, the bake, the re-bake
  (`rebake::slices`), the plate store and the provenance all key by it.
- The strip is at most `MAX_ATLAS_STRIP_HEIGHT` = 16 384 px (`asset_baker::prompts`), so a 512-px atlas holds at most
  32 frames, divided evenly among its slices (`ffmpeg_importer::frames_per_state`). On `27a14f66` the 150 default
  atlases hold 2 distinct slices of 16 frames (78 atlases), 3 of 10 (68) or 4 of 8 (4).

### 1.2 The hand-in and the bake

- `asset_baker import-handin --media <checkout> --clip <stem> --agent <who>` (`handin_media::import_media_clip`)
  checks a clip of the media repository and writes its ledger line. `clip_identity` splits the stem at its last `_`
  into slug and state word; `state_for_word` accepts a state's stem or a unique shortening. `damaged` names no
  state and is refused (module docs of `handin_media.rs`; test `state_for_word("damaged") == None`).
- `asset_baker bake-unit-videos --unit <slug> --idle … --walk … --attack … --constructing … --cast …` with
  `--plates STATE=DIR`, `--external-origin STATE=FILE` and `--media-source ROOT=COMMIT` bakes one atlas with its
  provenance; `rebake --plates-store` reproduces an atlas from its provenance; `audit-media --strict` and
  `verify-media` check the provenance against the ledger and the pinned media repository commit (CI job
  `media-verify`); `placeholders install | check` copies a donor's atlas for an interim placeholder identity
  (plan `2026-12-15-swarm-playable.md` D-4).

### 1.3 The client

- `client::media::load_registry` admits every catalog identity's atlas at startup (`register`) and each mode atlas
  (`register_modes`, which requires `required_mode_slices`).
- Per live bubble, `scene_controller::LiveBubbleFrame::new` picks the atlas (`flipbook_clock::shown_stance`), the
  displayed action (`displayed_action`), advances the bubble's `FlipbookPhase` (`action`, `stance`, `since`;
  restarted when either changes) and packs the lanes (`battle_lanes`, `battle_uniform`). The Lab preview packs
  `scene_lanes` from `LabState` (which has an `hp_ratio` slider).
- The record's life fraction is `BubbleRenderInstance::hp_ratio`; `damage_look_ratio()` returns
  `construction_hp_ratio` on a foundation (damage only, B-210) and `hp_ratio` otherwise. The dome shader already
  draws a damage look from it: cracks below 0.75, the critical brown-out below 0.35 (`assets/shaders/bubble_dome.wgsl`,
  `BROWNOUT_FLOOR`). Shields are a separate ratio (`shield_ratio`).

### 1.4 Memory

B-388 (fixed on branch `b262-diag`, `cd6ce1bb`, not yet on `main` at `27a14f66`) measured that the shipped atlases decode to 4.65 GiB of texture
arrays (2.99 GiB unique) and that CI's gate kills client test targets at its 13 GiB per-target limit. Any design that
adds texture memory per identity competes with that limit (D-2).

## 2. Census of the damaged media (information for the owner)

Media repository at `0f4bfe21` (pulled 2026-12-16, read only):

| What | Count | Notes |
|---|---|---|
| Identities with media (`raw/videos_g3/*_idle.mp4`) | 150 | every default atlas of `assets/textures/` (153 files minus `concept_video` and the two mode atlases) |
| `*_damaged.mp4` clips | **150** | every identity; 135 from the g3 run (`05c75f50`), 15 from `8bc8d48b` |
| `*_damaged` keyframes (`raw/keyframes_g3/`) | 150 | each damaged clip starts and ends on its own keyframe (`grey/<slug>_damaged.png start+end` in `log.md`) |
| Damaged plate sets (`plates/g3/<slug>_damaged/<id>/`) | **135** | the README: "raw material for a later damaged state; the game does not bake them yet" |
| Damaged clips **without** a plate set | 15 | below; all 15 identities are interim placeholders on `main` |
| Damaged clips of other states (walk, attack, ...) | 0 | |
| Damaged clips of mode atlases (`burrow_scorpion-burrowed`, `railgun_crawler-siege_mode`) | 0 | |

By faction and kind (the 135 identities of `prompts/roster.json`, which predates the 15): Automaton Directorate 17
structures and 13 units, Cosmic Enclave 16 and 15, Nocturne Coven 17 and 16, Sylvan Swarm 17 and 24; every one has a
damaged clip and a damaged plate set.

The 15 without a plate set (each is listed in `assets/media/interim_placeholders.ron`; the plate sets they do have are
in brackets): `blighted_bloater_shroud` [idle], `burial_shroud` [idle], `crypt_grub` [idle, walk],
`dread_nosferatu_shroud` [idle, walk], `grave_burrower_shroud` [idle], `grave_cairn` [construct, idle],
`moss_seedpod_dome` [construct, idle], `napalm_brawler` [idle, walk], `necro_mortar_shroud` [idle], `shadow_maw`
[construct, idle], `soul_ferry` [idle, walk], `soul_ferry_shroud` [idle, walk], `star_dreadnought` [attack, idle,
walk], `tunnel_maw_dome` [construct, idle], `twin_soul_avatar` [none].

**What the clips show** (`prompts/states_g3.py`, `clip(e, "damaged")`): "The damaged <name> stays in place
[hovering]. Small flickering fires burn, dark grey smoke rises, sparks and embers drift. It does not fire." with the
house loop sentence ("Seamless loop: the last frame matches the first"). Every damaged clip is therefore a **damaged
Idle**: a stationary loop. No damaged walk, attack, cast or construction clip exists.

**Matting:** the 135 plate sets passed the baker's checks (P-1 to P-9) when made; the 15 need a matting run first.
Both are the owner's (owner update 2026-12-16); this plan creates no media.

## 3. Requirements and charter mapping

| # | Requirement | Charter | Where |
|---|---|---|---|
| R1 | A bubble whose life fraction is below a threshold shows its damaged clip | owner request | D-4, WP3 |
| R2 | A state with no damaged clip shows its undamaged clip | owner request | D-3, WP3 |
| R3 | The threshold is data, read at run time | §1.1 (no magic numbers), §3.3 | D-5, WP3 |
| R4 | No identity is named in code; damaged slices are discovered from the manifest | §3.3, C5, C6 | D-1, all WPs |
| R5 | Existing manifests and provenance records keep their bytes | grey-matting plan, B-388 | D-1, WP1 |
| R6 | No flicker at the threshold | review | D-5 |
| R7 | Baker hand-in, bake, re-bake, audit and verification accept a damaged slice with full provenance | §1.2 | WP1, WP2 |
| R8 | Tests use temporary fixtures; nothing procedural under `assets/` | §1.2 | §6 |
| R9 | No allocation in steady state; no new texture per switch | §3.3 | D-2, D-4 |
| R10 | StarCraft II basis for the default threshold, cited | §8 | D-6 |
| R11 | No simulation crate changes; goldens unchanged | §3.1 | §7 |

## 4. Design decisions

### D-1. A damaged slice is a variant of a state: `SliceKey::Damaged(AnimState)`

The damaged look is a **condition** of a state, not a new action: the simulation publishes no "damaged" action, and a
damaged unit still idles, walks and attacks. So `AnimState` is not extended (that would touch `sim_types`, the
snapshot and the `ALL` consumers for a presentation-only concept). Instead:

- `SliceKey` gains `Damaged(AnimState)`: "the damaged variant of this state's clip".
- Stems: `Damaged(Idle)` is `damaged` (the media repository's name, `<slug>_damaged.mp4`); every other
  `Damaged(s)` is `damaged_<state stem>` (`damaged_walk`, `damaged_attack`, ...), so a later damaged walk clip needs
  no format change. `SliceKey::parse` reads both; `damaged` is matched exactly, never as a shortening.
- `FlipbookAtlasMeta` gains `damaged: BTreeMap<AnimState, ActionSlice>` and `MediaProvenance` gains
  `damaged: BTreeMap<AnimState, StateProvenance>`, both `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`
  exactly like `morphs`, so every committed manifest and record keeps its bytes and hash (R5). No provenance
  format version bump: the precedent of `morphs`, and an older baker reading a newer record fails loudly through
  `deny_unknown_fields`.
- Validation (`FlipbookAtlasMeta::validate`): a damaged slice obeys the slice rules (frames, range, positive
  duration); its state must be one of `Idle`, `Walk`, `Attack`, `Cast` (a damaged `Constructing` or `Die` is
  refused: a foundation shows its build progress and a death its own clip); and the atlas must hold the undamaged
  slice of the same state (a damaged slice without its base could never be reached, D-3). A mode atlas with a
  damaged slice is refused at bake and at client admission (§11, O-2).
- Every exhaustive `match` on `SliceKey` in the baker (`ffmpeg_importer`, `provenance`, `rebake`, `ledger`,
  `matte_check`, `matte_sheet`, `mode_cli`, `paid_clip`, `media`, `media_reference`) gains the arm; the compiler finds
  them. Where a slice needs its state's per-state data (the loop treatment of `media_style.ron`'s `loops`, the seam
  repair), `Damaged(s)` uses `s`'s.

### D-2. The damaged slice lives in the identity's own atlas (memory-neutral), not in a second atlas

Two layouts were weighed:

| | (a) in the default atlas (**built**) | (b) a second atlas `<slug>-damaged` (as mode atlases) |
|---|---|---|
| Texture memory | unchanged: the strip stays ≤ 32 frames | + one array per identity: ≈ 2.3 GiB at 16 frames of 512 px for 150 identities, on top of B-388's 4.65 GiB, against CI's 13 GiB per-target limit |
| Frames of the other states | the even split shrinks: 2 slices of 16 → 3 of 10 (78 atlases), 3 of 10 → 4 of 8 (68), 4 of 8 → 5 of 6 (4) | unchanged; the reviewed atlases keep their bytes |
| Switch cost in the client | a lanes change only (same texture and material) | a texture rebind per switch (a material change) |
| Owner's work | re-bake each identity with its damaged clip (all slices re-baked from their plate sets) | bake one new small atlas per identity |

The default is (a), because memory is the binding constraint today (B-388 turned `main` red at CI's per-target limit)
and because the switch is then a uniform change only (R9). The loss of frames is real: owner-approved atlases are
re-baked with fewer frames per state, and their sheets need the owner's look again. Q0236 (c) asks; the client rule
(D-3, D-4) is identical for (b) except for where the slice is looked up, so switching later changes the baker's
output and the lookup only.

### D-3. What a damaged bubble shows: the damaged variant of its displayed state, else the undamaged state

With the damaged look active (D-4), the bubble shows `damaged[action]` if the atlas has it, else `actions[action]`
as today. `displayed_action` is unchanged (Attack through the cooldown, etc.). Consequences with today's media
(damaged Idle only):

| Displayed action | Damaged look active, shows |
|---|---|
| `Idle` (a unit standing, a finished building) | the damaged clip |
| `Walk`, `Attack`, `Cast` | the undamaged clip (no damaged variant exists; a stationary burning loop while walking would slide) |
| `Constructing` | the construction clip (no damaged variant may exist, D-1); the dome's damage look still shows damage |
| `Die` | the death clip |
| in a mode atlas (sieged, burrowed) or a morph | the mode atlas's undamaged slice (O-2) |

The owner's fallback rule ("use the undamaged video if no damaged version exists") is this table's general form,
per identity and per state. A building that is not producing shows `Idle`, so every damaged finished building burns;
a producing building publishes `Idle` too (production progress is not an action), so it burns as well.

### D-4. The switch is a per-bubble latch on the life fraction, kept in `FlipbookPhase`

- **Input:** `BubbleRenderInstance::damage_look_ratio()` (life, never shields; on a foundation its damage only), the
  same value the dome's damage look reads, so the clip and the cracks agree.
- **Latch:** `FlipbookPhase` gains `damaged: bool`, the hysteresis state, independent of whether the current state
  has a damaged clip (so a damaged unit that stops walking shows its damaged Idle at once). Rule, with
  `enter_below < leave_at` from data (D-5):
  - a new bubble (no prior phase) starts latched iff `ratio < enter_below`;
  - a latched bubble unlatches iff `ratio >= leave_at`;
  - an unlatched bubble latches iff `ratio < enter_below`.
  The latch is a pure function `damaged_look(previous: Option<bool>, ratio: f32, rule: &DamagedLook) -> bool` in
  `flipbook_clock`, unit-tested at and around both edges.
- **Shown slice and restart:** the phase also records whether the **shown slice** is the damaged variant
  (`shows_damaged = damaged && meta.damaged.contains_key(&action)`), and `since` restarts when the action, the stance
  or `shows_damaged` changes, exactly like an action change today. A latch change on a state without a damaged clip
  therefore restarts nothing. The cut is hard, as between states (the media repository's design note: "hard cuts
  between states are fine").
- **Lanes:** `battle_lanes` takes the slice from `meta.damaged` when `phase.shows_damaged`, else from `meta.actions`;
  timing (loop, once, hold) is the slice's own, as for any state.
- **Where:** the live battle (`LiveBubbleFrame::new`), remembered structure images (their record's ratio), and the
  Lab preview (`scene_lanes` callers in `scene_controller`, from the Lab's `hp_ratio` slider, so the owner can review a
  damaged clip by dragging the slider). The inspector portrait and the swarm scene show the undamaged clip (O-3).
- **Cost:** two `bool`s in `FlipbookPhase`, written with `set_if_neq` as today; the `PERFORMANCE RATIONALE` block on
  `FlipbookPhase` is updated (eight bytes become ten, padded). No allocation, no new texture, no material change
  (D-2 (a)): a switch changes the uniform's lanes only.

### D-5. The threshold is data: `assets/catalog/damaged_look.ron`

```ron
// assets/catalog/damaged_look.ron
// When a bubble shows the damaged variant of its clip (plan docs/plans/2026-12-16-damaged-media-state.md, D-4).
// Read by the client at startup; editing it needs no rebuild (charter §3.3).
(
    format_version: 1,
    // Life fraction (0..1, life over maximum life; on a foundation, its damage only) below which a bubble turns
    // damaged: StarCraft II 5.0.14's fire stage, `LifeLTOneThird` (D-6).
    enter_below: 0.333,
    // Life fraction at or above which a damaged bubble turns undamaged again; above `enter_below`, so a unit healed
    // and hit around the threshold does not flicker (hysteresis, a recorded minor deviation, B-391).
    leave_at: 0.40,
)
```

- Loaded strictly at startup like `bubble_optics.ron` (`client::bubble_optics::load_style` is the pattern): a missing
  file, a parse error, a value outside `0 < enter_below < leave_at <= 1`, or a non-finite value is a typed error that
  stops presentation through `media::reject`'s path, never a silent default (charter §1.2).
- A `Resource` (`DamagedLook`) read by the battle and Lab systems; no global state.
- Units and structures share one rule (D-6, Q0236 (b)). A per-identity override is out of scope (O-4).

### D-6. StarCraft II basis for the default

The 5.0.14 game data (SC2Mapster SC2GameData at `5444e12f13`, "SC2 5.0.14.94342", the local copy
`~/scratch/combat_wp3_data/`) stages a structure's damage look by **life fraction**:

| Source | Rule |
|---|---|
| `liberty ValidatorData:1482` `BurnDownLightSmoke` | Terran structure, life `< 0.666` and `>= 0.5`: light smoke |
| `liberty ValidatorData:1488` `BurnDownHeavySmoke` | life `< 0.5` and `>= 0.333`: heavy smoke |
| `liberty ValidatorData:1494` `BurnDownFire` (`LifeLTOneThird`, line 1465: `LT 0.333`, `Fraction`) | life `< 0.333`: fire |
| `liberty BehaviorData:1331` `TerranBuildingBurnDown` | the burn-down damage buff, disabled unless `BurnDownFire` holds |
| `liberty ValidatorData` `ZergBleedLight`/`Heavy`/`Profusely` (line 1520) | the same three life bands for Zerg structures |
| `liberty ValidatorData:384` `ProtossBurnDownFire` | Protoss: shields `< 0.25` (`ShieldLQuarter`, line 776) **and** life `< 0.75` (`LifeLTThreeQuarter`, line 372) |

(The actor data that draws these looks is not in the local copy; the validators' names and the Terran behaviour show
the bands.) The wiki mirror (`starcraft-fandom/pages/Fire.wikitext`) says "about 1/4"; the data is authoritative.

The owner's damaged clips show "small flickering fires" and smoke, the **fire** stage, so the default is life
`< 0.333` for every identity. Recorded as minor deviations (B-391, added to `DESIGN.md` §4 by WP3):

1. One rule for all four factions: the Protoss analogue (Cosmic Enclave) turns damaged by life alone, where 5.0.14
   also requires shields below a quarter and uses three quarters of life.
2. Units turn damaged too (the owner asked for it); 5.0.14 stages only structures this way.
3. Hysteresis: SC2 has none (its validators are re-evaluated each period); the band to 0.40 is ours, against flicker
   when a unit is healed and hit around the threshold.
4. One damaged stage instead of three (light smoke, heavy smoke, fire): the owner made one clip.
5. The simulation's Terran burn-down damage is not part of this plan (it is a mechanic, not media; O-5).

## 5. Data formats

### 5.1 Manifest (`<slug>.flipbook.ron`) with a damaged slice

```ron
(
    name: "<slug>",
    frame_width: 512,
    frame_height: 512,
    fps: 15,
    total_frames: 30,
    layout: VerticalStrip,
    actions: {
        Constructing: (start_frame: 10, frame_count: 10, looping: false, hold_last_frame: true, duration_ms: Some(4000)),
        Idle: (start_frame: 0, frame_count: 10, looping: true, hold_last_frame: false, duration_ms: Some(3933)),
    },
    damaged: {
        Idle: (start_frame: 20, frame_count: 10, looping: true, hold_last_frame: false, duration_ms: Some(4000)),
    },
    alpha: Straight,
)
```

Slices are packed in `SliceKey` order (actions, then damaged variants, then morphs), which is the bake's existing
"pack in key order" rule with the new variant ordered between `Action` and `Morph`.

### 5.2 Provenance (`<slug>.provenance.ron`)

`damaged: { Idle: (clip: "<slug>_damaged.mp4", clip_sha256: …, start_frame: …, frame_count: …, origin:
ExternalClip(…), decode: …, matte: Some(Plates(…)), media: …) }`, the same `StateProvenance` as every state,
including the media-repository reference (`media`, grey-matting plan Amendment 7 §A7.4) that `verify-media` checks.

### 5.3 Ledger

The hand-in's `external_downloaded` line names the slot `damaged` (the existing `slice_name` serializer over the
extended `SliceKey`).

### 5.4 Names

| Thing | Name |
|---|---|
| clip (media repository) | `raw/videos_<g>/<slug>_damaged.mp4`; later variants `<slug>_damaged_<state>.mp4` |
| keyframe | `raw/keyframes_<g>/<slug>_damaged.png` (the clip's own word, accepted by the hand-in's picture rule) |
| plate set | `plates/<g>/<slug>_damaged/<plate-set id>/` |
| bake flag | `bake-unit-videos --damaged <clip>`; per-slot keys `damaged=` / `damaged_<state>=` in `--plates`, `--external-origin` |
| manifest / provenance key | `damaged: { Idle: … }` |
| client data | `assets/catalog/damaged_look.ron` |

Stem parsing in the hand-in (`clip_identity`): split at the last `_`; if the word is exactly `damaged`, the slot is
`Damaged(Idle)` of the slug before it; else, if the part before the word ends in `_damaged` and that part is not a
catalog slug, the slot is `Damaged(state)` of the slug before `_damaged`; else the existing rule. The identity must
publish the base state (`published_states`).

## 6. Tests

All fixtures are temporary (`tempfile` bundles, the existing `crates/asset_baker/tests/fixtures/` plate fixture, clips
generated into a temp dir by the existing ffmpeg test helpers); nothing is written under `assets/` (charter §1.2).
The shipped data file `assets/catalog/damaged_look.ron` is real data, not media, and is loaded by a test from its
runtime path.

| Crate / file | Test (subject) | WP |
|---|---|---|
| `asset_baker` unit (`manifest.rs`) | `SliceKey` stems and parse round trip for every `Damaged(s)`; `damaged` is never a shortening; order Action < Damaged < Morph | 1 |
| `asset_baker/tests/manifest_tests.rs` | a manifest with `damaged` round-trips; every shipped manifest re-serialises to its exact bytes (R5); validation refuses a damaged `Constructing`/`Die`, a damaged slice without its base, an out-of-range damaged slice, a damaged slice in a mode atlas | 1 |
| `asset_baker/tests/provenance_tests.rs` | a record with `damaged` round-trips; every shipped record keeps its bytes; `verify-media`'s reference form covers a damaged slot | 1 |
| `asset_baker/tests/bake_integrity_tests.rs` | a bake with `--damaged` packs actions, then the damaged slice, divides the frame budget over all slices, writes provenance for it; `rebake` reproduces it byte-for-byte | 2 |
| `asset_baker/tests/plates_tests.rs` | a plated bake whose `damaged=` plate set comes from the committed fixture store | 2 |
| `asset_baker/tests/handin_tests.rs` | `import-handin` accepts `<slug>_damaged` (ledger slot `damaged`), refuses `damaged` for an unknown slug, resolves `<slug>_damaged_walk`, and still refuses a shortening of `damaged` | 2 |
| `asset_baker/tests/media_tests.rs` | `audit-media --strict` verifies an atlas with a damaged slice and refuses one whose damaged provenance is missing or wrong | 2 |
| `asset_baker/tests/placeholder_tests.rs` | `placeholders install` of a donor with a damaged slice copies it; `check` passes; the label is unchanged | 2 |
| `client` unit (`flipbook_clock.rs`) | `damaged_look` latch at, below and above both edges, from a new and an existing phase; `shows_damaged` only with a damaged slice; `since` restarts on a shown-slice change only; `battle_lanes` takes the damaged slice | 3 |
| `client` unit (damaged-look loader) | the shipped file loads; missing file, bad order, out-of-range and non-finite values are typed errors | 3 |
| `client/tests/runtime_media_tests.rs` | a temp bundle with a damaged slice is admitted; a mode atlas with one is refused with a typed error; the shipped bundle loads unchanged | 3 |
| `client/tests/battle_flipbook_tests.rs` | a session where a unit is hit below the threshold: the Idle bubble's lanes switch to the damaged slice, a Walk keeps the undamaged slice, healing to between the edges keeps it damaged, to `leave_at` restores it; an atlas without a damaged slice never switches | 3 |
| `client/tests/lab_scene_tests.rs` | the Lab preview with `hp_ratio` below the threshold shows the damaged slice | 3 |
| `client/tests/sync_steady_state_tests.rs` | unchanged and green: a steady damaged battle prepares no material and allocates nothing | 3 |

No GPU test is added: the damaged slice is an ordinary slice of the same texture, and `flipbook_clock_gpu_tests`
already proves CPU and GPU pick the same layer for any lanes. The C15 subjects of `docs/guides/test-gates.md` are
unchanged (the new tests sit in files already named there).

## 7. Determinism, goldens and replays

No file of `sim_types`, `sim_map` or `sim_core` changes; no `PlayerCommand`, snapshot field or checksum changes;
goldens and recorded replays are unaffected and are **not** re-recorded. The latch is presentation state derived from
the presented records only, so a capture that steps one tick per frame (`client_diagnostics`) is reproducible.
Captures and showcase takes will look different once the owner ships damaged atlases (§12, R-3).

## 8. Work packages

Order: WP1 → WP2 and WP3 (independent of each other, both on WP1) → WP-O (the owner's) → WP4. Each is one builder.

### WP1: the format (M; `asset_baker`)

- `SliceKey::Damaged(AnimState)` with stems, parse, `Display`, order (D-1, §5.4); `UnknownSlice` message lists the
  new words.
- `FlipbookAtlasMeta::damaged` and its validation; `MediaProvenance::damaged`; every `SliceKey` match; the seam and
  loop lookups use the base state; `rebake::slices` lists damaged slots; `verify-media` and `audit-media` iterate
  them.
- Tests of §6 marked 1. Module docs (`manifest.rs`, `provenance.rs`) explain the variant.
- Done when: `cargo gate quick` and the named tests pass; every committed manifest and provenance record is byte-
  identical (the existing round-trip tests over shipped files stay green).

### WP2: the bake and the hand-in (M; `asset_baker`, `docs/media/README.md`)

- `bake-unit-videos --damaged <clip>` (and the generic `damaged_<state>` keys in `--plates`, `--external-origin`);
  a mode bake refuses damaged slots; `frames_per_state` counts every slice.
- `import-handin` accepts damaged stems (§5.4); the module docs of `handin_media.rs` and its `damaged` test change.
- `placeholders install | check` carry a donor's damaged slice.
- `docs/media/README.md` gains a "Damaged clips" section: the commands of §9, in order.
- Tests of §6 marked 2.

### WP3: the client switch (M; `client`, `assets/catalog/damaged_look.ron`, `DESIGN.md`)

- `assets/catalog/damaged_look.ron` (§D-5) and its strict loader resource.
- `damaged_look` latch, `FlipbookPhase::{damaged, shows_damaged}`, `battle_lanes` slice choice, `LiveBubbleFrame`
  and the Lab preview (D-4); admission refuses a damaged slice in a mode atlas.
- `DESIGN.md` §4: B-391, the recorded minor deviations of D-6 (status "Deviation, recorded"); §3's presentation row
  mentions the damaged clip.
- Tests of §6 marked 3. Works with today's shipped atlases (none has a damaged slice: no visible change until WP-O).

### WP-O: the owner's media (owner, another machine)

See §9. Agents do not do this step.

### WP4: acceptance after the owner's delivery (S; verifier, Sonnet)

- After the owner's commit lands: `asset_baker audit-media --strict`, `tools/media_verify/run`, `cargo gate package`;
  one capture of a damaged structure and unit (`with-gpu-lock`, physical GPU) for the owner, in `~/scratch/`.
- Update this plan's `As built` and the README row to Done.

## 9. Hand-off: what the owner delivers

For each identity that should show its damaged clip (all 150 have a clip), on the owner's machine, with the baker
built from a `main` that contains WP1 and WP2:

1. **Matting:** a plate set for `<slug>_damaged` in `plates/g3/<slug>_damaged/<id>/` of the media repository. 135
   exist; the 15 of §2 need one (`tools/matting/run matte`, as for every g3 clip). Commit and push the media
   repository; note the commit.
2. **Hand-in:** `asset_baker import-handin --media <checkout> --clip <slug>_damaged --agent <who>`: one
   `external_downloaded` line with slot `damaged` in `docs/evidence/veo/ledger.jsonl`.
3. **Bake:** re-bake the identity's whole atlas with every state it has today plus the damaged clip, from plates:
   `asset_baker bake-unit-videos --unit <slug> --idle … [--walk …] [--attack …] [--constructing …] --damaged
   <checkout>/raw/videos_g3/<slug>_damaged.mp4 --plates idle=… … --plates damaged=<checkout>/plates/g3/<slug>_damaged/<id>
   --videos-dir <checkout>/raw/videos_g3 --ledger docs/evidence/veo/ledger.jsonl --media-source <checkout>=<commit>`.
   Output: `assets/textures/<slug>.png`, `<slug>.flipbook.ron` (with `damaged: { Idle: … }`) and
   `<slug>.provenance.ron` (with `damaged: { Idle: … }`). Every other state is re-baked too, with fewer frames
   (D-2 table); their sheets need a look (`matte-sheet`).
4. **Placeholders:** for an interim placeholder whose donor was re-baked, `asset_baker placeholders install`
   again, so the copy carries the donor's damaged slice; or bake the identity's own media and retire its line.
5. **Check:** `asset_baker audit-media --strict` and `tools/media_verify/run` pass; commit to `main` (or hand the
   branch to the orchestrator).

File names, state names and places are fixed by §5; nothing else is needed (no code, no catalog edit). The threshold
is `assets/catalog/damaged_look.ron`, editable without a rebuild.

## 10. Decisions for the owner

[Q0236](../questions/open/0236-damaged-media-threshold-and-layout.md), defaults in bold:

- (a) Threshold: **life below 1/3 (5.0.14's fire stage), back at 0.40** / below 1/2 (heavy smoke) / below 2/3.
- (b) Scope of the rule: **one rule for every faction and for units and structures** / the Protoss analogue follows
  5.0.14's shields-and-life rule.
- (c) Layout: **the damaged clip in the identity's own atlas (no extra memory; other states lose frames, 16 → 10 for
  most buildings, 10 → 8 for most units)** / a second atlas per identity (states keep their frames; ≈ 2.3 GiB more
  texture memory).

## 11. Out of scope and recorded decisions

- **O-1. Creating, matting or baking damaged media.** The owner's (owner update 2026-12-16).
- **O-2. Damaged mode atlases** (a sieged tank, a burrowed scorpion). No clips exist; a mode atlas with a damaged
  slice is refused. A later plan can lift it with the same `damaged` map.
- **O-3. Inspector portrait and swarm scene** show the undamaged clip; only the battle and the Lab preview switch.
- **O-4. Per-identity or per-faction thresholds.** One rule (Q0236 (b) may change that; the file has a version).
- **O-5. Terran burn-down damage** (`TerranBuildingBurnDown`) is a simulation mechanic, not media; not part of
  this plan.
- **O-6. Several damage stages** (light smoke, heavy smoke, fire). One clip exists; the `damaged` map could grow a
  stage key in a later format.
- **O-7. A blend or cross-fade between undamaged and damaged clips.** Hard cut, as between states.
- **O-8. WP1 builder (2026-12-17): the ledger still names states.** The `external_downloaded`, `downloaded` and
  review lines keep their `state` field in WP1. The audit checks a damaged slice exactly as a state, so a damaged
  slice whose origin cites a ledger line is reported `LedgerLineMismatch` ("it recorded another clip") until WP2's
  hand-in writes the slot `damaged` there (§5.3). Until then a rejection of a damaged clip cannot be recorded, and
  none is looked up. WP2 moves these lines to a `SliceKey` slot. Existing lines keep their bytes because a state's
  stem is its slot's stem.
- **O-9. WP1 builder (2026-12-17): audit reasons name a slice.** The per-slice `UnverifiedReason` variants carry
  `slot: SliceKey` instead of `state: AnimState`. They print and serialise a state exactly as before (`Idle`) and a
  damaged variant as `Damaged Idle` (`SliceKey::label`). `PublishedActionMissing` keeps its state.
- **O-10. WP1 builder (2026-12-17): the companion's file handling is WP2's.** WP1 defines the companion's name
  (`damaged_companion_name`, `<slug>.damaged`) and its validation (`FlipbookAtlasMeta::validate_companion`). Baking,
  auditing and verifying a companion's files (paths with a dot) are WP2's, as are the memory plan's WP3
  composition and its call to `validate_companion`.

## 12. Risks and stop rules

- **R-1. Frame loss in re-baked atlases** (D-2): reviewed atlases get fewer frames. Mitigation: Q0236 (c); the owner
  reviews the sheets before committing.
- **R-2. Ambiguous stems** in the hand-in (a slug ending in `_damaged`): the rule of §5.4 prefers a catalog slug, and a
  test covers it. Stop rule S-1: if a catalog slug ending in `_damaged` ever exists, the hand-in refuses rather than
  guesses.
- **R-3. Captures change** once damaged atlases ship: showcase and capture tests that compare pictures of a damaged
  identity are re-recorded by WP4 on the owner's tree only.
- **S-2.** If WP1 finds that keeping existing manifests and provenance byte-identical is impossible, it stops and
  reports (that would invalidate every pinned reference).

## Amendment 1 (orchestrator, 2026-12-16): the damaged clip is a companion atlas, composed in when the budget allows

**Why.** The owner asked (2026-12-16) whether damaged clips could be loaded only when there is enough GPU memory,
how other games handle this, and found 10 frames per clip very low. Plan
[`2026-12-16-flipbook-media-memory`](2026-12-16-flipbook-media-memory.md) (branch `plan-media-memory`) answers: GPU
block compression (BC7, a quarter of today's bytes), uploading only the match's working set (the playing factions,
at most 57 % of the identities), trimming each identity's transparent border (≈ half) and a budget with tiers from data.
With those, 24 frames per state plus a separate damaged clip need 1.13 GiB for the largest match (its §3.3), against
4.01 GiB uploaded on `main` today. D-2's reason for (a), memory, then no longer holds, and (a)'s cost, every
approved atlas re-baked with fewer frames, is avoidable.

**A1.1 D-2's default becomes (b′): a companion atlas.** The damaged clip of an identity is baked into its own atlas
`<slug>.damaged` (`<slug>.damaged.png`, `.flipbook.ron`, `.provenance.ron`, and the memory plan's `.ktx2`). The
identity's own atlas is **not** re-baked and keeps its frames and bytes. At session start the client composes one
texture array per identity from the identity's atlas and, when the memory plan's budget tier includes damaged clips,
its companion (layers of the companion follow the identity's; its slices are shifted into the composed manifest's
`damaged` map; memory plan D-4). The switch therefore stays a lanes change within one texture and material, as (a)
promised (R9). When the tier excludes damaged clips, the composed manifest has no `damaged` map and D-3's fallback
(show the undamaged clip) applies; no new rule. D-2's table row "(b) a second atlas … ≈ 2.3 GiB" is superseded by the
memory plan's §3.3.

**A1.2 D-1 is unchanged** (`SliceKey::Damaged`, the `damaged` maps in manifest and provenance). A companion manifest
has an empty `actions` map and only `damaged` slices; its validation: frame size equal to its identity's, each
damaged slice's base state present in the identity's manifest (checked at the companion's bake and at client
composition). A default manifest with a `damaged` map (layout (a)) stays valid, so an owner who prefers (a) for an
identity loses nothing.

**A1.3 Work packages.** WP1 unchanged. WP2: `bake-unit-videos --companion damaged --unit <slug> --damaged <clip>
--plates damaged=<set> …` writes the companion (a damaged slice only, frames from the memory plan's `frame_budget`,
24 by default); the packed form stays available. WP3: `damaged` is read from the composed manifest (the memory plan's
WP3 builds the composition); the Lab preview composes its identity's companion when the tier allows. Order: this
plan's WP1 → the memory plan's WP1–WP3 → this plan's WP2, WP3 → WP-O → WP4.

**A1.4 §9 step 3** bakes the companion only; the identity's atlas, its sheets and the owner's earlier approval are
untouched. Step 4: `placeholders install` copies the donor's companion too.

**A1.5 R-1 is retired** (no frame loss). Q0236 (c)'s default text is updated to (b′).

## Amendment 2 (orchestrator, 2026-12-17): 48 frames, the 4096/2048 MiB budget, masters in the media repository

**Why.** The owner answered Q0236 (all defaults) and Q0237 (2026-12-17). Plan
[`2026-12-16-flipbook-media-memory`](2026-12-16-flipbook-media-memory.md) Amendment 2 carries Q0237's answers.

**A2.1 Frames.**

- A companion `<slug>.damaged` is baked with the memory plan's `frame_budget`, now 48 per slice. That plan's §A2.1
  caps the composed array: `floor(256 / (slices + companion slices))` per slice.
  - Every identity today has at most 4 slices, so with its companion it is at most 5 × 48 = 240 layers.
  - A bake that would compose more than 256 is refused with a typed error.
- A1.3's "24 by default" reads "48 by default".
- The packed form (D-2 (a), still accepted) follows the same cap.

**A2.2 Memory.** All 150 companions at 48 frames take 2.34 GiB of BC7 + mips untrimmed, and about 1.15 GiB trimmed. In
the largest match they add 0.66 GiB to the trimmed working set (2.26 against 1.60 GiB; memory plan §A2.2).

| Budget | Largest match, after the memory plan's WP5 (trim) | Before WP5 |
|---|---|---|
| default 4096 MiB | damaged clips at full resolution | damaged clips left out |
| 2048 MiB (`2gib`) | damaged clips left out; D-3's fallback shows the undamaged clip | everything at half resolution, damaged clips included (`half`) |

Smaller matches may keep them under both budgets. WP4 here reports the tier per preset for the largest match.

**A2.3 Masters.**

- The companion's PNG master goes to the media repository's `masters/textures/<slug>.damaged.png` and is cited by the
  provenance's `master` field (memory plan §A2.6).
- §9 step 3 bakes with `--media-checkout`, then pins with `masters pin` before the game repository's commit (memory
  plan §A2.10).
- A1.4's `placeholders install` copies the donor companion's KTX2 and records, not a PNG.

**A2.4 Order.** This plan's WP1 → the memory plan's WP1, WP-M1, WP2, WP1b, WP3 → this plan's WP2, WP3 → the memory
plan's WP5 and WP-M3 → WP-O → WP4. The memory plan's §A2.8 has the full table.

## As built: WP2 (branch `damaged-media-wp2`, 2026-12-17)

Built on `damaged-media-wp1` (`7f71beaf`) with `media-memory-wp5` (`ac25a99b`; memory WP1, WP-M1, WP2, WP3, WP5)
merged; the merge was a fast-forward (memory WP5 already held this plan's WP1). No sim file, catalog or shipped media
changes; no paid call.

- **Ledger (§5.3).** `LedgerEvent::ExternalDownloaded` carries `slot: SliceKey`, written under the key `state` as its
  stem, so every existing line keeps its bytes and a damaged hand-in writes `"state":"damaged"` (`damaged_walk`, ...).
  `LedgerEvent::damaged_clip`, `LedgerHistory::slice_clip` (damaged hand-ins folded per slug and base state);
  `clip()` stays the state's clip only. `provenance::slice_origin_from_ledger` finds a slice's origin
  (`veo_origin_from_ledger` is its state form); the strict audit compares the line's slot with the slice, so O-8's
  interim `LedgerLineMismatch` for a handed-in damaged slice is gone. Review lines still name a state (O-8 stands for
  rejections of damaged clips).
- **Hand-in (§5.4).** `handin_media::clip_identity` returns `(slug, word, SliceKey)`: `<slug>_damaged` → `Damaged(Idle)`,
  `<slug>_damaged_<word>` → `Damaged(state)` when `<slug>_damaged` is no catalog slug, else the old rule; a state
  without a damaged variant, an unknown slug and an unpublished base state are refused; `damaged` is never
  shortened. The keyframe rule accepts the clip's own word (`<slug>_damaged.png`) or Idle. `HandinKind::Damaged`.
- **Bake.** `bake-unit-videos --damaged <clip>`, `--damaged-variant STATE=CLIP`, `--companion damaged`;
  `--plates` and `--external-origin` take `SLICE=` keys (`damaged`, `damaged_<state>`; a morph is refused). The
  new library module `damaged_bake` plans a bake with typed errors (`DamagedBakeError`): packed (every damaged base
  state baked in the same run; the budget is `media_style.ron`'s, so `frames_per_state` counts every slice) or
  companion (no state clips; the identity's manifest in the output directory with each base state, no packed
  damaged slices and the same frame size; `per_slice` lowered to `composed_frames_per_state(identity slices,
  companion slices)`, which the record keeps as `max_frames_per_state`, so `rebake` reproduces it). Slices are packed
  states first in the command's old order (Idle, Constructing, Walk, Attack, Cast), then damaged variants.
  `provenance::bake_slices_with_provenance` is the shared slice bake (the mode bake now calls it). `media::atlas_paths`
  resolves `<slug>.damaged` for the bake, `provenance_path` and the placeholder installer; `media_paths` (catalog
  identities, the client's loader) still refuses a dot. A slug's `per_clip` matte entry also covers its companion.
- **Mode bakes** refuse a damaged slice: `mode_media::parse_mode_slice` (`ModeSliceError::Damaged`) parses `--slice`
  and `--plates` of every mode command.
- **Placeholders.** A packed damaged slice was already copied (manifest and record verbatim). `install` now also
  copies a donor's companion `<donor>.damaged` as `<slug>.damaged` (PNG and KTX2 byte for byte, the manifest but for
  its name, a placeholder record naming `<donor>.damaged`), checked with `validate_companion` against the donor's
  manifest, never over a real companion, and removes a placeholder companion whose donor has none.
  `placeholders::companion_problems` (run by `placeholders check`) reports a companion that is not such a copy.
- **Re-bake** prints every slice (`MediaProvenance::slices`); WP1 had made its seams and frames companion-aware.
- **Docs.** `docs/media/README.md` §7 "Damaged clips": names, the six steps of §9 as amended (companion bake), the
  packed form, and what is not yet checked.
- **Tests.** Unit: `damaged_bake` (packed budget, base and state rules, morph and Constructing/Die refused, the
  companion's composed share, every companion refusal), `mode_media` (`parse_mode_slice`), `matte::spec` (companion
  takes its identity's `per_clip`). `bake_integrity_tests`: a packed `--damaged` bake (layout, budget, provenance,
  `rebake` byte-identical), a companion bake (identity untouched, `validate_companion`, composed frames, both KTX2s
  with one content rectangle), refusals writing nothing. `handin_tests`: `<slug>_damaged` recorded with slot
  `damaged` on its own keyframe, `<slug>_damaged_walk`, refusals (`damaged_construct`, unknown slug, `damage`,
  `dam`), and the slot's own history. `placeholder_tests`: install carries a donor's companion, `check` clean, label
  unchanged, idempotent, an edited copy reported, a removed donor companion removes the copy. `plates_tests` T-D1:
  the fixture handed in as Idle and its time-reversed copy (a distinct clip with its own re-hashed plate set; the
  strict audit rightly refuses two slices from one clip) as `<slug>_damaged`, baked packed with `--plates damaged=`,
  the damaged origin citing its own line, `audit-media --strict` passing, and failing on a wrong damaged clip hash
  (§6's media-audit subject, placed beside T-V1, whose bundle and hand-in it reuses).

**Decisions (scope, recorded per charter §8):**
- **The companion is the bake's default form for the owner (Amendment 1); the packed form stays.** Both are built;
  `docs/media/README.md` §7 leads with the companion.
- **Deferred to a follow-up package (WP2b, before the owner ships a companion):** `audit-media` and `verify-media`
  do not yet read a companion's files (they audit catalog identities by `media_paths`; a companion needs its own
  audit entry, the `validate_companion` check against its identity and its media references verified). `masters pin`
  does not yet
  refresh a placeholder companion's `donor_provenance_sha256` (re-run `placeholders install` after a pin).
- **Companion composition (memory plan D-4) is not built here.** The baker side is ready: `encode-gpu`'s
  `identity_members` takes `<slug>` and `<slug>.damaged` together, refuses different frame sizes, writes one
  content rectangle for both (WP5) and enforces the composed-layer cap; `UploadFootprint::companion` and the tiers'
  `damaged` flag exist in the client. What the client still needs: admission of `<slug>.damaged.*` (its own
  manifest, provenance digest and KTX2 header, `validate_companion` against the identity), the composed array
  (levels concatenated per mip, layers `N..N+M`), the composed manifest with the companion's slices shifted by `N`
  into `damaged`, and the residency's per-tier choice of whether to read it. That is the memory plan's companion
  follow-up and this plan's WP3 reads its result.

## As built: WP2b (branch `damaged-companion`, 2026-12-17)

Built on `damaged-media-wp2` (`188b488e`) together with the memory plan's companion composition (that plan's "As
built: companion composition"). No sim file, catalog or shipped media changes; no KTX2 or companion under `assets/`
(Q0241 (a) pending); no paid call.

- **`audit-media` reads a companion's own files.** `media::read_companion_manifest` / `read_companion_media` /
  `load_companion_media` read `<slug>.damaged` (named by `atlas_paths`; the manifest must name the companion and hold
  damaged slices only, at least one); `media::has_companion` says whether any of its files exists.
  `provenance::verify_companion_verdict` checks a companion as an identity is checked (record identity and format,
  master citation, PNG and manifest hashes, slices against the manifest, no shared clips, no concept frames, and each
  damaged slice's clip or media reference, ledger line under the identity's slug, plates, route and style generation)
  plus `validate_companion` against the identity's manifest (`UnverifiedReason::CompanionInvalid`). A placeholder's
  companion is checked against its donor's companion and listed by its identity's entry (`check_placeholder` now
  resolves atlases with `atlas_paths`). The report (format 5) has `companion_entries`; `--strict` fails on a
  companion with any reason, a placeholder companion is `InterimPlaceholder` only while its donor's companion is
  `Verified`, and `placeholder_problems` (so `placeholders check`) reports a placeholder companion that is not. The
  CLI prints one line per companion.
- **`verify-media`** already selected every record in the textures directory, the companion's included, and its
  re-bake reproduces a companion from its record; T-D2 now proves it (two atlases with media, both re-baked byte for
  byte).
- **`masters pin`** already refreshed every placeholder whose donor record it rewrote, by name, and a placeholder
  companion's donor is `<donor>.damaged`: pinning the donor's companion refreshes the placeholder's companion and
  leaves the placeholder's own record as it was (unit test `pinning_a_donor_companion_refreshes_the_placeholder_companion`).
  The deferral note of WP2 was too cautious; no code change was needed.
- **Tests.** `plates_tests` **T-D2**: the hand-in of T-D1 (now the shared helper `hand_in_idle_and_damaged`) baked as
  the identity and `--companion damaged`, both with `--media-source`; the strict audit passes with the companion
  `Verified`, the report lists it; `verify-media --rebake` passes for both atlases; a wrong companion clip hash and an
  identity manifest without the base state each fail the strict audit naming the companion. `media` unit test (the
  companion manifest rules), `masters` unit test above. `placeholder_tests::install_carries_the_donors_damaged_companion`:
  its donor-companion fixture cites the Idle clip's ledger line for a damaged slice, which the audit now rightly
  reports unverified, so the test asserts that the placeholder companion is reported (and the identity's label stays).
- **Docs.** `docs/media/README.md` §7 "What checks a companion" replaces the "Not yet" paragraph.

The client switch (WP3: `damaged_look.ron`, the latch, the lanes) is not built; it reads the composed manifest's
`damaged` map that the memory plan's companion composition now binds.

## As built: WP3 (branch `damaged-media-wp3`, 2026-12-17)

Built on `damaged-companion` (`f72fa3b4`: this plan's WP1, WP2, WP2b and the memory plan's WP1–WP5 with companion
composition). Presentation only: no sim crate, snapshot, checksum or golden changes; no media, KTX2 or companion
under `assets/` (no shipped identity has a damaged clip yet, so the shipped game looks unchanged until WP-O).

- **Data (D-5).** `assets/catalog/damaged_look.ron` as §D-5 (`enter_below: 0.333`, `leave_at: 0.40`, format 1).
  `client::damaged_look` holds `DamagedLook` (a `Resource`), its typed `DamagedLookError` (read, parse, version,
  non-finite, order) and `DamagedLookPlugin`, a startup loader on the `bubble_optics.ron` pattern (a failure is logged
  and ends the app with an error; no default). `ClientAppPlugin` installs it.
- **Latch and shown slice (D-3, D-4).** `flipbook_clock::damaged_look(previous, ratio, rule)` is the latch
  (`None`/`false`: `ratio < enter_below`; `true`: stays until `ratio >= leave_at`; NaN never changes it);
  `shows_damaged`, `shown_slice` and `ShownDamage` (latch + shown) pick the damaged variant only when the atlas has
  it. `FlipbookPhase` gains `damaged` and `shows_damaged`; `observed_shown` keeps `since` while action, stance and
  shown slice last, so a latch change on a state without a damaged clip restarts nothing. `battle_lanes` plays
  `shown_slice` (the Attack-without-swing loop now plays the shown slice too, `attack_loop_lanes`);
  `scene_lanes_shown` is `scene_lanes` with the choice (the portrait, swarm and attack snapshots keep `scene_lanes`,
  O-3).
- **Where.** `LiveBubbleFrame::new` latches every live record from `damage_look_ratio()`, so remembered structures
  (records of the presented snapshot) follow their record's ratio; a new, reused or rebound bubble starts from no
  previous latch. The Lab preview's `PreviewPhase` gains the same two fields; `PreviewFrame::actor` latches each
  actor from its preview record (the `hp_ratio` slider acts on the selected actor). Both systems read
  `Option<Res<DamagedLook>>`: an app without the plugin (test harnesses that do not install it) has no rule and never
  latches; the client app always has it or has exited.
- **Mode atlases (O-2).** No client code was needed: every mode atlas must hold both morphs
  (`required_mode_slices`), and `FlipbookAtlasMeta::validate` (WP1) refuses a damaged slice beside morphs, so
  admission refuses such an identity with `MediaLoadError::Metadata`; a test proves it.
- **DESIGN.md.** §4 "Bubble and dome rendering" row names the damaged clip (DESIGN.md §3 has no presentation row;
  the §4 presentation row is meant); bug register row B-391, status "Deviation, recorded", lists D-6's five minor
  deviations.
- **Tests.** Unit: `flipbook_clock` (latch at, below and above both edges from new and existing phases, NaN;
  `shows_damaged` only with a damaged slice; `since` restarts on a shown-slice change only; `battle_lanes` and
  `scene_lanes_shown` play the damaged slice), `damaged_look` (shipped file from the runtime path; missing file, bad
  syntax and unknown field, version, order and range, non-finite). `runtime_media_tests`: a temp bundle with a packed
  damaged Idle is admitted with the slice registered, and no shipped manifest has one; a mode atlas with a damaged
  slice refuses its identity. `battle_flipbook_tests::a_hit_unit_shows_its_damaged_idle_and_turns_back_when_healed`
  (skirmish from a fixture root whose harvesters' manifests carry a damaged Idle copied from their Walk slice,
  `support/fixture_root.rs::root_with_damaged_idle`; life set through `world_mut`): damaged Idle below the threshold,
  kept in the band, undamaged Walk while walking damaged, undamaged at `leave_at`; a structure without a damaged
  slice latches but keeps its slice. `lab_scene_tests::the_life_slider_below_the_threshold_shows_the_damaged_slice`.
  `sync_steady_state_tests` and `sync_allocation_count_tests` are unchanged (the latch adds two `bool`s written with
  `set_if_neq`; no allocation).
