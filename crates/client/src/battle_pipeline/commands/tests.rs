//! Verifies captured recipients, queue ordering and generation replacement without
//! advancing the simulation from submission or no-tick presentation frames.

use super::*;
use sim_core::production::{ProductionItem, ProductionJob};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{MatchResult, MoverType, PlayerSlot, ResourceNodeId, ShapeKind, SimVec2};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ME: PlayerId = PlayerId(0);
const THEM: PlayerId = PlayerId(1);

fn fixture(
) -> Result<(SimWorld, BattleCommandQueue, EntityId, PlayerId), Box<dyn std::error::Error>> {
    let world = sim_fixtures::default_battle_sandbox()?;
    let actor = world
        .entities
        .values()
        .find(|e| !e.is_immobile)
        .ok_or("mobile fixture absent")?;
    let (id, owner) = (actor.id, actor.owner);
    let mut queue = BattleCommandQueue::default();
    queue.activate(SessionGeneration::FIRST)?;
    Ok((world, queue, id, owner))
}

fn command(id: EntityId, owner: PlayerId, order: UnitOrder, queued: bool) -> PlayerCommand {
    PlayerCommand {
        player_id: owner,
        entities: vec![id],
        order,
        queue: queued,
    }
}

fn cast_ability() -> UnitOrder {
    UnitOrder::CastAbility {
        ability_index: 0,
        target_pos: None,
        target_entity: None,
    }
}

fn is_dome(archetype: &UnitArchetype) -> bool {
    matches!(archetype.shape, ShapeKind::BuildingDome { .. })
}

/// The first catalog identity `wanted` accepts; roles are found by capability, never by name.
fn type_where(
    world: &SimWorld,
    wanted: impl Fn(&UnitArchetype) -> bool,
) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|archetype| wanted(archetype))
        .map(|archetype| archetype.unit_type_id)
        .ok_or("the catalog has no such role")?)
}

/// An empty flat world with a funded player, so nothing but the order under test can refuse.
fn role_fixture() -> Result<(SimWorld, BattleCommandQueue), Box<dyn std::error::Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 7);
    world.player_resources[PlayerSlot::ALL[0]].minerals = 10_000;
    world.player_resources[PlayerSlot::ALL[0]].gas = 10_000;
    let mut queue = BattleCommandQueue::default();
    queue.activate(SessionGeneration::FIRST)?;
    Ok((world, queue))
}

/// Spawns a mobile unit of `ME` in the middle of the map's lower half, spaced by `slot`.
fn unit_where(
    world: &mut SimWorld,
    slot: i32,
    wanted: impl Fn(&UnitArchetype) -> bool,
) -> Result<EntityId, Box<dyn std::error::Error>> {
    let unit_type = type_where(world, |a| !is_dome(a) && wanted(a))?;
    let position = SimVec2::new(SimScalar::from_i32(8 + 3 * slot), SimScalar::from_i32(10));
    Ok(world.spawn_unit(unit_type, ME, position)?)
}

fn builder(world: &mut SimWorld, slot: i32) -> Result<EntityId, Box<dyn std::error::Error>> {
    unit_where(world, slot, |a| a.capabilities.can_construct())
}

/// A mobile unit that gathers, builds and carries nothing.
fn soldier(world: &mut SimWorld, slot: i32) -> Result<EntityId, Box<dyn std::error::Error>> {
    unit_where(world, slot, |a| {
        is_armed(a)
            && a.capabilities.harvester.is_none()
            && !a.capabilities.can_construct()
            && a.capabilities.transport.is_none()
            && a.default_locomotion.mover_type == MoverType::Ground
    })
}

/// A structure of `builder`'s faction that the player can start at once on open ground.
fn buildable(
    world: &SimWorld,
    builder: EntityId,
) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
    let faction = world
        .catalog
        .get(
            world
                .entities
                .get(&builder)
                .ok_or("builder absent")?
                .unit_type_id,
        )?
        .faction;
    type_where(world, |a| {
        is_dome(a)
            && a.faction == faction
            && a.requires_structures.is_empty()
            && !a.capabilities.is_gas_extractor
    })
}

/// Runs prepared commands through the real tick path.
fn run_tick(world: &mut SimWorld, queue: &mut BattleCommandQueue) -> TestResult {
    let (mut input, mut sequences, mut rejected) = (bundle(), Vec::new(), Vec::new());
    queue.prepare_tick(world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(rejected, []);
    world.step(&input);
    assert_eq!(world.diagnostics(), []);
    Ok(())
}

/// Orders a real foundation, ticks until its builder has laid it, and returns both.
fn lay_foundation(
    world: &mut SimWorld,
    queue: &mut BattleCommandQueue,
) -> Result<(EntityId, EntityId), Box<dyn std::error::Error>> {
    let worker = builder(world, 0)?;
    let structure_type = buildable(world, worker)?;
    let order = UnitOrder::Build {
        structure_type,
        cell_x: 20,
        cell_y: 20,
    };
    queue.submit(world, command(worker, ME, order, false))?;
    for _ in 0..1200 {
        run_tick(world, queue)?;
        let laid = world.entities.values().find(|e| e.construction.is_some());
        if let Some(foundation) = laid {
            assert!(!foundation.is_completed);
            return Ok((worker, foundation.id));
        }
    }
    Err("the builder never laid the foundation".into())
}

/// `incapable` is refused alone, and left out of a selection that also holds `capable`.
fn assert_only_capable_receives(
    world: &SimWorld,
    queue: &mut BattleCommandQueue,
    capable: EntityId,
    incapable: EntityId,
    order: &UnitOrder,
) -> TestResult {
    assert_eq!(
        queue.submit(world, command(incapable, ME, order.clone(), false)),
        Err(SubmissionError::Capability(incapable))
    );
    queue.submit_selection(world, ME, &[incapable, capable], order.clone(), false)?;
    let (_, sent) = queue.pending_commands().last().ok_or("nothing queued")?;
    assert_eq!(sent.entities, [capable]);
    assert_eq!(&sent.order, order);
    Ok(())
}

fn bundle() -> TickBundle {
    TickBundle {
        tick: Tick(0),
        commands: Vec::new(),
        state_checksum: None,
    }
}

#[test]
fn submit_never_steps_and_prepared_bundle_preserves_order_and_queue_flag() -> TestResult {
    let (world, mut queue, id, owner) = fixture()?;
    let checksum = world.compute_checksum();
    let a = queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false))?;
    let b = queue.submit(
        &world,
        command(
            id,
            owner,
            UnitOrder::Move {
                target: SimVec2::new(SimScalar::from_i32(4), SimScalar::from_i32(4)),
            },
            true,
        ),
    )?;
    assert_eq!(world.current_tick, 0);
    assert_eq!(world.compute_checksum(), checksum);
    assert_eq!(queue.pending_len(), 2);
    let mut input = bundle();
    let mut sequences = Vec::new();
    let mut rejected = Vec::new();
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(sequences, [a, b]);
    assert_eq!(input.commands.len(), 2);
    assert!(!input.commands[0].queue);
    assert!(input.commands[1].queue);
    assert_eq!(input.commands[0].order, UnitOrder::HoldPosition);
    assert_eq!(queue.pending_len(), 0);
    assert_eq!(rejected, []);
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(input.commands, []);
    assert_eq!(sequences, []);
    Ok(())
}

#[test]
fn an_immediate_refusal_outlives_a_later_submission() -> TestResult {
    let (world, mut queue, id, owner) = fixture()?;
    assert_eq!(queue.latest_refusal(), None);

    queue.reject(&SubmissionError::NoDestination);
    assert_eq!(
        queue.latest_refusal(),
        Some((1, &SubmissionError::NoDestination))
    );
    assert_eq!(
        queue.status(),
        "Order rejected: there is no walkable ground there"
    );

    queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false))?;
    assert_eq!(queue.status(), "1 order queued");
    assert_eq!(
        queue.latest_refusal(),
        Some((1, &SubmissionError::NoDestination)),
        "routine progress must not hide a refusal"
    );

    queue.reject(&SubmissionError::NoDestination);
    assert_eq!(
        queue.latest_refusal(),
        Some((2, &SubmissionError::NoDestination)),
        "a repeated refusal is a new one"
    );
    Ok(())
}

#[test]
fn a_revalidation_failure_is_reported_per_player_and_not_as_a_refusal() -> TestResult {
    let (mut world, mut queue, id, owner) = fixture()?;
    queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false))?;
    world.match_state.result = MatchResult::Draw { tick: Tick(0) };

    let (mut input, mut sequences, mut rejected) = (bundle(), Vec::new(), Vec::new());
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;

    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].player, owner);
    assert_eq!(queue.status(), "Order rejected: the match is over");
    assert_eq!(queue.latest_refusal(), None);
    Ok(())
}

#[test]
fn a_new_session_forgets_its_refusals() -> TestResult {
    let (_, mut queue, _, _) = fixture()?;
    queue.reject(&SubmissionError::NoDestination);
    queue.activate(SessionGeneration::FIRST.next()?)?;
    assert_eq!(queue.latest_refusal(), None);
    Ok(())
}

#[test]
fn dead_or_foreign_captured_actor_is_rejected_without_substitution() -> TestResult {
    for foreign in [false, true] {
        let (mut world, mut queue, id, owner) = fixture()?;
        let sequence = queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false))?;
        let actor = world.entities.get_mut(&id).ok_or("actor absent")?;
        if foreign {
            actor.owner = PlayerId(owner.0 + 1);
        } else {
            actor.hp = SimScalar::ZERO;
        }
        let mut input = bundle();
        let mut sequences = Vec::new();
        let mut rejected = Vec::new();
        queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
        assert_eq!(input.commands, []);
        assert_eq!(sequences, []);
        assert_eq!(rejected.len(), 1);
        assert_eq!(rejected[0].sequence, sequence);
        assert_eq!(
            rejected[0].reason,
            if foreign {
                SubmissionError::ForeignRecipient(id)
            } else {
                SubmissionError::UnavailableRecipient(id)
            }
        );
        assert_eq!(world.current_tick, 0);
    }
    Ok(())
}

#[test]
fn replacement_discards_pending_old_generation_and_identity_overflow_is_typed() -> TestResult {
    let (world, mut queue, id, owner) = fixture()?;
    queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false))?;
    queue.activate(SessionGeneration::FIRST.next()?)?;
    assert_eq!(queue.pending_len(), 0);
    queue.next_sequence = u64::MAX;
    assert_eq!(
        queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false)),
        Err(SubmissionError::SequenceExhausted)
    );
    assert_eq!(queue.pending_len(), 0);
    assert_eq!(
        SessionGeneration(u64::MAX).next(),
        Err(SubmissionError::GenerationExhausted)
    );
    Ok(())
}

#[test]
fn absent_session_and_unsupported_capability_are_explicit() -> TestResult {
    let (world, _, id, owner) = fixture()?;
    let mut queue = BattleCommandQueue::default();
    assert_eq!(
        queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false)),
        Err(SubmissionError::NotReady)
    );
    queue.activate(SessionGeneration::FIRST)?;
    assert_eq!(
        queue.submit(&world, command(id, owner, cast_ability(), false)),
        Err(SubmissionError::Capability(id)),
        "a cast that is no targeted effect-tree ability"
    );
    assert_eq!(queue.pending_len(), 0);
    Ok(())
}

#[test]
fn reused_generation_does_not_discard_captured_intent() -> TestResult {
    let (world, mut queue, id, owner) = fixture()?;
    queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false))?;
    assert_eq!(
        queue.activate(SessionGeneration::FIRST),
        Err(SubmissionError::StaleGeneration)
    );
    assert_eq!(queue.pending_len(), 1);
    Ok(())
}

#[test]
fn stationary_armed_actor_can_target_hostile_but_cannot_attack_move() -> TestResult {
    let (mut world, mut queue, _, _) = fixture()?;
    let actor = world
        .entities
        .values()
        .find(|entity| {
            world
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(|a| a.weapon.is_some() || a.ground_weapon.is_some())
        })
        .ok_or("armed actor absent")?;
    let (id, owner) = (actor.id, actor.owner);
    let target = world
        .entities
        .values()
        .find(|e| e.owner != owner)
        .ok_or("enemy absent")?
        .id;
    world
        .entities
        .get_mut(&id)
        .ok_or("actor absent")?
        .is_immobile = true;
    queue.submit(&world, command(id, owner, UnitOrder::attack(target), false))?;
    assert_eq!(
        queue.submit(
            &world,
            command(
                id,
                owner,
                UnitOrder::AttackMove {
                    target: SimVec2::ZERO
                },
                false
            )
        ),
        Err(SubmissionError::Capability(id))
    );
    // An own unit is a valid target (plan `2026-11-24-attack-orders` D-4, B-175), but a unit
    // never attacks itself (D-2, Q0104's default).
    assert_eq!(
        queue.submit(&world, command(id, owner, UnitOrder::attack(id), false)),
        Err(SubmissionError::Capability(id))
    );
    world.entities.get_mut(&target).ok_or("target absent")?.hp = SimScalar::ZERO;
    let mut input = bundle();
    let mut sequences = Vec::new();
    let mut rejected = Vec::new();
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(input.commands, []);
    assert_eq!(rejected[0].reason, SubmissionError::InvalidTarget(target));
    Ok(())
}

#[test]
fn prepared_sequence_indices_match_real_game_outcomes() -> TestResult {
    use sim_types::RenderSnapshot;
    let (mut world, mut queue, mover, owner) = fixture()?;
    let producer = world
        .entities
        .values()
        .find(|entity| {
            entity.owner == owner
                && world
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|a| !a.trains_units.is_empty())
        })
        .ok_or("authored producer absent")?
        .id;
    // Invalid product admission is deliberately left to the authoritative phase.
    let production = queue.submit(
        &world,
        command(
            producer,
            owner,
            UnitOrder::Produce {
                unit_type: UnitTypeId(u16::MAX),
            },
            true,
        ),
    )?;
    // A task order with nowhere to carry its load is still answered by the simulation.
    world.entities.get_mut(&mover).ok_or("mover absent")?.cargo = Some(sim_core::entity::Cargo {
        kind: sim_types::ResourceKind::Mineral,
        amount: 5,
    });
    let game = queue.submit(&world, command(mover, owner, UnitOrder::ReturnCargo, false))?;
    let movement = queue.submit(
        &world,
        command(
            mover,
            owner,
            UnitOrder::Move {
                target: SimVec2::new(SimScalar::from_i32(4), SimScalar::from_i32(4)),
            },
            false,
        ),
    )?;
    let mut input = bundle();
    let mut sequences = Vec::new();
    let mut rejected = Vec::new();
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    let mut snapshot = RenderSnapshot::default();
    world.step_into(&input, &mut snapshot);
    let production_outcomes: Vec<_> = world.drain_production_outcomes().collect();
    let movement_outcomes: Vec<_> = world.drain_movement_outcomes().collect();
    let game_outcomes: Vec<_> = world.drain_game_command_outcomes().collect();
    assert_eq!(production_outcomes.len(), 1);
    assert_eq!(movement_outcomes.len(), 1);
    assert_eq!(game_outcomes.len(), 1);
    assert_eq!(sequences[game_outcomes[0].command_index], game);
    assert_eq!(game_outcomes[0].tick, Tick(1));
    assert_eq!(sequences[production_outcomes[0].command_index], production);
    assert_eq!(sequences[movement_outcomes[0].command_index], movement);
    assert_eq!(production_outcomes[0].tick, Tick(1));
    assert_eq!(movement_outcomes[0].tick, Tick(1));
    assert!(production_outcomes[0].result.is_err());
    assert_eq!(world.diagnostics(), []);
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    world.step_into(&input, &mut snapshot);
    assert_eq!(world.production_outcomes(), []);
    assert_eq!(world.movement_outcomes(), []);
    assert_eq!(world.game_command_outcomes(), []);
    assert_eq!(production_outcomes.len(), 1);
    assert_eq!(movement_outcomes.len(), 1);
    Ok(())
}

#[test]
fn fatal_catalog_revalidation_preserves_pending_batch_and_existing_output() -> TestResult {
    let (mut world, mut queue, id, owner) = fixture()?;
    queue.submit(&world, command(id, owner, UnitOrder::HoldPosition, false))?;
    world
        .entities
        .get_mut(&id)
        .ok_or("actor absent")?
        .unit_type_id = UnitTypeId(u16::MAX);
    let mut input = bundle();
    input.tick = Tick(17);
    input
        .commands
        .push(command(id, owner, UnitOrder::Stop, false));
    let before = input.clone();
    let mut sequences = vec![SubmissionSequence(99)];
    let mut rejected = Vec::new();
    assert_eq!(
        queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected),
        Err(SubmissionError::MissingArchetype(id))
    );
    assert_eq!(input, before);
    assert_eq!(sequences, [SubmissionSequence(99)]);
    assert_eq!(rejected, []);
    assert_eq!(queue.pending_len(), 1);
    Ok(())
}

#[test]
fn target_availability_matches_simulation_at_submission_and_execution() -> TestResult {
    use sim_map::VisionSource;
    let (mut world, mut queue, id, owner) = fixture()?;
    let target = world
        .entities
        .values()
        .find(|e| e.owner != owner)
        .ok_or("hostile target absent")?
        .id;
    let target_pos = world.entities.get(&target).ok_or("target absent")?.position;
    let order = UnitOrder::attack(target);
    world
        .entities
        .get_mut(&target)
        .ok_or("target absent")?
        .is_invulnerable = true;
    assert!(!world.is_entity_available_for_combat(owner, target));
    assert_eq!(
        queue.submit(&world, command(id, owner, order.clone(), false)),
        Err(SubmissionError::InvalidTarget(target))
    );
    world
        .entities
        .get_mut(&target)
        .ok_or("target absent")?
        .is_invulnerable = false;
    world
        .entities
        .get_mut(&target)
        .ok_or("target absent")?
        .is_cloaked = true;
    let owner_slot = owner.slot().ok_or("owner has no player slot")?;
    for detector in [false, true] {
        let vision = &mut world.vision_maps[owner_slot];
        vision.begin_tick_update();
        vision.apply_vision_source(
            &world.map,
            &VisionSource {
                pos: target_pos,
                mover_type: MoverType::Air,
                sight_radius: SimScalar::from_i32(3),
                detection_radius: if detector {
                    SimScalar::from_i32(3)
                } else {
                    SimScalar::ZERO
                },
            },
        );
        vision.end_tick_update();
        assert_eq!(
            world.is_entity_available_for_combat(owner, target),
            detector
        );
        let submitted = queue.submit(&world, command(id, owner, order.clone(), false));
        if detector {
            assert!(submitted.is_ok());
        } else {
            assert_eq!(submitted, Err(SubmissionError::InvalidTarget(target)));
        }
    }
    world.vision_maps[owner_slot].begin_tick_update();
    world.vision_maps[owner_slot].end_tick_update();
    let mut input = bundle();
    let mut sequences = Vec::new();
    let mut rejected = Vec::new();
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(input.commands, []);
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].reason, SubmissionError::InvalidTarget(target));
    world
        .entities
        .get_mut(&target)
        .ok_or("target absent")?
        .is_cloaked = false;
    assert!(world.is_entity_available_for_combat(owner, target));
    queue.submit(&world, command(id, owner, order, false))?;
    Ok(())
}

#[test]
fn return_cargo_needs_cargo() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let laden = soldier(&mut world, 0)?;
    let empty = soldier(&mut world, 1)?;
    world.entities.get_mut(&laden).ok_or("laden absent")?.cargo = Some(sim_core::entity::Cargo {
        kind: sim_types::ResourceKind::Mineral,
        amount: 5,
    });
    assert_only_capable_receives(&world, &mut queue, laden, empty, &UnitOrder::ReturnCargo)
}

#[test]
fn harvest_needs_a_harvester() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let worker = unit_where(&mut world, 0, |a| a.capabilities.harvester.is_some())?;
    let other = soldier(&mut world, 1)?;
    let order = UnitOrder::Harvest {
        target: ResourceNodeId(0),
    };
    assert_only_capable_receives(&world, &mut queue, worker, other, &order)
}

#[test]
fn roster_orders_reach_only_capable_units() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let worker = unit_where(&mut world, 0, |a| a.capabilities.harvester.is_some())?;
    soldier(&mut world, 1)?;
    let order = UnitOrder::Harvest {
        target: ResourceNodeId(0),
    };
    queue.submit_roster_order(&world, ME, order, false)?;
    let (_, sent) = queue.pending_commands().last().ok_or("nothing queued")?;
    assert_eq!(sent.entities, [worker]);
    Ok(())
}

#[test]
fn build_goes_only_to_units_that_can_raise_it() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let worker = builder(&mut world, 0)?;
    let other = soldier(&mut world, 1)?;
    let structure_type = buildable(&world, worker)?;
    let order = UnitOrder::Build {
        structure_type,
        cell_x: 20,
        cell_y: 20,
    };
    assert_only_capable_receives(&world, &mut queue, worker, other, &order)?;

    let own_faction = world.catalog.get(structure_type)?.faction;
    let foreign = type_where(&world, |a| is_dome(a) && a.faction != own_faction)?;
    let mobile = type_where(&world, |a| !is_dome(a) && a.faction == own_faction)?;
    for structure_type in [foreign, mobile] {
        let order = UnitOrder::Build {
            structure_type,
            cell_x: 20,
            cell_y: 20,
        };
        assert_eq!(
            queue.submit(&world, command(worker, ME, order, false)),
            Err(SubmissionError::Capability(worker))
        );
    }
    Ok(())
}

#[test]
fn build_of_an_unknown_structure_is_a_typed_rejection() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let worker = builder(&mut world, 0)?;
    let unknown = UnitTypeId(u16::MAX);
    let order = UnitOrder::Build {
        structure_type: unknown,
        cell_x: 20,
        cell_y: 20,
    };
    let expected = Err(SubmissionError::InvalidStructure(unknown));
    assert_eq!(
        queue.submit(&world, command(worker, ME, order.clone(), false)),
        expected
    );
    assert_eq!(
        queue.submit_selection(&world, ME, &[worker], order, false),
        expected
    );
    assert!(!SubmissionError::InvalidStructure(unknown).is_fatal());
    Ok(())
}

#[test]
fn construct_goes_only_to_units_that_can_raise_the_foundation() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (worker, foundation) = lay_foundation(&mut world, &mut queue)?;
    let other = soldier(&mut world, 3)?;
    let order = UnitOrder::Construct { foundation };
    assert_only_capable_receives(&world, &mut queue, worker, other, &order)
}

#[test]
fn construct_refuses_a_foundation_that_is_foreign_or_dead() -> TestResult {
    for dead in [false, true] {
        let (mut world, mut queue) = role_fixture()?;
        let (worker, foundation) = lay_foundation(&mut world, &mut queue)?;
        let target = world
            .entities
            .get_mut(&foundation)
            .ok_or("foundation absent")?;
        if dead {
            target.hp = SimScalar::ZERO;
        } else {
            target.owner = THEM;
        }
        assert_eq!(
            queue.submit(
                &world,
                command(worker, ME, UnitOrder::Construct { foundation }, false)
            ),
            Err(SubmissionError::InvalidTarget(foundation))
        );
    }
    Ok(())
}

#[test]
fn research_and_production_are_left_to_the_simulation() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let unit = soldier(&mut world, 0)?;
    for order in [
        UnitOrder::Research { upgrade: u32::MAX },
        UnitOrder::Produce {
            unit_type: UnitTypeId(u16::MAX),
        },
    ] {
        queue.submit(&world, command(unit, ME, order, false))?;
    }
    run_tick(&mut world, &mut queue)?;
    assert_eq!(world.production_outcomes().len(), 2);
    assert!(world
        .production_outcomes()
        .iter()
        .all(|o| o.result.is_err()));
    Ok(())
}

#[test]
fn cancel_production_needs_a_queued_job() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let hall = type_where(&world, is_dome)?;
    let busy = world.spawn_structure(hall, ME, 10, 20)?;
    let quiet = world.spawn_structure(hall, ME, 30, 20)?;
    world
        .entities
        .get_mut(&busy)
        .ok_or("structure absent")?
        .production_queue
        .push_back(ProductionJob {
            item: ProductionItem::Unit(UnitTypeId(0)),
            remaining_ticks: 10,
            total_ticks: 10,
            reserved_supply: sim_types::Supply::ZERO,
            in_production: true,
            paid_minerals: 0,
            paid_gas: 0,
        });
    let order = UnitOrder::CancelProduction { job_index: 0 };
    assert_only_capable_receives(&world, &mut queue, busy, quiet, &order)
}

#[test]
fn load_needs_a_mobile_ground_unit_other_than_the_carrier() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let carrier = unit_where(&mut world, 0, |a| a.capabilities.transport.is_some())?;
    let passenger = soldier(&mut world, 1)?;
    let flyer = unit_where(&mut world, 2, |a| {
        a.default_locomotion.mover_type == MoverType::Air
    })?;
    let order = UnitOrder::Load { carrier };
    assert_only_capable_receives(&world, &mut queue, passenger, flyer, &order)?;

    let hall = type_where(&world, is_dome)?;
    let structure = world.spawn_structure(hall, ME, 30, 20)?;
    assert_eq!(
        queue.submit(&world, command(structure, ME, order.clone(), false)),
        Err(SubmissionError::Capability(structure))
    );

    // Every shipped carrier flies, so the rule is exercised on a ground copy of one.
    let entity = world.entities.get(&carrier).ok_or("carrier absent")?;
    let mut ground = world.catalog.get(entity.unit_type_id)?.clone();
    ground.default_locomotion.mover_type = MoverType::Ground;
    assert!(!capable(&world, entity, &ground, &order, None));
    assert!(capable(
        &world,
        entity,
        &ground,
        &UnitOrder::Load { carrier: passenger },
        None
    ));
    Ok(())
}

#[test]
fn unload_needs_a_carrier() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let carrier = unit_where(&mut world, 0, |a| a.capabilities.transport.is_some())?;
    let other = soldier(&mut world, 1)?;
    assert_only_capable_receives(&world, &mut queue, carrier, other, &UnitOrder::UnloadAll)
}

#[test]
fn cancel_construction_reaches_an_unfinished_foundation() -> TestResult {
    use sim_core::economy::GameCommandReceipt;
    let (mut world, mut queue) = role_fixture()?;
    let (worker, foundation) = lay_foundation(&mut world, &mut queue)?;
    assert_only_capable_receives(
        &world,
        &mut queue,
        foundation,
        worker,
        &UnitOrder::CancelConstruction,
    )?;
    run_tick(&mut world, &mut queue)?;
    assert!(matches!(
        world.game_command_outcomes()[0].result,
        Ok(GameCommandReceipt::Refunded { .. })
    ));
    Ok(())
}

#[test]
fn every_other_order_refuses_a_foundation() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (worker, foundation) = lay_foundation(&mut world, &mut queue)?;
    let structure_type = world
        .entities
        .get(&foundation)
        .ok_or("foundation absent")?
        .unit_type_id;
    let enemy_type = type_where(&world, |a| !is_dome(a))?;
    let enemy = world.spawn_unit(
        enemy_type,
        THEM,
        SimVec2::new(SimScalar::from_i32(9), SimScalar::from_i32(9)),
    )?;
    let target = SimVec2::new(SimScalar::from_i32(4), SimScalar::from_i32(4));
    for order in [
        UnitOrder::Idle,
        UnitOrder::Move { target },
        UnitOrder::AttackMove { target },
        UnitOrder::attack(enemy),
        UnitOrder::HoldPosition,
        UnitOrder::Stop,
        UnitOrder::UseStim,
        UnitOrder::Produce {
            unit_type: structure_type,
        },
        UnitOrder::Harvest {
            target: ResourceNodeId(0),
        },
        UnitOrder::ReturnCargo,
        UnitOrder::Build {
            structure_type,
            cell_x: 30,
            cell_y: 30,
        },
        UnitOrder::Construct { foundation },
        UnitOrder::Research { upgrade: 0 },
        UnitOrder::CancelProduction { job_index: 0 },
        UnitOrder::Load { carrier: worker },
        UnitOrder::UnloadAll,
    ] {
        assert_eq!(
            queue.submit(&world, command(foundation, ME, order.clone(), false)),
            Err(SubmissionError::UnavailableRecipient(foundation)),
            "{order:?}"
        );
    }
    Ok(())
}

#[test]
fn a_foundation_finished_while_its_cancel_waits_is_a_capability_rejection() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (_, foundation) = lay_foundation(&mut world, &mut queue)?;
    let sequence = queue.submit(
        &world,
        command(foundation, ME, UnitOrder::CancelConstruction, false),
    )?;
    let finished = world
        .entities
        .get_mut(&foundation)
        .ok_or("foundation absent")?;
    finished.construction = None;
    finished.is_completed = true;
    let (mut input, mut sequences, mut rejected) = (bundle(), Vec::new(), Vec::new());
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(input.commands, []);
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].sequence, sequence);
    assert_eq!(rejected[0].reason, SubmissionError::Capability(foundation));
    Ok(())
}

#[test]
fn commands_after_the_match_are_refused_at_submission_and_at_preparation() -> TestResult {
    type Close = fn(&mut SimWorld);
    let closes: [(Close, SubmissionError); 2] = [
        (
            |world| {
                world.match_state.result = MatchResult::Draw { tick: Tick(1) };
            },
            SubmissionError::MatchOver,
        ),
        (
            |world| world.match_state.defeated = 1,
            SubmissionError::PlayerDefeated(ME),
        ),
    ];
    for (close, expected) in closes {
        let (mut world, mut queue) = role_fixture()?;
        let unit = soldier(&mut world, 0)?;
        let sequence = queue.submit(&world, command(unit, ME, UnitOrder::Stop, false))?;
        close(&mut world);
        assert!(!expected.is_fatal());

        // Prepared first: the pending order would otherwise be executed against a closed match.
        let (mut input, mut sequences, mut rejected) = (bundle(), Vec::new(), Vec::new());
        queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
        assert_eq!(input.commands, []);
        assert_eq!(rejected.len(), 1);
        assert_eq!(rejected[0].sequence, sequence);
        assert_eq!(rejected[0].reason, expected);

        // A closed match outranks every other answer, including an unknown structure.
        let unknown = UnitOrder::Build {
            structure_type: UnitTypeId(u16::MAX),
            cell_x: 1,
            cell_y: 1,
        };
        assert_eq!(
            queue.submit(&world, command(unit, ME, UnitOrder::Stop, false)),
            Err(expected.clone())
        );
        assert_eq!(
            queue.submit_selection(&world, ME, &[unit], unknown, false),
            Err(expected.clone())
        );
        assert_eq!(
            queue.submit_roster_order(&world, ME, UnitOrder::Stop, false),
            Err(expected.clone())
        );
        assert_eq!(queue.pending_len(), 0);
    }
    Ok(())
}

#[test]
fn a_defeat_closes_the_match_only_for_that_player() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let enemy_type = type_where(&world, |a| !is_dome(a))?;
    let enemy = world.spawn_unit(enemy_type, THEM, SimVec2::ZERO)?;
    world.match_state.defeated = 1;
    queue.submit(&world, command(enemy, THEM, UnitOrder::Stop, false))?;
    Ok(())
}

#[test]
fn arming_is_any_weapon_slot() -> TestResult {
    let (world, _) = role_fixture()?;
    let armed = world
        .catalog
        .archetypes()
        .find(|a| a.weapon.is_some())
        .ok_or("no armed archetype")?;
    assert!(is_armed(armed));
    let mut unarmed = armed.clone();
    unarmed.weapon = None;
    unarmed.ground_weapon = None;
    unarmed.air_weapon = None;
    assert!(!is_armed(&unarmed));
    unarmed.air_weapon = armed.weapon.clone();
    assert!(is_armed(&unarmed));
    Ok(())
}

/// G-8: in a mixed selection, only units whose overclock is unlocked receive it. One overclock
/// type needs research and another does not, so the order is admitted, and before this rule the
/// locked units received it and silently did nothing. The shipped catalog need not have an
/// overclock that no research unlocks, so the test gives one to an armed type that no upgrade
/// names.
#[test]
fn stim_goes_only_to_units_whose_overclock_is_unlocked() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let locks = |world: &SimWorld, a: &UnitArchetype| {
        world
            .upgrade_catalog
            .unlocks_ability(&a.slug, OVERCLOCK_ABILITY_SLUG)
    };
    let locked_type = type_where(&world, |a| {
        !is_dome(a) && a.overclock.is_some() && locks(&world, a)
    })?;
    let free_type = type_where(&world, |a| {
        !is_dome(a) && a.weapon.is_some() && a.overclock.is_none() && !locks(&world, a)
    })?;
    world.catalog.get_mut(free_type)?.overclock = world.catalog.get(locked_type)?.overclock;
    let locked = unit_where(&mut world, 0, |a| a.unit_type_id == locked_type)?;
    let free = unit_where(&mut world, 1, |a| a.unit_type_id == free_type)?;

    queue.submit_selection(&world, ME, &[locked, free], UnitOrder::UseStim, false)?;
    let (_, sent) = queue.pending_commands().last().ok_or("nothing queued")?;
    assert_eq!(sent.entities, [free], "the locked unit cannot stim yet");
    assert_eq!(
        queue.submit(&world, command(locked, ME, UnitOrder::UseStim, false)),
        Err(SubmissionError::Capability(locked))
    );
    assert_eq!(
        queue.submit_selection(&world, ME, &[locked], UnitOrder::UseStim, false),
        Err(SubmissionError::EmptySelection)
    );

    let locked_slug = world.catalog.get(locked_type)?.slug.clone();
    let unlock = world
        .upgrade_catalog
        .upgrades()
        .find(|upgrade| {
            upgrade.effects.iter().any(|effect| {
                matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, ability_slug }
                    if *target_slug == locked_slug && ability_slug == OVERCLOCK_ABILITY_SLUG)
            })
        })
        .ok_or("the catalog names the unlocking upgrade")?
        .slug
        .clone();
    world.research_upgrade(ME, &unlock)?;
    queue.submit_selection(&world, ME, &[locked, free], UnitOrder::UseStim, false)?;
    let (_, sent) = queue.pending_commands().last().ok_or("nothing queued")?;
    assert_eq!(sent.entities, [locked, free]);
    Ok(())
}

/// Q0053 / B-33: the client offers a stim only when the simulation would admit it, so a unit
/// whose life does not exceed the life cost is not sent `UseStim`.
#[test]
fn stim_is_not_offered_without_more_life_than_its_cost() -> TestResult {
    let (mut world, _queue) = role_fixture()?;
    let stim_type = type_where(&world, |a| !is_dome(a) && a.overclock.is_some())?;
    let unit = unit_where(&mut world, 0, |a| a.unit_type_id == stim_type)?;
    let archetype = world.catalog.get(stim_type)?.clone();
    let cost = archetype.overclock.ok_or("overclock")?.hp_cost;
    let unlock_all = |world: &mut SimWorld| -> TestResult {
        let unlocks: Vec<String> = world
            .upgrade_catalog
            .upgrades()
            .filter(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, sim_types::UpgradeEffect::UnlockAbility { ability_slug, .. }
                        if ability_slug == OVERCLOCK_ABILITY_SLUG)
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .collect();
        for slug in unlocks {
            world.research_upgrade(ME, &slug)?;
        }
        Ok(())
    };
    unlock_all(&mut world)?;
    for (life, offered) in [
        (cost - SimScalar::ONE, false),
        (cost, false),
        (cost + SimScalar::ONE, true),
    ] {
        world.entities.get_mut(&unit).ok_or("unit absent")?.hp = life;
        let entity = world.entities.get(&unit).ok_or("unit absent")?;
        assert_eq!(
            can_overclock(&world, entity, &archetype),
            offered,
            "stim offered at {life:?} life"
        );
    }
    Ok(())
}

/// The inspector's roster `Overclock` goes through the same rule.
#[test]
fn roster_stim_skips_units_whose_overclock_is_locked() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let locked_type = type_where(&world, |a| {
        !is_dome(a)
            && a.overclock.is_some()
            && world
                .upgrade_catalog
                .unlocks_ability(&a.slug, OVERCLOCK_ABILITY_SLUG)
    })?;
    let locked = unit_where(&mut world, 0, |a| a.unit_type_id == locked_type)?;
    let entity = world.entities.get(&locked).ok_or("unit absent")?;
    assert!(!can_overclock(
        &world,
        entity,
        world.catalog.get(locked_type)?
    ));
    assert_eq!(
        queue.submit_roster_order(&world, ME, UnitOrder::UseStim, false),
        Err(SubmissionError::EmptySelection)
    );
    assert_eq!(queue.pending_len(), 0);
    Ok(())
}

// --- Mode switches (plan `2026-11-09-client-mode-commands` WP3) --------------------------------

/// Whether `archetype` has a mode ability; roles are found by capability, never by name.
fn has_mode_ability(archetype: &UnitArchetype) -> bool {
    archetype
        .abilities
        .iter()
        .any(|ability| mode_of_ability(archetype, ability).is_some())
}

/// A mobile unit of `ME` that is armed by default and can switch a mode with no research (the
/// Burrow research gates the Swarm burrows, plan `2026-12-08-zerg-burrow` D-6), and that mode's
/// name.
fn moder(
    world: &mut SimWorld,
    slot: i32,
) -> Result<(EntityId, String), Box<dyn std::error::Error>> {
    let research = world.upgrade_catalog.clone();
    let unit = unit_where(world, slot, |a| {
        has_mode_ability(a)
            && is_armed(a)
            && a.default_locomotion.max_speed > SimScalar::ZERO
            && a.abilities.iter().all(|ability| {
                mode_of_ability(a, ability).is_none()
                    || !research.unlocks_ability(&a.slug, &ability.name)
            })
    })?;
    let archetype = world.catalog.get(world.entities[&unit].unit_type_id)?;
    let mode = archetype
        .abilities
        .iter()
        .find_map(|ability| mode_of_ability(archetype, ability))
        .ok_or("a mode ability")?
        .to_owned();
    Ok((unit, mode))
}

/// Steps `world` without commands until no unit channels, at most 200 ticks.
fn settle(world: &mut SimWorld) -> TestResult {
    for _ in 0..200 {
        if world
            .entities
            .values()
            .all(|entity| entity.channeling_remaining_ticks == 0)
        {
            return Ok(());
        }
        let mut input = bundle();
        input.tick = Tick(world.current_tick);
        world.step(&input);
    }
    Err("a channel did not end".into())
}

/// The ability index and recipients of every pending command.
fn pending_casts(queue: &BattleCommandQueue) -> Vec<(u8, Vec<EntityId>, bool)> {
    queue
        .pending_commands()
        .filter_map(|(_, command)| match command.order {
            UnitOrder::CastAbility { ability_index, .. }
            | UnitOrder::SwitchMode { ability_index, .. } => {
                Some((ability_index, command.entities.clone(), command.queue))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_mode_switch_goes_each_way_by_the_settled_mode() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, mode) = moder(&mut world, 0)?;
    let index = mode_ability_index(
        world.catalog.get(world.entities[&tank].unit_type_id)?,
        &mode,
    )
    .ok_or("mode ability")?;
    let selection = [tank];
    assert_eq!(
        queue.submit_mode_switch(
            &world,
            ME,
            &selection,
            &mode,
            (ModeDirection::Leave, None),
            false
        ),
        Err(SubmissionError::EmptySelection),
        "a unit in its default stance cannot leave the mode"
    );
    queue.submit_mode_switch(
        &world,
        ME,
        &selection,
        &mode,
        (ModeDirection::Enter, None),
        true,
    )?;
    assert_eq!(
        pending_casts(&queue),
        [(index, vec![tank], true)],
        "Shift queues"
    );
    run_tick(&mut world, &mut queue)?;
    assert!(world.entities[&tank].channeling_remaining_ticks > 0);
    assert_eq!(
        queue.submit_mode_switch(
            &world,
            ME,
            &selection,
            &mode,
            (ModeDirection::Enter, None),
            false
        ),
        Err(SubmissionError::EmptySelection),
        "a channelling unit is no recipient"
    );
    settle(&mut world)?;
    assert_eq!(
        queue.submit_mode_switch(
            &world,
            ME,
            &selection,
            &mode,
            (ModeDirection::Enter, None),
            false
        ),
        Err(SubmissionError::EmptySelection),
        "a unit in the mode cannot enter it"
    );
    queue.submit_mode_switch(
        &world,
        ME,
        &selection,
        &mode,
        (ModeDirection::Leave, None),
        false,
    )?;
    run_tick(&mut world, &mut queue)?;
    settle(&mut world)?;
    assert_eq!(world.entities[&tank].active_mode, None, "left the mode");
    Ok(())
}

#[test]
fn a_mixed_selection_sends_each_direction_only_to_its_units() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (sieged, mode) = moder(&mut world, 0)?;
    let (fresh, _) = moder(&mut world, 1)?;
    let soldier = soldier(&mut world, 2)?;
    let index = mode_ability_index(
        world.catalog.get(world.entities[&sieged].unit_type_id)?,
        &mode,
    )
    .ok_or("mode ability")?;
    assert!(world.switch_mode(sieged, index, ModeDirection::Enter, None));
    settle(&mut world)?;
    let selection = [sieged, fresh, soldier];
    queue.submit_mode_switch(
        &world,
        ME,
        &selection,
        &mode,
        (ModeDirection::Enter, None),
        false,
    )?;
    queue.submit_mode_switch(
        &world,
        ME,
        &selection,
        &mode,
        (ModeDirection::Leave, None),
        false,
    )?;
    assert_eq!(
        pending_casts(&queue),
        [(index, vec![fresh], false), (index, vec![sieged], false)]
    );
    Ok(())
}

#[test]
fn recipients_are_grouped_by_their_own_ability_index() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, mode) = moder(&mut world, 0)?;
    let tank_arch = world
        .catalog
        .get(world.entities[&tank].unit_type_id)?
        .clone();
    let index = mode_ability_index(&tank_arch, &mode).ok_or("mode ability")?;
    // A second archetype holding the same mode behind another ability, at index `index + 1`.
    let other = soldier(&mut world, 1)?;
    let other_type = world.entities[&other].unit_type_id;
    {
        let other_arch = world.catalog.get_mut(other_type)?;
        let mut before = tank_arch.abilities[usize::from(index)].clone();
        before.target_kind = AbilityTargetKind::InstantSelf;
        before.leave_name = None;
        other_arch.abilities = tank_arch.abilities[..=usize::from(index)].to_vec();
        other_arch.abilities.insert(0, before);
        other_arch.modes.clone_from(&tank_arch.modes);
    }
    let selection = [other, tank];
    queue.submit_mode_switch(
        &world,
        ME,
        &selection,
        &mode,
        (ModeDirection::Enter, None),
        false,
    )?;
    assert_eq!(
        pending_casts(&queue),
        [(index, vec![tank], false), (index + 1, vec![other], false)],
        "one command per index, in ascending order"
    );
    run_tick(&mut world, &mut queue)?;
    for unit in [tank, other] {
        assert!(
            world.entities[&unit].channeling_remaining_ticks > 0,
            "{unit:?}"
        );
    }
    Ok(())
}

#[test]
fn a_locked_mode_ability_has_no_recipient() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, mode) = moder(&mut world, 0)?;
    let arch = world.catalog.get(world.entities[&tank].unit_type_id)?;
    let index = mode_ability_index(arch, &mode).ok_or("mode ability")?;
    let ability = arch.abilities[usize::from(index)].name.clone();
    let faction = world
        .catalog
        .factions()
        .faction(arch.faction)
        .ok_or("faction")?
        .slug
        .clone();
    let researched_at = type_where(&world, |a| is_dome(a) && a.faction == arch.faction)?;
    let researched_at = world.catalog.get(researched_at)?.slug.clone();
    let upgrades = format!(
        r#"(upgrades: [(
            upgrade_id: 1, slug: "learn_mode", name: "learn_mode", display_name: "Learn Mode",
            faction: "{faction}", level: 1, mineral_cost: 0, gas_cost: 0,
            research_ticks: 1, researched_at: "{researched_at}",
            effects: [UnlockAbility(target_slug: "{}", ability_slug: "{ability}")],
        )])"#,
        arch.slug
    );
    world.upgrade_catalog =
        sim_core::UpgradeCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &upgrades)?;
    assert_eq!(
        queue.submit_mode_switch(
            &world,
            ME,
            &[tank],
            &mode,
            (ModeDirection::Enter, None),
            false
        ),
        Err(SubmissionError::EmptySelection)
    );
    world.research_upgrade(ME, "learn_mode")?;
    queue.submit_mode_switch(
        &world,
        ME,
        &[tank],
        &mode,
        (ModeDirection::Enter, None),
        false,
    )?;
    assert_eq!(queue.pending_len(), 1);
    Ok(())
}

#[test]
fn a_unit_that_switched_meanwhile_is_rejected_at_its_tick() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, mode) = moder(&mut world, 0)?;
    let index = mode_ability_index(
        world.catalog.get(world.entities[&tank].unit_type_id)?,
        &mode,
    )
    .ok_or("mode ability")?;
    queue.submit_mode_switch(
        &world,
        ME,
        &[tank],
        &mode,
        (ModeDirection::Enter, None),
        false,
    )?;
    // The unit enters the mode before the tick takes the press.
    assert!(world.switch_mode(tank, index, ModeDirection::Enter, None));
    settle(&mut world)?;
    let (mut input, mut sequences, mut rejected) = (bundle(), Vec::new(), Vec::new());
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(input.commands, []);
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].reason, SubmissionError::Capability(tank));
    world.step(&input);
    assert_eq!(
        world.entities[&tank].active_mode.as_deref(),
        Some(mode.as_str()),
        "not toggled back"
    );
    Ok(())
}

#[test]
fn the_generic_paths_still_refuse_a_mode_switch() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, _) = moder(&mut world, 0)?;
    assert_eq!(
        queue.submit_selection(&world, ME, &[tank], cast_ability(), false),
        Err(SubmissionError::EmptySelection)
    );
    assert_eq!(
        queue.submit(&world, command(tank, ME, cast_ability(), false)),
        Err(SubmissionError::Capability(tank))
    );
    Ok(())
}

/// Playtest 12, F3: a cast that lays a structure the player cannot pay for is refused with what
/// the player lacks, minerals before gas, in the words of a refused training.
#[test]
fn a_cast_that_lays_a_structure_names_the_missing_money() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (kind, index, minerals, gas) = world
        .catalog
        .archetypes()
        .filter(|a| is_dome(a))
        .find_map(|a| {
            let mut abilities = a.abilities.iter().zip(0_u8..);
            abilities.find_map(|(ability, index)| match &ability.effect {
                AbilityEffectSpec::PlaceStructure(spec) => {
                    let laid = world.catalog.get_by_slug(&spec.structure)?;
                    (laid.gas_cost > 0).then_some((
                        a.unit_type_id,
                        index,
                        laid.mineral_cost,
                        laid.gas_cost,
                    ))
                }
                _ => None,
            })
        })
        .ok_or("a structure that lays a priced one")?;
    let caster = world.spawn_structure(kind, ME, 20, 20)?;
    let cast = CastOrder {
        key: CastKey {
            holder: kind,
            ability_index: index,
        },
        target_pos: Some(SimVec2::new(
            SimScalar::from_i32(27),
            SimScalar::from_i32(22),
        )),
        target_entity: None,
        queued: false,
    };
    let slot = ME.slot().ok_or("slot")?;
    let mut refusal = |minerals, gas| {
        world.player_resources[slot].minerals = minerals;
        world.player_resources[slot].gas = gas;
        let error = queue.submit_cast(&world, ME, &[caster], cast).err();
        let mut words = String::new();
        if let Some(error) = &error {
            super::super::status::write_submission_rejection(&mut words, error);
        }
        words
    };
    assert_eq!(
        refusal(minerals - 1, 0),
        format!(
            "Order rejected: not enough minerals (need {minerals}, have {})",
            minerals - 1
        )
    );
    assert_eq!(
        refusal(minerals, gas - 1),
        format!(
            "Order rejected: not enough gas (need {gas}, have {})",
            gas - 1
        )
    );
    assert!(!refusal(minerals, gas).contains("not enough"));
    Ok(())
}

/// A scratch point cast of `zone`, which hits every unit within 1 of the point.
fn install_scratch_cast(
    world: &mut SimWorld,
) -> Result<(UnitTypeId, u8), Box<dyn std::error::Error>> {
    // Appended to the shipped tables, which the shipped casters name.
    let spells = sim_fixtures::spells_with(
        "(statuses: [])",
        "(effects: [(name: \"zone\", node: Search((radius: 1.0, child: Damage((amount: 1.0)))))])",
    )?;
    world.catalog.set_spell_catalog(spells)?;
    let kind = type_where(world, |a| {
        !is_dome(a)
            && a.default_locomotion.max_speed > SimScalar::ZERO
            && a.abilities.len() <= 3
            && !a.capabilities.can_construct()
    })?;
    let archetype = world.catalog.get_mut(kind)?;
    archetype.max_energy = SimScalar::from_i32(200);
    archetype.energy_regen_per_tick = SimScalar::ZERO;
    archetype.abilities.push(AbilitySpec {
        name: "Scratch zone".to_owned(),
        target_kind: AbilityTargetKind::TargetPosition,
        energy_cost: SimScalar::from_i32(50),
        cooldown_ticks: 10,
        cast_range: SimScalar::from_i32(5),
        effect: AbilityEffectSpec::Effect("zone".to_owned()),
        leave_name: None,
        cast_backswing_ticks: 0,
        single_caster: true,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::from_i32(360),
        transient: false,
        channel: None,
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    });
    Ok((kind, u8::try_from(archetype.abilities.len() - 1)?))
}

fn scratch_caster(
    world: &mut SimWorld,
    kind: UnitTypeId,
    slot: i32,
    energy: i32,
) -> Result<EntityId, Box<dyn std::error::Error>> {
    let at = SimVec2::new(SimScalar::from_i32(8 + 3 * slot), SimScalar::from_i32(10));
    let id = world.spawn_unit(kind, ME, at)?;
    world.entities.get_mut(&id).ok_or("spawned")?.energy = SimScalar::from_i32(energy);
    Ok(id)
}

#[test]
fn a_cast_is_sent_to_the_capable_members_and_revalidated_member_by_member() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (kind, index) = install_scratch_cast(&mut world)?;
    let rich = scratch_caster(&mut world, kind, 0, 100)?;
    let other = scratch_caster(&mut world, kind, 1, 100)?;
    let poor = scratch_caster(&mut world, kind, 2, 10)?;
    let bystander = builder(&mut world, 3)?;
    let key = CastKey {
        holder: kind,
        ability_index: index,
    };
    let at = Some(SimVec2::new(
        SimScalar::from_i32(20),
        SimScalar::from_i32(20),
    ));
    let cast = CastOrder {
        key,
        target_pos: at,
        target_entity: None,
        queued: false,
    };
    assert!(any_caster(&world, ME, &[bystander, poor], key));
    assert!(!any_caster(&world, ME, &[bystander], key));
    queue.submit_cast(&world, ME, &[rich, other, poor, bystander], cast)?;
    let sent: Vec<_> = queue.pending_commands().map(|(_, c)| c.clone()).collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].entities,
        [rich, other],
        "the poor caster and the bystander are left out"
    );
    assert_eq!(
        sent[0].order,
        UnitOrder::CastAbility {
            ability_index: index,
            target_pos: at,
            target_entity: None,
        }
    );
    // One caster spends its energy before the tick takes the command: the other still casts.
    world.entities.get_mut(&rich).ok_or("rich")?.energy = SimScalar::ZERO;
    let (mut input, mut sequences, mut rejected) = (bundle(), Vec::new(), Vec::new());
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(rejected, []);
    assert_eq!(input.commands.len(), 1);
    assert_eq!(input.commands[0].entities, [other]);

    assert_eq!(
        queue.submit_cast(&world, ME, &[poor], cast),
        Err(SubmissionError::CastEnergy),
        "a holder that cannot pay now"
    );
    assert_eq!(
        queue.submit_cast(&world, ME, &[bystander], cast),
        Err(SubmissionError::EmptySelection),
        "nobody holds the cast"
    );
    Ok(())
}

/// Plan `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-3: every shipped teleport aimed at a
/// point (Blink, Shadow Stride) is a point cast the card offers, and the simulation would take
/// its order once researched, at any distance.
#[test]
fn a_shipped_teleport_is_a_point_cast_accepted_at_any_distance_once_researched() -> TestResult {
    let (mut world, _) = role_fixture()?;
    let teleports: Vec<(UnitTypeId, u8, String)> = world
        .catalog
        .archetypes()
        .flat_map(|archetype| {
            archetype
                .abilities
                .iter()
                .zip(0_u8..)
                .filter(|(ability, _)| {
                    matches!(ability.effect, AbilityEffectSpec::BlinkTeleport { .. })
                })
                .map(|(ability, index)| (archetype.unit_type_id, index, ability.name.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        teleports.len() >= 2,
        "Blink and Shadow Stride: {teleports:?}"
    );
    for (kind, index, name) in teleports {
        let archetype = world.catalog.get(kind)?;
        let ability = &archetype.abilities[usize::from(index)];
        assert_eq!(cast_of_ability(ability), Some(CastTarget::Point), "{name}");
        let slug = archetype.slug.clone();
        let research = world
            .upgrade_catalog
            .upgrades()
            .find(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, ability_slug }
                        if *target_slug == slug && *ability_slug == name)
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .ok_or("its research")?;
        let at = SimVec2::new(SimScalar::from_i32(20), SimScalar::from_i32(20));
        let unit = world.spawn_unit(kind, ME, at)?;
        let far = Some(SimVec2::new(
            SimScalar::from_i32(60),
            SimScalar::from_i32(20),
        ));
        assert!(
            !world.would_accept_cast_order(unit, index, far, None),
            "{name}: locked"
        );
        if !world.player_upgrades[ME.slot().ok_or("slot")?]
            .completed_upgrade_slugs
            .contains(&research)
        {
            world.research_upgrade(ME, &research)?;
        }
        assert!(
            world.would_accept_cast_order(unit, index, far, None),
            "{name}: 40 away"
        );
    }
    Ok(())
}

/// Plan `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5: an `InstantSelf` effect tree is
/// an instant cast; it is sent without a target, and the tick runs it on each caster.
#[test]
fn an_instant_cast_is_sent_without_a_target_and_runs_on_each_caster() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let spells = sim_fixtures::spells_with(
        "(statuses: [(name: \"scratch_haste\", duration_ticks: 5.0, move_speed_factor: 2.0)])",
        "(effects: [(name: \"scratch_haste\", node: ApplyStatus((status: \"scratch_haste\")))])",
    )?;
    world.catalog.set_spell_catalog(spells)?;
    let kind = type_where(&world, |a| {
        !is_dome(a)
            && a.default_locomotion.max_speed > SimScalar::ZERO
            && a.abilities.len() <= 3
            && !a.capabilities.can_construct()
    })?;
    let archetype = world.catalog.get_mut(kind)?;
    archetype.abilities.push(AbilitySpec {
        name: "Scratch haste".to_owned(),
        target_kind: AbilityTargetKind::InstantSelf,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 10,
        cast_range: SimScalar::ZERO,
        effect: AbilityEffectSpec::Effect("scratch_haste".to_owned()),
        leave_name: None,
        cast_backswing_ticks: 0,
        single_caster: false,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::ZERO,
        transient: false,
        channel: None,
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    });
    let index = u8::try_from(archetype.abilities.len() - 1)?;
    assert_eq!(
        cast_of_ability(&archetype.abilities[usize::from(index)]),
        Some(CastTarget::Instant)
    );
    let a = scratch_caster(&mut world, kind, 0, 0)?;
    let b = scratch_caster(&mut world, kind, 1, 0)?;
    let key = CastKey {
        holder: kind,
        ability_index: index,
    };
    let cast = CastOrder {
        key,
        target_pos: None,
        target_entity: None,
        queued: false,
    };
    queue.submit_cast(&world, ME, &[a, b], cast)?;
    let sent: Vec<_> = queue.pending_commands().map(|(_, c)| c.clone()).collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].entities, [a, b], "every caster, not one");
    assert_eq!(
        sent[0].order,
        UnitOrder::CastAbility {
            ability_index: index,
            target_pos: None,
            target_entity: None,
        }
    );
    let (mut input, mut sequences, mut rejected) = (bundle(), Vec::new(), Vec::new());
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    world.step(&input);
    for unit in [a, b] {
        assert_eq!(
            world.entities[&unit].status_modifiers().move_speed_factor,
            SimScalar::from_i32(2),
            "the tick ran the tree on each caster"
        );
    }
    Ok(())
}

#[test]
fn a_unit_leaving_its_anchoring_mode_may_be_told_to_move() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, mode) = moder(&mut world, 0)?;
    let index = mode_ability_index(
        world.catalog.get(world.entities[&tank].unit_type_id)?,
        &mode,
    )
    .ok_or("mode ability")?;
    let target = SimVec2::new(SimScalar::from_i32(30), SimScalar::from_i32(30));
    let walk = UnitOrder::Move { target };
    assert!(world.switch_mode(tank, index, ModeDirection::Enter, None));
    assert_eq!(
        queue.submit_selection(&world, ME, &[tank], walk.clone(), false),
        Err(SubmissionError::EmptySelection),
        "entering an anchoring mode: no move"
    );
    settle(&mut world)?;
    assert_eq!(
        queue.submit_selection(&world, ME, &[tank], walk.clone(), false),
        Err(SubmissionError::EmptySelection),
        "anchored: no move"
    );
    assert!(world.switch_mode(tank, index, ModeDirection::Leave, None));
    assert!(
        world.entities[&tank].is_immobile,
        "anchored while it leaves"
    );
    queue.submit_selection(&world, ME, &[tank], walk, false)?;
    run_tick(&mut world, &mut queue)?;
    settle(&mut world)?;
    for _ in 0..25 {
        let mut input = bundle();
        input.tick = Tick(world.current_tick);
        world.step(&input);
    }
    assert!(
        world.entities[&tank].velocity != SimVec2::ZERO
            || world.entities[&tank].order_queue.is_empty(),
        "it walks once the channel ends"
    );
    Ok(())
}

// --- Stop and Hold by stance (plan `2026-11-23-anchored-commands` D-3, D-4, P-1) --------------

/// A unit of `ME` at `slot` whose archetype anchors in an armed mode that accepts Stop and accepts
/// Hold Position exactly when `hold`, and the index of the ability that switches it; found by the
/// mode's data, never by name.
fn anchoring(
    world: &mut SimWorld,
    slot: i32,
    hold: bool,
) -> Result<(EntityId, u8), Box<dyn std::error::Error>> {
    let anchors = |archetype: &UnitArchetype, mode: &str| {
        archetype.get_mode(mode).is_some_and(|mode| {
            mode.is_immobile
                && mode.orders.stop
                && mode.orders.hold_position == hold
                && archetype.stance_armed(Some(mode))
        })
    };
    let unit = unit_where(world, slot, |a| {
        a.abilities
            .iter()
            .filter_map(|ability| mode_of_ability(a, ability))
            .any(|mode| anchors(a, mode))
    })?;
    let archetype = world.catalog.get(world.entities[&unit].unit_type_id)?;
    let mode = archetype
        .abilities
        .iter()
        .filter_map(|ability| mode_of_ability(archetype, ability))
        .find(|mode| anchors(archetype, mode))
        .ok_or("an anchoring mode")?;
    let index = mode_ability_index(archetype, mode).ok_or("its switch")?;
    Ok((unit, index))
}

/// Whether the card derived for `selection` shows Stop and whether it shows Hold.
fn card_fixed(world: &SimWorld, selection: &[EntityId]) -> (bool, bool) {
    use crate::battle_hud::card::{derive_card, CommandCard};
    use crate::battle_hud::catalog::CommandCatalog;
    use crate::battle_hud::model::{HudModel, SelectedFact};
    let mut model = HudModel::default();
    model.catalog = CommandCatalog::build(&world.catalog, &world.upgrade_catalog, |_| None);
    model.orders_open = true;
    world.write_player_view(ME, &mut model.view);
    let facts: Vec<_> = selection
        .iter()
        .map(|id| SelectedFact {
            id: *id,
            unit_type: world.entities[id].unit_type_id,
            foundation: !world.entities[id].is_completed,
            build_progress: 0.0,
            paused: false,
            stance_cannot_move: crate::battle_hud::model::stance_anchored(world, *id),
        })
        .collect();
    let mut card = CommandCard::default();
    derive_card(&model, &facts, &mut card);
    (card.fixed[0].is_some(), card.fixed[1].is_some())
}

/// A world and its stance-set members, each with its role.
type StanceSet = (SimWorld, Vec<(&'static str, EntityId)>);

/// The members of the stance set: a worker, an unarmed and an armed completed structure, a
/// foundation, and both anchoring units in each of their four stances (default, entering,
/// anchored, leaving), each with its role. The world is built the same way every time, so a
/// rebuilt world holds the same members under the same IDs.
fn stance_members() -> Result<StanceSet, Box<dyn std::error::Error>> {
    let (mut world, mut queue) = role_fixture()?;
    let (worker, foundation) = lay_foundation(&mut world, &mut queue)?;
    let structure_type = buildable(&world, worker)?;
    let structure = world.spawn_structure(structure_type, ME, 40, 40)?;
    assert!(world.entities[&structure].is_completed);
    assert!(!is_armed(world.catalog.get(structure_type)?));
    let armed_type = type_where(&world, |a| is_dome(a) && is_armed(a))?;
    let armed = world.spawn_structure(armed_type, ME, 50, 50)?;
    assert!(world.entities[&armed].is_completed);

    let mut members = vec![
        ("worker", worker),
        ("unarmed structure", structure),
        ("armed structure", armed),
    ];
    members.push(("foundation", foundation));
    let mut slot = 1;
    let mut spawn = |world: &mut SimWorld, hold: bool| {
        slot += 1;
        anchoring(world, slot, hold)
    };
    // Anchored and leaving: switched and settled first.
    let mut settled = Vec::new();
    for hold in [false, true] {
        for _ in 0..2 {
            let (unit, index) = spawn(&mut world, hold)?;
            assert!(world.switch_mode(unit, index, ModeDirection::Enter, None));
            settled.push((unit, index));
        }
    }
    settle(&mut world)?;
    for (count, (unit, index)) in settled.into_iter().enumerate() {
        if count % 2 == 1 {
            assert!(world.switch_mode(unit, index, ModeDirection::Leave, None));
            members.push(("leaving", unit));
        } else {
            members.push(("anchored", unit));
        }
    }
    for hold in [false, true] {
        let (entering, index) = spawn(&mut world, hold)?;
        assert!(world.switch_mode(entering, index, ModeDirection::Enter, None));
        members.push(("entering", entering));
        let (fresh, _) = spawn(&mut world, hold)?;
        members.push(("default", fresh));
    }
    assert_eq!(members.len(), 12);
    Ok((world, members))
}

/// Every selection of the stance set: each member alone and every pair.
fn stance_selections(members: &[(&'static str, EntityId)]) -> Vec<Vec<(&'static str, EntityId)>> {
    let mut selections: Vec<Vec<(&str, EntityId)>> = members.iter().map(|m| vec![*m]).collect();
    for (first, a) in members.iter().enumerate() {
        for b in &members[first + 1..] {
            selections.push(vec![*a, *b]);
        }
    }
    selections
}

/// P-1 (plan `2026-11-23-anchored-commands`), extended by plan
/// `2026-11-23-stance-checked-orders` P-3 with an armed and an unarmed structure: over the
/// stance set, alone and in every pair, the card shows Stop exactly when a Stop would reach a
/// member, and Hold exactly when a Hold would.
#[test]
fn the_card_shows_stop_and_hold_exactly_when_admission_takes_them() -> TestResult {
    let (world, members) = stance_members()?;
    let mut stop_without_hold = 0;
    for selection in &stance_selections(&members) {
        let ids: Vec<_> = selection.iter().map(|(_, id)| *id).collect();
        let admitted = (
            any_recipient(&world, ME, &ids, &UnitOrder::Stop),
            any_recipient(&world, ME, &ids, &UnitOrder::HoldPosition),
        );
        assert_eq!(card_fixed(&world, &ids), admitted, "{selection:?}");
        if admitted == (true, false) {
            stop_without_hold += 1;
        }
    }
    assert!(stop_without_hold > 0, "a stance takes Stop without Hold");
    Ok(())
}

/// Plan `2026-11-23-stance-checked-orders` P-3, the simulation half (B-172): the simulation
/// gives a Stop or Hold Position to a member of the stance set exactly when admission would,
/// so over every selection of the set it delivers the order to some member exactly when the
/// card shows it. Each member is commanded in a rebuilt world (the simulation admits unit by
/// unit, `ToSelection`), and a member took the order when it ends the tick unlike the same
/// member of a world that received no command. Every member has a Hold Position in front, which
/// never ends, so that the order still waits behind it after the tick: a Stop that comes to the
/// front ends at once and leaves no trace.
#[test]
fn the_simulation_delivers_stop_and_hold_exactly_when_the_card_shows_them() -> TestResult {
    let holding = || -> Result<_, Box<dyn std::error::Error>> {
        let (mut world, members) = stance_members()?;
        for (_, member) in &members {
            let member = world.entities.get_mut(member).ok_or("a member")?;
            member.order_queue.push_front(UnitOrder::HoldPosition);
        }
        Ok((world, members))
    };
    let (mut untouched, members) = holding()?;
    let mut input = bundle();
    input.tick = Tick(untouched.current_tick);
    untouched.step(&input);
    let mut delivered = std::collections::BTreeMap::new();
    for order in [UnitOrder::Stop, UnitOrder::HoldPosition] {
        for &(role, member) in &members {
            let (mut world, rebuilt) = holding()?;
            assert_eq!(rebuilt, members, "the set is rebuilt identically");
            let admitted = any_recipient(&world, ME, &[member], &order);
            let mut input = bundle();
            input.tick = Tick(world.current_tick);
            input.commands = vec![command(member, ME, order.clone(), true)];
            world.step(&input);
            let took = world.entities[&member] != untouched.entities[&member];
            assert_eq!(took, admitted, "{role} {order:?}");
            delivered.insert((member, order == UnitOrder::Stop), took);
        }
    }
    let (world, _) = stance_members()?;
    for selection in &stance_selections(&members) {
        let ids: Vec<_> = selection.iter().map(|(_, id)| *id).collect();
        let reaches = |stop: bool| ids.iter().any(|id| delivered[&(*id, stop)]);
        assert_eq!(
            card_fixed(&world, &ids),
            (reaches(true), reaches(false)),
            "{selection:?}"
        );
    }
    Ok(())
}

#[test]
fn an_anchored_unit_takes_the_plain_orders_of_its_stance() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, tank_switch) = anchoring(&mut world, 0, false)?;
    let (lurker, lurker_switch) = anchoring(&mut world, 1, true)?;
    assert!(world.switch_mode(tank, tank_switch, ModeDirection::Enter, None));
    assert!(world.switch_mode(lurker, lurker_switch, ModeDirection::Enter, None));
    settle(&mut world)?;
    assert!(world.entities[&tank].is_immobile && world.entities[&lurker].is_immobile);

    queue.submit_selection(&world, ME, &[tank], UnitOrder::Stop, false)?;
    assert_eq!(
        queue.submit_selection(&world, ME, &[tank], UnitOrder::HoldPosition, false),
        Err(SubmissionError::EmptySelection),
        "no Hold Position in a stance without it"
    );
    assert_eq!(
        queue.submit(&world, command(tank, ME, UnitOrder::HoldPosition, false)),
        Err(SubmissionError::Capability(tank))
    );
    queue.submit_selection(&world, ME, &[lurker], UnitOrder::Stop, false)?;
    queue.submit_selection(&world, ME, &[lurker], UnitOrder::HoldPosition, false)?;
    let sent: Vec<_> = queue
        .pending_commands()
        .map(|(_, command)| (command.entities.clone(), command.order.clone()))
        .collect();
    assert_eq!(
        sent,
        [
            (vec![tank], UnitOrder::Stop),
            (vec![lurker], UnitOrder::Stop),
            (vec![lurker], UnitOrder::HoldPosition),
        ]
    );
    run_tick(&mut world, &mut queue)?;
    assert!(world.entities[&tank].order_queue.is_empty());
    assert_eq!(
        world.entities[&lurker].order_queue.front(),
        Some(&UnitOrder::HoldPosition)
    );
    Ok(())
}

#[test]
fn a_mixed_hold_goes_only_to_the_members_whose_stance_takes_it() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, index) = anchoring(&mut world, 0, false)?;
    let marine = unit_where(&mut world, 1, |a| {
        is_armed(a) && a.modes.is_empty() && a.capabilities.harvester.is_none()
    })?;
    assert!(world.switch_mode(tank, index, ModeDirection::Enter, None));
    settle(&mut world)?;
    assert_only_capable_receives(&world, &mut queue, marine, tank, &UnitOrder::HoldPosition)?;
    queue.submit_selection(&world, ME, &[tank, marine], UnitOrder::Stop, false)?;
    let (_, sent) = queue.pending_commands().last().ok_or("nothing queued")?;
    assert_eq!(sent.entities, [tank, marine]);
    Ok(())
}

#[test]
fn a_unit_that_settles_into_a_stance_without_hold_is_dropped_at_its_tick() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (tank, index) = anchoring(&mut world, 0, false)?;
    queue.submit_selection(&world, ME, &[tank], UnitOrder::HoldPosition, false)?;
    // The unit starts its switch before the tick takes the press.
    assert!(world.switch_mode(tank, index, ModeDirection::Enter, None));
    let (mut input, mut sequences, mut rejected) = (bundle(), Vec::new(), Vec::new());
    queue.prepare_tick(&world, &mut input, &mut sequences, &mut rejected)?;
    assert_eq!(input.commands, []);
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].reason, SubmissionError::Capability(tank));
    Ok(())
}

// --- Attack by stance (plan `2026-11-23-stance-checked-orders` D-4, B-173) -------------------

/// Spawns a ground and an air enemy unit of `THEM` beside `ME`'s units, where `ME` sees them.
fn enemies(world: &mut SimWorld) -> Result<[EntityId; 2], Box<dyn std::error::Error>> {
    let mut spawned = [EntityId(0); 2];
    for (slot, mover) in [MoverType::Ground, MoverType::Air].into_iter().enumerate() {
        let unit_type = type_where(world, |a| {
            !is_dome(a) && a.default_locomotion.mover_type == mover
        })?;
        let x = SimScalar::from_i32(14 + 3 * i32::try_from(slot)?);
        spawned[slot] =
            world.spawn_unit(unit_type, THEM, SimVec2::new(x, SimScalar::from_i32(14)))?;
    }
    let mut input = bundle();
    input.tick = Tick(world.current_tick);
    world.step(&input);
    Ok(spawned)
}

/// The A-slot label the card derived for `selection` shows (Attack or Scan Move), if any.
fn card_a_slot(world: &SimWorld, selection: &[EntityId]) -> Option<ASlot> {
    use crate::battle_hud::card::{derive_card, CardLabel, CommandCard};
    use crate::battle_hud::catalog::CommandCatalog;
    use crate::battle_hud::model::{HudModel, SelectedFact};
    let mut model = HudModel::default();
    model.catalog = CommandCatalog::build(&world.catalog, &world.upgrade_catalog, |_| None);
    model.orders_open = true;
    world.write_player_view(ME, &mut model.view);
    let facts: Vec<_> = selection
        .iter()
        .map(|id| SelectedFact {
            id: *id,
            unit_type: world.entities[id].unit_type_id,
            foundation: !world.entities[id].is_completed,
            build_progress: 0.0,
            paused: false,
            stance_cannot_move: crate::battle_hud::model::stance_anchored(world, *id),
        })
        .collect();
    let mut card = CommandCard::default();
    derive_card(&model, &facts, &mut card);
    card.slots
        .iter()
        .flatten()
        .find_map(|slot| match slot.label {
            CardLabel::Attack => Some(ASlot::Attack),
            CardLabel::ScanMove => Some(ASlot::ScanMove),
            _ => None,
        })
}

/// The two labels of the A slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ASlot {
    Attack,
    ScanMove,
}

/// The stance set of [`stance_members`] extended (plan `2026-11-24-attack-orders` P-6) with one
/// unit of every unarmed mobile archetype, the unburrowed Lurker analogue among them; the
/// unburrowing one is the set's "leaving" member that keeps Hold Position. Built the same way
/// every time.
fn attack_members() -> Result<StanceSet, Box<dyn std::error::Error>> {
    let (mut world, mut members) = stance_members()?;
    let kinds: Vec<_> = world
        .catalog
        .archetypes()
        .filter(|a| !is_dome(a) && !a.is_immobile_by_default() && !a.stance_armed(None))
        .map(|a| a.unit_type_id)
        .collect();
    for (index, kind) in kinds.into_iter().enumerate() {
        let x = SimScalar::from_i32(8 + 3 * i32::try_from(index)?);
        let unit = world.spawn_unit(kind, ME, SimVec2::new(x, SimScalar::from_i32(30)))?;
        members.push(("unarmed walker", unit));
    }
    Ok((world, members))
}

/// A point every mobile member can walk to.
fn reachable_point() -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(30), SimScalar::from_i32(40))
}

/// P-6 (plan `2026-11-24-attack-orders` D-4, B-174, B-186): over the extended stance set, alone
/// and in every pair, the card shows the A slot exactly when an attack-move on a reachable point
/// would reach a member or a member has Attack ([`any_attacker`]); its label is Attack exactly
/// when a member has Attack, and Scan Move otherwise. An attack on an enemy that reaches a
/// member is always under an Attack label.
#[test]
fn the_card_shows_the_a_slot_exactly_when_admission_takes_an_a_command() -> TestResult {
    let (mut world, members) = attack_members()?;
    let targets = enemies(&mut world)?;
    let walk = UnitOrder::AttackMove {
        target: reachable_point(),
    };
    let (mut attack, mut scan, mut hidden) = (0, 0, 0);
    for selection in &stance_selections(&members) {
        let ids: Vec<_> = selection.iter().map(|(_, id)| *id).collect();
        let attacker = any_attacker(&world, ME, &ids);
        let walker = any_recipient(&world, ME, &ids, &walk);
        let shown = card_a_slot(&world, &ids);
        assert_eq!(shown.is_some(), attacker || walker, "{selection:?}");
        assert_eq!(shown == Some(ASlot::Attack), attacker, "{selection:?}");
        if targets
            .iter()
            .any(|target| any_recipient(&world, ME, &ids, &UnitOrder::attack(*target)))
        {
            assert_eq!(shown, Some(ASlot::Attack), "{selection:?}");
        }
        match shown {
            Some(ASlot::Attack) => attack += 1,
            Some(ASlot::ScanMove) => scan += 1,
            None => hidden += 1,
        }
    }
    assert!(
        attack > 0 && scan > 0 && hidden > 0,
        "{attack} Attack, {scan} Scan Move, {hidden} none"
    );
    Ok(())
}

/// P-6, the attack on a unit (plan `2026-11-24-attack-orders` D-2, D-3): for every member of the
/// extended stance set and an enemy ground unit, an enemy air unit and an own ground unit as the
/// target, client admission of the member equals the simulation's delivery of the same command
/// in a rebuilt world (its command phase, `SimWorld::process_commands`).
#[test]
fn client_admission_of_an_attack_on_a_unit_equals_the_simulations_delivery() -> TestResult {
    let build = || -> Result<(StanceSet, [EntityId; 3]), Box<dyn std::error::Error>> {
        let (mut world, members) = attack_members()?;
        let [ground, air] = enemies(&mut world)?;
        let own_type = type_where(&world, |a| {
            !is_dome(a)
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })?;
        let own = world.spawn_unit(
            own_type,
            ME,
            SimVec2::new(SimScalar::from_i32(20), SimScalar::from_i32(20)),
        )?;
        Ok(((world, members), [ground, air, own]))
    };
    let ((_, members), targets) = build()?;
    let (mut taken, mut refused) = (0, 0);
    for (member_index, &(role, member)) in members.iter().enumerate() {
        for (target_index, target) in targets.into_iter().enumerate() {
            let ((mut world, rebuilt), again) = build()?;
            assert_eq!(
                rebuilt[member_index],
                (role, member),
                "the set is rebuilt identically"
            );
            assert_eq!(again[target_index], target);
            let order = UnitOrder::attack(target);
            let admitted = any_recipient(&world, ME, &[member], &order);
            let mut input = bundle();
            input.tick = Tick(world.current_tick);
            input.commands = vec![command(member, ME, order.clone(), true)];
            // The command phase alone: an anchored member out of reach would drop the attack
            // later in the same tick, which is combat's rule, not admission's.
            world.process_commands(&input);
            let took = world.entities[&member].order_queue.contains(&order);
            assert_eq!(took, admitted, "{role} {member:?} on target {target_index}");
            if took {
                taken += 1;
            } else {
                refused += 1;
            }
        }
    }
    assert!(taken > 0 && refused > 0, "{taken} taken, {refused} refused");
    Ok(())
}

/// D-5: an A-click on a unit sends `AttackTarget` to the members that can attack it and a Scan
/// Move on the unit (`Follow`, `AcquireMove`) to every other member with an A command, never to
/// the target itself: the Medivac-class members (plan `2026-11-26-follow-order` D-10, B-187) and,
/// by the owner's answer to Q0119 (b), the members with Attack that cannot attack it. A structure,
/// which cannot be followed, is attack-moved to instead (the point under it). With no member of
/// any kind the click is refused and nothing is queued.
#[test]
fn an_attack_on_a_unit_splits_the_selection_into_attackers_and_walkers() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let marine = soldier(&mut world, 0)?;
    let partner = soldier(&mut world, 1)?;
    let medivac = unit_where(&mut world, 2, |a| {
        !a.is_immobile_by_default() && a.stance_orders(None).attack == AttackCommand::ScanMove
    })?;
    let lurker = unit_where(&mut world, 3, |a| {
        !is_armed(a) && a.stance_orders(None).attack == AttackCommand::Attack
    })?;
    let structure_type = type_where(&world, |a| is_dome(a) && !is_armed(a))?;
    let structure = world.spawn_structure(structure_type, ME, 40, 40)?;
    let [ground, air] = enemies(&mut world)?;
    let point = reachable_point();
    let walk = UnitOrder::AttackMove { target: point };
    let follow = |target| UnitOrder::Follow {
        target,
        kind: FollowKind::AcquireMove,
    };
    let sent = |queue: &BattleCommandQueue| -> Vec<(Vec<EntityId>, UnitOrder)> {
        queue
            .pending_commands()
            .map(|(_, command)| (command.entities.clone(), command.order.clone()))
            .collect()
    };
    let selection = [marine, medivac, lurker, structure];
    queue.submit_attack_on_unit(&world, ME, &selection, ground, point, false)?;
    assert_eq!(
        sent(&queue),
        [
            (vec![marine], UnitOrder::attack(ground)),
            (vec![medivac, lurker], follow(ground)),
        ],
        "an enemy ground unit"
    );
    let marine_reaches_air = world
        .catalog
        .get(world.entities[&marine].unit_type_id)?
        .weapon_against(MoverType::Air, None)
        .is_some();
    let mut queue = BattleCommandQueue::default();
    queue.activate(SessionGeneration::FIRST)?;
    queue.submit_attack_on_unit(&world, ME, &selection, air, point, false)?;
    let expected = if marine_reaches_air {
        vec![
            (vec![marine], UnitOrder::attack(air)),
            (vec![medivac, lurker], follow(air)),
        ]
    } else {
        // Q0119 (b): a member with Attack that cannot attack the target follows it too.
        vec![(vec![marine, medivac, lurker], follow(air))]
    };
    assert_eq!(sent(&queue), expected, "an enemy air unit");

    let mut queue = BattleCommandQueue::default();
    queue.activate(SessionGeneration::FIRST)?;
    queue.submit_attack_on_unit(
        &world,
        ME,
        &[marine, medivac, partner],
        partner,
        point,
        true,
    )?;
    assert_eq!(
        sent(&queue),
        [
            (vec![marine], UnitOrder::attack(partner)),
            (vec![medivac], follow(partner)),
        ],
        "an own unit (Q0104's default); the clicked unit gets no order"
    );
    assert!(queue.pending_commands().all(|(_, command)| command.queue));

    // A structure cannot be followed: the members that cannot attack it attack-move to the point.
    let mut queue = BattleCommandQueue::default();
    queue.activate(SessionGeneration::FIRST)?;
    queue.submit_attack_on_unit(&world, ME, &[medivac, lurker], structure, point, false)?;
    assert_eq!(
        sent(&queue),
        [(vec![medivac, lurker], walk.clone())],
        "a structure target"
    );

    let mut queue = BattleCommandQueue::default();
    queue.activate(SessionGeneration::FIRST)?;
    assert_eq!(
        queue.submit_attack_on_unit(&world, ME, &[structure, partner], partner, point, false),
        Err(SubmissionError::EmptySelection)
    );
    assert_eq!(queue.pending_len(), 0);
    Ok(())
}

#[test]
fn an_anchored_unit_or_armed_structure_takes_an_attack_on_a_unit_and_no_attack_move() -> TestResult
{
    let (mut world, mut queue) = role_fixture()?;
    let (tank, tank_switch) = anchoring(&mut world, 0, false)?;
    let (lurker, lurker_switch) = anchoring(&mut world, 1, true)?;
    let (burrowing, _) = anchoring(&mut world, 2, true)?;
    let structure_type = type_where(&world, |a| is_dome(a) && is_armed(a))?;
    let structure = world.spawn_structure(structure_type, ME, 40, 40)?;
    let marine = unit_where(&mut world, 4, |a| {
        is_armed(a) && a.modes.is_empty() && a.capabilities.harvester.is_none()
    })?;
    assert!(world.switch_mode(tank, tank_switch, ModeDirection::Enter, None));
    assert!(world.switch_mode(lurker, lurker_switch, ModeDirection::Enter, None));
    settle(&mut world)?;
    assert!(world.switch_mode(burrowing, lurker_switch, ModeDirection::Enter, None));
    assert!(world.entities[&burrowing].channeling_remaining_ticks > 0);
    let [ground, _] = enemies(&mut world)?;
    let attack = UnitOrder::attack(ground);
    for unit in [tank, lurker, burrowing] {
        assert!(any_recipient(&world, ME, &[unit], &attack), "{unit:?}");
    }
    let structure_reaches = world
        .catalog
        .get(structure_type)?
        .weapon_against(MoverType::Ground, None)
        .is_some();
    assert_eq!(
        any_recipient(&world, ME, &[structure], &attack),
        structure_reaches
    );
    let walk = UnitOrder::AttackMove {
        target: SimVec2::new(SimScalar::from_i32(30), SimScalar::from_i32(30)),
    };
    for unit in [tank, lurker, burrowing, structure] {
        assert!(!any_recipient(&world, ME, &[unit], &walk), "{unit:?}");
    }
    assert_eq!(
        queue.submit_selection(&world, ME, &[tank, lurker, structure], walk.clone(), false),
        Err(SubmissionError::EmptySelection)
    );
    queue.submit_selection(&world, ME, &[tank, marine], walk.clone(), false)?;
    let (_, sent) = queue.pending_commands().last().ok_or("nothing queued")?;
    assert_eq!(
        sent.entities,
        [marine],
        "the attack-move names the walker only"
    );
    Ok(())
}

/// B-298: a unit that takes only morph orders (the larva) is refused every other order at
/// submission, with the sentence the feed shows, and is left out of a selection that also holds
/// a unit that takes it; its morph is sent and runs on the tick.
#[test]
fn a_larva_takes_only_its_morphs() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let spawner_type = type_where(&world, |a| a.capabilities.larva.is_some())?;
    let spawner = world.spawn_structure(spawner_type, ME, 28, 38)?;
    let larva = world.spawn_larva(spawner)?.ok_or("no place for a larva")?;
    let soldier = soldier(&mut world, 0)?;
    let larva_type = world
        .entities
        .get(&larva)
        .ok_or("larva absent")?
        .unit_type_id;
    let archetype = world.catalog.get(larva_type)?;
    assert!(archetype.capabilities.morph_orders_only);
    let morph = archetype
        .capabilities
        .morphs
        .first()
        .ok_or("the larva morphs")?;
    let (into, via) = (
        world
            .catalog
            .get_by_slug(&morph.into)
            .ok_or("the product")?
            .unit_type_id,
        morph.via.clone().ok_or("the larva morphs through an egg")?,
    );
    let target = SimVec2::new(SimScalar::from_i32(20), SimScalar::from_i32(20));
    for order in [
        UnitOrder::Move { target },
        UnitOrder::Stop,
        UnitOrder::HoldPosition,
        UnitOrder::AttackMove { target },
        UnitOrder::Follow {
            target: soldier,
            kind: FollowKind::Move,
        },
    ] {
        let refusal = queue.submit(&world, command(larva, ME, order.clone(), false));
        assert_eq!(
            refusal,
            Err(SubmissionError::Capability(larva)),
            "{order:?}"
        );
        let mut text = String::new();
        crate::battle_pipeline::status::write_submission_rejection(
            &mut text,
            &SubmissionError::Capability(larva),
        );
        assert_eq!(
            text,
            "Order rejected: a selected unit cannot perform this order"
        );
        assert_eq!(
            queue.submit_selection(&world, ME, &[larva], order.clone(), false),
            Err(SubmissionError::EmptySelection),
            "{order:?}"
        );
        assert!(!any_recipient(&world, ME, &[larva], &order), "{order:?}");
    }
    assert_only_capable_receives(
        &world,
        &mut queue,
        soldier,
        larva,
        &UnitOrder::Move { target },
    )?;
    let mut queue = BattleCommandQueue::default();
    queue.activate(SessionGeneration::FIRST)?;
    queue.submit(&world, command(larva, ME, UnitOrder::Morph { into }, false))?;
    run_tick(&mut world, &mut queue)?;
    let egg = world
        .catalog
        .get_by_slug(&via)
        .ok_or("the egg")?
        .unit_type_id;
    assert_eq!(
        world
            .entities
            .get(&larva)
            .ok_or("larva absent")?
            .unit_type_id,
        egg
    );
    Ok(())
}

/// C-2 and C-3 of plan `2026-12-08-liberator-defender-viking-landing`: a zone switch carries its
/// direction and its point to every selected holder (none is a single caster), a switch into a
/// zoned mode without a point is sent to nobody, and Shift queues it.
#[test]
fn a_zone_switch_sends_its_point_to_every_holder() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let zoned = world
        .catalog
        .archetypes()
        .find(|a| a.modes.iter().any(|mode| mode.zone.is_some()))
        .map(|a| {
            (
                a.unit_type_id,
                a.modes
                    .iter()
                    .find(|m| m.zone.is_some())
                    .map(|m| m.mode_name.clone()),
            )
        })
        .ok_or("a zoned archetype")?;
    let (kind, mode) = (zoned.0, zoned.1.ok_or("its mode")?);
    let group: Vec<EntityId> = (0..3)
        .map(|i| world.spawn_unit(kind, ME, SimVec2::from_i32(6, 6 + 2 * i)))
        .collect::<Result<_, _>>()?;
    let point = SimVec2::from_i32(30, 30);
    assert_eq!(
        queue.submit_mode_switch(
            &world,
            ME,
            &group,
            &mode,
            (ModeDirection::Enter, None),
            false
        ),
        Err(SubmissionError::EmptySelection),
        "no point, no switch"
    );
    queue.submit_mode_switch(
        &world,
        ME,
        &group,
        &mode,
        (ModeDirection::Enter, Some(point)),
        true,
    )?;
    let sent: Vec<_> = queue
        .pending_commands()
        .map(|(_, command)| command.clone())
        .collect();
    let [command] = sent.as_slice() else {
        return Err("one command".into());
    };
    assert_eq!(command.entities, group, "every selected holder");
    assert!(command.queue, "Shift queues");
    assert!(matches!(
        command.order,
        UnitOrder::SwitchMode {
            direction: ModeDirection::Enter,
            target: Some(at),
            ..
        } if at == point
    ));
    Ok(())
}

// --- Burrowed stances (plan `2026-12-08-zerg-burrow` §10 C-1, C-5; Amendment 2's WP4 note) ---

/// Whether `archetype`'s mode `mode` is a burrowed stance that may move, at an authored speed of
/// zero, so only research lets it (rule M, D-5: 5.0.14's burrowed Roach before Tunneling Claws).
fn moves_by_research(archetype: &UnitArchetype, mode: &str) -> bool {
    archetype.get_mode(mode).is_some_and(|mode| {
        mode.burrowed
            && !mode.is_immobile
            && mode
                .locomotion
                .is_some_and(|locomotion| locomotion.max_speed == SimScalar::ZERO)
    })
}

/// A unit of `ME` whose burrowed stance moves only by research, and its burrow switch's index.
fn research_mover(
    world: &mut SimWorld,
    slot: i32,
) -> Result<(EntityId, u8), Box<dyn std::error::Error>> {
    let unit = unit_where(world, slot, |a| {
        a.abilities
            .iter()
            .filter_map(|ability| mode_of_ability(a, ability))
            .any(|mode| moves_by_research(a, mode))
    })?;
    let archetype = world.catalog.get(world.entities[&unit].unit_type_id)?;
    let mode = archetype
        .abilities
        .iter()
        .filter_map(|ability| mode_of_ability(archetype, ability))
        .find(|mode| moves_by_research(archetype, mode))
        .ok_or("a burrowed stance that moves by research")?;
    let index = mode_ability_index(archetype, mode).ok_or("its switch")?;
    Ok((unit, index))
}

/// Researches for `ME` every upgrade with an effect `wanted` accepts for `unit`'s archetype slug.
fn research_where(
    world: &mut SimWorld,
    unit: EntityId,
    wanted: impl Fn(&sim_types::UpgradeEffect, &str) -> bool,
) -> TestResult {
    let slug = world
        .catalog
        .get(world.entities[&unit].unit_type_id)?
        .slug
        .clone();
    let upgrades: Vec<String> = world
        .upgrade_catalog
        .upgrades()
        .filter(|upgrade| upgrade.effects.iter().any(|effect| wanted(effect, &slug)))
        .map(|upgrade| upgrade.slug.clone())
        .collect();
    if upgrades.is_empty() {
        return Err("no such research".into());
    }
    for upgrade in upgrades {
        world.research_upgrade(ME, &upgrade)?;
    }
    Ok(())
}

fn unlocks_for(effect: &sim_types::UpgradeEffect, slug: &str) -> bool {
    matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, .. } if target_slug == slug)
}

fn moves_for(effect: &sim_types::UpgradeEffect, slug: &str) -> bool {
    matches!(effect, sim_types::UpgradeEffect::ModifyModeMotion { target_slug, .. } if target_slug == slug)
}

/// C-5 and rule M (D-5): a settled burrowed stance at a researched speed of zero takes Hold
/// Position and no Move, Scan Move, follow or Stop; the card shows Hold and no Stop; a move
/// sent to it alone is refused with the selection's refusal. Once its motion is researched it
/// takes all of them, the card shows Stop, and the simulation walks it underground.
#[test]
fn a_burrowed_stance_rule_m_anchors_takes_its_orders_only_once_researched() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (mover, switch) = research_mover(&mut world, 0)?;
    research_where(&mut world, mover, unlocks_for)?;
    assert!(world.switch_mode(mover, switch, ModeDirection::Enter, None));
    settle(&mut world)?;
    let arch = world.catalog.get(world.entities[&mover].unit_type_id)?;
    assert!(world.entities[&mover].active_mode.is_some(), "burrowed");
    assert!(world.stance_cannot_move(&world.entities[&mover], arch));
    let target = SimVec2::from_i32(30, 30);
    let walks = [
        UnitOrder::Move { target },
        UnitOrder::AttackMove { target },
        UnitOrder::Stop,
    ];
    for order in &walks {
        assert!(!any_recipient(&world, ME, &[mover], order), "{order:?}");
    }
    assert!(any_recipient(
        &world,
        ME,
        &[mover],
        &UnitOrder::HoldPosition
    ));
    assert_eq!(card_fixed(&world, &[mover]), (false, true), "Hold, no Stop");
    assert_eq!(
        queue.submit_selection(&world, ME, &[mover], UnitOrder::Move { target }, false),
        Err(SubmissionError::EmptySelection)
    );

    research_where(&mut world, mover, moves_for)?;
    let arch = world.catalog.get(world.entities[&mover].unit_type_id)?;
    assert!(!world.stance_cannot_move(&world.entities[&mover], arch));
    for order in &walks {
        assert!(any_recipient(&world, ME, &[mover], order), "{order:?}");
    }
    assert_eq!(card_fixed(&world, &[mover]), (true, true), "Stop and Hold");
    let start = world.entities[&mover].position;
    queue.submit_selection(&world, ME, &[mover], UnitOrder::Move { target }, false)?;
    run_tick(&mut world, &mut queue)?;
    for _ in 0..25 {
        let mut input = bundle();
        input.tick = Tick(world.current_tick);
        world.step(&input);
    }
    let unit = &world.entities[&mover];
    assert!(unit.active_mode.is_some(), "still burrowed");
    assert_ne!(unit.position, start, "it walks underground");
    Ok(())
}

/// C-1: a burrowed stance moved by research is still left by its Unburrow while rule M anchors
/// it, and the unburrowing unit counts as mobile, as a unit leaving an anchoring mode does.
#[test]
fn an_anchored_burrowed_unit_unburrows_and_may_be_told_to_move_meanwhile() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (mover, switch) = research_mover(&mut world, 0)?;
    research_where(&mut world, mover, unlocks_for)?;
    assert!(world.switch_mode(mover, switch, ModeDirection::Enter, None));
    settle(&mut world)?;
    let archetype = world.catalog.get(world.entities[&mover].unit_type_id)?;
    let mode = archetype
        .abilities
        .get(usize::from(switch))
        .and_then(|ability| mode_of_ability(archetype, ability))
        .ok_or("the burrow")?
        .to_owned();
    queue.submit_mode_switch(
        &world,
        ME,
        &[mover],
        &mode,
        (ModeDirection::Leave, None),
        false,
    )?;
    run_tick(&mut world, &mut queue)?;
    assert!(
        world.entities[&mover].channeling_remaining_ticks > 0,
        "unburrowing"
    );
    let target = SimVec2::from_i32(30, 30);
    assert!(any_recipient(
        &world,
        ME,
        &[mover],
        &UnitOrder::Move { target }
    ));
    Ok(())
}

/// C-1: a Burrow sent to a locked burrower and a unit whose burrow needs no research (the
/// Lurker analogue) reaches the free unit only.
#[test]
fn a_burrow_sent_to_a_mixed_selection_reaches_only_the_unit_that_admits_it() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let (locked, switch) = research_mover(&mut world, 0)?;
    let research = world.upgrade_catalog.clone();
    let free = unit_where(&mut world, 1, |a| {
        a.abilities.iter().any(|ability| {
            mode_of_ability(a, ability)
                .and_then(|mode| a.get_mode(mode))
                .is_some_and(|mode| mode.burrowed)
                && !research.unlocks_ability(&a.slug, &ability.name)
        })
    })?;
    let archetype = world.catalog.get(world.entities[&locked].unit_type_id)?;
    let mode = archetype
        .abilities
        .get(usize::from(switch))
        .and_then(|ability| mode_of_ability(archetype, ability))
        .ok_or("the burrow")?
        .to_owned();
    let free_arch = world.catalog.get(world.entities[&free].unit_type_id)?;
    assert!(
        mode_ability_index(free_arch, &mode).is_some(),
        "one shared mode name"
    );
    queue.submit_mode_switch(
        &world,
        ME,
        &[locked, free],
        &mode,
        (ModeDirection::Enter, None),
        false,
    )?;
    let sent: Vec<_> = pending_casts(&queue)
        .into_iter()
        .flat_map(|(_, entities, _)| entities)
        .collect();
    assert_eq!(sent, [free]);
    Ok(())
}

/// A healer aimed at an own unit it cannot mend says what it mends, whether or not that unit is
/// hurt; one it can mend is only told whole while it is.
#[test]
fn a_healer_says_which_units_it_mends() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    for (kind, reason) in [
        (Attribute::Biological, SubmissionError::NotLiving),
        (Attribute::Mechanical, SubmissionError::NotMachine),
    ] {
        let mends = |ability: &AbilitySpec| {
            let filter = ability.target_filter.as_ref();
            ability.effect.healer().is_some()
                && filter.is_some_and(|filter| filter.with_attributes == [kind])
        };
        let holder = type_where(&world, |a| a.abilities.iter().any(mends))?;
        let abilities = &world.catalog.get(holder)?.abilities;
        let ability_index = u8::try_from(abilities.iter().position(mends).ok_or("a healer")?)?;
        let of_kind = |a: &UnitArchetype, wanted: bool| {
            !is_dome(a)
                && !a.is_immobile_by_default()
                && a.unit_type_id != holder
                && a.attributes.contains(kind.flag()) == wanted
        };
        let other = type_where(&world, |a| of_kind(a, false))?;
        let fitting = type_where(&world, |a| of_kind(a, true))?;
        let caster = world.spawn_unit(holder, ME, SimVec2::from_i32(30, 30))?;
        world.entities.get_mut(&caster).ok_or("spawned")?.energy = SimScalar::from_i32(50);
        let mut refusal = |world: &SimWorld, target| {
            let order = CastOrder {
                key: CastKey {
                    holder,
                    ability_index,
                },
                target_pos: None,
                target_entity: Some(target),
                queued: false,
            };
            queue.submit_cast(world, ME, &[caster], order).err()
        };
        let wrong = world.spawn_unit(other, ME, SimVec2::from_i32(32, 30))?;
        let right = world.spawn_unit(fitting, ME, SimVec2::from_i32(30, 32))?;
        assert_eq!(refusal(&world, wrong), Some(reason.clone()));
        world.entities.get_mut(&wrong).ok_or("spawned")?.hp = SimScalar::ONE;
        assert_eq!(refusal(&world, wrong), Some(reason));
        assert_eq!(refusal(&world, right), Some(SubmissionError::AlreadyWhole));
        world.entities.get_mut(&right).ok_or("spawned")?.hp = SimScalar::ONE;
        assert_eq!(refusal(&world, right), None);
    }
    Ok(())
}

/// A building that restores shields says why it does not: the target has none, they are full, it
/// is too far away, or the building has no power.
#[test]
fn a_refused_recharge_says_why() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let restores_shields = |ability: &AbilitySpec| {
        ability
            .effect
            .healer()
            .is_some_and(|healer| healer.vital == HealedVital::Shields)
    };
    let dome_kind = type_where(&world, |a| a.abilities.iter().any(restores_shields))?;
    let name = world
        .catalog
        .get(dome_kind)?
        .abilities
        .iter()
        .find(|ability| restores_shields(ability))
        .map(|ability| ability.name.clone())
        .ok_or("the ability")?;
    let source = type_where(&world, |a| {
        a.capabilities.power_sources.len() == 2 && is_dome(a)
    })?;
    let shielded = type_where(&world, |a| {
        !is_dome(a) && !a.is_immobile_by_default() && a.max_shields > SimScalar::ZERO
    })?;
    let bare = type_where(&world, |a| {
        !is_dome(a) && !a.is_immobile_by_default() && a.max_shields == SimScalar::ZERO
    })?;
    let dome = world.spawn_structure(dome_kind, ME, 30, 30)?;
    let near = world.spawn_unit(shielded, ME, SimVec2::from_i32(34, 31))?;
    let far = world.spawn_unit(shielded, ME, SimVec2::from_i32(50, 31))?;
    let shieldless = world.spawn_unit(bare, ME, SimVec2::from_i32(31, 35))?;
    let next = |world: &mut SimWorld| {
        let tick = Tick(world.current_tick);
        world.step(&TickBundle { tick, ..bundle() });
    };
    let mut refusal = |world: &SimWorld, target| {
        queue
            .submit_cast(
                world,
                ME,
                &[dome],
                CastOrder {
                    key: CastKey {
                        holder: dome_kind,
                        ability_index: 0,
                    },
                    target_pos: None,
                    target_entity: Some(target),
                    queued: false,
                },
            )
            .err()
    };
    next(&mut world);
    for unit in [near, far] {
        world.entities.get_mut(&unit).ok_or("spawned")?.shields = SimScalar::ONE;
    }
    assert_eq!(refusal(&world, near), Some(SubmissionError::CastUnpowered));
    world.spawn_structure(source, ME, 27, 30)?;
    next(&mut world);
    assert_eq!(refusal(&world, far), Some(SubmissionError::CastTooFar));
    assert_eq!(
        refusal(&world, shieldless),
        Some(SubmissionError::NoShields)
    );
    assert_eq!(refusal(&world, near), None, "{name} is taken");
    let max = world.catalog.get(shielded)?.max_shields;
    world.entities.get_mut(&near).ok_or("spawned")?.shields = max;
    assert_eq!(refusal(&world, near), Some(SubmissionError::ShieldsFull));
    Ok(())
}

#[test]
fn an_order_behind_a_full_queue_is_refused_aloud_once() -> TestResult {
    let (mut world, mut queue) = role_fixture()?;
    let full = soldier(&mut world, 0)?;
    let free = soldier(&mut world, 1)?;
    let target = SimVec2::new(SimScalar::from_i32(40), SimScalar::from_i32(40));
    let walk = |unit, queued| command(unit, ME, UnitOrder::Move { target }, queued);
    let refusals = |queue: &BattleCommandQueue| queue.latest_refusal().map(|(serial, _)| serial);
    queue.submit(&world, walk(full, false))?;
    for _ in 1..MAX_QUEUED_ORDERS {
        queue.submit(&world, walk(full, true))?;
    }
    run_tick(&mut world, &mut queue)?;
    assert_eq!(refusals(&queue), None, "the last one had room");

    let both = PlayerCommand {
        entities: vec![free, full],
        ..walk(full, true)
    };
    for _ in 0..3 {
        queue.submit(&world, both.clone())?;
    }
    assert_eq!(
        queue.latest_refusal(),
        Some((1, &SubmissionError::OrderQueueFull))
    );
    assert_eq!(
        queue.status(),
        "3 orders queued",
        "the other unit's orders count"
    );

    // An order that is not queued makes room, and a queue filled again is told of again.
    queue.submit(&world, walk(full, false))?;
    run_tick(&mut world, &mut queue)?;
    for _ in 1..MAX_QUEUED_ORDERS {
        queue.submit(&world, walk(full, true))?;
    }
    run_tick(&mut world, &mut queue)?;
    assert_eq!(refusals(&queue), Some(1));
    queue.submit(&world, walk(full, true))?;
    assert_eq!(refusals(&queue), Some(2));
    Ok(())
}
