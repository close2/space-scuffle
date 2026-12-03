# Blueprint: A Worker Sent to an Extractor Under Construction Waits and Then Gathers (B-196)

This plan settles bug B-196 of the register against StarCraft II 5.0.14, on the movement pipeline `Horizon` (plan
[`2026-11-28-unified-crowd-horizon`](2026-11-28-unified-crowd-horizon.md)):

> A worker can be sent to an extractor under construction in 5.0.14 (LotV): it waits beside it, collision
> suppressed, and gathers when construction ends. Here `Harvest` on an unfinished extractor is refused
> (`ExtractorRequired`).

The mechanic touches four places: the harvest admission, the harvest task's step, the builder at completion, and the
client's right-click rows. Collision suppression, which the triage of plan
[`2026-12-02-small-fixes-round`](2026-12-02-small-fixes-round.md) listed as a contact-solver change, turns out to
need none (D-4): a worker under a `Harvest` order is already a ghost in every pipeline, `Horizon` included.

A full plan is required (charter §6): a new mechanic in the economy across several packages (simulation and client).
It moves no golden replay and needs no checksum schema change (§5).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-03 against `main` at
`c6118ea0` and the tree being merged as Horizon, branch `horizon-wp24` at `7984f224`. Nothing here starts before
Horizon is on `main` (§10).
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D |
| Owner, 2026-11-29: allies may nudge attackers only within their weapon band; Hold Position never moves; enemies never push | Standing rule; a waiting worker is a ghost and pushes no one (D-4) | §6 P-6 |
| Q0107 (hidden harvesters, defaults): a housed worker comes out where it went in | Unchanged | D-3 |
| Q0002: scoping is the agent's call if written down | Standing rule | §13 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §10 |
| New owner question | None (§12) | — |

---

## 1. Summary

| Item | Today | After this plan |
|---|---|---|
| `Harvest` on a geyser under the player's own unfinished extractor | Refused, `ExtractorRequired` | Admitted (D-1) |
| The worker's task | — | Walks to the extractor's edge as to a finished one, waits there (not idle, a ghost to other units, not inside), and claims the node on the first tick the extractor is complete (D-2, D-4) |
| The extractor destroyed or cancelled while workers wait | — | Their orders end with `ExtractorLost`, as when a finished extractor dies (D-3) |
| The builder of an extractor | Its order ends at completion | A builder working at the extractor on its completion tick, able to gather gas and with nothing queued behind its build, gathers from it (D-5) |
| Right-click with workers on one's own unfinished extractor | `Construct`, else `Move` | `Construct` while no builder works at it; otherwise `Harvest`; then `Move` (D-6) |
| Status text for `ExtractorRequired` | "this gas node needs your completed extractor" | "this gas node needs your extractor" (D-6) |

---

## 2. What StarCraft II does

### 2.1 Sources

Game data is SC2GameData `5444e12f13` under `~/scratch/combat_wp3_data/<layer>/`. [DATA] is the data, [NOTE]
Blizzard's patch notes, [INF] an inference stated as such. Durations convert at 1 Normal second = 17.857 ticks
(25 ticks per second at Faster speed, as `statuses.ron` does).

| # | Claim | Evidence | Kind |
|---|---|---|---|
| S1 | Every gas structure, while under construction, runs `WorkerPeriodicRefineryCheck`: every 0.25 s (4.46 ticks) it searches for workers; the behaviour is removed when construction ends (`RemoveValidatorArray CasterUnderConstruction`) | `voidmulti` BehaviorData:1121–1126; linked by `Assimilator`, `AssimilatorRich`, `Extractor`, `ExtractorRich`, `Refinery` (`voidmulti` UnitData:53, :60, :382, :552, :1463, :1466); `CasterUnderConstruction`, `voidmulti` ValidatorData:972–974 | [DATA] |
| S2 | The search (`WorkerVespeneProximitySearch`) finds workers of any player around the structure (radius 0.3, `ExtraRadiusBonus 1`, extended by unit radius) and applies `WorkerStartStopIdleAbilitySet` to each that passes four validators: its order queue gathers this structure **or** it is constructing this refinery (`WorkerCasterGatheringThisCombine` = `WorkerGatheringThis` ∪ `WorkerConstructingThisRefinery`, `TerranBuild` command 3); it is within 0.3 of it (`WorkerWithinRangeOfRefinery`); it is not already in the channel (`WorkerNoIdleChannelOrder`); it carries no gas (`WorkerNotCarryingVespeneUnnamed`, not defined in any layer of our copy, **verify**) | `voidmulti` EffectData:2554–2569; ValidatorData:945–970 | [DATA] |
| S3 | The set gives the worker `WorkerVespeneWalkingPreCast` (collision suppressed) for 0.5 s, removes its gather order, and issues `WorkerStopIdleAbilityVespene` on the structure, preempting | `voidmulti` EffectData:2570–2605; BehaviorData:1138–1146 | [DATA] |
| S4 | `WorkerStopIdleAbilityVespene` targets only a structure that is under construction and owned by the worker's player (`TargetFilters Visible,UnderConstruction;Self,Ally,Neutral,Enemy,Dead,Hidden`), range 0.3, uninterruptible in its wait and prep. It applies `WorkerVespeneWalking` (collision suppressed, deceleration × 0.4, a channel) and creates `WorkerChannelStopIdle`, a channelled persistent that lasts while the structure is under construction (`PeriodicValidator IsUnderConstruction`) | `voidmulti` AbilData:1874–1888; BehaviorData:1127–1137; EffectData:2607–2614; ValidatorData:975–977 | [DATA] |
| S5 | When the persistent ends, its final effect issues the worker's gather order on the structure (validator `NotUnderConstruction`, so only on a completed one) and removes the walking behaviour | `voidmulti` EffectData:2615–2650; `NotUnderConstruction`, `liberty` ValidatorData:143–145 | [DATA] |
| S6 | 5.0.14 counts such a worker as not idle: "Workers waiting for Refinery, Extractor or Assimilator to finish do not count as idle" | [5.0.14 patch notes](https://news.blizzard.com/en-gb/article/24162754/starcraft-ii-5-0-14-patch-notes) | [NOTE] |
| S7 | So the mechanic is: a worker whose gather order targets its player's unfinished gas structure walks to it; once within 0.3 of its edge it waits there, colliding with no unit, until construction ends, then gathers. The SCV constructing a refinery joins the same wait and gathers when it finishes | S1 to S6 | [INF] |
| S8 | That `CAbilHarvest` admits a gather order on an unfinished gas structure is engine behaviour, not data: `WorkerGatheringThis` can only match if it does | `core` AbilData:353–380 (no target filter in data); S2 | [INF], **verify** |
| S9 | What a player's own order does to a waiting worker: the channel's wait and prep are uninterruptible (S4), but a player's order replaces a channel in the engine; whether the persistent's final gather then still preempts it is not in data | S4, S5 | **verify**; this plan's reading is D-3 |

### 2.2 The rules that follow

1. **Admission.** A worker may be ordered to gather from a geyser whose gas structure is its player's own, alive and
   under construction (S4, S8). Another player's, or none, stays refused.
2. **Approach and wait.** It walks to the structure's edge as to a completed one (the contact rule of plan
   `2026-11-20-resource-footprints` D-7 is our "within 0.3"), and waits there, outside the structure.
3. **Collision.** While it approaches and waits it collides with no unit (S3, S4).
4. **Not idle** (S6).
5. **Completion.** On the tick construction ends it gathers: it enters the node's line as any arriving worker
   does (S5).
6. **Loss.** If the structure dies or is cancelled, the wait ends and the worker is left without the order (the final
   gather's validator fails, S5).
7. **The builder.** A worker that constructs the structure gathers from it when it finishes (S2's second branch).

---

## 3. Diagnosis (on `horizon-wp24` `7984f224`, read from the code)

- **Admission.** `SimWorld::admit_harvest` (`crates/sim_core/src/economy/harvest.rs`) refuses with
  `GameCommandError::ExtractorRequired` when `gather_site(player, node)` is `None`; `gather_site` for gas requires
  `extractor.owner == player && is_alive && is_completed && is_gas_extractor`.
- **The task.** `step_harvest` sets `is_mineral_walking = true` at its top, then, with no gather site, ends the task
  with `TaskEventKind::ExtractorLost`.
- **Collision.** `Entity::passes_through_units` is `is_hidden() || is_mineral_walking || suppress_collision`. Every
  pipeline reads it: the steering snapshot leaves such a body out (`prepare_movement_snapshot`,
  `movement/locomotion.rs`), and the contact phases mark it a ghost (`movement/collision.rs`, `movement/solver.rs`,
  `solver/horizon_pass.rs`, `horizon_band.rs`, `horizon_primitives.rs`), which forms no pair.
- **The line.** Claims are resolved after every task step by most ticks waited (`task.wait_ticks`), then the lowest
  `EntityId` (plan `2026-11-23-harvest-occupancy` D-2); `wait_ticks` is hashed.
- **Construction.** `crates/sim_core/src/production/construction.rs`: the foundation advances one tick for each tick a
  builder works at its edge; completion sets `is_completed = true`. Builders' orders end at completion. Any capable
  unit resumes a paused foundation with `Construct`.
- **Rallies.** A rally to a node issues `Harvest` through `admit_harvest`, falling back to `Move` when refused
  (`production/rally.rs`), so rule 1 reaches rallies with no change there.
- **The client.** `friendly_rows` (`crates/client/src/battle_input/context_order.rs`) offers `Construct` for any
  foundation, `Harvest` only for a **completed** extractor; `status.rs` names `ExtractorRequired` "this gas node needs
  your completed extractor".
- **Acquisition of the next node** (`next_node`) reads `gather_site`, so it never chooses an unfinished extractor.

---

## 4. Design decisions

### D-1. Admission: an own unfinished extractor is a gas site to wait at

`gather_site` keeps its meaning (a site one can gather from now). A sibling,
`pending_gas_site(player, node) -> Option<(Footprint, PlacedFootprint)>`, returns the same shape for a gas node whose
occupying structure is `player`'s, alive, a gas extractor, and **not** completed. Both share one private helper that
finds the structure over the node, so neither repeats the cell lookup.

`admit_harvest` admits when either is `Some`; `ExtractorRequired` keeps its meaning for "no extractor of yours over
this node". An exhausted node is refused as today. No new command or order: the order is `Harvest { target }`.

### D-2. The task waits at a pending site

In `step_harvest`, after the exhaustion branch:

```text
match (gather_site, pending_gas_site) {
    (Some(site), _)    => step_gather(site)                 // unchanged
    (None, Some(site)) => step_wait_for_site(site)          // new
    (None, None)       => end_task(ExtractorLost)           // unchanged
}
```

`step_wait_for_site` approaches the shape with `approach_shape` (the same contact goal a finished extractor gives).
On `Arrived` it stands (`halt_task`, animation `Idle`) and counts `task.wait_ticks` up by one, **without** a claim:
the node cannot be granted while the extractor is unfinished. So on the completion tick every waiting worker enters
the claim resolution with the ticks it has waited, and the first to arrive is granted first, by the existing rule.
No new state: the wait is derived each tick from the order and the extractor.

- **Completion timing, order-independent.** A foundation completes inside phase 4, in the step of the builder whose
  work finishes it (`step_construct` → `work_on_foundation` → `finish_structure`). Waiters stepped before that builder
  would see it unfinished and waiters stepped after it finished, so on that tick only some would claim: an outcome
  decided by entity order. Rule: **an extractor completed during this tick's task phase is still a pending site for
  the rest of that phase.** `finish_structure` pushes the foundation's id onto a transient list in the economy
  workspace (cleared when phase 4 starts, never hashed, never read after the phase), and `gather_site` treats a listed
  structure as pending. Every waiter therefore claims on the tick after completion, together, and the claim
  resolution's existing rule decides. 5.0.14 notices completion through its persistent's periodic validator (S4),
  at most a period later (**verify** the persistent's period); ours is one tick after completion, a minor detail
  difference recorded in the fixed row.
- **Housing.** A waiting worker is not housed (`housed_in` stays `None`); it enters the extractor only when granted,
  as today (plan `2026-11-24-hidden-harvesters` D-2).
- **Carrying gas.** A worker holding cargo delivers first, as today (the carrying branch runs before any site
  check), which also covers S2's "carries no gas".

### D-3. Loss and interruption

- **Destroyed or cancelled** (`CancelConstruction` removes the foundation through the death path): the next step
  finds neither site and ends the task with `ExtractorLost`, the event a finished extractor's death raises. The worker
  stands with its remaining queue.
- **Another player's order** replaces the `Harvest` order as for any task order; nothing re-issues the gather
  afterwards (S9 **verify**; the alternative, a preempting gather on completion, would override a player's command).
- **A queued order behind the wait** runs only when the `Harvest` ends, as today for any harvest. **Correction (2026-12-03):** a `Harvest` ends at the worker's next delivery when an order is queued behind it, so such an order runs after one trip (B-284, plan [`2026-12-03-harvest-yields-to-queued-orders`](2026-12-03-harvest-yields-to-queued-orders.md) D-5).

### D-4. Collision: no contact change (SuppressCollision)

S3 and S4 suppress the waiting worker's collision. Ours already does more: `step_harvest` marks every worker under a
`Harvest` order `is_mineral_walking`, so it passes through units on its walk and while it waits, in every pipeline.
The contact solver and `Horizon` need no change. A waiting worker is a ghost; it pushes no one and is pushed by no one,
so the owner's contact rules hold trivially. P-6 pins it under `Horizon`. S4's deceleration × 0.4 acts on a worker
that stands, so it changes nothing (§13 F-1).

### D-5. The builder gathers from its extractor (S2, second branch)

A builder's `Construct` order on a gas extractor ends because the extractor completed in two places of
`step_construct`: the builder whose work finishes it (`TaskEventKind::StructureCompleted`), and any other builder at
its edge whose next step finds `construction` gone (`end_task(id, None)`). In both, a builder whose archetype's
`HarvesterSpec` allows `Gas` and whose queue holds nothing after that order has its order replaced by
`Harvest { node }` instead (through `replace_task_order`, so the task state starts fresh; the `StructureCompleted`
event is still raised). It is already at the edge, and claims with the other waiters on the next tick (D-2's
completion rule). The node is the gas node under the extractor (the cell lookup D-1 shares).

- **Capability-driven.** No race or unit is named: any builder that can gather gas. In 5.0.14 only the SCV constructs
  (S2's `TerranBuild`); our construction model lets every faction's builder work at a foundation, so the rule applies
  to whatever builds. If plan [`2026-12-02-morphs-larva-warpin-power`](2026-12-02-morphs-larva-warpin-power.md) lands
  first and changes who builds an extractor, D-5 follows its model unchanged.
- **Queued orders win.** A builder with orders queued behind its build keeps them (S9 **verify**: 5.0.14's
  preempting channel would run first). Minor difference, recorded.
- **Separable.** D-5 is WP2 alone and may be dropped without touching D-1 to D-4.

### D-6. The client

- `friendly_rows`: for one's own unfinished gas extractor the rows are `Construct` when no builder works at the
  foundation (it is paused), otherwise `Harvest { node }`, then the ground `Move`. A member that cannot take the first
  row takes the next, as today. "A builder works at it" is read from the foundation's `Construction::last_worked_tick`
  (worked on the latest simulated tick), through one documented read-only accessor in `production` if the field is
  not public to the client (**verify**).
- `status.rs`: `ExtractorRequired` reads "this gas node needs your extractor".
- No new HUD: the client has no idle-worker control (S6 is met by the order: a waiting worker has a front order, so
  `Entity::is_idle` is false).

---

## 5. Determinism and checksum

- **No new state.** The wait is derived from the order, the extractor's `is_completed` and the worker's position;
  `wait_ticks` is already hashed. The list of extractors completed this phase (D-2) is a transient of phase 4,
  cleared at its start and never read after it, so no restored world can see it. Checksum schema unchanged.
- **Order.** Admission reads state at command time (phase 2); the task step and claim resolution are already
  order-independent (claims are resolved after every task step). D-5 runs in the completion step, in entity order,
  and writes only its builders' orders.
- **Goldens and sandbox.** Neither harvests nor builds an extractor (plan `2026-11-24-hidden-harvesters` §5): both
  reproduce byte for byte; WP1 and WP2 run them to show it.
- **Throughput.** One extra lookup per harvest step with no completed site; the throughput bench does not harvest.

---

## 6. Acceptance: principled properties (fixed before implementation)

New file `crates/sim_core/tests/extractor_wait_tests.rs` unless noted; worlds are built through public APIs on
scratch archetypes (an extractor with a short build time, a gas harvester), plus one shipped-catalog world.

| # | Property | Test |
|---|---|---|
| P-1 | `Harvest` on one's own unfinished extractor is admitted; on another player's, or a bare geyser, `ExtractorRequired` | `admission_accepts_only_ones_own_unfinished_extractor` |
| P-2 | The worker walks to the extractor's edge, then stands there (`Idle`), outside it (`housed_in` none), not idle (`is_idle` false), its order kept, until completion | `a_worker_waits_beside_an_unfinished_extractor` |
| P-3 | On the tick after completion every waiting worker claims, whatever the builder's and waiters' entity ids; the grant goes to the one that waited longest, then the lowest id; the granted worker is housed if the extractor hides harvesters | `completion_grants_by_arrival_order` |
| P-4 | Destroyed or cancelled: each waiting worker's order ends with `ExtractorLost`; its queue is kept | `losing_the_extractor_ends_the_wait` |
| P-5 | A new player order during the wait replaces it; nothing gathers on completion | `a_new_order_ends_the_wait` |
| P-6 | Under `Horizon`, another unit walks through a waiting worker; no contact pair forms with it; neither moves the other | `a_waiting_worker_is_no_body` |
| P-7 | A rally to a node under one's own unfinished extractor issues `Harvest` and the new unit waits | `a_rally_to_an_unfinished_extractor_waits` |
| P-8 | A worker carrying minerals ordered to the unfinished extractor delivers first, then walks and waits | `cargo_is_delivered_before_the_wait` |
| P-9 | The builder able to gather gas, with nothing queued, gathers at completion; one with a queued order follows its queue; a builder that cannot gather gas stands as today (WP2) | `production` tests: `the_builder_gathers_from_its_extractor` |
| P-10 | `next_node` never chooses an unfinished extractor (unchanged behaviour pinned) | `harvest_occupancy_tests` |
| P-11 | Determinism: the same checksums for movement order rotations 0, 1 and 7 on P-2 to P-4's worlds | each |
| P-12 | Client: right-click rows on one's own unfinished extractor, paused (`Construct`) and worked (`Harvest`); the status text | `context_order` and `status` unit tests |

---

## 7. Worlds that move

None of record: no matrix battle, showcase, golden or sandbox harvests from an extractor under construction or builds
one (WP0 confirms by search of the fixtures). The economy tests that build an extractor with a builder that can gather
gas are the only ones D-5 may move; each is restated with a comment citing D-5.

---

## 8. Stop rules

| # | Condition | Action |
|---|---|---|
| S-1 | A golden, the sandbox or any matrix battle moves | Stop: something beyond D-1 to D-5 acted |
| S-2 | A waiting worker forms a contact pair, pushes or is pushed under any pipeline | Stop: the ghost predicate does not cover it |
| S-3 | A worker is granted a node of an unfinished extractor, or gathers from one | Stop |
| S-4 | A determinism difference between builds or movement order rotations | Stop |

---

## 9. Client consequences

D-6 only. The waiting worker's look is the existing `Idle` animation at the extractor's edge. No media, shader or
asset changes.

---

## 10. Work packages (commit order)

Base: `main` after Horizon's merge. No package edits `crates/sim_core/src/movement/`. Each package hands back after
`cargo gate quick` and its tests; a verifier runs `cargo gate package` on the final tree (Q0061).

### WP0: records (XS, docs)

`DESIGN.md` §4 B-196: restated with S1 to S6 and pointing to this plan ("open; plan
`2026-12-03-worker-to-unfinished-extractor`"); plan `2026-11-24-hidden-harvesters` D-12 gets a one-line pointer.
Fixture search for §7.

### WP1: admission, wait, completion and loss (M; `sim_core`; B-196)

D-1 to D-4. Tests P-1 to P-8, P-10, P-11. The client's `status.rs` text (D-6, second item) moves with the error's
meaning in the same package.

### WP2: the builder (S; `sim_core` `production`)

D-5. Test P-9; restatements per §7.

### WP3: the client's right-click (S; `client`)

D-6 first item, and the accessor if it is new. Test P-12.

### WP4: bookkeeping (XS)

B-196 fixed with commits; the Economy subsystem row of `DESIGN.md` mentions the wait; `## As built`; the index row to
`Done`.

---

## 11. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_core/src/economy/harvest.rs` | 1 | `pending_gas_site`, admission, `step_wait_for_site`, module docs ("Gas yields only through a completed extractor…" gains the wait) |
| `crates/sim_core/src/economy/mod.rs` | 1 | `ExtractorRequired`'s doc |
| `crates/sim_core/src/production/construction.rs` | 2, 3 | D-5 at completion; the accessor (if new) |
| `crates/client/src/battle_input/context_order.rs`, `crates/client/src/battle_pipeline/status.rs` | 1, 3 | D-6 |
| Tests of §6 | 1–3 | |
| `DESIGN.md`, this plan, `docs/plans/README.md` | 0, 4 | records |

---

## 12. Owner question

None. The mechanic is in 5.0.14's data (S1 to S5) and its patch notes (S6). The two unread details (S8 admission, S9
interruption) are read the way that keeps a player's command authoritative, and are recorded.

---

## 13. Out of scope and decisions recorded (Q0002)

- **F-1: `DecelerationMultiplier 0.4`** of `WorkerVespeneWalking`: acts on a standing worker; no effect in our model.
  Mover modifiers in general are plan `2026-12-03-slowing-and-no-deceleration` §13 F-1.
- **F-2: the 0.25 s search period** (S1): ours notices completion within the tick; minor detail difference (D-2).
- **F-3: other players' workers.** The search finds workers of any player (S2), but the channel admits only one's own
  structure (S4); an enemy worker sent to one's extractor is refused at admission here. Same outcome.
- **F-4: rich geysers** follow by data (their structures carry the same behaviour, S1); no separate rule.
- **F-5: idle-worker UI.** None exists in the client; S6 is met by the order.

---

## 14. Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| R-1 | `wait_ticks` counting before completion favours early arrivals over the line's existing waiters | None: no worker can be in the line of an unfinished extractor | D-2 |
| R-2 | The morphs plan changes construction first | D-5 conflicts | D-5 is separable (WP2) and follows that plan's builder model |
| R-3 | Client row order surprises players who meant to resume construction | A worker waits instead of building | D-6 offers `Construct` first whenever the foundation is paused |

---

## 15. Material (scratch, not committed)

- Game data `~/scratch/combat_wp3_data/` (`5444e12f13`): `voidmulti` BehaviorData:1121–1146, EffectData:2554–2650,
  ValidatorData:945–977, AbilData:1874–1888, UnitData (the five gas structures); `liberty` ValidatorData:143–145;
  `core` AbilData:353–380.
- 5.0.14 patch notes, read 2026-12-02.

---

## As built

Built on branch `b196` from `main` `907bbe81` (Horizon on `main`).

| WP | Commit | What |
|---|---|---|
| WP0 | `af0d17f1` | B-196 restated with S1 to S6; pointer from plan `2026-11-24-hidden-harvesters` D-12. Fixture search (§7): no golden, matrix battle, sandbox or scenario issues `Harvest`, `Build` or `Construct`; the harness's geysers are scenery |
| WP1 | `f8a0316f` | D-1 to D-4 and the status text of D-6 |
| WP2 | `237b8369` | D-5, and `Construction::is_worked_on` (the accessor of D-6, which rode in this commit with `construction.rs`) |
| WP3 | `f93f589d` | D-6's right-click rows |
| WP4 | this commit | Records |

**As planned.**
- D-1: `gather_site` and `pending_gas_site` share `own_gas_extractor(player, node) -> (structure, ready)`
  and `structure_site`. `admit_harvest` admits when either is `Some`; `ExtractorRequired` reads "needs your
  extractor" in its doc, its `Display` and the client.
- D-2: `step_wait_for_site` (approach the shape, stand `Idle`, count `wait_ticks`, no claim). The transient
  list is `EconomyWorkspace::completed_this_phase`, pushed by `finish_structure` and cleared at the **start
  and the end** of `update_unit_tasks` (after claim resolution), so no other phase reads it. While listed, an
  extractor is pending, and `next_node` and moving on (both read `gather_site`) skip it for that phase.
- D-3, D-4: no code beyond D-2. No file under `crates/sim_core/src/movement/` changed.
- D-6: `friendly_rows` offers `Construct` on one's own unfinished extractor only while
  `Construction::is_worked_on(Tick(world.current_tick))` is false, and `Harvest { node }` on an extractor that
  is completed or worked on.

**Decisions made while building (Q0002).**
- **D-5's "allows Gas".** `HarvesterSpec` has no gather-kind restriction: every harvester gathers any kind
  (admission admits any harvester), and `acquires` only governs moving on. So D-5's test is "the builder's
  archetype has a `HarvesterSpec`". The no-harvester case of P-9 removes the capability on a scratch catalog.
- **D-5's "a builder working at the extractor on its completion tick"** is read exactly: the extractor is in
  `completed_this_phase` **and** the builder is within construction reach of its site (`within_reach`). A
  builder still walking to the foundation, or one whose `Construct` reaches a long-completed extractor, ends
  its order as before.
- **Event without ending.** `SimWorld::report_task_event` raises a `TaskEvent` without touching orders;
  `end_task` uses it, and D-5 raises `StructureCompleted` through it before replacing the order.
- **A cancelled extractor** is dead from the command phase (`cancel_foundations` sets its health to 0), so
  its waiters' orders end with `ExtractorLost` on the cancel's own tick, not the next one; P-4 counts the
  events of the loss tick.
- **The client rally** (`rally_target`) still sets a unit rally on one's own unfinished extractor, as before
  (`a_click_sets_the_rally_its_target_means` unchanged: "an unfinished extractor stays a unit"). A rally to the geyser node itself reaches the wait
  (P-7). Making a right-click rally on an unfinished extractor a node rally is out of scope; recorded here
  for a later round.

**Tests.**
- `crates/sim_core/tests/extractor_wait_tests.rs`: P-1 `admission_accepts_only_ones_own_unfinished_extractor`,
  P-2 `a_worker_waits_beside_an_unfinished_extractor`, P-3 `completion_grants_by_arrival_order` (builder id
  lowest and highest, near waiter's id lower and higher) and `an_equal_wait_grants_the_lower_id`, P-4
  `losing_the_extractor_ends_the_wait` (cancelled and destroyed), P-5 `a_new_order_ends_the_wait`, P-6
  `a_waiting_worker_is_no_body` (Horizon: the walker's trace equals the trace with no worker there, the waiter
  never moves; a stopped worker there is met), P-7 `a_rally_to_an_unfinished_extractor_waits`, P-8
  `cargo_is_delivered_before_the_wait`; P-11 checksums equal for rotations 0, 1 and 7 on P-2, P-3 and P-4.
- P-9 `the_builder_gathers_from_its_extractor` in `construction_lifecycle_tests.rs`; P-10
  `a_dry_geyser_never_sends_its_worker_to_an_unfinished_extractor` in `harvest_occupancy_tests.rs` (on a
  scratch catalog whose harvester acquires gas, so only the extractor's state can refuse).
- P-12: `a_worked_unfinished_extractor_is_waited_at` (context order) and
  `a_gas_node_without_your_extractor_asks_for_an_extractor` (status).
- §7 restatements: none needed; no existing test ran an extractor build to completion with a free harvester
  builder. Goldens, checksum-state tests and the harvest, rally, construction and hidden-harvester suites
  are unchanged (no stop rule fired).
