//! Neural Parasite on the shipped catalog (plan `2026-12-08-control-spells` §7, P-20 to P-26,
//! WP3): its admission, the tentacle and the control it gives, what a controlled unit may and
//! may not do, how the channel breaks and control returns, a controlled hangar unit's members,
//! the supply ledger under a transfer, and a tentacle whose target dies in flight.
//!
//! Units are named by slug, as tests may. The one scratch change (P-20's heroic target) sets the
//! `Heroic` attribute on a shipped archetype picked by slug.

#![allow(clippy::expect_used, clippy::too_many_lines)]

#[path = "support/effect_world.rs"]
mod support;

use sim_core::economy::GameCommandError;
use sim_core::movement::MovementAdmissionError;
use sim_core::world::channels::ChannelEnd;
use sim_core::SimWorld;
use sim_types::{
    AttributeFlags, EntityId, PlayerCommand, PlayerId, PlayerSlot, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, VisibilityState,
};

const BLUE: u8 = 0;
const RED: u8 = 1;

/// The ability's name in the shipped catalog.
const PARASITE: &str = "Neural Parasite";
/// The research that unlocks it.
const RESEARCH: &str = "neural_parasite";
/// Ticks control lasts from the impact: the hold's last period, `round_half_up(30 × 8.928571)`,
/// which is also where the 267.857-tick status runs out.
const HOLD: u32 = 268;

fn world() -> SimWorld {
    let mut w = support::world("", "");
    // One tick computes vision, which a cast on an enemy needs (plan D-7.7).
    step(&mut w);
    w
}

fn n(value: i32) -> SimScalar {
    SimScalar::from_i32(value)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn spawn(w: &mut SimWorld, slug: &str, owner: u8, x: f32, y: f32) -> EntityId {
    let kind = w.catalog.id_by_slug(slug).expect("a shipped unit");
    w.spawn_unit(kind, PlayerId(owner), at(x, y))
        .expect("invariant: a free spot")
}

/// Spawns `slug` for `owner` at `(x, y)` holding position.
fn held(w: &mut SimWorld, slug: &str, owner: u8, x: f32, y: f32) -> EntityId {
    let id = spawn(w, slug, owner, x, y);
    w.entities
        .get_mut(&id)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

/// An Infestor analogue for `owner` at `(x, y)` with full energy, holding position, its
/// owner having researched Neural Parasite.
fn infestor(w: &mut SimWorld, owner: u8, x: f32, y: f32) -> EntityId {
    let id = held(w, "mycelium_shaman", owner, x, y);
    w.entities.get_mut(&id).expect("spawned").energy = n(200);
    let researched = w
        .player_upgrade_state(PlayerId(owner))
        .is_some_and(|state| state.completed_upgrade_slugs.contains(RESEARCH));
    if !researched {
        w.research_upgrade(PlayerId(owner), RESEARCH)
            .expect("the research exists");
    }
    id
}

/// The index of Neural Parasite in `caster`'s archetype.
fn parasite_index(w: &SimWorld, caster: EntityId) -> u8 {
    let arch = w
        .catalog
        .get(w.entities[&caster].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == PARASITE)
        .expect("the Infestor analogue has Neural Parasite");
    u8::try_from(index).expect("few abilities")
}

/// Casts Neural Parasite by `caster` on `target` between ticks; whether it was admitted.
fn parasite(w: &mut SimWorld, caster: EntityId, target: EntityId) -> bool {
    let index = parasite_index(w, caster);
    w.execute_ability(caster, index, None, Some(target))
}

fn admits(w: &SimWorld, caster: EntityId, target: EntityId) -> bool {
    w.would_accept_cast_order(caster, parasite_index(w, caster), None, Some(target))
}

/// Steps once and checks the tick raised no diagnostic and the supply ledger holds.
fn step_with(w: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(w.current_tick);
    w.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = w.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    w.validate_supply_ledger()
        .expect("the supply ledger holds every tick");
}

fn step(w: &mut SimWorld) {
    step_with(w, Vec::new());
}

fn steps(w: &mut SimWorld, count: u32) {
    for _ in 0..count {
        step(w);
    }
}

fn command(player: u8, unit: EntityId, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(player),
        entities: vec![unit],
        order,
        queue: false,
    }
}

fn owner(w: &SimWorld, unit: EntityId) -> PlayerId {
    w.entities[&unit].owner
}

fn controlled(w: &SimWorld, unit: EntityId) -> bool {
    let status = w
        .catalog
        .spells()
        .status_id("neural_parasite")
        .expect("the status");
    w.effects().has_status(unit, status)
}

/// The reason the channel of `caster` ended in the last tick, if it did.
fn ended(w: &SimWorld, caster: EntityId) -> Option<ChannelEnd> {
    w.channel_ends()
        .iter()
        .find(|record| record.caster == caster)
        .map(|record| record.reason)
}

fn channelling(w: &SimWorld, unit: EntityId) -> bool {
    w.entities
        .get(&unit)
        .is_some_and(|entity| entity.channel.is_some())
}

fn radius(w: &SimWorld, unit: EntityId) -> SimScalar {
    w.catalog
        .get(w.entities[&unit].unit_type_id)
        .expect("registered")
        .collision_radius
}

/// The outcome errors of the last tick's game commands.
fn refusals(w: &SimWorld) -> Vec<GameCommandError> {
    w.game_command_outcomes()
        .iter()
        .filter_map(|outcome| outcome.result.clone().err())
        .collect()
}

/// Casts on `target` and steps until the tentacle lands (the target changes hands); returns
/// the impact tick.
fn take(w: &mut SimWorld, caster: EntityId, target: EntityId) -> u32 {
    let before = owner(w, target);
    assert!(parasite(w, caster, target), "the cast is admitted");
    (0..60)
        .find_map(|_| {
            step(w);
            (owner(w, target) != before).then_some(w.current_tick)
        })
        .expect("the tentacle lands within 60 ticks")
}

/// P-20: refused before the research and with under 100 energy; range 8 edge to edge; refused
/// on a structure, a heroic unit, an own unit, a transport with cargo, the Ultralisk analogue
/// (innate `frenzy`) and a controlled unit; allowed on an air unit and on the massive Thor
/// analogue.
#[test]
fn p20_cost_range_research_and_targets() {
    let mut w = world();
    let caster = held(&mut w, "mycelium_shaman", BLUE, 10.0, 20.0);
    w.entities.get_mut(&caster).expect("spawned").energy = n(200);
    let marine = held(&mut w, "pulse_bot", RED, 16.0, 20.0);
    steps(&mut w, 2);
    assert!(!admits(&w, caster, marine), "locked before the research");
    w.research_upgrade(PlayerId(BLUE), RESEARCH)
        .expect("the research exists");
    assert!(admits(&w, caster, marine), "unlocked by the research");
    w.entities.get_mut(&caster).expect("alive").energy = SimScalar::from_num(99.9);
    assert!(!admits(&w, caster, marine), "under 100 energy");
    w.entities.get_mut(&caster).expect("alive").energy = n(100);
    assert!(admits(&w, caster, marine), "100 energy");

    // Range: 8 + both radii between centres.
    let index = parasite_index(&w, caster);
    let reach = n(8) + radius(&w, caster) + radius(&w, marine);
    let place = |w: &mut SimWorld, x: SimScalar| {
        w.entities.get_mut(&marine).expect("alive").position = SimVec2::new(x, n(20));
    };
    place(&mut w, n(10) + reach + SimScalar::from_num(0.01));
    assert!(!w.would_admit_cast(caster, index, None, Some(marine)));
    place(&mut w, n(10) + reach);
    assert!(w.would_admit_cast(caster, index, None, Some(marine)));
    place(&mut w, n(16));

    let own = held(&mut w, "pulse_bot", BLUE, 10.0, 24.0);
    let ultralisk = held(&mut w, "stag_behemoth", RED, 10.0, 14.0);
    let thor = held(&mut w, "colossus_mech", RED, 4.0, 20.0);
    let flyer = held(&mut w, "flying_saucer", RED, 14.0, 26.0);
    let dome = w.catalog.id_by_slug("capacitor_dome").expect("a structure");
    let structure = w
        .spawn_structure(dome, PlayerId(RED), 10, 26)
        .expect("a free site");
    let shuttle = held(&mut w, "repair_shuttle", RED, 6.0, 26.0);
    let empty_shuttle = held(&mut w, "repair_shuttle", RED, 14.0, 14.0);
    let cargo = spawn(&mut w, "pulse_bot", RED, 6.0, 27.0);
    assert!(w.load_unit_into_transport(cargo, shuttle));
    steps(&mut w, 2);
    assert!(!admits(&w, caster, caster), "not itself");
    assert!(!admits(&w, caster, own), "not an own unit");
    assert!(!admits(&w, caster, structure), "not a structure");
    assert!(!admits(&w, caster, ultralisk), "not a frenzied unit");
    assert!(!admits(&w, caster, shuttle), "not a transport with cargo");
    assert!(admits(&w, caster, empty_shuttle), "an empty transport");
    assert!(admits(&w, caster, flyer), "an air unit");
    assert!(
        admits(&w, caster, thor),
        "a massive unit that is not frenzied"
    );

    // A heroic unit (scratch: the marine's archetype made heroic).
    let kind = w.entities[&marine].unit_type_id;
    w.catalog
        .get_mut(kind)
        .expect("registered")
        .attributes
        .insert(AttributeFlags::HEROIC);
    assert!(!admits(&w, caster, marine), "not a heroic unit");
    w.catalog
        .get_mut(kind)
        .expect("registered")
        .attributes
        .remove(AttributeFlags::HEROIC);

    // A controlled unit is not taken again (V-10, refused here).
    let second = infestor(&mut w, BLUE, 12.0, 22.0);
    take(&mut w, caster, marine);
    assert_eq!(owner(&w, marine), PlayerId(BLUE));
    let counter = infestor(&mut w, RED, 20.0, 20.0);
    steps(&mut w, 1);
    assert!(
        !admits(&w, counter, marine),
        "its own owner cannot take it back"
    );
    assert!(!admits(&w, second, marine), "an own controlled unit");
    assert!(!parasite(&mut w, counter, marine));
    assert_eq!(w.entities[&counter].energy, n(200), "nothing paid");
}

/// P-21: the tentacle flies at 0.672 per tick; control starts on the impact tick and lasts 268
/// ticks; the supply ledger is unchanged for both players and the controlled unit's sight is its
/// controller's.
#[test]
fn p21_the_tentacle_control_supply_and_vision() {
    let mut w = world();
    let caster = infestor(&mut w, BLUE, 10.0, 20.0);
    let marine = held(&mut w, "pulse_bot", RED, 18.0, 20.0);
    steps(&mut w, 2);
    let supply = |w: &SimWorld, player: u8| {
        w.player_resources[PlayerSlot::ALL[usize::from(player)]].supply_used
    };
    let (blue_supply, red_supply) = (supply(&w, BLUE), supply(&w, RED));
    assert!(parasite(&mut w, caster, marine));
    assert_eq!(w.entities[&caster].energy, n(100), "100 energy paid");
    let mut last: Option<SimVec2> = None;
    let impact = loop {
        step(&mut w);
        if owner(&w, marine) == PlayerId(BLUE) {
            break w.current_tick;
        }
        let missile = w.effects().missiles().first().expect("the tentacle flies");
        if let Some(previous) = last {
            let travelled = (missile.position - previous).length();
            assert!(
                (travelled - SimScalar::from_num(0.672)).abs() < SimScalar::from_num(0.001),
                "0.672 per tick, flew {travelled:?}"
            );
        }
        last = Some(missile.position);
        assert!(w.current_tick < 60, "the tentacle lands");
    };
    assert!(last.is_some(), "the tentacle flew at least one tick");
    assert!(w.effects().missiles().is_empty(), "it is gone on impact");
    assert_eq!(w.entities[&marine].controlled_from, Some(PlayerId(RED)));
    assert_eq!(w.entities[&marine].supply_owner(), PlayerId(RED));
    assert!(channelling(&w, caster));

    // The controller sees what the unit sees: walked away from every other blue unit.
    step_with(
        &mut w,
        vec![command(
            BLUE,
            marine,
            UnitOrder::Move {
                target: at(18.0, 30.0),
            },
        )],
    );
    let mut held_ticks = 1;
    while owner(&w, marine) == PlayerId(BLUE) {
        assert_eq!(supply(&w, BLUE), blue_supply, "the controller's ledger");
        assert_eq!(supply(&w, RED), red_supply, "the original owner's ledger");
        step(&mut w);
        held_ticks += 1;
        assert!(held_ticks <= HOLD + 1, "control ends");
    }
    assert_eq!(w.current_tick - impact, HOLD, "control lasts 268 ticks");
    assert_eq!(ended(&w, caster), Some(ChannelEnd::Finished));
    assert_eq!(owner(&w, marine), PlayerId(RED));
    assert_eq!(w.entities[&marine].controlled_from, None);
    assert!(!controlled(&w, marine));
    assert!(w.entities[&marine].order_queue.is_empty(), "no orders");
    assert_eq!(
        (supply(&w, BLUE), supply(&w, RED)),
        (blue_supply, red_supply)
    );
}

/// P-21 (sight): while controlled, the unit's sight is its controller's and not its owner's.
#[test]
fn p21_the_controller_sees_with_the_unit() {
    let mut w = world();
    let caster = infestor(&mut w, BLUE, 10.0, 10.0);
    let marine = held(&mut w, "pulse_bot", RED, 17.0, 10.0);
    // A red unit far away keeps RED in the game; nothing blue is near (40, 40).
    held(&mut w, "pulse_bot", RED, 55.0, 55.0);
    steps(&mut w, 2);
    take(&mut w, caster, marine);
    w.entities.get_mut(&marine).expect("alive").position = at(16.0, 20.0);
    steps(&mut w, 2);
    let cell = |w: &SimWorld, player: u8| {
        let p = w.entities[&marine].position;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a cell index of a small positive test position"
        )]
        let (x, y) = (p.x.to_f32() as u32, p.y.to_f32() as u32);
        w.vision_maps[PlayerSlot::ALL[usize::from(player)]].visibility_at(x, y + 3)
    };
    assert_eq!(
        cell(&w, BLUE),
        VisibilityState::Visible,
        "its controller sees"
    );
    assert_ne!(
        cell(&w, RED),
        VisibilityState::Visible,
        "its owner does not"
    );
}

/// P-22: the controller moves it, attacks and casts with it from its own energy; its original
/// owner's commands are refused; it cannot board, load or unload, morph or build.
#[test]
fn p22_what_a_controlled_unit_does() {
    let mut w = world();
    let caster = infestor(&mut w, BLUE, 10.0, 20.0);
    let shaman = infestor(&mut w, RED, 17.0, 20.0);
    let victim = held(&mut w, "pulse_bot", RED, 22.0, 26.0);
    steps(&mut w, 2);
    take(&mut w, caster, shaman);
    // The original owner's command is refused.
    step_with(
        &mut w,
        vec![command(
            RED,
            shaman,
            UnitOrder::Move {
                target: at(30.0, 20.0),
            },
        )],
    );
    assert!(
        w.movement_outcomes()
            .iter()
            .any(|outcome| outcome.result == Err(MovementAdmissionError::ForeignRecipient(shaman))),
        "the original owner's move is refused"
    );
    assert!(w.entities[&shaman].order_queue.is_empty());
    // The controller casts its Fungal Growth with its own energy on its owner's unit.
    let before = w.entities[&shaman].energy;
    let fungal = 0;
    let victim_at = w.entities[&victim].position;
    assert!(w.execute_ability(shaman, fungal, Some(victim_at), None));
    assert!(w.entities[&shaman].energy < before, "its own energy");
    // The controller moves it.
    let start = w.entities[&shaman].position;
    step_with(
        &mut w,
        vec![command(
            BLUE,
            shaman,
            UnitOrder::Move {
                target: at(17.0, 24.0),
            },
        )],
    );
    steps(&mut w, 5);
    assert_ne!(w.entities[&shaman].position, start, "it moves");

    // An attack by a controlled armed unit.
    let marine = held(&mut w, "pulse_bot", RED, 14.0, 16.0);
    let caster2 = infestor(&mut w, BLUE, 8.0, 14.0);
    steps(&mut w, 2);
    take(&mut w, caster2, marine);
    let life = w.entities[&victim].hp;
    step_with(
        &mut w,
        vec![command(BLUE, marine, UnitOrder::attack(victim))],
    );
    steps(&mut w, 40);
    assert!(w.entities[&victim].hp < life, "it attacks its owner's unit");

    // Board, load and unload, morph and build are refused.
    let shuttle = held(&mut w, "repair_shuttle", BLUE, 15.0, 16.0);
    steps(&mut w, 1);
    step_with(
        &mut w,
        vec![command(BLUE, marine, UnitOrder::Load { carrier: shuttle })],
    );
    steps(&mut w, 30);
    assert!(
        !w.entities[&marine].is_loaded_in_transport(),
        "it never boards"
    );
    let red_shuttle = held(&mut w, "repair_shuttle", RED, 30.0, 30.0);
    let caster3 = infestor(&mut w, BLUE, 24.0, 30.0);
    steps(&mut w, 2);
    take(&mut w, caster3, red_shuttle);
    let mine = held(&mut w, "pulse_bot", BLUE, 31.0, 31.0);
    steps(&mut w, 1);
    step_with(
        &mut w,
        vec![command(
            BLUE,
            red_shuttle,
            UnitOrder::LoadUnit { passenger: mine },
        )],
    );
    assert!(
        refusals(&w).contains(&GameCommandError::SuppressedOrder(red_shuttle)),
        "it loads nobody: {:?}",
        refusals(&w)
    );
    step_with(
        &mut w,
        vec![command(
            BLUE,
            mine,
            UnitOrder::Load {
                carrier: red_shuttle,
            },
        )],
    );
    assert!(
        refusals(&w).contains(&GameCommandError::SuppressedOrder(red_shuttle)),
        "nobody boards it: {:?}",
        refusals(&w)
    );
    step_with(
        &mut w,
        vec![command(BLUE, red_shuttle, UnitOrder::UnloadAll)],
    );
    assert!(refusals(&w).contains(&GameCommandError::SuppressedOrder(red_shuttle)));

    // A morph (the Hydralisk analogue into its Lurker) and a build (the Drone analogue).
    let hydra = held(&mut w, "thorn_viper", RED, 40.0, 20.0);
    let drone = held(&mut w, "nectar_worker", RED, 40.0, 30.0);
    let caster4 = infestor(&mut w, BLUE, 34.0, 20.0);
    let caster5 = infestor(&mut w, BLUE, 34.0, 30.0);
    steps(&mut w, 2);
    take(&mut w, caster4, hydra);
    take(&mut w, caster5, drone);
    let hydra_arch = w
        .catalog
        .get(w.entities[&hydra].unit_type_id)
        .expect("registered");
    let into = hydra_arch
        .capabilities
        .morphs
        .first()
        .and_then(|morph| w.catalog.id_by_slug(&morph.into))
        .expect("the Hydralisk analogue morphs");
    step_with(
        &mut w,
        vec![command(BLUE, hydra, UnitOrder::Morph { into })],
    );
    assert_eq!(
        refusals(&w),
        vec![GameCommandError::SuppressedOrder(hydra)],
        "it does not morph"
    );
    let faction = w
        .catalog
        .get(w.entities[&drone].unit_type_id)
        .expect("registered")
        .faction;
    let structure_type = w
        .catalog
        .archetypes()
        .find(|arch| {
            arch.faction == faction
                && matches!(arch.shape, sim_types::ShapeKind::BuildingDome { .. })
        })
        .map(|arch| arch.unit_type_id)
        .expect("a structure of the drone's faction");
    step_with(
        &mut w,
        vec![command(
            BLUE,
            drone,
            UnitOrder::Build {
                structure_type,
                cell_x: 44,
                cell_y: 40,
            },
        )],
    );
    assert_eq!(
        refusals(&w),
        vec![GameCommandError::SuppressedOrder(drone)],
        "it does not build"
    );
}

/// P-23: the channel breaks when the controller walks the unit beyond 8 + 5, when the Infestor
/// analogue dies and on Cancel; control returns on the break tick and the unit has no orders.
#[test]
fn p23_the_channel_breaks_and_control_returns() {
    // Walked beyond reach.
    let mut w = world();
    let caster = infestor(&mut w, BLUE, 10.0, 20.0);
    let marine = held(&mut w, "pulse_bot", RED, 17.0, 20.0);
    steps(&mut w, 2);
    take(&mut w, caster, marine);
    step_with(
        &mut w,
        vec![command(
            BLUE,
            marine,
            UnitOrder::Move {
                target: at(40.0, 20.0),
            },
        )],
    );
    let reach = n(13) + radius(&w, caster) + radius(&w, marine);
    let distance =
        |w: &SimWorld| (w.entities[&marine].position - w.entities[&caster].position).length();
    loop {
        step(&mut w);
        // The reap's channel pass runs after this tick's movement, so the distance the tick
        // ends with decides.
        if owner(&w, marine) == PlayerId(RED) {
            assert_eq!(ended(&w, caster), Some(ChannelEnd::OutOfReach));
            assert!(distance(&w) > reach, "not before it is beyond reach");
            break;
        }
        assert!(distance(&w) <= reach, "it holds within reach");
        assert!(w.current_tick < 400, "the walk breaks the channel");
    }
    assert!(w.entities[&marine].order_queue.is_empty(), "no orders");
    assert!(!controlled(&w, marine));

    // The Infestor analogue dies.
    let mut w = world();
    let caster = infestor(&mut w, BLUE, 10.0, 20.0);
    let marine = held(&mut w, "pulse_bot", RED, 17.0, 20.0);
    steps(&mut w, 2);
    take(&mut w, caster, marine);
    steps(&mut w, 10);
    w.entities.get_mut(&caster).expect("alive").hp = SimScalar::ZERO;
    step(&mut w);
    assert_eq!(ended(&w, caster), Some(ChannelEnd::CasterDied));
    assert_eq!(owner(&w, marine), PlayerId(RED));
    assert!(w.entities[&marine].order_queue.is_empty());

    // Cancel.
    let mut w = world();
    let caster = infestor(&mut w, BLUE, 10.0, 20.0);
    let marine = held(&mut w, "pulse_bot", RED, 17.0, 20.0);
    steps(&mut w, 2);
    take(&mut w, caster, marine);
    step_with(
        &mut w,
        vec![command(
            BLUE,
            marine,
            UnitOrder::Move {
                target: at(17.0, 24.0),
            },
        )],
    );
    step_with(
        &mut w,
        vec![command(BLUE, caster, UnitOrder::CancelChannel)],
    );
    assert_eq!(ended(&w, caster), Some(ChannelEnd::Cancelled));
    assert_eq!(owner(&w, marine), PlayerId(RED));
    assert_eq!(w.entities[&marine].controlled_from, None);
    assert!(
        w.entities[&marine].order_queue.is_empty(),
        "the controller's move is gone"
    );
}

/// P-24: a controlled Carrier analogue's interceptors, launched and docked, change owner with it
/// and back; the hangar invariant (every member its hangar's owner) holds every tick.
#[test]
fn p24_hangar_members_follow_their_hangar() {
    let mut w = world();
    let carrier = spawn(&mut w, "mothership_carrier", RED, 20.0, 20.0);
    let bait = held(&mut w, "pulse_bot", BLUE, 26.0, 20.0);
    steps(&mut w, 2);
    step_with(&mut w, vec![command(RED, carrier, UnitOrder::attack(bait))]);
    let members = |w: &SimWorld| -> Vec<EntityId> {
        w.entities
            .values()
            .filter(|unit| {
                unit.hangar_link()
                    .is_some_and(|link| link.hangar == carrier)
            })
            .map(|unit| unit.id)
            .collect()
    };
    for _ in 0..200 {
        step(&mut w);
        if members(&w).len() >= 2 {
            break;
        }
    }
    assert!(members(&w).len() >= 2, "premise: interceptors are out");
    let docked = |w: &SimWorld| {
        w.entities[&carrier]
            .hangar()
            .map_or(0, |state| state.docked.len())
    };
    assert!(docked(&w) > 0, "premise: some are docked");
    // The bait is spared so the carrier stays engaged; the caster comes in range.
    w.entities.get_mut(&bait).expect("alive").hp = n(10_000);
    let caster = infestor(&mut w, BLUE, 14.0, 20.0);
    steps(&mut w, 1);
    take(&mut w, caster, carrier);
    let check = |w: &SimWorld, expected: PlayerId| {
        assert_eq!(owner(w, carrier), expected);
        for member in members(w) {
            assert_eq!(owner(w, member), expected, "member {member:?}");
        }
    };
    check(&w, PlayerId(BLUE));
    assert!(docked(&w) > 0, "docked members stay docked");
    // While controlled, members keep its owner every tick (launched anew ones too).
    for _ in 0..40 {
        step(&mut w);
        check(&w, PlayerId(BLUE));
    }
    step_with(
        &mut w,
        vec![command(BLUE, caster, UnitOrder::CancelChannel)],
    );
    check(&w, PlayerId(RED));
    for _ in 0..40 {
        step(&mut w);
        check(&w, PlayerId(RED));
    }
}

/// P-25: a controlled unit killed by its original owner's units refunds its original owner's
/// supply; the ledger holds every tick (checked by every step).
#[test]
fn p25_a_controlled_unit_that_dies_refunds_its_owner() {
    let mut w = world();
    let caster = infestor(&mut w, BLUE, 10.0, 20.0);
    let marine = held(&mut w, "pulse_bot", RED, 17.0, 20.0);
    let killers: Vec<EntityId> = [17.0, 19.0, 21.0, 23.0]
        .into_iter()
        .map(|y| held(&mut w, "pulse_bot", RED, 22.0, y))
        .collect();
    steps(&mut w, 2);
    let supply = |w: &SimWorld, player: u8| {
        w.player_resources[PlayerSlot::ALL[usize::from(player)]].supply_used
    };
    let (blue, red) = (supply(&w, BLUE), supply(&w, RED));
    take(&mut w, caster, marine);
    let cost = w
        .catalog
        .get(w.entities[&marine].unit_type_id)
        .expect("registered")
        .supply_cost;
    let orders: Vec<_> = killers
        .iter()
        .map(|&killer| command(RED, killer, UnitOrder::attack(marine)))
        .collect();
    step_with(&mut w, orders);
    for _ in 0..200 {
        if !w.entities.contains_key(&marine) {
            break;
        }
        step(&mut w);
    }
    assert!(!w.entities.contains_key(&marine), "it was killed");
    assert_eq!(supply(&w, BLUE), blue, "the controller gains nothing");
    assert_eq!(
        supply(&w, RED),
        red.checked_sub(cost).expect("red counted it"),
        "the original owner is refunded"
    );
    assert!(
        !channelling(&w, caster),
        "the channel ended with its target"
    );
}

/// P-26: a tentacle whose target dies in flight is removed without effect and ends the channel
/// (`TargetLost`).
#[test]
fn p26_a_target_dying_in_flight_ends_the_channel() {
    let mut w = world();
    let caster = infestor(&mut w, BLUE, 10.0, 20.0);
    let marine = held(&mut w, "pulse_bot", RED, 18.0, 20.0);
    steps(&mut w, 2);
    assert!(parasite(&mut w, caster, marine));
    step(&mut w);
    assert_eq!(w.effects().missiles().len(), 1, "the tentacle flies");
    w.entities.get_mut(&marine).expect("alive").hp = SimScalar::ZERO;
    step(&mut w);
    assert_eq!(ended(&w, caster), Some(ChannelEnd::TargetLost));
    assert!(w.effects().missiles().is_empty(), "the tentacle is removed");
    assert!(!channelling(&w, caster));
    assert!(w.effects().persistents().is_empty(), "no hold was created");
}
