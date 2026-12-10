# Blueprint: The Nocturne Coven, a Fourth Faction Derived From the Zerg Rows

The owner's goal (chat, 2026-12-09): the **Nocturne Coven** becomes the game's fourth faction, on the same footing as
the Automaton Directorate, the Cosmic Enclave and the Sylvan Swarm. Like the Swarm it is a StarCraft II Zerg analogue
(patch 5.0.14), "also a Zerg replacement", with its own identities and look: vampires, gargoyles, bone, blood and
necromancy.

This plan does four things:

- **One source of Zerg truth.** It makes the Coven's rows *derived* from the Swarm's in the catalog loader. The
  Coven never holds a second copy of a Zerg value (D-1).
- **The Coven's identities.** It maps every Coven identity onto its Swarm twin and its 5.0.14 analogue. It takes 33
  identities from branch `feat/nocturne-coven-faction` and designs the 9 that branch lacks (§4).
- **Media.** It decides how the Coven's media enter, given that the branch's clips sit on the old slate backdrop
  and the media pipeline is moving to grey plus ML matting (§7, D-7 to D-9).
- **Packages.** It splits the work into packages for one implementation agent each, with tests, gate tiers, the
  golden and checksum impact, and the throughput impact (§9 to §12).

A full plan is required (charter §6): a new catalog mechanism, a new faction across several packages, and media.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-09 against `main` at
`3d0121e5` (checksum schema 83). It changes no code.

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows each merge.
- In this period the owner answers in chat. Every owner decision is in §15 with a recommended default, and nothing
  is filed under `docs/questions/`.

---

## Contents

1. [What exists today](#1-what-exists-today)
2. [Requirements and charter mapping](#2-requirements-and-charter-mapping)
3. [Design decisions](#3-design-decisions)
4. [The roster: every Coven identity and its Zerg analogue](#4-the-roster-every-coven-identity-and-its-zerg-analogue)
5. [The derivation file](#5-the-derivation-file)
6. [Cross-faction behaviour: two Zerg factions in one match](#6-cross-faction-behaviour-two-zerg-factions-in-one-match)
7. [Media](#7-media)
8. [Tests](#8-tests)
9. [Work packages](#9-work-packages)
10. [Golden replays and the checksum](#10-golden-replays-and-the-checksum)
11. [Throughput](#11-throughput)
12. [Gate tiers per package](#12-gate-tiers-per-package)
13. [Stop rules](#13-stop-rules)
14. [Risks](#14-risks)
15. [Decisions for the owner](#15-decisions-for-the-owner)
16. [Out of scope and recorded decisions](#16-out-of-scope-and-recorded-decisions)

---

## 1. What exists today

### 1.1 The three factions on `main`

`assets/catalog/factions.ron` declares three factions, 8 weapon classes and 6 armour classes:

| Faction | ID | Weapon classes | Armour classes |
|---|---:|---|---|
| `automaton_directorate` | 0 | 0, 1, 2 | 0, 1 |
| `cosmic_enclave` | 1 | 3, 4 | 2, 3 |
| `sylvan_swarm` | 2 | 5, 6, 7 | 4, 5 |

These IDs are hashed into the checksum: a unit's weapon class and each player's researched levels. The file says so:
"changing, reusing or reordering one is a checksum-schema event". **Adding** an unused ID is not.

**Only the Automaton Directorate is playable.** `start_loadouts.ron` has `standard_automaton` and showcase
loadouts, and every scenario uses Automaton loadouts. Q0182 (closed 2026-12-05) keeps the Swarm and the Enclave
non-selectable until their media exist. The client admits an identity only if its atlas holds every state the
simulation publishes for it (`crates/client/tests/runtime_media_tests.rs`, `presentable_*`).

So "available from the start like the other three" is read here as: **on the same footing as the others**. The
Coven lives in the shipped catalog with no unlock or campaign gate. It becomes selectable in match setup when every
identity it can field has real media, under the same rule as the Swarm. The owner confirms this reading in O-1.

### 1.2 The Sylvan Swarm, the Coven's mechanical source

The Swarm is the project's Zerg. Every row carries `sc2_analogue` and cites 5.0.14 game data (SC2GameData
`5444e12f13`; layers `core`, `liberty`, `swarm`, `voidmulti`) in its comments. Census at `3d0121e5`:

| Kind | Rows | IDs | Lines (approx.) |
|---|---:|---|---:|
| Units | 24 | 3, 33–46, 48–56 | 2,700 |
| Structures | 18 | 130–147 (the Creep Tumor analogue `moss_seedpod_dome` is 147) | 1,300 |
| Upgrades | 29 | 54–80, 82 (81 is retired: "5.0.14 has no such research") | 900 |

Swarm rows refer to each other by slug in 12 kinds of field. Counted over the shipped rows:

- `requires_structures` 50, `researched_at` 29, `into` 18, `unit` 16, `via` 15, `researches_upgrades` 13,
  `target_slug` 13;
- `excludes` 6, `trains_units` 3, `larva` 3, `requires_any_structure` 2, `structure` 1.

These references are the hard part of any second Zerg faction: each must point at the Coven's own twin.

**Mechanics the Swarm carries, all data-driven:**

- creep sources (`creep_rules.ron`, by source name) and placement on and off creep;
- larva, eggs and Inject Larva;
- unit morphs through cocoons, the half-supply Zergling pair, broodling death spawns of structures;
- the Lurker's burrowed mode and the tumor's burrow;
- the Overlord's transport morph and the Nydus analogue;
- spells (Fungal Growth, Abduct, Blinding Cloud, Neural Parasite, Transfusion);
- autocasts and regeneration.

**In-flight Zerg plans** will change Swarm rows after this plan is written:

- [`2026-12-08-zerg-burrow`](2026-12-08-zerg-burrow.md): a Burrow research and burrowed modes for nine units;
- [`2026-12-08-control-spells`](2026-12-08-control-spells.md): the rest of its rows.

A second, copied Zerg faction would have to repeat each of these changes by hand (§3, D-1).

### 1.3 Branch `feat/nocturne-coven-faction`

The branch has 21 commits on base `ed47e1ea` (2026-11-28), 958 commits behind `main`. **It is not merged** (owner):
the catalog schema has moved on, and the branch's IDs collide with `main`'s. For example, its `unit_type_id` 49 to
56 are now Swarm cocoons, larva and the transport Overlord.

**Commit `60bdd870` (catalog):**

- faction 3 `nocturne_coven`, accent `(190, 30, 60)`, lore "Risen zombies, gothic vampires, stitched flesh-golems
  and nocturnal crypt horrors.";
- weapon classes 8 to 10 and armour classes 6 and 7;
- a `standard_nocturne_coven` loadout (town hall `crypt_citadel`, 6 `ghoul_thrall`);
- 16 units, 17 structures and 30 upgrades.

The rows are copies of the Swarm rows of that date, renamed. Their `lore` and `veo_prompts` are still the Swarm's
texts word for word. The Ghoul Thrall's lore, for example, is "Industrious giant iridescent ant worker". So the
branch supplies **slugs, display names, the faction line and the looks in its keyframes**, and no usable lore or
prompt text.

**The 20 media commits:**

- **33 keyframes** (`assets/ai_keyframes/<slug>_idle.png`): 32 at 1280×720 and one at 1376×768
  (`dread_gargoyle`).
- **67 clips** (`assets/videos/<slug>_<state>.mp4`): "Omni 1.2 Flash", H.264 1280×720 `yuv420p`, BT.709 `tv`,
  24 fps, 94 to 96 frames, with an AAC track.

Measured for this plan on frames of `ghoul_thrall`, `crypt_citadel` and `dread_gargoyle`: every clip and keyframe
sits on the **old dark slate-indigo backdrop**. Corner pixels run from (0, 3, 10) to (25, 33, 49) sRGB, a vignette
around `#0B101B` to `#192131`. That is not the magenta key and not the grey backdrop.

**No ledger line, generator record or prompt** exists for any of them:

- `docs/evidence/veo/ledger.jsonl` has 0 Coven lines.
- The clips were made in an outside tool, in worktree `~/scratch/nocturne-coven-wt`, which no longer exists.
- `~/scratch/video-qa/flow-driver/*.json` holds only the grey pilot's prompts.

**The owner's verdicts.** `~/scratch/video-qa/reviews.json` (the owner's review tool, `server.py` entry
`nocturne_coven`) records the owner's verdict on 48 of the 67 clips:

- 32 approved;
- 9 minor, i.e. acceptable with a note;
- 7 redo:
  - `blighted_bloater` × 3: wrong direction;
  - `grave_burrower` × 3: "Background isn't a solid color.";
  - `dread_gargoyle_walk`: too similar to Idle.

19 clips have no verdict. §4 lists the verdict of every clip.

The grey pilot also used two Coven designs, `dread_gargoyle` and `flesh_forge`, regenerated on grey. Those exist
only in scratch (grey plan D-10).

### 1.4 The media pipeline is changing

Plan `2026-12-09-grey-backdrop-ml-matting` (not yet on `main`; link it when it merges) lives on branch
`t3/grey-backdrop-matting-plan`, not yet on `main`. It replaces the magenta key and matte v4 with a flat `#808080`
backdrop and ML alpha (BiRefNet or MatAnyone 2) imported as **plates**.

- **Built on that branch:** WP-A (the plates import, `--plates`, provenance format 4, `ExternalClip`) and WP-C (the
  client's straight-alpha path in the glass bubble).
- **Run:** WP-1 (the pilot in the client).
- **Waiting:** the owner's Step 1 verdict.
- **Not built:** WP-T (the matting tool in the repository) and WP-H (hand-in v2 for Flow clips, style generation
  `g3`, `routes`).

On `main` today:

- `media_style.ron` `style.current` is `g2`: a magenta key, with `g1` an earlier magenta wording.
- The slate look has no style generation.
- The 39 shipped atlases are opaque slate images, and none is keyed.

**What follows for the Coven.** The Coven's clips can enter the shipped game only through the grey plan's intake
(WP-H), the only route that records an outside Flow clip truthfully. The opaque slate route of the 39 legacy
atlases has no hand-in path for an outside clip. Plan 39 (truthful provenance) forbids relabelling one as a Veo
download.

---

## 2. Requirements and charter mapping

| Requirement | Charter | Where |
|---|---|---|
| Coven unit mechanics are SC2 5.0.14 Zerg values with cited sources | §8 | D-1, §4 (each row's source is its Swarm twin, whose comments cite 5.0.14) |
| No Coven identity in production Rust; the faction is added with zero code changes to identities | §3.3, C5, C6 | D-1, D-2 (the derivation mechanism names no identity; the Coven is data) |
| Catalog read at run time; add, remove or rebalance without recompiling | §3.3, `runtime_catalog_tests.rs` | D-2, T-D7 |
| Capability-driven mechanics, never branching on a type | §3.3 | D-1 (derived rows carry the same capabilities) |
| Bit-identical simulation on every target; goldens unchanged unless planned | §3.1 | §10 |
| Every target ≥ 25 ticks/s in the release benchmark | §3.1 | §11 |
| Real media only; a blocked tool, key or asset stops the work | §1.2 | §7, §13 |
| Typed `thiserror` errors in library crates, no `unwrap`, functions ≤ 100 lines, `//!` docs | §1.1, §2 | WP1 |
| Unit and integration tests for every subject; catalog of tests covers new paths | §4, C15, C22 | §8, §12 |
| Owner decisions written down with defaults | §8, memory note (owner answers in chat) | §15 |

---

## 3. Design decisions

### D-1. One source of Zerg truth: the Coven is derived, not copied

There are two sound ways to give a second faction the same mechanics.

| | **(A) Copied rows + parity test** | **(B) Derived rows (chosen)** |
|---|---|---|
| What is authored | 71 full rows (about 4,900 lines) under the Coven's slugs and IDs, every value and citation repeated | One derivation file: per identity its slug, ID, display texts, look and prompts (about 1,200 lines) |
| Where the Zerg numbers live | Twice | Once, in the Swarm rows |
| A Zerg fix (bug register, in-flight burrow and spells plans) | Must be made twice; a parity test catches a forgotten copy | Reaches the Coven by construction |
| A deliberate Coven deviation | Edit the Coven row, allow-list it in the parity test | Not possible until an override mechanism is planned (out of scope, §16) |
| New code | A parity test only (it still needs the reference remapping of D-3, in test code) | The derivation in the loader (D-2, D-3) |
| Golden and checksum risk | None for existing worlds | None for existing worlds (§10) |

**(B) is chosen.**

- Charter §8 binds both factions to the same 5.0.14 values. A second copy is therefore only a second place for the
  same truth to drift.
- Plan (A) still needs the remapping logic, only in a test. So it does the same intellectual work and keeps the
  duplication.
- The cost of (B) is coupling: rebalancing a Swarm row rebalances its Coven twin. That is exactly what charter §8
  asks for. If the owner ever wants the Coven to deviate, an `overrides` mechanism is a later plan. It is recorded
  as out of scope (§16) and in O-2.

### D-2. The mechanism: `assets/catalog/faction_derivations.ron`, applied at load before validation

The new catalog file holds a list of derivations. Each derivation names a target faction, a source faction, and a
total map from every source row to its target identity (§5).

- **Where it runs.** `RuntimeCatalogs::load_from_directory` parses `units.ron`, `structures.ron` and `upgrades.ron`
  into their raw definition types as today. It then reads `faction_derivations.ron` and appends one derived raw
  definition per mapped source row. Only after that does it resolve and validate as today.
- **Same validation.** Every derived row passes exactly the checks an authored row passes: slugs, IDs, footprints,
  creep sources, morph chains and the rest. The derivation adds no second validator.
- **File order.** The derivation file is read after `factions.ron` (it names factions and classes) and before the
  resolution of `units.ron`.
  - **Verify** in WP1 where `UnitCatalog::from_ron_str_bundle` turns raw definitions into resolved archetypes. The
    derivation must sit between the two.
- **Embedded copy for wasm.** `sim_fixtures` gains `FACTION_DERIVATIONS_RON` (`include_str!`), so the golden replay
  on `wasm32-wasip1` loads the same catalog.
- **Defaults.** An absent file is an error, like every other catalog file. "No derivation" is an empty list.
- **Format.** Strict RON with `deny_unknown_fields` and `format_version: 1`.
- **Charter.** The mechanism names no faction, unit or class (C5), and the Coven is data (C6).

### D-3. Reference remapping by an exhaustive, typed visitor

A derived row is its source row with:

- its identity fields replaced (D-4);
- every slug reference to a row **of the source faction** replaced by that row's target slug;
- every weapon or armour class of the source faction replaced by its target class.

A reference to a row or class of any other faction passes through unchanged, as in the 6 `excludes` that name
Enclave identities. A reference to a source-faction row that the map lacks is an error.

**Exhaustive by construction.** Each raw definition type implements
`fn remap(&mut self, map: &DerivationMap) -> Result<(), FactionDerivationError>`. It destructures `self`
**without `..`**, so a field added to any raw type later fails to compile until its author decides whether it
holds a reference. This is the reason for a typed visitor over a text substitution on RON values: the compiler
enforces completeness. It is also the teaching point of the module's `//!` doc.

Nested types (weapons, abilities, morphs, modes, larva specs, death spawns, transports, hangars, upgrade effects)
each get their own `remap`.

**Errors** (`FactionDerivationError`, `thiserror`, carried in `SimCoreError` and surfaced as
`CatalogLoadError::Invalid { path: faction_derivations.ron }`):

| Variant | When |
|---|---|
| `UnknownFaction { faction }` | The source or target faction is not in `factions.ron` |
| `SourceIsDerived { faction }` | A derivation's source is itself derived. No chains: one level keeps the model obvious |
| `UnmappedSourceRow { source, slug }` | A unit, structure or upgrade of the source faction has no entry. The map is **total**, so a new Swarm row fails the load until the Coven names its twin (§14 R-2) |
| `UnknownSourceRow { slug }` | An entry names a row that is not in the source faction |
| `DuplicateTarget { slug \| id }` | A target slug or ID is used twice, or by an authored row |
| `UnmappedClass { class }` | A source-faction weapon or armour class has no target class |
| `ClassOfWrongFaction { class }` | A target class is not declared for the target faction in `factions.ron` |
| `UnresolvedReference { row, field, slug }` | A reference to a source-faction row survives remapping. This is an internal invariant check, and the error makes a bug loud |

### D-4. What a derived row may change: identity and presentation, nothing mechanical

The identity patch is a typed struct whose fields are the only things a derived row authors.

- **Identity:** `slug`, the type ID (`unit_type_id`, `structure_type_id` or `upgrade_id`), `display_name`, `lore`
  (for structures `lore_description`), and `sc2_analogue` (for structures, the same field if the structure type has
  one; **verify**).
- **Display texts with no mechanical key:** weapon `name`s and ability display names, given as maps from the
  source text to the Coven text (`weapon_names: {"Scythe Slash": "Grave Claws"}`).
  - WP0 classifies every string field of the raw types as **display** (patchable), **key** (inherited: mode `name`
    used by `mode_name`, effect-tree and status names, autocast `name` if any code matches it) or **reference**
    (remapped).
  - A key is never patched. **Verify** whether ability `name` is display-only. The autocast `name` ("Building
    Attack") and mode names are suspected keys.
- **Presentation:** `silhouette`, `effects` (the weapon travel, impact and splash looks), `showcase_hero` and
  `showcase_order`, and `veo_prompts`.
- **Everything else is inherited.** That covers shape, mover, attributes, vitals, regeneration, speeds, radii, push
  priority, sight, costs, supply, build times, weapons' numbers, capabilities, abilities' numbers, morph timings,
  modes, creep sources, footprints, placement, larva and death spawns.

The patch type has no field for any of these, so the derivation file cannot express a mechanical change.

### D-5. IDs for the Coven

| Kind | Range | Why |
|---|---|---|
| Faction | 3 | Next unused |
| Weapon classes | 8, 9, 10 (melee, missile, flyer) | Next unused, same order as the Swarm's 5, 6, 7 |
| Armour classes | 6, 7 (ground, flyer) | Next unused |
| Units | 57–80 (24 rows) | Unit IDs 1–56 are used and 57–100 are free. One block keeps a Coven unit recognisable by ID |
| Structures | 148–165 (18 rows) | Structure IDs run 101–147 (plus 7); next free block |
| Upgrades | 83–111 (29 rows) | 82 is the last used; 81 stays retired (never reuse an ID) |

The branch's IDs (units 49–64, structures 147–162, upgrades 84–112) are **not** reused, because they collide on
`main`. Unit and structure IDs share one `UnitTypeId` space (`UnitTypeId(7)` is the Foundry Core Dome), so the two
blocks must not overlap. They do not.

### D-6. Creep is shared, and so is its look

In 5.0.14, creep is not owned. Any Zerg unit with a creep speed multiplier is faster on any creep, its own or an
enemy's, and a Zerg structure that requires creep may stand on any creep.

`main` models creep the same way: one world layer, with knowledge per player for presentation only
(`crates/sim_core/src/creep.rs`, `creep/knowledge.rs`). So Coven and Swarm creep are the same substance with no
code change.

`creep_look.ron` has one look (SC2's purple-brown film) and "names no unit, structure or faction". A Coven-specific
creep look ("blight") would need to know which faction's source made each cell: a new owner field per cell, a
presentation mechanic and a plan of its own. **Default: the shared look** (O-8). The Coven's blood-and-bone
identity is carried by its units, structures and effects.

### D-7. The Coven's media enter through the grey plan's intake, never as new opaque slate atlases

Three routes exist for the branch's slate clips:

| Route | What happens | Verdict |
|---|---|---|
| **(a) Opaque slate atlases now** | Bake the clips opaque, like the 39 legacy atlases | **Rejected.** `main` has no truthful intake for an outside clip on the slate look. `import-handin` is Veo-only, requires the composed prompt, and requires 1280×720 PNG pins. It would add 33 identities that the grey re-bake must later redo. It would also put new opaque atlases into a roster the landing plan's S-6 is trying to make fully matted |
| **(b) Matte the slate clips** with the grey plan's alpha tool and import them as plates | The owner keeps the clips they like. The matte removes the slate, so the look joins the matted roster | **Preferred, if experiment E-1 passes** (D-8) |
| **(c) Regenerate on grey** from the branch keyframes as design references, through the owner's Flow pipeline | One uniform look, made the way the rest of the roster will be made | **The fallback** for every clip E-1 refuses or the owner marked redo, and for every identity without a clip |

**Default: (b) where E-1 and the owner accept a clip, (c) for the rest** (O-5).

Every atlas, from either route, enters through the grey plan's **hand-in v2** (WP-H): `ExternalClip` origin,
generator and model recorded, plates verified (P-1 to P-8), `audit-media --strict`. No Coven media work starts
before WP-H is on `main` (§9 dependencies).

### D-8. Experiment E-1: can the plates route take a slate clip?

The plates route was measured only on grey (pilot v4) and magenta (pilot v3 comparison). A slate backdrop differs in
two ways:

- it is dark, so the decontamination `F = (C − (1−α)·B)/α` divides out a small `B`. That is well conditioned;
- several Coven subjects are themselves dark: the black-stone gargoyle, the dark citadel spires and the purple
  hood. The haze pass, which gates by OKLab distance to the backdrop, may read dark subject pixels as backdrop.
  That is P-6's failure ("kept backdrop") turned round, and it would show up as P-5 ("far transparent") or as holes
  in the sheet.

**E-1** runs the grey plan's alpha source on six branch clips chosen to span the hard cases:

| Clip | Why |
|---|---|
| `dread_gargoyle_idle` | Dark subject on dark ground, thin wing membranes |
| `vampire_bat_fiend_attack` | Thin wings in motion, red glow |
| `crypt_citadel_idle` | Dark structure, many thin spires, red glow |
| `ghoul_thrall_walk` | Pale subject, cyan crystal glow (a glow edge) |
| `necro_acolyte_attack` | Dark purple robe, green spell glow reaching outward |
| `blood_well_idle` | Swirling green and red liquid, a structure with a wide footprint |

- **Tool.** The tool is `tools/matting/` once the grey plan's WP-T has built it. Before that, E-1 may run the scratch
  pipeline of the grey pilot, as evidence only. No atlas made from a scratch run is committed.
- **Backdrop.** The backdrop model is the grey plan's quadratic fit per frame, unchanged.
- **Acceptance.** Every P-check passes at the grey plan's committed limits, with **no limit changed for slate**:
  `plates.max_far_transparent_ppm` 2000, `plates.max_kept_backdrop_ppm` 1000, and P-3 and P-7 as committed. Then the
  owner accepts the plated contact sheet and the in-client capture: today's glass with the alpha path, grey plan
  WP-C, at default and minimum zoom.
- **Outcome.**
  - **Pass:** route (b) applies to every branch clip the owner approved or marked minor. Each clip is still
    checked by P-1 to P-8 at bake, and a clip that fails is regenerated by route (c), never re-matted with looser
    limits.
  - **Fail:** route (c) for all. That is recorded, and no slate-specific matting work is planned (S-3).

Cost: CPU only. The grey plan measured about 10 minutes per clip on the owner's 24-core machine. No money is spent
and the ledger does not change.

### D-9. Truthful records for clips whose prompts are lost

The branch clips have no recorded prompt, no keyframe generator and no generation date beyond their commits
(2026-11-28 and 2026-11-29). Hand-in v2 records what is known and says plainly what is not:

- `origin: ExternalClip`;
- generator "Google Flow", model "Omni 1.2 Flash";
- the source blob: the branch commit and the git blob SHA of the clip and its keyframe;
- `prompt: NotRecorded`, with the reason "made outside the project; prompt not kept".

The grey plan's Amendment 1 already records the v3 pilot rows with `prompt_sha256: None`. This plan asks hand-in v2
to support that state for shipped media too, as a typed value and not an empty string (WP-H scope; O-7).

The catalog's `veo_prompts` for these identities are written from the keyframes, as the look a regeneration would
ask for (§4.3). They are never presented as the prompt of the branch clip.

### D-10. Playable only when complete; one invariant test guards it

`standard_nocturne_coven` and a Coven scenario land in the **last** package (WP-P), when every identity the Coven
can field is presentable. A new test makes this a rule of the data, not a convention.

**T-P1:** for every start loadout in `start_loadouts.ron`:

1. take the closure of identities its faction can field: the town hall and loadout units, then everything their
   `trains_units`, `larva` morphs, `morphs`, `death_spawn`s, structure placements, mode switches and spawns reach;
2. assert every identity of that closure is presentable with the shipped media.

The same test also pins Q0182 for the Swarm. A `standard_swarm` loadout added before its media fails it.

---

## 4. The roster: every Coven identity and its Zerg analogue

**Sources.**

- *Mechanics:* the Swarm twin's row on `main`, whose comments cite SC2GameData 5.0.14 (`5444e12f13`) by layer and
  line. The Coven row inherits it exactly (D-1).
- *Analogue:* the twin's `sc2_analogue`, which the Coven row restates in its own words.
- *Identity:* the branch's slug and display name.
- *Look:* the branch keyframe (a contact sheet of all 33 is made in WP0 under `~/scratch/coven/`).

**Clip verdicts** come from the owner's `reviews.json`:

- **A** approved;
- **m** minor, accepted with a note;
- **R** redo;
- **—** no verdict;
- **×** no clip.

The states needed are the ones `publishable_actions` gives the Swarm twin today:

- Idle always;
- Walk if mobile;
- Attack if mobile and armed;
- Cast for a harvester or builder;
- Constructing for a structure a same-faction builder can raise.

WP0 confirms each row against `crates/sim_core/src/published_actions.rs` (**verify**).

### 4.1 Units (24)

| ID | Coven slug | Display name | Swarm twin | 5.0.14 analogue | States needed | Branch clips (I/W/A) |
|---:|---|---|---|---|---|---|
| 57 | `ghoul_thrall` | Ghoul Thrall | `nectar_worker` | Drone | I W A C | A A A, **Cast ×** |
| 58 | `crypt_stalker` | Feral Ghoul | `razor_mantis` | Zergling | I W A | A A A |
| 59 | `blighted_bloater` | Blighted Bloater | `volatile_tick` | Baneling | I W A | R R R (wrong direction) |
| 60 | `necro_mortar` | Plague Mortar | `mortar_stag` | Ravager | I W A | A m A |
| 61 | `bone_juggernaut` | Bone Juggernaut | `rhino_beetle` | Roach | I W A | A m A |
| 62 | `blood_spitter` | Gargoyle Fiend | `thorn_viper` | Hydralisk | I W A | A A A |
| 63 | `grave_burrower` | **Grave Wyrm** (branch: "Crypt Fiend"; O-3) | `burrow_scorpion` | Lurker (+ burrowed mode) | I W A + mode | R R R (backdrop not solid); **mode ×** |
| 64 | `vampire_bat_fiend` | Vampire Bat-Fiend | `sonic_bat` | Mutalisk | I W A | A m A |
| 65 | `dread_gargoyle` | Dread Gargoyle | `sky_leviathan` | Corruptor | I W A | A R A |
| 66 | `dread_nosferatu` | Dread Nosferatu | `spore_matriarch` | Brood Lord | I W A | A m A |
| 67 | `abomination_behemoth` | Abomination Behemoth | `stag_behemoth` | Ultralisk | I W A | A A A |
| 68 | `vampire_matriarch` | Vampire Matriarch | `hive_matron` | Queen | I W A | A m A |
| 69 | `necro_acolyte` | Necromancer Acolyte | `mycelium_shaman` | Infestor | I W | A A (+A unused) |
| 70 | `spectral_lasher` | Chain Wraith | `tongue_chameleon` | Viper | I W | — — (+— unused) |
| 71 | `soul_lantern` | Soul Lantern | `amber_pollen_dome` | Overlord | I W | — — |
| 72 | `blood_batling` | Blood Batling | `brood_mite` | Broodling | I W A | — — — |
| 73 | `soul_ferry` | Soul Ferry (new) | `amber_ferry_dome` | Overlord with Ventral Sacs (transport) | I W | × |
| 74 | `crypt_grub` | Crypt Grub (new) | `grove_larva` | Larva | I W | × |
| 75 | `burial_shroud` | Burial Shroud (new) | `grove_larva_egg` | Egg | I | × |
| 76 | `blighted_bloater_shroud` | Bloater Shroud (new) | `baneling_cocoon` | Baneling Cocoon | I | × |
| 77 | `necro_mortar_shroud` | Plague Mortar Shroud (new) | `ravager_cocoon` | Ravager Cocoon | I | × |
| 78 | `grave_burrower_shroud` | Grave Wyrm Shroud (new) | `lurker_egg` | Lurker Egg | I | × |
| 79 | `dread_nosferatu_shroud` | Nosferatu Shroud (new) | `brood_lord_cocoon` | Brood Lord Cocoon | I | × |
| 80 | `soul_ferry_shroud` | Soul Ferry Shroud (new) | `amber_ferry_cocoon` | Transport Overlord Cocoon | I | × |

**Mapping notes.**

- **Two oddities on the Swarm side carry over.**
  - The Roach analogue `rhino_beetle` has unit ID 3, a legacy hero ID. It is a Swarm row, so its twin
    `bone_juggernaut` gets 61 in the Coven block.
  - Its Swarm display name is "Bombardier Rhino-Beetle".
- **The branch roster maps 1:1 onto the Swarm's 16 combat, worker and supply units.** The order of its rows and
  its `sc2_analogue` strings confirm this.
- **The 8 rows the branch lacks** are new since its base:
  - the transport Overlord and its cocoon;
  - the larva and the egg;
  - four morph cocoons.

  They are given a **shroud** idiom: a body wrapped for burial that splits open. This is the Coven's equivalent of
  Zerg cocoons. Their looks are proposals (O-4).
- **`blood_spitter` is the Hydralisk analogue** although its keyframe shows wings. It is a ground mover, inherited.
  Its look reads as a crouching gargoyle that spits blood, and the folded wings are kept. A regeneration (route c)
  prompts "wings folded, never flying".
- **`vampire_matriarch` (Queen) is a ground mover** although she has wings. Her Walk clip (minor, "too similar to
  idle") is accepted by the owner.
- **The rename of "Crypt Fiend"** (O-3). "Crypt Fiend" is the proper name of a unit in another studio's RTS
  (Warcraft III's Undead). The project's rule against recreating another game's identities applies, so the name
  becomes "Grave Wyrm". That also matches the keyframe, a burrowing bone serpent. The generic folklore words
  ghoul, gargoyle, vampire, abomination and necromancer stay.

### 4.2 Structures (18)

Each needs Idle and Constructing. The two crawlers are immobile and publish no Attack, so the branch's
`bone_turret_attack` and `gargoyle_perch_attack` are unused (**verify** in WP0).

| ID | Coven slug | Display name | Swarm twin | 5.0.14 analogue | Branch clips (I/C) |
|---:|---|---|---|---|---|
| 148 | `crypt_citadel` | Crypt Citadel | `ancient_tree_dome` | Hatchery | A m |
| 149 | `vampire_keep` | Vampire Keep | `canopy_grove_dome` | Lair | — — |
| 150 | `cathedral_of_night` | Cathedral of Night | `primal_world_tree_dome` | Hive | — — |
| 151 | `blood_well` | Blood Well | `spore_vent_dome` | Extractor | A m |
| 152 | `graveyard_pit` | Graveyard Pit | `spawning_hollow_dome` | Spawning Pool | A m |
| 153 | `alchemical_ossuary` | Alchemical Ossuary | `metamorphic_chamber_dome` | Evolution Chamber | — — |
| 154 | `bone_turret` | Bone Spine Turret | `thorn_lasher_dome` | Spine Crawler | A m |
| 155 | `gargoyle_perch` | Gargoyle Perch | `spore_spire_dome` | Spore Crawler | — — |
| 156 | `flesh_forge` | Flesh Forge | `carapace_mound_dome` | Roach Warren | — — |
| 157 | `plague_vat` | Plague Vat | `caustic_nursery_dome` | Baneling Nest | × (keyframe only) |
| 158 | `gargoyle_rookery` | Gargoyle Rookery | `spine_den_dome` | Hydralisk Den | × (keyframe only) |
| 159 | `catacomb_shaft` | Catacomb Shaft | `burrow_spire_dome` | Lurker Den | × (keyframe only) |
| 160 | `belfry_spire` | Belfry Spire | `chitin_spire_dome` | Spire | × (keyframe only) |
| 161 | `blood_belfry` | Blood Belfry | `apex_spire_dome` | Greater Spire | × (keyframe only) |
| 162 | `necromancy_sanctum` | Necromancy Sanctum | `infestation_nursery_dome` | Infestation Pit | × (keyframe only) |
| 163 | `shadow_tunnel` | Shadow Tunnel | `subterranean_network_dome` | Nydus Network | × (keyframe only) |
| 164 | `abomination_vault` | Abomination Vault | `behemoth_den_dome` | Ultralisk Cavern | × (keyframe only) |
| 165 | `grave_cairn` | Grave Cairn (new) | `moss_seedpod_dome` | Creep Tumor (+ burrowed mode) | × |

### 4.3 Looks of the nine new identities and the lore line of every row

WP2 writes `lore` and `veo_prompts` for all 42 rows from what each keyframe shows. They follow the Swarm media plan's
house rules §5.2 and the grey plan's g3 wording:

- one subject, three-quarter view facing lower right;
- opaque parts only;
- no smoke reaching the frame edge;
- no names from the reference game in any prompt.

The nine new looks (O-4):

| Slug | Look |
|---|---|
| `soul_ferry` | A larger soul lantern of black iron with a ribbed bone cage slung beneath it, pale green soul-fire inside |
| `crypt_grub` | A pale, fat grave maggot with dark red veins and a small hooked mouth, crawling low |
| `burial_shroud` | An upright bundle of grey burial cloth bound with dark cord, a faint red pulse through the weave |
| `blighted_bloater_shroud`, `necro_mortar_shroud`, `grave_burrower_shroud` | The burial-shroud idiom at each twin's size: a cloth-bound bundle with bone ribs pressing through, the colour of its unit's glow seeping at the seams |
| `dread_nosferatu_shroud`, `soul_ferry_shroud` | The same, for air cocoons: a cocoon of black bat-wing membrane hanging in the air |
| `grave_cairn` | A low heap of dark skull-stones with a red rune at its centre; burrowed, it sinks to a flat ring of stones |

### 4.4 Upgrades (29)

The mechanics are the Swarm twin's. The display names are themed, so the Coven does not show SC2's research names:
the Swarm currently does, and the Coven need not. Slugs are themed too, because upgrade slugs are global. The `name`
field equals the slug, as in every row.

| ID | Coven slug | Display name | Swarm twin |
|---:|---|---|---|
| 83–85 | `coven_melee_attacks_1..3` | Bone Claws Level 1–3 | `melee_attacks_1..3` |
| 86–88 | `coven_missile_attacks_1..3` | Blood Spit Level 1–3 | `missile_attacks_1..3` |
| 89–91 | `coven_ground_carapace_1..3` | Grave Hide Level 1–3 | `ground_carapace_1..3` |
| 92–94 | `coven_flyer_attacks_1..3` | Night Talons Level 1–3 | `flyer_attacks_1..3` |
| 95–97 | `coven_flyer_carapace_1..3` | Leathern Wings Level 1–3 | `flyer_carapace_1..3` |
| 98 | `bloodrush` | Bloodrush | `metabolic_boost` |
| 99 | `frenzied_hunger` | Frenzied Hunger | `adrenal_glands` |
| 100 | `rolling_rot` | Rolling Rot | `centrifugal_hooks` |
| 101 | `marrow_stride` | Marrow Stride | `glial_reconstitution` |
| 102 | `grave_crawl` | Grave Crawl | `tunneling_claws` |
| 103 | `sinew_binding` | Sinew Binding | `muscular_augments` |
| 104 | `long_spit` | Long Spit | `grooved_spines` |
| 105 | `gargoyle_lunge` | Gargoyle Lunge | `nanomuscular_swell` |
| 106 | `swift_exhumation` | Swift Exhumation | `adaptive_talons` |
| 107 | `deep_ossuary` | Deep Ossuary | `seismic_spines` |
| 108 | `lantern_draft` | Lantern Draft | `pneumatized_carapace` |
| 109 | `bone_plating` | Bone Plating | `chitinous_plating` |
| 110 | `unholy_vigor` | Unholy Vigor | `anabolic_synthesis` |
| 111 | `puppet_hex` | Puppet Hex | `neural_parasite` |

Ability and weapon display names are themed the same way in WP2. Examples:

- Spawn Creep Tumor → "Raise Grave Cairn";
- Inject Larva → "Blood Offering";
- Abduct → "Chain Pull";
- Blinding Cloud → "Shroud of Night";
- Fungal Growth → "Grave Grasp".

The full table goes into WP2's evidence, and only display fields change (D-4).

---

## 5. The derivation file

`assets/catalog/faction_derivations.ron`, shape (WP1 fixes the exact type names):

```ron
// Factions whose rows are derived from another faction's rows (plan 2026-12-09-nocturne-coven-faction D-1 to D-4).
// A derived row is its source row with the identity below; every number, capability and citation is the
// source's. A reference to a source-faction row or class is remapped through this file's maps; a reference to
// any other faction is kept. The map is total: every unit, structure and upgrade of the source faction appears
// exactly once.
(
    format_version: 1,
    derivations: [
        (
            faction: "nocturne_coven",
            from: "sylvan_swarm",
            weapon_classes: { "swarm_melee_attacks": "coven_melee_attacks", "swarm_missile_attacks": "coven_missile_attacks", "swarm_flyer_attacks": "coven_flyer_attacks" },
            armor_classes: { "swarm_ground_carapace": "coven_ground_armor", "swarm_flyer_carapace": "coven_flyer_armor" },
            units: [
                (
                    from: "razor_mantis",
                    slug: "crypt_stalker",
                    unit_type_id: 58,
                    display_name: "Feral Ghoul",
                    lore: "...",
                    sc2_analogue: "Zergling (fast melee, hatches in pairs)",
                    silhouette: None,                       // None keeps the source's
                    weapon_names: { "Scythe Slash": "Grave Claws" },
                    ability_names: {},
                    effects: None,                          // None keeps the source's looks
                    veo_prompts: { Idle: "...", Walk: "...", Attack: "..." },
                ),
                // ...
            ],
            structures: [ /* (from, slug, structure_type_id, display_name, lore_description, ...) */ ],
            upgrades: [ /* (from, slug, upgrade_id, display_name) */ ],
        ),
    ],
)
```

**Field rules.**

- `Option` fields left `None` keep the source's value.
- The texts `slug`, `display_name`, `lore` and `veo_prompts` are required. A derived row never shows the source's
  display name.
- The `weapon_names` and `ability_names` maps must name existing source texts (`UnknownDisplayText` error) and must
  be **total** over the source row's display texts, so a Coven card never shows a Swarm word. WP0 decides whether
  totality is checked by the loader or by test T-D6. The default is the loader.

**Effects.** `effects.ron` entries are presentation presets shared by slug.

- Where a Swarm look is green acid or amber resin, the Coven names a blood-red variant.
- WP2 adds those variants to `effects.ron` as data (new effect slugs, colours only), with the effect catalog's
  tests.
- Where the look is neutral (claw rake, generic melee), the Coven keeps it.

---

## 6. Cross-faction behaviour: two Zerg factions in one match

A Coven-versus-Swarm match is the project's first ZvZ between two different factions. Every rule below follows from
data and from mechanics that already treat "own", "friendly" and "any" by player, not by faction. WP3 proves each
one with a test.

| Behaviour | 5.0.14 | Expected on `main` with no code change |
|---|---|---|
| Creep speeds a Coven unit on Swarm creep, and the reverse | Creep is unowned; `SpeedMultiplierCreep` applies on any creep | Yes: one creep layer (D-6) |
| A Coven structure requiring creep may be placed on Swarm creep | Placement checks creep, not its owner | Yes; **verify** placement has no owner test |
| Inject Larva targets only the caster's own larva spawner | `IsHatcheryLairOrHive`, own unit | Yes: `target_filter: Friendly` plus "own completed" |
| Transfusion heals an allied Swarm unit in a team game | Transfusion targets allied biological units | Yes: alliance, not faction |
| A Coven unit off creep decays like a Swarm one where its twin does | `ZergBuildingNotOnCreep` | Yes: inherited |
| Abduct, Neural Parasite and Fungal Growth on a Swarm target | Faction-blind spells | Yes |
| Upgrades are per player and per class: Coven Melee 1 does not raise a Swarm ally's melee | Upgrades are per player | Yes, and the classes differ anyway (8 vs 5) |
| Each faction's start town hall makes its own larva type | Larva is the spawner's | Yes: `larva` remapped (D-3) |

The census test `creep_placement_tests::the_rows_follow_the_5_0_14_footprints` asserts "one faction builds on creep".
It becomes "every creep faction's rows follow the footprints", with **two** creep factions:

- the requiring count goes from 13 to 26;
- the refusing count stays 31;
- the gas buildings of both creep factions are exempt.

---

## 7. Media

### 7.1 What the Coven needs

The states of §4 come to about **95 clips** in all (**verify** in WP0 against `publishable_actions`):

| | Count | How it is made up |
|---|---:|---|
| Unit clips | 56 | 12 armed mobile units × 3; the Drone analogue × 4; 5 unarmed mobile units × 2; 6 cocoons and eggs × 1 |
| Structure clips | 36 | 18 structures × 2 |
| Mode clips | 3 to 5 | the Lurker analogue's burrowed mode and the tumor's burrow, per the mode media rules |
| **Total** | **about 95** | |

The in-flight burrow plan adds burrowed modes to nine Zerg units. Those modes reach the Coven by derivation. A unit
whose modes ship no atlas keeps its default atlas (`a_unit_whose_modes_ship_no_atlas_keeps_its_default_atlas`), so
they do not block playability.

### 7.2 What the branch offers

**39 clips the owner accepted** (A or m), all in required states:

- Units: `ghoul_thrall` I W A, `crypt_stalker` 3, `necro_mortar` 3, `bone_juggernaut` 3, `blood_spitter` 3,
  `vampire_bat_fiend` 3, `dread_gargoyle` I A, `dread_nosferatu` 3, `abomination_behemoth` 3,
  `vampire_matriarch` 3, `necro_acolyte` I W.
- Structures: `crypt_citadel`, `blood_well`, `graveyard_pit` and `bone_turret`, each I C.

**The rest:**

- **17 required clips** that have no verdict yet: `spectral_lasher` I W, `soul_lantern` I W, `blood_batling` I W A,
  and I C for `vampire_keep`, `cathedral_of_night`, `alchemical_ossuary`, `gargoyle_perch` and `flesh_forge`.
- **7 redo** clips.
- **About 33 clips** the branch never had: Cast, the 8 keyframe-only structures, the 9 new identities and the
  modes.

The owner reviews the 17 unreviewed clips before intake. WP0 points the review tool's `nocturne_coven` entry at a
scratch export of the branch's clips. An unreviewed clip is not used (O-6).

### 7.3 Order (tiers, as the Swarm media plan)

Each tier ends with a coherent playable prefix. Where both a branch clip and a regeneration are possible, the
branch clip goes first if E-1 passed.

| Tier | Identities | Why |
|---|---|---|
| **A** creep-play set | `crypt_citadel`, `ghoul_thrall` (+Cast), `soul_lantern`, `grave_cairn` (+mode), `crypt_grub`, `burial_shroud` | A Coven start: town hall, worker, supply, larva, egg, creep |
| **B** creep play | `vampire_keep`, `vampire_matriarch`, `graveyard_pit`, `blood_well` | Lair, Queen, the first creep-bound structure, gas |
| **C** first army | `crypt_stalker`, `flesh_forge`, `bone_juggernaut`, `alchemical_ossuary`, `bone_turret`, `gargoyle_perch` | First units, upgrades, defences |
| **D** the rest in tech order | The other 26 identities | Lair tech before Hive tech, a den before its unit, a unit before its shroud |

Playability needs **all four tiers** (T-P1). Tiers only order the work.

### 7.4 Per-identity intake (after grey WP-H is on `main`)

For each identity:

1. **Clip.**
   - **Branch clip** (route b): copy the blob from `feat/nocturne-coven-faction` by its SHA into a hand-in v2
     folder, with D-9's record.
   - **Regeneration** (route c): the owner's Flow pipeline makes keyframe and clips on `#808080` from the branch
     keyframe as a reference ingredient, with the g3 prompts of WP2's `veo_prompts` plus `media_style.ron`
     per-identity action texts.
2. Plates through the tool (grey WP-T).
3. Bake with `--plates`.
4. Contact sheet, and a capture in the client.
5. The owner's verdict.
6. Commit the atlas, the flipbook, the provenance and the `required_set.ron` entry (tier `Expansion`).
7. `audit-media --strict`.

**No money is spent under this plan.** The owner's pipeline uses the owner's own tokens; hand-in lines cost 0
against `veo_budget.ron`.

---

## 8. Tests

Test names are proposals. Each is written in the file named, and new files go into `crates/gate/suites.ron` (C22).

### 8.1 The derivation (WP1; `crates/sim_core`)

These run on synthetic catalogs: a two-faction fixture with a source faction of 4 units, 3 structures and 2
upgrades, so the tests do not depend on the shipped roster.

| Test | Asserts |
|---|---|
| U-D1 (unit, `catalog/derivation.rs`) | A derived unit equals its source field for field, except the patched identity fields; its references point at target slugs; references to a third faction are unchanged |
| U-D2 | Every nested reference kind is remapped: morph `into` and `via`, `requires_structures`, `requires_any_structure`, `trains_units`, `larva`, `death_spawn`, `researched_at`, `researches_upgrades`, upgrade `target_slug`, transport and hangar members, ability `PlaceStructure` and spawn targets |
| U-D3 | Each `FactionDerivationError` variant from a minimal bad file (one test per variant) |
| U-D4 | Weapon and armour classes are remapped, and a class of another faction is kept |
| U-D5 | The `weapon_names` and `ability_names` maps: an unknown source text is refused; a non-total map is refused (if D-4's totality lives in the loader) |
| U-D6 | Derived rows are appended after authored rows in ID order, and existing rows' resolved indices are unchanged (the §10 precondition) |
| T-D7 (`tests/faction_derivation_tests.rs`) | Through `RuntimeCatalogs::load_from_directory` on a temp copy of `assets/catalog`: an extra derivation entry added on disk loads with no rebuild (charter §3.3, as `runtime_catalog_tests.rs`); removing a mapped row's entry fails with `UnmappedSourceRow` naming file and slug |
| T-D8 | Compile-time exhaustiveness is documented by a doc test that shows the `remap` destructuring pattern |

### 8.2 The Coven's data (WP2)

| Test | Asserts |
|---|---|
| `faction_catalog_tests.rs` (updated) | 4 factions, 11 weapon and 8 armour classes; Coven classes 8–10 and 6–7 resolve |
| `checksum/encoding.rs` tag test (updated) | `WEAPON_TAGS` and `ARMOR_TAGS` gain the Coven classes; count assertions follow |
| `creep_placement_tests.rs` (updated, §6) | Two creep factions; 26 requiring and 31 refusing |
| T-C1 `coven_catalog_tests.rs` (new) | 24 units, 18 structures and 29 upgrades with faction `nocturne_coven`; IDs exactly the D-5 blocks; each Coven row's mechanical projection equals its Swarm twin's (a projection function compares everything but D-4's fields) |
| T-C2 | No Coven row's display text equals a Swarm display text (no Swarm word leaks into a Coven card) |
| T-C3 `asset_baker` `unit_prompts_golden.txt` | Re-recorded; the diff adds only Coven lines (checked by the WP's reviewer, stated in the commit) |
| T-C4 `published_actions` | Each Coven identity publishes the same action set as its twin |

### 8.3 Behaviour and determinism (WP3)

| Test | Asserts |
|---|---|
| T-M1 `coven_mirror_tests.rs` | **Mirror equivalence:** a scripted 1,500-tick Swarm-versus-Automaton match and the same match with every Swarm identity replaced by its Coven twin give bit-identical identity-free state streams per tick (positions, velocities, facings, HP, shields, energy, cooldowns, orders' kinds, supply, resources, creep cells). This shows the derivation changed nothing mechanical. Scripted orders exercise larva, Inject, a Zergling pair, the Baneling morph, a Lurker burrow, creep spread and tumor placement, broodlings from a destroyed structure, and research |
| T-M2 `coven_cross_faction_tests.rs` | Each row of §6's table |
| T-M3 `full_match_tests.rs` (extended) | A whole match through `PlayerCommand` with a Coven player, start to `MatchResult` |
| T-M4 golden (new fixture) | `golden_replay_coven.ron`: Coven versus Swarm, 600 ticks, checksums at every checkpoint, on the four targets in debug and release (§10) |
| `matchup_matrix.ron` | Unchanged. The mirror test makes Coven matchup rows redundant (recorded, §16) |

### 8.4 Playability (WP-P; `crates/client`)

| Test | Asserts |
|---|---|
| T-P1 `runtime_media_tests.rs::every_loadout_faction_is_presentable` | D-10's closure, for every shipped loadout |
| T-P2 | The editor's loadout list offers `standard_nocturne_coven`, and a playtest starts with it (headless) |
| T-P3 GPU | The Coven scenario renders its first 90 frames on `lavapipe`, through `gpu_run.rs`, which locks the GPU itself |
| T-P4 | The WP8 command cards (larva, inject, morphs) for a Coven selection, live (Q0182's deferred live card tests), alongside the Swarm's when its media land |

---

## 9. Work packages

Every package hands back after `cargo gate quick` and the tests its change needs. A verifier runs `cargo gate
package` on the final tree after merging `main` (charter §4.3). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`. Logs, sheets and captures go under `~/scratch/`.

| WP | Content | Size | Files | Depends on | Acceptance |
|---|---|---|---|---|---|
| **WP0** | Census and baselines:<br>- field classification of every raw catalog type: display, key or reference (D-4);<br>- the list of slug- and class-bearing fields (D-3);<br>- every test that counts factions or classes, or assumes one creep faction;<br>- loader checks that assume uniqueness across factions;<br>- the states each Coven identity publishes;<br>- throughput and catalog-load baselines on `main` (§11);<br>- the branch clip census: blob SHA, frames, verdicts;<br>- the review tool re-pointed at a scratch export;<br>- the keyframe contact sheet;<br>- this plan's README row | S (docs, scratch) | `docs/evidence/2026-12-09-nocturne-coven.md` (new) | — | Tables complete; every **verify** of this plan answered or carried forward |
| **WP1** | The derivation mechanism (D-2, D-3), with an empty shipped derivation list:<br>- `catalog/derivation.rs` (new);<br>- the `remap` visitors;<br>- `FactionDerivationError`;<br>- the loader hook;<br>- `sim_fixtures::FACTION_DERIVATIONS_RON`;<br>- `crates/gate/suites.ron` path rules for the new file (same suites as `units.ron`);<br>- tests U-D1 to T-D8 | L (about 900 + 900 test lines) | `crates/sim_core/src/catalog/{derivation.rs (new), runtime.rs}`, `crates/sim_core/src/catalog.rs` (raw types' `remap`), `crates/sim_core/src/error.rs`, `crates/sim_core/tests/faction_derivation_tests.rs` (new), `crates/sim_fixtures/src/lib.rs`, `assets/catalog/faction_derivations.ron` (new, empty list), `crates/gate/suites.ron`, `crates/gate/src/{select.rs, merge.rs}` if they list catalog files (**verify**) | WP0 | Tests green; **every golden and checksum byte-identical, schema 83** (§10); `cargo clippy -p sim_core --all-targets` clean; no function over 100 lines |
| **WP2** | The Coven's data:<br>- the `factions.ron` entry and classes (D-5);<br>- the 71 derivation entries with the names, lore, themed display maps and `veo_prompts` of §4;<br>- the blood-red `effects.ron` variants;<br>- the test updates and T-C1 to T-C4;<br>- the re-recorded prompt golden | M (about 1,500 data lines + 500 test lines) | `assets/catalog/{factions.ron, faction_derivations.ron, effects.ron}`, `crates/sim_core/tests/{faction_catalog_tests.rs, creep_placement_tests.rs, coven_catalog_tests.rs (new)}`, `crates/sim_core/src/checksum/encoding.rs` (test module only), `crates/asset_baker/tests/fixtures/unit_prompts_golden.txt`, `crates/client/tests/effect_catalog_tests.rs` (if the effect catalog counts entries) | WP1 | Tests green; goldens byte-identical (§10); `audit-media` reports the 42 Coven identities as without media and nothing else changed |
| **WP3** | Behaviour, determinism and records:<br>- T-M1 to T-M4;<br>- the throughput and catalog-load measurement (§11);<br>- `DESIGN.md` §1 (four factions), §4 (catalog row, a "Coven" note in media coverage), §5 (figures if changed);<br>- `docs/06` and `docs/07` (Faction 4 sections and the mapping table of §4) | M (about 700 test lines + docs) | `crates/sim_core/tests/{coven_mirror_tests.rs, coven_cross_faction_tests.rs (new), full_match_tests.rs}`, `crates/sim_core/tests/fixtures/golden_replay_coven.ron` (new), `crates/sim_core/tests/golden_replay_tests.rs`, `.github/workflows/ci.yml` only if the determinism jobs list fixtures by name (**verify**), `DESIGN.md`, `docs/06-…`, `docs/07-…` | WP2 | Mirror test bit-identical; new golden green on the four targets in CI; throughput ≥ 25 ticks/s per scenario and within noise of WP0's baseline |
| **WP-M0** | Experiment E-1 (D-8): six branch clips matted, P-figures, plated sheets, in-client captures in a scratch bundle as grey WP-1 did; **owner verdict** | data, scratch only | `docs/evidence/2026-12-09-nocturne-coven.md` (E-1 section) | WP2 on `main`; grey WP-A and WP-C on `main`; grey WP-T, or the scratch pipeline for evidence | Figures for 6 clips against unchanged limits; owner verdict recorded; nothing under `assets/` changed |
| **WP-M1 … M4** | Media intake by tier A to D (§7.3, §7.4): per identity, the clip (branch or regenerated), plates, bake, sheet, owner verdict, commit, `required_set.ron`. One package per tier | data, per tier | `assets/textures/<slug>.*`, `assets/videos/<slug>_*.mp4`, `assets/ai_keyframes/<slug>_idle.png`, `assets/media/required_set.ron`, `assets/catalog/media_style.ron` (per-identity action texts, framing, loops), `docs/evidence/veo/…` (hand-in records) | Grey WP-H on `main`; WP-M0's verdict; for each identity, its media made by the owner's pipeline | `audit-media --strict` green; per tier, every identity of the tier presentable (`runtime_media_tests`); the repository size line of the landing plan (S-5, 300 MB per commit) respected |
| **WP-P** | Playable Coven (D-10):<br>- the `standard_nocturne_coven` loadout (town hall `crypt_citadel`, 6 `ghoul_thrall`, start resources as `standard_automaton`);<br>- `assets/scenarios/skirmish_coven.ron` (Coven against Automaton on `showcase_canyon`, O-10);<br>- T-P1 to T-P4;<br>- a capture in the real client at two zooms (`with-gpu-lock`) for the owner | M (about 100 data lines + 400 test lines) | `assets/catalog/start_loadouts.ron`, `assets/scenarios/skirmish_coven.ron` (new), `crates/client/tests/{runtime_media_tests.rs, …}`, `crates/gate/suites.ron` | WP-M1 to WP-M4 complete | T-P1 green with the Coven loadout present; owner sees the capture |
| **WP-R** | Records:<br>- Amendment pointers in the Swarm media plan (Coven tiers share the owner's pipeline; order O-9), the grey plan (D-7 to D-9 ask WP-H for `prompt: NotRecorded` and for slate-shot plates), and the zerg-burrow and control-spells plans (R-2: a new Swarm row needs its Coven twin in the same change);<br>- after the last merge, delete branch `feat/nocturne-coven-faction` (O-11) | S (docs) | the four plans, `docs/plans/README.md` | WP2 (pointers); WP-M4 (deletion) | C17 and C18 green |

**Order.**

```text
WP0 → WP1 → WP2 → WP3
              └→ WP-M0 (needs grey WP-A/WP-C)
grey WP-H ──────────→ WP-M1 → WP-M2 → WP-M3 → WP-M4 → WP-P
WP-R pointers after WP2; deletion after WP-M4.
```

- WP3 and WP-M0 may run in parallel: one is a building agent, the other is scratch work.
- At most two building agents run at once (charter §4.3).
- **WP0 to WP3 do not wait for media.** They put the Coven into the simulation, with headless tests and determinism
  coverage, as the Swarm is today.

---

## 10. Golden replays and the checksum

**No checksum schema change.** `CHECKSUM_SCHEMA_VERSION` stays **83** through every package of this plan.

- **WP1 adds code and an empty derivation list.** The loaded catalog is identical to `main`'s, so every recorded
  checksum of every golden and fixture is unchanged.
- **WP2 adds rows, classes and a faction.** No existing world contains them. Byte-identical existing goldens
  require four conditions, which U-D6 and the WP2 acceptance check:
  1. existing archetypes keep their resolved indices. Derived rows sort after them, since every Coven ID is greater
     than every existing ID of its kind (D-5);
  2. no world setup iterates all archetypes to draw RNG or allocate entities. WP0 confirms (**verify**);
  3. per-player upgrade state is a sparse `BTreeMap` keyed by class (`weapon_levels`, `armor_levels`), so new
     classes add no bytes for a player without levels;
  4. no checksum section hashes a catalog-wide table. WP0 confirms (**verify**) against
     `crates/sim_core/src/checksum/encoding.rs`.
- **WP3 adds one golden fixture** (`golden_replay_coven.ron`). It records new checksums and changes no existing
  one. CI's determinism jobs run it on Linux x86_64, Windows x86_64, macOS ARM64 and `wasm32-wasip1`, in debug and
  release.
  - It is the only proof that the derivation path itself (the `sim_fixtures`-embedded file on wasm included) is
    platform-independent.
  - The mirror test T-M1 proves mechanics equal to the Swarm's, but only on the host.
- **WP-M and WP-P** change no simulation file.

If any existing golden or corpus checksum changes in WP1 or WP2, that is S-1: stop and find the cause. A re-record
is not a fix here.

---

## 11. Throughput

**Expected impact: none measurable on the tick.**

- The benchmark (`cargo bench -p sim_core --bench throughput`, scenarios in `throughput_scenarios.ron`) fields two
  armies of one unit type. Per-tick cost depends on entities, terrain and orders, not on how many archetypes the
  catalog holds.
- Archetype lookup is by ID. WP0 records the container. If it is a dense `Vec` indexed by ID, it grows from 148 to
  166 slots; if a `BTreeMap`, from 103 to 145 entries, one more tree level at most.
- The creep row ("the creep faction's first armed ground unit … found by property") picks the first match by ID.
  Every Coven ID is higher than its Swarm twin's, so the row still measures the Swarm's Zergling analogue and three
  `ancient_tree_dome`s. WP0 confirms the selection code orders by ID (**verify**); if it does not, WP3 pins the
  Swarm faction in the scenario file.
- **A Coven scenario is not added.** By T-M1, a Coven army costs exactly what its Swarm twin costs.

**Catalog load** grows by 42 archetypes and 29 upgrades (about 37 % more rows), plus the remap pass. This happens
once at start-up and in every test that loads the shipped catalog.

**Measurement (WP0 baseline, WP3 after).**

- The release benchmark is run three times each on `main` and on the WP2 tree, alternated, each run under the gate
  lock, recording the load average.
- `RuntimeCatalogs::load_from_directory` is timed (median of 20) on both trees.

**Bars.**

- Every scenario ≥ 25 ticks/s (CI's `--floor 25`).
- Each scenario within 5 % of the baseline median (the noise band of `DESIGN.md` §5's past comparisons). Outside 5
  %: S-5.
- Catalog load is informational. A rise above 50 % is investigated and reported, not blocked.

---

## 12. Gate tiers per package

| WP | Agent runs | Verifier runs | Orchestrator | Catalog rules (C22) |
|---|---|---|---|---|
| WP0 | none (docs) | `cargo gate package` (fmt and `workspace_checks` only) | `cargo gate merge` | none |
| WP1 | `cargo gate quick`, `cargo test -p sim_core --test faction_derivation_tests`, the golden replay tests | `cargo gate package` (sim change: goldens in release and on `wasm32-wasip1`) | `cargo gate merge`; `cargo gate full` before the push | `faction_derivations.ron` → the suites of `units.ron`; `faction_derivation_tests` → `sim_core` |
| WP2 | `quick`, the updated and new catalog tests, `asset_baker`'s prompt golden test | `package` (catalog paths select `sim_core`, `asset_baker` and client catalog suites) | `merge`, `full` | `coven_catalog_tests` |
| WP3 | `quick`, T-M1 to T-M4, the release golden locally | `package` | `merge`, `full`; CI determinism jobs green on the new fixture | `coven_mirror_tests`, `coven_cross_faction_tests`, the new golden fixture |
| WP-M0 | scratch only | none | none | none |
| WP-M1…4 | `asset_baker audit-media --strict`; `runtime_media_tests` (GPU tests through `gpu_run.rs`, which locks itself) | `package` (media paths select the media suites) | `merge`, `full` | existing media rules |
| WP-P | `quick`, T-P1 to T-P4 | `package` (GPU and client suites) | `merge`, `full` | new client tests |
| WP-R | none | `package` (docs) | `merge` | none |

Test a tree once: a tree with a green stamp of a tier or a stricter one is not re-tested for it.

---

## 13. Stop rules

- **S-1. An existing golden or checksum changes** in WP1 or WP2. Stop, find the cause, and report it. Do not
  re-record.
- **S-2. A Coven need cannot be expressed by D-4's patch** (a mechanical difference). Stop. That is a deviation,
  for the owner and a later override plan (§16), never a hand edit of a derived value.
- **S-3. E-1 fails at the committed limits.** Do not loosen a limit, add a slate-specific matte, or key a clip by
  hand. Route (c) applies to all, and the owner is told.
- **S-4. A tool, model, key or asset is blocked:** the matting tool, Flow, hand-in v2 not on `main`, or a missing
  blob. Stop that identity, report it, and continue with others. No stand-in, procedural or placeholder media, ever
  (charter §1.2).
- **S-5. Throughput** below 25 ticks/s in any scenario, or more than 5 % below baseline. Stop and investigate before
  WP3 merges.
- **S-6. A derived row needs a reference the visitor cannot remap** (a new field kind). Fix the visitor in the same
  package. Never special-case a slug.

---

## 14. Risks

- **R-1. Derivation hides a mechanical difference** the owner expects (for example vampire lifesteal). Mitigation:
  T-M1 proves sameness, and O-2 asks the owner up front. Any wish for difference becomes an override plan.
- **R-2. The total map couples Swarm work to the Coven.** After WP2, any plan that adds a Swarm row (the burrow
  research, a future Zerg unit) fails to load until it names the Coven twin. That is intended: no Zerg identity
  without its Coven twin. It costs those plans a few lines of data and a Coven identity without media.
  - WP-R records the rule in the in-flight Zerg plans.
  - If the burrow plan merges before WP2, WP2 maps its rows; if after, the burrow plan does.
- **R-3. The burrowed modes the burrow plan adds** (nine units) need mode media for full presentation. They do not
  block playability (default atlas), but the owner will see a burrowed Coven unit drawn with its default atlas until
  then. The Swarm has the same limit.
- **R-4. Slate-shot clips matted beside grey-shot clips may light differently.** The slate clips have a dark-ground
  rim light. The owner judges this in E-1's in-client capture, and a mismatch is a reason for route (c), not for
  colour grading in the baker.
- **R-5. Media volume.** About 95 clips at about 2.3 MB each (the Omni clips measured 1.7 to 2.8 MB) is about 220 MB
  of clips, plus atlases. Tier-sized commits keep each under the landing plan's 300 MB line, and plate sets live
  outside git (grey O-4).
- **R-6. The branch can be deleted before intake.** Its blobs are the only copies of the clips. WP0 records every
  blob SHA, WP-R deletes the branch only after WP-M4, and the owner approves the deletion (O-11).
- **R-7. Name collisions with other works.** §4.1 renames one ("Crypt Fiend"). WP2's reviewer checks the full
  display-name table for proper names of units in other games.

---

## 15. Decisions for the owner

Each has the default this plan follows until the owner says otherwise.

| # | Decision | Options | Recommended default |
|---|---|---|---|
| **O-1** | What "available from the start like the other three" means | (a) In the shipped catalog on the same footing; selectable in match setup once every identity it can field has real media, the Q0182 rule that also holds back the Swarm and Enclave. Today only the Automaton Directorate is selectable; (b) selectable now, which would need stand-in media and is not allowed (charter §1.2) | **(a)** |
| **O-2** | One source of Zerg truth | (a) Coven rows derived from the Swarm rows: every Zerg value and fix shared, Coven deviations need a later override plan; (b) copied rows with a parity test, so deviations are easy but every Zerg fix is made twice | **(a)** |
| **O-3** | Names | Keep the branch's names, except "Crypt Fiend" → **"Grave Wyrm"** (another game's unit name; it also fits the bone-serpent keyframe). Themed display names for Coven upgrades, abilities and weapons (§4.4) instead of SC2's research names | **As proposed.** Rename anything you like; names are data |
| **O-4** | Looks of the 9 identities the branch lacks: the transport lantern, the larva, the egg, 5 cocoons, the tumor | The "burial shroud" idiom for eggs and cocoons; Soul Ferry; Crypt Grub; Grave Cairn (§4.3) | **As proposed** |
| **O-5** | How the branch's slate clips enter | (a) Experiment E-1 first: matte six slate clips with the grey pipeline's alpha tool at unchanged limits; if they pass and you accept the in-game look, your approved clips ship as matted atlases and the rest is regenerated on grey; (b) regenerate everything on grey from the branch keyframes now; (c) ship them as opaque slate atlases, which is not recommended (D-7) | **(a)** |
| **O-6** | The 19 clips without a verdict, the 7 redo clips | Review the 19 in your review tool (WP0 re-points it); redo clips are regenerated on grey; unreviewed clips are not used | **As stated** |
| **O-7** | Records for clips whose prompts are lost | (a) Record honestly as "prompt not recorded" with generator, model and source blob (D-9); (b) only regenerated clips with known prompts ship | **(a).** Do you still have the prompts or the keyframe generator? Then they are recorded instead |
| **O-8** | The look of Coven creep | (a) Shared with the Swarm, because creep is unowned in 5.0.14 (D-6); (b) a per-faction look, which needs a new owner-per-cell mechanic and its own plan | **(a)** |
| **O-9** | Which Zerg faction's media come first through your pipeline | (a) The Coven, since 39 of its clips are already accepted; (b) the Swarm (Q0174); (c) interleaved by tier | **(a)** |
| **O-10** | The playable scenario | `standard_nocturne_coven` (6 Ghoul Thralls, Crypt Citadel, 50 minerals) plus `skirmish_coven.ron`: Coven against Automaton on `showcase_canyon` | **As stated** |
| **O-11** | Branch `feat/nocturne-coven-faction` | Keep it as the clips' source until intake ends, then delete it locally and on `origin` with your approval | **As stated** |

---

## 16. Out of scope and recorded decisions

- **Coven-specific mechanics or values** (lifesteal, different costs): an override mechanism for derived rows is a
  later plan, once the owner names a deviation (O-2). Until then, a Coven difference from the Swarm is a bug.
- **A Coven creep look** (O-8 (b)).
- **Coven matchup-matrix rows.** T-M1 makes them redundant.
- **A Coven throughput scenario** (§11).
- **Media spending.** None. No Veo or Omni API call is made under this plan, and the ledger total does not change.
- **The Enclave's and the Swarm's playability:** unchanged by this plan, except that T-P1 now guards them too.
- **Audio** beyond what the clips carry: the house rules of the media plans apply.
- **Merging the old branch:** never. Its catalog commit is superseded by WP2, its media by WP-M1 to WP-M4.
- **Deleting or changing any Swarm row:** none. Mechanical source rows are read, not edited.
- **Bug register:** no new bug. Every Zerg bug in `DESIGN.md` §4 applies to the Coven through its twin, and is fixed
  for both by one fix.

---

## Amendment 1 (orchestrator, 2026-12-09): the owner's answers to O-1 to O-11

The owner answered §15 in chat on 2026-12-09:

- **O-1: (a).** The Coven is in the shipped catalog now and becomes selectable in match setup only when all its media
  are complete, the rule that holds back the Swarm and the Enclave (Q0182).
- **O-2: (a).** Every Coven game value is derived from its Swarm twin (D-1).
- **O-3 and O-4: as proposed.** The names of §4, "Grave Wyrm" and the themed upgrade, ability and weapon names
  included, and the looks of the nine new identities (§4.3) are accepted.
- **O-5: (b), changed from the default.** Experiment E-1 is skipped and **WP-M0 is dropped**. Every Coven clip is
  regenerated on the grey pipeline from new keyframes, which the owner is generating outside the repository. Route
  (b) of D-7 and the branch-clip intake of §7.4 step 1 no longer apply; every identity takes route (c). D-8, S-3 and
  R-4 lapse with E-1.
- **O-6 to O-11: the defaults as written.**

WP0 to WP3 are unaffected by O-5: they need no media.

---

## Amendment 2 (implementation, 2026-12-10): WP0 to WP3 as built, deviations and scoping decisions

WP0 to WP3 are implemented on branch `plan/nocturne-coven-faction`; the evidence is
[`docs/evidence/2026-12-09-nocturne-coven.md`](../evidence/2026-12-09-nocturne-coven.md). The three existing golden
fixtures are byte-identical (S-1 held), and the new fixture reproduces in debug, release and on `wasm32-wasip1`.
Each change against the text above:

1. **Ability names are keys, so they are inherited unthemed (deviation from §4.4's last paragraph).** WP0 found that
   an ability's `name` and `leave_name` are matched by `UnlockAbility` research effects and merged by the client's
   command card, and that autocast names, mode names, effect-tree names, statuses, creep sources and power networks
   are keys too. A derivation that renamed them would break the unlocks D-4 promises to keep. The derivation file
   therefore has no `ability_names` map, and the Coven's command card shows the Swarm's ability names (Inject
   Larva, Abduct, Fungal Growth, …). Themed ability names need a display name separate from the key in
   `AbilitySpec`, a mechanics-neutral schema change for a later plan; recorded in `DESIGN.md` §4's catalog row.
2. **Weapon display names are themed** through each entry's `weapon_names`, a total map from every weapon name of
   the source row (its weapons, its modes' overrides and its siege toggles') to the Coven's: weapon names are
   display only.
3. **The blood-red `effects.ron` variants are deferred (scoping decision).** Every Coven row inherits its twin's
   effect looks; a derivation entry may set `effects` when the variants are authored, with no code change.
4. **Showcase defaults.** A derived row is not a showcase hero and has no showcase place unless its entry says so;
   no Coven entry does.
5. **Prompts mirror the twin's states.** `veo_prompts` is required and must name exactly the twin's states. The
   eight morph-body, larva, egg, transport and tumor rows whose Swarm twins author no prompts have `{}`; the prompt
   style composes their prompts, as for the Swarm (§4.3 said WP2 writes prompts for all 42 rows). The asset baker's
   prompt golden gains 58 lines, all Coven, every other line unchanged (T-C3).
6. **IDs.** The Swarm's structures are 129 to 146 (§1.2 said 130 to 147; the tumor is 146). The Coven's blocks are
   as D-5: units 57 to 80, structures 148 to 165, upgrades 83 to 111.
7. **The transport's analogue** reads "Overlord Transport (…)", the twin's key, not §4.1's "Overlord with Ventral
   Sacs": the reference tests and scripts find rows by the analogue's first words.
8. **A derived faction is marked in the faction catalog.** `FactionDef::derived_from` (set by the loader) and
   `FactionCatalog::is_derived` let a test tell authored rows from derived ones, and `sim_fixtures::authored_catalogs`
   loads the shipped catalog without derivations. Fifteen existing test files picked "the" row of an analogue or
   counted rows per property and now found each Swarm row twice; they now count authored rows, since a derived row
   is its source's (T-C1): `attribute_bonus`, `broodling`, `catalog_reference_values`, `concussive_shells`,
   `creep_damage`, `creep_placement`, `creep_rules`, `creep_speed`, `creep_tumor`, `footprint_flag`,
   `missile_mover`, `research_unlocks`, `runtime_catalog` (two tests that edit a source row empty the derivation
   file, which would otherwise refuse the edit), `scenario` (the extractor count is one per faction, now four) and
   `weapon_catalog_rules`. `effect_tree_allocation_tests` records 256 frames of DHAT stack, as the client's
   allocation test does: the setup's RON parse reached 129 frames, one more than before, after the loader gained its
   derivation step.
9. **T-C2** compares display names, lore, weapon names and upgrade names. The analogue text names the same
   *StarCraft II* unit for both factions and is left out.
10. **T-M2.** Transfusion and Neural Parasite are not shipped abilities, so §6's Transfusion row and the Neural
    Parasite part of its spells row have no test. The simulation has no teams; "friendly" is the same player,
    whatever the faction. The other rows each have a test.
11. **T-M3.** No Coven start loadout ships (O-1: the Coven is not selectable yet); the test builds one from the
    Coven's rows, a hall, six drones and an overlord, and the Coven wins the skirmish by zerglings.
12. **T-M4.** `golden_replay_coven.ron` plays 600 ticks of Coven against Swarm squads with both halls spreading
    creep and each side's first weapon research complete. CI runs every test of `golden_replay_tests`, so
    `ci.yml` needs no change.
13. **Throughput (§11).** Every benchmark row's median is within 1 % of `main`'s, or faster (the two armyless rows);
    catalog load rises from 2.92 to 3.43 ms (+17 %). Figures in the evidence, §4, and `DESIGN.md` §5.
14. **Gate rules.** `assets/catalog/**` already puts `faction_derivations.ron` in the catalog group; the showcase
    take's trigger, which names `units.ron`, names it too. `select.rs` and `merge.rs` need no change.
15. **Fixtures that draw from the whole catalog.** The movement harness's mirror family
    (`sim_fixtures::harness::mirror::eligible`) leaves derived rows out: each is its twin, so drawing them would
    only re-draw the 24 recorded armies. The client's area and tether GPU test takes each look once, since a
    derived row repeats its twin's looks. The lab's faction badge test pins the Coven's badge to its accent.

## Amendment 3 (implementation, 2026-12-10): merge of `main` f8337a8c (control spells, checksum schema 85)

1. **Derivation.** Control spells add `AbilitySpec::channel` (a range slop and flags) and
   `innate_statuses` (status keys), neither a reference: the exhaustive walk names both as inherited, and the
   unit test `channels_and_innate_statuses_are_inherited_unchanged` pins it. The only new reference,
   `UnlockAbility { target_slug }` of the Neural Parasite research, was already remapped. T-C1's twin map now
   keeps a quoted effect-tree or status key unremapped (the `neural_parasite` tree and status spell the source
   upgrade's slug). Item 10's note that Neural Parasite is not shipped is superseded; a cross-faction Neural
   Parasite test stays out of scope here.
2. **Golden.** `golden_replay_coven.ron` is re-recorded at schema 85, bytes only: with the spell state unhashed
   at schema 84 the merged tree reproduces the schema-84 list (evidence §3).
