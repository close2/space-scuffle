# Unified SC2 Horizon Crowd, Combat & Push-Priority Movement (`UnifiedSC2Horizon`)

**Status:** Done (WP1–WP5 complete)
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
