//! The army: what to train, where it gathers, when a wave leaves and when it turns back.
//!
//! # Responsibility
//! Trains the script's mix, gathers it on the enemy's side of the foremost base, meets threats to
//! any base, sends waves and calls them back (plan `2026-12-21-scripted-opponent` D-7, D-8).
//!
//! # How it fits
//! `forces` weighs both sides, `wave` leads the units that are out.
//!
//! # Invariants
//! - Every fighter is either in the wave or at home. The wave attacks; those at home gather and
//!   defend.
//! - An enemy that nobody can hit neither draws the army nor holds a wave back.
//! - A wave that turned back from a stronger enemy does not leave again before it outweighs what
//!   it met, or the script's patience is out. A mined-out player's army leaves at once and does not
//!   turn back, so two of them never wait for each other.
//! - While the countdown to a draw runs, everyone who can fight is out: only the fall of a
//!   structure, income or production ends it, so nobody waits, turns back or stays to defend.

use crate::building::{morph, produce};
use crate::economy::base_nodes;
use crate::forces::{can_hit, fighters, seen_strength, strength_of, Fighter};
use crate::ground::Ground;
use crate::script::{is_fighter, Recipe, Strategy};
use crate::search::Search;
use crate::sight::Sight;
use crate::turn::Turn;
use crate::wave::{Wave, NEAR};
use rand::Rng;
use rand_chacha::ChaCha8Rng;
use sim_core::UnitArchetype;
use sim_types::{
    EntityId, MoverType, ResourceKind, SeenUnitView, SimScalar, SimVec2, Supply, UnitOrder,
};
use std::collections::BTreeSet;

/// How far from a base's centre the army gathers, world units.
const GATHER_DISTANCE: SimScalar = SimScalar::from_i32(9);

/// How far the gathering point keeps from resource nodes, world units: an army standing on a gas
/// node keeps the extractor from being raised.
const CLEAR_OF_NODES: SimScalar = SimScalar::from_i32(8);

/// Army supply, whole units, under which nothing leaves for lack of patience.
const LEAST_WAVE: u32 = 1;

/// Strength, in per cent of the enemy's, that is called home against raiders and that a wave
/// which turned back waits for.
const ENOUGH_PERCENT: u32 = 130;

/// What the opponent remembers of its army.
#[derive(Debug, Clone)]
pub(crate) struct Army {
    /// The units out attacking.
    wave: Wave,
    /// Waves sent so far.
    waves: u32,
    /// The tick a wave last left or turned back, or of the match's start.
    departed: u32,
    /// Strength that sends the next wave.
    next_wave: Supply,
    /// Strength that outweighs what the last wave turned back from.
    feared: Supply,
    search: Search,
    /// The hall the army stands before, world units: the one nearest an enemy start.
    post: SimVec2,
    /// Whether armed enemies were near an own structure at the last decision.
    pressed: bool,
    /// The tick since which the wave has faced too much.
    outmatched_since: Option<u32>,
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
            wave: Wave::default(),
            waves: 0,
            departed: 0,
            next_wave: wave_size(strategy, 0, rng),
            feared: Supply::ZERO,
            search: Search::new(starts),
            post: home,
            pressed: false,
            outmatched_since: None,
        }
    }

    /// Whether armed enemies were near an own structure at the last decision.
    pub fn is_pressed(&self) -> bool {
        self.pressed
    }

    /// Whether `unit` is out with the wave.
    pub fn is_out(&self, unit: EntityId) -> bool {
        self.wave.has(unit)
    }

    /// The number of waves sent so far.
    pub fn waves(&self) -> u32 {
        self.waves
    }

    /// Orders every fighter for this decision. `threats` are the enemies at home it knows of. In a `last_stand` ([`is_last_stand`]) the workers
    /// are the army.
    pub fn command(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        ground: &Ground,
        threats: &[SeenUnitView],
        last_stand: bool,
        rng: &mut ChaCha8Rng,
    ) {
        self.search.look(turn.sight);
        let fighters = fighters(turn, last_stand);
        self.wave.review(&fighters, turn.sight.view.tick.0);
        let halls = turn.halls().map(|(hall, _)| hall.position);
        let foremost = halls.min_by_key(|hall| {
            let far = self.search.start_distance(*hall);
            (far, turn.sight.frame.rank(*hall))
        });
        self.post = foremost.unwrap_or(self.post);
        let rally = self.rally(turn.sight, self.post);
        let (raiders, strays) = answerable(turn.sight, &fighters, threats);
        self.pressed = !raiders.is_empty();

        let is_stalling = turn.sight.is_stalling();
        if is_stalling {
            self.outmatched_since = None;
        } else {
            self.recall(turn, &fighters, &raiders);
        }
        let is_final = is_mined_out(turn);
        if !is_final && !is_stalling {
            self.turn_back(turn, strategy, &fighters, rally);
        }
        if !self.pressed || is_stalling {
            self.send_wave(turn, strategy, &fighters, rally, is_final, rng);
        }
        self.hold_home(
            turn,
            self.at_home(&fighters),
            &raiders,
            (&strays, strategy.attack.stray_hunters),
            rally,
        );
        self.wave
            .lead(turn, strategy, ground, &mut self.search, &fighters);
    }

    /// Sends those `home` at the raiders they can hit, without raiders `hunters` at each
    /// stray, and brings everyone else to `rally`.
    fn hold_home(
        &self,
        turn: &mut Turn<'_, '_>,
        mut home: Vec<Fighter>,
        raiders: &[SeenUnitView],
        (strays, hunters): (&[SeenUnitView], u32),
        rally: SimVec2,
    ) {
        let hunters = usize::try_from(hunters).unwrap_or(usize::MAX);
        let mut targets: Vec<(&SeenUnitView, usize)> =
            raiders.iter().map(|enemy| (enemy, home.len())).collect();
        targets.sort_by_key(|(enemy, _)| (enemy.position.distance_sq(self.post), enemy.entity));
        if targets.is_empty() {
            targets.extend(strays.iter().map(|enemy| (enemy, hunters)));
        }
        for (enemy, hunters) in targets {
            home.sort_by_key(|f| (f.position.distance_sq(enemy.position), f.entity));
            let (mut sent, mut left) = (Vec::new(), Vec::new());
            for fighter in home {
                if sent.len() < hunters && can_hit(turn.sight, &fighter, enemy) {
                    sent.push(fighter.entity);
                } else {
                    left.push(fighter);
                }
            }
            advance(turn, &sent, enemy.position);
            home = left;
        }
        let idle: Vec<EntityId> = home.iter().map(|fighter| fighter.entity).collect();
        gather(turn, &idle, rally);
    }

    /// The fighters that are not out with the wave.
    fn at_home(&self, fighters: &[Fighter]) -> Vec<Fighter> {
        let all = fighters.iter().copied();
        all.filter(|fighter| !self.wave.has(fighter.entity))
            .collect()
    }

    /// Calls home as many of the wave, the nearest first, as those at home need to outweigh
    /// `threats`. Raiders weaker than the home guard, and unarmed ones, call nobody.
    fn recall(&mut self, turn: &mut Turn<'_, '_>, fighters: &[Fighter], threats: &[SeenUnitView]) {
        let threat = seen_strength(turn.sight, threats);
        let mut guard = strength_of(&self.at_home(fighters));
        let Some(enemy) = nearest(threats, self.post).filter(|_| threat > guard) else {
            return;
        };
        let mut out = self.wave.members(fighters);
        // One that is dug in or casting does not come.
        out.retain(|fighter| {
            can_hit(turn.sight, fighter, enemy) && turn.takes_orders(fighter.entity)
        });
        out.sort_by_key(|fighter| (fighter.position.distance_sq(enemy.position), fighter.entity));
        let mut called = Vec::new();
        for fighter in out {
            if crate::forces::exceeds(guard, ENOUGH_PERCENT, threat) {
                break;
            }
            guard = guard.checked_add(fighter.supply).unwrap_or(guard);
            called.push(fighter);
        }
        self.wave.release(&called);
        let called = called.iter().map(|fighter| fighter.entity).collect();
        let target = enemy.position;
        turn.order(called, UnitOrder::AttackMove { target });
    }

    /// Ends a wave that is clearly outmatched and brings its units home.
    fn turn_back(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        fighters: &[Fighter],
        rally: SimVec2,
    ) {
        let Some(facing) = self.wave.outmatched_by(turn.sight, strategy, fighters) else {
            self.outmatched_since = None;
            return;
        };
        let now = turn.sight.view.tick.0;
        let since = *self.outmatched_since.get_or_insert(now);
        if now.saturating_sub(since) < strategy.reaction_ticks {
            return;
        }
        self.outmatched_since = None;
        let halves = u64::from(facing.halves()) * u64::from(ENOUGH_PERCENT) / 100;
        self.feared = Supply::from_halves(u32::try_from(halves).unwrap_or(u32::MAX));
        self.departed = now;
        let mut units = self.wave.disband();
        // One that is dug in gets out first and then follows as part of the army at home.
        units.retain(|&unit| turn.takes_orders(unit));
        turn.order(units, UnitOrder::Move { target: rally });
    }

    /// The gathering point: ground of the base's level, [`GATHER_DISTANCE`] from its centre at
    /// most and off its resource nodes, nearest the closest enemy start.
    fn rally(&self, sight: Sight<'_>, base: SimVec2) -> SimVec2 {
        let Some(enemy) = self.search.nearest_start(base) else {
            return base;
        };
        let reach = GATHER_DISTANCE.saturating_to_u32();
        let (x, y) = sight.frame.cell_of(base);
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
            open.min_by_key(|place| (place.distance_sq(enemy), sight.frame.rank(**place)))
        };
        foremost(true)
            .or_else(|| foremost(false))
            .copied()
            .unwrap_or(base)
    }

    /// Adds the units gathered at home to the wave once they are enough, or patience is out, or
    /// the army `is_final`. While the match stalls everyone at home leaves at once.
    fn send_wave(
        &mut self,
        turn: &Turn<'_, '_>,
        strategy: &Strategy,
        fighters: &[Fighter],
        rally: SimVec2,
        is_final: bool,
        rng: &mut ChaCha8Rng,
    ) {
        let mut gathered = self.at_home(fighters);
        let is_stalling = turn.sight.is_stalling();
        gathered.retain(|fighter| is_stalling || fighter.position.distance(rally) <= NEAR + NEAR);
        let strength = strength_of(&gathered);
        let now = turn.sight.view.tick.0;
        let status = &turn.sight.view.status;
        let patient = now.saturating_sub(self.departed) < strategy.attack.patience_ticks;
        // At the supply cap no further unit can join, so waiting gains nothing.
        let full =
            status.supply_used.halves() + 4 >= sim_core::production::STANDARD_SUPPLY_CAP.halves();
        // Nobody will join a final wave: it leaves once half of it has gathered.
        let last = is_final && gathered.len() * 2 >= fighters.len();
        let needed = self
            .next_wave
            .max(self.feared.min(Supply::whole(strategy.attack.largest_wave)));
        let enough = strength >= needed || !patient || full || last;
        let early = now < strategy.first_wave_tick;
        let waits = strength < Supply::whole(LEAST_WAVE) || !enough || early;
        if gathered.is_empty() || (waits && !is_stalling) {
            return;
        }
        self.wave.join(&gathered, fighters);
        self.waves = self.waves.saturating_add(1);
        self.departed = now;
        self.feared = Supply::ZERO;
        self.next_wave = wave_size(strategy, self.waves, rng);
    }
}

/// The supply of the units of the script's mix that stand or are being made.
pub(crate) fn supply_made(turn: &Turn<'_, '_>, strategy: &Strategy) -> Supply {
    let made = strategy.army.iter().filter_map(|share| {
        let each = turn.sight.archetype(share.unit)?.supply_cost;
        each.checked_mul(turn.count(&BTreeSet::from([share.unit])))
    });
    made.fold(Supply::ZERO, |sum, more| {
        sum.checked_add(more).unwrap_or(Supply::MAX)
    })
}

/// Trains the unit furthest below its share, as long as producers, money and the strategy's
/// `army_supply` last.
pub(crate) fn train(turn: &mut Turn<'_, '_>, strategy: &Strategy) {
    let mut have: Vec<u32> = strategy
        .army
        .iter()
        .map(|share| turn.count(&BTreeSet::from([share.unit])))
        .collect();
    let supply_of = |unit| {
        let archetype = turn.sight.archetype(unit);
        archetype.map_or(0, |archetype| archetype.supply_cost.halves())
    };
    let each: Vec<u32> = strategy
        .army
        .iter()
        .map(|share| supply_of(share.unit))
        .collect();
    let used = turn.sight.view.status.supply_used;
    // Each round either orders one unit or ends, and orders are bounded by the money.
    loop {
        let supply = have.iter().zip(&each).map(|(have, each)| have * each);
        if supply.fold(0, u32::saturating_add) >= strategy.army_supply.halves() {
            return;
        }
        let mut wanted: Vec<usize> = (0..strategy.army.len())
            .filter(|&index| strategy.army[index].from_supply <= used)
            .collect();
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
            .find(|&index| match strategy.army[index].recipe {
                Recipe::Morph => morph(turn, strategy.army[index].unit),
                _ => produce(turn, strategy.army[index].unit),
            });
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
/// after this decision's purchases, and every mineral node near a hall is spent. While the match
/// stalls, a fighter that cannot hit a structure does not count. Call it after the purchases.
pub(crate) fn is_last_stand(turn: &Turn<'_, '_>) -> bool {
    let is_stalling = turn.sight.is_stalling();
    let can_raze = |kind: &UnitArchetype| {
        let weapon = kind.stance_weapon_against(None, MoverType::Ground);
        !is_stalling || weapon.is_some()
    };
    is_mined_out(turn)
        && !turn
            .sight
            .own()
            .any(|(unit, archetype)| unit.completed && is_fighter(archetype) && can_raze(archetype))
}

/// Whether the army can grow no further: nothing is being made after this decision's purchases and
/// every mineral node near a hall is spent. Waiting and turning back gain nothing then.
fn is_mined_out(turn: &Turn<'_, '_>) -> bool {
    !turn.is_making() && base_nodes(turn, ResourceKind::Mineral).is_empty()
}

/// The `threats` some of `fighters` can hit: those that weigh something in a fight, and the
/// strays, which do not. One that nobody can hit is not answered, or the army would stand under
/// it for ever.
fn answerable(
    sight: Sight<'_>,
    fighters: &[Fighter],
    threats: &[SeenUnitView],
) -> (Vec<SeenUnitView>, Vec<SeenUnitView>) {
    let is_hit = |enemy: &SeenUnitView| fighters.iter().any(|own| can_hit(sight, own, enemy));
    let hit = threats.iter().copied().filter(is_hit);
    hit.partition(|enemy| !seen_strength(sight, [enemy]).is_zero())
}

fn nearest(units: &[SeenUnitView], from: SimVec2) -> Option<&SeenUnitView> {
    units
        .iter()
        .min_by_key(|unit| (unit.position.distance_sq(from), unit.entity))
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
