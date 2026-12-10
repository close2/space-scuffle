# Evidence: Construction by faction (B-62, B-350)

Plan: [`docs/plans/2026-12-10-faction-construction.md`](../plans/2026-12-10-faction-construction.md).
Built on branch `faction-build` from `plan-faction-construction` `b377ab94` (on `origin/main` `351f8af7`, checksum
schema 84), 2026-12-10, on the shared VM. Scratch material lives under `~/scratch/plan-faction-construction/`
(`probe.sh`, `census.sh` and their `.out` files) and `~/scratch/faction-build/` (build logs, `STATE.md`); never
committed.

## 1. WP0: records, probe, census and the verify items

### 1.1 Records

- `DESIGN.md` §4: B-62 restated with its 5.0.14 flags and pointed to this plan (WP2, WP3). **B-350** (foundation
  shields, WP4) and **B-351** (`PeonDisableCollision`, unsourced research item, §14 F-C1) registered.
- **B-355** registered (found by V-1 below): the Lurker Den analogue's mineral price; fixed by its own short note
  (`mineral_cost: 100`, a Lurker Den row in `b47_corrected_costs_follow_starcraft`).

### 1.2 Probe (§8)

`probe.sh` greps the four shipped scenarios, the throughput bench and its scenarios, the golden replay test and its
fixtures, the matchup matrix test and `sim_fixtures` for `UnitOrder::Build`, `Construct` and `PlaceStructure`.
Result on `b377ab94`: **none**. No scenario, golden script, matrix battle or benchmark builds, so §8's prediction
holds: no battle outcome moves, and the goldens move at WP2 for the schema only.

### 1.3 Census (§8)

`census.sh` lists every test that issues `Build` or `Construct`, lays a foundation or selects a builder (46 files
with the source files the client and catalog tests live in). How each test file picks its builder, read from the
code:

| Builder chosen | Files | Expected at WP2/WP3 |
|---|---|---|
| The first archetype with a builder spec (catalog order: the SCV analogue) or the first hall's worker | `construction_lifecycle_tests`, `contour_footprint_tests`, `creep_field_tests`, `match_result_tests`, `terrain_radius_tests`, `extractor_wait_tests` (first hall), `full_match_tests` (Terran automaton), client `driver/tests.rs` | Unchanged (P-1; an edit stops the build, S-C2) |
| By faction or by structure (`can_raise`), possibly a Probe or Drone analogue | `power_tests` (the Probe analogue by name), `creep_placement_tests` (Zerg structures), `death_spawn_tests` (a structure with a death spawn: Zerg), `regeneration_tests` (`builder_for` the tested structure), `detection_circle_tests` (each detector's faction), `footprint_flag_tests` (each raised structure), `player_view_tests` (the home slot's workers), `creep_tumor_tests` (the Zerg worker, refusal only), `command_hall_morph_tests` (refusal only) | Expectations may move by design (D-3, D-4, D-8); each edit is tied to its rule in the commit |
| The skirmish's workers (slot factions) | client `battle_pipeline/commands/tests.rs`, `battle_card_tests`, `battle_card_path_tests`, `battle_context_order_tests` | Read at WP2/WP5; `Construct` offers change by D-11 |
| Text only | `faction_catalog_tests` (copies the first row with `builder: Some(`, the SCV analogue, into a fourth faction) | Unchanged |

The static census is the list to watch; the failing set of each WP's run is the definitive one, recorded there.

### 1.4 Verify items

- **V-1 (the Zerg price convention, C7).** The 5.0.14 `CostResource` of every Zerg structure a Drone builds, read
  through the layer chain, less the Drone's 50 minerals (`liberty` UnitData:7124), against the catalog:
  Hatchery 325 (`voidmulti` UnitData:650) → 275 = `ancient_tree_dome`; Extractor 75 (`liberty`:8189) → 25;
  Spawning Pool 250 (:8930) → 200; Evolution Chamber 125 (:8495) → 75; Spine Crawler 150 (:8664) → 100; Spore
  Crawler 125 (:8800) → 75; Roach Warren 200 (:11809) → 150; Baneling Nest 150/50 (:10009) → 100/50; Hydralisk Den
  150/100 (:8992) → 100/100; Infestation Pit 150/100 (:2089) → 100/100; Spire 250/200 (:9062) → 200/200; Ultralisk
  Cavern 200/200 (:9259) → 150/200; Nydus Network 200/150 (`liberty`:9947, `balancemulti`:1023) → 150/150. All
  match, so C7 holds and no price changes for the convention. **One exception:** the Lurker Den (`LurkerDenMP`,
  `balancemulti` UnitData:897–898, 150/150) is charged 100/150 in 5.0.14, and `burrow_spire_dome` authors
  150/150. That is a price deviation independent of this plan, registered as **B-355**; this plan does not fix it.
  Its own short note fixed it on this branch (`mineral_cost: 100`, pinned by a Lurker Den row in
  `catalog_reference_values_tests`). The morphs (Lair, Hive, Greater Spire) carry totals by the morph rule
  and are not built by a Drone.
- **V-2 (C9 against a second source).** The local mirror (`~/scratch/sc2-wiki/`) has no page on the extractor trick
  or on a building Drone's supply, and the 5.0.14 data state no supply rule for a hidden builder. C9 stays a single
  secondary source; Q0207 U-24's default carries the rule, and its test (P-5) pins it.
- **V-3 (the dock's removal, and the order of the cell release in the reap).** `dock_member`
  (`hangar/launch.rs`) is a plain `entities.remove` with the turret-target cleanup: no death, no shatter, no
  supply. The reap (`reap_dead_and_emit_shatter`, `world.rs`) runs `reap_hangar_members`, then
  `release_housed_harvesters`, then `reap_transport_groups`, which removes the dead entities and a dead
  foundation's footprint (`map.remove_structure`). A hook beside `release_housed_harvesters` therefore runs
  **before** the footprint is released, in the same reap; the returned Drone analogue is set at the site's centre
  while the cells are still held, and they are free before the next movement phase. WP3 must not test the cells
  inside the hook.
- **V-4 (footprint containment).** No point-containment helper exists. `Footprint` (`economy/mod.rs`) has
  `contains_cell`, `centre` and `gap(point)` (zero inside the rectangle and on its edge). WP3 adds
  `Footprint::contains` beside `gap`, as D-4 allows.
- **V-5 (hidden-unit filters).** `PlayerView` omits hidden units from other players' lists through
  `Entity::is_hidden` (`player_view.rs`), so it gains the hidden builder with `is_hidden`. The viewer's own units are
  filtered by `is_loaded_in_transport` only and published with their `housed` flag. The snapshot skips carried
  units and publishes `housed: entity.is_housed()` (`world/snapshot.rs`): WP5 must publish `housed` for a unit
  inside a foundation too, since `is_housed` will not cover it (D-r2). The client keys on `housed`: the fog skips
  drawing (`battle_pipeline/fog.rs`, `battle_hud/fog.rs`) and the fog pass drops housed units from the selection
  (`battle_selection.rs` module doc).
- **V-6 (completion events).** `TaskEvent` carries `entity` and `owner`; the feed reads its kind
  (`battle_hud/feed.rs`: `StructureCompleted` is a milestone) and the status line its sentence
  (`battle_pipeline/status.rs`: "construction complete"). Neither reads the event's unit as a builder, so an event
  whose `entity` is the foundation itself (D-9) needs no client change beyond the per-player filter it already has.

## 2. WP1: the builder spec

`ArchetypeCapabilities::can_construct: bool` became `builder: Option<BuilderSpec>` with the method
`can_construct()`; the three worker rows author `Maintained/Edge`, `Released/Edge` and `Consumed/Centre` with their
sources. The catalog refuses `BuilderOnStructure`, `ConsumedBuilderWithoutSupply` and `MaintainedFromCentre`
(`catalog/builders.rs`; per row at conversion and over the complete catalog). Nothing reads the rule or the approach
yet, so behaviour and checksums are unchanged; the proof is in §2.1.

### 2.1 No behaviour or checksum change

- No golden fixture or pinned expectation was edited: `git diff` of the WP1 commit touches no `*.ron` under
  `crates/*/tests/` and changes test code only by `can_construct` → `can_construct()` (and the text search of
  `faction_catalog_tests` for the first builder row, which still finds the SCV analogue's).
- `golden_replay_tests` (4), `checksum_state_tests` (25), `construction_lifecycle_tests` (17),
  `extractor_wait_tests` (10), `creep_tumor_tests` (6), `player_view_tests` (37), `power_tests` (12),
  `regeneration_tests` (9), `death_spawn_tests` (15), `runtime_catalog_tests` (71), `faction_catalog_tests` (6) and
  `catalog_reference_values_tests` (68, with P-15 `builders_follow_starcraft`) pass on the WP1 tree; the golden
  checkpoints are byte-identical to `351f8af7`'s fixtures.
- Catalog data are not hashed: no `checksum/` file reads `ArchetypeCapabilities`.
- P-13: `catalog::builders` unit tests (5) refuse each typed error and accept every other combination; a units-only
  parse refuses a `Maintained/Centre` row at conversion.
