//! Permanent cloak, end to end (plan `2026-12-09-permanent-cloak-and-thor-modes` WP1, P-1 to
//! P-3).
//!
//! # Responsibility
//! Proves on the shipped catalog, loaded as the game loads it, that a unit whose archetype is
//! `permanently_cloaked` (5.0.14's unit flag `Cloaked`: the Dark Templar and the Observer) is
//! concealed for its whole life at no cost:
//! - P-1: from its first tick, whether it is spawned, trained at a Gateway analogue or warped in
//!   at a Warp Gate analogue, with no energy spent and no switch.
//! - P-2: an enemy without detection never acquires it, and an attack order at it lands no hit;
//!   an enemy detector within its radius makes it a normal target; an area strike damages it
//!   undetected.
//! - P-3: it stays concealed through Shadow Stride, through loading into and unloading from a
//!   transport, and is uncovered by a reveal status only for the status's duration.
//!
//! P-3's stance changes with a scratch stance and P-6's morph out of the flag are pinned by
//! `entity.rs`'s `permanent_cloak_tests`, and P-4's load refusals by `catalog/validation.rs`'s.
//!
//! # How it fits
//! Behaviour is reached through `SimWorld::step`, `PlayerCommand` and the public entity state;
//! the cloak is never set by hand. Rows are named by slug or found by their `StarCraft` II
//! analogue, as tests may (charter §3.3 binds production code).
//!
//! # Invariants
//! - No step raises a diagnostic.
//! - Positions are world units; an update is one tick.

#![allow(clippy::expect_used)]

use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, ModeDirection, PlayerCommand, PlayerId, PlayerSlot, SimScalar, SimVec2,
    Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The shipped Dark Templar analogue.
const DARK_TEMPLAR: &str = "shadow_visitor";
/// The shipped Observer analogue.
const OBSERVER: &str = "stealth_eye_orb";
/// The shipped Marine analogue.
const MARINE: &str = "pulse_bot";

/// Ticks after Fungal Growth's impact on which its reveal is gone (71.43 elapsed, so the 72nd;
/// `swarm` BehaviorData:839).
const FUNGAL_EXPIRY: u32 = 72;

fn world() -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    let mut world = sim_fixtures::world(map, 0x00C1_0A4B);
    for slot in PlayerSlot::ALL {
        let resources = &mut world.player_resources[slot];
        resources.minerals = 20_000;
        resources.gas = 20_000;
    }
    world
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The analogue of a row: the text of its `sc2_analogue` before any parenthesis.
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// The row whose analogue is `name`.
fn by_analogue(world: &SimWorld, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|archetype| analogue(archetype) == name)
        .ok_or_else(|| format!("an archetype with the analogue {name}"))?
        .unit_type_id)
}

/// Spawns a completed structure of the analogue `name` for `owner` with its corner on `cell`.
fn structure(
    world: &mut SimWorld,
    name: &str,
    owner: PlayerId,
    cell: (u32, u32),
) -> Result<EntityId, Box<dyn Error>> {
    let kind = by_analogue(world, name)?;
    Ok(world.spawn_structure(kind, owner, cell.0, cell.1)?)
}

/// Spawns the shipped unit `slug` for `owner` at `(x, y)`.
fn spawn(world: &mut SimWorld, slug: &str, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let kind = world.catalog.id_by_slug(slug).expect("a shipped unit");
    world
        .spawn_unit(kind, owner, at(x, y))
        .expect("invariant: a free spot")
}

/// Spawns `slug` for `owner` at `(x, y)` holding position, so it neither flees nor walks.
fn held(world: &mut SimWorld, slug: &str, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let id = spawn(world, slug, owner, x, y);
    world
        .entities
        .get_mut(&id)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

/// Steps one tick with `commands`; panics on a diagnostic.
fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn steps(world: &mut SimWorld, count: u32) {
    for _ in 0..count {
        step_with(world, Vec::new());
    }
}

/// Steps one tick in which `player` gives `order` to `entities`.
fn order(world: &mut SimWorld, player: PlayerId, entities: &[EntityId], order: UnitOrder) {
    step_with(
        world,
        vec![PlayerCommand {
            player_id: player,
            entities: entities.to_vec(),
            order,
            queue: false,
        }],
    );
}

/// Life plus shields of `id`, 0 once it is gone.
fn vitals(world: &SimWorld, id: EntityId) -> SimScalar {
    world
        .entities
        .get(&id)
        .map_or(SimScalar::ZERO, |e| e.hp + e.shields)
}

/// Whether `id` lives and is concealed from enemies without detection.
fn concealed(world: &SimWorld, id: EntityId) -> bool {
    world
        .entities
        .get(&id)
        .is_some_and(|unit| unit.is_cloaked && unit.is_concealed())
}

/// The ids of every live unit of `kind` owned by `owner`.
fn units_of(world: &SimWorld, kind: UnitTypeId, owner: PlayerId) -> Vec<EntityId> {
    world
        .entities
        .values()
        .filter(|unit| unit.unit_type_id == kind && unit.owner == owner)
        .map(|unit| unit.id)
        .collect()
}

/// A Nexus analogue for supply and a Pylon analogue for `BLUE`, with the Dark Shrine analogue
/// the Dark Templar analogue requires (B-297).
fn protoss_base(world: &mut SimWorld) -> TestResult {
    structure(world, "Nexus", BLUE, (2, 56))?;
    structure(world, "Pylon", BLUE, (20, 20))?;
    structure(world, "Dark Shrine", BLUE, (57, 2))?;
    Ok(())
}

/// P-1: a spawned unit of either shipped row is cloaked and concealed on its first tick, in its
/// default stance, at no energy.
#[test]
fn p1_a_spawned_unit_is_concealed_from_its_first_tick() {
    let mut world = world();
    for (slug, x) in [(DARK_TEMPLAR, 20.0), (OBSERVER, 40.0)] {
        let id = spawn(&mut world, slug, RED, x, 30.0);
        let unit = &world.entities[&id];
        let arch = world.catalog.get(unit.unit_type_id).expect("registered");
        assert!(arch.permanently_cloaked, "{slug}: the shipped row");
        assert!(concealed(&world, id), "{slug}: concealed at creation");
        assert_eq!(unit.active_mode, None, "{slug}: no switch");
        assert_eq!(unit.energy, arch.start_energy, "{slug}: no energy spent");
        steps(&mut world, 30);
        assert!(concealed(&world, id), "{slug}: still concealed");
    }
}

/// P-1: a Dark Templar analogue trained at a Gateway analogue is concealed on the tick it
/// leaves the gate.
#[test]
fn p1_a_trained_unit_is_concealed_from_its_first_tick() -> TestResult {
    let mut world = world();
    protoss_base(&mut world)?;
    let gateway = structure(&mut world, "Gateway", BLUE, (23, 19))?;
    steps(&mut world, 1);
    let product = by_analogue(&world, "Dark Templar")?;
    order(
        &mut world,
        BLUE,
        &[gateway],
        UnitOrder::Produce { unit_type: product },
    );
    let build = world.catalog.get(product)?.build_time_ticks;
    for _ in 0..build + 50 {
        steps(&mut world, 1);
        if let Some(&id) = units_of(&world, product, BLUE).first() {
            assert!(concealed(&world, id), "concealed on its first tick");
            return Ok(());
        }
    }
    Err("the Gateway analogue trains the Dark Templar analogue".into())
}

/// P-1 and B-339's default: a Dark Templar analogue warped in at a Warp Gate analogue is
/// concealed from the tick its entity exists, while it warps and once it completes.
#[test]
fn p1_a_warped_in_unit_is_concealed_from_its_first_tick() -> TestResult {
    let mut world = world();
    protoss_base(&mut world)?;
    let gate = structure(&mut world, "Warp Gate", BLUE, (23, 19))?;
    steps(&mut world, 1);
    let product = by_analogue(&world, "Dark Templar")?;
    let next = EntityId(world.next_entity_id);
    order(
        &mut world,
        BLUE,
        &[gate],
        UnitOrder::WarpIn {
            product,
            point: at(19.5, 16.5),
        },
    );
    let unit = world.entities.get(&next).ok_or("the warp-in admitted")?;
    assert_eq!(unit.unit_type_id, product);
    assert!(unit.is_warping());
    assert!(concealed(&world, next), "concealed while it warps");
    for _ in 0..400 {
        if !world.entities[&next].is_warping() {
            break;
        }
        steps(&mut world, 1);
    }
    assert!(!world.entities[&next].is_warping(), "the warp completes");
    assert!(concealed(&world, next), "concealed once warped in");
    Ok(())
}

/// P-2: Marine analogues without detection neither acquire a Dark Templar analogue in range
/// nor hit it under an attack order; once an Observer analogue of theirs comes within its
/// detection radius, they shoot it.
#[test]
fn p2_only_detection_makes_it_a_target() {
    let mut world = world();
    let hidden = held(&mut world, DARK_TEMPLAR, RED, 16.0, 20.0);
    let marines = [
        held(&mut world, MARINE, BLUE, 16.0, 24.0),
        held(&mut world, MARINE, BLUE, 20.0, 20.0),
    ];
    steps(&mut world, 2);
    let start = vitals(&world, hidden);
    steps(&mut world, 40);
    assert_eq!(vitals(&world, hidden), start, "unseen, unshot");
    for marine in marines {
        let unit = &world.entities[&marine];
        assert_ne!(unit.weapon_target, Some(hidden), "never acquired");
        assert_ne!(unit.current_target, Some(hidden), "never acquired");
    }
    order(
        &mut world,
        BLUE,
        &marines,
        UnitOrder::AttackTarget {
            target: hidden,
            origin: AttackOrigin::Explicit,
        },
    );
    steps(&mut world, 40);
    assert_eq!(
        vitals(&world, hidden),
        start,
        "an attack order lands no hit"
    );
    assert!(world
        .entities
        .values()
        .all(|unit| { unit.owner != BLUE || unit.weapon_target != Some(hidden) }));
    // An Observer analogue of blue's, 3 from the Dark Templar analogue: within its detection.
    held(&mut world, OBSERVER, BLUE, 16.0, 23.0);
    steps(&mut world, 60);
    assert!(
        vitals(&world, hidden) < start,
        "a detected Dark Templar analogue is a normal target"
    );
}

/// P-2: a sieged Siege Tank analogue's splash damages an undetected Dark Templar analogue beside
/// its target.
#[test]
fn p2_an_area_strike_damages_it_undetected() {
    let mut world = world();
    let tank = spawn(&mut world, "railgun_crawler", BLUE, 10.0, 10.0);
    order(
        &mut world,
        BLUE,
        &[tank],
        UnitOrder::SwitchMode {
            ability_index: 0,
            direction: ModeDirection::Enter,
            target: None,
        },
    );
    steps(&mut world, 80);
    assert!(world.entities[&tank].is_sieged, "premise: sieged");
    let target = held(&mut world, "rhino_beetle", RED, 18.0, 10.0);
    let hidden = held(&mut world, DARK_TEMPLAR, RED, 18.3, 10.0);
    let start = vitals(&world, hidden);
    order(
        &mut world,
        BLUE,
        &[tank],
        UnitOrder::AttackTarget {
            target,
            origin: AttackOrigin::Explicit,
        },
    );
    steps(&mut world, 40);
    assert!(concealed(&world, hidden), "still concealed");
    assert!(
        vitals(&world, hidden) < start,
        "splash reaches it undetected"
    );
}

/// P-3: Shadow Stride moves the Dark Templar analogue and leaves it concealed.
#[test]
fn p3_shadow_stride_keeps_the_cloak() -> TestResult {
    let mut world = world();
    world.research_upgrade(RED, "shadow_stride")?;
    let id = spawn(&mut world, DARK_TEMPLAR, RED, 20.0, 20.0);
    let arch = world.catalog.get(world.entities[&id].unit_type_id)?;
    let stride = arch
        .abilities
        .iter()
        .position(|ability| ability.name == "Shadow Stride")
        .ok_or("the Dark Templar analogue has Shadow Stride")?;
    let stride = u8::try_from(stride)?;
    assert!(world.execute_ability(id, stride, Some(at(25.0, 20.0)), None));
    steps(&mut world, 5);
    assert!(
        world.entities[&id].position.x > SimScalar::from_num(22),
        "it strode"
    );
    assert!(concealed(&world, id), "concealed after Shadow Stride");
    Ok(())
}

/// P-3: a Dark Templar analogue stays cloaked while housed in a Warp Prism analogue and leaves
/// it concealed.
#[test]
fn p3_a_transport_keeps_the_cloak() -> TestResult {
    let mut world = world();
    let prism = spawn(&mut world, "phase_prism_saucer", BLUE, 20.0, 20.0);
    let rider = spawn(&mut world, DARK_TEMPLAR, BLUE, 21.0, 20.0);
    world.try_load_unit_into_transport(rider, prism)?;
    assert_eq!(
        world.entities[&rider].transport_carrier(),
        Some(prism),
        "premise: loaded"
    );
    assert!(world.entities[&rider].is_cloaked, "cloaked while housed");
    steps(&mut world, 5);
    order(&mut world, BLUE, &[prism], UnitOrder::UnloadAll);
    for _ in 0..100 {
        if world.entities[&rider].transport_carrier().is_none() {
            break;
        }
        steps(&mut world, 1);
    }
    assert_eq!(world.entities[&rider].transport_carrier(), None, "unloaded");
    assert!(concealed(&world, rider), "concealed after unloading");
    Ok(())
}

/// P-3: Fungal Growth's reveal uncovers a Dark Templar analogue for the status's duration and
/// no longer; a Marine analogue without detection shoots it only meanwhile.
#[test]
fn p3_a_reveal_status_uncovers_it_only_for_its_duration() -> TestResult {
    let mut world = world();
    let caster = spawn(&mut world, "mycelium_shaman", BLUE, 7.5, 20.0);
    world.entities.get_mut(&caster).ok_or("spawned")?.energy = SimScalar::from_i32(200);
    let hidden = held(&mut world, DARK_TEMPLAR, RED, 16.0, 20.0);
    held(&mut world, MARINE, BLUE, 16.0, 25.0);
    steps(&mut world, 2);
    let start = vitals(&world, hidden);
    assert!(concealed(&world, hidden));
    steps(&mut world, 10);
    assert_eq!(vitals(&world, hidden), start, "unseen, unshot");
    let arch = world.catalog.get(world.entities[&caster].unit_type_id)?;
    let fungal = arch
        .abilities
        .iter()
        .position(|ability| ability.name == "Fungal Growth")
        .ok_or("the Infestor analogue has Fungal Growth")?;
    assert!(world.execute_ability(caster, u8::try_from(fungal)?, Some(at(16.0, 20.0)), None));
    let mut landed = false;
    for _ in 0..40 {
        steps(&mut world, 1);
        if !world.entities[&hidden].is_concealed() {
            landed = true;
            break;
        }
    }
    assert!(landed, "the reveal lands within 40 ticks");
    assert!(
        world.entities[&hidden].is_cloaked,
        "revealed, not uncloaked"
    );
    let revealed = vitals(&world, hidden);
    steps(&mut world, FUNGAL_EXPIRY - 1);
    assert!(
        !world.entities[&hidden].is_concealed(),
        "revealed meanwhile"
    );
    assert!(
        vitals(&world, hidden) < revealed,
        "the marine shoots the revealed unit"
    );
    steps(&mut world, 1);
    assert!(concealed(&world, hidden), "hidden again after the status");
    Ok(())
}
