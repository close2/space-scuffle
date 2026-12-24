//! Player load and unload orders: range, capacity and setting passengers down.
//!
//! # Responsibility
//! Checks `UnitOrder::Load` and `UnitOrder::UnloadAll` through `PlayerCommand`, over the
//! carrier transaction whose own invariants `transport_ownership_tests` already covers.
//!
//! # Invariants
//! Carriers are found by the `transport` capability, never by identity.

use sim_core::economy::{GameCommandError, GameCommandReceipt, TaskEventKind};
use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, FollowKind, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle,
    TransportSpec, UnitOrder, UnitTypeId,
};
use std::error::Error;
use std::ops::Range;

const ME: PlayerId = PlayerId(0);

type TestResult = Result<(), Box<dyn Error>>;

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(x) + SimScalar::HALF,
        SimScalar::from_num(y) + SimScalar::HALF,
    )
}

struct Fixture {
    world: SimWorld,
    carrier: EntityId,
    soldier: UnitTypeId,
    capacity: u32,
}

fn fixture() -> Result<Fixture, Box<dyn Error>> {
    fixture_with_chasm(0..0, 0..0)
}

/// The fixture on a map whose cells of `x` by `y` no ground unit enters, as over a chasm.
fn fixture_with_chasm(x: Range<u32>, y: Range<u32>) -> Result<Fixture, Box<dyn Error>> {
    let mut map = GameMap::new(40, 40, MapCell::default_ground(CliffLevel(0)))?;
    for cx in x {
        for cy in y.clone() {
            map.cell_mut(cx, cy)?.flags = CellFlags::UNPASSABLE_CLIFF;
        }
    }
    let mut world = sim_fixtures::world(map, 31);
    let (carrier_type, capacity) = world
        .catalog
        .archetypes()
        .find(|a| {
            a.capabilities.transport.is_some() && a.default_locomotion.mover_type == MoverType::Air
        })
        .map(|a| {
            (
                a.unit_type_id,
                a.capabilities
                    .transport
                    .as_ref()
                    .map_or(0, |spec| spec.cargo_space),
            )
        })
        .ok_or("no carrier in the catalog")?;
    let carrier = world.spawn_unit(carrier_type, ME, at(20, 20))?;
    let soldier = world
        .catalog
        .id_by_slug("pulse_bot")
        .ok_or("shipped unit")?;
    Ok(Fixture {
        world,
        carrier,
        soldier,
        capacity,
    })
}

impl Fixture {
    fn order(&mut self, entities: Vec<EntityId>, order: UnitOrder, queue: bool) {
        let tick = self.world.current_tick;
        self.world.step(&TickBundle {
            tick: Tick(tick),
            commands: vec![PlayerCommand {
                player_id: ME,
                entities,
                order,
                queue,
            }],
            state_checksum: None,
        });
    }

    fn idle(&mut self, ticks: u32) {
        for _ in 0..ticks {
            let tick = self.world.current_tick;
            self.world.step(&TickBundle {
                tick: Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            });
            assert_eq!(self.world.diagnostics(), []);
        }
    }

    fn aboard(&self) -> usize {
        self.world
            .entities
            .values()
            .filter(|e| e.transport_carrier() == Some(self.carrier))
            .count()
    }
}

impl Fixture {
    /// Edits the carrier archetype's transport spec in this world's catalog and returns the
    /// spec as read back.
    fn edit_spec(
        &mut self,
        edit: impl FnOnce(&mut TransportSpec),
    ) -> Result<TransportSpec, Box<dyn Error>> {
        let kind = self.world.entities[&self.carrier].unit_type_id;
        let arch = self.world.catalog.get_mut(kind)?;
        let spec = arch.capabilities.transport.as_mut().ok_or("a carrier")?;
        edit(spec);
        Ok(spec.clone())
    }

    /// The sum of the carrier's and `kind`'s collision radii, world units.
    fn radii(&self, kind: UnitTypeId) -> Result<SimScalar, Box<dyn Error>> {
        let carrier = self.world.entities[&self.carrier].unit_type_id;
        Ok(self.world.catalog.get(carrier)?.collision_radius
            + self.world.catalog.get(kind)?.collision_radius)
    }

    /// A walker that fills at least two slots, no carrier or worker.
    fn large_kind(&self) -> Result<UnitTypeId, Box<dyn Error>> {
        Ok(self
            .world
            .catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && !a.is_immobile_by_default()
                    && a.capabilities.transport.is_none()
                    && a.capabilities.harvester.is_none()
                    && a.cargo_size >= 2
                    && a.selectable
            })
            .ok_or("the shipped catalog has a large walker")?
            .unit_type_id)
    }

    fn carried(&self, id: EntityId) -> bool {
        self.world.entities[&id].transport_carrier() == Some(self.carrier)
    }
}

/// Plan `2026-12-07-transport-unload-cadence` P-10 (B-308): a passenger boards at an edge gap of
/// exactly the carrier's `load_range` and not from a hair farther, for load ranges 1 and 5.
#[test]
fn boarding_reach_is_the_carriers_load_range() -> TestResult {
    for range in [1, 5] {
        let mut f = fixture()?;
        let spec = f.edit_spec(|spec| spec.load_range = SimScalar::from_num(range))?;
        let reach = f.radii(f.soldier)? + spec.load_range;
        let hair = SimScalar::from_num(1) / SimScalar::from_num(1024);
        let centre = f.world.entities[&f.carrier].position;
        let near_at = SimVec2::new(centre.x + reach, centre.y);
        let far_at = SimVec2::new(centre.x - reach - hair, centre.y);
        let near = f.world.spawn_unit(f.soldier, ME, near_at)?;
        let far = f.world.spawn_unit(f.soldier, ME, far_at)?;
        assert_eq!(f.world.entities[&near].position, near_at);
        assert_eq!(f.world.entities[&far].position, far_at);
        let carrier = f.carrier;
        f.order(vec![near, far], UnitOrder::Load { carrier }, false);
        let mut ticks = 0;
        while !f.carried(near) {
            assert!(
                ticks < 3,
                "range {range}: the passenger in reach boards at once"
            );
            f.idle(1);
            ticks += 1;
        }
        assert!(
            !f.carried(far),
            "range {range}: a passenger a hair beyond the load range walks first"
        );
        f.idle(100);
        assert!(
            f.carried(far),
            "range {range}: it boards once it has walked"
        );
    }
    Ok(())
}

/// Plan `2026-12-07-transport-unload-cadence` P-10: `max_cargo_count` and `max_cargo_size` refuse
/// with their typed errors at admission, and again at the door.
#[test]
fn cargo_count_and_size_are_checked() -> TestResult {
    let mut f = fixture()?;
    let spec = f.edit_spec(|spec| spec.max_cargo_count = 2)?;
    let carrier = f.carrier;
    let crowd = [
        f.world.spawn_unit(f.soldier, ME, at(14, 20))?,
        f.world.spawn_unit(f.soldier, ME, at(14, 22))?,
        f.world.spawn_unit(f.soldier, ME, at(14, 24))?,
    ];
    f.order(crowd.to_vec(), UnitOrder::Load { carrier }, false);
    assert_eq!(
        f.world.game_command_outcomes()[0].result,
        Ok(GameCommandReceipt::Accepted { recipients: 2 }),
        "three passengers for {} places",
        spec.max_cargo_count
    );
    // One by one each is admitted; the third finds the places taken at the door.
    for id in crowd {
        f.order(vec![id], UnitOrder::Load { carrier }, false);
        assert!(f.world.game_command_outcomes()[0].result.is_ok());
    }
    f.idle(300);
    assert_eq!(f.aboard(), 2);
    assert!(!f.carried(crowd[2]));
    assert!(f.world.entities[&crowd[2]].order_queue.is_empty());

    let mut f = fixture()?;
    let large = f.large_kind()?;
    let big = f.world.spawn_unit(large, ME, at(8, 20))?;
    let size = f.world.catalog.get(large)?.cargo_size;
    let spec = f.edit_spec(|spec| spec.max_cargo_size = 1)?;
    f.order(vec![big], UnitOrder::Load { carrier }, false);
    let refusal = GameCommandError::PassengerTooLarge {
        carrier,
        passenger: big,
        size,
        max: spec.max_cargo_size,
    };
    assert_eq!(
        f.world.game_command_outcomes()[0].result,
        Err(refusal.clone())
    );
    f.order(vec![carrier], UnitOrder::LoadUnit { passenger: big }, false);
    assert_eq!(
        f.world.game_command_outcomes()[0].result,
        Err(refusal),
        "the carrier's pickup is refused alike"
    );
    // Admitted while it fits, refused at the door once it no longer does.
    f.edit_spec(|spec| spec.max_cargo_size = spec.cargo_space)?;
    f.order(vec![big], UnitOrder::Load { carrier }, false);
    assert!(f.world.game_command_outcomes()[0].result.is_ok());
    f.edit_spec(|spec| spec.max_cargo_size = 1)?;
    f.idle(300);
    assert!(!f.carried(big));
    assert!(f.world.entities[&big].order_queue.is_empty());
    Ok(())
}

#[test]
fn passengers_walk_to_the_carrier_and_board() -> TestResult {
    let mut f = fixture()?;
    let a = f.world.spawn_unit(f.soldier, ME, at(10, 20))?;
    let b = f.world.spawn_unit(f.soldier, ME, at(10, 22))?;
    let carrier = f.carrier;
    f.order(vec![a, b], UnitOrder::Load { carrier }, false);
    assert_eq!(
        f.world.game_command_outcomes()[0].result,
        Ok(GameCommandReceipt::Accepted { recipients: 2 })
    );
    assert_eq!(f.aboard(), 0, "boarding takes the walk");
    f.idle(300);
    assert_eq!(f.aboard(), 2);
    Ok(())
}

#[test]
fn passengers_follow_a_moving_carrier() -> TestResult {
    let mut f = fixture()?;
    let a = f.world.spawn_unit(f.soldier, ME, at(4, 20))?;
    let carrier = f.carrier;
    f.order(vec![a], UnitOrder::Load { carrier }, false);
    f.order(vec![carrier], UnitOrder::Move { target: at(16, 8) }, false);
    f.idle(600);
    assert_eq!(f.aboard(), 1);
    Ok(())
}

#[test]
fn capacity_counts_supply_and_is_checked() -> TestResult {
    let mut f = fixture()?;
    let mut crowd = Vec::new();
    for index in 0..=f.capacity {
        let (x, y) = (i32::try_from(index % 6)?, i32::try_from(index / 6)?);
        crowd.push(f.world.spawn_unit(f.soldier, ME, at(16 + x, 18 + y))?);
    }
    let carrier = f.carrier;
    f.order(crowd, UnitOrder::Load { carrier }, false);
    assert_eq!(
        f.world.game_command_outcomes()[0].result,
        Ok(GameCommandReceipt::Accepted {
            recipients: usize::try_from(f.capacity)?
        }),
        "one more than fits: as many as fit are sent"
    );
    f.idle(200);
    assert_eq!(f.aboard(), usize::try_from(f.capacity)?);
    Ok(())
}

#[test]
fn only_a_carrier_can_be_boarded_and_only_by_walkers() -> TestResult {
    let mut f = fixture()?;
    let a = f.world.spawn_unit(f.soldier, ME, at(10, 20))?;
    let b = f.world.spawn_unit(f.soldier, ME, at(12, 20))?;
    f.order(vec![a], UnitOrder::Load { carrier: b }, false);
    assert_eq!(
        f.world.game_command_outcomes()[0].result,
        Err(GameCommandError::NotACarrier(b))
    );
    let carrier = f.carrier;
    f.order(vec![carrier], UnitOrder::Load { carrier }, false);
    assert_eq!(
        f.world.game_command_outcomes()[0].result,
        Err(GameCommandError::NotACarrier(carrier))
    );
    Ok(())
}

/// Plan `2026-12-07-transport-unload-cadence` P-1's sibling (B-65): queued after a move, the
/// unload sets the passengers down at the destination one per `unload_period_ticks`, each within
/// `max_unload_range` of the carrier.
#[test]
fn unload_all_sets_passengers_down_one_per_period_near_the_carrier() -> TestResult {
    let mut f = fixture()?;
    let carrier = f.carrier;
    f.order(vec![carrier], UnitOrder::UnloadAll, false);
    assert_eq!(
        f.world.game_command_outcomes()[0].result,
        Err(GameCommandError::NothingToUnload)
    );
    let spec = f.edit_spec(|_| {})?;
    let a = f.world.spawn_unit(f.soldier, ME, at(18, 20))?;
    let b = f.world.spawn_unit(f.soldier, ME, at(18, 22))?;
    f.order(vec![a, b], UnitOrder::Load { carrier }, false);
    f.idle(100);
    assert_eq!(f.aboard(), 2);

    let landing = at(30, 30);
    f.order(vec![carrier], UnitOrder::Move { target: landing }, false);
    f.order(vec![carrier], UnitOrder::UnloadAll, true);
    let mut left = Vec::new();
    for tick in 0..400 {
        let aboard = f.aboard();
        let carrier_at = f.world.entities[&carrier].position;
        f.idle(1);
        for id in [a, b] {
            if f.carried(id) || left.iter().any(|&(gone, _)| gone == id) {
                continue;
            }
            assert!(aboard > f.aboard(), "one at a time");
            left.push((id, tick));
            let landed = f.world.entities[&id].position;
            assert!(landed.distance(carrier_at) <= spec.max_unload_range);
            assert!(landed.distance(landing) < SimScalar::from_num(3) + spec.max_unload_range);
        }
    }
    assert_eq!(f.aboard(), 0);
    assert!(f.world.entities[&carrier].order_queue.is_empty());
    assert_eq!(left.len(), 2);
    assert_eq!(left[1].1 - left[0].1, u32::from(spec.unload_period_ticks));
    Ok(())
}

#[test]
fn a_carrier_over_nowhere_keeps_its_passengers_and_reports_it() -> TestResult {
    let mut f = fixture()?;
    let carrier = f.carrier;
    let a = f.world.spawn_unit(f.soldier, ME, at(18, 20))?;
    f.order(vec![a], UnitOrder::Load { carrier }, false);
    f.idle(60);
    assert_eq!(f.aboard(), 1);
    // Fill every cell near the carrier with bodies' worth of structure footprints.
    let filler = f
        .world
        .catalog
        .id_by_slug("capacitor_dome")
        .ok_or("shipped structure")?;
    for y in (8..32).step_by(2) {
        for x in (8..32).step_by(2) {
            f.world.spawn_structure(filler, ME, x, y)?;
        }
    }
    f.order(vec![carrier], UnitOrder::UnloadAll, false);
    let mut reported = false;
    for _ in 0..80 {
        f.idle(1);
        reported |= f
            .world
            .task_events()
            .iter()
            .any(|event| event.kind == TaskEventKind::NoUnloadSpace);
    }
    assert!(reported);
    assert_eq!(f.aboard(), 1);
    Ok(())
}

/// The largest number of ticks a boarding over near ground may take here: 8 s.
const BOARDING_TICKS: u32 = 200;

impl Fixture {
    /// Steps until `count` passengers are aboard, at most `limit` ticks; the ticks it took.
    fn board(&mut self, count: usize, limit: u32) -> Result<u32, Box<dyn Error>> {
        for tick in 0..limit {
            if self.aboard() >= count {
                return Ok(tick);
            }
            self.idle(1);
        }
        Err(format!("{} of {count} aboard after {limit} ticks", self.aboard()).into())
    }

    /// Eight soldiers in two rows of four, the first at `(x, y)`.
    fn squad(&mut self, x: i32, y: i32) -> Result<Vec<EntityId>, Box<dyn Error>> {
        (0..8)
            .map(|i| {
                Ok(self
                    .world
                    .spawn_unit(self.soldier, ME, at(x + i % 4, y + i / 4))?)
            })
            .collect()
    }

    fn position(&self) -> SimVec2 {
        self.world.entities[&self.carrier].position
    }

    /// Steps `ticks` ticks; the units that reported [`TaskEventKind::Unreachable`] meanwhile.
    fn unreachable_within(&mut self, ticks: u32) -> Vec<EntityId> {
        let mut told = Vec::new();
        for _ in 0..ticks {
            self.idle(1);
            let events = self.world.task_events().iter();
            told.extend(
                events
                    .filter(|event| matches!(event.kind, TaskEventKind::Unreachable(_)))
                    .map(|event| event.entity),
            );
        }
        told.sort_unstable();
        told
    }
}

/// Fault 3 (a) of playtest 4: soldiers sent aboard a carrier under way with the army get
/// aboard, and it goes on to where it was sent.
#[test]
fn a_carrier_under_way_waits_for_the_passengers_sent_to_it() -> TestResult {
    let target = at(36, 36);
    for case in 0..3 {
        let mut f = fixture()?;
        let squad = f.squad(6, 10)?;
        let leader = f.world.spawn_unit(f.soldier, ME, target)?;
        let order = match case {
            0 => UnitOrder::Move { target },
            1 => UnitOrder::AttackMove { target },
            _ => UnitOrder::Follow {
                target: leader,
                kind: FollowKind::Move,
            },
        };
        let carrier = f.carrier;
        f.order(vec![carrier], order, false);
        f.idle(10);
        f.order(squad, UnitOrder::Load { carrier }, false);
        f.board(8, BOARDING_TICKS)?;
        f.idle(400);
        let gap = (f.position() - target).length();
        assert!(gap < SimScalar::from_num(3), "case {case}: {gap} short");
    }
    Ok(())
}

/// Fault 3 (b) of playtest 4: a carrier hanging over a structure, at its middle or near its
/// corner, is boarded from beside it, by small and large walkers alike.
#[test]
fn a_carrier_over_a_structure_is_boarded_from_beside_it() -> TestResult {
    for over in [at(20, 20), at(21, 21), at(19, 20)] {
        let mut f = fixture()?;
        let kind = f
            .world
            .catalog
            .id_by_slug("assembly_bay_dome")
            .ok_or("shipped structure")?;
        f.world.spawn_structure(kind, PlayerId(1), 19, 19)?;
        let carrier = f.carrier;
        f.order(vec![carrier], UnitOrder::Move { target: over }, false);
        f.idle(40);
        let large = f.large_kind()?;
        let mut squad = f.squad(6, 10)?;
        squad.truncate(4);
        squad.push(f.world.spawn_unit(large, ME, at(8, 14))?);
        f.order(squad, UnitOrder::Load { carrier }, false);
        f.board(5, BOARDING_TICKS)?;
    }
    Ok(())
}

/// Nobody is held up for good by a carrier no ground is in reach of: standing over a chasm it
/// ends the passengers' order with one notice each.
#[test]
fn a_carrier_out_of_every_reach_ends_the_order_with_a_notice() -> TestResult {
    let mut f = fixture_with_chasm(12..29, 12..29)?;
    let squad = f.squad(4, 10)?;
    let carrier = f.carrier;
    f.order(squad.clone(), UnitOrder::Load { carrier }, false);
    assert_eq!(f.unreachable_within(400), squad);
    assert_eq!(f.aboard(), 0);
    for id in squad {
        assert!(f.world.entities[&id].order_queue.is_empty());
    }
    Ok(())
}

/// A carrier under way that nobody can board where it waits goes on, and its passengers follow
/// it to where they can.
#[test]
fn a_carrier_called_over_a_chasm_is_boarded_past_it() -> TestResult {
    let mut f = fixture_with_chasm(12..29, 12..29)?;
    let squad = f.squad(4, 10)?;
    let carrier = f.carrier;
    let target = at(20, 36);
    f.order(vec![carrier], UnitOrder::Move { target }, false);
    f.order(squad, UnitOrder::Load { carrier }, false);
    f.board(8, 900)?;
    f.idle(200);
    assert!((f.position() - target).length() < SimScalar::ONE);
    Ok(())
}

/// An order the carrier gets after its passengers' counts more than waiting for them: a player
/// flies it out of danger. With nobody on the way any more it waits for nobody either.
#[test]
fn a_later_order_ends_the_carriers_wait() -> TestResult {
    let mut f = fixture()?;
    let squad = f.squad(1, 1)?;
    let carrier = f.carrier;
    let target = at(36, 20);
    f.order(vec![carrier], UnitOrder::Move { target }, false);
    f.order(squad.clone(), UnitOrder::Load { carrier }, false);
    f.idle(25);
    let waiting_at = f.position();
    f.idle(10);
    assert_eq!(f.position(), waiting_at, "it waits");
    f.order(squad.clone(), UnitOrder::Stop, false);
    f.idle(25);
    let resumed_at = f.position();
    assert_ne!(resumed_at, waiting_at, "nobody comes any more");

    f.order(squad, UnitOrder::Load { carrier }, false);
    f.order(vec![carrier], UnitOrder::Move { target }, false);
    f.idle(25);
    assert!(
        f.position().x > resumed_at.x + SimScalar::ONE,
        "it flies on"
    );
    Ok(())
}
