//! Redirected commands of a garrison carrier (plan `2026-12-09-bunker-garrison` D-6, Amendment
//! 2 A2.3).
//!
//! # Responsibility
//! Owns what happens to an Attack, Stop or Stim command that names a carrier whose transport
//! spec has a garrison with the matching redirect flag (5.0.14 `AttackRedirect`, `StopRedirect`,
//! `StimpackRedirect` on the Bunker's card): the carrier is replaced by its passengers that fire
//! from cargo, in boarding order, and each takes the order as a unit outside would, through the
//! paths made for cargo ([`crate::entity::Entity::issue_cargo_order`],
//! `SimWorld::apply_world_overclock`). The command's other recipients go on through the normal
//! dispatch unchanged.
//!
//! # How it fits
//! Phase 1 (`commands.rs`) asks [`SimWorld::redirects_to_cargo`] after its match-state and
//! target checks and hands such a command to [`SimWorld::dispatch_with_cargo`]. Nothing here
//! names a unit or structure: the redirect flags and the passenger rule are catalog data
//! (charter §3.3).
//!
//! # Invariants
//! - Only the commanding player's live carriers redirect, and only to passengers that
//!   [fire from cargo](crate::entity::Entity::fires_from_cargo).
//! - An `AttackTarget` reaches a passenger only if its usable weapon can attack the target
//!   ([`crate::entity::Entity::can_attack`]); never one naming the carrier itself. A point
//!   attack or an attack-move is no redirect: it is admitted as for any unarmed structure.
//! - A redirect records one economy outcome: `Accepted` with the number of passengers that took
//!   the order, or, when none did and the command named nobody else,
//!   [`GameCommandError::NoCapablePassenger`] naming the first carrier, so the feed says why. A
//!   command that also named other units and reached no passenger records nothing, as a plain
//!   order does.
//! - Recipients are gathered into retained buffers of the transport workspace, so a redirect
//!   allocates nothing once they are warm.

use crate::economy::{GameCommandError, GameCommandOutcome, GameCommandReceipt};
use crate::movement::MovementInvariant;
use crate::upgrades::OVERCLOCK_ABILITY_SLUG;
use crate::SimWorld;
use sim_types::{EntityId, GarrisonSpec, PlayerCommand, PlayerId, Tick, UnitOrder};

impl SimWorld {
    /// Whether `spec` passes `order` from its carrier to the passengers: an attack on a unit
    /// with `redirect_attack`, a stop with `redirect_stop`, a stim with `redirect_stim`.
    const fn redirect_flag(spec: GarrisonSpec, order: &UnitOrder) -> bool {
        match order {
            UnitOrder::AttackTarget { .. } => spec.redirect_attack,
            UnitOrder::Stop => spec.redirect_stop,
            UnitOrder::UseStim => spec.redirect_stim,
            _ => false,
        }
    }

    /// Whether `id`, named in `player`'s command of `order`, is a live carrier of that player
    /// whose garrison passes `order` to its passengers. The garrison is the archetype's: no
    /// upgrade adds or removes one (5.0.14 `ModifyTransport` changes slots only).
    fn redirecting_carrier(&self, player: PlayerId, id: EntityId, order: &UnitOrder) -> bool {
        self.entities
            .get(&id)
            .filter(|entity| entity.owner == player && entity.is_alive())
            .and_then(|entity| self.catalog.get(entity.unit_type_id).ok())
            .and_then(|arch| arch.capabilities.transport.as_ref())
            .and_then(|transport| transport.garrison)
            .is_some_and(|garrison| Self::redirect_flag(garrison, order))
    }

    /// Whether `cmd` names a garrison carrier that passes its order to its passengers (D-6).
    /// Only an `AttackTarget`, a `Stop` or a `UseStim` can; any other command costs one match.
    pub(super) fn redirects_to_cargo(&self, cmd: &PlayerCommand) -> bool {
        matches!(
            cmd.order,
            UnitOrder::AttackTarget { .. } | UnitOrder::Stop | UnitOrder::UseStim
        ) && cmd
            .entities
            .iter()
            .any(|&id| self.redirecting_carrier(cmd.player_id, id, &cmd.order))
    }

    /// Dispatches `cmd`, which names at least one redirecting carrier
    /// ([`Self::redirects_to_cargo`]): its other recipients go through the normal dispatch as a
    /// command of their own, then each carrier's passengers take the order, and the redirect
    /// records its outcome (module invariants).
    pub(super) fn dispatch_with_cargo(&mut self, command_index: usize, cmd: &PlayerCommand) {
        let mut others = std::mem::take(&mut self.transport.redirect_others);
        let mut passengers = std::mem::take(&mut self.transport.redirect_passengers);
        let mut aboard = std::mem::take(&mut self.transport.redirect_aboard);
        others.clear();
        passengers.clear();
        let mut first_carrier = None;
        for &id in &cmd.entities {
            if !self.redirecting_carrier(cmd.player_id, id, &cmd.order) {
                others.push(id);
                continue;
            }
            first_carrier.get_or_insert(id);
            self.collect_passengers_in_load_order(id, &mut aboard);
            passengers.extend(aboard.iter().copied().filter(|&passenger| {
                self.entities
                    .get(&passenger)
                    .is_some_and(crate::entity::Entity::fires_from_cargo)
                    && Self::passenger_target_allowed(&cmd.order, id)
            }));
        }
        let named_others = !others.is_empty();
        if named_others {
            let rest = PlayerCommand {
                player_id: cmd.player_id,
                entities: others,
                order: cmd.order.clone(),
                queue: cmd.queue,
            };
            self.dispatch_admitted(command_index, &rest);
            others = rest.entities;
        }
        let taken = self.issue_to_passengers(cmd, &passengers);
        if let Some(carrier) = first_carrier {
            let result = if taken > 0 {
                Some(Ok(GameCommandReceipt::Accepted { recipients: taken }))
            } else if named_others {
                None
            } else {
                Some(Err(GameCommandError::NoCapablePassenger(carrier)))
            };
            if let Some(result) = result {
                self.economy.outcomes.push(GameCommandOutcome {
                    tick: Tick(self.current_tick),
                    command_index,
                    player: cmd.player_id,
                    result,
                });
            }
        }
        self.transport.redirect_others = others;
        self.transport.redirect_passengers = passengers;
        self.transport.redirect_aboard = aboard;
    }

    /// Whether `player`'s carrier `carrier` passes `order` to a passenger that would take it:
    /// the rule of [`Self::dispatch_with_cargo`], read-only, so the client's admission and
    /// card share it (plan `2026-12-09-bunker-garrison` D-6, D-12). False for anything that is
    /// no redirecting carrier of `player`.
    #[must_use]
    pub fn cargo_takes_order(
        &self,
        player: PlayerId,
        carrier: EntityId,
        order: &UnitOrder,
    ) -> bool {
        self.redirecting_carrier(player, carrier, order)
            && Self::passenger_target_allowed(order, carrier)
            && self.entities.values().any(|passenger| {
                passenger.transport_carrier() == Some(carrier)
                    && passenger.fires_from_cargo()
                    && match order {
                        UnitOrder::UseStim => self.can_stim(passenger),
                        _ => self.takes_order(player, passenger.id, order),
                    }
            })
    }

    /// Whether `player`'s carrier `carrier` passes an attack on a unit to a passenger able to
    /// make one, whatever the unit: the client's A mode lives while one is selected (D-12).
    #[must_use]
    pub fn cargo_is_armed(&self, player: PlayerId, carrier: EntityId) -> bool {
        let attack = UnitOrder::AttackTarget {
            target: carrier,
            origin: sim_types::AttackOrigin::Explicit,
        };
        self.redirecting_carrier(player, carrier, &attack)
            && self.entities.values().any(|passenger| {
                passenger.transport_carrier() == Some(carrier)
                    && passenger.fires_from_cargo()
                    && self
                        .catalog
                        .get(passenger.unit_type_id)
                        .is_ok_and(|arch| Self::usable_attack(passenger, arch))
            })
    }

    /// Whether `passenger`, of archetype `arch`, has Attack in its settled stance and a weapon
    /// it may fire on some plane.
    fn usable_attack(passenger: &crate::entity::Entity, arch: &crate::UnitArchetype) -> bool {
        passenger.settled_attack_command(arch) == sim_types::AttackCommand::Attack
            && [sim_types::MoverType::Ground, sim_types::MoverType::Air]
                .into_iter()
                .any(|plane| {
                    arch.weapon_in_stance(plane, passenger.stance_weapons(arch))
                        .is_some_and(|weapon| passenger.weapon_usable(weapon))
                })
    }

    /// Whether `passenger` can stim now: its archetype has an overclock its owner has unlocked,
    /// and it has the life to pay for it (the client's `can_overclock` rule).
    fn can_stim(&self, passenger: &crate::entity::Entity) -> bool {
        self.catalog.get(passenger.unit_type_id).is_ok_and(|arch| {
            arch.overclock
                .is_some_and(|spec| passenger.can_pay_overclock(&spec))
                && self.is_ability_unlocked(arch, passenger.owner, OVERCLOCK_ABILITY_SLUG)
        })
    }

    /// Whether a redirected `order` of carrier `carrier` may reach its passengers at all: an
    /// attack on the carrier itself reaches none (the Bunker cannot be its own target).
    fn passenger_target_allowed(order: &UnitOrder, carrier: EntityId) -> bool {
        !matches!(order, UnitOrder::AttackTarget { target, .. } if *target == carrier)
    }

    /// Gives `cmd`'s order to each of `passengers` that takes it, in order; returns how many
    /// took it. An attack reaches a passenger whose usable weapon can attack the target, a stop
    /// every passenger, a stim every passenger whose archetype has an overclock its owner has
    /// unlocked and that can pay for it.
    fn issue_to_passengers(&mut self, cmd: &PlayerCommand, passengers: &[EntityId]) -> usize {
        let mut taken = 0_usize;
        for &id in passengers {
            let took = match cmd.order {
                UnitOrder::UseStim => self.stim_passenger(id),
                UnitOrder::AttackTarget { .. } | UnitOrder::Stop => {
                    self.takes_order(cmd.player_id, id, &cmd.order)
                        && self.commit_cargo_order(id, cmd)
                }
                _ => false,
            };
            taken += usize::from(took);
        }
        taken
    }

    /// Commits `cmd`'s order to passenger `id`: a stop or attack replaces its orders, target and
    /// weapon target (it re-acquires from the carrier next tick) unless `cmd` is queued. Forgets
    /// the turret's tracked enemy as any replacing command does.
    fn commit_cargo_order(&mut self, id: EntityId, cmd: &PlayerCommand) -> bool {
        let Some(entity) = self.entities.get_mut(&id) else {
            return false;
        };
        let replaces = !cmd.queue || entity.order_queue.is_empty();
        let took = entity.issue_cargo_order(cmd.order.clone(), cmd.queue);
        if took && replaces {
            self.tracked_targets.release(id);
        }
        took
    }

    /// Stims passenger `id` through the world's overclock (Amendment 2, A2.3); returns whether
    /// it took the stim.
    fn stim_passenger(&mut self, id: EntityId) -> bool {
        let Some(actor) = self.entities.get(&id) else {
            return false;
        };
        let Ok(arch) = self.catalog.get(actor.unit_type_id) else {
            self.report_movement_invariant(MovementInvariant::MissingArchetype(id));
            return false;
        };
        let Some(spec) = arch
            .overclock
            .filter(|_| self.is_ability_unlocked(arch, actor.owner, OVERCLOCK_ABILITY_SLUG))
        else {
            return false;
        };
        match self.apply_world_overclock(id, spec) {
            Ok(applied) => applied,
            Err(source) => {
                self.report_movement_invariant(source);
                false
            }
        }
    }
}
