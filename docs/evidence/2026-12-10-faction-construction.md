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

## 3. WP3: the consumed builder

D-4 is built in `production/consumed.rs` (laying, removal at completion, the reap hook
`release_consumed_builders`) with the walk, the obstruction exemption and the dispatch in `production/construction.rs`
(`approach_site_centre`, `raising_of`), `Footprint::contains` beside `gap` (V-4), and `Entity::inside_foundation`
read by `Entity::is_inside_foundation` and `Entity::is_hidden`. No hashed field was added (WP2 hashed
`inside_foundation` ahead), so the goldens are byte-identical (§3.3).

### 3.1 A decision the plan did not state: a site the builder cannot walk onto

D-4 has a `Centre` builder arrive when its centre lies inside the footprint. An extractor's site is a gas node's
footprint, whose cells are not ground-pathable, so no walk can end inside it. WP3 decides: when the site's centre
cell is not walkable, the `Centre` builder approaches the site's edge as an `Edge` builder does, and is set at the
centre when it lays the foundation (as on every site). 5.0.14's Drone behaves this way at a Vespene Geyser: it stops
at the geyser and the Extractor's morph starts there. Proposed for the plan as an amendment by the orchestrator; P-9's
consumed half (`a_consumed_builder_becomes_its_extractor`) pins it.

### 3.2 Readers of the hidden link (§16 risk)

`is_hidden` gains the builder inside a foundation for every reader at once (acquisition, the spatial hash, weapons,
effects and searches, vision, casting, steering pairs, follow, landing and exits). The readers that key on
`is_housed` or `is_loaded_in_transport` directly were each read:

| Reader | Disposition |
|---|---|
| `Entity::issue_order` (`is_loaded_in_transport`) | also refuses a unit inside a foundation |
| `Entity::takes_part_in_movement` | excludes it: the movement and contact phases never move it off its site's centre |
| `world/commands.rs` `is_dropped_recipient` (`is_housed`) | also drops it, so no player command reaches it |
| `transport/orders.rs` load target, `LoadAll` answerers, the loader's step (`is_housed`) | also refuse it |
| `combat_resolution/impact_spawn.rs`, `hangar/phase.rs` (`loaded \|\| housed`) | now `is_hidden`: same set plus the new case |
| `transport/lifecycle.rs` death group shatter (`is_loaded_in_transport`) | no shatter for it either (U-26) |
| `movement/groups.rs` route-group retain (`is_loaded_in_transport`) | also leaves the group |
| `economy/harvest.rs` `release_housed_harvesters` (`housing`) | unchanged: the new hook runs beside it |
| `player_view.rs` own units, `world/snapshot.rs` `housed` | WP5 (D-11, V-5) |
| `power.rs`, `creep/*`, `tech_tree.rs`, `production/mod.rs` prerequisites and admission, `production/rally.rs`, `economy/mod.rs` selection and task list, `combat_resolution.rs` missile follow, `movement/mod.rs` admission | unchanged: the hidden unit is no power or creep source, no completed structure, holds no order and is never a recipient (dropped first); a missile that follows any hidden unit leaves the filters to the impact, as for a housed harvester |

### 3.3 Proofs

- **S-C1, goldens.** No `*.ron` fixture under `crates/*/tests/` and no pinned checksum constant is edited by the WP3
  commit; `golden_replay_tests` and `checksum_state_tests` pass on it unchanged.
- **S-C2.** No test that builds with the SCV analogue changed an expectation; P-1's 900-tick trace still matches.
- **S-C3, P-12.** Every new Drone test steps through `step_checked`, which asserts `validate_supply_ledger` after
  every tick, including the cancel above the cap (P-5).
- **S-C4.** The cancelled builder's cell holds no structure after the reap, and it walks away on its next order.
- **Training over the cap.** `charge_job` refuses a job that reserves supply while `supply_used + reserved > supply_max`
  (`production/mod.rs`), so a player above the cap after a cancel trains nothing until supply frees, as 5.0.14
  refuses.
- **P-14.** `runtime_catalog_tests::swapped_builder_specs_swap_the_construction_models` swaps the two specs in a
  copied `units.ron` (the Coven's Ghoul Thrall follows its source through the derivation) and plays both models.
- **P-16 rotations.** `movement_order_rotations_agree_on_faction_construction`: 18 checkpoints over 900 ticks of two
  consumed builders (one with a queued order, one at an extractor), a released builder and a cancel agree under
  rotations 0, 1 and 7.

## 4. WP4: shields rise with construction (B-350)

`build_vital_start` is not on `origin/main` (the Nydus WP1 that defines it sits on `nydus-build`, unmerged), so WP4
adds it with Nydus's definition word for word: `catalog/foundation.rs` holds `VitalStartFactor`, and
`FoundationSpec`/`FoundationDef` carry only `build_vital_start` (Nydus adds `cancelable`, `constructing_armor_bonus`
and `completion_alert` beside it). When the two branches meet, Nydus's side wins for `foundation.rs`, the
`FoundationSpec` field docs, `validate_foundation` and the C7 allowlist. Construction reads the factor for life and
shields; the default reproduces the old tenth of life bit for bit (S-N10). `work_on_foundation` adds the shield gain
capped at the row's `max_shields`; `finish_structure` no longer fills shields. No hashed field changed, so the schema
stays 88 and the goldens are byte-identical. P-11: `shields_rise_with_construction_from_a_tenth`,
`shield_damage_during_construction_stays_taken_until_regeneration`, `a_foundation_without_shields_gains_none`.

## 5. WP5: presentation and client (D-11, P-17)

### 5.1 What changed

| Where | Change |
|---|---|
| `sim_types` `BubbleRenderInstance` | `raises_itself: bool` (serde default `false`) beside `construction_hp_ratio`; `housed` doc covers a unit inside a foundation |
| `sim_core` `world/snapshot.rs` | `housed: is_housed() \|\| is_inside_foundation()`; `raises_itself` from `Construction::raises_itself()` (new); `false` on a remembered image |
| `client` `battle_input/context_order.rs` | `Construct`, and the wait at an unfinished extractor, only on a foundation its builders raise |
| `client` `battle_pipeline/commands.rs` | `can_receive_order` refuses every hidden unit |
| `client` fog, selection docs | name the builder inside a foundation beside the housed gatherer |

Tests (P-17 and D-11): `faction_construction_tests::the_snapshot_publishes_who_raises_a_foundation_and_hides_the_builder_inside`
(consumed, released and maintained builders through the tick API); `context_order::a_foundation_that_raises_itself_is_walked_to_not_constructed`
(a released builder on its own warp-in and assimilator gets `Move`, a maintained builder on a paused foundation
`Construct`); `card::a_self_raising_foundation_offers_cancel_and_no_construct` (the foundation laid through the
simulation); `battle_pipeline::fog::a_builder_inside_its_foundation_leaves_the_selection_and_is_not_drawn` (the real
`apply_battle_fog` system on a synthetic snapshot: hidden, out of the selection, kept in its control group; the
foundation and a free worker stay drawn and selected). `snapshot_serialization` reads an old record without the new key.

Runs (logs in `~/scratch/faction-wp4/`): clippy `--workspace --all-targets -D warnings` clean (`wp5-clippy.log`);
`sim_types` `snapshot_serialization` 11/11; `sim_core` release `faction_construction_tests` 18,
`construction_lifecycle_tests` 18, `player_view_tests` 37, `remembered_structure_tests` 7 (`wp5-simcore.log`);
`client` lib, the touched modules, 221/221 (`wp5-client.log`).

### 5.2 The capture (plan §10)

The shipped consumed builder (`nectar_worker`) has no flipbook, and the client refuses a unit without media, so no
picture of it can be made without new media (Q0207 U-28, charter §1.2). The review child
(`crates/client/tests/faction_construction_review_gpu_tests.rs`, an ignored, env-gated GPU test like
`air_indicator_review_gpu_tests.rs`) stages the role instead: it gives `PeonRule::Consumed` /
`BuildApproach::Centre` to the first worker row with media (`welder_drone`) and orders it to build its plain supply
structure (`capacitor_dome`, 2×2) on the shipped battle map.

**First staging: a site no ground unit reaches.** The first child took the site nearest the map's middle that the
placement preview admits, (32, 32), with every cell from (31, 31) to (35, 35) `BUILDABLE | GROUND_PATHABLE`. The
builder's task goal became (35.5, 33.5), not the site's centre (33, 33), and its `Build` ended `Unreachable` at the
walk's end with no foundation. The same staging run in `sim_core` alone, on the shipped scenario
(`load_scenario_battle`) with no client, reproduced it tick for tick, so the client's submission and stepping were
not the cause. The cause is the map: cells (29..=34, 29..=37) of `showcase_canyon` are a level-3 mesa that no ramp
climbs (level 2 to the west, south and east, level 1 to the north; the map's ramps are at (35..=37, 8..=11) and
(31..=33, 38..=40), both off the mesa). `approach_site_centre` set the centre as the goal; the route search found no
path to it and, as for any unreachable goal, `search_route` retargeted the leg to the nearest reachable point,
(35.5, 33.5) on the level-2 rim. There the builder is outside the footprint, its leg is spent, and the order ends
`Unreachable`. The unmodified `welder_drone` (a maintained edge builder) ordered to the same site also ends
`Unreachable`, at (28.5, 32.5). A site on unreachable high ground cannot be built by a ground worker in 5.0.14
either, so this is the simulation behaving as it should: **no bug, no B-number**. The placement preview admits the
site because placement does not ask about reachability, which is also true of 5.0.14.

The reproduction is kept, on a small map, as the regression test
`a_site_on_a_mesa_without_a_ramp_is_unreachable_for_every_builder` (`faction_construction_tests.rs`): a 2×2 site on
a mesa with no ramp ends `Unreachable` for a maintained and for a consumed builder, with nothing laid, nothing paid,
the supply unchanged and the builder not hidden.

**Second staging, the capture.** The child now takes the nearest site whose footprint, the ring round it and the row
the builder walks from its start, five cells west, are all open ground on one cliff level, so the walk crosses no
cliff. It also boots `ClientMode::Skirmish` (`gpu_battle::boot_on_gpu_in`), the `Player` profile a person playing
sees. Under the developer profile (`LiveBattle`) `apply_battle_fog` does not run, so the housed builder's bubble is
drawn, and the child's assertion that nothing of the hidden builder is drawn fails. Under `Player` it passes. On the
RX 580 (radv, the GPU lock taken per child by `gpu_run`) the child passes, with its assertions: from the tick of
laying until completion the builder is inside the foundation, published `housed`, and no part of its bubble would be
drawn; at completion it is gone. The four shots are in `~/scratch/faction-wp4/review/radv/` (`01-walking`,
`02-laid`, `03-half`, `04-complete`, and `sheet.png`, the four side by side): the worker walking, the foundation
with its row's `Constructing` media and no worker, the same at half, and the completed structure.

## 6. The merge of the Nydus build (nydus-wp4 `06402829`, schema 87 → 88)

### 6.1 Conflicts and how both features stay whole

`nydus-wp4` `06402829` (Nydus WP0–WP5 on `origin/main` `9a80d910` and `bunker-build` `647ef9a6`) was merged into
`faction-wp4` at `793e1d43`. The cloak/Thor schema (86) is not in either tree; the next merge round brings it.

- **`catalog/foundation.rs`** (both added it). Nydus's file is taken whole: WP4 had added only `build_vital_start` with
  Nydus's definition word for word (§4), and Nydus's `FoundationSpec` carries it beside `cancelable`,
  `constructing_armor_bonus` and `completion_alert`. S-C5 does not fire: `build_vital_start` is the fraction of life
  a foundation starts with, which construction also reads for shields. The duplicate `validate_foundation` and the
  duplicate `build_vital_start: _` binding of the derivation's destructuring that the textual merge produced are
  removed; Nydus's `validate_foundation` replaces `validate_placed_by_ability` (a laid structure may cost minerals and
  gas, Nydus D-7).
- **`production/construction.rs`.** Faction's vital growth (`VitalGrowth::of` for life and shields from
  `build_vital_start`) is kept; Nydus's equivalent life-only lines are dropped. `finish_structure` keeps both
  completions: the consumed builder is removed (D-4) and the Nydus completion alert is recorded (Nydus D-8,
  Amendment 1). `cancel_foundations` refuses a row that is not `cancelable` before it returns a hidden builder.
- **`GameCommandError`** keeps both `RaisesItself` and `NotCancelable` (and Nydus's `NotCargo`,
  `NoCapablePassenger`); the client's refusal table takes slots 83–85 for Nydus's and 86 for `RaisesItself`.
- **`production/placed.rs`** keeps Nydus's affordability check of a laid structure and faction's
  `raise_unattended_foundations` with its completion report.
- **Test files** keep both sides' appended tests (`builders_follow_starcraft` and `the_nydus_rows_follow_starcraft`,
  the swapped-builder test and the cargo-size and hold tests). The C7 allowance is Nydus's (`catalog.rs` 121,
  `foundation.rs` 4).

### 6.2 Schema 88 on top of 87: only checksum bytes move

`CHECKSUM_SCHEMA_VERSION` stays 88 (provisional), now after Nydus's 87. Trace-identity probe: a scratch copy of the
merged tree with faction's hashed state unhashed (`Construction::raising`, `consumed_builder`, `shields_per_tick`,
`final_shields_residue` and `Entity::inside_foundation` moved to the `unhashed` lists) and the schema at 87 reproduces
Nydus's schema-87 goldens (`golden_replay`, `golden_replay_orders`, `golden_replay_coven`, debug and release), the
pocket, WP21 and WP23 pins, `SMALL_BATTLE_27_CHECKSUM` and `DEFAULT_SANDBOX_CHECKSUM`: every target exits 0
(`~/scratch/factionmerge/probe.log`). The merged tree's behaviour is therefore Nydus's on every scripted world, and
the re-recorded values differ by the hashed bytes alone. The goldens (20, 60 and 12 checkpoints) and the 15 pinned
constants are re-recorded at 88 and pass on native debug and release and on `wasm32-wasip1` release under wasmtime.

### 6.3 The `64x64, 400` throughput row

Wall-clock (WP3's run, `~/scratch/faction-wp2/throughput.log`, base `bfe308b4` alternated with the WP3 head on a
shared machine at load 33–94): base 69, 66, 45 ticks/s (median 66); head 59, 42, 51 (median 51). The spread of
either arm (45–69) exceeds the difference, so these numbers cannot decide a regression; every value is above the
charter's 25 ticks/s.

Instruction counts (callgrind, the cliff build's method: `~/scratch/factionmerge/RUN-cg.sh`, base `nydus-wp4`
`06402829`, head this merged tree, per-tick cost = (Ir at 300 measured ticks − Ir at 0) / 300). Bar, fixed before the
run (§6 of the plan names the row but no number; this is the cliff build's): head ≤ base × 1.05. Result (run
2026-12-11 under the gate lock, head tree `95189ee4` clean, log `~/scratch/factionmerge/RUN-cg.log`, profiles
`~/scratch/factionmerge/callgrind/`): base Ir 169,622,113 at 0 ticks and 25,399,338,410 at 300, per tick 84,099,054;
head Ir 169,795,555 and 25,414,701,330, per tick 84,149,686. Change **+0.06 %**, under the bar of 88,304,007:
**PASS**. The two arms' checksums differ only because the head hashes schema 88's extra state (§6.2).

The package gate is pending: it runs once the cloak/Thor build's schema 86 is merged into this branch (the next
merge round), on that tree.

## 7. The merge of Nydus on cloak/Thor (nydus-wp4 `84bd3bd8`, schema 86 → 87 → 88)

### 7.1 Conflicts and how the three features stay whole

`nydus-wp4` `84bd3bd8` carries the cloak/Thor build `0299dc34` (permanent cloak, Surveillance Mode, the Thor
analogue's payload modes; schema 86), `origin/main` `f133fb64` (the Bunker garrison, no schema step) and Nydus
restated at 87. It was merged into `faction-wp4` at `57f33046`.

- **`catalog/spells.rs`**: `CatalogError`'s doc lists both new causes, a permanent cloak (cloak/Thor D-1) and an
  archetype's builder spec (D-1 here).
- **`checksum.rs`**: the schema history keeps cloak's 86 and Nydus's 87 below this plan's 88; the remark that 86
  was not on this branch's base is removed. `CHECKSUM_SCHEMA_VERSION` stays 88 (provisional).
- **Pins and goldens**: each keeps Nydus's 87 note and this plan's 88 note; values per §7.2.
- **`client/src/editor/playtest.rs`** (from `main`'s B-358, through Nydus): its test record of
  `BubbleRenderInstance` gains `raises_itself: false` (D-11's field), the only compile error of the textual merge.
- **`docs/plans/README.md`**: Nydus's row as Nydus wrote it, then this plan's.
- Auto-merged: `entity.rs` (the cloak derivation `stance_cloak` and `inside_foundation` are independent fields; a
  builder inside a foundation is hidden through `is_hidden`, as a passenger is), `catalog/derivation.rs` (the Coven
  rows derive both `permanently_cloaked` and the builder spec), the charter's C7 allowances (cloak's `catalog.rs`
  122 and `validation.rs` 57, with every reason entry kept; checked by `workspace_checks`).

### 7.2 Schema 88 on top of 87 on 86: only checksum bytes move

Trace-identity probe (`~/scratch/factioncloak/probe.log`): a scratch copy of the merged tree with
`Construction::raising`, `consumed_builder`, `shields_per_tick`, `final_shields_residue` and
`Entity::inside_foundation` moved to the `unhashed` lists and the schema at 87 reproduces `nydus-wp4`'s goldens
(`golden_replay`, `golden_replay_orders`, `golden_replay_coven`), the pocket, WP21 and WP23 pins,
`SMALL_BATTLE_27_CHECKSUM` and `DEFAULT_SANDBOX_CHECKSUM`; every target exits 0 on native debug and release.

Re-recorded at 88 on native release; debug produces the same lists. `golden_replay` (20 checkpoints) and
`golden_replay_coven` (12) take new lists: their `nydus-wp4` lists at 87 already differ from `06402829`'s, because
cloak/Thor's behaviour moves those scripted fights, and the probe above shows that this plan adds no behaviour on top
of it. `golden_replay_orders` (60) and the 15 pins keep §6.2's values; cloak/Thor left them unchanged at 87 too. One
schema-header literal in cloak/Thor's encoding unit test `uneven_strike_gaps_encode_their_tag_count_and_ticks` moves
from 87 to 88 like its neighbours. Everything passes on native debug and release and on `wasm32-wasip1` release under
wasmtime (`~/scratch/factioncloak/t-*.log`).

