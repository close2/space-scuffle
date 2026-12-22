//! # Integration Test: a Pursuer Boxed Below a Cliff-Top Target Steps Round (B-296)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 16 (§20), rule `D-H7t`: under
//! `Horizon`, a body's shadow on a target's engagement ring is kept when the body stands on
//! ground connected to the ring slot nearest it, not to the target's centre. Before the rule a
//! ring centred over a plateau read wholly free to the ground units below it, so a ranged
//! pursuer behind two engaged partners, 0.11 closer together than its disc allows, was aimed
//! `Straight` at its bearing point between them and stood there, just out of reach, until the
//! fight ended (battle 41, seeds 4, 7, 16 and 20). §20.5 test 6 lives here; tests 1 to 5 and 7 are
//! the unit tests of `movement/frontier.rs`.
//!
//! The scene is battle 41's geometry written out by hand: an air unit holding over a plateau
//! (no ramp) 3 from its edge, two allied ranged attackers on the low ground at the edge of their
//! reach of it, and the pursuer touching both, behind the gap between them.
//!
//! # Invariants
//! - No unit is named: the archetypes are found by capability in the shipped catalog (C5), and
//!   registered as copies with a hundred times their life so the fight outlives the window.
//! - Fixed-point throughout; nothing is converted to a float.

use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The plateau's first column: every cell with x at or above it stands one cliff level up.
const PLATEAU: u32 = 24;

/// Ticks the scene is watched after the attack orders (§20.5 test 6).
const WINDOW: u32 = 150;

/// The registered stall classifier's `R` rule (§19.9): ticks with the target out of reach
/// within [`STAND_EPSILON_HUNDREDTHS`] of one point that count as standing.
const STAND_TICKS: u32 = 100;

/// The `R` rule's displacement bound, hundredths of a world unit (0.1).
const STAND_EPSILON_HUNDREDTHS: i32 = 10;

/// A ratio `num / den` in world units.
fn ratio(num: i32, den: i32) -> SimScalar {
    SimScalar::from_i32(num) / SimScalar::from_i32(den)
}

/// The Euclidean distance between `a` and `b`, world units.
fn dist(a: SimVec2, b: SimVec2) -> TestResult<SimScalar> {
    let (dx, dy) = (a.x - b.x, a.y - b.y);
    Ok((dx * dx + dy * dy).sqrt()?)
}

fn step(world: &mut SimWorld, tick: u32, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(tick),
        commands,
        state_checksum: None,
    });
}

/// A 48 × 48 map at cliff level 0 whose cells with x at or above [`PLATEAU`] stand at level 1.
fn plateau_map() -> Result<GameMap, sim_map::MapError> {
    let mut map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..48 {
        for x in PLATEAU..48 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    Ok(map)
}

/// Registers a copy of `arch` with a hundred times its life; returns the copy's identity.
fn register_sturdy(world: &mut SimWorld, arch: &UnitArchetype) -> UnitTypeId {
    let next = world
        .catalog
        .archetypes()
        .map(|a| a.unit_type_id.0)
        .max()
        .unwrap_or(0)
        + 1;
    let mut copy = arch.clone();
    copy.unit_type_id = UnitTypeId(next);
    copy.slug = format!("scratch_cliff_ring_{next}");
    copy.max_hp *= SimScalar::from_i32(100);
    world.catalog.register(copy);
    UnitTypeId(next)
}

/// Whether `arch` carries a ranged weapon of at least 4 against `mover`.
fn ranged_against(arch: &UnitArchetype, mover: MoverType) -> bool {
    arch.weapon_against(mover, None)
        .is_some_and(|w| !w.melee && w.max_range >= SimScalar::from_i32(4))
}

/// The scene: the world after its first tick, the pursuer, the target and the two partners,
/// and the pursuer's weapon reach of the target (range plus both radii), world units.
struct Scene {
    world: SimWorld,
    pursuer: EntityId,
    target: EntityId,
    partners: [EntityId; 2],
    reach: SimScalar,
    pair: SimScalar,
}

/// Builds battle 41's boxed stand (§20.1) round an air target holding over the plateau.
fn boxed_below_cliff_top_target() -> TestResult<Scene> {
    let mut world = sim_fixtures::horizon_world(plateau_map()?, 0xA16_0006);
    let hydra = world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && !a.is_detector()
                && ranged_against(a, MoverType::Air)
        })
        .min_by_key(|a| a.unit_type_id)
        .cloned()
        .ok_or("a ranged ground archetype that hits air")?;
    let flyer = world
        .catalog
        .archetypes()
        .filter(|a| {
            a.default_locomotion.mover_type == MoverType::Air
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && a.weapon_against(MoverType::Ground, None).is_some()
        })
        .min_by_key(|a| a.unit_type_id)
        .cloned()
        .ok_or("an armed air archetype")?;
    let range = hydra
        .weapon_against(MoverType::Air, None)
        .map(|w| w.max_range)
        .ok_or("invariant: the archetype was chosen for its weapon against air")?;
    let r = hydra.collision_radius;
    let reach = range + r + flyer.collision_radius;
    let hydra_kind = register_sturdy(&mut world, &hydra);
    let flyer_kind = register_sturdy(&mut world, &flyer);
    // Battle 41 (§20.1): the partners about 0.04 inside their reach, 0.11 closer together than
    // the pursuer's disc needs; the pursuer 0.24 beyond its reach, touching both.
    let at = SimVec2::new(SimScalar::from_i32(27), SimScalar::from_i32(24));
    let half_sep = (r * SimScalar::from_i32(4) - ratio(11, 100)) / SimScalar::from_i32(2);
    let d_p = reach - ratio(4, 100);
    let dx = (d_p * d_p - half_sep * half_sep).sqrt()?;
    let pursuer_at = SimVec2::new(at.x - reach - ratio(24, 100), at.y);
    let north = SimVec2::new(at.x - dx, at.y + half_sep);
    let south = SimVec2::new(at.x - dx, at.y - half_sep);
    let pair = r * SimScalar::from_i32(2);
    for partner in [north, south] {
        assert!(
            dist(partner, pursuer_at)? >= pair,
            "premise: the pursuer touches its partners without overlap"
        );
        assert!(
            partner.x + r < SimScalar::from_i32(i32::try_from(PLATEAU)?),
            "premise: the partners stand on the low ground"
        );
    }
    let target = world.spawn_unit(flyer_kind, PlayerId(1), at)?;
    let pursuer = world.spawn_unit(hydra_kind, PlayerId(0), pursuer_at)?;
    let partners = [
        world.spawn_unit(hydra_kind, PlayerId(0), north)?,
        world.spawn_unit(hydra_kind, PlayerId(0), south)?,
    ];
    step(
        &mut world,
        0,
        vec![PlayerCommand {
            player_id: PlayerId(1),
            entities: vec![target],
            order: UnitOrder::HoldPosition,
            queue: false,
        }],
    );
    Ok(Scene {
        world,
        pursuer,
        target,
        partners,
        reach,
        pair,
    })
}

/// Plan Amendment 16 §20.5 test 6 (`D-H7t`, red on `main`): a ranged pursuer boxed below a
/// cliff-top target between two engaged partners does not stand. Once the target has revealed
/// itself by striking, the partners and the pursuer are ordered to attack it; over the next
/// [`WINDOW`] ticks the pursuer never spends [`STAND_TICKS`] contiguous ticks with its target out
/// of reach within 0.1 of one point (the classifier's `R` rule), and is never aimed at a point
/// inside a partner's disc plus its own radius.
#[test]
fn a_ranged_pursuer_boxed_below_a_cliff_top_target_does_not_stand() -> TestResult {
    let mut scene = boxed_below_cliff_top_target()?;
    let mut tick = 1;
    while !scene.world.entities[&scene.target].is_attack_revealed_to(PlayerId(0)) {
        assert!(tick < 60, "premise: the target strikes and reveals itself");
        step(&mut scene.world, tick, Vec::new());
        tick += 1;
    }
    let mut attackers = vec![scene.pursuer];
    attackers.extend(scene.partners);
    step(
        &mut scene.world,
        tick,
        vec![PlayerCommand {
            player_id: PlayerId(0),
            entities: attackers,
            order: UnitOrder::AttackTarget {
                target: scene.target,
                origin: AttackOrigin::Explicit,
            },
            queue: false,
        }],
    );
    let epsilon = ratio(STAND_EPSILON_HUNDREDTHS, 100);
    let mut standing: Option<(SimVec2, u32)> = None;
    for t in tick + 1..=tick + WINDOW {
        step(&mut scene.world, t, Vec::new());
        let world = &scene.world;
        assert!(
            world.entities.contains_key(&scene.target)
                && world.entities.contains_key(&scene.pursuer),
            "premise: the target and the pursuer outlive the window"
        );
        let pursuer = &world.entities[&scene.pursuer];
        let target_at = world.entities[&scene.target].position;
        if dist(pursuer.position, target_at)? <= scene.reach {
            standing = None;
            continue;
        }
        if let Some(slot) = pursuer.movement.slot.filter(|s| s.target == scene.target) {
            for partner in scene.partners {
                let partner_at = world.entities[&partner].position;
                assert!(
                    dist(slot.point, partner_at)? >= scene.pair,
                    "tick {t}: the pursuer is aimed at {:?}, inside partner {partner:?}'s disc",
                    slot.point
                );
            }
        }
        standing = match standing {
            Some((from, since)) if dist(pursuer.position, from)? <= epsilon => {
                assert!(
                    t - since + 1 < STAND_TICKS,
                    "the pursuer stood out of reach at {from:?} from tick {since} to tick {t}"
                );
                Some((from, since))
            }
            _ => Some((pursuer.position, t)),
        };
    }
    Ok(())
}
