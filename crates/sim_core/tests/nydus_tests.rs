//! The Nydus Network's shared hold (plan `2026-12-09-nydus-network` §7, P-1 to P-10, P-16,
//! P-22; WP2).
//!
//! # Responsibility
//! Proves, through `PlayerCommand` on the shipped catalogs, that the Nydus Network and Worm
//! analogues open on one cargo per owner (D-2): units loaded through one exit leave by another
//! in load order (P-1, P-2); a door takes one passenger per `load_period_ticks` (P-3, D-3); an
//! unload waits `initial_unload_delay_ticks`, then sets down one per `unload_period_ticks`, and
//! takes only the cargo aboard when it was ordered (P-4, P-5, D-4); two exits unloading never set
//! a passenger down twice (P-6); the hold's room is counted across its exits (P-7); a dead
//! exit's cargo passes to a surviving completed exit, never an emerging one, and dies with the
//! last (P-8 to P-10′, D-6, Q0205 U-15 (b)); and who may board (P-16).
//!
//! # How it fits
//! The general carrier rules are `unload_cadence_tests`, `structure_transport_tests`,
//! `transport_ownership_tests` and `garrison_tests`, which run unchanged (P-17). The summon,
//! emergence, rally and alert are WP3's. Rows are found by their `sc2_inspiration` analogue,
//! never by slug (charter §3.3), and every period, delay, room and reach is read back from the
//! spec, never typed in.
//!
//! # Invariants
//! No step raises a diagnostic or breaks the supply ledger, and every scenario gives one
//! checksum under the movement order rotations 0, 1 and 7 (P-22).

use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::transport::TransportAdmissionError;
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    CarrierView, EntityId, FactionId, MoverType, PlayerCommand, PlayerId, PlayerSlot, PlayerView,
    SimScalar, SimVec2, Tick, TickBundle, TransportSpec, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
type Outcome = Result<GameCommandReceipt, GameCommandError>;
/// A passenger that left the hold, the tick it left and where it landed.
type Departure = (EntityId, u32, SimVec2);

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The Network's cell: its 3×3 footprint covers cells 10 to 12, centre (11.5, 11.5).
const NETWORK_CELL: (u32, u32) = (10, 10);
/// The first Worm's cell: centre (41.5, 41.5), far from the Network.
const WORM_CELL: (u32, u32) = (40, 40);
/// A second Worm's cell: centre (41.5, 11.5).
const SECOND_WORM_CELL: (u32, u32) = (40, 10);
/// The movement order rotations every scenario is replayed under (P-22).
const ROTATIONS: [u32; 3] = [0, 1, 7];
/// Updates any scenario waits for a state before it fails.
const PATIENCE: u32 = 600;

fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// The point (`x`, `y`), world units.
fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// `value` as a float, for test geometry only.
fn float(value: SimScalar) -> f64 {
    f64::from(value.to_f32())
}

/// A flat world with the shipped catalogs, two rich players, the owner's completed Network and
/// one completed Worm.
struct Nydus {
    world: SimWorld,
    network: EntityId,
    worm: EntityId,
    faction: FactionId,
}

impl Nydus {
    fn new(rotation: u32) -> Result<Self, Box<dyn Error>> {
        let catalogs = sim_fixtures::shipped_catalogs();
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 0x4E_D5, catalogs.units, catalogs.upgrades)?;
        world.set_movement_order_rotation(rotation);
        for slot in PlayerSlot::ALL.into_iter().take(2) {
            let resources = &mut world.player_resources[slot];
            resources.minerals = 5_000;
            resources.gas = 5_000;
        }
        let network_kind = Self::find(&world, |arch| analogue(arch) == "Nydus Network")?;
        let network_arch = world.catalog.get(network_kind)?;
        let faction = network_arch.faction;
        let hold = network_arch
            .capabilities
            .transport
            .as_ref()
            .and_then(|spec| spec.hold)
            .ok_or("the Network opens on a shared hold")?;
        let worm_kind = Self::find(&world, |arch| {
            analogue(arch) == "Nydus Worm"
                && arch
                    .capabilities
                    .transport
                    .as_ref()
                    .is_some_and(|spec| spec.hold == Some(hold))
        })?;
        let network = world.spawn_structure(network_kind, ME, NETWORK_CELL.0, NETWORK_CELL.1)?;
        let worm = world.spawn_structure(worm_kind, ME, WORM_CELL.0, WORM_CELL.1)?;
        Ok(Self {
            world,
            network,
            worm,
            faction,
        })
    }

    fn find(
        world: &SimWorld,
        wanted: impl Fn(&UnitArchetype) -> bool,
    ) -> Result<UnitTypeId, Box<dyn Error>> {
        Ok(world
            .catalog
            .archetypes()
            .find(|arch| wanted(arch))
            .ok_or("the shipped catalog has no such row")?
            .unit_type_id)
    }

    /// The Swarm unit with analogue `name`.
    fn swarm(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        Self::find(&self.world, |arch| {
            analogue(arch) == name && arch.faction == self.faction
        })
    }

    /// Another Worm of the owner's, completed, at `cell`.
    fn second_worm(&mut self, cell: (u32, u32)) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.world.entities[&self.worm].unit_type_id;
        Ok(self.world.spawn_structure(kind, ME, cell.0, cell.1)?)
    }

    /// The effective spec of `carrier`, as the simulation reads it.
    fn spec(&self, carrier: EntityId) -> Result<TransportSpec, Box<dyn Error>> {
        let kind = self.world.entities[&carrier].unit_type_id;
        Ok(self
            .world
            .catalog
            .get(kind)?
            .capabilities
            .transport
            .clone()
            .ok_or("the exit carries")?)
    }

    /// Edits the transport spec of every exit's row (the Network's and the Worm's) alike.
    fn edit_hold(&mut self, edit: impl Fn(&mut TransportSpec)) -> TestResult {
        for exit in [self.network, self.worm] {
            let kind = self.world.entities[&exit].unit_type_id;
            let spec = self
                .world
                .catalog
                .get_mut(kind)?
                .capabilities
                .transport
                .as_mut()
                .ok_or("the exit carries")?;
            edit(spec);
        }
        Ok(())
    }

    /// `count` Zerglings of `owner` spawned in a row south of `centre`, outside its reach.
    fn lings(
        &mut self,
        owner: PlayerId,
        centre: (f64, f64),
        count: u32,
    ) -> Result<Vec<EntityId>, Box<dyn Error>> {
        let kind = self.swarm("Zergling")?;
        (0..count)
            .map(|index| {
                let x = centre.0 - 3.0 + f64::from(index % 7);
                let y = centre.1 + 5.0 + f64::from(index / 7);
                Ok(self.world.spawn_unit(kind, owner, at(x, y))?)
            })
            .collect()
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) -> Result<Option<Outcome>, Box<dyn Error>> {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        self.world.validate_supply_ledger()?;
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        Ok(self
            .world
            .game_command_outcomes()
            .last()
            .map(|outcome| outcome.result.clone()))
    }

    fn idle(&mut self, updates: u32) -> TestResult {
        for _ in 0..updates {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    fn order_as(
        &mut self,
        player: PlayerId,
        entities: &[EntityId],
        order: UnitOrder,
    ) -> Result<Outcome, Box<dyn Error>> {
        self.step(vec![PlayerCommand {
            player_id: player,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])?
        .ok_or_else(|| "an outcome".into())
    }

    fn order(
        &mut self,
        entities: &[EntityId],
        order: UnitOrder,
    ) -> Result<Outcome, Box<dyn Error>> {
        self.order_as(ME, entities, order)
    }

    /// Orders `units` into `carrier` and waits until every one is aboard.
    fn load(&mut self, units: &[EntityId], carrier: EntityId) -> TestResult {
        let accepted = self.order(units, UnitOrder::Load { carrier })?;
        assert!(accepted.is_ok(), "Load is admitted: {accepted:?}");
        for _ in 0..PATIENCE {
            if units.iter().all(|unit| self.carrier_of(*unit).is_some()) {
                return Ok(());
            }
            self.step(Vec::new())?;
        }
        Err(format!("not every unit of {units:?} boarded").into())
    }

    fn carrier_of(&self, unit: EntityId) -> Option<EntityId> {
        self.world
            .entities
            .get(&unit)
            .and_then(sim_core::Entity::transport_carrier)
    }

    /// Everyone linked to any of `exits`, in id order.
    fn aboard(&self, exits: &[EntityId]) -> Vec<EntityId> {
        self.world
            .entities
            .values()
            .filter(|entity| {
                entity
                    .transport_carrier()
                    .is_some_and(|carrier| exits.contains(&carrier))
            })
            .map(|entity| entity.id)
            .collect()
    }

    /// The owner's view of `carrier`.
    fn view(&self, carrier: EntityId) -> Result<CarrierView, Box<dyn Error>> {
        let mut view = PlayerView::default();
        self.world.write_player_view(ME, &mut view);
        Ok(*view
            .carriers
            .iter()
            .find(|candidate| candidate.entity == carrier)
            .ok_or("the carrier is in its owner's view")?)
    }

    /// Steps until every one of `units` has left the hold, recording for each the tick it left
    /// and where; in leaving order.
    fn drain(&mut self, units: &[EntityId]) -> Result<Vec<Departure>, Box<dyn Error>> {
        let mut left = Vec::new();
        for _ in 0..PATIENCE {
            if left.len() == units.len() {
                return Ok(left);
            }
            self.step(Vec::new())?;
            for &unit in units {
                if self.carrier_of(unit).is_none() && !left.iter().any(|(id, _, _)| *id == unit) {
                    let position = self.world.entities[&unit].position;
                    left.push((unit, self.world.current_tick, position));
                }
            }
        }
        Err(format!("only {} of {} left the hold", left.len(), units.len()).into())
    }

    /// Whether `point` is within `exit`'s landing bound: its radius plus `max_unload_range`
    /// from its centre (transport plan Amendment 1, D-A7).
    fn lands_by(&self, exit: EntityId, point: SimVec2) -> Result<bool, Box<dyn Error>> {
        let entity = &self.world.entities[&exit];
        let radius = self
            .world
            .catalog
            .get(entity.unit_type_id)?
            .collision_radius;
        let bound = float(self.spec(exit)?.max_unload_range + radius);
        let dx = float(point.x - entity.position.x);
        let dy = float(point.y - entity.position.y);
        Ok(dx.hypot(dy) <= bound + 1e-3)
    }

    fn kill(&mut self, entity: EntityId) -> TestResult {
        self.world
            .entities
            .get_mut(&entity)
            .ok_or("the entity exists")?
            .hp = SimScalar::ZERO;
        Ok(())
    }
}

/// Five points around the Network's edge, each within its boarding reach (radius sum plus
/// `load_range`) and outside its footprint.
fn door_points(nydus: &Nydus) -> Result<Vec<SimVec2>, Box<dyn Error>> {
    let network = &nydus.world.entities[&nydus.network];
    let radius = float(
        nydus
            .world
            .catalog
            .get(network.unit_type_id)?
            .collision_radius,
    );
    let ling = float(
        nydus
            .world
            .catalog
            .get(nydus.swarm("Zergling")?)?
            .collision_radius,
    );
    let reach = radius + ling + float(nydus.spec(nydus.network)?.load_range) * 0.5;
    let (cx, cy) = (float(network.position.x), float(network.position.y));
    let diagonal = reach / std::f64::consts::SQRT_2;
    Ok(vec![
        at(cx + reach, cy),
        at(cx - reach, cy),
        at(cx, cy + reach),
        at(cx, cy - reach),
        at(cx + diagonal, cy + diagonal),
    ])
}

/// P-1: units loaded through the Network leave by the Worm, around the Worm, within its landing
/// bound; both exits show the same counts throughout.
fn shared_hold(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let lings = loaded(&mut nydus, 3)?;
    let (a, b) = (nydus.view(network)?, nydus.view(worm)?);
    assert_eq!((a.slots_used, a.passengers), (b.slots_used, b.passengers));
    assert_eq!(a.passengers, 3);
    assert!(a.hold && b.hold, "both views are of a hold");
    assert_eq!(
        nydus.order(&[worm], UnitOrder::UnloadAll)?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    let mut left = Vec::new();
    for _ in 0..PATIENCE {
        let (a, b) = (nydus.view(network)?, nydus.view(worm)?);
        assert_eq!(
            (a.slots_used, a.passengers, a.capacity),
            (b.slots_used, b.passengers, b.capacity),
            "every exit shows the hold's counts"
        );
        if left.len() == lings.len() {
            break;
        }
        nydus.step(Vec::new())?;
        for &ling in &lings {
            if nydus.carrier_of(ling).is_none() && !left.contains(&ling) {
                left.push(ling);
                let position = nydus.world.entities[&ling].position;
                assert!(
                    nydus.lands_by(worm, position)?,
                    "{ling:?} lands by the Worm"
                );
            }
        }
    }
    assert_eq!(left, lings, "all left by the Worm, first in first out");
    assert_eq!(nydus.view(worm)?.passengers, 0);
    Ok(nydus.world.compute_checksum())
}

#[test]
fn units_loaded_through_one_exit_leave_by_another() -> TestResult {
    shared_hold(0)?;
    Ok(())
}

/// A hold that units entered by the Network, the Worm and the Network, with ids against that
/// order; the world and the units in the order they entered.
fn entered_by_turns(rotation: u32) -> Result<(Nydus, Vec<EntityId>), Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let near_network = nydus.lings(ME, (11.5, 11.5), 2)?;
    let near_worm = nydus.lings(ME, (41.5, 41.5), 1)?;
    // Ids ascend: near_network[0] < near_network[1] < near_worm[0]. Board the second first.
    nydus.load(&[near_network[1]], network)?;
    nydus.load(&near_worm, worm)?;
    nydus.load(&[near_network[0]], network)?;
    Ok((nydus, vec![near_network[1], near_worm[0], near_network[0]]))
}

/// P-2: units entering by the Network, the Worm and the Network leave in the order they
/// entered, from either exit.
fn load_order_across_exits(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut sums = 0_u64;
    for by_worm in [false, true] {
        let (mut nydus, entered) = entered_by_turns(rotation)?;
        let exit = if by_worm { nydus.worm } else { nydus.network };
        assert_eq!(
            nydus.order(&[exit], UnitOrder::UnloadAll)?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        let left: Vec<EntityId> = nydus
            .drain(&entered)?
            .into_iter()
            .map(|(id, _, _)| id)
            .collect();
        assert_eq!(left, entered, "first aboard, first out, through {exit:?}");
        sums ^= nydus.world.compute_checksum();
    }
    Ok(sums)
}

#[test]
fn the_hold_keeps_one_load_order_across_exits() -> TestResult {
    load_order_across_exits(0)?;
    Ok(())
}

/// P-3: five units at one door on one tick board one per `load_period_ticks`, never two in a
/// tick; two exits each take one per period.
fn load_period(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let period = u32::from(nydus.spec(network)?.load_period_ticks);
    assert!(period > 0, "the shipped door has a period");
    let kind = nydus.swarm("Zergling")?;
    let lings: Vec<EntityId> = door_points(&nydus)?
        .into_iter()
        .map(|point| nydus.world.spawn_unit(kind, ME, point))
        .collect::<Result<_, _>>()?;
    let boarded = board_ticks(&mut nydus, &lings, network)?;
    let first = boarded[0];
    let expected: Vec<u32> = (0..5).map(|index| first + index * period).collect();
    assert_eq!(boarded, expected, "one boarding per period at one door");

    // Two exits: two units at each door; each door takes one per period, independently.
    let at_network = nydus.lings(ME, (11.5, 11.5), 2)?;
    let at_worm = nydus.lings(ME, (41.5, 41.5), 2)?;
    nydus.idle(period)?;
    let accepted = nydus.order(&at_network, UnitOrder::Load { carrier: network })?;
    assert!(accepted.is_ok());
    let accepted = nydus.order(&at_worm, UnitOrder::Load { carrier: worm })?;
    assert!(accepted.is_ok());
    let mut ticks = Vec::new();
    for _ in 0..PATIENCE {
        if ticks.len() == 4 {
            break;
        }
        nydus.step(Vec::new())?;
        for &ling in at_network.iter().chain(&at_worm) {
            if let Some(carrier) = nydus.carrier_of(ling) {
                if !ticks.iter().any(|(id, _, _)| *id == ling) {
                    ticks.push((ling, carrier, nydus.world.current_tick));
                }
            }
        }
    }
    for exit in [network, worm] {
        let mine: Vec<u32> = ticks
            .iter()
            .filter(|(_, carrier, _)| *carrier == exit)
            .map(|(_, _, tick)| *tick)
            .collect();
        assert_eq!(mine.len(), 2, "two boarded through {exit:?}");
        assert!(mine[1] - mine[0] >= period, "one per period at {exit:?}");
    }
    Ok(nydus.world.compute_checksum())
}

/// Issues `Load` to `units` toward `carrier` and returns the tick each boarded, in id order,
/// asserting no two boarded through it on one tick.
fn board_ticks(
    nydus: &mut Nydus,
    units: &[EntityId],
    carrier: EntityId,
) -> Result<Vec<u32>, Box<dyn Error>> {
    let accepted = nydus.order(units, UnitOrder::Load { carrier })?;
    assert!(accepted.is_ok(), "{accepted:?}");
    let mut ticks: Vec<(EntityId, u32)> = Vec::new();
    for _ in 0..PATIENCE {
        for &unit in units {
            if nydus.carrier_of(unit).is_some() && !ticks.iter().any(|(id, _)| *id == unit) {
                ticks.push((unit, nydus.world.current_tick));
            }
        }
        if ticks.len() == units.len() {
            break;
        }
        nydus.step(Vec::new())?;
    }
    assert_eq!(ticks.len(), units.len(), "every unit boarded");
    let mut by_tick: Vec<u32> = ticks.iter().map(|(_, tick)| *tick).collect();
    by_tick.sort_unstable();
    by_tick.dedup();
    assert_eq!(by_tick.len(), units.len(), "never two in a tick");
    ticks.sort_unstable_by_key(|(id, _)| *id);
    Ok(ticks.into_iter().map(|(_, tick)| tick).collect())
}

#[test]
fn a_door_takes_one_passenger_per_load_period() -> TestResult {
    load_period(0)?;
    Ok(())
}

/// Loads `count` Zerglings into the Network by `Load` and returns them in load order.
fn loaded(nydus: &mut Nydus, count: u32) -> Result<Vec<EntityId>, Box<dyn Error>> {
    let lings = nydus.lings(ME, (11.5, 11.5), count)?;
    let network = nydus.network;
    nydus.load(&lings, network)?;
    let mut order = lings;
    order.sort_unstable_by_key(|id| nydus.world.entities[id].boarding_seq);
    Ok(order)
}

/// P-4: Unload All at T with four aboard drops at T + delay, then one per period; re-issuing it
/// at T + 10 does not move the next drop earlier.
fn unload_cadence(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let network = nydus.network;
    let spec = nydus.spec(network)?;
    let (delay, period) = (
        u32::from(spec.initial_unload_delay_ticks),
        u32::from(spec.unload_period_ticks),
    );
    assert!(delay > 0 && period > 0, "the shipped exit has both");
    let lings = loaded(&mut nydus, 4)?;
    nydus.idle(20)?;
    nydus
        .order(&[network], UnitOrder::UnloadAll)?
        .map_err(|e| format!("{e:?}"))?;
    let start = nydus.world.current_tick;
    assert!(nydus.world.entities[&network].unload_here.is_some());
    let mut drops = Vec::new();
    for _ in 0..PATIENCE {
        if drops.len() == lings.len() {
            break;
        }
        if nydus.world.current_tick + 1 == start + 10 {
            nydus
                .order(&[network], UnitOrder::UnloadAll)?
                .map_err(|e| format!("{e:?}"))?;
        } else {
            nydus.step(Vec::new())?;
        }
        for &ling in &lings {
            if nydus.carrier_of(ling).is_none() && !drops.iter().any(|(id, _)| *id == ling) {
                drops.push((ling, nydus.world.current_tick));
            }
        }
    }
    let expected: Vec<(EntityId, u32)> = lings
        .iter()
        .zip(0_u32..)
        .map(|(&ling, index)| (ling, start + delay + index * period))
        .collect();
    assert_eq!(drops, expected, "delay, then one per period, in load order");
    Ok(nydus.world.compute_checksum())
}

#[test]
fn an_unload_waits_the_initial_delay_then_one_per_period() -> TestResult {
    unload_cadence(0)?;
    Ok(())
}

/// P-5: a unit boarding through the Worm while the Network's stream runs stays aboard when the
/// stream ends; a re-issued Unload All then takes it. Loading never ends a hold's stream.
fn snapshot(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let first = loaded(&mut nydus, 2)?;
    let newcomer = nydus.lings(ME, (41.5, 41.5), 1)?;
    nydus
        .order(&[network], UnitOrder::UnloadAll)?
        .map_err(|e| format!("{e:?}"))?;
    nydus.load(&newcomer, worm)?;
    assert!(
        nydus.world.entities[&network].unload_here.is_some()
            || nydus.aboard(&[network, worm]) == newcomer,
        "loading through another exit does not end the stream"
    );
    nydus.drain(&first)?;
    nydus.idle(30)?;
    assert!(
        nydus.world.entities[&network].unload_here.is_none(),
        "the stream ended"
    );
    assert_eq!(
        nydus.aboard(&[network, worm]),
        newcomer,
        "the newcomer stayed aboard"
    );
    nydus
        .order(&[network], UnitOrder::UnloadAll)?
        .map_err(|e| format!("{e:?}"))?;
    let left = nydus.drain(&newcomer)?;
    assert!(
        nydus.lands_by(network, left[0].2)?,
        "it leaves by the Network"
    );
    Ok(nydus.world.compute_checksum())
}

#[test]
fn a_stream_takes_only_the_cargo_aboard_when_ordered() -> TestResult {
    snapshot(0)?;
    Ok(())
}

/// P-5, re-issue: an Unload All re-issued while the stream runs raises its bound, so a unit that
/// boarded since leaves with the rest.
#[test]
fn a_reissued_unload_takes_the_units_that_boarded_since() -> TestResult {
    let mut nydus = Nydus::new(0)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let first = loaded(&mut nydus, 3)?;
    let newcomer = nydus.lings(ME, (41.5, 41.5), 1)?;
    nydus
        .order(&[network], UnitOrder::UnloadAll)?
        .map_err(|e| format!("{e:?}"))?;
    nydus.load(&newcomer, worm)?;
    assert!(
        nydus.aboard(&[network, worm]).len() >= 2,
        "the stream is still running when the newcomer boards"
    );
    nydus
        .order(&[network], UnitOrder::UnloadAll)?
        .map_err(|e| format!("{e:?}"))?;
    let everyone: Vec<EntityId> = first.iter().chain(&newcomer).copied().collect();
    let left = nydus.drain(&everyone)?;
    assert_eq!(left.len(), 4);
    assert_eq!(nydus.aboard(&[network, worm]), [], "the hold is empty");
    Ok(())
}

/// P-6: both exits unloading one hold set nobody down twice and empty it together in load
/// order, each at its own period.
fn two_exits_unloading(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let period = u32::from(nydus.spec(network)?.unload_period_ticks);
    let lings = loaded(&mut nydus, 6)?;
    nydus.idle(20)?;
    nydus
        .order(&[network, worm], UnitOrder::UnloadAll)?
        .map_err(|e| format!("{e:?}"))?;
    let left = nydus.drain(&lings)?;
    // Each passenger left exactly once (the link is single), in load order: within a tick the
    // lower-id exit, the Network, steps first.
    let order: Vec<EntityId> = left.iter().map(|(id, _, _)| *id).collect();
    assert_eq!(order, lings, "the hold empties in load order");
    for exit in [network, worm] {
        let ticks: Vec<u32> = left
            .iter()
            .filter(|(_, _, point)| nydus.lands_by(exit, *point).unwrap_or(false))
            .map(|(_, tick, _)| *tick)
            .collect();
        assert_eq!(ticks.len(), 3, "each exit set three down");
        assert!(
            ticks.windows(2).all(|pair| pair[1] - pair[0] == period),
            "each exit at its own period: {ticks:?}"
        );
    }
    Ok(nydus.world.compute_checksum())
}

#[test]
fn two_exits_unloading_never_set_one_passenger_down_twice() -> TestResult {
    two_exits_unloading(0)?;
    Ok(())
}

/// P-7: with a scratch hold of 3 places and 4 slots on both exits, a fourth passenger, or a
/// two-slot one after three one-slot ones, is refused `CarrierFull` by either exit.
#[test]
fn the_hold_counts_its_room_across_every_exit() -> TestResult {
    let mut nydus = Nydus::new(0)?;
    let (network, worm) = (nydus.network, nydus.worm);
    nydus.edit_hold(|spec| {
        spec.max_cargo_count = 3;
        spec.cargo_space = 4;
    })?;
    let first = nydus.lings(ME, (11.5, 11.5), 2)?;
    nydus.load(&first, network)?;
    let third = nydus.lings(ME, (41.5, 41.5), 1)?;
    nydus.load(&third, worm)?;
    let fourth = nydus.lings(ME, (41.5, 41.5), 1)?;
    for exit in [network, worm] {
        assert!(
            matches!(
                nydus.order(&fourth, UnitOrder::Load { carrier: exit })?,
                Err(GameCommandError::CarrierFull { carrier, .. }) if carrier == exit
            ),
            "a fourth passenger is refused by {exit:?}"
        );
        assert_eq!(nydus.view(exit)?.passengers, 3);
    }
    let roach = nydus.swarm("Roach")?;
    assert!(
        nydus.world.catalog.get(roach)?.cargo_size >= 2,
        "a larger passenger"
    );
    let large = nydus.world.spawn_unit(roach, ME, at(41.5, 47.0))?;
    assert!(matches!(
        nydus.order(&[large], UnitOrder::Load { carrier: worm })?,
        Err(GameCommandError::CarrierFull { .. })
    ));
    Ok(())
}

/// P-8: killing the Network with ten aboard re-links all ten to the Worm, alive, in load order;
/// killing the Worm too kills them once and releases their supply.
fn exit_death(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let supply_before = nydus.world.player_resources[PlayerSlot::ALL[0]].supply_used;
    let lings = loaded(&mut nydus, 10)?;
    let seqs: Vec<u64> = lings
        .iter()
        .map(|id| nydus.world.entities[id].boarding_seq)
        .collect();
    nydus.kill(network)?;
    nydus.step(Vec::new())?;
    assert!(
        !nydus.world.entities.contains_key(&network),
        "the Network is gone"
    );
    for (ling, seq) in lings.iter().zip(&seqs) {
        let entity = &nydus.world.entities[ling];
        assert_eq!(
            entity.transport_carrier(),
            Some(worm),
            "{ling:?} passed to the Worm"
        );
        assert!(entity.is_alive());
        assert_eq!(
            entity.boarding_seq, *seq,
            "its place in the load order is kept"
        );
    }
    assert_eq!(nydus.view(worm)?.passengers, 10);
    nydus.kill(worm)?;
    nydus.step(Vec::new())?;
    for ling in &lings {
        assert!(
            !nydus.world.entities.contains_key(ling),
            "{ling:?} died with the last exit"
        );
    }
    assert_eq!(
        nydus.world.player_resources[PlayerSlot::ALL[0]].supply_used,
        supply_before,
        "their supply is released, once"
    );
    Ok(nydus.world.compute_checksum())
}

#[test]
fn a_dead_exits_cargo_passes_on_and_dies_with_the_last() -> TestResult {
    exit_death(0)?;
    Ok(())
}

/// P-9: every exit dying on one tick kills the cargo once; all but one dying keeps it.
#[test]
fn same_tick_deaths_keep_the_cargo_while_one_exit_lives() -> TestResult {
    let mut nydus = Nydus::new(0)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let second = nydus.second_worm(SECOND_WORM_CELL)?;
    let lings = loaded(&mut nydus, 3)?;
    nydus.kill(network)?;
    nydus.kill(worm)?;
    nydus.step(Vec::new())?;
    for ling in &lings {
        assert_eq!(
            nydus.carrier_of(*ling),
            Some(second),
            "the survivor holds it"
        );
    }
    let per_ling = {
        let kind = nydus.world.entities[&lings[0]].unit_type_id;
        nydus.world.catalog.get(kind)?.supply_cost.halves()
    };

    let mut all = Nydus::new(0)?;
    let others = [all.network, all.worm, all.second_worm(SECOND_WORM_CELL)?];
    let cargo = loaded(&mut all, 3)?;
    let before = all.world.player_resources[PlayerSlot::ALL[0]]
        .supply_used
        .halves();
    for exit in others {
        all.kill(exit)?;
    }
    all.step(Vec::new())?;
    for ling in &cargo {
        assert!(!all.world.entities.contains_key(ling), "all died at once");
    }
    let after = all.world.player_resources[PlayerSlot::ALL[0]]
        .supply_used
        .halves();
    assert_eq!(before - after, per_ling * 3, "released once each");
    Ok(())
}

/// P-10′ (Q0205 U-15 (b), plan Amendment 4): an emerging Worm never keeps the hold. The Network
/// dying while the only other exit is an emerging Worm kills the cargo once and releases its
/// supply; the Worm refuses Load and Unload All while it emerges (`IncompleteEntity`).
fn emerging_exit(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let (network, worm) = (nydus.network, nydus.worm);
    nydus
        .world
        .entities
        .get_mut(&worm)
        .ok_or("the Worm")?
        .is_completed = false;
    let lings = loaded(&mut nydus, 2)?;
    let per_ling = {
        let kind = nydus.world.entities[&lings[0]].unit_type_id;
        nydus.world.catalog.get(kind)?.supply_cost.halves()
    };
    let outsider = nydus.lings(ME, (41.5, 41.5), 1)?;
    let supply_before = nydus.world.player_resources[PlayerSlot::ALL[0]]
        .supply_used
        .halves();
    assert_eq!(
        nydus.order(&outsider, UnitOrder::Load { carrier: worm })?,
        Err(TransportAdmissionError::IncompleteEntity(worm).into())
    );
    assert_eq!(
        nydus.order(&[worm], UnitOrder::UnloadAll)?,
        Err(TransportAdmissionError::IncompleteEntity(worm).into())
    );
    nydus.kill(network)?;
    nydus.step(Vec::new())?;
    for ling in &lings {
        assert!(
            !nydus.world.entities.contains_key(ling),
            "{ling:?} died: an emerging Worm does not keep the hold"
        );
    }
    assert!(
        nydus.world.entities.contains_key(&worm),
        "the emerging Worm itself stays"
    );
    let supply_after = nydus.world.player_resources[PlayerSlot::ALL[0]]
        .supply_used
        .halves();
    assert_eq!(
        supply_before - supply_after,
        per_ling * 2,
        "the cargo's supply is released once"
    );
    Ok(nydus.world.compute_checksum())
}

#[test]
fn an_emerging_exit_does_not_keep_the_hold() -> TestResult {
    emerging_exit(0)?;
    Ok(())
}

/// P-10′: with a completed exit and an emerging Worm both left, the cargo goes to the completed
/// exit (not the lower-id emerging one) and can be unloaded there.
fn completed_exit_before_emerging(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut nydus = Nydus::new(rotation)?;
    let (network, worm) = (nydus.network, nydus.worm);
    let completed = nydus.second_worm(SECOND_WORM_CELL)?;
    assert!(worm < completed, "the emerging Worm has the lower id");
    nydus
        .world
        .entities
        .get_mut(&worm)
        .ok_or("the Worm")?
        .is_completed = false;
    let lings = loaded(&mut nydus, 2)?;
    nydus.kill(network)?;
    nydus.step(Vec::new())?;
    for ling in &lings {
        assert_eq!(
            nydus.carrier_of(*ling),
            Some(completed),
            "the completed exit holds it, not the emerging Worm"
        );
    }
    nydus
        .order(&[completed], UnitOrder::UnloadAll)?
        .map_err(|e| format!("{e:?}"))?;
    let left = nydus.drain(&lings)?;
    for (_, _, point) in left {
        assert!(nydus.lands_by(completed, point)?);
    }
    Ok(nydus.world.compute_checksum())
}

#[test]
fn a_completed_exit_is_chosen_before_an_emerging_one() -> TestResult {
    completed_exit_before_emerging(0)?;
    Ok(())
}

/// P-16: a ground unit of every Swarm kind that is cargo boards; a flyer, a unit that is no
/// cargo and another player's units are refused.
#[test]
fn who_may_enter_the_hold() -> TestResult {
    let mut nydus = Nydus::new(0)?;
    let network = nydus.network;
    let spec = nydus.spec(network)?;
    let faction = nydus.faction;
    let walkers: Vec<UnitTypeId> = nydus
        .world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.faction == faction
                && arch.default_locomotion.mover_type == MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && !arch.is_immobile_by_default()
                && arch.capabilities.transport.is_none()
                && (1..=spec.max_cargo_size).contains(&arch.cargo_size)
        })
        .map(|arch| arch.unit_type_id)
        .collect();
    assert!(walkers.len() >= 3, "the Swarm has several ground kinds");
    for (index, kind) in walkers.iter().enumerate() {
        let column = f64::from(u32::try_from(index % 8)?);
        let row = f64::from(u32::try_from(index / 8)?);
        let unit = nydus
            .world
            .spawn_unit(*kind, ME, at(4.0 + 4.0 * column, 24.0 + 4.0 * row))?;
        nydus.load(&[unit], network)?;
    }
    let flyer = nydus.swarm("Mutalisk")?;
    let flyer = nydus.world.spawn_unit(flyer, ME, at(30.0, 30.0))?;
    assert_eq!(
        nydus.order(&[flyer], UnitOrder::Load { carrier: network })?,
        Err(GameCommandError::NotACarrier(network)),
        "a flyer cannot board"
    );
    let brood = nydus.swarm("Broodling")?;
    let brood = nydus.world.spawn_unit(brood, ME, at(30.0, 24.0))?;
    assert_eq!(
        nydus.order(&[brood], UnitOrder::Load { carrier: network })?,
        Err(GameCommandError::NotCargo {
            carrier: network,
            passenger: brood
        })
    );
    let foe = nydus.lings(FOE, (30.0, 40.0), 1)?;
    assert_eq!(
        nydus.order_as(FOE, &foe, UnitOrder::Load { carrier: network })?,
        Err(GameCommandError::ForeignRecipient(network)),
        "another player's unit may not enter"
    );
    assert_eq!(
        nydus.order(&[network], UnitOrder::LoadUnit { passenger: foe[0] })?,
        Err(TransportAdmissionError::DifferentOwners {
            passenger: foe[0],
            carrier: network
        }
        .into())
    );
    Ok(())
}

/// B-349 (plan C-1, Amendment 3): both exits take Stop, read from their rows' authored
/// `default_stance_orders` (5.0.14 `stop` on the unarmed `NydusNetwork` and `NydusCanal`), and a
/// Stop ends the exit's stream (D-4, D-A2 rule 2) with the cargo still aboard. With the authored
/// line removed the rows derive no Stop, and the same command leaves the stream running.
#[test]
fn stop_on_either_exit_ends_its_stream() -> TestResult {
    for authored in [true, false] {
        let mut nydus = Nydus::new(0)?;
        let (network, worm) = (nydus.network, nydus.worm);
        for exit in [network, worm] {
            let kind = nydus.world.entities[&exit].unit_type_id;
            let arch = nydus.world.catalog.get_mut(kind)?;
            assert!(!arch.stance_armed(None), "the exits are unarmed");
            assert!(arch.default_stance_orders.is_some(), "the row authors Stop");
            if !authored {
                arch.default_stance_orders = None;
            }
            assert_eq!(arch.stance_orders(None).stop, authored);
            assert!(
                !arch.stance_orders(None).hold_position,
                "a structure never moves"
            );
        }
        let lings = loaded(&mut nydus, 2)?;
        for exit in [network, worm] {
            nydus
                .order(&[exit], UnitOrder::UnloadAll)?
                .map_err(|e| format!("{e:?}"))?;
            assert!(nydus.world.entities[&exit].unload_here.is_some());
            nydus.step(vec![PlayerCommand {
                player_id: ME,
                entities: vec![exit],
                order: UnitOrder::Stop,
                queue: false,
            }])?;
            assert_eq!(
                nydus.world.entities[&exit].unload_here.is_none(),
                authored,
                "Stop ends the stream exactly when the row takes it"
            );
            if authored {
                nydus.idle(60)?;
                assert_eq!(
                    nydus.aboard(&[network, worm]).len(),
                    lings.len(),
                    "nobody left"
                );
            } else {
                nydus.drain(&lings)?;
                return Ok(());
            }
        }
    }
    Ok(())
}

/// P-9 of plan `2026-12-11-melee-reach-to-small-structures` (B-348): every ground unit the
/// hold admits boards the Worm from each of its eight nearest ring cells, the cell centres 2.0
/// and 2.83 from its centre that lie outside its small shape. Boarding measures the Worm's radius
/// plus the unit's plus `load_range`, which covers those cells; the melee fix leaves it alone.
#[test]
fn every_admitted_walker_boards_the_worm_from_its_ring_cells() -> TestResult {
    let probe = Nydus::new(0)?;
    let spec = probe.spec(probe.worm)?;
    let faction = probe.faction;
    let walkers: Vec<UnitTypeId> = probe
        .world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.faction == faction
                && arch.default_locomotion.mover_type == MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && !arch.is_immobile_by_default()
                && arch.capabilities.transport.is_none()
                && (1..=spec.max_cargo_size).contains(&arch.cargo_size)
        })
        .map(|arch| arch.unit_type_id)
        .collect();
    assert!(walkers.len() >= 3, "the Swarm has several ground kinds");
    // The Worm's cells are WORM_CELL to WORM_CELL + 2; its centre is WORM_CELL + 1.5.
    let (cx, cy) = (f64::from(WORM_CELL.0) + 1.5, f64::from(WORM_CELL.1) + 1.5);
    let ring = [
        (0.0, -2.0),
        (2.0, -2.0),
        (2.0, 0.0),
        (2.0, 2.0),
        (0.0, 2.0),
        (-2.0, 2.0),
        (-2.0, 0.0),
        (-2.0, -2.0),
    ];
    for kind in walkers {
        let mut nydus = Nydus::new(0)?;
        for (dx, dy) in ring {
            let unit = nydus.world.spawn_unit(kind, ME, at(cx + dx, cy + dy))?;
            nydus.step(Vec::new())?;
            let worm = nydus.worm;
            nydus.load(&[unit], worm)?;
        }
    }
    Ok(())
}

/// P-22: every scenario above gives one checksum under the movement order rotations.
#[test]
fn every_scenario_is_independent_of_the_movement_order() -> TestResult {
    type Scenario = fn(u32) -> Result<u64, Box<dyn Error>>;
    let scenarios: [(&str, Scenario); 9] = [
        ("P-1", shared_hold),
        ("P-2", load_order_across_exits),
        ("P-3", load_period),
        ("P-4", unload_cadence),
        ("P-5", snapshot),
        ("P-6", two_exits_unloading),
        ("P-8", exit_death),
        ("P-10′", emerging_exit),
        ("P-10′ completed", completed_exit_before_emerging),
    ];
    for (name, scenario) in scenarios {
        let sums = ROTATIONS
            .into_iter()
            .map(scenario)
            .collect::<Result<Vec<_>, _>>()?;
        assert!(
            sums.windows(2).all(|pair| pair[0] == pair[1]),
            "{name}: {sums:x?}"
        );
    }
    Ok(())
}
