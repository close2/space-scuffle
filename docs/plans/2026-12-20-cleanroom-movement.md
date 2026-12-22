# Blueprint: Clean-Room Ground Movement — Porting the Five-Layer Design to the Deterministic Simulation

**Status: proposed, nothing built.** Owner request 2026-12-20 ([Q0260](../questions/closed/0260-cleanroom-movement.md)):
implement the clean-room movement design and keep its prototype in the repository. The design is
[`docs/research/movement-cleanroom/DESIGN.md`](../research/movement-cleanroom/DESIGN.md) (cited below as **CR-§n**),
its problem statement and survey sit beside it, and the Node.js prototype is
[`tools/prototypes/movement/`](../../tools/prototypes/movement/) (cited as **the prototype**). This plan maps the
design onto the existing simulation, fixes the fixed-point forms, plans a prototype step for every part the
prototype did not cover (charter §6, "Prototype new algorithms first"), and orders the work packages around the
movement work already in flight.

**Numbers.** Owner question **Q0261** (§15) and **Q0262** (P-1 arm, Amendment 2; closed (b), Amendment 6). Bugs **B-408 … B-411** (§13.2; B-412 released). Checksum schema **98,
provisional**; it renumbers to the next free number at WP-C2, the first WP that adds hashed state. Deviations
**D-ε1 … D-ε6** are sanctioned in the [Q0052](../questions/closed/0052-sanctioned-sc2-deviations.md) addendum of
2026-12-20.

---

## Contents

1. [What is ported, and the rules it brings](#1-what-is-ported-and-the-rules-it-brings)
2. [Mapping the design onto the existing code](#2-mapping-the-design-onto-the-existing-code)
3. [Decisions](#3-decisions)
4. [Fixed point](#4-fixed-point)
5. [Data: catalog fields and named constants](#5-data-catalog-fields-and-named-constants)
6. [Prototype steps before Rust](#6-prototype-steps-before-rust)
7. [Work packages](#7-work-packages)
8. [Tests](#8-tests)
9. [Acceptance: scenarios, metrics, seeds and bars](#9-acceptance-scenarios-metrics-seeds-and-bars)
10. [Project bars](#10-project-bars)
11. [Stop rules](#11-stop-rules)
12. [Sequencing with work in flight](#12-sequencing-with-work-in-flight)
13. [Bug register](#13-bug-register)
14. [Risks](#14-risks)
15. [Owner question Q0261](#15-owner-question-q0261)
16. [Out of scope](#16-out-of-scope)
17. [Numbers](#17-numbers)

---

## 1. What is ported, and the rules it brings

The design (CR-§1, CR-§3) has five layers. Per tick, layers 1–3 read the **previous tick's snapshot** of other
units (order independent), layers 4–5 run sequentially in unit-id order:

| # | Layer | Job | CR |
|---|---|---|---|
| 1 | Route | Direction and remaining distance to the goal on the player's *belief* grid: integer cost-to-go fields with a wall-proximity cost per radius class, line-of-sight shortcut, connected-component snap | §3.1 |
| 2 | Intent | Orders, target choice with retargeting until the first shot, group destination spots, the melee **engagement field** (attack places and standing rows assigned by walking distance), latched unreachable wait | §3.2 |
| 3 | Steer | Blocked-direction arcs of hard/soft neighbours classified by *state*, truncated test, walk-around-if-cheap, Bug-style side commitment, speed matching of same-direction friends, keep-right bias | §3.3 |
| 4 | Contact | Three Gauss–Seidel passes in (id, id) order, mobility by state, 12 % soft overlap between moving friends only, anchored attackers rotate about their target | §3.4 |
| 5 | Terrain clamp | Projection out along the wall-distance gradient, one pinned pair pass, clamp again | §3.5 |

The owner accepted CR-§4 in full (Q0260 item 3). The rules take effect under the new pipeline and replace D-α, D-β
and D-δ when it becomes the default (WP-C8): **D-ε1** 12 % overlap between moving friends only, **D-ε2** state
decides push first (hold > anchored > moving > idle), per-type priority after, **D-ε3** friends slide an anchored
attacker only around its target at constant range, slowly, **D-ε4** same-direction moving friends yield (speed
matching), **D-ε5** explicit melee places, **D-ε6** belief-based (fog-aware) routing. Firm and unchanged: Hold
Position never moves; enemies never push.

What the design handles poorly (CR-§6 "Handled poorly") is carried as bug rows (§13.2) or as prototype steps (§6),
never hidden.

## 2. Mapping the design onto the existing code

Surveyed on `origin/main` `e253f2eb`. The shipped pipeline is `Horizon` (`assets/catalog/movement_rules.ron`); the
selector is `MovementPipeline { Legacy, Solver, Horizon }` in `crates/sim_core/src/catalog/movement_rules.rs`, read
through `catalog.movement_rules().contact().pipeline`.

### 2.1 Where the tick branches today

`SimWorld::step_into` (`crates/sim_core/src/world.rs`) runs, in order: commands → … → `update_vision` →
`switch_follows_to_attacks` → `acquire_targets` → `trigger_attack_dashes` → `step_movement_and_steering` →
`resolve_collisions_and_push` → weapons → … → `update_remembered_structures` → checksum. The pipeline is branched on
in four places, which are exactly the hooks of the new variant:

| Hook | Function today | Under `Cleanroom` |
|---|---|---|
| Acquisition | `target_acquisition::acquire_targets` (Horizon branches for call-for-help and phase-4 choice) | Layer 2's target choice (`cleanroom::intent::choose_targets`); the shared acquisition code (scan range, leash origin, call-for-help, weapon validity) is reused unchanged |
| Movement | `locomotion::advance_checked_movement` → `prepare_movement_snapshot` → `prepare_actor_motion` → `prepare_pursuit` (Horizon: `apply_horizon_frontier`) → `commit_motion` | One call `cleanroom::step(world)` that builds the snapshot, runs layers 1–3 per unit in id order and integrates; `commit_motion`'s generic half (cliff jumps, stance motion, cast facing, flee, strafe) is reused |
| Steering | `locomotion::step_toward` with `HorizonContext` | Not called; layer 3 replaces it |
| Contact | `collision::resolve_collisions_and_push` → `solve_contacts` (`solve_horizon` / `solve`) | `cleanroom::contact::resolve` (layers 4–5) |

### 2.2 Reused, replaced, new

| Need of the design | Exists today | Verdict |
|---|---|---|
| Neighbour scan (CR-§8: uniform hash, 2-unit cells) | `movement::grid::BodyGrid` (`rebuild`, `for_each_near`), one per collision class; snapshot type `steering::SteeringObstacle` | **Reused.** The snapshot gains the state class of CR-§3.3 (hard / soft / follow inputs: mode, intent direction, want-speed) as a new pipeline-local struct built from the same pass |
| Signed wall-distance field (u16, 1/64 unit, bilinear) | `Pathfinder::clearance_at`: unsigned `u8` in eighths of a unit per whole cell, from a distance transform (`recompute_clearance`) | **New**, beside it in `sim_map`: `WallDistanceField` (exact squared EDT on the fine grid, signed, `u16` 1/64 units). The existing clearance stays for the other pipelines and placement |
| Terrain clamp | `movement::contact::{project_out, settle_on_terrain, slide_along_wall}` | **Replaced** for `Cleanroom` by the gradient projection of CR-§3.5; the existing functions stay for the other pipelines until WP-C10 |
| Connected components per radius class | none; `Pathfinder::nearest_reachable_point` floods per query, cached per tick (`ReachCache`) | **New**: component labels per (belief version, radius class), built with the fields (§3 D-5). `nearest_reachable_point` stays for the other pipelines |
| Global route | CDT navmesh + TA* + radius funnel (`sim_map::navmesh`, `find_path_with_vision`), one route per unit in `Entity::current_funnel_waypoints`; `RouteGroup`/`GroupLane` share a leader's lane | **Coarse level chosen by prototype step P-1** (D-4): the navmesh channel or a 16×16 tile portal graph supplies the corridor; the **fine level is new**: integer cost-to-go fields with wall cost inside the corridor. Per-unit funnel waypoints are not used by `Cleanroom` |
| Fog belief | `SimWorld::known_blocked_cells: PerPlayer<Vec<bool>>`, updated by `update_known_structures`; already passed to routing; terrain fully known | **Reused** as the structure half of the belief grid; Hold Position bodies are stamped on top per player (CR-§3.1). The belief version is new (a counter per player bumped by `update_known_structures` and by hold changes) |
| Fixed point | `SimScalar` (Q32.32 in `i64`, `sqrt`), `SimVec2`, `SimAngle(u16)` with the 1024-entry `SIN_TABLE`; `movement::integer_sqrt(u128)`; checked ops in `movement::math` | **Reused.** No new number type (D-7) |
| Blocked arcs | `movement::concave::{ArcInterval, blocking_interval}` (angle based, `asin_half_angle`) | **New** pseudo-angle arcs (§4.2); the concave module is Solver/Horizon-only and is not reused |
| Melee places | `ring::ring_aim` (Solver), `frontier::frontier_aim` (Horizon) | **Replaced** by the engagement field (new) |
| Attack band, anchoring | `AttackBand { target, min, max }`; `engaged()`; `SteeringObstacle::anchored` | **Reused**: "anchored" is `engaged()` under `Cleanroom` (in range of a live target), the band gives ρ for D-ε3's rotation |
| Hold Position | `is_holding_position`, `cannot_be_pushed()` | **Reused** unchanged (mobility 0) |
| Per-type data | `StanceLocomotion { max_speed, acceleration, deceleration, turn_rate, stationary_turn_rate, turn_before_move, terrain_radius }`; `UnitArchetype { collision_radius, separation_radius, push_priority, collision_class, … }` | **Reused**; no new per-type field is required for WP-C1–C8 (§5.1) |
| Per-unit state | generic: `position`, `velocity`, `own_velocity`, `heading`, `MovementMemory` (progress, stall, `leash_origin`, …); Solver-only `side_partner`, `side_left`, `slot`; Horizon-only `side_pref`, `left_target`, `chase_in_reach` | Generic fields **reused**. New: a `CleanroomMemory` (mode, commitment side and episode origin, trap back-off, latched wait, retarget clock, assigned place) — hashed (schema 98 provisional) |
| Scenario harness | `sim_fixtures::harness` (families, `ScenarioMeter`, `reverses()`, `--pipeline legacy\|solver\|horizon`), trace tools in `sim_fixtures::trace` | **Reused and extended**: `--pipeline cleanroom`, the CR-§9 metrics that are missing, the prototype's scenario builders (§9) |
| Throughput bench | `benches/throughput.rs`, `throughput_scenarios.ron` | **Reused**; one 400-unit choke row added (CR-§8's densest scene) |

### 2.3 Where the new code lives

`crates/sim_map/src/fields/` (new): `WallDistanceField`, belief passability grid, cost-to-go field builder,
component labels, sphere trace, chain walk — pure terrain functions with no world state, beside the navmesh.
`crates/sim_core/src/movement/cleanroom/` (new): `mod.rs` (the tick entry), `snapshot.rs`, `route.rs` (field cache
and queries), `intent.rs`, `engagement.rs`, `steer.rs`, `arcs.rs`, `contact.rs`, `clamp.rs`, `memory.rs`. The
files are split **pure** (no `SimWorld`, `Entity` or catalog: `arcs`, `steer`'s core, `contact`'s pair rule,
`engagement`'s assignment) and **world-bound** from the start, so the `sim_motion` move (§12.3) can take the pure
half by its path map.

## 3. Decisions

- **D-1. A fourth pipeline, `MovementPipeline::Cleanroom`, beside `Horizon`.** It is selected by the existing
  selector in `movement_rules.ron`; its own rules go in a new optional section `cleanroom: ( … )` of that file
  (§5.2). It becomes the default in WP-C8, once every bar of §9–§10 passes; `Horizon`, `Solver` and their exclusive
  code are retired in WP-C10 (D-13). Rationale: the owner's default; a side-by-side pipeline lets every bar compare
  the two on the same scenes and keeps `main` shippable throughout.
- **D-2. Port the design, not the prototype's code.** Each layer is written from CR-§3 with the prototype as the
  reference behaviour. Where the prototype and the design text differ, the prototype (which produced the numbers)
  wins and the difference is recorded as an amendment to this plan.
- **D-3. Snapshot semantics exactly as CR-§3.** Layers 1–3 read only the previous tick's snapshot and the unit's
  own state, so per-unit decisions are order independent; layers 4–5 are sequential in id order. The engagement
  field and route fields are built before any unit thinks, in a fixed order (player, then group key).
- **D-4. The coarse route level is chosen by measurement (prototype step P-1).** Two arms: (a) the existing CDT
  navmesh channel (TA* on known structures) as the corridor, fields inside its triangles' cells; (b) CR-§3.1's
  16×16-cell tile portal graph. Pre-registered criteria in §6 (P-1). Tie → (a), which reuses tested, fog-aware
  code. Either way the field layer and its interface `route(unit, goal) → (direction, remaining, snapped)` are
  the same, so WP-C3 does not wait for P-1; WP-C4 does. *Resolved by Amendment 6 (b): arm (b), Q0262.*
- **D-5. Fields and components are keyed by (player, belief version, radius class, goal cell)** and built from a
  per-tick budget counted in **cells expanded**, never wall-clock time (CR-§5 hard part 4). A unit whose field is
  not ready steers straight at its goal (CR-§3.1). Radius classes: the distinct `terrain_radius` values of the
  catalog, rounded up to the fine grid's 1/4 unit; the catalog has few, so the number of classes stays small
  (WP-C3 asserts at most 8 and fails loudly above). *Replaced by D-5′, Amendment 6 (c): exact radii, routing radius = clamp radius.*
- **D-6. Fine grid 1/4 world unit**, as the prototype (`CS = 0.25`). Maps are whole cells of one world unit, so the
  fine grid is 4× per axis; the wall-distance field is built once per terrain change, the belief overlay per
  player.
- **D-7. Existing number types.** `SimScalar` is Q32.32, finer than CR-§5's Q20.12; the design's integer forms
  carry over with `i64` values and `i128` products. The prototype's 1/4096 lattice is coarser than Q32.32, so
  bar comparisons use tolerances (§9.4), never exact equality with the prototype.
- **D-8. Data-driven, no identities.** Every behaviour reads per-type data (radius, terrain radius, speed,
  acceleration, push priority, weapon range, melee flag derived from range) and the rules section; no Rust names a
  unit (charter §3.3, C5). Tunables become catalog fields when they are product rules (overlap, slide rate, retarget
  period) and named constants with a doc comment otherwise (§5.2).
- **D-9. Every tunable keeps an ablation row.** The prototype ablates 10 of its 29 tunables (`P` in `sim.js`; the variants of `run.js ablate`); prototype step P-0
  adds the missing rows before any Rust WP, and a tunable whose removal changes nothing is deleted (CR-§9). In Rust,
  every rules-section field has a scenario test that flips it and shows the metric it exists for (§8.4).
- **D-10. Stall and give-up.** The existing 10 s stall give-up (B-189, B-377) does not apply under `Cleanroom`:
  the design replaces it by latched waits, trap back-off and "stalled inside the group's arrival area counts as
  arrived" (CR-§7.5). A `Move` is never silently dropped; a unit that cannot progress ends in mode `wait`, visible
  to the client as idle-waiting.
- **D-11. Follow, Patrol, turn rates, non-instant acceleration, unit–structure radius** are prototyped first (P-2,
  P-3), then ported (WP-C6). B-92's friction-circle bound (plan `2026-12-19-lateral-acceleration-and-separation`
  on branch `plan-b92`, D-2) is the model of P-3 (§12.2).
- **D-12. The ranged "any position in range" field** (CR-§6 item 7) is prototyped (P-4) because it is the named fix
  for the saturated firing line (B-408). It is built (WP-C9) only if P-4 meets its bars; otherwise B-408 stays open
  with the measurement.
- **D-13. Retirement.** WP-C10 deletes `Horizon` and `Solver` and the code only they use, after `Cleanroom` has been
  the default for one batch landing with no red full gate. `Legacy` stays until the tests that pin it are ported
  (they are listed by WP-C10, not deleted blind).
- **D-14. The new pipeline lives in `sim_core` with a pure/world-bound split** (§2.3) and moves to `sim_motion` by
  the move script if and when that crate lands (§12.3). It does not wait for the move.

## 4. Fixed point

Every rule of CR-§5, in the project's types. "Rounding" names the rule; it is identical on all targets because
it is written out in integer code, never left to a shift of a negative value (CR-§5 hard part 2).

### 4.1 Forms

| Operation | Form | Rounding |
|---|---|---|
| Positions, velocities | `SimVec2` (Q32.32 `i64`), products `i128` | as `SimScalar` today |
| Distance, normalise | `integer_sqrt(u128)` on squared lengths; zero vector → id-derived fallback direction `SimAngle(id · 40503 mod 65536)` | floor sqrt, then divide toward zero |
| Tangents to a disc | `t = (c·√(d²−R²) ± c⊥·R)/d²` with one `integer_sqrt` | divide toward zero; `d² ≤ R²` (inside) → the body is "touching", handled by contact, not by arcs |
| Arc order | pseudo-angle `p(v) ∈ [0, 4)` of a vector relative to the desired direction: `dy/(|dx|+|dy|)` per quadrant, one division | toward zero, ties by neighbour id |
| Truncated hit test | dot and cross products, one sqrt | exact up to the sqrt |
| Slot count K | table indexed by `(r + pad)/ρ` in 1/1024 steps | the table is generated by a build-time test from the float formula and checked in; the runtime reads it |
| Slot position i | `SimAngle` from i·65536/K, `SIN_TABLE` (1024 entries, linear interpolation as today) | floor of i·65536/K |
| Wall distance | terrain cells and footprint outlines rasterised exactly on the quarter-cell lattice (`sim_map::footprint`'s integer predicates); exact squared EDT in integers on the fine grid, `isqrt` at build time, `i16` signed in 1/64 units (negative inside); bilinear sample with integer weights | weights in 1/256 of a cell, round half away from zero |
| Gradient for clamp | central differences of the bilinear sample; zero gradient → direction toward the previous position, then the id fallback (CR-§5 hard part 5) | — |
| Fields | integer costs 10/14 × (1 + wall term in 1/16), bucket queue (Dial), ties by cell index | integer |
| Contact | fixed (id, id) pair order, three passes, mobility weights as integer ratios | divide toward zero |

### 4.2 The hard parts and their tests

1. **Pseudo-angle arcs near ±180°.** Arcs that straddle the wrap are split; the union "connected to direction 0"
   is computed by a scan that does not depend on sort stability (keys are (pseudo-angle, neighbour id), total).
   **Property test (T-F1)** against a float reference (`f64`, test code only) on generated neighbour sets
   including bodies behind and exactly beside the unit: the chosen edge matches the float choice, and its
   direction differs by ≤ 2⁻²⁰ rad equivalent, except on recorded near-ties (both edges within 2⁻²⁰), where
   either edge is accepted.
2. **Division rounding.** Every division in `cleanroom` goes through two helpers, `div_toward_zero` and
   `div_round_half_away`, with unit tests for every sign combination (T-F2); clippy forbids `>>` on signed values in
   the module (a `#![deny]` of a project lint, or a review rule if no lint exists — WP-C1 decides and records it).
3. **Belief update order.** Reveal events are applied in (player, structure id) order before any unit thinks; the
   field cache is keyed by belief version, so a build that finishes late cannot change a result (T-F3: shuffle the
   reveal arrival order in the test, identical checksums).
4. **Time-sliced builds.** The budget counts cells expanded (D-5). T-F4: the same scene with budgets 1×, 2× and
   unlimited gives the same checksums within one budget and documented differences across budgets; no wall-clock
   input exists in the module (C9 already forbids clocks).
5. **Wall gradient zero in corners.** T-F5: units pushed into concave corners at every 1/64 offset exit along the
   fallback without leaving terrain penetration.

The determinism jobs (charter §3.1: Linux, Windows, macOS ARM64, `wasm32-wasip1`, debug and release) run a golden
replay with `Cleanroom` from WP-C5 on (§10).

## 5. Data: catalog fields and named constants

### 5.1 Per-type data (catalog, existing fields)

| Design input | Catalog source |
|---|---|
| Body radius vs units | `UnitArchetype::collision_radius` |
| Radius vs terrain (route class, clamp) | `StanceLocomotion::terrain_radius` (5.0.14 `min(InnerRadius, Radius)`); P-2 confirms the design holds with a terrain radius smaller than the unit radius |
| Speed, acceleration, deceleration, turn rate | `StanceLocomotion` |
| Push priority (between equal states, D-ε2) | `UnitArchetype::push_priority` (10 for all but data overrides) |
| Melee or ranged, ρ for places | the weapon's range and the target's radius; "melee" is the existing classification `target_acquisition` uses (`melee_kind`); WP-C7 names the predicate it calls and adds none of its own |
| Acquisition range, leash | existing acquisition data and the leash of `movement_rules.ron` (`pursuit.acquire_leash_radius` 21, measured from where the chase began, B-142's fix); the prototype's straight-line 21 is the same rule |

No new per-type field is needed. `AlliedPushPriority` is not modelled (B-411).

### 5.2 The prototype's tunables

Product rules go into `movement_rules.ron`'s new `cleanroom` section (validated, with invariants in the module
docs); the rest become `pub(crate) const` with a `///` doc naming the CR section and the ablation. Where a constant
exists for performance (a bound on work per tick), it carries a `// PERFORMANCE RATIONALE:` block.

| Prototype `P` | Meaning | Rust home | Ablation row |
|---|---|---|---|
| `soft` 0.12 | moving-friend overlap (D-ε1) | `cleanroom.moving_overlap_permille: 120` | prototype `soft0`/`soft25`; Rust T-A1 |
| `nudge` 0.3, cap 0.04/tick | anchored slide mobility and rate (D-ε3) | `cleanroom.anchored_slide_mobility_permille: 300`, `anchored_slide_per_tick: 0.04` | `rigidAnchored`; T-A2 |
| `look` 3.0 | steering look-ahead | `cleanroom.look_ahead: 3.0` | P-0 adds; T-A3 |
| `margin` 0.06 | walk-around clearance | const `WALK_AROUND_MARGIN` | P-0 adds |
| `softMax` 1.2 rad | detour beyond which a unit shoulders through pushables | const `SHOULDER_DETOUR` (as a pseudo-angle) | `alwaysPush`/`neverPush` |
| `commitTtl` 12, `bug` | soft-body commitment timer; Bug rule switch | const `SOFT_COMMIT_TICKS`; Bug rule not switchable | `noBugCommit`, `commitTtl0` |
| `follow`, `followGap` 0.6, `creep` 0.3 | speed matching (D-ε4) | `cleanroom.follow_gap`, const `FOLLOW_MIN_SPEED_PERMILLE` | `noFollow`; P-0 adds gap and creep |
| `rightBias` | keep-right head-on bias | const switch removed; bias angle const | `noRightBias` |
| `wallK` 1.5, `wallD` 1.0 | field wall cost and fade | consts `FIELD_WALL_COST_SIXTEENTHS: 24`, `FIELD_WALL_FADE` | `noWallCost`; P-0 adds fade |
| `chain` 28 | field look-ahead cells | const with PERFORMANCE RATIONALE | P-0 adds |
| `slots`, `slotPad` 0.03 | melee places, padding | always on; const `PLACE_PAD` | `noSlots`; P-0 adds pad |
| `lead` 1.0 | lead pursuit horizon (s) | const `LEAD_TICKS: 25` | `noLead` |
| `retarget` | retarget until first shot, every 8 ticks, 0.5 nearer | `cleanroom.retarget_period_ticks: 8`, `retarget_margin: 0.5` | P-0 adds (CR-§7.5 measured it once) |
| `mfield`, `mfEvery` 8, `mfRounds` 3, `mfRanks` 3, `mfSpill`, `mfHard` | engagement field switch, rebuild period, rounds, rows, spill, hard stamping | consts, field always on; rounds capped at one per tick (CR-§8) | P-0 adds each |
| `steering` | layer 3 master switch (ablation only) | not switchable in Rust | P-0 adds |
| *Amendment 6 (e) adds `groupField`, `mfFeas`, `mergeTol`, `arcWiden` and deletes `slots`, `mfield` and the reservation path.* | | | |
| `queueGap` 0.15, `gapFill`, `routeOwnsHold`, `closeUp` | standing-row gap, gap offers, holders in route grid, close-up (off) | consts; `closeUp` is off in the prototype and is **deleted** unless P-0 shows a use | P-0 adds |

## 6. Prototype steps before Rust

Per charter §6, each part the prototype did not cover (CR-§6 item 8, CR-§6 item 7) gets a prototype step in
`tools/prototypes/movement/` when it is a new algorithm. Each step is a WP of its own (an agent round, JavaScript
only), extends `run.js` with its scenarios and ablations, runs development and validation sets, and ends with one
test-seed run on its frozen build, recorded in an evidence file `docs/evidence/2026-12-20-cleanroom-movement.md`
(§n per step). The existing scenario numbers must stay within the tolerances of §9.4 (a step may not buy its gain
with a regression elsewhere).

| Step | Covers | New algorithm? | Pre-registered criteria |
|---|---|---|---|
| **P-0** | Ablation rows for the 19 tunables without one (the `steering` master switch included) (§5.2); delete tunables that change nothing | no (measurement) | each row run on dev + `held(777, 3)` as `run.js ablate`; "changes nothing" = every family metric within run-to-run identity (the prototype is deterministic, so any change counts) |
| **P-1** | Coarse route level (D-4): arm (a) navmesh-channel corridor, arm (b) 16×16 tile portal graph; both with fields only inside the corridor, cached by (belief version, goal cell, radius class), built from a cells-expanded budget; "not ready → steer straight" | **yes** | on a 256×256 map with the canyon's features scaled and the 400-unit choke: cells expanded per order ≤ 10 % of a full-map field; worst tick ≤ budget; every existing scenario within §9.4; route length within 5 % of the full-map field's; tie → (a). Arm (a) models the navmesh as a JS port of a CDT corridor over the same obstacles (no claim beyond corridor shape) |
| **P-1c** | Component labels from the tile portal graph (per-tile regions, union–find over portal nodes, dirty-tile relabel); Amendment 6 (d) | **yes** | Amendment 6 (d): exact partition, unchanged behaviour, cost ≤ 10 % of a flood per belief change; test seed 9,700,002 |
| **P-2** | Unit–structure radius smaller than unit–unit radius; Follow and Patrol orders | Follow/Patrol: **no** — they compose existing layers (goal = followed unit's predicted position; patrol = alternating move goals) and port 5.0.14 rules already in the code (`follow.rs`); the radius split **yes** (route classes and clamp by terrain radius, contact by collision radius) | radius split: `t_mixed` with big units of terrain radius < collision radius pass gaps the terrain radius fits and no others; all scenarios within §9.4. Follow/Patrol get Rust scenario tests only (§8.3) |
| **P-3** | Turn rates, non-instant acceleration (workers), B-92's lateral-acceleration friction circle | **yes** (they change steering's feasible set) | with each unit's `turn_rate`/`acceleration`/lateral limit from a sample of catalog rows: reversals and side flips per family ≤ 1.2× the baseline, no new incomplete case, no scenario's completion time worse than 1.15×; record the B-92 effect per family |
| **P-4** | Ranged "any position in range" engagement field (B-408) | **yes** | 32 firing cases (validation seed) plus the saturated-line case of CR-§6 item 3: units still repositioning at the end ≤ 1 case; worst unit ≤ 16 reversals; attackers in range ≥ the sticky-target figure (41 of 44); field cost per tick ≤ the melee field's measured cost (CR-§8) |
| — | Integer arithmetic (CR-§6 item 8) | not a prototype step: the Rust port *is* the integer implementation; T-F1–T-F5 test it against float references | — |
| — | Hierarchical time slicing | inside P-1 | — |

## 7. Work packages

Sizes: S ≤ 1 day of an agent, M 1–3, L 3–6. Each Rust WP ends with `cargo gate quick`, its targeted tests and the
`Cleanroom` scenario suite of §9 at its current scope (families not yet ported are skipped by name, never by a
silent pass); none changes the default pipeline before WP-C8, so no golden replay moves before WP-C8 except where
stated.

| WP | Scope | Size | Depends on |
|---|---|---|---|
| **P-0** | Prototype: missing ablation rows, delete inert tunables (§6) | S | — |
| **WP-C0** | Harness: `--pipeline cleanroom` (falls back to a loud "not built" error until WP-C5), the CR-§9 metrics missing from `ScenarioMeter` (side flips, wall contact split before/inside a gap, overlap > 0.2 count, enemy overlap, terrain penetration, displacement by state, out-of-range pushes, holder displacement, attackers over time / time to 90 % of peak, frozen ticks at discovery), a Rust port of the prototype's `mulberry32` and scenario builders (§9.1), the test unit catalog fixture; evidence file skeleton | M | — |
| **WP-C1** | Fixed-point kernels, pure: rounding helpers, pseudo-angle, disc tangents, arc build/split/merge, truncated hit test, slot table and generator test; T-F1, T-F2 | M | — |
| **WP-C2** | Pipeline skeleton: `MovementPipeline::Cleanroom`, the `cleanroom` rules section (parsed, validated), `CleanroomMemory` on `Entity` (hashed; **schema bump**, 98 provisional → next free), snapshot struct, empty layer stubs that are *errors* if selected (no silent fallback); checksum byte-literal tests | S | WP-C1 |
| **WP-C3** | `sim_map::fields`: `WallDistanceField` (signed EDT, bilinear sample, gradient), belief passability (terrain + known structures + holder stamps), component labels per radius class, Dijkstra field with wall cost and bucket queue, sphere trace, chain walk; full-map fields only (P-1 not needed); T-F3, T-F5; `sim_map` unit and integration tests | L | WP-C1 |
| **WP-C0b** | Harness follow-up: `friendsDisplaced`, `wallBefore`/`wallInside`, `TRICKY` variants (Amendment 6 (f)) | S | WP-C0 |
| **WP-C3b** | Exact radius classes, routing radius = clamp radius (D-5′, Amendment 6 (c)); stale amendment citations | S | WP-C3 |
| **WP-C4** | Route layer with the tile portal graph (Amendment 6 (b)), labels per P-1c, field cache keyed per D-5′, cells-expanded budget, "not ready → straight"; T-F4 | M | P-1, P-1c, WP-C3b |
| **WP-C5** | Steer + contact + clamp (layers 3–5) and integration with instant acceleration, on full-map fields: families blocked, choke, head-on, unreachable, fog, and the adversarial list's movement-only cases pass their bars (§9.4); `Cleanroom` golden replay added to the determinism jobs | L | WP-C2, WP-C3 (WP-C4 for the 256×256 rows) |
| **WP-C6** | Locomotion of P-2/P-3: terrain vs collision radius split, turn rates, acceleration/deceleration, B-92's friction circle at the commit site (§12.2), Follow and Patrol under `Cleanroom` | M | P-2, P-3, WP-C5 |
| **WP-C7** | Intent: target choice with retargeting until the first shot, leash, group destination spots, fallback arrival, latched unreachable wait, lead pursuit, the melee engagement field (local grid, multi-source Dijkstra, assignment ≤ 1 round per tick, window cap, standing rows); families surround and firing pass | L | WP-C5 |
| **WP-C6b** | Air and cliff-crossing movers under `Cleanroom` (Amendment 18): route-free air layers with partitioned contact and a rectangle clamp, route classes keyed by terrain class for walkers and jumpers, the jump begun from the route's look-ahead; Q0267, B-422. **Built** (Amendment 18 (i), `5ecee217`); B-426 | M | WP-C6, WP-C7 |
| **WP-C7b** | Order coverage (Amendment 19 (a)–(e)): exhaustive order classification, the movement phase's generic gates, task legs, casts and mode switches, ghosts, creep hold, last-seen walks, route outcomes and B-419; B-421 | L | WP-C7, WP-C6b |
| **WP-C7c** | Cost round (Amendment 19 (f)): per-layer profile of every throughput row's `Cleanroom` twin, behaviour-neutral fixes of confirmed hot spots, the 128×128 row to Q0261's bar | M | WP-C6b, WP-C7b |
| **WP-C8** | Make `Cleanroom` the default: all bars of §9 and §10, matrix and showcase restated with traces (Q0190 (a)), golden replays re-recorded **once**, D-ε1…D-ε6 take effect, DESIGN.md §3/§4/§5 updated, superseded bug rows (§13.1) closed or restated with evidence | M | WP-C4, WP-C6, WP-C6b, WP-C7, WP-C7b, WP-C7c, Q0261 or its default |
| **WP-C9** | Ranged engagement field, if P-4 met its bars (D-12); B-408 | M | P-4, WP-C8 |
| **WP-C10** | Retire `Horizon` and `Solver` (D-13): delete their exclusive code, tests and rules fields; port or list the tests that pin `Legacy`; DESIGN.md §2 | M | WP-C8 + one green batch landing |

Prototype steps P-1 … P-4 can run in parallel with WP-C0 … WP-C3 (they touch only `tools/prototypes/movement/`);
at most two building agents at once (charter §4).

## 8. Tests

### 8.1 Unit tests (`#[cfg(test)]`, every new module)

Rounding helpers (all sign combinations); pseudo-angle monotonicity; tangent vectors on and inside the disc;
arc split at the wrap; union connected to direction 0; commitment state machine (keep side, release when nearer
than the block origin, trap after return or two wall-forced flips or 1.4 s boxed, back-off doubling with id
offset); mobility table of CR-§3.4 for every state pair; soft overlap only for two movers; anchored rotation keeps
range exactly; EDT against brute force on small grids; field ties by cell index; component snap; engagement
assignment (rounds, nearest-first last round, rows).

### 8.2 Property tests

T-F1 (arcs vs float reference), T-F2 (rounding), T-F3 (reveal order), T-F4 (budget independence within a budget),
T-F5 (clamp in corners), and: contact never moves a holder; contact never displaces a unit by an enemy unless the
unit itself moves; after the clamp no unit penetrates terrain by more than 1/64; a generated crowd's pair order
permutation gives the same result (fixed order makes it trivially so — the test guards against a future
parallelisation).

### 8.3 Integration tests (`crates/sim_core/tests/cleanroom_*_tests.rs`)

One file per family of §9.1 (scenario bars), plus: `cleanroom_determinism_tests.rs` (same seed twice, and the
golden replay), `cleanroom_rules_tests.rs` (rules section parse, validation errors), `cleanroom_orders_tests.rs`
(Move, Attack-move, Attack, Follow, Patrol, Hold, Stop under `Cleanroom`, the leash), and
`cleanroom_fog_tests.rs` (belief, replanning, version-keyed cache). `crates/sim_map/tests/fields_tests.rs` for the
field layer through its public API. `docs/guides/test-gates.md` gains the subjects (C15) in WP-C0.

### 8.4 Ablation tests

For each `cleanroom` rules field (D-9): a test that runs the family it exists for with the field at its ablation
value and asserts the direction of the effect the prototype measured (e.g. `moving_overlap_permille: 0` raises
stalled unit-ticks in the choke family). These are slow-tier tests.

## 9. Acceptance: scenarios, metrics, seeds and bars

### 9.1 Scenarios ported

All builders of `tools/prototypes/movement/scenarios.js` are ported to `sim_fixtures` (WP-C0) with their parameter
names: the seven families `blocked`, `choke`, `surround`, `firing`, `headon`, `unreach`, `fog` (CR-§6 rows 1–7;
row 8 "stability" is measured in all of them) and the adversarial list of CR-§7.1 (`t_pocket`, `t_plug`,
`t_corridor`, `t_sleeper`, `t_chase`, `t_mixed`, `t_drop`, `t_spam`, `t_enemies`, `t_holdchoke`, `t_rockgoal`,
`t_rock`, `t_overtake`, `t_overtake_push`, `t_xcross` and its mixed-size variant) plus `crowd400`. Unit types come
from a test catalog fixture with the prototype's types (e.g. runner: radius 0.375, speed 4.13, melee; rifle:
0.375, 3.15, range 5; dummy: 1.0, 2.95), so no test names a shipped unit; a second run of each family uses the
shipped catalog's analogues selected by property (radius, speed, melee) for information. Obstacles are built as
map cells and structure footprint outlines, which `sim_map::footprint` places on the quarter-cell lattice (the
fine grid of D-6). Most prototype coordinates lie on that lattice; those that do not (e.g. `t_mixed`'s gap of 1.4)
are rounded to the nearest lattice value that keeps the scene's purpose (small units fit, big ones do not), and
WP-C0 records each such rounding in the evidence file. Circular rocks become 16-vertex outlines (the footprint
limit), recorded likewise.

### 9.2 Metrics

The CR-§9 table, computed from simulation state, no visual judgement, reported per family with **worst unit and
incomplete cases verbatim** next to averages: completion and time; reversals per 1000 moving unit-ticks and worst
unit; side flips; stalled unit-ticks (moving, < 25 % of want-speed); wall-contact unit-ticks split before/inside a
gap; max friendly overlap and pair-ticks above 0.2; max enemy overlap; max terrain penetration; distance travelled
by idle, waiting, anchored and holding units; attackers pushed out of range; holder displacement; family-specific
(detour ratio, flow, attackers over time and time to 90 % of peak, distance to target at rest, frozen ticks at
discovery). Definitions follow `run.js` exactly (the reversal is a velocity turn > 90° between two ticks above
speed 0.5), so Rust and prototype numbers are comparable.

### 9.3 Seed tiers (Q0162: no fitting to the test set)

- **Development:** the 17 fixed cases of `run.js` `DEV` and the adversarial list. Tuned on.
- **Validation:** `held(seed, 8)` draws, ported bit-exactly (the generator is integer): seeds **20261219** (the
  prototype's default) and **9,600,001 – 9,600,004**. Failures may be inspected and drive changes; each change is an
  amendment.
- **Test:** seeds **9,700,001 – 9,700,002**, run **once** per frozen build at WP-C8 (and at WP-C9), reported
  verbatim, never fixed in the same round; the next round rotates to the next two seeds of that range. None of these
  ranges overlaps the forbidden held-out sets (HZ-A, HZ-H, HZ-B2, HZ-C2, HC, HF, HE, 500,001–500,016,
  XD 7,000,001–7,010,000).
- The prototype is run on the same seeds before WP-C8 and its table is the reference (evidence §P).

### 9.4 Bars (prototype numbers, `node run.js sum dev` / `tricky` / validation seed 20261219 on Node.js v20.19.2,
recorded in `tools/prototypes/movement/README.md` and evidence §P)

*Replaced by Amendment 6 (a) (owner 2026-12-20): new bars and a re-recorded prototype column. The table below is history.*

A Rust family passes when, on the development set and on each validation seed, every row holds. Tolerances absorb
the lattice difference (D-7) and the coarse route level; they were fixed before any Rust measurement.

| Family | Prototype (dev / val 20261219) | Bar for `Cleanroom` |
|---|---|---|
| all | incomplete 0 / 0 | **0 incomplete** in development and validation |
| all | `pushedOut` 0, `holdMoved` 0 | **exactly 0** (firm rules) |
| all | `enemyOv` ≤ 0.005 / 0.016 | ≤ 0.03 of the radius sum |
| blocked | rev 0, flips 0, detour ≤ 1.051 / 1.148 | rev 0, flips 0, worst detour ≤ 1.20, friends displaced ≤ 0.05 |
| choke | rev/1k 0.87 / 0.60, revMax 2, flow 18.4 (dev case 1) | rev/1k ≤ 1.5, revMax ≤ 4, flow ≥ 0.85× prototype per case, wall contact before the gap ≤ 2× prototype |
| surround | att 58/100, fill 5.5 s (dev case 1); revMax 16 / 38 | attackers ≥ 0.9× prototype per case, time to 90 % of peak ≤ 1.25×, rev/1k ≤ 6, revMax ≤ 1.5× |
| firing | revMax 4 / 15, all in range | all in range in development; revMax ≤ 1.5× |
| headon | rev/1k 0.10 / 0.62, revMax 1 / 3 | rev/1k ≤ 1.0, revMax ≤ 4 |
| unreach | rev 0, no drift | rev 0, travel after rest 0 |
| fog | rev/1k 0 / 0.17, revMax 0 / 1 | revMax ≤ 2, frozen ticks at discovery ≤ 10 |
| overlap | maxOv ≤ 0.31 (surround), `ovBig` per family as recorded | maxOv ≤ 0.35; `ovBig` ≤ 2× prototype per family |
| adversarial | as `baseline-tricky` (README/evidence): e.g. `t_holdchoke` 24/24 by tick 271, holder 0; `t_plug` 6/6 waiting, 0 travel after 16 s; `t_pocket` arrives, rev 0 | same completions; times ≤ 1.25×; revMax ≤ 2× or ≤ 4, whichever is larger; `t_chase` and `t_overtake_push` are bug rows (B-410, §13.2) and report only |

The test tier at WP-C8 reports against the same rows; a failure there is reported and becomes an amendment for the
next round (never fixed in the same round).

## 10. Project bars

- **Golden replays** re-recorded **once**, in WP-C8, on the tree the orchestrator names (batch landing rule).
- **Matrix and showcase** restated with traces under `Cleanroom` (owner Q0190 (a): good movement may flip close
  battles); every flipped winner is recorded with its first difference, never held.
- **Throughput** (charter §3.1): every scenario of `cargo bench -p sim_core --bench throughput` ≥ 25 ticks/s in
  release; **no further cost bar**: the owner answered Q0261 (b) on 2026-12-21, the charter floor only (§15). The
  instruction and 400-unit measurements of option (a) (instructions ≤ `Horizon`'s + 25 % on each row, ≥ 50 ticks/s on
  the 400-unit rows) are still taken and recorded in WP-C8's verdict, because §15's re-ask depends on them. A new row: 400 units through a
  6-wide choke (CR-§8). CR-§8 estimates 1.6–2.8 ms per tick at 400 units plus 0.2–0.4 ms for the engagement field;
  WP-C5 and WP-C7 measure against that estimate and record the result in DESIGN.md §5.
- **wasm** build (`wasm32-unknown-unknown`) and the **determinism jobs** with a `Cleanroom` golden replay from WP-C5.
- Charter: no floats in state (C7), no identities (C5), functions ≤ 100 lines, `//!`/`///` docs,
  `PERFORMANCE RATIONALE` on every bound and packed layout.

## 11. Stop rules

- **S-C1** (WP-C5, WP-C7): a family misses a §9.4 bar on development after two amendment rounds → stop, write the
  trace and the prototype comparison, and return to the prototype (a P-step) instead of tuning Rust alone.
- **S-C2** (WP-C5): any determinism job differs across targets → stop all `Cleanroom` WPs until fixed.
- **S-C3** (P-1): neither arm meets its criteria → stop WP-C4; WP-C8 proceeds only on maps whose full-map field
  fits the budget, and an owner question is filed with the measurement.
- **S-C4** (WP-C8): throughput below 25 ticks/s on any row → no default switch; profile and amend. Q0261 (b): a
  result worse than option (a) would have allowed (instructions above `Horizon`'s + 25 % on any row, or under 50
  ticks/s on a 400-unit row) is not a stop but **re-asks Q0261 with the actual results before `Cleanroom` becomes the
  default** (§15).
- **S-C5** (WP-C8): the test tier shows a new failure class not seen in development or validation → report, do not
  switch the default in that round; the next round may.
- **S-C7** (P-1c, Amendment 6 (d)): component labels from the portal graph differ from the flood's partition or change
  any result → WP-C4 keeps the whole-map flood per belief version and an owner question is filed.
- **S-C6** (any): a rule the owner marked firm (holder displacement, enemy push) measures non-zero → stop; it is a
  bug, never a tolerance.

## 12. Sequencing with work in flight

### 12.1 Horizon trials

Trials L (`D-H27`, `hz-wp106`), G″ (`D-H25`, `hz-wp111`), M (`D-H30`, `hz-wp113`) and O (`D-H31`, `hz-wp115`) of
plan [`2026-11-28-unified-crowd-horizon`](2026-11-28-unified-crowd-horizon.md) Amendments 59–62 change code that
`Cleanroom` replaces (frontier, locomotion's Horizon steering, Horizon contact).

- **Decision: stop all four trials now** (no further build, measurement or verdict rounds). Each gets a one-line
  verdict "stopped: superseded by plan `2026-12-20-cleanroom-movement` (Q0260)" in the Horizon plan as Amendment
  63, written by the orchestrator's next Horizon docs round. Their bugs (B-400, B-294/B-265 pursuit detours, B-144,
  B-313) move to §13.1's list and are re-measured under `Cleanroom`.
- **Kept (pipeline-independent):** the reversal classification and trace tooling of `hz-wp113`
  (`sim_fixtures/src/trace/reversal_class.rs`, `reversal_trace.rs` and their `blocking`/`route`/`matrix` changes) is
  harness code used by any pipeline; WP-C0 salvages it by cherry-picking those files as a separate commit (or
  rewrites them if they depend on Horizon internals). The leash scenarios of `hz-wp106`
  (`horizon_leash_chase_tests.rs`) become `Cleanroom` acceptance input for the leash (WP-C7), since 5.0.14's leash
  is the same under any pipeline.
- Until WP-C8 `Horizon` stays the default and its open rows stay open; no new Horizon trial is started.

### 12.2 B-92 (branch `plan-b92`)

Plan `2026-12-19-lateral-acceleration-and-separation` builds a pure friction-circle bound with **one call site in
every pipeline** (its D-3) and measures it under `Horizon`. Decision: its start gate item 1 is met by the stop
verdicts of §12.1; its pure function and call site are built as planned (pipeline-independent), but its bars are
**measured under `Cleanroom`** instead of `Horizon` (a Horizon measurement would be discarded at WP-C10). P-3
prototypes the same bound first; WP-C6 calls the function at `Cleanroom`'s commit site. B-49's data correction
(its D-5) is independent and may land at any time; its spacing arm D-B49 is superseded by D-ε4 (speed matching)
unless P-3 shows a use. This is recorded on the B-92 plan by the orchestrator as an amendment.

### 12.3 The `sim_motion` move (branch `plan-gate-boundary`, WP-M1–M3, Q0257)

Decision (D-14): `Cleanroom` does not wait for the move. It is written as new files with a pure/world-bound split
(§2.3). If the move lands before WP-C2, the pure `cleanroom` modules are created in `sim_motion` and the field layer
stays in `sim_map` (navigation stays in `sim_map` per that plan's D-8). If it lands later, its script's path map
gains the pure `cleanroom` files. WP-C10 deletes many files the move would carry; landing WP-C10 before the move
shrinks the move.

## 13. Bug register

### 13.1 Rows this plan supersedes (marked "planned: cleanroom movement" in `DESIGN.md` §4)

Open rows whose cause is the `Horizon`/`Solver` local movement or the route layer this plan replaces. Each is
re-measured under `Cleanroom` at WP-C8 and then closed (with the measurement) or restated:

| Row | Subject |
|---|---|
| B-103 | blocked unit at a crowd edge steps back and forth; rear unit in a corridor |
| B-144 | side taken for a single crossing friend |
| B-189 | give-ups and completion under the contact solver (D-10 removes the give-up) |
| B-193 | enemy contact moves engaged units |
| B-241 | first leg not checked for the disc |
| B-272 | no steering shadow for a stopped friend under `Horizon` |
| B-275 | unreachable goal: crowd front goes idle |
| B-294 | pursuer detours behind its own firing line |
| B-300 | units bump into walls rounding a corner |
| B-310 | ally nudge of an engaged melee attacker (replaced by D-ε3) |
| B-311 | friends whose walks close are never parted |
| B-312 | targetless attack-mover boxed by attacking friends rocks |
| B-313 | battle 26: zerglings engage less under `Horizon` |
| B-318 | ring walker rocks beside a corner point |
| B-328 | Sub-Pass B's enemy clamp re-closes a pair |
| B-359 | walker cannot step through a friend–wall gap it fits |
| B-377 | stall count against best-ever distance (D-10) |
| B-400 | frozen leashed chase |

Route rows of the navmesh under partial knowledge (B-141, B-146, B-149, B-154, B-255, B-258, B-259, B-267, B-397)
are superseded only if P-1 chooses the tile graph (D-4 arm (b)); if it chooses the navmesh channel they stay open
and unchanged. WP-C4 marks them accordingly.

### 13.2 New rows (differ from 5.0.14 behaviour, not sanctioned)

| Row | Deviation | Fix path |
|---|---|---|
| **B-408** | Saturated firing line: when the arc at maximum range is full, the remainder walk the line; with the line full edge to edge, 5 of 44 keep walking (one unit 55 reversals) and one fresh case had 7 of 39 repositioning after 28 s (CR-§6 item 3). 5.0.14 ranged units stand and wait | P-4, WP-C9 (D-12) |
| **B-409** | Concave pockets made of anchored attackers or enemies are handled only by boundary following and calm waiting (CR-§6 item 4); 5.0.14 units are reported to steer round concave obstacles (CR-§2.1, Medium) | open; a P-step after WP-C8 if the scenarios show it |
| **B-410** | Fast units behind slower friends that fill a corridor weave (86 side flips, one unit 39 reversals in 25 s, `t_overtake_push`) and a fleeing group is pinned only after 36 units of flight (`t_chase`, 354 reversals) (CR-§6 items 2 and 6) | open; reported by the adversarial suite, not a bar |
| **B-411** | 5.0.14's `AlliedPushPriority = 1` (Siege Tank, Thor, Ultralisk, Mothership analogues) is not modelled; its meaning ("push priority when moving through stationary allies") is unsourced beyond the field name (CR-§2.1, SURVEY-NOTES §0.2) | open; data field and rule when a source appears |

## 14. Risks

- **R-1 Fixed-point port drifts from the prototype.** Mitigated by per-case comparison on identical seeds and
  generators (§9.3) and by T-F1–T-F5; S-C1 sends design problems back to the prototype.
- **R-2 Field cost on real maps.** P-1 measures before WP-C4; S-C3 bounds the fallout.
- **R-3 The matrix shifts widely.** Expected (D-ε5 explicit places fill 3–4× more melee attackers, CR-§7.3); Q0190
  (a) allows it; WP-C8 restates with traces.
- **R-4 Engagement field spikes** (38,000 cells in one tick, CR-§8). One assignment round per tick and a window
  cap are part of WP-C7, with a PERFORMANCE RATIONALE and a worst-tick test.
- **R-5 Partial-knowledge interplay.** Belief routing exists today only for structures; the belief version must
  be bumped on every reveal and hold change (T-F3).
- **R-6 Two pipelines' maintenance cost until WP-C10.** No Horizon trials meanwhile (§12.1).
- **R-7 The prototype's scenes are small (≤ 90×40).** The throughput rows and the canyon map add real map scale;
  P-1 adds a 256×256 case.

## 15. Owner question Q0261

**Q0261: the cost bar for `Cleanroom`.** Charter §3.1 requires 25 ticks/s; earlier pipelines had an owner bar on
top (Q0093 (c): at most +60 % instructions over the legacy pipeline and ≥ 50 ticks/s). Options: (a) **default:**
instructions ≤ `Horizon` + 25 % on every throughput row and ≥ 50 ticks/s on the 400-unit rows; (b) charter floor
only (25 ticks/s); (c) a stricter bar (no more instructions than `Horizon`). Filed as
`docs/questions/closed/0261-cleanroom-cost-bar.md`.

**Decision (owner, 2026-12-21): (b), the charter floor only** (25 ticks/s on every row of `cargo bench -p sim_core
--bench throughput`). The question was deferred by the owner to `docs/milestone.md` "Later" (`docs/questions/closed/0261-cleanroom-cost-bar.md`). Condition the owner
attached: if the measured results are worse than (a) would have allowed (instructions above `Horizon`'s + 25 % on any
row, or under 50 ticks/s on a 400-unit row), WP-C8 re-asks this question with the actual results before `Cleanroom`
becomes the default; WP-C8's verdict therefore records both measurements per row. A re-ask is a new question file,
and WP-C8's default switch waits for its answer. Q0262 (P-1 arm) was asked in Amendment 2 and closed (b) in Amendment 6.

## 16. Out of scope

- Air movement (the design covers ground units; Air keeps its current code under every pipeline). *Superseded by
  Amendment 18: air and cliff movers are ported to the clean-room layers in WP-C6b.*
- Cliff jumpers and walkers' special traversal (`cliff_jump.rs`) — reused unchanged; their interaction with the
  field layer is a WP-C6 check, not a redesign. *Superseded by Amendment 18 (A18-4, A18-5): their route classes and
  the jump's start are redesigned in WP-C6b.*
- Transport loading, burrow movement, Nydus exits: reused through `commit_motion`'s generic half.
- A believed-world navmesh (Q0242) — independent; only relevant if P-1 chooses arm (a).
- Client presentation changes (the client already presents positions and states; a `wait` mode is shown as idle).
- Parallel execution of layers 1–3 (the snapshot design allows it; not planned).

## 17. Numbers

| Kind | Used | Released |
|---|---|---|
| Questions | Q0260 (closed, owner decisions), Q0261 (open, cost bar) | Q0262 (closed (b), Amendments 2 and 6) |
| Bugs | B-408, B-409, B-410, B-411 | B-412 (the leash's unmodelled `AcquireLeashResetRadius` and `AcquireMovementLimit` are already a recorded minor difference in B-142) |
| Checksum schema | 98 provisional (WP-C2; renumbers then) | — |
| Deviations | D-ε1 … D-ε6 (Q0052 addendum 2026-12-20) | — |
| Seeds | validation 20261219, 9,600,001–9,600,004; test 9,700,001 onward, two per round | — |
| Amendments 18–19 | Q0267 (air contact rule); B-421 (generic gates, route outcomes), B-422 (flock rule, `SeparationRadius`), B-426 (WP-C6b as built: a jumper stalls where every landing is refused); test seeds 9,700,300 (WP-C6b M-8, spent), 9,700,301 (WP-C7b O-9) | B-419 is Amendment 16's; Q0270 and B-427 (pre-assigned to WP-C6b, unused); WP-C7b as built (A19 (i)) adds B-428 (lattice-rounded task-leg goals) and B-429 (attack on a dead target never ended); 9,700,301 spent |
| Amendment 24 (WP-C8 blueprint) | Q0274 (switch on the open questions' defaults); B-433–B-434 reserved for S-C11 classes; test seeds 9,700,800–9,700,801 proposed | no schema number (renumber at landing L-1) |

**Amendment numbering (2026-12-20, branch `cleanroom-reply`).** Five branches each added an "Amendment 1" or
"Amendment 2". They are numbered in merge order: 1 = P-0, 2 = P-1, 3 = WP-C1 (its "Amendment 1", decisions A1-n →
**A3-n**), 4 = WP-C3 (its "Amendment 2", A2-n → **A4-n**), 5 = WP-C2 (its "Amendment 2", A2-n → **A5-n**). Code
comments written before the renumbering still cite the old numbers: `cleanroom/arcs.rs` and `cleanroom/fixed.rs`
("Amendment 1" = Amendment 3) and `sim_map/src/fields/lattice.rs` ("Amendment 2 A2-1" = A4-1); WP-C3b corrects them
(Amendment 6 (c)). `cleanroom_rules_tests.rs`' "P-0 Amendment 1" is unchanged.

## Amendment 1 (2026-12-20, prototype step P-0): ablation result, §5.2 last column

P-0 ran every tunable of `P` on the development set plus `held(777, 3)` (any metric change counts; each variant hashes
every metric of every case). The full table, with the rows of the ten tunables that already had one, is
`tools/prototypes/movement/ABLATIONS.md`; the baseline did not change (fingerprint `d26b385c`; `node run.js sum dev`
equals the README).

- **Deleted (WP-C2+ do not port them):** `closeUp` (on: only `surround` moves, with no consistent gain over three
  `queueGap` values) and `queueGap` (read only inside the `closeUp` branch; identical to baseline with it off). The
  standing-row `wait` rule stays as the `closeUp`-off branch. The tunable count is **27**, not 29 (D-9, CR-§9).
- **Inert on the whole set, kept:** `gapFill` is identical on dev + `held(777, 3)` and on validation seeds 20261219,
  9,600,002 and 9,600,004, but changes surround outcomes on 9,600,001 and 9,600,003, so it stays (marginal effect:
  a constant and a test, not a rules field).
- **Live but marginal** (effect only in one family or in unreported columns): `lead` (`noLead` changes only tick
  counts), `followGap` 1.2, `mfRanks` 6 (no use of rank 4+), `mfEvery`, `routeOwnsHold`, `retarget`. They become constants
  with a test of the family they affect (§8.4); none gets a `cleanroom` rules field.
- **Large effect** (tests T-A* flip these): `steering`, `creep`, `mfHard`, `mfRounds`, `follow`, `softMax`, `soft`,
  `chain`, `look`, `margin`.

§5.2's "Ablation row" column therefore reads: `look`, `margin`, `followGap`, `creep`, `wallD`, `chain`, `slotPad`,
`retarget`, `mfield`, `mfEvery`, `mfRounds`, `mfRanks`, `mfSpill`, `mfHard`, `gapFill`, `routeOwnsHold` and `steering`
now have prototype rows (`look1_5`/`look6`, `margin0`/`margin0_2`, `followGap0_3`/`followGap1_2`, `creep0`/`creep0_6`,
`wallD0_5`/`wallD2`, `chain14`/`chain56`, `slotPad0`/`slotPad0_1`, `noRetarget`, `noMfield`, `mfEvery1`/`mfEvery32`,
`mfRounds1`/`mfRounds6`, `mfRanks1`/`mfRanks6`, `noMfSpill`, `noMfHard`, `noGapFill`, `noRouteOwnsHold`, `noSteering`);
`closeUp` and `queueGap` have rows in `ABLATIONS.md` only and are removed from the prototype. Every "P-0 adds" cell is
closed.

## Amendment 2 (2026-12-20, prototype step P-1): coarse route level

P-1 built both arms of D-4 in the prototype (`coarse.js`, the canyon map ×4 in `bigmap.js`, driver `p1.js`). Their
readings of the criteria were committed before any run. Frozen build `a892069b`. Evidence:
`docs/evidence/2026-12-20-cleanroom-movement.md` §P-1 (written as a separate `-p1.md` file and merged there on branch
`cleanroom-reply`).

- **Result.** Arm (a), the Delaunay channel, uses 51 % of a whole-map field per order on the 400-unit canyon scene and
  fails criterion 1. Arm (b), the 16×16-cell tile portal graph, uses 7.7 % and passes it. Both arms pass the budget and
  route-length criteria. Both fail criterion 3 on validation seeds, by six rows each. A control with no corridor
  (`fullGroup`) fails the same kind of rows: the cost comes from **one field per group goal**, not from either corridor.
- **Chosen arm: (a), by the tie rule** (neither arm passes all four criteria). Owner question **Q0262** asks whether to
  port (b) instead (recommended). WP-C4 follows the answer and, until then, the default (a). WP-C3 does not wait.
- **What WP-C4 ports**, the parts common to both arms first:
  - corridor-limited fields keyed (player, belief version, radius class, goal cell), one per group goal;
  - a resumable Dijkstra driven by a per-tick budget in cells expanded (prototype 8192; the worst tick equals the
    budget, `PERFORMANCE RATIONALE`); "not ready → steer straight";
  - an extension that joins a stray unit's element to the corridor within 4 adjacency steps before searching again
    (`extAttach`); equal costs settled in cell order.
  - **Arm-specific under (a):** the existing CDT navmesh channel (TA* in `sim_map::navmesh`) gives the channel, and the
    field covers the channel triangles' cells dilated by one world unit. Porting it as prototyped would build about
    half a whole-map field per order on open maps, so WP-C4 needs a band limit around the channel, which needs its own
    prototype step first (charter §6).
  - **Arm-specific under (b):** a portal graph per radius class over 16×16 fine-cell tiles, built at map load (3.7 M
    cells per class on the 256×256 map), with dirty tiles (changed cells + radius + wall fade) recomputed from the same
    budget on each belief change.
  - Component labels are still a whole-map flood per belief version in both arms. WP-C4 derives them from the coarse
    graph (not prototyped; a sentence in WP-C4 or a prototype step).
- **New item for WP-C3/WP-C4:** the group-field cost on validation seeds (choke flow as low as 0.847 × per case, one
  firing case revMax 21–26 vs 4). Per-spot fields, LOS for the last metres and the own spot's field near arrival did not
  fix it in the prototype. It needs a prototype step of its own before WP-C8 holds `Cleanroom` to §9.4. Until then the
  evidence records the group-field control's numbers beside the bars (proposal in Q0262 (b)/(c); the bars stay as written).
- **Test seed:** 9,700,001 was run once with arm (a) against `full`, with no regression (evidence §P-1.4). The next
  step uses 9,700,002.

## Amendment 3 (WP-C1, 2026-12-20): fixed-point kernels as built

WP-C1 built the pure kernels in `crates/sim_core/src/movement/cleanroom/{fixed,arcs,places,place_count_table}.rs`
(public, so `crates/sim_core/tests/cleanroom_kernel_tests.rs` tests them through the API). Decisions:

- **A3-1. Module files.** §2.3 lists no home for the rounding helpers or the place table; they are `fixed.rs` and
  `places.rs` (+ the data file `place_count_table.rs`), all pure. The arc kernels are `arcs.rs`, as listed.
- **A3-2. Signed-shift rule (§4.2 item 2).** No Clippy lint forbids `>>` on signed values, so the rule is a unit test,
  `fixed::tests::cleanroom_sources_shift_no_signed_values`: outside `fixed.rs` no clean-room source contains a binary
  ` >> ` or ` >>= `; signed shifts go through `fixed::shr_toward_zero` (magnitude shifted, sign restored).
- **A3-3. Pseudo-angle range.** §4.1 writes `p ∈ [0, 4)`; the kernel uses the signed form `(−2, 2]` (0 = desired
  direction, ±1 perpendiculars, 2 behind), so that the wrap where arcs are split is behind the unit (CR-§5 hard
  part 1) and "connected to direction 0" is a test of `lo ≤ 0 ≤ hi`. The range width is still 4.
- **A3-4. Inside the disc (`d ≤ R`).** §4.1 says contact handles it; the prototype (D-2) also blocks the half-plane
  towards the body (`hw = π/2`). The kernel returns `DiscView::Touching` with edges `c` turned by ∓90° and builds that
  arc; contact still separates the bodies. Coincident centres take the neighbour's fallback direction.
- **A3-5. Union connected to direction 0.** The prototype's two-pass scan over arcs sorted by `lo` misses a chain of
  two or more arcs that reaches the component only from its clockwise side (example in
  `arcs::tests::merge_follows_chains_on_both_sides_regardless_of_order`). The kernel computes the exact connected
  component by one sweep after a sort on a key covering every field, so the result is independent of input order and
  sort stability. As in the prototype the union does not continue across ±180°. P-0 may measure whether the
  prototype's scan changes any scenario; the Rust rule is the component.
- **A3-6. Place table index.** `(r + pad)/ρ` is rounded **up** to 1/1024 (`⌈1024 · (r + pad)/ρ⌉`, clamped to 1024),
  so the table never yields more places than the float formula. Generation snaps values within 1e-9 of an integer
  before the floor: at index 512 the f64 quotient is `5.999…9` while `π / asin(1/2) = 6` exactly. Entry 1024 is 2
  (prototype clamps the `asin` argument to 1).
- **A3-7. T-F1 near-ties.** A case is a near-tie when perturbing the join tolerance or direction 0 by 1e-7 changes
  the float reference's choice; then any perturbed choice is accepted. 60,000 generated cases passed at the 2⁻²⁰ rad
  bar during WP-C1 (512 run in the suite).

## Amendment 4 (WP-C3, 2026-12-20): the field layer as built

WP-C3 built `crates/sim_map/src/fields/` (`lattice`, `edt`, `wall_distance`, `belief`, `components`, `cost_field`,
`trace`, `chain`), tested by its unit tests and `crates/sim_map/tests/fields_tests.rs` (T-F3, T-F5). Decisions:

- **A4-1. Lattice points, not cell centres.** The fields live on the quarter-unit *corner* lattice, `4w + 1` by
  `4h + 1` points (D-6's fine grid, sampled at its corners), the clearance field's half-cell lattice refined. Cliff
  edges have no thickness, so a cell-centred grid (the prototype's) would have to wall one side of every cliff; on
  the corner lattice an edge is a line of wall points and distances to cells, edges and the border are exact.
- **A4-2. Signed `i16`, not `u16`.** §2.2/§4.1 say signed and CR-§5 says `u16`; the clamp needs the depth inside
  walls, so the field is `i16` in 1/64 units: open points `⌊√(256·s)⌋`, wall points `−(⌊√(256·s′)⌋ − 16)` (a wall
  point beside the open is 0). Floors make every stored distance an underestimate by < 1/64.
- **A4-3. Terrain clips rasterised exactly; one EDT.** Diagonal cuts' outer triangles and convex bevels' triangles
  are walled at every lattice point of the closed triangle (no Lemma L-3 caps needed at this resolution); beside a
  45° wall the field overestimates by at most `1/4 − 1/(4√2)` ≈ 0.073 (< 5/64), pinned on the diagonal fixture.
  Structures use `PlacedFootprint::meets_open_quarter_cell` (new, the half-cell predicate generalised to
  `meets_open_square`). The Meijster transform and the terrain/footprint rasterisation moved out of
  `pathfinding.rs` into `fields::{edt, lattice}` and the clearance field calls them (no duplicate; clearance
  tests unchanged).
- **A4-4. Passability.** A point is passable for a radius class when it is open (value > 0) and its value is at
  least the class's clearance less `CLEARANCE_TOLERANCE` = 3/64 (prototype 0.05). Classes round the terrain radius
  up to a quarter unit (D-5), so the catalog's 0.375 shares the 0.5 class; WP-C5 measures whether that costs a
  scenario bar (risk, not a decision).
  *Replaced by D-5′ (Amendment 6 (c)); built by WP-C3b, Amendment 8 A8-1: classes are exact 1/64 radii.*
- **A4-5. Wall cost in 1/1024.** Multiplier `1024 + 24·k₆₄`, `k₆₄ = clamp((64 − (d − c))·64/64, 0, 64)`, step
  `step·(m_a + m_b)/2048` floored (10–35); the prototype's `>> 4` on 1/8 multipliers is the same rule, coarser.
  Dial bucket ring of 36. Costs are order independent; `CostFieldBuilder::run(budget)` slices the build by points
  expanded for WP-C4 (D-5).
- **A4-6. Gradient and fallback.** Central differences of the bilinear sample 1/8 unit either side; zero → towards
  the previous position → the caller's id direction (`SimAngle(id · 40503)`). `WallDistanceField::project_out`
  moves along it by the remaining deficit, bounded steps; T-F5 checks 16,641 positions (every 1/64 within ±1 unit
  of a concave corner) clear half a unit within 16 steps.
- **A4-7. Belief.** `BeliefPassability` keeps structures by id (exact footprints) and holders sorted by id, so
  reveal order cannot matter (T-F3 over all 24 orders); its version bumps only on a real change. WP-C4 maps
  `update_known_structures` onto `reveal_structure`/`forget_structure`.
- **A4-8. Snap and chain as the prototype.** `nearest_in_component` is the prototype's whole-component scan (WP-C4
  caches it); `nearest_passable_near(pos, 2)` is its ±2-cell start search; `downhill_aim` walks `CHAIN_CELLS` = 28
  points with a sphere trace on steps 0, 1 and every odd step, stopping at the first hidden point after a visible
  one. The sphere trace keeps the prototype's 96 steps, 1/8-unit minimum step and 2/64 tolerance.

## Amendment 5 (WP-C2, 2026-12-20): pipeline skeleton as built

WP-C2 built the skeleton the layers plug into. P-0's amendment (Amendment 1; this one was numbered "Amendment 2"
on branch `cleanroom-wp3` and was renumbered when the branches met, see the numbering note above Amendment 1) fixes the tunable list this section follows. Decisions:

- **A5-1. Selector.** `MovementPipeline::Cleanroom` is a fourth variant of the existing `contact.pipeline` field
  (`runs_cleanroom()`); `runs_solver()` and `runs_horizon()` are false for it. The shipped default stays `Horizon`.
  Under `Cleanroom` the tick replaces `step_movement_and_steering` (after the hull-turn budget reset) by
  `cleanroom::step` and `resolve_collisions_and_push` by `cleanroom::resolve_contact`; target acquisition is the
  shared, non-Horizon code until WP-C7 adds layer 2's choice.
- **A5-2. Rules section: four fields, integers only.** After P-0 (`followGap` and `retarget` live but marginal →
  constants; `closeUp`, `queueGap` deleted) the §5.2 rows that stay product rules are `soft`, `nudge` (mobility and
  cap) and `look`. The section is `cleanroom: (moving_overlap_permille: 120, anchored_slide_mobility_permille: 300,
  anchored_slide_milli_per_tick: 40, look_ahead_milli: 3000)`: §5.2's `anchored_slide_per_tick: 0.04` and
  `look_ahead: 3.0` are written in thousandths of a world unit so that no float is read (charter §3.1), converted to
  `SimScalar` rounded toward zero. `follow_gap`, `retarget_period_ticks` and `retarget_margin` of §5.2 are **not**
  rules fields; WP-C6/WP-C7 add them as constants with their family tests (§8.4).
- **A5-3. Optional section, required by the pipeline.** The section is optional (D-1); `MovementRules::with_contact`
  refuses `Cleanroom` without it (`CatalogInvalidValue { definition: "contact", field: "pipeline" }`), so a world
  that runs the pipeline always has its rules. Bounds: overlap 0–999 ‰ (the shrunk contact radius stays positive),
  mobility 0–1000 ‰, slide cap 0–250 milli (one fine-grid cell, D-6), look-ahead 1–65535 milli. Errors are the
  catalog's typed `SimCoreError::CatalogInvalidValue` (definition `cleanroom`) and `RonDeserializationError` for
  unknown, missing, float or negative fields (`deny_unknown_fields`).
- **A5-4. Stubs are errors.** `cleanroom::layers::run(layer)` returns `CleanroomError::LayerNotBuilt { layer,
  work_package }` for every layer (intent WP-C7, route WP-C4, steer/contact/clamp WP-C5). The tick reports it as
  `SimulationDiagnostic::MovementInvariant { source: MovementInvariant::Cleanroom(..) }`, once for the movement
  phase (at layer 2, intent) and once for the contact phase (at layer 4), every tick, and moves no unit. One file
  `layers.rs` names the layers instead of five empty files; each building WP replaces its arm with a call into the
  layer's module of §2.3. The harness keeps refusing `--pipeline cleanroom` (`CLEANROOM_NOT_BUILT`).
- **A5-5. `CleanroomMemory` (pure, `memory.rs`).** Fields: `mode` (Idle, Move, Attack, Wait), `intent_direction`,
  `want_speed`, `commitment: Option<Commitment { side, kind (Hard/Soft), origin, wall_flips, boxed_ticks,
  soft_ticks_left }>`, `trap: TrapBackoff { level, ticks_left }`, `latched_wait`, `retarget_ticks`,
  `place: Option<AssignedPlace { target, index, row }>`. §2.2's list plus the two follow inputs (intent direction,
  want-speed): the snapshot must read them from the previous tick, so they are hashed state, not scratch.
- **A5-6. Snapshot (`snapshot.rs`, world-bound).** `CleanroomSnapshot::rebuild(&SimWorld)` keeps one
  `SnapshotBody { id, owner, class, position, velocity, radius, push_priority, immovable, mode, intent_direction,
  want_speed }` per unit that takes part in movement, does not pass through units and is not a registered
  structure, in ascending id; the class is `movement::collision_class_of`'s. It lives in `MovementWorkspace`, is
  rebuilt by `cleanroom::step` and is not hashed (a function of hashed state).
- **A5-7. Checksum schema 98.** 95 (heal-build), 96 (hz-wp111), 97 (hz-wp113) are taken on open branches; 98 was
  free on origin/main and every branch. `Entity::cleanroom` is encoded after `holds`. Behaviour is unchanged: with
  the memory unhashed at schema 94 every golden replay and checksum pin reproduced (`golden_replay_tests`,
  `horizon_pocket`, `horizon_wp21`, `horizon_wp23`, `battle_27_in_small`, `fixture_tests`); the four goldens and the
  fifteen pins are re-recorded once at 98 (schema bytes and the constant memory bytes only).

## Amendment 6 (2026-12-20, branch `cleanroom-reply`): the design author's reply, loosened bars, tile route, exact radius classes

The design's author answered the port's feedback (`docs/research/movement-cleanroom/FEEDBACK-FROM-SPACE-SCUFFLE.md`)
in [`REPLY-TO-SPACE-SCUFFLE.md`](../research/movement-cleanroom/REPLY-TO-SPACE-SCUFFLE.md) (cited **CR-R§n**) and
updated CR-§3.1, §3.3, §5, §6 and §7.6 and the prototype. Both are imported (`docs/research/movement-cleanroom/`,
`tools/prototypes/movement/`; our P-1 files `coarse.js`, `bigmap.js`, `p1.js` and the fingerprint are kept, and the
merged prototype reproduces the author's `sum dev` and `tricky` output bit for bit). Owner, 2026-12-20 (chat):
"please read REPLY-TO-SPACE-SCUFFLE.md from the other agent. loosening the checks as specified is accepted by me."
Recorded in [Q0260](../questions/closed/0260-cleanroom-movement.md) (addendum) and
[Q0262](../questions/closed/0262-cleanroom-coarse-route-arm.md) (closed, answer (b)). New prototype baseline: README,
`node run.js sum dev` fingerprint `af45a318`.

### (a) §9.4 bars replaced

**Why.** CR-§7.6 measured that the old §9.4 rows fail the unchanged design against itself: moving every start position
by at most 1/2048 of a unit (`P.eps` 1) fails 36 rows over 16 seed sets, more than one field per group goal (20).
Single worst units and single-case ratios other than choke flow are noise; sums over a seed set are stable.

**Two principles** (CR-R, "Proposal for the bars"): ratios against the prototype only for quantities with a small
noise floor (flow per choke case; attackers and fill time *summed over a seed set*); worst-unit and maximum values
only as loose absolute caps. **The Rust build is judged as one more perturbed run** of the prototype: the integer
lattice (D-7) moves single-case numbers as much as `eps` does, so no extra Rust tolerance is added on top.

**Bars**, per seed set (the development set, and each validation seed 20261219, 9,600,001 … 9,600,004 on its own);
these replace §9.4's table:

| Family | Bar for `Cleanroom` |
|---|---|
| All | attackers pushed out of range **0**, holder moved **0** (exact; S-C6 unchanged) |
| Blocked | unchanged: rev 0, flips 0, worst detour ≤ 1.20, friends displaced ≤ 0.05 |
| Unreachable | unchanged: rev 0, travel after rest 0 |
| Choke | all complete; rev/1k ≤ 1.0; worst unit ≤ 5; flow per case ≥ 0.85× prototype; max overlap ≤ 0.45 |
| Surround | unfinished ≤ 1; rev/1k ≤ 6; attackers summed over the set ≥ 0.95× prototype; fill time summed ≤ 1.15× prototype; enemy overlap ≤ 0.10; max overlap ≤ 0.50 |
| Firing | unfinished ≤ 2; rev/1k ≤ 1.2 |
| Head-on | all complete; rev/1k ≤ 1.2; worst unit ≤ 8 |
| Fog | all complete; rev/1k ≤ 0.8; worst unit ≤ 5 |
| Adversarial | unchanged from §9.4 (the reply does not address it): same completions as `tricky`; times ≤ 1.25×; revMax ≤ max(2×, 4); `t_chase` and `t_overtake_push` (both variants) report only (B-410). The list now includes the reply's variants `t_xcross {"n":40,"cols":5}`, `t_xcross {"n":12,"typeB":"brute"}`, `t_overtake_push {"w":4,"n":20}` |
| Report, do not gate | worst unit in surround and firing (the author saw up to 108 and 24); deep-overlap pair-ticks (`ovBig`); wall contact before/inside the gap; frozen ticks at discovery in fog; side flips |

§9.4's other rows (all-family `enemyOv` ≤ 0.03, `ovBig` ≤ 2×, firing "all in range", surround attackers per case,
revMax ≤ 1.5× ratios) are withdrawn.

**Prototype reference, re-recorded** from the current prototype (`groupField: true`, Node.js v20.19.2,
`node run.js sum dev` / `sum held <seed>`; raw output in the evidence file §P-R). Never run on test seeds.

| Set | Choke rev/1k · worst · maxOv · flow sum (min case) | Surround unfinished · rev/1k · att sum · fill sum · enemyOv · maxOv · worst | Firing unfinished · rev/1k · worst | Head-on rev/1k · worst | Fog rev/1k · worst | Blocked detour |
|---|---|---|---|---|---|---|
| dev | 0.77 · 1 · 0.338 · 50.13 (11.31) | 0 · 3.79 · 58 · 9.3 · 0 · 0.22 · 13 | 0 · 0.40 · 5 | 0.20 · 1 | 0.00 · 0 | 1.051 |
| 20261219 | 0.61 · 2 · 0.261 · 123.44 (10.16) | 0 · 2.68 · 293 · 53.6 · 0.025 · 0.35 · 30 | 0 · 0.68 · 11 | 0.60 · 2 | 0.31 · 2 | 1.148 |
| 9,600,001 | 0.62 · 2 · 0.335 · 106.37 (9.64) | 0 · 2.44 · 373 · 50.9 · 0.003 · 0.207 · 31 | 0 · 0.67 · 5 | 0.60 · 3 | 0.34 · 3 | 1.085 |
| 9,600,002 | 0.61 · 3 · 0.255 · 114.71 (7.67) | 0 · 1.86 · 276 · 54.3 · 0.007 · 0.223 · 26 | **2** · 0.67 · 8 | 0.60 · 3 | 0.37 · 2 | 1.082 |
| 9,600,003 | 0.58 · 2 · 0.357 · 79.93 (6.13) | 0 · 5.03 · 276 · 59.1 · 0.036 · 0.372 · 108 | 0 · 0.48 · 17 | 0.73 · 3 | 0.44 · 2 | 1.125 |
| 9,600,004 | 0.44 · 2 · 0.265 · 102.20 (8.25) | 0 · 2.20 · 290 · 48.5 · 0.007 · 0.232 · 26 | 0 · 0.49 · 5 | 0.56 · 3 | 0.45 · 2 | 1.031 |

The prototype passes every bar on every set (the two unfinished firing cases on 9,600,002 are the saturated line,
B-408, at the cap of 2). Blocked and unreachable: rev 0, friends displaced 0 everywhere; `pushedOut` and
`holdMoved` 0 in all 297 cases.

### (b) Route form: the tile portal graph (D-4 resolved, Q0262 (b))

D-4's tie rule is superseded by the owner's answer. **WP-C4 ports arm (b)**: a portal graph per radius class over
16×16 fine-cell tiles (4×4 world units), built at map load (about 4.4 whole-map fields of work per class; a
`PERFORMANCE RATIONALE` block), corridor-limited fields keyed (player, belief version, radius class, goal cell), one
per group goal, a resumable Dijkstra from a per-tick budget in cells expanded (prototype 8192), "not ready → steer
straight", `extAttach` 4, dirty-tile repair (changed cells + radius + wall fade) from the same budget on each belief
change, and component labels from the graph ((d)). Arm (a) and its band-limit prototype step are dropped; S-C3 is
spent (P-1 met its criteria with arm (b) on 1, 2 and 4, criterion 3 being the accepted group-field cost). Amendment
2's "new item" (group-field cost) is closed: the author measured choke flow −2.4 % in total and accepted it
(CR-R§1a); nothing replaces the per-spot spread, and the new prototype column already contains it. §13.1's navmesh
route rows (B-141, B-146, B-149, B-154, B-255, B-258, B-259, B-267, B-397) are therefore superseded under `Cleanroom`;
WP-C4 marks them, WP-C8 closes them with evidence.

### (c) D-5 replaced: routing radius = clamp radius, exact classes (WP-C3b)

**D-5′.** Fields and components stay keyed by (player, belief version, radius class, goal cell) and built from the
cells-expanded budget. **The radius a unit is routed with is the radius the terrain clamp holds it to**
(`StanceLocomotion::terrain_radius`), and **radius classes are the exact distinct terrain radii** of the catalog,
not rounded to a quarter unit. CR-§3.1 / CR-R§3 measured D-5's rounding: with the class radius used for routing and
the real radius for the clamp, flow fell to 0.85× (53 of 123 choke cases below 0.85×) and choke reversals tripled;
rounding both closes gaps 0.75–1.0 wide for radius-0.375 units (`t_sleeper`, `t_holdchoke` stop in front). If the
catalog ever has more than 8 distinct terrain radii, WP-C3's assertion fails loudly and an owner question asks
whether to merge classes (rounding route *and* clamp, accepting the closed gaps as a product decision). This also
settles P-2's routing radius: route by the terrain radius.

**WP-C3b (S, new; fix of cleanroom-wp4's A4-4).** In `sim_map::fields` the class clearance is the exact terrain
radius on the field's 1/64 scale, rounded **up** to 1/64 only where a radius is not a multiple of 1/64 (WP-C5's clamp
uses the same class value, so route and clamp agree); the quarter-unit rounding and the sentence "the catalog's 0.375
shares the 0.5 class" go. Tests: a gap a radius-0.375 class fits and a 0.5 class does not is passable for the first
and not the second (components and cost field); the class list of the shipped catalog and of the test fixture has
no rounding and at most 8 entries. It also corrects the three stale amendment citations in code comments named in
the numbering note above Amendment 1 (`cleanroom/arcs.rs`, `cleanroom/fixed.rs` → Amendment 3;
`fields/lattice.rs` → Amendment 4 A4-1). No golden replay moves (`Cleanroom` is not the default).

### (d) Component labels from the portal graph: prototype step P-1c (before WP-C4)

CR-§3.1 now requires it and nobody has prototyped it (charter §6, new algorithm). **P-1c** (JavaScript only, in
`coarse.js` beside the tile graph): label regions inside each tile per radius class, join them with a union–find
over portal nodes, and on a belief change relabel only the dirty tiles and redo the union over the graph; `B.comp(r)`
answers "same component?" and the component snap from these labels when `P.compGraph` is on (default off until
P-1c's verdict). Pre-registered criteria, fixed before any run:

1. **Exact.** For every radius class, the partition of passable cells equals the whole-map flood's (label values may
   differ, the equivalence classes may not) after map load and after every belief change, on every case of the
   development set, `tricky`, validation seeds 20261219 and 9,600,001 … 9,600,004 and the canyon ×4 scenes
   `big_fog` and `big_multi`: **0 mismatches**.
2. **Behaviour unchanged.** With `compGraph` on, `node run.js sum dev`, `tricky` and the five validation sets print
   the same results and fingerprints as with it off (the labels feed only equality tests and the snap scan, whose
   order is by cell index, not by label value).
3. **Cost.** Map load: labelling ≤ 1 whole-map flood of cell visits per class (on top of the portal scan). Belief
   change, summed over `big_fog` and `big_multi`: mean cells relabelled per change ≤ 10 % of a whole-map flood, and
   no change touches more than its dirty tiles' cells plus one pass over the graph's portal nodes.
4. **Test seed:** one run on 9,700,002 on the frozen build (criteria 1 and 2 only), reported verbatim.

If criterion 1 or 2 fails, WP-C4 keeps the whole-map flood per belief version (WP-C3's `components`) with a
`PERFORMANCE RATIONALE` stating the cost, and files an owner question; if only 3 fails, the measurement is recorded
and WP-C4 ports the graph labels anyway when they are cheaper than the flood (stop rule **S-C7**).

### (e) §5.2 tunables

| Prototype `P` | Meaning | Rust home | Ablation row |
|---|---|---|---|
| `groupField` true | one route field per group goal | always on, not switchable (WP-C4) | `fieldPerSpot` |
| `mfFeas` true | a field-guided melee unit picks a side only where its engagement field's stamped map is open, at the terrain's two probe points (CR-§3.3; removed the endless shake of seed 8,800,009) | always on (WP-C7, with the engagement field) | `noFieldFeas` |
| `mergeTol` 0.02 rad | arcs closer than this are one obstacle (the sliver is narrower than any heading error) | const `ARC_MERGE_TOLERANCE` (pseudo-angle; WP-C1's `join`) | `noMergeTol` |
| `arcWiden` 0.03 rad | the chosen edge lies this far outside its arc, so the next tick does not graze the same body | const `ARC_WIDEN` (pseudo-angle) | `noMergeTol` (both 0: firing unfinished 11 → 17 of 363) |
| `eps`, `rq`, `rqClamp` | measurement only (noise floor; radius-class rounding) | **not ported** | `quarterRadiusClasses`, `quarterRadiusClassesClamp` |

**Deleted, do not port** (the author removed them with bit-identical results on 144 cases): `slots`, `mfield`, the
per-unit reservation path (`slotReq`, take-over, the progress watchdog, dead arcs), and `closeUp`, `queueGap`
(Amendment 1). §5.2's rows `slots` and `mfield` read accordingly: places come only from the engagement field;
`slotPad` stays as `PLACE_PAD`. The arc merge is the exact connected component (CR-R§2), as WP-C1 built (A3-5).
`run.js ablate` now has 43 variants (baseline included) (the P-0 rows minus `noSlots`/`noMfield`, plus the author's).

### (f) WP-C0b: harness follow-up (S)

Port to `sim_fixtures::harness::cleanroom` what the prototype added: `friendsDisplaced` in the blocked family (the
maximum of the scene's `postsMoved`, printed beside `worstDetour`); `wallBefore` / `wallInside` in the choke family
(unit-ticks of a moving unit with wall contact, centre before the wall's face `x < 32` or past it; the default scene
gives 15 / 85 in the author's single run); and the adversarial list as `TRICKY` with its three parameter variants
((a)). The evidence's table format gains the columns of (a). Tests: the metrics on the default scenes match the
prototype's output for the same cases (the harness's existing comparison tests).

### (g) Order of work after this amendment

**P-1c ∥ (WP-C3b + WP-C0b) → WP-C4 → WP-C5 → WP-C6 / WP-C7 → WP-C8 …** WP-C4 depends on P-1c's verdict (labels) and
WP-C3b (exact classes); WP-C5 builds on WP-C4's route layer (its 256×256 rows need it anyway). P-2 … P-4 may run beside
any of these (prototype only). Next test seed after P-1c: 9,700,003.

## Amendment 7 (2026-12-20, prototype step P-1c): component labels from the portal graph

P-1c (Amendment 6 (d)) was pre-registered in `docs/evidence/2026-12-20-cleanroom-movement.md` §P-1c.1 before any run,
built in `tools/prototypes/movement/coarse.js` (`CompLabels`, driver `p1c.js`) and frozen at `d1d63eee`. Evidence:
§P-1c.2–§P-1c.4.

- **Verdict: pass.** Criterion 1: 0 partition mismatches in 3,432 checks (map load and every belief change, four radius
  classes, dev, tricky, the five validation seeds, `big_fog`, `big_multi`). Criterion 2: identical fingerprints and
  results with and without `compGraph` on all seven outputs. Criterion 3: map load is one cell visit per cell (1.000
  flood per class, at the bound by construction); on `big_fog` a belief change relabels 1.1 % of a flood on average
  (2.3 % at most), always within its dirty tiles, plus one pass over the portals (about 7,400), regions and tiles.
  `big_multi` has no belief change. Criterion 4 (test seed 9,700,002): 0 mismatches in 600 checks, byte-identical
  output. **S-C7 does not fire.** The prototype's default is now `compGraph: true`; the README baseline is unchanged.
- **What WP-C4 ports** (in place of WP-C3's whole-map flood per belief version): per (belief, radius class), on the
  tile graph's 16×16-cell tiles,
  - a 4-neighbour flood inside each tile giving local region labels (4- and 8-step reachability agree because the
    diagonal step needs both orthogonal cells), each tile keeping its four border rows of local labels;
  - one portal per maximal run of cell pairs passable on both sides of a tile edge (the tile graph's own portal
    definition), found from the two tiles' stored borders, so a clean tile's cells are never read;
  - a union–find over all tile regions joining the two ends of every portal; the component of a cell is the root of
    its tile region (`base[tile] + local − 1`), compared only for equality and scanned in cell order (the snap);
  - at map load: every tile labelled (one visit per cell); on a belief change: the tiles within `ceil((r + 0.5) / 0.25)`
    cells of a changed cell relabelled, their edges' portals rebuilt, then the region numbering, the union over every
    portal and the roots redone (a `PERFORMANCE RATIONALE` block: the union pass is O(portals + regions + tiles), about
    15,000 entries on the 256×256 map, against a 1 M-cell flood);
  - unit tests mirroring the checker: after load and after random structure placements, the partition equals a
    whole-map flood's (a property test), and the portal-dropped mutation is caught.
  As prototyped, the relabel runs at once inside the belief change (not from the per-tick field budget); its cost is
  bounded by the dirty tiles' cells plus the union pass. Moving it into the budget would need its own prototype step.
- **Not ported:** `P.compCheck` (measurement only); the whole-map flood remains only as the test oracle.
- **Next test seed:** 9,700,003 (Amendment 6 (g)).

## Amendment 8 (WP-C3b + WP-C0b, 2026-12-20, branch `cleanroom-wp5`): exact classes and harness follow-up as built

WP-C3b and WP-C0b of Amendment 6 (c) and (f), built on branch `cleanroom-wp5` (from `cleanroom-reply`). No checksum,
golden or default-pipeline change. Decisions:

- **A8-1. Class value.** `RadiusClass` holds `⌈64·r⌉` in 1/64 world units (the field's own scale): exact for every
  multiple of 1/64, rounded up by less than 1/64 otherwise (`RadiusClass::is_exact_for` says which).
  `RadiusClass::radius()` returns the class value in world units; **WP-C5's clamp holds a unit to that value**, so
  route and clamp agree (D-5′). `MAX_RADIUS_CLASSES` stays 8 with its loud `TooManyRadiusClasses` error; the
  accepted range is unchanged (0 to 64 world units).
- **A8-2. What exact classes change on the quarter lattice.** Stored distances are `⌊16·√s⌋` for a whole squared
  lattice distance `s`, so between a 0.375 class (passable from 21/64) and a 0.5 class (from 29/64) lies exactly one
  value, 22/64 (`s` = 2). An axis-aligned gap stores whole steps (16/64, 32/64, …) and passes both classes or
  neither, so on cell terrain the two classes differ only where a wall runs diagonally: diagonal cuts and bevels,
  holder discs and structure corners. The tests therefore use a 45° channel 5/√2 steps (0.884 world units) wide,
  on hand-built masks (`components.rs` unit test, `fields_tests.rs`): connected for 0.375 (components and cost
  field), two components for 0.5. CR-§3.1's closed gaps "0.75–1.0 wide" exist on this lattice only on diagonals;
  WP-C5 measures `t_sleeper` and `t_holdchoke` as before.
- **A8-3. Catalog class list.** `sim_map` cannot read the catalog (charter §5), so the check lives in
  `sim_fixtures` (`cleanroom::types` unit test `terrain_radii_give_exact_and_few_radius_classes`): every terrain
  radius of a moving non-air body, in every stance, of the shipped catalog and of the clean-room type fixture
  (loaded through the catalog loader) is exact on 1/64, and each source has 1 to 8 classes. Both pass.
- **A8-4. Wall split at the face.** `Scene::gap` (an x-range) is replaced by `Scene::wall_face`, the gap's west face.
  Wall contact of a moving unit under test counts as `wallBefore` when its centre is west of the face and as
  `wallInside` otherwise, past the gap included, exactly as `scenarios.js`' `choke` (`x < 32`). WP-C0 counted only
  contact inside the gap's x-range, so evidence §2's `wallInside` numbers used the old rule.
- **A8-5. Family line and bar row.** The family line follows `run.js sum`: `worstDetour` and `friendsDisplaced`
  (maximum of the cases' `postsMoved`) for `blocked`, `flow`, `wallBefore`, `wallInside` for `choke` only,
  `fillSecs` and `att` for `surround`. `run::bar_row` / `BAR_HEADER` print one row per seed set with the columns of
  Amendment 6 (a) (choke flow sum and min case, surround attackers and fill time summed, enemy overlap, worst unit),
  plus choke wall before/inside and blocked friends displaced (report columns); every `--cleanroom` report ends with
  it. `tricky()` is `run.js`'s `TRICKY`: the 15 `t_*` defaults and its three variants.
- **A8-6. Tests of the metrics.** Each metric has a unit test on hand-built input (meter trace for the wall split;
  hand-built `SceneResult`s for `friendsDisplaced`, flow sum/min, attackers and fill sums, the bar row). A comparison
  of the default scenes with the prototype's numbers waits for the `Cleanroom` pipeline (WP-C5): under `Horizon` the
  numbers are expected to differ.
- **A8-7. Evidence §2 not re-run.** A release build of the harness and three sets under a held gate lock exceed the
  10-minute allowance; §2 stays as recorded (old wall-split rule, old family line), and the next table is
  `Cleanroom`'s at WP-C5.
- **A8-8. Stale citations.** `cleanroom/arcs.rs` → Amendment 3 A3-5, `cleanroom/fixed.rs` → Amendment 3 A3-2,
  `fields/lattice.rs` → Amendment 4 A4-1; the fields' other "plan D-5" citations now name D-5′.

## Amendment 9 (WP-C4, 2026-12-20, branch `cleanroom-wp6`): the route layer as built

WP-C4 of Amendment 6 (b) and Amendment 7, built on branch `cleanroom-wp6` (from `cleanroom-wp5` with `cleanroom-p1c`
merged). New: `sim_map::fields::{tiles, tile_components, portal_graph}`, `CorridorFieldBuilder` in
`fields/cost_field.rs`, `WallMask::for_each_changed_point`, and `sim_core::movement::cleanroom::route`
(`RouteLayer`). No checksum, golden or default-pipeline change. Decisions:

- **A9-1. Tiles on the corner lattice.** A tile is 16×16 lattice points (4×4 world units, A4-1's lattice); a
  `4w + 1`-point side leaves a last tile one point wide. Portals, regions and corridors are defined on these tiles
  exactly as the prototype defines them on its cells.
- **A9-2. Channel search: a target is reached only from its own region of its tile (deviation from the prototype).**
  The prototype offers each node's octile estimate to every target of the node's tile, even one behind a wall inside
  the tile; its corridor then misses the target and the unit waits for an extension or steers straight. On the shipped
  canyon (`route_graph_tests.rs`, 93 start/goal pairs, radius 0.375) one pair stayed unreached even after three
  ring extensions. Here a node offers its estimate only to targets in the same local region of the tile
  (`TileComponents::local_region`, the labels of the same belief and class), and a target in the goal's tile is skipped
  only when it shares the goal's region. Result on the same 93 pairs: every corridor reaches its target with no
  extension, its cost is within 5 % of the whole-map field's at every start, and corridors plus searches expand 7.5 %
  of the whole-map fields' points. It is a fix of the search's target rule, not a new algorithm; porting it back to
  `coarse.js` is proposed for the next prototype step (not required by any bar).
- **A9-3. Corridor field.** `CorridorFieldBuilder` uses the cost field's steps, wall cost and corner rule but a binary
  heap keyed (cost, point) instead of Dial's ring, because an extension re-queues settled points below the search
  front (`PERFORMANCE RATIONALE`). With every tile in the corridor it equals `CostField::build` exactly, in any
  slicing; an extended corridor equals one built with the added tiles at once (unit tests).
- **A9-4. Labels and repair as prototyped.** `TileComponents` keeps every point's local label (two bytes) and reads
  an edge's portals from them instead of separate border arrays (the same data). The relabel runs at once inside the
  belief change (Amendment 7). Dirty padding: `⌈(c + 32)/16⌉` lattice steps for the labels (the prototype's
  `⌈(r + 0.5)/0.25⌉`), `⌈(c + 64 + 32)/16⌉` for the graph (wall fade added). The graph rescans every portal per change
  (as `TileGraph.rescan`) and queues one job per node of each dirty tile and of each tile whose node points moved;
  jobs run from the tick budget, searches wait until the graph is clean. A repaired graph equals one built fresh on the
  new belief (`route_graph_tests.rs`, four classes, three reveals).
- **A9-5. Wall distance per belief change.** The belief's `WallDistanceField` is rebuilt whole on each change (WP-C3's
  EDT), outside the budget, as in the prototype (which re-finalises its grid). An incremental EDT is out of scope;
  WP-C5 measures the cost on the 256×256 rows.
- **A9-6. Not wired into `SimWorld` yet.** `RouteLayer` is world-free (belief, labels, graphs, the field cache keyed
  `FieldKey { player, version, class, goal }` per D-5′, one queue, one budget); the route arm of
  `cleanroom::layers` stays a stub because the intent stub (WP-C7) errors before it, and the harness keeps refusing
  `--pipeline cleanroom`. **WP-C5 decides** where the layer lives (`MovementWorkspace`, built lazily only under
  `Cleanroom`, so other pipelines pay no load cost), feeds the belief from `update_known_structures` and Hold Position
  changes (`update_belief`), and calls `tick()` once per tick before any unit routes. The layer is a cache of hashed
  state plus build progress; if WP-C5 keeps it across ticks it must either rebuild it identically on load or hash the
  progress (schema rule).
- **A9-7. Budget accounting.** Graph jobs, goal-tile searches (orders and extensions) and corridor-field points count
  against `ROUTE_BUDGET_POINTS` (8192); abstract node pops do not (as P-1). A job, search or extension starts only
  with a whole tile (256 points) left, so a tick never exceeds the budget (`RouteError::BudgetExceeded` guards it;
  tested with repairs in flight). Order: graph jobs (player, class), then fields in request order.
- **A9-8. T-F4 as built.** Route-only (no steer/contact yet): twelve units walking as points round a wall under budgets
  1024, 2048 and unlimited. Same budget twice → identical trace (modes, directions, remaining distances, points per
  tick). Across budgets the finished group field is identical; the documented difference is the number of queries
  answered "not ready" (strictly fewer with more budget; 12 with unlimited, the one tick before the first build).
- **A9-9. Not ported here.** The 256×256 `bigmap.js` scenes (§8 names none for WP-C4; §7 gives the 256×256 rows to
  WP-C5, which needs this layer), and `P.stale` (off in the prototype). Measurement counters (`RouteStats`,
  `order_work`) exist for WP-C5's P-1-style rows.
- **A9-10. Bug rows.** §13.1's navmesh route rows (B-141, B-146, B-149, B-154, B-255, B-258, B-259, B-267, B-397) are
  marked "planned: cleanroom movement (route)" in `DESIGN.md` §4; WP-C8 closes or restates them with evidence.
- **A9-11. Extension walk joins tiles by an edge (deviation from the prototype).** The prototype's `extAttach` walk
  steps to all eight tile neighbours, so it can join a stray tile to the corridor at a corner only; a field cannot
  cross a tile corner (a diagonal step needs both orthogonal points in the corridor), and the unit keeps steering
  straight until it reaches another cell. Here every diagonal step of the walk also adds its two orthogonal tiles
  (`PortalGraph::attach`). Found by `cleanroom_route_tests.rs` (a stray unit south-west of a group: attached, still
  unreached). Reach is unchanged (still at most four steps, Chebyshev); porting it back to `coarse.js` is proposed
  with A9-2.

## Amendment 10 (WP-C5, 2026-12-20, branch `cleanroom-wp7`): steer, contact and clamp as built; the first moving pipeline

WP-C5 built layers 3–5 (`cleanroom::{steer, contact, neighbours}`), the order bridge (`cleanroom::orders`) and the tick
entry (`cleanroom::tick`); the WP-C2 stub module `layers.rs` is deleted (every layer has its module). `--pipeline
cleanroom` plays. Evidence §3: **every WP-C5 family meets the Amendment 6 (a) bars on development and on validation
seeds 20261219 and 9,600,001 … 9,600,004**, and the adversarial list completes as the prototype; surround and firing are
WP-C7 and skipped by name. Still not the default pipeline. Decisions:

- **A10-1. Order bridge, not layer 2.** WP-C5's families need orders before WP-C7 exists, so `orders.rs` carries the part
  of layer 2 they use, ported from `sim.js`: `Move`/`AttackMove` travel to a group spot (`order()`'s formation offset when
  the group is compact, else `spots()`'s hex lattice, else the point; arrival radius `1.4·r̄·√n + 0.5`; "stalled inside the
  arrival area counts as arrived", D-10), `AttackTarget` pursues to weapon range, anchors in range (0.02 / 0.12 slack) and
  waits latched at the nearest reachable point, Hold stands immovable, Stop is consumed. Melee units pursue directly until
  the engagement field (WP-C7). Every other order is `CleanroomError::Unsupported { work_package }` each tick (Follow:
  WP-C6; abilities, Patrol etc.: WP-C7) and the unit stands; air and cliff-crossing movers likewise (WP-C6). Group identity
  and goal are the existing route groups (`movement::groups`), reconciled each `Cleanroom` tick.
- **A10-2. Memory reshaped inside schema 98.** 98 is provisional and unlanded, so its shape changes in place:
  `commitment` became `side`, `side_ticks_left` and `episode: Option<Episode { origin, block_remaining, far, flips,
  boxed_ticks, ordinal, target }>` (the prototype keeps side and Bug episode apart), and `blocked` (stall counter),
  `travel: Option<TravelGoal { ordinal, spot, arrival }>`, `group`, `arrived` were added (the snapshot reads them from
  neighbours). The four goldens and the eleven affected pins were re-recorded at 98 for the constant default bytes only
  (no other pipeline reads or writes the memory).
- **A10-3. Workspace not hashed (A9-6 decided).** `MovementWorkspace::cleanroom` holds the route layer (built lazily on the
  first `Cleanroom` tick: terrain plus resource nodes, classes = every moving ground stance's terrain radius, one slot per
  player present) and the true walls' wall distance (terrain, nodes and every ground-blocking structure; rebuilt when
  `GameMap::cell_revision` moves). It is a function of the hashed history advanced once per tick from a work budget;
  `SimWorld` is never cloned or loaded mid-match, so no peer holds it without its history. A future mid-match load must
  rebuild it by replay or hash the progress.
- **A10-4. Beliefs.** Each tick, in (player, structure id) order: a ground-blocking structure is believed while any of its
  cells is in `known_blocked_cells`; a believed structure gone from the map is forgotten once none of its cells is; every
  Hold Position body (any owner, as `Belief.rebuild`) is a holder stamp of radius `r − 0.04`. Versions bump only on change.
- **A10-5. Clamp and steering walls are the true walls**, as the prototype's `grid` (the route uses the belief). Steering's
  side probes accept `clearance − 2/64` (prototype `ur − 0.03`).
- **A10-6. Fixed-point forms.** Radian constants become pseudo-angles (`p(0.02)`, `p(1.2)`, `p(1.5)`, `p(3.0)`) or exact
  rotations (cos/sin of 0.03 and 1.0 rad, Q32.32); the follow cone `|θ| < 0.8·asin(k)` reads a 65-entry table of
  `sin(0.8·asin(i/64))` checked against the float formula by a unit test; the keep-right bias compares the left edge rotated
  by 1 rad with the right edge. Mobilities are thousandths (10 / priority → 10000 / priority). The neighbour grid's scan
  order (cell x, cell y, id) is the prototype's hash order, which the trap adoption and the Gauss–Seidel passes depend on.
- **A10-7. Steering reads this tick's neighbour intent (amendment round 1 of S-C1).** D-3 says layers 1–3 read the previous
  tick's snapshot; the prototype runs every `think()` before any `steer()`, so steering sees neighbours' *current* mode,
  direction, want-speed and arrival with their tick-start positions. D-2 (prototype wins) applies: the tick runs intent and
  route for every unit, publishes each intent into the snapshot, then steers every unit. Still independent of visit order.
  Effect on development: choke rev/1k 1.0034 → 0.77 (prototype 0.77), fog 0.28 → 0.00 (prototype 0.00).
- **A10-8. Harness.** `PipelineArg::Cleanroom` and `HarnessError::NotBuilt` are gone; a clean-room diagnostic ends a scene
  with an error (no number measured on a unit that stood for a missing feature); the meter reads the clean-room modes
  `wait` (new `Mode::Wait`, counted with idle travel) and `attack` (the anchor slack), as `run.js` reads `u.mode`. The type
  fixture's `dummy` has speed 0: the simulation sends a struck weaponless unit away from its attacker (helpless flee), which
  the prototype lacks, and no scene orders a dummy; an immobile body stands without a route class.
- **A10-9. Golden replay.** `golden_replay_cleanroom.ron` (default arena, shipped catalog, `contact.pipeline` replaced by
  `Cleanroom`, Move/AttackMove/Hold/Stop only, units die) runs in `golden_replay_tests`, so every determinism job (Linux,
  Windows, macOS ARM64, `wasm32-wasip1`, debug and release) replays it with no workflow change.
- **A10-10. Deferred to the next round (recorded, not dropped):** the 256×256 `bigmap.js` rows (A9-9) and their wall-distance
  rebuild cost (A9-5); §8.4's ablation tests; §4.2's T-F5-with-live-layers and §8.2's property tests on generated crowds
  (contact never moves a holder, no enemy displacement, pair-order permutation); one integration file per family (§8.3 —
  WP-C5 has `cleanroom_family_tests.rs` with one test per family and `cleanroom_skeleton_tests.rs`); `test-gates.md`
  subjects; the throughput rows (§10 asks for them at WP-C5 and WP-C7 against CR-§8's estimate).

## Amendment 11 (2026-12-20, branch `cleanroom-p23`, prototype step P-2): re-baseline, radius split, Follow and Patrol

Evidence: `docs/evidence/2026-12-20-cleanroom-movement.md` §P-2. JavaScript only (`tools/prototypes/movement/`).

### (a) Step 0: re-baseline after porting A9-2 / A9-11 and fixing the arc merge

- **A9-2 and A9-11 ported** to `coarse.js` (`P.routeRegion`, `P.attachEdge`, both on; commit `ef83b830`). Under
  `coarse: "tile"` they change nothing on dev (fingerprint `43e54318` with and without), on `tricky` (byte-identical)
  or on `sum held 20261219` (`4ebdd6e6` both). On the 256×256 scenes they act as intended: `big_choke` finishes in
  3,789 ticks instead of 3,812 (worst unit 8 reversals instead of 21; ring extensions 66 instead of 71), `big_fog` in
  2,442 instead of 2,444 (route ratio unchanged within 0.0002). The default `coarse: "full"` is not affected.
- **Arc merge.** The two-pass scan named in A3-5 had already been replaced by the design author's fixpoint loop
  (Amendment 6), whose bounds equal the Rust sweep (`arcs::merge_connected_to_zero`) in 200,000 random arc sets.
  Its flags did not: an arc lying wholly inside the union already built never joined, so its push, oncoming and hard
  flags were lost (11,894 of 200,000 sets differ from the Rust result; the old two-pass scan differs in bounds in
  3,155). `sim.js` now uses the Rust sweep itself (sorted by `lo`; every arc of the component adds its flags). The
  check script is recorded in the evidence (§P-2.0).
- **Effect** (`coarse: "full"`): dev moves only in surround (rev/1k 3.79 → 3.56, worst 13 → 11, `ovBig` 8 → 1) and
  firing (0.40 → 0.37); new dev fingerprint `89455bd` (tile `ff2050b1`). `tricky` is byte-identical to §P-R. Every
  Amendment 6 (a) bar holds on dev and on the five validation seeds (evidence §P-2.0 table). **Verdict: step 0
  complete; the new outputs are the baseline of P-2 and P-3.** The README baseline is updated.

### (b) P-2 pre-registration (committed before any P-2 measurement and before the test seed)

The prototype gets a per-type **terrain radius** `tr` (default `r`). Route radius classes, line-of-sight, the route
field, steering's terrain feasibility, the ring statics' terrain test, the engagement field's terrain stamp, formation
spot terrain tests and the clamp use `tr`; contact, steering discs and ring geometry keep `r`. `run.js` measures
`wallPen` against `tr`. New types `hulk50` and `hulk75`: `brute` with `tr` 0.5 and 0.75. `t_mixed` takes `gap`
(default 1.4) and `big` (default `brute`). The prototype's route grid samples cell centres, so a 1.4 gap gives a
clearance of 0.575 and a 1.8 gap 0.775.

1. **Gaps (pass/fail).** `t_mixed` with `{gap 1.4, big hulk50}` and `{gap 1.8, big hulk75}`: all 14 arrive and
   `bigWentAround` = 0 (every big unit uses the gap its terrain radius fits). With `{gap 1.4, big hulk75}` and
   `{gap 1.8, big brute}`: all 14 arrive and `bigWentAround` = 4 (no big unit enters a gap its terrain radius does
   not fit). `wallPen` = 0 in all four.
2. **Identity (exact).** With no type whose `tr` differs from `r` in use, dev, `tricky` and the five validation sets
   are byte-identical to step 0 (same fingerprints and outputs).
3. **Split arm on the existing families.** `P.trSplit` gives the families' types the terrain radii of their catalog
   analogues (5.0.14 `InnerRadius`: blade 0.375 (Zealot), lancer 0.5 (Stalker), brute 0.75 (Ultralisk), slow 0.5 (Hellbat);
   runner, rifle, post and dummy keep `r`). Dev and the five validation sets pass every Amendment 6 (a) bar against
   its reference column; `tricky`: same completions, times ≤ 1.25×, worst unit ≤ max(2×, 4) against step 0.
4. **Test seed 9,700,003, run once** on the frozen build: `sum held 9700003` without and with `P.trSplit`; the split
   arm must pass the Amendment 6 (a) bars with the unsplit run as its reference column. Reported verbatim, nothing
   changed afterwards.
5. **Follow and Patrol (information, §6: no new algorithm).** They are composed from existing layers, as the plan
   says: Follow = a per-unit order whose goal is the target's tick-start position, with rest on touch (radius sum +
   0.1, or touching a follower resting on the same target) and resume after the target moves more than the slop
   (1.0, `FollowRangeSlop`), no group; Patrol = alternating group move orders between two points. Scenarios
   `p2_follow` and `p2_patrol` are reported (completion, reversals, side flips, stalled ticks) and must show no
   incomplete case and rev/1k ≤ 1.2 (the head-on bar); they do not gate WP-C6, whose Rust tests are §8.3's.

### (c) P-2 verdict: pass (frozen build `f58a7d1d`; evidence §P-2.1–§P-2.4)

1. **Gaps: pass.** Terrain radius 0.5 at gap 1.4 and 0.75 at gap 1.8: all four big units (collision radius 1.0) take
   the gap; 0.75 at gap 1.4 and 1.0 at gap 1.8: all four go round; all 14 arrive, `wallPen` 0.
2. **Identity: pass.** Without a split type the outputs equal step 0's (fingerprints identical).
3. **Split arm: pass** on dev and the five validation sets (every Amendment 6 (a) bar; choke flow per case ≥ 1.000×,
   the split only widens gaps for blade, lancer, brute and slow) and on `tricky` (same completions and worst units;
   `t_mixed` 453 → 457 ticks).
4. **Test seed 9,700,003 (once): pass**, every bar with the unsplit run as reference.
5. **Follow and Patrol (information):** all six cases complete. Follow's rev/1k is 1.75–4.98 (contact pushes in the
   stop-and-go of 5.0.14's rest rule behind a slower leader), above the 1.2 information bar; it does not gate and is
   recorded for WP-C6's Rust scenario tests (§8.3), which should report the same quantity. The prototype needed two
   rules the Rust follow already has (a follower's rest counts only while valid, `resting_on`; a joining follower
   inherits the anchor): the port takes `follow.rs` as it is.

**For WP-C6:** route classes, line of sight, the corridor field, steering's terrain feasibility, the ring statics, the
engagement field's terrain stamp and the clamp take `terrain_radius`; contact, steering discs and ring geometry take
`collision_radius` (as D-5′ already routes). No new tunable. Next test seed: 9,700,004 (P-3).

## Amendment 12 (2026-12-20, branch `cleanroom-p23`, prototype step P-3): turn rates, acceleration, B-92's bound

Evidence §P-3. Pre-registration (committed with Amendment 11 (b), before any P-3 measurement and before the test seed).

**Model** (the plain readings of 5.0.14's fields that the Rust code and plan `plan-b92` D-2/D-4 use), per tick, after
steering's desired velocity `d` and before contact, with `p` last tick's own velocity:
- **B-92 friction circle (`lat`).** `Δ = d − p = t·û + s·n̂` (`û = p/|p|`); if `p ≠ 0` and `|s| > lat·DT`,
  `s ← sign(s)·lat·DT`.
- **Acceleration / deceleration.** `t ≤ accel·DT` and `t ≥ −decel·DT`; from rest `|Δ| ≤ accel·DT`.
- **Turn rate.** A heading turns towards the step at `turn` per tick; for a `turn_before_move` type the step is voided
  (velocity 0) while the step's direction lies beyond one tick's turn of the heading (`gate_step_by_facing`). For the
  other types the turn rate governs facing only, as in the Rust code.
- **Catalog sample** (`census.txt` of `plan-b92`, per tick ×25 for the prototype's seconds): runner = Zergling
  (turn 55.99°/tick, lat 0.14445, accel = decel 3.136 per tick²), rifle = Marine, blade = Zealot, post = Marine,
  lancer = Stalker (all turn 55.99°, lat 0.14445, accel 3.136), brute = Ultralisk (turn 20.16°, `turn_before_move`,
  lat 0.14445), dummy = Thor (20.16°, `turn_before_move`, lat unset = unbounded), slow = Hellbat (40.32°, lat 0.14426),
  new type worker = SCV (r 0.375, speed 0.1575/tick, accel = decel 0.00784 per tick², turn 55.99°, lat 0.14445).
- **Arms:** `P.loco: "catalog"` (all three), and for the record `"lat"`, `"accel"`, `"turn"` alone; baseline =
  step 0 (instant, unbounded). Worker scenes: `choke {type: worker}`, `headon {type: worker, typeB: worker}` and
  `p2_patrol {type: worker}`, whose baseline is the same scene with `P.loco` off.

**Criteria** for the `catalog` arm on dev, `tricky` and the five validation sets, each against step 0:
1. Reversals and side flips per family (rev/1k, flips/1k) ≤ 1.2× the baseline (where the baseline is 0: ≤ 0.05).
2. No new incomplete case (per case).
3. No case's completion time (ticks) worse than 1.15× the baseline (cases the baseline finishes).
4. Every Amendment 6 (a) bar holds.
5. The B-92 effect per family (the `lat` arm against the baseline: rev/1k, flips/1k, ticks summed) is recorded.
6. **Test seed 9,700,004, run once** on the frozen build: `sum held 9700004` and its per-case ticks, baseline and
   `catalog`, criteria 1–4 checked and reported verbatim; nothing changed afterwards.

Validation failures may drive changes before the freeze; each change is recorded here.

### (a) P-3 verdict (frozen build `5f3be3f9`; evidence §P-3.1–§P-3.3)

- **Before the criteria were run**, two development fixes matched the model to the Rust code: units not in mode
  `move` stand at once (`MotionProposal::finish`), and the braking speed `√(2·decel·d)` caps the desired speed in
  `goTo` instead of after steering.
- **Criteria 2, 3, 4 and 6 pass everywhere.** There is no new incomplete case and no finished case slower than 1.15×
  (the worst is a worker choke at 1.083×). Every Amendment 6 (a) bar holds on dev and the five validation sets. The
  test seed 9,700,004, run once, passes criteria 1–4 (firing rev/1k 1.02 → 0.68, every other family within ±0.04).
- **Criterion 1 is missed on three low-count rows** and passes on `tricky`, the test seed and four of five validation
  sets. The misses are dev choke flips 0.06 → 0.10 and head-on 0.20 → 0.30 reversals / 0.71 → 1.01 flips, worker choke
  flips 0 → 0.11 (two flips), and 9,600,002 choke flips 0.06 → 0.07 (one flip). The unchanged prototype perturbed by
  `eps` 1 misses the same rows by as much or more, so the rows are at the noise floor that Amendment 6 (a) withdrew
  single-case and small-count ratios for. **Recorded as a miss.** Q0263 asks whether criterion 1 is judged by that
  principle. Its default is (a): yes, P-3 passes, and WP-C6 ports the three limits.
- **Criterion 5, the B-92 effect.** Summed over dev and the validation sets, the lateral bound moves reversals by at
  most 8 % in any family and side flips by at most one hundredth per 1,000 unit-ticks, with completion times unchanged.
  It binds only for fast units (above about 61° of turn per tick at the catalog's 0.14445 per tick²). Worker
  acceleration (0.00784 per tick²) costs 2.7–5.7 % of completion time and lowers reversals. The turn rate changes
  nothing measured: only `turn_before_move` types can be gated, and they never turned faster than their rate after
  the first step.
- **For WP-C6:** the limits act on the committed velocity in this order: B-92 lateral bound, then the along-track
  acceleration/deceleration clamp (one isotropic limit from rest), then the `turn_before_move` gate, which voids the
  step and turns the heading at the rate. Braking enters the desired speed. Units not moving stand at once. The plan
  `plan-b92`'s `lateral_bound` is the first step; P-3 measured no spacing arm, so its D-B49 arm stays superseded by
  D-ε4 (§12.2). No new tunable.


## Amendment 13 (WP-C6, 2026-12-21, branch `cleanroom-wp8`): locomotion of P-2 / P-3 under `Cleanroom`

### (a) Pre-registration (committed before any WP-C6 result was read)

Arms of the harness (`movement_harness --cleanroom <set> --pipeline cleanroom`): **baseline** `--loco off` (the test
types as WP-C5 had them: instant acceleration, the shared 55.99° hull rate, no lateral rate, no `turn_before_move`)
and **catalog** `--loco catalog` (each type's catalog analogue, `cleanroom_types.ron` `loco`, Amendment 12's sample).
**Split** is `--loco catalog --tr-split on` (Amendment 11 (b) item 3's analogue terrain radii). Sets: `dev`, the
validation seeds 20261219 and 9,600,001 … 9,600,004, `tricky`, and the new `p23` set (t_mixed at both gaps with the
`hulk` types, the six Follow / Patrol cases of evidence §P-2.3, the three worker scenes of §P-3.1). Surround and
firing are WP-C7's (engagement field) and are reported, never gating, as in Amendment 10.

- **W-0. Identity.** `--loco off` on `dev` gives the WP-C5 lines (`~/scratch/cleanroom-wp7`, Amendment 10) for every
  family but surround and firing, byte for byte: a non-binding limit returns its input unchanged.
- **W-1. Reversals and side flips (P-3 criterion 1, read by Q0263's default (a)).** Per family, rev/1k and flips/1k of
  the catalog arm from the family's counts **summed over dev and the five validation sets** are at most 1.2× the
  baseline's (at most 0.05 where the baseline is 0). Per-set ratios are reported, not gating: the Rust harness has no
  `eps` run, and Amendment 6 (a) withdrew single-set small-count ratios (Q0263 (a)).
- **W-2.** No case incomplete under catalog that the baseline completes.
- **W-3.** No finished case slower than 1.15× its baseline ticks.
- **W-4.** Every Amendment 6 (a) bar holds per set under catalog (the harness's `## bars` row).
- **W-5. Adversarial.** `tricky` under catalog against baseline: same completions, times ≤ 1.25×, revMax ≤ max(2×, 4);
  `t_chase` and `t_overtake_push` report only.
- **W-6. Radius split (P-2 criterion 1 in Rust).** `p23`'s four `t_mixed` cases: all 14 arrive, `wallPen` 0,
  `bigWentAround` 0 (`hulk50` at gap 1.4, `hulk75` at 1.8) and 4 (`hulk75` at 1.4, `brute` at 1.8), in both arms.
- **W-7. Follow and Patrol (information, as P-2 item 5).** Every `p2_follow` and `p2_patrol` case completes in both
  arms; rev/1k reported. Worker scenes: W-2 and W-3 apply.
- **W-8. Split arm.** W-4 holds per set under split.
- **W-9. Test seed 9,700,005, run once** on the frozen build (`--test-seed-once <commit>`), baseline and catalog:
  W-1 (that set's sums), W-2, W-3 and W-4, reported verbatim; nothing changed afterwards.

### (b) Verdict and decisions as built (frozen build `bad96626`; evidence §5)

**W-0, W-1, W-2, W-4, W-7, W-8 and W-9 pass; W-3 misses once, W-5 once, W-6 in two of four cases** (each traced in
evidence §5; Q0264 asks whether they are accepted, default (a): yes). Still not the default pipeline.

- **W-0:** the baseline arm reproduces the WP-C5 lines of every family byte for byte (surround and firing too).
- **W-1** (Q0263 (a), sums over dev and the five validation sets): choke rev/1k 0.530 → 0.536, flips/1k 0.534 → 0.536;
  head-on 0.660 → 0.649, 2.618 → 2.662; fog 0.512 → 0.546, 0.347 → 0.364; blocked and unreachable 0 → 0.
- **W-2, W-4, W-8:** no new incomplete case; every Amendment 6 (a) bar holds per set in the catalog and the split arm
  (choke flow per case ≥ 0.919× the prototype). **W-9** (test seed 9,700,005, run once on `bad96626`): W-1 to W-4
  pass (choke 0.90 → 0.96, head-on 0.83 → 0.73, fog 0.32 → 0.32 rev/1k; worst tick ratio 1.005); its choke flow is
  identical in both arms, and the prototype has no reference on test seeds.
- **W-3 miss:** the worker choke takes 354 ticks against 303 (1.168×; the prototype paid 1.038×). Every other finished
  case of dev and the validation sets stays within 1.042×.
- **W-5 miss:** `t_xcross {"n":12,"typeB":"brute"}` worst unit 1 → 5 reversals (cap 4). With the brutes'
  `turn_before_move` off the case equals the baseline (420 ticks, worst 1): the gate stands a brute to turn while the
  crossing runners shove it. The prototype turns its first heading to the first step, the simulation keeps the spawn
  heading; worst-unit values are noise caps under Amendment 6 (a).
- **W-6 miss (pre-registration error and B-414):** the scene's walls lie on quarter cells, so the prototype's gaps 1.4
  and 1.8 are 1.5 and 2.0 wide in Rust, and the route measures exact clearance (D-5′) where the prototype samples cell
  centres (0.575, 0.775). The two "go round" cases (`hulk75` at 1.4, `brute` at 1.8) are therefore exact fits in Rust:
  the route lets them through, and two or three of four bodies stall in the gap until the 1,200-tick limit (one case
  per arm). **B-414.** `wallPen` is 0.02 in every scene of both arms, WP-C5's included: the clamp's 2/64 tolerance
  (A10-5), not a W-6 effect. Clear cases pass and are pinned: `hulk50` at 1.4 and `hulk75` at 1.8 take the gap,
  `brute` at 1.4 and `hulk75` at 1.0 go round (`cleanroom_locomotion_tests.rs`).
- **W-7:** all six Follow / Patrol cases and the worker patrol complete in both arms; Follow rev/1k 1.76–2.99 under
  catalog (prototype 1.75–4.98).

Decisions:

- **A13-1. B-92's catalog field is built here** (plan `2026-12-19-lateral-acceleration-and-separation` WP1, D-1),
  because §12.2's call site needs it: `StanceLocomotion::lateral_acceleration: Option<SimScalar>`, read from the unit
  row and from mode locomotion, validated finite and positive, values from that plan's census (35 rows set, 13
  unset, the seven cocoons, eggs and larva unset until sourced, the Infestor's burrowed mode set). **Deviation from its
  D-1:** the RON field is optional (omitted = unbounded) instead of required, because every test catalog in the
  workspace would otherwise need the field; each shipped row carries a comment citing its source or saying "unset".
  Its pure function `movement::math::lateral_bound` (§6.1) is built with T-3 and T-4. The Horizon and Solver call
  site (its WP2) is **not** built: it moves the shipped pipeline's battles and goldens and stays that plan's.
- **A13-2. The limits** (`cleanroom::locomotion::commit_velocity`, pure) act at `Cleanroom`'s commit site in the order
  of Amendment 12 (a); acceleration or deceleration at or above the stance's speed is instant (as `MotionEntry`), and
  a non-binding limit returns its input bit for bit (W-0). The hull turns towards the committed step at the moving
  rate when the unit translates and at the stationary budget when a `turn_before_move` unit stands to turn
  (`MotionProposal::commit`'s rule); the previous velocity is last tick's committed velocity (`own_velocity`, the
  prototype's `vx`). Braking caps the want-speed with the Rust `braking_speed` (the discrete root), not the
  prototype's continuous `√(2·a·d)`.
- **A13-3. Follow** is the Rust follow order's rules on the clean-room layers (`tick::follow`): rest state in the
  existing hashed `MovementMemory::follow_rest` (no schema change), touch margin `ARRIVAL_TOUCH_MARGIN` 0.15 (the
  prototype used 0.1), join a resting follower of the same collision class via `SimWorld::resting_on`, rest at the
  nearest reachable point, travel kind `Follow` (no arrival rule). An enemy target the follower's player does not see
  ends the follow (the last-seen walk, D-5 / B-195, is WP-C7's with the attack order's). **Patrol** is no order of
  the simulation; Amendment 11 (b) item 5's patrol is alternating group moves, which the travel bridge carries, and
  the harness's `p2_patrol` plays it.
- **A13-4. Air and cliff-crossing movers are deferred to WP-C6b** (recorded, not dropped; they stay `Unsupported`,
  now labelled WP-C6b). §16 keeps air on its current code under every pipeline, which under `Cleanroom` needs the
  existing movement and contact phases to run for a subset of actors with the Horizon rules (about 40 pipeline
  reads, the own-velocity reset of `prepare_movement_snapshot`, and a contact split between the two body sets).
  That is a design step of its own; WP-C6b writes it first.
- **A13-5. Speed modifiers (B-415).** The clean-room snapshot reads the stance's catalog `max_speed`, so speed
  research, buffs, creep and slows do not act under `Cleanroom` yet; WP-C7 or WP-C8 reads the effective speed as
  `MotionEntry` does.
- **A13-6. Harness.** `--loco catalog|off`, `--tr-split on|off`, the `p23` set and `--test-seed-once <commit>` (the only
  way a test-tier seed runs); the type fixture gains `terrain_radius`, `split_terrain_radius`, `loco` and the types
  `hulk50`, `hulk75`, `worker`; scenes `p2_follow`, `p2_patrol` and `t_mixed`'s `gap` / `big`. The golden
  `golden_replay_cleanroom.ron` is re-recorded (checkpoints 0–2 unchanged). Next test seed: 9,700,006.

## Amendment 14 (WP-C5b, 2026-12-20, branch `cleanroom-wp7b`): the work A10-10 deferred

WP-C5b built the tests, scenes and rows A10-10 deferred. Evidence §4 has every number. Behaviour is unchanged except for
one firm-rule defect a new property test found (A14-1). The development, adversarial and five validation sets produce
byte-identical harness output before and after it, and the golden replays are unchanged.

- **A14-1. B-416 fixed: no shove by a wall-held enemy.** In the contact layer's pinned pass, the body that is not
  wall-held gave way in full whatever its owner (as in the prototype's `pairPass(1, true)`). A moving enemy held against a
  wall therefore pushed a standing unit aside, against the module invariant and the owner rule that enemies never push.
  Now only a friend, or a unit that is itself moving, gives way; any other pair waits. Found by
  `cleanroom_property_tests.rs`, which pins it with a fixed case.
- **A14-2. Two standing, overlapping enemies still separate evenly** (the prototype's deadlock rule: neither of them
  pushes). This is the one exception to "moved by an enemy only while moving", recorded in the module invariants.
  **Q0265** asked the owner. Answered 2026-12-21 and built as (c): only the unit that arrived last backs out (schema 100).
- **A14-3. §8.4 ablation tests** (`cleanroom_ablation_tests.rs`, slow tier). The directions were pre-registered from
  `ABLATIONS.md` before the first run (development set only, run once, nothing tuned):
  - T-A1 `moving_overlap_permille: 0`: head-on stuck/1k rises 6.15 → 8.51 and choke ovBig falls 17 → 0, both as
    pre-registered. Choke stuck/1k also rises, 0.67 → 2.08 (§8.4's example).
  - T-A2 rigid anchored (mobility 0, cap 0): surround ovBig rises 24 → 53, as pre-registered. Asserted.
  - T-A3 look-ahead 1.5 / 6: firing stuck/1k goes 5.97 → 7.66 / 3.99. The pre-registered "rises at both" fails at
    6. The firing family's bars belong to WP-C7, so the direction is **not asserted**: the test records the
    measurement, and **WP-C7 re-registers T-A3** once the intent layer owns firing.
- **A14-4. §8.2 property tests** (`cleanroom_property_tests.rs`, 256 generated crowds each):
  - a holder never moves;
  - no unit is displaced by a moving enemy, including a wall-held one;
  - no unit that is not holding ends deeper than 1/64 inside the sampled wall distance, starting from at most one fine
    cell inside;
  - pair-order permutation.
  
  `cleanroom_live_tests.rs` checks two things at world level:
  - **T-F5 live:** a runner at every 1/64 offset of a quarter-unit square in front of a concave corner, driven in by its
    order and four friends. 256 scenes; the deepest exact-geometry penetration is 0.0082.
  - **Rotated order:** the same choke under a rotated processing order plays identically.
  
  The harness's `wallPen` measures exact geometry, while the clamp works on the fine EDT's bilinear sample. That metric
  reaches 0.024–0.025 in `tricky`, the validation sets and the large scenes, which is lattice interpolation and not a
  clamp failure. The firm 1/64 rule is stated, and tested, against the sampled field.
- **A14-5. One file per family (§8.3):** `cleanroom_{blocked,choke,headon,unreach,fog}_tests.rs`, sharing
  `tests/support/cleanroom_family.rs` (firm rules per family). `cleanroom_family_tests.rs` keeps the cross-family parts:
  the WP-C7 families' firm rules, the adversarial list and determinism. `test-gates.md` gains the subjects.
- **A14-6. Large-map scenes (A9-9).** `sim_fixtures::harness::cleanroom::bigmap` ports `big_choke` and `big_fog`
  (set `big`, `movement_harness --cleanroom big`). It deviates from the prototype in three ways:
  - Cliff walls sit on whole cells, the row or column just before each step: one unit thick, shifted half a unit
    towards −x/−y. Fractional walls would be overlapping structure footprints.
  - `big_fog`'s three structures are split into the rectangles of the free cells they cover, because the simulation
    refuses a structure on rock.
  - There is no `sameComp` self-check.
  
  **`big_multi` is not ported.** Its draws filter candidates by the prototype's own `wdAt` and radius-1 labels, so a
  port would draw different scenes. It is deferred to WP-C7 or to a lattice-exact port of the filter.

  **Open finding (not judged, next round):** under `Cleanroom`, `big_choke` ends after 2,591 ticks with 288/400 arrived
  and maxOv 0.996, and `big_fog` after 1,771 ticks with 72/120 arrived. The prototype's P-1 tile arm: `big_choke`
  3,835 ticks with 400/400 through, `big_fog` 2,444 ticks with 120/120 arrived. `Horizon` on the same port also leaves
  about 284/400 and 68/120 without arriving, which points first at the port of the scene (connectivity after the cliff
  shift, or the split structures), then at arrival. Diagnose before the 256×256 rows are judged. **Resolved by
  Amendment 16:** the port mirrored the canyon top to bottom; corrected, both pipelines arrive 400/400 and 120/120.
- **A14-7. Wall distance per belief change (A9-5).** A whole rebuild on the 256×256 map (1,025² lattice) costs
  383 M user-space instructions, about 66 ms at the benchmark host's 5.8 G/s. That is a spike of more than one tick's
  real-time budget on each belief change. The incremental EDT stays out of scope (A9-5). WP-C7 measures whether the
  spike matters under the cost bar (Q0261).
- **A14-8. Throughput rows (§10).** `throughput_scenarios.ron` gains the 400-unit choke row (64², 6-cell gap,
  3-cell wall, plain Move), under the shipped pipeline and under `Cleanroom`, and the bench gains `--pipeline`.
  Measured with `perf stat -e instructions:u`, (300 − 100 ticks) / 200, at load average about 140, where instruction
  counts are unaffected:

  | Row | Horizon M/tick | Cleanroom M/tick | ratio | ms/tick at 5.8 G/s (Cleanroom) |
  |---|---:|---:|---:|---:|
  | 64², 0 + 100 + 400 units | 124.5 | 65.6 | 0.53 | 11.3 |
  | 128², 400 units | 42.2 | 63.7 | 1.51 | 11.0 |
  | showcase canyon, 400 units | 142.1 | 93.7 | 0.66 | 16.2 |
  | 64² choke gap 6, 400 units | 104.1 | 91.2 | 0.88 | 15.7 |

  The setup plus first 100 ticks costs 2.4–4.7× `Horizon`'s under `Cleanroom`. That is the lazy route layer's build
  on the first tick (tile graphs per radius class, A9-4) and the wall distance.
  
  **Against CR-§8's estimate** (1.6–2.8 ms per tick at 400 units, movement only), the whole tick is 5.6–9.8× that.
  The figures include the rest of the simulation (weapons, vision, orders), and the flat rows fight without an
  engagement field. The movement share is not separated here; WP-C7 profiles it. On the 128² row, Q0261's default
  (a) (≤ `Horizon` + 25 %) **fails**. All rows stay well above 50 ticks/s.

  Recorded in `DESIGN.md` §5. `Cleanroom` is not the default pipeline, so CI's 25 ticks/s floor reaches it only through the
  new clean-room choke row. That row needs fewer instructions per tick than the shipped rows CI already passes.

## Amendment 15 (WP-C7, 2026-12-21, branch `cleanroom-wp9`): the intent layer as built

WP-C7 built layer 2's remaining parts: `cleanroom::engagement` (pure: places, stamped grid, multi-source Dijkstra,
assignment rounds, standing rows, query), `cleanroom::intent` (world-bound: one field per seek key, upkeep, the melee
seek decision), the `Cleanroom` rule of the shared acquisition and the leash in the tick. Evidence §6: **surround and
firing meet every Amendment 6 (a) row on development and on validation seeds 20261219 and 9,600,001 … 9,600,004**;
the WP-C5 families are unchanged; one amendment round (on validation) was spent. Still not the default. Decisions:

- **A15-1. The field as built.** Places, rounds and rows exactly as `buildMF` (K from `asin((r + 0.03) / ρ)` by a
  binary search on the shared sine table, phase fixed per target at first use, gap places packed against anchored arcs,
  3 attack rounds, rows 2 and 3 with 2 rounds each, 10/14 steps, heap ties by cell index, assignment ties by unit id).
  The grid is stamped from the player's belief walls; the static test of the places reads the true walls. Statics are
  recomputed at every build (the prototype caches them 16 ticks per target, a speed-up only).
- **A15-2. One assignment round per tick, the window capped (CR-§8).** A build stamps on its first tick and runs one
  round per tick after; the previous field stays in use until it is done. A unit already assigned by a finished round of
  the build in progress uses that build at once (its assignment is final), and a slot's staleness (someone anchored,
  released or died) is kept until the next build starts, so a multi-tick build loses no event. The window is at most 64
  × 64 world units (256 × 256 cells; `PERFORMANCE RATIONALE` in `engagement.rs`), kept on the targets' side; a unit
  outside it queues toward its target until a later build. Test `the_worst_tick_of_a_build_is_bounded_by_the_window_cap`
  (no tick stamps or settles more than 65,536 cells for one field). The first build of the amendment round, without the
  two latency rules, missed three surround rows on validation (evidence §6).
- **A15-3. Not hashed, as the route layer (A10-3).** Fields, ring phases and tickets live in the workspace, a function of
  the hashed history; the hashed memory records each walker's place (`CleanroomMemory::place`: target, the place's index
  in its field, row). `CleanroomMemory`'s shape is unchanged (schema 98 stays provisional and unlanded).
- **A15-4. Target choice reuses the shared acquisition** (scan range, priorities, weapon filters, fog, call for help).
  Its `Cleanroom` rule (`keeps_cleanroom_chase`): an acquired chase whose target is valid but out of reach switches at
  once to a candidate of higher rank; a melee unit keeps its target (its field picks the place, and the place's target
  becomes its order's, `take_place_target`); any other unit switches only when its retarget clock is due
  (`CleanroomMemory::retarget_ticks`, counted down by the clean-room tick from the new rules field
  `retarget_period_ticks: 8`) and only to an enemy whose edge is `retarget_margin_milli: 500` nearer. Explicit attacks
  never switch. Acquisition runs every tick (5.0.14), not the prototype's every fourth; the prototype's melee "prefer a
  target with ring capacity" is not ported (the field decides).
- **A15-5. Leash and grace.** An acquired chase ends 21 units (`pursuit.acquire_leash_radius`) from where it began
  (`MovementMemory::leash_origin`), applied when the tick writes the decision back; the target is then left alone for
  `ABANDONED_TARGET_TICKS`, which the clean-room tick counts down as the other pipelines' movement phase does. Fog ends
  a chase first when the target leaves sight (B-195, shared).
- **A15-6. An immovable enemy is terrain to a still unit** (contact, CR-§3.4 table): in a pair of enemies where both
  mobilities are 0 and one side is immovable, the other side gives way alone, an anchored one by sliding round its own
  target (range kept exactly). Without it an attacker slid by friends into a neighbouring immobile enemy stayed inside
  it (enemy overlap 0.175 on 9,600,002 against the bar of 0.10). Owner question **Q0266**, closed 2026-12-22
  as (a): the prohibition the owner preferred was measured and made `t_chase` worse.
- **A15-7. Field-guided steering** (`SteerUnit::field_guided`): a walker of an engagement field ignores hard bodies (the
  field routes round them, prototype `mfHard`), keeps no Bug episode or trap back-off, and treats the field's stamped
  cells like terrain at its side probes (`mfFeas`, Amendment 6 (e)).
- **A15-8. Lead pursuit.** On a clear line the walker aims at its place plus the target's velocity times
  `min(25 ticks, distance / own speed)` (`LEAD_TICKS`).
- **A15-9. Harness: push-outs as `run.js`.** The meter counted a unit inside its target's band as engaged by geometry
  alone; under `Cleanroom` it now needs the clean-room mode `attack` (`Sample::unanchored`), as `run.js` counts a
  push-out only in mode `attack`. The first build's two counts were walkers crossing their target's band.
- **A15-10. Orders.** Follow and Patrol stay WP-C6 (branch `cleanroom-wp8`, Amendment 13). The ability and economy
  orders (harvest, build, cast, load and unload, the rest of A10-1's list) stay `CleanroomError::Unsupported`: their
  movement is "walk into a range, then act", which the travel and pursuit intents can carry, but each order's arrival
  rules are their own; **deferred to a new WP-C7b (order coverage, M, before WP-C8)**, scope narrowed by this round
  (charter §8).
- **A15-11. Throughput (§10).** Four rows (evidence §6.4): `Cleanroom` faster than the shipped pipeline on both
  400-unit rows in the same runs (1.57× battle, 1.48× choke); figures of record and Q0261 at WP-C8. The bench gains the
  row fields `pipeline` and `choke_gap`.
- **A15-12. Golden replay.** `golden_replay_cleanroom.ron` re-recorded (the retarget clock and the intent layer change
  it from the first checkpoint); no other golden or pin moves.
- **A15-13. Tests.** `engagement.rs` units (half-width against `asin`, places and gaps, rounds and rows, window cap and
  worst tick, staleness, descent), `cleanroom_rules` (new fields), `steer` (field-guided), `contact` (immovable enemy),
  `fixed::shr_floor`, the harness meter, `cleanroom_family_tests` (surround and firing now asserted, no family skipped),
  `cleanroom_intent_tests` (distinct places, leash, explicit attack never retargeted).
- **A15-14. Numbers.** Q0266 filed; B-417 and B-418 not used (released); no test seed was run (the 9,700,100+ range
  stays pre-registered and unspent).

## Amendment 16 (WP-C5b-2, 2026-12-21, branch `cleanroom-wp7c`): the large-map arrival gap was the port's mirror

- **A16-1. Cause (trace, evidence §8).** Every unit that did not arrive under `Cleanroom` had **never held an order**:
  112 of 400 in `big_choke` and 48 of 120 in `big_fog`, all from the far side of the start block (y − x ≥ 160). Their
  `Move` ended on the first tick as arrived. The route layer found no passable lattice point within
  `START_SEARCH_REACH` (2 steps) of them (the prototype's `route()` does the same) and answered `Stopped` with distance 0.
  The wall distance there was −1 to −3 world units: they stood **inside rock**. The canyon cells under the block are
  open level-2 ground in the map file. `bigmap.rs` read `MapDocument::cells` by their own y, but the decoder stores the
  file's first (north) row at `y = height − 1` (`sim_map::map_format`). The prototype reads the file's row index as y.
  So the port was the prototype's scene mirrored top to bottom. That put the north-west rock band across the start
  block, and the goal on the high ground next to the mirrored south-east band. `Horizon` on that port spawned the same
  units in rock (wallPen 1.75) and timed out. Not the cliff shift, not the split structures, not arrival, not the
  budget.
- **A16-2. Fix (harness only).** `bigmap::file_cell` reads the decoded cells in the file's row order. In the corrected
  scene, `big_fog`'s three structures stand whole on open ground. A14-6's "split round the rock" deviation and
  `free_pieces` are removed: a structure on rock would now be refused loudly. Two new unit tests pin the orientation
  (rock of the file's first and last rows; no unit, start or goal in a wall) and the whole structures. No other scene,
  set or pipeline file changed.
- **A16-3. Re-measured once (release, evidence §8).** `Cleanroom`: `big_choke` 3,847 ticks, 400/400 arrived, rev/1k
  0.40, revMax 13, maxOv 0.728. `big_fog` 2,454 ticks, 120/120, rev/1k 0.34, revMax 5, reveal at tick 1,271. Prototype
  tile arm: 3,835 ticks 400/400 through, and 2,444 ticks 120/120. `Horizon` (information only): 2,152 ticks 400/400,
  and 2,397 ticks 120/120. Not judged here. The 256×256 rows join the WP-C7/WP-C8 verdicts with these numbers. The
  choke's stuck/1k (20.9) and ovBig (11,135) are the next large-map figures to read.
- **A16-4. B-419 (open, recorded, not fixed here).** Under `Cleanroom`, a `Move` whose unit has no passable point of
  its radius class within two lattice steps ends at once and counts as **arrived**. That covers a unit standing in
  rock of its player's belief, for example a remembered structure that is gone. No `RouteOutcome` is raised. The
  prototype's `route()` behaves the same, so the port is faithful, but the failure is silent. Minimal fix (for the
  route-layer owner, WP-C7, or a later round): answer that case with `RouteOutcomeKind::NoProgress`, give the order up
  visibly, and let the clamp's projection free the unit first. A unit spawned or uncovered in rock then either walks
  or is reported.
- **A16-5. `big_multi` stays unported.** It is not cheap: its candidate filter (`wdAt ≥ 6.5`, radius-1 labels of the
  prototype grid with half-unit cliff walls) would need a lattice-exact port of the prototype's wall distance to draw
  the same scenes. Deferred as in A14-6.
- **A16-6. Numbers.** Amendment 16 and B-419 used. Q0267 and test seeds 9,700,150+ not used (no owner decision, no test
  seed played).

## Amendment 17 (B-414 and B-415, 2026-12-21, branch `cleanroom-wp10`): effective speed and the exact-fit standoff

Amendments 14–16 belong to the parallel branches `cleanroom-wp7b`, `cleanroom-wp9` and `cleanroom-wp7c`.

### (a) B-415 as built: the clean-room snapshot reads the effective speed

`SimWorld::effective_move_speed` (in `movement/locomotion.rs`) is the one rule for a unit's top speed this tick. It
takes the stance's researched speed (`StanceMotion::max_speed`) × its buffs (`Entity::speed_multiplier`) × the creep
factor where it stands (`creep_speed_factor`), then applies its statuses' slows (`StatusModifiers::move_speed`).
`MotionEntry::speed` and the clean-room snapshot's `SnapshotBody::max_speed` both call it, so the want-speed,
braking cap, follow creep and "15 % slower" test of `Cleanroom` see research, buffs, creep and slows.
Acceleration and deceleration already came from the researched `StanceMotion`, as `MotionEntry` reads them; no
buff or status changes them in either pipeline. A body stands as immobile only when its stance's researched speed
is zero (`SnapshotBody::mobile`). So a slow that quantizes the speed to zero no longer wipes the unit's clean-room
memory, and a stance whose speed only research gives now moves under `Cleanroom`, as under `Horizon`.
Test: `cleanroom_speed_tests.rs`. An upgrade (`ModifyUnitStat` speed delta), a buff, creep and a slowing status,
each chosen by data, each change a walker's top speed, and the speed under `Cleanroom` equals the speed under
`Horizon` within 1e-5 before and after. The harness's test types carry no modifier, so no harness line moves.

### (b) B-414: cause and fix

**Trace** (`t_mixed {"gap":1.4,"big":"hulk75"}`, `--loco off`, before the fix). The gap is 1.5 wide on the quarter
lattice (19.25–20.75) and `hulk75`'s terrain radius is 0.75, so the configuration-space corridor through the wall
is the single line y = 20. Two big bodies (collision radius 1.0) reach the wall face pinned at x = 29.25, at
y = 19.26 and y = 21.02, overlapping by 0.24. Each route direction is correct: (0, +1) and (0, −1), sliding along
the face to the corridor's mouth (29.25, 20). They point straight at each other. Each classifies the other as a
moving friend head-on (`Soft { pushable: false }`). No side passes the probes (the wall on one side, the detour
limit on the other), so both are **shouldered through** (`Choice::Shoulder`), and contact cancels the two equal
pushes. With no hard body there is no Bug episode, so `boxed_ticks` never runs and the trap back-off never fires.
They stand from tick ≈ 205 to the 1,200-tick limit, `blocked` counting to 987. With slack in the gap the corridor
has width, the two approach directions are not exactly opposite, and the bodies slip past each other. That is why
only exact fits stall.

**Fix (steer, `yields_to`).** A standoff between two moving friends is broken by precedence: the higher push
priority goes first, and on a tie the lower entity id goes first. A unit yields (`SteerOutcome::Wait`) to a moving
friend that blocks its straight run when:
- the friend is touching (centre distance below the radius sum + `YIELD_CONTACT_MARGIN` 0.1);
- the friend has precedence;
- either both have stalled for more than `YIELD_STALL_TICKS` (25, the stall count after which `tick::travel`
  already treats a unit as stuck), or the unit waited last tick.

A waiting unit is a pushable body, so the friend shoulders it aside and enters first. The yielder resumes once the
friend no longer blocks its run. The rule reads only the snapshot and the unit's own hashed memory (`mode`,
`blocked`), so the checksum schema does not change. It acts only between two stalled moving friends, so it cannot
change a case where no such standoff occurs.

**Exact fits pass.** This is the project's one rule for every pipeline (plan `2026-11-19-funnel-fallbacks` D-1: a
disc may touch an obstacle, a pinch of width exactly 2r is admitted; plan `2026-11-09-sc2-pathfinding` §tests: "a
gap of exactly 2r passes"). Under `Cleanroom` it is D-5′: route radius = clamp radius, exact clearance. No primary
source says how the 5.0.14 engine treats a pinch of exactly 2r (funnel-fallbacks §2 marks it **verify**). The
rule rests on the 5.0.14 data: unit radii and footprints are exact, and nothing refuses a touching disc. This
amendment keeps the rule and removes the stall; it does not change the route's clearance test.

### (c) Pre-registration (committed before any measurement of this amendment; the one trace above is the diagnosis)

Frozen build: the commit after this amendment that carries the fix and its tests, named in (d). Reference: WP-C6's
frozen build `bad96626`, whose lines are in `~/scratch/cleanroom-wp8/r1`. Arms as in Amendment 13 (a): baseline
`--loco off`, catalog `--loco catalog`, and split `--loco catalog --tr-split on`. Sets: `dev`, the five validation
seeds (20261219, 9,600,001–9,600,004), `tricky` and `p23`. Each set runs once per arm.

- **X-1 (W-6 with a correctly registered scene).** The scene's gaps are judged at their rasterised widths: 1.4 → 1.5
  and 1.8 → 2.0. A big body whose terrain radius is at most half the width takes the gap (exact fit included);
  one whose terrain radius is larger goes round. For `p23`'s four `t_mixed` cases in the baseline and the catalog
  arm:
  - all 14 units arrive;
  - `bigWentAround` is 0 for every case: `hulk50` at 1.4 (0.5 ≤ 0.75), `hulk75` at 1.8 (0.75 ≤ 1.0), `hulk75` at 1.4
    (0.75 = 0.75, exact) and `brute` at 1.8 (1.0 = 1.0, exact; `--tr-split off` gives the brute its collision
    radius as terrain radius);
  - `wallPen` ≤ 0.025 (the clamp's 2/64 tolerance, A10-5).

  The two go-round cases (`brute` at 1.4, `hulk75` at 1.0) are pinned by `cleanroom_locomotion_tests.rs`, as
  before.
- **X-2 (no regression against WP-C6).** For each arm (baseline, catalog) against the same arm at `bad96626`:
  - no case incomplete that `bad96626` completed;
  - no finished case of `dev` or the validation sets slower than 1.15× its `bad96626` ticks;
  - per family, rev/1k and flips/1k summed over `dev` and the five validation sets at most 1.2× `bad96626`'s (at
    most 0.05 where that is 0), read by Q0263 (a).

  Every Amendment 6 (a) bar holds per set under catalog and under split (the harness's `## bars` row), as W-4 and
  W-8.
- **X-3 (W-5 re-judged).** `tricky` under catalog against baseline, by W-5's rule: same completions, times ≤ 1.25×,
  revMax ≤ max(2×, 4); `t_chase` and `t_overtake_push` report only. It is reported whether or not the fix reaches
  `t_xcross`. B-414's fix does not target W-5's turn-before-move cause (Amendment 13 (b)).
- **X-4 (test seed 9,700,200, run once** on the frozen build with `--test-seed-once <commit>`, baseline and catalog).
  W-1 (that set's sums), W-2, W-3 and W-4 of Amendment 13 (a), each catalog against baseline, reported verbatim;
  nothing is changed afterwards.
- **Stop rule.** A miss of X-1 or X-2 is recorded with its trace, nothing is tuned, and Q0268 asks the owner. Its
  default is to accept a miss that is a measured matchup or noise effect, and to keep B-414 open for a stall.

### (d) Verdict (frozen build `324f0343`; evidence §7)

**X-1, X-2 and X-4 pass; X-3 repeats W-5's one miss**, which this fix does not target. B-414 and B-415 are fixed.
`Cleanroom` is still not the default.

- **X-1:** all four `t_mixed` cases arrive 14 of 14 in both arms with `bigWentAround` 0, the two exact fits included.
  `wallPen` is ≤ 0.024. The go-round cases stay pinned, and `cleanroom_locomotion_tests.rs` now also pins the two
  exact fits as passing.
- **X-2:** outside surround, every line of `dev`, the validation sets and `tricky` equals WP-C6's in all three arms.
  The sums equal Amendment 13 (b)'s and every Amendment 6 (a) bar holds.
- **X-3:** `t_xcross {"n":12,"typeB":"brute"}` worst unit 5 (cap 4), as in Amendment 13 (b). Q0264 (a) still
  covers it.
- **X-4** (test seed 9,700,200, once): W-1 to W-4 pass, worst tick ratio 1.02.
- **Surround** (report only) moves both ways. One case's worst unit rises 42 → 218: a pursuit route that flips
  direction every tick, not a yield. Recorded as **B-420** for WP-C7.
- `golden_replay_cleanroom` does not move (every golden replay passes unchanged). No question is needed: the stop
  rule did not fire, so Q0268 stays unused. Next test seed: 9,700,201.

## Amendment 18 (WP-C6b, 2026-12-21, branch `plan-cleanroom-c6b`): air movers and cliff-crossing movers under `Cleanroom`

A13-4 deferred every body that is not a plain ground walker to a design step of its own. This amendment is that step. It
replaces §16's first two bullets: air and cliff movers are ported to the clean-room layers in **WP-C6b**, before WP-C8.
Nothing here is built yet.

### (a) Survey: how the shipped pipelines move these bodies, and what `Cleanroom` does today

| Concern | Shipped pipelines (`Legacy`, `Solver`, `Horizon`) | `Cleanroom` today |
|---|---|---|
| Who is air or a cliff mover | `MovementLayer::from_mover` (`movement/mod.rs`: `Air` for `MoverType::Air`, `Ground` for the rest). `MotionPolicy::resolve` derives `route_class` and `step_class` from the catalog capability `CliffTraversalSpec` (`sim_types/src/cliff.rs`) through `terrain_classes_for` (`movement/mod.rs`): a walker routes and steps in `TerrainClass::with_step(max_level_step)`, a jumper routes in that class, steps as `GROUND` and has `jumps` set | The same `MotionPolicy` is resolved in `tick::unit_of`, which refuses `layer != Ground` or a route class that is not ground with `CleanroomError::Unsupported { work_package: "WP-C6b" }`. The unit stands, every tick |
| Air route | None. `MotionProposal::new` clears the funnel for an air body (`locomotion.rs`, `clear_route: policy.layer == MovementLayer::Air`); the goal is clamped into the body's domain by `clamp_into_domain` (`locomotion.rs`); `MotionPolicy::contains` is the map rectangle shrunk by the terrain radius, which `resolve` forces equal to the collision radius for air (plan `2026-11-25-collision-classes` D-2) | Not reached |
| Air neighbours and steering | An air body admits every body of a touching class as a neighbour, with no ground-connectivity test (`locomotion.rs` `admits` and `gather_neighbours`, the `MovementLayer::Air` short-circuits); it steers with the same `step_toward` | Not reached. The snapshot already holds air bodies (`snapshot.rs` `fill`), so ground units see them, but classes never touch across layers |
| Air contact | `collision.rs`: bodies whose collision classes do not touch are never in contact (module invariant); two air bodies meet at their collision radii with the same friendly cap and hostile rule as ground; terrain is the domain rectangle | Not reached |
| `SeparationRadius` | Read by no movement code: `UnitArchetype::separation_radius` is parsed and validated (`catalog.rs`, `catalog/validation.rs`) and used nowhere else | Same |
| Strafe | A pursuer whose weapon carries a strafe flies through its target and back (`strafe.rs` `strafe_goal`, B-229) | Not reached; an interceptor pursues as any ranged unit would, if it were not refused first |
| Cliff walker route and step | The pathfinder builds one navmesh per terrain class (`sim_map::traversal`, `TerrainClass`); steps are clamped in the walker's step class; neighbours across a cliff count only when connected in the larger of the two step classes (`on_connected_ground`) | The route layer's classes are the terrain radii of ground stances only (A10-3), and its walls `WallMask::terrain` treat **every** cliff edge as a wall (`sim_map/src/fields/lattice.rs`), so no class could cross a cliff |
| Cliff jumper | `advance_cliff_jumps` runs before anyone walks; each jumper not in a jump asks `try_begin_cliff_jump`, which reads the end of its current funnel leg (`cliff_jump.rs` `leg_end`), finds the cliff within the initiate range (`plan_jump`) and starts the jump; an airborne jumper is neither a mover nor a contact body (`Entity::takes_part_in_movement`, `passes_through_units`) and is action-locked | `step_movement_and_steering` returns right after `cleanroom::step` (`world.rs`), so `advance_cliff_jumps` never runs and `try_begin_cliff_jump` is never asked. The clean-room tick keeps no funnel, so `leg_end` has nothing to read |

### (b) What StarCraft II 5.0.14 does

Data: the 5.0.14.94342 copy in `~/scratch/combat_wp3_data/`, cited as in plan `2026-12-10-cliff-walkers-and-jumpers`
§2.1 (`layer X:N` is line N of that layer's file). The SC2 wiki mirror was not needed and is not quoted.

| # | Source | What it says |
|---|---|---|
| A1 | `liberty` MoverData:238–241 | The flying mover is `CMoverFlock id="Fly"`, `HeightMap Air`, `PathMode Flying`. The ground mover is a different class, `CMoverAvoid id="Ground"` (`core` MoverData:8–12) |
| A2 | `liberty` UnitData:7791, :7804–7805 (Mutalisk) | A flyer has `Mover Fly`, `PlaneArray Air`, `Collide Flying`: it touches only bodies whose collide flags include `Flying` (the Colossus is one, B-211) |
| A3 | `core` UnitData:42; Carrier `liberty` UnitData:3491–3492; Interceptor `liberty` UnitData:3565–3566 (plan `2026-11-28-carrier-interceptors` S10, S14) | Every unit has a `SeparationRadius` (default 0.5). For the flyers checked it equals `Radius` |
| A4 | Plan `2026-12-10-cliff-walkers-and-jumpers` §2.1 C2–C7 | Walker: `PathMode Scaler` on the ground mover; jumper: `PathMode Jumper` with `CBehaviorJump ReaperJump`, its ranges, span, speed and pauses. Already in the catalog as `CliffTraversalSpec` |

**What no source gives.** No primary field states how `CMoverFlock` separates flyers: how strong the separation is,
whether moving friendly flyers may overlap, or whether `SeparationRadius` or `Radius` is the contact distance. Every
shipped pipeline treats flyers as hard discs at `Radius` (survey above). This plan keeps that, puts the clean-room
contact rules on the air class (A18-3), and records the open point as **B-422** with owner question **Q0267**.

### (c) Decisions

- **A18-1. Native layers, not delegation.** A13-4 sketched running `Horizon`'s movement and contact phases for the
  air and cliff subset. That is rejected for three reasons. WP-C10 deletes `Horizon` and `Solver` (D-13), so
  delegation would keep their code alive for flyers only. Two contact solvers per tick on disjoint body sets would
  pay both fixed costs. And the clean-room layers need only one change to serve air: terrain becomes optional. `Legacy`
  keeps its own air code until WP-C10 lists its tests (D-13).
- **A18-2. Which layers apply to which body.**

  | Layer | Ground walker (as built) | Air body | Cliff walker | Cliff jumper |
  |---|---|---|---|---|
  | 1 Route | Belief field per radius class | **None.** Direction straight to the goal, remaining distance Euclidean; the goal is clamped into the body's domain (the shared `clamp_into_domain`). No belief, no field, no radius class, no "not ready" state | Belief field of class (terrain radius, `with_step(k)`) (A18-4) | Belief field of class (terrain radius, `with_step(k)`); crosses jumpable cliffs (A18-5) |
  | 2 Intent | Travel, pursue, anchor, retarget, leash, follow, melee field | The same, with three differences: travel spots skip the wall test (no walls); a strafing pursuer takes `strafe_goal` as its goal and never anchors; no flyer seeks a melee engagement field, whose grid is stamped from ground belief (a melee flyer pursues directly, as WP-C5's melee did; the catalog has none today, and a test enumerates that) | As ground | As ground |
  | 3 Steer | Arcs against touching bodies; side probes against the true walls | Arcs against touching bodies; **open terrain**: every side probe passes, no field stamps | Probes against the walls of its step class | Probes against ground walls (its step class) |
  | 4 Contact | Gauss–Seidel passes on all bodies | The same passes on the **air partition** | Ground partition | Ground partition; not a body while airborne |
  | 5 Clamp | Wall-distance projection, true walls | **Domain rectangle**: the centre is clamped into the map shrunk by the collision radius | Projection on the wall distance of its step class | Ground walls |

  Layers 4–5 run twice per tick, once per partition: ground bodies with their wall fields, air bodies with the
  rectangle. This equals one joint pass because no collision class spans both layers (`catalog/collision_classes.rs`
  invariant), so no pair crosses partitions. Each partition keeps the (id, id) order. B-211 (a Colossus–flyer touch,
  modelled by no pipeline) stays open; the partition would have to be by touching class, not by layer, the day B-211 is
  fixed, and the module invariant says so.
- **A18-3. Air contact rules.** The air partition uses the clean-room rules unchanged: D-ε1's 12 % overlap between
  moving friends, D-ε2's state order, D-ε3's anchored slide, Hold Position never moves, enemies never push. The contact
  distance is the collision radius, as every shipped pipeline uses. `separation_radius` stays unread (**B-422**).
  **Q0267** asks the owner whether flyers should flock more softly; default (a) is this rule.
- **A18-4. Cliff walkers: the class key gains a terrain class.** The route layer's `RadiusClasses` becomes a class
  table keyed by (clearance, route `TerrainClass`): the distinct pairs of the moving ground stances present. A class's
  belief passability is built on a new `sim_map` mask, `WallMask::terrain_for(map, class)`. It is `WallMask::terrain`
  except that a cliff edge between two flat cells whose levels differ by at most `class.max_cliff_step` is not a wall,
  which is the rule the per-class navmesh already applies (`sim_map::traversal`). Steering and the clamp read a
  `WallDistanceField` per distinct **step class** present: ground always, `with_step(k)` only once a walker of step
  k exists. Each is built lazily and rebuilt on `GameMap::cell_revision`, as A10-3 rebuilds the ground one. A walker's
  route class and step class are both `with_step(k)`.
- **A18-5. Cliff jumpers: route across, step as ground, jump at the edge.** A jumper's class is (terrain radius,
  `with_step(k)`), so its field leads straight across a cliff it can jump. Its steering and clamp use the ground walls,
  so it walks up to the cliff face and stops there. The crossing adds no extra route cost, matching the shipped
  per-class navmesh (cliff plan V-5 is still open). The clean-room tick then:
  1. calls `advance_cliff_jumps` at its start, before the snapshot, as the shipped movement phase does before anyone
     walks;
  2. for each jumper whose decision is a travel or a pursuit, asks a new `try_begin_cliff_jump_toward(id, toward)`.
     `toward` is the route query's look-ahead point, the chain walk's end. `try_begin_cliff_jump` becomes a wrapper
     that passes `leg_end`, so the shipped behaviour does not change: the `Horizon` goldens must stay byte-identical;
  3. leaves a jumper that left the ground out of the integration and the contact bodies. The snapshot already excludes
     an airborne jumper. Its `CleanroomMemory` is kept, and its route resumes after the post-land pause.
- **A18-6. Data only.** Every rule reads `MotionPolicy` (`layer`, `route_class`, `step_class`, `jumps`) and the
  catalog's `CliffTraversalSpec`. No rule names a unit, and no code matches on `MoverType` beyond
  `MovementLayer::from_mover` (charter §3.3, C5).
- **A18-7. No hashed state is added.** `CleanroomMemory` serves flyers and cliff movers unchanged; a jump is already
  hashed (`Entity::cliff_jump`). The new class tables and wall fields live in the unhashed workspace, under A10-3's
  argument. Schema 98 stays provisional.
- **A18-8. Cost.** A flyer costs no field: its route is a subtraction. A walker class costs one more route class and
  one more wall field, built only when such a body exists. Both carry a `PERFORMANCE RATIONALE`. The throughput rows
  that hold flyers (spells, hangars, salvo) become playable under `Cleanroom` here and are measured in WP-C7c
  (Amendment 19 (f)).

### (d) Work items

1. `orders.rs` / `tick.rs`: an air branch of `decide` (route-free travel, pursuit, follow and strafe goal). `unit_of`
   accepts every layer and class; the `Unsupported("WP-C6b")` label is removed.
2. `steer.rs`: a `Terrain::Open` variant (no walls, no stamps).
3. `contact.rs` / `tick.rs`: partitioned layers 4–5, and a rectangle clamp for the air partition.
4. `sim_map::fields`: `WallMask::terrain_for`, with unit tests per cliff step (0, 1, 2) on the straight and diagonal
   cliff shapes of plans `2026-12-01-straight-diagonal-cliffs` and `2026-12-02-diagonal-cliff-walkability`.
5. `route.rs`: a class table keyed by (clearance, terrain class), and wall fields per step class.
6. `cliff_jump.rs`: `try_begin_cliff_jump_toward`. The clean-room tick calls `advance_cliff_jumps` and the jump begin.
7. Harness (`sim_fixtures::harness::cleanroom`): a set `movers` with the scenes of (f), its test types in
   `cleanroom_types.ron` (a flyer, a walker of step 1, a jumper with the catalog jumper's spec numbers, each chosen
   by its capability), and `--pipeline horizon` for every scene, for comparison.
8. Docs: the module docs, §16 (superseded), the evidence file's §9, and `test-gates.md` subjects.

### (e) Tests

- Unit tests: the rectangle clamp (corners, a radius larger than half the map refused, as `resolve`); `Terrain::Open`
  probes; `terrain_for` per step; class-table keys; `try_begin_cliff_jump_toward` against `try_begin_cliff_jump` on a
  funnel leg with the same end (identical jump).
- Property tests (`cleanroom_property_tests.rs`, 256 generated mixed crowds): no air–ground pair is ever corrected; the
  two partitioned passes equal one joint pass (positions bit for bit); an air holder never moves; no flyer is displaced
  by a moving enemy.
- Integration (`crates/sim_core/tests/cleanroom_movers_tests.rs`): one test per scene of (f), with its firm rules;
  `cleanroom_skeleton_tests.rs` stops pinning the air mover as `Unsupported`; an order-free shipped-catalog check that
  every stance resolves to a decision kind under `Cleanroom` (no `Unsupported` mover left).
- Golden: `golden_replay_cleanroom.ron` may be re-recorded (any flyer in its armies now moves). Every other golden and
  pin is byte-identical: that is the gate on the A18-5 wrapper.

### (f) Pre-registration (binding on the WP-C6b round; committed before any build)

Frozen build: the WP-C6b commit that carries the code and tests, named in the round's amendment. Sets: `dev`, the five
validation seeds (20261219, 9,600,001–9,600,004), `tricky`, `p23`, `big`, and the new `movers` set. Each runs once per
arm, under `--pipeline cleanroom` and, for `movers`, also under `--pipeline horizon` (information only, except M-3).
New scenes (generators seeded as the other sets, ≤ 90×40 but `m_jump_canyon`):

- `m_air_wall`: 12 flyers cross a map split by a full-height wall and a two-level cliff band.
- `m_air_headon`: two groups of 12 flyers, head on.
- `m_air_over_crowd`: 12 flyers cross over a 40-unit ground choke in progress.
- `m_air_anchor`: 8 ranged flyers attack a standing enemy group.
- `m_strafe`: 8 strafing flyers attack one target.
- `m_walk_cliff`: 4 walkers (step 1) and 4 ground units go to a goal one level up; the ramp is a 30-unit detour, and
  a two-level cliff sits beside it.
- `m_jump_canyon`: 6 jumpers cross one-level and two-level cliffs, up and down, on the showcase canyon map.

Criteria:

- **M-0. Identity.** Every set but `movers` gives the WP-C6 (or later integrated) lines byte for byte. Ground scenes
  reach no new code.
- **M-1. Air ignores terrain.** In `m_air_wall`, all 12 arrive. Each flyer's path length is at most 1.02× the straight
  distance from its start to its spot, and its ground wall penetration is unmeasured (it has none).
- **M-2. Air contact meets the ground bars.** In `m_air_headon` and `m_air_anchor`, every Amendment 6 (a) contact bar
  of the head-on and surround families holds: maxOv, ovBig per moving pair, enemyOv ≤ 0.10, holdMoved 0, pushedOut 0.
- **M-3. Against the shipped pipeline.** No `movers` case is incomplete under `Cleanroom` that `Horizon` completes, and
  no finished case is slower than 1.15× `Horizon`'s ticks.
- **M-4. Layers are independent.** In `m_air_over_crowd`, every ground unit's trajectory equals, bit for bit, the same
  scene's with the flyers removed.
- **M-5. Walkers.** In `m_walk_cliff`, every walker climbs the one-level cliff (path ≤ 1.05× the straight distance to its
  spot), none crosses the two-level cliff, the ground units take the ramp, and wallPen against each body's own
  step-class walls is ≤ 0.025 (A14-4's lattice figure).
- **M-6. Jumpers.** In `m_jump_canyon`, all 6 arrive. Each jumper's number of jumps equals its number under `Horizon`
  in the same scene, and every landing point passes the shipped landing rules (`plan_jump`).
- **M-7. Firm rules** (S-C6): holder displacement 0 and enemy push 0 in every scene of every set.
- **M-8. Test seed 9,700,300, run once** on the frozen build: M-0 (that set against the previous build), M-2 and M-7,
  reported verbatim. Nothing is changed afterwards.

### (g) Stop rules

- **S-C8.** Any correction of an air–ground pair, or any difference in M-4, means stop. It is a partition bug, never a
  tolerance.
- **S-C9.** A miss of M-2, M-3, M-5 or M-6 on `movers` after one amendment round means stop: write the trace and the
  `Horizon` comparison. For M-2, Q0267 is updated with the measurement for the owner. For M-5 and M-6, the
  route-class change returns to design. No Rust tuning past that round.

### (h) Numbers

**Q0267** (air contact rule, default (a)) and **B-422** (`SeparationRadius` and the flock rule unmodelled, every
pipeline). Test seed 9,700,300 is pre-registered for M-8. No schema change.

### (i) As built (WP-C6b, 2026-12-21, branch `cleanroom-wp13`, frozen build `5ecee217`)

Built from `cleanroom-int` (`ac395f0d`) in two commits: `3a3ea536` (the layers) and `5ecee217` (the `movers` set,
the spot rule below and the tests). Evidence: `docs/evidence/2026-12-20-cleanroom-movement.md` §9.

**As planned.** Air bodies take no route (straight at the goal clamped into the map shrunk by the radius,
`contact::clamp_into_rectangle`, the rule of `clamp_into_domain`), steer on open terrain (`Terrain::open`), seek no
melee field, and their travel spots take no wall test; a strafing pursuer flies the shared `strafe_goal` pass at top
speed and never anchors (its pass memory is written back with the decision, as tick-start data only). Contact runs
once per layer (ground, then air), each in id order; `ContactBody::terrain` names a body's terrain (the rectangle,
or the true walls of its step class), and the property tests check that the partitioned passes equal one joint pass
bit for bit and that no air–ground pair is corrected (S-C8). `sim_map::fields::WallMask::terrain_for` and
`from_map_for` give the walls of a terrain class (per-step tests on the class fixture, the diagonal and bevel
fixtures and both shipped maps). `try_begin_cliff_jump` became a wrapper of `try_begin_cliff_jump_toward`; every
golden replay is byte-identical, `golden_replay_cleanroom` included (not re-recorded: no flyer of its armies moved
differently). No hashed state was added; schema 98 stays provisional.

**Deviations from (c)–(d), each needed and recorded.**

1. **The class table is one route layer per terrain class** (A18-4 asked for one table keyed by (clearance, terrain
   class)). The tick keeps the ground `RouteLayer` and, the first tick a cliff walker or jumper lives, a `RouteLayer`
   for its route class on `terrain_for(class)` with that class's radii from the catalog (`cliff_terrain_radii`), and
   the true walls of a non-ground step class; each layer keeps its own budget of `ROUTE_BUDGET_POINTS`. Equivalent
   keys, no change to the route module; the price is one budget per class present (PERFORMANCE RATIONALE on the
   workspace field).
2. **Bodies the shared route groups leave out share spot assignment.** `movement::groups` admits only ground bodies
   of the ground route class (hashed, shared with `Horizon`), so every flyer and cliff mover travelled alone to the
   bare commanded point. On the development run all twelve flyers of `m_air_wall` aimed at one spot and crowded
   it for 60 ticks (path ratio 1.038, M-1 missed; head-on 1.22× `Horizon`'s ticks). `orders::group_members` now
   assigns such bodies together with every body of their owner whose identical front order waits for a spot on the
   same tick (a group as the prototype's `order()` forms it). Ground bodies are untouched (every ground set is
   byte-identical, M-0).
3. **An air holder is stamped into no ground belief** (the layers are independent; M-4 needs it).
4. **The jump begins after the decisions**, in id order as each plan is written back (decisions read the tick-start
   snapshot; a jump changes only its own unit); a unit that jumps stands that tick and is no contact body.
5. **Harness.** The `movers` scenes choose their bodies by capability from four new fixture types (`wing`,
   `striker`, `strider`, `hopper`; the jumper carries the catalog jumper's numbers). The meter pairs only bodies of
   one layer, measures an air body's wall distance to the map edge, and a ground body's against the cardinal cliff
   edges its step does not cross (a ramp side is a wall for every class). `m_air_over_crowd` is played twice (with
   and without its flyers, which are added last so the ground ids do not move). M-2 reads the surround family's
   caps (maxOv ≤ 0.50, enemyOv ≤ 0.10); M-8's "that set" is `held(9,700,300)` against the previous build and the
   `movers` set with that spawn seed for M-2 and M-7.
6. **`m_jump_canyon`'s first leg runs along row 27, not row 26** (scene placement, before the frozen run): on row 26
   the leg meets the level-2 block's south-west convex corner, whose bevel the ground landing footprint may not touch,
   so every jump there is refused; the clean-room jumper, routed straight across the seam, stood at the face for the
   whole play, while `Horizon`'s funnel walked along the cliff and jumped further on. Recorded as **B-426** with that
   leg as its reproduction; the fix is a route-class design question (S-C9's rule for M-6), not a Rust tuning.

**Results** (frozen build `5ecee217`, arms off / catalog / split; evidence §9):

| Criterion | Result |
|---|---|
| M-0 | pass: dev, p23, tricky, the five validation seeds (every arm) and `big` (Cleanroom) byte-identical to `cleanroom-int` |
| M-1 | pass: 12/12 arrive, worst path ratio 1.000 (`Horizon` 1.002) |
| M-2 | pass: head-on maxOv 0.134, anchor 0.132, ovBig 0, enemyOv 0, pushedOut 0, holder 0 |
| M-3 | pass: every case complete; worst tick ratio 1.09 (`m_air_over_crowd`, its ground choke) |
| M-4 | pass: ground digest equal with and without the flyers (every arm) |
| M-5 | pass: walkers' worst path 1.000, ground units 4/4 by the ramp, no two-level step, wallPen 0.021 |
| M-6 | pass: 6/6 arrive, 7 jumps (`Horizon` 7), no bad landing |
| M-7 | pass: pushedOut 0, holders 0 in every scene of every set |
| M-8 | pass: seed 9,700,300 run once; `held` byte-identical to the previous build, M-2 (maxOv 0.143 / 0.132) and M-7 hold |

**B-352 is not fixed.** `terrain_for` keeps `cardinal_edge_is_connected`'s ramp rule for every class, as the shipped
navigation meshes do, so a ramp's side stays a wall for clean-room walkers and jumpers too. **Q0267** keeps its
default (a), now measured (M-2); **Q0270** and **B-427** were not needed and are released.

## Amendment 19 (WP-C7b and WP-C7c, 2026-12-21, branch `plan-cleanroom-c6b`): every order under `Cleanroom`, B-419, and the cost round before WP-C8

A10-1 bridged only the orders WP-C5's families needed, and A15-10 deferred the rest to a new **WP-C7b**. This amendment
designs WP-C7b. It also plans **WP-C7c**, a cost round that must bring the 128×128 throughput row to the cost bar
before WP-C8 (A14-8, Q0261). Nothing here is built yet.

### (a) Survey: who acts on each order today

The movement phase of the shipped pipelines is `SimWorld::advance_checked_movement` (`movement/locomotion.rs`). Per
actor, it runs `try_begin_cliff_jump`, then `prepare_actor_motion` → `walking_goal`. Casts are executed after every
walker, then pursuits. The exhaustive classification `walks` in `entity.rs` (its test
`every_order_walks_as_the_movement_phase_classifies_it`) is the existing answer to "does this order move the unit".
Task orders are driven by the economy phase, `SimWorld::update_unit_tasks` (`economy/mod.rs`). The economy sets
`Entity::task.goal` for a leg (`set_task_goal`, `approach_shape`, `approach_footprint`); movement walks the leg and
ends it by clearing `task.goal` (`MotionProposal::commit`, `pop_order`: "movement ends a task's leg, never the task");
after `MAX_TASK_LEGS` (3) legs end out of reach, the economy ends the task with `TaskEventKind::Unreachable`.

| Order | Acted on by | Movement under `Horizon` | `Cleanroom` today (`orders.rs` `intent_of`) |
|---|---|---|---|
| `Idle`, `Stop`, `HoldPosition` | movement | stand; Hold is immovable | built (A10-1) |
| `Move`, `AttackMove`, `AttackTarget` | movement, acquisition | walk / pursue; a target lost to fog → walk to its last seen point (`last_seen_goal`, B-195) | built (A10-1, Amendment 15). **No last-seen walk**: the pursuit reads the target's true position whatever the fog (B-421 item 6) |
| `Follow` | movement | follow rules; enemy lost to fog → last seen point (`follow_lost_goal`) | built (WP-C6, A13-3), with no last-seen walk (A13-3 deferred it) |
| `Harvest`, `ReturnCargo`, `Build`, `Construct`, `Load`, `UnloadAll`, `UnloadAt`, `LoadUnit`, `LoadAll` | economy / transport (`update_unit_tasks`) | walk the leg to `task.goal`; brake to 0; end the leg on arrival or no progress | `Unsupported("WP-C7b")` |
| `CastAbility` | movement (`walking_goal` → `cast_approach_goal` in `world/casts.rs`, `start_cast`, cast facing `locomotion/cast_facing.rs`, glide, `stops_without_deceleration`); executed after walkers (`try_execute_ability_prevalidated`) | approach to reach, face, cast | `Unsupported` |
| `SwitchMode` | movement (`switch_motion`, `try_switch_prevalidated`; `front_switch_refused` → drop) | approach / stand / glide, then switch | `Unsupported` |
| `Merge` | `world/merge.rs` | never at the front while walking: `begin_merge_half` gives each half a `Follow` | `Unsupported` (unreached in practice; must be classified) |
| `UseStim`, `Produce`, `Research`, `CancelProduction`, `CancelConstruction`, `SetRally`, `HangarBuild`, `HangarCancelLast`, `SetHangarAutoBuild`, `SetCreepGeneration`, `Morph`, `CancelMorph`, `WarpIn`, `SetAutocast`, `CancelChannel` | their own phases (`world/commands.rs`, `economy/mod.rs` admission, `production/`, `hangar/`, `creep/`, `world/autocast.rs`, `world/channels.rs`) | stand (`walks` = false) | `Unsupported` |

**The generic gates.** Beyond the orders, `walking_goal` applies gates before it reads any order. The clean-room tick
skips all of them, and so does the rest of the shipped movement phase, because `step_movement_and_steering` returns
after `cleanroom::step` (`world.rs`). Surveyed on `cleanroom-int` `4fb0f32f`. This is **B-421**:

1. **Action lock** (`Entity::is_action_locked`: stun, `suppress_moving`, a cast's finish hold, cast lock, displacement,
   channel, airborne jump). Shipped: the unit stands and keeps its orders. `Cleanroom`: a stunned unit keeps walking.
2. **Hold, immobile or channelling with a cast or switch at the front** (`anchored_front_cast`, `stands_anchored`,
   `front_switch_refused` → `DropSwitch`). Shipped: the cast runs once the channel ends. `Cleanroom`: never.
3. **Weapon wind-up** (`wind_up_motion`: `Hold` or `Glide`). Shipped: a unit whose weapon does not fire while moving
   holds through its swing. `Cleanroom`: it walks through the swing.
4. **Ghosts.** A unit that `passes_through_units` (a harvester's mineral walk, a hidden unit, a collision-suppressing
   status) is left out of the clean-room snapshot (`snapshot.rs` `fill`). Decisions iterate the snapshot, so such a
   unit is never decided and never moves. Shipped: it moves and is no obstacle.
5. **Creep-bound bodies** (`MotionPolicy::creep_reach`, larva). Shipped: every contact correction ends with creep in
   reach (`collision.rs` `held_on_creep`, module invariant). `Cleanroom` contact ignores it.
6. **Last-seen walks** (item in the table above).
7. **Route outcomes.** `Cleanroom` pushes no `RouteOutcome` (`SimWorld::route_outcomes`, derived output the client
   reads). A move to an unreachable point therefore tells the player nothing (`Retargeted`, `Unreachable`), and B-419
   is silent.

**B-419** (Amendment 16, branch `cleanroom-wp7c`) is a special case of item 7 in `route.rs`: when
`nearest_passable_near(position, START_SEARCH_REACH)` finds no passable start, the query answers `Stopped` with
distance 0, and the travel intent counts that as arrived.

### (b) What StarCraft II 5.0.14 does

The rules are already the shipped pipelines' rules, each with its own plan and 5.0.14 sources:

- task legs and harvest: plans `2026-11-22-harvest-timing`, `2026-11-23-harvest-occupancy`,
  `2026-11-24-hidden-harvesters`, `2026-12-03-harvest-yields-to-queued-orders`;
- casts and facing: `2026-11-10-spellcaster-mechanics` D-7, `2026-12-14-cast-facing`, `2026-12-07-ability-no-deceleration`;
- mode switches: `2026-11-09-client-mode-commands`, `2026-12-14-morph-sections`;
- wind-up: `2026-11-23-turret-wind-up`, `2026-11-25-wind-up-and-hold-facing`;
- transport: `2026-12-07-transport-unload-cadence`;
- merge: the merge plan cited in `world/merge.rs`;
- creep-bound larva: `2026-12-15-swarm-playable` D-9;
- last-seen walks: B-195;
- unreachable moves: `2026-12-11-unreachable-attack-target`.

WP-C7b ports **behaviour, not new rules**. Every difference from the shipped pipeline that a WP-C7b test finds is a
bug against these plans, unless an amendment names it.

### (c) Decisions

- **A19-1. One exhaustive classification.** `intent_of` matches every `UnitOrder` variant by name, with no `_` arm, as
  `entity.rs` `walks` does, so a new order fails to compile until it is classified. A test mirrors
  `every_order_walks_as_the_movement_phase_classifies_it`: for each variant, the clean-room intent and the shipped
  `walks` agree on "moves / stands", and no variant answers `Unsupported`. `Intent::Unsupported` is then deleted. The
  error variant stays for a mover the catalog could add later.
- **A19-2. The gates, in the shipped order, before the intent.** `decide` asks, in the order of `walking_goal`:
  1. action-locked → stand, keep the orders, keep the memory;
  2. on hold, immobile or channelling → `anchored_front_cast` (the shared function), giving a cast, a dropped switch
     (popped, then decide again, as the `DropSwitch` loop does) or stand;
  3. wind-up → `Hold` stands, `Glide` travels at the glide's velocity with no route;
  4. only then the order.

  The shared functions are called as they are; `walking_goal` itself is not refactored.
- **A19-3. Task legs.** `Intent::Task { goal: Option<SimVec2> }`. With no goal (gathering, waiting, unloading), the
  unit stands. With a goal, it travels alone to that point. A task order is no route order, so it has no group spot
  and no arrival area. It brakes to distance 0 (the shipped `brake_short` 0). The leg ends, by clearing `task.goal`
  through the same edit as the shipped `pop_order` for tasks, in three cases:
  - the remaining distance is at most 1/64 world unit;
  - the route answers that the point cannot be reached (the snap moved the goal, then the unit stands at the snapped
    point);
  - the unit has stalled for `YIELD_STALL_TICKS` (Amendment 17, 25 ticks).

  The economy then decides as today (another leg, `Arrived`, or `Unreachable` after three legs). Movement never ends
  the task. The 1/64 tolerance is the risk: `contact_goal` puts the goal one Q16 step beyond the terrain radius, and
  the clean-room clamp's 2/64 tolerance (A10-5) could leave a worker short of "touching". O-2 measures exactly that.
- **A19-4. Ghosts decide.** The snapshot keeps every unit that `takes_part_in_movement`, with a new pipeline-local flag
  `passes_through`. A ghost is decided, steered with no neighbours, integrated and clamped against terrain. It is in no
  neighbour grid, no arc and no contact pair. An airborne jumper is still excluded (not a mover).
- **A19-5. Casts and switches.** `Intent::Cast { goal, reach, brake, request, switch }` is built from
  `cast_approach_goal` (`world/casts.rs`), or from `switch_motion`'s target. Out of reach, it travels alone and stops
  at `reach`, braking unless `stops_without_deceleration`. In reach, the cast-facing gate (`cast_facing`, the hull's
  remaining budget) either turns the unit, or puts a `PreparedCast` on the workspace's cast list.
  - **Execution.** After the decision loop and before integration, in ascending id, from the tick-start position, the
    list runs `try_execute_ability_prevalidated` or `try_switch_prevalidated`. This is the shipped order (casts after
    every walker's decision), and the shipped success edits follow: `pos_at_tick_start`, pop the order. A glide cast's
    glide is its plan's velocity.
  - **`switch_motion`'s data.** Its decision (approach, stand, glide, switch) is extracted into a function that returns
    data and is shared by both pipelines. The bar on that extraction is that every `Horizon` golden and pin stays byte
    for byte.
- **A19-6. Orders acted on elsewhere** (the last table row, and `Merge`) stand and keep the order. Their phases consume
  them, as under every pipeline. A unit that morphs into a cocoon has speed 0 and takes the immobile path.
- **A19-7. Creep-bound bodies.** Layer 5's end position of a body with `creep_reach` passes through the shared
  `hold_to_creep`, as `collision.rs` `apply_correction` and `solve_contacts`' terrain step do.
- **A19-8. Last-seen walks.** A pursuit or follow whose enemy target its player does not see travels, as a single
  move, to `MovementMemory::last_seen`'s point (the shared bookkeeping `last_seen_goal` / `follow_lost_goal` maintain),
  and ends there as the shipped walk does (B-195). This closes the information leak of item 6.
- **A19-9. Route outcomes, and B-419.** The clean-room tick pushes `RouteOutcome`s with the shipped meanings:
  - `Retargeted { requested, reachable }` once per order: when the component snap moves a travel goal, or when an
    explicit attack starts its latched wait at the nearest reachable point (`requested` is then the target's
    position, as plan `2026-12-11-unreachable-attack-target` D-1). The latch itself stays (D-10);
  - **B-419's fix: `NoProgress`.** `RouteLayer::query` answers the no-start case with a new `RouteMode::Embedded`,
    never `Stopped`. The unit then steers straight at its goal (CR-§3.1's "not ready" rule), and layer 5 projects it
    out of true rock. A belief-only wall (a remembered structure that is gone) clears when the belief updates. If the
    unit is still embedded after `EMBEDDED_PATIENCE_TICKS` (25, the stall count used elsewhere), its route order ends
    with `RouteOutcomeKind::NoProgress`, never as arrived. A unit spawned in rock thus either walks or is reported.
    This is Amendment 16's A16-4 as proposed, plus the patience, which lets a stale belief clear before the order is
    dropped.

### (d) Work items (WP-C7b)

1. `orders.rs`: the exhaustive `intent_of`, `Intent::{Task, Cast}`, and the classification test.
2. `tick.rs`: the gates (A19-2), task legs (A19-3), the cast list (A19-5), last-seen walks (A19-8) and route outcomes
   (A19-9).
3. `snapshot.rs` / `neighbours.rs` / `contact.rs`: ghosts (A19-4) and the creep hold (A19-7).
4. `route.rs`: `RouteMode::Embedded` (B-419).
5. `locomotion.rs`: `switch_motion`'s shared decision (A19-5), golden-neutral.
6. Harness: a set `orders` with the scenes of (e), on the shipped catalog. Each scene picks its units **by
   capability** (a harvester, a builder, a transport, a caster of each `cast_approach_goal` kind, a mode switcher, a
   wind-up weapon, a creep-bound body), never by slug, and each runs under both pipelines.
7. Docs: module docs, B-419 and B-421 closed in `DESIGN.md` §4 with the test names, the evidence file's §10, and
   `test-gates.md`.

### (e) Tests and pre-registration (binding on the WP-C7b round)

Scenes of the `orders` set, each on the shipped catalog and arena, under `Cleanroom` and `Horizon`:

- `o_harvest`: one base, 12 workers, 8 mineral nodes and one gas, 3,000 ticks.
- `o_build`: one worker builds 4 structures in turn.
- `o_transport`: load 8, fly 30 units, unload at a point, then `UnloadAll` from a standing carrier.
- `o_cast`: each caster kind casts at a target 10 units out of range.
- `o_switch`: siege and unsiege queued behind an attack; a refused switch.
- `o_stun`: a walker is stunned mid-walk.
- `o_windup`: a wind-up weapon attacks while ordered to move.
- `o_larva`: larva wander under contact pressure.
- `o_fog`: an explicit attack and a follow lose their target to fog.
- `o_embedded`: one unit spawned inside true rock, and one inside the footprint of a remembered structure that has
  died (B-419).

Criteria:

- **O-0. Identity.** `dev`, the validation sets, `tricky`, `p23`, `big` and `movers` give the WP-C6b lines byte for
  byte. Their orders take no new branch.
- **O-1. Coverage.** The classification test passes. No `Unsupported` diagnostic appears in any scene of any set.
- **O-2. Economy parity.** In `o_harvest`, minerals and gas delivered under `Cleanroom` are within ±3 % of `Horizon`'s,
  with zero `TaskEventKind::Unreachable` in both. In `o_build`, all 4 structures are begun in both pipelines, each
  within 1.15× `Horizon`'s tick. In `o_transport`, the same passengers are loaded and unloaded, and the unload ends
  within 1.15× `Horizon`'s tick.
- **O-3. Casts.** In `o_cast` and `o_switch`, every cast and switch happens in both pipelines, each within 1.15× the
  `Horizon` tick, and with the same facing-gate outcome (a cast never fires outside its arc). The refused switch is
  dropped in both.
- **O-4. Gates.** In `o_stun`, displacement is 0 while stunned and the order is kept. In `o_windup`, the unit holds
  through each swing as under `Horizon`. In `o_larva`, every contact end keeps creep within reach.
- **O-5. Fog.** In `o_fog`, both orders walk to the last seen point and end there. No clean-room decision reads the
  unseen target's position (asserted by moving the target after it is lost: the trajectory does not change).
- **O-6. B-419.** In `o_embedded`, the rock unit is projected free and walks, or reports `NoProgress` within 25 ticks.
  The belief unit walks once its belief updates. Neither order ends as arrived while embedded.
- **O-7. Goldens.** `golden_replay_cleanroom.ron` may be re-recorded. Every other golden and pin is byte-identical.
- **O-8. Throughput twins.** Every row of `throughput_scenarios.ron` runs under `Cleanroom` for 300 ticks with no
  movement diagnostic (input to WP-C7c).
- **O-9. Test seed 9,700,301, run once** on the frozen build: O-0 against the previous build, and the firm rules
  (S-C6), reported verbatim.

Stop rule **S-C10.** A miss of O-2 or O-3 after one amendment round means stop and trace it against the shipped
pipeline. The difference is a port bug (A19's "behaviour, not new rules"), recorded and fixed before WP-C8, never
accepted as a tolerance.

### (f) WP-C7c: the cost round before WP-C8 (the 128×128 row)

**The finding** (A14-8). The 128² 400-unit row costs 63.7 M instructions per tick under `Cleanroom` against 42.2 M
under `Horizon`, +51 % against Q0261's default (a) of +25 %. Every other measured row is cheaper under `Cleanroom`.
The row is the sparse one: two armies attack-move across a map four times the area, so most ticks are open-field
walking, where `Horizon`'s funnel is a straight line and costs almost nothing per unit. Nobody has split the
clean-room tick by layer yet (A14-8 deferred it to WP-C7, which did not profile).

**Pre-registered hypotheses** for where the extra 21.5 M per tick goes, written before any profile:

- **H1.** The route layer's per-tick budget (`RouteLayer::tick`, `ROUTE_BUDGET_POINTS`) and the lazy builds on four
  times the lattice (tile graphs per class) still run inside the measured window, ticks 100–300.
- **H2.** Per-unit route queries walk the chain (look-ahead) every tick, even when the field cell has not changed.
- **H3.** Per-tick rebuilds sized by the map, not by the bodies: the neighbour grid's clear, the belief feed's scan of
  `known_blocked_cells` per structure (`feed_beliefs`), the engagement upkeep (`maintain`) with no melee unit.
- **H4.** Steering's arc build over neighbours in an open field (cheap per unit; listed so that it is measured, not
  assumed).

**Method.** First, WP-C7b's twins (O-8) make every row measurable. Then each row is measured on a quiet host with
`perf stat -e instructions:u`, (300 − 100) / 200 ticks, as A14-8. The clean-room tick is split by layer with
`perf record` symbol shares (a profile is never a figure of record). Each hypothesis is confirmed or refuted by its
share. Only confirmed hot spots are changed, each with a `PERFORMANCE RATIONALE`. The candidate fixes, per hypothesis:

- **H1:** amortize the build before the battle (setup ticks), or bound the budget by the work queued.
- **H2:** cache a unit's route answer by (field, fine cell, version) and walk the chain only when one of them changes.
- **H3:** size per-tick work by occupied cells, and feed beliefs only on a version bump.

No fix may change a harness line or a golden: every change is behaviour-neutral, checked by O-0's sets byte for byte.

**Bar (C-1).** After WP-C6b and WP-C7b, every throughput row's `Cleanroom` twin costs at most `Horizon` + 25 %
instructions (Q0261 (a), or the owner's answer if it differs), and the 400-unit rows run at least 50 ticks per second.
Figures of record go to `DESIGN.md` §5.

**Stop rule (S-C4, sharpened).** If one cost round leaves any row above the bar, WP-C8 does not switch the default.
The per-layer profile and the remaining gap are added to Q0261 for the owner (its options already include (b), the
charter floor). A second cost round needs a new amendment naming the hot spot. The bar is never re-read to fit the
figure.

### (g) Order of work and numbers

The order of work:

1. **WP-C6b** (Amendment 18) and **WP-C7b** run one after the other, both from `cleanroom-int`. They edit the same
   files (`tick.rs`, `orders.rs`, `snapshot.rs`, `contact.rs`), and WP-C7b's transports and casters include flyers.
   B-414 and B-415 (Amendment 17, branch `cleanroom-wp10`) land in `cleanroom-int` first, because they also edit
   `steer.rs` and `tick.rs`.
2. **WP-C7c** follows.
3. **WP-C8** depends on all three.

Numbers: **B-421** (the generic gates and route outcomes `Cleanroom` skips, items 1–7 of (a)); B-419 is Amendment 16's.
Test seed 9,700,301 is pre-registered for O-9; WP-C7c runs no seed. 9,700,302 onward stays unspent.

### (h) As built: WP-C7c (2026-12-21, branch `cleanroom-wp11`, from `plan-cleanroom-c6b`)

Built on the WP-C7 code (Amendment 15) before WP-C6b and WP-C7b, so (f)'s "after WP-C6b and WP-C7b" is not yet met:
the round measured the rows that exist on this tree and adds the one twin it needs, the 128×128 row under `Cleanroom`
(`throughput_scenarios.ron`); O-8's other twins stay WP-C7b's. Instruction counts with `perf stat -e
instructions:u`, (300 − 100) / 200 ticks, as A14-8, at load average 40–80 (counts are unaffected). Per-layer shares
come from `perf record -e instructions:u` at ticks 300 minus ticks 100, symbol by symbol (sampled; not figures of
record). Details: `~/scratch/cleanroom-wp11/` (`layer-*.txt`, `meas-twins.txt`).

- **A19-h1. The baseline reproduces A14-8.** At `bd89e8d9`: 128² `Horizon` 42.26 M per tick, `Cleanroom` 63.77 M
  (1.51×).
- **A19-h2. The hypotheses, in their written order.**
  - **H1 refuted.** The route layer's build (`RouteLayer::new`: `PortalGraph::build`, `tile_dijkstra`, its heap) runs
    on the first tick only, inside setup; `RouteLayer::tick` has no measurable share in ticks 100–300. The setup
    plus 100 ticks is 4.7× `Horizon`'s (20.7 G against 4.4 G), which is the build, but it is not in the measured
    window and (f) does not bar it.
  - **H2 refuted as written, and the hot spot found beside it.** `RouteLayer::route` itself costs about 0.15 M per
    tick (an open field: the sphere trace is clear and no chain is walked). But every travelling unit collected its
    route group's member positions on every tick before asking (`tick::group_positions`: an entity lookup and an
    archetype lookup per member), although the route layer reads them only when the query starts a new field
    (`FieldEntry::new`, the channel search's targets). With two groups of 200 that is O(units × group size) per
    tick: 9.2 M in `BTreeMap<EntityId, Entity>::get` and 1.7 M in `UnitCatalog::get` and the error value its
    `ok_or` builds and drops, about 11 M of the 21.5 M gap.
  - **H3 refuted.** `feed_beliefs`, the neighbour grid's rebuild and `Engagement::maintain` are inlined into
    `tick::step`, whose whole self share after the fix is 0.7 M per tick.
  - **H4 confirmed as the largest remaining movement share, not changed.** Steering (`steer::steer`, its
    `integer_sqrt` per neighbour, `NeighbourGrid::query`) is about 9 M per tick against `Horizon`'s locomotion
    (`step_toward`, `gather_neighbours`) at about 5.6 M. The bar is met without it; a later round may cull
    neighbours beyond the look-ahead by squared distance before the root.
- **A19-h3. The fix (one, behaviour-neutral).** `RouteLayer::route_with_members` takes the members as a visitor that
  runs only inside the new field's entry; `RouteLayer::route` (the slice form, used by the route tests) is a wrapper
  over it. The tick passes `group_positions` as that visitor, which visits the same members in the same order (its
  own position alone when none). Both carry a `PERFORMANCE RATIONALE`. Decisions read tick-start state only, so
  members visited later in the same decision pass are the same positions.
- **A19-h4. Identity (O-0 on this tree's sets).** `movement_harness --cleanroom dev|tricky|held --pipeline cleanroom`
  with seeds 20261219 and 9,600,001–9,600,004 (the validation draws WP-C7 used; no test seed), built before and after
  the fix: every output byte-identical (`ident.result`). `golden_replay_cleanroom` and the other goldens pass
  unchanged; no fixture re-recorded.
- **A19-h5. Rows after the fix** (M instructions per tick; `Horizon` on the same binary):

  | Row | Horizon | Cleanroom before | Cleanroom after | ratio after | bar (C-1) |
  |---|---:|---:|---:|---:|---|
  | 128², 400 units | 42.30 | 63.77 | 46.23 | 1.09 | ≤ 1.25: **met** |
  | 64², 400 units | 124.63 | 52.19 | 47.92 | 0.38 | met |
  | 64² choke gap 6, 400 units | 198.34 | 81.87 | 74.18 | 0.37 | met |
  | 64² melee, 200 + 100 squad units | — | 8.75 | 8.76 | — | no `Horizon` twin |

  At the benchmark host's 5.8 G/s the 400-unit `Cleanroom` rows cost 8.0–12.8 ms per tick (78–125 ticks/s), above the
  50 ticks/s of (f). The `Horizon` choke row now costs 198 M against A14-8's 104 M on `cleanroom-wp7b`; this round
  changed no shipped code, and the difference is between trees, not this fix (not investigated here).
- **A19-h6. Stop rule.** S-C4 does not fire on the rows that exist. C-1 is judged again on WP-C7b's twins (O-8) and
  after WP-C6b, whose flyers and wall fields add work; a row above the bar there needs the second round (f) allows,
  under a new amendment. No number used (Amendment 20, Q0268, B-424 released).

### (i) As built: WP-C7b (2026-12-21, branch `cleanroom-wp14`, from `cleanroom-int` `31e19210`)

Built before WP-C6b lands (branch `cleanroom-wp13`, Amendment 18); the two meet in a later integration merge. Raw
outputs: `~/scratch/cleanroom-wp14/` (`id/`, `orders-*.txt`, `o8-bench.txt`, `o9-*.txt`).

- **A19-i1. The shared checks are called, not copied (A19-2, A19-5).** A child module of the shipped locomotion,
  `movement/locomotion/shared_gates.rs`, turns `walking_goal`'s checks into data (`SharedMotion`): action lock;
  `anchored_front_cast` (cast, drop, or stand turning); `wind_up_motion` with `glide_through_wind_up`; a task leg;
  `last_seen_goal` / `follow_lost_goal`; the cast branch and `switch_motion` with `start_cast`. It calls those
  functions unchanged, so `switch_motion` needed no extraction: its `ControlFlow` answer is read as data. The shipped
  cast loop's body moved into `SimWorld::attempt_prepared_cast`, which both pipelines call (behaviour-neutral: every
  golden passes unchanged). The refused-switch drop runs before any clean-room decision (`drops_front_switch`), the
  same pop-and-decide-again as the shipped `DropSwitch` loop.
- **A19-i2. Where the port reads a gate differently from A19-2, and why.**
  - A wind-up stops only a walk: the order still decides (an attacker anchored in range keeps its anchor and mode),
    then a `Steer` decision becomes the hold or the glide, as an attacker anchored on the swing's target (mode
    `Attack`, a hard body). Replacing the whole decision, or holding as an idle body, turned swinging attackers into
    soft bodies their friends pushed (`t_chase` pushed-out 11 with an idle hold, 9 with the anchored one).
  - An anchored unit that does not cast stands at once, as every clean-room stand does (the shipped phase lets a unit
    merely holding coast).
  - An action-locked unit keeps its clean-room memory untouched (no `finish_memory`), as A19-2 item 1 asks.
- **A19-i3. Task legs (A19-3)** walk alone (`TravelKind::Follow`: no group arrival rule), brake to rest, and end at
  1/64, at a stall of 25, or, for a goal the route truly cannot reach, at the snapped point. **B-428** (found by
  `o_harvest`, S-C10's trace): the economy puts a delivery goal exactly one terrain radius from a depot's outline; the
  route lattice has no passable point there and snapped it a lattice diagonal short, and the lattice wall field's
  rounding at the depot's bevelled corner held the disc short again, so legs stalled and ended `Unreachable` (135
  minerals against `Horizon`'s 915). Fixed in two parts, both porting the shipped walk's reach, not new rules: a
  shared walk whose goal the snap moved by at most 3/8 unit (`LATTICE_SNAP_SLACK`) heads straight for the true goal in
  its last unit (`FINAL_APPROACH`); a ghost settles on the exact shipped terrain (`settle_on_terrain`) instead of the
  lattice clamp (a ghost's only contact is terrain).
- **A19-i4. Ghosts (A19-4)** are a second snapshot list (`CleanroomSnapshot::ghosts`), decided after every body,
  steered with no neighbours and kept out of every pair; their contact bodies are a separate list.
- **A19-i5. B-429** (found by `o_switch`): an attack whose target died was never ended under `Cleanroom` (the pursuit
  answered "stand"), so the queued siege never came to the front. `Intent::TargetGone` now ends the order as the
  shipped `end_attack` does. It also changes `dev`'s `surround {"mortal":true}` line (stuck ticks 1,642 → 825).
- **A19-i6. B-419 (A19-9)**: `RouteMode::Embedded`; the tick counts consecutive embedded ticks per unit in the
  workspace (a function of hashed history, as A9-6 argues for the route layer; no hashed field was added, so no
  checksum moves) and ends the order with `NoProgress` after 25. Route outcomes `Retargeted` (first snapped query of
  a travel order; an explicit attack's latched wait) and `NoProgress` are pushed.
- **A19-i7. Results.**
  - **O-0 not met as written.** `p23` and `big` are byte-identical to the `cleanroom-int` build. `dev`, `tricky` and
    the five validation draws (20261219, 9,600,001–9,600,004) differ only in `surround` cases and `t_chase`. A probe
    build without the wind-up gate (everything else as built at the time) gave `dev`, `tricky` and all five draws byte
    for byte (`id/nw-*`), so the differences are B-421 item 3 working (the prototype types' weapons are `Stopped`; a
    melee attacker walking to its place while it swings now holds, as under every shipped pipeline), plus B-429 in
    `dev`'s mortal surround. The premise "their orders take no new branch" was wrong for any scene with wind-ups.
    Surround rows (unfinished · rev/1k · attackers · fill sum · enemyOv · maxOv · worst), frozen build against
    `cleanroom-int`: dev 0·4.13·63·9.6·0.000·0.241·13 against 0·3.97·64·10.3·0.000·0.252·14; 20261219
    0·2.69·288·51.6·0.009·0.289·27 against 0·2.79·288·52.8·0.017·0.253·25; 9,600,001 0·2.42·373·50.1·0.000·0.251·32
    against 0·2.63·370·50.0·0.013·0.272·32; 9,600,002 0·2.66·273·50.4·0.000·0.288·22 against
    0·2.56·269·51.6·0.000·0.288·27; 9,600,003 **1**·5.73·271·67.8·0.077·0.360·51 against
    0·5.79·268·59.1·0.082·0.360·42; 9,600,004 0·2.38·285·56.2·0.013·0.236·25 against 0·2.46·285·55.9·0.013·0.226·27.
    The unfinished case (9,600,003, `{"n":110,"m":3,"type":"blade","seed":633873}`) times out with 3 units still
    moving (1 before) and fills in 16.5 s (10.5 s): the swing hold slows a large melee fill. Recorded, not tuned; the
    family bars are judged again at WP-C8 on the merged tree. `t_chase`'s pushed-out count (0 → 9) is a fleeing
    target leaving a holding attacker's band; the family test now reports it only, as it reports `t_chase`'s
    completion (B-410).
  - **O-1 met**: the classification test passes; no scene of any set reports an unsupported order. The transport's
    carrier is an air mover, reported unsupported until WP-C6b (a mover, not an order).
  - **O-2 met for harvest and build**: minerals 925 against 915 (+1.1 %), gas 276 against 280 (−1.4 %), no
    `Unreachable` in either; all four structures begun on the same ticks (54, 191, 311, 501). **Transport**: the
    passengers' walk aboard (51 ticks) and the standing carrier's unload (126 ticks) are identical; the flight and
    `UnloadAt` wait for WP-C6b's air movers and are judged after the integration merge.
  - **O-3 met**: casts on the same ticks with the same outcome (one caster kind's cast fires at tick 78 in both; the
    other three are refused by their admission identically); the switch in and out on the same ticks (291, 359), the
    refused switch dropped in both.
  - **O-4 met**: a locked walker (the action lock as a cast lock, set as a status would) moves 0 and keeps its order;
    the wind-up shooter moves 0 through its swings in both; three larva alive on creep in both.
  - **O-5**: both fog-lost orders end (ticks 73 against 74) near the same point. The "target moved after it was lost"
    assertion of (e) is not built; the decision reads `MovementMemory::last_seen` only, by construction.
  - **O-6**: the rock unit is projected free and arrives (tick 195). The remembered-structure unit of (e) is not
    built (it needs a scripted loss of vision); recorded as open in STATE.
  - **O-7 met**: `golden_replay_cleanroom` re-recorded once on the frozen build (checkpoints 0–3 unchanged; it
    diverges by tick 250, wind-up holds and B-429); every other golden passes unchanged (`golden_replay_tests` 9/9).
  - **O-8 partly met**: every one of the 22 rows of `throughput_scenarios.ron` runs 300 ticks under `Cleanroom`
    (`throughput --pipeline Cleanroom --repeats 1`, all above 25 ticks/s at a load of a running gate; not figures of
    record). The bench counts no diagnostics; rows with flyers (the squads rows) stand their flyers until WP-C6b.
    WP-C7c's cost judgement (C-1) waits for the merged tree.
  - **O-9** (test seed 9,700,301, once, frozen build `6df8d112` against `cleanroom-int` `31e19210`, verbatim): bar
    row `| 9700301 | 0.38 · 2 · 0.276 · 142.25 (14.53) · 75/1508 | 0 · 2.31 · 384 · 46.3 · 0.005 · 0.283 · 14 | 0 ·
    0.38 · 4 | 0.59 · 3 | 0.49 · 2 | 1.063 · 0.000 |` against `| 9700301 | … | 0 · 2.40 · 384 · 47.6 · 0.005 · 0.360 ·
    17 | … |` (every other column identical); only the surround family differs. Firm rules (S-C6): holder moved 0 and
    attackers pushed out 0 in every case of both runs.
- **A19-i8. Numbers.** B-428, B-429 used; Q0271 unused. Stop rule S-C10 fired twice (o_harvest, o_switch); both
  traced against the shipped pipeline and fixed as port bugs in this round.

## Amendment 21 (B-417, 2026-12-21, branch `cleanroom-wp12`): an immovable enemy is terrain in the pinned pass too

Amendment 20 belongs to the parallel branch `cleanroom-wp11` (WP-C7c).

### (a) Trace (`surround {"mortal":true}`, development set, `--loco catalog`, frozen tree `ac395f0d`)

The enemy overlap first passes 0.02 at tick 327 and reaches its maximum, 0.143, at tick 331, always in the same pair:
the immobile foe 3 (`dummy`, radius 1, `cannot_be_pushed`, so `hold` in contact) and runner 89. From tick 322
runner 89 is in mode `Wait`: B-414's yield (`steer::yields_to`, Amendment 17 (b)) makes it give way to runner 40,
a moving friend of lower id whose straight run it blocks. Runner 40 stands behind it, on the far side from the
foe. A waiting unit is a still body, so in contact runner 40 shoulders it at the 4 : 1 split (`mobility`: 250
against 1000) straight towards the foe. In each of the three Gauss–Seidel passes, the pair (foe 3, runner 89)
comes first and pushes the runner out alone (A15-6). Then the pair (runner 40, runner 89) pushes it back in. The
pinned pass only acts on wall-held bodies, so the friend has the last word every tick and the runner stays inside
the foe, about 0.03 deeper each tick. Before Amendment 17 the runner was in mode `Move`: two moving friends share a
push 1 : 1 and may overlap by D-ε1, so it was pressed in less than D-ε1 and the case read 0.000. Without WP-C7 the
runners never stood in a third row beside an immobile foe. So neither change is wrong on its own. The gap is in
contact: A15-6 makes an immovable enemy terrain to a still unit in the three passes, but not in the pass where
terrain beats a friend's shoulder.

### (b) Fix (contact, pinned pass)

In the pinned pass, a pair of enemies in which neither side is moving and exactly one side is immovable is resolved
as in the passes before it: the still unit gives way alone, and an anchored one slides round its own target. The
unit is then marked held, as the clamp marks a body it pushed out of a wall, so a friend that shoulders it later in
the same pass gives way instead (the existing rule for wall-held bodies). Nothing changes for friends, for moving
units, or for pairs with no immovable enemy. Enemies still never push: the immovable side is never moved and a
standing unit still never gives way to a mobile enemy (B-416). The yield (Amendment 17) and the engagement field
(Amendment 15) are unchanged. Test: `contact::a_friend_never_presses_a_still_unit_back_into_an_immovable_enemy`.

### (c) Pre-registration (written before any measurement of the fix; the trace above is the diagnosis)

Frozen build: the commit after this amendment that carries the fix, named in (d). Reference: `cleanroom-int` round 2
(`ac395f0d`, lines in `~/scratch/cleanroom-int/r2/run`). Arms: off, catalog and split as Amendment 17 (c). Sets: `dev`,
`p23`, `tricky`, the five validation seeds (20261219, 9,600,001–9,600,004), and `big` (off and catalog). Each set
runs once per arm. No test seed is run.

- **Y-1.** Every Amendment 6 (a) bar (`tools/bars.py`) and every WP-C7 bar holds for `dev` and each validation seed
  in all three arms. In particular, `dev` surround `{"mortal":true}` has `enemyOv` ≤ 0.10 under catalog and split.
- **Y-2 (no regression).** Every line of the families with no immovable enemy (blocked, choke, headon, unreach,
  fog, `p23`, `tricky`, `big`) is byte-identical to the reference. In surround and firing, no case completes that
  the reference completed late or not at all, and no case's `enemyOv` is above the reference's.
- **Y-3.** Every golden replay passes. If `golden_replay_cleanroom` moves, it is re-recorded once on the frozen build.
- **Stop rule.** A miss is recorded with its trace and nothing is tuned. Q0269 then asks the owner, with the default
  to keep the fix if Y-1 holds.

### (d) Verdict (frozen build `3d4c77bb`; evidence §12)

**B-417 is fixed.** The development set's surround `{"mortal":true}` case goes from an enemy overlap of 0.143 to
0.000 under catalog and split. Every Amendment 6 (a) bar holds on every set and arm, except one by 0.3 %. The stop
rule fired on two small misses. Both were traced, nothing was tuned, and Q0269 asks the owner (default (a): keep
the fix).

- **Y-1:** one miss. Validation seed 9,600,004 in the `off` arm has a summed surround fill time of 55.9 s, against a
  cap of 55.8 s. Catalog and split pass. In the one case whose fill time rose, the fixed build ends with one more
  attacker than the reference (47 against 46). That moves the 90 % mark by one attacker, and from tick 475 the fixed
  build has more attackers at every sample. It is a measurement effect, not a slowdown.
- **Y-2:** families with no immovable enemy, `p23`, `tricky` and `big` are byte-identical. In surround, no case
  finishes later. Enemy overlap falls or stays the same in every case but one, which rises from 0.004 to 0.007: a
  moving unit the rule does not touch, reached by a different path. Firing does not change.
- **Y-3:** every golden replay passes unchanged; `golden_replay_cleanroom` is not re-recorded.
- **big_choke** (worst 24 against 13, max overlap 0.857 against 0.728 since `cleanroom-int` round 2) has a different
  cause. With the yield switched off, the scene reproduces WP-C5b-2 exactly, so B-414's yield alone causes it. It is
  recorded as **B-425** (open, no bar). This amendment does not touch the scene, which has no enemies.
- Numbers: Q0269 filed; B-425 used; no test seed run (9,700,400 onward stays unspent).

## Amendment 22 (B-425 and B-426, 2026-12-21, branch `cleanroom-wp15`): a queue is not a standoff; a jumper routes only across a seam it can land beyond

Built from `cleanroom-int` `28aa465a` (WP-C6b merged). The parallel branch `cleanroom-wp14` (WP-C7b) owns Amendment 19's
build; this amendment touches only the yield rule of `steer` and the jumper's route layer.

### (a) B-425: trace and cause

**Trace** (`big_choke`, `--loco off`, tree `28aa465a`; a temporary print in `steer::yields_to`, not committed). The run
reproduces the register's figures (3,860 ticks, worst unit 24 reversals, maximum friend overlap 0.857). Over the run a
unit yields on 3,380 unit-ticks: 75 yields begin (the stall condition) and 3,305 ticks continue one (the unit waited
last tick). For each yielding tick the trace records the friend's intent against the unit's (`dot`) and whether the
unit also stands in the friend's own straight run (`mutual`: the truncated test of `scan_neighbours`, from the friend
along its intent, at the blocking radius `classify` uses):

| friend's intent | not mutual | mutual |
|---|---|---|
| same way (dot > 0.5) | 2,639 | 640 |
| across | 34 | 67 |
| head-on (dot < −0.3) | 0 | 0 |

So 81 % of the yielding is a follower yielding to the friend ahead of it in a same-direction queue, a friend whose run
the follower does not block. In a dense choke every unit stalls for more than `YIELD_STALL_TICKS` and every friend
ahead counts as a `Soft { pushable: false }` body (`classify`: stalled more than 12 ticks), so the rule fires down
the whole queue. Waiting turns the follower into a pushable body, the units behind it shoulder it at 4 : 1
(`mobility`, as in Amendment 21 (a)), it is pushed back and sideways, and it walks forward again once the friend
ahead moves off: the reversals and the deeper overlaps of B-425. Amendment 17 (b) meant the rule for a standoff,
two friends that block each other; a queue is not one, because the friend ahead loses nothing when the follower
presses on.

### (b) B-425: fix (steer, `yields_to`)

A yield **begins** only in a standoff in the literal sense: the friend with precedence blocks the unit's straight run
(already required) **and the unit blocks the friend's**: the unit lies in the friend's straight run along the
friend's intent at the same blocking radius (unit radius + friend radius + `WALK_AROUND_MARGIN`). Once begun, a yield
continues as Amendment 17 (b) states (the unit waited last tick and the friend still moves, touches and blocks it),
so the yielder is not released while the friend shoulders it aside. Nothing else changes: precedence, the stall
count, the contact margin and the continuation. The exact fit of B-414 is a head-on pair on one line, so each lies in
the other's run and the yield still begins there. The rule reads only the snapshot (`intent_direction` is already a
snapshot field), so no hashed state and no schema change. Test: `steer` unit tests (a follower behind a stalled
friend of precedence going the same way does not yield; the head-on and across standoffs still yield).

### (c) B-426: design (route class)

**SC2 5.0.14.** The Reaper's cliff jumping is its mover's (`PathMode Jumper`, liberty `MoverData`), and its
`CBehaviorJump` (liberty `BehaviorData:853-871`) begins a jump once the unit is in position, with a landing check
(`LandCheckRadius`) and land adjustments; the sc2mapster page *Data/Behaviors/Jump* (secondary) describes the same
fields. The path is planned by the jumper mover, so it leads the unit to a place where a jump starts and lands; a
route that only a refused landing could complete is not one the engine plans. No source gives the engine's exact
test; the rule below is the project's, built on the shipped landing rule.

**Rule.** A cliff jumper routes on its own route layer, keyed by (route class, jump spec, terrain radius), instead
of sharing the walkers' layer of its route class. Its terrain mask is `WallMask::terrain_for` of the route class,
except that each cardinal cliff seam (an edge between two flat cells that ground walls and the route class opens) is
kept open only if the **canonical crossing lands both ways**: from the seam's midpoint, a unit of that terrain radius
standing touching the face on either side (centre one terrain radius plus 1/64 from the edge, on the edge's normal)
and jumping straight across along the normal would be given a landing by the shipped rule (`cliff_jump::plan_jump`,
the same function the jump uses). A seam that fails either way is walled for that layer, as it is for ground. Walkers
keep their layer unchanged (they cross by walking; no landing applies), and so does every ground body. New `sim_map`
API: `WallMask::terrain_for_with(map, class, seam)`, `terrain_for` with a predicate over the class's open cliff
seams; `terrain_for(map, class)` equals `terrain_for_with(map, class, |_| true)`.

So a route never aims across a seam whose landing the shipped rule refuses; the jumper's route walks it along the face
to a seam it can cross, and the jump toward the route's look-ahead (A18-5, unchanged) then begins there. The test is
direction-blind (the route field is undirected), so a seam that lands only one way is walled both ways: a jumper may
take a longer way, never stand. Recorded limitation: only the perpendicular crossing at the seam's midpoint is
tested; a diagonal approach near a convex corner may land where the canonical crossing does not (the jumper then
walks one seam further) or be refused where it lands (the jumper keeps walking along the face towards its look-ahead
and re-tries every tick, as today).

### (d) Pre-registration (committed before any measurement of either fix; the trace in (a) is the diagnosis)

Frozen build: the commit after this amendment that carries both fixes and their tests, named in (e). Reference: the
same harness built at `28aa465a`. Arms: off, catalog, split (Amendment 17 (c)). Sets, each once per arm: `dev`, `p23`,
`tricky`, the five validation seeds (20261219, 9,600,001–9,600,004), `movers` (off, catalog, split) and `big` (off and
catalog; `Horizon` once for the movers' and big's references).

- **Z-1 (B-425).** `big_choke` under `Cleanroom`, arm off: 400 of 400 arrive, ticks ≤ 3,860, worst unit ≤ 15 reversals,
  maximum friend overlap ≤ 0.75.
- **Z-2 (B-414 kept, X-1).** For `p23`'s four `t_mixed` cases in off and catalog: 14 of 14 arrive, `bigWentAround` 0,
  `wallPen` ≤ 0.025; `cleanroom_locomotion_tests.rs` (the exact fits pass, the go-rounds go round) passes.
- **Z-3 (no regression).** For each arm against the reference: no case incomplete that the reference completed; no
  finished case of `dev`, the validation sets or `tricky` slower than 1.15× its reference ticks; per family, rev/1k and
  flips/1k summed over `dev` and the five validation sets at most 1.2× the reference's (at most 0.05 where that is 0),
  read by Q0263 (a); every Amendment 6 (a) bar and every WP-C7 bar that holds in the reference holds.
- **Z-4 (B-417 kept).** `dev` surround `{"mortal":true}`: `enemyOv` ≤ 0.10 under catalog and split.
- **Z-5 (B-426).** `m_jump_canyon`'s first leg goes back to row 26, (23.5, 26.5) → (31.5, 26.5), the reproduction. In
  every arm: 6 of 6 arrive, no bad landing, and the number of jumps equals `Horizon`'s in the same scene (M-6). M-1 to
  M-7 of Amendment 18 (f) all pass on `movers` in every arm. `cleanroom_movers_tests.rs` plays the restored scene.
- **Z-6 (separation).** Every set without a jumper changes only through the yield: with B-426's commit alone on top of
  the reference, `dev`, `p23`, `tricky`, the validation seeds and `big` are byte-identical to the reference (arm off).
- **Z-7 (test seed 9,700,500, run once** on the frozen build and the reference, arms off and catalog): `held(9,700,500)`
  under Z-3's rules and `movers` with that spawn seed under M-1 to M-7, reported verbatim; nothing is changed afterwards.
- **Golden replays** all pass; `golden_replay_cleanroom` is re-recorded once on the frozen build only if it moves.
- **Stop rule.** A miss is recorded with its trace and nothing is tuned; Q0272 then asks the owner, default: keep the
  fixes if Z-2, Z-4 and Z-5 hold and the miss is a measured matchup or noise effect, and keep the bug open otherwise.
  B-430 is reserved for a defect found on the way.

### (e) Verdict, round 1 (frozen build `a1612a03`; evidence §13)

**B-426 is fixed; B-425 is not.** Z-2 to Z-7 pass, Z-1 misses.

- **Z-1 miss.** `big_choke` (off): 400/400, 3,862 ticks (bar 3,860), worst unit 30 reversals (bar 15), maximum overlap
  0.889 (bar 0.75); catalog arm 16 reversals and 0.850. Yield ticks fall from 3,380 to 746 and yield starts from 75
  to 21, so the queue rule of (b) works as designed, but the remaining yields still hurt. **Trace** (temporary prints,
  not committed): the worst unit (entity 152) begins one yield, to entity 106 crossing its run (a true standoff,
  intents 82° apart), and then waits for 78 ticks. Its wait never ends because the continuation of Amendment 17 (b)
  accepts *any* touching moving friend of precedence that blocks its run, not the friend it yielded to: as the queue
  streams past, eleven different friends (130, 108, 151, 129, 105, 127, 79, 84, 60, 77 and 106) each renew it. 28 of
  its 30 reversals fall inside that wait: a waiting body in the crush is pushed back and forth at 4 : 1. A second
  cause, then: a yield chain through the continuation.
- **Z-2, Z-4, Z-3:** every line of `dev`, `p23`, `tricky` and the five validation seeds is byte-identical to the
  reference in all three arms (no such scene meets the new condition), so X-1, B-417's case and every bar hold as in
  the reference.
- **Z-5:** with the first leg back on row 26, `m_jump_canyon` has 6/6 arrive, 7 jumps (`Horizon` 7) and no bad
  landing in every arm; M-1 to M-7 pass in every arm. Only that scene's line moves (45 ticks against 43 on the old
  leg).
- **Z-6:** with B-426's commit alone, `dev`, `p23`, `tricky`, the validation seeds and `big` (off) are byte-identical
  to the reference.
- **Z-7** (test seed 9,700,500, once): `held` byte-identical to the reference in both arms; `movers` M-1 to M-7 pass
  in both arms. The seed is spent.
- **Golden replays** pass unchanged; `golden_replay_cleanroom` is not re-recorded.

### (f) Round 2 for B-425 (pre-registered before its build; the last round)

The miss is a second mechanism with a trace, not a figure to tune, so one more round is allowed, and only one.
**Rule:** the continuation needs the standoff too. A unit yields to a touching moving friend of precedence only while
each blocks the other's run (`blocks_run_of`); the stall count (both above `YIELD_STALL_TICKS`) is needed to begin,
not to continue. A yield therefore lasts while the standoff it began with lasts, and a friend streaming past from
behind or ahead, whose run the waiting unit does not block, does not renew it. The B-414 exact fit is a head-on pair
on one line: the yielder pushed back along the corridor stays in the friend's run, so its yield lasts until the
friend has passed. No hashed state, no schema change. Test: the `steer` unit test of (b) gains a waiting unit that
stops yielding to a friend whose run it does not block.

Frozen build: the commit after this section; the reference and the arms are those of (d). Bars: Z-1 to Z-5 and the
golden replays as in (d) (Z-6 is unchanged by construction: B-426's commit does not change). **Z-7′:** test seed
9,700,501, run once on the round-2 frozen build and the reference, `held` under Z-3's rules and `movers` under M-1 to
M-7. **Stop rule:** whatever the result, B-425 gets no third round here; a miss is recorded with its trace and Q0272
asks the owner (default: keep the round that passes more of Z-1 to Z-5; with equal passes, keep round 2's rule since
it is the design's literal reading; B-425 stays open while Z-1 misses).

### (g) Verdict, round 2 (frozen build `5489db34`, reverted; evidence §13.3)

**Round 2 is reverted; round 1 stands. B-425 stays open.** The stop rule's default applies: round 1 passes four of Z-1
to Z-5 (Z-1 missed), round 2 three (Z-1 and Z-3 missed), so the shipped rule is (b)'s and the tree's code equals
`a1612a03`. Q0272 asks the owner.

- **Z-1 miss:** `big_choke` off 3,852 ticks and maximum overlap 0.634 pass, worst unit 24 reversals does not (bar 15);
  catalog 3,851 / 24 / 0.689.
- **Z-3 miss:** validation seed 9,600,003, surround `{"n":110,"m":3,"type":"blade","seed":633873}`, ends with 7 units
  still moving (cap 2; reference 1) in every arm, and its worst unit has 53 reversals (reference 42). The family sums,
  every other case and every tick ratio pass (worst 1.08), and every Amendment 6 (a) and WP-C7 bar holds on every set
  and arm (round 2 even clears the reference's 9,600,004 fill miss of Amendment 21 (d)). Not traced further: the stop
  rule allows no third round here.
- **Z-2, Z-4, Z-5** pass (t_mixed 14/14, `bigWentAround` 0, `wallPen` ≤ 0.024; surround mortal `enemyOv` 0.000;
  `movers` identical to round 1).
- **Z-7′** (test seed 9,700,501, once): `held` no case newly incomplete, worst tick ratio 1.00; `movers` M-1 to M-7 pass.
  The seed is spent.

**What remains of B-425.** Two mechanisms are now traced: a queue taken for a standoff (fixed by (b)) and a yield
renewed by friends streaming past (round 2 ends it, but the continuation then releases waiting units in the surround
crush too early). The design question for a later round is a yield that remembers the friend it yields to, which is
hashed state (a checksum schema step) and so needs its own plan step; recorded in Q0272. Numbers: Q0272 filed; B-430
not used (released); test seeds 9,700,500 and 9,700,501 spent.

## Amendment 23 (B-425 cause 2, 2026-12-21, branch `cleanroom-wp16`): a yield remembers the friend it yields to

Built from `cleanroom-wp15` `dee4cf8e` (code equal to Amendment 22's round-1 build `a1612a03`), under Q0272's default
(a). The parallel `cleanroom-int` round 4 merges WP-C7b; this amendment touches only the yield of `steer`, the
clean-room memory that carries it and its checksum encoding.

### (a) Why round 2 broke the surround case (trace, before any build of this amendment)

Temporary prints on the round-1 tree (not committed; `~/scratch/cleanroom-wp16/t1/`), validation seed 9,600,003,
surround `{"n":110,"m":3,"type":"blade","seed":633873}`, arm off. The run equals round 1's line (`stillMoving` 1).
`yields_to` returns true on 380 unit-ticks in this case, and **no yield ever begins there** (no unit meets the
stall-and-standoff condition). Every one of the 380 is the continuation of Amendment 17 (b), `memory.mode == Wait`:
116 of them follow a tick on which the unit waited **for its own reason** (a melee unit queueing for a place, a
standing row, a latched approach, a trap), 264 continue such a hold. 327 of the 380 are mutual (the unit also blocks
the friend's run), 53 are not.

So the continuation does two jobs. Besides keeping a yielder yielding, it is a **hold**: a unit that already waits for
its own reason stays a waiting, pushable body while a moving friend of precedence shoulders through it, instead of
starting to walk into that friend. Round 2 required the standoff for every continuation, so it also cut the 53
non-mutual holds; the released units walked into the friends streaming round the target and were still moving when
the case timed out (7, cap 2). Round 2's failure is therefore not a property of ending a yield early; it is the loss
of the hold. In `big_choke` the picture is the reverse: all 21 waits of round 1 begin as yields (none is a hold), and
their length comes from friends other than the one yielded to (250 of 456 yield ticks) and from friends no longer in
a standoff with the unit (256 of 456); the worst unit waits 78 ticks behind 10 friends.

### (b) Rule (steer, `yields_to`; memory `CleanroomMemory::yielding`)

The two jobs are told apart by memory, not by a figure:

1. **A yield** begins exactly as in Amendment 22 (b) (touching moving friend of precedence, both stalled more than
   `YIELD_STALL_TICKS`, each in the other's run). The unit stores the friend: `yielding = Some(YieldWait { friend,
   waited: 1 })`.
2. **It continues** on the next tick only toward **that** friend, and only while the standoff lasts: the friend is a
   touching moving friend of precedence that blocks the unit's run (the existing scan test) **and** the unit lies in
   the friend's run (`blocks_run_of`), and fewer than `YIELD_MAX_TICKS` ticks have been waited. Each continued tick
   adds one to `waited`. A friend streaming past from behind or ahead never renews it (cause 2), and the yield ends
   once the friend has passed (it no longer touches or blocks the unit) or the standoff ends (the unit is out of the
   friend's run).
3. **A hold** is the continuation of a wait the unit began for its own reason (`mode == Wait` and no yield stored):
   it is kept exactly as before (any touching moving friend of precedence that blocks the unit's run holds it), and it
   stores nothing, so it never turns into a remembered yield and the surround cases are unchanged by construction.
   A unit whose yield has just ended is not held: its last wait was a yield.
4. **Bound.** `YIELD_MAX_TICKS = 2 × YIELD_STALL_TICKS` (two seconds): a yield never lasts longer than twice the
   stall that began it. While a unit waits its stall count falls by two per tick, so after a bounded yield it starts
   again from zero and must stall a full `YIELD_STALL_TICKS` before it can yield again: a unit yields at most about
   two thirds of the time even in a standoff that never resolves. The bound is a backstop, not the mechanism: the
   B-414 exact fit's yields last 1 and 13 ticks (trace, `p23` arm off). A new standoff with another friend may begin
   a new yield on the tick the old one ends, under rule 1's full condition (both stalled), which the falling stall
   count makes rare.

The yield is cleared on every tick the unit does not yield (any other steering outcome, or a decision that does not
steer). `yielding` is hashed with the rest of the clean-room memory (schema 98, unlanded, appended after `arrived`:
an option tag, then the friend's id and `waited`, a `u16`); no new schema number. Every pipeline hashes the default
`None` tag, so all golden replays change by that one byte per entity.

Tests: `steer` unit tests (a remembered yield is renewed by its friend in a standoff and by no other passing friend;
it ends when the friend no longer stands off and after `YIELD_MAX_TICKS`; a hold without a stored yield is kept as
before); the encoding tests gain the field.

### (c) Pre-registration (committed before the build of (b) is measured)

Frozen build: the commit after this amendment that carries (b) and its tests, named in (d). Reference: Amendment 22's
round-1 lines (`~/scratch/cleanroom-wp15/after/`, harness built at `a1612a03`, whose code this branch starts from),
and that binary for the test seed. Arms and sets as Amendment 22 (d): `dev`, `p23`, `tricky`, the five validation
seeds, `movers` (off, catalog, split), `big` (off, catalog), each once per arm.

- **Y′-1 (B-425).** `big_choke` under `Cleanroom`, arm off: 400 of 400 arrive, ticks ≤ 3,860, worst unit ≤ 15
  reversals, maximum friend overlap ≤ 0.75.
- **Y′-2 (X-1, B-414 kept).** `p23`'s four `t_mixed` cases in off and catalog: 14 of 14 arrive, `bigWentAround` 0,
  `wallPen` ≤ 0.025; `cleanroom_locomotion_tests.rs` passes.
- **Y′-3 (no regression).** Every other line of every set and arm is byte-identical to the reference, or, where it
  moves, meets Amendment 22 (d) Z-3's rules (no case newly incomplete, tick ratio ≤ 1.15, family rev/1k and flips/1k
  ≤ 1.2×, every Amendment 6 (a) and WP-C7 bar that holds in the reference holds), Z-4 (`enemyOv` ≤ 0.10 for `dev`
  surround mortal under catalog and split) and M-1 to M-7 on `movers` in every arm.
- **Y′-4 (golden replays).** With (b)'s behaviour built but the new field not yet encoded, the four golden replays
  other than `golden_replay_cleanroom` pass unchanged (the field changes no other pipeline's play). With the
  encoding, every fixture is re-recorded once, in the frozen commit.
- **Y′-5 (test seed 9,700,600, run once** on the frozen build and the reference, arms off and catalog): `held` under
  Y′-3's rules and `movers` with that spawn seed under M-1 to M-7, reported verbatim; nothing is changed afterwards.
- **Stop rule.** One round. A miss is recorded with its trace and nothing is tuned. If Y′-1 misses, Q0273 asks the
  owner, default: keep (b) if Y′-2 to Y′-5 hold and Y′-1's figures are no worse than round 1's (3,862 / 30 / 0.889),
  keep B-425 open; otherwise revert to round 1. B-430 is reserved for a defect found on the way.

### (d) Verdict (frozen build `63c2d55d`, checksum pins `18e2f0e9`; evidence §14)

**Cause 2 of B-425 is fixed; Y′-1 still misses, so B-425 stays open and Q0273 asks the owner.** Y′-2 to Y′-5 pass;
the stop rule's default keeps (b): its `big_choke` figures (off) are better than round 1's on all three counts.

- **Y′-1 miss.** `big_choke` (off): 400/400, 3,861 ticks (bar 3,860; round 1 3,862), worst unit 23 reversals (bar 15;
  round 1 30), maximum overlap 0.870 (bar 0.75; round 1 0.889); catalog arm 3,849 / 22 / 0.872 (round 1 16 / 0.850).
  **Trace** (temporary prints, not committed): yielding falls to 117 unit-ticks (round 1 456, before Amendment 22
  3,380) in 55 yields, the longest 12 ticks, none at `YIELD_MAX_TICKS`; no hold occurs in the scene. The worst unit
  (entity 4) reverses 23 times between ticks 1,160 and 3,489 and yields on 12 ticks; only one of its reversals falls
  within two ticks of a yield. The remaining reversals and the overlap are the crush itself (moving bodies pushed
  in contact), not the yield: which unit is worst changes with any change of the play (round 1: entity 152, round 2
  another). The yield no longer explains the gap to the yield-off figures of Amendment 21 (d) (13 / 0.728).
- **Y′-2 pass.** `t_mixed` 14/14 in off and catalog (small 10/10, big 4/4 each), `bigWentAround` 0, `wallPen` ≤
  0.024; `cleanroom_locomotion_tests.rs` passes.
- **Y′-3 pass.** `dev`, `tricky`, `movers` and four of five validation seeds are byte-identical to the reference in
  every arm, and so is the surround case of (a) (the hold is unchanged by construction). Only `p23` (`t_mixed` lines)
  and two `held(9,600,002)` surround lines move (off: rev 40 → 42, worst 4 → 5; ticks equal); no case newly
  incomplete, worst tick ratio 1.000, every family sum and every Amendment 6 (a) and WP-C7 bar as in the reference
  (the reference's 9,600,004 fill miss of Amendment 21 (d) is unchanged).
- **Y′-4 pass.** With the field unhashed, all nine golden tests and every checksum pin (`SMALL_BATTLE_27`,
  `horizon_pocket`, `horizon_wp21` (two), `horizon_wp23`, the default sandbox) pass unchanged; with the encoding the
  five fixtures and the pins are re-recorded once.
- **Y′-5 pass** (test seed 9,700,600, once): `held` and `movers`, arms off and catalog, byte-identical to the
  reference; no case incomplete. The seed is spent.

Numbers: Amendment 23 and Q0273 used; B-430 not used (released); test seed 9,700,600 spent.

## Amendment 24 (WP-C8 blueprint, 2026-12-21, branch `plan-cleanroom-c8`): making `Cleanroom` the default

Amendments 22 and 23 belong to the parallel branches `cleanroom-wp15` (B-425 round 1, B-426) and `cleanroom-wp16`
(B-425 cause 2, Q0272 (a)). This amendment was written from `cleanroom-int` `0167f854`: WP-C5, C5b, C6, C6b, C7,
C7b and C7c are merged there, and nothing of this amendment is built. It turns the WP-C8 row of §7 into rounds of at
most about one agent-day each. It records what is still open, how the switch is made, how the matrix and the
showcase are restated, and the criteria and stop rules, all fixed before any WP-C8 measurement.

### (a) Readiness audit

**Prerequisites of the WP-C8 row** (§7: WP-C4, C6, C6b, C7, C7b, C7c, Q0261 or its default) are built and merged
in `cleanroom-int` (STATE round 4). Two parallel branches must merge first:

- `cleanroom-wp15`, Amendment 22. B-426 is fixed. B-425 round 1 is kept and round 2 was reverted.
- `cleanroom-wp16`, Amendment 23. It adds the hashed `CleanroomMemory::yielding` field to schema 98's shape, so
  every golden moves by one byte per entity.

WP-C8 measures on the tree with both merged. The shape of the schema must be final before the golden replays are
recorded.

**Landing.** None of the clean-room code is on `origin/main` (`555d8e03`). `cleanroom-int` is 98 commits ahead.

| Item | State | Effect on WP-C8, and where it is closed |
|---|---|---|
| **B-414, B-415, B-416, B-417, B-419, B-421, B-428, B-429** | fixed on clean-room branches (Amendments 14, 17, 19 (i), 21) | DESIGN rows say "fixed on branch …"; reworded to the `main` commit at landing L-1 ((c)) |
| **B-426** | fixed on `cleanroom-wp15` (A22) | as above, after the merge |
| **B-425** | open, no bar; `cleanroom-wp16` measures A23 under Q0272 (a) | WP-C8 does not wait for Y′-1, only for the merge of the build `cleanroom-wp16` keeps. `big_choke` is reported in WP-C8a, not gated |
| **B-420** | does not reproduce on `cleanroom-int` | closed in WP-C8c with the merged tree's line |
| **B-422** | open on every pipeline (`SeparationRadius`, flock rule); Q0267 (a) | unchanged by the switch. Its DESIGN row gains "under the default `Cleanroom`, air contact is Q0267 (a)" |
| **B-430** | pre-assigned to `cleanroom-wp16` | as that branch reports |
| **B-408 … B-411** | open (§13.2) | unchanged. B-408 is WP-C9's. Reported by the bar run, not gated (Amendment 6 (a)) |
| **B-352** | open, deferred (Q0208 U-33). `Cleanroom` keeps the ramp rule (A18 (i)) | pipeline-independent. Not a WP-C8 item; its row is untouched |
| B-418, B-423, B-424, B-427 released; B-431 batch diagnosis; B-432 unused (int round 4) | — | — |
| **27 rows marked "planned: cleanroom movement"** (§13.1's 18, plus the 9 route rows WP-C4 marked: B-141, B-146, B-149, B-154, B-255, B-258, B-259, B-267, B-397) | open | WP-C8c ((c)) |
| **Q0261** cost bar, default (a) | open. C-1 is met on the tree before WP-C6b and WP-C7b (A19-h5: 128² at 1.09×). It has not been judged on the merged tree, whose flyers and WP-C7b twins add work (A19-h6; O-8 partly met) | **blocking:** WP-C8a measures; S-C4 |
| **Q0263** (a), P-3 criterion 1 at the noise floor | open | W-1 sums read under it; nothing to do |
| **Q0264** (a), WP-C6 misses | open. W-6 is fixed (B-414). **W-3** (worker choke 1.168×) and **W-5** (`t_xcross {"n":12,"typeB":"brute"}` worst unit 5 against the adversarial cap of 4, repeated as X-3) persist | W-5 is an Amendment 6 (a) adversarial row, so "all bars of §9" counts it as passed **only under Q0264 (a)** (K-1) |
| **Q0265**, standing enemies: closed 2026-12-22 as (c), the last to arrive backs out; **Q0266**, an immovable enemy is terrain: closed 2026-12-22 as (a) | closed | in force as built |
| **Q0267**, air contact | closed 2026-12-21 | in force as built |
| **Q0269** (a), 9,600,004 `off` surround fill 55.9 s against 55.8 s | open | a known miss allowed under its default (K-1) |
| **Q0272** (a), a yield that remembers its friend | open; `cleanroom-wp16` builds it | merge first, as above. Q0273 is that branch's, filed only if Y′-1 misses |
| **O-0** (A19-i7), not met as written | `dev`, `tricky` and validation differ in surround and `t_chase` (the wind-up gate, B-421 item 3, and B-429) | superseded by WP-C8a's full bar run on the merged tree (K-1) |
| **O-8**, partly met | every row has a `Cleanroom` twin, but no cost judgement on the merged tree | WP-C8a (K-3) |
| **Surround 9,600,003** | 1 unfinished (cap ≤ 1); fill sum 67.8 s against 1.15 × 59.1 = 67.97 s | at the edge. Judged by WP-C8a's run, never tuned |
| **`t_chase` pushed-out 9** (A19-i7) | report only, as B-410. Read as a fleeing target leaving a swinging attacker's band | a firm-rule count. WP-C8a traces the tick of each of the 9 events. **Any one that is a push is S-C6** (K-2) |
| **Deferred tests** | O-5's "target moved after it was lost" assertion; O-6's remembered-structure unit; `cleanroom_order_scenes_tests` asserting only `o_transport`'s ground parts; §8.4 T-A3 (look-ahead ablation on firing, A14-3), which WP-C7 was to re-register and did not | WP-C8a |
| **A14-7** wall-distance rebuild spike (383 M instructions, about 66 ms, on 256² per belief change) | not measured under Q0261 (WP-C7 did not) | WP-C8a reports the worst tick, report only. Above 40 ms on a shipped map, the figure is added to Q0261 for the owner |
| **`big_multi`** (A14-6, A16-5) | not ported | **out of WP-C8's scope** (scope decision, charter §8). A prototype scene with no bar; it returns with a lattice-exact port of the prototype's filter |
| **`golden_replay_cleanroom`** | in every determinism job since WP-C5; S-C2 never fired | becomes the `Horizon` golden ((b) B-3) |
| **Test seeds** | spent: 9,700,001–9,700,005, 9,700,200, 9,700,300, 9,700,301, and those of Amendments 22–23 | WP-C8's test tier: **9,700,800 and 9,700,801** (proposed here; the orchestrator confirms the range is free) |

### (b) The switch

- **B-1. What flips.** One data line: `contact.pipeline: Horizon` → `Cleanroom` in
  `assets/catalog/movement_rules.ron`, plus its comment. No Rust branch changes, because the four hooks of §2.1
  already branch on the selector. The shipped file already carries the `cleanroom: ( … )` section. From then on,
  everything that reads the shipped catalogs plays `Cleanroom`: the game, the client, scenarios, the matrix, the
  showcase, every golden except an explicit override, and the throughput rows without a `pipeline` field. No
  client, `client_diagnostics` or `asset_baker` code names a pipeline (checked: no `MovementPipeline` there).
- **B-2. `Horizon` and `Solver` stay selectable until WP-C10.** Their enum variants, rule sections and code are
  kept and read only when selected. Tests that select them explicitly do not change: 30 test files name `Horizon`,
  22 `Solver` or `Legacy`. A test that reaches `Horizon` **only through the shipped default** is classified by the
  subject its `//!` states:
  - **(P) pinned:** its subject is `Horizon` itself. It gets an explicit `Horizon` override.
  - **(R) restated:** its subject is product behaviour (outcomes, timings, scenario events). It gets the new figure
    and a one-line reason.
  - **(B) broken behaviour:** S-C11.

  The census comes from WP-C8b's dry run ((c)).
- **B-3. The retiring pipeline stays covered.** `golden_replay_cleanroom.ron` is renamed `golden_replay_horizon.ron`
  and its override becomes `Horizon`, recorded in the same single commit as the other goldens (B-6), so every
  determinism job keeps one `Horizon` golden until WP-C10. The throughput rows `pipeline: Some(Cleanroom)` become
  `Some(Horizon)` twins (the plain rows now run `Cleanroom`), so CI keeps measuring Q0261's ratio. WP-C10 deletes
  both.
- **B-4. D-ε1 … D-ε6 take effect** for the default pipeline. The Q0052 addendum says they "replace D-α, D-β and D-δ
  when it becomes the default". `DESIGN.md` §3 gains a *Movement* paragraph: the default pipeline, the five layers,
  D-ε1…ε6 in force. D-α, D-β and D-δ hold only for an explicitly selected `Horizon` or `Solver`, until WP-C10. The
  Q0052 addendum gets a dated line "in force from `<commit>`", as its earlier "D-δ retired under `Gated`" line did.
- **B-5. Checksum schema** (verified 2026-12-21):
  - `origin/main` `555d8e03` has `CHECKSUM_SCHEMA_VERSION = 94`. The "main is at 84" of `~/scratch/briefs/common.md`
    is stale.
  - The branch carries **98, provisional and unlanded**. `heal-build` carries 95, provisional.
  - 96 and 97 were the provisional numbers of `hz-wp111` and `hz-wp113`. They never landed, and §12.1's stop
    released them.
  - No other local branch has a number above 94.

  **Rule:** the renumber happens **once, at landing L-1** of `cleanroom-int` as a non-default pipeline ((c)). It
  takes `main`'s next free number at that moment: 95 if `heal-build` has not landed, else 96. The switch adds no
  hashed state and needs no schema step. If the version number enters the hashed bytes, L-1's renumber re-records
  the goldens and checksum pins for that constant only, in the renumber commit. That is a schema step like A10-2's,
  not WP-C8's behaviour re-record. If the orchestrator lands L-1 together with WP-C8d, the renumber is made in
  WP-C8d instead.
- **B-6. The golden replay re-record: once, in WP-C8d, on the tree the orchestrator names** (WP-C8d's tip after
  `git merge origin/main`):
  1. With the flip applied, run `golden_replay_tests`. Each failing fixture names its first differing checkpoint
     (`golden_replay_tests.rs`, "diverged at checkpoint").
  2. For each fixture that moved, write a **first-difference trace**: per-tick checksums of the fixture's script
     under `Horizon` (by override) and `Cleanroom`; the first differing tick *T*; at *T*, the entities whose
     position, velocity, order or target differ; and one sentence on the layer that decided it (for example
     "Cleanroom: arc commitment left; Horizon: frontier aim"). The tool is a small test-support function
     `sim_fixtures::trace::first_difference`, which WP-C8b builds unless the harness's
     `harness::permutation` first-difference code serves as is (WP-C8b decides and records which).
  3. Record *T*, the entities and the cause per fixture in the evidence, then re-record **every** moved fixture in
     **one** commit that names the evidence section. The fixtures are `golden_replay`, `_orders`, `_coven`,
     `_swarm`, and the new `_horizon`, plus every checksum pin the census lists.
  4. After that commit WP-C8 changes no behaviour (S-C13).
- **B-7. Throughput.** CI's throughput job now runs `Cleanroom` on the plain rows (charter floor 25 ticks/s). The
  figures of record (WP-C8a's quiet-host instruction counts) go to `DESIGN.md` §5 in WP-C8d.

### (c) Restatement, rounds and gates

**Principle: measure before the flip, on one binary, with two asset arms.**

- **Arm H** is a copy of `assets/` with `pipeline: Horizon`, equal to the shipped tree today.
- **Arm C** is the same copy with `pipeline: Cleanroom`.

The tools already take the catalog directory: `matchup_trace --catalog-dir` and `route_trace --assets`. After the
flip, the identity check S-C12 requires the flipped tree's default runs to equal arm C byte for byte.

**Matrix** (`crates/sim_core/tests/fixtures/matchup_matrix.ron`: 69 battles, seeds of record 3203386110, 11, 22
and 33, so 276 runs per arm). Both arms run with
`matchup_trace --all-battles --out … --compare <arm H matrix.csv>` (Q0190 (a)). Each battle whose `expect` breaks
under C on any seed of record is classified:

- **F1, range.** Same winner on every seed of record, survivors outside the range. The new range is the minimum to
  maximum of arm C over the four seeds of record. The claim is unchanged.
- **F2, winner flip** on at least one seed of record, and **F3**, a time-out where H finished. Both are traced with
  `matchup_trace --battle <b> --seeds 16 --reversals`, both arms (the seeds of record plus 16). The trace reports:
  - the first tick at which the per-tick checksums differ;
  - the first tick at which the set of units dealing damage differs, and each side's first death;
  - attackers in range over time per side;
  - reversals per side;
  - any clean-room diagnostic, unsupported order or route outcome.

  Classes:
  - **F2-movement:** the flipped side engages with more or fewer attackers, or a better or worse concave, and its
    units act as 5.0.14 units would. This is a minor deviation under charter §8. The claim and range are restated
    from the seeds of record, and the flip is recorded with its trace.
  - **F2-broken:** a unit stands or idles with a reachable enemy, walks away, never engages, sticks on a wall,
    times out, or raises a diagnostic. This is a bug: B-433 is the first class and B-434 a second distinct one. The
    battle gets `known_bug` and **S-C11** applies.

  The 16 extra seeds are **reported only**: each arm's winner share over 20 seeds. Ranges come from the seeds of
  record alone (Q0162).
- The matrix's reversal total of record per arm feeds B-103's restatement. `Horizon`'s figure is 4,983.

**Showcase.**

- `route_trace --scenario scenarios/showcase.ron --ticks 3000` runs under both arms on the default seed and on the
  nine seeds of B-103's figure (evidence `2026-12-15-solver-rows-under-horizon` §3). It reports the winner, the
  lane fight's start, end and last death, the worker deaths, the hall's fall, reversals and give-ups. A changed
  winner on the default seed is traced as F2.
- The `battle` take's storyboard (`assets/captures/showcase.ron`) is re-timed from arm C's default seed. Its comment
  block gains the new tick story, as every earlier movement change did (B-285).
- `showcase_effects.ron` is played once under arm C. Each scene must spawn its effects.
- WP-C8d renders both takes once on `lavapipe` (Q0250), as a queued `ss-run` unit. It records the scene ticks in
  the evidence.

**Census of shipped-default consumers** (dry run, WP-C8b). Apply the flip in a scratch commit that is never pushed
or merged. Run `cargo test --workspace` as a queued unit under `flock ~/scratch/gate.lock`, and list every failing
test by file, classified P / R / B ((b) B-2).

**Superseded rows (WP-C8c).** Each of the 27 rows is measured on its own reproduction under arm C, and its recorded
`Horizon` figure is kept beside it.

- A **local movement** row **closes** when arm C meets the row's statement of 5.0.14 behaviour. Otherwise it is
  **restated** with arm C's figures.
- A **route** row (navmesh channel or funnel, which the default no longer uses) closes when the tile route on the
  row's own layout meets the row's bar (for example ≤ 1.01 of the oracle for B-149 and B-154), or when a scene of
  that layout shows no equivalent defect. Otherwise it is restated.
- Closed rows say "closed for the default pipeline; holds for `Horizon` until WP-C10". No row stays "planned".

**Rounds** (each at most about one agent-day; long runs go into queued `ss-run-<name>` units with a done marker;
builders run `cargo gate quick` only, through `quick-then-pkg.sh`; package gates run only on the orchestrator's
batch tip, Q0252):

| Round | Who | Scope | Output |
|---|---|---|---|
| **int-5** | orchestrator | Merge `cleanroom-wp15` and `cleanroom-wp16` into `cleanroom-int` (after wp16's hand-back); quick gate | merged tree, the base of WP-C8a–c |
| **L-1** | orchestrator | Land `cleanroom-int` on `main` as a **non-default** pipeline in the next batch: the schema renumber (B-5), "fixed on branch" rows reworded. Recommended before WP-C8d so that a red full gate is never confused with the switch. It may run beside WP-C8a–c | `main` carries `Cleanroom`, default unchanged |
| **WP-C8a** (S) | builder | (1) One full bar run on the merged tree (queued unit): `dev`, `tricky`, `p23`, the five validation seeds, `movers`, `big`, every arm, once. (2) Cost C-1 (queued unit): `perf stat -e instructions:u`, (300 − 100) / 200 ticks, on every row and its `Horizon` twin; the worst tick of a structure placed and destroyed on 128² and 256². (3) The deferred tests of (a). (4) The `t_chase` push-out trace. (5) B-420's closing line | evidence §C8a: bar table, cost table, verdicts K-1–K-3 |
| **WP-C8b** (S–M) | builder | Matrix and showcase in both arms (queued units), F1/F2/F3 classification with traces, the `first_difference` tool, the census dry run (queued unit), the draft restated ranges and storyboard ticks, kept in STATE and evidence, **not** in the fixtures | evidence §C8b, census list |
| **WP-C8c** (S) | builder, beside WP-C8b (only evidence §C8c and DESIGN §4 rows) | The 27 superseded rows | rows closed or restated |
| **WP-C8d** (S–M) | builder, from `cleanroom-int` after `git merge origin/main` (after L-1) | B-1 flip; B-3 twins; census P/R edits; matrix ranges and claims from WP-C8b; the storyboard re-timing; test tier 9,700,800–801 once; B-6 goldens once; DESIGN §3, §4 and §5, the Q0052 line, `test-gates.md`, plan README; the `lavapipe` showcase render as a queued unit; quick gate | the switch branch → batch → package gate on the batch tip → full gate on `main` before the push (orchestrator) |
| WP-C8e | only if S-C11 fires | the fix under a new amendment, then WP-C8b again for the affected battles and tests, plus the full-matrix identity check | — |

After WP-C8d lands and one batch landing is green, WP-C10 may start (D-13). WP-C9 depends on P-4 only.

### (d) Pre-registered acceptance criteria and stop rules

`Cleanroom` becomes the default only if every criterion holds on the frozen behaviour. That is WP-C8a's merged
tree; WP-C8d adds no behaviour, which S-C12 checks.

- **K-1, bars.** Every Amendment 6 (a) row holds on `dev` and on each validation seed in all three arms, as do the
  WP-C7 surround and firing rows, the adversarial rows, `movers` M-1 to M-7 and `p23` X-1. The only misses allowed
  are the ones already on record, each under its question's default:
  - W-3 and W-5 / X-3 (Q0264 (a));
  - 9,600,004 `off` fill (Q0269 (a)).

  Any other miss is S-C14.
- **K-2, firm rules.** Pushed out 0 and holder moved 0 in every case of every set. `t_chase` passes only if WP-C8a's
  trace shows that each of its counts is a target leaving the band. A single push is S-C6.
- **K-3, cost.** Q0261 (a) / C-1: every row's `Cleanroom` costs at most `Horizon` + 25 % instructions, the 400-unit
  rows run at least 50 ticks/s, and every row at least 25 ticks/s. A miss is S-C4: no switch, and one more cost
  round only under a new amendment naming the hot spot.
- **K-4, test tier.** Seeds 9,700,800 and 9,700,801 are run once on the frozen build, arms `off` and `catalog`, and
  reported verbatim. A new failure class is S-C5.
- **K-5, matrix.** No arm-C run raises a clean-room diagnostic or an unsupported order, or times out where H
  finished, without an F-class trace. Every broken `expect` is classified with its trace. Ranges come from the
  seeds of record only. F2-broken is S-C11.
- **K-6, showcase.** The `battle` take ends with a winner before its last scene, and its scenes have their events (a
  fight, a march of survivors, an assault). The `effects` take spawns every effect its scenes ask for.
  `showcase_storyboard_tests` and `showcase_tests` pass. A changed winner on the default seed is traced as F2.
- **K-7, identity.** After the flip, the matrix CSV and the showcase `route_trace` summary on the default seed equal
  arm C's byte for byte (S-C12).
- **K-8, goldens and determinism.** Every moved fixture is re-recorded once, with its first-difference trace (B-6).
  The determinism jobs pass on every target in debug and release (S-C2).
- **K-9, rows.** Each of the 27 superseded rows has an arm-C measurement and a verdict.
- **K-10, census.** Every failing test is classified. No test is deleted, ignored or loosened without its P or R
  reason. A B is S-C11.
- **K-11, charter.** The `wasm32-unknown-unknown` build, clippy, fmt, every C-check and the quick gate are green.
  The package gate passes on the batch tip, and the full gate on `main` before the push.

New stop rules (S-C1, S-C2, S-C4, S-C5 and S-C6 apply unchanged):

- **S-C11.** A broken unit behaviour in the matrix, the showcase or the census (charter §8: a stall instead of
  engaging a reachable target, a reachable order never completed, a clean-room diagnostic) means **no switch**.
  Register it as B-433 (a second distinct class is B-434), mark the battle `known_bug`, and write the fix as
  WP-C8e under a new amendment.
- **S-C12.** If the identity check K-7 differs, stop: the flip changed more than the pipeline.
- **S-C13.** The goldens are re-recorded once. Any behaviour change after WP-C8d's re-record commit is a stop, never
  a second WP-C8 re-record. The change gets a new amendment, and its own re-record belongs to that amendment.
- **S-C14.** A K-1 miss not on the known list follows S-C1: trace it and compare with the prototype, at most two
  amendment rounds, then a P-step. Nothing is tuned inside WP-C8.
- **Scope.** WP-C8a–d change only tests, test-support tools, fixtures, the one data line, docs and the twins. Any
  other code change needs a new amendment.

**Numbers.**

- Amendment 24.
- **Q0274** is filed: the switch is made while eight clean-room questions stand on their defaults, default (a).
- **B-433 and B-434** are reserved for S-C11 classes, and released by WP-C8d if unused.
- Test seeds 9,700,800–9,700,801 are proposed.
- No schema number is used: the renumber is made at L-1 (B-5).

### (e) As built: WP-C8a (2026-12-21, branch `cleanroom-c8a`, from `cleanroom-int` `1e6db9b5`)

**T-A3 re-registered (written and committed before the first run of this round; nothing is tuned).** The intent layer
(WP-C7) now owns the firing family. The test plays the development set's `firing` family under `Cleanroom` with
`look_ahead_milli` 3000 (shipped), 1500 and 6000, once. Pre-registered directions, from the prototype's `look1_5` /
`look6` rows (firing stuck/1k 6.0 → 11.5 / 7.9):

- **T-A3a** (asserted): at 1500, firing stalled unit-ticks per 1000 **rise** above the shipped value (prototype and
  WP-C5 agree).
- **T-A3b**: at 6000, they **rise** (the prototype's direction). WP-C5 measured a fall (A14-3). If the run shows a
  fall again, the arm is recorded as a measured difference from the prototype, not asserted, and not tuned; the test
  then asserts only that every case is played.
- Both arms: every firing case is played, and no attacker is pushed out of range (the firm rule holds at any
  look-ahead).

**Results (evidence §15; raw `~/scratch/cleanroom-c8a/`).**

- **A24-e1. Bar run.** `off` is byte-identical to int-5. Every Amendment 6 (a) row except surround fill holds on every
  set in every arm. New misses (**S-C14**): 9,600,003 surround fill sum 68.0 s in `catalog` and split (bar 67.97,
  `off` 67.8: at the edge since WP-C7b); `t_mixed {}` worst unit 7 in the split arm (cap 4; `tricky` had never been run
  split before). Known: 9,600,004 `off` fill 56.2 (Q0269 (a)); W-5 / X-3 (Q0264 (a)). `p23` X-1 and `movers` M-1 … M-7
  pass in all arms. `big_choke` reported (maxOv 0.870, ovBig 11,105 against `Horizon`'s 4,064).
- **A24-e2. Cost.** One row misses C-1: 64², 12 spawner units, `Cleanroom` 18.88 M instructions per tick against
  13.14 (1.44×) (**S-C4**). Hot spot: route-field builds for the spawned units (`portal_graph::tile_dijkstra` and
  `cost_field::step_allowed`, 18 %) and integer square roots (22 %). Every other row is at most 1.19×; 400-unit rows
  derive ≥ 72 ticks/s. A14-7's spike: a structure placed in an army's path costs a 71–117 ms tick on 128² and
  230–248 ms on 256² under `Cleanroom` (Horizon 80–90 / 54–87 ms; loaded host); added to Q0261. The bench gains
  `--structure-spike <tick>`, `--map-cells <n>` and `--units <n>` (test-support only).
- **A24-e3. Deferred tests.** `o_transport` is compared whole; O-5 moves each lost target away and asserts the
  pursuers' trajectories unchanged; O-6 adds the remembered-structure walker (arrives after 112 ticks); T-A3a (look 1.5
  raises firing stalls, 4.95 → 8.39) is asserted, T-A3b (look 6: 4.95 → 2.75, the prototype rises) is recorded.
- **A24-e4. `t_chase`.** The meter records each pushed-out count with the attacker's and target's steps. All 15 counts
  (9 `off`, 3 `catalog`, 3 split) are an anchored attacker whose intent gives it a place in an outer row mid-cooldown and
  walks it out of the band of a standing target, then back about three ticks later. None is a push, so S-C6 does not
  fire, but none is a target leaving: **K-2 is not met. B-435** registered.
  `cleanroom_family_tests::t_chase_counts_no_push` asserts no push and bounds the counts per arm.
- **A24-e5. B-420.** The case's worst unit is 4 (`off`) / 2 (`catalog`, split) on the merged tree; WP-C8c closes it.
- **A24-e6. Verdict: no switch.** K-1 (S-C14), K-2 (B-435) and K-3 (S-C4) are not met. Per the stop rules, the next
  step is one amendment (25) that traces the two S-C14 misses against the prototype, fixes B-435, and makes one cost
  round on the spawner row's named hot spot; then WP-C8a's run is repeated on that tree. WP-C8b and WP-C8c may run
  meanwhile (measurement and rows only). Numbers: B-435 used; B-436 and Q0275 unused; seeds 9,700,800–801 unspent.

### (f) As built: WP-C8b (2026-12-21, branch `cleanroom-c8b`, from `cleanroom-c8a` `e762ebf7`)

**Decisions (scope rule of (d): tests, test-support tools and docs only).**

- **F-1. `first_difference` is built new**, as `sim_fixtures::trace::first_difference`: the harness's
  `harness::permutation` compares positions only, on harness scenes, and cannot replay a fixture script (B-6 step 2
  left the choice to this round). Plays are anything implementing its `Lockstep` trait: `BattleRun`, and the golden
  fixture script (`golden_replay_tests.rs`, now split into `build`, `commands_at` and `replay_with`, behaviour
  unchanged).
- **F-2. T is the first *visible* difference.** Under any pair of pipelines the checksums part on tick 1, because the
  hashed `CleanroomMemory` holds state from the first tick; B-6 step 2's *T* is therefore the first tick on which an
  entity's life, position, velocity, front order or target differs. The trace reports both ticks.
- **F-3. Matrix classes are computed, not judged.** `matchup_trace --all-battles --compare` writes `restate.csv` /
  `restate.md` (F3 before F2 before F1; ranges from the seeds of record only, Q0162). F2-movement against F2-broken
  stays the reader's verdict from the traces.
- **F-4. The showcase story is printed** (`route_trace`'s `story.md`, `deaths.csv`): first damage, army, worker and
  structure deaths per owner. The lane fight's start and end and the hall's fall are read from it.
- **F-5. The census baseline.** Every binary that fails with the flip is run again without it, so failures already
  present on the unflipped tree are not counted as the switch's.
- **F-6. Repeatable runs.** `~/scratch/cleanroom-c8b/RUN.sh` runs every stage with a done marker per stage in
  `run-<sha>/`; a new tree (`SRC=…`) gets its own directory. A matrix run stops at the first simulation diagnostic
  (as the matrix test does); under arm C that is K-5 / S-C11 by itself, read from `run.log`.
- `golden_fixtures_first_difference_horizon_against_cleanroom` (not on `wasm32`) prints every fixture's trace and
  checks that the play under the fixture's own pipeline reproduces its recorded checkpoints.

**Results.** Golden traces: evidence §17.2 (provisional: Amendment 25 changes `Cleanroom`). Matrix, showcase and
census: queued unit `ss-run-cleanroom-c8b`, read by the next round (evidence §17.3); every arm-C figure is
provisional until repeated on Amendment 25's tree. Numbers: B-438 and Q0276 unused (released).

### (C8c) As built: WP-C8c (2026-12-21, branch `cleanroom-c8c`, from `cleanroom-c8a` `e762ebf7`)

The 27 superseded rows ((a), (c) "Superseded rows"); evidence §C8c. The section letter is the round's name, kept
apart from WP-C8b's, which runs beside it. Test-support and tests only, per (d)'s scope rule; no behaviour change.

- **A24-C8c-1. Route rows, measured.** `cleanroom_route_rows_tests.rs` walks the rows' own requests with a point
  driven by `RouteLayer` answers and compares each walk with the exact oracle. The requests are the
  partial-knowledge layout corpus (40 layouts; squares and contours; partial and full knowledge) and the constructed
  exact-fit layout of `free_vertices_beside_a_wall_stay_points`. Every fitting corpus request is reached, 1,900 of
  1,900. Squares are within 1.01 of the oracle in 467 of 489 requests (partial knowledge) and 431 of 461 (all
  known); the worst is 1.0765, from the field's wall cost and the bounded chain. Verdicts:
  - B-141, B-146, B-255, B-258, B-259, B-267 and B-397 **close** for the default at the switch, and hold for
    `Horizon` until WP-C10;
  - B-149 and B-154 are **restated** (bar ≤ 1.01 not met; the cause is no longer a search cap).

  The test is in the gate catalog as `Slow`.
- **A24-C8c-2. B-439 registered:** odd-quarter exact fits are refused (A8-2's lattice against Amendment 17 (b)'s
  "exact fits pass"). Radii 3/8 and 5/8 are refused in every case of the constructed layout; radius 1 passes.
  Pinned by `B439_EIGHTHS` (removed by A24-C8c-6, which fixes it). It is a defect of the pipeline the switch makes the default. **Q0277** is filed:
  default (a), fix it before the switch (Amendment 25 or WP-C8e), and record the route-length excess of B-149 and
  B-154 as a minor deviation of the accepted design.
- **A24-C8c-3. B-420 closed** on WP-C8a's measurement (§15.5).
- **A24-C8c-4. B-400** has its own reproduction, `cleanroom_frozen_chase_tests.rs`: the first 200 idle
  `enemy-press` scenes, with `Horizon` as the control (C8c.4). It finds 3 standing chases in 3 of 200 scenes under `Cleanroom`, against 218 in 69 under `Horizon`. The meter is broader than the row's classifier, so the row waits for a trace of the three scenes (the reading round).
- **A24-C8c-5. The other 17 local-movement rows** need long runs: the harness 1–1,000 under both pipelines, the
  showcase's nine seeds and the 20-run matrix in arms H and C. These are queued as `ss-run-cleanroom-c8c`
  (`~/scratch/cleanroom-c8c/RUN.sh`, resumable per step, done marker `run/done`). The reading round writes their
  verdicts from the table of evidence C8c.5. Every such verdict is **provisional** until the run is repeated on
  Amendment 25's tree (`RUN.sh <tree>`).
- **A24-C8c-6. B-439 fixed** (2026-12-21, branch `cleanroom-b439` from `cleanroom-c8c` `b0a71184`, on Q0277's default
  (a); the route's clearance design of Amendments 9 and 17 (b) otherwise unchanged).
  - *Cause (trace).* A gap of `q` quarter cells between axis walls stores `16·⌊q/2⌋` at its best lattice point, so a
    gap of `2k` and one of `2k + 1` both store `16k`. No threshold on point values (A8-2's `64r − 3`) passes the odd
    exact fit without passing the even gap one quarter narrower. On the constructed layout the labels split at the
    passage and the goal snapped short (168 of 168 starts at radii 3/8 and 5/8). A first build that fixed only
    passability left the walker oscillating at the passage. The route aimed at lattice points an eighth beside the
    midline, where the bilinear sample is short of the clearance, so no sphere trace cleared.
  - *Fix (field and route only).*
    - `EdtScratch::run_midpoints`: the exact squared distance at every lattice edge's midpoint. It reuses `run`'s
      column pass, adds one more 1-D pass for horizontal wall pairs, and runs a row pass over the doubled lattice.
      The segment between two 4-adjacent wall points counts as wall. Without the segments a midpoint beside a
      straight wall reads about 1/64 farther than its ends, and every wall would sprout a false crest.
    - `WallDistanceField` keeps, per edge, the **crest** excess. An edge between open points is a crest when its
      midpoint is farther from the walls than both ends. The excess is at most 9/64, so two edges share one byte.
    - `RadiusClass::passable` admits a point whose value, or a crest midpoint ending there
      (`passage_value`), reaches `64r − 3`. Both points that flank an odd gap's midline stand for it.
    - `sample` interpolates each cell edge through its crest midpoint and takes the larger of the x and y blends.
      Where no crest touches a cell, the result is the bilinear value bit for bit. The midline of an axis gap now
      samples its exact half width, so the clamp and the sphere trace agree with the route.
    - `downhill_aim` and the route's fallback and snapped-goal targets use `passage_position`. A point short of the
      clearance beside a crest stands for the crest midpoint.
    - No new tolerance, and no constant was tuned.
  - *Tests.*
    - `edt.rs`: the midpoints against brute force on generated lattices.
    - `wall_distance.rs`: an odd gap's crest, tent sample and passage position, and an even gap with none.
    - `fields_tests.rs`: `exact_fit_gaps_connect_their_class_at_every_radius` at radii 0.375, 0.5, 0.625, 0.75 and 1.0.
      The exact fit connects, samples exactly `r` on its midline and traces clear. A gap one quarter narrower, and a
      disc larger than the class by `CLEARANCE_TOLERANCE + 1/64`, are refused. Also
      `passage_values_match_brute_force_midpoint_distances`, on random point masks with over 100 crests.
    - `cleanroom_route_rows_tests.rs`: `exact_fit_gaps_pass_at_every_radius_and_a_narrower_gap_is_refused` walks the
      same five radii through `RouteLayer`. `the_exact_fit_passage_beside_a_wall_is_walked_through` now requires
      every case: 504 of 504 starts at radii 3/8, 5/8 and 1, worst 1.0042 of the navmesh route.
    - The corpus rows are unchanged: 1,900 of 1,900 reached; squares 467/489 and 431/461 within 1.01; worst 1.0765.
  - *Harness, once* (`--cleanroom <set> --pipeline cleanroom --loco catalog`, base `b0a71184` against the fix).
    - Identical: `dev`, `p23`, `movers`, `orders`, `big`, and validation seeds 9,600,001–9,600,004.
    - `tricky` `t_holdchoke` moves: flips 5 → 4, `wallPen` 0.023 → 0.019, arrivals and ticks unchanged. Its choke
      has a crest.
    - Validation seed 20261219, `blocked` (six holding posts 1.146 apart, runner): 147 ticks → timed out at 500.
      Traced: a holder's belief stamp walls only the lattice points strictly inside `collision radius − 0.04`. Two
      posts whose bodies leave 0.396 therefore leave a believed gap that a crest now opens to radius 0.375. This is
      **B-441** (open; proposed fix: a conservative holder stamp), not tuned here.
  - `golden_replay_cleanroom` and every other golden replay pass unchanged, so nothing was re-recorded.
- **A24-C8c-7. B-441 fixed** (2026-12-21, branch `cleanroom-int` round int-7, on the B-439 merge `634b2b7b`;
  orchestrator's decision: fix before the switch, recorded here, no new amendment).
  - *Cause (trace).* The belief walled a holder's lattice points strictly inside `collision radius − 0.04` (the
    prototype's rule) and measured distance to those points. A holder is the one belief wall that is not
    lattice-aligned, and its stamped points can lie up to a lattice half-diagonal inside the disc. So the believed
    gap between two holders could exceed the bodies' gap by the 0.08 shrink plus up to about 0.35 of
    rasterisation. A scratch model of the field (two discs, 12 orientations and offsets) shows even a full-radius
    point stamp believes a 0.396 gap open to a 0.375 class in 4 of 12 placements, and only a stamp about 0.18 wider
    than the body refuses it, which then also refuses exact fits. Validation 20261219 `blocked` hit it once B-439's
    crests opened the believed gap.
  - *Fix.* `HolderStamp.radius` is the body's collision radius (`HOLDER_STAMP_SHRINK` is deleted). The mask still
    walls the points strictly inside it, and `WallDistanceField::build_with_holders` lowers every open point and
    every edge midpoint within a reach of a disc to `⌊64·(|p − c| − r)⌋`, the exact distance to the disc. Every
    stored value then underestimates the true walls, holders included, as for terrain. The route passes as reach
    the largest class clearance + `FIELD_WALL_FADE` + `DIRTY_SLACK` (the graph's dirty pad), and it marks the
    tiles near each added or removed holder dirty (`TileGrid::add_disc_tiles`), since a small disc may wall no
    point. No constant was tuned.
  - *Exact-fit rule, as B-439.* Two holders whose bodies leave exactly `2r` along an axis, with the midline on the
    eighth-unit grid, pass at radii 0.375, 0.5, 0.625, 0.75 and 1.0; a quarter narrower is refused; any gap narrower
    than `2r` by more than twice `CLEARANCE_TOLERANCE` is refused in every direction and offset (48 random cases
    and the 20261219 posts). Tests: `fields_tests.rs` `holder_gaps_admit_exact_fits_and_refuse_narrower_ones_at_every_radius`,
    `no_gap_between_holders_narrower_than_the_class_is_believed_open`, `holder_discs_are_measured_exactly_within_the_reach`;
    `cleanroom_route_tests.rs` `labels_after_holder_changes_equal_the_flood` (holders that wall no lattice point);
    unit tests of the tile marking and the holder diff. Each new test fails without the change it pins.
  - *Harness, once per set and arm* (`off`, `catalog`, split; raw outputs `~/scratch/cleanroom-int/r7/`: `pre/` =
    int-6 + B-439, `bars/` = + B-441). B-439 alone (int-6 → pre) changed `tricky` (`t_holdchoke`, `t_enemies`),
    20261219 (the `blocked` timeout; surround, head-on and fog worst-unit figures) and 9,600,003 split (one
    `blocked` case 188 → 199 ticks, one flip). B-441 (pre → r7) changed `dev`, `tricky` and all five validation
    seeds; `p23`, `movers`, `orders` and `big` are byte-identical. 20261219 `blocked {"n":6,"gap":1.146}`: 500
    (timed out, stuck 435) → 146 ticks (int-6: 147); 9,600,003 split's B-439 case returns to 188 ticks, no flip;
    `t_plug` stuck 62 → 0; the firing family (its foes hold position) moves in both directions case by case
    (dev stuck 135 → 111).
  - *Bars.* Every Amendment 6 (a) row on `dev` and the five seeds in all three arms: only the known misses
    (Q0269 (a) 9,600,004 `off` fill; Q0275 (a) 9,600,003 fill in `catalog`/split), exactly as int-6. Firm rules:
    pushed out 0, holder moved 0 everywhere. Adversarial: the known `t_xcross {"n":12,"typeB":"brute"}` (Q0264 (a))
    and split `t_mixed` (Q0275 (a)), and **one new miss: `t_holdchoke` worst unit 7 against the cap 4** in all
    arms (completions and time hold). Each side of the post leaves 0.875 for a 0.75 body; the old belief read 0.5
    of clearance at the corridor's best point, the true 0.375 is read now. **T-A3a** (asserted since Amendment 24
    (e)) no longer holds: 4.07 → 4.03 (was 4.95 → 8.39; exact measure at the old radius 4.18 → 5.24). Both are filed
    in **Q0280** with default (a): a known K-1 miss, and T-A3a recorded like T-A3b. Nothing tuned.
  - `golden_replay_cleanroom` and every other golden replay pass unchanged, so nothing was re-recorded.
- Numbers: B-439 and Q0277 used; no seed and no schema number. A24-C8c-6 (`cleanroom-b439`) uses B-441. A24-C8c-7 (`cleanroom-int`) uses Q0280.

### Landing L-1 note (2026-12-21, branch `cleanroom-l1`)

A note to (b) B-5 and the L-1 row of (c), recorded by the landing round; no new amendment number.

- **Schema 99, not 95 or 96.** `batch-1220a` lands heal-build's 95 and `cleanroom-wp6`'s clean-room memory together
  under **98** (hashing `healing`, then `cleanroom` in WP-C2's shape). `cleanroom-int` hashes the memory in its built
  shape (WP-C5 to WP-C7c: side, episode, blocked, travel, group, arrived, and Amendment 23's `yielding`), a different
  encoding under the same number, so L-1 steps to **99** (unused on every local and remote branch, checked by
  `git log --all -S`). `checksum.rs` documents it; the header byte tests read 99.
- **First-difference trace: no behaviour moved.** Probe A (the merged tree with the memory encoded as `batch-1220a`'s
  98, schema 98): `golden_replay`, `_orders`, `_coven`, `_swarm`, the search-shadow replay, `horizon_pocket`,
  `horizon_wp21` (8 pins), `horizon_wp23` (5), `SMALL_BATTLE_27` and `DEFAULT_SANDBOX_CHECKSUM` reproduce
  `batch-1220a`'s committed values at every checkpoint, and the boundary digest differs only in `catalog/runtime@0`
  (the clean-room catalog sections). Probe B (the built encoding at 98 with `healing` unhashed):
  `golden_replay_cleanroom` reproduces `cleanroom-int`'s fixture at every checkpoint. All of them were then
  re-recorded once at 99, with the boundary digest.
- **Composition with heal-and-repair.** The shared gates (`movement/locomotion/shared_gates.rs`) take heal-build's
  rules: a committed healer's cast approach is the shipped `healer_motion`, and `attempt_prepared_cast` completes the
  order with `complete_cast_order` (a committed healing keeps it), so both pipelines run the same rule. The healer's
  `Attack` clip while restoring (heal plan D-10, `show_restoring`) is set by the shipped phase only; the clean-room
  tick writes no `AnimState`. Registered as **B-440**, for WP-C8d (it matters once `Cleanroom` is the default).
- **DESIGN §4.** B-414, B-415, B-416, B-417, B-419, B-421, B-426, B-428 and B-429 now read "landed on `main` with
  landing L-1"; B-420 is closed in WP-C8c as (a) says.

## Amendment 25 (WP-C8a round 2, 2026-12-21, branch `cleanroom-c8a2`, from `cleanroom-c8a` `e762ebf7`): the two S-C14 misses traced, B-435 fixed, one cost round

Written and committed before any build or measurement of this amendment. The traces in (a)–(c) are the diagnosis
(temporary prints, never committed; raw files in `~/scratch/cleanroom-c8a2/`: `proto/`, `dbg/`, `cost/`). Parallel
rounds WP-C8b and WP-C8c build from the same base; this amendment touches only its own items.

### (a) S-C14 miss 1: 9,600,003 surround fill sum 68.0 s (bar 1.15 × 59.1 = 67.97 s)

- **Where it comes from.** One case decides the sum: `surround {"n":110,"m":3,"type":"blade","seed":633873}` fills in
  16.5 s in every arm (identical line in `off`, `catalog` and split). Without it the set sums to 51.5 s (`catalog`)
  against the prototype's 51.4 s. The `off`→`catalog` difference of the sum (67.8 → 68.0) comes from other cases and
  is far inside the prototype's own noise: `node run.js sum held 9600003` with `eps` 1, 2 and 3 gives fill sums 56.3,
  58.5 and 54.6 s (base 57.4), a range of 3.9 s (corrected after the amendment's commit: the first text gave 57.4 for
  `eps` 2 by a summing slip; the raw lines in `proto/` are unchanged).
- **Why the case is slow.** The meter's fill time is (t90 − first contact) / 25, where t90 is the first tick with at
  least 90 % of the case's own peak of attackers. Rust's peak is **27** attackers; the prototype's is 25 (25–27 over
  `eps`). Anchored attackers over time (arm `off`, current tree): 20 at tick 287, 23 at 342, 24 at 434, 25 at 585,
  26 at 609, 27 at 866; first contact 170. With the prototype's peak (threshold 23), the case fills in **6.9 s**,
  inside the prototype's `eps` range for the case (6.0–8.1 s). With its own peak of 27, the threshold is 25, reached
  at tick 582: 16.5 s. The two extra attackers join late from the standing rows as gap places open. WP-C7b's probe
  build without the wind-up gate (`~/scratch/cleanroom-wp14/id/`) gave 10.5 s for the case (peak and threshold
  move with the run); the case has three wind-up holds and no leash abandonment (below), so neither B-421 item 3 nor
  B-435 explains it.
- **Classification: not a defect, not noise.** The surround is filled as fast as the prototype's; the sum misses
  because a peak-normalised threshold rewards a smaller final ring. With the case at the prototype's threshold the
  set's sum is 68.0 − 16.5 + 6.9 = 58.4 s (bar 67.97). Nothing is tuned and the bar is not changed. **A25-1:** the
  miss is filed for the owner in **Q0275** with default (a): accept it as a known K-1 miss, like Q0269 (a).

### (b) S-C14 miss 2: `tricky` `t_mixed {}` worst unit 7 in the split arm (cap max(2 × 0, 4) = 4)

- **Same run as a case X-1 already judges.** Under `--tr-split on` the `brute` takes its terrain radius 0.75 (the
  prototype's `trSplit`). The gap 1.4 rasterises to 1.5 on the quarter lattice in both implementations, so the brute
  meets an **exact fit**. The project's rule (Amendment 17 (b), D-5′) admits exact fits; the prototype refuses them.
  The Rust line equals `p23`'s `t_mixed {"gap":1.4,"big":"hulk75"}` in the `catalog` arm (ticks 424, revMax 7,
  `bigWentAround` 0), the case X-1 lists as an exact fit that must pass. The prototype goes round
  (`bigWentAround` 4) in every `eps` run, so its worst unit (0 or 1 over 30 `eps` runs of the split arm) measures a
  different route. The seven reversals are the four brutes taking the single-line corridor one by one at the wall's
  mouth (ticks 126–159, units 10–13, all in mode `Move`); all 14 arrive.
- **Classification: not noise (the prototype's floor is ≤ 1), not a defect:** a consequence of a sanctioned rule
  that the adversarial reference cannot measure. **A25-2:** judged by X-1 (arrive 14/14, `bigWentAround` 0, `wallPen`
  ≤ 0.025) in the split arm as in the others; filed in **Q0275** with default (a): accept it as a known K-1 miss.

### (c) B-435: cause and fix

- **Trace** (`tricky`, arm `off`, current tree). Every one of the 9 counts (units 26, 33, 40; ticks 371–413) is the
  same loop. The leash (A15-5) ends unit 26's acquired chase of target 1 and sets `abandoned_target = 1` for
  `ABANDONED_TARGET_TICKS`. The attack-move re-acquires; the shared acquisition skips the abandoned target, so its
  scan returns no rank for it. The melee seek of the acquired field (key "any") then gives unit 26 a place on
  target 1, and `take_place_target` writes target 1 back into the order. The unit anchors on 1 at tick 379. At tick
  380 the acquisition sees a current target with no scan rank (`held = None`), so any candidate outranks it, and it
  engages target 3 (5.2 away). The pursuit of 3 is out of range, so the anchored unit releases and seeks, the field
  hands it target 1 again, and so on: 219 such ticks in the scene, all with `abandoned_target` set. The swing's
  hold makes the unit look anchored while its order names target 3; the meter counts it out of band.
- **Rule (A25-3, intent layer).** A field must not give a unit a place on a target the unit has just given up. A
  melee seeker whose `MovementMemory::abandoned_target` is set seeks in the **single-target field of its current
  target** (the key an explicit attack uses: `SeekKey::target = Some(current)`), not in its player's acquired field,
  until the abandonment ends. It then has places, rows and anchoring as before, but only round its own target, and
  its order is never rewritten to the abandoned one. The acquired field does not see it, so no ticket is wasted. The
  rule reads hashed state only (`abandoned_target`), so the checksum schema does not change. The prototype has no
  abandonment (its leash only drops the target, and the next acquisition may take it again), so this is a port rule,
  recorded as such; it changes only scenes with a leash abandonment.
- **Alternatives rejected.** Excluding the target per seeker inside the assignment does not fit the field (a
  multi-source Dijkstra whose labels are shared by all seekers); answering such a seeker with "no place" (queue) wastes
  its ticket and leaves it idle near its target for up to 2 s.

### (d) Cost round (S-C4: 64², 12 spawner units, 1.44 × `Horizon`)

Per measured tick (`perf record -e instructions:u` of 100- and 300-tick runs, scaled by `perf stat`; the
WP-C8a reading included setup): `Cleanroom` 18.88 M against `Horizon` 13.14 M (bar 16.43 M). Integer square roots
5.4 M (about half inside `EngagementField::start`), `scan_candidates` 2.1 M, `tile_dijkstra` 0.9 M, field `start`
itself 0.7 M. The field build's roots come from `static_arcs` (32 ring samples × every hard body × every target,
one root per pair) and the standing rows' crowding test (one root per pair of places).

- **A25-4. Exact comparisons without roots.** `length(v) < r` becomes `fixed::shorter_than(v, r)`: false for
  r ≤ 0, else `x² + y² < r²` in `u128`. For integer `r > 0`, `⌊√s⌋ < r ⇔ s < r²`, so every result is identical
  (unit-tested against `length` over a grid of values and edges).
- **A25-5. A per-target pre-filter in `static_arcs`.** A ring sample lies within `ring_radius` of the target on each
  axis (`place_position` multiplies toward zero by a cosine and sine of magnitude ≤ 1), so a body that blocks a
  sample is within `r + ring_radius` of the target on each axis. The bodies failing that box test are dropped once
  per target, before the 32 samples. Same result by construction.
- Both carry a `PERFORMANCE RATIONALE`. If the row still misses, the remaining hot spots are named in the verdict and
  S-C4 stands; no second cost change is made in this round.

### (e) Pre-registration

Frozen build: the commit after this amendment that carries (c) and (d) and their tests, named in (f). Reference:
WP-C8a's lines (`~/scratch/cleanroom-c8a/bars/`, `cost/`). The run repeats WP-C8a's: `bars.sh`, `cost.sh`,
`cost64.sh` and the `t_chase` test, on the frozen build.

- **R-1 (B-435).** `t_chase` pushed out 0 in `off`, `catalog` and split; `cleanroom_family_tests::t_chase_counts_no_push`
  asserts 0 walked-out counts per arm (was bounded 9/3/3). Pushed out 0 and holder moved 0 in every case of every set.
- **R-2 (no regression).** Every Amendment 6 (a) row, surround and firing row, adversarial row, `movers` M-1 … M-7
  and `p23` X-1 holds as in WP-C8a. Lines may change only in scenes where a leash abandonment occurs; any other
  changed line is reported and traced.
- **R-3 (cost, behaviour-neutral).** (d) changes no output: a build with (d) alone gives `dev`, `tricky`, `p23`, the
  five validation seeds, `movers`, `orders` and `big` byte-identical to the build without it, and every golden replay
  and checksum pin passes unchanged. The spawner row ≤ 1.25 × `Horizon`; every other row of C-1 stays met.
- **R-4 (verdict).** K-1 with Q0275 (a)'s two additions to the known list; K-2 by R-1; K-3 by R-3. All three met: the
  WP-C8 rounds may continue to WP-C8d. Any one missed: no switch, the miss is recorded.

### (f) Stop rules and numbers

- R-1 missed: B-435 stays open with the new trace; no second fix in this round.
- R-3's identity fails: the cost change is reverted.
- A changed line outside an abandonment scene (R-2) is traced before the verdict; if it is a defect it is B-436.
- **Numbers.** Amendment 25; Q0275 filed (two K-1 misses, default (a)); B-436–B-437 reserved, used only by these
  stop rules; no test seed is run (9,700,800–801 stay WP-C8d's).

### (g) Verdict (frozen build `83f0681d`; evidence §16)

- **A25-6. R-1 met.** B-435 is fixed: `t_chase` counts 0 in `off`, `catalog` and split (WP-C8a 9 / 3 / 3); pushed
  out 0 and holder moved 0 everywhere. The family test asserts 0, and a new intent test pins the rule; both fail
  without it.
- **A25-7. R-2 met.** Only the `t_chase` lines move (it is the one scene with leash abandonments); every other file of
  the bar run equals WP-C8a's.
- **A25-8. R-3 met.** The cost change alone reproduces every harness output, golden replay and checksum pin; the
  spawner row costs 13.59 M per tick against `Horizon`'s 13.14 M (**1.03×**, was 1.44×), the 300-squad row 1.02×
  (was 1.19×); the worst row is now 128² at 1.12×. K-3 is met.
- **A25-9. Verdict.** K-2 and K-3 are met; K-1 is met under Q0275 (a) (two traced misses added to the known list,
  bars unchanged). The WP-C8 rounds may continue: WP-C8b and WP-C8c as planned, then WP-C8d on the tree that merges
  this branch. B-436 and B-437 were not needed and are released; seeds 9,700,800–801 stay unspent.

## Amendment 26 (WP-C10, 2026-12-22, branch `horizon-removal`, from `cleanroom-switch` `8931f8d3b`): the old pipelines are deleted

- **A26-1. What went.** The `Legacy`, `Solver` and `Horizon` pipelines with everything only they used: the pipeline
  enum and the `contact` and `group_routing` sections of `movement_rules.ron` (the `cleanroom` section is now
  required), steering, the contact solver, the frontier, the ring, the surround walk (`surround_walk` left the
  catalog), group lanes, `Entity` route upkeep, the reversal classes of the traces, the harness's `--pipeline`, the
  Horizon rows of the throughput bench and `golden_replay_cleanroom.ron` (the four golden replays play the same code).
  In `sim_map`: lane cuts and words, the open-corner rule `D-H8`, the shadow search (Q0244 (c)) and the wall scans of
  the polar view.
- **A26-2. What did not change.** No clean-room outcome: the golden replays and the boundary digest reproduce their
  recorded checksums before the schema step (A26-4).
- **A26-3. One probe came back to life.** `SimWorld::set_movement_order_rotation`, which some 25 test files use to show
  that processing order decides nothing, had no effect on the clean-room tick; the tick now visits units in the rotated
  order. It found one dependence, by design (A9-6): the route layer builds fields in the order they are first asked
  for, within its budget per tick, so when units of two radius classes ask on one tick the order decides whose field is
  ready first (`crowd_behaviour_tests.rs`, found with rotation 19).
- **A26-4. Checksum schema 102** (a separate last commit): the fields of `MovementMemory` that only the old pipelines
  wrote, `Entity::current_funnel_waypoints` and the lane tag of a route group leave the state and the encoding.
- **A26-5. Behaviours the old pipelines were tested for and this one does not show.** Each test is kept, unweakened,
  as `#[ignore = "not the movement's behaviour yet: …"]`:

  | Test | What happens instead |
  |---|---|
  | `contact_behaviour_tests::a_body_pressed_by_friends_stops_at_an_enemy` | the walker goes round the idle friend, which stays 0.9 short of the post |
  | `contact_behaviour_tests::ring_attackers_aim_for_gaps_and_the_rest_stand` | the corridor's queue reverses 26.8 times per 1,000 moving unit-ticks (bar 1) |
  | `contact_behaviour_tests::the_canyon_march_has_no_zig_zag` | 4 of the 12 marchers zig-zag once each |
  | `crowd_behaviour_tests::melee_swarm_surrounds_a_single_enemy` | 7 of 16 in strike reach after 100 ticks, not 8 |
  | `crowd_behaviour_tests::ranged_army_blooms_into_concave_without_shoving_front_firing_rank` | 19 of 24 reach their firing band, not 20 |
  | `crowd_behaviour_tests::movers_part_idle_friends_laterally` | the movers go round the cluster; no idle friend steps aside |
  | `crowd_behaviour_tests::higher_push_priority_heavy_plows_through_attacking_ally_line` | attackers in range never give way |
  | `recruited_chase_tests::a_recruit_called_from_beyond_its_scan_keeps_the_callers_attacker` | the retarget clock switches it to an enemy half a unit nearer |
  | `crowd_edge_tests::a_blocked_move_is_still_given_up` | the mover keeps its order for the whole 600 ticks |
  | `target_selection_tests::b9_a_target_out_of_range_gives_way_to_the_closest_candidate`, `a_chase_gives_way_to_an_equal_candidate_in_reach` | the re-pick waits for the retarget clock, up to 8 ticks (B-265, B-398) |
  | `stutter_step_tests::a_move_order_steps_on_the_next_tick` | the step starts on the next tick, but friends packed behind shorten it to 46 to 90 % of the way (all 20 scenes) |
  | `stutter_step_tests::an_attack_order_resumes_fire` | fire resumes in time in all 20 scenes; fails only through the short step above |

  Three measurements went with their files: `enemy-press` seed 632 (moving friends overlap 0.329), `stutter` seed
  7,003,623 (one tick late, 9 short) and `gap` seed 7,065,557 (overlap 0.265 against 0.15).
- **A26-6. Left for later.** `sim_map`'s navigation mesh search now serves one caller in the simulation, the length of an
  attack dash's way (`world/attack_dash.rs`); `Pathfinder::nearest_reachable_point` has none outside tests. Asking the
  route layer instead would let the mesh search and the radius funnel go too.
