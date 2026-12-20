# Ground-unit movement — design

Status: design phase. Backed by a script prototype in [`tools/prototypes/movement/`](../../../tools/prototypes/movement/) (Node.js, ~700 lines) that was used to
choose between alternatives and to measure every claim marked *measured* below. Claims marked *estimated* or
*not prototyped* were not demonstrated. The literature survey with sources is in [`SURVEY-NOTES.md`](SURVEY-NOTES.md).

## 1. Summary

Five layers, each with one job:

| # | Layer | Job | Established method it follows |
|---|---|---|---|
| 1 | **Route** | "Which way to the goal from here, and how far?" on what the player *believes* the terrain is | Integer cost-to-go fields with a wall-proximity cost (flow-field tiles, Emerson / Supreme Commander 2), line-of-sight shortcut |
| 2 | **Intent** | Orders, target choice, and *distinct stopping places* for saturated goals: a shared engagement field for melee (attack places and standing rows), group destination spots | Attack-slot managers ("kung-fu circle"), multi-source flow fields, formation spots |
| 3 | **Steer** | Pick this tick's direction and speed given bodies nearby | Blocked-direction intervals with side commitment (VFH+ hysteresis, Bug-algorithm leave rule); reportedly what SC2 does ("sight horizon … aim for the gaps") |
| 4 | **Contact** | Resolve overlap by state-based push rules | Position-based projection with inverse-mass weights, fixed pair order |
| 5 | **Terrain clamp** | Units never end a tick inside terrain | Signed wall-distance field |

The three ideas that did most of the work in the prototype:

1. **A saturated goal needs an assignment, not a scramble.** Whenever more units want a place than the place holds
   (a target's perimeter, a single move point), units get distinct positions and the surplus gets standing places.
   Without any assignment, 100 small units on 6 large targets reached 18–29 attackers and kept milling. With
   per-unit reservations 52–57. With places assigned by *walking distance* from one shared field (§3.2) 58, sooner,
   and nobody left shuffling.
2. **An obstacle only blocks a direction if you would reach it before your goal, and a chosen side is kept until you
   are closer to the goal than where the block began.** Both are textbook (truncated velocity obstacle; Bug leave
   condition). Getting either wrong produced orbiting and ping-pong; getting them right removed it.
3. **One layer per obstacle.** If a route already goes round a body, steering must not avoid it again (§3.3). Two
   layers avoiding the same body with different margins was the cause of the worst freezes found.

What the design does **not** solve well is listed in §6 — read that before adopting it.

## 2. Survey (condensed; full table and URLs in SURVEY-NOTES.md)

Confidence: **High** = primary source read; **Medium** = retelling of a primary source or primary data with caveats;
**Low** = community inference.

### 2.1 How StarCraft II does it

| Claim | Confidence |
|---|---|
| Static world is a constrained Delaunay navmesh (terrain + structures), A* over triangles, funnel smoothing | Medium (three retellings of Anhalt's GDC 2011 talk agree; no slides or transcript are public) |
| Mobile units are not in the navmesh: they are a steering problem | Medium |
| Steering is "a variant of Boids coupled with a *sight horizon* analysis: plot all obstacles on the horizon from the unit's view, then aim for the gaps" | Medium (one attendee's notes) |
| Units "push and are pushed by rules such as *idling units always lose*"; movers push idle friends instead of re-pathing | Medium |
| Leash: `AcquireLeashRadius` 21, `AcquireMovementLimit` 21, reset radius 5 | High for the data file (mirror is 5.0.16, not 5.0.14) |
| **Push priority is 10 for almost every unit.** Only Critter (5), one campaign unit (11) and `AlliedPushPriority = 1` on Siege Tank, Thor, Ultralisk, Mothership differ | High for the file. This contradicts the brief's belief that SC2 gives unit types many different priorities |
| Separate unit–unit radius and (often smaller) unit–structure "inner" radius; acceleration 1000 (instant) on almost all army units | Medium |
| Surround is emergent from avoidance, not slot based | Low |
| Pathing uses true map state, not the player's knowledge (no fog replanning) | Low |
| Overlap tolerance while moving, same-direction handling, group stop rule, unreachable-target behaviour, choke handling | **Unknown** — no source found |

### 2.2 Methods per sub-problem, and why chosen or not

| Sub-problem | Candidates | Choice and reason |
|---|---|---|
| Global routing | CDT navmesh + A* + funnel (Demyen & Buro; SC2) · grid A*/HPA*/JPS · flow-field tiles (Emerson) · Continuum Crowds · D* Lite | **Cost-to-go fields on a grid, hierarchical.** One field serves every unit sharing a goal; costs are integers (trivially deterministic); a wall-proximity term bends routes off walls, which funnel paths cannot do (they hug corners by construction — the source of "aimed at the corner"); structures and fog are a bit-grid per player. A navmesh corridor can stand in for the tile graph; the interface in §3.1 is what matters. Continuum Crowds assumes few large groups. D* Lite keeps per-agent search state; plain re-plan on belief change is enough here |
| Local avoidance | Boids blending · RVO/ORCA · social forces · VFH+ · context steering · Tangent-Bug | **Interval steering with commitment (VFH+/Bug family).** ORCA has no notion of pushing or priority, can be infeasible when dense and deadlocks at blocked passages (van den Berg et al.; Game AI Pro 3 ch. 19). Blended forces cancel and oscillate. Intervals give a discrete, explainable choice (left edge / right edge / straight / wait), need one square root per neighbour and no trigonometry |
| Contact | Priority push (Age of Empires) · position-based projection · physics | **Position-based projection, mobility by state.** Unconditionally stable; order dependence is removed by a fixed pair order |
| Melee surround | Explicit slots · emergent via avoidance | **Explicit slots.** Measured: emergent surround fills 3–4× fewer attackers (§7.3). Deviates from what SC2 is *believed* to do (Low confidence) |
| Chokes | Flow fields · density costs · queueing · lanes | **Field with wall cost + speed matching (queueing).** Pedestrian research: pushing harder lowers outflow ("faster-is-slower", Helbing et al. 2000) |
| Determinism | Fixed point, table/CORDIC trig, integer sqrt | §5 |

## 3. Architecture

Per tick, in this order. "Reads/writes" are the data contract of each layer.

```
orders ─► [2 Intent] ─ goal point, mode, want-speed ─► [1 Route] ─ direction, remaining distance
                                                            │
        neighbour snapshot (previous tick) ─► [3 Steer] ─ velocity ─► integrate ─► [4 Contact] ─► [5 Clamp]
```

All decisions (layers 1–3) read the **previous tick's snapshot** of other units, so they are order independent and
could run in parallel. Layers 4–5 are sequential in unit-id order.

### 3.1 Layer 1 — Route

**State (per player):** *belief grid* = static terrain + structures that player has seen + units on Hold Position.
A signed wall-distance field derived from it. Connected-component labels per radius class.

**Query:** `route(unit, goal) → (direction, remaining distance, snapped?)`

1. If the goal is not in the unit's connected component, replace it by the cell of that component nearest to the
   goal (`snapped`). This single rule handles unreachable targets, goals inside rock and plugged corridors.
2. If a straight segment to the goal has clearance ≥ unit radius (sphere-traced on the wall-distance field, bounded
   steps): go straight.
3. Otherwise walk the integer cost-to-go field downhill for a bounded number of cells and aim at the farthest cell
   on that chain still visible with clearance (on-the-fly string pulling).

**Field:** Dijkstra from the goal, 8-connected, step cost 10/14 × (1 + 1.5·k), k falling from 1 at the wall to 0 at
one world unit of clearance. Passable = wall distance ≥ unit radius, so each radius class has its own fields and big
units route around gaps only small units fit (*measured*, `t_mixed`).

**Why Hold Position units are in the belief grid:** they are the one kind of body that is stationary by player
command, so they are routed around like a temporary structure. This turned a concave pocket of holding units from
"never arrives" into "arrives with zero reversals" (*measured*, `t_pocket`). Anchored attackers and enemies are *not*
stamped — two attempts at that made firing lines worse (§7.4).

**Fog:** a structure enters a player's belief when one of that player's units sees it. That bumps the belief
version, which invalidates the player's cached fields; they are rebuilt on demand. Meanwhile units keep moving:
steering and the terrain clamp always use true nearby terrain.

**Production form (*not prototyped*):** the prototype runs a whole-map Dijkstra per goal cell. For real maps:
tiles of 16×16 cells with a portal graph (A* over at most a few hundred nodes), fields computed only inside the
corridor tiles, cached by (belief version, goal cell, radius class), built from a per-tick time budget. A unit whose
field is not ready steers straight at the goal; it never stands still waiting for a path.

### 3.2 Layer 2 — Intent

**Reads:** order, target, own state. **Writes:** mode ∈ {idle, move, attack (anchored), wait}, goal point,
want-speed, slot reservations.

- **Group move:** a compact group keeps its relative offsets. Otherwise the group gets distinct *destination spots*
  on a hexagonal lattice around the goal, far side filled first, lateral order preserved. This removed arrival
  jostling: the three choke development cases went from 327–505 to 280–292 ticks in total, and stalled unit-ticks
  from 110–286 to 1–11 (*measured*).
- **Fallback arrival:** a unit whose goal point is covered by an idle friend it is touching arrives where it stands.
- **Target choice:** nearest enemy in acquisition range; melee units skip targets whose ring has no free slot.
  Auto-acquired chases end 21 units from where they began.
- **Retargeting until the first shot:** a unit that has a target but is not yet attacking repeats the choice every
  8 ticks and switches if another enemy is at least 0.5 nearer (explicit Attack orders never switch). Without this
  the whole column locked onto whichever enemies were nearest at first sight: later arrivals walked along the full
  line, formed second lines, or circled behind the enemy to reach "their" target while nearer enemies stood
  untargeted. With it, over 32 random firing-line cases: reversals 753 → 525, worst unit 51 → 16, cases with units
  still repositioning at the end 3 → 1 (*measured*).
- **Melee: one shared field instead of reservations.** All melee units of one player and size that are looking for
  a fight share an *engagement field*, rebuilt every 8 ticks (after 2 if someone anchored, died, or a target moved
  0.25):
  1. *Attack places.* Per target, K = ⌊π / asin((r + pad)/ρ)⌋ evenly spaced places at radius ρ = R_target + r +
     ½·range, phase fixed at first use; a place is free if no hard body (terrain, enemy, holder, anchored attacker)
     overlaps it. Attackers anchor where they actually stand, which drifts off the even spacing, so when no evenly
     spaced place is free, every angular gap wide enough for one body is offered, packed against its neighbour.
  2. *Walking distance.* A local grid (cell 0.25) around the seekers and their candidate targets is stamped with
     terrain and all hard bodies, and a multi-source Dijkstra from the free places gives every cell its walking
     distance and nearest place. Gaps closed by attackers are simply not walkable, so places behind them attract
     nobody and units flow round the outside by themselves.
  3. *Assignment.* Each place goes to the unit with the shortest walk to it; units that lose out try the remaining
     places in a further round (3 rounds, the last hands out all remaining places nearest-first).
  4. *Standing places.* Units still without a place get one in a second or third row behind the attackers by the
     same procedure, walk there and wait. When an attack place frees up, the next rebuild gives it to whoever is
     nearest, normally the unit standing right behind it.

  A unit walks down its field (with a line-of-sight shortcut on the stamped grid) and anchors when in range and
  within 0.2 of its place. Target choice for auto-acquiring melee units is whatever target the assigned place
  belongs to; explicit Attack orders get a field of their own with only that target.
  This replaced per-unit reservations made at a distance (with take-over, back-off and progress-watchdog rules):
  those reserved far-side places for units that could not reach them and denied them to units standing next to
  them. Measured against that version on the same cases: §7.5.
- **Moving targets:** the final approach aims at the place on the target's predicted position (lead ≤ 1 s). Because
  places are assigned to distinct units, some are sent ahead of a fleeing target and pin it (enemies cannot push
  each other); with nearest-place-for-everyone the whole pack trailed behind it.
- **Ranged units:** no slots; walk towards the target and anchor when in range. The line forms from steering.
- **Unreachable target:** route snaps to the nearest reachable point; on arrival the unit attacks if in range,
  otherwise mode `wait`. The state is latched, so it does not jitter.

### 3.3 Layer 3 — Steer

**Reads:** desired direction and speed, remaining distance, neighbours within look-ahead (3 units), true wall
distance. **Writes:** velocity; per-unit commitment state (side, episode).

**One layer per obstacle.** A body that a route already avoids is *not* an obstacle for steering: Hold Position
units (stamped into the route grid) are skipped by every unit, and all hard bodies are skipped by a melee unit
walking its engagement field. Contact resolution still keeps them apart. Before this rule, route and steering each
tried to avoid the same body with slightly different margins and fought: units flipped sides, tripped the
"trapped" back-off below and froze for seconds in front of a free path (`t_holdchoke`: 21/24 through after 120 s
and 954 reversals for one unit → 24/24 in 11 s and 3 reversals).

Each neighbour is classified by *state*, never by unit identity:

| Neighbour | Treated as |
|---|---|
| Enemy; friend on Hold Position; friend anchored (attacking in range) | **Hard** — walk around, never push |
| Friend idle or waiting | **Soft, pushable** |
| Friend moving the same way (intent directions within 60°), not slower by 15 % | **Follow** — not an obstacle; match its speed when close ahead (never below 30 % speed) |
| Friend moving across or head-on | **Soft**; head-on adds a keep-right bias |

Each hard/soft body contributes the arc of directions it blocks (tangents to its disc inflated by own radius).
Then:

1. **Truncated test.** If the straight run to the goal reaches no body before the goal: go straight.
2. **Walk around if cheap.** Take the union of arcs connected to the desired direction and steer along its nearer
   edge, provided the edge is clear of walls. If only pushable bodies are involved and the detour exceeds about 70°,
   go straight and shoulder through instead.
3. **Hard bodies only:** if the all-bodies detour is not usable, walk around the hard ones and push the soft ones.
4. **Boxed in by hard bodies:** stop.

**Commitment.** A side, once chosen, is kept. For hard bodies the rule is Bug-style: keep the side until the unit is
nearer the goal than where the block began; if it returns to where the block began, or the walls force two side
changes, or it stays boxed for 1.4 s, it is *trapped*: it waits (mode `wait`) for a back-off that doubles each time
(with a small per-id offset so two mirrored units do not retry in step). A group member touching a trapped comrade
of the same order adopts the wait. For soft bodies a short timer suffices.

### 3.4 Layer 4 — Contact

Three Gauss–Seidel passes over overlapping pairs in (id, id) order; each pair is separated along its normal in
proportion to *mobility*:

| Unit state (vs the other) | Mobility |
|---|---|
| Hold Position | 0 — never moved by anyone |
| Enemy pair | 1 if it is itself moving, else 0 — so nobody is ever displaced by an enemy |
| Anchored attacker vs friend | may only **rotate about its target** (range preserved exactly), capped at 0.04/tick when the pusher is not anchored |
| Mover vs idle/waiting friend | mover 0.25, idle 1 — "idle units lose" |
| Other friends | 10 / push priority |

Two moving friends may overlap by 12 % of their radius sum (the contact radius is shrunk); everyone else is exact.

### 3.5 Layer 5 — Terrain clamp, then one pinned pass

Units inside terrain are projected out along the wall-distance gradient. Then one more pair pass in which a unit
the terrain just held back is immovable (its neighbour gives way), and two wall-held units separate only along the
wall tangent. Without this pass a mover walked *through* an idle friend in a one-unit corridor (overlap 0.66 → 0.10,
*measured*, `t_sleeper`). Terrain clamp runs last again: terrain always wins.

## 4. The negotiable product rules — what this design asks for

| Rule | Proposal | Why |
|---|---|---|
| **Overlap** (was ~5 %) | **12 % of radius sum, between two moving friends only**; exact contact otherwise | 0 %: choke flow −15 %, one head-on case deadlocked, 4× more stalled time. 25 %: flow +15 % but units are visibly merged most of the time. Peaks above the allowance still occur (§6) |
| **Push priority** | Keep the per-type number but let **state** decide first (hold > anchored > moving > idle) | It is what gives firm lines and passable idle groups, and it matches SC2's own data, where nearly every unit has priority 10 |
| **Attacking units** | Friends may only **slide an attacker around its target at constant range**, slowly; never radially | Zero out-of-range pushes in every surround and firing-line run. Benefit of allowing the slide at all is small (within noise on attacker counts, lower peak overlap) — it could be dropped |
| **Moving friends** | **Yield, not push**, when heading the same way (speed matching); equal push otherwise | Without it: 25× more deep-overlap events and twice the wall contact in chokes (flow is 30 % higher, bought by overlap) |

One more deviation to decide on: explicit **melee slots** and **fog-aware routing** are both things SC2 is believed
(Low confidence) not to do. The first is justified by measurement; the second is required by the brief.

## 5. Determinism and fixed point

The prototype uses floating point for iteration speed, snaps unit state to a 1/4096 lattice every tick, and breaks
every tie by unit id or cell index (*measured*: repeat runs are bit-identical and on-lattice). It is **not** an
integer implementation. The design was kept free of operations that are hard in fixed point:

| Operation | Integer form |
|---|---|
| Positions, velocities | Q20.12 in `i32`; products in `i64` |
| Distances, normalisation | integer square root (exact); zero-length vectors get an id-derived fallback direction |
| Blocked arcs | **No `atan2`/`asin`.** Tangent directions to a disc need one integer sqrt: `t = (c·√(d²−R²) ± c⊥·R)/d²`. Arcs are compared, sorted and merged by a *pseudo-angle* (monotone in angle, one division) measured from the desired direction. The chosen edge is already a vector, so no `sin`/`cos` |
| Truncated hit test | dot and cross products, one sqrt |
| Slot positions | K from a table lookup; slot i by a sin/cos table (4096 entries, Q1.14) |
| Wall distance | exact squared Euclidean transform in integers, sqrt at build time, stored as `u16` in 1/64 units; bilinear sampling with integer weights |
| Fields | integer costs, bucket queue, ties by cell index |
| Contact | fixed pair order; three passes |

**Hard parts**, in order of expected trouble:

1. *Pseudo-angle arcs near ±180°* (bodies behind the unit): arcs must be split at the wrap, and the "connected to
   direction 0" union must not depend on sort stability. Property-test against a float reference.
2. *Division rounding.* Every division needs a stated rounding rule, identical on all targets; shifts of negative
   values differ from division.
3. *Order of belief updates.* Reveal events must be applied in a fixed order (player, then structure id) before any
   unit thinks; field caches must be keyed by belief version so a late build cannot change results.
4. *Time-sliced field builds.* "Field not ready → steer straight" makes results depend on the build budget. The
   budget must therefore be counted in work units (cells expanded), never in wall-clock time.
5. *Bilinear gradient of the wall distance* is used for projection out of terrain; at the 1/64 resolution the
   gradient can be zero in corners. Needs a fallback direction (towards previous position).

No randomness is used anywhere in movement.

## 6. Acceptance scenarios

Numbers are *measured* on the prototype. "rev/1k" = direction reversals (velocity turns by more than 90° between two
ticks while moving faster than 0.5) per 1000 unit-ticks. Small unit: radius 0.375, speed 4.13.

| # | Scenario | How it is handled | Result |
|---|---|---|---|
| 1 | Blocked by friends | Arc union of the line → one edge, side committed; hold units are also in the route | 29/29 cases arrive, **0 reversals, 0 side flips**, path ≤ 1.15× straight, friends displaced by 0.0 |
| 2 | Choke | Wall-cost field aims units into the gap from where they stand; speed matching; destination spots | 27/27 cases pass. Flow 18.4 units/s through a 2.5-wide gap (3 abreast at full speed ≈ 19). Wall contact for 40 units: **9 unit-ticks before the entrance**, 134 inside the gap itself |
| 3 | Melee surround | Engagement field: attack places and standing rows assigned by walking distance | 100 vs 6: 58 attacking of 60 places, 90 % of that 4.0–5.5 s after first contact; the other 42 stand in the rows behind, median 0.9 from a target. 18/18 cases end with at most 2 units still moving |
| 4 | Firing line | Anchored units are hard obstacles; arrivals walk along the line | 24/25 cases: all in range. **0 pushes out of range, holder moved 0.0** in every run |
| 5 | Head-on / crossing | Keep-right bias, soft overlap, push | 26/26 cases arrive; 0.1–0.8 rev/1k, worst unit 4 reversals |
| 6 | Unreachable target | Component test → nearest reachable point → latched wait | 26/26: rests, 0 reversals, 0 drift afterwards |
| 7 | Surprise block under fog | Belief update → field rebuild; steering uses true terrain meanwhile | 26/26 arrive; 0–8 slow unit-ticks at discovery in the cases inspected |
| 8 | Stability | Commitment, latched states, passive waiting | Idle and holding units never move by themselves; see failures below |

Cases: 17 development + 56 validation + 112 fresh (§7.2), run before the changes of §7.5. After them, development,
validation and one new seed (129 cases) were re-run: rows 1, 2, 5, 6, 7 are unchanged to the digit (the one
exception: worst detour in row 1 is 1.051 instead of 1.056), rows 3 and 4 are as stated here and in §7.5.

### Handled poorly — be aware

1. **Melee crowds are livelier and overlap more than before.** With every surplus unit walking to a standing place,
   surround runs show 3.3–4.5 reversals per 1000 unit-ticks (1.0–1.5 with units parked far out), worst unit 38, and
   overlap peaks of 0.30 between moving friends (allowance 0.12) in 10–32 pair-ticks per run.
2. **Fleeing targets are pinned later.** In `t_chase` the targets get 36 units far before being surrounded (20 with
   the reservation scheme); attackers settle at 15–17 of 40 either way.
3. **Long firing lines.** When the arc at maximum range is full, the remainder wait behind or walk to the ends. When
   the line is full from map edge to map edge (44 radius-0.625 units against 10 targets) retargeting makes this
   worse: 32 of 44 attack and 5 keep walking the line (one unit 55 reversals), where sticky targets let 41 find a
   place by going round. One
   fresh case had 7 of 39 units still repositioning after 28 s; worst single unit 51 reversals in validation.
4. **Concave obstacles made of anchored attackers or enemies.** Only boundary following plus calm waiting. Hold
   units are solved at route level; these are not.
5. **Overlap peaks.** Moving friends reached 0.24–0.32 of their radius sum for a few pair-ticks inside tight chokes
   (allowance 0.12), because terrain wins over separation.
6. **Fast units cannot pass slower friends in a corridor the slow ones fill** (`t_overtake_push`): they stay behind
   — accepted — but weave while doing so (86 side flips, one unit 39 reversals in 25 s). A rule that checked for
   room beside the blocker calmed this and broke the two-way corridor case; not kept.
7. **The engagement field is the one new per-group (not per-unit) cost**, see §8; its window, rebuild rate and
   number of assignment rounds need hard caps in the real implementation. Ranged units do not use it, so the
   saturated firing line (item 3) is untouched; the same field with "any position in range" as the places is the
   obvious next step and is *not prototyped*.
8. **Not prototyped at all:** Follow and Patrol orders; turn rates; non-instant acceleration (workers); a unit–structure
   radius smaller than the unit–unit radius; the hierarchical/time-sliced field builder; integer arithmetic.

## 7. Evidence

### 7.1 Extra adversarial situations (invented after the design was frozen in outline)

| Situation | Outcome |
|---|---|
| Concave pocket of holding friends, goal behind it | Arrives in 8 s, 0 reversals, path 1.03× |
| Corridor fully plugged by holders (no way exists) | Nobody passes (correct); all 6 settle at the plug, 0 reversals, no movement after 16 s |
| Two friendly groups head-on inside a 3-wide corridor | 24/24 arrive, 4 reversals in total |
| Idle friends dozing in a one-unit-wide corridor | Pushed out ahead of the movers; overlap ≤ 0.10 |
| 40 melee units vs 3 fleeing targets | Targets pinned after 36 units of flight; 15 attacking on average, the rest within 1 unit behind |
| Gap fits small units only | Small 10/10 through the gap; big 4/4 take the long way |
| Structure dropped on the route mid-march | 20/20 arrive, 0 frozen ticks |
| Group re-ordered every 8 ticks for 8 s, then left alone | 30/30 arrive; 0 reversals after the orders stop |
| Two unarmed enemy groups marching through each other | 32/32 arrive, 0 reversals, enemy overlap ≤ 0.025 |
| Holder in the middle of a choke | 24/24 through in 11 s, 3 reversals, holder not moved (was 21/24 after 120 s; §3.3) |
| Group goal inside solid rock | 16/16 settle at the rock face |
| Round rock in the path of 60 units | 60/60, 0 reversals |
| Fast units behind a slow column in a corridor | Overtake; fast group 5 % slower than free running |
| Same, corridor filled by the slow units (added on request) | No overtaking; fast units arrive with the slow ones; weaving (§6 item 6) |
| Two groups crossing diagonally (added on request) | 40/40 and 80/80 arrive, 28–31 % slower than free running, worst unit 2–3 reversals, path 1.03–1.07× |
| Diagonal crossing, small group against big units | 24/24 arrive, 5 reversals in total |

### 7.2 Generalisation

| Set | Cases | Incomplete | Notes |
|---|---|---|---|
| Development (tuned on) | 17 | 0 | |
| Validation (random parameters; failures were inspected and drove design changes) | 56 | 0 | |
| Fresh test, two new seeds, run once after freezing | 112 | 3 | 2 × large-melee surround, 1 × long firing line (§6 items 2–3) |

Fresh-test reversals per 1000 unit-ticks: blocked 0 · choke 0.8 · surround 1.0–1.1 · firing 0.6–0.9 · head-on
0.6–0.8 · unreachable 0 · fog 0.2–0.3.

### 7.3 Ablations (38 cases; run before the last contact fix, so compare rows, not absolute values)

| Removed | Effect |
|---|---|
| Slot rings | Surround: 4 of 5 incomplete; attackers 29/17/23/24 instead of 51/31/62/28; stalled time ×20 |
| Speed matching | Choke: deep-overlap events 20 → 497, wall contact ×2.3 (flow +30 %) |
| Wall cost in fields | Choke wall contact ×1.9 |
| Keep-right bias | Head-on reversals ×1.8 |
| "Push if detour is expensive" (always walk around) | All 6 choke cases and 3 of 5 head-on cases incomplete |
| "Walk around if cheap" (always push) | Scenario 1 gains reversals and shoves the idle friends |
| Soft overlap 12 % → 0 % / 25 % | See §4 |
| Lead pursuit | Only matters for fleeing targets (§3.2) |

### 7.4 Tried and rejected

- **Timer-based side commitment** → units forgot their side along a long line of bodies. Replaced by the Bug rule.
- **Free-angle slot bookkeeping** → ring fragmentation. Replaced by evenly spaced slots.
- **Per-unit melee slot reservations made at a distance**, with take-over by nearer units, a progress watchdog and
  growing back-off: reserved places for units that could not reach them. Replaced by the engagement field (§7.5).
- **Waiters walking up to contact without assigned places**: reversals ×10, stalled time ×4 (the dense queue
  plugged the gaps between targets). Replaced by assigned standing rows.
- **Checking for room beside a blocker before choosing a side**: §6 item 6.
- **Re-routing around anchored attackers** (stamping them into a per-unit, then a shared, obstacle map when a unit
  made no progress): fixed one firing-line case, broke four (units with diverging private detours jammed each
  other; routes hugging stamped bodies fought the steering margin). Removed. Only Hold Position units are stamped.

### 7.5 Second round (after review in the viewer)

Four changes, each replacing rules instead of adding to them. Old = the build §7.2 was measured on.

| Change | Measured |
|---|---|
| Retarget until the first shot (ranged) | 32 random firing cases: reversals 753 → 525, worst unit 51 → 16; default scene forms one line on all 8 enemies instead of two lines on the middle four |
| Engagement field for melee (§3.2) | 16 random surround cases: attackers 516 → 569; time to 90 % of peak, summed, 159 s → 105 s; cases with 3+ units still moving at 36 s: 0 → 0; units parked 3–5 away → standing rows, median 0.9 |
| — refill after a third of the attackers die | half of the freed places retaken in 0.1–0.8 s (was 0.4–3.5 s); 90 % within 12 s in 3 of 5 tests (was 2 of 5) |
| One layer per obstacle (§3.3) | holder in a choke: 21/24 in 120 s → 24/24 in 11 s; plugged corridor: periodic re-probing → still |
| Stalled inside the group's arrival area counts as arrived | a group whose goal spots cannot all be occupied (plug; units ordered while overlapping) now settles instead of pushing forever |

Costs of the second round: §6 items 1, 2, 7.

## 8. Cost at 400 units

*Measured* operation counts in the densest test (400 small units through a 6-wide choke), per unit per tick:
119 neighbours scanned, 54 blocked arcs built, 143 contact pair tests (all four passes), 1 route query.

| Part | Work per unit-tick | Estimate in Rust |
|---|---|---|
| Neighbour scan (uniform hash, 2-unit cells) | ~120 distance tests | 0.5 µs |
| Arc build (1 isqrt, 2 divisions each) + sort + merge | ~54 arcs | 2–2.5 µs |
| Route query (clearance trace; field chain ≤ 28 cells when no line of sight) | 1 | 0.3–3 µs |
| Contact passes + clamp | ~143 pair tests | 1 µs |
| **Total** | | **4–7 µs → 1.6–2.8 ms per tick at 400 units** |

That is *estimated* at 14–25× faster than real time (40 ms budget) on one core, linear in unit count at fixed density.
The JavaScript prototype itself runs this scene at 35–42 ms per tick. Every per-unit loop is bounded: look-ahead
radius, 28-cell chain, 96-step trace, K ≤ ~20 slots.

The **engagement field** is extra and per group, not per unit. *Measured* in the surround scenes (106–128 units,
one field): 78–86 rebuilds in 600 ticks, on average 2,000–3,400 grid cells settled and 1,100–1,400 stamped per
tick, worst single tick 38,000 cells (all assignment rounds of one rebuild). At an *estimated* 30–40 ns per settled
cell that is about 0.1 ms per tick on average and 1.2–1.5 ms in the worst tick, which is too spiky: the real
implementation should run at most one assignment round per tick and cap the window. With that, the total stays
inside the 1.6–2.8 ms above plus roughly 0.2–0.4 ms.

Fields are the part that is **not** per-unit: a full-map Dijkstra on a 512×512 grid is a few milliseconds, too much
to do per goal per tick. Hence the tile hierarchy and work-unit budget of §3.1, which is *not prototyped*. (The
prototype also builds one field per destination spot — 284 for one 400-unit order — where the design needs one per
group plus line-of-sight for the last metres.)

## 9. Measuring success

Per scenario family, all computed from the simulation state, no visual judgement:

| Metric | Catches |
|---|---|
| Completion and time (arrived / in range / through the gap) | give-ups, jams |
| Reversals per unit, total and **worst unit** | oscillation; averages hide one unit shaking forever |
| Side flips | left/right ping-pong before it shows as reversals |
| Stalled unit-ticks (moving state, under 25 % of wanted speed) | queues and freezes |
| Wall-contact unit-ticks, **split before / inside the gap** | scraping beside an entrance vs. normal contact in it |
| Max and count of friendly overlap above 0.2; max enemy overlap; max terrain penetration | contact failures |
| Distance travelled by idle, waiting, anchored and holding units | "moves while standing still would be right" |
| Attackers pushed out of range; holder displacement | the firm product rules |
| Family-specific: detour ratio, flow (units/s), attackers over time and time to 90 % of peak, distance to target at rest, frozen ticks at discovery | |

Avoiding tuning to the scenes:

- Three tiers. **Development** scenes are few and fixed. **Validation** scenes are drawn from parameter ranges by
  seed (unit type, counts, gap width and length, spacing, angles, sight); failures there may be inspected.
  **Test** uses new seeds, is run only on a frozen build, and its failures are reported, not fixed in the same round.
- Rotate the test seed every round and never promote a test case into development.
- Keep a separate **adversarial** list (§7.1) written by someone looking for trouble, not for coverage.
- Every tunable gets an ablation row; a constant that changes nothing is deleted.
- Report the worst unit and the incomplete cases verbatim next to the averages.

## 10. Running the prototype

```
cd tools/prototypes/movement
node run.js sum dev          # development set, one line per scenario family
node run.js sum held 12345   # 56 random cases from a seed
node run.js tricky           # adversarial situations
node run.js one t_xcross '{"n":40,"cols":5}'   # a single scenario with parameters
node run.js ablate           # ablation table (about 8 minutes)
node run.js perf             # operation counts at 400 units
node render.js surround '{}' 300,600 /tmp/shot 18   # PNG snapshots
```

Open `tools/prototypes/movement/viewer.html` in a browser to watch any scenario (blue = moving, red = attacking, yellow = waiting,
white = Hold Position, purple = enemy).
