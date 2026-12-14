//! # Integration Test: the `Collide` section of a mode switch (plan `2026-12-14-morph-sections`)
//!
//! `StarCraft` II 5.0.14 morphs drive each subsystem from its own section (Q0069): a burrowing
//! Zergling stops colliding with ground units at its `Collide` section (0.5556 s, tick 10),
//! well before its `Stats` section (1 s, tick 18) conceals it and takes its weapon; a lifting
//! Viking releases the ground at 1.5 s (tick 27) of its 2.333 s take-off. These tests prove, on
//! the shipped catalog loaded as the game loads it:
//!
//! - P-1: the Zergling analogue's body is pushed against a ground body through tick 9 of its
//!   burrow and passes it from tick 10; it is not burrowed (concealed, disarmed) until tick 18.
//! - P-2: each of the six burrow rows with a `Collide` section switches its class there and its
//!   stance at the channel's end; the four rows without one switch both at the end.
//! - P-3: the lifting Viking analogue touches ground bodies through tick 26 and air bodies from
//!   tick 27, and stays on the ground plane (a ground target) until tick 42.
//! - P-4: with Smart Servos the lift-off's class switches at once and its stance at tick 18;
//!   without it at 27 and 42.
//! - P-5 (research half): the loader refuses a collide delta on a direction without a tick, one
//!   that could move the tick below 0, and one that could take it to the re-timed channel's end.
//! - P-6: a burrow cancelled after its `Collide` tick has the ground class again on the cancel's
//!   tick.
//! - P-7: the landing glide, now read from the switch clock, glides on the same ticks as before.
//!
//! # How it fits
//! Behaviour is reached through `SimWorld::step`, `PlayerCommand` and the public entity state;
//! the class is read through `SimWorld::collision_class`, which resolves it exactly as the
//! movement phase does. Rows are named by slug, as tests may (charter §3.3 binds production
//! code). Random extras are zeroed on the test's copy of the catalog so channel ticks read
//! exactly; section ticks count from the extra's end (Q0219 U-53), so this changes no rule.
//!
//! # Invariants
//! - No step raises a diagnostic.
//! - "Tick k" of a channel is the k-th step from the command's, whose upkeep runs tick 1.

#![allow(clippy::expect_used)]

use sim_core::catalog::{CatalogLoadError, CatalogTexts, RuntimeCatalogs};
use sim_core::{SimCoreError, SimWorld};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, CollisionClass, EntityId, ModeDirection, MoverType, PlayerCommand, PlayerId,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};

const BLUE: PlayerId = PlayerId(0);

/// A flat 64 × 64 world of the shipped catalog, seeded `seed`.
fn world(seed: u64) -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    sim_fixtures::world(map, seed)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The shipped row `slug`'s type.
fn kind(world: &SimWorld, slug: &str) -> UnitTypeId {
    world.catalog.id_by_slug(slug).expect("a shipped row")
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

/// Steps one tick with no command.
fn step(world: &mut SimWorld) {
    step_with(world, Vec::new());
}

/// Blue's order `order` to `unit`, not queued.
fn command(unit: EntityId, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: BLUE,
        entities: vec![unit],
        queue: false,
        order,
    }
}

/// The order switching `unit`'s `mode` in `direction`.
fn switch(world: &SimWorld, unit: EntityId, mode: &str, direction: ModeDirection) -> UnitOrder {
    let arch = world
        .catalog
        .get(world.entities[&unit].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| {
            matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name } if mode_name == mode)
        })
        .expect("the unit switches the mode");
    UnitOrder::SwitchMode {
        ability_index: u8::try_from(index).expect("invariant: few abilities"),
        direction,
        target: None,
    }
}

/// Zeroes both random extras of `slug`'s `mode`, so its channels last their fixed ticks.
fn zero_extras(world: &mut SimWorld, slug: &str, mode: &str) {
    let id = kind(world, slug);
    let arch = world.catalog.get_mut(id).expect("registered");
    let spec = arch
        .modes
        .iter_mut()
        .find(|spec| spec.mode_name == mode)
        .expect("the mode");
    spec.cast_random_delay_max_ticks = SimScalar::ZERO;
    spec.leave_random_delay_max_ticks = SimScalar::ZERO;
}

/// The class `unit` has now, as the movement phase resolves it.
fn class(world: &SimWorld, unit: EntityId) -> CollisionClass {
    world.collision_class(unit).expect("a catalogued unit")
}

/// Puts `other` with its centre half a radius from `unit`'s, overlapping it, steps once and
/// returns whether the contact phase moved `other` (so their bodies touch).
fn pushed_apart(world: &mut SimWorld, unit: EntityId, other: EntityId) -> bool {
    let centre = world.entities[&unit].position;
    let placed = centre + at(0.2, 0.0);
    world.entities.get_mut(&other).expect("a unit").position = placed;
    step(world);
    world.entities[&other].position != placed
}

/// What one switch showed: the first tick on which the unit had `class`, and the first on which
/// its stance had applied (its active mode is `settled`).
struct Timeline {
    collided: Option<u32>,
    settled: Option<u32>,
}

/// Commands `unit`'s switch of `mode` in `direction` and steps until its stance applies (at
/// most 80 ticks), noting when its class first is `destination` and when its active mode first
/// is `settled_in`.
fn timeline(
    world: &mut SimWorld,
    unit: EntityId,
    (mode, direction): (&str, ModeDirection),
    destination: CollisionClass,
    settled_in: Option<&str>,
) -> Timeline {
    let order = switch(world, unit, mode, direction);
    step_with(world, vec![command(unit, order)]);
    let mut result = Timeline {
        collided: None,
        settled: None,
    };
    for tick in 1..=80 {
        if tick > 1 {
            step(world);
        }
        if result.collided.is_none() && class(world, unit) == destination {
            result.collided = Some(tick);
        }
        if world.entities[&unit].active_mode.as_deref() == settled_in {
            result.settled = Some(tick);
            break;
        }
    }
    result
}

/// Blue's unit of `slug` at `point` with Burrow researched and its burrow's extras zeroed.
fn burrower(world: &mut SimWorld, slug: &str, point: SimVec2) -> EntityId {
    world
        .research_upgrade(BLUE, "burrow")
        .expect("the research completes");
    zero_extras(world, slug, "burrowed");
    world
        .spawn_unit(kind(world, slug), BLUE, point)
        .expect("spawned")
}

/// P-1 (B-342): a ground body overlapping the Zergling analogue is pushed out of it through
/// tick 9 of its burrow and stays over it from tick 10; the Zergling analogue is not burrowed
/// (so it is a ground target and not concealed) until tick 18.
#[test]
fn zergling_collides_at_its_section() {
    let mut world = world(5);
    let zergling = burrower(&mut world, "razor_mantis", at(20.5, 20.5));
    let marine = world
        .spawn_unit(kind(&world, "pulse_bot"), BLUE, at(30.5, 20.5))
        .expect("spawned");
    let order = switch(&world, zergling, "burrowed", ModeDirection::Enter);
    step_with(&mut world, vec![command(zergling, order)]);
    // Ticks 2 to 8: the next step runs ticks 2..=9 one at a time.
    for _ in 2..9 {
        step(&mut world);
    }
    assert_eq!(class(&world, zergling), CollisionClass::GROUND, "tick 8");
    // The step to tick 9 still sees a ground body.
    assert!(pushed_apart(&mut world, zergling, marine), "tick 9 pushes");
    // Tick 10: the body takes the burrowed class.
    assert!(
        !pushed_apart(&mut world, zergling, marine),
        "tick 10 passes"
    );
    assert_eq!(class(&world, zergling), CollisionClass::BURROWED);
    for tick in 11..=18 {
        assert!(
            world.entities[&zergling].active_mode.is_none(),
            "not burrowed at tick {}",
            tick - 1
        );
        assert!(!world.entities[&zergling].is_cloaked, "tick {}", tick - 1);
        step(&mut world);
    }
    assert_eq!(
        world.entities[&zergling].active_mode.as_deref(),
        Some("burrowed"),
        "burrowed at tick 18"
    );
    assert!(world.entities[&zergling].is_cloaked, "concealed at 18");
}

/// P-2 (B-342): every burrow row switches its class at its `collide_ticks` and its stance at its
/// `cast_ticks`; the Roach, Ravager, Lurker and Infestor analogues, whose `Collide` equals
/// `Stats`, switch both at the channel's end.
#[test]
fn collide_ticks_per_row() {
    let rows: [(&str, u32, u32); 10] = [
        ("nectar_worker", 15, 21),
        ("razor_mantis", 10, 18),
        ("volatile_tick", 10, 18),
        ("thorn_viper", 10, 21),
        ("hive_matron", 10, 12),
        ("stag_behemoth", 17, 20),
        ("rhino_beetle", 10, 10),
        ("mortar_stag", 10, 10),
        ("burrow_scorpion", 33, 33),
        ("mycelium_shaman", 9, 9),
    ];
    for (slug, collide, channel) in rows {
        let mut world = world(9);
        let unit = burrower(&mut world, slug, at(20.5, 20.5));
        let arch = world.catalog.get(kind(&world, slug)).expect("row");
        let mode = arch.get_mode("burrowed").expect("burrowed");
        let destination = mode.collision_class.unwrap_or(CollisionClass::BURROWED);
        let seen = timeline(
            &mut world,
            unit,
            ("burrowed", ModeDirection::Enter),
            destination,
            Some("burrowed"),
        );
        assert_eq!(seen.collided, Some(collide), "{slug} collides");
        assert_eq!(seen.settled, Some(channel), "{slug} settles");
    }
}

/// Blue's Viking analogue landed at `point`, its extras zeroed; its landing lasts `channel`.
fn landed_viking_in(world: &mut SimWorld, point: SimVec2, channel: u32) -> EntityId {
    zero_extras(world, "vector_interceptor", "assault_mode");
    let viking = world
        .spawn_unit(kind(world, "vector_interceptor"), BLUE, point)
        .expect("spawned");
    let land = timeline(
        world,
        viking,
        ("assault_mode", ModeDirection::Enter),
        CollisionClass::GROUND,
        Some("assault_mode"),
    );
    assert_eq!(land.settled, Some(channel), "landed");
    viking
}

/// Blue's Viking analogue landed at `point` without research, its extras zeroed.
fn landed_viking(world: &mut SimWorld, point: SimVec2) -> EntityId {
    landed_viking_in(world, point, 42)
}

/// The movement plane of `unit` now (the plane weapons choose by).
fn plane(world: &SimWorld, unit: EntityId) -> MoverType {
    let entity = &world.entities[&unit];
    let arch = world.catalog.get(entity.unit_type_id).expect("row");
    entity.locomotion(arch).mover_type
}

/// P-3 (B-331): the lifting Viking analogue pushes a ground body through tick 26 and lets it
/// pass from tick 27, when it starts to touch an air body instead; it stays on the ground plane
/// through tick 41 and is in the air at tick 42.
#[test]
fn viking_releases_ground_at_collide() {
    let mut world = world(13);
    let viking = landed_viking(&mut world, at(20.5, 20.5));
    let marine = world
        .spawn_unit(kind(&world, "pulse_bot"), BLUE, at(30.5, 20.5))
        .expect("spawned");
    let flyer = world
        .spawn_unit(kind(&world, "vector_interceptor"), BLUE, at(30.5, 30.5))
        .expect("spawned");
    let order = switch(&world, viking, "assault_mode", ModeDirection::Leave);
    step_with(&mut world, vec![command(viking, order)]);
    for _ in 2..25 {
        step(&mut world);
    }
    // Each check below is one step: ticks 25, 26, 27 and 28.
    assert!(
        pushed_apart(&mut world, viking, marine),
        "tick 25: ground contact"
    );
    assert!(
        !pushed_apart(&mut world, viking, flyer),
        "tick 26: no air contact"
    );
    assert_eq!(class(&world, viking), CollisionClass::GROUND, "tick 26");
    assert!(
        !pushed_apart(&mut world, viking, marine),
        "tick 27: the ground passes"
    );
    assert_eq!(class(&world, viking), CollisionClass::AIR, "tick 27");
    assert!(
        pushed_apart(&mut world, viking, flyer),
        "tick 28: air contact"
    );
    for tick in 29..=42 {
        assert_eq!(
            plane(&world, viking),
            MoverType::Ground,
            "a ground target at tick {}",
            tick - 1
        );
        step(&mut world);
    }
    assert_eq!(plane(&world, viking), MoverType::Air, "tick 42");
    assert!(world.entities[&viking].active_mode.is_none(), "lifted");
}

/// P-6 (B-342, gaps D-5): a Zergling analogue's burrow cancelled at tick 12, past its `Collide`
/// tick, has the ground class again at the end of the cancel's tick and stands unburrowed.
#[test]
fn cancelled_burrow_restores_class() {
    let mut world = world(21);
    let zergling = burrower(&mut world, "razor_mantis", at(20.5, 20.5));
    let order = switch(&world, zergling, "burrowed", ModeDirection::Enter);
    step_with(&mut world, vec![command(zergling, order)]);
    for _ in 2..=11 {
        step(&mut world);
    }
    assert_eq!(class(&world, zergling), CollisionClass::BURROWED, "tick 11");
    step_with(
        &mut world,
        vec![command(zergling, UnitOrder::CancelChannel)],
    );
    assert_eq!(class(&world, zergling), CollisionClass::GROUND, "cancelled");
    assert!(world.entities[&zergling].active_mode.is_none());
    assert_eq!(world.entities[&zergling].channeling_remaining_ticks, 0);
}

/// P-7 (V-3): the Viking analogue landing beside a held ground unit glides from channel tick 10
/// to tick 31 (its window 9.518 to 30.946), the ticks the landing step glided on before it read
/// the switch clock, and stands on its site when its stance applies.
#[test]
fn landing_glide_unchanged() {
    for seed in [3, 11] {
        let mut world = world(seed);
        zero_extras(&mut world, "vector_interceptor", "assault_mode");
        let viking = world
            .spawn_unit(kind(&world, "vector_interceptor"), BLUE, at(20.5, 20.5))
            .expect("spawned");
        let blocker = world
            .spawn_unit(kind(&world, "pulse_bot"), BLUE, at(20.5, 20.5))
            .expect("spawned");
        world
            .entities
            .get_mut(&blocker)
            .expect("a unit")
            .issue_order(UnitOrder::HoldPosition, false)
            .expect("hold admitted");
        let order = switch(&world, viking, "assault_mode", ModeDirection::Enter);
        let mut before = world.entities[&viking].position;
        step_with(&mut world, vec![command(viking, order)]);
        let mut glided = Vec::new();
        for tick in 1..=42 {
            if tick > 1 {
                before = world.entities[&viking].position;
                step(&mut world);
            }
            if world.entities[&viking].position != before {
                glided.push(tick);
            }
        }
        assert_eq!(
            world.entities[&viking].active_mode.as_deref(),
            Some("assault_mode"),
            "seed {seed}"
        );
        assert_eq!(glided, (10..=31).collect::<Vec<_>>(), "seed {seed}");
    }
}

/// P-4 (B-331, D-2): with Smart Servos completed, the lifting Viking analogue has the air class
/// from the channel's first tick (its `Collide` tick 27 less 27) and its stance at tick 18;
/// without it, at 27 and 42.
#[test]
fn smart_servos_collide() {
    for (servos, collide, channel) in [(true, 1, 18), (false, 27, 42)] {
        let mut world = world(17);
        if servos {
            world
                .research_upgrade(BLUE, "smart_servos")
                .expect("the research completes");
        }
        let viking = landed_viking_in(&mut world, at(20.5, 20.5), channel);
        let seen = timeline(
            &mut world,
            viking,
            ("assault_mode", ModeDirection::Leave),
            CollisionClass::AIR,
            None,
        );
        assert_eq!(seen.collided, Some(collide), "servos {servos}");
        assert_eq!(seen.settled, Some(channel), "servos {servos}");
    }
}

/// The shipped catalogs with `upgrades` in place of the shipped `upgrades.ron`.
fn load_with_upgrades(upgrades: &str) -> Result<RuntimeCatalogs, CatalogLoadError> {
    RuntimeCatalogs::from_texts(&CatalogTexts {
        factions: sim_fixtures::FACTIONS_RON,
        units: sim_fixtures::UNITS_RON,
        structures: sim_fixtures::STRUCTURES_RON,
        upgrades,
        faction_derivations: sim_fixtures::FACTION_DERIVATIONS_RON,
        movement_rules: sim_fixtures::MOVEMENT_RULES_RON,
        placement_rules: sim_fixtures::PLACEMENT_RULES_RON,
        creep_rules: sim_fixtures::CREEP_RULES_RON,
        statuses: sim_fixtures::STATUSES_RON,
        ability_effects: sim_fixtures::ABILITY_EFFECTS_RON,
    })
}

/// The shipped `upgrades.ron` with its first `from` replaced by `to`.
fn upgrades_with(from: &str, to: &str) -> String {
    let upgrades = sim_fixtures::UPGRADES_RON;
    assert!(upgrades.contains(from), "the shipped text has {from}");
    upgrades.replacen(from, to, 1)
}

/// The field a refused catalog names, if it was refused for a value.
fn refused_field(result: &Result<RuntimeCatalogs, CatalogLoadError>) -> Option<&str> {
    match result {
        Err(CatalogLoadError::Invalid {
            source: SimCoreError::CatalogInvalidValue { field, .. },
            ..
        }) => Some(field),
        _ => None,
    }
}

/// P-5 (D-2, the research half): a collide delta on a mode that authors no `Collide` tick (the
/// Thor analogue's), a lift-off delta that takes the tick below 0, and one that leaves it at the
/// researched take-off's end (27 − 9 = 18 of 18) are refused naming their field; one tick less
/// (17 of 18) and the shipped −27 load.
#[test]
fn a_collide_retiming_outside_its_channel_is_refused() {
    let shipped = "leave_collide_ticks_delta: -27";
    assert!(load_with_upgrades(sim_fixtures::UPGRADES_RON).is_ok());
    assert!(load_with_upgrades(&upgrades_with(shipped, "leave_collide_ticks_delta: -10")).is_ok());
    let cases = [
        (
            upgrades_with(
                "mode_name: \"high_impact\",",
                "mode_name: \"high_impact\", collide_ticks_delta: -1,",
            ),
            "ModifyModeTiming.collide_ticks_delta",
        ),
        (
            upgrades_with(shipped, "leave_collide_ticks_delta: -28"),
            "ModifyModeTiming.leave_collide_ticks_delta",
        ),
        (
            upgrades_with(shipped, "leave_collide_ticks_delta: -9"),
            "ModifyModeTiming.leave_collide_ticks_delta",
        ),
        (
            upgrades_with(
                shipped,
                "leave_collide_ticks_delta: -27, collide_ticks_delta: -1",
            ),
            "ModifyModeTiming.collide_ticks_delta",
        ),
    ];
    for (index, (upgrades, field)) in cases.iter().enumerate() {
        let result = load_with_upgrades(upgrades);
        assert_eq!(
            refused_field(&result),
            Some(*field),
            "case {index}: {result:?}"
        );
    }
}
