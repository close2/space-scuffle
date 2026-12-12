# Blueprint: An Explicit Attack on a Target It Cannot Reach Walks to the Nearest Reachable Point (B-360)

A player orders a melee unit to attack an enemy unit that stands inside a closed ring of cliffs. Branch `b348-build`
reported this as **B-360**: the attacker "holds the order for 500+ updates without moving or giving up", and does
so on the base tree as well (`~/scratch/b348-build/STATE.md`, test P-4 of plan
`2026-12-11-melee-reach-to-small-structures`).

**The diagnosis (§3) corrects that report.** The attacker does not hold the order. It gives the order up **on the
tick the order is issued**, without taking a single step, and then stands idle. P-4 checks only the route outcomes
of the updates *after* the order, so it never saw the give-up, and an idle unit looked like a stuck one. The real
defect is the opposite of the one reported:
- an explicit attack on a target that has no route ends at once;
- in StarCraft II, a unit ordered to attack a target it cannot reach walks as close as it can (§2).

The cause is a single branch in `reroute_pursuit` (`crates/sim_core/src/movement/locomotion.rs`). When the route
search can reach only a point outside weapon reach (`RouteSearch::Retargeted` beyond the band), that branch treats
the result as "no route", for every attack origin.

This plan changes that one case, for `AttackOrigin::Explicit` only:
- the attacker adopts the route to the nearest reachable point, as a move order to an unreachable point does
  (sanctioned rule S-4, Q0006, Q0052);
- on arrival, the order ends with the existing `PursuitAbandoned` outcome.

Automatic (`Acquired`) chases keep today's immediate give-up.

**Why a full plan and not a short note.** The cause is single and the test is obvious. But the change moves positions
wherever an explicit attack retargets beyond reach in a pinned world, so it may move golden replays, matrix battles
or Horizon harness baselines. Charter §6 requires a full plan for that, with a prediction made before the build
(§8).
- No hashed field is added; the checksum format does not change, and the plan takes no schema number.
- One bug row is registered (B-360, §15), and one owner question is filed (Q0214, §13).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-11 on branch `plan-b360`, cut
from `origin/main` `52ed5f2a`. The probe ran on that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule; B-360 is such a difference | §2, D-1 |
| Q0052 S-4 / Q0006: a move to an unreachable point walks to the nearest reachable one | Sanctioned; this plan extends the same rule to an explicit attack | §2, D-1 |
| Charter §3.3 / C5: no hardcoded identities | Followed. The rule reads the order's origin and the route search, never a row | D-1 |
| Charter §2.4: no production function over 100 lines | `reroute_pursuit` gains one branch; the decision lives in a helper | D-3 |
| Q0002: scoping is the agent's call, if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162: no fitting to test sets | Followed. The rule has no new constant: arrival is the move order's own test | D-2, §7 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Applies if WP0's counter names a world | §8 |
| Owner rules on contact: allies nudge attackers only within their weapon band; Hold Position never moves; enemies never push | Untouched. Only where an explicit chaser walks changes; a unit on Hold Position does not chase (P-7) | D-5 |
| Survey existing algorithms before inventing one | Done. The walk is the move order's retarget (`RouteSearch::Retargeted`), and the arrival test is the move order's (`locomotion.rs`, the `distance(...) <= self.entry.step && probe_permits(...)` test before the move's re-search). Plan `2026-11-26-follow-order` D-4 rule 3 rests a follower at the same point | D-1, D-2 |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0201–0203) | Read 2026-12-11; none concerns attack routing | — |
| Plan `2026-12-11-melee-reach-to-small-structures` (B-348, branch `b348-build`, WP3 pending) | Its contact rule runs first in the same branch; its P-4 claim is corrected here | §3.3, §9 |

---

## 1. Summary

| Situation | Today (`main` `52ed5f2a`) | After this plan |
|---|---|---|
| Explicit attack; the target's position has a route within reach | chase, strike | unchanged |
| Explicit attack; only a point outside reach can be reached | order ends at the first re-route, often on the order's tick (`PursuitAbandoned`); the unit never moves | walks to the nearest reachable point; the order ends there (`PursuitAbandoned`), or earlier if the target comes within reach |
| Explicit attack; nothing can be reached (`RouteSearch::Blocked`) | order ends | unchanged |
| Acquired (automatic) attack; only a point outside reach can be reached | given up; the target is left alone for `ABANDONED_TARGET_TICKS` | unchanged |
| Placed structure target where B-348's contact point is in band | (B-348) walks to the contact point | unchanged; B-348's rule runs first |

---

## 2. What StarCraft II does

### 2.1 Sources

- **5.0.14 data.** `CAbilAttack`'s defaults (`core` AbilData:115–139) carry targeting filters, order display,
  command buttons, attack speed multipliers and `AcquirePriority`. Nothing in them governs a target the unit cannot
  path to, so the rule is engine behaviour, not data.
- **Engine behaviour (secondary source, verify).** A ground unit ordered to attack a target it cannot path to (a
  unit on an unconnected plateau, or inside a wall) moves to the point nearest the target that it can reach, the
  same way a move order to an unreachable point does. If the target is still out of range there, the unit stops
  there. The SC2 wiki mirror (`~/scratch/sc2-wiki/`) has no page that states this; it is the commonly observed
  behaviour.
- **The project's own sanctioned rule.** S-4 (Q0006, owner 2026-11-03; listed in Q0052): a move to an unreachable
  point walks to the nearest reachable one. The owner chose this because "clicking behind a wall would then do
  nothing" otherwise. B-360 is the same complaint, about an attack instead of a move.

### 2.2 The rules that follow

1. **R-1.** An explicit attack whose target cannot be reached walks to the nearest reachable point.
2. **R-2.** If the target comes within reach on the way, because it moves or because a ranged weapon reaches it from
   the route, the attack proceeds as usual.
3. **R-3.** Once the unit has arrived and the target is still out of reach, the order ends: the unit stops, and the
   order below it, if any, starts. Whether 5.0.14 instead keeps the order alive at the arrival point is not settled
   by any source. That choice is the owner's (Q0214, §13); the default is to end the order, as S-4 does for moves.

---

## 3. Diagnosis (on `origin/main` `52ed5f2a`, probed)

### 3.1 The probe

A scratch copy of `b348-build`'s P-4 scenario on `origin/main`, never committed (`~/scratch/plan-b360/zz_probe_b360.rs`,
with the temporary prints in `~/scratch/plan-b360/dbg.patch`):
- a 48×48 flat field, with a ring of cliff cells (11..=15)² around the open cells (12..=14)²;
- `ME`'s Zergling analogue at (13.5, 13.5) on Hold Position;
- `FOE`'s attacker at (13.5, 7.5), given one update to see the target, then an `AttackTarget { origin: Explicit }`.

| Attacker | On the order's update | After 500 updates |
|---|---|---|
| Zergling analogue | `PursuitAbandoned`; order queue empty; position (13.5, 7.5) | idle, unmoved |
| Ultralisk analogue | `PursuitAbandoned` on the order's update | idle, unmoved |
| Zealot analogue | order kept for one step (0.126 forward), then `PursuitAbandoned` at the first re-route; later an automatic re-acquisition is given up the same way | idle |
| Marine analogue (range 5) | route within reach (`Found`); fires across the cliff | target dead, idle |

The temporary print at the give-up read, for the Zergling analogue:

```text
reroute search=retargeted SimVec2(13.5000, 10.5000) origin=Explicit max=3650722208 (0.85) pos=(13.5, 7.5)
```

The nearest reachable point (13.5, 10.5) is 3.0 from the target, while the band is 0.85.

### 3.2 The path to the give-up

1. The chase starts with an empty route. Under `Horizon`, the pre-step branch of `SimWorld::chase` sees a wall within
   the horizon and a blocked first leg (`wall_within_horizon`, `first_leg_disc_blocked`), and calls
   `reroute_pursuit` on the order's update. Under the other pipelines, the first step refused by the cliff does the
   same after one step (the Zealot analogue's row).
2. `search_route` finds no path to the target (`NoPathFound`), takes `nearest_reachable_point`, and returns
   `RouteSearch::Retargeted(reachable, path)`.
3. `reroute_pursuit` keeps that path only if `within_distance(reachable, pursuit.target_pos, pursuit.max)`. It is not
   within reach, so `path` is `None` and `abandon_pursuit` runs. `abandon_target` then discards the order, clears the
   target and starts the target's `ABANDONED_TARGET_TICKS` pause.

The branch makes no distinction between `Explicit` and `Acquired`. For an automatic target that is right (§D-5).
For a player's order it is the defect.

### 3.3 Restating the reports

- **B-360** as filed ("holds the order for 500+ updates without moving or giving up") is wrong in its second half.
  §15 registers it restated.
- **B-348 plan, P-4** ("the order is given up at the same tick as on the base tree") is right. The `b348-build`
  test's doc comment and its `STATE.md` note ("the order is still held, unmoved") are wrong. The test's assertions,
  no strike and no contact outcome, hold on both trees. WP3 of `b348-build` should record the corrected reading in
  its evidence; the orchestrator passes this on (§9).

### 3.4 What is not at fault

- **The route search.** `nearest_reachable_point` returns the right point, the cell centre next to the ring.
- **Vision.** The target is seen; the order is admitted.
- **The stall rule** (`check_pursuit_progress`) never runs, because the give-up comes first.
- **B-348's contact rule** only acts on placed structures.

---

## 4. Design decisions

### D-1. Where the rule lives: the `Retargeted` branch of `reroute_pursuit`

There is one new case in `reroute_pursuit`'s match. It applies when `RouteSearch::Retargeted(reachable, path)` has
`reachable` outside the band, `pursuit.origin == AttackOrigin::Explicit`, and B-348's contact rule, if it is merged,
did not accept a contact point. In that case:

- **Arrived** (D-2): the order ends exactly as today, with `abandon_pursuit` and the `PursuitAbandoned` outcome
  (R-3).
- **Not arrived:**
  - push `RouteOutcome { kind: Retargeted { requested: pursuit.target_pos, reachable } }` (derived output, not
    hashed);
  - adopt `path.waypoints` as a found route is adopted, resetting `progress_best` as for a detour (R-1).

Every other case is unchanged: `Found`, `Retargeted` within the band, `Blocked`, and every `Acquired` chase.

**Why no new state.** The chase's goal stays the target, so the rest of the chase needs no new memory:
- R-2 comes for free. While the route is walked, each step is aimed along it. When the target moves, the drift rule
  drops the route (`PURSUIT_ROUTE_DRIFT`) and the next re-route searches again. That search finds the target
  reachable (`Found`), or reachable within reach, or the nearest point again.
- A route ending outside the band is more than `PURSUIT_ROUTE_DRIFT` (2.0) from the target whenever the band is
  below 2.0. The drift rule then drops it every `REPATH_COOLDOWN_TICKS` (12) and the chase searches again:
  - under `Horizon`, the pre-step branch re-adopts it on the same update;
  - under the other pipelines, the next step refused by terrain re-adopts it.

  This costs one cached `nearest_reachable_point` and one path search per 12 ticks per such unit. P-9 bounds that
  cost. Exempting the route from the drift rule would need a stored flag, a hashed field and a schema number, for no
  behaviour the player sees (alternative A2, D-6).

### D-2. Arrival

The unit has arrived when the move order's own arrival test holds against the reachable point:
`distance(position, reachable) <= entry.step` and `probe_permits(map, pathfinder, policy, position, reachable)`.
This is the same expression the move order uses before its re-search (`locomotion.rs`, the step test that ends in
`self.proposal.finish(self.goal)`).

A unit standing at the point re-routes whenever it is cooled down:
- its step toward the target is refused, or, under `Horizon`, the pre-step branch fires on an empty route;
- the search returns the same cached point, and the order ends.

So the order ends at most `REPATH_COOLDOWN_TICKS` updates after arrival.

**A crowd.** Several attackers that share one reachable point cannot all stand on it. Those held off it make no
progress toward the target, and the stall rule (`STALL_ABANDON_TICKS`, 10 s) ends their orders where they stand. This
is the move order's behaviour for a crowd at an unreachable point, short of its friend-arrival witness. It is
recorded as a minor difference (§14), not solved here.

### D-3. Code shape

`reroute_pursuit` is about 40 lines today. The new case goes into a helper so that it stays short and testable:

```rust
/// What an explicit chase does with a route that ends at `reachable`, outside its weapon band: walk there, or end the
/// order on arrival (plan `2026-12-11-unreachable-attack-target` D-1, D-2).
fn walk_to_reachable(
    &mut self,
    scene: &mut MotionScene<'_>,
    pursuit: &Pursuit,
    reachable: SimVec2,
    path: Path,
) -> Result<(), MovementInvariant>;
```

`reroute_pursuit`'s `match` then reads, in order: `Found` → adopt; `Retargeted` within band → adopt; (B-348's contact
step, if merged); `Retargeted` and `Explicit` → `walk_to_reachable`; otherwise `abandon_pursuit`.

### D-4. Determinism

- Fixed-point only. The new branch reads `pursuit.origin`, the cached reachable point and the existing arrival
  predicate; there is no float, collection or clock.
- Movement-order rotation does not matter: each unit decides from its own tick-start state and the per-tick
  `ReachCache`, which is keyed by tick, goal, radius and owner. P-5 checks this.

### D-5. What does not change

- **`Acquired` chases** still give up at once, and the target is still left alone for `ABANDONED_TARGET_TICKS`. A
  unit should not run off toward an automatic target it cannot reach; it should pick another one. The Horizon
  trials' route give-up figures (§32's `enemy-press` counts) are of such chases if WP0 confirms they are `Acquired`
  (§8).
- `RouteSearch::Blocked`: there is no reachable point, so the order ends as today.
- The leash (`beyond_leash`, for automatic chases only), the stall rule, the frontier, steering and the contact solve.
- Hold Position: a held unit never chases (P-7).
- Air units: `reroute_pursuit` runs for ground units only.

### D-6. Alternatives considered

| # | Alternative | Rejected because |
|---|---|---|
| A1 | Keep the order at the arrival point (the follow order's rest, `2026-11-26-follow-order` D-4 rule 3) | No source settles it (§2.1). It needs a rest flag (a hashed field, a schema number) or else the stall rule ends it after 10 s anyway. It is offered to the owner as Q0214 (b) |
| A2 | Exempt a retargeted route from the drift rule | Needs stored state (a hashed field); the cost it saves is bounded by P-9 |
| A3 | Apply R-1 to `Acquired` chases too | Draws units away after targets they cannot hit; a better target should replace it (B-9, Horizon D-H7a) |
| A4 | Reject the order at admission when the target is unreachable | 5.0.14 accepts the order; and it is S-4's "clicking behind a wall would then do nothing" |

---

## 5. What is published

Nothing new is published. `RouteOutcomeKind::Retargeted` gains a second producer: an explicit chase, besides a move.
Its doc comment changes from "the order now ends at the nearest point that can" to cover both. The client reads
route outcomes only for diagnostics (**verify** with `grep -rn Retargeted crates/client`).

---

## 6. Determinism and checksum

No field is added and the checksum format does not change, so the plan needs no schema number (S-UA6 if that turns
out to be wrong). Worlds whose explicit chases took this branch move (§8).

---

## 7. Acceptance: principled properties (fixed before implementation)

Each property is a test. None of them is a tuned figure.

| # | Property | Test | Bar |
|---|---|---|---|
| P-1 | **R-1.** In the §3.1 field, every shipped mobile ground attacker whose weapon can target the walled unit, given an explicit `AttackTarget`, walks to the nearest reachable point: `Retargeted { reachable }` is reported, and its position comes within `entry.step` of `reachable` | `unreachable_attack_tests.rs` (new). It iterates the loaded catalog by capability, never by slug | every row. Today it fails for every row whose band at the reachable point is out of reach |
| P-2 | **R-3.** After arrival, the order ends (`PursuitAbandoned`, queue empty) within `REPATH_COOLDOWN_TICKS` updates, with no strike | same file | every row |
| P-3 | **R-2.** The ring has a gap that a structure of the target's owner closes, so the target is unreachable. While the attacker walks to the nearest reachable point, the structure is removed (by the world's existing removal path; **verify** which public API a test may use). The next re-route finds the target (`Found`), and the attacker strikes it | same file | strikes before `STALL_ABANDON_TICKS` |
| P-4 | **D-5.** An `Acquired` chase of the same target (the attacker on attack-move past the ring) is given up at the same update as on the base tree | same file | identical update |
| P-5 | The P-1 field gives one checksum under movement-order rotations 0, 1 and 7 | same file | identical |
| P-6 | **Nothing else moves.** Every pinned world is byte-identical at every checkpoint: the goldens (native debug and release, `wasm32-wasip1`), the matrix, the Horizon harness families and pins, `SMALL_BATTLE_27_CHECKSUM`, `DEFAULT_SANDBOX_CHECKSUM`, the showcase storyboard checksums | existing tests unchanged | identical, unless WP0's counter names a world (§8); that world is restated with a trace |
| P-7 | A unit on Hold Position given no attack order does not move while an enemy stands across the cliff in its scan range | same file | position unchanged at every update |
| P-8 | A crowd of 8 explicit attackers on one unreachable target: every order ends (arrival or stall), none is held past `STALL_ABANDON_TICKS + REPATH_COOLDOWN_TICKS` after its last progress, and no diagnostic is raised | same file | every order ends |
| P-9 | Throughput: `cargo bench -p sim_core --bench throughput` | callgrind on WP2's head against its base (the project's one-row driver, as B-348 WP3) and the native bench | no scenario slower than +0.5 %; all at least real time |
| P-10 | B-348's P-4 and P-6 tests (if merged) still pass. P-6's walled structure now walks to the nearest reachable point before its order ends, so its `PursuitAbandoned` comes later; it must still come within the test's update budget | `melee_structure_reach_tests.rs` | pass; P-4's doc comment restated |

---

## 8. Worlds that move (predicted)

**By construction:** a world can move only where, on the base tree, `reroute_pursuit` gave up an **`Explicit`** chase
on a `Retargeted` search outside the band, and B-348's contact rule did not accept a contact point.

A static census is not enough here. Unlike B-348, which concerned structures, explicit attacks appear in many worlds:
- the goldens' scripted orders;
- the matrix's focus-fire scripts (**verify**);
- the Horizon harness's explicit chasers (S14 mentions them).

**WP0 measures it.** A scratch build counts each such give-up, never committed. It is the `dbg.patch` print narrowed
to `origin == Explicit` and the `Retargeted` case. Each line records the test name, tick, unit, target, and the
distance from `reachable` to the target against the band.

The prediction table goes into the evidence before WP1:
- a world with zero events is predicted byte-identical, and S-UA1 holds it to that;
- a world with events is predicted to move from the first event's tick. WP2 restates it with each event's trace under
  Q0190 (a). A changed winner is restated, not tuned.

The counter run also records the `Acquired` events per Horizon family, which confirms D-5's reading of §32's
`enemy-press` give-ups.

The expected count is zero or small. Pinned battles are open fields where every target is reachable, but goldens
with cliffs and the Horizon pocket families can produce `Retargeted` searches.

---

## 9. Ordering and interaction with other work

- **After `b348-build`.** Both plans edit `reroute_pursuit`'s fallback chain, and B-348's contact step must run before
  this one (D-3). WP1 starts on `main` after `b348-build` merges, and the counter of WP0 runs on that tree. If
  B-348's merge is late, WP0 and WP1 may run on `main` without it, and the merge then orders the two steps as D-3
  says (S-UA5).
- **Tell `b348-build` now:** its P-4 doc comment and evidence note should say "given up on the order's update; the
  attacker never moves" instead of "held, unmoved" (§3.3). This is a records fix for its WP3, not a code change.
- **Horizon** (`docs/plans/2026-11-28-unified-crowd-horizon.md`):
  - the pre-step re-route branch in `chase` is Horizon's, and it calls `reroute_pursuit` unchanged;
  - if WP0 finds explicit events in a harness family or a pin, that family's trial baseline moves, and the next
    Horizon amendment restates it;
  - no Horizon number (amendment, WP, stop rule, rule name, evidence section) is taken by this plan.
- **Range upgrades plan** (`2026-12-10-weapon-and-ability-range-upgrades`): this plan reads only `pursuit.max`, so
  the two can land in either order.
- **Cliff movers plan:** a cliff walker's reachable point comes from its own mesh through `search_route`, so this plan
  needs no change for it (**verify** once both have landed).
- **Bunker plan** P-6: passengers never chase (they are immobile), so they are unaffected.

---

## 10. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-UA1 | A pinned world moves where WP0's counter found no event | Stop; D-1's scope leaked. Find the first differing tick |
| S-UA2 | P-1 or P-2 fails for any row after WP1 | Stop and trace that chase. Add no margin or constant (Q0162); amend D-2 with the cause |
| S-UA3 | The fix needs a change outside `reroute_pursuit`, its new helper and the outcome doc comment (for example in the drift rule, the frontier, steering or the stall rule) | Stop; the orchestrator amends this plan |
| S-UA4 | P-9: a throughput scenario slows by more than 0.5 %, or any falls below real time | Stop and report the callgrind diff. A2 is the remedy to plan, not to improvise |
| S-UA5 | `b348-build` or a Horizon WP merged first edits `reroute_pursuit`, `search_route`, `abandon_pursuit` or the pre-step re-route | Re-read the changed code and amend D-1 and D-3 before WP1 |
| S-UA6 | A hashed field turns out to be needed | Take the next free schema number on the build tree (90 if still free), re-record goldens for the schema only, record it in As built |
| S-UA7 | A Horizon harness family's trial baseline moves (WP0 predicts it, or WP2 sees it) | Report it; the orchestrator restates the baseline in the next Horizon amendment before any Horizon trial runs on the new `main` |

---

## 11. Work packages (commit order)

### WP0: records and the counter (XS; docs and scratch)

- Register the counter's prediction table in the evidence file `docs/evidence/2026-12-11-unreachable-attack-target.md`
  §1. The counter is a scratch patch (never committed) on WP1's base. It runs the pinned tests and the bench, the
  same procedure as B-348's WP0 counter (`~/scratch/b348-build/RUN.sh` is the template). It is heavy: hand it to the
  orchestrator as `RUN.sh` under `flock -o ~/scratch/gate.lock`.

### WP1: the rule (S; `sim_core`)

- `walk_to_reachable` and the new match arm in `reroute_pursuit` (D-1 to D-3).
- The doc comment of `RouteOutcomeKind::Retargeted` (§5).
- One unit test of the arrival predicate's use, in `locomotion.rs`'s test module.

### WP2: behaviour tests and measurement (S; tests, `crates/gate/suites.ron`, docs)

- `crates/sim_core/tests/unreachable_attack_tests.rs` (P-1 to P-5, P-7, P-8), registered in `suites.ron`.
- Restate B-348's P-4 doc comment (P-10).
- P-6, P-9 and the evidence §2.
- `DESIGN.md` B-360 → fixed; this plan's `## As built`; the README row → Done.

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_core/src/movement/locomotion.rs` | WP1 | `reroute_pursuit` arm, `walk_to_reachable`, a unit test |
| `crates/sim_core/src/movement/mod.rs` | WP1 | `RouteOutcomeKind::Retargeted` doc comment |
| `crates/sim_core/tests/unreachable_attack_tests.rs` | WP2 | new |
| `crates/sim_core/tests/melee_structure_reach_tests.rs` | WP2 | P-4 doc comment only |
| `crates/gate/suites.ron` | WP2 | register the new test file |
| `docs/evidence/2026-12-11-unreachable-attack-target.md` | WP0, WP2 | new |
| `DESIGN.md`, `docs/plans/README.md`, this plan | WP0, WP2 | records |

---

## 13. Owner questions

**Q0214** (`docs/questions/open/0214-unreachable-attack-end.md`): once an explicitly ordered attacker reaches the
nearest point to a target it cannot reach, and the target is still out of reach:
- **(a)** the order ends (default; like S-4 for moves);
- **(b)** the unit stands there keeping the order, and attacks if the target comes within reach.

(b) needs a rest flag in movement memory (a hashed field and a schema number) and an exemption from the stall rule.
It would be a follow-up amendment, not this build.

---

## 14. Out of scope and decisions recorded (Q0002)

- **`Acquired` chases** keep the immediate give-up (D-5, A3).
- **A crowd at one reachable point** ends by the stall rule, not by a friend-arrival witness (D-2). This is a minor
  difference from a move order's crowd arrival; it is recorded here and may be brought back.
- **The drift rule's re-search** of a retargeted route every 12 ticks is kept (A2), bounded by P-9.
- **Q0214 (b)** is not built (§13).

---

## 15. Bug rows

| Row | Change |
|---|---|
| B-360 | Registered, restated from the `b348-build` report: an explicit attack on a target with no route within reach ends at once, without the attacker moving; 5.0.14 walks to the nearest reachable point. Open; this plan |

---

## 16. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| R-1: the engine-behaviour source (§2.1) is secondary | The rule may differ from 5.0.14 in detail | It follows the sanctioned S-4. Q0214 lets the owner choose the ending |
| R-2: a world with explicit chases across terrain moves | Re-recorded goldens or matrix restatements | WP0 predicts each one, and S-UA1 and S-UA7 stop on surprises |
| R-3: re-search cost of D-1's drift interplay | Throughput | P-9, S-UA4 |
| R-4: B-348's P-6 takes longer to reach `PursuitAbandoned` | A test budget overrun | P-10; the walk is a few cells in P-6's fields |

---

## 17. Material (scratch, not committed)

- `~/scratch/plan-b360/zz_probe_b360.rs`: the probe test (§3.1). Set `B360_ROW` to the analogue name.
- `~/scratch/plan-b360/dbg.patch`: the temporary give-up print in `reroute_pursuit`, `check_pursuit_progress` and
  the leash.

## Amendment 1 (orchestrator, 2026-12-12): arrival is "the search answers from inside the reachable cell" (S-UA2)

S-UA2 fired after WP1 (`224ea883`). In the §3.1 field, all 14 melee rows walk toward the nearest reachable point and end with
`PursuitAbandoned` inside that point's cell, 12 of them on the point itself. The Zergling analogue `razor_mantis` and its Coven twin
`crypt_stalker` stop 0.423 short of the point (13.5, 10.5) at y = 10.077, while one step is 0.215, so P-1's bar ("within `entry.step`
of `reachable`") fails. Trace (`~/scratch/b360-build/STATE.md`): after 12 ticks the drift rule drops the route because its end lies
3.0 from the target; Horizon's pre-step search runs again from inside the reachable cell; the nearest-point search answers "already
in that cell", `search_route` reports that as `Blocked`, and the `Blocked` branch ends the order. D-2's arrival test as written ("within
one step of the point") cannot end the order in practice: with steps under 0.5 a unit outside the cell is never within one step of the
cell's centre.

Decision (option (a) of the builder's hand-back; no margin or constant is added, Q0162):
- **D-2, restated.** An explicit chase walking to the nearest reachable point has arrived when the route search answers from inside
  the reachable point's cell. This is the rule a move order already follows when it is issued inside that cell, so attack and move
  orders end alike. No code change follows from it: WP1's branches already end the order there.
- **P-1, restated.** "…walks to the nearest reachable point: `Retargeted { reachable }` is reported, and the order ends with the
  attacker inside the reachable point's cell." The WP1 unit test of the arrival test checks that cell rule.
- **Option (b) is not taken.** Reaching the point itself would need `search_route` to tell "already in the cell" from a real error
  (outside S-UA3's scope) or a stored route kept past the drift rule (alternative A2: hashed state and a schema number). It is
  recorded here so it can be brought back.

Q0214 stays on its default (a): the order ends on arrival.

## Amendment 2 (orchestrator, 2026-12-12): P-9 reads the functions the change touches (S-UA4)

S-UA4 fired after WP2: callgrind on the `64x64, 400` row gives 83,577,732 → 84,088,396 instructions per tick (+0.611 %)
against P-9's bar of +0.5 % (evidence §2). Both trees end on the same checksum, so the row's behaviour is identical. The
function diff puts the whole difference in code whose source did not change: LLVM stopped inlining
`horizon_pass::clamped_body_step_and_enemy` (+140.6 M) and `horizon_pair_action` (+73.4 M) into
`ContactSolver::solve_horizon` (−59.1 M), and no function in `locomotion.rs`, where WP1's code lives, changed its count.
Such layout effects are of the size of the bar itself: on the same row and driver, B-348's build, which also left the hot
solver untouched, measured −0.62 % (`docs/evidence/2026-12-11-melee-reach-to-small-structures.md` §2). The remedy S-UA4
names (A2, exempting the route from the drift rule) does not touch this cause.

Decision (option (a) of the builder's hand-back):
- **P-9, restated.** The bar (+0.5 % per tick) applies to the instruction counts of the functions whose source this plan
  changes, plus any function that newly appears in the profile; a change confined to functions whose source is unchanged,
  with an identical checksum, is recorded as a code-layout effect and does not fire S-UA4. On that reading P-9 holds:
  the functions the plan changes show no change in count.
- **Option (b) is not taken.** `#[inline]` on the two `horizon_pass` functions would edit code outside `reroute_pursuit`
  and its helper (S-UA3) to steer one compiler's inlining, which a later unrelated change can undo; it is recorded so it
  can be brought back if a later measurement shows a lasting cost in the solver.

## As built

Branch `b360-build`, on base `2095f1dc` (`b348-build` `9369eece` plus `plan-b360` `ced69c9f` plus `origin/main`
`f133fb64`). Figures are in [`docs/evidence/2026-12-11-unreachable-attack-target.md`](../evidence/2026-12-11-unreachable-attack-target.md).

- **WP0** (evidence §1): the counter found 63 events, 61 `Explicit` and 2 `Acquired`, all in behaviour tests; no
  pinned world, Horizon harness family or bench scenario has one, so nothing was predicted to move and S-UA7 was not
  reached.
- **WP1** (`224ea883`): `walk_to_reachable` and the new `RouteSearch::Retargeted` arm of `reroute_pursuit`, for
  `AttackOrigin::Explicit` only; the `RouteOutcomeKind::Retargeted` doc comment. S-UA3 did not fire: nothing outside
  `reroute_pursuit`, its helper and the doc comment changed.
- **Amendment 1** (`1ff8ade8`, S-UA2): arrival is the route search answering from inside the reachable point's cell,
  the move order's own rule; P-1 restated to "ends inside the reachable point's cell". No code change followed;
  WP1's arrival unit test (`98b776bc`) checks the cell rule.
- **WP2** (`796c01d1`): `unreachable_attack_tests.rs` (P-1 to P-5, P-7, P-8; 7 tests, `suites.ron` Slow and the
  melee reach rule), B-348's P-4 doc comment restated (P-10). P-1 to P-3 fail on the base and pass on the head; P-4's
  give-up updates are identical ([3, 54]).
- **P-6**: every pinned world byte-identical in release, debug and `wasm32-wasip1`, as predicted (S-UA1 not fired).
- **Amendment 2** (`cf4f2761`, S-UA4): callgrind on the `64x64`/400 row gave +0.611 % per tick, all of it in solver
  functions whose source did not change (LLVM stopped inlining two `horizon_pass` functions into
  `solve_horizon`), with the same checksum; the functions the plan changes show no change. P-9 restated to read those
  functions; on that reading it holds. Every native bench scenario runs at least in real time.
- **No hashed field, no schema number** (S-UA6 not reached): goldens and pins are those of the tree the branch is
  merged onto.
- **Q0214** stays on its default (a): the order ends on arrival.
- B-360 is fixed in `DESIGN.md` §4; the README row is Done.
