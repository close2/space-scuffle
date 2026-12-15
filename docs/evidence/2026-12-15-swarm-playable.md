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
