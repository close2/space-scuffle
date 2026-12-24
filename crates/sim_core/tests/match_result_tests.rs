//! Win and loss: every way of losing a last structure, and what follows.
//!
//! # Responsibility
//! Checks the rules in `match_state` on the tick API: who is defeated, when the match ends,
//! that the result is authoritative and published, and how commands are refused afterwards.
//!
//! # Invariants
//! Structures are destroyed by real damage paths where the path is the point. Where only the
//! outcome matters, setup zeroes hit points and the reap path does the rest.

use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::match_state::MatchState;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, MatchResult, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder, UnitTypeId,
};
use std::error::Error;

const RED: PlayerId = PlayerId(0);
const BLUE: PlayerId = PlayerId(1);
const GREEN: PlayerId = PlayerId(2);

type TestResult = Result<(), Box<dyn Error>>;

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(x) + SimScalar::HALF,
        SimScalar::from_num(y) + SimScalar::HALF,
    )
}

fn world() -> Result<(SimWorld, UnitTypeId), Box<dyn Error>> {
    let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    let world = sim_fixtures::world(map, 41);
    let dome = world
        .catalog
        .id_by_slug("capacitor_dome")
        .ok_or("shipped structure")?;
    Ok((world, dome))
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = world.current_tick;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
    assert_eq!(world.diagnostics(), []);
}

fn raze(world: &mut SimWorld, ids: &[EntityId]) -> TestResult {
    for id in ids {
        world.entities.get_mut(id).ok_or("target")?.hp = SimScalar::ZERO;
    }
    step(world, Vec::new());
    Ok(())
}

#[test]
fn losing_the_last_structure_defeats_and_the_last_player_wins() -> TestResult {
    let (mut world, dome) = world()?;
    let first = world.spawn_structure(dome, RED, 2, 2)?;
    let second = world.spawn_structure(dome, RED, 6, 2)?;
    world.spawn_structure(dome, BLUE, 30, 30)?;
    step(&mut world, Vec::new());
    assert_eq!(world.match_state.result, MatchResult::InProgress);

    raze(&mut world, &[first])?;
    assert_eq!(
        world.match_state.result,
        MatchResult::InProgress,
        "one left"
    );
    assert!(!world.match_state.is_defeated(RED));

    raze(&mut world, &[second])?;
    assert!(world.match_state.is_defeated(RED));
    let tick = Tick(world.current_tick);
    assert_eq!(
        world.match_state.result,
        MatchResult::Victory { winner: BLUE, tick }
    );
    Ok(())
}

#[test]
fn a_standing_army_does_not_save_a_player_without_structures() -> TestResult {
    let (mut world, dome) = world()?;
    let hall = world.spawn_structure(dome, RED, 2, 2)?;
    world.spawn_structure(dome, BLUE, 30, 30)?;
    let soldier = world.catalog.id_by_slug("pulse_bot").ok_or("unit")?;
    world.spawn_unit(soldier, RED, at(4, 8))?;
    step(&mut world, Vec::new());
    raze(&mut world, &[hall])?;
    assert!(world.match_state.is_defeated(RED));
    assert!(world.match_state.result.is_over());
    Ok(())
}

#[test]
fn a_foundation_counts_as_a_structure() -> TestResult {
    let (mut world, dome) = world()?;
    let hall = world.spawn_structure(dome, RED, 2, 2)?;
    world.spawn_structure(dome, BLUE, 30, 30)?;
    let builder = world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.can_construct())
        .map(|a| a.unit_type_id)
        .ok_or("no builder")?;
    let worker = world.spawn_unit(builder, RED, at(10, 10))?;
    step(
        &mut world,
        vec![command(
            RED,
            vec![worker],
            UnitOrder::Build {
                structure_type: dome,
                cell_x: 12,
                cell_y: 10,
            },
        )],
    );
    for _ in 0..200 {
        step(&mut world, Vec::new());
    }
    let foundation = world
        .entities
        .values()
        .find(|e| e.construction.is_some())
        .map(|e| e.id)
        .ok_or("foundation laid")?;
    raze(&mut world, &[hall])?;
    assert_eq!(world.match_state.result, MatchResult::InProgress);
    assert!(!world.match_state.is_defeated(RED));

    // Cancelling is a structure loss like any other.
    step(
        &mut world,
        vec![command(
            RED,
            vec![foundation],
            UnitOrder::CancelConstruction,
        )],
    );
    assert!(world.match_state.is_defeated(RED));
    assert!(world.match_state.result.is_over());
    Ok(())
}

fn command(player: PlayerId, entities: Vec<EntityId>, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: player,
        entities,
        order,
        queue: false,
    }
}

#[test]
fn losing_the_last_structure_to_real_weapon_fire_ends_the_match() -> TestResult {
    let (mut world, dome) = world()?;
    let target = world.spawn_structure(dome, RED, 10, 10)?;
    world.spawn_structure(dome, BLUE, 40, 40)?;
    let soldier = world.catalog.id_by_slug("pulse_bot").ok_or("unit")?;
    let mut squad = Vec::new();
    for y in 0..4 {
        squad.push(world.spawn_unit(soldier, BLUE, at(14, 9 + y))?);
    }
    step(&mut world, Vec::new());
    world.entities.get_mut(&target).ok_or("target")?.hp = SimScalar::from_num(30);
    step(
        &mut world,
        vec![command(BLUE, squad, UnitOrder::attack(target))],
    );
    for _ in 0..400 {
        if world.match_state.result.is_over() {
            break;
        }
        step(&mut world, Vec::new());
    }
    assert!(matches!(
        world.match_state.result,
        MatchResult::Victory { winner, .. } if winner == BLUE
    ));
    Ok(())
}

#[test]
fn falling_together_is_a_draw() -> TestResult {
    let (mut world, dome) = world()?;
    let red = world.spawn_structure(dome, RED, 2, 2)?;
    let blue = world.spawn_structure(dome, BLUE, 30, 30)?;
    step(&mut world, Vec::new());
    raze(&mut world, &[red, blue])?;
    assert_eq!(
        world.match_state.result,
        MatchResult::Draw {
            tick: Tick(world.current_tick)
        }
    );
    Ok(())
}

#[test]
fn in_a_larger_match_a_defeated_player_loses_command_while_others_play() -> TestResult {
    let (mut world, dome) = world()?;
    let red = world.spawn_structure(dome, RED, 2, 2)?;
    world.spawn_structure(dome, BLUE, 30, 2)?;
    world.spawn_structure(dome, GREEN, 30, 30)?;
    let soldier = world.catalog.id_by_slug("pulse_bot").ok_or("unit")?;
    let survivor = world.spawn_unit(soldier, RED, at(4, 10))?;
    let other = world.spawn_unit(soldier, BLUE, at(34, 10))?;
    step(&mut world, Vec::new());
    raze(&mut world, &[red])?;
    assert_eq!(world.match_state.result, MatchResult::InProgress);

    step(
        &mut world,
        vec![
            command(RED, vec![survivor], UnitOrder::HoldPosition),
            command(BLUE, vec![other], UnitOrder::HoldPosition),
        ],
    );
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Err(GameCommandError::PlayerDefeated(RED))
    );
    assert_eq!(
        world.entities[&other].order_queue.front(),
        Some(&UnitOrder::HoldPosition)
    );
    assert_ne!(
        world.entities[&survivor].order_queue.front(),
        Some(&UnitOrder::HoldPosition)
    );
    Ok(())
}

#[test]
fn a_world_without_two_structure_owners_never_ends() -> TestResult {
    let (mut world, dome) = world()?;
    let only = world.spawn_structure(dome, RED, 2, 2)?;
    let soldier = world.catalog.id_by_slug("pulse_bot").ok_or("unit")?;
    world.spawn_unit(soldier, BLUE, at(20, 20))?;
    step(&mut world, Vec::new());
    raze(&mut world, &[only])?;
    assert_eq!(world.match_state.result, MatchResult::InProgress);
    assert!(!world.match_state.is_defeated(RED));
    Ok(())
}

#[test]
fn the_result_is_part_of_the_checksum_and_the_snapshot() -> TestResult {
    let (mut world, dome) = world()?;
    let red = world.spawn_structure(dome, RED, 2, 2)?;
    world.spawn_structure(dome, BLUE, 30, 30)?;
    step(&mut world, Vec::new());
    raze(&mut world, &[red])?;

    let snapshot = world.build_render_snapshot();
    assert_eq!(snapshot.match_result, world.match_state.result);
    assert!(snapshot.players[0].defeated);
    assert!(!snapshot.players[1].defeated);

    let before = world.compute_checksum();
    world.match_state.result = MatchResult::InProgress;
    assert_ne!(world.compute_checksum(), before);
    let reset = world.compute_checksum();
    world.match_state.defeated = 0;
    assert_ne!(world.compute_checksum(), reset);

    let state = world.match_state;
    let later = Tick(state.last_progress.0 + 1);
    let mut lost = state.hall_lost;
    lost[7] = Some(later);
    let base = world.compute_checksum();
    for changed in [
        MatchState {
            last_progress: later,
            ..state
        },
        MatchState {
            hall_owners: !state.hall_owners,
            ..state
        },
        MatchState {
            hall_lost: lost,
            ..state
        },
        MatchState {
            revealed: !state.revealed,
            ..state
        },
    ] {
        world.match_state = changed;
        assert_ne!(world.compute_checksum(), base, "{changed:?}");
    }
    Ok(())
}

#[test]
fn the_result_never_changes_once_set() -> TestResult {
    let (mut world, dome) = world()?;
    let red = world.spawn_structure(dome, RED, 2, 2)?;
    let blue = world.spawn_structure(dome, BLUE, 30, 30)?;
    step(&mut world, Vec::new());
    raze(&mut world, &[red])?;
    let result = world.match_state.result;
    raze(&mut world, &[blue])?;
    assert_eq!(world.match_state.result, result);
    assert!(!world.match_state.is_defeated(BLUE));
    Ok(())
}

#[test]
fn commands_of_any_kind_are_refused_after_the_end() -> TestResult {
    let (mut world, dome) = world()?;
    let red = world.spawn_structure(dome, RED, 2, 2)?;
    let blue = world.spawn_structure(dome, BLUE, 30, 30)?;
    step(&mut world, Vec::new());
    raze(&mut world, &[red])?;
    step(
        &mut world,
        vec![command(
            BLUE,
            vec![blue],
            UnitOrder::Move { target: at(4, 4) },
        )],
    );
    assert_eq!(world.movement_outcomes(), []);
    assert_eq!(
        world.game_command_outcomes()[0].result,
        Err::<GameCommandReceipt, _>(GameCommandError::MatchOver)
    );
    Ok(())
}

/// A world whose stalemate is a draw after 60 ticks without progress, with a warning of 20.
fn stalemate_world() -> Result<(SimWorld, UnitTypeId), Box<dyn Error>> {
    let (mut world, dome) = world()?;
    world
        .catalog
        .set_match_rules(sim_core::catalog::MatchRules {
            stalemate: Some(sim_core::catalog::StalemateRule {
                draw_ticks: 60,
                warning_ticks: 20,
            }),
            reveal_ticks: None,
        });
    Ok((world, dome))
}

/// The countdown of the frame each of `ticks` steps publishes.
fn countdowns(world: &mut SimWorld, ticks: u32) -> Vec<Option<u32>> {
    (0..ticks)
        .map(|_| {
            step(world, Vec::new());
            world.build_render_snapshot().stalemate_ticks_left
        })
        .collect()
}

#[test]
fn a_match_without_progress_counts_down_to_a_draw() -> TestResult {
    let (mut world, dome) = stalemate_world()?;
    world.spawn_structure(dome, RED, 2, 2)?;
    assert_eq!(countdowns(&mut world, 100), [None; 100], "one participant");
    assert_eq!(world.match_state.result, MatchResult::InProgress);

    // The wait starts with the last tick on which only one player took part.
    world.spawn_structure(dome, BLUE, 30, 30)?;
    let start = world.current_tick;
    let shown = countdowns(&mut world, 59);
    assert_eq!(shown[..39], [None; 39]);
    assert_eq!(shown[39..], (1..=20).rev().map(Some).collect::<Vec<_>>());
    assert_eq!(world.match_state.result, MatchResult::InProgress);

    assert_eq!(countdowns(&mut world, 3), [None; 3], "over");
    assert_eq!(
        world.match_state.result,
        MatchResult::Draw {
            tick: Tick(start + 60)
        }
    );
    assert_eq!(world.match_state.defeated, 0, "nobody lost");
    Ok(())
}

/// 5.0.14 counts a destroyed building and not the blows that lead to it: a match in which one worker
/// hits a structure that regenerates would otherwise never end.
#[test]
fn a_structure_destroyed_by_an_enemy_starts_the_wait_anew() -> TestResult {
    let (mut world, dome) = stalemate_world()?;
    let target = world.spawn_structure(dome, RED, 10, 10)?;
    let spare = world.spawn_structure(dome, RED, 2, 2)?;
    world.spawn_structure(dome, RED, 2, 30)?;
    world.spawn_structure(dome, BLUE, 40, 40)?;
    let soldier = world.catalog.id_by_slug("pulse_bot").ok_or("unit")?;
    let soldier = world.spawn_unit(soldier, BLUE, at(14, 11))?;
    let full = world.entities[&target].hp;
    step(
        &mut world,
        vec![command(BLUE, vec![soldier], UnitOrder::attack(target))],
    );
    let started = world.match_state.last_progress;
    countdowns(&mut world, 40);
    assert!(world.entities[&target].hp < full, "premise: it is hit");
    assert_eq!(world.match_state.last_progress, started, "damage is none");

    // Losing a structure without an enemy's blow, as a cancelled foundation goes, is none either.
    raze(&mut world, &[spare])?;
    assert_eq!(world.match_state.last_progress, started);

    world.entities.get_mut(&target).ok_or("target")?.hp = SimScalar::ONE;
    while world.entities.contains_key(&target) {
        assert_eq!(world.match_state.last_progress, started);
        step(&mut world, Vec::new());
    }
    assert_eq!(world.match_state.result, MatchResult::InProgress);
    assert_eq!(world.match_state.last_progress, Tick(world.current_tick));
    Ok(())
}

/// Production counts while a job advances. A job that waits for supply does not, or a player
/// who can never build again could hold the match open with it.
#[test]
fn production_is_progress_only_while_it_advances() -> TestResult {
    let (mut world, dome) = stalemate_world()?;
    world.spawn_structure(dome, BLUE, 30, 30)?;
    let (hall, product) = world
        .catalog
        .archetypes()
        .filter(|a| a.capabilities.is_resource_dropoff)
        .find_map(|a| {
            let product = world.catalog.get_by_slug(a.trains_units.first()?)?;
            Some((a.unit_type_id, product.unit_type_id))
        })
        .ok_or("a hall that trains")?;
    let hall = world.spawn_structure(hall, RED, 8, 8)?;
    let slot = RED.slot().ok_or("slot")?;
    world.player_resources[slot].minerals = 1_000;
    let job = command(RED, vec![hall], UnitOrder::Produce { unit_type: product });
    step(&mut world, vec![job.clone(), job]);
    let queue = |world: &SimWorld| world.entities[&hall].production_queue.len();
    assert_eq!(queue(&world), 2, "premise: both jobs were admitted");
    // An army that fills the supply lets the first job finish and keeps the second waiting.
    let soldier = world.catalog.id_by_slug("pulse_bot").ok_or("unit")?;
    for n in 0..24 {
        world.spawn_unit(soldier, RED, at(20 + n % 6, 20 + n / 6))?;
    }
    while queue(&world) == 2 {
        step(&mut world, Vec::new());
        assert_eq!(world.stalemate_countdown(), None);
    }
    assert!(world.current_tick > 60, "premise: longer than the wait");
    assert_eq!(world.match_state.result, MatchResult::InProgress);
    countdowns(&mut world, 60);
    assert_eq!(queue(&world), 1, "premise: the second job still waits");
    assert!(world.match_state.result.is_over());
    Ok(())
}

#[test]
fn a_banked_load_is_progress() -> TestResult {
    let (mut world, dome) = stalemate_world()?;
    world.spawn_structure(dome, RED, 2, 2)?;
    world.spawn_structure(dome, BLUE, 30, 30)?;
    countdowns(&mut world, 10);
    let hall = world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.is_resource_dropoff)
        .map(|a| a.unit_type_id)
        .ok_or("hall")?;
    world.spawn_structure(hall, RED, 8, 8)?;
    let worker = world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.harvester.is_some())
        .map(|a| a.unit_type_id)
        .ok_or("worker")?;
    let worker = world.spawn_unit(worker, RED, at(14, 10))?;
    world.entities.get_mut(&worker).ok_or("worker")?.cargo = Some(sim_core::Cargo {
        kind: sim_types::ResourceKind::Mineral,
        amount: 5,
    });
    step(
        &mut world,
        vec![command(RED, vec![worker], UnitOrder::ReturnCargo)],
    );
    while world.entities[&worker].cargo.is_some() {
        assert_eq!(world.match_state.last_progress, Tick(0), "not yet banked");
        assert!(!world.match_state.result.is_over(), "premise: a short walk");
        step(&mut world, Vec::new());
    }
    assert_eq!(world.match_state.last_progress, Tick(world.current_tick));
    Ok(())
}

/// The shipped town hall of lowest id.
fn town_hall(world: &SimWorld) -> Result<UnitTypeId, &'static str> {
    world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.is_resource_dropoff)
        .map(|a| a.unit_type_id)
        .ok_or("hall")
}

/// The units of other players that `viewer` is shown now, structures included.
fn shown_to(world: &SimWorld, viewer: PlayerId) -> Vec<EntityId> {
    let mut view = sim_types::ForceView::default();
    world.write_force_view(viewer, &mut view);
    view.others.iter().map(|unit| unit.entity).collect()
}

#[test]
fn a_player_without_a_town_hall_is_revealed_until_one_is_begun() -> TestResult {
    let (mut world, dome) = world()?;
    let rules = sim_core::catalog::MatchRules {
        reveal_ticks: std::num::NonZeroU32::new(20),
        ..sim_core::catalog::MatchRules::NONE
    };
    world.catalog.set_match_rules(rules);
    let hall_type = town_hall(&world)?;
    let hall = world.spawn_structure(hall_type, RED, 2, 2)?;
    let hidden = world.spawn_structure(dome, RED, 2, 40)?;
    world.spawn_structure(dome, BLUE, 40, 2)?;
    let soldier = world.catalog.id_by_slug("pulse_bot").ok_or("unit")?;
    let guard = world.spawn_unit(soldier, RED, at(8, 41))?;
    step(&mut world, Vec::new());

    raze(&mut world, &[hall])?;
    assert_eq!(world.reveal_countdown(RED), Some(20));
    assert_eq!(world.reveal_countdown(BLUE), None, "never had a hall");
    for left in (1..20).rev() {
        step(&mut world, Vec::new());
        let status = world.build_render_snapshot().players[0];
        assert_eq!(
            (status.revealed, status.reveal_ticks_left),
            (false, Some(left))
        );
        assert_eq!(shown_to(&world, BLUE), []);
    }
    step(&mut world, Vec::new());
    assert!(world.match_state.is_revealed(RED));
    assert!(!world.match_state.is_revealed(BLUE));

    // The next vision phase shows the structure, and neither what is near it nor anyone else's.
    step(&mut world, Vec::new());
    assert_eq!(shown_to(&world, BLUE), [hidden], "not the guard {guard:?}");
    assert_eq!(shown_to(&world, RED), []);

    // A foundation of a town hall is one, from the tick it is laid.
    let worker = world
        .catalog
        .archetypes()
        .find(|a| a.capabilities.can_construct())
        .map(|a| a.unit_type_id)
        .ok_or("builder")?;
    let worker = world.spawn_unit(worker, RED, at(20, 22))?;
    let slot = RED.slot().ok_or("slot")?;
    world.player_resources[slot].minerals = 1_000;
    let build = UnitOrder::Build {
        structure_type: hall_type,
        cell_x: 22,
        cell_y: 20,
    };
    step(&mut world, vec![command(RED, vec![worker], build)]);
    for _ in 0..200 {
        if !world.match_state.is_revealed(RED) {
            break;
        }
        assert!(world.entities.values().all(|e| e.construction.is_none()));
        step(&mut world, Vec::new());
    }
    assert!(world.entities.values().any(|e| e.construction.is_some()));
    assert_eq!(world.match_state.hall_lost, [None; 8]);
    step(&mut world, Vec::new());
    assert_eq!(shown_to(&world, BLUE), [], "hidden again");
    Ok(())
}

/// The reveal reaches the centre of a structure whatever its footprint.
#[test]
fn a_structure_of_any_size_is_revealed() -> TestResult {
    let (world, _) = world()?;
    let mut sizes = std::collections::BTreeMap::new();
    for arch in world.catalog.archetypes() {
        if let sim_types::ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } = arch.shape
        {
            if !arch.capabilities.is_resource_dropoff && !arch.capabilities.is_gas_extractor {
                sizes.insert((footprint_w, footprint_h), arch.unit_type_id);
            }
        }
    }
    assert!(sizes.len() > 1, "premise: {sizes:?}");
    for (size, structure) in sizes {
        let (mut world, dome) = self::world()?;
        world
            .catalog
            .set_match_rules(sim_core::catalog::MatchRules {
                reveal_ticks: std::num::NonZeroU32::new(1),
                ..sim_core::catalog::MatchRules::NONE
            });
        let hall = town_hall(&world)?;
        let hall = world.spawn_structure(hall, RED, 2, 2)?;
        let last = world.spawn_structure(structure, RED, 20, 40)?;
        // A structure that does not count for defeat is shown as well, while another keeps RED in.
        let other = world.spawn_structure(dome, RED, 2, 40)?;
        world.spawn_structure(dome, BLUE, 40, 2)?;
        step(&mut world, Vec::new());
        raze(&mut world, &[hall])?;
        step(&mut world, Vec::new());
        step(&mut world, Vec::new());
        assert_eq!(shown_to(&world, BLUE), [last, other], "{size:?}");
    }
    Ok(())
}

/// A surrender names no unit. It ends a match of two on its tick with everything still standing,
/// and in a larger one takes only that player out of it.
#[test]
fn a_player_who_gives_up_is_defeated_with_structures_standing() -> TestResult {
    for others in [vec![BLUE], vec![BLUE, GREEN]] {
        let (mut world, dome) = world()?;
        let red = world.spawn_structure(dome, RED, 2, 2)?;
        for (x, &player) in (20_u32..).step_by(8).zip(&others) {
            world.spawn_structure(dome, player, x, 30)?;
        }
        step(&mut world, Vec::new());
        let give_up = || command(RED, Vec::new(), UnitOrder::Surrender);
        step(&mut world, vec![give_up(), give_up()]);
        let results: Vec<_> = world.game_command_outcomes().iter().collect();
        assert_eq!(results[0].result, Ok(GameCommandReceipt::Surrendered));
        assert_eq!(
            results[1].result,
            Err(GameCommandError::PlayerDefeated(RED)),
            "once is enough"
        );
        assert!(world.match_state.is_defeated(RED));
        assert!(world.entities.contains_key(&red));
        let tick = Tick(world.current_tick);
        let expected = if others.len() == 1 {
            MatchResult::Victory { winner: BLUE, tick }
        } else {
            MatchResult::InProgress
        };
        assert_eq!(world.match_state.result, expected);
    }
    Ok(())
}

#[test]
fn only_a_player_of_the_match_can_give_up() -> TestResult {
    let (mut world, dome) = world()?;
    world.spawn_structure(dome, RED, 2, 2)?;
    world.spawn_structure(dome, BLUE, 30, 30)?;
    step(&mut world, Vec::new());
    for stranger in [GREEN, PlayerId(9)] {
        step(
            &mut world,
            vec![command(stranger, Vec::new(), UnitOrder::Surrender)],
        );
        assert_eq!(
            world.game_command_outcomes()[0].result,
            Err(GameCommandError::InvalidPlayer(stranger))
        );
    }
    assert_eq!(world.match_state.defeated, 0);
    Ok(())
}
