# Blueprint: Real Veo Media for the Sylvan Swarm, Creep-Play Set First (Q0173 (a))

This plan carries out the owner's answer to
[Q0173](../questions/closed/0173-swarm-media-for-creep-play.md) (2026-12-03):

> (a) Generate Swarm media now — agreed for the Zerg-equivalent faction (Swarm). Generate media for the Swarm faction
> roster (starting with the creep-play set — town hall, worker, Overlord, and Creep Tumor analogues — and covering the
> Swarm faction rows) under the usual `asset_baker` review rules (~4 generations, at most $4.00 per creature/row).

Creep (plan [`2026-12-02-creep`](2026-12-02-creep.md)) is built and tested, but the client refuses to show an identity
without real media (charter §1.2), and no Swarm town hall, worker or Overlord analogue has any. So no shipped match
can field a Swarm side and no player sees creep. This plan makes the media through the paid `asset_baker` Veo
pipeline, row by row, in an order that unlocks creep play first, and stops at the project's $230 media cap.

A full plan is required (charter §6): paid media for 30 identities across several packages. It changes no simulation
code, no golden replay and no checksum (§10).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-03 against `main` at
`cbe31a6c`. It generates nothing and spends nothing.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows each merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Q0173 (a): Swarm media now, creep-play set first, ~4 generations and at most $4.00 per row | Answered 2026-12-03 | Whole plan |
| `assets/media/veo_budget.ron`: total media spend at most $230.00 (owner, 2026-11-18) | Standing rule | §8 |
| Charter §1.2: real media only; a blocked tool, key or service stops the work and is reported | Standing rule | §7, §14 |
| Q0001, Q0024, Q0043, Q0047 and the owner's chat rules: audio on; loops without jumps; no radiating stripes, sunbursts or rays in backdrops | Standing rules | §6, §7 |
| Q0020: visual questions are the agent's call | Standing rule; the Swarm look is decided here (§5.1) | §5 |
| Q0025 (a): clips and atlases are plain git files | Standing rule | §9, §13 |
| Q0026 (a): the agent accepts or rejects each clip against written criteria and commits contact sheets under `docs/evidence/veo/review/` | Standing rule | §7 |
| Q0131 (a)/(b), Q0133: at most 4 seeds, then the best seed; per-identity negative terms; minor flaws as recorded temporary exceptions for a later polish pass | Standing rules | §7.3, §9 |
| Q0144 (b): the Brood Lord analogue's escort clip, at most $4.00, not yet spent | Answered; its money is held (§8) | §8 |
| Plan [`2026-11-30-unit-matte-v2-and-glass-landing`](2026-11-30-unit-matte-v2-and-glass-landing.md): one flat `#FF00AA` backdrop, matte v2 refusals R-1 to R-5, stop rules S-2 to S-5 | Binding | §5.1, §6, §9, §14 |
| Plan [`2026-12-02-creep`](2026-12-02-creep.md) D-10, WP-T: the Creep Tumor row is added later | Pointer added there | §3, §5.5, WP-TM |
| Charter §6, Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §13 |
| New owner question | None (§15); Q0174 drafted, filed only if the key experiment fails (Amendment 1, A1.6) | §15, Amendment 1 |

---

## 1. Summary

- **Rows.** The Sylvan Swarm has 33 catalog rows: 17 structures and 16 units. Four units already have real media
  (`rhino_beetle`, `burrow_scorpion` with its burrowed mode, `spore_matriarch`, `brood_mite`). **29 rows have none: all
  17 structures and 12 units.** The Creep Tumor analogue is not yet a row; creep plan WP-T adds it, and this plan
  writes its clips now (proposed slug `moss_seedpod_dome`) so they are ready. That makes **30 rows, 70 clips**.
- **Order.** Tier A is the owner's creep-play set (town hall, worker, Overlord, Creep Tumor analogues). Tier B is what
  creep play needs next (the Lair analogue that switches on the Overlord's creep, the Queen analogue that plants
  tumors, the first structure that must stand on creep, gas). Tiers C and D follow the tech tree, so wherever the cap
  stops the work, what has media is a coherent prefix of the faction.
- **Money.** The ledger shows **$128.45 spent of $230.00, $101.55 left**. $4.00 is held for Q0144's escort clip and
  $4.00 for the tumor row, leaving **$93.55** for the 29 present rows. At $4.00 per row, the 30 rows could cost at
  most $120.00, more than is left. So a row starts only when its full $4.00 fits under the cap after the holds; at
  least 23 rows are certain, and all 29 fit if rows average $3.22 or less (past Swarm rows cost $3.20 each).
- **Look.** An original sylvan swarm: forest insects, fungi and living trees of dark green and brown chitin, bark and
  leathery hide, with opaque amber resin glows, on the house rose-magenta key backdrop `#FF00AA`.
- **Pipeline.** The existing one: `validate-prompts`, `generate-veo --dry-run`, `veo-preflight`, seed Idles, a pin
  from an accepted seed's first frame, the pinned states, `review` and `loop-check` sheets, `install-clip`,
  `bake-unit-videos` (matte v2 keys every clip), `matte-sheet`, `audit-media --strict`.
- **Wiring.** Rows gain media data only: `veo_prompts` texts in `units.ron` and `structures.ron`, per-identity entries
  in `media_style.ron`, `required_set.ron` entries; the client finds `assets/textures/<slug>.flipbook.ron` by slug.
- **A playable Swarm side** is a later package (WP-S, a short note): a `standard_swarm` start loadout and a new
  scenario file, once Tier A is on `main`.

---

## 2. What exists today

### 2.1 The media ledger and the budget

`docs/evidence/veo/ledger.jsonl` (1,599 lines at `cbe31a6c`, last line 2026-11-26) is the only spend ledger. The
budget check (`asset_baker::budget`, `veo_budget.ron`) sums its priced start lines; a start the service refused for
quota costs nothing. Recomputed for this plan:

| Event | Model | Count | Price | Cost |
|---|---|---:|---:|---:|
| `request_started` (unit clips) | `veo-3.1-fast-generate-001` | 278 | $0.40 | $111.20 |
| `mode_clip_request_started` | `veo-3.1-fast-generate-001` | 18 | $0.40 | $7.20 |
| `effect_clip_request_started` | `veo-3.1-fast-generate-001` | 10 | $0.40 | $4.00 |
| `image_request_started`, less 29 `image_quota_refused` | `gemini-nano-banana-2.1` | 55 | $0.11 | $6.05 |
| **Total** | | | | **$128.45** |

This equals the figure the carrier batch's last run printed (`docs/evidence/veo/2026-11-26-batch-carrier.md`:
"the ledger: $128.45 of $230.00"). No branch holds ledger lines that `main` lacks (checked over every local branch on
2026-12-03). No Gemini Omni line is in the ledger.

### 2.2 The pipeline

`DESIGN.md` §2 (`asset_baker`) gives the paid order. The carrier and broodlings batches
([carrier](../evidence/veo/2026-11-26-batch-carrier.md), [broodlings](../evidence/veo/2026-11-28-batch-broodlings.md))
are the method this plan follows: seeds first and few (at most four Idles per identity, text to video), the pin from
an accepted seed's frame 0, every other state pinned to it, review against written criteria, and flaws accepted only
as recorded temporary exceptions.

- A prompt is composed as the identity's `veo_prompts[State]`, then the action text for its drawing kind
  (`unit_sphere`, `building_dome`) or its per-identity override in `media_style.ron` `actions.overrides`, then the
  `style` sentence (382 characters). `max_prompt_chars` is 1200. The negative prompt is `veo_request.ron`'s global
  text, its kind's `negative_terms` and the identity's `actions.negative_overrides`.
- `publishable_actions` (`crates/sim_core/src/published_actions.rs`) decides the states: Idle always; Constructing
  for a structure some same-faction builder can raise (`nectar_worker` has `can_construct`, so every Swarm
  structure); Walk for a mobile identity; Attack for a mobile armed one; Cast for a harvester or builder.
- An atlas is `assets/textures/<slug>.png` (512 × 512 frames, a vertical strip, 15 fps, 10 frames per action), with
  `<slug>.flipbook.ron` and `<slug>.provenance.ron`; installed clips are `assets/videos/<slug>_<state>.mp4`; pins are
  `assets/ai_keyframes/<slug>_idle.png`. The client admits an identity only with an atlas holding every state it
  publishes (`crates/client/tests/runtime_media_tests.rs`).

### 2.3 The backdrop and matte v2

Since 2026-11-30 every unit clip is made on one flat rose-magenta key, `#FF00AA` (matte plan §3.3, §12). `main`'s
`media_style.ron` `style` sentence asks for it, and its `matte` section keys every clip on the measured border colour
(declared tolerance 0.08, border p99 ≤ 0.035, separation ≥ 0.09, free margin 50 ‰, coverage 0.5 % to 80 %). A clip
that breaks R-1 to R-5 is refused at bake. A `per_clip` key or `Opaque` entry needs the owner's word (S-2). No shipped
atlas is keyed yet (the 39 on `main` predate the key); the Swarm atlases of this plan are the first keyed ones.

### 2.4 Earlier Swarm prompts

Branch `veo-media-requests` (owned by the owner's outside generator, last commit 2026-11-30, not merged, no
hand-ins) holds request texts for the Enclave and the Swarm (its commit `e4643c68`). This plan writes its own texts
(§5): those requests name several shapes taken from the reference game (a toothed tunnel maw, a crowned queen, a
bouncing glaive), use see-through parts (translucent sacs and balloons, which the key would show through and R-4
refuses) and ask for rising vapour and drifting spores (which reach the frame edge and break R-2). Before each row
the generating agent checks that branch for a hand-in of the row (§9 step 1).

### 2.5 Census

From the creep plan's census ([evidence](../evidence/2026-12-02-creep.md), "WP0: census of the Swarm rows") and the
shipped catalog. "Analogue" names the 5.0.14 unit the row models; it is for this plan's readers only and appears in
no prompt.

---

## 3. The rows

**The 17 structures** (none has media; each publishes Idle and Constructing):

| # | Slug | Analogue | Footprint | Tier |
|---|---|---|---|---|
| 1 | `ancient_tree_dome` | Hatchery (town hall, creep source) | 5×5 | A |
| 2 | `canopy_grove_dome` | Lair | 5×5 | B |
| 3 | `primal_world_tree_dome` | Hive | 5×5 | D |
| 4 | `spore_vent_dome` | Extractor | 3×3 | B |
| 5 | `spawning_hollow_dome` | Spawning Pool | 3×3 | B |
| 6 | `metamorphic_chamber_dome` | Evolution Chamber | 3×3 | C |
| 7 | `thorn_lasher_dome` | Spine Crawler | 2×2 | C |
| 8 | `spore_spire_dome` | Spore Crawler | 2×2 | C |
| 9 | `carapace_mound_dome` | Roach Warren | 3×3 | C |
| 10 | `caustic_nursery_dome` | Baneling Nest | 3×3 | D |
| 11 | `spine_den_dome` | Hydralisk Den | 3×3 | D |
| 12 | `burrow_spire_dome` | Lurker Den | 3×3 | D |
| 13 | `chitin_spire_dome` | Spire | 2×2 | D |
| 14 | `apex_spire_dome` | Greater Spire | 2×2 | D |
| 15 | `infestation_nursery_dome` | Infestation Pit | 3×3 | D |
| 16 | `subterranean_network_dome` | Nydus Network | 3×3 | D |
| 17 | `behemoth_den_dome` | Ultralisk Cavern | 3×3 | D |

The two crawlers are immobile in the catalog (uprooting is not modelled, creep plan §11), so they publish no Walk or
Attack.

**The 12 units without media:**

| Slug | Analogue | Mover | Armed | States | Tier |
|---|---|---|---|---|---|
| `nectar_worker` | Drone | Ground | yes | Idle, Walk, Attack, Cast | A |
| `amber_pollen_dome` | Overlord (a unit despite its `_dome` slug) | Air | no | Idle, Walk | A |
| `hive_matron` | Queen | Ground | yes | Idle, Walk, Attack | B |
| `razor_mantis` | Zergling | Ground | yes | Idle, Walk, Attack | C |
| `volatile_tick` | Baneling | Ground | yes | Idle, Walk, Attack | D |
| `mortar_stag` | Ravager | Ground | yes | Idle, Walk, Attack | D |
| `thorn_viper` | Hydralisk | Ground | yes | Idle, Walk, Attack | D |
| `sonic_bat` | Mutalisk | Air | yes | Idle, Walk, Attack | D |
| `sky_leviathan` | Corruptor | Air | yes | Idle, Walk, Attack | D |
| `mycelium_shaman` | Infestor | Ground | no weapon (spells only) | Idle, Walk | D |
| `tongue_chameleon` | Viper | Air | no weapon (spells only) | Idle, Walk | D |
| `stag_behemoth` | Ultralisk | Ground | yes | Idle, Walk, Attack | D |

**Not in scope, with media already:** `rhino_beetle` (Roach; legacy atlas), `burrow_scorpion` and
`burrow_scorpion-burrowed` (Lurker), `spore_matriarch` (Brood Lord), `brood_mite` (Broodling). Their dark-backdrop
clips are re-created with the rest of the shipped roster by the owner's outside generator (matte plan WP-M4); this plan
does not touch them.

**The Creep Tumor analogue (row 30, not yet in the catalog).** Creep plan D-10 adds it in WP-T as a structure row with
`creep_source: "tumor"` and a burrow by `modes`. This plan proposes the slug **`moss_seedpod_dome`**, display name
"Moss Seedpod", in the faction's naming (WP-T may choose another slug; the texts of §5.5 then move with it). As a
same-faction `BuildingDome` it publishes Idle and Constructing; if WP-T models the burrow as a catalog mode, the mode
adds its enter morph and its Idle (and its leave morph only if the mode can be left, **verify** against the mode
media rules in `media_style.ron` `modes` and `runtime_media_tests.rs`
`a_mode_atlas_missing_a_morph_or_an_action_refuses_its_identity`).

**Clip count:** 17 × 2 + (4 + 2 + 8 × 3 + 2 × 2) + 2 = 34 + 34 + 2 = **70 clips** (68 for the present rows), plus
two or three mode clips for the tumor.

---

## 4. The order

Each tier is finished (or stopped by the cap) before the next starts; within a tier, rows go in the order listed.

| Tier | Rows, in order | Why | Clips | Most it can cost |
|---|---|---|---:|---:|
| **A** creep-play set | `ancient_tree_dome`, `nectar_worker`, `amber_pollen_dome`; `moss_seedpod_dome` when WP-T's row is on `main` | The owner's set: a Swarm start with its own creep, a worker to build on it, supply, and the tumor | 8 (+2 tumor) | $16.00 |
| **B** creep play | `canopy_grove_dome`, `hive_matron`, `spawning_hollow_dome`, `spore_vent_dome` | The Lair analogue switches on the Overlord's creep (creep plan WP6, `requires_any_structure`); the Queen analogue is creep's fastest unit (2.6665) and plants tumors (WP-T); the Spawning Pool analogue is the first structure that must stand on creep and decays off it; gas | 9 | $16.00 |
| **C** first army | `razor_mantis`, `carapace_mound_dome`, `metamorphic_chamber_dome`, `thorn_lasher_dome`, `spore_spire_dome` | The first fighting unit; the Roach Warren analogue unlocks `rhino_beetle`, which has media; upgrades; the two creep-bound defences | 11 | $20.00 |
| **D** the rest, in tech order | `caustic_nursery_dome`, `volatile_tick`, `mortar_stag`, `spine_den_dome`, `thorn_viper`, `burrow_spire_dome`, `chitin_spire_dome`, `sonic_bat`, `sky_leviathan`, `infestation_nursery_dome`, `mycelium_shaman`, `primal_world_tree_dome`, `apex_spire_dome`, `tongue_chameleon`, `behemoth_den_dome`, `stag_behemoth`, `subterranean_network_dome` | Lair tech before Hive tech; a den before its unit; `burrow_spire_dome` and `apex_spire_dome` unlock units that already have media | 40 | $68.00 |

If WP-T's row is not on `main` when Tier A runs, the tumor's $4.00 stays held and its clips are made inside WP-T
(package WP-TM, §13). If the cap stops Tier D, the rows left are recorded (§8.3).

---

## 5. Prompts

### 5.1 The Swarm look (decided under Q0020)

An original faction: a living forest that fights. Forest insects, serpents, fungi and trees, built of **dark green and
brown chitin, ridged bark and leathery hide**, lit by **opaque amber resin glows**; acid is **lime green**. Silhouettes
are bold and readable at 128 pixels. This continues the faction's shipped look (`burrow_scorpion`, `spore_matriarch`,
`brood_mite`). No design copies a unit or building of any existing game, and no prompt names one (`deny_list`).

### 5.2 House rules for every Swarm text (P-1 to P-10)

- **P-1** One subject, whole, centred, with empty space around it; seen from above at a three-quarter angle, its front
  toward the lower right. Structures say "one stationary building centred in frame and fully visible with empty
  space around it, no characters, no vehicles" (the batch-4 structure pattern).
- **P-2** No floor, ground, terrain, soil, sky, cloud, "high above", "floating" or lit-from-above wording (batches 2, 5,
  6 and the carrier batch drew floors and light shafts from such words). Air units are "held still in the air, seen
  from above … looking down on its top".
- **P-3** **No see-through parts:** every sac, gourd, pod and wing is "opaque". A translucent part shows the key
  colour through the unit, which matte rule R-4 refuses.
- **P-4** **No pink, rose or magenta** on the unit (matte plan §3.3 rule 4). Amber, orange, lime green, olive and
  brown are far from the key.
- **P-5** **Effects stay on the unit:** glows, not vapour, smoke, haze, spores in the air or light beams, which reach
  the frame edge and break the border's uniformity (R-2). An Attack's projectile or spray stays inside the frame.
- **P-6** No turning parts and no change of shape (the global negative prompt excludes morphing).
- **P-7** Looping states keep a still or cyclic pose that ends where it starts (Q0026, the owner's loop rule).
- **P-8** Every `veo_prompts` state of one identity carries the same look text, so pinned states agree with the pin.
- **P-9** The composed prompt stays at or below 1200 characters (§5.4 gives each length; the longest is 1160).
- **P-10** No name of a game, studio or franchise; the look names are the catalog's own display names (the Sky
  Leviathan's look says "Armoured Leviathan", to keep "sky" out of the text, P-2).

### 5.3 Action texts (per-identity overrides in `media_style.ron` `actions.overrides`)

The kind texts of `main` are written for machines ("holographic wireframe scaffolding", "welding sparks", "radar
scanning", "ground dust kick-up") and are shared with the Directorate's clips, so they are not changed. Every Swarm
row gets per-identity overrides built from these templates; `{…}` is a slot filled per row in §5.4 (the filled text,
never a brace, is what goes into the data: `placeholder_markers` refuses braces).

- **T-SI (structure Idle):** "Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A
  completely still living structure with fixed rigid shape: its bark, shell, ribs and pods keep the same shape, size
  and place throughout; nothing swells, breathes or sways. Only its amber glow pulses slowly and softly. The plain
  backdrop stays unchanged. Seamless loop: the last frame matches the first."
- **T-SC (structure Constructing):** "Constructing animation, one locked-off static shot: the camera never moves,
  zooms or drifts. The finished living structure keeps its final shape, size and place in frame while it is grown: a
  fine net of glowing amber veins and pale growth threads spreads over its surface and seals its seams, then fades
  away toward the end. The plain backdrop stays unchanged. The last frame matches the first."
- **T-GI (ground Idle):** "Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the {X}
  keeps the same size, pose and place in frame. It stands as still as a statue: its body, head, legs and claws never
  move, turn or nod; only its amber glow pulses softly. The plain backdrop stays unchanged. Seamless loop: the last
  frame matches the first."
- **T-GW (ground Walk):** "Walk animation, one static tripod shot: the camera never moves, zooms or pans. The {X}
  {GAIT} on a treadmill that holds it in place: {LIMBS} from the first frame to the last, while its body stays at
  exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera.
  The plain backdrop stays unchanged. Seamless loop: the last frame matches the first."
- **T-AI (air Idle):** "Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the {X}
  keeps the same size, pose and place in frame. It is held still in the air, {POSE}; its body never turns or nods
  and only its amber glow pulses softly. The plain backdrop stays unchanged. Seamless loop: the last frame matches the
  first."
- **T-AW (air Walk):** "Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the {X}
  glides forward in place, as if held in a wind tunnel, keeping the same size, place and three-quarter facing in
  frame: {MOTION} from the first frame to the last. The plain backdrop stays unchanged. Seamless loop: the last frame
  matches the first."
- **T-AT (Attack):** "Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the {X}
  keeps its place in frame. {STRIKE} toward the lower right, the effect staying inside the frame, then it settles
  smoothly back to its starting pose. The plain backdrop stays unchanged throughout."
- **T-CA (worker Cast):** "Cast animation, one static tripod shot: the camera never moves, zooms or pans, and the ant
  keeps the same size, pose and place in frame. Its body and legs hold still while its mandibles work steadily at a
  point just outside the frame at the lower right, small amber nectar droplets gathering between them. The plain
  backdrop stays unchanged. Seamless loop: the last frame matches the first."

**Negative terms per identity** (`actions.negative_overrides`), from the first seed:
- every Swarm structure: "scaffolding, wireframe, welding sparks, machinery, metal plating, vapour, smoke";
- every air unit (`amber_pollen_dome`, `sonic_bat`, `sky_leviathan`, `tongue_chameleon`): "light shafts, tractor beam,
  beam of light from above, volumetric light, haze, light streaks" (the carrier batch's lesson, Q0131 (a));
- ground units start with none; a unit whose seed Idles nod or flush in colour gains "head turning, nodding,
  twitching, colour change" (the broodlings lesson), recorded in the evidence.

**Framing** (`framing.overrides`): structures keep their kind's `Letterbox(feather_permille: 30)`; all 12 units are
letterboxed the same way from their first clip, as every Swarm creature before them (wide claws, horns, wings and
tails were cut by the centre crop in batches 3 to 6).

**Loops** (`loops.overrides`): every armed unit's Attack `(pin_end: true, seam: None)` (it ends on the pin); ground
Walks `(pin_end: true, seam: Some((scale_lock: false, crossfade_frames: 0)))` (stepping legs change the outline);
air Idles and Walks `(pin_end: true, seam: Some((scale_lock: false, crossfade_frames: 2)))` (the Brood Lord
analogue's pattern); Idle, Cast and Constructing keep the defaults. A change after review is allowed only with its
reason in the evidence, as earlier batches did.

### 5.4 The look and slots of every row

The texts below were checked while planning against P-2 to P-5, the deny list and the 1200-character limit (the
composed length is `format!("{prompt} {action} {style}")` of `prompts.rs`, one space on each side of the action);
WP0 confirms them with `validate-prompts`.

#### A1 `ancient_tree_dome`

- **Look** (`veo_prompts`, the same text for every state): "Ancient Tree Dome: a broad, low living hive grown from a wide hollow tree stump of dark ridged bark, its rim ringed with thick brown chitin plates and opaque glowing amber resin nodules, a dark round opening in its front, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1109, Constructing 1114.

#### A2 `nectar_worker`

- **Look** (`veo_prompts`, the same text for every state): "Forager Ant: one large worker ant of dark iridescent green chitin, a big head with broad curved mandibles, two short antennae with amber tips, an opaque amber nectar sac on its back, six legs, seen from above at a three-quarter angle, head toward the lower right, whole and centred."
- **Actions** (ground creature): T-GI, T-GW, T-AT, T-CA; slots X = "ant"; GAIT = "scuttles"; LIMBS = "its six legs clearly lift and step in quick turns at an even pace"; STRIKE = "It snaps its broad mandibles forward twice in a quick bite".
- **States and composed length** (characters, limit 1200): Idle 1010, Walk 1124, Attack 1003, Cast 1056.

#### A3 `amber_pollen_dome`

- **Look** (`veo_prompts`, the same text for every state): "Amber Spore Balloon: one huge round seed-pod creature, an opaque leathery amber-orange gas sac with dark brown ribbing, a small brown chitin head plate at its front, a fringe of short root-like tendrils below, seen from above at a three-quarter angle looking down on its top, whole and centred."
- **Actions** (creature held in the air): T-AI, T-AW; slots X = "balloon creature"; POSE = "its gas sac steady and its tendrils hanging still"; MOTION = "its short tendrils sway in slow even waves".
- **States and composed length** (characters, limit 1200): Idle 1060, Walk 1061.

#### A4 `moss_seedpod_dome` (the Creep Tumor analogue, WP-T's row)

- **Look** (`veo_prompts`, the same text for every state): "Moss Seedpod Dome: a small round living seed bulb of dark green leathery hide on a short root stem, three folded leaf flaps around it, a glowing amber seam on its top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC; the burrowed mode's texts are in §5.5.
- **States and composed length** (characters, limit 1200): Idle 1055, Constructing 1060.

#### B1 `canopy_grove_dome`

- **Look** (`veo_prompts`, the same text for every state): "Canopy Grove Dome: a tall living hive grown from a thick hollow tree trunk of dark ridged bark, a low spreading crown of dark green leathery leaf plates over its top, a band of opaque glowing amber resin nodules, a dark round opening in its front, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1135, Constructing 1140.

#### B2 `hive_matron`

- **Look** (`veo_prompts`, the same text for every state): "Hive Matron: one tall six-legged guardian creature of dark green chitin, an upright body, a fan-shaped head crest of amber-veined leaf plates, two long talon arms folded in front, a row of opaque amber resin sacs on its back, seen from above at a three-quarter angle, front toward the lower right, whole and centred."
- **Actions** (ground creature): T-GI, T-GW, T-AT; slots X = "guardian"; GAIT = "walks"; LIMBS = "its six legs clearly lift and step in quick turns at an even pace"; STRIKE = "It slashes forward with both talon arms, then spits one small glowing amber thorn".
- **States and composed length** (characters, limit 1200): Idle 1049, Walk 1160, Attack 1065.

#### B3 `spawning_hollow_dome`

- **Look** (`veo_prompts`, the same text for every state): "Spawning Hollow Dome: a low round basin of curved dark bark ribs and brown chitin holding a pool of thick opaque glowing amber resin, small closed seed pods around its rim, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1060, Constructing 1065.

#### B4 `spore_vent_dome`

- **Look** (`veo_prompts`, the same text for every state): "Spore Vent Dome: a squat living funnel of dark brown bark and chitin clamped over a gas vent, a wide ribbed mouth on top lined with olive-green flesh, rows of small glowing amber pores around its sides, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1090, Constructing 1095.

#### C1 `razor_mantis`

- **Look** (`veo_prompts`, the same text for every state): "Razor Mantis: one small lean predatory mantis of emerald green chitin, two serrated scythe forelegs folded in front, four thin legs, a narrow head with amber eyes, crouched low, seen from above at a three-quarter angle, head toward the lower right, whole and centred."
- **Actions** (ground creature): T-GI, T-GW, T-AT; slots X = "mantis"; GAIT = "sprints low"; LIMBS = "its four thin legs clearly lift and step in quick turns at an even pace"; STRIKE = "It slashes twice with both serrated scythe forelegs".
- **States and composed length** (characters, limit 1200): Idle 998, Walk 1121, Attack 984.

#### C2 `carapace_mound_dome`

- **Look** (`veo_prompts`, the same text for every state): "Carapace Mound Dome: a low mound of overlapping thick brown beetle-shell plates, a dark oval burrow mouth at its front glowing amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1028, Constructing 1033.

#### C3 `metamorphic_chamber_dome`

- **Look** (`veo_prompts`, the same text for every state): "Metamorphic Chamber Dome: a round swollen seed pod of dark green leathery hide held in curved brown chitin ribs, a closed seam along its top glowing amber, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1043, Constructing 1048.

#### C4 `thorn_lasher_dome`

- **Look** (`veo_prompts`, the same text for every state): "Thorn Lasher Dome: a low mound of dark root bark with one thick thorned vine coiled on top, ending in a long pale bone thorn, two small glowing amber eyes at its front, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1056, Constructing 1061.

#### C5 `spore_spire_dome`

- **Look** (`veo_prompts`, the same text for every state): "Spore Spire Dome: a short thick olive-green fibrous stalk on a low root base, topped by a closed round fungal cap dotted with glowing amber pores, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1034, Constructing 1039.

#### D1 `caustic_nursery_dome`

- **Look** (`veo_prompts`, the same text for every state): "Caustic Nursery Dome: a cluster of round opaque lime-green acid gourds nested in curved dark bark ribs, thin amber veins over the gourds, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1025, Constructing 1030.

#### D2 `volatile_tick`

- **Look** (`veo_prompts`, the same text for every state): "Acid-Burst Beetle: one small round tick-like beetle with a swollen opaque lime-green acid sac on its back, dark brown chitin plates, six short legs, crouched low, seen from above at a three-quarter angle, head toward the lower right, whole and centred."
- **Actions** (ground creature): T-GI, T-GW, T-AT; slots X = "beetle"; GAIT = "scuttles"; LIMBS = "its six short legs clearly lift and step in quick turns at an even pace"; STRIKE = "It lunges and sprays one short burst of glowing lime-green acid".
- **States and composed length** (characters, limit 1200): Idle 983, Walk 1103, Attack 981.

#### D3 `mortar_stag`

- **Look** (`veo_prompts`, the same text for every state): "Bile-Artillery Beetle: one large stag beetle of dark brown chitin on long legs, two curved horns at its front, a short thick bark-ringed tube on its back glowing orange at its mouth, seen from above at a three-quarter angle, head toward the lower right, whole and centred."
- **Actions** (ground creature): T-GI, T-GW, T-AT; slots X = "beetle"; GAIT = "strides"; LIMBS = "its long legs clearly lift and step in quick turns at an even pace"; STRIKE = "It braces and lobs one glowing orange glob of bile from the tube on its back".
- **States and composed length** (characters, limit 1200): Idle 1003, Walk 1117, Attack 1014.

#### D4 `spine_den_dome`

- **Look** (`veo_prompts`, the same text for every state): "Spine Den Dome: a hunched den of dark green scaled hide over a bark frame, a crest of long pale thorns along its back, an arched opening at its front glowing amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1059, Constructing 1064.

#### D5 `thorn_viper`

- **Look** (`veo_prompts`, the same text for every state): "Spine-Spitter Cobra: one serpent creature rearing upright, a coiled body of dark green scales and brown chitin plates, a wide hood ringed with pale thorns, two small clawed arms, amber eyes, seen from above at a three-quarter angle, head toward the lower right, whole and centred."
- **Actions** (ground creature): T-GI, T-GW, T-AT; slots X = "serpent"; GAIT = "slithers"; LIMBS = "its coiled body ripples in even S-shaped waves at a steady pace"; STRIKE = "It flares its hood and spits a quick volley of pale thorns".
- **States and composed length** (characters, limit 1200): Idle 1012, Walk 1124, Attack 1005.

#### D6 `burrow_spire_dome`

- **Look** (`veo_prompts`, the same text for every state): "Burrow Spire Dome: a low coiled spiral shell of brown chitin like a giant snail shell, serrated bone ridges along its whorl, a deep opening glowing amber, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1042, Constructing 1047.

#### D7 `chitin_spire_dome`

- **Look** (`veo_prompts`, the same text for every state): "Chitin Spire Dome: one short, stout spire of twisted dark bark and chitin rising to a curved horn tip, small glowing amber pores along it, on a wide root base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1047, Constructing 1052.

#### D8 `sonic_bat`

- **Look** (`veo_prompts`, the same text for every state): "Glaive Wasp: one winged predator wasp of dark green chitin, two pairs of long opaque amber-veined wings spread wide, a long segmented tail ending in a hooked stinger, amber eyes, seen from above at a three-quarter angle looking down on its top, head toward the lower right, whole and centred."
- **Actions** (creature held in the air): T-AI, T-AW, T-AT; slots X = "wasp"; POSE = "its four wings spread wide and motionless"; MOTION = "its four wings beat in quick even strokes"; STRIKE = "It flicks its tail and shoots one barbed amber dart".
- **States and composed length** (characters, limit 1200): Idle 1038, Walk 1046, Attack 1007.

#### D9 `sky_leviathan`

- **Look** (`veo_prompts`, the same text for every state): "Armoured Leviathan: one heavy armoured flying beast shaped like a squid, a bulky body of dark green and brown chitin plates, a crown of short thick tentacles trailing behind, glowing amber vents along its sides, seen from above at a three-quarter angle looking down on its top, whole and centred."
- **Actions** (creature held in the air): T-AI, T-AW, T-AT; slots X = "beast"; POSE = "its tentacles trailing still"; MOTION = "its trailing tentacles ripple in slow even waves"; STRIKE = "It spits one glob of glowing amber resin from its front".
- **States and composed length** (characters, limit 1200): Idle 1030, Walk 1058, Attack 1016.

#### D10 `infestation_nursery_dome`

- **Look** (`veo_prompts`, the same text for every state): "Infestation Nursery Dome: a wide round mound of mottled olive and brown fungal hide, ringed lips of chitin around a dark central hollow glowing green, small round puffball sacs on its sides, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1078, Constructing 1083.

#### D11 `mycelium_shaman`

- **Look** (`veo_prompts`, the same text for every state): "Mycelium Shaman: one bulbous fungal creature, a round swollen body of mottled brown and olive skin dotted with opaque amber spore caps, small dark eyes at its front, four stubby legs, crouched low, seen from above at a three-quarter angle, front toward the lower right, whole and centred."
- **Actions** (ground creature): T-GI, T-GW; slots X = "fungal creature"; GAIT = "creeps"; LIMBS = "its four stubby legs clearly lift and step in slow turns at an even pace".
- **States and composed length** (characters, limit 1200): Idle 1028, Walk 1147.

#### D12 `primal_world_tree_dome`

- **Look** (`veo_prompts`, the same text for every state): "Primal World Tree Dome: a massive gnarled living tree hive on three thick bark buttresses, a broad crown of dark green leathery leaf plates hung with large opaque glowing amber resin nodules, a dark arched opening between the buttresses, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1125, Constructing 1130.

#### D13 `apex_spire_dome`

- **Look** (`veo_prompts`, the same text for every state): "Apex Spire Dome: a stout twisted spire of dark chitin splitting into three curling horn branches at its top, large opaque glowing amber resin nodules along it, on a wide root base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1068, Constructing 1073.

#### D14 `tongue_chameleon`

- **Look** (`veo_prompts`, the same text for every state): "Tongue Chameleon: one flying serpent creature of iridescent green scales, two narrow leathery wings spread wide, a long curled tail, a chameleon-like head with bulging amber eyes and its long tongue rolled in its mouth, seen from above at a three-quarter angle looking down on its top, whole and centred."
- **Actions** (creature held in the air): T-AI, T-AW; slots X = "serpent"; POSE = "its wings spread wide and motionless"; MOTION = "its narrow wings ripple in slow even waves".
- **States and composed length** (characters, limit 1200): Idle 1048, Walk 1062.

#### D15 `behemoth_den_dome`

- **Look** (`veo_prompts`, the same text for every state): "Behemoth Den Dome: a large low cavern mound of massive weathered brown chitin plates, two huge curved bone ribs arching over a dark cave mouth glowing amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1052, Constructing 1057.

#### D16 `stag_behemoth`

- **Look** (`veo_prompts`, the same text for every state): "Armored Stag Behemoth: one enormous four-legged beast of thick dark brown chitin plates with amber glow between them, a low head with two huge curved antler blades, seen from above at a three-quarter angle, head toward the lower right, whole and centred."
- **Actions** (ground creature): T-GI, T-GW, T-AT; slots X = "beast"; GAIT = "charges heavily"; LIMBS = "its four thick legs clearly lift and stamp in heavy turns at an even pace"; STRIKE = "It sweeps its two huge antler blades in one wide cleave".
- **States and composed length** (characters, limit 1200): Idle 984, Walk 1113, Attack 974.

#### D17 `subterranean_network_dome`

- **Look** (`veo_prompts`, the same text for every state): "Subterranean Network Dome: a large hunched mound of brown root bark with a wide round tunnel opening at its front framed by gnarled roots, glowing amber deep inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles."
- **Actions:** T-SI, T-SC.
- **States and composed length** (characters, limit 1200): Idle 1053, Constructing 1058.

### 5.5 The tumor's burrowed mode (if WP-T models one)

For `media_style.ron` `modes`, under WP-T's slug and mode name (the burrowed scorpion's entry is the pattern, but on
the key backdrop: no `per_clip` `Opaque` entry, S-2):

- **look:** "Moss Seedpod Dome: a small round living seed bulb of dark green leathery hide, rooted in a low flat mound of
  dark moss and tangled roots, a glowing amber seam on its top, seen from above at a three-quarter angle, centred in
  evenly lit empty space."
- **enter:** "Rooting animation, one static tripod shot: the camera never moves, zooms or pans. The seed bulb folds its three
  leaf flaps shut and sinks down on its root stem into a low flat mound of dark moss and roots that grows around it,
  until only the glowing amber seam on its top shows. It ends still."
- **texts.Idle:** "Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the mound keeps the same
  size and place in frame. A low flat mound of dark moss and roots hides the seed bulb: only its glowing amber seam
  shows, completely still, the amber glow pulsing softly. Seamless loop: the last frame matches the first."
- **leave** (only if the mode can be left): "Unrooting animation, one static tripod shot: the camera never moves, zooms or
  pans. The mound opens and the seed bulb rises on its root stem, unfolding its three leaf flaps, the moss and roots
  falling away and vanishing, until it stands alone and still in empty space."
- **loops:** Idle `(pin_end: true, seam: Some((scale_lock: false, crossfade_frames: 0)))`.

---

## 6. Clip specifications

Unchanged from `main`'s data; nothing in this plan edits `veo_request.ron` or `veo_budget.ron`.

| Property | Value | Source |
|---|---|---|
| Model | `veo-3.1-fast-generate-001`, Vertex AI Express | `asset_baker::DEFAULT_VEO_MODEL` |
| Price | $0.40 per generation (4 s × $0.10 with sound) | `veo_budget.ron` |
| Request | 16:9, 4 s, `sampleCount` 1, `generateAudio` not sent (the service adds a sound track: **audio stays on**, Q0043) | `veo_request.ron` |
| Returned clip | H.264, 1280 × 720, 24 fps, 96 frames, with an audio track | carrier and broodlings evidence |
| Negative prompt | the global text (radiating stripes, sunburst, light rays, god rays, stripes, spotlight beams, patterned or gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry), the kind's terms and §5.3's per-identity terms | `veo_request.ron`, `media_style.ron` |
| Backdrop | one flat even rose-magenta `#FF00AA`, edge to edge, no floor, shadow, gradient, vignette, reflection; neutral white light on the subject | `media_style.ron` `style`, matte plan §3.3 |
| Seeds | text to video, Idle only, `--seed 1` to `4` | Q0131, Q0133 |
| Pin | frame 0 of the accepted seed (`keyframe-from-clip --at 0`), 1280 × 720 PNG that passes `check_pin`, `assets/ai_keyframes/<slug>_idle.png` | loops plan D-3 |
| Pinned states | start on the pin; Idle, Walk, Cast, Constructing and every Attack (§5.3) also end on it | `media_style.ron` `loops` |
| Bake | 512 × 512 frames, 15 fps, 10 frames per action, vertical strip; structures and units letterboxed (feather 30 ‰); matte v2 keyed on the measured border | `bake-unit-videos` defaults, `media_style.ron` |

---

## 7. Review criteria

Every downloaded clip is judged on its `review` sheets (16:9 and framed square), its `loop-check` sheets for a looping
state, and, after the bake, its `matte-sheet`. A failed **hard** criterion rejects the clip (`review --reject <state>
--reason "…"`, which writes the reason to the ledger); a **soft** one may be accepted only under §7.3.

### 7.1 Hard criteria

- **H-1 Real.** The untouched file the service returned, with its `downloaded` ledger line (charter §1.2).
- **H-2 One subject, whole, with a margin.** The whole identity, with its legs, wings, tail and effects, inside the
  frame with at least 5 % of the frame height free on every side in every frame (matte R-3). No second creature,
  no text or watermark.
- **H-3 Backdrop.** One flat `#FF00AA` to every edge: no floor, horizon, shadow, gradient, vignette, pattern, light
  shaft, ray, stripe or sunburst (the owner's rule; matte R-1 and R-2 measure it). Unlike earlier batches on the dark
  backdrop, faint light shafts are **not** accepted: they break the key.
- **H-4 Keyable.** `bake-unit-videos` keys the clip without a refusal (R-1 to R-5): no pink, rose or magenta on the
  unit, no see-through part, coverage between 0.5 % and 80 %.
- **H-5 Static camera.** No zoom, pan, dolly or drift; `loop-check`'s growth figure within its limit.
- **H-6 Loops do not jump.** For Idle, Walk, Cast and Constructing: the end matches the start, and the repaired
  wrap passes `loop-check` (Q0026, the owner's loop rule).
- **H-7 Sound.** The clip has an audio track (`import`/`ffprobe` refuses one without).
- **H-8 Matches the text, original.** Every part the look names is there; nothing it rules out is; no likeness of an
  existing game's unit or building.

### 7.2 Soft criteria

- **S-a** The loop's worst step inside the clip passes `loop-check` (not only the wrap).
- **S-b** The Idle is still apart from the glow (no nod, sway or colour flush).
- **S-c** The Attack's strike reads toward the lower right and ends in the pin's pose.
- **S-d** The silhouette reads at 128 pixels and differs from the faction's other identities.
- **S-e** Consistent with the faction look (§5.1) and with the pin.

### 7.3 Taking the best result inside the cap

As Q0131 and Q0133 ruled and Q0144 (b) restated ("take the best result inside that cap rather than spend more"): when
a row's cap (§8.2) is used up and a state has no clip passing every criterion, the best attempt that passes **every
hard criterion** is accepted, its soft failures recorded in the evidence as temporary exceptions for the owner's
polish pass. If no attempt passes the hard criteria, the row stops: nothing of it is installed, the client keeps it
locked (`NoMedia`, truthful), and the row is listed in §8.3's record.

### 7.4 Contact sheets

`review --evidence-dir docs/evidence/veo/review` (downscaled sheets of every seed and every accepted clip,
`<slug>_<state>_<operation>…png`), `loop-check --evidence-dir docs/evidence/veo/review` for looping states, and
`matte-sheet --out docs/evidence/veo/review/matte --atlas <slug>` after the bake; full-size sheets go under
`~/scratch/swarm-media/review/`. The batch evidence file (§9 step 9) links them.

---

## 8. Budget

### 8.1 Figures

| Item | Amount |
|---|---:|
| Total cap (`veo_budget.ron`, owner 2026-11-18) | $230.00 |
| Spent at `cbe31a6c` (§2.1) | $128.45 |
| **Left** | **$101.55** |
| Held for Q0144 (b), the escort clip (plan `2026-11-27-missile-throws-and-escorts` WP4), until it is spent or dropped | $4.00 |
| Held for the tumor row (A4) until WP-TM runs | $4.00 |
| **Available for the 29 present rows** | **$93.55** |
| Per row: at most 10 generations | $4.00 |
| Most the 30 rows could cost | $120.00 |
| Most the 29 present rows could cost | $116.00 |
| Rows certain to start under the strict rule (§8.2): ⌊$93.55 / $4.00⌋ | 23 |
| Average per row at which all 29 fit | ≤ $3.22 |
| Expected (structures 3 to 4 generations, units 6 to 8, the worker 8; past Swarm rows: 16 generations for 2 rows) | about $75 for the 30 rows |

Cumulative most-cost by tier (rows without the tumor): A $12.00, B $28.00, C $48.00, D $116.00.

### 8.2 Rules

- **Per row:** at most 4 seed Idles; at most 4 attempts of any one pinned state; at most **10 generations, $4.00,
  in all** (Q0173's cap). Each run is `--max-generations` no larger than what is left of the row's cap.
- **Start rule (the stop at the cap):** a row starts only if `23000 − spent − holds ≥ 400` cents, where `spent` is the
  ledger total that `generate-veo --dry-run` prints on the WP's tree (after fetching `main`, §9 step 1) and `holds`
  is $4.00 per unspent hold of §8.1. A run is charged its full `--max-generations` before it starts, so no run can
  cross $230.00.
- **One paid run at a time, project-wide,** from one worktree. The ledger is a committed file and the budget check
  reads only its own tree's copy, so every paid WP starts from a `main` that holds every earlier ledger line, and
  before each run the agent checks that no other branch has ledger lines `main` lacks (`git for-each-ref` over
  `refs/heads` and `refs/remotes`, comparing `docs/evidence/veo/ledger.jsonl` line counts). A branch with lines `main`
  lacks stops the run until it is merged or its lines are added to the hold.
- **Holds release:** when Q0144's clip is generated, its hold becomes its real cost in the ledger; when WP-TM runs,
  the tumor hold becomes its cost. If the owner drops either, the hold is released by an amendment.

### 8.3 At the cap

When the start rule refuses the next row: stop, commit what is done, and list in the evidence and in the WP's
hand-back every row left, with its clip count. The orchestrator then files an owner question (raise the cap, or let
the outside generator make the rest for free through `import-handin`), with the default "the rows stay locked
truthfully". If the worst case held (every row at $4.00), the rows left would be `primal_world_tree_dome`,
`apex_spire_dome`, `tongue_chameleon`, `behemoth_den_dome`, `stag_behemoth` and `subterranean_network_dome`.

---

## 9. Generation, bake and matte steps (per row)

The generating agent works in its WP's worktree with `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`,
builds `asset_baker` in release, writes clips to `~/scratch/swarm-media/veo-clips`, logs to
`~/scratch/swarm-media/veo-logs/<row>-<nn>.log` and full-size sheets to `~/scratch/swarm-media/review`. The key is
read only by the baker, from `--credentials-dir /home/spacescuffle/space-scuffle` (the main checkout); no agent
opens, prints or copies `.env` or `tmp/`, and the logs and new ledger lines are checked for key-like strings before
each commit. Paid runs go in the background with a check every four minutes (token-cache rule).

1. **Before the row.** `git fetch origin`; confirm the tree holds `main`'s ledger and no other branch has newer
   ledger lines (§8.2). Check `origin/veo-media-requests` for `docs/media/veo-handin/<slug>/`: if a hand-in exists,
   do not spend; report it to the orchestrator (it may be imported free, `docs/media/README.md`).
2. **Free checks.** `asset_baker validate-prompts --unit <slug> --ledger docs/evidence/veo/ledger.jsonl` and
   `asset_baker generate-veo --unit <slug> --dry-run --ledger docs/evidence/veo/ledger.jsonl --clips-dir
   ~/scratch/swarm-media/veo-clips`: the planned states, the composed prompts, the budget line. Apply the start rule.
3. **Preflight (once per WP).** `asset_baker veo-preflight --credentials-dir /home/spacescuffle/space-scuffle`. The
   known result is HTTP 404 "Model visible: no" (Q0042: Express keys generate but cannot read the model). Any other
   failure (no key, 401/403, quota at start) stops the WP and is reported (charter §1.2).
4. **Seeds.** `generate-veo --unit <slug> --states idle --seed <n> --max-generations 1 --ledger … --clips-dir …
   --credentials-dir …` for `n = 1, 2, …` (`--allow-regeneration` after the first), at most 4. Review each seed
   against §7 (H-2, H-3, H-4 by eye on the sheet, H-8, S-d, S-e). The first acceptable seed gives the pin:
   `keyframe-from-clip --clip <seed> --at 0 --output assets/ai_keyframes/<slug>_idle.png`; `generate-veo
   --dry-run` must then show the pin as every state's start (and end where §5.3 pins it). If all four seeds fail,
   take the best seed that passes the hard criteria (Q0131 (b)); if none does, the row stops (§7.3).
5. **Pinned states.** One run per state (Idle first, then Walk, Attack, Cast, Constructing), `--max-generations`
   within the row's cap; review each, `loop-check` each looping state against the pin, reject with a reason or keep.
6. **Install.** `install-clip --unit <slug> --state <state> --clip <file> --ledger docs/evidence/veo/ledger.jsonl`
   for each accepted clip (`assets/videos/<slug>_<state>.mp4`).
7. **Bake and matte.** `bake-unit-videos --unit <slug> --idle … [--walk …] [--attack …] [--cast …]
   [--constructing …] --ledger docs/evidence/veo/ledger.jsonl` writes `assets/textures/<slug>.{png,flipbook.ron,
   provenance.ron}`; matte v2 keys each state and records `Keyed` in provenance format 3. A matte refusal (R-1 to
   R-5) is a hard failure of that clip (H-3, H-4): reject it and regenerate within the row's cap. Never tune a
   threshold, add a `per_clip` entry or edit a clip (matte plan S-2, S-3; charter §1.2). Then `matte-sheet --out
   docs/evidence/veo/review/matte --atlas <slug>`. If more than five clips of one WP are refused for the same rule,
   stop and bring the sheets and numbers to the orchestrator (matte plan S-3).
8. **Record.** Add the row to `assets/media/required_set.ron` (tier `Expansion`, a comment naming the batch evidence)
   and to `crates/client/tests/data/flipbook_coverage.ron`; run `audit-media --strict --ledger
   docs/evidence/veo/ledger.jsonl --report ~/scratch/swarm-media/audit-<wp>.txt`.
9. **Evidence.** `docs/evidence/veo/<date>-batch-swarm-<tier>.md`, in the carrier batch's form: scope, authored texts,
   preflight, the dry run's budget line before the first run and the tool's line after the last, run ids and logs,
   one table row per generation (identity, state, operation, clip SHA-256, seed, start, loop-check figures, verdict
   with reason), the sheets, accepted exceptions, installed files, the audit result and the tests run.

**Repository size.** Each new atlas is about 3 to 6 MB (2 to 4 states; keyed atlases are expected to be smaller,
matte plan §8.3) and each clip about 0.7 to 1.5 MB; the whole roster adds roughly 150 to 250 MB, committed per tier,
each PNG commit far below the matte plan's 300 MB approval line (S-5). Plain git files (Q0025).

---

## 10. Catalog wiring: rows gain media data only

- **`assets/catalog/structures.ron`, `assets/catalog/units.ron`:** each row's `veo_prompts` gains its look text (§5.4)
  for every state it publishes; the 17 structures have `veo_prompts: {}` today, the 12 units have short texts that are
  replaced. No other field of any row changes. `veo_prompts` is read only by `asset_baker` (`UnitArchetype::veo_prompts`
  is not hashed and not read by the simulation or the client, **verify** in WP0 by the golden replay and
  determinism tests staying byte-identical).
- **`assets/catalog/media_style.ron`:** `actions.overrides`, `actions.negative_overrides`, `framing.overrides` and
  `loops.overrides` gain the Swarm entries of §5.3, each with a comment citing this plan and the batch lesson behind
  it; the tumor's `modes` entry (§5.5) arrives with WP-TM.
- **`assets/media/required_set.ron`:** one `Expansion` entry per row whose media is installed.
- **Media files:** `assets/ai_keyframes/<slug>_idle.png`, `assets/videos/<slug>_<state>.mp4`,
  `assets/textures/<slug>.{png,flipbook.ron,provenance.ron}`. The client finds them by slug; no Rust file names a
  slug (charter §3.3, C5, C6).
- **Test data:** `crates/client/tests/data/flipbook_coverage.ron`; `crates/asset_baker/tests/fixtures/
  unit_prompts_golden.txt` (the golden list of unit prompt hashes changes in exactly the lines of the new identities'
  states).

---

## 11. Tests

All existing; the plan adds data they read and one data-driven test.

| Test | What it proves for this plan | Where |
|---|---|---|
| `validate-prompts`, `prompt_tests.rs` `actions_every_unit_prompt_matches_the_golden_list` | Every new text passes the deny list, placeholder markers, length; the golden list changes only in the new identities' lines | `crates/asset_baker/tests/prompt_tests.rs` |
| `runtime_media_tests.rs` | Each new identity is presentable from the real runtime paths (`presentable_accepts_a_shipped_identity`, `presentable_refuses_an_identity_missing_a_single_action`, `c4_admitted_atlases_preserve_rgba8_srgb_and_alpha_bytes`); `presentable_refuses_an_identity_without_media` still finds an identity without media (the Enclave rows) | `crates/client/tests/runtime_media_tests.rs` |
| **New:** `every_required_identity_is_presentable` | Every identity of `assets/media/required_set.ron` is admitted with every state it publishes, read from the file (no slug in Rust); **verify** that no equivalent exists, else extend it | `crates/client/tests/runtime_media_tests.rs` (WP0) |
| `bake_integrity_tests.rs` | The baker keeps whole clips, labels only supplied actions, refuses surplus clips, never writes into the runtime bundle from fixtures, and records clip lengths, for the real bake path the new atlases used | `crates/asset_baker/tests/bake_integrity_tests.rs` |
| `matte_v2_tests.rs` `t2_to_t8_hold_on_every_keyed_shipped_state_and_every_other_state_is_listed_and_opaque` | The new keyed atlases are the first real keyed states it checks: coverage, holes and alpha against the independent reference | `crates/asset_baker/tests/matte_v2_tests.rs` |
| `audit-media --strict`, `provenance_tests.rs` `the_shipped_required_set_names_catalog_identities` | Each new identity is `Verified [Expansion]` against its ledger lines and provenance | `crates/asset_baker` |
| `round2_visual_tests` `test_flipbook_textures_512_invariants` | The coverage list and `assets/textures` agree; 512-pixel frames | `crates/client/tests/` |
| `runtime_assets_tests.rs`, `battle_flipbook_tests.rs` | The atlases load and play from the runtime paths | `crates/client/tests/` |
| Golden replays and determinism | Byte-identical: no simulation change | `cargo gate package` |
| GPU capture (WP1, physical GPU under `with-gpu-lock`, `WGPU_BACKEND=vulkan` and `VK_ICD_FILENAMES`) | A keyed Swarm atlas draws correctly in today's bubble before the glass lands (no magenta fringe, no black or hollow body) | `~/scratch/swarm-media/captures/`, linked from the evidence |

No test skips work, and no procedural atlas is placed under `assets/` (charter §1.2).

---

## 12. A playable Swarm side (later package WP-S)

The town hall `ancient_tree_dome` trains `nectar_worker`, `hive_matron` and `amber_pollen_dome` directly today
(`trains_units`), so Tier A's media is enough to field a Swarm start; no shipped scenario or loadout fields one
(`start_loadouts.ron` holds four Directorate loadouts; the four scenarios use them).

**WP-S** (after Tier A is on `main`; a short note by the orchestrator, charter §6, since it is a data change that
moves no golden):
- `assets/catalog/start_loadouts.ron` gains `standard_swarm` ("Sylvan Swarm — standard start"): `town_hall:
  "ancient_tree_dome"`, `nectar_worker` × 6 and `amber_pollen_dome` × 1, `starting_resources: Some((minerals: 50,
  gas: 0))`, matching `standard_automaton`'s economy.
- A new scenario `assets/scenarios/swarm_skirmish.ron`: `showcase_canyon`, slot 0 `standard_automaton`, slot 1
  `standard_swarm`. `skirmish.ron` and the showcase scenarios are not edited, so no golden or showcase take moves.
- A data-driven test: every identity a shipped loadout fields has admitted media (`runtime_battle_tests.rs`).
- A capture of creep spreading from the Swarm town hall in that scenario (physical GPU, `with-gpu-lock`), which the
  creep plan's §9 acceptance also asks for.

If plan [`2026-12-02-morphs-larva-warpin-power`](2026-12-02-morphs-larva-warpin-power.md) moves Swarm training to
larva first, WP-S follows its rows (and larva then needs its own media, which is that plan's question).

---

## 13. Work packages

Each package runs in its own worktree (`git worktree add ~/scratch/swarm-media-<wp>-wt -b swarm-media-<wp>
origin/main`), merged by the orchestrator before the next paid package starts (§8.2). **The generating agent is an
implementation agent** (charter §6, stage 2); it hands back after `cargo gate quick` and the tests its change needs;
a verifier agent runs `cargo gate package` on the final tree (charter §4.3). At most one paid package at a time
across the project.

| WP | Content | Spend | Acceptance |
|---|---|---|---|
| **WP0** | Data only: the 29 rows' `veo_prompts` (§5.4), the `media_style.ron` entries of §5.3 with comments, the golden prompt list, the new `every_required_identity_is_presentable` test; `validate-prompts` and `generate-veo --dry-run` on all 29 rows (printed plans in `~/scratch/swarm-media/dry-run.txt`, the budget line recorded in the plan's As built) | none | `validate-prompts` clean for every row; every composed prompt ≤ 1200; goldens byte-identical; `cargo gate package` green |
| **WP1** | Tier A: `ancient_tree_dome`, `nectar_worker`, `amber_pollen_dome` (§9 per row); the GPU capture of §11 on the first keyed atlas before the other two rows are baked | ≤ $12.00 | §7 per clip; atlases installed and admitted; `audit-media --strict` green; evidence `docs/evidence/veo/<date>-batch-swarm-a.md`; `cargo gate package` green |
| **WP2** | Tier B: `canopy_grove_dome`, `hive_matron`, `spawning_hollow_dome`, `spore_vent_dome` | ≤ $16.00 | as WP1; evidence `…-batch-swarm-b.md` |
| **WP3** | Tier C: `razor_mantis`, `carapace_mound_dome`, `metamorphic_chamber_dome`, `thorn_lasher_dome`, `spore_spire_dome` | ≤ $20.00 | as WP1; evidence `…-batch-swarm-c.md` |
| **WP4** | Tier D, in §4's order, until done or the start rule refuses (§8.3) | ≤ $68.00 and the cap | as WP1; evidence `…-batch-swarm-d.md`, with the list of rows left if any |
| **WP-TM** | The tumor's media (A4, §5.4, §5.5), run inside or right after creep plan WP-T once its row is on `main`; WP-T's slug and mode decide the states | ≤ $4.00 (the hold) | as WP1; evidence `…-batch-swarm-tumor.md` |
| **WP5** | Records: `DESIGN.md` §4 "Media coverage" row (counts, the Swarm rows), B-63a's note that Swarm creep is now visible in play, the plans README row's status and evidence | none | C18 green; `cargo gate package` green |
| **WP-S** | §12, by its own short note | none | §12 |

WP0 may run while another plan builds; WP1 to WP4 and WP-TM are sequential.

---

## 14. Stop rules

1. **Blocked tool.** A missing or refused key, a service error other than Q0042's known 404, a quota refusal that
   persists after one later retry, or a release build of `asset_baker` that fails: stop, record, report (charter §1.2).
   Never a stand-in, a procedural atlas or a reused flipbook of another identity.
2. **Budget.** The start rule (§8.2) refuses: stop at the cap (§8.3).
3. **Row cap.** A row reaches 10 generations: take the best result under §7.3 or stop the row.
4. **Matte.** A clip refused by matte v2: regenerate within the cap; never tune, except or edit (matte S-2, S-3); more
   than five refusals for one rule in one WP: stop and report.
5. **Hand-in found.** A hand-in for the row exists on `veo-media-requests`: do not spend on it; report.
6. **Simulation boundary.** Any diff under `crates/sim_*` or any golden change: stop (this plan changes no simulation).
7. **Client draws a keyed atlas wrongly** in the WP1 capture: stop before baking more rows and report to the
   orchestrator; the fix belongs to the matte and glass plan, not to this one.
8. **Size.** A PNG commit above 300 MB: stop for the owner's approval (matte S-5).
9. **Key experiment.** Amendment 1, A1.6 (K-S1 to K-S4): if the g2 pin-first experiment fails its fixed bar, stop
   all Swarm spend and file Q0174. Amendment 2 (A2.1) states when that stop ends.

---

## 15. Decisions, out of scope and owner questions

- **D-1 Paid pipeline, not the outside generator.** The owner's answer names `asset_baker` and a per-row cap, so the
  rows are generated here; the outside generator's Swarm requests (`veo-media-requests`) are not merged and not
  waited for, and a hand-in that arrives first is imported free instead (§9 step 1).
- **D-2 Own texts.** The prompts are new (§2.4, §5); none copies the reference game's shapes or names.
- **D-3 The 17 and the 29.** Q0173's background counts "the 17 Swarm rows"; that is the structure count. The owner's
  answer covers "the Swarm faction rows", so the 12 units without media are in scope too.
- **D-4 Holds.** Q0144's $4.00 and the tumor's $4.00 are held before the Swarm rows, so neither the escort nor the
  creep-play set can be crowded out by Tier D.
- **D-5 Every unit letterboxed.** From the first clip, as every Swarm creature before them.
- **D-6 Structures' own action texts.** Per-identity overrides, so the Directorate's kind texts and their prompt
  hashes do not change.
- **Out of scope:** re-creating the four Swarm identities that have media (the owner's outside regeneration, matte
  plan WP-M4); larva and eggs (morphs plan); a Swarm death look; the polish pass; any Enclave row.
- **Owner questions:** none filed now. The Swarm look is the agent's call (Q0020); the cap and per-row rule are the
  owner's (Q0173). The only foreseeable question, what to do with rows left at the cap, is filed by the orchestrator
  when it happens (§8.3).

---

## 16. Risks

- **The key on organic subjects.** Bark, fungus and dark chitin may draw a soft drop shadow or a darker floor tone;
  the matte refuses them (H-3). Mitigation: P-2's wording and the structures' negative terms; the seed rule bounds
  the cost.
- **Wings and tendrils at the edge.** Air units have read wide; letterboxing and "whole and centred" keep the margin;
  R-3 measures it.
- **Light shafts on air units.** The carrier lesson's negative terms apply from the first seed; on the key backdrop
  shafts are a hard failure, so an air row may end with no accepted Idle (§7.3).
- **Mixed roster in the client.** The Swarm atlases are keyed while every other atlas is opaque until WP-M4; stop
  rule 7 covers a wrong draw.
- **Prompt length.** The longest composed prompt is 1160 of 1200 characters; a wording fix in review must stay inside.

---

## Amendment 1 (orchestrator, 2026-12-03): the key backdrop — style generations, pins first, one bounded experiment

WP1 stopped at three seed Idles ([evidence](../evidence/veo/2026-12-03-batch-swarm-a.md)): Veo drew the shared `style`
sentence's "solid flat rose-magenta chroma-key background (#FF00AA), evenly lit …" as a dim mauve product-photo
sweep (`#732b3f` to `#c48291`) with a gradient, a vignette and a floor shadow or reflection, **0.19 to 0.32 OKLab**
from the key against R-1's 0.08; the text-to-video seeds pushed in by 8.7 to 9.6 %; and the style's "glowing
cyan/amber energy cores" put cyan pods on an amber-only design. This amendment decides how the work continues. It is a
planning decision under Q0173 (a) (the row caps), Q0020 (visual calls are the agent's) and the matte plan's K-1 and
S-2/S-3 (no threshold or exception changes). Its matte-side record is the matte plan's
[Amendment 6](2026-11-30-unit-matte-v2-and-glass-landing.md#amendment-6-orchestrator-2026-12-03-k-1-happened-the-key-stays-the-prompt-and-the-method-change).

### A1.1 What the project's Veo evidence says about backdrops

| Backdrop wording | What came back | Source |
|---|---|---|
| "radial studio backdrop" | radiating stripes, which the owner refused | [pilot](../evidence/veo/2026-11-04-pilot.md), `media_style.ron` comment |
| "plain flat uniform dark slate-indigo studio backdrop (#0B101B) … no gradient" | never `#0B101B`: border medians `#1B212A` to `#3E3D59`, 44 of 612 sampled frames pure black; 7 of the 10 clips measured carry vignettes, gradients or floor glows (border p99 0.07 to 0.30); in review a grey studio with a lit floor and horizon, light shafts, spotlight beams, a sunburst, soft shadows | matte plan §1; batches [2](../evidence/veo/2026-11-05-batch-2.md), [3](../evidence/veo/2026-11-05-batch-3.md), [4](../evidence/veo/2026-11-05-batch-4.md), [5](../evidence/veo/2026-11-06-batch-5.md), [5b](../evidence/veo/2026-11-09-batch-5b.md) |
| Effect clips: "… on a pure black background (#000000). Nothing else in frame: no floor …" | black, accepted (fireball, acid crown, spine eruption); one green-tinted underwater scene | `docs/evidence/effects/review/texture_review.md` |
| Effect stills from the image model on black | accepted; the on-white *edits* redrew the element and added a soft floor shadow | same |
| g1 (this plan's WP1): "solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, …" with "crisp rim lighting" | 3 of 3: dim mauve paper sweep, gradient, vignette, floor | WP1 evidence |
| Image-to-video from a pin | keeps the pin's backdrop (matte plan §3.3 guidance 6); every pinned clip since the loops plan sends the pin as `image` and `lastFrame`; the accepted pinned clips sampled measure growth −0.96 % to +0.40 %, the rejected text-to-video seeds sampled +3.21 % to +12.66 % | batches 1 to 6, carrier, broodlings |

There is no Veo prompting guidance in the repository beyond the API notes
([2026-11-04-api-notes](../evidence/veo/2026-11-04-api-notes.md)), and no hand-in exists on `veo-media-requests`
(`fe58874c`) for any Swarm row. Its batch-2 request document (§4.2) already makes **an image model the primary source
of a pin** and a Veo seed the fallback, and sends the pin as both start and end of every clip.

Reading: a hex value is a hint; Veo matches a colour family loosely and drifts toward its learned "product shot on
seamless paper" look whenever the text describes a lit physical backdrop ("studio", "backdrop", "evenly lit", "crisp
rim lighting" — rim light implies a dark set). Black, the natural "nothing" background, is reproduced. Text-to-video
seeds push in; pinned clips do not.

### A1.2 Decisions

- **K-D1 The key colour stays `#FF00AA`.** The matte plan's search (§3.2) found only `#0000FF` and the
  rose-magenta family above 0.09 from every measured atlas, and blue sits 0.06 to 0.08 from the Enclave's portals.
  A shade within the family (`#FF0099`, `#FF00BB`) cannot repair a 0.19 to 0.32 drop in lightness and chroma. A
  Swarm-only key (blue is 0.50 to 0.68 from every Swarm colour) would be a class of `per_clip` keys, which needs the
  owner's word (matte S-2); it is option (b) of the drafted Q0174 (A1.6), asked only if the experiment fails.
- **K-D2 A new style generation, g2.** The backdrop is described as a flat colour fill of the frame, not as a lit
  surface; the studio, backdrop and rim-light words go; the colour is named in common words with the hex as a hint;
  the glow colours come from the identity's own look text, which drops "cyan" for the Swarm (§5.1 already says
  amber) without naming any faction. g2 (403 characters; the longest composed prompt becomes 1181 of 1200, to be
  confirmed by `validate-prompts`):

  ```text
  Stylized hand-painted 3D game character, painterly, bold proportions, 3/4 isometric front view, cut out on one solid bright hot-pink magenta colour (#FF00AA) filling the whole frame like a flat digital fill: no shading, no light falloff, no darker corners, no floor, no horizon, no shadow, no reflection. Even neutral white light on the subject from the front; its glows only in the colours named above.
  ```

  g2's negative terms, appended to the global negative prompt before the kind's and the identity's terms:
  `photo studio, backdrop paper sweep, floor, ground plane, horizon, cast shadow, floor reflection, dark background,
  dim muted background`. No negative term names pink, magenta or rose (it would fight the key).
- **K-D3 Pins first, from the image model.** Every row's pin is made by the project's image model
  (`gemini-nano-banana-2.1`, priced in `veo_budget.ron`; Q0078 (Option 1) approved an image model "for effect textures and Veo keyframes", image spend under $50, of which at most $9.24 is used: 84 `image_request_started` lines at $0.11) on g2, as the request
  document's primary method; a text-to-video Veo seed is the fallback. Every clip, Idle included, is then generated
  from the pin as `image` and `lastFrame` (as §9 step 5 already does for the pinned states). A seed is a picture
  source: it is judged on its frame 0 only, and its push-in is no reason to reject it (as batches 3 and 4 kept such
  frames). §7.1 H-5 applies to clips that are installed.
- **K-D4 Versioned style, per generation, not per faction.** One key means one backdrop wording for every faction,
  and g2's glow clause is faction-neutral, so a per-faction axis has no use today. It can be added later as an
  optional `current_by_faction` map without changing any record.
- **K-D5 The outside generator is untouched.** The request documents on `veo-media-requests` keep g1; `import-handin`
  accepts a hand-in that matches any registered generation (A1.3). After the experiment passes, the orchestrator
  offers the owner the g2 wording for those documents through a local branch, as WP-M0 did (`matte-wp-m0-veo-docs`).

### A1.3 Versioning: style generations recorded in provenance

Today an installed clip's audit already ignores the live `style` (WP-M0 verified it: provenance and `audit-media
--strict` read `prompt_sha256` from the clip's ledger line, which also holds the full prompt). What a style change
does break is (1) `import-handin` of the owner's hand-ins, which compares with the prompt composed from the live style,
(2) the ability to say which house text a clip was asked with, short of reading prompts, and (3) nothing guards a
used text against later edits. So:

- **Data.** `media_style.ron` `style:` becomes

  ```ron
  style: (
      current: "g2",
      versions: {
          // Plan 2026-11-30-unit-matte-v2-and-glass-landing §12 (WP-M0). The request documents use it.
          "g1": (since: "2026-11-30", text: "<today's sentence, byte for byte>", negative_terms: None),
          // Plan 2026-12-03-swarm-media Amendment 1, K-D2.
          "g2": (since: "<WP-K0 date>", text: "<A1.2's sentence>", negative_terms: Some("<A1.2's terms>")),
      },
  ),
  ```

  Version ids are opaque data keys. `MediaStyle::check` refuses an unknown `current`, an empty text and a text that
  fails the deny list or placeholder markers (every version is checked, not only `current`).
- **Composition.** `build_action_prompt`, `mode_media` and `compose_negative_prompt` take a version (default
  `current`); the global negative prompt is followed by the version's terms, then the kind's and the identity's.
- **Ledger.** `request_started`, `mode_clip_request_started` and `image_request_started` (for pins) gain
  `style_version: Option<String>` (`serde(default)`, not written when absent), always written from WP-K0 on.
  Old lines keep their bytes.
- **Provenance.** `ClipOrigin::Veo` and `ClipOrigin::ExternalVeo` gain `style_version: Option<String>`, defaulted and
  written only when present (as WP-M1 added `decode`), so every committed record keeps its bytes and
  `format_version` stays 3. Bakes copy it from the clip's ledger line.
- **Audit (`audit-media --strict`).** A record with `style_version: Some(v)`: `v` is registered; the cited ledger line
  records the same `v`; its prompt ends with `versions[v].text`; its negative prompt contains `versions[v]`'s terms.
  A record with `None` is checked exactly as today (prompt hash against its ledger line), so the 34 verified
  identities on `main` keep `34 of 34 verified`, byte-identical report.
- **Hand-ins.** `requested_texts` composes with the hand-in's `style_version` if its record names one, else tries the
  registered generations from newest to oldest and takes the first whose prompt and negative prompt match; the
  `external_downloaded` line records the match. A g1 hand-in made from today's request documents imports unchanged.
- **Immutability test** (`prompt_tests` or `ledger_tests`): over `docs/evidence/veo/ledger.jsonl`, every line with a
  `style_version` names a registered version, its prompt ends with that version's text and its negative prompt
  contains its terms; and no `request_started` line after the first versioned one lacks a version. Editing a used
  text fails CI; a change of wording is a new generation.
- **Goldens.** `unit_prompts_golden.txt` is re-taken once (every line moves to g2); the dry run of the 29 rows is
  re-printed to `~/scratch/swarm-media/dry-run-g2.txt`, every composed prompt ≤ 1200.

### A1.4 WP-K0: the code package (free)

Branch `swarm-media-k0` from `main` after `swarm-media` (WP0 and WP1's evidence) is merged. Implementation agent,
`cargo gate quick`, verifier `cargo gate package` (charter §4, §6). It spends nothing.

1. **Style generations** as A1.3, with unit tests for the checks and the composition, and integration tests for the
   audit (a synthetic record with a version, with a mismatched version, with none) and for `import-handin` (a g1 and
   a g2 hand-in both import; a hand-in matching no generation is refused with `PromptMismatch`).
2. **`asset_baker key-check --clip <mp4> | --still <png>`**, free: the matte's own measurement (D-3, `matte::measure`,
   the canonical decode) of the border band: measured key (sRGB and OKLab), R-1 distance to the declared key, border
   p99 (R-2), the largest per-frame median drift for a clip, each printed with its limit from `media_style.ron` and
   PASS/FAIL. It writes nothing and takes no threshold from the command line.
3. **`asset_baker generate-pin --unit <slug> --max-images <n> --seed <n>`**, paid: one image-model request per image,
   16:9, `1K`, text `{veo_prompts[Idle]} {pin_text} {style g2}` where `pin_text` is a new `media_style.ron` field
   (`"One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every
   side, nothing else in the picture."`, the request document's wording). It uses `ImageClient` with the aspect ratio
   as a parameter (effects keep `1:1`), the budget check before any credential (`veo_budget.ron`), the ledger lines
   `image_request_started` (new `ImageRequestKind::UnitPin`, with slug and `style_version`) and `image_downloaded`.
   `install-pin --from-ledger <request_id>` makes the pin: the untouched image if it is 1280×720, else its uniform
   scale to cover 1280×720 and centre crop, the only edit permitted (`handin_pin::matches_cover_crop`, the same
   check as a hand-in); the original is committed as `docs/evidence/veo/pins/<slug>_idle.original.png` and the
   install is recorded in the ledger (original and pin SHA-256). `check_pin` applies as to every pin.
4. **Data:** the g2 entry, `pin_text`, the goldens; `validate-prompts` clean on all 29 rows.

### A1.5 The experiment (paid, at most $1.02, charged to `nectar_worker`'s row)

Run by the WP1 continuation agent on a tree that holds WP-K0, after the §8.2 checks (ledger lines, start rule) and
`veo-preflight`. The subject is `nectar_worker`: the ant drew the worst backdrop (0.20 to 0.32, vignette and floor
shadow), and a unit with six thin legs is harder to key than a dome. Every number below is fixed now and none is
tuned afterwards.

| Step | Request | Cost | Proceeds when |
|---|---|---|---|
| E1 | `generate-pin --unit nectar_worker --max-images 1`, seeds 1 then 2 (at most 2 images) | ≤ $0.22 | an image passes bar P |
| E1′ | only if both E1 images fail P: one text-to-video Veo seed Idle on g2 (`generate-veo --states idle --max-generations 1`), its frame 0 judged by bar P | ≤ $0.40 | frame 0 passes P; it becomes the pin (`keyframe-from-clip --at 0`) |
| E2 | the Idle on the pin, `image` and `lastFrame` = pin, `--max-generations 1` | $0.40 | the clip passes bar C |

At most 2 images and 2 Veo generations: **$1.02 at most**, leaving `nectar_worker` at least $2.58 (six Veo
generations) for Walk, Attack and Cast. An E2 that passes C and every §7.1 hard criterion is the row's accepted Idle.

**Bar P (a still or a seed's frame 0), all required:**
- P-1 `key-check`: measured key within **0.08** OKLab of `#FF00AA` (R-1, `declared_tolerance`).
- P-2 `key-check`: border p99 ≤ **0.035** (R-2, `uniformity_p99`).
- P-3 on the review sheet, by eye: no floor, ground plane, horizon, cast shadow or reflection under the subject, no
  gradient or vignette anywhere (H-3).
- P-4 the whole ant inside the frame with at least 5 % of the frame height free on every side (R-3), no pink, rose or
  magenta and no cyan on it, every part its look names present (H-2, H-8).

**Bar C (the pinned Idle), all required:**
- C-1 a scratch bake (`bake-unit-videos --unit nectar_worker --idle <clip> --output-dir ~/scratch/swarm-media/k-exp
  --videos-dir <scratch copy>`) keys the clip with no refusal R-1 to R-5, over every frame.
- C-2 `key-check --clip`: measured key ≤ 0.08 from `#FF00AA`, border p99 ≤ 0.035, per-frame drift within the
  clip's noise (D-3 step 5).
- C-3 `loop-check`: |growth| ≤ **2 %** over the clip (the accepted pinned clips sampled in A1.1 measure −0.96 % to +0.40 %;
  the rejected seeds +3.21 % to +12.66 %), and the wrap passes raw or repaired (H-6).
- C-4 on the review and `matte-sheet` sheets, by eye: no floor, shadow, reflection or light shaft appears in any frame,
  and no cyan part (H-3, H-8).

C-1 to C-4 judge the method. A clip that passes them but fails a soft criterion, or a hard criterion that is about the
ant's motion rather than the backdrop or the camera, still passes the experiment; it is then judged under §7 as any
clip and may be regenerated within the row's cap.

### A1.6 Stop rules of the experiment (added to §14 as rule 9)

- **K-S1 Failure stops all Swarm spend.** If E1 and E1′ all fail bar P, or E2 fails C-1, C-2 or C-3: stop. No further
  request on any Swarm row; nothing is installed or baked into `assets/`; the evidence file
  `docs/evidence/veo/<date>-batch-swarm-a-key.md` records every request, its `key-check` and `loop-check` figures
  and sheets, and the orchestrator files **Q0174** with the text below.
- **K-S2 One try per wording.** g2 is tried once, as above. A third wording is a new generation and a new amendment;
  no agent rewords and re-runs inside this experiment.
- **K-S3 Nothing is tuned or edited** (matte S-2, S-3): no threshold, no `per_clip` key or `Opaque` entry, no edit of
  a pin beyond A1.4's cover crop, no edit of a clip.
- **K-S4 Tool failures** follow stop rule 1 (a refused 16:9 request, a model that is not served, a quota refusal
  that persists).

On a pass, WP1 continues under §9 with K-D3's pin-first method: per row at most 4 pin images (then at most 2 Veo
seeds as fallback), every clip pinned at both ends, each image charged $0.11 to the row's $4.00 (the 10-generation
limit counts Veo generations only). Matte stop rule 4 (more than five refusals for one rule in a WP) still applies.

**Draft Q0174** (filed only when K-S1 fires; `Blocking: no`):

```markdown
# Q0174: Veo does not draw the rose-magenta key backdrop: how should the Swarm media be made?

- **Asked:** <date>
- **Blocking:** no
- **Default until answered:** (a) — the Swarm rows stay locked (`NoMedia`, truthful) and no more money is spent
  on them; the remaining Swarm row caps stay reserved.

## Question

Matte v2 removes one flat backdrop colour, `#FF00AA`, from every unit clip. With our own Veo pipeline, neither the
original wording (3 clips, 2026-12-03) nor a rewritten one, nor a start picture from the image model (evidence:
`docs/evidence/veo/<date>-batch-swarm-a-key.md`) produced a backdrop the matte accepts: <one line of figures>.
<$x.xx> was spent on the attempts; <$y.yy> of the $230 remains.

- **(a) Wait for your outside generator.** Its request documents (branch `veo-media-requests`) cover the Swarm rows;
  hand-ins import for free. Nothing is spent here.
- **(b) A Swarm-only key colour, blue `#0000FF`.** Blue is 0.50 to 0.68 OKLab from every Swarm colour, and blue screens
  are common in footage. It needs your word because it is a per-class key exception (matte plan S-2). We would first
  test it with one image and one clip (about $0.51) under the same pass bar.
- **(c) Stop keying the Swarm structures** (`Opaque` as a class, matte plan §13) and key only units.

Recommendation: (b) if you want Swarm play soon, else (a).

## Answer
```

### A1.7 Work order, budget and records

- Order: merge `swarm-media` (WP0, the WP1 evidence and this amendment) → WP-K0 → the experiment (WP1 continued) →
  on a pass, the rest of Tier A, then Tiers B to D as §13.
- Budget: unchanged rules (§8). Before the experiment: $129.65 spent of $230.00; row caps left `ancient_tree_dome`
  $3.20, `nectar_worker` $3.60, `amber_pollen_dome` $4.00; holds $4.00 each for Q0144 and the tumor. The start rule
  is applied with the image price included (`generate-pin` charges its `--max-images` before it starts).
- §7.1 H-5, §9 step 4 and §14 read with K-D3 and A1.6. §16's prompt-length risk: the longest composed prompt is now
  1181 of 1200 (confirm in WP-K0).
- **Owner question:** none filed now; the experiment is inside Q0173's caps and Q0020's remit. Q0174 is drafted
  above and filed only by K-S1.

## Amendment 2 (orchestrator, 2026-12-04): the R-4 stop is a matte defect; spending resumes only after WP-M7 and the free re-bake

The experiment A1.5 failed bar C on C-1 alone ([evidence](../evidence/veo/2026-12-03-batch-swarm-a-key.md)). The
backdrop passed with margin: key 0.0455 from `#FF00AA`, border p99 0.0077, drift 0.0022, growth −0.50 %. R-4
refused clip `4109f88c` because the matte forces every enclosed backdrop pocket below 64 px opaque, and R-4 then
counts those pockets. The pockets come from the pose of any thin-legged subject, so regenerating would not remove
them, and a blue key would not either. The matte plan's
[Amendment 7](2026-11-30-unit-matte-v2-and-glass-landing.md#amendment-7-orchestrator-2026-12-04-enclosed-key-pockets-are-keyed-by-evidence-not-by-size-wp-m7)
replaces the size test with a colour test:
- an enclosed region is a hole when it holds a pixel within the clip's noise of the key;
- and when it is flat beyond the 2-px mixing band.
R-4's protection against unit colours near the key is kept, and no threshold changes. This amendment corrects what
K-S1's stop means for this plan.

### A2.1 Decisions

- **K-S1's stop stands, and its note is corrected.** As built, the experiment's entry reads "all Swarm spending is
  stopped". The stop now has an end. **Swarm spending resumes only when all of the following hold:**
  1. WP-M7 (matte Amendment 7) is merged to `main` with `cargo gate package` green;
  2. WP-K1 (A2.2) is merged to `main`;
  3. the free re-bake of `4109f88c` (matte A7.7) passes, which means no refusal R-1 to R-5 in any kept frame, a
     `matte-sheet` exit status of zero, and C-4 by eye on that sheet; its figures are recorded in the experiment's
     evidence file;
  4. Q0174 is unanswered, or answered (a), or answered (c) with the owner's approval of the sheet recorded.
  Until then no request is made on any Swarm row. The order is: WP-M7, then WP-K1, then the re-bake, then the
  first new request.
- **The experiment is re-judged on the same bytes.** A1.5's bars are unchanged. A pass of step 3 makes bar C pass
  for `4109f88c`, since C-2, C-3, C-4 (backdrop) and H-7 were measured on the same clip. The experiment then counts
  as passed, and WP1 continues under A1.6's "On a pass" with K-D3's pin-first method. No new money is spent on the
  verification.
- **If the re-bake refuses (matte S-16)**, spending stays stopped. The clip stays `rejected_in_review`, and its
  per-frame figures go into the evidence. The orchestrator adds them to Q0174 and waits for the owner. Following the
  owner's standing preference, the next step is a regenerated clip, not another matte change. No threshold,
  `per_clip` entry or clip edit is allowed (K-S3).
- **Matte stop rule 4 (§14)** does not count this refusal toward "more than five refusals for one rule". The rule
  that produced it is replaced.
- **A1.6's draft of Q0174 is superseded** by A2.3. Its option (b), a Swarm-only blue key, is dropped because it
  would leave the same pockets.

### A2.2 WP-K1: what accepting the clip needs (free, code)

Branch from `main` after WP-M7. Implementation agent, `cargo gate quick`, verifier `cargo gate package`.

1. **Withdrawing a unit clip's rejection.** The ledger can withdraw a rejection only for mode clips
   (`ModeClipRejectionWithdrawn`, `mode-withdraw-rejection`). Add the counterpart for unit action clips:
   - a ledger event `rejection_withdrawn` (slug, state, clip SHA-256, reason), with the same fold rule (a later
     rejection of the same bytes applies again) and the same cost (none);
   - a CLI `withdraw-rejection --unit <slug> --state <state> --clip <path> --reason <text>`.
   Tests mirror the mode tests: the fold, a withdrawn clip is accepted, a re-rejection applies, and the committed
   ledger still reads.
2. **`generate-pin` defaults to `--location global`.** This is the experiment's follow-up: the image model is not
   served at `us-central1` for this project, and the tool records a 404 there as paid. Add a test that the default
   is `global`.
3. **On a pass of A2.1 step 3** (the continuation agent, not WP-K1):
   - append `rejection_withdrawn` for `4109f88c`, citing matte A7.7 and the evidence section;
   - re-install the pin from its ledger line (`install-pin --from-ledger 20261203T231956Z-342940/1`; **verify**
     that a second install of the same image is accepted, or install it with `--replace`, as the experiment did);
   - accept the Idle under §7 and §9.
   `audit-media --strict` must then still verify every identity.

### A2.3 Q0174 (replaces A1.6's draft; filed by the orchestrator when this amendment lands)

```markdown
# Q0174: The Swarm backdrop is fixed; the matte needs one fix for gaps between thin legs. Build it, then resume?

- **Asked:** 2026-12-04
- **Blocking:** no
- **Default until answered:** (a). We build the matte fix (free) and re-bake the existing ant clip (free). Swarm
  spending resumes only if that re-bake passes. Until then nothing is spent on the Swarm rows.

## Question

The rose-magenta key backdrop now works with our own Veo pipeline. A new prompt wording and a start picture from the
image model gave a clean, flat key for the Swarm worker ant (`nectar_worker`): measured `#FE058C`, 0.046 from
`#FF00AA` (limit 0.08), edge noise 0.008 (limit 0.035), no floor, shadow or vignette, and no camera push-in. The
experiment cost $0.73; $130.38 of the $230 is spent and $99.62 remains.

The clip was still refused, and the refusal is about how the matte handles small gaps, not about the backdrop.
Between the ant's thin legs and its body the backdrop shows through small enclosed pockets of about 10 to 65
pixels, roughly 150 pixels in every frame. The matte keeps any enclosed backdrop region under 64 pixels opaque,
so those pockets would be drawn as pink specks, and a safety rule then refuses the clip. Every thin-legged unit
would hit the same refusal, whoever makes its video and whatever the key colour, so regenerating would not help.

The fix (matte plan Amendment 7) changes the test. An enclosed region is cut out as backdrop when it actually holds
backdrop-coloured pixels and is flat beyond its edges, whatever its size. This is how professional keyers treat
gaps. Unit parts coloured near the key are still refused as before, and no threshold changes. A rough
reconstruction suggests the ant clip would then pass, but only the real re-bake decides. If it still fails, the
clip is regenerated, not worked around.

- **(a) Build the fix, re-bake the ant for free, and resume Swarm spending if it passes** (default, recommended).
  If it fails, we stop again and report the figures here.
- **(b) Stop Swarm spending; your outside generator makes the Swarm clips.** The fix is built either way, because
  hand-in clips of thin-legged units have the same gaps. The remaining $99.62 stays unspent.
- **(c) As (a), but resume only after you have looked at the re-keyed ant's contact sheet** (the composite on the
  ground, on black and on a checkerboard, with the alpha). This costs a round-trip with you but nothing else.

The earlier idea of a blue key only for the Swarm is dropped, because a blue backdrop would leave the same gaps.

## Answer

```

---


## As built

### WP0 (2026-12-03, branch `swarm-media`)

- `assets/catalog/units.ron` and `structures.ron`: the 29 rows' `veo_prompts` carry the §5.4 look text for exactly
  the states they publish (the 12 units' short texts replaced; `amber_pollen_dome`'s unpublished Attack text dropped;
  `nectar_worker` gains Cast). No other field changed.
- `assets/catalog/media_style.ron`: §5.3's `actions.overrides` for all 29 rows, `negative_overrides` for the 17
  structures and the 4 air units, `framing.overrides` (letterbox, feather 30 ‰) for the 12 units and `loops.overrides`
  for the 12 units, each section with a comment citing this plan. The texts were filled from §5.3's templates by
  script, and every composed length equals §5.4's figure.
- `validate-prompts` on the 29 rows: "Prompts valid for 68 clip(s) to generate." `generate-veo --dry-run` on the 29
  rows: `~/scratch/swarm-media/dry-run.txt`, budget line **"$128.45 spent of $230.00, $101.55 remaining."**
- `crates/asset_baker/tests/fixtures/unit_prompts_golden.txt`: exactly the 34 lines of the 12 units change.
- `crates/asset_baker/tests/prompt_tests.rs`: `actions_every_structure_uses_the_building_dome_texts` asserted that
  every structure uses the kind's texts, which D-6 deliberately changes; it is now
  `actions_every_structure_uses_the_building_dome_texts_or_its_own_override` (a structure's override, when present,
  is its text and its source; the kind's negative terms and the no-breathing/scanning check still hold for all).
- `crates/client/tests/runtime_media_tests.rs`: new `every_required_identity_is_presentable` (no equivalent existed):
  every identity of `assets/media/required_set.ron`, read through `asset_baker::provenance::RequiredSet`, is
  presentable and `require`s every action the catalog publishes for it.

### WP1 (2026-12-03): stopped at the seeds

Evidence: [`docs/evidence/veo/2026-12-03-batch-swarm-a.md`](../evidence/veo/2026-12-03-batch-swarm-a.md).

- Three seed Idles (`ancient_tree_dome` seeds 1 and 2, `nectar_worker` seed 1), **$1.20; the ledger: $129.65 of
  $230.00.** All three were rejected: Veo drew a dark dusky mauve backdrop with a gradient and a floor, 0.19 to 0.32
  OKLab from `#FF00AA`, against matte v2's R-1 tolerance of 0.08. These were the first Veo clips requested on the
  key backdrop.
- The defect lies in the shared `style` sentence, not in this plan's texts, so the work stopped under stop rule 1
  (charter §1.2) and went to the orchestrator; the fix belongs to the matte plan (its K-1, S-3). Nothing was
  installed, baked, pinned or added to `required_set.ron`, and the GPU capture of §11 was not taken (no keyed atlas
  exists).
- Left of the row caps: `ancient_tree_dome` 8 generations ($3.20), `nectar_worker` 9 ($3.60), `amber_pollen_dome`
  10 ($4.00).

### As built: WP-K0 (2026-12-03, branch `veo-k0` from `veo-key-plan`)

A free code package: no request was made and nothing was generated. Every network test runs against a loopback fake
server through the curl shim, with recorded `generateContent` reply shapes carrying pictures the tests draw.

- **Style generations (A1.3).** `assets/catalog/media_style.ron` `style:` is `(current: "g2", versions: {g1, g2})`:
  g1 is the old sentence byte for byte (382 characters, no terms), g2 is A1.2's sentence (403 characters) with
  A1.2's negative terms. New module `asset_baker::style_generations` (`StyleGenerations`, `StyleVersion`,
  `check_sent`, `check_ledger_generations`); a loaded set always holds its `current`, and `MediaStyle::load` checks
  every generation's text and terms, and the new `pin_text`, against the deny list and placeholder markers.
  `build_action_prompt` composes on the current generation, `build_action_prompt_on` on a given one,
  `build_mode_prompt` on the current one; every Veo negative prompt is the global text, the generation's terms,
  then the kind's and the identity's.
- **Ledger and provenance.** `request_started`, `mode_clip_request_started`, `image_request_started`,
  `external_downloaded` and `external_pin_downloaded` gain `style_version` (and `image_request_started` gains
  `seed`), defaulted and written only when present; `ClipOrigin::Veo` and `ExternalVeo` gain `style_version`, also
  written only when present, so committed records keep their bytes and provenance stays at format 3. Bakes copy it
  from the request line (`veo_origin_from_ledger`, `veo_origin_of_mode_clip`, `external_origin`).
- **Audit.** `AuditInputs`, `VerifyContext` and `ModeVerifyContext` take the registered generations;
  `audit-media` loads them from `media_style.ron`. A record naming a generation is unverified
  (`StyleGenerationMismatch`) when the generation is unregistered, its request line records another, or the sent
  texts lack its sentence or terms. **Decision:** the sentence is looked for anywhere in the prompt, not only at
  its end, because an Omni request appends the picture roles and the folded negative prompt after it; an edited
  sentence is still caught. A record naming none is checked exactly as before.
- **Hand-ins.** `ClipAttempt` and `PinAttempt` take an optional `style_version`; `HandinContext::match_generation`
  uses a named generation, else tries the registered ones newest first and records the first exact match, else
  compares with the current one (so a mismatch is `PromptMismatch`). A g1 hand-in from today's request documents
  imports unchanged. An image-model pin records no generation (its prompt is the request list's).
- **Immutability.** `ledger_tests::the_committed_ledger_carries_every_style_generation_it_names` runs
  `check_ledger_generations` over `docs/evidence/veo/ledger.jsonl` and checks that every unversioned unit request on
  the key backdrop ends on a registered sentence (WP1's three seed requests end on g1); editing a used text fails it.
  `crates/gate/suites.ron`: `ledger_tests`, `handin_tests` and `pin_tests` join the catalog rule, and a new
  "media ledger" rule runs `ledger_tests`, `provenance_tests` and `bake_integrity_tests` when the ledger changes.
- **`key-check --clip | --still` (A1.4 item 2).** `matte::measure::border_figures` is the matte's D-3 measurement
  without refusals; `measure_key` now calls it and refuses in D-3's order (no second implementation).
  `asset_baker::key_check` decodes every frame (or the still) with the canonical decode at the native size, whole
  frame, and prints the measured key (sRGB, OKLab), R-1's distance, R-2's p99 and a clip's largest per-frame drift,
  each with its limit from `media_style.ron` and PASS/FAIL; it exits nonzero on any FAIL and writes nothing.
  **Decision:** it measures the native frame (D-3 step 1); the bake measures the kept frames at its own scale and
  framing, so C-1's scratch bake stays the authority.
- **`generate-pin --unit --max-images --seed` (A1.4 item 3).** `asset_baker::unit_pin::run_pin_job` sends one
  16:9 `1K` request per picture (`ImageClient::with_aspect_ratio`, effects keep `1:1`; `generationConfig.seed`,
  picture `k` sends `seed + k`), prompt `{veo_prompts[Idle]} {pin_text} {current sentence}`
  (`prompts::build_pin_prompt`). The prompt check and the budget (the whole `--max-images` at the model's price,
  default model `gemini-nano-banana-2.1`) come before any credential; `--dry-run` stops there. Ledger:
  `image_request_started` of the new kind `unit_pin` (its `set` is `unit_pin`, its `element` the slug, with
  `seed` and `style_version`), then `image_downloaded`, or `image_quota_refused` (exit status 3) /
  `image_request_failed`. **Decision:** the slug rides in `element` under the fixed set `unit_pin` rather than in a
  new field, so every image line keeps one shape and the budget and effect code read it unchanged.
- **`install-pin --unit --from-ledger <request>`.** `unit_pin::install_pin_from_ledger` installs only the picture
  the named `generate-pin` request of that identity downloaded, with its recorded bytes: untouched if it is a
  1280×720 PNG, else its uniform scale to cover 1280×720 and centre crop (Lanczos3, checked with
  `matches_cover_crop`); `check_pin_format` applies; the original is kept as
  `<--originals-dir>/<slug>_idle.original.<ext>` (default `docs/evidence/veo/pins`), and a new free ledger event
  `pin_installed` records both hashes, sizes, the transform and the generation. `--pin` (hand-ins) is unchanged.
- **Goldens and dry run.** `unit_prompts_golden.txt` re-taken: all 128 lines move to g2; composed on g1 the
  prompts reproduce the previous list exactly.
  `validate-prompts` on the 29 present rows: "Prompts valid for 68 clip(s) to generate."; the dry run is
  `~/scratch/swarm-media/dry-run-g2.txt`, longest composed prompt **1181 of 1200** (as A1.7 expected), budget line
  "$129.65 spent of $230.00, $100.35 remaining."
- **Checks.** `cargo test -p asset_baker` green (every target, including `prompt_tests`, `ledger_tests`,
  `provenance_tests`, `handin_tests`, `bake_integrity_tests`, `matte_v2_tests`, `veo_cli_tests` and the new
  `pin_tests`); `audit-media --strict --ledger docs/evidence/veo/ledger.jsonl`: "34 of 34 verified".

### As built: the key-backdrop experiment A1.5 (2026-12-03, branch `veo-exp` from `veo-k0`): failed bar C, K-S1

Evidence: [`docs/evidence/veo/2026-12-03-batch-swarm-a-key.md`](../evidence/veo/2026-12-03-batch-swarm-a-key.md).

- **E1.** Three `generate-pin` requests on g2 (ledger $0.33). The first went to the tool's default location
  `us-central1`, where the image model is not served (HTTP 404, no image; the tool counts a non-quota failure as
  paid, Google does not bill it); the free `effect-image-preflight` showed the model callable at `global`, where every
  earlier request of this model ran, and the two images were requested there. Seed 1 passed P-1 to P-3 (0.0375,
  p99 0.0127) but left 4.95 % free below a leg tip (4.86 % after the cover crop), so it failed P-4; seed 2 passed
  bar P (0.0433, p99 0.0119, margins ≥ 7.1 %) and was installed as the pin. E1′ was not run.
- **E2.** One Idle pinned at both ends ($0.40), operation `4109f88c`: `key-check --clip` PASS (0.0455, p99 0.0077,
  drift 0.0022), `loop-check` growth −0.50 % and repaired wrap 0.9923 (the worst inner step fails, soft S-a), no
  floor, shadow or cyan by eye, audio present. **The scratch bake refused it, R-4 `KeyInUnit`** at frame 0 (169 of
  30,644 silhouette pixels near the key, largest blob 66 px against 64): key-coloured pockets enclosed between the
  legs and the body. C-1 failed, so **K-S1 fired: all Swarm spending is stopped** and Q0174 goes to the owner.
  *Corrected by Amendment 2:* the refusal is a matte defect (matte plan Amendment 7). Spending stays stopped until
  WP-M7 and WP-K1 are merged and the free re-bake of `4109f88c` passes (A2.1), and Q0174 is filed with A2.3's text.
- **Records.** Ledger $129.65 → **$130.38** of $230.00 ($0.73); `nectar_worker`'s row has $2.87 left; the holds for
  Q0144 and the tumor are untouched. The pin was removed from `assets/ai_keyframes/` (nothing in `assets/` changed);
  the clip is `rejected_in_review` with the figures; seed 2's original is kept under `docs/evidence/veo/pins/`.
  `audit-media --strict`: 34 of 34 verified; `cargo test -p asset_baker` green.
- **Finding for Q0174's text.** g2 and the image-model pin fixed the backdrop's colour, uniformity and the camera;
  the refusal is about enclosed backdrop pockets of a thin-legged subject, which a different key colour (option (b))
  would not remove.
- **Follow-up for WP-K0's tool (not done here):** `generate-pin`'s default `--location` is `us-central1`, where the
  image model is not served for this project; it should default to `global` or preflight first, so a 404 is not
  charged in the ledger.
  *Done in WP-K1 (A2.2 item 2), below.*

### As built: WP-K1 items 1 and 2 (2026-12-04, branch `matte-m7`, with WP-M7)

A free code package, built on the same branch as matte WP-M7, after it (A2.1's order). No request was made.

- **`rejection_withdrawn`** (`LedgerEvent::RejectionWithdrawn`: slug, state, clip SHA-256, reason), the unit
  counterpart of `mode_clip_rejection_withdrawn`. It folds through the same `ClipStep::RejectionWithdrawn`: it removes
  the bytes from `rejected_sha256`, undoes one rejection's unusable count, leaves no download awaiting review, is
  idempotent, costs nothing, and a later `rejected_in_review` of the same bytes applies again.
  **Decision:** the audit's unit check, before any rejection line, named the clip forever. It now uses
  `provenance::rejection_stands`, where the last review word decides, as `mode_clip_rejection_stands` does, so the
  withdrawn clip of A2.2 item 3 can verify.
- **`withdraw-rejection --unit --state --clip --reason --ledger`** (`clip_review::withdraw_rejection`): the state must
  be one the identity publishes, the reason must not be blank, and the clip's bytes must have a standing rejection.
  Otherwise the command fails and writes nothing (the ledger is opened only after the check). `install-clip` then
  takes the clip. `review` and `withdraw-rejection` take `Args` structs, so `main`'s dispatcher stays within 100
  lines; `review`'s flags are unchanged.
- **`generate-pin --location`** defaults to `global`; `--location us-central1` still works. The effect image commands
  keep their default.
- **Tests** mirror the mode tests: `ledger_tests::a_withdrawn_rejection_restores_the_clip_and_costs_nothing`,
  `veo_cli_tests::withdraw_rejection_accepts_the_clip_again_only_where_a_rejection_stands`,
  `provenance_tests::a_withdrawn_rejection_verifies_again_until_the_bytes_are_rejected_again`, and
  `pin_tests::generate_pin_asks_the_global_location_by_default`, which checks the request path of the default and of
  an explicit location. The committed ledger still reads
  (`every_committed_ledger_line_still_parses_and_round_trips_unchanged`); `audit-media --strict` reports 34 of 34.
- **Not done here:** A2.2 item 3, which belongs to the continuation agent after the re-bake of matte A7.7 passes.

### As built: the free re-bake of `4109f88c` (matte A7.7, 2026-12-04, branch `swarm-media-2`): refused, S-16

Evidence: [the experiment's file, section "The free re-bake under matte v4"](../evidence/veo/2026-12-03-batch-swarm-a-key.md#the-free-re-bake-under-matte-v4-matte-plan-a77-2026-12-04-refused-s-16).

- A2.1 step 3 failed. The C-1 scratch bake of the same bytes (SHA-256 `83e74f09…`) on `main` `db0a8815` (matte v4)
  was refused under **R-4 at kept frame 5: 85 of 30,551 px, blob 73**. Frame 12 also refuses: 38 of 30,665 px,
  share 0.00124. The other 30 of the 32 kept frames pass, and their leg pockets are holes. No atlas was written, so
  no `matte-sheet` was made.
- Both refused regions are leg-to-thorax pockets of backdrop. They miss t₀ (0.0100) narrowly. Frame 5's 69-px
  pocket reaches 0.0020, but its one-pixel interior is 0.0102 (H-2). Frame 12's 22-px pocket comes no closer than
  0.0105 (H-1).
- **Spending stays stopped** (A2.1, matte S-16). A2.2 item 3 and the rest of WP1 Tier A did not run. No request,
  install, bake, ledger line or `assets/` change was made, and no GPU capture was taken (no keyed atlas). The ledger
  stays at **$130.38 of $230.00**. Row caps left: `ancient_tree_dome` $3.20, `nectar_worker` $2.87,
  `amber_pollen_dome` $4.00. The holds for Q0144 and the tumor are untouched.
- Next (orchestrator and owner, Q0174): S-16 names a regenerated clip as the next step, which needs spending to
  resume. The near-t₀ margins above are recorded for that decision. Nothing was tuned here.
