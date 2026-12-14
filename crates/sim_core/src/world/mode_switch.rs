//! Directional mode switches (plan `2026-12-08-liberator-defender-viking-landing` D-1, B-95).
//!
//! # Responsibility
//! Owns the admission of [`UnitOrder::SwitchMode`]: which ability a switch names, whether the
//! unit's settled stance lets it go that way, whether it takes a point, and what a refused
//! command reports ([`ModeRejection`]). Also gives the order to each recipient (now, after a
//! running channel, or queued) and offers the switch as a direct call ([`SimWorld::switch_mode`]).
//!
//! # How it fits
//! `StarCraft` II 5.0.14 gives each direction of a morph its own ability (`SiegeMode` and
//! `Unsiege`, `AssaultMode` and `FighterMode`): a unit can only use the ability of the stance it
//! is in. This codebase keeps one `ToggleMode` ability per mode and makes the order carry the
//! direction instead. `abilities.rs` casts the switch (`admit_cast` asks [`switch_rejection`] and
//! `commit_cast` channels in the admitted direction); phase 1 (`commands.rs`) routes the command
//! here; the movement phase runs a switch that reaches the front of a queue, dropping it there
//! when [`switch_rejection`] refuses it, so the next order runs on the same tick.
//!
//! # Invariants
//! - A switch is admitted only if the unit's settled stance ([`Entity::settled_mode`]) is the
//!   archetype's default stance for [`ModeDirection::Enter`] and the named mode for
//!   [`ModeDirection::Leave`]; a refused command writes nothing.
//! - A switch joining a non-empty queue is judged when it reaches the front, not when given,
//!   because the orders before it may change the stance.
//! - Nothing here reads a unit, mode or ability identity: every rule reads `UnitModeSpec` and
//!   `AbilitySpec` (charter §3.3).

use crate::catalog::UnitArchetype;
use crate::economy::{GameCommandError, GameCommandOutcome};
use crate::entity::Entity;
use crate::movement::MovementInvariant;
use crate::weapon_timing::SimulationDiagnostic;
use crate::world::stance_motion::StanceResearch;
use crate::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, EntityId, ModeDirection, PlayerCommand,
    SimVec2, Tick, UnitModeSpec, UnitOrder,
};
use thiserror::Error;

/// Why a mode switch, or a cast naming a mode toggle, changed nothing (plan
/// `2026-12-08-liberator-defender-viking-landing` D-1), wrapped by
/// [`GameCommandError::ModeSwitch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ModeRejection {
    /// A `CastAbility` order named a `ToggleMode` ability: a mode is switched only by a
    /// directional `SwitchMode` order.
    #[error("a mode toggle is switched by a directional SwitchMode order")]
    UseSwitchMode,
    /// The `SwitchMode` order names no player's mode toggle of the unit: an unknown index, another
    /// kind of ability, an undeclared mode, or an automatic ability the unit casts by itself.
    #[error("the ability is not a mode switch the player can order")]
    NotAModeSwitch,
    /// The unit's settled stance already is the stance the switch leads to, or is another mode.
    #[error("the unit's stance does not allow this switch")]
    StanceRefuses,
    /// The switch enters a zoned mode and gives no point to enter it on.
    #[error("the switch needs a point")]
    PointRequired,
    /// The switch gives a point, and only entering a zoned mode takes one.
    #[error("the switch takes no point")]
    PointNotTaken,
    /// The switch places the unit on the ground (a landing, plan
    /// `2026-12-08-liberator-defender-viking-landing` D-6; either direction of a burrow, plan
    /// `2026-12-08-zerg-burrow` A3.2) and no ground within its search range takes its body.
    #[error("no ground to land on")]
    NoLandingSite,
}

/// The mode toggle at `ability_index` of `arch` and the mode it switches: the ability is a
/// `ToggleMode` ability with a `SwitchMode` effect naming a declared mode.
pub(crate) fn switch_parts(
    arch: &UnitArchetype,
    ability_index: u8,
) -> Option<(&AbilitySpec, &UnitModeSpec)> {
    let ability = arch.abilities.get(usize::from(ability_index))?;
    if !matches!(ability.target_kind, AbilityTargetKind::ToggleMode) {
        return None;
    }
    let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
        return None;
    };
    arch.get_mode(mode_name).map(|mode| (ability, mode))
}

/// Why `entity` (of archetype `arch`) cannot switch the mode of its ability at `ability_index`
/// in `direction` with the point `target`, judged against its settled stance; `None` when the
/// switch is admitted by these rules. Readiness (channel, cooldown, energy, research, stun) is
/// the cast's own admission and is not asked here.
pub(crate) fn switch_rejection(
    entity: &Entity,
    arch: &UnitArchetype,
    ability_index: u8,
    direction: ModeDirection,
    target: Option<SimVec2>,
) -> Option<ModeRejection> {
    let Some((_, mode)) = switch_parts(arch, ability_index) else {
        return Some(ModeRejection::NotAModeSwitch);
    };
    if let Some(rejection) = point_rejection(mode, direction, target) {
        return Some(rejection);
    }
    let settled = entity
        .settled_mode(arch)
        .map(|spec| spec.mode_name.as_str());
    let admitted = match direction {
        ModeDirection::Enter => settled.is_none(),
        ModeDirection::Leave => settled == Some(mode.mode_name.as_str()),
    };
    (!admitted).then_some(ModeRejection::StanceRefuses)
}

/// Why a switch of `mode` in `direction` refuses the point `target`: entering a zoned mode needs
/// one (plan D-3: the circle's centre), and every other switch takes none.
const fn point_rejection(
    mode: &UnitModeSpec,
    direction: ModeDirection,
    target: Option<SimVec2>,
) -> Option<ModeRejection> {
    let takes_point = mode.zone.is_some() && matches!(direction, ModeDirection::Enter);
    match (takes_point, target) {
        (true, None) => Some(ModeRejection::PointRequired),
        (false, Some(_)) => Some(ModeRejection::PointNotTaken),
        _ => None,
    }
}

/// Whether `entity` (of archetype `arch`) channels a mode switch whose direction may be ended
/// early (plan `2026-12-12-sc2-mechanic-gaps` D-5): its channel's pending ability is a mode
/// toggle whose mode is [`UnitModeSpec::interruptible`] in the channel's direction (leaving when
/// the mode is the active one, entering otherwise).
#[must_use]
pub(crate) fn mode_channel_interruptible(entity: &Entity, arch: &UnitArchetype) -> bool {
    if entity.channeling_remaining_ticks == 0 {
        return false;
    }
    let Some((index, _, _)) = entity.pending_ability else {
        return false;
    };
    let Some((_, mode)) = switch_parts(arch, index) else {
        return false;
    };
    let leaving = entity.active_mode.as_deref() == Some(mode.mode_name.as_str());
    mode.interruptible(leaving)
}

/// Whether `entity` (of archetype `arch`) channels into a mode that glides to rest
/// (`UnitModeSpec::glides_to_rest`, plan `2026-12-12-sc2-mechanic-gaps` D-6): its movement then
/// coasts, losing the deceleration of the stance it leaves each tick (Q0216 U-44), instead of
/// standing.
pub(crate) fn mode_channel_glides(entity: &Entity, arch: &UnitArchetype) -> bool {
    if entity.channeling_remaining_ticks == 0 {
        return false;
    }
    let Some((index, _, _)) = entity.pending_ability else {
        return false;
    };
    switch_parts(arch, index).is_some_and(|(_, mode)| {
        mode.glides_to_rest && entity.active_mode.as_deref() != Some(mode.mode_name.as_str())
    })
}

/// Whether the switch at `ability_index` of `arch` in `direction` enters a mode that glides to
/// rest (D-6), so it is cast while the unit still moves.
pub(crate) fn switch_glides(
    arch: &UnitArchetype,
    ability_index: u8,
    direction: ModeDirection,
) -> bool {
    matches!(direction, ModeDirection::Enter)
        && switch_parts(arch, ability_index).is_some_and(|(_, mode)| mode.glides_to_rest)
}

/// Whether the switch at `ability_index` of `arch` in `direction` enters a zoned mode, so it
/// approaches its point before it is cast (plan D-3).
pub(crate) fn approaches_point(
    arch: &UnitArchetype,
    ability_index: u8,
    direction: ModeDirection,
) -> bool {
    matches!(direction, ModeDirection::Enter)
        && switch_parts(arch, ability_index).is_some_and(|(_, mode)| mode.zone.is_some())
}

impl SimWorld {
    /// Switches the mode of `entity_id`'s ability at `ability_index` in `direction` now, as its
    /// player, with the zone point `target` (world units) of a zoned mode: the cast a
    /// `SwitchMode` order makes once it runs (plan `2026-12-08-liberator-defender-viking-landing`
    /// D-1). Returns `true` if the switch was cast (its channel started, or the stance changed at
    /// once); `false`, with nothing written, for every refusal [`Self::would_admit_switch`]
    /// gives. Malformed state is reported as a tick diagnostic.
    pub fn switch_mode(
        &mut self,
        entity_id: EntityId,
        ability_index: u8,
        direction: ModeDirection,
        target: Option<SimVec2>,
    ) -> bool {
        if let Err(source) = self.validate_transport_links() {
            self.report_transport_invariant(source);
            return false;
        }
        match self.try_switch_prevalidated(entity_id, ability_index, direction, target) {
            Ok(applied) => applied,
            Err(source) => {
                self.report_movement_invariant(source);
                false
            }
        }
    }

    /// Casts a player's switch whose transport links are known to be valid; `Ok(false)` for an
    /// ordinary refusal.
    pub(crate) fn try_switch_prevalidated(
        &mut self,
        entity_id: EntityId,
        ability_index: u8,
        direction: ModeDirection,
        target: Option<SimVec2>,
    ) -> Result<bool, MovementInvariant> {
        self.try_cast_as(
            super::abilities::Caster::Player,
            entity_id,
            ability_index,
            (target, None),
            Some(direction),
        )
    }

    /// Whether `entity_id` would take a `SwitchMode` order of its ability at `ability_index` in
    /// `direction` with the point `target` (world units), given with `queued` (Shift), and why
    /// not. The rule phase 1 applies, offered read-only so the client's card and admission share
    /// it (plan `2026-12-08-liberator-defender-viking-landing` D-1):
    ///
    /// - the ability must be a player's mode toggle and the point rule met;
    /// - a switch joining a non-empty queue is judged only by that, since the orders before it
    ///   may change the stance;
    /// - any other switch must suit the settled stance ([`ModeRejection::StanceRefuses`]); then a
    ///   unit in a mode channel or holding a spell channel takes it after its channel, and any
    ///   other unit only if the switch would be cast now ([`Self::would_admit_switch`]), else
    ///   [`ModeRejection::StanceRefuses`] is not the reason and `Ok(false)` is returned.
    ///
    /// # Errors
    /// The [`ModeRejection`] that refuses the order; `Ok(false)` for a unit that is missing,
    /// dead, unfinished or hidden, or whose cast is refused for readiness (cooldown, energy,
    /// research, stun, the after-cast lock).
    pub fn switch_order_admission(
        &self,
        entity_id: EntityId,
        ability_index: u8,
        direction: ModeDirection,
        target: Option<SimVec2>,
        queued: bool,
    ) -> Result<bool, ModeRejection> {
        let Some(entity) = self
            .entities
            .get(&entity_id)
            .filter(|entity| entity.is_alive() && entity.is_completed && !entity.is_hidden())
        else {
            return Ok(false);
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return Ok(false);
        };
        let mode = match switch_parts(arch, ability_index) {
            Some((ability, mode)) if !ability.usage.automatic => mode,
            _ => return Err(ModeRejection::NotAModeSwitch),
        };
        if let Some(rejection) = point_rejection(mode, direction, target) {
            return Err(rejection);
        }
        if queued && entity.queues_behind() {
            return Ok(true);
        }
        if let Some(rejection) = switch_rejection(entity, arch, ability_index, direction, target) {
            return Err(rejection);
        }
        // A placement is judged where the unit stands now; after a running channel, when it runs.
        if entity.channeling_remaining_ticks == 0
            && self
                .switch_landing_site(entity, arch, ability_index, Some(direction))
                .is_err()
        {
            return Err(ModeRejection::NoLandingSite);
        }
        // A switch into a zoned mode walks to its point first; the cast judges readiness there.
        // A unit holding a spell channel takes the switch in place of its orders, which ends the
        // channel (`ChannelEnd::Ordered`), and casts it once the channel is gone, as
        // `order_switch` does (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-4, Q0218
        // U-50: the burrowed Infestor's non-queued Unburrow).
        Ok(entity.channeling_remaining_ticks > 0
            || entity.channel.is_some()
            || approaches_point(arch, ability_index, direction)
            || self.would_admit_switch(entity_id, ability_index, direction, target))
    }

    /// Gives a `SwitchMode` command to every recipient the player owns that takes it
    /// ([`Self::switch_order_admission`]); when none does, records the first refusal as the
    /// command's outcome.
    pub(super) fn dispatch_switch(
        &mut self,
        command_index: usize,
        cmd: &PlayerCommand,
        ability_index: u8,
        direction: ModeDirection,
        target: Option<SimVec2>,
    ) {
        let mut took = false;
        let mut refusal = None;
        for &id in &cmd.entities {
            if self
                .entities
                .get(&id)
                .is_none_or(|entity| entity.owner != cmd.player_id)
            {
                continue;
            }
            // A non-queued switch back from an interruptible channel ends it, as Cancel does
            // (plan `2026-12-12-sc2-mechanic-gaps` D-5, evidence F-W1): the unit stays where
            // it was, and the switch is taken. One in the channel's own direction is refused
            // below as before.
            if !cmd.queue && self.reverses_interruptible_channel(id, ability_index, direction) {
                took = true;
                self.interrupt_mode_channel(id);
                continue;
            }
            match self.switch_order_admission(id, ability_index, direction, target, cmd.queue) {
                Ok(true) => {
                    took = true;
                    self.order_switch(cmd, id, ability_index, direction, target);
                }
                Ok(false) => {}
                Err(rejection) => {
                    refusal.get_or_insert(rejection);
                }
            }
        }
        if let (false, Some(rejection)) = (took, refusal) {
            self.refuse_mode_command(command_index, cmd, rejection);
        }
    }

    /// Records `rejection` as the outcome of the command at `command_index`.
    pub(super) fn refuse_mode_command(
        &mut self,
        command_index: usize,
        cmd: &PlayerCommand,
        rejection: ModeRejection,
    ) {
        self.economy.outcomes.push(GameCommandOutcome {
            tick: Tick(self.current_tick),
            command_index,
            player: cmd.player_id,
            result: Err(GameCommandError::ModeSwitch(rejection)),
        });
    }

    /// Gives one admitted recipient its switch: queued behind a busy queue; after the running
    /// channel, in place of its orders; or cast now, in place of its orders (`StarCraft` II's
    /// morphs are not `Transient`, plan `2026-11-09-client-mode-commands` D-6a), except for a
    /// transient switch, which keeps them.
    fn order_switch(
        &mut self,
        cmd: &PlayerCommand,
        id: EntityId,
        ability_index: u8,
        direction: ModeDirection,
        target: Option<SimVec2>,
    ) {
        let order = UnitOrder::SwitchMode {
            ability_index,
            direction,
            target,
        };
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        if cmd.queue && entity.queues_behind() {
            self.issue_switch_order(id, order, true);
            return;
        }
        let approaches = self
            .catalog
            .get(entity.unit_type_id)
            .is_ok_and(|arch| approaches_point(arch, ability_index, direction));
        if entity.channeling_remaining_ticks > 0 || entity.channel.is_some() || approaches {
            // The switch runs when the channel ends, or once the unit stands in reach of its
            // point, as a queued switch reaching the front does (plan D-3).
            entity.replace_orders_after_mode_switch();
            self.issue_switch_order(id, order, false);
            if approaches {
                self.movement.fresh_command_ids.push(id);
            }
            return;
        }
        // A transient switch (a cloak, plan `2026-11-05-sc2-deviation-fixes` Amendment 31,
        // D-31-2) leaves the unit's orders as they are.
        let transient = self
            .entities
            .get(&id)
            .and_then(|entity| self.catalog.get(entity.unit_type_id).ok())
            .and_then(|arch| switch_parts(arch, ability_index))
            .is_some_and(|(ability, _)| ability.transient);
        if !transient && self.waits_to_stop(id, ability_index, direction) {
            // 5.0.14's `WaitUntilStopped 1` (plan `2026-12-13-sc2-ability-mode-and-slop-gaps`
            // D-6, B-362): a unit that cannot stop within a tick keeps the switch at the front
            // of its queue, in place of its orders; the movement phase brakes it with no goal
            // (`CastStart::WaitForRest`) and casts the switch on the tick it comes to rest. The
            // queue entry is the held switch; a non-queued order replaces it (Q0218 U-47).
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.replace_orders_after_mode_switch();
            }
            self.issue_switch_order(id, order, false);
            self.movement.fresh_command_ids.push(id);
            return;
        }
        if self.execute_switch_now(id, ability_index, direction, target) && !transient {
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.replace_orders_after_mode_switch();
            }
        }
    }

    /// Whether `id`'s switch of the ability at `ability_index` in `direction` waits for the unit
    /// to stop before it is cast (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-6): it does
    /// not glide into its mode (`glides_to_rest`, 5.0.14 `WaitUntilStopped 0`) and the unit would
    /// not halt for it this tick ([`SimWorld::casts_at_once`]: its stance brakes in more than one
    /// tick from its present speed). A fault in the unit's motion is reported and the switch is
    /// cast now, as before.
    fn waits_to_stop(&mut self, id: EntityId, ability_index: u8, direction: ModeDirection) -> bool {
        let Some(arch) = self
            .entities
            .get(&id)
            .and_then(|entity| self.catalog.get(entity.unit_type_id).ok())
        else {
            return false;
        };
        if switch_glides(arch, ability_index, direction) {
            return false;
        }
        let Some(ability) = arch.abilities.get(usize::from(ability_index)) else {
            return false;
        };
        match self.casts_at_once(id, ability) {
            Ok(at_once) => !at_once,
            Err(source) => {
                self.report_movement_invariant(source);
                false
            }
        }
    }

    /// Whether `id` channels an interruptible switch of the ability at `ability_index` and a
    /// switch in `direction` would lead back from where that channel goes: its settled stance
    /// admits the switch ([`switch_rejection`] finds no refusal).
    fn reverses_interruptible_channel(
        &self,
        id: EntityId,
        ability_index: u8,
        direction: ModeDirection,
    ) -> bool {
        let Some(entity) = self.entities.get(&id) else {
            return false;
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return false;
        };
        mode_channel_interruptible(entity, arch)
            && entity
                .pending_ability
                .is_some_and(|(index, _, _)| index == ability_index)
            && switch_rejection(entity, arch, ability_index, direction, None).is_none()
    }

    /// Ends `id`'s mode channel now if it may be ended early ([`mode_channel_interruptible`];
    /// plan `2026-12-12-sc2-mechanic-gaps` D-5): the channel stops, nothing is refunded (a
    /// switch costs nothing), and the unit stays in the stance it was leaving, anchored and
    /// pushable as that stance is (`landing::stay_in_leaving_stance`). Returns whether a
    /// channel ended; any other unit is left exactly as it was.
    pub(crate) fn interrupt_mode_channel(&mut self, id: EntityId) -> bool {
        let Some(entity) = self.entities.get_mut(&id) else {
            return false;
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return false;
        };
        if !mode_channel_interruptible(entity, arch) {
            return false;
        }
        let research = StanceResearch::new(&self.player_upgrades, &self.upgrade_catalog);
        super::landing::stay_in_leaving_stance(entity, arch, (research, &self.catalog));
        true
    }

    /// Ends the interruptible mode channel of each of `cmd`'s recipients its player owns, before
    /// a non-queued order that replaces their orders is admitted (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-5, Q0216 U-40's default): the order is then judged
    /// against the stance the unit stays in. A queued command, and every recipient without
    /// such a channel, is left as it was.
    pub(super) fn interrupt_for_order(&mut self, cmd: &PlayerCommand) {
        if cmd.queue {
            return;
        }
        for &id in &cmd.entities {
            if self
                .entities
                .get(&id)
                .is_some_and(|entity| entity.owner == cmd.player_id)
            {
                self.interrupt_mode_channel(id);
            }
        }
    }

    /// Casts an admitted non-queued switch now; `true` if it was cast.
    fn execute_switch_now(
        &mut self,
        id: EntityId,
        ability_index: u8,
        direction: ModeDirection,
        target: Option<SimVec2>,
    ) -> bool {
        match self.try_switch_prevalidated(id, ability_index, direction, target) {
            Ok(applied) => applied,
            Err(source) => {
                self.report_movement_invariant(source);
                false
            }
        }
    }

    /// Puts `order` in `id`'s queue (behind its orders when `queued`, in place of them
    /// otherwise), reporting an admission fault as a tick diagnostic.
    fn issue_switch_order(&mut self, id: EntityId, order: UnitOrder, queued: bool) {
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        if let Err(source) = entity.issue_order(order, queued) {
            self.tick_diagnostics
                .push(SimulationDiagnostic::MovementInvariant {
                    tick: Tick(self.current_tick),
                    source: MovementInvariant::Admission { entity: id, source },
                });
        }
    }

    /// Whether `actor`'s front order is a `SwitchMode` its settled stance now refuses, so the
    /// movement phase drops it and runs the next order on the same tick (§2.2 rule 1 of plan
    /// `2026-12-08-liberator-defender-viking-landing`). A channelling unit's front waits for the
    /// channel.
    pub(crate) fn front_switch_refused(&self, actor: &Entity) -> bool {
        let Some(&UnitOrder::SwitchMode {
            ability_index,
            direction,
            target,
        }) = actor.order_queue.front()
        else {
            return false;
        };
        if actor.channeling_remaining_ticks > 0 {
            return false;
        }
        self.catalog.get(actor.unit_type_id).is_ok_and(|arch| {
            switch_rejection(actor, arch, ability_index, direction, target).is_some()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{switch_rejection, ModeRejection};
    use crate::test_support::shipped_catalogs;
    use crate::Entity;
    use sim_types::{AbilityEffectSpec, EntityId, ModeDirection, PlayerId, SimScalar, SimVec2};

    /// The shipped archetype with a mode toggle at ability 0, its toggle index and mode name.
    fn moded() -> Result<(crate::catalog::UnitArchetype, u8), Box<dyn std::error::Error>> {
        let catalogs = shipped_catalogs();
        for arch in catalogs.units.archetypes() {
            if let Some(index) = arch.abilities.iter().position(|a| {
                matches!(a.effect, AbilityEffectSpec::SwitchMode { .. }) && !a.usage.automatic
            }) {
                return Ok((arch.clone(), u8::try_from(index)?));
            }
        }
        Err("no shipped mode toggle".into())
    }

    /// D-1: the default stance enters and does not leave; a unit in the mode leaves and does not
    /// enter; a running channel is judged by the stance it settles in; a point is refused.
    #[test]
    fn the_settled_stance_decides_the_direction() -> Result<(), Box<dyn std::error::Error>> {
        let (arch, index) = moded()?;
        let mut unit = Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, &arch);
        let rejection =
            |unit: &Entity, direction| switch_rejection(unit, &arch, index, direction, None);
        assert_eq!(rejection(&unit, ModeDirection::Enter), None);
        assert_eq!(
            rejection(&unit, ModeDirection::Leave),
            Some(ModeRejection::StanceRefuses)
        );
        // Channelling into the mode: settled in it.
        unit.channeling_remaining_ticks = 5;
        unit.pending_ability = Some((index, None, None));
        assert_eq!(
            rejection(&unit, ModeDirection::Enter),
            Some(ModeRejection::StanceRefuses)
        );
        assert_eq!(rejection(&unit, ModeDirection::Leave), None);
        let point = Some(SimVec2::new(SimScalar::ONE, SimScalar::ONE));
        assert_eq!(
            switch_rejection(&unit, &arch, index, ModeDirection::Leave, point),
            Some(ModeRejection::PointNotTaken)
        );
        assert_eq!(
            switch_rejection(&unit, &arch, u8::MAX, ModeDirection::Enter, None),
            Some(ModeRejection::NotAModeSwitch)
        );
        Ok(())
    }
}
