# Evidence: the Nocturne Coven, derived from the Swarm (WP0 to WP3)

Plan: [`docs/plans/2026-12-09-nocturne-coven-faction.md`](../plans/2026-12-09-nocturne-coven-faction.md),
Amendments 1 (the owner's answers) and 2 (as built). Built on branch `plan/nocturne-coven-faction` from `main`
`3d0121e5` (checksum schema 83 before and after), 2026-12-09 to 2026-12-10. Scratch material lives under
`~/scratch/coven/`, never committed:

- `gen/` holds the generator of `faction_derivations.ron` (`gen.py`, `coven_data.py`);
- `baseline-assets/` is `main`'s `assets/`; `throughput-main` and `loadtime-main` are the baseline binaries;
- `measure.sh` and `measure.log` hold the alternated measurement;
- `audit-{base,new}.{txt,json}` are the media audits;
- `coven-keyframes.tsv`, `branch-keyframes.txt` and `keyframe-contact-sheet.png` cover the branch keyframes.

## 1. WP0: census

### 1.1 Field classification (D-4)

Each string field of the raw catalog types falls into one of three classes. A derived row may patch only the
display fields; it inherits the key fields; the loader remaps the reference fields.

| Class | Fields | Derived row |
|---|---|---|
| Identity | `slug`, `unit_type_id` / `structure_type_id` / `upgrade_id`, `display_name`, `lore` (structures: `lore_description`), `sc2_analogue` (units and structures both have it), upgrade `name` | authored per entry |
| Display | weapon `name` (weapons, mode overrides, siege toggles); `veo_prompts`; `presentation` (silhouette); `effects` (looks); `showcase` | weapon names through a total `weapon_names` map; prompts required, naming exactly the twin's states; silhouette and effects optional (inherited); showcase defaults to none |
| Key | ability `name` and `leave_name`; autocast names; mode names; effect-tree names; status names; creep source names; power and warp network names; collision classes | inherited unchanged (Amendment 2, item 1) |
| Reference | see §1.2 | remapped to the derived faction's twin, or kept if the target is not derived |

The ability names are keys: `UnlockAbility` research effects match them, and the client's command card merges
abilities by them. A themed ability name needs a separate display field, which is not built; the Coven's command card
shows the Swarm's ability names (`DESIGN.md` §4, catalog row).

### 1.2 Slug- and class-bearing fields (D-3)

The `References` visitor in `crates/sim_core/src/catalog/derivation.rs` destructures each raw type exhaustively, so
a new field fails to compile until it is classified. It visits these fields:

- archetype slugs: `requires_structures`, `trains_units`, `rally.slots.excludes`, `abilities.effect.structure`,
  `autocasts.source`, `creep_generation.requires_any_structure`, `death_spawn.unit`, `effects.target_slug`,
  `hangar.member`, `morphs.into`, `morphs.via`, `morphs.requires_structures`, `researched_at`,
  `transport.passenger_types`, `weapon.impact_spawn.unit`, `larva.larva`, `warp_train.products.unit`;
- upgrade slugs: `researches_upgrades`, `morphs.requires_upgrades`;
- weapon classes: `weapon.weapon_class`, `effects.weapon_class`;
- armour classes: `armor_class`, `effects.armor_class`.

### 1.3 Tests that assumed one creep faction or one row per analogue

Adding the Coven made 63 `sim_core` tests fail, none of them in a golden or checksum. Each failure came from a
test that picked "the" row of an analogue or property, or counted rows, and now found each Swarm row twice. Each
was adapted to count authored rows only (through `FactionCatalog::is_derived` or `sim_fixtures::authored_catalogs`),
since a derived row is its source's (T-C1). Plan Amendment 2, item 8, lists the fifteen files adapted this way. Besides those:

- `faction_catalog_tests`, `collision_class_tests`, `half_supply_tests`, `sim_fixtures/tests/trace_tests`,
  `asset_baker/tests/runtime_catalog_tests`, `client/tests/round2_visual_tests` and `checksum/encoding.rs`'s
  unit test name the new faction and classes, or skip derived rows;
- `workspace_checks/src/identities.rs` (C5) reads identities from the derivation file too.

The loader's uniqueness checks (slugs, IDs, analogue keys) hold across factions: every derived slug and ID is new,
and the derivation refuses a clash (`FactionDerivationError`).

### 1.4 Answers to the plan's verifies

| Plan | Verify | Answer |
|---|---|---|
| §4.0 | Structures have `sc2_analogue` | Yes; it is an identity field of both |
| §4.1 | Published states of each identity | Confirmed against `published_actions.rs`: `coven_catalog_tests::each_derived_identity_publishes_its_twins_actions` checks that every Coven identity publishes exactly its twin's states |
| §4.2 | `bone_turret_attack` and `gargoyle_perch_attack` unused | Yes: both crawler twins are immobile, and `published_actions` writes `Attack` only for a mobile armed actor |
| §6 | A Coven structure may be placed on Swarm creep | Yes: placement tests creep, not its owner (`coven_cross_faction_tests`) |
| §7 | About 95 clips | Moot under O-5: all media are regenerated on grey (WP-M*) |
| §10 | No world setup iterates all archetypes for RNG or entities; no checksum section hashes a catalog-wide table | Confirmed by result: all three existing goldens, and every checksum test, are byte-identical with the Coven loaded |
| §11 | Archetype container | A dense `Vec<Option<UnitArchetype>>` indexed by ID, growing from 147 to 166 slots |
| §11 | The creep row picks by lowest ID | Yes (the bench's selection doc and code); it still measures the Swarm's Zergling analogue and `ancient_tree_dome` |
| WP1 | `crates/gate` lists catalog files | The catalog group's `assets/catalog/**` covers `faction_derivations.ron`; the showcase take's trigger, the one rule naming `units.ron`, now names it too. `select.rs` and `merge.rs` name `units.ron` only in their unit tests |
| WP3 | CI's determinism jobs list fixtures by name | No: they run the whole `golden_replay_tests` target, so `ci.yml` needs no change |

### 1.5 The branch keyframes (`feat/nocturne-coven-faction`)

The branch's 33 keyframes, by blob SHA (`git ls-tree`), so they can be recovered if the branch is deleted (R-6).
Their contact sheet is `~/scratch/coven/keyframe-contact-sheet.png`. Under O-5 the clips are not used. The branch's
clip blob SHAs are in `~/scratch/coven/branch-keyframes.txt`.

| Keyframe | Blob SHA |
|---|---|
| `abomination_behemoth_idle.png` | `726fb5711548338db6333e8106d7e6f2b7f77447` |
| `abomination_vault_idle.png` | `975e0739a30d0143a9362df34969bca05a5aed03` |
| `alchemical_ossuary_idle.png` | `6e6d663c8e1c4b640723dfbfa32e2ad8c5bebbf1` |
| `belfry_spire_idle.png` | `e354c66daaff7d100049d5549ce74efaaefa4553` |
| `blighted_bloater_idle.png` | `aa9b140bb5606b5232fbd5fa6d36dc9057844789` |
| `blood_batling_idle.png` | `0da4ba0a7e4ef6ca927ad41410584cdf813aa88a` |
| `blood_belfry_idle.png` | `57b71e824066c745c9d24a06c95bbc67c09dd65e` |
| `blood_spitter_idle.png` | `9481359fe0e9e5762103a0242003eb4620ecf250` |
| `blood_well_idle.png` | `e6d2caf3e65c7101638906440ce6cbbe3b9b7f0f` |
| `bone_juggernaut_idle.png` | `de954377c3dd4a84fc4f538f808e4966cc718d8a` |
| `bone_turret_idle.png` | `d0308f91ed4b2a693ae7d934b9931c85e3d55378` |
| `catacomb_shaft_idle.png` | `54dd58ebdae4b562871c79ffdc9d739c2fe19bce` |
| `cathedral_of_night_idle.png` | `6c5a6b57a6ca5d6bb526b172593fa8df87dbe1c6` |
| `crypt_citadel_idle.png` | `d6dfc88ecaf3b7eb65d2b9208b442085100b917c` |
| `crypt_stalker_idle.png` | `74f844fdce321f7a4f23f731a27d0afc6dadb7b4` |
| `dread_gargoyle_idle.png` | `5d5f44e8e718d9757e32a44fedd549ff1b6a9934` |
| `dread_nosferatu_idle.png` | `d48301cd8058677a495065cb1847a1a7c2ca6136` |
| `flesh_forge_idle.png` | `4afa087603028121c94e9cbbd2ae85fa4ccd716d` |
| `gargoyle_perch_idle.png` | `7138f35781b5bc51784580fee15daf0fa87ea114` |
| `gargoyle_rookery_idle.png` | `f70270cdec2fab1813734dc38669a50a83088e68` |
| `ghoul_thrall_idle.png` | `6550018a1155e32c09b1d1e4bee9e309e958215f` |
| `grave_burrower_idle.png` | `ed156e8010bd2be77c4e3a9be7d94b2d21eaa55a` |
| `graveyard_pit_idle.png` | `cb426a326712718322c3824026dbcfa78afbc1d0` |
| `necro_acolyte_idle.png` | `99e9f8b9ddedc0cfd77f1fe449fa13c61dcd696b` |
| `necro_mortar_idle.png` | `ade23d8a963c3c404edca39fbf767881e082d694` |
| `necromancy_sanctum_idle.png` | `2360798a14db241f193bbbc8e7ad3260709d388b` |
| `plague_vat_idle.png` | `bff7d82cdf8e808ce913b120191edefa579e19b0` |
| `shadow_tunnel_idle.png` | `97542d981bf02d5e6425a3a2352eac5f19087456` |
| `soul_lantern_idle.png` | `7be1cec1ebea232d610d4df509fe58e835e87510` |
| `spectral_lasher_idle.png` | `2478dd655154f4925e1e25dbb750d9b615b3e24c` |
| `vampire_bat_fiend_idle.png` | `c0ee64629d2d5ebf736349135a4f0a2b2f880f2c` |
| `vampire_keep_idle.png` | `283893ad36993910f1ae552fa5f3c540623fe850` |
| `vampire_matriarch_idle.png` | `12510e810020401927862b6dae5618ef1e58d414` |

## 2. WP1 and WP2: the derivation and the data

- `assets/catalog/faction_derivations.ron` derives `nocturne_coven` (faction 3) from `chitin_swarm`: 24 units
  (IDs 57 to 80), 18 structures (148 to 165) and 29 upgrades (83 to 111). It also derives three weapon classes
  (8 to 10) and two armour classes (6 and 7). `factions.ron` gains the faction line and the classes.
- The loader applies the derivation before resolution, then marks the derived faction (`FactionDef::derived_from`).
- The three existing golden fixtures, the trace corpus and every checksum test are **byte-identical**, at schema 83
  (S-1 held at every step).
- T-C1 to T-C4 pass (`coven_catalog_tests`; `asset_baker`'s `prompt_tests`, whose golden gains 58 Coven lines and
  changes no other line).
- `audit-media`: the derived catalog adds exactly 42 `MissingAsset` identities, the Coven's, and changes nothing
  else. The required set is unchanged (1 of 34 verified). This compares `~/scratch/coven/audit-new.txt` with
  `audit-base.txt`, the same catalog with an empty derivation list.
- After merging main f8337a8c (control spells), the derived rows inherit `AbilitySpec::channel` and
  `innate_statuses` unchanged (both hold no reference; plan Amendment 3), and T-C1 passes for the Neural Parasite
  and Microbial Shroud caster's twin and the Frenzy carrier's twin.

## 3. WP3: behaviour and determinism

| Test | Result |
|---|---|
| T-M1 `coven_mirror_tests` | A 1,500-tick Swarm-against-Marines match and its Coven substitute, compared every tick (entities, projectiles, resources, creep, match state, upgrades through the twin map), are identical. The run sees a baneling, a lurker (burrowed), a tumor and broodlings, destroys the pool, completes Pneumatized Carapace (1,071 ticks) and kills a Marine |
| T-M2 `coven_cross_faction_tests` | 7 tests: creep speed both ways; a Coven pool on Swarm creep; inject on its own hall only; off-creep decay equal to the twin's; Abduct and Fungal Growth on Swarm targets; Coven research raises no Swarm class; each hall spawns its own larva. Transfusion and Neural Parasite are not shipped, and the simulation has no teams (Amendment 2, item 10) |
| T-M3 `full_match_tests::a_coven_player_plays_a_whole_match` | A scripted Coven player mines, raises a pool, breeds zerglings and wins the skirmish |
| T-M4 `golden_replay_coven.ron` | 600 ticks, 12 checkpoints; reproduces in debug, release and on `wasm32-wasip1` (wasmtime) on Linux x86_64. CI adds Windows and macOS. Re-recorded at checksum schema 84 after merging main 351f8af7 (Horizon rule D-H11′ moves the replay from tick 151–200; with the rule off the schema-83 list reproduces). Re-recorded at schema 85 after merging main f8337a8c (control spells): bytes only, since with `Entity::channel`, `Entity::controlled_from` and `ActiveProjectile::attacker_plane` unhashed at schema 84 the schema-84 list reproduces |

## 4. Throughput and catalog load (plan §11)

The release benchmark (`throughput --bench`), three runs of `main` `3d0121e5` (built from its exported tree with its
`assets/`) alternated with three of the Coven tree, all under one hold of the gate lock, at load average 1.5 to 1.9
(5-minute 3.2 to 5.6). Each run prints its own median of three; the table gives the three runs and their median.

| Map | Units | `main` runs | `main` | Coven runs | Coven | Change |
|---|---:|---|---:|---|---:|---:|
| 64x64 | 0 | 9584/12693/11849 | 11849 | 13545/13296/13548 | 13545 | +14.3 % |
| 64x64 | 100 | 1845/1825/1827 | 1827 | 1857/1835/1846 | 1846 | +1.0 % |
| 64x64 | 400 | 203/201/201 | 201 | 205/201/202 | 202 | +0.5 % |
| 128x128 | 400 | 545/548/546 | 546 | 555/551/550 | 551 | +0.9 % |
| 256x256 | 0 | 793/809/814 | 809 | 876/870/866 | 870 | +7.5 % |
| showcase_canyon | 400 | 149/149/148 | 149 | 150/149/149 | 149 | 0.0 % |
| 64x64, 67 casters | 400 | 326/329/323 | 326 | 329/324/318 | 324 | −0.6 % |
| 64x64, 12 hangar units | 200 | 778/792/781 | 781 | 790/791/756 | 790 | +1.2 % |
| 64x64, 12 spawner units | 200 | 868/877/867 | 868 | 877/876/874 | 876 | +0.9 % |
| 64x64, 12 razed structures | 100 | 521/526/523 | 523 | 523/527/523 | 523 | 0.0 % |
| 64x64, 160 squad units | 80 | 662/641/656 | 656 | 664/614/661 | 661 | +0.8 % |
| 64x64, 6 creep sources | 400 | 172/173/173 | 173 | 174/174/174 | 174 | +0.6 % |
| 64x64, 20 power fields and 30 users | 100 | 564/565/563 | 564 | 566/563/564 | 564 | 0.0 % |
| 64x64, 4 larva spawners and 30 eggs | 0 | 4325/4330/4200 | 4325 | 4286/4284/4276 | 4284 | −0.9 % |

- Every row runs far above 25 ticks/s.
- No row is more than 1 % slower than `main`, inside the 5 % bar (S-5 not triggered).
- The two armyless rows are faster on the Coven tree. They measure the empty tick, which no change of this plan
  touches; the two binaries were built separately, so this is attributed to code layout, not to the plan.

**Catalog load** (`RuntimeCatalogs::load_from_directory`, 20 loads each, a scratch binary): `main` 183 rows, median
2.92 ms (2.82 to 6.37); the Coven tree 254 rows, median 3.43 ms (3.37 to 5.71). That is +17 %, below the 50 % that
would call for an investigation. The derivation pass costs less than the rows it adds (+39 %).
