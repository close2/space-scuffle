//! Checks reusable snapshot extraction against the compatibility API and real
//! lifecycle events. Allocation capacity/identity checks are scoped to these
//! buffers, not a claim that every simulation phase is allocation-free.
//!
//! It also pins the frame's struck list (plan `2026-12-02-small-fixes-round` N-3, B-248): a
//! projectile's target is listed on the tick it arrives, not at launch; a damage-over-time target
//! on each damaging tick; a unit killed by its first hit on its death tick, though reaped; and a
//! frame without damage lists no one and writes no `struck` key. Units are named by slug in this
//! test only (charter §3.3 governs production code).

#![allow(clippy::expect_used, clippy::panic)]

use sim_core::SimWorld;
use sim_types::{RenderSnapshot, SimScalar, Tick, TickBundle};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn destroy_first_live_units(world: &mut SimWorld, count: usize) {
    for entity in world.entities.values_mut().take(count) {
        entity.hp = SimScalar::ZERO;
    }
    world.reap_dead_and_emit_shatter();
}

#[test]
fn reusable_and_compatibility_ticks_match_through_combat_and_deaths() -> TestResult {
    let mut allocating = sim_fixtures::default_battle_sandbox()?;
    let mut reusable = sim_fixtures::default_battle_sandbox()?;
    let mut output = RenderSnapshot::default();
    let mut observed_events = 0;
    for tick in 0..120 {
        if tick == 40 {
            destroy_first_live_units(&mut allocating, 3);
            destroy_first_live_units(&mut reusable, 3);
        }
        let bundle = TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        };
        let expected = allocating.step(&bundle);
        reusable.step_into(&bundle, &mut output);
        assert_eq!(
            output, expected,
            "output boundary mismatch at input tick {tick}"
        );
        assert_eq!(ron::to_string(&output)?, ron::to_string(&expected)?);
        assert_eq!(output.tick, Tick(tick + 1));
        assert_eq!(reusable.last_checksum(), allocating.last_checksum());
        assert!(
            reusable.diagnostics().is_empty(),
            "unexpected diagnostics: {:?}",
            reusable.diagnostics()
        );
        observed_events += output.combat_events.len();
    }
    assert!(observed_events >= 3, "real death events must reach output");
    Ok(())
}

#[test]
fn extraction_drains_once_and_preserves_output_and_producer_capacity() -> TestResult {
    let mut world = sim_fixtures::default_battle_sandbox()?;
    let mut output = RenderSnapshot::default();
    destroy_first_live_units(&mut world, 3);
    let checksum_before = world.compute_checksum();
    let tick_before = world.current_tick;
    let pending_capacity = world.pending_events.capacity();
    let pending_storage = world.pending_events.as_ptr();
    world.write_render_snapshot(&mut output);
    assert_eq!(output.combat_events.len(), 3);
    assert_eq!(world.pending_events, []);
    let bubble_storage = output.bubbles.as_ptr();
    let event_storage = output.combat_events.as_ptr();
    let capacities = (output.bubbles.capacity(), output.combat_events.capacity());
    for _ in 0..64 {
        world.write_render_snapshot(&mut output);
        assert_eq!(output.combat_events, []);
        assert_eq!(output.bubbles.as_ptr(), bubble_storage);
        assert_eq!(output.combat_events.as_ptr(), event_storage);
        assert_eq!(
            (output.bubbles.capacity(), output.combat_events.capacity()),
            capacities
        );
        assert_eq!(world.pending_events.capacity(), pending_capacity);
        assert_eq!(world.pending_events.as_ptr(), pending_storage);
    }
    assert_eq!(world.compute_checksum(), checksum_before);
    assert_eq!(world.current_tick, tick_before);
    let instance = output
        .bubbles
        .first()
        .ok_or("fixture must retain live entities")?;
    let entity = world
        .entities
        .get(&instance.entity_id)
        .ok_or("snapshot entity missing")?;
    assert_eq!(instance.world_pos[0], entity.position.x.to_f32());
    assert_eq!(instance.world_pos[1], entity.position.y.to_f32());
    Ok(())
}

#[test]
fn growth_and_later_shrink_replace_membership_without_replaying_events() -> TestResult {
    let mut world = sim_fixtures::default_battle_sandbox()?;
    let mut output = world.build_render_snapshot();
    let old_len = output.bubbles.len();
    let actor = world
        .entities
        .values()
        .find(|entity| !entity.is_immobile)
        .ok_or("mobile fixture missing")?;
    let (archetype, owner, position) = (actor.unit_type_id, actor.owner, actor.position);
    let id = world.spawn_unit(archetype, owner, position)?;
    world.write_render_snapshot(&mut output);
    assert_eq!(output.bubbles.len(), old_len + 1);
    assert!(output
        .bubbles
        .iter()
        .any(|instance| instance.entity_id == id));
    world.entities.get_mut(&id).ok_or("spawn missing")?.hp = SimScalar::ZERO;
    world.reap_dead_and_emit_shatter();
    world.write_render_snapshot(&mut output);
    assert_eq!(output.bubbles.len(), old_len);
    assert_eq!(output.combat_events.len(), 1);
    assert!(!output
        .bubbles
        .iter()
        .any(|instance| instance.entity_id == id));
    world.write_render_snapshot(&mut output);
    assert_eq!(output.combat_events, []);
    world.validate_supply_ledger()?;
    Ok(())
}

#[test]
fn command_trace_preserves_paid_jobs_and_per_tick_production_movement_outcomes() -> TestResult {
    use sim_types::{PlayerCommand, SimVec2, UnitOrder, UnitTypeId};
    let mut allocating = sim_fixtures::default_battle_sandbox()?;
    let mut reusable = sim_fixtures::default_battle_sandbox()?;
    let (producer, owner, product) = allocating
        .entities
        .values()
        .find_map(|entity| {
            let archetype = allocating.catalog.get(entity.unit_type_id).ok()?;
            let product = archetype
                .trains_units
                .iter()
                .find_map(|slug| allocating.catalog.get_by_slug(slug))?;
            Some((entity.id, entity.owner, product.unit_type_id))
        })
        .ok_or("authored producer fixture missing")?;
    let mover = allocating
        .entities
        .values()
        .find(|entity| entity.owner == owner && !entity.is_immobile)
        .ok_or("mobile recipient missing")?
        .id;
    let bundle = TickBundle {
        tick: Tick(0),
        commands: vec![
            PlayerCommand {
                player_id: owner,
                entities: vec![producer],
                order: UnitOrder::Produce { unit_type: product },
                queue: true,
            },
            PlayerCommand {
                player_id: owner,
                entities: vec![producer],
                order: UnitOrder::Produce {
                    unit_type: UnitTypeId(u16::MAX),
                },
                queue: true,
            },
            PlayerCommand {
                player_id: owner,
                entities: vec![mover],
                order: UnitOrder::Move {
                    target: SimVec2::new(SimScalar::from_i32(4), SimScalar::from_i32(4)),
                },
                queue: true,
            },
        ],
        state_checksum: None,
    };
    let expected = allocating.step(&bundle);
    let mut output = RenderSnapshot::default();
    reusable.step_into(&bundle, &mut output);
    assert_eq!(output, expected);
    let expected_production: Vec<_> = allocating.drain_production_outcomes().collect();
    let production: Vec<_> = reusable.drain_production_outcomes().collect();
    assert_eq!(production, expected_production);
    assert_eq!(production.len(), 2);
    assert!(
        production[0].result.is_ok(),
        "real paid production must be accepted: {:?}",
        production[0]
    );
    assert!(production[1].result.is_err());
    assert_eq!(
        (production[0].tick, production[0].command_index),
        (Tick(1), 0)
    );
    assert_eq!(
        (production[1].tick, production[1].command_index),
        (Tick(1), 1)
    );
    let expected_movement: Vec<_> = allocating.drain_movement_outcomes().collect();
    let movement: Vec<_> = reusable.drain_movement_outcomes().collect();
    assert_eq!(movement, expected_movement);
    assert_eq!(movement.len(), 1);
    assert_eq!((movement[0].tick, movement[0].command_index), (Tick(1), 2));
    for tick in 1..64 {
        let bundle = TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        };
        let expected = allocating.step(&bundle);
        reusable.step_into(&bundle, &mut output);
        assert_eq!(output, expected);
        assert_eq!(reusable.production_outcomes(), []);
        assert_eq!(reusable.movement_outcomes(), []);
        assert_eq!(reusable.compute_checksum(), allocating.compute_checksum());
    }
    Ok(())
}

// --- B-248: the struck list (plan `2026-12-02-small-fixes-round` N-3) ---------------------------

const BLUE: sim_types::PlayerId = sim_types::PlayerId(0);
const RED: sim_types::PlayerId = sim_types::PlayerId(1);

/// A 64 × 64 flat world on the shipped catalogs, with Psionic Storm researched for blue.
fn flat_world() -> SimWorld {
    let map = sim_map::GameMap::new(
        64,
        64,
        sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
    )
    .expect("invariant: a flat map");
    let mut world = sim_fixtures::world(map, 0x0248);
    world
        .research_upgrade(BLUE, "psionic_storm")
        .expect("the shipped research exists");
    world
}

fn at(x: f32, y: f32) -> sim_types::SimVec2 {
    sim_types::SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// Spawns the shipped unit `slug` for `owner` at `(x, y)`, holding position.
fn held(
    world: &mut SimWorld,
    slug: &str,
    owner: sim_types::PlayerId,
    x: f32,
    y: f32,
) -> sim_types::EntityId {
    let kind = world.catalog.id_by_slug(slug).expect("a shipped unit");
    let id = world
        .spawn_unit(kind, owner, at(x, y))
        .expect("invariant: a free spot");
    world
        .entities
        .get_mut(&id)
        .expect("spawned")
        .issue_order(sim_types::UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

/// A shipped mobile ground archetype whose ground weapon flies a projectile, found by property.
fn projectile_attacker(world: &SimWorld) -> sim_types::UnitTypeId {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.modes.is_empty()
                && arch
                    .weapon_against(sim_types::MoverType::Ground, None)
                    .is_some_and(|weapon| {
                        weapon.visual_kind == sim_types::WeaponVisualKind::Projectile
                            && weapon.splash.is_none()
                    })
        })
        .map(|arch| arch.unit_type_id)
        .expect("the shipped catalog has a ground unit with a projectile weapon")
}

/// A projectile attacker of red ordered to attack a held blue victim 3 apart; returns both.
fn projectile_bench(world: &mut SimWorld) -> (sim_types::EntityId, sim_types::EntityId) {
    let victim = held(world, "shock_golem", BLUE, 20.0, 20.0);
    let kind = projectile_attacker(world);
    let attacker = world
        .spawn_unit(kind, RED, at(23.0, 20.0))
        .expect("invariant: a free spot");
    world
        .entities
        .get_mut(&attacker)
        .expect("spawned")
        .issue_order(sim_types::UnitOrder::attack(victim), false)
        .expect("attack admitted");
    (attacker, victim)
}

/// Life plus shields of `id`, 0 once it is gone.
fn vitals(world: &SimWorld, id: sim_types::EntityId) -> SimScalar {
    world
        .entities
        .get(&id)
        .map_or(SimScalar::ZERO, |entity| entity.hp + entity.shields)
}

fn step_once(world: &mut SimWorld, output: &mut RenderSnapshot) {
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands: Vec::new(),
        state_checksum: None,
    };
    world.step_into(&bundle, output);
    assert!(
        world.diagnostics().is_empty(),
        "unexpected diagnostics: {:?}",
        world.diagnostics()
    );
}

/// Every struck list is sorted, each entity once.
fn assert_sorted(output: &RenderSnapshot) {
    assert!(
        output.struck.windows(2).all(|pair| pair[0] < pair[1]),
        "struck is sorted and unique: {:?}",
        output.struck
    );
}

#[test]
fn a_projectiles_target_is_struck_on_arrival_not_at_launch() {
    let mut world = flat_world();
    let (attacker, victim) = projectile_bench(&mut world);
    let mut output = RenderSnapshot::default();
    let mut launch = None;
    let mut arrival = None;
    for _ in 0..200 {
        let before = vitals(&world, victim);
        step_once(&mut world, &mut output);
        assert_sorted(&output);
        let tick = world.current_tick;
        let in_flight = world
            .projectiles
            .iter()
            .any(|projectile| projectile.attacker_id == Some(attacker));
        if launch.is_none() && in_flight {
            launch = Some(tick);
        }
        let damaged = vitals(&world, victim) < before;
        assert_eq!(
            output.struck.contains(&victim),
            damaged,
            "listed exactly on the ticks the victim lost life or shields (tick {tick})"
        );
        if damaged && arrival.is_none() {
            arrival = Some(tick);
            break;
        }
    }
    let (launch, arrival) = (
        launch.expect("the attacker launched a projectile"),
        arrival.expect("the projectile arrived"),
    );
    assert!(
        launch < arrival,
        "launched on {launch}, listed only on arrival {arrival}"
    );
    assert!(
        !output.struck.contains(&attacker),
        "the attacker was not hit"
    );
}

#[test]
fn a_damage_over_time_target_is_struck_on_each_damaging_tick() {
    let mut world = flat_world();
    let kind = world
        .catalog
        .id_by_slug("cerebral_elder")
        .expect("a shipped unit");
    let caster = world
        .spawn_unit(kind, BLUE, at(7.5, 20.0))
        .expect("invariant: a free spot");
    world.entities.get_mut(&caster).expect("spawned").energy = SimScalar::from_i32(200);
    let victim = held(&mut world, "shock_golem", RED, 16.0, 20.0);
    let index = world
        .catalog
        .get(kind)
        .expect("registered")
        .abilities
        .iter()
        .position(|ability| ability.name == "Psionic Storm")
        .and_then(|index| u8::try_from(index).ok())
        .expect("the caster has the storm");
    assert!(world.execute_ability(caster, index, Some(at(16.0, 20.0)), None));
    let mut output = RenderSnapshot::default();
    let mut damaging = 0;
    for _ in 0..100 {
        let before = vitals(&world, victim);
        step_once(&mut world, &mut output);
        assert_sorted(&output);
        let damaged = vitals(&world, victim) < before;
        damaging += usize::from(damaged);
        assert_eq!(
            output.struck.contains(&victim),
            damaged,
            "listed exactly on the storm's damaging ticks (tick {})",
            world.current_tick
        );
    }
    assert!(damaging >= 6, "the storm damaged on {damaging} ticks");
}

#[test]
fn a_unit_killed_by_its_first_hit_is_struck_on_its_death_tick() {
    let mut world = flat_world();
    let (_, victim) = projectile_bench(&mut world);
    let unit = world.entities.get_mut(&victim).expect("spawned");
    unit.hp = SimScalar::from_i32(1);
    unit.shields = SimScalar::ZERO;
    let mut output = RenderSnapshot::default();
    for _ in 0..200 {
        step_once(&mut world, &mut output);
        assert_sorted(&output);
        if !world.entities.contains_key(&victim) {
            assert!(
                output.struck.contains(&victim),
                "the reaped victim is listed on its death tick"
            );
            assert!(
                !output
                    .bubbles
                    .iter()
                    .any(|bubble| bubble.entity_id == victim),
                "and has no bubble"
            );
            step_once(&mut world, &mut output);
            assert!(!output.struck.contains(&victim), "once only");
            return;
        }
        assert!(!output.struck.contains(&victim), "not struck before");
    }
    panic!("the victim never died");
}

#[test]
fn a_frame_without_damage_lists_no_one_and_writes_no_struck_key() -> TestResult {
    let mut world = flat_world();
    held(&mut world, "shock_golem", BLUE, 20.0, 20.0);
    held(&mut world, "shock_golem", RED, 50.0, 50.0);
    let mut output = RenderSnapshot::default();
    for _ in 0..8 {
        step_once(&mut world, &mut output);
        assert_eq!(output.struck, []);
        assert!(!ron::to_string(&output)?.contains("struck"));
    }
    Ok(())
}
