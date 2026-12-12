# Blueprint: Melee Reach to Structures Whose Shape Is Smaller Than Their Cells (B-348)

A melee unit ordered to attack the **Nydus Worm** analogue (`tunnel_maw_dome`) walks towards it, stops about 4.8 world
units from its centre and gives the order up without striking once (**B-348**). The same happens against the **Spore
Crawler** analogue (`spore_spire_dome`), and against both rows' Nocturne Coven twins (`shadow_maw`,
`gargoyle_perch`). Ranged attackers, the Ultralisk analogue and the workers hit all four normally. In StarCraft II
5.0.14 every melee unit attacks a Nydus Worm and a Spore Crawler.

The data is right. Each of these rows has a pathing **shape** that is much smaller than its placement **cells**:
- the Worm: a box of half-extent 1 (chamfer 0.5) inside 3×3 cells, engine radius 1.125;
- the Spore Crawler: a box of half-extent 0.5 (chamfer 0.25) inside 2×2 cells, engine radius 0.875.

A unit touching the shape is always within melee reach, because the radius covers the shape (plan
`2026-11-18-contour-footprints` D-10). The fault is in the chase. When the chase asks for a new route, the route
search cannot end inside the structure. It falls back to **the centre of the nearest reachable cell**, and then checks
whether that cell centre lies within the weapon's band. For a 3×3 or 2×2 row whose shape fills its cells, the nearest
cell centre is within reach. For these four rows it is not (2.0 against 1.6 for a Zergling at the Worm), so the chase
is abandoned. The space between the cell centre and the shape is walkable, but nothing walks into it.

This plan adds one more step to the end of that fallback chain. If the cell-centre point lies outside the band, and
the target is a placed structure, the chase walks to its **contact point**: the point one terrain radius out from the
structure's outline, seen from the reachable point. This is the rule workers already use to touch mineral fields
(plan `2026-11-20-resource-footprints` D-7). Every chase that does not reach the old give-up runs exactly as before.

A full plan is required (charter §6): this changes movement code shared with the Horizon trials, and battle outcomes
change wherever a melee unit attacks one of these rows.
- No hashed field is added, and the checksum format does not change (§6). This plan takes no schema number.
- One bug row is restated (B-348). No new bug numbers and no owner questions are needed (§13, §15).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-11 on branch `plan-b348`,
cut from `nydus-wp2` at `5ee54f1f`. That commit registers B-348, and the Worm row exists only on that branch until
the Nydus package merges. Code was read from that tree, which is `origin/main` `f7b38c25` plus the Nydus WP0–WP3
commits (checksum schema 87 provisional).
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule; B-348 is such a difference | §2, D-1 |
| Charter §3.3 / C5: no hardcoded identities | Followed. The rule asks whether the target is a placed structure, which is a map fact. It names no row and reads no `UnitTypeId` | D-2 |
| Charter §2.4: no production function over 100 lines | `reroute_pursuit` gains one call; the new step lives in its own module | D-3, §12 |
| Q0002: scoping is the agent's call, if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162 and owner 2026-11-20: no fitting to test sets | Followed. The rule has no constant: the step beyond the terrain radius is one Q16 unit, the same as `economy::contact_goal` | D-2, §7 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Read. No matrix battle, Horizon harness family or Horizon pin places a structure (§8) | §8 |
| Owner rules on contact: allies nudge attackers only within their weapon band; Hold Position never moves; enemies never push | Untouched. The rule changes only where a chaser walks. A held unit does not chase (P-8) | D-5 |
| Survey existing algorithms before inventing one | Done. The contact goal is `economy::contact_goal`'s (resource-footprints D-7), moved to `sim_map` and reused | D-2, D-4 |
| Q0052 (sanctioned deviations) | Read; none concerns melee reach or chase routing | — |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0204–0211) | Read 2026-12-11. Q0204 (an attack-mover giving up behind its own rank) is about the stall rule against units and is not touched here; none of the others concerns this plan | — |
| Ordering | Built **after** the Nydus package lands on `main`, because the Worm row exists only there. It reads the Horizon plan's chase code; Amendments 30–38 on `main` and the trial branch `hz-wp88` do not edit `reroute_pursuit` (§9) | §9, §11 |

---

## 1. Summary

| | Today | After this plan |
|---|---|---|
| A chase whose re-route falls back to a cell centre within the weapon's band | Walks to the cell centre | Unchanged |
| A chase whose fallback cell centre is **outside** the band, or whose nearest reachable cell is its own, against a **placed structure** | Given up (`PursuitAbandoned`); the target is ignored for `ABANDONED_TARGET_TICKS` | The chase walks to the structure's contact point if a straight disc segment reaches it and it lies within the band (D-2); otherwise it is given up as today |
| The same against a unit target (enemy-press pockets, units behind cliffs) | Given up | Unchanged |
| Melee against the Worm, the Spore Crawler and their twins | Never strikes (§3) | Strikes from contact, as in 5.0.14 |
| `economy::nearest_on_outline` | Private to `economy` | Moved, unchanged, to `sim_map::PlacedFootprint::nearest_outline_point`; harvest legs are byte-identical |
| Hashed state, checksum schema | — | None added; no schema number |
| Worlds that move | — | None of the pinned worlds by construction, unless the WP0 counter finds a structure chase that is given up today (§8) |
| Size | — | S: one module of about 80 lines, one moved helper, one call site, one test file, records |

---

## 2. What StarCraft II does

Tags: **[DATA]** SC2GameData 5.0.14, extracted under `~/scratch/combat_wp3_data/<layer>/`; **[COMM]** community or
editor sources; **[INF]** an inference of this plan. "liberty UnitData:9149" means that file, line 9149.

### 2.1 Sources

| # | Source | What it says |
|---|---|---|
| M1 | liberty UnitData:9135–9152 (`NydusCanal`) | `Radius 1` (:9149), `Footprint` and `PlacementFootprint` `Footprint3x3IgnoreCreepContour` (:9151–9152) [DATA] |
| M2 | liberty UnitData:8735–8752 (`SporeCrawler`) | `Radius 0.875` (:8749), `Footprint Footprint2x2Contour2` (:8751), `PlacementFootprint Footprint2x2Creep2` (:8752) [DATA] |
| M3 | Plan `2026-12-09-nydus-network` evidence R-3; plan `2026-11-18-structure-radius` §2.1 S2 (`FootprintData.xml` at `5444e12f13`) | The Worm's `Shape` offsets are (±1, ±0.5) and (±0.5, ±1), a bounding radius of 1.1181. `2x2Contour2`'s shape is ±0.5 cut by 0.25, a bounding radius of 0.559. The `Place` layers are 3×3 and 2×2 [DATA] |
| M4 | Plan `2026-11-18-structure-radius` §2.2 and S3 (BurnySc2 `data.json`, read live from 5.0.14) | The engine radius is `max(Radius, ⌈16·Shape.Radius⌉/16)`: the Worm 1.125 and the Spore Crawler 0.875 [DATA, live] |
| M5 | Same plan, S4 (python-sc2 `target_in_range`) and S5 (SC2Mapster [Data/Weapons/Legacy](https://sc2mapster.wiki.gg/wiki/Data/Weapons/Legacy), mirrored at `~/scratch/sc2-wiki/sc2mapster/pages/Data__Weapons__Legacy.wikitext:223`, "Use Range To Center") | A weapon reaches when the centre distance is at most `range + attacker radius + target radius`, structures included [COMM] |
| M6 | liberty WeaponData:150–158 (`PsiBlades`, the Zealot's) | `Range 0.1` and `Options Melee 1`: a melee weapon reaches 0.1 beyond the two radii [DATA] |
| M7 | Plan `2026-11-18-contour-footprints` §2.2 and D-10 | Units collide with a structure's `Shape`, not its cells. Our loader requires `radius² ≥` the shape's farthest vertex, so a unit touching the shape is within `radius + r` of the centre and a melee weapon always connects [DATA, INF] |
| M8 | starcraft-fandom mirror `Nydus_worm`, `Spore_crawler` (secondary) | Both are ordinary targets of every ground attacker. Neither text names an exception for melee [COMM] |

### 2.2 The rules that follow

1. **Melee range to a structure is measured edge to edge by the engine radius** (M4–M6). Our weapon readers already
   do this (`combat::is_in_weapon_range`, `pursuit_band`). No range rule changes here.
2. **A unit touching the shape is in melee reach** (M7). For the Worm, a Zergling-sized body (`t = r = 0.375`) touching
   a face is 1.375 from the centre. Its band is 1.125 + 0.375 + 0.1 = 1.6, so it reaches. For the Spore Crawler the
   same body is 0.875 from the centre against a band of 1.35.
3. **The chase ends at the target's body, not at a cell** [INF]. 5.0.14's path to an attack target ends when the unit
   is in range. No source describes an intermediate point at a cell centre: the cell grid is a placement layer (M1–M3),
   and the mover meets the `Shape`. Our fallback to a cell centre is a property of our route search
   (`sim_map::navmesh::search::nearest_reachable_point`, "the centre of the reachable cell nearest the goal cell").
   It is right for a move order, which needs one deterministic point for every unit of a region. It is wrong as the
   last word on whether a melee chase can reach a body.

### 2.3 Census: which shipped rows have a shape smaller than their cells

The census script `~/scratch/plan-b348/census.py` reads `structures.ron` and `units.ron`. For each of the 52 structure
rows and each of the 9 shipped melee weapons (6 attackers and 3 worker weapons), it computes:
- the nearest cell centre, within three rings, where the attacker's terrain disc clears the shape (the point
  `nearest_reachable_point` can return);
- the attacker's band `R + r + range`.

The Coven twins copy footprint, shape and radius from their source rows (`faction_derivations.ron` overrides only
names, prompts and ids; **verify** in WP0 against the loaded catalog).

| Row (twin) | Cells | Shape (hw, hh, c) | R | Nearest fitting cell centre: Zergling, Zealot, Dark Templar, Baneling, Broodling (t 0.375) / workers (t 0.3125) / Ultralisk (t 0.75) | Band: Zergling, Dark Templar, Broodling 0.1; Zealot 0.1; Baneling 0.25; worker 0.2; Ultralisk 1.0 | Fails for |
|---|---|---|---:|---|---|---|
| Nydus Worm `tunnel_maw_dome` (`shadow_maw`) | 3×3 | (1, 1, 0.5) | 1.125 | 2.0 / 1.414 (inner corner) / 2.0 | 1.6, 1.725, 1.75, 1.7, 3.125 | every non-worker melee except the Ultralisk |
| Spore Crawler `spore_spire_dome` (`gargoyle_perch`) | 2×2 | (0.5, 0.5, 0.25) | 0.875 | 1.581 / 1.581 / 1.581 | 1.35, 1.475, 1.5, 1.45, 2.875 | every melee except the Ultralisk, workers included |
| The other 50 rows | — | the shape fills its cells to within a chamfer | — | at most the band | — | none |

The full table is `~/scratch/plan-b348/census.txt`. The second row is a new finding of this plan. It has the same
cause and the same fix as the first, so it joins B-348 rather than taking its own number (§15).

---

## 3. Diagnosis (on `nydus-wp2` `5ee54f1f`, read from the code and probed)

### 3.1 The probe

`~/scratch/plan-b348/zz_probe_b348.rs` is a copy of `nydus_emergence_tests.rs`'s field with one probe added. It was
run in release, the logs are `probe.log` and `probe2.log`, and it was never committed. On a flat 64×64 map, an enemy
is spawned at 5.5 from the structure's centre, from the north, the north-east and the east, and given an explicit
`AttackTarget`. The probe runs 400 updates and records strikes, the kill, and the tick and distance at which the order
queue empties.

| Attacker | Worm | Spore Crawler | Barracks, Supply Depot, Pylon, Spine Crawler (controls) |
|---|---|---|---|
| Zergling | 0 strikes; order lost at ticks 2–17, at 4.80–4.85 | order lost at ticks 9–24, at 4.20–4.36 | strikes; order kept |
| Zealot | 0 strikes; lost at 4.11–4.15 | lost at 3.57–3.63 | strikes; order kept |
| Baneling | 0 strikes; lost at 4.38–4.43 | lost at 3.78–3.92 | bursts on the target |
| SCV | 13–14 strikes (reaches the inner corner cell, 1.414) | lost at 4.06–4.16 | — |
| Ultralisk | kills it (8 strikes, ticks 142–158) | kills it | — |
| Hydralisk (ranged) | 25–26 strikes | kills it | — |

The Spore Crawler probe's life drops come from off-creep decay, not from the attackers.

### 3.2 The path to the give-up

Under the `Horizon` pipeline (`MotionDraft::chase`, `locomotion.rs`), a ground chase with no route re-routes before
it steps:
- when `wall_within_horizon` finds a constraint within the look-ahead,
- and `first_leg_disc_blocked` finds the straight leg to the goal blocked.

The goal is the target's centre, inside the structure's shape, so once the shape enters the look-ahead the leg is
always blocked. That is about 3 units before contact for a Zergling, which is why the probe loses the order far out.

`reroute_pursuit` then calls `search_route`:
1. The exact goal fails (`InvalidGoal` or `NoPathFound`).
2. `nearest_reachable_point` returns the centre of the nearest reachable cell where the disc fits.
3. The route to it is `RouteSearch::Retargeted(reachable, path)`.
4. `reroute_pursuit` keeps that path only if `within_distance(reachable, pursuit.target_pos, pursuit.max)`.
   Otherwise, and on `RouteSearch::Blocked`, it calls `abandon_pursuit`.

For the four rows the fitting cell centre lies beyond the band (§2.3), so the chase is given up on its first
re-route. The same path runs after a refused step (`refused && self.ground && self.cooled_down`), so the legacy
`Solver` pipeline gives up too, only later.

A second branch has the same flaw. `nearest_reachable_point` returns `None` when the nearest reachable cell is the
unit's **own** cell, and `search_route` reports that as `Blocked`. A Zergling standing on a ring cell of the Worm
(2.0 from its centre) therefore gives the chase up even though a straight step of 0.6 would bring it into reach.

### 3.3 Restating the B-348 row

The registered text says the Worm's "whole 3×3 cell footprint is blocked". That is not the cause. The mesh is cut by
the contour (contour-footprints D-4, D-5), and the SCV of §3.1 stands inside the cells at the inner corner. The cells
are only `OCCUPIED_BY_STRUCTURE` for placement and `economy::cell_is_walkable`. WP0 restates the row with the cause
of §3.2 and the four rows of §2.3.

### 3.4 What is not at fault

- **Acquisition** (`target_acquisition.rs`) measures reach by the engine radius and picks these rows normally. After
  a give-up it skips them for `ABANDONED_TARGET_TICKS`, then picks them again and gives up again. That cycle goes away
  with the fix.
- **The weapon cycle** (`combat_resolution.rs`) strikes whenever the band holds (the Ultralisk and SCV rows of §3.1).
- **Contact** (`settle_on_terrain`, the contour mesh) lets a body reach the shape.
- **The Horizon frontier ring** (`frontier.rs`, `engagement_ring_radius`) is not reached: the give-up happens first.

---

## 4. Design decisions

### D-1. Where the rule lives: the end of the chase's re-route

The rule is a third step at the end of `reroute_pursuit`, after the two that exist:

> exact goal → centre of the nearest reachable cell → **the target structure's contact point**.

It acts only where the code today calls `abandon_pursuit` from `reroute_pursuit`, and only for a target that is a
placed structure (`GameMap::structures().get(&target)`). It runs in these cases:
- (a) `RouteSearch::Retargeted(reachable, path)` with `reachable` outside the band;
- (b) `RouteSearch::Blocked` while the unit stands in a cell next to the structure's cells (the case of §3.2).

**Why the end of the chain, and not a new goal for every structure chase (rejected alternative A3 below):**
- Every chase that reaches its band from a cell centre keeps its exact behaviour. That covers every structure in
  every pinned world (§8) and every Horizon trial baseline (§9).
- The rule then has one job: to replace a give-up that 5.0.14 does not make.
- Byte identity for everything else follows by construction, not by measurement (P-3).

### D-2. The contact point

The target is placed structure `s`, with outline `O = s.footprint()` (`PlacedStructure::footprint`, a
`PlacedFootprint`), centre `c` and engine radius `R`. The chaser's terrain radius is `t` (`policy.terrain_radius()`).
The **start** `p` is:
- in case (a), `reachable`;
- in case (b), the unit's own position.

Then:

```text
n = O.nearest_outline_point(p)               // the nearest point of the outline to p (moved helper, D-4)
u = normalize(p − n)                          // SimVec2::normalize_or_zero
if u == 0: no contact point                   // p lies on the outline: never true for a placed disc
q = n + u · (t + ε),   ε = 1 Q16 unit (2⁻¹⁶)  // one step beyond touching, as economy::contact_goal
```

`q` is accepted when both of these hold:
1. **In band:** `within_distance(q, pursuit.target_pos, pursuit.max)`, exact on `i128` as today's check.
2. **Reachable:** `probe_permits(map, pathfinder, policy, p, q)`. The terrain disc's straight segment from `p` to `q`
   is clear of terrain and of every structure's shape, the target's included (`movement/contact.rs`, the same test
   a route's final snap to its goal uses).

When `q` is accepted:
- the route becomes `path.waypoints` followed by `q` in case (a), or `[q]` in case (b);
- it is adopted through `MotionProposal::adopt_route`, exactly as a found route is;
- `progress_best` is reset as for a detour.

Otherwise `abandon_pursuit` runs as today.

**The guarantee (why it is always in band when it is reachable).** By M7 and the loader rule (contour-footprints D-10),
`|n − c| ≤ shape bounding radius ≤ R`. So `|q − c| ≤ R + t + ε`. The catalog invariant `t ≤ r` (inner-radius plan)
gives `|q − c| ≤ R + r + ε`, and this is at most the band `R + r + range` whenever `range ≥ ε`. Every shipped weapon
has range ≥ 0.1. WP1 asserts the inequality for every shipped row and weapon (P-2) rather than relying on that.

**Why the nearest outline point to `p`, not to the chaser:**
- `p` is the reachable point the search already chose. Seen from it, the nearest point of the body is on the near
  side, so the segment `p → q` is short (at most about 0.6 for the four rows) and straight.
- Seen from the chaser, the nearest point could lie on a face that only a detour reaches.

**Fixed point.** `q` depends only on `p`, `O`, `t` and `ε`. `p` is deterministic: the cached `ReachCache` point, or
the position. Every unit of a region that shares `reachable` and `t` gets the same `q`, as with cell centres.

### D-3. Code shape (`crates/sim_core/src/movement/structure_reach.rs`, new)

```rust
/// The point beside `structure`'s outline, seen from `from`, where a chaser of terrain radius `t` touches it
/// (plan `2026-12-11-melee-reach-to-small-structures` D-2), if a straight disc segment reaches it.
pub(super) fn structure_contact_point(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    policy: MotionPolicy,
    structure: &PlacedStructure,
    from: SimVec2,
) -> Result<Option<SimVec2>, MovementMathError>;
```

- `reroute_pursuit` (locomotion.rs) changes in one place: `_ => self.abandon_pursuit(..)` becomes a call to
  `self.reach_structure_or_abandon(scene, pursuit, retargeted)`. That is a short method next to `reroute_pursuit`.
  It looks up the target in `map.structures()`, picks `p` (D-1 (a), (b)), calls `structure_contact_point`, checks the
  band, and either adopts the route or abandons.
- `RouteSearch::Blocked` stays one variant. Case (b) is recognised in the new method by the unit's own cell lying in
  the structure's cells grown by one cell on every side (a cut-corner cell counts) (`PlacedStructure::top_left`, `width`, `height`; one integer comparison).
  - This needs no new variant in `search_route`, whose other callers are unchanged.
  - **Verify** at WP1 that `Blocked` from a failed retargeted search (the second `find_path_with_vision`) cannot
    reach case (b) with a wrong `p`. It cannot, because case (b) reads only the unit's position, but the test pins it.
- A new `RouteOutcomeKind::ReachedStructureContact { target, point }` is pushed when the step is taken. It is
  diagnostic and unhashed, like `Retargeted`: no checksum encoder reads `route_outcomes` (checked while planning,
  `checksum.rs`, `checksum/`). It is how P-3's counter and the tests see the rule.

The new module carries a `//!` doc stating its responsibility and the guarantee of D-2. It needs no
`PERFORMANCE RATIONALE`: it runs once per give-up, not per tick.

### D-4. Move `nearest_on_outline` to `sim_map`

`economy::nearest_on_outline(shape: &PlacedFootprint, point)` becomes
`sim_map::PlacedFootprint::nearest_outline_point(&self, point: SimVec2) -> SimVec2`. It moves verbatim (same loop,
same tie rule, same arithmetic), with its unit tests, plus two new ones: a point on a chamfer, and a point equidistant
from two edges, where the first edge wins.

`economy::contact_goal` calls the method. Harvest and delivery legs are byte-identical, and WP1 shows it with the
goldens and the harvest tests unchanged (P-3).

One rule now serves two callers, which is the "survey existing algorithms" rule applied:
- `contact_goal` draws in from a ring cell, for a worker touching a node;
- `structure_contact_point` draws in from the search's reachable point, for a chaser touching a structure.

They differ only in where `from` comes from.

### D-5. What does not change

- **Range readers and the band**: unchanged (`pursuit_band`, `is_in_weapon_range`). The rule changes where the chaser
  walks, never when it may strike.
- **Unit targets**: the rule is skipped, and units behind cliffs and in enemy-press pockets are given up as today
  (Horizon §32's route give-ups, P-4).
- **Hold Position**: a held unit has no chase, so it never walks to a contact point (P-8). Allies' nudges, the
  contact solve and enemies' contact are not touched.
- **Leash and stall**: an automatic chase still ends at the leash (`beyond_leash`). A chase that adopts `q` and then
  makes no progress for `STALL_ABANDON_TICKS` is given up by the stall rule as today.
- **Move orders, harvest, build and boarding**: unchanged. Boarding the Worm from a ring cell measures `1.125 + r + 0.5`
  against 2.0 and holds for every shipped cargo unit (P-9).
- **The route search** (`sim_map`): unchanged. Cell centres stay the fallback for every move.

### D-6. Determinism

- All arithmetic is fixed point: `nearest_outline_point` already is; `normalize_or_zero`, `within_distance` and
  `probe_permits` are the chase's own.
- No float and no new collection. The structure is found in a `BTreeMap`.
- The result is independent of movement-order rotation, because the inputs are the unit's own position, its cached
  reachable point and static map state. P-5 checks rotations 0, 1 and 7.

### D-7. Alternatives considered

| # | Alternative | Why not |
|---|---|---|
| A1 | Raise the four rows' `radius` to cover their cells (Worm 2.0, Spore 1.25) | It departs from 5.0.14's engine radius (M4) and lengthens every ranged weapon to and from these rows. Data that is right would become wrong |
| A2 | Shrink the four rows' `footprint` to their shape | 5.0.14's `Place` layers are 3×3 and 2×2 (M1–M3). Placement, creep and the placement grid would all be wrong |
| A3 | Route **every** structure chase to its contact point, not only where the old rule gives up | It is the purer rule, but it changes every structure chase that re-routes today: `golden_replay`'s hall assault, the showcase, the throughput bench's structure scenarios. That costs a restated golden set and a moving baseline under the Horizon trials, for no behaviour 5.0.14 needs. Recorded as F-MR1 (§14) |
| A4 | Make `nearest_reachable_point` search a quarter-cell lattice | It changes every move order's fallback point in every world, which is hashed through routes, and changes the `sim_map` API for a chase-only fault |
| A5 | Accept the cell centre when it is within band **plus** a slop | It is a tuned constant (Q0162). Any slop that rescues the Worm (≥ 0.4) also lets ranged chases stop short |

---

## 5. What is published

Nothing new in `RenderSnapshot` or `PlayerView`. `ReachedStructureContact` is a movement route outcome. It is read
by diagnostics and is not published to the client. Outside `movement/`, `RouteOutcomeKind` is matched in
`sim_fixtures` (`harness/metrics.rs`, `trace/crowd.rs`, `trace/route_groups.rs`, `trace/blocking.rs`) and in six
`sim_core` test files, not in `client` or `client_diagnostics`. Those matches use `matches!` or `if let`, so no arm is
needed. The harness's give-up count (`NoProgress | PursuitAbandoned`, `metrics.rs`) rightly does not count the new
outcome, which replaces a give-up. No harness world places a structure anyway (§8).

---

## 6. Determinism and checksum

- No hashed field. The adopted route lives in `current_funnel_waypoints`, which is already hashed. A world where the
  rule fires therefore changes its checksum through that existing field. That is behaviour, not format.
- No schema number. The provisional 90 stays free for the next plan that hashes something.
- The new `RouteOutcomeKind` variant is not hashed (D-3).
- `wasm32` determinism: the module uses only `sim_types` fixed-point arithmetic and `sim_map` queries already
  compiled for `wasm32-unknown-unknown`.

---

## 7. Acceptance: principled properties (fixed before implementation)

Each property is a test. None of them is a tuned figure.

| # | Property | Test | Bar |
|---|---|---|---|
| P-1 | **Liveness.** Every shipped melee attacker that can target a structure strikes every shipped ground structure row, the Coven twins included, from 8 bearings at 6 cells on a flat field, given an explicit `AttackTarget`. The first strike lands before `STALL_ABANDON_TICKS`, and the order is never given up while the target lives | `melee_structure_reach_tests.rs` (new). It iterates the loaded catalog: `weapon.melee` attackers with the target's attributes in their flags, and dome rows without a creep requirement that the field cannot meet (creep rows on a creep field) | 100 % of (row × attacker × bearing). Today it fails for at least the 4 × 7 cells of §2.3 |
| P-1a | The same with `AttackMove` past the structure: acquisition picks it and the attacker strikes it | same file | 100 % for the four rows of §2.3 |
| P-2 | **Guarantee.** For every shipped row and every shipped weapon with `range ≥ ε`, the contact point from each fitting ring-cell centre is within the band | `structure_reach.rs` unit test over the loaded catalog | every case |
| P-3 | **Nothing else moves.** Every pinned world is byte-identical at every checkpoint: the three goldens (native debug and release, `wasm32-wasip1`), the matrix, the 14 Horizon harness families, the Horizon pins (`horizon_pocket`, `wp21`, `wp23`), `SMALL_BATTLE_27_CHECKSUM`, `DEFAULT_SANDBOX_CHECKSUM` and the showcase storyboard checksums | existing tests unchanged | identical, unless WP0's counter names a world (§8); then that world is restated with a trace of each event |
| P-4 | A unit target the chaser cannot reach is still given up: an enemy behind a cliff, and an enemy-press pocket | `melee_structure_reach_tests.rs` | the order is given up at the same tick as on the base tree |
| P-5 | The P-1 field gives one checksum under movement-order rotations 0, 1 and 7 | same file | identical |
| P-6 | A structure walled off by another structure, or across a cliff, is still given up, not chased forever | same file | given up within `STALL_ABANDON_TICKS` |
| P-7 | Harvest legs are unchanged by the move of `nearest_outline_point` | existing harvest and resource-footprint tests; `golden_replay` | identical |
| P-8 | A Zergling analogue on Hold Position 2.0 from the Worm's centre does not move and does not strike | same file | position unchanged at every tick |
| P-9 | Every shipped unit with `cargo_size > 0` boards the Worm from its ring cells | `nydus` transport tests, extended | boards |
| P-10 | Throughput: `cargo bench -p sim_core --bench throughput` | callgrind on WP3's head against its base | no scenario slower than +0.5 %; all at least real time |

---

## 8. Worlds that move (predicted)

**By construction:** a world can move only where `reroute_pursuit` gave up a chase of a **placed structure** on the
base tree. A static census of the pinned worlds:
- **Matrix, Horizon harness families, Horizon pins:** no world places a structure (`spawn_structure` appears in none
  of `sc2_who_wins_matchup_matrix_tests.rs` and `horizon_*_tests.rs`, and the harness spawns units only). **Cannot
  move.**
- **Goldens:**
  - `golden_replay` places two Command Center analogues;
  - `golden_replay_coven` places the Hatchery analogue (`ancient_tree_dome`) and the Coven's hall (`crypt_citadel`);
  - `golden_replay_orders` places none;
  - none places a row of §2.3.

  Each may move only if a chase of a hall is given up today.
- **Scenarios** (`default_battle`, `showcase`, `showcase_effects`, `skirmish`), the **sandbox** (command, supply,
  production roles), and the **throughput bench**, which places structures (`throughput.rs` `spawn_structure`):
  the same condition.

**WP0 measures it:** a scratch build (never committed) counts, per world, every `reroute_pursuit` give-up whose
target is a placed structure, with tick, unit, target and case (a)/(b). The prediction table goes into the evidence
before WP1:
- a world with zero events is predicted byte-identical, and S-MR1 holds it to that;
- a world with events is predicted to move from the first event's tick. WP3 restates it with each event's trace
  under Q0190 (a). A changed winner is restated, not tuned.

The expected count is zero everywhere: a 5×5 hall's nearest ring cell centre is at most about 3.0 from its centre,
within every melee band against R = 2.75. But a Blocked case (b) beside a hall is possible, so it is measured rather
than assumed.

---

## 9. Ordering and interaction with other work

- **After the Nydus package.** The Worm row (`tunnel_maw_dome`, `shadow_maw`) exists only on `nydus-wp2`. WP1 starts
  on `main` after the Nydus package merges, so P-1 sees the Worm. If the Nydus package is late, WP1 may start on
  `main` without it: P-1 then proves the Spore rows, and the Worm rows join P-1 at the merge (S-MR6).
- **Horizon** (`docs/plans/2026-11-28-unified-crowd-horizon.md`, Amendments 30–38 on `main`, and the trial branches):
  - no amendment on `main` and no trial branch present (`hz-wp81`, `hz-wp88`; the latter adds tests to
    `frontier/pocket.rs` only) edits `reroute_pursuit`, `search_route`, `abandon_pursuit` or the pre-step re-route in
    `chase`;
  - the trial figures that count give-ups (§32's `enemy-press` route give-ups, 17/17/24) are of unit targets, which
    D-1 skips;
  - the Horizon worlds place no structure (§8);
  - so no Horizon trial's baseline or bar moves, and this plan needs no Horizon amendment.

  The next Horizon numbers (Amendment 39, WP92, S-H122, D-H19, evidence §10.56) are not taken. If a Horizon WP lands
  first and edits `chase` or `reroute_pursuit`, S-MR5 applies.
- **Range upgrades plan** (`2026-12-10-weapon-and-ability-range-upgrades` D-3): it introduces one range helper for
  every reader. `pursuit_band` keeps producing `max`, and this plan reads only `pursuit.max`, so the order does not
  matter.
- **Faction construction plan** (schema 88): the Drone analogue walks onto its site by `approach_edge`. That path is
  not touched; `contact_goal`'s move to `sim_map` is a pure refactor (P-7).
- **Cliff movers plan** (schema 89): one mesh per terrain class. `probe_permits` takes the policy, so a cliff walker's
  contact segment is tested on its own mesh (**verify** when both have landed).

---

## 10. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-MR1 | A pinned world moves where WP0's counter found no event | Stop. It is a bug of the build (D-1's scope leaked); find the first differing tick |
| S-MR2 | P-1 fails for any (row, attacker, bearing) after WP1 | Stop and trace that chase. Do not add a margin or a constant (Q0162); amend D-2 with the cause |
| S-MR3 | The fix needs a change outside `reroute_pursuit`, the new module, the moved helper and the outcome enum (for example in the frontier, the contact solve or steering) | Stop; the orchestrator amends this plan |
| S-MR4 | P-10: a throughput scenario slows by more than 0.5 %, or any falls below real time | Stop and report the callgrind diff |
| S-MR5 | A Horizon WP merged first edits `chase`, `reroute_pursuit`, `search_route` or `abandon_pursuit` | Re-read the changed code and amend D-1 to D-3 before WP1 |
| S-MR6 | The Nydus package has not landed when WP1 starts | Build on `main` without the Worm; the orchestrator adds the Worm rows to P-1 at the Nydus merge |
| S-MR7 | A hashed field turns out to be needed | Take the next free schema number on the build tree, re-record goldens for the schema only, record it in As built |

---

## 11. Work packages (commit order)

### WP0: records and the counter (XS; docs and scratch)

- Restate DESIGN.md's B-348 row with the cause of §3.2, the four rows of §2.3 and this plan. This branch already does
  it (§15).
- Check the Coven twins' footprint, shape and radius against the loaded catalog (§2.3 **verify**).
- Build the scratch counter of §8 on the base tree, run every pinned world, and write the prediction table into the
  evidence file `docs/evidence/2026-12-11-melee-reach-to-small-structures.md` §1. Runs longer than 40 minutes go
  through `RUN.sh` and `STATE.md` (common rules).

### WP1: the rule (S; `sim_map`, `sim_core`)

- D-4: `PlacedFootprint::nearest_outline_point`; `economy` calls it.
- D-3: `movement/structure_reach.rs`, `reach_structure_or_abandon`, `RouteOutcomeKind::ReachedStructureContact`.
- Unit tests:
  - the contact point on a face, at a chamfer and at a corner;
  - p on the outline gives `None`;
  - a blocked segment gives `None`;
  - P-2 over the catalog.
- `cargo gate quick` and the movement suites.

### WP2: behaviour tests (S; tests, `crates/gate/suites.ron`)

- `crates/sim_core/tests/melee_structure_reach_tests.rs`: P-1, P-1a, P-4, P-5, P-6, P-8.
- P-9 added to the Nydus transport tests.
- `nydus_emergence_tests.rs`: the doc comment of `the_emerging_worm_is_struck_through_its_bonus_armour` stops citing
  B-348, and a melee twin of that test is added (the Zergling analogue strikes the emerging Worm).
- `suites.ron`: a rule that selects the new file for `movement/structure_reach.rs`, `movement/locomotion.rs` and
  `sim_map/src/footprint.rs`.

### WP3: measurement and records (S)

- P-3 on every pinned world (native debug and release, and `wasm32-wasip1` for the goldens).
- P-10 by callgrind.
- Evidence §2.
- DESIGN.md: B-348 fixed.
- This plan: As built.
- The index row: Done.

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_map/src/footprint.rs` | 1 | `nearest_outline_point` and its tests (moved) |
| `crates/sim_core/src/economy/mod.rs` | 1 | calls the moved helper; the private copy and its tests go |
| `crates/sim_core/src/movement/structure_reach.rs` | 1 | new |
| `crates/sim_core/src/movement/locomotion.rs` | 1 | `reroute_pursuit`'s give-up arm; `reach_structure_or_abandon` |
| `crates/sim_core/src/movement/mod.rs` | 1 | module declaration; `RouteOutcomeKind::ReachedStructureContact` |
| `crates/sim_core/tests/melee_structure_reach_tests.rs` | 2 | new |
| `crates/sim_core/tests/nydus_emergence_tests.rs`, the Nydus transport test file | 2 | doc line, melee twin, P-9 |
| `crates/gate/suites.ron` | 2 | the new rule |
| `DESIGN.md` §4, `docs/plans/README.md`, `docs/evidence/2026-12-11-melee-reach-to-small-structures.md` | 0, 3 | records |

---

## 13. Owner questions

None. The rule restores a 5.0.14 behaviour (M7), adds no constant and moves no pinned world by construction. No
choice in it belongs to the owner.

---

## 14. Out of scope and decisions recorded (Q0002)

- **F-MR1** (A3): route every structure chase to its contact point. Rejected for now (D-1). It can be reopened as its
  own measured change if a trace shows a hall chase walking to a cell centre where 5.0.14 would stand at the face.
- **F-MR2**: move orders and Smart clicks on a structure (not an attack) still end at a cell centre. That is not a
  reach fault: nothing waits on being in band.
- **F-MR3**: `nearest_reachable_point`'s cell-centre lattice (A4).
- **F-MR4**: the B-348 row's original "3×3 blocked" wording described `OCCUPIED_BY_STRUCTURE` cells. Whether a
  structure's placement cells outside its shape should be walkable for units (they are) is not re-examined here.

---

## 15. Bug rows

- **B-348** (restated on this branch): melee units give up the chase of a structure whose shape lies well inside its
  cells. The chase's re-route measures reach at the centre of the nearest reachable cell
  (`reroute_pursuit`), and also gives up from its own ring cell (`Blocked`). Shipped rows: the Nydus Worm and Spore
  Crawler analogues and their Coven twins. Open; this plan.
- No new number is taken. B-359 and later, and Q0213 and later, stay free.

---

## 16. Risks

| Risk | Mitigation |
|---|---|
| Case (b)'s ring test misreads a unit standing inside the cells (in a cut corner) | The ring test uses the cells plus one, inclusive, so a unit inside the cells counts. P-1's bearings include the diagonal, which starts the inner-corner case |
| The contact point is reachable but a friend stands on it | The chase walks there as it would to a cell centre. Contact and Horizon spacing apply; the stall rule ends a chase that never gets there |
| The WP0 counter finds events in `golden_replay` | §8: the world is predicted to move, restated with a trace (Q0190 (a)); the bar is the trace, not identity |
| The moved helper changes a harvest leg | P-7 and `golden_replay` (workers harvest there) catch it; the move is verbatim |

---

## 17. Material (scratch, not committed)

- `~/scratch/plan-b348/census.py`, `census.txt`: the §2.3 census.
- `~/scratch/plan-b348/zz_probe_b348.rs`, `probe.log`, `probe2.log`: the §3.1 probe (release, on `5ee54f1f`).

---

## As built (branch `b348-build`, before the package gate)

Built on `nydus-wp4` `06402829` (the Nydus package's final tree) with `plan-b348` and `origin/main` merged (base
`85fbf2c3`): WP0's records and counter, WP1 `856120a8`, WP2 `6993428c`, WP3 this record. Evidence:
[`2026-12-11-melee-reach-to-small-structures`](../evidence/2026-12-11-melee-reach-to-small-structures.md) §1 and §2.
D-1 to D-7 are built as written. S-MR6 did not apply (the Worm rows were present from WP1); no other stop rule
fired.

- **WP0:** the counter found **no** re-route give-up of a placed-structure chase in any pinned world, test or bench
  scenario on the base tree (evidence §1.2), so every pinned world was predicted byte-identical (§1.3). The Coven
  twins match §2.3 in the loaded catalog.
- **WP3, P-3:** every pinned world is byte-identical on the head (native debug and release, `wasm32-wasip1` for the
  goldens; evidence §2.3). **P-10:** callgrind −0.62 % per tick on the `64x64, 400` row with the same checksum, and
  every native bench scenario at least real time (§2.4).

Departures from §7's test text, decided in WP2:

- **P-1** disarms the target row (an armed Planetary Fortress or Spine Crawler analogue kills the attacker first;
  reach does not depend on the target's weapons), and skips gas extractors (they stand only on a gas node) and rows
  with a cloaking mode (an attacker cannot see them without detection). 7,280 cases; 320 fail on the base tree, all
  on the four rows of §2.3, and none on the head (evidence §2.1).
- **P-1a** takes the attackers whose weapon acquires structures: the Baneling analogues' `acquire_excludes` keep them
  off structures on attack-move, as in 5.0.14.
- **P-4** is the enemy behind a cliff. On both trees the explicit attack on the walled unit is given up on the
  order's update and the attacker never moves (the same checksum after 500 updates), so §7's bar, "given up at the
  same tick as on the base tree", holds and the rule never fires for a unit target; the test pins no strike and no
  contact outcome. That give-up is B-360's (plan `2026-12-11-unreachable-attack-target`, which also corrects this
  plan's first reading of P-4 in its §3.3). P-4's enemy-press pocket is covered by the existing Horizon pins
  (`horizon_pocket`, `wp21`, `wp23`), unchanged under P-3.
- **P-9** covers the Swarm's walkers boarding the Worm; the Coven's twin shares its geometry (§2.3, evidence §1.1).
- **P-10** is measured with the project's one-row callgrind driver (`64x64, 400`) plus the native bench over every
  row, not a callgrind run of every scenario.

Fixed: B-348.

Merged `nydus-wp4` `59fcaa3c` (cloak/Thor at schema 86, Nydus restated at 87) and `origin/main` `afe089df`
(`898b6d09`, `c1467d35`). B-348 takes no schema number: goldens and pins are `nydus-wp4`'s byte for byte and pass in
native release and debug and on `wasm32-wasip1` (evidence §2.6).
