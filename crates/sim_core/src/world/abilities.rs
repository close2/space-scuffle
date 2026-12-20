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

use crate::catalog::{UnitArchetype, UnitCatalog};
use crate::economy::Footprint;
use crate::entity::{Entity, PreparedOverclock};
use crate::movement::{DisplacementAdmissionError, MovementInvariant, MovementMathError};
use crate::production::construction::Knowledge;
use crate::upgrades::ModeTimingUnlock;
use crate::world::mode_zone::ZoneMarks;
use crate::world::stance_motion::StanceResearch;
use crate::SimWorld;
use rand::Rng;
use sim_map::SimMap;
use sim_types::{
    AbilityEffectSpec, AbilitySource, EntityId, LandingSpec, ModeDirection, SimScalar, SimVec2,
    UnitModeSpec, UnitTypeId,
};
use std::collections::BTreeSet;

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
    /// Where a `BlinkTeleport` effect lands its caster (D-31-3); `None` for every other effect.
    destination: Option<SimVec2>,
    /// Whether the cast is a transient mode switch (`AbilitySpec::transient`, D-31-2): the unit
    /// is not stopped.
    transient: bool,
    /// Whether the effect tree runs on the caster itself (an `InstantSelf` effect ability, plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5), whatever targets the command named.
    self_target: bool,
    /// The admitted direction of a mode switch (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1); `None` for every other cast.
    switch: Option<ModeDirection>,
    /// The site an entering switch of a mode with a landing lands on (D-6), kept as the
    /// channel's pending point; `None` for every other cast.
    landing: Option<SimVec2>,
    /// The spell channel the ability holds (`AbilitySpec::channel`; plan
    /// `2026-12-08-control-spells` D-0).
    channel: Option<sim_types::ChannelSpec>,
}

/// What an ability effect's own admission prepared for the commit.
#[derive(Default)]
struct PreparedEffect {
    /// The prepared buff of an overclock effect.
    overclock: Option<PreparedOverclock>,
    /// The structure and site of a `PlaceStructure` effect.
    site: Option<(UnitTypeId, Footprint)>,
    /// Where a `BlinkTeleport` effect lands its caster, world units.
    destination: Option<SimVec2>,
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

/// One direction of a mode channel, in ticks: the fixed time, the greatest random extra the
/// mode authors, and the greatest random extra after research.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChannelTiming {
    /// The fixed time, ticks.
    base: u16,
    /// The authored greatest random extra (`UnitModeSpec`), ticks: the range drawn from.
    authored_max: SimScalar,
    /// The greatest random extra after research, ticks: the range the draw is scaled to.
    max: SimScalar,
}

/// The timing of entering `spec` (or of leaving it when `leaving`) for an owner who has
/// completed `completed`: the mode's authored values plus the deltas of every re-timing in
/// `unlocks` (the archetype's
/// [`UpgradeCatalog::mode_timings`](crate::upgrades::UpgradeCatalog::mode_timings)) that names
/// this mode and whose upgrade is completed (plan `2026-11-05-sc2-deviation-fixes` Amendment 31,
/// D-31-1). Catalog validation keeps both non-negative with every re-timing applied; the clamps
/// only keep a malformed catalog representable.
fn mode_channel_timing(
    spec: &UnitModeSpec,
    leaving: bool,
    unlocks: &[ModeTimingUnlock],
    completed: &BTreeSet<String>,
) -> ChannelTiming {
    let (base, authored_max) = if leaving {
        (spec.leave_cast_ticks, spec.leave_random_delay_max_ticks)
    } else {
        (spec.cast_ticks, spec.cast_random_delay_max_ticks)
    };
    let applied = unlocks
        .iter()
        .filter(|unlock| unlock.mode_name == spec.mode_name)
        .filter(|unlock| completed.contains(&unlock.upgrade_slug));
    let (ticks, max) = applied.fold((i64::from(base), authored_max), |(ticks, max), unlock| {
        let (ticks_delta, max_delta) = if leaving {
            (
                unlock.leave_cast_ticks_delta,
                unlock.leave_random_delay_max_delta,
            )
        } else {
            (unlock.cast_ticks_delta, unlock.cast_random_delay_max_delta)
        };
        (
            ticks.saturating_add(i64::from(ticks_delta)),
            max.saturating_add(max_delta),
        )
    });
    ChannelTiming {
        base: u16::try_from(ticks.max(0)).unwrap_or(u16::MAX),
        authored_max,
        max: max.max(SimScalar::ZERO),
    }
}

/// The fixed time, ticks, of entering `spec` (or of leaving it when `leaving`) for an owner who has
/// completed `completed`: the fixed part of [`mode_channel_timing`], the length the channel is
/// drawn from before its random extra (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-3).
pub(crate) fn researched_channel_ticks(
    spec: &UnitModeSpec,
    leaving: bool,
    unlocks: &[ModeTimingUnlock],
    completed: &BTreeSet<String>,
) -> u16 {
    mode_channel_timing(spec, leaving, unlocks, completed).base
}

/// The `Collide` tick of entering `spec` (or of leaving it when `leaving`) for an owner who has
/// completed `completed`: the authored tick ([`UnitModeSpec::collide_ticks_for`]) plus the
/// collide delta of that direction of every re-timing in `unlocks` that names this mode and whose
/// upgrade is completed (5.0.14's Smart Servos on `FighterMode`'s `Collide` section; plan
/// `2026-12-14-morph-sections` D-2). Ticks of the channel after its random extra; catalog
/// validation keeps it at least 0 and below the researched channel. `None` when the direction
/// authors no tick.
pub(crate) fn researched_collide_ticks(
    spec: &UnitModeSpec,
    leaving: bool,
    unlocks: &[ModeTimingUnlock],
    completed: &BTreeSet<String>,
) -> Option<u16> {
    let authored = spec.collide_ticks_for(leaving)?;
    let ticks = unlocks
        .iter()
        .filter(|unlock| unlock.mode_name == spec.mode_name)
        .filter(|unlock| completed.contains(&unlock.upgrade_slug))
        .fold(i64::from(authored), |ticks, unlock| {
            let delta = if leaving {
                unlock.leave_collide_ticks_delta
            } else {
                unlock.collide_ticks_delta
            };
            ticks.saturating_add(i64::from(delta))
        });
    Some(u16::try_from(ticks.max(0)).unwrap_or(u16::MAX))
}

/// The landing of `spec` for an owner who has completed `completed`: its authored glide window
/// plus the glide deltas of every re-timing in `unlocks` that names this mode and whose upgrade
/// is completed (5.0.14's Smart Servos on the Viking's `AssaultMode` `Mover` section; plan
/// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-2). Ticks of the entering channel; catalog
/// validation keeps the window inside the researched channel. `None` for a mode without a
/// landing.
pub(crate) fn researched_landing(
    spec: &UnitModeSpec,
    unlocks: &[ModeTimingUnlock],
    completed: &BTreeSet<String>,
) -> Option<LandingSpec> {
    let authored = spec.landing?;
    Some(
        unlocks
            .iter()
            .filter(|unlock| unlock.mode_name == spec.mode_name)
            .filter(|unlock| completed.contains(&unlock.upgrade_slug))
            .fold(authored, |landing, unlock| LandingSpec {
                glide_from_ticks: landing
                    .glide_from_ticks
                    .saturating_add(unlock.glide_from_ticks_delta),
                glide_until_ticks: landing
                    .glide_until_ticks
                    .saturating_add(unlock.glide_until_ticks_delta),
                ..landing
            }),
    )
}

/// The channel, in ticks, of a mode switch of `timing` ([`mode_channel_timing`]): the fixed time
/// plus a random extra uniform over `0..=timing.max` ticks, drawn with `rng`, which must be the
/// world's seeded generator, and rounded half up to whole ticks.
///
/// `StarCraft` II's morphs add a random delay "just before the morph starts" (`SC2Mapster`
/// `CAbilMorph` reference, `InfoArray` `RandomDelayMax`; Siege Mode and Unsiege 0.5 Normal s,
/// `liberty` AbilData:1308, :1334), and each direction has its own sections (plan
/// `2026-11-05-sc2-deviation-fixes` WP11, B-4). The number is drawn over the authored range
/// `0..=timing.authored_max` and scaled to `timing.max`, so a research that changes the maximum
/// leaves the generator's stream exactly as it was: `gen_range` rejects a range-dependent number
/// of words, so drawing over the adjusted range would not (Amendment 31, P-3). Without research
/// the scale is 1 and the extra is the draw itself. A mode without an authored extra draws over
/// the researched range, and with neither draws nothing. Saturates at `u16::MAX` ticks.
fn mode_channel_ticks(timing: ChannelTiming, rng: &mut impl Rng) -> u16 {
    let ChannelTiming {
        base,
        authored_max,
        max,
    } = timing;
    let range = if authored_max > SimScalar::ZERO {
        authored_max
    } else {
        max
    };
    if range <= SimScalar::ZERO {
        return base;
    }
    let drawn = rng.gen_range::<i64, _>(0..=range.raw());
    // The scale `max ÷ range` in exact integer arithmetic; both are positive raws, and the
    // quotient lies in 0..=max.
    let scaled = i128::from(drawn) * i128::from(max.raw()) / i128::from(range.raw());
    let extra = SimScalar::from_raw(i64::try_from(scaled).unwrap_or(i64::MAX));
    // Q32.32: adding one half and shifting down by 32 rounds half up to whole ticks.
    let whole = extra.saturating_add(SimScalar::HALF).raw() >> 32;
    u16::try_from(i64::from(base).saturating_add(whole)).unwrap_or(u16::MAX)
}

/// Starts the cooldown of `entity`'s ability at `ability_index` at `cooldown_ticks` and, when it
/// `spends_use`, counts one more use of it: the bookkeeping of a committed cast.
fn spend_ability(entity: &mut Entity, ability_index: u8, cooldown_ticks: u16, spends_use: bool) {
    if let Some(cooldown) = entity.ability_cooldowns.get_mut(usize::from(ability_index)) {
        *cooldown = cooldown_ticks;
    }
    if spends_use {
        if let Some(used) = entity.ability_uses.get_mut(usize::from(ability_index)) {
            *used = used.saturating_add(1);
        }
    }
}

/// Starts `entity`'s switch of the `SwitchMode` `effect` of its archetype `arch`: a channel of
/// `channel_ticks` that resolves the ability `pending` names (index and targets), or the
/// transition at once when the channel is 0 ticks. The unit stops: a morph is not transient;
/// unless the channel `glides` into its mode (plan `2026-12-12-sc2-mechanic-gaps` D-6, 5.0.14
/// `WaitUntilStopped 0`), when it keeps its velocity and the movement phase coasts it to rest.
fn start_mode_switch(
    entity: &mut Entity,
    arch: &UnitArchetype,
    (effect, glides): (&AbilityEffectSpec, bool),
    channel_ticks: u16,
    (ability_index, target_pos, target_entity): (u8, Option<SimVec2>, Option<EntityId>),
) {
    if channel_ticks > 0 {
        entity.begin_mode_channel(channel_ticks, ability_index, target_pos, target_entity);
    } else {
        entity.apply_mode_transition(arch, effect);
    }
    if !(glides && channel_ticks > 0) {
        entity.velocity = SimVec2::ZERO;
    }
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

/// An admitted switch as [`commit_switch`] carries it out.
#[derive(Debug, Clone, Copy)]
struct Switched {
    /// Index of the switch in the archetype's abilities.
    ability_index: u8,
    /// Whether it leaves the mode (the order's direction, plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1).
    leaving: bool,
    /// Whether the switch is transient (plan `2026-11-05-sc2-deviation-fixes` Amendment 31,
    /// D-31-2).
    transient: bool,
}

/// Commits an admitted switch of `entity` (of archetype `arch`) of the `SwitchMode` `effect`
/// naming `mode_name`. Admission passed only for a direction the stance does not satisfy, so the
/// order's direction and the toggle at the channel's end agree (D-1). A zoned mode's point is set
/// when the entering channel starts and cleared when the leaving one starts (D-3, 5.0.14 L3 and
/// L13). The channel is the mode's, re-timed by the owner's `completed` researches of `timings`
/// and drawn from `rng`, the world's generator; a transient switch has none and keeps the unit's
/// orders, velocity and target (D-31-2). A switch that settles at once is re-anchored by rule M
/// with `research` and `catalog` (plan `2026-12-08-zerg-burrow` D-5).
fn commit_switch(
    entity: &mut Entity,
    arch: &UnitArchetype,
    (effect, mode_name): (&AbilityEffectSpec, &str),
    switched: Switched,
    (timings, completed, research, catalog): (
        &[ModeTimingUnlock],
        &BTreeSet<String>,
        StanceResearch<'_>,
        &UnitCatalog,
    ),
    rng: &mut impl Rng,
    (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
) {
    let Some(spec) = arch.get_mode(mode_name) else {
        return;
    };
    debug_assert_eq!(
        switched.leaving,
        entity.active_mode.as_deref() == Some(mode_name),
        "invariant: an admitted switch leaves exactly the active mode"
    );
    entity.mode_zone = if switched.leaving {
        None
    } else {
        spec.zone.as_ref().and(target_pos)
    };
    // Plan `2026-12-14-morph-sections` D-3: the search clock starts with the point.
    entity.zone_marks = spec
        .zone
        .as_ref()
        .filter(|_| entity.mode_zone.is_some())
        .map(|zone| ZoneMarks::new(zone.sampling));
    let timing = mode_channel_timing(spec, switched.leaving, timings, completed);
    let channel_ticks = mode_channel_ticks(timing, rng);
    if switched.transient {
        entity.apply_mode_transition(arch, effect);
    } else {
        let pending = (switched.ability_index, target_pos, target_entity);
        let glides = !switched.leaving && spec.glides_to_rest;
        start_mode_switch(entity, arch, (effect, glides), channel_ticks, pending);
    }
    // The point of a switch of a mode with a landing is its site (`landing.rs`): a placing
    // switch that settled at once stands on it now (plan `2026-12-08-zerg-burrow` A3.3); a
    // channel glides there.
    if let Some(site) = target_pos.filter(|_| spec.landing.is_some()) {
        if entity.channeling_remaining_ticks == 0 {
            entity.position = site;
        }
    }
    // A switch that settles at once is anchored by rule M (plan `2026-12-08-zerg-burrow` D-5);
    // a channel's end is upkeep's.
    SimWorld::settle_stance_anchor(research, catalog, entity, arch);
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
        // A passenger firing out of a garrison takes the carrier's redirected Stim (plan
        // `2026-12-09-bunker-garrison` Amendment 2, A2.3); other hidden units take none.
        if actor.is_hidden() && !actor.fires_from_cargo() {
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
        self.stance_research()
            .entity_motion(&self.catalog, actor, arch)
            .and_then(|stance| {
                let speed = stance.max_speed;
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
        // An instant effect tree runs on its caster, as target unit (D-31-5).
        let (target_pos, target_entity) = if cast.self_target {
            (None, Some(entity_id))
        } else {
            (target_pos, target_entity)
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
    /// never admitted here: it is asked through [`Self::would_admit_switch`] (plan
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

    /// Whether `entity` casts nothing now: an uncompleted entity, so a foundation's energy is
    /// never spent (plan `2026-11-23-regeneration` D-1 invariant 3), a hidden, action-locked,
    /// morphing or unpowered one, and a salvaging structure (plan `2026-12-12-sc2-mechanic-gaps`
    /// D-1, 5.0.14 `DisableAbils`).
    fn casts_nothing(&self, entity: &Entity) -> bool {
        !entity.is_completed
            || entity.is_hidden()
            || entity.is_action_locked()
            || entity.is_morphing()
            || entity.is_salvaging()
            || self.power.is_unpowered(entity.id)
    }

    /// Whether `entity`'s state holds a cast of an ability with `effect`: a mode channel holds
    /// every cast but a detonation, which 5.0.14's `CAbilEffectInstant` runs at once (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-3), and a structure carrying cargo does not salvage
    /// (D-1; 5.0.14 `HasNoCargo`, G3, G4).
    fn cast_held(&self, entity: &Entity, effect: &AbilityEffectSpec) -> bool {
        (entity.channeling_remaining_ticks > 0 && !matches!(effect, AbilityEffectSpec::Detonate))
            || (matches!(effect, AbilityEffectSpec::Salvage(_)) && self.carries_cargo(entity.id))
    }

    /// Runs every check of a cast, in order, without mutation.
    ///
    /// Returns `Ok(None)` for an ordinary refusal (dead, uncompleted, hidden, channeling, unknown
    /// or locked ability, an automatic ability cast by a player, cooldown, spent charges, the
    /// wrong mode, energy, range or placement; a mode switch (a `SwitchMode` effect) without a
    /// `switch` direction, a direction for any other ability, or a direction the unit's stance
    /// already satisfies) and an error for malformed authored data.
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

        if self.casts_nothing(entity) {
            return Ok(None);
        }

        let arch = self
            .catalog
            .get(entity.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(entity_id))?;

        let Some(ability) = arch.abilities.get(ability_index as usize) else {
            return Ok(None);
        };
        if self.cast_held(entity, &ability.effect)
            || !self.is_ability_unlocked(arch, entity.owner, &ability.name)
            || ability.usage.automatic != (caster == Caster::Itself)
            || !entity.ability_ready(arch, ability_index)
            || !switch_admitted(entity, arch, ability_index, switch, target_pos)
        {
            return Ok(None);
        }
        // A switch that places the unit on the ground needs a site (plan
        // `2026-12-08-liberator-defender-viking-landing` D-6; plan `2026-12-08-zerg-burrow` A3.1).
        let Ok(landing) = self.switch_landing_site(entity, arch, ability_index, switch) else {
            return Ok(None);
        };

        let admission = |source| MovementInvariant::Admission {
            entity: entity_id,
            source,
        };
        if ability.energy_cost < SimScalar::ZERO {
            return Err(admission(crate::entity::EntityAdmissionError::NegativeCost));
        }
        if self.effective_cast_range(entity, ability) < SimScalar::ZERO {
            return Err(MovementInvariant::Arithmetic {
                entity: entity_id,
                operation: "ability range",
                source: MovementMathError::InvalidDistance,
            });
        }
        // A transient switch out of its mode is free (D-31-2: the game's `Off` command).
        let leaves_transient_mode = ability.transient
            && matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name }
                if entity.active_mode.as_deref() == Some(mode_name.as_str()));
        let cost = if leaves_transient_mode {
            SimScalar::ZERO
        } else {
            ability.energy_cost
        };
        if entity.energy < cost {
            return Ok(None);
        }

        let mut origin = entity.position;
        if ability.is_targeted_cast() {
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
            .checked_sub(cost)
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
            destination: prepared.destination,
            transient: ability.transient,
            self_target: ability.is_self_effect(),
            switch,
            landing,
            channel: ability.channel,
        }))
    }

    /// The site a switch in direction `switch` of the mode of the ability at `ability_index`
    /// places the unit on, when that mode authors a landing and the switch leads into a ground
    /// stance ([`SimWorld::switch_landing`]: a flyer landing, plan
    /// `2026-12-08-liberator-defender-viking-landing` D-6; either direction of a burrow, plan
    /// `2026-12-08-zerg-burrow` A3.1): `Ok(Some(site))`; `Ok(None)` for every other cast;
    /// `Err(())` when no site fits, which refuses the switch.
    pub(crate) fn switch_landing_site(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        ability_index: u8,
        switch: Option<ModeDirection>,
    ) -> Result<Option<SimVec2>, ()> {
        let Some(direction) = switch else {
            return Ok(None);
        };
        match super::mode_switch::switch_parts(arch, ability_index) {
            Some((_, mode)) => {
                self.switch_landing(entity, arch, mode, direction == ModeDirection::Leave)
            }
            None => Ok(None),
        }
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
        // An authored range of 0 means no range limit; research adds to a positive one only
        // (catalog validation, plan `2026-12-10-weapon-and-ability-range-upgrades` D-5).
        let Some(pos) = target_pos.filter(|_| ability.cast_range > SimScalar::ZERO) else {
            return true;
        };
        let reach = if switch {
            self.cast_reach(entity, ability, SimScalar::ZERO)
        } else {
            self.effective_cast_range(entity, ability)
        };
        crate::movement::math::within_distance(entity.position, pos, i128::from(reach.raw()))
    }

    /// Ends the zone of unit `id` (plan `2026-12-08-liberator-defender-viking-landing` D-3): its
    /// point and its search state (plan `2026-12-14-morph-sections` D-4) are cleared and, if it
    /// is in its zoned mode, it starts leaving it now, its orders replaced as by a switch (5.0.14
    /// orders the morph back, L6). Called by `hold_mode_zones` when a broken zone's delay ends,
    /// or at once for a unit that is dead or hidden.
    pub(super) fn break_mode_zone(&mut self, id: EntityId) {
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        entity.mode_zone = None;
        entity.zone_marks = None;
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
        let (Some(index), Some(spec), Some(ability)) = (
            switch.and_then(|index| u8::try_from(index).ok()),
            arch.get_mode(mode_name),
            switch.and_then(|index| arch.abilities.get(index)),
        ) else {
            return;
        };
        let timing = mode_channel_timing(
            spec,
            true,
            self.upgrade_catalog.mode_timings(&arch.slug),
            &Self::upgrades_of(&self.player_upgrades, entity.owner).completed_upgrade_slugs,
        );
        let channel_ticks = mode_channel_ticks(timing, &mut self.rng);
        start_mode_switch(
            entity,
            arch,
            (&ability.effect, false),
            channel_ticks,
            (index, None, None),
        );
        entity.replace_orders_after_mode_switch();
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
                self.stance_research()
                    .entity_motion(&self.catalog, entity, arch)
                    .and_then(|stance| {
                        let base = stance.max_speed;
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
            | AbilityEffectSpec::SwitchMode { .. }
            | AbilityEffectSpec::Detonate
            | AbilityEffectSpec::Salvage(_)
            // A healer's target, its damage and range were admitted by `admit_cast` (`casts.rs`,
            // plan `2026-12-16-heal-and-repair` D-5, V-3); nothing is paid up front.
            | AbilityEffectSpec::Healer(_) => {}
            AbilityEffectSpec::BlinkTeleport {
                max_range,
                placement_range,
                ..
            } => {
                // A status may forbid Blink (plan `2026-11-10-spellcaster-mechanics` §6.3).
                let Some(aim) = target_pos.filter(|_| !entity.status_modifiers().suppress_blink)
                else {
                    return Ok(EffectAdmission::Refused);
                };
                if *max_range < SimScalar::ZERO || *placement_range < SimScalar::ZERO {
                    return Err(MovementInvariant::Arithmetic {
                        entity: entity_id,
                        operation: "Blink range",
                        source: MovementMathError::InvalidDistance,
                    });
                }
                match self.blink_destination(
                    entity_id,
                    entity.position,
                    aim,
                    *max_range,
                    *placement_range,
                )? {
                    Some(destination) => prepared.destination = Some(destination),
                    None => return Ok(EffectAdmission::Refused),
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
            destination,
            transient,
            self_target: _,
            switch,
            landing,
            channel,
        } = cast;
        let owner = entity.owner;
        entity.channel = crate::world::channels::SpellChannel::of_cast(
            channel,
            ability_index,
            target_entity,
            self.current_tick,
        );
        entity.cast_lock_ticks = backswing_ticks;
        if let Some(prepared) = overclock {
            entity.commit_overclock(prepared);
        }
        entity.energy = energy;
        spend_ability(entity, ability_index, cooldown_ticks, spends_use);

        match effect {
            AbilityEffectSpec::Overclock(_)
            | AbilityEffectSpec::Effect(_)
            | AbilityEffectSpec::PlaceStructure(_)
            | AbilityEffectSpec::Detonate => {
                // The prepared buff committed atomically with resources above; an effect's
                // walk and a detonation start below, once the caster is no longer borrowed.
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
                let timings = self.upgrade_catalog.mode_timings(&arch.slug);
                let research = StanceResearch::new(&self.player_upgrades, &self.upgrade_catalog);
                let completed =
                    &Self::upgrades_of(&self.player_upgrades, owner).completed_upgrade_slugs;
                let switched = Switched {
                    ability_index,
                    leaving: switch == Some(ModeDirection::Leave),
                    transient,
                };
                commit_switch(
                    entity,
                    arch,
                    (&effect, mode_name),
                    switched,
                    (timings, completed, research, &self.catalog),
                    &mut self.rng,
                    // A landing's site rides in the channel's pending point (D-6).
                    (landing.or(target_pos), target_entity),
                );
            }
            AbilityEffectSpec::BlinkTeleport { .. } => self.pending_events.extend(
                destination.map(|to| blink_caster(&self.map, entity, arch, (to, ability_index))),
            ),
            // The upkeep counts it down and removes the structure (D-1).
            AbilityEffectSpec::Salvage(spec) => entity.start_salvage(spec),
            // The caster heals from now on (plan `2026-12-16-heal-and-repair` D-4).
            AbilityEffectSpec::Healer(_) => entity.begin_healing(ability_index, target_entity),
        }

        // A cast with a prep holds its effect, and one with a finish its caster (plan
        // `2026-12-15-hellbat-archon-battlecruiser` D-7, D-8).
        let ability = arch.abilities.get(usize::from(ability_index));
        if !entity.begin_cast_holds(ability, ability_index, &effect, (target_pos, target_entity)) {
            self.start_effect_walks(
                entity_id,
                ability_index,
                &effect,
                (origin, destination),
                (target_pos, target_entity),
            );
        }
        if let Some((structure, site)) = site {
            self.lay_cast_foundation(entity_id, owner, structure, site)?;
        }
        // The caster releases its weapon's area where it stands and dies (D-3).
        if matches!(effect, AbilityEffectSpec::Detonate) {
            self.resolve_detonation(entity_id);
        }
        Ok(true)
    }

    /// Lays the foundation of `structure` for `owner` on the admitted `site` of a cast by
    /// `caster`; it raises itself from the next production phase on (plan `2026-12-02-creep`
    /// D-10).
    ///
    /// # Errors
    /// The production invariant the foundation broke, or an invalid state when the admitted site
    /// refused it.
    fn lay_cast_foundation(
        &mut self,
        caster: EntityId,
        owner: sim_types::PlayerId,
        structure: UnitTypeId,
        site: Footprint,
    ) -> Result<(), MovementInvariant> {
        // An ability's foundation raises itself (plan `2026-12-02-creep` D-10; plan
        // `2026-12-10-faction-construction` D-2).
        let raising = crate::production::construction::Raising::Itself;
        self.place_foundation(structure, owner, site, raising)
            .map(|_| ())
            .map_err(|rejection| match rejection {
                crate::production::construction::BuildRejection::Invariant(source) => {
                    MovementInvariant::Production {
                        entity: caster,
                        source,
                    }
                }
                _ => MovementInvariant::InvalidState {
                    entity: caster,
                    reason: "an admitted structure site refused its foundation",
                },
            })
    }

    /// Starts the effect walks a committed cast of `effect` runs, once its caster is no longer
    /// borrowed: an `Effect` ability's tree from `origin` at its targets, and a teleport's
    /// `after_effect` on the caster where it landed (`destination`; plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-3). Any other effect runs none.
    fn start_effect_walks(
        &mut self,
        caster: EntityId,
        ability_index: u8,
        effect: &AbilityEffectSpec,
        (origin, destination): (SimVec2, Option<SimVec2>),
        targets: (Option<SimVec2>, Option<EntityId>),
    ) {
        match effect {
            AbilityEffectSpec::Effect(key) => {
                self.start_cast_walk(caster, ability_index, key, origin, targets);
            }
            AbilityEffectSpec::BlinkTeleport {
                after_effect: Some(key),
                ..
            } => self.start_cast_walk(
                caster,
                ability_index,
                key,
                destination.unwrap_or(origin),
                (None, Some(caster)),
            ),
            _ => {}
        }
    }

    /// Where a teleport of `entity_id` from `from` aimed at `aim` lands (plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-3, 5.0.14 `CEffectTeleport`): `aim`
    /// itself when it lies within `max_range` of `from` and the unit's body fits there
    /// ([`Self::validate_displacement_destination_prevalidated`]); otherwise, when
    /// `placement_range` is above 0, the first point that fits of the rings of the displacement
    /// placement search around `aim` drawn back to `placement_range` of `from`, keeping only
    /// points within `placement_range` of `from`: on open ground the point `placement_range`
    /// towards `aim`. `Ok(None)` when nothing fits. Distances are world units; read-only.
    ///
    /// # Errors
    /// A malformed live state the placement checks report.
    fn blink_destination(
        &self,
        entity_id: EntityId,
        from: SimVec2,
        aim: SimVec2,
        max_range: SimScalar,
        placement_range: SimScalar,
    ) -> Result<Option<SimVec2>, MovementInvariant> {
        let fits = |point: SimVec2| match self
            .validate_displacement_destination_prevalidated(entity_id, point)
        {
            Ok(()) => Ok(true),
            Err(DisplacementAdmissionError::Invariant(source)) => Err(source),
            Err(_) => Ok(false),
        };
        let within = |point: SimVec2, range: SimScalar| {
            crate::movement::math::within_distance(from, point, i128::from(range.raw()))
        };
        if within(aim, max_range) && fits(aim)? {
            return Ok(Some(aim));
        }
        if placement_range <= SimScalar::ZERO {
            return Ok(None);
        }
        // The aim drawn back onto the placement disc: on open ground the landing point itself.
        let offset = aim - from;
        let length = offset.length();
        let centre = if length > placement_range {
            from + offset * (placement_range / length)
        } else {
            aim
        };
        if within(centre, placement_range) && fits(centre)? {
            return Ok(Some(centre));
        }
        // Rings of the displacement placement search (`first_valid_placement`): eight
        // directions, counter-clockwise from +x, every half world unit; a point of the disc
        // lies at most twice its radius from the centre.
        let step = SimScalar::HALF;
        let reach = placement_range.saturating_add(placement_range);
        let mut distance = step;
        while distance <= reach {
            for direction in 0..8 {
                let angle = sim_types::SimAngle::from_degrees(45 * direction);
                let point = centre + SimVec2::new(angle.cos(), angle.sin()) * distance;
                if within(point, placement_range) && fits(point)? {
                    return Ok(Some(point));
                }
            }
            distance = distance.saturating_add(step);
        }
        Ok(None)
    }

    /// Starts the walk of an `Effect` ability's root for a committed cast: the target unit if
    /// one was given, else the target point; `origin` is the point admission placed (plan
    /// `2026-11-10-spellcaster-mechanics` D-6) and the source point the caster's position.
    pub(crate) fn start_cast_walk(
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
            cast_point: target_pos.filter(|_| target_entity.is_none()),
        };
        self.run_effect_walk(root, context);
    }
}

/// Moves the caster `entity` (of archetype `arch`) of a committed `BlinkTeleport` to its admitted
/// destination `to` (D-31-3) and returns the teleport event of its ability `ability_index`, the
/// presentation of the move (plan `2026-11-05-sc2-deviation-fixes` Amendment 32, N-32-1).
fn blink_caster(
    map: &SimMap,
    entity: &mut Entity,
    arch: &UnitArchetype,
    (to, ability_index): (SimVec2, u8),
) -> sim_types::CombatEventVisual {
    let from = entity.position;
    entity.teleport_to(to);
    let source = AbilitySource {
        unit_type: entity.unit_type_id,
        ability: ability_index,
    };
    crate::world::presentation::teleport_event(map, entity, arch, from, source)
}

#[cfg(test)]
mod tests {
    use super::{mode_channel_ticks, ChannelTiming};
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;
    use sim_types::SimScalar;

    fn timing(base: u16, authored: i32, max: i32) -> ChannelTiming {
        ChannelTiming {
            base,
            authored_max: SimScalar::from_i32(authored),
            max: SimScalar::from_i32(max),
        }
    }

    /// The channels of `timing` over 200 draws of one seeded generator, and the words drawn.
    fn draws(timing: ChannelTiming) -> (Vec<u16>, u128) {
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        let channels = (0..200)
            .map(|_| mode_channel_ticks(timing, &mut rng))
            .collect();
        (channels, rng.get_word_pos())
    }

    #[test]
    fn a_scaled_maximum_keeps_the_stream_and_bounds_the_extra() {
        let (authored, words) = draws(timing(10, 4, 4));
        let (scaled, scaled_words) = draws(timing(6, 4, 2));
        let (none, none_words) = draws(timing(6, 4, 0));
        assert_eq!(words, scaled_words, "the same words are drawn");
        assert_eq!(words, none_words, "even when the maximum falls to 0");
        assert!(authored.iter().all(|ticks| (10..=14).contains(ticks)));
        assert!(scaled.iter().all(|ticks| (6..=8).contains(ticks)));
        assert!(
            scaled.contains(&6) && scaled.contains(&8),
            "the whole range occurs"
        );
        assert!(none.iter().all(|&ticks| ticks == 6));
        // Each scaled channel is the authored draw halved, rounded half up, on the same words.
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        let first = mode_channel_ticks(timing(0, 4, 4), &mut rng);
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        let halved = mode_channel_ticks(timing(0, 4, 2), &mut rng);
        assert!(i32::from(halved) * 2 - i32::from(first) <= 2);
    }

    #[test]
    fn without_any_maximum_nothing_is_drawn_and_a_new_one_draws_its_own_range() {
        let (plain, words) = draws(timing(5, 0, 0));
        assert!(plain.iter().all(|&ticks| ticks == 5));
        assert_eq!(words, 0);
        let (added, added_words) = draws(timing(5, 0, 2));
        assert!(added.iter().all(|ticks| (5..=7).contains(ticks)));
        assert!(added_words > 0);
    }
}
