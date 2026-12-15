# Blueprint: The Sylvan Swarm playable on interim placeholder clips (Q0223 (b)), with walkable burrowed tumors, larva held to creep and conjoined larva selection

This plan carries out the owner's answer to
[Q0223](../questions/closed/0223-swarm-media-or-placeholder-play.md) (2026-12-14):

> (b) Make Swarm playable now on placeholder clips (marked as interim placeholders in provenance, replaced when the
> owner's pipeline delivers).

It rests on the owner's clarification of [Q0182](../questions/closed/0182-playable-swarm-or-enclave-start.md)
(2026-12-05): "Temporary/placeholder ("fake") video is acceptable as an interim step when real video is planned …
though fake video is **not** acceptable as a final solution."

The Swarm's simulation is built: creep, larva, eggs, inject, morphs, burrow and the tumor. It cannot be played,
because 39 of its 43 identities ship no media and the client admits no identity without its own atlas (plan 39,
charter §1.2). This plan does four things:

- It gives each of those identities an **interim placeholder**. A placeholder is the real, verified Veo atlas of
  another identity, installed under the Swarm slug, with a provenance record that says it is interim. The audit, the
  client and the tests all know it is a placeholder.
- It ships a **Swarm start**: a loadout and a scenario.
- It does the **Swarm simulation work** that the owner tied to that start:
  - walkable burrowed Creep Tumors (Q0175 (a));
  - larva held to creep when pushed (B-282's residual);
  - conjoined larva selection in the client (B-281).
- It adds the **live card tests** that Q0182 (b) scheduled.

| Row or question | Gap | This plan |
|---|---|---|
| B-63a | Creep is built, but no shipped match shows it | Closes: a shipped Swarm scenario grows creep, recorded in a capture (WP6). The real Swarm clips are still owed and tracked by B-378 |
| B-281 | Larva are not selected as one conjoined group per hatchery | Fixed in the client (D-10) |
| B-282 | Residual: a pushed larva is not held to creep | Fixed (D-9). The "carried" clause is 5.0.14 behaviour and is restated (D-9) |
| B-345 | Burrowed stances have no clips of their own; only the Roach analogue is playable | Closes into B-378. All nine burrowing analogues become presentable; their own burrowed clips are owed (D-6) |
| Q0175 (a) | Burrowed tumors should be walkable | Built (D-8); the question closes |
| Q0173 (a) | Swarm media, creep-play set first | Closes: its aim, a Swarm start where creep is seen, is met on placeholders. Making the media is the owner's pipeline (Q0174 (b)) |
| Q0182 (b) | Live tests of the WP8 cards once Swarm is playable | Built (WP6) |
| B-235, Q0144 (b) | Brood Lord escorts not drawn; Q0144 asks for a real Veo clip of the escort in flight | **Not acted on**, as Q0223's text says. Q0144 stays in `open/` |
| B-327 (Swarm casters) | Casters channel with their Idle clip | **Not acted on** (Q0223's text). A placeholder adds no channel clip |

A full plan is required (charter §6). The plan:

- adds a new provenance kind and audit status, and a new data file;
- adds a new mechanic: a structure footprint that refuses building but allows walking;
- adds hashed map state, with a checksum schema step;
- moves goldens;
- spans `asset_baker`, `sim_map`, `sim_core` and `client`.

The work lands as **one batch**, with **one schema step** (93), **one golden re-record** and **one package gate**
(owner rule of 2026-12-12).

**Status of this document:** a stage 1 blueprint under charter §6. It was written on 2026-12-15 against `origin/main`
`401ebee1` (checksum schema 92).
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.4. WP0 settles them before any code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Q0223 (b): Swarm playable on placeholder clips, marked interim in provenance, replaced when the owner's pipeline delivers | Answered 2026-12-14 | Whole plan |
| Q0182 (a) now, (b) with media; owner clarification: placeholder video allowed as an interim step, never as the final solution | Answered 2026-12-05 | D-1, D-7, D-11 |
| Q0174 (b): no Swarm Veo spending; the owner's pipeline makes the clips | Answered 2026-12-04 | D-1 (nothing is generated or bought), D-5 |
| Q0175 (a): burrowed tumors walkable (`Footprint1x1Underground`) | Answered; carried out here | D-8 |
| Q0173 (a): Swarm media, creep-play set first | Answered; closed by this plan (its aim met on placeholders, the media itself by the owner's pipeline) | §13 |
| Q0144 (b): a real Veo clip of the Brood Lord escort | Answered; **not acted on** (Q0223's text); stays in `open/` | §14 |
| Charter §1.2: never fake media; no procedural stand-in under `assets/` | Standing rule. A placeholder is a real Veo clip of another identity, never procedural, and it is labelled everywhere it is read (D-1 to D-6) | D-1, §9 S-W1 |
| Plan 39 (truthful provenance): no silent substitution or aliasing; the client binds only an identity's own files | Standing rule, kept. A placeholder is an own-file atlas whose record names its donor. Nothing is resolved at run time (D-2, D-13) | D-2, D-6 |
| Grey matting plan, Amendment 7: real atlases come from the owner's media repository and are baked into `main` by WP-H4a–d. An identity ships whole or not at all | Binding. It is the replacement route (D-5) | D-5 |
| Charter §3.3, C5, C6: no identities in Rust; data-driven | Standing rule. The placeholder list, donors, loadout, scenario and footprint mode are all data | D-2, D-7, D-8, D-9 |
| Owner 2026-12-10: changes to Swarm rows hold for the derived Nocturne Coven rows | Standing rule | D-12, P-14 |
| Owner rules: good movement may flip battles (restate with a trace, Q0190 (a)); enemies never push; Hold Position never moves | Standing rules | §8 |
| Q0162: no fitting to test sets; no held-out set read | Followed. Every value comes from data or 5.0.14 | §7, §8 |
| Q0061, owner 2026-12-12: implementation agents hand back after `cargo gate quick`; one package gate per batch | Followed | §11 |
| Q0020: visual choices are the agent's call | Followed: the donor table (D-3) | D-3 |

---

## 1. Summary

**Media.**
- 39 Swarm identities get interim placeholder atlases: 20 units and 19 structures.
  - Four Swarm units already have verified real atlases: `burrow_scorpion`, `spore_matriarch`, `brood_mite` and
    `rhino_beetle`. `rhino_beetle` is legacy and unverified, but admitted.
- **The source of a placeholder is always a shipped atlas that `audit-media --strict` verifies as real Veo media.**
  - That is 34 atlases today: 17 Directorate structures and 17 units.
  - Its PNG is copied byte for byte (git stores one blob).
  - Its manifest is copied with only `name` changed.
  - It gets a new provenance record, format 5, with a `placeholder` block. The block names the donor, the donor's
    three file hashes and the owner's authority (`Q0223 (b)`). The record copies the donor's per-state clip records
    verbatim, so every frame still names the real clip it came from.
- **Labelled everywhere it is read.**
  - The audit gives it the new status `InterimPlaceholder`, never `Verified`. The required set may not list one.
  - The client's media summary counts placeholders, and the focus card and command tooltip say "interim
    placeholder".
  - Evidence captions say so.
  - A placeholder is never procedural: no concept copy, no still, no frame edited.
- **One data file**, `assets/media/interim_placeholders.ron`, lists every placeholder and its donor. It is the
  register of media still owed.
- **Replacement.** When the owner's g3 clips are baked for an identity (grey matting WP-H4d, or any real bake), the
  bake overwrites the three files. The same commit deletes the entry. A test fails if the list and the files
  disagree.

**Play.**
- A `standard_swarm` loadout: the town hall analogue, 6 workers and 1 Overlord analogue, with 50 minerals, matching
  `standard_automaton`.
- A scenario `assets/scenarios/swarm_skirmish.ron`: Swarm against Directorate on `showcase_canyon`.
- It is playable with `client --skirmish --scenario scenarios/swarm_skirmish.ron` and from the editor's playtest
  loadout combo. The editor default stays `standard_automaton`.

**Simulation.**
- **D-8:** a structure mode may declare `footprint: Some(Underground)`. Once the switch reaches its footprint
  section, the structure's cells become ground-walkable again. They keep refusing building.
  - The mesh drops the structure's walls, and the map records that the footprint is open.
  - The tumor's `burrowed` mode authors it.
  - This adds hashed state: schema 93.
- **D-9:** a creep-bound body (the larva's `requires_creep`) cannot be pushed to a point without creep within its
  reach. This is 5.0.14's `Mover Creep`. It adds no state.
- **D-10:** clicking a larva selects its hatchery's standing larva (`ConjoinedLink`). A train press from a larva
  selection morphs one larva. This is client only, plus one published view field, `larva_of`.

**Tests.** The new and changed tests are in §7. They include the live WP8 card tests on `swarm_skirmish` (Q0182 (b)),
the creep capture, and one new golden replay, `golden_replay_swarm`, recorded in the one re-record.

---

## 2. What exists, and the sources

### 2.1 The owner's answers

Q0223 (b) and Q0182's clarification are quoted above. Q0174 (b) stopped Swarm Veo spending and promises the owner's
pipeline. Since then the pipeline has delivered: the grey matting plan's Amendment 7 (§A7.1) counts 442 g3 clips in
the owner's media repository, for 135 catalog identities. Sylvan Swarm is 41 of them, and Nocturne Coven 33.
- Their states are idle, damaged, construct, walk and attack. There is no **Cast** state and no mode clip.
- WP-H4a–d bakes them into `main` one faction at a time. Sylvan Swarm comes last, after Directorate, Enclave and
  Coven, and each faction needs the owner's sheet approval.
- WP-H1 and WP-H2 are on `main`. WP-H3 (the plates commit to the media repository) and WP-H4 are not.
- The media checkout `~/scratch/media-pipeline` named by that amendment is **not on this machine for this user**
  (checked 2026-12-15).

So the placeholders are interim in the plainest sense: real Swarm clips exist and are queued. This plan builds the
mechanism that lets them replace each placeholder as they land, and leaves a register of what is still owed after
WP-H4d. That remainder is the worker's Cast state, the burrowed-mode clips (B-345), the identities that WP-H4
excludes, and the Coven.

### 2.2 Media today (on `401ebee1`)

- **Admission.** `crates/client/src/media.rs` `load_registry` admits an identity only from its own
  `assets/textures/<slug>.{png,flipbook.ron}`.
  - `load_unit_media` (`asset_baker/src/media.rs`) refuses a manifest whose `name` differs from the slug.
  - Surplus actions are allowed: `require_action` and `require_slices` refuse only missing ones.
  - The client never reads provenance. Its summary says "Media unapproved: …" and is shown in the Lab's media-audit
    panel.
- **Audit.** `asset_baker::media_audit` gives `Verified` only when `verify_provenance` finds no reason:
  - `check_identity`: `name == slug`, format 1 to 4;
  - file hashes;
  - `check_actions`;
  - `check_sharing`;
  - the concept frames;
  - per state, `check_clip` and `check_origin`. `Veo` and `ExternalVeo` ledger lines are matched against the
    **slug**.

  `KnownConceptDuplicate` marks a copy of `concept_video.png`. `duplicate_groups` lists any PNG digest shared by two
  slugs. `media_tests.rs` `real_catalog_media_audit_is_ordered_and_strict_passes_only_with_the_ledger` asserts that
  there are none.
- **Swarm atlases.** `burrow_scorpion` (Idle, Walk, Attack, plus the `burrowed` mode atlas), `spore_matriarch` and
  `brood_mite` are `Veo`, format 1, and listed `Expansion`. `rhino_beetle` has no provenance (`LegacyUnverified`).
- **Verified donors with the states Swarm rows need:**
  - Cast: `welder_drone` only.
  - Constructing: 17 Directorate structures, `aerospace_hangar_dome` to `weapons_arsenal_dome`.
  - Air: `spore_matriarch`, `mothership_carrier`, `saucer_interceptor` and Directorate air units.
- **Unpresentable rows.** The HUD reads `HudArchetype::unpresentable` (`battle_hud/catalog.rs`) and locks a card
  slot with `CardLock::NoMedia`.
- **No match setup screen.** A faction is playable once a loadout fields its town hall. The client's
  `--skirmish --scenario` and the editor's loadout combo (`editor/ui/panels.rs` `render_loadout_selectors`) list
  every loadout. Swarm is unplayable only because no loadout or scenario fields it.

### 2.3 5.0.14 sources (simulation)

- **Tumor footprint.** `CreepTumorBurrowed` uses `Footprint1x1Underground`. It refuses `Dense` (no structure or
  tumor may stand there) but leaves the ground walkable, and `BurrowCreepTumorDown` switches the tumor to it. The
  creep plan's AB-35 names the footprint. The morph-sections plan §14 cites the morph's `Collide` 0.5556 and
  `Stats` 1.
  - While under construction (`CreepTumor`, `CreepTumorQueen`) the footprint is a normal one and blocks walking.
  - The morph's section that switches the footprint (a `Footprint` section, or `Stats` if none) is read in WP0
    (V-1).
- **Larva mover.** `Larva` has `Mover Creep` and `DeathOffCreep` (`liberty` UnitData:6931–6973, as cited in B-282).
  Its pathing layer is creep: it moves only on creep, and dies when creep is gone.
- **Conjoined larva.** `SpawnLarva` `ConjoinedLink SpawnLarvaConjoined` (`liberty` BehaviorData:990–1036, cited in
  B-281). A hatchery's larva form one conjoined selection.

### 2.4 Verify items (WP0 settles them before any code)

| # | Item | Default if unsettled |
|---|---|---|
| V-1 | Which `BurrowCreepTumorDown` section switches the footprint, and its time (`liberty` AbilData, the 5.0.14 mirror used by the creep and morph-sections plans) | The `Stats` end (Q0197 (a)'s reading; Q0227 U-63) |
| V-2 | Every reader of `GameMap::structures()` and of the structure clearance grid: `navmesh/mod.rs` `StructureEdges`, `pathfinding.rs` `mark_structure_walls`, `wall_contact`, `is_clear_within`, `movement/mod.rs` (two sites), `frontier.rs`, `flee.rs`, `structure_reach.rs`, `locomotion.rs` `structure_contact`, `solver.rs` `terrain_step`, `horizon_pass.rs`. Each is sorted as an **obstacle** reader (skips an open footprint) or a **structure** reader (keeps it: targeting, reach, placement, knowledge) | — (a reader that fits neither stops WP4, S-W5) |
| V-3 | `known_blocked_cells` (partial-knowledge placement memory): whether an open footprint is recorded for movement or only for placement | Placement only |
| V-4 | The single place where each pipeline (`Horizon`, `Solver`) commits a contact displacement against terrain (`settle_on_terrain`, `permits_segment`, `slide_target`) | — (S-W6 if there are two independent sites) |
| V-5 | Whether Abduct (`Displace`) and the other forced displacements can target a larva (the ability's target filters) | Allowed. A carried larva dies off creep, as in 5.0.14 |
| V-6 | Whether `spawn_place` puts a released larva on creep (the release ring round a hatchery on creep) | Yes |
| V-7 | Each Swarm identity's publishable actions (`UnitCatalog::publishable_actions`), especially the tumor's and the Nydus Worm's Constructing, the cocoons' Walk and the Queen's Cast | The table of D-3 |
| V-8 | Whether a new scenario's start grants the hatchery's initial larva (5.0.14 starts with 3) | Natural spawn from 0; recorded if so |
| V-9 | Every test that assumes some Swarm identity lacks media (`runtime_media_tests.rs` `presentable_refuses_an_identity_without_media`, `burrowed_stances_without_an_atlas_are_drawn_from_their_units_clips`). The Coven rows and Enclave still lack media | The tests keep passing on Coven or Enclave rows. If one names a Swarm row through the data, it is re-pointed at a Coven twin |

---

## 3. Diagnosis

- **Media gate.** `presentable` needs every publishable action of an identity and of the units it creates. Every
  Swarm structure publishes Constructing (the worker can construct). The worker publishes Cast. So a Swarm start
  needs at least the town hall, the worker, the Overlord analogue, the larva and its egg. Training anything then
  needs that unit's row too. Partial coverage leaves `CardLock::NoMedia` on most of the card, so the plan covers
  every Swarm row.
- **Tumor.** `GameMap::place_structure` clears `BUILDABLE | GROUND_PATHABLE` and sets `OCCUPIED_BY_STRUCTURE` for
  the tumor's cell. `UnitModeSpec` has no footprint field, and the mode switch never touches the map, so the cell
  blocks walking for the tumor's whole life (AB-35).
- **Larva.** `larva/wander.rs` keeps the larva's own walk on creep (`walk_stays_on_creep`). Pushes from other larva
  go through the collision correction, which knows terrain but not creep. A pushed larva dies at the next tick's
  check (`has_creep_near`).
- **Selection.** Larva are individually selectable (B-298 limits their orders to `Morph` and `CancelMorph`). The
  hatchery card's `Hatch` entries send `UnitOrder::Produce` to the hatchery with the most larva left
  (`hatch_recipient`). Nothing groups larva by hatchery, and the view does not publish `larva_of`.

---

## 4. Design decisions

### D-1. What a placeholder is (charter §1.2)

A **placeholder** of identity `S` is a **verified real atlas of another catalog identity `D`** (the donor), installed
as `S`'s own files, with a provenance record that names `D` and marks the atlas interim. Rules:

1. **Real donor only.** `D`'s atlas must audit `Verified` under `--strict`, which means real Veo or real hand-in clips
   checked against the ledger. A `LegacyUnverified` atlas (`rhino_beetle`, `psi_grey`), `concept_video`, another
   placeholder, a test fixture or anything procedural is refused.
2. **States.** `D`'s manifest must hold every action `S` publishes. Surplus actions are kept but never requested:
   `presentable` asks only the published ones.
3. **Untouched pixels.** The PNG is a byte copy. The manifest is a copy with only `name` changed. No frame is
   edited, tinted, cropped, resampled, reordered or re-timed, and no still is animated.
4. **No mode atlases.** A burrowed or other mode of `S` shows `S`'s default (placeholder) atlas with the existing
   burrow looks, as `burrow_scorpion`'s Roach sibling does today
   (`burrowed_stances_without_an_atlas_are_drawn_from_their_units_clips`). Borrowing `burrow_scorpion-burrowed`
   would show a Lurker mound for a Drone, which says nothing true.
5. **Authority.** Only Q0223 (b) authorises placeholders, and only for the Sylvan Swarm faction (the loader refuses
   an entry whose identity is of another faction, D-2). Extending them needs an owner answer (Q0227 (b)).
6. **Never final.** Every reader labels it (D-3 audit, D-6 client, evidence captions). B-378 stays open while the
   list is not empty.

**A compliant source exists**, so the brief's stop condition does not fire: 34 verified donors cover every state the
Swarm rows publish (§2.2, D-3).

### D-2. Data: `assets/media/interim_placeholders.ron`

```ron
// Interim placeholder media (plan docs/plans/2026-12-15-swarm-playable.md D-1 to D-5).
// Authorised by Q0223 (b) for the Sylvan Swarm only. Each entry shows a real, verified atlas of
// another identity until the owner's media pipeline delivers the identity's own clips.
// Remove an entry in the commit that installs the identity's real atlas.
(
    format_version: 1,
    authority: "Q0223 (b)",
    faction: "sylvan_swarm",
    placeholders: [
        (slug: "nectar_worker", donor: "welder_drone"),
        // ... one line per identity, D-3's table
    ],
)
```

- **Loader.** `asset_baker::placeholders::PlaceholderList::load`. It returns a typed `PlaceholderError` and refuses:
  - an unknown slug or donor;
  - a duplicate slug;
  - a slug that is also a donor, or a donor that is itself listed;
  - a slug outside `faction`;
  - a slug listed in `required_set.ron`;
  - a blank `authority`.
- **The list is data** (C6): adding, removing or re-pointing an entry needs no rebuild.

### D-3. Provenance format 5 and the audit status `InterimPlaceholder`

- **The record.** `MediaProvenance` gains `placeholder: Option<PlaceholderRecord>`. It is skipped when `None`, so
  every existing record keeps its bytes. A record carrying it is **format 5** (`PLACEHOLDER_PROVENANCE_FORMAT_VERSION`),
  and the reader accepts 1 to 5.

  ```ron
  placeholder: Some((
      donor: "welder_drone",
      donor_atlas_sha256: "…",       // equals this record's atlas_sha256
      donor_manifest_sha256: "…",
      donor_provenance_sha256: "…",
      authority: "Q0223 (b)",
  )),
  ```

  - `name` is `S`. `atlas_sha256` is the shared PNG's hash, and `manifest_sha256` is `S`'s renamed manifest's hash.
  - `bake`, `states` and `morphs` are the donor record's, copied verbatim, so each state still names the real clip,
    origin and ledger line it was baked from.
- **The audit.** For a record with `placeholder`, `verify_provenance` runs every check of a real record, with two
  changes:
  - `check_origin` matches ledger lines against `placeholder.donor`, not `S`;
  - a new check, `check_placeholder`, requires:
    - the donor's current files to hash as recorded;
    - the donor to audit `Verified`;
    - the manifests to be equal except for `name`;
    - `S` to be listed with that donor in `interim_placeholders.ron`.

  A record with no reasons gets the **new status `MediaAuditStatus::InterimPlaceholder`**, never `Verified`.
  Failures are new `UnverifiedReason` variants: `PlaceholderDonorChanged`, `PlaceholderDonorUnverified`,
  `PlaceholderNotListed` and `PlaceholderManifestDiffers`.
- **Strict.** `audit-media --strict` additionally requires:
  - every installed placeholder to be `InterimPlaceholder` with no reasons;
  - every listed entry to be installed;
  - no required-set identity to be a placeholder.

  It prints `N interim placeholder(s) (Q0223 (b))` after its verified count.
- **Duplicates.** `duplicate_groups` stays a report. `media_tests.rs` changes its assertion from "no group" to
  "every group is exactly one donor and its listed placeholders".
- **`verify-media`** (grey matting A7.5) skips a placeholder record and checks its donor. If a g3 donor is later
  baked, the placeholder's copied `media` references are its donor's, and re-baking them under `S`'s name would
  compare the wrong manifest.

**Donor table** (the agent's call under Q0020; WP0 confirms each with V-7 and `placeholders check`). Rule, in order:
1. the donor holds every published state;
2. it is a Swarm donor, then an Enclave donor, then a Directorate one, so that Swarm units do not look like the
   Directorate opponent of `swarm_skirmish`;
3. it has the same mover (ground or air);
4. it is a different donor from its neighbours where the pool allows;
5. structures come from Directorate domes of the same footprint where possible, never `foundry_core_dome` for the
   Swarm town hall (the opponent's).

| Swarm identity (analogue) | Published states (V-7) | Donor |
|---|---|---|
| `nectar_worker` (Drone) | Idle, Walk, Attack, Cast | `welder_drone` (the only verified Cast) |
| `amber_pollen_dome` (Overlord) | Idle, Walk | `mothership_carrier` |
| `amber_ferry_dome`, `amber_ferry_cocoon` (transport Overlord, its cocoon) | Idle, Walk | `mothership_carrier` |
| `hive_matron` (Queen) | Idle, Walk, Attack | `burrow_scorpion` |
| `razor_mantis` (Zergling), `volatile_tick` (Baneling), `baneling_cocoon` | Idle, Walk, Attack / Idle | `brood_mite` |
| `grove_larva`, `grove_larva_egg` | Idle, Walk / Idle | `brood_mite` |
| `mortar_stag` (Ravager), `ravager_cocoon` | Idle, Walk, Attack / Idle | `burrow_scorpion` |
| `thorn_viper` (Hydralisk), `lurker_egg` | Idle, Walk, Attack / Idle | `burrow_scorpion` |
| `mycelium_shaman` (Infestor), `stag_behemoth` (Ultralisk) | Idle, Walk / Idle, Walk, Attack | `burrow_scorpion` |
| `sonic_bat` (Mutalisk), `tongue_chameleon` (Viper) | Idle, Walk, Attack / Idle, Walk | `saucer_interceptor` |
| `sky_leviathan` (Corruptor), `brood_lord_cocoon` | Idle, Walk, Attack / Idle, Walk | `spore_matriarch` |
| `ancient_tree_dome` (Hatchery, 5×5) | Idle, Constructing | `orbital_relay_dome` |
| `canopy_grove_dome` (Lair), `primal_world_tree_dome` (Hive) | Idle, Constructing | `planetary_bulwark_dome` |
| `spore_vent_dome` (Extractor) | Idle, Constructing | `plasma_siphon_dome` |
| `spawning_hollow_dome` | Idle, Constructing | `assembly_bay_dome` |
| `metamorphic_chamber_dome` | Idle, Constructing | `mechanics_lab_dome` |
| `carapace_mound_dome` | Idle, Constructing | `fortress_bunker_dome` |
| `caustic_nursery_dome` | Idle, Constructing | `machining_plant_dome` |
| `spine_den_dome` | Idle, Constructing | `covert_ops_nexus_dome` |
| `burrow_spire_dome` | Idle, Constructing | `aerospace_hangar_dome` |
| `infestation_nursery_dome` | Idle, Constructing | `weapons_arsenal_dome` |
| `subterranean_network_dome`, `tunnel_maw_dome` (Nydus) | Idle, Constructing | `fusion_reactor_dome` |
| `behemoth_den_dome` | Idle, Constructing | `mechanics_lab_dome` |
| `thorn_lasher_dome`, `spore_spire_dome` (crawlers, 2×2) | Idle, Constructing | `flak_array_dome` |
| `chitin_spire_dome` (Spire), `apex_spire_dome` | Idle, Constructing | `tech_module_pod` |
| `moss_seedpod_dome` (Creep Tumor, 1×1) | Idle (Constructing per V-7) | `radar_beacon_dome` |

That is 39 entries. If a capture (WP6) shows two identities that a player cannot tell apart where it matters, the
donor changes in data. That is an amendment note, not a code change.

### D-4. The tool: `asset_baker placeholders install | check`

- **`placeholders install [--slug S…]`** reads the list. For each entry:
  1. it audits the donor (strict, against the ledger);
  2. it checks the states (D-1 rule 2) against `publishable_actions` from the catalog;
  3. it refuses to overwrite an atlas of `S` that is not itself a placeholder (typed
     `PlaceholderError::RealAtlasPresent`), because a real atlas always wins;
  4. it writes `S.png` (byte copy), `S.flipbook.ron` and `S.provenance.ron` (format 5) to `assets/textures/`.

  It is idempotent: a re-run with unchanged donors writes identical bytes. It writes nothing on any failure,
  checking every entry first. It never runs `ffmpeg` and never reads `assets/videos/`.
- **`placeholders check`** runs the audit's placeholder checks and the two-way list ↔ files agreement, writing
  nothing. CI runs it through `provenance_tests.rs` (§7).
- `crates/client/tests/data/flipbook_coverage.ron` lists the 39 slugs under `catalog_units`, as for any atlas.

### D-5. Replacement

- **Normal route: grey matting WP-H4d** (and any later real bake of a Swarm identity):
  1. `bake-unit-videos --media-source …` writes `S`'s real files over the placeholder's. The baker treats a
     placeholder record as replaceable; a real record it refuses to overwrite without `--rebake`, as today.
  2. In the same commit, the entry is deleted from `interim_placeholders.ron`.
  3. `placeholders check` and strict fail if either half is missing.
- **When WP-H4 excludes an identity** (A7.7), or the g3 set lacks a state the row publishes (the worker's Cast), the
  identity cannot ship whole. It keeps its placeholder. A7.7's "ships whole or not at all" holds: a g3 Idle is never
  mixed with a placeholder Cast in one atlas.
- **Donor re-baked.** If a Directorate donor gets its g3 atlas first (WP-H4a), its placeholders' records go stale
  (`PlaceholderDonorChanged`). That WP-H4 package re-runs `placeholders install` in its commit. Its checklist gains
  that line (§10, an amendment note to the grey matting plan, filed by WP8).
- **Empty list.** B-378 closes when the list is empty. The file then stays with `placeholders: []`.

### D-6. Client: labelled, not substituted

- `load_registry` reads `interim_placeholders.ron` once (through `asset_baker::placeholders`). `Entry` gains
  `placeholder: Option<String>` (the donor's display name).
  - Admission is unchanged: own files, exact binding.
  - The summary becomes "Media unapproved: … ; N interim placeholders (Q0223 (b))."
- `HudArchetype` gains `placeholder: Option<String>`. The focus card draws one muted line, "Interim placeholder
  media: shows <donor display name>". The command card tooltip of a placeholder product ends with the same phrase.
  - The strings are built at load, so the steady state allocates nothing (`sync_allocation_count_tests` unchanged).
- Captures and evidence of Swarm matches state in their caption that the Swarm media are interim placeholders.
- No placeholder appears in a showcase take (`showcase_storyboard_tests` reads the showcase scenarios, which this plan
  does not edit).

### D-7. Playable Swarm start

- **`assets/catalog/start_loadouts.ron`** gains `standard_swarm`, "Sylvan Swarm — standard start", with
  `town_hall: "ancient_tree_dome"`, `nectar_worker` ×6, `amber_pollen_dome` ×1 and
  `starting_resources: Some((minerals: 50, gas: 0))`. The economy matches `standard_automaton` (the project's start
  rule). The Overlord analogue supplies the start, as in 5.0.14.
  - Initial larva: V-8. If the start grants none, the hatchery's natural spawn fills to 3 within about 48 s
    (3 × 267.857 ticks). That is recorded as a minor deviation in B-378's text, unless the scenario format already
    supports a start count. No code is added for it in this plan (§14).
- **`assets/scenarios/swarm_skirmish.ron`**: `showcase_canyon`, slot 0 `standard_swarm`, slot 1
  `standard_automaton`, and a fixed seed.
  - `skirmish.ron`, `default_battle.ron` and the showcase scenarios are not edited.
  - `editor_default` stays on `standard_automaton`.
- **Test:** `runtime_battle_tests.rs` `every_identity_a_shipped_loadout_fields_is_presentable`. It reads every
  loadout and scenario, the identities each fields or can train, build or morph from the start (the tech closure, from
  the catalog), and asserts `presentable` for each. It names no slug.

### D-8. Walkable burrowed tumor (Q0175 (a))

- **Data.** `UnitModeSpec` gains `footprint: Option<ModeFootprint>` (serde default `None`). `ModeFootprint::Underground`
  means: the structure's cells allow ground walking and keep refusing building. This is 5.0.14's
  `Footprint1x1Underground` class.
  - An optional `footprint_ticks: Option<u32>` gives the section time within the channel (V-1). `None` means the
    `Stats` end.
  - The tumor's `burrowed` mode authors `footprint: Some(Underground)` and, if V-1 finds a section, its ticks,
    rounded half up (U-55's rule).
- **Validation** (`catalog/modes.rs`, typed errors). It is allowed only:
  - on a structure row;
  - on a mode with no leave path, since an Underground footprint left again would need to clear units from its cells,
    which no source describes;
  - with `footprint_ticks` below the channel.
- **Map.**
  - `GameMap::open_structure_footprint(id)` sets `PlacedStructure::ground_open = true`. For each cell it restores
    `GROUND_PATHABLE` from the cell's `prior_flags`, and keeps `OCCUPIED_BY_STRUCTURE`, `occupying_structure` and the
    cleared `BUILDABLE`.
  - `remove_structure` restores `prior_flags` as today.
  - `can_place_building_where` already refuses on `OCCUPIED_BY_STRUCTURE`, so the tumor keeps other structures and
    tumors off its cell (5.0.14 `Dense`).
- **Switch.** The mode switch calls one new function, `world/footprint_switch.rs` `apply_mode_footprint`, at the
  footprint time on the channel's clock (`switch_clock`, morph-sections D-1). It then calls
  `Pathfinder::recompute_clearance`, as placement does.
- **Readers (V-2).**
  - Obstacle readers skip a `ground_open` structure: `StructureEdges`, `mark_structure_walls`, `wall_contact`,
    `is_clear_within`, the movement and flee sites, and `terrain_step`.
  - Structure readers keep it: targeting, `structure_reach`, placement, knowledge, attack priority and creep.
  - The open structure stays a target. Melee reaches it at its footprint as today; standing on it is now allowed.
- **Hashed.** `PlacedStructure::ground_open` is encoded with `map.structures()`. The cell flags and `nav_version` are
  already hashed. Schema **93**.

### D-9. Larva held to creep (B-282)

- **The rule.** 5.0.14's `Mover Creep` makes creep the larva's pathing layer. So a creep-bound body's terrain test is
  ground ∩ (creep within reach): a contact correction (push or slide) that would end where no creep lies within
  `radius + creep_radius_bonus` is cut back along its segment to the last sample that keeps creep. The sampling is
  `walk_stays_on_creep`'s (`WALK_SAMPLE_STEP`, half a step inside the reach). If no sample keeps creep, the correction
  is dropped.
- **Where.** At the single commit point of a contact displacement against terrain in each pipeline (V-4). The
  movement profile carries `creep_reach: Option<SimScalar>`, derived at catalog load from
  `larva_body.requires_creep`. Movement code reads only that field (C5).
- **Not clamped.**
  - A forced displacement (`Displace`, V-5) is not clamped: 5.0.14 kills a larva carried off creep (`DeathOffCreep`),
    which the existing death check does.
  - Creep receding under a larva kills it, as now.

  B-282's "carried" clause is therefore restated as 5.0.14 behaviour.
- **State.** No new state: a pure function of the hashed creep field and positions. No schema step.

### D-10. Conjoined larva selection (B-281), client

- **View.** `PlayerView`'s own-unit view gains `larva_of: Option<EntityId>` (presentation output, unhashed, skipped
  when `None`).
- **Selection.** In `battle_input` (`apply_click`, `units_in_box`, control groups), selecting a larva selects every
  standing larva of the same `larva_of` (`ConjoinedLink`). Shift-click toggles the whole group. Box selection already
  picks units before structures and adds whole groups.
- **Training from larva.** The larva's `Morph` entries on the card send `UnitOrder::Produce` to the larva's hatchery,
  the same command the hatchery card sends. The recipient is the selected group's hatchery with the most standing
  larva not yet ordered this frame, the lowest id on a tie: `hatch_recipient`'s rule (Q0227 U-64). The simulation
  then consumes its lowest-id idle larva (morphs D-9).
- **The panel** shows the group as larva of each hatchery, with the count.
- B-298 still holds: a larva accepts only morph orders.

### D-11. Live card tests (Q0182 (b))

New `crates/client/tests/swarm_card_live_tests.rs` runs `swarm_skirmish` through the skirmish harness with the real
runtime assets. GPU children go through `support/gpu_run.rs`. It asserts:
- the hatchery card's larva line and inject timer;
- the egg and cocoon cards;
- the conjoined selection (D-10);
- a hatch from a larva selection;
- the placeholder line (D-6);
- creep spreading from the town hall, with a capture for the creep plan's §9 acceptance (B-63a).

### D-12. The Nocturne Coven rows hold

- The tumor's `footprint` and `footprint_ticks` and the larva's `requires_creep` are inherited by their Coven twins
  through `faction_derivations.ron` (modes and capabilities are copied).
- Coven slugs are **not** placeholders (D-1 rule 5): the loader refuses a non-Swarm entry. No Coven loadout is added,
  so the Coven stays unplayable until its g3 batch (WP-H4c) or an owner answer (Q0227).
- `faction_derivation_tests.rs` gains P-14.

### D-13. Alternatives considered

- **Resolve a missing identity to a donor at run time** (an alias table in the client). Rejected: it is the
  "registry substitution" plan 39 removed. Own files plus a record keep the binding exact and the audit truthful.
- **Re-bake donor clips under the Swarm slug.** Rejected: new PNG bytes (about 5 MB × 39 in git), a bake that could
  pass as the identity's own, and nothing gained over a byte copy.
- **Procedural or tinted stand-ins.** Forbidden (charter §1.2).
- **Placeholders only for the creep-play set.** Rejected: the HUD would lock most of the card (`NoMedia`), and the
  live card tests could not train.
- **Wait for WP-H4d.** That was Q0223 (a), which the owner declined. This plan makes the hand-over automatic.
- **Incremental mesh update for the tumor.** Out of scope: the full rebuild is what every placement does, and a
  tumor's placement already pays it. S-W7 guards the cost.

---

## 5. What is published

- `PlayerView` own-unit `larva_of: Option<EntityId>` (D-10). Unhashed, and skipped when `None`.
- Nothing else. The open footprint shows in the published terrain and pathing the way any cell flag already does.

## 6. Determinism and checksum

- **Hashed addition:** `PlacedStructure::ground_open: bool`, encoded with each structure in `map.structures()` order
  after its `prior_flags`.
- **Schema 93 provisional** (`main` at 92). It renumbers at WP4 if another plan lands first.
- D-9 adds no state. D-10 is client-side plus an unhashed view field. The media work touches no simulation file.
- **One re-record.**
  - WP4 adds `ground_open` unencoded first and runs the trace-identity probe over WP3–WP4 at schema 92. Every golden
    checkpoint and pin without a burrowing tumor must be identical.
  - It then encodes the field at 93.
  - WP7 re-records once, adding `golden_replay_swarm` (D-7's scenario, every checkpoint at 93).
  - Between WP4 and WP7 the golden tests are red by design, so the round that builds WP4–WP8 hands back only after
    WP8 (§11).

---

## 7. Acceptance: principled properties (fixed before implementation)

| # | Property | Test |
|---|---|---|
| P-1 | `placeholders install` on the shipped list writes, for each entry, a PNG byte-identical to the donor's, a manifest equal to it except `name`, and a format-5 record. A second run changes no byte | `asset_baker/tests/placeholder_tests.rs` `install_copies_and_is_idempotent` |
| P-2 | Install refuses (writing nothing for any entry) when: the donor is `LegacyUnverified`; the donor is `concept_video`; the donor is a placeholder; a published state is missing; the slug has a real atlas; the slug is not Swarm; the slug is in the required set | `placeholder_tests.rs` `install_refuses_each_invalid_entry` (temporary bundles) |
| P-3 | The audit gives each installed placeholder `InterimPlaceholder` with no reasons. A changed donor byte gives `PlaceholderDonorChanged`, an unlisted record `PlaceholderNotListed`, and an edited frame of the placeholder fails the file hash | `provenance_tests.rs` `placeholders_audit_as_interim_and_never_verified` |
| P-4 | Strict passes on the shipped bundle, prints the placeholder count, and fails if a listed entry is missing or a placeholder is put in the required set | `media_tests.rs` (changed) |
| P-5 | Every duplicate PNG group is one donor and its listed placeholders | `media_tests.rs` (changed assertion) |
| P-6 | Every existing record (formats 1 to 4) round-trips byte-identically; format 5 is read | `manifest_tests.rs`, `provenance_tests.rs` |
| P-7 | Every identity a shipped loadout fields or can make from its start is presentable; Swarm's start included | `runtime_battle_tests.rs` `every_identity_a_shipped_loadout_fields_is_presentable` |
| P-8 | The focus card of a placeholder identity shows the interim line naming the donor; a real identity's does not; the summary counts placeholders; steady state allocates nothing | `battle_card_tests.rs`; `sync_allocation_count_tests.rs` unchanged |
| P-9 | A burrowed tumor: a Zergling analogue ordered across its cell walks straight over it after the footprint time and detours before it; a structure and a second tumor are refused on the cell for its whole life; the cell walks again and builds again after the tumor dies | `crates/sim_core/tests/tumor_footprint_tests.rs` `burrowed_tumor_is_walkable_not_buildable` |
| P-10 | Validation refuses `footprint` on a unit row, on a leavable mode, and `footprint_ticks` at or past the channel | `catalog/modes.rs` unit tests |
| P-11 | The mesh after opening equals the mesh built for a map where the structure never stood but its cells keep `OCCUPIED_BY_STRUCTURE` (the readers of V-2 agree) | `sim_map` unit test `open_footprint_mesh_matches_unoccupied_ground` |
| P-12 | Larva pushed by a crowd of larva at a creep edge never end a tick without creep within reach; a larva abducted (if V-5 allows) or left by receding creep dies as before | `larva_tests.rs` `pushed_larva_stay_on_creep`, `carried_larva_die_off_creep` |
| P-13 | Clicking one larva selects its hatchery's standing larva and no other's; a press from that selection orders `Produce` on that hatchery; two hatcheries' groups follow U-64 | `battle_input` tests, `battle_card_tests.rs` |
| P-14 | The Coven tumor twin carries `footprint`; the Coven larva twin is creep-bound; no Coven slug is listed | `faction_derivation_tests.rs`; `placeholder_tests.rs` |
| P-15 | Checksum encodes `ground_open`; schema 93; the WP4 probe identical at 92 for worlds without a burrowing tumor | `checksum_state_tests.rs`; evidence |
| P-16 | Live: `swarm_skirmish` runs through the harness with real assets; WP8 cards, conjoined selection, a hatch, the placeholder line and creep growth (D-11) | `swarm_card_live_tests.rs` |
| P-17 | Determinism: the four builds give identical `golden_replay_swarm` and P-9/P-12 worlds | determinism jobs |

---

## 8. Worlds that move (predicted)

WP0 counts on every pinned world (goldens, `golden_replay_coven`, the matrix at its seeds of record, the movement
harness's development range, the showcase scenarios):
- (a) a tumor that burrows;
- (b) a larva contact correction that ends without creep within reach.

- **WP1, WP2 and WP5** touch no simulation and move no world. **WP3** moves only worlds with (b), each by a larva
  that now survives where it died. The prediction is zero, since larva push only larva, by at most their radius
  (S-W3).
- **WP4** moves every world with (a) in checksum: `nav_version` steps once more per burrow. Routes change only where
  a ground unit's path or contact meets a tumor cell. `golden_replay_coven` (a Coven tumor, if it plants one) and the
  creep throughput scenario are the expected cases. Each moved world is restated with a trace at WP7 (Q0190 (a)). A
  unit that stalls on or beside an open tumor cell is a bug (S-W4).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-W1 | Any step would place media under `assets/` that is not a byte copy of a strict-verified real atlas (a concept copy, a still, an edited frame, a procedural or fixture atlas), or a check needs a clip that does not exist | Stop and escalate (charter §1.2); author no stand-in |
| S-W2 | A placeholder would be `Verified`, listed in the required set, or shown without its label | Stop; it is a provenance bug |
| S-W3 | A golden checkpoint, pin or matrix battle differs after WP3 outside worlds with event (b) | Stop; report the first differing tick and entity |
| S-W4 | After WP4 a ground unit stalls on or next to an open footprint, or a structure is placed on a tumor cell | Stop; broken behaviour |
| S-W5 | A reader of V-2 fits neither class, or D-8 needs a change in `movement/**` beyond skipping open footprints | Stop; amend D-8 |
| S-W6 | V-4 finds two independent commit points per pipeline, so D-9 would need two copies of the rule | Stop; the orchestrator decides between one shared helper and amending |
| S-W7 | The `creep` throughput row below 25 ticks/s, or callgrind `64x64, 400` above +2 % Ir per tick against the base | Stop; report. Incremental mesh updates need their own plan |
| S-W8 | A determinism difference between the four builds | Stop; report the row |
| S-W9 | Production code names a unit, structure, faction, mode or donor (C5), or embeds the placeholder list (C6) | Stop; read the data |
| S-W10 | A verify item contradicts §2.3 or a default of Q0227 | Stop before the affected WP; the orchestrator amends |
| S-W11 | WP-H4d lands Swarm atlases during the build | Not a stop: the builder rebases, deletes those entries (D-5) and records it |

---

## 10. Client consequences

- New: the placeholder line and summary (D-6), conjoined selection (D-10), and the `--scenario` route to
  `swarm_skirmish` (no new flag).
- No shader, effect or flipbook format changes.
- The skirmish AI is not taught Swarm play (F-W2); the opponent slot runs as `skirmish.ron`'s does.
- **Grey matting plan note (filed by WP8 as an amendment pointer there):** each WP-H4 package re-runs
  `placeholders install` when it re-bakes a donor, and WP-H4d deletes the list entry of each identity it bakes.

---

## 11. Work packages (commit order)

Base: `origin/main`. Each implementation round hands back after `git merge origin/main`, `cargo gate quick` and its
targeted tests. A verifier runs `cargo gate package` once, on the final tree (Q0061, owner 2026-12-12). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, and any workspace `cargo test` runs under
`flock -o ~/scratch/gate.lock`. GPU commands use `with-gpu-lock` with `WGPU_BACKEND=vulkan` and `VK_ICD_FILENAMES`.

**Rounds.**
- **Round A** (one agent, branch `swarm-build`) builds WP0–WP3. They add no hashed state, and goldens and pins stay
  identical (S-W3).
- **Round B** (the same branch) builds WP4–WP8 in order and hands back only after WP8.
- Then one package gate.

### WP0: records, verify items and counters (XS; docs and scratch)
- Settle V-1 to V-9 into `docs/evidence/2026-12-15-swarm-playable.md` §1, with the V-7 table of published states.
- Register B-378 (§15).
- Run the §8 counters on the base.
- Confirm D-3's donor table with a dry `placeholders check` once WP1 exists. Record any changed donor.

### WP1: placeholder machinery (M; `asset_baker`)
- `placeholders.rs`: the list, the loader and `PlaceholderError`.
- In `provenance.rs`: format 5 and `PlaceholderRecord`.
- In `media_audit.rs`: `check_placeholder`, the status, the reasons and the strict rules.
- The `placeholders install | check` subcommands.
- `verify-media` skips placeholder records.
- P-1 to P-6, using temporary bundles only. No `assets/` change yet besides an empty-list
  `interim_placeholders.ron`.
- `test-gates.md` names the subject. A `crates/gate/suites.ron` path rule maps `assets/media/interim_placeholders.ron`
  to `provenance_tests` and `placeholder_tests` (C22).

### WP2: install, start, label (M; data, `client`)
- Fill the list (D-3) and run `placeholders install`. Update `flipbook_coverage.ron`.
- Add `standard_swarm` and `swarm_skirmish.ron`.
- Client D-6.
- P-7 and P-8. Re-point V-9's tests if needed. `audit-media --strict` green.

### WP3: larva held to creep (S; `sim_core`)
- D-9, P-12, P-14 (larva half).
- Close B-282.

### WP4: open footprints and the schema (M; `sim_types`, `sim_map`, `sim_core`, data, checksum)
- Implement D-8 with `ground_open` unencoded first.
- Run the probe at 92 (§6), then encode at **93**.
- P-9 to P-11, P-14 (tumor half), P-15.
- Run the §8 (a) counter and record every moved world. Close Q0175's AB-35 deviation.

### WP5: conjoined larva selection (S; `sim_types` view field, `sim_core` view, `client`)
- D-10 and P-13.
- Close B-281.

### WP6: live card tests and the creep capture (S; `client` tests, evidence)
- D-11 and P-16.
- The capture goes in `~/scratch/swarm-build/captures/`, linked from the evidence with the placeholder caption.
- Close B-63a.

### WP7: the one re-record and the restatement (S; fixtures, evidence)
- Re-record goldens and pins once, and add `golden_replay_swarm`.
- Restate each moved world with a trace.

### WP8: bookkeeping (XS; docs)
- `DESIGN.md` §4: B-63a, B-281 and B-282 fixed; B-345 closed into B-378; the media-coverage row.
- `## As built`.
- The README row's status and evidence.
- The grey matting plan's amendment pointer (§10).
- Q0227's state.

---

## 12. File ownership

| WP | Files |
|---|---|
| WP0 | `docs/evidence/2026-12-15-swarm-playable.md` (new), `DESIGN.md` §4 |
| WP1 | `crates/asset_baker/src/{placeholders.rs (new), provenance.rs, media_audit.rs, media_verify.rs, main.rs, error.rs, lib.rs}`, `crates/asset_baker/tests/{placeholder_tests.rs (new), provenance_tests.rs, media_tests.rs, manifest_tests.rs}`, `assets/media/interim_placeholders.ron` (new), `crates/gate/suites.ron`, `docs/guides/test-gates.md` |
| WP2 | `assets/media/interim_placeholders.ron`, `assets/textures/<39 slugs>.{png,flipbook.ron,provenance.ron}`, `crates/client/tests/data/flipbook_coverage.ron`, `assets/catalog/start_loadouts.ron`, `assets/scenarios/swarm_skirmish.ron` (new), `crates/client/src/{media.rs, battle_hud/catalog.rs, battle_hud/card.rs, battle_hud/panels.rs, lab_ui.rs}`, `crates/client/tests/{runtime_battle_tests.rs, battle_card_tests.rs, runtime_media_tests.rs}` |
| WP3 | `crates/sim_core/src/{movement/collision.rs or the V-4 site, movement profile, catalog (derivation of creep_reach)}`, `crates/sim_core/tests/larva_tests.rs` |
| WP4 | `crates/sim_types/src/commands.rs` (`UnitModeSpec`, `ModeFootprint`), `crates/sim_map/src/{grid.rs, navmesh/mod.rs, pathfinding.rs}`, `crates/sim_core/src/{world/footprint_switch.rs (new), world/mode_switch.rs, catalog/modes.rs, catalog/derivation.rs, checksum.rs, checksum/encoding.rs}` plus the V-2 readers, `assets/catalog/structures.ron` (`moss_seedpod_dome`), `crates/sim_core/tests/tumor_footprint_tests.rs` (new) |
| WP5 | `crates/sim_types/src/player_view.rs`, `crates/sim_core/src/player_view.rs`, `crates/client/src/{battle_input/mod.rs, battle_selection.rs, battle_hud/card.rs, battle_hud/actions.rs}` |
| WP6 | `crates/client/tests/swarm_card_live_tests.rs` (new), the evidence file |
| WP7 | golden and pin fixtures, `golden_replay_swarm` (new), the evidence file |
| WP8 | `DESIGN.md`, `docs/plans/README.md`, this plan, `docs/plans/2026-12-09-grey-backdrop-ml-matting.md` (pointer), `docs/questions/open/0227-swarm-placeholder-details.md` |

---

## 13. Owner questions

**Filed:** [Q0227](../questions/open/0227-swarm-placeholder-details.md). Blocking: no. It asks one real choice and
two engine details:
- **(main choice)** Placeholders stay Sylvan Swarm only, as Q0223 named (default (a)). (b) extends the same mechanism
  to the Nocturne Coven and the Cosmic Enclave, with a loadout each.
- **U-63:** with no section in the data that switches the footprint (V-1), the tumor's ground opens at the burrow's
  `Stats` end (default), as Q0197 (a) reads a missing section.
- **U-64:** a train press from larva of several hatcheries goes to the hatchery with the most standing larva not yet
  ordered, the lowest id on a tie (default, the client's existing `hatch_recipient` rule). 5.0.14's distribution
  across conjoined groups is not stated in the data.

**Closed by this plan** (moved to `closed/` with a Resolution in the planning commit):
- **Q0175:** (a) is carried out by D-8 and WP4.
- **Q0173:** its aim, a Swarm start where creep is seen, is carried out on interim placeholders by D-7 and WP6. Making
  the media itself is the owner's pipeline (Q0174 (b), grey matting WP-H4d). What is still owed is tracked by B-378
  and `interim_placeholders.ron`.

**Not closed:** Q0144 stays in `open/`. Its answer asks for a real Veo clip of the escort, Swarm spending is stopped,
and Q0223 (b) left B-235 open.

---

## 14. Out of scope and decisions recorded (Q0002)

| Item | Reason |
|---|---|
| B-235, Q0144 (b): Brood Lord escorts drawn | A real escort clip is required (Q0144 (b)). Q0223 (b) keeps it open; a placeholder escort would not meet Q0144's answer |
| B-327, Swarm casters' channel clips | Q0223 (b) keeps it open. No donor holds a channel clip, and the Idle interim is unchanged |
| Coven and Enclave playability | Not authorised by Q0223 (Q0227) |
| Real Swarm clips | The owner's pipeline (grey matting WP-H4d). This plan only hands over to it (D-5) |
| Burrowed-mode clips | Owed. B-345's remainder moves into B-378. No mode placeholder (D-1 rule 4) |
| A start count of larva | 5.0.14 starts with 3; V-8 decides whether the scenario format grants them. No new start mechanism here |
| 5.0.14 `NoBuild` clearing for tumors (a tumor may stand on unbuildable ground) | AB-35's other clause, a placement rule; not asked by Q0175. Stays recorded in AB-35 |
| Incremental navigation-mesh update | Full rebuild as for every placement (D-13, S-W7) |
| Skirmish AI for the Swarm (F-W2) | The skirmish AI is not taught larva, creep or tumors |
| `SelectLarva`-style hatchery button | Not needed for B-281. Clicking any larva selects the group |

**Decisions.**
- F-W1: the donor table is the agent's visual call (Q0020) and is data.
- F-W2: no AI work.
- F-W3: `rhino_beetle` (a Swarm unit with unverified legacy media) is neither a donor nor a placeholder. It stays as it
  is until WP-H4d.

---

## 15. Bug rows

Registered at WP0:
- **B-378:** "(Presentation, interim.) Sylvan Swarm identities are drawn with interim placeholder media under Q0223 (b):
  real atlases of other identities, listed in `assets/media/interim_placeholders.ron`, audited `InterimPlaceholder`
  and labelled in the client. Also owed: the Swarm burrowed-mode clips (from B-345) and the worker's Cast. Open until
  the list is empty."

Reserved: **B-379 and B-380**, for findings during the build (V-2, V-4).

Closed by this plan: B-63a (WP6), B-281 (WP5) and B-282 (WP3); B-345 closes into B-378 (WP8). B-235 and B-327 stay
open.

## 16. Risks

| Risk | Mitigation |
|---|---|
| A placeholder is mistaken for final art | Status `InterimPlaceholder` (never `Verified`), strict rules, the client line, captions, and B-378 open (S-W2) |
| Several Swarm units share a donor and look alike | Labelled cards; donors are data and change by amendment (D-3) |
| A donor is re-baked by WP-H4a–c and its placeholders go stale | `PlaceholderDonorChanged` fails strict; the WP-H4 checklist re-runs install (D-5) |
| An extra mesh rebuild per tumor costs throughput | S-W7 on the `creep` row and callgrind |
| An obstacle reader missed in V-2 lets units collide with an open tumor | P-11 compares the mesh; P-9 walks a unit over the cell under both pipelines |
| The duplicate-PNG test loosened too far | P-5 accepts only donor-plus-listed-placeholder groups |
| `verify-media` re-bakes a placeholder under the wrong name | It skips placeholder records (WP1) |

## 17. Numbers (verified on `origin/main` `401ebee1`, 2026-12-15)

- Checksum schema **93** provisional (`main` at 92).
- Bugs: **B-378** registered at WP0; **B-379 and B-380 reserved**. The next free number is then B-381.
- Question **Q0227**; engine details **U-63 and U-64** (U-58 to U-62 are the cast-facing plan's).
- Provenance format **5** (4 is the grey matting plan's).
- No new `UnitOrder` tag.
- Scratch: `~/scratch/plan-swarm/` (planning), `~/scratch/swarm-build/` (build records).

## As built (round A: WP0–WP3, branch `swarm-build`, 2026-12-15)

Evidence: [`docs/evidence/2026-12-15-swarm-playable.md`](../evidence/2026-12-15-swarm-playable.md) §1–§4 (round A)
and §5–§8 (round B, after this section's round A list).

- **WP0.** V-1 to V-9 settled (evidence §1). **V-3 contradicts its default:** `known_blocked_cells` is read by
  movement (locomotion, follow, groups, attack dash) as well as by placement, so "placement only" cannot hold in one
  array. **S-W10 fires before WP4**: the orchestrator amends D-8 (proposed: a placement-only record of an open
  footprint, or the movement readers skip it). V-2 found six obstacle readers that test the cell flag directly and
  D-8 does not list (`classify_cell`, `cardinal_edge_is_connected`, `ground_footprint_connected`,
  `partly_known_contours`, `cell_is_walkable`, `start_approaches`); each fits the obstacle class (not S-W5). V-4: one
  commit point per pipeline (not S-W6). B-378 registered.
- **WP1.**
  - The CLI is the binary module `placeholders_cli.rs` (as `plates_cli.rs` and the others are), not code in
    `main.rs`.
  - `AuditInputs` and `VerifyContext` gained `placeholders`; `verify_provenance_verdict` returns the reasons and the
    record's `PlaceholderRecord`, and `verify_provenance` keeps its signature.
  - `MediaAuditRecord` gained `placeholder_donor`, and the report (format 3) gained `placeholder_problems`, which
    strict requires empty. The donor's own `Verified` grade is checked by the audit after every identity is graded
    (`PlaceholderDonorUnverified`), not inside `verify_provenance`.
  - `rebake` passes over a placeholder's record, and says so, as `verify-media` does.
  - P-1 to P-4 and P-6 are in `placeholder_tests.rs`, P-3 included (its bundles of real donors are shared there);
    `provenance_tests.rs` `every_shipped_provenance_file_verifies` accepts a shipped placeholder only as
    `InterimPlaceholder` with no reason.
  - The hand-in test's temporary bundle drops the copied list, since it ships none of the listed atlases.
- **WP2.**
  - D-3's 39 donors installed unchanged.
  - "`HudArchetype`" is `ArchetypeCommands` in the code: it gained `placeholder`, set by
    `CommandCatalog::label_placeholders` from `ClientMediaStatus::placeholder_line`.
  - A list that fails to load is recorded as the media status's failure (`ClientMediaError::PlaceholderList`).
  - **P-7 is narrowed** (evidence §3): the Directorate's tech closure holds the Thor analogue, which ships no atlas
    on `401ebee1`. The test asserts every fielded identity, the whole Swarm closure, and every other closure
    identity that ships an atlas. It is in `runtime_media_tests.rs`, which builds the client's registry.
  - Charter §1.2 records the owner's sanction.
- **WP3.**
  - `MotionPolicy::creep_reach` is resolved with the rest of the policy from the archetype's `larva_body`
    capability, not stored at catalog load.
  - The rule is one helper (`larva::hold_to_creep`, sharing `walk_stays_on_creep`'s sampling), called at the three
    commit points through `collision.rs` `held_on_creep`. It is counted by `SimWorld::contact_creep_holds`
    (unhashed).
  - Goldens and lockstep reproduce (S-W3 did not fire). B-282 is closed.

## Amendment 1 (orchestrator, 2026-12-15): an open footprint is remembered for placement only (S-W10, V-3)

WP0's V-3 found that the partial-knowledge memory `known_blocked_cells` serves placement (`production/construction.rs`) and
movement alike (`movement/locomotion.rs`, `locomotion/follow.rs`, `movement/groups.rs` `known_structures`, `world/attack_dash.rs`).
D-8's default, "the memory records an open footprint for placement only", therefore cannot hold with one array: recording a burrowed
tumor's cell there blocks movement knowledge, and leaving it out lets a player plan a building onto it. S-W10 fired before WP4.

Decision (the builder's first proposal; one array per meaning, no reader learns a new exception):
- **Two memories.** The memory keeps `known_blocked_cells` for what blocks movement, and gains a placement-only record
  (`known_unbuildable_cells`, same shape and lifetime, derived state like its sibling). A remembered structure whose footprint is
  `ground_open` when the player sees it writes its cells to the placement-only record and not to `known_blocked_cells`; every other
  remembered structure writes both, as today.
- **Readers.** Placement reads the union of the two; the movement readers listed in V-3 keep reading `known_blocked_cells` alone and
  are unchanged. A tumor that burrows while unseen is remembered as it was last seen, exactly as any remembered structure is today.
- **Hashing.** If `known_blocked_cells` is hashed today, the new record is hashed beside it in WP4's schema step (93); if it is not,
  neither is the new one. WP4's probe and P-tests cover both halves: a remembered burrowed tumor's cell is walkable in a known-map
  route and refused for a known-map placement.

## As built (round B: WP4–WP8, branch `swarm-build`, 2026-12-15)

Evidence §5–§8. No stop rule fired.

- **WP4** (`94b632a4`, under Amendment 1).
  - `footprint_ticks` is a `u16`, as every channel tick, not the `u32` of D-8.
  - "No leave path" is read as: every `ToggleMode` switch into the mode is `usage.automatic` (a command cannot cast
    it, and the automatic cast only enters), no `auto_leave` and no energy drain.
  - Obstacle readers use `GameMap::ground_blocking_structures` or `GameMap::structure_blocks_cell`, which reads the
    cell's registered occupant (as P-11's comparison map requires). V-2's `footprint_occupants_touched` is filtered at
    its one `sim_core` caller, `ground_footprint_connected`, an obstacle test.
  - Amendment 1's placement-only record is `SimWorld::known_unbuildable_cells`, hashed beside `known_blocked_cells`.
  - The §6 probe at 92 reproduced every golden checkpoint and lockstep; §8 (a) counted 0. Callgrind +0.91 % (S-W7).
- **WP5** (`8aa218fd`). `PlayerView` has no own-unit view, so `larva_of` is a sorted list `PlayerView::larva`
  (`LarvaView`). A larva whose spawner died keeps its own morph order on the card.
- **WP6** (`dea52d6d`, `60e82293`; gate catalog `e92ea601`). The capture is a third case of `creep_gpu_tests.rs` on `swarm_skirmish` with the shipped assets
  root, not a copy of its child in `swarm_card_live_tests.rs`; that file holds the headless card tests. B-63a closed.
- **WP7** (`48caa511`). The three goldens are re-recorded for bytes only; `golden_replay_swarm` builds its world from the shipped
  start (`start: Some("swarm_skirmish")`) and lays a tumor by a new scripted order, `LayStructure`. The real-fight
  check now asks for a dead starting entity. The 15 checksum pins are re-pinned for bytes only (`e8e08012`).
  `plates_tests.rs`' bundle drops the copied placeholder list, a round-A defect the quick gate found (`f89b1559`).
- **WP8.** `DESIGN.md` §4: B-63a and B-281 fixed (B-282 was fixed in round A), B-345 closed into B-378, the
  media-coverage row; creep plan AB-35's walkability clause closed; the grey matting plan's Amendment 9 (pointer);
  Q0227 records the defaults built; the README row.

## Amendment 2 (orchestrator, 2026-12-15): Q0227 (b) extends placeholders to the Coven and the Enclave

The owner answered [Q0227](../questions/closed/0227-swarm-placeholder-details.md) (b): interim placeholders are extended
to the Nocturne Coven and the Cosmic Enclave, each with a standard start loadout. D-1 rule 5 ("only for the Sylvan
Swarm") and §14's row "Coven and Enclave playability" are superseded as follows.

- **Same rules.** Every Coven and Enclave identity without verified media gets a placeholder by D-1's rules: a byte
  copy of a strict-verified real donor atlas, the manifest renamed only, a format-5 record, never a placeholder, a
  concept copy, a legacy atlas or anything procedural as source, and a real atlas always wins (D-4).
- **Donor tables.** Each faction's donors are chosen by D-3's rule with the faction's own donors first, then the
  other non-opponent factions, then the Directorate; the same mover; structures from Directorate domes of the same
  footprint, never the opponent's town hall for a town hall. The tables are data and the builder's visual call
  (Q0020), recorded in the As built section.
- **Authority per faction.** The list records each faction's grant with its own authority: the Swarm's stays
  `Q0223 (b)` (its records keep their bytes), the Coven's and the Enclave's are `Q0227 (b)`. The loader still refuses
  a slug outside the factions the list authorises.
- **Starts.** Each faction gets a standard start loadout (`standard_coven`, `standard_enclave`: town hall, six
  workers, the supply flyer where the faction's start has one, `standard_automaton`'s economy) and a skirmish scenario
  like `swarm_skirmish` against the Directorate.
- **Test.** The presentable-loadout test (P-7) covers every shipped loadout: every fielded identity and the whole
  tech closure of every placeholder faction's start.
- **Engine details.** U-63 (a) and U-64 (a) were already the defaults built (WP4, WP5); nothing changes for them.
- **No simulation change.** Goldens and checksum pins stay identical; a difference stops the round.

## As built (Amendment 2, branch `placeholders-ce`, 2026-12-15)

- **The list (format 2).** `interim_placeholders.ron` holds one grant per faction, `(authority, faction,
  placeholders)`: the Swarm's 39 entries under `Q0223 (b)` unchanged (their files keep every byte), the Coven's 43
  and the Enclave's 28 under `Q0227 (b)`; 110 in all. `PlaceholderList` gained `PlaceholderGrant`, `entries`,
  `grant_of`, `authorities` and `len`; the loader also refuses an unknown or repeated faction
  (`PlaceholderError::DuplicateFaction`), checks slug and donor roles across all grants, and reports a blank
  authority with its faction. An installed record takes its grant's authority, and the audit's listed check
  (`PlaceholderNotListed`) now also requires the record's authority to be its grant's. The audit, `placeholders`
  CLI and client summary name the distinct authorities ("110 interim placeholders (Q0223 (b), Q0227 (b))").
- **Donors.** Coven: each identity shows its Swarm twin's donor (`faction_derivations.ron`), or its twin's own
  verified atlas where that is real (`burrow_scorpion`, `brood_mite`, `spore_matriarch`); the Roach twin
  `bone_juggernaut`, whose twin `rhino_beetle` is legacy, shows `burrow_scorpion`. Enclave: its own two verified
  flyers for its flyers, the Swarm's two verified ground units for its ground units (the Colossus analogue too: no
  cliff walker is verified), `welder_drone` for the Probe analogue (the only verified Cast), and Directorate domes of
  the same footprint for structures, the Nexus analogue on `planetary_bulwark_dome` (not the opponent's hall, not the
  Swarm hall's donor). 11 Enclave 3×3 structures share 9 domes (the Gateway and its Warp Gate share one, and the
  two Templar structures share one).
- **Not placeholders.** `psi_grey` (Enclave) keeps its legacy atlas, as `rhino_beetle` does (F-W3): a real atlas
  always wins (D-4).
- **Starts.** `standard_coven` (Hatchery twin, six workers, the Overlord twin) and `standard_enclave` (Nexus
  analogue, six workers), each on `standard_automaton`'s economy; `coven_skirmish.ron` and `enclave_skirmish.ron`
  against `standard_automaton` on `showcase_canyon`. The Coven start grants no larva either (B-378's deviation).
- **Tests.** `placeholder_tests.rs` gains the grant refusals and the per-grant authority (with the swapped-authority
  `PlaceholderNotListed` case); P-7 covers every shipped loadout, every placeholder faction's whole tech closure, and
  requires a shipped scenario to field each granted faction's start; P-5 (one donor and exactly its listed
  placeholders per shared PNG) and P-8 read the list through the new accessors. No simulation code changed.
- **On merging `main`.** WP-H4a's re-baked Directorate domes made the 35 new structure placeholders stale
  (`PlaceholderDonorChanged`); `placeholders install` was re-run as D-5 says (`3073f500`). With main's Thor analogue
  atlas, every catalog identity now ships media, so four tests that needed a shipped gap now withhold one
  (`ab8a5195`): `media_tests` (`MissingAsset` exactly when no atlas ships), `runtime_media_tests`
  (`presentable_refuses_an_identity_without_media` on a temporary bundle), `showcase_storyboard_tests` (a linked
  texture directory without one unnamed identity), and the four smog system goldens re-recorded (with the 71 new
  identities' files moved out, all 19 smog tests passed on the previous values). Simulation goldens and checksum pins
  are unchanged.
- **Package gate fixes.** `flipbook_coverage.ron` lists the 71 Coven and Enclave placeholders under
  `catalog_units`, as WP2 did for the Swarm's 39 (D-4: a placeholder is an atlas like any other). The client
  admitted every catalog identity at startup by decoding its PNG and uploading it twice (texture array and
  portrait): 4.55 GiB of RGBA for 150 atlases that hold only 40 distinct PNGs, since placeholders are byte copies.
  The 71 new copies pushed GPU-test children past their 120 s limit (`status_gpu_tests`, one binary: run 88 /
  121 / 78 s with them, 49 / 82 / 46 s with their files moved out). The client now decodes and uploads each
  distinct (PNG digest, frame split) once and lets byte-identical identities share the images
  (`media::SharedAtlases`, with a `PERFORMANCE RATIONALE`); every identity still reads and hashes its own files and
  keeps its own metadata and audit record (`asset_baker::media::read_unit_media`, `UnitMediaFiles::decode`,
  `MediaAuditRecord::loaded_shared`). The same children then ran 33 / 23 / 22 s. Loading only the identities a
  scene fields was considered and not taken: the card, tech closure and admission read the whole catalog's media.
