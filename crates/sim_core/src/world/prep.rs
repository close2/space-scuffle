//! An ability's prep before its effect runs, and the silence of the caster's weapons while a
//! silencing ability's order or prep runs (plan `2026-12-15-hellbat-archon-battlecruiser` D-6,
//! D-7; 5.0.14 `CAbilEffect` `PrepTime`, the Yamato's, and `BattlecruiserIsNotYamatoing`).
//!
//! # Responsibility
//! - **Prep.** A targeted effect cast whose ability authors `prep_ticks` commits as every cast
//!   does (range, target, cost, cooldown) but does not start its effect walk: the caster records
//!   an [`AbilityPrep`] instead. [`SimWorld::update_ability_preps`] holds it for `prep_ticks`
//!   ticks, then starts the walk from where the caster stands. While it holds, the target must
//!   stay a live unit within `cast_range + range_slop` of the caster's edge, else the prep ends
//!   with its cooldown spent (5.0.14 `CancelEffect Prep` charges the cooldown). A replacing order
//!   ends a prep that is not `uninterruptible` ([`SimWorld::cancel_interruptible_preps`]); an
//!   uninterruptible one runs to its end while the caster may move on other orders.
//! - **Finish.** A cast of an ability with `finish_ticks` holds its caster that long from the
//!   commit (5.0.14 `FinishTime`, the Hyperjump's; plan D-8): the caster is action-locked, and an
//!   `uninterruptible` ability's finish drops every order given to it
//!   ([`Entity::finish_refuses_orders`]); a replacing order ends an interruptible one.
//! - **Silence.** [`Entity::weapons_silenced`]: no weapon of a unit swings while its front order
//!   casts, or its prep holds, an ability with `silences_weapons`.
//!
//! # How it fits
//! `abilities::commit_cast` records the prep and the finish; the cast-lock countdown counts the
//! finish down ([`Entity::count_down_finish`]); `SimWorld::step_into` runs
//! [`SimWorld::update_ability_preps`] after the weapon phase with the cast locks; the combat phase
//! reads [`Entity::weapons_silenced`]; `world::commands` calls
//! [`SimWorld::cancel_interruptible_preps`] for every routed command.
//!
//! # Invariants
//! - A prep's effect starts on tick `t + prep_ticks` for a cast committed on tick `t`.
//! - Preps are stepped in ascending entity id order; a launch runs the effect engine as a cast
//!   at commit would, so the order of launches is deterministic.
//! - No code names an ability: every rule reads the ability's spec (charter §3.3).

use crate::catalog::UnitArchetype;
use crate::entity::{Entity, WeaponPhase};
use crate::SimWorld;
use sim_types::{AbilityEffectSpec, EntityId, SimVec2, UnitOrder};

/// A unit's cast holds (plan `2026-12-15-hellbat-archon-battlecruiser` D-7, D-8), held on the
/// entity. Not yet hashed (round A of the plan; WP5 encodes it).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CastHolds {
    /// The cast prep the unit holds: set when a cast of an ability with `prep_ticks` commits,
    /// cleared when its effect starts or it ends early. While it holds, the cast's effect waits
    /// and a silencing ability keeps the unit's weapons silent.
    pub prep: Option<AbilityPrep>,
    /// The cast finish holding the unit (5.0.14 `FinishTime`): set when a cast of an ability with
    /// `finish_ticks` commits, counted down once per tick and cleared at zero. While it is set
    /// the unit is action-locked, and an uninterruptible ability's finish drops every order
    /// given to it.
    pub finish: Option<AbilityFinish>,
}

/// A cast's prep in progress (plan `2026-12-15-hellbat-archon-battlecruiser` D-7): which ability,
/// at what, and how long it still holds. Not yet hashed (round A of the plan; WP5 encodes it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbilityPrep {
    /// The ability's index on the caster's archetype.
    pub ability: u8,
    /// The cast's target point, world units, if it has one.
    pub target_pos: Option<SimVec2>,
    /// The cast's target unit, if it has one.
    pub target_entity: Option<EntityId>,
    /// Ticks the prep still holds; the effect starts on the tick it is found at 0.
    pub remaining: u16,
}

/// A cast's finish hold in progress (plan `2026-12-15-hellbat-archon-battlecruiser` D-8, 5.0.14
/// `FinishTime`): which ability, and how many ticks it still holds the caster. Not yet hashed
/// (round A of the plan; WP5 encodes it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbilityFinish {
    /// The ability's index on the caster's archetype.
    pub ability: u8,
    /// Ticks the hold still lasts, the current tick included.
    pub remaining: u16,
}

/// What a prep does on one tick ([`SimWorld::update_ability_preps`]).
enum PrepStep {
    /// The caster, its ability or its target is gone, or the target left the slop: it ends.
    End,
    /// It holds one more tick.
    Hold,
    /// It is over: the effect `key` starts from `origin`, the caster's position, world units.
    Launch {
        /// The ability's effect key in `ability_effects.ron`.
        key: String,
        /// Where the walk starts.
        origin: SimVec2,
    },
}

impl Entity {
    /// Records the holds a committed cast of `ability` (at `ability_index`, of `effect`, aimed at
    /// `targets`) makes (plan D-7, D-8): its finish hold, and its prep when it has one and its
    /// effect is an effect tree. Returns whether the prep holds the effect, so the caller starts
    /// the effect walk only when it does not.
    pub(crate) fn begin_cast_holds(
        &mut self,
        ability: Option<&sim_types::AbilitySpec>,
        ability_index: u8,
        effect: &AbilityEffectSpec,
        (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
    ) -> bool {
        let (prep_ticks, finish_ticks) =
            ability.map_or((0, 0), |ability| (ability.prep_ticks, ability.finish_ticks));
        if finish_ticks > 0 {
            self.holds.finish = Some(AbilityFinish {
                ability: ability_index,
                remaining: finish_ticks,
            });
        }
        if prep_ticks == 0 || !matches!(effect, AbilityEffectSpec::Effect(_)) {
            return false;
        }
        self.holds.prep = Some(AbilityPrep {
            ability: ability_index,
            target_pos,
            target_entity,
            remaining: prep_ticks,
        });
        true
    }

    /// Counts this unit's cast finish hold down by one tick and ends it when it runs out (plan
    /// D-8): a hold of `n` set on tick `t` holds the unit on ticks `t` to `t + n − 1`. Called
    /// from the cast-lock countdown's walk.
    pub(crate) fn count_down_finish(&mut self) {
        if let Some(finish) = self.holds.finish {
            let remaining = finish.remaining.saturating_sub(1);
            self.holds.finish = (remaining > 0).then_some(AbilityFinish {
                remaining,
                ..finish
            });
        }
    }

    /// Whether this unit starts no weapon swing this tick: its statuses suppress attacks, it
    /// salvages, or its weapons are silent ([`Self::weapons_silenced`]). A swing already winding
    /// up goes on, unless a silence holds: 5.0.14's `BattlecruiserIsNotYamatoing` refuses the
    /// launch itself, so that swing is dropped first (plan D-6).
    pub(crate) fn swing_suppressed(&mut self, arch: &UnitArchetype) -> bool {
        let silenced = self.weapons_silenced(arch);
        if silenced && matches!(self.weapon_phase, WeaponPhase::Windup { .. }) {
            self.weapon_phase = WeaponPhase::Ready;
        }
        (self.status_modifiers().suppress_attack || self.is_salvaging() || silenced)
            && !matches!(self.weapon_phase, WeaponPhase::Windup { .. })
    }

    /// Whether this unit's weapons are silent now (plan D-6, 5.0.14
    /// `BattlecruiserIsNotYamatoing`): its front order casts, or its prep holds, an ability of
    /// `arch` with `silences_weapons`.
    #[must_use]
    pub fn weapons_silenced(&self, arch: &UnitArchetype) -> bool {
        let silences = |index: u8| {
            arch.abilities
                .get(usize::from(index))
                .is_some_and(|ability| ability.silences_weapons)
        };
        let ordered = matches!(
            self.order_queue.front(),
            Some(UnitOrder::CastAbility { ability_index, .. }) if silences(*ability_index)
        );
        ordered || self.holds.prep.is_some_and(|prep| silences(prep.ability))
    }

    /// The cast finish holding this unit (plan D-8); `None` when none holds it.
    #[must_use]
    pub const fn ability_finish(&self) -> Option<AbilityFinish> {
        self.holds.finish
    }

    /// Whether a cast's finish holds this unit and its ability is `uninterruptible` on `arch`,
    /// so no order reaches the unit until it ends (plan D-8).
    #[must_use]
    pub fn finish_refuses_orders(&self, arch: &UnitArchetype) -> bool {
        self.holds.finish.is_some_and(|finish| {
            arch.abilities
                .get(usize::from(finish.ability))
                .is_some_and(|ability| ability.uninterruptible)
        })
    }

    /// The cast prep this unit holds (plan D-7); `None` when it holds none.
    #[must_use]
    pub const fn ability_prep(&self) -> Option<AbilityPrep> {
        self.holds.prep
    }
}

impl SimWorld {
    /// Ends the prep and the finish hold of every recipient of a command whose order replaces
    /// its orders, unless their ability is `uninterruptible` (plan D-7, D-8). A queued order, or one that leaves a
    /// unit's orders alone, ends nothing.
    pub(crate) fn cancel_interruptible_preps(
        &mut self,
        recipients: &[EntityId],
        order: &UnitOrder,
        queue: bool,
    ) {
        if queue || !Self::replaces_orders(order) {
            return;
        }
        for id in recipients {
            let Some(entity) = self.entities.get_mut(id) else {
                continue;
            };
            let interruptible = |index: u8| {
                self.catalog.get(entity.unit_type_id).is_ok_and(|arch| {
                    arch.abilities
                        .get(usize::from(index))
                        .is_some_and(|ability| !ability.uninterruptible)
                })
            };
            if entity
                .holds
                .prep
                .is_some_and(|prep| interruptible(prep.ability))
            {
                entity.holds.prep = None;
            }
            if entity
                .holds
                .finish
                .is_some_and(|finish| interruptible(finish.ability))
            {
                entity.holds.finish = None;
            }
        }
    }

    /// Steps every cast prep by one tick, in ascending caster id order (see the module docs): a
    /// prep whose caster or target is gone, or whose target has left `cast_range + range_slop`,
    /// ends; one at 0 starts its effect walk from the caster's position and ends; any other
    /// counts down.
    pub(crate) fn update_ability_preps(&mut self) {
        // PERFORMANCE RATIONALE:
        // Why: A prep is rare (one capital ship's cannon), and the tick must not allocate in the
        //      steady state.
        // What: One pass finds whether any prep holds; only then are they collected and stepped.
        // Trade-off: A world with a prep walks the entities twice that tick.
        if self
            .entities
            .values()
            .all(|entity| entity.holds.prep.is_none())
        {
            return;
        }
        let preps: Vec<(EntityId, AbilityPrep)> = self
            .entities
            .values()
            .filter_map(|entity| entity.holds.prep.map(|prep| (entity.id, prep)))
            .collect();
        for (caster, prep) in preps {
            self.step_prep(caster, prep);
        }
    }

    /// Steps the prep `prep` of `caster` (see [`Self::update_ability_preps`]).
    fn step_prep(&mut self, caster: EntityId, prep: AbilityPrep) {
        match self.prep_step_of(caster, prep) {
            PrepStep::End => self.clear_prep(caster),
            PrepStep::Hold => {
                if let Some(entity) = self.entities.get_mut(&caster) {
                    entity.holds.prep = Some(AbilityPrep {
                        remaining: prep.remaining.saturating_sub(1),
                        ..prep
                    });
                }
            }
            PrepStep::Launch { key, origin } => {
                self.clear_prep(caster);
                self.start_cast_walk(
                    caster,
                    prep.ability,
                    &key,
                    origin,
                    (prep.target_pos, prep.target_entity),
                );
            }
        }
    }

    /// What `caster`'s prep `prep` does this tick, read without mutation.
    fn prep_step_of(&self, caster: EntityId, prep: AbilityPrep) -> PrepStep {
        let Some(entity) = self
            .entities
            .get(&caster)
            .filter(|entity| entity.is_alive())
        else {
            return PrepStep::End;
        };
        let Some(ability) = self
            .catalog
            .get(entity.unit_type_id)
            .ok()
            .and_then(|arch| arch.abilities.get(usize::from(prep.ability)))
        else {
            return PrepStep::End;
        };
        let AbilityEffectSpec::Effect(key) = &ability.effect else {
            return PrepStep::End;
        };
        if !self.prep_target_in_slop(entity, ability, prep) {
            return PrepStep::End;
        }
        if prep.remaining > 0 {
            return PrepStep::Hold;
        }
        PrepStep::Launch {
            key: key.clone(),
            origin: entity.position,
        }
    }

    /// Whether the prep's target is still within `cast_range + range_slop` of the caster's edge:
    /// a unit target must be live and unhidden; a point target always is.
    fn prep_target_in_slop(
        &self,
        caster: &Entity,
        ability: &sim_types::AbilitySpec,
        prep: AbilityPrep,
    ) -> bool {
        let Some(target) = prep.target_entity else {
            return prep.target_pos.is_some();
        };
        let Some(unit) = crate::effects::filter::unit_target(&self.entities, target) else {
            return false;
        };
        let radius = self
            .catalog
            .get(unit.unit_type_id)
            .map_or(sim_types::SimScalar::ZERO, |arch| arch.collision_radius);
        let reach = self
            .cast_reach(caster, ability, radius)
            .saturating_add(ability.range_slop);
        crate::movement::math::within_distance(
            caster.position,
            unit.position,
            i128::from(reach.raw()),
        )
    }

    /// Clears `caster`'s prep.
    fn clear_prep(&mut self, caster: EntityId) {
        if let Some(entity) = self.entities.get_mut(&caster) {
            entity.holds.prep = None;
        }
    }
}
