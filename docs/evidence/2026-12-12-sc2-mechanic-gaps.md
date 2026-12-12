# Evidence: StarCraft II 5.0.14 mechanic gaps (plan `2026-12-12-sc2-mechanic-gaps`)

This file records what was read and measured for plan
[`2026-12-12-sc2-mechanic-gaps`](../plans/2026-12-12-sc2-mechanic-gaps.md). Scratch material, never committed, is in
`~/scratch/gaps-build/`.

**Trees.** Base: `origin/main` `3263338f` (the plan, on `d370752f`), branch `gaps-build`.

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
| F-W4 | WP4: a cancelled morph of a controlled unit refunds its supply owner (today's rule), though its controller paid | Kept: `MorphProgress` records no payer; a payer field would be a hashed change outside this plan |
