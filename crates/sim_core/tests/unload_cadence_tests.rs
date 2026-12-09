//! The transport's unload cadence and Unload All At (plan `2026-12-07-transport-unload-cadence`
//! §7, P-1 to P-9, P-12, P-17; B-65), and its Amendment 1's load order and unloading here while
//! flying (A1.10, P-A1 to P-A8, P-A22; B-314).
//!
//! # Responsibility
//! Checks, through `PlayerCommand`, that a carrier sets down one passenger per
//! `TransportSpec::unload_period_ticks`, in load order, on the legal point nearest itself; that
//! an unload in place glides to rest instead of stopping dead; that a self-targeted `UnloadAll`
//! is carrier state that a later `Move` does not end, while `Stop`, an `UnloadAt`, a load order
//! and emptying do; that `UnitOrder::UnloadAt` flies to its point and drops from the first tick
//! the point is in reach, and a new order still ends it; that blocked ground, a queued order and
//! an anchored carrier behave as D-4 to D-6 say; and that the period belongs to the carrier, not
//! to the order.
//!
//! # How it fits
//! `load_orders_tests` covers boarding, `transport_ownership_tests` the carrier transaction and
//! its deaths, `runtime_catalog_tests` the period read from `units.ron` at run time.
//!
//! # Invariants
//! The carrier and its passengers are found by capability; every period and reach is read back
//! from the carrier's spec, so no test names a unit or a shipped number. Every scenario of P-1 to
//! P-6 runs under the movement order rotations 0, 1 and 7 and must give one checksum (P-17).

use sim_core::economy::{GameCommandReceipt, TaskEventKind};
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Supply, Tick, TickBundle,
    TransportSpec, UnitOrder, UnitTypeId,
};
use std::error::Error;

const ME: PlayerId = PlayerId(0);

type TestResult = Result<(), Box<dyn Error>>;

/// The movement order rotations every scenario is replayed under (P-17).
const ROTATIONS: [u32; 3] = [0, 1, 7];

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn kind_where(
    world: &SimWorld,
    wanted: impl Fn(&UnitArchetype) -> bool,
) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| wanted(arch))
        .ok_or("the shipped catalog has no such role")?
        .unit_type_id)
}

/// A mobile walker that is no carrier and no worker, filling one slot.
fn soldier_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    kind_where(world, |arch| {
        arch.default_locomotion.mover_type == MoverType::Ground
            && arch.default_locomotion.max_speed > SimScalar::ZERO
            && !arch.is_immobile_by_default()
            && arch.capabilities.transport.is_none()
            && arch.capabilities.harvester.is_none()
            && arch.capabilities.hangar.is_none()
            && arch.supply_cost == Supply::whole(1)
            && arch.selectable
            && arch.order_targetable
    })
}

/// One flat world with an air carrier at its centre and nothing else.
struct Drop {
    world: SimWorld,
    carrier: EntityId,
    soldier: UnitTypeId,
}

impl Drop {
    /// A world of `side` × `side` flat cells whose cells `blocked` accepts are unpathable, with
    /// the carrier at `carrier_at`, replayed under movement order `rotation`.
    fn with_map(
        rotation: u32,
        side: u32,
        blocked: impl Fn(u32, u32) -> bool,
        carrier_at: SimVec2,
    ) -> Result<Self, Box<dyn Error>> {
        let mut map = GameMap::new(side, side, MapCell::default_ground(CliffLevel(0)))?;
        for y in 0..side {
            for x in 0..side {
                if blocked(x, y) {
                    map.cell_mut(x, y)?
                        .flags
                        .remove(CellFlags::GROUND_PATHABLE | CellFlags::BUILDABLE);
                }
            }
        }
        let mut world = sim_fixtures::world(map, 65);
        world.set_movement_order_rotation(rotation);
        let carrier_type = kind_where(&world, |arch| {
            arch.capabilities.transport.is_some()
                && arch.default_locomotion.mover_type == MoverType::Air
        })?;
        let carrier = world.spawn_unit(carrier_type, ME, carrier_at)?;
        let soldier = soldier_kind(&world)?;
        Ok(Self {
            world,
            carrier,
            soldier,
        })
    }

    /// The open 40 × 40 world with the carrier at its centre.
    fn open(rotation: u32) -> Result<Self, Box<dyn Error>> {
        Self::with_map(rotation, 40, |_, _| false, at(20.5, 20.5))
    }

    /// The carrier's spec, as edited by `edit` in this world's catalog.
    fn edit_spec(
        &mut self,
        edit: impl FnOnce(&mut TransportSpec),
    ) -> Result<TransportSpec, Box<dyn Error>> {
        let kind = self.world.entities[&self.carrier].unit_type_id;
        let spec = self
            .world
            .catalog
            .get_mut(kind)?
            .capabilities
            .transport
            .as_mut()
            .ok_or("a carrier")?;
        edit(spec);
        Ok(spec.clone())
    }

    fn spec(&mut self) -> Result<TransportSpec, Box<dyn Error>> {
        self.edit_spec(|_| {})
    }

    fn carrier_arch(&self) -> Result<&UnitArchetype, Box<dyn Error>> {
        let kind = self.world.entities[&self.carrier].unit_type_id;
        Ok(self.world.catalog.get(kind)?)
    }

    /// Boards `count` passengers of `kind` at once, through the carrier transaction; their ids
    /// ascending.
    fn board(&mut self, kind: UnitTypeId, count: u32) -> Result<Vec<EntityId>, Box<dyn Error>> {
        let ids = self.spawn_walkers(kind, count)?;
        for &id in &ids {
            self.world.try_load_unit_into_transport(id, self.carrier)?;
        }
        Ok(ids)
    }

    /// Spawns `count` units of `kind` in a row near the map's corner, not aboard; their ids
    /// ascending.
    fn spawn_walkers(
        &mut self,
        kind: UnitTypeId,
        count: u32,
    ) -> Result<Vec<EntityId>, Box<dyn Error>> {
        let mut ids = Vec::new();
        for index in 0..count {
            let spot = at(2.5 + f64::from(index) * 2.0, 2.5);
            ids.push(self.world.spawn_unit(kind, ME, spot)?);
        }
        Ok(ids)
    }

    /// The carrier's edge bound for a landing: `max_unload_range` plus its radius (D-A7).
    fn edge_bound(&mut self) -> Result<SimScalar, Box<dyn Error>> {
        Ok(self.spec()?.max_unload_range + self.carrier_arch()?.collision_radius)
    }

    /// Whether the carrier is unloading here.
    fn unloading_here(&self) -> bool {
        self.world.entities[&self.carrier].unload_here.is_some()
    }

    /// Steps one tick with `commands`, checking for diagnostics.
    fn step(&mut self, commands: Vec<PlayerCommand>) {
        let tick = self.world.current_tick;
        self.world.step(&TickBundle {
            tick: Tick(tick),
            commands,
            state_checksum: None,
        });
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
    }

    fn command(&self, order: UnitOrder, queue: bool) -> Vec<PlayerCommand> {
        vec![PlayerCommand {
            player_id: ME,
            entities: vec![self.carrier],
            order,
            queue,
        }]
    }

    /// Issues `order` to the carrier this tick and checks it was accepted.
    fn order(&mut self, order: UnitOrder, queue: bool) {
        let commands = self.command(order, queue);
        self.step(commands);
        // A move is no game command and reports no outcome; a game command reports its receipt.
        if let Some(outcome) = self.world.game_command_outcomes().first() {
            assert_eq!(
                outcome.result,
                Ok(GameCommandReceipt::Accepted { recipients: 1 })
            );
        }
    }

    /// Passengers aboard, ascending.
    fn aboard(&self) -> Vec<EntityId> {
        self.world
            .entities
            .values()
            .filter(|e| e.transport_carrier() == Some(self.carrier))
            .map(|e| e.id)
            .collect()
    }

    fn speed(&self) -> SimScalar {
        self.world.entities[&self.carrier].velocity.length()
    }

    fn position(&self) -> SimVec2 {
        self.world.entities[&self.carrier].position
    }

    /// Steps once with `commands` and returns the passengers set down on that step.
    fn step_dropping(&mut self, commands: Vec<PlayerCommand>) -> Vec<EntityId> {
        let before = self.aboard();
        self.step(commands);
        let after = self.aboard();
        before
            .into_iter()
            .filter(|id| !after.contains(id))
            .collect()
    }
}

/// A drop: the step's index from the order (0 is the order's own tick), the passenger, the
/// carrier's position and speed when the step began, and where the passenger landed.
#[derive(Debug, Clone, Copy)]
struct Landing {
    step: u32,
    passenger: EntityId,
    carrier_at: SimVec2,
    carrier_speed: SimScalar,
    landed_at: SimVec2,
}

/// Issues `order` and runs `steps` steps (the order's own first), recording every drop; at most
/// one per step (S-2).
fn record(drop: &mut Drop, order: &UnitOrder, steps: u32) -> Vec<Landing> {
    let mut landings = Vec::new();
    for step in 0..steps {
        let commands = if step == 0 {
            drop.command(order.clone(), false)
        } else {
            Vec::new()
        };
        let (carrier_at, carrier_speed) = (drop.position(), drop.speed());
        let dropped = drop.step_dropping(commands);
        assert!(
            dropped.len() <= 1,
            "step {step}: one passenger at most (S-2)"
        );
        for passenger in dropped {
            landings.push(Landing {
                step,
                passenger,
                carrier_at,
                carrier_speed,
                landed_at: drop.world.entities[&passenger].position,
            });
        }
    }
    landings
}

fn steps_of(landings: &[Landing]) -> Vec<u32> {
    landings.iter().map(|l| l.step).collect()
}

/// Runs `scenario` under every rotation and checks it gives one checksum (P-17).
fn under_rotations(scenario: impl Fn(u32) -> Result<u64, Box<dyn Error>>) -> TestResult {
    let sums = ROTATIONS
        .iter()
        .map(|&rotation| scenario(rotation))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        sums.windows(2).all(|pair| pair[0] == pair[1]),
        "one checksum under rotations {ROTATIONS:?}: {sums:x?}"
    );
    Ok(())
}

/// P-1 (S-2): a carrier at rest with four passengers given `UnloadAll` at step 0 sets one down at
/// 0, P, 2P and 3P and on no other step; the order itself ends at once and the unload here ends
/// at 3P (Amendment 1, D-A2).
#[test]
fn unload_all_sets_one_passenger_down_per_period() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::open(rotation)?;
        let period = u32::from(drop.spec()?.unload_period_ticks);
        let soldier = drop.soldier;
        drop.board(soldier, 4)?;
        let mut landings = Vec::new();
        for step in 0..=3 * period {
            let commands = if step == 0 {
                drop.command(UnitOrder::UnloadAll, false)
            } else {
                Vec::new()
            };
            let dropped = drop.step_dropping(commands);
            assert!(dropped.len() <= 1, "one passenger per step (S-2)");
            landings.extend(dropped.into_iter().map(|_| step));
            let carrier = &drop.world.entities[&drop.carrier];
            assert!(
                carrier.order_queue.is_empty(),
                "step {step}: the order ended"
            );
            assert_eq!(
                carrier.unload_here.is_none(),
                step == 3 * period,
                "step {step}: the unload here ends at 3P"
            );
        }
        assert_eq!(landings, [0, period, 2 * period, 3 * period]);
        Ok(drop.world.compute_checksum())
    })
}

/// P-A1 (replaces P-2): passengers boarded in the order C, A, B (ids A < B < C) leave C, A, B,
/// at T, T + P and T + 2P (Amendment 1, D-A1).
#[test]
fn passengers_leave_in_load_order() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::open(rotation)?;
        let period = u32::from(drop.spec()?.unload_period_ticks);
        let soldier = drop.soldier;
        let ids = drop.spawn_walkers(soldier, 3)?;
        let order = [ids[2], ids[0], ids[1]];
        for id in order {
            drop.world.try_load_unit_into_transport(id, drop.carrier)?;
        }
        let landings = record(&mut drop, &UnitOrder::UnloadAll, 2 * period + 1);
        let left: Vec<EntityId> = landings.iter().map(|l| l.passenger).collect();
        assert_eq!(left, order, "first aboard, first out");
        assert_eq!(steps_of(&landings), [0, period, 2 * period]);
        Ok(drop.world.compute_checksum())
    })
}

/// P-A2: boardings committed on one tick leave in the order they were committed, and a
/// passenger's `boarding_seq` is 0 again once it has landed.
#[test]
fn same_tick_boardings_keep_their_commit_order() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::open(rotation)?;
        let period = u32::from(drop.spec()?.unload_period_ticks);
        let soldier = drop.soldier;
        let ids = drop.spawn_walkers(soldier, 2)?;
        let tick = drop.world.current_tick;
        drop.world
            .try_load_unit_into_transport(ids[1], drop.carrier)?;
        drop.world
            .try_load_unit_into_transport(ids[0], drop.carrier)?;
        assert_eq!(drop.world.current_tick, tick, "both on one tick");
        let seq = |drop: &Drop, id: EntityId| drop.world.entities[&id].boarding_seq;
        assert!(
            seq(&drop, ids[1]) < seq(&drop, ids[0]),
            "stamped in commit order"
        );
        let landings = record(&mut drop, &UnitOrder::UnloadAll, period + 1);
        let left: Vec<EntityId> = landings.iter().map(|l| l.passenger).collect();
        assert_eq!(left, [ids[1], ids[0]]);
        assert_eq!((seq(&drop, ids[0]), seq(&drop, ids[1])), (0, 0));
        Ok(drop.world.compute_checksum())
    })
}

/// P-3 (S-3): a carrier moving at speed given a non-queued `UnloadAll` drops its first passenger
/// on that step; its speed falls by at most its deceleration per step until rest; after the last
/// drop it keeps gliding.
#[test]
fn unloading_in_place_glides_to_rest() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::with_map(rotation, 64, |_, _| false, at(8.5, 32.5))?;
        // A short period so the last drop falls while the carrier still glides.
        let spec = drop.edit_spec(|spec| spec.unload_period_ticks = 3)?;
        let period = u32::from(spec.unload_period_ticks);
        let soldier = drop.soldier;
        drop.board(soldier, 2)?;
        let deceleration = drop.carrier_arch()?.default_locomotion.deceleration;
        let top = drop.carrier_arch()?.default_locomotion.max_speed;
        drop.order(
            UnitOrder::Move {
                target: at(60.5, 32.5),
            },
            false,
        );
        for _ in 0..100 {
            if drop.speed() >= top {
                break;
            }
            drop.step(Vec::new());
        }
        assert!(drop.speed() >= top, "the carrier reaches its speed");
        let mut speeds = vec![drop.speed()];
        let landings = record(&mut drop, &UnitOrder::UnloadAll, 1);
        speeds.push(drop.speed());
        assert_eq!(
            steps_of(&landings),
            [0],
            "the first passenger drops at once"
        );
        let mut last_drop = None;
        for step in 1..200 {
            let dropped = drop.step_dropping(Vec::new());
            if !dropped.is_empty() {
                last_drop = Some(step);
            }
            speeds.push(drop.speed());
        }
        assert_eq!(last_drop, Some(period), "the second drop one period later");
        let tolerance = SimScalar::from_num(1) / SimScalar::from_num(4096);
        for (index, pair) in speeds.windows(2).enumerate() {
            assert!(pair[1] <= pair[0], "step {index}: never faster");
            assert!(
                pair[0] - pair[1] <= deceleration + tolerance,
                "step {index}: falls by at most the deceleration (S-3): {} -> {}",
                pair[0],
                pair[1]
            );
        }
        let after_last = usize::try_from(period)? + 1;
        assert!(
            speeds[after_last] > SimScalar::ZERO,
            "the carrier still glides after its last drop"
        );
        assert_eq!(
            speeds.last().copied(),
            Some(SimScalar::ZERO),
            "at rest at last"
        );
        assert!(drop.world.entities[&drop.carrier].order_queue.is_empty());
        Ok(drop.world.compute_checksum())
    })
}

/// P-4: a carrier 20 from the point drops nothing while out of reach; the first drop is on the
/// first step in reach, at a speed above zero; drops are P apart; it comes to rest within
/// arrival tolerance of the point; every passenger lands on ground within `max_unload_range` of
/// where the carrier stood when it dropped.
#[test]
fn unload_at_drops_from_reach_while_moving() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::with_map(rotation, 64, |_, _| false, at(12.5, 32.5))?;
        let spec = drop.spec()?;
        let period = u32::from(spec.unload_period_ticks);
        let reach = spec.max_unload_range + drop.carrier_arch()?.collision_radius;
        let soldier = drop.soldier;
        drop.board(soldier, 4)?;
        let point = at(32.5, 32.5);
        let mut first_in_reach = None;
        let mut landings = Vec::new();
        for step in 0..400 {
            let commands = if step == 0 {
                drop.command(UnitOrder::UnloadAt { target: point }, false)
            } else {
                Vec::new()
            };
            let in_reach = drop.position().distance(point) <= reach;
            if in_reach && first_in_reach.is_none() {
                first_in_reach = Some(step);
            }
            let (carrier_at, carrier_speed) = (drop.position(), drop.speed());
            let dropped = drop.step_dropping(commands);
            assert!(dropped.len() <= 1, "one passenger per step (S-2)");
            assert!(
                dropped.is_empty() || in_reach,
                "step {step}: no drop out of reach"
            );
            for passenger in dropped {
                landings.push(Landing {
                    step,
                    passenger,
                    carrier_at,
                    carrier_speed,
                    landed_at: drop.world.entities[&passenger].position,
                });
            }
        }
        let first = first_in_reach.ok_or("the carrier comes in reach")?;
        assert!(first > 0, "it starts out of reach");
        let expected: Vec<u32> = (0..4).map(|k| first + k * period).collect();
        assert_eq!(
            steps_of(&landings),
            expected,
            "drops P apart from the first in reach"
        );
        assert!(
            landings[0].carrier_speed > SimScalar::ZERO,
            "the first drop falls while the carrier moves"
        );
        for landing in &landings {
            assert!(
                landing.landed_at.distance(landing.carrier_at) <= spec.max_unload_range,
                "{landing:?}: within the unload reach"
            );
        }
        assert_eq!(drop.speed(), SimScalar::ZERO, "at rest");
        assert!(
            drop.position().distance(point) <= SimScalar::HALF,
            "at the point: {:?}",
            drop.position()
        );
        assert_eq!(drop.aboard(), []);
        assert!(drop.world.entities[&drop.carrier].order_queue.is_empty());
        Ok(drop.world.compute_checksum())
    })
}

/// P-5: on open ground the first passenger lands exactly at the carrier's position, the next
/// nearby, and none farther than `max_unload_range` or on illegal ground.
#[test]
fn passengers_land_nearest_the_carrier() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::open(rotation)?;
        let spec = drop.spec()?;
        let period = u32::from(spec.unload_period_ticks);
        let soldier = drop.soldier;
        drop.board(soldier, 8)?;
        let landings = record(&mut drop, &UnitOrder::UnloadAll, 7 * period + 1);
        assert_eq!(landings.len(), 8);
        assert_eq!(
            landings[0].landed_at, landings[0].carrier_at,
            "the first lands below"
        );
        for landing in &landings {
            assert!(
                landing.landed_at.distance(landing.carrier_at) <= spec.max_unload_range,
                "{landing:?}"
            );
        }
        Ok(drop.world.compute_checksum())
    })
}

/// A large walker: one filling at least two slots, no carrier or worker.
fn large_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    kind_where(world, |arch| {
        arch.default_locomotion.mover_type == MoverType::Ground
            && arch.default_locomotion.max_speed > SimScalar::ZERO
            && !arch.is_immobile_by_default()
            && arch.capabilities.transport.is_none()
            && arch.capabilities.harvester.is_none()
            && arch.supply_cost >= Supply::whole(2)
            && arch.selectable
    })
}

/// P-6: on a one-cell island a passenger too large for the cell is skipped for a smaller one
/// behind it, and only a landing starts the period.
#[test]
fn a_blocked_passenger_does_not_hold_back_the_next() -> TestResult {
    under_rotations(|rotation| {
        let island = |x: u32, y: u32| x != 20 || y != 20;
        let mut drop = Drop::with_map(rotation, 40, island, at(20.5, 20.5))?;
        let period = drop.spec()?.unload_period_ticks;
        let large = large_kind(&drop.world)?;
        let body = drop.world.catalog.get_mut(large)?;
        body.collision_radius = SimScalar::from_num(1);
        body.default_locomotion.terrain_radius = SimScalar::from_num(1);
        let soldier = drop.soldier;
        let big = drop.board(large, 1)?;
        let small = drop.board(soldier, 1)?;
        assert!(
            big[0] < small[0],
            "the large passenger is first in id order"
        );
        let landings = record(&mut drop, &UnitOrder::UnloadAll, 1);
        let order: Vec<EntityId> = landings.iter().map(|l| l.passenger).collect();
        assert_eq!(order, small, "the small passenger lands first");
        let cooldown = |drop: &Drop| drop.world.entities[&drop.carrier].unload_cooldown;
        assert_eq!(cooldown(&drop), period, "a landing starts the period");
        for _ in 0..u32::from(period) + 5 {
            drop.step(Vec::new());
        }
        assert_eq!(cooldown(&drop), 0, "a step without a landing starts none");
        assert_eq!(drop.aboard(), big);
        Ok(drop.world.compute_checksum())
    })
}

/// P-7: an `UnloadAt` carrier still flying in counts no patience; once in reach over ground with
/// room for nobody it gives up after the patience, passengers aboard.
#[test]
fn a_carrier_flying_in_does_not_give_up() -> TestResult {
    // Only the left third of the map is ground.
    let mut drop = Drop::with_map(0, 64, |x, _| x > 20, at(8.5, 32.5))?;
    let spec = drop.spec()?;
    let reach = spec.max_unload_range + drop.carrier_arch()?.collision_radius;
    let soldier = drop.soldier;
    drop.board(soldier, 2)?;
    let point = at(56.5, 32.5);
    let mut first_in_reach = None;
    let mut gave_up = None;
    for step in 0..600 {
        let commands = if step == 0 {
            drop.command(UnitOrder::UnloadAt { target: point }, false)
        } else {
            Vec::new()
        };
        if first_in_reach.is_none() && drop.position().distance(point) <= reach {
            first_in_reach = Some(step);
        }
        drop.step(commands);
        let reported = drop
            .world
            .task_events()
            .iter()
            .any(|event| event.kind == TaskEventKind::NoUnloadSpace);
        if reported {
            gave_up = Some(step);
            break;
        }
    }
    let first = first_in_reach.ok_or("the carrier comes in reach")?;
    let gave_up = gave_up.ok_or("the carrier gives up over nowhere")?;
    assert!(first > 60, "a long flight in: {first} steps");
    assert!(
        gave_up >= first + 50,
        "patience counts only in reach: in reach at {first}, gave up at {gave_up}"
    );
    assert_eq!(drop.aboard().len(), 2, "the passengers stay aboard");
    Ok(())
}

/// P-8, P-A8: the period outlives the order and the unload here: `UnloadAll`, one drop, `Stop`
/// (which ends the unload here), `UnloadAll` again on the next step: the second drop is exactly
/// one period after the first.
#[test]
fn re_issuing_does_not_beat_the_period() -> TestResult {
    let mut drop = Drop::open(0)?;
    let period = u32::from(drop.spec()?.unload_period_ticks);
    let soldier = drop.soldier;
    drop.board(soldier, 3)?;
    let mut steps = Vec::new();
    for step in 0..=period {
        let commands = match step {
            0 | 2 => drop.command(UnitOrder::UnloadAll, false),
            1 => drop.command(UnitOrder::Stop, false),
            _ => Vec::new(),
        };
        if !drop.step_dropping(commands).is_empty() {
            steps.push(step);
        }
    }
    assert_eq!(steps, [0, period]);
    Ok(())
}

/// P-A5 (S24; the old P-9 narrowed to `UnloadAt`): a non-queued `Move` after an `UnloadAt`'s
/// first drop ends it, and the rest stay aboard.
#[test]
fn a_move_still_cancels_unload_at() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::open(rotation)?;
        let soldier = drop.soldier;
        drop.board(soldier, 3)?;
        drop.order(
            UnitOrder::UnloadAt {
                target: at(20.5, 20.5),
            },
            false,
        );
        assert_eq!(drop.aboard().len(), 2);
        drop.order(
            UnitOrder::Move {
                target: at(30.5, 20.5),
            },
            false,
        );
        for _ in 0..200 {
            drop.step(Vec::new());
        }
        assert_eq!(drop.aboard().len(), 2, "the rest stay aboard");
        assert!(drop.position().distance(at(30.5, 20.5)) < SimScalar::ONE);
        Ok(drop.world.compute_checksum())
    })
}

/// P-A3 (S24, S-A2): a carrier given `UnloadAll`, then after its first drop a non-queued `Move`
/// 20 away, keeps dropping one per period along its path; each passenger lands within the edge
/// bound of where the carrier was on its drop step, and the carrier never slows for a drop.
#[test]
fn a_move_does_not_cancel_unloading_here() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::with_map(rotation, 64, |_, _| false, at(12.5, 32.5))?;
        let period = u32::from(drop.spec()?.unload_period_ticks);
        let bound = drop.edge_bound()?;
        let soldier = drop.soldier;
        drop.board(soldier, 4)?;
        let mut landings = record(&mut drop, &UnitOrder::UnloadAll, 1);
        let goal = at(32.5, 32.5);
        let mut speeds = vec![drop.speed()];
        for step in 1..=3 * period {
            let commands = if step == 1 {
                drop.command(UnitOrder::Move { target: goal }, false)
            } else {
                Vec::new()
            };
            let (carrier_at, carrier_speed) = (drop.position(), drop.speed());
            let dropped = drop.step_dropping(commands);
            assert!(dropped.len() <= 1, "step {step}: one at most (S-A2)");
            speeds.push(drop.speed());
            for passenger in dropped {
                landings.push(Landing {
                    step,
                    passenger,
                    carrier_at,
                    carrier_speed,
                    landed_at: drop.world.entities[&passenger].position,
                });
            }
        }
        assert_eq!(steps_of(&landings), [0, period, 2 * period, 3 * period]);
        for landing in &landings[1..] {
            assert!(
                landing.carrier_speed > SimScalar::ZERO,
                "{landing:?}: in flight"
            );
            assert!(
                landing.landed_at.distance(landing.carrier_at) <= bound,
                "{landing:?}: within the edge bound"
            );
        }
        assert!(
            speeds.windows(2).all(|pair| pair[1] >= pair[0]),
            "the carrier never slows while it drops: {speeds:?}"
        );
        assert!(
            !drop.unloading_here(),
            "the stream ends when the hold is empty"
        );
        assert_eq!(drop.aboard(), []);
        Ok(drop.world.compute_checksum())
    })
}

/// P-A4 (Q0195 U-5 default): `UnloadAll` then a Shift-queued `Move`: the move starts on the next
/// step and the drops continue along it.
#[test]
fn a_queued_move_starts_at_once_and_the_drops_continue() -> TestResult {
    under_rotations(|rotation| {
        let mut drop = Drop::with_map(rotation, 64, |_, _| false, at(12.5, 32.5))?;
        let period = u32::from(drop.spec()?.unload_period_ticks);
        let soldier = drop.soldier;
        drop.board(soldier, 3)?;
        let goal = at(40.5, 32.5);
        let mut commands = drop.command(UnitOrder::UnloadAll, false);
        commands.extend(drop.command(UnitOrder::Move { target: goal }, true));
        let start = drop.position();
        let mut drop_steps = Vec::new();
        for step in 0..=2 * period {
            let issued = if step == 0 {
                std::mem::take(&mut commands)
            } else {
                Vec::new()
            };
            if !drop.step_dropping(issued).is_empty() {
                drop_steps.push(step);
            }
            if step == 0 {
                let front = drop.world.entities[&drop.carrier]
                    .order_queue
                    .front()
                    .cloned();
                assert_eq!(front, Some(UnitOrder::Move { target: goal }), "moving next");
            }
        }
        assert_eq!(drop_steps, [0, period, 2 * period]);
        assert!(
            drop.position().distance(start) > SimScalar::ONE,
            "it flew on"
        );
        Ok(drop.world.compute_checksum())
    })
}

/// P-A6 (Q0195 U-4 default): `Stop`, an `UnloadAt` (which then drops at its point, the period
/// unbroken), a `Load` targeting the carrier and emptying each end an unload here; after the
/// first three nobody else is dropped by it.
#[test]
fn what_ends_unloading_here() -> TestResult {
    under_rotations(|rotation| {
        let mut sums = 0_u64;
        // Stop and Load: nothing more is dropped.
        for ender in 0..2 {
            let mut drop = Drop::open(rotation)?;
            let period = u32::from(drop.spec()?.unload_period_ticks);
            let soldier = drop.soldier;
            drop.board(soldier, 3)?;
            drop.order(UnitOrder::UnloadAll, false);
            assert!(drop.unloading_here());
            if ender == 0 {
                drop.order(UnitOrder::Stop, false);
            } else {
                let walker = drop.spawn_walkers(soldier, 1)?[0];
                let commands = vec![PlayerCommand {
                    player_id: ME,
                    entities: vec![walker],
                    order: UnitOrder::Load {
                        carrier: drop.carrier,
                    },
                    queue: false,
                }];
                drop.step(commands);
            }
            assert!(!drop.unloading_here(), "case {ender}: ended");
            for _ in 0..3 * period {
                drop.step(Vec::new());
            }
            assert!(
                drop.aboard().len() >= 2,
                "case {ender}: nobody else dropped"
            );
            sums ^= drop.world.compute_checksum();
        }
        // UnloadAt takes over, and its first drop keeps the period.
        let mut drop = Drop::open(rotation)?;
        let period = u32::from(drop.spec()?.unload_period_ticks);
        let soldier = drop.soldier;
        drop.board(soldier, 3)?;
        let mut drops = Vec::new();
        for step in 0..=2 * period {
            let commands = match step {
                0 => drop.command(UnitOrder::UnloadAll, false),
                1 => drop.command(
                    UnitOrder::UnloadAt {
                        target: at(20.5, 20.5),
                    },
                    false,
                ),
                _ => Vec::new(),
            };
            if !drop.step_dropping(commands).is_empty() {
                drops.push(step);
            }
            if step >= 1 {
                assert!(
                    !drop.unloading_here(),
                    "step {step}: the UnloadAt owns the drops"
                );
            }
        }
        assert_eq!(drops, [0, period, 2 * period], "the period unbroken");
        sums ^= drop.world.compute_checksum();
        // Emptying.
        let mut drop = Drop::open(rotation)?;
        let soldier = drop.soldier;
        drop.board(soldier, 1)?;
        drop.order(UnitOrder::UnloadAll, false);
        assert_eq!(drop.aboard(), []);
        assert!(!drop.unloading_here(), "emptied, it ends");
        Ok(sums ^ drop.world.compute_checksum())
    })
}

/// P-A7: a carrier unloading here while flying over nowhere toward ground never gives up, and
/// drops once over ground; one resting over nowhere gives up with `NoUnloadSpace` after the
/// patience.
#[test]
fn a_flying_carrier_unloading_here_never_gives_up() -> TestResult {
    under_rotations(|rotation| {
        // Only the right part of the map is ground.
        let mut drop = Drop::with_map(rotation, 64, |x, _| x < 40, at(8.5, 32.5))?;
        let soldier = drop.soldier;
        drop.board(soldier, 2)?;
        drop.order(UnitOrder::UnloadAll, false);
        drop.order(
            UnitOrder::Move {
                target: at(56.5, 32.5),
            },
            false,
        );
        let mut first_drop = None;
        for step in 0..600 {
            let dropped = drop.step_dropping(Vec::new());
            let gave_up = drop
                .world
                .task_events()
                .iter()
                .any(|event| event.kind == TaskEventKind::NoUnloadSpace);
            assert!(!gave_up, "step {step}: a moving carrier never gives up");
            if first_drop.is_none() && !dropped.is_empty() {
                first_drop = Some(drop.position());
            }
        }
        let first = first_drop.ok_or("it drops once over ground")?;
        assert!(first.x > SimScalar::from_num(36), "over ground: {first:?}");
        assert_eq!(drop.aboard(), []);
        Ok(drop.world.compute_checksum())
    })?;
    // At rest over nowhere: the patience runs out.
    let mut drop = Drop::with_map(0, 64, |x, _| x < 40, at(8.5, 32.5))?;
    let soldier = drop.soldier;
    drop.board(soldier, 2)?;
    drop.order(UnitOrder::UnloadAll, false);
    let mut gave_up = None;
    for step in 1..200 {
        drop.step(Vec::new());
        if drop
            .world
            .task_events()
            .iter()
            .any(|event| event.kind == TaskEventKind::NoUnloadSpace)
        {
            gave_up = Some(step);
            break;
        }
    }
    let gave_up = gave_up.ok_or("a resting carrier gives up")?;
    assert!(gave_up >= 50, "after the patience: {gave_up}");
    assert!(!drop.unloading_here());
    assert_eq!(drop.aboard().len(), 2, "the passengers stay aboard");
    Ok(())
}

/// C-A3 (simulation side): the view's `unloading` is true while a carrier drops after a `Move`
/// replaced its order, and false once it is empty.
#[test]
fn the_view_shows_a_carrier_still_unloading() -> TestResult {
    let mut drop = Drop::open(0)?;
    let soldier = drop.soldier;
    drop.board(soldier, 2)?;
    let carrier = drop.carrier;
    let unloading = |drop: &Drop| {
        let mut view = sim_types::PlayerView::default();
        drop.world.write_player_view(ME, &mut view);
        view.carriers
            .iter()
            .find(|seen| seen.entity == carrier)
            .map(|seen| seen.unloading)
    };
    assert_eq!(unloading(&drop), Some(false));
    drop.order(UnitOrder::UnloadAll, false);
    drop.order(
        UnitOrder::Move {
            target: at(30.5, 20.5),
        },
        false,
    );
    assert_eq!(unloading(&drop), Some(true), "still dropping on the move");
    for _ in 0..100 {
        drop.step(Vec::new());
    }
    assert_eq!(drop.aboard(), []);
    assert_eq!(unloading(&drop), Some(false));
    Ok(())
}

/// P-9: a queued `Move` after `UnloadAt` runs once the carrier is empty.
#[test]
fn a_queued_move_follows_the_unload() -> TestResult {
    let mut drop = Drop::open(0)?;
    let period = u32::from(drop.spec()?.unload_period_ticks);
    let soldier = drop.soldier;
    drop.board(soldier, 2)?;
    let point = at(24.5, 20.5);
    let onward = at(20.5, 34.5);
    drop.order(UnitOrder::UnloadAt { target: point }, false);
    drop.order(UnitOrder::Move { target: onward }, true);
    let mut emptied = None;
    for step in 0..400 {
        drop.step(Vec::new());
        if emptied.is_none() && drop.aboard().is_empty() {
            emptied = Some((step, drop.position()));
        }
    }
    let (step, emptied_at) = emptied.ok_or("the carrier empties")?;
    assert!(step >= period, "two drops, one period apart");
    assert!(
        emptied_at.distance(onward) > SimScalar::from_num(10),
        "it waited at the point"
    );
    assert!(
        drop.position().distance(onward) < SimScalar::ONE,
        "then flew on"
    );
    Ok(())
}

/// P-12: an anchored carrier given `UnloadAt` out of reach ends the order with `Unreachable`,
/// passengers aboard; in reach it unloads.
#[test]
fn an_anchored_carrier_unloads_only_in_reach() -> TestResult {
    let mut drop = Drop::open(0)?;
    let spec = drop.spec()?;
    let reach = spec.max_unload_range + drop.carrier_arch()?.collision_radius;
    let soldier = drop.soldier;
    drop.board(soldier, 1)?;
    let kind = drop.world.entities[&drop.carrier].unit_type_id;
    drop.world
        .catalog
        .get_mut(kind)?
        .default_locomotion
        .max_speed = SimScalar::ZERO;
    let far = at(20.5 + f64::from(reach.to_f32()) + 2.0, 20.5);
    drop.order(UnitOrder::UnloadAt { target: far }, false);
    let unreachable = drop
        .world
        .task_events()
        .iter()
        .any(|event| event.entity == drop.carrier && event.kind == TaskEventKind::Unreachable);
    assert!(unreachable, "out of reach is unreachable");
    assert_eq!(drop.aboard().len(), 1);
    assert!(drop.world.entities[&drop.carrier].order_queue.is_empty());
    let near = at(20.5 + f64::from(reach.to_f32()) - 0.5, 20.5);
    drop.order(UnitOrder::UnloadAt { target: near }, false);
    assert!(drop.aboard().is_empty(), "in reach it unloads");
    assert_eq!(drop.position(), at(20.5, 20.5), "without moving");
    Ok(())
}

/// Plan `2026-12-07-transport-unload-cadence` D-7: the player view draws an `UnloadAt` like a
/// move to its point, and the carrier's slots fall one by one as its passengers leave.
#[test]
fn the_view_shows_the_unload_point_and_the_falling_slots() -> TestResult {
    let mut drop = Drop::open(0)?;
    let soldier = drop.soldier;
    drop.board(soldier, 2)?;
    let point = at(30.5, 20.5);
    drop.order(UnitOrder::UnloadAt { target: point }, false);
    let view = |drop: &Drop| {
        let mut view = sim_types::PlayerView::default();
        drop.world.write_player_view(ME, &mut view);
        view
    };
    let seen = view(&drop);
    let paths: Vec<_> = seen
        .order_paths
        .iter()
        .filter(|path| path.entity == drop.carrier)
        .map(|path| (path.kind, path.point))
        .collect();
    assert_eq!(
        paths,
        [(sim_types::OrderPathKind::Other, point.to_f32_array())]
    );
    let carrier = drop.carrier;
    let slots = |view: &sim_types::PlayerView| {
        view.carriers
            .iter()
            .find(|seen| seen.entity == carrier)
            .map(|carrier| carrier.slots_used)
    };
    assert_eq!(slots(&seen), Some(2));
    for _ in 0..400 {
        drop.step(Vec::new());
        let slots_now = slots(&view(&drop));
        assert_eq!(slots_now, Some(u32::try_from(drop.aboard().len())?));
    }
    assert_eq!(slots(&view(&drop)), Some(0));
    Ok(())
}
