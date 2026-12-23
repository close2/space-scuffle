//! The attack itself: where a wave goes, when it closes up, and when it is outmatched.
//!
//! # Responsibility
//! [`Wave`] holds the units out attacking. It leads them to the nearest enemy structure they can
//! walk to, closes them up before they go in, splits them into search parties when no structure is
//! known, and says when what they face is clearly too much (plan
//! `2026-12-21-scripted-opponent` D-7, D-8).
//!
//! # How it fits
//! `army` decides who joins and what becomes of a wave that must turn back; `search` names the
//! places worth a look.
//!
//! # Invariants
//! - A wave always has somewhere to go while the match lasts, so an attack never just stops.
//! - Units already carrying out the right order get no new one, which keeps their paths and
//!   weapon cycles.

use crate::forces::{
    armed_enemies, exceeds, is_structure, middle_of, seen_strength, strength_of, Fighter,
};
use crate::ground::Ground;
use crate::script::Strategy;
use crate::search::Search;
use crate::sight::{cell_of, Sight};
use crate::turn::Turn;
use sim_types::{EntityId, SeenUnitView, SimScalar, SimVec2, Supply, UnitOrder};
use std::collections::{BTreeMap, BTreeSet};

/// How near an ordered place counts as there, world units.
pub(crate) const NEAR: SimScalar = SimScalar::from_i32(6);

/// How near the wave an enemy counts as facing it, and a structure as within its reach.
const ENGAGED: SimScalar = SimScalar::from_i32(14);

/// How near the place where a wave closes up a unit counts as with it, world units.
const CLOSED_UP: SimScalar = SimScalar::from_i32(8);

/// Share of a wave's strength, in per cent, that must have closed up before it goes in.
const CLOSED_UP_PERCENT: u32 = 75;

/// Ticks without coming nearer or fighting after which a target is given up: long enough to walk
/// round a cliff.
const STUCK_TICKS: u32 = 400;

/// Ticks a structure the wave could not reach is left alone.
const DEFER_TICKS: u32 = 3_000;

/// The most parties a wave splits into when it searches the map.
const SEARCH_PARTIES: usize = 4;

/// How far a wave has come with its present target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// On the way, as fast as each unit walks.
    Marching,
    /// Waiting at `place` for the slower ones, since tick `since`.
    ClosingUp { place: SimVec2, since: u32 },
    /// Going in.
    Attacking,
}

/// What a wave, or one search party of it, goes for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    /// The enemy structure, or `None` for a place to search.
    structure: Option<EntityId>,
    /// Where, world units.
    place: SimVec2,
    stage: Stage,
    /// The least distance from it any of the party has had, world units.
    nearest: SimScalar,
    /// The last tick on which that distance shrank by a world unit, or some of the party fought.
    progress: u32,
}

impl Target {
    /// Where the party is sent now.
    fn heading(&self) -> SimVec2 {
        match self.stage {
            Stage::ClosingUp { place, .. } => place,
            Stage::Marching | Stage::Attacking => self.place,
        }
    }
}

/// The units out attacking.
#[derive(Debug, Clone, Default)]
pub(crate) struct Wave {
    units: BTreeSet<EntityId>,
    /// Strength the wave left with, reinforcements included.
    left_with: Supply,
    /// One target, or one for each search party.
    targets: Vec<Target>,
    /// Where each unit was last sent. The simulation moves an order's place to ground the unit
    /// can reach, so the order itself does not tell.
    sent: BTreeMap<EntityId, SimVec2>,
    /// Structures the wave could not reach, with the tick from which they count again.
    deferred: BTreeMap<EntityId, u32>,
}

impl Wave {
    /// Whether `unit` is out with the wave.
    pub fn has(&self, unit: EntityId) -> bool {
        self.units.contains(&unit)
    }

    /// Forgets the units that are no longer among `fighters` and what has expired by `now`.
    pub fn review(&mut self, fighters: &[Fighter], now: u32) {
        self.units
            .retain(|unit| fighters.iter().any(|fighter| fighter.entity == *unit));
        let units = &self.units;
        self.sent.retain(|unit, _| units.contains(unit));
        self.deferred.retain(|_, until| *until > now);
    }

    /// Adds `joining` to the wave, whose present units are among `fighters`.
    pub fn join(&mut self, joining: &[Fighter], fighters: &[Fighter]) {
        let present = strength_of(self.members(fighters).iter());
        let more = strength_of(joining);
        self.left_with = present.checked_add(more).unwrap_or(more);
        self.units
            .extend(joining.iter().map(|fighter| fighter.entity));
    }

    /// Takes `leaving` out of the wave, as if they had never left with it.
    pub fn release(&mut self, leaving: &[Fighter]) {
        for fighter in leaving {
            self.units.remove(&fighter.entity);
        }
        self.left_with = self.left_with.saturating_sub(strength_of(leaving));
    }

    /// Ends the wave and returns its units.
    pub fn disband(&mut self) -> Vec<EntityId> {
        self.targets.clear();
        std::mem::take(&mut self.units).into_iter().collect()
    }

    /// The wave's units among `fighters`, in their order.
    pub fn members(&self, fighters: &[Fighter]) -> Vec<Fighter> {
        let all = fighters.iter().copied();
        all.filter(|fighter| self.has(fighter.entity)).collect()
    }

    /// The strength the wave faces, if it is clearly too much for it: more than the script's
    /// `outmatched_percent` of its own, or any more than its own once it has shrunk under
    /// `retreat_percent` of what it left with.
    pub fn outmatched_by(
        &self,
        sight: Sight<'_>,
        strategy: &Strategy,
        fighters: &[Fighter],
    ) -> Option<Supply> {
        let members = self.members(fighters);
        let own = strength_of(&members);
        let facing = seen_strength(
            sight,
            armed_enemies(sight).filter(|enemy| is_near_any(&members, enemy.position)),
        );
        let plan = &strategy.attack;
        let worn = !exceeds(own, plan.retreat_percent, self.left_with);
        let beaten = exceeds(facing, plan.outmatched_percent, own) || (worn && facing > own);
        (beaten && !members.is_empty()).then_some(facing)
    }

    /// Chooses where the wave goes and orders the units that are not already on their way.
    pub fn lead(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        ground: &Ground,
        search: &mut Search,
        fighters: &[Fighter],
    ) {
        let members = self.members(fighters);
        let Some(middle) = middle_of(&members) else {
            self.targets.clear();
            return;
        };
        self.note_progress(turn.sight, search, &members);
        self.choose_targets(turn.sight, strategy, ground, search, &members, middle);
        let parties = self.targets.len();
        for index in 0..parties {
            let party: Vec<Fighter> = members
                .iter()
                .skip(index)
                .step_by(parties)
                .copied()
                .collect();
            if let Some(target) = self.targets.get_mut(index) {
                advance_stage(target, turn.sight, strategy, &party);
                let target = *target;
                self.order_party(turn, &party, target);
            }
        }
    }

    /// Notes for each party whether it comes nearer its target or fights, and gives the target up
    /// when it has done neither for [`STUCK_TICKS`].
    fn note_progress(&mut self, sight: Sight<'_>, search: &mut Search, members: &[Fighter]) {
        let now = sight.view.tick.0;
        let parties = self.targets.len().max(1);
        let deferred = &mut self.deferred;
        let mut index = 0;
        self.targets.retain_mut(|target| {
            let party: Vec<Fighter> = members
                .iter()
                .skip(index)
                .step_by(parties)
                .copied()
                .collect();
            index += 1;
            let nearest = front_of(&party, target.place).map_or(target.nearest, |front| {
                front.position.distance(target.place)
            });
            let waits = matches!(target.stage, Stage::ClosingUp { .. });
            if waits || nearest + SimScalar::ONE <= target.nearest || is_fighting(sight, &party) {
                target.nearest = nearest.min(target.nearest);
                target.progress = now;
                return true;
            }
            if now.saturating_sub(target.progress) <= STUCK_TICKS {
                return true;
            }
            match target.structure {
                Some(structure) => {
                    deferred.insert(structure, now.saturating_add(DEFER_TICKS));
                }
                None => search.give_up(target.place, now),
            }
            false
        });
    }

    /// The nearest known structure for the whole wave; without one, a place to search for each
    /// party. A target is kept while it stands or is unseen, so nobody turns between two equals.
    fn choose_targets(
        &mut self,
        sight: Sight<'_>,
        strategy: &Strategy,
        ground: &Ground,
        search: &Search,
        members: &[Fighter],
        middle: SimVec2,
    ) {
        let now = sight.view.tick.0;
        // Closing up is for an army on its way to another, not for the next house of a street.
        let start = |structure, place: SimVec2, closes_up: bool| Target {
            structure,
            place,
            stage: if closes_up && place.distance(middle) > strategy.stage_distance {
                Stage::Marching
            } else {
                Stage::Attacking
            },
            nearest: place.distance(middle),
            progress: now,
        };
        if let Some(unit) = self.nearest_structure(sight, ground, members, middle) {
            if self.targets.first().and_then(|target| target.structure) != Some(unit.entity) {
                self.targets = vec![start(Some(unit.entity), unit.position, true)];
            }
            return;
        }
        // Until every start has been looked at, an army may be waiting there: stay together.
        let together = search.has_unseen_start();
        let parties = if together { 1 } else { SEARCH_PARTIES };
        self.targets.retain(|target| {
            target.structure.is_none() && !sight.is_visible(cell_of(target.place))
        });
        self.targets.truncate(parties.min(members.len()));
        let grounded = members.iter().any(|fighter| !fighter.flies);
        while self.targets.len() < parties.min(members.len()) {
            let taken: Vec<SimVec2> = self.targets.iter().map(|target| target.place).collect();
            let can_go = |place: SimVec2| !grounded || ground.reaches(middle, place);
            let Some(place) = search.next(sight, middle, &taken, can_go) else {
                return;
            };
            self.targets.push(start(None, place, together));
        }
    }

    /// The present target while it stands, else the nearest known enemy structure the wave can
    /// come to; one only its fliers can reach if there is no other.
    fn nearest_structure<'a>(
        &self,
        sight: Sight<'a>,
        ground: &Ground,
        members: &[Fighter],
        middle: SimVec2,
    ) -> Option<&'a SeenUnitView> {
        let known = || {
            let forces = sight.forces;
            let shown = forces.others.iter();
            shown
                .filter(|unit| is_structure(sight, unit))
                .chain(&forces.remembered)
                .filter(|unit| !self.deferred.contains_key(&unit.entity))
        };
        let present = self.targets.first().and_then(|target| target.structure);
        let kept = known().find(|unit| Some(unit.entity) == present);
        let nearest = |walking: bool| {
            known()
                .filter(|unit| !walking || ground.reaches(middle, unit.position))
                .min_by_key(|unit| (unit.position.distance_sq(middle), unit.entity))
        };
        kept.or_else(|| nearest(true)).or_else(|| {
            let flies = members.iter().any(|fighter| fighter.flies);
            flies.then(|| nearest(false)).flatten()
        })
    }

    /// Sends those of `party` that are not on their way to where `target` wants them.
    fn order_party(&mut self, turn: &mut Turn<'_, '_>, party: &[Fighter], target: Target) {
        let heading = target.heading();
        let is_going_in = target.stage == Stage::Attacking;
        let in_sight = target
            .structure
            .filter(|structure| is_going_in && is_shown(turn.sight, *structure));
        let mut marching = Vec::new();
        let mut attacking = Vec::new();
        for unit in party
            .iter()
            .filter_map(|fighter| turn.sight.forces.own_unit(fighter.entity))
            .filter(|unit| turn.is_free(unit))
        {
            let distance = unit.position.distance(heading);
            let redirected = self.sent.get(&unit.entity) != Some(&heading);
            match &unit.order {
                None if in_sight.is_some() && distance <= ENGAGED => attacking.push(unit.entity),
                None if redirected || distance > NEAR => marching.push(unit.entity),
                Some(UnitOrder::Move { .. }) => marching.push(unit.entity),
                Some(UnitOrder::AttackMove { .. }) if redirected => marching.push(unit.entity),
                _ => {}
            }
        }
        if let Some(structure) = in_sight {
            turn.order(attacking, UnitOrder::attack(structure));
        }
        self.sent
            .extend(marching.iter().map(|unit| (*unit, heading)));
        turn.order(marching, UnitOrder::AttackMove { target: heading });
    }
}

/// Moves `target` on to its next stage when `party` is ready for it: it closes up where its first
/// unit comes within the script's `stage_distance`, and goes in once most of it is there, an
/// enemy meets it, or `stage_ticks` have passed.
fn advance_stage(target: &mut Target, sight: Sight<'_>, strategy: &Strategy, party: &[Fighter]) {
    let now = sight.view.tick.0;
    let Some(front) = front_of(party, target.place) else {
        return;
    };
    match target.stage {
        Stage::Marching => {
            if front.position.distance(target.place) <= strategy.stage_distance {
                target.stage = Stage::ClosingUp {
                    place: front.position,
                    since: now,
                };
            }
        }
        Stage::ClosingUp { place, since } => {
            let there = strength_of(
                party
                    .iter()
                    .filter(|fighter| fighter.position.distance(place) <= CLOSED_UP),
            );
            let is_closed = exceeds(there, CLOSED_UP_PERCENT, strength_of(party));
            let waited = now.saturating_sub(since) >= strategy.attack.stage_ticks;
            if is_closed || waited || is_fighting(sight, party) {
                target.stage = Stage::Attacking;
            }
        }
        Stage::Attacking => {}
    }
}

/// The unit of `party` nearest `place`.
fn front_of(party: &[Fighter], place: SimVec2) -> Option<&Fighter> {
    party
        .iter()
        .min_by_key(|fighter| (fighter.position.distance_sq(place), fighter.entity))
}

/// Whether an armed enemy is near some of `party`, or some of it attacks something.
fn is_fighting(sight: Sight<'_>, party: &[Fighter]) -> bool {
    armed_enemies(sight).any(|enemy| is_near_any(party, enemy.position))
        || party
            .iter()
            .filter_map(|fighter| sight.forces.own_unit(fighter.entity))
            .any(|unit| matches!(unit.order, Some(UnitOrder::AttackTarget { .. })))
}

fn is_near_any(fighters: &[Fighter], place: SimVec2) -> bool {
    fighters
        .iter()
        .any(|fighter| fighter.position.distance(place) <= ENGAGED)
}

fn is_shown(sight: Sight<'_>, entity: EntityId) -> bool {
    sight
        .forces
        .others
        .binary_search_by_key(&entity, |unit| unit.entity)
        .is_ok()
}
