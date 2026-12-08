//! Active abilities: admission, payment and effect of a cast.
//!
//! # Responsibility
//! Owns ability casting (admission, payment and effect) and the world-level overclock used by
//! the stim order. An `Effect` ability starts a walk of its effect tree, which the effect
//! engine (`crate::effects`) evaluates and steps in phase 2.
//!
//! # How it fits
//! Casts run in phase 1 (`process_commands`) and when a queued cast reaches the front of an
//! order queue during movement.
//!
//! # Invariants
//! - Every fallible check of a cast runs before any write: a refused or failed cast leaves
//!   energy, cooldowns and the entity untouched.

use crate::catalog::UnitArchetype;
use crate::economy::Footprint;
use crate::entity::{Entity, PreparedOverclock};
use crate::movement::{DisplacementAdmissionError, MovementInvariant, MovementMathError};
use crate::production::construction::Knowledge;
use crate::SimWorld;
use rand::Rng;
use sim_types::{
    AbilityEffectSpec, AbilitySource, EntityId, ModeDirection, SimScalar, SimVec2, UnitModeSpec,
    UnitTypeId,
};

/// Everything an admitted cast will write, computed without mutation.
struct PreparedCast {
    /// Index of the cast ability in the caster's archetype.
    ability_index: u8,
    /// The caster's energy after paying the cost.
    energy: SimScalar,
    /// Cooldown, in 25 Hz ticks, the ability enters.
    cooldown_ticks: u16,
    /// The prepared buff of an overclock effect; `None` for every other effect.
    overclock: Option<PreparedOverclock>,
    /// The effect to apply.
    effect: AbilityEffectSpec,
    /// Ticks the caster stays locked after the cast (`cast_backswing_ticks`, plan D-7.4).
    backswing_ticks: u16,
    /// The effect tree's origin, placed at admission (plan D-6); the caster's position for
    /// every other ability.
    origin: SimVec2,
    /// Whether the cast spends one of the ability's limited uses (`AbilityUsage::charges`).
    spends_use: bool,
    /// The structure and site a `PlaceStructure` effect lays (plan `2026-12-02-creep` D-10);
    /// `None` for every other effect.
    site: Option<(UnitTypeId, Footprint)>,
    /// The admitted direction of a mode switch (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1); `None` for every other cast.
    switch: Option<ModeDirection>,
}

/// What an ability effect's own admission prepared for the commit.
#[derive(Default)]
struct PreparedEffect {
    /// The prepared buff of an overclock effect.
    overclock: Option<PreparedOverclock>,
    /// The structure and site of a `PlaceStructure` effect.
    site: Option<(UnitTypeId, Footprint)>,
}

/// The verdict of an ability effect's own admission checks.
enum EffectAdmission {
    /// The cast is refused without payment.
    Refused,
    /// The cast may proceed with what the effect prepared.
    Admitted(PreparedEffect),
}

/// Who casts an ability: its player, through a command, or the unit itself (an automatic
/// ability, plan `2026-12-02-creep` D-10). Only the unit itself casts an automatic ability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Caster {
    /// The unit's player.
    Player,
    /// The unit itself.
    Itself,
}

/// The channel, in ticks, of entering `spec` (or of leaving it when `leaving`): the direction's
/// fixed time plus a random extra drawn uniformly from `0..=max` ticks with `rng`, which must be
/// the world's seeded generator, and rounded half up to whole ticks.
///
/// `StarCraft` II's morphs add a random delay "just before the morph starts" (`SC2Mapster`
/// `CAbilMorph` reference, `InfoArray` `RandomDelayMax`; Siege Mode and Unsiege 0.5 Normal s,
/// `liberty` AbilData:1308, :1334), and each direction has its own sections (plan
/// `2026-11-05-sc2-deviation-fixes` WP11, B-4). A maximum of 0 draws nothing, so a mode
/// without an extra leaves the generator untouched. Saturates at `u16::MAX` ticks.
fn mode_channel_ticks(spec: &UnitModeSpec, leaving: bool, rng: &mut impl Rng) -> u16 {
    let (base, max) = if leaving {
        (spec.leave_cast_ticks, spec.leave_random_delay_max_ticks)
    } else {
        (spec.cast_ticks, spec.cast_random_delay_max_ticks)
    };
    if max <= SimScalar::ZERO {
        return base;
    }
    let extra = SimScalar::from_raw(rng.gen_range::<i64, _>(0..=max.raw()));
    // Q32.32: adding one half and shifting down by 32 rounds half up to whole ticks.
    let whole = extra.saturating_add(SimScalar::HALF).raw() >> 32;
    u16::try_from(i64::from(base).saturating_add(whole)).unwrap_or(u16::MAX)
}

/// Commits an admitted switch of `entity` (of archetype `arch`) into `mode_name`, or out of it
/// when `leaving`: a zoned mode's point is set when the entering channel starts and cleared when
/// the leaving one starts (plan `2026-12-08-liberator-defender-viking-landing` D-3, 5.0.14 L3 and
/// L13), then the channel starts ([`start_switch_channel`]). Admission passed only for a
/// direction the stance does not satisfy, so the order's direction and the toggle at the
/// channel's end agree (D-1).
fn commit_switch(
    entity: &mut Entity,
    arch: &UnitArchetype,
    mode_name: &str,
    (ability_index, leaving): (u8, bool),
    rng: &mut impl Rng,
    targets: (Option<SimVec2>, Option<EntityId>),
) {
    let Some(spec) = arch.get_mode(mode_name) else {
        return;
    };
    debug_assert_eq!(
        leaving,
        entity.active_mode.as_deref() == Some(mode_name),
        "invariant: an admitted switch leaves exactly the active mode"
    );
    entity.mode_zone = if leaving {
        None
    } else {
        spec.zone.as_ref().and(targets.0)
    };
    start_switch_channel(entity, arch, spec, (ability_index, leaving), rng, targets);
}

/// Starts `entity`'s channel of the switch at `ability_index` (of archetype `arch`) into mode
/// `spec`, or out of it when `leaving`, drawing its random extra from `rng`, the world's seeded
/// generator; a channel of 0 ticks changes the stance at once. The unit halts and forgets its
/// route. `targets` ride in `pending_ability` as the switch's.
fn start_switch_channel(
    entity: &mut Entity,
    arch: &UnitArchetype,
    spec: &UnitModeSpec,
    (ability_index, leaving): (u8, bool),
    rng: &mut impl Rng,
    (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
) {
    let channel_ticks = mode_channel_ticks(spec, leaving, rng);
    if channel_ticks > 0 {
        entity.begin_mode_channel(channel_ticks, ability_index, target_pos, target_entity);
    } else if let Some(ability) = arch.abilities.get(usize::from(ability_index)) {
        entity.apply_mode_transition(arch, &ability.effect);
    }
    entity.velocity = SimVec2::ZERO;
    entity.current_funnel_waypoints.clear();
}

/// Whether a cast of the ability at `ability_index` of `arch` by `entity` with the mode switch
/// direction `switch` passes the directional rule (plan
/// `2026-12-08-liberator-defender-viking-landing` D-1): a `SwitchMode` effect is cast only with a
/// direction, in one the unit's stance does not already satisfy and with the point its zone
/// needs; any other ability only without one.
fn switch_admitted(
    entity: &Entity,
    arch: &UnitArchetype,
    ability_index: u8,
    switch: Option<ModeDirection>,
    target_pos: Option<SimVec2>,
) -> bool {
    let mode_switch = arch
        .abilities
        .get(usize::from(ability_index))
        .is_some_and(|ability| matches!(ability.effect, AbilityEffectSpec::SwitchMode { .. }));
    match switch {
        None => !mode_switch,
        Some(direction) => {
            super::mode_switch::switch_rejection(entity, arch, ability_index, direction, target_pos)
                .is_none()
        }
    }
}

/// Toggles `entity`'s cloak; a burrowing cloak also anchors it while hidden and stops it.
fn toggle_cloak(entity: &mut Entity, is_burrow: bool) {
    entity.is_cloaked = !entity.is_cloaked;
    if is_burrow {
        entity.is_immobile = entity.is_cloaked;
        entity.unpushable = entity.is_cloaked;
        if entity.is_cloaked {
            entity.velocity = SimVec2::ZERO;
            entity.current_funnel_waypoints.clear();
        }
    }
}

impl SimWorld {
    /// Executes an ability, surfacing malformed numeric state through tick diagnostics.
    /// Ordinary eligibility/placement rejection returns false without payment.
    pub fn execute_ability(
        &mut self,
        entity_id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> bool {
        if let Err(source) = self.validate_transport_links() {
            self.report_transport_invariant(source);
            return false;
        }
        self.execute_ability_prevalidated(entity_id, ability_index, target_pos, target_entity)
    }

    // Tick/standalone wrapper proved relations; effect admission cannot alter links.
    pub(super) fn execute_ability_prevalidated(
        &mut self,
        entity_id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> bool {
        match self.try_execute_ability_prevalidated(
            entity_id,
            ability_index,
            target_pos,
            target_entity,
        ) {
            Ok(applied) => applied,
            Err(source) => {
                self.report_movement_invariant(source);
                false
            }
        }
    }

    pub(super) fn apply_world_overclock(
        &mut self,
        id: EntityId,
        spec: sim_types::OverclockSpec,
    ) -> Result<bool, MovementInvariant> {
        let actor = self
            .entities
            .get(&id)
            .ok_or(MovementInvariant::InvalidState {
                entity: id,
                reason: "Overclock actor disappeared",
            })?;
        if actor.is_hidden() {
            return Ok(false);
        }
        let prepared = actor
            .prepare_overclock(spec)
            .map_err(|source| MovementInvariant::Admission { entity: id, source })?;
        let Some(prepared) = prepared else {
            return Ok(false);
        };
        let arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(id))?;
        // With the creep factor at its largest (plan `2026-12-02-creep` D-7).
        self.effective_max_speed(arch, actor.owner)
            .and_then(|speed| {
                speed
                    .checked_mul(prepared.multiplier)
                    .and_then(|speed| speed.checked_mul(arch.creep_speed_multiplier))
                    .ok_or(MovementMathError::Unrepresentable)
            })
            .map_err(|source| MovementInvariant::Arithmetic {
                entity: id,
                operation: "Overclock effective speed",
                source,
            })?;
        if let Some(actor) = self.entities.get_mut(&id) {
            actor.commit_overclock(prepared);
        }
        Ok(true)
    }

    /// Executes an active ability or spell for an entity.
    ///
    /// Validates energy cost, cooldowns, range, terrain pathability, and channeling.
    /// Returns `true` if cast successfully; `false` otherwise.
    pub(crate) fn try_execute_ability_prevalidated(
        &mut self,
        entity_id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> Result<bool, MovementInvariant> {
        self.try_cast_as(
            Caster::Player,
            entity_id,
            ability_index,
            (target_pos, target_entity),
            None,
        )
    }

    /// Admits and commits a cast by `caster`; `Ok(false)` for an ordinary refusal. `switch` is
    /// the direction of a mode switch, `None` for every other cast: a `SwitchMode` effect is
    /// cast only with a direction, and a direction only names one (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1).
    pub(crate) fn try_cast_as(
        &mut self,
        caster: Caster,
        entity_id: EntityId,
        ability_index: u8,
        (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
        switch: Option<ModeDirection>,
    ) -> Result<bool, MovementInvariant> {
        let Some(cast) = self.admit_cast(
            caster,
            entity_id,
            ability_index,
            (target_pos, target_entity),
            switch,
        )?
        else {
            return Ok(false);
        };
        self.commit_cast(entity_id, cast, target_pos, target_entity)
    }

    /// Whether a cast of the ability at `ability_index` by `entity_id`, aimed at `target_pos` in
    /// world units, would be admitted now: the simulation's own admission, run without mutation
    /// and without drawing from the generator.
    ///
    /// `false` for every ordinary refusal (dead, uncompleted, hidden, channelling, stunned or
    /// locked after a cast, unknown or locked ability, cooldown, energy, range, target or
    /// placement) and also
    /// for malformed authored data,
    /// which a real cast reports as a tick diagnostic. A mode switch (a `SwitchMode` effect) is
    /// never admitted here: a mode switch is asked through [`Self::would_admit_switch`] (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1).
    #[must_use]
    pub fn would_admit_cast(
        &self,
        entity_id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> bool {
        matches!(
            self.admit_cast(
                Caster::Player,
                entity_id,
                ability_index,
                (target_pos, target_entity),
                None,
            ),
            Ok(Some(_))
        )
    }

    /// Whether a player's switch of the mode of the `ToggleMode` ability at `ability_index` in
    /// `direction`, with the zone point `target` (world units) of a zoned mode, would be cast
    /// now: the simulation's own admission, run without mutation and without drawing from the
    /// generator. On top of [`Self::would_admit_cast`]'s checks, the unit's stance must be the
    /// default one for [`ModeDirection::Enter`] and the named mode for [`ModeDirection::Leave`]
    /// (plan `2026-12-08-liberator-defender-viking-landing` D-1).
    #[must_use]
    pub fn would_admit_switch(
        &self,
        entity_id: EntityId,
        ability_index: u8,
        direction: ModeDirection,
        target: Option<SimVec2>,
    ) -> bool {
        matches!(
            self.admit_cast(
                Caster::Player,
                entity_id,
                ability_index,
                (target, None),
                Some(direction),
            ),
            Ok(Some(_))
        )
    }

    /// Runs every check of a cast, in order, without mutation.
    ///
    /// Returns `Ok(None)` for an ordinary refusal (dead, uncompleted, hidden, channeling, unknown
    /// or locked ability, an automatic ability cast by a player, cooldown, spent charges, the
    /// wrong mode, energy, range or placement; a mode switch (a `SwitchMode` effect) without a
    /// `switch` direction, a direction for any other ability, or a direction the unit's stance already
    /// satisfies) and an error for malformed authored data.
    fn admit_cast(
        &self,
        caster: Caster,
        entity_id: EntityId,
        ability_index: u8,
        (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
        switch: Option<ModeDirection>,
    ) -> Result<Option<PreparedCast>, MovementInvariant> {
        let entity = match self.entities.get(&entity_id) {
            Some(e) if e.is_alive() => e,
            _ => return Ok(None),
        };

        // An uncompleted entity casts nothing, so a foundation's energy is never spent (plan
        // `2026-11-23-regeneration` D-1 invariant 3).
        if !entity.is_completed
            || entity.is_hidden()
            || entity.channeling_remaining_ticks > 0
            || entity.is_action_locked()
            || entity.is_morphing()
            || self.power.is_unpowered(entity_id)
        {
            return Ok(None);
        }

        let arch = self
            .catalog
            .get(entity.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(entity_id))?;

        let Some(ability) = arch.abilities.get(ability_index as usize) else {
            return Ok(None);
        };
        if !self.is_ability_unlocked(arch, entity.owner, &ability.name)
            || ability.usage.automatic != (caster == Caster::Itself)
            || !entity.ability_ready(arch, ability_index)
        {
            return Ok(None);
        }
        if !switch_admitted(entity, arch, ability_index, switch, target_pos) {
            return Ok(None);
        }

        let admission = |source| MovementInvariant::Admission {
            entity: entity_id,
            source,
        };
        if ability.energy_cost < SimScalar::ZERO {
            return Err(admission(crate::entity::EntityAdmissionError::NegativeCost));
        }
        if ability.cast_range < SimScalar::ZERO {
            return Err(MovementInvariant::Arithmetic {
                entity: entity_id,
                operation: "ability range",
                source: MovementMathError::InvalidDistance,
            });
        }
        if entity.energy < ability.energy_cost {
            return Ok(None);
        }

        let mut origin = entity.position;
        if ability.effect.is_targeted_cast() {
            // The cast pipeline of plan `2026-11-10-spellcaster-mechanics` D-7: the target
            // suits the ability and is seen, it stands in range of the caster's edge, and the
            // origin finds a place (D-6).
            let targets = (target_pos, target_entity);
            if !self.cast_target_admitted(entity, ability, ability_index, targets)
                || self.cast_in_range(entity, ability, targets) != Some(true)
            {
                return Ok(None);
            }
            match self.place_cast_origin(entity, ability, target_entity) {
                Some(placed) => origin = placed,
                None => return Ok(None),
            }
        } else if !self.untargeted_in_range(entity, ability, target_pos, switch.is_some()) {
            return Ok(None);
        }

        let prepared_energy = entity
            .energy
            .checked_sub(ability.energy_cost)
            .ok_or_else(|| admission(crate::entity::EntityAdmissionError::PaymentOverflow))?;
        // Validate every fallible payment/rate/placement before any commit.
        let EffectAdmission::Admitted(prepared) =
            self.admit_effect(entity_id, entity, arch, &ability.effect, target_pos)?
        else {
            return Ok(None);
        };
        Ok(Some(PreparedCast {
            ability_index,
            energy: prepared_energy,
            cooldown_ticks: ability.cooldown_ticks,
            overclock: prepared.overclock,
            effect: ability.effect.clone(),
            backswing_ticks: ability.cast_backswing_ticks,
            origin,
            spends_use: ability.usage.charges.is_some(),
            site: prepared.site,
            switch,
        }))
    }

    /// Whether an ability outside the targeted cast pipeline reaches `target_pos` (world units)
    /// from `entity`: always without a cast range or a point; a zoned mode's switch (`switch`)
    /// from the unit's edge, as a targeted point cast does (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-3); any other from its centre.
    fn untargeted_in_range(
        &self,
        entity: &Entity,
        ability: &sim_types::AbilitySpec,
        target_pos: Option<SimVec2>,
        switch: bool,
    ) -> bool {
        let Some(pos) = target_pos.filter(|_| ability.cast_range > SimScalar::ZERO) else {
            return true;
        };
        let reach = if switch {
            self.cast_reach(entity, ability, SimScalar::ZERO)
        } else {
            ability.cast_range
        };
        crate::movement::math::within_distance(entity.position, pos, i128::from(reach.raw()))
    }

    /// Checks the effect-specific conditions of a cast without mutation.
    ///
    /// Refusals are ordinary outcomes; errors report malformed authored data.
    fn admit_effect(
        &self,
        entity_id: EntityId,
        entity: &Entity,
        arch: &UnitArchetype,
        effect: &AbilityEffectSpec,
        target_pos: Option<SimVec2>,
    ) -> Result<EffectAdmission, MovementInvariant> {
        let admission = |source| MovementInvariant::Admission {
            entity: entity_id,
            source,
        };
        let mut prepared = PreparedEffect::default();
        match effect {
            AbilityEffectSpec::Overclock(spec) => {
                let Some(overclock) = entity.prepare_overclock(*spec).map_err(admission)? else {
                    return Ok(EffectAdmission::Refused);
                };
                // With the creep factor at its largest (plan `2026-12-02-creep` D-7).
                self.effective_max_speed(arch, entity.owner)
                    .and_then(|base| {
                        base.checked_mul(overclock.multiplier)
                            .and_then(|speed| speed.checked_mul(arch.creep_speed_multiplier))
                            .ok_or(MovementMathError::Unrepresentable)
                    })
                    .map_err(|source| MovementInvariant::Arithmetic {
                        entity: entity_id,
                        operation: "Overclock effective speed",
                        source,
                    })?;
                prepared.overclock = Some(overclock);
            }
            AbilityEffectSpec::SiegeModeToggle { .. }
            | AbilityEffectSpec::CloakToggle { .. }
            | AbilityEffectSpec::SwitchMode { .. } => {}
            AbilityEffectSpec::BlinkTeleport { max_range, .. } => {
                // A status may forbid Blink (plan `2026-11-10-spellcaster-mechanics` §6.3).
                let Some(dest) = target_pos.filter(|_| !entity.status_modifiers().suppress_blink)
                else {
                    return Ok(EffectAdmission::Refused);
                };
                if *max_range < SimScalar::ZERO {
                    return Err(MovementInvariant::Arithmetic {
                        entity: entity_id,
                        operation: "Blink range",
                        source: MovementMathError::InvalidDistance,
                    });
                }
                if !crate::movement::math::within_distance(
                    entity.position,
                    dest,
                    i128::from(max_range.raw()),
                ) {
                    return Ok(EffectAdmission::Refused);
                }
                if let Err(error) =
                    self.validate_displacement_destination_prevalidated(entity_id, dest)
                {
                    if let DisplacementAdmissionError::Invariant(source) = error {
                        return Err(source);
                    }
                    return Ok(EffectAdmission::Refused);
                }
            }
            // The target, range and origin were admitted by `admit_cast` (`casts.rs`); the root
            // must exist in the loaded spell catalog.
            AbilityEffectSpec::Effect(key) => {
                if self.catalog.spells().effect_id(key).is_none() {
                    return Ok(EffectAdmission::Refused);
                }
            }
            // The cast itself judges the site with the truth, and a unit on it refuses it (plan
            // `2026-12-02-creep` D-10).
            AbilityEffectSpec::PlaceStructure(spec) => {
                let structure =
                    self.placed_structure(spec)
                        .ok_or(MovementInvariant::InvalidState {
                            entity: entity_id,
                            reason: "PlaceStructure names no structure placed by an ability",
                        })?;
                let Some(point) = target_pos else {
                    return Ok(EffectAdmission::Refused);
                };
                match self.check_placed_site(entity.owner, structure, spec, point, Knowledge::Full)
                {
                    Ok(site) => prepared.site = Some((structure.unit_type_id, site)),
                    Err(crate::production::construction::BuildRejection::Invariant(source)) => {
                        return Err(MovementInvariant::Production {
                            entity: entity_id,
                            source,
                        });
                    }
                    Err(_) => return Ok(EffectAdmission::Refused),
                }
            }
        }
        Ok(EffectAdmission::Admitted(prepared))
    }

    /// Commits an admitted cast: payment, cooldown and a spent use, then the effect.
    ///
    /// Returns `Ok(false)`, with nothing written, only if the caster or its archetype vanished
    /// since admission, which cannot happen while admission and commit run back to back. A
    /// `PlaceStructure` effect whose admitted site cannot take its foundation reports the
    /// production invariant that failed; the cast is then paid for and lays nothing.
    fn commit_cast(
        &mut self,
        entity_id: EntityId,
        cast: PreparedCast,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> Result<bool, MovementInvariant> {
        // All placement/ability preparation precedes even cooldown bookkeeping.
        let Some(entity) = self.entities.get_mut(&entity_id) else {
            return Ok(false);
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return Ok(false);
        };
        let PreparedCast {
            ability_index,
            energy,
            cooldown_ticks,
            overclock,
            effect,
            backswing_ticks,
            origin,
            spends_use,
            site,
            switch,
        } = cast;
        let owner = entity.owner;
        entity.cast_lock_ticks = backswing_ticks;
        if let Some(prepared) = overclock {
            entity.commit_overclock(prepared);
        }
        entity.energy = energy;
        if let Some(cooldown) = entity.ability_cooldowns.get_mut(usize::from(ability_index)) {
            *cooldown = cooldown_ticks;
        }
        if spends_use {
            if let Some(used) = entity.ability_uses.get_mut(usize::from(ability_index)) {
                *used = used.saturating_add(1);
            }
        }

        match effect {
            AbilityEffectSpec::Overclock(_)
            | AbilityEffectSpec::Effect(_)
            | AbilityEffectSpec::PlaceStructure(_) => {
                // The prepared buff committed atomically with resources above; an effect's
                // walk starts below, once the caster is no longer borrowed.
            }
            AbilityEffectSpec::SiegeModeToggle { cast_ticks, .. } => {
                if cast_ticks > 0 {
                    entity.begin_mode_channel(cast_ticks, ability_index, target_pos, target_entity);
                } else {
                    entity.apply_mode_transition(arch, &effect);
                }
                entity.velocity = SimVec2::ZERO;
                entity.current_funnel_waypoints.clear();
            }
            AbilityEffectSpec::SwitchMode { ref mode_name } => {
                let leaving = switch == Some(ModeDirection::Leave);
                commit_switch(
                    entity,
                    arch,
                    mode_name,
                    (ability_index, leaving),
                    &mut self.rng,
                    (target_pos, target_entity),
                );
            }
            AbilityEffectSpec::BlinkTeleport { .. } => {
                if let Some(dest) = target_pos {
                    entity.teleport_to(dest);
                }
            }
            AbilityEffectSpec::CloakToggle { is_burrow, .. } => toggle_cloak(entity, is_burrow),
        }

        if let AbilityEffectSpec::Effect(key) = &effect {
            self.start_cast_walk(
                entity_id,
                ability_index,
                key,
                origin,
                (target_pos, target_entity),
            );
        }
        if let Some((structure, site)) = site {
            // The foundation raises itself from the next production phase on (plan
            // `2026-12-02-creep` D-10).
            self.place_foundation(structure, owner, site)
                .map_err(|rejection| match rejection {
                    crate::production::construction::BuildRejection::Invariant(source) => {
                        MovementInvariant::Production {
                            entity: entity_id,
                            source,
                        }
                    }
                    _ => MovementInvariant::InvalidState {
                        entity: entity_id,
                        reason: "an admitted structure site refused its foundation",
                    },
                })?;
        }
        Ok(true)
    }

    /// Ends the zone of unit `id` (plan `2026-12-08-liberator-defender-viking-landing` D-3): its
    /// point is cleared and, if it is in its zoned mode, it starts leaving it now, its orders
    /// replaced as by a switch (5.0.14 orders the morph back, L6). Called by
    /// `hold_mode_zones` for a zone that no longer holds.
    pub(super) fn break_mode_zone(&mut self, id: EntityId) {
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        entity.mode_zone = None;
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return;
        };
        if entity.channeling_remaining_ticks > 0 || !entity.is_alive() || entity.is_hidden() {
            return;
        }
        let Some(mode_name) = entity.active_mode.as_deref() else {
            return;
        };
        let switch = arch.abilities.iter().position(|ability| {
            matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name: name } if name == mode_name)
        });
        let (Some(index), Some(spec)) = (
            switch.and_then(|index| u8::try_from(index).ok()),
            arch.get_mode(mode_name),
        ) else {
            return;
        };
        start_switch_channel(
            entity,
            arch,
            spec,
            (index, true),
            &mut self.rng,
            (None, None),
        );
        entity.replace_orders_after_mode_switch();
    }

    /// Starts the walk of an `Effect` ability's root for a committed cast: the target unit if
    /// one was given, else the target point; `origin` is the point admission placed (plan
    /// `2026-11-10-spellcaster-mechanics` D-6) and the source point the caster's position.
    fn start_cast_walk(
        &mut self,
        caster: EntityId,
        ability_index: u8,
        key: &str,
        origin: SimVec2,
        (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
    ) {
        let target = match (target_entity, target_pos) {
            (Some(unit), _) => sim_types::EffectTarget::Unit(unit),
            (None, Some(point)) => sim_types::EffectTarget::Point(point),
            (None, None) => return,
        };
        let (Some(root), Some(entity)) = (
            self.catalog.spells().effect_id(key),
            self.entities.get(&caster),
        ) else {
            return;
        };
        let context = sim_types::EffectContext {
            owner: entity.owner,
            caster: Some(caster),
            ability: AbilitySource {
                unit_type: entity.unit_type_id,
                ability: ability_index,
            },
            origin,
            source_point: entity.position,
            target,
        };
        self.run_effect_walk(root, context);
    }
}
