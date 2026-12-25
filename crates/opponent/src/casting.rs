//! The army's abilities: who casts what, and when.
//!
//! # Responsibility
//! [`Casting`] gives the orders for the kinds of ability `spells` finds in the catalog: it digs
//! units in and out, boosts them, and casts auras and area damage, each by one plain rule under
//! the script's [`CastingPlan`].
//!
//! # How it fits
//! `brain` runs it before the army moves. A unit that is dug in, or on its way in or out, is held,
//! so nothing else orders it; a boost and an aura leave a unit's orders as they are.
//!
//! # Invariants
//! - Only enemies in sight for the reaction time count, and an area is cast only on ground in
//!   sight.
//! - One caster for an effect: while one runs, nobody casts it over the same ground.
//! - Without a plan nothing is cast.

use crate::forces::{armed_enemies, seen_strength};
use crate::script::{is_fighter, CastingPlan, Strategy};
use crate::sight::{cell_of, footprint, Sight};
use crate::spells::{spells_of, AreaSpell, Spell};
use crate::turn::Turn;
use sim_core::UnitArchetype;
use sim_types::{
    EffectId, EntityId, ModeDirection, MoverType, OverclockSpec, OwnUnitView, SimScalar, SimVec2,
    Supply, UnitOrder, UnitTypeId,
};
use std::collections::BTreeMap;

/// How far beyond its weapon's range a unit's fight reaches, world units: it is boosted on the
/// last steps towards an enemy.
const CLOSING_IN: SimScalar = SimScalar::from_i32(3);

/// How near a caster the enemies are that an aura is cast against, world units.
const AURA_FIGHT: SimScalar = SimScalar::from_i32(10);

/// How far a caster walks to throw an area spell, world units.
const CAST_WALK: SimScalar = SimScalar::from_i32(2);

/// How far beyond an area its caster's own units keep, world units: they walk on meanwhile.
const CLEARANCE: SimScalar = SimScalar::ONE;

/// Ticks a caster may need to turn and walk before its spell begins.
const CAST_DELAY: u32 = 25;

/// An enemy that has been in sight long enough to be answered.
struct Foe<'a> {
    position: SimVec2,
    strength: Supply,
    archetype: &'a UnitArchetype,
}

impl Foe<'_> {
    fn mover(&self) -> MoverType {
        self.archetype.default_locomotion.mover_type
    }
}

/// An own fighter that takes orders.
#[derive(Clone, Copy)]
struct Caster<'a> {
    unit: &'a OwnUnitView,
    archetype: &'a UnitArchetype,
    /// Whether it is where the army wants it: out with the wave or near an own structure.
    in_place: bool,
}

/// A spell that was cast and may still run.
#[derive(Debug, Clone, Copy)]
struct Running {
    effect: EffectId,
    /// The unit it follows; `None` when it stays at `place`.
    bearer: Option<EntityId>,
    /// World units.
    place: SimVec2,
    until: u32,
}

/// What the opponent remembers of its casts.
#[derive(Debug, Clone, Default)]
pub(crate) struct Casting {
    /// The spells of each own type met so far.
    known: BTreeMap<UnitTypeId, Vec<Spell>>,
    memory: Memory,
}

#[derive(Debug, Clone, Default)]
struct Memory {
    /// The armed enemies in sight, each with the tick it was first seen.
    noticed: BTreeMap<EntityId, u32>,
    /// The tick each boosted unit's boost ends.
    boosted: BTreeMap<EntityId, u32>,
    /// Since when each dug-in unit has had nobody in reach.
    calm: BTreeMap<EntityId, u32>,
    running: Vec<Running>,
}

impl Casting {
    /// Casts for this decision. `is_out` tells whether a unit is out with the wave.
    pub fn run(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        is_out: impl Fn(EntityId) -> bool,
    ) {
        let Some(plan) = strategy.casting else {
            return;
        };
        let sight = turn.sight;
        let foes = self
            .memory
            .review(sight, plan.reaction_ticks.max(strategy.reaction_ticks));
        let homes: Vec<SimVec2> = sight
            .own()
            .filter(|(_, archetype)| footprint(archetype).is_some())
            .map(|(unit, _)| unit.position)
            .collect();
        let fighters = sight.own().filter(|(unit, archetype)| {
            unit.completed && unit.commandable && is_fighter(archetype)
        });
        let casters: Vec<Caster<'_>> = fighters
            .map(|(unit, archetype)| {
                let is_near =
                    |home: &SimVec2| home.distance(unit.position) <= strategy.defend_radius;
                Caster {
                    unit,
                    archetype,
                    in_place: is_out(unit.entity) || homes.iter().any(is_near),
                }
            })
            .collect();
        for caster in &casters {
            let kind = caster.unit.unit_type;
            let spells = self
                .known
                .entry(kind)
                .or_insert_with(|| spells_of(caster.archetype, sight.catalog().spells()));
            for spell in spells.iter() {
                let memory = &mut self.memory;
                match *spell {
                    Spell::Boost(spec) => memory.boost(turn, &plan, caster, &foes, spec),
                    Spell::DigIn { ability, mode } => {
                        memory.dig_in(turn, &plan, caster, &foes, (ability, mode));
                    }
                    Spell::Aura { .. } => {
                        memory.aura(turn, &plan, caster, (&casters, &foes), spell);
                    }
                    Spell::Area(area) => memory.area(turn, &plan, caster, &foes, &area),
                }
            }
        }
    }
}

impl Memory {
    /// Forgets what is over and returns the armed enemies in sight for `reaction` ticks.
    fn review<'a>(&mut self, sight: Sight<'a>, reaction: u32) -> Vec<Foe<'a>> {
        let now = sight.view.tick.0;
        let first_seen = |unit: EntityId| self.noticed.get(&unit).copied().unwrap_or(now);
        self.noticed = armed_enemies(sight)
            .map(|unit| (unit.entity, first_seen(unit.entity)))
            .collect();
        self.boosted.retain(|_, until| *until > now);
        self.calm
            .retain(|unit, _| sight.forces.own_unit(*unit).is_some());
        self.running.retain_mut(|spell| {
            if let Some(bearer) = spell.bearer {
                let Some(unit) = sight.forces.own_unit(bearer) else {
                    return false;
                };
                spell.place = unit.position;
            }
            spell.until > now
        });
        let noticed = &self.noticed;
        armed_enemies(sight)
            .filter(|unit| {
                let since = noticed.get(&unit.entity).copied().unwrap_or(now);
                now.saturating_sub(since) >= reaction
            })
            .filter_map(|unit| {
                Some(Foe {
                    position: unit.position,
                    strength: seen_strength(sight, [unit]),
                    archetype: sight.archetype(unit.unit_type)?,
                })
            })
            .collect()
    }

    /// Whether `effect` still runs within `distance` of `place`.
    fn runs_near(&self, effect: EffectId, place: SimVec2, distance: SimScalar) -> bool {
        self.running
            .iter()
            .any(|spell| spell.effect == effect && spell.place.distance(place) < distance)
    }

    /// Boosts a unit that is about to fight a real enemy and keeps half its life.
    fn boost(
        &mut self,
        turn: &mut Turn<'_, '_>,
        plan: &CastingPlan,
        caster: &Caster<'_>,
        foes: &[Foe<'_>],
        spec: OverclockSpec,
    ) {
        let (unit, archetype) = (caster.unit, caster.archetype);
        let ready = &turn.sight.view.overclock_ready;
        let whole = archetype.max_hp + archetype.max_shields;
        let left = unit.vitality - spec.hp_cost - archetype.max_shields;
        let is_fit =
            left > SimScalar::ZERO && unit.vitality - spec.hp_cost >= whole * SimScalar::HALF;
        if !is_fit
            || ready.binary_search(&unit.unit_type).is_err()
            || self.boosted.contains_key(&unit.entity)
        {
            return;
        }
        let near = foes.iter().filter(|foe| {
            archetype
                .stance_weapon_against(None, foe.mover())
                .is_some_and(|weapon| {
                    foe.position.distance(unit.position) <= weapon.max_range + CLOSING_IN
                })
        });
        if strength(near) >= plan.least_enemy() {
            let until = turn.sight.view.tick.0 + u32::from(spec.duration_ticks);
            self.boosted.insert(unit.entity, until);
            turn.cast(unit.entity, UnitOrder::UseStim);
        }
    }

    /// Digs a unit in while a real enemy is in the stance's reach and none under its least range,
    /// and gets it out when nobody has been in reach for a while or its army is elsewhere.
    fn dig_in(
        &mut self,
        turn: &mut Turn<'_, '_>,
        plan: &CastingPlan,
        caster: &Caster<'_>,
        foes: &[Foe<'_>],
        (ability, mode): (u8, u8),
    ) {
        let view = turn.sight.view;
        let entity = caster.unit.entity;
        let states = &view.mode_states;
        let Ok(at) = states.binary_search_by_key(&entity, |state| state.entity) else {
            return;
        };
        let state = states[at];
        if state.channeling {
            turn.hold(entity);
            return;
        }
        let stance = caster.archetype.modes.get(usize::from(mode));
        let weapon = |foe: &Foe<'_>| caster.archetype.stance_weapon_against(stance, foe.mover());
        let distance = |foe: &Foe<'_>| foe.position.distance(caster.unit.position);
        let in_reach = foes.iter().filter(|foe| {
            weapon(foe).is_some_and(|weapon| {
                (weapon.min_range..=weapon.max_range).contains(&distance(foe))
            })
        });
        let worth = strength(in_reach);
        let switch = |direction| UnitOrder::SwitchMode {
            ability_index: ability,
            direction,
            target: None,
        };
        if state.settled_mode == Some(mode) {
            let now = view.tick.0;
            if !worth.is_zero() {
                self.calm.remove(&entity);
            }
            let since = if worth.is_zero() {
                *self.calm.entry(entity).or_insert(now)
            } else {
                now
            };
            if !caster.in_place || now.saturating_sub(since) >= plan.linger_ticks {
                self.calm.remove(&entity);
                turn.order(vec![entity], switch(ModeDirection::Leave));
            } else {
                turn.hold(entity);
            }
            return;
        }
        let too_near = |foe: &Foe<'_>| weapon(foe).is_some_and(|w| distance(foe) < w.min_range);
        if state.settled_mode.is_none()
            && caster.in_place
            && turn.is_free(caster.unit)
            && worth >= plan.least_enemy()
            && !foes.iter().any(too_near)
            && !is_locked(turn.sight, caster.unit.unit_type, ability)
        {
            turn.order(vec![entity], switch(ModeDirection::Enter));
        }
    }

    /// Casts a helping aura when enough friends stand in it against a real enemy.
    fn aura(
        &mut self,
        turn: &mut Turn<'_, '_>,
        plan: &CastingPlan,
        caster: &Caster<'_>,
        (friends, foes): (&[Caster<'_>], &[Foe<'_>]),
        spell: &Spell,
    ) {
        let Spell::Aura {
            ability,
            effect,
            radius,
            ticks,
            against_ranged,
        } = *spell
        else {
            return;
        };
        let place = caster.unit.position;
        if !is_ready(turn.sight, caster.unit, ability) || self.runs_near(effect, place, radius) {
            return;
        }
        let helped = friends
            .iter()
            .filter(|friend| friend.unit.position.distance(place) <= radius)
            .count();
        let near = foes.iter().filter(|foe| {
            foe.position.distance(place) <= AURA_FIGHT && (!against_ranged || is_ranged(foe))
        });
        let enough = u32::try_from(helped).unwrap_or(u32::MAX) >= plan.helped;
        if !enough || strength(near) < plan.least_enemy() {
            return;
        }
        self.running.push(Running {
            effect,
            bearer: Some(caster.unit.entity),
            place,
            until: turn.sight.view.tick.0 + ticks,
        });
        turn.cast(caster.unit.entity, cast(ability, None));
    }

    /// Throws an area spell where it strikes the most, if that is worth it and spares its own side.
    fn area(
        &mut self,
        turn: &mut Turn<'_, '_>,
        plan: &CastingPlan,
        caster: &Caster<'_>,
        foes: &[Foe<'_>],
        spell: &AreaSpell,
    ) {
        let sight = turn.sight;
        if !turn.is_free(caster.unit) || !is_ready(sight, caster.unit, spell.ability) {
            return;
        }
        let from = caster.unit.position;
        let struck: Vec<&Foe<'_>> = foes
            .iter()
            .filter(|foe| spell.strikes(foe.archetype))
            .collect();
        let spares_own = |place: SimVec2| {
            let mut own = sight.own();
            !spell.hurts_friends()
                || !own.any(|(unit, archetype)| {
                    spell.strikes(archetype)
                        && unit.position.distance(place) <= spell.radius + CLEARANCE
                })
        };
        let best = struck
            .iter()
            .map(|foe| foe.position)
            .filter(|place| place.distance(from) <= spell.reach + CAST_WALK)
            .map(|place| {
                let inside = struck.iter().copied();
                let hit = inside.filter(|foe| foe.position.distance(place) <= spell.radius);
                (strength(hit), place)
            })
            .filter(|(worth, place)| {
                *worth >= plan.area_worth()
                    && sight.is_visible(cell_of(*place))
                    && !self.runs_near(spell.effect, *place, spell.radius + spell.radius)
                    && spares_own(*place)
            })
            // The most struck, then the nearest, then by the player's own order of places.
            .min_by_key(|(worth, place)| {
                let place = *place;
                (
                    std::cmp::Reverse(*worth),
                    place.distance_sq(from),
                    sight.frame.rank(place),
                )
            });
        if let Some((_, place)) = best {
            self.running.push(Running {
                effect: spell.effect,
                bearer: None,
                place,
                until: sight.view.tick.0 + spell.ticks + CAST_DELAY,
            });
            turn.order(vec![caster.unit.entity], cast(spell.ability, Some(place)));
        }
    }
}

const fn cast(ability_index: u8, target_pos: Option<SimVec2>) -> UnitOrder {
    UnitOrder::CastAbility {
        ability_index,
        target_pos,
        target_entity: None,
    }
}

/// The strength of `foes` together.
fn strength<'f, 'a: 'f>(foes: impl Iterator<Item = &'f Foe<'a>>) -> Supply {
    let halves = foes.map(|foe| foe.strength.halves());
    Supply::from_halves(halves.fold(0, u32::saturating_add))
}

/// Whether `foe` strikes ground units from afar.
fn is_ranged(foe: &Foe<'_>) -> bool {
    let weapon = foe.archetype.stance_weapon_against(None, MoverType::Ground);
    weapon.is_some_and(|weapon| !weapon.melee)
}

/// Whether the ability still needs research.
fn is_locked(sight: Sight<'_>, unit_type: UnitTypeId, ability: u8) -> bool {
    sight
        .view
        .ability_locks
        .iter()
        .any(|lock| lock.unit_type == unit_type && lock.ability_index == ability)
}

/// Whether `unit` can pay for its ability at `ability` and has it ready.
pub(crate) fn is_ready(sight: Sight<'_>, unit: &OwnUnitView, ability: u8) -> bool {
    let states = &sight.view.cast_states;
    let found = states
        .binary_search_by_key(&(unit.entity, ability), |state| {
            (state.entity, state.ability_index)
        })
        .ok()
        .and_then(|index| states.get(index));
    found.is_some_and(|state| {
        state.cooldown_ticks == 0 && !state.short_of_energy && !state.unavailable
    }) && !is_locked(sight, unit.unit_type, ability)
}
