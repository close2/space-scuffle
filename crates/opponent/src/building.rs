//! Meeting goals: raising structures, training units, morphs and research, and where to build.
//!
//! # Responsibility
//! [`Building::pursue`] works through the script's goals in order; [`Building::make`] makes one
//! thing by its [`Recipe`]; the site search finds room for structures (plan
//! `2026-12-21-scripted-opponent` D-4, D-6).
//!
//! # How it fits
//! The economy asks for supply providers here, the army for its units, so every purchase takes the
//! same path through the turn's budget.
//!
//! # Invariants
//! - A goal whose price is not there yet is saved for: less important purchases of the same
//!   decision get only what is left beyond it. A goal that is locked, or has no idle producer or no
//!   free gas node, is passed over and saves nothing, so it can never stall the rest. Open ground
//!   is looked for only once the price is there.
//! - While the match stalls nothing is saved for, since nobody has an income: what can be paid is
//!   bought. A player about to be revealed buys and saves for nothing but a hall.
//! - No site is taken that shuts in the widest units of a producer (`exits`), as long as there is
//!   another.
//! - A site is ordered only where the placement ghost accepts it. A site whose builder gave up is
//!   left alone for [`SITE_RETRY_TICKS`].

use crate::economy::BASE_RADIUS;
use crate::exits::{Producer, Yard};
use crate::expansion::{hall_site, progress, Expansion};
use crate::ground::Ground;
use crate::script::{hatches, Goal, Recipe, Strategy, Subject};
use crate::sight::{centre_of, corner_of, corners_near, footprint};
use crate::turn::{Budget, Price, Turn};
use sim_core::UnitArchetype;
use sim_types::{
    CommandSubject, EntityId, MoverType, OwnUnitView, ResourceKind, SimScalar, SimVec2, UnitOrder,
    UnitTypeId,
};
use std::collections::{BTreeMap, BTreeSet};

/// Ticks a site is left alone after a builder could not raise anything on it.
const SITE_RETRY_TICKS: u32 = 750;

/// Farthest cell from the base's centre, along either axis, the site search looks at.
const SITE_SEARCH_CELLS: u32 = 18;

/// Free cells between two structures where the base has room.
const STRUCTURE_GAP: u32 = 1;

/// Points sampled on the lane from a hall to a node to keep it clear.
const LANE_SAMPLES: i32 = 32;

/// A structure type at a minimum-corner cell.
type Site = (UnitTypeId, (u32, u32));

/// What the opponent remembers of its construction work.
#[derive(Debug, Clone, Default)]
pub(crate) struct Building {
    /// The sites builders are walking to, by builder.
    walking: BTreeMap<EntityId, Site>,
    /// Sites that failed, with the tick from which they may be tried again.
    refused: BTreeMap<Site, u32>,
    /// The centre of the base structures are raised around, world units.
    pub base: SimVec2,
    /// Start locations of the other players, world units.
    starts: Vec<SimVec2>,
    /// The fields held and lost.
    expansion: Expansion,
    /// The structures that train a unit of the script's too wide for [`STRUCTURE_GAP`], with the
    /// cells the widest one needs.
    wide: BTreeMap<UnitTypeId, u32>,
    /// Whether `wide` is filled.
    is_measured: bool,
}

impl Building {
    /// Construction around the start location `base`; `starts` are those of the other players,
    /// world units.
    pub fn new(base: SimVec2, starts: Vec<SimVec2>) -> Self {
        Self {
            base,
            starts,
            ..Self::default()
        }
    }

    /// Learns what became of the walking builders and of the bases, follows the first standing
    /// hall, replaces a last hall that fell, and sends workers to foundations nobody works on.
    pub fn review(&mut self, turn: &mut Turn<'_, '_>, ground: &Ground, strategy: &Strategy) {
        self.measure(turn, strategy);
        let now = turn.sight.view.tick.0;
        self.refused.retain(|_, until| *until > now);
        if let Some((hall, _)) = turn.halls().next() {
            self.base = hall.position;
        }
        let forces = turn.sight.forces;
        let refused = &mut self.refused;
        self.walking.retain(|builder, (structure, corner)| {
            let walking = forces.own_unit(*builder).is_some_and(|unit| {
                matches!(unit.order, Some(UnitOrder::Build { structure_type, cell_x, cell_y })
                    if structure_type == *structure && (cell_x, cell_y) == *corner)
            });
            let laid = || {
                let size = turn.sight.archetype(*structure).and_then(footprint);
                size.is_some_and(|size| {
                    forces.own.iter().any(|unit| {
                        unit.unit_type == *structure && unit.position == centre_of(*corner, size)
                    })
                })
            };
            if !walking && !laid() {
                refused.insert((*structure, *corner), now.saturating_add(SITE_RETRY_TICKS));
            }
            walking
        });
        self.expansion.review(turn, ground, strategy);
        if !self.restore_income(turn, ground, strategy) {
            self.restore_hall(turn, strategy);
        }
        resume_foundations(turn);
        self.restore_power(turn, strategy);
    }

    /// Raises a power source, where the supply provider is one, beside a structure of a standing
    /// base that lost its power; or at the base itself when it has none and the powered
    /// structures were lost elsewhere, so that new ones find a site.
    fn restore_power(&mut self, turn: &mut Turn<'_, '_>, strategy: &Strategy) {
        let Subject::Type(kind) = strategy.provider.subject else {
            return;
        };
        let Some(source) = turn.sight.archetype(kind) else {
            return;
        };
        let radii = source.capabilities.power_sources.iter().map(|f| f.radius);
        let (Some(radius), Some(size)) = (radii.max(), footprint(source)) else {
            return;
        };
        let own = &turn.sight.forces.own;
        if !own.iter().any(|unit| unit.unpowered) {
            return;
        }
        let raised = own.iter().filter(|unit| unit.unit_type == kind);
        let walking = self
            .walking
            .values()
            .filter(|(structure, _)| *structure == kind);
        let sources: Vec<SimVec2> = raised
            .map(|unit| unit.position)
            .chain(walking.map(|(_, corner)| centre_of(*corner, size)))
            .collect();
        let has_source = |place: SimVec2, reach: SimScalar| {
            sources.iter().any(|source| source.distance(place) <= reach)
        };
        // One with a source beside it waits for that to be finished.
        let is_dark = |unit: &&OwnUnitView| {
            unit.unpowered && !turn.is_given_up(unit) && !has_source(unit.position, radius)
        };
        let place = own.iter().find(is_dark).map(|unit| unit.position);
        if let Some(place) = place {
            let site = self.site_beside(turn, kind, size, place, radius);
            self.raise_at(turn, kind, site);
        } else if !has_source(self.base, BASE_RADIUS) && turn.halls().next().is_some() {
            self.raise(turn, kind);
        }
    }

    /// The accepted site for `structure` nearest `place`, at most `reach` from it, on its level
    /// and off the mining lanes.
    fn site_beside(
        &self,
        turn: &Turn<'_, '_>,
        structure: UnitTypeId,
        size: (u32, u32),
        place: SimVec2,
        reach: SimScalar,
    ) -> Option<(u32, u32)> {
        let sight = turn.sight;
        let level = sight.frame.cell_of(place);
        let lanes = self.mining_lanes(turn);
        let cells = reach.saturating_to_u32();
        let mut sites: Vec<_> = corners_near(place, size, cells, sight.map_size())
            .filter(|&corner| centre_of(corner, size).distance(place) <= reach)
            .collect();
        sites.sort_by_cached_key(|&corner| {
            let centre = centre_of(corner, size);
            (centre.distance_sq(place), sight.frame.rank(centre))
        });
        sites.into_iter().find(|&corner| {
            self.is_open((structure, corner))
                && sight.same_level(corner, level)
                && !Block { corner, size }
                    .cells()
                    .any(|cell| lanes.contains(&cell))
                && sight.site_is_free(structure, corner)
        })
    }

    /// While the match stalls, sends a worker to raise a hall at a free field if no base has
    /// minerals left and the money is there, whatever supply the script waits for. Returns whether
    /// one was sent.
    fn restore_income(
        &mut self,
        turn: &mut Turn<'_, '_>,
        ground: &Ground,
        strategy: &Strategy,
    ) -> bool {
        if !turn.sight.is_stalling() || self.expansion.bases(turn.sight, ground) > 0 {
            return false;
        }
        let goal = strategy.goals.iter().find(|goal| goal.new_base);
        goal.is_some_and(|goal| self.expand(turn, strategy, ground, goal))
    }

    /// Raises a hall before anything else when the last one fell: without one nothing comes in.
    /// While the player's own reveal nears, builders of other things are stopped if the hall wants
    /// for their money or their hands, and a hall that cannot be begun yet is saved for.
    fn restore_hall(&mut self, turn: &mut Turn<'_, '_>, strategy: &Strategy) {
        let is_hall = |goal: &&Goal| match goal.subject {
            Subject::Type(kind) => {
                let kind = turn.sight.archetype(kind);
                kind.is_some_and(|kind| kind.capabilities.is_resource_dropoff)
            }
            Subject::Upgrade(_) => false,
        };
        let goal = strategy.goals.iter().find(is_hall);
        let Some(goal) = goal.filter(|goal| turn.count(&goal.counts) == 0) else {
            return;
        };
        if self.make(turn, goal) || !turn.sight.is_reveal_near() {
            return;
        }
        let Subject::Type(hall) = goal.subject else {
            return;
        };
        let Some(price) = price_of(turn, CommandSubject::Raise(hall)) else {
            return;
        };
        let has_hands = turn.workers().any(|worker| is_at_hand(turn, worker));
        let is_short = !turn.budget.covers(price);
        let could_pay = Budget::bank(&turn.sight.view.status).covers(price);
        if could_pay && (is_short || !has_hands) && turn.stop_builders(!has_hands) {
            self.walking.clear();
            if self.make(turn, goal) {
                return;
            }
        }
        turn.budget.take(price);
    }

    /// Works through the goals in order. The first unmet goal whose supply is not reached yet is
    /// taken early once the bank covers it twice, so money never lies idle for want of supply, or
    /// once while the match stalls. No
    /// new base is begun while the player is `pressed` by enemies at home.
    pub fn pursue(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        ground: &Ground,
        pressed: bool,
    ) {
        let used = turn.sight.view.status.supply_used;
        let mut early = false;
        for goal in &strategy.goals {
            if goal.new_base && pressed {
                continue;
            }
            let have = progress(turn, ground, &self.expansion, goal);
            if goal.from_supply > used {
                // One that cannot be had for another reason than money lets the next one try.
                if let Some(spare) = can_spare(turn, goal).filter(|_| have < goal.count && !early) {
                    let waits = !spare && !turn.sight.is_stalling();
                    early = waits || self.advance_goal(turn, strategy, ground, goal);
                }
                continue;
            }
            for _ in have..goal.count {
                if !self.advance_goal(turn, strategy, ground, goal) {
                    break;
                }
            }
        }
    }

    /// Orders one more of what `goal` asks for, or saves for it. Returns whether it was ordered.
    fn advance_goal(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        ground: &Ground,
        goal: &Goal,
    ) -> bool {
        if goal.new_base {
            self.expand(turn, strategy, ground, goal)
        } else {
            self.make(turn, goal)
        }
    }

    /// Sends a worker to raise `goal`'s hall at the best free field, or saves for it. Without a
    /// free field nothing is saved.
    fn expand(
        &mut self,
        turn: &mut Turn<'_, '_>,
        strategy: &Strategy,
        ground: &Ground,
        goal: &Goal,
    ) -> bool {
        let Subject::Type(hall) = goal.subject else {
            return false;
        };
        let free = self
            .expansion
            .free_fields(turn, ground, strategy, self.base, &self.starts);
        let Some(price) = price_of(turn, CommandSubject::Raise(hall)).filter(|_| !free.is_empty())
        else {
            return false;
        };
        if !turn.budget.covers(price) {
            turn.save(price);
            return false;
        }
        let Some(size) = turn.sight.archetype(hall).and_then(footprint) else {
            return false;
        };
        for index in free {
            let site = ground
                .fields()
                .get(index)
                .and_then(|field| hall_site(turn, self, field, hall, size));
            let Some(corner) = site else {
                self.expansion.shelve(turn, strategy, index);
                continue;
            };
            let builder = self.send_builder(turn, hall, corner, price);
            if let Some(builder) = builder {
                self.expansion.promise(index, builder);
            }
            return builder.is_some();
        }
        false
    }

    /// Orders one more of `goal`'s subject if it can be had now, and saves for it if only money
    /// is missing. Returns whether something was ordered.
    pub fn make(&mut self, turn: &mut Turn<'_, '_>, goal: &Goal) -> bool {
        match (goal.subject, goal.recipe) {
            (Subject::Type(structure), Recipe::Raise) => self.raise(turn, structure),
            (Subject::Type(unit), Recipe::Produce) => produce(turn, unit),
            (Subject::Type(into), _) => morph(turn, into),
            (Subject::Upgrade(upgrade), _) => research(turn, upgrade),
        }
    }

    /// Sends the nearest worker to raise `structure` at the best site.
    fn raise(&mut self, turn: &mut Turn<'_, '_>, structure: UnitTypeId) -> bool {
        let Some(archetype) = turn.sight.archetype(structure) else {
            return false;
        };
        let Some(size) = footprint(archetype) else {
            return false;
        };
        if archetype.capabilities.is_gas_extractor {
            let site = self.gas_site(turn, structure, size);
            return self.raise_at(turn, structure, site);
        }
        // The search for open ground is dear, so the money comes first.
        if !can_pay_or_save(turn, structure) {
            return false;
        }
        let site = self.open_site(turn, structure, size);
        self.raise_at(turn, structure, site)
    }

    /// Sends the nearest worker to raise `structure` at `site`, or saves for it. Without a site
    /// nothing is saved.
    fn raise_at(
        &mut self,
        turn: &mut Turn<'_, '_>,
        structure: UnitTypeId,
        site: Option<(u32, u32)>,
    ) -> bool {
        let Some(corner) = site.filter(|_| can_pay_or_save(turn, structure)) else {
            return false;
        };
        let price = price_of(turn, CommandSubject::Raise(structure));
        price.is_some_and(|price| self.send_builder(turn, structure, corner, price).is_some())
    }

    /// Pays for `structure` and sends the nearest worker that can raise it, one without a load if
    /// possible, to the minimum corner `corner`. Returns the worker, `None` if none is free.
    fn send_builder(
        &mut self,
        turn: &mut Turn<'_, '_>,
        structure: UnitTypeId,
        corner: (u32, u32),
        price: Price,
    ) -> Option<EntityId> {
        let archetype = turn.sight.archetype(structure)?;
        let centre = centre_of(corner, footprint(archetype)?);
        let laden = &turn.sight.view.laden;
        let builder = turn
            .workers()
            .filter(|worker| {
                is_at_hand(turn, worker)
                    && turn
                        .sight
                        .archetype(worker.unit_type)
                        .is_some_and(|kind| kind.can_raise(archetype))
            })
            .min_by_key(|worker| {
                (
                    laden.binary_search(&worker.entity).is_ok(),
                    worker.position.distance_sq(centre),
                    worker.entity,
                )
            })
            .map(|worker| worker.entity)?;
        turn.budget.take(price);
        self.walking.insert(builder, (structure, corner));
        turn.order(
            vec![builder],
            UnitOrder::Build {
                structure_type: structure,
                cell_x: corner.0,
                cell_y: corner.1,
            },
        );
        Some(builder)
    }

    /// Whether `site` may be tried: it did not fail lately and no builder is on the way to it.
    pub fn is_open(&self, site: Site) -> bool {
        !self.refused.contains_key(&site) && !self.walking.values().any(|taken| *taken == site)
    }

    /// The free gas node nearest a finished hall that takes `extractor`.
    fn gas_site(
        &self,
        turn: &Turn<'_, '_>,
        extractor: UnitTypeId,
        size: (u32, u32),
    ) -> Option<(u32, u32)> {
        let halls: Vec<_> = turn.halls().map(|(hall, _)| hall.position).collect();
        let mut nodes: Vec<_> = turn
            .sight
            .standing_nodes()
            .filter(|(_, kind, _)| *kind == ResourceKind::Gas)
            .filter_map(|(id, _, place)| {
                let hall = halls.iter().map(|hall| hall.distance(place)).min()?;
                (hall <= BASE_RADIUS).then_some((hall, id, place))
            })
            .collect();
        nodes.sort_unstable_by_key(|(distance, id, _)| (*distance, *id));
        nodes
            .into_iter()
            .filter_map(|(_, _, place)| corner_of(place, size))
            .find(|&corner| {
                self.is_open((extractor, corner)) && turn.sight.site_is_free(extractor, corner)
            })
    }

    /// The accepted site nearest the base that leaves a cell free around other structures and
    /// keeps the mining lanes clear; without one, the nearest that only keeps the lanes clear.
    /// A hall raised after the last one fell takes that one's place.
    fn open_site(
        &self,
        turn: &Turn<'_, '_>,
        structure: UnitTypeId,
        size: (u32, u32),
    ) -> Option<(u32, u32)> {
        let is_hall = |kind: &UnitArchetype| kind.capabilities.is_resource_dropoff;
        if turn.sight.archetype(structure).is_some_and(is_hall) && turn.halls().next().is_none() {
            // The first hall stood where its field wants it, across every lane.
            let old = corner_of(self.base, size).filter(|&corner| {
                self.is_open((structure, corner)) && turn.sight.site_is_free(structure, corner)
            });
            if old.is_some() {
                return old;
            }
        }
        let lanes = self.mining_lanes(turn);
        let blocks = self.occupied(turn);
        let sites = self.sites_by_distance(turn, size);
        let fits = |corner: (u32, u32), gap: u32| {
            let cells = Block { corner, size };
            self.is_open((structure, corner))
                && !cells.cells().any(|cell| lanes.contains(&cell))
                && !blocks.iter().any(|block| block.is_within(cells, gap))
                && turn.sight.site_is_free(structure, corner)
        };
        let yard = self.yard(turn, &blocks);
        let producers = self.producers(turn);
        let present = yard.traps(&producers);
        let shuts_in = |corner: (u32, u32)| {
            let site = Block { corner, size };
            let mut producers = producers.clone();
            producers.extend(self.producer_of(structure, site));
            if producers.is_empty() {
                return false;
            }
            let mut yard = yard.clone();
            for cell in site.cells() {
                yard.free.remove(&cell);
            }
            !yard.traps(&producers).is_subset(&present)
        };
        // A base so full that every site shuts a unit in is built on all the same.
        let find = |gap: u32, open: bool| {
            let mut sites = sites.iter().copied();
            sites.find(|&corner| fits(corner, gap) && !(open && shuts_in(corner)))
        };
        find(STRUCTURE_GAP, true)
            .or_else(|| find(0, true))
            .or_else(|| find(STRUCTURE_GAP, false))
            .or_else(|| find(0, false))
    }

    /// The free ground of the base's level within the site search, `blocks` taken out. Empty when
    /// the script's army has no unit too wide for the gap between structures.
    fn yard(&self, turn: &Turn<'_, '_>, blocks: &[Block]) -> Yard {
        if self.wide.is_empty() {
            return Yard::default();
        }
        let level = turn.sight.frame.cell_of(self.base);
        let cells = corners_near(self.base, (1, 1), SITE_SEARCH_CELLS, turn.sight.map_size());
        let mut free: BTreeSet<_> = cells
            .filter(|&cell| turn.sight.is_ground(cell) && turn.sight.same_level(cell, level))
            .collect();
        for cell in blocks.iter().flat_map(|block| block.cells()) {
            free.remove(&cell);
        }
        Yard { free }
    }

    /// The player's structures that train a unit too wide for the gap between structures.
    fn producers(&self, turn: &Turn<'_, '_>) -> Vec<Producer> {
        let own = turn.sight.own().filter_map(|(unit, archetype)| {
            let size = footprint(archetype)?;
            let corner = corner_of(unit.position, size)?;
            self.producer_of(unit.unit_type, Block { corner, size })
        });
        own.collect()
    }

    fn producer_of(&self, structure: UnitTypeId, block: Block) -> Option<Producer> {
        self.wide.get(&structure).map(|&unit_side| Producer {
            corner: block.corner,
            size: block.size,
            unit_side,
        })
    }

    /// Notes which structures train the script's wide units, the first time only. A level that does
    /// not keep their exits free knows of none.
    fn measure(&mut self, turn: &Turn<'_, '_>, strategy: &Strategy) {
        if std::mem::replace(&mut self.is_measured, true) || !strategy.keeps_exits {
            return;
        }
        let catalog = turn.sight.catalog();
        for unit in strategy
            .army
            .iter()
            .filter_map(|share| turn.sight.archetype(share.unit))
        {
            // Rounded, for the corners of structures are: a body a little over a cell gets through.
            let half = SimScalar::ONE / SimScalar::from_i32(2);
            let side = (unit.collision_radius + unit.collision_radius + half).saturating_to_u32();
            if side <= STRUCTURE_GAP || unit.default_locomotion.mover_type == MoverType::Air {
                continue;
            }
            for structure in catalog.archetypes() {
                if structure.trains_units.contains(&unit.slug) {
                    let widest = self.wide.entry(structure.unit_type_id).or_default();
                    *widest = side.max(*widest);
                }
            }
        }
    }

    /// Every minimum corner of the search square, nearest its centre to the base first.
    fn sites_by_distance(&self, turn: &Turn<'_, '_>, size: (u32, u32)) -> Vec<(u32, u32)> {
        let frame = turn.sight.frame;
        let near = corners_near(self.base, size, SITE_SEARCH_CELLS, turn.sight.map_size());
        let mut sites: Vec<_> = near.collect();
        sites.sort_by_cached_key(|&corner| {
            let centre = centre_of(corner, size);
            (centre.distance_sq(self.base), frame.rank(centre))
        });
        sites
    }

    /// The cells workers cross between the halls and the nodes of their bases.
    fn mining_lanes(&self, turn: &Turn<'_, '_>) -> BTreeSet<(u32, u32)> {
        let mut halls: Vec<_> = turn.halls().map(|(hall, _)| hall.position).collect();
        if halls.is_empty() {
            halls.push(self.base);
        }
        let mut lanes = BTreeSet::new();
        for hall in halls {
            for (_, _, node) in turn.sight.nodes() {
                if hall.distance(node) > BASE_RADIUS {
                    continue;
                }
                let step = (node - hall) / LANE_SAMPLES;
                let mut point = hall;
                for _ in 0..=LANE_SAMPLES {
                    lanes.insert(turn.sight.frame.cell_of(point));
                    point += step;
                }
            }
        }
        lanes
    }

    /// The ground of the player's structures, and of those builders are walking to.
    fn occupied(&self, turn: &Turn<'_, '_>) -> Vec<Block> {
        let standing = turn.sight.own().filter_map(|(unit, archetype)| {
            let size = footprint(archetype)?;
            Some(Block {
                corner: corner_of(unit.position, size)?,
                size,
            })
        });
        let promised = self.walking.values().filter_map(|&(structure, corner)| {
            let size = footprint(turn.sight.archetype(structure)?)?;
            Some(Block { corner, size })
        });
        standing.chain(promised).collect()
    }
}

/// A rectangle of cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Block {
    corner: (u32, u32),
    size: (u32, u32),
}

impl Block {
    fn cells(self) -> impl Iterator<Item = (u32, u32)> {
        let ((x, y), (width, height)) = (self.corner, self.size);
        (y..y + height).flat_map(move |y| (x..x + width).map(move |x| (x, y)))
    }

    /// Whether fewer than `gap` free cells separate the two, or they overlap.
    fn is_within(self, other: Self, gap: u32) -> bool {
        let near =
            |a: u32, a_size: u32, b: u32, b_size: u32| a < b + b_size + gap && b < a + a_size + gap;
        near(self.corner.0, self.size.0, other.corner.0, other.size.0)
            && near(self.corner.1, self.size.1, other.corner.1, other.size.1)
    }
}

/// The price of `subject` if nothing but money or supply could refuse it.
fn price_of(turn: &Turn<'_, '_>, subject: CommandSubject) -> Option<Price> {
    turn.option(subject)
        .filter(|option| option.lock.is_none())
        .map(Price::from)
}

/// Whether `structure` can be raised and paid now. Saves for it if only money is missing.
fn can_pay_or_save(turn: &mut Turn<'_, '_>, structure: UnitTypeId) -> bool {
    let Some(price) = price_of(turn, CommandSubject::Raise(structure)) else {
        return false;
    };
    let is_paid = turn.budget.covers(price);
    // Without a hall no more will come in, so waiting for it would only waste the rest.
    if !is_paid && turn.halls().next().is_some() {
        turn.save(price);
    }
    is_paid
}

/// The price of training or hatching one `unit`, if nothing but money or supply could refuse it.
pub(crate) fn price_of_unit(turn: &Turn<'_, '_>, unit: UnitTypeId) -> Option<Price> {
    price_of(turn, CommandSubject::Train(unit))
        .or_else(|| price_of(turn, CommandSubject::Morph(unit)))
}

/// Whether what is left of the budget covers `goal`'s subject twice; `None` if it is locked or
/// done.
fn can_spare(turn: &Turn<'_, '_>, goal: &Goal) -> Option<bool> {
    let subject = match (goal.subject, goal.recipe) {
        (Subject::Type(kind), Recipe::Raise) => CommandSubject::Raise(kind),
        (Subject::Type(kind), Recipe::Produce) => CommandSubject::Train(kind),
        (Subject::Type(kind), _) => CommandSubject::Morph(kind),
        (Subject::Upgrade(upgrade), _) => CommandSubject::Research(upgrade),
    };
    price_of(turn, subject).map(|price| {
        let mut left = turn.budget;
        left.take(price);
        turn.budget.covers(price) && left.covers(price)
    })
}

/// Whether `unit` could start a job now: finished, powered, and nothing in its queue.
fn is_idle_producer(turn: &Turn<'_, '_>, unit: &OwnUnitView) -> bool {
    unit.completed
        && !unit.unpowered
        && turn.is_free(unit)
        && turn.sight.view.queue_of(unit.entity).is_none()
}

/// Pays `price` with one order to `producer`, or saves for it. Returns whether it was ordered.
fn buy(turn: &mut Turn<'_, '_>, producer: EntityId, price: Price, order: UnitOrder) -> bool {
    if turn.budget.free_supply < price.supply {
        // The economy's provider ends this wait; saving money would only delay it.
        return false;
    }
    let paid = turn.budget.covers(price);
    if paid {
        turn.budget.take(price);
        turn.order(vec![producer], order);
    } else {
        turn.save(price);
    }
    paid
}

/// Trains one `unit` at an idle producer, or from a larva of a spawner that has one left. Returns
/// whether it was ordered; saves for it if a producer waits and only money is missing.
pub(crate) fn produce(turn: &mut Turn<'_, '_>, unit: UnitTypeId) -> bool {
    let Some(target) = turn.sight.archetype(unit) else {
        return false;
    };
    let order = UnitOrder::Produce { unit_type: unit };
    if let Some(price) = price_of(turn, CommandSubject::Train(unit)) {
        let producer = turn
            .sight
            .own()
            .find(|(structure, archetype)| {
                archetype.trains_units.contains(&target.slug) && is_idle_producer(turn, structure)
            })
            .map(|(structure, _)| structure.entity);
        if let Some(producer) = producer {
            return buy(turn, producer, price, order);
        }
    }
    let Some(price) = price_of(turn, CommandSubject::Morph(unit)) else {
        return false;
    };
    // The larva itself is ordered, so that two orders of one decision take two larvae.
    let larva = turn
        .sight
        .view
        .larva
        .iter()
        .filter(|larva| {
            turn.sight
                .forces
                .own_unit(larva.larva_of)
                .and_then(|spawner| turn.sight.archetype(spawner.unit_type))
                .is_some_and(|spawner| hatches(turn.sight.catalog(), spawner, target))
        })
        .find(|larva| {
            turn.sight
                .forces
                .own_unit(larva.entity)
                .is_some_and(|unit| turn.is_free(unit))
        })
        .map(|larva| larva.entity);
    larva.is_some_and(|larva| buy(turn, larva, price, UnitOrder::Morph { into: unit }))
}

/// Turns one standing unit or idle structure into `into`.
pub(crate) fn morph(turn: &mut Turn<'_, '_>, into: UnitTypeId) -> bool {
    let Some(price) = price_of(turn, CommandSubject::Morph(into)) else {
        return false;
    };
    let source = turn
        .sight
        .own()
        .find(|(unit, archetype)| {
            is_idle_producer(turn, unit)
                && turn.sight.catalog().morph_spec(archetype, into).is_some()
        })
        .map(|(unit, _)| unit.entity);
    source.is_some_and(|source| buy(turn, source, price, UnitOrder::Morph { into }))
}

/// Researches `upgrade` at an idle structure, unless it is researched or on the way.
fn research(turn: &mut Turn<'_, '_>, upgrade: u32) -> bool {
    let subject = CommandSubject::Research(upgrade);
    let Some(price) = price_of(turn, subject) else {
        return false;
    };
    let Some(slug) = turn.sight.upgrade_slug(upgrade) else {
        return false;
    };
    let researches =
        |archetype: &UnitArchetype| archetype.researches_upgrades.iter().any(|own| own == slug);
    let structure = turn
        .sight
        .own()
        .find(|(unit, archetype)| researches(archetype) && is_idle_producer(turn, unit))
        .map(|(unit, _)| unit.entity);
    structure.is_some_and(|structure| buy(turn, structure, price, UnitOrder::Research { upgrade }))
}

/// Whether `worker` takes orders and raises nothing yet.
fn is_at_hand(turn: &Turn<'_, '_>, worker: &OwnUnitView) -> bool {
    turn.is_free(worker)
        && !matches!(
            worker.order,
            Some(UnitOrder::Build { .. } | UnitOrder::Construct { .. })
        )
}

/// Sends the nearest worker to every foundation that needs a builder and has none.
fn resume_foundations(turn: &mut Turn<'_, '_>) {
    let abandoned: Vec<(EntityId, SimVec2)> = turn
        .sight
        .forces
        .own
        .iter()
        .filter(|unit| unit.needs_builder)
        .filter(|foundation| {
            !turn.workers().any(|worker| {
                matches!(worker.order, Some(UnitOrder::Construct { foundation: target })
                    if target == foundation.entity)
            })
        })
        .map(|unit| (unit.entity, unit.position))
        .collect();
    for (foundation, place) in abandoned {
        let builder = turn
            .workers()
            .filter(|worker| is_at_hand(turn, worker))
            .map(|worker| (worker.position.distance_sq(place), worker.entity))
            .min();
        if let Some((_, builder)) = builder {
            turn.order(vec![builder], UnitOrder::Construct { foundation });
        }
    }
}
