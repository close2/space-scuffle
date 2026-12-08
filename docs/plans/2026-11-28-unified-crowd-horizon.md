# Unified SC2 Horizon Crowd, Combat & Push-Priority Movement (`UnifiedSC2Horizon`)

**Status:** Active (Amendment 10 (§14, Q0162 (a)): `WP21` fix round planned, then Stage A′ and a final check on HZ-B2/HZ-C2; Amendment 7 `WP13`–`WP20` active on branch `horizon-fix` at the owner's request of 2026-11-30; Amendment 8 `WP15b` built, Amendment 9 `WP15c` (B-268) planned before `WP20`; WP1–WP8 & Amendment 5 reviewed on `469b4443`; Amendment 6 `WP9`–`WP12` done on `3cc363b0`, third review NOT READY; earlier: for `origin/main` `d828222e` merge, second-review remediation, and fresh 3-stage acceptance)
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
   - Battle `26_100_lings_vs_6_colossi` in `crates/sim_core/tests/fixtures/matchup_matrix.ron` must revert its `claim` and `expect` back to `origin/main`'s `(blue: (0, 31), red: (0, 3))` per [Q0149](../questions/closed/0149-colossus-walk-under-without-crowd-fix.md) and [2026-12-02-contact-layer-acceptance.md](2026-12-02-contact-layer-acceptance.md) §4.5 (taking `known_bug: Some("B-209")` without rewriting the claim if a seed of record misses cleanly while `B-209` walk-under remains parked).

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
   - Revert `26_100_lings_vs_6_colossi`'s `claim` and `expect` to `origin/main`'s `"A hundred zerglings that pack round each colossus mostly overwhelm six colossi; when the colossi win, they win narrowly"` and `expect: (blue: (0, 31), red: (0, 3))` ([Q0149](../questions/closed/0149-colossus-walk-under-without-crowd-fix.md); per [2026-12-02-contact-layer-acceptance.md](2026-12-02-contact-layer-acceptance.md) §4.5, if a seed of record misses cleanly while all §4.1–§4.3 checks pass, mark `known_bug: Some("B-209")` without rewriting the claim).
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
5. **`WP-H3` (`73db3e8d`, [Q0155](../questions/closed/0155-enemies-push-under-solver.md)):** Retired `*_shove_e_pair` with `Gated` and established `D-SHOVE-E` (`blue_shove_e + red_shove_e`, `SideChecks::shove_e`) as the pipeline-independent enemy-shove meter (`H-S3`).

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

---

## 10. Amendment 6 — Second-Review Remediation, `origin/main` (`d828222e`) Merge, Best-Practice Performance & Fresh 3-Stage Acceptance (`WP9`–`WP12`)

### 10.1 Engineering Constraint & Scope
A comprehensive second architectural and measurement review of `469b4443` (`H`) against `Solver` (`S`) verified that `H-S1` (`HoldPosition` drift `0/0`), `H-S2` (attackers pushed out of weapon band `0` vs `Solver`'s `4,159` across 1,464 matrix runs and `0` across all 13,000 harness scenes), `H-S3` (`D-SHOVE-E` reduced `81%–83%`), `F-1'` (`<= 0.035` of `Solver`), `F-2'` (mean `4.06%–7.70%`, max `<= 10.56%`), `H-7` (`stutter` lag `1` in `1,000 / 1,000` scenes), `wedge` (`1,000 / 1,000` vs `0`), `hold-line` (`961 / 1,000` vs `45`), `28_100_lings_vs_10_immortals` (`24 / 24` Zergling wins, `B-192` fixed), `26_100_lings_vs_6_colossi` (`24 / 24` walk-under wins), and the four-build deterministic goldens all hold, while identifying **eight remaining blockers** before merge.

**Explicit Owner Constraint on Performance:**
> *"If performance can not be improved with best practices improvements, do not improve! (I do not want to squeeze 5% more performance with an ugly code!)"*

Every performance change in `WP10` is strictly a clean, idiomatic, best-practice algorithmic fix removing accidental redundant full-map work identified by Callgrind — **zero** micro-hacks, obfuscated bit-twiddling, or leaky abstractions.

---

### 10.2 Root-Cause Diagnosis Across All Eight Review Areas

1. **Speed (`C-0` Callgrind Projection on `128x128, 400` and `64x64, 400`, plus `salvo` 11th Row):**
   - On `469b4443`, `128x128, 400` ("armies apart", pure open-field `AttackMove` march with zero combat) cost **`141.127 M` Ir/tick** (`3.90x` `Solver`'s `36.169 M`, projecting `P(H) = 45.6 < 55.0`), and `64x64, 400` cost **`107.095 M` Ir/tick** (`1.96x` `Solver`'s `54.574 M`, projecting `P(H) = 54.5 < 55.0`).
   - Function-level Callgrind annotation of `128x128, 400` (`42.34 B` measured Ir over `300` ticks) proved **`72.9%` (`31.12 B` Ir = `103.7 M` Ir/tick)** came from three clean, accidental defects:
     1. **Non-short-circuited boolean in `MotionDraft::propose_step` (`crates/sim_core/src/movement/locomotion.rs:2426–2435`):** `let leg_blocked = !policy.permits_segment(map, actor.position, next) || (... && !probe_permits(map, pathfinder, policy, actor.position, next));` was evaluated **before** checking `if refused && self.ground && self.cooled_down && !self.proposal.route(actor).is_empty()`. On `99.99%` of ticks where `refused == false`, all 400 units unconditionally marched a `220`-cell Bresenham DDA (`permits_segment`, `15.99 B` Ir = `37.5%`) and a `109 x 109 = 11,881`-cell 2D clearance-box scan (`probe_permits` -> `NavMesh::contact_free_box`, `15.13 B` Ir = `35.5%`), and discarded `leg_blocked`.
     2. **Ungated every-tick full-map sweep in `MotionDraft::unwrap_horizon_walk_leg` (`locomotion.rs:2144–2178`):** Unlike `MotionDraft::chase` (`locomotion.rs:2478`), which gates `first_leg_disc_blocked` on `wall_within_horizon(scene.map, scene.pathfinder, self.entry, self.actor.position)`, `unwrap_horizon_walk_leg` invoked `first_leg_disc_blocked(pos, only)` every tick across `150` world units of open field even when zero walls lay within `wall_within_horizon` (`upkeep_route` already re-checks long routes every `ROUTE_CHECK_PERIOD = 8` ticks).
     3. **Missing `O(1)` point-clearance check on `start == goal` and unbounded `O(L^2)` box pre-check on long segments (`crates/sim_map/src/pathfinding.rs:605–622`, `crates/sim_map/src/navmesh/search.rs:1281`):** `NavMesh::contact_free_box` (`crates/sim_map/src/navmesh/mod.rs:1088–1121`) is an exact rectangular cell scan whose public contract (`wall_contact_tests.rs:427`) checks every cell touched by the closed box, while `Pathfinder::is_clear_within` (`pathfinding.rs:722–737`, used by `cast_wall_shadows`) already performs the `O(1)` 1-byte `clearance_at` check **first** and only falls back to `contact_free_near` (`9x9` cells) near walls. However, `navmesh::search::segment_is_passable` (`navmesh/search.rs:1281`) invoked `mesh.contact_free_box(map, a, b, request.radius)` unconditionally even on `108`-cell full-map diagonals — scanning `109 x 109 = 11,881` cells before returning `false` at map borders and running the `O(L)` 1D `segment_clear` flood anyway — and `Pathfinder::segment_is_passable` (`pathfinding.rs:605–622`) did not take the `O(1)` `is_clear_within` fast-path when `start == goal` (`disc_fits_at`, called 24x per engagement ring) on all-known queries.
     4. On `64x64, 400` (`54.5` vs `55.0` TPS), those exact same functions (`contact_free_box` `1.80 B` Ir + `ground_segment_is_connected` / `cardinal_edge_is_connected` `7.53 B` Ir) accounted for **`~31 M` Ir/tick**. Fixing (1)–(3) while leaving `NavMesh::contact_free_box` / `contact_free_near` completely intact is cleaner, shorter Rust that preserves `100%` of `cast_wall_shadows`'s `O(1)` open-ground skip and choke-shoulder unwrapping while cutting `128x128, 400` by `~95 M` Ir/tick and `64x64, 400` by `~20 M` Ir/tick.
   - Upstream `origin/main` (`b9c55327`) also added an **11th** row, `salvo` (`64x64`, 80 ground units + 160 throwing air units), to `crates/sim_core/benches/throughput_scenarios.ron`.

2. **Bisected Cause of Both `main`-Merge Regressions (`8d972572` -> `469b4443`: `corridor` T1 & `deep-queue` Overlap):**
   - `git diff 8d972572..469b4443 -- crates/sim_core/src/movement/frontier.rs` isolated both regressions to a single Amendment 5 edit in `standby_target_eval` (`frontier.rs:739–809`):
     - Commit `8d972572` (`PRE`) returned `EvalKind::Standby { straight: false, stand_now: true }` (`FrontierAim::Stand`) whenever every reachable angle on the target's ring was full, achieving `corridor` `M1 = 0.00 / M1-hi = 0.00` (`fo_move_max = 0.0022`) and `deep-queue` `fo_move_max = 0.0099` (`501 / 1,000` known answers vs `Solver`'s `490 / 1,000`).
     - Commit `469b4443` replaced `stand_now: true` with `let stand_now = touching_standing_blocker_ahead(...)` and `straight: !stand_now`. Because `touching_standing_blocker_ahead` required touching a `velocity == ZERO` body, Ranks `3..12` in `corridor` and `deep-queue` received `straight: true` and charged full speed into Rank `2` (`fo_move_max = 0.2513`, `65 / 1,000` known answers), while Jacobi pushed Rank `2` backward (`velocity != ZERO`), sustaining forward-backward oscillation (`corridor` `M1 = 0.91, M1-hi = 0.23`).
   - Restoring `PRE`'s `stand_now: true` (`straight: false`, `aim_point: stand_pt, ring_point: stand_pt`) eliminates both regressions while keeping `WP-C1` walk-under (`TargetSpec::inner_ring`) and `WP-I1` strafe (`pursuit.max == 0`) completely intact.

3. **Battle 31 Disengagement (`18 / 24` Time-Outs) & Battle 33 `1v1` Time-Outs (`3 / 24`):**
   - **Battle 31 (`31_15_marauders_vs_15_stalkers`):** `shock_golem` and `warp_strider` both author `weapon_range = 6.0` and `scan_range = 6.5` (`scan_range - weapon_range = 0.5 < 2 * collision_radius = 1.125..1.25`). When Rank 1 engages at `x ≈ 29.0` vs `x ≈ 36.1`, Rank 2 and Rank 3 (`x = 26.6..27.9` and `x = 37.3..39.2`) stand `8.2..10.2` world units from the front enemy column (`> 7.6875` centre-to-centre `scan_range`) and therefore remain unengaged `AttackMove` walkers (`input.ignored.is_none()`). In `horizon_step` (`horizon.rs`), engaged Rank 1 allies cast `±90°` hard body shadows, and because `HORIZON_MAX_TURN = 29_127 (~160°)` applied unconditionally even when blocked **solely** by allied `attacking_at_start` units, rear `AttackMove` units turned `95°–150°` sideways/backward (e.g. on seed 2, Stalker `22` at `(36.73, 47.03)` — `0.03` units outside `scan_range` — turned `150°` East `vx = +0.04` away from the fight and hiked `13` world units South to `y = 34.40`, while northern Marauders hiked North to `y = 53.99`). That stretched a `5`-unit squad into a `20`-unit ribbon (`y = 34.4..54.0` > `2 * scan_range`), so when Blue won the north (`y = 48..52`) and Red won the south (`y = 34..37`), the two surviving wings marched along `AttackMove(45, 48)` and `AttackMove(20, 48)` `12–15` world units apart without ever entering `scan_range`.
   - **Battle 33 (`33_24_marines_vs_12_zealots`):** Unit-by-unit trace of `seed 1` confirmed **zero disengagement**: at tick `499` (of `ticks: 500`), Marine `12` (`(30.55, 46.37)`, `21 HP`, `tgt = 33, act = engaged`) and Zealot `33` (`(29.85, 46.93)`, `22 HP`, `tgt = 12, act = engaged`) stand `0.896` world units apart (`<= 0.975` melee reach), actively striking each other in a genuine 20-second photo-finish (matching `matchup_matrix.ron`'s documented `17 of 68` unresolved at `500` ticks).

4. **Battle 38b (`38b_marines_beat_zerglings_without_fungal`) Open-Field Idle-Caster Snowplow & `CS == S` Invariant:**
   - **Hard Invariant (`CS == S`):** Authored coordinates, counts, and orders in `crates/sim_core/tests/fixtures/matchup_matrix.ron` (`38a` and `38b`, including `mycelium_shaman` at `origin: (41.0, 45.0)`) must **NOT** be edited so `CS` (branch binary + branch fixtures switched to `pipeline: Solver`) remains bit-for-bit identical to `S` (`origin/main`) across all 1,464 matrix runs and both clashes.
   - **Root Cause (`H` vs `S` across all 24 seeds of `38b`):** Under `Horizon`, Marines already win `18 / 24` development seeds (`blue = 1` alive Infestor, `red = 2..8` Marines), and Zerglings won **only** on the `6 / 24` seeds (`3203386110, 1, 6, 7, 13, 14`) where Zergling rows 2 (`y = 44.5 -> 45.0`) and 3 (`y = 45.5 -> 45.0`) straddled `mycelium_shaman` (`(41.0, 45.0)`, `idle = true`) and snowplowed their own unarmed `90`-HP spellcaster `7.2` world units East (`41.0 -> 48.2`) into Marine weapon range (`6.125`), soaking 45 ticks of Marine fire:
     1. Unlike `Solver`'s `side_blockers` (`steering.rs:546–595, 661–674`), which gently deflects walkers around an ahead `idle` ally, `Horizon`'s `cast_single_body_shadow` (`horizon.rs:312–315`) returned `Ok(())` unconditionally for every `other_idle` ally, so Zergling rows 2 and 3 charged straight into `mycelium_shaman` from opposite rear flanks.
     2. In `horizon_pass.rs` (`lateral_parting_impulse`, lines `288–306`), `SOLVER_LATERAL_TIE_EPS` was only `1 / 16` (`~3.6°`), so Row 2 (`side ≈ +0.37`) pushed `shaman` `+y` while Row 3 (`side ≈ -0.37`) pushed `shaman` `-y` — cancelling `±y` to `0`, pinching `shaman` on `y = 45.0`, and letting `SOLVER_IDLE_YIELDER_SHARE` (`85%`) snowplow `shaman` straight along `+x` into Marine range.
   - Gently parting around a lone open-space idle ally in `horizon.rs` (when open clearance holds and no enemy/`HoldPosition` backstop or idle cluster is present, preserving `E2-T5` `gap <= 1/64`, `S06`, and `S10`) plus widening `lateral_parting_impulse`'s rear-pinch tie-break cone in `horizon_pass.rs` eliminates the `7.2`-unit snowplow and restores `24 / 24` Marine wins in `38b` (`blue: (0, 1), red: (2, 8)`) disjoint from `38a`'s `24 / 24` Zergling wins (`red: (0, 0)`) while keeping `CS == S` `100%` intact.

5. **Charter Compliance (`AGENTS.md` §1.1, §4):**
   - Remaining swallowed `MovementMathError`s in `solver/horizon_band.rs` (`clamp_wall_clipped_reversals`, `compute_body_hard_clamp`, `settle_one_subpass_b_body`), `solver/horizon_primitives.rs` (`place_committed`, `closes_too_far`), and `locomotion.rs` (`i64::try_from(pursuit.max).unwrap_or(i64::MAX)`).
   - Remaining inline magic literals in `horizon_band.rs` (`7 / 32` duplicating `SOLVER_REVERSE_SPEED_CAP`, `/ 4`, `/ 2`, `* 8`, `from_raw(64)`), `frontier.rs` (`+ 50`, `5 * deficit / (2 * units)`, `1 / 20`, `/ 25`, `/ 4`, `/ 8_192`), `horizon.rs` (`7 / 20`, `3 / 4`, `/ 4`), `concave.rs` (`4 / 5`), and `locomotion.rs` (`18`, `7 / 2`, `2`, `4 * radius + 2`).
   - Missing `#[cfg(test)] mod tests` unit tests in `solver/horizon_band.rs` and `solver/horizon_primitives.rs`, and sparse unit tests in `frontier.rs` and `horizon.rs`.

6. **Loosened / Stale Tests & Missing Guards:**
   - `contact_solver_tests::the_shipped_rules_run_the_solver_pipeline_since_the_switch_over` carries a stale name while asserting `Horizon`.
   - `collision_and_immobility_tests::test_higher_priority_melee_slides_around_engaged_ranged_ally` loosened `ranged_drift` to `< 2.0` for `push_priority: 11` (`stag_behemoth`) instead of asserting exact weapon-band membership, bounded axial drift, and tight `r_ranged + r_melee` lateral parting. (`hangar_tests.rs` on `HEAD` is already byte-identical to `origin/main`.)
   - `stutter_step_tests.rs` `I2-T11` tests only seeds `1..=5` instead of `1..=20` with `hard == 1.0`; `solver_pipeline_tests.rs` lacks `the_canyon_march_has_no_zig_zag_under_horizon`; `horizon_battle_checks_tests.rs` lacks guards on `corridor` `T1`, `deep-queue` overlap/known-answers, and Battle 31 non-timeout.

7. **Upstream `origin/main` (`d828222e`) & Records (`DESIGN.md` §4–§5, `docs/plans/README.md`):**
   - `origin/main` advanced from `27ac4f14` to `d828222e`: `32f72bb6` (`ultralisk-cleave`: `SplashShape::Arc` for `B-19`, `CHECKSUM_SCHEMA_VERSION` `67 -> 68`, battles 15 and 27 move, `B-257` opened), `e6757e5e` (`b250-wp4a`: `ConvexBevel`), `53ad4924` (answers [Q0154](../questions/closed/0154-corner-fix-and-an-uninvolved-dodge.md) (a) and [Q0155](../questions/closed/0155-enemies-push-under-solver.md) (a)), `d828222e` / `b9c55327` (`missiles-wp6`: `B-231` and `B-253` fixed, Banshee turn rate `40.28°/s`, battles 20 and 35 move, 11th bench row `salvo`), and `df87abe2` (`2026-11-30-unit-matte-v2-and-glass-landing`, [Q0156](../questions/closed/0156-glass-bubble-ground-contact.md), `B-258`–`B-261`).
   - Because `ultralisk-cleave` took schema `68`, `MovementMemory::side_pref` bumps `CHECKSUM_SCHEMA_VERSION` to **`69`**.
   - `DESIGN.md` §4 must record `B-193` as **open / reduced** (not fixed) with exact `D-SHOVE-E` figures per [Q0155](../questions/closed/0155-enemies-push-under-solver.md) (a), qualify `B-219` with `deep-queue`, reconcile `B-241` with `WP-W2` ([Q0148](../questions/closed/0148-wall-clearance-wp2-on-solver.md) (a), [Q0154](../questions/closed/0154-corner-fix-and-an-uninvolved-dodge.md) (a)), and replace `DESIGN.md` §5's loaded-host native numbers with the 11-row Callgrind `Ir/tick` & `P(H)` table.

8. **Fresh Pre-Registered Seed Sets (`WP12`):**
   - Because `300,001..=301,000`, `9,100,001..=9,101,000`, and matrix `45th..68th` non-record seeds were already played in Round 1 (and `9,200,001..=9,201,000` / `69th..92nd` belong to `wall-clearance` `HA`, while `141st..164th` belong to `collision-classes` `HD`), `WP12` pre-registers **100% fresh, never-played** Acceptance and Held-Out seed sets and enforces a hard gate so neither is touched until `100%` of Development passes.

---

### 10.3 Remediation Work Packages (`WP9`–`WP12`)

#### Work Package `WP9` — Merge `origin/main` (`d828222e`), Schema `69`, Regressions, Disengagement & Open-Field Idle Parting
**Goal:** Rebase/merge `origin/main` (`d828222e`) cleanly, bump `CHECKSUM_SCHEMA_VERSION` to `69`, restore `PRE`'s saturated-ring standby (`corridor` & `deep-queue`), fix Battle 31's firing-line lateral runaway, and eliminate Battle `38b`'s open-field idle-caster snowplow without touching authored coordinates (`CS == S` preserved).

1. **Merge `origin/main` (`d828222e`) & Bump Checksum Schema to `69`:**
   - Merge `origin/main` (`d828222e`), preserving all upstream combat, map, and catalog additions (`SplashShape::Arc`, `ConvexBevel`, Banshee turn rate, `salvo` benchmark scenario, `DESIGN.md` rows `B-19`, `B-231`, `B-253`, `B-257`–`B-261`, and `docs/plans/README.md` entries).
   - Set `CHECKSUM_SCHEMA_VERSION: u32 = 69` in `crates/sim_core/src/checksum.rs` (keeping `SplashShape::Arc` + `MovementMemory::side_pref` in `checksum/encoding.rs`) and update `crates/sim_core/tests/checksum_state_tests.rs`.
2. **Fix `corridor` T1 & `deep-queue` Overlap Regressions (`crates/sim_core/src/movement/frontier.rs`):**
   - Remove `touching_standing_blocker_ahead` and restore `standby_target_eval` to return `EvalKind::Standby { straight: false, stand_now: true }` with `aim_point: stand_pt, ring_point: stand_pt` whenever a target's engagement ring has zero admissible open angles (`G-6` / `Q0089`: full-ring standby holds order and accrues zero stall while `TargetSpec::inner_ring` preserves `WP-C1` walk-under).
3. **Fix Battle 31 Firing-Line Lateral Runaway (`crates/sim_core/src/movement/horizon.rs`, `locomotion.rs`, `tuning.rs`):**
   - Add `pub(crate) const HORIZON_FIRING_LINE_MAX_TURN: u16 = 10_923;` (`~60°`) and `pub(crate) const HORIZON_FIRING_LINE_WAIT_SHELL: SimScalar = ratio(3, 20);` (`0.15` world units) to `tuning.rs`.
   - Pass `is_attack_move: bool` on `HorizonInput` (`true` when `ignored.is_none()` and the front order is `UnitOrder::AttackMove` or `UnitOrder::Follow { kind: FollowKind::AcquireMove, .. }`).
   - In `BodyScanModifiers` (`horizon.rs`), record:
     - `has_allied_attacker_shadow: bool` when an allied `attacking_at_start` body (`!obstacle_holds_ground`) emits a shadow in `cast_unpushable_body_shadow`, and
     - `has_hard_barrier_shadow: bool` when a wall segment (`!scratch.wall_segments.is_empty()`), enemy (`other.owner != body.owner`), `HoldPosition`/immobile/structure ally (`obstacle_holds_ground`), or higher-priority anchored ally emits a shadow, plus `touching_allied_front_ahead: bool` when an allied blocker ahead in the forward hemisphere lies within `r_a + r_b + HORIZON_FIRING_LINE_WAIT_SHELL`.
   - When `input.is_attack_move && modifiers.has_allied_attacker_shadow && !modifiers.has_hard_barrier_shadow`:
     - Pass `HORIZON_FIRING_LINE_MAX_TURN` (`~60°`) instead of `HORIZON_MAX_TURN` (`~160°`) to `free_arcs.closest_angle_with_margin`, so rear `AttackMove` units wrap forward-diagonally onto the immediate flanks of their firing line (`cos >= 0.5`) and **never** turn `90°–160°` backward/sideways to hike `13` world units outside `scan_range`.
     - When `closest_angle_with_margin` returns `None` under that firing-line cap: if `modifiers.touching_allied_front_ahead` is true (or `prev_heading.is_some()`), return `(SimVec2::ZERO, decay_side_pref(input.side_pref))` so deep-reserve ranged ranks wait cleanly behind Rank 1/2 until a slot opens or an enemy enters `scan_range`; otherwise step forward along `desired_dir` at `HORIZON_BOXED_THROTTLE` (`0.18 * step_budget`) so a Rank-2 unit `0.03` world units short of `scan_range` (such as Stalker `22` on Battle 31 seed 2) steps into `scan_range` and engages immediately.
   - Verify all non-firing-line scenarios (`hold-line`, `wedge`, `enemy-press`, `canyon`, `26`–`29`) are completely unaffected, Battle 31 resolves decisively (`end_tick < 1000`, one side `0`) on **`24 / 24`** development seeds, and Battle 33 has zero disengagements.
4. **Fix Battle `38b` Open-Field Idle-Caster Snowplow While Preserving `CS == S` (`crates/sim_core/src/movement/horizon.rs`, `solver/horizon_pass.rs`, `tuning.rs`, `crates/sim_core/tests/fixtures/matchup_matrix.ron`):**
   - **Do NOT edit authored coordinates, counts, or orders in `crates/sim_core/tests/fixtures/matchup_matrix.ron` (`mycelium_shaman` stays at `origin: (41.0, 45.0)` in `38a` and `38b`),** preserving `CS == S` bit-for-bit across all 1,464 matrix runs and both clashes (every column except `expectation_met`).
   - **Soft Open-Terrain Lone-Idle Deflection (`horizon.rs:312–315`, `tuning.rs`):** When `other` is an admitted equal-priority `other_idle` ally (`other.owner == body.owner && body.push_priority == other.push_priority && !obstacle_holds_ground`), emit a gentle core shadow `(phi - half, phi + half)` with `eff_r = (r_base * HORIZON_IDLE_PART_RADIUS_NUM / HORIZON_IDLE_PART_RADIUS_DEN).min(d - SimScalar::EPSILON)` (`3 / 4` of `r_base`), max half-angle `HORIZON_IDLE_PART_MAX_HALF` (`5_461 ≈ 30°`), within `r_base < d <= r_base.saturating_add(HORIZON_IDLE_PART_SHELL)` (`1.5` world units) **only when all four conditions hold**:
     1. `input.pathfinder.is_clear_within(input.map, other.pos, other.radius.saturating_add(HORIZON_IDLE_PART_CLEAR_MARGIN))` (`1.5` world units — `O(1)` 1-byte clearance check; `false` in narrow corridors like `E2-T5(Some(2))` and chokes like `S10`),
     2. `d > r_base` at tick start (so touching/overlapping movers in `push_priority_tests` and `S06` act via contact parting immediately),
     3. No enemy (`n.owner != body.owner`) or holding/immobile body (`obstacle_holds_ground`) in `input.neighbours` lies ahead of `other` along `desired_dir` (`checked_dot(n.pos - other.pos, desired_dir)? > SimScalar::ZERO`) within `other.radius + n.radius + HORIZON_IDLE_BACKSTOP_REACH` (`2.5` world units — **`false` in `E2-T5(None)` where enemy `post` stands `1.0` unit East of `idle`**, so `walker` casts zero shadow and presses `idle` straight to `gap <= 1/64` of `post`), and
     4. No other `idle` friendly body in `input.neighbours` stands within `other.radius + n.radius + HORIZON_IDLE_CLUSTER_GAP` (`0.5` world units) of `other` (**`false` in `S06`'s `4 x 2` idle cluster**, so movers march straight through and part multi-unit idle clusters `parted >= 2`).
   - **Anti-Pinch Unidirectional Rear Tie-Break (`solver/horizon_pass.rs:288–306`, `tuning.rs`):** In `lateral_parting_impulse`, when `checked_dot(rel_dir, v_hat)? > SimScalar::ZERO` (approaching `yielder` from behind), widen the `yielder.id.0 & 1 == 1` tie-break cone from `SOLVER_LATERAL_TIE_EPS` (`1 / 16`) to `SOLVER_LATERAL_PINCH_CONE` (`ratio(1, 2)`, `30°`), so two straddling march columns (`y = 44.5` and `y = 45.5` around `y = 45.0`) nudge `yielder` consistently to one side of the lane instead of cancelling `±y` to zero and snowplowing `yielder` forward.
   - **Disjoint Paired Control in `matchup_matrix.ron`:** Restore `38b`'s strict control claim `"Control of 38a: without Fungal Growth the same marines beat the zerglings"` and set **disjoint** expectations: `38a` `expect: (blue: (7, 12), red: (0, 0))` (tightened to exact post-fix Zergling-win range, `24 / 24` Zergling wins) vs `38b` `expect: (blue: (0, 1), red: (2, 8))` (`24 / 24` Marine wins, `0` Zerglings alive, `0..1` idle caster).

---

#### Work Package `WP10` — Best-Practice Algorithmic Performance Cleanup (`C-0 >= 55` Projected TPS Across All 11 Rows)
**Goal:** Apply only clean, idiomatic, best-practice structural fixes for the three Callgrind hotspots so every one of the **11** rows of `crates/sim_core/benches/throughput_scenarios.ron` (including `128x128, 400`, `64x64, 400`, and `salvo`) clears `P(H, row) >= 55.0` ticks/s with zero ugly micro-optimizations.

1. **Short-Circuit `leg_blocked` Behind `refused` in `MotionDraft::propose_step` (`crates/sim_core/src/movement/locomotion.rs:2426–2437`):**
   - Move the `!policy.permits_segment(map, actor.position, next) || (context.horizon.is_some() && self.proposal.route(actor).len() <= 1 && !probe_permits(map, pathfinder, policy, actor.position, next))` check **inside** `if refused && self.ground && self.cooled_down && !self.proposal.route(actor).is_empty()`.
   - Eliminates `400` full-map `permits_segment` + `probe_permits` sweeps per unrefused tick (`~73%` of `128x128, 400` instructions) with **100% bit-identical** behaviour!
2. **Gate `MotionDraft::unwrap_horizon_walk_leg` on `wall_within_horizon` (`locomotion.rs:2144–2178`):**
   - Mirror `MotionDraft::chase` (`locomotion.rs:2478`): return early from `unwrap_horizon_walk_leg` when `!wall_within_horizon(scene.map, scene.pathfinder, self.entry, pos)`.
   - Preserves immediate choke-shoulder unwrapping whenever any wall or cliff lies within `max(speed * 18, radius * 3.5, 2.0)` world units (`S04`, `S05`, `S24`, `B-241`), while skipping redundant full-map `first_leg_disc_blocked` sweeps in open terrain (`upkeep_route` still runs `route_is_usable` on `check_route` every `ROUTE_CHECK_PERIOD = 8` ticks). Document with a `// PERFORMANCE RATIONALE:` (`C11`) comment block (`Why:` / `What:` / `Trade-off:`).
3. **`O(1)` Point-Clearance Shortcut & Local-Span Guard in `segment_is_passable` (`crates/sim_map/src/pathfinding.rs:605–622`, `crates/sim_map/src/navmesh/search.rs:1281`):**
   - Keep `NavMesh::contact_free_box` and `NavMesh::contact_free_near` (`crates/sim_map/src/navmesh/mod.rs:1088–1133`) **`100%` unchanged**, so `Pathfinder::is_clear_within` (`pathfinding.rs:722–737`, called by `cast_wall_shadows` in `horizon.rs:193` across `~10x10..16x16`-cell horizons) keeps its `O(1)` 1-byte `clearance_at` fast check + `9x9` `contact_free_near` near-wall fallback, and `wall_contact_tests.rs`'s exhaustive contract test (`box_hits >= 50`) stays untouched.
   - In `Pathfinder::segment_is_passable` (`pathfinding.rs:605–622`), when `start == goal` (`disc_fits_at`, called 24x per engagement ring) and `request` is all-known (`request.vision.is_none() && request.known_structures.is_none() && !request.block_unexplored_ramps`), return `true` immediately in `O(1)` when `self.is_clear_within(map, start, request.radius)` holds.
   - In `navmesh::search::segment_is_passable` (`navmesh/search.rs:1281`), guard `mesh.contact_free_box(map, a, b, request.radius)` with `const MAX_BOX_PRECHECK_SPAN: SimScalar = SimScalar::from_raw(4 << 32);` (`(a.x - b.x).abs() <= MAX_BOX_PRECHECK_SPAN && (a.y - b.y).abs() <= MAX_BOX_PRECHECK_SPAN`, `4` world units per axis): short local steps (`step_toward`, `disc_fits_at`, `predicted_target_center`) keep `contact_free_box`, while long route legs (`> 4` cells span, such as a `108`-cell diagonal) skip the `O(L^2)` rectangle scan in `O(1)` and run the 1D `O(L)` `segment_clear` flood directly. `100%` bit-identical and documented with `// PERFORMANCE RATIONALE:` (`C11`).
4. **No Ugly Micro-Optimizations:** Do not introduce unsafe code, unreadable bit-twiddling, or behavioural approximations anywhere; if all 11 Callgrind rows already clear `P(H, row) >= 55.0` ticks/s after items 1–3, stop optimizing immediately per the owner's instruction.

---

#### Work Package `WP11` — Charter Hygiene, Subsystem Unit Tests & Regression Guards
**Goal:** Satisfy every Charter §1.1 and §4 item (`0` swallowed `MovementMathError`s, `0` inline magic numbers, thorough unit tests per module, tightened test assertions, and automated regression guards).

1. **Propagate Every `MovementMathError` to `SimulationDiagnostic::MovementInvariant` (`AGENTS.md` §1.1, `C12`):**
   - `crates/sim_core/src/movement/solver/horizon_band.rs`:
     - Pass `report: &mut impl FnMut(MovementInvariant)` to `clamp_wall_clipped_reversals`, replacing every `let Ok(..) else { continue }`, `.is_ok_and(..)`, `if let Ok(Some(settled)) = terrain(..)`, and `if let Ok(rebounded) = bound_friendly_horizon_step(..)` with a single `Result<(), MovementMathError>` step reporting `MovementInvariant::Arithmetic { entity: body.id, operation: "horizon wall reversal clamp", source }` on `Err`.
     - Propagate `Err(source)` to `report` in `compute_body_hard_clamp` (`"horizon hard clamp bound"`) and `settle_one_subpass_b_body` (`checked_vec_add` and `resolve_wall_body_pinch`, `"horizon hard clamp pinch"`).
   - `crates/sim_core/src/movement/solver/horizon_primitives.rs`:
     - Propagate `walk.step()` errors in `place_committed` (`"contact solver committed walk"`) and convert `closes_too_far` (`line 722`) to return `Result<bool, MovementMathError>`, reporting any arithmetic fault through `report` at both call sites (`place_committed` and `settle_one_subpass_b_body` / `move_planned`).
   - `crates/sim_core/src/movement/locomotion.rs`:
     - Replace `i64::try_from(pursuit.max).unwrap_or(i64::MAX)` (`lines 2498, 2509`) with a checked helper `pursuit_max_scalar(pursuit.max).map_err(self.fault())?` returning `Result<SimScalar, MovementMathError>`.
2. **Consolidate All Remaining Inline Magic Literals into `crates/sim_core/src/movement/tuning.rs` (`AGENTS.md` §1.1):**
   - `horizon_band.rs`: replace duplicated `top_speed * 7 / 32` (`line 314`) with `top_speed.saturating_mul(SOLVER_REVERSE_SPEED_CAP)`; extract `/ 4` (`SOLVER_M1_MIN_SPEED_DIV`), `/ 2` (`SOLVER_REVERSE_CONE_SLOPE`), `* 8` (`SOLVER_RING_PIN_RATIO`), and `SimScalar::from_raw(64)` (`SOLVER_WALL_PINCH_SLACK`).
   - `frontier.rs`: extract `+ 50` (`FRONTIER_UNLEASHED_STANDBY_PENALTY`), `5` and `2` in pocket deficit (`FRONTIER_POCKET_DEFICIT_NUM`, `FRONTIER_POCKET_DEFICIT_DEN`), `1 / 20` (`FRONTIER_MIN_CHORD_LEN`, `FRONTIER_SKIRT_MIN_OFFSET`), `/ 25` (`FRONTIER_CHORD_END_MARGIN_DIV`), `/ 4` (`FRONTIER_REVERSE_VEL_DIV`), and `/ 8_192` (`FRONTIER_SIDE_PREF_DIV`).
   - `horizon.rs`: extract rotary shift `7 / 20` (`HORIZON_ROTARY_SHIFT_NUM`, `HORIZON_ROTARY_SHIFT_DEN`), rotary half `3 / 4` (`HORIZON_ROTARY_HALF_NUM`, `HORIZON_ROTARY_HALF_DEN`), and `/ 4` (`SOLVER_M1_MIN_SPEED_DIV`).
   - `concave.rs`: extract `side_pref * 4 / 5` (`HORIZON_SIDE_DECAY_NUM = 4`, `HORIZON_SIDE_DECAY_DEN = 5`).
   - `locomotion.rs`: reuse `HORIZON_WALL_SPEED_TICKS`, `HORIZON_WALL_RADIUS_FACTOR`, and `TERRAIN_GUARD_HORIZON` in `wall_within_horizon`, and extract `4 * radius + 2` to `HORIZON_MELEE_NUDGE_RADIUS_FACTOR` and `HORIZON_MELEE_NUDGE_MAX_SLACK` in `tuning.rs`.
3. **Add Subsystem `#[cfg(test)] mod tests` Unit Suites (`AGENTS.md` §4):**
   - `crates/sim_core/src/movement/solver/horizon_band.rs`: unit tests covering (a) `bound_friendly_horizon_step` open-ground `-1 / sqrt(5)` cone vs `near_wall` `SOLVER_REVERSE_SPEED_CAP` cap, (b) `keep_horizon_rings` melee tangential curve vs ranged 2D band freedom vs non-touching `CollisionClass` walk-under, (c) `clamp_wall_clipped_reversals`, (d) `build_subpass_b_csr` canonical `EntityId` ordering and inactive fast exit, and (e) `clamp_against_neighbour` + `resolve_wall_body_pinch`.
   - `crates/sim_core/src/movement/solver/horizon_primitives.rs`: unit tests covering (a) `Walk::step` and `place_committed` `E-2` gap-closing bound, (b) `bound_enemy_steps` multi-enemy simultaneous guard scaling, (c) `ring_step`, `in_band`, `band_admits`, and `keep_bands`, and (d) `restore_bands` end-of-solve recovery.
   - `crates/sim_core/src/movement/frontier.rs`, `horizon.rs` & `solver/horizon_pass.rs`: expand `#[cfg(test)] mod tests` to cover `engagement_ring_radius`, `predicted_target_center` wall clamping (`S18`), `compute_ally_ring_interval` melee outer-row filtering (`S22`), `standby_target_eval` `FrontierAim::Stand` return, `chord_occlusion_cost`, `HORIZON_FIRING_LINE_MAX_TURN` vs `HoldPosition` `160°` wrap, open-terrain lone-idle deflection vs enemy-backstop/corridor/cluster suppression, `SOLVER_LATERAL_PINCH_CONE` straddle parting, `apply_heading_continuity`, and `emit_comoving_bumper`.
4. **Tighten Existing Tests & Add Permanent Regression Guards:**
   - `crates/sim_core/tests/contact_solver_tests.rs`: rename `the_shipped_rules_run_the_solver_pipeline_since_the_switch_over` to `the_shipped_rules_run_the_horizon_pipeline`, and add `walker_half_a_unit_short_passes_stationary_enemy_without_moving_it_under_horizon` (`E2-T3` half-unit-short walker).
   - `crates/sim_core/tests/collision_and_immobility_tests.rs`: tighten `test_higher_priority_melee_slides_around_engaged_ranged_ally` so `check_higher_priority == true` (`push_priority: 11` parting `push_priority: 10`) asserts exact weapon-band membership on every tick (`0` out-of-band ticks), axial drift `< 0.25`, and lateral parting `<= r_ranged + r_melee + 0.10`, plus verify the `Solver` pipeline control (`< 0.15`); confirm `git diff origin/main -- crates/sim_core/tests/hangar_tests.rs` remains empty.
   - `crates/sim_core/tests/stutter_step_tests.rs`: expand `a_move_order_steps_on_the_next_tick_under_horizon` and `an_attack_order_resumes_fire_under_horizon` from `1..=5` to **`1..=20`**, asserting `hard == 1.0` on every scene (`I2-T11`).
   - `crates/sim_core/tests/solver_pipeline_tests.rs`: add `the_canyon_march_has_no_zig_zag_under_horizon` on `showcase_canyon` (`0` velocity zig-zags `> 8°`).
   - `crates/sim_core/tests/horizon_battle_checks_tests.rs`: add permanent guards for (a) `corridor` `T1` (`M1 == 0.00, M1-hi == 0.00`) and `fo_move_max <= 0.01` on seeds `1..=50`, (b) `deep-queue` `fo_move_max <= 0.02` and known-answer pass rate `>= Solver` on seeds `1..=50`, and (c) Battle 31 decisive resolution (`end_tick < 1000`, one side `0`) across all 24 development seeds and zero timeouts on any matrix battle where `Solver` resolves across all 24 development seeds.

---

#### Work Package `WP12` — Strict 3-Stage Verification on Freshly Registered Seeds, Golden Re-Record & Accurate Records
**Goal:** Verify `100%` of Development checks first, then run the freshly registered Acceptance and Held-Out seed sets once each, re-record the four-build deterministic goldens at schema `69`, update `DESIGN.md` §4–§5, `docs/evidence/2026-11-28-unified-crowd-horizon.md`, and `docs/plans/README.md`, and pass `cargo gate package`.

1. **Fresh Pre-Registered Seed Sets (Verified Unused Repo-Wide):**
   - **Stage A — Development (run first; iterate only here if needed):**
     - Harness (all 13 families + `mirror`): seeds **`1..=1,000`** (plus `--permute 7` across all families for `H-3` `PermDiff == 0`).
     - Matchup matrix (all 61 battles): **`24` development seeds** (`4` of record + first `20` non-record seeds, `--seeds 20`).
     - Clashes (`pulse_bot`, `razor_mantis`): **`5` development seeds** (`seed 7` + first `4` extra seeds, `--seeds 4`).
     - Throughput (`C-0` Callgrind): all **`11` rows** of `crates/sim_core/benches/throughput_scenarios.ron` (`0` and `300` measured ticks, arms `S` and `H` in one session under `flock ~/scratch/gate.lock`), requiring `P(H, row) = Q(row) / I(H, row) >= 55.0` ticks/s on every one of the 11 rows (calibrating `Q(salvo)` from quiet-host `Solver` when 1-minute load `< 8`, or from `I(S, salvo)` and the quiet-host `64x64, 400` / `brood` IPC rate when load `>= 8`, recording the host load explicitly).
     - **Hard Gate:** Do **NOT** execute Stage B or Stage C until **every** check of Stage A passes `100%` (`CS == S` across all 1,464 matrix runs and both clashes, `C-0 >= 55.0` on all 11 rows, `T1` green on every family/battle/clash including `corridor == 0.00 / 0.00`, `deep-queue` `fo_move_max` & known-answers restored, `H-S1 == 0`, `H-S2 == 0`, `H-S3` within `S` upper bound, `H-3 == 0`, `H-7` `1,000 / 1,000`, `F-1'`/`F-2'` green, Battle 31 `0 / 24` timeouts, Battle `38a`/`38b` `24 / 24` disjoint wins).
   - **Stage B — Fresh Acceptance (run ONCE after Stage A is 100% green):**
     - Harness (all 13 families + `mirror`, arms `S` and `H`): seeds **`400,001..=401,000`**.
     - Matchup matrix (all 61 battles, arms `S` and `H`): the tool's **`93rd` to `116th` non-record seeds** (`--seed 96` through `--seed 119`, `24` fresh seeds per battle).
     - Clashes (`pulse_bot`, `razor_mantis`, arms `S` and `H`): seeds **`101..=105`**.
   - **Stage C — Fresh Held-Out (run ONCE after Stage B is 100% green):**
     - Harness (all 13 families + `mirror`, arms `S` and `H`): seeds **`9,300,001..=9,301,000`**.
     - Matchup matrix (all 61 battles, arms `S` and `H`): the tool's **`117th` to `140th` non-record seeds** (`--seed 120` through `--seed 143`, `24` fresh seeds per battle, strictly disjoint from `HD`'s `144..=167`).
     - Clashes (`pulse_bot`, `razor_mantis`, arms `S` and `H`): seeds **`201..=205`**.
2. **Four-Build Golden Re-Record (`CHECKSUM_SCHEMA_VERSION = 69`):**
   - Re-record `crates/sim_core/tests/fixtures/golden_replay.ron` and `golden_replay_orders.ron` once on the final merged tree and verify bit-identical passes across **all four builds**: native debug, native release, `wasm32-wasip1` debug, and `wasm32-wasip1` release, plus `cargo check -p sim_types -p sim_map -p sim_core --target wasm32-unknown-unknown`.
3. **Accurate Records (`DESIGN.md` §4–§5, Evidence & Plan Index):**
   - `DESIGN.md` §4:
     - `B-192`: **fixed** (`28_100_lings_vs_10_immortals` `24 / 24` Zergling wins, `known_bug` removed).
     - `B-193`: **open (reduced, not fixed)** per [Q0155](../questions/closed/0155-enemies-push-under-solver.md) (a) — state exact post-merge `D-SHOVE-E` figures across the 1,464 matrix runs, `clash_razor_mantis`, and `enemy-press`, keeping `B-193` open until `H-S3` reads `0`.
     - `B-219`: **fixed in combat crowds; `deep-queue` reported** with exact post-fix `F-1'`/`F-2'` and `deep-queue` figures.
     - `B-220`, `B-225`: **fixed** (`H-S2 == 0` everywhere; `gap` overlap `0.025` vs `0.120`).
     - `B-241`: **reconciled with `WP-W2` ([Q0148](../questions/closed/0148-wall-clearance-wp2-on-solver.md) (a), [Q0154](../questions/closed/0154-corner-fix-and-an-uninvolved-dodge.md) (a))** — measure `route_trace` on `showcase_canyon` (`S` vs `H`) alongside `the_canyon_march_has_no_zig_zag_under_horizon` and record the exact `route_clearance` figures, keeping `B-241` open for `WP-W2` if any `route_clearance` cutting-leg residual remains on `showcase_canyon`.
     - Preserve every upstream `origin/main` bug row (`B-19`, `B-231`, `B-253`, `B-257`–`B-261`).
   - `DESIGN.md` §5: replace the loaded-host wall-clock claim with the exact 11-row Callgrind `Ir/tick` (`I(S)`, `I(H)`, `H/S`, `Q(row)`, `P(H, row) >= 55` ticks/s) table (recording native wall-clock only if 1-minute load `< 8`).
   - Update [docs/evidence/2026-11-28-unified-crowd-horizon.md](../evidence/2026-11-28-unified-crowd-horizon.md) with the complete post-merge Stage A (`1..=1,000`), Stage B (`400,001..=401,000`), Stage C (`9,300,001..=9,301,000`), 11-row Callgrind `C-0`, `CS == S` identity check, Battle 31, Battle 33, and Battle `38a`/`38b` tables.
   - **Plan Status While Unmerged:** Keep both `docs/plans/2026-11-28-unified-crowd-horizon.md` (`Status: Active`) and its chronological row in `docs/plans/README.md` (`Active`, keeping the `[evidence](../evidence/2026-11-28-unified-crowd-horizon.md)` link) at **`Active`** on the branch while unmerged; flip to `Done` only when merging to `main`.



---

## 11. Amendment 7 — The Owner's Request to Fix Horizon: Target Commitment, Merge of `main` (Schema 70), Queue Completion, Charter Remnants, B-241 on Horizon and Fresh Acceptance (`WP13`–`WP20`)

- **Date:** 2026-11-30. **Author:** planning agent for the orchestrator (charter §6, full plan level: the work moves
  battle outcomes, goldens and the checksum schema).
- **Branch:** `horizon-fix`, cut from `origin/unified-crowd-horizon` `3cc363b0`. `unified-crowd-horizon` itself is
  never pushed to or rewritten; every package below commits on `horizon-fix` (or on branches cut from it).
- **Inputs:** the third review (`docs/reviews/2026-11-30-unified-crowd-horizon-third-review.md` on `main`, verdict
  NOT READY narrowly), the re-review (`2026-11-29-unified-crowd-horizon-re-review.md`), evidence and scripts under
  `~/scratch/horizon-review-3/`, WP-W2's instruments under `~/scratch/wall-clearance-w2/`, and planning's own scratch
  measurements under `~/scratch/horizon-fix/` (§11.3; development seeds only).

### 11.1 The owner's request, and how Q0153 and Q0147 now read

> *"please fix the unified-crowd-horizon in one of the following rounds. I hope that the remaining problems are easy
> to fix. (I think it could also fix the wall-clearance bug)"* (owner, 2026-11-30, verbatim)

- **Q0153** was closed (a): Horizon stays on its branch while movement work continues on `Solver`. The request is a
  later, explicit owner direction that chooses what Q0153 offered as (b), "fix and re-judge". It is recorded here as
  the authority for this amendment. Q0153 stays closed; its resolution gains a line pointing at this amendment (WP19).
- **Q0147** (a) said "no further solver redesign rounds". This amendment is not a new design round: it fixes the
  defects three reviews found in an existing pipeline, at the owner's request. Any package below that would need a new
  mechanism beyond those named here stops (§11.6) instead of growing into one.
- **Still open: switching `main`'s pipeline.** Merging this branch makes `Horizon` the shipped pipeline (D-1) and
  moves every battle. "Fix" reads naturally as "fix it so that it can ship", but the owner has not said that the
  shipped default changes, and work in flight on `Solver` (WP-W2, WP-W3) depends on the answer. The orchestrator files
  it on `main` as **Q0159** (draft in §11.8), default (a): Horizon replaces `Solver` as the shipped pipeline once WP20's
  final review finds it merge ready; `Solver` stays selectable in the catalog.

### 11.2 Scope: every open item, mapped to a package

| # | Item (third review §8 and the orchestrator's brief) | Package |
|---|---|---|
| 0 | **Blocker:** zergling target churn against large targets (battle 27 seed 1: 807 switches vs `Solver`'s 126; engaged share 0.073 vs 0.222) and battle 26 seed 16 lost | WP14 (+ guard in WP18) |
| 1 | Merge `main` (now `f7394bb2`, 77 commits past `d828222e`): schema 70, conflicts, goldens on four builds, sandbox checksum, battles 16b and 34 re-measured | WP13 |
| 2 | Battle 26 seed 16 and 36a seed 21 misses: explain or restate | WP14 (traced), WP19 (records) |
| 3 | Queue completion in single-file queues (`corridor` 1,636 → 1,366 of 1,803; `deep-queue` 3,525 → 3,290 of 3,809) | WP15 |
| 4 | Charter remnants (two dropped errors, inline tuned numbers, WP9 values vs plan, constants documented by battle, the assist goal's SC2 basis, three new `too_many_arguments`, a test doc/assert mismatch) | WP17 |
| 5 | General guard: no matrix battle times out where `Solver` resolves | WP18 |
| 6 | Battle 28's fixture comment (B-193 is open), battle 31's 20/4 → 15/9, record of misses | WP19 |
| 7 | Seeds: Stage B/C played HB's and HC's matrix columns; new acceptance needs fresh, registered sets | §11.7 (registered here) |
| 8 | The owner's hint: does Horizon fix B-241? Port D-A3? | §11.4 (measured), WP16 |
| 9 | WP-W2's fate | §11.5 (recommendation) |

### 11.3 What planning measured (scratch, development seeds only)

Everything here used the matrix's 24 development seeds (4 of record and the tool's first 20 others), the showcase
seeds `default` and 1 to 8, and the crowd scenes 1 to 8, all already played by earlier reviews. No acceptance or
held-out seed was touched. Prototype binaries are scratch builds of `3cc363b0` with an environment switch; nothing
from them is committed. Scripts: `~/scratch/horizon-fix/scripts/` (`churn.py`, `churn2.py`, `snap.py`, `orbit.py`,
`eng.py`, `boot.py`, `queue1.sh`, `wc_legs_horizon.rs`); outputs `~/scratch/horizon-fix/out/`; the prototype diff
(P1 and P2 behind environment switches, scratch only) `~/scratch/horizon-fix/proto-p1-p2.diff`.

#### 11.3.1 The churn, located

From the review's traces (`~/scratch/horizon-review-3/out/trace/{S,H}/27_100_lings_vs_8_ultralisks/seed_1_units.csv`),
counting a switch whenever a zergling's `target` changes:

| Arm | Switches | Median ticks since that unit's previous switch | Switches within 2 / 5 ticks | To an enemy that is not the nearest | Consecutive "not nearest → not nearest" | Activity at the switch |
|---|---:|---:|---|---:|---:|---|
| S (`Solver`) | 126 | 23 | 12 / 25 | 15 | 3 | 87 approaching, 19 flanking, 16 engaged |
| H (`3cc363b0`) | **807** | **3** | 361 / 612 | **585** | **338** | 589 approaching, 206 flanking, 3 engaged |

Battle 26 seed 16 reads the same (H: 512 of 693 switches to an enemy that is not the nearest; S 14 of 161).

**Mechanism.** In `SimWorld::frontier_aim` (`frontier.rs`), an `Acquired` chaser whose current target is *open* but
not "unbeatable" or "unoccluded direct" re-scores up to seven other enemies every tick and takes the lowest score.
The score has discrete terms that jump by much more than the current-target stickiness
(`FRONTIER_STICKINESS_BONUS` = 0.45): one chord blocker adds `FRONTIER_CHORD_BLOCKER_WEIGHT` = 2.2, the pocket
penalty up to 2.5, the pocket spike 18. As the crowd moves, a single body crossing a chord flips the arg-min, so a
zergling approaching a clump of eight large ultralisks is re-pointed every few ticks, mostly to a farther enemy, and
walks a different line each time. Phase 4 (`target_acquisition.rs`, B-9 rule) does not cause it: Amendment 1's
cooperation already defers to the frontier while the chaser holds a slot.

**The fix is a commitment rule, not a retuned weight** (WP14, D-H7a). Prototype P1 adds one condition: an `Acquired`
chaser keeps its current target while that target's engagement ring has an admissible open angle; spill-over is
evaluated only when the current target evaluates to `Standby` (no admissible angle). Measured on the 24 development
seeds (whole matrix, 1,464 runs):

| Battle (blue = zerglings) | S engaged / strikes per 1,000 unit-ticks [95 % CI] | H | P1 (commitment rule) | Wins b/r/− S → H → P1 |
|---|---|---|---|---|
| 26 vs colossi | 0.310 / 26.2 [0.304–0.315 / 25.7–26.6] | 0.323 / 27.1 | 0.314 / 26.3 | 24/0/0 → 23/1/0 → 23/1/0 |
| **27 vs ultralisks** | **0.222 / 20.4** [0.213–0.231 / 19.7–21.2] | **0.073 / 7.1** | **0.106 / 10.7** [0.100–0.113 / 10.1–11.2] | 0/24/0 all arms |
| 28 vs immortals (B-192) | 0.205 / 17.4 | 0.280 / 23.3 | 0.269 / 22.3 | 6/18/0 → 24/0/0 → **24/0/0** |
| 29 vs stalkers | 0.125 / 10.8 | 0.174 / 14.7 | 0.168 / 14.1 | 24/0/0 all arms |
| 31 marauders vs stalkers | — | — | — | 20/4/0 → 15/9/0 → 16/8/0 |
| 33 marines vs zealots | — | — | — | 24/0/0 → 10/13/1 → 15/6/3 |
| 36a storm | — | — | — | 24/0/0 → 23/1/0 → **24/0/0** |

On battle 27 seed 1, P1 switches **40** times (807 under H), never to a farther enemy, 35 of them while engaged; the
median gap between a unit's switches is 66 ticks. B-192 stays fixed (28: 24 of 24). 36a seed 21 resolves. Battle 26
seed 16 still loses, and seed 8 now loses instead (one colossus left): battle 26's miss is not churn alone (WP14 item 3).

**What P1 does not fix.** Battle 27's engaged share rises only from 0.073 to 0.106, against `Solver`'s 0.222. The
churn was half the story. In P1's seed-1 trace (ticks 100–130), the approaching zerglings walk a median 3.58 world
units while closing only 0.98 on their (mostly stationary, engaged) target and sweeping 16° around it (ticks 130–160:
3.92 walked, 0.49 closed, 55° swept); under S they walk 1.81 to close 0.78. At tick 120, 51 zerglings are
"approaching" at a median 4.2 units from their target's centre under P1, against 18 at 2.5 under S, where 12 more
stand "blocked", pressed against the front. Horizon's zerglings travel round the clump towards open arcs on its far
side while the cleave kills them; `Solver`'s press in at the near side and take the first slot that opens. A second
prototype (P2: the kept slot stored in the target's frame so a moving target does not invalidate it) changed nothing
(seed 1: 680 switches alone, 38 with P1, engaged share no better); it is recorded as a negative result and not
carried. WP14 item 2 traces and fixes this second cause.

**P1 in the harness** (seeds 1–1,000, six families): `corridor`, `deep-queue`, `surround-moving`, `hold-line` and
`wedge` are byte-identical to H, so the commitment rule does not touch the queue-completion loss (WP15 is a separate
cause). `enemy-press` moves in 999 scenes: answers 496 → 494, hard failures 665 → 670, completions 229 → 236, but
`rev_amp` 3,756 → 4,318 (+15 %) and `fo_move_over` 5,955 → 7,591. WP14 must read `enemy-press`'s T1 (M1, M1-hi)
against S's bound before accepting D-H7a; a rise there is traced, not tolerated.

**P1's other movements** (24 development seeds): misses of record 0 → 3 (`38a` seed 11, `38b` seed 11, `40` seed of
record), all on bounds that WP9 set to Horizon's own measured range ("tightened to exact post-fix … range",
Amendment 6 WP9 item 4): 38b's marines win with 9 left against a bound of 8, 38a's zerglings win with 6 left against
7. Bounds fitted to one build are a test-set fit (owner, 2026-11-20); WP19 restates them from the claim.

#### 11.3.2 B-241 on Horizon (the owner's hint), measured with WP-W2's own instruments

Arms: **CS** = the branch binary with `pipeline: Solver` (proven identical to `main`'s `Solver` by the third review;
its ramp-W figures below equal WP-W2's base `pb` exactly), **H** = Horizon, and WP-W2's candidate **pc** (`Solver` with
the held-leg rule and D-A3, from `~/scratch/wall-clearance-w2/cmp/pc/`). Instruments: `wc_legs` (WP-W2's per-leg
M-5b meter, `~/scratch/wall-clearance-w2/scripts/wc_legs.rs`, built on the Horizon tree with a `solver|horizon`
argument), `route_trace`'s clearance meter (M-1 to M-4, H-W1 deepest, H-W2 deeper unit-ticks), WP-W2's `legs.py` and
wall-clearance's `compare.py`. Showcase and showcase_effects, seeds `default` and 1 to 8, 3,000 ticks; crowd scenes
seeds 1 to 8 (144 scenes). Output: `~/scratch/horizon-fix/out/b241/` (`legs-CS-H.md`, `cmp-CS-H.md`).

| Figure | CS (`Solver`) | **H (Horizon)** | pc (WP-W2 on `Solver`) | WP-W2 target / hard check |
|---|---:|---:|---:|---|
| M-5b longest held cutting walk leg, showcases (18 runs) | 122 | **151** | 8 | ≤ 19 |
| Held legs over 19 ticks, showcases | 27 | **27** | 0 | 0 |
| M-5b longest held leg, crowd scenes | 110 | **89** | 19 | ≤ 19 |
| Held legs over 19 ticks, crowd scenes | 367 | **451** | 0 | 0 |
| M-3 reversals, ramp W channel, nine seeds (`showcase`) | 9 | **9** | 0 | the rhino-13 reversal gone |
| M-1 / M-4, ramp W channel (`showcase`) | 333 / 235.4 | **504 / 279.1** | 366 / 246.3 | not worse |
| M-1 / M-2 / M-3 / M-4, whole map (`showcase`) | 3,844 / 10,537 / 259 / 3,309 | **935 / 4,509 / 9 / 492** | 2,784 / 9,454 / 91 / 1,865 | not worse |
| H-W1 deepest unit-tick | ≤ 2.1 × 10⁻⁶ | **≤ 9.4 × 10⁻¹⁰** | ≤ 5.1 × 10⁻⁶ | ≤ 2.4 × 10⁻⁵ |
| H-W2 deeper unit-ticks, nine seeds, both scenarios | 2 | **0** | 1 | ≤ base |

**Answer to the owner's hint: no, Horizon does not fix the wall-clearance bug.** Horizon removes most wall contact in
crowds (whole-map wall ticks −76 %, reversals 259 → 9, the central block 3,268 → 232) and never presses a body into a
wall (H-W1, H-W2). But B-241 itself, a unit holding a route leg that cuts a wall corner, is unchanged or worse: the
longest held cutting leg is 151 ticks (122 under `Solver`), 27 legs on the showcases still exceed 19 ticks, the crowd
scenes have more of them (451 against 367), the ramp-W reversal count stays 9, and ramp W's wall contact rises.
Horizon's `unwrap_horizon_walk_leg` acts only on a leg's first disc test near walls and never refuses a held leg that a
crowd pushed off its line. WP-W2's two rules address exactly that and reach the target (8 and 0) on `Solver`. Also
measured: the `showcase` battle's outcome differs on eight of the nine seeds (player 1 wins six under CS and none
under H; player 0 wins six under H; time-outs move from three seeds to three others); WP20 reports it with the
showcase battle's claim, if any.

So the two are complementary: Horizon fixes crowd-on-wall contact, WP-W2 fixes held legs. WP16 carries WP-W2's
mechanism onto Horizon.

### 11.4 Decision on D-A3 and the held-leg rule

- **D-A3** (WP-W2 Amendment 3: a route starting inside the first corner's rounding circle leaves along its own
  tangent) is a route-emission rule in `sim_map` (`navmesh/funnel.rs`). It reads no pipeline, has no constant, and is
  proved on constructed geometry (A3.5). It applies to Horizon unchanged: any re-search that starts in a corner's
  margin, which Horizon's crowd also produces, otherwise gets the radial first leg. **Port it** (WP16 step 1).
- **The held-leg rule** (WP-W2 D-2 items 1–2: `probe_permits` instead of `permits_segment` in `route_is_usable`'s
  first-leg test and in `propose_step`'s refusal) is what moves M-5b. On `Solver` it stopped on own-step zig-zags after
  re-plans (B-260 on the W2 branch, Q0154 (a)); a diagnosis agent is on that now (`w2-a9-plan` / `w2-diag`). Horizon's
  `propose_step` already applies `probe_permits` when the route has one leg left, so on Horizon the rule is a
  narrower change. **Port it as a measured step** (WP16 step 2), after the diagnosis agent reports, with WP-W2's own
  acceptance (M-5b ≤ 19 per held leg; H-W1, H-W2; the split zig-zag guards of Q0154 (a), now run under Horizon) and
  stop rule S-H5.

### 11.5 Recommendation on WP-W2 (the orchestrator decides)

**Pause WP-W2 on `Solver` after its diagnosis round reports; do not supersede it yet; port its mechanism to Horizon in
WP16.**
- Do not stop the diagnosis agent now (it is running, and its finding about re-plan jitter is needed by WP16 either
  way).
- Do not start another `Solver` build round for WP-W2 while Q0159 is open: if Horizon ships, a `Solver`-only fix to
  route following would be measured and merged for a pipeline that is about to stop being the default.
- D-A3 is independent of either pipeline. If the orchestrator wants it on `main` sooner, it can be extracted from
  `e9b35ad1`/`25b3f1cc` (the `funnel.rs` part, its tests and the `contour_route_checksum` re-pin) as its own small
  package on `main`; WP16 then only re-measures it under Horizon.
- If the owner answers Q0159 (b) (keep `Solver`), WP-W2 resumes on `Solver` as planned and WP16 step 2 is dropped.
- WP-W3 (B-242) waits for the same answer; its seed set HE stays reserved to it.

Side finding: the W2 branch's `8e4a6e5e` files bug **B-260**, but `main` now uses numbers up to B-262; WP-W2's records
must renumber it at its merge (next free on `main`: B-263; this amendment takes B-263 below).

### 11.6 Work packages

Order is binding: WP13 first, so that every later measurement is taken on the merged tree. One building agent at a
time on `horizon-fix` (charter §4.3); WP17 may run beside WP15 only in a separate worktree, since they touch different
files. Sizes: XS < ½ day, S ≈ 1 day, M ≈ 2–3 days.

#### WP13 — Merge `main` (`f7394bb2` or newer), schema 70 (M)

**Files:** `crates/sim_core/src/checksum.rs`, `crates/sim_core/src/checksum/encoding.rs`,
`crates/sim_core/tests/checksum_state_tests.rs`, `crates/sim_core/tests/fixtures/golden_replay.ron`,
`golden_replay_orders.ron`, `crates/sim_fixtures/tests/fixture_tests.rs` (`DEFAULT_SANDBOX_CHECKSUM`), `DESIGN.md`,
`docs/plans/README.md`, `crates/sim_core/tests/fixtures/matchup_matrix.ron` (only if a bound must be restated).

1. `git merge origin/main` (never chained with a gate in one command; inspect the conflicts first). A trial merge on
   2026-11-30 conflicts in **seven** files: the five the review named (`checksum.rs`, `checksum/encoding.rs`, both
   goldens, `fixture_tests.rs`), plus `DESIGN.md` and `docs/plans/README.md`.
2. **Schema 70.** `main`'s WP8d took 69 (bounce chains). Horizon's `MovementMemory::side_pref` encoding becomes 70;
   the schema comment states both additions (69: bounce chains; 70: `side_pref`). `checksum_state_tests.rs` asserts
   70.
3. **Semantic checks the textual merge cannot show.** `main` changed the funnel (`B-255`, `B-259`: the one-triangle
   shortcut is now held to the segment predicate) and `navmesh/search.rs`, the file in which WP10 added the
   `MAX_BOX_PRECHECK_SPAN` guard in `segment_is_passable`. The implementer reads both diffs together and states in
   the commit that the guard still only skips the rectangle pre-check (the `segment_clear` test still runs) on every
   path through the merged function; `wall_contact_tests.rs` and the funnel/arc tests must pass unchanged.
4. **Goldens re-recorded once on the merged tree**, then verified bit-identical on four builds: native debug, native
   release, `wasm32-wasip1` debug and release, plus `cargo check -p sim_types -p sim_map -p sim_core --target
   wasm32-unknown-unknown`. The first differing checkpoint of each golden, old against new, is traced and named in
   the commit (expected: the first tick at which a `Horizon` movement or a `main` funnel change moves a body; a first
   difference inside an unrelated system is a stop, S-H1).
5. **Re-measure on the merged tree** (development seeds, arms S = `main` `Solver`, H = merged branch): the whole
   matrix (main's funnel WP6 moved routes for every battle), with battles **16b** (main's glaive restatement, made
   under `Solver`) and **34** called out; both clashes; the harness families. Any battle whose expectation now
   misses under H is traced and restated from its claim (charter §8), never by widening to the measured range.
6. `cargo gate package` on the merged tree; the stamp is reported.

**Acceptance:** goldens green on four builds; 16b and 34 hold or are restated with a trace; package gate green.

#### WP14 — Target commitment and the large-target approach (M; the blocker)

**Files:** `crates/sim_core/src/movement/frontier.rs`, `crates/sim_core/src/movement/locomotion.rs`
(`apply_horizon_frontier`), `crates/sim_core/src/movement/tuning.rs`, `crates/sim_core/tests/horizon_battle_checks_tests.rs`,
`crates/sim_core/tests/target_selection_tests.rs` (or a new `frontier_commitment_tests.rs`).

**StarCraft II basis.** Liquipedia, *Automatic Targeting* (wikitext read 2026-11-05, quoted in
`docs/evidence/2026-11-05-sc2-deviation-fixes.md` §4.1): "Once a target is chosen, it will remain the target until it
ceases being a valid target …, leaves the weapon range or a higher-priority target enters the weapon range"; the
closest-candidate tie-break applies "only if it lost its previous target". The project's B-9 rule
(`target_acquisition.rs` module doc, item 3) implements this. Horizon's spill-over (B-192's fix) is a recorded
deviation that lets an out-of-reach chaser leave a target whose ring is full; SC2 has no explicit rule for it (no
source here states one). D-H7a narrows the deviation to that case, so that everywhere else the unit behaves as SC2's
keep-target rule says.

1. **D-H7a — commit while the ring is open.** An `AttackOrigin::Acquired` chaser keeps its current target while the
   frontier finds an admissible open angle on that target's engagement ring (`EvalKind::Open`). Spill-over candidates
   are collected and scored only when the current target evaluates to `EvalKind::Standby`.
   - **D-H7b — spill only to an open ring.** A spill-over candidate replaces the current target only if it is `Open`;
     a `Standby` candidate never replaces a `Standby` current target (today the two are compared by score, which can
     move a queued unit between two full rings).
   - Both are conditions on states the frontier already computes; no constant is added, and
     `FRONTIER_STICKINESS_BONUS` keeps its present role (choosing among angles and among open spill candidates).
   - `Explicit` orders are unchanged (S14). Phase 4's B-9 rule and Amendment 1's cooperation are unchanged.
   - Cost: fewer spill evaluations than today; measured in WP20 (C-0).
   - Red-first tests: (i) a chaser whose current target has one open angle and whose neighbour enemy scores lower by
     more than the stickiness keeps its target (red on `3cc363b0`); (ii) a chaser whose target's ring is full spills to
     an open neighbour (B-192; green before and after); (iii) a chaser between two full rings stands at its current
     target's standby point and keeps its target (D-H7b; red if today's score comparison switches it).
2. **Trace and fix the large-target approach (the second cause of §11.3.1).** With D-H7a in, trace battle 27 seed 1
   and battle 26 seeds 8 and 16 per zergling: the frontier's decision each tick (`Straight`, `Gap` with the chosen
   angle and its distance from the bearing, `Stand`), the chord-occlusion count, and the open-arc list of the
   current target. Instrument as unhashed diagnostic output, as WP-W2 Amendment 6 item 1 did. The question to answer
   is why approaching zerglings walk round the clump instead of taking the nearest slot that opens. Candidate
   mechanisms to test, in this order, each a stated rule rather than a weight:
   - (h1) chord occlusion counts *engaged allies standing on the target's ring* as blockers of the near-side chord, so
     every near slot reads occluded and the far arc wins (the score should count bodies between the unit and the ring,
     not bodies on it);
   - (h2) the arc search scores the ring endpoint by straight chord plus half the swept arc, so a far arc behind a clump
     of other large targets is under-costed (the cost should be the walk round the obstacles the unit must pass, which
     the frontier already knows as occupied intervals);
   - (h3) the unit gives up a near slot that opens because its kept slot elsewhere carries the kept-slot bonus.
   The fix is the located mechanism. If the trace shows that the gap comes from the owner's contact rules themselves
   (zerglings no longer compress into one another, F-2′ 4 % against `Solver`'s 18 %, so fewer fit at the front),
   that part is not a bug: it is recorded with its figures as a consequence of Q0155/Q0152's rules and the guard bar
   below is restated by the orchestrator in a short amendment, never by the implementer.
3. **Battle 26 seeds 8 and 16, battle 36a seed 21.** Traced after items 1–2; each ends as fixed, or as a recorded
   close-battle result (charter §8: a close battle whose winner flips because of better movement is restated, not a
   bug).

**Acceptance (development seeds; registered now, before any build):**
- battle 27, zerglings: switches per run not above `Solver`'s 95 % upper bound; engaged share and strikes per 1,000
  unit-ticks not below `Solver`'s 95 % lower bound (today 0.213 and 19.7), unless item 2 records the contact-rule
  residual as above;
- battle 26, zerglings: engaged share and strikes not below `Solver`'s lower bound (0.304, 25.7), and 24 of 24 wins
  (the Q0149/Q0152 claim), or each loss traced and restated with the owner if it is the claim that is wrong;
- battle 28: 24 of 24 zergling wins (B-192 stays fixed); battle 29 unchanged in winner;
- no other matrix battle's zergling or zealot target switches above twice `Solver`'s per run without a trace;
- every Stage A check of Amendment 6 still holds (T1 everywhere, H-S1 = 0, H-S2 = 0, H-S3, F-1′/F-2′, `deep-queue`
  answers, battles 31 and 38a/38b).

#### WP15 — Queue completion in single-file queues (M; fix or recorded decision)

**Files:** `crates/sim_core/src/movement/frontier.rs` (`standby_target_eval`, `compute_open_engagement_arcs`),
`tuning.rs`, `crates/sim_core/tests/horizon_battle_checks_tests.rs`.

**Located cause (review §3.3, confirmed by reading the code).** `standby_target_eval` returns `stand_now: true`
whenever the target's ring has no admissible open angle, and `apply_horizon_frontier` then zeroes the velocity: the unit
stands **where it is**, however far from weapon range. For a ranged attacker the engagement region is the whole band
inside weapon range, not the ring at its outer edge; in a one-cell corridor the ring's only open arc is taken by the
first attacker, so every attacker behind it stands, although the next several could step forward and fire over the
first (corridor ranges 4–6 against body diameters near 1). `Solver`'s ring aim lets them walk on until they are in
range. PRE's `stand_now: true` and `3cc363b0`'s are identical, so this is not a merge regression; `469b4443`'s attempt
(`touching_standing_blocker_ahead`) failed because it let rear ranks walk full speed into the rank ahead, which
contact then pushed back (T1 zig-zag).

**Rule (D-H7c): a full ring stops a ranged unit only where it would touch the unit ahead.** When a ranged chaser's
target ring is full and the unit is outside weapon range, it keeps walking its own approach line toward the target,
with its step limited to the free distance to the nearest body ahead on that line (the gap minus contact slack), and
stands once that gap is zero or once it is inside weapon range. This is car-following, not pushing: the proposal never
enters the body ahead, so contact has nothing to push back, which is what broke `469b4443`. Melee units keep today's
stand (their engagement region is the ring).

**Acceptance:** `corridor` attackers in their slot ≥ `Solver`'s 95 % lower bound (S 1,636 of 1,803 on seeds 1–1,000),
`deep-queue` likewise (S 3,525 of 3,809); `corridor` and `deep-queue` T1 (M1, M1-hi) stay 0.00 / 0.00; `deep-queue`
`fo_move_max` and known answers not worse than `3cc363b0`; every other family not worse.

**Fallback (stop rule S-H4).** If D-H7c cannot meet T1 and completion together, the package stops, `3cc363b0`'s stand is
kept, and the completion loss is recorded in `DESIGN.md` §4 as bug **B-263** ("Horizon: ranged attackers queued
behind a full engagement ring stand out of range in single-file queues", with the figures) with an owner question
drafted for the orchestrator. Charter §8 counts "units stalling instead of engaging reachable targets" as a bug, so it
is never recorded as a deviation without the owner.

#### WP16 — B-241 on Horizon: port D-A3, then the held-leg rule (S + M)

**Files:** step 1: `crates/sim_map/src/navmesh/funnel.rs`, `crates/sim_map/tests/funnel_tests.rs`, the route-checksum
pins (`contour_route_checksum`, `PATH_GOLDEN`); step 2: `crates/sim_core/src/movement/locomotion.rs`
(`route_is_usable`, `propose_step`), `crates/sim_core/tests/route_following_tests.rs`,
`crates/sim_core/tests/solver_pipeline_tests.rs`, `collision_and_immobility_tests.rs`.

1. **D-A3, as specified in `2026-12-03-movement-work-on-solver` Amendment 3 (§A3.3) on branch `wall-clearance-w2`**,
   re-applied (not cherry-picked: `main`'s funnel WP6 moved the code) with its four red-first tests (A3.5), the
   departure flag of Amendment 6 item 1 if WP-W2's split guards are used, and the route pins re-recorded. Its
   acceptance is WP-W2's A3.5/A3.6 rows. If the orchestrator lands D-A3 on `main` first (§11.5), this step is only the
   re-measurement.
2. **The held-leg rule** (WP-W2 D-2 items 1–2), only after the WP-W2 diagnosis agent reports, and incorporating its
   finding if it names a cause in route following rather than in `Solver`'s steering.
   **Acceptance (WP-W2's, read under Horizon):** M-5b no held cutting walk leg longer than 19 ticks on the nine
   showcase seeds of both scenarios and the crowd scenes 1–8; the rhino-13 ramp-W reversal gone; H-W1 ≤ 2.4 × 10⁻⁵;
   H-W2 ≤ base (base = Horizon at the end of WP15); the two split zig-zag guards under Q0154 (a) green for the
   acted-on set (run under Horizon); the 1,000-scene T1 not worse; whole-map M-1 to M-4 not worse beyond noise.
3. **Stop rule S-H5.** If step 2 fails a hard check, it is reverted, the step-1 result stands, and B-241 stays open on
   Horizon with WP16's figures. It does not block WP20 (B-241 was open before this amendment).

#### WP17 — Charter remnants (S)

**Files:** `solver/horizon_primitives.rs`, `solver/horizon_pass.rs`, `frontier.rs`, `horizon.rs`, `locomotion.rs`,
`tuning.rs`, `tests/collision_and_immobility_tests.rs`, `DESIGN.md` §4 (assist deviation).

1. **Errors (§1.1, C12).** `place_committed`: the `let Ok(step) = walk.step() else { … continue }` and the
   `walk.step().ok() != Some(step)` comparison both report through `MovementInvariant::Arithmetic { operation:
   "horizon committed walk", .. }` (WP11 item 1 named it). `record_initial_enemy_holds`: `if let Ok(taken) =
   checked_vec_sub(..)` becomes a propagated error (`"horizon enemy hold record"`). A unit test per site injects an
   unrepresentable step and asserts the diagnostic.
2. **Inline tuned numbers → `tuning.rs`, each documented by mechanism.** `horizon_pass.rs`: the Jacobi damping
   `(95 * c).max(100)` and `125`; `mover_top_speed / 10` and `ONE / 64` in the lateral parting; `* 4 / 5` of
   `moving_overlap_permille`; the `ONE / 8` top-speed default; the `/ 64` excess step. `frontier.rs`
   `spillover_dist_cap`: `(s + 1/4) · 5/3 + r_eng + 5` — derive it from the score's lower bound
   (`FRONTIER_DIRECT_DIST_WEIGHT` = 3/5 is the 5/3; the `1/4` and `5` must be named as what they bound) and the
   leash's `+ 3`. Exact arithmetic must not change (worlds byte-identical; asserted by the goldens).
3. **WP9 lone-idle values.** The built values differ from Amendment 6: radius plan 3/4 of r, built 1; half-angle plan
   30°, built 70° (`12_743`); shell plan 1.5, built 2. This amendment **adopts the built values** (they are what
   Stage A measured; changing them now would move worlds for no defect) and records the difference here. The
   no-op ratio `HORIZON_IDLE_PART_RADIUS_NUM / _DEN` (1/1) is deleted.
4. **Constants documented by mechanism, not battle.** Every `tuning.rs` doc that names a battle as its reason
   (`HORIZON_CONCAVE_FOCUS_SPAN` "Battle 31", `HORIZON_ASSIST_CLEAR_MARGIN` "deep-queue, 40", the `WP9`
   firing-line pair, and any other) is rewritten to say what geometric situation the value separates and why that
   value; the battle may follow as an example. Owner rule 2026-11-20 (no test-set fitting).
5. **`engaged_ally_assist_goal`.** An unengaged attack-moving unit walks to a nearby engaged ally's target when the
   allies' targets lie within 3.25 units: an assist response beyond its own scan range. No StarCraft II rule found by
   this project says an attack-moving unit does this (5.0.14's alert is for idle units hit nearby, which
   `alert_idle_allies` already models). So: either remove it (first, measure whether D-H7a/WP14 makes it unnecessary
   for battle 31 and S01), or keep it as a **recorded deviation that allows more** (charter §8), listed in `DESIGN.md`
   §4's deviation notes with its trigger and figures. The orchestrator records which in a short note before WP20.
6. **The three new `#[expect(clippy::too_many_arguments)]`** (`horizon.rs` twice, `locomotion.rs` once on
   `engaged_ally_assist_goal`) are replaced by small parameter structs (the split-borrow reason is met by passing
   `&SimMap`, `&mut Pathfinder` and a borrowed `MovementTables` view). The other four pre-existing ones in Horizon
   modules are reported in the commit; replacing them is optional.
7. **Test doc/assert mismatch.** `test_higher_priority_melee_slides_around_engaged_ranged_ally`: its doc says axial
   drift `< 0.25`, it asserts `<= r_melee`. Assert what the doc promises if it holds on every tick; otherwise correct
   the doc to the asserted bound and state why `r_melee` is the right one.

**Acceptance:** worlds byte-identical to the tree before WP17 except where item 5 removes the assist (then that
change is measured like WP14); clippy, C3, C10–C14 green.

#### WP18 — Guards (S)

**File:** `crates/sim_core/tests/horizon_battle_checks_tests.rs`.
1. **Zergling engagement against `Solver`**, battles 26 and 27, the 24 development seeds: engaged share and strikes per
   1,000 unit-ticks of the zerglings under Horizon not below `Solver`'s per-seed mean minus its 95 % bootstrap
   half-width, computed in the test from both pipelines' runs (so a later change to `Solver` cannot silently move
   the bar). Target switches per run of the zerglings in 27 not above `Solver`'s upper bound. If WP14 item 2 records a
   contact-rule residual, the bound is the orchestrator's restated one.
2. **The general time-out guard** (WP11 item 4c, still unwritten): on the 24 development seeds, no matrix battle times
   out under Horizon on a seed where `Solver` resolves it. Battle 33's seed-18 photo finish, if it persists, is the
   only allowed exception, named in the test with its trace (`out/trace-H-33_24_marines_vs_12_zealots-18.log` in the
   third review: both sides engaged at tick 500).
3. Unit-level guards from WP14's red-first tests stay in `frontier.rs`'s test module.
Runtime: both guards replay 2 × 48 runs; if that exceeds the gate's budget for its tier, they are placed in the
`full` tier of `crates/gate/suites.ron`, never `#[ignore]`d.

#### WP19 — Records (XS)

- `matchup_matrix.ron`: battle 28's comment says "B-192 fixed"; B-193 stays open (it said both). Battles 38a/38b and
  any bound WP9 set to a measured range are restated from their claims. Battle 31's split (`Solver` 20/4, Horizon
  15/9 on `3cc363b0`): restated as a close-battle shift from movement (charter §8, owner rule 2026-11-24), with the
  final figure from WP20.
- `DESIGN.md` §4: B-241 with §11.3.2's figures and WP16's outcome; B-263 if WP15 falls back; the assist deviation if
  kept; battle 26 seed 16 / 36a seed 21 as WP14 traced them.
- Evidence `docs/evidence/2026-11-28-unified-crowd-horizon.md`: a section for Amendment 7 (churn traces, P1/P2,
  B-241 table, WP13–WP16 results, the seed sets of §11.7 and their single runs).
- Q0153's resolution gains a line: "Reopened in effect by the owner's request of 2026-11-30; see plan Amendment 7".
- `docs/plans/README.md`: the plan row stays `Active` and names Amendment 7.

#### WP20 — Verification and review (M)

1. **Stage A (development):** Amendment 6's Stage A list in full (harness 1–1,000 with `--permute 7`, matrix 24 seeds,
   clashes 5 seeds, C-0 callgrind on all 11 rows ≥ 55 projected, CS = S identity) plus WP14–WP16's acceptance and
   WP18's guards. Stage B and C do not start until every Stage A item passes.
2. **Stage B (acceptance) and Stage C (held-out)** on the sets of §11.7, each run once, arms S and H; no tuning from
   them. A contradiction of a development direction in either is a stop (S-H6).
3. Goldens on four builds; `cargo gate package` on the final tree (merged with the newest `main` again if `main` moved;
   a schema bump by `main` after WP13 takes the next number).
4. A fourth review by an agent that did not build any package, re-running the third review's table and this
   amendment's acceptance rows.

### 11.7 Fresh seed sets (registered now, before any build)

Checked unused with `git grep` over `docs/` on `main` `f7394bb2`, `wall-clearance-w2` `8e4a6e5e`, `w2-a9-plan`, and
`origin/unified-crowd-horizon` `3cc363b0` (Amendment 8 of the movement-on-solver plan: the open branches are checked
too). Matrix seeds are the tool's non-record seeds by ordinal; `--seed n` plays the (n − 3)th, as Amendment 6's
`--seed 96` = 93rd shows.

| Set | Harness (13 families + mirror) | Matrix (every battle) | Clashes (`pulse_bot`, `razor_mantis`) | Showcases (both scenarios), crowd scenes (WP16) |
|---|---|---|---|---|
| **HZ-A** (acceptance, Stage B) | 600,001–601,000 | 189th–212th (`--seed 192` … `--seed 215`) | 301–305 | showcases 1,073–1,096; crowd 1,121–1,128 |
| **HZ-H** (held-out, Stage C) | 9,400,001–9,401,000 | 213th–236th (`--seed 216` … `--seed 239`) | 401–405 | showcases 1,097–1,120; crowd 1,129–1,136 |

- **Never played by this branch again:** Amendment 6's Stage B/C sets (400,001–401,000; 9,300,001–9,301,000; matrix
  93rd–140th; clashes 101–105 and 201–205), HA to HE, the Gated and collision-classes sets, and 500,001–500,016.
- **Owed to WP-W2/WP-W3:** Horizon's Stage B and C played HB's matrix column (already withdrawn and replaced by HE,
  movement-on-solver Amendment 8) and **HC's matrix column** (117th–140th, `--seed 120..143`), which WP-W2 still holds
  as its held-out set. WP-W2 has not read Horizon's tables; if WP-W2 resumes on `Solver` (Q0159 (b)), the orchestrator
  decides whether HC's matrix column is replaced as HB's was. Recorded here so it is not missed.
- **Development** stays as Amendment 6's Stage A. Only development seeds may be used for design and tracing.

### 11.8 Owner question to file (Q0159, drafted; the orchestrator files it on `main`)

> **Q0159: When the fixed Horizon passes its review, does it replace `Solver` as the shipped movement?**
> - Blocking: no. Default until answered: **(a)**.
> - (a) Yes: Horizon merges as the shipped pipeline, `Solver` stays selectable in the catalog; WP-W2's route rules
>   are carried onto Horizon (plan `2026-11-28-unified-crowd-horizon` Amendment 7, WP16), and WP-W2/WP-W3 on `Solver`
>   pause.
> - (b) No: Horizon merges latent (`pipeline: Solver` stays shipped), and WP-W2/WP-W3 resume on `Solver`.
> - (c) Something else.
> - Background: §11.3's figures; Horizon clears most crowd-contact rules `Solver` fails (H-S2 0, H-S3 −88 %, friend
>   overlap a tenth), costs 0.45–3.3× `Solver`'s instructions per tick (all rows ≥ 55 projected), and does not by itself
>   fix B-241.

### 11.9 Stop rules (fixed in advance)

- **S-H1.** A golden's first difference after WP13 lies in a system neither `main` nor Horizon changed: stop and trace.
- **S-H2.** WP14's D-H7a/b breaks B-192 (battle 28 below 24 of 24 on development seeds) or a T1 figure: stop; no
  weight is retuned to compensate. One amendment by the orchestrator is allowed.
- **S-H3.** WP14 item 2 finds no mechanism (the trace explains less than half of the engaged-share gap): stop with the
  traces; the orchestrator decides between a restated bar (with the owner if a claim changes) and a further package.
- **S-H4.** WP15's fallback, above.
- **S-H5.** WP16 step 2 fails a hard check: revert step 2 only.
- **S-H6.** Stage B or C contradicts a development direction: stop before merging; report.
- **S-H7.** Any change to `Solver`'s behaviour (CS ≠ S): stop; Horizon work must leave `Solver` byte-identical. (amended by §15.1 item 3: D-A3 excepted in the harness)

### 11.10 Risks

| Risk | Mitigation |
|---|---|
| The large-target approach gap (§11.3.1, second cause) is the contact rules' own consequence and cannot reach `Solver`'s engaged share | WP14 item 2 separates it by trace; S-H3; the bar is restated by the orchestrator, not the implementer |
| `main` keeps moving (77 commits since `d828222e`) and another schema bump lands | WP13 first; WP20 re-merges and takes the next number |
| D-H7c reintroduces corridor zig-zags | car-following never proposes into a body; S-H4 fallback |
| Porting the held-leg rule brings WP-W2's re-plan jitter to Horizon | it waits for the diagnosis agent; S-H5 |
| Fitted bounds (38a/38b) hide real movement changes | restated from claims in WP19 |

### 11.11 Out of scope (recorded, charter §8)

- New crowd-contact mechanisms; the owner's contact rules (Q0152, Q0155) stand as they are.
- B-193 (enemy pushes) beyond Amendment 6's reduction; it stays open.
- `Solver` itself (S-H7).
- The showcase battle's winner flip under Horizon is reported in WP20, not fixed, unless a claim on it exists.

### 11.12 As built: `WP13` and `WP14` (2026-11-30, implementation agent)

Branch `horizon-fix`. Development seeds only (the matrix's 24, harness 1–1,000, clashes 1–4); HZ-A and HZ-H not
touched. Scratch: `~/scratch/horizon-fix/wp13m/` (binaries, assets per arm, `measure.sh`, `battles.sh`,
`acc14.py`), `~/scratch/horizon-fix/wp14/` (traces, `scripts/why.py`, `shadow.py`, `nearest.py`, `capacity.py`,
`causes.py`, and the scratch instrumentation and prototypes as one diff, `trace-instrumentation-and-protos.diff`).
Numbers: B-263, B-264, Q0159 and Q0160 were taken by other work meanwhile (next free B-265, Q0161); this package
files none.

#### `WP13` — merge of `main` `f7394bb2`, schema 70 (`4fd2af25`)

- **Conflicts (seven files, as the trial merge said).** `checksum.rs`/`encoding.rs`: `main`'s `WP8d` keeps 69 (bounce
  chains), `side_pref` is 70; `the_schema_is_70` replaces both `the_schema_is_69`; `main`'s bounce-chain test kept;
  every test header byte 69 → 70. Goldens and `fixture_tests.rs`: both sides' records kept, the branch's orders script
  kept, lists re-recorded once. `DESIGN.md`: B-192 takes the branch's row (`main`'s was unchanged since the merge
  base), B-193 the branch's row with `main`'s move of Q0155 to `closed/`. `docs/plans/README.md`: both new rows. This
  plan's links to Q0149, Q0155, Q0156 point at `closed/`.
- **Item 3 (semantic check).** `main`'s B-255/B-259 diff to `navmesh/search.rs` touches TA*'s goal acceptance and
  `route`'s one-triangle shortcut only; `segment_is_passable`, `segment_clear` and `contact_free_box` are untouched,
  so on every path `MAX_BOX_PRECHECK_SPAN` only skips the `contact_free_box` early `true` and `segment_clear` runs
  whenever the pre-check is skipped or fails.
- **Item 4 (goldens).** With the schema left at 69 and `main`'s two new fields unhashed, the merged tree reproduces
  both fixtures' Amendment 6 lists and the sandbox checksum exactly: the first difference of each golden is
  checkpoint 1, by the encoding alone, and neither `main`'s funnel changes nor its bounce chains move a body under
  Horizon (S-H1 not hit). New lists proved on the four builds; `wasm32-unknown-unknown` check green.

#### `WP14` — target commitment and the large-target approach (`f4aad770`)

- **D-H7a, D-H7b** as specified (`commits_to_current_target`, `spill_candidate_replaces` in `frontier.rs`); no
  constant added; `spillover_dist_cap` deleted, since it bounded candidates only for an open current target, which
  now always commits (WP17 item 2's derivation of it is moot). Red-first test (i) is red under `3cc363b0`'s rule
  (verified); (ii) is the existing four-enemy spill-over test; (iii) is a unit test of D-H7b. Test (iii) could not be
  red on `3cc363b0`: `finish_frontier_aim` already returned the current target for any `Standby` winner.
- **Item 2: the located mechanism is not h1–h3.** Traced per zergling on battle 27 seed 1 under D-H7a (frontier
  decision, every candidate's score terms, the bearing's shadow sources). Of 8,252 decisions, 48 % aim within 20° of
  the bearing; 36 % take a far arc because the bearing itself is shadowed and no nearer angle is open; h1 (chord
  occlusion by bodies on the ring), h2 and h3 (kept slot) together decide under 16 %. The shadow is another
  ultralisk in 19–25 % of decisions, and then the chaser's target is never the nearest enemy (100 %). The cause is
  Amendment 1's cooperation in `target_acquisition.rs`: any out-of-reach automatic chase holding a frontier slot kept
  its target, which suppressed the B-9 rule's re-pick for a target out of reach. Ultralisks therefore kept chasing far
  zerglings (ultralisk travel over ticks 100–200: 45.2 world units against `Solver`'s 26.2), so the zerglings chasing
  them could not close, while chasers committed to rear ultralisks walked round the clump. Ultralisk 105, for
  example, had 20–32 chasers and none engaged, with 187–272° of its ring open, while it walked after zergling 33,
  5–6 units away. Prototypes (scratch): removing the cooperation raises battle 27's strikes from 216 to 344–375 on
  seeds 1, 8 and 16 but multiplies switches (28: about 2,200). Re-picking the nearest open ring inside the frontier
  instead is worse (101 strikes).
- **D-H7e (built, `f4aad770` then `d4ad0a14`): Phase 4 never swaps an out-of-reach Horizon chase straight back to
  the target it left, and otherwise re-picks by the B-9 key.** `MovementMemory::left_target` (hashed; schema 70 beside
  `side_pref`, both new on this branch) is the enemy the chase last left for its present target. The frontier writes
  it on a spill, and Phase 4 on a re-pick under the horizon pipeline only (`engage_remembering`). Amendment 1's
  cooperation shrinks to that one case. It is what stops the frontier and Phase 4 undoing each other on a spill
  (B-192), and it adds no constant. Every other out-of-reach automatic chase re-picks as the B-9 rule says.
  - The first build (`f4aad770`) remembered spills only (`spilled_from`). The development matrix then showed a new
    time-out: battle 15 seed 15, the plated ultralisk against eight marines, killed nothing in 300 ticks. Its
    out-of-reach re-pick swapped 8 → 9 → 8 every tick. The frontier aims at ring points off the bearing, so the hull
    faces the aim point and `LeastTurning` flips; every re-pick restarts the chase, and the turn-before-move hull
    never sets off. `left_target` closes it (battle 15: 0 time-outs of 24, as under `Solver`).
  - Variants measured and not carried (development seeds, battle traces): deferring for any spilled chase (`E2`) cut
    switches in 28/29 by a quarter or more but lowered battle 27's engaged share to 0.144; re-picking only for a
    strictly closer enemy fixed battle 15 but kept only 0.121 of battle 27's engaged share.
  - Test: `an_unspilled_out_of_reach_chase_takes_the_enemy_that_comes_closer` (red without the rule, verified; it
    also asserts the re-pick remembers the target it left).
- **Goldens.** With `left_target` unhashed, `golden_replay_orders` reproduces `WP13`'s list at every checkpoint, and
  `golden_replay` reproduces checkpoints 1–3. The first behavioural difference is tick 194: entity 18 (`blue_armor`),
  chasing `red_psi` 22 (5.84 away, ring open), keeps it under D-H7a where `WP13` spilled it to 23 (6.95 away) by
  score. Proved on the four builds.
- **Item 3.** Battle 26 seed 16 now wins (and seed 8, which D-H7a alone lost, too): 24 of 24. Battle 36a seed 21
  resolves as a zealot win with 2 of blue's units left against the bound's 3 to 5 (`Solver`: 4). That is a close-battle result
  for WP19's records (charter §8), not a broken behaviour.
- **Acceptance (24 development seeds; evidence §10.3).**

  | Row | Bar | `WP14` (H14e) | Verdict |
  |---|---|---|---|
  | 27 switches per run | ≤ S upper 110.8 | 190.5 [175.8–205.4] (H13 872.0; D-H7a alone 61.3) | **not met** |
  | 27 engaged / strikes | ≥ S lower 0.215 / 20.1 | 0.177 / 17.6 (H13 0.073 / 7.6; D-H7a alone 0.108 / 11.1) | **not met**; 61 % of D-H7a's gap closed |
  | 26 engaged / strikes, wins | ≥ 0.306 / 25.8; 24 of 24 | 0.332 / 28.1; 24 of 24 | met |
  | 28 wins (B-192) | 24 of 24 | 24 of 24 | met (S-H2 not hit) |
  | 29 winner | unchanged | 24 of 24 | met |
  | Other battles' zergling/zealot switches | ≤ 2× S or traced | 28, 29, 33, 36a/b, 38a/b, 32 above; all traced (spill-over and the re-picks after it; evidence §10.3), every one lower than H13 | traced |
  | Stage A: T1 | S's 95 % upper bound | holds in every family, 26–29 and both clashes (`enemy-press` 0.26 / 0.07, as H13) | met |
  | Stage A: H-S1 / H-S2 / H-S3 (matrix) | 0 / 0 / not above S | 432 (= S and H13) / 0 / 62.30 in 133 runs (H13 55.21; S 454.04) | met |
  | Matrix misses | — | 0 of record; 5 over all seeds (16b ×2 as `main` restated, 36a seed 21, 40 seeds 7 and 13) | — |

- **Stage A, rest (evidence §10.4).** Harness byte-identical to H13 except `enemy-press` (answers 496 → 512,
  completions 229 → 259) and `mirror`; `deep-queue` answers (501) and `corridor` completion unchanged; clashes
  H-S2 0, H-S3 `razor_mantis` 2.45 per run (H13 2.40). Battles 31 (16/8/0) and 38a/38b hold as before; 33 is 15/8/1
  (H13 10/13/1).
- **Stop rules.** S-H1 not hit (goldens' first differences are the encoding and D-H7a). S-H2 not hit (B-192 holds;
  T1 holds). S-H3 not hit: the located mechanism explains 61 % of the engaged-share gap that remained after D-H7a
  (0.108 → 0.177 of S's 0.223). S-H7 not hit (CS = S on all 1,464 runs and both clashes after `WP13` and after `WP14`).
- **For the orchestrator.**
  - Battle 27's residual (0.177 against 0.215) is not located. The ultralisks still travel 46.5 world units over
    ticks 100–200 (S 26.2). Moving ultralisks chase targets 2.5–6 units away while a zergling stands 1.4–1.5 from
    their centre. They do so without any Horizon deferral (7 ultralisk spills after tick 100): Phase 4's own key
    (`LeastTurning`) chooses those targets. `Solver`'s zerglings also press "blocked" against the front (19 % of
    zergling ticks against 2 %), which the owner's contact rules forbid; part of the gap may be that consequence
    (item 2's contact-rule clause). The bar is the orchestrator's to restate.
  - Battle 27's switches (190.5) exceed the bar because of the spill-over (B-192) and the B-9 re-picks that follow
    it. `Solver` spills nothing. The switch structure is otherwise like `Solver`'s (seed 1 under the spill-only prototype: A→B→A 35 against 38; median gap between a unit's switches 74 ticks against 87).
  - Time-outs where `Solver` resolves (WP18's guard): the same 18 runs as before `WP14` (21 ×10, 38b ×7, 33 seed 1
    instead of seed 18).

### 11.13 Amendment 7 — orchestrator note on WP14 (2026-11-30)

Recorded by the implementation agent from the orchestrator's decision. The decisions are quoted verbatim; the
details below them are the implementation agent's.

> Orchestrator decision on WP14 (Q0159 was answered (a) by the owner: the fixed Horizon will ship, Solver stays
> selectable). D-H7e is accepted as built (mechanism, traced, fixes the battle 15 time-out) — record it as a
> deviation from D-H7a's "cooperation unchanged" text. Battle 27's two unmet rows are restated per S-H3 / item 2,
> not tuned:
> (1) Engaged share / strikes: Solver's bound is not a valid bar where Solver reaches it partly by zerglings pressing
> "blocked" into the front rank (19 % of zergling ticks vs Horizon 2 %), which the owner's contact rules forbid. New
> bar: Horizon battle 27 zergling engaged share and strikes per 1,000 unit-ticks must not fall below H14e's
> development figures (0.177 / 17.6) in any later package — a no-regression guard — and the residual is recorded in
> the evidence as "located in part (owner contact rules), rest unlocated" with B-265 filed open for the unlocated
> part (ultralisks' LeastTurning far-target picks).
> (2) Switches: the remaining excess over Solver is traced to B-192's full-ring spill-over (Solver has none). New
> bar: per-battle zergling switches must not exceed H14e's figures (battle 27: 190.5 per run) in later packages,
> and every switch to a non-nearest enemy must be a full-ring spill or a B-9 re-pick (a WP18 guard that classifies
> switches). Record as a sanctioned consequence of B-192's deviation in the evidence.

- **D-H7e is a deviation from D-H7a's text.** D-H7a said "Phase 4's B-9 rule and Amendment 1's cooperation are
  unchanged". As built, the cooperation is narrowed to one case (§11.12): Phase 4 never swaps an out-of-reach
  Horizon chase straight back to `MovementMemory::left_target`.
- **The restated bars** are WP18's guards. Battle 27's engaged share and strikes are floored at 0.177 and 17.6.
  Zergling switches per run are capped at H14e's figures (26: 126.7; 27: 190.5; 28: 1,012.5; 29: 1,220.2). A
  classifier checks that every switch to a non-nearest enemy is a full-ring spill or a B-9 re-pick.
- **B-265** (`DESIGN.md` §4) is the unlocated part of battle 27's residual.

### 11.14 As built: `WP15` to `WP19` (2026-11-30, implementation agent)

#### `WP15` — queue completion: stopped under S-H4

- **D-H7c built and measured, then reverted** (diff kept as `~/scratch/horizon-fix/wp15-dh7c-reverted.diff`). The
  build added `FrontierAim::Queue`: a ranged chaser whose target's ring is full steps along its approach line no
  further than where its disc would touch the next body ahead, less a 2⁻²⁰ slack. The step was taken as an exact
  snap under the disc probe and the hull gate.
- **Harness seeds 1–1,000:**

  | Family | Arm | Attackers in their slot | Stuck-with-room unit-ticks | Give-ups | T1 (M1 / M1-hi) |
  |---|---|---|---|---|---|
  | `corridor` | S | 1,636 | 2,502 | 20 | 0.00 / 0.00 (upper 0.00) |
  | `corridor` | WP14 | 1,366 | 921,696 | 90 | 0.00 / 0.00 |
  | `corridor` | D-H7c | 1,437 | 505,593 | 90 | **> 0** (2 reversals in 2 scenes) |
  | `deep-queue` | S | 3,525 | 21,968 | 142 | 68.83 / 1.66 |
  | `deep-queue` | WP14 | 3,290 | 1,373,316 | 167 | 0.02 / 0.00 |
  | `deep-queue` | D-H7c | 3,291 | 1,360,360 | 150 | 0.02 / 0.01 |

- **Verdict.** Neither completion bar is met, and `corridor`'s T1 fails, so S-H4 applies: `3cc363b0`'s stand is kept
  and the loss is recorded as **B-266** (the amendment's B-263 was taken). `deep-queue`'s stuck-with-room ticks barely
  move, so most stalled units there do not stand through the full-ring path the review located. The rest of the cause
  is not located, and finding it would be a new mechanism, beyond this package.
- **Owner question, drafted for the orchestrator (Q0161, the next free number):**
  > **Q0161: Under the shipped Horizon, ranged units in single-file queues stall out of range (B-266). Accept it
  > until a separate package locates the cause, or hold Horizon's shipping for it?**
  > - Blocking: no. Default until answered: **(a)**.
  > - (a) Ship with B-266 open; a later package traces the stalls that are not full-ring stands.
  > - (b) Hold the switch of the shipped pipeline until `corridor` and `deep-queue` reach `Solver`'s completion.
  > - (c) Something else.
  > - Background: `corridor` 1,366 / `Solver` 1,636 of 1,803; `deep-queue` 3,290 / 3,525 of 3,809 (seeds 1–1,000);
  >   charter §8 counts units stalling instead of engaging reachable targets as a bug, so it is not a deviation
  >   without the owner.

#### `WP16` step 1 — D-A3 on Horizon (`f5cc04fd`)

- **Port.** D-A3 is re-applied from `wall-clearance-w2`, not cherry-picked: `e9b35ad1`'s `depart_from_inside` in
  `funnel.rs`, and the `sim_map` part of `25b3f1cc`, the derived and unhashed `departed` flag on
  `FunnelRoute`/`MeshRoute`/`PathResult`. WP-W2's `sim_core` route events, used only by its held-leg guards, are left
  out.
- **Tests (A3.5).** The tests are W2's final ones (`9cb69271`). Two of the three funnel tests failed on the merged
  funnel without the rule; the movement test passes either way, as on W2. `contour_route_checksum` re-pinned to
  W2's value: the same six of 803 routes move.
- **Goldens.** `golden_replay` first differs at tick 175 (`red_psi` 21–25) and the orders fixture at tick 331
  (units 9–13 under their `Move`), each a departure D-A3 changed. Four builds green.
- **A3.6 rows read under Horizon (development seeds).**
  - Matrix (1,464 runs) and both clashes byte-identical to `WP14`.
  - Harness: `gap` completions 14,441 → 14,437 (give-ups 3 → 7), `corner` unchanged in completion, `lanes`
    29,463 → 29,465 (answers 995 → 997); every other family byte-identical.
  - T1 holds everywhere.
  - `MeshSearch` fallback counters were not instrumented here (reported, not measured).
- **Step 2 (the held-leg rule) is not built**, per the orchestrator: its diagnosis is plan
  `2026-12-03-movement-work-on-solver` Amendment 9 (B-263 being fixed as WP-K on `main`, B-264, Q0160). B-241 stays
  open under Horizon (`DESIGN.md` §4 records §11.3.2's figures).

#### `WP17` — charter remnants (`1614b05d`)

Items 1–4, 6 and 7 are as specified, with worlds byte-identical (goldens unchanged).
- **Item 1.** One unit test per reachable error site. The comparison site's error cannot occur once the first site
  passed, and it is reported the same way.
- **Item 2.** `spillover_dist_cap` was already deleted in `WP14`; the frontier's `+ 4` scan margin and `+ 3` leash
  slack became `FRONTIER_SPILL_SCAN_MARGIN` and `FRONTIER_SPILL_LEASH_SLACK`.
- **Item 3.** The built values are adopted and the 1/1 ratio is deleted.
- **Item 5 (assist): kept, as a recorded deviation that allows more** (`DESIGN.md` §4 note). Measured with a
  scratch switch: without the assist, `ranged_army_blooms_into_concave_without_shoving_front_firing_rank` (S03) and
  `mixed_melee_behind_ranged_wraps_into_engagement` (S09) fail, and battle 31 becomes 18/6 with a mean end at tick
  681 (568 and 16/8 with it).
- **Item 7.** The documented `< 0.25` bound does not hold (0.2557 at tick 5), so the doc states the asserted
  `r_melee` and why.

#### `WP18` — guards

New `crates/sim_core/tests/horizon_guard_tests.rs` (catalogue class `Slow`: run by `package` and `full`, not by
`quick`):
- **Battle 26.** Engaged share and strikes not below `Solver`'s per-seed mean less its bootstrap half-width, computed
  in the test from both pipelines' runs.
- **Battle 27.** The restated floors (0.1768 / 17.62; H14e's exact figures 0.176811 / 17.6285, so the note's rounded
  0.177 would have failed H14e itself) and the switch cap 190.5.
- **Battles 26, 28 and 29.** Switch caps 126.71 / 1,012.55 / 1,220.25; 28 and 29 must not time out.
- **The switch classifier.** Every switch of a zergling to a non-nearest enemy must leave `left_target` set and
  naming another enemy. A Phase 4 re-pick and a frontier spill can both act on one tick, writing the field twice, so
  the guard cannot require it to name the target seen before the tick. It catches a third mechanism only on units
  that have not spilled or been re-picked yet. Seen while building it: battle 27 seed of record tick 113, where a B-9
  re-pick to an ultralisk Phase 4 judged in reach was spilled by the frontier, which judged it out of band.
- **The time-out guard** over the whole matrix: `Solver` is played only where `Horizon` times out. It fails on any
  run outside an explicit list of 18 runs that `Horizon` leaves unresolved where `Solver` resolves: battle 21 on 10
  seeds, battle 38b on 7, battle 33 seed 1. Battles 21 and 38b are fights `Solver` itself leaves unresolved on 13
  and 17 of 24 seeds. The list is reported to the orchestrator, not accepted by the implementer.

#### `WP19` — records

- `matchup_matrix.ron`:
  - 28's comment says B-192 fixed and B-193 open.
  - 31 (16/8/0, `Solver` 20/4/0) and 33 (15/8/1) are restated as close battles moved by movement.
  - 36a, 38a and 38b are restated from their claims, never from a measured range: 36a blue 1–7 (a zealot win), 38a
    blue 1–17 (a zergling win), 38b red 1–10 (a marine win).
  - 40's seeds 7 and 13 are recorded.
- `DESIGN.md` §4: B-241 (§11.3.2's figures and `WP16`), B-265, B-266, and the note on Horizon's recorded deviations
  (the assist, spill-over with D-H7e).
- Q0153's resolution gains its line; `docs/plans/README.md` names Amendment 7.
- Evidence §10.5–§10.7.

## 12. Amendment 8 (orchestrator, 2026-11-30) — B-266 Located: the Engagement Ring's Terrain Samples; the Fix by Mechanism (`WP15b`)

- **Date:** 2026-11-30. **Author:** a diagnosis agent for the orchestrator (charter §6, full plan level: the change
  moves harness scenes and goldens). **Branch:** `horizon-fix` `c94561b2`.
- **Scratch (never committed):** detached worktree `.claude/worktrees/horizon-b266`; everything else under
  `~/scratch/horizon-fix/b266/`: `proto.diff` (instrumentation and prototypes as one diff, each behind an environment
  switch), `b266_trace.rs` (the per-tick tracer), `tr/` (traces), `out/<arm>/` (harness CSVs, matrix, clashes),
  `cmp.py`, `agg*/report.txt` (the harness's own `--aggregate` verdicts). Development seeds only: harness 1–1,000,
  the matrix's 24, clashes 1–4. HZ-A and HZ-H not touched.
- **Why.** `WP15` stopped under S-H4 with most of the stall unlocated (§11.14). A 60-fold rise of stuck-with-room
  unit-ticks reads as charter §8's "units stalling instead of engaging reachable targets", so the orchestrator had it
  traced before filing Q0161.
- **Arms.** S = `main`'s `Solver` (`wp13m/out/S`); H = `horizon-fix` `c94561b2` (re-run here: byte-identical to
  `wp13m/out/H16` in all 13 families); prototypes P1–P3 below, each H plus switches.

### 12.1 Diagnosis

#### 12.1.1 The located mechanism (M1): the ring's terrain is sampled at 15° and each failing sample blots out ±10.4°

`append_terrain_ring_samples` (`frontier.rs`) tests 24 points of the target's engagement ring, at
`(s + ½) · 15°`, with `disc_fits_at`. Each point whose disc does not fit pushes a blocked interval of fixed half-width
`FRONTIER_TERRAIN_SAMPLE_HALF` = 1,900 binary units (±10.4°) round itself. Two consequences, both independent of the
crowd:

1. **The blocked set over-covers every wall edge by up to 10.4°.** The true boundary lies somewhere between a fitting
   and a failing sample, 15° apart; the failing sample's interval reaches 10.4° back toward the fitting one whatever
   the truth. A ring slot within that band is never offered.
2. **A terrain-free arc that holds no fitting sample disappears.** When the ring's only open arc is narrower than the
   sample pitch and lies between two failing samples, the whole ring reads blocked. In a corridor this happens when
   the ring's free half-angle `asin((w/2 − r_t) / r_eng)` is below 7.5°, the angle of the nearest sample.

When the ring has no admissible angle, `evaluate_target_frontier` falls back to `standby_target_eval`
(`stand_now: true`) and `apply_horizon_frontier` zeroes the velocity: the pursuer stands **where it is**. `Solver`'s
ring rule (`ring.rs`) has no sampled terrain arcs: it tests terrain only at the candidate angle (`RingWalk`), and when
its own bearing point is not admissible it chases straight in. So `Solver` is unaffected.

#### 12.1.2 Traces (development seeds; `tr/`)

- **`corridor` seed 59** (`w=2; R=0.75; r=0.875; k=11`; pillar at (53, 8), band 2.625, Horizon ring 2.605). The
  corridor admits ring points within ±2.7° of the axis; samples at ±7.5° fail, so all 24 do. Under H **every one of the
  11 attackers, the leader included, receives `FrontierAim::Stand` on every tick from tick 0 to 1,380**
  (15,180 = 11 × 1,380 stand decisions; nobody moves a lattice unit; the leader, unit 12, stands at x = 29 with nothing
  in front of it). The meter counts the whole column as stuck with room from tick 250: 12,430 unit-ticks, the scene's
  entire figure. Under S the leader is in range at tick 214 and the column queues behind it. With P1 (below) the
  leader is in range at tick 214, as under S, and the scene's stuck count is 0.
- **`corridor` as a family.** H completes nobody in **134 of 1,000 scenes** (S: 0), all `w = 2` with `r ∈ {0.75,
  0.875}`, exactly the scenes whose free half-angle is under 7.5°. They hold 813,713 of H's 921,696 stuck unit-ticks
  and 134 of its 270-unit completion deficit.
- **`deep-queue` seed 412** (`w=6; ranks=12; files=6; R=0.25; r=0.375`; pillar (48, 8), band 3.625). Both pipelines
  fill the front the same way, but S places 8 attackers in band and H 6: S's two extra stand in the corners against
  the walls, at about 44.4° off the axis. The terrain admits the ring to 46.7°; the sample at 52.5° fails and blots out
  everything beyond 42.1°, so H never offers the corner slots. Units 8 and 13, next in line, receive `Stand` every tick.
  Because the two corner points stay free, **every one of the 66 queued units counts as stuck with room on every
  tick** (37,302 unit-ticks; S 0). The 60-fold figure is mostly this amplification: one hidden slot multiplies by the
  depth of the queue and the length of the scene.
- **`deep-queue` seed 21** (`w=3; R=0.25; r=0.625`; one of the 27 scenes where H completes nobody). The two front
  attackers' own bearings (15.1° off the axis) are terrain-free, but the failing sample at 22.5° blots out everything
  beyond 12.1°. The frontier sends each to a `Gap` point at 10.6°, which lies inside its neighbour's disc; the pair press
  into one another 0.02 outside the band for the whole scene (unit 2: 757 `Gap` and 23 `Straight` decisions; the scene
  records 6 `NoProgress` give-ups). With P1 both bearings are open: `Straight`, in band, 814 `SETTLED`.
- **Why `D-H7c` barely moved `deep-queue`.** `D-H7c` acted only on non-melee chasers whose ring was full; the stalls
  are melee and ranged alike, and the rings were not full but **terrain-erased**. `WP15`'s located cause (§11.6: "ranged
  attackers … corridor ranges 4–6") was also built on a wrong premise: the harness's corridor ranges are 0.25–1
  (`CORRIDOR_RANGES`), so half the attackers are melee by `FRONTIER_MELEE_REACH_CUTOFF`.

#### 12.1.3 How much of B-266 M1 explains

Two measurements, development seeds 1–1,000:

| Arm | `corridor` in slot (of 1,803) | stuck-with-room | give-ups | `deep-queue` in slot (of 3,809) | stuck-with-room | give-ups |
|---|---:|---:|---:|---:|---:|---:|
| S | 1,636 [95 % 1,571–1,704] | 2,502 [701–4,951] | 20 [12–29] | 3,525 [3,424–3,625] | 21,968 [14,298–30,389] | 142 [101–187] |
| H (`c94561b2`) | 1,366 | 921,696 | 90 | 3,290 | 1,373,316 | 167 |
| **Oracle** (H with 1,024 samples of ±33 units: terrain arcs nearly exact) | 1,587 | 22,529 | 216 | 3,681 | 33,978 | 139 |
| **P1** (D-H7f items 1–2 below) | 1,597 | 13,871 | 209 | 3,682 | 25,384 | 191 |

The oracle, which changes nothing but the resolution of the terrain arcs, removes **97.6 %** of `corridor`'s and
**97.5 %** of `deep-queue`'s stuck-with-room ticks and all 161 scenes in which H completes nobody, and lifts both
completions inside (`corridor`) or above (`deep-queue`) `Solver`'s interval. **M1 is the cause of B-266.** P1
clears 98.6 % and 98.2 % (908,968 of 921,696 and 1,288,018 of 1,373,316 unit-ticks lie in scenes it clears
entirely).

#### 12.1.4 What M1's removal exposes (secondary mechanisms, traced)

Once the hidden slots are offered, units walk to them, and two older behaviours surface:

- **M2 — the stall rule abandons an order queued behind a friend Horizon may not push** (both families' give-ups).
  `deep-queue` seed 920, unit 7: it walks to a corner `Gap` (45.585, 10.496) that units 5, 19 and 25 stand between; under
  the owner's contact rules it may not press through them, so it gains no ground, wanders 2.9 units backward round the
  crowd, and gives up at tick 285 (`NoProgress`, order dropped; 19 give-ups in the scene under P1). `corridor` seed 44
  (`R = 0.25`, melee), units 3 and 4: the frontier aims them `Straight` at ring points beside the engaged leader that
  overlap it, because an attacking ally is nudgeable (owner 2026-11-29, `obstacle_holds_ground` excludes attackers)
  and the melee packing shadow (`FRONTIER_MELEE_PACK_FACTOR`) is narrower than the leader's disc; against the corridor
  wall the nudge has nowhere to send the leader, so they press without progress and give up (6 give-ups). The stall rule's
  D-4 exemption (`friend_holds_ahead`, plan `2026-11-19-crowd-edge-steering`) only covers *anchored* friends; under
  `Solver` a unit may press a walking friend, so no progress there meant stuck, but under Horizon the contact rules
  forbid the press, so the time is spent queued, not stalled. Give-ups by range under P1 show it: `corridor` all melee
  (152 at 0.25, 57 at 0.5), `deep-queue` all non-melee (123 at 0.75, 67 at 1).
- **M3 — slots that fit only at zero clearance are not taken** (`corridor`'s residual stuck ticks). `corridor` seed 78
  (`w=3; r=0.5`): three bodies of diameter 1 fill the 3-wide corridor exactly; S puts two attackers beside the leader at
  exactly 1.000 from it; Horizon's ring sits `FRONTIER_RANGED_RING_MARGIN` (0.02) inside the band and its shadows are
  widened by the same 0.02, so the leader's shadow (±21.5°) meets the terrain edge (21.5°) and the slot reads full.
  All of P2's `corridor` stuck ticks (14,034 in 15 scenes) are this class (`w=3, r=0.5`: 9,623; `w=4, r=0.375`:
  4,411, where an in-band unit that settled first stands on the only path to the last corner slot — `corridor` seed 96).
  It is not a stall of a unit that could reach a slot by Horizon's own contact slack; it is the slack itself.
  `deep-queue`'s residual (P3: 30,407 unit-ticks in 19 scenes, all `w = 6`, `r ∈ {0.375, 0.5}`) was traced in one
  scene of the subclass M3b (seed 721: unit 7, which settled in band first, stands 0.03 off the only path to the last
  corner slot, which `Solver` fills by packing at exact contact); the other 18 scenes are not classified here and are
  listed by the build.

### 12.2 The fix by mechanism (`WP15b`)

No constant is retuned and none is added; each item is a rule stated by its mechanism.

#### `D-H7f` — the ring's terrain arcs are located, not sampled

1. **Boundaries by bisection.** The 24 lattice samples stay as the classifier (fit / fail, with the existing
   connectivity test for melee). Between every fitting sample and its failing neighbour, the boundary is located by
   bisection on the angle with the *same* predicate (`disc_fits_at` and `on_connected_ground`), down to one binary
   angle unit; a run of failing samples blocks exactly `[first failing angle, last failing angle]` of its run. The
   resolution is the angle representation itself, so the frontier's terrain arcs and its candidate test
   (`prefilter_candidate_angle`'s `disc_fits_at`) agree. `FRONTIER_TERRAIN_SAMPLE_HALF` is deleted. The cached path
   (`populate_frontier_ring_cache`) stores the located intervals per target and tick, as today.
2. **The bearing's own arc is carved.** When the pursuer's own bearing point fits but a terrain interval covers it
   (a free arc narrower than the sample pitch between two failing samples, as in a corridor narrower than its ring),
   its free arc is located by the same bisection, stepping a pitch at a time outward until a failing angle brackets
   each side, and is removed from the terrain intervals. Per pursuer, only in that case. **Performance:** the carved arc
   is the same for every pursuer whose bearing lies in it (a queue shares it); the build caches it per (target, failing
   run) and tick in the frontier ring cache, with a `// PERFORMANCE RATIONALE:` block, and the cache's bit-identity test
   is extended to it.
3. **Terrain alone never makes a stand.** If, after 1–2, the ring has no admissible angle and no body interval took part
   (terrain alone closes the ring, or the bearing's arc could not be carved because the bearing point does not fit),
   the pursuer chases straight in, as `Solver`'s ring rule does when its bearing point is not admissible. A stand is
   reserved for a ring that bodies fill. (Not prototyped. Its red-first test: a lone unit whose target's ring is
   terrain-free only on an arc narrower than the sample pitch that neither a sample nor the unit's bearing falls in;
   it must chase, not stand at spawn.)

#### `D-H7g` — under Horizon, time queued behind a friend it may not push is not a stall

The pursuit stall check (`check_pursuit_progress`) treats a tick as *queued* when, under `MovementPipeline::Horizon`,
a friend that does not yield to the unit (`yields_to` false) lies within one step of its edge toward its next point,
whether that friend is anchored, walking or attacking. This extends D-4's exemption (anchored friends) by the owner's
contact rules: allies are not pushed except an attacker within its own band, so a unit stopped by a friend is waiting
in a queue, not stuck. `Solver` is unchanged (S-H7). A unit that is truly stuck against terrain or an enemy still gives
up after `STALL_ABANDON_TICKS`, as today.

#### Not changed, and why

- **M3 (zero-clearance slots)** is the 0.02 contact slack Horizon keeps everywhere (`FRONTIER_RANGED_RING_MARGIN`); a
  slot that fits only at exact contact is not taken. That is recorded as a **minor deviation** (charter §8: minor
  differences in details are allowed if recorded) in `DESIGN.md` §4 with this section's figures, not tuned away. The
  harness's `w=3, r=0.5` and `w=4, r=0.375` corridors are built at or near exact fit, which is why the class is
  visible there. If the orchestrator prefers to fix it, it is a separate package (taking the slot at the band's edge
  with the touch tolerance of the solver), not part of `WP15b`.
- **The body-fit test of a candidate against engaged allies** was prototyped (P2a: refuse a ring point whose disc
  overlaps a friend that holds ground) and is **inert** (byte-identical to P1 on both families): attacking friends are
  deliberately nudgeable by the owner's rule, so the overlapping candidates of M2 are admitted by design, and D-H7g is
  what handles them. Not carried.
- `D-H7c` (car-following from the full-ring stand) stays reverted; with D-H7f the rings it addressed are mostly not full.

### 12.3 Prototype figures (development seeds; scratch only, not tuned to)

Arms (`proto.diff`, environment switches on one scratch build of `c94561b2`): **P1** = D-H7f items 1–2
(`HZ_EXACT`, `HZ_CARVE`); **P2** = P1 + D-H7g for chases to a `Gap` only (`HZ_QUEUE`); **P3** = P1 + D-H7g as
specified (`HZ_QUEUE2`, any chase). P2a (P1 + the body-fit test, `HZ_BODYFIT`) was byte-identical to P1 and is
dropped. Harness seeds 1–1,000; S's 95 % bootstrap intervals (per scene, 10,000 resamples) in brackets.

| Family / figure | S | H | P1 | P2 | **P3** |
|---|---:|---:|---:|---:|---:|
| `corridor` in slot (of 1,803) | 1,636 [1,571–1,704] | 1,366 | 1,597 | 1,597 | **1,597** |
| `corridor` scenes completing nobody | 0 | 134 | 0 | 0 | **0** |
| `corridor` stuck-with-room | 2,502 [701–4,951] | 921,696 | 13,871 | 14,034 | **14,034** (all class M3) |
| `corridor` give-ups | 20 [12–29] | 90 | 209 | 34 | **4** |
| `corridor` reversals (`rev_amp`, sum) / T1 | 0 / holds | 0 / holds | 0 / holds | 0 / holds | **0 / holds** |
| `deep-queue` in slot (of 3,809) | 3,525 [3,424–3,625] | 3,290 | 3,682 | 3,681 | **3,681** |
| `deep-queue` scenes completing nobody | 0 | 27 | 0 | 0 | **0** |
| `deep-queue` stuck-with-room | 21,968 [14,298–30,389] | 1,373,316 | 25,384 | 30,407 | **30,407** (class M3, 19 scenes, all `w = 6`) |
| `deep-queue` give-ups | 142 [101–187] | 167 | 191 | 0 | **0** |
| `deep-queue` T1 M1 / M1-hi (S bound 119.97 / 2.74) | 68.83 / 1.66 | 0.02 / 0.00 | 0.09 / 0.03 | 0.00 / 0.00 | **0.00 / 0.00** |
| `deep-queue` known answer holds | 49.0 % | 50.1 % | 71.7 % | 71.7 % | **71.7 %** |
| `deep-queue` `fo_move_max` | 0.190 | 0.161 | 0.244 | 0.244 | **0.244** (one scene, 655; all others ≤ 0.145) |
| `enemy-press` give-ups / completions | — | 3,500 / 259 | 3,558 / 257 | 3,258 / 257 | **3,141 / 257** |
| `surround-moving` give-ups / reversals | — | 1,470 / 9 | 1,469 / 9 | 1,423 / 10 | **1,177 / 0** |

- **Other families.** P1 and P2 leave `gap`, `cross`, `corner`, `hold-line`, `wedge`, `hallway`, `stutter` and
  `lanes` byte-identical to H; P2 moves `arc` (give-ups 170 → 139) and P1/P2 move `enemy-press` and
  `surround-moving` as tabled. The harness's own verdicts (`agg1`, `agg2`): **no T1 to T7 or K verdict changes from
  holds to fails in any family**; T1 holds everywhere (`corridor` 0.00 / 0.00).
  P3 moves the same five families as P2 and no other; on `arc` it removes all give-ups (170 → 0, T4 now holds; S
  318) while stuck-with-room rises 8,602 → 10,114 (S 104,464): a unit now waits where it used to abandon its order.
  `agg3/report.txt` holds P3's verdicts.
- **Matrix (24 development seeds, 1,464 runs) and clashes (`pulse_bot`, `razor_mantis`, seeds 1–4 and 7):** P1, P2
  and P3 are **byte-identical to H** on every run (misses of record 0; 4 over all seeds, as H on this catalog). No matrix
  battle puts an engagement ring against terrain that the samples misjudge.
- **Not met by any prototype:** `corridor`'s stuck-with-room (14,034 against S's upper 4,951) and `deep-queue`'s by 18
  unit-ticks (30,407 against 30,389), both entirely class M3; `deep-queue`'s `fo_move_max` in one scene (655). These
  are what 12.4 makes the build trace and list, not tune.

### 12.4 Acceptance (registered now, before the build; development seeds)

- **`corridor`** (seeds 1–1,000): attackers in slot ≥ `Solver`'s 95 % lower bound (1,571); T1 M1 and M1-hi 0.00 /
  0.00 with **0 reversals** (`rev_amp` sum 0); give-ups ≤ `Solver`'s 95 % upper bound (29); stuck-with-room
  ≤ `Solver`'s upper bound (4,951) **once the M3 class is excluded** — every scene above zero stuck is listed with its
  class (M3 or new), and any scene not of class M3 fails the row.
- **`deep-queue`**: in slot ≥ 3,424; give-ups ≤ 187; T1 within `Solver`'s bound (M1 ≤ 119.97, M1-hi ≤ 2.74, as
  today); stuck-with-room ≤ 30,389 under the same M3 rule as `corridor` (every scene listed and classed; a scene
  outside M3/M3b fails the row); known answers not worse than H; `fo_move_max` not above `Solver`'s 0.190, and any
  scene above H's 0.161 traced (P3: one, seed 655, at 0.244; a mechanism found there is fixed, not tolerated).
- **No scene of either family completes nobody** (H: 134 and 27).
- **Every other harness family** not worse than H on T1, give-ups, completion and known answers; scenes that move are
  listed by family.
- **WP14's guards hold**: `horizon_guard_tests.rs` (battle 26 against S, battle 27 floors 0.1768 / 17.62, switch caps
  and classifier, the 18-run time-out list), B-192 (battle 28 24/24), S-H7 (CS = S), and the matrix's misses of record
  0. On the development matrix P1 to P3 are byte-identical to H on all 1,464 runs, so any movement of a battle in the
  build is traced.
- **Unit tests (red first):** (i) a pursuer in a corridor whose ring's free half-angle is under 7.5° gets `Straight`,
  not `Stand` (red on `c94561b2`); (ii) a ring slot 44° off a wall-bounded axis (deep-queue's corner) is offered
  (red); (iii) the located boundary agrees with `disc_fits_at` to one binary unit on both sides; (iv) the carved arc is
  bit-identical cached and uncached; (v) a pursuer behind a walking friend that does not yield accrues no stall under
  Horizon and still accrues it under `Solver`; (vi) item 3's lone-unit test.
- **Cost:** C-0 callgrind on all 11 rows ≥ 55 TPS projected (bisection runs per target only where its ring meets a
  wall; the carve only for a pursuer whose bearing lies in a blocked run).
- Goldens re-recorded once and proved on the four builds; the first differing checkpoint of each is traced to a ring
  that meets terrain (S-H1 otherwise).

### 12.5 Stop rules

- **S-H8.** If D-H7f misses `corridor`'s or `deep-queue`'s completion bar, or `corridor` T1 shows any reversal, the
  package stops and reports the traces; no constant is tuned. One orchestrator amendment is allowed.
- **S-H9.** If D-H7g raises T1 or the stuck-with-room figure of any family beyond `Solver`'s bound (a waiting unit
  that never gets a slot is a stall the meter sees), revert D-H7g only and report the give-up figures; D-H7f stands.
- **S-H10.** If any matrix battle or clash moves, it is traced before acceptance; a move whose first difference lies in
  a scene without terrain on an engagement ring stops the package.
- S-H2 (B-192), S-H7 (`Solver` byte-identical) apply unchanged.

### 12.6 Place in the work-package order

`WP15b` comes **before `WP20`** and after `WP19` (one building agent at a time on `horizon-fix`): it reopens WP15
under this amendment. B-266 is closed by it if 12.4 holds (`DESIGN.md` §4: fixed, with this section's figures; M3
recorded as the minor deviation above). WP20's Stage A then re-measures every family on the `WP15b` tree.

### 12.7 Q0161

**Not filed.** The cause of B-266 is located (M1), a fix by mechanism exists and reaches both completion bars on
development seeds, so the owner question drafted in §11.14 is moot. If `WP15b` stops under S-H8, the orchestrator files
Q0161 as drafted, default (a) (ship with B-266 open), with this section's figures as background.

### 12.8 As built: `WP15b` (2026-12-01, implementation agent)

- **Step 0, merge (`204a1b63`).** `main` `70a669e9` (WP-K) merged; one code conflict in `propose_step`, resolved so
  that `Solver` reads exactly `main`'s rule (`known_leg_permits`) and `Horizon` keeps its one-leg `probe_permits`
  disjunct. `Solver` matrix and clashes equal `main`'s (CS = S, outcome columns), the branch's `Solver` harness and
  everything under `Horizon` are byte-identical to before the merge, goldens unchanged (evidence §10.8).
- **Built (`29f37265`).** `movement/frontier/terrain.rs` holds `D-H7f`: rule 1 (`RingTerrain::append_blocked_arcs`,
  bisection to one binary unit between the 24 samples; `FRONTIER_TERRAIN_SAMPLE_HALF` deleted), rule 2
  (`locate_bearing_arc` and `carve_free_arc`; carved arcs cached per ring-cache slot and tick in
  `frontier_ring_carves`), rule 3 (`terrain_alone_closes`, applied by `chase_when_terrain_closes`: a stand whose ring the
  terrain intervals alone close becomes a straight chase, kept as a non-open standby so spill-over still applies). Rule
  3 is read as "terrain alone closes the ring", which covers both cases of §12.2's parenthesis; a stand on a ring that
  terrain leaves open stays a stand. `D-H7g` is `friend_unyielding_ahead` in the pursuit stall check, under `Horizon`
  only. No constant added or retuned.
- **Decision recorded.** Rule 2 brackets each side by stepping one pitch (2,730 units) at a time from the bearing, as
  §12.2 says; a reused cached arc equals the one a pursuer would locate whenever the predicate changes once between its
  bearing and each end (bisection's own precondition), and the bit-identity test checks it on a carving column.
- **Acceptance (§12.4), development seeds only** (table in evidence §10.9). Met: both completion bars, give-ups, T1
  with 0 reversals, no scene completing nobody, known answers, stuck-with-room once M3/M3b are excluded (every scene
  listed and classed: `corridor` 8 M3 and 7 M3b scenes, `deep-queue` 19 M3b scenes, none of a new class), every other
  family's T verdicts (only `arc` T4 moves, from fails to holds), WP14's guards, B-192, CS = S, misses of record 0,
  C-0 (lowest 58.9 ticks/s, the casters row), goldens on four builds. W is byte-identical to the prototype P3 in all 13
  families and to H on the matrix and the clashes, so S-H10 has nothing to trace.
- **Not met: `deep-queue` `fo_move_max`** 0.244 against `Solver`'s 0.190, in seed 655 alone. Traced (evidence §10.9):
  every queued pursuer is given the same one-body corner pocket, which a settled in-band unit seals, and the column
  compresses against the wall. That is a new mechanism (slot reachability or capacity), filed as **B-268**, not fixed
  here: no rule of §12.2 addresses it and a fix needs its own plan. B-266 therefore stays open on this one row
  (`DESIGN.md` §4).
- **Two strict readings for the orchestrator.** (1) `deep-queue`'s raw stuck-with-room figure, 30,407, is 18 above
  `Solver`'s upper bound, and `D-H7g` raised it from P1's 25,384; S-H9 read on the raw figure would revert `D-H7g`
  (and put `deep-queue` give-ups at 191 > 187 and `corridor`'s at 209 > 29), read like §12.4's row (M3/M3b excluded) it
  does not fire. This build applies §12.4's reading. (2) `enemy-press` completes 257 attackers against H's 259 (470
  scenes move, give-ups 3,500 → 3,141, answers and T1 unchanged); the family has no completion bar.
- **Stop rules.** S-H8 not fired (both completion bars met, `corridor` 0 reversals), so Q0161 stays unfiled; S-H9 as
  above; S-H10 nothing moved; S-H2 and S-H7 hold.
- **Records.** `DESIGN.md` §4: B-266 updated, B-268 added, M3 recorded as a minor deviation of `Horizon` with M3b.

## 13. Amendment 9 (orchestrator, 2026-12-01) — B-268 Located: the Whole Queue Is Sent at a Corner Pocket a Settled Friend Holds Shut; the Fix by Mechanism (`WP15c`)

- **Date:** 2026-12-01. **Author:** a planning agent for the orchestrator (charter §6, full plan level: the change
  moves harness scenes and may move goldens). **Branch:** `horizon-fix` `e1fa3093`.
- **Scratch (never committed):** detached worktree `.claude/worktrees/horizon-b268` (removed after this amendment);
  everything else under `~/scratch/horizon-fix/b268/`: `proto.diff` (instrumentation and every prototype as one diff,
  each behind the switch `HZ_CAP`), `b268_trace.rs` (the tracer: per-tick frontier decisions, groups of pursuers
  sharing one `Gap` point, largest moving friend overlap), `tr*.txt` (traces), `census/` (the shared-slot census),
  `out/<arm>/` (harness CSVs, matrix, clashes), `cmp.py`, `class-p10-dq-serial.txt` (the WP15b classifier on the
  chosen prototype). **Development seeds only:** harness 1–1,000, the matrix's 24, clashes 1–4 and 7. HZ-A, HZ-H, HF,
  HE and HC not touched.
- **Arms.** S = `main`'s `Solver` (`wp13m/out/S`); W = `WP15b` (`wp13m/out/HW1`; the scratch build with every switch
  off, B0, is byte-identical to it on `deep-queue`); prototypes P1–P11 below, each W plus one switch.

### 13.1 Orchestrator rulings on `WP15b` (recorded here)

1. **S-H9.** §12.4's reading applies: stuck-with-room is counted with the M3 and M3b classes excluded, so S-H9 did
   not fire and `D-H7g` stands. The raw `deep-queue` figure, 30,407 unit-ticks against `Solver`'s upper bound
   30,389, is recorded as such (evidence §10.9).
2. **M3b.** The 13 `deep-queue` scenes in which a settled in-band attacker seals the corner by 0.1 stay classed M3b.
   A unit waiting behind a slot held by a settled attacker of its own band is natural queueing, not a stall: the owner's
   rule (2026-11-29) lets allies nudge an attacker only within its band, so the sealing unit legitimately holds. This
   is part of `Horizon`'s recorded minor deviation M3/M3b (`DESIGN.md` §4).

### 13.2 Diagnosis

#### 13.2.1 What every queued pursuer is told (the shared slot)

The frontier (`evaluate_target_frontier`) offers a pursuer the free arcs of its target's engagement ring. Bodies cast
shadows on the ring only when they stand within its radial band (`compute_ally_ring_interval` returns nothing for a
friend more than `r_sum + FRONTIER_RANGED_OUTER_MARGIN` off the ring), and the candidate points of a free arc are fixed
by the arc alone (`build_candidate_angles`: its two endpoints less `FRONTIER_ARC_ENDPOINT_MARGIN`). So every queued
pursuer of a ring whose own bearing point is shadowed is offered the same few points, and, distance dominating the
score, all of them choose the same one. `Solver`'s ring rule does the same by design ("There are no claims and no
contention", `ring.rs`), and so does StarCraft II's steering as far as it is documented (each unit aims at "the gap
closest to the centre of its path", movement survey SC-2).

This is ordinary, not a fault by itself. A census of the development seeds 1–100 under W (the tracer groups this
tick's `Gap` decisions by target and point) finds groups of three or more pursuers sharing one point in five families,
exactly the five `WP15b` moved: `deep-queue` 93 scenes (largest group 47), `corridor` 58 (10), `arc` 89 (18),
`enemy-press` 100 (42), `surround-moving` 100 (23); none in the other eight. In every scene but one the convergence
overlaps no pair beyond `Solver`'s worst (harness `fo_move_max`); the exception is seed 655.

#### 13.2.2 Seed 655: the shared slot is a pocket no pursuer can enter

`deep-queue` seed 655 (`w=6; ranks=11; files=6; R=0.75; r=0.375; v=0.1875`), pillar (50, 8), ring radius 4.105,
corridor `5 ≤ y ≤ 11`, so a centre must keep `y ≤ 10.625`.

- **Ticks 12–27.** Both corner pockets of the ring are open; the six files split, about 30 pursuers aimed `Gap` at
  each corner point (`tr655.txt`: groups of 28–31 at (46.78, 5.45) and (46.83, 10.60)).
- **Tick 28.** The south pocket closes. From then on **all 59 queued pursuers** are aimed at one point,
  (46.825, 10.602): a 0.64° free arc between the located north-wall edge and the shadow of unit 7, which settled in
  band at (46.387, 9.949) on its own bearing point (`Straight`).
- **The pocket is closed while unit 7 holds.** To reach the point from the queue a disc must pass between unit 7 and
  the wall: unit 7's centre is 0.676 below the line `y = 10.625`, while a walker of radius 0.375 passes a friend of
  radius 0.375 no closer than 0.720 (the radius sum less the horizon pass's moving bound, 4/5 of
  `moving_overlap_permille` = 4 %). The radial way in from outside the ring runs into the wall. The pocket opens only
  when unit 7 gives way: unit 13, the nearest pursuer, slides along the wall from tick 46, presses unit 7 down the ring
  by 0.07 (9.949 → 9.879, with unit 6 giving 0.013) by tick 76, an owner-legal nudge within its band, and enters at
  tick 80. The column converged on the point from tick 28; the overlap peaked at tick 46.
- **The column compresses.** All six files steer north-east at the one point; the south files press the north files
  against the wall; walkers 42 and 48, side by side between units 41/47/53 to the south and 49/55 on the wall, close
  from 0.651 to 0.567 between ticks 40 and 46 (`fo_move` 0.244 at tick 46).
- **Why H stood and `Solver` stands.** Before `WP15b` the ±10.4° blot of the 142.5° terrain sample hid the pocket:
  the ring read full and the queue stood (`fo_move` 0.101). Under `Solver` unit 7 settles in the corner itself, at
  (46.470, 10.134), packing at exact contact (M3); the ring has no free angle and the whole queue stands from tick 20
  (`fo_move` 0.010).

**Mechanism (M4).** The frontier offers a pocket of the ring that lies between terrain and a settled body although no
pursuer can walk into it under the contact rules until that body is pressed aside; because a free arc's points are
shared, the whole queue is sent at it, and the queue's lateral convergence on one point against a wall is what
overlaps two walkers. Remove the pocket while the body holds and the ring reads full, as it does under H and
`Solver`, and the queue stands: the M3b queueing of ruling 2.

#### 13.2.3 The other families

- **Moving friend overlap above `Solver`.** Against S's per-family maximum, W is above only in `deep-queue` (655) and,
  by hundredths, in `corridor` (0.029 against 0.010; H 0.021) and `hallway` (0.026 against 0.010; unchanged by
  `WP15b`); both of the latter are the contact layer's tolerated overlap, not a squeeze.
- **`enemy-press`.** The pattern is present (shared points in every scene, groups to 42) and `WP15b` raised the
  family's moving overlap: 32 scenes rise by more than 0.05 over H, the worst seed 311 from 0.084 to 0.940 (S 0.999;
  the pair is two defenders of player 1). It stays below `Solver`'s 1.000, so no bar fails, and the reservation
  prototypes below remove it (P1: 0.012 in 311), so the attackers' convergence is implicated; it is not a corner
  pocket, so M4's rule leaves it (P11: 0.940). Registered as **B-269** (trace in `WP20`).
- **`arc`, `corridor`, `surround-moving`** show the pattern with no overlap or stall above S.

### 13.3 Survey: how crowds avoid sending many units at one slot

| # | Source | What it does | Bearing on M4 |
|---|---|---|---|
| R-1 | StarCraft II, GDC 2011 (Anhalt), notes as cited in the movement survey (SC-2, SC-4) | One A* per agent; local steering aims each unit at "the gap closest to the centre of its path"; no slot claims are described | Same shared-gap behaviour as `Solver` and `Horizon`; no reservation to copy |
| R-2 | Blizzard, *Game Guide: Unit Positioning* (SC-10) | Units outside the concave stand; the player moves them | A rear unit with no reachable place stands; it is not sent at an unreachable one |
| R-3 | Units holding, attacking or patrolling block; idle ones are pushed (SC-8; owner rule 2026-11-29: allies nudge attackers only within their band) | A fighting unit is a hard obstacle for its allies | A pocket behind a settled attacker is reachable only through the gap it leaves |
| R-4 | Pentheny, *Advanced Techniques for Robust, Efficient Crowds*, Game AI Pro 2 ch. 17 (FF-7) | Agents "pile up at popular, shared path waypoints"; congestion cost on a grid, with hysteresis | Names the failure; congestion costs are a tuned field, not adopted |
| R-5 | Action-game attack slots and tokens: *Battle Circle AI* (Tuts+, <https://code.tutsplus.com/battle-circle-ai-let-your-player-feel-like-theyre-fighting-lots-of-enemies--gamedev-13535t>); attack-token systems (<https://www.strayspark.studio/blog/attack-token-system-ue5-group-combat-that-feels-fair>) | A target owns a few positional slots; an agent claims one before approaching and releases it after | Slot reservation; prototyped below as P1–P4 |
| R-6 | Supreme Commander 1 and 2 (Emerson, Game AI Pro ch. 23; FF-1) | Colliding units "stopped and waited for the conflict to resolve" (SupCom 1); physics pushing (SupCom 2) | Waiting is the established answer when a place is not reachable |

The simplest sound rule is R-2 read with R-3: **offer a place only if the walker can get there under the contact
rules it walks by**. Reservation (R-5) solves a different problem (who of several reaching pursuers goes first) and,
as measured below, changes who reaches which slot in every family that queues.

### 13.4 Prototypes (development seeds; scratch only, not tuned to)

Each arm is W plus one rule; figures over harness seeds 1–1,000 (`deep-queue` unless named).

| Arm | Rule | in slot (W 3,681; bar ≥ 3,424) | give-ups (≤ 187) | stuck-with-room raw | `fo_move_max` (≤ 0.190) | other families |
|---|---|---:|---:|---:|---:|---|
| P1 | Reservation: a free arc holds ⌊chord / 2r⌋ + 1 pursuers; friends whose tick-start claim lies in it and who are nearer their claim than the actor take it | 3,498 | 144 | 778,834 | 0.066 | `corridor` 1,573 in slot, stuck 88,756; `surround-moving` answers 167 → 17; `enemy-press` 0.940 → 0.528 |
| P3 | P1 with capacity from the ring's own shadow width | (spot seeds as P1; run stopped) | | | | |
| P4 | Reservation in queue order: standing friends of the target count too, all ranked by distance to the arc's midpoint | 3,493 | 101 | 1,550,399 | 0.046 | `corridor` 1,573, stuck 87,011 |
| P8 | **Sealed pocket** (rule D-H7h below without its direct-reach clause) | 3,649 | 0 | 127,386 | 0.145 | eight `w=4, r=0.875` scenes lose their second slot (2 → 1) |
| P9 | P8, but a sealing attacker is first moved along the ring by the slack its far neighbour leaves (0.063 for unit 7) | = W on seeds 401–460 | | | 0.244 (655 offered again) | rejected: offering a pocket that opens by a press re-creates the convergence |
| P10 | P8 plus the direct-reach clause, enemies still settled bodies | 3,657 | 0 | 121,742 | 0.145 (849; 655: 0.063) | `enemy-press` 203 scenes move, completions 257 → 235 (seed 963: 12 → 0) |
| **P11** | **D-H7h as specified: P10 with settled friends only** | **3,657** | **0** | **121,742** (M3 4,390, M3b 117,352, other 0) | **0.145** (849; 655: 0.063) | `enemy-press` 139 scenes move, completions 257 (= W); 11 other families byte-identical; see 13.6 |

- **Why reservation fails here.** Under W the fill of a corner is a race the nearest few win while the rest press
  behind them; with reservation one pursuer goes and the others stand while the meter sees room, and when that one is
  blocked the slot is never filled (P1 seed 412: unit 8 never reaches the corner W's unit 8 took by tick 100). It also
  flickers: a claim exists only after a tick spent walking, so a newly opened arc sends everyone for one tick (P1)
  unless standing friends count (P4), and a moving target's claims go stale (`surround-moving`'s answers). Two
  formulations, both measured, miss the stuck-with-room row by a factor of 25 to 50 (all of it units standing while
  their slot's one claimant fails to arrive, which is not M3 or M3b) and give up 183 to 188 of W's attackers in slot;
  P1 also drops `surround-moving`'s known answers from 167 to 17. No reservation rule is proposed.
- **Why P8 needed the direct-reach clause.** In the `w=4, r=0.875` scenes (seed 11: unit 3 stands at (48.490, 8.987),
  0.05 from its slot) the pursuer already stands in the pocket's mouth; the clause offers the arc whenever the
  pursuer's own straight walk reaches it.

### 13.5 The rule (`WP15c`)

No constant is added or retuned; the rule reads the contact layer's catalog tolerance and the frontier's existing
geometry.

#### `D-H7h` — a ring pocket the walker cannot enter is not offered

For a ground pursuer, after `D-H7f` has built its target ring's free arcs, a free arc `A` that is not the whole ring is
a **pocket** when one end abuts terrain (a located terrain interval) and the other abuts the shadow of a **settled
friend** `B`: a body of the pursuer's owner anchored at tick start (`SteeringObstacle::anchored`: attacking in band,
holding position, immobile). Enemies are not settled bodies here: they move and fight on their own, and a pocket
beside one is not a queue behind an ally (P10, which counted them, moved 203 `enemy-press` scenes and cost 22
completions there, seed 963 alone 12 → 0). Let `M` be the ring point at `A`'s middle angle and `ρ` the closest a
walker may pass `B` under the contact rules: `r_B + r_actor` less `SOLVER_MOVING_EXCESS_SHARE_NUM /
SOLVER_MOVING_EXCESS_SHARE_DEN` of `moving_overlap_permille` of it (the horizon pass's own moving bound between
friends). The pocket is **reachable** when any of these holds:

1. **Direct:** the pursuer's straight walk to `M` keeps its centre at least `ρ` from `B` and `disc_sweeps` it (the
   pursuer is already in the pocket's mouth);
2. **From outside:** `disc_sweeps` from `M` out along its bearing to the standby radius
   (`r_eng + 2·r_actor + FRONTIER_STANDBY_OFFSET`, where queued units stand);
3. **Past `B`:** a `RingWalk` round `B` at radius `ρ`, from `M`'s bearing seen from `B` to `B`'s back (the bearing of
   `B` from the target), stays on terrain.

An unreachable pocket is removed from the pursuer's free arcs. If no arc remains, the existing rules apply unchanged:
the pursuer stands (`standby_target_eval`), keeps its order, accrues no stall, and spills over if `Acquired`. `B`'s
possible nudge is deliberately not counted: an attacker yields only within its band and only when pressed (owner,
2026-11-29), so a pocket that opens only by pressing `B` is a slot held by a settled attacker, and waiting behind it is
the M3b queueing of §13.1, ruling 2. Counting the nudge (P9) offers seed 655's pocket again, and with it the
convergence. **Cost, recorded:** the corner slots W reached by pressing a settled attacker aside are left empty
(13.6), as `Solver` leaves them; this extends the M3/M3b minor deviation.

- **Reads:** the tick-start snapshot only (`obstacles`, `attacking_at_start`, `grids`), the static map and the catalog
  contact rules; ties between candidate bodies broken by id. Permutation invariance (`PermDiff == 0`) holds.
- **Finding `B`.** The build tags each body interval with its body in both the cached and uncached ring paths
  (`CachedRingBody` already carries the id), and records which interval bounds each end of a free arc when
  `FreeArcList::subtract_intervals` builds it, rather than searching the grid as the prototype does.
- **Performance.** Clauses 2 and 3 depend only on the ring and the arc, not on the pursuer: the build caches the
  verdict per ring-cache slot and arc with the ring cache (cleared each tick), with a `// PERFORMANCE RATIONALE:` block
  and an extension of the cache's bit-identity test; clause 1 is one segment test per pursuer and pocket. Pockets exist
  only on rings that meet terrain.
- **`Solver`** is unchanged (S-H7).

### 13.6 Prototype P10 against the `WP15b` acceptance (development seeds)

Arms as in 13.4; S's 95 % bootstrap intervals as §12.4. P11's `deep-queue` is byte-identical to P10's.

| Row (§12.4) | Bar | S | W | **P11** | Verdict |
|---|---|---:|---:|---:|---|
| `deep-queue` `fo_move_max` | ≤ 0.190 | 0.190 | 0.244 (655) | **0.145** (849; 655: 0.063) | **pass** (T7 fails → holds) |
| `deep-queue` in slot (of 3,809) | ≥ 3,424 | 3,525 | 3,681 | 3,657 | pass |
| `deep-queue` give-ups | ≤ 187 | 142 | 0 | 0 | pass |
| `deep-queue` T1 M1 / M1-hi | ≤ 119.97 / 2.74 | 68.83 / 1.66 | 0.00 / 0.00 | 0.00 / 0.00 (reversals 2 → 0) | pass |
| `deep-queue` stuck-with-room, M3/M3b excluded | ≤ 30,389 | 21,968 | 30,407 raw; 0 other | 121,742 raw (37 scenes: M3 4,390, M3b 117,352); **0 other** | pass |
| `deep-queue` known answers | ≥ W | 49.0 % | 71.7 % | 72.4 % | pass |
| `corridor` (all rows) | §12.4 | — | — | byte-identical to W | pass |
| scenes completing nobody | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | pass |
| other families' harness verdicts | none from holds to fails | — | — | none; 10 families and the mirror byte-identical to W | pass |
| `enemy-press` | T1, give-ups, completion, answers not worse | — | 0.26 / 0.07; 3,141; 257; 51.3 % | 0.27 / 0.08 (M1 under an order 0.16 = W; the rise is idle defenders, inside W's 95 % interval [0.19, 0.33]); 3,145; 257; 51.3 % | see note |
| `surround-moving` | as above | — | — | 2 scenes move; totals equal W | pass |
| matrix (1,464 runs), clashes | byte-identical or traced | — | — | byte-identical to W; misses of record 0 | pass |

- **What moves in `deep-queue`.** 34 scenes. 23 lose attackers in slot (532 and 929 two each, the others one) and one gains (719, 4 → 5): net
  −24. In 22 of the 23 W
  had more attackers in slot than the scene's known answer (W 8 against 7, or 6 against 5), each the corner slot W's
  pursuers reached by pressing a settled attacker aside. Three scenes now hold fewer than their known answer where
  `Solver` holds more (515, 532, 929: P11 6, answer 7, S 8). The stuck-with-room rise is the queue now waiting
  behind those corners: every one of the 37 scenes was re-run with the `WP15b` classifier (`class-p10-dq-serial.txt`):
  M3 at the ring's slack (172, 747 and parts of 309, 429, 719), otherwise M3b, the room opening only when a settled
  in-band friend yields 0.01–0.1 (0.2 in 429) — ruling 2's natural queueing. No other class.
- **`enemy-press` note.** The family is chaotic (`WP15b` moved 470 of its scenes); P11 closes a pocket in 139 scenes on
  a handful of ticks each (seed 601: 13 decisions), and the outcomes diverge. Completions and answers are unchanged,
  give-ups +4 (W 3,141, H 3,500), the T1 point estimate +0.01 in idle defenders' reversals only. Read strictly
  against W's point figure the T1 row moves by 0.01; read against W's interval it holds. The acceptance below takes
  the interval for this family and says so.
- **Cost.** Not measured on the prototype (it searches the grid and allocates; the build caches, 13.5). Registered in
  13.8.

### 13.7 Tests (red first on `e1fa3093`)

1. `a_corner_pocket_sealed_by_a_settled_attacker_is_not_offered` — a corridor ring whose only free arc lies between
   the wall and an in-band attacker standing nearer the wall than a walker's passing distance: the queued pursuer gets
   `Stand` (red: `Gap` at the pocket).
2. `a_queue_does_not_converge_on_a_sealed_pocket` — the seed-655 geometry built directly (pillar, wall, seven
   in-band attackers, a 6-file queue): no pursuer is aimed at the pocket point while unit 7 holds, and the largest
   moving friend overlap stays at or below 0.190 (red: 59 pursuers aimed at it, overlap 0.244).
3. `a_pocket_reachable_past_its_body_is_offered` — the same with the attacker one passing distance plus 0.01 from the
   wall: `Gap` at the pocket (guards against over-closing; green before and after).
4. `a_pursuer_in_the_pockets_mouth_is_offered_it` — the `w=4, r=0.875` geometry of seed 11 (P8's failure): `Gap`
   (green before; red under P8, which is why clause 1 exists).
5. `a_pocket_open_from_outside_is_offered` — a pocket against a lone rock in open ground whose radial way in is clear:
   offered (clause 2).
6. `a_pocket_beside_an_enemy_is_offered` — the same geometry as test 1 with the in-band body an enemy: offered (P10's
   failure, green before and after).
7. `the_pocket_verdict_is_bit_identical_cached_and_uncached` — the cache proof.
8. `solver_is_unaffected_by_the_pocket_rule` — `Solver` byte-identical on a sealed-pocket scene.

### 13.8 Acceptance (registered now, before the build; development seeds only)

Every row of §12.4 that `WP15b` passes must still pass, and the failing one must pass:

- **`deep-queue`** (seeds 1–1,000): in slot ≥ 3,424 (`Solver`'s 95 % lower bound); give-ups ≤ 187; T1 M1 ≤ 119.97 and
  M1-hi ≤ 2.74; known answers not worse than W (71.7 %); every scene whose attackers in slot fall below W's is listed with its
  pocket; **`fo_move_max` ≤ 0.190** in every scene, seed 655 included;
  stuck-with-room ≤ 30,389 once M3 and M3b are excluded, every scene above zero listed and classed by the `WP15b`
  classifier (M3: no room at the ring's slack; M3b: the room is a pocket behind a settled in-band body, at any yield
  that body would need), and any scene of another class fails the row.
- **`corridor`**: in slot ≥ 1,571; T1 0.00 / 0.00 with 0 reversals; give-ups ≤ 29; stuck-with-room ≤ 4,951 with M3/M3b
  excluded, classed as above.
- **No scene of either family completes nobody.**
- **Every other harness family** (`enemy-press` as below) not worse than W on T1, give-ups, completion and known answers (the harness's
  `--aggregate` verdicts: no T or K verdict from holds to fails); scenes that move are listed by family.
- **`enemy-press`** (no completion bar, as in §10.9): completions and known answers not below W (257, 51.3 %)
  and give-ups not above H (3,500), the references `WP15b` passed on; T1 M1 inside W's 95 % interval [0.19, 0.33] with its verdict holding (the family is chaotic:
  a pocket closed on a few ticks diverges a scene); `fo_move_max` not above W's 0.940 (B-269 is traced in `WP20`,
  not fixed here).
- **WP14's guards** (`horizon_guard_tests.rs`), B-192 (battle 28 24/24), S-H7 (CS = S) and the matrix's misses of
  record 0 hold; a matrix battle or clash that moves is traced to a ring pocket (S-H12).
- **Cost:** C-0 callgrind on all 11 rows ≥ 55 TPS projected.
- **Goldens:** re-recorded once if they move, proved on the four builds, the first differing checkpoint traced to a
  ring that meets terrain.

### 13.9 Stop rules

- **S-H11.** If D-H7h leaves any `deep-queue` scene above 0.190, or lowers `deep-queue` in slot below 3,424 or
  `corridor` below 1,571, the package stops and reports the traces; no constant is tuned and no reservation rule is
  substituted (P1–P4 measured). One orchestrator amendment is allowed; after it, the orchestrator files Q0161 (13.11).
- **S-H12.** If a matrix battle or clash moves and its first difference lies in a scene with no ring pocket, the
  package stops.
- **S-H13.** If any stuck-with-room scene of `deep-queue` or `corridor` is of neither class M3 nor M3b, the package
  stops and reports it.
- S-H2 (B-192) and S-H7 (`Solver` byte-identical) apply unchanged.

### 13.10 Place in the work-package order

`WP15c` comes **after `WP15b` and before `WP20`** (one building agent at a time on `horizon-fix`). B-268 is closed by it
if 13.8 holds; then B-266 is closed too (its last row was this one). `WP20`'s Stage A re-measures every family on the
`WP15c` tree and traces B-269.

### 13.11 Q0161 (reserved, not filed)

A rule by mechanism exists and its prototype meets every row on development seeds, so Q0161 is **not filed**. If
`WP15c` stops under S-H11 after its one amendment, the orchestrator files it on `main` as drafted:

> **Q0161: Ship `Horizon` with B-268 open?**
> - **Blocking:** no. **Default until answered:** (a).
> - Under `Horizon`, a queue of pursuers whose target's engagement ring has one corner pocket left — between a wall and
>   an attacker already firing — is sent at that pocket, though no pursuer can walk into it; in one development scene
>   of 1,000 (`deep-queue` seed 655) the converging column overlaps two walking friends by 24 % of their radii, against
>   19 % for `Solver`'s worst scene. Every other measured row of the fix (`WP15b`) is met.
> - (a) Ship `Horizon` as the default with B-268 open and `Solver` selectable in `movement_rules.ron`
>   (recommended); (b) keep `Solver` the default until B-268 is fixed.

### 13.12 As built: `WP15c` (2026-12-01, implementation agent)

- **Step 0.** `origin/main` is still `70a669e9` (merged in `204a1b63`), so no merge was needed and CS = S stands as
  recorded in evidence §10.8.
- **Built (`ab64f8c2`).** `movement/frontier/pocket.rs` holds `D-H7h` as §13.5 states it:
  `SimWorld::close_unreachable_pockets` runs on every ring the frontier builds (`offered_engagement_arcs`, cached or
  not), after `D-H7f`; clauses 1 (`walks_straight_in`), 2 (`opens_from_outside`) and 3 (`opens_past_body`), with
  `ρ = r_sum − friend_moving_bound(r_sum)`, the horizon pass's own bound, now one shared function. Clauses 2 and 3 are
  cached per ring-cache slot, arc and body for the tick (`frontier_pocket_verdicts`, `PERFORMANCE RATIONALE`). Every
  body interval carries its tag in both ring paths (`CachedRingBody::Ally::seal`, `push_body_ring_shadow`). No
  constant added or retuned; `Solver` unchanged.
- **Decisions recorded.**
  1. *Which interval bounds an arc end* is read by exact end matching after `FreeArcList::subtract_intervals` (an
     interval whose last blocked angle is the arc's start − 1, or whose first is its end), not recorded inside the
     subtraction: it is the same interval, the subtraction stays shared with the horizon steering unchanged, and the
     scan runs only on rings with terrain intervals and a free arc short of the whole ring.
  2. *Only a settled friend's disc shadow seals.* A friend on a small melee ring (`packs_melee_chord`: melee, no inner
     ring, `r_eng < 2·r_sum`) shadows the ring with the packing chord, which already lets pursuers stand closer to it
     than its disc allows, so the passing distance `ρ` is not that ring's rule. P11 found `B` by its disc-shadow
     distance (`r_B + r + 0.02` within 1/64) and so never sealed a packed chord; the first build, tagging every settled
     shadow, did, and was measured on development seeds before this choice (evidence §10.10): `corridor` moved in 58
     scenes (all `R ≤ 0.5`), 19 fewer in slot (1,578, still ≥ 1,571; `Solver` holds the same 1 in each), and
     `enemy-press` completions fell from 257 to 249 (all eight in `range=0.5` scenes), failing §13.8's row. The build
     keeps P11's measured scope; whether melee packing rings should seal too is left to the orchestrator.
  3. The rule also runs on the inner ring of a melee pursuer under a target of another collision class; no development
     scene has such a pocket.
  4. Test 7 is the cache proof of `D-H7h`'s verdicts on the seed-655 front with a 12-pursuer queue (checksums equal
     with the ring cache on and off; the cached run records the sealed verdict). Test 8 pins `Solver`'s checksum of
     test 2's hand-built scene, recorded on `863cfd02` before the rule existed.
- **Orchestrator ruling (2026-12-01), recorded.** `enemy-press`'s T1 row is judged against `WP15b`'s 95 % interval
  [0.19, 0.33], as §13.8 reads it, not against W's single figure.
- **Acceptance (§13.8), development seeds only** (table in evidence §10.10). Met: `deep-queue` `fo_move_max` 0.145
  (849; seed 655: 0.063), in slot 3,658, give-ups 0, T1 0.00 / 0.00 (reversals 2 → 0), known answers 72.4 %,
  stuck-with-room 121,597 raw in 37 scenes, all M3 (4,390) or M3b (117,207), none of another class; `corridor`
  byte-identical to `WP15b`; no scene completes nobody; 11 other families and the mirror byte-identical to `WP15b`
  (`surround-moving` included); `enemy-press` completions 257, answers 51.3 %, give-ups 3,150 (≤ H's 3,500), T1 0.25
  inside [0.19, 0.33] and holding, `fo_move_max` 0.940 (= W); the only harness verdict that changes is `deep-queue`
  T7, from fails to holds. Matrix (1,464 runs) and both clashes byte-identical to `WP15b`, misses of record 0;
  `Solver` byte-identical (CS). C-0 lowest 59.0 ticks/s (the casters row). Goldens unchanged on the four builds.
- **Below W's in slot (`deep-queue`).** 23 scenes lose an attacker (532 and 929 two), two gain one (399, 719): net
  −23. In 22 of the 23, W held more than the scene's known answer, the extra one being the corner slot W's pursuers
  reached by pressing a settled attacker aside; 515, 532 and 929 now hold fewer than their answer where `Solver` holds
  more. Each is listed with its class in evidence §10.10.
- **Stop rules.** S-H11 not fired (every `deep-queue` scene ≤ 0.190, in slot 3,658 ≥ 3,424, `corridor` 1,597 ≥
  1,571), so Q0161 stays unfiled; S-H12 nothing moved; S-H13 not fired (no stuck scene outside M3/M3b); S-H2 and S-H7
  hold.
- **Records.** `DESIGN.md` §4: B-268 fixed; B-266 fixed (its last row, `deep-queue` `fo_move_max`, is met); B-269
  stays open for `WP20`; the M3/M3b deviation restated with `WP15c`'s figures.

### 13.13 As built: `WP20` items 1–3 (2026-12-01, verification agent)

- **Tree.** `a10ba577` (code identical to `WP15c` `ab64f8c2`); `origin/main` still `70a669e9`, so no merge and no
  schema bump. No code changed. Figures: evidence §10.11; scratch `~/scratch/horizon-fix/wp20/`.
- **Orchestrator decisions, recorded.**
  1. §13.12 decision 2 is accepted: only a settled friend's own disc shadow seals a pocket; melee packing chords do not.
  2. §11.6 `WP17` item 5 (`engaged_ally_assist_goal`) is kept as a recorded deviation that allows more, as `WP17`
     recorded (`DESIGN.md` §4).
- **Stage A: every item passes.**
  - CS = S on the 1,464 matrix rows (expectation flags aside) and both clashes.
  - The H build is byte-identical to `WP15c`'s on the harness, the matrix and the clashes.
  - T1 holds in every family; the harness verdicts are unchanged.
  - H-S1 / H-S2 / H-S3, H-3 (0 of 14,000), H-7 (1,000 / 1,000), T9, F-1′/F-2′, battles 31 and 38a/38b: all pass.
  - The `WP14`, `WP15b`, `WP15c` and `WP16` rows hold, and `WP18`'s four guards pass.
  - Misses of record: 0.
  - C-0 by direct callgrind projection: lowest 67.7 ticks/s, on `showcase_canyon`.
- **B-269 traced** (evidence §10.11). Fleeing unarmed defenders are herded onto the map edge. A defender walking along
  the edge column is carried by Phase 5's committed walk into an idle friend that the edge, a friend and an enemy box
  in. The relaxation gives that friend 98–100 % of the separation, and the friend cannot move. It is never flagged
  held, so A-2 never returns the share to the walker. The overlap reaches 0.94 and is released in one 0.95 jump when
  the friend flees.
  - Fix direction, for a plan: bound the committed walk against an idle friend that cannot yield, or judge "held" on
    the yielder's applied displacement.
  - B-269 stays open; no code changed.
- **Stage B and Stage C, played once each: S-H6 fires.** Three harness rows contradict a development direction:
  - `stutter` H-7: 999 and 998 of 1,000, all at `a=6; r=0.375; R=4; v=0.1875; m=8`, lag 3, short 1; `Solver` 1,000
    in both;
  - `deep-queue` `fo_move_max` in Stage B: 0.194 against `Solver`'s 0.190 and §13.8's bar, so T7 fails;
  - `corner` in Stage C: 2 give-ups and 2 deadlocks in one scene, so T4 fails.

  Battles 31 (B 11/13, C 12/12) and 33 (B 5/16/3, C 10/11/3) cross the majority in the development direction. The
  behaviour checks show no stall or turn-back; the zealots, and the stalkers, engage more. `enemy-press` completions
  in Stage C (156) fall below `Solver`'s 95 % interval [171, 424]; the family has no bar. Every other row agrees with
  development, including all B-241 meters and the showcase flip. Per S-H6 the branch does not merge until the
  orchestrator decides. Under §11.7, the held-out scenes are not traced.
- **Goldens:** unchanged on the four builds; `wasm32-unknown-unknown` check green.

## 14. Amendment 10 (orchestrator, 2026-12-01) — `WP20`'s Held-Out Contradictions Reproduced on Development Seeds: Four Mechanisms, B-269, and the Fix Round `WP21`

- **Date:** 2026-12-01. **Author:** a planning agent for the orchestrator (charter §6, full plan level: the change
  moves harness scenes, matrix battles and goldens). **Branch:** `horizon-fix` `7037d534` (code identical to `WP15c`
  `ab64f8c2`).
- **Scratch (never committed):** detached worktrees `.claude/worktrees/horizon-wp21p` (instrumented prototype, every
  rule behind a switch `HZ_P`) and `.claude/worktrees/horizon-wp21c` (the same rules always on, no instrumentation, for
  the cost runs), both removed after this amendment; everything else under `~/scratch/horizon-fix/wp21/`:
  `proto.diff` (instrumentation, tracers `wp21_trace.rs`, `wp21_filter.rs`, `b269_trace.rs`, and every switch),
  `proto-clean.diff` (the four rules as measured for cost), `out/dev/<arm>/` (harness, matrix, clashes), `out/XD/<arm>/`
  and `out/XDc/` (extended development runs), `c0/` (callgrind), `agg-P4.txt` (the harness's own verdicts), `cmp.py`,
  `fam.py`, `h7.py`, traces `st-*.txt`, `dq2909.txt`, `c3232.txt`, `b269-824.err`.
- **Seeds.** Development (harness 1–1,000, the matrix's 24, clashes 1–4 and 7) and the extended development set XD of
  §14.2. HZ-A and HZ-H (`WP20`'s Stage B and C) were **not traced or replayed**; only their published rows (§13.13) are
  quoted. HF, HE, HC, HA–HD, Amendment 6's sets and 500,001–500,016 were not touched.
- **Arms.** S = `main`'s `Solver` (`wp20/out/A/S`); H = `WP15c` (`wp20/out/A/H`; the scratch build with every switch
  off, B0, is byte-identical to it on the harness XD `stutter` sample, the 1,464 matrix runs and both clashes);
  prototype arms are H plus the switches named.

### 14.1 The owner's answer to Q0162 (binding)

The owner answered Q0162 with **(a), fix first**, and wrote: *"please be careful not to over fit the test set, but
genuinely improve the algorithm"*. This amendment takes that as binding on `WP21` and on every later fix of this plan:

1. **Mechanism, not scenes.** Every rule is derived from a traced mechanism and justified by general geometry or
   StarCraft II behaviour; for each rule §14.3–§14.7 state *why it is right in general*, independent of the scene
   that exposed it. A rule that only patches one parameter set (for example `a=6; r=0.375; R=4; v=0.1875; m=8`) is
   not acceptable; a rule that removes a defect class is preferred.
2. **No constant chosen to pass a figure.** No constant is added or retuned in `WP21`. Where a rule needs a
   threshold it reuses an existing one whose meaning already fits (named in the rule), and says so.
3. **Broad improvement, not only the reproduced cases.** Acceptance (§14.11) requires every family on the full
   development set and the extended development set XD to improve or not worsen, with the harness's own verdicts,
   and lists every scene that moves; the reproduced scenes are a necessary row, never a sufficient one.
4. **Rejected prototypes are recorded** with their figures (§14.9), so a rule that happened to fix a scene but
   worsened a family is visible.

The orchestrator records the answer on `main` (Q0162 moves to `closed/` with the owner's line).

### 14.2 The extended development set XD (registered here, used for design and tracing)

Held-out scenes may not be traced, so each held-out row is reproduced on fresh development seeds of the same
families. **XD = harness seeds 7,000,001–7,100,000**, every family; checked unused with `git grep` over `docs/` of
every local and remote branch head (185 refs, `origin/main` `6ac34d42`, `horizon-fix` `7037d534`, all open branches):
no number in 7,000,001–7,100,000 appears. XD is development: it may be traced and replayed, and it is never used as
an acceptance or held-out set.

- **Runs made.** `stutter`, `deep-queue`, `corner` and `enemy-press` on 7,000,001–7,010,000 (10,000 scenes, S and H);
  `corner` scenes with `w=3; r=1` among 7,010,001–7,100,000 (3,358 scenes, `wp21_filter`, S and H).
- **Why the rows hid from development.** Harness scenes are pure functions of their parameter draw (the seed also
  seeds the world's `ChaCha8Rng`). Three of the four rows are rare layouts: the `stutter` failure needs one of 3,024
  equally likely parameter sets, which the 1,000 development seeds do not contain and each held-out set happened to
  (B once, C twice); the `deep-queue` and `corner` rows likewise sit in one layout each (§14.4, §14.5). XD contains
  each.

### 14.3 Row 1 — `stutter` H-7 (B-270, rule `D-H7i`)

**Reproduced.** XD `stutter` 10,000 scenes: H fails H-7 in 2 (7,003,623 and 7,007,149, both `a=6; r=0.375; R=4;
v=0.1875; m=8`, lag 3, short 1, as Stage B/C), S in 0. The layout occurs twice in XD and fails both times.

**Trace (XD 7,003,623, fourth move-back, cue at tick 190).** Six attackers stand in band of the pillar, each touching
its neighbours after three cycles. On tick 191 all six receive the `Move` back. Unit 17 at (29.434, 25.237) touches
unit 11 at (29.162, 24.538) (gap 0.000, bearing 248.7°) and unit 14 at (29.689, 25.945) (gap 0.003, bearing 70.2°);
its goal lies due west (180°).
- The tick-start obstacle snapshot (`obstacle_of`) still marks 11 and 14 `anchored`: `engaged` →
  `is_anchored_in_combat` reads them as fighting. Their order is already `Move`, so only the weapon-phase clause can
  hold — they are still in a weapon phase (wind-up, backswing or turning).
- Steering therefore treats both as unpushable friends holding ground (`cast_unpushable_body_shadow`). Touching, each
  casts a half-plane (`HORIZON_BODY_MAX_HALF`). The two half-planes leave one sliver, about −20.6° (east-south-east),
  160° off the goal and inside `HORIZON_MAX_TURN`.
- With no previous heading on a fresh order, unit 17 steps (+0.1195, −0.0453), *toward the target*.
- On tick 192 the continuity settle (a reversal beyond `HORIZON_REVERSE_SETTLE_ANGLE`) stands it still; from tick 193
  it walks at full speed (`st-H-190.txt`).
- Result: lag 3, and 1.006 travelled against the meter's 0.9 · 0.1875 · 7 = 1.181.
- Units 11 and 14 themselves walk at once: each treats the other five the same way, but nothing closes its own way
  west.
- `Solver` has no horizon shadow, so it walks.

**Mechanism M5 (defect class).** On the tick a friend receives a new non-attack order, steering still reads it as
anchored in combat, so walkers treat friends that are about to walk away with them as immovable walls. Any group order
given mid-fight — stutter-step, retreat, regroup, a move-back of a firing line — meets it on its first tick. The
`stutter` layout is only the case where two such walls close every forward bearing. The snapshot already knows the
fresh order: `cast_moving_ally_shadow` zeroes a fresh-ordered friend's tick-start velocity (`fresh_command_ids`), but
`anchored` was left as it was.

**Rule `D-H7i` — a fresh non-attack order releases the anchor.** In the tick-start obstacle snapshot under
`Horizon`, a unit in `fresh_command_ids` (its non-queued order replaced by a player command this tick) whose front
order is not `AttackTarget` or `AttackMove` is not `anchored` through `engaged`. `cannot_be_pushed` (Hold Position,
immobile, unpushable) still anchors. The contact solver's own party (`engaged` in the solve) is unchanged.
- *Why it is right in general.* In StarCraft II a move order interrupts the attack at once: stutter-stepping exists
  because a moving order cancels the backswing and the unit walks on the next game tick. A unit walking away is not a
  fighter holding ground. The snapshot describes the order in force this tick, as the velocity rule beside it already
  does.
- *Owner rules.* Hold Position is unaffected (it anchors through `cannot_be_pushed`). Allies still nudge an
  *attacking* unit only within its band, since an attack order keeps the anchor. Enemies are untouched.
- *Constants.* None.

**Prototype `st1`.**
- XD `stutter`: 0 of 10,000 fail (H 2).
- Development: H-7 1,000 / 1,000; 920 scenes move (all through the first tick of each move-back); in band 3,436 →
  3,451; T1 M1 49.77 → 49.24 (the family's T1 "fails" on both arms' own figures, as in every stage; S 50.07).
- No other harness family, matrix battle or clash moves under `st1` alone.

### 14.4 Row 2 — `deep-queue` `fo_move_max` (B-271, rule `D-H7j`)

**Reproduced.** XD `deep-queue` 10,000 scenes:

| Arm | max `fo_move_max` | scenes > 0.190 | scenes > 0.145 | per-1,000 block maxima |
|---|---:|---:|---:|---|
| S | 0.19038 | 2 (`w=5; ranks=12; files=3; R=0.25`) | 31 | 0.144–0.190 |
| H | 0.19420 | 2 (7,002,909 and 7,003,257: `w=6; ranks=12; files=6; R=0.25; r=0.375; v=0.125`, the layout of Stage B's 600,126) | 9 | 0.109–0.194 |

`Solver`'s own worst is 0.19038 on development, Stage B, Stage C and XD alike, so the bar "≤ 0.190" is `Solver`'s
worst scene. H's tail is thinner than S's (9 against 31 scenes above 0.145), but one layout exceeds S's worst by 0.004.

**Trace (XD 7,002,909, `dq2909.txt`).** 72 attackers, corridor `5 ≤ y ≤ 11`, pillar (53, 8), ring radius 3.625.
- From tick 60, 64 of the 65 queued pursuers are aimed `Gap` at two points of the ring's reachable north corner
  pocket, (50.436, 10.534) and (50.479, 10.577). This is the shared-slot convergence of §13.2.1. The pocket is
  reachable, so `D-H7h` rightly offers it.
- The column compresses against the in-band front (units 4 and 5) and the north wall. Pair 17–23 reaches 0.194 at
  tick 77, with neighbours at −0.05 to −0.10 gap on all sides.
- **The relaxation is cut short.** Every tick from 61 to 80 the horizon pass stops after 22 iterations
  (`SOLVER_HORIZON_TERRAIN_PINCH_ITERATIONS`). The crowd has 73 bodies (≥ 64) and at least four are held by walls, so
  `should_continue_crowd_extension` applies the pinch cap.
- At the cap the friends' summed excess is still falling by more than the pinch test's 1/64 per iteration (flat count
  0). The residue is carried into the next tick: the summed excess grows from 4.3 × 10⁸ to 5.5 × 10⁹ raw (0.1 → 1.3
  world units) over ticks 61–71.
- With the cap lifted the pass converges in 3–16 iterations a tick and the scene's worst is 0.113.

**Mechanism M6 (defect class).** In any crowd of 64 or more bodies touching terrain, the horizon pass stops at a
fixed iteration count even while it is still converging, so pressure from a column of walkers accumulates over ticks
instead of being relaxed. The catalog (`movement_rules.ron`, `crowd_iterations`) documents the contract as
"the solver keeps iterating while a friend pair overlaps by more than `moving_overlap_permille` and the friends'
summed excess over it still falls". The hard pinch cap breaks that contract. It was added for cost (Amendment 6), and
the 1/64 plateau test beside it is what recognises a pinch the terrain genuinely holds.

**Rule `D-H7j` — the pinched crowd keeps the catalog's crowd contract.** Past `SOLVER_HORIZON_TERRAIN_PINCH_ITERATIONS`
in a terrain-pinched crowd, the pass continues while (i) the summed excess still falls by the existing 1/64 test, and
(ii) some friend pair with at least one moving body overlaps by more than the catalog's `moving_overlap_permille` of
its radius sum (pairs in which both bodies hold are not counted). The pass stops at the existing ceiling
(`SOLVER_HORIZON_CROWD_ITERATIONS`) as before.
- *Why it is right in general.* It enforces the catalog's stated tolerance where the crowd is still converging, and
  leaves the plateau test to stop pinches the terrain holds. The pass's own convergence decides, not the scene.
- *Constants.* None added; the cap stays as the point after which the pass must justify continuing.

**Prototypes.**
- `pc` (cap removed; plateau test only): 7,002,909 0.194 → 0.113.
- `pcu` (this rule): 0.112.
- `bk` (bound Phase 5's committed walk against a blocked, non-idle friend, as E-2 bounds enemies) was **rejected**:
  0.194 → 0.235, because the bounded walkers are flagged held and A-2 moves their share onto the column.
- Development under `pcu` (arm P4): `deep-queue` `fo_move_max` 0.145 → 0.135; four scenes move; stuck-with-room
  121,597 → 122,077; in slot, give-ups, T1 and known answers unchanged.
- No matrix battle or clash moves under `pcu` alone.

**Cost: `D-H7j` fails C-0 as prototyped.** Callgrind (§10.11's projection) of the clean build of all four rules
(`proto-clean.diff`, arm P5):

| Row | I(H) M/tick | I(P5) M/tick | P5/H | P(H) | P(P5) |
|---|---:|---:|---:|---:|---:|
| `64x64, 0` | 2.100 | 2.100 | 1.000 | 2693.5 | 2693.5 |
| `64x64, 100` | 9.047 | 9.133 | 1.010 | 625.3 | 619.4 |
| `64x64, 400` | 84.015 | 77.236 | 0.919 | 69.5 | 75.6 |
| `128x128, 400` | 38.259 | 38.267 | 1.000 | 168.3 | 168.2 |
| `256x256, 0` | 33.360 | 33.360 | 1.000 | 169.6 | 169.6 |
| `showcase_canyon, 400` | 97.568 | 121.888 | 1.249 | 67.7 | **54.2** |
| `67 casters, 400` | 58.945 | 56.425 | 0.957 | 96.0 | 100.3 |
| `hangar, 200` | 16.822 | 17.688 | 1.051 | 344.3 | 327.5 |
| `spawner, 200` | 17.964 | 18.222 | 1.014 | 314.9 | 310.4 |
| `razed, 100` | 16.043 | 15.973 | 0.996 | 352.6 | 354.2 |
| `salvo, 80+160` | 19.868 | 19.742 | 0.994 | 284.7 | 286.5 |

- **Attribution.** The other three rules cost nothing on the canyon row (`D-H7j` off: 97.41 M/tick, 67.8 ticks/s).
- **Why it costs.** The canyon's 400-unit march always holds a moving friend pair beyond 5 % (the B-219 residue F-2′
  measures), so (ii) never ends the extension there. `pc` and a variant that also excludes engaged pairs cost the
  same (39.3–39.7 G instructions at tick 300 against 32.4 G).
- **So `WP21` builds `D-H7j` behind an exact speed-up, or not at all** (S-H15, §14.12). The speed-up must change no
  result: for example, in the extension iterations, visit only pairs whose bodies moved in the previous iteration, or
  their neighbours. Every other pair's contribution is already cached and unchanged (K-1), so it can be summed once.
  The speed-up is proved bit-identical by a cached/uncached test, as `D-H7h`'s was.

### 14.5 Row 3 — `corner` give-ups (B-272, rule `D-H7k`)

**Reproduced.** XD `corner` 10,000 scenes: H 0 give-ups, S 30 (13 scenes, all `w=3; r=1`). The held-out failure was
`w=3; r=1; n=14`. Among the 3,358 `w=3; r=1` scenes of XD 7,010,001–7,100,000:
- H gives up twice, in two scenes (7,010,061 `n=22`; 7,013,232 `n=12`), each with one deadlock;
- S gives up 264 times in 112 scenes.

**Trace (XD 7,013,232, `c3232.txt`).** A wall at x = 24 with an opening of 2.5 between geyser lobes, about
22.25 ≤ y ≤ 24.75. The walkers have radius 1, so one passes at a time.
- From tick 250 four walkers jam at the mouth:
  - unit 1 at (23.00, 23.42) steers north-east toward its funnel waypoint, into unit 8 at (23.23, 25.40);
  - unit 8 steers south into unit 1 and is held by the geyser lobe (`held_by_terrain`);
  - units 5 (21.61, 22.01) and 4 (21.41, 24.60) press from behind.
- Each tick the committed walks re-insert the same pressure and the relaxation cancels it. The steps are about 0.003
  a tick.
- Unit 5 gives up at tick 463 (`NoProgress`). The pressure goes, and unit 1 passes at tick 484, unit 8 at 497 and
  unit 4 at 512.

**Mechanism M7 (defect class).** A walker on a non-pursuit order casts no steering shadow for a friend that has
stopped. `cast_moving_ally_shadow` hands slow friends to `emit_slow_pursuit_shadow`, which emits only for pursuits. So
two blocked walkers each steer straight into the other, forever: a head-on doorway lock. Only a give-up from behind
releases it. The class is any jam where blocked walkers face each other (doorways, chokes, crossing flows), not the
`w=3; r=1` layout. That layout is where the 2.5 opening admits one radius-1 body at a time.

**Rule `D-H7k` — a blocked walker steers round a stopped friend it touches.** A non-pursuit walker gets the
slow-peer shadow that pursuers already cast (`emit_slow_pursuit_shadow`'s geometry and its existing constants), for a
friend that it touches (within the padded radius sum) and that is slower than `HORIZON_MOVING_PEER_SPEED_FRAC` of the
walker's top speed. Two conditions: the walker's order is continuing, and the walker itself achieved no more than that
same fraction last tick.
- *Why it is right in general.* In StarCraft II a unit that cannot advance paths round a stationary friend; it pushes
  only idle friends, and a friend that is itself blocked is not idle. A blocked walker pressing into a blocked friend
  makes no progress by construction, while a turn along the friend's tangent can. The walker must be blocked itself
  before the shadow applies, so free-flowing walkers keep their pass-through behaviour (moving friends push each
  other, D-β).
- *Constants.* None; `HORIZON_MOVING_PEER_SPEED_FRAC` is the horizon's own "actively moving" threshold.

**Prototypes.**
- `dj` (the shadow for every non-pursuit walker, blocked or not): fixes both XD scenes but is **rejected**. `cross`
  give-ups rise 22 → 29, `enemy-press` reversals 3,702 → 4,604 and `lanes` moves in 993 scenes, so walkers that were
  flowing now deflect.
- `dj2` (this rule) fixes both XD scenes (7,013,232: 12 of 12 complete, 0 give-ups; 7,010,061: 22 of 22). On
  development, alone:

  | Family | Give-ups H → `dj2` | Change |
  |---|---|---|
  | `gap` | 7 → 6 | |
  | `cross` | 22 → 21 | |
  | `hold-line` | 100 → 88 | `fo_move_max` 0.185 → 0.103 |
  | `lanes` | 4 → 2 | |
  | `corner` | 0 → 0 | |
  | `hallway` | unchanged | |
  | `enemy-press` | — | completions 257 → 291 |

  T1 holds in every family.
- `dj2` is the only one of the four rules that moves the matrix: 86 of 1,464 runs in ten battles (21, 26–31, 33–35).
  - No winner count changes but battle 33's (H 15/8/1 → 16/7/1, toward S).
  - B-192 holds (28: 24/24), 26 stays 24/24, H-S1 432 = S, H-S2 0, H-S3 62.3 → 62.8, misses of record 0.
  - Both clashes move.

### 14.6 Row 4 — `enemy-press` completions (noise verdict; B-273 registered for a trace)

**Measured on XD** (10,000 scenes each):

| Arm | Completions | Per-1,000 blocks | 1,000-scene bootstrap 95 % (99 %) | Idle-stance share |
|---|---:|---|---|---|
| S | 3,421 | 267–430 | [222, 476] ([187, 518]) | 3,047 |
| H | 2,352 | 174–295 | [145, 344] ([124, 387]) | 1,849 |

Development 257, Stage B 301 and Stage C 156 all lie inside H's own 95 % range.

**Verdict: the Stage C row is noise.** Completions are concentrated in a few hundred scenes per 10,000, so one
1,000-scene set swings by ±80. Stage C's 156 is H's own spread, not a contradiction of a development *mechanism*.
"H inside S's interval" held on development by chance: H's mean per 1,000 (235) lies near the bottom of S's range.

**What is not noise.** H completes about 31 % fewer `enemy-press` walkers than S on XD, almost all in idle-stance
scenes. Under S, the scenes that complete move the enemy line by contact much more (enemy-moved unit-ticks 612.6 per
completing idle scene against 344.3 under H). The owner's rule forbids that ("enemies never push"; H-S3 0.07 against
24.75 shoves per scene). The difference is consistent with that rule, but it is not traced: whether H's walkers also
stall where an SC2 unit would path round an idle enemy is open.
- It is registered as **B-273 (open, to trace)**.
- `WP21` does not fix it (no mechanism located).
- The family has no completion bar. §14.11 judges it against H's own XD interval and against S's direction
  separately.

### 14.7 B-269 — the boxed idle friend (rule `D-H7l`)

**Traced again (development seed 311, `b269-824.err`, tick 825).** Defender 3 walks north along the map's east edge
into idle defender 6, which is boxed in by the edge, defender 5 and enemy 37.
- The relaxation gives 6 98 % of the separation. Its step (0.12, 0.08) is slid by the terrain to (47.5, 28.25), a
  move of more than half its length, so `refused_by_terrain` is false.
- `move_body` then rejects the slid position because it closes too far on enemy 37 (`closes_too_far` against E-2's
  limits). The body stays at its start, and nothing marks it held: the match arm `Some(next) if !admitted(next) => {}`
  drops the step silently.
- A-2's 0/100 transfer therefore never returns the share to 3. Every iteration repeats it, and the overlap grows
  0.21 → 0.94 over ticks 823–832.

**Mechanism M8 (defect class).** "Held" is judged on the terrain probe's answer, not on where the body ended up. A
step refused by the enemy limit or by the band check (`band_admits`) leaves a body exactly where it was, and
unflagged. Its partner keeps pushing into a body that cannot move: any yielder boxed by an enemy or by its weapon band
meets this, not only fleeing defenders on a map edge.

**Rule `D-H7l` — held is judged by the applied displacement.** In `move_body`, `held_by_terrain` is set from
`refused_by_terrain(from, attempted, position actually taken)`. This is the same half-step test, applied after
admission instead of before.
- *Why it is right in general.* A-2's purpose is that a body that cannot move does not take the separation. Whether
  terrain, an enemy limit or a weapon band stopped it is immaterial. The owner's rules are kept: an attacker held at
  its band edge now hands the push back to the ally, so allies still move it only within its band, and Hold Position
  bodies never move.
- *Constants.* None.

**Prototype `b1`.**
- Seed 311: 0.940 → 0.251; 632: 0.502 → 0.040; 929: 0.497 → 0.189; 372: 0.476 → 0.049.
- Development under P4: `enemy-press` `fo_move_max` 0.940 → 0.457, scenes above 0.3 13 → 3, give-ups
  3,150 → 3,098.
- No other harness family, matrix battle or clash moves under `b1` alone.
- `bk` (§14.4) also fixes 311 (0.040) but is rejected there.

### 14.8 Battles 31 and 33: minor deviations (no broken behaviour)

`WP20`'s behaviour checks found no stall, give-up rise or reversal under H: zealots engage more (741 → 1,300
unit-ticks in B), stalkers more, marauders and marines less, and there are no time-outs in 31. This amendment's traces
found nothing broken in either battle. The four rules move 31 in 17 development runs and 33 in 3, all through
`D-H7k`; the winner counts stay 16/8 and become 16/7/1. Under charter §8 (movement beats close-matchup winners) both
flips are recorded as **minor deviations** in `DESIGN.md` §4:
- battle 31's blue majority falls (S 20/4 → H 16/8 on development, 11/13 and 12/12 held out);
- battle 33's zealots win some fights (S 24/0 → H 15–16/7–8 on development, 5/16/3 and 10/11/3 held out).

Neither has a claim that `WP21` must restore; the matrix expectations stay as recorded.

### 14.9 Prototype summary (development seeds 1–1,000; arm P4 = `D-H7i` + `D-H7j` + `D-H7k` + `D-H7l`)

| Family | H give-ups | P4 give-ups | H `fo_move_max` | P4 `fo_move_max` | H T1 M1 | P4 T1 M1 | Scenes moved | Other |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `gap` | 7 | 6 | 0.107 | 0.106 | 0.55 | 0.53 | 432 | |
| `arc` | 0 | 0 | 0.040 | 0.040 | 0.00 | 0.00 | 0 | |
| `cross` | 22 | 21 | 0.057 | 0.057 | 0.16 | 0.17 | 258 | |
| `corridor` | 4 | 4 | 0.029 | 0.029 | 0.00 | 0.00 | 0 | |
| `corner` | 0 | 0 | 0.102 | 0.102 | 0.26 | 0.26 | 444 | |
| `hold-line` | 100 | 88 | 0.185 | 0.103 | 0.15 | 0.16 | 217 | T7 fails → holds |
| `enemy-press` | 3,150 | 3,098 | 0.940 | 0.457 | 0.25 | 0.25 | 456 | completions 257 → 291, answers 51.3 % → 51.2 % |
| `deep-queue` | 0 | 0 | 0.145 | 0.135 | 0.00 | 0.00 | 4 | in slot 3,658 = |
| `wedge`, `hallway`, `surround-moving` | = | = | = | = | = | = | 0 | byte-identical |
| `stutter` | 0 | 0 | 0.035 | 0.037 | 49.77 | 49.24 | 920 | H-7 1,000 / 1,000 |
| `lanes` | 4 | 2 | 0.093 | 0.079 | 0.89 | 0.87 | 807 | answers 99.7 % → 99.8 % |

- **Verdicts.** The harness's own verdicts (`--aggregate`, `agg-P4.txt`) change in one place only: `hold-line` T7
  fails → holds. No T or K verdict goes from holds to fails.
- **Matrix and clashes.** 86 runs move, all through `D-H7k` (the per-switch matrices `M-st1`, `M-b1`, `M-pcu` are
  byte-identical to H); both clashes move. The prototype's broad effect is an improvement or no change in every
  family on every measured row but four small ones:
  - `cross` T1 0.16 → 0.17;
  - `hold-line` T1 0.15 → 0.16;
  - `stutter` `fo_move_max` 0.035 → 0.037;
  - `enemy-press` answers 513 → 512.

  Each is inside H's interval and named in §14.11.
- **Rejected:** `dj` (§14.5), `bk` (§14.4), `pc` (same as `pcu`, without the catalog contract's pair condition).
- **XD under P4** (`out/XD/P4`): `stutter` H-7 10,000 / 10,000 (H 9,998). The `deep-queue`, `corner` and
  `enemy-press` XD runs of P4 were still running when this amendment was committed; `WP21` repeats all four on the
  built tree and reports them as §14.11 rows.

### 14.10 `WP21` — the fix round (M)

Built by one implementation agent on `horizon-fix` (charter §6 stage 2), after `origin/main` is merged if it moved (a
schema bump takes the next number).

1. **`D-H7i`** (§14.3) in `obstacle_of` (`movement/locomotion.rs`), `Horizon` only; doc comment citing M5 and SC2's
   move-cancels-attack.
2. **`D-H7l`** (§14.7) in `move_body` (`movement/solver/horizon_primitives.rs`).
3. **`D-H7k`** (§14.5) in `emit_slow_pursuit_shadow`'s gate (`movement/horizon.rs`).
4. **`D-H7j`** (§14.4) in `should_continue_crowd_extension` plus a per-pair flag set where the pair's excess is built
   (`movement/solver/horizon_pass.rs`), **with an exact speed-up** that brings `showcase_canyon` back to ≥ 55 projected,
   proved bit-identical. If no exact speed-up reaches 55, `D-H7j` is not committed and S-H15 applies.
5. **Tests, red first on `7037d534`:**
   1. `a_fresh_move_order_releases_the_anchor_of_a_firing_friend`: two touching in-band attackers flank a third
      (the 7,003,623 geometry built directly); all three get one `Move`; the middle one's first step points within
      90° of its goal (red: 160° off).
   2. `a_fresh_attack_order_keeps_the_anchor`: the same scene with an `AttackTarget` re-issue; the flanking units
      still shadow as anchored (green before and after).
   3. `hold_position_anchors_through_a_fresh_command`: a Hold Position friend given a fresh hold still casts its hard
      shadow (green before and after).
   4. `a_doorway_lock_of_two_blocked_walkers_resolves`: the 7,013,232 opening, two radius-1 walkers meeting at the
      mouth and two pressing behind; all four pass without a give-up within the harness bound (red: give-up at
      tick 463).
   5. `a_free_flowing_walker_still_passes_through_a_moving_friend`: two walkers in a crossing flow at speed; no
      shadow is cast (green before and after; guards `dj`'s failure).
   6. `a_step_refused_by_an_enemy_limit_marks_the_body_held`: an idle friend boxed by an edge and an enemy, a walker
      pressing into it; A-2 returns the share and the overlap stays within the moving tolerance (red: 0.94 class).
   7. `a_pinched_crowd_relaxes_while_it_converges`: a 73-body column against a wall with a pair beyond 5 %; the pass
      continues past 22 iterations while the excess falls (red), and stops at the plateau when the wall holds it
      (green before and after).
   8. `the_extension_speed_up_is_bit_identical`: checksums with and without the speed-up on the `showcase_canyon` and
      `deep-queue` worlds.
   9. `solver_is_unaffected_by_wp21`: `Solver` byte-identical on a scene of each rule (S-H7).
6. **Records.** `DESIGN.md` §4: B-270, B-271, B-272 fixed with figures (or B-271 open under S-H15), B-269 fixed,
   B-273 open; the two minor deviations of §14.8. Evidence §10.12 updated with the built figures. Plan §14 "as built".

### 14.11 Acceptance (registered now, before the build; development and XD only)

Every row is read on the built tree. "Not worse" means the harness's own verdict does not go from holds to fails
*and* the point figure is inside H's 95 % interval where the harness gives one.

**A. The reproduced rows (necessary, not sufficient):**
- **`stutter` H-7:** 1,000 / 1,000 on development and 10,000 / 10,000 on XD 7,000,001–7,010,000 (S 10,000).
- **`deep-queue`** `fo_move_max`: ≤ 0.19038 (`Solver`'s worst) in every development scene and every XD scene of
  7,000,001–7,010,000, and the number of XD scenes above 0.145 not above H's 9. If `D-H7j` is withheld under S-H15,
  this row is not met and Q0163 decides.
- **`corner`:** 0 give-ups and 0 deadlocks on development, on XD 7,000,001–7,010,000 and on the 3,358 `w=3; r=1`
  XD scenes (H 2; S 264).
- **B-269:** `enemy-press` development scenes above 0.3 not above P4's 3 (H 13), seeds 311, 632, 929 and 372 each
  ≤ 0.3.

**B. Broad improvement (the owner's condition):**
- **Harness, development 1–1,000, all 13 families and the mirror:** for every family, give-ups, deadlocks,
  completions, known answers, in slot and `fo_move_max` not worse than H; T1 M1 and M1-hi inside H's 95 % interval;
  no verdict from holds to fails. Every scene that moves is listed by family with the rule that moved it (per-switch
  runs as §14.9).
- **Harness, XD 7,000,001–7,010,000, `stutter`, `deep-queue`, `corner`, `enemy-press`:** the same rows against H's
  XD run. For `enemy-press`, completions are judged against H's XD figure (2,352), not S's (B-273).
- **H-3 permutation:** 0 non-identical scenes of 14,000 (`--permute 7`).
- **Every Stage A row of `WP20` and every `WP14`–`WP15c` row** (§11.6, §12.4, §13.8) still passes. That includes:
  CS = S (S-H7), H-S1 / H-S2 / H-S3, T9, F-1′/F-2′, battles 31 and 38a/38b, the `WP14` battle-27 floors and switch
  caps, B-192 (28 24/24), 26 24/24, misses of record 0, and `WP18`'s four guards.
- **Matrix and clashes:** every battle that moves is traced to `D-H7k` or another `WP21` rule by a per-switch run
  (S-H16).
- **B-241 meters on the development showcases and crowd scenes:** not worse than `WP20`'s development column
  (§10.11).
- **C-0:** callgrind on all 11 rows ≥ 55 TPS projected.
- **Goldens:** re-recorded once and proved on the four builds; the first differing checkpoint of each is traced to a
  `WP21` rule.

### 14.12 Stop rules (fixed in advance)

- **S-H14.** If a rule misses its row in §14.11 A, or worsens a family in §14.11 B, that rule is reverted and its bug
  stays open. No constant is tuned and no variant is fitted to the failing scene; a variant must come with a new
  traced mechanism in an orchestrator amendment (one allowed per rule).
- **S-H15.** If `D-H7j` cannot be made ≥ 55 projected on every C-0 row by an exact speed-up, it is withheld. B-271
  stays open, and the orchestrator files Q0163 (§14.15) before the final check.
- **S-H16.** If a matrix battle or clash moves under a switch whose rule has no mechanism in that battle, the package
  stops and reports the trace.
- **S-H17.** If the final check (§14.13 step 3) contradicts a development direction, Horizon does not merge. The
  orchestrator files a question to the owner with the figures. There is no third fix round without the owner's answer,
  and the new held-out scenes are not traced.
- S-H2 (B-192) and S-H7 (`Solver` byte-identical) apply unchanged.

### 14.13 Order

1. **`WP21`** (§14.10), one building agent on `horizon-fix`.
2. **Stage A′:** `WP20` item 1 in full on the `WP21` tree, plus §14.11. The fourth review (§11.6 `WP20` item 4)
   follows on this tree.
3. **Final check:** HZ-B2 (acceptance) and HZ-C2 (held-out), §14.14, each **played once**, arms S and H, with no code
   or tuning between or after. Directions are the development directions of Stage A′. A contradiction is S-H17.
4. If step 3 agrees, Horizon merges as Q0159 (a) and Q0162 (a) provide.

### 14.14 Fresh seed sets (registered now, before any build)

Checked unused with `git grep` over `docs/` of every local and remote branch head on 2026-12-01 (185 refs,
`origin/main` `6ac34d42`, `horizon-fix` `7037d534`, `origin/unified-crowd-horizon` and every open branch):
- harness numbers 700,001–701,000 and 9,500,001–9,501,000: no occurrence;
- matrix ordinals: none beyond the 260th (HF's 237th–260th, `--seed 240..263`, is the last used);
- clash seeds 501–505 and 601–605: no occurrence;
- showcase and crowd seeds 3,001–3,064: no occurrence as seeds (used sets end at HF's 2,001–2,032 and HZ-H's
  1,097–1,136).

Matrix seeds are the tool's non-record seeds by ordinal; `--seed n` plays the (n − 3)th.

| Set | Harness (13 families + mirror) | Matrix (every battle) | Clashes (`pulse_bot`, `razor_mantis`) | Showcases (both scenarios), crowd scenes |
|---|---|---|---|---|
| **HZ-B2** (acceptance) | 700,001–701,000 | 261st–284th (`--seed 264` … `--seed 287`) | 501–505 | showcases 3,001–3,024; crowd 3,049–3,056 |
| **HZ-C2** (held-out) | 9,500,001–9,501,000 | 285th–308th (`--seed 288` … `--seed 311`) | 601–605 | showcases 3,025–3,048; crowd 3,057–3,064 |

- Each is played **once**, at §14.13 step 3 only. No scene of either is traced, replayed or used for design, ever.
- **Never played by this branch again:** HZ-A, HZ-H (`WP20`), and the sets §11.7 lists.
- XD (§14.2) is development and is never used as an acceptance set.

### 14.15 Q0163 (drafted, not filed; filed by the orchestrator only under S-H15)

> **Q0163: Horizon's fix for crowd overlap in deep queues costs 20 % on one throughput row. Accept the cost, or ship
> with the overlap bug open?**
> - **Blocking:** no. **Default until answered:** (b).
> - In crowds of 64 or more units touching walls, Horizon stops relaxing friend overlap after 22 iterations even while
>   it is still converging (B-271). In one rare `deep-queue` layout two walking friends then overlap by 19.4 % of
>   their radii, against 19.0 % for `Solver`'s worst scene. Relaxing until the crowd stops converging fixes it
>   (11.2 %), but costs the 400-unit `showcase_canyon` throughput row 25 % of its speed. That row falls from 67.7 to
>   54.2 ticks a second projected, below the plan's floor of 55; the charter requires 25.
> - (a) Accept the cost: lower the plan's C-0 floor for that row to 50 and ship the fix.
> - (b) Ship without the fix, B-271 open; the `deep-queue` bar is read as "no more scenes above 0.190 than
>   `Solver`" on a 10,000-scene development set (H 2, S 2), not as one set's worst scene.
> - (c) Something else.

### 14.16 Bugs registered (`DESIGN.md` §4)

- **B-270** — M5, `stutter` move-back lag (§14.3); fixed by `D-H7i` in `WP21`.
- **B-271** — M6, the pinch cap stops a still-converging relaxation (§14.4); fixed by `D-H7j` in `WP21` or open
  under S-H15.
- **B-272** — M7, head-on doorway lock of blocked walkers (§14.5); fixed by `D-H7k` in `WP21`.
- **B-273** — `enemy-press` completions about 31 % below `Solver` on XD, idle stance (§14.6); open, to trace.
- **B-269** — now located as M8 (§14.7); fixed by `D-H7l` in `WP21`.

### 14.17 As built: `WP21` (2026-12-01, implementation agent)

`origin/main` `196c5efa` (docs only) merged first (`bd532878`; `DESIGN.md` B-241 kept the branch's row with the Q0148
and Q0154 links moved to `closed/`). Rules built in the order of §14.13, each test red first on `bd532878` (code
identical to `7037d534`). Scratch: `~/scratch/horizon-fix/wp21b/`. Evidence §10.12 ("`WP21` as built").

| Rule | Commit | Verdict | Row (§14.11 A) |
|---|---|---|---|
| `D-H7i` (B-270) | `3ca4fbf1` | kept | `stutter` H-7: development 1,000 / 1,000; XD 10,000 / 10,000 (H 9,998) |
| `D-H7l` (B-269) | `b69a0236` | kept (see below) | seeds 311 / 632 / 929 / 372: 0.251 / 0.040 / 0.189 / 0.049; development scenes above 0.3: 4 (H 13; P4's bar 3) |
| `D-H7k` (B-272) | `79c91ea0` | **reverted** `8011ce64` (S-H14) | `corner` `w=3; r=1` XD: 3 give-ups in 2 scenes (7,052,186; 7,095,064) against H's 2 in 2 and the bar 0 |
| `D-H7j` (B-271) | `267d1f76` | kept | `deep-queue` `fo_move_max` worst: development 0.135 (H 0.145), XD 0.14687 (H 0.19420; bar 0.19038); XD scenes above 0.145: 1 (H 9) |

- **`D-H7i` as built.** `SimWorld::walks_off_this_tick` (`movement/locomotion.rs`), `Horizon` only. Correction to §14.3's
  trace: under both solver pipelines `engaged` is "in band of a live target" (its current target), not
  `is_anchored_in_combat`; the anchor came through the current target that a fresh `Move` does not yet clear. The rule
  and its reason are unchanged.
- **`D-H7l` as built.** `move_body` (`movement/solver/horizon_primitives.rs`) judges held after admission. Its §14.11 A
  row was registered against the four-rule prototype's 3 scenes above 0.3, a figure that counted `D-H7k`'s effect
  (P4: 146, 408, 874). With `D-H7k` reverted the built tree has 4 (59, 146, 472, 874; worst 0.529, H 0.940 in 13
  scenes), and the four traced seeds each meet the bar. The rule is kept because the miss comes from the revert of
  another rule, not from `D-H7l`; this is a judgement left to the orchestrator (reverting `b69a0236` restores H's 13).
- **`D-H7k` reverted (S-H14).** It completed both traced doorway scenes and moved the matrix exactly as §14.9 recorded
  (86 runs, ten battles, all its own), but the extended row failed: two other `w=3; r=1` scenes now give up. It also
  alone lengthened the development crowd scenes' longest held cutting walk leg (B-241 meter, 89 → 123; legs over 19
  457 → 438). No variant was fitted; B-272 stays open, and a variant needs a new traced mechanism (one amendment).
  With it reverted, the matrix (1,464 runs) and both clashes are byte-identical to H, so §14.8's two minor deviations
  stand as recorded and battle 33 stays 15/8/1.
- **`D-H7j` as built, with an exact speed-up.** `crowd_extension_continues` and `FLAG_UNTOLERATED`
  (`movement/solver/horizon_pass.rs`), as prototyped. The line-level callgrind of the prototype on `showcase_canyon`
  showed the added extension iterations spent most of their cost on uncached Verlet pairs that do not touch: each
  copied both `SolverBody`s and divided for the dead band before being rejected (9.2 M visits in 300 ticks, two thirds
  rejected). The speed-up rejects a pair beyond its radius sum from the positions and radii alone first; the dead band
  is never negative, so this rejects only pairs the full test rejects, with the same cache record. Proved by
  `the_early_pair_rejection_agrees_with_the_dead_band_test` (predicate) and `the_extension_speed_up_is_bit_identical`
  (four scenes' checksums recorded on the prototype before the speed-up); the canyon binary's world is unchanged by
  construction. It helps every row (it is not specific to `D-H7j`).
- **C-0 (callgrind, `Ir(300) − Ir(0)`, §10.11's Q), built tree:** `64x64, 0` 2,693.5; `64x64, 100` 628.0; `64x64, 400`
  70.6; `128x128, 400` 168.6; `256x256, 0` 169.6; `showcase_canyon, 400` **55.7** (118.538 M/tick; H 67.7, the
  prototype without the speed-up 54.2); `67 casters, 400` 97.2; `hangar, 200` 348.3; `spawner, 200` 318.5;
  `razed, 100` 354.9; `salvo, 80+160` 287.0. Every row ≥ 55.
- **Owner's ruling on S-H15 (2026-12-01, in chat), superseding it:** "is 55 ticks an arbitrary limit? if yes and we
  can't get there for the fix, 54 sounds acceptable." The 55 bar is this plan's headroom (charter §3.1 asks ≥ 25).
  `D-H7j` ships if every C-0 row stays ≥ 54 projected and the release bench ≥ 25 ticks/s. The built tree meets 55
  anyway, so the ruling was not needed; Q0163 is not filed.
- **What moved (development, harness 1–1,000):** only `stutter` (920 scenes, `D-H7i`), `enemy-press` (180,
  `D-H7l`, with `D-H7i`/`D-H7j` not moving it alone per §14.9) and `deep-queue` (4, `D-H7j`); every other family and
  the mirror byte-identical to H. Verdicts (`--aggregate`): identical to H's in every family (`hold-line` T7 stays "fails" as under H; it held only with `D-H7k`). Matrix, clashes, B-241 meters (showcases and crowd
  scenes) and goldens (four builds) byte-identical to H; goldens not re-recorded.
- **§14.11 B, development:** every family's give-ups, deadlocks, completions, answers, in slot and `fo_move_max` not
  worse than H or inside H's 95 % interval: `enemy-press` completions 257 → 252 [166, 364], give-ups 3,150 → 3,186
  [2,770, 3,516], deadlocks 32,728 → 32,792 [31,899, 33,602], reversals 3,702 → 3,748 [2,738, 4,868], answers 513 =;
  `stutter` in band 3,436 → 3,451, reversals 11,702 → 11,730 [11,283, 12,108], `fo_move_max` 0.035 → 0.037;
  `deep-queue` stuck-with-room 121,597 → 122,077 [78,304, 172,062], `fo_move_max` 0.145 → 0.135.
- **§14.11 B, XD 7,000,001–7,010,000 (against H's XD run, 95 % bootstrap of H):** `stutter` 9,279 scenes move, H-7
  10,000 / 10,000, in band 34,273 → 34,252 [33,937, 34,600], reversals 117,286 → 117,913 [115,941, 118,556],
  stuck-with-room 8,714 → 9,182 [8,120, 9,376]; `deep-queue` 52 move, completions =, worst 0.19420 → 0.14687,
  stuck-with-room 2,020,302 → 2,007,659; `corner` byte-identical to H (0 give-ups; every move had been `D-H7k`'s);
  `enemy-press` 1,662 move, completions 2,352 → 2,347 [2,051, 2,691] (judged against H, B-273), give-ups 29,162 →
  29,274 [28,061, 30,350], deadlocks 324,620 → 324,598, reversals 40,771 → 33,703, worst overlap 0.99957 → 0.59824,
  scenes above 0.3 152 → 47, answers 5,257 =. Every row better or inside H's interval.
- **H-3 permutation (`--permute 7`):** 0 non-identical scenes of 14,000. `WP18`'s four guards
  (`horizon_guard_tests`, release): 4 / 4 pass (447.5 s). **Left to Stage A′ (§14.13 step 2):** `WP14`'s battle-27
  floors (the matrix is byte-identical to H, so they stand as measured) and the fourth review.
- **Orchestrator rulings (2026-12-01, after `WP21`, before Stage A′):**
  1. **`D-H7l` is kept.** Its §14.11 A row (≤ 3 development `enemy-press` scenes above 0.3) was the four-rule
     prototype's figure, which counted `D-H7k`. With `D-H7k` reverted, the count is 4, against H's 13. The miss
     comes from the other rule's revert, not from `D-H7l`.
  2. **B-272 stays open.** Its known rate on development is 2 give-ups in XD's 3,358 `w=3; r=1` `corner` scenes,
     against `Solver`'s 264. Registered now, before the final check: in HZ-B2 and HZ-C2 the `corner` give-ups row is
     judged as H ≤ S and H's rate no worse than the XD rate's 95 % interval (2 of 3,358 scenes, Clopper–Pearson
     [0.072, 2.150] per 1,000 scenes; "no worse" means H's point rate is not above 2.150 per 1,000). It is not
     judged as 0, because development no longer shows 0.
  3. **`hold-line` T7 stays "fails"**, as under H. It held only with `D-H7k`.
  4. **The owner's 54 ticks/s ruling is recorded.** C-0's lowest row is 55.7, so the ruling was not needed.

### 14.18 As built: Stage A′ (2026-12-01, verification agent)

- **Tree.** `horizon-fix` `87469784`. `origin/main` is still `196c5efa`, already merged (`bd532878`), so there is no
  merge. No code changed. Scratch: `~/scratch/horizon-fix/stageA2/` (`measure.sh`, `c0/`, `b241.sh`, `rows.py`,
  `cmpall.sh`, `logs/`, `out/{H,CS}/`). Evidence §10.13.
- **Every Stage A′ row passes; every row was re-run on this tree.** The binaries are not byte-identical to `WP21`'s
  (the `.text` of the tools is identical; 194 bytes of build id and panic line numbers differ after the comment
  reflow of `87469784`). So no figure of `WP21` is reused. Arm S is `WP20`'s outputs from the unchanged `main`
  `70a669e9` binaries; `main`'s crates have not changed since.
- **Outputs.** Every H output file is byte-identical to `WP21`'s F:
  - the 14 development harness files and the 14 permutation files;
  - the 1,464 matrix rows and both clashes;
  - the four XD families and the 3,358 XD `corner` `w=3; r=1` scenes;
  - the B-241 meters;
  - the `--aggregate` report.

  The matrix, the clashes and the B-241 meters are also byte-identical to `WP20`'s H, so the `WP14` rows stand as
  measured there.
- **Rows that do not pass as registered:**
  - `D-H7l`'s 3-scene bar (4 scenes);
  - `corner` 0 on XD `w=3; r=1` (2 give-ups, B-272).

  Both are settled by the rulings above and are not failures of Stage A′.
- **Release throughput** (`cargo bench -p sim_core --bench throughput`, native, 1-min load 9.2–10.4 from another
  user): every row ≥ 25 ticks/s; the lowest is `showcase_canyon` at 53.
- **Next:** the fourth review (§11.6 `WP20` item 4) on this tree, then the final check (§14.13 step 3).

**Orchestrator ruling on B-272's final-check bar (2026-12-01, written before HZ-B2/HZ-C2 are played).** The verification agent's reading is amended, because a final-check set's `corner` row is 1,000 scenes over every parameter set. The rate from the `w=3; r=1` subset alone would overstate the expected count.
- **Development rate:** Horizon gave up in 2 `corner` scenes out of 14,358 on development seeds: 1,000 development scenes, 10,000 XD scenes and the 3,358 XD `w=3; r=1` scenes. Both are in the `w=3; r=1` subset. Taken over every parameter set, the rate is 0.139 per 1,000 scenes, with an exact 95 % upper bound of 0.503.
- **The bar for HZ-B2 and HZ-C2:** in each set, Horizon's `corner` give-ups are counted in scenes, not units. The row holds if Horizon has at most **2** give-up scenes **and** no more give-up units than Solver in the same set.
- **Why 2:** at the upper-bound rate of 0.503 per 1,000, a Poisson count over 1,000 scenes reaches 3 or more with probability 1.4 %. Stage C's single scene with two units is thus within the bar. A third scene, or more give-ups than Solver, contradicts development under S-H17.
- **Fixed in advance:** this bar is set before either set is played, and nothing in it depends on them.

## 15. Amendment 11 (orchestrator, 2026-12-02) — The Fourth Review: One Flag Split, the Records Put Right, and `WP22` Before the Final Check

The fourth independent review ([`independent_review_horizon_4.md`](../evidence/independent_review_horizon_4.md),
tree `8bcefaa6`) found **no blocker** and reads READY WITH NOTES. It rebuilt every arm and reproduced every Stage A′
row. Its four should-fix items and its notes are dealt with here, **before** HZ-B2 and HZ-C2 are played, because
any code change after the final check would spend the fresh sets. `8bcefaa6`'s package gate was red only from
GPU-lock waits; the `--resume` rerun is green (stamp `734f3bc5`).

### 15.1 Decisions

1. **S1 — split the flag, by each reader's purpose, not by results.** `D-H7l` made `held_by_terrain` mean "the
   body ended short of half its step, whatever refused it". Plan §14.7 scoped that meaning to A-2's share
   transfer only. `WP22` gives the solver two vectors:
   - `held` — the body ended short of half its step (`D-H7l`'s judgement on actual displacement). Read by A-2's
     share transfer, the only reader §14.7 names.
   - `held_by_terrain` — the body was refused by a wall or structure, the meaning before `D-H7l`. Read by every
     reader whose doc or record says "held by walls": `terrain_pinched` and `D-H7j`'s extension
     (`horizon_pass.rs:615–617`, doc `:72`, B-271's record), `bound_friendly_horizon_step`'s `near_wall`
     (`horizon_band.rs:141`, `:200`, `:528`), the restore-pass skip (`horizon_band.rs:306`) and
     `horizon_pass.rs:932–933`.

   The assignment follows what each rule is *for*: the pinch cap, the near-wall reversal bound and the restore
   skip reason about geometry a body cannot leave; A-2 reasons about whether a yielder actually yielded. If the
   implementer finds that a reader's mechanism genuinely concerns "held by anything" (e.g. `D-H7j`'s plateau
   argument does not depend on walls), it may keep that reader on `held`, but only with the mechanism written in
   its doc, never because a row reads better. Each reader gets one test that fails if it reads the other vector.
2. **Re-measure before the final check.** If the split changes any output, the development and XD rows of §14 are
   re-measured on the built tree (harness 1–1,000 with `--permute 7`, the 24-seed matrix, the dev clashes, XD
   7,000,001–7,010,000 for `deep-queue`, `enemy-press`, `corner`, `stutter`, and the 3,358 XD `corner w=3; r=1`
   scenes), plus C-0 callgrind and the native bench. The registered bars and rulings of §14.17 and the B-272
   ruling stand unchanged. A row that newly fails is reported to the orchestrator, not tuned.
3. **S2 — S-H7 is amended, not worked around.** The D-A3 route rule (`WP16` step 1) lives in `sim_map` and is
   shared by both pipelines, so `pipeline: Solver` on `horizon-fix` differs from `main` in harness `gap` (233
   scenes), `corner` (366) and `lanes` (295); the matrix and the clashes are byte-identical. That is D-A3's
   intended effect on every pipeline, not a Horizon change leaking into `Solver`. **S-H7 now reads:** CS = S on
   the matrix and the clashes; in the harness, CS may differ from S only in scenes whose first route leg starts
   inside its first corner's circle (D-A3), and the final check's arm S remains `main`'s `Solver`. The merge
   records D-A3's effect on `Solver` in `DESIGN.md`.
4. **S3 — `DESIGN.md` §5's Horizon cost table** takes the built tree's C-0 figures (the review's §2 row 1, or
   `WP22`'s re-measure if the split changes them).
5. **S4 — `surround-moving` give-ups become B-274.** Horizon gives up 1,177 units in 828 of 1,000 development
   scenes; `Solver` gives up none, and knows the answer in none (Horizon 167). `WP22` classifies a sample of at
   least 30 give-up units over at least 20 scenes into: (i) no free reachable slot round the target remains (the
   ring is full — a correct give-up), (ii) a free slot is reachable and the unit stops (a bug). If (ii) is found
   at all, the orchestrator decides before the final check whether it blocks; if every sample is (i), B-274 is
   registered as the minor deviation it is (Horizon stops where `Solver` jostles forever) with the figures.
6. **N7 — the evidence's XD `corner` "Solver 264 in 112" is CS.** Relabel it; `main`'s `Solver` reads 312 in 124.
   The B-272 bar's "no more give-up units than Solver" is judged against the final check's arm S as played
   (`main`'s `Solver` on the same set), which the ruling already implies. Not a change of bar.
7. **N3, N6, N10 — code hygiene with no behaviour change.** Name the inline literals at `horizon_pass.rs:617`
   (64 bodies, 4 held), `horizon_pass.rs:122` (caps 1 and 4) and `frontier.rs:1683` (`ONE / 8`) as documented
   constants in `tuning.rs` with their reasons; add a unit test of `move_body`'s held judgement (refused by an
   enemy limit, by a band, by a wall; and not held when it takes at least half its step); repair the docs of
   `engage_remembering` and `engage` (`target_acquisition.rs:1274–1292`).
8. **Recorded, not changed:** N2 (older constants documented by the battle that motivated them — kept, since each
   now also states a mechanism; any new constant must not), N5 (the two bars moved after results, each with its
   reason, both before the fresh sets), N8 (battle 27's floor depends on the metric; the guard's own trace metric
   is the registered one), N9 (six `too_many_arguments` expectations: allowed by the charter, which forbids only
   `too_many_lines` suppressions), N11 (enemies never push: open as B-193 and B-273, as recorded).
9. **N4 — the owner is asked.** `deep-queue` stuck-with-room is 5.6× `Solver`'s, ruled natural queueing (M3/M3b);
   `D-H7h` does not use the in-band nudge the owner's rule of 2026-11-29 allows. That allows less, not more, so
   it is filed as Q0164 with the default: keep it as a recorded minor deviation and proceed to the final check.
   Q0163 stays unused (its number appears in B-271 as "not filed").

### 15.2 `WP22` and what follows

1. `WP22` (implementation agent): items 1, 2, 5 and 7; then `cargo gate quick` and the tests its change needs.
   The orchestrator does items 3, 4, 6, 8 and 9 in the records.
2. Package gate on the final tree (verifier).
3. The final check (§14.13 step 3): HZ-B2, then HZ-C2, each played once, arms S and H, under §14's bars, the
   B-272 ruling and S-H17.
4. Merge to `main` if both sets agree with development.

### 15.3 As built: `WP22` (2026-12-02, implementation agent)

Tree `horizon-fix` `80e87ce2` (code and tests) on `ebcf6645`. Scratch: `~/scratch/horizon-fix/wp22/` (`scripts/`,
`out/H/`, `c0/`, `logs/`). Evidence §10.14.

- **Item 1, the split.** `ContactSolver` has two vectors, both set in `move_body`:
  - `held`: `D-H7l`'s judgement (the body ended short of half its step, whatever refused it). Read only by `A-2`'s
    share transfer (`accumulate_horizon_pair`, the `held` pair of the `K-1` cache key).
  - `held_by_terrain`: the terrain probe's own answer, before the enemy limit and the band, as before `D-H7l`. Read by
    `terrain_pinched` (now a method, `D-H7j`'s extension), the near-wall reversal bound in `plan_horizon_steps`,
    `keep_horizon_rings` and Sub-Pass B (`compute_body_hard_clamp`), and the skip in `clamp_wall_clipped_reversals`.
  - **One correction to §15.1 item 1's list:** it names `horizon_pass.rs:932–933` among the readers to restore. Those
    lines *are* `A-2`'s share transfer: they build the `held` pair that `horizon_pair_action` turns into the
    `0 / 100` shares. Restoring them would have left `held` with no reader and reverted `D-H7l`. They stay on `held`,
    as item 1's first bullet requires. No reader was kept on `held` for any other reason; `terrain_pinched`'s doc
    states why it counts walls (`D-H7j`'s plateau argument concerns pressure the terrain holds).
  - Either flag changing counts as one move of the body (`BodyStep::moves`), as each did before.
  - **Tests.** `flag_readers` (test support in `horizon_primitives.rs`) runs a reader on the four combinations of the
    two flags. Six reader tests: five assert that only `held_by_terrain` changes the outcome, the `A-2` test that only
    `held` does. Each was checked red by pointing its reader at the other vector (six mutations, each failed exactly
    one test). `move_body_judges_held_by_the_position_taken_and_terrain_by_the_probe` covers the judgement: a wall
    sets both flags; an enemy limit or a band sets `held` only; exactly half the step, three fifths or the whole step
    sets neither; 0.24 of a 0.5 step sets both.
  - Docs: `solver.rs`'s field docs, `CrowdPass::terrain_pinched` (was `horizon_pass.rs:72`) and the module doc of
    `horizon_pass.rs`.
- **Item 7, hygiene (behaviour-identical by construction; same values).** In `tuning.rs`:
  - `SOLVER_PINCH_MIN_BODIES` (64) and `SOLVER_PINCH_MIN_WALL_HELD` (4);
  - `SOLVER_PINCHED_FLAT_ITERATIONS` (1) and `SOLVER_CROWD_FLAT_ITERATIONS` (4);
  - `FRONTIER_SPILL_SIDE_BONUS_MAX` (`1 / 8` = `HORIZON_SIDE_MAX / 8_192`, the largest side-preference bonus).

  Each doc states its mechanism. One observation, recorded and not changed: the spillover lower bound does not
  subtract `FRONTIER_KEPT_SLOT_BONUS`, which a spillover target holding the unit's kept slot could also earn, so that
  prune may not be exact for such a target. `engage_remembering` and `engage` (`target_acquisition.rs`) have whole
  docs again.
- **Item 2, outputs.** The split changes outputs, only in `enemy-press`: 3 development scenes (179, 220, 252) and 17
  XD scenes. Every other file is byte-identical to Stage A′'s H: 13 other harness families and the mirror; the 14
  permutation files (0 non-identical scenes of 14,000); the matrix (1,464 runs); both clashes; XD `stutter`,
  `deep-queue` and `corner`; the 3,358 XD `corner` `w=3; r=1` scenes. Goldens pass unchanged on all four builds.
  Every §14 row passes as before; none newly fails:

  | Row | Bar | Stage A′ | `WP22` |
  |---|---|---|---|
  | `stutter` H-7 | 1,000; XD 10,000 | 1,000; 10,000 | = |
  | `deep-queue` `fo_move_max` | ≤ 0.19038; XD > 0.145 ≤ 9 | 0.135; 0.14687, 1 | = |
  | `corner` give-ups | 0 / 0; XD `w=3; r=1` under the B-272 ruling | 0 / 0; 2 in 2 scenes | = |
  | B-269 (`D-H7l`) | 4 scenes (ruling); 311 / 632 / 929 / 372 ≤ 0.3 | 4 (59, 146, 472, 874), worst 0.529; 0.251 / 0.040 / 0.189 / 0.049 | = |
  | `enemy-press` development | inside H's 95 % interval | completions 252, give-ups 3,186, deadlocks 32,792, reversals 3,748, answers 513 | 252, 3,186, 32,800 [31,899, 33,602], 3,729 [2,738, 4,868], 513 |
  | `enemy-press` XD | completions in [2,051, 2,691] | 2,347; give-ups 29,274; worst 0.598; > 0.3: 47; answers 5,257 | 2,346; 29,300 [28,061, 30,350]; 0.598; 47; 5,257 |
  | Harness verdicts (`--aggregate`) | none from holds to fails | — | 83 of 83 verdicts identical to H (one value text: `enemy-press` M3 2.379 → 2.378) |
  | H-3 (`--permute 7`) | 0 | 0 | 0 |
  | Matrix, clashes, `WP14` battles | byte-identical to H | = | = |
  | C-0 (callgrind) | ≥ 55 (owner: 54 acceptable) | lowest 55.7 (`showcase_canyon`) | lowest **55.5** (`showcase_canyon`, 118.867 M/tick, +0.28 %) |
  | Release bench | ≥ 25 ticks/s | lowest 53 | lowest 53 (`showcase_canyon`) |

  The C-0 cost is consistent with the narrower pinch test: fewer crowds count as pinched, so a few more run the
  extension past the cap (not profiled). It is inside the 55 headroom. `WP18`'s four guards pass (446.2 s) and so does
  `horizon_battle_checks_tests`.
- **Item 5, B-274.** Every one of Horizon's 1,177 `surround-moving` give-ups (828 scenes) is the walking target's,
  not an attacker's. Spawn 0 walks its queued `Move` corners, and each give-up is `NoProgress` after 250 ticks without
  progress. No attacker gives up, so the item is read for the walker. Its two classes are:
  - (i) no free path toward the goal of the leg it gave up; under the owner's rule it may not push the enemies round
    it;
  - (ii) a free path exists and the walker does not take it.

  The scratch classifier (`scripts/b274.rs`, not committed) tested every give-up at every tick of its 250-tick
  window. Its question: can the walker's body reach a point 1 world unit closer to its goal without overlapping an
  attacker?
  - (i) for **1,010** give-ups in 718 scenes. There was never such a path, or it never stayed open for one second. In
    760 of them it was never open; typically the walker stands caged by `cap` attackers (e.g. seed 2: six attackers at
    2.00–2.22 round a walker whose bodies need 2.00).
  - (ii) for **167** give-ups in 163 scenes. A static path stayed open for more than a second: 137 for part of the
    window and 30 (29 scenes) for the whole of it.

  The traced whole-window case (seed 25, tick 394) is not a unit that stands still. It walks about 16 world units in
  the window, circling its goal at 3–5 units. The attacker nearest it always sits on its goal side, within the
  attackers' band, as the attackers re-engage. Its step toward the goal closes on that enemy and is refused (`E-2`;
  enemies never push), so it slides round. A static free path therefore exists at every tick while the moving
  attackers keep closing it. **Verdict: (ii) is found**, in 167 of 1,177 (14 %) by the static test and in 30 of them
  for the whole window. By §15.1 item 5 the orchestrator decides whether it blocks the final check. The sample table
  (every give-up of the first 30 scenes with one: 41 units) is in evidence §10.14.

**Orchestrator rulings on `WP22` (2026-12-02, before HZ-B2/HZ-C2 are played).**
1. **`horizon_pass.rs:932–933` stays on `held`.** Those lines build A-2's share-transfer pair itself; §15.1 item 1
   listed them among the wall readers by mistake. The item's first bullet (A-2 reads `held`) governs. Agreed as built.
2. **B-274 does not block the final check; it is registered as a minor deviation.** Every `surround-moving`
   give-up is the *walking target* giving up its own move after 250 ticks without progress (`NoProgress`); no
   attacker gives up. In 1,010 of 1,177 the walker is caged by the full ring of attackers for the whole window
   (class (i), correct). In the 167 class (ii) give-ups the walker is not stalled: in the 30 traced whole-window
   cases it walks 4–23 units (median 14.6) while the pursuing attackers re-engage on the side it moves to and
   close each gap; its step through the gap is refused only because it would close on an enemy. That is the
   owner's rule of 2026-11-29 (enemies never push) acting on a surround that works, not a unit stalling with a
   reachable goal it ignores. `Solver`'s 0 comes from walkers shoving their way out of the ring, which that rule
   forbids. Charter §8: behaviour not broken, so a minor deviation, with the figures and the trace recorded. A
   later package may still let a caged walker path round the ring's open side rather than straight at its goal;
   that is an improvement to consider after the merge, not a correction.
3. **`FRONTIER_KEPT_SLOT_BONUS` and the spill-over prune** (§15.3): recorded; exactness of the prune for a
   spill-over target holding the unit's kept slot is a performance bound, not a behaviour change, and is left for
   a later package.
4. **Next:** records (S2, S3, S4 as B-274, N7), merge of `main` `59a858c1` (docs only), package gate, final check.

### 15.4 As built: final check (HZ-B2, HZ-C2) (2026-12-02, verification agent)

- **Trees.** Arm H: `horizon-fix` `ac64b01c` (tree `5472c6dc`, package gate green), built in a scratch detached
  worktree. Arm S: `origin/main` `59a858c1`, `Solver` with `main`'s catalog. `main`'s crates are unchanged since
  `70a669e9`. Both builds reproduce development byte for byte: `gap` and `enemy-press` 1–1,000 equal `WP22`'s H
  and `WP20`'s S. No code or constant changed. Scratch: `~/scratch/horizon-fix/final/`. Evidence §10.15.
- **HZ-B2 was played once, arms S and H:**
  - harness 700,001–701,000 (13 families and the mirror);
  - matrix `--seed 264..287` (1,464 runs per arm);
  - clashes 501–505;
  - showcases 3,001–3,024 (both scenarios) and crowd scenes 3,049–3,056.

  The B-241 meters were also read on CS, `WP20`'s registered base. Development directions come from Stage A′
  and `WP22` (§14.18, §15.3), with the bars of §14, §14.6, §14.17 and the B-272 ruling.
- **HZ-B2 contradicts development on one row (S-H17).** In `gap`, the harness verdict T7 goes from holds
  (development: friend overlap max 0.107) to **fails**: the max is 0.174, against T7's bar of 0.15. Two scenes
  exceed the bar, 700,458 (0.174) and 700,583 (0.158). Both have the parameter set `w=1; r=0.625; n=23;
  v=0.1875; mixed=0`. `Solver` reads 0.834 in the same set, with 243 scenes above 0.15. The other 81 of 82
  verdicts equal development's.

  This is the same kind of row as `WP20`'s `deep-queue` T7 crossing (§13.13). Per S-H17 it is reported as a
  contradiction and not reinterpreted. The scenes were not traced or replayed.
- **Every other HZ-B2 row agrees with development or meets its bar:**
  - `stutter` H-7: 1,000 / 1,000.
  - `deep-queue` `fo_move_max`: worst 0.128, against the bar of 0.19038 and S's 0.168.
  - `corner`, under the B-272 ruling: H 0 give-ups in 0 scenes, S 7 in 3.
  - H-S1 / H-S2 / H-S3 in the harness and the matrix.
  - F-2′: H 4.1–6.9 %, S 14.5–47.4 %.
  - in slot: `corridor` 1,568, above S's lower bound of 1,560; `deep-queue` 3,613, above S's 3,502.
  - Known answers: H ≥ S.
  - `enemy-press` completions: 168, inside H's XD 95 % interval [145, 344] and in the H < S direction (§14.6).
  - B-192 and battles 26–29, 36a, 38a and 38b.
  - Battles 31 and 33 cross the majority in the direction recorded as minor deviations (§14.8).
  - Every B-241 meter.
- **HZ-C2 was not played.** The plan gives no instruction to play HZ-C2 after HZ-B2 has contradicted development.
  The brief for this check said to stop in that case, so HZ-C2 (harness 9,500,001–9,501,000, matrix
  `--seed 288..311`, clashes 601–605, showcases 3,025–3,048, crowd 3,057–3,064) is still unplayed and unspent.
  Whether to play it is the orchestrator's decision.
- **Verdict: contradicts development under S-H17** (HZ-B2 `gap` T7). Horizon does not merge. The orchestrator
  files the question to the owner with these figures. No third fix round without the owner's answer.

### 15.5 Diagnosis of the HZ-B2 `gap` T7 miss on development seeds (2026-12-02, under Q0165's default)

Diagnosis only; no fix is built until the owner answers Q0165. Built `7ed7020b`; seeds 1–1,000 and XD
7,000,001–7,100,000 only; no held-out scene replayed. Scratch: `~/scratch/horizon-fix/gapT7/` (`instr.diff`, `out/`).

- **Reproduced.** Development 1–1,000: worst 0.107, none above 0.15. XD 7,000,001–7,010,000 (whole family): 5 of
  10,000 above 0.15, worst 0.321. Every `w=1` scene of XD's 100,000 (9,860): 29 above 0.15, worst 0.436. The
  HZ-B2 layout `w=1; r=0.625; n=23; v=0.1875; mixed=0` in XD: 3 of 28. About 0.3 scenes per 1,000 `gap` scenes,
  all `w=1` with an impassable gap (r ≥ 0.5625), n ≥ ~20, faster walkers worse. Development's 0 and HZ-B2's 2 are
  draws from one rare tail. Byte-identical on `8bcefaa6` and `7037d534`: the defect predates `WP21` and `WP22`.
  `Solver`: development 231 scenes above 0.15 (worst 0.958).
- **Mechanism A (`mixed=0`, HZ-B2's layout).** At an impassable goal the crowd arrives a layer per tick; the front
  goes idle and the units at the wall are wall-held. Rear walkers keep walking at full speed into the idle crowd,
  because settled squadmates stand beyond `ARRIVAL_WITNESS_REACH`. Shares are walker–idle 2/98, idle–idle 50/50,
  wall-held 0/100 (A-2), so a chain of idle bodies is asked to yield into bodies that cannot. The averaged Jacobi
  either hits the 96-iteration crowd ceiling while still converging, or settles at a balance point
  (0.98 · 0.131 ≈ 0.50 · 0.262) that no iteration count removes. The residue accumulates across ticks just behind
  the wall-held front (0.168), then releases in one tick when the walkers arrive (jumps of 0.5–0.59). 23-body
  crowds: the pinch cap and `D-H7j` play no part. Attribution arms (632 scenes `w=1; r=0.625; n=20..24;
  mixed=0`): as built 11 above 0.15; ceiling 2,000 → 1; A-2 off → 4; witness reach lifted → 1; walker–idle
  50/50 → 0 (attribution only, not candidate fixes).
- **Mechanism B (`mixed=1`, the family's worst scenes).** `resolve_wall_body_pinch` (S13) slides a body up to
  0.46 in one tick along a corner tangent onto a higher-priority walker, with no speed bound and no re-check
  against its other neighbours. Skipping it: the `mixed=1` tail 16 → 6 scenes above 0.15 (worst 0.436 → 0.179).
- **Fix directions, from the mechanisms (for a `WP23` plan if Q0165 is answered (b)):**
  1. Generalise A-2 from "refused by terrain, an enemy or a band" to "backed": a yielder whose correction the
     solve cancelled through its other contacts (A-2's own half-step test, judged in the pass) counts as held for
     that pair, so "backed by a wall" passes through a chain of friends. Plain "idle" is wrong (it would break
     idle parting, `cross`, B-220).
  2. Arrival: a squadmate settled on the same goal is a witness wherever it stands (transitive cluster arrival,
     as StarCraft II groups stop on bumping arrived members). Complements 1; moves many families.
  3. Not the ceiling alone (the balance point shows iterations cannot fix it).
  4. Bound S13's slide by the body's top speed or the clearance needed, and reject a slide that creates a deeper
     overlap than it removes.

## 16. Amendment 12 (orchestrator, 2026-12-02) — Q0165: the Backed Chain and the Corner Slide (`WP23`), and the Final Check on HZ-C2

- **Author:** a planning agent for the orchestrator (charter §6, full plan: the change moves harness scenes,
  possibly matrix battles, and goldens). **Branch:** `horizon-fix` `415b6cc3` (code identical to `ac64b01c`).
- **When it applies.** If the owner answers Q0165 **(b)**, `WP23` runs on `horizon-fix` before the merge. Under
  **(a)** the same rules run as a post-merge package on `main` (§16.11). **Nothing here is built until the owner
  answers.**
- **Rests on** §15.5 (scratch `~/scratch/horizon-fix/gapT7/`).
- **Arms.** H: `ac64b01c`'s Horizon. S: `main`'s `Solver`. CS: `Solver` on this branch (S-H7 as amended by §15.1
  item 3). Prototype and attribution arms: H plus named scratch switches, never committed.

### 16.1 Binding constraints

1. **The owner's rule (§14.1) applies in full.** Each rule comes from a traced mechanism and is justified by
   general geometry or StarCraft II behaviour. No constant is added or retuned; each threshold reuses an existing
   one whose meaning fits, named in the rule. No rule mentions `w`, `r`, `n`, `v`, `mixed` or a seed. The XD
   scenes of §15.5 may be traced as evidence of a mechanism, not as targets.
2. **The owner's movement rules (2026-11-29).** Allies nudge an attacker only within its weapon band (H-1b,
   `band_admits`, `restore_bands`); Hold Position never moves (`holding`/`fixed` take a 0 share before any rule
   here is read); enemies never push (`enemy_pair_action` and E-2 run before, and apart from, every rule here).
3. **Charter §8.** Where a rule's StarCraft II basis cannot be verified from a primary source, the rule says so.
4. **Forbidden during development:** playing, tracing, replaying or reading the parameters of any held-out set
   (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, Amendment 6's sets, 500,001–500,016). HZ-B2 is **spent**; its scenes
   700,458 and 700,583 are never replayed. Development is harness 1–1,000, the 24-seed matrix, clashes 1–4 and 7,
   and XD 7,000,001–7,100,000 (§14.2).

### 16.2 Mechanisms and bugs registered (`DESIGN.md` §4)

- **M9 / B-275 (mechanism A): the backed idle chain.** At a goal no unit can reach, the front goes idle and its
  first layer is wall-held. A-2 hands the push back only from a body itself refused (`held`, `held_by_enemy`,
  `pinned`); an idle body pressed into a wall-held body is not refused, its step is cancelled by its other
  contacts. Walkers keep 2/98 against it; the averaged Jacobi runs out of iterations or settles at a balance point
  (0.98 · 0.131 ≈ 0.50 · 0.262); the residue builds up behind the front over ticks. The class is any idle chain
  grounded on a wall, an enemy limit, a band or a Hold Position unit.
- **M10 / B-276 (mechanism B): the unbounded S13 slide.** `resolve_wall_body_pinch` slides a body along a wall
  tangent by whatever one unilateral neighbour needs (up to 0.46 in a tick), bounded by no speed and re-checked
  against no other neighbour.

### 16.3 Rule `D-H7m`: a backed body is held for A-2 (required; mechanism A)

In Sub-Pass A, from iteration 2 of each solve, body *y* is **backed** when both held in iteration *k*−1 (judged
from *k*−1's double-buffered state, so visiting order does not matter):
1. **Cancelled:** *y*'s net displacement in *k*−1 fell short of half of the largest single-pair ask on *y* in
   *k*−1 (that pair's contribution after *y*'s Jacobi scaling) — `refused_by_terrain`'s half-step comparison.
2. **Grounded:** in *k*−1, *y* was in an active contact (`FLAG_ACTIVE`) with a body *g* that is `fixed` or
   `holding`, or was `held`, `held_by_enemy`, `pinned` or backed.

A-2's tuple (`horizon_pass.rs:949–951`) becomes `held || held_by_enemy || pinned || backed`. Nothing else reads
`backed` (§15.1's split stands). Backed is not carried across ticks; it reaches one more body per iteration.
- **Why.** A-2 exists so that a body that cannot move does not take the separation (§14.7); a body whose every
  yield is undone by a body that cannot move cannot move either. Both conditions are needed: in `cross`'s sandwich
  (B-220 idle parting) the idle friend is cancelled but not grounded, so its 98/2 parting is unchanged; a grounded
  body that can slide sideways is not cancelled and still yields. StarCraft II crowds pushed into a dead end stop
  compressing at the wall (observed behaviour, not sourced from 5.0.14 data).
- **Owner rules.** It only moves a share from a backed yielder to its partner; holding and fixed bodies match
  before; enemy pairs never reach it; a receiving attacker stays bounded by band admission and `restore_bands`.
- **Determinism and cost.** Integer only; per body an iteration-start position, the largest ask (`i128`) and two
  `bool` buffers, resized in `prepare_horizon_state` (no steady-state allocation). "Grounded" is ORed during the
  existing pair accumulation. The K-1 cache key takes `backed` as it takes `held`. **Constants:** none.

### 16.4 Rule `D-H7n`: arrival on a squadmate that cannot give way (optional; mechanism A)

Plan `2026-11-20-contact-solver` §3.10 A-2(b) lets a unit on its last leg arrive at an arrived friend wherever it
stands if it cannot push that friend by priority. `D-H7n` adds a second reason: the witness ended the previous
tick's solve backed or `held`. The witness must still be the same owner, settled on the same goal (`settled_on`),
touching within `ARRIVAL_TOUCH_MARGIN`, on connected ground. The end-of-solve bit is carried in the obstacle
snapshot (`SteeringObstacle`), so it is world state and checksummed (schema bump if serialized).
- **Why.** Pressing into a group that cannot give way gains nothing (B-158's reason). The unbounded arrival chain
  rejected in the contact-solver plan §5.3 (a clump's tail reaching back through a *passable* gap) is excluded by
  construction: that tail is not backed, because it gives way into the gap.
- **StarCraft II basis — unverified.** StarCraft II group moves are commonly described as units stopping on
  bumping an arrived member; this comes from secondary sources, not 5.0.14 data. `D-H7n` is stricter than that
  description. Recorded as "unverified" in `DESIGN.md` if kept.
- **Optional:** built third, kept only on its own attribution (S-H18). **Constants:** none.

### 16.5 Rule `D-H7o`: the S13 slide is bounded and re-checked (required; mechanism B)

In `resolve_wall_body_pinch` (`horizon_band.rs`):
1. **Bounded:** the total slide from `settled` is at most the body's top speed for the tick (`top_speeds[slot]`).
2. **Re-checked:** the slid position is kept only if the body's deepest overlap with any CSR neighbour (at
   `pre_pos`, any owner or priority) is strictly smaller there than at `settled`; otherwise `settled` stands.
- **Why.** S13 corrects the body's own walk along a wall; a correction longer than a tick's walk is a teleport, and
  one that deepens another overlap defeats its purpose. StarCraft II units slide along walls at their own speed.
- It only shortens or withholds a slide. **Constants:** none. `Solver` is untouched (S13 is Horizon-only).

### 16.6 `WP23`: build order and attribution

One implementation agent on `horizon-fix`, after merging `origin/main` if it has moved. Each rule is its own commit,
its tests red first on `415b6cc3`: **`D-H7o`** first, **`D-H7m`** second, **`D-H7n`** third. Every acceptance run is
made on the per-switch arms O, M, O+M and O+M+N; every scene, battle or clash that moves is listed by family and
assigned to its rule (S-H16).

### 16.7 Tests (red first where marked)

1. `a_body_backed_by_a_wall_held_chain_hands_the_push_to_its_partner` (**red**).
2. `a_sandwiched_idle_friend_is_still_parted` (the `cross`/B-220 guard; green before and after).
3. `a_grounded_body_that_can_slide_still_yields` (green before and after).
4. `backed_reaches_one_more_body_each_iteration_from_the_previous_iteration`; a chain scene added to
   `solve_horizon_is_bit_identical_across_body_permutations`.
5. One per owner rule: `a_hold_position_friend_grounds_a_chain_and_never_moves`,
   `an_attacker_at_its_band_edge_grounds_a_chain_and_moves_only_in_band`,
   `an_enemy_limited_body_grounds_a_chain_and_no_enemy_moves`.
6. `a2_share_transfer_reads_backed` (extends `flag_readers`; fails if a wall reader reads `backed`).
7. `the_wall_corner_slide_is_bounded_by_top_speed`, `a_slide_that_deepens_another_overlap_is_withheld` (**red**, on
   7,065,557's geometry built directly); the existing `…resolve_wall_body_pinch_slide_along_wall` stays green.
8. (`D-H7n`) `a_unit_touching_a_backed_squadmate_settled_on_its_goal_arrives` (**red**), plus
   `a_column_behind_a_passable_gap_does_not_end_its_orders`, `a_stranger_or_a_friend_on_another_goal_is_never_a_witness`,
   `a_witness_across_disconnected_ground_is_refused`.
9. Integration: `an_impassable_one_wide_gap_crowd_stays_within_t7` (an XD-traced geometry built directly; **red**),
   `solver_is_unaffected_by_wp23`; `WP18`'s four guards and `horizon_battle_checks_tests` pass.

### 16.8 Acceptance (registered now, before any build; development and XD only)

"Not worse" = no harness verdict from holds to fails, and the point figure no worse than H or inside H's 95 %
bootstrap interval (§14.11). T7's figure is `max(fo_move_max, fo_rest_max)`.

**A. The reproduced rows (necessary, not sufficient).**

| Row | H (built) | Bar |
|---|---:|---|
| XD `w=1` subset of 7,000,001–7,100,000 (9,860 scenes): scenes with T7 > 0.15 | 29 (`mixed=0` 13, `mixed=1` 16), worst 0.436 | **≤ 5** |
| Same subset: scenes with T7 > 0.10 | 146 | ≤ 146 |
| Same subset: give-ups / completions | 362 / 60,451 | not worse |
| Each rule alone: `D-H7o` on `mixed=1`, `D-H7m` on `mixed=0` | 16 / 13 | strictly fewer on its own subset |
| Development `gap` (1–1,000) | T7 holds, worst 0.107, give-ups 7 | T7 holds, worst ≤ 0.107, give-ups ≤ 7 |

*Why ≤ 5:* H's tail is 29 / 9,860 = 2.94 per 1,000 `w=1` scenes (exact Poisson 95 % [1.97, 4.22]); ≤ 5 against 29 on
equal exposure is a real improvement (conditional test *p* ≈ 2 × 10⁻⁵). A 1,000-scene set holds about 100 `w=1`
scenes; at the bar's exact 95 % upper bound (1.07 per 1,000) P(≥ 2 scenes above 0.15) = 0.5 %.

**B. Broad improvement (the owner's condition).**
- Harness development 1–1,000, all 13 families and the mirror, `--permute 7`: give-ups, deadlocks, completions,
  known answers, in slot and `fo_move_max` not worse; T1 M1/M1-hi inside H's interval; H-3 0 of 14,000; every moved
  scene listed with its rule.
- Harness XD 7,000,001–7,010,000, all 13 families (H run first on `ac64b01c`): the same rows; `enemy-press`
  completions against H's XD figure (B-273); the 3,358 XD `corner w=3; r=1` scenes under the B-272 ruling's rate.
- `cross`/B-220 guard (development and XD): give-ups ≤ 22, `fo_move_max` ≤ 0.057, T1 inside H's interval; for each
  `cross` scene `D-H7m` moves, the trace names the grounded body (none named = defect, S-H18).
- Arrival guard (`D-H7n` only): completions in passable-gap scenes (`gap` `r < 0.5625` or `w ≥ 2`), `corridor`,
  `lanes`, `deep-queue` not below H's interval; orders ended by `D-H7n` beyond the old reach counted by family.
- Every §14 row as on development: §14.11 A as built (§14.17, §15.3); CS = S as amended; H-S1/H-S2/H-S3; T9;
  F-1′/F-2′; B-192 and battle 26 24/24; misses of record 0; `WP14`'s battle-27 floors; battles 31, 33, 38a/38b;
  battles missing their expected outcome ≤ 4; battle 33's time-outs and 39a's unresolved runs not above H; `WP18`'s
  guards; the B-241 meters.
- Matrix (1,464 runs) and development clashes: every moved battle traced to a `WP23` rule by the per-switch runs.
- C-0 callgrind, 11 rows: ≥ 55 projected; 54–55 accepted under the owner's ruling and recorded. Release bench
  ≥ 25 ticks/s.
- Goldens re-recorded **once**, after the last kept rule, proved on the four builds; each first differing
  checkpoint traced to a `WP23` rule.

### 16.9 Stop rules (fixed in advance)

- **S-H18.** A rule that misses its §16.8 A row or worsens a §16.8 B family is reverted and its bug stays open. No
  constant is tuned, no variant fitted to a scene; a variant needs a new traced mechanism in an orchestrator
  amendment.
- **S-H19.** If the kept rules miss the XD `w=1` bar (≤ 5), HZ-C2 is **not played**; the figures go to the owner
  and Q0165 returns to (a) or (c). No bar moves.
- **S-H20.** A rule taking a C-0 row below 54 with no bit-identical speed-up restoring it is withheld.
- **S-H21.** If the orchestrator does not accept `D-H7n`'s flagged basis, `D-H7n` is not built; `WP23` goes on.
- S-H2, S-H7 (as amended), S-H16 and S-H17 apply unchanged.

### 16.10 The final check: HZ-C2, played once

**Preconditions:** `WP23` built; §16.8 met on the built tree; a verifier's package gate green; no code change
afterwards. **Played once**, arms S (`main`'s `Solver`) and H (the `WP23` tree): harness 9,500,001–9,501,000,
matrix `--seed 288..311`, clashes 601–605, showcases 3,025–3,048, crowd scenes 3,057–3,064.

**Bars:** every bar applied at HZ-B2 (§15.4), unchanged, with one registered exception: **`gap` T7 is read by
count**, as the B-272 ruling did for `corner`. It holds if H has at most **1** `gap` scene above 0.15, not above S's
count, and that scene's figure is not above the `WP23` tree's XD `w=1` worst (recorded in evidence before HZ-C2).
T7 in every other family stays max-based.

*Honest limit:* with about 100 `w=1` scenes, HZ-C2 checks that development is not contradicted; it cannot prove the
fix by itself (H as it stands would meet ≤ 1 with probability 0.97). The fix is proved on XD's 9,860 scenes.

**Consequence (S-H17).** If HZ-C2 agrees, Horizon merges (Q0159 (a), Q0162 (a), Q0165 (b)). If it contradicts,
Horizon does not merge; the figures go to the owner untraced; no registered fresh set remains, and any further check
needs new sets registered only after the owner's answer.

### 16.11 Under Q0165 (a): a post-merge package on `main`

The same rules, tests, acceptance, stop rules and attribution on a branch from `main` after the merge; arm H is
`main`'s shipped Horizon; B-275 and B-276 open on `main` from the merge. HZ-C2 is played once as the **package's**
check before it merges, with §16.10's bars; a contradiction keeps the package out of `main` but does not unship
Horizon. Goldens re-recorded in the package under `main`'s rule. `D-H7n` may wait for an StarCraft II verification.
`Solver` stays selectable and byte-identical (S-H7 as amended); the forbidden sets stay forbidden.

### 16.12 What the evidence records (§10.16)

Trees and commits per rule; that no held-out set was played, traced or read; the XD `w=1` tail histograms (§15.5's
bins) per arm (H, O, M, O+M, O+M+N, S) split by `mixed` and passability, the scenes above 0.15 and 0.10 by seed,
give-ups and completions; every moved scene, battle and clash with its rule; the `cross` grounded-body traces;
`D-H7n`'s ended orders; one trace per mechanism on the built tree (e.g. 7,071,755 and 7,065,557); the C-0 table,
the release bench, the goldens' first differing checkpoints; §16.8's verdict tables; HZ-C2's rows against §16.10.

**Orchestrator decisions on Amendment 12 (2026-12-02).** S-H21: `D-H7n`'s flagged basis is accepted as a minor,
recorded "unverified" basis, because the rule is stricter than the described StarCraft II behaviour and is built
only third and kept only on its own attribution. B-275/B-276 and M9/M10 are checked as next free at commit time.

### 16.13 As built: `WP23` (2026-12-02, implementation agent)

Branch `horizon-fix`, after merging `origin/main` (docs only; `b45f1f49`). Scratch: `~/scratch/horizon-fix/wp23/`
(`scripts/`, `out/{O,Ms,OMd,H}/`, `c0/`, `logs/`, `tr/`; `tree-J` holds the never-committed per-switch and trace
build). Evidence §10.16. No held-out set was played, traced, replayed or read: development only (harness 1–1,000,
the 24-seed matrix, clashes 1–4 and 7, XD 7,000,001–7,100,000).

- **Commits.** `0f8358ad` `D-H7o` (code and its tests); `63c65494` `D-H7m` (code and its tests); `ae645ce2` reverts
  `D-H7m` under S-H18; `40669c20` the integration tests of the kept rule. `D-H7n` was not built.
- **Arms.** H: `ac64b01c`'s crates (`final/bin/*-H`; development outputs `wp22/out/H`). O: `0f8358ad` (= the kept
  tree `40669c20`'s crates). OM: `63c65494`. M alone (Ms): `63c65494` with a scratch switch that skips `D-H7o`
  (`tree-J`, never committed). S: `main`'s `Solver` (`gapT7/out/S`).
- **`D-H7o` (kept; B-276 fixed).** As §16.5: `resolve_wall_body_pinch` now slides (`slide_along_wall`, the old body),
  then `bound_wall_slide` shortens a slide longer than `top_speeds[slot]` to that length along its direction,
  re-settled through the terrain probe (withheld if the probe moves it beyond the bound), and keeps the result only if
  `deepest_overlap` (the largest `min_d − d` over the body's CSR neighbours at `pre_pos`, any owner) is strictly
  smaller there than at the wall-settled position. Tests red on `b45f1f49`: `the_wall_corner_slide_is_bounded_by_top_speed`
  and `a_slide_that_deepens_another_overlap_is_withheld`, built from 7,065,557's traced tick 340 (`U17` and eight
  friends, the gap's corner terrain modelled directly); the old code slides 0.4600 to (23.4547, 25.6946), as traced.
  The existing slide test now gives its bodies a top speed of 1 (the bound would otherwise shorten its 0.8 slide).
- **`D-H7m` (built, reverted under S-H18; B-275 open).** Built as §16.3: buffers `backed`, `grounded`, `largest_ask`
  (`i128`) and `iteration_start` in `HorizonSolverScratch`; each cached pair carries its two asks (`overlap · w / 100`);
  `apply_cached_horizon_pair` ORs grounding and keeps the largest ask; `judge_backed` runs before every accumulation
  from iteration 2 (`fell_short_of_half_its_ask`, the half-step test on lengths after `jacobi_scale`); `A-2`'s tuple
  reads `backed`; `flag_readers` gained a fifth case so every wall reader's test also asserts it ignores `backed`.
  All §16.7 tests were written and were red where marked. It met every reproduced XD row by a wide margin but
  **missed the development `gap` row**: worst 0.10844 (seed 228, `w=1; r=0.625; n=21; v=0.1875; mixed=0`, tick 63,
  units 8–13; H 0.06899) against the registered `≤ 0.107` (H 0.10706, seed 759). Traced (`tr/t228.*`): both units are
  idle in the arrived crowd, and their `backed` judgement alternates between iterations: in the iteration after a
  body is backed its partners take its shares, so it has no ask, is not cancelled and is released; it is backed
  again one or two iterations later. The pair's overlap settles higher than under H. The alternation follows from
  the rule as specified (cancelled is judged afresh each iteration from that iteration's asks); a rule that kept a
  backed body backed would be a variant. Per S-H18 the rule is reverted, no constant tuned and no variant fitted.
- **`D-H7n` not built.** Its registered arm is O+M+N and its witness reads `backed`, `D-H7m`'s judgement; with
  `D-H7m` reverted an O+N arm (witness `held` only) would be a variant the amendment did not register. It also needs
  world state (`SteeringObstacle`) and a checksum/schema change. Left for an orchestrator decision.

**§16.8 A (reproduced rows).**

| Row | H | Bar | O (kept) | Ms (M alone) | OM | Verdict for the kept tree |
|---|---:|---|---:|---:|---:|---|
| XD `w=1` subset (9,860): scenes T7 > 0.15 | 29 (13 / 16) | ≤ 5 | **19** (13 / 6) | 9 (1 / 8) | 1 (1 / 0) | **misses** (S-H19) |
| Same: T7 > 0.10 | 146 | ≤ 146 | 129 | 28 | 6 | pass |
| Same: give-ups / completions | 362 / 60,451 (95 % [280, 446] / [59,021, 61,947]) | not worse | 378 / 60,440 (inside) | 353 / 60,465 | 344 / 60,475 | pass |
| Each rule alone on its subset | `mixed=1` 16; `mixed=0` 13 | strictly fewer | `D-H7o`: 6 | `D-H7m`: 1 | — | pass (both) |
| Development `gap` 1–1,000 | T7 holds, 0.107, 7 | holds, ≤ 0.107, ≤ 7 | holds, 0.107, 6 | holds, **0.108**, 7 | holds, **0.108**, 7 | O pass; M **misses** |

XD `w=1` worst: H 0.436, O **0.216** (7,070,239, `mixed=0`, a B-275 scene), Ms 0.282, OM 0.152. This is the
figure §16.10 asks to record for the kept tree (0.216); HZ-C2 is not played (below).

**§16.8 B (broad improvement), kept tree O against H.**
| Row | Bar | H | O | Verdict |
|---|---|---|---|---|
| Harness development 1–1,000, 13 families and the mirror | not worse; every moved scene listed | — | only `gap` moves (20 scenes, all `D-H7o`); 13 other files byte-identical; `gap` done 14,437 → 14,438, give-ups 7 → 6, deadlocks 6 → 6, `fo_move_max` 0.1071 → 0.1071 | pass |
| Harness verdicts (`--aggregate`, against `WP20`'s S) | none from holds to fails | 82 | 82 of 82 identical (`gap` T1 M1 0.55 → 0.54, inside H's [0.496, 0.600]) | pass |
| H-3 (`--permute 7`) | 0 of 14,000 | 0 | 0 | pass |
| Harness XD 7,000,001–7,010,000, 13 families | not worse; moved scenes listed | H run on `ac64b01c` (9 families new in `wp23/out/H/xd`, 4 from `WP22`) | only `gap` moves (95 scenes, all `D-H7o`); 12 families byte-identical to H; `gap` done 141,631 → 141,628 [140,411, 142,863], give-ups 126 → 131 [83, 175], deadlocks 54 → 55 [39, 70], worst T7 0.321 → 0.211 | pass |
| XD `enemy-press` completions (B-273) | against H's XD figure | 2,346 | byte-identical (2,346) | pass |
| XD `corner` `w=3; r=1` (3,358 scenes, B-272 ruling) | rate | 2 give-ups in 2 scenes | byte-identical (2 in 2) | pass |
| `cross`/B-220 guard | give-ups ≤ 22, `fo_move_max` ≤ 0.057 | 22, 0.057 | byte-identical | pass (`D-H7m`'s grounded-body traces moot: reverted) |
| Arrival guard (`D-H7n`) | — | — | not built | n/a |
| §14 rows: §14.11 A, H-S1/H-S2/H-S3, T9, F-1′/F-2′, B-192, battles 26–40, misses, `WP14` floors | as on development | — | matrix (1,464 runs) and both clashes byte-identical to H; harness files of every §14 row byte-identical save `gap` | pass |
| `WP18`'s four guards, `horizon_battle_checks_tests` | pass | — | pass (guards 1,156 s) | pass |
| B-241 meters (showcases default, 1–8; crowd 1–8) | not worse | Stage A′ H | byte-identical outputs | pass |
| C-0 callgrind, 11 rows | ≥ 55 projected | lowest 55.6 | lowest **55.8** (`showcase_canyon`, −0.42 % `Ir`) | pass |
| Release bench | ≥ 25 ticks/s | 53 | 30 (`showcase_canyon`, at load 25–38) | pass |
| Goldens | re-recorded once if moved; four builds | — | unchanged by `D-H7o`, pass on native debug/release and `wasm32-wasip1` debug/release; nothing re-recorded | pass |

**Verdict.** `D-H7o` is kept (B-276 fixed). `D-H7m` is reverted (B-275 open). The kept rules miss the XD `w=1` bar
(19 > 5), so under **S-H19 HZ-C2 is not played**; the figures go to the owner and Q0165 returns to (a) or (c). No bar
moved. Informative, not acceptance: OM's development harness, matrix and clashes are in evidence §10.16 so the
orchestrator can see what `D-H7m` does elsewhere.

## 17. Amendment 13 (orchestrator, 2026-12-02) — `D-H7m`'s Second Form: a Backed Judgement That Cannot Flip Within a Tick (`WP24`)

- **Author:** a planning agent for the orchestrator (charter §6, full plan: the change moves harness scenes,
  possibly matrix battles and goldens). **Branch:** `horizon-fix` after `ebb50cda` (kept tree: `40669c20`'s crates,
  rule `D-H7o` only).
- **When it applies.** Under Q0168's default ((b), one more round), `WP24` is built and measured on `horizon-fix`
  on development and XD seeds only. Nothing merges and no held-out set is played until the owner answers Q0168
  (§17.8). Under (a), §17.9.
- **Rests on** §16.3 (the first form, `D-H7m`), §16.13 (why it was reverted) and the `WP23` trace
  `~/scratch/horizon-fix/wp23/tr/t228.{out,err}` (development `gap` seed 228, ticks 55–63, units 8 and 13).
- **Not reopened.** §16.1's binding constraints, §16.8's bars and the forbidden sets stand unchanged. HZ-B2 stays
  spent. No prototype of the rule below was run before this amendment was written: the bars are fixed before any
  figure of it exists.

### 17.1 The traced mechanism: the first form negates its own evidence

In §16.3 a body *y* is backed for iteration *k* when, in iteration *k*−1, it was **cancelled** (net displacement
short of half its largest single-pair ask after Jacobi scaling) and **grounded**. `A-2` then gives *y* a 0 share in
every pair where it is the refused side. The trace of seed 228 (idle units 8 and 13 inside the arrived crowd, ticks
61–63) shows the consequence in every backed episode, not in one:

| Iteration | U13 (tick 63, as traced) | Effect |
|---|---|---|
| *k*−1 | ask 0.130, displacement (−0.006, +0.001): cancelled; grounded | judged backed for *k* |
| *k* | backed; **ask 0.000, count 0**; grounded false | `A-2` hands every share to the partners |
| *k*+1 | not backed (`fell_short_of_half_its_ask` returns false for ask 0); ask 0.132, moves +0.052 | released; yields again into the crowd |
| *k*+2 … | cancelled and grounded again | backed again three to seven iterations later |

The judgement's two inputs are measured on the share *y* is asked to take, and the judgement itself sets that share
to zero, so the evidence vanishes the iteration after it is acted on: a self-negating switch, which in a Jacobi
iteration produces a limit cycle instead of a fixed point. In tick 63 U13 is backed in 5 of its 25 judged
iterations and released in the iteration after each; the body yields in the iterations between, so the pair 8–13 settles nearer the
walker–idle regime than either regime's fixed point (seed 228's worst 0.069 under H, 0.108 under OM). Grounding
flips with it (U13 "grounded false" in iteration *k*), so no rule that re-judges either input each iteration is
free of the cycle. The defect is in the rule's form, not in seed 228's layout.

### 17.2 Survey of forms that cannot flip

1. **Latch for the rest of the solve (monotone active set).** Once backed in a solve, a body stays backed until the
   solve ends; a new body is admitted by §16.3's test from the previous iteration's buffers. This is the structure
   of *shock propagation* (Guendelman, Bridson and Fedkiw, "Nonconvex rigid bodies with stacking", SIGGRAPH 2003;
   Erleben, PhD thesis, 2005, ch. 6): bodies resting on the immovable ground are treated as immovable layer by layer
   for the rest of the step, so a stack's lower layers never take the push back. The set only grows, so the
   judgement terminates (at most *n* changes per solve) and cannot cycle. Propagation stays one body per iteration.
   Constants: none.
2. **Judge once, at a fixed iteration (e.g. the first).** No cycle, but no chain either: backing reaches one body
   per iteration and in the trace U13 is first judged backed at iteration 10 (tick 61), 7 (tick 62) and 6 (tick 63),
   so any judging iteration is a tuned constant, and iteration 1 sees nothing. Rejected.
3. **Release by the body's own test (active-set release on its own multiplier).** Keep re-judging, but measure
   "cancelled" on the share *y* would take without the backed transfer, so the transfer cannot erase it. It needs
   every pair's action computed twice (with and without `backed`) in the hot loop (C-0 risk), and it still releases
   through grounding, which the trace shows vanishing in the same iteration. Either it flips through grounding or,
   with grounding latched too, it is form 1 at twice the cost. Rejected.

(Carrying backed across ticks would be world state, checksummed and schema-bumped, and §16.3 excluded it; not
considered.)

**Chosen: form 1.** It removes exactly the traced feedback, adds no constant, buffer or pass, and keeps every
§16.3 property (judged from *k*−1's double buffers, order-independent, not carried across ticks, read only by
`A-2`). Its known cost is a bounded one: a body whose ground stops being held later in the same solve stays backed
until the tick ends (one tick of error), and is judged afresh next tick. §17.4's guards and §16.8's B rows decide
whether that cost is acceptable; it is not tuned.

### 17.3 Rule `D-H7m′`: a backed body is held for `A-2` until the solve ends

In Sub-Pass A, from iteration 2 of each solve, body *y* is backed in iteration *k* when it was backed in *k*−1, or
when both of §16.3's conditions held in *k*−1 (cancelled: `refused_by_terrain`'s half-step test on lengths;
grounded: an active contact with a body that is `fixed`, `holding`, `held`, `held_by_enemy`, `pinned` or backed).
`backed` is cleared at the start of each solve and is never released within it. `A-2`'s tuple is
`held || held_by_enemy || pinned || backed`; nothing else reads `backed`.

- **Why.** As §16.3: a body whose yield is undone by a body that cannot move cannot move either. Judging whether it
  can by the share it was last given turns that fact into an oscillation; within one tick the crowd's ground does
  not change in kind, so the judgement is made once per body per tick, as shock propagation does per step.
- **Owner rules (2026-11-29).** Unchanged from §16.3: holding and fixed bodies match before `A-2`; enemy pairs never
  reach it; a receiving attacker stays bounded by band admission and `restore_bands`.
- **StarCraft II basis.** As §16.3 (crowds pushed into a dead end stop compressing at the wall; observed, not
  sourced from 5.0.14 data).
- **Determinism and cost.** Integer only; an OR on `bool` buffers. The K-1 cache key changes at most once per body
  per solve (fewer recomputations than the first form). **Constants:** none.

### 17.4 Where in code

Start from `git revert ae645ce2` (restores `63c65494`'s first form and its tests exactly), then one change:

- `crates/sim_core/src/movement/solver/horizon_pass.rs`
  - `ContactSolver::judge_backed`: `backed[slot] = backed[slot] || (grounded[slot] && fell_short_of_half_its_ask(…))`;
    a backed body skips the test. Its rustdoc states the latch, the §17.1 mechanism and shock propagation.
  - `prepare_horizon_state`: `backed` cleared per solve (already in `63c65494`; asserted by a test below).
  - Module `//!`: "`backed` is `D-H7m′`'s, latched for the rest of the solve".
  - `CachedHorizonPair` (`ask_a`, `ask_b`), `apply_cached_horizon_pair` (grounding, largest ask), `jacobi_scale`,
    `fell_short_of_half_its_ask`, `A-2`'s `refused` tuple: as in `63c65494`, unchanged.
- `crates/sim_core/src/movement/solver/horizon_primitives.rs`: as in `63c65494` (`flag_readers`' fifth case).
- `crates/sim_core/tests/horizon_wp23_tests.rs`: `an_impassable_one_wide_gap_crowd_stays_within_t7` regains XD
  7,071,755 (`mixed=0`, mechanism A); `solver_is_unaffected_by_wp23` unchanged.

### 17.5 Tests

Red on the kept tree (`ebb50cda`) unless marked. "Red on `63c65494`" proves the test sees the §17.1 mechanism.

1. `a_backed_body_stays_backed_for_the_rest_of_the_solve` (**red** on the kept tree **and** on `63c65494`): a
   wall-held front, two touching idle friends behind it, walkers pressing in (the roles of tick 63, built directly,
   not loaded from seed 228); solves capped at `crowd_iterations` = 2, 3, … , 24 read `horizon.backed`; once a body
   is backed at cap *k* it is backed at every larger cap. If no directly built scene flips on `63c65494`, the
   implementer stops and reports (the mechanism would be misread), and does not adjust the scene to fit.
2. `a_backed_body_with_no_ask_left_is_not_released` (**red** on both): `judge_backed` with `backed` set, ask 0 and
   grounded false keeps it backed.
3. `backed_is_cleared_at_the_start_of_each_solve` (**red** on the kept tree): a second solve with the walkers removed
   starts and ends with no body backed.
4. `63c65494`'s tests, restored: `a_body_backed_by_a_wall_held_chain_hands_the_push_to_its_partner` and
   `backed_reaches_one_more_body_each_iteration_from_the_previous_iteration` (**red**), `a2_share_transfer_reads_backed`
   (**red**), the chain scene in `solve_horizon_is_bit_identical_across_body_permutations`, and the guards
   `a_sandwiched_idle_friend_is_still_parted`, `a_grounded_body_that_can_slide_still_yields`,
   `a_hold_position_friend_grounds_a_chain_and_never_moves`,
   `an_attacker_at_its_band_edge_grounds_a_chain_and_moves_only_in_band`,
   `an_enemy_limited_body_grounds_a_chain_and_no_enemy_moves` (green before and after). A guard that turns red under
   the latch is a stop under S-H22, not a test to edit.
5. Integration: `an_impassable_one_wide_gap_crowd_stays_within_t7` with 7,071,755 (**red**: 0.168 on the kept
   tree), `solver_is_unaffected_by_wp23`, `WP18`'s four guards, `horizon_battle_checks_tests`, and `D-H7o`'s tests.

No test asserts a figure of development seed 228: that scene is read only through §16.8 A's development `gap` row.

### 17.6 Arms and acceptance (registered now, before any build; development and XD only)

- **Arms.** **O**: the kept tree (`40669c20`'s crates; outputs `wp23/out/O`, already measured). **O+M2**: `WP24`'s
  tree. Every scene, battle or clash that moves from O to O+M2 is listed by family and assigned to `D-H7m′`
  (S-H16). H (`ac64b01c`) stays the reference of every "not worse" bar, as registered in §16.8. OM (`63c65494`,
  first form) is shown beside for information only.
- **Bars: §16.8 A and B, unchanged in every row and figure.** In particular:
  - XD `w=1` subset (9,860 scenes): scenes with T7 > 0.15 **≤ 5**; T7 > 0.10 ≤ 146; give-ups and completions not
    worse.
  - The rule alone on its subset: O+M2's `mixed=0` count strictly below 13 (H's and O's).
  - Development `gap` 1–1,000: T7 holds, worst **≤ 0.107**, give-ups ≤ 7.
  - Every §16.8 B row: harness development (13 families and the mirror, `--permute 7`, H-3 0 of 14,000), harness XD
    7,000,001–7,010,000, the `cross`/B-220 guard with a grounded-body trace for every moved `cross` scene, every §14
    row, matrix (1,464 runs) and development clashes with every moved battle traced, C-0 ≥ 55 projected (54–55
    recorded), release bench ≥ 25 ticks/s, goldens re-recorded once if moved, on the four builds, each first
    differing checkpoint traced to `D-H7m′`.
- The arrival guard of §16.8 B does not apply (`D-H7n` is not built, §17.7).

### 17.7 `D-H7n` is not re-enabled in `WP24`

`D-H7n` stays unbuilt. Reasons: it is optional (§16.4); it adds world state, a checksum schema change and moved
goldens; and a second rule on the same bars in the same round is the fitting risk the owner named (Q0168 (b)). Its
registered arm (O+M+N) would also measure two rules at once. If `D-H7m′` is kept, `D-H7n` may return only in a later
package of its own, planned by an orchestrator amendment after Q0168 is answered, with arm O+M2+N attributed against
O+M2 and a check not yet spent.

### 17.8 Stop rules (fixed in advance)

- **S-H22.** If O+M2 misses any §16.8 A row, worsens any §16.8 B family, turns a §17.5 guard red, or S-H20 withholds
  it, `D-H7m′` is reverted and B-275 stays open. **Nothing further is tried without the owner:** no third form, no
  constant, no variant; the figures go into Q0168.
- **S-H23.** HZ-C2 is played **only after the owner answers Q0168**, and then only as that answer allows:
  - (b): if `D-H7m′` is kept and §16.10's preconditions hold (built, §16.8 met, a verifier's package gate green, no
    code change afterwards), HZ-C2 is played once on the O+M2 tree with §16.10's bars. The `gap` count bar's worst
    is O+M2's XD `w=1` worst, recorded in evidence before HZ-C2. S-H17's consequence is unchanged.
  - (b) with S-H22 fired: HZ-C2 is not played; S-H19 stands.
  - (a) or (c): §17.9 or the owner's instruction.
- S-H2, S-H7 (as amended), S-H16, S-H17, S-H19 and S-H20 apply unchanged.

### 17.9 Under Q0168 (a)

Horizon merges with `D-H7o` (O). `WP24` then runs as a post-merge package on `main` as §16.11 describes: arm O is
`main`'s shipped Horizon, the bars and stop rules above apply, and HZ-C2 is the package's own check, played once
after the package meets §16.8. A miss keeps the package out of `main` and does not unship Horizon.

### 17.10 Work package and records

| WP | Scope | Branch | Size | Depends on | Done when |
|---|---|---|---|---|---|
| `WP24` | `D-H7m′` (§17.3–§17.5): revert `ae645ce2`, latch `backed` per solve, tests red first; measure O+M2 against §17.6; keep or revert under S-H22; `DESIGN.md` B-275 (fixed, or open with the figures); evidence §10.17 | `horizon-fix` (under Q0168 (a): a branch from `main`) | S | the running package gate on `ebb50cda`; Q0168's default (b) | §17.6 verdict tables recorded, the commit kept or reverted, a verifier's package gate green; HZ-C2 not played (S-H23) |

Evidence §10.17 records: trees and commits; that no held-out set was played, traced, replayed or read; the XD `w=1`
tail histograms for O, O+M2 and OM split by `mixed` and passability; seed 228's per-iteration `backed` trace on
O+M2 (one tick, showing no release); every moved scene, battle and clash with its rule; §17.6's verdict tables;
the C-0 table, the bench and the goldens' first differing checkpoints.

### 17.11 As built: `WP24` (2026-12-02, implementation agent)

Branch `horizon-wp24` from `horizon-fix` `f7a22ad4` (worktree `~/scratch/horizon-wp24-wt`). Scratch:
`~/scratch/horizon-fix/wp24/` (`scripts/` copied from `wp23/scripts/`, `out/M2/`, `logs/`, `tr/`; `out/O` and
`out/OMd` link to `WP23`'s outputs; `tree-T` was the never-committed trace build, removed). Evidence §10.17. No
held-out set was played, traced, replayed or read: development `gap` 1–1,000 and XD 7,000,001–7,100,000 only. HZ-C2
was not played.

- **Commits.** `1fd256e3` reverts `ae645ce2` (crates identical to `63c65494`; the integration test regains XD
  7,071,755); `7123f8b4` `D-H7m′`: `ContactSolver::judge_backed` skips a body already backed, so `backed` only grows
  within a solve (rustdoc states the latch, §17.1's mechanism and shock propagation; module `//!` and the field doc
  updated); `5678e4a8` reverts both under **S-H22**: the crates are the kept tree's again (`40669c20`, `D-H7o` only;
  `git diff f7a22ad4 5678e4a8 -- crates` is empty).
- **Tests (§17.5), written before the latch.** `a_backed_body_stays_backed_for_the_rest_of_the_solve` (an idle front
  at the wall `x = 2`, two touching idle friends, two walkers pressing in; `iterations` 2, `crowd_iterations`
  2 … 24) was **red on `63c65494`**: body 1 (the friend touching the front) backed at cap 5 and released at cap 6, the
  first directly built scene tried, not adjusted. `a_backed_body_with_no_ask_left_is_not_released` was red on
  `63c65494`; `backed_is_cleared_at_the_start_of_each_solve` passed on `63c65494` (red on the kept tree, which has no
  `backed`). Under the latch all three, `63c65494`'s tests and its five guards passed unchanged, as did
  `horizon_wp23_tests` with 7,071,755. The tests left with the rule in `5678e4a8`.
- **Trace (seed 228, tick 63, O+M2).** U13 is first backed at iteration 7 and stays backed through iteration 24
  while its ask and count keep changing (ask 0.098 → 0.013); no release. Seed 228's T7 is 0.038 (H 0.069, OM 0.108).

**§17.6 / §16.8 A (reproduced rows).**

| Row | H | Bar | O (kept) | O+M2 (`D-H7m′`) | OM (info) | Verdict for O+M2 |
|---|---:|---|---:|---:|---:|---|
| XD `w=1` subset (9,860): scenes T7 > 0.15 | 29 (13 / 16) | ≤ 5 | 19 (13 / 6) | **0** (0 / 0) | 1 (1 / 0) | pass |
| Same: T7 > 0.10 | 146 | ≤ 146 | 129 | **5** | 6 | pass |
| Same: give-ups / completions | 362 / 60,451 (95 % [280, 446] / [59,021, 61,947]) | not worse | 378 / 60,440 | 381 / 60,435 (inside) | 344 / 60,475 | pass |
| The rule alone on its subset (`mixed=0` > 0.15) | 13 | strictly below 13 | 13 | **0** | 1 | pass |
| Development `gap` 1–1,000: T7 holds, worst, give-ups | holds, 0.107, 7 | holds, ≤ 0.107, **≤ 7** | holds, 0.107, 6 | holds, 0.082, **10** | holds, 0.108, 7 | **misses (give-ups)** |

XD `w=1` worst: H 0.436, O 0.216, **O+M2 0.126** (7,072,618, `w=1; r=0.5625; n=23; v=0.125; mixed=0`), OM 0.152.

The miss: development `gap` give-ups 10 against the registered ≤ 7 (deadlocked 6 → 10, completions 14,438 →
14,434; 819 of 1,000 scenes move from O). Scenes that gain give-ups against O: 175, 181, 344, 361, 481 (×3), 740,
782 (×2), all two- or three-wide passable gaps (`w=2; r ≥ 0.75` or `w=3; r=1`); scenes that lose them: 165, 237,
325, 568, 738. The first form had the same direction on 361 and 782 (OM 7 in all).

**Verdict.** `D-H7m′` misses a §16.8 A row, so under **S-H22** it is reverted (`5678e4a8`) and **B-275 stays open**.
§16.8 B was not measured on O+M2: S-H22 fires on an A row alone, and a reverted rule moves no B family. No constant
was tuned, no third form or variant tried; the figures go to the owner in Q0168. `D-H7n` stays unbuilt (§17.7).
**HZ-C2 is not played** (S-H23: S-H22 fired; S-H19 stands). Goldens are untouched (the kept tree's code).


## 18. Amendment 14 (orchestrator, 2026-12-04) — B-292: Rear Attack-Movers Walk Away Behind Their Own Firing Line; Call for Help to Scanning Allies and the Firing-Line Cap by Closure Attribution (`WP25`–`WP29`)

- **Author:** a planning agent for the orchestrator (charter §6, full plan: the change moves battle outcomes,
  goldens and the showcase storyboard). **Branch:** a package branch from `main` (`914f4072` or later). Horizon is
  `main`'s shipped movement since `8e541a4a` (Q0168 (a)), so this is a post-merge package as §16.11 and §17.9
  describe one: arm M is `main`'s Horizon; `Solver` stays selectable, and its movement byte-identical (S-H7 as
  amended; the call-for-help rule of §18.4 is pipeline-independent and is measured on `Solver` too, §18.6).
- **Reported by** the owner: in the showcase video, units walk away from the battle although they have a more
  direct line to it. The owner added (2026-12-04) that the second row should be informed by StarCraft II's call for
  help: a struck front-row unit recruits nearby allies that are idle or on attack-move to acquire its attacker.
- **Evidence** (scratch, never committed): `~/scratch/detour/` — `detour_probe.rs` (per tick, per armed mobile unit:
  position, velocity, order, target, straight-line passability to target, order point and enemy centroid, movement
  memory, funnel), `instrument.patch` (`DBGW` in `MotionDraft::walk`, `DBGH` in `horizon_step`), `analyze.py` (away
  runs), `excess.py` (walked against progress), `map.txt` (disc passability at r = 0.375), and the logs `h5816.txt`
  (Horizon at `5816e99d`), `h5816_dbg.{txt,err}` (the same, instrumented), `s5816.txt` (`Solver` at `5816e99d`),
  `c6118.txt` (`c6118ea0`, before Horizon shipped; identical to `s5816.txt` in the window) and `hmain.{txt,err}`
  (`main`). Game data: `~/scratch/combat_wp3_data/` (the 5.0.14 XML used by the combat plans); wiki mirror
  `~/scratch/sc2-wiki/sc2mapster/` (`INDEX.tsv`).
- **Not reopened.** §16.1's binding constraints, the owner's movement rules (2026-11-29) and the forbidden sets
  stand. B-275 is untouched and HZ-C2 stays reserved for its fix (§17.9).

### 18.1 What the trace shows

`scenarios/showcase.ron`, the lane fight. Player 0 stands west of a plateau whose west face is the disc-passability
column x ≈ 25.5 (y 27–35) and whose north edge runs along y ≈ 35; player 1 is north of that edge at y ≈ 37–38. Player
0's firing line (pulse bots #9, #10, rhinos #12, #13; `AttackTarget`, `slot=true`) stands at y ≈ 32–33, x 22.7–25.5.
Behind it, pulse bots #7 and #8 are on `AttackMove (52.5, 52.5)` with no target: the nearest enemy is about 7 away
and scan range is 5.5. Their next funnel waypoint is the plateau's north-west corner (25.6, 35.1); the route goes on
to (34.6, 52.2).

| Ticks (`5816e99d`) | Unit | `walk` | Barrier kind | Desired bearing | Chosen bearing | Turn | Motion |
|---|---|---|---|---:|---:|---:|---|
| 345–378 | #7 | `Standard` | hard (1 wall segment) | 62°–84° | −41° to −75° | 103°–159° | backs south-east along the wall face, 2.0 units |
| 345–381 | #8 | `Standard` | hard (1 wall segment) | 66°–84° | −63° … 178° | 136°–180° | backs south, then turns west |
| 383–401 | #7 | `Standard` | hard | 65°–82° | 142°–159° | 60°–94° | walks west |
| 404–449 | #7 | `Standard` | allied attackers only | 45°–62° | 115°–172° | 63°–122° | walks west behind the line, 4.3 units |
| 351–382 | #11 (chase of #18) | `None` (pursuit) | hard | 13°–87° | 165°–177° / −43° to −51° | 90°–160° | chases round the corner, away from the fight |
| 387–408 | #11 (`AttackMove`) | `Standard` | hard, then allied | 52°–79° | 165° | 86°–113° | walks west |

In every row `max_turn = 29_127` (`HORIZON_MAX_TURN`, ~160°). `DBGW` shows `route_len` 4–13, `open_field=false` and
`clear5=false` for all three: the plateau face is about 1.2 from them. The motion is the steering's own choice (the
chosen bearing is the logged velocity's direction), not a contact push. #7 and #8 stand within about 2 of the struck
front row throughout, and no call for help reaches them: `alert_idle_allies` answers only allies whose front order
is empty or `Idle` (§18.3).

Figures, ticks 340–450, P0 pulse bots (*d*: distance to the enemy army centroid):

| Unit | H (`5816e99d`): walked / net, *d* start → end | M (`main`) | `Solver` (`5816e99d`) |
|---|---|---|---|
| #7 | 9.98 / 4.54, 7.50 → 8.28 | 1.12 / 1.07, 7.42 → 5.80 | 0.66 / 0.30, 7.29 → 5.99 |
| #8 | 7.51 / 3.79, 7.27 → 7.24 | 3.63 / 3.24, 7.38 → 6.53 | 4.58 / 3.36, 7.99 → 6.93 |
| #11 | 9.82 / 5.67, 6.80 → 7.62 | 6.39 / 4.24, 6.81 → 7.36 | 0.00 / 0.00 |
| #4 | 5.61 / 4.71, 8.74 → 6.50 | 6.54 / 5.66, 8.68 → 7.71 | 4.55 / 2.35, 9.45 → 6.59 |
| #5 | 3.91 / 3.39, 8.05 → 6.31 | 5.63 / 4.56, 8.01 → 6.84 | 3.63 / 2.79, 8.71 → 6.67 |

`analyze.py` (8 ticks, 1.0 away) finds runs for H #7 (t353–379, 1.62 away, straight line passable 27/27) and H #8
(t347–368, 1.69); none on M, `Solver` or `c6118ea0`. On M the pattern is weaker and moves to other units (#4, #5
walk 5–6 west for under 1 unit of progress; #11 ends 0.55 farther away). Sum of the away-projections of own steps,
ticks 330–460: H #7 2.46, #8 1.76, #11 1.52; M #4 1.00, #11 1.07; `Solver`'s largest 0.70 (#13, a rhino). The
centroid distance itself also jumps when enemies die, so the bars of §18.6 use the away-projection, not *d*. Minor
and separate: P1 #23 rocks about 0.5 at the plateau corner (§18.8).

### 18.2 Why `WP9` gated the firing-line cap, and what the gates protect

`WP9` item 3 (§10, "Fix Battle 31 Firing-Line Lateral Runaway") specified the cap on three conditions:
`is_attack_move` (unengaged `AttackMove`, or `AcquireMove` follow), an allied attacker shadow, and **no** hard shadow
(wall segment, enemy, Hold Position / immobile / structure ally, higher-priority anchored ally). It specified no
route-length or wall-distance gate. The build (`3cc363b0`) introduced `engaged_ally_assist_goal` and its predicate
`open_field_attack` (route ≤ 1 leg and no terrain within radius + `HORIZON_ASSIST_CLEAR_MARGIN`), and set
`AttackWalkMode::LineCap` only under that predicate with no assist goal. The first two gates belong to the
**assist**, and the cap inherited them:

1. **Route ≤ 1 (last leg).** The assist replaces the walker's goal by a sideways point (an engaged ally's target).
   On a multi-leg route that would pull the walker off a funnel that rounds terrain, toward a point it may not reach
   directly. The gate protects the route, not a turn.
2. **Open field (no terrain within r + 5).** `HORIZON_ASSIST_CLEAR_MARGIN`'s doc: in a corridor or on a ramp
   (`deep-queue`, battle 40's crest) "its only way in is its own approach axis", so a sideways goal is wrong there. A
   property of the sideways goal, again.
3. **No hard shadow (the plan's own condition).** This is the gate that protects genuine wall-rounding: when the way
   to the waypoint is round a wall, a corner, a Hold Position line or an enemy, a turn beyond 60° may be the only
   way forward. `HORIZON_MAX_TURN`'s doc names those cases (wide wraps round Hold Position barriers and firing ranks;
   rejecting the ~180° corridor dead end, `E2-T5`).

No `WP9` evidence row measured the cap with gates 1 and 2 removed. Gate 3 is too coarse: it asks whether a hard
shadow is **present** anywhere in the scan, not whether the hard shadows are what **close** the way forward. In
§18.1 a wall segment inside the wall lookahead (the plateau face, parallel to the walker's path) marks the barrier
hard while the forward cone toward the waypoint is closed only by the firing line, and the walker gets 160° and
backs off along the wall. Removing gates 1 and 2 alone would fix only the "allied attackers only" rows (#7, ticks
404–449), not the backing (345–381) or the chase (#11).

### 18.3 StarCraft II 5.0.14: the call for help, from the game data

Read in `~/scratch/combat_wp3_data/` (the 5.0.14 XML the combat plans cite) and the sc2mapster wiki mirror.

| # | Finding | Source |
|---|---|---|
| D1 | The template of weapon damage, `DU_WEAP`, sets `ResponseFlags` `Acquire` 1 and `Flee` 1 and `SearchFlags` `CallForHelp` 1; `DU_WEAP_MISSILE` and `DU_WEAP_SPLASH` inherit it, so every weapon damage effect built on it calls for help | `core/EffectData.xml` 121–130 |
| D2 | The area-search template of weapons, `EA_WEAP`, sets `SearchFlags` `CallForHelp` 1 | `core/EffectData.xml` 81–83 |
| D3 | Exceptions switch it off explicitly (e.g. the Baneling's friendly-structure and friendly-unit damage) | `liberty/EffectData.xml` 1074, 1775 |
| D4 | A unit's `Response` (what it does when struck by an effect with response flags) defaults to `Acquire` | `core/UnitData.xml` 32 |
| D5 | Workers and the Overlord answer `Flee` instead (SCV, Probe, Drone, MULE, Overlord, Overseer); dummies and the Interceptor `Nothing` | `liberty/UnitData.xml` 4727, 3066, 7035, 1960, 7359, 7482, 3548; `core/UnitData.xml` 89 ff. |
| D6 | `ResponseFlags`: "what response occurs depends on the Behavior – Response field of the target unit; Acquire: the unit will acquire the attacker" | sc2mapster "Data/Effects/Damage", Effect – Response Flags (mirror `Data__Effects__Damage.wikitext` 194–199) |
| D7 | `CallForHelp` search flag: "causes enemy units hit by the attack to recruit nearby units to help kill their attacker" | sc2mapster "Data/Effects/Search Area" (mirror 109) |
| D8 | The recruits answer through **weapon acquisition**: the weapon field "Acquire Call For Help Filters: filters for determining what nearby units are alerted to the target for acquisition" | sc2mapster "Data/Weapons/Legacy" (mirror 18–20) |
| D9 | Acquisition runs only for a unit that is **scanning**: idle (stopped), attack-move / scan-move, hold position and patrol scan; a plain move and directly ordered single-task abilities do not | sc2mapster "Data/Validators/Unit Scan" (mirror 11–21) |
| D10 | **The radius is not in the data copies.** It is an engine or gameplay-data constant (`GameData.xml`), which this project does not hold; a forum recollection ("default was 4, then changed to about 1"; "only from splash") is secondary, contradicts D1 and is not used | sc2mapster forum thread 155060 "Do StarCraft 2 units call for help?" (now unreachable; search snippet only) |

**Decision (`D-H7r`, §18.4).** A struck unit calls for help (D1, D2); allies that **can acquire by themselves**
answer (D8, D9): those with an empty or `Idle` queue, on `AttackMove`, or on a Scan Move (`Follow` of kind
`AcquireMove`) — the states this project's acquisition already classes `Engagement::Seek` — and that have no target
yet. Hold Position scans too, but a holder never moves and normal acquisition already gives it any enemy in weapon
reach, so it is not recruited to a target it cannot reach (the project has no Patrol order). An answering
attack-mover keeps its order: the attack goes in front of it and the attack-move resumes when the attack ends, as
acquisition does today (`engage`, plan `2026-11-26-follow-order` D-6) — the current code's `order_queue.clear()` is
right only for an idle unit. Units whose archetype would `Flee` (harvesters, the helpless) keep today's flight.
**Radius: unchanged at 5** (`CALL_FOR_HELP_RADIUS_SQ`), because D10 leaves no sourced value; **B-13 stays open for the
radius** and is restated with D1–D10 (the *who answers* half of B-13's call-for-help item is resolved by this
amendment, the *how far* half is not). The owner's description agrees with D1, D6–D9; its "idle or on Attack-Move"
is the data's scanning set less Hold Position, which is the decision above.

**Basis flagged (§16.1 item 3).** D8–D9 are the wiki's account of the editor, not engine source; that recruits answer
only when scanning is inferred from D8 + D9 and the owner's description, not observed in 5.0.14 directly.

### 18.4 Geometry, StarCraft II movement, and the rules

**Detour ratio.** A walker stepping at angle θ off the bearing to its waypoint makes progress cos θ per unit walked,
so walked ÷ progress = 1 / cos θ: at most 2 for θ ≤ 60°, unbounded at 90°, negative beyond (each step increases the
distance to the waypoint). A detour is worth its length only round an obstacle that will still be there: terrain, a
Hold Position line, an enemy body wall. A firing line of allies is **transient**: it advances or opens as soon as its
targets die or move, and the walker behind it is a few units from scan range. Walking away from a transient blocker
trades certain distance for a gap that may close; waiting, or stepping round its end on a forward diagonal, does not.
That is `HORIZON_FIRING_LINE_MAX_TURN`'s stated meaning (wide enough to step round the line's end, narrow enough
never to turn back along it), so the cap reuses it; no constant is added or retuned (§14.1 item 2).

**Attribution.** Which shadows close the forward cone decides the case. If the hard shadows alone (walls, enemies,
ground-holders, higher-priority anchored allies) leave a bearing within 60° of the waypoint, terrain does not require
a wide turn and allies close the cone; if the hard shadows alone close the whole cone, the waypoint lies round an
obstacle that will stay, and the wide turn is the legitimate wall-rounding turn — toward the waypoint the route
chose, never away from the fight by the walker's own choice.

**StarCraft II movement.** Pathfinding plans on terrain and structures only; units resolve one another by local
avoidance and pushing, with push priority deciding who gives way. Not readable from 5.0.14 data, so stated as
observed behaviour and secondary sources, flagged (§16.1 item 3):
- Attacking, holding and patrolling units block a pusher; idle ones are pushed aside (sc2mapster data forum, "unit
  bumps into oncoming unit making it stop", thread 187903; an editor description, secondary).
- Being stuck behind allied units is treated by Blizzard as a pathing defect fixed by push priority, not by detouring
  (patch 5.0.15 notes: Thor and Siege Tank allied push priority raised to help them path "when surrounded by many
  small friendly units"; the Ultralisk "stuck behind allied units"; cited for the 5.0.14 behaviour it describes).
- Rear ranged units on attack-move press in behind their front rank and slide along it to its ends (why players
  pre-spread into a concave); they do not walk several units back or sideways out of the fight. Observed play.
- A recruited unit "still has to route around the front row to get into weapon range" (the owner's description):
  the call for help gives it a target; how it walks there is the pursuit's steering, which is where `D-H7q` applies.

The owner's contact rules encode the same picture: allies nudge an attacker only within its weapon band, so a rear
walker cannot push through the firing line (2026-11-29).

#### Rule `D-H7r` (required; fix 1): call for help reaches every ally that can acquire by itself

In `target_acquisition.rs` `alert_idle_allies` (renamed `call_for_help`; its rustdoc cites D1–D10): an ally within
the radius answers when it is alive, not hidden, mobile, not holding, has no `current_target`, its front order is
`Engagement::Seek` (empty, `Idle`, `AttackMove`, `Follow { kind: AcquireMove }`), and a weapon of it can strike the
attacker (as today). It is committed through `engage_remembering` (so an attack-mover keeps its order behind the
attack and Horizon's `left_target` bookkeeping applies), not by clearing its queue. The victim's own response and the
helpless flight are unchanged; a same-owner attacker still calls nobody. Radius and the set of calling effects are
unchanged. Integer only; the loop over entities is the existing one (no new allocation, the scratch vector reused).
Pipeline-independent: it changes `Solver` battles too, so CS = S is re-established per §18.6 item 3.

#### Rule `D-H7p` (required; fix 2): the firing-line cap by closure attribution, for unengaged attack-movers

In `horizon_step`, for a walker with `attack_walk.is_active()` (unengaged `AttackMove`, `AcquireMove` follow) and at
least one allied shadow in the scan (a body classed `record_allied`), the turn limit is
`HORIZON_FIRING_LINE_MAX_TURN` unless **the hard shadows alone** (the wall segments and every body shadow classed
`record_hard`) leave no bearing within `HORIZON_FIRING_LINE_MAX_TURN` of the desired bearing; then it is
`HORIZON_MAX_TURN`. Route length and wall distance are not read. Under the cap, `closest_angle_with_margin`
returning `None` keeps `WP9`'s fallback (zero step when touching an allied front ahead or a heading is active;
otherwise the boxed throttle along the desired direction).
- **`locomotion.rs`.** `AttackWalkMode::LineCap` is no longer derived from `open_field_attack`: any unengaged
  attack-move without an assist goal is `LineCap`; with an assist goal it stays `Standard` (the assist and its gates
  are unchanged, §18.2 items 1–2). The choice between the two limits moves into `horizon_step`, where the shadows are
  known.
- **Equivalent statement.** A walker with no target in scan range whose forward cone is closed only by allied
  attackers takes no step that increases its distance to its waypoint (every capped bearing has cos ≥ ½) and waits
  rather than detours.
- **Queued, not stalled.** A capped walker waiting behind an allied attacker is queued by D-4 (`friend_holds_ahead`
  counts anchored friends; an engaged friend is anchored). `WP25` asserts this with a test; if it does not hold, the
  implementer stops (S-H24) and does not widen the exemption.
- **Cost.** The hard-only test runs only when both an allied and a hard shadow are present and the walker is in
  scope: one more `FreeArcList::subtract_intervals` over the hard-tagged subset (each `ArcInterval` pushed by
  `cast_single_body_shadow` gains a `hard` tag in the scratch; wall shadows are hard by construction). No allocation,
  integer only. **Constants:** none new; the docs of the two constants gain one sentence each naming the attribution.

#### Rule `D-H7q` (fix 2, second part; kept or reverted on its own): the same attribution for a pursuer out of reach

In the pursuit walk (today `attack_walk: AttackWalkMode::None` at the chase's `HorizonContext` in `locomotion.rs`), a
pursuer whose target is outside its weapon reach applies `D-H7p`'s test with the same constants. A pursuer with a
frontier gap point steers to that point, so its desired bearing is the frontier's choice and the cap bounds only the
detour off it. This covers #11's chase and every recruit of `D-H7r`, which becomes a pursuer of an attacker beyond
its scan range. It is measured against the tree without it (S-H27).

### 18.5 Tests (red first where marked)

`crates/sim_core/src/target_acquisition.rs` test module (`D-H7r`):
1. `an_attack_moving_ally_answers_a_call_for_help_and_keeps_its_attack_move` (**red** on M): an ally on `AttackMove`
   2 from a struck unit, the attacker 7 away; after the hit its queue is `[AttackTarget { Acquired }, AttackMove]`
   and `current_target` is the attacker.
2. `a_scan_move_follower_answers_a_call_for_help` (**red** on M).
3. Guards (green before and after): `an_engaged_ally_keeps_its_target_on_a_call_for_help`,
   `a_moving_ally_does_not_answer_a_call_for_help` (plain `Move`), `a_holding_ally_is_not_recruited`,
   `an_ally_beyond_the_call_radius_does_not_answer`, `a_harvester_flees_rather_than_answers`, and the existing
   same-owner and hidden-unit tests.

`crates/sim_core/src/movement/horizon.rs` test module (`D-H7p`, `D-H7q`; scenes built directly, not loaded from the
showcase):
4. `a_rear_attack_mover_beside_a_wall_does_not_back_off_from_its_firing_line` (**red** on M): a wall face parallel to
   the desired bearing within the wall lookahead, three allied attackers across the bearing ahead, the walker behind;
   the chosen bearing is within 60° of desired, or the step is zero.
5. `a_rear_attack_mover_on_a_multi_leg_route_is_capped` (**red** on M, through `MotionDraft::walk`): no wall, a route
   of three legs; `attack_walk` is `LineCap`.
6. `a_wall_that_closes_the_forward_cone_keeps_the_wide_turn` (green before and after): a wall across the desired
   bearing spanning ±60°, allies elsewhere; the step turns beyond 60° toward the free side; the ~180° corridor dead
   end is still rejected.
7. `a_hold_position_line_keeps_the_wide_wrap` (green before and after).
8. `a_capped_attack_mover_waiting_behind_an_attacker_is_queued_not_stalled` (green, guard): 200 ticks behind an
   engaged ally, no `NoProgress` outcome, the order kept.
9. `D-H7q`: `a_pursuer_out_of_range_behind_its_firing_line_is_capped` (**red** on the tree without it).
10. Integration (`horizon_battle_checks_tests.rs`): `WP9`'s battle 31 guard and the S03/S09 tests the assist exists
    for, unchanged.

No test asserts a figure of the showcase scene or of any harness seed.

### 18.6 Arms and acceptance (registered now, before any build; development seeds only)

**Arms.** **M**: `main`'s Horizon at the branch base. **M+R**: `D-H7r` alone (fix 1). **M+C**: the cap alone, `D-H7p`
with `D-H7q` (fix 2; **M+P** without `D-H7q` is run for `D-H7q`'s attribution). **M+R+C**: both. For information:
**H** (`5816e99d`'s Horizon), **S** (`Solver` at the base) and **S+R** (`Solver` with `D-H7r`). "Not worse" is
§16.8's: no harness verdict from holds to fails, point figure no worse than the reference or inside its 95 %
bootstrap interval. Fix 1 is judged against M, fix 2 against M, both against M.

1. **The showcase detour**, measured with `detour_probe.rs` on every arm (M+R, M+C, M+R+C, and M, H, S beside them),
   over the lane fight (first shot to the lane fight's last death):
   - `analyze.py` (8 ticks, 1.0 away) finds **no** run for any armed unit;
   - for every armed unit, the sum of the away-projections of its own steps taken under attack-move without a target
     or under pursuit out of weapon reach is **at most its body diameter** (2 × `terrain_radius`; 0.75 for a pulse
     bot): one neighbour's push-out is the displacement contact may legitimately cause;
   - reported, not barred: walked / net and *d* start → end for every armed unit (ticks 340–450 and the whole
     fight), beside §18.1's table, and the ticks at which each rear unit first gets a target. Unit ids may change
     roles; the bars apply to all units, not to #4, #5, #7, #8, #11.
   - **Which arm must meet it:** M+R+C (the shipped combination). M+R and M+C are measured and reported against the
     same bars; neither alone is required to meet them (§18.1: #11 detours with a target, so R alone cannot; C alone
     may). If M+R+C misses and one single arm meets them, S-H25 decides.
2. **Harness, development 1–1,000**, all 13 families and the mirror, `--permute 7`: give-ups, deadlocks, stuck-with-
   room, completions, known answers, in slot, `fo_move_max` not worse than M; T1 M1/M1-hi inside M's interval; H-3
   0 of 14,000. **Harness XD 7,000,001–7,010,000**, all 13 families: the same rows. Each fix's own arm meets these
   on its own, and M+R+C meets them. Every moved scene is listed with its family and attributed to `D-H7r`, `D-H7p`
   or `D-H7q` by the per-rule arms.
3. **Matrix** (1,464 runs, the 24 development seeds) and **clashes 1–4 and 7**, on each arm: no new time-out where M
   resolves; battles missing their expected outcome not above M's count; every moved battle traced to a rule. A
   winner flip is restated as a close-battle shift from movement (charter §8, owner rule 2026-11-24) with a trace
   showing the units still engage reachable targets; a flip whose trace shows stalling, wandering or a unit not
   engaging a reachable target is a defect (S-H25). `D-H7r` also moves `Solver`: S+R is run on the matrix and
   clashes, each moved `Solver` battle traced to `D-H7r`, and CS = S re-established as CS(R) = S+R (S-H7 as amended:
   the pipelines must differ only by Horizon's movement).
4. **Battle 31's original runaway stays fixed:** 0 time-outs on the 24 development seeds, `WP9`'s guard green, and in
   the probe on development seed 2 no rear unit turns beyond 90° off its waypoint while its barrier is allied
   attackers only.
5. **Speed:** C-0 callgrind, 11 rows, every row **≥ 54** projected ticks/s (owner ruling 2026-12-01) on M+R+C; release
   bench ≥ 25 ticks/s.
6. **Goldens and pins:** re-recorded **once**, after the last kept rule, proved on the four builds; each first
   differing checkpoint traced to `D-H7r`, `D-H7p` or `D-H7q`. Every pinned expectation that moves
   (`matchup_matrix.ron` claims, `horizon_battle_checks_tests` known answers, call-for-help and acquisition tests)
   is restated with its trace, never loosened silently.
7. **Showcase storyboard:** `showcase take --take battle` completes on radv (GPU lock per command), and each scene
   (`clash`, `march`, `assault`) still shows what its caption says. If the lane fight's end or winner moved, the take
   is re-timed under a short note as B-285 did (scene frame counts and follow targets only); the evidence records
   the new scene ticks.
8. Clippy, C3, C8, C10–C14 green.

**Forbidden:** HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, Amendment 6's sets, 500,001–500,016, and HZ-C2's showcase and
crowd seeds (3,025–3,048, 3,057–3,064) are not played, traced, replayed or read. HZ-C2 stays reserved for B-275
(§17.9). This package registers no held-out set; its acceptance is on development seeds and XD, as the owner's
report concerns a development scene. If the orchestrator wants a fresh check it registers a new set, checked unused
by `git grep` over every branch, in an orchestrator note **before** `WP26` is built.

### 18.7 Stop rules (fixed in advance)

- **S-H24.** If `WP25` finds that at the registered ticks of §18.1 (#7 345–378, #8 345–381, #11 351–382) the hard
  shadows alone leave **no** bearing within 60° (the backing would then be a wall-rounding turn and §18.2's diagnosis
  wrong), or test 8 fails on M, the implementer stops and reports; no other closure test is tried.
- **S-H25.** A rule whose own arm worsens a §18.6 item 2 family, adds a time-out or a broken behaviour in item 3, or
  breaks item 4 is reverted and B-292 stays open for its part. If M+R+C misses item 1 while every rule's own arm is
  clean, the figures go to the orchestrator with the per-arm table; nothing is tuned. No constant is added or tuned,
  no variant fitted to a scene; a variant needs a new traced mechanism in an orchestrator amendment.
- **S-H26.** A rule taking a C-0 row below 54 with no bit-identical speed-up restoring it is withheld.
- **S-H27.** `D-H7q` is kept or reverted on its own (M+C against M+P, then in M+R+C); its revert does not reopen
  `D-H7p` or `D-H7r`.
- **S-H28.** If `D-H7r` moves a matrix battle under `Solver` into a time-out or a missed expectation that a trace
  shows as broken behaviour (a recruit chasing beyond its leash, a harvester recruited), `D-H7r` is reverted; the
  radius is never changed to pass a figure (it stays B-13's).
- S-H7 (as amended) and S-H16 apply unchanged.

### 18.8 Out of scope: the corner rocking (B-293)

P1 #23 rocks about 0.5 at the plateau corner (ticks 404–414 and 425–435 at `5816e99d`, `AttackTarget` #13, straight
line impassable): its chase goal alternates between two funnel waypoints on alternate ticks. It is a goal-selection
hysteresis defect of the pursuit's funnel, not a steering cap or a call for help; its displacement is below a body
diameter and it does not leave the fight. It is registered as **B-293** and not fixed here; `WP26`–`WP29` record
whether it moves.

### 18.9 Work packages

The two fixes are separable and are built and measured in this order: call-for-help scope first, then the cap.

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP25` | Scratch probe and instrumentation on M (from `~/scratch/detour/`, never committed): the hard-only cone test at §18.1's ticks (S-H24); call-for-help events per tick in the lane fight (who is struck, who is in radius, their orders); baselines M, H, S for §18.6 item 1; tests 1–9 written, the red ones red on M | S | this amendment on `main` | baselines in evidence; S-H24 not fired |
| `WP26` | Fix 1, `D-H7r` (§18.3–§18.4): `call_for_help` with the scanning set and `engage_remembering`; tests 1–3; arm M+R on §18.6 items 1–3 (S+R on the matrix and clashes), keep or revert (S-H25, S-H28) | S | `WP25` | per-arm table recorded; commit kept or reverted |
| `WP27` | Fix 2, `D-H7p`: `hard` tag on arc intervals, hard-only test in `horizon_step`, `LineCap` decoupled from `open_field_attack`; constant and `AttackWalkMode` docs; tests 4–8; arm M+P | M | `WP25` (independent of `WP26`'s outcome; built on a tree without `D-H7r` so M+P and M+C are measured alone) | per-arm table recorded |
| `WP28` | Fix 2, `D-H7q` and test 9; arm M+C against M+P (S-H27); then the combined arm M+R+C (or whichever rules are kept) on all of §18.6 | S | `WP26`, `WP27` | combined verdict table; commits kept or reverted |
| `WP29` | Goldens and pins re-recorded once (§18.6 item 6); storyboard take on radv and re-time if needed (item 7); `DESIGN.md` B-292 (fixed, or open with figures), B-13 restated (who answers resolved, radius open), B-293 restated; evidence §10.18; a verifier's package gate green | S | `WP28` | records on the branch, package gate green |

Evidence §10.18 records: trees and commits; that no held-out set was played, traced, replayed or read; §18.1's table
re-measured on every arm (M, M+R, M+P, M+C, M+R+C, H, S, S+R); the hard-only cone trace at the registered ticks; the
call-for-help events of the lane fight; every moved harness scene, battle and clash with its rule; the restated
winner flips with traces; C-0, bench and the goldens' first differing checkpoints; the storyboard's scene ticks.

### 18.10 As built (Amendment 14)

Implementation agent, 2026-12-04; evidence §10.18. Development seeds only; no held-out set played, traced, replayed or
read; XD not played (every rule's arm fired S-H25 on item 3 before it).

- **`WP25`.** S-H24 not fired: at all 103 horizon steps of the registered ticks (#7 345–378, #8 345–381, #11
  351–382, instrumented `5816e99d`) the hard shadows alone leave a bearing within 60°; test 8 passes on M. Baselines
  M, H, S and the lane fight's call-for-help events on M recorded (no ally answers on M; the scanning set would have
  answered 186 times).
- **`WP26` (`D-H7r`), built `a2180baf`, reverted `01a8ffcd` (S-H25).** As written: `alert_idle_allies` became
  `call_for_help`; an ally answers when alive, not hidden, mobile, not holding, with no `current_target`, its front
  order `Engagement::Seek` and a weapon that strikes the attacker; committed through `engage_remembering`; the victim's
  own response, the flight, the radius and the calling effects unchanged. Arm M+R: harness byte-identical but the
  mirror; matrix adds seven time-outs where M resolves (battle 31 seeds 4, 5, 10, 14, 17, 20; 33 seed 7), breaking
  item 4. Trace: units freed by a recruit's kill finish their attack-moves out of each other's scan range and idle to
  the clock. Showcase: M+R alone misses item 1 (#8 2.72, #11 1.96, #26 1.87), as §18.6 foresaw. Under `Solver`, S+R
  adds one time-out (31 seed 33, the same separation; S-H28 not fired); CS(R) = S+R byte for byte. A finding for a
  successor: attack-movers carry a `current_target` naming a dead unit (showcase #9 at tick 341), which "no
  `current_target`" excludes.
- **`WP27` (`D-H7p`), built `ec22252e`, reverted `834fc0a3` (S-H25).** As written: `ShadowAttribution { allied, hard }`
  replaces `ShadowBarrierKind`, body scans report hard shadows, the hard subset is kept in `HorizonScratch` in scope
  only, the hard-only test is one more `subtract_intervals`; `LineCap` = any unengaged attack-move without an assist
  goal (`attack_walk_mode`). Arm M+P: showcase only #26 over (1.11 > 1.00), no time-out, but battle 41 misses its
  expectation on four seeds (3 battles miss against M's 2): rear hydralisk analogues capped behind their firing line
  stand idle about 135 ticks while the Void Ray analogue kills one of the line, where M walks them round. A unit not
  engaging a reachable target is broken behaviour (charter §8, owner 2026-11-24), so this is no close-battle shift.
- **`WP28` (`D-H7q`), built `c818f9b3`, reverted `90bb0a06` (S-H25, S-H27).** As written: `AttackWalkMode::Pursuit`
  for a chase step whose target lies beyond the weapon's reach (`chase_walk_mode`). M+C against M+P: six new
  time-outs (33 seeds 18, 22; 36a seed 21; 39a seeds 13, 16, 17), and harness `arc` worse on every row, `corridor`
  `fo_move_max` 0.029 → 0.064, `enemy-press` deadlocks above M's interval. M+C met item 1 (no run, no unit over its
  diameter), as did M+R+C.
- **`WP29`.** No rule kept: the branch's crates equal `e7c9ac6b`'s, so nothing is re-recorded and C-0 and the bench
  are `main`'s. `showcase take --take battle` re-rendered on radv at the branch head (scene ticks in §10.18); no
  re-time. `DESIGN.md`: B-292 open with the per-arm figures, B-13 restated (who answers and how far both open; the
  scanning set was built and reverted), B-293 restated (unchanged on `main`; gone under the reverted M+P and M+C).
- **Recorded deviations from the plan's text.** Test 5 reads `attack_walk_mode`, the helper `MotionDraft::walk` calls,
  not a walk-level probe; its red state on M is by construction. The tests went with their rules' reverts. The
  bench table now has 13 rows (creep and power added on `main`); C-0 was begun on M+R+C only and stopped when the
  rules were reverted.
- **For the orchestrator (S-H25: "a variant needs a new traced mechanism in an orchestrator amendment").** Both fixes
  cure the showcase but stall or disperse matrix fights: the cap waits where walking round a transient line was what
  kept a fight alive (battle 41), and the recruits and capped pursuers leave survivors out of scan range at the end of
  their attack-moves (battles 31, 33, 39a). B-292 stays open.


## 19. Amendment 15 (planning agent, 2026-12-05) — Q0180 (a): the Three Failures Traced; Rule `D-H7s`, the Forward Half-Plane for Unengaged Attack-Movers, and Battle 31's Attack-Move Point (`WP30`–`WP33`)

- **Author:** a planning agent for the orchestrator, under open question Q0180's default (a) ("trace why the fixed
  versions stall, then propose one new rule; nothing ships until it passes every bar"). Charter §6, full plan: the
  change moves battle outcomes, goldens and the showcase storyboard. **Branch:** a package branch from `main`
  (`db0403fe` or later); Horizon is `main`'s movement, `Solver` stays selectable and its movement byte-identical
  (S-H7 as amended).
- **Inputs:** §18 (Amendment 14), its as-built record §18.10 and evidence §10.18; the three reverted commits, still in
  git: `a2180baf` (`D-H7r`), `ec22252e` (`D-H7p`), `c818f9b3` (`D-H7q`).
- **Evidence** (scratch, never committed): `~/scratch/hz-a15/`: `logs/PREREG.md` (the feasibility probe of §19.6,
  written before any candidate was built), `scripts/` (`build.sh`, `matrix.sh`, `harness.sh`, `endstate.py` (the end
  state of a trace: survivors, positions, distance to the nearest enemy, minimum opposing distance after the last
  death), `idlenear.py` (targetless units within a given centre distance of an enemy, with the longest contiguous run),
  `unitsum.py` (per-unit activity, walk and nearest-enemy distance)), `tr/`, `tr2/` (battle traces), `out/<arm>-<F|F31>/`
  (matrices), `out/<arm>-show/` (showcase probes), `out/<arm>-harness/`, `F31.ron` (§19.5's fixture), `Q.patch`,
  `Rp.patch`. Earlier scratch: `~/scratch/hz-detour/` (§10.18's arms and traces). Every trace is on development seeds
  (the 24 matrix seeds, the showcase's own seed, harness development 1–1,000). No held-out set was played, traced,
  replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, Amendment 6's sets, 500,001–500,016, HZ-C2's showcase and
  crowd seeds).
- **Not reopened.** §16.1's binding constraints, the owner's movement rules (2026-11-24, 2026-11-29), the forbidden
  sets, B-275's reservation of HZ-C2 (§17.9), §18.3's reading of the 5.0.14 data (D1–D10).

### 19.1 Trace 1: the call-for-help time-outs (`D-H7r`, arm M+R)

**The battles.** Battle 31 (`31_15_marauders_vs_15_stalkers`, 1,000 ticks): blue's 15 marauder analogues spawn round
(21.2, 46.4) with `AttackMove(45, 48)`; red's 15 stalker analogues round (46.3, 46.6) with `AttackMove(20, 48)`. Each
side's attack-move point is the other side's spawn, so it lies **behind** the enemy army. Both scan 6.5 edge to edge
(centre to centre about 7.7) with weapon range 6. Battle 33 (`33_24_marines_vs_12_zealots`, 500 ticks) has the same
shape (points (45, 48) and (20, 48)).

**End states** (`a2180baf`'s tools, re-traced; `endstate.py`, `idlenear.py` at the scan's centre distance):

| Battle, seed | End | Survivors at the end | Last death | Nearest opposing pair after it | Longest targetless run within scan |
|---|---:|---|---:|---:|---:|
| 31 s4 | 1,000 | blue #8 idle at (45.0, 48.0); red #19, #23, #24 idle round (20.9, 47.4) | 579 | 13.8 | 2 ticks |
| 31 s5 | 1,000 | blue 5 idle round (44.9, 48.1); red 2 idle round (20.5, 47.6) | 492 | 13.1 | 2 |
| 31 s10 | 1,000 | blue 4 idle round (43.4, 47.9); red 3 idle round (20.9, 48.6) | 451 | 10.8 | 1 |
| 31 s14 | 1,000 | blue 3 idle round (44.1, 48.4); red 4 idle round (21.5, 47.7) | 427 | 9.6 | 1 |
| 31 s17 | 1,000 | blue 2 idle round (44.6, 48.2); red 2 idle round (20.6, 47.8) | 608 | 12.3 | 1 |
| 31 s20 | 1,000 | blue 5 idle round (43.5, 48.3); red 2 idle round (20.5, 47.7) | 532 | 12.1 | 1 |
| 33 s7 | 500 (its clock) | blue #12, #16 and red #29 **engaged**, 0.9 apart | 474 | 0.9 | 1 |

**Mechanism (battle 31).** The call for help gives the rear rank a target at first contact (mean first-target tick,
blue, seed 4: 58 under M+R against 135 under M; under M six blue rear units stand `idle` behind their line at ticks
100–150, 8–10 from the nearest enemy, exactly B-292's picture). The fight then runs as several sub-fights along a front
about 20 long (y 37 to 56). When one sub-fight ends, its survivors resume their attack-move, as they must, and their
point lies behind the enemy, away from the sub-fights still running. Seed 5: at tick 352 red #22 and #23 kill blue #12
at (29.4, 40.1); the struck allies still fighting (#18, #20) are 5.9 and 7.2 away (beyond the call radius 5) and the
nearest blue is 10.4 away (beyond scan); the two walk on to (20, 48). Seed 4: blue #8 kills red #25 at tick 371 and
walks to (45, 48) by tick 519; the three red survivors finish their own fight and walk to (20, 48) by about tick 729.
After the last death no opposing pair is ever within scan (9.6 to 13.8 apart), and every survivor stands idle **at its
own attack-move point**, 20–25 from the enemy. No unit stalls: the longest run of a targetless unit within scan of an
enemy is 2 ticks (a target dying and the next being taken).

**Classification.** All six battle-31 time-outs are **(i), a test-battle set-up artefact**: in StarCraft II a unit on
attack-move whose acquired target dies continues to its point (acquisition is a sub-task of the "attack up to a point"
order, sc2mapster "Data/Validators/Unit Scan", mirror lines 11–21, §18.3 D9; this project's `engage` already models it,
plan `2026-11-26-follow-order` D-6), and units at their point beyond each other's scan do not meet. Two armies
attack-moved to each other's spawn end this way whenever the fight fragments. **Proof by the data fix** (§19.5, F31:
both sides of battle 31 attack-move to the midpoint (33, 46)): under the same call-for-help rule all six time-outs
resolve (battle 31: blue 11, red 13, ends 393–671; `out/Rp-F31`). Battle 33 seed 7 is **(i), its clock**: the fight
is in progress at tick 500 (units engaged 0.9 apart, last death 474, M ends the seed at 453); its expectation (blue 0
to 16, red 0 to 6) holds.

**Defect (ii) found on the way: the dead `current_target` of attack-movers.** `MotionProposal::end_attack`
(`locomotion.rs`) pops an attack whose target is gone or unavailable but never clears `current_target`, so an
attack-mover resumes its walk naming a dead unit (showcase #9 from tick 341, target #17 dead at 336). Every movement
reader filters it by `is_alive` (`engaged_target`'s callers, the fire-on-the-move check in `combat_resolution.rs`), so
on `main` it moves nothing; but `D-H7r`'s predicate "no `current_target`" excluded these attack-movers from the call
for help. The predicate is redundant: an `Engagement::Seek` front order already means no attack is in progress. A probe
predicate without the clause (R′, §19.6) behaves as M+R on the matrix's time-outs: six in battle 31 (seeds 4, 5, 14,
15, 19, 22; every one the same set-up end, opposing survivors 9.4–13.9 apart after the last death, longest targetless
run within scan 2 ticks; all gone on F31) and 33 s7. It is not a cause of any time-out. The stale field itself is a latent bookkeeping defect: an
attack-mover whose ended target is alive but unavailable (cloaked, loaded) counts as anchored in combat while it stands
(`is_anchored_in_combat` reads `engaged_target`). It is registered for `WP33` (B-295 below), not fixed here.

**After a recruited attack ends**, StarCraft II resumes the attack-move (above); a recruit that was idle goes idle where
it stands. `D-H7r`'s `engage_remembering` did both; that part of `D-H7r` was right.

### 19.2 Trace 2: battle 41 under `D-H7p`

**The battle.** Battle 41: a plateau at level 1 for x ≥ 47, no ramp; red's Void Ray analogue (radius 1.0) holds at
(50.04, 43.99); blue's six Hydralisk analogues (radius 0.625, range 5, scan 5.5) in two columns attack-move to (46, 45),
the cliff's foot. The front three (#2, #4, #6) stop at x ≈ 43.4–43.9, 6.59 from the Void Ray: inside their reach
(5 + 0.625 + 1.0 = 6.625) by 0.03, at the very edge. The rear three (#1, #3, #5) stand about 7.8 away: beyond reach,
and beyond scan (7.8 − 1.625 = 6.2 > 5.5), so they have no target and stay unengaged attack-movers.

**Geometry** (seed 4, M+P, ticks 45–175; `tr/b41s4-P/`, §10.18). Each rear unit stands directly behind one front
partner. A body shadow's half-angle is asin((r_a + r_b + 0.005) / d), and 90° when d ≤ r_a + r_b + 0.005 = 1.255:

| Rear unit | Front partner | Distance *d* | Partner's shadow half-angle |
|---|---|---:|---:|
| #1 (42.21, 44.09) | #2 (43.45, 44.03) | 1.24 | 90° (touching) |
| #3 (41.95, 45.31) | #4 (43.33, 45.28) | 1.38 | 65.4° |
| #5 (42.63, 46.35) | #6 (43.90, 46.38) | 1.27 | 81.2° |

So **one** ally standing within 1.255 / sin 60° = 1.449 of the walker shuts the whole ±60° cone on its own; the cap
can never start the sideways step that rounding a line begins with, and `D-H7p`'s fallback (zero step when touching an
allied front ahead) holds the unit. The blocking line is not wider than any 60° bearing allows; a single neighbour is.
§18.4's premise that the line is **transient** is also false here: the front fires from the edge of its reach at a
target it kills slowly (the Void Ray is revealed only for 54 ticks after each strike), so the line does not open until
a front unit dies (#2 at about tick 170). Under M the rear walk round the line's north end (#3 to (45.3, 48.6), 6.6
from the Void Ray, in reach), engage, and all six survive (end tick 129).

**StarCraft II.** Pathing plans on terrain only; a unit blocked by an ally that attacks (which it may not push, the
owner's rule of 2026-11-29 and §18.4) slides round it by local avoidance: the tangent of a touching body, 90° off the
goal, then forward. The cap forbade exactly that tangent.

**Classification.** (ii), a defect of the 60° limit: it is narrower than one body's shadow. Not a set-up artefact.

### 19.3 Trace 3: `D-H7q`'s time-outs and the `arc` family

| Battle, seed (M+C) | End | Trace | Class |
|---|---|---|---|
| 33 s18, s22 | 500 (clock) | engaged 1.0 apart at the clock, last deaths 497, 479; M+P ends them at 470, 449 | slower fights: rear zealot analogues, capped pursuers, wrap later onto open marines |
| 36a s21 | 600 (clock) | the zealots all die; the templar and one marine are left, the marine shooting the templar from 5.7 | outcome flip (claim: zealot win), from the same slower wrap |
| 39a s13, s16, s17 | 600 | seed 16: roach analogue #7 `blocked` with a target for 204 ticks until it dies; #4, #6, #8 targetless and idle 185–205 ticks behind it (M+P: #4, #6 idle 126–132, then flanking); every roach dies and only the air caster and two tanks are left, 8.9 apart | (ii): units not engaging reachable targets (S-H25) |
| harness `arc` | — | stuck-with-room 10,114 → 332,745 | (ii): explicit attackers of a pillar cannot wrap round the ring their own front forms |

The mechanism is §19.2's, in the pursuit: a pursuer behind an ally standing within 1.449 has no bearing within 60°, so
it waits; a melee swarm or a ring of attackers needs exactly those turns to wrap. **A wider pursuit cap does not cure
it.** The probe Q of §19.6 (the attribution with the half-plane limit of §19.4 for both attack-movers and pursuers)
loses battle 26's seed of record (100 zergling analogues against six colossi: M 33 lings left at tick 298, Q 0 left,
colossi win at 458) and adds a miss in battle 32 seed 13. So a pursuer's steering is **not capped** by this amendment.
The pursuit's own detours (frontier slot choice, below) are a different mechanism.

### 19.4 The rule

**Candidates weighed** (from the traces and StarCraft II, not from failing seeds):

1. *A cap tied to progress toward the waypoint, rather than a fixed angle.* A step at angle θ off the bearing to the
   goal gains cos θ: no step with θ ≤ 90° moves the walker away from its goal, every step beyond 90° does. That is the
   property B-292 violates (the backing at 103°–180°, §18.1) and that 60° over-constrains (§19.2: a touching body
   needs the 90° tangent). **Taken**, with the limit derived below.
2. *Letting a blocked rear unit path round the line's end via the route.* StarCraft II does not plan round units (its
   pathfinder sees terrain and structures); the slide round an ally is local avoidance. A route round a cluster of
   allies would be a new planner input refreshed as the line moves, a larger change than the defect, and §18.1's
   backing is a steering choice, not a route. **Not taken.**
3. *Fixing the stale `current_target`.* A bookkeeping defect with no movement effect on `main` (§19.1); it does not cure
   B-292. **Registered** (B-295), not in this rule.
4. *Resuming correctly after the recruited fight.* `D-H7r` already resumed as StarCraft II does (§19.1). Nothing to fix.
   The call for help itself is **deferred**, for the reason in §19.7.

#### Rule `D-H7s` (required): the forward half-plane for an unengaged attack-mover blocked by allies

In `horizon_step`, for a walker with `attack_walk.is_active()` and no assist goal (an unengaged `AttackMove`, or a Scan
Move, `Follow` of kind `AcquireMove`; the scope of `D-H7p`: any route length, any wall distance) and at least one
allied shadow in the scan (a body classed `record_allied`), the turn limit is

    HORIZON_HALF_PLANE_TURN = HORIZON_BODY_MAX_HALF + HORIZON_CLEARANCE_MARGIN = 16_384 + 522 = 16_906 (≈ 92.87°)

unless the hard shadows alone (wall segments and every body shadow classed `record_hard`) leave no bearing within
`HORIZON_HALF_PLANE_TURN` of the desired bearing; then it is `HORIZON_MAX_TURN`. Pursuits, moves and every other walk
are unchanged.

- **Why this limit, and why it is not tuned.** A single body's shadow is at most ±90° (`HORIZON_BODY_MAX_HALF`: a
  touching body), and `closest_angle_with_margin` keeps `HORIZON_CLEARANCE_MARGIN` from every shadow edge. So
  `HORIZON_BODY_MAX_HALF + HORIZON_CLEARANCE_MARGIN` is the smallest limit under which **any one** ally, however
  close, leaves its tangent free (battle 41's #1 at 1.24), and the largest under which no step loses more than
  sin(2.87°) ≈ 5 % of its length to the goal. Only a pocket of several allies can close the half-plane; then the walker
  is boxed by allies and waits (the fallback below), which is what StarCraft II's units do behind a solid rank. Both
  addends are existing constants; nothing is fitted.
- **What it forbids.** §18.1's backing (turns 103°–180°) and every step that walks a targetless attack-mover away from
  its goal round allies. What it allows: the slide along a line to its end while the slide is no more than a tangent
  off the goal, and the wall-rounding wide turn when terrain, enemies or ground-holders alone close the half-plane.
- **Fallback unchanged** (`WP9`): with no admissible bearing, a zero step when touching an allied front ahead or when a
  heading is active, else the boxed throttle along the desired direction. A waiting walker is queued, not stalled (D-4;
  §18.5 test 8).
- **Constants.** `HORIZON_HALF_PLANE_TURN` is added in `tuning.rs` as that sum, with a doc naming the derivation and
  `D-H7s`. `HORIZON_FIRING_LINE_MAX_TURN` (~60°) loses its only use (the `LineCap` limit) and is removed; its doc's
  claim ("wide enough to step round the line's end") is what §19.2 falsifies. `HORIZON_MAX_TURN`'s doc gains the
  attribution sentence. `HORIZON_FIRING_LINE_WAIT_SHELL` stays.
- **Mechanics** are `ec22252e`'s (`ShadowAttribution { allied, hard }`, the hard subset kept in `HorizonScratch` in
  scope only, one more `subtract_intervals` when both kinds are present, `attack_walk_mode` deriving `LineCap` from
  "unengaged attack-move without an assist goal"); the implementer may cherry-pick it and replace the limit. Integer
  only, no allocation, `Solver` untouched.

### 19.5 The data fix: battle 31's attack-move point (F31)

Battle 31's two orders become `AttackMove(33, 46)` for both sides (the midpoint of the spawns), with a comment citing
this section. Justification, from §19.1 only: the time-outs of both `D-H7r` and `D-H7s` (§19.6) are survivors standing
at attack-move points behind the enemy, out of each other's scan, after the fight fragments, which StarCraft II shows
too; with a shared point the survivors of every sub-fight converge and meet, so a time-out in this battle again means a
defect, and `WP9`'s guard (`battle_31_resolves_decisively_across_all_24_development_seeds`) keeps its force. The claim
("equal supply is close; formation swings the winner") does not depend on the points. On M, F31 moves battle 31 from
16 blue / 8 red wins to 13 / 11 (ends 411–793), every run decisive; the expectation (blue 0–15, red 0–15) is unchanged;
the comment's restated counts are updated in `WP31` from the measured figures. No other battle changes: battle 33's
seed 7 is a clock end (§19.1) and its expectation holds; battles with the same orders but no fragmentation are not
touched.

### 19.6 Feasibility probe (information; pre-registered in `logs/PREREG.md`; one run per arm, nothing iterated)

Tools of `db0403fe` (M) and of scratch trees on it: **P** = `D-H7s` (`ec22252e` with `HORIZON_HALF_PLANE_TURN`);
**Q** = P plus `c818f9b3`'s pursuit scope with the same limit; **R′** = `a2180baf` with the predicate "front order
`Engagement::Seek`" (the `current_target` clause dropped); R′P, R′Q the combinations. F = the shipped matrix, F31 =
§19.5's.

| Arm | Showcase (§18.6 item 1) | Lane fight | Matrix F: misses / stall time-outs / other both-alive ends | Matrix F31 |
|---|---|---|---|---|
| M | no run; over the bar #4 1.00, #11 1.19, #23 1.00 | 296–601, P0 wins (5 left) | 4 (16b ×2, 40 ×2) / 0 / 33 s1 (clock) | 4 / 0 / 33 s1 |
| P | **no run, no unit over the bar** | 296–761, **P1 wins (1 left)** | 6 (+39b s20, 40 s18) / 0 / 31 s3, s9, s13 (set-up, §19.1 shape; longest targetless run within scan 3 ticks) | 6 (the same) / 0 / 33 s1 only: battle 31 decisive on all 24 seeds |
| Q | no run; #8 1.45, #9 0.79, #10 1.16 | 296–645 | 6 (+26 **of record**, 32 s13) / — / 31 s3, 33 ×3 | 6 |
| R′ | no run; #5 1.30, #11 1.32, #26 1.91 | 296–576, P0 wins | 6 (+39b s12, 40 s18) / 0 / 31 ×6 (set-up), 33 s7 (clock) | 6 / 0 / 33 s7 only |
| R′P | = R′ (every rear unit is a recruit, so the attack-walk limit never binds) | = R′ | — | 6 / 0 / 33 s7 only |
| R′Q | — | 296–602 | 9 | 9 |

Battle 41 under P: all six survive on seeds 4, 7, 16 and 20 (ends 138–149; M 128–129; `D-H7p` 189 with #2 killed).
#1 waits 40 ticks behind #2, #5 walks round and never reaches reach (as M's #1 does). The new 39b/40 misses (P and
R′) are one more tank killed (red 1 left against the range 2–3), the roaches engaging throughout (no targetless run in
scan, `tr2/`): close shifts in the roaches' favour, the claim's winner unchanged. Harness development 1–1,000, P
against M: 12 families byte-identical; `enemy-press` moves 45 scenes, every row inside M's interval (deadlocked 32,842
→ 32,828, give-ups 3,105 → 3,090, M1 3,956 → 4,004 [2,951, 5,137]), `fo_move_max` equal; `mirror` winners 30/37/933 →
32/35/933. Not worse anywhere (permutation and XD not run). Clashes 1–4 and 7: `razor_mantis` byte-identical;
`pulse_bot` survivors at tick 302 (blue + red) 337/336/337/336/340 → 333/329/328/329/337, blocked unit-ticks about
halved (blue 588 → 222 on the seed of record).

**Reading.** P meets §18.6 item 1 and resolves battle 41; its battle-31 time-outs are the set-up artefact F31 removes.
Its cost is the showcase: P0's rear pulse bots #8 and #10, with no target, wait at the edge of scan (centre distance
6.31–6.33, scan reaches 6.25) for 156 and 157 targetless ticks (M: 75 and 18), first acquiring at ticks 452–453, and
the close lane fight (one survivor) flips to P1. That is StarCraft II's behaviour **without** a call for help, and why
the call for help belongs with it eventually (§19.7). Q's pursuit cap fails as `D-H7q` did (§19.3).

### 19.7 Deferred: the call for help (`D-H7r′`) and the pursuit's slot detour (B-294)

The traces support Q0180's option (b)'s premise: every time-out of the call for help is the battle set-up (battle 31,
removed by F31) or a clock end (33 s7), and no unit stalls under it. It is still **not** in this package, because with
it every rear unit becomes a pursuer, `D-H7s` no longer applies to them, and the pursuit's own steering then produces
the visible detour: on R′ (and R′P, identical), P0 #11, recruited at tick 297 and out of reach behind its line
(targets #18, then #21, 6.0–7.6 away against a reach of 5.75), zig-zags in place in ticks 344–384 and then walks west
along the line at about 75° off its target (ticks 392–416; walked 10.99 for 5.65 net in ticks 340–450); P1 rhino #26
swings east and west three times (x 26.6 ↔ 28.6, ticks 342–420) while its target switches between #13 and #12 (walked
8.32 for 0.84 net). With the pursuit capped as well (R′Q) #11 is sent by the frontier to a ring slot past the line's west
end and walks 4.9 west (ticks 340–410) inside the cap, since the cap bounds the turn off the slot, not off the target.
That is a pursuit defect: slot choice and target switching among near-equal out-of-reach targets, of the family of
B-293's goal alternation, and capping the pursuit's turn cannot cure it (§19.3). It is registered as **B-294** in
`WP33`, with these figures. `D-H7r′` (the scanning set, the `Seek`-only predicate, `engage_remembering`, F31 already
landed) returns in the amendment that fixes B-294, measured on §18.6 as `D-H7r` was.

### 19.8 Tests (red first where marked)

`crates/sim_core/src/movement/horizon.rs` test module (scenes built directly):
1. `a_rear_attack_mover_beside_a_wall_does_not_back_off_from_its_firing_line` (§18.5 test 4; **red** on M): the step
   turns at most `HORIZON_HALF_PLANE_TURN` off the desired bearing, or is zero.
2. `a_rear_attack_mover_on_a_multi_leg_route_is_capped` (§18.5 test 5; **red** on M): `attack_walk_mode` gives
   `LineCap` for an unengaged attack-move without an assist goal on a route of three legs.
3. `a_rear_attack_mover_touching_its_front_partner_slides_round_it` (**red** under the 60° limit, that is `LineCap` on
   M or `ec22252e`; green after): a walker at distance 1.24 (radius sum 1.25) behind one allied attacker on its
   bearing, nothing else, under `AttackWalkMode::LineCap`; the step is non-zero and turns more than 60° and at most
   `HORIZON_HALF_PLANE_TURN` (the tangent with the margin). The scene is battle 41's #1 in isolation (§19.2), not
   loaded from the battle.
4. `a_pocket_of_allies_closing_the_half_plane_makes_the_walker_wait` (green after): three allied attackers ahead and
   one on each side close every bearing within the limit; the step is zero (touching front ahead) and the order kept.
5. `a_wall_that_closes_the_half_plane_keeps_the_wide_turn` (§18.5 test 6 with the new limit; green before and after):
   the step may turn beyond `HORIZON_HALF_PLANE_TURN`; the ~180° corridor dead end is still rejected.
6. §18.5 tests 7 (Hold Position line keeps the wide wrap) and 8 (a capped walker waiting behind an engaged ally is
   queued, not stalled, 200 ticks), unchanged.
7. `a_pursuer_is_not_capped` (green before and after): the same scene as test 1 with a chase (`ignored` set, attack
   walk `None`); the pursuit's turn is not limited by `D-H7s`.

`crates/sim_core/tests/horizon_battle_checks_tests.rs`: `WP9`'s battle 31 guard unchanged in code, on the F31
fixture; the S03/S09 assist tests unchanged. `sim_fixtures`'s matchup tests read the fixture as shipped. No test
asserts a figure of the showcase or of any harness seed.

### 19.9 Arms and acceptance (registered now, before any build; development seeds and XD only)

**Arms.** **M**: `main` at the branch base with F31 landed (`WP31`), so every arm is measured on one fixture. **M+S**:
`D-H7s`. For information: **M(F)** (the base before F31), **H** (`5816e99d`), **S** (`Solver` at the base). "Not worse"
is §16.8's. **Stall classifier** (registered here; scripts `endstate.py`, `idlenear.py`): a run that ends with both
sides alive is a **clock end** when a weapon was released in its last 25 ticks; a **set-up end** when every survivor
stands idle at its own order's end point and no opposing pair came within either side's scan range after the last
death; otherwise a **stall**. Independently of how it ends, a run **shows a stall** when an armed mobile unit spends a
contiguous 25 ticks (1 s) targetless within its own scan of a visible enemy, or 100 ticks with a target out of reach and
no displacement. (25 ticks is far above the 1–3-tick acquisition gaps every trace of §19.1 shows and far below the
135–205-tick waits of §19.2–§19.3.)

1. **Showcase detour** (§18.6 item 1 unchanged): on M+S, `analyze.py` (8 ticks, 1.0 away) finds no run for any armed
   unit, and every armed unit's away-projection sum under attack-move without a target is at most its body diameter.
   Reported: §18.1's figures, first-target ticks, targetless ticks at the edge of scan for every rear unit, and the
   lane fight's end and winner.
2. **Harness**, development 1–1,000, all 13 families and the mirror, `--permute 7`; **XD** 7,000,001–7,010,000, all 13
   families: give-ups, deadlocks, stuck-with-room, completions, known answers, in slot, `fo_move_max` not worse than
   M; T1 M1/M1-hi inside M's interval; H-3 0 of 14,000. Every moved scene listed with its family.
3. **Matrix** (1,464 runs, the 24 development seeds, F31) and **clashes 1–4 and 7**: no run of M+S shows a stall; no
   stall end where M resolves; set-up and clock ends listed with their traces; expectation misses not above M's count,
   **except** a miss whose trace shows no stall and the claim's winner unchanged (one more or one fewer survivor, such
   as §19.6's 39b and 40 tanks), which is restated in `matchup_matrix.ron` with its trace (charter §8, owner rule
   2026-11-24); every moved battle attributed to `D-H7s` by a trace naming the unengaged attack-movers it limited.
   **Battle 41**: all six survive on every development seed. `Solver` byte-identical (CS = S).
4. **Battle 31** on F31: 0 time-outs on the 24 seeds, `WP9`'s guard green; instrumented seed 2: no targetless
   attack-mover's step turns beyond `HORIZON_HALF_PLANE_TURN` off its waypoint while only allies close its half-plane.
5. **Speed:** C-0 callgrind, every row ≥ 54 projected ticks/s (owner ruling 2026-12-01); release bench ≥ 25 ticks/s.
6. **Goldens and pins** re-recorded once, after the rule is kept, proved on the four builds; each first differing
   checkpoint traced to `D-H7s`; every pinned expectation that moves restated with its trace.
7. **Showcase storyboard:** `showcase take --take battle` completes on radv (GPU lock per command). The probe (§19.6)
   predicts that P1 wins the lane fight; the take is then re-timed under a short note as B-285 did (scene frame counts
   and follow targets only; `march` follows the side the capture file's comment names), each scene still shows what its
   caption says, or a caption that no longer holds is reported to the orchestrator (S-H31), not rewritten.
8. Clippy, C3, C8, C10–C14 green.

**Forbidden:** as §18.6 (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, Amendment 6's sets, 500,001–500,016, HZ-C2's showcase
and crowd seeds). HZ-C2 stays reserved for B-275. No held-out set is registered.

### 19.10 Stop rules (fixed in advance)

- **S-H29.** If `WP30` finds that test 3's premise is false (under the 60° limit the touching walker of test 3 does
  step, or §19.2's waits do not reproduce on `ec22252e`), or §18.5 test 8 fails on M, the implementer stops and
  reports; no other limit is tried.
- **S-H30.** If M+S shows a stall in any matrix run or clash, worsens a §19.9 item 2 family, or breaks item 4, `D-H7s`
  is reverted and B-292 stays open. No constant is added or tuned (in particular, 60° does not return and the limit is
  not widened past the half-plane), no variant fitted to a scene; a variant needs a new traced mechanism in an
  orchestrator amendment.
- **S-H31.** If the storyboard's lane-fight scenes no longer show what their captions say after a re-time, or the
  owner's B-292 report is judged not cured on the take, the take and figures go to the orchestrator (an owner
  question); nothing is tuned to restore the earlier winner (charter §8: a close fight's winner yields to movement).
- **S-H32.** A rule taking a C-0 row below 54 with no bit-identical speed-up restoring it is withheld.
- S-H7 (as amended) and S-H16 apply unchanged. F31 (`WP31`) stays even if `D-H7s` is reverted: it is justified by
  §19.1 alone, and `D-H7r′` will need it.

### 19.11 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP30` | Scratch baselines at the branch base (from `~/scratch/hz-a15/` and `~/scratch/hz-detour/`, never committed): the stall classifier as one script; M(F) and M on F31 for §19.9 items 1–4; tests 1–7 written, the red ones red (test 3 on `ec22252e`), S-H29 | S | this amendment on `main` | baselines in evidence; S-H29 not fired |
| `WP31` | F31 (§19.5): battle 31's two orders and its comment, with M's measured counts on the 24 seeds; data only, its own commit before the rule | S | `WP30` | `WP9`'s guard green on M with F31 |
| `WP32` | `D-H7s` (§19.4): `HORIZON_HALF_PLANE_TURN`, the attribution in `horizon_step`, `LineCap` from `attack_walk_mode`, `HORIZON_FIRING_LINE_MAX_TURN` removed, constant docs; tests 1–7; arm M+S on §19.9 items 1–5; keep or revert (S-H30, S-H32) | M | `WP31` | per-arm table recorded; commit kept or reverted |
| `WP33` | Goldens and pins once (item 6); storyboard take and re-time (item 7, S-H31); `DESIGN.md`: B-292 fixed (or open with figures), **B-294** registered (the pursuit's slot detour and out-of-reach target switching, §19.7's figures), **B-295** registered (`end_attack` leaves `current_target` naming the ended target, §19.1), B-13 restated (who answers: the scanning set built twice and deferred, its time-outs set-up artefacts, §19.1); evidence §10.19; a verifier's package gate green | S | `WP32` | records on the branch, package gate green |

Evidence §10.19 records: trees and commits; that no held-out set was played, traced, replayed or read; §19.1–§19.3's
traces and §19.6's probe as information; M, M+S, H and S on items 1–4; the classifier's verdict on every both-alive end
and every flagged run; each restated expectation with its trace; C-0, bench and the goldens' first differing
checkpoints; the storyboard's scene ticks.

**Q0180.** This amendment follows the default (a). Its traces also bear on (b): the call for help's time-outs are the
battle set-up, as (b) supposed, and F31 is the data fix (b) asked for; but (b) cannot ship before B-294, because the
recruits it creates walk the pursuit's detour (§19.7). Shipping `D-H7s` alone trades walking away for waiting, and on
the probe the showcase's close lane fight flips to P1; whether that is acceptable for the video, or whether the owner
prefers to hold B-292 until the call for help and B-294 land together, is a decision for the owner (S-H31).

### 19.12 As built (Amendment 15)

Implementation agent, 2026-12-05; evidence §10.19. Development seeds only (the 24 matrix seeds, clashes 1–4 and 7, the
showcase's own seed, harness development 1–1,000); no held-out set played, traced, replayed or read. XD was not played:
S-H30 fired on §19.9 item 3 first.

- **`WP30`.** S-H29 not fired. Tests 1–7 written: on M, test 1 and test 3 are red and test 2 does not compile (by
  construction, as in §18.10); tests 4–7 and §18.5's tests 7 and 8 are green. Under the 60° limit (`ec22252e`'s
  mechanics on the base) test 3 is red (zero step) and every other test green. §19.2's waits reproduce on that build
  (battle 41 seed 4: rear analogues #1, #3, #5 idle 139–152 ticks, #2 killed, end tick 189). The stall classifier is
  one scratch example, `stall_probe.rs`, with `stallsum.py`. Baselines M(F) and M recorded: M has no flagged run and
  one both-alive end outside the battles that end on their clock by design (33 seed 1, a clock end); M(F) flags battle
  31 seeds 17, 19 and 22 (units with a target out of reach standing 106–114 ticks), gone on F31.
- **`WP31` (F31), `bbfbeae3`, kept.** Battle 31's orders `AttackMove(33, 46)`; on M the marauders win 13 and the
  stalkers 11 (`Solver` 21 / 3), every run decisive, ends 411–793; `WP9`'s guard green.
- **`WP32` (`D-H7s`), built `a4295b7d`, reverted `54f511b4` (S-H30).** As written, with `ec22252e`'s mechanics and
  `HORIZON_HALF_PLANE_TURN`; `HORIZON_FIRING_LINE_MAX_TURN` removed. Arm M+S met §19.9 item 1 (no run, no unit over
  its diameter; the lane fight ends at tick 761 and flips to P1, one survivor, #23), item 4 (battle 31: 0 time-outs;
  seed 2 instrumented: no `LineCap` step beyond 92.87°) and battle 41's bar (all six survive on all 24 seeds). It
  failed item 3: the registered classifier flags battle 41 on seeds 4, 7, 16 and 20, where front analogue #4, boxed
  between its engaged partners #2 and #6, stands 0.19 beyond its reach of the Void Ray analogue for 101–112 ticks. #4
  is a pursuer, outside `D-H7s`; on M it stands the same way for 90–93 ticks, below the bar, because the fight ends
  sooner; under `D-H7s` the rear analogues wait behind the line and the fight lasts 10–20 ticks longer. The rule binds
  the classifier's verdict, not the attribution, so S-H30 fires: `D-H7s` is reverted with its tests, no limit is tuned
  or widened, and B-292 stays open. #4's standing is registered as **B-296**. Other figures, for the record:
  expectation misses 6 against M's 4 (39b seed 20 and 40 seed 18, one tank fewer, no flag); battle 31's winner moves
  on 7 seeds, every run decisive and unflagged; `pulse_bot` clashes move, `razor_mantis` byte-identical, no flag.
  Harness development 1–1,000: 12 families byte-identical, `enemy-press` moves 45 scenes inside M's intervals,
  `mirror` winners 30/37/933 → 32/35/933; not worse. The M+S tools under `Solver` reproduce S's matrix and both clash
  files byte for byte (CS = S).
- **`WP33`.** Goldens unchanged (`golden_replay_tests` pass on the branch); the matrix-reading tests
  (`horizon_battle_checks_tests`, `sc2_who_wins_matchup_matrix_tests`, `horizon_guard_tests`, `contact_solver_tests`,
  `footprint_flag_tests`, `sim_fixtures`) pass on F31; nothing re-recorded. `showcase take --take battle` completed on
  radv at the branch head (1,230 frames); the scene ticks equal §10.18's and the lane fight is the viewer's, so no
  re-time (contact sheet in §10.19). `DESIGN.md`: B-292 open with Amendment 15's figures, B-13 restated (who answers:
  the scanning set built twice and deferred, its time-outs set-up artefacts), **B-294** (the pursuit's slot detour and
  out-of-reach target switching, §19.7), **B-295** (`end_attack` leaves `current_target` naming the ended target,
  §19.1) and **B-296** registered.
- **Recorded deviations from the plan's text.** Test 1's scene adds a fourth ally 0.8 beside the walker on the open
  side: with §18.5's three-ally line alone the uncapped step turns about 86°, inside the half-plane, so the test would
  not be red on M. Test 3 uses battle 41's #1 and #2 at their seed-4 positions; the partner stands 16° off the
  walker's bearing. A single touching ally centred exactly on the bearing needs 16,907, one binary-angle unit beyond
  `HORIZON_HALF_PLANE_TURN` (the free arc starts one unit past the shadow's edge), so §19.4's "any one ally, however
  close" holds for every offset but zero; the reverted constant's doc said so, and nothing was changed for it. The
  classifier reads "stands idle at its own order's end point" as "its order queue is empty or `Idle` and it has no
  live target", with the distance to its last order point reported. C-0 was begun on M+S and stopped at the revert
  (rows 1–5, information only); the bench was not re-run (the branch's crates are `main`'s).
- **For the orchestrator (S-H30: "a variant needs a new traced mechanism in an orchestrator amendment").** `D-H7s`
  cures the showcase's walking away and battle 41's idle rear analogues, but its waiting lengthens close fights: in
  battle 41 that exposes B-296 past the classifier's 100 ticks, and the showcase's lane fight flips. B-296 (a boxed
  front pursuer standing just out of reach) is a pursuit defect of the family of B-294; a successor rule would need it
  fixed, or an orchestrator ruling on whether a pre-existing stall that `D-H7s` only lengthens counts against it.

## 20. Amendment 16 (planning agent, 2026-12-05) — B-296: the Frontier Reads a Cliff-Top Target's Ring as Empty; Rule `D-H7t`, Ring Shadows Measured From the Slot a Body Occupies, Then `D-H7s′` (`WP34`–`WP37`)

- **Author:** a planning agent for the orchestrator, under open question Q0180's default (a) and Amendment 15's handback
  (S-H30: "a variant needs a new traced mechanism in an orchestrator amendment"; §19.12, last item). Charter §6, full
  plan: the change moves battle outcomes and the rule it unblocks moves goldens and the showcase. **Branch:** a package
  branch from `main` once `hz-a15` (Amendment 15's records, F31) is merged; Horizon is `main`'s movement, `Solver` stays
  selectable and its movement byte-identical (S-H7 as amended).
- **Inputs:** §19 and its as-built record §19.12, evidence §10.19, B-296's row in `DESIGN.md` §4; `D-H7s` as built
  (`a4295b7d`, reverted by `54f511b4`, still in git).
- **Evidence** (scratch, never committed): `~/scratch/hz-a16/`: `logs/PREREG.md` (the probe of §20.4, written before
  any arm was measured), `dbg.patch` (the trace instrumentation: frontier decision, ring free arcs, horizon intervals,
  free arcs, chosen bearing, chase and step of the units named in `HZDBG`), `B.patch` (the candidate rule as probed),
  `tr/` (battle 41 traces: `M-s<seed>.dbg`, `B-s<seed>.dbg` and per-unit CSVs for arms M, B, MS, SB),
  `o2/<arm>/` (stall classifier, matrix, clashes, harness, showcase probe), `bin/`, `scripts/measure.sh`. Amendment 15's
  tools are reused from `~/scratch/hz-a15/` (`stall_probe.rs`, `stallsum.py`, `o2/M`, `o2/MS`). Every trace is on
  development seeds: the 24 matrix seeds on the F31 fixture, clashes 1–4 and 7, the showcase's own seed, harness
  development 1–1,000. No held-out set was played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE,
  Amendment 6's sets, 500,001–500,016, HZ-C2's showcase and crowd seeds); XD was not played.
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (2026-11-24, 2026-11-29); Q0164's answer
  (a) (queued ranged units wait rather than nudge a settled friend within its band); the forbidden sets; B-275's
  reservation of HZ-C2 (§17.9); §18.3's reading of the 5.0.14 data; F31.

### 20.1 The trace: why #4 neither steps round nor is let through

**Scene** (battle 41, seed 4, tree `980e7321` with `dbg.patch`; seeds 7, 16 and 20 the same unless stated). The Void Ray
analogue (#7, air, radius 1.0) holds at (50.04, 43.99) **above the plateau** (level 1 for x ≥ 47, no ramp). The front
Hydralisk analogues engage at the edge of their reach (5 + 0.625 + 1.0 = 6.625; engagement ring `r_eng` = 6.625 − 0.02 =
6.605): #2 at (43.45, 44.03) from tick 33, 6.59 from the target, and #6 at (43.90, 46.38) from tick 37, 6.57. Front
analogue #4 acquires #7 at tick 31 and pursues. From tick 38 it stands at (43.32, 45.27), 6.84 from #7, touching both
partners (1.241 to #2, 1.250 to #6; radius sum 1.25). The two partners are 2.39 apart; #4's disc needs 2.5. Its largest
displacement from that point over ticks 38–129 is 0.030; the fight ends at tick 129 with #4 never in reach (91 of its
ticks `blocked` in the trace's classes; seeds 7, 16, 20: 87, 90, 89).

**Tick by tick, three layers.**

| Layer | What it does for #4 (ticks 38–129) | Code |
|---|---|---|
| Frontier | Evaluates #7's ring and finds it **wholly free**: `open_units` 65,536, free arc 0°–360° on every tick (seed 7: one terrain arc only, 240.4°–247.6°). So the pursuer's own bearing point is open and it is aimed `Straight` at it: ring point (43.554, 45.222), bearing 169.2° from #7, 0.23 ahead of #4 and **between #2 and #6**. Seed 4: `Straight` on 95 of 95 pursuit ticks (seed 16: 94/94, seed 20: 96/96; seed 7: 83 `Straight`, 13 `Gap` whose aim point is the same bearing point) | `frontier.rs` `evaluate_target_frontier`, `push_cached_ring_body` |
| Steering | Goal: #7's centre (`Straight` leaves `pursuit.gap` empty), desired bearing −10.8°. #2 and #6 are anchored, attacking, of equal push priority: `is_unpushable_by_obstacle` is true, so each casts a hard body shadow, half 90° (touching), centres −84.1° and +62.7°. The free arc left is 152.7°–185.9°, behind #4; both its edges lie about 163° off the desired bearing (about 166° with the clearance margin), beyond `HORIZON_MAX_TURN` (~160°). No admissible bearing: tick 38 a zero step (a previous heading is active), then from tick 39 the boxed throttle, 0.0223 per tick straight into the gap | `horizon.rs` `cast_unpushable_body_shadow`, `horizon_step`'s fallback |
| Contact | #2 and #6 are engaged ranged attackers without a `nudge` (D-δ is melee only); against a non-engaged friend `horizon_pair_action` gives them a 0 share. #4 takes the whole separation back each tick | `solver/horizon_pass.rs` |
| Stall rule | `friend_unyielding_ahead` is true (D-H7g: a chase behind a friend that will not yield is queued, not stalled), so `check_pursuit_progress` never counts a stalled tick, the chase is never given up or re-planned, and the frontier's verdict is re-read unchanged every tick | `locomotion.rs` `chase` |

**Why #4 is not let through.** The owner's rule *permits* allies to nudge an attacking unit within its weapon band; it
does not require it, and Q0164 (a) keeps Horizon's queued ranged units waiting behind a settled, in-band friend rather
than nudging it (a recorded minor deviation). Horizon implements that consistently: the steering shadow is hard and the
contact share is 0. Nothing here is a defect, and this amendment does not change it.

**Why #4 does not step round: the frontier tells it the slot ahead is free.** `push_cached_ring_body` (and its uncached
twin `push_body_ring_shadow`) keeps a body's ring shadow only when the pursuer is not a ground unit or

    on_connected_ground(map, spec.pred, body.pos)

holds, that is, when the body stands on ground connected to the **target's centre** (for a structure's foundation, to
the pursuer). #7's centre lies over the plateau; no low-ground body is connected to it, so every body shadow on its ring,
ally and enemy alike, is dropped, and the frontier sees an empty ring. Had it seen #2's and #6's shadows (each about
±11° on the ring, overlapping, closing 147.7°–190.7°), #4's bearing 169.2° would be blocked and the frontier would aim it
`Gap` at the nearest open slot past either partner; and the tangent off a touching partner (90°) lies well within
`HORIZON_MAX_TURN` of that aim, so steering could follow it. The probe confirms both halves (§20.4: under the rule,
`Gap` on 88–92 of #4's pursuit ticks, no tick without an admissible bearing).

**The predicate disagrees with the ring's own terrain test.** The ring's terrain arcs (`RingTerrain::fits`) require
ground connectivity to the target's centre **only for a melee pursuer of a ground target**, the one case where the ring
point must be on the target's ground; a ranged pursuer may stand at any ring point its disc fits. The body filter applies
the melee premise to every ground pursuer. Its purpose, stated in D-5 item 2 (the cliff-separation invariant: "units across a
cliff edge … never shadow or push each other"), is about two bodies that could touch; the pair that matters on the ring
is the body and the pursuer standing at the slot the body occupies, not the body and the target.

**Which rings are affected.** Every ring whose centre is not ground-connected to the ground where the bodies round it
stand: an air unit over high ground, over a chasm or over any cell no ground path reaches; a ground unit on high ground
attacked by ranged units from below. For a target on the pursuers' own ground every body near a connected slot is
connected to the centre as well, so nothing changes there (on the matrix the probe moves battle 41 only; in the
harness `enemy-press` alone; the showcase from tick 299, §20.4).

**Why only on four seeds, and why longer under `D-H7s`.** On M the front three stop 6.57–6.59 from #7, at the very edge
of the 6.625 reach. Whether #4 lands inside its reach before #2 and #6 close the gap depends on its jitter: on seeds 4,
7, 16 and 20 it arrives 0.19 short; on the other 20 seeds it is in reach (seed 8: three pursuit ticks). Under `D-H7s` the
rear analogues wait behind the line rather than walking round, the Void Ray analogue dies later (ends 138–149 against
128–129), and #4's same standing crosses the classifier's 100 ticks.

**StarCraft II.** There is no engagement ring in StarCraft II. A unit ordered to attack, or acquiring a target, moves
until the target is in range; its path is planned on terrain and structures, and local avoidance slides it round units
that will not move (§19.2). A unit with two firing friends shoulder to shoulder across its straight line therefore
slides along one of them to an opening; it does not press into a gap narrower than its body for seconds. The 5.0.14
data has no field for this (push priority, `PushPriority` on `CUnit`, orders who moves whom, which Horizon already
models); the behaviour is observed play and is marked so (charter §8).

**Classification.** (ii), a defect: the frontier's ring model contradicts the steering and contact layers it feeds
(the ring reads the slot free; the steering and contact rules, by the owner's rule as Q0164 applies it, keep it shut).
Not a set-up artefact: the plateau and the Void Ray analogue's position are what the battle tests.

### 20.2 Candidates weighed

1. **Measure ring occupancy from the slot each body occupies (`D-H7t`).** Removes the contradiction at its source,
   for every ring of the affected kind, with no constant. **Taken.**
2. **Use the owner's in-band nudge** (the queued pursuer presses #2 and #6 apart along their rings, within their
   bands). The geometry allows it (each partner has 0.035 of band left, about 0.68 of tangential room), but Q0164 (a)
   chose waiting over nudging for queued ranged units, for reasons that hold here (overlap and zig-zag in dense ranged
   columns). **Not taken; not reopened.** Should `D-H7t` fail, this is the owner's call (§20.10), not a variant.
3. **Count a boxed chase as stalled**, so the stall rule gives the target up. It hides the defect (the frontier keeps
   the slot free), drops a target StarCraft II would keep, and undoes D-H7g's reason. **Not taken.**
4. **A turn or progress rule in the pursuit's steering.** §19.3 showed the pursuit must not be capped; and the steering
   is not at fault: given a `Gap` aim it already slides round. **Not taken.**
5. **A special case for air targets.** Narrower than the defect (ground targets on high ground share it) and a test-set
   fit in spirit. **Not taken.**

### 20.3 Rule `D-H7t` (required): a body's ring shadow is kept when it stands on ground connected to the ring slot nearest it

In `frontier.rs`, for a ground pursuer, a body (ally or enemy) within the ring's radial band casts its ring shadow when

    on_connected_ground(map, slot_point(spec.pred, spec.r_eng, angle_from(spec.pred, body.pos)), body.pos)

instead of `on_connected_ground(map, spec.pred, body.pos)` (target's centre) or, for a foundation's ring,
`on_connected_ground(map, query.position, body.pos)` (the pursuer). One private helper, `occupies_ring_ground(map, spec,
body)`, is called at the four sites (enemy and ally branches of `push_cached_ring_body` and of `push_body_ring_shadow`);
the uncached path's `ref_pt` binding goes for the body filter (the terrain test keeps its own `ref_pt`). Air pursuers,
the terrain arcs (`RingTerrain`), `D-H7f`, `D-H7h`'s pocket tags, the radial band, the shadow geometry and every other
filter are unchanged.

- **Why it is right in general.** A ring shadow says "a pursuer cannot stand at these ring points, because a body is
  there". Whether that is true depends on the body and those points: if the body stands on ground connected to the
  slot it overlaps, a pursuer arriving at that slot would touch it, whatever level the target's centre is on; if a cliff
  separates them (a body on high ground above a low-ground slot), the pursuer at the slot and the body never touch, and
  the shadow stays out, which is the cliff-separation invariant the old predicate approximated. The ring slot nearest the
  body is the centre of its shadow, so one point decides the whole interval. For a target on the pursuers' ground the
  two predicates agree, which is why the probe moves so little (§20.4).
- **Foundations.** The pursuer-position reference made the same approximation from the other side (bodies the pursuer
  can reach); the slot is again the right reference: a body standing at a structure's ring slot occupies it whether or
  not this pursuer could walk to the body. In the probe only `enemy-press` moves among the harness
  families (§20.4); `WP35` traces whether its moved scenes are foundation rings or cliff rings.
- **Constants.** None added, none changed.
- **Mechanics.** Integer only; `slot_point` and `angle_from` are the ring's own primitives; no allocation. The ring
  cache key is unchanged: the predicate depends only on the target spec and the body, both already in the key.
  `PermDiff == 0` holds (tick-start snapshot only). `Solver` is untouched (the frontier is Horizon's).
- **What it does not do.** It does not get #4 into reach on every seed. Under the rule #4 is aimed round the line's
  north end and walks there, but the rear analogues reach the north slots first, the slot it is aimed at recedes to the
  cliff corner, and on seeds 4, 7 and 16 it is still walking when the fight ends (under B it engages at tick 123 on
  seed 20; under SB on none of the four).
  The south side of #2 stays open meanwhile. That is the pursuit's slot choice among moving competitors, B-294's
  family (§19.7), and is recorded there (`WP37`), not fixed here; the classifier does not flag it (the unit moves).
  The same exposure shows on the showcase: rings that now read occupied send more pursuers to slots past a line's
  end (§20.4, SB's #10). `D-H7t` makes the frontier's picture true; what the pursuit does with a true picture of a
  crowded ring is B-294.

### 20.4 Feasibility probe (information; pre-registered in `logs/PREREG.md`; one run per arm, nothing iterated)

Arms on `980e7321` (`main`'s crates with the F31 fixture): **M**; **B** = M + `D-H7t` (`B.patch`); **MS** = M + `D-H7s`
(`a4295b7d`, Amendment 15's tools); **SB** = M + `D-H7s` + `D-H7t`. `D-H7s` here is as built, with 16,906 (§20.7).

| Measure | M | B | MS | SB |
|---|---|---|---|---|
| Matrix: flagged runs (`T`/`R`) | 0 | **0** | 4 (battle 41 s4, s7, s16, s20: `R#4` 101–112 ticks) | **0** |
| Matrix: verdicts other than decisive | 144 `stall`, 26 `clock`, 19 `set-up` (as §10.19's M) | identical to M | battle 35 moves between set-up and stall (§10.19, its clock by design) | identical to MS |
| Matrix: expectation misses (24 seeds) | 4 | 4 | 6 | 6 |
| Matrix: battles whose rows move | — | battle 41 only (14 seeds) | (§19.12) | against MS: battle 41 only (16 seeds) |
| Battle 41, seeds 4 / 7 / 16 / 20: end tick | 129 / 129 / 128 / 129 | 129 / 129 / 128 / 128 | 149 / 142 / 147 / 138 | **129 / 129 / 128 / 129** |
| Battle 41, #4 on those seeds: `blocked` ticks; walk; first tick in reach | 87–91; 4.5–4.7; none | 3–4; 11.8–12.4; s20 at 123, else none | 95–107; 4.7–5.0; none | 1–2; 12.7–12.9; none |
| Battle 41: survivors | 6 on every seed | 6 on every seed | 6 on every seed | 6 on every seed |
| Clashes 1–4 and 7 | 10 clock ends, no flag | identical verdicts | — | identical to MS |
| Harness dev 1–1,000 (13 families + mirror) | — | 13 byte-identical; `enemy-press` moves 78 scenes: done 251 → 254, deadlocked 32,842 → 32,893, give-ups 3,105 → 3,079, `fo_move_max` 39.30 → 38.92, M1 sum 3,956 → 3,515 | (§19.12) | against MS: 13 byte-identical; `enemy-press` moves 78 (deadlocked 32,828 → 32,859, give-ups 3,090 → 3,059, M1 4,004 → 3,577); `mirror` as MS |
| Showcase (§18.6 item 1): run; units over their diameter | none; #4 1.00, #11 1.19, #23 1.00 | **#6, 18 ticks, 1.39 away (targetless attack-mover)**; #4 1.23, #6 2.77, #10 2.00, #23 1.01 | none; none | none; **#10 2.06** (a pursuer walking to a ring slot, ticks 372–390) |
| Showcase lane fight | 296–601, P0 (5 left) | 296–681, P0 (3 left) | 296–761, P1 (1 left) | 296–660, **P1 (3 left)** |

**Reading.** `D-H7t` does what §20.1 predicts and nothing else on the matrix, the clashes and twelve harness families:
battle 41's boxed stand is gone with and without `D-H7s`, and with `D-H7s` no matrix run is flagged and the four slow
seeds end as on M. Two costs show, both through mechanisms already registered:

- **The showcase, through B-294.** The showcase contains rings `D-H7t` changes (its first difference is P1 pursuer
  #18's step at tick 299, chasing rhino #12; `WP35` names the ring). With rings that now read occupied, pursuers are sent to slots
  past a line's end more often, which is B-294's slot detour: under SB, P0 #10 pursues #18 from a slot west of its line
  and walks 1.5 west (ticks 372–390), 2.06 away in all. Under B alone the divergence also lets B-292's own walk-away
  appear (#6, targetless, a run of 18 ticks), which `D-H7t` does not steer and `D-H7s` removes. The lane fight still
  flips to P1 under SB, as under MS.
- **`enemy-press`, mixed:** fewer give-ups and reversals, a few more deadlocked unit-ticks; judged in `WP35` against
  M's intervals (§16.8), not here.

The probe therefore predicts that `D-H7t` meets its own bars except the showcase, and that `D-H7s′` on top of it fails
§19.9 item 1 by one pursuer's slot detour (B-294). §20.6 and §20.8 are written so that this outcome is decided by the
registered rules, not by reading the probe.

### 20.5 Tests (red first where marked)

`crates/sim_core/src/movement/frontier.rs` test module (scenes built directly on a small map with a plateau, as the
module's other tests build theirs; no matrix battle is loaded):
1. `a_ring_over_high_ground_keeps_the_shadows_of_bodies_at_its_foot` (**red** on M): an air target hovering over a
   plateau (level 1, no ramp) 3 from its edge; two allied ranged attackers engaged on the low ground at the edge of their
   band, 2.39 apart; a ground pursuer behind the gap between them, its bearing point on the ring between their discs.
   The offered free arcs do not contain the pursuer's bearing, and `frontier_aim` is not `Straight` at it (on M: the
   ring reads 0°–360° and the aim is `Straight`).
2. `a_ground_target_on_high_ground_keeps_the_shadows_of_ranged_attackers_below` (**red** on M): the same with a ground
   target standing on the plateau; the same assertions.
3. `a_body_across_a_cliff_from_its_nearest_ring_slot_casts_no_ring_shadow` (green before and after): a low-ground
   target, an ally standing on a plateau above the ring, the ring slot nearest it on the low ground; no shadow (the
   cliff-separation invariant is kept).
4. `a_body_at_a_high_ground_slot_of_a_low_ground_target_shadows_that_slot` (**red** on M): a ranged ring of a low-ground
   target reaching up onto an adjacent plateau; an ally standing on the plateau at the ring; its shadow is kept, since
   a pursuer at that slot would touch it.
5. `frontier_ring_cache_is_bit_identical_to_uncached_evaluation` gains test 1's scene and a foundation ring with a
   cliff (green before and after).

`crates/sim_core/tests/horizon_cliff_ring_tests.rs` (new; integration through `SimWorld`; archetypes chosen from the
shipped catalog by capability, as `sim_fixtures` scenes do: a ranged ground unit with an anti-air weapon and an air
unit; no slug in the test):
6. `a_ranged_pursuer_boxed_below_a_cliff_top_target_does_not_stand` (**red** on M): test 1's scene in a world, the
   target holding position with enough health to outlive the window, the two partners on attack orders, the pursuer on
   an attack order; over 150 ticks the pursuer never spends 100 contiguous ticks with its target out of reach and
   within 0.1 of one point (the registered classifier's `R` rule, §19.9), and it is never aimed `Straight` at a point
   inside a partner's disc plus its own radius.
7. `the_slot_and_centre_predicates_agree_on_a_target_on_its_pursuers_ground` (green before and after): in test 6's
   scene with the target moved onto the low ground, for every body in the ring's radial band `occupies_ring_ground`
   equals `on_connected_ground(map, spec.pred, body.pos)` on each of 50 ticks (the two predicates agree wherever the
   target's centre is connected, which is why `D-H7t` moves nothing else).

No test asserts a figure of battle 41, of the showcase or of any harness seed.

### 20.6 Arms and acceptance for `D-H7t` (registered now, before any build; development seeds and XD only)

**Arms.** **M**: `main` at the branch base. **M+T**: `D-H7t`. For information: **S** (`Solver`). "Not worse" is
§16.8's. The stall classifier is §19.9's, unchanged (scratch `stall_probe.rs`, `stallsum.py`).

1. **Matrix** (1,464 runs, the 24 development seeds, F31) and **clashes 1–4 and 7**: no run of M+T shows a stall
   (`T` or `R` flag); no stall end where M resolves; expectation misses not above M's, except a restatement under
   §19.9 item 3's terms (no flag, the claim's winner unchanged, restated in `matchup_matrix.ron` with its trace); every
   moved battle attributed to `D-H7t` by a trace naming a ring whose centre is not ground-connected to the bodies it
   dropped on M. **Battle 41**: all six survive on every seed; no `R` flag; for seeds 4, 7, 16 and 20 report #4's
   longest standing run, its first tick in reach (or none) and its walk.
2. **Harness**, development 1–1,000, all 13 families and the mirror, `--permute 7`; **XD** 7,000,001–7,010,000, all 13
   families: §19.9 item 2's measures and bars; H-3 0 of 14,000; every moved scene listed with its family.
3. **Showcase** (§18.6 item 1's tools), **reported and attributed, not a bar for `D-H7t`:** runs, units over their
   diameter, first differing tick and the unit and ring that cause it, the lane fight's end and winner. Each new
   run or over-the-bar unit is traced to its mechanism: a targetless attack-mover's walk (B-292, which `D-H7t` does not
   steer), a pursuer's slot or target choice (B-294), or a step `D-H7t` produced otherwise. **Only the last is a
   failure of `D-H7t`** (S-H34). Why the showcase is not a bar here: §18.6 item 1 is B-292's bar, the showcase is
   chaotic downstream of any change to a ring it contains (§20.4), and `D-H7t` fixes a different defect; B-292's bar
   is applied, unchanged and absolute, to `D-H7s′` (§20.7).
4. **Speed:** C-0 callgrind, every row ≥ 54 projected ticks/s; release bench ≥ 25 ticks/s (S-H32).
5. **Determinism and `Solver`:** goldens on the four builds (re-recorded once if they move, each first differing
   checkpoint traced to `D-H7t`); CS = S byte for byte.
6. Clippy, C3, C8, C10–C14 green.

### 20.7 `D-H7s′`: the return of the forward half-plane (conditional on `D-H7t` kept)

`D-H7s` returns as §19.4 wrote it (scope, attribution, fallback, mechanics of `a4295b7d`, `HORIZON_FIRING_LINE_MAX_TURN`
removed), with one correction, decided here:

    HORIZON_HALF_PLANE_TURN = HORIZON_BODY_MAX_HALF + 1 + HORIZON_CLEARANCE_MARGIN = 16_384 + 1 + 522 = 16_907 (≈ 92.87°)

- **The off-by-one (§19.12, recorded deviations).** `ArcInterval` blocks its ends (`blocks`: `diff <= half`), and
  `FreeArcList::subtract_intervals` turns `centre ± half` into the closed segment `[lo, hi]`, so the first free angle
  beside a shadow lies **one** binary unit past its edge, and `closest_angle_with_margin` offers it `margin` units further
  on. A single touching ally centred exactly on the bearing therefore leaves its nearest admissible bearing at
  16,384 + 1 + 522 = 16,907, one unit beyond the reverted 16,906, and §19.4's stated property ("any one ally, however
  close, leaves its tangent free") failed for that one offset, which is the commonest one: a rear unit straight behind
  its front partner in a column.
- **Decision: 16,907.** The `+ 1` is not a tuning: it is the inclusive edge of the interval convention, named in the
  constant's doc beside the two existing addends. The alternative (keep 16,906 and restate the property "for every
  offset but zero") keeps a rule whose own derivation it fails in the case it was written for. The difference is one
  binary unit (0.0055°); no probe is re-run for it (the probe's SB used 16,906; S-H35 measures the built constant).
- **Test.** §19.8 test 3 gains a twin, `a_rear_attack_mover_touching_a_partner_exactly_on_its_bearing_slides_round_it`
  (**red** with 16,906, green with 16,907): the partner centred on the bearing at distance 1.24 (radius sum 1.25); the
  step is non-zero and turns at most `HORIZON_HALF_PLANE_TURN`. `tuning.rs` gains a unit test that a shadow of half
  `HORIZON_BODY_MAX_HALF` centred on the desired bearing leaves `closest_angle_with_margin` an answer within
  `HORIZON_HALF_PLANE_TURN` and none within one unit less.
- **Acceptance.** §19.9 items 1–8 unchanged, with **M+T** (the branch with `D-H7t` kept) as the base in place of M, and
  **M+T+S′** as the arm. §19.8's tests 1–7 return with it. Battle 41: all six survive on every seed and no `R` or `T`
  flag (S-H30's bar, now measured with B-296's cause removed).
- **The showcase's lane fight (S-H31 unchanged).** The probe of §19.6 flipped the close lane fight to P1 (one
  survivor) under `D-H7s`; §20.4 reports SB's. If the take's scenes no longer show what their captions say, or the
  owner's B-292 report is judged not cured, the take and figures go to the orchestrator as an owner question (Q0180),
  not decided by the implementer; nothing is tuned to restore the earlier winner (charter §8).

### 20.8 Stop rules (fixed in advance)

- **S-H33.** If `WP34` finds the premise false (on M, tests 1, 2, 4 or 6 are not red; or battle 41's #4 is not aimed
  `Straight` at a bearing point inside the gap on seeds 4, 7, 16 and 20 with the ring read free), the implementer stops
  and reports; no other reference point is tried.
- **S-H34.** If M+T shows a stall in any matrix run or clash, adds a stall end where M resolves, worsens a §20.6 item 2
  family, or shows a showcase detour traced to a step `D-H7t` itself produced (§20.6 item 3), `D-H7t` is reverted,
  B-296 stays open, and `WP36` does not start. No variant is fitted: in particular no other reference point (the pursuer, the target's footprint edge, a radius) is tried without a new
  traced mechanism in an orchestrator amendment.
- **S-H35.** `D-H7s′` is measured on M+T. If M+T+S′ fails §19.9 item 1 (a run, or any armed unit's away-projection
  over its diameter) or meets S-H30's condition (a stall in any matrix run or clash, a §19.9 item 2 family worse, item
  4 broken), `D-H7s′` is reverted and B-292 stays open; `D-H7t` stays. No limit is tuned or widened past
  `HORIZON_HALF_PLANE_TURN`. If item 1 fails by a pursuer's slot or target choice (B-294, as the probe predicts for
  #10), the handback says so with the trace: the next amendment is B-294's, and `D-H7s′` returns after it, unchanged.
- **S-H36.** As S-H31: the showcase's lane fight and the owner's B-292 report go to the owner, not the implementer.
- S-H32 (speed), S-H7 (as amended) and S-H16 apply unchanged.

### 20.9 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP34` | Scratch baselines at the branch base (tools of `~/scratch/hz-a16/` and `~/scratch/hz-a15/`, never committed): M on §20.6 items 1–3; battle 41's trace of §20.1 reproduced with `dbg.patch`; tests 1–7 written, the red ones red on M; S-H33 | S | this amendment and `hz-a15` on `main` | baselines in evidence; S-H33 not fired |
| `WP35` | `D-H7t` (§20.3): `occupies_ring_ground` at the four sites, the uncached `ref_pt` removed from the body filter, rustdoc on both functions naming the rule and the invariant; tests 1–7; arm M+T on §20.6 items 1–6; keep or revert (S-H34, S-H32) | S | `WP34` | per-arm table recorded; commit kept or reverted |
| `WP36` | Only if `WP35` is kept: `D-H7s′` (§20.7): `a4295b7d` re-applied with `HORIZON_HALF_PLANE_TURN` = 16,907 and its doc, §19.8's tests 1–7 and §20.7's two tests; **first** §19.9 item 1 (the showcase probe, minutes) on M+T+S′, and only if it passes, items 2–5; keep or revert (S-H35, S-H32) | M | `WP35` kept | per-arm table recorded; commit kept or reverted |
| `WP37` | Goldens and pins once, after the last kept rule (§19.9 item 6); storyboard take on radv and re-time under a short note if the lane fight moved (§19.9 item 7, S-H36); `DESIGN.md`: **B-296** fixed (or open with figures), **B-292** fixed (or open with figures), **B-294** restated with §20.3's receding-slot figures; evidence §10.20; Q0180 updated; a verifier's package gate green | S | `WP35` (and `WP36` if run) | records on the branch, package gate green |

Evidence §10.20 records: trees and commits; that no held-out set was played, traced, replayed or read; §20.1's trace
and §20.4's probe as information; M, M+T (and M+T+S′) on every item; the classifier's verdict on every both-alive end
and every flagged run; each restated expectation with its trace; C-0, bench and the goldens' first differing
checkpoints; the storyboard's scene ticks.

### 20.10 For the owner (Q0180, an update, not a new question)

This amendment follows Q0180's default (a). It needs no new decision to proceed: B-296 is a defect of the frontier's
ring model, and its fix uses no new freedom. Three points are put to the owner as information with defaults:

- The boxed unit could also be let through by the in-band nudge the owner's 2026-11-29 rule permits (Q0164 (b)). The
  default keeps Q0164 (a); it is raised only if `D-H7t` fails (S-H34).
- Under `D-H7t` the boxed unit walks round its line to a free slot rather than standing; in battle 41 the slots on its
  chosen side fill first, and it can spend the rest of a short fight walking (B-294's slot choice). The default records
  it under B-294 and fixes it with B-294's amendment.
- The probe predicts that `D-H7s′` will still not ship after `D-H7t`: on the showcase one pursuer (P0 #10) walks 2.06
  to a slot past its line's end (B-294), over B-292's bar, and the lane fight still flips to P1 (3 left). If `WP36`
  confirms it, B-292's fix needs B-294's first; the default is then to plan B-294 next (one amendment), with `D-H7s′`
  and the call for help (`D-H7r′`, §19.7) returning after it.

### 20.11 As built (Amendment 16)

Implementation agent, 2026-12-05; evidence §10.20. Development seeds and XD only (the 24 matrix seeds on F31, clashes
1–4 and 7, the showcase's own seed, harness development 1–1,000, XD 7,000,001–7,010,000 as §20.6 item 2's bar); no
held-out set played, traced, replayed or read.

- **`WP34`.** S-H33 not fired. Battle 41's traces of §20.1 reproduce byte for byte with `dbg.patch` (seeds 4, 7, 16,
  20): #4 is aimed at its bearing point between #2 and #6 (inside both their discs plus its own radius on 92–94 of its
  94–96 pursuit ticks), `Straight` on every pursuit tick of seeds 4, 16 and 20 (83 of 96 on seed 7, the other 13 `Gap`
  at the same point), with the ring read free 0°–360° (seed 7: terrain only). Tests 1, 2, 4 and 6 are red on M
  (1 and 2: no partner shadow on the bearing; 4: no shadow at the plateau slot; 6: the pursuer aimed inside a
  partner's disc); test 3 green; test 5's new scenes green.
- **`WP35` (`D-H7t`), `d472a6af` (with `1626c76e`'s test lints), kept.** As §20.3, with the helper returning a
  `Result` (a math fault in `slot_point` is a fault, as at every other ring site). M+T on §20.6: item 1 met (no flag,
  verdicts identical to M, misses 4 = 4, battle 41 alone moves and every ring the two predicates read differently in
  the matrix is battle 41's); item 2 met (dev: 13 families byte-identical, `enemy-press` 78 scenes moved inside M's
  intervals; H-3 0 of 14,000; XD: 12 families byte-identical, `enemy-press` 819 of 10,000 scenes moved, every measure
  inside M's interval); item 3 reported (below); items 4–6 met. Battle 41 on seeds 4 / 7 / 16 /
  20: #4's longest standing out of reach 4 / 5 / 5 / 11 ticks (M 92 / 93 / 90 / 92), walk 12.35 / 12.33 / 11.95 /
  11.77 (M 4.46–4.70), first in reach only on seed 20 (tick 123); all six survive on all 24 seeds.
- **`WP36` (`D-H7s′`), built `b7963066`, reverted `d79142b3` (S-H35).** §19.4's rule with `HORIZON_HALF_PLANE_TURN`
  = 16,907; §19.8's tests and §20.7's two tests (both red with 16,906). §19.9 item 1 first: no run, but P0 #10 projects
  2.06 away (bar 0.75): from tick 368 it pursues #18 (out of reach) and walks 1.6 west, away from it, to tick 388 — a
  pursuer, outside `D-H7s′`'s scope, the slot detour of B-294, as §20.4 predicted. Items 2–5 not run. The lane fight
  under M+T+S′ ends at tick 660, P1 the winner (3 left).
- **`WP37`.** Goldens: `golden_replay` re-recorded once for `D-H7t` (first difference checkpoint 4, ticks 151–200; the
  first ring read differently at tick 148), proved on native debug and release and `wasm32-wasip1` debug and release;
  `golden_replay_orders` unchanged; schema unchanged (made again on schema 77 after merging `main` `3c361f48`).
  Pins: `horizon_wp21_tests`' `Horizon` `enemy-press` 311 checksum
  (one of the 78 moved development scenes) re-pinned; every other matrix-reading and pinned test unchanged and green.
  Storyboard: `showcase take --take battle` on radv at `d79142b3` complete (1,252 frames); the lane fight is the
  viewer's (P0, 3 left, tick 681, inside `clash` 299–719), so no re-time; `march` (event-driven) now runs 59 frames
  (37 before) and `assault` starts at tick 956 (868). Contact sheet `~/scratch/hz-a16/showcase/sheet_battle.png`.
- **Recorded deviations from the plan's text.** Test 7 lives in `frontier.rs`'s test module, not in
  `tests/horizon_cliff_ring_tests.rs`, because `occupies_ring_ground` is private and no test-only public API was
  added; it therefore does not compile on M. Test 6's scene is test 1's three units alone: on M its pursuer is red by
  the aim clause (aimed inside a partner's disc from its first pursuit tick) but does not stand 100 ticks, since with no
  rear allies behind it the steering backs it round the south partner. `WP36` was built and its first bar measured
  while `WP35`'s XD bar was still running, in place of strictly after `WP35`'s verdict; it was reverted either way.
  `WP9`'s test `firing_line_turn_cap_waits_behind_wide_allied_rank_and_continuity_rejects_snapback` asserted that a
  single touching ally centred on the bearing makes a capped walker wait, which §20.7 corrects; under `D-H7s′` its
  first assertion read that the walker slides within the half-plane (reverted with `D-H7s′`).
- **What `D-H7t` changes beyond cliffs.** `on_connected_ground` is a straight-segment test (no cliff and no unpathable
  cell between the two points), so the rings the two predicates read differently are not only cliff rings: in the
  showcase, P1 #17 stands on the plateau at the ring slot of P0 rhino #12 below (shadow now kept, first difference tick
  299, §20.3's ground-target case); in `enemy-press` every difference (137,907 ring-body reads on development 1–1,000)
  is a body standing inside a small ring, connected to its centre but across a wall from its own slot, whose shadow is
  now dropped; no foundation ring is among them.

## 21. Amendment 17 (planning agent, 2026-12-05) — B-294: the Pursuit Has No Reference to Its Target; Rules `D-H7w` (an Out-of-Reach Chase Is Kept), `D-H7u` (the Target Half-Plane) and `D-H7v` (the Boxed Pursuer Presses Its Line Within Its Band), Then `D-H7s′` and `D-H7r′` (`WP38`–`WP44`)

- **Author:** a planning agent for the orchestrator, under open question Q0180's default (a) and Amendment 16's
  handback (S-H35: "the next amendment is B-294's, and `D-H7s′` returns after it, unchanged"). Charter §6, full plan:
  the rules move battle outcomes, goldens and the showcase. **Branch:** a package branch from `main` once `hz-a16`
  (Amendment 16 as built: `D-H7t` kept, `D-H7s′` reverted) is merged; Horizon is `main`'s movement, `Solver` stays
  selectable and its movement byte-identical (S-H7 as amended).
- **Inputs:** §18–§20 and their as-built records (§18.10, §19.12, §20.11), evidence §10.18–§10.20, the rows of B-13,
  B-292, B-293, B-294, B-295 and B-296 in `DESIGN.md` §4; Q0164's answer (a); `D-H7s′` as built (`b7963066`, reverted
  by `d79142b3`) and `D-H7r` (`a2180baf`) with the R′ predicate (`~/scratch/hz-a15/Rp.patch`), still in git or scratch.
- **Evidence** (scratch, never committed): `~/scratch/hz-a17/`: `logs/PREREG.md` (the probe of §21.4, written before
  any prototype arm was measured, with two addenda written before their arms were measured), `S.patch`
  (`b7963066`'s crates), `Rprime.patch` (`a2180baf` + R′ on the `hz-a16` tree), `U.patch`, `U2.patch`, `W.patch`
  (the prototypes of §21.4; `SU*.patch` combine them with `D-H7s′`), `dbgS.patch`, `dbgU.patch`, `dbgSUR.patch`
  (`~/scratch/hz-a16/dbg.patch` ported onto those trees), `scripts/` (`build17.sh`, `measure17.sh`, `switches.py`:
  live target switches between out-of-reach targets in a probe log), `bin/`, `assets/H` (the `hz-a16` tree's catalog,
  maps and scenarios, schema 77), `tr/<arm>/` (showcase traces `probe.txt` + `dbg.txt` for T, TS, TR, TSUR;
  `tr/b31/s2-U.dbg`), `o/<arm>/` (showcase `probe.txt`, `detour.md`; matrix `stall.txt`, clash `cstall.txt`). Tools
  reused: `~/scratch/hz-detour/scripts/` (`detour_probe.rs`, `detour.py`, `analyze.py`), `~/scratch/hz-a15/scripts/`
  (`stall_probe.rs`, `stallsum.py`, the registered classifier of §19.9), `~/scratch/hz-a16/scripts/` (`awaysplit.py`,
  `lanewin.py`), `~/scratch/hz-a16/F31.ron` (the matrix fixture, identical to the tree's). Every trace and probe is on
  development seeds: the showcase's own seed, the 24 matrix seeds on F31, clashes 1–4 and 7, battle 31 seed 2. No
  held-out set was played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, Amendment 6's sets,
  500,001–500,016, HZ-C2's showcase and crowd seeds); XD was not played; no harness family was run.
- **Base reproduced.** T = `hz-a16` `37ce9760` (crates of `d472a6af` with `main`'s schema-77 merge). T's showcase
  probe reproduces §10.20's M+T exactly (lane fight 296–681, P0 3 left; run #6 t367–384; over the bar #4 1.23, #6
  2.77, #10 2.00, #23 1.01) and T's classifier output on the matrix is byte-identical to `~/scratch/hz-a16/o3/T`'s.
  TS = T + `D-H7s′` reproduces §20.11 (#10 2.06, its only over-the-bar unit; lane fight 296–660, P1 3 left).
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (2026-11-24, 2026-11-29); the forbidden
  sets; B-275's reservation of HZ-C2 (§17.9); §18.3's reading of the 5.0.14 data; F31; `D-H7t`; the registered stall
  classifier (§19.9) and the showcase bar (§18.6 item 1), both unchanged. **Q0164 (a) is not reopened by this
  amendment**: `D-H7v` needs the owner's ruling (§21.10) and is not built before it.

### 21.1 The trace: three mechanisms

**Scene.** The showcase's lane fight (§18.1): P0's firing line (pulse bots and rhinos, anchored, firing from the edge
of their reach) stands at y ≈ 32–33, x 21.5–25.5, against the plateau's west face (x ≈ 25.5, y 27–35); P1 stands north
of the plateau's north edge (y ≈ 37–38). Rear P0 pulse bots acquire P1 units 6.0–6.6 away against a reach of
5.73–5.875 (`r_eng`), so they are pursuers 0.4–0.9 out of reach **behind their own firing line**.

**Mechanism 1: the frontier sends the pursuer to the nearest free ring slot, wherever round the ring it lies.** When
the ring point on the pursuer's own bearing is held (by the line's bodies, or lies on terrain its disc does not fit),
`build_candidate_angles` offers the endpoints of every free arc and `prefilter_candidate_angle` scores them by
`0.6 × chord + ½ × arc × r_eng` (less the kept-slot and side bonuses), while a stand (`standby_target_eval`) carries
`FRONTIER_STANDBY_PENALTY` (60). So any admissible slot, however far round the ring and however the pursuer must walk
to reach it, beats waiting. For a pursuer behind its line the nearest free endpoint is past the line's end, and the
walk to it runs along the back of the line.

- **T, P0 #10, pursuit of rhino #26** (ticks 376–398; `tr/T/dbg.txt`). #10 at (22.72, 31.62), #26's centre (23.28,
  37.86), 6.27 away, `r_eng` 5.855. Own bearing −95.1° lies in the line's blocked arc (250.2°–301.2°, i.e. −109.8° to
  −58.8°); the aim is `Gap` at the arc's west endpoint, −111.2°, ring point (21.16, 32.40), 1.75 away. As the line's
  west end fills, the endpoint recedes: −113.6° (t379), −118.3° (t388), −120.7° (t391). #10 walks 2.3 west (x 22.72 →
  20.42) and never reaches its reach.
- **TS, P0 #10, pursuit of #18** (ticks 368–388; `tr/TS/dbg.txt`, the run that reverted `D-H7s′`). #10 at (25.34,
  31.28), #18's centre (26.32, 37.54), 6.33 away, `r_eng` 5.73. Own bearing −98.9° lies 0.7° inside the blocked arc
  229.5°–261.7°; the free arc east of it reads open but its ring points lie on the plateau (the disc does not fit,
  `prefilter_candidate_angle` drops them), so the only admissible candidate is the blocked arc's **west** endpoint,
  −131.9°, ring point (22.49, 33.27), **3.47 away behind the line** (chord occlusion 4.49 for this `Acquired` chase).

**Mechanism 2: the pursuit's steering has no reference to its target.** The pursuit steers to the slot (or a route
waypoint) with `HORIZON_MAX_TURN` (~160°) off that goal, as every walk did before `D-H7s`; nothing bounds its turn
off the bearing to the target, so when the line blocks the goal's bearing it chooses steps 90°–165° off the target.

- **T #10 → #26:** desired bearing 153.5° (to the slot), allies touching ahead (`touchfront`), chosen 165.3°,
  −159.0°, −140.5°, 175.2°: 81°–136° off the target's bearing (84°).
- **TS #10 → #18, a pocket:** #10 stands in the corner between the plateau face (wall shadows east, `walls=1`),
  anchored #11 (0.95 NW) and #12 (1.50 N) of its line and rear #8 (0.75 W). The only free arc is 233.7°–278.2°
  (south-south-west); chosen −118.0°, −123.5°, −135.6°, −149.3°, −164.6°, then 178.7° to 160.7° as it walks west:
  it **backs out of the pocket** south (0.6) and walks 1.6 west behind the line, 2.06 away in all (awaysplit: pursuit
  of #18 0.98, the earlier pursuit of #17 0.89 by the same pattern).
- **R′ (T + the call for help to attack-movers), P0 #11 → #22** (ticks 392–430; `tr/TR/dbg.txt`): #22 stands across
  the plateau's north-west corner; the route's waypoint is the corner (25.58, 35.07), desired 81°–83°; the line and
  the plateau face close it, chosen −50° to −75°: #11 backs south-east along the wall face, §18.1's pattern in a
  pursuit (3.54 away in the fight).

**Mechanism 3: an out-of-reach acquired chase is re-chosen every tick.** `decide_acquisition` keeps a target only while
it is in reach (B-9, Phase 4 evidence `2026-11-05-sc2-deviation-fixes` §4.6: "once the target is out of reach or lost,
it takes the best candidate by the whole key, the closest among equals"). `D-H7e` blocks only the swap straight back to
`left_target` while the slot is on the current target. So a pursuer out of reach takes whichever equal enemy is
closest this tick. On T the lane fight has six live switches between out-of-reach targets (#20 t329, #8 t373, #10
t399 #26 → #25 at 6.55 → 6.15, #23 t570 and t571 #5 → #4 → #6, #10 t573); under R′ 23 (`scripts/switches.py`), among
them §19.7's #26 (11 → 12 → 13), whose swings east and west follow the switch of slot side. None came from the
frontier's spill-over (no spill evaluation precedes any of them in the traces).

**Why the three combine.** Mechanism 3 picks the enemy, mechanism 1 the slot past the line's end, mechanism 2 the step
that backs out or walks behind the line to it. B-294's figures are all of this shape.

### 21.2 StarCraft II 5.0.14

- **Pursuit.** There is no engagement ring. A unit attacking out of range moves to attack range; its path is planned
  on terrain and structures, local avoidance slides it round units that will not move (§19.2, §20.1). It does not plan
  a walk round the far end of its own line. The rear rank presses on the front: the owner's rule of 2026-11-29 permits
  allies to nudge attacking units within their weapon band, which Q0164 (a) chose not to use in Horizon's queues.
  Observed play, marked so (charter §8); the data has no field for it beyond `PushPriority` (`CUnit`).
- **Keeping an acquired target out of range.** Liquipedia *Automatic Targeting* (evidence `2026-11-05-…` §4.1): a
  chosen target "will remain the target until it ceases being a valid target …, leaves the weapon range or a
  higher-priority target enters the weapon range". The sc2mapster account of `CWeapon` *Acquire Target Sorts*
  (mirror `Data__Weapons__Legacy.wikitext` 41–48, paraphrased): without the weapon option `ContinuousScan` a new target
  sort is requested only when the previous target is dead or invalid. **5.0.14 data:** `ContinuousScan` is set on two
  weapons only, `PointDefenseLaser` (`liberty` WeaponData:80) and `BuildingShield` (`swarm` WeaponData:84); no unit
  weapon the catalog models sets it. A weapon loses a target that moves `RangeSlop` beyond its `Range` (`core`
  WeaponData:12, default 1; mirror lines 377–379), which is "leaves the weapon range". So a chase acquired out of range
  is kept against equal candidates until the target is lost (dead, invalid, out of sight, beyond the leash), leaves
  the range it was in, or an outranking or in-range candidate appears; B-9's re-choice every tick is a reading of "out
  of reach" that the data does not support for a chase that was never in reach. **Basis flagged** (§16.1 item 3): the
  re-sort rule is the wiki's account of the editor, the data supplies only which weapons opt into continuous scan.

### 21.3 The geometric conflict the probe found

A rear pursuer in a pocket or boxed between engaged partners (TS #10; battle 31 seed 2 #6, §21.4) has free bearings
**only behind it**. Under the registered bars it may neither stand there for 100 ticks out of reach (the classifier's
`R` rule, §19.9) nor back out more than its diameter over the fight (§18.6 item 1's pursuit clause). Within Q0164 (a)
(engaged partners are hard and get no contact share, §20.1) a steering rule can only choose between the two, so no
steering rule alone can pass both bars in such scenes; the probe confirms it in both directions (§21.4: U waits and is
flagged 35–43 times, U2 backs out and fails the showcase). The way out that removes the box rather than choosing how to
fail is the owner's own permission: the boxed pursuer presses its engaged partners forward within their bands, as
StarCraft II's rear ranks press on the front (`D-H7v`, §21.6). That is Q0164's question in a new case, so it goes to the
owner (§21.10).

### 21.4 Feasibility probe (information; pre-registered in `logs/PREREG.md`; one run per arm)

Prototype rules (scratch only): **U** = `D-H7u` as §21.6 states it, with the ranged predicate approximated by
`max_reach > 2 r + FRONTIER_MELEE_REACH_CUTOFF`; **U2** = U except that a pursuer the half-plane leaves without any
admissible bearing backs out with `HORIZON_MAX_TURN` as on T (registered in the first addendum after U's flags were
traced, before U2 was measured); **W** = `D-H7w` without the re-sort on leaving reach; **S** = `D-H7s′`
(`b7963066`); **R** = the call for help to attack-movers with the R′ predicate. The showcase measure is §18.6 item 1
(`detour.py`; bar a body diameter, 0.75 for a pulse bot); the matrix measure is the classifier's flags (§19.9).

| Arm | Showcase run | Units over the bar (away) | Lane fight | Matrix flags (`R`/`T`) | Verdicts (decisive / stall / set-up / clock) |
|---|---|---|---|---|---|
| T | #6 t367–384 | #4 1.23, #6 2.77, #10 2.00, #23 1.01 | 296–681, P0 3 | 0 | 1,275 / 144 / 19 / 26 |
| TS | none | #10 2.06 | 296–660, P1 3 | (§20.11, not run) | — |
| TR | none | #9, #11 3.54, #21, #22, #26 1.22 | 296–638, P0 3 | — | — |
| TU | none | #6 1.10 (targetless, B-292) | 296–668, P0 2 | **35** (31 ×11, 34 ×2, 39a ×21, 39b ×1) | 1,270 / 147 / 21 / 26 |
| TSU | none | **none** | 296–602, **P1 5** | **43** (31 ×14, 34 ×3, 39a ×21, 39b ×1, 41 ×4) | 1,271 / 148 / 19 / 26 |
| TSUR | none | **none** (#10 0.72, #23 0.47) | 296–663, **P1 4** | — | — |
| TU2 | none | #8 1.38 (targetless), #10 2.32, #24 0.84 | 296–682, P0 2 | — | — |
| TSU2 | #10 t347–361 | #4 1.17, #8 1.15 (targetless), #10 1.66 | 296–597, P1 5 | **0** | 1,274 / 148 / 17 / 25 |
| TSU2R | none | #9 1.17, #11 0.76 | 296–699, P1 2 | — | — |
| TW | #6 t367–384 | #4, #6, #10 | 296–741, **P1 1** | **0** | 1,273 / 144 / 19 / 28 |

Clashes 1–4 and 7: no flag under TU or TSU. Live switches between out-of-reach targets in the lane fight: T 6, TW 2
(the two left are a target leaving scan range, which W re-sorts).

**Reading.** (1) The target half-plane cures the walk-away: with it and `D-H7s′` no unit of the showcase is over its
diameter, with and without the call for help (TSU, TSUR). (2) It does so by making boxed pursuers wait: TU's and TSU's
flags are rear pursuers standing 100–206 ticks out of reach behind engaged partners. Battle 31 seed 2, #6 (TU,
`tr/b31/s2-U.dbg`): it touches anchored #3 (1.116) and #9 (1.116), radius sum 1.125, whose shadows leave only
150°–199°, behind it, against a target to the east; zero step from tick 52 to 161. On T it backs out, walks round and
fires. (3) Letting the boxed pursuer back out (U2) removes every flag but brings the back-outs back to the showcase
(TSU2 #10 1.66; TU2 #10 2.32, worse than T). (4) `D-H7w` alone adds no flag, removes four of T's six live switches, does not cure the
showcase, and flips the lane fight. (5) Every arm with `D-H7s′` flips the lane fight to
P1 (S-H36). The probe is the basis of §21.3, not of any constant: no figure of it is a bar.

### 21.5 Candidates weighed

1. **The target half-plane alone (`D-H7u`, strict).** Cures the showcase, flags 35–43 runs: rejected **alone**; kept
   as the steering half of the fix, with `D-H7v` as the box's exit.
2. **The half-plane with a back-out when boxed (U2).** Matrix clean, showcase not cured: rejected; under option (c) of
   §21.10 it is what would be built.
3. **Stand instead of walking to a far slot** (raise the stand against far slots in the frontier's score). It produces
   U's waits by construction (a stand out of reach is the classifier's `R`), and needs a new distance constant. Not
   taken.
4. **Cap the pursuit's turn off its goal** (`D-H7q`, §19.3's Q). Refuted twice: it bounds the turn off the slot, not
   off the target (§19.7, TS #10's steps lie within 92° of the slot), and it breaks melee wraps (battle 26). Not taken.
5. **Slot reservation among pursuers** (a pursuer's claimed slot shadows the ring for its allies). Addresses the
   receding slot (T #10) but not the pocket or the back-out, and is a new shared state. Not taken; recorded under
   B-294 for the build's records if the receding slot alone fails a bar.
6. **Restate the showcase bar's pursuit clause** (back-outs from a box with no forward exit not counted). The bar is
   the measure of the owner's B-292 report: the owner's call, option (c) of §21.10.
7. **The in-band nudge for a boxed out-of-reach pursuer (`D-H7v`).** Removes the box; needs Q0164's ruling for this
   case. Taken, conditional (§21.10 option (b)).
8. **Keep an out-of-reach acquired chase (`D-H7w`).** Sourced (§21.2), removes mechanism 3; taken, independent of
   Q0164, built first.

### 21.6 The rules

#### Rule `D-H7w` (required, Horizon only): an acquired chase out of reach is kept

In `decide_acquisition`, under `MovementPipeline::Horizon`, for an `Engagement::Acquired(current)` whose target is not
in reach (`reachable_current` is `None`), the scan's `best` replaces `current` only when one of these holds:

1. `best` outranks `current` (`TargetPriorityKey::rank`, strictly greater; unchanged);
2. `best` is inside weapon reach (`reaches_from_here`), "a target enters the weapon range";
3. `current` is no longer a scan candidate (out of sight, out of scan, filtered), or is lost to fog, dead, invalid
   or beyond the leash (the existing `without_candidate` and `AbandonAttack` paths, unchanged);
4. `current` **left reach**: it was in reach at the end of the previous tick (the B-9 case, "leaves the weapon
   range"); then B-9's re-sort by the whole key applies, as today.

Otherwise `current` is kept. `D-H7e` (`left_target`) is subsumed for equal-rank out-of-reach candidates and stays for
the rest. **State:** item 4 needs one fact from the previous tick. The implementer uses an existing field if one
already records it exactly (for example the weapon's own target being `current` while in reach); otherwise a
`MovementMemory` flag `chase_in_reach`, written where `aim_if_in_range` settles, hashed in the checksum (schema bump,
recorded). `Solver` keeps B-9 unchanged (S-H7). **Constants:** none. **Mechanics:** integer comparisons on the
existing key; no allocation.

#### Rule `D-H7u` (required): the target half-plane for a ranged pursuit blocked by allies

In `horizon_step`, for a **ranged** pursuit out of reach (the frontier's `is_melee` false for the pursued target:
weapon reach above `FRONTIER_MELEE_REACH_CUTOFF`; `HorizonInput` carries the target's predicted centre as
`pursuit_anchor`), with at least one allied shadow in the scan, every admissible bearing lies within
`HORIZON_HALF_PLANE_TURN` (16,907, `D-H7s′`'s constant) of the bearing from the pursuer to the target, **unless** the
hard shadows alone (walls and every `record_hard` body) leave no bearing there; then the walk is as today
(`HORIZON_MAX_TURN` about the goal). Mechanics as the probe's: a virtual interval centred opposite the target's bearing
with

    half = HALF_TURN − HORIZON_HALF_PLANE_TURN − 1 − HORIZON_CLEARANCE_MARGIN = 32_768 − 16_907 − 1 − 522 = 15_338

is added to the scan's intervals (the inclusive-end convention of §20.7: the first admissible bearing beside it lies
`half + 1 + margin` from its centre), then the usual `closest_angle_with_margin` about the goal. With no admissible
bearing: a zero step when touching an allied front ahead or a heading is active, else the boxed throttle (`WP9`'s
fallback), and **`D-H7v`** when it applies.

- **Why the target, why this limit.** A ranged pursuer outside its ring reaches every ring slot by steps within 90°
  of the target (for a pursuer at distance *d* > *r* from the centre, (slot − pos) · (centre − pos) = d² + r d cos φ >
  0), so the half-plane never forbids the way to a slot; it forbids only steps that lose ground on the target. The
  limit is `D-H7s′`'s: the smallest under which any single touching ally leaves its tangent free. No constant is added;
  `15_338` is a derived literal named beside its two addends.
- **Scope.** Melee pursuits are not limited (a melee wrap round a packed target needs turns beyond it: §19.3, battle
  26). Attack-movers are `D-H7s′`'s. `Follow`, moves and holds are unchanged. Air pursuers are limited too (the
  geometry is the same; allied air shadows are the only allied shadows they meet).
- **Integer only, no allocation** (one more interval in the retained `intervals`, the hard subset in `D-H7s′`'s
  retained `hard_intervals`; `D-H7u` therefore lands with `D-H7s′`'s attribution mechanics, `ShadowAttribution` and
  `hard_shadows_leave_a_line_bearing`, taken from `b7963066` without its `LineCap` scope). `PermDiff == 0` holds.

#### Rule `D-H7v` (conditional on §21.10 (b)): a boxed pursuer presses its engaged partners within their bands

When `D-H7u` leaves a ranged out-of-reach pursuer no admissible bearing and it touches an allied attacker ahead
(engaged, in `attacking_at_start`, not on Hold Position) whose band still has room toward its own target, that ally's
shadow is soft for this pursuer (as a pushable ally's is) and the contact pass gives the pair the shares of an
unengaged equal pair (`horizon_pair_action`'s `(false, false)` row), with the ally's displacement projected onto the
bearing from the ally to its own target and clamped so that its distance to that target stays at least its band's
inner edge plus `FRONTIER_RANGED_RING_MARGIN`. The pressed ally never moves away from its target or out of its band;
an enemy, a holder (`party.holding`), a structure and a melee attacker are never pressed (D-δ's melee nudge is
unchanged).

- **Why.** It removes the box instead of choosing between waiting and backing out (§21.3): the line moves forward
  inside its reach, the rear unit follows into reach. It is the owner's 2026-11-29 permission, used only where the
  alternative is a stall or a walk away; Q0164 (a)'s dense-column case (a queued unit with a forward or sideways way
  round) is untouched, since `D-H7v` acts only when `D-H7u` finds no admissible bearing at all.
- **Constants.** None added (the shares are the solver's, the margin the frontier's).

#### `D-H7s′` and `D-H7r′` return unchanged

`D-H7s′` as §20.7 (16,907, its tests, `HORIZON_FIRING_LINE_MAX_TURN` removed). `D-H7r′` as §19.7: `a2180baf`'s call for
help to every ally that can acquire by itself, the predicate "front order `Engagement::Seek`" without the
`current_target` clause, `engage_remembering`, radius 5 (B-13's "how far" stays open), F31 already landed.

### 21.7 Tests (red first where marked; scenes built directly, no matrix battle or showcase figure asserted)

`crates/sim_core/tests/target_selection_tests.rs` (`D-H7w`; the scratch catalog's pipeline set per test):
1. `an_acquired_chase_out_of_reach_is_kept_against_a_closer_equal_candidate_out_of_reach` (**red** on T): acquired
   at scan range, never in reach; a closer equal enemy also out of reach appears; the target is kept.
2. `an_acquired_chase_out_of_reach_gives_way_to_an_equal_candidate_in_reach` (green before and after).
3. `an_acquired_chase_gives_way_when_its_target_leaves_scan` (green before and after).
4. `b9_a_target_out_of_range_gives_way_to_the_closest_candidate` unchanged (green: its target was in reach at tick
   0 and leaves reach; item 4). `b9_…` guards unchanged.
5. `solver_keeps_b9s_choice_for_a_chase_never_in_reach` (green before and after): test 1's scene under `Solver`
   switches as on T.

`crates/sim_core/src/movement/horizon.rs` test module (`D-H7u`):
6. `a_ranged_pursuer_behind_its_line_never_steps_away_from_its_target` (**red** on T): TS #10's pocket in isolation
   (a wall east, two engaged allies NW and N, one rear ally W, the target NNE beyond the line); the step is zero or
   within `HORIZON_HALF_PLANE_TURN` of the target's bearing (on T it backs out at ~120°–165° off).
7. `a_ranged_pursuer_aimed_round_its_line_slides_along_it` (**red** on T): T #10's tick-376 geometry (slot NW past
   the line's end, allies touching ahead); the step is non-zero and within the half-plane.
8. `a_melee_pursuer_is_not_limited_by_the_target_half_plane` (green before and after).
9. `walls_closing_the_target_half_plane_keep_the_wide_turn` (green before and after): the corner of R′ #11 with the
   line removed.
10. `tuning.rs`: the virtual interval of half 15,338 opposite a bearing leaves `closest_angle_with_margin` answers
    exactly 16,907 off that bearing and none one unit beyond.

`crates/sim_core/src/movement/solver/horizon_pass.rs` and `horizon.rs` test modules (`D-H7v`, only if built):
11. `a_boxed_pursuer_presses_its_engaged_partner_forward_within_its_band` (predicted **red** on a scratch T+U): battle 31 seed 2 #6's box
    in isolation (two touching engaged partners, target beyond them); within 50 ticks the pursuer is in reach.
12. `a_pressed_partner_never_leaves_its_band_nor_moves_away_from_its_target` (property test, 64 cases).
13. `a_hold_position_partner_and_an_enemy_are_never_pressed` (green).
14. `a_queued_unit_with_a_way_round_does_not_press` (green: Q0164 (a)'s `deep-queue` premise, D-H7h's pocket).

`crates/sim_core/tests/horizon_pursuit_detour_tests.rs` (new; through `SimWorld`; archetypes by capability):
15. `a_rear_pursuer_behind_its_firing_line_neither_walks_away_nor_stands` (**red** on T; predicted red on a scratch T+U): a line of four
    engaged ranged allies, a rear pursuer 0.4 out of reach behind its middle, the target holding with health for 300
    ticks; over 200 ticks the pursuer's summed away-projection is at most its diameter **and** it never stands 100
    contiguous ticks out of reach (both registered bars in miniature). On T it walks away; under U alone it stands.

`D-H7s′`'s tests (§19.8 tests 1–7, §20.7's two) and `D-H7r′`'s (`a2180baf`'s, with the R′ predicate) return with their
rules.

### 21.8 Arms, acceptance and stop rules (registered now, before any build; development seeds and XD only)

**Arms.** **K**: `main` at the branch base (`D-H7t` kept). Each later arm is measured on the tree with every earlier
rule kept: **K+W**, then **K+W+UV** (or **K+W+U2** under §21.10 (c)), then **+S′**, then **+R′**. For information:
**S** (`Solver`). "Not worse" is §16.8's; the classifier §19.9's; the showcase bar §18.6 item 1's, unchanged.

**Common bars** (each arm against its base): (i) matrix (1,464 runs, F31) and clashes 1–4 and 7: no run shows a
stall (`R`/`T` flag); no stall end where the base resolves; expectation misses not above the base's except a
restatement under §19.9 item 3's terms; every moved battle attributed to the rule by a trace; battle 41 all six alive
on every seed, battle 31 0 time-outs. (ii) Harness development 1–1,000, 13 families and the mirror, `--permute 7`, and
XD 7,000,001–7,010,000: §19.9 item 2's measures not worse, H-3 0 of 14,000, every moved scene listed. (iii) C-0
every row ≥ 54, bench ≥ 25 (S-H32). (iv) Goldens re-recorded once after the last kept rule, first differing
checkpoints traced. (v) CS = S. (vi) Clippy, C3, C8, C10–C14.

**Per rule.**

- **`D-H7w` (K+W):** the common bars; **showcase reported, not a bar** (it does not steer; §21.4 TW). Reported:
  live out-of-reach switches in the lane fight (T 6) and the lane fight's winner.
- **`D-H7u` + `D-H7v` (K+W+UV):** the common bars, **and** §18.6 item 1's **pursuit clause** on the showcase: no run
  for any armed unit while pursuing, every armed unit's away-projection under pursuit out of reach at most its
  diameter. The targetless attack-movers (B-292) are `D-H7s′`'s, reported here.
- **`D-H7s′` (+S′):** §19.9 items 1–8 unchanged, base the kept tree (S-H35's bar).
- **`D-H7r′` (+R′):** §18.6's bars as `D-H7r` was measured (§18.6 items 1–4), base the kept tree; B-13's "who answers"
  resolved if kept.

**Stop rules.**

- **S-H37 (premise).** If `WP38` finds on K that §21.1's traces do not reproduce (T #10's pursuit of #26 aimed at the
  line's west endpoint and stepping more than 90° off the target; TS #10 aimed 3.47 away round its line; the six
  live switches), or that tests 1, 6, 7 or 15 are not red, the implementer stops and reports.
- **S-H38 (`D-H7w`).** If K+W fails a common bar, `D-H7w` is reverted, mechanism 3 is recorded under B-294 as
  open, and `WP40` proceeds without it (it does not depend on `D-H7w`). No variant (in particular no distance margin,
  which B-9 deleted) is tried.
- **S-H39 (feasibility of `D-H7v`).** `WP40` first runs the scratch probe U+V on the matrix and the showcase (as
  §21.4, pre-registered). If it shows any classifier flag, or a showcase pursuer over its diameter, `WP41` does not
  start and the handback goes to the orchestrator with the traces; nothing is tuned.
- **S-H40 (`D-H7u` + `D-H7v`).** If K+W+UV fails a common bar or the pursuit clause, both are reverted together
  (neither ships alone: §21.4 shows `D-H7u` alone flagged 35–43 runs and the nudge alone has no trigger), B-294 stays
  open, and `D-H7s′` does not return. No limit widened, no share or margin tuned.
- **S-H41 (`D-H7s′`).** As S-H35, base the kept tree.
- **S-H42 (`D-H7r′`).** As S-H25 for `D-H7r`, base the kept tree: a stall, a common bar worse, or §18.6 item 1
  failed reverts it, and B-13's "who answers" stays open.
- **S-H36** unchanged: the lane fight's winner and the owner's B-292 report go to the owner; the probe predicts P1
  under every arm with `D-H7s′` (§21.4). S-H32, S-H7 (as amended) and S-H16 apply.

### 21.9 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP38` | Scratch baselines at the branch base (tools of `~/scratch/hz-a17/`): K on the common bars and the showcase; §21.1's traces reproduced with `dbg.patch`; tests 1–15 written, the red ones red on K (11 and 15's second clause on a scratch K+U); S-H37 | S | this amendment and `hz-a16` on `main` | baselines in evidence; S-H37 not fired |
| `WP39` | `D-H7w` (§21.6) with its state, rustdoc citing §21.2; tests 1–5; arm K+W; keep or revert (S-H38); `D-H7e`'s doc restated | M | `WP38` | per-arm table recorded; kept or reverted |
| `WP40` | The scratch probe U+V (S-H39), pre-registered; **only after the owner's answer (b)** to §21.10; under (c) the arm is U2 and the probe is skipped | S | `WP39`; Q0180 answered (b) or (c) | probe recorded; S-H39 not fired |
| `WP41` | `D-H7u` (+ `D-H7v` under (b)): `pursuit_anchor`, the attribution mechanics from `b7963066` without `LineCap`, the derived half, the contact share and band clamp; tests 6–15; arm K+W+UV; keep or revert (S-H40) | L | `WP40` | per-arm table recorded; kept or reverted |
| `WP42` | `D-H7s′` re-applied unchanged (§20.7); §19.9 item 1 first, then items 2–5; keep or revert (S-H41) | M | `WP41` kept | per-arm table recorded |
| `WP43` | `D-H7r′` (§19.7): `a2180baf` with the R′ predicate; §18.6's bars; keep or revert (S-H42) | M | `WP42` kept | per-arm table recorded |
| `WP44` | Goldens and pins once (schema bump if `D-H7w` adds state); storyboard take on radv and re-time under a short note if the lane fight moved (S-H36); `DESIGN.md`: B-294 fixed (or open with figures), B-292 fixed (or open), B-13 restated, **B-9 restated** (Horizon keeps an out-of-reach chase, §21.2), B-293 and B-295 as below; evidence §10.21; Q0180 updated; a verifier's package gate green | S | the last WP run | records on the branch, gate green |

Under the default (§21.10 (a)) `WP38`, `WP39` and `WP44`'s records run; `WP40`–`WP43` wait for the owner. New bugs
found by the build take numbers from **B-300** (morphs `WP7` may take the next one).

### 21.10 For the owner (Q0180, an update with options and a default)

- **(a) Default until answered.** Q0164 (a) stands. Build `D-H7w` (`WP38`, `WP39`); hold `D-H7u`, `D-H7v`, `D-H7s′` and
  the call for help. The demo keeps the units it shows walking away today.
- **(b) Recommended.** A rear unit that is chasing an enemy out of its range and is boxed in by friends that are
  firing may press them forward, inside their own range (your 2026-11-29 rule, used only where the unit would
  otherwise stand or walk away; Q0164's waiting queues are unchanged). Then `WP40`–`WP43` in turn, each only if it
  passes every bar.
- **(c)** Count a step backwards out of a box with no way forward as not walking away (the demo bar is relaxed for
  chasing units in that case only). Then `D-H7u` in its back-out form (U2): the probe has no test battle stall, but the
  demo still shows one unit (#10) backing about 1.5–1.7 and units over the bar.

### 21.11 B-293 and B-295

- **B-293** (P1 #23's goal alternation at the plateau corner) is **out of scope**: a funnel-waypoint hysteresis defect,
  not a slot, target or turn choice. On K #23's over-the-bar steps are pursuits (#5 0.64, #11 0.37; mechanism 2), not
  corner rocking; under every U arm #23 is at most 0.47. `WP44` records whether B-293's rocking still shows.
- **B-295** (`end_attack` leaves `current_target` naming the ended target) is **out of scope**: no rule here reads
  `current_target` (`D-H7r′`'s predicate dropped the clause, §19.1). The trace shows it on K: P0 #10 attack-moves in
  ticks 340–375 naming #17, alive on the plateau and lost to fog (0.36 of its 2.00 away, `awaysplit`'s `AM-other`);
  whether it counts as anchored while it stands (`is_anchored_in_combat`) was not measured. It is a single-cause
  bookkeeping fix for a short note (charter §6) in a separate package, after this one, so that its movement changes are
  not confounded with these rules; `WP44` restates its row with the figure.

### 21.12 As built (Amendment 17, under Q0180's default (a))

Implementation agent, 2026-12-05; evidence §10.21. `WP38`, `WP39` and `WP44`'s records only; `WP40`–`WP43` (`D-H7u`,
`D-H7v`, `D-H7s′`, `D-H7r′`) wait for the owner's answer to Q0180's update of 2026-12-05 and were not started.
Development seeds and XD only (the 24 matrix seeds on F31, clashes 1–4 and 7, the showcase's own seed, harness
development 1–1,000); no held-out set played, traced, replayed or read; XD not played (the arm stopped before it).

- **`WP38`.** K = branch `hz-a17` at `17311948` (crates of `main` `6081c7e1`, `D-H7t` kept). K's matrix, `stall.txt`,
  clash and `cstall` files and the showcase probe are byte-identical to Amendment 16's M+T (`~/scratch/hz-a16/o3/T`,
  matrix up to the catalog path in its header) and to the planning agent's T; K's harness, development 1–1,000, all 13
  families and the mirror, is byte-identical to M+T's, so M+T's `--permute 7` and XD files stand as K's (not re-run).
  §21.1's traces reproduce byte for byte with `~/scratch/hz-a16/dbg.patch` (`HZDBG=10,23`, `tr/T`) and with
  `dbgS.patch` on TS (`tr/TS`): T #10's pursuit of #26 (ticks 376–398) is aimed at the line's receding west endpoint
  and steps 140°–178° (raw) while the target bears ~84°; TS #10 at tick 370 is aimed at (22.494, 33.270), 3.47 away
  behind its line; the lane fight shows the six live switches between out-of-reach targets (#20 t329, #8 t373, #10
  t399, #23 t570 and t571, #10 t573). Test 1 is red on K (the chooser takes the closer equal enemy at once); tests 2,
  3 and 5 green. **S-H37 not fired** for `D-H7w`. Tests 6–15 (`D-H7u`, `D-H7v`) are **pending** with `WP40`–`WP41`:
  not written, so their red state on K (6, 7, 15) is not yet checked; S-H37's clause for them applies when they are.
- **`WP39` (`D-H7w`), built and reverted under S-H38.** No existing field records "in reach at the end of the
  previous tick" exactly (`engaged_target` is set by a swing, not by reach), so the rule got the flag
  `MovementMemory::chase_in_reach`, written by the horizon pursuit on every tick it runs (`Pursuit::aim_if_in_range`
  settled, in `start_pursuit` and on a frontier switch; a swing leaves it, a new order clears it). Built in three
  commits: `7f485f2b` the flag latent (written, unhashed, unread; both goldens and the default sandbox reproduce
  `main`'s values on native debug and release and `wasm32-wasip1` release and debug), `b0e4784c` hashed (schema 77 → 78,
  provisional; both goldens, the sandbox and the 13 pinned `Horizon`/`Solver` checksums of `horizon_wp21_tests`,
  `horizon_wp23_tests` and `horizon_pocket_tests` re-recorded for the schema bytes only), `91e36d89` the rule
  (`keeps_chase_out_of_reach`, items 1–4 of §21.6 with `D-H7e` kept for a target that left reach) and §21.7's tests 1,
  2, 3, 5 plus a `Horizon` variant of B-9's out-of-range test (item 4); all green. Arm K+W on the common bars:

| Bar (i) item | K | K+W | Verdict |
|---|---|---|---|
| Classifier flags (`R`/`T`), matrix | 0 | 0 | pass |
| Verdicts (decisive / stall / set-up / clock) | 1,275 / 144 / 19 / 26 | 1,273 / 144 / 19 / 28 (battle 33 s13, s14 and the seed of record: clock ends where K was decisive) | no new stall end |
| Expectation misses (24 seeds) | 4 (16b s5, s8; 40 s7, s13) | **7**: the same 4, **26 s8** (winner flipped: K 30 lings left, K+W one colossus), **32 s13** (16 marines left, K 10), 40 seed of record (two tanks become one) | **fail** |
| Battle 26 (100 lings v 6 colossi) | lings' mean survivors 31.3, mean end tick 297 | 19.7, 362 | moved |
| Moved battles | — | 21 of 61 | — |
| Clashes 1–4, 7 | 10 clock ends, no flag | 10 clock ends, no flag (figures moved) | pass |
| Showcase (reported) | lane fight 296–681, P0 3 left; over the bar #4, #6, #10, #23; 6 live switches | 296–741, **P1 1 left**; over the bar #4 1.14, #6 3.01, #10 1.91; 2 live switches (both targets leaving scan, item 3) | reported |

  The two new misses of battles 26 and 32 are not restatable under §19.9 item 3 (26 s8 changes the claim's winner; 32
  s13 is six survivors, not one), so K+W fails common bar (i). **S-H38 fired:** `3e233813` reverts all three commits
  (the flag served only `D-H7w`), so the crates, schema 77, the goldens and the pins are `main`'s again; mechanism 3
  stays open under B-294; no variant (no distance margin) was tried; the rest of the bars (ii)–(vi) were not run (the
  harness stopped after its first family, `gap`, byte-identical to K). `WP40` does not depend on `D-H7w` and proceeds
  without it once the owner answers. The behaviour difference between K and K+W is `D-H7w` alone (the latent proof
  shows the flag moves nothing); the mechanism of battle 26's loss was not traced beyond that (inferred: zergling
  analogues out of reach keep their colossus instead of taking the nearest one as the swarm wraps).
- **`WP44` (records).** No golden, pin or schema change remains (the tree's crates are `main`'s), so nothing is
  re-recorded and the storyboard is `main`'s: the lane fight is unchanged (P0, 3 left, tick 681), Amendment 16's take
  and contact sheet (`~/scratch/hz-a16/showcase/sheet_battle.png`) stand, no re-time, S-H36 not engaged. `DESIGN.md`:
  B-294 restated (mechanism 3 open with K+W's figures), B-292 open, B-295 restated with §21.11's figure; B-9 and B-13
  unchanged (their restatements belonged to `D-H7w` kept and to `D-H7r′`); B-293 unchanged (K's showcase is `main`'s).
  Q0180 updated. No new bug numbers taken.

## 22. Amendment 18 (planning agent, 2026-12-05) — Q0180 Answered: B-294 by the Pursuit's Slot Choice; the Step Rule and a Boxed-Wait Classifier Rejected; the Slot Rule "Never Round Your Own Firing Line" Tried and Rejected; B-300 Registered (`WP45`–`WP50`)

- **Author:** a planning agent for the orchestrator, from the owner's answer to Q0180 (a), its research note and its
  wall-bumping note, under the orchestrator's corrected reading of 2026-12-05 (§22.1). Charter §6, full plan: the
  rules move battle outcomes, goldens and the showcase. **Branch:** a package branch from `main` (`83d540bc` or
  later); Horizon is `main`'s movement, `Solver` stays selectable and its movement byte-identical (S-H7 as amended).
- **Inputs:** §18–§21 and their as-built records, evidence §10.18–§10.21, the rows of B-13, B-292–B-296 in `DESIGN.md`
  §4, Q0164's answer (a), Q0180's answer.
- **Evidence** (scratch, never committed): `~/scratch/hz-a18/`: `logs/PREREG.md` (the boxed-wait definition, then
  addendum 2, the slot rule X, each written before its runs), `logs/RESULTS.md`; `box.patch`, `boxSU.patch` (§21.4's
  TU and TSU prototypes with a print of the boxed clauses; the simulation unchanged), `X.patch` (rule X, §22.5);
  `scripts/` (`build18.sh`, `measure18.sh`, `stall_probe_box.rs` (§19.9's probe plus a per-tick print of its `R`
  window), `boxclass.py`, `boxfail.py`, `chain.py`, `slotwalk.py` (per-tick slot and step geometry of one pursuit from
  a `dbg.patch` trace), `misses.py`); `bin/`; `o/<arm>/` for K, KX, KXS, KXSR (showcase `probe.txt`, `detour.md`;
  matrix `stall.txt`, clash `cstall.txt`, battle 41 #4's stand windows `b41_<seed>.rs`), `o/box/`, `o/boxSU/` (per
  flagged run of TU and TSU), `tr/k41_s4.dbg`, `tr/k41_s20.dbg` (battle 41 on K, `HZDBG=4`). Every run is on
  development seeds (the showcase's own seed, the 24 matrix seeds on F31, clashes 1–4 and 7); no held-out set was
  played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, Amendment 6's sets, 500,001–500,016,
  HZ-C2's showcase and crowd seeds); XD was not played; no harness family was run.
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (2026-11-24, 2026-11-29); the forbidden
  sets; F31; `D-H7t`; **§19.9's stall classifier, as registered** (no change, §22.3); the showcase bar (§18.6 item 1).
  **Q0164 (a) stays**: firing friends are not pressed (`D-H7v` not built), a boxed pursuer does not back out (U2 not
  built). **`D-H7w` stays reverted** (S-H38).

### 22.1 The answer and the corrected reading

The answer (Q0180, 2026-12-05): "plan and fix B-294 (chasing-unit slot selection when front spots are full), then bring
back D-H7s′ and call-for-help together". The research note: StarCraft II units blocked behind a friendly firing line do
not turn ~160° to walk behind their army; hemmed in by collision radii with no forward or sideways gap they wait or
jitter; a chasing unit with a clear flanking path round the edge of a narrow firing line routes round the flank,
"matching what happened to Battle 41's hydras once B-296 was fixed"; "B-294 bounds where those chasing slots are chosen
so units don't detour far west/away".

The orchestrator's first reading built the step rule `D-H7u` and changed the stall check to excuse boxed waits. Its
ruling of 2026-12-05 corrects that: B-294 is fixed **in the slot choice** (where an out-of-reach ranged pursuer aims
when the ring point in front of it is taken by its own firing line); with a reasonable forward or flank slot it routes
round the flank (**battle 41 keeps its walk round**); it is never sent to a slot that takes it backwards behind its
army; any bound comes from existing constants; the classifier stays as registered; `D-H7s′` and `D-H7r′` follow in one
package with separate arms, `S′` first.

### 22.2 StarCraft II basis

The owner's note (observed play, 2026-12-05; marked so, charter §8). 5.0.14 has no engagement ring: a unit attacking out
of range moves to attack range on a path planned on terrain and structures, and local avoidance slides it round units
that will not move (§19.2, §20.1, §21.2). The data supplies only `PushPriority` (`CUnit`) and the weapons' ranges. So
the slot choice is Horizon's own model of where the path round a line ends; the note sets two cases it must reproduce:
the flank route round a narrow line (battle 41) and no walk behind the army (the showcase, B-292/B-294).

### 22.3 Considered and rejected: the step rule `D-H7u` with a boxed-wait classifier

Built only as §21.4's scratch prototypes (TU = `main` + `U.patch`, TSU = + `D-H7s′`) and re-measured: every flagged
unit's `R` window classified tick by tick with the clauses of `logs/PREREG.md` (B0 a ranged pursuit out of reach; B1
every bearing within `HORIZON_HALF_PLANE_TURN` of the target closed; B2 closed by firing friends with walls and hard
bodies alone, no soft shadow; B3 not by hard shadows alone). Both arms' full-matrix output is byte-identical to §21.4's.

| Arm | Flagged runs / windows | Every tick boxed (as pre-registered) | Arrival step excluded | Tick-level count |
|---|---|---|---|---|
| TU | 35 (31 ×11, 34 ×2, 39a ×21, 39b ×1) / 68 | 20 windows; **28 runs still flagged** | 59; **9 runs** | 66; **2 runs** (39a s12 #4, s20 #6: boxes completed by a rear friend itself boxed) |
| TSU | 43 / 77 | 26; **31 runs** | 67; **10 runs** | 75; **2 runs** (the same) |

Classifier-independent (TU against K): battle 39a (eight roach analogues against three sieged tanks under Blinding
Cloud) flips to the tanks on seeds 16 and 19 (the rear roaches stand boxed 137–203 ticks under tank fire; mean
survivors 7.58 → 6.21); expectation misses 4 → 9; new non-decisive ends where K is decisive (21 s10 and
s3203386110, 27 s12, 31 s10, 33 s21). **Battle 41's front Hydra analogue #4 is boxed again** between #2 and #6 (86–93
ticks under TU, 101–107 under TSU; on `main` ≤ 11, it walks round). **Rejected:** it undoes the flank walk the owner
calls correct and loses 39a on two seeds, whatever the classifier counts. The classifier change goes with it (§22.1).

### 22.4 The trace: the slot walks the owner keeps and the one he does not are the same walk

`slotwalk.py` on K (development seeds; per tick: slot offset round the ring from the pursuer's own bearing, step off the
bearing to the target, away-projection of each displacement):

| Pursuit (K) | Slot offset from own bearing | Steps off the target | Away-projection of the pursuit | Reaches reach |
|---|---|---|---|---|
| Battle 41 s4, #4 → Void Ray (t35–127) | −21.8° → −26.3° → in (one hydra's ring shadow is 21.8°) | 100°–155° for ~25 ticks (backs out 0.74), then ~87° tangent | **1.45** (diameter 1.25) | t127 |
| Battle 41 s20, #4 | −22.2° … | as s4 | **1.34** | yes |
| Showcase T #10 → #26 (t376–402) | −16.2° → −25.6° (receding west end) | 80°–139° | **0.48** | slot at 0.29 when its target switches (t402) |
| Showcase TS #10 → #18 (t368–389) | −33.0° → −21.5° (the plateau closes the east side) | 149° → 75° | **1.04** | no (target lost) |

The owner's endorsed walk (battle 41) and the walks his B-292/B-294 report shows (showcase #10) have one shape: a step
back round a firing friend, a tangent walk behind the line's end, then in. Battle 41's single pursuit moves **further**
away (1.34–1.45, over its own diameter, so it would fail §18.6 item 1's pursuit clause) than either of #10's. What makes
the showcase's figures pass the bar is not one walk but their sum: several short pursuits by the same unit (§21.1
mechanism 3, target switching, six live switches in the lane fight) and the targetless attack-move walks (B-292,
`D-H7s′`'s). No bound on the slot (its angle, its chord or the bodies it passes) separates battle 41's walk from #10's
without a new constant fitted between 1.04 and 1.34; none is proposed.

### 22.5 Considered and rejected: the slot rule X, "a pursuer behind its own army is never sent round it"

Pre-registered (`logs/PREREG.md` addendum 2) before any arm was built: in `evaluate_target_frontier`, for a ranged
pursuit whose own bearing point is not free, the pursuer is **behind its army** if an allied firing body (same owner,
anchored, in `attacking_at_start`, unpushable to it) lies across the chord to the target's predicted centre by
`chord_occlusion_cost`'s tube test (`r_sum × FRONTIER_CHORD_WIDTH_FACTOR`, end margins `seg_len /
FRONTIER_CHORD_END_MARGIN_DIV`); then a ring candidate is admissible only if its own chord is not crossed by an allied
firing body by the same test; with none, the existing stand or spill. A pursuer not behind its army keeps every
candidate. No new constant. One run per arm (`X.patch`; S′ = `b7963066`'s crates; R′ = `a2180baf` with the R′
predicate):

| Arm | Showcase over the bar | Lane fight | Matrix flagged runs | Verdicts (decisive / stall / set-up / clock) | Battle 39a (mean survivors, roach wipes) | Battle 41 #4 longest stand, s4/7/16/20 |
|---|---|---|---|---|---|---|
| K | #4, #6, #10, #23 | t681, P0 3 | 0 | 1,275 / 144 / 19 / 26 | 7.58, 0 of 24 | 4 / 5 / 5 / 11 |
| KX | #4 2.77, #7, #8 2.75, #10 1.84 | t653, **P1 3** | **31** (39a ×24, 34 ×2, 40 ×2, 12a, 30, 31; clash 2 one) | 1,263 / 157 / 16 / 28 | **2.25, 16 of 24** | **77 / 93 / 78 / 83** |
| KXS | #8, #10 2.36, #26 | t648, P0 5 | **30** (39a ×23, 40 ×2, 12a, 31, 34, 39b, 41) | 1,276 / 148 / 12 / 28 | 5.33, 3 | 91 / 106 / 52 / 44 |
| KXSR | #4, #5, #6, #8 (9.9–11.1), #9, #11, #23 | t643, **P1 7** | **56** (39a ×23, 41 ×23, 34 ×6, 40 ×3, 12a) | 1,274 / 147 / 12 / 31 | 5.33, 3 | 139 / 107 / 128 / 140; a hydra dies on s4, s16, s20 |

- **Battle 41 is not kept.** #4 is classed behind its army on all 88 evaluations of seed 4 (87 left with no
  admissible slot): at the line's spacing a friend beside it lies inside the chord tube to the Void Ray, so the "front
  rank" exemption does not hold where the owner needs it. It waits 77–140 ticks.
- **The walk round the line is load-bearing in the matrix.** In 39a the rear roaches walk round their front rank on K
  and win every seed; under X they wait and the tanks win 16 of 24 seeds.
- **The showcase is not cured**: pursuers still exceed the bar under every arm (KX #10 1.84; KXS #10 2.36), since a
  free slot whose chord is clear of firing friends still lies round the line; with the call for help, pursuers that
  find no admissible slot spill from target to target (KXSR #4, #6, #8 walk ~10 away).
- **Rejected.** Every arm fails common bar (i) (stalls, stall ends, 39a's claim) and battle 41's walk; no variant
  is tried (in particular no narrower tube or count of bodies passed, which would be fitted between §22.4's figures).

### 22.6 What the evidence leaves, and the plan

Two rules derived from the note's two halves were each built as prototypes: the step rule stops battle 41's walk and
loses 39a; the slot rule stops battle 41's walk, loses 39a, and still fails the showcase. §22.4 shows why: the walk the
showcase's pursuit clause measures is the flank walk itself, and battle 41's endorsed instance exceeds that clause. So
B-294's slot choice **cannot** be bounded to satisfy both the note's battle-41 case and §18.6 item 1's pursuit clause
with any rule that tells one walk from the other by geometry. What remains is open to evidence, not to tuning:

1. **The receding slot** (T #10: its endpoint moves west as the line's end fills, −16° → −26°). A reservation among
   pursuers (§21.5 candidate 5: a pursuer's claimed slot shadows the ring for its allies) would stop rear units racing
   for the same endpoint. It needs each body's claimed slot in the tick-start snapshot (`SteeringObstacle` carries
   none today), so it was not prototyped here. It shortens walks; it does not forbid them, so it cannot by itself bring
   #10 under the pursuit clause.
2. **The sum of short pursuits** (mechanism 3, target switching), whose sourced fix `D-H7w` was reverted (S-H38) and is
   not retried.
3. **The bar.** Whether §18.6 item 1's pursuit clause (away-projection under pursuit out of reach at most one diameter)
   still measures the owner's B-292 report, given that battle 41's walk he endorses moves 1.34–1.45 away, is the
   owner's call, not this plan's (S-H36's spirit). If the pursuit clause were restricted to walks behind the army that
   do not reach a slot, or dropped, `D-H7s′` would return as it stands: it failed S-H35 only by #10's pursuit (2.06,
   §20.11) and cured every targetless attack-mover (TSU: none over).

The orchestrator's ruling settled the direction; this amendment does not reopen it. The work packages below are those
the evidence supports now; the build of a slot rule waits for the next traced mechanism (item 1) or a ruling on item 3.

### 22.7 `D-H7s′` and `D-H7r′`: together, in order

Independent in code (`D-H7s′` is `horizon_step`'s limit for `AttackWalkMode::LineCap`; `D-H7r′` is `alert_idle_allies`'
recipients and `engage_remembering`), coupled in behaviour (`D-H7r′` turns `D-H7s′`'s targetless rear attack-movers into
pursuers, B-294's population). So: one package, two commits and two arms, `+S′` then `+S′+R′`, each with its own bar;
a failure of `D-H7r′` reverts it alone. Both wait for B-294's slot fix (or the ruling of §22.6 item 3): §20.11 and the
probes above show both fail §18.6 item 1 on pursuers without one.

### 22.8 Tests (red first where marked; for the WPs that run)

- `WP45`'s baselines need no new crate test. For the reservation trace (`WP46`), a scratch scene only.
- When a slot rule is planned, its tests are written in that amendment: at least (1) battle 41's #4 scene in isolation
  (two hydra analogues firing 2.39 apart, a third 0.48 out of reach between them, the target over a cliff): it walks
  round the near end and reaches range within the fight (**green** on K, must stay green); (2) §21.7 test 15's rear
  pursuer behind a line of four: its walk is bounded as that rule states (**red** on K); (3) battle 39a's rear-rank
  scene: rear ranged units behind a firing rank reach range (**green** on K, must stay green).
- `D-H7s′`'s tests (§19.8 tests 1–7, §20.7's two) and `D-H7r′`'s (`a2180baf`'s with the R′ predicate) return with
  their rules.

### 22.9 Arms, acceptance and stop rules (registered now; development seeds and XD only)

**Common bars** for any rule of this line (each arm against its base; as §21.8): (i) matrix (1,464 runs, F31) and
clashes 1–4 and 7: no run shows a stall (§19.9 as registered); no stall end where the base is decisive; expectation
misses not above the base's except a restatement under §19.9 item 3's terms; every moved battle attributed by a trace;
battle 41 all six alive on every seed **and #4's longest out-of-reach stand ≤ 25 ticks per seed (K ≤ 11; the
classifier's `T` window, not a new constant)**; battle 39a no roach wipe; battle 31 0 time-outs. (ii) Harness development
1–1,000, 13 families and the mirror, `--permute 7`, and XD 7,000,001–7,010,000 (built arms only): §19.9 item 2's
measures not worse, H-3 0 of 14,000. (iii) C-0 every row ≥ 54, release bench ≥ 25 (S-H32). (iv) Goldens re-recorded
once after the last kept rule, first differing checkpoints traced, on the four builds. (v) CS = S. (vi) Clippy, C3, C8,
C10–C14. **Per rule:** a slot rule also meets §18.6 item 1's pursuit clause on the showcase (or the clause as the
owner restates it); `D-H7s′` §19.9 items 1–8 on the kept tree (S-H35's bar); `D-H7r′` §18.6 items 1–4 on the kept tree.

**Stop rules.**

- **S-H43 (premise).** If `WP45` finds that §22.3–§22.5 do not reproduce (K byte-identical to §21's T; TU, TSU, KX,
  KXS, KXSR byte-identical to `~/scratch/hz-a18/o/`), the implementer stops and reports.
- **S-H44 (reservation probe).** `WP46` pre-registers the reservation prototype before it is run and measures it
  alone and with `D-H7s′` (one run each, scratch). If it fails a common bar, or leaves a showcase pursuer over its
  diameter, the handback goes to the orchestrator with the traces; nothing is tuned and no variant is tried.
- **S-H45 (any slot rule).** A built slot rule that fails a common bar, battle 41's walk, or the pursuit clause is
  reverted; B-294 stays open; `D-H7s′` and `D-H7r′` do not return.
- **S-H46 (`D-H7s′`)** as S-H41; **S-H47 (`D-H7r′`)** as S-H42, reverted alone.
- **S-H36** strict: a change of the lane fight's winner is reported in Q0180 with the take before any re-time.
- **Q0164 (a), S-H38.** A WP that finds it needs `D-H7v`, U2 or `D-H7w` to meet a bar stops and reports.

### 22.10 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP45` | Records of this amendment's evidence in evidence §10.22 (§22.3–§22.5 tables, reproduced from `~/scratch/hz-a18/`); S-H43 | S | this amendment on `main` | evidence written; S-H43 not fired |
| `WP46` | Trace and scratch probe of the slot reservation (§22.6 item 1): which showcase and matrix pursuers race for the same endpoint; the snapshot field it would need; pre-registered; arms K+V, K+V+S′; S-H44 | M | `WP45` | **done** (§22.12): S-H44 fired |
| `WP47` | The slot rule's build (only after a probe passes S-H44, or after a ruling on §22.6 item 3), its tests, arm; S-H45 | L | `WP46` passed, or the ruling | per-arm table recorded |
| `WP48` | `D-H7s′` re-applied unchanged (§20.7); arm `+S′`; S-H46 | M | `WP47` kept, or the ruling | per-arm table recorded |
| `WP49` | `D-H7r′` (§19.7) in the same package; arm `+S′+R′`; S-H47 | M | `WP48` kept | per-arm table recorded |
| `WP50` | Goldens and pins once; storyboard take on radv; the lane fight reported before any re-time (S-H36); `DESIGN.md` B-292, B-294 (with §22.4's figures), B-13; evidence; Q0180; a verifier's package gate green | S | the last WP run | records on the branch, gate green |

`WP45` and `WP46` run now; `WP47`–`WP50` wait for their gates. New bugs found by the build take numbers from **B-301**.

### 22.11 B-300: units bump into walls while rounding a corner (registered; for a later plan)

The owner's note of 2026-12-05 (Q0180): units still bump into walls in the demo; consider a soft directional
constraint ("do not push me toward that side") for a unit that knows it is pathing round a corner, when a lateral push
would drive it against the wall. Registered as **B-300** in `DESIGN.md` §4 (B-298 and B-299 are taken by the morphs
package's `WP7`). Not built here: it touches the contact pass, not the pursuit, and would confound this package's
measures. **Outline for its own amendment** (a full plan: it moves outcomes and goldens):

1. **Trace first.** On the showcase (its own seed, development only), list every tick an armed unit's disc touches a
   wall segment while its route leg turns round a corner vertex (funnel waypoint), with the push that drove it: the
   contact pass's ally share (`horizon_pair_action`), an enemy's, or its own step; separate B-293's corner rocking.
   Record which ones show in the video (storyboard frames) and compare with `Solver`.
2. **StarCraft II basis.** 5.0.14 data: terrain footprints are hard to collision, `PushPriority` decides who yields
   among units; the sliding along walls is observed play (marked so). Whether a unit refuses a push toward a wall it
   is rounding is to be checked, not assumed.
3. **Candidate rule (sketch).** While a unit's current leg rounds a corner (the leg's waypoint is a funnel vertex and
   a wall segment lies within its wall lookahead on the inner side), the contact pass projects out the component of
   any ally's push on it that points into that wall's half-plane (a one-sided constraint applied to the receiver), so
   the pair's push resolves along the wall's tangent; enemies' pushes and its own step unchanged. No new constant if
   the inner side is the corner's own normal; integer only; `PermDiff == 0`.
4. **Bars.** The common bars of §22.9 plus a showcase count of wall-contact ticks on corner legs (`main` measured
   first), not worse on any unit and lower in total; harness `corner` and `corridor` families not worse.
5. **Order.** After this package's records, and after B-293 is traced, since both act at corners.

### 22.12 As run: `WP45` (records) and `WP46` (the slot-reservation probe), planning agent, 2026-12-05

Development seeds only (the showcase's own seed, the 24 matrix seeds on F31, clashes 1–4 and 7); no held-out set
played, traced, replayed or read; XD not played; no harness family run; no crate change committed. `WP45`'s records are
evidence §10.22. `WP46`:

- **Race trace (K, showcase, `HZDBG` on every unit, `tr/K_show_aim.txt`).** Of 332 `Gap` aims in the lane fight
  (t296–681), 14 pair-ticks have two allies aiming at ring points under 0.75 apart; 13 involve P0 #10 (with #6, #8,
  #5), 8 on #26's ring (the receding west end). Racing exists but is rare.
- **Prototype V, pre-registered** (`logs/PREREG.md` addendum 3, before it was built; `V.patch`): the movement phase
  records each unit's claimed slot (`MovementMemory::slot`) with its owner, radius and distance to the point at the
  tick's start; for a ranged pursuit, an ally's claim on the same target that it is still walking to, and is nearer
  than the evaluating pursuer, shadows the ring there as a body standing there would (`blocking_interval`, the ring
  margin), before the candidates are built. No new constant. One run per arm.

| Arm | Showcase over the bar | Lane fight | Matrix flags | Verdicts (decisive / stall / set-up / clock) | Clashes | Misses vs K | 39a (mean, wipes) | Battle 41 #4 stand, s4/7/16/20 |
|---|---|---|---|---|---|---|---|---|
| K | #4 1.23, #6 2.77, #10 2.00, #23 1.01 | t681, P0 3 | 0 | 1,275 / 144 / 19 / 26 | no flag | — | 7.58, 0 | 4 / 5 / 5 / 11 |
| KV | **identical to K** (#10 2.00) | t681, P0 3 | 0 | 1,272 / 143 / 18 / 31 | **pulse bot seed 1: `R#355` 113 ticks** | +2: 32 s13 (16 marines, range 0–15), 40 s19 (1 tank, range 2–3) | 7.62, 0 | 4 / 5 / 5 / 11 |
| KVS | **#10 2.06** (as TS, §20.11) | t661, **P1 3** | 0 | 1,272 / 147 / 14 / 31 | no flag | +2: 32 s13, 40 s18 (1 tank) | 8.17, 0 | 4 / 3 / 3 / 3 |

- **Moved battles.** Battle 33 (24 marine analogues against 12 zealot analogues): six seeds decisive on K end on the
  clock under V (s2, s4, s16, s18, s20, s22; s1 the reverse); battle 21's lurker runs swap among stall, set-up and
  decisive ends as on every arm; KVS also moves battle 35's set-up and stall ends (as TSU did, §22.3).
- **Reading.** V does not touch the walk the showcase's bar measures: the probe's figures for #10 are K's with V
  alone and TS's with `D-H7s′`, because #10's walk round the line's west end is not a race (the 14 racing pair-ticks
  are a small share of its pursuit). It moves the matrix a little (battle 33's clock ends, two restatable one-survivor
  misses) and adds one clash flag.
- **S-H44 fired**: a clash run shows a stall (`R`), and a showcase pursuer stays over its diameter (#10, 2.00 / 2.06).
  V is not built; no variant is tried. With §22.3 and §22.5, every slot or step rule traced in this amendment either
  breaks battle 41's flank walk and 39a or leaves #10's walk unchanged. The next step is the owner's answer to Q0180's
  update on the demo check (§22.6 item 3); under its option (b) `WP48` (`D-H7s′`) and `WP49` (`D-H7r′`) start with every
  other bar, and the lane-fight flip (KVS: P1 3; every `D-H7s′` arm of §21.4 went to P1) goes to the owner before any
  re-time (S-H36).


### 22.13 Pre-registration under Q0180 (b): the restated pursuit clause (implementation agent, 2026-12-05, before any measurement of `WP48`–`WP50`)

The owner's answer to the demo-check update (Q0180, 2026-12-05): **(b)**, the demo check counts only targetless units
walking away (B-292); a chasing unit's flank walk round the end of its own firing line is normal StarCraft II behaviour
(battle 41) and does not count; re-timing the demo video is approved if the lane fight flips. Written here before
`WP48`'s first run; nothing below is changed after a figure is seen.

- **The one restated clause.** §18.6 item 1's second bullet (and §19.9 item 1, §22.9's "per rule" lines that cite it)
  reads: *for every armed unit, the sum of the away-projections of its own steps taken under attack-move, **except
  steps under a pursuit of a live target beyond weapon reach**, is at most its body diameter*. Measured from the
  showcase `detour_probe` log over the lane fight exactly as `detour.py` measures its "capped" column, with one class
  removed: a step whose front order is `AttackMove` or `AttackTarget` and whose live target's position is known and
  farther than the unit's weapon reach (`awaysplit.py`'s `…-pursuit` class) is **reported, not barred**. Every other
  capped step is barred: `AttackMove` with no target (B-292's walk) and `AttackMove` naming a target that is not a
  pursuit out of reach (`awaysplit.py`'s `AM-other`, e.g. B-295's stale name of a target lost to fog). The scratch
  script is `~/scratch/hz-a18b/scripts/detour18.py` (`detour.py` with that class split out; both columns printed).
- **Unchanged.** Every other bar: §18.6 item 1's first bullet (`analyze.py`, 8 ticks, 1.0 away: no run for any armed
  unit, pursuing or not) and its reported figures; §19.9 items 2–8 with the stall classifier as registered; §18.6 items
  2–4 for `D-H7r′`; §22.9's common bars (i)–(vi), battle 41's stand (≤ 25 ticks per seed), battle 39a no roach wipe,
  battle 31 0 time-outs; C-0 ≥ 54, bench ≥ 25; CS = S (for `D-H7r′`, CS(R′) = S+R′ as §18.6 item 3); the forbidden
  sets. Stop rules S-H46 (as S-H41/S-H35) and S-H47 (as S-H42/S-H25) apply with the restated clause in place of the
  old; Q0164 (a) and S-H38 stand (`D-H7v`, U2 and `D-H7w` are not built).
- **Arms.** **K** = `main` `18815c4d` (crates = §22's K; its matrix, clash, showcase and stall files are
  `~/scratch/hz-a18/o/K`, its harness, `--permute 7` and XD files §10.21's, `~/scratch/hz-a16/o3/T`). **K+S′** =
  `b7963066`'s `D-H7s′` re-applied unchanged (`HORIZON_HALF_PLANE_TURN` = 16,907), measured against K. **K+S′+R′** =
  `a2180baf` with the R′ predicate (front order `Engagement::Seek`; the `current_target` clause dropped, §19.6),
  measured against the kept tree (K+S′ if kept, else K). For CS: **S** (K's tools on `Solver`) and **S+R′** (K+R′'s
  tools on `Solver`).
- **The lane fight (S-H36 as answered).** A change of the lane fight's winner is recorded and reported in Q0180 with
  the take; the re-time is approved and is made under a short note as B-285 did (scene frame counts and follow
  targets only). A caption that no longer holds is still reported (S-H31), not rewritten.

### 22.14 As built: `WP48`–`WP50` under Q0180 (b) (implementation agent, 2026-12-05)

Evidence §10.23. Development seeds and XD only (the showcase's own seed, the 24 matrix seeds on F31, clashes 1–4 and
7, harness development 1–1,000 with `--permute 7`, XD 7,000,001–7,010,000); no held-out set played, traced, replayed
or read. The restated clause was written before any measurement (§22.13, `620c0205`). Branch `hz-a18-build` from
`main` `18815c4d`.

- **`WP48` (`D-H7s′`), `3a18b2ba`, kept.** `b7963066` re-applied unchanged (`HORIZON_HALF_PLANE_TURN` = 16,907, its
  tests). Arm K+S′ against K:

| Bar | K | K+S′ | Verdict |
|---|---|---|---|
| §19.9 item 1, run clause (`analyze.py`, every armed unit) | one run (#6, targetless, 1.39) | no run | pass |
| item 1, restated clause (targetless and non-pursuit capped steps ≤ diameter) | #4 1.23, #6 2.77 over | none over (largest #7 0.34); pursuits out of reach, reported: #10 1.87, #26 0.77, #22 0.74 | pass |
| item 1, lane fight (reported) | P0, 3 left, tick 681 | **P1, 3 left, tick 660** | reported (S-H36) |
| item 2, harness dev 1–1,000 | — | 12 families byte-identical; `enemy-press` 46 scenes moved (deadlocked 32,893 → 32,859, give-ups 3,079 → 3,059, M1 0.24 → 0.25 inside [0.19, 0.30], known answers 51.3 % = 51.3 %); `mirror` 30/37/933 → 32/35/933 (T9 holds) | pass |
| item 2, H-3 | 0 of 14,000 | 0 of 14,000 | pass |
| item 2, XD 7,000,001–7,010,000 | — | 12 families byte-identical; `enemy-press` 405 of 10,000 scenes moved: done 2,325 → 2,324, deadlocked 324,044 → 324,043, give-ups 29,533 → 29,571, M1 0.25 → 0.25 (inside [0.23, 0.27]) | pass |
| item 3, matrix flags (`R`/`T`) | 0 | 0 | pass |
| item 3, verdicts (decisive / stall / set-up / clock) | 1,275 / 144 / 19 / 26 | 1,275 / 148 / 15 / 26 (battle 35, 12 vikings against 6 colossi: six set-up ends become stall ends and one the reverse, none decisive in K) | pass |
| item 3, expectation misses | 4 | 6: + 39b s20, 40 s18 (one more tank killed, no flag, winner unchanged; restated in `WP50`) | pass by restatement |
| item 3, moved battles | — | 11, each with a half-plane binding (`LIM`) or a removed 60° cap binding (`LIM60`) on its first moved seed (`tr/KS/attr2.txt`) | pass |
| battle 41 | all six alive; #4 stand 4 / 5 / 5 / 11 | all six alive; 4 / 3 / 3 / 3 | pass |
| battle 39a / 31 | no wipe / 0 time-outs | no wipe (mean 8.04) / 0 time-outs (13 / 11, six seeds swap) | pass |
| clashes 1–4, 7 | 10 clock ends, no flag | 10 clock ends, no flag (`pulse_bot` moved, `razor_mantis` byte-identical) | pass |
| item 4, battle 31 seed 2 | — | 2,683 `LineCap` steps, 1,109 under the half-plane, largest 92.80° | pass |
| item 5, C-0 | lowest `showcase_canyon` 55.4 | lowest `showcase_canyon` 55.0 | pass |
| CS = S | — | matrix and both clash files byte-identical | pass |

- **`WP49` (`D-H7r′`), `0978e9b0`, kept.** `a2180baf` with the R′ predicate (front order `Engagement::Seek`;
  `current_target` not read); its guard for an attack-mover with a target builds the real state (the acquired attack
  in front), and a new test `an_attack_mover_with_a_stale_target_name_answers` (red under `D-H7r`'s predicate, green
  under R′). Arm K+S′+R′ against K+S′ (§18.6 items 1–4, restated clause):

| Bar | K+S′ | K+S′+R′ | Verdict |
|---|---|---|---|
| item 1, run clause | no run | no run | pass |
| item 1, restated clause | none over | none over (largest #19 0.04); pursuits, reported: P1 #21 2.46, P0 #11 1.74, #9 1.70, P1 #26 1.22 | pass |
| item 1, lane fight; first targets | P1, 3 left, tick 660; rear units 328–446 | **P0, 4 left, tick 604**; every unit by tick 321 | reported |
| item 2, harness dev | — | 13 families byte-identical; `mirror` 577 scenes moved, 32/35/933 → 46/36/918 (blue share 0.561 [0.453, 0.663], T9 holds) | pass |
| item 2, H-3 / XD | — | 0 of 14,000 / all 13 families byte-identical to K+S′ | pass |
| item 3, flags; verdicts | 0; 1,275 / 148 / 15 / 26 | 0; 1,276 / 147 / 15 / 26 (battle 33 seed 7 decisive → clock end: 2 marines and 1 zealot fighting at tick 500, last shot 495) | pass |
| item 3, misses | 6 | 6 (39b s12 replaces s20; 40 s18 stays) | pass |
| item 3, moved battles | — | 16, each with call-for-help recruits of attack-movers (`REC`) on its first moved seed (`tr/KSR/attr.txt`); winner shifts in battles 31 (13/11 → 10/14) and 33 (15/8/1 → 12/11/1), close battles, no flag, restated in `matchup_matrix.ron` comments | pass |
| battle 41 / 39a / 31 | — | all six alive, #4 stand 5 / 2 / 3 / 3 / no wipe / 0 time-outs | pass |
| clashes | no flag | no flag | pass |
| CS(R′) = S+R′ | — | matrix and both clash files byte-identical | pass |
| `Solver` with R′ (S-H28) | S: 28 misses, 62 flagged | S+R′: 20 misses, 70 flagged; 38b's Infestor analogue survives its flight on five seeds (stall ends, the marines hold position by order); no recruit leaves its leash, no harvester recruited | not fired |
| item 5, C-0 | — | lowest `showcase_canyon` 54.8; bench ≥ 25: lowest `showcase_canyon` 49 ticks/s (1-minute load about 60) | pass |

- **`WP50`.** Goldens: `golden_replay` re-recorded once for the two rules (`525bef1c`, schema 77; checkpoints 1–3
  unchanged, first difference checkpoint 4 for each rule, traced in the fixture), then made again on schema 78 after
  merging `main` `228572b4` (larva and half-unit supply; `0dd942c9`, the same first difference); `golden_replay_orders`
  and the sandbox unchanged; proved on native debug and release and `wasm32-wasip1` debug and release at `0dd942c9` (golden replays and the sandbox). The arms were measured on the pre-merge crates (`main` `18815c4d`); the
  merge adds no movement change. Pins restated with traces: `matchup_matrix.ron` 39b and 40 red lower bound 2 → 1 (one tank fewer on
  one seed each), 31 and 33 counts recorded; `horizon_guard_tests`' zergling switch caps (26 126.71 → 173.13, 27
  190.5 → 198.67, 28 1,012.55 → 1,099.42, 29 1,220.25 → 1,288.5) and battle 27's strike floor (17.62 → 17.54), all
  from call-for-help recruits of attack-moving zerglings (29 also from `D-H7s′`, 1,266.04 alone); the switch
  classification still passes; `horizon_guard_tests`' known time-outs gain battle 33 seed 7 (`D-H7r′`'s clock end) and
  38b seeds 2 and 20 (`Solver` with `D-H7r′` now resolves them). Storyboard: `showcase take --take battle` on radv at `525bef1c`, complete, 1,230
  frames; the lane fight is the viewer's (P0, 4 left, tick 604, inside `clash` 299–719); `march` 37 frames from tick
  722, `assault` from tick 868; every caption holds; **no re-time** (the `D-H7s′`-alone flip to P1 does not survive
  `D-H7r′`). Contact sheet `~/scratch/hz-a18b/showcase/sheet_battle.png`. `DESIGN.md`: B-292 fixed, B-294 restated
  (open as an improvement), B-13's "who answers" resolved. Q0180 updated.

### 22.15 Orchestrator rulings on §22.14 (orchestrator, 2026-12-05)

The implementation agent left three calls to the orchestrator. All three are accepted; `D-H7s′` and `D-H7r′` stay in.

1. **`horizon_guard_tests` restatements (zergling switch caps for battles 26–29, battle 27's strike floor).** These
   §11.13 bars were registered by the orchestrator. They are restated to the measured values because every move is
   traced to call-for-help recruits of attack-moving zerglings, the behaviour the owner asked for under Q0180, and the
   switch classification (spill or re-pick) still passes. A restated cap pins today's behaviour; it is not a new target.
2. **Battle 33 seed 7 becomes a clock end under `D-H7r′`.** §18.6 item 3 ("no new time-out") is read through the
   registered stall classifier (§19.9), as §21.8 and S-H42 did: units are still fighting at tick 495 and no stall
   flag is raised, so this is not a stall (charter §8: a matchup shift from better movement is restated, and a bug
   only when units stall instead of engaging reachable targets). It joins the known time-outs. `D-H7r′` is not reverted.
3. **C-0 `razed` row: per-tick cost roughly doubles under `D-H7s′`** (346.7 → 187.9 projected ticks per second). It
   stays far above the owner's 54 floor, and the lowest C-0 row (54.8) and the release bench (49 ticks per second,
   above the real-time 25) pass. Recorded here as a performance observation, not a bug; a later profiling pass may
   trace it if a C-0 row comes near the floor.

Q0180 is closed when this branch merges.

## 23. Amendment 19 (planning agent, 2026-12-05) — B-300 Traced: Friendly Pushes Press Walking Units Against the Wall Their Route Rounds; Rule `D-H7x` (the Near Wall One-Sided to a Friend's Push) Tried and Rejected; the Corner-Scoped Probe Next (`WP51`–`WP54`)

- **Author:** a planning agent for the orchestrator, from the owner's wall-bumping note in Q0180 (2026-12-05) and
  Amendment 18's outline (§22.11). Charter §6, full plan: a rule of this line moves battle outcomes (battle 40), goldens
  and the showcase. **Branch:** a package branch from `main` (`18815c4d` or later); Horizon is `main`'s movement, `Solver`
  stays selectable and its movement byte-identical (S-H7 as amended).
- **Inputs:** §22.11, B-300's row in `DESIGN.md` §4, the owner's movement rules (2026-11-24, 2026-11-29), Q0164 (a),
  `contact.rs` (the non-deepening wall rule, B-113), `solver/horizon_pass.rs`, `solver/horizon_band.rs`, the funnel
  (`sim_map/navmesh/funnel.rs`, `CORNER_SAFETY_MARGIN`).
- **Evidence** (scratch, never committed): `~/scratch/hz-a19/`: `logs/PREREG.md` (written before the arm was built),
  `logs/RESULTS.md`; `scripts/` (`mkdbg.py`, the trace instrumentation; `mkW.py`, the prototype; `wall_probe.rs`;
  `wallattr.py`, `episodes.py`, `innerside.py`; `build19.sh`, `measure19.sh`); `bin/`; `o/M/`, `o/MW/`, `o/MS/`
  (per arm: `show.tr`, `attr.txt`, `ep.txt`, `b40.tr`, `attr40.all`, `b41.tr`, `stall.txt`, `cstall.txt`,
  `b41_<seed>.rs`, `smatrix/`, `harness/`); `tr/` (harness traces); `c0/`; `showcase/M/`, `showcase/MW/` (takes on radv, frames
  `fr/`). Every run is on development seeds (the showcase's own seed, the 24 matrix seeds on F31, clashes 1–4 and 7,
  harness development 1–1,000); no held-out set was played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC,
  HF, HE, Amendment 6's sets, 500,001–500,016, HZ-C2's showcase and crowd seeds); XD was not played.
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (allies nudge an attacker only within its
  weapon band; Hold Position never moves; enemies never push); Q0164 (a); F31; `D-H7t`; §19.9's stall classifier;
  Amendment 18's ruling and its open items (B-294, `D-H7s′`, `D-H7r′`, S-H36). Its rule touches the contact pass only;
  its order with Amendment 18's packages is in §23.11.

### 23.1 What the owner sees

The take `showcase take --take battle` at `main` `18815c4d` on radv (`showcase/M/battle.mkv`; scene ticks: `units`
1–150, `smog` 151–250, `advance` 251–298, `clash` 299–718, `march` from 722) shows P0's column leaving its base:
in `units` and `smog` (ticks 113–188, frames 387–462) the column walks down along the south face of the plateau
whose corner (29, 12) its route rounds, and the bubbles on the wall side ride along the cliff's foot, the Roach
analogue #13 for 45 ticks; in `advance` (ticks 256–323, frames 530–597) the column rounds the central plateau's corner
(26, 26) and walks north along its west face (x = 26) with its wall-side bubbles on the wall (frames `fr/f419.png`,
`fr/f434.png`, `fr/f554.png`). P1's column does the same at the mirror corner (35, 52), off camera. No contact occurs in
`clash`, `march` or `assault`: every contact of the showcase is a column on the march, on attack-move with no target.

### 23.2 The trace: every wall contact and the push behind it

**Instrument** (`mkdbg.py`, prints only; byte-identical simulation): per tick and ground body, Phase 5's proposed and
settled step (`settle_proposal`), the contact pass's start (where Phase 5 left the body) and end, the sum over its
iterations of the planned friend part and enemy part (`plan_horizon_steps`), and the part the terrain refused
(`move_body`); `horizon_step`'s goal, its turn off the goal and its shadow counts. `wall_probe.rs` adds, per armed
ground unit and tick, the nearest wall (`Pathfinder::wall_contact`, physical request, terrain radius + 0.5) and the
funnel waypoints. **Contact:** clearance − terrain radius < 0.01 at a tick's end (the disc within a hundredth of a cell
of the wall; an exact touch, < 10⁻⁶, is reported beside it). **Attribution** (`wallattr.py`), projecting each part on
the inward normal (unit to nearest wall point): the first tick of an episode is caused by the stage that moved the unit
toward the wall (own step: `goal-into-wall` when `horizon_step` took its goal's bearing, `steer` when it turned off
it; or the pass, split friend/enemy); a later tick is *pressed* by the part pushing into the wall (own, friend, enemy)
or *rest* (in contact, nothing pushing in: sliding off).

| Showcase, `main` (M) | Unit-ticks | Episodes | Units |
|---|---:|---:|---:|
| Contacts (exact touches) | **188** (85) | 31 | 20 (all armed movers on attack-move, no target) |
| Onset by own step: aiming at the goal / steered off it | 14 / 6 | | |
| Onset by the pass: friend's push / enemy's | 11 / **0** | | |
| Pressed by a friend's push / own step / enemy | **115** / 0 / **0** | | |
| Rest (in contact, sliding off) / drift | 40 / 2 | | |

| Site (M) | Unit-ticks | Pressed by friend | Route |
|---|---:|---:|---|
| A: P0, plateau south face y = 12, x 25.5–29.4, t113–188 | 80 | 70 | the leg to (29.03, 11.45) rounds corner (29, 12) |
| A′: P1, mirror face y = 52, x 35–38, t154–211 | 43 | 25 | rounds (35, 52) |
| B: P0, central plateau west face x = 26, t256–323 | 52 | 18 | rounds (26, 26), then walks x = 25.575 |
| C: P1 base exit, t13–36 | 13 | 2 | base ramp |

- **The wall is the inner side of the turn the route makes**: on 176 of the 188 ticks the touched wall lies on the side
  toward which the unit's route turns at its next waypoint (`innerside.py`). The funnel keeps its route
  `terrain_radius + CORNER_SAFETY_MARGIN` (0.05) off the corner; a body pushed 0.05 toward the wall touches it.
- **What presses them:** a friend's push, 115 of the 148 ticks after an onset. Example: #13 (Roach analogue, radius
  0.5) touches the vertex (26, 12) at tick 113 by its own step, then its own step points away from the wall every tick
  (−0.002 to −0.019 per tick) while the friend part pushes it in (+0.002 to +0.07), so it rides the wall for 45 ticks
  to the corner (29, 12); the terrain rule (B-113) removes the part into the wall and slides it along, which is the
  rub the owner sees.
- **No enemy push and no contact pass rule of the enemy kind** is involved (enemy part zero on every contact tick): the
  owner's "enemies never push" already holds here. **No attacker, no holder, no pursuer** touches a wall in the
  showcase; B-293's corner rocking (a pursuer, lane fight) produces no wall contact and is a separate mechanism.
- **Battle 40** (`40_sieged_tanks_above_a_ramp`, 24 seeds; the Roach analogues attack-move round the ramp's corner):
  548 contact unit-ticks, **479 pressed by a friend**, onsets 25 by a friend's push, 36 by own step, 2 drift; 286 on
  the inner side of a turn and 261 on the leg after the ramp's corner (no turn left), along the ramp's north wall.
  **Battle 41**: no contact on any seed. **Clashes**: open ground, no wall.
- **`Solver`** (`o/MS/`, the same showcase with the pipeline switched): 680 contact unit-ticks (451 exact touches),
  3.6 times Horizon's, so B-300 is not a regression of Horizon against `Solver`.
- **The own-step onsets** (20 in the showcase, 36 in battle 40) are a second, smaller mechanism: a body already off its
  route aims straight at the next arc waypoint of the funnel, and that chord from where it stands passes within its
  radius of the corner; the step settles by sliding (one tick, then *rest*). It is not a push, so it is outside the
  owner's suggestion and this rule; §23.7 item 2 keeps it open in B-300's row.

### 23.3 StarCraft II basis

5.0.14 data: a ground unit's mover is `CMoverAvoid` (`core MoverData:7`, with no field but placement); a unit collides
with terrain by `InnerRadius` and with units by `Radius` (Marine: `Radius`, `SeparationRadius`, `InnerRadius` 0.375,
`liberty UnitData:4837–4839`); who yields to whom is `PushPriority` (10 for every unit, `core UnitData:59`). Nothing
in the data states which way a push goes once a unit stands against a wall: that is engine behaviour. Observed play
(marked so, charter §8): units in a moving group slide along cliffs and round corners without visibly grinding into
them, and a group squeezed against a wall compresses on its open side. The wiki mirror (`~/scratch/sc2-wiki/`,
secondary) lists the same `CUnit` fields with no behaviour. So the rule below is Horizon's own model of an unstated
engine behaviour, the owner's suggestion; it changes no sourced value (no radius, priority or who pushes whom), only
where a friend's push may move a walking body that stands next to a wall. Whether 5.0.14 refuses such a push is not
known; the rule is recorded as a minor deviation-free model choice, to be revisited if a source says otherwise.

### 23.4 Rule `D-H7x`: the near wall is one-sided to a friend's push (tried; rejected, §23.6)

Under Horizon, in the contact pass, for a **walking** body: ground layer, moving this tick (`ContactParty::moving`), not
engaged, not holding, not fixed. At the pass's start, where Phase 5 left it, find its nearest wall within
**`terrain_radius + radius × SOLVER_STEP_RADIUS_CAP`** (its disc plus one iteration's largest step, `9/20` of its
radius; the contact pass's largest total displacement measured on the showcase and battle 40 is 0.167, inside it). If
there is one, keep the unit normal `n` from the wall point to the body's centre (the contact's own normal when the
centre lies on it). In every iteration, `plan_horizon_steps` removes from the body's **friend part** (the accumulated
step minus the enemy step, lateral parting included) its component against `n`: `f ← f − min(0, f·n) n`, before
`bound_friendly_horizon_step`. Enemy part, Phase 5's step, engaged bodies (the owner's band rule), holders, Sub-Pass B,
`restore_bands` and `Solver` unchanged. No new constant; integer only; the normal is fixed per body per tick, so the
pass stays order-independent.

**Why the general form, not the outline's corner-only form.** The walking condition plus the wall's nearness is what
"knows it is pathing round a corner" reduces to in the trace: a walking body comes within one step of a wall beside a
corner its route rounds (inner side, 176 of 188 showcase ticks) or on the leg just after it along the same wall (261 of
battle 40's 548). The corner-only form misses the second and needs the route's turn as extra state, so the general form
was registered (`logs/PREREG.md`) as the one rule to try.

### 23.5 Considered and not run

1. **A soft constraint in steering** (`horizon_step` shadowing the wall side). The presses come from the contact pass
   (115 of 148 pressed ticks; own step pressing 0), which steering does not reach.
2. **A wider funnel margin round corners.** Moves every route, golden and known answer for a cause that is a push.
   (It returns as an owner question, §23.8.)
3. **Moving the refused share to the pusher (as `A-2`'s `held`).** A second source of `held` changes `D-H7j`'s crowd
   convergence; the pusher's own share already resolves the pair over the iterations.

### 23.6 The trial (pre-registered in `logs/PREREG.md` before MW was built; one run, no variant)

Arms: **M** = `main` `18815c4d`; **MW** = M + `D-H7x` (`mkW.py`); for information **MS** = M with the pipeline set to
`Solver`. Release tools; development seeds only; one run each.

| Measure | M | MW | Bar | Verdict |
|---|---|---|---|---|
| Showcase contact unit-ticks, eps 0.01 (exact touches) | 188 (85) | **72 (0)** | total lower | pass |
| — pressed by a friend / onset by a friend's push | 115 / 11 | **0 / 0** | — | — |
| — per unit | — | #8 5 → 13, #9 4 → 10, every other unit ≤ M | no unit above M | **fail as registered** (the added ticks are all *rest*: clearance r + 0.004 to 0.01 on the leg after corner (26, 26), no touch, no push) |
| — sites A / A′ / B / C | 80 / 43 / 52 / 13 | 14 / 15 / 34 / 9 | — | — |
| Battle 40 contact unit-ticks (pressed by a friend) | 548 (479) | **176 (0)**, lower on all 24 seeds | lower | pass |
| Matrix: flagged runs; verdicts (decisive / stall / set-up / clock) | 0; 1,275 / 144 / 19 / 26 | 0; 1,275 / 144 / 19 / 26 | no stall, no stall end | pass |
| Matrix: moved runs | — | battle 40 only, 22 of 24 seeds | attributed | battle 40's Roach analogues round the ramp corner (548 → 176 contacts) |
| Battle 40 result (expect tanks 2–3) | Roaches win s7, s13 (2 left) | tanks win all 24; s7, s19 with 1 tank | misses not above M | equal count; both MW misses one-survivor restatable |
| Battle 41 #4 longest out-of-reach stand s4/7/16/20; all six alive | 4 / 5 / 5 / 11; yes | 4 / 5 / 5 / 11; yes | ≤ 25 | pass |
| 39a, 31; clashes 1–4, 7 | — | unmoved; byte-identical | — | pass |
| CS = S (`Solver` catalog, matrix) | — | byte-identical | — | pass |
| **Harness dev 1–1,000** | — | see below | not worse | **fail** |
| Lane fight (S-H36) | P0, 3 left, t681 | P0, 3 left, t653 | reported | no flip |
| Take on radv | 1,252 frames | 1,244 frames (`march` 59 → 51) | completes | completes |

**Harness (MW against M):** `hallway` (two single files meeting head-on in a corridor two diameters wide) completions
6,947 → 5,554, deadlocks 0 → 1,251, give-ups 0 → 1,350 (472 scenes worse, none better); `lanes` deadlocks and
give-ups 4 → 107; `gap` 6 → 22, completions −16; `corridor` completions 1,597 → 1,568, give-ups 4 → 5; `deep-queue`
completions 3,658 → 3,570; `enemy-press` completions 254 → 247, give-ups 3,079 → 3,187; `corner` reversal amplitude
965 → 3,156 (no completion change); `arc`, `cross`, `hold-line`, `stutter`, `wedge`, `mirror` unmoved. **The stop
fired here** (`PREREG.md`); `--permute 7`, C-0 on MW, the bench and the goldens were not run. C-0 on M reproduces
§10.20 (rows 1–11; `showcase_canyon` 55.4).

**The failures traced** (`tr/`, dbg builds, development seeds):

- **`hallway` seed 2** (six walkers against one, radius 0.5, corridor y 7–9). On M the lone walker #7 is pushed to the
  wall (y 8.50, touching) and the file squeezes past at y 7.56; under MW the file's walkers, inside their wall band,
  may not be pushed toward their wall, so no gap opens; #7 is carried back east by the file's friend parts (+0.22 to
  +0.29 per tick) and gives up. Passing head-on in a two-diameter corridor **needs** a friend's push toward the wall.
- **`gap` seed 70** (twenty walkers, radius 0.75, through a 2-cell gap). On M #11 and #16 are pressed against the wall
  face beside the gap (x 23.25, touching) and the terrain rule turns the crowd's push into a slide along the face into
  the opening (ticks 165–270); under MW that slide is gone, they jostle 0.35 off the face for 250 ticks and give up.
  **The wall's conversion of a push into a slide is how a crowd funnels into a choke.**

So the friend's push toward a wall is load-bearing in every tight space the harness measures; on the showcase and
battle 40 it is the visible rub. `D-H7x` cannot tell the two apart. **Rejected; B-300 stays open.**

### 23.7 What the frames show, and what is left

1. **The look barely changes.** The MW take (`showcase/MW/fr/f434.png` against `showcase/M/fr/f434.png`) shows the same
   column riding the same cliff foot round (29, 12): the funnel keeps the route `CORNER_SAFETY_MARGIN` (0.05) off the
   wall, so a unit on its route already sits a twentieth of a cell from the cliff; the rule removes the touch (85 → 0)
   and the press (115 → 0), not the hug. What the owner reads as bumping may be the route's hug itself, which no push
   rule changes. That is the owner's to say (§23.8).
2. **The own-step corner chord** (20 showcase and 36 battle-40 onsets; the only cause left under MW): a body off its
   route aims straight at the next funnel arc waypoint and the chord from where it stands passes within its radius of
   the corner; the step slides for a tick. Not a push; stays in B-300's row.
3. **The corner-scoped form** (§22.11's outline): the same projection, applied only while the body's route turns at its
   next waypoint and the wall lies on the turn's inner side. It would leave `hallway` (straight legs) and the leg after
   a corner alone; whether it leaves `gap`'s jambs and `lanes` alone is not known, since a gap's jamb is the inner corner
   of the walkers' turn into it. It is a different rule, not a tuning of `D-H7x`, and is registered below as a probe
   (`WP52`); it is not built unless the probe passes.

### 23.8 For the owner (filed as Q0181 by the orchestrator)

Two facts the owner can weigh: (a) the units' discs are pressed onto the cliff by their friends on the march (115 of
188 contact ticks on the showcase; never by an enemy, never in combat), and a rule that stops it costs crowds their way
through tight gaps and corridors (`hallway` deadlocks 0 → 1,251), so a general "never push a walker into a wall" is
not available; (b) even without any press, the column hugs the cliff a twentieth of a cell off it, by the route. The
question: is the hug itself the bumping he sees (then the lever is the funnel's margin round open corners, a route
change measured by its own amendment), or only the grinding contact (then the corner-scoped probe, `WP52`)? Default
meanwhile: `WP51` and `WP52` run; nothing is built.

### 23.9 Tests (for a rule that passes `WP52`; written in `WP53`)

Red on M where marked; every test names its scene in `crates/sim_core/src/movement/solver/horizon_band.rs` (unit) or
`crates/sim_core/tests/` (integration):

1. **Red on M:** a walker on a route that turns left round a corner, its wall on the inner side, with a friend overlapping
   it from the open side and pushing it toward the wall: its pass displacement has no component into the wall (dot with
   the wall normal ≥ −`WALL_CONTACT_TOLERANCE`), with the projection applied after `bound_friendly_horizon_step`.
2. **Green before and after:** the same with the route straight (no turn): bit-identical to M (the scope).
3. **Green before and after:** an **enemy** in the friend's place; an **engaged** body against the wall; a **holder**
   against the wall: bit-identical to M (the owner's rules).
4. **Green before and after, must stay green (§23.6's failures):** `hallway` seed 2's scene (a lone walker meets a file
   of six in a two-diameter corridor: every walker arrives); `gap` seed 70's scene (walkers beside the gap's wall face
   reach the opening: every walker arrives).
5. **Red on M:** the projection's unit cases (a step into the wall loses exactly its normal component; along or away,
   unchanged; no wall, unchanged; integer only).
6. **Green:** `solve_horizon_is_bit_identical_across_body_permutations` extended with a wall beside two bodies.
7. **Red on M (integration):** a column of eight pulse-bot analogues (from the catalog) on attack-move round a plateau
   corner on a test map: on no tick does a walker's contact-phase displacement (end position − tick-start position −
   `Entity::own_velocity`) point into a wall on its route's inner side while it touches that wall.

### 23.10 Bars and stop rules (registered now; development seeds and XD only)

**Common bars** as §22.9 (i)–(vi), each against M at the base, plus: (vii) showcase **exact touches** (clearance − terrain
radius < `WALL_CONTACT_TOLERANCE`) lower in total and on no unit above M, the eps-0.01 count reported beside it (§23.6
shows eps 0.01 counting units walking off the wall at r + 0.004 as contacts); battle 40's contact ticks lower on every
seed; (viii) **harness dev 1–1,000, every family not worse** (completions, deadlocks, give-ups, `fo_move_max`, §19.9 item
2), `hallway`, `gap`, `lanes`, `corridor` named; `--permute 7` H-3 0 of 14,000; (ix) XD 7,000,001–7,010,000 on a built
arm only.

- **S-H48 (premise).** If `WP51` finds §23.2's and §23.6's M figures do not reproduce on the base (showcase 188 / 85 /
  115; battle 40 548 / 479; harness M sums as `o/M/harness`), the implementer stops and reports.
- **S-H49 (`WP52` probe).** The corner-scoped form is pre-registered in `WP52`'s log before it is built (exactly §23.7
  item 3: `D-H7x`'s projection, applied after the bound, for a walking body whose funnel route has a next waypoint
  `w0` and a following one `w1` with `cross(w0 − p, w1 − w0) ≠ 0`, and whose band wall point `c` satisfies
  `sign(cross(w0 − p, c − p)) = sign(cross(w0 − p, w1 − w0))`; `p` where Phase 5 left it) and run once against M. If it
  fails a common bar, (vii) or (viii), the traces go to the orchestrator; nothing is tuned; B-300 waits for the owner
  (§23.8).
- **S-H50 (build).** A built rule that fails any bar is reverted; B-300 stays open.
- **S-H51 (S-H36).** A change of the showcase lane fight's winner goes to the owner with the take before any re-time.
- **S-H52 (owner's rules).** A WP that needs to project an enemy's or an attacker's share, or to move a holder, stops.

### 23.11 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP51` | Records: evidence §10.23 (§23.2's trace and §23.6's trial, from `~/scratch/hz-a19/`); `DESIGN.md` B-300 restated with §23.2's figures (done in this amendment's commit); S-H48 | S | this amendment on `main` | evidence written; S-H48 not fired |
| `WP52` | Scratch probe of the corner-scoped form (S-H49): pre-registration, arm M+C, the bars of §23.10 (vii), (viii) and §22.9 (i), (v); traces of any harness scene it moves | M | `WP51` | per-arm table recorded; probe passed or S-H49 reported |
| `WP53` | Only after `WP52` passes (or the owner's answer to §23.8 chooses it): tests 1–7, the rule (`HorizonSolverScratch` wall normals; the wall query at the pass's start in `collision.rs` with typed errors reported as `MovementInvariant`, no `unwrap_or`; the projection last in `plan_horizon_steps`; docs), arm on every bar; S-H50 | M | `WP52` passed | kept or reverted |
| `WP54` | Goldens and pins once (battle 40's moved seeds restated under §19.9 item 3 with their trace; its Amendment 7 comment updated); storyboard take on radv (S-H51); `DESIGN.md` B-300; Q0180; a verifier's package gate green | S | `WP53` kept | records on the branch, gate green |

**Order with Amendment 18.** Independent in code (the contact pass's friend part against the frontier, `horizon_step`
and recruitment) and in the trace (no pursuer or attacker touches a wall), but not in the showcase: `D-H7x` moved the
lane fight's end (t681 → t653), so the two packages never share a branch or an arm, and whichever lands second
re-measures the other's showcase bars on its base. New bugs take numbers from **B-301** (none registered here).

### 23.12 As run: `WP51` (records, S-H48) and `WP52` (the corner-scoped probe) under Q0181 (c) (implementation agent, 2026-12-05)

The owner answered Q0181 with (c): (b) first, the corner-only push resistance on the inner side of a turn, then (a),
a wider route margin round open corners, as its own plan. Under (b) `WP53` is built only if `WP52`'s probe passes its
bars. Amendment 18 (`D-H7s′`, `D-H7r′`) landed on `main` at `93045ccf` after this amendment was written, so (§23.11,
"Order with Amendment 18") the base figures were re-measured on `93045ccf` before any probe figure, and every bar below
compares against that base. Evidence §10.24 (§10.23 is Amendment 18's). Development seeds only (the showcase's own
seed, the 24 matrix seeds on F31, clashes 1–4 and 7, harness development 1–1,000 with `--permute 7`); no held-out set
was played, traced, replayed or read; XD was not played (no arm was built). Branch `hz-a19-build` from `main`
`49b9a3e4` (the crates and assets of `93045ccf`).

- **Pre-registration** (`~/scratch/hz-a19b/logs/PREREG.md`, written 21:54:48, before arm MC's tools were built at
  21:56:52): the probe exactly as S-H49 words it (`D-H7x`'s projection after `bound_friendly_horizon_step`, for a
  walking body whose funnel route turns at its next waypoint `w0` toward `w1` with its near wall point on the turn's
  inner side, `p` where Phase 5 left it; prototype `scripts/mkC.py`, derived from `mkW.py` by those two changes); one
  run, no variant. Bar (vii)'s battle-40 clause was read as "lower than M on every seed where M has a contact, above M
  on none" (M has contacts on all 24 seeds).
- **`WP51`, S-H48 not fired.** M0 = `18815c4d` rebuilt from scratch: showcase 188 contact unit-ticks (eps 0.01), 85
  exact touches, 115 pressed by a friend; battle 40 548 / 479 pressed by a friend (traces byte-identical to
  `~/scratch/hz-a19/o/M/`); harness development 1–1,000, all 14 files byte-identical to `o/M/harness`.
- **Base M = `93045ccf`** (recorded before MC was measured): showcase 186 contacts (94 exact touches), 118 pressed by a
  friend, inner side of the turn 167; battle 40 566 (403 exact), 490 pressed by a friend; battle 41 none; lane fight
  t296–604, P0 with 4 left (Amendment 18's figure); its harness files are byte-identical to Amendment 18's K+S′+R′.
  Amendment 18's showcase bars hold on M: no run for any armed unit; no targetless or non-pursuit away walk over the
  body diameter (largest #19 0.04).

| Bar (MC against M) | M (`93045ccf`) | MC (M + probe C) | Verdict |
|---|---|---|---|
| (vii) showcase exact touches, total; per unit | 94 (12 units) | **1** (#26, an `AttackTarget` Roach analogue in the lane fight, no funnel turn); no unit above M | pass |
| — eps 0.01 (reported): total; pressed by a friend; inner-side presses | 186; 118; 110 | 61; 2 (outer side); **0** | — |
| (vii) battle 40 contacts (eps 0.01), every seed lower | 566 (490 pressed by a friend) | 414 (209), but **above M on 5 seeds**: s10 30 → 32, s17 19 → 20, s18 14 → 26, s20 11 → 28, s21 27 → 29 | **fail** |
| — by side, 24 seeds: inner-side presses / leg after the corner (no turn left) | 245 / 243 | **0** / 209 | — |
| (viii) harness dev 1–1,000 (`rows.py`) | — | `hallway`, `corridor`, `arc`, `cross`, `hold-line`, `enemy-press`, `deep-queue`, `wedge`, `stutter`, `surround-moving`, `mirror` byte-identical; **`gap`** deadlocks and give-ups 6 → 24 (14 scenes worse, 3 better), M1 2,145 → 3,459; **`lanes`** 4 → 95 (51 worse, 2 better), known answers 996 → 949, M1 8,218 → 13,261; **`corner`** M1 965 → 3,243, M1-hi 186 → 638 (completions equal) | **fail** |
| (viii) `--permute 7`, H-3 | 0 of 14,000 | 0 of 14,000 | pass |
| §22.9 (i) matrix flags; verdicts (decisive / stall / set-up / clock) | 0; 1,276 / 147 / 15 / 26 | 0; 1,276 / 147 / 15 / 26 | pass |
| — moved battles; expectation misses | — ; 6 | battle 40 only; 9 (+ 40 s17, s19, s33: the tanks win with 1 left where 2 are expected; the winner unchanged, no stall: restatable) | pass by restatement |
| — battle 41 (#4 stand s4/7/16/20); 39a; 31 | all six alive (5 / 2 / 3 / 3); no wipe; 0 time-outs | byte-identical | pass |
| — clashes 1–4, 7 | 10 clock ends, no flag | byte-identical | pass |
| (v) CS = S | — | `Solver` matrix and both clash files byte-identical | pass |
| Lane fight (reported, S-H51) | t296–604, P0 4 left | t296–620, P0 4 left | no flip |

**S-H49 fired** on (vii) and (viii). Nothing was tuned, no variant was tried, nothing was built; `WP53` and `WP54` did
not run, and B-300 stays open. The traces (`~/scratch/hz-a19b/tr/`, `movement_harness` with the prints of
`mkdbg.py`, and `mkCx.py`, which prints each body the scope projects):

- **The corner rule does what it was meant to do on the march.** Every inner-side press is gone, on the showcase
  (110 → 0) and on battle 40 (245 → 0); the showcase's exact touches fall from 94 to 1.
- **Battle 40's five worse seeds are the leg after the ramp's corner**, which the scope leaves alone by its
  definition (the route has no turn left): on s20 the corner contacts fall from 8 (6 pressed) to 7 (none pressed),
  but the column now reaches the ramp's north wall in a different order and #7 is pressed along it by a friend for 21
  ticks (t59–79, y = 46.5), where on M #8 touched it for 3.
- **`gap` seed 70** (twenty walkers of radius 0.75 through a 2-cell gap): the jamb face beside the gap is the inner side
  of every walker's turn into the gap, so the scope is on there (#12 is projected on 128 ticks from t142, normal
  (−1, 0), the face x = 24). On M, #12 is pushed onto the face at t140 and the terrain rule slides it into the opening
  (through by t160); under MC the friend push into the face is removed, the rest of it carries #12 south along the face,
  away from the opening, it jostles at x 22.7–23.25 for 270 ticks and gives up (t~430); #7 gives up behind it. This
  is §23.6's `gap` failure of `D-H7x` again: the jamb of a choke is the inner corner of the turn into it.
- **`lanes` seed 7** (48 walkers): #42 and #46 are projected against the face x = 24 from t99 and t92 (146 and 128
  ticks), stop on it and give up; #35 gives up behind #42.

So the corner scope keeps the corridor (`hallway`: straight legs) but not the choke: a crowd's push onto the jamb
beside an opening is what slides the front walkers into it, and that jamb is always the inner side of their turn.
What this leaves for the owner is in Q0181's update; the planner's (a) (the route margin) is the next plan either way.

## 24. Amendment 20 (planning agent, 2026-12-05) — Q0181 (c), Second Half: Rule `D-H8`, a Clearance-Limited Route Margin Round Open Corners (`WP55`–`WP58`)

- **Author:** a planning agent for the orchestrator, from the owner's answer to Q0181 ((c): the corner-only push rule
  first, then (a), "a wider route margin around open corners so columns do not visibly hug the cliff at 0.05 cells")
  after (b)'s probe failed its bars (§23.12, S-H49). Charter §6, full plan: the rule changes every Horizon route that
  rounds an open corner, so it moves battle outcomes, golden replays and the showcase. **Branch:** a package branch
  from `main` (`cf315493` or later); Horizon is `main`'s movement; `Solver` and `Legacy` stay byte-identical (S-H7).
- **Inputs:** §23 (B-300's trace, `D-H7x` and the corner-scoped probe, both rejected at chokes), B-300's row in
  `DESIGN.md` §4, Q0181 and its update, the owner's movement rules (2026-11-24, 2026-11-29), Q0162 (no fitting to test
  sets), the owner's 2026-11-20 note (survey first; simpler deviations allowed); `sim_map/src/pathfinding.rs`
  (`CORNER_SAFETY_MARGIN`), `sim_map/src/navmesh/funnel.rs` (the radius funnel), `sim_map/src/navmesh/search.rs` (TA*,
  the retry chain), `sim_map/src/navmesh/segment.rs` (the floods), `sim_core/src/catalog/movement_rules.rs`,
  `sim_core/src/checksum/encoding.rs` (`current_funnel_waypoints` is hashed).
- **Evidence** (scratch, never committed): `~/scratch/hz-a20/` (`logs/NOTES.md`; `scripts/corner_probe.rs`,
  `scripts/route_probe.rs`; `o/cv.txt`, `o/rt.txt`), built in `~/scratch/hz-a20-probe-wt` (detached at `cf315493`).
  Development scenes only: the showcase's own seed and seed 1 of battles 40, 41, 39a and 31 on F31. No held-out set was
  played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, Amendment 6's sets, 500,001–500,016, HZ-C2's
  showcase and crowd seeds); XD was not played. The base figures of §23.12 (`~/scratch/hz-a19b/o/M`, `93045ccf`) are
  reused; `cf315493` differs from `93045ccf` in no crate source (only `sim_core/tests/warp_in_tests.rs`) and in
  `units.ron`'s `requires_structures` (B-301), which `WP55` confirms by reproduction (S-H53).
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (allies nudge an attacker only within its
  weapon band; Hold Position never moves; enemies never push); Q0164 (a); F31; `D-H7t`; §19.9's stall classifier;
  Amendment 18's rules on `main` (`D-H7s′`, `D-H7r′`, §22.15's rulings); the contact pass, including the terrain
  slide that chokes depend on (§23.6, §23.12). `D-H8` changes where a route runs, never who pushes whom.

### 24.1 What the owner asked for, and what the base gives

The hug is the route's own geometry. The radius funnel keeps a route `ρ₀ = r + CORNER_SAFETY_MARGIN` from every
corner it rounds (`CORNER_SAFETY_MARGIN` = 214,748,365 raw ≈ 0.05, `sim_map/src/pathfinding.rs:51`), and the arc's
chords may dip `ARC_CHORD_DIP` = 0.025 inside that circle (`funnel.rs`), so a body that follows its route exactly
passes 0.025 to 0.05 of a cell off the cliff. Friendly pushes of a few hundredths (§23.2: 115 of 188 contact ticks)
then close that gap. §23.7 item 1 and the MW and MC takes showed that removing the press removes the touch but not
the look: the column still rides the cliff's foot.

The probe `route_probe.rs` (`o/rt.txt`) lists the corners the tick-0 routes round, with the open space beside each
(c, defined in §24.4):

| Scene | Corner (vertex) | What it is | Radii | c |
|---|---|---|---|---:|
| Showcase, site A | (26, 12), (29, 12) | top corner and tip of the north side wall of P0's base ramp (4 cells wide, x 26–29, y 8–12) | 0.375, 0.5 | 4.0 |
| Showcase, site A′ | (35, 52), (38, 52) | the mirror ramp of P1's base | 0.375, 0.5 | 4.0 |
| Showcase, site B | (26, 26), (26, 26.5) | corner of the central plateau, open ground | 0.375, 0.5 | 8.1–12 (cap) |
| Showcase, bases | (54.5–58, 53–58) | structures of P1's base | 0.375, 0.5 | 3.3–12 |
| Battle 40 | (44, 47) | the ramp's top corner the Roach analogues round | 0.5 | 4.0 |

The first measure tried (`corner_probe.rs`, `o/cv.txt`), the distance to the nearest wall in the corner's whole free
sector, was rejected while planning: site A's (29, 12) is the tip of a cliff line walkable on both sides, and that
sector includes the pocket behind the turn (x 26–29, y ≥ 12, its wall 3 cells away), which the route never faces.
The measure must look where the route passes, which §24.4 does with the arc's own half-plane.

### 24.2 How a route is built today, and where the margin enters

1. **Channel.** TA* (Demyen and Buro 2006) finds a channel of triangles whose widths admit the disc of radius `r`
   (`search.rs`), with the point funnel as a lower bound; the incumbent is the shortest pull.
2. **Pull.** The radius funnel (`funnel.rs`, plan D-6) runs Mononen's Simple Stupid Funnel with every point replaced
   by an anchor, portals shrunk by `ρ₀` at their obstacle ends (`shrink`), tangent directions between circles of the
   one radius `ρ₀` (`tangent_between`, `k = (σ_b − σ_a) ρ₀`), and a refinement that inserts any obstacle vertex closer
   than `ρ₀` to a tangent leg (`deepest_violation`) and drops a vertex that does not turn with its side
   (`turns_with_side`).
3. **Emission.** Each rounded vertex's arc becomes its two tangent points and the arc halved until every chord keeps
   `ρ₀ − ARC_CHORD_DIP` (`emit_waypoints`, `arc_points`); a start inside the first circle departs along its own
   tangent (D-A3, `depart_from_inside`).
4. **Legality and retries.** The route must pass the segment predicate at `r` (`is_legal`); otherwise, in order: the
   pinned pull, the **fitted retry** (a channel narrower than `2r + 2 · CORNER_SAFETY_MARGIN` pulled with the margin it
   has, `fitted_margin`), the zero-room retry (`r + ZERO_ROOM_SLACK`, gate lines), TA* restricted to legal pulls,
   and the portal midpoints.
5. **The margin also enters** the clamping of free portal ends (`clamp_free_end`, `keep_clearance_corners`,
   `implied_pass`) and TA*'s `clampable` test (`rho_max = r + CORNER_SAFETY_MARGIN`).
6. **Hashing.** The emitted waypoints are hashed per entity (`current_funnel_waypoints`, `checksum/encoding.rs`), so
   any change of a route's offsets moves checksums, with no change of format.

The margin is one number for the whole pull. Nothing measures the room beside a corner except the fitted retry,
which only ever makes the margin smaller, and only after two pulls have failed.

### 24.3 Survey of approaches, and the choice

1. **A uniform larger margin** (raise `CORNER_SAFETY_MARGIN`; equivalently erode the mesh by a larger agent radius,
   as Recast/Detour does). Simplest, but it narrows every passage the same way: the band a route may use in a gap of
   width `w` shrinks from `w − 2ρ₀` to `w − 2ρ`, the fitted retry fires in more channels, and it moves `Solver`'s routes
   too. It is exactly the narrowing of chokes, gaps and ramps this amendment must avoid. Rejected.
2. **Clearance-based paths** (Geraerts 2010, the Explicit Corridor Map, "short paths with a preferred clearance";
   Karamouzas, Geraerts and Overmars 2009, the indicative route method; Kallmann 2010/2014, Local Clearance
   Triangulations, paths of arbitrary clearance): the route keeps a preferred clearance from obstacles where the
   corridor has room and falls back towards the medial axis where it does not. The right principle, but a full
   corridor map or clearance triangulation is a second navigation structure. Its principle is kept; its machinery is
   not needed.
3. **Per-corner arcs scaled by the open space beside the corner.** The radius funnel already rounds each corner on a
   circle; giving each rounded corner its own radius, bounded by the room measured on the far side of the route, is
   (2)'s idea restricted to the only places the funnel route comes near a wall: its arcs. Tangents between circles of
   different radii are the same closed form with signed radii (`k = σ_b ρ_b − σ_a ρ_a`). **Chosen.**
4. **A steering offset** (Reynolds 1999, containment and wall following; DetourCrowd steering at offset corners;
   RVO's static-obstacle lines): moves bodies away from walls each tick while the route still runs along them, so the
   steering fights the route, costs every tick and every body, and §23.2 showed the step was never the presser (own
   step pressing 0 of 148 ticks). Rejected.
5. **Re-pulling with per-vertex radii inside the funnel** (variant of 3 that changes the string pull itself: shrink,
   refinement, clamping, `clampable`): the textbook-complete form, but it changes TA*'s pulled lengths (and so channel
   choice), the partial-knowledge clamps of free vertices, and every funnel invariant at once. Rejected for this
   amendment in favour of 3 as a **post-pull re-emission** (§24.5): the channel, the anchors and their sides stay the
   pull's own; only the offsets at open corners grow, and every grown offset is validated or given back.

### 24.4 "Open corner", defined

For a route of a disc of radius `r` rounding mesh vertex `v` (an `Anchor::Vertex`, not free) on side `s`:

- **The arc's half-plane.** `n_in` and `n_out` are the unit directions from `v` to the arc's tangent points of the
  base emission at `ρ₀` (for a D-A3 departure, `n_in` is the start's direction from `v`); `u = arc_middle(n_in,
  n_out, arc_sign)` (the existing helper, exact for a half turn); `H = {p : (p − v) · u > 0}`, open. `H` is where the
  route passes the corner: the walls of the corner itself lie strictly behind it (the arc lies between their normals),
  and so does any pocket behind the turn (site A's tip).
- **The far clearance** `c(v)` is the distance from `v` to the nearest point of `H` on any blocking edge for the
  request's access (walls, the border, blocking seams of known structures) that does not end at `v`, found by a flood
  from `v` bounded by `R = 4r + 2 · cap(r)`; `c(v) = R` when none is nearer. Exact: each edge is clipped to `H` by
  the sign of a Q32.32 dot product along it, its nearest point to `v` taken by projection, distances by
  `SimScalar::sqrt` floored to the raw grid.
- **The margin:** `m(v) = min(cap(r), max(CORNER_SAFETY_MARGIN, ⌊(c(v) − 4r) / 2⌋))`, with `cap(r) = r · p / 1000`
  and `p` the catalog's `open_corner_margin_permille` (shipped 500: half the body radius, §24.5). A corner is **open**
  when `m(v) > CORNER_SAFETY_MARGIN`.
- **Runs.** Consecutive `Vertex` anchors on the same side (a wall rounded at several vertices: a ramp's two corners, a
  bevel's pair, a geyser's lobe) take the run's smallest margin, so a leg along a wall stays parallel to it.

What the definition guarantees, at every corner (tests 3–5, 9):

- **N1, one-file passages unchanged.** If `c(v) < 4r + 2 · CORNER_SAFETY_MARGIN`, `m(v) = CORNER_SAFETY_MARGIN`:
  every passage too narrow for two bodies abreast with today's margins (`hallway`'s two-diameter corridor; `gap`'s
  2-cell gap for the radius-0.75 walkers of §23.6; any choke the fitted or zero-room retry serves) is routed exactly
  as today, bit for bit.
- **N2, the far file always fits.** Where `m(v) > CORNER_SAFETY_MARGIN`, `m ≤ (c − 4r)/2`, so the room left between
  the routed disc and the wall across is `c − 2r − m ≥ 2r + m`: a second body of the same radius passes beside it with
  the same margin. The route never takes for its own clearance more than it leaves on the far side.
- **N3, never below today's.** `m(v) ≥ CORNER_SAFETY_MARGIN` always; every leg keeps at least
  `r + CORNER_SAFETY_MARGIN − ARC_CHORD_DIP` from the vertices it rounds (today's floor) and at least `ρ₀` (to the
  refinement's tolerance) from every other obstacle vertex (V4 below).
- **N4, the channel is today's.** Same triangles, anchors, sides and turns; only the circles' radii change.

What it means on the maps (from §24.1 and the families' generators, `sim_fixtures/src/harness/corpus*.rs`):

| Place | c | Radii widened (m) |
|---|---:|---|
| Showcase sites A, A′ (4-cell ramps), battle 40's ramp | 4 | `r ≤ 0.8` fully (`r/2`: 0.1875 at 0.375, 0.25 at 0.5); `r = 0.875`: 0.25; `r ≥ 0.975`: none |
| Showcase site B, plateau corner in open ground | 8–12 | every radius, fully |
| `lanes` (3-cell gaps in a one-cell wall) | 3 | `r ≤ 0.6` fully; `r = 0.625`: 0.25; `r ≥ 0.725`: none |
| `gap` (gap of `w` cells, `w / 2r` in [0.7, 4.5]) | `w` | when `w ≥ 4r + 0.1`, i.e. `w / 2r ≥ 2 + 0.05 / r`; fully when `w ≥ 5r` |
| `corner` (geyser lobes at the gap) | lobe to lobe, `w − 0.5` | likewise |
| `hallway`, `corridor`, `deep-queue` (full-length corridors) | — | no corner rounded: unchanged |
| `arc`, `cross`, `hold-line`, `enemy-press`, `wedge`, `stutter`, `surround-moving`, mirror (open maps) | — | no corner rounded: unchanged |

So the 4-cell ramps of sites A and A′, which are most of B-300's contacts (§23.2: A 80 and A′ 43 of 188), are
passages with room for two files and get the wider margin with N2's guarantee; one-file chokes do not (N1). The
harness's `gap`, `lanes` and `corner` families have scenes on both sides of the line, so they are named in the bars.
A stricter definition that left every passage alone (for example, "no wall across within 6 cells") would leave sites
A and A′ as they are and fix only site B; it is recorded as the alternative the owner may choose if the bars fail at
chokes (S-H54), not as an arm.

### 24.5 Rule `D-H8` (Horizon only)

**Where.** In `sim_map`, after the retry chain of `find_route` (`search.rs`), on a route produced by TA*'s pull, the
pinned retry or the legal-only TA* pass (the full-margin, inscribed emissions); never on the fitted, zero-room or
midpoint routes, which serve channels too narrow for the margin (N1 holds there by construction). Lane-restricted
routes (`find_path_in_lane`) included, with V5.

**Steps** (`widen_open_corners`, `search.rs`; geometry in `funnel.rs`; the flood in `segment.rs`):

- **W1.** For each `Vertex` anchor that is not free, take `n_in`, `n_out`, `u` and `H` from the base emission (§24.4).
- **W2.** `c(v)` by a flood from `v` over the open triangles of its fan and beyond, crossing open edges within `R`,
  measuring each blocking edge that does not end at `v` clipped to `H` (a new
  `nearest_blocking_in_half_plane(mesh, access, scratch, (v, u), R)`, built on `blocking_features_near`'s flood).
- **W3.** `m(v)` per §24.4; runs take their minimum. If no anchor is open, return the route unchanged (the common
  case on narrow maps; no re-emission).
- **W4.** Re-emit with per-anchor radii `ρ_j = r + m_j`: `tangent_between((a, σ_a, ρ_a), (b, σ_b, ρ_b))` with
  `k = σ_b ρ_b − σ_a ρ_a`, `from = a + n σ_a ρ_a`, `to = b + n σ_b ρ_b`; arcs at `ρ_j` with chord floor
  `ρ_j − ARC_CHORD_DIP`; D-A3 with `ρ_1`.
- **W5. Validate**, in route order: **V1** every tangent whose `k` grew exists (`|d|² > k²` for a pair rounded on
  opposite sides); **V2** every widened anchor still turns with its side (`turns_with_side` with the pull's strategy
  and the per-anchor radii); **V3** every leg and chord touching a widened arc passes the segment predicate at `r`;
  **V4** no obstacle vertex other than a changed leg's own anchors lies strictly within `ρ₀` of it
  (`deepest_violation` at `ρ₀`, with its end exemptions): the widened route keeps today's clearance from every corner
  it does not round; **V5** a lane-restricted route's word is unchanged. A failure sets the run(s) of the anchors
  involved back to `CORNER_SAFETY_MARGIN` and returns to W4; at most one round per run plus one, so the stage ends,
  in the worst case with the base route.
- **W6.** The result keeps the base route's anchors and turns; waypoints, `length` and `departed` are the
  re-emission's; a diagnostic count `MeshRoute::widened` (anchors kept open) is added and changes no waypoint.

**Configuration.** `sim_map` gains `CornerRule { Uniform, Open { per_radius_permille: u16 } }`, held by the
`Pathfinder` (`Pathfinder::set_corner_rule`, default `Uniform`, so every `sim_map` test and caller that does not opt
in routes as today). `sim_core` reads `contact.open_corner_margin_permille` from `movement_rules.ron` (absent reads 0;
validated `≤ 1000`), and `SimWorld` sets `Open` only under `pipeline: Horizon` with a non-zero value, at construction
and whenever the movement rules are replaced; `Solver` and `Legacy` route with `Uniform` (S-H7, CS = S). The shipped
file sets 500. A request-level field was considered and not chosen: every route of a world shares the rule, and a
per-request field would touch every `PathRequestWithVision` literal for no behaviour.

**Why `cap(r) = r/2` (500 permille), not a fitted figure.** (1) It exceeds one contact-pass iteration's largest friend
step (`SOLVER_STEP_RADIUS_CAP`, 9/20 of the radius), the press that §23.2 measured closing today's 0.05; (2) it scales
with the body, so the visible gap is proportional to the unit; (3) it is the largest round fraction for which the
full margin needs no more than `5r` of far clearance (two bodies and a half), which every 4-cell ramp gives the
showcase's units. No showcase, battle or harness figure was used to choose it, and no other value is tried (S-H54).

**Determinism and cost.** Integer only (Q32.32 and exact lattice predicates); containers are the search's reused
`Vec`s, filled in route order; no allocation in steady state once the scratch has grown. Per route: one bounded flood
per rounded anchor (`R ≤ 5r`) and at most a few re-emissions; routes are asked on orders, repaths
(`REPATH_COOLDOWN_TICKS` 12, `STALL_REPATH_TICKS`) and dashes, not per tick. If C-0 comes within 1 % of the floor, the
build adds a per-vertex cache of the blocking edges within `R_max` (keyed by `nav_version`) with a
`// PERFORMANCE RATIONALE:` block; not before.

### 24.6 StarCraft II basis

5.0.14 data has no field for a route's offset from a corner: a ground unit's mover is `CMoverAvoid` with no field but
placement (`core MoverData:7`), and a unit collides with terrain by `InnerRadius` (`liberty UnitData:4837–4839`, the
Marine's 0.375); pathing is the engine's (a navigation mesh and a radius-aware funnel, as the project's D-4 to D-7
already model). `CORNER_SAFETY_MARGIN` (0.05) is the project's own choice, not a sourced value. The wiki mirror
(`~/scratch/sc2-wiki/`, secondary) has `CMover`'s fields (`Clearance`, `ClearanceLookahead`), which are a missile's
height above ground, not a path offset. Observed play (marked as such, charter §8): a column leaving a main base walks
down the ramp and round its foot without visibly scraping the side walls; no measurement of the offset is held. So
`D-H8` changes no sourced value (radii, speeds, priorities, who pushes whom); it is a **minor difference in detail**
of route shape, recorded here and in B-300's row (charter §8, "minor differences in details are allowed if
recorded"), chosen by the owner in Q0181 (c).

### 24.7 Interaction with Amendment 18, and the lane fight's new contact (#26)

- **`D-H7s′`** (the forward half-plane of an unengaged attack-mover, `horizon_step`) reads the body's goal, the
  route's next waypoint. Under `D-H8` that waypoint lies up to `cap(r) − 0.05` further from the corner, so the
  half-plane turns with the route; no code is shared. **`D-H7r′`** (call for help reaches attack-movers) does not read
  routes. Both are on the base, and every bar below compares against a base that has them.
- **#26** (§23.12's base: the P1 Roach analogue on `AttackTarget`, 5 exact touches at t331–335 at (28.5, 38.0) against
  the corner (29, 38) of the central plateau's ledge): `~/scratch/hz-a19b/o/M/attr_exact.txt` shows a pursuer whose
  own step points away from the wall (−0.077 per tick) while a friend's push presses it in (+0.04 to +0.11), and from
  t333 its route turns at that corner (`legturn` 23, `dw0` 3.94). That is B-300's mechanism (a route that rounds a
  corner at `ρ₀`, closed by a friend's push) on a pursuer, which the owner's rules allow a friend to nudge. It is **in
  scope**: `D-H8` applies to every Horizon route, a pursuit's included, and the corner (29, 38) has `c ≥ 3` (the
  free-sector probe, `o/cv.txt`, gives 3; the arc's half-plane only leaves walls out), open for `r = 0.5` (`m` =
  0.25). It is **not a new defect** and takes no number: it is B-300 on a pursuer, recorded in B-300's row; B-302
  stays free. Its touches count in bar (vii)a.

### 24.8 Determinism, checksum and goldens

- The checksum **format** does not change: no field is added to hashed state, and `CHECKSUM_SCHEMA_VERSION` stays
  where `main` has it. The `movement_rules.ron` field is catalog data, not world state.
- Checksum **values** move under Horizon wherever a unit's route rounds an open corner, because the waypoints are
  hashed (`current_funnel_waypoints`) and bodies then walk elsewhere. `Solver` and `Legacy` worlds are bit-identical
  (S-H7).
- **Goldens** (`sim_core/tests/fixtures/golden_replay*.ron`, the determinism jobs' replay) are re-recorded once, after
  the build is kept, on the four builds (debug and release, native and `wasm32-wasip1`), with the first differing
  checkpoint of each traced to a widened route (§22.9 (iv)). Matrix pins and battle restatements follow §19.9 item 3.
- Bit-for-bit platform independence holds by construction (integer arithmetic, deterministic iteration); the
  determinism jobs are the check.

### 24.9 Tests (written in `WP57`; red on the base where marked)

`sim_map` (unit tests in `funnel.rs` and `search.rs`; integration in `crates/sim_map/tests/funnel_tests.rs` and
`pathfinding_properties.rs`):

1. **Red on M:** `tangent_between` with unequal radii, all four side combinations: the line is tangent to both
   circles (each centre's distance to it equals its radius within 2⁻²⁰) and equal radii reproduce today's tangent bit
   for bit.
2. **Red on M:** a single convex corner in open ground, `r = 0.5`, rule `Open { 500 }`: the arc's waypoints lie at
   0.75 from the vertex (2⁻²⁰), chords keep `0.75 − ARC_CHORD_DIP`, and `widened == 1`.
3. **Green before and after:** a gap of width `4r + 2 · CORNER_SAFETY_MARGIN − 2⁻³²` (N1): the route under `Open` is
   bit-identical to `Uniform`.
4. **Red on M:** a gap of width `w` in `(4r + 0.1, 5r)`: the jamb's margin is `⌊(w − 4r)/2⌋` exactly, and
   `c − 2r − m ≥ 2r + m` (N2).
5. **Red on M:** the tip of a cliff line with a pocket behind the turn (site A's shape: a 4-cell ramp whose side wall
   ends, and a wall 3 cells behind the tip): the pocket does not limit the tip (`m = r/2`), and the ramp's far side
   wall does (a 2-cell ramp of the same shape keeps `CORNER_SAFETY_MARGIN`).
6. **Red on M:** V4: a widened leg that would pass within `ρ₀` of a second obstacle vertex gives its run back
   (that corner's offset is `ρ₀`, the route otherwise widened); V2, V1 and V5 each by a scene.
7. **Green before and after:** under `Uniform` the existing funnel, search and property tests are unchanged.
8. **Red on M (property, `pathfinding_properties.rs`):** on random maps and requests under `Open`: the route is legal;
   N2 and N3 hold at every anchor; the length exceeds the `Uniform` route's by at most `Σ (m_j − CORNER_SAFETY_MARGIN)
   · θ_j + 2⁻¹⁶` over its widened anchors (`θ_j` the turn); the anchors and sides equal `Uniform`'s.

`sim_core` (`crates/sim_core/src/catalog/movement_rules.rs` units; integration in `crates/sim_core/tests/`):

9. **Red on M:** `open_corner_margin_permille` parses; absent reads 0; 1,001 is refused with a typed error.
10. **Green before and after (S-H7):** a `Solver` catalog with the field set plays a scene with an open corner
    bit-identically to the same catalog without it.
11. **Red on M (integration, `open_corner_tests.rs`):** a column of eight ground units chosen from the shipped catalog
    by properties (armed, smallest radius; no identity named, C5) attack-moves round a plateau corner in open ground
    on a test map: no walking body's clearance minus its terrain radius falls below `CORNER_SAFETY_MARGIN` within two
    cells of the corner, and none touches.
12. **Green before and after:** the same column through a one-file gap (`c < 4r + 0.1`): per-tick positions
    bit-identical to `Uniform`.
13. **`runtime_catalog_tests.rs`:** the field is read at run time (C6).

Existing `sim_core` tests that assert today's `r + CORNER_SAFETY_MARGIN` offset on an open corner under the shipped
(Horizon) catalog (`route_following_tests.rs:1253`, `terrain_radius_tests.rs:47`, and any the build finds) are
restated to `ρ(v)` with their scene's `c` in the comment, or set to `Uniform` where the test is about the funnel's
uniform geometry; each restatement is listed in the handback.

### 24.10 Bars and stop rules (registered now; development seeds and XD only)

**Arms.** **M** = `main` at the package's base (`cf315493` or later; its figures recorded in `WP55` before any arm
is built); **MD** = M + `D-H8` (`p` = 500). One run each, release tools, `~/scratch/hz-a19b/scripts` reused
(`build.sh`, `measure.sh`, `wallattr.py`, `attrside.py`, `b40.sh`, `rows.py`, `lane.py`, `detour18.py`, `matsum.py`,
`stallsum.py`, `c0.sh`); dbg prints as `mkdbg.py`. Held-out sets are forbidden (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE,
500,001–500,016); XD 7,000,001–7,010,000 only on a built arm.

**Common bars** as §22.9 (i)–(vi) against M (matrix flags, stall classifier, misses not above M except restatements
under §19.9 item 3, every moved battle attributed; battle 41 all six alive and #4's longest out-of-reach stand ≤ 25
ticks; battle 39a no Roach wipe; battle 31 0 time-outs; C-0; goldens; CS = S; clippy and C3, C8, C10–C14), plus:

- **(vii) Showcase.** (a) Exact touches (clearance − terrain radius < `WALL_CONTACT_TOLERANCE`) lower than M's in
  total (§23.12's base: 94) and on no unit above M; eps-0.01 contacts and presses by a friend reported. (b) **Corner
  clearance**: for walking armed ground units (attack-move or move, no target) within 2 cells of the vertices of
  site A ((26, 12), (29, 12)), A′ ((35, 52), (38, 52)) and B ((26, 26), (26, 26.5)), `g` = clearance − terrain radius
  at each tick's end (`wall_probe.rs`'s `WU` rows): at each site the median of `g` rises by at least 0.06 (under half
  the smallest widening there, 0.1875 − 0.05), the share of unit-ticks with `g < 0.05` at least halves, and the 10th
  percentile does not fall. (c) Stills at M's frames `f419`, `f434`, `f554` from the MD take, for the owner.
- **(viii) Battle 40.** Exact touches lower in total; per seed, contacts (eps 0.01) within 2 cells of a widened
  vertex not above M on any seed; per-seed totals reported, a seed above M attributed by trace (order of arrival, the
  leg after the corner; §23.12 showed per-seed totals move with arrival order).
- **(ix) Harness development 1–1,000**, 13 families and the mirror: every family not worse by `rows.py` (completions,
  give-ups, deadlocks, in range, stuck with room, known answers, M1, M1-hi, `fo_move_max`; §19.9 item 2), with two
  columns added in `WP55` before any arm is measured: `path` (summed route length walked) and `mean_done_tick`, both
  not worse (inside M's 95 % interval or better). Named: `gap`, `lanes`, `corner`, `hallway`, `corridor`. **Predicted
  byte-identical** (no corner they round is open, §24.4): `hallway`, `corridor`, `deep-queue`, `arc`, `cross`,
  `hold-line`, `enemy-press`, `wedge`, `stutter`, `surround-moving`, mirror. `--permute 7`: H-3 0 of 14,000.
- **(x) Lane fight** (S-H36, S-H51): winner, survivors and its first and last tick reported; a change of winner goes to
  the owner with the take before anything else.
- **(xi) Path length and arrival.** The summed length of the showcase's tick-0 routes rises by at most 2 %; the lane
  fight's first tick is not later than M's by more than 2 % (M: t296); battle 40's and the matrix's mean first-shot
  tick per battle reported.
- **(xii) Throughput.** C-0 every row ≥ 54 projected ticks per second (the owner's floor; §22.15's lowest row 54.8),
  release bench every scenario ≥ 25 (real time).

**Stop rules.**

- **S-H53 (premise).** If `WP55` finds the base does not reproduce `~/scratch/hz-a19b/o/M` (showcase `attr.txt` and
  `attr_exact.txt`, `b40.tr`, the 14 harness files byte-identical), the implementer stops and reports.
- **S-H54 (probe, `WP56`).** The prototype is pre-registered in `WP56`'s log exactly as §24.4–§24.5 word it
  (`p` = 500) before its tools are built, and run once. If it fails a common bar or (vii)–(xii), the traces go to
  the orchestrator; nothing is tuned, no other `p`, measure or scope is tried. If the failure is at a choke (`gap`,
  `lanes`, `corner`), the orchestrator offers the owner §24.4's stricter scope in Q0181.
- **S-H55 (build).** A built rule that fails any bar is reverted; B-300 stays open.
- **S-H56 (prediction).** A family predicted byte-identical in (ix) that is not stops the measurement until the scene
  is traced: either the definition leaks into a place it must not reach (a bug of the rule) or the prediction was
  wrong (recorded, then measurement resumes).
- **S-H57 (S-H7).** CS ≠ S, or any `Legacy` change: stop.
- **S-H51** and **S-H52** carry: a lane-fight winner change goes to the owner with the take; a WP that finds it
  needs a contact-pass rule, an enemy's or attacker's push, or a holder moved, stops (`D-H8` is a route rule only).

### 24.11 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP55` | Records and premise: evidence §10.25 (this amendment's probes); base M on the package's base (S-H53); `rows.py` gains `path` and `mean_done_tick`; a `cornerclr.py` for (vii)b and its M figures; `PREREG.md` for `WP56` | S | this amendment on `main` | M's figures recorded; S-H53 not fired |
| `WP56` | Scratch probe: arm MD as a patch (`mkD.py`, the code of §24.5 with the catalog field set), measured on every bar of §24.10 except XD, C-0 and goldens; traces of any moved harness scene that is worse, and of any family that breaks S-H56 | M | `WP55` | per-arm table recorded; probe passed, or S-H54 reported |
| `WP57` | Only after `WP56` passes: build on the package branch (`CornerRule`, per-anchor tangents and emission, `widen_open_corners`, the half-plane flood, the catalog field and its validation with typed errors, `SimWorld` wiring under Horizon only, module docs and invariants of `funnel.rs`, `search.rs`, `pathfinding.rs` updated); tests 1–13 and the restated tests; every bar on the built arm, XD and C-0 and the bench included (S-H55) | L | `WP56` passed | kept or reverted |
| `WP58` | Goldens and pins once (four builds, first differing checkpoints traced); battle restatements under §19.9 item 3; the storyboard take on radv (S-H51) with stills at M's frames; `DESIGN.md` B-300 (fixed or narrowed, with the figures) and §5 if the bench moved; Q0181's resolution and its move to `closed/`; a verifier's package gate green | S | `WP57` kept | records on the branch, gate green |

**Order.** No other package of this plan is open. A package that changes routes or the contact pass and lands first
makes this one re-measure M on its base (S-H53 against that base's own figures). New bugs take numbers from **B-302**.

### 24.12 Decisions, and what is out of scope

- **Decided (agent's call, charter §8):** open corners include passages with room for two bodies abreast with N2's
  guarantee (the 4-cell ramps of sites A, A′ and battle 40), because they carry most of B-300's contacts; the
  stricter scope that excludes them is kept for the owner (S-H54), not tried.
- **Decided:** `D-H8` is a post-pull re-emission, not a re-pull (§24.3 item 5); `Solver` and `Legacy` keep the uniform
  margin; the parameter is catalog data (`open_corner_margin_permille`), honoured under Horizon only.
- **Out of scope:** the friend's press itself (`D-H7x` and the corner scope stay rejected; the press at a widened
  corner must now close a quarter cell instead of a twentieth); the own-step corner chord (§23.7 item 2: `D-H8`'s
  wider circle moves the chord off the corner by the same widening, so its onsets are reported in (vii)a, not
  barred); contacts on legs that round no corner (battle 40's leg after the ramp, reported in (viii)); routes of
  structures' footprints the request does not know (free vertices have no circle, unchanged).

### 24.13 As run: `WP55` (records, S-H53) and `WP56` (the probe) under Q0181 (c) (implementation agent, 2026-12-06)

Branch `hz-a20-build` from `main` `9b5e8a3d` (the crates of `cf315493` plus `warp_in_tests.rs`, and B-301's
`units.ron`). Evidence §10.26. Development seeds only (the showcase's own seed, the 24 matrix seeds on F31, clashes 1–4
and 7, harness development 1–1,000 with `--permute 7`); no held-out set was played, traced, replayed or read; XD was
not played (no arm was built).

- **Pre-registration** (`~/scratch/hz-a20b/logs/PREREG.md`, sha256 `5ca8e1249235cf32…`, written 00:00:33, before
  any code of the rule existed; arm MD's tools were built at 00:12:53): the rule exactly as §24.4–§24.5 word it with
  `p` = 500, the bars of §24.10 (WP56's share: (i), (ii) without XD, (v), (vii)–(xi)), and the readings the plan
  leaves open: W5 gives back the runs named by the **first** fault of a round; V3 checks every polyline leg with an
  end on the arc of a widened anchor or of its neighbour; (vii)b uses a probe radius of `r + 2`, so that `g` is not
  capped within 2 cells of a vertex (the old probe's `r + 0.5` capped site A's median at 0.5); (viii)'s "widened
  vertex" is the ramp corner (44, 47) that §24.1 lists; (xi)'s first shot is the first weapon release of a run.
  The probe's code (`scripts/mkD.patch`, sha256 `f45cf1ee0a338312…`, tests 1–5 of §24.9 included and green) was
  written in the package worktree and reverted after the run; nothing of it is committed.
- **`WP55`, S-H53 not fired.** M = `9b5e8a3d` rebuilt: the showcase traces (`show.tr`, `attr.txt`, `attr_exact.txt`),
  `b40.tr` and all 14 harness files are byte-identical to `~/scratch/hz-a19b/o/M`, and so are the matrix, the
  clashes, battle 41's stands and the lane-fight log. One tool defect was found and fixed before any figure was read:
  `build.sh` restored the sources with their old modification times after a patched build, so cargo could reuse the
  patched library for a clean one (the first M build did); the script now touches every crate source. `rows.py`
  gained `path` and `mean_done_tick`; `cornerclr.py` measures (vii)b and (xi).

| Bar (MD against M) | M (`9b5e8a3d`) | MD (M + `D-H8`, `p` = 500) | Verdict |
|---|---|---|---|
| (vii)a showcase exact touches, total; per unit | 94 (12 units) | 61 (7 units), but **above M on #7 3 → 5, #10 0 → 1, #12 2 → 13, #13 33 → 35** | **fail** |
| — eps 0.01 (reported): total; pressed by a friend; by site A / A′ / B / elsewhere | 186; 118; 80 / 44 / 43 / 19 | 98; 67; 66 / 3 / 10 / 19 | — |
| (vii)b site A: median `g`; share `g < 0.05`; 10th percentile | 0.671; 0.179; 0.0024 | **0.725 (+0.054)**; **0.150**; **0.0020** | **fail** (all three) |
| (vii)b site A′ | 0.258; 0.224; 0.015 | **0.273 (+0.015)**; 0.047; 0.080 | **fail** (median) |
| (vii)b site B | 0.234; 0.338; 0.009 | 0.438 (+0.204); **0.223**; 0.037 | **fail** (share) |
| (viii) battle 40 exact touches; eps 0.01 total (friend) | 403; 566 (490) | 311; 449 (366) | pass; reported |
| (viii) battle 40 contacts within 2 cells of (44, 47), per seed | — | **above M on 7 seeds**: s2 12 → 28, s4 13 → 16, s15 15 → 21, s19 14 → 24, s22 18 → 23, s33 13 → 14, s3203386110 12 → 29 | **fail** |
| (ix) harness dev 1–1,000 (`rows.py`, with `path`, `mean_done_tick`) | — | no family worse; `gap` (638 scenes moved), `corner` (873), `lanes` (589): deadlocks equal (6, 0, 4), M1 2,145 → 2,069, 965 → 918, 8,218 → 8,037, `path` and `mean_done_tick` lower; the 11 families predicted byte-identical and the mirror byte-identical (S-H56 not fired) | pass |
| (ix) `--permute 7`, H-3 | 0 of 14,000 | 0 of 14,000 | pass |
| (i) matrix flags; verdicts (decisive / stall / set-up / clock) | 0; 1,276 / 147 / 15 / 26 | 0; 1,276 / 147 / 15 / 26 | pass |
| — moved battles; expectation misses | — ; 6 | battle 40 only (every seed's end moved); **4** (battle 40 s7 and s13 now met: the tanks win, where on M the Roach analogues won) | pass |
| — battle 41 (#4 stand s4/7/16/20); 39a; 31; clashes 1–4, 7 | all six alive (5 / 2 / 3 / 3); no wipe; 0 time-outs | byte-identical; byte-identical | pass |
| (v) CS = S | — | `Solver` matrix and both clash files byte-identical | pass |
| (x) lane fight (S-H51) | t296–604, P0 4 left | t296–616, P0 3 left | no flip |
| (xi) tick-0 routes summed; lane fight's first tick; mean first shot (matrix; battle 40) | 1,653.54; t296; 24.25; 76.29 | 1,663.77 (+0.62 %); t296; 24.25; 76.29 | pass |

**S-H54 fired** on (vii)a, (vii)b and (viii); not at a choke (`gap`, `lanes` and `corner` are better). Nothing was
tuned, no other `p`, measure or scope was tried, nothing was built; `WP57` and `WP58` did not run, the goldens are
untouched, and B-300 stays open. The traces (`~/scratch/hz-a20b/logs/RESULTS.md`, `scripts/sitetrace.py` on the
`HZPROBE` traces, the dbg trace's step rows):

- **The routes are widened as designed.** The tick-0 routes round (29, 12), (26, 26), (26, 26.5) and (35, 52) at
  0.5625 for the radius-0.375 units (M: 0.425), and the leg along the plateau face north of site B runs at
  x = 25.4375 (M: 25.575). At A′, where the bodies follow their routes, the contacts fall from 44 to 3, and the
  unit-ticks whose nearest wall is the face y = 52 rise from a median `g` of 0.056 to 0.181 (below 0.05: 96 → 6 of
  247).
- **Site A: the bodies do not follow the wider route; friends press them onto the ramp's north wall.** The low-`g`
  ticks are bodies pressed by friends onto the wall y = 12 on the straight leg towards (29, 12) and onto the vertex
  itself, 0.2 to 0.56 off a widened route (#7 and #10 touch the vertex with a route offset of 0.5625; #13, radius
  0.5, walks along y = 11.5 for 44 ticks on a route offset 0.75). #12 (radius 0.5) keeps 0.55 at (29, 12) on both arms
  (that corner of its route is not open) and is pressed along y = 11.5 for 23 ticks in the new order of arrival. At
  site A, 59 of MD's 66 contacts are presses by a friend (M: 70 of 80).
- **Site B: the own step cuts the arc, then walks the next leg beside the wall.** A body that cuts the widened arc
  aiming at the next arc waypoint arrives at the leg after the corner beside the wall (x 25.58–25.62, `g` 0.03 to
  0.05) and walks along it towards a waypoint 8.5 cells ahead, closing on the route by 0.15 over those 8.5 cells (#9,
  t271–292, no friend push). This is the own-step corner chord (§23.7 item 2), which §24.12 left out of scope.
- **Site A′'s median** is pooled over two populations: over half the unit-ticks within 2 cells of the vertices are
  nearest the vertex itself and already stand about 0.64 off (unchanged), so the pooled median moves 0.015 although
  the face population moves 0.125. Bar (vii)b's median, as registered, cannot see that change.
- **Battle 40**: the per-seed rises near the ramp corner are the column's new order of arrival: on s2 #8 still touches
  the corner by its own step at t38, then #7 and #8 are pressed along the ramp's north wall (y = 46.5, the leg after
  the corner) t54–81, where on M that leg had one contact (#7, t81). Battle 40's end tick moved on every seed; on s7
  and s13 the tanks now win (expectation met), so the matrix's misses fall from 6 to 4.

So `D-H8` widens the routes and helps where bodies follow them (A′, and B's contacts 43 → 10), keeps the chokes, the
matrix, `Solver` and the lane fight's winner, but does not lift the corner clearance at the showcase's main ramp
(site A), because there the gap is closed by friends' presses along the wall and by the own step's chord, which a
route rule does not reach. What this leaves for the owner is in Q0181's update.

### 24.14 As run: `WP57` under Q0184 (b): `D-H8` built, measured and withheld under S-H55 (implementation agent, 2026-12-06)

The owner answered Q0184 (b): ship `D-H8` as measured, accepting the three bars the probe missed ((vii)a per unit,
(vii)b, (viii) per seed); every other bar of §24.10 and stop rules S-H55, S-H56 and S-H51 still apply. Branch
`hz-dh8-build` from `main` `9e9fe2be` (the crates of `9b5e8a3d` plus Amendment 21's `D-B295`, B-282's larva wander
and B-298's larva orders; `sim_map` unchanged). Evidence §10.34. Development seeds and XD only (the showcase's own
seed, the 24 matrix seeds on F31, clashes 1–4 and 7, harness development 1–1,000 with `--permute 7`, XD
7,000,001–7,010,000 on the built arm); no held-out set was played, traced, replayed or read. Nothing was tuned.

- **M re-measured on the new base (before building).** The showcase's contact traces (`attr_exact.txt`; `attr.txt`
  but for one row's target column), `b40.tr` per seed, the 14 harness files, the `--permute 7` files, the clashes,
  battle 41's stands and the lane fight's log are byte-identical to the probe's M; the matrix differs only in battle
  21 (D-B295's own restatement) and the showcase only after tick 340 (D-B295's cleared targets). One bar's base moved:
  (vii)b at site A′, where walking units the stale target used to exclude now count (n 576 → 808; median 0.258 →
  0.193, share below 0.05 0.224 → 0.272, p10 0.015 → 0.021). The probe's premise holds.
- **The build** (`b9c73195`, `7e2a34a9`; reverted in `16203381`): the probe's patch with its behaviour unchanged (the
  built arm's showcase trace and its `gap`, `lanes` and `corner` files are byte-identical to the raw patch's on the
  same base, and every showcase, battle-40 and harness figure below equals §24.13's MD), plus two things the probe did not need: `SimWorld`
  sets the pathfinder's corner rule from the catalog at construction **and at the start of every tick** (tests and
  tools replace `catalog` on a live world; a `Solver` or `Legacy` catalog so set routes `Uniform` from the next tick),
  and `D-H8`'s scratch is boxed (the search is held inline by every world; clippy's stack-array bound). Tests 1–13
  of §24.9 are in, with three readings made exact:
  - **Test 11 restated.** As registered (no walking body nearer the cliff than `CORNER_SAFETY_MARGIN` within two cells
    of the corner) it cannot pass under `D-H8`: every body of the column, even spaced two cells apart, advances past
    the arc's first waypoint and steps along the chord to the next, so it cuts the widened arc to 0.0003–0.05 of the
    cliff for 2–4 ticks, as on M (the own-step corner chord of §23.7 item 2, out of scope by §24.12). The test asserts
    what the rule gives: every waypoint a walking member's route holds within two cells of the corner lies at least
    `t + t/2` from it (red on M: 0.3625 < 0.4688), and no body touches the cliff.
  - **Test 8's N3** compares each vertex with the `Uniform` route's own distance where a wedged start already puts that
    route inside the floor (the D-3 legs), as "never below today's" says; its **length bound** is the tangent-and-arc
    routes', so the `Uniform` polyline's chord shortfall at each widened vertex is added (a case grew 0.19277 against
    0.19247 from chords alone).
  - **Test 6**: V4 by a scene (a pillar 5.4 from an open corner that the widened leg would graze; given back, the
    route is today's, and widened without the pillar); V1, V2 and V5 by forced margins on a chicane (V2 only fires
    for unequal margins inside a run, which the rule never assigns, so it is a safety net).
  - **Restated:** `terrain_radius_tests` T-3 (the quadrant corner faces open ground: `T + T/2`). `route_following_tests`
    (`:1253`) passes unchanged (its corner keeps the uniform margin there).

| Bar (MD against M on `9e9fe2be`) | M | MD (`b9c73195`) | Verdict |
|---|---|---|---|
| (vii)a showcase exact touches, total; per unit | 94 (12 units) | 61 (7 units); above M on #7 3 → 5, #10 0 → 1, #12 2 → 13, #13 33 → 35 | total lower; per unit **missed, accepted by the owner (Q0184 (b))** |
| — eps 0.01 (reported): total; pressed by a friend; site A / A′ / B / elsewhere | 186; 118; 80 / 44 / 43 / 19 | 98; 67; 66 / 3 / 10 / 19 | — |
| (vii)b site A: median `g`; share `g < 0.05`; p10 | 0.671; 0.179; 0.0024 | 0.725 (+0.054); 0.150; 0.0020 | **missed, accepted by the owner (Q0184 (b))** |
| (vii)b site A′ | 0.193; 0.272; 0.021 | 0.231 (+0.038); 0.046; 0.074 | median **missed, accepted by the owner (Q0184 (b))**; share and p10 pass |
| (vii)b site B | 0.234; 0.338; 0.009 | 0.438 (+0.204); 0.223; 0.037 | share **missed, accepted by the owner (Q0184 (b))**; median and p10 pass |
| (vii)c stills at M's frames | — | `f419`, `f434`, `f554` of the MD take on radv, beside the same frames of an M take (the same binary with the margin at 0): `~/scratch/hz-dh8b/showcase/sheet_dh8_M0_vs_MD.png` | reported |
| (viii) battle 40 exact touches; eps 0.01 (friend) | 403; 566 (490) | 311; 449 (366) | pass |
| (viii) contacts within 2 cells of (44, 47), per seed | — | above M on s2 12 → 28, s4 13 → 16, s15 15 → 21, s19 14 → 24, s22 18 → 23, s33 13 → 14, s3203386110 12 → 29 | **missed, accepted by the owner (Q0184 (b))** |
| (i) matrix flags; verdicts (decisive / stall / set-up / clock) | 0; 1,279 / 150 / 10 / 25 | 0; 1,279 / 150 / 10 / 25 | pass |
| — moved battles; misses | —; 6 | battle 40 only (every seed's end tick); 4 (tanks now win s7 and s13) | pass |
| — battle 41 (#4 stands s4/7/16/20); 39a; 31; clashes 1–4, 7 | all alive; no wipe; 0 time-outs | byte-identical | pass |
| (ii)/(ix) harness dev 1–1,000 (`rows.py`) | — | no family worse; `gap` 638, `corner` 873, `lanes` 589 scenes moved (deadlocks 6, 0, 4 equal; M1 2,145 → 2,069, 965 → 918, 8,218 → 8,037; `path`, `mean_done_tick` lower); the 11 predicted families and the mirror byte-identical (S-H56 not fired) | pass |
| (ii) `--permute 7`, H-3 | 0 of 14,000 | 0 of 14,000 (the 14 files equal §24.13's MD) | pass |
| (ii) XD 7,000,001–7,010,000 (reference `hz-a18b/o/KSR/xd`; M's own `corner` run equal to it) | `corner` `fo_move_max` 0.1319 (scene 7,005,783) | **`corner` `fo_move_max` 0.1570**, one scene: 7,006,755 (w 3, r 0.75, 18 movers) 0.0268 → 0.1570 at tick 93, two members converging on routes that round the same lobe corner at the widened offset (every other scene ≤ 0.1112); `gap` and `lanes` not worse (`fo_move_max` 0.2110 = 0.2110, 0.1123 → 0.1066; deadlocks 55 → 53, 51 = 51), `arc`, `cross`, `corridor`, `hold-line` byte-identical, the rest not measured after S-H55 fired | **fail (S-H55)** |
| (iii)/(xii) C-0 lowest row; bench lowest scenario | `showcase_canyon` 400, P 54.4; creep 41 | `showcase_canyon` 400, P 55.4 (every row ≥ 54); creep 44 (every scenario ≥ 25) | pass; `DESIGN.md` §5 unchanged (no row moves 6 %) |
| (iv) goldens | — | re-recorded on the build (reverted with it); `golden_replay` first differs at checkpoint 1 (tick 6: `blue_infantry` rounds (30, 30) at 0.5625, M 0.425), `golden_replay_orders` at checkpoint 3 (tick 21: `blue_column` rounds (34, 30) likewise); with the margin at 0 both lists stay `D-B295`'s; native and `wasm32-wasip1`, debug and release | pass |
| (v) CS = S | — | `Solver` matrix CSV and both clash files byte-identical (headers' catalog path aside) | pass |
| (vi) clippy, C3, C8, C10–C14 | — | clippy clean (`sim_map`, `sim_core`, all targets); `cargo gate quick` green (fmt, clippy on `sim_core` and `sim_map`, 185 targets including `workspace_checks/charter`) | pass; the package gate is the verifier's |
| (x) lane fight (S-H51) | t296–604, P0 wins | t296–616, P0 wins (as §24.13) | no flip |
| (xi) tick-0 routes; lane fight's first tick; mean first shot (matrix; battle 40) | 1,653.54; t296; 24.25; 76.29 | 1,663.77 (+0.62 %); t296; 24.25; 76.29 (unchanged) | pass |

**Withheld (S-H55).** Every bar holds or is one the owner accepted, except common bar (ii): on XD the `corner` family's
worst moving-friend overlap rises above M's (§19.9 item 2 asks `fo_move_max` "not worse than M", a family maximum, as
§14's `deep-queue` scene 655 was judged). The rise is `D-H8`'s: the scene played in one binary with the catalog's
margin at 500 and at 0 gives 0.1570 and 0.0268. That bar is not among the three the owner accepted, so the build is
reverted (`16203381`; patches `~/scratch/hz-dh8b/patches/0001-*.patch`, `0002-*.patch`), the goldens and battle 40's
matrix note revert with it, and B-300 stays open in `DESIGN.md` §4 as before, with this result recorded. After S-H55
fired, XD was completed for `lanes` (the one remaining family the rule moves at the development seeds) and stopped for
the others, which are byte-identical at the development seeds. Q0181 stays in `open/` until the orchestrator rules: the
owner's Q0184 (b) asked to ship `D-H8`, and whether this fourth missed bar is accepted too is the owner's call.
Amendment 25's trials (§29) assume `D-H8` on `main`; they wait on that ruling.

### 24.15 Landed under Q0186 (a) (implementation agent, 2026-12-06)

The owner answered Q0186 (a): ship `D-H8`, accepting the fourth missed bar of §24.14, XD `corner` `fo_move_max`
0.1319 → 0.1570 (one scene of 10,000, 7,006,755, two movers converging on routes that round the same lobe corner at
the widened offset; every other scene ≤ 0.1112), together with the three of Q0184 (b) ((vii)a per unit, (vii)b,
(viii) per seed). Those four rows of §24.14's table read **missed, accepted by the owner (Q0184 (b), Q0186 (a))**;
every other bar stands as passed, and S-H55's withholding is lifted for this rule only. B-300 stays open: the two
causes `D-H8` leaves are Amendment 25's trials (§29).

- **Base.** Branch `hz-dh8-land` from `hz-a24-build` `60c83485` (`main` `86cb8d5a` plus Amendment 24's `D-B304′`).
  It differs from §24.14's base `9e9fe2be` in the crates by `D-B303` (Amendment 23, §27.12) and `D-B304′` (§28.12).
- **The patches** `~/scratch/hz-dh8b/patches/0001-*.patch` and `0002-*.patch` (§24.14) applied with `git am`, the
  only conflict being `golden_replay.ron`'s list, taken from the base and re-recorded below; production code and tests
  are the patches' unchanged: `c24e30ff` (the rule, tests 1–13, the restatements of §24.14, battle 40's matrix note),
  `305b48ab` (test 8's N3 and length bound).
- **Re-confirmation, M (`60c83485`) against D (`305b48ab`), development seeds only, one run per arm, nothing tuned,
  no XD or held-out set played** (tools as §24.14, `~/scratch/hz-dh8-land/`; evidence §10.37):

| Measure | M | D | Against §24.14 |
|---|---|---|---|
| Showcase exact touches; eps 0.01 contacts (pressed by a friend); sites A / A′ / B / elsewhere | 94; 186 (118); 80 / 44 / 43 / 19 | 61; 98 (67); 66 / 3 / 10 / 19 | `attr_exact.txt` byte-identical on both arms |
| Lane fight (S-H51) | t296–604, P0 wins, 4 left | t296–616, P0 wins, 3 left | no flip; as §24.14's MD |
| Battle 40 exact touches; eps 0.01 (friend) | 403; 566 (490) | 311; 449 (366) | `attr40.seeds` byte-identical on both arms |
| `Horizon` matrix (1,464 runs): flags; verdicts decisive / stall / set-up / clock | 0; 1,279 / 150 / 10 / 25 | 0; 1,279 / 150 / 10 / 25 | equal |
| Moved battles; misses | —; 6 | battle 40 only; 4 (tanks win s7 and s13) | equal |
| Battle 41 (#4 stands s4/7/16/20); 39a; 31 | all alive; 39a mean 8.04, no wipe; 31 0 time-outs | byte-identical | equal |
| Harness dev 1–1,000 `gap` / `corner` / `lanes`: deadlocks; M1 | 6 / 0 / 4; 2,145 / 965 / 8,218 | 6 / 0 / 4; 2,069 / 918 / 8,037 (`rows.py`: none worse) | the three CSVs byte-identical to §24.14's M and MD |
| `--permute 7` H-3 (`gap`, `lanes`, `corner`) | — | 0 of 3,000 | files byte-identical to §24.14's MD |
| C-0 lowest row | `showcase_canyon` P 54.3 | `showcase_canyon` P 55.3 (every row ≥ 54) | as §24.14 (54.4 → 55.4) |
| Release bench lowest scenario | `showcase_canyon` 53 (creep 65) | `showcase_canyon` 53 (creep 68) | every scenario ≥ 25 |

  Nothing structural appeared that §24.14 did not show: no flag, stall or deadlock rise, the lane fight's winner
  holds, throughput stays above both floors. The base's two rules do not reach any of these measures here (M's
  showcase, battle 40 and harness files equal `9e9fe2be`'s).
- **Goldens** (`4bd15cf8`), recorded once and green on native debug and release and `wasm32-wasip1` debug and release:
  `golden_replay` first differs at checkpoint 1 (ticks 1–50), traced per tick (scratch dump of positions and
  funnel waypoints, D against M): at script tick 5, the attack-move of `blue_infantry` (entities 1–16) and
  `blue_armor` (17–20) to (32, 46), every route rounds (30, 30) wider (entity 1's waypoint 0.5625 from the vertex,
  M 0.425) and positions differ from the same tick; `golden_replay_orders` reproduces the list `WP57` recorded,
  unchanged (`D-B303` and `D-B304′` leave that script as recorded for `WP60`), and its note says so.
- **Tests.** No test needed restating for the interplay with `D-B303` or `D-B304′`: `cargo test -p sim_core -p
  sim_fixtures --release` green (151 test binaries, 2,467 pass, 0 fail, 9 ignored; every pinned checksum
  reproduces); `cargo gate quick` green. The package gate is the verifier's.
- **Records.** `DESIGN.md` B-300 narrowed (open, with these figures); evidence §10.37; Q0186 and Q0181 closed.
  `DESIGN.md` §5 is unchanged (the bench's lowest scenario is 53 on both arms, every scenario ≥ 25).

### 24.16 As run: the storyboard take owed for `D-H8` (`WP58`, S-H51) (implementation agent, 2026-12-07)

§24.15 landed `D-H8` without the take `WP58` asks for, and §29.14 left it owed. Branch `hz-dh8-take` from `main`
`001dd12a`, whose crates and assets equal `4bd15cf8`'s (`D-H8` with `D-B303` and `D-B304′`), so this one take covers
all three rules; `D-H9` and `D-H10` are not on `main` and were not applied (Q0187 open). Evidence §10.40.

- **Take.** `showcase take --take battle` on radv as §10.36 (`with-gpu-lock`, `xvfb-run`, `WGPU_BACKEND=vulkan`,
  `VK_ICD_FILENAMES` radeon, `MESA_VK_WSI_DEBUG=sw`; adapter RX 580, Mesa 25.0.7): complete, 1,233 frames in 194.3 s.
  Scene table equal to §24.14's MD take (`clash` frame 573, tick 299; `march` 993, tick 722; `assault` 1,033,
  tick 880); captions hold; no re-time.
- **Stills.** At M's frames `f419`, `f434`, `f554` (site A) and the base-assault frames 990, 1,060, 1,120 and 1,225,
  every still is pixel-identical to the same frame of §24.14's MD take (`D-H8` alone on `9e9fe2be`): `D-B303` and
  `D-B304′` change nothing the camera shows. Site A looks as §24.14's (vii)c reported: the column rounds the ramp
  corner on the widened route, wall-side bubbles still beside the ramp's side wall along the straight face (B-300's
  remaining cause 1, §29.2). Against §10.36's take (`D-B304′` without `D-H8`) the assault shows three survivors
  (supply 5 / 15) where it showed four, and `assault` starts three frames and 12 ticks later.
- **(x) Lane fight (S-H51):** t296–616, P0 wins, 3 left, as §24.15's D (the showcase probe byte-identical to
  §24.15's); the winner is unchanged, so nothing goes to the owner.
- **Records.** Media in `~/scratch/hz-dh8-take/showcase/` (never committed): `take/battle.mkv` and
  `battle.manifest.ron`; `fr/` (the seven stills); `sheet_battle.png` (990, 1,060, 1,120, 1,225);
  `sheet_dh8_MD_vs_main.png` (site A, §24.14's MD left, this take right); `sheet_battle_a24b_vs_main.png` (§10.36's
  take left, this take right). The take owed since §24.15 is paid.

## 25. Amendment 21 (planning agent, 2026-12-06) — B-295: an Ended Attack Order Takes Its `current_target` With It; Battle 21 Restated; B-303 Registered (`WP59`–`WP60`)

- **Author:** a planning agent for the orchestrator. An implementation agent built B-295's fix as a short note
  (§21.11) and stopped at the orchestrator's scope gate because it moves a battle outcome (battle 21) and both golden
  replays. Charter §6 asks for a full plan for anything that moves battle outcomes or golden replays; this amendment is
  that plan. **Branch:** a package branch from `main` (`8963d8e6` or later). Horizon stays `main`'s movement; nothing
  here is a Horizon rule.
- **Inputs:** §19.1 (the defect found), §21.11–§21.12 (scoped out, restated), §22.9 (common bars), §22.13–§22.15
  (the restated walk-away clause, the rulings on clock ends and restated caps), §23.10 and §24.10 (bar and stop-rule
  forms), §24.13 (the last base figures), `DESIGN.md` §4 B-295 and B-13; the implementation agent's material in
  `~/scratch/b295-logs/` (`RESULTS.md`; `b295-fix-and-tests.patch`, sha256 `c7f1216d05db969c…`;
  `b295-integration-tests-only.patch`, sha256 `391a0ff3a3e47127…`; `sums-*.txt`, `matrix-*.txt`, `b21-base/`,
  `b21-fix/`, `b295_matrix_probe.rs`), its worktree `~/scratch/b295-wt` (branch `b295-stale-target` at `8963d8e6`,
  the patch uncommitted).
- **Evidence** (scratch, never committed; evidence §10.27): `~/scratch/hz-a21/` (`scripts/` = `~/scratch/hz-a20b/
  scripts` with the paths changed; `assets/{H,S,L}` = `main`'s catalog at `8963d8e6` with `pipeline` Horizon, Solver,
  Legacy; `bin/<tool>-{M,F}`; `o/{M,F}/`). Arms: **M** = `8963d8e6` (built in `~/scratch/hz-a21-plan-wt`), **F** = M +
  `b295-fix-and-tests.patch` (built in `~/scratch/hz-a21-fix-wt`, detached, the patch uncommitted). Development seeds
  only: the showcase's own seed, the 24 matrix seeds on F31 under all three pipelines, clashes 1–4 and 7, harness
  development 1–1,000. No held-out set was played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE,
  Amendment 6's sets, 500,001–500,016, HZ-C2's showcase and crowd seeds); XD was not played.
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (2026-11-24, 2026-11-29); F31; the stall
  classifier of §19.9 as registered; the restated walk-away clause of §22.13; every rule kept so far (`D-H7t`,
  `D-H7s′`, `D-H7r′`); `D-H8` is not built (Q0184's default (c)).

### 25.1 The defect, verified

`MotionProposal::end_attack` (`movement/locomotion.rs`) ends an attack order whose target is gone, unavailable
(`!is_entity_available_for_combat`: dead, concealed and undetected, loaded, lost to fog) or against which it has no
pursuit band (no weapon for its plane; `start_pursuit`, the two calls before `pursued_motion`); `MotionProposal::finish` also pops a
player's attack order when its walk to a lost target's last seen point arrives (`last_seen_goal`, explicit attacks
only). Both set `pop_order`, and `commit` pops the
front order, but nothing clears `Entity::current_target`, which `Entity::issue_order` and acquisition's `engage` set to
the attack's target. `abandon_target` (the other ending in movement) sets `clear_target`, and acquisition's
`AbandonAttack` clears it with the order; the two movement endings are the only ones that leave it.

Who reads the stale name (`8963d8e6`), with what effect:

| Reader | Pipeline | What a stale name does |
|---|---|---|
| `engaged_target` → `is_anchored_in_combat` (`locomotion.rs`) → `collision_body.engaged` (`collision.rs`) | `Legacy` | a unit **standing** (velocity zero) on `AttackMove` whose ended target is alive counts as anchored: friends flow round it, it is not pushed |
| `engaged_target` → `in_range_of_live_target` → `SimWorld::engaged`, `attack_band`, `nudge_radial` | `Solver`, `Horizon` | a unit within its weapon band of its live ended target counts as engaged, **walking or not** (the reader checks neither the order nor the velocity): contact shares, the idle-yield test and the ring band treat a walker as a fighter |
| `target_to_remember` (`target_acquisition.rs`) | all | an archetype with `ClosestToPrevious` (the Colossus analogue) records the ended target's position as its previous target for the next tie-break |
| `combat_resolution.rs` (front order not an attack) | all | a weapon that fires outside an attack order (`fires_outside_attack_order`) on a walking attack-mover would take the ended target as its own-initiative target, subject to the strike's own validation |
| `world/snapshot.rs` | presentation | the turret's cooldown aim names the ended target |
| checksum (`checksum/encoding.rs`) | all | the field is hashed, so every world in which an attack ends by movement hashes differently after the fix |

A dead name is harmless in every reader (each filters `is_alive` or `entities.get`); a **live, unavailable** name is
not. §19.1 and §21.11 found the dead case (showcase P0 #9 from tick 341) and the fog case (P0 #10, ticks 340–375);
neither moves the showcase (§25.5). Battle 21 is the concealed case.

### 25.2 The fix (the design)

**`D-B295`.** In `MotionProposal::commit`, when movement pops the front order and that order is
`UnitOrder::AttackTarget`, `current_target` becomes `None` in the same commit. A task order's leg keeps its own path
(the task decides what comes next, no attack is popped). `end_attack` and `finish` are unchanged; the doc of
`end_attack` names the commit. `Entity::current_target` gains its invariant in its rustdoc: it names the target of the
front attack order, or the enemy acquisition tracks for a holding unit or for a weapon that may fire outside an attack
order, or it is `None`; **movement and acquisition** clear it with every attack order they end. The doc must not claim
more than that: a **player's** order that replaces an attack does not clear it today (B-303, §25.10), and the wording
says so ("an order a player gives in its place is B-303").

This is the implementation agent's patch with one change: its rustdoc says the field "never outlives that attack by
more than the phases of the tick", which B-303 contradicts. Everything else in the patch is kept as written (the code,
the doc lines in `target_acquisition.rs` that now call B-295 fixed, the unit and integration tests).

**Candidates weighed.**

1. *Clear only when the popped target equals `current_target`.* Equivalent while the invariant holds (an attack in
   front and a different `current_target` is not a state any writer produces: `issue_order`, `engage` and the pursuit's
   frontier switch write both together); an extra comparison would hide a broken invariant instead of ending it.
   Rejected.
2. *Set `clear_target` in `end_attack`, as `abandon_target` does.* Misses the last-seen walk's arrival, which pops the
   attack through `finish`. Rejected; the pop is the one place both endings pass.
3. *Make the readers ignore `current_target` unless the engagement is `Hold` or `Track`.* Fixes the readers, not the
   state: the checksum, the snapshot and every future reader would still carry a name no order explains, and the
   tie-break and fire-outside-an-order readers mean to read it for tracking units. Rejected.

### 25.3 StarCraft II 5.0.14: an attack-moving Marine whose target burrows

| # | Finding | Source |
|---|---|---|
| E1 | The Marine's weapon `GuassRifle` requires `Visible` and excludes `Hidden` among its target filters | `liberty/WeaponData.xml` 203–206 (`~/scratch/combat_wp3_data/`) |
| E2 | The burrowed Lurker (`LurkerMPBurrowed`) is flagged `Cloaked` and `Buried` | `liberty/UnitData.xml` 759, 767–768 |
| E3 | "A unit can be cloaked, but still visible if detected, otherwise it will not be considered as visible"; "burried units (most of them) are also cloaked" | sc2mapster "Data/Validators/Unit Filters" (mirror `Data__Validators__Unit_Filters.wikitext` 96, 37) |
| E4 | The attack ability acquires only through filters that exclude `Hidden` and `Dead` (`AcquireFilters`), and acquisition is a sub-task of the scan an attack-move runs | `core/AbilData.xml` 115–118; §18.3 D9; §19.1 |

So a Marine without detection cannot keep a burrowed Lurker as its weapon's target (E1–E3): its acquired attack ends,
and the attack-move it interrupted resumes (E4; this project's `engage` and `end_attack`, plan
`2026-11-26-follow-order` D-6). It then **walks on as a scanning walker with no target**: nothing in the data gives an
attack-mover with an unworkable target a stance, an anchor or a hold, and there is no unit state "attacking a target
it cannot see". That is the state `D-B295` leaves; `main` leaves a walker that every pipeline's contact reads as a
fighter anchored on the Lurker. Struck by the unseen Lurker, the Marine's `Acquire` response (§18.3 D4) finds no valid
attacker; what it does then is `main`'s existing behaviour and unchanged here. **Basis flagged** (as §18.3): E3–E4
are the wiki's account of the editor, not engine source; the walker state is inferred from E1–E4, not observed in a
5.0.14 replay.

### 25.4 Battle 21 traced, and its classification

Battle 21 (`21_lurker_vs_6_marines`, 500 ticks): one burrowing Lurker analogue (`burrow_scorpion`, mode `burrowed`,
no order) at (10, 32); six Marine analogues (`pulse_bot`) round (16, 31.4) with `AttackMove(10, 32)`, the Lurker's own
tile. Claim: "Spines kill light infantry that cannot detect the lurker, and it survives"; expectation blue (1, 1), red
(0, 2).

**Trace** (implementation agent's `b21-base/`, `b21-fix/`, seed 22, re-read): the Marines acquire the Lurker at tick 1
while it settles; at tick 36 it completes its burrow (`is_concealed`), the Marines' attacks are ended by movement
(`start_pursuit`: target unavailable). On M, #2–#6 keep `current_target = #1` while their queue is the attack-move
alone, #1 alive, concealed and in their band, so under `Horizon` (and `Solver`) `in_range_of_live_target` reads them
as engaged, and under `Legacy` `is_anchored_in_combat` reads them as anchored while they stand (#2 stands in its
backswing at tick 36 with velocity zero). Under F they are plain walkers. First positional difference: tick 37 on
seed 22 (#2's step (−0.12412, +0.00037) on M against (−0.12590, −0.00038) under F, world units per tick, raw
−533,101,499 / −540,714,375 in x); the column's order of arrival at the Lurker's tile then differs, so which Marines
stand in the spines, when they are struck and where they move afterwards differs too. On both arms the Marines reach
(10, 32), are struck, move off and stand idle where they stop; the run ends either with every Marine dead (decisive)
or with one or two standing beyond the spines' reach, idle, the Lurker concealed (§19.9's verdict *stall* or *set-up*,
§25.5).

**Classification: a correctness fix whose matchup shift is restated (charter §8).** The behaviour that moves is the
defect's (a walker read as a fighter through a name no order explains); F's state is 5.0.14's (§25.3). No Marine
stalls in the charter's sense: the Lurker is never visible to them, so there is no reachable target to engage; the
registered classifier raises no flag on either arm (no armed unit targetless within scan of a **visible** enemy for
25 ticks). The claim holds on all 24 seeds on both arms (Lurker alive, Marines 0 to 2 left). Battle 21's figures are
restated in `matchup_matrix.ron`'s comment with this trace; its expectation does not change.

**The classifier and battle 21.** §19.9's end verdict calls a both-alive end a *stall* when an opposing pair came
within scan after the last death; it does not ask whether the enemy was visible. In battle 21 the surviving Marines
stand within scan of the concealed Lurker by the battle's design, so M already has 11 of 24 battle-21 ends classed
*stall* with no flag. F moves battle 21's verdicts (§25.5): two seeds decisive on M end as *stall* or *set-up* under F
(10, 20) and five the other way. §22.9 (i)'s "no stall end where the base is decisive" is therefore read for battle 21
exactly as registered here, before the build: a battle-21 *stall* end is accepted when its trace shows every
surviving Marine idle, outside the Lurker's weapon reach or with no weapon release by the Lurker in the last 25
ticks, and the Lurker concealed and undetected throughout (no visible enemy within any Marine's scan). Any other
battle's stall end where M is decisive fails the bar. The classifier itself is not changed.

### 25.5 Planning measurement (information; arms M and F, one run each, nothing iterated)

The implementation agent's matrix used the default fixture and 4 seeds; this one is the common bars' matrix (24 seeds,
F31) under all three pipelines, with the showcase and the clashes. Release tools, `~/scratch/hz-a21/`.

| Measure | M (`8963d8e6`) | F (M + the patch) |
|---|---|---|
| Premise: M against `~/scratch/hz-a20b/o/M` (`9b5e8a3d`) | showcase probe, matrix `stall.txt`, clashes, battle 41's stands, `Solver` matrix and the 14 harness files byte-identical (`main` moved by B-298 and the client only) | — |
| Showcase probe, 1,400 ticks | — | **positions, velocities and orders byte-identical**; only the `tgt` column differs (1,706 rows from tick 340: P0 #5–#11 and others name no target where M named a dead or fogged one); `detour.md` identical: no `analyze.py` run, restated clause none over, lane fight t296–604, P0 4 left |
| Matrix (`Horizon`), flags | 0 | 0 |
| — verdicts (decisive / stall / set-up / clock) | 1,276 / 147 / 15 / 26 | 1,279 / 150 / 10 / 25 (battle 21 only) |
| — moved battles; misses | — ; 6 | **battle 21 only** (23 of 24 seeds moved); 6, the same six runs |
| — battle 21: red survivors 0 / 1 / 2 (seeds); mean; mean end tick | 4 / 12 / 8; 1.17; 489.4 | 7 / 11 / 6; 0.96; 470.8 |
| — battle 21 seed of record (3203386110) | t475, red 0 | t439, red 0 |
| — battles 41 (#4 stands s4/7/16/20), 39a, 31 | all six alive (5 / 2 / 3 / 3); no wipe (mean 8.04); 0 time-outs | byte-identical |
| Clashes 1–4, 7 (`cstall.txt`) | 10 clock ends, no flag | byte-identical |
| `Solver` matrix and clashes | 23 misses over all seeds | battle 21 only (24 of 24 rows; outcome on seeds 16, 17, 33); 23 misses; clashes byte-identical |
| `Legacy` matrix and clashes | 25 misses over all seeds | battle 21 only (24 of 24 rows; outcome on seed 12: t403 red 0 → t500 red 1); 25 misses; clashes byte-identical |
| Harness dev 1–1,000 (`Horizon`), 13 families and the mirror | 14 files byte-identical to `~/scratch/hz-a20b/o/M/harness` | **all 14 files byte-identical to M** (`stutter` and `mirror` included) |
| Goldens (implementation agent, masked) | — | per-tick checksum with `current_target` masked identical for all 1,600 ticks of both fixtures; unmasked, `golden_replay` first differs at checkpoint 3 (ticks to 200), `golden_replay_orders` at checkpoint 30 (ticks to 310) |

So the fix moves no unit in any scene except where a **live, unavailable** ended target stands within a walker's
band (battle 21), and there it moves every pipeline, because every pipeline's contact reads `engaged_target`. That is
the expected reach of a state fix, not a Horizon change leaking into `Solver` (as D-A3, §15.1 item 3).

### 25.6 Tests

The implementation agent's tests, kept (red on `8963d8e6`, green with the fix; re-checked by `WP59`):

1. `locomotion.rs` `end_attack_clears_the_ended_target` (red first): `end_attack` + `commit` leaves the attack-move
   in front and `current_target` `None`.
2. `locomotion.rs` `an_ended_attack_on_a_concealed_target_does_not_anchor` (red first): the stale name anchors a
   standing attack-mover (`is_anchored_in_combat`), the cleared one does not.
3. `locomotion.rs` `finishing_a_move_keeps_a_tracked_target` (guard, green on both): a move order's arrival does not
   clear a tracked target.
4. `attack_move_simulation_tests.rs` `an_attack_mover_whose_target_died_resumes_with_no_stale_target` (red first).
5. `attack_move_simulation_tests.rs` `an_attack_mover_whose_target_cloaked_resumes_with_no_stale_target` (red first).

Added by this amendment:

6. **The last-seen walk** (red first): a unit of a plain armed ground archetype (chosen by capability, charter §3.3)
   under its player's attack order (`AttackOrigin::Explicit`) on an enemy that is then lost to fog walks to the last
   seen point (`last_seen_goal`); on arrival `finish` pops the attack, and `current_target` is `None`. (The path tests
   1–5 do not reach; an acquired attack lost to fog is ended by acquisition's `AbandonAttack`, which already clears.)
7. **`Solver` engagement** (red first): test 2's scene with `pipeline: Solver` and the attacker walking inside its
   band of the concealed enemy: `engaged` is true with the stale name and false after the commit (the reader that
   moves battle 21 under `Solver` and `Horizon` does not check velocity).
8. No matrix battle and no showcase figure is asserted by a new test; battle 21's pins (`matchup_matrix.ron`, any
   `horizon_guard_tests` row that names it) are restated with their traces.

### 25.7 Bars (registered now, before any build; development seeds and XD only)

**Arms.** **M** = `main` at the package's base (`8963d8e6` or later; if later, M is re-measured first, S-H58);
**F** = M + `D-B295` as built. One run each, release tools, `~/scratch/hz-a21/scripts` (as `hz-a20b`'s), catalogs
`assets/{H,S,L}` of the base. Held-out sets are forbidden (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016,
HZ-C2's showcase and crowd seeds); XD 7,000,001–7,010,000 only on the built arm.

1. **Showcase** (`detour_probe`, its own seed): §18.6 item 1's **run clause** (`analyze.py`, 8 ticks, 1.0 away: no
   run for any armed unit); Amendment 18's **walk-away clause** as restated in §22.13 (targetless and non-pursuit
   capped steps ≤ body diameter; pursuits out of reach reported); the **lane fight's** winner, survivors, first and
   last tick reported, and a change of winner goes to the owner with the take before any re-time (S-H51). Predicted:
   positions byte-identical to M, only the target column differs (§25.5).
2. **Matrix** (1,464 runs, F31, `Horizon`) and **clashes 1–4 and 7**: no run flagged (§19.9 as registered); no stall
   end where M is decisive, battle 21 read as §25.4 registers; expectation misses not above M's (6) except a
   restatement under §19.9 item 3; every moved battle attributed by a trace to an attack ended by movement whose live
   target stayed named on M (predicted: battle 21 only). Battle 21's claim holds on every seed (Lurker alive) and its
   restated figures are recorded.
3. **Battles 41, 39a, 31:** all six alive on every seed and #4's longest out-of-reach stand ≤ 25 ticks; no Roach wipe;
   0 time-outs (predicted byte-identical).
4. **Harness development 1–1,000**, 13 families and the mirror: every family not worse by `rows.py` (completions,
   give-ups, deadlocks, in range, stuck with room, known answers, M1, M1-hi, `fo_move_max`, `path`, `mean_done_tick`;
   §19.9 item 2); `--permute 7`, H-3 0 of 14,000; XD 7,000,001–7,010,000 on F, all 13 families, the same rows.
   **Predicted byte-identical** in every family, development and XD (§25.5: development measured so); a family that
   is not stops measurement until its scenes are traced (S-H59).
5. **`Solver` and `Legacy`** (S-H7 as amended, the D-A3 reading of §15.1 item 3): the fix is a state fix shared by
   every pipeline, so CS = S does not apply. Instead, on each of `Solver` and `Legacy`: the matrix and clashes run on
   M and F; misses not above M's (`Solver` 23, `Legacy` 25 over all seeds) except a restatement under §19.9 item 3;
   every moved battle traced as in bar 2 (predicted: battle 21 only); no `Solver` or `Legacy` battle moved into a
   time-out or a missed expectation that a trace attributes to a stall (S-H28's form). `Horizon`-only code is
   untouched, so a moved `Solver` or `Legacy` battle that is not battle 21 is traced before the bar is read.
6. **Throughput:** C-0 every row ≥ 54 projected ticks per second; release bench every scenario ≥ 25 (one branch on
   an order already popped; predicted unchanged within noise).
7. **Goldens and pins:** `golden_replay` and `golden_replay_orders` re-recorded once, on the four builds (native
   debug and release, `wasm32-wasip1` debug and release); each fixture's first differing checkpoint traced to the
   unit whose attack movement ended and the tick (the masked per-tick checksum identical over all 1,600 ticks, as
   `~/scratch/b295-logs/sums-*.txt`, is the proof that only the field moved); `CHECKSUM_SCHEMA_VERSION` unchanged (no
   field added); the sandbox checksum (`sim_fixtures` `fixture_tests.rs`) and every pinned `Horizon`/`Solver`
   checksum reproduced or, if one moves, restated with its trace.
8. **Clippy, C3, C8, C10–C14** green; a verifier's package gate green on the final tree.

### 25.8 Stop rules (fixed in advance)

- **S-H58 (premise).** If `WP59` finds that M does not reproduce `~/scratch/hz-a21/o/M` (showcase probe, matrix
  `stall.txt`, `cstall.txt`, `Solver` and `Legacy` matrices, the harness files) on the package's base, or that
  tests 1, 2, 4, 5 are not red on M, the implementer stops and reports.
- **S-H59 (reach).** If F moves any scene other than one whose trace shows an attack ended by movement with its live
  target still named on M (any matrix battle other than battle 21 on any pipeline, a clash, a harness scene, or a
  showcase position), measurement stops until it is traced; a scene the fix moves by another path is reported to the
  orchestrator before any bar is read.
- **S-H60 (behaviour).** If a trace of battle 21 under F shows a Marine standing targetless within scan of a visible
  enemy, or engaging nothing while the Lurker is detected, or any battle fails bars 2–5, the fix is withheld and the
  traces go to the orchestrator. Nothing is tuned: no reader is changed to restore M's figures, no constant moves.
- **S-H51** carries: a lane-fight winner change goes to the owner with the take before any re-time.
- **S-H61 (scope).** A WP that finds it needs B-303's player-order path, a reader change or a Horizon rule to meet a
  bar stops and reports; this package is `D-B295` alone.

### 25.9 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP59` | Records and the build: evidence §10.28; M re-measured on the package's base (S-H58); `D-B295` committed from `b295-fix-and-tests.patch` with §25.2's corrected rustdoc; tests 6 and 7 added (red first on M); arm F on bars 1–6 including `--permute 7`, XD, C-0 and the bench (S-H59, S-H60) | M | this amendment on `main` | per-arm table recorded; fix kept or withheld |
| `WP60` | Goldens once on the four builds with first differing checkpoints traced (bar 7); battle 21 restated in `matchup_matrix.ron` with §25.4's trace and F's figures (expectation unchanged), and any pin that names it; `DESIGN.md` B-295 fixed (with F's figures and the readers of §25.1), B-303 open; a verifier's package gate green (charter §4) | S | `WP59` kept | records on the branch, gate green |

**Order.** No other package of this plan is open; Q0184's default builds nothing. A package that lands first and moves
the matrix, the showcase or the harness makes this one re-measure M (S-H58 against that base). New bugs take numbers
from **B-304**.

### 25.10 B-303 registered; decisions and out of scope

- **B-303 (registered, open).** `Entity::commit_order` replaces the queue on a player's non-queued `Move`, `Follow`
  (move), `Stop`, `AttackMove` or other non-attack order without clearing `current_target` (only `HoldPosition`
  keeps it by design: a holder tracks through it). So after a stutter-step, a retreat or a re-issued attack-move, the
  unit names the attack the player cancelled; a dead name is harmless, a live one in band reads as engaged under
  `Solver` and `Horizon` (`in_range_of_live_target`) until acquisition engages again (an idle or attack-moving unit,
  `Engagement::Seek`, never releases it). Rule `D-H7i` covers only the order's first tick, for `Horizon`. Not measured:
  the matrix gives orders only at spawn, where `current_target` is `None`, so its reach is the harness's `stutter` and
  `mirror` families and the showcase's scripted orders. A single-cause fix for a short note in its own package after
  this one, so that its movement changes are not confounded with `D-B295`'s.
- **Decided (agent's call, charter §8):** `D-B295` is a state fix on every pipeline, judged on `Solver` and `Legacy`
  by bar 5 rather than CS = S; battle 21's shift is restated, not treated as a bug (§25.4); the classifier's battle-21
  reading is registered in §25.4 before the build, not changed.
- **Out of scope:** what an idle Marine does when struck by an attacker it cannot see (the move-off of §25.4 is
  `main`'s and unchanged); detection, the Lurker's reach and its spines' line; B-300 and Q0184.

### 25.11 Orchestrator acceptance (orchestrator, 2026-12-06)

The battle-21 reading of §25.4 is accepted before any build: a stall end there passes only under §25.4's trace
conditions (surviving Marines idle, outside the Lurker's reach or no Lurker shot in the last 25 ticks, the Lurker
concealed throughout). A Marine with no detector cannot target a concealed Lurker (5.0.14 `GuassRifle` requires
`Visible`), so it has no reachable target to engage, and charter §8's stall test does not apply to it. Every other
bar of §25.7 and every stop rule of §25.8 stand as written.

### 25.12 As run: `WP59` (records, S-H58, the build, bars 1–6) and `WP60` (goldens and pins) (implementation agent, 2026-12-06)

Branch `hz-a21-build` from `main` `dfc65dfa` (crates identical to `8963d8e6`). Evidence §10.28. Development seeds
only (the showcase's own seed, the 24 matrix seeds on F31 under all three pipelines, clashes 1–4 and 7, harness
development 1–1,000 with `--permute 7`), XD 7,000,001–7,010,000 on F only; no held-out set was played, traced,
replayed or read. Nothing was tuned.

- **S-H58 not fired.** M rebuilt from `dfc65dfa` reproduces `~/scratch/hz-a21/o/M` byte for byte (showcase probe,
  `stall.txt`, `cstall.txt`, battle 41's stands, `Solver` and `Legacy` matrices and clashes, the 14 harness files);
  tests 1, 2, 4, 5 (and the new 6, 7) are red with the clearing line disabled, green with it; test 3 is green on both.
- **The build.** `D-B295` committed from `b295-fix-and-tests.patch` (sha256 `c7f1216d05db969c…`) with §25.2's
  narrowed rustdoc on `Entity::current_target` ("clear it with every attack order they end. An order a player gives
  in its place does not clear it yet: that is B-303."). Test 6 is `weapon_validation_tests.rs`
  `an_attack_ended_at_the_last_seen_point_names_no_target` (the arena's shooter, a shipped archetype chosen by
  capability with its reach widened, on all three pipelines). Test 7 is `locomotion.rs`
  `an_ended_attack_on_a_concealed_target_does_not_engage_a_walker_under_the_solver`; written first with test 2's
  geometry (3 world units apart), it failed at its first assertion (the stale name engages), which does not depend on
  the fix: the lowest-id armed ground archetype's band does not reach 3, so the walker is now placed midway through its band of the enemy (from `pursuit_band`) before the commit.

| Bar | M (`dfc65dfa`) | F (M + `D-B295`) | Verdict |
|---|---|---|---|
| 1 showcase: positions, velocities, orders; run and walk-away clauses; lane fight | — ; none; t296–604, P0 4 left | byte-identical (only `tgt`, 1,706 rows from tick 340); none; t296–604, P0 4 left | pass |
| 2 `Horizon` matrix flags; verdicts (decisive / stall / set-up / clock) | 0; 1,276 / 147 / 15 / 26 | 0; 1,279 / 150 / 10 / 25 | pass |
| — moved battles; misses | — ; 6 | battle 21 only (23 of 24 seeds); 6, the same runs | pass |
| — battle 21: red survivors 0 / 1 / 2 (seeds); mean; mean end | 4 / 12 / 8; 1.17; 489.4 | 7 / 11 / 6; 0.96; 470.8; Lurker alive on every seed | pass (restated) |
| — stall ends where M is decisive | — | battle 21 seeds 10 (*set-up*) and 20 (*stall*), both meeting §25.4's conditions (survivors idle, no release in the last 25 ticks, Lurker concealed and untargetable throughout) | pass (§25.4, §25.11) |
| — clashes 1–4, 7 | 10 clock ends, no flag | byte-identical | pass |
| 3 battles 41 (#4 stands), 39a, 31 | all six alive (5 / 2 / 3 / 3); no wipe; 0 time-outs | byte-identical | pass |
| 4 harness dev 1–1,000, 14 files | — | byte-identical; no family worse | pass |
| — `--permute 7`, H-3 | — | 0 of 14,000 | pass |
| — XD 7,000,001–7,010,000 (F only) | — | all 13 files byte-identical to `hz-a18b/o/KSR/xd` (development harness identical to M); no family worse | pass |
| 5 `Solver`: moved battles; misses | 23 | battle 21 only (24 rows; outcomes on 16, 17, 33); 23, none new; clashes byte-identical | pass |
| 5 `Legacy`: moved battles; misses | 25 | battle 21 only (24 rows; outcome on 12, t403 red 0 → t500 red 1); 25, none new; clashes byte-identical | pass |
| 6 C-0, lowest row (`showcase_canyon, 400`) | 54.4 | 54.4 (every row within 0.05 % of M) | pass |
| 6 release bench, lowest scenario | `showcase_canyon` 400 at 51 | every scenario ≥ 25; `showcase_canyon` 400 at 48 (load average about 60; C-0 unchanged) | pass |
| 7 goldens; masked per-tick checksums | — | re-recorded once, green on the four builds; identical over 1,600 ticks | pass |
| 7 pins | — | sandbox and every other pinned checksum reproduce; battle 21 restated in `matchup_matrix.ron` and `horizon_guard_tests.rs` (time-outs where `Solver` resolves: ten seeds → 3, 6, 14, 33) | pass |

**S-H59, S-H60, S-H61 not fired; the fix is kept.** The first differing golden checkpoints are traced to attacks
ended by movement on dead targets (`golden_replay`: checkpoint index 3, tick 175, `red_psi` 24–31 on entity 15, dead
at 174; `golden_replay_orders`: checkpoint index 30, tick 305, `blue_column` 1 on entity 44, dead at 304). `DESIGN.md`
B-295 is fixed with F's figures and §25.1's readers; B-303 stays open for its own package.

## 26. Amendment 22 (planning agent, 2026-12-06) — B-293 Not Reproduced at Its Corner; Its Shape Found at P1's Base: B-304, an Attack-Mover Boxed by Attacking Friends Swaps the Edges of the Half-Plane; Rule `D-B304`, the Committed Side Waits (`WP61`–`WP62`)

- **Author:** a planning agent for the orchestrator (charter §6, full plan level: the rule moves showcase positions
  and may move matrix battles and the goldens). **Base:** `origin/main` `d4eafcc4`. **Branch:** `b293-plan`.
- **Asked:** reproduce B-293 (`DESIGN.md` §4; §18.8, §21.11) on current `main`; if it still happens, find the
  mechanism and plan its fix.
- **Evidence** (scratch, never committed; evidence §10.29): `~/scratch/b293-plan/` — `scripts/detour_probe.rs`
  (`~/scratch/hz-a21/scripts/detour_probe.rs` unchanged), `scripts/rock.py` (per-tick funnel-waypoint alternation
  A, B, A, B and step reversals), `scripts/rock2.py` (rocking windows: 30 ticks with walked ≥ 0.8 and net ≤ 0.3),
  `scripts/chase.py` (over the chase trace: `next` alternation and runs of ≥ 5 steps more than 90° off `next`),
  `proto.diff` (sha256 `4dd9a50ae71bce16…`: the chase trace `DBGC`/`DBGS`/`DBGR`, the walk trace `DBGW`, the
  `horizon_step` trace `DBGH` behind `HZDBG=<id>`, prototype P behind `HZP`, prototype Q behind `HZQ`; every switch
  off is byte-identical to `main`), the probes `probe-main.txt` (M), `probe-dbg*.{txt,err}` (M, instrumented,
  positions byte-identical to M), `probe-P.txt`, `probe-Q.txt`, `probe-QP.txt`. The B-293 trace of record is
  `~/scratch/detour/h5816{,_dbg}.{txt,err}` (§18). Development seeds only: the showcase's own seed, one run per arm.
  No held-out set was played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016,
  HZ-C2's showcase and crowd seeds); XD was not played; no matrix, clash or harness family was run.
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (2026-11-24, 2026-11-29: allies nudge an
  attacker only within its weapon band, Hold Position never moves, enemies never push); Q0180 (b) (a chasing unit's
  flank walk round its own firing line is normal); F31; the stall classifier of §19.9; the restated walk-away clause
  of §22.13; every rule kept so far (`D-H7t`, `D-H7s′`, `D-H7r′`); `D-H8` is not built (Q0184's default (c));
  Amendment 21 (`D-B295`, `WP59`–`WP60`) is independent of this one.

### 26.1 B-293 at its corner: not reproduced

At `5816e99d` P1 pulse bot #23, chasing #13 (`AttackTarget`, straight line impassable), stood at the plateau's
north-west corner and, in ticks 404–414 and 425–435, swapped its step goal between the route's corner waypoint
(25.74, 35.33), which `horizon_step` turned 108°–113° away from (`DBGH`, `h5816_dbg.err`), and the point (28.41, 37.34)
it walked to after the route was dropped; `rock2.py` finds the rocking there (ticks 390–441: 2.98 walked for a net of
0.03–0.06 in 30 ticks).

On `d4eafcc4` (M) #23 never stands at that corner. It is recruited at tick 306, walks south-west along the plateau
edge and at tick 347 reaches (25.91, 38.82), from which #13 (23.94, 33.30) is 5.86 away (reach 5.875) and the straight
line is passable; it stops there and fires from tick 350 to 444 (78 backswing, 9 cooldown, 7 windup ticks of 101).
Over the lane fight (ticks 296–604, P0 4 left) its away-projection is 0.04, a pursuit (`detour18.py`; M at
`914f4072`: 1.00). The figures equal evidence §10.23's K+S′+R′ arm, so the change came with `D-H7s′` and `D-H7r′`
(Amendment 18, `WP48`–`WP49`), which moved #23's first target and route; no rule addressed the mechanism.

The scans of M over ticks 290–1,400 find **no per-tick alternation** of a funnel waypoint or of a chase's aim
(`rock.py`, `chase.py`: zero A, B, A, B ticks for every unit). The chase's step away from a route's corner
waypoint still occurs, shorter, in pursuits out of reach: P0 #11 in ticks 349–353 (route corner (25.58, 35.08), 0.40)
and P1 #21 in ticks 366–377 (0.26), each followed by a flank walk (B-294's family; reported, not barred, under §22.13
and Q0180 (b)). **B-293 is restated as not reproduced** (§26.9); the mechanism was not removed, and its showing in a
walk is B-304.

### 26.2 What the scan found instead: two attack-movers rock at P1's base (B-304)

`rock2.py` on M flags P0 pulse bots **#8** in ticks 946–1,345 and **#6** in ticks 946–1,030, both on `AttackMove` to
(52.5, 52.5) during the assault on P1's base, inside the storyboard take's contact-sheet frames 990–1,225
(evidence §10.19).

| Unit | Ticks | Walked / net (946–1,335) | Box | Outcome |
|---|---|---|---|---|
| #8 | 946–1,335 | **32.74 / 0.43** | 0.89 × 2.37 | never fires; its order is given up at tick 1,335 (stall, `STALL_ABANDON_TICKS`) |
| #6 | 946–1,040 | 8.62 / 1.25 | 0.87 × 2.39 | fires on #14 from tick 1,043 |

Three friends attack P1's structure #14 (centre (55.5, 55.5), reach 8.125) from (48.32, 51.90) (#4), (47.97, 52.60)
(#9) and (47.69, 53.42) (#6 once placed). They stand within their weapon bands, so by the owner's rules they are not
nudged; the gaps between them (0.78 and 0.87 between centres) are narrower than a body (0.75 plus the clearance
margin); south of #4, the terrain block at x 48.5–51.0, y ≤ 51.0 leaves a pocket a disc cannot pass. #8 has no way
forward and the right behaviour is to wait behind them (§19.4: "the walker is boxed by allies and waits, which is what
StarCraft II's units do behind a solid rank"). It rocks instead, in two nested cycles (`DBGW`, `DBGH id=8`):

1. **The edge swap (3 ticks, about 0.2).** Under the half-plane limit of `D-H7s′` (`firing_line_wrap`, max turn
   16,907 ≈ 92.87°) the free arc is [108°, 297°): the friends close the whole forward half. Its two edges lie about
   90° either side of the step goal (the point `aim_past_parked_body` sets round #4, which moves with the unit, so the
   desired bearing turns 52° → 16° in four steps). #8 slides along the counter-clockwise edge (113°–111°, `side_pref`
   rising to +986) until that edge is 94° off the bearing, **beyond the cap**; it is then no candidate at all, the
   hysteresis (30° at full commitment) has nothing to hold, and the clockwise edge (290°, 86° off) wins. The step is
   a reversal, `apply_heading_continuity` stops it (zero step), but `side_pref` is already −19; the next tick, with no
   heading, the unit steps clockwise, the bearing turns back, the clockwise edge leaves the cap, and so on: ticks
   1,098–1,110 show the side +725 → +986, −19 → −772, +126 → +799, −112 → −796.
2. **The goal swap (about 50 ticks, about 1.4).** The edge swap gains nothing, so `check_progress` drops the route
   every `STALL_REPATH_TICKS` (25). The new search from the north end is the straight leg (route = [goal]); the
   desired bearing is 3° and only the clockwise edge (294°, −68°) is within the cap, so the unit slides south-south-east
   1.3 along #4 into the pocket (ticks 1,111–1,123, the walls' count rising from 2 to 5). There the straight leg
   crosses the block, the next search returns the corner route (48.83, 51.39), and #4 is parked on that corner:
   `aim_past_parked_body` aims round it on the outside, 127° off the order's goal, and the unit walks back
   north-west (ticks 1,124–1,136) into cycle 1.

This is B-293's shape — a unit at a corner whose step goal swaps between a route's corner and the direct goal, and
whose steps are turned away from both — in a targetless walk instead of a chase, three times longer and twice as large.
It is registered as **B-304**.

### 26.3 Which cause, and why one

Cycle 2 needs cycle 1: a unit that waited in cycle 1 makes no progress either, but once its side is held a dropped
route does not move it (the direct phase's only admissible edge is the clockwise one, on the side it does not hold;
§26.4). Cycle 1 alone has a single cause: the half-plane cap removes the committed edge from the candidates, so the
side hysteresis that exists to stop exactly this swap (`HORIZON_SIDE_HYST_WEIGHT`) is bypassed. Candidates weighed:

1. *Hold the committed side under the cap: wait while the committed edge is open but beyond the half-plane.*
   **Taken** (`D-B304`). It is the fallback `D-H7s` already prescribes for a walker the allies box in, applied to the
   case its derivation did not foresee (the edge moves out of the cap because the aim point moves with the unit).
2. *Keep `side_pref` on the continuity stop.* Not enough: the next tick the committed edge is still beyond the cap and
   the opposite edge is the only candidate (prototype reasoning from the `DBGH` trace, ticks 1,102–1,103).
3. *Count the boxed walk as queued (`D-H7g` for walks: `friend_unyielding_ahead` instead of `friend_holds_ahead`).*
   Prototype Q, one run: **no effect** (`probe-Q.txt` is byte-identical to M for #6 and #8; the attacking friends
   read as yielding to the walker under `Horizon`). Not taken; a stall that ends a boxed walk's order after 10 s is
   `main`'s behaviour and unchanged here.
4. *Change the parked-body aim or route a walk round its allies.* The aim's sense rule (plan
   `2026-11-19-parked-body-aim`) is right for a parked body with a free outside; §19.4 item 2 already rejected
   routing round allies (StarCraft II's pathfinder sees terrain and structures, not units). Not taken.

### 26.4 Rule `D-B304` (Horizon only): under the half-plane, the committed side waits

In `horizon_step`, when the half-plane limit applies (`firing_line_wrap`: the scope and attribution of `D-H7s′`,
unchanged) and the walker's side is **committed**, |`side_pref`| ≥ `HORIZON_SIDE_MAX / 2` (512), and the admissible
bearing `closest_angle_with_margin` chose lies on the **other** side of the desired bearing (the sign of
`desired.diff(chosen)` opposite to `side_pref`'s), and the free arcs hold a bearing on the committed side within
`HORIZON_MAX_TURN` of the desired bearing (with the same clearance margin), then the step is **zero** and `side_pref`
is returned **unchanged** (neither decayed nor moved). Everything else is unchanged: an uncommitted walker takes the
nearest admissible edge as today; a committed walker whose own edge is within the cap takes it; a committed walker
whose own side is closed within `HORIZON_MAX_TURN` (a wall, a hard shadow) turns to the other side as today; pursuits,
moves and walks outside `D-H7s′`'s scope are untouched; `Solver` is untouched.

- **Why 512, and why it is not tuned.** `update_side_pref` moves the preference halfway to ±1,024 on every turn past
  its dead zone, so 512 is what one turn from neutral gives: a walker is committed once it has turned that way at
  least once since its preference last decayed. It is `HORIZON_SIDE_MAX / 2`, an existing constant, halved by the
  update rule's own midpoint.
- **What it forbids.** The edge swap of §26.2 cycle 1, and with it cycle 2's slide into the pocket on the side not
  held. **What it allows.** The slide along a line to its end on the committed side (`D-H7s′`'s purpose), the wide
  wall-rounding turn when hard shadows close the half-plane (`D-H7s′`'s exception), and the turn to the other side when
  the committed side is shut.
- **How long a wait lasts.** Until a friend moves and the committed edge returns within the cap, or until the stall
  rule gives the order up (`STALL_ABANDON_TICKS`, 250, `main`'s, as #8 on M at tick 1,335). The wait is a non-progress
  tick like any other; no reader of `queued` changes (candidate 3).
- **Mechanics.** One more `closest_angle_with_margin` call (or a one-sided variant) on the arcs already built, only in
  scope and only when the chosen bearing opposes a committed side; integer only; no allocation; no new state, so
  `CHECKSUM_SCHEMA_VERSION` is unchanged. A `// PERFORMANCE RATIONALE:` block is not needed unless the variant
  diverges from the idiomatic form.

### 26.5 StarCraft II basis

The 5.0.14 data carry no field for local avoidance's lateral side (`CUnit` `Mover`, `Collide`, `Separation*`; the
movement survey SC-2 of plan `2026-11-09-sc2-pathfinding` describes a unit steering for "the gap closest to the centre
of its path"). The behaviour standard is the one `D-H7s` cites: behind a solid rank of its own side a unit waits; it
does not oscillate laterally. Units that are attacking hold their place and allies do not push them beyond their weapon
band (the owner's rule of 2026-11-29). The local wiki mirror was not needed.

### 26.6 Planning measurement (information; one run per arm, nothing iterated)

Arm **M** = `d4eafcc4`; arm **P** = M + prototype P (`proto.diff`, `HZP=1`: §26.4 as written, with the committed side
tested by `closest_angle_with_margin` at `HORIZON_MAX_TURN` and `side_pref`); **Q** and **QP** as §26.3 item 3.
Showcase only, 1,400 ticks.

| Measure | M | P |
|---|---|---|
| First differing row | — | tick 987 (#6); every row before it byte-identical, so the lane fight (296–604, P0 4 left) and its `detour18.py` table are M's |
| `D-B304` waits | — | #6, ticks 986–989 (4 ticks); no other unit, no other tick |
| `rock2.py` runs after tick 900 | #6 946–1,030; #8 946–1,345 | #6 946–1,007; #8 947–985 (one entry into the pocket each) |
| #8, ticks 946–1,335 | walked 32.74, net 0.43; never fires; order given up at 1,335 | walked 6.71; fires on #14 from tick 1,013 |
| #6, ticks 946–1,335 | walked 8.62; fires from 1,043 | walked 4.41; stands at (47.58, 51.93) from tick 1,004; order given up at 1,264 |

Four units, three firing places: under P the fourth stands behind the others; under M it rocks for 390 ticks. The
first entry into the pocket (cycle 2's slide before any side is committed) remains. QP is byte-identical to P.

### 26.7 Tests (written in `WP61`; red on M where marked)

1. `horizon.rs` (**red** on M): a walker in `D-H7s′`'s scope with three allied attackers whose shadows leave the free
   arc [108°, 297°), `side_pref` +986, step goal at bearing 16.5°: the step is zero and the returned `side_pref` is
   +986 (M: a clockwise step and −19).
2. Guard (green on both): the same with `side_pref` 0 takes the nearer admissible edge.
3. Guard: the same with the step goal at 31° (the committed edge within the cap) steps counter-clockwise.
4. Guard: the committed side closed by a wall within `HORIZON_MAX_TURN`: the walker turns to the other side.
5. Guard: no allied shadow (hard shadows only): `HORIZON_MAX_TURN` applies and the rule does not fire.
6. Integration (`crates/sim_core/tests/`, catalog archetypes chosen by capability, charter §3.3) (**red** on M if the
   distilled scene reproduces): four armed walkers attack-move at a structure whose approach three of them fill
   beside a terrain block, as §26.2; over 200 ticks after the third starts firing, the fourth's walked distance is at
   most twice its net displacement plus one body diameter. If the distilled scene does not reproduce the rocking on
   M, `WP61` records that and keeps test 6 as a guard (no showcase figure is asserted by a test).

### 26.8 Bars (registered now, before any build; development seeds and XD only)

**Arms.** **M** = `main` at the package's base (re-measured first if later than `d4eafcc4`, S-H62); **B** = M +
`D-B304` as built. Release tools, `~/scratch/hz-a21/scripts` and `~/scratch/b293-plan/scripts`. Held-out sets are
forbidden; XD 7,000,001–7,010,000 only on the built arm.

1. **Showcase:** (a) B-304: no armed unit has `rock2.py` windows (30 ticks, walked ≥ 0.8, net ≤ 0.3) covering more
   than 100 ticks in all after tick 900, and no unit walks more than 10 in ticks 946–1,335 for a net under 2 (M: #8
   32.74 for 0.43); (b) §18.6 item 1's run clause and §22.13's walk-away clause as for Amendment 21; (c) the lane
   fight's winner, survivors and ticks reported, a change of winner going to the owner with the take before any re-time
   (S-H51); predicted: rows byte-identical to M before tick 986.
2. **Matrix** (1,464 runs, F31, `Horizon`) and **clashes 1–4 and 7:** no run flagged (§19.9); no stall end where M is
   decisive; expectation misses not above M's except a restatement under §19.9 item 3; every moved battle attributed by
   a trace to a `D-B304` wait (S-H63).
3. **Battles 41, 39a, 31:** all six alive on every seed and #4's longest out-of-reach stand ≤ 25 ticks; no Roach wipe;
   0 time-outs.
4. **Harness development 1–1,000**, 13 families and the mirror: every family not worse by `rows.py` (§19.9 item 2);
   `--permute 7` H-3 0 of 14,000; XD on B, all 13 families, the same rows.
5. **`Solver`:** CS = S, byte-identical matrix, clashes and harness (the rule is `Horizon` only).
6. **Throughput:** C-0 every row ≥ 54 projected ticks per second; release bench every scenario ≥ 25.
7. **Goldens and pins:** re-recorded once on the four builds with each fixture's first differing checkpoint traced to a
   `D-B304` wait; `CHECKSUM_SCHEMA_VERSION` unchanged; every pinned checksum reproduced or restated with its trace.
8. **Clippy, C3, C8, C10–C14** green; a verifier's package gate green on the final tree.

### 26.9 Stop rules (fixed in advance)

- **S-H62 (premise).** If M at the package's base does not reproduce §26.2's #8 figures (32.74 / 0.43, order given up
  at 1,335) and §26.1's #23 figures, or test 1 is not red on M, the implementer stops and reports.
- **S-H63 (reach and behaviour).** A moved matrix battle, clash or harness scene whose trace shows no `D-B304` wait
  stops measurement until traced. A trace that shows a walker waiting on its committed side while the other side
  leads to its goal and its own side stays shut by allies for more than 50 ticks, or a new stall flag, or a failed bar
  2–5, withholds the rule; the traces go to the orchestrator. Nothing is tuned: the threshold stays
  `HORIZON_SIDE_MAX / 2`, no constant moves.
- **S-H51** carries (a lane-fight winner change goes to the owner with the take before any re-time).
- **S-H64 (scope).** A WP that finds it needs a `queued` reader, a route or aim change, or the pocket's entry (§26.6's
  remaining first cycle) to meet a bar stops and reports; this package is `D-B304` alone.

### 26.10 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP61` | Records and the build: evidence §10.29 extended; M re-measured on the package's base (S-H62); tests 1–6 (red first where marked); `D-B304` with its rustdoc (naming §26.4 and the 512 derivation); arm B on bars 1–6 including `--permute 7`, XD, C-0 and the bench (S-H63) | M | this amendment on `main`; after Amendment 21's package if that lands first (re-measure M) | per-arm table recorded; rule kept or withheld |
| `WP62` | Goldens once on the four builds with first differing checkpoints traced (bar 7); any battle restated with its trace; `DESIGN.md` B-304 fixed (or open with figures) and B-293 as §26.11; the storyboard take on radv if the base assault's frames (990–1,225) moved (S-H51); a verifier's package gate green | S | `WP61` kept | records on the branch, gate green |

New bugs take numbers from **B-305**.

### 26.11 Records, decisions and out of scope

- **`DESIGN.md` §4 (this branch).** B-293 restated as **not reproduced** on `d4eafcc4` (§26.1), its family carried
  by B-304 and B-294; **B-304** registered open.
- **Decided (agent's call, charter §8):** B-293 is not reopened at a new site; the base assault's rocking is a new
  bug because its order kind, mechanism (the half-plane's edge swap) and fix differ; one rule, the smallest that
  removes the long cycle; the first entry into the pocket (one in-and-out of about 1.4 per unit, §26.6) is left, since
  removing it needs a route or aim rule (§26.3 item 4).
- **Out of scope:** the pursuit's step away from its route corner (§26.1, B-294's family, Q0180 (b)); why a boxed
  attack-mover's order is given up after 10 s instead of kept (`main`'s stall rule, B-13's neighbourhood); B-295 and
  B-303 (Amendment 21); B-300 and Q0184.
- **For the owner:** nothing. The rule restores a behaviour `D-H7s` already prescribes; a lane-fight winner change
  would go to the owner under S-H51.

### 26.12 As run: `WP61` (S-H62, the build, bars 1–3 and 7) — `D-B304` withheld under S-H63 (implementation agent, 2026-12-06)

Branch `hz-a22-build` from `main` `b5332950` (Amendment 21's `D-B295` included). Evidence §10.31. Development seeds
only (the showcase's own seed, the 24 matrix seeds on F31, clashes 1–4 and 7); XD was not played; no held-out set
was played, traced, replayed or read. Nothing was tuned: the rule was built as §26.4 states, the threshold
`HORIZON_SIDE_MAX / 2`, no constant moved.

- **S-H62 not fired.** M at `b5332950` reproduces §26.2 exactly: the showcase's positions, velocities and orders are
  byte-identical to the planner's M (`probe-main.txt`, `d4eafcc4`); `rock2.py` gives the same windows (#6 946–1,030,
  #8 946–1,345); #8 walks 32.74 for a net of 0.43 in ticks 946–1,335 (walked counted from the step into tick 946),
  box 0.89 × 2.37, order given up at tick 1,335; #6 8.62 for 1.25. #23 stands at (25.905, 38.824) from tick 349 and
  fires on #13. Test 1 is red on M (a clockwise step (0.036, −0.098)); test 6 is red on M (the fourth walker walks
  16.69 for a net of 0.23 in the 200 ticks after the third fires: the distilled scene reproduces B-304).
- **The build** (commit `c43cd9df`, reverted): `committed_side_waits` in `horizon.rs`, called under
  `firing_line_wrap` after the search; the committed side tested by a one-sided variant,
  `FreeArcList::holds_bearing_on_side` (the search's own margin-inset arc ends, sign and `HORIZON_MAX_TURN`;
  the literal §26.4 condition, where prototype P used `closest_angle_with_margin` with `side_pref`); the constant
  `HORIZON_SIDE_COMMITTED = HORIZON_SIDE_MAX / 2`; tests 1–5 in `horizon.rs` (test 4's wall: cells x ≤ 45 and,
  north of y = 53, x ≤ 46, free arc about [228°, 293°)), test 6 in `crates/sim_core/tests/boxed_attack_mover_tests.rs`
  (the showcase's tick-946 scene with the four mineral cells as blocked cells, archetypes chosen by capability), a
  unit test of the one-sided search. All green with the rule; clippy clean. Patches kept in scratch
  (`~/scratch/hz-a22b/patches/`).

| Bar | M (`b5332950`) | B (M + `D-B304`) | Verdict |
|---|---|---|---|
| 1a showcase `rock2.py` after tick 900; walks > 10 for net < 2 in 946–1,335 | #6 946–1,030, #8 946–1,345; #8 32.74 / 0.43 | #6 946–978, #8 947–985 (one pocket entry each); #8 4.78 / 1.01, #6 4.46 / 1.29 | pass |
| 1a who fires | #6 from 1,043; #8 never (order given up 1,335) | #6 from 998 at (47.71, 53.45); #8 waits (ticks 1,000–1,243), order given up 1,244 | — |
| 1b run clause; walk-away clause | none; none | `detour.md` identical; none; none | pass |
| 1c lane fight | t296–604, P0 4 left | positions byte-identical before tick 985 (first differing row #6, tick 985; first `side` change #8, tick 953): t296–604, P0 4 left | pass (S-H51 not reached) |
| 2 `Horizon` matrix flags; verdicts (decisive / stall / set-up / clock) | 0; 1,279 / 150 / 10 / 25 | 0; 1,279 / 151 / 9 / 25 (battle 35 seed 22 set-up → stall; both-alive on both arms) | pass |
| 2 misses; moved battles | 6 | 6, the same runs; 8 battles moved (26, 28, 29, 30, 31, 34, 35, 39a; 58 runs), every moved run with `D-B304` waits (769 in all); battle 31 winners on seeds 6, 10, 18 (13 / 11 blue / red, was 10 / 14; no expectation) | pass |
| 2 clashes 1–4, 7 | 10 clock ends | pulse_bot clashes moved (5 seeds, 71–131 waits each), clock ends, no flag; razor_mantis identical | pass |
| 3 battles 41, 39a, 31 | 41 all six alive; 39a no wipe, mean 8.04; 0 time-outs | 41 byte-identical (#4's stands identical); 39a mean 8.04, no wipe; 0 time-outs | pass |
| **S-H63 behaviour** | — | **fired:** battle 39a seed 3,203,386,110 roach #6 waits 97 consecutive ticks (94–190) on its committed side shut by its firing allies; on M it walks round the rank's south end (flanking, ticks 104–144) and engages at tick 152; under B it stands idle at (49.66, 46.62) and first engages at tick 257. Seed 21: #6 waits 85 ticks (106–190), engages at 257 (M 162). Seeds 10, 13, 8: 75, 71, 66 consecutive ticks (engaging earlier than M on those) | **withheld** |
| 7 goldens (built arm, then reverted) | — | `golden_replay` first differs at checkpoint 4 (ticks 151–200): at tick 163 `blue_armor` entity 18 waits under `D-B304` and neighbour 17 steps differently that tick; `golden_replay_orders` unchanged; re-recorded and green on the four builds; `cargo test -p sim_core -p sim_fixtures --release` green (every pin reproduces) | moot |
| 4–6 harness, `--permute 7`, XD, `Solver`, C-0, bench | M's development harness measured | not measured: measurement stopped when S-H63 fired | — |

**S-H63 fired; `D-B304` is withheld and reverted** (commit `0a9e4707`; the branch's crates equal `main`'s). §26.4's
premise holds where it was traced (the showcase's #8 has no way forward, its other side is a dead-end pocket), but
the rule does not tell that case from the commoner one in battle 39a, where the other side is the way round a firing
rank to the target: a committed walker whose own edge leaves the half-plane waits there for up to 97 ticks instead of
taking the flank walk round its line that Q0180 (b) calls normal. Nothing was tuned or iterated; no second variant was
tried (S-H64: separating the two cases needs a route or reachability reading, outside this package). **B-304 stays
open** with M's figures; B-293 stays restated as not reproduced (§26.1). S-H51 was not reached and nothing goes to
the owner. For the orchestrator: whether a successor rule should wait only when the other side's edge leads into
terrain that closes within a body (the pocket), or B-304 should wait for slot reservation (Q0180 (b)'s follow-up).

## 27. Amendment 23 (planning agent, 2026-12-06) — B-303: a Player's Order That Replaces an Attack Takes Its `current_target` With It; Rule `D-B303`, the Sibling of `D-B295`; the `stutter` Family Moves (`WP63`–`WP64`)

- **Author:** a planning agent for the orchestrator (charter §6, full plan level: a state fix that moves every
  `Horizon` `stutter` scene of the harness and a hangar test's scene; §25.10 had proposed a short note, but the reach
  measured here is a family of the harness). **Base:** `origin/main` `b5332950` (Amendment 21's package, `D-B295`, merged;
  its crates are those of `hz-a21-build` `50867cbe`, on which the arms were built).
  **Branch:** `b303-plan`. Horizon stays `main`'s movement; nothing here is a Horizon rule.
- **Inputs:** §25 (B-295's plan, `D-B295`) with §25.10 (B-303 registered) and §25.12 (as run), evidence §10.27–§10.28;
  §14.3 (`D-H7i`, mechanism M5); §22.9 (common bars), §19.9 (classifier, item 2's `rows.py`), §26.8–§26.9 (bar and
  stop-rule forms); `DESIGN.md` §4 B-303.
- **Evidence** (scratch, never committed; evidence §10.30): `~/scratch/b303-plan/` (`scripts/` =
  `~/scratch/hz-a21b/scripts` with the paths changed; `assets/` = `hz-a21b`'s `{H,S,L}`, identical to the base's
  catalog; `bin/<tool>-{M,P}`; `o/{M,P}/`; `logs/`; `d-b303-proto.patch`). Arms: **M** = `hz-a21-build` `50867cbe`
  (crates identical to `main` `b5332950`: `main` with `D-B295`), built in the detached scratch worktree `~/scratch/b303-proto-wt`; **P** = M +
  `d-b303-proto.patch` (§27.2's rule, uncommitted, sha256 `a7e30695a6a89605…`). Development seeds only: the
  showcase's own seed, harness development 1–1,000 of `stutter` and `mirror`, the two golden fixtures. No held-out set
  was played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, Amendment 6's sets, 500,001–500,016,
  HZ-C2's showcase and crowd seeds); XD was not played; no matrix or clash was run (§27.4 says why none is needed to
  show reach).
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (2026-11-24, 2026-11-29: allies nudge an
  attacker only within its band, Hold Position never moves, enemies never push); F31; §19.9's classifier; §22.13's
  walk-away clause; every rule kept so far (`D-H7i`, `D-H7t`, `D-H7s′`, `D-H7r′`, `D-B295`); `D-B304` (Amendment 22,
  independent of this one); `D-H8` is not built (Q0184's default).

### 27.1 The defect, verified

`Entity::commit_order` (`entity.rs`) is the one place every non-queued order replaces a unit's orders: a player's
command (`issue_order` from `world/commands.rs`, movement admission's `commit_movement_order` and
`commit_follow_order`, economy's `commit_task_order`, a rally's attack), and the system orders that pass through it
(a hangar member's order, an impact spawn's first order). For a non-queued order it clears `weapon_target`, restarts
movement memory, abandons the task leg and ends a channelled burst, then replaces the queue; only the
`AttackTarget` arm writes `current_target` (to the new target). **No arm clears it.** So after a non-queued `Move`,
move `Follow`, `Stop`, `AttackMove`, Scan-Move `Follow`, cast, harvest, build, load or any other order replaces an
attack, the unit still names the attack's target. The same holds for `replace_orders_after_mode_switch` (a
non-queued mode toggle such as siege or burrow, `world/commands.rs` `dispatch_cast`), which clears the queue without
passing `commit_order`.

How long the name lives depends on what acquisition does under the new front order (`engagement_of`):

| Front order after the replacement | Engagement | What clears the stale name on `M` |
|---|---|---|
| `Move`, move `Follow`, cast, harvest, build, load, … (weapon cannot fire under it) | `Busy` | nothing: it lives through the whole order and after it, until the unit engages again |
| the same, with a weapon that fires outside an attack order (`fires_without_attack_order`; the shipped air analogue whose weapon has `allowed_movement: Moving`) | `Track` | acquisition reads it as the tracked target, keeps it while it passes the weapon filter and reach, and releases it (`ReleaseHoldTarget`) when not |
| `Stop`, `AttackMove`, Scan-Move `Follow`, a mode toggle (empty queue) | `Seek` | the next `Engage`, which overwrites it; with no candidate in scan (the target out of scan, concealed, or none visible) nothing, and it lives on |
| `HoldPosition` | `Hold` | kept by design: a holder tracks through it, and acquisition releases it when out of reach |
| `AttackTarget` | `Explicit` | overwritten with the new target |

Who reads it (the readers of §25.1, at `50867cbe`), with what a stale name does after a player's order:

| Reader | Pipeline | Effect of a live stale name |
|---|---|---|
| `engaged_target` → `in_range_of_live_target` → `SimWorld::engaged`, `attack_band`, `nudge_radial` | `Solver`, `Horizon` | a unit **walking away** under `Move` within its band of the cancelled attack's live target counts as engaged: the tick-start obstacle snapshot marks it `anchored` (from the order's second tick; `D-H7i` releases only the first, `fresh_command_ids`), contact gives it the engaged share (friends yield, it is not pushed), the idle-yield test reads it as a fighter, and under `nudge_engaged_along_ring` a melee walker is nudged along the old target's ring |
| `is_anchored_in_combat` | `Legacy` | only a **standing** unit whose front order is `AttackMove` (re-issued, no candidate) with the name alive; under `Move` or `Stop` the front-order test already excludes it |
| `target_to_remember` | all | a `ClosestToPrevious` archetype records the old target's position for its next tie-break |
| `combat_resolution.rs` `ordered_target` | all | a `Track` weapon fires at the stale name on its own initiative while it passes the strike's validation (the same name acquisition would keep) |
| `world/snapshot.rs` `published_swing` | presentation | the turret's cooldown aim names the old target |
| checksum (`checksum/encoding.rs`) | all | the field is hashed |

A dead name is harmless in every reader (each filters `is_alive` or `entities.get`). A live name is the defect, and
the case that matters is the commonest micro of all: a **stutter-step or retreat** inside the band, where for every
tick of the move-back after the first a walker is treated by its friends as a fighter holding ground.

### 27.2 The fix (the design)

**`D-B303`.** In `Entity::commit_order`, a **non-queued** order clears `current_target` together with
`weapon_target`, before the arms run, **unless it is `HoldPosition`**; the `AttackTarget` arm then names its own target
as today. `replace_orders_after_mode_switch` clears it with the queue. A queued order changes nothing (the front order
and its target stand). The rustdoc of `Entity::current_target` loses its B-303 sentence and states the full invariant:
it names the target of the front attack order, or the enemy acquisition tracks for a holding unit or for a weapon that
may fire outside an attack order, or it is `None`; **every** ending of an attack clears it (movement, acquisition,
and an order that replaces it), and only Hold Position carries the name across an order change.

Why Hold Position keeps it: `D-H7i`'s rationale and `main`'s holder semantics (§25.10): a holder tracks through
`current_target`, acquisition gives it every enemy in reach and releases one out of reach (`ReleaseHoldTarget`), and
combat fires at it under the hold's mandate. The name a holder keeps is therefore always re-validated by acquisition
the same tick, which is not true of `Busy` or `Seek`.

Why a `Track` unit is cleared too: the invariant's second clause is "the enemy **acquisition** tracks", not the enemy
the cancelled attack named. Commands are applied before acquisition in the same tick (`SimWorld::step_into`:
`process_commands_prevalidated` precedes `acquire_targets`), so a `Track` unit chooses its tracked target by its own
scan on the tick of the order, before movement or combat reads it; it loses no tick of fire.

**Candidates weighed.**

1. *Clear only for the orders the bug row lists (`Move`, move `Follow`, `Stop`, `AttackMove`).* Leaves casts, harvests,
   builds, loads, Scan-Move follows and mode toggles naming the attack, with the same readers. Rejected: the row's
   list was "and the other non-attack orders"; one rule for every replacement is the invariant.
2. *Keep the name under `Track` (the order lets the weapon fire).* Hands the cancelled attack's target to the tracking
   scan as an incumbent, which no 5.0.14 datum asks for (§27.3) and which the scan reaches anyway the same tick if it
   is the best candidate. Rejected.
3. *Make the movement readers ignore `current_target` unless the engagement is `Hold` or `Track` (fix the reader).*
   Rejected for §25.2's reasons (candidate 3): the state would still carry a name no order explains.
4. *Retire `D-H7i` in the same package.* With `D-B303`, `D-H7i` no longer changes anything for a `Busy` or `Seek`
   unit (it names nothing on the order's first tick); it still decides for a `Track` unit that acquisition gave a target
   in band on that tick, and for a fresh order whose weapon is mid-swing. Removing it is a separate Horizon change with
   its own measurement. Kept; out of scope (S-H68).

### 27.3 StarCraft II 5.0.14 basis

| # | Finding | Source |
|---|---|---|
| E1 | The attack ability's order carries the target; there is no unit-level "attack target" outside an order: the attack is an order of `CAbilAttack` (`OrderArray index="0"`), which acquires through `AcquireFilters` | `core/AbilData.xml` 115–139 (`~/scratch/combat_wp3_data/`) |
| E2 | Move, Patrol, **HoldPos**, AcquireMove (Scan Move) and Turn are commands of one move ability (`CAbilMove`); Stop is `CAbilStop` | `core/AbilData.xml` 533–561, 1013–1027 |
| E3 | An issued order either preempts, is queued after the unit's orders, or (neither) replaces them | sc2mapster "Data/Effects/Issue Order" (mirror `Data__Effects__Issue_Order.wikitext` 13, 59–60) |
| E4 | A move order interrupts the attack at once, so the unit walks on the next game tick (stutter-step) | §14.3 (`D-H7i`'s grounding), the owner's engine note on Q0071 |
| E5 | A stopped, attack-moving or Scan-Moving unit acquires through weapon acquisition, a holder through Hold Position's acquisition | §18.3 D9 |

So a non-queued order replaces the attack order (E3), and with it the only place the target lived (E1): a unit
walking back from a stutter-step has no target until it acquires or is ordered again (E4, E5). Hold Position is the
one exception the project keeps, as its holder semantics (§27.2) and E5's separate acquisition say. **Basis flagged**
(as §25.3): E3 is the wiki's account of the editor, and "no target after a move" is inferred from E1–E4, not observed
in a 5.0.14 replay.

### 27.4 Reach: where the fix can show, and what was measured

By construction the fix changes a run only where a non-queued order other than Hold Position replaces the orders of a
unit whose `current_target` names a **live** enemy, and a reader then reads it before acquisition overwrites it.

- **The matrix and clashes:** orders only at spawn (`scenario.rs` initial orders: `current_target` is `None`), no
  hangar archetype in any battle, rallies give new units their first order. Predicted byte-identical on every pipeline
  (bar 2 checks it).
- **The showcase:** initial orders only (`showcase.ron`); measured byte-identical.
- **Harness:** only `stutter` scripts orders after the opening (`MoveBy` then `Attack`, four cycles from tick 40,
  every 50 ticks, `m` = 3–8 ticks of move-back); `mirror` re-issues `AttackMove` to every unit every 100 ticks. Every
  other family gives orders on the first tick only. `stutter` and `mirror` measured.
- **Goldens:** both scripts give mid-fight orders (`golden_replay`: stim, hold, stop and moves; `golden_replay_orders`:
  its moves). Measured: **unchanged** (§27.5): no stale name is alive and read at any tick of either script.
- **Hangars:** a carrier analogue's members take their return and attack orders through `commit_order`; covered by
  the rule; no scene of the matrix, the showcase or the harness has one. The hangar *unit* given a `Move` mid-attack is
  the one test scene that moves (§27.5, `hangar_tests.rs` H-7).

### 27.5 Planning measurement (information; arms M and P, one run each, nothing iterated)

| Measure | M (`50867cbe`) | P (M + `D-B303`) |
|---|---|---|
| Premise: M against `~/scratch/hz-a21b/o/F` (A21's arm F on `dfc65dfa`) | showcase `probe.txt`, `stutter.csv` and `mirror.csv` byte-identical (`main`'s B-282 merge moves none of them) | — |
| Showcase probe, 1,400 ticks (positions, velocities, orders **and the target column**) | — | **byte-identical**; `detour.md` identical (lane fight t296–604, P0 4 left; no run; walk-away none over) |
| Harness `mirror` dev 1–1,000 | — | **byte-identical** (a re-issued attack-move re-engages in the same tick's acquisition, which overwrites the stale name before any reader) |
| Harness `stutter` dev 1–1,000: moved scenes | — | **1,000 of 1,000** (`path`, `wasted`, `standing_wasted`, `iteration_ticks` in every row) |
| — done / in range (sum) | 3,451 | 3,453 [M 95 %: 3,346–3,557] |
| — known answers (`Stutter`, period 15: windows, lag, short, fire late) | 935 | 940 [918–949]; `stutter_lag_max`, `stutter_short`, `stutter_fire_late` identical in every row |
| — stuck with room | 798 | 752 [611–1,002] |
| — M1 / M1-hi | 11,730 / 11,680 | 11,619 / 11,619 [11,306–12,135 / 11,261–12,084] |
| — path | 31,194.3 | 30,558.3 (823 scenes shorter, 177 longer) |
| — held/attack moved ticks | 106 | 90 |
| — friend overlap, standing: `fo_rest_over` (pair-ticks > 0.01); `fo_rest_max` | 50; 0.0266 | **10; 0.0138** |
| — friend overlap, moving: `fo_move_over` (pair-ticks > 0.05); `fo_move_max` | 0; 0.0371 (scene 298) | 0; **0.0399** (scene 944, `a=6; r=0.375; R=4; v=0.15625; m=8`; M 0.0165 there) — `rows.py` reads this **worse** (its strict family maximum) |
| — near pair-ticks moving / standing | 266,253 / 1,650,411 | 277,959 / 1,749,314 (+4.4 % / +6.0 %) |
| Harness `stutter` and `mirror` dev 1–1,000 under **`Solver`** | `stutter` M1 12,144, stuck with room 3,103, `fo_move_max` 0.0405 | **byte-identical** (both families) |
| Goldens (instrumented copy of `golden_replay_tests.rs`, native release: per-tick checksum raw and with `current_target` masked) | both fixtures reproduce every checkpoint | **both fixtures reproduce every checkpoint; per-tick raw and masked checksums identical to M over all 1,600 ticks** |
| `sim_core` tests (release, `--no-fail-fast`) on P | — | 2,291 pass, **2 fail**: `hangar_tests.rs` `the_leash_recalls_members_and_a_move_alone_does_not` (H-7) and `horizon_wp21_tests.rs` `the_extension_speed_up_is_bit_identical` (its `HORIZON_STUTTER_CHECKSUM` row: the pinned `stutter` scene's world checksum moves; the other three rows reproduce) |

**Reading.** On M a stutterer walking back inside its band names the pillar for every tick of the move-back after the
first, so the snapshot anchors it and contact gives it the engaged share; the two `Stand` units behind it yield to a
walker treated as a fighter. Under P it is a walker: friends and it share contact as walkers, the column packs more
closely (more near pair-ticks, fewer standing overlaps above 0.01) and walks shorter paths, and the scene's known
answer (the stutter itself: fire on time, lag, the move-back's length) is unchanged in every row. The family's
largest moving overlap rises from 0.037 to 0.040 of the radius sum, below the harness's moving threshold (0.05,
`MOVING_OVERLAP`; `fo_move_over` stays 0 in every row), and the per-scene maxima fall in 506 scenes and rise in 468.
That is the shift registered in bar 4 below, before any build; it is not tuned away. Under `Solver` the same stale
names change no `stutter` or `mirror` scene, so the reach is through the `Horizon` readers of `engaged` and its band
(the tick-start snapshot's `anchored` friend, which `Horizon` steering shadows as an unpushable body, and
`attack_band`'s ring in the `Horizon` contact solve); `WP63`'s trace attributes it (bar 4).

**The hangar test (H-7), traced** (`~/scratch/b303-plan/logs/leash-{M,P}.txt`, the test with one `eprintln!` per
tick, removed after). The host attacks the helpless dummy, takes a `Move` to (60, 32) at tick 41 and walks past the
fleeing dummy. On M it names the dummy throughout; between ticks 102 and 162 the two arms' paths part (the host at (37.63, 30.96)
on M, (37.08, 30.96) on P at tick 162; the dummy at (40.49, 33.59) and (41.64, 34.10)): within its band the host is
an engaged body on M and a walker on P. On M the host arrives idle with the dummy 10.9 away and does not acquire it;
the dummy flees past the leash (12.02 at tick 355) and the members return, as the test asserts. On P it arrives with
the dummy 5.3 away, acquires it at once (idle, `Seek`) and chases it, so the leash never breaks within 600 ticks and
the test's premise (a host left beyond the leash) is not reached. Neither arm misbehaves: an idle hangar unit with an
enemy in scan acquires it (§27.3 E5). The test's claim is unchanged; its scene relied on the stale name's geometry.

### 27.6 Tests (written in `WP63`; red on M where marked)

1. **`entity.rs` `commit_order_clears_the_current_target_for_every_order_but_hold`** (red first; the sibling of
   `commit_order_clears_the_weapon_target_for_every_order`, over `every_order`): non-queued, every order leaves
   `current_target` `None` except `HoldPosition` (keeps the name) and `AttackTarget` (names its own target); queued, no
   order changes it.
2. **`entity.rs` `a_mode_switch_clears_the_current_target`** (red first): `replace_orders_after_mode_switch` leaves it
   `None`.
3. **`stutter_step_tests.rs` `a_stutter_step_names_no_target_while_it_walks_back`** (red first): a plain armed ground
   archetype (chosen by capability, charter §3.3) attacks a live enemy through `PlayerCommand`, fires, takes a
   non-queued `Move` back while inside its band; on every tick of the move-back `current_target` is `None`; the next
   `AttackTarget` names the enemy again.
4. **`locomotion.rs` `a_unit_moving_back_in_band_is_not_engaged_under_the_solver`** (red first): test 3's scene with
   `pipeline: Solver` on the move-back's second tick (past `D-H7i`'s first tick): `engaged` is false and the snapshot
   does not anchor it; with the name set by hand (M's state) it is true.
5. **`attack_move_simulation_tests.rs` `a_reissued_attack_move_with_nothing_in_scan_names_no_target`** (red first): a
   unit attacking an enemy that is then concealed (as test 5 of §25.6) and re-ordered to attack-move with no candidate
   in scan names no target.
6. **Guard, `Hold`** (green on both): Hold Position given mid-attack keeps `current_target`, and acquisition releases it
   only out of reach.
7. **Guard, `Track`** (green on both): the shipped archetype whose weapon fires while moving (chosen by
   `fires_outside_attack_order` and `allowed_movement`) given a `Move` mid-attack with the enemy still in reach names a
   tracked target after the tick (acquisition chose it the same tick) and fires on its own initiative without a lost
   cycle.
8. No harness figure and no golden checksum is asserted by a new test. The two existing tests that move (§27.5) are
   restated, not loosened: **H-7** (`hangar_tests.rs` `the_leash_recalls_members_and_a_move_alone_does_not`) keeps
   its claim (a `Move` alone recalls nothing; beyond the leash every member returns) with a scene in which the host's
   arrival leaves the fleeing dummy outside its scan on both arms (the move's goal chosen accordingly, the reason in its
   doc with §27.5's trace); no hangar code changes. **`HORIZON_STUTTER_CHECKSUM`** (`horizon_wp21_tests.rs`, an
   existing pin of the `stutter` scene XD 7,003,623 that the suite plays on every run) is re-pinned with its doc naming
   `D-B303`; the test's purpose (the `D-H7j` speed-up changes no result) is re-checked by its other three rows and by
   replaying the scene with the speed-up switched off on D.

### 27.7 Bars (registered now, before any build; development seeds and XD only)

**Arms.** **M** = `main` at the package's base, which must contain `D-B295` (Amendment 21; and `D-B304` if Amendment
22's package lands first); M is re-measured first (S-H65). **D** = M + `D-B303` as built. One run each, release tools,
`~/scratch/b303-plan/scripts` (as `hz-a21b`'s), catalogs `assets/{H,S,L}` of the base. Held-out sets are forbidden;
XD 7,000,001–7,010,000 only on D.

1. **Showcase** (`detour_probe`, its own seed): predicted **byte-identical to M including the target column**; then
   §18.6 item 1's run clause, §22.13's walk-away clause and the lane fight's winner, survivors and ticks are M's by
   construction. Any difference stops measurement (S-H66).
2. **Matrix** (1,464 runs, F31) and **clashes 1–4 and 7** on `Horizon`, `Solver` and `Legacy`: predicted
   **byte-identical** on all three (orders only at spawn). A moved run stops measurement until traced (S-H66); if a
   trace shows a non-queued order replacing an attack on a live named target, bars 2 and 5 of §25.7 apply to it
   (no flag, no stall end where M is decisive, misses not above M's: `Horizon` 6, `Solver` 23, `Legacy` 25).
3. **Battles 41, 39a, 31:** all six alive on every seed and #4's longest out-of-reach stand ≤ 25 ticks; no Roach wipe;
   0 time-outs (predicted byte-identical).
4. **Harness development 1–1,000**, 13 families and the mirror, by `rows.py` (§19.9 item 2): every family other than
   `stutter` **byte-identical** to M (S-H66). **`stutter`:** every `rows.py` column not worse than M (done, give-ups,
   deadlocks, in range, stuck with room, known answers, M1, M1-hi, path, mean done tick), **except `fo_move_max`, which
   is restated** under this registration: accepted if `fo_move_over` (moving pair-ticks above `MOVING_OVERLAP`, 0.05)
   is not above M's in total, the family's `fo_move_max` stays below 0.05, `fo_rest_over` is not above M's, and the
   scene holding D's family maximum is traced to a stutterer walking back with no name beside a friend (the rule's
   mechanism). `stutter_lag_max`, `stutter_short` and `stutter_fire_late` equal M's in every row. `--permute 7`: H-3 0
   of 14,000. **XD** on D, all 13 families, the same rows against `~/scratch/hz-a18b/o/KSR/xd` (as §25.12), with
   `stutter` read as above; every other family byte-identical to that reference.
5. **`Solver`** (S-H7 as amended, the D-A3 reading of §15.1 item 3, as §25.7 bar 5): the fix is a state fix shared by
   every pipeline, so CS = S does not apply in form; in fact it is predicted to hold: the harness `stutter` and `mirror`
   (dev 1–1,000) under `Solver` **byte-identical** on M and D (measured so, §27.5), the matrix and clashes as bar 2. A
   moved `Solver` scene stops measurement until traced (S-H66).
6. **Throughput:** C-0 every row ≥ 54 projected ticks per second; release bench every scenario ≥ 25 (one branch per
   non-queued order; predicted unchanged within noise).
7. **Goldens and pins:** `golden_replay` and `golden_replay_orders` **reproduce unchanged** on the four builds (native
   debug and release, `wasm32-wasip1` debug and release); predicted so, measured so on native release in planning
   (per-tick raw checksums identical over all 1,600 ticks). A golden that moves stops measurement (S-H66) and is not
   re-recorded until its first differing checkpoint is traced to a non-queued order replacing an attack on a live named
   target. `CHECKSUM_SCHEMA_VERSION` unchanged (no field added); the sandbox checksum and every pinned
   `Horizon`/`Solver` checksum reproduced, except `HORIZON_STUTTER_CHECKSUM`, restated as test 8 says; any other pin
   that moves stops measurement until traced.
8. **Tests:** tests 1–5 red on M and green on D, 6–7 green on both; every existing `sim_core` test green on D except
   the two of test 8, restated as it says (P's run: 2,291 pass, exactly those two fail); a third existing test that
   fails stops the package until traced (S-H66); clippy, C3, C8, C10–C14 green; a verifier's package gate green on the
   final tree.

### 27.8 Stop rules (fixed in advance)

- **S-H65 (premise).** If M at the package's base does not reproduce `~/scratch/b303-plan/o/M` (showcase probe,
  `stutter.csv`, `mirror.csv`) — or, where the base moved them, the base's re-measured figures are not reported before
  D is read — or tests 1–5 are not red on M, the implementer stops and reports.
- **S-H66 (reach).** If D moves any scene other than a `Horizon` harness `stutter` scene and the two tests of §27.6
  item 8 (a matrix battle or clash on any pipeline, a showcase row, a golden replay, another harness family, the mirror,
  a `Solver` harness scene, another test), measurement stops until it is traced;
  a scene moved by anything other than a non-queued order replacing an attack on a live named target is reported to
  the orchestrator before any bar is read.
- **S-H67 (behaviour).** If a trace shows a unit given a non-queued order standing or walking with no target while an
  enemy it may attack is in its weapon reach and its order is one under which acquisition scans (`Stop`, attack-move,
  Scan Move) for more than one tick, or a `Track` unit losing a weapon cycle, or bar 4's `stutter` conditions fail, or
  any of bars 2–5 fails, the fix is withheld and the traces go to the orchestrator. Nothing is tuned: no reader changes,
  no constant moves, `D-H7i` stays.
- **S-H51** carries (a lane-fight winner change goes to the owner with the take before any re-time; none predicted).
- **S-H68 (scope).** A WP that finds it needs a reader change, a change or retirement of `D-H7i`, a Horizon rule or a
  change to Hold Position's semantics to meet a bar stops and reports; this package is `D-B303` alone.

### 27.9 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP63` | Records and the build: evidence §10.30 extended; M re-measured on the package's base (S-H65); tests 1–7 (red first where marked); `D-B303` with the full invariant in `Entity::current_target`'s rustdoc and a line in `commit_order` and `replace_orders_after_mode_switch` naming B-303; arm D on bars 1–6 including `--permute 7`, XD, C-0 and the bench (S-H66, S-H67) | S | this amendment on `main` (Amendment 21's package is) | per-arm table recorded; fix kept or withheld |
| `WP64` | Goldens checked unchanged on the four builds (bar 7); H-7 and `HORIZON_STUTTER_CHECKSUM` restated with their traces (§27.6 item 8); `DESIGN.md` B-303 fixed with D's figures (or open with them); a verifier's package gate green (charter §4) | S | `WP63` kept | records on the branch, gate green |

**Order.** Amendment 21's package (`D-B295`) is on `main` (`b5332950`). Independent of Amendment 22's (`D-B304`, `Horizon` only,
which moves the showcase from tick 986 and perhaps the matrix): whichever lands second re-measures M on its base. New
bugs take numbers from **B-305**.

### 27.10 Records, decisions and out of scope

- **`DESIGN.md` §4 (this branch):** B-303's row restated with this amendment's reach (§27.4–§27.5) and its planned
  fix; it stays open.
- **Decided (agent's call, charter §8):** a full plan rather than §25.10's short note, since the fix moves a harness
  family (charter §6); one rule for every non-queued replacement and the mode switch, not the
  four orders the row named; Hold Position keeps the name (holder semantics, unchanged); a `Track` unit is cleared and
  re-acquires the same tick; `D-B303` is a state fix shared by every pipeline, judged on `Solver` by bar 5 rather than
  CS = S; `stutter`'s `fo_move_max` shift is registered in bar 4 before the build, not tuned; H-7's scene is restated,
  not the hangar's leash rule.
- **Out of scope:** retiring `D-H7i` (§27.2 candidate 4); what a stutterer does with its move-back (the harness's
  script); B-300, B-304, Q0184.
- **For the owner:** nothing. The fix removes a name no order explains; Hold Position and the owner's movement rules
  are untouched.

### 27.11 As run: `WP63` (records, S-H65, tests, the build, bars 1–7) and `WP64`'s checks — `D-B303` withheld under S-H67 (implementation agent, 2026-12-06)

Branch `hz-a23-build` from `main` `aeb23fa5` (crates equal `b5332950`'s: Amendment 22's `D-B304` was reverted;
`origin/main` `6ac87a78`, Amendment 24's documents, merged). Evidence §10.32. Development seeds only (the
showcase's own seed, the 24 matrix seeds on F31 under all three pipelines, clashes 1–4 and 7, harness development
1–1,000 with `--permute 7`, the hangar test's scene); XD 7,000,001–7,010,000 on D only (bar 4 and the pinned scene of
§27.6 item 8). No held-out set was played, traced, replayed or read. Nothing was tuned.

- **S-H65 not fired.** M rebuilt from `aeb23fa5` reproduces `~/scratch/b303-plan/o/M` byte for byte (showcase
  `probe.txt` and `detour.md`, harness `stutter.csv` and `mirror.csv`, and the `Solver` `stutter` and `mirror`); its
  development harness equals Amendment 22's M (`hz-a22b/o/M/harness`) in all 13 families. Tests 1–5 are red on M
  (1: `Idle replaces the attack`, `Some(98)`; 2: `Some(98)`; 3: tick 29, the move-back's first tick, names the enemy;
  4: its premises hold (on the move, inside the band, its second tick) and the walker names the enemy; 5: names the
  concealed enemy); tests 6 and 7 are green on M and D.
- **The build** (commit `24d302ae`). `D-B303` as §27.2: `Entity::commit_order` clears `current_target` with
  `weapon_target` for every non-queued order but `HoldPosition`, before the arms run (the `AttackTarget` arm names its
  own target); `replace_orders_after_mode_switch` clears it with the queue; each with a line naming B-303. The
  rustdoc of `Entity::current_target` states the full invariant. Tests: 1 `commit_order_clears_the_current_target_for_every_order_but_hold`
  and 2 `a_mode_switch_clears_the_current_target` (`entity.rs`); 3 `a_stutter_step_names_no_target_while_it_walks_back`
  and 6 `hold_position_mid_attack_keeps_its_target_until_out_of_reach` (`stutter_step_tests.rs`, the ranged ground
  archetype of lowest id, chosen by capability; the move-back a quarter of its reach, inside it); 4
  `a_unit_moving_back_in_band_is_not_engaged_under_the_solver` (`locomotion.rs`, test 3's scene placed midway through
  the band from `pursuit_band`, read on the move-back's second tick: `engaged` and the snapshot's `anchored`, false
  on D and true with the name set by hand); 5 `a_reissued_attack_move_with_nothing_in_scan_names_no_target`
  (`attack_move_simulation_tests.rs`, the enemy cloaked and the attack-move given on the same tick); 7
  `a_weapon_that_fires_while_moving_tracks_through_a_move_without_a_lost_cycle` (`turret_tracking_tests.rs`, the
  turreted air archetype that fires outside attack orders while `Moving`: tracked on the order's tick, and its next
  swing on the tick of a twin world that kept the attack).

| Bar | M (`aeb23fa5`) | D (M + `D-B303`) | Verdict |
|---|---|---|---|
| 1 showcase: positions, velocities, orders, **target column**; run and walk-away clauses; lane fight | — ; none; t296–604, P0 4 left | `probe.txt` byte-identical, target column included; `detour.md` identical | pass |
| 2 `Horizon` stall summary (verdicts decisive / stall / set-up / clock; flags) | 1,279 / 150 / 10 / 25; 0 | byte-identical | pass |
| 2 matrix CSV, `Horizon`, `Solver`, `Legacy` | — | outcomes byte-identical on all three; one meter moves: battle 36a, `blue_engaged_ticks`, 24 of 24 seeds on each pipeline (fewer by 1–9 ticks); every other battle byte-identical | pass (traced, below) |
| 2 misses | `Horizon` 6, `Solver` 23, `Legacy` 25 | the same runs (`expectation_met` identical) | pass |
| 2 clashes 1–4, 7 (three pipelines) | 10 clock ends | byte-identical | pass |
| 3 battles 41 (#4 stands), 39a, 31 | all six alive; no wipe; 0 time-outs (72 decisive) | byte-identical | pass |
| 4 harness dev 1–1,000, 12 families and the mirror | — | byte-identical | pass |
| 4 `stutter`: done; in range; stuck with room; known answers; M1 / M1-hi; path | 3,451; 3,451; 798; 935; 11,730 / 11,680; 31,194.3 | 3,453; 3,453; 752; 940; 11,619 / 11,619; 30,558.3 (823 scenes shorter, 177 longer); give-ups, deadlocks, mean done tick equal | pass (none worse) |
| 4 `stutter` `fo_move_max` (restated) | 0.0371 (scene 298) | 0.0399 (scene 944); `fo_move_over` 0 → 0; `fo_rest_over` 50 → 10; per-scene maxima fall in 506 scenes, rise in 468 | pass (registered shift; trace below) |
| 4 `stutter_lag_max`, `stutter_short`, `stutter_fire_late` | — | equal to M's in every row | pass |
| 4 `--permute 7`, H-3 | — | 0 of 14,000 | pass |
| **4 XD 7,000,001–7,010,000 (D only), `stutter`** | `hz-a18b/o/KSR/xd`: known answers 9,269 [9,221–9,318]; stuck with room 9,182 [8,575–9,830]; M1 117,913; path 309,987.9; `fo_move_max` 0.0400; `fo_rest_over` 1,293 | **known answers 9,220, below the interval** (251 scenes lost, 202 gained, each a `done` one off `expected`); stuck with room 9,765 (inside); done 34,252 → 34,253; M1 116,768, M1-hi 116,746, path 303,751.6 (better); `fo_move_max` 0.0398; `fo_move_over` 0 → 0; `fo_rest_over` 1,293 → 1,479; `stutter_lag_max`, `stutter_short`, `stutter_fire_late` equal in every row; the harness's own `answer` and `hard` hold in all 10,000 rows on both | **fail** |
| 4 XD, other families (D only) | `hz-a18b/o/KSR/xd` | `gap`, `lanes`, `surround-moving` byte-identical; the other nine not measured (stopped at S-H67) | — |
| 5 `Solver` harness `stutter`, `mirror` | M1 12,144, stuck with room 3,103, `fo_move_max` 0.0405 | byte-identical | pass |
| 6 C-0, lowest row | 54.4 (`showcase_canyon`, 400) | 54.4; every row equal to M but the hangar row (298.9 → 299.0) | pass |
| 6 release bench, lowest scenario | `showcase_canyon` 400 at 41 | every scenario ≥ 25; `showcase_canyon` 400 at 38 (load average about 21–45; C-0 unchanged) | pass |
| 7 goldens | — | `golden_replay` and `golden_replay_orders` reproduce unchanged on native debug and release and `wasm32-wasip1` debug and release (fixtures untouched) | pass |
| 7 pins | — | sandbox and every pinned checksum reproduce except `HORIZON_STUTTER_CHECKSUM` (restated, below); `CHECKSUM_SCHEMA_VERSION` unchanged | pass |
| 8 tests | — | 1–5 red on M, green on D; 6–7 green on both; `cargo test -p sim_core --release --no-fail-fast` on D before the restatements: 2,297 pass, exactly the two tests of §27.6 item 8 fail; green after them; clippy `-D warnings` clean | pass |

**Battle 36a, traced (S-H66).** §27.4 missed one source of mid-battle orders: the matrix's scripted `casts`. Battle
36a's Psionic Storm (tick 150) is a non-queued `CastAbility` given to the High Templar analogue (entity 1), which
stands attacking marine 19 (alive) with its own weapon. On M the cast leaves it naming marine 19, and the battle meter
counts it engaged on the ticks of its cast; on D the cast takes the name with it (target column empty from tick 151)
and acquisition names marine 19 again on tick 160, the tick the cast ends. The per-unit traces of the seeds of record
(`Solver`, seeds 1 and 11) differ in the templar's target column only: no position, velocity, life, phase or outcome
moves. The rule's own mechanism, a non-queued order replacing an attack on a live named target; §25.7's bars 2 and 5
hold (no flag, no stall end, misses unchanged). Battle 36b (no cast) is byte-identical.

**The `stutter` maximum, traced (bar 4).** Scene 944 (`a=6; r=0.375; R=4; v=0.15625; m=8`), per-tick trace on M and D:
the first difference is the target column at tick 41 (the first cycle's move-back: the six stutterers name nothing
on D), the first position difference at tick 42, the move-back's second tick, where the `Stand` friends behind the
stutterers step aside of a walker (±0.055 world units) on D instead of yielding straight back from an engaged body on
M; the column's geometry differs from then on. D's family maximum, 0.0399 at tick 157, is stutterers #7 and #10
re-advancing to fire under the attack cue after the third cycle's move-back (both named, #10 walking 0.136 into #7,
which has nearly stopped); during that move-back (ticks 141–148) the two walked back side by side, naming nothing,
at their radius sum. So the scene's shift is the rule's mechanism (stutterers walking back with no name beside their
friends), and the peak pair-tick is its consequence one approach later, not a walker's own tick. §27.7 bar 4's clause
names the scene's trace; it is reported as read here for the orchestrator to confirm.

**The two restatements of §27.6 item 8 (`WP64`, commit `0604e0d9`).**
- **H-7** (`hangar_tests.rs` `the_leash_recalls_members_and_a_move_alone_does_not`): fails on D with the old goal
  (60, 32), as §27.5 traced (the host, a walker in its band on D, arrives 5.3 from the fleeing dummy, acquires and
  chases it, the leash never breaks). The goal is now (4, 32), west, away from the dummy: the host arrives with the
  dummy outside its scan on both arms; green on M and D; the claim and the hangar code are unchanged; the reason is in
  the test's doc.
- **`HORIZON_STUTTER_CHECKSUM`** (`stutter` XD 7,003,623): 15,030,052,946,999,501,916 → 5,736,463,704,211,580,478 (the
  planner's P value). On D the scene's move-backs name nothing (the order is a `Move`, the target column empty). The
  pin's purpose is re-checked: the other three rows reproduce, and the scene on D with `D-H7j`'s early rejection
  switched off (`beyond_radius_sum` disabled, scratch, reverted) gives the same value in all four rows.

**S-H67 fired on bar 4's XD row; `D-B303` is withheld and reverted** (commit `385948d2`: the rule, its seven tests
and the two restatements; the branch's crates equal `main`'s; patches kept in `~/scratch/hz-a23b/patches/`,
sha256 `4a8b93445ed48a70…`, `7af8a858afa70b78…`, `28d27f8b41c3b770…`). Bar 4 reads every `rows.py` column of
`stutter` on XD against `KSR/xd`; the known-answer column (scenes whose `done` equals `expected`) falls 9,269 →
9,220, one scene below the reference's 95 % interval. The movement columns improve (M1, M1-hi, path) and the
stutter answers proper (lag, short, fire late; the harness's `answer` and `hard`) are unchanged in every row: the
loss is the count of units within range at a scene's end moving by one either way (251 scenes lose the equality,
202 gain it; most often `expected` 6 → `done` 7 and 5 → 4), and `fo_rest_over` rises 1,293 → 1,479 on XD where it
fell 50 → 10 on the development seeds. Nothing was tuned and no second variant was tried; XD is not played on M, so
the lost scenes are not traced against M here. Measurement stopped when S-H67 fired: XD `gap`, `lanes` and
`surround-moving` were complete (byte-identical), the other nine families were not measured. The other conditions of
S-H66–S-H68 did not fire: battle 36a's meter is the rule's mechanism, traced above; S-H67's case of a scanning unit
with an enemy in reach and no target was not seen (in battle 36a the templar names nothing on ticks 151–159 while
its cast order runs, `Busy`, its phase `Cooldown`, and names marine 19 again on tick 160, the tick the cast ends,
with positions identical to M; the stutterers' unnamed ticks are `Move` ticks); no `Track` unit lost a cycle (test
7). S-H51 was not reached and nothing goes to the owner. **B-303 stays open** with these figures.

For the orchestrator: bar 4's known-answer column on XD is the only failed bar, by one scene beyond the interval, on
a column that counts in-range units at the end of a scene whose own answers hold in every row. Whether the fix stays
withheld, or the column is restated for `stutter` in a new registration and the build re-applied from the patches,
is the orchestrator's decision, not this package's.

### 27.12 Landed under Q0185 (a) (implementation agent, 2026-12-06)

The owner answered Q0185 (a): ship `D-B303` as measured, accepting the one missed bar of §27.11, bar 4's XD
`stutter` known-answer count (9,220 against the interval floor 9,221 of `KSR/xd`'s 9,269, out of 10,000 scenes; the
harness's own `answer` and `hard` hold in all 10,000 rows). The verdict of that row reads **missed, accepted by the
owner (Q0185 (a))**; every other bar of §27.11 stands as passed, and S-H67's withholding is lifted for this rule only.

- **Base.** Branch `hz-b303-land` from `main` `e6eeef1c`. `git diff aeb23fa5 e6eeef1c -- crates assets` is empty:
  since §27.11's base `main` gained only documents (Amendment 20's `D-H8` was built and withheld, its revert
  restoring the crates), so §27.11's measurement applies to this tree unchanged and was not re-run (no matrix,
  harness or XD run).
- **The patches** `~/scratch/hz-a23b/patches/0001`–`0003` (sha256 `4a8b93445ed48a70…`, `7af8a858afa70b78…`,
  `28d27f8b41c3b770…`, matching §27.11) applied with `git am` cleanly and unchanged, authorship kept: `05f68604` (the
  rule and tests 1–7), `a2108d1a` (`WP64`'s restatements of H-7 and `HORIZON_STUTTER_CHECKSUM`), `bfeb3d81` (test 4's
  helper split). The crates equal those of §27.11's D arm.
- **Checks on the built tree.** `cargo test -p sim_core --release`: 2,299 pass, 0 fail (9 ignored), H-7 and
  `the_extension_speed_up_is_bit_identical` included, so `HORIZON_STUTTER_CHECKSUM` reproduces
  5,736,463,704,211,580,478; `golden_replay` and `golden_replay_orders` reproduce unchanged on native release and
  debug (fixtures untouched); `cargo gate quick` green. `wasm32-wasip1` goldens are left to the package gate, as
  §27.11 measured them on the same crates.
- **Records.** B-303 is **fixed** in `DESIGN.md` §4; evidence §10.32 gains a landing note; Q0185 is closed.

## 28. Amendment 24 (planning agent, 2026-12-06) — B-304's Successor: a Rank's End That Abuts Terrain Is Not a Way Round; Rule `D-B304′`, the Shut Passage Past an Allied Edge (`WP65`–`WP66`)

- **Author:** a planning agent for the orchestrator (charter §6, full plan level: the rule moves showcase positions
  and may move the goldens and terrain scenes of the harness). **Base:** `origin/main` `aeb23fa5` (Amendment 22's
  records; `D-B304` withheld, the crates equal `b5332950`'s). **Branch:** `b304-plan`.
- **Asked:** a successor to `D-B304` (§26.4, withheld under S-H63, §26.12) that removes the showcase's rocking at P1's
  base and leaves battle 39a's flank walk round the firing rank untouched (Q0180 (b): that walk is normal StarCraft II
  behaviour), grounded in what the unit should do and not fitted to the measured scenes (Q0162); or, if none
  separates the two, say so and recommend slot reservation.
- **Evidence** (scratch, never committed; evidence §10.33): `~/scratch/b304-plan/` — `scripts/` (`detour_probe.rs`,
  `rock2.py`, `walk.py`, `detour18.py`, `firstdiff.py`, `build.sh` from `~/scratch/hz-a22b/scripts` with the paths
  changed), `proto.diff` (sha256 `4f7a17d3541a5744…`: Amendment 22's patch `0001` with the prototype switch `HZP`
  and the trace `HZDBG=<id>` added), `bin/<tool>-P` (one binary per tool; `HZP` unset or 0 is M, 1 is `D-B304` as
  built, 2 is `D-B304` gated by §28.3's test, 3 is §28.3's rule), `o/` (showcase `show-{0,1,2,3}.{txt,err}`, traces
  `dbg8-*.err`, `dbg6-3.err`; battle 39a `b39a-{0,1,3}/`; battles 26, 28–31, 34, 35, 40, 41 and the `pulse_bot` and
  `razor_mantis` clashes in `m/`; harness `h/`). Development seeds only: the showcase's own seed, the 24 F31 seeds of
  each battle named, clash seeds 1–4 and 7, harness development 1–200. No held-out set was played, traced, replayed or
  read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016, HZ-C2's showcase and crowd seeds); XD was not played;
  no full matrix was run.
- **Arms checked.** `HZP=0` reproduces Amendment 22's M byte for byte (`~/scratch/hz-a22b/o/M/probe.txt`) and
  `HZP=1` its B (`o/B/probe.txt`), so the prototype's switch is faithful; on 39a `HZP=1` gives Amendment 22's waits
  (409, units 4, 6, 8).
- **Not reopened.** §16.1's binding constraints; the owner's movement rules (2026-11-24, 2026-11-29: allies nudge an
  attacker only within its weapon band, Hold Position never moves, enemies never push); Q0180 (b); F31; §19.9's
  classifier; §22.13's walk-away clause; every rule kept so far (`D-H7t`, `D-H7s′`, `D-H7r′`, `D-B295`); `D-B304`
  stays withheld and is not rebuilt; `D-H8` is not built (Q0184's default). **Amendment 23** (`D-B303`, §27) is being
  built independently: it moves no showcase row, matrix battle or golden (§27.7 bars 1, 2, 7), so this amendment's
  figures are predicted to hold on a base that includes it, and the build re-measures M on whatever base it starts from
  (S-H69).

### 28.1 What S-H63 showed: one test, two different scenes

`D-B304` waits when a committed walker's own edge has left the half-plane and the search offers the other edge. That
describes both scenes and tells them apart in neither:

| | Showcase, #8 (P1's base, ticks 946–1,335) | Battle 39a, roach #6 (seed 3,203,386,110) |
|---|---|---|
| The rank | #4, #9, #6 firing at structure #14 | roaches 5, 7, 8, 9 firing at the tanks |
| The other edge | the clockwise edge, tangent to #4 | the clockwise edge, round the rank's south end |
| What lies past the end body | the mineral block (x ≥ 48.5, y ≤ 51.0): from #4 (48.32, 51.90) to its corner 0.92, a gap of 0.54 between #4's body and the block, where the walker needs 0.75 (§26.2) | open ground: the map has no terrain near the fight |
| Where the edge leads | a pocket west of the block, from which the goal is unreachable except back round the rank | round the rank to a firing place (`main`: engages at tick 152) |

The difference is not the walker's state but **whether the other side is a way round at all**. A gap a body cannot
fit through is not a gap; the walker should not take an edge whose only continuation is such a gap, and it should
take an edge that leads round the end of its rank.

### 28.2 Why the horizon offers a shut edge

The polar horizon is one-dimensional: it knows, for each bearing, whether something blocks it, not what lies behind
the thing that blocks it. A wall that stands beyond an allied body, on the far side from the walker, lies inside the
ally's angular shadow and changes nothing in the free arcs: at tick 1,111 on M (`dbg8-2iv.err`), from (47.29, 52.26),
#4's shadow covers [297.2°, 23.9°] and the block corner's wall shadows lie at [302.3°, 338.8°], inside it. The free
arc's clockwise edge (294.4°, #4's shadow less the clearance margin) is tangent to #4, and sliding along it is
allowed, but it leads only to the gap between #4 and the block, which is 0.54 wide. Bodies meet terrain at their
terrain radius and other bodies at their collision radius (`movement/mod.rs`'s module doc, 5.0.14
`min(InnerRadius, Radius)`): the walker passes between #4 and the block only if the block's nearest point is at least
r(#4) + r(walker) + terrain radius(walker) = 1.125 from #4's centre; it is 0.92. If the polar view could see the wall
behind #4, the inflated wall and the inflated ally would overlap and the edge would not exist; the view cannot,
because it has no depth.

For bodies behind bodies the same blindness has no lasting effect (a hidden body is cast in its own right once the
walker moves, and allies move); for terrain behind a standing ally it produces an edge that is permanently a dead end.

The swap of §26.2 cycle 1 follows: with its own (counter-clockwise) edge beyond the half-plane, the walker takes the
clockwise edge, which is shut, and the next ticks undo it. When the other edge leads round the rank (39a), the same
swap is the flank walk: the walker keeps going and the edge stays in the half-plane.

### 28.3 Candidates weighed

1. *The shut passage past an allied edge (`D-B304′`).* **Taken** (§28.4). It removes the edges that do not lead round
   the rank, whatever the walker's commitment, and never touches an edge past which the walker fits, so 39a's walk
   (open ground) cannot change.
2. *`D-B304` gated by the shut test (wait only when committed and the other edge is shut).* Prototype `HZP=2`:
   **byte-identical to M on the showcase**. At M's swap ticks (1,098–1,110) the clockwise edge is set by #9's shadow,
   not #4's (`dbg8-2iv.err`, tick 1,102: #9 [293.2°, 88.8°], #4 [296.2°, 10.8°]), and the passage past #9 is open; the
   rocking happens one body earlier than the shut gap. Not taken: the gate looks at the wrong tick, and the commitment
   is not the cause.
3. *Leave B-304 to slot reservation (Q0180 (b)'s follow-up).* Slot reservation decides which firing place a unit
   walks to; #8 has none (three units, three places, §26.6), so a reservation sends it nowhere and the edge swap
   remains. Not needed once 1 holds; B-294's improvement is unaffected.
4. *Wall view out to the edge body* (cast wall shadows to the edge-setting ally's distance plus its radius, so the
   existing overlap closes the edge). Equivalent in principle, but it widens every wall scan in `D-H7s′`'s scope and
   moves every wall-rounding walk of those walkers; 1 queries terrain only when an edge is about to be taken. Not taken.
5. *Route or aim changes* (the corner route through #4's gap; `aim_past_parked_body`). Rejected again for §26.3
   item 4's reasons: StarCraft II's pathfinder sees terrain and structures, not units.

### 28.4 Rule `D-B304′` (Horizon only): an allied edge whose passage is shut by terrain is not a way round

In `horizon_step`, when the half-plane limit applies (`firing_line_wrap`: the scope and attribution of `D-H7s′`,
unchanged) and the bearing the search chose lies off the desired bearing on side *s* (the sign of
`desired.diff(chosen)`, not zero):

1. **The edge body E.** The body whose shadow sets the free arc's end the chosen bearing was inset from, when that
   body is a standing (`is_standing`) unit of the walker's own side. If the end is set by a wall shadow, an enemy, or a
   moving body, the rule does not apply (a wall edge is a real way along the wall; an enemy or a moving friend is not
   the walker's rank).
2. **The passage test.** The edge is **shut** when a blocking terrain segment lies within
   r(E) + r(walker) + terrain radius(walker) of E's centre (`blocking_segments_within`, each segment's contact
   distance) with its nearest point on side *s* of the line from the walker through E (the sign of the cross product
   of E − walker and the contact point − E): the walker passing E on that side meets the wall before it clears E.
3. **The response.** If the chosen edge is shut, the walker takes the nearest admissible bearing on the other side
   within the same turn limit (`HORIZON_HALF_PLANE_TURN`, margins as the search), if there is one and its own edge is not
   shut, with its side preference set to that side at the committed midpoint; otherwise its step is **zero** and
   `side_pref` is returned **unchanged** (the boxed walker waits, as `D-H7s` prescribes behind a solid rank).

Everything else is unchanged: walkers outside `D-H7s′`'s scope, pursuits, `Solver`, edges set by walls, enemies or
moving friends, and every edge past which the walker fits. On a map with no terrain within a body's width of a
standing friend the rule never fires, by construction.

- **Nothing tuned.** The distance is the sum the horizon already uses for the two kinds of contact (the ally's shadow
  radius `r_a + r_b`, the wall's terrain radius); the side is geometry; the turn limit and margins are the search's.
  No constant is added (`D-B304`'s `HORIZON_SIDE_COMMITTED` is not used; the side preference set in item 3 is
  `HORIZON_SIDE_MAX / 2`, `update_side_pref`'s first step).
- **Finding E exactly.** The prototype matched E by the nearest standing friend whose computed shadow boundary lies
  within the margin plus 400 binary units of the chosen bearing. The build tags each cast interval with its source
  (a retained `Vec` of neighbour indices beside `scratch.intervals`, cleared per call; walls untagged) and has the
  search report the arc end it inset from, so E is the interval whose boundary is that end; ties take the first in
  neighbour order. The figures of §28.6 are re-measured on the build (S-H69); a difference attributable only to this
  matching is reported, not tuned.
- **What it forbids.** Taking an edge tangent to a friend that stands against terrain on the passing side: §26.2's
  cycle 1 swap and the slide it ends in. **What it allows.** Every flank walk round a rank whose end is clear (39a,
  battle 41's #4, the showcase's own #6 round the north end), the slide along a wall (`D-H7s′`'s wall-rounding turn),
  the slide along a nearer friend whose own passage is open (it ends at the friend whose passage is shut, where the
  walker waits; at M's tick 1,102 #9 sets the edge and #4 takes over two ticks later).
- **What it leaves.** The first entry into the pocket (§26.6, §26.11): #8's slide south along the block's west face in
  ticks 946–952 follows a **wall** edge, which this rule does not judge; leaving it needs a route rule (out of scope,
  as in Amendment 22).
- **Mechanics.** One `blocking_segments_within` query per step that chooses an allied edge in scope, into a retained
  `Vec<WallSegment>` (a `// PERFORMANCE RATIONALE:` block on the retained buffer); integer only; no new state,
  `CHECKSUM_SCHEMA_VERSION` unchanged.

### 28.5 StarCraft II basis

5.0.14 gives every ground unit two radii: `Radius` against other units and `InnerRadius` against the pathing grid
(the project's terrain radius is `min(InnerRadius, Radius)`, plan `2026-11-18-inner-radius` §2.2); for the pulse bot's
counterpart both are 0.375 (`liberty UnitData:4839`). A unit cannot pass between a unit and the pathing grid where the
gap is narrower than the sum, and no steering offers it that gap. The behaviour standard is `D-H7s`'s: behind a solid
rank a unit waits, it does not oscillate laterally; a chasing or attack-moving unit walks round the end of its own line
when the end is open (Q0180 (b)). The local wiki mirror was not needed.

### 28.6 Planning measurement (information; one run per arm, nothing iterated)

Arms on the prototype binaries: **M** (`HZP=0`), **B** (`HZP=1`, `D-B304`), **R** (`HZP=3`, §28.4 with the
tolerance match).

| Measure | M | B | R |
|---|---|---|---|
| Showcase: first differing row | — | tick 985 (#6) | tick 947 (#6); every row before it byte-identical, so the lane fight (296–604, P0 4 left) and `detour18.py`'s table are M's |
| Showcase: units that differ | — | #6, #8 | #6, #8 only (1,400 ticks) |
| `rock2.py` windows after tick 900 | #6 946–1,030; #8 946–1,345 | #6 946–978; #8 947–985 | #8 967–998 (walked 0.96, net 0.01); #6 none |
| #8, ticks 946–1,335 | walked 32.74, net 0.43; never fires; order given up 1,335 | 4.78 / 1.01; waits; given up 1,244 | **3.10 / 0.80**; waits at (47.27, 52.29) from tick 998 (247 ticks with E = #4); given up 1,245 |
| #6 | 8.62 / 1.25; fires from 1,047 | 4.46 / 1.29; fires from 997 | **1.47 / 1.24**; waits 14 ticks (947–960, E = #4), then rounds the rank's north end and fires from 972 |
| Battle 39a, 24 seeds | engages as Amendment 22 | 409 waits (units 4, 6, 8); seed 3,203,386,110 #6 engages 257 | **byte-identical to M** on all 24 seeds (no terrain; the rule never fires) |
| Battles 26, 28, 29, 30, 31, 34, 35 (the ones `D-B304` moved), 40, 41; clashes `pulse_bot`, `razor_mantis` | — | 26–35 moved (§26.12) | **byte-identical to M** (0 firings) |
| Harness development 1–200, 13 families and the mirror | — | not run | **byte-identical to M** in every family (0 firings) |
| Goldens (`golden_replay_tests`, native release) | pass | moved at checkpoint index 3 (§26.12) | `golden_replay` **moved** at checkpoint index 3 (ticks 151–200); `golden_replay_orders` passes. 58 firings on 6 units of the golden's terrain scene: 39 waits (units 31, 34, 35; at most 17 consecutive firings), 19 other-side steps (item 3: units 1, 18, 34, 35; #34 walks on steadily south, 34.99, 40.95 → 35.20, 39.94) |

The other side of the rank's end is the only thing R reads, and it separates the scenes as §28.1 predicts: the rule
fires on #4's edge, against the mineral block, and nowhere in open ground. In the showcase #6, held off the shut
edge, takes the open way round the north end 25 ticks earlier than under B and 75 earlier than under M.

### 28.7 Tests (written in `WP65`; red on M where marked)

1. `horizon.rs` (**red** on M): §26.7 test 6's scene distilled to one step: a walker in `D-H7s′`'s scope north-west of
   a standing friend whose clockwise passage is closed by blocked cells within the sum of §28.4 item 2 (the block
   0.92 from the friend's centre), the counter-clockwise edge beyond the half-plane: the step is zero and `side_pref`
   unchanged (M: a clockwise step).
2. Guard: the same with the blocked cells moved to 1.25 from the friend (the walker fits): the clockwise step is taken
   as on M.
3. Guard: the same with the blocked cells on the friend's far side from the passage (the other sign of the cross
   product): the clockwise step is taken.
4. Guard: the shut edge chosen while the other side holds an admissible bearing within the half-plane whose passage is
   open: the walker steps on the other side and its side preference is set to that side.
5. Guard: the edge set by a wall shadow (no friend sets it): unchanged from M.
6. Guard: open ground (no terrain): byte-identical step to M for an attack-mover rounding a firing rank (39a's shape:
   four standing friends abreast, the walker behind the second): the clockwise flank step is taken.
7. Integration: Amendment 22's `boxed_attack_mover_tests.rs` scene (the showcase's tick-946 scene with the mineral
   cells as blocked cells, archetypes chosen by capability; `~/scratch/hz-a22b/patches/0001`), restated to this rule:
   over the 200 ticks after the third walker first fires, the fourth's walked distance is at most twice its net plus
   one body diameter (**red** on M: 16.69 walked for 0.23, §26.12).
8. Unit test (`concave.rs`): the search reports the arc end it inset from, and the interval tag finds the body that set
   it, including a merged pair of shadows where the outer body sets the end.

### 28.8 Bars (registered now, before any build; development seeds and XD only)

**Arms.** **M** = `main` at the package's base (re-measured first, S-H69); **R** = M + `D-B304′` as built. Release
tools, `~/scratch/b304-plan/scripts` and `~/scratch/hz-a22b/scripts`. Held-out sets are forbidden; XD
7,000,001–7,010,000 only on R.

1. **Showcase.** (a) B-304: no armed unit's `rock2.py` windows cover more than 100 ticks in all after tick 900, and
   no unit walks more than 10 in ticks 946–1,335 for a net under 2 (M: #8 32.74 for 0.43); (b) §18.6 item 1's run
   clause and §22.13's walk-away clause as for Amendment 22; (c) rows byte-identical to M before tick 940 (predicted
   947), the lane fight's winner, survivors and ticks M's (S-H51 if not).
2. **Battle 39a behaviour (S-H63's successor, S-H70).** On all 24 F31 seeds: no unit of 39a ever has `D-B304′` fire
   (predicted: never, no terrain); every roach's first engage tick equal to M's; seed 3,203,386,110 #6 walks round the
   rank's south end and engages at M's tick (152 on `b5332950`).
3. **Flank walks elsewhere.** In every moved matrix run, clash or harness scene, no unit waits under `D-B304′` for more
   than 50 consecutive ticks while the other side of its rank holds an open passage and leads to a firing place (the
   trace shows the wait's edge body E and its terrain contact).
4. **Matrix** (1,464 runs, F31, `Horizon`) and **clashes 1–4 and 7:** no run flagged (§19.9); no stall end where M is
   decisive; expectation misses not above M's; predicted byte-identical (battles 40 and 41, the only F31 battles with terrain, measured identical in planning); every moved run traced to a `D-B304′` firing.
5. **Battles 41, 39a, 31:** all six alive on every seed and #4's longest out-of-reach stand ≤ 25 ticks; no Roach wipe;
   0 time-outs.
6. **Harness development 1–1,000**, 13 families and the mirror: every family not worse by `rows.py` (§19.9 item 2);
   `--permute 7` H-3 0 of 14,000; XD on R, all 13 families, the same rows.
7. **`Solver`:** CS = S (the rule is `Horizon` only).
8. **Throughput:** C-0 every row ≥ 54 projected ticks per second; release bench every scenario ≥ 25.
9. **Goldens and pins:** `golden_replay` is predicted to move (planning, native release: it diverges at checkpoint
   index 3, ticks 151–200, as under `D-B304`); `golden_replay_orders` is predicted unchanged. Re-recorded once on the
   four builds with the first differing checkpoint traced to a `D-B304′` firing; every pinned checksum reproduced or
   restated with its trace; `CHECKSUM_SCHEMA_VERSION` unchanged.
10. **Tests and gate:** tests 1 and 7 red on M, all green on R; clippy, C3, C8, C10–C14 green; a verifier's package
    gate green on the final tree.

### 28.9 Stop rules (fixed in advance)

- **S-H69 (premise).** If M at the package's base (with or without `D-B303`) does not reproduce §26.2's #8 figures
  (32.74 / 0.43, order given up 1,335) and §28.6's M column for 39a, or tests 1 and 7 are not red on M, the implementer
  stops and reports.
- **S-H70 (behaviour).** A 39a seed on which any unit's first engage tick differs from M's, or a trace that shows a
  walker waiting under `D-B304′` for more than 50 consecutive ticks while the passage on its other side is open and
  leads to a firing place, or a new stall flag, or a failed bar 4–7, withholds the rule; the traces go to the
  orchestrator. Nothing is tuned: the distance stays the sum of §28.4 item 2, no constant moves.
- **S-H71 (reach).** A moved scene whose trace shows no `D-B304′` firing stops measurement until traced.
- **S-H51** carries (a lane-fight winner change goes to the owner with the take before any re-time).
- **S-H72 (scope).** A WP that finds it needs a route or aim change, the pocket's first entry (§28.4, "what it
  leaves"), a `queued` reader, or the commitment wait of `D-B304` to meet a bar stops and reports; this package is
  `D-B304′` alone.

### 28.10 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP65` | Records and the build: evidence §10.33 extended; M re-measured on the package's base (S-H69); interval tagging and the search's arc-end report; tests 1–8 (red first where marked); `D-B304′` with its rustdoc (naming §28.4 and the radius sum); arm R on bars 1–8 including `--permute 7`, XD, C-0 and the bench (S-H70, S-H71) | M | this amendment on `main`; re-measure M if Amendment 23's package lands first | per-arm table recorded; rule kept or withheld |
| `WP66` | Goldens (bar 9); `DESIGN.md` B-304 fixed with R's figures (or open with them); the storyboard take on radv if the base assault's frames (990–1,225) moved, as they are predicted to (#6 and #8 only; S-H51 if the lane fight moved); a verifier's package gate green | S | `WP65` kept | records on the branch, gate green |

New bugs take numbers from **B-305**.

### 28.11 Records, decisions and out of scope

- **`DESIGN.md` §4 (this branch):** B-304's row restated with this amendment's cause (§28.2) and planned fix; it
  stays open.
- **Decided (agent's call, charter §8):** a separating rule exists and is taken; slot reservation is not needed for
  B-304 (§28.3 item 3) and stays B-294's improvement; `D-B304` is not rebuilt in any form; the rule reads only terrain
  beyond a standing friend, since bodies hidden behind bodies move and are cast when seen; the pocket's first entry
  is left (a wall edge; a route rule's business).
- **Out of scope:** the first entry into the pocket; why a boxed attack-mover's order is given up after 10 s (`main`'s
  stall rule); B-294's slot reservation; B-300 and Q0184; B-303 (Amendment 23).
- **For the owner:** nothing. The rule removes a way a body cannot fit through and leaves every flank walk round an
  open rank end, which Q0180 (b) calls normal; a lane-fight winner change would go to the owner under S-H51.

### 28.12 As run: `WP65`–`WP66` (S-H69, the build, bars 1–10) — `D-B304′` kept (implementation agent, 2026-12-06)

Branch `hz-a24-build` from `main` `e6e01201` (`D-B295` and `D-B303` included; `D-H8` not). Evidence §10.36.
Development seeds only (the showcase's own seed, the 24 F31 seeds of every battle, clashes 1–4 and 7, harness
development 1–1,000) and XD 7,000,001–7,010,000 on R only; no held-out set was played, traced, replayed or read.
Nothing was tuned: the rule is §28.4's, the distance the sum of §28.4 item 2, no constant added.

- **S-H69 not fired.** M at `e6e01201` reproduces §26.2 and §28.6's M column exactly: the showcase's probe is
  byte-identical to `~/scratch/b304-plan/o/show-0.txt` (and to Amendment 22's M); #8 walks 32.74 for a net of 0.43 in
  ticks 946–1,335 and its order is given up at 1,335; #6 8.62 for 1.25; battle 39a's per-unit and per-tick files on
  all 24 seeds are byte-identical to the planner's `o/b39a-0/` (seed 3,203,386,110 #6 first `engaged` at tick 147, its
  first release at 150; §26.12's "152" was another trace's count of the same engagement). Tests 1 and 7 are red on M
  (test 1: a clockwise step; test 7: the fourth walker walks 16.69 for a net of 0.23, as §26.12).
- **The build** (`56fc90ec`): `FreeArcList::closest_choice` reports the arc end its bearing was inset from
  (`ArcEnd`, `ArcChoice`; `closest_angle_with_margin` is its projection), `nearest_end_on_side` is the one-sided search
  of item 3, and `HorizonScratch::interval_sources` tags each body shadow with its neighbour index under the line cap,
  so the edge body is the interval whose bound equals the arc end (`ArcEnd::is_set_by`; first in neighbour order on a
  tie; walls untagged), with no tolerance. `shut_passage_verdict` and `edge_passage_shut` in `horizon.rs` carry the
  rule: one `blocking_segments_within` query into the retained `passage_segments`, exact `i128` distance and cross
  product, shut when the contact is **strictly** nearer than r(E) + r(walker) + terrain radius (§28.2: the walker fits
  at the sum). `horizon_step` was split (`lookaheads`, `cast_body_shadows`, `boxed_step`, `turned_step`) to stay under
  100 lines; the step is otherwise bit-identical. Tests 1–6 in `horizon.rs` (scenes from #8 at tick 998 moved by an
  offset onto whole cells, the block's corner 0.918 from #4), test 7 in `crates/sim_core/tests/boxed_attack_mover_tests.rs`
  (Amendment 22's scene restated), test 8 in `concave.rs`. On M tests 1 and 4 are red (4 cannot be green on M: it
  asserts the other-side step), 2, 3, 5, 6 green; all green with the rule. The two retained buffers pushed a test's
  two-bench stack array past clippy's `large_stack_arrays` limit (`hull_turning_tests.rs`; now a `Vec`, `bf1f470a`).
- **Exact matching against the prototype's tolerance:** R is byte-identical to the planner's R
  (`~/scratch/b304-plan/o/show-3.txt`) on the showcase, so no figure differs by the matching.
- **A correction to §28.2:** the shut gap in the showcase is #4 (48.324, 51.895) to the block corner (49, 51), 1.121
  from #4's centre against the sum 1.125 (Rdbg's `C304` rows), not 0.92: the block is whole cells x ≥ 49, as in test 7.
  The rule fires there by 0.004; nothing was changed for it.

| Bar | M (`e6e01201`) | R (M + `D-B304′`) | Verdict |
|---|---|---|---|
| 1a showcase `rock2.py` after tick 900; walks > 10 for net < 2 in 946–1,335 | #6 946–1,030, #8 946–1,345; #8 32.74 / 0.43 | #8 967–998 only (32 ticks; its one entry into the pocket along a wall edge, §28.4 "what it leaves"); no unit; #8 3.10 / 0.80, #6 1.47 / 1.24 | pass |
| 1a firings, who fires | — | `D-B304′` waits: #6 ticks 947–960 (14, E = #4), #8 998–1,244 (247, E = #4); no other-side step; #6 rounds the north end and fires; #8's order given up at 1,245 (M 1,335) | — |
| 1b run clause; walk-away clause | none; none | `detour18.py` table identical to M's: none; none | pass |
| 1c rows before tick 940; lane fight | — | first differing row tick 947 (#6); only #6 and #8 differ over 1,400 ticks; lane fight t296–604, P0 4 left, as M | pass (S-H51 not reached) |
| 2 battle 39a, 24 seeds | — | per-unit and per-tick files byte-identical to M; 0 firings (Rdbg); every first engage equal; seed 3,203,386,110 #6 walks round the south end and engages at M's tick | pass |
| 3 waits > 50 ticks with an open other side leading to a firing place | — | none: no matrix run, clash or development harness scene moved; the 8 moved XD scenes have at most 6 firings each; the showcase's long wait (#8, 247) has its other side beyond the half-plane (the open north end is held by #6, three firing places for four walkers, §26.6) | pass |
| 4 `Horizon` matrix (1,464 runs) and clashes 1–4, 7 | flags 0; 1,279 / 150 / 10 / 25; misses 6 | `stall_probe` output byte-identical to M (flags 0, the same verdicts, the same 6 misses, 0 moved runs); clashes byte-identical | pass |
| 5 battles 41, 39a, 31 | 41 all six alive, #4's stands; 39a mean 8.04, no wipe; 0 time-outs | identical (battle 41 #4's stand files byte-identical on seeds 4, 7, 16, 20) | pass |
| 6 harness development 1–1,000, 13 families and the mirror; `--permute 7`; XD | — | development CSVs byte-identical to M in all 14 files; `--permute 7` H-3 0 of 14,000; XD on R: 12 families byte-identical to their last references (`hz-a18b` `KSR`; `stutter` to `D-B303`'s landed XD), `enemy-press` 8 of 10,000 scenes moved, each with `D-B304′` firings (18 in all: 13 waits, 5 other-side steps, at most 6 per scene); `rows.py`: no family worse | pass |
| 7 `Solver` | — | matrix and both clashes byte-identical to M (CS = S) | pass |
| 8 throughput | C-0 lowest row 54.4 (§10.32's M) | C-0 every row ≥ 54 (lowest showcase_canyon 54.3, +0.24 % instructions); release bench every scenario ≥ 25 (lowest showcase_canyon 51; M 52 in the same session) | pass |
| 9 goldens and pins | pass | `golden_replay` moved: per-tick checksums equal through world tick 156; at tick 157 `red_siege` entity 34, attack-moving behind entity 35 (standing, firing; a wall face 2.51 south of its centre, within the sum of the two crawlers' radii and the terrain radius, on the clockwise passage), takes the open edge on the other side; 58 firings in the fixture (39 waits of entities 31, 34, 35, at most 17 consecutive; 19 other-side steps of 1, 18, 34, 35), as the planner's; re-recorded (`aa8d3124`), green on native and `wasm32-wasip1`, debug and release; `golden_replay_orders` unchanged; `cargo test -p sim_core -p sim_fixtures --release` green, every other pin reproduces; `CHECKSUM_SCHEMA_VERSION` unchanged | pass |
| 10 tests and gate | tests 1, 7 red | all green; clippy clean; `cargo gate quick` green; the package gate is the verifier's | pass (package gate pending) |

- **Stop rules:** S-H69 not fired; S-H70 not fired (39a identical, no long wait with an open other side, no new flag,
  bars 4–7 pass); S-H71 not fired (the only moved scenes, the showcase and `golden_replay`, are traced to `D-B304′`
  firings); S-H51 not reached (the lane fight is M's); S-H72 not fired (no route, aim, `queued` or commitment change).
- **`WP66`:** the goldens above; `DESIGN.md` B-304 **fixed** with R's figures; the storyboard take on radv at
  `bf1f470a` (§10.36): complete, scene table unchanged (`assault` from frame 1,030, tick 868), captions hold, no
  re-time.
- **For the owner:** nothing (the lane fight's winner is unchanged).

## 29. Amendment 25 (planning agent, 2026-12-06) — Q0184 (b): B-300's Two Remaining Causes Traced on the `D-H8` Base; Rule `D-H9`, the Open-Side Co-Walker Yields Beside a Straight Wall, and Rule `D-H10`, a Corner Is Handed Off Only Along a Leg That Keeps Its Clearance; Two Separate Trials (`WP67`–`WP70`)

- **Author:** a planning agent for the orchestrator, from the owner's answer to Q0184 ((b): ship `D-H8` "and follow up
  with separate pre-registered trials for straight-wall pushing and bend corner-cutting"). Charter §6, full plan: each
  rule moves showcase positions, battle 40 and goldens. **Base:** `origin/main` `9e9fe2be` with `D-H8` applied from
  `~/scratch/hz-a20b/scripts/mkD.patch` (sha256 `f45cf1ee0a338312…`), the base the trials will run on; `D-H8` itself is
  being built under §24 `WP57`–`WP58` meanwhile. **Branch:** `b300-plan`.
- **Inputs:** §23 (B-300's trace, `D-H7x`, the corner-scoped probe and §23.12's choke failures), §24 (`D-H8`, its
  records §24.13), B-300's row in `DESIGN.md` §4, Q0181, Q0184, the owner's movement rules (2026-11-24, 2026-11-29:
  allies nudge an attacker only within its weapon band, Hold Position never moves, enemies never push), Q0162 (no
  fitting), the owner's 2026-11-20 note (simpler deviations allowed); `solver/horizon_pass.rs`
  (`horizon_pair_action`, `build_cached_pair_contrib`), `collision.rs`, `contact.rs` (`probe_permits`, `clearance`),
  `locomotion.rs` (`drop_passed_waypoints`, plan `2026-11-09-sc2-pathfinding` D-9 A2).
- **Evidence** (scratch, never committed; evidence §10.35): `~/scratch/b300-plan/` — `scripts/` (`mkP.py`, the
  prototype of both rules behind a switch `HZP`: 0 the base, 1 `D-H9`, 2 `D-H10`, 3 both; `mkpair.py`, a pair-level
  print; `pairattr.py`, `kinds.py`, `faceclr.py`; the Amendment 20 tools copied from `~/scratch/hz-a20b/scripts` with
  their paths changed), `bin/` (`wall_probe-P`, `movement_harness-P`, built in `~/scratch/b300-proto-wt` into
  `cargo-target/b300-proto-wt`), `assets/MD/` (`main`'s assets with `D-H8`'s catalog field), `o/MD/`, `o/P0/`–`o/P3/`
  (showcase `show.tr`, `showc.tr`, `attr.txt`, `attr_exact.txt`; battle 40 `b40.tr`, `attr40.*`; harness `harness/`).
  Development seeds only: the showcase's own seed, the 24 F31 seeds of battle 40, harness development 1–200 of six
  families. No held-out set was played, traced, replayed or read (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE,
  500,001–500,016, HZ-C2's showcase and crowd seeds); XD was not played; no full matrix was run.
- **Not reopened.** §16.1's binding constraints; the owner's movement rules; Q0164 (a); F31; §19.9's classifier; every
  rule kept so far (`D-H7t`, `D-H7s′`, `D-H7r′`, `D-B295`, `D-H8`); `D-H7x` and the corner-scoped probe stay rejected
  (§23.6, §23.12) and neither is rebuilt in any form. Amendment 24 (`D-B304′`) is independent in code (it judges edges
  in `horizon_step`; these rules touch the contact pass's friend pairs and the waypoint hand-off) and moved no wall
  contact in planning; whichever lands first, the other's base is re-measured (S-H73).

### 29.1 The base, reproduced

`9e9fe2be` + `mkD.patch` reproduces Amendment 20's arm MD (§24.13): the showcase's `WS` and `WC` rows (every body's
settled step and contact-pass result for 1,400 ticks) are byte-identical to `~/scratch/hz-a20b/o/MD/show.tr`, and so
are the contact attribution (98 contacts at eps 0.01, 61 exact touches, 67 pressed by a friend) and battle 40 (449
contacts, 311 exact, 366 pressed by a friend). The only difference is `D-B295` (Amendment 21): the `WU` rows' target
column no longer names an ended attack's target. That changes **which rows the corner-clearance tools count** (they
keep walking units with no target): site A′'s population grows from 576 to 748 unit-ticks and its median from 0.258 to
0.231 with identical positions. So every bar below is measured against the base re-measured by the package (S-H73), not
against §24.13's figures.

On this base the showcase's contacts are 66 at site A (P0's own ramp, 59 pressed by a friend), 3 at A′, 10 at B (the
plateau corner) and 19 elsewhere. Split by what is touched (the wall point is the foot of the perpendicular on an
edge, a **face**, or an edge's end, a **vertex**): 48 face contacts pressed by a friend, 26 vertex contacts pressed by
a friend, 6 onsets by the unit's own step; exact touches 43 / 16 / 2. Battle 40: 224 face presses, 165 vertex presses,
37 own-step contacts at the ramp corner.

### 29.2 Cause 1 traced: a co-walker beside it presses the wall-side body onto a straight face

**Instrument** (`mkpair.py`, prints only): every friend pair the contact pass corrects, with its normal, overlap and
shares; `pairattr.py` keeps, for each contact tick pressed by a friend, the pairs whose share moves the walker into the
wall, with the partner's place relative to the walker's own step (ahead or behind) and to the wall, and whether the
partner co-moves (the dot of the two Phase 5 steps is positive).

- **Who presses.** At site A, of the summed push into the face on the pressed walkers, **64 %** comes from co-walkers
  slightly **ahead** of the walker and on its open side, **25 %** from co-walkers behind it, **10 %** from partners that
  do not co-move. Example: #13 (radius 0.5) rides the face y = 12 from x 26.3 to 28.6 (t117–141): its partner #10
  (radius 0.375) walks 0.6–0.85 ahead of it and 0.3–0.7 to the open side, the pair overlaps by up to 0.05, and the
  50/50 share (`moving_friends_push: true`, equal `PushPriority`) moves #13 0.004–0.024 per tick into the face, while
  #13's own step returns at most 0.014 per tick towards its route (0.25 off the face). The terrain rule (B-113) refuses
  the part into the face and slides the rest along it, which is the rub.
- **Why they overlap.** Every unit of the column follows the same route, whose leg runs along the face at the route's
  offset (`D-H8`'s `r + m`); a column two or three bodies wide converges on that one line, so the bodies on the wall
  side are squeezed between their partners and the face. The correction is right to separate them; it is the
  direction of the wall-side body's share that is wrong: the wall cannot take it, and the partner has room.
- **This corrects §24.13's wording** ("the units behind push the front units back onto the wall"): the press comes
  mostly from the co-walker beside and slightly ahead, not from a file behind.
- **Why `D-H7x` and the corner probe failed, and what that leaves.** Both removed the friend's push into the wall
  (the share was lost, not given to the partner) for any friend, inside a band of the wall: the overlap then persisted
  and the crowd's push could not slide the front walker along a jamb into a gap (§23.6, §23.12: `gap` 6 → 22 and 24,
  `lanes` 4 → 107 and 95), nor could two files pass head-on in a two-diameter corridor (`hallway` 0 → 1,251). A rule for
  the straight wall must therefore (1) keep the correction (give the share to the partner instead of dropping it),
  (2) act only where the partner has room on the open side (never at a one-file choke or in a two-diameter corridor),
  (3) act only between co-walkers (two files meeting head-on still squeeze past each other against the walls), and
  (4) act only at a face the walker's leg runs along, not at the vertex its route rounds (the slide round a jamb's
  vertex is what funnels a crowd into a gap).

### 29.3 Cause 2 traced: the corner is handed off along a chord that only keeps the bare terrain radius

The trace of site B (`showc.tr` `WU` rows: position, clearance and the remaining funnel waypoints per tick):

1. **Arrival inside the leg.** On the 14-cell leg from site A to the plateau corner (26, 26) the column is two or three
   bodies wide, and its bodies spread across the route; #11 reaches (26.01, 24.88) at t257 a quarter cell (0.25) to
   the inner side of its leg, #9 likewise.
2. **The hand-off.** `drop_passed_waypoints` (plan `2026-11-09-sc2-pathfinding` D-9 A2) drops a waypoint once the unit
   is within `max(speed, 2r + WAYPOINT_HANDOFF_MARGIN)` of it (0.85 for radius 0.375) and the next waypoint is in view
   by `probe_permits`, which sweeps the disc at the **terrain radius**. #11 drops the arc's first point (25.46, 25.84)
   at about 0.65 from it, the second (25.44, 26.00) at 0.54 (t263, from (25.74, 25.55)), and the exit point
   (25.44, 26.50) at about 0.25 (from (25.59, 26.26)): each chord from where it stands to the next point is checked
   only for touching the wall, not for keeping the route's clearance, so it cuts inside the arc (clearance less the
   radius 0.01–0.04 at t265–271).
3. **The leg after the corner.** It lands beside the face x = 26 at x 25.58–25.62, while its route runs at
   x = 25.4375 (`D-H8`'s 0.5625 offset), and its next waypoint lies 8.5 cells ahead: aiming at it closes the 0.15 gap
   over the whole leg, so it walks beside the face with `g` 0.03–0.05 (#9 t271–292, #11 t265–286, #8, #5; no friend
   push). Battle 40's 37 own-step contacts at the ramp corner (44, 47) are the same hand-off.

The hand-off's view test is the place: a corner "has done its work" (D-9 A2's words) when the unit can see past it,
but the funnel built the route to pass the corner at `r + m(v)`, and the hand-off lets the unit take a chord that
passes it at `r`. Nothing else steers the unit back to the route's offset.

### 29.4 StarCraft II basis

5.0.14 data: a ground unit's mover is `CMoverAvoid` with no field but placement (`core MoverData:7`); a unit collides
with units by `Radius` and `SeparationRadius` and with terrain by `InnerRadius` (Marine 0.375, `liberty
UnitData:4837–4839`); `PushPriority` is 10 for every unit (`core UnitData:59`). Nothing in the data says which of two
co-moving allies yields beside a cliff, nor when a unit turns towards its next path point; both are engine behaviour,
and the funnel, its margins and the hand-off are this project's model of it (D-4 to D-7, D-9). Observed play (marked
so, charter §8): a group walking along a cliff compresses on its open side and slides along the cliff without
grinding into it; units round a cliff corner without hugging its far face. The wiki mirror (`~/scratch/sc2-wiki/`,
secondary) lists `CUnit`'s `PushPriority`, `SeparationRadius` and `InnerRadius` with no behaviour. So `D-H9` and
`D-H10` change no sourced value (no radius, priority, speed, or who pushes whom between sides): `D-H9` changes which of
two allies of equal priority takes a correction the wall cannot take, `D-H10` when a unit leaves a corner. Each is a
**minor difference in detail** of movement, recorded in B-300's row (charter §8), within the owner's rules (enemies,
engaged units and holders are outside both).

### 29.5 Rule `D-H9` (Horizon only): beside a straight wall, the open-side co-walker takes the correction

**Scope, per body and tick, fixed at the contact pass's start** (where Phase 5 left the body, so the pass stays
order-independent). A body is **in scope** with the wall normal `n` when all hold:

1. **Walking:** ground layer, `moving`, not `engaged`, not `holding`, not `fixed` (the owner's rules: an attacker in
   its band, a holder and any enemy pair are untouched).
2. **Near a straight face:** its nearest wall within `terrain_radius + radius × SOLVER_STEP_RADIUS_CAP` (its disc plus
   one iteration's largest step, `D-H7x`'s band) is a **face**: the wall point is the foot of the perpendicular on the
   edge, i.e. the offset from the wall point to the centre is along the edge's open-side normal `n`
   (`|cross(p − c, n)| ≤ WALL_CONTACT_TOLERANCE` and `(p − c)·n ≥ 0`). A vertex is not a face: the slide round a
   vertex is the corner's, left as it is (§29.2 item 4).
3. **Its leg runs along the face:** its route has a next waypoint `w0` and `(w0 − p)·n ≥ 0`: the leg does not close on
   the face. A leg into the face's line (a gap in it ahead) is out of scope.
4. **Room on the open side:** `probe_permits` from `p` to `p + n × (2·radius + 2·CORNER_SAFETY_MARGIN)`: another body of
   its size, with the route margin on each side, fits between it and whatever lies across. A one-file choke, a
   two-diameter corridor and a gap narrower than four radii plus the margins are out of scope by construction (`D-H8`'s
   N1 and N2 draw the same line).

**The transfer, per friend pair.** For a pair of friends that are both walking (item 1) and **co-move** (the dot of
their committed Phase 5 steps is positive), when a body in scope has a share `c_a` with a component into its face
(`c_a · n < 0`), that component `k = (c_a · n) n` is removed from its share and subtracted from the partner's
(`c_a ← c_a − k`, `c_b ← c_b − k`): the pair's relative correction is unchanged, the wall-side body is not moved into
the face, and the partner moves that much further to the open side. If both bodies are in scope (two faces), each
transfer is applied in turn; it is done once, when the pair's contribution is built (`build_cached_pair_contrib`), so
the cache (`K-1`) keeps it. Enemy pairs, pairs with a holder, an engaged body or a standing body, head-on pairs (dot ≤
0) and lateral parting impulses are unchanged; `Solver` and `Legacy` are untouched.

- **Nothing tuned.** The band is `D-H7x`'s (one iteration's largest step); the room is one body and the route margin
  twice (`D-H8`'s N2 line); "co-moving" and "along" are signs; the transfer is exact (integer, the share's own
  component). No constant is added.
- **What it forbids.** A co-walker's share pressing a walker into a straight face it walks along when the partner
  could have moved instead. **What it allows.** The crowd's push into a jamb's vertex (the slide into a gap); any push
  at a one-file choke, in a two-diameter corridor, from an oncoming friend, by an enemy, onto a holder or an attacker;
  the unit's own step towards the face; the terrain slide.
- **Mechanics.** A per-body `Option<SimVec2>` normal in `HorizonState` (retained `Vec`, cleared per tick), filled by a
  wall query in `collision.rs` for bodies of at least one active friend pair only (a `// PERFORMANCE RATIONALE:` block:
  the query costs one `wall_contact` and one `probe_permits` per such body per tick); the transfer in
  `accumulate_horizon_pair` after `build_cached_pair_contrib`, with the `FLAG_HAS_*` bits set for a share it creates.
  Typed errors are reported as `MovementInvariant` (no `unwrap_or`); `CHECKSUM_SCHEMA_VERSION` unchanged.

### 29.6 Rule `D-H10` (Horizon only): a corner is handed off only along a leg that keeps its clearance

In `drop_passed_waypoints`, under `Horizon`, when the unit would drop its first waypoint `w0` for being **near** it
(not for being **past** it: a unit pushed past its corner still never turns back, D-9 A2), the leg from where it
stands `p` to the next waypoint `w1` must also keep the clearance

`keep = min(clearance(w0), clearance(p)) − WALL_PROBE_SLACK`,

each clearance measured at the terrain radius plus `max(CORNER_SAFETY_MARGIN, cap(r))` (`cap` as `D-H8`'s, from
`open_corner_margin_permille`, so the clearance read never exceeds the most a route keeps): if `keep` exceeds the
terrain radius and the disc of radius `keep` cannot be swept from `p` to `w1` (`segment_is_passable`), the unit keeps
`w0` this tick. Otherwise the hand-off is today's.

- **What it means.** The funnel placed `w0` at the route's clearance from the corner (`r + m(v)`); the unit leaves `w0`
  for `w1` only along a chord that passes the corner no nearer than the route does, or than the unit itself already
  stands (a unit pushed close to the wall is never held back by a clearance it does not have: the rule never makes a
  hand-off harder than walking on from where it is at its own clearance). A unit inside the leg keeps aiming at the
  arc's points, which lie on the route's circle, so it returns to the route's offset round the corner and leaves the
  arc on the next leg's line.
- **Nothing tuned.** The clearance is the route's own (read at `w0`) and the body's own; the slack is the probe's;
  the read's cap is `D-H8`'s. No constant is added; integer only; two `clearance` queries and one sweep per hand-off
  candidate (a unit within the hand-off radius of its first waypoint), never per body per tick otherwise.
- **What it forbids.** The chord that cuts inside the route's circle (§29.3 item 2). **What it allows.** Every hand-off
  by `past`, every hand-off where the unit's own clearance is the smaller, the final approach to an order's goal (the
  last waypoint is not handed off), `Solver` and `Legacy` (unchanged).

### 29.7 Planning measurement (information; one run per arm, nothing iterated or tuned)

Arms on the prototype (`mkP.py`): **P0** = the base (byte-identical to MD, §29.1); **S** = `D-H9`; **C** = `D-H10`;
**SC** = both (for the order question, §29.11). The prototype's face test is `mkP.py`'s (as §29.5 item 2); the
planning tool `kinds.py` classifies a contact as a face when the offset from the wall point is axis-aligned or
diagonal within 1°, `faceclr.py` likewise (the maps' walls run that way); the build replaces both with the exact test.

| Measure (showcase unless named) | P0 | S | C | SC |
|---|---:|---:|---:|---:|
| Contacts eps 0.01 (pressed by a friend) | 98 (67) | 89 (54) | 95 (85) | **12** (8) |
| — site A / A′ / B / elsewhere | 66 / 3 / 10 / 19 | 37 / 11 / 2 / 25 | 65 / 26 / 2 / 2 | 10 / 1 / 1 / 0 |
| Exact touches; face pressed by a friend; vertex pressed by a friend; own step | 61; 43; 16; 1 | **32**; **7**; 23; 1 | 75; 55; 18; 2 | **8**; 1; 7; 0 |
| Eps 0.01: face presses by a friend / own-step contacts | 48 / 6 | **12** / 11 | 63 / **3** | 1 / 1 |
| Per unit exact touches | #5 3, #7 5, #8 2, #10 1, #12 13, #13 35, #22 2 | #6 4, #7 2, #10 9, #12 1, #13 15, #23 1 | #7 5, #8 1, #9 2, #12 13, #13 35, #23 13, #24 6 | #7 1, #13 7 |
| Face `g < 0.05` share: site A / A′ / B | 0.160 / 0.020 / 0.256 | 0.127 / 0.015 / 0.184 | 0.161 / 0.058 / **0.000** | **0.074** / 0.000 / 0.000 |
| Corner `g < 0.05` share: site A / A′ / B | 0.109 / 0.058 / 0.060 | 0.103 / 0.073 / 0.071 | 0.076 / 0.018 / 0.046 | 0.034 / 0.008 / 0.021 |
| Face `g` 10th percentile: A / A′ / B | 0.000 / 0.073 / 0.039 | 0.041 / 0.102 / 0.039 | 0.000 / 0.105 / **0.187** | 0.101 / 0.162 / 0.181 |
| Tick-0 routes summed | 1,663.77 | 1,663.77 | 1,663.62 | 1,663.62 |
| Battle 40 (24 seeds): contacts eps 0.01 / exact / pressed by a friend | 449 / 311 / 366 | **214 / 160 / 160** | **195 / 151 / 154** | 161 / 130 / 125 |
| — face presses / vertex presses / own-step contacts | 224 / 165 / 37 | **17** / 153 / 33 | 44 / 130 / **18** | 8 / 133 / 17 |
| — seeds with contacts above P0 (exact above P0) | — | 2 (2) | 3 (2) | 2 (2) |
| — result (expect tanks 2–3): seeds with 1 / 2 / 3 tanks left | 1 / 19 / 4 | 2 / 17 / 5 | 0 / 18 / 6 | — |
| Harness dev 1–200: deadlocks + give-ups `gap` / `lanes` / `corner` | 2 / 2 / 0 | 2 / **0** / 0 | **6** / 2 / 0 | — |
| — `hallway` / `corridor` / `deep-queue` | — | `hallway` 43 scenes moved, completions and path equal; `corridor`, `deep-queue` byte-identical | all three byte-identical | — |
| — `rows.py` not-worse failures | — | `fo_move_max` (largest moving friend overlap) in `gap` 0.0749 → 0.0784, `corner` 0.0563 → 0.0588, `lanes` 0.0702 → 0.0725; every other column inside P0's interval | `fo_move_max` in `gap` 0.0749 → 0.0767; `gap` deadlocks 1 → 3 (inside [0, 3]) | — |

- **Each rule touches its cause.** `D-H9` removes the face presses (showcase 48 → 12, battle 40 224 → 17) and halves the
  showcase's exact touches; the presses left at site A are at the vertices (29, 12) and (26, 12) (§29.5 item 2 leaves
  them), and the face `g < 0.05` share at site A moves little (0.160 → 0.127) because unit-ticks within 0.05 of a face
  are also the routes of corners that are not open (#12's route keeps 0.55 at (29, 12), `g` 0.05 by construction).
  `D-H10` removes the cut at site B (face `g < 0.05` 0.256 → 0, its 10th percentile 0.039 → 0.187) and halves battle 40's
  own-step contacts (37 → 18).
- **No choke deadlocks in planning.** Unlike `D-H7x` and the corner probe (§23.6, §23.12), neither rule raises `gap`'s
  or `lanes`' deadlocks beyond P0's interval on development 1–200; `hallway` moves under `D-H9` (oncoming files beside
  co-walkers) with equal completions. Both raise `fo_move_max` slightly (the partner takes a share the wall refused,
  so it overlaps its own neighbours a little more): a column (ix) of the bars, which the 1,000-scene run may fail; it
  is recorded as a prediction, and nothing is changed for it.
- **`D-H10` alone moves the order in which P1's column reaches its ramp (A′),** where #23 and #24 are then pressed onto
  the face y = 52 by co-walkers (26 contacts, 23 by friends, exact touches 61 → 75): cause 1 at another place, not a cut.
  With `D-H9` beside it (SC) the showcase's contacts fall to 12 and its exact touches to 8. This decides the order of
  the two trials (§29.11) and is a prediction for `D-H10`'s bar 3 (§29.9).

### 29.8 Tests

`D-H9` (written in `WP68`; red on the base where marked; units in `solver/horizon_pass.rs` and `collision.rs`,
integration in `crates/sim_core/tests/wall_press_tests.rs`):

1. **Red:** two walking friends co-moving along a straight wall, the wall-side one in band, the partner overlapping it
   from the open side and slightly ahead: the wall-side body's pass displacement has no component into the face
   (`≥ −WALL_CONTACT_TOLERANCE`), the partner's moves to the open side by that component, and their separation equals
   the base's to 2⁻³².
2. **Green before and after:** the same with the partner oncoming (steps' dot ≤ 0), with an enemy partner, with an
   engaged wall-side body, with a holder, with a standing partner: bit-identical to the base.
3. **Green before and after:** the same at a vertex (the wall point an edge's end), and with the leg closing on the face
   (`(w0 − p)·n < 0`): bit-identical.
4. **Green before and after:** a two-diameter corridor and a gap of width `4r + 2·CORNER_SAFETY_MARGIN − 2⁻³²` (no room):
   bit-identical; §23.6's `hallway` seed 2 and `gap` seed 70 scenes: every walker arrives.
5. **Red:** the scope's unit cases (face, vertex, leg sign, room) and the transfer's arithmetic (integer, the pair's
   relative correction preserved exactly).
6. **Green:** `solve_horizon_is_bit_identical_across_body_permutations` with a wall beside two co-walkers.
7. **Red (integration):** a column of eight armed ground units chosen from the shipped catalog by properties (smallest
   radius; no identity named, C5) walks a 4-cell ramp along its side wall: no walking body touches the face while a
   co-walker's share presses it (contact-phase displacement into the face while touching it, as §23.9 test 7).

`D-H10` (written in `WP70`; red on the base where marked; units in `locomotion.rs`, integration in
`crates/sim_core/tests/route_following_tests.rs`):

8. **Red:** a unit a quarter cell inside its leg, near a corner whose route offset is `r + m`, `m > CORNER_SAFETY_MARGIN`:
   it keeps its first waypoint while the chord to the next would pass the corner nearer than `min(clearance(w0),
   clearance(p))`, and drops it once the chord keeps it.
9. **Green before and after:** a unit pushed past its corner (`past`): handed off as on the base; a unit whose own
   clearance is the smaller: handed off as on the base; `Solver` and `Legacy`: bit-identical.
10. **Green before and after:** a one-file gap (`m = CORNER_SAFETY_MARGIN`): every walker arrives; per-tick positions
    reported against the base.
11. **Red (integration):** a column of eight armed ground units rounds a plateau corner in open ground: after the
    corner, no walking body's clearance less its terrain radius is below `CORNER_SAFETY_MARGIN` on the next leg within
    two cells of the face, and none touches.
12. Existing tests that pin the hand-off (`route_following_tests.rs`, `drop_passed_waypoints`'s units) stay green or
    are restated with their scene's clearances in the comment; each restatement listed in the handback.

### 29.9 Bars (registered now, before any build; development seeds and XD only)

**Arms.** **B** = `main` at the package's base (with `D-H8`; with `D-B304′` if it landed first), re-measured first
(S-H73); **BS** = B + `D-H9`; for the second trial **B′** = B, or BS if `D-H9` was kept, and **B′C** = B′ + `D-H10`.
Release tools, `~/scratch/b300-plan/scripts` and `~/scratch/hz-a20b/scripts` with the exact face test of §29.5
replacing `kinds.py`'s and `faceclr.py`'s heuristic (the build ships the tools' version used in the log). One run
each. Held-out sets are forbidden (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016); XD 7,000,001–7,010,000
only on a built arm.

**Common bars (both trials, each against its own reference arm):** §24.10's (i)–(vi) (matrix flags and verdicts, no
stall end where the reference is decisive, misses not above the reference's except restatements under §19.9 item 3,
every moved battle attributed; battle 41 all six alive and #4's longest out-of-reach stand ≤ 25 ticks; battle 39a no
Roach wipe; battle 31 0 time-outs; CS = S; goldens; clippy and C3, C8, C10–C14), (ix) (harness development 1–1,000, 13
families and the mirror, every family not worse by `rows.py` with `path` and `mean_done_tick`; **`gap`, `lanes`,
`corner`, `hallway`, `corridor`, `deep-queue` named**, their deadlocks and give-ups not above the reference in total
and in no family's 95 % interval; `--permute 7` H-3 0 of 14,000; XD on the built arm, the same rows), (x) (the lane
fight's winner; a change goes to the owner, S-H51), (xi) (tick-0 routes summed within 2 %; lane fight's first tick
within 2 %), (xii) (C-0 every row ≥ 54 projected ticks per second; release bench every scenario ≥ 25).

**Trial S (`D-H9`, BS against B):**

- **S1 (the cause).** Showcase contacts (eps 0.01) at a face pressed by a friend: at most half of B's in total and at
  site A; battle 40's: at most half of B's in total.
- **S2 (the look, and the rule's reach).** Showcase exact touches lower than B's in total, and contacts at eps 0.01
  lower in total. Every face press by a friend left on BS (showcase and battle 40) is traced to the condition of §29.5
  that left its pair out of scope (oncoming partner, no room, leg closing, vertex, a non-walker); one inside the scope
  is a defect of the rule and stops measurement (S-H78). Per-unit counts are reported, not barred: §24.13 showed that
  per-unit and per-seed counts move with the column's order of arrival.
- **S3 (no shift of the press to the open side).** Showcase and battle 40 contacts at vertices pressed by a friend not
  above B's by more than B's own count of face presses removed (the transfer must not move the press to a corner);
  reported per site.
- **S4 (chokes, the bars that stopped §23.12).** In harness development 1–1,000, `gap`, `lanes` and `corner`:
  deadlocks plus give-ups not above B's in total per family (B on `D-H8`'s base: §24.13's 6, 4, 0 on `9b5e8a3d`,
  re-measured); `hallway` and `corridor` byte-identical or not worse; every scene where a walker gives up or deadlocks
  on BS and not on B traced (scope fired or not; the face, the room, the partner).

**Trial C (`D-H10`, B′C against B′):**

- **C1 (the cause).** Showcase face `g < 0.05` share at site B at least halves and its 10th percentile does not fall;
  battle 40's own-step contacts at the ramp corner (44, 47) lower in total.
- **C2 (the corners).** Showcase corner `g < 0.05` share not above B′'s at sites A, A′ and B; own-step onsets at
  vertices (showcase and battle 40) lower in total.
- **C3 (the look).** Showcase exact touches lower than B′'s in total; contacts at eps 0.01 lower in total; per unit
  reported, each unit above B′ with its trace (cause 1 at a face, or a cut the rule should have refused, which stops
  measurement under S-H78).
- **C4 (chokes and arrival).** `gap`, `lanes`, `corner`: deadlocks plus give-ups not above B′'s per family; `mean_done_tick`
  and `path` not worse (the unit keeps a waypoint longer; it must not arrive later); every scene worse traced.

### 29.10 Stop rules (fixed in advance)

- **S-H73 (premise).** If the package's base does not reproduce `D-H8`'s probe arm (§29.1: `WS`/`WC` rows of the
  showcase byte-identical to `~/scratch/hz-a20b/o/MD/show.tr`, battle 40 449 / 311 / 366) — or, on a base with
  `D-B304′` or another movement package, its own figures recorded before any arm — the implementer stops and reports.
- **S-H74 (trial S probe, `WP67`).** `D-H9` is pre-registered in `WP67`'s log exactly as §29.5 words it before its
  tools are built, and run once. If it fails a common bar or S1–S4, the traces go to the orchestrator; nothing is
  tuned (no other band, room, co-moving test or share); `WP68` does not run.
- **S-H75 (trial S build).** A built `D-H9` that fails any bar is reverted; the cause stays in B-300's row.
- **S-H76 (trial C probe, `WP69`).** `D-H10` likewise, pre-registered as §29.6 words it, run once against B′. A failure
  goes to the orchestrator with its traces; nothing is tuned (no other clearance, cap or scope).
- **S-H77 (trial C build).** A built `D-H10` that fails any bar is reverted.
- **S-H78 (reach).** A family or battle predicted byte-identical that moves, or a moved scene whose trace shows no
  firing of the rule, stops measurement until traced.
- **S-H79 (owner's rules).** A WP that needs to transfer or refuse an enemy's push, to move a holder, or to change an
  engaged unit's share stops (`D-H9`'s scope excludes all three by item 1).
- **S-H51** carries (a lane-fight winner change goes to the owner with the take before any re-time); **S-H57** carries
  (CS ≠ S or a `Legacy` change stops).

### 29.11 Work packages, and the order of the two trials

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP67` | Trial S probe: records (evidence §10.35 extended); base B re-measured (S-H73); the exact face test in the tools; `PREREG.md` for S; arm BS from `mkP.py`'s `D-H9` part as §29.5 words it; every bar of §29.9 for trial S except XD, C-0 and goldens | M | this amendment on `main`; `D-H8` on `main` (`WP58`) | per-arm table recorded; probe passed, or S-H74 reported |
| `WP68` | Only after `WP67` passes: build `D-H9` (scope, transfer, retained buffer, docs and invariants of `horizon_pass.rs` and `collision.rs`), tests 1–7; every bar on the built arm with XD, C-0 and the bench (S-H75); goldens and pins once (first differing checkpoints traced to a transfer); `DESIGN.md` B-300; the storyboard take on radv with stills at site A (S-H51) | L | `WP67` passed | kept or reverted; records on the branch; a verifier's package gate green |
| `WP69` | Trial C probe on B′ (BS if `WP68` kept `D-H9`, else B): `PREREG.md` for C; arm B′C from `mkP.py`'s `D-H10` part as §29.6 words it; every bar of §29.9 for trial C except XD, C-0 and goldens | M | `WP68` kept or reverted (or `WP67` failed) | per-arm table recorded; probe passed, or S-H76 reported |
| `WP70` | Only after `WP69` passes: build `D-H10`, tests 8–12; every bar on the built arm with XD, C-0 and the bench (S-H77); goldens and pins once; `DESIGN.md` B-300 fixed or narrowed; the take with stills at site B | M | `WP69` passed | kept or reverted; records; a verifier's package gate green |

**Order.** Trial S runs first because `D-H10` alone moves the arrival order at A′ into cause 1 (§29.7: exact touches
61 → 75 on P0, 32 → 8 with `D-H9` beside it), so C's bar C3 is predicted to fail on a base without `D-H9`. That
prediction is recorded, not used to change C: if `D-H9` is withheld, `WP69` still runs once on B, and a C3 failure
attributed to cause 1 at a face goes to the orchestrator under S-H76 for the owner. The two rules share no code and
each is kept or reverted on its own bars. Whichever movement package lands meanwhile (`D-B304′`, Amendment 24) makes
the next WP re-measure its reference (S-H73). New bugs take numbers from **B-305**.

### 29.12 Records, decisions and out of scope

- **`DESIGN.md` §4:** B-300's row is not edited on this branch, because `D-H8`'s build (§24 `WP58`) is restating the
  same row now; `WP67` adds this amendment's two causes (§29.2, §29.3), the rules and the planning figures to it, on a
  base that has `WP58`'s text. B-300 stays open.
- **Decided (agent's call, charter §8):** cause 1 is the co-walker beside, not the file behind (§29.2); the rule moves
  the share to the partner rather than dropping it, and acts only where the partner has room, between co-walkers, at a
  face the leg runs along, so the three places that stopped `D-H7x` and the corner probe (one-file chokes, the jamb's
  vertex, head-on files) are outside it by construction; cause 2 is the hand-off's view test, so the rule is placed
  there, not in steering (a steering offset fights the route every tick, §24.3 item 4); the trials run S first.
- **Out of scope:** vertex presses at the corners the routes round (the corner's slide, which `D-H8` widened and which
  chokes need; §29.7 shows 16–23 exact touches left at (29, 12) and (26, 12) on S); a return-to-route steering for a
  body displaced on a long leg in open ground (no wall involved); slot or formation offsets for columns (StarCraft II's
  group moves keep offsets only outside a group's box; a separate question if the owner wants it); the corner probe
  and `D-H7x` (rejected).
- **For the owner:** nothing to decide now. Two predictions are recorded: `D-H10` alone raises the showcase's touches
  at P1's ramp by changing the order of arrival, which `D-H9` removes; and S leaves the vertex presses at (29, 12).
  If a trial fails on a recorded prediction, the orchestrator files the question then (Q0186 is the next number).

### 29.13 As run: `WP67`, trial S (`D-H9`) probed and failed under S-H74; `WP68` not run (implementation agent, 2026-12-06)

Branch `hz-a25s` from `hz-dh8-land` `ec03116d` (`main` `5919eeb3` plus `D-H8`, landed under Q0186 (a); the base has
`D-B303` and `D-B304′`, which the planning base did not). Evidence §10.38. Development seeds only (the showcase's own
seed, the 24 matrix seeds on F31, clashes 1–4 and 7, harness development 1–1,000 of the 13 families and the mirror);
no held-out set was played, traced, replayed or read; XD was not played (no arm was kept). Nothing was tuned: one run
per arm, the rule as §29.5 words it.

- **Pre-registration** (`~/scratch/hz-a25s/PREREG.md`, sha256 `f13deb1a1645d4ee…`, written 20:32, before any trial
  tool was built; the first, B's, at 20:37, BS's at 20:40): the rule as §29.5, the bars of §29.9 for trial S, and the
  readings the plan leaves open: arm BS is `mkP.py`'s rule-S part alone, always on (`scripts/mkS.py`, sha256
  `2e29bd191fd315bd…`; the switch and the rule-C part removed); the exact face test of §29.5 item 2 is computed in
  fixed point in `wall_probe.rs` (a `|F` / `|V` flag on the normal of each `WU` row, carried by `wallattr.py` as
  `kind=`) and replaces `kinds.py`'s 1° heuristic; "pressed by a friend" is `kinds.py`'s (`press-friend` or
  `pass-friend`); sites are `bars.py`'s (within 2 cells of a site's vertices).
- **S-H73 (premise), not fired.** B = `ec03116d` rebuilt: its crates differ from §24.15's arm D (`305b48ab`) only in
  the golden fixtures, and every output equals §10.37's D byte for byte (the showcase, battle 40 and battle 41 wall
  traces and their attributions, with the new face flag stripped; `attr40.seeds`, `probe.txt`, `stall.txt`, battle
  41's stands, `gap` and `corner`); its showcase `WS`/`WC` rows equal `~/scratch/hz-a20b/o/MD/show.tr` and the
  planner's P0. With the exact face test the base's figures are: showcase face presses by a friend 48 (site A 43),
  vertex presses 26 (§29.1's 48 and 26); battle 40 face presses 204, vertex presses 185, own-step contacts 40 (the
  1° heuristic gave 224 / 165 / 37). **Faithful arm:** BS's showcase `WS`/`WC` rows equal the planner's P1, and
  battle 40 gives §29.7's 214 / 160 / 160.

| Bar (BS against B) | B (`ec03116d`) | BS (B + `D-H9`) | Verdict |
|---|---|---|---|
| S1 showcase eps-0.01 face presses by a friend: total; site A | 48; 43 | 10; 10 (≤ 24; ≤ 21.5) | pass |
| S1 battle 40 face presses by a friend | 204 | 5 (≤ 102) | pass |
| S2 showcase exact touches; eps-0.01 contacts (pressed by a friend) | 61; 98 (67) | 32; 75 (34) | pass |
| — per unit exact touches (reported) | #5 3, #7 5, #8 2, #10 1, #12 13, #13 35, #22 2 | #6 4, #7 2, #10 9, #12 1, #13 15, #23 1 | — |
| S2 every face press by a friend left on BS traced to its scope condition (`s2trace.py`) | — | showcase 10: leg closing 8 (#12 t134, #13 t149–153, #4 t179–180), vertex at the pass's start 2 (#13 t154, #6 t170); battle 40 5: leg closing 3 (s19 t79–80, s33 t80), no waypoint 2 (s3203386110 t79–80); none in scope (S-H78 not fired) | pass |
| S3 vertex presses by a friend: showcase (A / A′ / B / elsewhere); battle 40 | 26 (19 / 2 / 4 / 1); 185 | 31 (21 / 7 / 2 / 1), +5 ≤ 38 face presses removed; 165 | pass |
| S4 harness `gap` / `lanes` / `corner` deadlocks + give-ups | 12 / 8 / 0 | 10 / 8 / 0 | pass |
| — scenes worse on BS than B (traced) | — | `gap` 175, 617, 720 and `lanes` 208, 488, 601 (one more deadlocked give-up each; 7 scenes better); in each the first differing tick is the first `D-H9` hand-off (50 to 2,902 hand-offs a scene) | — |
| — `hallway`; `corridor` | — | 278 scenes moved, completions 6,947 equal, `path` and `mean_done_tick` inside B's interval; byte-identical | pass |
| (ix) harness dev 1–1,000, `rows.py` (with `path`, `mean_done_tick`) | — | **`corner` M1 918 → 1,108, outside B's interval [803, 1,045]**; **`enemy-press` `fo_move_max` 0.3632 → 0.3930**; **`lanes` `fo_move_max` 0.0770 → 0.1015**; every other column of every family not worse; `arc`, `cross`, `corridor`, `hold-line`, `deep-queue`, `wedge`, `stutter`, `surround-moving` and the mirror byte-identical; moved `gap` 835, `corner` 978, `lanes` 963, `hallway` 278, `enemy-press` 168 | **fail** |
| (ix) `--permute 7`, H-3 | — | 0 of 2,000 (`arc`, `gap`; the other 12 files not run after S-H74 fired) | not completed |
| (i) matrix flags; verdicts (decisive / stall / set-up / clock) | 0; 1,279 / 150 / 10 / 25 | 0; 1,279 / 150 / 10 / 25 | pass |
| — moved battles; misses against F31 | —; 4 | battle 40 only (every seed; on each the first differing tick is at or after the first tick a body is in scope, the same tick on 19 of 24); 5: battle 40 s12 ends with 1 tank (red wins at t464; B 2 tanks at t298), no flag, inside the range `matchup_matrix.ron` already restates (red (1, 3), Amendment 18 `WP50`), so no restatement | pass |
| — battle 41 (#4 stands s4/7/16/20); 39a; 31; clashes 1–4, 7 | all six alive; mean 8.04, no wipe; 0 time-outs | byte-identical | pass |
| (v) CS = S; `Legacy` (S-H57) | — | `Solver` and `Legacy` matrices and clashes byte-identical | pass |
| (x) lane fight (S-H51) | t296–616, P0 wins, 3 left | t296–616, P0 wins, 3 left | no flip |
| (xi) tick-0 routes summed; lane fight's first tick | 1,663.77; t296 | 1,663.77; t296 | pass |

**S-H74 fired** on (ix). Two of its three failures are §29.7's recorded prediction (`fo_move_max` may rise in `gap`,
`corner`, `lanes`), met in `lanes`; the third family, `enemy-press`, and `corner`'s M1 were not predicted (the
planning run measured six families on development 1–200). Nothing was tuned (no other band, room, co-moving test or
share); `WP68` does not run, the goldens and `DESIGN.md` §5 are untouched, and B-300 stays open. The traces
(`~/scratch/hz-a25s/o/trace/`, `scripts/htrace.py` and `ovtrace.py` on a hand-off-printing harness, `BSt`, against
the base's wall-trace harness, `Bdbgh`):

- **`lanes` 852** (`n=40;r=0.5;v=0.125;s=6`, the only scene above B's 0.0770): the largest moving-friend overlap is
  0.1015 at tick 154 between #24 and #40; at tick 153 #22, the wall-side body, handed its share into the face to its
  partner #24 on every iteration (89 hand-offs involving the two in ticks 144–154), which pushed #24 into #40 on its
  open side. On B the scene's largest overlap is 0.0400. This is the predicted mechanism: the partner takes a share
  the wall refused and overlaps its own neighbour.
- **`enemy-press` 597** (`stance=idle;e=8;R=0.5;k=23;r=1;range=1;v=0.1875`, the only scene above B's 0.3632): 0.1551
  → 0.3930, `fo_rest_max` 0.0761 → 0.3494; the first differing tick, 441, is the first hand-off (#2 to #7; 84
  hand-offs on 9 ticks in the scene). The pair at the largest overlap was not traced further: the scene's bodies of
  both sides share the trace, and the stop rule ends measurement here.
- **`corner` M1** (reversal amplitude summed): 978 scenes moved, M1 up in 217 and down in 166, net +190; the largest
  rises (126: 6 → 21, 385: 17 → 28) begin at the first hand-off (ticks 138 and 74; 423 and 691 hand-offs in the
  scene). Which bodies reverse was not traced further.

So `D-H9` removes what it targets on the showcase and battle 40 (face presses 48 → 10, 204 → 5; touches 61 → 32;
every press left is outside its scope; chokes, matrix, `Solver`, `Legacy` and the lane fight held), but on the
harness the share it moves to the open-side partner raises the largest moving-friend overlap of one `lanes` scene
(traced: the partner is pushed into its own neighbour) and of one `enemy-press` scene, and the summed reversals of
`corner`, beyond B's interval. What this leaves for the
owner is the orchestrator's question.

- **The build** (`WP68`'s code, written alongside the probe's measurement in this worktree, before (ix) was read):
  `contact::straight_wall_face` (scope items 2–4, with an O(1) clearance-grid pre-check, bit-identical),
  `SimWorld::horizon_wall_faces` filling a retained `HorizonSolverScratch::wall_faces` per contact pass,
  `ContactParty::walking`, `transfer_wall_shares` in the pair contribution, and tests 1–7 of §29.8 (red with the rule
  stubbed out, green with it; test 7's scene is battle 40's terrain with the column's goal on the plateau north of the
  ramp, 24 presses without the rule, 0 with it). Its built arm SB reproduces BS byte for byte on the showcase, battle
  40 and 41 traces and the `corner` harness. It was committed (`fa7327f3`) and reverted (`b0e4ffbe`) under S-H74;
  the patch is `~/scratch/hz-a25s/patches/0001-*.patch` (sha256 `f13862f14a911a43…`). Two readings of §29.8 it
  records, for a later build: the room test sweeps with `probe_permits`'s slack (`WALL_PROBE_SLACK`) like every probe,
  so test 4's "no room" gap is `4r + 2·CORNER_SAFETY_MARGIN − 2·WALL_PROBE_SLACK`, not `− 2⁻³²`; and the faces are
  filled for every walking ground body with a waypoint, not only for bodies of an active friend pair (§29.5
  Mechanics), the clearance-grid pre-check keeping the cost to one byte read for a body in open ground.
- **Storyboard:** not taken (no arm was kept); `D-H8`'s landing also skipped its take, so the next kept movement
  package's take covers both.

### 29.14 As run: `WP69`, trial C (`D-H10`) probed and failed under S-H76; `WP70` not run (implementation agent, 2026-12-06)

Branch `hz-a25c` from `origin/main` `6e3fefb8` (`D-H8`, `D-B303`, `D-B304′`; its crates equal trial S's base
`ec03116d`). `D-H9` was withheld (§29.13; Q0187 open), so B′ = B. Evidence §10.39. Development seeds only (the
showcase's own seed, the 24 matrix seeds on F31, clashes 1–4 and 7, harness development 1–1,000 of the 13 families and
the mirror); no held-out set was played, traced, replayed or read; XD was not played (no arm was built). Nothing was
tuned: one run per arm, the rule as §29.6 words it.

- **Pre-registration** (`~/scratch/hz-a25c/PREREG.md`, sha256 `43dbc5ee5d213587…`, written before any trial tool was
  built): the rule as §29.6, the bars of §29.9 for trial C, and the readings the plan leaves open: arm C is the rule-C
  part of `mkP.py` alone, always on (`scripts/mkC.py`, sha256 `f6ae0a984b7cb9eb…`), with the clearance read's cap
  taken from the pathfinder's corner rule and floored at `CORNER_SAFETY_MARGIN` as §29.6 says (`mkP.py` read it as
  `tr / 2`, equal for the shipped 500 permille whenever `tr / 2` exceeds the margin); the clearance shares use
  `faceclr.py`'s population and boxes with the exact face test (§29.13's `|F` / `|V` flag); an own-step contact is a
  row marked `ONSET own`; battle 40's ramp corner is a wall point within 2 cells of (44, 47); C2's onsets at vertices
  are the showcase's and battle 40's summed; `--permute 7` runs last and only if no other bar has failed.
- **S-H73 (premise), not fired.** This package's B rebuild reproduces trial S's B byte for byte (showcase, battle 40
  and battle 41 wall traces, their attributions, `attr40.seeds`, the detour probe), so trial S's B outputs serve as
  the reference for the matrix, clashes, `Solver`, `Legacy` and the harness. **Faithful arm:** `mkC.py` applied to the
  planning base (`9e9fe2be` + `mkD.patch`) reproduces the planner's P2 showcase `WS`/`WC` rows byte for byte; on this
  base C's showcase leaves P2's at tick 965 (#7, the later commits `D-B303` and `D-B304′` under C's changed arrival
  order), and battle 40 gives §29.7's 195 / 151 / 154.

| Bar (C against B′ = B) | B (`6e3fefb8`) | C (B + `D-H10`) | Verdict |
|---|---|---|---|
| C1 showcase site B face `g < 0.05` share; its 10th percentile | 64/251 = 0.255; 0.039 | 0/243 = 0.000 (≤ 0.128); 0.187 | pass |
| C1 battle 40 own-step contacts at the ramp corner (44, 47) | 37 | 21 | pass |
| C2 showcase corner `g < 0.05` share at A / A′ / B | 0.104 / 0.057 / 0.065 | 0.075 / 0.019 / 0.044 | pass |
| C2 own-step onsets at vertices: showcase + battle 40 | 4 + 38 = 42 | 2 + 21 = 23 | pass |
| C3 showcase exact touches | 61 | **75** | **fail** (the prediction of §29.7, §29.11) |
| C3 showcase eps-0.01 contacts (site A / A′ / B / elsewhere) | 98 (66 / 3 / 10 / 19) | 95 (65 / 26 / 2 / 2) | pass |
| — per unit exact touches (reported) | #5 3, #7 5, #8 2, #10 1, #12 13, #13 35, #22 2 | #7 5, #8 1, #9 2, #12 13, #13 35, #23 13, #24 6 | — |
| — units above B, traced | — | #23 (11 at A′: face y = 52 and vertex (35, 52), t189–200, pressed by friends; 2 at (29, 38), t333–334, own step on an attack order chasing #10 with no route, outside the rule's reach), #24 (6 at A′, t202–208, pressed by friends), #9 (2 at vertex (35, 52), t770–771, pressed by a friend): cause 1 at P1's ramp, no cut the rule should have refused (S-H78 not fired) | — |
| C4 harness `gap` / `lanes` / `corner` deadlocks + give-ups | 12 / 8 / 0 | **14 / 10** / 0 | **fail** |
| — scenes worse on C than B (traced) | — | `gap` 113, 165, 581, 782 and `lanes` 7, 834, 871 (one more deadlocked give-up each, two in `lanes` 871; `gap` 481, 568, 738 and `lanes` 191, 595, 920 one fewer); in each the first differing tick is the first `D-H10` refusal | — |
| C4 `path`; `mean_done_tick` (`gap`, `lanes`, `corner`) | — | all six higher, all inside B's 95 % interval (`gap` 231,521 → 232,237 [226,568, 236,495]; `lanes` 270,098 → 270,993; `corner` 227,031 → 227,351) | pass (as registered) |
| (ix) harness dev 1–1,000, `rows.py` | — | **`corner` `fo_move_max` 0.1018 → 0.1191** (scene 489: #14 kept its waypoint ticks 95–102 and overlapped #13 by 0.1191 at tick 104; B's largest in the scene 0.0393); **`lanes` `fo_move_max` 0.0770 → 0.0799** (scene 537: first refusal tick 70; #16 kept its waypoint at tick 107 and overlapped #9 by 0.0799 at tick 114; B's largest in the scene 0.0398); **`gap` and `lanes` deadlocks + give-ups above B in total** (inside B's interval); every other column of every family not worse; `arc`, `cross`, `corridor`, `hold-line`, `enemy-press`, `deep-queue`, `wedge`, `hallway`, `stutter`, `surround-moving` and the mirror byte-identical; moved `gap` 954, `corner` 989, `lanes` 1,000 | **fail** |
| (ix) `--permute 7`, H-3 | — | not run (S-H76 fired first) | not run |
| (i) matrix flags; verdicts (decisive / stall / set-up / clock) | 0; 1,279 / 150 / 10 / 25 | 0; 1,279 / 150 / 10 / 25 | pass |
| — moved battles; misses against F31 | —; 4 | battle 40 only (every seed; on each the first differing tick is the first `D-H10` refusal, ticks 28–48); 3 (battle 40 s18 now inside its expectation) | pass |
| — battle 41 (#4 stands s4/7/16/20); 39a; 31; clashes 1–4, 7 | all six alive; mean 8.04, no wipe; 0 time-outs | byte-identical | pass |
| (v) CS = S; `Legacy` (S-H57) | — | `Solver` and `Legacy` matrices and clashes byte-identical | pass |
| (x) lane fight (S-H51) | t296–616, P0 wins, 3 left | t297–592, P0 wins, 5 left | no flip |
| (xi) tick-0 routes summed; lane fight's first tick | 1,663.77; t296 | 1,663.62; t297 | pass |

**S-H76 fired** on C3, C4 and (ix). C3's failure is the prediction recorded in §29.7 and §29.11: without `D-H9`,
`D-H10` changes the order in which P1's column reaches its ramp (A′: exact touches 0 → 19, contacts 3 → 26), where
co-walkers press #23 and #24 onto the face y = 52 (cause 1, not a cut). C4's and (ix)'s failures were not predicted
(the planning run's `gap` deadlocks 2 → 6 on development 1–200 lay inside P0's interval): on development 1–1,000
`gap` and `lanes` each give up one or two more scenes than B (net +2 each, inside B's interval but above B's count, which
C4 bars), and the largest moving-friend overlap of one `corner` scene and one `lanes` scene rises; in every traced
scene the first difference is the first tick the rule keeps a waypoint. Nothing was tuned (no other clearance, cap or
scope); `WP70` does not run, the goldens and `DESIGN.md` §5 are untouched, and B-300 stays open.

- **What the rule did where it aims:** at site B the cut is gone (face `g < 0.05` share 0.255 → 0, its 10th
  percentile 0.039 → 0.187), corner clearances rose at all three sites, battle 40's own-step contacts at the ramp
  corner fell 37 → 21, and battle 40's contacts 449 → 195 (exact 311 → 151); one own-step touch is left at B (#8 t287,
  vertex (26, 26)): the rule kept #8's arc point on ticks 283–287 (its own clearance falling 0.79 → 0.38 as it came in
  from inside its leg) and its step to that point, with a friend's push, closed on the vertex: a touch with the rule
  firing, not a cut it should have refused.
- **Records:** `~/scratch/hz-a25c/` (`PREREG.md`; `o/{B,C}/`: `show.tr`, `showc.tr`, `attr*.txt`, `b40.tr`,
  `attr40.*`, `cbars.txt`, `detour.md`, `stall.txt`, `smatrix/`, `lmatrix/`, `harness/`; `o/rows-harness-C.md`;
  `o/trace/` (the traced harness scenes, `Ctdbgh` with a `WT` row per refusal against `Bdbgh`); `o/Ct/` (battle 40
  and showcase with refusals); `scripts/` (`mkC.py`, `mkCt.py`, `cbars.py`, `cfirst.py`, `ctrace.sh`, `covtrace.py`);
  `patches/0001-D-H10-probe-mkC.patch` (sha256 `cc7bfc89d59a93e7…`)). No production code was written (`WP70` not
  started).
- **For the owner** (the orchestrator's question): both Amendment 25 rules remove what they target and both miss
  harness bars; C's miss of C3 is the order effect §29.7 predicted, which `D-H9` removes in planning (SC: showcase
  exact touches 8), so the two trials interact through Q0187.
- **Storyboard:** not taken (no arm was kept); the take owed for `D-H8` stays owed to the next kept movement package.

### 29.15 As run: `WP68` under Q0187 (c): `D-H9` built and measured on its remaining bars; XD and C-0 missed; reverted under S-H75 (implementation agent, 2026-12-07)

The owner answered Q0187 (c): ship `D-H9`, accepting the three development-scene misses of §29.13 under bar (ix)
(`corner` M1 918 → 1,108; `enemy-press` `fo_move_max` 0.3632 → 0.3930; `lanes` `fo_move_max` 0.0770 → 0.1015),
subject to the remaining bars: XD on the built arm, C-0 and the release bench, the goldens re-recorded once with
their first differing checkpoints traced to a `D-H9` transfer, battle restatements under §19.9 item 3, and the radv
take with stills at site A (S-H51). Any further miss stops the landing. Two further misses were found, XD `corner`
and C-0's `showcase_canyon` row, so the build is reverted under S-H75 and nothing was tuned. Evidence §10.42.

- **Base and build.** Branch `hz-dh9-land` from `origin/main` `e2e4ff9d` (crates equal to trial S's base `ec03116d`
  and to `6e3fefb8`), the patch `~/scratch/hz-a25s/patches/0001-*.patch` (sha256 `f13862f14a911a43…`) applied with
  `git am` unchanged (`0adfe6c4`), then `main` `88179b0d` merged (B-283, plan `2026-12-07-ability-no-deceleration`;
  `16a1f1ea`). Arms: **B2** = `88179b0d`; **S2** = `16a1f1ea` (B2 + `D-H9`). Release tools as §10.38.
- **The built arm reproduces trial S byte for byte.** Before the merge (`0adfe6c4`) and after it (S2): the showcase
  wall trace `show.tr` (its `WS` / `WC` rows included), `attr.txt`, `attr_exact.txt`, `sbars.txt`, battle 40's and
  41's traces, `attr40.seeds` and `attr40.all`, and the lane-fight probe equal `~/scratch/hz-a25s/o/BS/`'s; S2's
  stall matrix, clashes, battle 41's `#4` stands, the `Solver` and `Legacy` matrices and clashes, and all 14
  development harness files equal BS's. B2's equal trial S's B (`~/scratch/hz-a25s/o/B/`), so B-283 moves none of
  these. Showcase exact touches 61 → 32, eps-0.01 contacts 98 → 75, face presses by a friend 48 → 10; battle 40
  contacts 449 → 214, exact 311 → 160, face presses 204 → 5; lane fight t296–616, P0 wins with 3 left on both.

| Remaining bar (S2 against B2) | B2 (`88179b0d`) | S2 (B2 + `D-H9`) | Verdict |
|---|---|---|---|
| XD `corner` 7,000,001–7,010,000: give-ups; deadlocks; known answers | 0; 0; 10,000 [10,000, 10,000] | **2; 2; 9,998** (7,000,331 and 7,009,660, one walker each) | **fail** |
| — M1 (summed reversal amplitude) [B2's 95 % interval]; M1-hi; `path`; `mean_done_tick` | 8,458 [8,064, 8,834]; 1,952; 4,667,098; 2,288,508 | **9,920**; 1,974; 4,666,829; 2,289,126 (the last three inside) | **fail** (M1) |
| — `fo_move_max`; scenes moved | 0.1570 (7,006,755) | 0.1038 (7,002,335); 9,754 of 10,000 | pass |
| XD, the other 12 families and the mirror | — | not measured: the run stopped at the first failing family | — |
| C-0 `showcase_canyon` 400 (M Ir per tick; projected ticks per second) | 119.488; 55.3 | **128.467; 51.4** | **fail** (< 54) |
| C-0, every other row | creep 84.525 (P 66.9), power 26.982 (P 209.7), 64×64 400 79.071 (P 73.8) | creep 86.493 (P 65.4), power 25.366 (P 223.0), 64×64 400 79.328 (P 73.6); the rest within 0.9 % | pass |
| Release bench, every scenario ≥ 25 (gate lock, back to back) | lowest `showcase_canyon` 48, creep 58 | lowest `showcase_canyon` 48, creep 59 | pass |
| Goldens re-recorded once, first differing checkpoint traced | — | `golden_replay` checkpoint 7, script tick 308; `golden_replay_orders` checkpoint 13, world tick 120; each the replay's first `D-H9` hand-off | pass (reverted with the build) |
| Pinned checksums | — | `horizon_wp21_tests` `HORIZON_CORNER_CHECKSUM` (corner 7,013,232) and `HORIZON_ENEMY_PRESS_CHECKSUM` (enemy-press 311) moved, each first at the scene's first hand-off (ticks 137, 427); every other `sim_core` and `sim_fixtures` test green (153 binaries, 2,486 pass, 9 ignored) | pass (reverted with the build) |
| Battle restatements (§19.9 item 3) | misses 4 | 5: battle 40 s12 ends with 1 tank (red wins), inside the range `matchup_matrix.ron` already restates (red (1, 3)); flags 0, verdicts equal | none needed |
| (x) take on radv, lane fight (S-H51) | t296–616, P0, 3 left | complete, 1,237 frames in 171.5 s; t296–616, P0, 3 left | no flip |

- **The XD failure, traced.** Both new give-ups are `w=3;r=1` scenes (24 and 21 walkers, `v=0.1`) where one walker
  ends deadlocked; in each the first differing tick is the scene's first `D-H9` hand-off (7,000,331: tick 115, body
  22's share into its face given to body 24, 434 hand-offs on 70 ticks; 7,009,660: tick 136, body 17 to body 21, 609
  hand-offs on 84 ticks), traced with trial S's hand-off-printing harness (`BSt`) against the base's (`Bdbgh`),
  whose rows equal S2's. M1 rose in 2,003 scenes and fell in 1,638 (net +1,462): the development miss the owner
  accepted (§29.13's 217 up, 166 down), larger on XD and outside B2's interval there too. The give-ups are new: no
  `corner` scene gave up on development 1–1,000 on either arm.
- **The C-0 failure, located.** Callgrind of the `showcase_canyon` row (ticks 0–300, kept `c0/keep/`): `step_into`
  39.50 → 42.19 G instructions; the rise is inside the contact solver's own work (`solve_horizon` 15.76 → 17.75 G,
  +12.6 %; its terrain steps `horizon_terrain_step` 4.80 → 5.54 G and `terrain_step` 3.93 → 4.54 G, +15 %;
  `clearance` 3.32 → 3.79 G), while `D-H9`'s own functions (`straight_wall_face`, `horizon_wall_faces`,
  `transfer_wall_shares`) do not reach the listing. So the cost is the crowd's changed contact work in that scene
  under the transfer, not the per-pass face fill; it puts the row 2.6 projected ticks per second under the floor
  (§24.15's landing left 1.3 of headroom).
- **Reverted** in `d046700e` (S-H75): the rule, tests 1–7, the re-recorded goldens and the two re-pins.
  Patches `~/scratch/hz-dh9-land/patches/0001-*.patch` (the rule, sha256 `a862cfe3335d6297…`, the same change as
  `f13862f1…`), `0002-*.patch` (goldens, `38a751b87a487a07…`), `0003-*.patch` (pins, `659d8d0b03e13679…`).
  `main`'s crates are unchanged by this branch; B-300 stays open; `DESIGN.md` §5 is unchanged.
- **Storyboard (S-H51).** The take at `7c8b1827` (the build with goldens and pins), `with-gpu-lock`, `xvfb-run`,
  `WGPU_BACKEND=vulkan`, `VK_ICD_FILENAMES` radeon, `MESA_VK_WSI_DEBUG=sw`: complete; scene starts `clash` frame 573,
  tick 299 and `march` 993, tick 722 as §24.16; `assault` 1,037, tick 896 (main 1,033, tick 880); captions hold,
  survivors 5 / 15 as main. Site A stills `f419`, `f434`, `f554` beside §24.16's (`sheet_siteA_main_vs_dh9.png`, main
  left): the column's arrangement on the ramp differs (at `f434` it spreads to two files where main's runs single
  along the side wall); the base-assault stills `f990`–`f1225` show the same scene and survivors. No re-time.
- **Consequence for Amendment 26.** S-H80 fires: trial SC starts only on a `main` that carries `D-H9`, and this
  landing failed two of its remaining bars, so the orchestrator takes it back to the owner (Q0187's follow-up).
  `§30.3`'s premise (B9 = S9) is shown by S2 above, should the owner accept these misses too.

## 30. Amendment 26 (planning agent, 2026-12-07) — Q0187 (c): `D-H10` Judged Beside `D-H9`; One Pre-Registered Arm, Trial SC, on `main` With `D-H9` Landed (`WP71`–`WP73`)

- **Author:** a planning agent for the orchestrator, from the owner's answer to Q0187 ((c): "Ship `D-H9`, then trial
  both `D-H9` and `D-H10` together as one new pre-registered arm … Accept `D-H9`'s three development-scene misses
  (subject to the remaining extended-scene, speed, golden, and showcase bars), and judge `D-H10` only alongside
  `D-H9` (including choke give-ups)"). Charter §6, full plan: the arm moves showcase positions, battle 40, the lane
  fight's timing and goldens. **Branch:** `hz-a26-plan` from `origin/main` `53793103` (crates equal to `6e3fefb8`,
  trials S's and C's base).
- **Two packages, one order.** `D-H9` lands on its own, from `~/scratch/hz-a25s/patches/0001-*.patch` (sha256
  `f13862f14a911a43…`), under §29.9's remaining bars for trial S as the owner bound them: XD on the built arm, C-0 and
  the release bench, goldens, and the radv storyboard take with stills at site A (§29.11 `WP68`; a separate
  implementation agent, in parallel with this amendment; its record is that package's, not this one's). **This
  amendment's arm starts only once `D-H9` is on `main`** (S-H80). Its reference is `main` with `D-H9`; its arm adds
  `D-H10` and nothing else.
- **Inputs:** §29 (both rules, §29.5 and §29.6; the bars §29.9; the stop rules §29.10; the records §29.13 and §29.14),
  evidence §10.38–§10.40, Q0187 and its two updates, B-300's row in `DESIGN.md` §4, the owner's movement rules
  (2026-11-24, 2026-11-29: allies may nudge an attacker only within its weapon band; Hold Position never moves; enemies
  never push; a flank walk round one's own firing line is normal), Q0162 (no fitting to a test set), the owner's
  2026-11-20 note (simpler deviations allowed).
- **Not reopened.** Both rules stay exactly as §29.5 and §29.6 word them; `D-H10`'s code is `~/scratch/hz-a25c/
  patches/mkC.py` (sha256 `f6ae0a984b7cb9eb…`; `0001-D-H10-probe-mkC.patch`, sha256 `cc7bfc89d59a93e7…`), unchanged.
  No band, clearance, cap, scope, share or constant is changed for the pair (S-H82). §16.1's binding constraints,
  F31, §19.9's classifier, every kept rule (`D-H7t`, `D-H7s′`, `D-H7r′`, `D-B295`, `D-B303`, `D-B304′`, `D-H8`, and
  `D-H9` once landed). `D-H7x` and the corner-scoped probe stay rejected.

### 30.1 Why the pair, and what the trial must show

Trial C failed for two kinds of reason (§29.14). One was the order effect §29.7 predicted: without `D-H9`, `D-H10`
changes the order in which P1's column reaches its ramp, and co-walkers press #23 and #24 onto the face y = 52
(cause 1 at A′; showcase exact touches 61 → 75). `D-H9` is the rule against exactly that press, so with `D-H9` on
`main` that failure should not recur. The other was not predicted and is not obviously removed by `D-H9`: `D-H10`
keeps a waypoint a little longer, and in a few narrow-gap and lane scenes that turns a walker into a give-up (`gap`
12 → 14, `lanes` 8 → 10 on the base without `D-H9`), and one `corner` and one `lanes` scene reach a larger moving
overlap. The owner made the second the decisive bar: `D-H10` ships only if the pair passes, "including choke
give-ups". So the trial asks one question: **on `main` with `D-H9`, does adding `D-H10` remove the cut at the bend
and keep `D-H9`'s gains, without a single extra give-up or deadlock at a choke and without any test-scene family
getting worse than `main` with `D-H9`?** Everything else (XD, speed, goldens, the take) is asked only of a build
that passes the probe.

### 30.2 Arms and the base (registered now)

- **B9** = `main` at the package's base with `D-H9` landed (the commit that lands it, and whatever else `main` has
  then), re-measured first (S-H80). **SC** = B9 + `D-H10` (`mkC.py` applied as a scratch patch for the probe;
  the built rule for `WP72`).
- **The premise B9 must meet before any arm is run** (S-H80): its showcase `WS`/`WC` rows equal
  `~/scratch/hz-a25s/o/BS/show.tr`'s, its battle 40 gives 214 / 160 / 160 (contacts / exact / pressed by a friend),
  and its `corner` harness CSV equals `~/scratch/hz-a25s/o/BS/harness/corner.csv` (all three already shown for the
  build `fa7327f3` in §29.13 and reproduced in §30.3); its other harness families are re-run on B9 (13 families and
  the mirror, development 1–1,000) and become the reference, since §29.13 checked `SB` = `BS` on `corner` only. If
  `main` has since gained another movement package (the B-283 build of plan `2026-12-07-ability-no-deceleration` is
  in flight and predicted to move no battle; or any other), B9's figures are recorded as found before SC is run and
  every bar below is read against them, not against §30.3.
- **B** (`main` before `D-H9`, trials S's and C's reference, `~/scratch/hz-a25s/o/B/`) is reported beside B9 for the
  owner, never barred against: the owner accepted `D-H9`'s misses, so B9 is the reference of every bar.

### 30.3 Planning measurement (information; one run per arm, nothing iterated or tuned)

Run on a scratch copy (`~/scratch/hz-a26-plan/`: `o/{S9,SC}/`, `o/rows-harness-SC-vs-S9.md`,
`o/rows-harness-SC-vs-B.md`, `logs/`, `scripts/build-sc.sh`; no evidence section is written for it, this table is its
record). The scratch worktree (removed after) was `origin/main` `25168400` (crates equal to `53793103` and `6e3fefb8`)
with `D-H9`'s patch applied by `git am` (`29431bb4`), so its crates are the build `fa7327f3`'s; **S9** = that tree's
tools (the copies of trial S's `SB` binaries, `~/scratch/hz-a25s/bin/*-SB`), **SC** = that tree plus `mkC.py` (tools
built into `cargo-target/hz-a26-plan`, removed after; the binaries are kept in `bin/`). Scripts are §10.39's
(`~/scratch/hz-a25c/scripts`, paths changed). Development seeds only: the showcase's own seed, the 24 F31 seeds of
every battle (`Horizon` only), harness development 1–1,000 of the 13 families and the mirror. No held-out set (HZ-A,
HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016) and no XD was played. S9's showcase `WS`/`WC` rows, `attr40.seeds`
and `probe.txt` equal `~/scratch/hz-a25s/o/BS/` byte for byte, so BS's harness CSVs stand for S9's below. SC's
showcase `WS`/`WC` rows equal §29.7's planning arm SC (`~/scratch/b300-plan/o/P3/show.tr`) byte for byte and its
battle 40 gives §29.7's 161 / 130 / 125, so the prototype, the scratch patches and this base agree.

| Measure (showcase unless named) | B (old `main`, information) | S9 (= B9) | SC |
|---|---:|---:|---:|
| Contacts eps 0.01 (pressed by a friend) | 98 (67) | 75 (34) | **12** (7) |
| — site A / A′ / B / elsewhere | 66 / 3 / 10 / 19 | 37 / 11 / 2 / 25 | 10 / 1 / 1 / 0 |
| Exact touches; at site A′ | 61; 0 | 32; 6 | **8**; 0 |
| — per unit | #5 3, #7 5, #8 2, #10 1, #12 13, #13 35, #22 2 | #6 4, #7 2, #10 9, #12 1, #13 15, #23 1 | #7 1 (B), #13 7 (A's vertices) |
| Eps 0.01: face presses by a friend / vertex presses by a friend | 48 / 26 | 10 / 31 | 0 / 9 |
| Site B face `g < 0.05` share; its 10th percentile | 0.255; 0.039 | 0.189 (49/259); 0.038 | **0.000** (0/224); 0.181 |
| Corner `g < 0.05` share: A / A′ / B | 0.104 / 0.057 / 0.065 | 0.096 / 0.072 / 0.068 | 0.032 / 0.008 / 0.020 |
| Own-step contacts at vertices, showcase + battle 40 | 4 + 38 = 42 | 7 + 34 = 41 | 0 + 20 = 20 |
| Battle 40 (24 seeds): contacts / exact / pressed by a friend | 449 / 311 / 366 | 214 / 160 / 160 | 161 / 130 / 125 |
| — face presses / vertex presses by a friend; own-step at the ramp corner (44, 47) | 204 / 185; 37 | 5 / 165; 34 | 0 / 141; 20 |
| — seeds ending with 1 tank (expectation 2–3); matrix misses | s18; 4 | s12, s18; 5 | s12 (t410), s13 (t465); 5 |
| Matrix (`Horizon`, every battle, 24 seeds): flags; verdicts | 0; 1,279 / 150 / 10 / 25 | equal | equal; only battle 40 moved |
| Lane fight (S-H51) | t296–616, P0, 3 left | t296–616, P0, 3 left | t298–649, P0, 3 left |
| Tick-0 routes summed | 1,663.77 | 1,663.77 | 1,663.61 |
| Harness dev 1–1,000: deadlocks + give-ups `gap` / `lanes` / `corner` | 12 / 8 / 0 | 10 / 8 / 0 | **8 / 6 / 0** |
| — scenes newly giving up on SC (better) | — | — | `gap` 782 (325, 720); `lanes` 818, 871, 920 (208, 242, 488, 601); `corner` none |
| — `fo_move_max` `gap` / `lanes` / `corner` / `enemy-press` | 0.1071 / 0.0770 / 0.1018 / 0.3632 | 0.1029 / 0.1015 / 0.0654 / 0.3930 | 0.1007 / 0.0920 / **0.0722** / 0.3930 |
| — `corner` M1; M1-hi (S9's 95 % interval) | 918; 183 | 1,108; 209 | 1,140 [966, 1,270]; 232 [175, 244] |
| — `mean_done_tick` `gap` / `lanes` / `corner` | 231,520.7 / 270,097.9 / 227,030.6 | 232,075.0 / 270,575.8 / 227,315.2 | 232,691.1 / 271,537.9 / 227,723.2 (each inside S9's interval) |
| — `rows.py` against S9 | — | — | **`corner` `fo_move_max` 0.0654 → 0.0722** (scene 72, `w=2;r=0.5625;n=22;v=0.1875`: S9 0.0393; next 844, 0.0707, S9 0.0310); every other column of every family not worse; moved `gap` 954, `corner` 989, `lanes` 1,000; the 10 other families and the mirror byte-identical to S9 (`hallway`, `corridor`, `enemy-press` included) |
| — `rows.py` against B (information) | — | — | `corner` M1 and M1-hi, `enemy-press` and `lanes` `fo_move_max` (`D-H9`'s accepted misses, `lanes` lower than S9's) |

- **The pair does what both trials aimed at.** With `D-H9` on the base, `D-H10`'s order effect at A′ is gone (exact
  touches there 6 → 0, contacts 11 → 1), the cut at B is gone (face `g < 0.05` 0.189 → 0), every face press by a
  friend is gone on the showcase and battle 40, and the showcase's exact touches fall 32 → 8, all eight at vertices
  pressed by a friend (#13 at A's jambs (29, 12) and (26, 12), #7 at B): the vertex slides §29.12 leaves out of scope.
- **Chokes.** Unlike trial C on the base without `D-H9`, the pair's chokes improve in total (`gap` 10 → 8, `lanes`
  8 → 6), though four scenes newly give up (one in `gap`, three in `lanes`) while six improve; the trial traces each.
- **One column misses.** The largest moving-friend overlap in `corner` rises above S9's (0.0654 → 0.0722, two
  scenes above S9's largest), still below old `main`'s 0.1018 and trial C's 0.1191; the mechanism is trial C's (a
  unit that keeps its waypoint closes on the friend ahead), not traced here. Under `rows.py`'s strict maximum this
  fails (ix) against B9. It is registered as a predicted miss in §30.4, not used to change any bar or the rule.
- **Not measured in planning:** `Solver` and `Legacy` matrices, clashes, battle 41's stands, `--permute 7`, XD, C-0,
  the bench, goldens. Trials S and C each left `Solver`, `Legacy`, clashes and battles 41, 39a and 31 byte-identical,
  and both rules act only under `Horizon`; the prediction is the same for the pair.

### 30.4 Bars (registered now, before any trial tool is built; development seeds, and XD on the built arm only)

Release tools; one run per arm; the tools of §10.39 with the exact face test (§29.13: `wall_probe.rs`'s `|F` / `|V`
flag); `sbars.py` for the contact splits, `cbars.py` for the clearance shares, `rows.py` (with `path` and
`mean_done_tick`) for the harness. Every bar is **SC against B9**. Each carries its prediction from §30.3; "predicted
miss" means the planning run already misses it, which does not change the bar (Q0162) and is the risk the
orchestrator weighs before starting `WP71` (§30.9).

**The hard bar (the owner's):**

- **SC0 (chokes).** Harness development 1–1,000: in each of `gap`, `lanes` and `corner`, deadlocks plus give-ups not
  above B9's, per family, whatever the bootstrap interval says (an increase inside B9's interval fails, as trial C's
  did); in `hallway` and `corridor` byte-identical or not worse by `rows.py`. Every scene where a walker gives up or
  deadlocks on SC and not on B9 is traced to the first `D-H10` refusal (scope fired, the clearance, the waypoint held,
  the partner), and so is every scene that improves. *Prediction:* B9 10 / 8 / 0 → SC 8 / 6 / 0; four scenes newly
  give up (`gap` 782; `lanes` 818, 871, 920) and six improve (`gap` 325, 720; `lanes` 208, 242, 488, 601); `hallway`
  and `corridor` byte-identical to B9. **Pass**, with the four scenes to trace.

**The cause, and that `D-H9`'s gains are kept:**

- **SC1 (the bend).** Showcase face `g < 0.05` share at site B at most half of B9's, its 10th percentile not lower;
  battle 40's own-step contacts at the ramp corner (44, 47) lower than B9's. *Prediction:* 0.189 → 0.000, 10th
  percentile 0.038 → 0.181; 34 → 20. Pass.
- **SC2 (the corners).** Showcase corner (vertex) `g < 0.05` share not above B9's at each of A, A′ and B; own-step
  contacts at vertices, showcase and battle 40 summed, lower than B9's. *Prediction:* 0.096 / 0.072 / 0.068 → 0.032 /
  0.008 / 0.020; 41 → 20. Pass.
- **SC3 (`D-H9` kept).** Showcase and battle 40 face contacts pressed by a friend not above B9's (10; 5), and every
  one left on SC traced to the §29.5 condition that left its pair out of scope (one in scope stops, S-H78); vertex
  presses by a friend not above B9's (showcase 31, battle 40 165). *Prediction:* 10 → 0; 5 → 0; vertex 31 → 9,
  165 → 141. Pass.

**The look (what the owner sees in the showcase):**

- **SC4 (exact touches).** Showcase exact touches at most half of B9's in total (32, so ≤ 16), and at site A′ not
  above B9's (6): the order effect that sank trial C's C3 must not return. Eps-0.01 contacts lower than B9's (75).
  Per unit reported; each unit above B9 traced (cause 1 at a face in `D-H9`'s scope stops under S-H78; a cut the rule
  should have refused stops likewise). *Prediction:* 32 → **8** (planning's figure for the pair; #13 7 at site A's
  vertices (29, 12) and (26, 12), #7 1 at B), A′ 6 → 0, eps 75 → 12. Pass.
- **SC5 (battle 40's wall).** Battle 40 contacts at eps 0.01 and exact touches not above B9's in total.
  *Prediction:* 214 → 161; 160 → 130. Pass.

**Common bars (§29.9's, against B9; "no test-scene family worse" relative to B9, not to old `main`):**

- **(i)–(vi)** of §24.10: matrix flags 0 and verdicts equal; no stall end where B9 is decisive; misses not above B9's
  except restatements under §19.9 item 3; every moved battle attributed (first differing tick at or after the first
  `D-H10` refusal); battle 41 all six alive and #4's longest out-of-reach stand ≤ 25 ticks; battle 39a no Roach wipe;
  battle 31 0 time-outs; CS = S and `Legacy` unchanged (S-H57); goldens (built arm); clippy and C3, C8, C10–C14
  (built arm). *Prediction:* flags 0, verdicts 1,279 / 150 / 10 / 25 equal; only battle 40 moves; its seeds below
  the expectation change from s12 and s18 (B9) to s12 and s13 (SC, red wins with 1 tank at t410 and t465), so the
  count of misses is B9's (5) and s13 is a new miss to attribute; whether s13's count lies inside the range
  `matchup_matrix.ron` restates for battle 40 (red (1, 3), Amendment 18 `WP50`) is read, not assumed. Pass on the
  count; s13 is the one battle reading to watch.
- **(ix)** harness development 1–1,000, 13 families and the mirror, every family not worse than B9 by `rows.py` (the
  bootstrap interval for the totals, and the strict largest moving-friend overlap `fo_move_max`), `gap`, `lanes`,
  `corner`, `hallway`, `corridor`, `deep-queue` named; `--permute 7` H-3 0 of 14,000, run last and only if no other
  probe bar has failed; XD on the built arm (below). *Prediction:* **one predicted miss, `corner`'s
  `fo_move_max` 0.0654 → 0.0722** (scene 72; still below old `main`'s 0.1018); every other column of every family
  not worse than B9 (`gap`, `lanes`, `corner` totals, M1, `path` and `mean_done_tick` inside B9's intervals); the 10
  families other than `gap`, `lanes` and `corner`, and the mirror, byte-identical to B9; `lanes`' largest overlap
  0.1015 → 0.0920 and `gap`'s 0.1029 → 0.1007 fall. `--permute 7`: not reached if the miss is confirmed (S-H82).
- **(x)** the lane fight's winner (S-H51; a change goes to the owner with the take before any re-time).
  *Prediction:* B9 t296–616, P0 wins, 3 left → SC t298–649, P0 wins, 3 left. No flip.
- **(xi)** tick-0 routes summed within 2 % of B9's; the lane fight's first tick within 2 %. *Prediction:* 1,663.77 →
  1,663.61; t296 → t298. Pass.
- **(xii)** (built arm) C-0 every row ≥ 54 projected ticks per second; the release bench every scenario ≥ 25 (charter
  §3.1). *Prediction:* not measured (no built arm); expected to pass: `D-H10` adds two `clearance` reads and one sweep
  per hand-off candidate only (§29.6); B9's figures are `D-H9`'s landing record.
- **XD (built arm only).** 7,000,001–7,010,000, the 13 families and the mirror, SC's build against B9's XD CSVs
  (those of `D-H9`'s landing if B9's crates equal the build it measured, else re-run on B9): every family not worse by
  `rows.py`, and in `gap`, `lanes` and `corner` deadlocks plus give-ups not above B9's (SC0's rule on XD).
  *Prediction:* not measured (no built arm); the development run's direction says `corner`'s and `lanes`'
  `fo_move_max` are the columns at risk (§29.14 and §30.3), and XD's 10,000 scenes per family make a single scene
  above B9's largest overlap more likely, not less (`D-H8`'s fourth miss was exactly that, §24.14).

### 30.5 Stop rules (fixed in advance)

- **S-H80 (premise).** `WP71` starts only on a `main` that carries `D-H9`. If `D-H9`'s landing fails one of its
  remaining bars and is reverted, this trial does not run: the owner's answer judges `D-H10` only beside `D-H9`, so
  the orchestrator takes it back to the owner. If B9 does not reproduce §30.2's premise (or, on a base with another
  movement package, its own figures are not recorded before any SC run), the implementer stops and reports.
- **S-H81 (probe before build).** `PREREG.md` (this section's bars, the rule as §29.6 words it, the tools' readings)
  is written and hashed before any trial tool is built; B9 is measured, then SC; **every probe bar is read and its
  verdict written in the log before any production code of `D-H10` is written or any `WP72` branch exists.** Trial S
  wrote its build alongside the probe's measurement, before (ix) was read (§29.13, "The build"); that is not repeated.
- **S-H82 (probe result).** If SC fails any probe bar, `WP72` does not run and the traces go to the orchestrator for
  the owner, whether or not the miss was predicted in §30.4: a predicted miss is a known risk, not a pass. Nothing is
  tuned (no other clearance, cap, slack or scope; no change to `D-H9`). A predicted miss does not stop measurement:
  the probe's other bars are still measured and reported, so the owner decides on the whole table (trial S stopped
  before its other bars, which left Q0187 with less to decide on). An **unpredicted** miss stops measurement at once
  (as S-H74 and S-H76); `--permute 7` runs only if no bar has failed.
- **S-H83 (build).** The built `D-H10` must reproduce SC byte for byte on the showcase and battle 40 wall traces and
  on `gap`, `lanes` and `corner` development 1–1,000 before XD, C-0 or the bench is run; a difference stops until
  traced. A built `D-H10` that fails any bar (XD, C-0, the bench, goldens, the take's winner) is reverted; `D-H9`
  stays on `main` either way.
- **S-H78 (reach)** carries: a family or battle predicted byte-identical (§30.3: every family but `gap`, `corner`,
  `lanes`; every battle but 40) that moves, or a moved scene whose trace shows no `D-H10` refusal, stops measurement
  until traced.
- **S-H79 (the owner's rules)** carries: a WP that would move a holder, let an enemy push, change an attacker's share
  outside its weapon band, or keep a waypoint for an engaged unit stops. `D-H10` acts only on a walking unit's
  waypoint hand-off under `Horizon`; `D-H9`'s scope already excludes enemies, holders and engaged units. A flank walk
  round one's own firing line is normal and not a failure of any bar.
- **S-H51** (a lane-fight winner change goes to the owner with the take before any re-time) and **S-H57** (CS ≠ S or
  a `Legacy` change stops) carry.
- **Held-out sets are forbidden** throughout (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016, HZ-C2's
  showcase and crowd seeds); XD 7,000,001–7,010,000 is played only on the built arm, only for the XD bar; no figure
  of this amendment may be changed to make a bar pass (Q0162).

### 30.6 Tests (`WP72`)

§29.8's `D-H10` tests 8–12, unchanged in intent, in `locomotion.rs` (units) and
`crates/sim_core/tests/route_following_tests.rs` (integration), red on B9 where marked; `D-H9`'s tests 1–7
(`wall_press_tests.rs` and the units landed with it) stay green unchanged. One test is added for the pair:

13. **Red (integration, on B9):** in `wall_press_tests.rs`, a column of eight armed ground units chosen from the
    shipped catalog by properties (smallest radius; no identity named, C5) walks along a straight wall and then rounds
    an open plateau corner (battle 40's terrain, as §29.13's test 7): no walking body's contact-phase displacement
    goes into a face it walks along while touching it (`D-H9`), and after the corner no walking body's clearance less
    its terrain radius falls below `CORNER_SAFETY_MARGIN` within two cells of the next face, nor touches (`D-H10`).
    Red on B9 by the second clause only.

### 30.7 Goldens, the take and `DESIGN.md`

- **Goldens.** `D-H10` acts on every walking unit's hand-off under `Horizon`, so `golden_replay` is predicted to move
  (as `D-H8`'s did at script tick 5, §10.37): re-recorded once in `WP72`, with a scratch per-tick dump
  (`mkgolden_dh8.py`'s) tracing the first differing checkpoint to a `D-H10` refusal; `golden_replay_orders` reproduced
  or restated with its reason; green on native debug and release and `wasm32-wasip1` debug and release.
  `CHECKSUM_SCHEMA_VERSION` unchanged (no state, no field).
- **The take (S-H51).** `showcase take --take battle` on radv (the physical GPU, `with-gpu-lock` per command,
  `WGPU_BACKEND=vulkan` and `VK_ICD_FILENAMES` radeon, as §10.40), with stills at sites A, A′ and B on the frames of
  §10.40 and the ticks where §30.3's showcase changes most (site B ticks 257–292, A′ 189–208), and a side-by-side
  sheet against `D-H9`'s landing take. The winner is checked against (x); a change goes to the owner before any
  re-time.
- **`DESIGN.md` §4, B-300.** `WP71` adds this amendment's probe figures to the row on a base that has `D-H9`'s landing
  text. If `WP72` keeps `D-H10`, the row is marked **fixed** by `D-H8`, `D-H9` and `D-H10`, with what is left
  recorded as a minor difference of detail (charter §8): the vertex presses at the jambs of the ramps the routes round
  (§29.12's out of scope; showcase 8 exact touches, all at vertices), which are the slides chokes need. If SC fails,
  the row stays open, narrowed to cause 2 (the chord at the bend) and the pair's figures, and the question goes to the
  owner. New bugs found on the way take numbers from **B-306**.

### 30.8 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP71` | Trial SC probe. Records (evidence, the next free §10 section: `D-H9`'s landing takes one); B9 re-measured (S-H80), the 13 families and the mirror on development 1–1,000 included; `PREREG.md` written and hashed first (S-H81); arm SC = B9 + `mkC.py`; every bar of §30.4 except XD, C-0, the bench and goldens, `--permute 7` last; verdicts written before any production code (S-H81); `DESIGN.md` B-300 figures | M | this amendment on `main`; `D-H9` landed on `main` | per-arm table recorded; probe passed, or S-H82 reported to the orchestrator |
| `WP72` | Only after `WP71` passed: build `D-H10` (§29.6, `locomotion.rs` `drop_passed_waypoints`; docs and invariants; no `unwrap`; typed errors as `MovementInvariant`), tests 8–13; the built arm reproduces SC (S-H83); XD, C-0 and the bench; goldens re-recorded once | M | `WP71` passed | kept or reverted; a verifier's package gate green |
| `WP73` | Only if `WP72` kept `D-H10`: the take on radv with stills at A, A′ and B (§30.7); `DESIGN.md` B-300 fixed (or narrowed); plan as-run section and evidence | S | `WP72` kept | take recorded; B-300's row final; records on the branch |

### 30.9 Risks, decisions and out of scope

- **Predicted to fail as registered.** The planning run (§30.3) is the probe's arm in all but name: if B9's
  crates equal `fa7327f3`'s (what `D-H9`'s landing should give), `WP71` will reproduce it byte for byte, and then SC
  fails (ix) on `corner`'s `fo_move_max` (0.0654 → 0.0722) and `WP72` does not run (S-H82). Every other bar measured
  in planning passes, the owner's hard bar (SC0) included. The orchestrator can therefore put the one predicted miss
  to the owner before `WP71` is spent, with this table; this amendment does not change the bar to pass it (Q0162).
  If the owner accepts that miss in advance, it is recorded in `WP71`'s `PREREG.md` as the single accepted
  exception, by value (scene 72 at 0.0722, no other scene above 0.0654), and any other miss still stops.
- **Other risks.** (1) **XD on the built arm**: one scene in 10,000 above B9's largest overlap fails, as `D-H8`'s
  fourth bar did; `corner` and `lanes` are the families at risk. (2) **Battle 40 s13** becomes a 1-tank seed while s18
  recovers: the miss count holds but s13 must be attributed (S-H78 if its first difference is not a refusal). (3)
  **Base drift**: a movement package that lands between this amendment and `WP71` (the B-283 build is in flight)
  changes B9; S-H80 re-measures, and §30.3's figures stop being exact predictions. (4) **C-0**: not measured for the
  pair; the lowest row has 1.3 projected ticks per second of headroom (55.3 on `D-H8`'s landing), and `D-H10`'s cost
  is per hand-off candidate only. (5) **Goldens** move and are re-recorded once; a `wasm32-wasip1` mismatch stops.
- **Decided (agent's call, charter §8):** the reference is B9, not old `main`, for every bar (the owner accepted
  `D-H9`'s misses, so measuring `D-H10` against a tree without `D-H9` would charge it with `D-H9`'s accepted
  changes, and would hide the overlaps `D-H10` adds on top); SC0 counts a choke increase inside the interval as a
  failure (the owner's "including choke give-ups"); SC4's showcase bar is half of B9's touches and no rise at A′,
  not the planning figure 8 (a bar is a judgement of what the rule must do, not a copy of a measurement); a predicted
  miss does not stop the probe's measurement but does stop the build (S-H82).
- **Out of scope:** any change to `D-H9` or `D-H10`, a variant of either (Q0187's option (c) of the first round was not
  chosen); vertex presses at the jambs (§29.12); a return-to-route steering in open ground; XD or held-out sets in
  planning.
- **For the owner:** nothing to decide now. If the probe misses a bar, predicted or not, the orchestrator files the
  question with the whole table (the next free number at that time).

## 31. Amendment 27 (planning agent, 2026-12-07) — B-294 Measured on Today's `main` and Separated: the Held Target Released When It Leaves Scan Range (Rule `D-H11`, StarCraft II's Keep for a Ranged Chase) and the Walk Round a Deep Rank to a Receding Slot (Rule `D-H12`, a Ranged Chase Whose Target Needs a Detour Takes an Enemy It Can Approach Directly); Two Pre-registered Trials (`WP74`–`WP77`)

- **Author:** a planning agent for the orchestrator. Charter §6, full plan: both rules move battle outcomes, goldens
  and the showcase. **Planning base:** `001dd12a` (crates of `84374751`: `D-H7t`, `D-H7s′`, `D-H7r′`, `D-B295`,
  `D-B303`, `D-B304′`, `D-H8` kept; `D-H9` and `D-H10` not on `main`); every figure of §31.1–§31.6 is a planning
  figure on that base. **Trial base and sequencing:** Q0187 is answered (c): `D-H9` lands on `main` next, then trial SC
  (Amendment 26, §30: `D-H10` judged beside `D-H9`) runs. Trial K's base is therefore `main` after `D-H9`, and after
  `D-H10` as well if trial SC keeps it, re-measured under S-H84 before any arm; **trial K's probe (`WP74`) starts only
  after trial SC's outcome is recorded** (§30's `WP71`–`WP73` kept or withheld), so the two trials never share a moving
  base. **Branch:** `b294-plan`.
- **Inputs:** B-294's row and those of B-13, B-292, B-293 and B-296 in `DESIGN.md` §4; §19.3, §19.7, §20.3, §20.11,
  §21 (Amendment 17: the three mechanisms, `D-H7w` and its revert under S-H38), §22 (Amendment 18: the step rule U,
  the slot rule X, the reservation V, Q0180 (b) and the restated pursuit clause §22.13), §26.1 and §26.11 (B-293 not
  reproduced); Q0164 (a), Q0180 (b); the owner's movement rules (2026-11-24: a matchup shift from better movement is
  restated, a bug only when behaviour is broken; 2026-11-29: allies may nudge attackers only within their weapon
  band, Hold Position never moves, enemies never push); Q0162 (no fitting); the owner's 2026-11-20 note (survey first,
  simpler deviations allowed); `target_acquisition.rs` (`decide_acquisition`, `D-H7e`), `movement/frontier.rs`
  (`frontier_aim`, `commits_to_current_target`, `collect_spillover_specs`, `spill_candidate_replaces`),
  `movement/locomotion.rs` (`apply_horizon_frontier`, the chase step), `movement/horizon.rs` (`horizon_step`).
- **Evidence** (scratch, never committed; evidence §10.41): `~/scratch/b294-plan/` — `scripts/` (`b294_probe.rs`, a
  `sim_core` example run only from scratch: per armed mobile unit, every pursuit of a live target beyond weapon reach
  as an episode (walked, net gain on the target, away-projection of its own steps, the frontier slot's offset round
  the ring from the unit's own bearing read from `MovementMemory::slot`, the share of ticks behind its own firing
  line, how it ended) and every switch between two live out-of-reach targets, with the two excesses beyond reach,
  whether it returns to a target held within the last 25 ticks (a flip-flop; the stall classifier's `T` window) and
  the switching unit's weapon class; `mkdbg.py` (prints only: the frontier's aim, the chase's waypoint, the horizon
  step's goal, desired and chosen bearings and turn limit, and the source of every switch, acquisition or spill-over);
  `mkproto.py` (the prototypes of §31.6); `build.sh`, `measure.sh`, `chain.sh`, `detour_arms.sh`, `reprobe.sh`,
  `table.py`, `sum.py`, `swr.py`, `ffkind.py`, `matsum.py`), `bin/` (`b294_probe-<arm>`, `b294_stall_probe-<arm>`
  (Amendment 25's `stall_probe.rs`, the registered classifier of §19.9), `matchup_trace-<arm>`,
  `b294_detour_probe-<arm>` for M, Kr and GsKr), `o/<arm>/` (`show.txt`, `matrix.txt`, `stall.txt`, `cstall.txt`,
  `b41_<seed>.rs`; `probe.txt` and `detour.md` from `detour_arms.sh` for Kr and GsKr), `o/M_detour.md` (`detour18.py`
  on `main`), `o/dbg31_8.err`, `o/dbg_show20.err` (the traces of §31.2). Probe binaries were built in the scratch
  worktree `~/scratch/b294-plan/wt` into `cargo-target/b294-plan-wt` (`b294_probe-M` in this branch's worktree into
  `cargo-target/b294-plan`); no probe code is in any commit. **Development seeds only:** the showcase skirmish (its
  own seed), the matrix's 24 development seeds (the tree's fixture, which is F31 with Amendment 18's restated
  expectations), clashes 1–4 and 7 of both units. **No held-out set was played, traced, replayed or read** (HZ-A,
  HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016, HZ-C2's showcase and crowd seeds); XD was not played; no harness
  family was run (the families either rule can reach are named in §31.10 (ii)).
- **Not reopened.** §16.1's binding constraints; the owner's movement rules; Q0164 (a) (no friend is pressed);
  Q0180 (b) (a pursuer's flank walk round the end of its own firing line is normal and is not counted by the demo
  check; §22.13's restated clause stands); §19.9's stall classifier as registered; every rule kept so far; the
  rejected steering and slot rules (`D-H7u` and U2, `D-H7q`, X, V; §19.3, §22.3, §22.5, §22.12), none rebuilt in any
  form.

### 31.1 The base, measured (arm M; the planning base)

`main` `001dd12a`, one run per measure, development seeds (planning figures; the trial base of §31.10 is re-measured):

- **Showcase** (`b294_detour_probe-M` with `detour18.py`, §22.13's tools). Lane fight t296–616, P0 wins with 3 left
  (as §24.15). The restated walk-away clause: none over. **The run clause** (`analyze.py`, 8 ticks, 1.0 away; §18.6
  item 1, barred for every armed unit, pursuing or not) **finds one run**: P1 pulse bot #20, ticks 443–464, 1.23 away,
  front order `AttackTarget` on #11, a pursuit out of reach. It is `D-H8`'s: the same file on `D-H8`'s own probe arm
  (`~/scratch/hz-dh8b/o/MD/detour.md`), on its landing arm (`~/scratch/hz-dh8-land/o/D/`) and on Amendment 25's base
  (`~/scratch/hz-a25s/o/B/`) shows it, and both arms without `D-H8` show none; §24.14 and §24.15 reported the lane
  fight but not this clause, so the run has been on `main` unrecorded since `D-H8` landed. Pursuits out of reach,
  reported not barred: #20 1.94, #10 0.60, #5 0.54, #11 0.49, #22 0.48 (bar 2r = 0.75).
- **Matrix** (`b294_stall_probe-M`, 1,464 runs; `matsum.py` against the tree's fixture): no `R`/`T` flag; verdicts
  1,279 decisive / 150 stall / 10 set-up / 25 clock (as §24.15); 2 expectation misses (16b seeds 5 and 8; the fixture
  F31 file of earlier amendments counts 4, before Amendment 18's restatements); battle 41 all six alive on every
  seed, #4's longest out-of-reach stand 5 / 2 / 3 / 3 ticks on seeds 4 / 7 / 16 / 20 (as §22.14); battle 39a no roach
  wipe (blue mean 8.04); battle 31 every run decisive. Clashes 1–4 and 7, both units: no flag.
- **Pursuits** (`b294_probe-M`): 110,189 pursuit episodes in the matrix. Switches between two live out-of-reach
  targets: **4,239 by ranged units** (209 flip-flops, 77 of them two-cycles A → B → A) and 69,363 by melee units
  (19,034 flip-flops, 10,133 two-cycles); the showcase 21, all by ranged units, none a flip-flop inside 25 ticks.
  Pursuit episodes whose own steps project more than 0.75 away from the target: 521 in the battles without a melee
  swarm (365 in battle 31, 110 in battle 34, 36 in battle 30), 151 of them more than 2.0; 2,911 in the melee-swarm
  battles (26–29, 38a/b, 9a, 10). Battle 31 alone: 192 episodes in which the pursuer ends more than 1.0 farther from
  its target than it began, 152 ended by a switch, 40 by the target's death, **none in reach**.

B-294's two named mechanisms are both present on `main`, but at a scale and in places its row does not show: the
showcase's instance is one unit (#20), while battle 31's stalker analogues walk 4–6 away from targets they were
0.05–1.0 short of, in every one of its 24 seeds.

### 31.2 Cause 1 traced: the walk round a deep rank to a receding slot

**Battle 31 seed 8, P1 warp strider #19 → shock golem #3** (`o/dbg31_8.err`, ticks 98–197). At tick 103 #19 stands at
(36.74, 44.98), 0.69 beyond its reach of #3 at (29.14, 44.38), behind its own rank (an ally standing in reach lies
across the segment on 99 % of the episode's ticks). Its own bearing point on #3's ring is held, so the frontier aims
it at a `Gap` 26.6° round the ring, (35.22, 48.18), 3.54 away (`queued`: an unyielding friend ahead, so no stall
accrues, `D-H7g`). The horizon step's goal bears 115°–133°; its only free arc lies north-east, and the chosen
bearing turns 26° → 70° → 93° → 130° (`HORIZON_MAX_TURN`, ~160°), ~90°–120° off the goal: #19 slides north along
the back of the rank. By tick 140 it is level with the slot's latitude and past it; the frontier re-aims at points
further round as the rank's north end fills (tick 176: (30.29, 51.44), 29°), and #19 keeps walking north (y 45 →
56). It walks 12.98, ends **6.34** beyond its reach (net −6.29, away-projection 6.41), and at tick 197 switches to a
golem near its new position. In ticks 98–197 it never fires.

**Showcase, P1 pulse bot #20 → P0 #11** (`o/dbg_show20.err`, ticks 443–469; the run of §31.1). At tick 443 #20 takes
#11 (0.42 beyond reach) from #6 (0.66 beyond) as #6 leaves its scan (§31.3); the frontier aims it 30° east round
#11's ring; at tick 448 the slot changes side, to (23.04, 37.46) west; the step slides west along the back of its
line at 90°–100° off the goal (`touchfront`); its excess grows 0.42 → 1.71, and at tick 470 it switches back to #6,
which it left 27 ticks before.

**The mechanism.** The frontier chooses the target first (acquisition's) and then the cheapest admissible slot round
that one ring (§21.1 mechanism 1). Its score sees the chord to the slot, the arc round the ring and the chord's
occlusion, but not that the way to the slot runs round a rank of standing friends several bodies deep; and the
choice is never weighed against another enemy whose ring has a free slot near the pursuer, because the spill-over
(`D-H7b`) runs only when the current ring is full (`commits_to_current_target`: any `Open` evaluation commits). The
walk then recedes with the rank's end. This is the walk the owner ruled normal for a narrow line (Q0180 (b), battle
41: #4 walks round one friend, 1.34–1.55 away, and reaches range or outlives its target); B-294's defect is the walk
that never reaches: round a deep rank, after a slot that keeps receding, while another enemy is closer to fire at.

### 31.3 Cause 2 traced: a held target that leaves scan range is released

`mkdbg.py`'s source prints (`ACQSW`, `SPILLSW`) on six development runs: every switch of a ranged pursuer comes from
automatic targeting (showcase: 74 acquisition switches, 0 spill-overs; battle 31 seed 8: 88 / 0; battle 34 seed 1: 71
/ 0); melee pursuers switch by both (battle 29 seed 1: 1,245 / 1,385; battle 28 seed 2: 1,183 / 1,519). In 92 % of the
switches in the battles without a melee swarm the held target is more than 0.5 beyond reach (74 % more than 1.0):
beyond the switching unit's scan (a pulse bot's reach is 5.75 centre to centre, its scan 5.5 edge to edge, 6.25 centre
to centre). `decide_acquisition` treats a held target that is no longer a scan candidate as outranked by any candidate
(`scan.current` is `None`), so the chase is released to the nearest enemy inside scan, whatever the two distances. The
call for help (`D-H7r′`) recruits units at up to radius 5 from the caller, so many chases start beyond scan; as the
pursuer walks (cause 1) its held target leaves scan and another enters. `D-H7e` blocks only the straight return to
`left_target`, and only while the slot is on the current target. Prototype Kr (§31.6) proves the attribution: keeping
the held target while it is seen and valid removes **95 % of the ranged switches (4,239 → 203) and all but 3 of 209
ranged flip-flops**, and every showcase switch (21 → 0).

Melee pursuers are a different case: the frontier's spill-over (B-192, `D-H7b`) moves them between rings by design
to wrap a target, and half their switches are its own. Amendment 17's `D-H7w` applied to them flipped battle 26
(§21.12); prototype W (§31.6) applied to them here flips battle 38b on two seeds and raises the melee swarms'
away-projection by half (9,686 → 14,620). They are out of this amendment's scope (§31.13).

### 31.4 Survey of approaches

**Target choice (cause 2).**

1. **StarCraft II's own rule: an acquired target is kept** until it is dead, invalid, lost from sight, beyond the
   leash, leaves the range it was in, or a target enters weapon range (§31.5). Built once as `D-H7w` (all units,
   releasing a target no longer a scan candidate) and reverted under S-H38 on expectation misses, mainly battle 26's
   zergling analogues, whose mechanism was not traced (§21.12). Corrected (scan range is not a release) and scoped to
   ranged chases: **taken as `D-H11`**.
2. **Distance hysteresis** (switch only for a candidate nearer by a margin). A new constant; B-9 deleted one. Not taken.
3. **A slower re-scan cadence.** A new constant; 5.0.14 has no such period without `ContinuousScan`. Not taken.
4. **Global assignment** of pursuers to targets or ring slots (Hungarian or auction assignment, as in formation and
   attack-slot systems). Cross-unit state and super-linear cost per tick, no StarCraft II basis; Amendment 18's
   reservation V, a weak form, raised a clash stall flag (§22.12). Not taken.

**Where a blocked ranged pursuer goes (cause 1).**

5. **The present frontier**: the target first, then the cheapest admissible slot on that one ring; other rings are
   weighed only when it is full (§31.2).
6. **One choice over (target, firing position)**: whenever the held target's ring offers only a detour, weigh the
   other enemies' rings with the frontier's own score and take the cheapest. Prototypes G (any open candidate), Gr
   (ranged only), with L (item 8) and with Kr (§31.6): the long walks go (ranged episodes over 0.75 away 521 → 46–75,
   battle 31's away 755 → 200–229) but every form leaves 3–7 rear units standing 111–151 ticks out of reach (the
   classifier's `R`), because a ring that is open on the tick of the switch is full a few ticks later and the
   pursuer then stands at it. Not taken in these forms.
7. **One choice over (target, firing position), restricted to a direct approach** (prototype Gs): a pursuer whose
   held target needs a detour takes another enemy only if it can walk **straight** to that one's ring (its own bearing
   point there is free, `Straight`, the frontier's existing classification); otherwise it keeps its walk. A full
   ring's spill-over and melee chases are unchanged. **Taken as `D-H12`** (§31.6 measures it).
8. **Commitment memory in the frontier** (prototype L: the spill-over never offers back `left_target`, `D-H7e`'s other
   half). Removes two-cycles (ranged 440 → 1 with Gr and Kr) but not the stands of item 6, and with the melee
   spill-over it raises the swarms' churn (melee flip-flops 19,034 → 29,195). Not taken.
9. **Geodesic slot cost** (shortest path round the standing allies' discs on a tangent visibility graph,
   Lozano-Pérez and Wesley 1979; a flow field toward the reach region, Treuille, Cooper and Popović 2006; Emerson,
   *Crowd Pathfinding and Steering Using Flow Field Tiles*, Game AI Pro 2013): the exact price of a walk round a deep
   rank. A second navigation structure rebuilt per pursuer per tick; item 7 gets the decision it matters for (walk
   round, or take a directly reachable enemy) from the existing classification. Not built.
10. **Steering bounds** (`D-H7u` and U2, `D-H7q`, X): rejected by evidence (§19.3, §22.3, §22.5); each breaks battle
    41's flank walk or loses battle 39a. **Pressing the rank** (`D-H7v`): Q0164 (a). **Local avoidance alone**
    (RVO/ORCA, van den Berg, Lin and Manocha 2008; van den Berg, Guy, Lin and Manocha 2011; StarCraft II's layer,
    Anhalt, GDC 2011): chooses the step, not the enemy or the end of the rank. None retried.

**One rule or two trials.** The causes are separable in code (`decide_acquisition` against `frontier_aim`) and in
measurement (switch counts against walk lengths), and the probe shows each prototype of cause 1 *without* `D-H11`
fights automatic targeting (G: ranged flip-flops 297 → 2,168; GL: 7,450), because the two choosers then use different
measures (centre distance against slot cost) and undo each other every tick. So `D-H11` is a precondition of
`D-H12`, not a partner to be judged with it: two pre-registered trials, K first, G on K's kept tree (§31.12).

### 31.5 StarCraft II 5.0.14 basis

- **Keeping an acquired target (cause 2).** 5.0.14 data: the weapon option `ContinuousScan` is set on two weapons
  only, `PointDefenseLaser` (`liberty` WeaponData.xml:80) and `BuildingShield` (`swarm` WeaponData.xml:84); no unit
  weapon the catalog models sets it. `RangeSlop` defaults to 1 (`core` WeaponData.xml:13): a target that moves that
  far beyond the range it was in is lost. The sc2mapster account of `CWeapon` (mirror
  `sc2mapster/pages/Data__Weapons__Legacy.wikitext`, *Acquire Target Sorts* and *Continuous Scan*, paraphrased, never
  copied): without `ContinuousScan` a new target sort is requested only when the previous target is dead or invalid;
  *Acquire Scan Filters* govern which units are *acquired* when outside weapon range. Liquipedia *Automatic
  Targeting* (evidence `2026-11-05-…` §4.1): a target stays the target until it is no longer valid, leaves weapon range
  or a higher-priority target enters weapon range. Nothing in either source releases a chase because its target has
  moved beyond the **scan** range: scan range bounds acquisition; the leash (`AcquireLeashRadius`, B-142) and sight
  bound the chase. §21.2 read the same sources; `D-H7w`'s item 3 nevertheless released a chase whose target "is no
  longer a scan candidate", which on today's `main` is the trigger of most switches (§31.3). **Basis flagged** (§16.1
  item 3): the re-sort rule is the wiki's account of the editor; the data supplies the options and `RangeSlop`.
- **Where a blocked ranged unit goes (cause 1).** 5.0.14 has no engagement ring: a unit ordered or acquired to attack
  out of range paths to attack range on terrain and structures, and local avoidance slides it round units that will
  not move (§19.2, §21.2; Anhalt, GDC 2011, plan `2026-11-09-sc2-pathfinding` S1). The owner's observed-play note to
  Q0180 (charter §8): a unit behind a narrow line routes round its flank; hemmed in with no forward or sideways gap it
  waits or jitters. Neither source sends a unit on a long walk round a deep rank while it could fire at another enemy;
  the acquisition sort is by distance among the units its scan sees (`AcquirePrioritization` default, `liberty`
  WeaponData.xml sets `ByAngle` or `ByDistanceFromTarget` only for named weapons). The frontier's ring is Horizon's own
  model of "attack range"; `D-H12` makes its choice of firing position consistent with the sort by distance by
  measuring the distance the way the frontier already does, to a free slot rather than to a centre. **Basis:**
  Horizon's own model, consistent with but not stated by 5.0.14; flagged.

### 31.6 Planning measurement (information; one run per arm, nothing iterated or tuned)

Prototypes (`mkproto.py`, applied to `001dd12a`'s crates): **W** = Amendment 17's W (an automatic out-of-reach chase
kept against an equal-rank `best` not in reach, all units, the held target still a scan candidate); **Wr** = W for
ranged chases; **K** = `D-H11` without its item 3 and for every unit, melee included; **Kr** = `D-H11` without its
item 3 (§31.7: kept while seen and valid, scan candidate or not, unless `best` is in reach; ranged only); **G** = the
spill-over also weighed when the held target's evaluation is an `Open` detour; **Gr** = G for ranged chases; **L** =
the spill-over never offers back `left_target`; **Gs** = Gr, a candidate replacing a detour only if it is approached
straight (`D-H12`). Arms combine them. Measures: §31.1's tools; "ranged" counts switches by units whose weapon against
the held target is ranged (`b294_probe`'s `rng` column; the arms marked † were built before that column existed and
give the battles-without-a-melee-swarm totals instead, which include the zealot analogues of battles 33 and 36); away
> 0.75 counts pursuit episodes of the battles without a melee swarm whose own steps project more than 0.75 away from
their target.

| Arm | Showcase switches / flip-flops; pursuit away (largest) | Ranged switches / flip-flops / two-cycles | Episodes away > 0.75 (battle 31's away) | Melee-swarm flip-flops | Classifier flags | Verdicts (dec / stall / set-up / clock) | Misses | 39a blue mean |
|---|---|---|---|---|---|---|---|---|
| M | 21 / 0; 5.70 (#20 1.92) | 4,239 / 209 / 77 | 521 (755) | 18,946 | 0 | 1,279 / 150 / 10 / 25 | 2 | 8.04 |
| W | 20 / 0; 9.18 (#22 2.88) | † 2,850 / 84 / 54 | 599 (771) | 8,937 | 0 | 1,281 / 148 / 10 / 25 | **4** (38b s3, s7: the lings win) | 7.96 |
| Wr | 20 / 0; 9.18 | † 3,352 / 253 / 191 | 573 (771) | 17,256 | 0 | 1,277 / 150 / 10 / 27 | 2 | 7.96 |
| K | 0 / 0; 6.64 (#10 1.34) | † 1,108 / 49 / 26 | 738 (759) | 4,784 | 0 | 1,278 / 149 / 10 / 27 | **4** (28 s12: the immortals win; 38b s7) | 7.88 |
| **Kr** | **0 / 0**; 6.64 (#10 1.34) | **203 / 3 / 2** | 713 (759) | 17,251 | 0 | 1,277 / 150 / 10 / 27 | 2 | 7.88 |
| G | 64 / 9; 6.47 | † 9,878 / 2,168 / 1,308 | 46 (201) | 92,080 | **7** | 1,282 / 145 / 10 / 27 | **7** (38b ×5) | 8.00 |
| GL | 73 / 24; 3.94 | † 16,267 / 7,450 / 5,414 | 56 (218) | 202,868 | **3** | 1,276 / 150 / 10 / 28 | **4** | 7.88 |
| GKr | 37 / 3; 3.79 (#12 0.68) | 7,898 (all units) / 1,220 / 776 | 68 (229) | 91,334 | **5** (31 ×2, 39a ×3) | 1,280 / 145 / 10 / 29 | **7** | 7.92 |
| GrKr | 37 / 3; 3.79 (#12 0.68) | 5,509 / 664 / 440 | 70 (229) | 16,219 | **5** (31 ×2, 39a ×3) | 1,276 / 150 / 10 / 28 | 2 | 7.92 |
| GrLKr | 36 / 2; 4.25 | 5,412 / 375 / 1 | 75 (222) | 28,719 | **4** (31, 39a ×3) | 1,275 / 150 / 10 / 29 | 2 | 7.96 |
| **GsKr** | 22 / 0; **8.68 (#10 2.63)** | 2,654 / 166 / 117 | **361 (370)** | 17,365 | 0 | 1,274 / 150 / 10 / 30 | 2 | 7.96 |

Every arm: battle 41 all six alive on every seed and #4's longest stands 5 / 2 / 3 / 3 (M's; the battle does not
move: its hydra analogues have one target); battle 39a no roach wipe; battle 31 every run decisive; clashes no flag;
the moved battles are those with a ranged pursuer (15 for Kr and GsKr; W and G also move the melee duels 10, 11a).

- **Cause 2 is `D-H11`'s.** Kr removes 95 % of the ranged switches and 206 of 209 ranged flip-flops, and every
  showcase switch, with no flag, no new miss and no melee change beyond the battles' own interplay. Wr (the held
  target must still be a scan candidate) changes little (§31.3). The keep for melee flips close melee matchups (W:
  38b on two seeds; K: 28 seed 12 and 38b seed 7) and lengthens the swarms' walks (melee away 9,686 → 15,349 on K).
- **Cause 1 needs `D-H11` underneath.** Without it every G form multiplies flip-flops (acquisition and frontier
  undo each other). With it, the permissive forms (GrKr, GrLKr) cut the long walks hardest (away > 0.75: 713 → 70–75)
  but leave 4–5 rear units standing 111–151 ticks out of reach (39a s10 #5: switched to a tank's ring at tick 88 that
  was open then and full at tick 90; it stands until tick 207); the straight-approach form GsKr has **no flag** and
  halves the walks against Kr (713 → 361; battle 31's away 759 → 370, battle 30's episodes 116 → 22, battle 34's
  168 → 142).
- **The demo check on the two chosen arms** (`detour_arms.sh`: `b294_detour_probe` and `detour18.py` on Kr and
  GsKr). Kr: **no run** (P1 #20's run of `main` is gone with the switch that started it), restated clause none over,
  pursuits reported up to #10 1.40, lane fight t296–620, P0 wins with 4 left (M: 616, 3 left). GsKr: no run, restated
  clause none over, pursuits reported up to #10 2.69 (#4 1.24, #24 1.15), **lane fight t296–642, P1 wins with 2
  left** — a flip of the winner (S-H51).
- **Predicted misses (recorded, not tuned for).** (a) GsKr's showcase pursuits walk farther than Kr's: #10's pursuit
  of #18 projects 1.73 away (Kr 1.34; ended by #18's death) and its next, of #20, 0.87; pursuits out of reach are
  reported, not barred (§22.13), and the run clause holds on GsKr. (b) clock ends rise in battle 33 (24 marine against
  12 zealot analogues; M seed 7; Kr seeds 4, 20 and 3,203,386,110; GsKr six seeds), no stall flag on any: §22.15 item
  2 reads these through the classifier, and each must be traced to units still fighting at the clock. (c) trial G is
  predicted to flip the lane fight to P1 (GsKr above): it goes to the owner with the take before any re-time (S-H51),
  as Q0180 (b) approved for `D-H7s′`'s flip. (d) Kr raises the long walks (521 → 713): a kept chase walks round where
  the base would have switched; this is the base trial G starts from, and the reason G follows K. (e) Kr has no item 3
  (§31.7); the re-sort of a target that leaves reach adds switches on BK, predicted still far below half of B's (K1).

### 31.7 Rule `D-H11` (Horizon only): a ranged automatic chase keeps its target

In `decide_acquisition`, under `MovementPipeline::Horizon`, for an `Engagement::Acquired(current)` whose target is
not in reach (`reachable_current` is `None`) and whose unit's weapon against it is **ranged** (`max_range` above
`FRONTIER_MELEE_REACH_CUTOFF`, the frontier's own melee test), the scan's `best` replaces `current` only when one of
these holds:

1. `best` is inside weapon reach (`reaches_from_here`): "a target enters the weapon range";
2. `current` is lost: dead, invalid, not seen (`passes_weapon_filters` false; the existing `without_candidate` and
   `AbandonAttack` paths, fog included), or beyond the leash (movement's `abandon_pursuit`, unchanged);
3. `current` **left reach**: it was in reach at the end of the previous tick; B-9's re-sort by the whole key applies,
   as today ("leaves the weapon range"), with `D-H7e` kept for that case.

Otherwise `current` is kept, **whether or not it is still a scan candidate** and whatever `best`'s rank: 5.0.14
re-sorts a weapon's target only when it is dead or invalid, lost, out of the range it was in, or when a candidate
enters weapon range (§31.5); scan range bounds acquisition, not the chase.

- **State.** Item 3 needs one fact from the previous tick. `WP75` uses an existing field if one records it exactly;
  Amendment 17 found none (`engaged_target` is set by a swing, not by reach), so the expected form is `D-H7w`'s:
  `MovementMemory::chase_in_reach`, written where `Pursuit::aim_if_in_range` settles (start of pursuit and frontier
  switch), cleared by a new order, hashed in the checksum (schema bump, provisional). `WP74` probes the rule with that
  flag in scratch; the planning prototype Kr (§31.6) has no item 3.
- **Scope.** Ranged chases only. A melee chase keeps today's re-pick: its target choice is shared with the frontier's
  spill-over, which moves it between rings by design to wrap (B-192, `D-H7b`); applied to melee, the keep flips battle
  38b on two seeds (W) or battle 26 (§21.12) and lengthens the swarms' walks by half (§31.3). Explicit attacks, holds,
  tracking and `Solver` and `Legacy` are unchanged (S-H57).
- **Constants.** None. **Mechanics.** Integer comparisons on existing quantities; no allocation; `PermDiff == 0`.
- **Interaction with `D-H7r′`.** The call for help recruits allies up to radius 5 from the caller, often beyond their
  own scan; under `D-H11` a recruit keeps the enemy it was called to until it is lost or another enemy enters its
  reach. B-13's "how far" stays open.

### 31.8 Rule `D-H12` (Horizon only): a ranged chase whose target needs a detour takes an enemy it can approach directly

In `frontier_aim`, for an automatic (`AttackOrigin::Acquired`) **ranged** chase (`TargetSpec::is_melee` false) whose
own evaluation is `Open` but **not straight** (the ring point on its own bearing is held or unfit, so the frontier
aims it at a `Gap`, a walk round), the spill-over candidates are evaluated as they are for a full ring today
(`collect_spillover_specs`: seen, damageable, equal-or-higher rank, within the leash), and a candidate replaces the
held target only if its own evaluation is `Open` **and straight** and its score is lower
(`spill_candidate_replaces`'s comparison). Otherwise the held target and its gap stand. A full ring (`Standby`)
keeps today's spill-over; a straight `Open` evaluation commits as today; melee chases and explicit attacks are
unchanged.

- **Why straight.** A candidate the pursuer can approach directly is one where nothing stands between it and a firing
  position: the switch ends the detour at once, and the classifier's stands of §31.4 item 6 (switching to a ring that
  is open now and full a few ticks later, then standing there) cannot follow, since a straight aim is the pursuer's
  own bearing point, not a gap others are also racing for. A walk round its own rank to the held target is kept when no
  enemy is directly approachable: the owner's flank walk (battle 41's #4 has one enemy; it walks round, §31.6).
- **Why after `D-H11`.** Without it, automatic targeting re-picks by centre distance and undoes the frontier's switch on
  the next tick (G, GL: §31.4's last paragraph).
- **Constants.** None. The switch is the existing spill-over's, so `D-H7e`'s `left_target` is written by it as today.
  **Mechanics.** One predicate in `commits_to_current_target`'s caller and one in the spill loop; the evaluations are
  the ones a full ring already runs, so the cost is bounded by today's worst case (`FRONTIER_MAX_CANDIDATES`); C-0
  is a bar.

### 31.9 Tests

`D-H11` (written in `WP75`; red on the base where marked; `crates/sim_core/tests/target_selection_tests.rs`, the
scratch catalog's pipeline set per test, archetypes by properties, no identity named, C5):

1. **Red:** a ranged chooser acquires an equal enemy at its scan edge, never in reach; the enemy steps beyond the
   chooser's scan but stays seen and inside the leash; a second equal enemy enters scan, nearer, not in reach: the
   chase is kept (on the base it is released to the second at once).
2. **Red:** `D-H7w`'s test 1 restated for a ranged chooser: a closer equal candidate out of reach does not replace
   the held chase.
3. **Green before and after:** a candidate **in reach** replaces the held out-of-reach chase.
4. **Green before and after:** a held target lost to fog, dead, or beyond the leash is given up as today
   (`AbandonAttack`, `abandon_pursuit`).
5. **Green before and after:** `b9_a_target_out_of_range_gives_way_to_the_closest_candidate` (the held target was in
   reach and leaves it: item 3) and every other `b9_` and `b11_` test.
6. **Green before and after:** a **melee** chooser in test 1's scene switches as today; `Solver` and `Legacy` in test
   1's scene switch as today.
7. **Red (integration, `crates/sim_core/tests/horizon_pursuit_detour_tests.rs`, new):** a ranged recruit called from
   beyond its scan (`D-H7r′`) by an ally under fire keeps the caller's attacker until it is in reach or lost, while two
   equal enemies alternate at the edge of its scan; no switch between two out-of-reach targets in 300 ticks.

`D-H12` (written in `WP77`; same files plus `movement/frontier.rs`' test module):

8. **Red:** a ranged pursuer 0.5 beyond reach behind a rank of four standing allied attackers three deep, its held
   target's own bearing point held; a second equal enemy whose ring point on the pursuer's bearing is free: the
   frontier switches to the second (`FrontierAim::Straight`).
9. **Green before and after:** the same with the second enemy's own point held as well (only a gap round it): the
   held target and its gap stand (no switch to another detour).
10. **Green before and after:** battle 41's #4 scene in isolation (two hydra analogues firing 2.39 apart, a third 0.48
    out of reach between them, one target over a cliff): it walks round the near end and reaches range (§22.8 test 1).
11. **Green before and after:** a melee pursuer in test 8's scene: no switch (melee unchanged); a full ring's
    spill-over (B-192's scene) unchanged; an explicit attack never switches.
12. **Green before and after:** battle 39a's rear-rank scene (§22.8 test 3): the rear ranged units reach range.
13. **Red (integration):** §21.7 test 15's line of four engaged ranged allies with a rear pursuer 0.4 out of reach
    behind its middle and a second enemy directly approachable from the line's end: within 100 ticks the pursuer
    fires, and it never stands 100 contiguous ticks out of reach.
14. `solve_horizon_is_bit_identical_across_body_permutations` and the frontier's permutation tests with test 8's
    scene: green.

### 31.10 Bars (registered now, before any build; development seeds and XD only)

**Arms.** **B** = `main` at the package's base (with `D-H9`, and with `D-H10` if trial SC kept it), re-measured first
(S-H84), after trial SC's outcome is recorded; **BK** = B + `D-H11` (trial K); for the
second trial **B′** = BK if `D-H11` was kept, and **B′G** = B′ + `D-H12` (trial G). Trial G does not run on a base
without `D-H11` (§31.4's last paragraph; S-H88). Tools: `~/scratch/b294-plan/scripts` (`b294_probe.rs` with the
`rng` column; `table.py`, `swr.py`, `matsum.py` against the tree's fixture), §22.13's `detour18.py` and
`analyze.py`, the registered classifier (`stall_probe.rs` of `~/scratch/hz-a25s/scripts`), Amendment 25's harness
tools (`rows.py`). One run each. Held-out sets are forbidden (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE,
500,001–500,016); XD 7,000,001–7,010,000 only on a built arm.

**Common bars (each trial against its own reference):**

- (i) **Matrix** (1,464 runs, the tree's fixture) and clashes 1–4 and 7: no run shows a classifier flag (`R`/`T`); no
  stall end where the reference is decisive; expectation misses not above the reference's except a restatement under
  §19.9 item 3's terms and the owner's rule of 2026-11-24 (a shifted close matchup is restated when a trace shows its
  units engaging, never when a unit stalls); every moved battle attributed to the rule by a trace of its first moved
  seed; battle 41 all six alive and #4's longest out-of-reach stand ≤ 25 ticks per seed; battle 39a no roach wipe;
  battle 31 every run decisive; every new clock end traced to units still fighting at the clock (§22.15 item 2).
- (ii) **Harness** development 1–1,000, 13 families and the mirror, `rows.py` not worse in any family (with `path` and
  `mean_done_tick`); deadlocks plus give-ups in `gap`, `lanes`, `corner`, `hallway`, `corridor`, `deep-queue` not
  above the reference in total and inside each family's 95 % interval; **predicted byte-identical** in every family
  without an automatic ranged chase (`gap`, `cross`, `corner`, `hold-line`, `wedge`, `hallway`, `lanes`: no enemy;
  `arc`, `corridor`, `deep-queue`: explicit attacks on a pillar; `surround-moving`: melee): a move there stops
  measurement (S-H89); `enemy-press`, `mirror` and `stutter` may move; `--permute 7` H-3 0 of 14,000; XD on the built
  arm, the same rows.
- (iii) **Showcase** (`detour18.py`, `analyze.py`): the **run clause**, no run for any armed unit (§18.6 item 1's
  first bullet; B has one, P1 #20's pursuit, §31.1: the reference's run is not excused, the arm must have none); the
  restated walk-away clause (§22.13), none over; pursuits out of reach reported; the lane fight's winner (a change goes
  to the owner with the take before any re-time, S-H51).
- (iv) C-0 every row ≥ 54 projected ticks per second; release bench every scenario ≥ 25. (v) CS = S; `Legacy`
  byte-identical (S-H57). (vi) Goldens re-recorded once per kept rule, first differing checkpoint traced to the rule;
  clippy, C3, C8, C10–C14.

**Trial K (`D-H11`, BK against B):**

- **K1 (the cause).** In the matrix, switches between two live out-of-reach targets by ranged units at most half of
  B's, and their flip-flops (a return within 25 ticks) at most half of B's; on the showcase, ranged switches at most
  half of B's.
- **K2 (the scope).** Melee units' switches and flip-flops reported per battle; in the melee duels without a ranged
  unit (9a, 10, 11a) every run byte-identical to B (`D-H11` reads no melee chase); a move there stops measurement
  (S-H89).
- **K3 (the release paths).** Every switch by a ranged unit left on BK is traced on the first moved seed of each
  battle to item 1, 2 or 3 of §31.7 (a candidate in reach, the held target lost, or the held target left reach); one
  outside them is a defect of the rule and stops measurement (S-H89).

**Trial G (`D-H12`, B′G against B′):**

- **G1 (the cause).** In the matrix, pursuit episodes by ranged units whose own steps project more than **the unit's
  diameter** away from the target: at most two thirds of B′'s in total, and lower in each of battles 30, 31 and 34;
  battle 31's summed away-projection at most two thirds of B′'s. (Planning, on the prototypes and with 0.75 for every
  unit: 713 → 361 in total, 759 → 370 in battle 31; battle 34 168 → 142 is the narrowest.)
- **G2 (no churn back).** Ranged flip-flops and two-cycles on B′G not above **B's** (today's `main`, before
  `D-H11`: planning 209 and 77; GsKr 166 and 117, so the two-cycle count is a **predicted miss**, recorded here and not
  tuned for); the first five ranged flip-flops per battle traced: a return made by `D-H12` (the old target's ring has
  become directly approachable again) is the rule's choice, a return by automatic targeting is a defect of `D-H11`
  and stops measurement (S-H89).
- **G3 (the flank walk).** Battle 41 byte-identical to B′ (one target: `D-H12` has no candidate), and §31.9 tests 10
  and 12 green.

### 31.11 Stop rules (fixed in advance)

- **S-H84 (premise).** `WP74` starts only once trial SC's outcome (§30) is recorded. It then measures B (`main` with
  `D-H9`, and `D-H10` if kept) with this amendment's tools and records every figure of §31.1 on it before any arm; the
  bars of §31.10 are read against that B, never against §31.1's planning figures. If a premise of §31.2 or §31.3 no
  longer holds on B (battle 31's losing walks round the rank; the scan-range release as the trigger of most ranged
  switches), the implementer stops and reports. P1 #20's showcase run (§31.1) may move with `D-H9` or `D-H10`;
  whatever run B shows is recorded, and the run clause is still a bar on the arm (§31.10 (iii)).
- **S-H85 (trial K probe, `WP74`).** `D-H11` is pre-registered in `WP74`'s log exactly as §31.7 words it (item 3 with
  a scratch `chase_in_reach` flag) before it is built, and run once. If it fails a common bar or K1–K3, the traces go
  to the orchestrator; nothing is tuned (no other scope, no distance margin, no cadence); `WP75` does not run.
- **S-H86 (trial K build).** A built `D-H11` that fails any bar is reverted; cause 2 stays in B-294's row.
- **S-H87 (trial G probe, `WP76`).** `D-H12` likewise, pre-registered as §31.8 words it, run once on B′. A failure goes
  to the orchestrator with its traces; nothing is tuned (no other approach test, no hysteresis, no `L`).
- **S-H88 (order).** `WP76` runs only on a base with `D-H11` kept. If trial K fails, trial G is not run on B; the
  orchestrator decides with the owner (§31.13).
- **S-H89 (reach).** A family or battle predicted byte-identical that moves, a switch outside §31.7's items (K3), a
  return by automatic targeting under `D-H12` (G2), or a moved scene or battle whose trace shows no firing of the rule
  stops measurement until traced.
- **S-H90 (owner's rules).** A WP that needs a friend pressed (Q0164 (a)), a holder moved or an enemy's push changed
  stops. Neither rule touches the contact pass.
- **S-H51** carries (a lane-fight winner change goes to the owner with the take before any re-time); **S-H57**
  carries (CS ≠ S or a `Legacy` change stops).

### 31.12 Work packages, and the order of the two trials

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP74` | Trial K probe: records (evidence §10.41 extended); base B re-measured (S-H84); `PREREG.md` for K; arm BK from `mkproto.py`'s Kr plus item 3 (a scratch `chase_in_reach` flag, as `7f485f2b`–`91e36d89` built it); every bar of §31.10 for trial K except XD, C-0 and goldens | M | this amendment on `main`; `D-H9` on `main`; trial SC's outcome recorded (§30) | per-arm table recorded; probe passed, or S-H85 reported |
| `WP75` | Only after `WP74` passes: build `D-H11` (the flag latent first, then hashed with the schema bump, then the rule, as `WP39` did; rustdoc citing §31.5; `D-H7e`'s doc restated), tests 1–7; every bar on the built arm with XD, C-0 and the bench (S-H86); goldens and pins once (first differing checkpoints traced to a kept chase); `DESIGN.md` B-294 (cause 2) and B-9's Horizon reading restated in the plan where B-9 lives | L | `WP74` passed | kept or reverted; records on the branch; a verifier's package gate green |
| `WP76` | Trial G probe on B′ = BK kept: `PREREG.md` for G; arm B′G from `mkproto.py`'s Gs; every bar of §31.10 for trial G except XD, C-0 and goldens | M | `WP75` kept | per-arm table recorded; probe passed, or S-H87 reported |
| `WP77` | Only after `WP76` passes: build `D-H12`, tests 8–14; every bar on the built arm with XD, C-0 and the bench; goldens and pins once; `DESIGN.md` B-294 fixed or narrowed; the storyboard take on radv (the lane fight and its stills; S-H51) | M | `WP76` passed | kept or reverted; records; a verifier's package gate green |

**Order.** K runs first because every cause-1 prototype without `D-H11` multiplies flip-flops (§31.6: G, GL), and
because `D-H11` alone is sourced in 5.0.14 data while `D-H12` is Horizon's own model. Each rule is kept or reverted
on its own bars. New bugs take numbers from **B-306** (or the next free at merge).

### 31.13 Records, decisions and out of scope

- **`DESIGN.md` §4 (this branch).** B-294's row restated with §31.1–§31.3's facts: the run P1 #20 has made on the
  showcase since `D-H8`, battle 31's walks, the scan-range release as cause 2's trigger, and this amendment's rules.
  B-294 stays open.
- **Decided (agent's call, charter §8).**
  1. Cause 2's trigger is the scan-range release, not near-equal distances: the "near-equal" of the row is how it
     looks on the showcase (#20: 0.66 against 0.42), but Kr removes the switches whatever the distances.
  2. `D-H11` is ranged only; melee chases keep today's re-pick with the frontier's spill-over (W flips 38b, K flips 28
     and 38b, `D-H7w` flipped 26; the swarms' walks grow by half). Recorded as a scope, not a deviation: 5.0.14's keep
     rule is not applied to melee chases under Horizon, whose ring spill-over models a melee wrap that StarCraft II's
     pathing does by itself. A melee-keep variant is out of scope; it is re-planned only if the owner asks.
  3. Item 3 (the re-sort on leaving reach) is kept from B-9 rather than replaced by `RangeSlop`'s one-unit slack:
     today's behaviour for a target that leaves reach, and B-9's tests, stay as they are; `RangeSlop` is recorded as
     not modelled (a minor difference in detail).
  4. Two trials, K first (§31.12). `D-H12` takes the straight-approach form; the permissive forms are recorded as
     failing the classifier in planning (§31.6) and are not built.
  5. The showcase's run (#20) is a bar for both trials (§31.10 (iii)), not an excused base defect: both rules act on
     it (Kr removes the switch that starts it: no run on Kr or GsKr, §31.6).
- **Q0187 (answered (c)) and trial SC (§30).** `D-H9` lands first, then trial SC judges `D-H10` beside it. This plan's
  figures were taken on `main` without either; its trials run after both outcomes, on `main` as it then stands
  (S-H84). The rules are independent in code (`D-H9` the contact pass's friend pairs, `D-H10` the waypoint hand-off;
  `D-H11` and `D-H12` read neither), but both move the showcase's arrival order and battle 40's positions, so the
  showcase's pursuits and its run may differ on the trial base; that is why B is re-measured and K does not start
  while SC's base is still moving.
- **B-13.** "How far" the call for help reaches stays open; under `D-H11` a recruit keeps the enemy it was called to,
  so the radius decides more than before (reported in `WP75`).
- **B-293** stays not reproduced; `WP74` and `WP76` re-run §26.1's check (P1 #23 at the plateau corner) and record it.
- **Out of scope:** melee chases (decision 2); the steering of a walk round a rank (`HORIZON_MAX_TURN`, rejected rules
  of §19, §22); slot reservation (V); the call for help's radius (B-13); the classifier itself (§19.9, as registered).
- **For the owner:** nothing to decide now. Three predictions are recorded: K raises the long walks before G (§31.6
  (d)); G's two-cycles may exceed today's `main` (G2, planning 117 against 77); G flips the showcase's lane fight to
  P1 (§31.6 (c), S-H51). If trial G stops on G2 alone, the orchestrator files the question then (the planning agent's
  handback carries a draft).

### 31.14 Trial K (`WP74`) on today's `main`: the probe fails (ii) and K3 on one root; `WP75` not run (S-H85)

Implementation agent, 2026-12-07, branch `hz-a27k` from `main` `d110c269`; evidence §10.43. Nothing was built in the
crates: the probe arm is a scratch patch, and every verdict was logged before any production code was written.

- **Base (orchestrator decision under Q0187's default (b)).** Q0187's follow-up (2026-12-07) defaults to (b): `D-H9`
  stays withheld and trial SC does not run. The start condition of this amendment ("after `D-H9` and trial SC's
  outcome") is replaced by that default: trial K ran on today's `main`, arm **B** = `d110c269` (`D-H8`, `D-B303`,
  `D-B304′`, B-283, B-305; neither `D-H9` nor `D-H10`). If the owner later accepts `D-H9`, it is measured on top of
  whatever trial K leaves.
- **S-H84 (premise): holds.** On B every planning figure of §31.1 recurs exactly (the crates moved since `001dd12a`
  are B-283, latent, and B-305, which no matrix battle reaches): ranged switches 4,239, flip-flops 209, two-cycles 77;
  showcase 21 switches and P1 #20's run (ticks 443–464, 1.23 away); battle 31's 192 losing walks, none ending in
  reach. Switch sources (the six runs of §31.3) are as planned; of the ranged switches between two live out-of-reach
  targets in the showcase and battles 31 (seed 8) and 34 (seed 1), 53 of 73 (73 %) release a held target that is no
  longer a scan candidate.
- **Pre-registration.** `PREREG.md` (sha256 `be909c4a…`) and the arm's patch `mkK.py` (sha256 `8da3fc7d…`) were written
  and hashed before arm BK was built: §31.7 as worded, item 3 with a scratch, unhashed `chase_in_reach` written as
  `7f485f2b` wrote it.
- **Bars, BK against B** (one run each; development seeds only):

| Bar | B | BK | Verdict |
|---|---|---|---|
| K1 matrix ranged switches / flip-flops / two-cycles | 4,239 / 209 / 77 | 230 / 5 / 2 | pass |
| K1 showcase ranged switches | 21 | 0 | pass |
| K2 battles 9a, 10, 11a | — | every run byte-identical | pass |
| K2 melee switches / flip-flops (reported) | 69,363 / 19,034 | 67,530 / 17,469 | — |
| K3 every ranged switch left traced to item 1, 2 or 3 | — | all 230 in battle 27; seed 3,203,386,110 (the first moved): 8 of 8 are frontier spill-overs; seed 1: 8 of 15 (2 item 1, 5 item 3) | **fail** (unpredicted) |
| (i) classifier flags (matrix, clashes) | 0 | 0 | pass |
| (i) verdicts dec / stall / set-up / clock | 1,279 / 150 / 10 / 25 | 1,277 / 150 / 10 / 27 | pass (no stall where B decisive) |
| (i) new clock ends | — | battle 33 seeds 4, 20, 3,203,386,110 (seed 7 clock → decisive) | pass (predicted §31.6 (b); each traced to a zealot analogue closing to reach in the last 20 ticks) |
| (i) expectation misses | 2 (16b s5, s8) | 2 (the same) | pass |
| (i) moved battles attributed | — | 15 (Kr's), each first difference a B switch between live out-of-reach targets that BK keeps | pass |
| (i) battle 41, 39a, 31 | — | 41 unmoved; 39a no roach wipe (blue mean 8.04 → 7.88); 31 all decisive | pass |
| (ii) harness, 11 predicted byte-identical families, and `stutter` | — | byte-identical | pass |
| (ii) `enemy-press` give-ups | 3,059 [2,684, 3,427] | 4,636 | **fail** (unpredicted) |
| (ii) `enemy-press` `fo_move_max` | 0.3632 | 0.4617 | **fail** |
| (ii) `mirror` (may move) | 918 / 46 / 36 | 916 / 39 / 45 | reported |
| (ii) `--permute 7` H-3 | — | 0 of 14,000 | pass |
| (iii) showcase run clause | one run (P1 #20) | no run | pass |
| (iii) walk-away clause; lane fight | none over; t296–616 P0, 3 left | none over; t296–620 P0, 4 left | pass (winner unchanged) |
| (v) CS = S; `Legacy` | — | byte-identical | pass |

- **The two failures have one root: the scope test admits reaches of 0.75–1.0.** §31.7 calls a chase ranged when its
  weapon's `max_range` exceeds `FRONTIER_MELEE_REACH_CUTOFF` (0.55). The stag behemoth (the Ultralisk analogue,
  `max_range` 1.0; a melee weapon in 5.0.14) and the harness's `enemy-press` scenes with `range=0.75` and `range=1` are
  then ranged. In battle 27 the behemoths now keep a held target whose ring is full, and the frontier's spill-over
  (`D-H7b`), which on B never fires for them (seed 1: 108 acquisition switches, 0 spill-overs), moves them instead: a
  switch outside §31.7's items, which K3 names a defect of the rule. In `enemy-press` every scene of reach 0.75 or 1.0
  moves (523 of 1,000; none of reach 0.25 or 0.5) and all the extra give-ups are there (+823, +754): such a unit keeps
  an enemy inside the press it cannot route to, and its chase ends in `abandon_pursuit` (a `PursuitAbandoned` outcome,
  counted as a give-up) instead of passing to the enemy its scan offers. §31.3 predicted that ranged pursuers switch
  only by automatic targeting; the catalog's only unit with a reach between 0.55 and 1.5 is the stag behemoth
  (battles 15 and 27), and none of its six traced runs had one.
- **Decision (S-H85).** The probe failed a common bar and K3; the traces go to the orchestrator, nothing is tuned (no
  other scope, cutoff, margin or cadence was tried), `WP75` does not run and `D-H11` is not built. Trial G stays
  blocked (S-H88). B-293's check (§26.1) on both arms: not reproduced (P1 #23 stands at (25.47, 38.76) on B and
  (24.94, 38.86) on BK in ticks 380–430, firing; `rock.py` finds no tick-by-tick alternation). On BK `rock2.py` also
  finds P0 #7, a targetless attack-mover after the lane fight, rocking near (47.3, 52.3) in ticks 972–1,227 (walked
  about 3 for a net under 0.25 per 30 ticks); it is not on B, where one fewer P0 unit survives the lane fight. Not a
  bar of this trial; recorded for the orchestrator.
- **For the orchestrator.** A re-plan would have to choose the scope from 5.0.14's own melee/ranged distinction (the
  weapon's data, not a reach cutoff) or bound the keep by whether the held target's firing position can be reached;
  either is a new rule and a new pre-registered trial, which this agent did not try.

## 32. Amendment 28 (planning agent, 2026-12-07) — Trial K Re-planned as Trial K′: Rule `D-H11′`, the Same Keep Scoped by the Weapon's Own `Options Melee` (`WeaponSpec::melee`) Instead of a Reach Cutoff; the Harness's Scratch Weapons Given the Same Flag; One Pre-registered Trial (`WP78`–`WP80`)

- **Author:** a planning agent for the orchestrator. Charter §6, full plan: the rule moves battle outcomes, goldens
  and the showcase, and the trial spans a test-instrument package and a rule package. **Planning base:** `main`
  `bc378b95`, whose crates and assets are those of `d110c269`, trial K's base B (`git diff d110c269 bc378b95 -- crates
  assets` is empty): every figure of §31.14 for B and BK holds on this base unchanged. `D-H9` is withheld (Q0187's
  default (b)); `D-H10` is not on `main`; trial SC has not run. **Branch:** `hz-a28-plan`.
- **Inputs:** §31 entire (Amendment 27: §31.7's rule, §31.10's bars, §31.11's stop rules, §31.14's probe and its
  failure), evidence §10.41 and §10.43; plan `2026-11-10-spellcaster-mechanics` D-14 and its `WP5a` melee audit
  (`WeaponSpec::melee`); `crates/sim_types/src/weapon.rs` (`WeaponSpec::melee`), `assets/catalog/units.ron`, the
  harness corpus (`crates/sim_fixtures/src/harness/corpus.rs`, `weapon_ron`; `corpus/families.rs`, `enemy_press`,
  `CORRIDOR_RANGES`, `MELEE_RANGES`); `target_acquisition.rs` (`decide_acquisition`), `movement/locomotion.rs`
  (`abandon_pursuit` and its three callers; `nudge_radial`), `movement/frontier.rs` (`TargetSpec::is_melee`); the
  owner's movement rules (2026-11-24, 2026-11-29), Q0162 (no fitting), the owner's note of 2026-11-20 (survey first).
- **Evidence** (scratch, never committed; evidence §10.44): `~/scratch/hz-a28-plan/` — `scripts/` (copies of
  `~/scratch/hz-a27k/scripts` with `build.sh`, `measure2.sh` pointed at this directory; `mkKp.py`, sha256
  `a5fe8b82603d3ebc…`: trial K's `mkK.py` plus parts `Kf` (the scope of §32.5), `dbgf` (its debug print) and `ab`
  (prints the path of every `abandon_pursuit`: leash, stall or route); `mkH.py`, sha256 `1dcc0ec99b849d0f…`: the
  harness patch of §32.6; `buildH.sh`), `bin/` (`kp_b294_probe-<arm>`, `kp_stall_probe-<arm>`,
  `kp_detour_probe-<arm>`, `matchup_trace-<arm>`, `movement_harness-<arm>` for arms `a28Kf`, `a28Kfd`, `a28BKab`,
  `a28Bab`, `a28HB`, `a28HKf`), `o/<arm>/`, `logs/`. Built in the scratch worktree `~/scratch/hz-a28-plan/wt`
  (detached at `bc378b95`) into `cargo-target/hz-a28-plan`; no probe code is in any commit. Arms B and BK are trial
  K's own outputs (`~/scratch/hz-a27k/o/B`, `o/BK`), re-used because the base is the same. **Development seeds only:**
  the showcase skirmish (its own seed), the matrix's 24 development seeds on the tree's fixture (1,464 runs), clashes
  1–4 and 7 of both units, harness development 1–1,000. **No held-out set was played, traced, replayed or read**
  (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016); XD was not played. One run per arm; nothing was iterated:
  the two probe arms (the flag scope, and the flag scope on the patched harness) were defined before either was run,
  and both are reported.
- **Not reopened.** Everything §31 lists as not reopened; §31.7's items 1–3 and its constants (none); the melee scope
  decision of §31.13 item 2 (melee chases keep today's re-pick); `D-H12` and trial G as §31.8–§31.12 define them,
  except that their base is now trial K′'s; the frontier's own melee test (`TargetSpec::is_melee`, the reach cutoff
  `FRONTIER_MELEE_REACH_CUTOFF`), which decides ring geometry and is unchanged (§32.3 item 5).

### 32.1 Trial K's failure, re-read on its own outputs

§31.14 traced both failures to the scope test (`max_range > FRONTIER_MELEE_REACH_CUTOFF`, 0.55): it calls the stag
behemoth's Kaiser Blades (reach 1.0) ranged, and the harness's scratch weapons of reach 0.75 and 1.0. Two further
facts from trial K's own outputs (`~/scratch/hz-a27k/o/B`, `o/BK`), not stated in §31:

1. **Half of trial K's "ranged" switches on B were the behemoth's.** Of B's 4,239 switches between two live
   out-of-reach targets counted as ranged (the probe's `rng` column, which uses the same 0.55 cutoff), 2,179 are in
   battle 27 and 42 in battle 15: every one by a stag behemoth (the only unit in those battles with a reach above 0.55
   that can switch between two live enemies). Of B's 209 ranged flip-flops, 168 are theirs (167 and 1). Counted by the
   weapon's melee flag instead, B has **2,018** ranged switches, **41** flip-flops and **36** two-cycles (battles 31,
   34, 30, 39b, 40, 39a, 33, 36a/b, 26, 29, 32, 28; showcase 21). BK left **none** outside battle 27.
2. **K3's spill-overs and (ii)'s give-ups are the same act seen twice:** a unit whose weapon needs to touch its target
   keeps a target it cannot get to. In battle 27 the frontier then moves it (`D-H7b`, a full ring); in `enemy-press`
   its chase ends at the leash (`abandon_pursuit`, §32.4), which the harness counts as a give-up.

### 32.2 StarCraft II 5.0.14 basis: the weapon's melee flag is data, and the catalog already carries it

- **The field.** `CWeapon` `Options index="Melee"` (5.0.14 `WeaponData`). The Ultralisk's Kaiser Blades carry it with
  `Range value="1"` (`liberty` WeaponData.xml:430–440, `Range` :436, `Options Melee` :439; `libertymulti` :26–29 and
  `swarm` :183–187 change only its effect, filters and period). A scan of every `CWeapon*` entry of `liberty`,
  `libertymulti`, `swarm`, `swarmmulti`, `void`, `voidmulti` and `balancemulti` (local copies in
  `~/scratch/combat_wp3_data/`; `scripts/melee_scan.py`, sha256 `2ccf736f215cccb8…`) finds `Options Melee` on every
  weapon whose `Range` is at most 1 that a playable unit uses (`NeedleClaws`, `PsiBlades`, `WarpBlades`, `Claws`,
  `Spines`, `FusionCutter`, `ParticleBeam`, `HydraliskMelee`, `RoachMelee`, `LocustMPMelee`, `WarHoundMelee` 0.1–0.5,
  `VolatileBurst` 0.25, `KaiserBlades` and `Ram` 1.0), and on no weapon whose `Range` exceeds 1; the only entries of
  `Range` at most 1 without it are a critter's (`MoopyStick`, `void` :17, `Race:Critter`) and a suicide weapon of
  `Range` 0 (`ScourgeMPWeapon`, `void` :291). The reach cutoff 0.55 therefore disagrees with 5.0.14 on exactly one
  catalog weapon, the behemoth's.
- **What the flag means** (sc2mapster mirror `sc2mapster/pages/Data__Weapons__Legacy.wikitext`, *Melee* option,
  paraphrased, never copied): a melee weapon fires only when its unit can path directly to the target (so never over a
  cliff), and the game's interface shows it as melee whatever its range. That is the distinction trial K needed: a
  ranged weapon fires from a distance over whatever stands between, so keeping a seen target costs it nothing but a
  walk to range; a melee weapon must reach the target's body, so keeping one it cannot reach leaves it stuck (§32.1
  item 2). StarCraft II already draws the line §31.7 tried to draw with a number.
- **The catalog carries it** (charter §3.3, data-driven): `WeaponSpec::melee` (`crates/sim_types/src/weapon.rs`, serde
  default `false`), set `true` on every catalog weapon whose game counterpart has `Options Melee`, each with its
  citation (plan `2026-11-10-spellcaster-mechanics` D-14, audited in its `WP5a`; e.g. the behemoth's `units.ron`
  comment "Options Melee: Ultralisk KaiserBlades, liberty WeaponData:430-439"). Today it is read by
  `RangedWeaponRange` (status range reductions), the Q0095 nudge of an engaged melee attacker (`nudge_radial`) and two
  frontier pocket tests (`!melee && max_range >= 4`). Every catalog weapon with `melee: true` has reach ≤ 1.0, every
  other has reach ≥ 2.0. `D-H11′` reads the flag through `UnitArchetype::weapon_against`, as the existing readers do:
  no identity, no constant, no recompilation to change a unit's class.

### 32.3 Survey of scopes

1. **The weapon's melee flag** (`WeaponSpec::melee`, 5.0.14 `Options Melee`). Sourced in data, already in the catalog
   and audited, no new constant or state; it removes the behemoth from the rule (battles 15 and 27 return to B
   exactly, §32.4) and keeps every catalog ranged weapon in it. On the harness it puts in scope every scratch weapon,
   whatever its reach, because `weapon_ron` never sets the flag (§32.4, §32.6). **Taken** (`D-H11′`).
2. **Bounded by whether the held target's firing position can be routed to.** Three existing signals were examined:
   (a) the terrain route search (`RouteSearch::Blocked` already abandons the chase: §31.7 item 2); (b) the progress
   stall (`STALL_ABANDON_TICKS`, 250 ticks, already abandons it); (c) the frontier's verdict on the held target's ring
   (`Open` or `Standby`), which acquisition cannot read today: it is not kept between ticks (`MovementMemory::slot` is
   `Some` for a `Stand` on a full ring and for a `Gap` alike, and `None` for a free own bearing point). A bound on (c)
   needs a new hashed field (a schema bump) written by the frontier and read by acquisition one tick late; when the
   ring fills, the frontier's own spill-over (`D-H7b`) moves the unit on the same tick before acquisition can see the
   flag, so K3's battle-27 switches would remain, renamed a fourth release item. A bound on (a) or (b) changes
   nothing: `ab` (§32.4) shows the extra give-ups are leash ends, which item 2 already allows. None of the three is in
   5.0.14 for a ranged weapon, which fires without a path (§32.2); for a melee weapon 5.0.14's own answer is the flag.
   **Not taken**: item 1 makes it unnecessary for every catalog unit, and the only units it would still serve are the
   harness's short-reach scratch weapons, which item 1 and §32.6 address at the source.
3. **Both** (the flag, and a route bound for ranged weapons). The route bound would act on no catalog unit (no ranged
   weapon under 2.0) and on harness archetypes that 5.0.14 does not contain; a mechanism with no case to judge it by.
   Not taken.
4. **Another cutoff** (e.g. reach ≤ 1.0, which happens to coincide with the flag on today's catalog and on 5.0.14). A
   magic number standing in for a field the data already has, and a tuned replacement for the failed one (S-H85
   forbade re-trying a scope; this amendment re-plans it from the data). Not taken.
5. **Unify the frontier's ring geometry with the flag too** (`TargetSpec::is_melee` from `WeaponSpec::melee`). Would
   give the behemoth a melee ring and move battles 14, 15 and 27 under every rule; a separate change with its own
   trial. Out of scope (§32.13).

### 32.4 Planning measurement (information; one run per arm, nothing iterated or tuned)

Arm **Kf** = B + `mkKp.py flag K Kf`: §31.7 as trial K built it (item 3 with the scratch `chase_in_reach` flag), with
the ranged test replaced by `!weapon.melee` (§32.5). Measured with trial K's tools and against trial K's B and BK
outputs (same crates, same tools).

| Measure | B | BK (§31.14) | **Kf** |
|---|---|---|---|
| Matrix: ranged switches / flip-flops / two-cycles, **by the melee flag** | 2,018 / 41 / 36 | 0 / 0 / 0 | **0 / 0 / 0** |
| Matrix: the same by the 0.55 cutoff (`rng` column) | 4,239 / 209 / 77 | 230 / 5 / 2 | 2,221 / 168 / 41 (all the behemoth's, = B's) |
| Matrix: melee switches / flip-flops by the flag | 71,584 / 19,202 | 67,760 / 17,474 | 70,192 / 17,969 |
| Showcase ranged switches | 21 | 0 | **0** |
| Matrix runs byte-identical | — | — | battles 15 and 27 = B on every seed; every other battle = BK on every seed |
| Moved battles (against B) | — | 15 | **13** (BK's less 15 and 27) |
| Classifier flags; verdicts dec / stall / set-up / clock | 0; 1,279 / 150 / 10 / 25 | 0; 1,277 / 150 / 10 / 27 | **0; 1,277 / 150 / 10 / 27** |
| Expectation misses | 2 (16b s5, s8) | 2 | **2** (the same) |
| Battles 41 / 39a / 31 | — | unmoved / no wipe, 7.88 / all decisive | **the same** |
| Clashes (classifier, pursuit probe) | — | — | = BK byte for byte |
| Showcase (`probe.txt`) | run P1 #20 t443–464; lane t296–616 P0 3 left | no run; t296–620 P0 4 left | **= BK byte for byte** |
| Harness, 13 families + mirror | — | 523 `enemy-press` scenes moved | **every `enemy-press` scene moved (1,000)**; the 12 other families and the mirror = BK (= B except the mirror) |
| `enemy-press` give-ups (B 95 %) | 3,059 [2,684, 3,427] | 4,636 | **6,334** |
| `enemy-press` `fo_move_max` / `fo_move_over` | 0.3632 / 5,124 | 0.4617 / 4,087 | **0.4617** / 2,316 |
| `enemy-press` `path` (B 95 %) | 1,710,779 [1,653,926, 1,768,047] | 1,750,600 | **1,783,636** |
| `enemy-press` `abandon_pursuit` paths (`ab`): leash / route | 1,903 / 17 | 3,582 / 17 | 5,355 / 24 |

- **The matrix and the showcase pass every bar of §31.10 on Kf**, K1 and K3 included: no switch between two live
  out-of-reach targets is left to a non-melee weapon, so K3 has nothing to trace, and the behemoth's chases are B's.
- **The harness fails (ii) worse than BK:** with the flag, every scratch weapon is "ranged" (`weapon_ron` writes no
  `melee`), so scenes of reach 0.25 and 0.5 move too (218 and 259 scenes; give-ups 879 → 1,518 and 943 → 2,002). All
  the extra give-ups are in the `idle` sub-family, and they are leash ends (`abandon_pursuit`'s leash path: 1,903 →
  5,355): a scratch "rifle" of reach 0.25–1.0 keeps an enemy inside the line it is pressed against and walks round the
  crowd after it until its leash runs out. `fo_move_max` is one scene's (seed 472, reach 0.75, 0.099 → 0.462, as on
  BK); the count of moving friend pairs above the overlap bar falls by half (5,124 → 2,316).
- **What this says.** The keep is right for a weapon that fires from range and wrong for one that must touch its
  target; the harness's `enemy-press`, `corridor` and `deep-queue` attackers (`CORRIDOR_RANGES`, 0.25–1.0),
  `surround-moving`'s (0.125–0.5) and `arc`'s shortest (0.1–1 of 0.1–4) are touch-range units (the doc comments of
  `deep-queue` and `surround-moving` call theirs "melee attackers") carried on a hitscan rifle with no melee flag only
  because nothing read the flag for them when the corpus was written. 5.0.14 has no non-melee weapon of those reaches
  (§32.2).

### 32.5 Rule `D-H11′` (Horizon only): a non-melee automatic chase keeps its target

§31.7 word for word, with one change: the chase is in scope when **the unit's weapon against the held target is not a
melee weapon** (`UnitArchetype::weapon_against(target's mover type, active siege weapon)` returns a `WeaponSpec` with
`melee == false`), in place of "`max_range` above `FRONTIER_MELEE_REACH_CUTOFF`". Items 1–3, the `chase_in_reach`
state (hashed, schema bump, provisional), the scope of orders (automatic attacks only; explicit attacks, holds,
tracking, `Solver` and `Legacy` unchanged, S-H57), "no constants" and the interaction with `D-H7r′` stand as §31.7
states them. A unit with no weapon against the target's mover type is outside the rule, as today.

- **Melee chases** (every weapon with `melee: true`, whatever its reach) keep today's re-pick with the frontier's
  spill-over, as §31.13 item 2 decided for melee; the behemoth is now among them, as in 5.0.14.
- **Source** (rustdoc in `WP80`): §31.5 for the keep, §32.2 for the scope.

### 32.6 The harness's scratch weapons carry the melee flag (`WP78`, an instrument change, test-only)

`weapon_ron` (`crates/sim_fixtures/src/harness/corpus.rs`) writes `melee: true` for a scratch weapon whose range is at
most 1.0 world unit and `melee: false` otherwise, with a doc comment citing §32.2 (every 5.0.14 weapon of `Range` ≤ 1
that a playable unit uses carries `Options Melee`, none of greater range does). The test-scene families then describe
what their doc comments say they are: the touch-range attackers of `enemy-press` (0.25–1.0), `corridor` and
`deep-queue` (0.25–1.0), `surround-moving` (0.125–0.5), `arc`'s attackers of reach 0.1, 0.5 and 1 (of 0.1–4) and
`enemy-press`'s attacking enemies (1.0) become melee; `arc`'s attackers of reach 2 and 4, the `stutter` family's
ranged attackers (4–6) and every other scratch weapon stay ranged; the mirror uses shipped archetypes and does not
change.

- **Why an instrument change and not a scope change.** The flag is the rule's scope because 5.0.14 says so; the
  harness's weapons contradict 5.0.14 at reach ≤ 1. Measuring a ranged keep rule on a hitscan weapon of reach 0.25 — a
  weapon no StarCraft II unit has — would judge the rule on a case outside its domain. The change is decided from the
  data (§32.2), not from the harness's numbers: it is the same line `WeaponSpec::melee` draws in the catalog, written
  once, for every family, and B is re-measured on it before any arm (S-H91).
- **What it moves on B by itself: a finding.** Of the flag's readers (§32.2) only `nudge_radial` acts in a harness
  scene (no status, no upgrade, no pocket test of reach ≥ 4 applies), so whatever moves on HB = B + `mkH.py` is the
  owner's Q0095 nudge (`D-δ`: allies may nudge an engaged melee attacker along its target's ring,
  `nudge_engaged_along_ring: true`) acting on the harness's touch-range attackers for the first time. It moves five
  families and makes four of them worse (rows of HB against B, one run, development 1–1,000):

  | family | moved | worse than B's 95 % interval |
  |---|---|---|
  | `arc` | 590 | done 12,161 → 11,800; `stuck_with_room` 10,114 → 27,094; answers 652 → 569; `fo_move_max` 0.040 → 0.047 |
  | `corridor` | 316 | none (give-ups 4 → 0; answers 706 → 726) |
  | `enemy-press` | 1,000 | `fo_move_max` 0.363 → **0.989** (seed 907; six more scenes 0.61–0.73); done 254 → 167 (interval edge); give-ups 3,059 → 3,233 (inside) |
  | `deep-queue` | 356 | done 3,658 → 3,531; `stuck_with_room` 122,077 → 425,777; answers 703 → 640 |
  | `surround-moving` | 1,000 | give-ups 1,177 → 1,242 |

  The shipped catalog's melee units (every `melee: true` weapon) have been nudged since Q0095; the matrix's melee
  battles measure that, the harness never did. HB is therefore the harness's faithful picture of today's `main`, and
  B's rows in these five families measured a world in which touch-range attackers were not nudged. The degradation is
  not this amendment's to fix: `WP78` traces it (seed 907 of `enemy-press` and the first moved scene of `arc` and
  `deep-queue`) and files it as a bug (from **B-310**) against Q0095's deviation; HB is the reference of every later
  harness bar, never B.
- **The planning arm HKf** (HB + `D-H11′`, i.e. `mkH.py` + `mkKp.py flag K Kf`) against HB: **every one of the 13
  families byte-identical** (no scratch weapon of a family with an automatic chase is non-melee any more; `stutter`'s
  ranged attackers attack explicitly); the mirror moves exactly as on Kf (its rows equal Kf's byte for byte; winners
  916 / 39 / 45 against 918 / 46 / 36, by column); `rows.py`: no family worse. With the instrument patched, the
  harness has no case on which `D-H11′` could fail except the mirror's shipped archetypes, where it passes.
- **Earlier evidence.** Harness figures recorded before `WP78` stay valid as recorded (each names its instrument);
  they are not comparable with figures after it in the five families above. `WP78` records HB's rows beside B's.

### 32.7 Tests

`D-H11′` (written in `WP80`; §31.9 tests 1–7 restated with the flag; red on the base where marked;
`crates/sim_core/tests/target_selection_tests.rs`, archetypes chosen by properties, no identity named, C5):

1. §31.9 tests 1–5 and 7 as written, the chooser's weapon being one with `melee: false` (a catalog archetype chosen by
   `!w.melee`, as `moving_back_in_band_under_the_solver` chooses one).
2. **Green before and after (restates §31.9 test 6):** a chooser whose weapon has `melee: true` **and a reach above
   the frontier's melee cutoff** (a catalog archetype chosen by both properties; the catalog has one) in test 1's
   scene switches as today; so does a `melee: true` chooser of reach 0.1; `Solver` and `Legacy` switch as today.
3. **Green before and after:** battle 27's scene in small (four such choosers against twelve melee enemies, one ring
   full): every switch is automatic targeting's or the spill-over's exactly as on the base (the run's state checksums
   equal with the rule on and off).
4. (`WP78`, `crates/sim_fixtures`) **Red:** `ScratchArchetype::ron` of a weapon of range 0.25, 0.5, 0.75 and 1 parses
   to a `WeaponSpec` with `melee == true`, of range 4 to one with `melee == false`; the corpus's family tests and
   known answers pass on the patched instrument (their expected values restated in `WP78` where `nudge_radial` moves
   them, each with its trace).

### 32.8 The rocking of §31.14 (P0 #7) and the chase that rocks (P0 #10), predicted for K′

Kf's showcase is BK's byte for byte (every showcase weapon has the same class under the flag and the cutoff: the pulse
bot's 5.0 ranged, the rhino beetle's 4.0 ranged and 0.1 melee). So K′ will show both:

- **P0 #7, ticks 972–1,227 (§31.14's observation).** Traced on BK's `probe.txt`: from tick 950 #7 has no target and
  walks its attack-move to (52.5, 52.5); three friends (#4, #5, #8) stand ahead of it firing at P1's structure #14 at
  8.125 centre to centre, beyond #7's own scan (5.5 edge to edge, 7.875 centre to centre for that structure), so #7
  never acquires it. Its route toggles between the straight line and a three-waypoint funnel round the friends
  (`corner` −1/0, `side_pref` swinging ±1,000), a closed cycle of 100 ticks (positions at ticks 1,000, 1,100 and 1,200
  agree to 0.001); its stall count climbs to 250 and `NoProgress` ends the order at tick 1,218. It is B-293's shape (a
  route that alternates under a unit that stays in place), in an attack-move without a target, in a unit that is alive
  only because the lane fight ended with four P0 survivors instead of three. `D-H11′` reads only
  `Engagement::Acquired` chases, so it cannot act on #7 in that window. **Predicted on K′: present, unchanged.**
  **Barred** by §32.9 (iii-b): it is reported, traced to its mechanism, and filed as a bug of the attack-move (number
  from **B-310**, or B-293's row extended if `WP79`'s trace shows B-293's alternation of two funnel waypoints), not
  counted against K′; any other rocking window that K′ shows and B does not must be traced the same way, and one the
  trace attributes to a kept chase fails the trial.
- **P0 #10, ticks 332–389 (not recorded in §31.14).** `rock2.py` on BK finds a rocking window under an attack (walked
  2.55, net 0.06, 6 route toggles): #10 keeps #18 (out of reach, out of scan) from tick 342 where B switched to
  #26 at tick 348 and fired from tick 360; on BK it walks back and forth and takes #26 only at tick 384, when #26
  enters its reach (item 1). That is the keep working as 5.0.14 words it, at a cost of ~36 ticks of fire for one unit;
  B itself has two shorter rocking windows under attacks (#10 t399–448, #11 t403–453). **Predicted on K′: present (57
  ticks).** Barred by §32.9 (iii-b): a kept chase that rocks for 100 contiguous ticks (the registered classifier's `R`
  length, §19.9) fails the trial.

### 32.9 Bars (registered now, before any build; development seeds and XD only)

**Arms.** **HB** = `main` at `WP79`'s base with `WP78`'s instrument (the harness patch is in the tree; the matrix,
clashes and showcase do not read it, so HB = B there), re-measured first (S-H91); **HBK′** = HB + `D-H11′` (`mkKp.py
flag K Kf`, item 3 with the scratch `chase_in_reach`). Tools: §31.10's, plus `rock2.py` (§31.14, sha256
`0cdb22a5da039e3e…`, defaults W = 30, walked ≥ 0.8, net ≤ 0.3) and `b294_probe.rs` with its `rng` column read from the
weapon's flag (`!melee`) instead of the 0.55 cutoff (a one-line instrument change made before HB is measured, its hash
in `PREREG.md`). One run each. Held-out sets forbidden (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016); XD
7,000,001–7,010,000 only on the built arm.

**Common bars** (§31.10 (i)–(vi), carried word for word against HB), with these readings:

- (i) as §31.10 (i). **Predicted:** no flag; verdicts 1,277 / 150 / 10 / 27; misses 2 (16b s5, s8); 13 moved battles,
  each attributed by its first moved seed's first difference (a B switch between live out-of-reach targets by a
  non-melee weapon, kept); battles 15 and 27 byte-identical to HB on every seed (no non-melee automatic chase); the
  new clock ends are battle 33 seeds 4, 20 and 3,203,386,110 (§31.14, traced there: a zealot analogue closing in the
  last 20 ticks) and seed 7's clock end becomes decisive.
- (ii) as §31.10 (ii), read against HB's rows and intervals. **Predicted byte-identical to HB:** every family whose
  scratch weapons are all melee or that has no automatic chase: `gap`, `arc`, `cross`, `corridor`, `corner`,
  `hold-line`, `enemy-press`, `deep-queue`, `wedge`, `hallway`, `stutter`, `surround-moving`, `lanes` (a move stops
  measurement, S-H89); the mirror may move (Kf: = BK, winners 916 / 39 / 45 against 918 / 46 / 36 by column,
  reported); `--permute 7` H-3 0 of 14,000; XD on the built arm.
- (iii-a) the showcase as §31.10 (iii). **Predicted:** no run (B's P1 #20 run goes with the switch that starts it);
  restated walk-away clause none over; lane fight t296–620, P0 wins with 4 left (no change of winner, S-H51 not
  triggered).
- (iii-b) **rocking (new):** `rock2.py` over the whole showcase for every armed unit. Every window of a unit whose
  automatic chase `D-H11′` kept in the window or the 25 ticks before it (`dbg` traces: a `decide_acquisition` call
  that kept `current` against a different `best`) is reported, and one such run of windows that spans 100 contiguous
  ticks or more fails the trial. Every other window that HBK′ shows and HB does not is traced to its mechanism and
  filed (§32.8); it does not fail the trial unless its trace shows `D-H11′` acting on that unit. **Predicted:** #10
  t332–389 (57 ticks, kept chase: reported, passes); #7 t972–1,227 (no target: filed);
  #11 t401–432 under an attack (B has t403–453), reported.
- (iv)–(vi) as §31.10.

**Trial K′ (`D-H11′`, HBK′ against HB):**

- **K1′ (the cause).** Switches between two live out-of-reach targets by non-melee weapons (the flag-read `rng`
  column): at most half of HB's in the matrix, flip-flops at most half of HB's; showcase at most half of HB's.
  **Predicted:** 2,018 / 41 → 0 / 0; showcase 21 → 0.
- **K2′ (the scope).** Every battle whose units' weapons are all melee-flagged or that has no automatic chase is
  byte-identical to HB on every run: the melee duels 9a, 10 and 11a, and battles 14, 15 and 27 (the behemoth's); a
  move stops measurement (S-H89). Melee switches and flip-flops reported per battle (predicted 71,584 / 19,202 →
  70,192 / 17,969, all the change in the battles with a non-melee pursuer).
- **K3′ (the release paths).** As K3: every switch by a non-melee weapon left on HBK′ traced on the first moved seed
  of each battle to item 1, 2 or 3; one outside them (a spill-over included) stops measurement (S-H89). **Predicted:**
  none to trace (0 left).

### 32.10 Stop rules (fixed in advance)

- **S-H91 (premise and instrument).** `WP79` starts only once `WP78` is on `main`. It re-measures HB with §32.9's
  tools and records every figure of §31.1 and §32.4 on it before any arm; every bar is read against HB. If HB's
  matrix, clashes or showcase differ from B's (`WP78` touches only `sim_fixtures`), or if a premise of §32.1 no longer
  holds (B's switches by non-melee weapons, 2,018, are mostly scan-range releases), the implementer stops and reports.
- **S-H92 (probe, `WP79`).** `D-H11′` is pre-registered in `WP79`'s `PREREG.md` exactly as §32.5 words it, the patch
  hashed before the arm is built, and run once. A failure of a common bar or K1′–K3′ sends the traces to the
  orchestrator; nothing is tuned (no other scope, no cutoff, no route bound, no margin, no cadence); `WP80` does not
  run.
- **S-H93 (build, `WP80`).** A built `D-H11′` that fails any bar is reverted; cause 2 stays in B-294's row.
- **S-H94 (instrument, `WP78`).** `WP78` changes only `weapon_ron` and the tests that read it. If HB moves a family's
  known answer or interval and the move does not trace to `nudge_radial` acting on a newly melee scratch weapon (or to
  `RangedWeaponRange`, which no harness scene uses), `WP78` stops and reports; so does an HB whose rows differ from
  §32.6's table (the planning HB). If the owner rejects the instrument change (§32.13), `WP79` does not run on the
  unpatched harness: trial K′ would fail (ii) by Kf's measurement (§32.4), and the orchestrator files the question of
  §32.13 first.
- **S-H88 (order) restated.** Trial G (`WP76`, `WP77`) runs only on a base with `D-H11′` kept, B′ = HBK′; §31.10's
  trial-G bars are read against it, with G2's reference (today's `main` before the keep) read as HB.
- **S-H89, S-H90, S-H51, S-H57** carry.

### 32.11 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP78` | Instrument: `weapon_ron` writes `melee` (§32.6), doc citing §32.2; test 4 of §32.7; the harness family tests and known answers restated where `nudge_radial` moves them, each traced; HB's rows recorded beside B's in evidence §10.44; a charter §6 short note in the commit (test-only) pointing here | S | this amendment on `main` | HB recorded; S-H94 not fired; a verifier's package gate green |
| `WP79` | Trial K′ probe: `PREREG.md` (hashed); HB re-measured (S-H91); arm HBK′ from `mkKp.py flag K Kf`; every bar of §32.9 except XD, C-0 and goldens; `rock2.py` traces of §32.8 and the filing of #7's rocking | M | `WP78` on `main` | per-arm table recorded; probe passed, or S-H92 reported |
| `WP80` | Only after `WP79` passes: build `D-H11′` as `WP75` would have (the flag latent first, then hashed with the schema bump, then the rule; rustdoc citing §31.5 and §32.2), tests 1–3 of §32.7; every bar on the built arm with XD, C-0 and the bench (S-H93); goldens and pins once; `DESIGN.md` B-294 (cause 2) restated | L | `WP79` passed | kept or reverted; records; a verifier's package gate green |

`WP74` and `WP75` are closed by §31.14 and this amendment (`WP75` replaced by `WP80`). Trial G (`WP76`, `WP77`) waits
for `WP80` kept. New bugs take numbers from **B-310** (or the next free at merge).

**`WP78` as built** (branch `hz-wp78`, on `main` `5080ce28`): `weapon_ron` writes `melee` from `is_melee_reach`
(range ≤ `MELEE_REACH_LIMIT`, 1.0; rustdoc citing §32.2); test 4 of §32.7 is `harness_tests.rs`
`a_scratch_weapon_of_touch_reach_parses_as_melee`; no family test or known answer needed restating; five
world-checksum pins of `horizon_pocket_tests`, `horizon_wp21_tests` and `horizon_wp23_tests` were restated, each
reproduced by the tree with `nudge_radial` off. HB equals §32.6's
planning HB in every row, and HB with `nudge_radial` off equals B scene for scene in the five moved families, so every
move traces to the Q0095 nudge (S-H94 not fired). Filed as **B-310**; `surround-moving`'s give-ups are the circling
target's own walk, not a defect (evidence §10.44, `WP78`).

**`WP79` as run** (branch `hz-wp79`, on `main` `5acd3df4`; evidence §10.44, `WP79`). Q0187's follow-up is unanswered,
so its default (b) holds: `D-H9` is not on `main`, and HB is today's `main` without it (§32.12's first case did not
occur). `PREREG.md` (sha256 `9d0ece625a280c8a…`) and the arm's patch (`mkKp.py flag K Kf`, unchanged, `a5fe8b82603d3ebc…`)
were hashed before HBK′ was built. **S-H91 holds:** HB's matrix, clashes and showcase are trial K's B byte for byte (the
autocast toggle, B-18 and `WP78` move none of them), its harness is `WP78`'s HB file for file, and every figure of §31.1
and §32.4 recurs (non-melee switches 2,018 / 41 / 36; scan-range releases 53 of 73). **Every bar run in `WP79` passes**,
each prediction of §32.9 met: K1′ 2,018 / 41 → 0 / 0, showcase 21 → 0; K2′ battles 9a, 10, 11a, 14, 15 and 27
byte-identical; K3′ nothing left to trace; (i) no flag, verdicts 1,277 / 150 / 10 / 27 with battle 33's three clock
ends, misses 2, 13 moved battles each attributed to a kept non-melee switch; (ii) the 13 families byte-identical to HB,
the mirror 916 / 39 / 45, `--permute 7` H-3 0 of 14,000; (iii-a) no run, lane fight t296–620 P0 with 4 left; (iii-b) the
one kept chase that rocks is #10's, 57 ticks (under the 100-tick bar); (v) `Solver` and `Legacy` byte-identical. P0
#7's rocking (ticks 972–1,227, no target, no keep) is filed as **B-312** against the attack-move (the next free
number on `main`; B-311 is Amendment 29's). S-H92 not fired; `WP80` waits for the orchestrator.

**`WP80` as built, and reverted under S-H93** (branch `hz-wp80`, from `main` `0fc96ef8`, with `main` `b2cb9a40` (B-18)
and `6842c55f` merged; evidence §10.47). `D-H11′` was built as `WP75` would have been: `MovementMemory::chase_in_reach`
latent and unhashed (`3b6162fc`; both goldens, the Horizon and Solver pins and the sandbox constant reproduce `main`),
then hashed at checksum schema 81 (`30395cdf`; both goldens, the 14 pins and the sandbox constant re-recorded for the schema bytes only), then the
rule in `decide_acquisition` (`0fc1224e`, `keeps_non_melee_chase`, rustdoc citing §31.5 and §32.2; WP79's arm word for
word) with tests 1–3 of §32.7 (`target_selection_tests`, the new `horizon_pursuit_detour_tests`, and
`target_acquisition` `melee_scope_tests`; the three keep tests red on the tree before the rule, the rest green before
and after, test 3's battle-27 checksum pinned before the rule and unchanged by it); `golden_replay` re-recorded once
(`ba7f0657`; first difference checkpoint 4, world tick 166, `blue_infantry` #13 keeping `red_siege` #34 out of reach
and out of scan where the tree before switched it to `red_psi` #21; green on native and `wasm32-wasip1`, debug and
release). **The built arm reproduces `WP79`'s HBK′ byte for byte** (showcase, matrix classifier and pursuit probe,
`Horizon` matrix, clashes, battle 41) and its base `WP79`'s HB; after B-18 merged, K1′ 2,020 / 41 / 36 → 0 / 0 / 0,
showcase 21 → 0, K2′ and K3′ as in `WP79`, (i) no flag, verdicts and misses as in `WP79`, the same 13 moved battles
each attributed to a kept non-melee chase (`KEEP` at the first difference), (ii) the 13 families byte-identical and the
mirror moving 452 scenes, no family worse, (v) CS = S and `Legacy` byte-identical. **It fails Amendment 30's battle-26
floor** (§34 item 4, a bar of this trial): `horizon_guard_tests` gives `Horizon`'s zerglings an engaged share of
0.33446 and 28.3964 strikes per 1,000 live unit-ticks with the rule, against the floor's 0.3372 and 28.70 and `main`'s
0.33723 and 28.7006 (both trees built cleanly; battle 26's first moved seed, 3,203,386,110, first differs at tick 20,
where colossus analogue #104 keeps zergling #69, out of reach, against #59). Guard 3
(`no_battle_times_out_under_horizon_where_solver_resolves_it`) also fails on battle 33's three clock ends that §32.9
(i) predicted and §31.14 traced to units still fighting; that guard's list would have been restated with the trace,
as `WP50` restated it, had the build been kept. **S-H93 fired:** the five commits are reverted (`18d8c1f9`; the crates
equal `main`'s), nothing was tuned, XD, C-0 and the bench were not run, and cause 2 stays in B-294's row. Trial G stays
blocked (S-H88). Whether a 5.0.14-sourced rule may restate guard 1's battle-26 floor under Q0190 (a), as B-18 itself
restated it, is the orchestrator's and owner's (the hand-back proposes Q0200, default: reverted).

### 32.12 If the owner later accepts `D-H9` (Q0187)

`D-H9` acts in the contact pass on friend pairs beside a straight wall; `D-H11′` in `decide_acquisition`. Neither
reads the other, but both move the showcase and battle 40, and Q0187 records `D-H9` moving `enemy-press`'s
`fo_move_max` (0.363 → 0.393). Sequencing:

- **Before `WP79` starts:** `D-H9` lands on `main`; `WP79`'s HB includes it and is re-measured (S-H91); §32.9's
  numerical predictions (byte-identity of battles 15 and 27, the showcase equal to BK's, the rocking windows) are void
  as numbers and stand only in form (battles and families without a non-melee automatic chase byte-identical to HB; no
  non-melee switch left); every bar stands as worded.
- **During `WP79`–`WP80`:** the base does not move mid-trial; `D-H9` waits for trial K′'s outcome, as §31's header
  ordered for SC.
- **After `WP80`:** `D-H9` is measured on top of `D-H11′`'s tree with its own bars (Amendment 25's, with `WP78`'s
  instrument: its `enemy-press` reference is HB's, not the one Q0187 quotes).

### 32.13 Records, decisions and out of scope

- **Decided (agent's call, charter §8).**
  1. `D-H11′`'s scope is the weapon's own melee flag (§32.3 item 1), sourced in 5.0.14's `Options Melee`. A route
     bound is not built (§32.3 items 2–3): no catalog weapon needs it, and 5.0.14 ties path-reachability to the melee
     flag itself.
  2. The harness's scratch weapons of reach ≤ 1 carry the melee flag (§32.6), from 5.0.14's data, before the trial;
     the instrument's reference moves to HB. Recorded so it can be brought back: if reverted, trial K′ is not run
     (S-H94).
  3. The frontier's ring geometry keeps its reach cutoff (§32.3 item 5); the behemoth stays a ring-geometry ranged
     unit under every pipeline until a plan unifies the two tests.
  4. The rocking of P0 #7 is filed as a defect of the targetless attack-move, not barred as the rule's (§32.8); a kept
     chase's rocking is barred at the classifier's 100 ticks.
- **For the owner (no question filed by this amendment).** Two things reach the owner through the orchestrator. (1)
  Decision 2 changes a shared measuring instrument and, by doing so, shows that the Q0095 nudge degrades the harness's
  touch-range crowds (§32.6's table): `WP78` files that as a bug with its trace, and the orchestrator decides whether
  it becomes a question about Q0095 itself. (2) If the owner prefers the harness unchanged, the alternative is a
  question: (a) accept `enemy-press` give-ups rising under the keep for touch-range "rifles" (Kf: 3,059 → 6,334, all
  leash ends; `path` and `fo_move_max` worse too), or (b) withdraw `D-H11` altogether; a draft is in the hand-back,
  and S-H94 holds `WP79` meanwhile.
- **Out of scope:** melee chases (§31.13 item 2); the frontier's melee test (decision 3); B-13's radius; trial G's
  rule; the attack-move rocking itself (its own fix, after it is filed).

## 33. Amendment 29 (planning agent, 2026-12-07) — B-310 Traced: the Nudge Is Given by Allies That Do Not Need Room; Rule `D-H13`, an Engaged Melee Attacker Is Nudged Along Its Ring Only by an Ally Seeking Room on That Ring; the `enemy-press` Crush Re-attributed to B-311; One Pre-registered Trial, Trial N (`WP81`–`WP82`)

- **Author:** a planning agent for the orchestrator. Charter §6, full plan: the rule moves battle outcomes, goldens,
  harness rows and (through melee battles) the matrix. **Planning base:** `main` `5acd3df4` (`WP78` merged; its crates
  equal `5080ce28` + `WP78`, so this base's harness is §10.44's HB, file for file). `D-H11′` (trial K′, `WP79`–`WP80`)
  is not on `main`; `D-H9` is withheld (Q0187's default). **Branch:** `b310-plan`.
- **Inputs:** Q0095 (option (b)) and Q0052's addendum (`D-δ`: "allies who need room may nudge an attacking unit
  sideways along its attack ring … never pushed out of attack range and never by enemies. A unit on Hold Position is
  never nudged"); Q0121's owner addendum (2026-11-29) and Q0164 (a) ("the 2026-11-29 rule is a permission, not a
  requirement to shove settled … allies"); Q0103 (battle 26's claim restated to the nudge); Q0190 (a genuine fix may
  restate the matrix battles it moves, each with a trace); `DESIGN.md` B-310; §32.6 and `WP78` as built; evidence
  §10.44 (`WP78` block); `movement/locomotion.rs` (`nudge_radial`, `apply_horizon_frontier`), `movement/collision.rs`
  (`solver_body`, `horizon_bodies`), `movement/solver/horizon_pass.rs` (`horizon_pair_action`,
  `accumulate_horizon_pair`), `movement/solver/horizon_band.rs` (`keep_horizon_rings`, `move_body` via
  `horizon_primitives.rs`), `movement/frontier.rs` (`FrontierAim`), `target_acquisition.rs` (`flee_from_attacker`);
  the owner's rules (2026-11-20 survey first, Q0162 no fitting, 2026-11-24 movement over matchup claims, 2026-11-29
  attackers pushable, holders never).
- **Evidence** (scratch, never committed; evidence §10.45): `~/scratch/b310-plan/` — see §33.4.

### 33.1 What B-310 is, traced (development seeds only)

Probe tree `~/scratch/b310-plan/wt` (detached `5acd3df4`), scratch prints only (`scripts/mkprobe.py`, part `d`: per tick
each watched entity's order and target; the solver's bodies at each stage of `solve_horizon` with their `held`,
`held_by_enemy`, `pinned` and `held_by_terrain` flags; every friend or enemy pair's contribution to a watched body;
`move_body`'s attempted, settled and admitted step; each pursuer's `FrontierAim`; part `n` turns `nudge_radial` off).
With the prints on, every row equals HB's (`enemy-press` 907 checked column for column). Three mechanisms, one per
family; the first two are the nudge's, the third is not a push at all.

1. **`arc` 856 (reach 0.1, cap 7, 20 attackers): the walker to a free slot carries the member along the ring into
   that slot — a bow wave.** From tick 76 attacker #15 walks clockwise round the outside of the ring (centre distance
   1.52–1.55, the ring's band ends at 0.975) to a free ring point; its frontier aim is `Gap` on every tick 80–89, as are
   those of #14 and #10. #15 touches ring member #21 from behind its counter-clockwise flank every tick (the pair is
   active on ticks 84–95), `horizon_pair_action` gives the engaged, nudge-carrying #21 half the separation
   (`a.party.engaged || b.party.engaged` → (50, 50)) and `keep_horizon_rings` curves it onto #21's circle: #21 slides
   38° → −11° (ticks 82–96), always about 24° ahead of #15, and ends on the bearing #15 was walking to (with the nudge
   off #15 stands there at −11° from tick 101, and #21 never moves from 39°). #20 is carried the same way by #14 and
   #10 (87° → 34°). The ring ends with six members and a 96.4° gap between #17 (−107°) and #21 (−11°); from tick 97
   every queued attacker's aim is `Stand` (the frontier's arcs, with their margins, hold no free point; the meter's
   `ring_has_room` finds one) and nobody moves again; done 7 → 6, `stuck_with_room` 0 → 2,009.
2. **`deep-queue` 316 (reach 0.25, 48 attackers, corridor 6 cells): the queue's walker to the corner slot presses the
   front, and the front slides into the corner.** Six attackers stand on the pillar's west arc at about 12° spacing
   (touching) by tick 30; the arc's two end slots against the corridor walls (−135° and 135°) are still free and the
   rear attackers' aims are `Gap` towards them (ticks 34–44). Second-rank #9, walking to the south corner, presses
   member #3 from behind (pair active every tick 36–44): #3 slides −161.8° → −159.1° and, member against member (the
   pre-existing (50, 50) of two engaged friends), carries #2 −148.8° → −147.3°, onto the edge of the corner slot; #7
   likewise closes the north corner (148.7° → 147.9°). From tick 45 every rear attacker's aim is `Stand`. With the nudge
   off #8 walks into −135° (tick 86) and #13 into 135° (tick 133): done 8; with it done 6 and all 42 queued attackers
   stuck with room from tick 274 (17,817 unit-ticks).
3. **`enemy-press` 907 (idle stance, 7 unarmed enemies of radius 1, 44 attackers of reach 0.25): no push closes the
   pair; two fleeing bodies walk into each other and the solver cannot part them.** Enemies #6 and #7 have no weapon, so
   each strike makes the struck one flee 5 world units straight away from its attacker (`flee_from_attacker`,
   `HELPLESS_FLEE_DISTANCE`). By tick 380 both stand against the map's north edge (y = 47, the edge less their radius)
   with attackers on their flanks along it — ring member #28 was slid round #6 from −119° to −179° (ticks 329–338,
   pressed by member #35, both engaged), #45 sits south-east of #7 — so the strikes come from the side and the flee
   goals point along the edge at each other: #6 to (47, 47), #7 to (45.82, 47) and, after a new strike at tick 429, to
   (45.19, 47). Their own `Move` steps (0.028 and 0.156 per tick) close the pair, 1.55 apart at tick 428 to 0.022 at
   tick 437 (the meter's 0.9889). Each tick the separation is planned (#6 −0.71, #7 +0.71 along x) and refused for both:
   the terrain probe slides each step along the edge, `closes_too_far` (`E-2`) then rejects the slid position against an
   attacker 0.06–0.07 away (#28 west of #6, #45 south-east of #7), `move_body` marks both `held`, and `A-2` hands each
   one's share to a partner that cannot take it. The same shape is the first friend pair over 0.3 in seeds 18, 484, 968,
   560 and 64 (all `idle` stance: fleeing bodies on `Move` orders along the east or south edge, both or one `held`), and
   B's own family maximum (seed 874, 0.363, nudge off) is this mechanism too. The nudge's part is indirect: the slides
   of mechanisms 1–2 change where the attackers stand round a fleeing body, hence where it flees and which side `E-2`
   closes. The solver's failure (two friends whose own walks deepen an overlap neither can take) exists without the
   nudge and is filed separately (§33.10, **B-311**). Seeds 554, 957, 526, 324 and 315, the family's worst on the
   `D-H13` arm, show the same shape (`enemy-press` 554: #5 and #6 walking head-on along the east edge, both `held`).

So the defect of mechanisms 1 and 2 is the same act: **an ally that has a free point of its own on the ring, and is
walking to it, slides the member it brushes towards that point**, so the member takes the room the ally was going to
use. Neither ally "needs room" from that member in Q0095's sense; the nudge gives the member the ally's room.

### 33.2 `D-δ`'s wording, and where today's code exceeds it

Q0095 asked whether an engaged melee unit may be "pushed a little sideways along its attack ring" so that a second
attacker, which otherwise "finds no room beside it", can stand beside it; the owner answered (b): "An attacking melee
unit may be nudged sideways along its attack ring by allies who need room, never pushed out of attack range and never
pushed by enemies", Hold Position never nudged (Q0052's `D-δ`: "allies who need room may nudge an attacking unit
sideways along its attack ring"). Q0121's addendum lets friends nudge attacking units within their band, and Q0164 (a)
reads that as "a permission, not a requirement". Today's `Horizon` contact pass gives the nudge to **every** friend in
contact: a mover passing by, an attacker of another enemy, an idle unit, and an ally walking past the member to a free
point elsewhere on the ring (`horizon_pair_action`, the branch `a.party.engaged || b.party.engaged` → (50, 50), reached
whenever the engaged member carries a nudge). The wording's condition, "who need room", is not implemented. Implementing
it narrows nothing the owner sanctioned: every ally that needs room on the member's ring keeps the nudge, never out of
range, never by an enemy, never on Hold Position; the switch (`contact.nudge_engaged_along_ring`, default on) and
`Solver`'s nudge are unchanged. It does change what the nudge did for allies that did not need room: battle 26's
zerglings still win every seed but with fewer left (29.8 → 17.4, §33.4), since fewer are carried round a colossus by
walkers making for points elsewhere; the owner's 2026-11-24 rule and Q0190 cover that restatement.

**What "needs room" means, read from the pursuer's own state.** Under `Horizon` every pursuer out of its band
records, each tick, the point of the target's ring it is making for (`apply_horizon_frontier` writes the `SlotClaim`):
its own bearing point when that is free (`FrontierAim::Straight`), the nearest free point when its own is blocked
(`Gap`), or where it stands when the ring holds none (`Stand`). An ally needs room from a member exactly when the
member stands where that ally's point needs space; the room a nudge makes is on the side of the member away from the
ally. So the nudge makes room for the ally when that slide moves the member **away from** the ally's point, and takes
the ally's room when it moves the member **towards** it (mechanisms 1–2). A friend with no point on the member's ring
this tick (a mover, an idle unit, an attacker of another enemy, a member already in its band) needs no room there.

### 33.3 Survey (owner, 2026-11-20: survey first; no fitting)

1. **Switch the nudge off, or narrow `D-δ`.** Forbidden by the orchestrator's brief and the owner's answer; not
   planned.
2. **Exclude walkers to a free point (`Gap`) altogether** (arm **HBr**, measured, §33.4): fixes `arc` 856,
   `deep-queue` 316 and `enemy-press` 907, but battle 26 (100 zerglings against 6 colossi), whose claim the owner had
   restated to the nudge (Q0103: "zerglings that pack round each colossus mostly overwhelm six colossi"), flips from 24
   zergling wins to 3 (21 expectation misses): zerglings walking round a colossus to free points pack the ring by
   sliding members **away** from their points. Excluding a whole aim removes room the owner's deviation gives;
   rejected.
3. **Exclude a member pushing a member** (no chain): leaves the bow wave of mechanism 1, where the walker is not a
   member; rejected as incomplete.
4. **A radial test** (the ally must walk at the target, not round it): needs a cone constant (tuning), and the
   `deep-queue` presser of mechanism 2 walks inward; rejected.
5. **The direction test** (chosen, arm **HBs**): the member slides only away from the point the ally is making for on
   that same ring. No constant: the sign of one dot product of quantities the tick already holds.
6. **Part two held friends whose own walks close on each other** (arm **HBw**, information, §33.4: at the end of the
   contact pass each body of a friend pair that `A-2` cannot part withdraws its own walk's closing part). That is
   mechanism 3's solver half; it is not the nudge, it acts with the nudge off, and it changes a pass outside `D-δ`.
   HBw halves the crush but leaves scenes over 0.3 (seed 484 on HBw + `D-H13`: the remaining closure is the engaged
   attackers' (0, 100) enemy share pressing the fleeing pair together), and as probed it lets attackers leave their
   band (no `band_admits` guard). Filed as **B-311** with these traces for its own plan (§33.10), not folded in here.

### 33.4 Planning measurement (information; one run per arm, each defined before it ran, nothing iterated on rows)

Arms on the planning base: **HB** (`main`; §10.44's rows, `arc`, `corridor` and `enemy-press` re-run here and
byte-identical); **HBn** (HB with `nudge_radial` off; = B in the harness, §10.44); **HBr** (excludes `Gap` walkers,
§33.3 item 2; matrix and six traced scenes only, rejected on the matrix before its harness ran); **HBs** = HB +
`D-H13` as §33.5 words it (`mkrule2.py`); **HBw** = HB + the held-pair withdrawal of §33.3 item 6 (`mkrule3.py`,
information for B-311; matrix and harness: it moves only `enemy-press`, 88 scenes, and one `surround-moving` scene);
**HBt** = HBs + HBw (the same). Harness development 1–1,000
(`rows.py` of §10.44); matrix 1,464 runs (`matchup_trace --all-battles --seeds 20`, the tree's fixture).

| Measure | HBn (nudge off) | HB | HBr | **HBs (`D-H13`)** | HBw | HBt |
|---|---|---|---|---|---|---|
| `arc` done / `stuck_with_room` / answers | 12,161 / 10,114 / 652 | 11,800 / 27,094 / 569 | — | **12,380 / 12,633 / 805** | — | = HBs |
| `deep-queue` done / stuck / answers | 3,658 / 122,077 / 703 | 3,531 / 425,777 / 640 | — | **3,649 / 89,634 / 709** | — | — |
| `corridor` done / give-ups / answers | 1,597 / 4 / 706 | 1,555 / 0 / 726 | — | **1,571 / 1 / 718** | — | = HBs |
| `surround-moving` give-ups / fill answers | 1,177 / 167 | 1,242 / 269 | — | **1,178 / 376** | — | — |
| `enemy-press` `fo_move_max` (scenes > 0.3) | 0.363 (4) | 0.989 (17) | — | **0.997 (16)** | 0.732 (7) | 0.641 (7) |
| `enemy-press` give-ups / done / `path` | 3,059 / 254 / 1,710,779 | 3,233 / 167 / 1,582,075 | — | **2,994 / 205 / 1,639,438** | 3,227 / 167 / 1,583,761 | 2,982 / 205 / 1,639,392 |
| `enemy-press` attacker band-leaving ticks | 0 | 0 | — | 1 | 59 | 44 |
| other 8 families | = B | — | — | **byte-identical to HB** | — | — |
| mirror (winners by column) | — | 918 / 46 / 36 | — | 920 / 43 / 37 (91 scenes moved) | — | — |
| Matrix: battles moved / expectation misses | — | — / 2 (16b s5, s8) | 18 / 25 (battle 26: 21) | **11 / 4** (38b s3, s15) | 3 / 2 | 11 / 4 |
| Battle 26 zergling wins / mean zerglings left | — | 24 / 29.8 | 3 / 1.4 | **24 / 17.4** | 24 / 29.8 | 24 / 17.4 |

Traced single scenes (HB → HBs): `arc` 856 done 6 → 7, stuck 2,009 → 0; `arc` 2 12 → 13; `deep-queue` 316 done 6 →
7, stuck 17,817 → 6,185; `corridor` 3 2 → 2; `enemy-press` 907 0.989 → 0.039, 18 0.730 → 0.035 (the crush moves to
other scenes: 554 0.997, 957, 526 — mechanism 3 each, §33.1).

- **`D-H13` removes the nudge's cost to the rings:** `arc` and `deep-queue` end at or better than the nudge-off world
  on done, stuck and answers (arc answers 805 against HBn's 652 and HB's 569), and `surround-moving` packs more often
  than on HB (fill answers 376) with fewer give-ups. `corridor`, Q0095's own family, keeps HB's figures inside HB's
  intervals except one give-up: `corridor` 314 (cap 4, five attackers): done equals expected, and the fifth attacker,
  for whom the ring holds no point (`Stand`), presses a member that may now slide away from it, makes no progress and
  gives its explicit order up (`NoProgress`), re-acquiring the pillar; on HB it stood without stall. A predicted miss
  of the standard give-up bar by one, recorded here and not tuned for (§33.8).
- **`enemy-press`'s crush is not the nudge's** (§33.1 item 3): with `D-H13` the family's worst pairs change scene but
  not count (16 scenes over 0.3); with the withdrawal of item 6 they halve. It goes to B-311.
- **The matrix:** 11 battles move, every one with melee units (9a, 10, 26, 27, 28, 29, 33, 36a, 36b, 38a, 38b); no
  winner changes except two seeds of 38b, where the marines now beat the zerglings (blue 0–1 survivors expected;
  StarCraft II's claim for 38b is that the marines win, so the move is toward 5.0.14); 33 has three clock ends against
  one. Battle 26's zerglings still win every seed, with fewer left (29.8 → 17.4): fewer zerglings are carried round a
  colossus by walkers making for points elsewhere. Showcase, clashes, `--permute`, C-0 and XD were not run (`WP81`).

### 33.5 Rule `D-H13` (Horizon only): an engaged melee attacker is nudged only by an ally that needs room on its ring

In a **friend** pair (A, B) of the `Horizon` contact pass in which A is engaged and carries `D-δ`'s nudge (an engaged
melee attacker within its band of a live target T, not holding, `nudge_engaged_along_ring` on) and B is **not**
engaged, A keeps its nudge for that pair — and so takes its share and slides along its ring as today — only when both
hold:

1. **B makes for a point of T's ring this tick:** B's chase ran this tick against T (it is out of its band and its
   frontier decided `Straight`, `Gap` or `Stand` on T) and recorded the point P it makes for (`SlotClaim::point`: the
   ring point of `Straight` and `Gap`, B's own position for `Stand`); and
2. **the slide makes room at P rather than taking it:** with r the vector from T's centre to A, t its left normal (the
   ring's tangent at A) and n = A − B (the direction in which the pair pushes A), the slide's tangential sense
   sign(n · t) and the direction to the ally's point sign((P − A) · t) are not the same (their product is ≤ 0); a zero
   tangential sense (B straight behind A on its radius) slides nothing and keeps no nudge.

Otherwise A is firm against B for that pair exactly as an engaged unit without a nudge is today (`horizon_pair_action`
gives (0, 100): B takes the separation; `keep_horizon_rings` treats A as `nudge.is_none()`). Everything else is
unchanged: two engaged friends keep their (50, 50); enemies never move A through this pass's friend rule; Hold
Position, immobile and unpushable units never carry a nudge (`nudge_radial`); a nudged slide never leaves the band
(`ring_step`, `band_admits`); `Solver` (`contact_shares`) and `Legacy` read none of it (S-H7, S-H57); the switch off
gives today's no-nudge behaviour bit for bit.

- **No constant, no identity.** One sign test of positions, the ring centre and the ally's own recorded point, read in
  the contact pass from data the movement phase already wrote this tick; nothing tunable. A `Stand` ally (the ring has
  no free point for it: Q0095's case, fragments of free arc on both sides of a member) always passes item 2 (P is its
  own position, so the slide is away from it); a `Straight` ally passes when the member slides off its bearing point;
  a `Gap` ally passes when the slide opens its way and fails when it carries the member ahead into its slot.
- **Determinism.** The ally's point is the tick's `SlotClaim`, written from the tick-start snapshot
  (`frontier_aim`), so it does not depend on the order pairs are visited; the test is integer signs of `i128`
  products, permutation-invariant (H-3).
- **Where it lives (for `WP82`).** The contact pass needs, per solver body, the ring point it makes for this tick and
  its target: a parallel slice of `HorizonSolverScratch` (beside `follows`), filled in `populate_solver_bodies` from the
  `SlotClaim` that `apply_horizon_frontier` wrote this tick for a body whose chase ran (a retained, sorted per-tick
  buffer of the movement workspace, cleared after the contact pass, like `fresh_command_ids`; no allocation in steady
  state). The test sits in `accumulate_horizon_pair` before `horizon_pair_action`, on the pair's copies of A and B
  (A's nudge cleared for that pair only). Rustdoc cites §33.1–§33.2, Q0095 and Q0052's `D-δ`.

### 33.6 Tests (written in `WP81` red where marked, kept in `WP82`; scenes chosen by properties, no identity, C5)

New file `crates/sim_core/tests/horizon_nudge_room_tests.rs` (`Horizon`, the shipped switch on; scratch archetypes
from `sim_fixtures`, a melee weapon by its flag):

1. **Red: a walker to a free point does not carry the member into it** (mechanism 1, small): an immobile enemy pillar,
   one engaged melee member A on its ring, a second attacker B ordered to attack the pillar from outside the ring on
   A's counter-clockwise side with the ring's free point beyond A clockwise (B's aim `Gap`). Over the walk, A's bearing
   round the pillar changes by less than one binary-angle sample of the ring walk, and B ends in its band. Red on the
   base (A is carried clockwise ahead of B).
2. **Green before and after: an ally with no free point still makes room** (Q0095's case): a corridor two bodies wide
   ending at an enemy, A engaged on the corridor's centre line, B behind and beside it (aim `Stand`). B ends within its
   band beside A, A never leaves its band (H-1b) and A's bearing changes away from B. With the switch off B stays
   behind (control: the nudge is what lets it in).
3. **Green before and after: the owner's rules**: a Hold Position member is never moved by a `Stand` ally; an enemy
   pressing a member never moves it along its ring through the friend rule; a nudged member never leaves its band
   (each over 200 ticks, every tick).
4. **Red: the harness's two traced scenes** (`sim_fixtures` corpus, development seeds): `arc` 856 ends with done
   equal to its expected count and no stuck-with-room tick; `deep-queue` 316 ends with done at least its expected
   count. Red on the base (6 of 7; 6).
5. **Unit (`horizon_pass.rs`):** the sign test of §33.5 item 2 on hand-placed bodies: slide away from P keeps the nudge,
   towards P drops it, n on A's radius drops it, an ally whose target differs drops it; bit-identical under body
   permutation (H-3), as `solve_horizon_is_bit_identical_across_body_permutations` does.
6. **Restated, not weakened:** `deceleration_attack_tests` `a_nudge_is_not_own_motion` and
   `a_nudge_never_delays_a_stopped_swing` nudge an attacker with a friend under a `Move` order, which `D-H13` no
   longer lets nudge it; their friend becomes an attacker of the same target that has no free point on the ring
   (`Stand`), and each test asserts at least one tick on which the attacker was moved by contact (so the property is
   exercised, not vacuous). The checksum pins of `horizon_pocket_tests`, `horizon_wp21_tests` and `horizon_wp23_tests`
   that `WP78` restated are restated again if they move, each reproduced by the tree with `D-H13` off.

### 33.7 Worlds predicted to move

`D-H13` changes a pair's shares only when an engaged member carries `D-δ`'s nudge and its non-engaged friend fails
§33.5, so it moves exactly the worlds in which such a pair touches:

- **Harness:** `arc` (reaches 0.1, 0.5 and 1), `corridor`, `enemy-press`, `deep-queue`, `surround-moving` and the
  mirror move; `gap`, `cross`, `corner`, `hold-line`, `wedge`, `hallway`, `lanes` (no enemy, no engaged unit) and
  `stutter` (no melee member) are byte-identical (HBs: so they are). Rows as §33.4's HBs column.
- **Matrix:** the battles with melee members (HBs: 9a, 10, 26, 27, 28, 29, 33, 36a, 36b, 38a, 38b); the melee duels
  of one attacker per side and every all-ranged battle are byte-identical (no friend of a member, or no member). After
  `D-H11′` lands the same battles move in form; the numbers are re-measured (§33.11).
- **Restatements (Q0190):** 38b on the seeds where the marines win (HBs: seeds 3 and 15), toward 5.0.14's claim,
  each with the trace of its first moved seed; battle 26's claim holds (no restatement); 33's new clock ends traced
  (§22.15 item 2).
- **Showcase and goldens:** move where a melee member is brushed by a friend that does not need room (the showcase's
  zealot analogues); the golden replay and the checksum pins of `horizon_pocket_tests`, `horizon_wp21_tests` and
  `horizon_wp23_tests` (all touch-range scratch scenes) are predicted to move, each restated once with the tree with
  `D-H13` off reproducing the old value.
- **Unchanged by construction:** `Solver`, `Legacy` (S-H57), the switch-off world, any battle or scene without an
  engaged melee member, Hold Position units, enemy pairs.

### 33.8 Bars (registered now, before any build; development seeds and XD only)

The harness bars below were written to `~/scratch/b310-plan/PREBARS.md` (sha256 `f55cc0664d30faa0…`) after six single
traced scenes of arm HBr and before any family run of a rule arm, and are carried here unchanged in substance; the
matrix bars N1–N3 follow from Q0095, Q0103 and Q0190; N5's change is recorded where it is made. **Arms.** **HB** =
`main` at `WP81`'s base (the harness instrument of `WP78`), re-measured first (S-H95); **HBn** = HB with `nudge_radial`
off (the nudge-off world; = B in the harness); **HBN** = HB + `D-H13` (`WP81`: the scratch patch `mkrule2.py`'s rule,
re-applied on the base and hashed in `PREREG.md`). Tools: §32.9's (`rows.py`, the classifier, `detour18.py`, `rock2.py`)
and `matchup_trace --all-battles --seeds 20` (1,464 runs, the tree's fixture). One run each. Held-out sets forbidden
(HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016); XD 7,000,001–7,010,000 only on the built arm (`WP82`), with the
same harness bars.

**Common bars** (§31.10 (i)–(vi), carried word for word against HB, (ii) with N4–N7's readings). **Predicted misses,
recorded and not tuned for:** (ii)'s give-up total over `gap`, `lanes`, `corner`, `hallway`, `corridor`, `deep-queue` by
one (`corridor` 314, §33.4: a fifth attacker beyond a full ring of four, done equal to expected); and `rows.py`'s
`path`, `mean_done_tick`, M1 and `fo_move_max` columns in `arc`, `deep-queue`, `enemy-press` and `surround-moving` (more
attackers reach the ring and more walk round it: `arc` `mean_done_tick` 98,646 → 102,541 with done 11,800 → 12,380;
`deep-queue` M1 0 → 3; `surround-moving` M1 0 → 1; `fo_move_max` `arc` 0.047 → 0.052 and `deep-queue` 0.063 → 0.093,
with `fo_move_over` `arc` 0 → 1 and `deep-queue` 8 → 54 against HBn's 0 and 235). Each is traced in `WP81` on its worst
scene; one whose trace shows a unit stalled with a reachable point, a holder moved or a member out of band fails the
trial (S-H98).

**Trial N (`D-H13`, HBN against HB):**

- **N1 (the deviation's own case).** §33.6 test 2 green on HBN and red with the switch off; §33.6 test 3 green.
  `corridor` (Q0095's family): done, answers and give-ups not worse than HB (point, or inside HB's 95 % interval).
  **Predicted:** done 1,571 and answers 718 pass; give-ups 0 → 1 the predicted miss above (`corridor` 314).
- **N2 (the deviation's documented outcome).** Battle 26's restated claim (Q0103) holds on every one of its 24 seeds
  (expectation met; zerglings win), and its zerglings' summed engaged ticks are reported beside HB's. **Predicted:**
  pass, 24 of 24, zerglings left 29.8 → 17.4 (HBr, which failed this, is why §33.5 is not an aim exclusion).
- **N3 (the matrix).** Expectation misses not above HB's except a battle restated under Q0190 with the trace of its
  first moved seed showing `D-H13` withholding a share and the units then engaging (never a stall, never a unit left
  standing with a reachable target); no classifier flag; every moved battle attributed on its first moved seed to a
  pair in which `D-H13` withheld a share (a first difference at a contact pair whose member carried a nudge and whose
  partner did not pass §33.5); every new clock end traced to units still fighting at the clock (§22.15 item 2).
  **Predicted:** 11 battles moved (§33.7); misses 2 → 4, the two new ones 38b seeds 3 and 15 (the marines win,
  toward 5.0.14's claim), restated with their traces; 33's two new clock ends traced.
- **N4 (the cause, `arc` and `deep-queue`).** done, `stuck_with_room` and answers each no worse than **HBn** (point, or
  inside HBn's 95 % interval) and no worse than HB: a nudge given only to allies who need room never leaves a ring
  shorter than no nudge. **Predicted:** pass (§33.4).
- **N5 (`enemy-press`).** give-ups and done not worse than HB (point, or inside HB's 95 % interval); `fo_move_max` and
  the scenes over 0.3 reported beside HBn's and HB's, not barred here: §33.1 item 3 and HBs show the crush is not the
  nudge's (B-311). `PREBARS.md` had barred `fo_move_max` at HBn's 0.3632 on B-310's attribution to the nudge; the trace
  overturned that attribution, so the bar goes to B-311's plan with the mechanism, and this change is recorded here
  rather than made silently. **Predicted:** pass (give-ups 2,994, done 205); `fo_move_max` 0.997 reported.
- **N6 (`surround-moving`).** fill answers not below HB's 95 % interval; attackers' give-ups (the circling target's own
  `NoProgress`, §10.44, excluded) not above HB's.
- **N7 (reach).** `gap`, `cross`, `corner`, `hold-line`, `wedge`, `hallway`, `lanes` (no enemy) and `stutter` (no
  melee member) byte-identical to HB; the mirror may move, `rows.py` not worse; `--permute 7` H-3 0 of 14,000.
- **N8 (cost).** C-0 every row ≥ 54 projected ticks per second; the release bench every scenario ≥ 25; the
  sync/allocation tests unchanged (the per-tick buffer is retained).

### 33.9 Stop rules (fixed in advance)

- **S-H95 (premise).** `WP81` starts from `main` as it then stands and re-measures HB and HBn with §33.8's tools before
  any arm; every bar is read against that HB (and N4–N5 against that HBn). If mechanisms 1–2 no longer reproduce on HB
  (`arc` 856 and `deep-queue` 316 short, their pushers' aims `Gap`), the implementer stops and reports.
- **S-H96 (probe, `WP81`).** `D-H13` is pre-registered in `WP81`'s `PREREG.md` exactly as §33.5 words it, the patch
  hashed before the arm is built, and run once. A failed bar sends the traces to the orchestrator; nothing is tuned
  (no other direction test, no margin or cone, no aim excluded or added, no constant); `WP82` does not run.
- **S-H97 (build, `WP82`).** The built rule must reproduce HBN's harness rows and matrix rows byte for byte on the
  same base (the probe's per-tick list and the build's slice are the same data); a difference stops and is traced. A
  built `D-H13` that fails any bar, XD included, is reverted; B-310 stays open with this amendment's traces.
- **S-H98 (owner's rules).** A Hold Position unit moved, an enemy's push changed, a member pushed out of its band by
  a friend (HBs shows one attacker-tick outside its band in `enemy-press` 794, HB none: `WP81` traces it; a fleeing
  target walking off its attackers is not a push), or test 2
  red stops the WP and goes to the orchestrator (the deviation's own case must never be lost).
- **S-H99 (order with trial K′).** §33.11.
- **S-H51, S-H57, S-H89, S-H90** carry (S-H89 reads "a family or battle predicted byte-identical that moves, or a moved
  scene or battle whose trace shows no share withheld by `D-H13`").

### 33.10 Records, decisions and out of scope

- **Decided (agent's call, charter §8).**
  1. `D-δ`'s wording is unchanged and so is its switch; `D-H13` implements its condition "allies who need room"
     (§33.2). No owner question is filed: the reading keeps every case the owner named (Q0095's second attacker, a
     `Stand` ally) and Q0164 (a) already reads the nudge as a permission. If the orchestrator reads "need room" to
     include an ally walking past the member to a free point of its own, the question in the hand-back is filed instead
     and `WP81` waits on it.
  2. Arm HBr (exclude `Gap` walkers) is recorded and rejected for battle 26 (§33.3 item 2); the direction test is the
     rule, defined from mechanism 1 and the owner's battle-26 outcome, not from any family's rows; it was fixed before
     HBs's harness rows were read, and §33.8's harness bars (but N5, changed with its reason) before any rule arm's
     family rows (`PREBARS.md`).
  3. Mechanism 3's solver half (two friends whose own walks close on each other while `E-2` and terrain refuse both
     corrections) is not the nudge: filed as **B-311** in `DESIGN.md` by this amendment, with §33.1 item 3's trace, B's
     own instance (seed 874, 0.363, nudge off) and arms HBw and HBt (§33.4), for its own plan. B-310's `enemy-press`
     clause is re-attributed to it; `D-H13` does not claim to fix it (N5).
  4. The planner's same-target shadow shrink (`nudges_same_target`, reach-based) is left as it is: B ran with it and
     the anchored member, and its rows are the nudge-off world.
- **Out of scope:** `Solver`'s nudge (`contact_shares`; `Solver` is kept for regression runs only); the frontier's
  arc margins against the meter's `ring_has_room` (the `Stand` of mechanism 1 with a 96° gap is the frontier's own
  geometry; reported, not changed); the flee rule of unarmed units (5.0.14's); B-311's fix; `D-H9`, `D-H11′`, trial G.

### 33.11 Ordering with trial K′ (`WP79`–`WP80`), which may run concurrently

`D-H11′` acts in `decide_acquisition` on non-melee automatic chases; `D-H13` in the contact pass on melee members'
friend pairs. Neither reads the other's state, but both move matrix battles (K′'s 13 battles with a non-melee automatic
chase; trial N's melee battles, of which 26, 28, 29, 33, 36a/b and 38a/b also hold ranged units) and both re-record
goldens.

- **The harness is K′-invariant:** HKf equals HB in all 13 families (§32.6), so N4–N7 read the same on a base with or
  without `D-H11′`; `WP81` may measure them concurrently with `WP79`–`WP80`.
- **`WP81` runs on `main` as it stands when it starts** and does not move its base mid-trial. If `WP80` lands while
  `WP81` runs, `WP81` finishes on its base and its matrix verdicts are re-read by `WP82` (below).
- **`WP82` (the build) starts only after trial K′'s outcome is on `main`** (`WP80` kept and merged, or K′ stopped or
  reverted): its HB is then re-measured on that `main` (S-H95 again) and N2–N3 and the common bars are read against
  it; §33.7's matrix predictions stand in form (which battles, why) and are void as numbers. Goldens are re-recorded
  once by `WP82`, on top of `WP80`'s.
- **If `WP82` were to land first** (K′ stopped before `WP80`), `WP80`'s S-H91 re-measure includes `D-H13`; K2′'s
  byte-identity of the melee battles (9a, 10, 11a, 14, 15, 27) is then read against that re-measured HB, where `D-H13`
  has already acted, so it still holds as worded.
- One building agent per rule, never both merging at once; one `cargo gate` at a time (charter §4, §7).

### 33.12 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP81` | Trial N probe: `PREREG.md` (§33.5 verbatim, the patch hashed); HB and HBn re-measured (S-H95); arm HBN; every bar of §33.8 except XD, C-0 and goldens; traces of the first moved seed of each moved battle and of `arc` 856, `deep-queue` 316, `enemy-press` 907; tests 1, 4 and 5 of §33.6 written and shown red on HB; evidence §10.45 (the probe's block) | M | this amendment on `main` | per-arm table recorded; probe passed, or S-H96 reported |
| `WP82` | Only after `WP81` passes and trial K′'s outcome is on `main` (§33.11): build `D-H13` (§33.5) with rustdoc citing §33.1–§33.2, Q0095 and Q0052; tests 1–6 of §33.6; HBN reproduced byte for byte (S-H97); every bar with XD, C-0 and the bench; goldens and pins once; matrix restatements under Q0190 with traces; `DESIGN.md` B-310 fixed (or left open with S-H97's traces) | L | `WP81` passed; K′ resolved | kept or reverted; records; a verifier's package gate green |

**File ownership.** `WP81`: scratch only, `crates/sim_core/tests/horizon_nudge_room_tests.rs` (new, red tests; on a
branch, merged only with `WP82`), evidence §10.45. `WP82`: `crates/sim_core/src/movement/solver/horizon_pass.rs`
(`HorizonSolverScratch`, `accumulate_horizon_pair`), `crates/sim_core/src/movement/collision.rs`
(`populate_solver_bodies`), `crates/sim_core/src/movement/locomotion.rs` (`apply_horizon_frontier` records the
tick's point), `crates/sim_core/src/movement/mod.rs` (the retained per-tick buffer), the tests of §33.6, the pins and
goldens, `crates/sim_core/tests/fixtures/matchup_matrix.ron` (restatements only), `DESIGN.md` (B-310), this plan's
"as built" note and evidence §10.45. Neither WP touches `frontier.rs`, `horizon.rs`, `target_acquisition.rs` or the
catalog; `WP80` owns `target_acquisition.rs`, `sim_types` and the schema bump, so the two builds share only the goldens
and the matrix fixture, which `WP82` re-records after `WP80` (§33.11).

New bugs take numbers from **B-312** (B-311 is taken by §33.10 item 3).

**`WP81` as run** (orchestrator's record, 2026-12-08; branch `hz-wp81` `616689ec` on `main` `0fc96ef8`; evidence
§10.45, `WP81`; records `~/scratch/hz-wp81/`). S-H95 held: HB equals the planning HB file for file, and HBN reproduces
the planning arm. **The probe failed: S-H98 fired twice.** By S-H96, nothing was tuned, `WP82` does not run, and B-310
stays open.
- **Stall with a reachable point.** `corridor` 314 carries the predicted give-up. Its fifth attacker aims `Gap` at a
  free corner point past ring member #2 by the wall, for 922 ticks. On HB its push slides #2 into that passage. On
  HBN, `D-H13` withholds the slide as designed, and the passage stays open (0.835 wide for a 0.75 body). The attacker
  rocks on a 40-tick cycle without entering, and its stuck-with-room ticks rise 28 → 547. `corridor` 96 has the same
  shape (0 → 546). The rocking exists on HB while that corner is open; `D-H13` prolongs it. Filed as **B-318**.
- **Out-of-band push.** In `enemy-press` 794 at tick 376, two allies push attacker #16 0.0144, to 1.570 from its
  target against a band edge of 1.5625. One push is the 50/50 share between two engaged members, and the other is a
  share `D-H13` keeps. HB allows both, and the band guard passes the sum 0.008 past the edge. Filed as **B-319**.
- **Bars.** Every other bar run passed: N2 battle 26 24/24; N4 `arc` stuck-with-room 27,094 → 12,633 and
  `deep-queue` 425,777 → 89,634; N5; N6; N7's eight families byte-identical; the showcase byte-identical. The
  predicted column misses came in exactly at their predicted values, which Q0192 (a) accepted in advance.
- **Q0192 (a) does not reach these.** It accepted the predicted misses only "as long as no trace shows a real stall
  with a reachable point … or an out-of-band push". Both fired.
- **A correction to §33.4 and §33.7.** Battle 38b's move under `D-H13` reads the wrong way there. On HBN seeds 3 and
  15, the **zerglings** (blue) beat the marines on Hold Position. That is away from 5.0.14's claim, not toward it.
- **Test 1 (§33.6).** Its bound ("changes by less than one ring-walk sample") is red on HBN too: once past the
  member, the walker pushes it 13.8° away from the walker's own point, which §33.5 allows. A directional bound would
  read HB red (−14.3°) and HBN green (0.0°). Any successor plan words the test that way.
- **The red tests.** Tests 1, 4 and 5 stay on `hz-wp81`, not merged. Test 5 needs the per-body ring point `WP82`
  would add.

A successor to trial N must handle B-318, keeping a corner a ring walker cannot enter from being offered, before it
withholds the nudge. B-319 is a band-guard tolerance defect of HB itself.


## 34. Amendment 30 (orchestrator, 2026-12-08) — Guard 1's Battle-26 Bar After B-18: Restated to a Fixed Floor; the Shortfall Against `Solver` Filed as B-313

- **Author:** the orchestrator. Charter §6, short note: a test bar restated, no code or rule change. **Base:** `main`
  `b4d4f297`.
- **Trigger.** sc2-deviation-fixes Amendment 30 (B-18, the Colossus' second sweep strikes, branch `b18-build`) makes
  each Colossus shot strike every unit on its line twice, as 5.0.14 does. Its package gate is red on one test only,
  `horizon_guard_tests::battle_26_zerglings_engage_at_least_as_solver_does` (guard 1 of §11.13, `WP18`), which asks
  `Horizon`'s mean zergling engaged share and strikes per 1,000 live unit-ticks over the 24 development seeds to
  reach `Solver`'s per-seed mean less its 95 % bootstrap half-width. Figures (evidence of the sc2-deviation-fixes plan,
  §21.5; logs `~/scratch/b18-build/guard-branch.log`, `guard-main.log`):

  | Tree | `Horizon` engaged share | `Solver` mean (lower bound) | `Horizon` strikes / 1,000 | `Solver` mean (lower bound) |
  |---|---:|---:|---:|---:|
  | `main` `5acd3df4` | 0.3272 | 0.3147 (0.3078) | 27.74 | 26.69 (26.10) |
  | `b18-build` `12f8408e` | 0.33723 | 0.35400 (0.34576) | 28.7006 | 30.2086 (29.5942) |

  Both pipelines' zerglings engage and strike more than on `main` (the colossi kill faster, so fewer zerglings stand
  blocked in the rear); `Solver`'s rise more. No `Horizon` run times out and no seed shows a stall (the B-18 traces,
  §21.4 there), so this is not the behaviour the guard was written to catch, but `Horizon` now engages less than
  `Solver` on this battle, which the guard's intent forbids.

- **Decision.** The B-18 fix is a genuine 5.0.14 fix and is not held (Q0190 (a)). The guard keeps its intent and is
  not loosened to a margin: its battle-26 bar becomes a **fixed no-regression floor at the fixed tree's `Horizon`
  figures**, as battle 27's already is (§11.13 (1), `BATTLE_27_*_FLOOR`), and the shortfall against `Solver` is filed
  as **B-313** (`DESIGN.md` §4). When B-313 is fixed, the relative bar returns.
  1. `battle_26_zerglings_engage_at_least_as_solver_does` is renamed
     `battle_26_zerglings_keep_the_restated_floor` and asserts, over the 24 development seeds, mean engaged share
     ≥ `BATTLE_26_ENGAGED_FLOOR = 0.3372` and mean strikes per 1,000 live unit-ticks ≥
     `BATTLE_26_STRIKES_FLOOR = 28.70` (the `b18-build` figures truncated to four and two places), plus the existing
     no-time-out assertion. Each constant's rustdoc cites this section, B-18 and B-313.
  2. The test still plays `Solver` on the same seeds and prints both pipelines' means and `Solver`'s bootstrap lower
     bound (one `eprintln!` line), so the gap B-313 names stays visible on every package and full gate.
  3. The module's `//!` paragraph on guard 1 is reworded to match (battle 26: restated floor pending B-313; battle 27
     unchanged). No other guard changes.
  4. If a later `Horizon` trial (K′ `WP80`, N `WP82`) moves battle 26, its bars already include this guard; a trial
     that lowers either figure below the floor fails it, and one that closes the gap to `Solver` reports it so the
     relative bar can be restored with B-313 fixed.
- **Who builds it.** The B-18 branch (`b18-build`), in the same package as Amendment 30 of the sc2-deviation-fixes
  plan: the test change, `cargo gate package` after merging `main`, and B-18's merge.
- **Out of scope.** Tracing B-313's mechanism (a planning item: which `Horizon` stage leaves battle 26's zerglings
  less engaged than `Solver`'s once the colossi strike twice; the per-seed figures single out development seeds whose
  `Horizon` share is lowest, 0.285 to 0.302, against `Solver`'s 0.306 to 0.386).

New bugs take numbers from **B-314**; the next `Horizon` amendment is **Amendment 31** (§35).

## 35. Amendment 31 (planning agent, 2026-12-08) — B-311 Traced: a Friend Pair the Contact Pass Cannot Part Is Deepened Every Tick by Its Own Tick's Motion; Rule `D-H14`, a Contact Island the Pass Leaves Deeper Than Its Tick Start Is Rolled Back Towards It Together (Conservative Advancement); One Pre-registered Trial, Trial P (`WP83`–`WP85`)

- **Author:** a planning agent for the orchestrator. Charter §6, full plan: the rule moves harness rows, golden
  replays and matrix battles. **Planning base:** `main` `0fc96ef8`. Its movement code equals `5acd3df4`'s (nothing
  under `crates/sim_core/src/movement/`, `target_acquisition.rs` or the harness changed since), and its harness is
  §10.44's HB file for file: `enemy-press`, `arc` and `corridor` were re-run here and are byte-identical. `D-H11′`
  (trial K′, `WP80` building) and `D-H13` (trial N, `WP81` probe running) are not on `main`; `D-H9` is withheld
  (Q0187's default). **Branch:** `b311-plan`.
- **Inputs:** `DESIGN.md` B-311 and B-310; §33.1 item 3, §33.3 item 6, §33.4 (arms HBw, HBt) and §33.10 item 3;
  evidence §10.45; `movement/solver/horizon_pass.rs` (`solve_horizon`, `accumulate_horizon_pair`,
  `horizon_pair_action`, `enemy_pair_action`), `movement/solver/horizon_primitives.rs` (`place_committed`,
  `move_body`, `closes_too_far`, `band_admits`), `movement/solver/horizon_band.rs` (`run_horizon_subpass_b`,
  `restore_bands`), `movement/collision.rs` (`horizon_terrain_step`), `movement/flee.rs` and `target_acquisition.rs`
  (`flee_from_attacker`); the owner's rules (2026-11-20 survey first, Q0162 no fitting, 2026-11-24 movement over
  matchup claims, Q0190 (a) a genuine fix restates the battles it moves with a trace, 2026-11-29 attackers pushable by
  allies within their band, Hold Position never moved, enemies never push).
- **Evidence** (scratch, never committed; evidence §10.46): `~/scratch/b311-plan/` — see §35.4.

### 35.1 What B-311 is, traced (development seeds only)

Probe tree `~/scratch/b311-plan/wt` (detached `0fc96ef8`), Amendment 29's probe parts (`mkprobe.py` part `d`: per
tick each body's order and target; the solver's bodies at each stage of `solve_horizon` with their `held`,
`held_by_enemy`, `pinned` and `held_by_terrain` flags; pair contributions; `move_body`'s attempted, settled and
admitted step). With the prints on, `enemy-press` 907 reproduces HB's row (`fo_move_max` 0.98887).

1. **`enemy-press` 907 (idle stance, unarmed enemies of radius 1): two bodies walking head-on along the north edge
   (y = 47) into a pocket no wider than one of them.** As §33.1 item 3 traced: #6 flees east to (47, 47), #7 west to
   (45.19, 47); attackers stand west of #6 (#28, gap 0.03), south of both (#11, #45) and south-east of #7 (#26). From
   tick 384 both are `held`, and every tick their `Move` steps (0.028 and 0.156) are applied by `place_committed`,
   which bounds walks against enemies only (`E-2`). The pass then plans the separation along x (±0.37 per body per
   iteration) and refuses it for both: #7's step is slid by the edge (its +y part removed) and the slid point closes
   on #26 beyond `E-2`'s allowance, so `move_body` keeps #7 where it is; #6 can go back only to its own tick start
   (#28's limit). Nothing undoes the walks: 1.55 apart at tick 428, 0.022 at tick 437.
2. **`enemy-press` 18: a walker pressing an idle friend pinned on the east edge, its correction short of its walk.**
   #1 (`Move` to (47.13, 28.33)) walks 0.186 per tick into idle #3, `held` and `pinned` against the edge; `A-2` hands
   the whole separation to #1, whose correction enemies #53 and #47 (gaps 0.00 and 0.09) bound to 0.169–0.185, so the
   pair ends 0.002–0.02 deeper every tick. #1 is not `held` (it took more than half its correction).
3. **`enemy-press` 968 and 484: head-on walkers along the east edge whose step the pass undoes on most ticks, not
   all.** 968: #2 and #4 walk 0.034 per tick at each other; the pass returns #4's walk every tick and #2's on three
   ticks of four; on the fourth, #2's correction is refused (`closes_too_far` against #16) and the pair closes 0.033.
   484 is the same, plus the engaged attackers' enemy share (`enemy_pair_action` gives an unengaged body the whole
   separation from an engaged attacker) pressing the pair together (§33.3 item 6, arm HBt).
4. **The common defect.** In every traced scene the overlap grows only on ticks on which the contact pass, for
   whatever reason (a terrain slide then `E-2`, a band, a partner that cannot move), fails to give back the closing
   its own tick's motion produced; the next tick starts from the deeper pair and the walks close it again. The pass
   has no rule that a friend pair it cannot part must at least not end a tick deeper than it began it. `B` (= HBn,
   the nudge off) shows the same mechanism in its family maximum (874, 0.363; §33.1 item 3); the nudge is not
   involved (§33.4: `D-H13` moves the crush between scenes without changing its count).
5. **What the rule arms' traces added** (§35.4; each trace preceded the arm it motivated): (a) a "both `held`" test
   misses item 2 (#1 is not `held`); (b) a pair that comes into contact in the pass's last iteration is missing from
   a list read before the final refresh (64, pair (1, 2)); (c) judging `E-2` from the current position counts a
   return towards the tick start as new closing (968: #2 refused 165 times against #16, which it had walked away
   from); (d) **pair-wise rollbacks do not compose**: in 64 pair (1, 2) is restored, then pair (1, 4)'s rollback
   returns #1 to its tick start, back into #2 (tick 283); (e) a free body rolled back into a partner that moved but
   cannot return leaves that pair deep (`surround-moving` 625, tick 130: walker #31 back at its start beside engaged
   #30, whose return the band refuses; 0.122); (f) **freedom is judged at the tick start but admission at the
   island's fraction**: in `lanes` 333 (no enemy) #21's fractional point is slid by terrain and refused while #13
   rolls back into it (tick 182, 0.119).

### 35.2 StarCraft II 5.0.14 basis

Unarmed units fleeing an attacker are 5.0.14's behaviour and stay as they are (§33.10, out of scope). StarCraft II
does not let two ground units of one player come to share a position by walking into each other: separation keeps
friendly units apart, and a unit whose way is blocked by a friend that cannot move stops at contact. No 5.0.14 data
value governs this; it is an internal property of the contact pass, and the fix is a correction of `Horizon`'s
solver, not a deviation. The owner's rules are untouched by construction: Hold Position and immobile bodies never
roll back, enemies' pushes are unchanged (`E-2` and `enemy_pair_action` are not touched), and a rolled-back body never
leaves its weapon band (§35.5 item 6).

### 35.3 Survey (owner, 2026-11-20: survey first; no fitting)

1. **Velocity-level contact constraints** (sequential impulses with Baumgarte stabilisation; Catto, "Iterative
   Dynamics with Temporal Coherence", GDC 2005): a contact allows no relative approach along its normal. Applied to
   every friend contact it would forbid a mover's walk from pressing an idle friend at all, which the pass's
   mover/idle shares (`D-4`) and the owner's 2026-11-29 nudge rely on. Too broad; rejected.
2. **ORCA / RVO** (van den Berg, Lin and Manocha, ICRA 2008; van den Berg, Guy, Lin and Manocha, ISRR 2009): each
   agent picks a velocity outside its neighbours' velocity obstacles, sharing responsibility, and in an infeasible
   dense case the velocity of least penetration. It would prevent item 1's head-on walks at their source, but it is a
   steering layer for every unit, replacing `Horizon`'s locomotion; out of this bug's scope.
3. **Position-based dynamics** (Müller, Heidelberger, Hennix and Ratcliff, JVCIR 2007; Weiss, Litteneker, Jiang and
   Terzopoulos, "Position-Based Multi-Agent Dynamics for Real-Time Crowd Simulation", MIG 2017): `Horizon`'s Jacobi
   pass is already a position-based solver with inverse-mass-like shares. PBD has no answer for a constraint whose two
   bodies are both immovable under the other constraints: it is left violated, which is B-311.
4. **Social-force compression** (Helbing, Farkas and Vicsek, Nature 2000): a body force grows with overlap until it
   wins. Needs a stiffness constant (tuning) and would move enemies' and holders' balance; rejected.
5. **Amendment 29's withdrawal** (HBw, §33.3 item 6): removes the walks' closing component along the pair's line
   after `restore_bands`. Partial (it does not undo the tick's other shares, item 3's enemy share) and unguarded (59
   band-leaving ticks). Rejected as worded.
6. **Conservative advancement / time of impact** (Mirtich, "Impulse-based Dynamic Simulation of Rigid Body Systems",
   PhD thesis, UC Berkeley 1996, and "Timewarp Rigid Body Simulation", SIGGRAPH 2000; Redon, Kheddar and Coquillart,
   "Fast Continuous Collision Detection between Rigid Bodies", Eurographics 2002; Catto, "Continuous Collision",
   GDC 2013, Box2D's time-of-impact islands): a step that would leave bodies interpenetrating beyond tolerance is
   taken only up to the time the bodies reach the tolerance; the bodies of a contact island are rolled back
   **together**, because rolling back one pair can create a penetration with a third body, and a body that cannot
   move is frozen and holds its contacts. **Chosen**, restricted to what the pass failed: friend pairs it leaves
   deeper than both their tick-start distance and `D-α`'s moving bound. The island and the frozen body are not
   options: arms HBR and HBI measured the failures without them (§35.1 item 5 (d), (e)).
7. **Change the unarmed flee** (along the edge, or not into a friend): 5.0.14's behaviour; not this bug's subject, and
   the pass must part such pairs whatever walks them together.

### 35.4 Planning measurement (information; one run per arm, each defined before its rows ran, nothing tuned)

Arms on the planning base. Their definitions and the bars were written to `~/scratch/b311-plan/PREBARS.md` before any
rule arm's family rows; each later arm is a dated addendum written before that arm ran, stating the trace that
motivated it and which earlier rows had been read (final file sha256 `d8e07a3ac9e27327…`; scripts' hashes in
`logs/hashes.txt`). **HB** (`main`; §10.44's rows, three families re-run byte-identical); **HBn** (§10.44's B);
**HBw** (Amendment 29's `mkrule3.py`, §10.45's rows on the identical harness); **HBP** (`mkruleP.py`: a friend pair
both `held` in `A-2`'s sense that ends closer than min(tick-start distance, min_d − moving bound) rolls back towards
its tick start by the smallest common fraction, each body admitted by exact terrain, `E-2` from its current position
and its band, before the final pair refresh); **HBQ** (HBP without "both held", item 5 (a)); **HBR** (HBQ with item 5
(b)–(c) and a partner taking the whole restoration when one body cannot return); **HBI** (HBR with the island
closure, item 5 (d)); **HBJ** (HBI with the frozen-body clause, item 5 (e); **the registered form**, §35.5); **HBL**
(HBJ with an island moving all-or-nothing, item 5 (f); rejected below). HBP and HBQ were cut to `enemy-press` (HBP
also `arc` and `corridor`) and HBR to five families for the machine's load (load average about 90 on 16 cores, other
agents' runs); HBI and HBJ ran every family, the mirror and the matrix; HBL its five moved families and the matrix.
Harness development 1–1,000 (`rows.py` of §10.44); matrix 1,464 runs (`matchup_trace --all-battles --seeds 20`, the
tree's fixture).

| `enemy-press` (development 1–1,000) | HBn | HB | HBw | HBP | HBQ | HBR | HBI | **HBJ (`D-H14`)** | HBL |
|---|---|---|---|---|---|---|---|---|---|
| `fo_move_max` (seed) | 0.3632 (874) | 0.9889 (907) | 0.7319 (18) | 0.9493 (18) | 0.9577 (472) | 0.6639 (472) | 0.4916 (560) | **0.4916 (560)** | 0.4916 (560) |
| scenes over 0.3 | 4 | 17 | 7 | 11 | 19 | 14 | 2 | **2** (560, 428) | 1 |
| `fo_move_over` (moving friend pair-ticks over the bar) | 5,124 | 7,875 | 4,403 | 6,060 | 2,578 | 1,672 | 360 | **378** | 332 |
| give-ups / done | 3,059 / 254 | 3,233 / 167 | 3,227 / 167 | 3,246 / 167 | 3,227 / 172 | 3,233 / 167 | 3,224 / 169 | **3,222 / 169** | 3,230 / 167 |
| attacker band-leaving / holder-moved ticks | 0 / 0 | 0 / 0 | 59 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | **0 / 0** | 0 / 0 |

Traced `enemy-press` scenes, HB → HBR → HBJ (`fo_move_max`): 907 0.989 → 0.046 → 0.046; 18 0.730 → 0.458 → 0.204;
484 0.657 → 0.085 → 0.085; 968 0.648 → 0.039 → 0.039; 64 0.612 → 0.614 → 0.040; 560 0.631 → 0.492 → 0.492; 428
0.176 → 0.232 → 0.303. HBJ moves 172 of the 1,000 `enemy-press` scenes.

| Other families, `fo_move_max` / `fo_move_over` (scenes moved) | HB | HBI | **HBJ** | HBL |
|---|---|---|---|---|
| `surround-moving` | 0.0631 / 12 | 0.1218 / 2 (24) | **0.0597 / 1 (23)** | 0.0597 / 1 (23) |
| `corner` | 0.1018 / 80 | 0.1134 / 31 (52) | **0.1134 / 31 (52)** | 0.1231 / 47 (52) |
| `lanes` | 0.0770 / 63 | 0.1193 / 62 (94) | **0.1193 / 62 (94)** | 0.1602 / 103 (94) |
| `gap` | 0.1071 / 709 | 0.1068 / 665 (18) | **0.1068 / 665 (18)** | 0.1407 / 669 (18) |
| `hold-line` | 0.1854 / 4,103 | = HBJ | **0.1854 / 4,043 (6)** | — |
| `arc` / `deep-queue` / `cross` | 0.0468 / 0; 0.0634 / 8; 0.0571 / 2 | = HBJ | **0.0400 / 0 (7); 0.0565 / 1 (3); 0.0400 / 0 (1)** | — |
| `corridor`, `wedge`, `hallway`, `stutter`, mirror | — | = HB | **byte-identical to HB** | — |

On HBJ every family's done, give-ups, deadlocks, answers, M1, `path` and `mean_done_tick` are inside HB's 95 %
intervals (`rows.py`); its only "not worse" failures are `corner`'s and `lanes`'s `fo_move_max`. No family has an
attacker out of band or a holder moved.

| Matrix (1,464 runs) | HB | HBI | **HBJ** | HBL |
|---|---|---|---|---|
| battles moved | — | 7 | **7**: 26 (1 seed), 27 (7), 28 (24), 29 (24), 35 (2), 38a (4), 38b (4) | 7 |
| expectation misses | 2 (16b s5, s8) | 3 | **3**: + 27 seed 19 | 3 |
| new clock ends | — | 27 s19, 38b s15 | **27 s19** (tick 500, 2 zerglings and 7 ultralisks alive; HB: ultralisks win at 355); **38b s15** (tick 400, 1 marine and 7 zerglings alive; HB: zerglings win at 298) | the same |
| battle 26 zergling wins / mean left | 24 / 29.83 | 24 / 29.50 | **24 / 29.50** | 24 / 29.50 |

- **The rollback removes the crush wherever it is admitted.** HBJ cuts `enemy-press`'s moving pair-ticks over the bar
  by 95 % (7,875 → 378, against HBn's 5,124), its scenes over 0.3 from 17 to 2 and every traced crush but 560 to
  0.21 or less; give-ups, done and `path` stay inside HB's intervals. Pair-ticks over the bar also fall in every other
  moved family (`corner` 80 → 31, `surround-moving` 12 → 1, `deep-queue` 8 → 1, `gap` 709 → 665, `hold-line` 4,103 →
  4,043, `cross` 2 → 0).
- **Residuals, two of four traced.** (i) `enemy-press` 560 (0.492, above HBn's 0.3632): the pair (#1, #2) ends
  Sub-Pass A at 1.020 against a tick-start distance of 1.098 (radius sum 1.5); at the tick's end #2 stands exactly at
  its tick start and #1 part of the way back, so either #1's fractional point was refused or Sub-Pass B moved it
  after the rollback; not traced further in planning. (ii) `lanes` 333 and `corner` 750 (single-scene maxima 0.077 →
  0.119 and 0.102 → 0.113, while pair-ticks over the bar fall): 333 is item 5 (f); 750 has the same signature and is
  not traced. HBL, which makes an island all-or-nothing to answer (f), makes `gap`, `corner` and `lanes` worse (0.141,
  0.123, 0.160): returning a whole island to its tick start because one member is refused costs more than it saves;
  rejected. (iii) The matrix's new clock ends (27 seed 19, 38b seed 15): not traced in planning.

### 35.5 Rule `D-H14` (Horizon only): a contact island the pass leaves deeper than its tick start rolls back together

At the end of the `Horizon` contact pass's Sub-Pass A, after its final pair-list refresh and before Sub-Pass B and
`restore_bands`:

1. **Deepened pairs.** A friend pair (A, B) of the pass's pair list, neither body fixed, holding (Hold Position) nor a
   ghost, is *deepened* when its centre distance d is below want = min(d₀, min_d − m): d₀ the distance of the two
   bodies' tick-start positions (`SolverBody::start`), min_d their radius sum, m `D-α`'s moving bound
   (`friend_moving_bound`). A pair deeper than m at tick start is held at d₀; one that was not is held at the bound.
2. **Free bodies.** A body of a deepened pair is *free* when it moved this tick and its tick-start position is
   admitted (item 6) from where it stands. A body that is not free stays where it is, and its partners take the whole
   restoration (`A-2`'s transfer, applied to the rollback).
3. **Frozen partners.** A free body paired in a deepened pair with a body that moved but is not free, where the pair
   would still be below want with the free body at its own tick start, is not free either (it is frozen against the
   body that cannot return); repeat to a fixed point.
4. **Islands and one fraction each.** Deepened pairs join their bodies into islands (union of pairs, smaller slot
   index as root). Each island takes one fraction f ∈ [0, 1]: the largest, over its deepened pairs with at least one
   free body, of the smallest f at which the pair's distance — each free body moved from its position towards its
   tick start by f, the other bodies where they stand — reaches want (16 bisections of [0, 1], as
   `BAND_BISECTIONS`). With items 2–3 every such pair reaches want at f = 1, and d is the norm of an affine function
   of f, so the set where it does is an interval ending at 1, and the island's f satisfies all its pairs at once.
5. **Closure.** With every island's free bodies at their rolled-back points, a friend pair with exactly one body in an
   island whose distance falls below min(its distance before the rollback, min_d − m) joins that island (its outside
   body becomes a member, free or not by items 2–3), and items 3–4 are recomputed; repeat until no pair joins (at
   most n rounds).
6. **Admission.** Each free body then takes its point P = position + f·(start − position) only when the terrain probe
   returns P exactly, `E-2` admits P as a step from the body's tick start (`closes_too_far(limits, slot, start, P)`:
   the rolled-back body closes on no enemy more than the tick's own motion already did) and its weapon band admits P
   (`band_admits` round `move_body`'s three centres); otherwise it stays (§35.1 item 5 (f) is this clause's known
   limit, §35.4 (ii)).

- **No constant, no identity.** want is the pass's own tolerance (`moving_overlap_permille`) or the pair's tick-start
  distance; the bisection count is the existing `BAND_BISECTIONS`. Nothing tunable is added.
- **Owner's rules.** Hold Position, immobile and ghost bodies never move (item 1); enemies' pushes are untouched; no
  body leaves its band through the rollback (item 6); `D-δ`'s nudge, `D-H13`, `Solver` and `Legacy` are not read or
  changed (S-H7, S-H57).
- **Determinism.** Every input is the end-of-Sub-Pass-A snapshot and the canonical pair list; islands are a
  union-find over slot indices with the smaller root kept; maxima and fixed points are order-free; each body's
  admission reads only its own position, start and ring and the frozen `E-2` limits. Integer arithmetic only.
- **Where it lives (for `WP85`).** A new module `crates/sim_core/src/movement/solver/horizon_rollback.rs` (a
  `ContactSolver` method called from `solve_horizon` after the loop's final `rebuild_horizon_pairs` and before
  `run_horizon_subpass_b`), so that `horizon_pass.rs` and every function stay inside the charter's norms. Its buffers
  (deepened pairs, union-find parents, per-body fraction and freedom) are retained in `HorizonSolverScratch`, cleared,
  not reallocated (`sync_allocation_count_tests` unchanged); the per-body admission shares `move_body`'s band test
  through one helper in `horizon_primitives.rs`. Rustdoc cites §35.1, §35.3 item 6 and B-311; the island loop carries
  a `PERFORMANCE RATIONALE` block wherever it diverges from the plain form.

### 35.6 Tests (written in `WP84` red where marked, kept in `WP85`; scenes chosen by properties, no identity, C5)

New file `crates/sim_core/tests/horizon_contact_rollback_tests.rs` (`Horizon`, shipped settings; scratch archetypes
from `sim_fixtures`):

1. **Red: two friends walking head-on into a pocket do not merge** (§35.1 item 1, small): a map edge, two unarmed
   friends of radius 1 ordered past each other along it, enemy bodies at the pocket's ends and beneath it so neither
   can step aside. Over 200 ticks the pair's overlap never exceeds max(its overlap when both first stopped, the
   moving bound) by more than 2⁻²⁰. Red on the base.
2. **Red: a walker into a pinned idle friend** (item 2): an idle friend against a wall, a second friend ordered to a
   point inside it, enemies limiting the walker's sideways correction; the same assertion.
3. **Red: a rollback that would cascade** (item 5 (d)): three friends in a line against a wall, the middle one idle,
   both outer ones walking in; no pair ends deeper than its tick start beyond the bound.
4. **Green before and after: the owner's rules.** A Hold Position body inside a deepened island never moves; a
   rolled-back attacker never leaves its band (H-1b, every tick); enemy pairs' positions are those `E-2` gives,
   whatever the friend rollback does (each over 200 ticks).
5. **Green before and after: crowds still flow.** `corridor` and `deep-queue` development seeds 1–50 keep done and
   give-ups not worse than HB's (the rollback acts only on pairs the pass failed).
6. **Unit (`horizon_rollback.rs`):** item 1's want (deeper and fresh pairs); item 3's freezing; item 4's fraction on
   hand-placed bodies (both free; one free; none); item 5's closure (a third body joins; an unaffected neighbour does
   not); item 6's three refusals; bit-identical under body permutation (H-3), as
   `solve_horizon_is_bit_identical_across_body_permutations` does.
7. **Red: the harness's traced scenes** (`sim_fixtures` corpus, development seeds): `enemy-press` 907, 484, 968 and
   64 each end with `fo_move_max` at most HBn's family maximum 0.3632. Red on the base.
8. **Restated, not weakened:** the checksum pins of `horizon_pocket_tests`, `horizon_wp21_tests` and
   `horizon_wp23_tests` and the golden replay are restated once if they move, each reproduced by the tree with the
   rollback disabled.

### 35.7 Worlds predicted to move

`D-H14` changes positions only on ticks on which a friend pair ends Sub-Pass A deeper than both its tick start and
the moving bound, so it moves exactly the worlds where the pass already fails a friend pair:

- **Harness:** `enemy-press` (172 scenes), `lanes` (94), `corner` (52), `surround-moving` (23), `gap` (18), `arc`
  (7), `hold-line` (6), `deep-queue` (3), `cross` (1) on HBJ; `corridor`, `wedge`, `hallway`, `stutter` and the
  mirror byte-identical.
- **Matrix:** 26 (1 seed), 27 (7), 28 (24), 29 (24), 35 (2), 38a (4), 38b (4); every other battle byte-identical.
  Battle 26's zerglings still win every seed (29.83 → 29.50 left).
- **Showcase and goldens:** move wherever a friend pair is jammed (the lane fight and the base assault are
  candidates); the golden replay and the touch-range checksum pins are predicted to move and are restated once (§35.6
  item 8).
- **Unchanged by construction:** `Solver`, `Legacy`, enemy pairs, Hold Position bodies, any world in which no friend
  pair ends a tick deeper than its start and the bound.

### 35.8 Bars (registered before any rule arm's rows; development seeds and XD only)

The bars below were written to `PREBARS.md` before any rule arm's family rows were read and are carried here
unchanged. **Arms.** **HB** = `main` at the trial's base, re-measured first (S-H100); **HBn** = HB with
`nudge_radial` off; **HBP** (the trial's arm; its rule is §35.5, i.e. planning arm HBJ) = HB + `D-H14` as the
scratch patch `mkruleJ.py` (sha256 `9b501355f890f1c1…`), re-applied on the base and hashed in `PREREG.md`. Tools:
§33.8's. One run each. Held-out sets forbidden (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016); XD
7,000,001–7,010,000 only on the built arm (`WP85`), with the same harness bars.

- **P1 (the defect).** `enemy-press`: `fo_move_max` not above HBn's 0.3632 and scenes over 0.3 not above HBn's 4;
  every scene over 0.3 traced to a pair the rule does not reach. **Predicted:** scenes over 0.3 2 (pass);
  `fo_move_max` 0.4916 (seed 560) — **a predicted miss**.
- **P2 (no cost to the family).** `enemy-press`: give-ups, done and answers not worse than HB (point, or inside HB's
  95 % interval). **Predicted:** pass (3,222 / 169 against 3,233 / 167).
- **P3 (owner's rules, every family).** `attack_left_band_ticks` 0, `hold_moved_clean_ticks` 0, `shove_e_pair` 0.
  **Predicted:** pass.
- **P4 (reach).** Every other family: `rows.py` not worse than HB; a moved family's first moved scene traced to a
  rollback. **Predicted:** `corner` and `lanes` `fo_move_max` **predicted misses** (0.1018 → 0.1134, 0.0770 →
  0.1193; §35.4 (ii)); every other column and family passes.
- **P5 (matrix).** Expectation misses not above HB's except a Q0190 restatement traced to a rollback; no classifier
  flag; battle 26's restated floor (0.3372, 28.70; §34) and battle 27's floors hold; each moved battle's first moved
  seed traced to a rollback; every new clock end traced to units still fighting at the clock (§22.15 item 2).
  **Predicted:** misses 2 → 3, **a predicted miss** (27 seed 19, untraced); 38b seed 15's clock end untraced; the
  guard floors not measured in planning.
- **P6 (permutation).** `--permute 7`: H-3 0 of 14,000.
- **P7 (cost).** C-0 every row ≥ 54 projected ticks per second; the release bench every scenario ≥ 25; the
  sync/allocation tests unchanged (retained buffers).

### 35.9 Stop rules (fixed in advance)

- **S-H100 (premise and residual traces, `WP83`).** `WP83` starts from `main` as it then stands, re-measures HB and
  HBn with §35.8's tools, and confirms 907's crush on HB (a pair over 0.9 whose corrections the pass refuses); if it
  no longer reproduces, it stops and reports. It then traces, on the scratch arm HBP and before any bar is read, the
  predicted misses — `enemy-press` 560, `corner` 750 (`lanes` 333 is §35.1 item 5 (f)), battle 27 seed 19 and battle
  38b seed 15 — and classifies each for the orchestrator as **(R)** a defect of `D-H14` as worded (the rule moves a
  body into a deeper pair, freezes a pair it could restore, or stalls units with a reachable target) or **(O)**
  another stage (Sub-Pass B, `restore_bands`, the walk) re-closing a pair `D-H14` restored, or a battle whose units
  still fight at the clock. Any (R) stops trial P: B-311 stays open with the traces and a further amendment revises
  the rule. With every residual (O), the orchestrator decides whether the probe runs (§35.10 item 4).
- **S-H101 (probe, `WP84`).** `D-H14` is pre-registered in `WP84`'s `PREREG.md` exactly as §35.5 words it, the patch
  hashed before the arm is built, and run once. A failed bar other than the predicted misses the orchestrator
  accepted under S-H100 sends the traces to the orchestrator; nothing is tuned (no other want, tolerance, partial
  island or constant); `WP85` does not run.
- **S-H102 (build, `WP85`).** The built rule reproduces HBP's harness and matrix rows byte for byte on the same base;
  a difference stops and is traced. A built `D-H14` that fails any bar, XD included, is reverted; B-311 stays open.
- **S-H103 (owner's rules).** A Hold Position unit moved, an enemy's push changed, an attacker out of its band or
  §35.6 test 4 red stops the WP and goes to the orchestrator.
- **S-H104 (order with trials K′ and N).** §35.11.
- **S-H51, S-H57, S-H89, S-H90** carry (S-H89 reads "a family or battle predicted byte-identical that moves, or a
  moved scene or battle whose trace shows no rollback").

### 35.10 Records, decisions and out of scope

- **Decided (agent's call, charter §8).**
  1. B-311 is a solver defect, not a deviation (§35.2); no owner question is needed for the rule. `D-H14` restores
     the non-penetration the pass already intends, only where it failed.
  2. **Seven planning arms**, each defined from the trace of single development scenes and recorded in `PREBARS.md`
     before it ran; HBR's to HBL's definitions followed reading earlier arms' rows (dated in the file). The bars were
     fixed before any rule arm's rows and are unchanged; the predicted misses are recorded, not tuned for. The
     registered rule is the published method's form (islands, frozen bodies), which the arms showed is needed; it
     adds no constant. HBL's all-or-nothing island is rejected on its rows (§35.4 (ii)).
  3. Amendment 29's withdrawal (HBw) is rejected as worded (§35.3 item 5). The attackers' enemy share of 484 is
     handled by the rollback, which restores the pair whatever share deepened it, so `enemy_pair_action` is
     unchanged.
  4. **The predicted misses are the orchestrator's call.** Default followed meanwhile: `WP83` runs (S-H100's traces
     only, no bar verdict); the probe `WP84` waits on the orchestrator's reading of those traces.
- **Out of scope:** the unarmed flee (5.0.14's); ORCA-style steering (§35.3 item 2); `Solver`'s contact pass; the
  frontier; B-310's nudge (`D-H13`, trial N); B-313.

### 35.11 Ordering with trials K′ (`WP80`) and N (`WP81`–`WP82`)

`D-H14` acts at the end of Sub-Pass A on friend pairs; `D-H11′` in `decide_acquisition`; `D-H13` in
`accumulate_horizon_pair` on melee members' friend pairs. None reads another's state, but all three move matrix
battles and goldens, and `D-H13` moves `enemy-press`'s crush between scenes (§33.4).

- **`WP83` and `WP84` run on `main` as it stands when each starts** and do not move their base mid-WP; they may run
  while `WP80` builds or `WP82` waits (the harness is K′-invariant, §33.11). Their bars are read against their own HB.
- **`WP85` (the build) starts only after trials K′ and N are resolved on `main`** (each kept and merged, or stopped
  or reverted): HB is re-measured on that `main` (S-H100 again) and every bar is read against it; §35.7's predictions
  stand in form and are void as numbers, and P1 is re-read with `D-H13`, which moves the crush between scenes, the
  rollback acting on whichever scenes then hold it. Goldens are re-recorded once by `WP85`, on top of `WP80`'s and
  `WP82`'s.
- One building agent per rule, never two merging at once; one `cargo gate` at a time (charter §4, §7).

### 35.12 Work packages

| WP | Scope | Size | Depends on | Done when |
|---|---|---|---|---|
| `WP83` | Trial P premise and residual traces (S-H100): HB and HBn re-measured; 907 confirmed on HB; arm HBP built from `mkruleJ.py` on the base; `enemy-press` 560, `corner` 750, battle 27 seed 19 and battle 38b seed 15 traced and classified (R)/(O); no bar verdict; evidence §10.46 (the traces' block) | S | this amendment on `main` | traces reported; the orchestrator's decision recorded |
| `WP84` | Trial P probe, only on the orchestrator's go under S-H100: `PREREG.md` (§35.5 verbatim, the patch hashed); arm HBP; every bar of §35.8 except XD, C-0 and goldens; traces of the first moved scene of each moved family and the first moved seed of each moved battle; tests 1–3, 6 and 7 of §35.6 written and shown red on HB; evidence §10.46 (the probe's block) | M | `WP83` and the orchestrator's go | per-arm table recorded; probe passed, or S-H101 reported |
| `WP85` | Only after `WP84` passes and trials K′ and N are resolved on `main` (§35.11): build `D-H14` (§35.5) in `horizon_rollback.rs` with rustdoc citing §35.1, §35.3 item 6 and B-311; tests 1–8 of §35.6; HBP reproduced byte for byte (S-H102); every bar with XD, C-0 and the bench; goldens and pins once; matrix restatements under Q0190 with traces; `DESIGN.md` B-311 fixed (or left open with S-H102's traces) | L | `WP84` passed; K′ and N resolved | kept or reverted; records; a verifier's package gate green |

**File ownership.** `WP83`: scratch only and evidence §10.46. `WP84`: scratch,
`crates/sim_core/tests/horizon_contact_rollback_tests.rs` (new, red tests; on a branch, merged only with `WP85`),
evidence §10.46. `WP85`: `crates/sim_core/src/movement/solver/horizon_rollback.rs` (new),
`crates/sim_core/src/movement/solver/horizon_pass.rs` (`solve_horizon`'s call, `HorizonSolverScratch`'s buffers),
`crates/sim_core/src/movement/solver.rs` (the module declaration), `crates/sim_core/src/movement/solver/
horizon_primitives.rs` (the shared band-admission helper only); the tests of §35.6, the pins and goldens,
`crates/sim_core/tests/fixtures/matchup_matrix.ron` (restatements only), `DESIGN.md` (B-311), this plan's "as built"
note and evidence §10.46. No WP touches `locomotion.rs`, `frontier.rs`, `flee.rs`, `target_acquisition.rs`,
`accumulate_horizon_pair` or `collision.rs` (trial N's `WP82` owns the last two, `WP80` owns `target_acquisition.rs`
and the schema bump), or the catalog; `WP85` shares with them only `HorizonSolverScratch` (a new field beside
`D-H13`'s, merged after `WP82`), the goldens and the matrix fixture.

New bugs take numbers from **B-314**; the next `Horizon` amendment is **Amendment 32** (§36).

**`WP83` as run** (measurement agent, 2026-12-08; branch `hz-wp83` on `main` `143cf481`, crates equal to `91da0237`;
evidence §10.48; records `~/scratch/hz-wp83/`). S-H100's premise holds: `enemy-press` 907 on HB is 0.98887, pair (#6,
#7) 0.022 apart with both corrections refused by `closes_too_far`. Arm HBP was built from `mkruleJ.py` (`9b501355…`)
unchanged, and its single scenes reproduce §35.4 (560 0.4916, `corner` 750 0.1134, `lanes` 333 0.1193, battles 27
seed 19 and 38b seed 15 at the clock). Each predicted miss was traced with dumps immediately before and after the
rollback; no bar was read and nothing was added or tuned.
- **`enemy-press` 560: (O).** `D-H14` restores pair (#1, #2) to its tick-start distance on every deepened tick (f =
  1); Sub-Pass B's enemy clamp re-closes it (109 of 122 deepening ticks; the other 13 lie inside the moving
  tolerance).
- **`corner` 750 and `lanes` 333: (R).** On the maximum tick (70; 182) the closure joins a pair that Sub-Pass A had
  not deepened, one member rolls back by the island's fraction and its partner's fractional point is slid by terrain
  and refused, so the rule itself moves a body into a deeper pair (1.2375 → 1.1083; 0.9737 → 0.8807); no later stage
  changes it. This is §35.1 item 5 (f), the limit §35.5 item 6 names.
- **Battle 27 seed 19: (O).** The two surviving zerglings are engaged with ultralisks at the clock; no rollback touches
  them from tick 300.
- **Battle 38b seed 15: (O).** The battle's only blue survivor is the unarmed caster analogue, which flees to a point
  outside the holding marines' range on tick 133 and stands there; the fixture records this control's idle caster
  outliving the clock. Its first moved tick (81) is a rollback; none touches the caster after tick 120.
- **Decision (the orchestrator's standing default, §35.10 item 4):** two residuals are (R), so S-H100 stops trial P.
  `WP84` and `WP85` do not run; B-311 stays open with these traces; a further amendment (Amendment 32, §36) revises
  `D-H14` where a member refused at the island's fraction leaves a partner rolled back into it (items 4–6).
  HB's and HBn's full re-measurement on this base was cancelled by the orchestrator: trial P has stopped, and Amendment 32 re-measures on its own base.
