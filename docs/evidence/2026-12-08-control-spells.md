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

**Re-record at schema 85 (after `kprime-land`, schema 84, merged from `main` at `351f8af7`).** The merged tree (WP0
to WP4) with `probe.py`'s scratch edits at schema 84 (`Entity::channel`, `Entity::controlled_from` and
`ActiveProjectile::attacker_plane` unhashed; applied, run, reverted) reproduces main's values, release:

| Check (probe, schema 84), release | Result |
|---|---|
| `golden_replay_tests` (both fixtures, every checkpoint) | green |
| `horizon_pocket_tests`, `horizon_wp21_tests` (8 pins), `horizon_wp23_tests` (5 pins), `determinism_lockstep_tests`, `movement_contact_tests` | green |
| `sim_core` lib `target_acquisition::melee_scope_tests::battle_27_in_small_switches_as_before` (`kprime-land`'s pin) | green |
| `sim_fixtures` (`DEFAULT_SANDBOX_CHECKSUM` and the harness pins) | green |
| `checksum_state_tests` | 24 of 25: `every_projectile_field_…` fails by design (it asserts `attacker_plane` is hashed) |

The schema-85 tree then re-records, bytes only: `golden_replay.ron` (20 checkpoints) and `golden_replay_orders.ron`
(60), the pocket, WP21 and WP23 pins, `SMALL_BATTLE_27_CHECKSUM` and `DEFAULT_SANDBOX_CHECKSUM`. Both goldens pass on
native and `wasm32-wasip1` (wasmtime), debug and release. Main's two new target-plane reads in
`target_acquisition.rs` (`is_top_threat`, `keeps_non_melee_chase`) read `Entity::combat_plane`, as WP2 routed every
weapon-choice reader (Amendment 3); identical while no status sets a plane, as the probe shows.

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

## 5. WP2: the D-4 census; stop rule S-3 fires

Census on `spells-build` `d5c18bf9` (base `b7faf1cd`), production code of `crates/sim_core/src` (test modules
excluded), before any WP2 code was written.

**The lifted unit's own movement: identical to an abducted ghost's.** `movement/` reads a unit's statuses only
through `is_action_locked` (stun), `cannot_be_pushed` (`suppress_collision`), `move_speed` and `weapon_range`
(`locomotion.rs:885, :1020, :1089, :1155, :1445, :2142`; `collision.rs:169, :629`). `graviton_beam` sets the same stun
and collision flags as `abducted`; its other flags (`suppress_detection`, `uncommandable`, `suppress_attack`) and
`graviton_lift`'s plane are read by nothing in `movement/`. On this side D-4 holds.

**Readers of another unit's plane in `movement/`: five, all weapon choices against a target.** Each picks the
actor's weapon from the *target's* `locomotion(arch).mover_type`:

| Reader | What it decides |
|---|---|
| `movement/locomotion.rs:2127` `pursuit_band` | the weapon, hence the band, an attacker chases its target to; `None` ends the attack (`proposal.end_attack()`, `:1988`) |
| `movement/locomotion.rs:1720` `wind_up_motion` | the weapon whose `allowed_movement` governs the windup; `None` holds the unit |
| `movement/locomotion.rs:1031` (melee engagement rule) | whether the engaged weapon is melee |
| `movement/strafe.rs:136` `strafe_against` | the strafing weapon of the pass |
| `movement/frontier.rs:1778` (Horizon frontier rank) | `primary_weapon_reaches` in the target rank |

Further, `Entity::can_attack` (one of D-5's routed readers) is read by `movement/locomotion/follow.rs:150`.

D-5 routes every combat reader of the target's plane through `combat_plane`; if these five stay on the body's layer,
combat and movement disagree about a lifted target. Concretely, P-11's anti-air attacker (a second `flying_saucer`,
which has no ground weapon) would acquire the lifted unit through the routed acquisition, and then `pursuit_band`
would find no weapon against `Ground` and end the attack the same tick, so the property cannot hold. Routing them
instead changes movement and Horizon (`frontier.rs`) code, which D-4 excludes.

**S-3 fires** (plan §9: "WP2's census finds movement, steering or Horizon code that treats a stunned ghost
differently from an abducted one"; the brief: "a movement, steering or Horizon reader of a ghost's plane that would
change"). WP2 stopped here; no WP2 code was written. Proposed resolution (for the orchestrator, as a Horizon plan
amendment, next free: Amendment 36 (§40), WP92, S-H121, evidence §10.54): the five readers and `follow.rs:150` read
`Entity::combat_plane` like the combat readers, since each chooses a weapon, not a body's layer; nothing a body's
own motion reads changes, and with no lifting status in any shipped world `combat_plane` equals
`locomotion(arch).mover_type`, so every measured world is predicted byte-identical.

**Worlds WP2's Phoenix analogue data can move.** `flying_saucer` has no ability today; Graviton Beam becomes its
slot 0. It appears in no matrix battle (`matchup_matrix.ron`) and in no harness family (the harness builds its mirror
units from its own corpus catalog), so `RUN.sh`'s matrix and harness records need no extension. It appears in both
golden replays (`golden_replay.ron`, `golden_replay_orders.ron`; it never casts) and the throughput bench's Salvo row
(40 of them, no AI cast). Predicted: goldens unchanged in state apart from any per-slot ability or cast-state field
the checksum and `PlayerView` carry (to be read when WP2 builds); Salvo within noise.

## 6. WP2: the combat plane and Graviton Beam (as built)

Built on `spells-build` after merging branch `b312-plan` (`Horizon` plan Amendment 36, D-H18); decisions in plan
Amendment 3. Schema stays 85; the goldens and pins are still un-re-recorded (they wait for `kprime-land`'s schema 84,
`~/scratch/spells-build/STATE.md`).

**Readers routed through `Entity::combat_plane`** (line numbers at the WP2 commit; D-5 census completed):

| File | Lines | What reads the target's (or attacker's) plane |
|---|---|---|
| `entity.rs` | 1956 | `can_attack` (admission, the client's Attack entry, `follow.rs:150`) |
| `effects/filter.rs` | 31 | `is_air`: searches, validators and every ability's target filter |
| `target_acquisition.rs` | 430, 476, 577, 894, 933, 972, 1038, 1373, 1419 | the victim's response to its attacker, call for help, licensed and excluded weapons, reach from here, the top threat, scan candidates and their primary-weapon rank |
| `combat_resolution.rs` | 612, 1242, 1485, 1492, 1535, 1888, 1901, 1939, 1949, 2347 | the weapon phase's target snapshot, the projectile's target, the area's plane (the attacker's when the target is gone), the hit plane, splash levels and planes, the guided retarget |
| `combat_resolution/bounce.rs` | 195 | a bounce's next target |
| `world/vision.rs` | 136 | the sight source's plane (V-6: a lifted unit sees as an air unit) |
| `world/snapshot.rs` | 308 | the drawn weapon aim's target plane (presentation) |
| `movement/locomotion.rs` | 1030, 1717, 2124 | D-H18: melee engagement, `wind_up_motion`, `pursuit_band` |
| `movement/strafe.rs` | 135 | D-H18: `strafe_against` |
| `movement/frontier.rs` | 1778 | D-H18: the frontier rank's primary-weapon reach |

Left on the body's layer, each with its reason in Amendment 3 item 2: `power.rs:420` `threatens` (the chooser's
plane), `world/vision.rs:93` (watchtower occupancy), `world/snapshot.rs` `air_share`, and the movement, collision,
landing, transport, creep, production and attack-dash readers of the census (§2).

**D-H18's red-to-green.** With `pursuit_band` alone reverted to the body plane (scratch edit, reverted),
`graviton_beam_tests::p11_the_lifted_unit_is_in_the_air_plane` fails: movement keeps the melee attacker's engagement on
the lifted unit (`current_target` stays on it). With the routing it is green. The two reader-family unit tests are
`movement::frontier::tests::the_target_spec_and_rank_read_a_lifted_targets_combat_plane` and
`movement::locomotion::tests::the_pursuit_band_reads_a_lifted_targets_combat_plane`.

**Properties.**

| Property | Test (`graviton_beam_tests::…`) | Result |
|---|---|---|
| P-10 | `p10_cost_range_and_targets` (own and enemy ground allowed; caster, structure, massive, air, lifted refused; 4 edge to edge; 50 paid) | green |
| P-11 | `p11_the_lifted_unit_is_in_the_air_plane` | green |
| P-12 | `p12_the_disable_runs_from_the_first_pulse_to_its_linger`: disabled ticks 2 to **187** without a gap (Amendment 3 item 5), every flag, moves refused as `Uncommandable`, the lift ends at 179 | green |
| P-13 | `p13_the_caster_holds_its_fire_and_energy` | green |
| P-14 | `p14_a_burrowed_unit_is_unburrowed_and_a_sieged_tank_stays_sieged` | green |
| P-15 | `p15_the_barrier_is_disabled` | green |
| P-16 | `p16_walkers_pass_under_a_lifted_unit` (no deflection and no displacement to tick 187; separated by the contact solver after) | green |
| P-17 | `p17_an_order_or_the_reach_ends_the_channel` (`Ordered`; exactly 8 holds, 8.01 ends `OutOfReach`) | green |
| P-18 | `p18_a_lifted_channeller_stops_and_an_abducted_one_holds` (`Stopped`; abducted within reach holds, beyond ends `OutOfReach`) | green |
| D-6 verify | `a_lifted_builder_stops_raising_its_foundation` (`GravitonBeamHaltTerranBuild` covered) | green |
| Catalog | `catalog_reference_values_tests::graviton_beam_values_follow_starcraft` | green |
| Load rules | `catalog::spells::tests::{the_graviton_tree_lifts_once_and_disables_its_caster, an_archetype_breaking_a_status_use_rule_is_refused, a_lift_needs_positive_values}` | green |
| Regeneration | `effects::modifiers::tests::an_energy_delta_adds_to_regeneration_and_stops_at_zero` | green |

**G7 census** (no ground mobile source of a creep, power, resource or spawn behaviour): among the shipped units that
are not air, only the Queen analogue (`spawns_larva` is a target filter of its Inject, not a behaviour) and the larva
(its `larva_body`, not a spawn source) match a capability search for creep, power, larva, spawn, hangar or resource.
No bug is filed.

**Worlds WP2 can move (predicted).** Every world: no shipped world applies a plane-setting status, so `combat_plane`
equals `locomotion(arch).mover_type` everywhere measured, and D-H18's six readers and the routed combat readers are
byte-identical (S-H121, S-1). The Phoenix analogue's data adds Graviton Beam as its slot 0 (cooldown 0, so
`ability_cooldowns` stays `[0; 4]`); the new statuses and effects are appended to their tables, so no existing id
moves. The analogue appears in no matrix battle and no harness family; it appears in both golden replays (never
casts) and the throughput bench's Salvo row (40, no cast). Predicted: goldens and pins unchanged in state (schema
re-record only), matrix and harness byte-identical, Salvo within noise. `RUN.sh` needs no extension.

**Latency probe on WP2 (`5fb9f77a`).** §4's probe (`~/scratch/spells-build/probe.py`: schema 83, `Entity::channel`
unhashed; applied, run, reverted) on the WP2 commit, release: `golden_replay_tests` (both fixtures, every checkpoint),
`horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `determinism_lockstep_tests`,
`movement_contact_tests`, `checksum_state_tests` and all of `sim_fixtures` are green (`probe-release.log`,
`probe-fixtures.log`). So WP2's routing (D-5, D-H18) and the Phoenix analogue's data change no golden or pinned
state: S-1 and S-H121 do not fire on these worlds. Matrix, harness and bench wait for `RUN.sh` (STATE.md step 3).
In the workspace run, the only failures are the six schema-85 pins WP1 already listed (§4).

## 7. WP3: control transfer and Neural Parasite (as built)

Built on `spells-build` after WP2 (`8579743a`); decisions in plan Amendment 4. Schema stays 85:
`Entity::controlled_from` is hashed under it (an option tag, then the player, after `Entity::channel`). Goldens and pins
stay un-re-recorded (STATE.md step 2).

**Census of upgrade-captured values (D-7, completing §2).** `Entity::max_hp` and `hp` (re-derived at each transfer,
plan Amendment 4 item 3); a docked hangar member's life record (`DockedMember::hp`, clamped to the launching owner's
maximum at launch, `hangar/launch.rs`, so no routine is needed). Everything else reads the current owner live. S-5
does not fire.

**Supply readers switched to `Entity::supply_owner`** (S-4 does not fire; the ledger is checked after every tick of
every WP3 test): `production/mod.rs` `validate_supply_ledger`; `production/lifecycle.rs` job start, completion and
cancellation; `transport/lifecycle.rs` the death group; `production/morph.rs` the unit-morph cancel and the
structure-morph completion; `production/larva.rs` the hatch; `production/warp.rs` the lost-warp refund;
`production/construction.rs` the foundation's completion.

**Properties.**

| Property | Test (`neural_parasite_tests::…`) | Result |
|---|---|---|
| P-20 | `p20_cost_range_research_and_targets` (locked before the research; 99.9 energy refused, 100 paid; 8 edge to edge, 8.01 refused; caster, own, structure, frenzied Ultralisk analogue, transport with cargo, heroic (scratch attribute), controlled unit refused; empty transport, air unit, Thor analogue allowed) and `effects::filter::tests::innate_statuses_and_warping_units_are_refused` (warping) | green |
| P-21 | `p21_the_tentacle_control_supply_and_vision` (0.672 per tick; control from the impact tick for exactly 268 ticks; both ledgers unchanged; `Finished`; no orders after) and `p21_the_controller_sees_with_the_unit` | green |
| P-22 | `p22_what_a_controlled_unit_does` (the owner's move refused `ForeignRecipient`; the controller moves it, attacks with it, casts its Fungal Growth from its energy; boarding never happens; `LoadUnit`, `Load` into it and `UnloadAll` refused `SuppressedOrder`; a morph and a build refused `SuppressedOrder`) | green |
| P-23 | `p23_the_channel_breaks_and_control_returns` (`OutOfReach` on the first tick ending beyond 13 edge to edge; `CasterDied`; `Cancelled`; control back on the break tick, no orders) | green |
| P-24 | `p24_hangar_members_follow_their_hangar` (launched members change owner with the Carrier analogue and back, docked ones stay docked; no hangar diagnostic on any tick) | green |
| P-25 | `p25_a_controlled_unit_that_dies_refunds_its_owner` (killed by its owner's units; the original owner's supply falls by its cost, the controller's is unchanged) | green |
| P-26 | `p26_a_target_dying_in_flight_ends_the_channel` (`TargetLost`; tentacle removed; no hold created) | green |
| P-7 | `checksum::encoding::tests::an_entity_hashes_whom_it_returns_to` | green |
| Catalog | `catalog_reference_values_tests::neural_parasite_values_follow_starcraft` | green |
| Load rules | `catalog::spells::tests::{control_and_innate_statuses_follow_their_load_rules, filters_and_innate_lists_are_checked_at_load}` | green |
| Life re-derivation | `effects::control::tests::{life_follows_the_new_owners_bonus, losing_a_bonus_never_kills}` | green |

**Worlds WP3 can move (predicted).** No shipped world casts Neural Parasite (it is locked behind a research no
scenario, matrix battle, clash or AI performs, and the matrix scripts casts by name), so no unit changes hands
anywhere measured, `supply_owner` equals `owner` everywhere, and the routed readers compute what they computed before.
The Infestor analogue gains slot 1 (cooldown 0, so `ability_cooldowns` stays `[0; 4]`); the Ultralisk analogue's
innate `frenzy` is read only by Neural Parasite's filter. Hashed state moves only by (a) `controlled_from`'s option tag
on every entity (schema 85, re-recorded with the rest) and (b) the shifted status and effect ids (plan Amendment 4
item 10) wherever an active status, persistent, missile or displacement holds one; the behaviour is unchanged.
Predicted: matrix and harness byte-identical (they carry no checksum); the bench's Fungal Growth row (19 Infestor
analogues) and Salvo row within noise; goldens and pins equal main's in the schema-83 probe unless a checkpoint holds a
shifted id, which the probe below decides. `RUN.sh` needs no extension: the worlds WP3 could touch (the Infestor
analogue's matrix battles 38a and 38b, every harness family, the bench's Fungal Growth row) are already in it.

**Latency probe on WP3 (`faa2a2e2`).** The probe (`~/scratch/spells-build/probe.py`: schema 83, `Entity::channel`
and `Entity::controlled_from` unhashed; applied, run, reverted) on the WP3 commit, release: `golden_replay_tests`
(both fixtures, every checkpoint), `horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`,
`determinism_lockstep_tests`, `movement_contact_tests`, `checksum_state_tests` and all of `sim_fixtures` are green
(`probe-release.log`, `probe-fixtures.log`; WP2's copies kept as `*-wp2.log`). So no golden checkpoint or pinned world
holds a status or effect id that WP3's names shift, and the control transfer, `supply_owner` and the data change no
golden or pinned state: S-1 does not fire on these worlds. In the workspace run, the only failures are the six
schema-85 pins WP1 listed (§4) and the `sim_fixtures` sandbox pin (`DEFAULT_SANDBOX_CHECKSUM`), all re-recorded at
STATE.md step 2. Matrix, harness and bench wait for `RUN.sh` (STATE.md step 3).

## 8. WP4: Microbial Shroud (as built)

Built on `spells-build` after WP3 (`0f6af3d3`); decisions in plan Amendment 5. Schema stays 85:
`ActiveProjectile::attacker_plane` is hashed under it (a `MoverType` tag, after `chain`). Goldens and pins stay
un-re-recorded (STATE.md step 2).

**What was built.** `StatusSpec::air_weapon_damage_factor` (default 1, folded as a product into `StatusModifiers`,
`StatusModifiers::air_weapon_damage`); `HitSource::attacker_plane` and `ActiveProjectile::attacker_plane`; the hook
in `combat_resolution.rs` `strike_through_barrier` (barrier, then the factor for an `Air` attacker, then
`mitigate_weapon_strike`), reached by direct hits (`apply_weapon_hit`) and areas (`land_area_hits`) alike;
`TargetFilter::without_air_plane` (Amendment 5 item 3); the data: status `microbial_shroud`, effects
`microbial_shroud` and `microbial_shroud_search`, and the Infestor analogue's third ability, `Microbial Shroud`
(slot 2; Fungal Growth keeps 0, Neural Parasite 1).

**Properties.**

| Property | Test | Result |
|---|---|---|
| P-30 | `microbial_shroud_tests::the_cloud_costs_75_reaches_9_and_searches_31_times` (75 paid; 9 from the caster's edge admitted, 9.01 refused; one status refreshed at `round_half_up(k × 8.928571)`, k = 0 … 30; gone 12 ticks after the last; the cloud closes) and `::ground_units_of_both_players_are_shrouded_and_nothing_else` (own and enemy ground units, 3.4 in, 3.6 out; never the Mutalisk analogue, the Colossus analogue, a structure) | green |
| P-31 | `::an_air_strike_on_a_shrouded_unit_deals_half` (the glaive deals its base damage unshrouded, half shrouded) | green |
| P-32 | `::ground_strikes_cliff_walker_strikes_and_spells_are_unchanged` (the Marine analogue's strike, the Colossus analogue's lances and Psionic Storm's first hit equal with and without the shroud) | green |
| P-33 | `::the_factor_applies_before_armour` (Marauder analogue: the unshrouded and shrouded hits differ by half the raw damage) | green |
| P-34 | `::a_missile_whose_air_attacker_died_in_flight_is_still_halved` (the Mutalisk analogue is reaped with its glaive in flight; the hit is halved) | green |
| P-35 | `::the_barrier_absorbs_before_the_factor` (the Immortal analogue's barrier with 3 left: `raw − 3` unshrouded, `(raw − 3) × 0.5` shrouded) | green |
| P-7 | `checksum_state_tests::every_projectile_field_and_live_effect_state_changes_the_world_checksum` (`attacker_plane` `Air` and `CliffWalker`) | green |
| S-2 | `effects::modifiers::tests::an_air_damage_factor_scales_only_when_it_is_not_one` | green |
| Catalog | `catalog_reference_values_tests::{microbial_shroud_values_follow_starcraft, cast_stopping_flags_follow_starcraft}`; `catalog::spells::tests` (a negative factor refused) | green |

The two order properties were checked against their mutants: a hit reading its dead attacker's plane at the
impact fails P-34, and the factor applied before the barrier fails P-35.

**Worlds WP4 can move (predicted).** No shipped world casts Microbial Shroud: the bench and the matrix scripts cast
by name, no AI or autocast names it, and no scenario starts with it. With no shroud, every unit's factor is 1 and
every strike is returned unchanged; `attacker_plane` is read only by the factor. So matrix and harness are
byte-identical (they carry no checksum); the bench's Fungal Growth row (the spells row: 19 Infestor analogues, which gain the ability but
never cast it) and Salvo row (missiles, which now carry one more byte and read their attacker's plane at the
release) within noise. Hashed state moves only by (a) `attacker_plane`'s byte on every projectile in flight (schema
85, re-recorded with the rest) and (b) the shifted status and effect ids (plan Amendment 5 item 6) wherever an active
status, persistent or missile holds one; the latency probe decides the goldens and pins. The Infestor analogue's
`cast_states` gain a row in `PlayerView`. `RUN.sh` needs no extension: the worlds WP4 could touch (matrix battles 38a
and 38b, which hold the Infestor analogue; every harness family; the bench's Fungal Growth and Salvo rows) are in it.

**Latency probe on WP4 (`ab22c34b`).** The probe (`~/scratch/spells-build/probe.py`: schema 83, `Entity::channel`,
`Entity::controlled_from` and now `ActiveProjectile::attacker_plane` unhashed; applied, run, reverted; `probe.sh` now
runs with `--no-fail-fast`) on the WP4 commit, release: `golden_replay_tests` (both fixtures, every checkpoint),
`horizon_pocket_tests`, `horizon_wp21_tests`, `horizon_wp23_tests`, `determinism_lockstep_tests`,
`movement_contact_tests` and all of `sim_fixtures` are green (`probe-release.log`, `probe-fixtures.log`; WP3's
copies kept as `*-wp3.log`). The one failure is `checksum_state_tests::every_projectile_field_and_live_effect_state_changes_the_world_checksum`
on `attacker_plane`, which the probe unhashes by design. So no golden checkpoint or pinned world holds a status or
effect id that WP4's names shift, and the factor, the carried plane and the data change no golden or pinned state:
S-1 and S-2 do not fire on these worlds. In the workspace run (debug), the only failures are the six schema-85 pins
WP1 listed (§4) and the `sim_fixtures` sandbox pin, all re-recorded at STATE.md step 2. Matrix, harness and bench
wait for `RUN.sh` (STATE.md step 3).

## 9. WP5: card and presentation (as built)

Commits `d6894007` (code, data, tests) and `fc1db444` (plan Amendment 6). WP5 changes no authoritative state: the
snapshot writer's channel links and the two status flags are presentation output, and the new `presentation` lists in
`statuses.ron` are read only by the writer (the spell catalog is not hashed). `golden_replay_tests` (both fixtures,
debug) are green on `d6894007` unchanged, as are `spell_channel_tests`, `graviton_beam_tests`, `neural_parasite_tests`,
`microbial_shroud_tests`, `snapshot_output_tests` and `runtime_catalog_tests` (`~/scratch/spells-build/wp5-sim-targets.log`).

**Tests added.** `sim_core/tests/control_spells_snapshot_tests.rs`: Graviton Beam publishes one link (caster to
target, the ability as source) and the target's `lifted` flag for the channel and neither after Cancel; Neural Parasite
publishes one link across the tentacle's flight and the hold (never two), the taken unit as the caster's with the
`controlled` flag, and its owner back after Cancel; Microbial Shroud publishes its area (radius 3.5 at the target
point) and no flag; every channel the view lists has `cancelable` equal to the Cancel command's admission. Client:
`raised::status_lift` (rise over `rise_ticks` eased, hold, fall over `fall_ticks`, a return during the fall, untouched
records, the retained buffer, the shipped table read from data), `battle_selection` (a taken unit leaves the selection
and stays in its groups), `battle_hud::card` (a channelling unit offers Cancel until its channel ends, by its catalog
channel), `sync_steady_state_tests` (the lift record's buffer is in the census).

**GPU captures** (RX 580, `radv`, through `gpu_run`, which holds the GPU lock for the child;
`cargo test -p client --test control_spells_gpu_tests -- --ignored --exact control_spells_captures` with
`SPACE_SCUFFLE_CONTROL_SPELLS_OUT` set; log `~/scratch/spells-build/wp5-captures.log`), in
`~/scratch/spells-build/wp5-captures/radv/`:
- `lifted.png`: the enemy unit held by the beam is drawn high above its ground (the child asserts exactly the lift's
  3.75 above `ground_z` once risen), its ground ring and the air indicator's line on the ground under it, its cast
  shadow off along the light; the cold blue beam with its body and pulses joins it to the caster. The lifted shell's
  blue rim is faint at this zoom.
- `controlled.png`: the dark violet tentacle from the caster to the taken unit, whose bubble carries the violet
  beating rim; the child asserts it is presented as the viewer's with the `controlled` flag.
- `shroud.png`: the thin pale grey-green haze over the disc with its denser green edge ring on the radius, billows in
  it, the caster at its rim and a unit of each side inside, all readable.

**Quick's parts, by hand on `d6894007`** (the gate lock was held by long runs): `cargo fmt --all -- --check`; `cargo
clippy --workspace --all-targets -- -D warnings`; `workspace_checks` (104 tests); `gate/suite_catalog_tests` (11);
`sim_types` (all targets); client lib (760); client `effect_catalog_tests`, `effect_runtime_tests`,
`weapon_look_tests`, `runtime_assets_tests`, `runtime_media_tests`, `battle_presentation_tests`,
`pipeline_presentation_tests`, `smog_golden_tests`, `sync_steady_state_tests` (`wp5-client-targets.log`); and the edited
`area_link_gpu_tests` on the RX 580 (3 passed, `wp5-area-link-gpu.log`). Quick also
selects every `sim_core` fast target (the writer is in `sim_core`); those not listed above were not re-run, nor the
valgrind `sync_allocation_count_tests`: the package gate runs them.
