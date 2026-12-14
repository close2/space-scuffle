//! The clock of a mode switch's channel: where inside its fixed length a channelling unit is
//! (plan `2026-12-14-morph-sections` D-1, V-3).
//!
//! # Responsibility
//! Owns one reading of a running `SwitchMode` channel, [`switch_clock`]: the switched mode, the
//! direction, the channel's fixed length and the ticks of it completed, all re-timed by the
//! owner's research. Every subsystem that acts at a time inside the channel reads it: the
//! landing glide (`landing.rs`, 5.0.14's `Mover` section) and the collision class at the
//! `Collide` section (`movement::collision_class_of`). A section's time is one more number on
//! this clock, so it needs no state of its own.
//!
//! # How it fits
//! `abilities.rs` starts the channel with `channeling_remaining_ticks` set to the fixed length
//! plus a random extra (5.0.14 `RandomDelayMax`, held first: Q0219 U-53), and upkeep counts it
//! down once per tick before the movement phase. The clock is derived from the hashed
//! `channeling_remaining_ticks`, `pending_ability` and `active_mode`, the catalog and the owner's
//! hashed completed upgrades; it is never stored.
//!
//! # Invariants
//! - [`SwitchClock::completed`] is `channel_ticks − channeling_remaining_ticks`: the ticks of the
//!   fixed length completed by the last countdown, negative while the random extra runs. Read
//!   after this tick's countdown (the movement phase) it counts this tick; read before it
//!   (upkeep's landing step) the tick being processed is `completed + 1`.
//! - A clock exists only while a `SwitchMode` channel runs; at the channel's end the stance
//!   itself has changed, so `completed` never reaches `channel_ticks` on a clock.
//! - No rule names a unit: every time is read from the mode's data and the research's deltas.

use crate::catalog::UnitArchetype;
use crate::entity::Entity;
use crate::world::abilities::{researched_channel_ticks, researched_collide_ticks};
use crate::world::stance_motion::StanceResearch;
use sim_types::{AbilityEffectSpec, UnitModeSpec};

/// Where a running mode switch's channel is, seen by [`switch_clock`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct SwitchClock<'a> {
    /// The switched mode.
    pub mode: &'a UnitModeSpec,
    /// Whether the switch leaves `mode` for the default stance (else it enters `mode`).
    pub leaving: bool,
    /// The channel's fixed length in ticks, random extra aside: the mode's `cast_ticks` when
    /// entering, `leave_cast_ticks` when leaving, re-timed by the owner's research.
    pub channel_ticks: u16,
    /// Ticks of the fixed length completed, `channel_ticks − channeling_remaining_ticks`;
    /// negative while the random extra runs.
    pub completed: i32,
    /// The direction's `Collide` tick re-timed by the owner's research, ticks of the fixed
    /// length; `None` when the class changes with the stance at the channel's end.
    pub collide_ticks: Option<u16>,
}

impl<'a> SwitchClock<'a> {
    /// The stance the switch leads to: the mode when entering, `None` (the default stance) when
    /// leaving.
    #[must_use]
    pub(crate) fn destination(&self) -> Option<&'a UnitModeSpec> {
        (!self.leaving).then_some(self.mode)
    }

    /// Whether the channel has reached its `Collide` tick, so the body has the destination
    /// stance's collision class (plan `2026-12-14-morph-sections` D-1, rule 1).
    #[must_use]
    pub(crate) fn collided(&self) -> bool {
        self.collide_ticks
            .is_some_and(|collide| self.completed >= i32::from(collide))
    }
}

/// The clock of the `SwitchMode` channel `entity` (of archetype `arch`) runs, timed by its
/// owner's `research`; `None` when no channel runs or the pending ability is not a mode switch
/// of a mode `arch` declares.
// PERFORMANCE RATIONALE:
// Why: The collision class of every body is resolved every tick through this function.
// What: A unit with no running channel returns on its first integer test, before any catalog
//   or research lookup.
// Trade-off: The early return orders the tests by cost rather than by reading order.
#[must_use]
pub(crate) fn switch_clock<'a>(
    entity: &Entity,
    arch: &'a UnitArchetype,
    research: StanceResearch<'_>,
) -> Option<SwitchClock<'a>> {
    if entity.channeling_remaining_ticks == 0 {
        return None;
    }
    let (index, _, _) = entity.pending_ability?;
    let AbilityEffectSpec::SwitchMode { mode_name } =
        &arch.abilities.get(usize::from(index))?.effect
    else {
        return None;
    };
    let mode = arch.get_mode(mode_name)?;
    let leaving = entity.active_mode.as_deref() == Some(mode_name.as_str());
    let (timings, completed) = research.mode_timing(arch, entity.owner);
    let channel_ticks = researched_channel_ticks(mode, leaving, timings, completed);
    Some(SwitchClock {
        mode,
        leaving,
        channel_ticks,
        completed: i32::from(channel_ticks) - i32::from(entity.channeling_remaining_ticks),
        collide_ticks: researched_collide_ticks(mode, leaving, timings, completed),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::switch_clock;
    use sim_types::{AbilityEffectSpec, PlayerId, SimScalar, SimVec2};

    /// V-3: the clock of a shipped entering switch with a `Collide` tick `c` (found by
    /// capability) counts `channel − remaining` ticks, negative during a random extra of 3; it
    /// has collided from `completed == c` on and not one tick before; the stance it leads to is
    /// the mode. No clock runs without a channel or for a pending ability that is not a switch.
    #[test]
    fn the_clock_counts_the_fixed_length_after_the_extra() {
        let map = sim_map::GameMap::new(
            16,
            16,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )
        .expect("invariant: a flat map");
        let mut world = crate::test_support::world(map, 1);
        let (kind, index, mode_name, collide, channel) = world
            .catalog
            .archetypes()
            .find_map(|arch| {
                arch.abilities
                    .iter()
                    .enumerate()
                    .find_map(|(index, ability)| {
                        let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
                            return None;
                        };
                        let mode = arch.get_mode(mode_name)?;
                        Some((
                            arch.unit_type_id,
                            u8::try_from(index).ok()?,
                            mode_name.clone(),
                            mode.collide_ticks?,
                            mode.cast_ticks,
                        ))
                    })
            })
            .expect("a shipped switch with a Collide tick");
        let center = SimVec2::new(SimScalar::from_num(8), SimScalar::from_num(8));
        let id = world
            .spawn_unit(kind, PlayerId(0), center)
            .expect("spawned");
        let arch = world.catalog.get(kind).expect("registered").clone();
        let research = world.stance_research();
        let mut entity = world.entities.get(&id).expect("spawned").clone();
        assert!(
            switch_clock(&entity, &arch, research).is_none(),
            "no channel"
        );
        entity.pending_ability = Some((index, None, None));
        let read = |entity: &crate::Entity, remaining: u16| {
            let mut probe = entity.clone();
            probe.channeling_remaining_ticks = remaining;
            switch_clock(&probe, &arch, research).map(|clock| {
                (
                    clock.completed,
                    clock.collided(),
                    clock.destination().map(|mode| mode.mode_name.clone()),
                    clock.channel_ticks,
                )
            })
        };
        assert_eq!(
            read(&entity, channel + 3),
            Some((-3, false, Some(mode_name.clone()), channel))
        );
        assert_eq!(
            read(&entity, channel - collide + 1),
            Some((
                i32::from(collide) - 1,
                false,
                Some(mode_name.clone()),
                channel
            ))
        );
        assert_eq!(
            read(&entity, channel - collide),
            Some((i32::from(collide), true, Some(mode_name.clone()), channel))
        );
        assert_eq!(read(&entity, 0), None, "the channel has ended");
        let other = arch
            .abilities
            .iter()
            .position(|ability| !matches!(ability.effect, AbilityEffectSpec::SwitchMode { .. }))
            .and_then(|index| u8::try_from(index).ok());
        if let Some(other) = other {
            entity.pending_ability = Some((other, None, None));
            assert_eq!(read(&entity, 5), None, "not a switch");
        }
    }
}
