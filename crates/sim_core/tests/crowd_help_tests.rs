//! A resting army attacked at one side fights as a whole.
//!
//! # Responsibility
//! Pins, through the public world API, how far a struck unit's call for help carries: allies that
//! already fight pass it on to the fighters resting beside them, blow by blow, so a sustained
//! attack brings the whole army, a single shot only its first circle, and neither a holder nor a
//! harvester leaves its post.
//!
//! # Invariants
//! Every archetype is a scratch archetype written in this file, never a shipped identity (C5).
//! Positions are world units; speeds world units per tick; 25 ticks are a second.

use sim_core::catalog::UnitCatalog;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A scratch hitscan weapon of `range` (world units, edge to edge) and `damage`, one attack a
/// second, in the catalog's RON form.
fn weapon(range: &str, damage: &str) -> String {
    format!(
        r#"Some((
            name: "Scratch Weapon", visual_kind: Hitscan, target_flags: (bits: 255),
            min_range: 0.0, max_range: {range}, range_slop: 1.0, firing_arc_deg: 180.0,
            acquire_arc_deg: 180.0, has_turret: false, turret_turn_rate_deg_per_tick: 0.0,
            turret_idle: Hold, base_damage: {damage}, attribute_bonuses: [], attacks_count: 1,
            first_strike_delay_ticks: 0, strike_interval_ticks: 0, period_ticks: 25,
            damage_point_ticks: 2, backswing_ticks: 0, random_delay_ticks: (0.0, 0.0),
            splash: None, projectile_speed: None,
        ))"#
    )
}

/// A scratch ground archetype with weapon `arms`, scan 5, sight 9 and top speed 0.15, plus the
/// fields of `extra`, in the catalog's RON form.
fn archetype(slug: &str, id: u16, arms: &str, extra: &str) -> String {
    format!(
        r#"(
            slug: "{slug}", unit_type_id: {id}, faction: "automaton_directorate",
            display_name: "{slug}", lore: "Scratch archetype of crowd_help_tests.rs.",
            sc2_analogue: "None", showcase_hero: false, showcase_order: None, shape: UnitSphere,
            silhouette: LightProngs, mover_type: Ground, attributes: (bits: 1), max_hp: 60.0,
            max_shields: 0.0, max_energy: 0.0, start_energy: 0.0, life_armor: 0.0,
            shield_armor: 0.0, hp_regen_per_tick: 0.0, shield_regen_per_tick: 0.0,
            energy_regen_per_tick: 0.0, max_speed: 0.15, acceleration: 0.1,
            deceleration: 0.1, turn_rate_deg_per_tick: 180.0, collision_radius: 0.375,
            separation_radius: 0.375, push_priority: 20, sight_radius: 9.0, scan_range: 5.0,
            attack_target_priority: 20, primary_weapon: Either, acquire_tie_break: Closest,
            mineral_cost: 50, gas_cost: 0, supply_cost: 1, supply_provided: 0, cargo_size: 1,
            build_time_ticks: 100, ground_weapon: {arms}, air_weapon: None, {extra}
        )"#
    )
}

/// A flat 80 × 48 world with the scene's archetypes: the melee `brawler`, its harmless-looking
/// twin `worker` that acquires nothing by itself, and the ranged `shooter`.
fn scene_world() -> Result<SimWorld, Box<dyn std::error::Error>> {
    let map = GameMap::new(80, 48, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 7);
    let fist = weapon("0.1", "5.0");
    world.catalog = UnitCatalog::from_ron_str(
        &sim_fixtures::shipped_factions(),
        &format!(
            "(units: [{}, {}, {}])",
            archetype("brawler", 1, &fist, ""),
            archetype("worker", 2, &fist, "acquire_level: Defensive,"),
            archetype("shooter", 3, &weapon("6.0", "12.0"), ""),
        ),
    )?;
    Ok(world)
}

fn point(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// Spawns `columns` × `rows` units of `slug` for `owner`, 0.85 apart, the nearest corner at
/// (`x`, `y`).
fn block(
    world: &mut SimWorld,
    slug: &str,
    owner: u8,
    (columns, rows): (u16, u16),
    (x, y): (f32, f32),
) -> Result<Vec<EntityId>, Box<dyn std::error::Error>> {
    let kind = world.catalog.id_by_slug(slug).ok_or(slug.to_owned())?;
    let mut ids = Vec::new();
    for column in 0..columns {
        for row in 0..rows {
            let at = point(x + 0.85 * f32::from(column), y + 0.85 * f32::from(row));
            ids.push(world.spawn_unit(kind, PlayerId(owner), at)?);
        }
    }
    Ok(ids)
}

/// Orders `entities` of `player` at the start of the next tick, and runs that tick.
fn order(world: &mut SimWorld, player: u8, entities: Vec<EntityId>, order: UnitOrder) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands: vec![PlayerCommand {
            player_id: PlayerId(player),
            entities,
            order,
            queue: false,
        }],
        state_checksum: None,
    });
}

fn step(world: &mut SimWorld) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands: Vec::new(),
        state_checksum: None,
    });
}

/// Runs until one of `army` has lost life; at most 400 ticks.
fn until_struck(world: &mut SimWorld, army: &[EntityId]) -> TestResult {
    for _ in 0..400 {
        step(world);
        if army
            .iter()
            .any(|id| world.entities.get(id).is_none_or(|e| e.hp < e.max_hp))
        {
            return Ok(());
        }
    }
    Err("the army was never struck".into())
}

/// How many of `units` live, and how many of those carry out an attack.
fn alive_and_fighting(world: &SimWorld, units: &[EntityId]) -> (usize, usize) {
    let alive = units.iter().filter_map(|id| world.entities.get(id));
    alive.fold((0, 0), |(alive, fighting), unit| {
        let attacks = matches!(
            unit.order_queue.front(),
            Some(UnitOrder::AttackTarget { .. })
        );
        (alive + 1, fighting + usize::from(attacks))
    })
}

/// Forty brawlers rest in a block 7.7 deep; eight shooters attack-move into its east side. Two
/// seconds after the first blow at least nine in ten of the living attack. (On shipped units, 20
/// runs: all of them 1 s after it, against 35 to 40 % before allies passed the call on.) The
/// brawler told to hold does not move, and the idle worker behind them attacks nobody.
#[test]
fn a_resting_army_struck_at_one_side_fights_as_a_whole() -> TestResult {
    let mut world = scene_world()?;
    let army = block(&mut world, "brawler", 0, (10, 4), (20.0, 20.0))?;
    let posted = block(&mut world, "brawler", 0, (1, 1), (24.0, 24.0))?;
    let worker = block(&mut world, "worker", 0, (1, 1), (18.0, 21.0))?;
    let attackers = block(&mut world, "shooter", 1, (2, 4), (45.0, 20.0))?;
    order(&mut world, 0, posted.clone(), UnitOrder::HoldPosition);
    let post = world.entities[&posted[0]].position;
    let target = point(20.0, 21.0);
    order(&mut world, 1, attackers, UnitOrder::AttackMove { target });
    until_struck(&mut world, &army)?;
    for _ in 0..50 {
        step(&mut world);
    }
    let (alive, fighting) = alive_and_fighting(&world, &army);
    assert!(
        fighting * 10 >= alive * 9,
        "{fighting} of {alive} living brawlers fight two seconds after the first blow"
    );
    let holder = world.entities.get(&posted[0]).ok_or("the holder")?;
    assert_eq!(holder.position, post, "the holder left its post");
    assert_eq!(alive_and_fighting(&world, &worker), (1, 0), "the worker");
    Ok(())
}

/// One shooter comes, strikes once and runs. Of a camp 17 long only the end it struck goes after
/// it: at no time in the next ten seconds do more than half of its forty brawlers attack.
#[test]
fn a_single_shot_does_not_empty_the_camp() -> TestResult {
    let mut world = scene_world()?;
    let army = block(&mut world, "brawler", 0, (20, 2), (12.0, 20.0))?;
    let raider = block(&mut world, "shooter", 1, (1, 1), (45.0, 20.4))?;
    let target = point(20.0, 20.4);
    order(
        &mut world,
        1,
        raider.clone(),
        UnitOrder::AttackMove { target },
    );
    until_struck(&mut world, &army)?;
    let target = point(76.0, 20.4);
    order(&mut world, 1, raider, UnitOrder::Move { target });
    let mut most = 0;
    for _ in 0..250 {
        step(&mut world);
        most = most.max(alive_and_fighting(&world, &army).1);
    }
    assert!((1..=20).contains(&most), "{most} of 40 went after one shot");
    Ok(())
}
