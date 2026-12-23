//! One decision in the making: what is known, what is left to spend, and the orders so far.
//!
//! # Responsibility
//! [`Turn`] carries the [`Sight`], the [`Budget`] and the commands of one decision through the
//! economy, building and army parts, so that they spend one purse and never give one unit two
//! orders.
//!
//! # Invariants
//! - The budget starts at the bank less what walking builders will pay on arrival, and only
//!   shrinks. Supply is counted in half units.
//! - An entity given an order is marked busy and is not chosen again in the same decision.

use crate::economy::BASE_RADIUS;
use crate::sight::Sight;
use sim_core::UnitArchetype;
use sim_types::{
    CommandOptionView, CommandSubject, EntityId, OwnUnitView, PlayerCommand, PlayerId,
    PlayerStatusView, QueuedItem, ResourceNodeId, Supply, UnitOrder, UnitTypeId,
};
use std::collections::BTreeSet;

/// A price: minerals, gas and supply.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Price {
    pub minerals: u32,
    pub gas: u32,
    pub supply: Supply,
}

impl From<&CommandOptionView> for Price {
    fn from(option: &CommandOptionView) -> Self {
        Self {
            minerals: option.minerals,
            gas: option.gas,
            supply: option.supply,
        }
    }
}

/// What is left to spend in this decision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Budget {
    pub minerals: u32,
    pub gas: u32,
    /// Supply between what is used and what is provided.
    pub free_supply: Supply,
}

impl Budget {
    /// Whether the whole price can be paid now.
    pub fn covers(self, price: Price) -> bool {
        self.minerals >= price.minerals && self.gas >= price.gas && self.free_supply >= price.supply
    }

    /// The whole bank of a player with this `status`.
    pub fn bank(status: &PlayerStatusView) -> Self {
        Self {
            minerals: status.minerals,
            gas: status.gas,
            free_supply: status.supply_max.saturating_sub(status.supply_used),
        }
    }

    /// Takes the price out, down to nothing: what is spent, or what is saved for something that
    /// cannot be paid yet, so that nothing less important takes it.
    pub fn take(&mut self, price: Price) {
        self.minerals = self.minerals.saturating_sub(price.minerals);
        self.gas = self.gas.saturating_sub(price.gas);
        self.free_supply = self.free_supply.saturating_sub(price.supply);
    }
}

/// One decision.
pub(crate) struct Turn<'a, 'c> {
    pub sight: Sight<'a>,
    pub player: PlayerId,
    pub budget: Budget,
    busy: BTreeSet<EntityId>,
    commands: &'c mut Vec<PlayerCommand>,
}

impl<'a, 'c> Turn<'a, 'c> {
    /// Opens the decision: the bank less the price of every site a builder is walking to.
    pub fn new(sight: Sight<'a>, player: PlayerId, commands: &'c mut Vec<PlayerCommand>) -> Self {
        let mut budget = Budget::bank(&sight.view.status);
        for (unit, _) in sight.own().filter(|(unit, _)| unit.commandable) {
            if let Some(UnitOrder::Build { structure_type, .. }) = unit.order {
                if let Some(structure) = sight.archetype(structure_type) {
                    budget.take(Price {
                        minerals: structure.mineral_cost,
                        gas: structure.gas_cost,
                        supply: Supply::ZERO,
                    });
                }
            }
        }
        Self {
            sight,
            player,
            budget,
            busy: BTreeSet::new(),
            commands,
        }
    }

    /// Orders `entities` and marks them busy. Orders nobody when the list is empty.
    pub fn order(&mut self, entities: Vec<EntityId>, order: UnitOrder) {
        if entities.is_empty() {
            return;
        }
        self.busy.extend(entities.iter().copied());
        self.commands.push(PlayerCommand {
            player_id: self.player,
            entities,
            order,
            queue: false,
        });
    }

    /// Has `entity` cast something that leaves its orders as they are, so it stays free for one.
    pub fn cast(&mut self, entity: EntityId, order: UnitOrder) {
        self.commands.push(PlayerCommand {
            player_id: self.player,
            entities: vec![entity],
            order,
            queue: false,
        });
    }

    /// Marks `entity` busy without an order: it goes on with what it does.
    pub fn hold(&mut self, entity: EntityId) {
        self.busy.insert(entity);
    }

    /// Whether `unit` takes orders and got none in this decision.
    pub fn is_free(&self, unit: &OwnUnitView) -> bool {
        unit.commandable && !self.busy.contains(&unit.entity)
    }

    /// [`Self::is_free`] for an own unit by its ID.
    pub fn takes_orders(&self, entity: EntityId) -> bool {
        let unit = self.sight.forces.own_unit(entity);
        unit.is_some_and(|unit| self.is_free(unit))
    }

    /// Keeps `price` from everything less important, for something that cannot be paid yet. While
    /// the match stalls nobody has an income to wait for, so whatever can be paid goes ahead.
    pub fn save(&mut self, price: Price) {
        if !self.sight.is_stalling() {
            self.budget.take(price);
        }
    }

    /// Stops the builders on their way to a site, whose prices go back into the budget, and with
    /// `raising_too` those at work on a foundation. Call it before anything is bought. Returns
    /// whether there were any.
    pub fn stop_builders(&mut self, raising_too: bool) -> bool {
        let is_stopped = |unit: &&OwnUnitView| match unit.order {
            Some(UnitOrder::Build { .. }) => true,
            Some(UnitOrder::Construct { .. }) => raising_too,
            _ => false,
        };
        let own = self.sight.forces.own.iter();
        let builders: Vec<EntityId> = own
            .filter(|unit| self.is_free(unit))
            .filter(is_stopped)
            .map(|unit| unit.entity)
            .collect();
        let any = !builders.is_empty();
        if any {
            self.budget = Budget::bank(&self.sight.view.status);
        }
        self.order(builders, UnitOrder::Stop);
        any
    }

    /// Whether anything is being made or was ordered made in this decision: a job, a morph, a
    /// foundation or a builder on its way to one. While the match stalls every job and foundation
    /// is held up, or it would be progress, so only orders and builders count.
    pub fn is_making(&self) -> bool {
        let ordered = self.commands.iter().any(|command| {
            command.player_id == self.player
                && matches!(
                    command.order,
                    UnitOrder::Produce { .. } | UnitOrder::Morph { .. } | UnitOrder::Build { .. }
                )
        });
        let own = &self.sight.forces.own;
        let walks = |unit: &OwnUnitView| matches!(unit.order, Some(UnitOrder::Build { .. }));
        let view = self.sight.view;
        let under_way = || {
            !view.jobs.is_empty()
                || !view.unit_morphs.is_empty()
                || own.iter().any(|unit| !unit.completed)
        };
        ordered || own.iter().any(walks) || (!self.sight.is_stalling() && under_way())
    }

    /// The option the command card offers for `subject`, locked or not; `None` when nothing the
    /// player owns could make it.
    pub fn option(&self, subject: CommandSubject) -> Option<&'a CommandOptionView> {
        let options = &self.sight.view.options;
        options
            .binary_search_by_key(&subject, |option| option.subject)
            .ok()
            .and_then(|index| options.get(index))
    }

    /// The player's living gatherers, those inside an extractor included. One that has become a
    /// foundation is none any more.
    pub fn workers(&self) -> impl Iterator<Item = &'a OwnUnitView> + 'a {
        self.sight
            .own()
            .filter(|(unit, archetype)| {
                archetype.capabilities.harvester.is_some()
                    && (unit.commandable || gathers(unit).is_some())
            })
            .map(|(unit, _)| unit)
    }

    /// The player's finished structures that take cargo, by entity ID.
    pub fn halls(&self) -> impl Iterator<Item = (&'a OwnUnitView, &'a UnitArchetype)> + 'a {
        self.sight.own().filter(|(unit, archetype)| {
            unit.completed && archetype.capabilities.is_resource_dropoff
        })
    }

    /// How many entities of `types` the player has or has on the way: standing, being raised,
    /// ordered from a builder, queued, or growing in a cocoon or an egg. A structure without power
    /// far from every hall is lost: no power will come to it.
    pub fn count(&self, types: &BTreeSet<UnitTypeId>) -> u32 {
        let view = self.sight.view;
        let standing = self
            .sight
            .forces
            .own
            .iter()
            .filter(|unit| !self.is_given_up(unit));
        let standing = standing.map(|unit| {
            let builds = unit.commandable
                && matches!(unit.order, Some(UnitOrder::Build { structure_type, .. })
                    if types.contains(&structure_type));
            u32::from(types.contains(&unit.unit_type)) + u32::from(builds)
        });
        let queued = view.jobs.iter().map(|job| match job.item {
            QueuedItem::Unit(product) => u32::from(types.contains(&product)),
            // A structure turning into a counted type is counted as what it is already.
            QueuedItem::Morph(target) => {
                u32::from(types.contains(&target) && !self.counts_already(target, types))
            }
            QueuedItem::Research(_) => 0,
        });
        let growing = view
            .unit_morphs
            .iter()
            .filter(|morph| types.contains(&morph.target))
            .map(|morph| u32::from(morph.count));
        standing.chain(queued).chain(growing).sum()
    }

    /// Whether `unit` stands without power where no base is any more.
    pub fn is_given_up(&self, unit: &OwnUnitView) -> bool {
        let is_near = |hall: &OwnUnitView| hall.position.distance(unit.position) <= BASE_RADIUS;
        unit.unpowered && !self.halls().any(|(hall, _)| is_near(hall))
    }

    /// Whether some type of `types` turns into `target`, so that its morph adds nothing.
    fn counts_already(&self, target: UnitTypeId, types: &BTreeSet<UnitTypeId>) -> bool {
        types.iter().any(|&source| {
            source != target
                && self
                    .sight
                    .archetype(source)
                    .is_some_and(|source| self.sight.catalog().morph_spec(source, target).is_some())
        })
    }
}

/// The node `unit` gathers from, if that is its order.
pub(crate) fn gathers(unit: &OwnUnitView) -> Option<ResourceNodeId> {
    match unit.order {
        Some(UnitOrder::Harvest { target }) => Some(target),
        _ => None,
    }
}
