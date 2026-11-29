# Unified SC2 Horizon Crowd, Combat & Push-Priority Movement (`UnifiedSC2Horizon`)

**Status:** Done (WP1–WP8 built and verified across Development `1..=1,000`, Acceptance `300,001..=301,000`, and Held-Out `9,100,001..=9,101,000`)
**Companion Evidence & Reference Study:** [docs/evidence/2026-11-28-unified-crowd-horizon.md](../evidence/2026-11-28-unified-crowd-horizon.md) and [docs/evidence/unified-crowd-horizon/](../evidence/unified-crowd-horizon/)

---

## 1. Purpose, Scope & StarCraft II Alignment

### 1.1 Problem Statement
Earlier local-movement iterations in `sim_core` hit coupled failure modes when evaluated across combat concaves, narrow chokes, hold-position plugs, and mixed-priority crowds (documented in `DESIGN.md` §4 under `B-103`, `B-192`, `B-193`, `B-219`, `B-220`, `B-225`, and `B-241`):

1. **Euclidean Centre & Single-Target Ring Fixation (`B-192`):** Under `MovementPipeline::Solver`, an `AttackMove` unit acquires the nearest visible enemy (`AttackOrigin::Acquired`) and aims only at that single enemy's engagement ring. When the vanguard enemy's ring fills (`RingAim::Stand`), rear melee and ranged units stand idle behind the front column even when adjacent enemies 1.5 world units away have completely open arcs (`28_100_lings_vs_10_immortals`, `S02`, `S09`, `S20`).
2. **Single-Threat TTC Intent Blindness:** `intent_heading` (`crates/sim_core/src/movement/intent.rs`) inspects only a single time-to-collision partner and injects full-speed steps directly into unpushable fronts (`HoldPosition` barriers `S07`, attacking ranks `S03`, U-pockets `S15`, 4-way crossings `S17`).
3. **Standby Outer-Row Ring Self-Shadowing (`S22`):** Units waiting 1.0–1.8 world units outside a melee ring cast wide angular shadows onto `R_eng` if not filtered to the tight melee engagement band, prematurely cutting outer-ring capacity in half during 360° surrounds.
4. **Outer-Unit Choke-Shoulder Wall Grinding (`B-241`, `S04`, `S05`, `S24`):** Units starting aligned with a narrow gap receive a straight-line route (or hold an un-rechecked first leg for `ROUTE_CHECK_PERIOD = 8` ticks). When lateral crowd separation pushes outer units behind a choke lip, normal wall projection (`slide_along_wall`) cancels forward velocity without routing around the shoulder corner.
5. **Crowd-Crush Tunneling & Attacker Band Shoving (`B-193`, `B-219`, `B-220`, `B-225`, `S13`):** Averaging soft friendly separation with enemy or anchored contacts in a single Jacobi pass allows dense friendly crowds (e.g. 24 Zerglings pressing a 1-Zealot `HoldPosition` wall-off plug) to shove engaged attackers out of band or pop through narrow plugs unless followed by a pure-Jacobi unilateral hard-clamp pass referencing tick-start orientation.

### 1.2 StarCraft II (Patch 5.0.14) Citations & Owner Decisions
- **Push Priority (`CUnit::PushPriority`, LotV 5.0.14 `UnitData`):** StarCraft II resolves friendly contact asymmetrically when `PushPriority` differs and treats `HoldPosition` (`AbilCmd HoldFire / HoldPos`) as unpushable by all movers regardless of priority.
- **Shipped Catalog Policy (Owner Instruction):** Shipped archetypes in [units.ron](../../assets/catalog/units.ron) retain `push_priority: 10` for now, giving crisp **StarCraft: Brood War-style firm firing lines** among equal-priority units (`0.000` front-rank shove, `S03`), while the engine implements the **full SC1 + SC2 hierarchical push-priority matrix** so any unit authored with `push_priority > ally.push_priority` (e.g. `20` vs `10`) plows cleanly through attacking, moving, or idle lower-priority allies (`S11`, `S12`) while still respecting friendly `HoldPosition` (`S07`, `S13`). Both regimes are verified thoroughly in unit and integration tests.
- **Pursuit & Leash Constants:** Automatic chases respect `AcquireLeashRadius = 21` (`pursuit.leash_extension` in [movement_rules.ron](../../assets/catalog/movement_rules.ron)), `Follow` orders respect `FollowRangeSlop = 1` (`pursuit.follow_range_slop`), ground units meet walls/structures/resources at `terrain_radius = min(InnerRadius, Radius)` and other bodies at `collision_radius`, and sanctioned deviations in [0052-sanctioned-sc2-deviations.md](../questions/closed/0052-sanctioned-sc2-deviations.md) (`S-7` group lane homotopy, `Q0089` full-ring standby without stall drop) remain intact.

---

## 2. Architectural Decisions

### D-1 — `MovementPipeline::Horizon` as Shipped Default
`MovementPipeline` in `crates/sim_core/src/catalog/movement_rules.rs` gains a fourth variant `Horizon`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MovementPipeline {
    Legacy,
    Solver,
    Gated,
    Horizon,
}
```

- `assets/catalog/movement_rules.ron` switches `contact.pipeline` from `Solver` to `Horizon`.
- **Why a dedicated variant instead of overwriting `Solver` in place:**
  - Every production entry point (`client`, scenarios, `showcase.ron`, `golden_replay_tests`, `sc2_battle_benchmarks_tests`, `sc2_who_wins_matchup_matrix_tests`, `skirmish_match_tests`, `movement_contact_tests`, `wall_contact_tests`, `push_priority_tests`, `follow_order_tests`, `route_following_tests`, `group_routing_tests`, `structure_contact_tests`, `terrain_radius_tests`, `hull_turning_tests`, and the new `unified_crowd_horizon_tests`) loads the shipped `movement_rules.ron` and runs `Horizon` (`UnifiedSC2Horizon`) end-to-end.
  - Existing white-box regression tests in `solver_pipeline_tests.rs` and `contact_solver_tests.rs` that explicitly construct `MovementPipeline::Solver` or `MovementPipeline::Gated` (such as `contact_shares_answer_the_push_table` and `an_idle_friend_is_pushed_along_the_line_of_centres`, which explicitly prohibited lateral lane-parting under `Solver`) remain valid and green without weakening historical solver invariants, while `the_shipped_rules_run_the_solver_pipeline_since_the_switch_over` is updated to assert `MovementPipeline::Horizon`.
  - Cross-pipeline behavioral suites (`collision_class_tests.rs`, `stutter_step_tests.rs`, `weapon_validation_tests.rs`, `hidden_harvester_tests.rs`, `checked_movement_tests.rs`, `collision.rs` unit tests, `target_acquisition.rs` unit tests) add `MovementPipeline::Horizon` to their pipeline arrays, and `sim_fixtures::harness` / `sim_fixtures::trace::crowd` accept `"horizon"` for A/B diagnostics.

### D-2 — Exact Fixed-Point Circle Algebra & Zero Steady-State Allocations
- **Charter Check C7 (Zero Floats):** No `f32` or `f64` appears anywhere in `crates/sim_core/src/movement/**` or `crates/sim_map/src/**`. All coordinates use `SimScalar` (signed Q32.32) and `SimVec2`; all bearings and angular intervals use `SimAngle` (`u16` binary angles, `65_536` units per full turn, exact modular wrapping at `0` / `360°`); squared distances and accumulator sums use `i128` / `u128`.
- **Exact Inverse-Sine Helper (`asin_angle`):**
  For `0 <= num` and `0 < den`:
  - Let `n = u128::try_from(num.raw().max(0)).unwrap_or(0)` and `d = u128::try_from(den.raw().max(1)).unwrap_or(1)`.
  - If `n >= d`, return `SimAngle::DEG_90.raw()` (`16_384`).
  - Otherwise compute `adj = (d * d - n * n).isqrt()` (guaranteed `< d <= i64::MAX as u128`) and return `SimAngle::atan2(num, SimScalar::from_raw(adj as i64)).raw()`.
  - Uses `sim_types`'s monotonic 14-step LUT binary search in `SimAngle::atan2(y, x)` — zero floats, zero division overflow, deterministic to 1 binary angle unit (`0.0055°`).
- **Zero Per-Tick Heap Allocations:**
  - Circle interval union and complement (`FreeArcList`) operate on stack arrays (`[(u32, u32); 64]`, 512 bytes on the stack) for up to 32 angular blockers, spilling only to a reusable `Vec<(u32, u32)>` inside `MovementWorkspace` if a single body ever has >32 simultaneous angular blockers.
  - Nearby NavMesh wall contacts and per-body Jacobi accumulators live in retained `Vec` buffers inside `MovementWorkspace` and `ContactSolver`, verified by `sync_allocation_count_tests.rs` and `sync_steady_state_tests.rs`.

### D-3 — Strict Permutation Invariance (`PermDiff == 0`)
- **Phase 5 (`step_movement_and_steering`):** Every unit reads neighbor positions, velocities, radii, push priorities, orders, and `attacking_at_start` strictly from the immutable tick-start snapshot (`self.movement.tick_start`, `self.movement.obstacles`, `self.movement.attacking_at_start`).
- **Phase 6 (`resolve_collisions_and_push` under `Horizon`):**
  - **Sub-pass A (Hierarchical Jacobi + Lateral Parting):** Pairs are visited in canonical `(low_id, high_id)` order (`EntityId` ascending). Per-body displacements accumulate into `(dx_raw: i128, dy_raw: i128, count: u32)` before dividing and clamping onto `pre_pos`, so pair-visitation order cannot even change intermediate saturation or rounding.
  - **Sub-pass B (Pure-Jacobi Unilateral Hard Clamp + Wall Settle):** Every body computes its unilateral clamp starting strictly from `pre_pos` (the output of Sub-pass A), iterating candidate spatial-grid neighbors sorted by `EntityId`, followed by `terrain_step` / `settle_on_terrain` referencing `tick_start`.
- Consequently, `world.set_movement_order_rotation(offset)` produces **bit-for-bit identical** entity positions, headings, orders, and world checksums across all `offset` values.

### D-4 — Unified SC1 + SC2 Push-Priority Matrix

Define `is_unpushable_by(target, target_attacking, pusher)` on tick-start snapshot state:
1. `target.owner != pusher.owner` (enemy body), OR
2. `target.holds_ground` (`HoldPosition`, immobile structure/sieged unit, or `unpushable` flag — **holds even if `pusher.push_priority > target.push_priority`**), OR
3. `target.push_priority > pusher.push_priority`, OR
4. `target.push_priority == pusher.push_priority && target_attacking` (equal-priority attacker anchored in its weapon band or actively winding up / cooling down in range).

| Mover $i$ vs Neighbor $j$ | Phase 5: Polar Horizon Shadow on $i$ | Phase 6 Sub-Pass A Shares $(w_i, w_j)$ | Lateral Parting on $j$? | Sub-Pass B Hard Clamp on $i$? |
|---|---|---|---|---|
| **Enemy (`owner_i != owner_j`)** | Hard shadow (exempt when $j$ is $i$'s close melee target) | Stationary/attacking/holding $j$: `(1, 0)`; both moving: speed-proportional | Never | Yes (unilateral if $j$ stationary/holding/attacking; symmetric midpoint if both moving) |
| **Friendly `HoldPosition` / Immobile** | Hard shadow (even if `prio_i > prio_j`) | `(1, 0)` (`0.000` drift) | Never | Yes (`i` clamped outside `r_i + r_j` using tick-start fallback normal) |
| **`prio_i > prio_j` (Non-holding Ally)** | **Zero shadow** + `1/2` speed throttle while overlapping ahead | `(2/25, 23/25)` = `(0.08, 0.92)` | **Yes** ($\perp \hat{\mathbf{v}}_i$, deterministic `EntityId` tie-break) | No (`j` yields to `i`) |
| **`prio_i == prio_j` & $j$ Attacking** | Hard shadow | `(1, 0)` (`0.000` shove on firing line) | Never | Yes (`i` clamped outside $j$'s disc; zero radial shove on $j$) |
| **`prio_i == prio_j` & $j$ Idle / Resting Follow** | **Zero shadow** | `(3/25, 22/25)` = `(0.12, 0.88)` | **Yes** ($\perp \hat{\mathbf{v}}_i$) | Only if terrain holds $j$ immobile (`B-220` transfer) |
| **`prio_i == prio_j` & Both Moving** | Co-moving (`cos > 7/20`): ignored; oncoming/crossing (`cos < 3/20`): asymmetric right-hand rotary shadow | `(1/2, 1/2)` | No | Only if terrain holds partner immobile |
| **`prio_i < prio_j` (Light vs Heavy)** | Hard shadow (widened to `1.15 * (r_i + r_j)` if heavy is stationary or approaching) | `(23/25, 2/25)` (or `(1, 0)` if heavy holding/attacking) | Never | Yes if heavy is stationary/holding/attacking |

### D-5 — Subtle `sim_core` Subsystem Interactions Preserved
1. **Air Units (`MovementLayer::Air`, `CollisionClass::AIR`, `flying_escorts`):** Air units skip all ground NavMesh `segment_is_passable`, `blocking_contacts_within`, and `settle_on_terrain` calls; they clamp only to map bounds (`policy.contains`) and shadow/collide solely against bodies where `b.policy.class.touches(a.policy.class)`.
2. **Collision Classes & Cliff Separation (`CollisionClass::touches`, `tall_walker`, `BURROWED`, `is_hidden`, `foundation`):** Horizon scans, frontier ring scans, chord-occlusion counts, and both solver sub-passes query only `self.movement.grids[class.index()]` and gate every pair with `!b.ghost && !b.foundation && a.class.touches(b.class) && bodies_touch(&self.map, a, b)` so units across a cliff edge or in disjoint collision classes never shadow or push each other.
3. **`turn_before_move` (`HullGate` in `locomotion.rs`):** `polar_horizon_heading` computes the desired displacement vector, and `gate_step_by_facing` runs afterward unchanged: if `actor.heading.diff(step_dir) > turn_rate`, the unit rotates in place with `velocity = SimVec2::ZERO`. Phase 6 contact displacements never alter `actor.heading` and are never gated by hull facing.
4. **`Follow` Order (`locomotion/follow.rs`) & `Flee` (`movement/flee.rs`):** Resting followers report `stands_idle() == true` and are smoothly parted (`3/25, 22/25`) without losing `follow_rest`; active followers steer via `polar_horizon_heading` with `ignored = Some(target)` and `brake_for_rests`. `Flee` issues `UnitOrder::Move`, automatically inheriting horizon steering and choke-corner unwrap.
5. **`RouteGroup` Homotopy Lanes (`movement/groups.rs`) & Braking (`braking_speed`):** `upkeep_route` continues to invoke `GroupedSearch::decide` for grouped `Move` / `AttackMove` commands (`S-7`), and `MotionEntry::step` (accelerated + braked speed budget) feeds `polar_horizon_heading` as the per-tick step magnitude.
6. **Spillover Retargeting (`AttackOrigin::Acquired` vs `AttackOrigin::Explicit`):**
   - `AttackOrigin::Explicit` (player focus-fire right-click / `A`-click on a unit, `S14`): **never** switches targets; wraps around blocking front-screen enemies onto the explicit target's open engagement ring.
   - `AttackOrigin::Acquired` (auto-acquired during `AttackMove`, `Follow(AcquireMove)`, or idle scan, `S02`, `S09`, `S20`, `B-192`): evaluates visible, weapon-valid enemy candidates within `AcquireLeashRadius` (`21`) of `chase_started_at`, scoring travel distance + current-target stickiness hysteresis (`-0.45` world units) + chord-blocker cost + pocket-occlusion penalty, and updates the front `UnitOrder::AttackTarget { target, origin: AttackOrigin::Acquired }` when an adjacent enemy offers a substantially cleaner open arc while the current target's ring is saturated or occluded.

---

## 3. Checksum Schema & Golden Replay Impact

- `MovementMemory` (`crates/sim_core/src/entity.rs`) gains `pub side_pref: i16` (signed Q10 preference in `[-1024, 1024]`, initialized to `0` and reset in `MovementMemory::restart()`, decayed per tick by `(i32::from(side_pref) * 4 / 5) as i16` when unobstructed and nudged toward `+1024` CCW / `-1024` CW when turning around a horizon shadow).
- `crates/sim_core/src/checksum/encoding.rs` hashes `entity.movement.side_pref` immediately after `side_left`.
- `CHECKSUM_SCHEMA_VERSION` in `crates/sim_core/src/checksum.rs` increments from `63` to `64` (or next free integer if another branch merges first).
- Because `pipeline: Horizon` is the active shipped pipeline, `golden_replay.ron` and `golden_replay_orders.ron` move both by schema header and by simulation trajectories, and are re-recorded once in `WP5` with the mandatory four-target determinism proof (`debug`, `release`, `wasm32-wasip1`, plus `cargo check --target wasm32-unknown-unknown -p sim_core`).

---

## 4. Work Packages

Every production function across all work packages must stay strictly **<= 100 lines** (`clippy::too_many_lines`, Charter Check C8), carry `//!` module docs (Check C4) and `///` rustdoc comments on public items, use zero `.unwrap()` and zero `let _ =` on fallible results (Check C12), and avoid `HashMap`/`HashSet`/clocks (Check C9).

---

### WP1 — Circle Interval Algebra, `sim_map` Local Wall Contacts & Schema 64

**Goal:** Build the exact fixed-point angular math, stack-allocated circle interval complement, `sim_map` local wall-edge query for ground horizon shadows, `MovementPipeline::Horizon` catalog plumbing (initially latent while `movement_rules.ron` still reads `Solver` until `WP4`), and `MovementMemory::side_pref` (Schema 64).

#### Files to Modify / Create
1. `crates/sim_map/src/navmesh/segment.rs`, `crates/sim_map/src/navmesh/search.rs`, `crates/sim_map/src/pathfinding.rs`:
   - Add `Pathfinder::blocking_contacts_within(&mut self, map: &GameMap, request: &PathRequestWithVision<'_>, point: SimVec2, out: &mut Vec<WallContact>)`:
     - Uses the exact same allocation-free `SegmentScratch` flood as `nearest_blocking_point` (`segment.rs:404`), pushing one `WallContact { point, distance_sq, normal }` per blocking triangle edge within `request.radius` of `point`.
     - Sorts `out` by `(c.point.x.raw(), c.point.y.raw(), c.normal.x.raw(), c.normal.y.raw())` and deduplicates coincident wall points so results are 100% deterministic and independent of CDT triangle numbering.
   - Add `blocking_contacts_within_exhaustive` (`#[must_use]`, test/reference helper) and unit + property tests in `crates/sim_map/src/navmesh/segment.rs` and `crates/sim_map/tests/wall_contact_tests.rs`.
2. `crates/sim_core/src/movement/concave.rs` & `crates/sim_core/src/movement/math.rs`:
   - Add `pub(crate) fn asin_half_angle(num: SimScalar, den: SimScalar) -> u16` (exact `u128::isqrt` + `SimAngle::atan2` helper).
   - Add `FreeArc` (`pub start: u32, pub end: u32` on `[0, 65536)` after splitting wrap-around blocked intervals) and stack-backed `FreeArcList` (`arcs: [(u32, u32); 64], len: usize`):
     - `pub(crate) fn subtract_intervals(blocked: &[ArcInterval], workspace_scratch: &mut Vec<(u32, u32)>) -> FreeArcList`
     - `pub(crate) fn total_free_units(&self) -> u32` (exact sum of `end - start` in `0..=65536`, giving open-ring fraction without floats).
     - `pub(crate) fn closest_angle_with_margin(&self, desired: SimAngle, max_margin: u16, side_pref: i16, right_bias: i32) -> Option<(SimAngle, i16)>`:
       - If `desired` lies inside a free arc `[a, b]` with clearance `>= max_margin` from both ends, returns `(desired, decayed_pref)`.
       - Otherwise evaluates both shrunk endpoints `a + margin` and `b - margin` (`margin = max_margin.min(((b - a) * 7 / 20) as u16)`) across every free arc, scoring integer binary-angle cost `|turn| * 1024 - i32::from(side_pref) * sign(turn) * 140 + if turn < 0 { right_bias } else { 0 }` (ties broken clockwise, matching `choose_slot`), returning `(best_angle, updated_side_pref)`.
3. `crates/sim_core/src/catalog/movement_rules.rs`:
   - Add `MovementPipeline::Horizon`; `runs_solver(self)` returns `true` for `Solver | Gated | Horizon`; add `runs_horizon(self) -> bool`.
4. `crates/sim_core/src/entity.rs`, `crates/sim_core/src/checksum.rs`, `crates/sim_core/src/checksum/encoding.rs`:
   - Add `pub side_pref: i16` to `MovementMemory` (`0` default, reset to `0` in `MovementMemory::restart()`).
   - Encode `entity.movement.side_pref` in `encoding.rs`; bump `CHECKSUM_SCHEMA_VERSION` to `64` and update schema-pinning unit tests in `checksum.rs`.

#### WP1 Unit & Property Tests
- Property test in `concave.rs`: for random sets of 0..24 `ArcInterval`s on `S^1`, `FreeArcList::subtract_intervals` agrees at every sampled `SimAngle` with `!is_free`, `total_free_units` is invariant under permutation of `blocked`, and `asin_half_angle` is monotonic and within `<= 2` binary units of `sin`.
- Property test in `crates/sim_map/tests/wall_contact_tests.rs`: `blocking_contacts_within` matches `blocking_contacts_within_exhaustive` on seeded maps with cliffs, ramps, and structures.

---

### WP2 — Open-Arc Engagement Frontier, Lead Prediction & Spillover Retargeting

**Goal:** Implement `crates/sim_core/src/movement/frontier.rs` (wired into `prepare_movement_snapshot` and `prepare_pursuit` when `pipeline == MovementPipeline::Horizon`) so combat swarms bloom into concaves, wrap moving targets, respect tight outer melee rings (`S22`), never retarget explicit snipes (`S14`), and spill over from saturated/occluded vanguard targets onto adjacent open enemies (`S02`, `S09`, `S20`, `B-192`).

#### Files to Create / Modify
1. `crates/sim_core/src/movement/frontier.rs` (new module, declared in `crates/sim_core/src/movement/mod.rs`):
   - **Snapshot Activation:** In `prepare_movement_snapshot` (`locomotion.rs:934`), populate `self.movement.attacking_at_start` whenever `pipeline.runs_horizon() || pipeline == MovementPipeline::Gated`, so both Phase 5 and Phase 6 read exact tick-start engagement state.
   - **Helper `is_unpushable_by(other: &SteeringObstacle, other_attacking: bool, actor: &MotionEntry) -> bool`:** Implements `D-4` cleanly in <25 lines.
   - **Moving-Target Lead Prediction (`predicted_target_center`):**
     - For target `e` at tick-start position `pos_e` and velocity `vel_e`, compute `dist_gap = (dist(pos_u, pos_e) - r_eng).max(ZERO)`.
     - `t_lead = (dist_gap / (actor.max_speed * 25)).clamp(ZERO, SimScalar::from_raw(19_i64 << 27))` (`0.0` to `0.30` s = `0..7.5` ticks; Note: `actor.max_speed` in `sim_core` is already in world units per tick, so `ticks_lead = (dist_gap / actor.max_speed).clamp(ZERO, SimScalar::from_num(7))` and `pred = pos_e + vel_e * ticks_lead * (11 / 20)`!).
     - Validate `pred` for ground targets via `policy.contains(map, pred)` and `probe_permits(map, pathfinder, target_policy, pos_e, pred)` (falling back to `pos_e` if `pred` crosses a cliff/wall).
   - **Tight Melee vs Ranged Ring Occupancy (`compute_open_engagement_arcs`):**
     - Engagement radius `r_eng = weapon_reach + actor.radius + target.radius - RING_MARGIN` (`0.06` world units so arrival lands solidly inside weapon range).
     - Scan spatial-grid neighbors within `r_eng + actor.radius + max_body_radius + 0.25` touching `actor.policy.class` and passing `bodies_touch`:
       - Skip `actor.id`, `target.id`, and any friendly unit where `actor.push_priority > other.push_priority && !other.holds_ground` (heavy pushers see through low-priority allies onto the engagement ring, `S11`).
       - **Tight Melee Outer-Row Filter (`S22` fix):** Let `is_melee = weapon_reach <= MELEE_REACH_CUTOFF` (`0.55` world units). An ally/blocker at distance `d_ek` from `pred` casts a ring shadow only when `(d_ek - r_eng).abs() < cutoff`, where `cutoff = (actor.radius + other.radius) * 41 / 50` (`0.82`) for melee and `actor.radius + other.radius + 0.15` for ranged.
       - Shadow half-width uses exact chord formula `2 * asin_half_angle(actor.radius + other.radius + RING_PAD, 2 * r_eng)` (`RING_PAD = 0.02`).
       - For ground units, sample 16 evenly spaced ring probes (or project nearby `blocking_contacts_within` wall segments) to block ring arcs that lie inside walls, cliffs, or structure footprints.
     - Subtract blocked intervals via `FreeArcList::subtract_intervals`.
   - **Chord-Occlusion & Multi-Enemy Spillover Scoring (`select_frontier_goal`):**
     - `count_chord_blockers`: counts unpushable bodies (other than `target.id`) intersecting the straight segment `[actor.pos, ring_pt]` within `(actor.radius + other.radius) * 17 / 20` (`0.85`).
     - **Explicit Order (`AttackOrigin::Explicit`):** Candidate list is `[target_id]` ONLY (`S14` focus-fire snipe preserved 100%). If `free_arcs` is non-empty, picks the minimum-cost point `(dist_to_pt + chord_blockers * 1.35 - side_hyst)` across free arcs; if `free_arcs` is empty, aims at a standby ring `r_eng + actor.radius * 2 + 0.5` behind the least-occluded approach angle without incrementing stall counters (`Q0089`).
     - **Automatic Order (`AttackOrigin::Acquired`):**
       - Evaluates up to 8 nearest visible, weapon-valid (`passes_weapon_filters`, within `AcquireLeashRadius = 21` of `chase_started_at`) enemy candidates from `self.movement.tick_start` (sorted by `(dist_sq, enemy_id)`).
       - Candidate score: `travel_dist + chord_blockers * 1.80 + pocket_penalty(open_fraction) - if enemy_id == current_target { 0.45 } else { 0.0 }`, where `pocket_penalty` adds `2.5 * (1 - open_frac / 0.22)` when `open_frac < 0.22` (`total_free_units < 14_418`).
       - If the winning enemy `best_enemy != current_target`, updates `actor.order_queue[0]` in-place to `UnitOrder::AttackTarget { target: best_enemy, origin: AttackOrigin::Acquired }` (clearing cached route if the target switched) and aims directly at `best_ring_point`!
       - If **every** reachable candidate has `total_free_units == 0`, keeps `current_target` and returns `FrontierDecision::Standby` (`RingAim::Stand` / standby ring at `r_eng + 2 * r_u + 0.5` if `dist > standby_r`, standing still with zero jitter once at standby).

#### WP2 Unit Tests (`frontier.rs`)
- Melee outer-row standby units at `r_eng + 1.5` do not shadow inner melee slots (`S22` 16/16 capacity).
- `AttackOrigin::Explicit` never switches `target_id` even when `target_id` is 100% occluded behind 8 enemies (`S14`).
- `AttackOrigin::Acquired` spills over to an unoccluded second-row enemy when the vanguard enemy's ring is saturated (`S02`, `B-192`), while `-0.45` hysteresis prevents target ping-pong on symmetric ties.
- High-priority unit (`push_priority: 20`) ignores `push_priority: 10` attacking allies on `r_eng` (`S11`).

---

### WP3 — Analytical 1D Polar Horizon Steering & Choke-Shoulder Funnel Unwrap

**Goal:** Implement `crates/sim_core/src/movement/horizon.rs` and immediate active-leg disc passability unwrap in `locomotion.rs` so units curve smoothly around walls, `HoldPosition` lines, and firing ranks, form spontaneous right-hand rotary lanes in counterflow and 4-way crossings (`S08`, `S17`), and never grind into choke shoulders (`S04`, `S05`, `S15`, `S16`, `S19`, `S24`, `B-241`).

#### Files to Create / Modify
1. `crates/sim_core/src/movement/locomotion.rs` (`upkeep_route` / `MotionDraft::walk` / `MotionDraft::chase`):
   - **Immediate Choke-Shoulder Unwrap under `MovementPipeline::Horizon`:**
     - Currently (`locomotion.rs:1917`), a unit walking straight to `goal` with `route.is_empty()` only checks `permits_segment` (centre-only!) or slides into a wall until `slide_along_wall` stalls, and a unit with waypoints only checks `permits_segment` every `ROUTE_CHECK_PERIOD` (8 ticks).
     - Under `Horizon`, for `MovementLayer::Ground`, check `probe_permits(map, pathfinder, policy, actor.position, current_aim_leg_end)` when:
       1. `actor.movement.route.is_empty()` and `!probe_permits(map, pathfinder, policy, actor.position, goal)` (unit was pushed laterally behind a choke shoulder on a straight walk — bypasses `repath_cooldown` once because `route` is empty!), OR
       2. `!actor.movement.route.is_empty()` and (`tick % ROUTE_CHECK_PERIOD == 0` or last tick's step was clipped by terrain) and `!probe_permits(map, pathfinder, policy, actor.position, first_waypoint)` (re-plans via CDT radius-exact NavMesh funnel under `repath_cooldown`, respecting `RouteGroup` homotopy when grouped).
     - Because `sim_map`'s CDT NavMesh + radius-exact funnel already encodes exact `terrain_radius` clearance across arbitrary diagonal walls (`S24`), U-pockets (`S15`), S-bends (`S16`), and mixed-radius SimCity gaps (`S19`), triggering it the instant lateral push invalidates disc clearance eliminates outer-unit choke grinding (`S04`, `S05`, `B-241`) in $O(1)$ amortized cost!
2. `crates/sim_core/src/movement/horizon.rs` (new module, <300 lines split into 4 focused functions <= 80 lines each):
   - `horizon_step(ctx, actor, origin, goal, step_budget, ignored) -> Result<(SimVec2, i16), MovementMathError>`:
     - `lookahead = (actor.max_speed * 22).max(actor.policy.radius * 7 / 2)` (~`0.88` s at 25 Hz, scaled to unit speed/radius).
     - **1. Wall Horizon Shadows (`cast_wall_shadows`, ground only):**
       - Calls `pathfinder.blocking_contacts_within(map, &contact_request(origin, lookahead + terrain_radius), origin, &mut workspace.wall_contacts)`.
       - For each `WallContact`, `diff = contact.point - origin`, `d = sqrt(contact.distance_sq)`, `phi = SimAngle::atan2(diff.y, diff.x)`, `r_eff = terrain_radius + 0.04`:
         - If `d <= r_eff`: `half = 17_039` (`0.52 * 32768`, blocking the entire inward wall half-plane).
         - Else: `half = asin_half_angle(r_eff, d)`.
     - **2. Neighbor Horizon Shadows (`cast_body_shadows`):**
       - Queries `grids[actor.policy.class.index()]` within `lookahead + actor.policy.radius + max_radius`, filtering `!other.ghost && !other.foundation && bodies_touch`.
       - **Close melee target exemption:** skips `ignored == Some(other.id)` when `d <= actor.policy.radius + other.radius + 0.45` so melee units step cleanly into contact range.
       - **`actor.push_priority > other.push_priority` (non-holding ally):** casts **zero shadow**; if `d < (r_i + r_j) * 23 / 20` and `cos(other - origin, desired_dir) > 7 / 20`, sets `parting_throttle = true` (`speed_scale = min(speed_scale, 1/2)` so lower-priority allies part smoothly ahead in Phase 6).
       - **Unpushable body (`is_unpushable_by(other, other_attacking, actor)`):**
         - Effective shadow radius `r_sum = r_i + r_j + 0.02`, widened to `(r_i + r_j) * 23 / 20` when `other` is a higher-priority ally moving toward `actor` (`S12`).
         - Casts `ArcInterval { centre: phi, half: half.min(18_022) }` (`0.55 * pi`).
       - **Equal-priority idle / resting-follow ally:** casts **zero shadow** (`S06`).
       - **Equal-priority moving ally:**
         - Relative heading cosine `align` against `desired_dir`: if `align > 7 / 20` (`0.35`, co-moving), **ignored** (columns march cohesively!).
         - If `align < 3 / 20` (`0.15`, oncoming or 90° crossing, `S08`, `S17`) and `d < (r_i + r_j) * 16 / 5` (`3.2`): casts asymmetric right-hand rotary shadow `centre = phi + 1_872` (`+0.18 rad` CCW shift of shadow -> leaves CW / right-hand pass open!) with `half = (asin * 17 / 20).min(13_762)` and sets `has_oncoming_peer = true` (`right_bias = -1_872` cost bonus for CW turns).
     - **3. Free-Arc Selection & Throttle (`choose_horizon_velocity`):**
       - Computes `FreeArcList::subtract_intervals`.
       - If `free_arcs.is_empty()` (completely boxed 360°): steps along `desired_dir` throttled to `step_budget * 9 / 50` (`0.18`, preventing crush force buildup against wall plugs, `S13`).
       - Otherwise calls `closest_angle_with_margin(desired_angle, 522 /* ~0.05 rad */, actor.movement.side_pref, right_bias)`:
         - Applies smooth turn throttle `cos_scale = 1 - (|turn| / 32768) * 9 / 25` (`>= 0.55`, minimum `0.35` on >108° hairpin escapes).
         - Multiplies by `step_budget` (which already incorporates `accelerated_speed` and `braking_speed`), then passes through `keep_terrain_view` / `slide_along_wall` and `gate_step_by_facing` (`turn_before_move`).

#### WP3 Unit Tests (`horizon.rs`)
- Head-on equal-priority movers pick consistent right-to-right (CW) rotary pass (`S08`).
- Four orthogonal movers meeting at the origin form a CCW/CW rotary roundabout with zero deadlock (`S17`).
- Equal-priority idle friend ahead casts zero shadow; `HoldPosition` friend ahead casts hard shadow even against `push_priority: 20` (`S06`, `S07`).
- `side_pref` hysteresis keeps a chosen flank across consecutive ticks instead of flipping left/right.

---

### WP4 — Hierarchical Push-Priority Jacobi Solver, Lateral Parting & Hard Non-Tunneling Clamp

**Goal:** Implement the two-subpass `Horizon` contact resolution in `crates/sim_core/src/movement/solver.rs` and `collision.rs`, then switch `assets/catalog/movement_rules.ron` to `pipeline: Horizon`.

#### Files to Modify
1. `crates/sim_core/src/movement/solver.rs` (or modular submodule `crates/sim_core/src/movement/solver/horizon_pass.rs` to keep `solver.rs` clean and every function <= 100 lines!):
   - **Sub-Pass A — Canonical Pairwise Jacobi Relaxation + Lateral Lane-Parting (`10` iterations):**
     - Collect active overlapping/near pairs in canonical `(low_id, high_id)` order from `grids[class]` (`a.class.touches(b.class)` and `bodies_touch`).
     - Per-body accumulators `(dx_raw: i128, dy_raw: i128, count: u32)` initialized to `(0, 0, 0)` each iteration.
     - For each overlapping pair `(a, b)` with `overlap = (r_a + r_b) - d > 0`:
       - Normal `n = (pos_b - pos_a) / d` (if `d == 0`, deterministic axis `(1, 0)` since `a.id < b.id`).
       - **Shares `(w_a, w_b)` in exact rational `u32` parts of `100` (`D-4`):**
         - `a.owner != b.owner`: if `a` immobile/holding/attacking and `b` immobile/holding/attacking -> `(0, 0)`; else if `a` immobile/holding/attacking -> `(0, 100)`; else if `b` immobile/holding/attacking -> `(100, 0)`; else speed-proportional `(v_a / (v_a + v_b), v_b / (v_a + v_b))`.
         - Same owner, `a.holds && b.holds`: `(0, 0)`; `a.holds`: `(0, 100)`; `b.holds`: `(100, 0)`.
         - **Terrain-held transfer (`B-220` fix):** if iteration `> 0` and one friendly body was clamped by terrain on the previous iteration (`held_by_terrain[idx]`), its share transfers `(0, 100)` to the unheld partner so one-cell gap overlaps resolve instead of stalling!
         - Same owner, `a.prio > b.prio`: `(8, 92)` + lateral parting on `b` (`S11`, `S12`).
         - Same owner, `b.prio > a.prio`: `(92, 8)` + lateral parting on `a`.
         - Same owner, equal priority:
           - `a.attacking && b.attacking`: `(0, 0)` (or `(50, 50)` tangential-only within weapon band if spawned overlapping).
           - `a.attacking`: `(0, 100)`; `b.attacking`: `(100, 0)` (`0.000` shove on equal-tier firing line, `S03`, `B-225`).
           - `a.idle && !b.idle`: `(88, 12)` + lateral parting on `a` (`S06`).
           - `b.idle && !a.idle`: `(12, 88)` + lateral parting on `b` (`S06`).
           - Both moving or both idle: `(50, 50)`.
       - **Lateral Lane-Parting Impulse (`lateral_parting_delta`, iterations `0..6`):**
         - When mover `m` parts yielder `y` (`prio_m > prio_y` or `y.idle`) and `|vel_m| > 0.1 * max_speed_m`:
           - Unit velocity `v_hat = vel_m / |vel_m|`, left perpendicular `perp = (-v_hat.y, v_hat.x)`.
           - Signed offset `lat = dot(snap_pos_y - snap_pos_m, perp)`; sign `+1` if `lat > 0.001`, `-1` if `lat < -0.001`, else deterministic `EntityId` parity `(m.id.0.wrapping_add(y.id.0) & 1 == 0) -> +1 / -1`.
           - Adds `perp * (sign * overlap * 11 / 20)` (`0.55 * overlap`) into `y`'s accumulator!
       - Apply per-body averaged step with crowd damping `scale = min(1, 1.35 / max(1, 0.75 * count))`, capped per iteration to `0.45 * max_radius`, followed by `terrain_step` against `tick_start` (`settle_on_terrain`), setting `held_by_terrain[idx]` if terrain refused/clipped the move.
   - **Sub-Pass B — Pure-Jacobi Unilateral Hard Non-Tunneling Clamp (`3` passes):**
     - Each pass snapshots `pre_pos = solver.positions` before touching any body (`PermDiff == 0`).
     - For each body `i` that is NOT `holds_ground`, collects spatial-grid neighbors from `pre_pos` sorted by `EntityId`:
       - Against any stationary/holding/attacking enemy or friendly `HoldPosition` or friendly unpushable attacker (`w_i == 100` against `j`):
         - If `dist(cur_i, pre_pos[j]) < min_d`:
           - **Anti-tunneling tick-start orientation guard (`S13` fix):** compute `snap_diff = tick_start[i] - tick_start[j]`. If `d <= min_d * 7 / 20` (`0.35 * min_d`) or `dot(cur_i - pre_pos[j], snap_diff) < 0` (crowd pressure tried to pop `i` across `j`'s centre!), take normal `n` from `snap_diff` instead of `cur_i - pre_pos[j]`, and project `cur_i = pre_pos[j] + n * min_d`!
       - Against a moving enemy (`a.owner != b.owner`, both mobile): symmetric midpoint clamp `(min_d - d) / 2` along `n` so moving enemies have `0.0%` overlap without pushing stationary lines (`B-193`).
     - Run final `terrain_step` (`settle_on_terrain` referencing `tick_start`) so hard body clamps never push a disc into a wall, cliff, or structure footprint (`wall_contact_tests.rs` invariant).
2. `assets/catalog/movement_rules.ron`:
   - Switch `pipeline: Solver` to `pipeline: Horizon`.
   - Update `crates/sim_core/src/catalog/movement_rules.rs` unit test (`line 531`) and `crates/sim_core/tests/contact_solver_tests.rs` (`lines 195, 1111`) to assert `MovementPipeline::Horizon` as the shipped pipeline while keeping `Solver` and `Gated` tests on `rules_on(MovementPipeline::Solver)` / `rules_on(MovementPipeline::Gated)`.
   - Add `"horizon" => MovementPipeline::Horizon` in `crates/sim_fixtures/src/harness/mod.rs` and `crates/sim_fixtures/src/trace/crowd.rs`.

#### WP4 Unit Tests (`solver.rs` & `collision.rs`)
- Exact `PermDiff == 0` unit test on mixed `push_priority` (`10`, `20`), `HoldPosition`, attacking, and enemy bodies under arbitrary `set_movement_order_rotation` offsets.
- 24-body crowd crush against a 1-body `HoldPosition` choke plug: `0` breaches, `0.000` holder displacement, `0` wall penetration (`S13`).
- Terrain-held `0 / 100` share transfer resolves overlap in a 1-cell gap (`B-220`).

---

### WP5 — End-to-End Integration Suite, Legacy Test Updates, Matchup Matrix, Golden Replays & Gate Verification

**Goal:** Prove `UnifiedSC2Horizon` end-to-end across all constellations, subsystems, SC2 benchmarks, matchup matrix, golden replays, zero-allocation checks, and throughput gates.

#### Files to Create / Modify
1. **New Comprehensive Integration Suite — `crates/sim_core/tests/unified_crowd_horizon_tests.rs`:**
   - Exercises the full `SimWorld::step` + `PlayerCommand` pipeline using shipped catalogs (plus targeted `push_priority: 20` catalog overrides for hierarchical SC2 priority tests while `units.ron` remains at `push_priority: 10`), asserting `world.diagnostics().is_empty()` on every tick:
     1. `melee_swarm_surrounds_single_and_spills_over_to_open_enemies` (`S01`, `S02`, `B-192`)
     2. `ranged_army_blooms_into_concave_without_shoving_front_firing_rank` (`S03`, `B-225`)
     3. `wide_formation_marches_through_narrow_and_angled_chokes_without_wall_grinding` (`S04`, `S05`, `S24`, `B-241`)
     4. `movers_part_idle_friends_laterally_while_hold_position_drifts_zero` (`S06`, `S07`)
     5. `counterflow_corridor_and_four_way_crossing_self_organize_without_gridlock` (`S08`, `S17`)
     6. `mixed_melee_behind_ranged_wraps_into_engagement` (`S09`)
     7. `higher_push_priority_heavy_plows_through_attacking_ally_line` (`S11` — tests `push_priority: 20` pushing through actively attacking `push_priority: 10` line in `< 50` ticks, while `HoldPosition` `push_priority: 10` still blocks `push_priority: 20` with `0.000` drift!)
     8. `higher_push_priority_heavy_pushes_through_oncoming_moving_choke_crowd` (`S12`)
     9. `hold_position_wall_plug_withstands_twenty_four_unit_crush_with_zero_breaches` (`S13`, `B-193`)
     10. `explicit_attack_target_snipes_rear_boss_without_retargeting_front_screen` (`S14`)
     11. `deep_u_pocket_s_bend_and_mixed_radius_simcity_filter_complete_cleanly` (`S15`, `S16`, `S19`)
     12. `melee_pack_leads_and_surrounds_fleeing_target_and_fills_360_ambush_ring` (`S18`, `S22`)
     13. `stutter_step_kiting_and_turn_before_move_and_air_and_collision_classes_hold` (`S21`, `turn_before_move`, `MovementLayer::Air`, `CollisionClass`)
     14. `movement_order_rotation_is_bit_for_bit_identical_with_mixed_priorities` (`S25`, `set_movement_order_rotation` offsets `0`, `7`, `19`, `37` -> identical entity positions and `world.compute_checksum()`)
2. **Existing Suite Updates & Cross-Pipeline Coverage:**
   - `crates/sim_core/tests/push_priority_tests.rs`: add explicit test verifying shipped `units.ron` equal-priority (`10 == 10`) firm firing lines alongside `20 > 10` heavy-through-attacker breakthrough on `Horizon`.
   - Add `MovementPipeline::Horizon` to pipeline arrays in `collision_class_tests.rs`, `stutter_step_tests.rs`, `weapon_validation_tests.rs`, `hidden_harvester_tests.rs`, and `checked_movement_tests.rs`.
   - Check `crates/gate/suites.ron`: fast integration tests in `crates/sim_core/tests/*.rs` are automatically covered by `"crates/sim_core/**"` -> `Test("sim_core")` unless marked slow (`suites.ron` requires listing a test binary under `slow` only if its runtime warrants the slow tier; keep `unified_crowd_horizon_tests.rs` crisp `< 2 s` in debug so it runs in `quick` and `package`!).
3. **Matchup Matrix, Bug Register & `DESIGN.md` Updates:**
   - Run `sc2_battle_benchmarks_tests` and `sc2_who_wins_matchup_matrix_tests`.
   - When battle `28_100_lings_vs_10_immortals` holds on all 4 seeds (`Verdict::StaleKnownBug("B-192")`), remove `known_bug: Some("B-192")` from `crates/sim_core/tests/fixtures/matchup_matrix.ron` and mark `B-192` fixed in `DESIGN.md` §4 (alongside updating `B-193`, `B-219`, `B-220`, `B-225`, `B-241` and `DESIGN.md` §2/§3 movement summary).
   - If any close matchup shifts survivor counts due to improved concave/surround formation (`AGENTS.md` §8), verify unit behavior has zero stalls/defects, record the trace in `docs/evidence/2026-11-28-unified-crowd-horizon.md`, and restate the range in `matchup_matrix.ron` per `AGENTS.md` §8.
4. **Four-Build Golden Replay Re-Record & Performance / Allocation Verification:**
   - Re-record `crates/sim_core/tests/fixtures/golden_replay.ron` and `golden_replay_orders.ron` once on the final tree and verify bit-identical checkpoints across:
     1. `cargo test -p sim_core --test golden_replay_tests` (Linux x86_64 debug)
     2. `cargo test --release -p sim_core --test golden_replay_tests` (Linux x86_64 release)
     3. `cargo test --target wasm32-wasip1 -p sim_core --test golden_replay_tests` (`wasm32` determinism)
     4. `cargo check --target wasm32-unknown-unknown -p sim_core` (zero engine/OS deps, Charter Check C2)
   - Run `cargo bench -p sim_core --bench throughput` and verify every scenario exceeds real-time (`>= 25` ticks/s, targeting `>= 50` ticks/s on the 400-unit clash) and `sync_steady_state_tests` / `sync_allocation_count_tests` pass with zero steady-state allocations.
   - Run `cargo gate package` (via verifier / `flock ~/scratch/gate.lock`) to obtain a green stamp.

---

## 5. Risks, Edge Cases & Mitigations

| Risk / Edge Case | Mitigation Built into the Design |
|---|---|
| **Target oscillation (`AttackOrigin::Acquired`)** between two equidistant enemies | `-0.45` world-unit current-target stickiness bonus in `select_frontier_goal`, plus deterministic `EntityId` tie-breaking. |
| **Explicit focus-fire (`AttackOrigin::Explicit`) accidentally retargeting** | `select_frontier_goal` restricts candidates to `[target_id]` whenever `origin == AttackOrigin::Explicit`, verified by dedicated rear-boss snipe test (`S14`). |
| **Melee units orbiting instead of stepping into strike range** | Close melee target exemption in `cast_body_shadows` (`d <= r_i + r_target + 0.45`) plus `RING_MARGIN = 0.06` inside weapon reach. |
| **Units across a cliff edge shadowing or pushing each other** | Every horizon, frontier, and solver neighbor query filters by `bodies_touch(&self.map, a, b)` and `a.policy.class.touches(b.policy.class)`. |
| **24-unit crowd popping through a 1-unit `HoldPosition` choke plug** | Sub-Pass B unilateral hard-clamp uses tick-start `snap_pos` normal whenever `d <= 0.35 * min_d` or `dot(cur_diff, snap_diff) < 0` (`S13`), followed by `settle_on_terrain`. |
| **Outer choke units grinding into shoulder walls on straight-line orders** | Immediate `probe_permits` active-leg check triggers CDT NavMesh radius-exact funnel pathing on the first tick lateral push invalidates disc clearance (`S04`, `S05`, `B-241`). |

---

## 6. Stage 2 Implementation Amendments

### Amendment 1 — Phase 4 Acquisition Cooperation with Spillover Slots
In `crates/sim_core/src/target_acquisition.rs`, Phase 4 (`decide_acquisition`) previously replaced any out-of-reach `Engagement::Acquired` order with the Euclidean-nearest visible enemy every tick, calling `unit.movement.restart()` and erasing spillover target switches chosen by Phase 5 (`frontier.rs`). Under `MovementPipeline::Horizon`, `decide_acquisition` retains an active equal-rank `Engagement::Acquired` target that holds `entity.movement.slot` unless a nearer enemy is already inside weapon reach (`reaches_from_here`), eliminating target ping-pong between Phase 4 and Phase 5.

### Amendment 2 — Closed-Form Wall + Body Pinch Tangent Slide (`S13`)
In `crates/sim_core/src/movement/solver/horizon_pass.rs` (`Sub-Pass B`), when a body is wedged between a blocking wall and an immovable `HoldPosition` plug (`S13`), `terrain_step` cancels the wall-inward component of a purely radial clamp. `resolve_wall_body_pinch` computes the exact wall-tangent slide `sqrt(min_d^2 - perp_sq) - b_proj` onto the body's tick-start side, preserving `0` breaches and `0` overlap under 24-unit choke crushes.

### Amendment 3 — Q10 Angle-Cost Hysteresis, `D-δ` Melee Ring-Tangent Nudging & Standing-Leader Follow Guard (`P-6`, `S03`, `S07`, `S22`)
In `crates/sim_core/src/movement/concave.rs` (`closest_angle_with_margin`), angular turn cost is scaled by `1024`, so `side_pref` hysteresis (`5_460` per Q10 unit = `30` degrees at full commitment) and `right_bias` (`-1_872 * 1_024` = `-10.3` degrees) are scaled in matching Q10 binary-angle units, paired with a `3.6` world-unit body horizon in `horizon.rs` and unconditional `ignore_far` exemption on straight pursuits and `Follow` orders (`acceleration_tests`, `attack_dash_tests`, `fire_rules_tests`, `trace_tests`). Sanctioned `D-δ` (`Q0095`, `nudge_engaged_along_ring`) is preserved on `Horizon` in Sub-Pass A for engaged melee attackers (`project_ring_tangent` + `melee_rings` radial band clamp) while Sub-Pass B keeps strict non-stacking (`38b` control intact, `S22` >= 10 attackers, `S03` ranged firing line `0.000` shove). Finally, followers yield `(100, 0)` to their standing `Follow` leader (`P-6` `twelve_followers_bunch_round_their_target`) and square structure footprints use the pursuer's ground reference (`structure_radius_tests`).

---

### Amendment 4 — Architectural Review Remediation, `>= 50 TPS` Speed & Full Acceptance Protocol (`WP6`–`WP8`)

Architectural and acceptance review of `HEAD` (`ee83476e`) against the project's pre-registered movement acceptance contract ([2026-12-02-contact-layer-acceptance.md](2026-12-02-contact-layer-acceptance.md) §3–§4, [evidence](../evidence/2026-12-02-contact-layer-acceptance.md) §3 & §5.2) identified five exact root-cause items that `WP6`–`WP8` resolve cleanly before acceptance and held-out seed evaluation.

#### 6.4.1 Root-Cause Review Diagnosis on `ee83476e`

1. **Friendly Engaged Stacking (`98.8% / 99.3% / 99.6%` overlap in Battles 26/28/29 — `F-1'` & `F-2'`):**
   - In `crates/sim_core/src/movement/solver/horizon_pass.rs:193–195`, `if a.party.engaged && b.party.engaged { return Ok(plain(0, 0)); }` assigned `(0, 0)` contact shares to any two equal-priority engaged friends (shadowing `nudge.is_some()` at lines `204–205`, while Sub-Pass B also skipped engaged pairs at line `768`). Whenever two chasers stepped into weapon range on the same coordinate, they remained `99.6%` stacked for the rest of the fight.
   - In `crates/sim_core/src/movement/horizon.rs:270`, co-moving allies (`cos_align > 7/20`) were unconditionally ignored even at immediate bumper contact (`d < comb_r + 3/2 * step_budget`) while converging onto a target's engagement band.
   - `HORIZON_JACOBI_ITERATIONS` (`horizon_pass.rs:38`) was hardcoded to `12` instead of reading `settings.iterations` (`21`) with C-3' adaptive crowd extension when max friend overlap exceeds `moving_overlap_permille` (`5%`).

2. **29 Out-of-Band Attacker Ticks (`H-1b: attack_left_band_ticks == 0`) & `H-2` Enemy-Push Gaps (`E2-T5`):**
   - `crates/sim_core/src/movement/collision.rs:583–589` and `horizon_pass.rs:554` populated `melee_rings` only for melee attackers (omitting ranged attackers), clamped against tick-start `tgt.pos_at_tick_start` instead of `target`'s end-of-tick position (whereas `sim_fixtures::trace::contact_checks::left_band` checks `in_band_at(start, target_end) && !in_band(end, target_end)`), and ran `terrain(&body, wanted)` *after* the radial pull without re-checking band membership or running end-of-solve `restore_bands`.
   - `horizon_pass.rs:126–128` (`enemy_pair_action`) returned `plain(50, 50)` whenever `spd_a + spd_b <= EPSILON` (both Phase 5 `committed_steps` zero), so when a friendly walker pushed an idle friend into a standing enemy post (`E2-T5` and `enemy-press` `Stance::Idle`), the standing enemy post was displaced by `50%`, violating `H-2`; and `collision.rs:475` did not populate `solver.enemy_push` (`SimWorld::enemy_pair_push`) under `Horizon`.

3. **Throughput Hotspots (`42 TPS` on `64x64/400` and `45 TPS` on `67-caster/400` vs `>= 50 TPS` native & `>= 55 TPS` callgrind `C-0`):**
   - `crates/sim_map/src/navmesh/search.rs:1264` (`segment_is_passable`) lacked the $O(1)$ `NavMesh::contact_free_near` open-ground fast path that `wall_contact` already used, causing `~100,000` CDT triangle floods per tick across `disc_fits_at` and `probe_permits` on open `64x64` fields.
   - `horizon.rs:346` invoked `cast_wall_shadows` for all 400 units whenever `!scratch.intervals.is_empty()` without a 1-byte `Pathfinder::clearance_at` pre-check.
   - `frontier.rs:790–829` & `639` evaluated up to `8` spillover enemies × `40+` candidate ring angles × `chord_occlusion_cost` (`~6M` body-chord `isqrt` checks/tick) even when `current_target`'s direct bearing was unobstructed, without per-target ring caching or lower-bound angle pruning.
   - `horizon_pass.rs:312 & 604–631` ran `run_horizon_subpass_b` interleaved 4 times per tick, rebuilding `BodyGrid` and running 400 per-body `Vec::sort_unstable_by_key` calls (`1,600` sorts/tick) instead of running once after Sub-Pass A over the already `(id_a, id_b)`-sorted `self.horizon.pairs`.

4. **Charter Hygiene & `Q0149` (Battle 26):**
   - Swallowed `unwrap_or` / `let Ok(...) else` math conversions in `frontier.rs`, `horizon.rs`, `horizon_pass.rs`, `concave.rs`, `math.rs`, and `sim_map/src/navmesh/segment.rs:635` must propagate `MovementMathError` via `?` (or use lossless bounded bitmasks `(x & 0xFFFF) as u16`).
   - Inline tuning literals in `frontier.rs`, `horizon.rs`, and `horizon_pass.rs` belong as named constants in `crates/sim_core/src/movement/tuning.rs`.
   - Performance data structures and fast paths require Charter §2.3 (`C11`) `// PERFORMANCE RATIONALE:` blocks (`Why:`, `What:`, `Trade-off:`).
   - Battle `26_100_lings_vs_6_colossi` in `crates/sim_core/tests/fixtures/matchup_matrix.ron` must revert its `claim` and `expect` back to `origin/main`'s `(blue: (0, 31), red: (0, 3))` per [Q0149](../questions/open/0149-colossus-walk-under-without-crowd-fix.md) and [2026-12-02-contact-layer-acceptance.md](2026-12-02-contact-layer-acceptance.md) §4.5 (taking `known_bug: Some("B-209")` without rewriting the claim if a seed of record misses cleanly while `B-209` walk-under remains parked).

5. **Proactive Zig-Zag (`T1`: `M1` & `M1-hi`) Audit Across All 13 Families, Battles 26–29 & Clashes:**
   - **Full-ring queue-tail bounce (`corridor` & `deep-queue`):** `frontier.rs:585–607` (`standby_target_eval`) returned `FrontierAim::Gap` toward `standby_r` when `!chosen.open` and `actor_dist > standby_r + 0.4`, making queued rear ranks step into standing allies and bounce backward (`M1 > 0` against `Solver`'s `0.00`). Returning `FrontierAim::Stand` whenever `!chosen.open` and (`actor_dist <= standby_r` or a standing friendly body lies ahead within `lookahead` along `bearing`) eliminates queue-tail injection (`corridor M1 == 0.00`).
   - **File-order lateral parity flip (`gap`, `hold-line`, `lanes`):** `horizon_pass.rs:249` broke dead-centre lateral-parting ties with `(mover.id.0 + yielder.id.0) & 1`, which alternated `+perp` / `-perp` as consecutive movers in a column met the same idle ally. Breaking ties by `yielder.id.0 & 1` alone keeps lateral parting strictly unidirectional.
   - **Contact-caused reversal sloshing (`Battles 26–29 red`):** Interleaving Sub-Pass B inside Sub-Pass A caused Sub-Pass A <-> Sub-Pass B ping-pong; running Sub-Pass B strictly once after Sub-Pass A and keeping engaged ranged units (`nudge.is_none()`) firm `(0, 100)` against unengaged movers prevents `G`'s contact-reversal sloshing on Colossi, Immortals, and Stalkers while engaged-vs-engaged `(50, 50)` eliminates stacking.

---

### WP6 — Contact Layer Remediation (`F-1'`/`F-2'`, `H-1b == 0`, `H-2 == 0`, `T1` Guards, `tuning.rs` & Error Hygiene)

**Goal:** Eliminate friendly engaged stacking (`F-1'`/`F-2'`), guarantee `attack_left_band_ticks == 0` (`H-1b`) and `shove_e_pair == 0` (`H-2` + `SimWorld::enemy_pair_push`), harden `T1` zig-zag guards, centralize all tuning constants in `tuning.rs`, and remove every swallowed `unwrap_or` math error.

#### Files to Modify
1. `crates/sim_core/src/movement/collision.rs` & `crates/sim_core/src/movement/solver/horizon_pass.rs` (keeping every function `<= 100` lines, splitting `crates/sim_core/src/movement/solver/horizon_band.rs` if needed):
   - **Full `Ring` & `Walk` Attachment for All `attacking_at_start` Units:**
     - Populate `solver.walks` (`Walk { committed: body.position, from }`) and `solver.rings` (`Option<Ring { target: target_slot, min: band.min, max: band.max }>`) for **every** non-holding `attacking_at_start` body (melee **and** ranged) under `Horizon`, alongside `body.party.nudge = self.nudge_radial(entry, actor)` (which remains `Some(radial)` for melee when `nudge_engaged_along_ring` is on and `None` for ranged).
     - Wire `solver.enemy_push` and `self.record_gated_probes(&solver)` when `gated || horizon` so `SimWorld::enemy_pair_push(id)` reports exact L1 enemy-pair displacements under `Horizon` (`H-2`).
   - **E-2 Enemy Gap-Closing Bound & `held_by_enemy` Transfer (`H-2`, `E2-T3`, `E2-T4`, `E2-T5`):**
     - Run `place_committed` at the start of `solve_horizon` and `bound_enemy_steps` + `closes_too_far` in each application so no body closes on an enemy by more than its frozen Phase 5 gap share (`enemy_weights`: an enemy with zero Phase 5 walk has share `0` and allowance `0`, so standing/holding/attacking enemies move `0` raw units even when an idle friend is pushed into them!).
     - In `enemy_pair_action`: compute shares strictly from Phase 5 closing speeds toward each other; if neither body walked toward the other in Phase 5 (`closing_a == 0 && closing_b == 0`), a body still at `body.start` (`position == start`) gets share `0` and a body displaced from `start` gets share `100` (falling back to `(50, 50)` only when both already overlapped at `start`, i.e. `FirstContactPairs` spawn overlap).
     - **E-2 & Ring-Pin Share Transfer (`A-2` / `B-220`):** Track `held_by_enemy[slot]` (set when E-2 shortens a body's step to `< 50%`) and `pinned[slot]` (set when `ring_step` + `band_scale` + `terrain` admits `< 50%` of an engaged unit's friend correction). In `horizon_pair_action`, any friendly body with `held_by_terrain || held_by_enemy || pinned` counts as held and transfers `(0, 100)` to its movable friendly partner (`(0, 0)` if both are held or holding), resolving pressed queues behind enemies (`E2-T5`) and walls (`B-220`) without overlap buildup.
   - **Corrected Friendly Engaged Shares (`F-1'` & `F-2'`):**
     - Replace `if a.party.engaged && b.party.engaged { return Ok(plain(0, 0)); }` with:
       - Two equal-priority engaged friends (`a.party.engaged && b.party.engaged`): **`(50, 50)`** (subject to `pinned` / `held` transfer above; never `(0, 0)` unless both are held/pinned!), with each body's friendly correction turned onto its target circle by `ring_step` and bounded inside its weapon band by `band_scale`.
       - One engaged melee friend (`nudge.is_some()`) + one unengaged equal-priority friend: **`(50, 50)`** (with `ring_step` + `band_scale` on the engaged melee unit, transferring `(0, 100)` to the unengaged friend when `pinned`).
       - One engaged ranged friend (`nudge.is_none()`) + one unengaged equal-priority friend: **`(0, 100)`** (ranged firing post stays firm with zero `T1` sloshing; `(100, 0)` only if the unengaged friend is held by terrain or E-2).
   - **Exact End-of-Tick Weapon Band Preservation (`H-1b: attack_left_band_ticks == 0`):**
     - Apply `keep_rings` -> `bound_enemy_steps` -> `keep_bands` (scaling steps via 16-step `band_scale` against `[target_at, target_ahead, target_walk_from, target_walk_committed]`), then two-stage `move_planned` (unringed bodies move first, `centres[slot] = bodies[ring.target].position` is snapshotted, then ringed bodies move only if `band_admits` holds after `terrain`!).
     - Run `restore_bands` (`RESTORE_ROUNDS = 4`) at the very end of `solve_horizon` (after the final hard passes) against `bodies[ring.target].position` (the target's exact end-of-tick position!), guaranteeing `attack_left_band_ticks == 0` across all melee and ranged units.
   - **Pass Order, `yielder.id` Tie-Break & C-3' Adaptive Extension:**
     - Run averaged Jacobi iterations `1..=max_iters`, where base `K = u16::from(settings.iterations)` (`21`) and C-3' extends past `K` up to `horizon_crowd_iterations` (`64` default on `Horizon` when `settings.crowd_iterations == K`, or `settings.crowd_iterations` when explicitly raised via `with_crowd_iterations`) **only** on ticks where `max_friend_overlap > moving_overlap_permille` (`5%`, i.e. `excess > 0`) and `excess < last_excess`, breaking **immediately** as soon as `excess == 0` (`<= 5%`).
     - Run one monotone `HardFriends` pass (`bound_summed_steps`) + one Sub-Pass B unilateral anti-tunneling hard clamp + `restore_bands` **once** after the averaged loop (never interleaved inside the loop).
     - In `lateral_parting_impulse`, break dead-centre ties (`side.abs() <= eps`) using `yielder.id.0 & 1 == 1` (independent of `mover.id`).
2. `crates/sim_core/src/movement/horizon.rs` & `crates/sim_core/src/movement/frontier.rs`:
   - **Close Co-Moving Pursuit Bumper (`horizon.rs`):** In `cast_moving_ally_shadow`, before ignoring a co-moving peer (`cos_align > COMOVING_ALIGN_COS`), if `input.ignored.is_some()` (pursuing a target) and `d < comb_r + input.step_budget * 3 / 2` and `desired_angle.diff(phi).unsigned_abs() < 4_551` (`~25°`), cast a narrow bumper shadow (`asin_half_angle(comb_r * 4 / 5, d.max(comb_r)).min(5_461)`) so co-moving chasers fan out onto adjacent ring slots instead of stepping onto the exact same point when entering weapon range (leaving non-pursuit columns and non-overlapping `stutter` rows untouched).
   - **Full-Ring Queue-Tail `Stand` (`frontier.rs`, `T1` fix for `corridor` & `deep-queue`):** When `!chosen.open` (target's engagement ring has zero admissible free angles), return `FrontierAim::Stand` immediately not only when `actor_dist <= standby_r`, but also whenever any friendly obstacle `other` ahead along `bearing` (`cos > 1/2`) within `query.entry.policy.radius * 4 + other.radius * 2 + query.entry.step` is standing (`other.is_standing()` or engaged), preventing queued rear ranks from stepping into a stationary queue and bouncing back.
3. `crates/sim_core/src/movement/tuning.rs`, `concave.rs`, `math.rs`, `sim_map/src/navmesh/segment.rs`:
   - Extract all inline tuning rationals, binary-angle thresholds, iteration counts, and hysteresis weights from `frontier.rs`, `horizon.rs`, and `horizon_pass.rs` into documented `pub(crate) const` items in `tuning.rs`.
   - Replace every swallowed `unwrap_or` / `let Ok(...) else` math operation across `frontier.rs`, `horizon.rs`, `horizon_pass.rs`, `concave.rs`, `math.rs`, and `segment.rs:635` with `?` propagation (`MovementMathError` -> `SimulationDiagnostic::MovementInvariant`) or exact lossless bitmasks (`(x & 0xFFFF) as u16`).

---

### WP7 — Algorithmic Speedups (`>= 50 TPS` Native & `>= 55 TPS` Callgrind `C-0`) & `C11` Rationale Docs

**Goal:** Eliminate redundant open-ground CDT floods, unoccluded spillover scans, and Sub-Pass B grid rebuilds/sorts so **every** row of `crates/sim_core/benches/throughput_scenarios.ron` projects `>= 55` ticks/s under Callgrind (`C-0`) and runs `>= 50` ticks/s natively, with `100%` deterministic bit-identity on the fast paths and full `// PERFORMANCE RATIONALE:` (`C11`) documentation.

#### Files to Modify
1. `crates/sim_map/src/navmesh/mod.rs`, `crates/sim_map/src/navmesh/search.rs`, `crates/sim_map/src/pathfinding.rs`:
   - **Open-Ground Fast Path in `segment_is_passable` & Clearance Pre-Check:**
     - Add `NavMesh::contact_free_box(&self, map: &GameMap, a: SimVec2, b: SimVec2, radius: SimScalar) -> bool` checking `[min(a.x, b.x) - radius, max(a.x, b.x) + radius] × [min(a.y, b.y) - radius, max(a.y, b.y) + radius]` against `self.contact_free`, accelerated when the box spans `> 4` cells by `Pathfinder::clearance_at` (`c = clearance_at(cx, cy)`: since `c` is the cell's maximum half-cell clearance in eighths and any point in cell `(cx, cy)` lies within `sqrt(2) + 1/4 < 2` world units = `16` eighths of the winning half-cell point and outside every marked wall/structure/resource half-cell, `i32::from(c) - 16 > ceil_eighths(reach)` guarantees zero blocking edges in `O(1)`!).
     - Wire `if access.is_all_known() && mesh.contact_free_box(map, a, b, request.radius) { return true; }` at the top of `navmesh::search::segment_is_passable` (mirroring `wall_contact` at `search.rs:1294`), with a `// PERFORMANCE RATIONALE:` block and a property test in `crates/sim_map/tests/wall_contact_tests.rs` proving exact agreement with `segment_clear` across random segments, cliffs, structures, and resource nodes.
2. `crates/sim_core/src/movement/horizon.rs`:
   - **Clearance-Gated `cast_wall_shadows`:** Skip `blocking_segments_within` in `cast_wall_shadows` whenever `pathfinder.navmesh().is_none_or(|m| m.contact_free_box(input.map, origin, origin, max_reach))` (eliminating `~98%` of wall-shadow CDT queries on open `64x64` and `128x128` 400-unit clashes; bit-identical to running `blocking_segments_within`).
3. `crates/sim_core/src/movement/frontier.rs` & `crates/sim_core/src/movement/mod.rs`:
   - **1. Unobstructed Current-Target Fast Path:** Evaluate `current_target` first (before querying `spatial_hash` for spillover candidates). For `AttackOrigin::Acquired`, if `current_target` has an admissible open direct bearing (`free_arcs.contains_angle(bearing)`), non-pocketed ring (`open_units >= POCKET_OPEN_THRESHOLD`), and zero chord occlusion (`chord_occlusion_cost == SimScalar::ZERO`), return `FrontierAim::Straight` immediately without collecting or scoring 7 alternative spillover enemies.
   - **2. Per-Tick `FrontierRingCache` in `MovementWorkspace`:** Mirroring `ring.rs:283` (`ring_intervals_of`), cache per-tick target ring data keyed by `(target_id, pred, actor_radius, terrain_radius, r_eng, is_melee, class)` in retained workspace buffers (`frontier_ring_cache`, `frontier_ring_tagged`, `frontier_terrain_blocked`, cleared each tick in `prepare_movement_snapshot`):
     - Computes `TERRAIN_RING_SAMPLES` (`24` `disc_fits_at` checks) and raw body ring intervals **once per contested target per tick** instead of once per chaser (`50x–100x` reduction in `64x64/400` and Battles 26–29), then filters per-chaser `id != actor.id`, `push_priority`, and `fixed || ahead` in pure integer arithmetic. Add a toggleable unit test proving bit-identity with cache on vs off.
   - **3. Exact Lower-Bound Branch-and-Bound in `evaluate_target_frontier`:** Compute the cheap geometric `base_score` (excluding `occ + pocket_spike`, which is strictly `>= 0`) for each candidate angle first, sort the stack array `[(base_score, cand_ang); 98]` ascending by `base_score`, and break out of the loop the instant `base_score >= best_total_score` (`100%` mathematically identical minimum to exhaustive evaluation, cutting `chord_occlusion_cost` grid scans by `20x–40x`).
4. `crates/sim_core/src/movement/solver/horizon_pass.rs`:
   - **Reuse Canonical `self.horizon.pairs` in Sub-Pass B & Dead-Band Early Exit:** Build a flat retained CSR adjacency slice `(nbr_offsets, nbr_slots)` directly from `self.horizon.pairs` (already filtered by `touches` + `connected` and sorted by `(id_a, id_b)`!), eliminating Sub-Pass B's `BodyGrid::rebuild`, `400` `for_each_near` scans, `400` `Vec::sort_unstable_by_key` calls, and redundant `connected` checks; skip Sub-Pass B completely when no pair in `self.horizon.pairs` violates its bound.
   - Ensure every performance optimization in `concave.rs`, `horizon.rs`, `frontier.rs`, `horizon_pass.rs`, and `sim_map/src/navmesh/search.rs` carries a compliant `// PERFORMANCE RATIONALE:` block (`Why:`, `What:`, `Trade-off:`; Charter Check `C11`).

---

### WP8 — Automated Guards (`gated-wp2` Red3 + Battles 26–29), Battle 26 `Q0149` Restoration & Full Acceptance Verification

**Goal:** Lock in automated tests for the 3 `gated-wp2` failure modes and Battles 26–29 contact invariants, restore Battle 26's claim/range per `Q0149`, and execute the binding three-stage `Development -> Acceptance -> Held-Out` verification protocol.

#### Files to Create / Modify
1. `crates/sim_core/tests/fixtures/matchup_matrix.ron`:
   - Revert `26_100_lings_vs_6_colossi`'s `claim` and `expect` to `origin/main`'s `"A hundred zerglings that pack round each colossus mostly overwhelm six colossi; when the colossi win, they win narrowly"` and `expect: (blue: (0, 31), red: (0, 3))` ([Q0149](../questions/open/0149-colossus-walk-under-without-crowd-fix.md); per [2026-12-02-contact-layer-acceptance.md](2026-12-02-contact-layer-acceptance.md) §4.5, if a seed of record misses cleanly while all §4.1–§4.3 checks pass, mark `known_bug: Some("B-209")` without rewriting the claim).
2. `crates/sim_core/tests/contact_solver_tests.rs` & `crates/sim_core/tests/stutter_step_tests.rs`:
   - Add `_under_horizon` counterparts for all three `gated-wp2` red tests ([evidence](../evidence/2026-12-02-contact-layer-acceptance.md) §5.2) plus `A3-T1`:
     - `contact_solver_tests::a_grazing_walker_slides_along_an_enemy_under_horizon` (`E2-T3`: walker clears `CENTRE.0 + sum`, post moves `0`, overlap `<= ROUNDING`).
     - `contact_solver_tests::a_body_pressed_by_friends_stops_at_an_enemy_under_horizon` (`E2-T5`: both 2-cell corridor and open field; post moves `0`, idle friend touches post without stopping short, friend overlap bounded).
     - `contact_solver_tests::an_attacker_whose_target_steps_away_is_not_pushed_out_of_its_band_under_horizon` (`A3-T1`, testing both melee and ranged attackers against `left_band`).
     - `stutter_step_tests::a_move_order_steps_on_the_next_tick_under_horizon` and `stutter_step_tests::an_attack_order_resumes_fire_under_horizon` (`I2-T11` / `H-7`, including `movement_harness` `Family::Stutter` seed 1 asserting `stutter_lag_max == 1`, `stutter_short == 0`, `stutter_fire_late == 0`).
3. **New Automated Battle Check Binary — `crates/sim_core/tests/horizon_battle_checks_tests.rs` + `crates/gate/suites.ron`:**
   - Register `"sim_core/horizon_battle_checks_tests": (class: Slow),` in `crates/gate/suites.ron` (right beside `"sim_core/sc2_who_wins_matchup_matrix_tests": (class: Slow)` so `package`, `merge`, and `full` gates run it automatically).
   - Plays Battles `26_100_lings_vs_6_colossi`, `27_100_lings_vs_8_ultralisks`, `28_100_lings_vs_10_immortals`, and `29_100_lings_vs_12_stalkers` across the 4 seeds of record under `BattleRun` + `ContactMeter`, asserting for every battle:
     - `hold_moved_clean_ticks == 0` (`H-1`),
     - `attack_left_band_ticks == 0` (`H-1b`),
     - `shove_e_pair == 0.0` and `enemy_overlap <= 0.005` (`H-2`),
     - `corrected_overlap <= 0.15` on every seed and mean across seeds `<= 0.10` (`F-2'`), and `corrected_overlap_ticks` at most `20%` of `MovementPipeline::Solver`'s on the same seeds (`F-1'`),
     - `M1` and `M1-hi` per side within `Solver`'s bounds (`T1`).
4. **Binding Three-Stage Measurement, Golden & Gate Protocol (`flock ~/scratch/gate.lock`, scratch under `~/scratch/horizon-acceptance/`):**
   - **Stage 1 — Development Range (must pass 100% before touching Acceptance or Held-Out seeds):**
     1. **`T1` (`M1` & `M1-hi`, first stop):** Measure `Solver` (`S`) vs `Horizon` (`H`) on all 13 `movement_harness` families (`seeds 1..=1000`), Battles 26–29 (`24` judging seeds, both sides + `trace::blocking` proposal/contact split), and both 400-unit clashes (`pulse_bot`, `razor_mantis`, seeds `7` and `1..=4`). Every `M1` and `M1-hi` must lie within `S`'s 95% bootstrap upper bound (2,000 resamples, seed 7) or `<= 1.0 / 0.25` where `S` meets that floor.
     2. **Hard Checks (`H-1` to `H-7`):** `hold_moved_clean_ticks == 0` (`H-1`), `attack_left_band_ticks == 0` (`H-1b`), `shove_e_pair == 0` & `enemy_overlap <= 0.5%` (`H-2`), permutation offset `7` `0` differences across all 14,000 scenes (`H-3`), terrain penetration `<= 2^-10` (`H-5`), `stutter` `lag == 1` & `stutter_short == 0` & `stutter_fire_late == 0` (`H-7`).
     3. **Crowd Overlap (`F-1'`, `F-2'`, `F-3'`):** Friend pair-ticks `> 5%` at most `20%` of `S`'s in Battles 26–29 and both clashes (`F-1'`); mean `corrected_overlap <= 10%` and max `<= 15%` (`F-2'`); harness `fo_move_max` not above `S` beyond noise (`F-3'`).
     4. **Step Rule, Known Answers & Matrix (`B1`–`B9`, `T2`–`T9`, 24-seed matrix, Battles 31 & 33, showcases):** Verify Battle 28 (`B-192`) holds on all 24 seeds, Battle 26 follows §4.5 / `Q0149`, and any moved Class R survivor range has a clean trace (`AGENTS.md` §8).
     5. **Throughput (`C-0` Callgrind + Native `>= 50 TPS`):** Run `valgrind --tool=callgrind` (0 vs 300 measured ticks) on all 10 rows of `throughput_scenarios.ron` for `S` and `H`; verify `P(H, row) >= 55` ticks/s on **every** row, plus native `cargo bench -p sim_core --bench throughput` `>= 50` ticks/s on every row (recorded when 1-minute host load `< 8`).
   - **Stage 2 — Acceptance Range (`300,001..=301,000`, run ONCE only after Stage 1 passes completely):**
     - Play all 13 harness families + mirror on `seeds 300,001..=301,000` for `S` and `H`; verify every judged check (`T1`, `H-1`..`H-7`, `F-1'`/`F-3'`, step rule, known answers) holds with zero re-tuning.
   - **Stage 3 — Held-Out Range (`9,100,001..=9,101,000` + matrix 45th..68th non-record seeds, run ONCE) & Final Re-Record:**
     - Confirm development directions on held-out harness and `>= 2/3` hold rate on restated Class R claims on held-out matrix seeds.
     - Re-record `golden_replay.ron`, `golden_replay_orders.ron`, and `DEFAULT_SANDBOX_CHECKSUM` once on the final tree and verify 4-build determinism (`debug`, `release`, `wasm32-wasip1` debug & release, plus `wasm32-unknown-unknown` build check), RX 580 `showcase_storyboard_tests` / `showcase_tests` (`with-gpu-lock` per command), `sync_allocation_count_tests` / `sync_steady_state_tests`, full `S` vs `H` evidence tables in [docs/evidence/2026-11-28-unified-crowd-horizon.md](../evidence/2026-11-28-unified-crowd-horizon.md) and `DESIGN.md` §4–§5, and `cargo gate package`.

---

## Amendment 5 — Rebase onto `origin/main` `27ac4f14` (Schema 68, `WP-G0`, `WP-I1` Strafe, `WP-C1` Colossus Walk-Under, `WP-H3` `shove_e`, `Q0153` Audit)

### Context
Rebasing `unified-crowd-horizon` from `cd11ec75` onto `origin/main` (`27ac4f14`) incorporates five upstream merges from [2026-12-03-movement-work-on-solver.md](2026-12-03-movement-work-on-solver.md), [2026-11-27-missile-throws-and-escorts.md](2026-11-27-missile-throws-and-escorts.md), and [2026-12-02-diagonal-cliff-walkability.md](2026-12-02-diagonal-cliff-walkability.md):
1. **`WP-G0` (`8bdd752e`, [Q0150](../questions/closed/0150-remove-latent-gated-pipeline.md) (a)):** Deleted the latent `MovementPipeline::Gated` variant, `GatedRules`, `MovementProbes`, `SimWorld::enemy_pair_push`, and `C'` solver paths (~3,700 lines).
2. **`WP-I1` (`528d5a19`, `B-229`):** Added `CWeaponStrafe` loiter passes (`movement/strafe.rs`, `MovementMemory::strafe_exit`, `WeaponSpec::strafe`), `#[repr(align(16))]` on `Entity` (`entity.rs`), and bumped `CHECKSUM_SCHEMA_VERSION` to `67`.
3. **`WP-C1` (`74d1668a`, [Q0149](../questions/closed/0149-colossus-walk-under-without-crowd-fix.md) (a) & [Q0152](../questions/closed/0152-colossus-walk-under-attackers-pushed-out-of-band.md) (a), `B-209`):** Enabled `collision_class: Some("tall_walker")` on `tripod_annihilator` in `assets/catalog/units.ron` and restated `26_100_lings_vs_6_colossi` to `expect: (blue: (1, 45), red: (0, 0))` ("A hundred zerglings walk beneath six colossi and overwhelm them").
4. **Diagonal-Cliff Walkability (`diagonal.rs`):** Added diagonal cliff cuts to `sim_map` and checksum schema `66`.
5. **`WP-H3` (`73db3e8d`, [Q0155](../questions/open/0155-enemies-push-under-solver.md)):** Retired `*_shove_e_pair` with `Gated` and established `D-SHOVE-E` (`blue_shove_e + red_shove_e`, `SideChecks::shove_e`) as the pipeline-independent enemy-shove meter (`H-S3`).

### Architectural & Data Adjustments on `27ac4f14`
1. **Self-Contained `Horizon` Primitives After `WP-G0` (`horizon_primitives.rs`):**
   - `MovementPipeline` has strictly `{ Legacy, Solver, Horizon }` (`a_file_naming_the_deleted_gated_pipeline_is_refused` keeps `Gated` and `gated: (...)` rejected at RON load).
   - Extracted the exact fixed-point `Walk`, `Ring`, `EnemyPair`, `Limit`, `place_committed`, `bound_enemy_steps`, `ring_step`, `band_admits`, `in_band`, `keep_bands`, `move_planned`, and `restore_bands` primitives into `crates/sim_core/src/movement/solver/horizon_primitives.rs` (zero `unwrap_or` math fallbacks, zero `MovementProbes`), keeping `solver.rs`'s `Solver` path completely untouched.
2. **Checksum Schema `67 -> 68` & `WP-I1` Strafe Pass Integration (`locomotion.rs`):**
   - Preserved `Entity`'s `#[repr(align(16))]` + `C11` rationale, `strafe_exit`, and `diagonal-cuts`, bumping `CHECKSUM_SCHEMA_VERSION` from `67` to **`68`** for `MovementMemory::side_pref: i16` immediately after `side_left`.
   - Guarded `apply_horizon_frontier` and `HorizonContext` in `locomotion.rs` with `pursuit.max > 0` so `WP-I1`'s strafing passes (`Pursuit { max: 0, min: 0, gap: Some(goal), .. }`) fly straight along their loiter-pass goal at top speed without ring-slot or oncoming-rotary deflection (`strafe_tests` `6/6` green).
3. **True Non-Touching Walk-Under Physics for `WP-C1` (`tall_walker` Colossus, `B-209`):**
   - In `keep_horizon_rings` (`horizon_band.rs`), allow direct 2D friendly separation inside `[ring.min, ring.max]` whenever `!body.policy.class.touches(centre.policy.class)` (in addition to `body.party.nudge.is_none()`), so engaged Zerglings pressed by outer allies step inward into the `[0, 1.475]` disc beneath a Colossus rather than being pinned to its outer circumference while still guaranteeing `H-1b == 0`.
   - In `frontier.rs`, skip outer `melee_skirt_aim` detours and evaluate an under-hull inner engagement ring (`2 * r_actor`) when `!actor_class.touches(target_class) && pursuit.min <= 0`. Across all 24 development seeds of `26_100_lings_vs_6_colossi`, Zerglings win **24 of 24** (`19..38` survivors, inside `origin/main`'s `(1, 45)` without restatement), with `F-2'` mean `4.38%` / max `6.35%`, `F-1'` `6` pair-ticks total (`0.25`/seed vs `Solver`'s `2,261.0`/seed), `H-1b = 0` (vs `Solver`'s `43.79`/seed), and `shove_e = 0.0000`.
4. **`WP-H3` `D-SHOVE-E` (`shove_e`) Verification & `Q0153` `tuning.rs` Alignment:**
   - Updated `horizon_battle_checks_tests.rs` to assert `A5.3`'s `H-S3` (`blue_shove_e + red_shove_e` mean within `Solver`'s 95% bootstrap upper bound) plus `red_shove_e == 0.0` on ranged defender lines (`26`, `28`, `29`). Across all `1,464` 24-seed matrix runs, total `D-SHOVE-E` drops `85.0%` (`359.67 -> 54.09`), `H-1b == 0`, record misses `== 0`, and total 24-seed misses drop to **`6` / `1,464`**.
   - Consolidated all remaining solver threshold constants (`SOLVER_HORIZON_CROWD_ITERATIONS = 96`, `SOLVER_HORIZON_TERRAIN_PINCH_ITERATIONS = 22`, `SOLVER_HELD_BY_ENEMY_MAX_L1 = 1 << 22`, `SOLVER_SETTLED_STEP_MIN_L1 = 1 << 14`, `SOLVER_REVERSE_SPEED_CAP = 7 / 32`, `HORIZON_BUMPER_CONE = 2_184`, `HORIZON_WALL_CORNER_SETTLE_ANGLE = 20_570`, `HORIZON_MARCH_RECOVERY_RATE = 1_300`, `FRONTIER_MELEE_SLIDE_RING_RATIO = 4 / 3`) in `crates/sim_core/src/movement/tuning.rs` with zero inline magic-number divergence (`Q0153`).

