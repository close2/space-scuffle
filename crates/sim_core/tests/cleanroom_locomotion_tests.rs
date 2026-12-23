//! The clean-room pipeline's locomotion (plan `2026-12-20-cleanroom-movement` WP-C6, Amendments
//! 11 (c), 12 (a) and 13; plan `2026-12-19-lateral-acceleration-and-separation` T-5, T-6).
//!
//! # Responsibility
//! Pins, through the public world API:
//! - B-92's friction circle: a walker's own velocity never changes across its last direction of
//!   motion by more than its `lateral_acceleration` per tick, and the bound is inert where it
//!   does not bind (an unbounded walker and one with a lateral rate above any change walk the
//!   same path, bit for bit);
//! - acceleration and braking: a walker whose acceleration is below its speed gains at most its
//!   acceleration per tick, and stops at its goal without passing it;
//! - the `turn_before_move` gate: such a walker facing away from its goal turns in place before
//!   it steps, its hull turning at most its stationary rate per tick while it stands;
//! - the terrain / collision radius split (Amendment 11 (c)): through the harness's `t_mixed`
//!   scene, a big body takes a gap its terrain radius fits, exactly or with room to spare, and
//!   goes round one it does not (Amendment 17, B-414: exact fits pass).
//!
//! # How it fits
//! The pure limits are unit-tested in `movement/cleanroom/locomotion.rs` and the bound in
//! `movement/math.rs`; this file checks that the tick applies them. Test code names no unit:
//! archetypes are chosen from the loaded catalog by their data (charter §3.3).
//!
//! # Invariants
//! - Orders go through `PlayerCommand` only; archetype data is edited only to compare a rule
//!   with itself switched off.

use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, SimAngle, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
}

/// A flat 48 × 48 world.
fn world() -> TestResult<SimWorld> {
    let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    Ok(sim_fixtures::world(map, 0xC1EA_2006))
}

/// The ground archetype of the catalog that walks at least 0.1 per tick (no larva-slow body) and
/// satisfies `keep`, with the smallest `key` (lowest identity on a tie). Units spawn in their
/// default stance.
fn ground_walker(
    world: &SimWorld,
    keep: impl Fn(&UnitArchetype) -> bool,
    key: impl Fn(&UnitArchetype) -> SimScalar,
) -> TestResult<UnitArchetype> {
    Ok(world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed >= SimScalar::from_num(0.1)
                && keep(a)
        })
        .min_by_key(|a| (key(a), a.unit_type_id))
        .cloned()
        .ok_or("no archetype of that kind in the catalog")?)
}

fn step(world: &mut SimWorld, tick: u32, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
}

fn move_order(id: EntityId, to: SimVec2) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![id],
        order: UnitOrder::Move { target: to },
        queue: false,
    }
}

/// Plays `id` through a move east and, from tick `turn_at`, a move north; returns its position
/// and own velocity after every tick.
fn l_shaped_walk(
    world: &mut SimWorld,
    id: EntityId,
    turn_at: u32,
    ticks: u32,
) -> Vec<(SimVec2, SimVec2)> {
    let mut trace = Vec::new();
    for t in 0..ticks {
        let commands = match t {
            0 => vec![move_order(id, at(40, 8))],
            t if t == turn_at => vec![move_order(id, at(20, 40))],
            _ => Vec::new(),
        };
        step(world, t, commands);
        if let Some(entity) = world.entities.get(&id) {
            trace.push((entity.position, entity.own_velocity));
        }
    }
    trace
}

/// The change from `before` to `after` across `before`'s direction, world units per tick.
fn lateral_change(before: SimVec2, after: SimVec2) -> f64 {
    let (bx, by) = (before.x.to_f64(), before.y.to_f64());
    let (ax, ay) = (after.x.to_f64(), after.y.to_f64());
    let length = bx.hypot(by);
    if length < 1e-9 {
        return 0.0;
    }
    ((ax - bx) * -by + (ay - by) * bx).abs() / length
}

/// T-5 of plan `2026-12-19-lateral-acceleration-and-separation` under `Cleanroom`: the walker
/// the bound binds most (smallest lateral rate against its speed) turns a corner with every
/// change across its motion within its rate, and still arrives.
#[test]
fn the_lateral_rate_bounds_every_turn_and_the_walker_still_arrives() -> TestResult {
    let mut world = world()?;
    let arch = ground_walker(
        &world,
        |a| a.default_locomotion.lateral_acceleration.is_some(),
        |a| {
            let lateral = a
                .default_locomotion
                .lateral_acceleration
                .unwrap_or(SimScalar::MAX);
            lateral
                .checked_div(a.default_locomotion.max_speed)
                .unwrap_or(SimScalar::MAX)
        },
    )?;
    let lateral = arch
        .default_locomotion
        .lateral_acceleration
        .ok_or("chosen for its lateral rate")?
        .to_f64();
    let id = world.spawn_unit(arch.unit_type_id, PlayerId(0), at(8, 8))?;
    let trace = l_shaped_walk(&mut world, id, 40, 600);
    let mut bound = 0;
    for pair in trace.windows(2) {
        let change = lateral_change(pair[0].1, pair[1].1);
        assert!(change <= lateral + 1e-6, "{change} > {lateral}");
        if change > lateral - 1e-6 {
            bound += 1;
        }
    }
    assert!(bound > 0, "the corner binds the rate at least once");
    let entity = world.entities.get(&id).ok_or("alive")?;
    assert!(entity.order_queue.is_empty(), "arrived and ended its order");
    assert!((entity.position - at(20, 40)).length() < SimScalar::from_i32(1));
    Ok(())
}

/// T-5's inertness: where the bound cannot bind (no rate, or a rate above any change), the walk
/// is the same bit for bit.
#[test]
fn a_lateral_rate_that_never_binds_leaves_the_walk_unchanged() -> TestResult {
    let probe = world()?;
    let arch = ground_walker(&probe, |_| true, |a| a.collision_radius)?;
    let mut traces = Vec::new();
    for lateral in [None, Some(SimScalar::from_i32(10))] {
        let mut world = world()?;
        world
            .catalog
            .get_mut(arch.unit_type_id)?
            .default_locomotion
            .lateral_acceleration = lateral;
        let id = world.spawn_unit(arch.unit_type_id, PlayerId(0), at(8, 8))?;
        traces.push(l_shaped_walk(&mut world, id, 40, 300));
    }
    assert_eq!(traces[0], traces[1]);
    Ok(())
}

/// Acceleration below the speed (5.0.14 workers): the speed grows by at most the acceleration
/// per tick, and braking stops the walker at its goal without passing it.
#[test]
fn a_slow_accelerating_walker_speeds_up_gradually_and_brakes_onto_its_goal() -> TestResult {
    let mut world = world()?;
    let arch = ground_walker(
        &world,
        |a| a.default_locomotion.acceleration < a.default_locomotion.max_speed,
        |a| a.default_locomotion.acceleration,
    )?;
    let acceleration = arch.default_locomotion.acceleration.to_f64();
    let id = world.spawn_unit(arch.unit_type_id, PlayerId(0), at(8, 20))?;
    let goal = at(30, 20);
    let mut previous = 0.0;
    let mut farthest = 0.0_f64;
    for t in 0..800 {
        let commands = if t == 0 {
            vec![move_order(id, goal)]
        } else {
            Vec::new()
        };
        step(&mut world, t, commands);
        let entity = world.entities.get(&id).ok_or("alive")?;
        let speed = entity.own_velocity.length().to_f64();
        assert!(
            speed <= previous + acceleration + 1e-6,
            "tick {t}: {previous} -> {speed}"
        );
        previous = speed;
        farthest = farthest.max(entity.position.x.to_f64());
    }
    let entity = world.entities.get(&id).ok_or("alive")?;
    assert!(entity.order_queue.is_empty(), "arrived and ended its order");
    assert!(
        farthest <= 30.0 + 0.1,
        "it never passes its goal: {farthest}"
    );
    Ok(())
}

/// The `turn_before_move` gate: a walker that faces away from its goal stands and turns before
/// its first step, its hull turning at most its stationary rate on a tick it stands.
#[test]
fn a_turn_before_move_walker_turns_in_place_before_it_steps() -> TestResult {
    let mut world = world()?;
    let arch = ground_walker(
        &world,
        |a| a.default_locomotion.turn_before_move,
        |a| SimScalar::from_i32(i32::from(a.default_locomotion.turn_rate.raw())),
    )?;
    let id = world.spawn_unit(arch.unit_type_id, PlayerId(0), at(24, 24))?;
    // Facing west, ordered east.
    world.entities.get_mut(&id).ok_or("spawned")?.heading =
        SimAngle::atan2(SimScalar::ZERO, -SimScalar::ONE);
    let start = at(24, 24);
    let stationary = arch.default_locomotion.stationary_turn_rate.raw();
    let rate = arch.default_locomotion.turn_rate.raw();
    let mut stood = 0;
    let mut heading = world.entities.get(&id).ok_or("spawned")?.heading;
    for t in 0..60 {
        let commands = if t == 0 {
            vec![move_order(id, at(40, 24))]
        } else {
            Vec::new()
        };
        step(&mut world, t, commands);
        let entity = world.entities.get(&id).ok_or("alive")?;
        let turned = heading.diff(entity.heading).unsigned_abs();
        if entity.position == start {
            stood += 1;
            assert!(turned <= stationary, "tick {t}: turned {turned} standing");
        } else {
            assert!(turned <= rate.max(stationary), "tick {t}: turned {turned}");
        }
        heading = entity.heading;
    }
    assert!(stood >= 2, "it stood to turn first ({stood} ticks)");
    let entity = world.entities.get(&id).ok_or("alive")?;
    assert!(entity.position.x > start.x, "then it walked east");
    Ok(())
}

/// Amendment 11 (c) in Rust (Amendment 13 (b), W-6): in `t_mixed`, a big body whose terrain
/// radius fits the gap takes it, and one whose terrain radius exceeds the gap's half-width goes
/// round; all arrive. The scene's walls lie on quarter cells, so the gaps 1.4, 1.8 and 1.0 are
/// 1.5, 2.0 and 1.0 wide. `hulk75` at 1.4 (0.75 of 0.75) and `brute` at 1.8 (1.0 of 1.0) are
/// exact fits: they pass (Amendment 17, B-414, whose bodies stood in the gap before the
/// standoff yield).
#[test]
fn big_bodies_take_the_gaps_their_terrain_radius_fits() -> TestResult {
    use sim_fixtures::harness::cleanroom::run_set;
    use sim_fixtures::harness::cleanroom::scenes::Params;
    let options = sim_fixtures::harness::RunOptions::default();
    let case = |gap: f64, big: &str| ("t_mixed", Params::none().num("gap", gap).text("big", big));
    let cases = [
        case(1.4, "hulk50"),
        case(1.8, "hulk75"),
        case(1.4, "brute"),
        case(1.0, "hulk75"),
        case(1.4, "hulk75"),
        case(1.8, "brute"),
    ];
    let results = run_set(&cases, 2, &options)?;
    let went_round: Vec<f64> = results
        .iter()
        .map(|r| r.check("bigWentAround").unwrap_or(f64::NAN))
        .collect();
    assert_eq!(went_round, [0.0, 0.0, 4.0, 4.0, 0.0, 0.0]);
    for r in &results {
        assert_eq!(r.text("small"), Some("10/10"), "{}", r.line());
        assert_eq!(r.text("big"), Some("4/4"), "{}", r.line());
    }
    Ok(())
}

/// A Q32.32 value as `f64`, for tolerance comparisons only.
trait ToF64 {
    fn to_f64(self) -> f64;
}

impl ToF64 for SimScalar {
    #[expect(clippy::cast_precision_loss, reason = "test tolerance arithmetic")]
    fn to_f64(self) -> f64 {
        self.raw() as f64 / 4_294_967_296.0
    }
}

/// A walker of slow deceleration finds a comrade standing on its goal and stops behind it: from
/// its running speed it brakes like at any other stop, never by more than its deceleration a tick.
#[test]
fn a_walker_that_steering_stops_glides_to_rest() -> TestResult {
    let mut world = world()?;
    let walker = ground_walker(
        &world,
        |a| {
            a.default_locomotion.deceleration
                < a.default_locomotion.max_speed / SimScalar::from_i32(8)
        },
        |a| a.default_locomotion.deceleration,
    )?;
    let deceleration = walker.default_locomotion.deceleration;
    let id = world.spawn_unit(walker.unit_type_id, PlayerId(0), at(8, 20))?;
    world.spawn_unit(walker.unit_type_id, PlayerId(0), at(30, 20))?;
    let mut speed = SimScalar::ZERO;
    let mut fastest = SimScalar::ZERO;
    for t in 0..400 {
        let orders = if t == 0 {
            vec![move_order(id, at(30, 20))]
        } else {
            Vec::new()
        };
        step(&mut world, t, orders);
        let now = world
            .entities
            .get(&id)
            .ok_or("walker")?
            .own_velocity
            .length();
        // One part in a thousand for the square roots of the two speeds.
        let most = deceleration + deceleration / SimScalar::from_i32(1000);
        assert!(speed - now <= most, "tick {t}: {speed:?} to {now:?}");
        speed = now;
        fastest = fastest.max(now);
    }
    assert!(fastest > deceleration * SimScalar::from_i32(4), "it ran");
    assert_eq!(speed, SimScalar::ZERO, "it came to rest");
    Ok(())
}
