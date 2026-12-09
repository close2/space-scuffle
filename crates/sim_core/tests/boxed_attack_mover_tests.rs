//! # Integration Test: A Boxed Attack-Mover Beside Terrain Does Not Rock (B-304, `D-B304′`)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 22 (§26) found, in the
//! showcase's assault on player 1's base, an attack-mover that rocked for 390 ticks behind three
//! friends firing at a structure (B-304). Amendment 24 (§28) traced the swap to an edge the polar
//! horizon cannot judge: the clockwise edge of the walker's free arc is tangent to the first
//! shooter, which stands 0.92 from the mineral block, so the walker cannot pass between them
//! (it needs the sum of the shooter's collision radius and its own collision and terrain radii),
//! and the view, which has no depth, does not see the block inside the shooter's shadow. Rule
//! `D-B304′` (§28.4) does not take an allied edge whose passage terrain shuts. This file is §28.7
//! test 7, Amendment 22's §26.7 test 6 restated to that rule: the scene distilled from the
//! showcase at tick 946 (`d4eafcc4`), played through the public world API.
//!
//! The scene: four armed walkers of one player on open ground, a dome structure of the other
//! player whose centre is (55.5, 55.5), and four blocked cells south-east of the walkers that
//! stand for the mineral fields at (49, 50), (50, 50), (50, 49) and (51, 49), leaving a pocket
//! south of the first shooter that no body can pass. Two walkers attack the structure from their
//! showcase firing spots; the other two attack-move to (52.5, 52.5) from where the showcase's #6
//! and #8 stood. Three firing places are open, so the fourth walker has nowhere to go and should
//! wait behind the others.
//!
//! The measure is §26.7's, unchanged: over 200 ticks after the third walker first releases its
//! weapon, the fourth walker's walked distance is at most twice its net displacement plus one body
//! diameter.
//!
//! # Invariants
//! - No shipped archetype is named (C5): the walker is the lowest-id armed mobile ground
//!   archetype of body radius 3/8 whose ground reach covers the structure from every firing spot;
//!   the structure is the lowest-id dome of a 5 × 5 footprint.
//! - Positions are converted to `f64` for measurement only.

#![allow(clippy::expect_used, clippy::panic, clippy::cast_precision_loss)]

use sim_core::entity::WeaponPhase;
use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder, UnitTypeId,
};

/// Ticks measured after the third walker's first weapon release (§28.7 test 7).
const MEASURED_TICKS: u32 = 200;

/// Ticks the scene may take before the third walker first fires; the showcase's took 67.
const SETTLE_LIMIT: u32 = 400;

/// The showcase's positions at tick 946 (`d4eafcc4`), world units: the first and second shooters
/// (#4, #9), standing in their weapon bands of the structure, then the two attack-movers (#6, #8).
const SHOOTERS: [(f64, f64); 2] = [(48.324, 51.895), (47.967, 52.598)];

/// The two attack-movers' positions (#6, #8), world units.
const MOVERS: [(f64, f64); 2] = [(47.262, 52.338), (47.451, 51.612)];

/// The attack-move goal of the showcase's player 0, world units.
const GOAL: (f64, f64) = (52.5, 52.5);

/// The firing spot nearest the structure's edge that a walker must reach: the showcase's #6 fired
/// from (47.69, 53.42), 8.08 from the structure's centre.
const FARTHEST_FIRING_SPOT: f64 = 8.09;

/// The walkers' body diameter, world units (radius 3/8).
const DIAMETER: f64 = 0.75;

/// The cells blocked for the mineral fields south-east of the walkers.
const BLOCKED: [(u32, u32); 4] = [(49, 50), (50, 50), (50, 49), (51, 49)];

/// The structure's lower-left footprint cell; a 5 × 5 footprint there is centred on (55.5, 55.5).
const STRUCTURE_CELL: (u32, u32) = (53, 53);

fn at((x, y): (f64, f64)) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn xy(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The lowest-id dome structure of a 5 × 5 footprint and its engine radius.
fn structure(world: &SimWorld) -> (UnitTypeId, f64) {
    world
        .catalog
        .archetypes()
        .filter(|a| {
            matches!(
                a.shape,
                ShapeKind::BuildingDome {
                    footprint_w: 5,
                    footprint_h: 5,
                    ..
                }
            )
        })
        .min_by_key(|a| a.unit_type_id)
        .map(|a| (a.unit_type_id, f64::from(a.collision_radius.to_f32())))
        .expect("invariant: the shipped catalog has a 5 x 5 dome structure")
}

/// The lowest-id armed mobile ground archetype of body radius 3/8 that strikes ground from range
/// and whose reach against a structure of radius `target_radius` covers
/// [`FARTHEST_FIRING_SPOT`].
fn walker_kind(world: &SimWorld, target_radius: f64) -> UnitTypeId {
    let body = SimScalar::from_num(3) / SimScalar::from_num(8);
    world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .filter(|a| a.capabilities.harvester.is_none() && a.collision_radius == body)
        .filter(|a| {
            a.weapon_against(MoverType::Ground, None).is_some_and(|w| {
                let reach = f64::from((w.max_range + a.collision_radius).to_f32()) + target_radius;
                w.min_range == SimScalar::ZERO && reach >= FARTHEST_FIRING_SPOT
            })
        })
        .map(|a| a.unit_type_id)
        .min()
        .expect("invariant: a ranged ground archetype of radius 3/8 reaches the firing spots")
}

/// Builds §28.7 test 7's scene and returns the world, the structure and the four walkers in the
/// order shooters, then attack-movers.
fn scene() -> (SimWorld, EntityId, Vec<EntityId>) {
    let mut map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(1)))
        .expect("invariant: a 64 x 64 map builds");
    for (x, y) in BLOCKED {
        map.cell_mut(x, y).expect("invariant: on the map").flags = CellFlags::UNPASSABLE_CLIFF;
    }
    let mut world = sim_fixtures::world(map, 0xB304);
    let (dome, dome_radius) = structure(&world);
    let kind = walker_kind(&world, dome_radius);
    let target = world
        .spawn_structure(dome, PlayerId(1), STRUCTURE_CELL.0, STRUCTURE_CELL.1)
        .expect("invariant: the structure fits");
    let walkers: Vec<EntityId> = SHOOTERS
        .iter()
        .chain(&MOVERS)
        .map(|&p| {
            world
                .spawn_unit(kind, PlayerId(0), at(p))
                .expect("invariant: the walker fits")
        })
        .collect();
    (world, target, walkers)
}

/// The commands of tick 0: the shooters attack the structure, the movers attack-move past it.
fn orders(target: EntityId, walkers: &[EntityId]) -> Vec<PlayerCommand> {
    let (shooters, movers) = walkers.split_at(SHOOTERS.len());
    vec![
        PlayerCommand {
            player_id: PlayerId(0),
            entities: shooters.to_vec(),
            order: UnitOrder::attack(target),
            queue: false,
        },
        PlayerCommand {
            player_id: PlayerId(0),
            entities: movers.to_vec(),
            order: UnitOrder::AttackMove { target: at(GOAL) },
            queue: false,
        },
    ]
}

/// §28.7 test 7 (red before `D-B304′`: on `main` the fourth walker walked 16.69 for a net of
/// 0.23, §26.12): the walker that does not fire walks at most twice its net displacement plus one
/// body diameter over the 200 ticks after the third walker first fires.
#[test]
fn a_fourth_attack_mover_behind_three_firing_friends_does_not_rock() {
    let (mut world, target, walkers) = scene();
    let mut commands = orders(target, &walkers);
    let mut first_fire: Vec<Option<u32>> = vec![None; walkers.len()];
    let mut trail: Vec<Vec<(f64, f64)>> = vec![Vec::new(); walkers.len()];
    let mut third = None;
    for tick in 0..SETTLE_LIMIT + MEASURED_TICKS {
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: std::mem::take(&mut commands),
            state_checksum: None,
        });
        for (k, id) in walkers.iter().enumerate() {
            let unit = &world.entities[id];
            if first_fire[k].is_none() && matches!(unit.weapon_phase, WeaponPhase::Backswing { .. })
            {
                first_fire[k] = Some(tick);
            }
            trail[k].push(xy(unit.position));
        }
        if third.is_none() && first_fire.iter().flatten().count() >= 3 {
            third = Some(tick);
        }
        if third.is_some_and(|t| tick >= t + MEASURED_TICKS) {
            break;
        }
    }
    let from = third.expect("premise: three walkers fire within the settle limit") as usize;
    assert!(
        world.entities[&target].is_alive(),
        "premise: the structure stands throughout"
    );
    let fourth = first_fire
        .iter()
        .position(|fired| fired.is_none_or(|t| t as usize > from))
        .expect("premise: a fourth walker has not fired when the third does");
    let path = &trail[fourth][from..];
    let walked: f64 = path.windows(2).map(|w| dist(w[0], w[1])).sum();
    let net = dist(path[0], path[path.len() - 1]);
    assert!(
        walked <= 2.0 * net + DIAMETER,
        "walker {fourth} rocks: walked {walked:.2} for a net of {net:.2} over {} ticks from tick {from}",
        path.len() - 1
    );
}
