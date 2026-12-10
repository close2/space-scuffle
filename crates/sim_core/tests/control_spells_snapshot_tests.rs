//! What the render snapshot and the player view publish for Graviton Beam, Neural Parasite and
//! Microbial Shroud on the shipped catalog (plan `2026-12-08-control-spells` D-10, §7 "Client
//! (WP5)"): the `lifted` and `controlled` status flags, one link per channel in progress (the
//! tentacle's missile link and its channel link are one link, never two), the shroud's area,
//! and the Cancel button's admission parity (`ChannelStateView::cancelable` is exactly what
//! `UnitOrder::CancelChannel` admits).
//!
//! Units are named by slug, as tests may.

#![allow(clippy::expect_used, clippy::too_many_lines)]

#[path = "support/effect_world.rs"]
mod support;

use sim_core::SimWorld;
use sim_types::{
    AbilitySource, BubbleRenderInstance, EntityId, LinkView, PlayerCommand, PlayerId, PlayerView,
    RenderSnapshot, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
};

const BLUE: u8 = 0;
const RED: u8 = 1;

fn world() -> SimWorld {
    let mut w = support::world("", "");
    // One tick computes vision, which a cast on an enemy needs (plan D-7.7).
    step(&mut w);
    w
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A unit of `slug` for `owner` at `(x, y)`, holding position, with 200 energy.
fn held(w: &mut SimWorld, slug: &str, owner: u8, x: f32, y: f32) -> EntityId {
    let kind = w.catalog.id_by_slug(slug).expect("a shipped unit");
    let id = w
        .spawn_unit(kind, PlayerId(owner), at(x, y))
        .expect("invariant: a free spot");
    let entity = w.entities.get_mut(&id).expect("spawned");
    entity
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    entity.energy = SimScalar::from_i32(200);
    id
}

fn ability_index(w: &SimWorld, caster: EntityId, name: &str) -> u8 {
    let arch = w
        .catalog
        .get(w.entities[&caster].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == name)
        .expect("the caster has the ability");
    u8::try_from(index).expect("few abilities")
}

fn source(w: &SimWorld, caster: EntityId, name: &str) -> AbilitySource {
    AbilitySource {
        unit_type: w.entities[&caster].unit_type_id,
        ability: ability_index(w, caster, name),
    }
}

fn step_with(w: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(w.current_tick);
    w.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = w.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn step(w: &mut SimWorld) {
    step_with(w, Vec::new());
}

fn snapshot(w: &mut SimWorld) -> RenderSnapshot {
    let mut output = RenderSnapshot::default();
    w.write_render_snapshot(&mut output);
    output
}

fn bubble(snapshot: &RenderSnapshot, id: EntityId) -> &BubbleRenderInstance {
    snapshot
        .bubbles
        .iter()
        .find(|bubble| bubble.entity_id == id)
        .expect("published")
}

fn links_between(snapshot: &RenderSnapshot, from: EntityId, to: EntityId) -> Vec<LinkView> {
    snapshot
        .links
        .iter()
        .filter(|link| link.from == from && link.to == to)
        .copied()
        .collect()
}

/// The Cancel button's admission parity: every channel the view lists is cancelable exactly
/// when the Cancel command's admission would end it.
fn assert_cancel_parity(w: &SimWorld, viewer: u8) {
    let mut view = PlayerView::default();
    w.write_player_view(PlayerId(viewer), &mut view);
    for channel in &view.channel_states {
        assert_eq!(
            channel.cancelable,
            w.channel_is_cancelable(channel.entity),
            "{channel:?}"
        );
    }
    let channelling = w
        .entities
        .values()
        .filter(|entity| entity.owner == PlayerId(viewer) && entity.channel.is_some())
        .count();
    assert_eq!(
        view.channel_states.len(),
        channelling,
        "every channel listed"
    );
}

/// Graviton Beam: one link from the caster to the lifted unit for the channel's whole length
/// with the ability as its source, the target's `lifted` flag while the lift holds, and both
/// gone the tick after Cancel; the view lists the channel as cancelable, as admission does.
#[test]
fn a_graviton_channel_publishes_its_link_and_the_lifted_flag() {
    let mut w = world();
    let caster = held(&mut w, "flying_saucer", BLUE, 10.0, 20.0);
    let target = held(&mut w, "pulse_bot", RED, 13.0, 20.0);
    step(&mut w);
    let index = ability_index(&w, caster, "Graviton Beam");
    assert!(w.execute_ability(caster, index, None, Some(target)));
    let expected = source(&w, caster, "Graviton Beam");
    for _ in 0..20 {
        step(&mut w);
        let frame = snapshot(&mut w);
        let links = links_between(&frame, caster, target);
        assert_eq!(links.len(), 1, "one link per channel: {:?}", frame.links);
        assert_eq!(links[0].source, expected);
        assert_eq!(links[0].owner, PlayerId(BLUE));
        assert!(bubble(&frame, target).status.lifted, "the target is lifted");
        assert!(!bubble(&frame, target).status.controlled);
        assert!(!bubble(&frame, caster).status.lifted, "the caster is not");
        assert_cancel_parity(&w, BLUE);
    }
    let mut view = PlayerView::default();
    w.write_player_view(PlayerId(BLUE), &mut view);
    assert!(view.channel_state(caster).expect("listed").cancelable);
    step_with(
        &mut w,
        vec![PlayerCommand {
            player_id: PlayerId(BLUE),
            entities: vec![caster],
            order: UnitOrder::CancelChannel,
            queue: false,
        }],
    );
    let frame = snapshot(&mut w);
    assert_eq!(
        links_between(&frame, caster, target),
        Vec::new(),
        "the link goes"
    );
    assert!(!bubble(&frame, target).status.lifted, "the lift goes");
    assert_cancel_parity(&w, BLUE);
}

/// Neural Parasite: the tentacle in flight and the channel after it lands are one link with the
/// same ends and source, never two; the taken unit is published in its controller's colour
/// (owner) with the `controlled` flag; both end with the channel.
#[test]
fn a_neural_channel_keeps_one_link_and_publishes_control() {
    let mut w = world();
    let caster = held(&mut w, "mycelium_shaman", BLUE, 10.0, 20.0);
    let target = held(&mut w, "pulse_bot", RED, 17.0, 20.0);
    w.research_upgrade(PlayerId(BLUE), "neural_parasite")
        .expect("the research exists");
    step(&mut w);
    let index = ability_index(&w, caster, "Neural Parasite");
    assert!(w.execute_ability(caster, index, None, Some(target)));
    let expected = source(&w, caster, "Neural Parasite");
    let mut in_flight = 0;
    let mut held_ticks = 0;
    for _ in 0..120 {
        step(&mut w);
        let frame = snapshot(&mut w);
        let links = links_between(&frame, caster, target);
        assert_eq!(links.len(), 1, "one link: {:?}", frame.links);
        assert_eq!(links[0].source, expected);
        let taken = bubble(&frame, target);
        if w.effects().missiles().is_empty() {
            held_ticks += 1;
            assert!(
                taken.status.controlled,
                "controlled once the tentacle lands"
            );
            assert_eq!(
                taken.owner,
                PlayerId(BLUE),
                "drawn in its controller's colour"
            );
        } else {
            in_flight += 1;
            assert!(!taken.status.controlled);
            assert_eq!(taken.owner, PlayerId(RED));
        }
        assert_cancel_parity(&w, BLUE);
    }
    assert!(in_flight > 0 && held_ticks > 0, "{in_flight} {held_ticks}");
    step_with(
        &mut w,
        vec![PlayerCommand {
            player_id: PlayerId(BLUE),
            entities: vec![caster],
            order: UnitOrder::CancelChannel,
            queue: false,
        }],
    );
    let frame = snapshot(&mut w);
    assert_eq!(links_between(&frame, caster, target), Vec::new());
    let returned = bubble(&frame, target);
    assert!(!returned.status.controlled);
    assert_eq!(returned.owner, PlayerId(RED), "control returns");
}

/// Microbial Shroud: the cloud is an area at the target point with the search's radius and the
/// ability as its source, for the persistent's whole length; it raises no status flag.
#[test]
fn a_shroud_publishes_its_area() {
    let mut w = world();
    let caster = held(&mut w, "mycelium_shaman", BLUE, 10.0, 20.0);
    let marine = held(&mut w, "pulse_bot", BLUE, 15.0, 20.0);
    step(&mut w);
    let index = ability_index(&w, caster, "Microbial Shroud");
    assert!(w.execute_ability(caster, index, Some(at(15.0, 20.0)), None));
    let expected = source(&w, caster, "Microbial Shroud");
    step(&mut w);
    let frame = snapshot(&mut w);
    let area = frame
        .areas
        .iter()
        .find(|area| area.source == Some(expected))
        .expect("the cloud is published");
    assert!((area.radius - 3.5).abs() < 1e-4, "{}", area.radius);
    assert!((area.center[0] - 15.0).abs() < 1e-4 && (area.center[1] - 20.0).abs() < 1e-4);
    assert!(area.total_ticks > 0 && area.remaining_ticks <= area.total_ticks);
    let shrouded = bubble(&frame, marine);
    assert!(!shrouded.status.lifted && !shrouded.status.controlled);
    assert_eq!(frame.links, Vec::new(), "a cloud is no channel");
}
