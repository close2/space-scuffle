//! Tick phase 2: production, per-entity timers and regeneration, and the effect engine.
//!
//! # Responsibility
//! Advances production, then each living entity's channel, cooldown, buff, damage-delay,
//! regeneration, mode-drain, strike-magazine, hit-flash and timed-life timers, then the world's
//! pending death spawns (`super::death_spawns`), then the effect engine's missiles, persistents,
//! statuses and displacements (stepped by `crate::effects`, which owns them), then the healers
//! (`super::healing`), then completes production.
//!
//! # How it fits
//! The second phase of `step_into`, after commands and before unit tasks. Damage (phase 9,
//! effects here) resets `Entity::ticks_since_last_damage` through `Entity::apply_damage`; this
//! phase counts it up and gates life and shield regeneration on the archetype's catalog delays
//! (`hp_regen_delay_ticks`, `shield_regen_delay_ticks`). Construction (phase of unit tasks,
//! `production::construction`) completes a foundation after this phase, so regeneration
//! starts on the tick after completion.
//!
//! # Invariants
//! - Dead entities are skipped: regeneration never resurrects them before reap.
//! - Entities are visited in `EntityId` order, so the phase is deterministic.
//! - `ticks_since_last_damage` rises by exactly one per tick per living entity, before any
//!   regeneration reads it, and is reset to 0 only by `Entity::apply_damage`, for damage to
//!   shields or life.
//! - No vital regenerates before the entity is completed (plan `2026-11-23-regeneration`
//!   D-1): a foundation gains life only from the work done on it and holds its energy, and
//!   regeneration starts on the tick after completion. The counter counts during
//!   construction all the same.
//! - Life regenerates on a tick if and only if the entity is completed and that counter is at
//!   least `hp_regen_delay_ticks`: a delay of d regenerates first on the d-th tick after the
//!   damage, and 0 means every tick.
//! - Energy regenerates on every tick the entity is completed, with no delay: neither a cast
//!   nor damage pauses it, as no layer of the 5.0.14 data sets `EnergyRegenDelay`.
//! - Shields regenerate on a tick if and only if the counter is at least
//!   `shield_regen_delay_ticks` and the entity is completed.
//! - Regeneration never exceeds `max_hp` or `max_shields`.
//! - A new entity's counter is `u16::MAX`, which satisfies every delay.
//! - A strike magazine (plan `2026-11-28-broodlings` D-3) steps once per tick, before the weapon
//!   phase reads it ([`crate::entity::StrikeMagazineState::tick`]).
//! - A timed life (D-5) falls by one per tick and is counted last: on the tick it reaches 0 the
//!   unit's life and shields are set to 0 with no damage source, after regeneration, so the reap
//!   of the same tick removes it with its ordinary death. A unit created on tick T with `n` ticks
//!   dies on tick T + n.
//! - A unit settled in a mode whose `auto_leave` rule its `LeaveMode` switch turns on starts the
//!   leave by itself, after the automatic morphs, when an enemy the rule admits is near (plan
//!   `2026-12-12-sc2-mechanic-gaps` D-4, `world/auto_leave.rs`).
//! - A structure whose stance changes its footprint opens it at the footprint's time on its
//!   switch's channel clock, after the per-entity upkeep and before the unit tasks, and the
//!   pathfinder is rebuilt once when any opened (plan `2026-12-15-swarm-playable` D-8,
//!   `world/footprint_switch.rs`).
//! - Healers restore and pay after the effect sub-steps and the channel pass, before the unit
//!   tasks, acquisition and movement, in ascending id (plan `2026-12-16-heal-and-repair` D-4,
//!   `world/healing.rs`): restoring is not damage, so it resets no regeneration delay.
//! - A foundation whose record raises itself (`Raising::Itself`: laid by an ability, plan
//!   `2026-12-02-creep` D-10, or by a released builder, plan `2026-12-10-faction-construction`
//!   D-2) gains one worked tick per tick after the per-entity upkeep, with no builder, so a
//!   foundation laid on tick T with `n` build ticks completes on tick T + n. A completed unit
//!   in its default stance whose archetype has an automatic ability casts it next, by itself,
//!   in entity order: a structure completed on tick T casts on tick T + 1.

use super::abilities::Caster;
use crate::catalog::{UnitArchetype, UnitCatalog};
use crate::entity::Entity;
use crate::production::construction::Raising;
use crate::world::stance_motion::StanceResearch;
use crate::SimWorld;
use sim_types::{EntityId, SimScalar};

impl SimWorld {
    /// Phase 2: Update production timers, buffs, passive regeneration, and shield delays.
    ///
    /// One front production job advances per entity, including jobs enqueued in
    /// phase 1 of this tick. A zero-duration job completes on its first update;
    /// the next queued job starts advancing on the following update.
    /// Direct phase callers must establish `validate_transport_links` beforehand;
    /// normal `step_into` establishes this precondition once for its phase sequence.
    pub fn update_production_and_buffs(&mut self) {
        self.advance_production();
        // Unit morphs count down inside production, in `EntityId` order (plan
        // `2026-12-02-morphs-larva-warpin-power` §5).
        self.advance_morphs();
        // A landing glides and is checked before the channels count down, so its last step and
        // the check fall on the tick its stance applies (plan
        // `2026-12-08-liberator-defender-viking-landing` D-6).
        self.step_landings();
        let catalog = &self.catalog;

        // PERFORMANCE RATIONALE:
        // Why: Foundations that raise themselves and units due to cast an automatic ability are
        // rare, and a second walk of every entity each tick to find them would cost as much as
        // the upkeep itself.
        // What: The upkeep walk notes them, in entity order, into two retained scratch lists.
        // Trade-off: The walk reads each living entity's archetype once more; the lists grow to
        // their high-water mark and then allocate nothing.
        let mut raising = std::mem::take(&mut self.production.self_driven.raising);
        let mut automatic = std::mem::take(&mut self.production.self_driven.automatic);
        let mut auto_morphs = std::mem::take(&mut self.production.self_driven.auto_morphs);
        let mut auto_leaves = std::mem::take(&mut self.production.self_driven.auto_leaves);
        let mut salvaged = std::mem::take(&mut self.production.self_driven.salvaged);
        let mut opening = std::mem::take(&mut self.production.self_driven.opening);
        opening.clear();
        salvaged.clear();
        raising.clear();
        automatic.clear();
        auto_morphs.clear();
        auto_leaves.clear();
        let (upgrades, power, map) = (&self.player_upgrades, &*self.power, &self.map);
        let research = StanceResearch::new(upgrades, &self.upgrade_catalog);
        for entity in self.entities.values_mut() {
            upkeep_entity(entity, catalog, research);
            if let Ok(arch) = catalog.get(entity.unit_type_id) {
                super::footprint_switch::note_mode_footprint(
                    entity,
                    arch,
                    research,
                    map,
                    &mut opening,
                );
            }
            super::autocast::hold_morph_autocasts(entity, catalog);
            note_self_driven(entity, catalog, &mut raising, &mut automatic);
            note_auto_morph(entity, catalog, upgrades, power, &mut auto_morphs);
            super::auto_leave::note_auto_leave(entity, catalog, &mut auto_leaves);
            if super::salvage::count_down_salvage(entity) {
                salvaged.push(entity.id);
            }
        }
        // Plan `2026-12-15-swarm-playable` D-8: a footprint due this tick opens before the unit
        // tasks and movement read the map.
        self.apply_mode_footprints(&opening);
        self.production.self_driven.opening = opening;
        // Plan `2026-12-02-creep` D-10: a foundation that raises itself advances (plan
        // `2026-12-10-faction-construction` D-2: whoever laid it), and a unit casts its automatic
        // ability by itself, both after the per-entity upkeep.
        self.raise_unattended_foundations(&raising);
        for &(id, index) in &automatic {
            if let Err(source) = self.try_cast_as(
                Caster::Itself,
                id,
                index,
                (None, None),
                Some(sim_types::ModeDirection::Enter),
            ) {
                self.report_movement_invariant(source);
            }
        }
        self.production.self_driven.raising = raising;
        self.production.self_driven.automatic = automatic;
        // Plan `2026-12-02-morphs-larva-warpin-power` D-11: an idle structure whose owner meets
        // an automatic morph's requirements starts it by itself, admitted as the command is.
        self.start_auto_morphs(&auto_morphs);
        self.production.self_driven.auto_morphs = auto_morphs;
        // Plan `2026-12-12-sc2-mechanic-gaps` D-4: a unit settled in a mode whose leave switch
        // is on leaves it by itself when an enemy its rule admits is near.
        self.leave_modes_by_autocast(&auto_leaves);
        self.production.self_driven.auto_leaves = auto_leaves;
        // Plan `2026-12-12-sc2-mechanic-gaps` D-1: a structure whose salvage ran out is removed
        // with its refund, for this tick's reap.
        self.complete_salvages(&salvaged);
        self.production.self_driven.salvaged = salvaged;

        // Death spawns whose delay runs out are created after the per-entity upkeep, so their
        // clocks first count on the next tick (plan `2026-12-01-death-spawns-and-hangar-commands`
        // D-3).
        self.step_death_spawns();

        self.step_effects();

        // Channels end after the effect sub-steps and before the unit tasks, movement and
        // acquisition read the caster (plan `2026-12-08-control-spells` D-1).
        self.end_broken_channels();

        // Healers restore and pay after the effect sub-steps and the channel pass, before the
        // unit tasks, acquisition and movement read them (plan `2026-12-16-heal-and-repair`
        // D-4).
        self.run_healing();

        // A zone ends on the tick its unit is carried, displaced (Abduct, cast this tick or
        // earlier) or leashed away (plan `2026-12-08-liberator-defender-viking-landing` D-3).
        self.hold_mode_zones();

        // Effects may have killed a ready producer; completion rechecks its life.
        self.complete_production();
    }
}

/// Notes `entity` in `auto_morphs`, with the target, when it may start an automatic morph now
/// (plan `2026-12-02-morphs-larva-warpin-power` D-11; 5.0.14 `UpgradeToWarpGate` `AutoCastOn`):
/// it is a living, completed, powered structure with an empty queue, not stunned, not in a mode,
/// and its archetype has a queued morph named by an autocast whose switch is on (plan
/// `2026-12-07-autocast-toggle` D-5) and whose researched requirements its owner meets (the
/// first such morph). Admission decides the rest.
fn note_auto_morph(
    entity: &Entity,
    catalog: &UnitCatalog,
    upgrades: &sim_types::PerPlayer<sim_types::PlayerUpgradeState>,
    power: &crate::power::PowerWorkspace,
    auto_morphs: &mut Vec<(EntityId, sim_types::UnitTypeId)>,
) {
    if !entity.is_alive()
        || !entity.is_completed
        || !entity.production_queue.is_empty()
        || entity.is_morphing()
        || entity.active_mode.is_some()
        || entity.is_action_locked()
        // A status that suppresses morphs stops the automatic one too (plan
        // `2026-12-08-control-spells` D-7).
        || entity.status_modifiers().suppress_morph
    {
        return;
    }
    let Ok(arch) = catalog.get(entity.unit_type_id) else {
        return;
    };
    let switches = entity.autocast();
    let autocasts = &arch.capabilities.autocasts;
    let researched = &SimWorld::upgrades_of(upgrades, entity.owner).completed_upgrade_slugs;
    let Some(target) = arch
        .capabilities
        .morphs
        .iter()
        .filter(|morph| morph.queue)
        .filter(|morph| {
            autocasts
                .iter()
                .position(|autocast| autocast.source.is_morph_into(&morph.into))
                .is_some_and(|index| switches.is_on(index))
        })
        .find(|morph| {
            morph
                .requires_upgrades
                .iter()
                .all(|slug| researched.contains(slug))
        })
        .and_then(|morph| catalog.get_by_slug(&morph.into))
    else {
        return;
    };
    if power.is_unpowered(entity.id) {
        return;
    }
    auto_morphs.push((entity.id, target.unit_type_id));
}

/// Notes `entity` in `raising` when it is a living foundation whose record raises itself
/// (`Raising::Itself`; plan `2026-12-10-faction-construction` D-2), and in `automatic`, with
/// the index, when it is a completed living unit in its default stance, free of any channel,
/// whose archetype has an automatic ability (plan `2026-12-02-creep` D-10). A unit leaves its default stance by that cast, so it is noted
/// once.
fn note_self_driven(
    entity: &Entity,
    catalog: &UnitCatalog,
    raising: &mut Vec<EntityId>,
    automatic: &mut Vec<(EntityId, u8)>,
) {
    if !entity.is_alive() {
        return;
    }
    if let Some(record) = &entity.construction {
        if record.raising == Raising::Itself {
            raising.push(entity.id);
        }
        return;
    }
    let Ok(arch) = catalog.get(entity.unit_type_id) else {
        return;
    };
    if entity.active_mode.is_some() || entity.channeling_remaining_ticks > 0 {
        return;
    }
    let found = arch
        .abilities
        .iter()
        .position(|ability| ability.usage.automatic)
        .and_then(|index| u8::try_from(index).ok());
    if let Some(index) = found {
        automatic.push((entity.id, index));
    }
}

/// One tick of a docked hangar member's regeneration (plan `2026-11-28-carrier-interceptors`
/// D-3): the clock rises, then life and shields regenerate by the member archetype `arch`'s own
/// rules, as a completed entity's do in [`upkeep_entity`]. `max_hp` is the member's life maximum
/// for its owner.
pub(crate) fn regenerate_docked(
    arch: &UnitArchetype,
    max_hp: SimScalar,
    member: &mut crate::hangar::DockedMember,
) {
    member.ticks_since_last_damage = member.ticks_since_last_damage.saturating_add(1);
    if member.ticks_since_last_damage >= arch.hp_regen_delay_ticks {
        member.hp = (member.hp + arch.hp_regen_per_tick).min(max_hp);
    }
    if shields_regenerate(arch, member.ticks_since_last_damage) {
        member.shields = (member.shields + arch.shield_regen_per_tick).min(arch.max_shields);
    }
}

/// Whether shields regenerate `ticks_since_last_damage` ticks after the last damage: the
/// archetype has a shield regeneration delay and it has passed.
fn shields_regenerate(arch: &UnitArchetype, ticks_since_last_damage: u16) -> bool {
    arch.shield_regen_delay_ticks
        .is_some_and(|delay| ticks_since_last_damage >= delay)
}

/// Advances one living entity's channel, cooldown, buff, damage-delay, life and energy
/// regeneration (completed entities only), mode-drain, shield regeneration, strike-magazine,
/// hit-flash and timed-life timers by one tick, in that order. Dead entities are left untouched
/// until reap.
fn upkeep_entity(entity: &mut Entity, catalog: &UnitCatalog, research: StanceResearch<'_>) {
    // Dead entities retain their ledger until reap; passive regeneration
    // must never resurrect them or resume their production.
    if !entity.is_alive() {
        return;
    }
    // Channeling timers
    if entity.channeling_remaining_ticks > 0 {
        entity.channeling_remaining_ticks = entity.channeling_remaining_ticks.saturating_sub(1);
        if entity.channeling_remaining_ticks == 0 {
            if let Some((ability_index, _, _)) = entity.pending_ability.take() {
                if let Ok(arch) = catalog.get(entity.unit_type_id) {
                    match arch.abilities.get(usize::from(ability_index)) {
                        Some(ability) => {
                            entity.apply_mode_transition(arch, &ability.effect);
                            // Rule M of plan `2026-12-08-zerg-burrow` D-5.
                            SimWorld::settle_stance_anchor(research, catalog, entity, arch);
                        }
                        None => entity.leave_mode(arch),
                    }
                }
            }
        }
    }

    // Ability cooldowns
    for cd in &mut entity.ability_cooldowns {
        *cd = cd.saturating_sub(1);
    }

    // The barrier's window and cooldown (B-41).
    entity.barrier.tick();

    // The attack dash's cooldown (B-43).
    entity.attack_dash_cooldown = entity.attack_dash_cooldown.saturating_sub(1);

    // The carrier's unload period (plan `2026-12-07-transport-unload-cadence` D-3): upkeep runs
    // before tasks, so a countdown set to P on a drop at tick T reaches zero at T + P.
    entity.unload_cooldown = entity.unload_cooldown.saturating_sub(1);

    // The carrier's load period (plan `2026-12-09-nydus-network` D-3), counted the same way: a
    // boarding at T through a door of period P lets the next one board at T + P.
    entity.load_cooldown = entity.load_cooldown.saturating_sub(1);

    // Buff timers
    for buff in &mut entity.active_buffs {
        buff.remaining_ticks = buff.remaining_ticks.saturating_sub(1);
    }
    entity.active_buffs.retain(|b| b.remaining_ticks > 0);

    // Passive Vitals & regeneration delays: the counter rises before either delay reads it,
    // and counts on a foundation too, so a structure finished under fire still waits its delays.
    if let Ok(arch) = catalog.get(entity.unit_type_id) {
        entity.ticks_since_last_damage = entity.ticks_since_last_damage.saturating_add(1);
        // A foundation gains life only from the work done on it (plan
        // `2026-11-23-regeneration` D-1); energy has no delay (no `EnergyRegenDelay` in 5.0.14).
        // A status may change the energy rate (plan `2026-12-08-control-spells` D-6).
        if entity.is_completed {
            if entity.ticks_since_last_damage >= arch.hp_regen_delay_ticks {
                // A stance may regenerate at its own rate (plan `2026-12-08-zerg-burrow` D-3).
                entity.hp = (entity.hp + entity.hp_regen_per_tick(arch)).min(entity.max_hp);
            }
            let energy_regen = entity
                .status_modifiers()
                .energy_regen(arch.energy_regen_per_tick);
            entity.energy = (entity.energy + energy_regen).min(arch.max_energy);
        }

        // Continuous energy drain for active stance/mode
        if let Some(ref mode_name) = entity.active_mode {
            if let Some(mode) = arch.get_mode(mode_name) {
                if mode.energy_cost_per_second > SimScalar::ZERO {
                    let drain_per_tick = mode.energy_cost_per_second
                        / SimScalar::from_i32(i32::from(sim_types::TICKS_PER_SECOND));
                    if entity.energy < drain_per_tick {
                        entity.energy = SimScalar::ZERO;
                        entity.leave_mode(arch);
                    } else {
                        entity.energy -= drain_per_tick;
                    }
                }
            }
        }

        let regenerates = shields_regenerate(arch, entity.ticks_since_last_damage);
        if regenerates && entity.is_completed {
            entity.shields = (entity.shields + arch.shield_regen_per_tick).min(arch.max_shields);
        }

        // The strike magazine's arming and build (plan `2026-11-28-broodlings` D-3).
        if let (Some(spec), Some(magazine)) = (
            arch.capabilities.strike_magazine,
            entity.strike_magazine.as_mut(),
        ) {
            magazine.tick(spec);
        }
    }

    // Hit flash timers
    entity.shield_hit_flash_ticks = entity.shield_hit_flash_ticks.saturating_sub(1);
    entity.hull_hit_flash_ticks = entity.hull_hit_flash_ticks.saturating_sub(1);

    // The clock runs out last, after regeneration (plan `2026-11-28-broodlings` D-5).
    if let Some(left) = entity.timed_life.as_mut() {
        *left = left.saturating_sub(1);
        if *left == 0 {
            entity.hp = SimScalar::ZERO;
            entity.shields = SimScalar::ZERO;
        }
    }
}
