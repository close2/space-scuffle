//! Behavioural tests of `Horizon`'s automatic chase out of reach, through the public world API.
//!
//! # Responsibility
//! Pins rule `D-H11′` of plan `2026-11-28-unified-crowd-horizon` (Amendment 28, §32.5; §32.7
//! test 1 restating §31.9 test 7) in a whole scene: a ranged ally recruited by the call for help
//! (`D-H7r′`) from beyond its own scan keeps the attacker it was called to while enemies of the
//! same rank come and go at the edge of its scan, until the attacker is in reach. In `StarCraft` II
//! 5.0.14 a weapon re-sorts its target only when the target is dead or invalid, lost, out of the
//! range it was in, or when a candidate enters weapon range; scan range bounds acquisition, not
//! the chase (§31.5).
//!
//! # How it fits
//! The unit tests of `target_acquisition.rs` and the integration tests of
//! `target_selection_tests.rs` pin each release item of the rule; this file pins the rule's
//! effect over a whole chase, the case that made the showcase's ranged units switch between two
//! out-of-reach enemies (plan §31.3).
//!
//! # Invariants
//! Every archetype is a scratch archetype written in this file, never a shipped identity (C5).
//! Positions are world units; speeds world units per tick.

use sim_core::catalog::{ContactRules, MovementPipeline, UnitCatalog};
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A 6-range, 1-damage hitscan weapon without the melee flag, in the catalog's RON form.
const RIFLE: &str = r#"Some((
            name: "Scratch Rifle",
            visual_kind: Hitscan,
            target_flags: (bits: 255),
            min_range: 0.0,
            max_range: 6.0,
            range_slop: 1.0,
            firing_arc_deg: 180.0,
            acquire_arc_deg: 180.0,
            has_turret: false,
            turret_turn_rate_deg_per_tick: 0.0,
            turret_idle: Hold,
            base_damage: 1.0,
            attribute_bonuses: [],
            attacks_count: 1,
            first_strike_delay_ticks: 0,
            strike_interval_ticks: 0,
            period_ticks: 20,
            damage_point_ticks: 2,
            backswing_ticks: 0,
            random_delay_ticks: (0.0, 0.0),
            splash: None,
            projectile_speed: None,
        ))"#;

/// The weapon's reach centre to centre between two scene bodies: 6 plus both radii, 0.5 each.
const REACH: f32 = 7.0;

/// A scratch ground archetype armed with [`RIFLE`], radius 0.5, scan 8 (9 centre to centre),
/// sight 12, top speed `speed`, in the catalog's RON form.
fn gunner(slug: &str, id: u16, speed: &str) -> String {
    format!(
        r#"(
            slug: "{slug}", unit_type_id: {id}, faction: "automaton_directorate",
            display_name: "{slug}", lore: "Scratch archetype of horizon_pursuit_detour_tests.rs.",
            sc2_analogue: "None", showcase_hero: false, showcase_order: None, shape: UnitSphere,
            silhouette: LightProngs, mover_type: Ground, attributes: (bits: 1), max_hp: 10000.0,
            max_shields: 0.0, max_energy: 0.0, start_energy: 0.0, life_armor: 0.0,
            shield_armor: 0.0, hp_regen_per_tick: 0.0, shield_regen_per_tick: 0.0,
            energy_regen_per_tick: 0.0, max_speed: {speed}, acceleration: 0.1,
            deceleration: 0.1, turn_rate_deg_per_tick: 180.0, collision_radius: 0.5,
            separation_radius: 0.5, push_priority: 20, sight_radius: 12.0, scan_range: 8.0,
            attack_target_priority: 20, primary_weapon: Either, acquire_tie_break: Closest,
            mineral_cost: 50, gas_cost: 0, supply_cost: 1, supply_provided: 0, cargo_size: 1,
            build_time_ticks: 100, ground_weapon: {RIFLE}, air_weapon: None,
        )"#
    )
}

/// A flat 48 × 48 world whose catalog holds the scene's two archetypes, `gunner` (top speed 0.1)
/// and the slow `recruit` (0.02), under the shipped movement rules with the `Horizon` pipeline.
fn scene_world() -> Result<SimWorld, Box<dyn std::error::Error>> {
    let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::horizon_world(map, 7);
    world.catalog = UnitCatalog::from_ron_str(
        &sim_fixtures::shipped_factions(),
        &format!(
            "(units: [{}, {}])",
            gunner("gunner", 1, "0.1"),
            gunner("recruit", 2, "0.02")
        ),
    )?;
    let rules = sim_fixtures::harness::shipped_rules();
    let contact = ContactRules {
        pipeline: MovementPipeline::Horizon,
        ..rules.contact()
    };
    world
        .catalog
        .set_movement_rules(rules.with_contact(contact)?);
    Ok(world)
}

/// Spawns `slug` for `owner` at (`x`, `y`).
fn spawn(
    world: &mut SimWorld,
    slug: &str,
    owner: u8,
    x: f32,
    y: f32,
) -> Result<EntityId, Box<dyn std::error::Error>> {
    let unit_type = world.catalog.id_by_slug(slug).ok_or(slug.to_owned())?;
    Ok(world.spawn_unit(unit_type, PlayerId(owner), point(x, y))?)
}

/// The point (`x`, `y`), world units.
fn point(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// Moves `unit` to `at` between ticks.
fn place(world: &mut SimWorld, unit: EntityId, at: SimVec2) -> TestResult {
    let entity = world.entities.get_mut(&unit).ok_or("placed unit")?;
    entity.position = at;
    entity.pos_at_tick_start = at;
    Ok(())
}

/// The target of `unit`'s automatic attack, if its front order is one.
fn acquired(world: &SimWorld, unit: EntityId) -> Option<EntityId> {
    match world.entities.get(&unit)?.order_queue.front()? {
        UnitOrder::AttackTarget {
            target,
            origin: AttackOrigin::Acquired,
        } => Some(*target),
        _ => None,
    }
}

/// Centre distance between two units, world units.
fn gap(world: &SimWorld, a: EntityId, b: EntityId) -> Result<f32, String> {
    let at = |id: EntityId| {
        world
            .entities
            .get(&id)
            .map(|e| e.position)
            .ok_or_else(|| format!("entity {id:?}"))
    };
    Ok(at(a)?.distance(at(b)?).to_f32())
}

/// `D-H11′` with `D-H7r′` (plan §32.7 test 1 restating §31.9 test 7; red before the rule): the
/// victim at (20, 16) and its attacker, holding at (26, 16), fire at each other; the victim's
/// call for help recruits the idle, slow ally at (16, 16), 10 from the attacker and so beyond its
/// own scan (9 centre to centre). Two enemies of the attacker's kind and rank, holding, take
/// turns every 10 ticks, from the tick after the recruit answers, to stand 8.5 to either side of
/// the recruit, inside its scan and out of reach, nearer than the attacker. Over 300 ticks the recruit keeps the attacker from the tick
/// it answers, never switching between two out-of-reach targets, and ends in reach of it.
#[test]
fn a_recruit_called_from_beyond_its_scan_keeps_the_callers_attacker() -> TestResult {
    let mut world = scene_world()?;
    let victim = spawn(&mut world, "gunner", 0, 20.0, 16.0)?;
    let recruit = spawn(&mut world, "recruit", 0, 16.0, 16.0)?;
    let attacker = spawn(&mut world, "gunner", 1, 26.0, 16.0)?;
    let decoys = [
        spawn(&mut world, "gunner", 1, 44.0, 40.0)?,
        spawn(&mut world, "gunner", 1, 40.0, 44.0)?,
    ];
    let parked = [point(44.0, 40.0), point(40.0, 44.0)];
    for unit in [attacker, decoys[0], decoys[1]] {
        world.entities.get_mut(&unit).ok_or("enemy")?.order_queue =
            [UnitOrder::HoldPosition].into_iter().collect();
    }
    let mut answered_at = None;
    for tick in 0..300_u32 {
        let at = world.entities.get(&recruit).ok_or("recruit")?.position;
        let side = usize::from((tick / 10) % 2 == 1);
        for (index, &decoy) in decoys.iter().enumerate() {
            let offset = if index == 0 { 8.5 } else { -8.5 };
            let spot = if answered_at.is_some() && index == side {
                SimVec2::new(at.x, at.y + SimScalar::from_num(offset))
            } else {
                parked[index]
            };
            place(&mut world, decoy, spot)?;
        }
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        let target = acquired(&world, recruit);
        match answered_at {
            None if target.is_some() => {
                assert_eq!(
                    target,
                    Some(attacker),
                    "tick {tick}: the recruit answers the call"
                );
                answered_at = Some(tick);
            }
            None => {}
            Some(_) => assert_eq!(target, Some(attacker), "tick {tick}: the chase is kept"),
        }
    }
    let answered_at = answered_at.ok_or("the recruit never answered the call for help")?;
    assert!(answered_at < 50, "the call came at tick {answered_at}");
    let end = gap(&world, recruit, attacker)?;
    assert!(
        end <= REACH,
        "the recruit ends in reach of the attacker: {end}"
    );
    assert!(
        gap(&world, victim, attacker)? <= REACH,
        "the victim stayed in the fight"
    );
    Ok(())
}
