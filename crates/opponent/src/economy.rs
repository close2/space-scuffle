//! Mining, gas, workers and supply.
//!
//! # Responsibility
//! Keeps every worker gathering, every finished extractor staffed, the worker count at the
//! script's target and free supply above its margin (plan `2026-12-21-scripted-opponent` D-5).
//!
//! # Invariants
//! - Nodes the player has seen spent are not gathered from, nor are those of a base that is lost.
//! - At most one worker a decision leaves a crowded node, so crews do not swing to and fro.
//! - Ties are broken by distance and then by ID, so equal views give equal orders.

use crate::building::Building;
use crate::script::{Strategy, Subject};
use crate::turn::{gathers, Turn};
use sim_types::{EntityId, ResourceKind, ResourceNodeId, SimScalar, SimVec2, Supply, UnitOrder};
use std::collections::{BTreeMap, BTreeSet};

/// How far from a hall, in world units, a resource node still belongs to its base.
pub(crate) const BASE_RADIUS: SimScalar = SimScalar::from_i32(22);

/// Workers one mineral node keeps busy: one gathers while the other walks.
const WORKERS_PER_NODE: u32 = 2;

/// Workers at one mineral node from which one is sent to a node short of its crew.
const CROWD: u32 = 3;

/// Orders the economy's part of `turn`, supply and workers first. While `workers_fight` those
/// that replace the fallen come before all else, more of them than the minerals need.
pub(crate) fn run(
    turn: &mut Turn<'_, '_>,
    strategy: &Strategy,
    building: &mut Building,
    workers_fight: bool,
) {
    let coming = workers_coming(turn, strategy);
    if workers_fight {
        rebuild_workers(turn, strategy, strategy.workers, coming.saturating_add(1));
        keep_supply(turn, strategy, building);
    } else if coming < strategy.rebuild_workers {
        let wanted = employable(turn, strategy);
        rebuild_workers(turn, strategy, wanted, strategy.rebuild_workers);
        keep_supply(turn, strategy, building);
    } else {
        keep_supply(turn, strategy, building);
        let wanted = employable(turn, strategy).min(before_army(turn, strategy));
        train_workers(turn, strategy, wanted);
    }
}

/// Trains up to `wanted` workers and saves for those still missing to `floor`: without them
/// nothing else would ever be paid for. Saves nothing while supply is what is missing.
fn rebuild_workers(turn: &mut Turn<'_, '_>, strategy: &Strategy, wanted: u32, floor: u32) {
    let have = train_workers(turn, strategy, wanted);
    let price = crate::building::price_of_unit(turn, strategy.worker);
    // In a stalemate only workers that would find work are worth waiting for.
    let floor = if turn.sight.is_stalling() {
        floor.min(wanted)
    } else {
        floor
    };
    for _ in have..floor.min(strategy.workers) {
        if let Some(price) = price.filter(|price| turn.budget.free_supply >= price.supply) {
            turn.budget.take(price);
        }
    }
}

/// The player's workers and those being made.
fn workers_coming(turn: &Turn<'_, '_>, strategy: &Strategy) -> u32 {
    let kind = BTreeSet::from([strategy.worker]);
    let growing = turn
        .count(&kind)
        .saturating_sub(u32::try_from(standing(turn, strategy)).unwrap_or(u32::MAX));
    growing.saturating_add(u32::try_from(turn.workers().count()).unwrap_or(u32::MAX))
}

/// Makes a provider when free supply, counting what providers on the way will add, falls under
/// the margin.
fn keep_supply(turn: &mut Turn<'_, '_>, strategy: &Strategy, building: &mut Building) {
    let status = &turn.sight.view.status;
    if status.supply_max >= sim_core::production::STANDARD_SUPPLY_CAP {
        return;
    }
    let provider = &strategy.provider;
    let finished = turn
        .sight
        .forces
        .own
        .iter()
        .filter(|unit| unit.completed && provider.counts.contains(&unit.unit_type))
        .count();
    let on_the_way = turn
        .count(&provider.counts)
        .saturating_sub(u32::try_from(finished).unwrap_or(u32::MAX));
    let adds = match provider.subject {
        Subject::Type(unit_type) => turn.sight.archetype(unit_type),
        Subject::Upgrade(_) => None,
    }
    .map_or(Supply::ZERO, |archetype| archetype.supply_provided);
    let coming = adds.checked_mul(on_the_way).unwrap_or(Supply::ZERO);
    let free = status
        .supply_max
        .checked_add(coming)
        .unwrap_or(status.supply_max)
        .saturating_sub(status.supply_used);
    let growth =
        u64::from(status.supply_used.halves()) * u64::from(strategy.supply_ahead_percent) / 100;
    let margin = u64::from(strategy.supply_margin.halves()) + growth;
    if u64::from(free.halves()) < margin {
        building.make(turn, provider);
    }
}

/// The workers the script wants, as far as the nodes can use them.
fn employable(turn: &Turn<'_, '_>, strategy: &Strategy) -> u32 {
    let nodes = base_nodes(turn, ResourceKind::Mineral).len();
    let extractors = staffed_extractors(turn).len();
    let useful = u32::try_from(nodes)
        .unwrap_or(u32::MAX)
        .saturating_mul(WORKERS_PER_NODE)
        .saturating_add(
            strategy
                .gas_workers
                .saturating_mul(u32::try_from(extractors).unwrap_or(u32::MAX)),
        );
    let useful = u64::from(useful) * u64::from(strategy.saturation_percent) / 100;
    strategy
        .workers
        .min(u32::try_from(useful).unwrap_or(u32::MAX))
}

/// The most workers to train before more of the army stands; no limit once it does, or without a
/// pause in the script.
fn before_army(turn: &Turn<'_, '_>, strategy: &Strategy) -> u32 {
    strategy
        .army_first
        .filter(|pause| {
            let enough = Supply::checked_whole(pause.army).unwrap_or(Supply::MAX);
            crate::army::supply_made(turn, strategy) < enough
        })
        .map_or(u32::MAX, |pause| pause.workers)
}

/// Trains one worker at each idle hall, up to `wanted`. Returns how many there will be.
fn train_workers(turn: &mut Turn<'_, '_>, strategy: &Strategy, wanted: u32) -> u32 {
    let mut have = workers_coming(turn, strategy);
    while have < wanted && crate::building::produce(turn, strategy.worker) {
        have += 1;
    }
    have
}

/// Own entities of the worker's type, whatever they do.
fn standing(turn: &Turn<'_, '_>, strategy: &Strategy) -> usize {
    let own = &turn.sight.forces.own;
    own.iter()
        .filter(|unit| unit.unit_type == strategy.worker)
        .count()
}

/// The standing nodes of `kind` that belong to a base of the player.
pub(crate) fn base_nodes(
    turn: &Turn<'_, '_>,
    kind: ResourceKind,
) -> Vec<(ResourceNodeId, SimVec2)> {
    let halls: Vec<_> = turn.halls().map(|(hall, _)| hall.position).collect();
    turn.sight
        .standing_nodes()
        .filter(|(_, found, position)| {
            *found == kind
                && halls
                    .iter()
                    .any(|hall| hall.distance(*position) <= BASE_RADIUS)
        })
        .map(|(id, _, position)| (id, position))
        .collect()
}

/// The gas nodes under the player's finished extractors that still hold gas.
fn staffed_extractors(turn: &Turn<'_, '_>) -> Vec<(ResourceNodeId, SimVec2)> {
    let extractors: Vec<_> = turn
        .sight
        .own()
        .filter(|(unit, archetype)| unit.completed && archetype.capabilities.is_gas_extractor)
        .map(|(unit, _)| unit.position)
        .collect();
    turn.sight
        .standing_nodes()
        .filter(|(_, kind, position)| {
            *kind == ResourceKind::Gas
                && extractors
                    .iter()
                    .any(|extractor| extractor.distance(*position) < SimScalar::ONE)
        })
        .map(|(id, _, position)| (id, position))
        .collect()
}

/// Sends workers without a node of the player's bases, and those `released` from fighting, to minerals and fills the extractors, or empties them while the bank holds
/// more gas than the script wants. `resting` remembers which, from one decision to the next.
pub(crate) fn assign_workers(
    turn: &mut Turn<'_, '_>,
    strategy: &Strategy,
    released: &BTreeSet<EntityId>,
    resting: &mut bool,
) {
    let gas = turn.sight.view.status.gas;
    *resting = gas >= strategy.gas_reserve || (*resting && gas >= strategy.gas_reserve / 2);
    let mut crews: BTreeMap<ResourceNodeId, u32> = BTreeMap::new();
    for node in turn.workers().filter_map(gathers) {
        *crews.entry(node).or_default() += 1;
    }
    let minerals = base_nodes(turn, ResourceKind::Mineral);
    if !*resting {
        staff_extractors(turn, strategy, &minerals, &mut crews);
    }
    let wells: BTreeSet<ResourceNodeId> = staffed_extractors(turn)
        .into_iter()
        .map(|(node, _)| node)
        .collect();
    let idle: Vec<(EntityId, SimVec2)> = turn
        .workers()
        .filter(|worker| {
            let astray = gathers(worker).is_some_and(|node| {
                let is_well = wells.contains(&node);
                let is_field = minerals.iter().any(|(mineral, _)| *mineral == node);
                (is_well && *resting) || !(is_well || is_field)
            });
            let is_done = worker.order.is_none() || released.contains(&worker.entity);
            (is_done || astray) && turn.is_free(worker)
        })
        .map(|worker| (worker.entity, worker.position))
        .collect();
    for (worker, position) in idle {
        let node = minerals.iter().min_by_key(|(id, place)| {
            let crew = crews.get(id).copied().unwrap_or(0);
            (crew, place.distance_sq(position), *id)
        });
        if let Some(&(node, _)) = node {
            *crews.entry(node).or_default() += 1;
            turn.order(vec![worker], UnitOrder::Harvest { target: node });
        }
    }
    spread_miners(turn, &minerals, &crews);
}

/// Sends one worker without a load from the most crowded mineral node to one short of its crew,
/// which fills a new base from the old one.
fn spread_miners(
    turn: &mut Turn<'_, '_>,
    minerals: &[(ResourceNodeId, SimVec2)],
    crews: &BTreeMap<ResourceNodeId, u32>,
) {
    let crew = |node: &ResourceNodeId| crews.get(node).copied().unwrap_or(0);
    let crowded = minerals.iter().max_by_key(|(id, _)| (crew(id), *id));
    let Some((crowded, from)) = crowded.filter(|(id, _)| crew(id) >= CROWD) else {
        return;
    };
    let short = minerals
        .iter()
        .filter(|(id, _)| crew(id) < WORKERS_PER_NODE)
        .min_by_key(|(id, place)| (crew(id), place.distance_sq(*from), *id));
    let laden = &turn.sight.view.laden;
    let worker = turn
        .workers()
        .filter(|worker| gathers(worker) == Some(*crowded) && turn.is_free(worker))
        .find(|worker| laden.binary_search(&worker.entity).is_err());
    if let (Some(&(target, _)), Some(worker)) = (short, worker) {
        turn.order(vec![worker.entity], UnitOrder::Harvest { target });
    }
}

/// Moves one miner to each extractor that is short of its crew, as long as more miners than one
/// crew stay at the minerals.
fn staff_extractors(
    turn: &mut Turn<'_, '_>,
    strategy: &Strategy,
    minerals: &[(ResourceNodeId, SimVec2)],
    crews: &mut BTreeMap<ResourceNodeId, u32>,
) {
    for (node, place) in staffed_extractors(turn) {
        if crews.get(&node).copied().unwrap_or(0) >= strategy.gas_workers {
            continue;
        }
        let miners: Vec<_> = turn
            .workers()
            .filter(|worker| {
                turn.is_free(worker)
                    && gathers(worker)
                        .is_none_or(|target| minerals.iter().any(|(id, _)| *id == target))
                    && (worker.order.is_none() || gathers(worker).is_some())
            })
            .collect();
        if miners.len() <= usize::try_from(strategy.gas_workers).unwrap_or(usize::MAX) {
            return;
        }
        let nearest = miners
            .iter()
            .min_by_key(|worker| (worker.position.distance_sq(place), worker.entity));
        if let Some(worker) = nearest {
            if let Some(crew) = gathers(worker).and_then(|target| crews.get_mut(&target)) {
                *crew = crew.saturating_sub(1);
            }
            *crews.entry(node).or_default() += 1;
            turn.order(vec![worker.entity], UnitOrder::Harvest { target: node });
        }
    }
}
