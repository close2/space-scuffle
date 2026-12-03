# Blueprint: A Harvest Yields to Queued Orders After Its Trip (B-284)

This plan settles bug B-284 of the register (number provisional, next free at merge) against StarCraft II 5.0.14:

> Orders queued behind a worker's `Harvest` never run. The harvest cycle never ends on success: after banking,
> `step_harvest` simply walks back to the node, and `step_return_cargo` replaces its own order with `Harvest` again.
> Only a failure (`end_task`) pops the order. So a shift-queued `Move`, `Build` or anything else behind a
> `Harvest` (or behind a `ReturnCargo`) waits forever. In 5.0.14 a mining worker given queued orders finishes its
> trip and then carries them out.

Three records call today's behaviour the game's. Each rests on a source that does not say it:

- plan [`2026-11-25-rallies`](2026-11-25-rallies.md) D-5 item 3 cites its S10 post 25 ("end with minerals. Your freshly
  produced SCV will take the tour"), which says that a route *ending* in minerals mines, not that orders after a
  mineral never run;
- the module doc of `crates/sim_core/src/economy/harvest.rs` ("A queued order waits behind the `Harvest` order"), and
  the doc of `give_rally_order` in `crates/sim_core/src/production/rally.rs`;
- plan [`2026-12-03-worker-to-unfinished-extractor`](2026-12-03-worker-to-unfinished-extractor.md) D-3, third item.

A full plan is required (charter §6): it changes a mechanic of the economy and how rally routes play out, and it
spans the simulation and (optionally) the client. It needs no checksum schema change and is expected to move no
golden replay (§5, §7).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-03 against `main` at
`4acce849`, with branch `b196` (plan `2026-12-03-worker-to-unfinished-extractor`, not yet merged) read for its
interactions.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D |
| Q0002: scoping is the agent's call if written down | Standing rule | §13 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §10 |
| Q0107 (hidden harvesters, defaults): a housed worker comes out where it went in | Unchanged | D-4 |
| **Q0171 (new):** does an empty worker on its way to the node (or waiting in its line) yield at once, or mine once first? | Open, not blocking; default (a) mine once | D-1, §12 |

---

## 1. Summary

| Item | Today | After this plan |
|---|---|---|
| Orders queued behind a `Harvest` | Never run | The `Harvest` ends at the worker's next delivery; the queued orders then run in order (D-1) |
| An empty worker walking to its node, waiting in line, or gathering, with an order queued | — | Gathers, returns, delivers, then yields ("at least mine once", D-1; Q0171 default) |
| A carrying worker (return wait, walking to the depot) with an order queued | — | Delivers, then yields; never gathers again under that order (D-1) |
| Orders queued behind a `ReturnCargo` | Never run (it turns into `Harvest`) | `ReturnCargo` ends at the delivery; the queued orders run (D-2) |
| `ReturnCargo` with nothing queued | Delivers, then harvests its last node | Unchanged |
| A `Harvest` with nothing queued | Cycles forever | Unchanged |
| A rally route that ends on a node | Harvests | Unchanged (D-3) |
| A rally route with a node before its last waypoint | The child harvests forever | The child mines once, delivers, then walks the rest (D-3) |
| Several right-clicks within one rendered frame (optional, WP3) | Only one order; `just_pressed` is a single bit | Each press issues its order at its own cursor position (D-7) |

---

## 2. What StarCraft II does

### 2.1 Sources

Game data is SC2GameData `5444e12f13` under `~/scratch/combat_wp3_data/<layer>/`. The wiki is the local mirror
`~/scratch/sc2-wiki/` (CC-BY-SA, a secondary source). [DATA] is the game data, [WIKI] the mirror, [INF] an inference
stated as such.

| # | Claim | Evidence | Kind |
|---|---|---|---|
| S1 | The harvest ability (`CAbilHarvest` default) has two commands, `Gather` and `Return`, and marks one stage uninterruptible: `UninterruptibleArray WaitToReturn 1`. It sets no `QueueSize`, no queue flag and no `ResourceAmountCapacity` (so one gather fills a trip) | `core` AbilData:353–380 | [DATA] |
| S2 | The worker harvests (`SCVHarvest`, `ProbeHarvest`, `DroneHarvest`) add nothing in `liberty`; the LotV multiplayer layer marks their `ApproachResource` and `WaitAtResource` stages cancelable (`CancelableArray`); no layer touches queueing | `liberty` AbilData:1094–1099, :2241–2243; `voidmulti` AbilData:1890–1901 | [DATA] |
| S3 | "Every time a worker finishes harvesting resources, it will compare the resource amount they carry with the value of ResourceAmountCapacity. If the carried amount is less …, it will try to continue harvesting … **unless it is queued another order** or ordered to move away." | `sc2mapster/pages/Data__Abilities__Harvest.wikitext`, "Resource Amount Capacity" | [WIKI] |
| S4 | "If a worker is ordered to do another task while it is mining, it will try to **at least mine once** before doing that task." "Even if a worker has not reached the expected amount …, the player can still order it to stop and return the mined resources it currently carries." | same page, same section | [WIKI] |
| S5 | "Cancelable: determines at what phases of the ability it can be cancelled. … Approach Resource allows the ability to be cancelled when heading to the resource … Wait At Resource … allows harvesters waiting for their turn to have the ability cancelled." What "cancelled" covers (the Cancel/Stop command, a replacing order, or a queued order) is not stated | same page, "Ability: Cancelable" | [WIKI] |
| S6 | So: the harvest order is the engine's; its *completion* is engine behaviour that the data does not spell out. A queued order is what ends an otherwise endless harvest, after the worker has mined and (with capacity 0) returned once | S1, S3, S4 | [INF] |
| S7 | A worker carrying cargo given `Return` delivers and then resumes gathering; with an order queued behind, the queued order runs after the delivery (the familiar "return cargo, then shift-build") | S4 second sentence; S1's `Return` command | [INF], **verify** |

### 2.2 The rules that follow

1. **A harvest ends at a delivery when an order is queued behind it.** The worker finishes the trip it is on and
   banks the cargo; on that delivery its `Harvest` ends and the next order starts.
2. **At least once.** An empty worker given a queued order while it approaches the node, waits in line or gathers
   still gathers, returns and delivers before yielding (S4). This is the reading of S4 this plan adopts; the LotV
   `CancelableArray` (S2, S5) could instead mean the approach and line stages give way at once. That is Q0171,
   default (a), rule 2 as written.
3. **A carrying worker** yields at its next delivery; it does not mine again first. S4's "at least mine once"
   concerns a worker that is mining; a carrying worker has mined, and the trip it is on ends at the depot.
4. **Return cargo** ends at its delivery when an order is queued behind it, and resumes gathering otherwise (S7).
5. **Nothing queued: no change.** The cycle is endless, as today.

---

## 3. Diagnosis (on `main` `4acce849`, read from the code)

- **The cycle.** `SimWorld::step_harvest` (`crates/sim_core/src/economy/harvest.rs`) runs a `Harvest` order at the
  front of the queue. With cargo it counts down `task.return_ticks`, then calls `step_delivery`, which walks to the
  depot and calls `bank_cargo`; `step_delivery` returns `true` on the tick the cargo is banked, and `step_harvest`
  **ignores** it. On the next tick the worker is empty and walks back to the node. The order never leaves the front.
- **Replacements keep the front.** `replace_task_order` (`economy/mod.rs`) pops the front and pushes a new one at the
  front, so the queue behind is untouched: used by the exhausted-node branch of `step_harvest` (`next_node`), the
  claim resolution's "moving on" (`resolve_resource_claims` path), and `step_return_cargo` after a delivery.
- **Ends.** Only `end_task` pops the front without replacing it; it runs on failures (`NotCapable`,
  `UnknownResourceNode`, `ResourceExhausted`, `Unreachable`, `ExtractorLost`, `NoDepot`) and in `step_return_cargo`
  when the unit holds nothing or has no live last node. `end_task` calls `Entity::abandon_task_leg`, which clears the
  leg (`fresh_leg`, keeping `last_node`) and `is_mineral_walking`.
- **The return wait** (B-160): `Entity::hold_through_return_wait` carries the rest of `return_ticks` into
  `cast_lock_ticks` for a **non-queued** order only; a queued order is appended (`enqueue_order`) and changes
  nothing.
- **Housing.** `task.housed_in` is set from the grant to the tick before the take (plan
  `2026-11-24-hidden-harvesters` D-2); the take clears it. A carrying worker is never housed.
- **Rallies.** `give_rally_order` (`production/rally.rs`) issues each waypoint's order, the first replacing and the
  rest queued; a `Node` gives `Harvest`, so any waypoint after it is queued behind a `Harvest` and never runs.
- **The view.** `PlayerView::order_paths` (`player_view.rs` `record_order_paths`, `order_place`) publishes every
  queued order with a place, `Harvest` as its node; the client draws them (`battle_input/order_path_marker.rs`). It
  already shows the queued legs that today never run.
- **The client's right press** (`battle_input/mod.rs` `handle_normal_pointer`) reads
  `ButtonInput::just_pressed(MouseButton::Right)` and the frame's one cursor position, so two right presses within a
  frame issue one order. The key path (`collect_key_intent`) reads ordered `KeyboardInput` events.
- **On branch `b196`** (unmerged): `step_harvest` gains `step_wait_for_site` for an own unfinished extractor;
  `end_construct` gives a builder `Harvest` only when `order_queue.len() == 1`.

---

## 4. Design decisions

### D-1. The yield point: the delivery

One predicate, read at the moment a task delivers:

```text
yields_to_queue(id) = order_queue.len() > 1
```

In `step_harvest`'s carrying branch:

```text
if self.step_delivery(id, owner, position) && self.yields_to_queue(id) {
    self.end_task(id, None);   // no event: the order completed
}
```

- **No new state.** The decision reads the queue, which is hashed, on the tick the cargo is banked. Nothing is
  remembered between ticks, so a restored world behaves identically.
- **"At least mine once" falls out.** An empty worker has no delivery until it has gathered and returned, so it
  finishes the trip it is on (rule 2). A carrying worker's next delivery ends it (rule 3).
- **Which tick.** The `Harvest` ends in the task phase of the banking tick, as every other task end does
  (`end_task`); the queued order is the front from then on, so the movement phase of the same tick may already walk
  it, exactly as after a failure end today. No special timing.
- **Only `end_task(None)`.** No `TaskEvent`: a completed order is not news, as a delivered `ReturnCargo` that ends
  today raises none.
- **Unchanged paths.** The exhausted-node branch and the claim "moving on" still `replace_task_order` with another
  `Harvest`: the trip is not over, so the queue still waits for its delivery. Every failure end is unchanged.
- **The return wait.** A queued order given during `ReturnDelay` changes nothing until the delivery (B-160 holds for
  non-queued orders only, unchanged).
- **Q0171, alternative (b).** If the owner answers that an empty worker yields at once, `yields_to_queue` gains a
  second call site at the top of the empty branch of `step_harvest`: an empty worker whose `gather_ticks` is 0 and
  that is not housed ends its `Harvest` when an order is queued. The implementation keeps the predicate one function
  so that change is a call site and two tests (P-1 and P-2 flip; §6).

### D-2. `ReturnCargo` yields too

In `step_return_cargo`, after a delivery: if `yields_to_queue(id)`, `end_task(id, None)`; otherwise today's resume
(`replace_task_order(.., Harvest { last_node })`, or `end_task` with no live last node). A `Harvest` queued behind a
`ReturnCargo` therefore becomes the front after the delivery (rather than sitting behind a resumed harvest of the old
node). With nothing queued, unchanged.

### D-3. Rallies: no special case

`give_rally_order` is unchanged; the rule reaches rallies through D-1.

- A route that **ends** on a node gives a last `Harvest` with nothing behind it: unchanged (S10 post 25 of the
  rallies plan holds).
- A route with a node **before** its last waypoint: the child mines once, delivers, then walks the remaining
  waypoints and stands at the last. This is rule 1 applied to the queue the route gives; no source describes 5.0.14
  rallying past a node, so it is [INF], recorded (§13 F-2).
- The rallies plan's D-5 item 3 and `give_rally_order`'s doc are corrected (WP0 pointer; WP1 doc).

### D-4. Hidden harvesters

No change of rule. A worker housed in an extractor is gathering (granted, `gather_ticks > 0`) and empty; it can only
yield at a delivery, which happens at a depot after the take has brought it out where it went in. So **no worker
ever yields while housed**, and a queued order never ends a gather early. P-8 pins it, and S-2 stops the work if it
fails. A queued order given to a housed worker is admitted as today (the hidden-harvesters plan admits queued orders
to the worker's own player).

### D-5. B-196's extractor wait and its builder (after `b196` merges)

- **A queued order behind the wait.** A worker whose `Harvest` waits at its player's unfinished extractor is empty; by
  D-1 it waits, gathers once the extractor completes, delivers, then yields. The wait plan's D-3 third item ("runs
  only when the `Harvest` ends, as today for any harvest") stays literally true, but "today" now means "at its first
  delivery"; WP0 adds a one-line pointer there. 5.0.14's channel (`WorkerStopIdleAbilityVespene`, issued preempting,
  wait plan S3–S5) leaves what happens to orders queued behind the gather unread; this plan applies its one rule
  [INF] (§13 F-3).
- **The builder that gathers** (wait plan D-5) is given `Harvest` only when nothing is queued behind its `Construct`,
  so it has nothing to yield to; a builder with a queue follows it. Unchanged; P-9 pins both.
- **Order of merging.** WP1 does not depend on `b196`. If `b196` merges first, WP1 adds P-9; if after, the `b196`
  merge (or WP1, whichever is later) carries P-9. The yield code touches the carrying branch of `step_harvest` and
  `step_return_cargo`; `b196` touches the empty branch and admission, so the merge is textual only.

### D-6. The client: nothing to change for the rule

`order_paths` already publishes each queued leg, front first: a worker with a queued `Move` shows unit → node →
point. After the yield the `Harvest` leg is gone and the line runs unit → point, from the view the simulation writes
every tick. No client code changes for D-1 to D-5; P-12 pins the view. The path still leads to the node while the
worker carries cargo to the depot, as 5.0.14 draws the gather target (S1's `CAbil` order display); unchanged.

### D-7. (Optional, WP3) Every right press in a frame issues an order

At a low frame rate two right presses (typically Shift-right-clicks laying a path) can arrive within one rendered
frame; `ButtonInput::just_pressed` reports one, at the frame's last cursor position. The fix reads ordered
`WindowEvent`s, as `camera_drag.rs` already does:

- `handle_normal_pointer`'s right-press branch is replaced by a fold over the frame's `WindowEvent`s: a
  `CursorMoved` of the primary window updates a running cursor (clamped to the world viewport by the same rule as
  `BattleView::cursor_in_viewport`, extracted as a function of a position), and each `MouseButtonInput` of
  `MouseButton::Right` with `ButtonState::Pressed` issues `issue_pointer_order` at the running cursor. The window's
  `cursor_position()` already holds the frame's *last* position, so the running cursor starts from the position the
  system saw at the end of the previous frame, kept in a `Local<Option<Vec2>>` and overwritten each frame.
- The gates stay per frame (`view.ownership.pointer`, a non-empty selection, `orders_open`); Shift stays the frame's
  held state. Several non-queued presses each replace the orders, so the last wins, as with separate frames.
- Targeting mode's right press (cancel the mode) and every left-button path are unchanged.
- **No allocation:** the fold issues as it reads; nothing is collected.
- **The test harness.** `crates/client/tests/support/battle_harness.rs` `move_cursor` and `send_mouse` send the
  individual events only; winit sends both those and the `WindowEvent` copy. The harness sends both, as
  `camera_drag_tests.rs` does for `WindowEvent`, so every existing click test keeps its meaning.
- WP3 is separable: dropping it changes nothing in WP1 or WP2.

---

## 5. Determinism and checksum

- **No new state, no schema change.** The yield reads `order_queue.len()` (hashed) on the banking tick; the queue
  pop is the existing `end_task`. Checksum schema unchanged.
- **Order independence.** The task step runs in entity order and the yield writes only the stepping unit's own queue
  and task. Claims are still resolved after every step. Income is credited in `bank_cargo` before the yield, exactly
  as today, so the reserve each tick is the same with or without the yield.
- **Cross-platform.** Integer and fixed-point state only; the determinism jobs run unchanged.
- **Throughput.** One length comparison per delivery; the throughput bench does not harvest.

---

## 6. Acceptance: principled properties (fixed before implementation)

New file `crates/sim_core/tests/harvest_queue_tests.rs` unless noted. Worlds are built through public APIs, on the
shipped catalog's mineral and gas harvests (the harvest timing tests' worlds are the model), plus one rally world
(`rally_tests.rs`'s `Base`). "Twin" means the same world without the queued order, stepped in lockstep. Tests marked
**red** fail on `main`; they are written first, in the same package, run on the unchanged tree to see each fail
for the stated reason, and only then is the code changed. The hand-back quotes each red test's failure.

| # | Property | Test | Red |
|---|---|---|---|
| P-1 | An empty worker walking to its node, given a queued `Move`: identical to its twin (position, cargo, `task`, reserves) up to and including its first delivery tick; on that tick its front order is the `Move`; it reaches the point and gathers nothing more | `an_empty_worker_mines_once_then_moves` | red |
| P-2 | The same with the order given while the worker waits in a line and while it gathers: the gather keeps its time, the line's grant order is unchanged for the other workers | `a_queued_order_waits_for_the_gather_and_the_delivery` | red |
| P-3 | A carrying worker (during `ReturnDelay`, and walking to the depot) given a queued `Move`: identical to its twin through the delivery, then moves; the node's `remaining` never drops again for it | `a_carrying_worker_delivers_then_moves` | red |
| P-4 | `Harvest` and a queued order given together to a carrying worker: delivers first, then the queued order; it never gathers | `a_harvest_given_with_cargo_and_a_queue_only_delivers` | red |
| P-5 | Nothing queued: the cycle is unchanged; every existing harvest test passes unmodified except the one restated in §7 | existing suites; plus `without_a_queue_the_cycle_never_ends` (three trips, front order still `Harvest`) | — |
| P-6 | `ReturnCargo` with a queued order: delivers, then the queued order is the front; no `Harvest` is issued. Without one: resumes its last node (pinned) | `return_cargo_yields_to_its_queue` | red |
| P-7 | The motivating case: a mining worker given a shift-queued `Build` (shipped catalog, affordable) delivers, then walks to the site and lays the foundation | `a_queued_build_runs_after_the_trip` | red |
| P-8 | A gas worker housed in its extractor given a queued `Move`: stays housed to its take, comes out where it went in, delivers, then moves; on no tick is it housed with a front order other than `Harvest`, nor does it yield while `housed_in` is set | `hidden_harvester_tests`: `a_queued_order_runs_after_the_delivery` (extends `a_queued_order_waits_for_the_delivery`) | red |
| P-9 | (with `b196`) A queued order behind a worker waiting at its own unfinished extractor: waits, gathers after completion, delivers, then runs; the builder with nothing queued gathers, the one with a queue follows it (pinned) | `extractor_wait_tests`: `a_queued_order_behind_the_wait_runs_after_one_trip` | red |
| P-10 | Exhaustion with a queued order: another node in reach → moves on (`Harvest` replaced, queue kept) and yields at that trip's delivery; none in reach → `ResourceExhausted`, the queued order runs at once (pinned) | `exhaustion_keeps_the_queue_until_the_trip_ends` | red (first half) |
| P-11 | Rally: a route `[Point, Node]` harvests forever (pinned, `a_route_ending_on_a_field_leaves_a_worker_harvesting`); a route `[Node, Point]` mines once, delivers, walks to the point and is idle there | `rally_tests`: `a_route_through_a_field_mines_once_and_goes_on` | red |
| P-12 | The view: before the yield `order_paths` lists the node (index 0) and the point (index 1) for the worker; on the tick after the delivery only the point, at index 0 | `player_view_tests`: `a_yielded_harvest_leaves_the_order_path` | red |
| P-13 | A queued `Harvest` on node B behind a `Harvest` on node A: mines A once, then B forever | `a_queued_harvest_switches_nodes_after_one_trip` | red |
| P-14 | Determinism: the same checksums for movement order rotations 0, 1 and 7 on P-1's, P-3's and P-8's worlds; checksum schema unchanged | each, via the existing rotation helper | — |
| P-15 | (WP3) Two right presses at different ground points within one frame, Shift held: two orders queued, in press order, each at its own point; without Shift, one order at the second point. One press per frame behaves as today | `battle_input_tests`: `two_right_presses_in_one_frame_issue_two_orders` | red |

What P-1 to P-4 do not assert: the exact tick the queued order starts moving (the movement phase decides, as for any
task end).

---

## 7. Worlds that move

Found by searching the fixtures for any order queued behind a front `Harvest` or `ReturnCargo` (`queue: true`
commands, rally routes with a `Node` waypoint, scenario order lists):

- **Golden replay** (`crates/sim_core/tests/fixtures/golden_replay*.ron`): no `Harvest`. Unchanged.
- **Scenarios** (`assets/scenarios/*.ron`): no harvest orders. Showcase and skirmish unchanged.
- **Matrix battles and the harness** (`sim_fixtures` `matchup.rs`, `harness/mirror.rs`): harvesters are excluded.
  Unchanged.
- **Sandbox** (`sim_fixtures` `sandbox.rs`): excludes harvesters; its town halls' auto-rallies are single `Node`
  routes. Unchanged.
- **`full_match_tests`**: queues a `Harvest` *behind* a `Build` (stages `RaiseTraining`, `RaiseModule`) and otherwise
  replaces orders; nothing is queued behind a front `Harvest`. Its checksums are compared run against run, not pinned.
  Expected unchanged; WP1 runs it.
- **Rally tests:** every route with a `Node` ends on it. Unchanged.
- **Tests that move (restate, citing D-1):** `harvest_timing_tests::a_queued_order_during_the_wait_is_unchanged`
  compares a worker with a queued `Move` to its twin for 400 ticks, past the delivery: it becomes "identical through
  the delivery, then the `Move` runs" (its doc and the module doc's line 9 restated). `hidden_harvester_tests::
  a_queued_order_waits_for_the_delivery` stops at the grant and stays green; P-8 extends it.

Stop rule S-1 applies to any other move.

---

## 8. Stop rules

| # | Condition | Action |
|---|---|---|
| S-1 | A golden, the sandbox, a scenario or any matrix battle moves, or any harvest test other than §7's moves | Stop: something beyond D-1 to D-2 acted |
| S-2 | A worker yields while housed, or while holding cargo | Stop: the yield point is wrong |
| S-3 | A `Harvest` with nothing queued ends | Stop |
| S-4 | A determinism difference between builds or movement order rotations | Stop |

---

## 9. Client consequences

None for the rule (D-6). The optional D-7 changes input reading only. No media, shader or asset changes.

---

## 10. Work packages (commit order)

Base: `main`. No package edits `crates/sim_core/src/movement/`. Each package hands back after `cargo gate quick`
and its tests; a verifier runs `cargo gate package` on the final tree (Q0061).

### WP0: records (XS, docs) — done by this plan's commit

`DESIGN.md` §4 B-284 (provisional); one-line pointers in plan `2026-11-25-rallies` D-5 item 3 and plan
`2026-12-03-worker-to-unfinished-extractor` D-3; Q0171; the index row.

### WP1: the yield (S; `sim_core` `economy`; B-284)

D-1, D-2, D-4, D-3's doc. Red tests first: P-1 to P-4, P-6, P-7, P-8, P-10, P-11, P-12, P-13 (the hand-back lists
each one's failure on the unchanged tree). Then the change, P-5 and P-14, §7's restatement, and the module docs:
`economy/harvest.rs` ("# Rules": the queued-order sentence; "# The cycle": the yield), `economy/mod.rs`
(`replace_task_order`'s doc: the queue behind is kept), `production/rally.rs` (`give_rally_order`'s last sentence).
P-9 if `b196` is on `main`.

### WP2: bookkeeping (XS)

B-284 fixed with commits; the Economy row of `DESIGN.md` gains "a queued order runs after the worker's next
delivery"; `## As built`; the index row to `Done` (or `Partly done` if WP3 is dropped or deferred, naming it).

### WP3 (optional): every right press in a frame (S; `client`)

D-7 and P-15; the harness change. Separable; may land after WP2 or be dropped (then §13 F-1 records it).

---

## 11. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_core/src/economy/harvest.rs` | 1 | `yields_to_queue`; `step_harvest` carrying branch; `step_return_cargo`; module docs |
| `crates/sim_core/src/economy/mod.rs` | 1 | `replace_task_order` doc |
| `crates/sim_core/src/production/rally.rs` | 1 | `give_rally_order` doc only |
| `crates/sim_core/tests/harvest_queue_tests.rs` (new) | 1 | P-1 to P-7, P-10, P-13, P-14 |
| `crates/sim_core/tests/harvest_timing_tests.rs` | 1 | §7 restatement |
| `crates/sim_core/tests/hidden_harvester_tests.rs` | 1 | P-8 |
| `crates/sim_core/tests/rally_tests.rs` | 1 | P-11 |
| `crates/sim_core/tests/player_view_tests.rs` | 1 | P-12 |
| `crates/sim_core/tests/extractor_wait_tests.rs` | 1 (if on `main`) | P-9 |
| `crates/client/src/battle_input/mod.rs` | 3 | D-7 |
| `crates/client/tests/support/battle_harness.rs`, `crates/client/tests/battle_input_tests.rs` | 3 | harness events, P-15 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, the two pointed plans, `docs/questions/closed/0171-*` | 0, 2 | records |

`crates/sim_core/tests/harvest_queue_tests.rs` is a fast test target: `crates/gate/suites.ron` lists only slow,
valgrind and triggered targets by name, so the new file needs no catalog row (`sim_core/@fast` selects it).

---

## 12. Owner question

**Q0171** (`docs/questions/closed/0171-harvest-yield-empty-worker.md`, not blocking): does an empty worker that is
walking to its node or waiting in its line yield at once to a queued order, or mine once first? Default (a), mine
once (S4); (b) yields at once (one reading of S2's LotV `CancelableArray`). Either answer is one call site of
`yields_to_queue` and two tests (D-1).

---

## 13. Out of scope and decisions recorded (Q0002)

- **F-1: WP3 is optional.** If dropped, B-284's row says so, and a follow-up row records the lost presses.
- **F-2: rally routes through a node** follow rule 1 (D-3); no source shows 5.0.14 rallying past a node. [INF]
- **F-3: B-196's channel.** 5.0.14 runs the extractor wait as a preempting channel and re-issues the gather at the end;
  what it does with orders queued behind the original gather is not in the data. One rule here (D-5). [INF]
- **F-4: `ResourceAmountCapacity`** (multi-gather trips, S3) is 0 for every 5.0.14 worker; not modelled.
- **F-5: the order path while carrying** leads to the node, not the depot (D-6); unchanged.
- **F-6: crowding at the depot.** A worker that yields stops mineral-walking at the depot (`abandon_task_leg`) and
  may stand inside other workers there; the contact solver separates them as for any worker given a new order today.
  No change.

---

## 14. Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| R-1 | Q0171 answered (b) | Two tests flip; one call site added | D-1 keeps one predicate |
| R-2 | A hidden test relies on orders queued behind a harvest never running | An unexpected red | §7's search; S-1 |
| R-3 | `b196` merges in between | P-9's home moves | D-5: the change sets are disjoint; whichever lands later carries P-9 |
| R-4 | WP3's harness change alters timing of existing click tests | Client tests move | The harness sends both event kinds in the same frame, as winit does; existing tests must pass unmodified |

---

## 15. Material (scratch, not committed)

- Game data `~/scratch/combat_wp3_data/` (`5444e12f13`): `core` AbilData:1–30 (`CAbil` default), :353–380
  (`CAbilHarvest` default); `liberty` AbilData:703–714, :1094–1099, :2241–2243; `voidmulti` AbilData:679–683,
  :1890–1901; `balancemulti` AbilData:578–582. No layer sets a queue field on any harvest ability.
- Wiki mirror `~/scratch/sc2-wiki/sc2mapster/pages/Data__Abilities__Harvest.wikitext` (timestamp 2020-11-23).

## As built

Built on branch `harvest-queue` from the plan commit `b395b4c7` by the implementation agent, 2026-12-03.

**WP1 (`e92cc02f`).** As planned, D-1 to D-4:

- `SimWorld::yields_to_queue` (`economy/harvest.rs`): `order_queue.len() > 1`, read only on a delivery tick. Its two
  call sites are `step_harvest`'s carrying branch (`step_delivery(..) && yields_to_queue(..)` → `end_task(id, None)`)
  and `step_return_cargo` after a delivery (before the resume). Q0171's (b) would be a third call site at the top of
  the empty branch; the function's doc says where.
- Module docs of `economy/harvest.rs` ("# The cycle", "# Rules"), `replace_task_order`'s doc (`economy/mod.rs`) and
  `give_rally_order`'s last sentence (`production/rally.rs`) restated.
- Tests, each run red on the unchanged tree first; the failure each showed there:

| # | Test | Failure on the unchanged tree |
|---|---|---|
| P-1 | `harvest_queue_tests::an_empty_worker_mines_once_then_moves` | after the delivery the queue was `[Harvest(0), Move]`, expected `[Move]` |
| P-2 | `harvest_queue_tests::a_queued_order_waits_for_the_gather_and_the_delivery` | front after the delivery `Harvest(0)`, expected the `Move` |
| P-3 | `harvest_queue_tests::a_carrying_worker_delivers_then_moves` | queue `[Harvest(0), Move]` after the delivery, expected `[Move]` |
| P-4 | `harvest_queue_tests::a_harvest_given_with_cargo_and_a_queue_only_delivers` | the same |
| P-6 | `harvest_queue_tests::return_cargo_yields_to_its_queue` | the same (the `ReturnCargo` turned into `Harvest(0)` ahead of the `Move`) |
| P-7 | `harvest_queue_tests::a_queued_build_runs_after_the_trip` | front after the delivery `Harvest(0)`, expected the `Build` |
| P-8 | `hidden_harvester_tests::a_queued_order_runs_after_the_delivery` | queue `[Harvest(0), Move]` after the delivery, expected `[Move]` |
| P-10 | `harvest_queue_tests::exhaustion_keeps_the_queue_until_the_trip_ends` | first half: after the trip on the second field the queue was `[Harvest(1), Move]`; the second half (`ResourceExhausted`, the `Move` at once) passed on the old tree, as planned |
| P-11 | `rally_tests::a_route_through_a_field_mines_once_and_goes_on` | "it never gathers again": `gather_ticks` 50 after the first delivery |
| P-12 | `player_view_tests::a_yielded_harvest_leaves_the_order_path` | after the delivery `[(0, Other, field), (1, Move, point)]`, expected `[(0, Move, point)]` |
| P-13 | `harvest_queue_tests::a_queued_harvest_switches_nodes_after_one_trip` | queue `[Harvest(0), Harvest(1)]` after the first delivery |

- P-5 `without_a_queue_the_cycle_never_ends` and the P-14 rotation runs (`the_yield_is_the_same_under_every_rotation`
  on P-1's and both P-3 worlds; `hidden_harvester_tests::the_housed_yield_is_the_same_under_every_rotation` on
  P-8's) are green. The harvest-queue rotation test also checks that its run yielded, so it failed on the old tree too.
- §7's restatement: `harvest_timing_tests::a_queued_order_during_the_wait_is_unchanged` keeps its name and follows
  its twin through the delivery tick, then checks the `Move` is the only order. No other test moved: `full_match_tests`,
  `golden_replay_tests`, `scenario_tests`, `checksum_state_tests`, every harvest suite, `rally_tests`,
  `player_view_tests`, `construction_lifecycle_tests`, the transport suites and the `sim_core` unit tests are green
  unmodified. S-1 to S-4 did not trigger.
- Deviations from the plan's text: P-12 checks the view written after the delivery's own tick (the queue has already
  yielded in that tick's task phase), not the tick after. P-10's setup empties the field by hand, as another
  worker's last take would; the worker finds out when it arrives (the field is out of its sight at the order).
- P-9: `b196` merged to `main` (`bb31d27b`) after WP1, so the merge of `origin/main` into this branch carries
  `extractor_wait_tests::a_queued_order_behind_the_wait_runs_after_one_trip` (D-5). Red against `main`'s
  `harvest.rs`: "it yields at the delivery", queue `[Harvest(0), Move]`, expected `[Move]`. Its builder half (nothing
  queued: gathers; a `Move` queued: walks it) passes on both trees, as planned (pinned). The merge's only textual
  conflicts were records and the doc of `replace_task_order` beside b196's new `report_task_event`.

**WP2.** B-284's row fixed; the Economy row of `DESIGN.md` §3 gains the rule and the new test file; the index row.

**WP3.** As planned, D-7:

- New module `crates/client/src/battle_input/right_presses.rs`: the system parameter `RightPresses` (the frame's
  `WindowEvent` reader and a `Local<Option<Vec2>>` holding the primary window's cursor at the end of the previous
  frame) and the pure fold `fold_right_presses` (a `CursorMoved` of the window moves the running cursor, a
  `CursorLeft` clears it, each right `Pressed` reports the running cursor). Four unit tests cover press order,
  the previous frame's cursor, other buttons and windows, and a press after the cursor left.
- `battle_input/mod.rs`: the right-press branch of `handle_normal_pointer` moved to `issue_right_presses`, called
  after it, which issues `issue_pointer_order` once per reported press at that press's cursor, clamped by the
  extracted `BattleView::clamp_to_viewport` (the rule of `cursor_in_viewport`). The gates stay per frame. The frame's
  events are consumed on every path (the early return, targeting mode, no window), so no press carries over.
  `BattleView::windows` now yields the window's `Entity` too. Targeting mode's right press still cancels the mode.
- Harnesses: `battle_harness.rs` `move_cursor` and `send_mouse` also send the `WindowEvent` copy, as winit does, and
  gain `right_clicks_in_one_frame`; `skirmish_pilot.rs` sends the copies too (its `fly` system takes one more event
  writer).
- P-15 `battle_input_tests::two_right_presses_in_one_frame_issue_two_orders`, red on the old `battle_input/mod.rs`:
  "shift true: one order per press", 1 pending order where 2 were expected.
