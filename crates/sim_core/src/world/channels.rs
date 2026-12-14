//! Spell channels: when the channel a caster holds ends, and what ends with it (plan
//! `2026-12-08-control-spells` D-0, D-1, D-3).
//!
//! # Responsibility
//! Owns the caster's channel state ([`SpellChannel`] in `Entity::channel`), the reasons a channel
//! ends ([`ChannelEnd`]), the per-tick pass that ends broken channels
//! ([`SimWorld::end_broken_channels`]), the teardown of what a channel holds, and the
//! `UnitOrder::CancelChannel` command, which also ends an interruptible mode channel at once
//! (plan `2026-12-12-sc2-mechanic-gaps` D-5; `mode_switch::SimWorld::interrupt_mode_channel`).
//!
//! # How it fits
//! `commit_cast` (`world/abilities.rs`) sets the channel of an ability with a `ChannelSpec` before
//! its effect tree runs, so every node the tree creates sees it. While it is set the caster is
//! action-locked (`Entity::is_action_locked`): it does not move, acquire, fire or cast, and its
//! orders wait. Three causes are noted on the channel where they happen and acted on by the pass:
//! a non-queued order (`Entity::commit_order`, [`ChannelEnd::Ordered`]), the Cancel command
//! ([`ChannelEnd::Cancelled`]) and an effect's `CancelOrders { stop_channel }`
//! ([`ChannelEnd::Stopped`]). The pass runs after the effect sub-steps and before the unit tasks,
//! movement and acquisition (`world/upkeep.rs`), and once more at the start of the reap phase, so
//! a caster or target that died during the weapons phase ends its channel before the reap takes
//! it.
//!
//! # Invariants
//! - Channels end in `EntityId` order within a pass; teardown removes in effect-world order.
//! - A channel ends at most once: the teardown clears `Entity::channel`.
//! - Teardown removes exactly the channelled persistents, channelled missiles and channelled
//!   statuses whose context's caster is the channelling unit, and nothing of any other caster.
//! - A world in which no entity holds a channel is left untouched by the pass.

use crate::catalog::EffectNode;
use crate::economy::{GameCommandError, GameCommandReceipt};
use crate::effects::filter::unit_target;
use crate::movement::MovementInvariant;
use crate::SimWorld;
use sim_types::{ChannelSpec, EntityId, PlayerId, SimScalar, Tick, UnitOrder};

/// Why a spell channel ended (plan `2026-12-08-control-spells` D-1). Published for tests and the
/// feed in [`ChannelEndRecord`]; hashed while pending in [`SpellChannel::pending_end`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChannelEnd {
    /// Its channelled persistent made its last pulse, or the tree left nothing channelled (a
    /// channelled missile that landed without effect).
    Finished,
    /// The caster died or is gone.
    CasterDied,
    /// The target died, is gone or is hidden (loaded).
    TargetLost,
    /// The target's edge left the caster's edge by more than `cast_range + range_slop`.
    OutOfReach,
    /// The channel requires its target visible and the caster's player does not see it.
    OutOfSight,
    /// The caster is stunned and the channel is not uninterruptible.
    Stunned,
    /// The caster's player gave it a non-queued order (V-1).
    Ordered,
    /// `UnitOrder::CancelChannel` (5.0.14's Cancel button).
    Cancelled,
    /// An effect issued `stop` to the caster (`CancelOrders { stop_channel: true }`).
    Stopped,
}

impl ChannelEnd {
    /// The reason's tag in the checksum encoding, in declaration order from 0.
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            Self::Finished => 0,
            Self::CasterDied => 1,
            Self::TargetLost => 2,
            Self::OutOfReach => 3,
            Self::OutOfSight => 4,
            Self::Stunned => 5,
            Self::Ordered => 6,
            Self::Cancelled => 7,
            Self::Stopped => 8,
        }
    }
}

/// A spell channel in progress (plan `2026-12-08-control-spells` D-0). Hashed.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SpellChannel {
    /// The ability slot that started it, an index into the caster's archetype's `abilities`.
    pub ability_index: u8,
    /// The unit it holds.
    pub target: EntityId,
    /// The tick the cast committed.
    pub started: Tick,
    /// A cause noted since the last pass that ends the channel at the next pass of this tick
    /// (an order, the Cancel command, an effect's stop); `None` otherwise. Noted rather than
    /// acted on at once, because orders arrive in the command phase and stops inside an effect
    /// walk, where the effect world must not be torn down under the walk.
    pub pending_end: Option<ChannelEnd>,
}

impl SpellChannel {
    /// The channel a committed cast of the ability at `ability_index` starts on `target` at
    /// `tick`: `Some` when the ability has a `channel` and the cast names a unit, which
    /// validation guarantees for every channelled ability. `commit_cast` sets it before the
    /// effect tree runs, so every node the tree creates sees it (plan D-0).
    #[must_use]
    pub fn of_cast(
        spec: Option<ChannelSpec>,
        ability_index: u8,
        target: Option<EntityId>,
        tick: u32,
    ) -> Option<Self> {
        spec?;
        Some(Self {
            ability_index,
            target: target?,
            started: Tick(tick),
            pending_end: None,
        })
    }
}

/// One channel that ended this tick, in the order the channels ended (plan
/// `2026-12-08-control-spells` D-1). Unhashed: a record of the tick, cleared when the next tick
/// starts.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ChannelEndRecord {
    /// The tick it ended.
    pub tick: Tick,
    /// The unit that held it.
    pub caster: EntityId,
    /// The unit it held.
    pub target: EntityId,
    /// The ability slot of the caster that started it.
    pub ability_index: u8,
    /// Why it ended.
    pub reason: ChannelEnd,
}

impl SimWorld {
    /// The channels that ended in the current tick, in the order they ended (plan
    /// `2026-12-08-control-spells` D-1).
    #[must_use]
    pub fn channel_ends(&self) -> &[ChannelEndRecord] {
        &self.effect_scratch.channel_ends
    }

    /// The `ChannelSpec` of the ability `ability_index` of `caster`'s archetype, if it has one.
    pub(crate) fn channel_spec(&self, caster: EntityId, ability_index: u8) -> Option<ChannelSpec> {
        let entity = self.entities.get(&caster)?;
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        arch.abilities.get(usize::from(ability_index))?.channel
    }

    /// Ends every channel that has broken, in `EntityId` order (plan
    /// `2026-12-08-control-spells` D-1), tearing down what each held.
    // PERFORMANCE RATIONALE:
    // Why: The pass runs twice a tick, and most ticks no unit channels.
    // What: One read of each entity's channel option, noting the channelling casters into a
    // retained scratch list; only those are examined.
    // Trade-off: An O(N) scan of a flag instead of a world-level index of channelling casters,
    // which would be another piece of state to keep in step with deaths and morphs.
    pub(crate) fn end_broken_channels(&mut self) {
        let mut casters = std::mem::take(&mut self.effect_scratch.channelling);
        casters.clear();
        casters.extend(
            self.entities
                .iter()
                .filter(|(_, entity)| entity.channel.is_some())
                .map(|(id, _)| *id),
        );
        for &caster in &casters {
            if let Some(reason) = self.channel_break(caster) {
                self.end_channel(caster, reason);
            }
        }
        self.effect_scratch.channelling = casters;
    }

    /// Why the channel of `caster` has broken, if it has (the table of plan D-1, tested in this
    /// order).
    fn channel_break(&self, caster: EntityId) -> Option<ChannelEnd> {
        let entity = self.entities.get(&caster)?;
        let channel = entity.channel?;
        if !entity.is_alive() {
            return Some(ChannelEnd::CasterDied);
        }
        if let Some(reason) = channel.pending_end {
            return Some(reason);
        }
        let Some(target) = unit_target(&self.entities, channel.target) else {
            return Some(ChannelEnd::TargetLost);
        };
        let Some(spec) = self.channel_spec(caster, channel.ability_index) else {
            return Some(ChannelEnd::Finished);
        };
        if entity.status_modifiers().stun && !spec.uninterruptible {
            return Some(ChannelEnd::Stunned);
        }
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        let ability = arch.abilities.get(usize::from(channel.ability_index))?;
        let target_radius = self
            .catalog
            .get(target.unit_type_id)
            .map_or(SimScalar::ZERO, |arch| arch.collision_radius);
        let reach = self
            .cast_reach(entity, ability, target_radius)
            .saturating_add(spec.range_slop);
        if !crate::movement::math::within_distance(
            entity.position,
            target.position,
            i128::from(reach.raw()),
        ) {
            return Some(ChannelEnd::OutOfReach);
        }
        if spec.requires_target_visible
            && target.owner != entity.owner
            && !self.is_seen_by(entity.owner, target)
        {
            return Some(ChannelEnd::OutOfSight);
        }
        (!self.holds_channelled_instance(caster)).then_some(ChannelEnd::Finished)
    }

    /// Whether a channelled persistent or a channelled missile of `caster`'s still lives.
    fn holds_channelled_instance(&self, caster: EntityId) -> bool {
        let spells = self.catalog.spells();
        let channelled = |node| {
            matches!(
                spells.node(node).map(|node| node.kind),
                Some(
                    EffectNode::Persistent {
                        channelled: true,
                        ..
                    } | EffectNode::LaunchMissile {
                        channelled: true,
                        ..
                    }
                )
            )
        };
        self.effects
            .persistents
            .iter()
            .any(|p| p.context.caster == Some(caster) && channelled(p.node))
            || self
                .effects
                .missiles
                .iter()
                .any(|m| m.context.caster == Some(caster) && channelled(m.node))
    }

    /// Ends the channel of `caster` for `reason` (plan D-1 rule 2): removes the channelled
    /// persistents and missiles it created and the channelled statuses it applied, from every
    /// unit, through the statuses' normal removal, then clears its channel and records the end.
    /// Its queued orders then run. Nothing happens to a unit that holds no channel.
    pub(crate) fn end_channel(&mut self, caster: EntityId, reason: ChannelEnd) {
        let Some(channel) = self.entities.get(&caster).and_then(|entity| entity.channel) else {
            return;
        };
        let spells = self.catalog.spells_handle();
        let mine = |context: &sim_types::EffectContext| context.caster == Some(caster);
        self.effects.persistents.retain(|persistent| {
            !(mine(&persistent.context)
                && matches!(
                    spells.node(persistent.node).map(|node| node.kind),
                    Some(EffectNode::Persistent {
                        channelled: true,
                        ..
                    })
                ))
        });
        self.effects.missiles.retain(|missile| {
            !(mine(&missile.context)
                && matches!(
                    spells.node(missile.node).map(|node| node.kind),
                    Some(EffectNode::LaunchMissile {
                        channelled: true,
                        ..
                    })
                ))
        });
        let mut bearers = std::mem::take(&mut self.effect_scratch.bearers);
        bearers.clear();
        self.effects.statuses.retain(|status| {
            let held = mine(&status.context)
                && spells
                    .status(status.status)
                    .is_some_and(|resolved| resolved.spec.channelled);
            if held && bearers.last() != Some(&status.entity) {
                bearers.push(status.entity);
            }
            !held
        });
        for &bearer in &bearers {
            self.refresh_status_modifiers(bearer);
        }
        bearers.clear();
        self.effect_scratch.bearers = bearers;
        if let Some(entity) = self.entities.get_mut(&caster) {
            entity.channel = None;
        }
        self.effect_scratch.channel_ends.push(ChannelEndRecord {
            tick: Tick(self.current_tick),
            caster,
            target: channel.target,
            ability_index: channel.ability_index,
            reason,
        });
        if reason == ChannelEnd::Finished {
            self.re_execute(caster, channel.ability_index, channel.target);
        }
    }

    /// Re-casts a re-executable ability whose channel of `caster` on `target` has just finished
    /// by itself (5.0.14 `Flags ReExecutable`; plan `2026-12-13-sc2-ability-mode-and-slop-gaps`
    /// D-5, Amendment 1): when the channel's `re_executable` is set, no order waits behind it,
    /// and the cast would pass admission's target, energy and readiness checks now, the caster
    /// is given the same cast again as its one order. Its range is the ordinary approach's
    /// (Q0218 U-51), and the next movement phase admits it as any cast and drops it if refused.
    /// Otherwise nothing is given: a refused re-cast is dropped, never held for later (U-46).
    fn re_execute(&mut self, caster: EntityId, ability_index: u8, target: EntityId) {
        if !self
            .channel_spec(caster, ability_index)
            .is_some_and(|spec| spec.re_executable)
        {
            return;
        }
        let Some(entity) = self.entities.get(&caster) else {
            return;
        };
        let Some(arch) = self.catalog.get(entity.unit_type_id).ok() else {
            return;
        };
        let Some(ability) = arch.abilities.get(usize::from(ability_index)) else {
            return;
        };
        let admitted = entity.is_alive()
            && entity.order_queue.is_empty()
            && entity.energy >= ability.energy_cost
            && entity.ability_ready(arch, ability_index)
            && self.cast_target_admitted(entity, ability, ability_index, (None, Some(target)));
        if !admitted {
            return;
        }
        let order = UnitOrder::CastAbility {
            ability_index,
            target_pos: None,
            target_entity: Some(target),
        };
        let issued = self
            .entities
            .get_mut(&caster)
            .map(|entity| entity.issue_order(order, false));
        if let Some(Err(source)) = issued {
            self.report_movement_invariant(MovementInvariant::Admission {
                entity: caster,
                source,
            });
        }
    }

    /// Notes `reason` on the channel of `unit`, if it holds one, for the next pass to end it.
    /// The first cause noted in a tick wins.
    pub(crate) fn note_channel_end(&mut self, unit: EntityId, reason: ChannelEnd) {
        if let Some(channel) = self
            .entities
            .get_mut(&unit)
            .and_then(|entity| entity.channel.as_mut())
        {
            channel.pending_end.get_or_insert(reason);
        }
    }

    /// Admits `UnitOrder::CancelChannel` (plan `2026-12-08-control-spells` D-3): notes
    /// [`ChannelEnd::Cancelled`] on each of `player`'s recipients that channels a cancelable
    /// ability; the pass of this tick ends them. A recipient in an interruptible mode channel
    /// (plan `2026-12-12-sc2-mechanic-gaps` D-5) ends it at once instead, staying in the stance
    /// it was leaving; a mode channel has nothing to tear down. A recipient that is not
    /// channelling, or whose channel is not cancelable, is left exactly as it was.
    ///
    /// # Errors
    /// The selection's own refusal, or [`GameCommandError::NoCancelableChannel`] when no
    /// recipient channels a cancelable ability or an interruptible mode switch.
    pub(crate) fn admit_cancel_channel(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let mut cancelled = 0_usize;
        for &id in recipients {
            if self.interrupt_mode_channel(id) {
                cancelled += 1;
                continue;
            }
            if !self.spell_channel_is_cancelable(id) {
                continue;
            }
            self.note_channel_end(id, ChannelEnd::Cancelled);
            cancelled += 1;
        }
        if cancelled == 0 {
            return Err(GameCommandError::NoCancelableChannel);
        }
        Ok(GameCommandReceipt::Accepted {
            recipients: cancelled,
        })
    }

    /// Whether `unit` holds a channel that `UnitOrder::CancelChannel` ends: a spell channel
    /// whose ability is cancelable (`ChannelSpec::cancelable`), or a mode channel whose
    /// direction is interruptible (`UnitModeSpec::interruptible`, plan
    /// `2026-12-12-sc2-mechanic-gaps` D-5).
    #[must_use]
    pub fn channel_is_cancelable(&self, unit: EntityId) -> bool {
        self.spell_channel_is_cancelable(unit)
            || self.entities.get(&unit).is_some_and(|entity| {
                self.catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|arch| super::mode_switch::mode_channel_interruptible(entity, arch))
            })
    }

    /// Whether `unit` holds a spell channel whose ability is cancelable
    /// (`ChannelSpec::cancelable`).
    fn spell_channel_is_cancelable(&self, unit: EntityId) -> bool {
        self.entities
            .get(&unit)
            .and_then(|entity| entity.channel)
            .and_then(|channel| self.channel_spec(unit, channel.ability_index))
            .is_some_and(|spec| spec.cancelable)
    }
}
