# Blueprint: Creep drawn per faction (owner request 2026-12-16)

The owner wrote on 2026-12-16:

> Make creep an asset of a faction (or at least make it modifiable by a faction). For the Nocturne Coven the current
> creep doesn't match. Not sure how it should look: either blood-like or something associated with death/graveyards
> (maybe the creep tumor should be a tomb and dark dead earth is the creep). In any case this needs to be adaptable
> per faction.

Today one look, `assets/catalog/creep_look.ron`, draws every cell of creep on the map. The Nocturne Coven derives
its rows from the Sylvan Swarm's (plan [`2026-12-09-nocturne-coven-faction`](2026-12-09-nocturne-coven-faction.md)),
so the Coven spreads the Swarm's purple-brown veined film. This plan makes the look of creep **faction data**:
- A faction names its look in `factions.ron`.
- A derived faction inherits its source's look unless it names its own.
- Each cell of creep is drawn with the look of the faction whose source gave it creep.

The simulation is untouched in outcome. Creep stays neutral (5.0.14). No hashed byte, no rule and no world changes
(§6, §8). One owner question, [Q0231](../questions/open/0231-coven-creep-look.md), settles what the Coven's creep
and tumor should look like. Until it is answered and its media exist, the Coven keeps the Swarm's look (D-7).

| Row or question | This plan |
|---|---|
| Owner request 2026-12-16 | Built: per-faction creep looks (D-1 to D-6); the Coven's own look waits for Q0231 and media (D-7, WP-M) |
| Q0231 (new, non-blocking) | Filed: the Coven's creep and tumor look. Default (a): dark dead earth with a tomb as the tumor |
| Q0227 (b) | Unchanged: the Coven's tumor, `grave_cairn`, keeps its interim placeholder until its own atlas exists |
| Q0078 | Read: it covers effect textures, not terrain textures, so any creep surface texture needs Q0231's answer (D-7) |

A full plan is required (charter §6). It is a new presentation mechanic, it changes catalog formats, and it spans
`sim_types`, `sim_core`, data and `client`. One batch, one package gate.

---

## 1. Summary

- **Data.**
  - `creep_look.ron` goes to format 2: a map of **named looks**. Each look holds today's sixteen material values and
    the minimap tint. The tint moves here from `minimap.ron`.
  - `factions.ron` gains `creep_look: Option<String>` per faction.
    - The Swarm names `"sylvan_film"`, today's values unchanged.
    - The Coven names nothing, so it inherits the Swarm's look through `derived_from` (D-2).
  - No crate names a look, faction or structure (§3.3).
- **Attribution (sim_core, unhashed).** Each cell with creep is attributed to one faction (D-3):
  - A supported cell takes the faction of its **oldest live supporting source** (lowest entity ID).
  - An unsupported, receding cell takes the faction of the **newest patch** that holds it.
  - The attribution is derived state, like the support counts. It is never hashed, and a test rebuilds it from the
    sources and patches.
  - Creep stays neutral to every rule: speed, damage, placement and larva read only the creep bits.
- **Knowledge.**
  - Each player's remembered creep is kept per faction, folded from sight as today (D-4).
  - `PlayerView` publishes the known creep's per-faction split beside the union it already carries.
  - No player learns the faction of creep it has not seen.
- **Client.**
  - The creep coverage becomes one blended layer **per look** in an `R8Unorm` texture array (D-5).
  - Each layer's look is a storage-buffer entry. The terrain shader composes each layer that covers a fragment.
  - A cell whose attribution changes fades from one look to the other over `blend_seconds`.
  - The minimap tints each layer with its look's colour.
- **Media (charter §1.2), D-7.**
  - Every look value is a shader or material parameter of the existing procedural creep material. These are allowed
    rendering, as creep plan D-11 decided.
  - A Coven ground texture, if Q0231's answer wants one, and the tomb-like tumor atlas are **media** for the owner's
    pipeline.
  - The interim placeholder rule (Q0223 (b), Q0227 (b)) applies to identity atlases. The tumor already uses it. It
    does not apply to a creep surface, so the Coven keeps the Swarm's look until its media exist.
- **Tests.**
  - A GPU test draws two factions' creep in one scene with two looks and finds each region in its own look (P-9).
  - Sim tests: attribution invariants, rebuild equality and knowledge without leaks.
  - Goldens and pins stay byte-identical.

---

## 2. What exists, and the sources

### 2.1 Creep today (on `origin/main` `a86c5f97`)

**Simulation** (`crates/sim_core/src/creep.rs`, `creep/`; plan [`2026-12-02-creep`](2026-12-02-creep.md)).
- `CreepField` holds one hashed bit per cell and an unhashed `support: Vec<u8>`, the count of sources whose claimed
  prefix holds the cell. The support is derived (`CreepWorld::rebuilt_support`).
- `CreepSourceState` holds one source per structure whose archetype names `capabilities.creep_source` (rules in
  `creep_rules.ron`). Units with `creep_generation` (the Overlord analogue) also get one while they generate.
  - Sources are sorted by `entity: EntityId(u32)`.
  - Each source claims a prefix of its Dijkstra `order` (D-4).
- `RecessionPatch` holds the cells a stopped source left without support. They are removed farthest first (D-5),
  and only while their support is zero.
- Creep is neutral (5.0.14, `creep/effects.rs`): speed, off-creep damage, placement and larva read the bits, never
  who made them.
- `creep/knowledge.rs` (D-12) keeps `RememberedCreep`, per player, as an unhashed bitset:
  `known = (known & !visible) | (creep & visible)`.
  - It is published as `PlayerView::creep: Vec<u64>` and `creep_revision` (`sim_types/src/player_view.rs:150`).

**Data.**
- `assets/catalog/creep_look.ron`, format 1, is read by `client/src/creep/look.rs`. It holds sixteen values: four
  sRGB colours (base, vein, rim, glow), the subsurface colour and strength, glow strength, roughness, vein gloss,
  pattern scale, warp, relief, edge noise, edge softness, pulse and blend seconds.
- `assets/catalog/minimap.ron` holds `creep_color` and `creep_mix`, read by `client/src/minimap/style.rs`.
- `factions.ron`: `FactionDef` (`sim_core/src/catalog/factions.rs:32`) has `faction_id: FactionId(u8)`, `slug`,
  `display_name`, `accent_srgb` (presentation, already in this file), `lore` and `derived_from: Option<FactionId>`.

**Client.**
- `battle_pipeline/creep_coverage.rs` keeps one target and one shown byte per cell, blended over `blend_seconds`.
  - The bytes come from the fog's copy of the view (`BattleFog::creep`), or from the world's true creep in the
    sandbox.
- `creep/upload.rs` writes changed rows into one `R8Unorm` texture.
- The terrain material binds the look as a uniform (`CreepLookParams`, binding 113) and the coverage at 114 and 115.
- `creep.wgsl`'s `creep_surface` builds albedo, normal, roughness and emissive procedurally: domain-warped veins, a
  lumpy rim and a pulse. It is composed before lighting, so the fog dims remembered creep (fog plan D-9).
- `minimap.wgsl` mixes the ground toward one creep tint.
- Tests: `creep_presentation_tests.rs`, `creep_gpu_tests.rs`, `minimap_tests.rs`, `minimap_gpu_tests.rs`,
  `sync_allocation_count_tests.rs` (the creep coverage is in the live sync count) and `sync_steady_state_tests.rs`.

**Sources and tumors.**
- Creep sources: the three Swarm town-hall analogues (`make_creep_8x6`), the tumor `moss_seedpod_dome`
  (`make_creep_4x4`), the Nydus exit `tunnel_maw_dome` (`nydus_creep_growth`) and the Overlord analogue's generation
  switch.
- The Coven inherits each of these through `faction_derivations.ron`. The source keys are inherited. The tumor's
  twin is `grave_cairn` (structure 165), "a heap of skull-stones".

**Media.**
- Creep itself has **no media**: no texture, no flipbook (creep plan D-11).
- The tumors have none of their own either: `moss_seedpod_dome` and `grave_cairn` both show the Directorate's
  `radar_beacon_dome` atlas as interim placeholders (`assets/media/interim_placeholders.ron:65,85`).
- `grave_cairn` publishes no Veo prompt (`veo_prompts: {}` on its derivation entry).

### 2.2 5.0.14

StarCraft II has one creep look, Zerg's. Creep is neutral: no owner is stored per cell, and any race's creep
counts for every rule. This plan keeps that. The per-faction look is **presentation only**, a sanctioned freedom
of our factions' art. It is not a deviation from unit mechanics (charter §8), so it needs no entry in Q0052's list.

### 2.3 Verify items (WP0 settles them before any code)

| # | Item | If it differs |
|---|---|---|
| V-1 | Every creep claim goes through one function per claim kind (start mask, birth mask, growth step), and every stop goes through one stop path that makes the patch. List them | D-3 hooks each one. If there are more, list them in the evidence. Stop S-C4 if one sits outside `creep/` |
| V-2 | Does any path copy or restore a `SimWorld` other than `Clone` (a snapshot or load)? `order` is "recomputed on load" | Attribution is rebuilt on that path with the support (D-3). None: record so |
| V-3 | Which pinned bytes include `PlayerView` encodings with creep (view pins, determinism view hashes)? | Those pins gain the per-faction fields' bytes only. List them; they are re-recorded in WP4 as view bytes, never world bytes |
| V-4 | The terrain material (`ExtendedMaterial` with `AsBindGroup`) accepts a `#[storage(.., read_only)]` buffer and a `texture_2d_array` at bindings 113 to 115 in both the main pass and the prepass the terrain uses. `bubble_shader.rs` binds storage at fragment | If not: a fixed uniform array, with the cap set by a named constant with a `PERFORMANCE RATIONALE`, and a typed error above it (D-5) |
| V-5 | How tests give a catalog a changed `factions.ron` and `creep_look.ron` at run time (a temporary assets root, as in `runtime_catalog_tests.rs`) | P-9 uses that pattern |
| V-6 | Every reader of `minimap.ron`'s `creep_color` and `creep_mix` | All move to the look (D-1) |

---

## 3. Diagnosis

Two things stop creep from being per faction:

1. **The look is global.** `CreepLook` is one resource and binding 113 is one uniform. Nothing in the data says
   whose look it is.
2. **A cell has no owner.** The sim and the view carry one bit per cell. To draw a Coven region differently from a
   Swarm region in the same battle, the renderer must know, per cell, whose source made it. It must know this for
   remembered creep too, as the viewer saw it.

Changing only the look data, for example by picking one look per viewer's faction, would draw the enemy's creep in
the viewer's look. It is not "an asset of a faction".

---

## 4. Design decisions

### D-1. Data: `creep_look.ron` format 2, named looks

```ron
(
    format_version: 2,
    looks: {
        "sylvan_film": (
            base_color: (0.25, 0.065, 0.20),
            vein_color: (0.56, 0.15, 0.42),
            rim_color: (0.15, 0.05, 0.11),
            glow_color: (0.62, 0.20, 0.52),
            glow_strength: 0.05,
            subsurface_color: (0.30, 0.06, 0.20),
            subsurface_strength: 0.06,
            roughness: 0.74,
            vein_gloss: 0.12,
            pattern_scale: 1.7,
            warp: 1.1,
            relief: 0.28,
            edge_noise: 0.28,
            edge_softness: 0.06,
            pulse_seconds: 3.5,
            minimap_color: (0.36, 0.12, 0.32),   // from minimap.ron's creep_color
            minimap_mix: 0.7,                    // from minimap.ron's creep_mix
        ),
    },
    blend_seconds: 1.0,                          // 5.0.14 CreepBlendTime; one for every look
)
```

- Each look's values and ranges are format 1's, checked by the same validator, with errors naming the look and the
  field.
- **`blend_seconds` stays file-wide.** It is 5.0.14's `CreepBlendTime`, a timing, not an art value. One clock keeps
  a cell that changes faction fading out of one look exactly as it fades into the other.
- A look name is any non-empty key. At least one look is required.
- An unused look is allowed: it is how art is staged before a faction names it. The client logs the unused names
  once at start-up.
- `minimap.ron` drops `creep_color` and `creep_mix`. Its format version steps once and its loader refuses the old
  fields (no silent ignore).
- The file still names no faction, unit or structure. Factions point at looks, not the other way round.

### D-2. Data: a faction names its look; a derived faction inherits

- `FactionDef` gains `creep_look: Option<String>`, a presentation key like `accent_srgb`.
  - The simulation stores it and never reads it for an outcome or a hash.
  - `factions.ron`: the Swarm gets `creep_look: Some("sylvan_film")`. The Directorate, the Enclave and the Coven
    name none.
- **Resolution.** `FactionCatalog::creep_look(FactionId) -> Option<&str>` returns the faction's own name, or else
  its `derived_from` faction's resolved name. Following the chain is safe because the derivation loader already
  refuses cycles.
  - A derived faction overrides the look by naming its own. This is the only override the derivation needs, because
    the Coven's `factions.ron` row is its own.
- **Client validation** at start-up (`CreepLooks::resolve`, D-5). Each failure is a typed `CreepLookError` and the
  app ends; nothing is substituted (charter §1.2):
  - every faction that owns an archetype with `creep_source` or `creep_generation` must resolve to a look;
  - every name it resolves to must exist in `creep_look.ron`.
- **Layers.** The distinct resolved looks, ordered by first faction ID, become the battle's **look layers**.
  - A faction→layer table maps each `FactionId` to its layer.
  - Factions that share a look share a layer. Today the Swarm and the Coven share `sylvan_film`, so there is one
    layer and today's frame is unchanged (P-10).

### D-3. Attribution in `sim_core` (unhashed, derived)

**Rule** (fixed here, tested by P-2 to P-4):
- A cell with creep and nonzero support belongs to the faction of its **oldest supporting live source**: the lowest
  `EntityId` among the sources whose claimed prefix holds it. The faction is the source archetype's `faction`, so a
  captured or Neural-Parasited source keeps its row's look.
- A cell with creep and zero support (receding) belongs to the faction of the **newest patch** that holds it.
- A cell without creep belongs to none.

Oldest-supporter is chosen for three reasons:
- It is a pure function of the hashed sources and patches, so it can be rebuilt and compared like `support`.
- It is stable: a new source never repaints creep that an existing source holds, because IDs only grow.
- Under overlap, the older base's creep keeps its look, which is what a player expects.

**State** (`creep/attribution.rs`, new; `CreepWorld::attribution`):
- `holder: Vec<u32>`, per cell, the entity index of the current oldest supporter, or `NONE`.
- `factions: Vec<(FactionId, Vec<u64>)>`, sorted by faction, one bitset per faction that has ever had creep this
  battle. Each cell with creep is in exactly one bitset.
- `CreepSourceState` gains `faction: FactionId`, read from the archetype at activation.
- `RecessionPatch` gains `faction: FactionId`, its stopped source's.
- None of these is hashed. `checksum/encoding.rs` is not edited.

**Maintenance:**
- *Claim* of cell `c` by source `S`, at every claim point of V-1:
  - if `support[c]` was 0, or `S.entity < holder[c]`, then `holder[c] = S` and `c` moves to `S.faction`'s bitset;
  - this is one compare per claim. A claim of a cell that has no creep is the same case with no move.
- *Stop* of `S`. For each cell of `S`'s claimed prefix with `holder[c] == S`:
  - with support left, the cell is marked in a retained scratch bitset;
  - with no support left, `holder[c] = NONE` and the faction stays `S.faction`, which is the new patch's.
  - Then the live sources are walked in entity order. Each scratch cell found in a source's prefix is given that
    source as holder and faction and is unmarked. The first source found is the oldest.
  - The walk runs only when the scratch is non-empty **and** two or more factions have live sources.
  - With one faction live, the faction cannot change, so the marked cells get `holder = STALE` and no walk runs. A
    claim compares as if `STALE` were older than nothing, so it always takes the holder; this is exact for the
    faction and only defers the holder's identity.
  - When a source of a second faction activates while any cell is `STALE`, one walk over all live sources resolves
    every `STALE` cell first. This is rare: a battle gains its second creep faction once.
  - The rebuild check (below) compares the faction bitsets exactly, and the holders wherever they are not `STALE`.
- *Removal* of a cell by its patch clears its faction bit and holder.

**Rebuild.** `CreepWorld::rebuilt_attribution()` recomputes both from sources (entity order) and patches (newest
first) with no history. Debug builds and P-3 compare it with the incremental state every tick.

**Cost.**
- A claim adds one load, one compare and, rarely, one bit move.
- A stop costs the sum of the live prefixes, only in multi-faction battles. A stop is a death, a generator that
  moves, or a source that finishes.
- The scratch, holder and bitsets are retained and grow only with the map, so the steady state allocates nothing.
- The walk carries a `// PERFORMANCE RATIONALE:` block (holder array over per-cell supporter lists).

### D-4. Knowledge and the view

- `KnownCreep` gains `factions: Vec<(FactionId, Vec<u64>)>`, retained. The fold runs per faction bitset with the
  same word-wise formula, `known_f = (known_f & !visible) | (truth_f & visible)`, so:
  - a fogged cell keeps the faction it had when last seen;
  - a cell that changes faction in fog does not change for the viewer, so nothing leaks (P-5).
- The union `known.words` is unchanged, so `PlayerView::creep` and `creep_revision` keep their meaning and bytes.
- `PlayerView` (`sim_types`) gains two fields, both empty when the viewer knows no creep, so views of maps without
  creep keep their bytes:
  - `creep_faction_ids: Vec<FactionId>`;
  - `creep_by_faction: Vec<u64>`, the bitsets concatenated in that order, each `creep.len()` words.
- The fold's cost is multiplied by the number of factions with creep, which is one in every shipped scenario but a
  mirror of two creep factions. A one-faction battle skips the per-faction fold: its only bitset equals the union,
  and the view publishes it from the union.

### D-5. Client: one coverage layer per look

**`CreepLooks`** replaces the resource `CreepLook`. It holds the validated looks in layer order, the faction→layer
table (D-2) and `blend_seconds`.

**`CreepCoverage`.**
- Targets and shown bytes become `layers × cells`. Each layer's targets are 255 where a faction mapped to the layer
  holds the cell.
- They are read from the fog's copy of the view's `creep_by_faction` (`BattleFog::creep_by_faction`, a retained
  copy beside `creep`), or from the world's attribution in the sandbox.
- The blend, the dirty rows and the generation rules are per layer. A dirty row is dirty in every layer it changed.
- A cell that changes faction eases down in one layer while it eases up in the other, so it cross-fades over
  `blend_seconds` instead of popping.

**Texture.** `create_creep_coverage_image` makes an `R8Unorm` `texture_2d_array` with one layer per look. The upload
writes each layer's dirty band with one `write_texture` per changed layer. `CreepUploadEvidence` counts layers as
well.

**Look buffer.**
- Binding 113 becomes `var<storage, read> creep_looks: array<CreepLook>` (V-4).
- `CreepLookParams` keeps its layout as the element type.
- The terrain's look count is `arrayLength(&creep_looks)`.

**Shader** (`terrain.wgsl`, `creep.wgsl`).
- For each layer, sample its coverage. Where it exceeds zero, evaluate `creep_surface` with that layer's look and
  compose by weight, as today.
- Where layers overlap at a border (both partly covered), the albedo, normal, roughness and emissive mix by coverage.
- One look per fragment is the common case, since a cell is in one layer. The loop's extra cost is one texture
  sample per extra layer.
- The minimap's `creep` texture becomes the same array, and its uniform gains a tint per layer.

**Fallbacks.** None. `OVERLAY_FLAG_CREEP` is set exactly as today, when the looks loaded. The editor's terrain binds
a one-layer empty array and never sets the flag.

### D-6. What stays unchanged

- Every creep rule, rate, mask, effect and placement check.
- The checksum and its schema (94).
- `PlayerView::creep`'s bytes.
- The creep plan's knowledge invariants, D-12.
- The sandbox's truth view.

No `UnitArchetype`, structure or derivation field is added, so the Coven's derived rows hold by construction (no
`faction_derivations.ron` edit).

### D-7. Media and charter §1.2: what is parameter, what is media

| Part | Kind | Today | Under this plan |
|---|---|---|---|
| Colours, gloss, relief, pattern scale, warp, edge noise and softness, glow pulse, minimap tint | Shader and material parameters of the procedural creep material (creep plan D-11) | One global look | Per look, data only |
| The vein pattern itself (procedural noise in `creep.wgsl`) | Rendering code: a ground material, not a stand-in for media | One pattern | Unchanged; every look uses it |
| A tileable Coven ground texture (albedo, normal, roughness) | **Media** | None | Only if Q0231's answer asks for one; made by the owner's pipeline; Q0078 does not cover terrain textures, so Q0231 asks |
| The tumor's atlas (`grave_cairn`, tomb-like) | **Media**, an identity atlas | Interim placeholder of `radar_beacon_dome`, Q0227 (b) | Stays a placeholder until the pipeline delivers; its Veo prompts are written in WP-M after Q0231 |

**Interim rule.**
- The tumor is an identity atlas, so Q0227 (b)'s placeholder already applies and is kept, labelled in the client as
  today.
- A creep surface is no identity atlas, and `interim_placeholders.ron` has no form for it, so **the placeholder rule
  does not apply to creep**.
- Therefore the Coven **keeps the Swarm's look** (`creep_look: None`, inherited) until Q0231 is answered and its
  media exist. No invented Coven palette ships ahead of the owner's choice (charter §1.2, "fail loudly, ask").
- Recorded in §14. Q0231's option (c) lets the owner choose a parameters-only Coven look at once, which needs no
  media.

### D-8. WP-M: the Coven's own look (after Q0231, not in this batch)

Planned here so that, if no ground texture is wanted, the answer is data only:
- **(a) or (b) without a ground texture:**
  - add one look to `creep_look.ron`;
  - name it in the Coven's `factions.ron` row;
  - write `grave_cairn`'s Veo prompts (Idle, Constructing, burrowed Idle, and the enter morph if the catalog has it,
    as swarm-media §5.4 A4).
  - The atlas replaces its placeholder entry when baked (swarm-playable D-5).
- **With a ground texture**, which needs code: an optional `surface_texture` per look.
  - It is a tileable albedo, normal and roughness set under `assets/textures/creep/<look>/`, with its tile size in
    world units.
  - It is sampled by world position and modulated by the procedural rim and coverage.
  - It is bound as texture arrays of one common size, which the loader checks.
  - It is an amendment to this plan, with its own GPU test. It is not built now because the format, size and channel
    set depend on what the pipeline delivers.

### D-9. Alternatives considered

| Alternative | Why not |
|---|---|
| One look per viewer (the viewer's faction) | Draws the enemy's creep in the viewer's look; not per faction (§3) |
| Attribution in the client from known structures (nearest source) | Remembered creep outlives its source, generators are units, and the client would re-derive sight; it leaks or guesses |
| Hash the attribution | Creep is neutral in 5.0.14; no rule reads it; hashing would move every creep world for nothing |
| First-come attribution (a cell keeps the faction that first gave it creep) | Not a function of hashed state (it cannot be rebuilt or checked), and stale when that source dies under another faction's creep |
| `RGBA8` coverage, one channel per look | Caps a battle at four looks with no data reason; the array is sized by the data |
| Look index texture with nearest sampling | Pops at a faction change and needs hand-made bilinear grouping at borders; layers blend for free |
| A look reference on each `creep_source` rule | Rules are inherited keys (derivation D-4); the owner asked for a faction's look, and one faction's sources would need to agree |

---

## 5. What is published

- `PlayerView::creep_faction_ids` and `creep_by_faction` (D-4).
- `FactionCatalog::creep_look`.
- `CreepWorld::attribution()` and `rebuilt_attribution()` (read-only, for tests and the sandbox).
- `CreepLooks` (client).

---

## 6. Determinism and checksum

- **No hashed addition.** `creep_look` on `FactionDef`, the attribution, the sources' and patches' `faction`, and
  the view fields are all unhashed. `checksum/encoding.rs` is not edited, and the schema stays at **94**: no number
  is taken.
- The attribution is deterministic in any case. It is integer state updated in tick order, and it is the same on
  the four determinism targets (P-8).
- **No re-record of goldens or pins.** View byte pins found by V-3 gain only the new fields' bytes, which are empty
  unless the map has creep. Each one is listed and re-recorded in WP4 as view bytes.

---

## 7. Acceptance: principled properties (fixed before implementation)

| # | Property | Test |
|---|---|---|
| P-1 | Format 2 loads the shipped file; each bad value is refused naming the look and field; format 1 and the old minimap fields are refused; a faction owning a creep-capable archetype with no resolvable look, or naming a missing look, ends start-up with its typed error | `client/src/creep/look.rs` unit tests; `minimap/style.rs` unit tests; `creep_presentation_tests.rs` `an_unresolved_creep_look_is_refused` |
| P-2 | After any sequence of activations, claims, stops and removals, every creep cell is in exactly one faction bitset, no other cell is in any, and a supported cell's faction is its oldest live supporter's | `creep/attribution.rs` unit tests; `crates/sim_core/tests/creep_attribution_tests.rs` |
| P-3 | Incremental attribution equals `rebuilt_attribution()` on every tick of a property test (random sources of two factions, overlapping, dying, generators switching) and of the creep throughput scenario | `creep_attribution_tests.rs` `incremental_equals_rebuilt` (proptest) |
| P-4 | Two overlapping sources of different factions: the overlap takes the older's look; when the older dies the overlap takes the younger's at once, and the older's lone cells recede in the older's look | `creep_attribution_tests.rs` `older_source_holds_the_overlap` |
| P-5 | A cell that changes faction in fog keeps its last-seen faction in the view; on sight it takes the truth; unexplored cells are in no bitset; the per-faction union equals `PlayerView::creep` | `creep_knowledge_tests.rs` `faction_change_in_fog_is_not_seen` |
| P-6 | No world moves: every golden checkpoint, pin and `golden_replay_swarm`/`golden_replay_coven` checksum is identical, and two worlds differing only in attribution hash equal | `golden_replay_tests.rs` unchanged; `checksum_state_tests.rs` `attribution_is_not_hashed` |
| P-7 | `factions.ron`: the Swarm resolves `sylvan_film`; the Coven resolves it through `derived_from`; a derived faction naming its own look overrides it | `faction_catalog_tests.rs`, `faction_derivation_tests.rs` |
| P-8 | Determinism: the four builds give identical attribution bitsets at P-4's checkpoints (hashed in the test, not in the checksum) | determinism jobs (existing harness, new assertion) |
| P-9 | **Two factions' creep drawn differently in one scene.** A temporary assets root gives the Coven a second look (a fixture look in the test's copy of `creep_look.ron`, never under `assets/`); a Swarm and a Coven source spread creep on one map; the GPU frame's creep pixels in the Swarm region match the Swarm look and differ from the Coven region's, and the minimap's tints differ likewise | `creep_gpu_tests.rs` `two_factions_creep_draws_in_two_looks` (real shaders, physical GPU under `gpu_run.rs`) |
| P-10 | With the shipped data (one shared look), the battle frame is pixel-identical to `main`'s at the existing creep GPU test's capture | `creep_gpu_tests.rs` (existing test unchanged) |
| P-11 | A cell that changes faction cross-fades: its shown bytes in the two layers sum to 255 throughout the blend on a running clock | `creep_presentation_tests.rs` `a_repainted_cell_cross_fades` |
| P-12 | Steady state allocates nothing: the attribution, the per-faction fold, the coverage layers and the upload | `sync_allocation_count_tests.rs`, `sync_steady_state_tests.rs` (extended to two layers) |
| P-13 | No production code names a faction, look, unit or structure (C5); no look is embedded (C6) | charter checks |

---

## 8. Worlds that move (predicted)

**None.**
- WP1 and WP3 touch only data loaders and the client.
- WP2 adds unhashed state, written after the creep phase's own writes and read by nothing that decides an outcome.
- P-6 is the proof: goldens, pins, matrix battles at their seeds of record and the movement harness are
  byte-identical, checked by the package gate's golden tests with no re-record.
- Any moved world is a bug (S-C1).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-C1 | Any golden checkpoint, pin or matrix battle differs | Stop; report the first differing tick. Attribution must not feed the simulation |
| S-C2 | Callgrind `64x64, 400` or the `creep` row rises more than +1.0 % Ir per tick, or the `creep` throughput row falls below 25 ticks/s | Stop; report. Do not tune; the orchestrator amends D-3 |
| S-C3 | Any step would place a texture, atlas or flipbook under `assets/` for the Coven's creep or tumor, or a fixture look would be shipped | Stop (charter §1.2) |
| S-C4 | A claim or stop path lies outside `creep/` (V-1), or attribution needs a read outside the creep phase | Stop before WP2; amend D-3 |
| S-C5 | V-4 fails and no uniform-array cap fits the shipped data | Stop; amend D-5 |
| S-C6 | Production code names a faction, look or structure (C5) | Stop; read the data |

---

## 10. Client consequences

- The creep look's error type gains `UnresolvedFaction { faction }` and `UnknownLook { faction, look }`.
- `scene.rs` reads `CreepLooks`.
- The minimap's style loses its creep fields, and the minimap renderer reads the looks' tints.
- No HUD or input change.

---

## 11. Work packages (commit order; one batch, one package gate)

### WP0: records and verify items (XS; docs, scratch)
Settle V-1 to V-6 in the evidence file `docs/evidence/2026-12-16-per-faction-creep.md`. Record the base callgrind
of `64x64, 400` and the `creep` row.

### WP1: data and loaders (S; data, `sim_core` catalog, `client`)
- `creep_look.ron` format 2, with `sylvan_film` holding today's values byte for byte and the minimap tint moved in
  (D-1).
- `minimap.ron` format step.
- `FactionDef::creep_look` and `FactionCatalog::creep_look`, with the Swarm naming `sylvan_film` (D-2).
- The client's `CreepLooks::load` and `resolve` and their errors.
- P-1, P-7.

### WP2: attribution and knowledge (M; `sim_types` view fields, `sim_core` `creep/`)
- `creep/attribution.rs`, the claim, stop and removal hooks (V-1), `rebuilt_attribution` and the faction on sources
  and patches (D-3).
- Knowledge per faction and the view fields (D-4).
- P-2 to P-6 and P-8.
- The callgrind and throughput check against WP0's base (S-C2).

### WP3: client layers, upload and shaders (M; `client`, `assets/shaders/`)
- Coverage layers, the fog's per-faction copy, the array texture, the upload per layer, the storage buffer, the
  shader loop and the minimap tints (D-5).
- P-10 to P-12.

### WP4: the two-faction GPU test and the view pins (S; `client` tests, fixtures)
- P-9 on the physical GPU via `gpu_run.rs`, with a capture to `~/scratch/creep-look/`.
- Re-record the view pins V-3 lists (view bytes only).

### WP5: bookkeeping (XS; docs)
- `DESIGN.md` creep section: the look is per faction.
- The README row's status, the evidence, and `## As built`.
- The orchestrator runs the package gate after hand-back.

### WP-M (later): the Coven's own look
D-8, after Q0231 is answered and the pipeline has delivered. It is an amendment here, not part of this batch.

---

## 12. File ownership

| Area | Files |
|---|---|
| Data | `assets/catalog/creep_look.ron`, `minimap.ron`, `factions.ron` |
| `sim_types` | `player_view.rs` (two fields) |
| `sim_core` | `catalog/factions.rs`, `creep.rs`, `creep/attribution.rs` (new), `creep/phase.rs`, `creep/knowledge.rs`, claim and stop sites per V-1 |
| `client` | `creep/look.rs`, `creep/mod.rs`, `creep/upload.rs`, `battle_pipeline/creep_coverage.rs`, `battle_pipeline/fog.rs`, `terrain/material.rs`, `terrain/fields.rs`, `terrain/mod.rs`, `minimap/style.rs`, `minimap/render.rs`, `runtime_battle/scene.rs` |
| Shaders | `assets/shaders/creep.wgsl`, `terrain.wgsl`, `minimap.wgsl` |
| Tests | as §7 |

---

## 13. Owner questions

- **[Q0231](../questions/open/0231-coven-creep-look.md)**, non-blocking: what should the Coven's creep and tumor look
  like?
  - (a) dark dead earth with a tomb as the tumor;
  - (b) blood-like;
  - (c) other, including a parameters-only look shipped at once.
  - Default (a): built in WP-M as soon as its media exist, with the per-faction mechanism shipped now and the Coven
    on the Swarm's look until then.

---

## 14. Out of scope and decisions recorded (Q0002)

- **The Coven's own look and its media** are deferred to WP-M (D-7, D-8). Reason: Q0231 decides the look, and its
  media are the owner's pipeline.
- **Textured creep surfaces** are designed (D-8) but not built. Reason: their format follows the delivered media.
- **The Coven keeps the Swarm's look meanwhile**, because the interim placeholder rule does not cover creep (D-7).
  It is not given an invented palette ahead of the answer. *Superseded by Amendment 1: the owner chose (a) with the
  interim (c), so the Coven draws `grave_earth`.*
- **Per-faction creep rules (rates, masks)** are out of scope. They are simulation, and the derivation forbids a
  mechanical difference.
- **Per-faction `blend_seconds`** is not offered (D-1).
- **No bug row.** The request is a new presentation capability, not a 5.0.14 divergence.

---

## 15. Risks

| Risk | Mitigation |
|---|---|
| The stop walk is slow in a large two-creep-faction battle | It is skipped in one-faction battles (every shipped scenario); S-C2 measures the `creep` row; a later plan can keep per-faction support counts if needed |
| The storage buffer is unavailable in a pass (V-4) | Fixed uniform array with a named cap (D-5) |
| Border seams between two looks | The layers blend bilinearly per layer; P-9's capture is reviewed |
| A view pin moves unexpectedly | V-3 lists the pins first; anything else is S-C1 |

---

## 16. Numbers (verified on `origin/main` `a86c5f97`, 2026-12-16)

- **Question:** Q0231, the next free number (Q0229 is the last in `closed/`).
- **Schema:** none taken; `main` is at 94.
- **Bugs:** none.
- **Plan date:** 2026-12-16.

---

## As built

Built on branch `creep-build` from `plan-creep-look` `1c145ad2`, merged with `origin/main` `a86c5f97`, 2026-12-16;
one commit per work package (WP0 `7d145136`, WP1 `4677a09e`, WP2 `1a6d7293`, WP3 `a5230daf`, WP4 `06b82e81`, WP5
this section). Records in the [evidence](../evidence/2026-12-16-per-faction-creep.md).

- **As planned:** D-1 to D-6; P-1 to P-12 as the tests §7 names; no schema step (94), no golden or pin re-recorded.
- **V-3 found no view byte pin**, so WP4 re-recorded nothing (evidence §1).
- **`checksum/encoding.rs` is edited, its bytes are not.** Its `fields!` macro destructures every field, so the two new
  unhashed fields (`CreepSourceState::faction`, `RecessionPatch::faction`) are listed in its `unhashed { .. }`
  clauses. No byte is encoded differently; `attribution_is_not_hashed` and the unchanged goldens show it (§6's "not
  edited" meant no hashing change).
- **Tests that give a look-less faction creep** (`creep_presentation_tests`, `sync_steady_state_tests`,
  `sync_allocation_count_tests` in memory, `creep_gpu_tests::creep_root` on disk) map that faction to the shipped
  look, since start-up refuses a creep faction without one (D-2). Their frames are unchanged.
- **S-C2:** callgrind `64x64, 400` +0.74 % and `creep` +0.95 % Ir per tick against WP0's base, checksums identical;
  the `creep` row projects to about 57 ticks/s (evidence §3). No stop rule fired.
- **WP-M** stays open behind Q0231.

---

## Amendment 1 (2026-12-17): the Coven's interim dead-earth look (Q0231 (a) with (c))

Short note (charter §6): a data change the owner dictated, with its tests.

- **Owner answer (Q0231, 2026-12-16):** (a), dark dead earth with a weathered tomb as the tumor, is the target; (c)
  meanwhile: apply (a)'s dark dead-earth colours and matte parameters on the existing procedural shader at once,
  until the tileable texture and the tumor clips arrive. This supersedes D-7's interim rule and §14's "the Coven keeps
  the Swarm's look": the owner chose a parameters-only look, so it is no invented palette.
- **What changes (data only, no code path):** `creep_look.ron` gains the look `grave_earth`, and the Coven's
  `factions.ron` row names it. The Coven's creep is now drawn in a second look layer of its own (D-2, D-5). No new
  media, no texture; `creep.wgsl` is unchanged. WP-M's media part (the ground texture and `grave_cairn`'s clips) stays
  open; `grave_cairn` keeps its Q0227 (b) placeholder.
- **Values (interim choice, derived from Q0231 (a)).** Q0231 gives the base, sRGB (0.12, 0.10, 0.09), and roughness
  about 0.9 numerically; the rest is derived from its description and recorded here:

  | Field | Value | From Q0231 (a) |
  |---|---|---|
  | `base_color` | (0.12, 0.10, 0.09) | the base, as given |
  | `vein_color` | (0.17, 0.19, 0.15) | grey-green mould in the cracks; the pattern's veins are the cracks |
  | `rim_color` | (0.19, 0.17, 0.15) | the dry, greyed crumbling edge |
  | `glow_color`, `glow_strength` | (0.40, 0.50, 0.44), 0.01 | "at most a very faint cold green-grey grave light" |
  | `subsurface_color`, `subsurface_strength` | (0.12, 0.10, 0.09), 0.0 | no glow: dry earth scatters none |
  | `roughness`, `vein_gloss` | 0.9, 0.03 | matte, roughness about 0.9 |
  | `pattern_scale`, `warp` | 1.3, 0.7 | finer, less organic cracks than the Swarm's veins |
  | `relief` | 0.12 | relief from cracks, not raised veins |
  | `edge_noise`, `edge_softness` | 0.40, 0.03 | drier and more broken than the Swarm's wet lumpy rim |
  | `pulse_seconds` | 6.0 | the faint grave light's slow breath |
  | `minimap_color`, `minimap_mix` | (0.20, 0.17, 0.15), 0.7 | ash-brown; the mix as the Swarm's |

  The values are art (Q0020) and can be changed in data without a rebuild. The procedural pattern can only draw
  vein-like cracks, as Q0231 said; a true cracked-soil pattern needs the texture or a WP-M code amendment.
- **Tests.**
  - `creep::look` unit tests: the shipped file resolves one layer per distinct look named;
    `a_derived_faction_naming_its_own_look_draws_dark_matte_dead_earth` checks that a derived creep faction naming
    its own look draws in a layer of its own whose look is dark (base luminance below sRGB 0.15 grey), nearly grey,
    matte (roughness ≥ 0.85), with dark cracks and at most a faint glow. Found by data, not by name (C5).
  - `creep_presentation_tests`: one coverage layer per look layer (now two).
  - `creep_gpu_tests::two_factions_creep_draws_in_two_looks` (P-9) now runs on the shipped assets root: the Swarm's
    region shifts toward purple, and the Coven's is dark (luminance below 0.4 of the bare ground's) and nearly
    colourless (channels within 0.25 of the brightest), not purple. The test fixture look is removed, since shipped
    data now has two looks. The other GPU runs are unchanged (their hall's faction is given the Swarm's look).
- **Capture (radv, physical GPU, 2026-12-17):** `~/scratch/coven-creep-interim/before_after_two_looks.png` and
  `before_after_minimap.png`; raw shots in `before/` and `after/`. *Before* is P-9's scene with a look of the
  Swarm's values in the Coven's layer; *after* is the shipped `grave_earth`. In the Coven's region the drawn colour
  goes from linear (0.43, 0.16, 0.31), luminance 0.56 of the bare ground's, to (0.099, 0.094, 0.090), 0.23 of it;
  the before scene fails the new P-9 checks and the after scene passes. Under the battle's lighting the base reads
  as a mid ash-grey with mould-green cracks and a broken rim; darker or browner values are a data edit.
- **No schema step, no golden, no bug, no question.** Presentation only.
