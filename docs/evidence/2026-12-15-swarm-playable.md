# Evidence: the Sylvan Swarm playable on interim placeholder clips (plan `2026-12-15-swarm-playable`)

Build records of plan [`2026-12-15-swarm-playable`](../plans/2026-12-15-swarm-playable.md), branch `swarm-build`
(round A: WP0–WP3, from `origin/main` `401ebee1` with the plan branch `plan-swarm` `21ca4f7a` merged). Scratch
outputs are in `~/scratch/swarm-build/`.

**Every capture or figure of a Swarm match in this file shows interim placeholder media (Q0223 (b)): real, verified
atlases of other identities, listed in `assets/media/interim_placeholders.ron`. They are not the Swarm's own art.**

## 1. Verify items (WP0)

| # | Item | Found | Plan default holds? |
|---|---|---|---|
| V-1 | The `BurrowCreepTumorDown` section that switches the footprint | `liberty` AbilData:3504–3527 (`~/scratch/combat_wp3_data/liberty/AbilData.xml`): `CAbilMorph BurrowCreepTumorDown`, `InfoArray Unit="CreepTumorBurrowed" RandomDelayMax="0.37"`, sections `Actor` (Duration 1), `Collide` (Delay 0.5556) and `Stats` (Delay 1). There is **no `Footprint` section** | Yes: U-63's default, the ground opens at the `Stats` end (1 Normal s, 17.857 ticks). Recorded for WP4 |
| V-2 | Readers of `GameMap::structures()` and of the structure cell flag | See §1.1. Every reader fits one class; neither class is empty. Six readers test `OCCUPIED_BY_STRUCTURE` on the cell rather than reading the structure list, which D-8's list does not name | Yes, with the six added to the obstacle list for WP4 (§1.1). Not S-W5: each is an obstacle reader that skips an open footprint |
| V-3 | `known_blocked_cells` (partial-knowledge memory): placement only, or movement too? | It is read by placement (`production/construction.rs:427`) **and by movement**: `movement/locomotion.rs:1477`, `:2243`, `movement/locomotion/follow.rs:408`, `movement/groups.rs:426` (`known_structures`) and `world/attack_dash.rs:160`. One array serves both | **No.** The default "placement only" cannot hold as one array: an open footprint recorded there blocks movement knowledge too, and one left out is missing for placement. **S-W10 fires before WP4** (round B): the orchestrator amends D-8 (proposed: record an open footprint in a placement-only bit, or skip it in the movement readers) |
| V-4 | The commit point of a contact displacement against terrain, per pipeline | `Legacy`: `movement/collision.rs` `apply_correction` (one site, called from `apply_pushes`). `Solver` and `Horizon`: the terrain closure passed to `solve` / `solve_horizon` in `collision.rs` `solve_contacts` (`terrain_step`, and `horizon_terrain_step`, whose fast path returns the target unchanged). The own walk settles through `locomotion.rs` `settle_proposal`, which is not a contact displacement | Yes: one commit point per pipeline (S-W6 does not fire). D-9 is one shared helper called at the three sites |
| V-5 | Can Abduct and the other forced displacements target a larva? | Yes. Abduct's `target_filter` (`units.ron`, the Viper analogue, from voidmulti AbilData:1755) is `alliance: AnyButSelf`, `planes: [Ground, Air]`, `structures: Exclude`: a larva passes. B-298 refuses a larva's own orders, not orders aimed at it | Yes: allowed; a carried larva dies off creep as in 5.0.14 (P-12 `carried_larva_die_off_creep`) |
| V-6 | Does `spawn_place` put a released larva on creep? | Yes. The Hatchery analogue's spawn points lie within 4 world units of its centre, inside its grown creep (radius 13 cells on the anchor row, `larva_tests.rs` `a_larva_never_wanders_across_ground_without_creep`); `larva_tests.rs` spawns and releases larva that live on | Yes |
| V-7 | Each Swarm identity's publishable actions | §1.2 | Yes: every row matches D-3's table |
| V-8 | Does a new scenario's start grant the hatchery's initial larva? | No. Nothing in `scenario.rs`, `scenario/placement.rs` or the loadout format spawns larva; `SimWorld::spawn_larva` is called only by tests, the client's card tests and the throughput bench | Yes: natural spawn from 0, three larva within 3 × 267.857 ticks (about 48 s). Recorded as a minor deviation in B-378's text |
| V-9 | Tests that assume a Swarm identity lacks media | `runtime_media_tests.rs` `presentable_refuses_an_identity_without_media` finds its identity through the data (the first archetype without a manifest); `burrowed_stances_without_an_atlas_are_drawn_from_their_units_clips` reads modes and atlases from the data. Neither names a slug | Yes. After WP2 both find Coven or Enclave rows (WP2 runs them) |

### 1.1 V-2: readers of structures and of the structure cell flag

Obstacle readers skip an open footprint in WP4; structure readers keep it.

| Reader | Site | Class |
|---|---|---|
| `NavMesh` structure edges and vertices | `sim_map/src/navmesh/mod.rs` `StructureEdges::new` (622), `corner_and_footprint_vertices` (821), the edge builder (1694) | obstacle |
| `NavMesh` cell classes | `navmesh/mod.rs` `classify_cell` (887, reads the flag) | obstacle (not in D-8's list) |
| `NavMesh` triangle labels | `navmesh/mod.rs` `label_triangle` (1082) | structure (labels the triangle with its structure, for targeting and reach) |
| Search layout | `navmesh/search.rs` `layout` (2046) | obstacle |
| Pathfinder walls | `sim_map/src/pathfinding.rs` `mark_structure_walls` (301) | obstacle |
| Cardinal connectivity | `sim_map/src/traversal.rs` `cardinal_edge_is_connected` (352, flag) | obstacle (not in D-8's list) |
| Footprint occupants | `sim_map/src/footprint.rs` `footprint_occupants_touched` (583) | structure (who stands on a footprint being placed) |
| Placement | `sim_map/src/grid.rs` `can_place_building_where` (831); `sim_core/src/movement/mod.rs` `validate_placement_terrain` (1156), `validate_placement_unoccupied` (1247) | structure |
| Map export | `sim_map/src/map_format.rs` `from_game_map` (962, flag) | structure (the saved map keeps the cell occupied) |
| Ground footprint connectivity | `sim_core/src/movement/geometry.rs` `ground_footprint_connected` (97, flag) | obstacle (not in D-8's list) |
| Flee | `movement/flee.rs` `is_position_pathable_in` (200, 208) | obstacle |
| Structure motion guard, contact | `movement/locomotion.rs` `motion_entry` (895) | structure (a registered foundation does not move) |
| Partial-knowledge contours | `movement/locomotion.rs` `partly_known_contours` (5206, flag) | obstacle (not in D-8's list) |
| Frontier target | `movement/frontier.rs` `build_target_spec` (1838) | structure (attack and reach) |
| Structure reach | `movement/structure_reach.rs` `walled_with` (146) | structure |
| Worker walkability | `sim_core/src/economy/mod.rs` `cell_is_walkable` (809, flag) | obstacle (not in D-8's list) |
| Start approaches | `sim_core/src/scenario.rs` `start_approaches` (375, 457, flag) | obstacle (not in D-8's list) |
| Creep | `creep/phase.rs` `generates_now` (100, flag); `creep/order.rs` (155, 473) | structure (creep keeps its rules under a tumor) |
| Vision and knowledge | `world/vision.rs` `update_remembered_structures` (323), the known-structure memory (434, 459) | structure; but see V-3 for the movement use of that memory |
| Production, construction, transport, harvest, match state, checksum | `production/{construction,exits,lifecycle,mod}.rs`, `transport/{mod,orders}.rs`, `economy/harvest.rs`, `match_state.rs`, `checksum.rs` | structure |

`terrain_step`, `wall_contact` and `is_clear_within` read the pathfinder's clearance grid, which `mark_structure_walls`
and the mesh build; they follow those two readers.

### 1.2 V-7: published states of the Sylvan Swarm rows (`UnitCatalog::publishable_actions`)

43 rows. Four ship media (`brood_mite`, `burrow_scorpion`, `spore_matriarch` verified; `rhino_beetle` legacy, F-W3);
the other 39 are D-3's placeholders.

| States | Rows |
|---|---|
| Idle, Walk, Attack, Cast | `nectar_worker` |
| Idle, Walk, Attack | `hive_matron`, `mortar_stag`, `razor_mantis`, `sky_leviathan`, `sonic_bat`, `stag_behemoth`, `thorn_viper`, `volatile_tick` (and the media rows `brood_mite`, `burrow_scorpion`, `rhino_beetle`, `spore_matriarch`) |
| Idle, Walk | `amber_ferry_cocoon`, `amber_ferry_dome`, `amber_pollen_dome`, `brood_lord_cocoon`, `grove_larva`, `mycelium_shaman`, `tongue_chameleon` |
| Idle | `baneling_cocoon`, `grove_larva_egg`, `lurker_egg`, `ravager_cocoon` |
| Idle, Constructing | `ancient_tree_dome`, `apex_spire_dome`, `behemoth_den_dome`, `burrow_spire_dome`, `canopy_grove_dome`, `carapace_mound_dome`, `caustic_nursery_dome`, `chitin_spire_dome`, `infestation_nursery_dome`, `metamorphic_chamber_dome`, `moss_seedpod_dome`, `primal_world_tree_dome`, `spawning_hollow_dome`, `spine_den_dome`, `spore_spire_dome`, `spore_vent_dome`, `subterranean_network_dome`, `thorn_lasher_dome`, `tunnel_maw_dome` |

## 2. Counters on the base (§8)

- **(a) a tumor that burrows.** None of the pinned worlds plants a Creep Tumor analogue. The three golden scripts
  (`golden_replay.ron`, `golden_replay_orders.ron`, `golden_replay_coven.ron`) order no Queen analogue and no tumor
  ability; no shipped scenario fields a Swarm or Coven Queen analogue (the showcase and skirmish scenarios field
  none); `sim_fixtures`' harness and matchup families field no tumor; the throughput bench's `creep` row places town
  halls with grown creep and no tumor. Count: **0** in every pinned world. WP4 (round B) re-counts with the switch
  instrumented.
- **(b) a larva contact correction that ends without creep within reach.** The only pinned world with larva is
  `golden_replay_coven` (two creep halls spawn larva naturally, at most three each, inside their grown creep). WP3
  adds an unhashed counter (`SimWorld::contact_creep_holds`); with WP3 built, the three goldens reproduce every
  checkpoint (§4), and the counter summed over every tick of each is 0 (§4). Count: **0**.

## 3. WP1 and WP2: the placeholder machinery and the install

- **Donor table (D-3) confirmed.** `asset_baker placeholders install --ledger docs/evidence/veo/ledger.jsonl`
  installed all 39 entries of `assets/media/interim_placeholders.ron` with D-3's donors unchanged: every donor audits
  `Verified` against the committed ledger and holds every state its placeholders publish (§1.2). A second run
  reports `unchanged` for all 39 and leaves the tree identical (P-1 on the shipped list).
- **Audit.** `asset_baker audit-media --strict --ledger docs/evidence/veo/ledger.jsonl` on the WP2 tree: "Required set
  assets/media/required_set.ron: 34 of 34 verified", "39 interim placeholder(s) (Q0223 (b)); not final media", no
  placeholder problem, exit 0. `placeholders check`: "39 interim placeholder(s) (Q0223 (b)), every listed one
  installed".
- **Duplicates (P-5).** `duplicate_groups` now has one group per donor used: the donor and exactly its listed
  placeholders (`media_tests.rs`). Git stores each copy as its donor's blob, so the repository does not grow by the
  39 PNGs.
- **Round trip (P-6).** Every shipped record re-serialises byte for byte but `pulse_bot.provenance.ron`, a format-1
  record written before `framing` and `bar_rgb` existed: the writer spells out their defaults, and it reads back
  equal. That predates this plan (`placeholder_tests.rs` `every_record_round_trips_byte_for_byte`).
- **P-7, narrowed.** The plan's P-7 ("every identity a shipped loadout fields or can make from its start is
  presentable") does not hold on `401ebee1` for the Automaton Directorate: its tech closure contains the Thor analogue
  (`colossus_mech`), which ships no atlas and is locked `NoMedia` on the card, as `DESIGN.md`'s media-coverage row
  records. No placeholder may cover it (Q0223 (b) authorises the Swarm alone; Q0227). The test
  (`runtime_media_tests.rs` `every_identity_a_shipped_loadout_fields_is_presentable`) therefore asserts: every
  fielded identity of every shipped scenario's loadouts is presentable; the whole closure of the Swarm's start is; and
  in any other closure every identity that ships an atlas is. Measured: the Thor analogue is the only identity of any
  closure that is not presentable; the Swarm's closure has none.
- **Client (D-6).** The list is read once in `media::load_registry`. The focus card draws "Interim placeholder media:
  shows <donor display name>" under the name, and a product's tooltip ends with it; the HUD catalog copies the line
  once per session generation (`CommandCatalog::label_placeholders`). The summary appends "39 interim placeholders
  (Q0223 (b))." (P-8, `battle_card_tests.rs`). A list that fails to load is recorded as the media status's failure.

## 4. WP3: larva held to creep

- **Rule (D-9).** `MotionPolicy::creep_reach` is `collision_radius + creep_radius_bonus` for a body whose
  `larva_body.requires_creep` is on, else `None`. At each pipeline's single commit point (V-4) the settled end of a
  contact correction passes through `larva::hold_to_creep`, which samples the segment as `walk_stays_on_creep` does
  and keeps the last sample with creep within reach (or drops the correction). `SimWorld::contact_creep_holds`
  counts the corrections it changed (unhashed).
- **P-12.** `larva_tests.rs` `pushed_larva_stay_on_creep`: eight larva carried into one spot 0.4 inside the creep
  edge stay within reach of creep on every one of 200 ticks, and some correction is held. With the hold bypassed (a
  local probe, not committed) the same test fails on its first tick: a larva is pushed to (44.50, 40.50), out of
  reach. `carried_larva_die_off_creep`: a larva abducted off creep dies there once.
- **P-14 (larva half).** `coven_catalog_tests.rs` `each_derived_creep_bound_larva_keeps_its_twins_reach`.
- **S-W3 (round A's stop rule): did not fire.** With WP3 built, `golden_replay_tests` reproduces every checkpoint of
  `golden_replay`, `golden_replay_orders` and `golden_replay_coven` at schema 92, and `determinism_lockstep_tests`
  passes; every pinned-battle and matrix test of `sim_core` and `sim_fixtures` passes unchanged. A local probe (an
  observer over the three goldens, not committed) summed `contact_creep_holds` over every tick: 0, 0 and 0, so §8's
  prediction for (b) holds and no pinned world moved.

## 5. WP4: open footprints and schema 93 (round B)

Round B merged `origin/main` `784e6215` into `swarm-build` first (`9e406161`; documents only, Horizon Amendment 46).

- **Data and validation (P-10).** `UnitModeSpec::footprint: Option<ModeFootprint>` and `footprint_ticks: Option<u16>`
  (u16 like every other channel tick, not the plan's `u32`). `catalog/modes.rs` `validate_mode_footprints` refuses a
  footprint on a unit's mode, on a mode a command, an `auto_leave` or an energy drain can leave (a structure's switch
  that is not `usage.automatic`), `footprint_ticks` at or past the entering channel, and `footprint_ticks` without a
  footprint (`a_footprint_belongs_to_a_structure_mode_with_no_leave_path`). The tumor's burrowed mode authors
  `footprint: Some(Underground)` (liberty UnitData:8548, `CreepTumorBurrowed` `Footprint1x1Underground`) and no
  `footprint_ticks` (V-1; U-63).
- **Map.** `GameMap::open_structure_footprint` sets `PlacedStructure::ground_open` once and restores each cell's prior
  `GROUND_PATHABLE`; `OCCUPIED_BY_STRUCTURE`, the occupant and the cleared `BUILDABLE` stay. Obstacle readers read
  `GameMap::ground_blocking_structures` (the structure list without open footprints) or
  `GameMap::structure_blocks_cell` (the cell's registered occupant, if it blocks): mesh structure edges and vertices,
  `classify_cell`, `label_triangle` (an open footprint's triangles are ground), `mark_structure_walls`,
  `ground_footprint_connected` (it filters `footprint_occupants_touched`, whose one caller in `sim_core` is this
  obstacle test: V-2 listed it as a structure reader), flee, `cell_is_walkable`, `start_approaches` and the scenario's
  standable cell. `cardinal_edge_is_connected` and the geometry's cell pass already accept `OCCUPIED_BY_STRUCTURE` and
  leave structures to the outline test, so they needed no change. Structure readers are unchanged.
- **P-11.** `navmesh` `open_footprint_mesh_matches_unoccupied_ground`: the mesh and the clearance field after opening a
  1×1 structure beside a 2×2 one equal those of a map where it never stood but its cell keeps the opened flags with no
  occupant, and differ from the closed map's. The P-11 map's cell has the flag and no occupant, which is why
  `structure_blocks_cell` reads the occupant, not the flag (on a map built by placement they agree but for open
  footprints).
- **Switch.** `world/footprint_switch.rs`: upkeep notes each living placed structure whose footprint is due and still
  closed (settled in the mode, or `footprint_ticks` completed on the entering channel's clock) and opens them after the
  per-entity upkeep, rebuilding the pathfinder once (`a_footprint_is_due_at_its_time_on_the_channel_clock`).
- **P-9.** `tumor_footprint_tests.rs` `burrowed_tumor_is_walkable_not_buildable`, under Horizon, Solver and Legacy: a
  Queen analogue lays the tumor; while it is a foundation a Zergling analogue's crossing never enters its cell and
  arrives; the footprint opens on the very tick the tumor settles burrowed; the next crossing enters the cell and stays
  within 0.1 of the row's centre line; a probe structure and a second tumor are refused (`KnownStructure`) at each
  stage; after the tumor dies the cell is walkable and buildable again and a third crossing walks over it.
- **Amendment 1.** `SimWorld::known_unbuildable_cells` (with `VisionWorkspace::known_unbuildable_lists`): every seen
  structure cell is remembered there, and in `known_blocked_cells` only while its structure blocks ground; a blocked
  cell seen with no ground-blocking structure is forgotten (an opened tumor's included), an unbuildable one only when
  seen with no structure. Placement (`check_site_excluding`) reads the union; the movement readers of V-3 are
  unchanged. P-9 checks it on the enemy: its memory of the cell is (blocked, unbuildable) while it sees the foundation,
  (not blocked, unbuildable) once it sees the cell open, and stays so after its sentinel dies; its placement there is
  refused and its known-map crossing walks straight over the cell.
- **P-14 (tumor half).** `coven_catalog_tests.rs` `each_derived_footprint_mode_keeps_its_twins_footprint`.
- **P-15.** `checksum_state_tests.rs`: `an_open_footprint_changes_the_world_checksum` (the flag alone, cells equal, at
  schema 93) and the new memory's two mutations.
- **Probe at 92 (§6).** With `ground_open` and `known_unbuildable_cells` unhashed and the schema at 92, the three
  goldens reproduce every checkpoint and `determinism_lockstep_tests` passes; an observer over the three goldens counts
  **0** open-footprint structure-ticks (the §8 (a) counter, instrumented). The whole `sim_map`, `sim_core` and
  `sim_fixtures` suites run on that tree (from copied test binaries, `~/scratch/swarm-build/wp4-suite92.log`): all 210 test
  binaries pass.
  The matrix, the harness families and the throughput rows field no tumor (§2), so no pinned world moves.
- **Schema 93.** `PlacedStructure::ground_open` after `prior_flags`; `known_unbuildable_cells` after
  `known_blocked_cells`.
- **S-W7.** Callgrind, `64x64, 400` (the driver of `~/scratch/b348-build/cgdriver/make.sh`; `~/scratch/swarm-build/cg/`):
  base `ed104bda` 203,675,424 Ir at 0 ticks and 26,171,614,720 at 300, **86,559,798 Ir per tick**; head (WP4 to WP7)
  206,310,897 and 26,410,749,066, **87,348,127 Ir per tick: +0.91 %**, inside the +2 % bar. The checksums at 300
  differ by schema 93 only. Throughput (`cargo bench -p sim_core --bench throughput -- --floor 25`, release, unlocked on the shared machine): every
  scenario meets the floor; the `64x64, 6 creep sources` row 59 ticks/s, the slowest `showcase_canyon` 51 and
  `64x64, 400` 62.
- **S-W4, S-W5.** No ground unit stalled on or beside an open footprint in P-9 or in `golden_replay_swarm` (§8); no
  structure was placed on a tumor cell; no `movement/**` change beyond skipping open footprints (flee and the geometry's
  outline test).

## 6. WP5: conjoined larva selection (round B)

- **View.** There is no per-unit own view in `PlayerView`, so D-10's `larva_of` is published as a sorted list,
  `PlayerView::larva: Vec<LarvaView { entity, larva_of }>`, of the viewer's living, uncarried, standing larva (an egg
  keeps its link but leaves the list), with `PlayerView::larva_of` and `conjoined_larva`. Unhashed, skipped when empty.
  `larva_tests.rs` `the_view_lists_each_standing_larva_with_its_spawner`.
- **Selection.** `BattleSelection::{select_conjoined, toggle_conjoined, extend_conjoined, join_conjoined}` read the
  groups from the HUD's view (`BattleView::larva_view`, only when the HUD is the selecting player's); `apply_click`, the
  box and a control group's recall use them (`battle_selection` `a_larva_is_selected_with_its_conjoined_larva`).
- **Training from larva.** `battle_hud::card::larva_sources`: a selected spawner that makes the product, or the living
  spawner of a selected larva that morphs into it. `hatch_recipient` (U-64) and the larva lock read it, so a larva's
  product entry is `CardAction::Hatch` and its press is `Produce` on the spawner; a larva whose spawner died keeps its
  own `Morph` order (`a_selected_larva_morphs_into_its_products`, `a_press_from_conjoined_larva_goes_to_their_hatchery`).
- **Panel.** Selection groups are keyed by type and spawner: "3 × <larva> of <spawner>".
- B-298 holds: the larva still accepts only morph orders; nothing here orders a larva but its own morph.

## 7. WP6: live cards and the creep capture (round B)

**Every capture named here shows interim placeholder media for the Sylvan Swarm (Q0223 (b)), not its own art.**

- `crates/client/tests/swarm_card_live_tests.rs` boots `scenarios/swarm_skirmish.ron` from the shipped assets root:
  - `the_swarm_town_hall_larva_and_eggs_play_live`: the player knows creep round its hall from the first tick; a Queen
    analogue (setup) injects the hall through its card and a click; the hall's focus reads "Larva 3 · inject +…" and the
    interim placeholder line; one click on a larva selects the hall's three larva; the first unlocked product's key
    sends `Produce` to the hall and a larva becomes an egg, whose card is `[CancelMorph]`.
  - `a_swarm_cocoon_morphs_live_and_offers_its_cancel`: a Swarm unit with a cocoon morph and its required structures
    (setup) morphs by its card key; the cocoon's card is `[CancelMorph]`.
- **The creep capture (B-63a, the creep plan's §9).** Rather than a second copy of `creep_gpu_tests.rs`' child, that
  test gains `creep_is_drawn_remembered_and_tinted_on_a_swarm_start`: its child plays `swarm_skirmish` from the shipped
  assets root with no stand-in row (the creep faction's own town hall is presentable on its placeholder), and the run
  passed every CR-13 assertion on `radv` through `support/gpu_run.rs` (driver radv, display kwin, the GPU lock taken by
  the harness). Shots: `~/scratch/swarm-build/captures/creep_swarm/` (`bare`, `creep`, `nocreep`, `fogged`,
  `fogged_nocreep`, `receded`, and three minimap read-backs; report `creep.ron`: 18 cells frozen in the fog, 17 cleared
  on sight, the coverage written in 36 uploads of 465 rows into one texture).

## 8. WP7: the one re-record (round B)

- **Moved worlds.** None moved in behaviour: the probe at schema 92 (§5) reproduced every checkpoint of the three
  goldens with WP4's state unhashed, and no pinned world plants a tumor. `golden_replay`, `golden_replay_orders` and
  `golden_replay_coven` are re-recorded at schema 93 for the bytes only, each with a comment saying so.
- **`golden_replay_swarm`** (new): the fixture names a shipped start, `swarm_skirmish` (its scenario and map embedded,
  the world built by `sim_fixtures::scenario_world` at the scenario's seed); a Queen analogue lays a tumor at tick 5
  (`LayStructure`, the squad's first ability that lays a structure), a pack of 12 Zergling analogues crosses the tumor's
  row at tick 360 and attack-moves to the Automaton start at tick 460; 1000 ticks, 20 checkpoints. A local probe (not
  committed): the footprint opens on tick 335, units stand inside the open cell on 14 unit-ticks, larva spawn (up to 3
  standing), and 4 of the starting entities die. The test also asserts the tumor's footprint is open at the end.
- **Pins.** The 15 pinned world checksums (Horizon wp21 and wp23 under Solver and Horizon, the pocket rule, small
  battle 27, the default sandbox) and the encoding tests' schema byte are re-pinned at 93 for the bytes only, on the
  same evidence (`e8e08012`).
- **Real-fight invariant.** It now asks that some entity present before the first tick be gone at the end (the old
  count compared survivors with the scripted forces only, which a scenario start's own units break).
- **Determinism (S-W8).** The four goldens reproduce every checkpoint natively in debug and release and on
  `wasm32-wasip1` under wasmtime (release, CI's command); the simulation crates check for `wasm32-unknown-unknown`.
  Windows and macOS ARM64 run on CI.
- **Quick gate.** Its first run found the 15 pins above and one round-A defect: `plates_tests.rs`' bundle copied the
  shipped placeholder list while T-V1 bakes and requires a listed identity (`ravager_cocoon`), so the strict audit
  refused it; the bundle now drops the list, as `handin_tests.rs`' does since round A (`f89b1559`).
