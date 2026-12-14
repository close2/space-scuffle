# Evidence: StarCraft II 5.0.14 mechanic gaps (plan `2026-12-12-sc2-mechanic-gaps`)

This file records what was read and measured for plan
[`2026-12-12-sc2-mechanic-gaps`](../plans/2026-12-12-sc2-mechanic-gaps.md). Scratch material, never committed, is in
`~/scratch/gaps-build/`.

**Trees.** Base: `origin/main` `3263338f` (the plan, on `d370752f`), branch `gaps-build`; round A merged
`origin/main` `b9aa96bc` (Q0216 closed: U-37 (b), the rest the defaults).

## 1. WP0: verify items

Each item was settled by reading the code named; none contradicts §2.2 or a Q0216 default, so S-G9 did not fire.

| # | Finding |
|---|---|
| V-1 | **Holds.** `resolve_instant_shot` (`combat_resolution.rs`) handles an attacker-impact splash with no direct strike: `area_at_attacker` searches around the release position, on the attacker's own combat plane and from its heading when the target is gone, with radius 0, and calls `apply_splash(source, splash, area, None)`; `strike_area` then strikes structures through `structure_strike` as for the attack (B-82). The other-level strike is a separate call that needs a target. `resolve_detonation` therefore builds the same `HitSource` and `ResolvedHit` and calls `apply_splash` directly, skipping the other-level call (D-3); no combat code is copied (S-G5 does not fire). |
| V-2 | **Order recorded.** Deaths are detected by life at zero and reaped once per tick in `reap_dead_and_emit_shatter` (`world.rs`): the channel pass, hangar members, housed and consumed builders, then `reap_transport_groups`, which removes the dead in sorted death groups. The death burst runs first in that function, before the channel pass, in `EntityId` order over a retained list, repeated until a pass finds no new burster; each burst marks its unit, so the loop ends in at most one pass per entity. A unit killed by a burst is reaped in the same tick by the passes that follow. |
| V-3 | **Holds.** `admit_cast` (`world/abilities.rs`) reads the caster's archetype abilities whatever its kind; a completed, powered structure entity casts an `InstantSelf` ability through `CastAbility` as a unit does. It refuses any caster with `channeling_remaining_ticks > 0`, so `Detonate`, which D-3 allows during a mode channel, is admitted on its own path (WP2). |
| V-4 | **Holds in outcome; no new field.** A consumed builder hides through `lay_consumed_foundation` (`production/consumed.rs`); the foundation is placed for the builder's current owner (the controller). The hidden bearer ends Neural Parasite's channel on the next pass (`ChannelEnd::TargetLost`, the 5.0.14 `NotHidden` rule), and `settle_control` returns the builder to its original owner at once. Its supply is held by `supply_owner()` (the original owner) before and after, so the ledger is unchanged. A cancel then brings it out as its original owner's (N3's end state), and completion removes it. The one difference from N3 (the builder is its original owner's, not the controller's, while hidden) is not observable: a hidden builder is not seen, targeted or commanded, and it is removed with no credit. Recorded; no amendment field is needed. |
| V-5 | **A code change is needed (WP4).** `admit_morph` (`production/morph.rs`) charges minerals, gas **and** the supply increment to the commanding player's slot, while `validate_supply_ledger`, the morph's finish and its cancel count the increment in `supply_owner()`'s ledger. A controlled unit's morph would break the ledger. WP4 charges the minerals and gas to the commanding player (the controller) and the supply increment, with its cap check, to the unit's supply owner (U-41). A cancel keeps today's rule (the refund goes to the supply owner), recorded as F-W4 below. |
| V-6 | **U-43's default.** No data states which armour `ArmorDisabledWhileConstructing` disables; D-8 disables life armour and its upgrades and keeps shield armour. |
| V-7 | **One row differs: B-362 registered.** Census of `units.ron` modes against their stance's deceleration (a stop takes more than one tick when `deceleration < max_speed`): every burrowing row but one, the Siege Tank, Thor and Ghost analogues brake at once (deceleration 3.136 per tick); the Viking, Liberator and Observer analogues glide (D-6); the Banshee analogue's cloak is transient (no channel, velocity kept). The **Drone analogue** (`nectar_worker`, speed 0.1575, deceleration 0.0078 per tick) brakes over about 20 ticks, and its `BurrowDroneDown` keeps the `CAbilMorph` default `WaitUntilStopped 1` (M5): 5.0.14 decelerates, then channels; we stop it at once. Registered as B-362 in `DESIGN.md` §4, not fixed by this plan. |
| V-8 | **Partly: WP8 must widen two client paths.** The card shows a cast button only for `cast_of_ability` (`battle_pipeline/commands.rs`): `InstantSelf` abilities with an `Effect` tree, not `Detonate` or `Salvage`. Its Cancel entry reads `ChannelStateView::cancelable`, which `player_view.rs` publishes only for a spell channel (`Entity::channel`), not for a mode channel. The autocast button and the rally card read data and need no change. Both are client work already in WP8's scope (D-11); neither touches §2.2. |

### 1.1 Findings recorded during the build

| # | Finding | Decision |
|---|---|---|
| F-W1 | WP1: a non-queued `SwitchMode` that reverses an interruptible channel (Unburrow while burrowing, the Thor's switch back) ends the channel and is counted as taken; one in the channel's own direction is refused as before (`StanceRefuses`) | The player's intent, with no restart of the channel |
| F-W4 | WP4: a cancelled morph of a controlled unit refunds its supply owner (today's rule), though its controller paid | Kept: `MorphProgress` records no payer; a payer field would be a hashed change outside this plan. Proposed to the orchestrator with round A's hand-back |
| F-W5 | WP3: the unburrow autocast's enemy test reads the vision of the previous tick's vision phase, as acquisition's prepared reads do, and walks the entities rather than the spatial hash (which holds the previous tick's positions during upkeep) | Recorded in `world/auto_leave.rs` (PERFORMANCE RATIONALE) |

## 2. Round A: S-G1 (WP1–WP4 latent)

**S-G1 did not fire.** The golden replays (`sim_core` `golden_replay_tests`) ran green after WP1 (`caadbc81`) and
after WP3 (`a637ccc5`). The quick gate's first run, on the merged tree `e4d64713` (WP0–WP4 on `origin/main`
`b9aa96bc`), ran 232 targets: `golden_replay_tests`, `determinism_lockstep_tests`, `coven_mirror_tests`, every
`horizon_*` pin and `sim_fixtures` `trace_tests` passed, as did `showcase_storyboard_tests`. The matrix
(`sc2_who_wins_matchup_matrix_tests`) is not in the quick tier; its run on the final tree is in the round's hand-back.
The plan predicted no pinned world would move (§8): every new rule is off in every shipped world (an interruptible
channel ends only on a Cancel or an order given while it runs; no script issues Explode or the unburrow switch; the
death burst is authored off until WP7; no script casts Neural Parasite).

Four suites failed on that run, each a designed consequence, not a moved world; fixed in `2fc2ad1f`:

| Suite | Why | Fix |
|---|---|---|
| `sim_core` `stance_orders_tests` P-1, P-2 | An immediate Stop or attack given to a burrowing Roach analogue now ends the burrow (U-40) where the test expected the order judged against the burrowed stance | An immediate order in an interruptible channel is compared with a Cancel given just before it |
| `sim_core` `runtime_catalog_tests` `an_edited_splash_impact_moves_the_burst` | Its edit centres the Baneling row's area on the target, which a detonation may not carry (D-3 validation) | The edit also removes the row's detonation and Explode |
| `sim_fixtures` `matchup` `mode_commands_precede_the_standing_order_which_survives_the_switch` | Its battle picks the first mode that takes Hold Position, now an interruptible switch, which the standing order ends | It picks a mode whose entering channel runs on. The matrix itself is unchanged: its one burrowing side (battle 21) gives no standing order |
| `workspace_checks` `charter` C7 | `AutoLeaveDef::range` is one more authored `f32` in `catalog.rs` | The allowlist counts it, with its reason |

The gate's report called three of these flaky: they passed on its rerun because the fixes were written while it ran.
They are not flakes.

## 3. Round B: base records and the §8 counters (before WP6; R-A1)

**Tree.** The counters ran on `7547f50f` (WP0–WP4 and Amendment 1, schema 89) with a scratch patch
(`~/scratch/gaps-build/counter.patch`, never committed) over the release `sim_core` and `sim_fixtures` suites,
`client_diagnostics`' showcase suites and the throughput bench (`~/scratch/gaps-build/RUN-base.sh`, log
`RUN-base.log`): 188 suites, all green. The matrix's outcome per battle and seed is in
`~/scratch/gaps-build/matrix-outcomes.log` (248 lines, 62 battles × 4 seeds).

| Event (§8) | Count | Where |
|---|---:|---|
| (a) a strike on a foundation with life armour > 0 | 107 | 103 on the Nydus Worm analogue (keeps its armour: `false`, R2) in three Nydus tests; 4 others: `a_destroyed_foundation_takes_its_builder_with_it` (1), `losing_the_extractor_ends_the_wait` (3). No golden, pin or matrix battle |
| (b) a death of a detonating unit other than its own burst | 203 | Matrix battles 11a (1 event, seed 11) and 32 (26 events, every seed); `no_battle_times_out_under_horizon_where_solver_resolves_it` (169); the scratch-row test (6) |
| (c) a gliding mode's channel begun at speed | 5 | `every_archetype_fighting_and_casting_publishes_only_what_the_rule_allows` (4), `p2_the_researched_cannon_reaches_the_far_circle` (1). No golden, pin or matrix battle |
| (d) Abduct's contact on a unit whose modes change its plane | 0 | — |

So WP6 is predicted to move no golden, pin or matrix battle beyond the schema step; WP7 moves matrix battles 11a and 32
and the Horizon battle-check test that counts (b).

**Callgrind base** (`64x64, 400`, B-348 WP3's driver `~/scratch/b348-build/cgdriver/make.sh`, outputs
`~/scratch/gaps-build/callgrind/base-*.out`): 0 ticks 201,347,686 Ir, 300 ticks 26,068,205,326 Ir, so
**86,222,859 Ir per tick**; checksum after 300 ticks `a2564ab3ec429061` (schema 89).

## 4. Round B: WP5's trace-identity probe (S-G2)

On `ff865380` (WP5 commit 1: Salvage and the rally, the countdown listed unhashed, schema 89), release
(`~/scratch/gaps-build/probe.log`): `golden_replay_tests` 5/5, `determinism_lockstep_tests` 3/3,
`coven_mirror_tests`, `checksum_state_tests` 25/25, every `horizon_*` pin and `unified_crowd_horizon_tests`,
`mechanic_gaps_tests`, `garrison_tests`, and `sim_fixtures` `trace_tests` 22/22 passed. **S-G2 did not fire**: no
reader of the new field reaches a shipped world before it is hashed. `9c138ce3` then encodes it at schema 90.

## 5. Round B: the matrix restatement (WP9, Q0190 (a))

Outcome per battle and seed, base `7547f50f` (`matrix-outcomes.log`) against the WP7 tree (`matrix-outcomes-head.log`,
the same scratch logger): two battles move, both by the death burst (counter (b) predicted exactly these), and both keep
their claims and ranges (the matrix test passes unchanged).

| Battle | Seed | Base (blue, red living) | Head | First difference |
|---|---|---|---|---|
| 11a, 2 banelings vs 5 marines | 11 | 0, 5 | 0, 0 | tick 2: the marines' first volley kills a Baneling analogue, which now bursts |
| 11a | 22, 33, 3203386110 | unchanged | unchanged | — |
| 32, 30 marines vs 15 banelings | 11 | 10, 0 | 0, 1 | tick 2, as above |
| 32 | 22 | 5, 0 | 0, 1 | tick 2 |
| 32 | 3203386110 | 0, 0 | 0, 1 | tick 2 |
| 32 | 33 | 2, 0 | 0, 1 | tick 2 |

Battle 32's winner changes on every seed: a genuine 5.0.14 fix (B-361), allowed by Q0190 (a). No Baneling bursts twice
(P-7) and none stalls (S-G4 did not fire).

## 6. Round B: the re-record and the bars (WP9; `~/scratch/gaps-build/RUN-head.log`)

On `6f52df7d` (simulation identical to `97ec15e7`):

- **Pins.** Release `sim_core` and `sim_fixtures`: 186 suites green with the re-recorded goldens and pins;
  `wasm32-wasip1` golden replays 5/5.
- **Callgrind** (`64x64, 400`): head 85,733,848 Ir per tick against base 86,222,859: **−0.567 %** (S-G8 bar +2 %);
  head checksum after 300 ticks `d5c8991be6404565` (schema 90).
- **Throughput** (`cargo bench -p sim_core --bench throughput -- --floor 25`): every scenario meets 25 ticks/s; the
  slowest rows are `64x64, 6 creep sources` (46) and `showcase_canyon` (53).
- **P-22.** The movement-order rotations are covered by `garrison_tests` (P-5 under rotations 0, 1, 7) and the
  determinism lockstep suite; the four-build determinism jobs run on CI.
