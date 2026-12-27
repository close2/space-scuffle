//! The Sylvan Swarm's command cards played live on its shipped start (plan
//! `2026-12-15-swarm-playable` WP6, D-11, P-16; Q0182 (b)).
//!
//! # Responsibility
//! Boots the production client on the shipped `swarm_skirmish` scenario from the shipped assets
//! root, as a player gets it, and plays the Swarm's larva economy through real input:
//! - the town hall's card shows its larva line and, once a Queen analogue injects it, the inject
//!   timer, and the focus shows the interim placeholder line naming its donor exactly when the
//!   hall is listed as an interim placeholder (D-6);
//! - clicking one larva selects its town hall's standing larva and no other unit (D-10, B-281);
//! - a train press from that selection orders `Produce` on the town hall, and the simulation turns
//!   a larva into an egg, whose card offers only its cancel;
//! - a unit with a cocoon morph, given its required structures, morphs by its card key into a
//!   cocoon, whose card offers only its cancel;
//! - creep stands round the town hall from the start, and the player knows it (B-63a); the
//!   creep's rendering on a Swarm start is captured by `creep_gpu_tests.rs`
//!   `creep_is_drawn_remembered_and_tinted_on_a_swarm_start`, a GPU child through
//!   `support/gpu_run.rs`;
//! - a cast that lays a structure has the translucent marker of an ordered building on its site,
//!   from the order (paused too) until the structure is laid or the order ends;
//! - a cast refused on arrival and a builder consumed with buildings queued behind each give the
//!   dropped-building notice, its alert and its minimap ring.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer.
//!
//! # Invariants
//! - Rows are found by their data (a larva spawner, a cocoon morph, the unit that lays the
//!   creep tumor), never by a slug (charter §3.3). The inject is the Queen analogue's ability
//!   whose effect queues larva, found through the effect catalog.
//! - Setup may fund the player, spawn larva, units and structures and set a unit's energy
//!   through `world_mut`, as the harness allows. Every order under test arrives through an input
//!   event.
//! - The Swarm's identities without their own g3 atlas show interim placeholder media (Q0223
//!   (b)); the placeholder list says which.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, Harness, LOCAL_PLAYER};
use bevy::prelude::*;
use client::battle_hud::card::{CardAction, CardLabel, CommandCard};
use client::battle_hud::feed::BattleFeed;
use client::battle_hud::first_hint::LARVA_HINT_SECONDS;
use client::battle_hud::match_notices::MatchNotices;
use client::battle_hud::model::HudModel;
use client::battle_hud::planned_sites::PlannedSiteMarker;
use client::battle_input::command_mode::CommandMode;
use client::battle_pipeline::session::BattleSession;
use client::minimap::alerts::{AlertKind, AlertLog};
use client::ClientMode;
use sim_types::{
    AbilityEffectSpec, BuildSite, EntityId, PeonRule, PlayerCommand, ShapeKind, SimScalar,
    UnitOrder, UnitTypeId,
};

/// The shipped Swarm start (plan D-7).
const SWARM_SCENARIO: &str = "scenarios/swarm_skirmish.ron";
/// More of each resource than any test spends.
const RICH: u32 = 100_000;
/// The larva staged at the town hall.
const LARVA: usize = 3;

fn swarm() -> Harness {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SWARM_SCENARIO);
    let hall = hall(&harness);
    let at = harness.simulated_position(hall);
    harness.look_at(at);
    harness
}

fn model(harness: &Harness) -> &HudModel {
    harness.app.world().resource::<HudModel>()
}

fn card(harness: &Harness) -> &CommandCard {
    harness.app.world().resource::<CommandCard>()
}

fn pending(harness: &Harness) -> Vec<PlayerCommand> {
    harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .pending_commands()
        .map(|(_, command)| command.clone())
        .collect()
}

/// The local player's town hall: its structure that spawns larva.
fn hall(harness: &Harness) -> EntityId {
    let world = harness.world();
    world
        .entities
        .values()
        .find(|unit| {
            unit.owner == LOCAL_PLAYER
                && world
                    .catalog
                    .get(unit.unit_type_id)
                    .is_ok_and(|arch| arch.capabilities.larva.is_some())
        })
        .expect("the Swarm start fields a larva spawner")
        .id
}

fn fund(harness: &mut Harness) {
    let resources = harness
        .world_mut()
        .player_resources
        .get_mut(LOCAL_PLAYER)
        .expect("invariant: LOCAL_PLAYER has a player slot");
    resources.minerals = RICH;
    resources.gas = RICH;
}

/// Runs the battle `ticks` ticks and stops it again, so the view shows the latest staging.
fn run_ticks(harness: &mut Harness, ticks: u32) {
    let goal = harness.world().current_tick + ticks;
    harness.resume();
    let mut frames = 0;
    while harness.world().current_tick < goal {
        harness.step(1);
        frames += 1;
        assert!(frames < 20_000, "the battle stopped ticking");
    }
    harness.pause();
}

/// The town hall's standing larva, in ID order, from the simulation.
fn standing_larva(harness: &Harness, hall: EntityId) -> Vec<EntityId> {
    let world = harness.world();
    let mut larva: Vec<EntityId> = world.entities[&hall]
        .larva()
        .map_or_else(Vec::new, |state| state.larva.clone())
        .into_iter()
        .filter(|id| {
            world
                .entities
                .get(id)
                .is_some_and(|e| e.is_alive() && !e.is_morphing())
        })
        .collect();
    larva.sort_unstable();
    larva
}

/// The card position whose slot `wanted` accepts.
fn slot_where(harness: &Harness, wanted: impl Fn(&CardAction, CardLabel) -> bool) -> Option<usize> {
    card(harness).slots.iter().position(|slot| {
        slot.as_ref()
            .is_some_and(|slot| wanted(&slot.action, slot.label))
    })
}

fn tap_slot(harness: &mut Harness, position: usize) {
    let key = card(harness).slots[position]
        .as_ref()
        .expect("a filled slot")
        .key;
    harness.tap_key(key);
}

/// Clicks `id` after one frame, so a staged unit is drawn and pickable.
fn click(harness: &mut Harness, id: EntityId) {
    harness.step(1);
    harness.select(id);
    harness.step(1);
}

/// The Queen analogue (the unit that lays the creep tumor) and the index of its ability whose
/// effect queues larva at a spawner.
fn queen(harness: &Harness) -> (UnitTypeId, u8) {
    let world = harness.world();
    let catalog = &world.catalog;
    let lays_tumor = |arch: &sim_core::catalog::UnitArchetype| {
        !matches!(arch.shape, ShapeKind::BuildingDome { .. })
            && arch.faction
                == catalog
                    .get(world.entities[&hall(harness)].unit_type_id)
                    .expect("hall")
                    .faction
            && arch
                .abilities
                .iter()
                .any(|ability| matches!(ability.effect, AbilityEffectSpec::PlaceStructure(_)))
    };
    let queen = catalog
        .archetypes()
        .find(|arch| lays_tumor(arch))
        .expect("the Swarm has a unit that lays a structure");
    let spells = catalog.spells();
    let injects = |name: &str| {
        spells
            .effect_id(name)
            .and_then(|id| spells.node(id))
            .is_some_and(|node| {
                matches!(
                    node.kind,
                    sim_core::catalog::EffectNode::QueueLarvaInject { .. }
                )
            })
    };
    let index = queen
        .abilities
        .iter()
        .position(
            |ability| matches!(&ability.effect, AbilityEffectSpec::Effect(name) if injects(name)),
        )
        .expect("the Queen analogue injects larva");
    (
        queen.unit_type_id,
        u8::try_from(index).expect("a small index"),
    )
}

/// Playtest 11, F3: a player whose minerals pile up while no larva is left is told once what brings
/// more.
#[test]
fn a_player_without_larva_is_told_once_what_brings_more() {
    let told = |harness: &Harness| {
        let shown = harness.app.world().resource::<MatchNotices>();
        shown
            .lines()
            .any(|line| line.starts_with("No larva is left"))
    };
    let clear = |harness: &mut Harness, hall: EntityId| {
        for larva in standing_larva(harness, hall) {
            let larva = harness.world_mut().entities.get_mut(&larva);
            larva.expect("a larva").hp = SimScalar::ZERO;
        }
        run_ticks(harness, 1);
    };
    let mut harness = swarm();
    let hall = hall(&harness);
    run_ticks(&mut harness, 1);
    clear(&mut harness, hall);
    assert!(!told(&harness), "nothing has piled up yet");
    fund(&mut harness);
    run_ticks(&mut harness, 2);
    assert!(told(&harness));
    // Past its time, at the harness's frame length.
    let elapsed = |harness: &Harness| harness.app.world().resource::<Time>().elapsed_secs();
    let gone = elapsed(&harness) + LARVA_HINT_SECONDS;
    while elapsed(&harness) < gone {
        harness.step(1);
    }
    harness.step(1);
    assert!(!told(&harness));
    clear(&mut harness, hall);
    assert!(!told(&harness), "once a match");
}

/// D-11, P-16: the town hall's larva line and inject timer, the placeholder line, conjoined
/// larva selection, a hatch from the larva selection and the egg's card, on the shipped Swarm
/// start; creep round the hall from the start.
#[test]
fn the_swarm_town_hall_larva_and_eggs_play_live() {
    let mut harness = swarm();
    let hall = hall(&harness);
    fund(&mut harness);
    // Creep stands round the town hall from the start (D-3 of the creep plan) and the player
    // knows it (B-63a).
    run_ticks(&mut harness, 1);
    let known_creep: u32 = model(&harness)
        .view
        .creep
        .iter()
        .map(|word| word.count_ones())
        .sum();
    assert!(
        known_creep > 100,
        "the player knows its hall's creep: {known_creep} cells"
    );

    // Larva of the hall and a Queen analogue beside it with energy.
    for _ in 0..LARVA {
        harness
            .world_mut()
            .spawn_larva(hall)
            .expect("a larva spawner")
            .expect("a place for a larva");
    }
    let (queen_type, inject) = queen(&harness);
    let hall_at = harness.world().entities[&hall].position;
    let queen = harness
        .world_mut()
        .spawn_unit(
            queen_type,
            LOCAL_PLAYER,
            hall_at + sim_types::SimVec2::from_i32(0, -5),
        )
        .expect("open ground beside the hall");
    harness
        .world_mut()
        .entities
        .get_mut(&queen)
        .expect("spawned")
        .energy = SimScalar::from_num(50);
    run_ticks(&mut harness, 1);

    // The Queen analogue injects the hall through its card and a click on the hall.
    click(&mut harness, queen);
    let position = slot_where(&harness, |action, _| {
        matches!(action, CardAction::Mode(CommandMode::CastOnUnit(key)) if key.ability_index == inject)
    })
    .expect("the inject is on the Queen analogue's card");
    tap_slot(&mut harness, position);
    harness.step(1);
    let on_screen = harness.unit_on_screen(hall);
    harness.click(MouseButton::Left, on_screen);
    harness.step(1);
    let mut ticks = 0;
    while harness.world().entities[&hall]
        .larva()
        .is_none_or(|state| state.injects.is_empty())
    {
        run_ticks(&mut harness, 1);
        ticks += 1;
        assert!(ticks < 400, "the inject landed: {}", harness.status());
    }
    // The Queen analogue stands among the larva now; it leaves (setup), so a click finds them.
    harness
        .world_mut()
        .entities
        .get_mut(&queen)
        .expect("the Queen analogue")
        .hp = SimScalar::ZERO;
    run_ticks(&mut harness, 1);

    // The hall's focus: its larva line with the inject timer and its placeholder line.
    click(&mut harness, hall);
    assert_eq!(harness.selection().ids(), [hall]);
    let shown = model(&harness);
    assert_eq!(shown.larva_count, format!("Larva {LARVA}"));
    let line = shown.larva_line.clone();
    assert!(line.starts_with("Inject +"), "the inject line: {line}");
    // The placeholder line follows the shipped list (D-6): a listed hall names its donor, and a
    // hall with its own atlas (the Swarm's g3 hand-in, grey matting WP-H4d) shows none.
    let focus = model(&harness).focus.expect("the hall is focused");
    let archetype = model(&harness)
        .catalog
        .archetype(focus.unit_type)
        .expect("the hall's archetype is in the HUD catalog");
    let list: asset_baker::placeholders::PlaceholderList = ron::from_str(
        &std::fs::read_to_string(assets().join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE))
            .expect("the shipped placeholder list"),
    )
    .expect("the list parses");
    let slug = &harness
        .world()
        .catalog
        .get(focus.unit_type)
        .expect("the hall's row")
        .slug;
    let donor = list
        .entries()
        .find(|(_, entry)| &entry.slug == slug)
        .map(|(_, entry)| {
            harness
                .world()
                .catalog
                .get_by_slug(&entry.donor)
                .expect("the donor is in the catalog")
                .display_name
                .clone()
        });
    match donor {
        Some(donor) => assert_eq!(
            archetype.placeholder.as_deref(),
            Some(format!("Interim placeholder media: shows {donor}").as_str())
        ),
        None => assert_eq!(archetype.placeholder, None, "the hall ships its own media"),
    }

    // One click on a larva selects the hall's standing larva and nothing else (D-10).
    let larva = standing_larva(&harness, hall);
    assert_eq!(larva.len(), LARVA);
    click(&mut harness, larva[1]);
    assert_eq!(harness.selection().ids(), larva.as_slice());

    // A train press from the larva goes to the hall as Produce, and a larva becomes an egg.
    let product = card(&harness)
        .slots
        .iter()
        .position(|slot| {
            slot.as_ref().is_some_and(|slot| {
                matches!(slot.action, CardAction::Hatch(_))
                    && matches!(slot.label, CardLabel::Hatch { .. })
                    && slot.lock.is_none()
            })
        })
        .unwrap_or_else(|| panic!("an unlocked larva product: {:?}", card(&harness).slots));
    let CardAction::Hatch(unit_type) = card(&harness).slots[product]
        .as_ref()
        .expect("filled")
        .action
        .clone()
    else {
        panic!("a hatch entry");
    };
    tap_slot(&mut harness, product);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert_eq!(orders[0].entities, [hall]);
    assert_eq!(orders[0].order, UnitOrder::Produce { unit_type });
    run_ticks(&mut harness, 1);
    let left = standing_larva(&harness, hall);
    assert_eq!(left.len(), LARVA - 1, "one larva became an egg");
    let egg = larva
        .iter()
        .copied()
        .find(|id| !left.contains(id))
        .expect("the egg");
    assert!(harness.world().entities[&egg].is_morphing());

    // The egg's card offers its cancel and nothing else.
    click(&mut harness, egg);
    assert_eq!(harness.selection().ids(), [egg], "an egg is no larva");
    let shown = card(&harness);
    let labels: Vec<CardLabel> = shown
        .slots
        .iter()
        .chain(&shown.fixed)
        .flatten()
        .map(|slot| slot.label)
        .collect();
    assert_eq!(labels, vec![CardLabel::CancelMorph]);
}

/// D-11, P-16: a unit with a cocoon morph, its required structures standing, morphs into its
/// cocoon by its card key, and the cocoon's card offers its cancel and nothing else.
#[test]
fn a_swarm_cocoon_morphs_live_and_offers_its_cancel() {
    let mut harness = swarm();
    let hall = hall(&harness);
    fund(&mut harness);
    let (source, target, required) = {
        let catalog = &harness.world().catalog;
        let faction = catalog
            .get(harness.world().entities[&hall].unit_type_id)
            .expect("hall")
            .faction;
        catalog
            .archetypes()
            .filter(|arch| arch.faction == faction)
            .find_map(|arch| {
                let morph = arch.capabilities.morphs.iter().find(|morph| {
                    morph.via.is_some()
                        && morph.hatch_range.is_none()
                        && morph.requires_upgrades.is_empty()
                })?;
                let target = catalog.get_by_slug(&morph.into)?.unit_type_id;
                let required: Vec<UnitTypeId> = morph
                    .requires_structures
                    .iter()
                    .filter_map(|slug| catalog.get_by_slug(slug).map(|arch| arch.unit_type_id))
                    .collect();
                Some((arch.unit_type_id, target, required))
            })
            .expect("a Swarm unit morphs through a cocoon")
    };
    // Its required structures, on the hall's creep, and the unit beside the hall.
    let site = harness
        .world()
        .map
        .world_to_cell(harness.world().entities[&hall].position)
        .expect("on the map");
    for structure in required {
        let placed = (0..12_u32)
            .flat_map(|dy| (0..12_u32).map(move |dx| (dx, dy)))
            .find_map(|(dx, dy)| {
                let (x, y) = (site.0 + 4 + dx, site.1.checked_sub(6)? + dy);
                harness
                    .world_mut()
                    .spawn_structure(structure, LOCAL_PLAYER, x, y)
                    .ok()
            });
        placed.expect("a site on the hall's creep for the required structure");
    }
    let hall_at = harness.world().entities[&hall].position;
    let unit = harness
        .world_mut()
        .spawn_unit(
            source,
            LOCAL_PLAYER,
            hall_at + sim_types::SimVec2::from_i32(-5, 0),
        )
        .expect("open ground beside the hall");
    run_ticks(&mut harness, 1);

    click(&mut harness, unit);
    assert_eq!(harness.selection().ids(), [unit]);
    let position = slot_where(&harness, |action, _| {
        *action == CardAction::Order(UnitOrder::Morph { into: target })
    })
    .expect("the cocoon morph is on the card");
    tap_slot(&mut harness, position);
    run_ticks(&mut harness, 2);
    assert!(
        harness.world().entities[&unit].is_morphing(),
        "the unit became its cocoon: {}",
        harness.status()
    );
    click(&mut harness, unit);
    let shown = card(&harness);
    let labels: Vec<CardLabel> = shown
        .slots
        .iter()
        .chain(&shown.fixed)
        .flatten()
        .map(|slot| slot.label)
        .collect();
    assert_eq!(labels, vec![CardLabel::CancelMorph]);
}

/// The minimum corners of the cells the planned-site markers cover, read back from their quads.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a marker's corner is a cell of the map: whole, not negative, far below u32::MAX"
)]
fn marked(harness: &mut Harness) -> Vec<(u32, u32)> {
    let world = harness.app.world_mut();
    let mut sites: Vec<(u32, u32)> = world
        .query_filtered::<(&Transform, &Visibility), With<PlannedSiteMarker>>()
        .iter(world)
        .filter(|(_, visibility)| **visibility != Visibility::Hidden)
        .map(|(at, _)| {
            (
                (at.translation.x - at.scale.x / 2.0) as u32,
                (at.translation.z - at.scale.z / 2.0) as u32,
            )
        })
        .collect();
    sites.sort_unstable();
    sites
}

/// Orders `unit` through the client's own admission, as an input would.
fn order(harness: &mut Harness, unit: EntityId, order: UnitOrder) {
    order_as(harness, unit, order, false);
}

/// [`order`], queued behind the unit's orders when `queued`.
fn order_as(harness: &mut Harness, unit: EntityId, order: UnitOrder, queued: bool) {
    let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
    let (world, commands) = session.world_and_commands();
    commands
        .submit_selection(
            world.expect("committed battle"),
            LOCAL_PLAYER,
            &[unit],
            order,
            queued,
        )
        .expect("the client admits the order");
}

/// A Queen analogue beside the hall with energy for one cast, the cast that lays its structure a
/// walk away on the hall's creep, and the site it takes.
fn queen_with_a_site(harness: &mut Harness) -> (EntityId, UnitOrder, BuildSite) {
    let hall = hall(harness);
    run_ticks(harness, 1);
    let (queen_type, _) = queen(harness);
    let hall_at = harness.world().entities[&hall].position;
    let queen = harness
        .world_mut()
        .spawn_unit(
            queen_type,
            LOCAL_PLAYER,
            hall_at + sim_types::SimVec2::from_i32(0, -5),
        )
        .expect("open ground beside the hall");
    harness
        .world_mut()
        .entities
        .get_mut(&queen)
        .expect("spawned")
        .energy = SimScalar::from_num(50);
    run_ticks(harness, 1);

    let ability_index = harness
        .world()
        .catalog
        .get(queen_type)
        .expect("shipped")
        .abilities
        .iter()
        .position(|ability| matches!(ability.effect, AbilityEffectSpec::PlaceStructure(_)))
        .and_then(|index| u8::try_from(index).ok())
        .expect("the Queen analogue lays a structure");
    let from = harness.world().entities[&queen].position;
    let half = sim_types::SimVec2::new(SimScalar::HALF, SimScalar::HALF);
    // A site far enough for a walk, on the hall's creep.
    let target = (-10..=10)
        .flat_map(|x| (-10..=10).map(move |y| sim_types::SimVec2::from_i32(x, y)))
        .map(|offset| hall_at + offset + half)
        .find(|&point| {
            from.distance(point) > SimScalar::from_num(6)
                && harness
                    .world()
                    .would_accept_cast_order(queen, ability_index, Some(point), None)
        })
        .expect("the hall's creep has a free site");
    let cast = UnitOrder::CastAbility {
        ability_index,
        target_pos: Some(target),
        target_entity: None,
    };
    let site = harness
        .world()
        .planned_site(queen, &cast)
        .expect("the cast lays a structure");
    (queen, cast, site)
}

#[test]
fn a_cast_that_lays_a_structure_marks_its_site_until_it_is_laid_or_stopped() {
    let mut harness = swarm();
    let (queen, cast, site) = queen_with_a_site(&mut harness);
    let corner = (site.cell_x, site.cell_y);
    assert_eq!(marked(&mut harness), []);

    order(&mut harness, queen, cast.clone());
    harness.step(2);
    assert_eq!(pending(&harness).len(), 1, "the match is paused");
    assert_eq!(marked(&mut harness), [corner], "marked at once");
    run_ticks(&mut harness, 2);
    harness.step(2);
    assert_eq!(marked(&mut harness), [corner], "marked on the way");

    order(&mut harness, queen, UnitOrder::Stop);
    run_ticks(&mut harness, 2);
    harness.step(2);
    assert_eq!(marked(&mut harness), [], "stopped");

    order(&mut harness, queen, cast);
    run_ticks(&mut harness, 2);
    harness.step(2);
    assert_eq!(marked(&mut harness), [corner]);
    let mut ticks = 0;
    while !harness
        .world()
        .entities
        .values()
        .any(|unit| unit.unit_type_id == site.structure)
    {
        run_ticks(&mut harness, 1);
        ticks += 1;
        assert!(ticks < 400, "the structure was laid: {}", harness.status());
    }
    harness.step(2);
    assert_eq!(marked(&mut harness), [], "laid");
}

/// The lines of the dropped-building notices, once the order queue of `unit` is empty or `unit`
/// has become its building, with the alert Space jumps to and the minimap's one ring.
fn dropped_notice(harness: &mut Harness, unit: EntityId) -> Vec<String> {
    let mut ticks = 0;
    while harness
        .world()
        .entities
        .get(&unit)
        .is_some_and(|unit| !unit.order_queue.is_empty())
    {
        run_ticks(harness, 1);
        ticks += 1;
        assert!(ticks < 800, "the order ends: {}", harness.status());
    }
    harness.step(2);
    let world = harness.app.world();
    let log = world.resource::<AlertLog>();
    assert!(
        log.alerts()
            .iter()
            .any(|alert| alert.kind == AlertKind::DroppedBuild),
        "Space jumps to the site"
    );
    assert_eq!(log.pings().len(), 1, "one notice, one ring");
    world
        .resource::<BattleFeed>()
        .dropped()
        .map(|line| line.text.clone())
        .collect()
}

fn name_of(harness: &Harness, structure: UnitTypeId) -> String {
    let catalog = &harness.world().catalog;
    catalog
        .get(structure)
        .expect("shipped")
        .display_name
        .clone()
}

#[test]
fn a_cast_whose_site_is_taken_on_the_way_says_so() {
    let mut harness = swarm();
    let (queen, cast, site) = queen_with_a_site(&mut harness);
    order(&mut harness, queen, cast);
    run_ticks(&mut harness, 2);
    harness
        .world_mut()
        .spawn_structure(site.structure, LOCAL_PLAYER, site.cell_x, site.cell_y)
        .expect("the site is still open");
    let name = name_of(&harness, site.structure);
    let lines = dropped_notice(&mut harness, queen);
    let [line] = lines.as_slice() else {
        panic!("one notice: {lines:?}");
    };
    assert!(line.starts_with(&format!("{name} not built: ")), "{line:?}");
}

#[test]
fn a_consumed_builder_says_how_many_buildings_go_with_it() {
    let mut harness = swarm();
    fund(&mut harness);
    run_ticks(&mut harness, 1);
    let world = harness.world();
    let (builder, structure) = world
        .entities
        .values()
        .filter(|unit| unit.owner == LOCAL_PLAYER)
        .find_map(|unit| {
            let arch = world.catalog.get(unit.unit_type_id).ok()?;
            let consumed = arch
                .capabilities
                .builder
                .is_some_and(|spec| spec.peon == PeonRule::Consumed);
            let hall = world.entities[&hall(&harness)].unit_type_id;
            consumed.then_some((unit.id, hall))
        })
        .expect("the Swarm start fields a consumed builder");
    let mut sites: Vec<(u32, u32)> = Vec::new();
    let near = world.entities[&builder].position;
    let cells = (0..world.map.height()).flat_map(|y| (0..world.map.width()).map(move |x| (x, y)));
    let mut open: Vec<(u32, u32)> = cells
        .filter(|&(x, y)| world.preview_site(LOCAL_PLAYER, structure, x, y).is_ok())
        .collect();
    open.sort_by_key(|&(x, y)| {
        near.distance(sim_types::SimVec2::from_i32(
            x.cast_signed(),
            y.cast_signed(),
        ))
    });
    for (x, y) in open {
        if sites
            .iter()
            .all(|&(a, b)| x.abs_diff(a) > 6 || y.abs_diff(b) > 6)
        {
            sites.push((x, y));
        }
        if sites.len() == 4 {
            break;
        }
    }
    assert_eq!(sites.len(), 4, "four open sites");
    for (index, &(cell_x, cell_y)) in sites.iter().enumerate() {
        let build = UnitOrder::Build {
            structure_type: structure,
            cell_x,
            cell_y,
        };
        order_as(&mut harness, builder, build, index > 0);
        run_ticks(&mut harness, 1);
    }
    assert_eq!(
        dropped_notice(&mut harness, builder),
        ["3 buildings not built: the builder became the building"]
    );
}
