//! A test player: an ordinary newcomer, with a person's hands and eyes.
//!
//! # Responsibility
//! [`Newcomer`] plays one slot the way somebody does in one of their first matches: a plain opening,
//! a few production buildings, one army, one attack. The strength levels are tuned against it.
//!
//! # How it fits
//! A guest of `arena.rs`, for the level tests and the `spar` example. What it plays is
//! `tests/data/newcomer.ron`. It shares no decision with the opponent, so that a change of the brain
//! does not move the yardstick.
//!
//! # Invariants
//! - One action at a time, about one a second; an action is one selection and its order.
//! - It answers what it sees only after `notice_ticks`, and looks at its production only every
//!   `production_ticks`.
//! - It knows the player's own views, the rules, and the public map: nothing hidden.

#![allow(dead_code)]

use crate::arena::{AnyError, Guest};
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::Deserialize;
use sim_core::{SimWorld, UnitArchetype};
use sim_types::{
    CommandSubject, EntityId, ForceView, OwnUnitView, PlayerCommand, PlayerId, PlayerView,
    QueuedItem, ResourceKind, ResourceNodeId, SeenUnitView, ShapeKind, SimScalar, SimVec2, Supply,
    UnitOrder, UnitTypeId,
};
use std::collections::BTreeMap;
use std::path::Path;

/// How far from its hall it builds and defends, world units.
const BASE: i32 = 16;

/// Sites it tries with the mouse before it gives up for this action.
const SITE_TRIES: u32 = 40;

/// Ticks between two orders to an army that is already on its way or fighting.
const PATIENCE: u32 = 200;

/// What the newcomer plays (`tests/data/newcomer.ron`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Habits {
    /// Least and most ticks from one action to the next.
    action_ticks: (u32, u32),
    /// Ticks until it answers what happens.
    notice_ticks: u32,
    /// Ticks from one look at what its buildings make to the next.
    production_ticks: u32,
    /// Units it queues at one building.
    queue: usize,
    /// Workers it stops at.
    workers: u32,
    /// Workers it puts on each extractor.
    gas_workers: usize,
    /// Free supply, whole units, at which it thinks of more.
    supply_margin: u32,
    /// Army supply, whole units, with which it attacks.
    attack_supply: u32,
    openings: Vec<Opening>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Opening {
    loadout: String,
    worker: String,
    supply_provider: String,
    goals: Vec<Goal>,
    army: Vec<Share>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Goal {
    from_supply: u32,
    have: String,
    #[serde(default = "one")]
    count: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Share {
    unit: String,
    share: u32,
}

const fn one() -> u32 {
    1
}

/// The newcomer in one match.
pub struct Newcomer {
    player: PlayerId,
    habits: Habits,
    opening: Opening,
    home: SimVec2,
    enemy: SimVec2,
    rng: ChaCha8Rng,
    next_action: u32,
    view: PlayerView,
    forces: ForceView,
    /// Own units without anything to do, and enemies in the base, since when.
    since: BTreeMap<EntityId, u32>,
    /// The tick from which it looks at its buildings again.
    next_visit: u32,
    /// The units sent to attack.
    attackers: Vec<EntityId>,
    /// The strength they left with.
    left_with: Supply,
    /// The last tick on which the army got an order.
    army_told: u32,
}

/// An action: whom it selects and what it tells them.
type Action = Option<(Vec<EntityId>, UnitOrder)>;

impl Newcomer {
    /// `player` at the start of a match in `world`, playing the opening of `loadout`.
    pub fn new(
        world: &SimWorld,
        player: PlayerId,
        loadout: &str,
        seed: u64,
    ) -> Result<Self, AnyError> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/newcomer.ron");
        let habits: Habits = ron::from_str(&std::fs::read_to_string(path)?)?;
        let opening = habits
            .openings
            .iter()
            .find(|entry| entry.loadout == loadout);
        let opening = opening.ok_or("no opening for the loadout")?.clone();
        let hall = |own: bool| {
            let mut halls = world.entities.values().filter(|unit| {
                (unit.owner == player) == own
                    && unit.owner.slot().is_some()
                    && archetype(world, unit.unit_type_id).is_some_and(is_hall)
            });
            halls.next().map(|hall| hall.position)
        };
        Ok(Self {
            player,
            opening,
            home: hall(true).ok_or("a start has a hall")?,
            enemy: hall(false).ok_or("the enemy has a hall")?,
            rng: ChaCha8Rng::seed_from_u64(seed ^ 0x6e65_7763),
            next_action: habits.notice_ticks,
            habits,
            view: PlayerView::default(),
            forces: ForceView::default(),
            since: BTreeMap::new(),
            next_visit: 0,
            attackers: Vec::new(),
            left_with: Supply::ZERO,
            army_told: 0,
        })
    }

    /// The newcomer as a guest of an arena.
    pub fn seated(mut self) -> Guest {
        Box::new(move |world, commands| self.play(world, commands))
    }

    /// Acts if its hands are free on this tick.
    fn play(&mut self, world: &SimWorld, commands: &mut Vec<PlayerCommand>) {
        let now = world.current_tick;
        if now < self.next_action || world.match_state.result.is_over() {
            return;
        }
        let (least, most) = self.habits.action_ticks;
        self.next_action = now + self.rng.gen_range::<u32, _>(least..=most);
        world.write_player_view(self.player, &mut self.view);
        world.write_force_view(self.player, &mut self.forces);
        self.look(world, now);
        let action = self
            .defend(world, now)
            .or_else(|| self.attack(world, now))
            .or_else(|| self.supply(world))
            .or_else(|| self.wake_worker(world, now))
            .or_else(|| self.build(world))
            .or_else(|| self.staff_gas(world))
            .or_else(|| self.visit_production(world, now));
        if let Some((entities, order)) = action {
            commands.push(PlayerCommand {
                player_id: self.player,
                entities,
                order,
                queue: false,
            });
        }
    }

    /// Notes since when each own unit has been idle and each enemy near the base in sight.
    fn look(&mut self, world: &SimWorld, now: u32) {
        let mut since = BTreeMap::new();
        let idle = self.forces.own.iter().filter(|unit| {
            unit.completed && unit.order.is_none() && self.view.queue_of(unit.entity).is_none()
        });
        let foes = self.forces.others.iter().filter(|unit| {
            unit.position.distance(self.home) <= SimScalar::from_i32(BASE)
                && archetype(world, unit.unit_type).is_some_and(|kind| kind.stance_armed(None))
        });
        for entity in idle
            .map(|unit| unit.entity)
            .chain(foes.map(|unit| unit.entity))
        {
            since.insert(entity, self.since.get(&entity).copied().unwrap_or(now));
        }
        self.since = since;
        let forces = &self.forces;
        self.attackers
            .retain(|unit| forces.own_unit(*unit).is_some());
    }

    /// Whether `entity` has been as `look` notes it for long enough to be noticed.
    fn has_noticed(&self, entity: EntityId, now: u32) -> bool {
        let since = self.since.get(&entity);
        since.is_some_and(|since| now - since >= self.habits.notice_ticks)
    }

    /// The army at home goes for an enemy in the base.
    fn defend(&mut self, world: &SimWorld, now: u32) -> Action {
        if now - self.army_told < PATIENCE {
            return None;
        }
        let foe = self
            .forces
            .others
            .iter()
            .find(|unit| self.has_noticed(unit.entity, now))?;
        let target = foe.position;
        let army = self.army_at_home(world);
        if army.is_empty() {
            return None;
        }
        self.army_told = now;
        Some((army, UnitOrder::AttackMove { target }))
    }

    /// Sends the army once it is a decent one, and those that stand about on the way further.
    fn attack(&mut self, world: &SimWorld, now: u32) -> Action {
        if now - self.army_told < PATIENCE {
            return None;
        }
        let strength = |units: &[EntityId]| {
            let halves = units
                .iter()
                .filter_map(|unit| self.forces.own_unit(*unit))
                .filter_map(|unit| archetype(world, unit.unit_type))
                .map(|kind| kind.supply_cost.halves());
            Supply::from_halves(halves.sum())
        };
        let home = self.army_at_home(world);
        let decent = Supply::whole(self.habits.attack_supply);
        let out = strength(&self.attackers);
        // A beaten attack is over: what is left of it no longer counts, and the next army gathers.
        if out.halves() * 4 < self.left_with.halves() {
            self.attackers.clear();
        }
        let gathered = strength(&home);
        let needed = if self.attackers.is_empty() {
            decent
        } else {
            Supply::from_halves(decent.halves() / 2)
        };
        if gathered >= needed {
            self.left_with = out.checked_add(gathered).unwrap_or(gathered);
            self.attackers.extend(home);
        } else {
            let forces = &self.forces;
            let is_idle = |unit: &EntityId| {
                forces
                    .own_unit(*unit)
                    .is_some_and(|unit| unit.order.is_none())
            };
            if !self.attackers.iter().any(is_idle) {
                return None;
            }
        }
        let from = self.forces.own_unit(*self.attackers.first()?)?.position;
        let target = self.next_target(world, from);
        self.army_told = now;
        Some((self.attackers.clone(), UnitOrder::AttackMove { target }))
    }

    /// The nearest enemy structure it knows, the enemy's start while that was not looked at, or
    /// some resource field.
    fn next_target(&mut self, world: &SimWorld, from: SimVec2) -> SimVec2 {
        let is_structure = |unit: &&SeenUnitView| {
            archetype(world, unit.unit_type).is_some_and(|kind| size_of(kind).is_some())
        };
        let shown = self.forces.others.iter().filter(is_structure);
        let known = shown
            .chain(&self.forces.remembered)
            .map(|unit| unit.position);
        let nearest = known.min_by_key(|place| (place.distance_sq(from), place.x, place.y));
        nearest.unwrap_or_else(|| {
            if from.distance(self.enemy) > SimScalar::from_i32(BASE) && self.rng.gen_bool(0.5) {
                return self.enemy;
            }
            let nodes: Vec<SimVec2> = world.map.resources().iter().map(|node| node.pos).collect();
            nodes.choose(&mut self.rng).copied().unwrap_or(self.enemy)
        })
    }

    /// Makes a supply provider when little is free and none is on the way.
    fn supply(&mut self, world: &SimWorld) -> Action {
        let status = &self.view.status;
        let free = status.supply_max.saturating_sub(status.supply_used);
        let provider = self.opening.supply_provider.clone();
        let kind = world.catalog.get_by_slug(&provider)?;
        let is_coming = self.count(kind.unit_type_id, false) > self.count(kind.unit_type_id, true);
        if free > Supply::whole(self.habits.supply_margin) || is_coming {
            return None;
        }
        self.make(world, &provider)
    }

    /// Sends the workers it has seen idle to some mineral of its base, all to the same.
    fn wake_worker(&mut self, world: &SimWorld, now: u32) -> Action {
        let workers = self.workers(world);
        let idle = workers.iter().map(|unit| unit.entity);
        let idle: Vec<EntityId> = idle.filter(|unit| self.has_noticed(*unit, now)).collect();
        if idle.is_empty() {
            return None;
        }
        let node = self.some_mineral(world)?;
        Some((idle, UnitOrder::Harvest { target: node }))
    }

    /// Looks at its buildings now and then, and has them work, one action each, until nothing is
    /// left to order.
    fn visit_production(&mut self, world: &SimWorld, now: u32) -> Action {
        if now < self.next_visit {
            return None;
        }
        let order = self.train_worker(world);
        let order = order.or_else(|| self.train_army(world));
        if order.is_none() {
            self.next_visit = now + self.habits.production_ticks;
        }
        order
    }

    fn train_worker(&self, world: &SimWorld) -> Action {
        let kind = world
            .catalog
            .get_by_slug(&self.opening.worker)?
            .unit_type_id;
        if self.count(kind, false) >= self.habits.workers {
            return None;
        }
        self.train(world, kind)
    }

    /// Builds the first goal that is due and not met, when the money is there.
    fn build(&mut self, world: &SimWorld) -> Action {
        let goal = self.due_goal(world)?;
        self.make(world, &goal)
    }

    /// The first goal that is due, not met and not locked.
    fn due_goal(&self, world: &SimWorld) -> Option<String> {
        let used = self.view.status.supply_used;
        let mut goals = self.opening.goals.iter();
        let goal = goals.find(|goal| {
            let kind = world.catalog.get_by_slug(&goal.have);
            Supply::whole(goal.from_supply) <= used
                && kind.is_some_and(|kind| {
                    self.count(kind.unit_type_id, false) < goal.count
                        && self
                            .price(CommandSubject::Raise(kind.unit_type_id))
                            .is_some()
                })
        })?;
        Some(goal.have.clone())
    }

    /// Puts one miner on an extractor that is short of its crew.
    fn staff_gas(&mut self, world: &SimWorld) -> Action {
        let extractors = self.forces.own.iter().filter(|unit| {
            unit.completed
                && archetype(world, unit.unit_type)
                    .is_some_and(|kind| kind.capabilities.is_gas_extractor)
        });
        let nodes = || (0_u32..).map(ResourceNodeId).zip(world.map.resources());
        let mut wells = extractors.filter_map(|unit| {
            nodes()
                .find(|(_, node)| {
                    node.kind == ResourceKind::Gas
                        && node.pos.distance(unit.position) < SimScalar::ONE
                })
                .map(|(id, _)| id)
        });
        let workers = self.workers(world);
        let crew = |well: ResourceNodeId| {
            workers
                .iter()
                .filter(|unit| gathers(unit) == Some(well))
                .count()
        };
        let well = wells.find(|well| crew(*well) < self.habits.gas_workers)?;
        let is_mineral = |id: ResourceNodeId| {
            nodes().any(|(other, node)| other == id && node.kind == ResourceKind::Mineral)
        };
        let miner = workers
            .iter()
            .find(|unit| gathers(unit).is_some_and(is_mineral))?;
        Some((vec![miner.entity], UnitOrder::Harvest { target: well }))
    }

    /// Trains the army's mix at a producer with room in its queue, unless it saves for a building.
    fn train_army(&self, world: &SimWorld) -> Action {
        if self.due_goal(world).is_some() {
            return None;
        }
        let army = self.opening.army.iter().filter_map(|entry| {
            let kind = world.catalog.get_by_slug(&entry.unit)?.unit_type_id;
            Some((kind, self.count(kind, false), entry.share))
        });
        most_wanted(army)
            .into_iter()
            .find_map(|kind| self.train(world, kind))
    }

    /// Orders one `kind` at such a producer, or one from every larva the bank pays for.
    fn train(&self, world: &SimWorld, kind: UnitTypeId) -> Action {
        let slug = &archetype(world, kind)?.slug;
        if self
            .price(CommandSubject::Train(kind))
            .is_some_and(|price| self.can_pay(price) > 0)
        {
            let producer = self.forces.own.iter().find(|unit| {
                archetype(world, unit.unit_type)
                    .is_some_and(|maker| maker.trains_units.contains(slug))
                    && !unit.unpowered
                    && unit.completed
                    && self.queued_at(unit.entity) < self.habits.queue
            });
            if let Some(producer) = producer {
                return Some((
                    vec![producer.entity],
                    UnitOrder::Produce { unit_type: kind },
                ));
            }
        }
        let paid = self.can_pay(self.price(CommandSubject::Morph(kind))?);
        let larvae: Vec<EntityId> = self
            .view
            .larva
            .iter()
            .take(paid)
            .map(|larva| larva.entity)
            .collect();
        (!larvae.is_empty()).then_some((larvae, UnitOrder::Morph { into: kind }))
    }

    /// How many jobs wait or run at `producer`.
    fn queued_at(&self, producer: EntityId) -> usize {
        let jobs = self.view.queue_of(producer);
        jobs.map_or(0, |queue| {
            usize::try_from(queue.job_count).unwrap_or(usize::MAX)
        })
    }

    /// Makes a structure or a supply unit, if it can be paid.
    fn make(&mut self, world: &SimWorld, slug: &str) -> Action {
        let kind = world.catalog.get_by_slug(slug)?;
        let id = kind.unit_type_id;
        if let Some(price) = self.price(CommandSubject::Raise(id)) {
            if self.can_pay(price) == 0 {
                return None;
            }
            let (cell_x, cell_y) = self.site(world, kind)?;
            let workers = self.workers(world);
            let builder = workers.iter().find(|unit| {
                gathers(unit).is_some()
                    && unit.commandable
                    && self.view.laden.binary_search(&unit.entity).is_err()
            })?;
            return Some((
                vec![builder.entity],
                UnitOrder::Build {
                    structure_type: id,
                    cell_x,
                    cell_y,
                },
            ));
        }
        let paid = self.can_pay(self.price(CommandSubject::Morph(id))?).min(1);
        let larva = self
            .view
            .larva
            .iter()
            .take(paid)
            .map(|larva| larva.entity)
            .next()?;
        Some((vec![larva], UnitOrder::Morph { into: id }))
    }

    /// Somewhere round the hall, away from its minerals and with room to walk; on the gas for an
    /// extractor.
    fn site(&mut self, world: &SimWorld, kind: &UnitArchetype) -> Option<(u32, u32)> {
        let (width, height) = size_of(kind)?;
        let near = |place: SimVec2| place.distance(self.home) <= SimScalar::from_i32(BASE);
        let is_free = |x: u32, y: u32| {
            world
                .preview_site(self.player, kind.unit_type_id, x, y)
                .is_ok()
        };
        if kind.capabilities.is_gas_extractor {
            let gas = world
                .map
                .resources()
                .iter()
                .filter(|node| node.kind == ResourceKind::Gas && near(node.pos));
            return gas
                .map(|node| {
                    (
                        node.pos.x.saturating_to_u32() - width / 2,
                        node.pos.y.saturating_to_u32() - height / 2,
                    )
                })
                .find(|&(x, y)| is_free(x, y));
        }
        let minerals: Vec<SimVec2> = world
            .map
            .resources()
            .iter()
            .filter(|node| near(node.pos))
            .map(|node| node.pos)
            .collect();
        let count = i32::try_from(minerals.len()).ok().filter(|&n| n > 0)?;
        let field = minerals
            .iter()
            .fold(SimVec2::default(), |sum, place| sum + *place)
            / count;
        for _ in 0..SITE_TRIES {
            let mut step = || SimScalar::from_i32(self.rng.gen_range::<i32, _>(-12..=12));
            let place = self.home + SimVec2::new(step(), step());
            let behind = place.distance(field) < self.home.distance(field) + SimScalar::from_i32(2);
            if behind || place.x < SimScalar::from_i32(4) || place.y < SimScalar::from_i32(4) {
                continue;
            }
            let (x, y) = (place.x.saturating_to_u32(), place.y.saturating_to_u32());
            let has_room = [(0, 0), (1, 1), (2, 1), (1, 2), (0, 2), (2, 0), (2, 2)];
            if has_room
                .iter()
                .all(|(dx, dy)| is_free(x + dx - 1, y + dy - 1))
                && is_free(x, y)
            {
                return Some((x, y));
            }
        }
        None
    }

    /// The price of `subject`: minerals, gas and supply. `None` while it is locked.
    fn price(&self, subject: CommandSubject) -> Option<(u32, u32, Supply)> {
        let options = &self.view.options;
        let index = options
            .binary_search_by_key(&subject, |option| option.subject)
            .ok()?;
        let option = options.get(index).filter(|option| option.lock.is_none())?;
        Some((option.minerals, option.gas, option.supply))
    }

    /// How many at `price` the bank and the free supply allow.
    fn can_pay(&self, (minerals, gas, supply): (u32, u32, Supply)) -> usize {
        let status = &self.view.status;
        let free = status
            .supply_max
            .saturating_sub(status.supply_used)
            .halves();
        let times = |have: u32, each: u32| have.checked_div(each).unwrap_or(u32::MAX);
        let paid = times(status.minerals, minerals)
            .min(times(status.gas, gas))
            .min(times(free, supply.halves()));
        usize::try_from(paid).unwrap_or(usize::MAX)
    }

    /// How many of `kind` it has; those being made and on order too, unless only `finished`.
    fn count(&self, kind: UnitTypeId, finished: bool) -> u32 {
        let own = self.forces.own.iter();
        let standing = own
            .clone()
            .filter(|unit| unit.unit_type == kind && (unit.completed || !finished))
            .count();
        let ordered = own.filter(|unit| unit.commandable && matches!(unit.order, Some(UnitOrder::Build { structure_type, .. }) if structure_type == kind)).count();
        let queued = self
            .view
            .jobs
            .iter()
            .filter(|job| job.item == QueuedItem::Unit(kind))
            .count();
        let growing: u32 = self
            .view
            .unit_morphs
            .iter()
            .filter(|morph| morph.target == kind)
            .map(|morph| u32::from(morph.count))
            .sum();
        let coming = u32::try_from(ordered + queued)
            .unwrap_or(u32::MAX)
            .saturating_add(growing);
        let standing = u32::try_from(standing).unwrap_or(u32::MAX);
        if finished {
            standing
        } else {
            standing.saturating_add(coming)
        }
    }

    /// Its workers that take orders, by entity ID.
    fn workers(&self, world: &SimWorld) -> Vec<OwnUnitView> {
        let is_worker = |unit: &&OwnUnitView| {
            let kind = archetype(world, unit.unit_type);
            unit.commandable && kind.is_some_and(|kind| kind.capabilities.harvester.is_some())
        };
        let own = self.forces.own.iter();
        own.filter(is_worker).cloned().collect()
    }

    fn army_at_home(&self, world: &SimWorld) -> Vec<EntityId> {
        let is_fighter = |unit: &&OwnUnitView| {
            unit.completed
                && unit.commandable
                && archetype(world, unit.unit_type).is_some_and(|kind| {
                    kind.stance_armed(None)
                        && kind.capabilities.harvester.is_none()
                        && size_of(kind).is_none()
                })
        };
        let own = self.forces.own.iter().filter(is_fighter);
        own.map(|unit| unit.entity)
            .filter(|unit| !self.attackers.contains(unit))
            .collect()
    }

    /// Any mineral node of its base that it has not seen spent: it does not count who mines where.
    fn some_mineral(&mut self, world: &SimWorld) -> Option<ResourceNodeId> {
        let spent = |id: ResourceNodeId| {
            self.view
                .visible_nodes
                .iter()
                .any(|node| node.id == id && node.remaining == 0)
        };
        let nodes: Vec<ResourceNodeId> = (0_u32..)
            .map(ResourceNodeId)
            .zip(world.map.resources())
            .filter(|(id, node)| {
                node.kind == ResourceKind::Mineral
                    && node.pos.distance(self.home) <= SimScalar::from_i32(BASE)
                    && !spent(*id)
            })
            .map(|(id, _)| id)
            .collect();
        nodes.choose(&mut self.rng).copied()
    }
}

fn archetype(world: &SimWorld, kind: UnitTypeId) -> Option<&UnitArchetype> {
    world.catalog.get(kind).ok()
}

fn is_hall(kind: &UnitArchetype) -> bool {
    kind.capabilities.is_resource_dropoff
}

/// The footprint of a structure in cells, `None` for a unit.
fn size_of(kind: &UnitArchetype) -> Option<(u32, u32)> {
    match kind.shape {
        ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } => Some((u32::from(footprint_w), u32::from(footprint_h))),
        ShapeKind::UnitSphere => None,
    }
}

/// The kinds of an army plan, each given with the number owned and its share, the most wanted first:
/// the fewest owned for its share, and among equals the plan's own order, whatever their IDs.
fn most_wanted(army: impl Iterator<Item = (UnitTypeId, u32, u32)>) -> Vec<UnitTypeId> {
    let mut wanted: Vec<_> = army
        .map(|(kind, owned, share)| (owned * 100 / share, kind))
        .collect();
    wanted.sort_by_key(|&(filled, _)| filled);
    wanted.into_iter().map(|(_, kind)| kind).collect()
}

fn gathers(unit: &OwnUnitView) -> Option<ResourceNodeId> {
    match unit.order {
        Some(UnitOrder::Harvest { target }) => Some(target),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::most_wanted;
    use sim_types::UnitTypeId;

    #[test]
    fn equally_wanted_units_are_taken_in_the_plans_order_whatever_their_ids() {
        for ids in [[1, 2], [2, 1]] {
            let [light, heavy] = ids.map(UnitTypeId);
            let wanted = |owned: [u32; 2]| {
                most_wanted([(light, owned[0], 1), (heavy, owned[1], 8)].into_iter())
            };
            assert_eq!(wanted([0, 0]), [light, heavy]);
            assert_eq!(wanted([1, 7]), [heavy, light]);
            assert_eq!(wanted([1, 8]), [light, heavy]);
        }
    }
}
