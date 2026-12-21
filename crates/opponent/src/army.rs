//! The army: what to train, where it gathers, when a wave leaves and when it turns back.
//!
//! # Responsibility
//! Trains the script's mix, gathers it on the enemy's side of the base, meets threats to the base
//! and sends waves at the nearest known enemy structure, or searches for one (plan
//! `2026-12-21-scripted-opponent` D-7, D-8).
//!
//! # Invariants
//! - Every fighter is either in the wave or at home. The wave attacks; those at home gather and
//!   defend.
//! - A wave always has somewhere to go while the match lasts, so an attack never just stops.
//! - Units already carrying out the right order get no new one, which keeps their paths and
//!   weapon cycles.

use crate::building::produce;
use crate::economy::base_nodes;
use crate::script::{is_fighter, Strategy};
use crate::search::Search;
use crate::sight::{cell_of, Sight};
use crate::turn::Turn;
use rand::Rng;
use rand_chacha::ChaCha8Rng;
use sim_types::{EntityId, ResourceKind, SeenUnitView, SimScalar, SimVec2, Supply, UnitOrder};
use std::collections::{BTreeMap, BTreeSet};

/// How far from the base's centre the army gathers, world units.
const GATHER_DISTANCE: SimScalar = SimScalar::from_i32(9);

/// How far the gathering point keeps from resource nodes, world units: an army standing on a gas
/// node keeps the extractor from being raised.
const CLEAR_OF_NODES: SimScalar = SimScalar::from_i32(8);

/// How near the gathering point, or an ordered place, counts as there, world units.
const NEAR: SimScalar = SimScalar::from_i32(6);

/// How near the wave an enemy counts as facing it, and a structure as within its reach.
const ENGAGED: SimScalar = SimScalar::from_i32(14);

/// Ticks without coming nearer or fighting after which a wave gives its target up: long enough to
/// walk round a cliff.
const STUCK_TICKS: u32 = 400;

/// Ticks a structure the wave could not reach is left alone.
const DEFER_TICKS: u32 = 3_000;

/// Army supply, whole units, under which nothing leaves for lack of patience.
const LEAST_WAVE: u32 = 1;

/// What a wave goes for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    /// The enemy structure, or `None` for a place to search.
    structure: Option<EntityId>,
    /// Where, world units.
    place: SimVec2,
    /// The least distance from it any of the wave has had, world units.
    nearest: SimScalar,
    /// The last tick on which that distance shrank by a world unit, or some of the wave fought.
    progress: u32,
}

/// What the opponent remembers of its army.
#[derive(Debug, Clone)]
pub(crate) struct Army {
    /// The units out attacking.
    wave: BTreeSet<EntityId>,
    /// Supply the wave left with, reinforcements included.
    wave_supply: Supply,
    /// Waves sent so far.
    waves: u32,
    /// The tick of the last departure, or of the match's start.
    departed: u32,
    /// Supply that sends the next wave.
    next_wave: Supply,
    target: Option<Target>,
    /// Where each unit of the wave was last sent. The simulation moves an order's place to ground
    /// the unit can reach, so the order itself does not tell.
    sent: BTreeMap<EntityId, SimVec2>,
    /// Structures the wave could not reach, with the tick from which they count again.
    deferred: BTreeMap<EntityId, u32>,
    search: Search,
    /// The hall the army stands before, world units: the one nearest an enemy start.
    post: SimVec2,
    /// Whether armed enemies were near an own structure at the last decision.
    pressed: bool,
}

/// A fighter, reduced to what the decisions here read.
#[derive(Debug, Clone, Copy)]
struct Fighter {
    entity: EntityId,
    position: SimVec2,
    supply: Supply,
}

impl Army {
    /// No army yet; the first wave's size is drawn from `rng`. `home` is the own start location
    /// and `starts` are those of the other players, world units.
    pub fn new(
        strategy: &Strategy,
        home: SimVec2,
        starts: Vec<SimVec2>,
        rng: &mut ChaCha8Rng,
    ) -> Self {
        Self {
            wave: BTreeSet::new(),
            wave_supply: Supply::ZERO,
            waves: 0,
            departed: 0,
            next_wave: wave_size(strategy, 0, rng),
            target: None,
            sent: BTreeMap::new(),
            deferred: BTreeMap::new(),
            search: Search::new(starts),
            post: home,
            pressed: false,
        }
    }

    /// Whether armed enemies were near an own structure at the last decision.
    pub fn is_pressed(&self) -> bool {
        self.pressed
    }

    /// The number of waves sent so far.
    pub fn waves(&self) -> u32 {
        self.waves
    }

    /// Orders every fighter for this decision. In a `last_stand` ([`is_last_stand`]) the workers are the army.
    pub fn command(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        last_stand: bool,
        rng: &mut ChaCha8Rng,
    ) {
        let now = turn.sight.view.tick.0;
        self.search.look(turn.sight);
        self.deferred.retain(|_, until| *until > now);
        let fighters = fighters(turn, last_stand);
        self.wave
            .retain(|unit| fighters.iter().any(|fighter| fighter.entity == *unit));
        let wave = &self.wave;
        self.sent.retain(|unit, _| wave.contains(unit));
        let halls = turn.halls().map(|(hall, _)| hall.position);
        if let Some(post) =
            halls.min_by_key(|hall| (self.search.start_distance(*hall), hall.x, hall.y))
        {
            self.post = post;
        }
        let rally = self.rally(turn.sight, self.post);
        let threats = threats(turn.sight, strategy);
        let away = |army: &Self, fighter: &Fighter| army.wave.contains(&fighter.entity);

        let at_home = supply_of(fighters.iter().filter(|fighter| !away(self, fighter)));
        let threat = seen_supply(turn.sight, &threats);
        self.pressed = threats.iter().any(|unit| is_armed(turn.sight, unit));
        let outweighed = threat > at_home;
        if !self.wave.is_empty() && (outweighed || self.is_beaten(turn.sight, strategy, &fighters))
        {
            let wave = std::mem::take(&mut self.wave);
            self.target = None;
            turn.order(
                wave.into_iter().collect(),
                UnitOrder::Move { target: rally },
            );
        }
        if threats.is_empty() {
            self.send_wave(turn, strategy, &fighters, rally, last_stand, rng);
        }
        let home: Vec<EntityId> = fighters
            .iter()
            .filter(|fighter| !away(self, fighter))
            .map(|fighter| fighter.entity)
            .collect();
        match nearest(&threats, self.post) {
            Some(enemy) => advance(turn, &home, enemy.position),
            None => gather(turn, &home, rally),
        }
        self.lead_wave(turn, &fighters);
    }

    /// The gathering point: ground of the base's level, [`GATHER_DISTANCE`] from its centre at
    /// most and off its resource nodes, nearest the closest enemy start.
    fn rally(&self, sight: Sight<'_>, base: SimVec2) -> SimVec2 {
        let Some(enemy) = self.search.nearest_start(base) else {
            return base;
        };
        let reach = GATHER_DISTANCE.saturating_to_u32();
        let (x, y) = cell_of(base);
        let is_clear = |place: &SimVec2| {
            let mut nodes = sight.standing_nodes();
            nodes.all(|(_, _, node)| node.distance(*place) > CLEAR_OF_NODES)
        };
        let places: Vec<SimVec2> = (y.saturating_sub(reach)..=y + reach)
            .flat_map(|y| (x.saturating_sub(reach)..=x + reach).map(move |x| (x, y)))
            .filter(|&cell| sight.is_ground(cell) && sight.same_level(cell, (x, y)))
            .map(|cell| crate::sight::centre_of(cell, (1, 1)))
            .filter(|place| place.distance(base) <= GATHER_DISTANCE)
            .collect();
        let foremost = |clear: bool| {
            let open = places.iter().filter(|place| !clear || is_clear(place));
            open.min_by_key(|place| (place.distance_sq(enemy), place.x, place.y))
        };
        foremost(true)
            .or_else(|| foremost(false))
            .copied()
            .unwrap_or(base)
    }

    /// Whether the wave has shrunk under the script's share and faces more than it has left.
    fn is_beaten(&self, sight: Sight<'_>, strategy: &Strategy, fighters: &[Fighter]) -> bool {
        let wave = || {
            fighters
                .iter()
                .filter(|fighter| self.wave.contains(&fighter.entity))
        };
        let left = supply_of(wave());
        let share =
            u64::from(self.wave_supply.halves()) * u64::from(strategy.attack.retreat_percent);
        if u64::from(left.halves()) * 100 >= share {
            return false;
        }
        let facing: Vec<_> = armed_enemies(sight)
            .filter(|enemy| wave().any(|own| own.position.distance(enemy.position) <= ENGAGED))
            .copied()
            .collect();
        seen_supply(sight, &facing) > left
    }

    /// Adds the units gathered at home to the wave once they are enough, or patience is out.
    fn send_wave(
        &mut self,
        turn: &Turn<'_, '_>,
        strategy: &Strategy,
        fighters: &[Fighter],
        rally: SimVec2,
        last_stand: bool,
        rng: &mut ChaCha8Rng,
    ) {
        let gathered: Vec<&Fighter> = fighters
            .iter()
            .filter(|fighter| !self.wave.contains(&fighter.entity))
            .filter(|fighter| fighter.position.distance(rally) <= NEAR + NEAR)
            .collect();
        let supply = supply_of(gathered.iter().copied());
        let now = turn.sight.view.tick.0;
        let status = &turn.sight.view.status;
        let patient = now.saturating_sub(self.departed) < strategy.attack.patience_ticks;
        // At the supply cap no further unit can join, so waiting gains nothing.
        let full =
            status.supply_used.halves() + 4 >= sim_core::production::STANDARD_SUPPLY_CAP.halves();
        // Nobody will join a last stand: it leaves once half of it has gathered.
        let last = last_stand && gathered.len() * 2 >= fighters.len();
        let enough = supply >= self.next_wave || !patient || full || last;
        if supply < Supply::whole(LEAST_WAVE) || !enough {
            return;
        }
        self.wave_supply = supply_of(
            fighters
                .iter()
                .filter(|fighter| self.wave.contains(&fighter.entity)),
        )
        .checked_add(supply)
        .unwrap_or(supply);
        self.wave
            .extend(gathered.iter().map(|fighter| fighter.entity));
        self.waves = self.waves.saturating_add(1);
        self.departed = now;
        self.next_wave = wave_size(strategy, self.waves, rng);
    }

    /// Chooses the wave's target and orders the units that are not already on it.
    fn lead_wave(&mut self, turn: &mut Turn<'_, '_>, fighters: &[Fighter]) {
        let wave: Vec<Fighter> = fighters
            .iter()
            .filter(|fighter| self.wave.contains(&fighter.entity))
            .copied()
            .collect();
        let Some(middle) = middle_of(&wave) else {
            self.target = None;
            return;
        };
        let now = turn.sight.view.tick.0;
        self.note_progress(turn.sight, &wave, middle, now);
        let Some(target) = self.choose_target(turn.sight, middle, now) else {
            return;
        };
        self.target = Some(target);
        let in_sight = target
            .structure
            .filter(|structure| is_shown(turn.sight, *structure));
        let mut marching = Vec::new();
        let mut attacking = Vec::new();
        for unit in wave
            .iter()
            .filter_map(|fighter| turn.sight.forces.own_unit(fighter.entity))
            .filter(|unit| turn.is_free(unit))
        {
            let distance = unit.position.distance(target.place);
            let redirected = self.sent.get(&unit.entity) != Some(&target.place);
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
            .extend(marching.iter().map(|unit| (*unit, target.place)));
        turn.order(
            marching,
            UnitOrder::AttackMove {
                target: target.place,
            },
        );
    }

    /// Notes whether the wave comes nearer its target or fights, and gives the target up when it
    /// has done neither for [`STUCK_TICKS`].
    fn note_progress(&mut self, sight: Sight<'_>, wave: &[Fighter], middle: SimVec2, now: u32) {
        let Some(target) = &mut self.target else {
            return;
        };
        let nearest = wave
            .iter()
            .map(|fighter| fighter.position.distance(target.place))
            .min()
            .unwrap_or(target.nearest);
        let fights = armed_enemies(sight).any(|enemy| enemy.position.distance(middle) <= ENGAGED)
            || wave
                .iter()
                .filter_map(|fighter| sight.forces.own_unit(fighter.entity))
                .any(|unit| matches!(unit.order, Some(UnitOrder::AttackTarget { .. })));
        if fights || nearest + SimScalar::ONE <= target.nearest {
            target.nearest = nearest.min(target.nearest);
            target.progress = now;
        } else if now.saturating_sub(target.progress) > STUCK_TICKS {
            match target.structure {
                Some(structure) => {
                    self.deferred
                        .insert(structure, now.saturating_add(DEFER_TICKS));
                }
                None => self.search.give_up(target.place, now),
            }
            self.target = None;
        }
    }

    /// The nearest enemy structure known, else the next place to search. The present target is
    /// kept while it stands, so the wave does not turn between two equally near ones.
    fn choose_target(&self, sight: Sight<'_>, from: SimVec2, now: u32) -> Option<Target> {
        let known = || {
            sight
                .forces
                .others
                .iter()
                .filter(|unit| is_structure(sight, unit))
                .chain(&sight.forces.remembered)
                .filter(|unit| !self.deferred.contains_key(&unit.entity))
        };
        if let Some(kept) = self.target.filter(|target| target.structure.is_some()) {
            if known().any(|unit| Some(unit.entity) == kept.structure) {
                return Some(kept);
            }
        }
        if let Some(unit) =
            known().min_by_key(|unit| (unit.position.distance_sq(from), unit.entity))
        {
            return Some(Target {
                structure: Some(unit.entity),
                place: unit.position,
                nearest: unit.position.distance(from),
                progress: now,
            });
        }
        let searching = self.target.filter(|target| {
            target.structure.is_none() && !sight.is_visible(cell_of(target.place))
        });
        searching.or_else(|| {
            self.search.next(sight, from).map(|place| Target {
                structure: None,
                place,
                nearest: place.distance(from),
                progress: now,
            })
        })
    }
}

/// Trains the unit furthest below its share, as long as producers and money last.
pub(crate) fn train(turn: &mut Turn<'_, '_>, strategy: &Strategy) {
    let mut have: Vec<u32> = strategy
        .army
        .iter()
        .map(|share| turn.count(&BTreeSet::from([share.unit])))
        .collect();
    // Each round either orders one unit or ends, and orders are bounded by the money.
    loop {
        let mut wanted: Vec<usize> = (0..strategy.army.len()).collect();
        wanted.sort_by_key(|&index| {
            // The head count scaled so that equal keys mean equal shares.
            let share = &strategy.army[index];
            (
                u64::from(have[index]) * u64::from(SHARE_SCALE) / u64::from(share.weight),
                index,
            )
        });
        let ordered = wanted
            .into_iter()
            .find(|&index| produce(turn, strategy.army[index].unit));
        match ordered {
            Some(index) => have[index] = have[index].saturating_add(1),
            None => return,
        }
    }
}

/// Resolution at which head counts are compared by share.
const SHARE_SCALE: u32 = 1_000;

/// The supply that sends wave number `waves`, drawn with the script's jitter.
fn wave_size(strategy: &Strategy, waves: u32, rng: &mut ChaCha8Rng) -> Supply {
    let plan = &strategy.attack;
    let nominal = plan
        .first_wave
        .saturating_add(plan.wave_growth.saturating_mul(waves));
    let drawn = nominal.saturating_add(rng.gen_range::<u32, _>(0..=plan.jitter));
    Supply::checked_whole(drawn.min(plan.largest_wave)).unwrap_or(Supply::ZERO)
}

/// Whether only the workers are left to end the match: no fighter stands, nothing is being made
/// after this decision's purchases, and every mineral node near a hall is spent. Call it after the
/// purchases.
pub(crate) fn is_last_stand(turn: &Turn<'_, '_>) -> bool {
    !turn.is_making()
        && !turn
            .sight
            .own()
            .any(|(unit, archetype)| unit.completed && is_fighter(archetype))
        && base_nodes(turn, ResourceKind::Mineral).is_empty()
}

/// The player's fighters; in a last stand, its workers.
fn fighters(turn: &Turn<'_, '_>, last_stand: bool) -> Vec<Fighter> {
    turn.sight
        .own()
        .filter(|(unit, archetype)| {
            unit.completed
                && unit.commandable
                && (is_fighter(archetype)
                    || last_stand && archetype.capabilities.harvester.is_some())
        })
        .map(|(unit, archetype)| Fighter {
            entity: unit.entity,
            position: unit.position,
            supply: archetype.supply_cost,
        })
        .collect()
}

fn supply_of<'f>(fighters: impl Iterator<Item = &'f Fighter>) -> Supply {
    Supply::from_halves(fighters.map(|fighter| fighter.supply.halves()).sum())
}

fn seen_supply(sight: Sight<'_>, units: &[SeenUnitView]) -> Supply {
    Supply::from_halves(
        units
            .iter()
            .filter_map(|unit| sight.archetype(unit.unit_type))
            .map(|archetype| archetype.supply_cost.halves())
            .sum(),
    )
}

fn is_structure(sight: Sight<'_>, unit: &SeenUnitView) -> bool {
    sight
        .archetype(unit.unit_type)
        .is_some_and(|archetype| crate::sight::footprint(archetype).is_some())
}

fn is_shown(sight: Sight<'_>, entity: EntityId) -> bool {
    sight
        .forces
        .others
        .binary_search_by_key(&entity, |unit| unit.entity)
        .is_ok()
}

/// The fighters of other players in sight.
fn armed_enemies(sight: Sight<'_>) -> impl Iterator<Item = &SeenUnitView> {
    sight
        .forces
        .others
        .iter()
        .filter(move |unit| is_armed(sight, unit))
}

fn is_armed(sight: Sight<'_>, unit: &SeenUnitView) -> bool {
    sight.archetype(unit.unit_type).is_some_and(is_fighter)
}

/// The enemy units, armed or not, within the script's defended distance of an own structure.
fn threats(sight: Sight<'_>, strategy: &Strategy) -> Vec<SeenUnitView> {
    let structures: Vec<SimVec2> = sight
        .own()
        .filter(|(_, archetype)| crate::sight::footprint(archetype).is_some())
        .map(|(unit, _)| unit.position)
        .collect();
    sight
        .forces
        .others
        .iter()
        .filter(|unit| !is_structure(sight, unit))
        .filter(|unit| {
            structures
                .iter()
                .any(|own| own.distance(unit.position) <= strategy.defend_radius)
        })
        .copied()
        .collect()
}

fn nearest(units: &[SeenUnitView], from: SimVec2) -> Option<&SeenUnitView> {
    units
        .iter()
        .min_by_key(|unit| (unit.position.distance_sq(from), unit.entity))
}

/// The fighter nearest the group's mean place, whose position is one a unit really holds.
fn middle_of(fighters: &[Fighter]) -> Option<SimVec2> {
    let count = i32::try_from(fighters.len())
        .ok()
        .filter(|&count| count > 0)?;
    let sum = fighters
        .iter()
        .fold(SimVec2::default(), |sum, fighter| sum + fighter.position);
    let mean = sum / count;
    fighters
        .iter()
        .min_by_key(|fighter| (fighter.position.distance_sq(mean), fighter.entity))
        .map(|fighter| fighter.position)
}

/// Attack-moves those of `units` to `place` that are idle, walking, or marching elsewhere.
fn advance(turn: &mut Turn<'_, '_>, units: &[EntityId], place: SimVec2) {
    let sent: Vec<EntityId> = units
        .iter()
        .filter_map(|&unit| turn.sight.forces.own_unit(unit))
        .filter(|unit| turn.is_free(unit))
        .filter(|unit| match &unit.order {
            None | Some(UnitOrder::Move { .. } | UnitOrder::Harvest { .. }) => true,
            Some(UnitOrder::AttackMove { target }) => target.distance(place) > NEAR,
            _ => false,
        })
        .map(|unit| unit.entity)
        .collect();
    turn.order(sent, UnitOrder::AttackMove { target: place });
}

/// Brings the idle units of `units` that stand away from `rally` to it.
fn gather(turn: &mut Turn<'_, '_>, units: &[EntityId], rally: SimVec2) {
    let sent: Vec<EntityId> = units
        .iter()
        .filter_map(|&unit| turn.sight.forces.own_unit(unit))
        .filter(|unit| turn.is_free(unit) && unit.position.distance(rally) > NEAR)
        .filter(|unit| match &unit.order {
            None | Some(UnitOrder::Harvest { .. }) => true,
            Some(UnitOrder::AttackMove { target }) => *target != rally,
            _ => false,
        })
        .map(|unit| unit.entity)
        .collect();
    turn.order(sent, UnitOrder::AttackMove { target: rally });
}
