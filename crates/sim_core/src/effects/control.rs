//! Control transfer (plan `2026-12-08-control-spells` D-7: 5.0.14 `Player Caster`, Neural
//! Parasite).
//!
//! # Responsibility
//! Keeps a unit's hashed ownership equal to what its statuses say: while it carries a status
//! whose spec `transfers_control`, it belongs to that status's player and remembers its own
//! owner in `Entity::controlled_from`; when no such status is left, its owner returns. Each
//! change, either way, resets what the unit was doing for the player it leaves, re-derives the
//! life its new owner's upgrades give it, and takes its hangar members with it.
//!
//! # How it fits
//! The engine settles control right after every refresh of a unit's status modifiers
//! (`SimWorld::refresh_status_modifiers`), the one place every insertion and removal of a
//! status passes: an application, an expiry, a `RemoveStatus`, and a channel's teardown, which
//! is also how a unit's death returns it (the reap's channel pass ends the channel whose target
//! died before the reap removes the unit). Every per-tick reader of `Entity::owner` (vision,
//! acquisition, collision, commands, upgrades) then follows the current owner with no change;
//! the supply ledger reads `Entity::supply_owner` instead, so the unit's supply stays with the
//! player who pays for it.
//!
//! # Invariants
//! - `controlled_from` is `Some` exactly while the unit carries a `transfers_control` status of
//!   another player, and the owner is then that status's player.
//! - A second transfer while controlled does nothing: the target filters refuse it (V-10), and
//!   should one land the first controller keeps the unit until every such status is gone.
//! - A hangar unit's launched members have its owner at every tick (`hangar` invariant).

use crate::SimWorld;
use sim_types::{EntityId, PlayerId, SimScalar};

impl SimWorld {
    /// The player a `transfers_control` status of `id` gives it to: the context owner of the
    /// first such status in status-id order, or `None` when it carries none.
    fn controller_of(&self, id: EntityId) -> Option<PlayerId> {
        let spells = self.catalog.spells();
        self.effects
            .statuses_of(id)
            .iter()
            .find(|active| {
                spells
                    .status(active.status)
                    .is_some_and(|status| status.spec.transfers_control)
            })
            .map(|active| active.context.owner)
    }

    /// Brings `id`'s ownership in line with its statuses (module docs): hands it to the player
    /// of a `transfers_control` status it now carries, or returns it to `controlled_from` when
    /// it carries none. Does nothing when ownership already agrees.
    pub(crate) fn settle_control(&mut self, id: EntityId) {
        let controller = self.controller_of(id);
        let Some(entity) = self.entities.get(&id) else {
            return;
        };
        let (owner, from) = (entity.owner, entity.controlled_from);
        match (controller, from) {
            (Some(player), None) if player != owner => {
                self.transfer_control(id, owner, player, Some(owner));
            }
            (None, Some(original)) => self.transfer_control(id, owner, original, None),
            _ => {}
        }
    }

    /// Moves `id` from `from` to `to`, recording `controlled_from`, and with it its hangar's
    /// launched members (D-7, N6); each is reset for its new owner.
    fn transfer_control(
        &mut self,
        id: EntityId,
        from: PlayerId,
        to: PlayerId,
        controlled_from: Option<PlayerId>,
    ) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.owner = to;
            entity.controlled_from = controlled_from;
            // The hangar's target and launch channel were chosen against the player the unit
            // leaves; they end as the hangar phase ends them for a target no longer attackable.
            if let Some(hangar) = entity.hangar.as_mut() {
                hangar.target = None;
                hangar.channel = None;
            }
        }
        self.reset_for_new_owner(id, from, to);
        let mut members = std::mem::take(&mut self.effect_scratch.members);
        members.clear();
        members.extend(
            self.entities
                .values()
                .filter(|unit| unit.hangar_link.is_some_and(|link| link.hangar == id))
                .map(|unit| unit.id),
        );
        for &member in &members {
            if let Some(unit) = self.entities.get_mut(&member) {
                unit.owner = to;
            }
            self.reset_for_new_owner(member, from, to);
        }
        members.clear();
        self.effect_scratch.members = members;
    }

    /// Clears what `id` was doing for `from` as a Stop does, releases its tracked turret
    /// target, and re-derives the life `from`'s upgrades gave it as `to`'s give it (D-7, V-5).
    fn reset_for_new_owner(&mut self, id: EntityId, from: PlayerId, to: PlayerId) {
        self.tracked_targets.release(id);
        let Some(entity) = self.entities.get(&id) else {
            return;
        };
        let bonus = self.catalog.get(entity.unit_type_id).ok().map(|arch| {
            (
                self.effective_max_hp(arch, from),
                self.effective_max_hp(arch, to),
            )
        });
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        entity.stop_for_control_transfer();
        if let Some((before, after)) = bonus {
            rederive_life(entity, before, after);
        }
    }
}

/// Moves `entity`'s life maximum from `before` (the maximum its old owner's upgrades give its
/// archetype) to `after` (its new owner's), as research moves it (`research_upgrade` adds a
/// bonus to the maximum and to the life alike): the life changes by the same amount, kept
/// within the new maximum and, for a living unit, at least the smallest positive life.
fn rederive_life(entity: &mut crate::entity::Entity, before: SimScalar, after: SimScalar) {
    if before == after {
        return;
    }
    let alive = entity.is_alive();
    entity.max_hp = entity.max_hp.saturating_sub(before).saturating_add(after);
    let life = entity
        .hp
        .saturating_sub(before)
        .saturating_add(after)
        .min(entity.max_hp);
    entity.hp = if alive {
        life.max(SimScalar::from_raw(1))
    } else {
        life
    };
}

#[cfg(test)]
mod tests {
    use super::rederive_life;
    use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};

    fn unit(hp: i32, max_hp: i32) -> Result<crate::entity::Entity, &'static str> {
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let mut entity =
            crate::entity::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        entity.hp = SimScalar::from_i32(hp);
        entity.max_hp = SimScalar::from_i32(max_hp);
        Ok(entity)
    }

    /// D-7, V-5: a bonus the new owner lacks leaves the maximum and the life; one it has adds
    /// to both, as research does; equal bonuses change nothing.
    #[test]
    fn life_follows_the_new_owners_bonus() -> Result<(), &'static str> {
        let (base, bonus) = (SimScalar::from_i32(100), SimScalar::from_i32(110));
        let mut entity = unit(90, 110)?;
        rederive_life(&mut entity, bonus, base);
        assert_eq!(
            (entity.hp, entity.max_hp),
            (SimScalar::from_i32(80), SimScalar::from_i32(100))
        );
        rederive_life(&mut entity, base, bonus);
        assert_eq!(
            (entity.hp, entity.max_hp),
            (SimScalar::from_i32(90), SimScalar::from_i32(110))
        );
        rederive_life(&mut entity, bonus, bonus);
        assert_eq!(entity.hp, SimScalar::from_i32(90));
        Ok(())
    }

    /// A living unit that loses a bonus larger than its life keeps the smallest positive life;
    /// the transfer never kills.
    #[test]
    fn losing_a_bonus_never_kills() -> Result<(), &'static str> {
        let mut entity = unit(5, 110)?;
        rederive_life(
            &mut entity,
            SimScalar::from_i32(110),
            SimScalar::from_i32(100),
        );
        assert_eq!(entity.hp, SimScalar::from_raw(1));
        assert_eq!(entity.max_hp, SimScalar::from_i32(100));
        Ok(())
    }
}
