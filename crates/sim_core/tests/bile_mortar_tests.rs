//! # Integration Test: Bile Mortar, the mortar beetle's shell at a point
//!
//! The shipped Ravager analogue's shell and its Coven twin's, ordered by `PlayerCommand` and played
//! through `SimWorld::step`: it lands on the picked point 54 ticks after the cast and does 60 damage
//! to every body it touches there, whoever owns it, whatever has become of the caster; it breaks
//! force fields.
//!
//! The tests read the shipped catalog, so a data edit that breaks a rule fails here. Units are
//! named by slug in this test only (charter §3.3 governs production code).

#![allow(clippy::expect_used)]

use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AreaView, EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

const MORTAR: &str = "mortar_stag";
/// The Coven's twin.
const TWIN: &str = "necro_mortar";
const SHELL: &str = "Bile Mortar";
/// The Ultralisk and Mutalisk analogues, which survive a shell, and the Pylon analogue.
const GIANT: &str = "stag_behemoth";
const FLYER: &str = "sonic_bat";
const PYLON: &str = "psi_pylon_dome";

/// From the cast to the impact: 3 Normal s, `round_half_up(53.571)` ticks.
const DELAY: u32 = 54;
const DAMAGE: SimScalar = SimScalar::from_i32(60);

fn world() -> SimWorld {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
        .expect("invariant: a flat map");
    sim_fixtures::world(map, 0xB11E)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// Spawns `slug` holding position and disarmed, so that nothing but shells hurts anybody.
fn held(world: &mut SimWorld, slug: &str, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let kind = world.catalog.id_by_slug(slug).expect("a shipped unit");
    let archetype = world.catalog.get_mut(kind).expect("registered");
    archetype.weapon = None;
    archetype.ground_weapon = None;
    archetype.air_weapon = None;
    archetype.hp_regen_per_tick = SimScalar::ZERO;
    let id = world.spawn_unit(kind, owner, at(x, y)).expect("free");
    let entity = world.entities.get_mut(&id).expect("spawned");
    entity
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
}

fn steps(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step_with(world, Vec::new());
        let diagnostics: Vec<_> = world.drain_diagnostics().collect();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

fn ability(world: &SimWorld, caster: EntityId, name: &str) -> u8 {
    let kind = world.entities[&caster].unit_type_id;
    let abilities = &world.catalog.get(kind).expect("registered").abilities;
    let index = abilities.iter().position(|ability| ability.name == name);
    u8::try_from(index.expect("it has the ability")).expect("few abilities")
}

/// The owner of `casters` orders them together to use `name` at `(x, y)`; steps that one tick.
fn order(world: &mut SimWorld, casters: &[EntityId], name: &str, x: f32, y: f32) {
    let command = PlayerCommand {
        player_id: world.entities[&casters[0]].owner,
        entities: casters.to_vec(),
        order: UnitOrder::CastAbility {
            ability_index: ability(world, casters[0], name),
            target_pos: Some(at(x, y)),
            target_entity: None,
        },
        queue: false,
    };
    step_with(world, vec![command]);
}

/// Steps until `caster` has thrown (its cooldown runs), at most `limit` ticks; how many it took.
fn until_thrown(world: &mut SimWorld, caster: EntityId, limit: u32) -> u32 {
    let shell = usize::from(ability(world, caster, SHELL));
    let thrown = |world: &SimWorld| world.entities[&caster].ability_cooldowns[shell] > 0;
    (0..limit)
        .find(|_| {
            let done = thrown(world);
            if !done {
                steps(world, 1);
            }
            done
        })
        .expect("it throws")
}

/// Life and shields `id` has lost.
fn lost(world: &SimWorld, id: EntityId) -> SimScalar {
    let entity = &world.entities[&id];
    let archetype = world.catalog.get(entity.unit_type_id).expect("registered");
    let whole = entity.max_hp + archetype.max_shields;
    whole - entity.hp - entity.shields
}

/// The areas every client is shown.
fn areas(world: &mut SimWorld) -> Vec<AreaView> {
    world.build_render_snapshot().areas
}

/// Both factions' shell: shown as an area from the cast on, it lands on its tick and hurts both
/// players' units, on the ground and in the air, and a structure whose edge it touches; a unit
/// whose edge is out of its reach goes free.
#[test]
fn a_shell_lands_after_its_delay_on_everything_there() {
    for slug in [MORTAR, TWIN] {
        let mut world = world();
        let mortar = held(&mut world, slug, BLUE, 20.0, 20.0);
        let enemy = held(&mut world, GIANT, RED, 27.0, 20.0);
        let own_flyer = held(&mut world, FLYER, BLUE, 27.6, 20.2);
        let bystander = held(&mut world, GIANT, RED, 27.0, 24.0);
        let kind = world.catalog.id_by_slug(PYLON).expect("shipped");
        // Cells 28 and 29: its near edge lies half a unit from the point.
        let pylon = world.spawn_structure(kind, RED, 28, 20).expect("free");
        order(&mut world, &[mortar], SHELL, 27.6, 20.8);
        until_thrown(&mut world, mortar, 5);
        let area = areas(&mut world)[0];
        assert_eq!((area.center[0], area.owner), (27.6, BLUE), "{slug}");
        // `until_thrown` looks after the tick of the cast.
        steps(&mut world, DELAY - 1);
        assert_eq!(
            lost(&world, enemy),
            SimScalar::ZERO,
            "{slug}: not before its time"
        );
        steps(&mut world, 1);
        for hit in [enemy, own_flyer, pylon] {
            assert_eq!(lost(&world, hit), DAMAGE, "{slug}: {hit:?}");
        }
        assert_eq!(lost(&world, bystander), SimScalar::ZERO, "{slug}");
        assert!(areas(&mut world).is_empty(), "{slug}: one shell only");
        steps(&mut world, DELAY);
        assert_eq!(lost(&world, enemy), DAMAGE, "{slug}");
    }
}

/// Who has left is spared and who has come is hit, and the caster's death changes nothing.
#[test]
fn it_hits_who_is_there_when_it_lands_even_if_its_caster_is_dead() {
    let mut world = world();
    let mortar = held(&mut world, MORTAR, BLUE, 20.0, 20.0);
    let leaver = held(&mut world, GIANT, RED, 27.0, 20.0);
    let comer = held(&mut world, GIANT, RED, 27.0, 28.0);
    order(&mut world, &[mortar], SHELL, 27.0, 20.0);
    until_thrown(&mut world, mortar, 5);
    steps(&mut world, 10);
    world.entities.get_mut(&mortar).expect("alive").hp = SimScalar::ZERO;
    steps(&mut world, 10);
    assert!(!world.entities.contains_key(&mortar));
    world.entities.get_mut(&leaver).expect("alive").position = at(27.0, 12.0);
    world.entities.get_mut(&comer).expect("alive").position = at(27.0, 20.0);
    steps(&mut world, DELAY - 20);
    assert_eq!(
        (lost(&world, leaver), lost(&world, comer)),
        (SimScalar::ZERO, DAMAGE)
    );
}

/// Out of range the caster walks until the point lies 9 from its edge, then throws; walking away
/// after does not move the shell.
#[test]
fn a_far_point_is_walked_to_and_a_caster_that_leaves_changes_nothing() {
    let mut world = world();
    let mortar = held(&mut world, MORTAR, BLUE, 15.0, 20.0);
    let enemy = held(&mut world, GIANT, RED, 30.0, 20.0);
    order(&mut world, &[mortar], SHELL, 30.0, 20.0);
    assert!(until_thrown(&mut world, mortar, 100) > 20);
    let gap = 30.0 - world.entities[&mortar].position.x.to_f32();
    assert!((9.0..=9.76).contains(&gap), "thrown from {gap}");
    let away = PlayerCommand {
        player_id: BLUE,
        entities: vec![mortar],
        order: UnitOrder::Move {
            target: at(10.0, 20.0),
        },
        queue: false,
    };
    step_with(&mut world, vec![away]);
    steps(&mut world, DELAY - 1);
    assert_eq!(lost(&world, enemy), DAMAGE);
    assert!(world.entities[&mortar].position.x.to_f32() < 20.0);
}

/// One click throws one shell, from the nearest mortar that is ready; none is ready again before
/// its cooldown is over, and a burrowed one refuses.
#[test]
fn a_click_takes_the_nearest_ready_mortar() {
    let mut world = world();
    let near = held(&mut world, MORTAR, BLUE, 22.0, 20.0);
    let far = held(&mut world, MORTAR, BLUE, 19.0, 20.0);
    let shell = ability(&world, near, SHELL);
    let point = Some(at(27.0, 20.0));
    let ready =
        |world: &SimWorld, id: EntityId| world.would_accept_cast_order(id, shell, point, None);
    order(&mut world, &[far, near], SHELL, 27.0, 20.0);
    until_thrown(&mut world, near, 5);
    assert!(!ready(&world, near) && ready(&world, far));
    order(&mut world, &[far, near], SHELL, 27.0, 20.0);
    until_thrown(&mut world, far, 5);
    assert!(!ready(&world, near) && !ready(&world, far));
    assert_eq!(areas(&mut world).len(), 2);
    let cooldown = u32::from(
        world
            .catalog
            .get(world.entities[&near].unit_type_id)
            .expect("registered")
            .abilities[usize::from(shell)]
        .cooldown_ticks,
    );
    steps(&mut world, cooldown);
    assert!(ready(&world, near) && ready(&world, far));
    let burrowed = world.entities.get_mut(&near).expect("alive");
    burrowed.active_mode = Some("burrowed".to_owned());
    assert!(!ready(&world, near), "not from under the ground");
}

/// A shell on the edge of a force field ends it for whoever stands before it; one beside it does
/// not.
#[test]
fn a_shell_breaks_the_force_field_it_touches() {
    for (x, breaks) in [(33.9, true), (34.2, false)] {
        let mut world = world();
        let sentry = held(&mut world, "prism_weaver", RED, 32.0, 26.0);
        world.entities.get_mut(&sentry).expect("alive").energy = SimScalar::from_i32(200);
        let mortar = held(&mut world, MORTAR, BLUE, 32.0, 14.0);
        order(&mut world, &[sentry], "Force Field", 32.0, 20.0);
        order(&mut world, &[mortar], SHELL, x, 20.0);
        until_thrown(&mut world, mortar, 5);
        steps(&mut world, DELAY - 1);
        assert_eq!(areas(&mut world).len(), 2, "the field and the shell");
        steps(&mut world, 2);
        let left = areas(&mut world).len();
        assert_eq!(left, usize::from(!breaks), "at {x}");
    }
}
