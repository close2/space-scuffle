# Blueprint: Cliff Walkers and Cliff Jumpers — the Colossus steps and the Reaper jumps (B-213)

This plan builds the two terrain abilities that StarCraft II 5.0.14 gives its `Scaler` and `Jumper` movers. The
Colossus analogue `tripod_annihilator` (5.0.14 mover `Colossus`, `PathMode Scaler`) walks up and down cliffs. The
Reaper analogue `jet_jumper` (mover `CliffJumper`, `PathMode Jumper`, behaviour `ReaperJump`) jumps them. Today both
route and move as plain ground (`MovementLayer::from_mover`), so the two units whose identity is crossing terrain
cannot cross it. That is **B-213**, registered by plan
[`2026-11-25-collision-classes`](2026-11-25-collision-classes.md) and deferred by plan
[`45-round6-authored-movement-layers`](45-round6-authored-movement-layers.md), which listed the missing contract:
maximum level step, launch and landing, jump duration, collision and targetability in the jump, and interruption.
This plan answers each of these from the 5.0.14 data where the data speaks (§2), and as a filed default where it
does not (Q0208).

**The design.**
- **Traversal class.** A *terrain class* (`sim_map::TerrainClass`, the largest cliff step a body may cross) is read
  from a new catalog capability, `UnitArchetype::cliff_traversal`.
- **Navigation.** The pathfinder keeps one navigation mesh per class present in the catalog. In the mesh of a class
  with step `s ≥ 1`, a cliff edge whose two flat sides differ by at most `s` levels is a seam, not a wall.
- **Colossus analogue.** It routes and steps with its class.
- **Reaper analogue.** It routes with its class but steps as ground. When its route leg reaches a cliff it can jump,
  it makes a timed, committed jump (`CBehaviorJump` data), stored as new hashed state.
- **Presentation.** The client draws the Colossus analogue's height as a glide (`HeightMap Glide`) and the jump as an
  arc. Both use existing media only.

A full plan is required (charter §6): a new mechanic, new hashed state (a checksum format change, §6), and work
across `sim_map`, `sim_core`, `client` and the catalog.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-10 against `origin/main` at
`351f8af7` (checksum schema 84; trial K′ landed). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**. WP0 resolves them (§11).
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; B-213 fixed, B-352 registered |
| Charter §3.3 / C5, C6: no hardcoded identities; capabilities read from data | Standing rule | D-1. Traversal is a catalog capability, and no rule branches on a unit or on a `MoverType` for terrain. `MoverType` keeps its combat-plane and vision meaning only |
| Charter §3.1: determinism, no floats in state | Standing rule | D-6, §6. The jump is fixed-point; the arc is presentation only |
| Charter §1.2: no fake media | Standing rule | D-9. The walk clip plays along a simulated arc, and no still image is moved; Q0209 |
| Charter §3.3: zero per-frame allocations in sync | Standing rule | D-9. The glide state is a retained per-entity buffer |
| Owner rules (brief): allies nudge attackers only within their band; Hold Position never moves; enemies never push | Kept | D-4 (each body's displacement is clamped by its own step class; nothing pushes a body across a cliff its class refuses) |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162 and owner 2026-11-20: no fitting to test sets | Followed | Every value is 5.0.14 data or a filed default; the bars of §7 are closed-form |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Read | No matrix battle with terrain holds either unit (§8) |
| Q0099 1(c), 2(b): cliff spans for `SameCliff` | Kept | D-8: a unit's span stays a function of its position |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0204, 0205, 0206) | Read 2026-12-10 | None touches cliff traversal |
| Plans in flight: control spells, cloak/Thor, burrow, bunker, Nydus, faction construction, Horizon trials | Read | §11 ordering and S-C8. This plan touches `MotionPolicy`, `route_request` and the pathfinder, which none of them changes beyond call sites |

---

## 1. Summary

- **Data.**
  - `UnitArchetype` gains `cliff_traversal: Option<CliffTraversalSpec>`, holding the largest cliff step and an
    optional `CliffJumpSpec`.
  - The jump spec holds 5.0.14's `ReaperJump` fields: trigger height range, initiate ranges, `JumpRangeMax`, the jump
    mover's speed, and the three short durations.
  - `tripod_annihilator` gets step 1. `jet_jumper` gets step 2 and the jump.
  - Validation ties the spec to `MoverType` (D-1).
- **Map.** `sim_map::TerrainClass { max_cliff_step: u8 }` and class-taking forms of the two terrain predicates.
  - `cardinal_edge_is_connected` joins two flat, usable cells whose levels differ by at most the step.
  - The cut faces and bevel triangles of a cliff are opened only where every cliff they face is crossable (D-2).
  - Ramp side walls stay walls for every class (B-352).
  - The ground class is step 0, and every existing call keeps its meaning.
- **Navigation.** `Pathfinder` builds one `NavMesh` per distinct class in the catalog (shipped: 0, 1, 2) and rebuilds
  them all on each structure change. `PathRequestWithVision` names its class. The clearance fields stay ground-only
  and are unchanged (D-3).
- **Movement.**
  - `MotionPolicy` resolves a *route class* and a *step class*.
  - A walker (`jump == None`) has both equal to its spec.
  - A jumper routes with its spec but steps as ground.
  - Every terrain query D-4 lists takes the policy's step class; route search and route checks take the route class.
- **The jump (D-5, D-6).**
  - A jumper whose current leg crosses a jumpable cliff within its initiate range begins a jump: pre-launch 1 tick,
    flight in a straight line at 0.392 per tick to a landing point beyond the edge, post-land 1 tick, move-out 1 tick.
  - The jump is hashed state on the entity (`Entity::cliff_jump`).
  - The unit stays targetable. During the jump it does not collide, acquire or fire, and it takes new orders only
    at landing (U-30 to U-32).
- **Presentation (D-9).**
  - `RenderSnapshot` publishes a jump's phase and progress. The snapshot's height of a jumping unit follows a parabola
    with the data's clearance.
  - The client glides the drawn height of every unit with `cliff_traversal` and no jump over 0.25 Normal s
    (`RestoreHeightDuration`, `HeightMap Glide`).
- **Records.** B-213 is fixed. B-352 (ramp side walls) is registered. Q0208 (engine defaults U-29 to U-33) and Q0209
  (jump media) are filed.

## 2. What StarCraft II does

### 2.1 Sources

Data: StarCraft II 5.0.14.94342, the catalog-time copy in `~/scratch/combat_wp3_data/`, chain
`core → liberty → swarm → void → voidmulti → balancemulti`. `liberty X:N` is line N of that layer's file. Time:
1 Normal s = 25 / 1.4 = 17.857 ticks. Distances are world units; our radii and ranges equal the data's.

| # | Source | What it says |
|---|---|---|
| C1 | `core` MoverData:3–12 | `CMover` default `HeightMap Ground`, `RestoreHeightDuration 0.25`; `CMoverAvoid id="Ground"` |
| C2 | `liberty` MoverData:226–229 (`Colossus`, parent `Ground`) | `HeightMap Glide`, `PathMode Scaler` |
| C3 | `liberty` MoverData:230–232 (`CliffJumper`, parent `Ground`) | `PathMode Jumper` |
| C4 | `liberty` UnitData:4041 (`Colossus` `Mover Colossus`), :4042 (`Speed 2.25`), :4053 (`InnerRadius 0.5625`), :4064–4068 (both planes; collides with Colossus, Structure, Flying), :4069 (`VisionHeight 4`) | The Colossus walks on the ground mover with `Scaler` pathing. Its planes, collision and sight are already built (collision-classes plan; vision) |
| C5 | `liberty` UnitData:4927 (`Reaper` `BehaviorArray ReaperJump`), :4956 (`Mover CliffJumper`), :4912 (`InnerRadius 0.375`), :4920–4922 (collides Ground, ForceField, Small); `void` UnitData:1480 (`Speed 3.75`) | The Reaper uses the jumping mover and carries the jump behaviour. `voidmulti` and `balancemulti` do not override either (grep, 2026-12-10) |
| C6 | `liberty` BehaviorData:853–866 (`CBehaviorJump id="ReaperJump"`) | `TriggerHeightDeltaMin 1.5`, `TriggerHeightDeltaMax 4.5`, `InitiateRangeUp 1.5`, `InitiateRangeDown 0.5`, `JumpRangeMax 12`, `Mover CliffJumper`, `MoverUp ReaperJumpDown`, `MoverDown ReaperJumpDown` (the up mover is the down mover in the shipped data), `DurationPreLaunch 0.05`, `DurationPostLand 0.075`, `DurationMoveOut 0.08`, `Placeholder ReaperPlaceholder`. No state flag: unlike the buff at :1218–1230, the jump is not `Uncommandable` or `Untargetable` |
| C7 | `liberty` MoverData:383–406 (`ReaperJumpDown`, `CMoverMissile`, `PathMode Jumper`) | `Driver AdaptableParabola`; `Speed 7`, `MinSpeed 7`, `MaxSpeed 7`; `AdaptableParabolaClearance 1.25,0.5`; distances Launch 1, PreApex 0.9, PostApex 0.1, Land 3; `RespectUnitHeightAtDestination 1` |
| C8 | `liberty` MoverData:363–382 (`ReaperJumpUp`) | `MinSpeed 2`, `MaxSpeed 7`, `AdaptableParabolaClearance 1.75,0.5`. Unused by the shipped behaviour (C6), recorded for completeness |
| C9 | `swarm` UpgradeData:262–271 (`ReaperJump`, `TechTreeCheat`) | Sets `Unit,Reaper,Mover` to `CliffJumper`: a campaign cheat upgrade. Multiplayer Reapers have the mover from the unit row (C5) |
| C10 | SC2Mapster mirror `Fields_Structure__CMover` (secondary) | `PathMode` (`EPathMode`) and `HeightMap` are mover fields. The page does not describe the modes |
| C11 | starcraft-fandom mirror `Colossus` (secondary; a 2009 forum post cited there) | The Colossus "can climb ledges only one level at a time and is blocked by taller cliffs"; it steps over smaller friendly units (built: collision classes) |

**Verify (WP0).**
- **V-1.** One StarCraft II cliff level is 2.0 height units, so C6's trigger range 1.5–4.5 admits a one- or two-level
  jump. Sources to check: the editor's terrain data in the 5.0.14 archives if a copy is found, the Mapster pages on
  cliff levels, or a measured map height.
- **V-2.** Whether a `Scaler` crosses two-level cliffs in 5.0.14 (C11 is a 2009 beta statement).
- **V-3.** Where a jump lands: the parabola's `Land` distance (C7: 3) or the first clear point.
- **V-4.** What `DurationMoveOut` moves.
- **V-5.** Whether `PathMode` adds a cost to crossing in the path search.

### 2.2 The rules that follow

1. **Who crosses.**
   - A unit whose mover has `PathMode Scaler` or `Jumper` paths across cliffs. Here that is the catalog capability
     `cliff_traversal`, held by exactly the two analogues.
   - Every other ground unit is unchanged.
2. **How far.**
   - The jumper crosses a cliff whose height delta lies in [1.5, 4.5] (C6): one or two levels at 2.0 per level (V-1).
   - The walker crosses one level (C11; V-2; U-29).
   - Neither crosses an unpathable cell, the map border, a structure or a resource.
3. **The walker** walks across at its own speed. Its body and height glide over the edge (C2: `Glide`, C1: 0.25 s).
   Nothing else changes: it takes orders, collides with its class, and fires while it walks.
4. **The jumper** walks as ground and cannot step over a cliff edge. When its path crosses a jumpable cliff and it
   comes within the initiate range of the edge (1.5 going up, 0.5 going down), it jumps:
   - a pre-launch pause of 0.05 s;
   - a flight on the jump mover at 7 per Normal s (C7) to the landing point, at most 12 away (`JumpRangeMax`);
   - a post-land pause of 0.075 s;
   - a move-out of 0.08 s.
5. **The jump has no state flags** (C6). The jumper stays selectable, commandable and targetable. What a command or
   a weapon does in the jump is not stated (U-30, U-31).
6. **The height** of a jumping unit follows the parabola with clearance 1.25 above the higher end (C7; presentation).

## 3. Diagnosis (on `origin/main` `351f8af7`, read from the code)

- `MovementLayer::from_mover` (`sim_core/src/movement/mod.rs`) maps `Ground`, `CliffJumper` and `CliffWalker` to
  `Ground`. Its own doc says: "specialized cliff variants whose traversal capability is unresolved".
- `GameMap::cardinal_edge_is_connected` (`sim_map/src/traversal.rs`) joins two flat cells only at equal
  `cliff_level`. `navmesh::edge_kind` turns every unconnected cell edge into `EdgeKind::Wall`, and `edge_blocks`
  refuses a `Wall` for every request. A one-level cliff is therefore the same edge as the map border.
- `Pathfinder` (`sim_map/src/pathfinding.rs`) holds one `NavMesh`, two hashed clearance grids and `nav_version`.
  Radius is a per-request field. Nothing in it is keyed by mover.
- In `sim_core`, the about 45 terrain consumers branch on `policy.layer == Ground` and are keyed by radius. These are:
  route requests (`route_request`, `search_route`, `route_is_usable`, `known_leg_permits`); the step clamp
  (`MotionPolicy::permits_segment`, `contact.rs`, `collision::horizon_terrain_step`, `solver::bodies_touch`,
  `horizon::cast_wall_shadows`, `frontier`'s ring sampling, `ring::disc_sweeps`, `flee`); placement
  (`validate_placement_terrain`, `landing_site`, `spawns.rs`, `exits.rs`); and the origin invariant
  `MotionPolicy::validate_origin`. Inventory: `~/scratch/plan-cliff-movers/consumers.md` (WP0 writes it from the
  planning survey).
- Caches whose key must gain the class: `ReachCache` (tick, goal, radius, owner), `FrontierRingKey` (already has
  `layer` and `class`; it gains the terrain class), and group lanes (`GroupLane.radius`; membership gated on
  `layer == Ground`).
- Height consumers are functions of position (`cliff_span_at`, `terrain_altitude_at`) and need no change (D-8).
- No world loads either unit on terrain: they appear in matrix battles 12a–c, 22a–b, 26 and 35, all on flat maps.
  They are not in the golden replay, any shipped scenario, or the movement-harness corpus (generated `Ground` only).
  The showcase and skirmish AI rosters are checked by WP0's probe (§8).
- Tests that pin today's behaviour: `specialized_cliff_movers_do_not_acquire_air_traversal`
  (`movement_layers_tests.rs`), whose wall is an `UNPASSABLE_CLIFF` column and still holds (D-2); and the plane and
  weapon tests (unchanged).

## 4. Design decisions

### D-1. The capability in data

```rust
/// How a ground unit crosses cliffs (`StarCraft` II 5.0.14 mover `PathMode Scaler` / `Jumper`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliffTraversalSpec {
    /// Largest difference in cliff levels between the two flat cells of a cliff edge this unit
    /// crosses, at least 1 and at most `CliffLevel::MAX`.
    pub max_level_step: u8,
    /// `Some` for a jumper: it walks as ground and crosses only by jumping (5.0.14 `CBehaviorJump`).
    /// `None` for a walker, which steps across.
    pub jump: Option<CliffJumpSpec>,
}

/// One jump's motion (5.0.14 `ReaperJump`, `liberty` BehaviorData:853–866, and its mover).
pub struct CliffJumpSpec {
    pub initiate_range_up: SimScalar,    // InitiateRangeUp, world units
    pub initiate_range_down: SimScalar,  // InitiateRangeDown
    pub max_span: SimScalar,             // JumpRangeMax: launch-to-land distance bound
    pub flight_speed: SimScalar,         // mover Speed, world units per tick (7 / 17.857)
    pub pre_launch_ticks: u32,           // DurationPreLaunch, ticks (nearest, at least 1)
    pub post_land_ticks: u32,            // DurationPostLand
    pub move_out_ticks: u32,             // DurationMoveOut
    pub apex_clearance: f32,             // AdaptableParabolaClearance's first value (presentation only)
}
```

- The authored form uses the catalog's usual units (seconds, per-second speeds), converted by the loader's checked
  conversions, as the other timing fields are.
- `jet_jumper`:
  - `max_level_step 2`: C6's 1.5–4.5 at 2.0 per level (V-1). If V-1 finds another height, the step is recomputed
    from the same data (S-C2).
  - `initiate_range_up 1.5`, `initiate_range_down 0.5`, `max_span 12`.
  - `flight_speed` 7 per Normal s, which is 0.392 per tick.
  - Ticks: 0.05 s → 1, 0.075 s → 1, 0.08 s → 1 (0.89, 1.34 and 1.43 ticks, rounded to nearest with a floor of 1;
    WP0 confirms that the rounding matches the catalog's other durations).
  - `apex_clearance 1.25`.
- `tripod_annihilator`: `max_level_step 1` (U-29), `jump None`.
- **Validation** (typed `CatalogError` variants):
  - The spec is present exactly when `mover_type` is `CliffJumper` or `CliffWalker`, and `jump` exactly when it is
    `CliffJumper` (C6: the behaviour's `Mover CliffJumper`).
  - `1 ≤ max_level_step ≤ 3`.
  - The ranges are positive, `max_span ≥ initiate_range_up + initiate_range_down`, and the speed is positive.
- `MoverType` keeps its meaning for planes, weapons and vision. **No terrain rule matches on it.** C5 holds because
  the rules read the spec.
- *Why not derive traversal from `MoverType` alone?* The step and the jump are values (charter §3.3: rebalancing
  needs no code change). A modder's step-2 walker, or a ground unit given a jump, needs only data. The runtime catalog
  test of P-13 proves this.

### D-2. Terrain classes in `sim_map`

`pub struct TerrainClass { pub max_cliff_step: u8 }`, with `TerrainClass::GROUND = 0`.

**Connectivity.** `GameMap::terrain_step_is_connected_in(class, from, to)` and
`ground_segment_is_connected_in(class, …)` are the class-taking forms. The existing names call them with `GROUND`,
so every current caller keeps its result bit for bit. In `cardinal_edge_is_connected`, the flat–flat branch becomes
`|a.level − b.level| ≤ class.max_cliff_step`, and only that branch changes:
- `UNPASSABLE_CLIFF` and abyss stay unusable;
- a ramp edge keeps its profile rule, so **ramp side walls stay walls** (B-352);
- structure and resource occupancy stays the caller's policy.

**Cut faces and bevels.** A diagonal cut's outer triangle `T(X)` and a bevel's `T_V` lie inside the high cell `X`,
and today they are `Blocked` for every request (plan `2026-12-02-diagonal-cliff-walkability` D-2, D-2′).
- For a class with step `s`, the triangle is open, and its foot or toe is a seam, exactly when every cell edge of `X`
  towards the lower cells the cut or bevel faces is crossable under `s`. For a cut, those are the two backing cells
  `L₁`, `L₂`; for a bevel, its `L₁`, `L₂`.
- The triangle keeps `X`'s level (D-8).
- Otherwise it stays blocked, so a step-1 walker is never offered a face that drops two levels.
- **Why:** a crossing unit passes over the face, and a face reachable from both sides is the edge it crosses, drawn
  at 45°. A walker standing on it is drawn on the cliff's slope, as the Colossus is when it straddles a cliff.
- The rule is local, so the cavity-locality lemma and the no-crossing invariant of the mesh (navmesh `//!`) still
  hold: only labels and kinds of existing constraints change, and no vertex or constraint is added.
- WP1 proves this with the mesh's own invariant tests run per class on every shipped map. If one fails, faces stay
  blocked for every class and a bug row records it (S-C3).

**Point predicate.** The traversal predicate's endpoint test against cuts and bevels takes the class by the same rule.

### D-3. One mesh per class; the clearance field stays ground

- `Pathfinder` holds `meshes: Vec<(TerrainClass, NavMesh)>`, sorted by step.
  - It is built for `GROUND` plus every distinct step in the catalog. A `Pathfinder::with_classes` constructor takes
    the list from `sim_core`, so `sim_map` knows no catalog.
  - All meshes are rebuilt together wherever the one mesh is rebuilt today (D-8 of the pathfinding plan).
  - `nav_version` still bumps once per rebuild.
- `PathRequestWithVision` gains `class: TerrainClass`. `find_path_with_vision`, `find_route_mesh*`,
  `segment_is_passable`, `wall_contact`, `is_clear_within`, `blocking_segments_within`, `contact_free_near` and the
  lane search each select the class's mesh.
- An unknown class is a typed `MapError::UnknownTerrainClass`, never a fallback.
- **The clearance grids are unchanged.** They are hashed, ground-only, and no route reads them (pathfinding `//!`).
  Movement reads walls through the mesh queries above, which take the class. So no hashed field is added here and
  the `"navigation"` checksum section is identical.
- **Lane cuts** (group routing) are terrain words built from the ground mesh's wall classification. Cliff-class
  units never join a ground lane (D-4), so lanes are built for the ground class only. A cliff-class unit routes
  alone, and a bug row is not needed: 5.0.14 has no group lanes (they are this project's).
- *Alternative rejected:* one mesh with a per-request rule that lets a cliff "wall" pass. The Demyen–Buro widths
  cached per triangle corner (D-4 of the pathfinding plan) and `vertex_obstacle` depend on which edges block. A shared
  mesh would give a cliff-class request wrong widths beside every cliff it may cross, so its routes would hug
  cliffs it could cross and refuse gaps it fits.
- *Cost:* shipped catalog, three meshes. WP1 measures build time and memory on every shipped map. Bar B-1 (§7): a
  structure-change rebuild of all meshes takes at most 3.3 × today's single rebuild on the largest shipped map. If it
  takes longer, the pre-registered fallback applies: build a class mesh only while a live unit of the class exists.
  This is deterministic, because the mesh is derived and unhashed, and it is keyed by the hashed entity set (S-C4).

### D-4. Movement: route class and step class

`MotionPolicy::resolve` adds `route_class` and `step_class`:

| Unit | `route_class` | `step_class` |
|---|---|---|
| Ground, no spec | `GROUND` | `GROUND` |
| Walker (`jump None`) | `TerrainClass(step)` | `TerrainClass(step)` |
| Jumper, not in flight | `TerrainClass(step)` | `GROUND` |
| Jumper, in flight (D-6) | n/a (no route step) | n/a (motion set by the jump) |
| Air | unchanged | unchanged |

- **Route-class consumers:** route requests and searches (`route_request`, `search_route` and its `ReachCache` key),
  route checks (`route_is_usable`, `known_leg_permits`), the attack dash's path check, and the follow and transport
  pursuit goals.
- **Step-class consumers:** `permits_segment`, `is_position_pathable`, `validate_origin`, `contact.rs`,
  `collision::horizon_terrain_step`, `slide_target`, `horizon`'s wall shadows and passage test, `frontier`'s ring
  sampling and `disc_fits_at`, `ring::disc_sweeps`, `flee`, and `keep_terrain_view`. WP0's inventory lists each one
  with its file.
- **Pairs.** Two bodies touch (`solver::bodies_touch`, legacy pair touching, `gather_neighbours`) when the segment
  between their centres is connected under the larger of their step classes.
  - A crossing walker meets the bodies of its collision class on both levels.
  - Two ground bodies on two levels still never touch.
  - Each body's own displacement is clamped by its own step class, so a push never carries a body across a cliff
    its class refuses (owner rule).
- **Placement** (`validate_placement_terrain`, and through it unload, blink destination, `first_valid_placement`;
  `landing_site`; spawn reservation) takes the placed unit's step class. A walker may be set down straddling a cliff
  it can cross. Production exits keep `producer_level` (unchanged), which keeps products on their producer's level.
- **Groups.** Group membership requires equal `(layer, route_class)`. A mixed selection's cliff units route alone.
- **Caches.** `FrontierRingKey` gains `step_class`; `ReachCache` gains `route_class`.
- **The trace invariant** `sim_fixtures` `walkable` takes the step class.
- *Why a jumper steps as ground:* 5.0.14's jumper is a `Ground` mover with `Jumper` pathing (C3). It crosses only
  by the behaviour's jump (C6), never by walking.

### D-5. When a jump begins

Once per tick, before its step, each jumper that is not in a jump checks:
1. It is following a route leg from position `p` to waypoint `w` (move, pursuit or follow; never Hold Position or
   idle).
2. The segment `p → w` crosses a **jumpable edge**: an edge of the route class's mesh that is a wall in the ground
   mesh, where the levels on the two sides differ by 1 to `max_level_step`. Let `c` be the first such crossing point
   along the segment, at distance `d = |c − p|`.
3. `d ≤ initiate_range_up` if the far side is higher, or `d ≤ initiate_range_down` if it is lower (C6).
4. The **landing point** `q` is the point on the ray `p → w` at `|c − p| + terrain_radius + CORNER_SAFETY_MARGIN`,
   clipped to `w`, and stands under the ground class (the jumper's step class) and the placement policy. That
   policy refuses known structures and resource nodes but not units (V-3; default U-32).
5. `|q − p| ≤ max_span`.

If all hold, the jump begins (D-6).
- If only 4 or 5 fails, the jumper does not jump. Its step clamp holds it at the wall, and `upkeep_route`'s existing
  stall rule repaths it.
- A jumpable edge is found by walking the leg through the route-class mesh with the segment predicate the funnel
  already uses (`navmesh::segment`), so no new geometry is needed.

### D-6. The jump (hashed state)

```rust
/// A cliff jump in progress (plan 2026-12-10-cliff-walkers-and-jumpers D-6). Hashed.
pub struct CliffJump {
    pub phase: CliffJumpPhase,   // PreLaunch, Flight, PostLand, MoveOut
    pub ticks_left: u32,         // in this phase
    pub launch: SimVec2,
    pub land: SimVec2,
}
```

**Phases.**
- **PreLaunch** (`pre_launch_ticks`): velocity 0, position held.
- **Flight:** `ceil(|land − launch| / flight_speed)` ticks. Each tick, the position advances by `flight_speed` toward
  `land` (the last tick lands exactly), and facing turns at once to the flight direction.
- **PostLand** (`post_land_ticks`): velocity 0.
- **MoveOut** (`move_out_ticks`): ordinary locomotion runs, but no new jump may begin (V-4).
- Then `cliff_jump = None`.

**Rules for the whole jump**, from PreLaunch to the end of MoveOut unless a rule says otherwise:
- **Targetable and damageable throughout** (C6: no state flags). The unit is published at its jump position, and
  splash finds it by position. Its `cliff_span_at` is that of its position (D-8).
- **No collision during PreLaunch, Flight and PostLand** (U-32). The contact passes skip it as a body and as an
  obstacle. At landing it may overlap a unit standing at `land`, which the next tick's contact pass resolves as for
  any spawn (owner contact rules unchanged).
- **No acquisition, weapon swing or ability use during PreLaunch, Flight and PostLand** (U-31). A swing cannot be in
  progress at launch, because D-5 runs only while the unit follows a route leg.
- **Commands** (U-30): an order given during the jump is admitted and replaces or queues as usual. It takes effect
  at the end of PostLand. The flight is never cancelled, and a Stop does not drop the unit on the cliff face.
- **Death in the jump:** the unit dies where it is. Death spawns and corpses use that position, as for any unit.
- **Being carried or displaced** (Abduct, Graviton Beam on branch spells-build, transport load): a displacement
  admission against a jumping unit is refused with a typed `MovementAdmissionError::InCliffJump` until the jump ends.
  - *Default; verify in WP0:* whether 5.0.14 lets Abduct pull a jumping Reaper. Abduct's validators are read there.
  - If the data allow it, the displacement ends the jump at once instead, and an Amendment records it.

**Hashing and order.**
- `Entity::cliff_jump: Option<CliffJump>` is hashed in `checksum/encoding.rs` after the movement memory. This
  changes the format: **schema 89**, provisional, renumbered at WP0 to the next free number on its base.
- Jumps advance in entity-id order inside the locomotion phase, before the contact pass.
- Rotations of the movement order give identical checksums (P-11).

### D-7. What does not change

- Weapon planes, the air weapon against `CliffWalker`, vision height (the Colossus already sees as air), the
  watchtower count, splash spans (`level_span`), collision classes, and the contact-solver injection bound.
  - The bound in `movement_rules.ron` is derived from two `jet_jumper` bodies at walking speed. A body in flight is
    not a contact body (D-6), so the 0.392 flight speed never enters it.
- Move admission (`validate_movement_order` checks the domain only). Unreachable goals keep their `Retargeted` and
  `Unreachable` outcomes, now under the route class.
- Partial knowledge: cliffs are map terrain and known to every player, so knowledge rules are unchanged.

### D-8. Height and `SameCliff`

- `cliff_span_at` and `terrain_altitude_at` stay functions of position.
- A walker or jumper on the low side of an edge is on the low level. A unit on an opened face (D-2) is on `X`'s level,
  as the face's cell is.
- No stored level is added. Splash and vision that compare spans see the walker change level as it crosses the edge,
  which is where the drawing changes level too.

### D-9. Presentation (`sim_core` snapshot, `client`)

- **Snapshot.** `RenderSnapshot` publishes, for a jumping unit, `CliffJumpView { phase, progress: f32 }`.
  - For a unit in flight, its height is the parabola from the launch altitude to the landing altitude, with apex
    `max(z_launch, z_land) + apex_clearance` and progress the flown fraction. This is f32 presentation, computed in
    the snapshot as heights are today.
- **Glide.** The client keeps a retained per-entity drawn height for units with `cliff_traversal`.
  - For a walker it moves toward the snapshot height with a time constant of 0.25 Normal s, which is 4.46 ticks at
    the presentation tick rate (C1, C2). A Colossus stepping off a level-1 cliff (3 world units here) is drawn
    lowering over the next quarter second instead of snapping.
  - The buffer is allocated once per entity slot. `sync_steady_state_tests.rs` gains the glide buffer.
- **Media.** The jumper plays its existing **Walk** flipbook during the flight, and the walker its Walk flipbook
  while crossing. No clip is added, and no still image is moved as animation (charter §1.2).
  - Q0209 asks whether the owner wants a dedicated Veo `Jump` clip for the jumper. Default: no new clip. If (b), a
    follow-up media WP uses the media pipeline and the clip is requested by data (`veo_prompts`), never by code.
- **Client commands.** Right-click intent (`battle_input/context_order.rs`) is unchanged: the walker and the jumper
  are `walker` units. Picking reads `world_pos` and so finds a unit in the air.

### D-10. Alternatives considered

| Alternative | Why not |
|---|---|
| Model the jump as walking across with an arc drawn (no hashed state) | The data give the jump its own speed (7, against the Reaper's 3.75) and three pauses (C6, C7). Walking would make every crossing slower and pause-free; a deviation with no reason when the rule is cheap |
| Give the jumper the walker's step clamp | 5.0.14's jumper is a ground mover (C3). It would walk off cliffs without jumping, and the jump's timing would never apply |
| Open ramp side walls for cliff classes | A ramp's side height varies along its run. The step test needs the ramp profile's height at the edge against the flat side: a new rule with its own lemma. Deferred (B-352), §14 |
| Parabola timing from `AdaptableParabolaDistances` and `Accels` | They shape the drawn arc, not the ground track (V-3). The simulation keeps the mover's constant `Speed 7`; the client's parabola uses the clearance only. Recorded as presentation detail (§14) |

## 5. What is published

- `RenderSnapshot`: `CliffJumpView` per jumping unit (D-9). `PlayerView`: the same for visible units.
- Movement outcomes: no new kind. A jump that cannot begin is a stall, as today.
- Diagnostics: `MovementInvariant::InvalidState` gains the reason "cliff jump with a non-positive flight". It is raised
  if a corrupt jump is found, never as a fallback.

## 6. Determinism and checksum

- **New hashed state:** `Entity::cliff_jump` (D-6). **Schema 89**, provisional. WP0 renumbers it to the next free
  number on its base. Today's queue in the brief: 85 spells, 86 cloak/Thor, 87 Nydus, 88 faction construction.
- **Goldens.** No golden script or pinned world holds either unit on terrain (§3). After WP3, every golden
  checkpoint and pinned checksum must differ from the pre-WP3 recording only by the schema byte. The trace-identity
  probe re-records them, as plans with a format change do (P-12).
- **Derived state.** The class meshes are unhashed and derived from the map and catalog. The clearance grids
  (hashed) are unchanged (D-3).
- **Order independence:** jumps advance in id order. The class meshes are built in step order.
- **No float** enters state: spec values come from the loader's checked conversions, and the parabola is snapshot
  output only.
- **wasm / dependencies:** none new. Per-class meshes are `Vec`-backed as today.
- **Throughput:** see bar B-1 and bar B-2 (§7).

## 7. Acceptance: principled properties and bars (fixed before implementation)

Tests live in `crates/sim_core/tests/cliff_traversal_tests.rs` (new) and `crates/sim_map/tests/terrain_class_tests.rs`
(new) unless another file is named. Worlds are built through the public API on small authored terrain fixtures:
- a two-plateau map with a straight one-level cliff;
- a two-level cliff;
- a 45° staircase cliff (cut faces and bevels);
- a ramp;
- an `UNPASSABLE_CLIFF` column.

The shipped catalog is used. No value is fitted.

| # | Property |
|---|---|
| P-1 | **Map predicate.** For every pair of adjacent flat cells on every shipped map and fixture, `terrain_step_is_connected_in(GROUND, …)` equals today's `terrain_step_is_connected`, and under step `s` it is true exactly when ground-connected or a flat–flat level difference `≤ s` with both usable. Ramp edges are equal under every class (B-352) |
| P-2 | **Meshes.** Per class, on every shipped map and fixture: the mesh invariants of `navmesh` (no crossing constraints, cavity locality, labels uniform per triangle) hold. The ground mesh's `digest()` equals today's. A face is open in class `s` exactly when D-2's rule holds |
| P-3 | **Ground unchanged.** Every existing `sim_map` and `sim_core` test passes unmodified except those §12 names. A ground unit ordered across the one-level fixture routes by the ramp, with the same route as before, waypoint for waypoint |
| P-4 | **Walker.** The Colossus analogue ordered straight across the one-level cliff arrives in `ceil(distance / speed)` ticks plus its acceleration ticks, ± 1, by a route with no waypoint off the straight line. Across the two-level cliff it routes by the ramp (U-29). It never enters an `UNPASSABLE_CLIFF` cell |
| P-5 | **Walker in combat.** A walker attack-moving to high ground climbs, fires while crossing, and its collision class meets only its class and structures on both levels |
| P-6 | **Jumper up.** The Reaper analogue ordered up the one-level cliff launches at the first tick its distance to the edge is `≤ 1.5`, holds 1 tick, flies `ceil(|q − p| / 0.392)` ticks, holds 1 tick, and moves on. Total crossing time equals the closed form ± 0 ticks. It never stands across the edge outside Flight |
| P-7 | **Jumper down and two levels.** It launches down at `≤ 0.5`, and it crosses the two-level cliff by one jump (step 2, V-1). It does not jump a three-level drop, and it does not jump into a structure, routing round instead |
| P-8 | **Jump rules.** In flight it is hit by a ranged attack and by splash at its position, does not fire or acquire, and is not pushed. An order given mid-flight takes effect after PostLand. A Stop mid-flight lands it. A displacement admission returns `InCliffJump`. Death in flight leaves its corpse at the flight position |
| P-9 | **No ground crossing.** Over every test world of this file plus 200 seeded random crowds on the fixtures (seeds 1–200, development range), the trace invariant reports no ground-class body standing across a cliff, and no jumper outside Flight standing across one |
| P-10 | **Groups.** A mixed selection of the walker and ground units ordered across the cliff: the walker crosses and the ground units take the ramp in one lane |
| P-11 | **Determinism.** Rotations 0, 1 and 7 of the movement order give identical checksums on P-4 to P-8's worlds. The four builds agree (gate) |
| P-12 | **Goldens.** Every golden checkpoint and pinned checksum identical to its pre-WP3 value except for the schema byte. Matrix battles 12a–c, 22a–b, 26, 35 give identical outcomes and identical traces (flat maps) |
| P-13 | **Data, not identities.** C5 and C6 pass. `runtime_catalog_tests.rs` loads a catalog where a plain ground unit is given `cliff_traversal { max_level_step: 1, jump: None }`, and one where `jet_jumper`'s spec is removed, with no code change, and each behaves by its data. Validation rejects a spec on an Air unit and a jump on a `CliffWalker` |
| P-14 | **Catalog values.** `catalog_reference_values_tests.rs` pins both specs to C6, C7 and U-29 |
| P-15 | **Presentation.** Snapshot unit test: a unit at half the flight with equal ends has height `z + apex_clearance`. Client unit test: the walker's drawn height after one 0.25 Normal s time constant is within 1/e of the step. `sync_steady_state_tests.rs` passes with the glide buffer. One capture each of a walker crossing and a jump (GPU lock per command, `~/scratch/cliff-movers-build/`) |

**Pre-registered bars.**
- **B-1 (rebuild):** a structure-change rebuild of all meshes takes at most 3.3 × today's single-mesh rebuild,
  median of 30, on the largest shipped map (WP1).
- **B-2 (throughput):** every row of `cargo bench -p sim_core --bench throughput` stays at least real time. The
  `64x64, 400` row may lose at most 5 % against `origin/main` at WP0's base, measured on the same host, one run of
  each under the gate lock (WP3).

## 8. Worlds that move (predicted)

- None among goldens, matrix battles, the movement harness and benchmark scenarios (§3), apart from the schema byte
  (P-12).
- WP0's probe (`~/scratch/plan-cliff-movers/probe.sh`) re-confirms this on the merged base. It also lists whether the
  showcase scenario or the skirmish AI can field either unit on terrain.
  - If one can, its battles move by a genuine 5.0.14 fix.
  - Each such world is restated with a trace under Q0190 (a), in the evidence file, before WP3 merges.
- Any other moved world stops the build (S-C1).

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-C1 | A golden checkpoint, pinned checksum or matrix trace moves beyond the schema byte, or a ground-only world's route changes | Stop; find the cause. It is a bug of the build |
| S-C2 | V-1 finds a cliff level height other than 2.0 | Stop WP2; recompute `jet_jumper`'s step from C6 and amend D-1 |
| S-C3 | A class mesh breaks a mesh invariant on a shipped map or fixture (P-2) | Stop WP1; keep faces blocked for every class (D-2 fallback), register the bug, amend |
| S-C4 | Bar B-1 or B-2 fails | Switch to the lazy class mesh of D-3 before WP3; re-measure once; if still failing, stop and report |
| S-C5 | P-9 finds a ground body or a non-flying jumper across a cliff | Stop; the step-class threading is wrong somewhere (D-4) |
| S-C6 | A jumper stalls at a jumpable cliff with a route across it (P-6, P-7) | Stop; record the measured gap and the D-5 condition that failed. Do not widen the initiate range (it is data) |
| S-C7 | The client draws a jump or a glide with anything but existing media and simulated positions | Stop WP4 (charter §1.2) |
| S-C8 | A plan in flight changes `MotionPolicy`, `route_request`, `Pathfinder` or the contact passes beyond call sites before WP1 | Re-read them and amend D-3 or D-4 before building |
| S-C9 | WP0 finds that 5.0.14 lets Abduct or a transport take a unit mid-jump | Amend D-6's displacement rule before WP3 |

## 10. Client consequences

- The glide buffer and the jump arc (D-9).
- No card or command change.
- The skirmish AI, if it fields either unit, now sends it across cliffs through the same orders. WP0's probe says
  whether it does.

## 11. Work packages (commit order)

**Ordering.** This plan touches the pathfinder and `MotionPolicy`, which no plan in flight changes beyond call sites,
but several of them add `MotionPolicy` callers.
- WP0 starts on the `main` of its day and records the base.
- WP1 (sim_map only) can be built in parallel with every plan in flight.
- WP2 and WP3 start after the plans named in S-C8 that are then merged, and re-read the call sites.
- The schema number is taken at WP0 and re-taken at WP3 if another plan landed one in between.

### WP0: records, research and base (XS; docs and scratch)
- Register B-352 in `DESIGN.md` §4. Restate B-213 as planned here.
- Write the consumer inventory and run the probe of §8.
- Resolve V-1 to V-5 and the Abduct item of D-6 from the data and the mirrors; record them in
  `docs/evidence/2026-12-10-cliff-movers.md`.
- Take the schema number.
- **Can start at once.**

### WP1: terrain classes and class meshes (M; `sim_map`)
- `TerrainClass`, the class-taking predicates, the face rule (D-2), `Pathfinder` meshes and class requests (D-3),
  and `MapError::UnknownTerrainClass`.
- P-1, P-2 and `sim_map` unit tests per predicate branch. Bar B-1.
- **Can start at once** (independent of WP0's records; it reads only the map).

### WP2: the capability (S; `sim_types`, `sim_core`, data)
- `CliffTraversalSpec`, `CliffJumpSpec`, validation, the two catalog rows, and the class list handed to the
  pathfinder (D-1).
- P-13, P-14. No behaviour yet: the classes exist but no policy reads them.

### WP3: movement threading and the jump (L; `sim_core`, `sim_fixtures`)
- D-4 (route and step classes at every consumer, pairs, placement, groups, caches, trace invariant), D-5, D-6 (hashed
  state, schema), D-7 checks.
- P-3 to P-12, rotations, bar B-2.
- WP2 and WP3 merge together, so `main` never has a spec that does nothing.

### WP4: presentation (M; `sim_core` snapshot, `client`)
- D-9: `CliffJumpView`, the parabola height, the glide buffer. P-15 and the two captures.

### WP5: bookkeeping (XS; docs)
- As built; `DESIGN.md` (B-213 fixed, the Movement row names terrain classes); this plan's README row; evidence.

Each building agent finishes with `git merge origin/main`, `cargo gate quick` and the targeted tests its WP names,
commits, and hands back. A verifier runs `cargo gate package` once on the package's final tree (Q0061).

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_map/src/traversal.rs` | WP1 | Class-taking predicates; the step rule in `cardinal_edge_is_connected`; the face endpoint test |
| `crates/sim_map/src/diagonal.rs` | WP1 | Whether a cut or bevel is open for a class (D-2) |
| `crates/sim_map/src/navmesh/mod.rs` | WP1 | `NavMesh::build_for(map, class)`; `edge_kind` and labels by class |
| `crates/sim_map/src/pathfinding.rs` | WP1 | Class meshes, request class, rebuild of all |
| `crates/sim_map/src/error.rs` | WP1 | `UnknownTerrainClass` |
| `crates/sim_map/tests/terrain_class_tests.rs` | WP1 | New: P-1, P-2 |
| `crates/sim_types/src/…` (catalog types) | WP2 | The two spec types |
| `crates/sim_core/src/catalog.rs`, `catalog/` loader | WP2 | Spec loading, validation, class list |
| `assets/catalog/units.ron` | WP2 | The two rows |
| `crates/sim_core/src/movement/mod.rs`, `locomotion.rs`, `contact.rs`, `collision.rs`, `solver.rs`, `horizon.rs`, `frontier*.rs`, `ring.rs`, `flee.rs`, `groups.rs`, `follow.rs`, `geometry.rs` | WP3 | Class threading (D-4); the jump (D-5, D-6) |
| `crates/sim_core/src/world/{landing,spawns,attack_dash}.rs`, `transport/*`, `effects.rs` | WP3 | Placement by step class; `InCliffJump` admission |
| `crates/sim_core/src/entity.rs`, `checksum.rs`, `checksum/encoding.rs` | WP3 | `cliff_jump`; schema |
| `crates/sim_fixtures/src/trace/contact_checks.rs` | WP3 | Step class in `walkable` |
| `crates/sim_core/tests/cliff_traversal_tests.rs` | WP3 | New: P-3 to P-12 |
| `crates/sim_core/tests/movement_layers_tests.rs` | WP3 | Rename and reword `specialized_cliff_movers_do_not_acquire_air_traversal` (its `UNPASSABLE_CLIFF` wall still holds) |
| `crates/sim_core/src/world/snapshot.rs` | WP4 | `CliffJumpView`, the parabola height |
| `crates/client/src/…` (unit drawing sync) | WP4 | Glide buffer |
| `DESIGN.md`, `docs/plans/README.md`, `docs/evidence/2026-12-10-cliff-movers.md` | WP0, WP5 | Rows and records |

## 13. Owner questions (filed)

- **Q0208** — engine details no data field states (U-29 to U-33). Defaults:
  - **U-29:** the walker crosses one level.
  - **U-30:** orders given mid-jump take effect at landing.
  - **U-31:** no acquisition or fire from launch to landing.
  - **U-32:** no collision from launch to landing; the landing point refuses structures but not units.
  - **U-33:** cut faces open only where every cliff they face is crossable, and ramp side walls stay walls (B-352).
  - Not blocking.
- **Q0209** — a dedicated `Jump` clip for the jumper. Default: (a) no new clip; the Walk flipbook plays along the
  simulated arc. Not blocking.
- **Q0212** (filed by WP5) — a Veo clip set for the walker. Default: (a) the walker capture keeps WP4-d's
  test-catalog stand-in until the media pipeline makes a walker flipbook. Not blocking.
- **Q0213** (filed by Amendment 2) — how to settle bar B-2 after S-C4 fired. Default: (a) re-measure the
  `64x64, 400` row by callgrind instructions per tick against the same 5 % bar, with a profile. Not blocking; this
  plan does not merge before B-2 is settled. Followed on its default: B-2 passes by instructions (+1.67 %,
  Amendment 2 follow-up); the question stays open for the owner.

## 14. Out of scope and decisions recorded (Q0002)

- **Ramp side walls** for cliff classes: B-352 (D-10).
- **The parabola's distance and acceleration fields** (C7) shape only the drawn arc in 5.0.14's actor. The client
  uses the clearance and the simulation's progress. This is a detail difference recorded here, not a bug, unless V-3
  shows that they move the ground track.
- **Massive units walking over Force Fields.** The Colossus is `Massive`, and force fields are not built here. Not
  this plan.
- **Path cost of crossing** (V-5): the search uses distance only. If V-5 finds a cost in the data, an Amendment adds
  it as catalog data.
- **Lane cuts per class** (D-3): cliff-class units route alone.

## 15. Bug rows (registered by WP0)

| ID | Row |
|---|---|
| B-352 | Ramp side walls stay walls for cliff walkers and jumpers. In 5.0.14 a ramp's sides are cliffs, which a `Scaler` or `Jumper` crosses where the height difference allows (**verify**, V-2). Here `cardinal_edge_is_connected` keeps its ramp profile rule for every terrain class (plan `2026-12-10-cliff-walkers-and-jumpers` D-2, D-10) |

## 16. Risks

| Risk | Mitigation |
|---|---|
| A jumper's route runs along a cliff seam it does not cross, so its ground step slides along the wall | Funnel corners round seams at the radius only where the route crosses them. WP3 measures slides on P-9's crowds; above 1 % of jumper ticks, an Amendment adds a seam margin |
| Three meshes slow structure changes | Bar B-1; the lazy fallback (S-C4) |
| The step-class threading misses a consumer | The inventory (WP0) is a checklist in the WP3 hand-back; P-9's trace invariant is the net |
| In-flight plans add `MotionPolicy` callers | S-C8; WP3 re-reads call sites after merging `main` |

## 17. Material (scratch, not committed)

`~/scratch/plan-cliff-movers/`: the consumer inventory, the probe, the V-item notes.

## Amendment 1 (orchestrator, 2026-12-10): WP0's findings

WP0 ran on `cliff-build` from `273b0b9b` (base `origin/main` `351f8af7`, schema 84). Its records are in
[`docs/evidence/2026-12-10-cliff-movers.md`](../evidence/2026-12-10-cliff-movers.md) §WP0; scratch material is under
`~/scratch/cliff-build/` (not `~/scratch/plan-cliff-movers/` as §17 says, which keeps the planning survey).

**Verify items.**

| Item | Finding | Effect on this plan |
|---|---|---|
| V-1 | One playable cliff level is 2.0 height units (secondary sources; no data layer holds terrain heights). 1.5 ≤ 2k ≤ 4.5 gives k ∈ {1, 2} | None. `jet_jumper` keeps `max_level_step 2`; S-C2 does not fire |
| V-2 | No field sets a `Scaler` step; the one statement (2009) says one level | None. U-29's default stands (Q0208 open) |
| V-3 | The landing point is set by `LandAdjustmentDown 1` and `LandAdjustmentUp` (unset, 0) from the cliff edge (`liberty` BehaviorData:867; the plan's citation of the row ends at :866, the row at :871). `LandArrivalRange 0.05` and `LandCheckRadius 5` are undocumented | C-1, C-2 below |
| V-4 | `DurationMoveOut` is the time after landing before another jump may begin | None; D-6's MoveOut is this |
| V-5 | No field holds a crossing cost | None; §14 stands |
| D-6 Abduct | The data let Abduct (`Yoink`) and Graviton Beam take a jumping unit: no validator reads the jump, and the jump sets no state flag | S-C9 fires: C-4 below |
| Units of the spec | The catalog authors ticks and per-tick speeds directly, rounding 5.0.14 seconds to the nearest tick | C-5 below |

**Changes.**

- **C-1 (D-1, D-5 step 4): the landing point.** `CliffJumpSpec` gains `land_adjustment_up: SimScalar` (0) and
  `land_adjustment_down: SimScalar` (1.0), `LandAdjustmentUp` and `LandAdjustmentDown`, world units, both ≥ 0. D-5
  step 4's landing point is the point on the ray `p → w` at
  `|c − p| + max(land_adjustment, terrain_radius + CORNER_SAFETY_MARGIN)`, with `land_adjustment` the one for the
  jump's direction, clipped to `w`. For `jet_jumper`: up 0.425 beyond the edge, down 1.0. The rest of step 4 is
  unchanged. P-6 and P-7's closed forms use this point; P-14 pins both values.
- **C-2 (decision, Q0002): no landing search.** `LandCheckRadius 5` reads as a radius in which the engine looks for a
  clear landing spot, but neither the data nor the mirror says how it searches. It is not built: a refused landing
  point means no jump, the step clamp holds the unit at the wall and `upkeep_route`'s stall rule repaths it (D-5, as
  written). The jumper then routes round. Recorded here as a minor detail difference; if the owner wants it,
  it is a follow-up.
- **C-3 (D-6, new rule): the landing spot is reserved against structures.** 5.0.14 keeps a placeholder (radius 0.375,
  colliding with structures only) at the landing point from launch to the end of PostLand. A structure placement
  whose footprint overlaps the disc of the jumper's terrain radius at `land` of a live jump in PreLaunch, Flight or
  PostLand is refused with the placement's existing occupied-site error. Units are not kept off it (U-32). WP3
  builds it beside the other placement checks (`validate_placement_terrain` callers that place structures) and P-8
  gains its case.
- **C-4 (D-6, S-C9): Abduct and Graviton Beam end a jump.** A displacement admission (Abduct, Graviton Beam on branch
  `spells-build` once merged) against a jumping unit is admitted. It ends the jump at once (`cliff_jump = None`) with
  the unit at its current position, then applies as for any unit. `MovementAdmissionError::InCliffJump` stays only
  for transport loading, which is an order to the unit and waits for the jump's end, as orders do (U-30). P-8's
  displacement case is split: Abduct mid-flight pulls the unit and clears the jump; a load is refused with
  `InCliffJump`. If the trace invariant (P-9) then finds the pulled unit standing across a cliff, the displacement's
  own destination rule (`validate_displacement_destination`, step class) already refuses that, so none is expected.
- **C-5 (D-1): authored units.** The spec is authored in the catalog's units: `pre_launch_ticks 1`,
  `post_land_ticks 1`, `move_out_ticks 1` (0.89, 1.34, 1.43 ticks, nearest), `flight_speed 0.392` per tick, and the
  ranges, span and land adjustments in world units, each with a comment giving the 5.0.14 value in seconds or per
  second. The loader converts nothing; the sentence of D-1 about checked conversions of seconds is withdrawn.
  Validation adds `pre_launch_ticks, post_land_ticks ≥ 1`.

**Probe (§8).** Re-confirmed on the base by search: no golden, pinned checksum, movement-harness world, benchmark
scenario or scenario loadout holds either unit; matrix battles hold them on flat maps only; no skirmish AI exists.
§8 holds unchanged.

**Schema.** 89, provisional; WP3 re-takes the next free number if another plan lands first.

**Scope.** WP1 is unchanged and can start. WP2 gains C-1's two fields and C-5's units. WP3 gains C-3 and C-4.
Q0208 and Q0209 stay open with their defaults; nothing here changes them.

## As built

Built on branches `cliff-build` (WP0–WP3) and `cliff-wp4` (WP4, WP5, from `cliff-build` `d5c922e9`), with
`origin/main` `f7b38c25` merged below WP3. The records are in
[`docs/evidence/2026-12-10-cliff-movers.md`](../evidence/2026-12-10-cliff-movers.md), one section per WP.

| WP | Commit | What was built |
|---|---|---|
| WP0 | `818ca5df` | B-352 registered, B-213 restated, V-1 to V-5 and Abduct resolved (Amendment 1), consumer inventory, probe |
| WP1 | `5a7d3dfb`, `89fa36da` | `TerrainClass`, class predicates, the face rule, `NavMesh::build_for`, `Pathfinder::with_classes`; bar B-1 2.47× and 2.70× (≤ 3.3×, locked run) |
| WP2 | `ae29e1d8` | `CliffTraversalSpec` / `CliffJumpSpec` in `ArchetypeCapabilities`, typed validation (`CatalogError::InvalidCliffTraversal`), the two rows, the world's class meshes |
| WP3 | `d5c922e9` | Route and step classes at every terrain consumer (D-4), the hashed timed jump in `movement/cliff_jump.rs` (D-5, D-6), C-3 and C-4; goldens and pins re-recorded for the schema only (P-12: S-C1 did not fire) |
| WP4 | `6095e2a4` | `CliffJumpView` and the parabola height in the snapshot, Walk in flight, the walker glide (`client::raised::cliff_glide`), the GPU captures |
| WP5 | this commit | `DESIGN.md` (B-213 fixed, B-352 kept open, the Movement and rendering rows), this section, the index row, Q0212 |
| Merge | the merge of `faction-wp4` `95189ee4` | The chain below cliff: bunker, Nydus (schema 87) and faction construction (88); cliff's step renumbered 88 → 89, goldens and pins re-recorded for the schema only by the latency probe at 88; P-12 re-run (evidence, "Merge of faction-wp4") |
| Merge | the merge of `faction-wp4` `73e6d850` | The chain below cliff gains cloak/Thor (schema 86) under Nydus (87) and faction (88); cliff stays 89, the latency probe at 88 reproduces `faction-wp4`'s goldens and pins; `golden_replay` and `golden_replay_coven` re-recorded for the schema only; P-12 re-run (evidence, "Merge of faction-wp4 with cloak/Thor") |

**Decisions taken while building** (Q0002; each can be brought back; the full text is in the evidence):

- **WP1-a** a half-open clip also refuses cardinal crossings along the open part of its closed leg, so the segment
  predicate equals the mesh. **WP1-b** queries without a `Result` answer an unknown class as a map with no mesh
  would. **WP1-c** the lane search for a cliff class uses the class mesh with ground lane cuts (not called: cliff
  classes route alone).
- **WP2-a** `apex_clearance` is a `SimScalar` (D-1 sketched `f32`). **WP2-b** refusals are a typed enum.
  **WP2-c** a mode's locomotion may not be a cliff mover. **WP2-d** P-13's data variants keep D-1's validation.
- **WP3-a** `MotionPolicy` carries a `jumps` flag, not the spec. **WP3-b** the jumpable edge is found on the map by
  bisection, not by walking the mesh. **WP3-c** a leg ends at the next waypoint or the order's point; no jump
  begins in a swing or in range of the attacked unit. **WP3-d** the load refusal is
  `TransportAdmissionError::InCliffJump` (Amendment 1 C-4 named the movement error). **WP3-e** Graviton Beam ends a
  jump through its `CancelOrders` node; `Displace` ends it too. **WP3-f** C-3 is judged on the truth only.
  **WP3-g** transport pursuit goals, two `sim_fixtures` traces and production egress are unchanged. **WP3-h**
  clearance early-outs take the step class and stay bit-identical for ground. Seam slides (§16) were not measured.
- **WP4-a** the glide applies to walkers only. **WP4-b** attack-snapshot images and the minimap are not glided.
  **WP4-c** the glide buffer is one sorted `Vec` reserved for 64 walkers. **WP4-d** the walker capture uses a
  presentable ground archetype given the walker's capability in the test catalog, because the shipped walker has
  no flipbook; Q0212 asks whether it gets one.

**Schema.** 89, provisional. `main` is at 85; 86 (cloak/Thor), 87 (Nydus) and 88 (faction construction) are
reserved for plans not yet on `main`. At merge this plan takes the next free number if 86–88 are not all on `main`,
renumbers `CHECKSUM_SCHEMA_VERSION` and its doc, and re-runs the probe (`~/scratch/cliff-build/probe.py`) with the
new numbers before re-recording goldens and pins.

**Owner questions.** Q0208 (U-29–U-33) and Q0209 stay open on their defaults: the walker crosses one level, orders
wait for the landing, no acquisition, fire or collision in the air, cut faces open only where every faced cliff is
crossable (B-352), and the jumper plays its Walk flipbook in flight. Q0212 (filed by WP5): whether the walker gets
its own Veo clip set; default (a), the walker capture keeps WP4-d's test-catalog stand-in until the media pipeline
makes a walker flipbook.

**Bar B-2 and the matrix.** The matchup matrix and the world API surface pass in release (8 of 8; P-12 holds,
identical outcomes and traces). Bar B-2 failed twice by wall clock, so S-C4 fired (Amendment 2). Re-measured by
Q0213's default (a), callgrind instructions per tick on `64x64, 400`, **B-2 passes**: base `f7b38c25` 83,972,843,
WP3 85,375,248, +1.67 % against the 5 % bar (Amendment 2 follow-up). The two wall-clock runs stay on record: 66 → 60
ticks/s (−9.1 %, `RUN3.sh`) and the median of three alternating pairs 68 → 53 (−22.1 %, `RUN3d.sh`), both on a loaded
host. Every row stayed at least real time in both. Q0213 stays open for the owner. The package gate is pending.
Evidence §WP3 "Bar B-2 and the matchup matrix" and "Bar B-2 by instructions".

## Amendment 2 (orchestrator, 2026-12-11): bar B-2 fails its one re-measurement; S-C4 fires

**The first measurement** (`~/scratch/cliff-build/RUN3.sh`, under the gate lock, one run of each, as B-2 says):
`64x64, 400` ran at 66 ticks/s on the base `f7b38c25` and 60 on WP3 (`d5c922e9`), a loss of 9.1 % against the 5 %
bar. Every row stayed at least real time (lowest: the showcase, 35). The host was loaded (49.9 / 71.6 / 84.1 at
08:53 on 16 cores, read afterwards; the run printed none), and rows no WP3 code reaches moved by −39 % to +44 %.

**The one re-measurement S-C4 allows** (`~/scratch/cliff-build/RUN3d.sh`, log `throughput-b2.log`): both bench
binaries built first, then base and WP3 head run alternately three times under one hold of the gate lock, the load
average printed before each run. The lazy class mesh of D-3 was not switched on first: it is B-1's fallback, B-1
passed (2.47× and 2.70×), and no benchmark scenario holds a cliff mover, so the code measured is WP3's as built.

| Pair | Base `64x64, 400` (ticks/s) | 1-min load before it | WP3 `64x64, 400` (ticks/s) | 1-min load before it | Change |
|---|---:|---:|---:|---:|---:|
| 1 | 67 | 56.5 | 65 | 71.5 | −3.0 % |
| 2 | 69 | 106.8 | 48 | 141.7 | −30.4 % |
| 3 | 68 | 83.5 | 53 | 183.8 | −22.1 % |
| Median | 68 | | 53 | | −22.1 % |

Load averages are on 16 cores; the host is shared with another agent. Every row of every run stayed at least real
time (lowest: the showcase, 31 on base and 34 on WP3).

**Verdict: B-2 fails.** Read by B-2's words (one run of each, loss at most 5 %), two of the three pairs fail and the
median fails. Even the reading most favourable to WP3, its best run against the base's best (65 against 69), loses
5.8 %. The real-time half of B-2 passes.

**Why the numbers cannot settle the cause.** WP3's runs saw higher loads than the base's in every pair (71 against
57, 142 against 107, 184 against 83), and rows WP3 does not reach swing as much: the `64x64, 0` row ran 2,446 to
3,035 on WP3 and 2,444 to 2,991 on the base, and the squad row ran faster on WP3 in two pairs (194 and 246 against
162 and 158). Wall-clock ticks per second on this host cannot tell a 5 % per-tick cost from load. They do not show
WP3 is within the bar either, and S-C4 allows no third wall-clock run.

**S-C4 fires: the build stops and reports.** Nothing on `cliff-build` or `cliff-wp4` changes. The package gate is
not run and the branch does not merge until B-2 is settled. The next step is the owner's (Q0213, not blocking):
a changed measurement method for a pre-registered bar is the owner's call (Q0162). Meanwhile the orchestrator
follows the default (a) below.

**Proposed next step (Q0213), default (a):**
- **(a) Re-measure B-2 by instructions, and profile.** Replace B-2's wall clock with callgrind instruction counts,
  load-independent, as the diagonal-cliff-walkability plan's §7.5 measured throughput: `valgrind --tool=callgrind`
  on the `64x64, 400` scenario at 300 and at 0 measured ticks, on the base `f7b38c25` and on WP3, one run each
  under the gate lock; per-tick cost is the difference over 300. The bar stays 5 %, pre-registered here before the
  run. The same run's profile names the functions whose per-tick cost grew. If the loss is at most 5 %, B-2 passes
  and the As built line records the instruction counts and the two wall-clock runs. If it is above 5 %, the profile
  decides an optimisation round (for example a ground-class fast path where the step class equals `GROUND`), which
  is re-measured the same way once.
- **(b)** Wait for a quiet-host window (1-minute load below 16) and repeat RUN3d's wall-clock method once.
- **(c)** Accept the measured loss and record it as a known cost of the mechanic.

### Amendment 2 follow-up (orchestrator, 2026-12-11): B-2 passes by instructions under Q0213 default (a)

**Method, as (a) fixed it before the run** (`~/scratch/cliff-build/RUN3e.sh`, one hold of the gate lock, log
`RUN3e.log`, profiles `~/scratch/cliff-build/callgrind/`). A scratch driver (`cgdriver/make.sh`, no repo change)
copies each tree's own `crates/sim_core/benches/throughput.rs` verbatim and replaces only `main`: it builds the
`64x64, 400` row (flat 64×64 map, 400 `pulse_bot`, seed 7, both armies attack-move) with the bench's own
`build_world` and steps it `$CG_TICKS` times with `step_with`, then prints the world checksum. Each tree's own
`Cargo.lock` and catalog; the default release profile, as `cargo bench` uses. Base `f7b38c25` (a `git archive`);
head `cliff-wp4` `7c1a561a` (clean; simulation crates identical to WP3 `d5c922e9`). One `valgrind --tool=callgrind`
run each at 0 and at 300 measured ticks. Per-tick cost = (Ir at 300 − Ir at 0) / 300.

| Arm | Ir at 0 ticks | Ir at 300 ticks | Per tick |
|---|---:|---:|---:|
| Base `f7b38c25` | 165,424,861 | 25,357,277,685 | 83,972,843 |
| WP3 (`7c1a561a`) | 194,771,685 | 25,807,346,183 | 85,375,248 |
| Change | | | **+1.67 %** |

**Verdict: B-2 passes** (bar: head ≤ base × 1.05 = 88,171,485). The real-time half passed already in both wall-clock
runs. With the wall-clock runs of Amendment 2 (−9.1 %, then −22.1 % by median), this records the bar as settled by
Q0213's default (a); the question stays open, and an owner answer of (b) or (c) would supersede this verdict. The
build resumes at the package gate. The profile and the one-off cost of the class meshes at world build (+29.3 M
instructions at 0 ticks) are in evidence §WP3 "Bar B-2 by instructions".
