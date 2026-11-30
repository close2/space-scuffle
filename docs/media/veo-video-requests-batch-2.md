# Veo video requests, batch 2: the Cosmic Enclave and the Sylvan Swarm

- **Written:** 2026-11-28, on the branch `veo-media-requests`, after the first request document
  ([`veo-video-requests.md`](veo-video-requests.md), "batch 1")
- **Updated:** 2026-11-30, rose-magenta backdrop `#FF00AA` (§2, background colour); prompts and hashes recomputed
  by the dry run on the updated catalog
- **For:** the same outside agent, which generates with its own free tokens and hands in on the branch
  `veo-media-requests`
- **Reviewed and installed by:** this project's orchestrator, after hand-in (§9)
- **Machine-readable twin:** [`veo-video-requests-batch-2.json`](veo-video-requests-batch-2.json), generated from
  the same dry run as this document. It holds every request below (ID, identity, state, picture, install name, prompt,
  negative prompt, `prompt_sha256`, priority, attempt cap). Where the two differ, this document wins; tell the
  orchestrator.

This document asks for the start pictures and clips of every catalog identity that still has no real media: 56
identities, 56 start pictures and 133 clips. A lower-priority polish pass (§8) redoes the imperfect
loops of four shipped identities. It is self-contained, except that it reuses three sections of batch 1 by reference:
the request parameters (batch 1 §2), the hand-in format (batch 1 §4) and the acceptance criteria (batch 1 §5). Read
those three sections first; this document says only where batch 2 adds to them.

Batch 1's two clips (`brood_mite_escort` Idle and `colossus_mech` Walk) are not repeated here. `colossus_mech` Walk is
still batch 1 clip 2.

---

## 1. Ground rules

Batch 1 §1 applies unchanged: real generated media only, regenerate rather than fake, stop and say so when blocked,
free to this project, touch only `docs/media/veo-handin/`, no secrets. Batch 2 adds one rule for pictures:

- **Start pictures are generated too.** The owner asked on 2026-11-28 that every missing start picture be generated
  as part of this request ("if keyframes are missing, then add them to the todo list as well (the generation should
  be free as well)"). A picture is the untouched output of an image model, or frame 0 of a real Veo clip (§4.2). It is
  never drawn, painted over, composited, retouched or colour-corrected. The only permitted change is the scale and
  centre crop to exactly 1280×720 that §4.3 describes, recorded in the hand-in.

---

## 2. Request parameters

### Background colour (from 2026-11-30, replaces the dark slate-indigo backdrop)

Every clip and every start picture (pin) is made on **one flat rose-magenta backdrop, `#FF00AA`
(sRGB 255, 0, 170)**. The game removes this colour to show the unit inside a clear glass bubble, so the backdrop
must be easy to remove and the unit must contain none of it.

Prompt wording (replaces "plain flat uniform dark slate-indigo studio backdrop (#0B101B) …"):
"on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no
shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front".

Why this colour: it was measured against every colour of every existing unit clip and the colours named in the
batch-2 prompts. It keeps the largest distance from all of them. Green is used by the Sylvan Swarm and the Rhino
Beetle, blue by the Enclave's portals, and pure magenta (#FF00FF) by the Psi Grey's glow.

Rules (a clip that breaks one is refused by the baker and must be re-created):

1. One even colour to every edge, in every frame: no gradient, vignette, darker corners, texture, banding, flicker
   or glow. The baker measures the border; it must be within a small tolerance of #FF00AA (a near shade such as
   #FF0080 or #E0009A is accepted; pure magenta #FF00FF is not).
2. No floor, ground plane, horizon, pedestal, reflection or cast shadow. The unit floats in front of the colour.
3. The unit is lit by neutral white light. No pink or magenta rim light, reflection or spill on the unit.
4. The unit has no pink, rose or magenta parts, lights or effects. Violet, red and orange are fine.
5. The whole unit, with weapons, legs and effects, stays inside the frame with a margin of at least 5 % of the
   frame height on every side, in every frame. Smoke, bloom and haze stay on the unit and do not reach the edge.
6. The start picture (pin) uses the same backdrop. A clip made from an old dark-backdrop pin keeps the dark
   backdrop and is refused.

Everything else in this document is unchanged: model, 16:9, 720p, 4 s, 24 fps, audio, static camera, loop pinning,
hand-in format and attempt records. Criterion 5 of the acceptance list now reads: "Plain backdrop: one even
rose-magenta #FF00AA to every edge, as in the background rules above."

Source: plan [`2026-11-30-unit-matte-v2-and-glass-landing`](../plans/2026-11-30-unit-matte-v2-and-glass-landing.md),
§3 and §12. Every prompt below carries the new wording, and every `prompt_sha256` was recomputed for it (each
action text and authored prompt that said "plain dark backdrop" now says "plain backdrop").

Batch 1 §2 applies to every clip unchanged: `veo-3.1-fast-generate-001` (Veo 3.1 standard is allowed for a clip that
keeps failing on Fast; record it), 16:9, 720p, 4 seconds, one sample per request, sound on, a new seed per attempt,
the clip's own negative prompt as `negativePrompt`, and the prompt sent character for character.

**Start and end picture.** Every clip of an identity starts on that identity's pin, the picture
`<slug>_idle.png` of §4, sent as `image`. The clip's last frame is pinned to the same picture (`lastFrame`) for every
state of this batch: the project's loop policy (`assets/catalog/media_style.ron`, `loops`) pins Idle, Walk, Cast and
Constructing at both ends, and batch 2 pins every Attack at its end as well, so that the switch back to Idle does not
snap (`loops.overrides` in `media_style.ron`). So every request of this batch sends the pin as both `image` and `lastFrame`.

---

## 3. What is requested, and in what order

### 3.1 Summary

| | Enclave | Swarm | Total |
|---|---|---|---|
| Start pictures (§4) | 27 | 29 | 56 |
| Clips (§5) | 65 | 68 | 133 |

Clips by state: Idle 56, Walk 24, Attack 19, Cast 2,
Constructing 32. The polish pass (§8) adds 3 pictures and 11 clips.

| Priority | What | Pictures | Clips |
|---|---|---|---|
| P1 | What a player needs to field either faction at all: both workers (`grav_harvester`, `nectar_worker`), both town halls (`citadel_nexus_dome`, `ancient_tree_dome`), supply (`psi_pylon_dome`, `amber_pollen_dome`), gas (`rift_siphon_dome`, `spore_vent_dome`), the first production structure (`warp_gate_dome`, `spawning_hollow_dome`) and the first army unit (`warp_strider`, `razor_mantis`) | 12 | 30 |
| P2 | Every other mobile unit of both factions, in tech order | 19 | 53 |
| P3 | Every other structure of both factions, in tech order | 25 | 50 |
| P4 | The polish pass (§8) | 3 | 11 |

A unit without media is never shown in a battle (`DESIGN.md` §4, the "Media coverage" row). So mobile units come
before the rest of the structures.

### 3.2 Order of work

Finish one priority before starting the next. Within a priority, work in three rounds:

1. **Pictures.** Make the pin of every identity of the priority (§4). A clip cannot start before its pin exists.
2. **Idle clips.** Generate every Idle of the priority on its pin. The Idle is the test of the pin: a pin on which no
   Idle passes within its attempts is replaced (§6.3) before anything else is generated on it.
3. **The other states** (Walk, Attack, Cast, Constructing), each on the same pin, once its identity's Idle passed.

Within a round, follow the order of the tables in §4 and §5.

**Why this order.** The baker plans an identity's states Idle first (`asset_baker/src/veo_plan.rs`), and every other
state starts on the identity's one picture: the authored `<slug>_idle.png` when it passes the pin rules, otherwise
frame 0 of the Idle clip (loops plan D-3, `resolve_keyframe`). With the pins of §4 in place, every state of this batch
starts on the pin itself, so no state is chained from another clip. `keyframe-from-clip` is needed only for the
fallback picture of §4.2 (frame 0 of a seed clip). It would also make the picture of a catalog mode (the enter morph's
last frame becomes `<slug>-<mode>.png`), but no mode is requested in this batch (§10).

---

## 4. Start pictures (pins)

### 4.1 Why they are needed

The audit found that none of the 56 identities has a usable start picture in `assets/ai_keyframes/`. 54 have none at
all. Two, `flying_saucer_idle.jpg` and `tesla_sentinel_dome_idle.jpg`, were square 1024×1024 legacy JPEGs. A pin must
be PNG or JPEG, 16:9 within 1 %, at least 1280×720 and at most 20 MB (`check_pin`, loops plan D-2), so a square
picture cannot pin a loop. Both JPEGs are removed in this commit, as batches 2 and 3 retired the square pins of their
identities. The baker would otherwise have used them as the Idle's start picture and refused the run.

Every existing pin in `assets/ai_keyframes/*.png` is frame 0 of a Veo text-to-video seed clip, extracted with
`asset_baker keyframe-from-clip --at 0` (batch evidence in `docs/evidence/veo/`, for example
[batch 6](../evidence/veo/2026-11-09-batch-6.md), "Pin 2"). No image model has made a pin yet. The project uses an
image model only for effect textures (`asset_baker effect-image`, models `gemini-3.1-flash-image` and
`gemini-nano-banana-2.1` in `assets/media/veo_budget.ron`).

### 4.2 Method

- **Primary: an image model.** Generate the picture from the image prompt of Appendix A. Use
  `gemini-3.1-flash-image`, the project's own image model, if you can. Any other image model you have free access to is
  allowed. Record the exact model id in the hand-in. If the model takes an aspect ratio, ask for 16:9. If it takes a
  negative prompt, send the identity's clip negative prompt (Appendix B). Up to **6** image attempts per pin.
- **Fallback: a Veo seed.** If no image attempt passes §4.4, make one text-to-video Veo request with the identity's
  **Idle clip prompt** from Appendix B and no start picture. Use the parameters of batch 1 §2, without `image` and
  without `lastFrame`. Its frame 0 is the pin, extracted untouched as a 1280×720 PNG
  (`asset_baker keyframe-from-clip --clip <seed>.mp4 --at 0 --output <slug>_idle.png`, or
  `ffmpeg -i <seed>.mp4 -frames:v 1 <slug>_idle.png`). This is how every existing pin was made. Up to **4** seeds per
  pin. The seed clip is a picture source, not a loop: hand it in with the pin (§7), never as the Idle clip. A seed
  whose frame 0 is clean but whose later frames push in or draw rays is still a good pin; the earlier batches kept
  many such frames.
- **When both fail,** hand in the best picture as `best_effort` with notes, and generate no clips on it. The
  orchestrator decides.

The dry run before pins exist reports the Idle as `start: none (text to video)` with the note
`loop: no start picture yet, this clip seeds one`, and every other state as `first frame (0 s) of the Idle clip`.
That is the "pin missing" state. `validate-prompts` and `generate-veo --dry-run` still pass, because a missing pin is
not a problem: the baker would plan the Idle as the seed. The pins are never faked to make a check pass. Once a pin is
installed, the same dry run shows `start: assets/ai_keyframes/<slug>_idle.png` and `end: same as start` for every
state. The prompt texts and hashes do not change.

### 4.3 Specification of every picture

- **File:** PNG, exactly 1280×720 pixels, at most 20 MB, named `<slug>_idle.png`. That is the name the baker looks
  for (`authored_keyframe` in `veo_plan.rs`: `<slug>_idle.jpg`, then `<slug>_idle.png`).
- **Install name:** `assets/ai_keyframes/<slug>_idle.png`. **Hand-in path:**
  `docs/media/veo-handin/<slug>/pin/<slug>_idle.png`.
- **Size from an image model.** If the model returns another size, the only permitted change is a uniform scale so
  that the picture covers 1280×720, then a centred crop to exactly 1280×720. No other edit is permitted. Record the
  original file's SHA-256 and size and the exact command in the hand-in, and commit the original next to the pin as
  `<slug>_idle.original.<ext>`. A picture whose aspect ratio is far from 16:9, so that the crop would cut the
  subject or its margin, is regenerated instead.
- **Backdrop:** the house backdrop, one flat even rose-magenta (#FF00AA) from edge to edge, with no floor,
  ground plane, horizon, cast shadow, light shafts, rays, stripes, gradient, vignette or pattern (background rules of
  §2). The clips are
  letterboxed with bars measured from the clip's own border, so the backdrop must be even.
- **View:** a 3/4 isometric view from above, the subject's front toward the lower right of the frame. Flying
  identities are seen from above, looking down on their top. Structures show their front and one side.
- **Framing:** the whole subject, centred, with a clear margin on every side; nothing of it touches an edge. Match
  the scale of the faction's existing pins: the subject spans roughly 55 to 70 % of the frame width and at most about
  80 % of its height. Examples: `mothership_carrier_idle.png` and `saucer_interceptor_idle.png` (Enclave aircraft),
  `spore_matriarch_idle.png`, `burrow_scorpion_idle.png` and `brood_mite_idle.png` (Swarm creatures), and
  `plasma_siphon_dome_idle.png` (a structure).
- **Pose:** the pose the Idle prompt describes, which every clip of the identity starts and ends on: standing still,
  crouched, held still in the air with wings spread, and so on. Weapons, claws and legs are where the text puts them.
- **Style:** the house style sentence (the image prompt ends with it): stylized, hand-painted 3D, painterly, crisp rim
  lighting, glowing cyan and amber energy accents, bold proportions.
- **Faction look.** Enclave: polished silver and gold alien alloy, violet and cyan crystal light, Grey aliens with
  large bald heads and big eyes (as the legacy `psi_grey`, the Carrier and the interceptor). Swarm: dark green and
  brown chitin, bark and leathery hide, glowing amber bands, pods and sacs (as the scorpion, the Brood Lord analogue
  and the Broodling).
- **Original designs.** No likeness of any existing game's unit or building. The prompts name none, and the picture
  must not look like a copy of one.

### 4.4 Acceptance of a picture

A picture is proposed only if it meets all of these:

1. **Real.** The untouched output of the image model or Veo frame 0, apart from the scale and crop of §4.3.
2. **One subject, whole, centred, with a margin,** as §4.3. No second creature, unit or building, no text, logo or
   watermark.
3. **Backdrop and view** as §4.3. No floor, shadow, rays or gradient anywhere.
4. **Matches its text.** Every part the Idle prompt names is there, in its pose. Nothing it rules out (for example
   turning rings or a tall mast) is there.
5. **Readable silhouette at game zoom.** Scaled down to 128 pixels wide, the identity is still recognisable and
   distinct from its faction's other identities.
6. **Consistent with its faction** (§4.3).

### 4.5 The pins

| ID | Identity | Faction | Kind | Install name | Clips that start on it | Priority |
|---|---|---|---|---|---|---|
| P-01 | `grav_harvester` | Enclave | aircraft | `grav_harvester_idle.png` | C-001, C-002, C-003, C-004 | P1 |
| P-02 | `nectar_worker` | Swarm | creature | `nectar_worker_idle.png` | C-005, C-006, C-007, C-008 | P1 |
| P-03 | `citadel_nexus_dome` | Enclave | structure | `citadel_nexus_dome_idle.png` | C-009, C-010 | P1 |
| P-04 | `ancient_tree_dome` | Swarm | structure | `ancient_tree_dome_idle.png` | C-011, C-012 | P1 |
| P-05 | `psi_pylon_dome` | Enclave | structure | `psi_pylon_dome_idle.png` | C-013, C-014 | P1 |
| P-06 | `amber_pollen_dome` | Swarm | flyer | `amber_pollen_dome_idle.png` | C-015, C-016 | P1 |
| P-07 | `rift_siphon_dome` | Enclave | structure | `rift_siphon_dome_idle.png` | C-017, C-018 | P1 |
| P-08 | `spore_vent_dome` | Swarm | structure | `spore_vent_dome_idle.png` | C-019, C-020 | P1 |
| P-09 | `warp_gate_dome` | Enclave | structure | `warp_gate_dome_idle.png` | C-021, C-022 | P1 |
| P-10 | `spawning_hollow_dome` | Swarm | structure | `spawning_hollow_dome_idle.png` | C-023, C-024 | P1 |
| P-11 | `warp_strider` | Enclave | walker | `warp_strider_idle.png` | C-025, C-026, C-027 | P1 |
| P-12 | `razor_mantis` | Swarm | creature | `razor_mantis_idle.png` | C-028, C-029, C-030 | P1 |
| P-13 | `astral_vagrant` | Enclave | infantry | `astral_vagrant_idle.png` | C-031, C-032, C-033 | P2 |
| P-14 | `prism_weaver` | Enclave | aircraft | `prism_weaver_idle.png` | C-034, C-035, C-036 | P2 |
| P-15 | `stealth_eye_orb` | Enclave | aircraft | `stealth_eye_orb_idle.png` | C-037, C-038 | P2 |
| P-16 | `phase_prism_saucer` | Enclave | aircraft | `phase_prism_saucer_idle.png` | C-039, C-040 | P2 |
| P-17 | `void_goliath` | Enclave | walker | `void_goliath_idle.png` | C-041, C-042, C-043 | P2 |
| P-18 | `flying_saucer` | Enclave | aircraft | `flying_saucer_idle.png` | C-044, C-045, C-046 | P2 |
| P-19 | `prismatic_saucer` | Enclave | aircraft | `prismatic_saucer_idle.png` | C-047, C-048, C-049 | P2 |
| P-20 | `shadow_visitor` | Enclave | infantry | `shadow_visitor_idle.png` | C-050, C-051, C-052 | P2 |
| P-21 | `cerebral_elder` | Enclave | infantry | `cerebral_elder_idle.png` | C-053, C-054, C-055 | P2 |
| P-22 | `tripod_annihilator` | Enclave | walker | `tripod_annihilator_idle.png` | C-056, C-057, C-058 | P2 |
| P-23 | `volatile_tick` | Swarm | creature | `volatile_tick_idle.png` | C-059, C-060, C-061 | P2 |
| P-24 | `thorn_viper` | Swarm | creature | `thorn_viper_idle.png` | C-062, C-063, C-064 | P2 |
| P-25 | `mortar_stag` | Swarm | creature | `mortar_stag_idle.png` | C-065, C-066, C-067 | P2 |
| P-26 | `hive_matron` | Swarm | creature | `hive_matron_idle.png` | C-068, C-069, C-070 | P2 |
| P-27 | `sonic_bat` | Swarm | flyer | `sonic_bat_idle.png` | C-071, C-072, C-073 | P2 |
| P-28 | `sky_leviathan` | Swarm | flyer | `sky_leviathan_idle.png` | C-074, C-075, C-076 | P2 |
| P-29 | `mycelium_shaman` | Swarm | creature | `mycelium_shaman_idle.png` | C-077, C-078 | P2 |
| P-30 | `tongue_chameleon` | Swarm | flyer | `tongue_chameleon_idle.png` | C-079, C-080 | P2 |
| P-31 | `stag_behemoth` | Swarm | creature | `stag_behemoth_idle.png` | C-081, C-082, C-083 | P2 |
| P-32 | `cybernetics_conduit_dome` | Enclave | structure | `cybernetics_conduit_dome_idle.png` | C-084, C-085 | P3 |
| P-33 | `crystalline_forge_dome` | Enclave | structure | `crystalline_forge_dome_idle.png` | C-086, C-087 | P3 |
| P-34 | `tesla_sentinel_dome` | Enclave | structure | `tesla_sentinel_dome_idle.png` | C-088, C-089 | P3 |
| P-35 | `harmonic_recharge_dome` | Enclave | structure | `harmonic_recharge_dome_idle.png` | C-090, C-091 | P3 |
| P-36 | `templar_conclave_dome` | Enclave | structure | `templar_conclave_dome_idle.png` | C-092, C-093 | P3 |
| P-37 | `robotic_foundry_dome` | Enclave | structure | `robotic_foundry_dome_idle.png` | C-094, C-095 | P3 |
| P-38 | `stellar_portal_dome` | Enclave | structure | `stellar_portal_dome_idle.png` | C-096, C-097 | P3 |
| P-39 | `psionic_archives_dome` | Enclave | structure | `psionic_archives_dome_idle.png` | C-098, C-099 | P3 |
| P-40 | `void_sanctuary_dome` | Enclave | structure | `void_sanctuary_dome_idle.png` | C-100, C-101 | P3 |
| P-41 | `robotic_assembly_bay_dome` | Enclave | structure | `robotic_assembly_bay_dome_idle.png` | C-102, C-103 | P3 |
| P-42 | `celestial_beacon_dome` | Enclave | structure | `celestial_beacon_dome_idle.png` | C-104, C-105 | P3 |
| P-43 | `canopy_grove_dome` | Swarm | structure | `canopy_grove_dome_idle.png` | C-106, C-107 | P3 |
| P-44 | `primal_world_tree_dome` | Swarm | structure | `primal_world_tree_dome_idle.png` | C-108, C-109 | P3 |
| P-45 | `metamorphic_chamber_dome` | Swarm | structure | `metamorphic_chamber_dome_idle.png` | C-110, C-111 | P3 |
| P-46 | `thorn_lasher_dome` | Swarm | structure | `thorn_lasher_dome_idle.png` | C-112, C-113 | P3 |
| P-47 | `spore_spire_dome` | Swarm | structure | `spore_spire_dome_idle.png` | C-114, C-115 | P3 |
| P-48 | `carapace_mound_dome` | Swarm | structure | `carapace_mound_dome_idle.png` | C-116, C-117 | P3 |
| P-49 | `caustic_nursery_dome` | Swarm | structure | `caustic_nursery_dome_idle.png` | C-118, C-119 | P3 |
| P-50 | `spine_den_dome` | Swarm | structure | `spine_den_dome_idle.png` | C-120, C-121 | P3 |
| P-51 | `burrow_spire_dome` | Swarm | structure | `burrow_spire_dome_idle.png` | C-122, C-123 | P3 |
| P-52 | `chitin_spire_dome` | Swarm | structure | `chitin_spire_dome_idle.png` | C-124, C-125 | P3 |
| P-53 | `apex_spire_dome` | Swarm | structure | `apex_spire_dome_idle.png` | C-126, C-127 | P3 |
| P-54 | `infestation_nursery_dome` | Swarm | structure | `infestation_nursery_dome_idle.png` | C-128, C-129 | P3 |
| P-55 | `subterranean_network_dome` | Swarm | structure | `subterranean_network_dome_idle.png` | C-130, C-131 | P3 |
| P-56 | `behemoth_den_dome` | Swarm | structure | `behemoth_den_dome_idle.png` | C-132, C-133 | P3 |

Kinds: `aircraft` (saucers and drones, seen from above), `flyer` (winged and floating creatures), `walker` (alien
legged machines), `infantry` (Grey aliens), `creature` (Swarm ground creatures), `structure`.

The exact image prompt of every pin is in Appendix A. It is the identity's Idle text from the catalog
(`assets/catalog/units.ron` or `structures.ron`, `veo_prompts`), then this sentence, then the house style:

```text
One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts.
```

---

## 5. The clips

Every clip below was planned by the free dry run on this commit:

```text
asset_baker generate-veo --unit <each of the 56 identities> --dry-run \
  --ledger docs/evidence/veo/ledger.jsonl --clips-dir ~/scratch/veo/clips
```

It printed `Clips to generate: 134` (the 133 below plus batch 1's `colossus_mech` Walk), and
`asset_baker validate-prompts` printed `Prompts valid for 134 clip(s) to generate.` `prompt_sha256` is the SHA-256 of the
prompt's UTF-8 text, as in batch 1. The exact prompt and negative prompt of every clip are in Appendix B, grouped by
identity.

**Install name** is the file name under `assets/videos/`. The hand-in folder is
`docs/media/veo-handin/<slug>/<state>/` (§7).

| ID | Identity | Faction | State | Start and end picture | Install name | `prompt_sha256` | Priority | Attempts |
|---|---|---|---|---|---|---|---|---|
| C-001 | `grav_harvester` | Enclave | Idle | pin P-01 | `grav_harvester_idle.mp4` | `7a37a72e3147176469bb90657a34cd5a61201765050da005b7574edb1d85573b` | P1 | 8 |
| C-002 | `grav_harvester` | Enclave | Walk | pin P-01 | `grav_harvester_walk.mp4` | `f7dd08dfa5595c9d73fe790abb7fa3702971cbe4487a945e7feee7e1a6f4f908` | P1 | 8 |
| C-003 | `grav_harvester` | Enclave | Attack | pin P-01 | `grav_harvester_attack.mp4` | `2336f1312cf0c427ac37d9b5b74b06e0b4fd539621ac6a7bec26b5671d831e47` | P1 | 8 |
| C-004 | `grav_harvester` | Enclave | Cast | pin P-01 | `grav_harvester_cast.mp4` | `e6b8de391d1b3a05a2b66195187a292fae8dab9474e568b0bf1cf0e7c7595fa0` | P1 | 8 |
| C-005 | `nectar_worker` | Swarm | Idle | pin P-02 | `nectar_worker_idle.mp4` | `2f83795517af5dc1bbdb66e9041a931c049101fa2f31423e6c1d2348b2b8ee9c` | P1 | 8 |
| C-006 | `nectar_worker` | Swarm | Walk | pin P-02 | `nectar_worker_walk.mp4` | `47292363f5d76b925c154a8381335d5a38070a485fe83fe024dfe0e9bb3603ca` | P1 | 12 |
| C-007 | `nectar_worker` | Swarm | Attack | pin P-02 | `nectar_worker_attack.mp4` | `bcaf8702f525d2bddbdd0f58d715d35e7485d39e2bede0674a0a90c11371d3ec` | P1 | 8 |
| C-008 | `nectar_worker` | Swarm | Cast | pin P-02 | `nectar_worker_cast.mp4` | `e68a9180f4a3062758e2ff1f6d75613188430cf7b4d099f2a4adf2a2566f19aa` | P1 | 8 |
| C-009 | `citadel_nexus_dome` | Enclave | Idle | pin P-03 | `citadel_nexus_dome_idle.mp4` | `d8b7c0477582c6b8e633579ee93697ed2a51fe2150ecd31422101385845d713b` | P1 | 8 |
| C-010 | `citadel_nexus_dome` | Enclave | Constructing | pin P-03 | `citadel_nexus_dome_constructing.mp4` | `b9ead0ce5e964ef4e3ca1e685caf09902d928c1f28d40867650bd9f609e7875a` | P1 | 8 |
| C-011 | `ancient_tree_dome` | Swarm | Idle | pin P-04 | `ancient_tree_dome_idle.mp4` | `c4a6c07ba0bf0b7bb0028292fe95361222c6638f900ae56ef48aaaea7277d9e2` | P1 | 8 |
| C-012 | `ancient_tree_dome` | Swarm | Constructing | pin P-04 | `ancient_tree_dome_constructing.mp4` | `94a0d571d386cbc4b888909c3e98c5554b51cd090dfecca21f403552960e59c7` | P1 | 8 |
| C-013 | `psi_pylon_dome` | Enclave | Idle | pin P-05 | `psi_pylon_dome_idle.mp4` | `d6fdb1a36d7bba2f84052b2422607727f71798d43230e06f5153da6ced94a132` | P1 | 8 |
| C-014 | `psi_pylon_dome` | Enclave | Constructing | pin P-05 | `psi_pylon_dome_constructing.mp4` | `e03f72cba93b534b635b75211c59ba0f0864b723f6c6b79b76f5ca99ecbc9ff2` | P1 | 8 |
| C-015 | `amber_pollen_dome` | Swarm | Idle | pin P-06 | `amber_pollen_dome_idle.mp4` | `1a8bee30592112ad1ebb104973e9ffe56ed28296bf75bf3c94e5cdadc214da7f` | P1 | 8 |
| C-016 | `amber_pollen_dome` | Swarm | Walk | pin P-06 | `amber_pollen_dome_walk.mp4` | `5bc5057d3ab7c11e17c073784f6dff153a7800b0260bfdf25e5b6279fe6093c2` | P1 | 8 |
| C-017 | `rift_siphon_dome` | Enclave | Idle | pin P-07 | `rift_siphon_dome_idle.mp4` | `16227d0f8624023690dc81136cf17e503bf254deee6a04a98aede40f0620b51d` | P1 | 8 |
| C-018 | `rift_siphon_dome` | Enclave | Constructing | pin P-07 | `rift_siphon_dome_constructing.mp4` | `81f31f7d45ac056b6132e97cf74f8f139ea4bda35181426782faa81da78484b5` | P1 | 8 |
| C-019 | `spore_vent_dome` | Swarm | Idle | pin P-08 | `spore_vent_dome_idle.mp4` | `c00ac43318baa1b45668ce3047a6cb521c3952be18b32675ef20ec06305dce95` | P1 | 8 |
| C-020 | `spore_vent_dome` | Swarm | Constructing | pin P-08 | `spore_vent_dome_constructing.mp4` | `4da16c3dfe6a3b2d1b799208ffa4a794110541d6e5af5c38448a79bbdd9856e1` | P1 | 8 |
| C-021 | `warp_gate_dome` | Enclave | Idle | pin P-09 | `warp_gate_dome_idle.mp4` | `c45a75b853d54828fc8201d3cf901dd8d898703a44f80074cc408c6d3cd85866` | P1 | 8 |
| C-022 | `warp_gate_dome` | Enclave | Constructing | pin P-09 | `warp_gate_dome_constructing.mp4` | `8baa977f4b893fde6cfd22f10f4edab900f6bd20deeeb97025fdb751c325d9cd` | P1 | 8 |
| C-023 | `spawning_hollow_dome` | Swarm | Idle | pin P-10 | `spawning_hollow_dome_idle.mp4` | `db0015c9c0faa17228c6cbc4d812bb92efe7957bb61a06962a13543dc3706492` | P1 | 8 |
| C-024 | `spawning_hollow_dome` | Swarm | Constructing | pin P-10 | `spawning_hollow_dome_constructing.mp4` | `945cc43a7dc00da6831fde16d43e98c4ef5dda92031fc9643bd89a52f8694145` | P1 | 8 |
| C-025 | `warp_strider` | Enclave | Idle | pin P-11 | `warp_strider_idle.mp4` | `785b3422b6f20b107a55aa9880a166f500ddcd14d2263f91a3e2c23d2e21ead9` | P1 | 8 |
| C-026 | `warp_strider` | Enclave | Walk | pin P-11 | `warp_strider_walk.mp4` | `661dc34dac262b47bd1ea602f2f41e8c1e1635b413a30756c15007617425e5de` | P1 | 12 |
| C-027 | `warp_strider` | Enclave | Attack | pin P-11 | `warp_strider_attack.mp4` | `4db6fe176353c140519178321491c0c4547110a60e9cae47337bda8f456870e9` | P1 | 8 |
| C-028 | `razor_mantis` | Swarm | Idle | pin P-12 | `razor_mantis_idle.mp4` | `93d7a1eac36a9c8cb0cbf87d5637fb41d00c0de0f3d1d6392be329801759d8ac` | P1 | 8 |
| C-029 | `razor_mantis` | Swarm | Walk | pin P-12 | `razor_mantis_walk.mp4` | `45783d6e448103e65a4853e25cd641530eefbe45958bb9308fbac664d1a16973` | P1 | 12 |
| C-030 | `razor_mantis` | Swarm | Attack | pin P-12 | `razor_mantis_attack.mp4` | `345f3760e04ea38108fc4754fe11fd2258884e38f73548d366ca7d0e8e2ff1cc` | P1 | 8 |
| C-031 | `astral_vagrant` | Enclave | Idle | pin P-13 | `astral_vagrant_idle.mp4` | `ac3560ef9ac5758e79936ff58d25f10fb51cae6246b80b51bb87bfbb0c83c793` | P2 | 8 |
| C-032 | `astral_vagrant` | Enclave | Walk | pin P-13 | `astral_vagrant_walk.mp4` | `5f3a906302f012331213cbdcf1ab63c2159dfdec25c3008ea14671ff6508af59` | P2 | 12 |
| C-033 | `astral_vagrant` | Enclave | Attack | pin P-13 | `astral_vagrant_attack.mp4` | `e755c4af46bfa55b49c7af954670ae9a17113042f13da6bd9786d518ccb6c844` | P2 | 8 |
| C-034 | `prism_weaver` | Enclave | Idle | pin P-14 | `prism_weaver_idle.mp4` | `8dd3dda8113fb8a4f007af073b68ebbe927f5ecb9c904626903508efd3e8d29c` | P2 | 8 |
| C-035 | `prism_weaver` | Enclave | Walk | pin P-14 | `prism_weaver_walk.mp4` | `a99bab3a22ad66f21367e95378a8b9d9eac80972be88479c1031a35d98f4ea76` | P2 | 8 |
| C-036 | `prism_weaver` | Enclave | Attack | pin P-14 | `prism_weaver_attack.mp4` | `4af99701a2c824650480c8e4e2a04bbb1a03a0b85d95c5acb1a54f1ed1f6ad2b` | P2 | 8 |
| C-037 | `stealth_eye_orb` | Enclave | Idle | pin P-15 | `stealth_eye_orb_idle.mp4` | `7d4911beeb94217bd99892d283dee18b8dc7994f294542bfac4d45a45a8c84c0` | P2 | 8 |
| C-038 | `stealth_eye_orb` | Enclave | Walk | pin P-15 | `stealth_eye_orb_walk.mp4` | `af15adad70e84f833ba044366330c905f217d2096df032899a12077ae2957472` | P2 | 8 |
| C-039 | `phase_prism_saucer` | Enclave | Idle | pin P-16 | `phase_prism_saucer_idle.mp4` | `7204545247a2cab278aa3d9c9f143b445c66ce82445679e9eee80264f0bec1ba` | P2 | 8 |
| C-040 | `phase_prism_saucer` | Enclave | Walk | pin P-16 | `phase_prism_saucer_walk.mp4` | `f0526b3d112efd6b5982f5698b5207fca37e389cf48efc00e248221f2a8e8c72` | P2 | 8 |
| C-041 | `void_goliath` | Enclave | Idle | pin P-17 | `void_goliath_idle.mp4` | `a0d0e2667398f6b31c62a31360438ddba991d7e607b54f1739e5a75770c08952` | P2 | 8 |
| C-042 | `void_goliath` | Enclave | Walk | pin P-17 | `void_goliath_walk.mp4` | `53624001cc071a4cb00dda19562eb96969ca25d2e599f6b97f163adbd21c08e9` | P2 | 12 |
| C-043 | `void_goliath` | Enclave | Attack | pin P-17 | `void_goliath_attack.mp4` | `eb476d869d7309b1c68e509d41be582a2b73098759f062b494b8df5a365cde3f` | P2 | 8 |
| C-044 | `flying_saucer` | Enclave | Idle | pin P-18 | `flying_saucer_idle.mp4` | `0c6d20a723b1c89a7b286b9b2936f72c125f274c7d2fd52aedb86d3b82c85798` | P2 | 8 |
| C-045 | `flying_saucer` | Enclave | Walk | pin P-18 | `flying_saucer_walk.mp4` | `30cd3e38cdfd3bf18862a1bef0b69b3a8264c197409bd094e6828028cde53127` | P2 | 8 |
| C-046 | `flying_saucer` | Enclave | Attack | pin P-18 | `flying_saucer_attack.mp4` | `eae62c42f7db4bee867fddf14a28dfba1b810481de24a50a2a683c9a0e1c1db7` | P2 | 8 |
| C-047 | `prismatic_saucer` | Enclave | Idle | pin P-19 | `prismatic_saucer_idle.mp4` | `5e9355426b166a3634cc18b00d68aab8ce44079d03fd7ada3c2533a5950b0f73` | P2 | 8 |
| C-048 | `prismatic_saucer` | Enclave | Walk | pin P-19 | `prismatic_saucer_walk.mp4` | `325f1ac00a811fe1db13301a104d3d603aed5b4726271d27b09b2d2567dc80d3` | P2 | 8 |
| C-049 | `prismatic_saucer` | Enclave | Attack | pin P-19 | `prismatic_saucer_attack.mp4` | `f2065838152364313515806a197159cfcbd1332ae9696a191f84ae7a009adb67` | P2 | 8 |
| C-050 | `shadow_visitor` | Enclave | Idle | pin P-20 | `shadow_visitor_idle.mp4` | `8adc2e76721054bc7d9cf3eb64e60f87879df4cb5e00a24ea495b43009c0d900` | P2 | 8 |
| C-051 | `shadow_visitor` | Enclave | Walk | pin P-20 | `shadow_visitor_walk.mp4` | `a2436e17ea2b8f30d7c77842956ae1c617cc91098c1fd780ae0d8dcea670cf8f` | P2 | 12 |
| C-052 | `shadow_visitor` | Enclave | Attack | pin P-20 | `shadow_visitor_attack.mp4` | `963e5b42922b366451232dd951bc8fa8f6591f605b7241ce3e7a98dda51e4e18` | P2 | 8 |
| C-053 | `cerebral_elder` | Enclave | Idle | pin P-21 | `cerebral_elder_idle.mp4` | `a575618acd1ad7aea322147d2504bfe4f4ee9a4459d3036f9d240dfd41b8b8d2` | P2 | 8 |
| C-054 | `cerebral_elder` | Enclave | Walk | pin P-21 | `cerebral_elder_walk.mp4` | `7194d278e1adeb5d9fa8cb94f790a56db9c72c8746e752902bec8cbe646cfc19` | P2 | 12 |
| C-055 | `cerebral_elder` | Enclave | Attack | pin P-21 | `cerebral_elder_attack.mp4` | `109ea598525ea602c7234c1f831f6d81002c69bcb0b025b6c4fc9b8ec3f1d281` | P2 | 8 |
| C-056 | `tripod_annihilator` | Enclave | Idle | pin P-22 | `tripod_annihilator_idle.mp4` | `ae88dc0f7fde9c1b97a174e91a41873751c62433812b63546d858cee0853ffb8` | P2 | 8 |
| C-057 | `tripod_annihilator` | Enclave | Walk | pin P-22 | `tripod_annihilator_walk.mp4` | `819752adbeb30b9adb3611567f6143405937ac967292fef9dd9fae58861e48e8` | P2 | 12 |
| C-058 | `tripod_annihilator` | Enclave | Attack | pin P-22 | `tripod_annihilator_attack.mp4` | `ef9a35bf11d649564e0102d91714066bd10b606930b641caa4e207b34bb1f1e8` | P2 | 8 |
| C-059 | `volatile_tick` | Swarm | Idle | pin P-23 | `volatile_tick_idle.mp4` | `aabb0e544d5f8340e7ef7c713353d2e798f055eedbfb84e7c7945626e85edde1` | P2 | 8 |
| C-060 | `volatile_tick` | Swarm | Walk | pin P-23 | `volatile_tick_walk.mp4` | `a7e9dae681af42e4ef2f4faf83cac2c2ca86244bfd3a89e08d13a71f39c0c228` | P2 | 12 |
| C-061 | `volatile_tick` | Swarm | Attack | pin P-23 | `volatile_tick_attack.mp4` | `910a6397d79509accc38a1265e3bdaed2d892ee8f6d95791ec3b619fba8ef8cb` | P2 | 8 |
| C-062 | `thorn_viper` | Swarm | Idle | pin P-24 | `thorn_viper_idle.mp4` | `4631665b9b88f0041f966417e0048e42b011bd56402e1d340a8ff08a16e9f2cc` | P2 | 8 |
| C-063 | `thorn_viper` | Swarm | Walk | pin P-24 | `thorn_viper_walk.mp4` | `83134c93d16de46ca12a94f8a774aa876acd083d10890a2acf625162ccd67a05` | P2 | 12 |
| C-064 | `thorn_viper` | Swarm | Attack | pin P-24 | `thorn_viper_attack.mp4` | `0bd1d71a15b4a2c7ab9d91eceea5895ded682eb8176b7e270cb1732b86197e19` | P2 | 8 |
| C-065 | `mortar_stag` | Swarm | Idle | pin P-25 | `mortar_stag_idle.mp4` | `44e2b09ae6df357ea1eaa14c0f3f4adb03b55972df04320a3ce1ca7578e086b4` | P2 | 8 |
| C-066 | `mortar_stag` | Swarm | Walk | pin P-25 | `mortar_stag_walk.mp4` | `0356f5e3b7653458aa7d5e1d9c6cb6bc4424838744f61ab13ac573fddb4fd718` | P2 | 12 |
| C-067 | `mortar_stag` | Swarm | Attack | pin P-25 | `mortar_stag_attack.mp4` | `c60244a18c19fab57d0c541d5bbec746e00359c15d90453ea154f6bf6c77f4ff` | P2 | 8 |
| C-068 | `hive_matron` | Swarm | Idle | pin P-26 | `hive_matron_idle.mp4` | `6ae051b20bb221b918159c0837546023511cd630f273b4814e8f1c0e8545f9df` | P2 | 8 |
| C-069 | `hive_matron` | Swarm | Walk | pin P-26 | `hive_matron_walk.mp4` | `6542c3e23b86481bd275b81fad4a47f7e0545eedc212b46dcbc137782006f920` | P2 | 12 |
| C-070 | `hive_matron` | Swarm | Attack | pin P-26 | `hive_matron_attack.mp4` | `539b823544d04d01118a62ccf6534c06bd53ac43d7e78f55f540e7b6a0546063` | P2 | 8 |
| C-071 | `sonic_bat` | Swarm | Idle | pin P-27 | `sonic_bat_idle.mp4` | `270e543274b56eff2c757d9ecf607f14bc43b181fcc08da98d0b804af468a9ca` | P2 | 8 |
| C-072 | `sonic_bat` | Swarm | Walk | pin P-27 | `sonic_bat_walk.mp4` | `2a9180bb2d19b47643f331e6ebd8ae197939c12eebe0da265050e8be726e74d5` | P2 | 8 |
| C-073 | `sonic_bat` | Swarm | Attack | pin P-27 | `sonic_bat_attack.mp4` | `6f74ee5ec24f73a4246dc188c13d86d79a481be5cb8b6e0fc876a8feec591ecb` | P2 | 8 |
| C-074 | `sky_leviathan` | Swarm | Idle | pin P-28 | `sky_leviathan_idle.mp4` | `4a40ad9c8a923335e5f62364dc9866c2ec05cac52c21045232ce171578e2b4bd` | P2 | 8 |
| C-075 | `sky_leviathan` | Swarm | Walk | pin P-28 | `sky_leviathan_walk.mp4` | `90bc1412d2366a89c70539a70bca5f1aa713ceb0f83f5f0fd9826dc92bd24427` | P2 | 8 |
| C-076 | `sky_leviathan` | Swarm | Attack | pin P-28 | `sky_leviathan_attack.mp4` | `d3e1558cdc2a3b8fb5e869bf209442106db1951dcb9d24e7b91af2b0d7313c10` | P2 | 8 |
| C-077 | `mycelium_shaman` | Swarm | Idle | pin P-29 | `mycelium_shaman_idle.mp4` | `0d0d48846bc2ffc475b07922516e70ad292f5c26b160a11864525677b09714e3` | P2 | 8 |
| C-078 | `mycelium_shaman` | Swarm | Walk | pin P-29 | `mycelium_shaman_walk.mp4` | `25720c477ad7d79f69d53396340e1653fb133d6a794be4534ed9ab813f284460` | P2 | 12 |
| C-079 | `tongue_chameleon` | Swarm | Idle | pin P-30 | `tongue_chameleon_idle.mp4` | `aac025f26ea04496bf624a7c8365662d103fb9537f460e83a70faee5a584c923` | P2 | 8 |
| C-080 | `tongue_chameleon` | Swarm | Walk | pin P-30 | `tongue_chameleon_walk.mp4` | `c7b3e7dbf5614ed2370a3f4c82538a0dfa9f5ae5b17d2a2df4431fb93eabc25b` | P2 | 8 |
| C-081 | `stag_behemoth` | Swarm | Idle | pin P-31 | `stag_behemoth_idle.mp4` | `5743ea3634841a33654a15d21a810baf10f2458301d9f1695c29d7eaa8e06c3c` | P2 | 8 |
| C-082 | `stag_behemoth` | Swarm | Walk | pin P-31 | `stag_behemoth_walk.mp4` | `a934efb1b6ca7028aa18e82d012c2c8414e96cd9c76361269aeabe88f81f5ee2` | P2 | 12 |
| C-083 | `stag_behemoth` | Swarm | Attack | pin P-31 | `stag_behemoth_attack.mp4` | `db3fd21dc1a6f17ef95ae24efd2a69ba03262d263dd80be150d19ee798833a26` | P2 | 8 |
| C-084 | `cybernetics_conduit_dome` | Enclave | Idle | pin P-32 | `cybernetics_conduit_dome_idle.mp4` | `30c479ade66e7f6b25e0be00a88e69499442e69349148204d1ee54180b6340e3` | P3 | 8 |
| C-085 | `cybernetics_conduit_dome` | Enclave | Constructing | pin P-32 | `cybernetics_conduit_dome_constructing.mp4` | `6df741b5106223974d4a6dc15af7a827241e933b891ba4629929ed965c093fc3` | P3 | 8 |
| C-086 | `crystalline_forge_dome` | Enclave | Idle | pin P-33 | `crystalline_forge_dome_idle.mp4` | `3c8b5e36d6630eac70e5b164b0f9138de986a9aeb72e1e73b1b667de3719beea` | P3 | 8 |
| C-087 | `crystalline_forge_dome` | Enclave | Constructing | pin P-33 | `crystalline_forge_dome_constructing.mp4` | `3bb492035858ebad245492cfa3ec0106f62265c2c2de260761aad117e8a14ae7` | P3 | 8 |
| C-088 | `tesla_sentinel_dome` | Enclave | Idle | pin P-34 | `tesla_sentinel_dome_idle.mp4` | `77f6d582c10ee0fe5b2f8e39849ec9394909317d44d011cf19fbadadd552ac91` | P3 | 8 |
| C-089 | `tesla_sentinel_dome` | Enclave | Constructing | pin P-34 | `tesla_sentinel_dome_constructing.mp4` | `70e7d7da3c4670e1bfa7186b51878b5041b134086c2fae3bdc295d943d89be24` | P3 | 8 |
| C-090 | `harmonic_recharge_dome` | Enclave | Idle | pin P-35 | `harmonic_recharge_dome_idle.mp4` | `c188b27de92f7b73e6f6cd78690e4f9d96dea70ca97dc6f171015d5d0f9a9fa4` | P3 | 8 |
| C-091 | `harmonic_recharge_dome` | Enclave | Constructing | pin P-35 | `harmonic_recharge_dome_constructing.mp4` | `6c8f1d7962180648d33700d835bc9232ed98e3fc4711e5a39be6ba27bbe6d468` | P3 | 8 |
| C-092 | `templar_conclave_dome` | Enclave | Idle | pin P-36 | `templar_conclave_dome_idle.mp4` | `58be62df0f161e3808a3c08c3a5eacb57456530360fcefb47b5018687779c38b` | P3 | 8 |
| C-093 | `templar_conclave_dome` | Enclave | Constructing | pin P-36 | `templar_conclave_dome_constructing.mp4` | `c8e5174e346b83650abed4551caa416ec54c3ac0a560ae2dfa4261007d23c4d8` | P3 | 8 |
| C-094 | `robotic_foundry_dome` | Enclave | Idle | pin P-37 | `robotic_foundry_dome_idle.mp4` | `e4ca89ab7242d3b3df50f51537853d056079cb79494af79f9604d3a934e84941` | P3 | 8 |
| C-095 | `robotic_foundry_dome` | Enclave | Constructing | pin P-37 | `robotic_foundry_dome_constructing.mp4` | `7cc4824fc6eec703113d3c6ae537c4bf9bd69bdced87b3a74f37e644eeb6edc7` | P3 | 8 |
| C-096 | `stellar_portal_dome` | Enclave | Idle | pin P-38 | `stellar_portal_dome_idle.mp4` | `d968facf0196d996a8d397db8b07a79b7e082728c056dfff7bf7bc78d32b0603` | P3 | 8 |
| C-097 | `stellar_portal_dome` | Enclave | Constructing | pin P-38 | `stellar_portal_dome_constructing.mp4` | `6352f84ff8b58a61f909e27cd38b5157f70bffb49fc89b3b0b280ed9a1921030` | P3 | 8 |
| C-098 | `psionic_archives_dome` | Enclave | Idle | pin P-39 | `psionic_archives_dome_idle.mp4` | `72fd224a88647f66d57a694f9bb3a2dc70f1cab165debea493175399ce8144d3` | P3 | 8 |
| C-099 | `psionic_archives_dome` | Enclave | Constructing | pin P-39 | `psionic_archives_dome_constructing.mp4` | `f538e5ac475c86756136e29b9d1f31d5cbb84fe060396a97bc8957c0b84bdb9f` | P3 | 8 |
| C-100 | `void_sanctuary_dome` | Enclave | Idle | pin P-40 | `void_sanctuary_dome_idle.mp4` | `562107bf9ad6853022844a5580ff91579e79ece1b813d7014e45fb60d92442f7` | P3 | 8 |
| C-101 | `void_sanctuary_dome` | Enclave | Constructing | pin P-40 | `void_sanctuary_dome_constructing.mp4` | `d41653e971b23c3ad5894b7952b54fb5104ada6eec55be0af7104ec46b5a2336` | P3 | 8 |
| C-102 | `robotic_assembly_bay_dome` | Enclave | Idle | pin P-41 | `robotic_assembly_bay_dome_idle.mp4` | `996fdf824b8fd619feb205c3a645702d0090a0b741ed4a794b4c53dd50dd3d9d` | P3 | 8 |
| C-103 | `robotic_assembly_bay_dome` | Enclave | Constructing | pin P-41 | `robotic_assembly_bay_dome_constructing.mp4` | `1e640db70b9a936141f91146db963cce824811322b9a309dcddeaa70e4fb2af4` | P3 | 8 |
| C-104 | `celestial_beacon_dome` | Enclave | Idle | pin P-42 | `celestial_beacon_dome_idle.mp4` | `e9c86a02ed1ec4bf376a2c26953aff6a726a5b0795cb58c360f6b7412884d8e8` | P3 | 8 |
| C-105 | `celestial_beacon_dome` | Enclave | Constructing | pin P-42 | `celestial_beacon_dome_constructing.mp4` | `cfd5e7ee944a6888dbffea8b90fe9426018d0bff0b1595ee4a8d89ef903a16e0` | P3 | 8 |
| C-106 | `canopy_grove_dome` | Swarm | Idle | pin P-43 | `canopy_grove_dome_idle.mp4` | `ad872916504fd767056a57d0121d29f5949871eed201bfac5e378a3c131b0c6d` | P3 | 8 |
| C-107 | `canopy_grove_dome` | Swarm | Constructing | pin P-43 | `canopy_grove_dome_constructing.mp4` | `3a4e6623de42af14fe8179f61b0bcd66b344513f14d023a30e4cbdab6caf6c66` | P3 | 8 |
| C-108 | `primal_world_tree_dome` | Swarm | Idle | pin P-44 | `primal_world_tree_dome_idle.mp4` | `8e875a6eded34facd96502fd1562c8041d40bace662cd14dd8e7721a9ce7a891` | P3 | 8 |
| C-109 | `primal_world_tree_dome` | Swarm | Constructing | pin P-44 | `primal_world_tree_dome_constructing.mp4` | `bc9a574932c9530e1d407fae36700d61bb0b0b4295e8e21e2ba65014e5f0261f` | P3 | 8 |
| C-110 | `metamorphic_chamber_dome` | Swarm | Idle | pin P-45 | `metamorphic_chamber_dome_idle.mp4` | `efc597f5cd6841fbf28d9fce1a5d03d9c71285dbf949957cda12bd9b91dd9e41` | P3 | 8 |
| C-111 | `metamorphic_chamber_dome` | Swarm | Constructing | pin P-45 | `metamorphic_chamber_dome_constructing.mp4` | `34f9566838c0982fad4af543b035263e6c5a2811350ea8b8a25bc5f0785ead7e` | P3 | 8 |
| C-112 | `thorn_lasher_dome` | Swarm | Idle | pin P-46 | `thorn_lasher_dome_idle.mp4` | `9f2af92fc686bbc0ef453d12548cc575f0e90ec9057df33eb75ce7a91b9bee12` | P3 | 8 |
| C-113 | `thorn_lasher_dome` | Swarm | Constructing | pin P-46 | `thorn_lasher_dome_constructing.mp4` | `b5f8b6c7f60cd7bce74cee1c9057732bc2906316df0858fe396cbfd40344be8f` | P3 | 8 |
| C-114 | `spore_spire_dome` | Swarm | Idle | pin P-47 | `spore_spire_dome_idle.mp4` | `38807e44e141b944c6b1f25d884faf1d4f822687a1b272bf1a9c24c0cb5774e4` | P3 | 8 |
| C-115 | `spore_spire_dome` | Swarm | Constructing | pin P-47 | `spore_spire_dome_constructing.mp4` | `ede9c4abfde7e606dd2b79d17dc5bea20a3d3af3c2168493d2101f58c0e543be` | P3 | 8 |
| C-116 | `carapace_mound_dome` | Swarm | Idle | pin P-48 | `carapace_mound_dome_idle.mp4` | `a087fea1b77b4c82148b17d3bc25ce7c50e8e1e8abef63117698f26ab0e90ace` | P3 | 8 |
| C-117 | `carapace_mound_dome` | Swarm | Constructing | pin P-48 | `carapace_mound_dome_constructing.mp4` | `5563c8442af3644ac366895bdedd7ce4e10204b949336a51aeaaed1fccaa1058` | P3 | 8 |
| C-118 | `caustic_nursery_dome` | Swarm | Idle | pin P-49 | `caustic_nursery_dome_idle.mp4` | `1aa2505a734e0f3b2a12832c88b369624d61f53dba24771416483871a265fe45` | P3 | 8 |
| C-119 | `caustic_nursery_dome` | Swarm | Constructing | pin P-49 | `caustic_nursery_dome_constructing.mp4` | `c8a5461e4208edee46f6dd6895ee528a8eaf6c16881185d2948bf2d4f876e063` | P3 | 8 |
| C-120 | `spine_den_dome` | Swarm | Idle | pin P-50 | `spine_den_dome_idle.mp4` | `9f0390523ec459cc2ca4881113dc0406a2c6d3a7e1e576171694bd7bb87a544e` | P3 | 8 |
| C-121 | `spine_den_dome` | Swarm | Constructing | pin P-50 | `spine_den_dome_constructing.mp4` | `335f61f201c77e76aefbc1dcea15b2cef03f09a7a2018853c47277005f93e66a` | P3 | 8 |
| C-122 | `burrow_spire_dome` | Swarm | Idle | pin P-51 | `burrow_spire_dome_idle.mp4` | `4fb79c4a65161fcec2e03de7deb4dcffdaad7bd06766bc81c298090a3f145601` | P3 | 8 |
| C-123 | `burrow_spire_dome` | Swarm | Constructing | pin P-51 | `burrow_spire_dome_constructing.mp4` | `a959b043518545c1fc3daac180d2ad923de85142fcbe31d78933f6a1f5e11249` | P3 | 8 |
| C-124 | `chitin_spire_dome` | Swarm | Idle | pin P-52 | `chitin_spire_dome_idle.mp4` | `6205ae34b90342f38ed3dcd71453935d25ebc091f52c3b75f2be4a8db09c1e1a` | P3 | 8 |
| C-125 | `chitin_spire_dome` | Swarm | Constructing | pin P-52 | `chitin_spire_dome_constructing.mp4` | `e451a974073e309c896276eb989d8a8bd1a4ff7b97a8b9fc091333d765a5e937` | P3 | 8 |
| C-126 | `apex_spire_dome` | Swarm | Idle | pin P-53 | `apex_spire_dome_idle.mp4` | `45c42ed13545e4eb16efcd2a614daaae0f5bdbb432b90cae01f3c7bcd6011634` | P3 | 8 |
| C-127 | `apex_spire_dome` | Swarm | Constructing | pin P-53 | `apex_spire_dome_constructing.mp4` | `73a2c46c0a6163afd587128e18ff6133a1d39540d8230892919ba211d221c965` | P3 | 8 |
| C-128 | `infestation_nursery_dome` | Swarm | Idle | pin P-54 | `infestation_nursery_dome_idle.mp4` | `17149f49e32eb6fe93422d3de560c76e8e0b47058eb059c8ed9a24773cacfbf1` | P3 | 8 |
| C-129 | `infestation_nursery_dome` | Swarm | Constructing | pin P-54 | `infestation_nursery_dome_constructing.mp4` | `2a16b48989693740652374ba623af4f6b72fa56bc39be318eff61af809244c2c` | P3 | 8 |
| C-130 | `subterranean_network_dome` | Swarm | Idle | pin P-55 | `subterranean_network_dome_idle.mp4` | `fe73ff624eb993a9611c3e2970c38fd9381871cc4057b8883ab87aade8d03654` | P3 | 8 |
| C-131 | `subterranean_network_dome` | Swarm | Constructing | pin P-55 | `subterranean_network_dome_constructing.mp4` | `2467d198949c2d3aeb3475be21c155878a6e036040d463593cefd0fb0e88c7e6` | P3 | 8 |
| C-132 | `behemoth_den_dome` | Swarm | Idle | pin P-56 | `behemoth_den_dome_idle.mp4` | `ff5b208320429e39def54a461eef1d1bbf147984053ebd6263cb7043f3d11f3c` | P3 | 8 |
| C-133 | `behemoth_den_dome` | Swarm | Constructing | pin P-56 | `behemoth_den_dome_constructing.mp4` | `501af6a9041cdf8cdea57c004c9f310c92b756bcb2c9fea6be7551dfd3897d0f` | P3 | 8 |

### 5.1 How each kind of clip should look

These add to batch 1 §5, criterion 6 ("the action is right, and reads small"). All of them keep criteria 1 to 5:
real, one subject, the same object as its pin, a static camera with at most 1.5 % growth, and a plain backdrop.

- **Idle (every identity):** the subject holds its pose as the text says. Units do not turn, nod, sway or bob. Only
  the named lights glow. Structures are completely still, and only small ambient effects move (glow, vapour, small
  lights).
- **Walk, ground units (walker, infantry, creature):** the legs clearly lift and step in turn through the whole clip,
  as if on a treadmill. The body keeps its place, size and three-quarter facing, and never travels or turns toward the
  camera. A serpent's coils ripple in place. These are the hardest clips of the batch: seven Walks of the mech and ten
  of the scorpion were rejected before one passed.
- **Walk, aircraft and flyers:** flight in place, as if held in a wind tunnel. Aircraft show light trails streaming
  toward the upper left; winged flyers show wings rippling or beating evenly. Nothing travels or turns, and nothing
  touches a ground.
- **Attack:** the strike or shot goes toward the lower right (a lobbed bile glob goes up and out at the upper right),
  and the subject returns to the pin's pose by the last frame. The clip is pinned at its end to the pin.
- **Cast (the two workers):** a steady loop. The drone holds a thin green extraction beam toward a point just outside
  the frame. The ant works its mandibles in an even rhythm. Body and legs hold still.
- **Constructing (structures):** the finished building keeps its shape, size and place while holographic scaffolding
  and seam sparks play over it and fade, and the last frame matches the pin.

**Loop treatment the baker will apply** (`media_style.ron`, `loops`): Idle takes the default (both ends pinned, a
scale lock, a 2-frame cross-fade). Ground Walks take no scale lock and no cross-fade, so their raw frames must loop on
their own. Flight Walks take no scale lock with a 2-frame cross-fade. Attacks are held to their pinned end.
Constructing is pinned at both ends with no repair. Judge your attempts with that in mind; `asset_baker loop-check
--unit <slug> --state <state> --clip <file> --pin <pin>` measures it offline and for free (batch 1 §5, criterion 7).

---

## 6. Batching guidance

### 6.1 Attempt caps

| Request | Attempts |
|---|---|
| A pin (§4.2) | up to 6 image attempts, then up to 4 Veo seeds |
| A clip, by default | up to **8** |
| A ground Walk (kinds walker, infantry, creature; the "Attempts" column says 12) | up to **12** |

Stop at the first attempt that passes. The caps exist to keep the history readable, not to save money. Record every
attempt (batch 1 §4.3), refused and filtered requests included.

### 6.2 Throughput

- One request per clip, one sample per request (batch 1 §2). You may run several requests at once.
- Commit per identity, or per clip folder, as you go (batch 1 §4.2), so that a stopped session loses nothing. A pin
  is its own commit, before its clips.
- If the service limits you by quota, stop, record the refusal as a `failed` attempt, and resume later in the same
  order.

### 6.3 When an identity is stuck

1. **The Idle fails on its pin** for all 8 attempts, for the same reason each time (for example the pose drifts, a
   part nods, the backdrop changes): the pin is probably the cause. Make **one** new pin (§4.2) and generate the Idle
   on it, with up to 8 more attempts. Hand in both pins and say which one the clips use. All states of an identity
   must start on the same pin.
2. **A later state fails** on a pin whose Idle passed: do not change the pin, because a new pin would withdraw the
   accepted Idle. Hand in the best attempt as `best_effort` (batch 1 §5) and move on.
3. **A wording problem.** After 6 failed attempts of one clip that fail for the same reason, you may try **one**
   variant of the prompt: a short added clause that names the fault ("its tail stays still", "the backdrop stays
   unchanged"). Record the exact text sent and its SHA-256, as batch 1 §3.2 allowed for the mech. Never remove the
   camera, loop or backdrop clauses. The orchestrator moves an accepted variant into the catalog.
4. **A policy or quality block** (a filtered prompt, refused content, a model that will not draw the subject): stop
   that identity, record it in `notes`, and go on with the next one. Do not change the design to get past a filter.
5. **Never** hand in a clip or picture that fails criteria 1 to 5 of batch 1 §5 or 1 to 3 of §4.4, not even as
   `best_effort`.

---

## 7. Hand-in format

Batch 1 §4 applies to clips unchanged: one folder per clip, `handin.json` per folder, only the proposed attempts
committed (the best and up to two runners-up), one commit per folder, unsigned, no force-push. For batch 2, the folder
of a clip is `docs/media/veo-handin/<slug>/<state>/` and of a polish clip
`docs/media/veo-handin/polish/<slug>/<state>/`. Put the request's ID (`C-001`, `PC-01`, ...) in `notes`.

**Pins** get a folder of their own, next to their identity's clip folders:

```text
docs/media/veo-handin/<slug>/pin/
  handin.json                    # required, below
  <slug>_idle.png                # the proposed pin, 1280x720
  <slug>_idle.original.<ext>     # only if an image model's output was scaled and cropped (4.3)
  <operation-stem>.mp4           # only for a Veo seed (4.2): the seed clip the pin is frame 0 of
```

```json
{
  "format_version": 1,
  "slug": "warp_strider",
  "state": "pin",
  "request_id": "P-11",
  "generator": { "environment": "...", "agent": "...", "cost_to_this_project_usd": 0 },
  "attempts": [
    {
      "attempt_id": "img-01",
      "method": "image_model | veo_seed",
      "date_utc": "2026-11-29T10:15:00Z",
      "model": "gemini-3.1-flash-image",
      "prompt": "the exact text sent (Appendix A for an image, the Idle clip prompt for a seed)",
      "prompt_sha256": "lowercase hex SHA-256 of the UTF-8 prompt",
      "negative_prompt": "the exact negative text sent, or null",
      "parameters": { "aspect_ratio": "16:9", "seed": 7 },
      "operation": "the Veo operation name for a seed, else null",
      "original_file_sha256": "SHA-256 of the file the service returned (the .mp4 for a seed)",
      "original_size": "1344x768",
      "transform": "null, or the exact scale-and-crop command (4.3), or the frame-0 extraction command for a seed",
      "pin_sha256": "SHA-256 of <slug>_idle.png, or null if this attempt gave no pin",
      "file_committed": true,
      "verdict": "proposed | runner_up | rejected | best_effort | failed",
      "reason": "one line against the criteria of 4.4"
    }
  ],
  "notes": "anything the reviewer should know"
}
```

In every clip's `handin.json`, `start_image_sha256` and `last_frame_sha256` are the SHA-256 of the pin the clip
started on. That is how the orchestrator ties a clip to its pin.

---

## 8. Polish pass (priority P4)

The owner's answers to [Q0131](../questions/closed/0131-carrier-media-light-shafts.md) and
[Q0133](../questions/closed/0133-brood-lord-media-light-shafts.md) accepted four identities' flaws as a temporary
exception and deferred a polish pass. That pass is now requested, after P1 to P3. Its prompts are the catalog texts the
shipped clips were made with, unchanged; the dry run for these four identities, against an empty install folder,
planned exactly these clips.

| Identity | What is wrong now ([carrier](../evidence/veo/2026-11-26-batch-carrier.md) and [broodlings](../evidence/veo/2026-11-28-batch-broodlings.md) evidence) | What is requested |
|---|---|---|
| `mothership_carrier` | Its pin and clips show a soft dark shadow to the lower left on a slightly graded backdrop | A new pin, then Idle, Walk and Attack on it |
| `saucer_interceptor` | Its pin and all three clips show faint diagonal light shafts at the upper right; its Idle's worst loop step and its Walk's trails were accepted below the bar | A new pin, then Idle, Walk and Attack on it |
| `spore_matriarch` | Its pin's left wing tip touches the frame edge, with faint shafts at the top; its Idle and Walk beat their wings (+17.65 % growth) | A new pin, then Idle, Walk and Attack on it |
| `brood_mite` | Its Idle nods its head slightly; its Walk's worst loop step is just under the bar. Its pin and Attack are clean | Idle and Walk on the **current** pin |

**All or nothing per identity.** A new pin withdraws every installed clip of its identity, so a polish identity is
installed only when its new pin and all of its clips pass. Otherwise the shipped clips stay. A new pin must be
free of light shafts, shadow and edge contact: that was the defect. The negative prompts already carry these
identities' extra terms (light shafts for the saucers and the Brood Lord analogue, "flapping wings" for the Brood Lord
analogue, "head turning, nodding" for the Broodling).

| ID | Identity | State | Start and end picture | Install name | `prompt_sha256` | Attempts |
|---|---|---|---|---|---|---|
| PP-1 | `mothership_carrier` | new pin | text: Appendix C | `mothership_carrier_idle.png` (replaces `106e64bb…`) | image prompt (Appendix C) | 6 + 4 |
| PP-2 | `saucer_interceptor` | new pin | text: Appendix C | `saucer_interceptor_idle.png` (replaces `b303d4b9…`) | image prompt (Appendix C) | 6 + 4 |
| PP-3 | `spore_matriarch` | new pin | text: Appendix C | `spore_matriarch_idle.png` (replaces `473270ff…`) | image prompt (Appendix C) | 6 + 4 |
| PC-01 | `mothership_carrier` | Idle | PP-1 | `mothership_carrier_idle.mp4` | `63ab2d358eb28b43b3f37b333fa9c74c29e6a07257017657743dc9699d7844e1` | 8 |
| PC-02 | `mothership_carrier` | Walk | PP-1 | `mothership_carrier_walk.mp4` | `b861b18c946bb219dbee820b40c26f38a344a4933526b39dab3350fb1e69133d` | 8 |
| PC-03 | `mothership_carrier` | Attack | PP-1 | `mothership_carrier_attack.mp4` | `12fff19026767f61999ebb04eac2df930a5d163c5273c47b90d1e045a082ce5a` | 8 |
| PC-04 | `saucer_interceptor` | Idle | PP-2 | `saucer_interceptor_idle.mp4` | `9eb5b0a642d67a8e54eb43cfa426ffa30bceb73cd8458dd5e318efbabab17dc7` | 8 |
| PC-05 | `saucer_interceptor` | Walk | PP-2 | `saucer_interceptor_walk.mp4` | `afa22c7dcf4b73e4f18d8f61f905048120c1391453f63801b73e140ad6f5305f` | 8 |
| PC-06 | `saucer_interceptor` | Attack | PP-2 | `saucer_interceptor_attack.mp4` | `633d681dd3ecce17458d856d4a952e1bbe479e8220dd126150c892493cea11d1` | 8 |
| PC-07 | `spore_matriarch` | Idle | PP-3 | `spore_matriarch_idle.mp4` | `cc38a4c6c13b94cc23fab7e000696e83fe9391a552079754ef11ce7b0e352fe5` | 8 |
| PC-08 | `spore_matriarch` | Walk | PP-3 | `spore_matriarch_walk.mp4` | `e61b3c2b178442ca328fafe6f42983539cf9e9f82f57adec570e3e4f689a87a0` | 8 |
| PC-09 | `spore_matriarch` | Attack | PP-3 | `spore_matriarch_attack.mp4` | `860d7f29df1915023065cecef7feb2352cce1adb55d972fdbf10177d0511c788` | 8 |
| PC-10 | `brood_mite` | Idle | the current `brood_mite_idle.png` (`46ce66af…`) | `brood_mite_idle.mp4` | `6527e812b4417b934dc1902b448b8e658263968ddafe40bb6ad5a14680bc8684` | 8 |
| PC-11 | `brood_mite` | Walk | the current `brood_mite_idle.png` (`46ce66af…`) | `brood_mite_walk.mp4` | `a693e4e7b7ab8879635c840e306466ab7dbbcba898c75f587681ddf4add1c3df` | 12 |

The image prompts of the three new pins are in Appendix C, and every polish clip's prompt and negative prompt in
Appendix D.

---

## 9. What happens here after hand-in

Batch 1 §6 applies: check the SHA-256s and `ffprobe`, record provenance, review with contact sheets and
`loop-check`, install, bake, add to `assets/media/required_set.ron` as `Expansion`, run the strict audit and the tests,
and write a batch evidence file. Batch 2 adds:

1. **Recording an outside generation (the install blocker).** `install-clip` installs only a clip whose SHA-256 has a
   `downloaded` line in `docs/evidence/veo/ledger.jsonl`, and a baked atlas's provenance origin is only `Veo` or
   `LegacyVeo`. Before installing any clip of this batch, the orchestrator adds an "external generation" ledger event
   and provenance origin to `asset_baker` (a small change under its own plan note). It then writes the ledger entries
   from your `handin.json` files. **You need not do anything about this.** Keep `handin.json` complete; it is the only
   record the ledger entries come from.
2. **Pins first.** An accepted pin moves to `assets/ai_keyframes/<slug>_idle.png` before any of its clips are
   reviewed. The orchestrator then reruns the free dry run, which must show the pin as every clip's start and end, and
   checks each clip's `start_image_sha256` against it. An image-model pin is recorded in the batch evidence with its
   model id and prompt, as the effect textures record theirs.
3. **Identities unlock one at a time.** An identity's atlas is baked from all of its published states, so it is
   shown in the game once every one of its clips is accepted: Idle, Walk and Attack (and Cast for a worker) for a
   unit, Idle and Constructing for a structure.
4. **Tests.** Besides batch 1 §6 step 6: `prompt_tests.rs` (the golden list of unit prompt hashes,
   `tests/fixtures/unit_prompts_golden.txt`, already holds this batch's texts)
   and the catalog loaders' `runtime_catalog_tests.rs` (in `sim_core` and `asset_baker`).

---

## 10. Decisions and what is left out

- **Prompts are data and were vetted against the evidence.** Every identity's texts are in the catalog
  (`units.ron`, `structures.ron`) and every unit's per-state wording in `media_style.ron` (`actions.overrides`), with
  comments on why. They avoid what made earlier clips fail: floors, dust and ground ("over terrain", "uneven ground"),
  scenery (clouds, sky, breeze), light shafts (no "hovering", "high above" or light from above; flyers carry the
  Carrier's negative terms), turning parts (rings, prongs, radar, sensor heads), camera moves, colour change and
  see-through bodies. They follow the house patterns that passed: the Carrier's for aircraft, the Brood Lord
  analogue's for winged creatures, the scorpion's and the Broodling's for ground creatures, and the golem's and the
  mech's for walkers.
- **Structures keep the house action texts.** The baker's tests pin every structure to the `building_dome` Idle and
  Constructing texts (`actions_every_structure_uses_the_building_dome_texts`). So the Swarm's living buildings are
  also built under "holographic wireframe scaffolding ... welding sparks". A grown, organic Constructing look for the
  Swarm would need a structure override, which the baker does not allow. It is deferred, and noted here so it can be
  brought back. Each structure's look is carried by its identity text, and every structure takes the negative terms
  "floor, ground plane, cast shadow, horizon".
- **Tests that needed an unauthored identity.** Until this batch, the shipped catalog held structures without
  prompts, and the baker's tests of the display-name fallback and of its refusal picked one of them. Every identity
  is authored now, so those tests (`prompt_tests.rs`, `veo_cli_tests.rs`) empty one structure's prompts in a
  temporary copy of the data (`tests/common/unauthored.rs`) instead. The shipped data is never written, and what the
  tests check is unchanged. The golden list of unit prompt hashes holds the 69 new unit texts.
- **No mode clips.** No identity of this batch has a catalog mode (only `railgun_crawler` and `burrow_scorpion`
  have one, and both have their mode media), so no enter, leave or mode-state clip is requested.
- **`psi_grey` and `rhino_beetle`** keep their legacy atlases without provenance. They have installed clips, so the
  dry run does not plan them, and they are not requested. Regenerating them with provenance would be a separate
  request.
- **Legacy square JPEGs removed.** `flying_saucer_idle.jpg` and `tesla_sentinel_dome_idle.jpg` cannot pin a loop
  (§4.1). With them in place, `validate-prompts` refused both identities' Idles.

---

## Appendix A: image prompts of the pins

#### P-01 `grav_harvester`

```text
Levitation Drone: a single small silver alien worker drone, a rounded teardrop body with one large cyan crystal eye at its front, two short golden grippers and a soft cyan glow under it, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole drone in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-02 `nectar_worker`

```text
Forager Ant: a single large worker ant of iridescent dark green chitin, a big head with broad mandibles, two short antennae with amber tips, six legs, standing still, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-03 `citadel_nexus_dome`

```text
Citadel Nexus Dome: a single large golden alien pyramid hub on a broad octagonal base, curved gold plates with violet seams, a huge cyan crystal in its apex, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and small violet lights flicker along the seams. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-04 `ancient_tree_dome`

```text
Ancient Tree Dome: a single large living hive mound like a squat hollow tree stump of ridged bark and dark brown chitin, amber egg sacs around its wide top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The egg sacs glow steadily and thin amber vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-05 `psi_pylon_dome`

```text
Psi Pylon Dome: a single small alien power pylon, one large upright cyan crystal shard held in a squat round golden base by four short curved golden prongs, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and faint cyan motes drift up from it. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-06 `amber_pollen_dome`

```text
Amber Spore Balloon: a single huge gas-sac creature, a round translucent amber balloon body with glowing veins, a small dark chitin head plate at its front and a fringe of short tentacles hanging below it, seen from above at a three-quarter angle, head toward the lower right, the whole creature in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-07 `rift_siphon_dome`

```text
Rift Siphon Dome: a single squat golden alien extractor dome capping a gas vent, curved gold plates around a violet opening on its top, small cyan crystals, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The opening glows steadily and a thin wisp of green vapour rises from it. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-08 `spore_vent_dome`

```text
Spore Vent Dome: a single squat living extractor capping a gas vent, a bulbous funnel of dark brown chitin and bark with a wide green mouth, amber pores, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. A thin wisp of green vapour rises from the mouth and the pores glow steadily. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-09 `warp_gate_dome`

```text
Warp Gate Dome: a single golden alien gateway, a thick round golden arch on a low curved base, a sheet of blue-violet energy filling the arch, a cyan crystal on each side, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The energy in the arch glows steadily and shimmers faintly. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-10 `spawning_hollow_dome`

```text
Spawning Hollow Dome: a single living nest, a low round basin of curved bark ribs and brown chitin holding a pool of glowing amber fluid, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The fluid glows steadily and small bubbles rise slowly in it. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-11 `warp_strider`

```text
Phase Tripod: a single sleek alien three-legged walker, a compact silver-and-violet armoured body on three long jointed legs, a short cannon under its front, a cyan eye, standing still, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-12 `razor_mantis`

```text
Razor Mantis: a single small lean predatory mantis of emerald green chitin, two long serrated scythe forelegs folded in front, four thin legs, a narrow head with amber eyes, crouched, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-13 `astral_vagrant`

```text
Astral Projecting Grey: a single slender grey-skinned alien warrior with a large bald head and big violet eyes, silver armour with violet trim, a curved violet glaive held low, standing still, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-14 `prism_weaver`

```text
Force-Matrix Grey: a single small alien support drone, a smooth silver sphere with one large cyan eye inside two thin fixed golden rings set with small violet crystals, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole drone in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-15 `stealth_eye_orb`

```text
Stealth Eye Orb: a single small alien scout probe, a smooth dark silver oval body with one large glowing cyan lens at its front and two short fixed fins, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole probe in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-16 `phase_prism_saucer`

```text
Phase Transporter: a single alien transport craft, a long faceted violet crystal hull set in a curved golden frame, two fixed golden side pods and a glowing cyan core inside the crystal, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole craft in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-17 `void_goliath`

```text
Hardened Shield Walker: a single heavy alien four-legged walker, a broad silver-and-gold armoured body on four thick jointed legs, two long forward cannons with blue muzzles, standing still, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-18 `flying_saucer`

```text
Roswell Flying Saucer: a single sleek silver saucer fighter, a thin flat disc with a small clear cockpit dome, fixed violet lights around its rim and a violet emitter lens at its front edge, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole saucer in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-19 `prismatic_saucer`

```text
Prismatic Saucer: a single alien warship, a long flat gold-and-silver arrowhead hull with three fixed curved prongs at its front around a glowing white-violet prism core, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole warship in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-20 `shadow_visitor`

```text
Cloaked Abductor: a single tall lean grey-skinned alien assassin in close dark violet armour and a hood, two green eyes under the hood, a long curved green crystal scythe held low, standing still, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-21 `cerebral_elder`

```text
Mind-Storm Elder: a single ancient grey-skinned alien elder with a huge bald head and glowing violet eyes, in long gold-and-violet robes, seated cross-legged on a small flat golden disc, its hands resting on its knees, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-22 `tripod_annihilator`

```text
Thermal Tripod: a single tall alien war walker, a compact gold-and-silver body with an orange lens on each side on three very long thin legs, two heat lances under it, standing still, seen from above at a three-quarter angle, front toward the lower right, whole from body to feet and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-23 `volatile_tick`

```text
Acid-Burst Beetle: a single small round tick-like beetle with a swollen translucent bright green acid sac on its back, dark brown chitin plates, six short legs, crouched low, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-24 `thorn_viper`

```text
Spine-Spitter Cobra: a single serpent creature rearing upright, a coiled body of dark green scales and brown chitin plates, a wide hood of bone spines, two small clawed arms, amber eyes, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-25 `mortar_stag`

```text
Bile-Artillery Beetle: a single large stag beetle of dark brown chitin on long legs, two curved horns at its front, a tall curved tube cannon on its back glowing orange at its mouth, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-26 `hive_matron`

```text
Hive Matron: a single tall regal swarm creature on six thin legs, an upright dark green chitin body, a crowned head, two long talon arms folded in front, amber sacs on its back, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-27 `sonic_bat`

```text
Glaive Wasp: a single winged predator wasp of dark green chitin, two pairs of long translucent amber-veined wings spread wide, a long segmented tail ending in a hooked stinger, glowing amber eyes, seen from above at a three-quarter angle, head toward the lower right, the whole wasp in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-28 `sky_leviathan`

```text
Sky Leviathan: a single heavy armoured flying beast shaped like a squid, a bulky body of dark green and brown chitin plates, a crown of short thick tentacles trailing behind it, glowing amber spore vents along its sides, seen from above at a three-quarter angle, head toward the lower right, the whole beast in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-29 `mycelium_shaman`

```text
Mycelium Shaman: a single bulbous fungal creature, a round swollen body of mottled brown and green skin dotted with amber spore sacs, small dark eyes at its front, stubby legs, crouched low, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-30 `tongue_chameleon`

```text
Tongue Chameleon: a single flying serpent creature of iridescent green scales, two narrow membrane wings spread wide, a long curled tail, a chameleon-like head with bulging amber eyes, its long tongue rolled in its mouth, seen from above at a three-quarter angle, head toward the lower right, the whole creature in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-31 `stag_behemoth`

```text
Armored Stag Behemoth: a single enormous four-legged beast of thick dark brown chitin plates glowing amber between them, a low head with two huge curved scythe horns, standing still, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-32 `cybernetics_conduit_dome`

```text
Cybernetics Conduit Dome: a single golden alien research core, a rounded hexagonal golden block, a large cyan crystal sphere in its front, thick conduits arching over it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal sphere glows steadily and small lights flicker along the conduits. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-33 `crystalline_forge_dome`

```text
Crystalline Forge Dome: a single low wide golden alien forge dome of curved gold plates, three short cyan crystal spikes on top, orange heat vents at its base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystals glow steadily and thin vapour rises gently from the vents. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-34 `tesla_sentinel_dome`

```text
Tesla Sentinel Dome: a single small alien defence turret, a violet energy orb held in a cradle of four curved golden claws on a squat round golden base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The orb glows steadily and tiny violet sparks crackle on its surface. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-35 `harmonic_recharge_dome`

```text
Harmonic Recharge Dome: a single small golden alien battery, a rounded golden drum ringed with cyan crystal panels, a shallow bowl of pale blue light on top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The panels and the bowl glow steadily and small lights flicker. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-36 `templar_conclave_dome`

```text
Templar Conclave Dome: a single elegant golden alien council hall, round and tiered, violet windows, three short golden spires around a violet crystal on top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and soft violet lights flicker in the windows. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-37 `robotic_foundry_dome`

```text
Robotic Foundry Dome: a single heavy golden alien robotics factory, a broad squat block of gold and silver plates, a large round sealed hatch in front, cyan crystals, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystals glow steadily and small lights flicker around the hatch. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-38 `stellar_portal_dome`

```text
Stellar Portal Dome: a single large golden alien stargate, a wide flat golden ring standing upright on a low curved base, a veil of deep blue energy filling the ring, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The energy veil glows steadily and shimmers faintly. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-39 `psionic_archives_dome`

```text
Psionic Archives Dome: a single golden alien archive temple, a stepped round tower with violet glass panels, a violet crystal on top, cyan crystals at its base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and soft violet light flickers behind the glass. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-40 `void_sanctuary_dome`

```text
Void Sanctuary Dome: a single dark alien shrine, a low ring of tall pointed black-and-silver stone blades around a dark violet crystal orb fixed at its centre, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The orb glows steadily and faint violet mist curls gently around it. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-41 `robotic_assembly_bay_dome`

```text
Robotic Assembly Bay Dome: a single low wide golden alien engineering bay with two fixed curved crane arms folded over its roof and a cyan crystal panel on its front, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The panel glows steadily and small cyan lights flicker. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-42 `celestial_beacon_dome`

```text
Celestial Beacon Dome: a single golden alien beacon, a broad round base with three curved golden arms rising to hold a large white-blue star crystal between their tips, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and tiny sparks of light drift around it. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-43 `canopy_grove_dome`

```text
Canopy Grove Dome: a single large living hive mound of ridged bark and brown chitin under a low spreading canopy of dark green leathery leaf plates hung with glowing amber pods, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pods glow steadily and thin amber vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-44 `primal_world_tree_dome`

```text
Primal World Tree Dome: a single huge gnarled living tree hive, a thick twisted trunk of bark and chitin under a broad dome of dark green leaves with amber pods, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pods glow steadily and thin amber vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-45 `metamorphic_chamber_dome`

```text
Metamorphic Chamber Dome: a single living gestation organ, a round swollen pod of dark green hide in brown chitin ribs, amber veins over it, a slit on its top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The veins and the slit glow steadily and thin vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-46 `thorn_lasher_dome`

```text
Thorn Lasher Dome: a single living defence growth, a low mound of dark brown chitin with a thick spiked tentacle coiled on top, a long bone spike tip, amber eyes, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The eyes glow steadily and the tentacle stays coiled and still. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-47 `spore_spire_dome`

```text
Spore Spire Dome: a single living anti-air growth, a short thick stalk of dark green chitin on a low round base, topped by a swollen bulb ringed with amber pores, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pores glow steadily and faint amber spores drift up gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-48 `carapace_mound_dome`

```text
Carapace Mound Dome: a single low armoured burrow mound of overlapping thick brown carapace plates like a beetle shell, a dark round tunnel mouth at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The tunnel mouth glows steadily and thin vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-49 `caustic_nursery_dome`

```text
Caustic Nursery Dome: a single living nursery, a cluster of round translucent bright green acid sacs nested in curved dark brown chitin ribs, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The acid sacs glow steadily and small bubbles drift inside them. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-50 `spine_den_dome`

```text
Spine Den Dome: a single living den, a hunched dome of dark green scaled hide bristling with long bone spines along its back, a dark arched opening at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The opening glows steadily and thin vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-51 `burrow_spire_dome`

```text
Burrow Spire Dome: a single living den, a low spiral shell of dark brown chitin coiled like a snail shell, jagged bone spikes along its ridge and amber light in its opening, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The opening glows steadily and thin vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-52 `chitin_spire_dome`

```text
Chitin Spire Dome: a single slender living spire of twisted dark green and brown chitin, ridged like a horn and curving up to a point, glowing amber pores along it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pores glow steadily and thin amber vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-53 `apex_spire_dome`

```text
Apex Spire Dome: a single tall twisted living spire of dark chitin with three curving horn branches at its top and large glowing amber pods along it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pods glow steadily and thin amber vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-54 `infestation_nursery_dome`

```text
Infestation Nursery Dome: a single living nursery, a wide round fleshy mound, thick chitin lips around a green opening on top, small spore sacs on its sides, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The opening glows steadily and thin green vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-55 `subterranean_network_dome`

```text
Subterranean Network Dome: a single living tunnel hub, a large hunched mound of dark brown chitin with a huge round toothed maw at its front, held open and glowing amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The maw glows steadily and thin vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### P-56 `behemoth_den_dome`

```text
Behemoth Den Dome: a single large living cavern mound of massive brown chitin plates, two huge curved tusks framing a dark cave mouth at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The cave mouth glows steadily and thin vapour rises gently. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```


## Appendix B: clip prompts and negative prompts, by identity

### `grav_harvester` (Levitation Drone, Enclave, aircraft)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, beam of light from above, volumetric light, haze
```

**C-001 Idle** (1101 characters, `prompt_sha256` `7a37a72e3147176469bb90657a34cd5a61201765050da005b7574edb1d85573b`):

```text
Levitation Drone: a single small silver alien worker drone, a rounded teardrop body with one large cyan crystal eye at its front, two short golden grippers and a soft cyan glow under it, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole drone in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the drone keeps the same size and place in frame. The drone hangs still in the air: it never turns, tilts or bobs, and only its crystal eye and small golden lights glow and blink softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-002 Walk** (962 characters, `prompt_sha256` `f7dd08dfa5595c9d73fe790abb7fa3702971cbe4487a945e7feee7e1a6f4f908`):

```text
Levitation Drone: the same small silver drone gliding level and forward, flying in place in the middle of the frame and fully visible, no other machines. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the drone flies forward in place, as if held in a wind tunnel, keeping the same size, pose and place in frame. From the first frame to the last the glow under it brightens and thin pale cyan light trails stream back from it toward the upper left, flickering at an even pace; no ground contact. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-003 Attack** (802 characters, `prompt_sha256` `2336f1312cf0c427ac37d9b5b74b06e0b4fd539621ac6a7bec26b5671d831e47`):

```text
Levitation Drone: the same small silver drone zaps a short bright cyan electric spark forward from its crystal eye. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the drone keeps its place in frame, hovering. A short bright cyan electric spark leaps from its crystal eye straight toward the lower right and out of the frame, then the spark fades and it hovers in its starting pose. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-004 Cast** (922 characters, `prompt_sha256` `e6b8de391d1b3a05a2b66195187a292fae8dab9474e568b0bf1cf0e7c7595fa0`):

```text
Levitation Drone: the same small silver drone holds a steady thin green extraction beam from its crystal eye toward a point just outside the frame at the lower right. Cast animation, one static tripod shot: the camera never moves, zooms or pans, and the drone keeps the same size, pose and place in frame. Its crystal eye holds a steady thin green extraction beam toward a point just outside the frame at the lower right, with small showering sparks, while its body and grippers hold still. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `nectar_worker` (Forager Ant, Swarm, creature)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-005 Idle** (1099 characters, `prompt_sha256` `2f83795517af5dc1bbdb66e9041a931c049101fa2f31423e6c1d2348b2b8ee9c`):

```text
Forager Ant: a single large worker ant of iridescent dark green chitin, a big head with broad mandibles, two short antennae with amber tips, six legs, standing still, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the ant keeps the same size, pose and place in frame. It stands as still as a statue: its body, head, antennae, legs and mandibles never move, turn or nod; only the amber tips of its antennae glow, and its colours never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-006 Walk** (977 characters, `prompt_sha256` `47292363f5d76b925c154a8381335d5a38070a485fe83fe024dfe0e9bb3603ca`):

```text
Forager Ant: the same large green worker ant scuttling quickly on its six legs, staying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The ant scuttles on a treadmill that holds it in place: its six legs clearly lift and step in turn at an even pace from the first frame to the last, while its body stays at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-007 Attack** (768 characters, `prompt_sha256` `bcaf8702f525d2bddbdd0f58d715d35e7485d39e2bede0674a0a90c11371d3ec`):

```text
Forager Ant: the same large green worker ant snaps its broad mandibles forward in a quick bite. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the ant keeps its place in frame. It lunges and snaps its broad mandibles shut twice toward the lower right, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-008 Cast** (867 characters, `prompt_sha256` `e68a9180f4a3062758e2ff1f6d75613188430cf7b4d099f2a4adf2a2566f19aa`):

```text
Forager Ant: the same large green worker ant works its mandibles at a point just outside the frame at the lower right. Cast animation, one static tripod shot: the camera never moves, zooms or pans, and the ant keeps the same size, pose and place in frame. Its mandibles open and close in a quick even rhythm at a point just outside the frame at the lower right, a soft amber glow between them, while its body, head and legs hold still. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `citadel_nexus_dome` (Citadel Nexus Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-009 Idle** (1107 characters, `prompt_sha256` `d8b7c0477582c6b8e633579ee93697ed2a51fe2150ecd31422101385845d713b`):

```text
Citadel Nexus Dome: a single large golden alien pyramid hub on a broad octagonal base, curved gold plates with violet seams, a huge cyan crystal in its apex, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and small violet lights flicker along the seams. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-010 Constructing** (1015 characters, `prompt_sha256` `b9ead0ce5e964ef4e3ca1e685caf09902d928c1f28d40867650bd9f609e7875a`):

```text
Citadel Nexus Dome: a single large golden alien pyramid hub on a broad octagonal base, curved gold plates with violet seams, a huge cyan crystal in its apex, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `ancient_tree_dome` (Ancient Tree Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-011 Idle** (1093 characters, `prompt_sha256` `c4a6c07ba0bf0b7bb0028292fe95361222c6638f900ae56ef48aaaea7277d9e2`):

```text
Ancient Tree Dome: a single large living hive mound like a squat hollow tree stump of ridged bark and dark brown chitin, amber egg sacs around its wide top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The egg sacs glow steadily and thin amber vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-012 Constructing** (1014 characters, `prompt_sha256` `94a0d571d386cbc4b888909c3e98c5554b51cd090dfecca21f403552960e59c7`):

```text
Ancient Tree Dome: a single large living hive mound like a squat hollow tree stump of ridged bark and dark brown chitin, amber egg sacs around its wide top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `psi_pylon_dome` (Psi Pylon Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-013 Idle** (1096 characters, `prompt_sha256` `d6fdb1a36d7bba2f84052b2422607727f71798d43230e06f5153da6ced94a132`):

```text
Psi Pylon Dome: a single small alien power pylon, one large upright cyan crystal shard held in a squat round golden base by four short curved golden prongs, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and faint cyan motes drift up from it. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-014 Constructing** (1014 characters, `prompt_sha256` `e03f72cba93b534b635b75211c59ba0f0864b723f6c6b79b76f5ca99ecbc9ff2`):

```text
Psi Pylon Dome: a single small alien power pylon, one large upright cyan crystal shard held in a squat round golden base by four short curved golden prongs, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `amber_pollen_dome` (Amber Spore Balloon, Swarm, flyer)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-015 Idle** (1056 characters, `prompt_sha256` `1a8bee30592112ad1ebb104973e9ffe56ed28296bf75bf3c94e5cdadc214da7f`):

```text
Amber Spore Balloon: a single huge gas-sac creature, a round translucent amber balloon body with glowing veins, a small dark chitin head plate at its front and a fringe of short tentacles hanging below it, seen from above at a three-quarter angle, head toward the lower right, the whole creature in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the creature keeps the same size and place in frame. It holds still: it never turns, tilts or bobs and its tentacles hang still; only its veins glow softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-016 Walk** (915 characters, `prompt_sha256` `5bc5057d3ab7c11e17c073784f6dff153a7800b0260bfdf25e5b6279fe6093c2`):

```text
Amber Spore Balloon: the same amber balloon creature drifting slowly forward in place, fully visible in the middle of the frame, no other creatures. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the creature glides forward in place, as if held in a wind tunnel, keeping the same size, place and three-quarter facing in frame: its hanging tentacles sway back in slow even waves from the first frame to the last. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `rift_siphon_dome` (Rift Siphon Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-017 Idle** (1104 characters, `prompt_sha256` `16227d0f8624023690dc81136cf17e503bf254deee6a04a98aede40f0620b51d`):

```text
Rift Siphon Dome: a single squat golden alien extractor dome capping a gas vent, curved gold plates around a violet opening on its top, small cyan crystals, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The opening glows steadily and a thin wisp of green vapour rises from it. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-018 Constructing** (1014 characters, `prompt_sha256` `81f31f7d45ac056b6132e97cf74f8f139ea4bda35181426782faa81da78484b5`):

```text
Rift Siphon Dome: a single squat golden alien extractor dome capping a gas vent, curved gold plates around a violet opening on its top, small cyan crystals, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `spore_vent_dome` (Spore Vent Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-019 Idle** (1105 characters, `prompt_sha256` `c00ac43318baa1b45668ce3047a6cb521c3952be18b32675ef20ec06305dce95`):

```text
Spore Vent Dome: a single squat living extractor capping a gas vent, a bulbous funnel of dark brown chitin and bark with a wide green mouth, amber pores, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. A thin wisp of green vapour rises from the mouth and the pores glow steadily. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-020 Constructing** (1011 characters, `prompt_sha256` `4da16c3dfe6a3b2d1b799208ffa4a794110541d6e5af5c38448a79bbdd9856e1`):

```text
Spore Vent Dome: a single squat living extractor capping a gas vent, a bulbous funnel of dark brown chitin and bark with a wide green mouth, amber pores, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `warp_gate_dome` (Warp Gate Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-021 Idle** (1105 characters, `prompt_sha256` `c45a75b853d54828fc8201d3cf901dd8d898703a44f80074cc408c6d3cd85866`):

```text
Warp Gate Dome: a single golden alien gateway, a thick round golden arch on a low curved base, a sheet of blue-violet energy filling the arch, a cyan crystal on each side, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The energy in the arch glows steadily and shimmers faintly. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-022 Constructing** (1029 characters, `prompt_sha256` `8baa977f4b893fde6cfd22f10f4edab900f6bd20deeeb97025fdb751c325d9cd`):

```text
Warp Gate Dome: a single golden alien gateway, a thick round golden arch on a low curved base, a sheet of blue-violet energy filling the arch, a cyan crystal on each side, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `spawning_hollow_dome` (Spawning Hollow Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-023 Idle** (1073 characters, `prompt_sha256` `db0015c9c0faa17228c6cbc4d812bb92efe7957bb61a06962a13543dc3706492`):

```text
Spawning Hollow Dome: a single living nest, a low round basin of curved bark ribs and brown chitin holding a pool of glowing amber fluid, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The fluid glows steadily and small bubbles rise slowly in it. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-024 Constructing** (995 characters, `prompt_sha256` `945cc43a7dc00da6831fde16d43e98c4ef5dda92031fc9643bd89a52f8694145`):

```text
Spawning Hollow Dome: a single living nest, a low round basin of curved bark ribs and brown chitin holding a pool of glowing amber fluid, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `warp_strider` (Phase Tripod, Enclave, walker)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, floor, cast shadow, turning toward the camera
```

**C-025 Idle** (1103 characters, `prompt_sha256` `785b3422b6f20b107a55aa9880a166f500ddcd14d2263f91a3e2c23d2e21ead9`):

```text
Phase Tripod: a single sleek alien three-legged walker, a compact silver-and-violet armoured body on three long jointed legs, a short cannon under its front, a cyan eye, standing still, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the walker keeps the same size, pose and place in frame. It stands still, keeping its three-quarter view: it never turns toward the camera, sways or shifts, and its head never turns or nods; only its cyan eye and small violet lights glow steadily. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-026 Walk** (928 characters, `prompt_sha256` `661dc34dac262b47bd1ea602f2f41e8c1e1635b413a30756c15007617425e5de`):

```text
Phase Tripod: the same three-legged walker striding briskly, its three long legs stepping in turn. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the walker never turns, leans or steps toward the camera. It strides briskly on the spot as if on a treadmill: its three long legs lift and step in turn at an even pace from the first frame to the last, while its body keeps the same place, size and three-quarter facing in frame. Nothing else appears in the frame. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-027 Attack** (855 characters, `prompt_sha256` `4db6fe176353c140519178321491c0c4547110a60e9cae47337bda8f456870e9`):

```text
Phase Tripod: the same three-legged walker fires a bright cyan particle bolt from the cannon under its front. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the walker keeps its place in frame. It fires one bright cyan particle bolt from the cannon under its front straight toward the lower right and out of the frame with a short recoil, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `razor_mantis` (Razor Mantis, Swarm, creature)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-028 Idle** (1093 characters, `prompt_sha256` `93d7a1eac36a9c8cb0cbf87d5637fb41d00c0de0f3d1d6392be329801759d8ac`):

```text
Razor Mantis: a single small lean predatory mantis of emerald green chitin, two long serrated scythe forelegs folded in front, four thin legs, a narrow head with amber eyes, crouched, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the mantis keeps the same size, pose and place in frame. It crouches as still as a statue: its body, head, scythes and legs never move, turn or nod; only its amber eyes glow, and its colours never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-029 Walk** (984 characters, `prompt_sha256` `45783d6e448103e65a4853e25cd641530eefbe45958bb9308fbac664d1a16973`):

```text
Razor Mantis: the same small green mantis sprinting low on its four thin legs, staying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The mantis sprints on a treadmill that holds it in place: its four thin legs clearly lift and step in turn at an even pace from the first frame to the last, while its body stays at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-030 Attack** (762 characters, `prompt_sha256` `345f3760e04ea38108fc4754fe11fd2258884e38f73548d366ca7d0e8e2ff1cc`):

```text
Razor Mantis: the same small green mantis slashes with both serrated scythe forelegs. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the mantis keeps its place in frame. It slashes twice with both serrated scythe forelegs toward the lower right, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `astral_vagrant` (Astral Projecting Grey, Enclave, infantry)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, floor, cast shadow
```

**C-031 Idle** (1098 characters, `prompt_sha256` `ac3560ef9ac5758e79936ff58d25f10fb51cae6246b80b51bb87bfbb0c83c793`):

```text
Astral Projecting Grey: a single slender grey-skinned alien warrior with a large bald head and big violet eyes, silver armour with violet trim, a curved violet glaive held low, standing still, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the warrior keeps the same size, pose and place in frame. It stands still, keeping its three-quarter view: it never turns toward the camera, sways or shifts, and its head never turns or nods; only its eyes and the glaive glow steadily. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-032 Walk** (912 characters, `prompt_sha256` `5f3a906302f012331213cbdcf1ab63c2159dfdec25c3008ea14671ff6508af59`):

```text
Astral Projecting Grey: the same slender Grey warrior running lightly with its glaive held low. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the warrior never turns, leans or steps toward the camera. It runs lightly on the spot as if on a treadmill: its legs lift and step in turn at an even pace from the first frame to the last, while its body keeps the same place, size and three-quarter facing in frame. Nothing else appears in the frame. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-033 Attack** (846 characters, `prompt_sha256` `e755c4af46bfa55b49c7af954670ae9a17113042f13da6bd9786d518ccb6c844`):

```text
Astral Projecting Grey: the same slender Grey warrior throws a glowing violet glaive blade forward. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the warrior keeps its place in frame. It swings its arm and throws a glowing violet glaive blade straight toward the lower right and out of the frame; a new glaive glows in its hand, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `prism_weaver` (Force-Matrix Grey, Enclave, aircraft)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, beam of light from above, volumetric light, haze, rotating rings, spinning rings
```

**C-034 Idle** (1099 characters, `prompt_sha256` `8dd3dda8113fb8a4f007af073b68ebbe927f5ecb9c904626903508efd3e8d29c`):

```text
Force-Matrix Grey: a single small alien support drone, a smooth silver sphere with one large cyan eye inside two thin fixed golden rings set with small violet crystals, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole drone in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the drone keeps the same size and place in frame. The drone hangs still in the air: it never turns, tilts or bobs, and only its cyan eye and the violet crystals on its fixed rings glow and blink softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-035 Walk** (968 characters, `prompt_sha256` `a99bab3a22ad66f21367e95378a8b9d9eac80972be88479c1031a35d98f4ea76`):

```text
Force-Matrix Grey: the same silver sphere drone in its two fixed golden rings gliding level and forward, flying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the drone flies forward in place, as if held in a wind tunnel, keeping the same size, pose and place in frame. From the first frame to the last its eye glows bright and thin pale cyan light trails stream back from it toward the upper left, flickering at an even pace; no ground contact. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-036 Attack** (770 characters, `prompt_sha256` `4af99701a2c824650480c8e4e2a04bbb1a03a0b85d95c5acb1a54f1ed1f6ad2b`):

```text
Force-Matrix Grey: the same silver sphere drone holds a thin steady azure beam forward from its eye. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the drone keeps its place in frame, hovering. A thin steady azure beam streams from its eye straight toward the lower right and out of the frame, then the beam fades and it hovers in its starting pose. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `stealth_eye_orb` (Stealth Eye Orb, Enclave, aircraft)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks
```

**C-037 Idle** (1059 characters, `prompt_sha256` `7d4911beeb94217bd99892d283dee18b8dc7994f294542bfac4d45a45a8c84c0`):

```text
Stealth Eye Orb: a single small alien scout probe, a smooth dark silver oval body with one large glowing cyan lens at its front and two short fixed fins, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole probe in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the probe keeps the same size and place in frame. The probe hangs still in the air: it never turns, tilts or bobs, and only its cyan lens and small lights glow and blink softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-038 Walk** (941 characters, `prompt_sha256` `af15adad70e84f833ba044366330c905f217d2096df032899a12077ae2957472`):

```text
Stealth Eye Orb: the same small dark silver probe gliding level and forward, flying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the probe flies forward in place, as if held in a wind tunnel, keeping the same size, pose and place in frame. From the first frame to the last its lens glows bright and thin pale cyan light trails stream back from it toward the upper left, flickering at an even pace; no ground contact. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `phase_prism_saucer` (Phase Transporter, Enclave, aircraft)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks
```

**C-039 Idle** (1099 characters, `prompt_sha256` `7204545247a2cab278aa3d9c9f143b445c66ce82445679e9eee80264f0bec1ba`):

```text
Phase Transporter: a single alien transport craft, a long faceted violet crystal hull set in a curved golden frame, two fixed golden side pods and a glowing cyan core inside the crystal, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole craft in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the craft keeps the same size and place in frame. The craft hangs still in the air: it never turns, tilts or bobs, and only its cyan core and small golden lights glow and blink softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-040 Walk** (963 characters, `prompt_sha256` `f0526b3d112efd6b5982f5698b5207fca37e389cf48efc00e248221f2a8e8c72`):

```text
Phase Transporter: the same violet crystal transport in level forward flight, flying in place in the middle of the frame and fully visible, no other aircraft. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the craft flies forward in place, as if held in a wind tunnel, keeping the same size, pose and place in frame. From the first frame to the last its core glows bright and long thin violet light trails stream back from it toward the upper left, flickering at an even pace; no ground contact. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `void_goliath` (Hardened Shield Walker, Enclave, walker)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, floor, cast shadow, turning toward the camera
```

**C-041 Idle** (1107 characters, `prompt_sha256` `a0d0e2667398f6b31c62a31360438ddba991d7e607b54f1739e5a75770c08952`):

```text
Hardened Shield Walker: a single heavy alien four-legged walker, a broad silver-and-gold armoured body on four thick jointed legs, two long forward cannons with blue muzzles, standing still, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the walker keeps the same size, pose and place in frame. It stands still, keeping its three-quarter view: it never turns toward the camera, sways or shifts, and its head never turns or nods; only its cannon muzzles and small lights glow steadily. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-042 Walk** (932 characters, `prompt_sha256` `53624001cc071a4cb00dda19562eb96969ca25d2e599f6b97f163adbd21c08e9`):

```text
Hardened Shield Walker: the same heavy four-legged walker marching steadily, its four legs stepping in turn. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the walker never turns, leans or steps toward the camera. It marches heavily on the spot as if on a treadmill: its four legs lift and step in turn at an even pace from the first frame to the last, while its body keeps the same place, size and three-quarter facing in frame. Nothing else appears in the frame. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-043 Attack** (868 characters, `prompt_sha256` `eb476d869d7309b1c68e509d41be582a2b73098759f062b494b8df5a365cde3f`):

```text
Hardened Shield Walker: the same heavy four-legged walker fires both disruptor cannons with heavy blue plasma bolts. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the walker keeps its place in frame. It fires both disruptor cannons: a short heavy recoil and two bright blue plasma bolts streaking straight toward the lower right and out of the frame, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `flying_saucer` (Roswell Flying Saucer, Enclave, aircraft)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks
```

**C-044 Idle** (1107 characters, `prompt_sha256` `0c6d20a723b1c89a7b286b9b2936f72c125f274c7d2fd52aedb86d3b82c85798`):

```text
Roswell Flying Saucer: a single sleek silver saucer fighter, a thin flat disc with a small clear cockpit dome, fixed violet lights around its rim and a violet emitter lens at its front edge, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole saucer in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the saucer keeps the same size and place in frame. The saucer hangs still in the air: it never turns, tilts or bobs, and only its violet rim lights and emitter lens glow and blink softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-045 Walk** (998 characters, `prompt_sha256` `30cd3e38cdfd3bf18862a1bef0b69b3a8264c197409bd094e6828028cde53127`):

```text
Roswell Flying Saucer: the same sleek silver saucer in fast level forward flight, its rim lights glowing bright, flying in place in the middle of the frame and fully visible, no other aircraft. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the saucer flies forward in place, as if held in a wind tunnel, keeping the same size, pose and place in frame. From the first frame to the last its rim lights blaze and long thin violet light trails stream back from it toward the upper left, flickering at an even pace; no ground contact. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-046 Attack** (821 characters, `prompt_sha256` `eae62c42f7db4bee867fddf14a28dfba1b810481de24a50a2a683c9a0e1c1db7`):

```text
Roswell Flying Saucer: the same sleek silver saucer fires a thin steady violet beam forward from the emitter at its front edge. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the saucer keeps its place in frame, hovering. A thin steady violet beam streams from the emitter at its front edge straight toward the lower right and out of the frame, then the beam fades and it hovers in its starting pose. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `prismatic_saucer` (Prismatic Saucer, Enclave, aircraft)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks
```

**C-047 Idle** (1083 characters, `prompt_sha256` `5e9355426b166a3634cc18b00d68aab8ce44079d03fd7ada3c2533a5950b0f73`):

```text
Prismatic Saucer: a single alien warship, a long flat gold-and-silver arrowhead hull with three fixed curved prongs at its front around a glowing white-violet prism core, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole warship in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the warship keeps the same size and place in frame. The warship hangs still in the air: it never turns, tilts or bobs, and only its prism core and small lights glow and blink softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-048 Walk** (975 characters, `prompt_sha256` `325f1ac00a811fe1db13301a104d3d603aed5b4726271d27b09b2d2567dc80d3`):

```text
Prismatic Saucer: the same golden arrowhead warship in steady level forward flight, flying in place in the middle of the frame and fully visible, no other aircraft. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the warship flies forward in place, as if held in a wind tunnel, keeping the same size, pose and place in frame. From the first frame to the last its drive glows bright cyan and long thin cyan light trails stream back from it toward the upper left, flickering at an even pace; no ground contact. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-049 Attack** (820 characters, `prompt_sha256` `f2065838152364313515806a197159cfcbd1332ae9696a191f84ae7a009adb67`):

```text
Prismatic Saucer: the same golden arrowhead warship fires a violet beam forward from its prism core. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the warship keeps its place in frame, hovering. A violet beam streams from its prism core, growing from a thin thread to a thick bright beam, straight toward the lower right and out of the frame, then the beam fades and it hovers in its starting pose. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `shadow_visitor` (Cloaked Abductor, Enclave, infantry)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, floor, cast shadow
```

**C-050 Idle** (1103 characters, `prompt_sha256` `8adc2e76721054bc7d9cf3eb64e60f87879df4cb5e00a24ea495b43009c0d900`):

```text
Cloaked Abductor: a single tall lean grey-skinned alien assassin in close dark violet armour and a hood, two green eyes under the hood, a long curved green crystal scythe held low, standing still, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the assassin keeps the same size, pose and place in frame. It stands still, keeping its three-quarter view: it never turns toward the camera, sways or shifts, and its head never turns or nods; only its eyes and the scythe glow steadily. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-051 Walk** (941 characters, `prompt_sha256` `a2436e17ea2b8f30d7c77842956ae1c617cc91098c1fd780ae0d8dcea670cf8f`):

```text
Cloaked Abductor: the same hooded assassin stalking forward with long quiet strides, its scythe held low. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the assassin never turns, leans or steps toward the camera. It stalks with long quiet strides on the spot as if on a treadmill: its legs lift and step in turn at an even pace from the first frame to the last, while its body keeps the same place, size and three-quarter facing in frame. Nothing else appears in the frame. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-052 Attack** (815 characters, `prompt_sha256` `963e5b42922b366451232dd951bc8fa8f6591f605b7241ce3e7a98dda51e4e18`):

```text
Cloaked Abductor: the same hooded assassin cleaves forward with its long curved green crystal scythe. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the assassin keeps its place in frame. It sweeps its long green scythe in one fast cleave toward the lower right, leaving a short green arc of light, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `cerebral_elder` (Mind-Storm Elder, Enclave, infantry)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, floor, cast shadow
```

**C-053 Idle** (1107 characters, `prompt_sha256` `a575618acd1ad7aea322147d2504bfe4f4ee9a4459d3036f9d240dfd41b8b8d2`):

```text
Mind-Storm Elder: a single ancient grey-skinned alien elder with a huge bald head and glowing violet eyes, in long gold-and-violet robes, seated cross-legged on a small flat golden disc, its hands resting on its knees, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the elder keeps the same size, pose and place in frame from start to end. It sits on its disc as still as a statue: its head, hands and robes never move, turn or nod, and the disc never bobs; only its eyes glow softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-054 Walk** (943 characters, `prompt_sha256` `7194d278e1adeb5d9fa8cb94f790a56db9c72c8746e752902bec8cbe646cfc19`):

```text
Mind-Storm Elder: the same robed elder seated on its golden disc, gliding forward in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the elder glides forward in place on its disc, as if held in a wind tunnel, keeping the same size, pose, place and three-quarter facing in frame. From the first frame to the last its robes ripple back toward the upper left at an even pace and a faint violet glow streams back under the disc. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-055 Attack** (870 characters, `prompt_sha256` `109ea598525ea602c7234c1f831f6d81002c69bcb0b025b6c4fc9b8ec3f1d281`):

```text
Mind-Storm Elder: the same robed elder raises both hands and a short crackling violet psionic bolt leaps from its palms. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the elder keeps its place in frame. It raises both hands and a short crackling violet psionic bolt leaps from its palms straight toward the lower right and out of the frame, then it lowers its hands smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `tripod_annihilator` (Thermal Tripod, Enclave, walker)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, floor, cast shadow, turning toward the camera
```

**C-056 Idle** (1100 characters, `prompt_sha256` `ae88dc0f7fde9c1b97a174e91a41873751c62433812b63546d858cee0853ffb8`):

```text
Thermal Tripod: a single tall alien war walker, a compact gold-and-silver body with an orange lens on each side on three very long thin legs, two heat lances under it, standing still, seen from above at a three-quarter angle, front toward the lower right, whole from body to feet and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the walker keeps the same size, pose and place in frame. It stands still, keeping its three-quarter view: it never turns toward the camera, sways or shifts, and its head never turns or nods; only its orange lenses glow steadily. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-057 Walk** (932 characters, `prompt_sha256` `819752adbeb30b9adb3611567f6143405937ac967292fef9dd9fae58861e48e8`):

```text
Thermal Tripod: the same tall three-legged walker striding with long slow steps of its three long legs. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the walker never turns, leans or steps toward the camera. It strides slowly on the spot as if on a treadmill: its three long legs lift and step in turn at an even pace from the first frame to the last, while its body keeps the same place, size and three-quarter facing in frame. Nothing else appears in the frame. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-058 Attack** (877 characters, `prompt_sha256` `ef9a35bf11d649564e0102d91714066bd10b606930b641caa4e207b34bb1f1e8`):

```text
Thermal Tripod: the same tall three-legged walker fires two thin orange heat beams forward from the lances under its body. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the walker keeps its place in frame. It fires two thin straight orange heat beams from the lances under its body toward the lower right and out of the frame, the beams fading after a moment, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `volatile_tick` (Acid-Burst Beetle, Swarm, creature)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-059 Idle** (1082 characters, `prompt_sha256` `aabb0e544d5f8340e7ef7c713353d2e798f055eedbfb84e7c7945626e85edde1`):

```text
Acid-Burst Beetle: a single small round tick-like beetle with a swollen translucent bright green acid sac on its back, dark brown chitin plates, six short legs, crouched low, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the tick keeps the same size, pose and place in frame. It crouches as still as a statue: its body, head, acid sac and legs never move, turn or nod; only the acid sac glows, and its colours never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-060 Walk** (989 characters, `prompt_sha256` `a7e9dae681af42e4ef2f4faf83cac2c2ca86244bfd3a89e08d13a71f39c0c228`):

```text
Acid-Burst Beetle: the same small acid tick scuttling quickly on its six short legs, staying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The tick scuttles on a treadmill that holds it in place: its six short legs clearly lift and step in turn at an even pace from the first frame to the last, while its body stays at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-061 Attack** (832 characters, `prompt_sha256` `910a6397d79509accc38a1265e3bdaed2d892ee8f6d95791ec3b619fba8ef8cb`):

```text
Acid-Burst Beetle: the same small acid tick swells and sprays a burst of glowing green acid forward. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the tick keeps its place in frame. Its acid sac swells and flares bright and a burst of glowing green acid sprays straight toward the lower right and out of the frame, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `thorn_viper` (Spine-Spitter Cobra, Swarm, creature)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-062 Idle** (1098 characters, `prompt_sha256` `4631665b9b88f0041f966417e0048e42b011bd56402e1d340a8ff08a16e9f2cc`):

```text
Spine-Spitter Cobra: a single serpent creature rearing upright, a coiled body of dark green scales and brown chitin plates, a wide hood of bone spines, two small clawed arms, amber eyes, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the serpent keeps the same size, pose and place in frame. It rears as still as a statue: its body, head, hood, arms and coils never move, turn or nod; only its amber eyes glow, and its colours never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-063 Walk** (982 characters, `prompt_sha256` `83134c93d16de46ca12a94f8a774aa876acd083d10890a2acf625162ccd67a05`):

```text
Spine-Spitter Cobra: the same rearing spined serpent slithering forward, staying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The serpent slithers on a treadmill that holds it in place: its long coiled body ripples in even S-shaped waves from the first frame to the last, while its raised head and hood stay at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-064 Attack** (818 characters, `prompt_sha256` `0bd1d71a15b4a2c7ab9d91eceea5895ded682eb8176b7e270cb1732b86197e19`):

```text
Spine-Spitter Cobra: the same rearing spined serpent spits a quick volley of bone spines from its hood. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the serpent keeps its place in frame. It flares its hood and spits a quick volley of bone spines straight toward the lower right and out of the frame, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `mortar_stag` (Bile-Artillery Beetle, Swarm, creature)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-065 Idle** (1101 characters, `prompt_sha256` `44e2b09ae6df357ea1eaa14c0f3f4adb03b55972df04320a3ce1ca7578e086b4`):

```text
Bile-Artillery Beetle: a single large stag beetle of dark brown chitin on long legs, two curved horns at its front, a tall curved tube cannon on its back glowing orange at its mouth, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the beetle keeps the same size, pose and place in frame. It stands as still as a statue: its body, head, horns, cannon and legs never move, turn or nod; only the cannon's mouth glows, and its colours never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-066 Walk** (1009 characters, `prompt_sha256` `0356f5e3b7653458aa7d5e1d9c6cb6bc4424838744f61ab13ac573fddb4fd718`):

```text
Bile-Artillery Beetle: the same horned artillery beetle scuttling on its long legs, its cannon held up, staying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The beetle scuttles on a treadmill that holds it in place: its six long legs clearly lift and step in turn at an even pace from the first frame to the last, while its body stays at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-067 Attack** (855 characters, `prompt_sha256` `c60244a18c19fab57d0c541d5bbec746e00359c15d90453ea154f6bf6c77f4ff`):

```text
Bile-Artillery Beetle: the same horned artillery beetle lobs a glowing orange glob of bile from the cannon on its back. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the beetle keeps its place in frame. It braces and the cannon on its back lobs a glowing orange glob of bile in a high arc forward and out of the frame at the upper right, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `hive_matron` (Hive Matron, Swarm, creature)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-068 Idle** (1106 characters, `prompt_sha256` `6ae051b20bb221b918159c0837546023511cd630f273b4814e8f1c0e8545f9df`):

```text
Hive Matron: a single tall regal swarm creature on six thin legs, an upright dark green chitin body, a crowned head, two long talon arms folded in front, amber sacs on its back, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the creature keeps the same size, pose and place in frame. It stands as still as a statue: its body, head, crown, talons and legs never move, turn or nod; only the amber sacs on its back glow, and its colours never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-069 Walk** (984 characters, `prompt_sha256` `6542c3e23b86481bd275b81fad4a47f7e0545eedc212b46dcbc137782006f920`):

```text
Hive Matron: the same tall crowned swarm creature walking on its six thin legs, staying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The creature walks on a treadmill that holds it in place: its six thin legs clearly lift and step in turn at an even pace from the first frame to the last, while its body stays at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-070 Attack** (768 characters, `prompt_sha256` `539b823544d04d01118a62ccf6534c06bd53ac43d7e78f55f540e7b6a0546063`):

```text
Hive Matron: the same tall crowned swarm creature slashes forward with its long talon arms. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the creature keeps its place in frame. It slashes forward twice with its long talon arms toward the lower right, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `sonic_bat` (Glaive Wasp, Swarm, flyer)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-071 Idle** (1044 characters, `prompt_sha256` `270e543274b56eff2c757d9ecf607f14bc43b181fcc08da98d0b804af468a9ca`):

```text
Glaive Wasp: a single winged predator wasp of dark green chitin, two pairs of long translucent amber-veined wings spread wide, a long segmented tail ending in a hooked stinger, glowing amber eyes, seen from above at a three-quarter angle, head toward the lower right, the whole wasp in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the wasp keeps the same size and place in frame. It holds still, wings spread: it never turns, tilts or bobs; only its amber eyes and wing veins glow softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-072 Walk** (904 characters, `prompt_sha256` `2a9180bb2d19b47643f331e6ebd8ae197939c12eebe0da265050e8be726e74d5`):

```text
Glaive Wasp: the same winged green wasp flying forward in place, its wings beating, fully visible in the middle of the frame, no other creatures. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the wasp glides forward in place, as if held in a wind tunnel, keeping the same size, place and three-quarter facing in frame: its translucent wings beat in a fast even blur from the first frame to the last. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-073 Attack** (825 characters, `prompt_sha256` `6f74ee5ec24f73a4246dc188c13d86d79a481be5cb8b6e0fc876a8feec591ecb`):

```text
Glaive Wasp: the same winged green wasp flicks its tail and shoots a glowing amber barbed glaive forward. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the wasp keeps its place in frame. It flicks its tail and a glowing amber barbed glaive shoots from its stinger straight toward the lower right and out of the frame, then holds still in its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `sky_leviathan` (Sky Leviathan, Swarm, flyer)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-074 Idle** (1071 characters, `prompt_sha256` `4a40ad9c8a923335e5f62364dc9866c2ec05cac52c21045232ce171578e2b4bd`):

```text
Sky Leviathan: a single heavy armoured flying beast shaped like a squid, a bulky body of dark green and brown chitin plates, a crown of short thick tentacles trailing behind it, glowing amber spore vents along its sides, seen from above at a three-quarter angle, head toward the lower right, the whole beast in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the beast keeps the same size and place in frame. It holds still: it never turns, tilts or bobs and its tentacles stay still; only its spore vents glow softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-075 Walk** (894 characters, `prompt_sha256` `90bc1412d2366a89c70539a70bca5f1aa713ceb0f83f5f0fd9826dc92bd24427`):

```text
Sky Leviathan: the same armoured squid beast gliding forward in place, fully visible in the middle of the frame, no other creatures. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the beast glides forward in place, as if held in a wind tunnel, keeping the same size, place and three-quarter facing in frame: its trailing tentacles ripple in slow even waves from the first frame to the last. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-076 Attack** (808 characters, `prompt_sha256` `d3e1558cdc2a3b8fb5e869bf209442106db1951dcb9d24e7b91af2b0d7313c10`):

```text
Sky Leviathan: the same armoured squid beast spews a stream of glowing amber spores forward from its front. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the beast keeps its place in frame. It spews a stream of glowing amber spores from its front straight toward the lower right and out of the frame, then holds still in its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `mycelium_shaman` (Mycelium Shaman, Swarm, creature)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-077 Idle** (1100 characters, `prompt_sha256` `0d0d48846bc2ffc475b07922516e70ad292f5c26b160a11864525677b09714e3`):

```text
Mycelium Shaman: a single bulbous fungal creature, a round swollen body of mottled brown and green skin dotted with amber spore sacs, small dark eyes at its front, stubby legs, crouched low, seen from above at a three-quarter angle, front toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the creature keeps the same size, pose and place in frame. It crouches as still as a statue: its body, head, eyes and legs never move, turn or nod; only its spore sacs glow, and its colours never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-078 Walk** (996 characters, `prompt_sha256` `25720c477ad7d79f69d53396340e1653fb133d6a794be4534ed9ab813f284460`):

```text
Mycelium Shaman: the same bulbous fungal creature creeping forward on its stubby legs, staying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The creature creeps on a treadmill that holds it in place: its short stubby legs clearly lift and step in turn at an even pace from the first frame to the last, while its body stays at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `tongue_chameleon` (Tongue Chameleon, Swarm, flyer)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks, flapping wings, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-079 Idle** (1062 characters, `prompt_sha256` `aac025f26ea04496bf624a7c8365662d103fb9537f460e83a70faee5a584c923`):

```text
Tongue Chameleon: a single flying serpent creature of iridescent green scales, two narrow membrane wings spread wide, a long curled tail, a chameleon-like head with bulging amber eyes, its long tongue rolled in its mouth, seen from above at a three-quarter angle, head toward the lower right, the whole creature in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the creature keeps the same size and place in frame. It holds still, wings spread: it never turns, tilts or bobs; only its amber eyes glow softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-080 Walk** (916 characters, `prompt_sha256` `c7b3e7dbf5614ed2370a3f4c82538a0dfa9f5ae5b17d2a2df4431fb93eabc25b`):

```text
Tongue Chameleon: the same winged green serpent gliding forward in place, its wings rippling, fully visible in the middle of the frame, no other creatures. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the creature glides forward in place, as if held in a wind tunnel, keeping the same size, place and three-quarter facing in frame: its membrane wings ripple in slow even waves from the first frame to the last. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `stag_behemoth` (Armored Stag Behemoth, Swarm, creature)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change, floor, cast shadow
```

**C-081 Idle** (1108 characters, `prompt_sha256` `5743ea3634841a33654a15d21a810baf10f2458301d9f1695c29d7eaa8e06c3c`):

```text
Armored Stag Behemoth: a single enormous four-legged beast of thick dark brown chitin plates glowing amber between them, a low head with two huge curved scythe horns, standing still, seen from above at a three-quarter angle, head toward the lower right, whole and centred, plain backdrop, lit softly from the front, no floor, no shadow. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the beast keeps the same size, pose and place in frame. It stands as still as a statue: its body, head, horns and legs never move, turn or nod; only the amber light between its plates glows, and its colours never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-082 Walk** (1004 characters, `prompt_sha256` `a934efb1b6ca7028aa18e82d012c2c8414e96cd9c76361269aeabe88f81f5ee2`):

```text
Armored Stag Behemoth: the same huge horned beast charging heavily on its four thick legs, staying in place in the middle of the frame and fully visible. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The beast charges heavily on a treadmill that holds it in place: its four thick legs clearly lift and step in turn at an even pace from the first frame to the last, while its body stays at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-083 Attack** (790 characters, `prompt_sha256` `db3fd21dc1a6f17ef95ae24efd2a69ba03262d263dd80be150d19ee798833a26`):

```text
Armored Stag Behemoth: the same huge horned beast swings its great scythe horns in a sweeping cleave. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the beast keeps its place in frame. It swings its great scythe horns in one sweeping sideways cleave toward the lower right, then settles smoothly back to its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `cybernetics_conduit_dome` (Cybernetics Conduit Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-084 Idle** (1123 characters, `prompt_sha256` `30c479ade66e7f6b25e0be00a88e69499442e69349148204d1ee54180b6340e3`):

```text
Cybernetics Conduit Dome: a single golden alien research core, a rounded hexagonal golden block, a large cyan crystal sphere in its front, thick conduits arching over it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal sphere glows steadily and small lights flicker along the conduits. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-085 Constructing** (1028 characters, `prompt_sha256` `6df741b5106223974d4a6dc15af7a827241e933b891ba4629929ed965c093fc3`):

```text
Cybernetics Conduit Dome: a single golden alien research core, a rounded hexagonal golden block, a large cyan crystal sphere in its front, thick conduits arching over it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `crystalline_forge_dome` (Crystalline Forge Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-086 Idle** (1105 characters, `prompt_sha256` `3c8b5e36d6630eac70e5b164b0f9138de986a9aeb72e1e73b1b667de3719beea`):

```text
Crystalline Forge Dome: a single low wide golden alien forge dome of curved gold plates, three short cyan crystal spikes on top, orange heat vents at its base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystals glow steadily and thin vapour rises gently from the vents. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-087 Constructing** (1017 characters, `prompt_sha256` `3bb492035858ebad245492cfa3ec0106f62265c2c2de260761aad117e8a14ae7`):

```text
Crystalline Forge Dome: a single low wide golden alien forge dome of curved gold plates, three short cyan crystal spikes on top, orange heat vents at its base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `tesla_sentinel_dome` (Tesla Sentinel Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-088 Idle** (1096 characters, `prompt_sha256` `77f6d582c10ee0fe5b2f8e39849ec9394909317d44d011cf19fbadadd552ac91`):

```text
Tesla Sentinel Dome: a single small alien defence turret, a violet energy orb held in a cradle of four curved golden claws on a squat round golden base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The orb glows steadily and tiny violet sparks crackle on its surface. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-089 Constructing** (1010 characters, `prompt_sha256` `70e7d7da3c4670e1bfa7186b51878b5041b134086c2fae3bdc295d943d89be24`):

```text
Tesla Sentinel Dome: a single small alien defence turret, a violet energy orb held in a cradle of four curved golden claws on a squat round golden base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `harmonic_recharge_dome` (Harmonic Recharge Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-090 Idle** (1095 characters, `prompt_sha256` `c188b27de92f7b73e6f6cd78690e4f9d96dea70ca97dc6f171015d5d0f9a9fa4`):

```text
Harmonic Recharge Dome: a single small golden alien battery, a rounded golden drum ringed with cyan crystal panels, a shallow bowl of pale blue light on top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The panels and the bowl glow steadily and small lights flicker. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-091 Constructing** (1015 characters, `prompt_sha256` `6c8f1d7962180648d33700d835bc9232ed98e3fc4711e5a39be6ba27bbe6d468`):

```text
Harmonic Recharge Dome: a single small golden alien battery, a rounded golden drum ringed with cyan crystal panels, a shallow bowl of pale blue light on top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `templar_conclave_dome` (Templar Conclave Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-092 Idle** (1106 characters, `prompt_sha256` `58be62df0f161e3808a3c08c3a5eacb57456530360fcefb47b5018687779c38b`):

```text
Templar Conclave Dome: a single elegant golden alien council hall, round and tiered, violet windows, three short golden spires around a violet crystal on top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and soft violet lights flicker in the windows. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-093 Constructing** (1016 characters, `prompt_sha256` `c8e5174e346b83650abed4551caa416ec54c3ac0a560ae2dfa4261007d23c4d8`):

```text
Templar Conclave Dome: a single elegant golden alien council hall, round and tiered, violet windows, three short golden spires around a violet crystal on top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `robotic_foundry_dome` (Robotic Foundry Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-094 Idle** (1110 characters, `prompt_sha256` `e4ca89ab7242d3b3df50f51537853d056079cb79494af79f9604d3a934e84941`):

```text
Robotic Foundry Dome: a single heavy golden alien robotics factory, a broad squat block of gold and silver plates, a large round sealed hatch in front, cyan crystals, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystals glow steadily and small lights flicker around the hatch. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-095 Constructing** (1024 characters, `prompt_sha256` `7cc4824fc6eec703113d3c6ae537c4bf9bd69bdced87b3a74f37e644eeb6edc7`):

```text
Robotic Foundry Dome: a single heavy golden alien robotics factory, a broad squat block of gold and silver plates, a large round sealed hatch in front, cyan crystals, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `stellar_portal_dome` (Stellar Portal Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-096 Idle** (1093 characters, `prompt_sha256` `d968facf0196d996a8d397db8b07a79b7e082728c056dfff7bf7bc78d32b0603`):

```text
Stellar Portal Dome: a single large golden alien stargate, a wide flat golden ring standing upright on a low curved base, a veil of deep blue energy filling the ring, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The energy veil glows steadily and shimmers faintly. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-097 Constructing** (1024 characters, `prompt_sha256` `6352f84ff8b58a61f909e27cd38b5157f70bffb49fc89b3b0b280ed9a1921030`):

```text
Stellar Portal Dome: a single large golden alien stargate, a wide flat golden ring standing upright on a low curved base, a veil of deep blue energy filling the ring, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `psionic_archives_dome` (Psionic Archives Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-098 Idle** (1110 characters, `prompt_sha256` `72fd224a88647f66d57a694f9bb3a2dc70f1cab165debea493175399ce8144d3`):

```text
Psionic Archives Dome: a single golden alien archive temple, a stepped round tower with violet glass panels, a violet crystal on top, cyan crystals at its base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and soft violet light flickers behind the glass. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-099 Constructing** (1018 characters, `prompt_sha256` `f538e5ac475c86756136e29b9d1f31d5cbb84fe060396a97bc8957c0b84bdb9f`):

```text
Psionic Archives Dome: a single golden alien archive temple, a stepped round tower with violet glass panels, a violet crystal on top, cyan crystals at its base, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `void_sanctuary_dome` (Void Sanctuary Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-100 Idle** (1102 characters, `prompt_sha256` `562107bf9ad6853022844a5580ff91579e79ece1b813d7014e45fb60d92442f7`):

```text
Void Sanctuary Dome: a single dark alien shrine, a low ring of tall pointed black-and-silver stone blades around a dark violet crystal orb fixed at its centre, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The orb glows steadily and faint violet mist curls gently around it. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-101 Constructing** (1017 characters, `prompt_sha256` `d41653e971b23c3ad5894b7952b54fb5104ada6eec55be0af7104ec46b5a2336`):

```text
Void Sanctuary Dome: a single dark alien shrine, a low ring of tall pointed black-and-silver stone blades around a dark violet crystal orb fixed at its centre, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `robotic_assembly_bay_dome` (Robotic Assembly Bay Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-102 Idle** (1096 characters, `prompt_sha256` `996fdf824b8fd619feb205c3a645702d0090a0b741ed4a794b4c53dd50dd3d9d`):

```text
Robotic Assembly Bay Dome: a single low wide golden alien engineering bay with two fixed curved crane arms folded over its roof and a cyan crystal panel on its front, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The panel glows steadily and small cyan lights flicker. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-103 Constructing** (1024 characters, `prompt_sha256` `1e640db70b9a936141f91146db963cce824811322b9a309dcddeaa70e4fb2af4`):

```text
Robotic Assembly Bay Dome: a single low wide golden alien engineering bay with two fixed curved crane arms folded over its roof and a cyan crystal panel on its front, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `celestial_beacon_dome` (Celestial Beacon Dome, Enclave, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-104 Idle** (1111 characters, `prompt_sha256` `e9c86a02ed1ec4bf376a2c26953aff6a726a5b0795cb58c360f6b7412884d8e8`):

```text
Celestial Beacon Dome: a single golden alien beacon, a broad round base with three curved golden arms rising to hold a large white-blue star crystal between their tips, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The crystal glows steadily and tiny sparks of light drift around it. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-105 Constructing** (1026 characters, `prompt_sha256` `cfd5e7ee944a6888dbffea8b90fe9426018d0bff0b1595ee4a8d89ef903a16e0`):

```text
Celestial Beacon Dome: a single golden alien beacon, a broad round base with three curved golden arms rising to hold a large white-blue star crystal between their tips, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `canopy_grove_dome` (Canopy Grove Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-106 Idle** (1110 characters, `prompt_sha256` `ad872916504fd767056a57d0121d29f5949871eed201bfac5e378a3c131b0c6d`):

```text
Canopy Grove Dome: a single large living hive mound of ridged bark and brown chitin under a low spreading canopy of dark green leathery leaf plates hung with glowing amber pods, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pods glow steadily and thin amber vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-107 Constructing** (1035 characters, `prompt_sha256` `3a4e6623de42af14fe8179f61b0bcd66b344513f14d023a30e4cbdab6caf6c66`):

```text
Canopy Grove Dome: a single large living hive mound of ridged bark and brown chitin under a low spreading canopy of dark green leathery leaf plates hung with glowing amber pods, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `primal_world_tree_dome` (Primal World Tree Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-108 Idle** (1094 characters, `prompt_sha256` `8e875a6eded34facd96502fd1562c8041d40bace662cd14dd8e7721a9ce7a891`):

```text
Primal World Tree Dome: a single huge gnarled living tree hive, a thick twisted trunk of bark and chitin under a broad dome of dark green leaves with amber pods, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pods glow steadily and thin amber vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-109 Constructing** (1019 characters, `prompt_sha256` `bc9a574932c9530e1d407fae36700d61bb0b0b4295e8e21e2ba65014e5f0261f`):

```text
Primal World Tree Dome: a single huge gnarled living tree hive, a thick twisted trunk of bark and chitin under a broad dome of dark green leaves with amber pods, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `metamorphic_chamber_dome` (Metamorphic Chamber Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-110 Idle** (1100 characters, `prompt_sha256` `efc597f5cd6841fbf28d9fce1a5d03d9c71285dbf949957cda12bd9b91dd9e41`):

```text
Metamorphic Chamber Dome: a single living gestation organ, a round swollen pod of dark green hide in brown chitin ribs, amber veins over it, a slit on its top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The veins and the slit glow steadily and thin vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-111 Constructing** (1017 characters, `prompt_sha256` `34f9566838c0982fad4af543b035263e6c5a2811350ea8b8a25bc5f0785ead7e`):

```text
Metamorphic Chamber Dome: a single living gestation organ, a round swollen pod of dark green hide in brown chitin ribs, amber veins over it, a slit on its top, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `thorn_lasher_dome` (Thorn Lasher Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-112 Idle** (1100 characters, `prompt_sha256` `9f2af92fc686bbc0ef453d12548cc575f0e90ec9057df33eb75ce7a91b9bee12`):

```text
Thorn Lasher Dome: a single living defence growth, a low mound of dark brown chitin with a thick spiked tentacle coiled on top, a long bone spike tip, amber eyes, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The eyes glow steadily and the tentacle stays coiled and still. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-113 Constructing** (1020 characters, `prompt_sha256` `b5f8b6c7f60cd7bce74cee1c9057732bc2906316df0858fe396cbfd40344be8f`):

```text
Thorn Lasher Dome: a single living defence growth, a low mound of dark brown chitin with a thick spiked tentacle coiled on top, a long bone spike tip, amber eyes, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `spore_spire_dome` (Spore Spire Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-114 Idle** (1100 characters, `prompt_sha256` `38807e44e141b944c6b1f25d884faf1d4f822687a1b272bf1a9c24c0cb5774e4`):

```text
Spore Spire Dome: a single living anti-air growth, a short thick stalk of dark green chitin on a low round base, topped by a swollen bulb ringed with amber pores, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pores glow steadily and faint amber spores drift up gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-115 Constructing** (1020 characters, `prompt_sha256` `ede9c4abfde7e606dd2b79d17dc5bea20a3d3af3c2168493d2101f58c0e543be`):

```text
Spore Spire Dome: a single living anti-air growth, a short thick stalk of dark green chitin on a low round base, topped by a swollen bulb ringed with amber pores, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `carapace_mound_dome` (Carapace Mound Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-116 Idle** (1112 characters, `prompt_sha256` `a087fea1b77b4c82148b17d3bc25ce7c50e8e1e8abef63117698f26ab0e90ace`):

```text
Carapace Mound Dome: a single low armoured burrow mound of overlapping thick brown carapace plates like a beetle shell, a dark round tunnel mouth at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The tunnel mouth glows steadily and thin vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-117 Constructing** (1034 characters, `prompt_sha256` `5563c8442af3644ac366895bdedd7ce4e10204b949336a51aeaaed1fccaa1058`):

```text
Carapace Mound Dome: a single low armoured burrow mound of overlapping thick brown carapace plates like a beetle shell, a dark round tunnel mouth at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `caustic_nursery_dome` (Caustic Nursery Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-118 Idle** (1080 characters, `prompt_sha256` `1aa2505a734e0f3b2a12832c88b369624d61f53dba24771416483871a265fe45`):

```text
Caustic Nursery Dome: a single living nursery, a cluster of round translucent bright green acid sacs nested in curved dark brown chitin ribs, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The acid sacs glow steadily and small bubbles drift inside them. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-119 Constructing** (999 characters, `prompt_sha256` `c8a5461e4208edee46f6dd6895ee528a8eaf6c16881185d2948bf2d4f876e063`):

```text
Caustic Nursery Dome: a single living nursery, a cluster of round translucent bright green acid sacs nested in curved dark brown chitin ribs, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `spine_den_dome` (Spine Den Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-120 Idle** (1109 characters, `prompt_sha256` `9f0390523ec459cc2ca4881113dc0406a2c6d3a7e1e576171694bd7bb87a544e`):

```text
Spine Den Dome: a single living den, a hunched dome of dark green scaled hide bristling with long bone spines along its back, a dark arched opening at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The opening glows steadily and thin vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-121 Constructing** (1036 characters, `prompt_sha256` `335f61f201c77e76aefbc1dcea15b2cef03f09a7a2018853c47277005f93e66a`):

```text
Spine Den Dome: a single living den, a hunched dome of dark green scaled hide bristling with long bone spines along its back, a dark arched opening at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `burrow_spire_dome` (Burrow Spire Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-122 Idle** (1104 characters, `prompt_sha256` `4fb79c4a65161fcec2e03de7deb4dcffdaad7bd06766bc81c298090a3f145601`):

```text
Burrow Spire Dome: a single living den, a low spiral shell of dark brown chitin coiled like a snail shell, jagged bone spikes along its ridge and amber light in its opening, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The opening glows steadily and thin vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-123 Constructing** (1031 characters, `prompt_sha256` `a959b043518545c1fc3daac180d2ad923de85142fcbe31d78933f6a1f5e11249`):

```text
Burrow Spire Dome: a single living den, a low spiral shell of dark brown chitin coiled like a snail shell, jagged bone spikes along its ridge and amber light in its opening, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `chitin_spire_dome` (Chitin Spire Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-124 Idle** (1098 characters, `prompt_sha256` `6205ae34b90342f38ed3dcd71453935d25ebc091f52c3b75f2be4a8db09c1e1a`):

```text
Chitin Spire Dome: a single slender living spire of twisted dark green and brown chitin, ridged like a horn and curving up to a point, glowing amber pores along it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pores glow steadily and thin amber vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-125 Constructing** (1022 characters, `prompt_sha256` `e451a974073e309c896276eb989d8a8bd1a4ff7b97a8b9fc091333d765a5e937`):

```text
Chitin Spire Dome: a single slender living spire of twisted dark green and brown chitin, ridged like a horn and curving up to a point, glowing amber pores along it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `apex_spire_dome` (Apex Spire Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-126 Idle** (1082 characters, `prompt_sha256` `45c42ed13545e4eb16efcd2a614daaae0f5bdbb432b90cae01f3c7bcd6011634`):

```text
Apex Spire Dome: a single tall twisted living spire of dark chitin with three curving horn branches at its top and large glowing amber pods along it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The pods glow steadily and thin amber vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-127 Constructing** (1007 characters, `prompt_sha256` `73a2c46c0a6163afd587128e18ff6133a1d39540d8230892919ba211d221c965`):

```text
Apex Spire Dome: a single tall twisted living spire of dark chitin with three curving horn branches at its top and large glowing amber pods along it, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `infestation_nursery_dome` (Infestation Nursery Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-128 Idle** (1094 characters, `prompt_sha256` `17149f49e32eb6fe93422d3de560c76e8e0b47058eb059c8ed9a24773cacfbf1`):

```text
Infestation Nursery Dome: a single living nursery, a wide round fleshy mound, thick chitin lips around a green opening on top, small spore sacs on its sides, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The opening glows steadily and thin green vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-129 Constructing** (1015 characters, `prompt_sha256` `2a16b48989693740652374ba623af4f6b72fa56bc39be318eff61af809244c2c`):

```text
Infestation Nursery Dome: a single living nursery, a wide round fleshy mound, thick chitin lips around a green opening on top, small spore sacs on its sides, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `subterranean_network_dome` (Subterranean Network Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-130 Idle** (1104 characters, `prompt_sha256` `fe73ff624eb993a9611c3e2970c38fd9381871cc4057b8883ab87aade8d03654`):

```text
Subterranean Network Dome: a single living tunnel hub, a large hunched mound of dark brown chitin with a huge round toothed maw at its front, held open and glowing amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The maw glows steadily and thin vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-131 Constructing** (1035 characters, `prompt_sha256` `2467d198949c2d3aeb3475be21c155878a6e036040d463593cefd0fb0e88c7e6`):

```text
Subterranean Network Dome: a single living tunnel hub, a large hunched mound of dark brown chitin with a huge round toothed maw at its front, held open and glowing amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `behemoth_den_dome` (Behemoth Den Dome, Swarm, structure)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, breathing motion, pulsing size, swelling, shrinking, moving parts, rotating parts, antenna changing shape, floor, ground plane, cast shadow, horizon
```

**C-132 Idle** (1098 characters, `prompt_sha256` `ff5b208320429e39def54a461eef1d1bbf147984053ebd6263cb7043f3d11f3c`):

```text
Behemoth Den Dome: a single large living cavern mound of massive brown chitin plates, two huge curved tusks framing a dark cave mouth at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. The cave mouth glows steadily and thin vapour rises gently. Idle animation, one locked-off static shot: the camera never moves, zooms or drifts. A completely still building, fixed rigid geometry, no moving parts: shell, roof, antenna and pipes keep the same shape, size and place throughout. Only small ambient effects move: a steady glow, gentle vapour rising, small lights flickering. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**C-133 Constructing** (1022 characters, `prompt_sha256` `501af6a9041cdf8cdea57c004c9f310c92b756bcb2c9fea6be7551dfd3897d0f`):

```text
Behemoth Den Dome: a single large living cavern mound of massive brown chitin plates, two huge curved tusks framing a dark cave mouth at its front lit amber inside, one stationary building centred in frame and fully visible with empty space around it, no characters, no vehicles. Constructing animation, one locked-off static shot: the camera never moves, zooms or drifts. The finished building keeps its final shape, size and place in frame throughout while construction plays over it: holographic wireframe scaffolding shimmering around it and welding sparks along its seams, fading away toward the end. The last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```


## Appendix C: image prompts of the polish pins

#### PP-1 `mothership_carrier`

```text
Mothership Carrier: a single large golden carrier aircraft, a wide flat round disc with a low dome, a ring of glowing amber docking bays around its rim and a small cyan energy core glowing in the dome, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole carrier in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### PP-2 `saucer_interceptor`

```text
Saucer Interceptor: a single small golden drone aircraft, a smooth flat round disc with a small domed top, a glowing amber core in the dome and a ring of small fixed amber lights around its rim, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole drone in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

#### PP-3 `spore_matriarch`

```text
Spore Matriarch: a single manta-ray-shaped swarm beast, broad dark green chitin wings edged with glowing amber spore pods, a thin tail, two pale larvae on its belly, seen from above at a three-quarter angle, head toward the lower right, wings spread wide and motionless, the whole beast in the middle of the frame with wide margins, plain backdrop, lit softly from the front. One still picture in 16:9 landscape format: the whole subject centred in the frame with a clear margin on every side, nothing else in the picture, no floor, no cast shadow, no light shafts. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```


## Appendix D: polish clip prompts and negative prompts

### `mothership_carrier` (Mothership Carrier, Enclave, polish)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks
```

**PC-01 Idle** (1112 characters, `prompt_sha256` `63ab2d358eb28b43b3f37b333fa9c74c29e6a07257017657743dc9699d7844e1`):

```text
Mothership Carrier: a single large golden carrier aircraft, a wide flat round disc with a low dome, a ring of glowing amber docking bays around its rim and a small cyan energy core glowing in the dome, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole carrier in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the carrier keeps the same size and place in frame. The carrier hangs still in the air: it never turns, tilts or bobs, and only its rim bays and central core glow and blink softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**PC-02 Walk** (1005 characters, `prompt_sha256` `b861b18c946bb219dbee820b40c26f38a344a4933526b39dab3350fb1e69133d`):

```text
Mothership Carrier: the same large golden saucer carrier in slow, heavy level forward flight, its rim bays glowing, flying in place in the middle of the frame and fully visible, no other aircraft. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the carrier flies forward in place, as if held in a wind tunnel, keeping the same size, pose and place in frame. From the first frame to the last its rim bays glow bright and long thin vapour trails stream back from its rim toward the upper left, flickering at an even pace; no ground contact. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**PC-03 Attack** (903 characters, `prompt_sha256` `12fff19026767f61999ebb04eac2df930a5d163c5273c47b90d1e045a082ce5a`):

```text
Mothership Carrier: the same large golden saucer carrier launches tiny golden saucer drones from the glowing docking bays on its front rim. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the carrier keeps its place in frame, hovering. The docking bays on its front rim flash open and a quick stream of tiny golden saucer drones flies out of them, one after another, straight toward the lower right and out of the frame, then the bays dim and the carrier hovers in its starting pose. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `saucer_interceptor` (Saucer Interceptor, Enclave, polish)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, light streaks
```

**PC-04 Idle** (1105 characters, `prompt_sha256` `9eb5b0a642d67a8e54eb43cfa426ffa30bceb73cd8458dd5e318efbabab17dc7`):

```text
Saucer Interceptor: a single small golden drone aircraft, a smooth flat round disc with a small domed top, a glowing amber core in the dome and a ring of small fixed amber lights around its rim, held still, seen from above at a three-quarter angle looking down on its top, front toward the lower right, the whole drone in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the drone keeps the same size and place in frame. The drone hangs still in the air: it never turns, tilts or bobs, and only its amber core and small rim lights glow and blink softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**PC-05 Walk** (1011 characters, `prompt_sha256` `afa22c7dcf4b73e4f18d8f61f905048120c1391453f63801b73e140ad6f5305f`):

```text
Saucer Interceptor: the same small golden saucer drone in fast level forward flight, its rim lights glowing bright, flying in place in the middle of the frame and fully visible, no other aircraft. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the drone flies at full speed in place, as if held in a wind tunnel, keeping the same size, pose and place in frame. From the first frame to the last its rim lights blaze and long thin bright light trails stream back from its rim toward the upper left, flickering at an even pace; no ground contact. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**PC-06 Attack** (834 characters, `prompt_sha256` `633d681dd3ecce17458d856d4a952e1bbe479e8220dd126150c892493cea11d1`):

```text
Saucer Interceptor: the same small golden saucer drone fires two short amber energy beams forward from the front of its rim. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the drone keeps its place in frame, hovering. It fires forward: two short bright amber energy beams flash from the front of its rim straight toward the lower right and out of the frame, then the beams fade and it hovers in its starting pose. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `spore_matriarch` (Spore Matriarch, Swarm, polish)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, light shafts, tractor beam, beam of light from above, volumetric light, haze, flapping wings
```

**PC-07 Idle** (1041 characters, `prompt_sha256` `cc38a4c6c13b94cc23fab7e000696e83fe9391a552079754ef11ce7b0e352fe5`):

```text
Spore Matriarch: a single manta-ray-shaped swarm beast, broad dark green chitin wings edged with glowing amber spore pods, a thin tail, two pale larvae on its belly, seen from above at a three-quarter angle, head toward the lower right, wings spread wide and motionless, the whole beast in the middle of the frame with wide margins, plain backdrop, lit softly from the front. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the beast keeps the same size and place in frame. It holds still, wings spread: it never turns, tilts or bobs; only its amber spore pods pulse softly. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**PC-08 Walk** (931 characters, `prompt_sha256` `e61b3c2b178442ca328fafe6f42983539cf9e9f82f57adec570e3e4f689a87a0`):

```text
Spore Matriarch: the same huge winged beast gliding forward in place, its broad wings rippling in slow even waves, fully visible in the middle of the frame, no other creatures. Walk animation, one static tripod shot: the camera never moves, zooms or pans, and the beast glides forward in place, as if held in a wind tunnel, keeping the same size, place and three-quarter facing in frame: its broad wings ripple in slow even waves from the first frame to the last. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**PC-09 Attack** (833 characters, `prompt_sha256` `860d7f29df1915023065cecef7feb2352cce1adb55d972fdbf10177d0511c788`):

```text
Spore Matriarch: the same huge winged beast flings two small pale parasite larvae from under its belly toward the lower right. Attack animation, one static tripod shot: the camera never moves, zooms or pans, and the beast keeps its place in frame. It flings two small wriggling pale larvae from under its belly straight toward the lower right and out of the frame, then holds still in its starting pose. The plain backdrop stays unchanged throughout. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

### `brood_mite` (Brood Mite, Swarm, polish)

Negative prompt, the same for every clip of this identity:

```text
radiating stripes, sunburst, light rays, god rays, rays of light, stripes, spotlight beams, patterned background, gradient background, vignette, camera movement, zoom, dolly, push-in, pan, text, watermark, morphing, shape-shifting geometry, head turning, nodding, twitching, colour change
```

**PC-10 Idle** (1110 characters, `prompt_sha256` `6527e812b4417b934dc1902b448b8e658263968ddafe40bb6ad5a14680bc8684`):

```text
Brood Mite: a single small parasitic larva creature, a pale segmented grub-like body with dark chitin plates, short hooked legs and two curved needle claws at its front, crouched still and twitching, seen from above at a three-quarter angle, its front toward the lower right, whole in the middle of the frame, on a plain backdrop, lit softly from the front, no other creatures. Idle animation, one static tripod shot: the camera never moves, zooms or pans, and the larva keeps the same size, pose and place in frame. It crouches as still as a statue: its body, head, legs and claws never move, turn or nod; its colours and light never change. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

**PC-11 Walk** (1033 characters, `prompt_sha256` `a693e4e7b7ab8879635c840e306466ab7dbbcba898c75f587681ddf4add1c3df`):

```text
Brood Mite: the same small parasitic larva scuttling quickly forward on its hooked legs, staying in place in the middle of the frame and fully visible, no other creatures. Walk animation, one static tripod shot: the camera never moves, zooms or pans. The larva scuttles on a treadmill that holds it in place: its short hooked legs clearly lift and step in quick turns at an even pace from the first frame to the last, while its body and claws stay at exactly the same place, size and three-quarter facing in frame; it never moves forward, back or toward the camera. The plain backdrop stays unchanged. Seamless loop: the last frame matches the first. Stylized hand-painted 3D character, painterly sci-fi aesthetic with crisp rim lighting, on a solid flat rose-magenta chroma-key background (#FF00AA), evenly lit from edge to edge, with no floor, no shadow, no gradient, no vignette and no reflections; the subject lit by neutral white light from the front, 3/4 isometric front view, glowing cyan/amber energy cores, bold proportions.
```

