# Blueprint: New Neutral Map-Object Images with Real Alpha (Minerals, Gas, Observation Towers)

The owner (chat, 2026-12-16): "the minerals, gas and towers are drawn with shadow for the flat image. These images are
old prototypes; we might want to recreate them, as Banana 3 can now create images with alpha." And, the same day:
"you can start completely new for the minerals, gas and towers — what we have now is just a prototype."

This plan replaces the three prototype billboard sprites of the neutral map objects with new images. They are designed
from scratch in the art style of the g3 unit media, generated with real transparency by Nano Banana 3 through the
owner's media pipeline (Google Flow), recorded and baked like every other shipped image, and drawn by the client as
alpha-blended billboards that cast no square shadow.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-16 against `main` at `a86c5f97`.
It covers media, the baker and client presentation only: no simulation crate, golden, checksum or gameplay value
changes. The generation step needs the owner's signed-in Flow session and **cannot run on the development VM** (§4.5,
stop rule S-N1); everything else can.

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows each merge.
- Owner decisions are in §10 and in [Q0230](../questions/open/0230-neutral-object-look.md), each with the default
  agents follow meanwhile.
- Numbers: Q0230 and bug **B-384** are this plan's (proposed; B-378 to B-383 are taken or reserved). No schema number.

---

## Contents

1. What exists today
2. Requirements and charter mapping
3. The new design
4. Design decisions
5. Tests
6. Work packages
7. Stop rules
8. Risks
9. Cost
10. Decisions for the owner
11. Out of scope and recorded decisions

---

## 1. What exists today

### 1.1 The images

Every neutral object the game draws as a flat image is a billboard listed in `assets/catalog/map_entity_visuals.ron`,
read at run time by the battle (`crates/client/src/runtime_battle/mod.rs`, `MapVisualCatalog`) and by the map editor
(`crates/client/src/editor/markers.rs`, `MapEntityVisualCatalog`).

| Entry | File (`assets/textures/map_entities/`) | Pixels | Size (world units) | Drawn as |
|---|---|---|---|---|
| `mineral` | `mineral_cluster.png`, glowing cyan crystal shards | 1024×1024 **RGB, no alpha**, 1.0 MB | 1.4 | yaw-only billboard |
| `gas` | `plasma_vent.png`, a hexagonal machine vent with green plasma | 1024×1024 RGB, 1.0 MB | 1.6 | yaw-only billboard |
| `watchtower` | `sensor_tower.png`, a sci-fi tower with a cyan scanner dish | 1024×1024 RGB, 0.76 MB | 2.4 | yaw-only billboard, tinted by owner |
| `start_location` | `base_crest.png`, a white landing-pad emblem | 1024×1024 RGB, 1.4 MB | footprint | flat ground decal (editor only) |

- **Provenance: none.** The four files arrived in `32515fca` (2026-10-28, "assets: add authored runtime maps, terrain
  themes and source provenance") with plan `21b-plan-map-editor` §7.4. Their prompts are in the catalog's `prompt`
  fields ("… holographic sci-fi game sprite … isolated on pure black background …"). No record names the model, the
  request or a hash: they have no `.provenance.ron`, no ledger line, and are not in
  `assets/media/interim_placeholders.ron`. The generator is unknown (an image model of that time, asked for black).
- **Neither audit sees them.** `audit-media` and `verify-media` read `assets/textures/*.provenance.ron`, the atlases;
  `textures/map_entities/` is outside both. `runtime_battle/mod.rs` only checks that each file decodes and that `size`
  is finite and positive.

### 1.2 How the client draws them, and the "shadow for the flat image"

`runtime_battle/scene.rs`, `load_map_sprite`, gives each entry one shared quad (`Rectangle::new(size, size)`) and a
`StandardMaterial { base_color_texture, unlit: true, alpha_mode: AlphaMode::Add, cull_mode: None }`. `spawn_map_object`
spawns it with **no `NotShadowCaster`**. `update_map_presentation` turns it towards the camera about the vertical axis
each frame and writes its colour: white, or the owner's colour for a tower, times the fog level of its cell. The editor
(`markers.rs`, `setup_marker_assets`) uses the same additive material.

The battle's sun casts shadow-map shadows (`terrain/theme_gpu.rs`: `DirectionalLight { shadows_enabled: true, .. }`).
In Bevy 0.15.3 an `AlphaMode::Add` mesh is still queued into the shadow pass, with `MAY_DISCARD`
(`bevy_pbr-0.15.3/src/render/light.rs`, `queue_shadows`), and the prepass discards a fragment only where the texture's
alpha is below the cut-off (`pbr_prepass_functions.wgsl`, `prepass_alpha_discard`). An RGB image samples as alpha 1
everywhere, so **every pixel of the square quad casts shadow**, the black backdrop included.

Captured for this plan (`battle_capture`, stock script `captures/player_ownership.ron`, default battle, checkpoint
`01-overview`; lavapipe, after the RX 580 lost its context to another user's job during the first attempt; file
`~/scratch/plan-neutral-media/cap/01-overview.png`, sha256 `c1e00ccb14b6…`): each of the eight mineral fields and both
gas vents throws a **dark parallelogram**, the full quad's shadow, onto the ground, while the sprite itself barely shows,
because adding a cyan glow onto pale ground saturates towards white. This is the owner's "shadow for the flat image". It
is registered as **B-384** (proposed): *a neutral billboard casts the shadow of its whole square quad.*

There is no second engine shadow: map objects get no glass-shadow decal (`glass_shadow.rs` serves `BubbleInstance`s
only), and the images have no painted shadow, being glows on black. So it is not a double shadow. It is one wrong
shadow plus an additive look that fails on light terrain.

### 1.3 The owner's pipeline and the model with alpha

- **Media repository** `github.com/close2/space-scuffle-media-pipeline` (`assets/media/media_repository.ron`; a clone
  is at `~/scratch/media-pipeline`). Its README: keyframes are made **with Google Flow (Nano Banana 3)** as **2K RGBA
  PNGs**, clips with Flow (Omni 1.2 Flash), matting with MatAnyone 2. Raw media stay there; main receives baked output
  with `media` references (grey-backdrop matting plan, Amendment 7).
- **Prompts** are generated by `prompts/kf_g3.py`: an identity description, a faction look, a pose and the fixed
  `SUFFIX`. The suffix is word for word `pin_text_by_generation["g3"]` in `assets/catalog/media_style.ron`, and it ends
  in "Transparent background (PNG with alpha channel): only the subject, no backdrop, no floor, no ground, no platform,
  no base, no ground shadow, no text. 16:9 landscape."
- **The driver** `flow/kf_g3.py` (Playwright, `flow/lib.py`) attaches to a Chrome that is signed in to Flow and has
  remote debugging on port 9222 (`FLOW_PROJECT_URL`). It submits each prompt in Image mode, downloads "2K Original size",
  and appends a line to `raw/keyframes_g3/log.md`:
  `<file> | Nano Banana 3 (Flow, 2K, x1, thinking medium) | text | <seconds>s`. Its paths are those of the owner's
  notebook (`/home/cl/...`).
- **The alpha is real.** Measured on `raw/keyframes_g3/alchemical_ossuary_idle.png`: 2720×1530 RGBA, 74.5 % of the
  pixels at α = 0, 24.9 % at α = 255 and 0.65 % in between (the antialiased edge). Composited onto green, the building
  has a clean edge with no grey or black fringe.
- **The baker's own image client** (`crates/asset_baker/src/effects/image_client.rs`, Vertex AI `generateContent`,
  models `gemini-nano-banana-2.1` and `gemini-3.1-flash-image` priced in `media/veo_budget.ron`) asks for no alpha.
  Plan `2026-11-09-effect-visualization` §2 records that Gemini returned no usable transparency through the API at that
  time, which is why effects use a black/white difference matte. Whether the API now returns alpha is not known, and
  this plan does not depend on it (D-2).
- **This VM has no Flow session.** No Chrome listens on 9222, and the driver's paths do not exist here. An agent here
  can write the prompts, the baker and the client change, but **cannot generate** (S-N1).

---

## 2. Requirements and charter mapping

| Requirement | Where |
|---|---|
| R-1 New look for minerals, gas and towers, designed fresh, matching the g3 unit art | §3, D-1 |
| R-2 Real transparency from the generator, never a key or a programmatic cut-out | D-2, S-N2 |
| R-3 Generated through the owner's pipeline, recorded in its log and in main's ledger | D-3, D-4 |
| R-4 Provenance for every shipped sprite, checked in every test run and re-baked by the media job | D-5, D-6, §5 |
| R-5 The client draws the alpha and casts no square shadow (B-384) | D-7 |
| R-6 Old prototype files removed, not left as fallbacks | D-8 |
| R-7 Tests: baker, audit, runtime assets, a GPU shadow check, a capture | §5 |

- **Charter §1.2.** No procedural stand-in: if Flow does not return real alpha (S-N2), no keying of black or grey is
  added to "make" it; the plan stops and asks. The generation step is blocked on this VM, so it stops there and is
  handed to the owner (S-N1); nothing is drawn in code meanwhile, and the prototypes stay until real replacements pass
  review.
- **Charter §3.2/§3.3.** Sprite paths, sizes and prompts stay data in `map_entity_visuals.ron`; no Rust names a
  mineral, a geyser or a tower beyond the catalog's existing three fields. No per-frame allocation is added (the
  material change happens at spawn).
- **Charter §2.** Every new module starts with `//!`; the baker's resampling cites the area scaler it reuses.
- **Charter §6.** This document is the full plan (new media route and client change across packages).

---

## 3. The new design

Neutral objects belong to no faction. They should read at battle zoom (camera distance about 22, where a billboard of
size 1.4–2.4 covers about 60–120 screen pixels), be told apart from every unit and building by shape and colour, and sit
on the ground without an engine shadow. The style is the g3 style of every unit keyframe: stylized hand-painted 3D game
art, chunky proportions, clean dark outlines, isometric 3/4 view from above facing the lower right, even white light
from the front.

**Colour rule.** The four factions' glows are cyan-white (Automaton Directorate), violet (Cosmic Enclave), acid green
(Sylvan Swarm) and blood red (Nocturne Coven). The neutral objects avoid all four, so a resource is never mistaken for a
unit's effect. The defaults (Q0230 (1)) are **sapphire-to-ice blue** for minerals and **gold-amber** for gas.

**Footing without a cast shadow.** The g3 suffix forbids a floor, base or ground shadow. Each subject is grounded by
its own matter instead: the crystals rise from rock chunks that are part of the cluster, the vent's rim is the object,
and the tower's stepped plinth is part of the tower. The image's lowest opaque row is the object's contact with the
ground, and the baker anchors it there (D-6).

| Object | Silhouette and reading | Subject text (placed before the g3 suffix) |
|---|---|---|
| **Mineral field** (`mineral_field`) | Wider than tall (about 2:1, as its 2×1 footprint), one solid faceted mass; the brightest neutral blue on the map | "Neutral resource for a sci-fi strategy game, belonging to no faction: a low, wide mineral field, a dense cluster of large faceted crystal shards of deep sapphire blue fading to pale ice blue at their tips, growing at different angles out of a few chunks of dark basalt rock that are part of the cluster. A soft inner sheen in the crystals, no glow halo, no particles, no sparkles in the air. About twice as wide as it is tall, reading as one solid mass." |
| **Gas geyser** (`gas_geyser`) | A low rock ring with a thick, opaque column of vapour; wider at the bottom | "Neutral resource for a sci-fi strategy game, belonging to no faction: a natural gas geyser, a raised ring of cracked dark volcanic rock around a deep crater, with thin glowing gold-amber cracks in the rim. A thick column of dense gold-amber gas rises from the crater and curls at the top, painted as solid stylized puffs with clear outlines, not thin mist or haze. No machinery, no pipes, no building." |
| **Observation tower** (`observation_tower`) | Tall and slender, about 1:2.5, with a bright crystal at the top that carries the owner's tint | "Neutral structure for a sci-fi strategy game, belonging to no faction: an ancient observation tower, a slender tapering obelisk of pale weathered grey-white stone with dull bronze bands, standing on its own small square stepped stone plinth, crowned by a large faceted clear white crystal eye held in a bronze cradle. Mostly light grey and white materials, no coloured lights." |

- **The tower is light on purpose.** Its ownership tint multiplies the whole sprite by the player's colour
  (`update_map_presentation`), so pale stone and a white crystal take the tint, and a neutral tower (neutral colour
  `(0.8, 0.8, 0.8)`) stays a pale grey. A dark or saturated tower would turn muddy under the tint.
- **The vapour is solid on purpose.** Thin semi-transparent mist is where an image model's alpha is weakest, and it would
  vanish on light terrain. Stylized puffs with outlines survive as alpha and read at zoom.
- **Full prompt** = subject text + `" "` + `pin_text_by_generation["g3"]` verbatim, so the style sentence is the one
  every unit keyframe carries, and a test can check it (T-5).

---

## 4. Design decisions

### D-1. New identities, new file names

The three sprites get new names (`mineral_field.png`, `gas_geyser.png`, `observation_tower.png`), so no record can
confuse a prototype with its replacement. The catalog's keys `mineral`, `gas` and `watchtower` stay; only `sprite`,
`size` and `prompt` change. `start_location` (`base_crest.png`) is not part of this plan (§11).

### D-2. The alpha comes from the generator, through Flow

Nano Banana 3 in Flow returns real RGBA (§1.3). It is the owner's chosen route (README of the media repository), so this
plan uses it unchanged: no new client, model id or API key. The baker's Vertex AI image client is **not** used, because
nothing shows that its models return alpha, and testing that would spend from `veo_budget.ron` for a route the owner did
not ask for. If the owner prefers the API route, it is a separate experiment (§11).

The baker **never makes alpha**. It refuses a still without a real alpha channel (P-S1, D-5). There is no keying of
black, grey or white, and no difference matte, because those exist for generators that cannot return alpha, and this
one can.

### D-3. Generation in the media repository (WP-G)

In the media repository, following the g3 keyframe layout:

```text
prompts/neutral_g3.py        → prompts/neutral_g3.json   subject texts of §3 + the g3 SUFFIX (imported from kf_g3.py)
flow/kf_neutral.py           the kf_g3.py driver with D = raw/neutral_g3/, CANDIDATES = 4 (Q0230 (3))
raw/neutral_g3/<id>_c<k>.png the downloads, 2K RGBA, k = 1..4, never edited
raw/neutral_g3/log.md        one line per download, the kf_g3 format plus the UTC time
raw/neutral_g3/prompts.json  copy of the json the driver read
raw/neutral_g3/picks.md      the owner's pick per object (WP-R), with the reason
```

- `kf_neutral.py` differs from `kf_g3.py` only in its paths, the candidate loop (`ONLY` and skip-existing kept) and the
  log line's time stamp. It is committed with the downloads.
- Runs on the owner's notebook (or an agent there) with the signed-in Chrome. Flow cost: whatever Nano Banana 3 2K
  images cost in the owner's Flow plan. The keyframe log records no credits, unlike clips (12 credits each), so
  **verify** on the first run and write the figure in `log.md`.
- **Prepared on the VM:** WP-1 writes `prompts/neutral_g3.py`, the generated json and `flow/kf_neutral.py` as a patch at
  `~/scratch/neutral-media/media-repo.patch`, made against the media repository's `main`, for the owner to apply. Agents
  never push to the media repository; its history is append-only and owner-run.

### D-4. Recording the generation in main: hand-in v2, kind `still`

`asset_baker import-handin` (hand-in v2, `handin.rs`) records clips (`external_downloaded`) and pins
(`external_pin_downloaded`). It gains a third kind, **`still`**, for a picture that ships as a sprite:

- **Input.** `--media-source <ROOT>=<COMMIT>` (a checkout of the media repository at the commit that holds the
  downloads), `--still raw/neutral_g3/<id>_c<k>.png`, `--catalog-entry <mineral|gas|watchtower>`, `--agent <who ran
  Flow>`.
- **Checks.** The file exists under `ROOT` (`MediaPathOutside` otherwise). It is a PNG of colour type RGBA at 2K 16:9.
  **Verify** the exact size on the first download; the keyframes are 2720×1530, and the check reads the size from the
  first accepted still's line, never a constant. It has exactly one well-formed `log.md` line. Its prompt in
  `prompts.json` ends with `media_style.ron`'s `pin_text_by_generation["g3"]`. The alpha checks of D-5 pass.
- **Record.** One ledger line `external_still_downloaded` in `docs/evidence/veo/ledger.jsonl`: time, catalog entry,
  model text from the log ("Nano Banana 3 (Flow, 2K, x1, thinking medium)"), prompt and its SHA-256, file SHA-256,
  media path and commit, agent, `cost_to_this_project_usd: 0`. Free under `veo_budget.ron`, as the other external
  lines are.
- Every candidate is imported, rejected ones included, so the ledger shows what was generated. `picks.md` names the
  accepted one, and only that one is baked.

### D-5. Still checks (P-S1 to P-S5)

Typed refusals (`StillError`, a `thiserror` enum in the new module `crates/asset_baker/src/still.rs`), each with its
measured value, applied at import and again at bake:

| Check | Rule | Why |
|---|---|---|
| **P-S1 real alpha** | Colour type RGBA, and at least 30 % of pixels at α = 0 and at least 5 % at α = 255 | Refuses an RGB image or a flattened one (S-N2) |
| **P-S2 clear margin** | Every pixel within 1 % of the short side of the border has α = 0 | The prompt asks for a margin; a cut subject is refused |
| **P-S3 one subject** | The largest 8-connected component of α ≥ 128 holds ≥ 98 % of all α ≥ 128 pixels | Refuses stray debris and a second object |
| **P-S4 no backdrop residue** | Pixels with 0 < α < 255 are ≤ 4 % of the subject's bounding box | A half-transparent backdrop or haze plate would exceed it |
| **P-S5 straight alpha** | The file is not premultiplied: in the soft edge band (16 ≤ α < 240), at least 1 % of pixels have a colour channel above α | Guards the colour maths of D-6, which expects straight alpha |

The limits are data in a new `stills` block of `media_style.ron` (`min_clear_ppm`, `min_opaque_ppm`, `margin_permille`,
`min_main_component_ppm`, `max_soft_in_box_ppm`), not constants. They are set from the measured ossuary keyframe
(74.5 % clear, 24.9 % opaque, 0.65 % soft) with room for a smaller subject. The first real neutral candidates are
measured in WP-R; a limit that refuses an image the owner accepts is changed by an amendment with its evidence, never
silently.

### D-6. Baking a still into a sprite: `asset_baker bake-sprite`

Deterministic Rust, the same bytes on every host:

1. Decode the 8-bit RGBA PNG.
2. **Trim** to the bounding box of α > 0.
3. **Square and anchor.** Place the box in a square canvas of side `max(w, h) · (1 + 2·margin)`, centred horizontally,
   with its lowest opaque row at `margin` above the canvas bottom (`anchor: BottomCentre`), the rest α = 0. The client
   puts the quad's bottom edge on the ground (`ground + size/2` is its centre), so the object's foot touches the terrain.
   `margin` is data (default 2 %).
4. **Resample** to `size_px × size_px` (default 512; data) by premultiplied area averaging in linear light, then
   un-premultiply. This reuses the area scaler of the canonical decode (`canonical_decode/area_scale.rs`) and the
   premultiplied path of `loop_metrics::apply_scale_lock_premultiplied` (**verify** that both take an arbitrary ratio;
   otherwise a sibling function with the same arithmetic and its own unit tests).
5. **Edge padding.** Fill the RGB under α = 0 pixels from the nearest α > 0 pixel (`matte/refine.rs`, `pad_frame`), so
   bilinear sampling never pulls black into the edge.
6. Write `assets/textures/map_entities/<id>.png` (RGBA8, straight alpha, sRGB) and `<id>.provenance.ron`.

**Provenance** (`SpriteProvenance`, strict RON, `deny_unknown_fields`, `format_version: 1`):

```ron
(
    format_version: 1,
    sprite: "observation_tower.png",
    sprite_sha256: "...",
    catalog_entry: "watchtower",
    source: (
        media: (commit: "<40 hex>", path: "raw/neutral_g3/observation_tower_c2.png"),
        sha256: "...", width: 2720, height: 1530,
        generator: "Nano Banana 3 (Flow, 2K, x1, thinking medium)",
        prompt_sha256: "...",
        ledger_line: 1950,
    ),
    bake: (algorithm_version: 1, margin_permille: 20, size_px: 512, anchor: BottomCentre,
           resample: "area, premultiplied, linear light", trimmed_box: (x, y, w, h)),
    checks: (clear_ppm: ..., opaque_ppm: ..., main_component_ppm: ..., soft_in_box_ppm: ...),
)
```

The URL is not repeated: it is `media_repository.ron`'s, as for atlases.

### D-7. Client: alpha-blended billboards that cast no square shadow

In `runtime_battle/scene.rs` and `editor/markers.rs`, for the three billboard entries only:

- `alpha_mode: AlphaMode::Blend` instead of `Add`; `unlit: true` and `cull_mode: None` stay.
- `NotShadowCaster` on every spawned map-object billboard (`spawn_map_object`, and the editor's marker spawn).
  **Default (Q0230 (2a)):** no shadow-map shadow at all. The object is grounded by its painted footing (§3), as units
  are grounded by their glass shadow rather than a shadow-map one.
- `fogged_tint` keeps its arithmetic (linear RGB × level, alpha unchanged). Under `Blend` that darkens the colour
  instead of dimming added light, which is what fog should do. Its doc comment changes accordingly.
- Transparent ordering: billboards and bubbles are both transparent. `transparent_order.rs` (B-373) fixes ties; distance
  sorting handles the rest. WP-4's capture checks a unit in front of and behind a mineral field (**verify**).
- `base_crest` (editor decal) keeps `AlphaMode::Add` and its RGB file.

The alternatives under Q0230 (2) are a **silhouette shadow** and a **contact decal**. For the silhouette shadow, drop
`NotShadowCaster` and keep `Blend`: the prepass then discards α < 0.05, so the shadow is the object's outline, and it
turns with the camera's yaw. For the contact decal, draw a soft dark ellipse under the object's foot, as a new material
modelled on `glass_shadow.wgsl`'s darkening term, with its profile as data. Either is a contained follow-up WP; neither
is built unless chosen.

### D-8. Replacing the old files

WP-4 removes `mineral_cluster.png`, `plasma_vent.png` and `sensor_tower.png` in the same commit that adds the three new
sprites, their records and the catalog change. They stay in git history; the owner said nothing from the archive needs
reuse, so they are not copied anywhere. There is no fallback path to them and no flag: a missing or failing new sprite
fails the battle load (`BattleLoadError::Visual`), as today.

---

## 5. Tests

| ID | Where | What |
|---|---|---|
| T-1 | `asset_baker` unit tests, `still.rs` | P-S1 to P-S5: each passes on the real fixture and refuses its mutation (flattened to RGB, subject shifted into the border, a second blob added, a soft veil added, premultiplied), with the typed error and measured value |
| T-2 | `asset_baker` unit tests, `sprite_bake` | Trim box, bottom-centre anchor (the lowest opaque row lands at `margin`), square canvas, resample keeps total premultiplied energy within quantisation, edge padding leaves no RGB = 0 under α = 0 next to the subject, same bytes twice |
| T-3 | `crates/asset_baker/tests/sprite_bake_tests.rs` | CLI end to end on the fixture: `import-handin` kind `still` writes exactly one ledger line and refuses a second import of the same bytes; `bake-sprite --media-source` writes PNG + record; a record outside `ROOT` is refused |
| T-4 | `crates/asset_baker/tests/bake_integrity_tests.rs` | Every `map_entity_visuals.ron` billboard entry names a sprite with a `SpriteProvenance` record. The record's `sprite_sha256` equals the file, the file is RGBA with an all-clear border and its `catalog_entry` matches. The record's `prompt_sha256` equals the SHA-256 of the entry's `prompt`, and its `ledger_line` is an `external_still_downloaded` line with the same file hash |
| T-5 | same | Each billboard entry's `prompt` ends with `media_style.ron`'s `pin_text_by_generation["g3"]` |
| T-6 | `media-verify` CI job (`media_verify.rs`) | Clones the media repository at each record's commit, re-runs `bake-sprite` and compares bytes |
| T-7 | `crates/client/tests/runtime_assets_tests.rs` | The three sprites load from the runtime paths the binary uses, decode as RGBA, have α = 0 at their border and α = 255 somewhere |
| T-8 | `runtime_battle/scene.rs` unit tests | A spawned map object carries `NotShadowCaster` and a `Blend` material; `fogged_tint` keeps alpha |
| T-9 | new `crates/client/tests/neutral_sprite_gpu_tests.rs` (GPU harness `support/gpu_run.rs`) | One mineral billboard on flat pale ground under the battle's shadowed sun, read back. The ground in the quad's would-be shadow footprint outside the sprite's silhouette is within 1 % of the same frame without the billboard (B-384 fixed), and the sprite's centre pixel differs from the ground (it is drawn) |
| T-10 | capture, evidence | `battle_capture` with `captures/player_ownership.ron` on radv under `with-gpu-lock`, checkpoints `01-overview` and `08-neutral-watchtower`, before and after, in `docs/evidence/2026-12-16-neutral-images-with-alpha.md` with crops; the owner judges look and scale |

- **The fixture** (T-1 to T-3) is real: an area-downscaled copy (about 340×192) of a real g3 keyframe from the media
  repository, `raw/keyframes_g3/alchemical_ossuary_idle.png`, made by the same `bake-sprite` resampler and recorded
  with its source hash. It lives under `crates/asset_baker/tests/fixtures/still/`, never under `assets/`. The mutations
  of T-1 are made in the test, in memory.
- **Test gates.** T-1 to T-5 and T-7 to T-8 join the `asset_baker` and `client` subjects in
  `docs/guides/test-gates.md` and `crates/gate/suites.ron` (**verify** the catalog rule that selects
  `bake_integrity_tests` for `assets/textures/map_entities/**` and `assets/catalog/map_entity_visuals.ron`; add it if
  missing). T-9 is a GPU test and follows the harness's lock rules.

---

## 6. Work packages

| WP | Who | Needs | Delivers | Size |
|---|---|---|---|---|
| **WP-1 Prompt pack** | agent (VM) | this plan | `~/scratch/neutral-media/media-repo.patch`: `prompts/neutral_g3.py` (imports `SUFFIX` from `kf_g3.py`), `neutral_g3.json`, `flow/kf_neutral.py`; a one-page brief for the owner with the run command (`ONLY=…`, `FLOW_PROJECT_URL`) | S |
| **WP-2 Baker** | agent (VM) | — | `still.rs` (P-S1..P-S5), `bake-sprite`, hand-in kind `still`, `SpriteProvenance`, `stills` block in `media_style.ron`, real fixture, T-1 to T-3, T-6's re-bake path in `media_verify` | M, about 900 lines with tests |
| **WP-G Generation** | **owner** (Flow) | WP-1 patch | 4 candidates per object (12 images) in `raw/neutral_g3/`, `log.md`, one media-repo commit | owner time ≈ 15 min |
| **WP-R Review** | agent makes sheets, **owner picks** | WP-G commit, WP-2 | `asset_baker` contact sheet per object: each candidate baked by `bake-sprite` and shown on real ground crops from the capture of §1.2 (three terrain themes) at battle and lab scale, with P-S values. The owner writes `picks.md` (or answers in chat; the orchestrator copies it) | S |
| **WP-4 Install and client** | agent (VM) | WP-R picks, WP-2 merged | `import-handin` of all 12, `bake-sprite` of the 3 picks with `--media-source`, catalog change (sprites, prompts, sizes if WP-R changed them), D-7 client change in battle and editor, old files removed, T-4, T-5, T-7 to T-9, capture T-10, evidence file, B-384 marked fixed in `DESIGN.md` §4 | M |

Order: WP-1 and WP-2 in parallel now. WP-G when the owner can. Then WP-R, then WP-4. WP-4 lands the client change and
the new sprites together; the client change alone would draw the RGB prototypes as opaque squares.

---

## 7. Stop rules

- **S-N1 No Flow session.** WP-G cannot run without the owner's signed-in Flow. That is the state on the VM today. The
  plan stops after WP-1 and WP-2 and waits; no agent tries another generator, a browser sign-in, or a drawn stand-in.
- **S-N2 No real alpha.** If a Flow download is RGB, or fails P-S1, the run stops for that object: no keying of a
  backdrop is added. Record the evidence and ask the owner.
- **S-N3 No acceptable candidate.** If the owner rejects all four of an object twice (two rounds, 24 images at most),
  stop and ask about the design text, not the pipeline.
- **S-N4 Sorting.** If T-10 shows a bubble drawn wrongly against a blended billboard and `transparent_order.rs` cannot
  fix it without changing bubble order elsewhere, stop and amend.
- **S-N5 Limits.** A real accepted candidate that fails P-S3 or P-S4 (for example detached vapour puffs) changes the limit
  by an amendment with its measured value; it never passes by a code exception.

---

## 8. Risks

| ID | Risk | Mitigation |
|---|---|---|
| K-1 | Vapour and crystal sheen produce wide soft alpha that reads as haze | §3 asks for solid painted puffs; P-S4 measures it; WP-R judges on real ground |
| K-2 | 512 px without mipmaps aliases at battle zoom | Area-resampled source is soft; size is data; if WP-R sees shimmer, a mip-chain follow-up (KTX2) is planned separately |
| K-3 | A camera-facing sprite with no shadow looks pasted on | Painted footing (§3); Q0230 (2) offers the silhouette or contact shadow |
| K-4 | Tower tint looks muddy | Pale materials by design; WP-R shows all eight player colours |
| K-5 | Flow changes its download sizes or output | D-4 reads the size from the first accepted line; P-S1 refuses RGB |
| K-6 | Media repo push rights or LFS limits | Three PNGs of about 7–10 MB each, far below the limits of Amendment 7 |

---

## 9. Cost

- **Money:** none from `veo_budget.ron`. Flow images use the owner's Flow plan: 12 images, 24 at most (S-N3).
- **Repository:** main loses 2.8 MB of prototypes and gains three 512² RGBA sprites (about 0.3–0.6 MB each) and three
  records. The media repository gains 12–24 downloads of about 7–10 MB.
- **Agent time:** WP-1 S, WP-2 M, WP-R S, WP-4 M. One package gate each for WP-2 and WP-4.

---

## 10. Decisions for the owner

All in [Q0230](../questions/open/0230-neutral-object-look.md), non-blocking:

| # | Decision | Default |
|---|---|---|
| 1 | Colours: minerals sapphire-to-ice blue, gas gold-amber, both outside the four factions' glow colours | As stated; alternatives: StarCraft-like blue minerals and green gas |
| 2 | Shadow: (a) none, footing painted; (b) silhouette shadow-map shadow; (c) soft contact decal | (a) |
| 3 | Candidates per object on Flow | 4, one re-roll round at most |
| 4 | Who runs WP-G | The owner on the notebook with the signed-in Flow |

---

## 11. Out of scope and recorded decisions

- **Start-location crest** (`base_crest.png`): an editor-only flat decal with no shadow problem; it stays as it is, and
  without provenance, as before. It can follow the same route later.
- **Animation** (a venting geyser, shimmering crystals): a Flow clip plus MatAnyone plates would fit the atlas route;
  not now.
- **Depletion states** (StarCraft II minerals shrink as they are mined): a later plan; the sprite stays one image.
- **The extractor on a geyser:** unchanged; whatever structure stands on a geyser keeps its own media.
- **The Vertex AI image route with alpha:** not tested here (D-2); a separate, budgeted experiment if the owner wants
  generation without Flow.
- **Minimap marks** use catalog colours, not the sprites; unchanged.

## Amendment 1 (orchestrator, 2026-12-16): generation through the Gemini API (owner)

The owner (2026-12-16): "you may use the API instead of Flow in the browser (unless it gives different results); the browser was
just to avoid API costs using the included credits from my Gemini plan." A Gemini key is already configured for `asset_baker`
(`veo_client::resolve_credentials_from`: `.env` / `tmp/api-key.txt`), so WP-G need not wait for the owner's Flow session.

Decision:
- **WP-G runs through the API** with the same image model the media repository uses in Flow (Nano Banana 3), requesting a
  transparent PNG output in whatever form the API documents for that model. Agents run it within the budget ledger's stated limit
  and record each call (prompt, model, parameters, cost, output SHA-256) in the ledger and the import provenance.
- **Comparison first (new step WP-G0).** Generate one candidate through the API and compare it with a Flow keyframe of the media
  repository on alpha (a real channel with a clean edge, checked by WP-2's five transparency checks), style and resolution. If the
  API output differs (no real alpha, or a different look), stop and fall back to the owner's Flow run as originally planned — never
  key a backdrop to fake transparency (the plan's stop rule stands).
- **Q0230's "who runs Flow" item** is answered by this amendment for the API route; its other items (colours, shadow, candidates)
  keep their defaults.

## As built: WP-1, WP-2, WP-G0 and WP-G (branch `neutral-build`, 2026-12-16; not yet merged)

- **WP-1** is a patch for the media repository, not committed anywhere: `~/scratch/neutral-build/media-repo.patch`
  (made against the media repository's `main` at `15159279`; `git apply --check` passes). It adds
  `prompts/neutral_g3.py` (reads `SUFFIX` from `kf_g3.py`'s source with `ast`, because importing `kf_g3.py` rewrites
  `kf_g3.json`), the generated `prompts/neutral_g3.json` (`{ "<id>": { "prompt", "catalog_entry" } }`) and
  `flow/kf_neutral.py`. Under Amendment 1 the Flow run is optional; the request list is what `generate-still` read.
- **WP-2** (crate `asset_baker`): `still.rs` (P-S1 to P-S5, `StillSpec`), `still_handin.rs` (request lists, the Flow
  import, `find_still_line`), `neutral_still.rs` (the API job), `sprite_bake.rs` (bake, `SpriteProvenance`, re-bake and
  `verify_sprite`), `still_cli.rs`; the ledger gains `external_still_downloaded`, the image-request kind `neutral_still`
  (set `neutral_still`) and an optional `generation_config` on `image_request_started`; `verify-media` re-bakes every
  `textures/map_entities/*.provenance.ron` (T-6); T-1 to T-3 are `tests/sprite_bake_tests.rs` and unit tests.
  Differences from D-4 to D-6, recorded here:
  - the Flow import is its own subcommand, `import-still --still <png> --media-source ROOT=COMMIT --agent <who>`, not a
    third shape of `import-handin`; the entry comes from the folder's `prompts.json`, so there is no `--catalog-entry`;
  - `stills.limits.clear_alpha_max` is **15**, not 0, and the bake trims by it: every g3 Flow keyframe sampled (25)
    carries alpha 1–15 traces in empty areas, up to 10 in the border (the ossuary keyframe failed P-S2 at 0 with alpha
    3), and Google's transparency guide says to treat alpha < 16 as empty. P-S5's share is data
    (`min_straight_edge_ppm`, 1 %) like the others;
  - the resample is the area scaler's exact-rational taps (`axis_taps`) in integer premultiplied linear light, a sibling
    of `AreaScaler` (which is RGB-only) and of the scale lock's bilinear premultiplied path;
  - the fixture is 640×360, not about 340×192: at 1/8.5 the antialiased edge is 4.9 % of the box and fails P-S4 (a
    measure that grows as a picture shrinks); `resample-still` made it from the ossuary keyframe;
  - `check-still` (free measures) and `preview-sprite` (the bake without a record, for review sheets) were added.
- **WP-G0** passed and **WP-G** ran through the API (evidence
  [`2026-12-16-neutral-images-with-alpha.md`](../evidence/2026-12-16-neutral-images-with-alpha.md)): model
  `gemini-nano-banana-3` on Vertex AI `global`, 2K 16:9, `imageConfig.background: TRANSPARENT`, PNG, thinking `MEDIUM`;
  priced at 11 cents in `veo_budget.ron`. 13 candidates (4 mineral, 5 gas by an operator slip, 4 tower), all passing
  P-S1 to P-S5; ledger lines 1940–1969. The downloads are on the VM at `~/scratch/neutral-build/raw/neutral_g3/` and
  must reach the media repository (owner) before WP-4's `bake-sprite --media-source`.
- **WP-R sheets** are review artefacts in `~/scratch/neutral-build/sheets/`, composited by a scratch script from
  `preview-sprite` output on ground of the §1.2 capture (the game has one terrain theme, so two of its grounds: deck
  plating and regolith), not an `asset_baker` command. The owner picks.
