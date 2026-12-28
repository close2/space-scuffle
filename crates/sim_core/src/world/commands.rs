//! Tick phase 1: player commands.
//!
//! # Responsibility
//! Dispatches each command of a [`TickBundle`] to the subsystem that admits it (economy,
//! movement, production and research, stim, ability casts, plain orders) and records one
//! outcome per command where that subsystem reports outcomes.
//!
//! # How it fits
//! The first phase of `step_into`; the public `process_commands` validates transport links once
//! and runs the same dispatch for direct phase callers.
//!
//! # Invariants
//! - Commands are handled in bundle order, and each command's outcome carries its index in the
//!   bundle.
//! - No command writes carrier links, so one transport validation covers the whole phase.
//! - No command reaches a unit inside a structure (plan `2026-11-24-hidden-harvesters` D-8,
//!   Q0108's default (a)): such a recipient is dropped from the command, and a command left with
//!   no recipient is refused with `GameCommandError::HousedRecipient`.
//! - No command reaches a unit whose archetype is not `selectable`, and no order names a target
//!   whose archetype is not `order_targetable` (plan `2026-11-28-carrier-interceptors` D-8): the
//!   first is dropped like a housed unit (`GameCommandError::UnselectableRecipient` when none is
//!   left), the second refused with `GameCommandError::UntargetableTarget`.
//! - A morphing unit takes only `CancelMorph`, and, while its morph lets it walk, a move, a
//!   follow or a stop (plan `2026-12-02-morphs-larva-warpin-power` D-5); it is dropped from any
//!   other command like a housed unit (`GameCommandError::MorphingRecipient` when none is left).
//! - A unit warping in takes no command (plan `2026-12-02-morphs-larva-warpin-power` D-13): it is
//!   dropped like a housed unit (`GameCommandError::WarpingRecipient` when none is left).
//! - An Attack, Stop or Stim command naming a garrison carrier whose spec redirects it reaches
//!   the carrier's passengers instead (plan `2026-12-09-bunker-garrison` D-6;
//!   `garrison_orders.rs`); its other recipients are dispatched as here.
//! - A unit whose archetype takes only morph orders (`ArchetypeCapabilities::morph_orders_only`,
//!   B-298: the larva) takes only `Morph` and `CancelMorph`: it is dropped from any other
//!   command like a housed unit (`GameCommandError::MorphOrdersOnlyRecipient` when none is
//!   left). The larva's own wander is admitted by the larva phase directly, never as a command.
//! - A unit under an `uncommandable` status (plan `2026-12-08-control-spells` D-6: Graviton
//!   Beam's target) takes no command: it is dropped like a housed unit
//!   (`GameCommandError::Uncommandable` when none is left).
//! - A unit under a `suppress_transport` or `suppress_morph` status (D-7: Neural Parasite's
//!   target) is dropped from the transport, or the morph, warp-in, construction, training and
//!   research commands it suppresses (`GameCommandError::SuppressedOrder` when none is left).

use crate::economy::{GameCommandError, GameCommandOutcome};
use crate::movement::{MovementInvariant, MovementOutcome};
use crate::upgrades::OVERCLOCK_ABILITY_SLUG;
use crate::weapon_timing::SimulationDiagnostic;
use crate::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilityTargetKind, EntityId, PlayerCommand, PlayerId, SimVec2, Tick,
    TickBundle, UnitOrder,
};

impl SimWorld {
    /// Phase 1: Process scheduled player input commands.
    pub fn process_commands(&mut self, input: &TickBundle) {
        if let Err(source) = self.validate_transport_links() {
            self.report_transport_invariant(source);
            return;
        }
        self.process_commands_prevalidated(input);
    }

    // Normal step or public dispatcher validated once. No command writes carrier links.
    pub(super) fn process_commands_prevalidated(&mut self, input: &TickBundle) {
        for (command_index, cmd) in input.commands.iter().enumerate() {
            self.dispatch_command(command_index, cmd);
        }
    }

    /// Routes one command to the subsystem that admits it, recording its outcome there.
    fn dispatch_command(&mut self, command_index: usize, cmd: &PlayerCommand) {
        if let Some(error) = self.closed_command_error(cmd) {
            self.economy.outcomes.push(GameCommandOutcome {
                tick: Tick(self.current_tick),
                command_index,
                player: cmd.player_id,
                result: Err(error),
            });
            return;
        }
        if cmd.order == UnitOrder::Surrender {
            let result = self.surrender(cmd.player_id);
            self.economy.outcomes.push(GameCommandOutcome {
                tick: Tick(self.current_tick),
                command_index,
                player: cmd.player_id,
                result,
            });
            return;
        }
        if let Some(error) = self
            .untargetable_order_error(cmd)
            .or_else(|| self.occupied_salvage_error(cmd))
        {
            self.economy.outcomes.push(GameCommandOutcome {
                tick: Tick(self.current_tick),
                command_index,
                player: cmd.player_id,
                result: Err(error),
            });
            return;
        }
        if self.redirects_to_cargo(cmd) {
            self.dispatch_with_cargo(command_index, cmd);
            return;
        }
        self.dispatch_admitted(command_index, cmd);
    }

    /// Dispatches a command that passed the match-state and target checks and names no
    /// redirecting garrison carrier (or only its other recipients, `garrison_orders.rs`):
    /// forgets the tracked enemies it replaces, drops the recipients no order reaches, and
    /// routes it.
    pub(super) fn dispatch_admitted(&mut self, command_index: usize, cmd: &PlayerCommand) {
        self.release_tracking_for(cmd);
        if cmd
            .entities
            .iter()
            .any(|id| self.is_dropped_recipient(*id, &cmd.order))
        {
            self.dispatch_without_housed(command_index, cmd);
            return;
        }
        self.route_command(command_index, cmd);
    }

    /// The refusal of an order whose target entity cannot be the target of a player's order
    /// (plan `2026-11-28-carrier-interceptors` D-8): an attack, a follow, a load or a targeted
    /// cast at a unit whose archetype is not `order_targetable`. Automatic targeting does not
    /// read the flag.
    fn untargetable_order_error(&self, cmd: &PlayerCommand) -> Option<GameCommandError> {
        let (UnitOrder::AttackTarget { target, .. }
        | UnitOrder::Follow { target, .. }
        | UnitOrder::Load { carrier: target }
        | UnitOrder::LoadUnit { passenger: target }
        | UnitOrder::CastAbility {
            target_entity: Some(target),
            ..
        }) = cmd.order
        else {
            return None;
        };
        let entity = self.entities.get(&target)?;
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        (!arch.order_targetable).then_some(GameCommandError::UntargetableTarget(target))
    }

    /// The refusal of a cast of a `Salvage` ability every recipient of which carries cargo
    /// (plan `2026-12-12-sc2-mechanic-gaps` D-1; 5.0.14 `HasNoCargo`, G3, G4), naming the first
    /// such recipient. A command with any other recipient is routed; `admit_cast` refuses each
    /// occupied structure on its own.
    fn occupied_salvage_error(&self, cmd: &PlayerCommand) -> Option<GameCommandError> {
        let UnitOrder::CastAbility { ability_index, .. } = cmd.order else {
            return None;
        };
        let occupied_salvager = |id: EntityId| {
            let salvager = self.entities.get(&id).is_some_and(|entity| {
                self.catalog.get(entity.unit_type_id).is_ok_and(|arch| {
                    arch.abilities
                        .get(usize::from(ability_index))
                        .is_some_and(|ability| {
                            matches!(ability.effect, AbilityEffectSpec::Salvage(_))
                        })
                })
            });
            salvager && self.carries_cargo(id)
        };
        let first = *cmd.entities.first()?;
        cmd.entities
            .iter()
            .all(|&id| occupied_salvager(id))
            .then_some(GameCommandError::CarrierOccupied(first))
    }

    /// Whether `id` is dropped from a command of `order` that names it: a unit inside a
    /// structure (plan `2026-11-24-hidden-harvesters` D-8) or inside the foundation it became
    /// (plan `2026-12-10-faction-construction` D-4), a unit whose archetype is not
    /// `selectable` (plan `2026-11-28-carrier-interceptors` D-8), a morphing unit the order
    /// does not reach ([`Self::morph_refuses`]), a unit warping in, which no order reaches
    /// (plan `2026-12-02-morphs-larva-warpin-power` D-13), a unit forming from a merge, which no
    /// order reaches either (plan `2026-12-15-hellbat-archon-battlecruiser` D-5), a unit that takes only morph
    /// orders and `order` is none ([`Self::morph_orders_refuse`], B-298), a unit under an
    /// `uncommandable` status (plan `2026-12-08-control-spells` D-6), or a salvaging structure
    /// (plan `2026-12-12-sc2-mechanic-gaps` D-1).
    fn is_dropped_recipient(&self, id: EntityId, order: &UnitOrder) -> bool {
        self.entities.get(&id).is_some_and(|entity| {
            entity.is_housed()
                || entity.is_inside_foundation()
                || entity.is_salvaging()
                || entity.status_modifiers().uncommandable
                || Self::status_suppresses(entity, order)
                || Self::morph_refuses(entity, order)
                || entity.is_warping()
                || entity.merging_remaining().is_some()
                || self.finish_refuses(entity)
                || self.morph_orders_refuse(entity, order)
                || self
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|arch| !arch.selectable)
        })
    }

    /// Whether an uninterruptible cast's finish holds `entity`, so no order reaches it (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-8).
    fn finish_refuses(&self, entity: &crate::entity::Entity) -> bool {
        self.catalog
            .get(entity.unit_type_id)
            .is_ok_and(|arch| entity.finish_refuses_orders(arch))
    }

    /// Whether a status of `entity` keeps it from `order` (plan `2026-12-08-control-spells`
    /// D-7): `suppress_transport` from loading or unloading as a transport, `suppress_morph`
    /// from a morph, a warp-in, a construction, training or research. Boarding is the
    /// passenger's `suppress_boarding`, read where it boards.
    fn status_suppresses(entity: &crate::entity::Entity, order: &UnitOrder) -> bool {
        let modifiers = entity.status_modifiers();
        let transport = matches!(
            order,
            UnitOrder::LoadUnit { .. }
                | UnitOrder::LoadAll
                | UnitOrder::UnloadAll
                | UnitOrder::UnloadAt { .. }
        );
        let morph = matches!(
            order,
            UnitOrder::Morph { .. }
                | UnitOrder::WarpIn { .. }
                | UnitOrder::Build { .. }
                | UnitOrder::Construct { .. }
                | UnitOrder::Produce { .. }
                | UnitOrder::Research { .. }
        );
        (transport && modifiers.suppress_transport) || (morph && modifiers.suppress_morph)
    }

    /// Whether `entity`'s archetype takes only morph orders
    /// (`ArchetypeCapabilities::morph_orders_only`, B-298) and `order` is neither a `Morph` nor
    /// a `CancelMorph`. 5.0.14's larva has `LarvaTrain` alone (Liquipedia *Larva (`LotV`)*:
    /// "Larvae cannot be directly controlled"); its wander is the larva phase's, not an order.
    fn morph_orders_refuse(&self, entity: &crate::entity::Entity, order: &UnitOrder) -> bool {
        !matches!(order, UnitOrder::Morph { .. } | UnitOrder::CancelMorph)
            && self
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(|arch| arch.capabilities.morph_orders_only)
    }

    /// Whether `entity` is morphing and `order` does not reach it (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-5): only a `CancelMorph` reaches a morphing unit,
    /// and a move, a follow or a stop one whose morph lets it walk (5.0.14: the Brood Lord's
    /// cocoon enables move and stop). Morph admission leaves exactly such a unit mobile.
    fn morph_refuses(entity: &crate::entity::Entity, order: &UnitOrder) -> bool {
        if !entity.is_morphing() {
            return false;
        }
        match order {
            UnitOrder::CancelMorph => false,
            UnitOrder::Move { .. } | UnitOrder::Follow { .. } | UnitOrder::Stop => {
                entity.is_immobile
            }
            _ => true,
        }
    }

    /// Forgets the tracked enemy of every recipient of `cmd` whose orders it replaces: a unit of
    /// the commanding player, under an immediate command or a queued one onto an empty queue
    /// (plan `2026-11-26-turret-tracking-weapon` D-2, Amendment 1). Acquisition chooses anew
    /// before the combat phase reads the table, so this only keeps the hashed table in step with
    /// the orders, as the weapon's own target is.
    fn release_tracking_for(&mut self, cmd: &PlayerCommand) {
        if self.tracked_targets.is_empty() {
            return;
        }
        for id in &cmd.entities {
            let replaces = self.entities.get(id).is_some_and(|entity| {
                entity.owner == cmd.player_id && (!cmd.queue || !entity.queues_behind())
            });
            if replaces {
                self.tracked_targets.release(*id);
            }
        }
    }

    /// Whether `id` is a unit inside a structure, gathering (plan `2026-11-24-hidden-harvesters`
    /// D-3).
    fn is_housed_unit(&self, id: EntityId) -> bool {
        self.entities
            .get(&id)
            .is_some_and(crate::entity::Entity::is_housed)
    }

    /// Dispatches `cmd` without its housed recipients: no order reaches a unit while it is inside
    /// a structure (plan `2026-11-24-hidden-harvesters` D-8, Q0108's default (a)), whether the
    /// command is immediate or queued, so the unit's gather runs its time. The command reaches
    /// the others; with no other recipient it is refused with
    /// [`GameCommandError::HousedRecipient`] naming the first housed one.
    ///
    /// The client sends no order to a housed unit, but a unit may go inside between the frame
    /// a command was given and the tick that runs it; dropping the unit rather than refusing the
    /// whole command keeps a group order from failing on that race.
    // PERFORMANCE RATIONALE:
    // Why: A command's recipients are borrowed from the tick bundle and cannot be edited there.
    // What: A command that names a housed unit is rebuilt once without it.
    // Trade-off: One allocation for such a command, rare and outside the steady state; a
    //            command naming no housed unit is routed as it is.
    fn dispatch_without_housed(&mut self, command_index: usize, cmd: &PlayerCommand) {
        let entities: Vec<EntityId> = cmd
            .entities
            .iter()
            .copied()
            .filter(|id| !self.is_dropped_recipient(*id, &cmd.order))
            .collect();
        if entities.is_empty() {
            if let Some(&first) = cmd.entities.first() {
                let morphing = self
                    .entities
                    .get(&first)
                    .is_some_and(|entity| Self::morph_refuses(entity, &cmd.order));
                let warping = self
                    .entities
                    .get(&first)
                    .is_some_and(crate::entity::Entity::is_warping);
                let morph_orders_only = self
                    .entities
                    .get(&first)
                    .is_some_and(|entity| self.morph_orders_refuse(entity, &cmd.order));
                let uncommandable = self.entities.get(&first).is_some_and(|entity| {
                    entity.status_modifiers().uncommandable || self.finish_refuses(entity)
                });
                let suppressed = self
                    .entities
                    .get(&first)
                    .is_some_and(|entity| Self::status_suppresses(entity, &cmd.order));
                let forming = self
                    .entities
                    .get(&first)
                    .is_some_and(|entity| entity.merging_remaining().is_some());
                let salvaging = self
                    .entities
                    .get(&first)
                    .is_some_and(crate::entity::Entity::is_salvaging);
                let error = if self.is_housed_unit(first) {
                    GameCommandError::HousedRecipient(first)
                } else if salvaging {
                    GameCommandError::Salvaging(first)
                } else if uncommandable {
                    GameCommandError::Uncommandable(first)
                } else if suppressed {
                    GameCommandError::SuppressedOrder(first)
                } else if warping {
                    GameCommandError::WarpingRecipient(first)
                } else if forming {
                    GameCommandError::FormingRecipient(first)
                } else if morphing {
                    GameCommandError::MorphingRecipient(first)
                } else if morph_orders_only {
                    GameCommandError::MorphOrdersOnlyRecipient(first)
                } else {
                    GameCommandError::UnselectableRecipient(first)
                };
                self.economy.outcomes.push(GameCommandOutcome {
                    tick: Tick(self.current_tick),
                    command_index,
                    player: cmd.player_id,
                    result: Err(error),
                });
            }
            return;
        }
        let admitted = PlayerCommand {
            player_id: cmd.player_id,
            entities,
            order: cmd.order.clone(),
            queue: cmd.queue,
        };
        self.route_command(command_index, &admitted);
    }

    /// Routes a command whose recipients are all outside structures to the subsystem that
    /// admits it.
    fn route_command(&mut self, command_index: usize, cmd: &PlayerCommand) {
        // A command that replaces a merging unit's orders cancels its half (plan
        // `2026-12-15-hellbat-archon-battlecruiser` D-5).
        self.cancel_merge_halves(&cmd.entities, &cmd.order, cmd.queue);
        // And ends a cast's prep that its ability lets an order interrupt (plan D-7).
        self.cancel_interruptible_preps(&cmd.entities, &cmd.order, cmd.queue);
        if Self::interrupts_mode_channel(&cmd.order) {
            self.interrupt_for_order(cmd);
        }
        if matches!(
            cmd.order,
            UnitOrder::Build { .. }
                | UnitOrder::Construct { .. }
                | UnitOrder::CancelConstruction
                | UnitOrder::Harvest { .. }
                | UnitOrder::ReturnCargo
                | UnitOrder::CancelProduction { .. }
                | UnitOrder::Load { .. }
                | UnitOrder::UnloadAll
                | UnitOrder::UnloadAt { .. }
                | UnitOrder::LoadUnit { .. }
                | UnitOrder::LoadAll
                | UnitOrder::SetRally { .. }
                | UnitOrder::HangarBuild
                | UnitOrder::HangarCancelLast
                | UnitOrder::SetHangarAutoBuild { .. }
                | UnitOrder::SetCreepGeneration { .. }
                | UnitOrder::Morph { .. }
                | UnitOrder::CancelMorph
                | UnitOrder::WarpIn { .. }
                | UnitOrder::SetAutocast { .. }
                | UnitOrder::CancelChannel
                | UnitOrder::Merge { .. }
        ) {
            self.dispatch_game_command(command_index, cmd);
            return;
        }
        if matches!(
            cmd.order,
            UnitOrder::Move { .. } | UnitOrder::AttackMove { .. } | UnitOrder::Follow { .. }
        ) {
            self.dispatch_movement(command_index, cmd);
            return;
        }
        if let UnitOrder::Produce { .. } | UnitOrder::Research { .. } = cmd.order {
            self.dispatch_production(command_index, cmd);
            return;
        }
        if cmd.player_id.slot().is_none() {
            return;
        }

        match &cmd.order {
            UnitOrder::UseStim => self.apply_stim(cmd),
            UnitOrder::CastAbility {
                ability_index,
                target_pos,
                target_entity,
            } => self.dispatch_cast(
                command_index,
                cmd,
                *ability_index,
                (*target_pos, *target_entity),
            ),
            UnitOrder::SwitchMode {
                ability_index,
                direction,
                target,
            } => self.dispatch_switch(command_index, cmd, *ability_index, *direction, *target),
            _ => self.issue_plain_order(cmd),
        }
    }

    /// Whether a non-queued `order` ends an interruptible mode channel of the unit it is given
    /// to before it is admitted (plan `2026-12-12-sc2-mechanic-gaps` D-5, Q0216 U-40): the
    /// orders that replace a unit's own orders. A switch is judged by `dispatch_switch` (a
    /// switch back ends the channel, evidence F-W1), `CancelChannel` by its own admission, and
    /// the orders a unit gives as a producer, carrier or caster of a transient effect (stim,
    /// rally, production, autocast, unloading) leave its orders alone.
    const fn interrupts_mode_channel(order: &UnitOrder) -> bool {
        matches!(
            order,
            UnitOrder::Move { .. }
                | UnitOrder::AttackMove { .. }
                | UnitOrder::Follow { .. }
                | UnitOrder::Stop
                | UnitOrder::HoldPosition
                | UnitOrder::AttackTarget { .. }
                | UnitOrder::CastAbility { .. }
                | UnitOrder::Build { .. }
                | UnitOrder::Construct { .. }
                | UnitOrder::Harvest { .. }
                | UnitOrder::ReturnCargo
                | UnitOrder::Load { .. }
                | UnitOrder::Morph { .. }
        )
    }

    /// Why no command of this player is admitted any more, if that is the case.
    fn closed_command_error(&self, cmd: &PlayerCommand) -> Option<GameCommandError> {
        if self.match_state.result.is_over() {
            Some(GameCommandError::MatchOver)
        } else if self.match_state.is_defeated(cmd.player_id) {
            Some(GameCommandError::PlayerDefeated(cmd.player_id))
        } else {
            None
        }
    }

    /// Admits a construction, harvest, cancellation, transport, rally or hangar command through
    /// the economy.
    fn dispatch_game_command(&mut self, command_index: usize, cmd: &PlayerCommand) {
        let result = self.admit_game_command(cmd);
        if let Err(GameCommandError::Invariant(source)) = &result {
            self.report_production_failure(source.clone());
        }
        self.economy.outcomes.push(GameCommandOutcome {
            tick: Tick(self.current_tick),
            command_index,
            player: cmd.player_id,
            result,
        });
    }

    /// Admits a move, an attack-move or a follow through movement admission.
    fn dispatch_movement(&mut self, command_index: usize, cmd: &PlayerCommand) {
        let result = self.admit_movement_order(cmd.player_id, &cmd.entities, &cmd.order, cmd.queue);
        self.movement.outcomes.push(MovementOutcome {
            tick: Tick(self.current_tick),
            command_index,
            player: cmd.player_id,
            result,
        });
    }

    /// Queues a unit or a research job; any other order is not a production command.
    fn dispatch_production(&mut self, command_index: usize, cmd: &PlayerCommand) {
        let result = match cmd.order {
            UnitOrder::Research { upgrade } => {
                self.queue_research_prevalidated(cmd.player_id, &cmd.entities, upgrade)
            }
            UnitOrder::Produce { unit_type } => {
                self.queue_production_prevalidated(cmd.player_id, &cmd.entities, unit_type)
            }
            _ => return,
        };
        self.production
            .outcomes
            .push(crate::production::ProductionOutcome {
                tick: Tick(self.current_tick),
                command_index,
                player: cmd.player_id,
                result,
            });
    }

    /// Overclocks every commanded unit of the player whose archetype has an unlocked overclock.
    fn apply_stim(&mut self, cmd: &PlayerCommand) {
        for &ent_id in &cmd.entities {
            let Some(actor) = self
                .entities
                .get(&ent_id)
                .filter(|e| e.owner == cmd.player_id)
            else {
                continue;
            };
            let spec = if let Ok(arch) = self.catalog.get(actor.unit_type_id) {
                arch.overclock
                    .filter(|_| self.is_ability_unlocked(arch, actor.owner, OVERCLOCK_ABILITY_SLUG))
            } else {
                self.report_movement_invariant(MovementInvariant::MissingArchetype(ent_id));
                continue;
            };
            if let Some(spec) = spec {
                if let Err(source) = self.apply_world_overclock(ent_id, spec) {
                    self.report_movement_invariant(source);
                }
            }
        }
    }

    /// Casts now, or queues the cast behind a busy unit's orders when the command is queued.
    ///
    /// An effect-tree ability goes through the cast pipeline instead
    /// ([`Self::order_effect_cast`]); a non-queued single-caster one, or an effect tree run on its
    /// caster, reaches only the unit [`Self::pick_single_caster`] picks, and the others keep their
    /// orders (plan `2026-11-10-spellcaster-mechanics` D-7.6).
    fn dispatch_cast(
        &mut self,
        command_index: usize,
        cmd: &PlayerCommand,
        ability_index: u8,
        (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
    ) {
        // A mode toggle is switched only by a directional `SwitchMode` order (plan
        // `2026-12-08-liberator-defender-viking-landing` D-1): its recipients take nothing, and a
        // command that reaches no other recipient is refused.
        if cmd
            .entities
            .iter()
            .all(|&id| self.is_mode_switch(id, ability_index))
        {
            if !cmd.entities.is_empty() {
                self.refuse_mode_command(
                    command_index,
                    cmd,
                    crate::world::mode_switch::ModeRejection::UseSwitchMode,
                );
            }
            return;
        }
        let picked = if cmd.queue {
            None
        } else {
            self.pick_single_caster(cmd, ability_index, target_pos, target_entity)
        };
        for &ent_id in &cmd.entities {
            if self.is_mode_switch(ent_id, ability_index) {
                continue;
            }
            if self.is_targeted_cast_ability(ent_id, ability_index) {
                let single = self.is_single_caster_ability(ent_id, ability_index);
                if cmd.queue || !single || picked == Some(ent_id) {
                    self.order_effect_cast(cmd, ent_id, ability_index, target_pos, target_entity);
                }
                continue;
            }
            if !cmd.queue
                && picked != Some(ent_id)
                && self.is_single_self_effect(ent_id, ability_index)
            {
                continue;
            }
            if let Some(ent) = self.entities.get_mut(&ent_id) {
                if ent.owner == cmd.player_id {
                    if cmd.queue && ent.queues_behind() {
                        if let Err(source) = ent.issue_order(cmd.order.clone(), true) {
                            self.tick_diagnostics
                                .push(SimulationDiagnostic::MovementInvariant {
                                    tick: Tick(self.current_tick),
                                    source: MovementInvariant::Admission {
                                        entity: ent_id,
                                        source,
                                    },
                                });
                        }
                    } else if self.defers_unfaced_teleport(ent_id, ability_index, target_pos) {
                        // A teleport whose caster does not face its point turns first, in the
                        // movement phase (plan `2026-12-14-cast-facing` Amendment 1).
                    } else if self.execute_ability_prevalidated(
                        ent_id,
                        ability_index,
                        target_pos,
                        target_entity,
                    ) && self.is_mode_toggle(ent_id, ability_index)
                    {
                        if let Some(ent) = self.entities.get_mut(&ent_id) {
                            ent.replace_orders_after_mode_switch();
                        }
                    }
                }
            }
        }
    }

    /// Gives `ent_id` the order to cast a targeted ability, an effect tree or a placed structure
    /// (plan `2026-11-10-spellcaster-mechanics` D-7): nothing happens unless the unit would
    /// accept the order; a caster that cannot walk casts at once and takes no order, except
    /// that a healer keeps the cast as its order while it restores; a queued
    /// command joins a busy unit's queue; otherwise the order replaces the unit's orders and
    /// the cast runs at once if the unit stands in range and is free to act. Else movement
    /// walks it into range and casts there (`cast_approach_goal`).
    fn order_effect_cast(
        &mut self,
        cmd: &PlayerCommand,
        ent_id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) {
        let owned = self
            .entities
            .get(&ent_id)
            .is_some_and(|ent| ent.owner == cmd.player_id);
        if !owned || !self.would_accept_cast_order(ent_id, ability_index, target_pos, target_entity)
        {
            return;
        }
        let immobile = self.is_immobile_caster(ent_id);
        // The target of a healer that cannot walk: its cast stays its order while it restores
        // (`world/healing.rs`), and replaces the one before, queued or not.
        let healed_in_place = target_entity.filter(|_| {
            immobile
                && self
                    .entities
                    .get(&ent_id)
                    .and_then(|ent| self.cast_ability(ent, ability_index))
                    .is_some_and(|ability| ability.effect.healer().is_some())
        });
        if immobile && healed_in_place.is_none() {
            // A caster that cannot walk takes no order: it casts now, in range by its admission
            // (plan `2026-12-02-creep` D-10: the Creep Tumor's spawn), or not at all.
            if !self.execute_ability_prevalidated(ent_id, ability_index, target_pos, target_entity)
            {
                self.report_refused_placement(ent_id, ability_index, target_pos);
            }
            return;
        }
        let Some(ent) = self.entities.get_mut(&ent_id) else {
            return;
        };
        let queued = cmd.queue && ent.queues_behind() && healed_in_place.is_none();
        if let Err(source) = ent.issue_order(cmd.order.clone(), queued) {
            self.tick_diagnostics
                .push(SimulationDiagnostic::MovementInvariant {
                    tick: Tick(self.current_tick),
                    source: MovementInvariant::Admission {
                        entity: ent_id,
                        source,
                    },
                });
            return;
        }
        if let Some(target) = healed_in_place {
            self.heal_in_place(ent_id, ability_index, target);
            return;
        }
        if queued {
            return;
        }
        // A caster that would glide for the cast leaves it to the movement phase of this tick
        // (plan `2026-12-07-ability-no-deceleration` D-3, as built).
        let ability = self
            .entities
            .get(&ent_id)
            .and_then(|ent| self.cast_ability(ent, ability_index));
        // A caster that does not yet face its target leaves the cast to the movement phase of
        // this tick too, which turns it (plan `2026-12-14-cast-facing` D-2).
        let at_once = match ability {
            Some(ability) => self.casts_at_once(ent_id, ability).map(|at_once| {
                at_once && self.faces_cast_now(ent_id, ability_index, (target_pos, target_entity))
            }),
            None => Ok(true),
        };
        match at_once {
            Ok(false) => {}
            Ok(true) => {
                if self.execute_ability_prevalidated(
                    ent_id,
                    ability_index,
                    target_pos,
                    target_entity,
                ) {
                    if let Some(ent) = self.entities.get_mut(&ent_id) {
                        // A committed healing keeps its order (plan
                        // `2026-12-16-heal-and-repair` D-4).
                        ent.complete_cast_order();
                    }
                }
            }
            Err(source) => self
                .tick_diagnostics
                .push(SimulationDiagnostic::MovementInvariant {
                    tick: Tick(self.current_tick),
                    source,
                }),
        }
    }

    /// Whether the ability at `ability_index` of `entity`'s archetype goes to one unit of a
    /// group command (`AbilitySpec::single_caster`).
    fn is_single_caster_ability(&self, entity: EntityId, ability_index: u8) -> bool {
        self.entities
            .get(&entity)
            .and_then(|ent| self.catalog.get(ent.unit_type_id).ok())
            .and_then(|arch| arch.abilities.get(usize::from(ability_index)))
            .is_some_and(|ability| ability.single_caster)
    }

    /// Whether the ability at `ability_index` of `entity`'s archetype is a single-caster effect
    /// tree run on its caster (`AbilitySpec::is_self_effect`).
    fn is_single_self_effect(&self, entity: EntityId, ability_index: u8) -> bool {
        self.entities
            .get(&entity)
            .and_then(|ent| self.catalog.get(ent.unit_type_id).ok())
            .and_then(|arch| arch.abilities.get(usize::from(ability_index)))
            .is_some_and(|ability| ability.single_caster && ability.is_self_effect())
    }

    /// Whether the ability at `ability_index` of `entity`'s archetype switches a mode (a
    /// `SwitchMode` effect), which a `CastAbility` order never casts (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1).
    fn is_mode_switch(&self, entity: EntityId, ability_index: u8) -> bool {
        self.entities
            .get(&entity)
            .and_then(|ent| self.catalog.get(ent.unit_type_id).ok())
            .and_then(|arch| arch.abilities.get(usize::from(ability_index)))
            .is_some_and(|ability| matches!(ability.effect, AbilityEffectSpec::SwitchMode { .. }))
    }

    /// Whether the ability at `ability_index` of `entity`'s archetype is a legacy stance toggle
    /// (`AbilityTargetKind::ToggleMode` with a `SiegeModeToggle` effect, which no shipped row
    /// uses; plan `2026-12-08-liberator-defender-viking-landing` F-7) and is not
    /// transient. An admitted non-queued cast of one replaces the unit's orders, because
    /// `StarCraft` II's morphs are not transient (plan `2026-11-09-client-mode-commands` D-6a);
    /// every other ability leaves them.
    fn is_mode_toggle(&self, entity: EntityId, ability_index: u8) -> bool {
        self.entities
            .get(&entity)
            .and_then(|ent| self.catalog.get(ent.unit_type_id).ok())
            .and_then(|arch| arch.abilities.get(usize::from(ability_index)))
            .is_some_and(|ability| {
                matches!(ability.target_kind, AbilityTargetKind::ToggleMode) && !ability.transient
            })
    }

    /// Issues any other order to every commanded unit the player owns.
    ///
    /// A unit takes Stop or Hold Position only when its settled stance has the command
    /// ([`Entity::settled_stance_orders`]), as `StarCraft` II sends a command to every selected
    /// unit that has it and to no other (`ToSelection`, `core` AbilData:1015-1016, :553; plan
    /// `2026-11-23-stance-checked-orders` D-1). It takes an `AttackTarget` only when it can
    /// attack the target ([`Entity::can_attack`]: its settled stance has Attack, the target is
    /// another live unit, and the stance's weapon reaches the target's plane and attributes),
    /// whoever owns the target (`core` AbilData:117-129; plan `2026-11-24-attack-orders` D-3,
    /// B-174, B-175). A unit that does not take it is left exactly as it was; that is the
    /// game's admission rule, not a failure, so it raises no diagnostic, and a command no named
    /// unit takes is valid and does nothing. A unit whose archetype is missing from the catalog
    /// takes none of the three.
    ///
    /// A stop or hold-position order ends a move without arriving. A unit whose archetype brakes
    /// over several ticks keeps the velocity it had, and movement glides it to rest (B-39, the
    /// owner's answer to Q0067); any other unit stops at once.
    ///
    /// [`Entity::settled_stance_orders`]: crate::entity::Entity::settled_stance_orders
    /// [`Entity::can_attack`]: crate::entity::Entity::can_attack
    fn issue_plain_order(&mut self, cmd: &PlayerCommand) {
        let ends_motion =
            !cmd.queue && matches!(cmd.order, UnitOrder::Stop | UnitOrder::HoldPosition);
        for &ent_id in &cmd.entities {
            if !self.takes_plain_order(cmd, ent_id) {
                continue;
            }
            let Some(ent) = self.entities.get_mut(&ent_id) else {
                continue;
            };
            let arch = self.catalog.get(ent.unit_type_id).ok();
            let momentum = ent.velocity;
            let glides = ends_motion
                && arch.is_some_and(|arch| {
                    let motion = ent.locomotion(arch);
                    motion.deceleration < motion.max_speed
                });
            let issued = ent.issue_order(cmd.order.clone(), cmd.queue);
            if glides && issued.is_ok() {
                ent.velocity = momentum;
            }
            // A non-queued stop ends an unload here, which no other plain order does (plan
            // `2026-12-07-transport-unload-cadence` Amendment 1, D-A2 rule 2; Q0195 U-4).
            if !cmd.queue && matches!(cmd.order, UnitOrder::Stop) && issued.is_ok() {
                ent.unload_here = None;
            }
            if let Err(source) = issued {
                self.tick_diagnostics
                    .push(SimulationDiagnostic::MovementInvariant {
                        tick: Tick(self.current_tick),
                        source: MovementInvariant::Admission {
                            entity: ent_id,
                            source,
                        },
                    });
            }
        }
    }

    /// Whether the unit `ent_id`, named in `cmd`, takes its plain order: it exists, the player
    /// owns it, and, for Stop, Hold Position and an attack on a unit, its archetype is in the
    /// catalog and its settled stance takes the order. An attack's target must exist and be
    /// alive; a target that is gone refuses the command for every recipient, with no
    /// diagnostic (plan `2026-11-24-attack-orders` D-3). Read-only: the recipient is borrowed
    /// mutably only after this answer.
    fn takes_plain_order(&self, cmd: &PlayerCommand, ent_id: EntityId) -> bool {
        self.takes_order(cmd.player_id, ent_id, &cmd.order)
    }

    /// The rule of [`Self::takes_plain_order`] for `player`'s unit `ent_id` and `order`, shared
    /// with the rally's attack order on an enemy (plan `2026-11-25-rallies` D-6), so the rally
    /// and the command admit an attack by one rule without building a [`PlayerCommand`].
    pub(crate) fn takes_order(
        &self,
        player: PlayerId,
        ent_id: EntityId,
        order: &UnitOrder,
    ) -> bool {
        let Some(ent) = self.entities.get(&ent_id).filter(|ent| ent.owner == player) else {
            return false;
        };
        let arch = self.catalog.get(ent.unit_type_id).ok();
        match *order {
            // 5.0.14 gates a burrowed Roach's Stop on Tunneling Claws: a stance rule M anchors
            // takes none (plan `2026-12-08-zerg-burrow` D-5).
            UnitOrder::Stop => arch.is_some_and(|arch| {
                ent.settled_stance_orders(arch).stop && !self.stance_cannot_move(ent, arch)
            }),
            UnitOrder::HoldPosition => {
                arch.is_some_and(|arch| ent.settled_stance_orders(arch).hold_position)
            }
            UnitOrder::AttackTarget { target, .. } => {
                let Some(target) = self
                    .entities
                    .get(&target)
                    .filter(|target| target.is_alive())
                else {
                    return false;
                };
                let target_arch = self.catalog.get(target.unit_type_id).ok();
                arch.zip(target_arch)
                    .is_some_and(|(arch, target_arch)| ent.can_attack(arch, target, target_arch))
            }
            _ => true,
        }
    }
}
