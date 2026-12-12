# Evidence: Cliff Walkers and Cliff Jumpers (B-213)

Records of plan [`2026-12-10-cliff-walkers-and-jumpers`](../plans/2026-12-10-cliff-walkers-and-jumpers.md). WP0
(this section) resolves the plan's verify items V-1 to V-5 and the Abduct item of D-6, re-confirms the worlds of §8 and
takes the checksum schema number. Scratch material (the consumer inventory, the probe's searches) is under
`~/scratch/cliff-build/`, never committed. The mirror pages named below are secondary sources and are paraphrased,
never quoted.

## WP0: research, probe and base (2026-12-10)

**Base.** Branch `cliff-build` from `plan-cliff-movers` `273b0b9b`, whose base is `origin/main` `351f8af7`
(checksum schema 84). `origin/main` had not moved when WP0 ran.

**Data.** StarCraft II 5.0.14.94342, the copy in `~/scratch/combat_wp3_data/` (layers `core → liberty → swarm →
swarmmulti → void → voidmulti → balancemulti`; `liberty X:N` is line N of that layer's file).

### The full `ReaperJump` row

The plan cited `liberty` BehaviorData:853–866. The row runs to :871 and carries four more fields, which bear on V-3
and V-4:

| Field | Value | Line |
|---|---|---|
| `LandAdjustmentDown` | 1 | `liberty` BehaviorData:867 |
| `LandArrivalRange` | 0.05 | :868 |
| `LandCheckRadius` | 5 | :869 |
| `InfoFlags Hidden` | 1 (the behaviour's icon is not shown; not a unit state) | :870 |

`LandAdjustmentUp` is not set in any layer, and the class default (`core` BehaviorData:73, `CBehaviorJump
default="1"`) sets no field, so it is 0. No layer after `liberty` overrides any field of the row (grep of all eight
layers for `ReaperJump`, `CBehaviorJump`, `Jumper`, `Scaler`).

The jump's placeholder unit `ReaperPlaceholder` (`liberty` UnitData:4962–4979, parent `PLACEHOLDER`, `core`
UnitData:283) has radius 0.375 and collides with `Structure` only; its parent flags it uncommandable, unselectable,
untargetable, invulnerable and not drawn. The mirror page `Data/Behaviors/Jump` (sc2mapster) says the engine creates it
at the target location from the start of the pre-launch until the post-land ends.

### V-1: the height of one cliff level

**Resolved: 2.0 height units per playable cliff level.** S-C2 does not fire.

- No layer of the extracted data holds terrain or cliff heights (`TerrainData`, `CliffData` are not in the copy).
- Secondary sources agree on 2: an sc2mapster forum thread on cliff heights (raising or lowering a cliff level moves
  the terrain by 2; only the map's lowest "edge" cliff differs, by 8, and space-platform cliffs by 4)
  [sc2mapster 169238](https://sc2mapster.com/forums/development/miscellaneous-development/169238-cliffs-height),
  [sc2mapster 147492](https://www.sc2mapster.com/forums/development/terrain/147492-height-mapping-issues?comment=3).
  The edge and space-platform cases are tileset decoration below the playable levels; our maps have uniform levels.
- The mirror's `Data/Behaviors/Jump` page describes the shipped Reaper row as jumping cliffs up to 4.5 higher, which
  is `TriggerHeightDeltaMax`, so the row's range is read in the same height units.
- So `TriggerHeightDeltaMin 1.5 ≤ 2k ≤ TriggerHeightDeltaMax 4.5` gives k ∈ {1, 2}: the jumper's
  `max_level_step` is 2, as D-1 has it. A one-level cliff (2.0) clears the 1.5 minimum.
- Our `CLIFF_LEVEL_HEIGHT` (3 world units, `sim_map` grid) is the drawn height and does not enter the rule, which
  counts levels.

### V-2: whether a `Scaler` crosses two levels

**Resolved: no data field says; the only statement says one level. U-29's default (one level) stands.**

- `CMover`'s fields are `HeightMap`, `PathMode` and `PlacementArray` (mirror `Fields_Structure/CMover`); no field
  sets a step for `Scaler`, and the `Colossus` mover (`liberty` MoverData:226–229) sets none.
- The starcraft-fandom mirror's `Colossus` page cites a 2009 Blizzard forum post: the Colossus climbs one level at a
  time and a taller cliff blocks it. The same post says the same of the Reaper; for the Reaper the 5.0.14 data
  (`TriggerHeightDeltaMax 4.5`, V-1) supersede it, so the jumper keeps step 2.
- Shipped ladder maps rarely have two-level edges, so the rule is a detail either way. Q0208 U-29 stays open with its
  default.

### V-3: where a jump lands

**Resolved in part; D-5 step 4 is amended (Amendment 1).**

- The parabola's `Land` distance (3, C7) shapes the drawn arc and does not set the landing point.
- The landing point is set from the cliff edge by `LandAdjustmentDown` (1) after a jump down and `LandAdjustmentUp`
  (0, unset) after a jump up. The mirror page names both as the distance from the cliff edge at which the unit lands.
- `LandArrivalRange` (0.05) and `LandCheckRadius` (5) are marked unknown on the mirror page. Read as names, the first
  is the flight's arrival tolerance and the second a search radius for a clear landing spot. Our flight lands exactly
  (D-6), so the first has no effect. The second is not built (Amendment 1, decision C-2).
- The placeholder (above) occupies the landing spot against structures for the whole jump. Units are not kept off it
  (it collides with `Structure` only), which agrees with U-32's default.

### V-4: what `DurationMoveOut` does

**Resolved: it is the time after landing before the unit may jump again** (mirror `Data/Behaviors/Jump`, paraphrased).
D-6's MoveOut phase, in which ordinary locomotion runs and no new jump begins, is exactly this. No change.

The same page says that the unit is uncommandable during the pre-launch. That is an engine statement, not a state
flag of the row, and it agrees with U-30's default (orders take effect at landing).

### V-5: whether `PathMode` adds a path cost

**Resolved: no.** No mover or behaviour field holds a crossing cost (`CMover` fields above; `CBehaviorJump`'s fields in
mirror `Fields_Structure/CBehavior`: trigger heights, initiate ranges, `JumpRangeMax`, the three movers, the three
durations, the placeholder, the two land adjustments, `LandArrivalRange`, `LandCheckRadius`). The search stays
distance only (§14).

### Abduct and Graviton Beam against a jumping unit

**Resolved: the 5.0.14 data let both take a jumping Reaper. S-C9 fires; D-6 is amended (Amendment 1).**

- Abduct is ability `Yoink` (`swarm` AbilData:1222; `voidmulti` AbilData:1753 overrides its filters to exclude Self,
  Neutral, Structure, Heroic, Missile, Destructible, Stasis, Dead, Hidden, Invulnerable).
- Its effects' validators (`swarm` EffectData:1440–1540; `voidmulti` EffectData:1035–1040; `balancemulti`
  EffectData:910–916) refuse warp-ins, eggs, larvae, already-abducted units, charging burrowers, frenzied units and
  tactical-jumping Battlecruisers (`TargetNotTacticalJumping`). None reads `ReaperJump` or a jump state.
- The jump sets no state flag (C6), and the row's `InfoFlags Hidden` hides its icon, not the unit, so the `Hidden`
  target filter does not exclude it.
- Graviton Beam (`liberty` AbilData, `GravitonBeam`, filters `Ground,Visible; Self, Neutral, Massive, Structure,
  Destructible, Invulnerable`) likewise has nothing that excludes a jumping unit.
- Transport loading is not an effect on the target: it is an order to the unit. The data say nothing about it in a
  jump, and the mirror says the unit is uncommandable in the pre-launch; it stays refused until the jump ends.

### Catalog units for the spec (D-1)

The catalog authors durations in whole ticks and speeds in world units per tick (`damage_point_ticks`,
`max_speed`, …), with conversions recorded in comments; the convention for 5.0.14 seconds is the nearest whole tick
(`t × 25 / 1.4`, rounded half up; plans `2026-12-01-death-spawns-and-hangar-commands`, `2026-12-08-zerg-burrow`).
So the jump's three durations are authored as 1, 1 and 1 ticks (0.89, 1.34, 1.43) and the flight speed as 0.392 per
tick; the floor of 1 never binds. D-1's sentence that the loader converts seconds is amended (Amendment 1).

### The probe of §8: which worlds hold either unit

Searched on the base for `tripod_annihilator` and `jet_jumper` in every `.ron`, `.rs`, `.toml` and `.json` file:

- **Goldens and pinned checksums:** none name either unit.
- **Matrix battles:** `crates/sim_core/tests/fixtures/matchup_matrix.ron` holds them in battles on `map_cells: 64`
  flat maps only. No terrain, so no route crosses a cliff.
- **Movement harness and benchmark scenarios:** no mention.
- **Scenarios:** `default_battle`, `showcase`, `showcase_effects` and `skirmish` all use `showcase_canyon`. No
  loadout of `start_loadouts.ron` lists either unit, so no scripted world fields them.
- **Skirmish AI:** none exists on the base. A human player can train either unit in a skirmish
  (`structures.ron` `trains_units`), which is play, not a recorded world.
- **Tests naming the units** (`combat_correctness_tests`, `upgrades_and_tech_tree_tests`,
  `weapon_catalog_rules_tests`, client media and smog tests, `matte_v2_tests`) test weapons, media and upgrades on
  flat ground.

So §8's prediction holds: no world moves except by the schema byte. No release build was needed.

### Schema number

`origin/main` is at 84. Claimed on branches: 85 `spells-build` (on the branch), 86 `cloak-thor-build` (on the
branch), 87 the Nydus plan, 88 the faction-construction plan. **This plan takes 89**, provisional until WP3, which
re-takes the next free number if another plan lands first (§11).

### Consumer inventory

`~/scratch/cliff-build/consumers.md` (copied from the planning survey; its symbols re-checked on the base: `route_request`,
`search_route`, `known_leg_permits`, `route_is_usable`, `permits_segment`, `validate_origin`,
`validate_placement_terrain`, `bodies_touch`, `landing_site`, `disc_sweeps` are at the listed lines). WP3's hand-back
uses it as its checklist (§16).

## WP1: terrain classes and class meshes (2026-12-10)

Built on `cliff-build` from `818ca5df` (base `origin/main` `351f8af7`, unchanged when WP1 started). `sim_map` only;
every other crate's change is the new `class: TerrainClass::GROUND` field written into its
`PathRequestWithVision` literals.

### What was built (plan §11 WP1, D-2, D-3)

- `sim_map::TerrainClass { max_cliff_step }` with `GROUND`; `GameMap::terrain_step_is_connected_in` and
  `ground_segment_is_connected_in`; the names without a class call them with `GROUND`. Only the flat–flat branch
  of `cardinal_edge_is_connected` reads the class (`|Δlevel| ≤ step`).
- The face rule: `GameMap::clip_is_open_in(class, cell, dir)`, true exactly when the class crosses both of the
  clipped cell's edges towards `L₁` and `L₂` (never for ground). An open clip's triangle is `Open` at the cell's
  level and its foot or toe a `Seam`; the traversal predicate's endpoint test skips open clips.
- `NavMesh::build_for(map, class)` and `NavMesh::class`; `NavMesh::build` is ground's. `Pathfinder::with_classes`
  holds one mesh per distinct class, ground first, all rebuilt in `recompute_clearance` with one `nav_version`
  bump; `navmesh()` is ground's, `navmesh_for(class)` and `classes()` are new. `PathRequestWithVision::class`
  selects the mesh in every query; `is_clear_within_in` is the class form of `is_clear_within`.
  `MapError::UnknownTerrainClass`. Lane cuts and the clearance fields stay ground-only.

### Decisions (recorded under Q0002; each can be brought back)

- **WP1-a: the closed leg of a half-open clip.** D-2 keeps a clip closed when the class crosses only one of its two
  edges (a level-3 corner one level above `L₁` and two above `L₂`, for step 1). Then Lemmas L-1 and L-1′ no longer
  keep a segment out of the closed triangle: it can enter across the crossable edge. The mesh already refuses
  that (the edge is a `Seam` beside a `Blocked` triangle), so to keep the segment predicate equal to the mesh,
  `ground_segment_is_connected_in` also refuses a cardinal crossing along the open part of a closed triangle's
  leg: a cut's whole edge, or the half of a bevel's edge from `C` to the midpoint, found exactly from the edge's
  line in `i128`. A crossing through a corner needs both edges (diagonal steps), so it cannot enter. Ground crosses
  neither edge of any clip, so the test is skipped for ground and costs it nothing. Test:
  `a_half_open_bevel_refuses_crossings_along_its_leg_only`.
- **WP1-b: unknown classes in queries without a `Result`.** `find_route_mesh`, `find_route_mesh_in_lane`,
  `find_path_with_vision`, `find_path_in_lane`, `nearest_reachable_point` and `navmesh_for` return
  `UnknownTerrainClass`. `segment_is_passable`, `is_clear_within_in`, `wall_contact`, `blocking_*` return what
  they return for a map with no mesh (refused, not clear, no contact, empty), as each documents; changing their
  signatures would touch about a hundred `sim_core` call sites before WP3 threads the class. WP3 names classes
  only from the catalog the pathfinder was built from, so the case does not arise in the simulation; WP3 may turn
  these into `Result` if a reviewer prefers.
- **WP1-c: the lane search with a cliff class** searches the class's own mesh with the ground lane cuts, bounded by
  that mesh's own `K` (computed with each rebuild). D-4 keeps cliff classes out of ground lanes, so the simulation
  does not call it.

### P-1, P-2 and unit tests

`crates/sim_map/tests/terrain_class_tests.rs` (new) runs on both shipped maps, a class fixture (one-level and
two-level straight cliffs, a ramp between level-2 side walls, an abyss column, a one-level staircase and a
half-open bevel), and the diagonal and bevel fixtures:
- P-1: every adjacent pair, classes 0, 1 and 2; symmetric; the ground form equals the classless name; every edge
  touching a ramp equal under every class (B-352).
- P-2: per class, the mesh laws (`support/mesh_laws.rs`, moved out of `navmesh_tests.rs` unchanged: orientation,
  tiling, constrained Delaunay, neighbour agreement, runs present as edges), cell labels, and the face rule on every
  cut and bevel (mesh label and endpoint test). The fixtures hold a clip open to step 1, one open only to step 2,
  and one open to neither. The ground mesh equals the classless mesh (`==` and `digest`). Constraint recovery
  succeeded for every class on every map, so no two constraints cross; the toe ends are still inserted last, so
  cavity locality (Lemma L-6) holds per class by construction.
- The pathfinder: one mesh per class, ground's digest unchanged, `UnknownTerrainClass`, one `nav_version` bump per
  rebuild; a step-1 or step-2 request walks straight over the one-level cliff where ground takes the ramp; only
  step 2 reaches the level-3 plateau.
- Unit tests: the class step per branch and ramp edges (`traversal`), `clip_is_open_in` (`diagonal`), the edge
  grid's seams (`navmesh`), the class lookup (`pathfinding`).

Every `sim_map` test target passes (the library, the 22 integration binaries and the doctests), as do `workspace_checks` and workspace clippy with `-D warnings`.

### Bar B-1 (structure-change rebuild of all meshes ≤ 3.3 × today's)

`cargo run --release -p sim_map --example class_mesh_measure` (new): 12 3x3 structures placed on each shipped map
(both are 64x64), `recompute_clearance` of `Pathfinder::new` (ground only, today) against
`Pathfinder::with_classes(&[1, 2])`, interleaved, median of 30. Two runs on the shared host **without** the gate
lock, while another agent's `cargo gate package` held it:

| Map | Run | Ground only (µs) | Ground + steps 1, 2 (µs) | Ratio |
|---|---|---|---|---|
| default_arena | 1 | 3,355 | 7,879 | 2.35 |
| showcase_canyon | 1 | 4,978 | 12,825 | 2.58 |
| default_arena | 2 | 5,270 | 12,783 | 2.42 |
| showcase_canyon | 2 | 5,240 | 15,207 | 2.90 |

Both pass, so the fallback of S-C4 (a class mesh only while a live unit of the class exists) is not built. The
locked run (`~/scratch/cliff-build/RUN.sh`, under `~/scratch/gate.lock`, 2026-12-10) is the bar's measurement of
record, and it passes:

| Map | Ground only (µs) | Ground + steps 1, 2 (µs) | Ratio | Bar (≤ 3.30) |
|---|---|---|---|---|
| default_arena | 3,687 | 9,138 | 2.47 | pass |
| showcase_canyon | 6,467 | 17,524 | 2.70 | pass |

Mesh sizes with the structures: every class has the ground mesh's vertex and triangle counts on both maps (arena
220 / 418, showcase 666 / 1,294), so no kind change added a vertex there. `Blocked` triangles on the showcase:
486 ground, 456 step 1, 454 step 2 (the arena's 16 are its four map-corner bevels against the void, closed to
every class). Single builds are 2.2 to 3.6 ms.

### No world moves

Ground behaviour is the same code: every `sim_core` request is `TerrainClass::GROUND`, every pathfinder is
`Pathfinder::new` (ground only), and the ground mesh is equal to the classless one (P-2). The release run of the
golden replays, checksum pins, lockstep determinism, the matchup matrix and the world API surface tests
(`~/scratch/cliff-build/RUN.sh`, locked, 2026-12-10) passed unchanged (`world=0`), so no world moves.

## WP2: the capability (2026-12-10)

Built on `cliff-build` after merging `origin/main` `aeb0a41a` (control spells, schema 85; the Nocturne Coven; the
faction-construction plan). No behaviour: the classes exist and the world builds their meshes, but no policy reads
them (plan §11 WP2). WP2 merges together with WP3.

### What was built (plan D-1, D-3; Amendment 1 C-1, C-5)

- `sim_types::cliff`: `CliffTraversalSpec { max_level_step, jump }` and `CliffJumpSpec` with C-1's
  `land_adjustment_up` / `land_adjustment_down`, authored in ticks and per-tick units and stored as authored (C-5).
- `ArchetypeCapabilities::cliff_traversal: Option<CliffTraversalSpec>`, authored as `capabilities.cliff_traversal`
  in `units.ron`; structures carry `None`.
- `sim_core::catalog::cliff_validation`: `CatalogError::InvalidCliffTraversal` with the typed
  `CliffTraversalRefusal` (spec exactly on a `CliffWalker`/`CliffJumper` default stance, jump exactly on a
  `CliffJumper`, step 1–3, positive ranges, span and speed, span ≥ both initiate ranges, nonnegative land
  adjustments and clearance, pre-launch and post-land ≥ 1 tick), run over the complete catalog, derived rows
  included; `UnitCatalog::terrain_classes()`.
- `SimWorld::with_catalogs` builds `Pathfinder::with_classes(&map, &catalog.terrain_classes())`: ground plus steps
  1 and 2 on the shipped catalog (bar B-1 measured exactly this set).
- Rows: `tripod_annihilator` `cliff_traversal: Some((max_level_step: 1))` (U-29); `jet_jumper` step 2 with
  1.5 / 0.5 / 12 / 0 / 1.0 / 0.392 per tick / 1, 1, 1 ticks / clearance 1.25, each commented with its 5.0.14 value.
- The Coven: neither row has a Swarm twin (Terran and Protoss analogues), so no derived row carries a spec; the
  derivation's reference walk binds the new field as `_` (numbers only), and a derived row would copy it unchanged.

### Decisions (recorded under Q0002; each can be brought back)

- **WP2-a: `apex_clearance` is a `SimScalar`, not an `f32`.** D-1 sketched an `f32` (presentation only). The spec
  lives in `ArchetypeCapabilities`, which is `Eq`; a fixed-point value keeps that and costs nothing. WP4 converts it
  to `f32` on the way to the snapshot.
- **WP2-b: refusals are a typed `CatalogError` variant with a refusal enum,** the transport spec's pattern, not
  `CatalogInvalidValue` strings.
- **WP2-c: a mode's locomotion may not be a cliff mover** (`CliffMoverMode`). The spec belongs to the default
  stance; no shipped mode is one, and a stance switch into a cliff mover would have no traversal to read.
- **WP2-d: P-13's data variants keep D-1's validation.** "A plain ground unit given `cliff_traversal`" is authored
  with `mover_type: CliffWalker` too (otherwise `NotACliffMover`); "`jet_jumper`'s spec removed" is refused
  (`MissingSpec`) while the row is a `CliffJumper`, and loads as a plain ground unit with `mover_type: Ground`.
  The behavioural half of P-13 ("each behaves by its data") needs WP3's threading and is WP3's.

### Tests

- `sim_types` `cliff::tests` (serde defaults, unknown fields refused, direction selectors).
- `sim_core` `catalog::cliff_validation::tests`: every refusal by edit of the shipped rows; the step bound equals
  `CliffLevel::MAX − MIN`; `terrain_classes` distinct and ascending.
- P-13 (load half): `runtime_catalog_tests.rs` `a_ground_unit_given_cliff_traversal_by_data_gets_its_class`,
  `the_shipped_world_builds_a_mesh_per_cliff_step`, `the_jumpers_spec_removed_by_data_makes_it_ground`,
  `cliff_traversal_on_air_or_a_jump_on_a_walker_is_refused`.
- P-14: `catalog_reference_values_tests.rs` `cliff_traversal_follows_starcraft` (by analogue).

## WP3: movement threading and the jump (2026-12-10)

Built on `cliff-build` after merging `origin/main` `f7b38c25` (WP87's D-H15, the range-upgrade plan, trial G's
verdict; checksum schema 85 on `main`). Plan D-4 to D-7 with Amendment 1 C-3 and C-4; schema 89, provisional.

### What was built

- **Classes in the policy (D-4).** `MotionPolicy` gains `route_class`, `step_class` and `jumps` (a flag; the jump
  spec is read from the catalog where a jump begins). `cliff_traversal_of` gives the archetype's spec to a ground body
  in a stance without locomotion of its own, and `terrain_classes_for` turns it into the two classes: the step for a
  walker, the step and ground for a jumper, ground and ground otherwise. `SimWorld::step_class` and
  `SimWorld::route_class` publish them (read by `sim_fixtures` and the tests).
- **Step class** reaches every step test: `MotionPolicy::permits_segment` and `validate_origin` through
  `SimWorld::is_position_pathable_in`; `contact::{contact_request, clearance, project_out, settle_on_terrain,
  probe_permits, slide_along_wall}`; `collision::horizon_terrain_step`; `horizon`'s wall shadows, lone idle ally
  shadow and passage test; `frontier::{disc_fits_at, maybe_ring_walk}`, `frontier/terrain`'s ring fit; `ring::disc_sweeps`;
  `locomotion`'s assist gates, `wall_within_horizon` and `keep_terrain_view`; placement through
  `geometry::ground_footprint_connected(class, …)` (`validate_placement_terrain`, so unload, blink and
  `first_valid_placement`; `landing_site`; spawn reservation). Production egress keeps ground (products stay on their
  producer's level, D-4).
- **Pairs** touch where the larger of the two step classes connects the centres: `solver::bodies_touch`, the legacy
  phase (`collision::legacy_pair_touches`), and every steering reader through `SteeringObstacle::step_class` (new
  public field): `gather_neighbours`, `StepContext::admits`, the arrival witness, the frontier's chord cost and ring
  ground.
- **Route class** reaches `route_request` (move, pursuit, follow), the reach cache key, `route_is_usable`'s wedged
  legs (`MotionPolicy::route_permits_segment`) and the attack dash's path check. Route groups admit only ground-class
  members, so a cliff unit routes alone (D-3, D-4).
- **Caches.** `ReachCache` gains the class; `FrontierRingKey` gains the step class; `RingCacheEntry` keeps its key (it
  caches body intervals only, no terrain).
- **The jump (D-5, D-6)** lives in `movement/cliff_jump.rs`: `CliffJump { phase, ticks_left, launch, land }` on
  `Entity::cliff_jump` (hashed after `movement`, schema 89). The movement phase advances every jump in entity order
  after validating its actors and before any walks, and asks each jumper before its step whether its leg begins one.
  An airborne jump (pre-launch, flight, post-land) takes the unit out of movement and contact
  (`takes_part_in_movement`), off every steering and placement occupancy (`passes_through_units`, the placement
  occupancy check) and action-locks it (`is_action_locked`: no acquisition, swing or cast; orders wait). A dead unit's
  jump does not advance.
- **C-3.** `check_site_excluding` refuses, on the truth (`Knowledge::Full`), a site whose footprint meets the disc of an
  airborne jumper's terrain radius at its landing point, with `Blocked(OccupiedByStructure(jumper))`.
- **C-4.** `cancel_orders_by_effect` (the `CancelOrders` node of Abduct's and Graviton Beam's sets) and
  `start_displacement` end a jump where the unit stands. Boarding refuses a jumping passenger with
  `TransportAdmissionError::InCliffJump`, and a carrier's pickup task waits for the landing.
- **`sim_fixtures`.** The trace invariant `walkable` takes the chaser's step class.

### Decisions (recorded under Q0002; each can be brought back)

- **WP3-a: the policy carries a flag, not the jump spec.** The spec (ten fields) made `MotionPolicy`, copied through
  every hot loop, larger than clippy's pass-by-value bound; the spec is read from the catalog where a jump begins.
- **WP3-b: the jumpable edge is found on the map, not the mesh.** D-5's last bullet suggested walking the leg through
  the route-class mesh with `navmesh::segment`. The build bisects (24 steps) the first point within the larger
  initiate range where `GameMap::ground_segment_is_connected_in(GROUND, …)` from the unit fails, reads the cliff
  levels on both sides, and requires the launch-to-landing segment to be connected in the route class. No new
  `sim_map` API; the same edges (flat cliffs within the step, cut faces included) qualify. The landing point carries the
  bisection's error, below 1e-7 world units.
- **WP3-c: what a leg is.** The leg ends at the route's next waypoint, else at the front order's point or the attacked
  or followed unit. No jump begins while the weapon swings or the unit stands in range of the unit it attacks (D-6: a
  swing cannot be in progress at launch).
- **WP3-d: the load refusal is the transport's own error.** Amendment 1 C-4 named
  `MovementAdmissionError::InCliffJump`; boarding returns `TransportAdmissionError`, so the variant lives there.
- **WP3-e: Graviton Beam ends the jump through its `CancelOrders` node**, which its initial set shares with Abduct's;
  `Displace` ends it too, for a displacement authored without one.
- **WP3-f: C-3 is judged on the truth only.** A placement preview under a player's knowledge does not read other
  players' jumps; the site is refused where it is placed. The occupied-site error names the jumper.
- **WP3-g: unchanged consumers.** The transport pursuit goal (`approach_cell`, a point; the route to it is searched in
  the route class); `sim_fixtures`' route-overlap and route-clearance traces, which read `MoverType::Ground` bodies
  only; production egress (D-4).
- **WP3-h: clearance early-outs take the step class.** `Pathfinder::is_clear_within_in` is exact for every class (a
  cliff class's walls are a subset of ground's), so the early-outs stay bit-identical for ground bodies.
- **Splash in flight** is not tested on its own: splash searches gather units by position and no rule reads the jump;
  P-8 tests the ranged hit.
- **Slides along seams (risk table of §16)** were not measured as a share of jumper ticks; P-9's invariant held on
  every crowd. A follow-up can count them if a matrix or a capture shows jumpers hugging cliffs.

### Tests (plan §7)

- `crates/sim_core/tests/cliff_traversal_tests.rs` (new; units found by data):
  P-3 `a_ground_unit_takes_the_ramp_by_its_old_route` (the world's ground route equals a ground-only pathfinder's,
  waypoint for waypoint, and the unit crosses by the ramp); P-4 `the_walker_steps_one_level_straight_and_takes_the_ramp_for_two`
  (route `[goal]`, crossing time equal to the flat-map walk ± 1 tick; on a stepped map, 0 → ramp → 1 → step → 2, it
  never changes more than one level per tick; an `UNPASSABLE_CLIFF` column stops it); P-5
  `the_walker_climbs_and_fights_and_passes_ground_bodies`; P-6 `the_jumper_jumps_up_by_the_closed_form`; P-7
  `the_jumper_jumps_down_and_two_levels_but_not_three_or_into_a_structure`; P-8
  `a_flying_jumper_is_hit_but_does_not_fight_and_orders_wait_for_the_landing`,
  `a_flying_jumper_is_not_loaded_and_dies_where_it_flies`, `abduct_ends_a_jump_and_pulls_the_jumper` (C-4); P-9
  `no_body_ever_stands_across_a_cliff_its_class_does_not_cross` (seeds 1–200, about 30 s in debug; a body stands
  across a cliff when a rim point at 0.9 of its terrain radius that its step class does not reach lies on a flat
  cell of another level; ramp side walls are B-352's and not judged, and a spawn already across one is left out); P-10
  `a_mixed_selection_splits_by_route_class`; P-11 `movement_order_rotations_agree_on_cliff_crossings` (rotations 0,
  1, 7).
- `movement::cliff_jump::tests`: the flight's closed form, the phase sequence, every refusal branch of D-5, and C-3's
  reservation (truth only, airborne only, the jumper named).
- P-13 behaviour half: `runtime_catalog_tests.rs`'s two WP2 tests now also play the edited catalogs: the ground row
  given a spec by data steps up a one-level cliff; the jumper with its spec removed (and mover `Ground`) stays below,
  and the walker still steps up.
- `movement_layers_tests.rs`: `specialized_cliff_movers_do_not_acquire_air_traversal` renamed
  `cliff_movers_without_a_spec_stop_at_an_unpassable_cliff` (plan §12).
- `convex_bevel_movement_tests.rs` and `diagonal_cliff_movement_tests.rs`: `ground_bodies` now samples rows without a
  cliff traversal. Its radius 0.5625 was the
  walker's, which D-2 lets into a bevel or cut that faces a one-level cliff, by design.

### P-12: the latency probe and the re-records

`~/scratch/cliff-build/probe.py` (schema 85, `Entity::cliff_jump` unhashed; applied, run, reverted, never committed)
on the WP3 tree, debug: `golden_replay_tests` (all three fixtures), `checksum_state_tests`,
`determinism_lockstep_tests`, `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`,
`movement_contact_tests`, `ability_deceleration_tests`, `crowd_edge_tests`, `missile_mover_tests`, `sim_fixtures`
(all targets), and the lib pin `battle_27_in_small_switches_as_before`: all green against `main`'s schema-85 values.
The one failure, `convex_bevel_movement_tests`, was the walker sampled as a ground body (above), not a moved world.
**S-C1 does not fire.** The goldens (20, 12 and 60 checkpoints) and the pins (pocket 1, WP21 8, WP23 5, target
acquisition 1, sandbox 1) were then re-recorded at 89 for the schema only. The matchup matrix and bar B-2 are queued for the gate
lock (`~/scratch/cliff-build/RUN3.sh`).

### Bar B-2 and the matchup matrix

**Matrix (P-12).** `RUN3.sh`, under the gate lock, release: `sc2_who_wins_matchup_matrix_tests` 4 of 4 and
`world_api_surface_tests` 4 of 4 pass (identical outcomes and traces). `cargo gate quick` was skipped by the
orchestrator in favour of the package gate.

**Bar B-2, first measurement** (`RUN3.sh`, one run of each, base `f7b38c25` against WP3 `d5c922e9`; logs
`~/scratch/cliff-build/b2-base.txt`, `b2-wp3.txt`): `64x64, 400` 66 → 60 ticks/s, −9.1 % (bar 5 %). Every row at
least real time (lowest: showcase 35 on WP3). No load average was printed; the host read 49.9 / 71.6 / 84.1 at 08:53
on 16 cores.

**Bar B-2, S-C4's one re-measurement** (`RUN3d.sh`, both binaries built first, then alternating base / WP3 three
times under one hold of the gate lock, the 1-minute load printed before each run; log
`~/scratch/cliff-build/throughput-b2.log`). Ticks per second, median of the bench's own three repeats per run:

| Row | Base 1 | WP3 1 | Base 2 | WP3 2 | Base 3 | WP3 3 |
|---|---:|---:|---:|---:|---:|---:|
| 1-min load before the run | 56.5 | 71.5 | 106.8 | 141.7 | 83.5 | 183.8 |
| `64x64, 0` | 2619 | 2446 | 2444 | 3035 | 2991 | 2971 |
| `64x64, 100` | 607 | 581 | 376 | 485 | 590 | 518 |
| **`64x64, 400`** | **67** | **65** | **69** | **48** | **68** | **53** |
| `128x128, 400` | 157 | 149 | 158 | 152 | 159 | 150 |
| `256x256, 0` | 186 | 175 | 187 | 184 | 145 | 132 |
| showcase canyon, 400 | 51 | 38 | 31 | 35 | 51 | 34 |
| 67 casters, 400 | 94 | 54 | 100 | 74 | 100 | 101 |
| 12 hangar units, 200 | 255 | 149 | 285 | 284 | 289 | 280 |
| 12 spawner units, 200 | 290 | 169 | 298 | 248 | 293 | 297 |
| 12 razed structures, 100 | 141 | 186 | 190 | 154 | 160 | 175 |
| 160 squad units, 80 | 237 | 166 | 162 | 194 | 158 | 246 |
| 6 creep sources, 400 | 47 | 52 | 48 | 58 | 35 | 60 |
| 20 power fields, 30 users, 100 | 242 | 233 | 244 | 230 | 167 | 224 |
| 4 larva spawners, 30 eggs, 0 | 1203 | 1201 | 1208 | 1170 | 813 | 1220 |

`64x64, 400` per pair: −3.0 %, −30.4 %, −22.1 %; medians 68 → 53, −22.1 %; best against best 69 → 65, −5.8 %.
**B-2 fails** (two of three pairs, the median, and the best-case reading are above 5 %); the real-time half passes
(lowest row 31 on base, 34 on WP3). WP3's run saw the higher load in every pair, and rows WP3 does not reach swing
by as much, so wall clock on this host cannot separate the per-tick cost from load. **S-C4 fires**: plan
Amendment 2, owner question Q0213 (default: callgrind instructions per tick against the same 5 % bar, with a
profile).

### Bar B-2 by instructions (Q0213 default (a); plan Amendment 2 follow-up)

`~/scratch/cliff-build/RUN3e.sh` under one hold of the gate lock (2026-12-11, 17:00–17:07 UTC; done marker
`callgrind=0`). The scratch driver `cgdriver/make.sh` copies each tree's `crates/sim_core/benches/throughput.rs`
verbatim with only `main` replaced: the `64x64, 400` row, built by the bench's `build_world`, stepped `$CG_TICKS`
times by `step_with`, checksum printed. Base `f7b38c25` (`git archive`, target `cargo-target/cliff-b2-base`, removed
afterwards); head `cliff-wp4` `7c1a561a`, clean (simulation crates = WP3 `d5c922e9`). Each tree's own `Cargo.lock`
and catalog, default release profile. One callgrind run each at 0 and 300 ticks; per tick = (Ir@300 − Ir@0) / 300.
Instruction counts do not depend on host load, so the four runs ran side by side.

| Arm | Ir at 0 | Ir at 300 | Per tick | Checksum at 300 |
|---|---:|---:|---:|---|
| Base | 165,424,861 | 25,357,277,685 | 83,972,843 | `e417d5c545aa4d40` |
| WP3 | 194,771,685 | 25,807,346,183 | 85,375,248 | `d68205dec021325f` |

**+1.67 %, bar 5 % (88,171,485): B-2 passes.** The checksums differ, as they do at 0 ticks, because WP3 changed the
checksum format (schema 89); the bar is the per-tick count, not the checksum. The figures were checked against the callgrind `PROGRAM TOTALS` of the four
profiles.

**Where the 1.4 M per tick goes** (self cost per tick from `callgrind_annotate`, functions paired across their WP3
`_in` renames): `terrain_step_is_connected` 1.03 → 1.27 M, `Pathfinder::is_clear_within` 0.40 → 0.61 M,
`ground_segment_is_connected` under `bodies_touch` 1.37 → 1.58 M and under `is_position_pathable` 2.39 → 2.54 M, and
`solve_contacts`'s step closure now out of line (0.33 M). All are the step-class threading of D-4; no single function
grew by more than 0.25 M. The 0-tick run grew by 29.3 M instructions, the one-off build of the class meshes at world
creation, which the per-tick figure leaves out by design. No optimisation round is needed.

**Status.** B-2 is settled by Q0213's default (a); Q0213 stays open for the owner. The package gate is pending.

## WP4: presentation (2026-12-11)

Built on branch `cliff-wp4` from `cliff-build` `d5c922e9` (WP0–WP3, schema 89 provisional); `origin/main` `f7b38c25`
was already merged below it. Plan D-9 and P-15. Presentation only: no tick reads anything added here, no checksum,
golden or pin moves.

### What was built

- **Snapshot (`sim_types`, `sim_core::world::snapshot`).** `BubbleRenderInstance::cliff_jump:
  Option<CliffJumpView>` (`#[serde(default)]`, older records read `None`), with `CliffJumpView { phase:
  CliffJumpPhaseView, progress: f32 }` in `sim_types::presentation`. Progress is the share of the launch-to-landing
  distance flown in `Flight`, and the share of the phase's ticks elapsed in the pauses and the move-out (read against
  the archetype's jump spec). In `Flight` the record's `world_pos[2]` is `jump_arc_height(z_launch, z_land,
  apex_clearance, progress)`: the parabola through both ends whose vertex is `max(z_launch, z_land) +
  apex_clearance` (vertex at `s0 / (s0 + s1)`, `s = sqrt(apex − z)`). `ground_z` stays the terrain under the unit, so
  its shadow stays down.
- **Media (D-9, Q0209 default).** A flying jumper is published with `anim_state: Walk`, so it plays its existing Walk
  flipbook along the arc; the simulation's `current_anim` is untouched. No clip is added. The walker walks across, so
  it already plays Walk.
- **Glide (`client::raised::cliff_glide`).** `GlideWalkers` (dense by `UnitTypeId`: `cliff_traversal` without a
  jump, from the catalog) and `CliffGlides` (entity-sorted tracks of each walker's drawn height, buffer reserved once,
  64 tracks). `glide_walker_records` runs once per tick after the raised and status lifts, in the tick driver and on
  the session's initial snapshot, so previous, current and interpolated records carry it. Each tick closes
  `1 − e^(−1/τ)` of the gap, `τ = 0.25 × 25 / 1.4 = 4.464` ticks (0.25 Normal s, C1, C2). A new walker starts at
  its snapshot height; a housed record is skipped; a departed walker's track is dropped.

### Decisions (recorded under Q0002; each can be brought back)

- **WP4-a.** The glide applies to walkers only. A jumper's drawn height comes from the snapshot's arc, which starts
  and ends on the terrain, so it needs no glide.
- **WP4-b.** Attack-snapshot images and the minimap are not glided. They show still poses and plan positions.
- **WP4-c.** The glide buffer is one sorted `Vec` reserved for 64 walkers and retained across ticks. It is not one
  slot per render entity. It grows, once, only past 64 walkers on the field.
- **WP4-d.** The walker capture uses a presentable ground archetype given the shipped walker's capability by data,
  in the test world's catalog only. The shipped walker (`cliff_traversal: (max_level_step: 1)`) has no flipbook yet,
  and the client refuses to present a unit without media. This follows `battle_harness::burrower`. No asset is faked,
  and the jumper capture uses the shipped jumper and its own media.

### Tests (P-15)

- `sim_core::world::snapshot` unit tests: `the_jump_arc_meets_its_ends_and_peaks_above_the_higher` checks the ends,
  the apex and the clamps. `a_jumper_halfway_through_its_flight_is_drawn_at_the_apex` checks that equal ends at half
  the flight give `z + apex_clearance`, with Walk, `ground_z` down, the post-land view on the ground, and `None` after
  the jump.
- `sim_core/tests/cliff_traversal_tests.rs::the_snapshot_draws_a_jump_on_its_arc` follows a real slow jump up the
  one-level fixture. The view is present exactly while the jump is, progress rises, the peak lies in
  `(z_high, z_high + clearance]`, and the unit is drawn on its terrain outside the flight.
- `client::raised::cliff_glide` unit tests check τ in ticks. After `n` ticks a step has `e^(−n/τ)` left. After one
  time constant the drawn height is within 1/e of the step (4 ticks leave more, 5 leave less). They also cover a new,
  a departed and a housed walker, the retained buffer, and the shipped catalog's walker and jumper.
- `sync_steady_state_tests.rs` lists `cliff_glides.tracks` among the retained buffers.
- GPU captures: `crates/client/tests/cliff_movers_gpu_tests.rs` (class `Gpu` in `crates/gate/suites.ron`, ignored).
  It runs one child per capture under the harness's GPU lock and finds a straight one-level cliff edge on the shipped
  battle map. `walker_glide` checks that the walker is drawn between the low and high ground on its first tick below
  the edge. `jumper_flight` checks that the jumper is in flight, at least 0.4 of the way, in Walk, and above the high
  side.

### Captures (P-15)

RX 580, `radv`, with `gpu_run` holding the GPU lock for each child (one capture per child). The command was
`SPACE_SCUFFLE_CLIFF_MOVERS_OUT=~/scratch/cliff-movers-build/wp4 cargo test -p client --test
cliff_movers_gpu_tests -- --ignored --exact --nocapture cliff_movers_captures`. The log is at
`~/scratch/cliff-wp4/captures.log`. The files are in `~/scratch/cliff-movers-build/wp4/radv/`:
- `walker_glide.png`: the walker just below the one-level edge. Its bubble is drawn above the new lower ground,
  with the tether reaching down to its shadow, while it glides down. The child asserted `low < drawn < high`.
- `jumper_flight.png`: the shipped jumper in flight up the same edge, in its Walk clip. It is drawn high above the
  edge, with a long tether to its ground shadow. The child asserted that it was in `Flight`, at progress ≥ 0.4,
  drawn above the high side, and in Walk.

The first walker run failed. The session builds its walker table when it is prepared, and the test gave the
stand-in archetype the capability afterwards. `BattleSession::refresh_glide_walkers` now rebuilds the table from
the world's catalog, and the staging calls it.

## Merge of faction-wp4 (2026-12-11)

`faction-wp4` `95189ee4` (`origin/main` `52ed5f2a` with the bunker garrison `647ef9a6`, the Nydus network
`06402829`, schema 87, and faction construction, schema 88) merged into `cliff-wp4` `3ee70a75`. Cloak/Thor's
schema 86 is not in either side yet; cliff's step stays 89 and renumbers again if 86 lands first with a change of
number.

**Conflicts (23 files), each resolved keeping both features.** `Entity` keeps `cliff_jump` (hashed after
`movement`) and `inside_foundation` (hashed after `controlled_from`); `takes_part_in_movement` excludes both a
jumping unit and one inside its foundation. `MotionPolicy::resolve` takes faction's stance research, with cliff's
route and step classes (the two cliff call sites and the `cliff_jump` test helper gained the argument). Boarding
starts the Nydus load period and still waits on a jumping passenger (`InCliffJump`). `CatalogError` holds
`InvalidCliffTraversal`, `HoldSpecMismatch` and `ModifyTransportOnHold`; `catalog` declares both `builders` and
`cliff_validation`. The client's `cliff_glide` test record gained `raises_itself`. The Coven derivation needed
nothing: its destructure already names `cliff_traversal` and `builder`. Test files, `suites.ron`, `DESIGN.md`
(B-342–B-351 then B-352) and the plans index keep both sides' entries.

**Latency probe at 88** (`~/scratch/cliffmerge/probe88.py`: schema 88, `Entity::cliff_jump` unhashed, the goldens'
header at 88; applied, run, reverted, never committed), on native release and debug: `golden_replay_tests` (all
three fixtures), `checksum_state_tests`, `determinism_lockstep_tests`, `horizon_pocket_tests`,
`horizon_wp21_tests`, `horizon_wp23_tests`, `movement_contact_tests`, `ability_deceleration_tests`,
`crowd_edge_tests`, `missile_mover_tests`, `sim_fixtures` (all targets) and the lib pin
`battle_27_in_small_switches_as_before`: 285 of 285 against `faction-wp4`'s schema-88 values on each profile.
**S-C1 does not fire:** the merge moves no world. The goldens (20, 12 and 60 checkpoints) and the pins (pocket 1,
WP21 8, WP23 5, target acquisition 1, sandbox 1) were then re-recorded at 89 for the schema only, and pass on native
release, native debug and `wasm32-wasip1` under wasmtime (the golden replays, release).

**P-12 on the merged tree** (release, unlocked: the gate queue was hours deep): `sc2_who_wins_matchup_matrix_tests`
4 of 4 and `world_api_surface_tests` 4 of 4. Also green: `sim_core` lib and the cliff, Coven, derivation, faction,
construction, Nydus, garrison, golden, checksum, reference-value and runtime-catalog tests (1,354 tests with the
crates below), `sim_fixtures`, `workspace_checks`, `showcase_storyboard_tests`, `cargo fmt --check` and workspace
`clippy -D warnings`. `cargo gate quick` and `package` were not run here (the package gate is the verifier's).

## Merge of faction-wp4 with cloak/Thor (2026-12-12)

`faction-wp4` `73e6d850` (the chain below cliff now with the permanent cloak and Thor modes, schema 86, under the
Nydus network, 87, and faction construction, 88, on `origin/main` `afe089df`) merged into `cliff-wp4` `fa163dae`.
The schema numbers did not move: cliff's step stays 89 on faction's 88.

**Conflicts (7 files), each resolved keeping both features.** `catalog.rs` keeps cloak's `permanently_cloaked`,
stance detection radius and uneven strike gaps beside cliff's `cliff_traversal` capability, `cliff_validation`
module and validation call; `checksum.rs` and `checksum/encoding.rs` keep cloak's uneven strike gaps (86) and hash
cliff's `Entity::cliff_jump` after `movement` at 89 (the encoder tests' headers read 89); the three goldens keep
faction's lists and comment history (with cloak's 86 entries) and add cliff's re-record entry; the plans index keeps
both rows. The Coven derivation needed nothing: its destructure names both `permanently_cloaked` and
`cliff_traversal`.

**Latency probe at 88** (`~/scratch/cliffcloak/probe88.py`: schema 88, `Entity::cliff_jump` unhashed, the goldens'
header at 88; applied, run, reverted, never committed), on native release and debug: the same targets as the
previous merge's probe (all three goldens, `checksum_state_tests`, `determinism_lockstep_tests`, the pocket, WP21
and WP23 pins, `movement_contact_tests`, `ability_deceleration_tests`, `crowd_edge_tests`, `missile_mover_tests`,
`sim_fixtures` and the lib pin `battle_27_in_small_switches_as_before`): every target green against `faction-wp4`
`73e6d850`'s schema-88 values on each profile. **S-C1 does not fire:** the merge moves no world. Re-recorded at 89
for the schema only: `golden_replay` (20 checkpoints) and `golden_replay_coven` (12) changed; `golden_replay_orders`
(60) and all 16 pins (pocket 1, WP21 8, WP23 5, target acquisition 1, sandbox 1) equal cliff's previous schema-89
values, as cloak moved none of them at 88 either. Green at 89 on native release, native debug and `wasm32-wasip1`
under wasmtime (the golden replays and the pocket, WP21 and WP23 pins, release).

**One fix from the merge:** the client's housed-unit test record in `editor/playtest.rs` (from `b358-build`) gains
`cliff_jump: None`.

**P-12 on the merged tree** (release, unlocked): `sc2_who_wins_matchup_matrix_tests` 4 of 4 and
`world_api_surface_tests` 4 of 4, with `determinism_lockstep_tests`, `movement_contact_tests`,
`ability_deceleration_tests`, `crowd_edge_tests` and `missile_mover_tests`. Also green: `sim_core` lib and the
cloak, Thor, detection, catalog-serialization, weapon-catalog, cliff, Coven, derivation, faction, construction,
Nydus, garrison, golden, checksum, reference-value and runtime-catalog tests, `sim_fixtures`, the `client` lib,
`workspace_checks` (the C7 allowances included), `showcase_storyboard_tests`, `cargo fmt --check` and workspace
`clippy -D warnings` (logs in `~/scratch/cliffcloak/`). `cargo gate quick` and `package` were not run here (the
package gate is the verifier's).
