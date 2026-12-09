# Evidence: Graviton Beam, Neural Parasite and Microbial Shroud (B-70; B-69's remainder)

Plan: [`docs/plans/2026-12-08-control-spells.md`](../plans/2026-12-08-control-spells.md). Built on branch
`spells-build` from `main` `b7faf1cd` (checksum schema 83 and `UnitOrder` tag 31 on `main`, `SwitchMode` of the
landing plan; schema 84 is reserved by `kprime-land`, so this plan takes **schema 85** and `CancelChannel` takes
**order tag 32**). Scratch material lives under `~/scratch/spells-build/` (never committed).

## 1. WP0: verify items (plan §2.3)

Sources: the 5.0.14 data in `~/scratch/combat_wp3_data/<layer>/<Kind>Data.xml` ([DATA]) and the local wiki mirror
`~/scratch/sc2-wiki/` ([WIKI], secondary). The game was not run. No item resolves against the plan's default, so
stop rule S-7 does not fire.

| # | Finding | Source | Outcome |
|---|---|---|---|
| V-1 | sc2mapster's description of the `Homogenous Interrupt` flag states the shipped behaviour it changes: "If a player selects a unit that is channeling a spell and orders it to move, it will stop the channel and move"; with several units selected and the flag off ("the old SC2 behavior") every unit, channelling or not, takes the order at once. `Uninterruptible` names "external influences eg. abilities which stun/disable abilities", not the owner's orders. Nothing written describes a queued order; the plan's reading (it waits for the channel) stands as [INF] | `sc2mapster` Data/Abilities/Effect - Target:192–193, :296 | Default holds |
| V-2 | `Uninterruptible` guards against stuns and disables (C2); the `Daze` state "stuns the unit without disrupting channelled effects", so a stun otherwise disrupts them (C3), which `UninterruptibleArray Channel` turns off. `CEffectCancelOrder`'s `Uninterruptible` flag makes it cancel orders in an uninterruptible stage, and only then; Abduct's cancel effect does not set it, so Abduct keeps the channel. `AttackCancel` is a `CEffectIssueOrder stop`, an order, which ends it | `sc2mapster` Data/Abilities/Effect - Target:192–193; Data/Behaviors/Buff:343; Data/Effects/Cancel Order:35–36; `liberty` EffectData:2954–2957 | Default holds |
| V-3 | No written source orders a `DamageResponse ModifyFraction` against armour. The plan's reading (the fraction scales the amount a damage response sees, before the strike is split over shields and life and before armour) stays [INF]; P-33 pins the order by a case where the two orders differ | `voidmulti` BehaviorData:190–200 (the response); no wiki text | Default holds ([INF]) |
| V-4 | `CBehaviorBuff NeuralParasite` sets `Player Caster` and `AcquirePlayer Effect=NeuralParasiteLaunchMissile Value=Target`; no field moves food. No written source states where the supply sits; the plan's reading (it stays with the original owner, who still pays for the unit) stays [INF] | `liberty` BehaviorData:557–576 | Default holds ([INF]) |
| V-5 | 5.0.14 upgrades are researched per player (`CUpgrade` effects on `Player` catalog values); a unit owned by another player reads that player's values. No written source treats a controlled unit apart | `swarm` AbilData:1071–1078 (research per player); [INF] | Default holds ([INF]) |
| V-6 | Graviton Beam's `GravitonBeamHeight` sets `PlaneDelta Ground −1, Air +1` and `Height 3.75`; 5.0.14's sight rule for air units is by plane. No written source describes a lifted unit's sight | `liberty` BehaviorData:526–535 | Default holds ([INF]) |
| V-7 | `RangeUseCasterRadius` is on by default and "adds the Movement: Radius of the caster unit to the Stats: Range of the ability"; 5.0.14 measures unit ranges to the target's edge. `RangeSlop` (default 1, Graviton Beam 4, Neural Parasite 5) extends the same reach | `core` AbilData:41, :48; `sc2mapster` Data/Abilities/Effect - Target:303 | Default holds |
| V-8 | `Re-executable`: "allows the ability to be automatically cast again on the same target as soon as possible unless ordered otherwise" (C6); `Finish Command` chaining is described the same way ("until cancelled, the target dies or the caster cannot pay the costs"). Not modelled | `sc2mapster` Data/Abilities/Effect - Target:131–132, :305 | Default holds; **B-324** filed |
| V-9 | `NeuralParasitePersistent`'s `PeriodCount 30` × 0.5 = 15 Normal s, and buff `NeuralParasite`'s `Duration 15` agrees; the buff is `Channeled`, so it lasts while the persistent does | `liberty` EffectData:975–984; `libertymulti` EffectData:157–161; `liberty` BehaviorData:557–576 | Default holds |
| V-10 | `NeuralParasiteLaunchMissile`'s validators are `noMarkers`, `NotWarpingIn`, `NotFrenzied`, `HasNoCargo`, `NotPointDefenseDrone` (`NotHeroic` added in `voidmulti`); no `IsNotNeuralParasited` (that validator exists, but only in `NeuralParasiteDroneChecks`). The reading holds: 5.0.14 allows a second parasite on a controlled unit, whose `Player Caster` would hand it back. The plan refuses it: allows less, a minor detail recorded with D-7 | `liberty` EffectData:1002–1017, ValidatorData:2996–3002; `voidmulti` EffectData:316–319 | Default holds (refused; minor detail, recorded at WP3) |

## 2. WP0: censuses (to be completed by WP2 and WP3)

**`mover_type` readers in `sim_core/src` (D-5)**, by file, on `b7faf1cd` (count of lines naming `mover_type`):
`combat_resolution.rs` 20, `target_acquisition.rs` 15, `entity.rs` 10, `world/vision.rs` 7, `world/snapshot.rs` 7,
`movement/mod.rs` 7, `movement/locomotion.rs` 7, `production/exits.rs` 7, `catalog/hangar_validation.rs` 7,
`catalog.rs` 6, `catalog/validation.rs` 6, `transport/orders.rs` 6, `catalog/strike_validation.rs` 5,
`movement/frontier.rs` 5, `catalog/modes.rs` 3, `world/spawns.rs` 3, `catalog/collision_classes.rs` 2,
`movement/horizon.rs` 2, and one each in `combat_resolution/bounce.rs`, `combat_resolution/impact_spawn.rs`,
`creep/effects.rs`, `effects/filter.rs` (`is_air`), `effects/step.rs`, `hangar/mod.rs`, `movement/collision.rs`,
`movement/frontier/pocket.rs`, `movement/frontier/terrain.rs`, `movement/solver.rs`, `movement/strafe.rs`, `power.rs`,
`production/construction.rs`, `world/attack_dash.rs`, `world/death_spawns.rs`, `world/landing.rs`. The landing plan's
`Entity::locomotion(arch)` (D-7) exists on `main` (`entity.rs`), so WP2 composes `combat_plane` as "status plane,
else `locomotion(arch).mover_type`" (D-5's first case). WP2 sorts the combat and sight subset and routes it; the
movement, catalog, production and transport readers keep the body's layer.

**Values captured from upgrades (D-7).** Read live per owner at each use (follow the current owner with no
re-derivation): `effective_max_speed` (`movement/locomotion.rs`, `world/abilities.rs`), `effective_weapon_range`,
`effective_attack_period`, `effective_sight_radius`, `is_ability_unlocked`, and the per-player `upgrades_of` reads of
`combat_resolution.rs` (attack and armour levels) and `player_view.rs`. **Captured into entity state:**
`Entity::max_hp` and `hp` (raised in place by `research_upgrade` for the owner's units, `world/upgrade_stats.rs`, and
set at morph from `effective_max_hp`, `production/morph.rs`). WP3 completes this list and gives each captured value a
re-derivation routine at the transfer, or stops (S-5).

## 3. WP0: register rows

Filed in `DESIGN.md` §4: **B-324** (Graviton Beam's `ReExecutable` re-cast, minor), **B-325** (the tentacle's single
guidance phase, minor), **B-326** (a controlled unit cannot build, warp or morph), **B-327** (casters channel with
their Idle clip; interim under Q0182, Q0198 (a)). The numbers were re-checked on `b7faf1cd`: free.

## 4. WP1: channels, the Cancel command and the schema

Built on `spells-build` from `b7faf1cd`; decisions in plan Amendment 2.

**Latency probe (plan §6, S-2).** The WP1 tree with `~/scratch/spells-build/probe.py`'s scratch edits (applied, run,
reverted; never committed): schema 83 and `Entity::channel` moved to the unhashed fields. No shipped ability has a
`channel`, so no shipped world holds one and `CancelChannel` appears in no recorded script.

| Check (probe, schema 83), release | Result |
|---|---|
| `golden_replay_tests` (both fixtures) | green: every checkpoint reproduces |
| `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `determinism_lockstep_tests`, `movement_contact_tests`, `checksum_state_tests` | green: every pinned checksum reproduces |
| `sim_fixtures` (the sandbox constant and the harness pins) | green |

**S-2 does not fire**: an absent `channel` changes no hashed value. The goldens and pins are re-recorded at schema 85
once the branch's base carries schema 84 (`~/scratch/spells-build/STATE.md`).

| Property | Test | Result |
|---|---|---|
| P-1 | `spell_channel_tests::a_channel_starts_at_the_commit_and_ends_on_the_last_pulse` | green |
| P-2 | `…::a_death_on_either_end_ends_the_channel`, `…::a_loaded_target_is_lost`, `…::the_channel_breaks_on_the_first_tick_beyond_its_reach`, `…::an_unseen_target_ends_a_channel_that_needs_sight`, `…::cancel_an_order_and_a_stop_each_end_the_channel` | green |
| V-2 | `…::an_order_cancel_without_stop_keeps_the_channel` | green |
| P-3 | `…::a_stun_ends_only_an_interruptible_channel` | green |
| P-4 | `…::teardown_removes_only_the_cancelled_casters_channel` (two persistents and a channelled missile in flight) | green |
| P-5 | `…::a_channelling_caster_is_held` | green |
| P-6 | `…::cancel_on_a_unit_not_channelling_changes_nothing` (byte-identical checksum; refused with `NoCancelableChannel`) | green |
| P-7 | `checksum::encoding` tests `the_schema_is_85`, `an_entity_hashes_its_spell_channel`, `cancel_channel_encodes_its_tag` | green |
| D-2 | `…::caster_status_nodes_and_the_new_filters`; `catalog::spells::tests::channels_are_checked_against_their_trees` | green |
| D-10 | `…::the_player_view_lists_the_viewers_channels`; `sim_types` `player_view::tests::a_view_without_channels_keeps_its_bytes` | green |
