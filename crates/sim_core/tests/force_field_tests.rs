//! # Integration Test: Force Field, the Force-Matrix Grey's barrier
//!
//! The shipped Sentry analogue's Force Field, cast and played through `SimWorld::step`: a disc of
//! radius 1.5 that stands 268 ticks at its point. No ground body of either player walks into it,
//! one that stands in it is pushed out, a massive one ends it by touch, and flyers and burrowed
//! units pass. Orders outlive it: whoever it shuts out waits and goes on when it ends.
//!
//! The tests read the shipped catalog, so a data edit that breaks a rule fails here. Units are
//! named by slug in this test only (charter §3.3 governs production code).

#![allow(clippy::expect_used)]

use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, RampDir, ResourceNode};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, PlayerSlot, RenderSnapshot, ResourceKind, ResourceNodeId,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

const CASTER: &str = "prism_weaver";
const FIELD: &str = "Force Field";
/// The Marine, Ultralisk and Mutalisk analogues.
const SOLDIER: &str = "pulse_bot";
const MASSIVE: &str = "stag_behemoth";
const FLYER: &str = "sonic_bat";
/// The Probe analogue, which picks no fight.
const WORKER: &str = "grav_harvester";
/// The Pylon analogue, which the worker builds.
const PYLON: &str = "psi_pylon_dome";

/// How long a field stands: 15 Normal s, `round_half_up(267.857143)` ticks.
const LIFETIME: u32 = 268;

/// The field's radius, world units.
const RADIUS: f64 = 1.5;

fn flat() -> GameMap {
    GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0))).expect("invariant: a flat map")
}

/// A map whose north half (rows 32 on) lies a level higher, joined by one ramp four cells wide at
/// `x` 30..34 on rows 29..32 between walls: a single field at its middle shuts it.
fn ramp_map() -> GameMap {
    let mut map = flat();
    for y in 32..64 {
        for x in 0..64 {
            map.cell_mut(x, y).expect("on the map").cliff_level = CliffLevel(1);
        }
    }
    for y in 29..32 {
        for x in 0..64 {
            let cell = map.cell_mut(x, y).expect("on the map");
            if !(30..34).contains(&x) {
                cell.flags = CellFlags::empty();
                continue;
            }
            cell.ramp = Some(RampDir::North);
            cell.flags = CellFlags::GROUND_PATHABLE | CellFlags::RAMP;
        }
    }
    map
}

/// The middle of the ramp of [`ramp_map`].
const RAMP: (f32, f32) = (32.0, 30.5);

fn world(map: GameMap) -> SimWorld {
    sim_fixtures::world(map, 0xF0_4CEF)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn spawn(world: &mut SimWorld, slug: &str, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let kind = world.catalog.id_by_slug(slug).expect("a shipped unit");
    world
        .spawn_unit(kind, owner, at(x, y))
        .expect("invariant: a free spot")
}

fn order(world: &mut SimWorld, id: EntityId, order: UnitOrder) {
    world
        .entities
        .get_mut(&id)
        .expect("alive")
        .issue_order(order, false)
        .expect("order admitted");
}

fn walk(world: &mut SimWorld, id: EntityId, x: f32, y: f32) {
    order(world, id, UnitOrder::Move { target: at(x, y) });
}

/// A caster of `owner` with energy for `fields` fields, holding position.
fn caster(world: &mut SimWorld, owner: PlayerId, x: f32, y: f32, fields: i32) -> EntityId {
    let id = spawn(world, CASTER, owner, x, y);
    order(world, id, UnitOrder::HoldPosition);
    world.entities.get_mut(&id).expect("spawned").energy = SimScalar::from_i32(50 * fields);
    id
}

/// Casts a field by `id` at `(x, y)` now; whether it was admitted.
fn cast(world: &mut SimWorld, id: EntityId, x: f32, y: f32) -> bool {
    let kind = world.entities[&id].unit_type_id;
    let arch = world.catalog.get(kind).expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == FIELD)
        .expect("the caster has the ability");
    let index = u8::try_from(index).expect("few abilities");
    world.execute_ability(id, index, Some(at(x, y)), None)
}

/// Steps one tick with `commands`; panics on a diagnostic.
fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(world.current_tick);
    world.step(&TickBundle {
        tick,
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

fn position(world: &SimWorld, id: EntityId) -> (f64, f64) {
    let position = world.entities[&id].position;
    (position.x.0.to_num::<f64>(), position.y.0.to_num::<f64>())
}

fn distance(world: &SimWorld, id: EntityId, (x, y): (f32, f32)) -> f64 {
    let (ux, uy) = position(world, id);
    (ux - f64::from(x)).hypot(uy - f64::from(y))
}

/// The room between `id`'s edge and the edge of a field at `centre`; negative inside.
fn gap(world: &SimWorld, id: EntityId, centre: (f32, f32)) -> f64 {
    let kind = world.entities[&id].unit_type_id;
    let radius = world
        .catalog
        .get(kind)
        .expect("registered")
        .collision_radius;
    distance(world, id, centre) - RADIUS - radius.0.to_num::<f64>()
}

fn fields(world: &SimWorld) -> usize {
    world.effects().persistents().len()
}

#[test]
fn a_field_costs_50_energy_stands_268_ticks_and_is_shown() {
    let mut world = world(flat());
    let sentry = caster(&mut world, BLUE, 20.0, 20.0, 1);
    assert!(!cast(&mut world, sentry, 40.0, 20.0), "beyond range 9");
    assert!(cast(&mut world, sentry, 26.0, 20.0));
    assert!(world.entities[&sentry].energy < SimScalar::ONE);
    let mut shown = RenderSnapshot::default();
    world.write_render_snapshot(&mut shown);
    let area = shown.areas.first().expect("a field is an area");
    assert!((area.radius - 1.5).abs() < 1e-6);
    assert_eq!(u32::from(area.total_ticks), LIFETIME);
    steps(&mut world, LIFETIME - 1);
    assert_eq!(fields(&world), 1);
    steps(&mut world, 2);
    assert_eq!(fields(&world), 0);
    assert!(
        !cast(&mut world, sentry, 26.0, 20.0),
        "no energy for a second"
    );
}

#[test]
fn ground_units_of_both_players_walk_round_a_field_in_the_open() {
    for owner in [BLUE, RED] {
        let mut world = world(flat());
        let sentry = caster(&mut world, BLUE, 32.0, 24.0, 1);
        let walker = spawn(&mut world, SOLDIER, owner, 24.0, 32.0);
        assert!(cast(&mut world, sentry, 32.0, 32.0));
        walk(&mut world, walker, 40.0, 32.0);
        for _ in 0..LIFETIME - 10 {
            steps(&mut world, 1);
            assert!(gap(&world, walker, (32.0, 32.0)) > -0.001, "never inside");
        }
        assert!(
            distance(&world, walker, (40.0, 32.0)) < 0.5,
            "it is there before the field ends"
        );
    }
}

#[test]
fn units_inside_are_pushed_out_gently_and_a_holder_stays() {
    let mut world = world(flat());
    let sentry = caster(&mut world, BLUE, 32.0, 24.0, 1);
    let mut inside = Vec::new();
    for (k, owner) in [(0_u8, BLUE), (1, RED), (2, BLUE), (3, RED)] {
        let x = 31.0 + f32::from(k % 2);
        let y = 31.6 + f32::from(k / 2);
        let id = spawn(&mut world, WORKER, owner, x, y);
        inside.push(id);
    }
    let holder = spawn(&mut world, SOLDIER, RED, 33.2, 32.0);
    order(&mut world, holder, UnitOrder::HoldPosition);
    steps(&mut world, 1);
    let post = position(&world, holder);
    assert!(cast(&mut world, sentry, 32.0, 32.0));
    for _ in 0..20 {
        let before: Vec<_> = inside.iter().map(|&id| position(&world, id)).collect();
        steps(&mut world, 1);
        for (&id, (x, y)) in inside.iter().zip(before) {
            let (nx, ny) = position(&world, id);
            assert!((nx - x).hypot(ny - y) < 0.8, "pushed, not thrown");
        }
    }
    for &id in &inside {
        let gap = gap(&world, id, (32.0, 32.0));
        assert!(gap > -0.001, "{gap} {:?}", position(&world, id));
    }
    assert_eq!(position(&world, holder), post, "Hold Position holds");
}

#[test]
fn a_unit_without_room_stays_and_leaves_when_the_field_ends() {
    let mut map = flat();
    // A dead end one cell wide, open to the south, its end at row 40.
    for y in 30..50 {
        for x in 20..44 {
            if x != 32 || y >= 40 {
                map.cell_mut(x, y).expect("on the map").flags = CellFlags::empty();
            }
        }
    }
    let mut world = world(map);
    let sentry = caster(&mut world, BLUE, 32.5, 28.0, 1);
    let caught = spawn(&mut world, SOLDIER, RED, 32.5, 39.5);
    order(&mut world, caught, UnitOrder::HoldPosition);
    steps(&mut world, 1);
    walk(&mut world, caught, 32.5, 33.0);
    // The caster stands out of reach of the end; the field covers the way out from 34.6 to 38.4.
    assert!(cast(&mut world, sentry, 32.5, 36.5));
    for _ in 0..LIFETIME - 2 {
        steps(&mut world, 1);
        let (x, y) = position(&world, caught);
        assert!(
            (x - 32.5).abs() < 0.3 && (38.3..40.0).contains(&y),
            "{x} {y}"
        );
    }
    steps(&mut world, 120);
    assert!(
        distance(&world, caught, (32.5, 33.0)) < 0.5,
        "the order held"
    );
}

#[test]
fn massive_units_break_it_and_are_not_slowed() {
    let run = |field: bool| {
        let mut world = world(flat());
        let sentry = caster(&mut world, BLUE, 32.0, 24.0, 1);
        let beast = spawn(&mut world, MASSIVE, BLUE, 24.0, 32.0);
        assert!(!field || cast(&mut world, sentry, 32.0, 32.0));
        walk(&mut world, beast, 40.0, 32.0);
        let broken = (0..LIFETIME - 20).find(|_| {
            steps(&mut world, 1);
            fields(&world) == 0
        });
        steps(&mut world, 5);
        (broken, world, beast)
    };
    let (broken, with, beast) = run(true);
    assert!(
        broken.is_some_and(|tick| tick > 5),
        "at its touch: {broken:?}"
    );
    let mut without = run(false).1;
    while without.current_tick < with.current_tick {
        steps(&mut without, 1);
    }
    let (a, b) = (position(&with, beast), position(&without, beast));
    assert!((a.0 - b.0).hypot(a.1 - b.1) < 0.01, "{a:?} {b:?}");
}

#[test]
fn a_field_cast_on_a_massive_unit_breaks_at_once_and_flyers_ignore_it() {
    let mut world = world(flat());
    let sentry = caster(&mut world, BLUE, 32.0, 24.0, 2);
    let bat = spawn(&mut world, FLYER, RED, 28.0, 32.0);
    assert!(cast(&mut world, sentry, 32.0, 32.0));
    walk(&mut world, bat, 36.0, 32.0);
    let mut nearest = f64::MAX;
    for _ in 0..80 {
        steps(&mut world, 1);
        nearest = nearest.min(distance(&world, bat, (32.0, 32.0)));
    }
    assert!(nearest < 0.5, "straight over it");
    assert_eq!(fields(&world), 1);
    spawn(&mut world, MASSIVE, RED, 26.0, 28.0);
    assert!(cast(&mut world, sentry, 26.0, 28.0));
    steps(&mut world, 1);
    assert_eq!(fields(&world), 1, "only the first still stands");
}

#[test]
fn a_burrowed_unit_passes_under_it() {
    let mut world = world(flat());
    let sentry = caster(&mut world, BLUE, 32.0, 24.0, 1);
    let shaman = spawn(&mut world, "mycelium_shaman", RED, 28.0, 32.0);
    let kind = world.entities[&shaman].unit_type_id;
    let mode = world
        .catalog
        .get(kind)
        .expect("registered")
        .capabilities
        .modes
        .iter()
        .find(|mode| mode.burrowed)
        .expect("the Infestor analogue burrows")
        .mode_name
        .clone();
    world.entities.get_mut(&shaman).expect("alive").active_mode = Some(mode);
    assert!(cast(&mut world, sentry, 32.0, 32.0));
    walk(&mut world, shaman, 36.0, 32.0);
    let mut nearest = f64::MAX;
    for _ in 0..150 {
        steps(&mut world, 1);
        nearest = nearest.min(distance(&world, shaman, (32.0, 32.0)));
    }
    assert!(nearest < 0.3, "straight under it: {nearest}");
}

#[test]
fn overlapping_fields_are_one_wall_that_is_walked_round() {
    let mut world = world(flat());
    let sentry = caster(&mut world, BLUE, 32.0, 32.0, 4);
    let walker = spawn(&mut world, SOLDIER, RED, 30.0, 40.0);
    let centres = [(35.0, 29.5), (35.0, 32.0), (35.0, 34.5)];
    for (x, y) in centres {
        assert!(cast(&mut world, sentry, x, y));
    }
    walk(&mut world, walker, 40.0, 32.0);
    for _ in 0..LIFETIME - 5 {
        steps(&mut world, 1);
        for centre in centres {
            assert!(gap(&world, walker, centre) > -0.001);
        }
    }
    assert!(distance(&world, walker, (40.0, 32.0)) < 0.5);
}

/// Eight blue workers walk to a goal just up the ramp that one field shuts: they stand below it,
/// none gives its order up, and all arrive once it has ended.
#[test]
fn orders_outlive_a_shut_ramp_even_with_the_goal_just_behind_it() {
    let mut world = world(ramp_map());
    let sentry = caster(&mut world, RED, 37.0, 35.0, 1);
    let squad: Vec<_> = (0..8_u8)
        .map(|k| {
            let (x, y) = (f32::from(k % 4), f32::from(k / 4));
            let id = spawn(&mut world, WORKER, BLUE, 30.0 + x, 22.0 + y);
            world.entities.get_mut(&id).expect("alive").is_invulnerable = true;
            id
        })
        .collect();
    assert!(cast(&mut world, sentry, RAMP.0, RAMP.1));
    step_with(
        &mut world,
        vec![PlayerCommand {
            player_id: BLUE,
            entities: squad.clone(),
            order: UnitOrder::Move {
                target: at(32.0, 34.0),
            },
            queue: false,
        }],
    );
    for _ in 0..LIFETIME - 5 {
        steps(&mut world, 1);
        for &id in &squad {
            assert!(position(&world, id).1 < 30.5, "nobody is through");
        }
    }
    for &id in &squad {
        let front = world.entities[&id].order_queue.front();
        assert!(matches!(front, Some(UnitOrder::Move { .. })), "{front:?}");
    }
    steps(&mut world, 200);
    for &id in &squad {
        assert!(position(&world, id).1 > 32.0, "{:?}", position(&world, id));
    }
}

/// Two fields one after the other shut the ramp for longer than a move's patience (250 ticks
/// without progress). A column that comes round the corner of the wall stands before it: the
/// first units at the field, the rest behind them, with neither the field on the straight line to
/// their goal nor within sight along their route. All keep their order and go up when it ends.
#[test]
fn a_queue_round_the_corner_outwaits_two_fields() {
    let mut world = world(ramp_map());
    let sentry = caster(&mut world, RED, 37.0, 35.0, 2);
    let column: Vec<_> = (0..18_u8)
        .map(|k| {
            let (x, y) = (f32::from(k % 6), f32::from(k / 6));
            let id = spawn(&mut world, WORKER, BLUE, 18.0 + x, 26.0 + y);
            world.entities.get_mut(&id).expect("alive").is_invulnerable = true;
            id
        })
        .collect();
    assert!(cast(&mut world, sentry, RAMP.0, RAMP.1));
    step_with(
        &mut world,
        vec![PlayerCommand {
            player_id: BLUE,
            entities: column.clone(),
            order: UnitOrder::Move {
                target: at(32.0, 40.0),
            },
            queue: false,
        }],
    );
    steps(&mut world, LIFETIME - 10);
    assert!(cast(&mut world, sentry, RAMP.0, RAMP.1), "the second field");
    for _ in 0..LIFETIME - 5 {
        steps(&mut world, 1);
        for &id in &column {
            assert!(position(&world, id).1 < 30.5, "nobody is through");
        }
    }
    for &id in &column {
        let front = world.entities[&id].order_queue.front();
        assert!(matches!(front, Some(UnitOrder::Move { .. })), "{front:?}");
    }
    steps(&mut world, 400);
    for &id in &column {
        assert!(position(&world, id).1 > 32.0, "{:?}", position(&world, id));
    }
}

/// A field neither refuses nor harms a structure on its ground, and a builder it shuts out from
/// its site keeps the order and builds when the way is open.
#[test]
fn a_builder_builds_under_a_field_and_waits_for_one_in_its_way() {
    for (field, site_y, waits) in [((32.0, 26.0), 25, false), (RAMP, 36, true)] {
        let mut world = world(ramp_map());
        let sentry = caster(&mut world, RED, 38.0, 33.0, 1);
        let builder = spawn(&mut world, WORKER, BLUE, 26.0, 26.0);
        world
            .entities
            .get_mut(&builder)
            .expect("alive")
            .is_invulnerable = true;
        world.player_resources[PlayerSlot::ALL[0]].minerals = 1_000;
        let pylon = world
            .catalog
            .id_by_slug(PYLON)
            .expect("a shipped structure");
        assert!(cast(&mut world, sentry, field.0, field.1));
        step_with(
            &mut world,
            vec![PlayerCommand {
                player_id: BLUE,
                entities: vec![builder],
                order: UnitOrder::Build {
                    structure_type: pylon,
                    cell_x: 31,
                    cell_y: site_y,
                },
                queue: false,
            }],
        );
        let laid = (1..LIFETIME + 200).find(|_| {
            steps(&mut world, 1);
            world.entities.values().any(|e| e.unit_type_id == pylon)
        });
        let laid = laid.expect("the order holds until the structure stands");
        assert_eq!(laid > LIFETIME, waits, "laid on tick {laid}");
    }
}

/// A worker on its way to a mineral field passes through units, not through a field.
#[test]
fn a_mining_worker_goes_round_a_field() {
    let half = SimScalar::HALF;
    let node = ResourceNode {
        pos: SimVec2::new(
            SimScalar::from_i32(40) + half,
            SimScalar::from_i32(32) + half,
        ),
        kind: ResourceKind::Mineral,
        remaining: 1_000,
        cell: (40, 32),
        placed: None,
    };
    let cells = vec![MapCell::default_ground(CliffLevel(0)); 64 * 64];
    let map = GameMap::from_cells(64, 64, cells, vec![node], Vec::new()).expect("a flat map");
    let mut world = world(map);
    let sentry = caster(&mut world, BLUE, 34.0, 25.0, 1);
    let worker = spawn(&mut world, WORKER, BLUE, 28.0, 32.5);
    assert!(cast(&mut world, sentry, 34.0, 32.5));
    order(
        &mut world,
        worker,
        UnitOrder::Harvest {
            target: ResourceNodeId(0),
        },
    );
    let there = (0..LIFETIME - 60).find(|_| {
        steps(&mut world, 1);
        assert!(gap(&world, worker, (34.0, 32.5)) > -0.001);
        position(&world, worker).0 > 38.0
    });
    assert!(there.is_some(), "at {:?}", position(&world, worker));
}

/// A melee unit ordered on a target behind a shut ramp keeps after it and strikes once it opens.
#[test]
fn a_chaser_whose_way_is_shut_waits_and_strikes_after() {
    let mut world = world(ramp_map());
    let sentry = caster(&mut world, RED, 40.0, 33.0, 1);
    let prey = spawn(&mut world, WORKER, RED, 32.0, 35.0);
    let chaser = spawn(&mut world, "psi_grey", BLUE, 32.0, 24.0);
    world
        .entities
        .get_mut(&chaser)
        .expect("alive")
        .is_invulnerable = true;
    let whole = world.entities[&prey].shields;
    assert!(cast(&mut world, sentry, RAMP.0, RAMP.1));
    order(&mut world, chaser, UnitOrder::attack(prey));
    steps(&mut world, LIFETIME - 5);
    assert!(position(&world, chaser).1 < 29.0);
    let front = world.entities[&chaser].order_queue.front();
    assert!(
        matches!(front, Some(UnitOrder::AttackTarget { .. })),
        "{front:?}"
    );
    steps(&mut world, 100);
    let hurt = world.entities.get(&prey).is_none_or(|e| e.shields < whole);
    assert!(hurt, "chaser at {:?}", position(&world, chaser));
}

/// The fight on the ramp: sixteen blue soldiers attack up it, red shuts it when half are through.
struct Fight {
    world: SimWorld,
    army: Vec<EntityId>,
    sentry: EntityId,
}

fn fight() -> Fight {
    let mut world = world(ramp_map());
    let sentry = caster(&mut world, RED, 38.0, 37.0, 1);
    for k in 0..4_u8 {
        let id = spawn(
            &mut world,
            "tripod_annihilator",
            RED,
            26.0 + 4.0 * f32::from(k),
            47.0,
        );
        order(&mut world, id, UnitOrder::HoldPosition);
    }
    let army: Vec<_> = (0..16_u8)
        .map(|k| {
            let (x, y) = (f32::from(k % 4), f32::from(k / 4));
            spawn(&mut world, SOLDIER, BLUE, 30.0 + x, 18.0 + y)
        })
        .collect();
    step_with(
        &mut world,
        vec![PlayerCommand {
            player_id: BLUE,
            entities: army.clone(),
            order: UnitOrder::AttackMove {
                target: at(32.0, 58.0),
            },
            queue: false,
        }],
    );
    Fight {
        world,
        army,
        sentry,
    }
}

impl Fight {
    /// The living soldiers above and below the middle of the ramp.
    fn halves(&self) -> (Vec<EntityId>, Vec<EntityId>) {
        let living = self.army.iter().copied();
        living
            .filter(|id| {
                self.world
                    .entities
                    .get(id)
                    .is_some_and(sim_core::Entity::is_alive)
            })
            .partition(|&id| position(&self.world, id).1 > f64::from(RAMP.1))
    }

    /// Plays to the cast, the field's life and `after` ticks more; the checksum of every tick.
    fn play(&mut self, after: u32) -> Vec<u64> {
        let mut sums = Vec::new();
        for _ in 0..600 {
            steps(&mut self.world, 1);
            sums.push(self.world.compute_checksum());
            let (above, below) = self.halves();
            if above.len() >= 8 {
                assert!(!below.is_empty(), "the field comes in time");
                break;
            }
        }
        assert!(cast(&mut self.world, self.sentry, RAMP.0, RAMP.1));
        steps(&mut self.world, 12);
        let (above, below) = self.halves();
        assert!(!above.is_empty() && !below.is_empty(), "split");
        for _ in 12..LIFETIME - 1 {
            steps(&mut self.world, 1);
            sums.push(self.world.compute_checksum());
            let (up, down) = self.halves();
            assert!(up.iter().all(|id| above.contains(id)), "nobody gets up");
            assert!(down.iter().all(|id| below.contains(id)), "nor down");
        }
        for _ in 0..after {
            steps(&mut self.world, 1);
            sums.push(self.world.compute_checksum());
        }
        sums
    }
}

#[test]
fn a_ramp_shut_in_a_fight_splits_an_army_that_joins_again_after() {
    let mut fight = fight();
    // Neither side dies out: this is about where they go.
    for entity in fight.world.entities.values_mut() {
        entity.is_invulnerable = true;
    }
    fight.play(200);
    let (above, below) = fight.halves();
    assert!(below.is_empty(), "{} still below", below.len());
    assert_eq!(above.len(), 16);
}

#[test]
fn two_equal_runs_agree_on_every_tick() {
    assert_eq!(fight().play(60), fight().play(60));
}
