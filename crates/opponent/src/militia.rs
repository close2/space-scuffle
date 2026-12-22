//! The militia: workers that fight off a few intruders while there is no army to do it.
//!
//! # Responsibility
//! Calls up as many workers as beat the intruders the fighters at home cannot, sends them at the
//! nearest one, and lets them go back to mining when the base is clear.
//!
//! # How it fits
//! It decides first, on what `alarm` found, and marks its workers busy, so that neither the
//! economy nor a builder's order takes them away. `economy` puts those it releases back to work.
//!
//! # Invariants
//! - A lone gatherer that hurts nothing calls nobody: it only looks.
//! - Workers fight only what stands near an own structure. An intruder that leaves is let go, so
//!   nobody is lured across the map.
//! - Against fighters no more than the script's share of the workers is risked. Against gatherers
//!   everyone near is called if need be, for losing that fight loses the match.

use crate::alarm::Alarm;
use crate::forces::might;
use crate::script::{is_fighter, MilitiaPlan, Strategy};
use crate::sight::Sight;
use crate::turn::Turn;
use crate::wave::NEAR;
use sim_types::{EntityId, MoverType, OwnUnitView, SeenUnitView, SimScalar, SimVec2, UnitOrder};
use std::collections::BTreeSet;

/// The workers under arms.
#[derive(Debug, Clone, Default)]
pub(crate) struct Militia {
    members: BTreeSet<EntityId>,
}

/// Those the militia has to beat.
struct Intruders<'a> {
    units: Vec<&'a SeenUnitView>,
    /// Their might together ([`might`]).
    might: u64,
    /// The gatherers' part of it.
    gatherers: u64,
}

impl Militia {
    /// Calls up, orders and releases workers for this decision. Returns those released.
    pub fn muster(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        alarm: &Alarm,
    ) -> BTreeSet<EntityId> {
        let sight = turn.sight;
        self.members
            .retain(|member| sight.forces.own_unit(*member).is_some());
        let found = intruders(sight, alarm, &strategy.militia);
        let from = self.middle(sight).or_else(|| first_place(turn));
        let first = found.as_ref().zip(from);
        let Some((found, first)) =
            first.and_then(|(found, from)| Some((found, nearest(&found.units, from)?.position)))
        else {
            return std::mem::take(&mut self.members);
        };
        let near = able_workers(turn, first, strategy.militia_reach);
        let wanted = self.needed(turn, strategy, found, near.len(), first);
        if wanted == 0 {
            return std::mem::take(&mut self.members);
        }
        // Those already out stay out until the base is clear, so nobody walks to and fro.
        for worker in near {
            if self.members.len() >= wanted {
                break;
            }
            self.members.insert(worker);
        }
        self.send(turn, &found.units);
        BTreeSet::new()
    }

    /// Whether workers are under arms.
    pub fn is_out(&self) -> bool {
        !self.members.is_empty()
    }

    /// How many workers should be under arms against `intruders` near `place`; 0 when the
    /// fighters there suffice or when it would take too many. `all` could come, members included.
    fn needed(
        &self,
        turn: &Turn<'_, '_>,
        strategy: &Strategy,
        intruders: &Intruders<'_>,
        all: usize,
        place: SimVec2,
    ) -> usize {
        let plan = &strategy.militia;
        let guard: u64 = turn
            .sight
            .own()
            .filter(|(unit, archetype)| {
                unit.completed
                    && unit.commandable
                    && is_fighter(archetype)
                    && unit.position.distance(place) <= strategy.militia_reach
            })
            .map(|(_, archetype)| might(archetype))
            .sum();
        let each = turn.sight.archetype(strategy.worker).map_or(0, might);
        if each == 0 || guard >= intruders.might {
            return 0;
        }
        let missing =
            (intruders.might * u64::from(plan.strength_percent) / 100).saturating_sub(guard);
        let needed = usize::try_from(missing.div_ceil(each)).unwrap_or(usize::MAX);
        if intruders.gatherers * 2 >= intruders.might {
            return needed.min(all);
        }
        let percent = usize::try_from(plan.most_percent).unwrap_or(usize::MAX);
        let is_affordable = needed <= all.saturating_mul(percent) / 100;
        if is_affordable || (self.is_out() && needed <= all) {
            needed
        } else {
            0
        }
    }

    /// Sends every member at the intruder nearest to it.
    fn send(&self, turn: &mut Turn<'_, '_>, intruders: &[&SeenUnitView]) {
        for &member in &self.members {
            let Some(unit) = turn.sight.forces.own_unit(member) else {
                continue;
            };
            let Some(enemy) = nearest(intruders, unit.position).filter(|_| turn.is_free(unit))
            else {
                continue;
            };
            let target = enemy.position;
            let is_on_it = matches!(&unit.order,
                Some(UnitOrder::AttackMove { target: sent }) if sent.distance(target) <= NEAR);
            if is_on_it {
                turn.hold(member);
            } else {
                turn.order(vec![member], UnitOrder::AttackMove { target });
            }
        }
    }

    /// The mean place of the members.
    fn middle(&self, sight: Sight<'_>) -> Option<SimVec2> {
        let places: Vec<SimVec2> = self
            .members
            .iter()
            .filter_map(|member| sight.forces.own_unit(*member))
            .map(|unit| unit.position)
            .collect();
        let count = i32::try_from(places.len()).ok().filter(|&n| n > 0)?;
        let sum = places.iter().fold(SimVec2::default(), |sum, p| sum + *p);
        Some(sum / count)
    }
}

/// The armed ground units among the threats, unless they are only looking.
fn intruders<'a>(sight: Sight<'_>, alarm: &'a Alarm, plan: &MilitiaPlan) -> Option<Intruders<'a>> {
    let mut found = Intruders {
        units: Vec::new(),
        might: 0,
        gatherers: 0,
    };
    let mut fighters = 0;
    for unit in alarm.threats() {
        let Some(archetype) = sight.archetype(unit.unit_type) else {
            continue;
        };
        let might = might(archetype);
        // Workers strike the ground only.
        if might == 0 || archetype.default_locomotion.mover_type == MoverType::Air {
            continue;
        }
        found.units.push(unit);
        found.might += might;
        if archetype.capabilities.harvester.is_some() {
            found.gatherers += might;
        } else {
            fighters += 1;
        }
    }
    let harmed = alarm.is_harmed(sight.view.tick.0, plan.grudge_ticks);
    let is_scouting = fighters == 0 && found.units.len() <= 1 && !harmed;
    (!found.units.is_empty() && !is_scouting).then_some(found)
}

/// The workers at most `reach` from `place` that can be called, the nearest first: not those
/// that raise something or are inside a structure.
fn able_workers(turn: &Turn<'_, '_>, place: SimVec2, reach: SimScalar) -> Vec<EntityId> {
    let is_building = |unit: &OwnUnitView| {
        matches!(
            unit.order,
            Some(UnitOrder::Build { .. } | UnitOrder::Construct { .. })
        )
    };
    let mut near: Vec<_> = turn
        .workers()
        .filter(|unit| turn.is_free(unit) && !is_building(unit))
        .filter(|unit| unit.position.distance(place) <= reach)
        .map(|unit| (unit.position.distance_sq(place), unit.entity))
        .collect();
    near.sort_unstable();
    near.into_iter().map(|(_, entity)| entity).collect()
}

/// Where the militia would come from: the first hall, else some worker.
fn first_place(turn: &Turn<'_, '_>) -> Option<SimVec2> {
    let hall = turn.halls().next().map(|(hall, _)| hall.position);
    hall.or_else(|| turn.workers().next().map(|worker| worker.position))
}

fn nearest<'a>(units: &[&'a SeenUnitView], from: SimVec2) -> Option<&'a SeenUnitView> {
    units
        .iter()
        .min_by_key(|unit| (unit.position.distance_sq(from), unit.entity))
        .copied()
}
