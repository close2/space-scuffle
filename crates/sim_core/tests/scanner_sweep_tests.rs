//! # Integration Test: Scanner Sweep, the Orbital Relay's look at a place on the map
//!
//! The shipped Orbital Command analogue's sweep, ordered by `PlayerCommand` and played through
//! `SimWorld::step`: for 50 energy its owner sees a disc of radius 13 anywhere on the map for 219
//! ticks, up cliffs and into smoke, cloaked and burrowed enemies included, and nobody else sees
//! anything by it.
//!
//! The tests read the shipped catalog, so a data edit that breaks a rule fails here. Units are
//! named by slug in this test only (charter §3.3 governs production code).

#![allow(clippy::expect_used)]

use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, ModeDirection, PlayerCommand, PlayerId, PlayerSlot, PlayerView,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder, VisibilityState,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

const RELAY: &str = "orbital_relay_dome";
/// The Mutalisk, Dark Templar and Lurker analogues: a flyer that no ground weapon reaches, a unit
/// cloaked all its life, and one that burrows without research.
const FLYER: &str = "sonic_bat";
const CLOAKED: &str = "shadow_visitor";
const BURROWER: &str = "burrow_scorpion";
/// The SCV analogue, which the relay trains.
const WORKER: &str = "welder_drone";

/// How long a sweep shows its place: 12.2775 Normal s, `round_half_up(219.241)` ticks.
const LIFETIME: u32 = 219;

const SIDE: u32 = 96;

fn world_of(edit: impl Fn(u32, &mut MapCell)) -> SimWorld {
    let mut map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    for y in 0..SIDE {
        for x in 0..SIDE {
            edit(x, map.cell_mut(x, y).expect("on the map"));
        }
    }
    sim_fixtures::world(map, 0x5CA7)
}

fn flat() -> SimWorld {
    world_of(|_, _| {})
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A finished relay of `BLUE` in the map's corner with `energy`.
fn relay(world: &mut SimWorld, energy: i32) -> EntityId {
    let kind = world.catalog.id_by_slug(RELAY).expect("a shipped row");
    let id = world.spawn_structure(kind, BLUE, 6, 6).expect("free cells");
    world.entities.get_mut(&id).expect("spawned").energy = SimScalar::from_i32(energy);
    id
}

fn held(world: &mut SimWorld, slug: &str, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let kind = world.catalog.id_by_slug(slug).expect("a shipped unit");
    let id = world
        .spawn_unit(kind, owner, at(x, y))
        .expect("a free spot");
    world
        .entities
        .get_mut(&id)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn steps(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step_with(world, Vec::new());
    }
}

/// Steps one tick in which the owner of `unit` gives it `order`.
fn order(world: &mut SimWorld, unit: EntityId, order: UnitOrder) {
    let command = PlayerCommand {
        player_id: world.entities[&unit].owner,
        entities: vec![unit],
        order,
        queue: false,
    };
    step_with(world, vec![command]);
}

/// Steps one tick in which `relay` sweeps `(x, y)`: the first of the sweep's ticks.
fn sweep(world: &mut SimWorld, relay: EntityId, x: f32, y: f32) {
    order(
        world,
        relay,
        UnitOrder::CastAbility {
            ability_index: 0,
            target_pos: Some(at(x, y)),
            target_entity: None,
        },
    );
}

fn slot(player: PlayerId) -> PlayerSlot {
    player.slot().expect("a player")
}

fn seen(world: &SimWorld, player: PlayerId, x: u32, y: u32) -> bool {
    world.vision_maps[slot(player)].visibility_at(x, y) == VisibilityState::Visible
}

/// The cells `player` sees, and those it detects.
fn counts(world: &SimWorld, player: PlayerId) -> (usize, usize) {
    let vision = &world.vision_maps[slot(player)];
    let cells = || (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
    (
        cells().filter(|&(x, y)| seen(world, player, x, y)).count(),
        cells().filter(|&(x, y)| vision.is_detected(x, y)).count(),
    )
}

#[test]
fn a_place_in_the_fog_is_seen_for_219_ticks_and_costs_50_energy() {
    let mut world = flat();
    let relay = relay(&mut world, 120);
    let enemy = held(&mut world, CLOAKED, RED, 70.5, 60.5);
    steps(&mut world, 1);
    let before = (counts(&world, BLUE), counts(&world, RED));
    assert!(!seen(&world, BLUE, 70, 60));

    sweep(&mut world, relay, 70.5, 60.5);
    let energy = world.entities[&relay].energy;
    assert!(energy >= SimScalar::from_i32(70) && energy < SimScalar::from_i32(71));
    for (x, y, inside) in [
        (70, 60, true),
        (83, 60, true),
        (57, 60, true),
        (70, 73, true),
        (84, 60, false),
        (80, 70, false),
    ] {
        assert_eq!(seen(&world, BLUE, x, y), inside, "({x}, {y})");
    }
    let mut view = PlayerView::default();
    world.write_player_view(BLUE, &mut view);
    assert_eq!(
        view.visibility[(60 * SIDE + 70) as usize],
        VisibilityState::Visible
    );
    // The other side gains neither sight nor detection.
    assert_eq!(counts(&world, RED), before.1);

    steps(&mut world, LIFETIME - 1);
    assert!(seen(&world, BLUE, 70, 60), "its last tick");
    steps(&mut world, 1);
    assert!(!seen(&world, BLUE, 70, 60), "dark again");
    assert_eq!(counts(&world, BLUE), before.0);
    assert!(world.entities.contains_key(&enemy), "a sweep hurts nobody");
}

#[test]
fn a_sweep_without_the_energy_is_refused() {
    let mut world = flat();
    let relay = relay(&mut world, 49);
    sweep(&mut world, relay, 70.0, 60.0);
    assert!(!seen(&world, BLUE, 70, 60));
    assert_eq!(world.effects().persistents(), []);
    assert!(world.entities[&relay].energy >= SimScalar::from_i32(49));
}

/// A flyer beside a concealed enemy strikes it exactly while a sweep detects it.
#[test]
fn a_cloaked_and_a_burrowed_enemy_are_struck_only_while_the_sweep_runs() {
    for slug in [CLOAKED, BURROWER] {
        let mut world = flat();
        let relay = relay(&mut world, 50);
        let hidden = held(&mut world, slug, RED, 60.0, 60.0);
        if slug == BURROWER {
            let burrow = UnitOrder::SwitchMode {
                ability_index: 0,
                direction: ModeDirection::Enter,
                target: None,
            };
            order(&mut world, hidden, burrow);
            steps(&mut world, 50);
        }
        assert!(world.entities[&hidden].is_concealed(), "{slug}");
        // Life enough to outlast the sweep.
        world.entities.get_mut(&hidden).expect("alive").hp = SimScalar::from_i32(10_000);
        let flyer = held(&mut world, FLYER, BLUE, 60.0, 62.0);
        let attack = || UnitOrder::AttackTarget {
            target: hidden,
            origin: AttackOrigin::Explicit,
        };
        let vitals = |world: &SimWorld| {
            let unit = &world.entities[&hidden];
            unit.hp + unit.shields
        };
        // Missiles in flight and regeneration blur the edges, so hits are counted by falls.
        let falls = |world: &mut SimWorld, ticks: u32| {
            let mut falls = 0;
            for _ in 0..ticks {
                let before = vitals(world);
                steps(world, 1);
                falls += u32::from(vitals(world) < before);
            }
            falls
        };
        order(&mut world, flyer, attack());
        assert_eq!(falls(&mut world, 80), 0, "{slug}: undetected");
        sweep(&mut world, relay, 64.0, 60.0);
        order(&mut world, flyer, attack());
        assert!(falls(&mut world, LIFETIME - 2) > 2, "{slug}: detected");
        // A glaive in flight when it ends may still land.
        steps(&mut world, 20);
        order(&mut world, flyer, attack());
        assert_eq!(falls(&mut world, 80), 0, "{slug}: hidden again");
    }
}

#[test]
fn a_sweep_sees_up_a_cliff_and_into_smoke() {
    let mut world = world_of(|x, cell| {
        if x >= 60 {
            cell.cliff_level = CliffLevel(2);
        } else if (50..54).contains(&x) {
            cell.flags.insert(CellFlags::LOS_BLOCKER);
        }
    });
    let relay = relay(&mut world, 50);
    sweep(&mut world, relay, 57.5, 50.5);
    for x in [45, 51, 53, 57, 60, 69] {
        assert!(seen(&world, BLUE, x, 50), "column {x}");
        assert!(world.vision_maps[slot(BLUE)].is_detected(x, 50));
    }
}

/// Overlapping sweeps of one player end one by one, and what each leaves equals a full recount.
#[test]
fn two_overlapping_sweeps_end_on_their_own_ticks() {
    let mut world = flat();
    let relay = relay(&mut world, 100);
    steps(&mut world, 1);
    let before = counts(&world, BLUE);
    sweep(&mut world, relay, 60.5, 60.5);
    steps(&mut world, 39);
    sweep(&mut world, relay, 68.5, 60.5);
    steps(&mut world, LIFETIME - 41);
    assert!(seen(&world, BLUE, 50, 60) && seen(&world, BLUE, 80, 60));
    steps(&mut world, 1);
    assert!(!seen(&world, BLUE, 50, 60), "only the first showed it");
    assert!(seen(&world, BLUE, 64, 60), "the second still shows it");
    assert!(world.vision_maps[slot(BLUE)].is_detected(64, 60));
    steps(&mut world, 39);
    assert!(seen(&world, BLUE, 64, 60), "the second's last tick");
    steps(&mut world, 1);
    assert!(!seen(&world, BLUE, 64, 60));
    assert_eq!(counts(&world, BLUE), before);
}

#[test]
fn a_sweep_at_the_corner_shows_the_part_on_the_map() {
    let mut world = flat();
    let relay = relay(&mut world, 50);
    sweep(&mut world, relay, 95.9, 95.9);
    assert!(seen(&world, BLUE, 95, 95) && seen(&world, BLUE, 82, 95));
    assert!(!seen(&world, BLUE, 81, 95));
    steps(&mut world, LIFETIME);
    assert!(!seen(&world, BLUE, 95, 95));
}

/// A sweep takes nothing from the relay's production, and outlives the relay itself.
#[test]
fn a_sweep_leaves_production_alone_and_outlives_its_relay() {
    let mut world = flat();
    let relay = relay(&mut world, 50);
    world.player_resources[slot(BLUE)].minerals = 50;
    let worker = world.catalog.id_by_slug(WORKER).expect("a shipped unit");
    order(&mut world, relay, UnitOrder::Produce { unit_type: worker });
    steps(&mut world, 200);
    sweep(&mut world, relay, 60.0, 60.0);
    let trained = |world: &SimWorld| world.entities.values().any(|e| e.unit_type_id == worker);
    let mut waited = 0;
    while !trained(&world) {
        waited += 1;
        assert!(waited < LIFETIME, "the worker is still trained");
        steps(&mut world, 1);
    }
    assert!(seen(&world, BLUE, 60, 60) && waited < LIFETIME - 1);
    world.entities.get_mut(&relay).expect("alive").hp = SimScalar::ZERO;
    steps(&mut world, 1);
    assert!(!world.entities.contains_key(&relay));
    // The sweep's tick, those waited and one.
    steps(&mut world, LIFETIME - waited - 2);
    assert!(seen(&world, BLUE, 60, 60), "its last tick");
    steps(&mut world, 1);
    assert!(!seen(&world, BLUE, 60, 60));
}
