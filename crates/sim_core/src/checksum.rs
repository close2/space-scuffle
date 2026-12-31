//! Canonical dynamic-state digests for lockstep verification.
//!
//! Covers persistent entities, projectiles, economy, upgrades, effects, live RNG,
//! terrain, fog memory and exposed navigation clearance. Catalogs must match
//! separately; this is not a content compatibility handshake. A noncryptographic
//! 64-bit digest can collide. Integers use fixed-width little-endian encodings;
//! collections are framed and enums have explicit tags.
//!
//! Scratch search buffers and spatial buckets are excluded: the normal tick
//! rebuilds the spatial index in target acquisition before querying it, and
//! search/vision generation markers isolate stale workspace contents. The
//! pathfinder must have been initialized for the world's map dimensions.
//! Movement layer obstacle/recipient scratch is rebuilt or cleared before use and
//! does not add authoritative policy state. Production occupancy is rebuilt before completion queries. Command outcomes and
//! blocked-exit observations are derived outputs and never consulted for decisions.
//! Renderer events, tick diagnostics and the previous digest are derived outputs,
//! not authoritative inputs. The invalid source state behind a diagnostic is hashed.

mod encoding;
mod parts;

pub use self::parts::part_checksums;

use self::encoding::{Canonical, Encoder};
use crate::entity::{ActiveProjectile, Entity};
use crate::world::SimWorld;
use sim_types::EntityId;
use std::collections::BTreeMap;

/// Canonical dynamic-state encoding version; changing it invalidates older digests.
/// Schema 4 replaces the loaded boolean with an optional exact carrier identity.
/// Schema 5 records the terrain flags each placed structure must restore on removal.
/// Schema 6 records the locomotion layer each projectile's splash lands on.
/// Schema 7 marks whether an attack order is the player's or automatic.
/// Schema 8 adds each unit's movement memory: arrival, stall and repath state.
/// Schema 9 adds task progress, cargo, foundation records, job payments and research jobs,
/// typed resource-node harvest targets, the new orders, and the match standing.
/// Schema 10 removes each entity's animation progress, a constant zero no system wrote: the
/// attack phase now reaches the renderer from the weapon state machine, not stored state.
/// Schema 11 adds where each unit's automatic target last stood, which the tie-break "closest
/// to the previous target" reads.
/// Schema 12 adds each weapon's strike interval and follow-up distance, each entity's pending
/// strikes and each projectile's strike count: the strikes of one attack land on separate ticks.
/// Schema 13 replaces each weapon's Armored and Light bonuses with its bonus against every
/// attribute, eight values in `Attribute::ALL` order.
/// Schema 14 replaces each splash's three fixed radii with its list of zones, each a radius and
/// the fraction of the strike it deals.
/// Schema 15 adds each splash's shape: a circle, or a line with its origin, axis and offsets.
/// Schema 16 adds each weapon's structure strike: the damage, per-level growth and armour rule
/// it deals to a structure instead of its own strike (B-82).
/// Schema 17 adds each weapon's acquisition arc and each unit's engaged target (B-29).
/// Schema 18 adds each weapon's turret idle behaviour and rate (B-30).
/// Schema 19 adds each weapon's random delay range and each unit's carried delay (B-3).
/// Schema 20 adds each unit's barrier window, absorption left and cooldown (B-41).
/// Schema 21 adds each unit's attack dash cooldown (B-43).
/// Schema 22 adds the sense in which each unit rounds a body parked on its next corner (B-100).
/// Schema 23 adds whether each weapon's burst, and each pending burst, is channeled (Q0058).
/// Schema 24 adds whether each splash is centred on its target's edge (Q0063).
/// Schema 25 adds each unit's surround-walk state: whether it walks, has turned back or ended,
/// its closed ticks, the distance walked and the target it approaches (B-104, B-105).
/// Schema 26 adds each line's search period and each unit's pending line searches: their
/// points, countdown, plane, hit angle, primary target and the units already struck (B-85).
/// Schema 27 adds each unit's count of route orders issued and the world's route groups: the
/// next group id, then per group its id, player, kind, target, members with their ordinals, and
/// lane state with the lane's polyline, word, leader and radius (plan `2026-11-10-group-routing`).
/// Schema 28 adds the effect-tree engine's state (plan `2026-11-10-spellcaster-mechanics` D-13):
/// each weapon's melee flag, each unit's cast lock and displacement, and the world's effect
/// state: the next persistent and missile ids, then the statuses, persistents and missiles, each
/// with its node or status id, timing and effect context.
/// Schema 29 removes the hazard zones the effect engine replaced (plan
/// `2026-11-10-spellcaster-mechanics` D-12, D-13 item 2): the next hazard id, the hazard list
/// and each unit's last storm damage tick.
/// Schema 30 adds each placed structure's footprint shape: half-width, half-height and chamfer
/// in quarter cells (plan `2026-11-18-contour-footprints`).
/// Schema 31 adds each unit's surround-walk retreat, `MovementMemory::flank_retreat`, after the
/// distance walked (plan `2026-11-19-crowd-edge-steering-2` D-1).
/// Schema 32 adds each resource node's placed footprint and each cell's resource occupant (plan
/// `2026-11-20-resource-footprints`), and a leading variant tag on every footprint shape (0 for
/// a box, then its three values; 1 for an outline, then its vertices).
/// Schema 33 adds each unit's return-delay countdown, `UnitTask::return_ticks`, after
/// `gather_ticks` (plan `2026-11-22-harvest-timing` D-5).
/// Schema 34 adds each queued job's `ProductionJob::in_production`, after `reserved_supply`, and
/// each entity's rally, `Entity::rally`, after `captured_supply_provided` (an `Option` of a tag,
/// 0 point, 1 unit, 2 node, and its payload; plan `2026-11-23-production-queue` D-6).
/// Schema 35 adds each unit's side-rule commitment (its partner, then its side) and its
/// remembered gap on the ring round its chase target (the target, then the point) to its movement
/// memory, after the leash origin (plan `2026-11-20-contact-solver` §3.7, Amendments 7 to 10).
/// Only the solver pipeline writes them.
/// Schema 36 adds each splash's impact (0 target, 1 attacker) and its target-radius condition (an
/// `Option` of a scalar), after `offset_by_unit_radius` (plan `2026-11-23-splash-centres` D-6).
/// Schema 37 adds each splash's cliff rule (0 same level, 1 any level) and its other-level target
/// strike (a `bool`), after `target_radius_below` (plan `2026-11-23-splash-cliff-levels` D-5).
/// Schema 38 adds each weapon's first-strike delay, `WeaponSpec::first_strike_delay_ticks`, after
/// `attacks_count` (plan `2026-11-23-strike-delays` D-6).
/// Schema 39 adds each resource node's release tick, `ResourceLines::release_tick`, after the
/// map's resource nodes (plan `2026-11-23-harvest-handoff` D-3).
/// Schema 40 adds each weapon's movement rule (0 stopped, 1 slowing, 2 moving) and whether it fires
/// outside an attack order (a `bool`), `WeaponSpec::allowed_movement` and
/// `WeaponSpec::fires_outside_attack_order`, after `turret_idle` (plan `2026-11-23-turret-wind-up`
/// D-9).
/// Schema 41 adds each entity's attack-reveal counters per player, `Entity::attack_reveal_ticks`,
/// after `displacement`, and each weapon's attack visibility (0 snapshot, 1 visible with its
/// reveal ticks, 2 hidden), `WeaponSpec::attack_visibility`, after `melee` (plan
/// `2026-11-23-vision-and-detection` D-7).
/// Schema 43 adds each entity's teleport count, `Entity::teleport_count`, after
/// `attack_reveal_ticks`, each projectile's target teleport count,
/// `ActiveProjectile::target_teleport_count`, after `strikes`, and each weapon's missile
/// validation (weapon, teleport; a `bool` each), `WeaponSpec::missile_validation`, after
/// `attack_visibility` (plan `2026-11-24-weapon-validation` D-7). Number 42 is reserved for the
/// contact solver's branch; whichever merges second takes the next free number.
/// Schema 44 adds each unit task's housing structure, `UnitTask::housed_in`, after `last_node`
/// (plan `2026-11-24-hidden-harvesters` D-3). Number 42 is reserved for the contact solver's
/// branch.
/// Schema 45 adds each weapon's fire rules (a `bool` each), `WeaponSpec::fires_at_other_targets`
/// and `WeaponSpec::locks_turret_while_firing`, after `fires_outside_attack_order`, and each
/// entity's own weapon target, `Entity::weapon_target`, after `current_target` (plan
/// `2026-11-24-fire-rules` D-8). Number 44 is the hidden-harvesters
/// plan's, merged first.
/// Schema 46 changes no encoding: it marks the contact solver becoming the default movement
/// pipeline (plan `2026-11-20-contact-solver` WP6), so a replay recorded under the legacy
/// pipeline is refused by its schema instead of diverging at its first contact. Number 42, once
/// reserved for this plan, stays unused (its retarget field, G-6′, was stopped, Amendment 18).
/// Schema 47 adds each unit's last seen point of its attack order's target,
/// `MovementMemory::last_seen` (target, point and whether it is lost), after `slot` (plan
/// `2026-11-24-weapon-validation` Amendment 2, B-195). The number is the next free at merge.
/// Schema 48 replaces each entity's rally by its routes, `Entity::rallies`, in the same place: the
/// route count, then per route its slot (a `u8`), its waypoint count and each waypoint in the
/// rally's encoding (plan `2026-11-25-rallies` D-2). The number is the next free at merge.
/// Schema 49 adds whether each weapon's turret tracks any enemy (a `bool`),
/// `WeaponSpec::turret_tracks_any_enemy`, after `locks_turret_while_firing`, and the enemy each
/// unit's turret tracks, the world's `tracked_targets` table (its length, then each unit and
/// enemy id in unit id order), after the route groups (plan `2026-11-26-turret-tracking-weapon`
/// D-8, Amendment 1). The number is the next free at merge.
/// Schema 50 adds the `Follow` order (tag 19, then its target and kind, 0 `Move` and 1
/// `AcquireMove`) and each unit's follow rest, `MovementMemory::follow_rest`, after `last_seen`
/// (plan `2026-11-26-follow-order` D-1, D-4). The number is the next free at merge.
/// Schema 53 adds each weapon's launch visibility (0 snapshot, 1 visible with its reveal ticks, 2
/// hidden), `WeaponSpec::launch_visibility`, after `missile_validation` (plan
/// `2026-11-27-launch-and-spell-visibility` D-5). The number is the next free at merge: 51 and 52
/// are reserved for the Gated movement plan.
/// Schema 56 adds each weapon's missile movers, `WeaponSpec::missile_movers` (their count, then
/// per mover its range bound and its phases, each phase's start speed, acceleration, top speed
/// and end), after `launch_visibility`, and each projectile's mover index, phase and path flown,
/// `ActiveProjectile::{mover, phase, travelled}`, after `target_teleport_count` (plan
/// `2026-11-27-weapon-delivery` D-6). The number is the next free at merge: 54 and 55 are
/// reserved for the Gated movement plan.
/// Schema 57 adds each entity's hangar, `Entity::hangar` (an option tag, then its docked records'
/// count and each record's life, shields and regeneration clock, its launched and queued counts,
/// its build progress, its target and its launch channel's tries and countdown), and each
/// launched member's link home, `Entity::hangar_link` (an option tag, then the hangar unit's id
/// and the returning flag), after `teleport_count`; and each weapon's magazine launch,
/// `WeaponSpec::magazine_launch` (an option tag, then its tries and interval), after
/// `missile_movers` (plan `2026-11-28-carrier-interceptors` D-3, D-4, §5). The number is the next
/// free at merge: 54 and 55 are reserved for the Gated movement plan.
/// Schema 60 encodes each missile phase's end as `MissilePhase::ends`, an option tag, then a
/// variant tag (`Flown` 0, `Remaining` 1) and its value, in place of `ends_after` (plan
/// `2026-11-28-missile-movers-b52` D-2, D-5). The number is the next free at merge: 58 and 59
/// are reserved for the Gated movement plan.
/// Schema 61 adds each entity's strike magazine, `Entity::strike_magazine` (an option tag, then
/// its armed count, arming and build countdowns), and timed life, `Entity::timed_life` (an option
/// tag, then its ticks), after `hangar_link`; and each weapon's impact spawn,
/// `WeaponSpec::impact_spawn` (an option tag, then its unit, count per strike, search range,
/// timed life and order), after `magazine_launch` (plan `2026-11-28-broodlings` D-3 to D-5). The
/// number is the next free at merge.
/// Schema 62 adds the world's pending death spawns, `SimWorld::pending_death_spawns` (a section
/// `death-spawns`: its length, then each entry's countdown, host type, owner, point and heading),
/// after the turret tracking (plan `2026-12-01-death-spawns-and-hangar-commands` D-2). The number
/// is the next free at merge.
/// Schema 63 adds each hangar's auto-build switch, `HangarState::auto_build` (a `bool`), after
/// `channel`, and the `UnitOrder` tags 20 to 22 (`HangarBuild`, `HangarCancelLast`,
/// `SetHangarAutoBuild` and its `bool`) (plan `2026-12-01-death-spawns-and-hangar-commands` D-6,
/// D-7). The number is the next free at merge.
/// Schema 64 adds the `UnitOrder` tag 23, `LoadUnit`, and its passenger's id (plan
/// `2026-12-03-movement-work-on-solver` WP-T1, B-247). The number is the next free at merge.
/// Schema 65 adds each missile phase's throw and turn rate, `MissilePhase::{throw, turn_rate}`
/// (option tags, then the throw's yaw, horizontal share, bands, rise and gravity, and the turn),
/// after `ends`, and each projectile's frame, heading and throw draw,
/// `ActiveProjectile::{frame, heading, throw_draw}`, after `travelled` (plan
/// `2026-11-27-missile-throws-and-escorts` D-1, D-2). The number is provisional, the next free at
/// merge (63 is the hangar commands', 64 the transport load's, on `main`).
/// Schema 66 adds the map's diagonal cuts, a section `diagonal-cuts` (their count, then each cut's
/// cell index, direction, foot level and highest threshold), after the map (plan
/// `2026-12-02-diagonal-cliff-walkability` D-1, §7.1). The number is provisional, the next free
/// at merge.
/// Schema 67 adds each unit's strafe exit, `MovementMemory::strafe_exit` (an option tag, then the
/// point), after `follow_rest`, and each weapon's strafe, `WeaponSpec::strafe` (an option tag,
/// then its loiter radius and inner loiter radius), after `impact_spawn` (plan
/// `2026-12-03-movement-work-on-solver` WP-I1, D-S1, D-S2, B-229). The number is provisional,
/// the next free at merge (66 is diagonal walkability WP2's, on `main`).
/// Schema 68 adds the splash shape's tag 2, `SplashShape::Arc`, and its half angle (plan
/// `2026-11-05-sc2-deviation-fixes` `WP8c`, B-19), wherever a weapon's splash is hashed. The number
/// is provisional, the next free at merge.
/// Schema 69 adds each weapon's bounce chain, `WeaponSpec::bounce` (an option tag, then its search
/// radius and its steps), after `strafe`, and each missile's chain, `ActiveProjectile::chain` (a
/// length prefix, then the ids), after `throw_draw` (plan `2026-11-05-sc2-deviation-fixes` `WP8d`,
/// B-20). The number is provisional, the next free at merge.
/// Schema 70 adds each unit's polar-horizon lateral turn preference, `MovementMemory::side_pref`
/// (an `i16`), immediately after `side_left` (plan `2026-11-28-unified-crowd-horizon` §3,
/// Amendment 6, numbered 70 by Amendment 7 `WP13` on merging `main`'s schema 69), and after it
/// the enemy a horizon chase last left, `MovementMemory::left_target` (an option tag, then
/// the id; Amendment 7 `WP14`, `D-H7e`). Both are new on this branch, so they share the number.
/// Schema 71 adds the world's creep, a section `creep` after `death-spawns`: the field's width
/// and height, its cell words (a length, then each `u64`, bit `i % 64` of word `i / 64` for
/// row-major cell `i`), the live sources sorted by entity (a length, then each source's entity,
/// rule index, anchor cell, phase tag (0 build, 1 growing, 2 grown), period accumulator and
/// cursor) and the receding patches in creation order (a length, then each patch's cells, cursor
/// and accumulator) (plan `2026-12-02-creep` §3.2, WP2). Support counts and growth orders are
/// derived and not hashed. The number is provisional, the next free at merge (70 is the
/// Horizon movement pipeline's, on `main`).
/// Schema 72 adds each entity's own motion, `Entity::own_velocity` (a vector), after `velocity`,
/// and each weapon's `NoDeceleration`, `WeaponSpec::stops_without_deceleration` (a `bool`), after
/// `allowed_movement` (plan `2026-12-03-slowing-and-no-deceleration` D-1, D-4, §5). The number is
/// provisional, the next free at merge (71 is the creep field's, on `main`).
/// Schema 73 adds each entity's creep generation switch, `Entity::generating_creep` (a `bool`),
/// after `timed_life`; the creep phase tag 3, `CreepPhase::Delay` (a source waiting out its
/// rule's delay, its accumulator counting towards the delay); and the `UnitOrder` tag 24,
/// `SetCreepGeneration`, and its `bool` (plan `2026-12-02-creep` WP6). The number is provisional,
/// the next free at merge (72 is the slowing plan's, on `main`).
/// Schema 74 adds the map's convex bevels, a section `convex-bevels` (the count of bevelled cells,
/// then each one's cell index and corner bits), after the diagonal cuts, and caps the clearance
/// field beside them (plan `2026-12-02-diagonal-cliff-walkability` Amendment 3, A3.4, A3.5). The
/// number is provisional, the next free at merge (73 is the creep plan's WP6, on `main`).
/// Schema 75 adds each entity's spent charges, `Entity::ability_uses` (four `u8`), after
/// `generating_creep` (plan `2026-12-02-creep` WP-T, D-10: the Creep Tumor's one spawn).
/// Schema 76 adds each entity's unit morph, `Entity::morph` (an option tag, then the source and
/// target types, the exact remaining and total ticks, the minerals and gas paid and the supply
/// increment), after `ability_uses`; the `ProductionItem` tag 2, `Morph`, and its target; and the
/// `UnitOrder` tags 25, `Morph`, with its target, and 26, `CancelMorph` (plan
/// `2026-12-02-morphs-larva-warpin-power` WP1).
/// Schema 77 adds each entity's warp-in, `Entity::warp` (an option tag, then the gate, its
/// type, the exact progress and total, and the minerals and gas paid), its warp charge,
/// `Entity::warp_charge` (the exact remaining ticks), and its automatic-morph switch,
/// `Entity::auto_morph_disabled` (a `bool`), after `morph`; and the `UnitOrder` tag 27, `WarpIn`,
/// with its product and point (plan `2026-12-02-morphs-larva-warpin-power` WP6).
/// Schema 78 adds each entity's larva spawner state, `Entity::larva` (an option tag, then the
/// natural accumulator, the queued injects as a count and each inject's larva and exact
/// remainder, the larva waiting for release, the release accumulator, and the standing larva as
/// a count and their ids), and its larva link, `Entity::larva_of` (an option tag, then the
/// spawner, the anchor and the wander accumulator), after `auto_morph_disabled` (plan
/// `2026-12-02-morphs-larva-warpin-power` WP7), and every supply amount (`PlayerResources`,
/// `Entity::captured_supply_used` and `captured_supply_provided`, `ProductionJob::reserved_supply`,
/// `MorphProgress::supply_delta`) is encoded as its count of half units (plan
/// `2026-12-05-half-unit-supply`).
/// Schema 79 replaces each entity's automatic-morph switch, `Entity::auto_morph_disabled` (a
/// `bool`), with its autocast switches, `Entity::autocast` (a `u8`, bit `i` the archetype's
/// `i`-th autocast), at the same place after `warp_charge`; and adds the `UnitOrder` tag 28,
/// `SetAutocast`, with its key (tag 0 the attack dash; tag 1 a morph, then its target) and its
/// `bool` (plan `2026-12-07-autocast-toggle` §5). The number is provisional, the next free at
/// merge (78 is the larva and half-unit supply schema, on `main`).
/// Schema 80 adds each entity's unload countdown, `Entity::unload_cooldown` (a `u16`), after
/// `attack_dash_cooldown`; and the `UnitOrder` tag 29, `UnloadAt`, with its target point (plan
/// `2026-12-07-transport-unload-cadence` §6).
/// Schema 81 adds each entity's place in the boarding order, `Entity::boarding_seq` (a `u64`),
/// and its unload here, `Entity::unload_here` (an option tag, then the idle ticks, a `u16`),
/// after `unload_cooldown`; the world's next boarding place, `SimWorld::next_boarding_seq` (a
/// `u64`), after `next_projectile_id` in the clock section; and the `UnitOrder` tag 30,
/// `LoadAll`, with no payload (plan `2026-12-07-transport-unload-cadence` Amendment 1, A1.9).
/// Schema 82 adds each weapon's acquisition exclusions, `WeaponSpec::acquire_excludes` (a `u16`,
/// like `target_flags`), after `target_flags`; and the `AutocastKey` tag 2, `AcquireExcluded`,
/// with no payload (plan `2026-12-07-autocast-toggle` Amendment 1, §A1.5).
/// Schema 83 adds each entity's zone point, `Entity::mode_zone` (an option tag, then the point),
/// after `pending_ability`; and the `UnitOrder` tag 31, `SwitchMode`, with its ability index, its
/// direction (0 `Enter`, 1 `Leave`) and its optional point (plan
/// `2026-12-08-liberator-defender-viking-landing` §6).
/// Schema 84 adds whether each unit's pursuit stood in its weapon's band of its target last tick,
/// `MovementMemory::chase_in_reach` (a `bool`), after `strafe_exit` (plan
/// `2026-11-28-unified-crowd-horizon` Amendment 28, `D-H11′`, re-landed under Q0200 (a)), after
/// the transport (81), Baneling switch (82) and Liberator/Viking (83) schemas.
/// Schema 85 adds each entity's spell channel, `Entity::channel` (an option tag, then its
/// ability index, its target, its start tick and its pending end as an option tag then the
/// reason's tag), after `mode_zone`, and the owner a controlled unit returns to,
/// `Entity::controlled_from` (an option tag, then the player), after it; and the `UnitOrder` tag
/// 32, `CancelChannel`, with no payload; and each projectile's attacker plane,
/// `ActiveProjectile::attacker_plane` (a `MoverType` tag), after `chain` (plan
/// `2026-12-08-control-spells` §6, D-8).
/// Schema 86 adds each weapon's uneven strike gaps, `WeaponSpec::uneven_strike_intervals` (an
/// option tag, then the count of gaps and each gap, a `u16`), after `strike_interval_ticks`,
/// wherever a weapon is hashed (projectiles and pending shots; plan
/// `2026-12-09-permanent-cloak-and-thor-modes` §6, D-3).
/// Schema 87 adds each carrier's load countdown, `Entity::load_cooldown` (a `u16`), after
/// `unload_cooldown`, and an unload here's boarding bound, `UnloadHere::boarded_before` (a `u64`),
/// after its idle ticks (plan `2026-12-09-nydus-network` §6).
/// Schema 88 adds each construction record's raiser, `Construction::raising` (a tag: 0
/// `Builders`, 1 `Itself`), the builder hidden inside it, `Construction::consumed_builder` (an
/// option tag, then its id and its release `bool`), and its shield gain,
/// `Construction::shields_per_tick` and `Construction::final_shields_residue` (`SimScalar` raw),
/// after `last_worked_tick`; and each entity's foundation, `Entity::inside_foundation` (an option
/// tag, then the id), after `controlled_from` (plan `2026-12-10-faction-construction` §6).
/// Schema 89 adds each entity's cliff jump, `Entity::cliff_jump` (an option tag, then its phase
/// tag — 0 `PreLaunch`, 1 `Flight`, 2 `PostLand`, 3 `MoveOut` — its ticks left in the phase, a
/// `u32`, its launch point and its landing point), after `movement` (plan
/// `2026-12-10-cliff-walkers-and-jumpers` D-6, §6).
/// Schema 90 adds each entity's salvage countdown, `Entity::salvage_remaining_ticks` (a `u16`),
/// after `larva_of`, and encodes an autocast key's `LeaveMode` (tag 3, then its mode's name)
/// (plan `2026-12-12-sc2-mechanic-gaps` §6, D-1, D-4).
/// Schema 91 adds each entity's autocast disabler countdown, `Entity::autocast_block_ticks` (a
/// `u16`), after `salvage_remaining_ticks`, and each spell missile's flight state,
/// `ActiveMissile::speed` and `ActiveMissile::flown` (`SimScalar` raw) and `ActiveMissile::phase`
/// (a `u8`), after `target`; and each weapon's release slop, `WeaponSpec::range_slop`
/// (`SimScalar` raw), after `max_range`, wherever a weapon is hashed (plan
/// `2026-12-13-sc2-ability-mode-and-slop-gaps` §6, D-7, D-8, D-9).
/// Schema 92 adds each entity's zone search state, `Entity::zone_marks` (an option tag, then the
/// next search's countdown, a `u16`, the break's countdown as an option tag then a `u16`, and the
/// marks as a count then each id and its remaining ticks, a `u16`, in ascending id), after
/// `mode_zone` (plan `2026-12-14-morph-sections` §6, D-3, D-4).
/// Schema 93 adds each placed structure's open footprint, `PlacedStructure::ground_open` (a
/// `bool`), after its `prior_flags`, and each player's placement-only memory,
/// `SimWorld::known_unbuildable_cells`, after `known_blocked_cells` (plan
/// `2026-12-15-swarm-playable` §6, D-8, Amendment 1).
/// Schema 94 adds each entity's merge, `Entity::merge` (the partner as an option tag then its id,
/// then the forming countdown as an option tag then its raw fixed point), and its cast holds,
/// `Entity::holds` (the prep as an option tag, then its ability index, target point, target unit
/// and ticks left; the finish as an option tag, then its ability index and ticks left), after
/// `autocast_block_ticks`; each effect context's root cast point, `EffectContext::cast_point` (an
/// option tag then the point), after `target`; and the merge command, `UnitOrder::Merge`, as tag
/// 33 then its partner as an option (plan `2026-12-15-hellbat-archon-battlecruiser` §6, D-5, D-7,
/// D-8).
/// Schema 95 adds each entity's healing, `Entity::healing` (an option tag, then its ability index,
/// its target unit and the two raws of its running repair cost), after `holds`; and the healer
/// autocast key, `AutocastKey::Ability`, as tag 4 then its holder archetype and ability index
/// (plan `2026-12-16-heal-and-repair` §6, D-4, D-6).
/// Schema 98 adds each entity's clean-room state, `Entity::cleanroom` (its mode tag — 0 `Idle`,
/// 1 `Move`, 2 `Attack`, 3 `Wait` — intent direction, want-speed (`SimScalar` raw), commitment
/// (an option tag, then its side tag — 0 `Left`, 1 `Right` — kind tag — 0 `Hard`, 1 `Soft` —
/// origin, wall flips (a `u8`), boxed ticks and soft ticks left (each a `u16`)), trap back-off
/// (a `u8` level and a `u16` countdown), latched wait (a `bool`), retarget clock (a `u16`) and
/// assigned place (an option tag, then its target id, index (a `u16`) and row (a `u8`))), after
/// `holds` (plan `2026-12-20-cleanroom-movement` §2.2, WP-C2). Schema 95 (heal-repair) is the step
/// before it; 96–97 are Horizon trial numbers released unused.
/// Schema 99 hashes `Entity::cleanroom` in its built shape (plan `2026-12-20-cleanroom-movement`
/// WP-C5 to WP-C7c, landing L-1, Amendment 24 (b) B-5): the fields of `CleanroomMemory` in
/// declaration order (mode, intent direction, want-speed, side, side ticks left, episode, trap,
/// latched wait, retarget clock, place, blocked, travel, group, arrived), its last the yield the
/// unit remembers (Amendment 23, B-425): an option tag, then the friend's id and the ticks waited
/// (a `u16`).
/// Schema 100 adds where a unit stands and since when, `CleanroomMemory::standing`, after the
/// remembered yield: an option tag, then the position (two `SimScalar` raws) and the tick (a
/// `u32`) (owner answer Q0265).
/// Schema 101 adds what ends a match that stands still, after the defeated players of
/// `SimWorld::match_state`: the tick of the latest progress (a `u32`),
/// the players who have owned a town hall (a `u8` mask), per player slot the tick a player was
/// first without one (an option tag, then a `u32`) and the revealed players (a `u8` mask).
/// Schema 102 removes the state that only the deleted movement code wrote (plan
/// `2026-12-20-cleanroom-movement` WP-C10): each unit's route waypoints, the
/// arrival, progress, repath, surround-walk, side-rule, left-target, slot and chase-in-reach
/// fields of `MovementMemory`, and the lane tag of each route group.
/// Schema 103 adds how long an idle unit has been giving way to moving friends,
/// `CleanroomMemory::give_way`, after where it stands: the ticks it gave way and the ticks left in
/// which it refuses (each a `u16`).
/// Schema 104 adds to it where the unit stood before it gave way (an option tag, then two
/// `SimScalar` raws), the ticks since it last did and those its way back was held up (each a
/// `u16`).
/// Schema 105 adds how far a unit has come on its `Move`, `CleanroomMemory::progress`, at the end
/// of that state: an option tag, then the way left at the last progress and on the last tick (each
/// a `SimScalar` raw) and the ticks since (a `u16`).
/// Schema 106 replaces the flag that a unit arrived, in the same state, by the point its last travel
/// order named: an option tag, then two `SimScalar` raws.
/// Schema 107 adds whether each carrier stops on its way for the passengers told to board it,
/// `Entity::awaits_passengers` (a `bool`), after `unload_here`.
/// Schema 108 makes that point a flag again (one byte), and adds whether a travel goal's spot is
/// final at the end of `TravelGoal` (one byte).
/// Schema 109 adds the ticks of production a unit has earned and not yet counted,
/// `Entity::production_credit` (a `SimScalar` raw), at the end of the entity.
/// Schema 110 adds the structure a module adds production lines to, `Entity::serves` (an option
/// tag, then the id), at the end of the entity.
/// The numbers are provisional (86 is the cloak/Thor build's, now on this branch's base) and each
/// step renumbers to the next free number at merge.
pub const CHECKSUM_SCHEMA_VERSION: u32 = 110;

// PERFORMANCE RATIONALE:
// Why: Serializing a complete world into a temporary byte vector allocates per checksum.
// What: Stream canonical fields directly into xxHash64 without cloning world state.
// Trade-off: Full coverage scans map cells for each player as well as dynamic objects;
// this costs more than hashing only kinematics, but detects hidden divergence.

/// Encodes the map's diagonal cuts (`sim_map::diagonal`), as the pathfinder holds them in
/// row-major order: their count, then each cut's row-major cell index, direction `(dx, dy)`, foot
/// level `lb` and highest threshold `t_hi`. The cuts are a pure function of the hashed cells;
/// encoding them makes the walkable rule of plan `2026-12-02-diagonal-cliff-walkability` a
/// hashed fact, so a replay recorded under another rule fails at its first checkpoint.
fn encode_diagonal_cuts(world: &SimWorld, encoder: &mut Encoder) {
    let cuts = world.pathfinder.diagonal_cuts();
    encoder.length(cuts.len());
    for cut in cuts {
        let (x, y) = cut.cell;
        (y * world.map.width() + x).encode(encoder);
        cut.dir.0.encode(encoder);
        cut.dir.1.encode(encoder);
        cut.lb.encode(encoder);
        cut.t_hi.encode(encoder);
    }
}

/// Encodes the map's convex bevels (`sim_map::diagonal`, plan
/// `2026-12-02-diagonal-cliff-walkability` Amendment 3, A3.5), as the pathfinder holds them in
/// row-major order: the count of bevelled cells, then each cell's row-major index and its
/// `BevelCorners` bits. The bevels are a pure function of the hashed cells; encoding them makes
/// the clip a hashed fact, so a replay recorded under the whole-cell corner fails at its first
/// checkpoint.
fn encode_convex_bevels(world: &SimWorld, encoder: &mut Encoder) {
    let bevels = world.pathfinder.convex_bevels();
    encoder.length(bevels.len());
    for &((x, y), corners) in bevels {
        (y * world.map.width() + x).encode(encoder);
        corners.bits().encode(encoder);
    }
}

/// Computes a partial entity/projectile digest using ticks and an initial RNG seed.
///
/// Preserves the historical call signature, but the canonical schema changes digest
/// values. This cannot observe live RNG position or other world state. Use
/// [`SimWorld::compute_checksum`] for lockstep world verification. Its domain is
/// deliberately distinct from the world digest.
#[must_use]
pub fn compute_world_checksum(
    tick: u64,
    rng_seed: u64,
    entities: &BTreeMap<EntityId, Entity>,
    projectiles: &[ActiveProjectile],
) -> u64 {
    let mut encoder = Encoder::new("space-scuffle/entity-projectile");
    tick.encode(&mut encoder);
    rng_seed.encode(&mut encoder);
    entities.encode(&mut encoder);
    projectiles.encode(&mut encoder);
    encoder.finish()
}

/// Computes a canonical digest of persistent dynamic state without mutating `world`.
///
/// Requires identical unit/upgrade catalogs and a pathfinder initialized for the
/// world's map. Catalog definitions, transient visual events, previous checksum,
/// allocation capacities and algorithm workspaces are excluded. Persistent gameplay
/// state and retained entity presentation state are included. This schema has no
/// compatibility with the historical unversioned checksum.
#[must_use]
pub fn compute_simulation_checksum(world: &SimWorld) -> u64 {
    let mut encoder = Encoder::new("space-scuffle/dynamic-world");
    "clock-and-rng".encode(&mut encoder);
    world.current_tick.encode(&mut encoder);
    world.rng_seed.encode(&mut encoder);
    world.rng.get_seed().as_slice().encode(&mut encoder);
    world.rng.get_stream().encode(&mut encoder);
    world.rng.get_word_pos().encode(&mut encoder);
    world.next_entity_id.encode(&mut encoder);
    world.next_projectile_id.encode(&mut encoder);
    world.next_boarding_seq.encode(&mut encoder);
    world.vision_aware_pathfinding.encode(&mut encoder);

    "entities".encode(&mut encoder);
    world.entities.encode(&mut encoder);
    "projectiles".encode(&mut encoder);
    world.projectiles.encode(&mut encoder);
    "players".encode(&mut encoder);
    world.player_resources.as_slice().encode(&mut encoder);
    world.player_upgrades.as_slice().encode(&mut encoder);
    world.match_state.encode(&mut encoder);
    "effects".encode(&mut encoder);
    world.effects.encode(&mut encoder);
    "route-groups".encode(&mut encoder);
    world.next_route_group.encode(&mut encoder);
    world.route_groups.encode(&mut encoder);
    "turret-tracking".encode(&mut encoder);
    encoder.length(world.tracked_targets.entries().len());
    for (unit, enemy) in world.tracked_targets.entries() {
        unit.encode(&mut encoder);
        enemy.encode(&mut encoder);
    }
    "death-spawns".encode(&mut encoder);
    world.pending_death_spawns.encode(&mut encoder);
    "creep".encode(&mut encoder);
    world.creep.encode(&mut encoder);

    "map".encode(&mut encoder);
    world.map.width().encode(&mut encoder);
    world.map.height().encode(&mut encoder);
    world.map.cells().encode(&mut encoder);
    world.map.structures().encode(&mut encoder);
    world.map.resources().encode(&mut encoder);
    "resource-lines".encode(&mut encoder);
    world.resource_lines.release_ticks().encode(&mut encoder);
    world.map.watchtowers().encode(&mut encoder);
    "diagonal-cuts".encode(&mut encoder);
    encode_diagonal_cuts(world, &mut encoder);
    "convex-bevels".encode(&mut encoder);
    encode_convex_bevels(world, &mut encoder);

    "vision".encode(&mut encoder);
    encoder.length(world.vision_maps.as_slice().len());
    for vision in &world.vision_maps {
        vision.width().encode(&mut encoder);
        vision.height().encode(&mut encoder);
        vision.states().encode(&mut encoder);
        vision.visible_counter().encode(&mut encoder);
        vision.detector_counter().encode(&mut encoder);
    }
    world.known_blocked_cells.as_slice().encode(&mut encoder);
    world
        .known_unbuildable_cells
        .as_slice()
        .encode(&mut encoder);

    "navigation".encode(&mut encoder);
    world.pathfinder.nav_version().encode(&mut encoder);
    world.map.width().encode(&mut encoder);
    world.map.height().encode(&mut encoder);
    let (clearance, static_clearance) = world.pathfinder.clearance_grids();
    encoder.paired_grids(clearance, static_clearance);
    encoder.finish()
}
