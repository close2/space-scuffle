//! Spell channels on a scratch catalog (plan `2026-12-08-control-spells` §7, P-1 to P-6, WP1):
//! when a channel starts and ends, each reason it ends for, what its teardown removes, what a
//! channelling caster may not do, and the Cancel command. P-7, the checksum census, lives with
//! the encoding (`checksum/encoding.rs`).
//!
//! Units are picked from the shipped catalog by capability, never by name; the channelled
//! abilities are scratch abilities pushed onto the picked archetype, and the effect trees and
//! statuses are scratch tables appended to the shipped ones.

#![allow(clippy::expect_used, clippy::too_many_lines)]

#[path = "support/effect_world.rs"]
mod support;

use sim_core::economy::GameCommandError;
use sim_core::world::channels::ChannelEnd;
use sim_core::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, ChannelSpec, EffectTarget, EntityId,
    MoverType, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
    UnitTypeId,
};
use support::{context, run, step};

/// Scratch statuses: the channel's own statuses (`lift` on the target, `held` on the caster),
/// a non-channelled one its pulses refresh (`linger`), and a stun.
const STATUSES: &str = r#"
    (name: "lift", duration_ticks: 1000.0, channelled: true),
    (name: "held", duration_ticks: 1000.0, channelled: true),
    (name: "linger", duration_ticks: 9.0),
    (name: "test_stun", duration_ticks: 40.0, stun: true)"#;

/// Scratch effects: a channelled persistent of 5 pulses every 10 ticks (the channel ends 50
/// ticks after the commit), the same behind a channelled missile, and the stops.
const EFFECTS: &str = r#"
    (name: "beam", node: Persistent((anchor: TargetUnit, channelled: true,
        initial: Some(Set((children: [ApplyStatus((status: "lift")),
            ApplyStatus((status: "held", unit: Caster))]))),
        periodic: Some(ApplyStatus((status: "linger"))), period_ticks: 10.0, count: 5))),
    (name: "tentacle", node: LaunchMissile((to: TargetUnit, speed: Some(0.25), channelled: true,
        impact: Use("beam")))),
    (name: "stopper", node: CancelOrders((stop_channel: true))),
    (name: "canceller", node: CancelOrders(())),
    (name: "stun_it", node: ApplyStatus((status: "test_stun")))"#;

/// The ability slots the scratch abilities take on the picked archetype.
struct Slots {
    /// "beam", uninterruptible, cancelable, needs its target visible.
    beam: u8,
    /// "beam", interruptible by a stun.
    fragile: u8,
    /// "tentacle".
    tentacle: u8,
}

/// The cast range of every scratch ability, and the channel's range slop, world units.
const RANGE: i32 = 4;
const SLOP: i32 = 4;

/// A mobile ground archetype without abilities, so the scratch ones take slots 0 to 2.
fn plain_archetype(world: &SimWorld) -> UnitTypeId {
    world
        .catalog
        .archetypes()
        .filter(|a| !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .filter(|a| a.default_locomotion.mover_type == MoverType::Ground)
        .filter(|a| a.abilities.is_empty() && a.default_locomotion.max_speed > SimScalar::ZERO)
        .filter(|a| a.max_hp >= SimScalar::from_i32(40) && a.capabilities.transport.is_none())
        .map(|a| a.unit_type_id)
        .next()
        .expect("invariant: the shipped catalog has a plain ground unit")
}

fn ability(name: &str, effect: &str, channel: ChannelSpec) -> AbilitySpec {
    AbilitySpec {
        name: name.into(),
        target_kind: AbilityTargetKind::TargetEntity,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 0,
        cast_range: SimScalar::from_i32(RANGE),
        effect: AbilityEffectSpec::Effect(effect.into()),
        leave_name: None,
        cast_backswing_ticks: 0,
        single_caster: true,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::from_i32(360),
        transient: false,
        channel: Some(channel),
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    }
}

/// The scratch world, its plain archetype and the slots of the three channelled abilities.
fn setup() -> (SimWorld, UnitTypeId, Slots) {
    let mut w = support::world(STATUSES, EFFECTS);
    let kind = plain_archetype(&w);
    let spec = ChannelSpec {
        range_slop: SimScalar::from_i32(SLOP),
        cancelable: true,
        uninterruptible: true,
        requires_target_visible: true,
        re_executable: false,
    };
    let arch = w.catalog.get_mut(kind).expect("listed");
    arch.abilities.push(ability("Beam", "beam", spec));
    arch.abilities.push(ability(
        "Fragile Beam",
        "beam",
        ChannelSpec {
            uninterruptible: false,
            ..spec
        },
    ));
    arch.abilities.push(ability("Tentacle", "tentacle", spec));
    // One tick computes vision, which a cast on an enemy needs (plan D-7.7).
    step(&mut w);
    (
        w,
        kind,
        Slots {
            beam: 0,
            fragile: 1,
            tentacle: 2,
        },
    )
}

fn spawn(w: &mut SimWorld, kind: UnitTypeId, owner: u8, x: i32, y: i32) -> EntityId {
    w.spawn_unit(kind, PlayerId(owner), SimVec2::from_i32(x, y))
        .expect("invariant: a free cell")
}

/// Steps one tick with `commands`; panics on a diagnostic.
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

fn command(player: u8, unit: EntityId, order: UnitOrder, queue: bool) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(player),
        entities: vec![unit],
        order,
        queue,
    }
}

fn status(w: &SimWorld, name: &str) -> sim_types::StatusId {
    w.catalog
        .spells()
        .status_id(name)
        .expect("a scratch status")
}

fn has(w: &SimWorld, unit: EntityId, name: &str) -> bool {
    w.effects().has_status(unit, status(w, name))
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

/// Casts `slot` of `caster` on `target` between ticks; panics if it is refused.
fn cast(w: &mut SimWorld, caster: EntityId, slot: u8, target: EntityId) {
    assert!(
        w.execute_ability(caster, slot, None, Some(target)),
        "the channelled cast is admitted"
    );
}

/// P-1: the channel starts on the commit tick, holds while its persistent pulses and ends on
/// its last pulse; the caster is free afterwards and its queued order runs.
#[test]
fn a_channel_starts_at_the_commit_and_ends_on_the_last_pulse() {
    let (mut w, kind, slots) = setup();
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    let commit = w.current_tick;
    cast(&mut w, caster, slots.beam, target);
    let channel = w.entities[&caster].channel.expect("held from the commit");
    assert_eq!(channel.started, Tick(commit));
    assert_eq!(channel.target, target);
    assert_eq!(channel.ability_index, slots.beam);
    assert!(has(&w, target, "lift") && has(&w, caster, "held"));
    // A queued move waits for the channel.
    let start = w.entities[&caster].position;
    step_with(
        &mut w,
        vec![command(
            0,
            caster,
            UnitOrder::Move {
                target: SimVec2::from_i32(10, 30),
            },
            true,
        )],
    );
    assert!(channelling(&w, caster), "a queued order keeps the channel");
    let mut end_tick = None;
    for _ in 0..60 {
        step(&mut w);
        if channelling(&w, caster) {
            assert_eq!(w.entities[&caster].position, start, "it holds still");
        }
        if let Some(reason) = ended(&w, caster) {
            assert_eq!(reason, ChannelEnd::Finished);
            end_tick = Some(w.current_tick);
            break;
        }
    }
    assert_eq!(end_tick, Some(commit + 50), "the fifth pulse, 50 ticks on");
    assert!(!channelling(&w, caster));
    assert!(!has(&w, target, "lift") && !has(&w, caster, "held"));
    assert!(
        has(&w, target, "linger"),
        "a status outside the channel runs out"
    );
    step(&mut w);
    step(&mut w);
    assert_ne!(
        w.entities[&caster].position, start,
        "the queued move runs once the channel has ended"
    );
}

/// P-2 (a, b): the caster's death and the target's death end the channel.
#[test]
fn a_death_on_either_end_ends_the_channel() {
    let (mut w, kind, slots) = setup();
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    cast(&mut w, caster, slots.beam, target);
    w.entities.get_mut(&caster).expect("alive").hp = SimScalar::ZERO;
    step(&mut w);
    assert_eq!(ended(&w, caster), Some(ChannelEnd::CasterDied));
    assert!(!has(&w, target, "lift"));
    assert_eq!(w.effects().persistents().len(), 0);

    let other = spawn(&mut w, kind, 0, 20, 20);
    let victim = spawn(&mut w, kind, 0, 23, 20);
    cast(&mut w, other, slots.beam, victim);
    w.entities.get_mut(&victim).expect("alive").hp = SimScalar::ZERO;
    step(&mut w);
    assert_eq!(ended(&w, other), Some(ChannelEnd::TargetLost));
    assert!(!channelling(&w, other) && !has(&w, other, "held"));
}

/// P-2 (c): a target that goes into a transport is lost.
#[test]
fn a_loaded_target_is_lost() {
    let (mut w, kind, slots) = setup();
    let carrier_kind = w
        .catalog
        .archetypes()
        .find(|a| {
            a.capabilities.transport.is_some() && !matches!(a.shape, ShapeKind::BuildingDome { .. })
        })
        .map(|a| a.unit_type_id)
        .expect("invariant: the shipped catalog has a transport unit");
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    let carrier = spawn(&mut w, carrier_kind, 0, 14, 12);
    cast(&mut w, caster, slots.beam, target);
    step(&mut w);
    assert!(channelling(&w, caster));
    assert!(
        w.load_unit_into_transport(target, carrier),
        "the load is admitted"
    );
    step(&mut w);
    assert_eq!(ended(&w, caster), Some(ChannelEnd::TargetLost));
    assert!(!has(&w, target, "lift"));
}

/// P-2 (d): the channel holds with the target at exactly `cast_range + range_slop` (edge to
/// edge) and ends on the first tick it is beyond.
#[test]
fn the_channel_breaks_on_the_first_tick_beyond_its_reach() {
    let (mut w, kind, slots) = setup();
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    cast(&mut w, caster, slots.beam, target);
    let radius = w.catalog.get(kind).expect("listed").collision_radius;
    let reach = SimScalar::from_i32(RANGE + SLOP) + radius + radius;
    let at = |w: &mut SimWorld, distance: SimScalar| {
        let origin = w.entities[&caster].position;
        let target = w.entities.get_mut(&target).expect("alive");
        target.position = origin + SimVec2::new(distance, SimScalar::ZERO);
        target.pos_at_tick_start = target.position;
    };
    at(&mut w, reach);
    step(&mut w);
    assert_eq!(
        ended(&w, caster),
        None,
        "a target at exactly the reach keeps it"
    );
    at(&mut w, reach + SimScalar::from_raw(1 << 16));
    step(&mut w);
    assert_eq!(ended(&w, caster), Some(ChannelEnd::OutOfReach));
}

/// P-2 (e): a channel that needs its target visible ends when the caster's player no longer
/// sees it (a concealed enemy, undetected). The target is an unarmed unit, so no attack of its
/// own reveals it.
#[test]
fn an_unseen_target_ends_a_channel_that_needs_sight() {
    let (mut w, kind, slots) = setup();
    let unarmed = w
        .catalog
        .archetypes()
        .filter(|a| !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .find(|a| a.weapon.is_none() && a.default_locomotion.max_speed > SimScalar::ZERO)
        .map(|a| a.unit_type_id)
        .expect("invariant: the shipped catalog has an unarmed mobile unit");
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, unarmed, 1, 13, 10);
    // Each holds still, so the target stays within the channel's reach.
    for (player, unit) in [(0, caster), (1, target)] {
        step_with(
            &mut w,
            vec![command(player, unit, UnitOrder::HoldPosition, false)],
        );
    }
    cast(&mut w, caster, slots.beam, target);
    step(&mut w);
    assert!(channelling(&w, caster), "a seen enemy keeps it");
    w.entities.get_mut(&target).expect("alive").is_cloaked = true;
    step(&mut w);
    assert_eq!(ended(&w, caster), Some(ChannelEnd::OutOfSight));
}

/// P-2 (f, g, h): the Cancel command, a non-queued move and an effect's stop each end it.
#[test]
fn cancel_an_order_and_a_stop_each_end_the_channel() {
    let (mut w, kind, slots) = setup();
    let cases: [(&str, ChannelEnd); 3] = [
        ("cancel", ChannelEnd::Cancelled),
        ("move", ChannelEnd::Ordered),
        ("stop", ChannelEnd::Stopped),
    ];
    for (index, (case, reason)) in cases.into_iter().enumerate() {
        let y = 10 + 8 * i32::try_from(index).expect("few cases");
        let caster = spawn(&mut w, kind, 0, 10, y);
        let target = spawn(&mut w, kind, 0, 13, y);
        cast(&mut w, caster, slots.beam, target);
        step(&mut w);
        assert!(channelling(&w, caster));
        let commands = match case {
            "cancel" => vec![command(0, caster, UnitOrder::CancelChannel, false)],
            "move" => vec![command(
                0,
                caster,
                UnitOrder::Move {
                    target: SimVec2::from_i32(40, y),
                },
                false,
            )],
            _ => {
                let ctx = context(&w, Some(target), EffectTarget::Unit(caster));
                run(&mut w, "stopper", ctx);
                Vec::new()
            }
        };
        step_with(&mut w, commands);
        assert_eq!(ended(&w, caster), Some(reason), "{case}");
        assert!(!has(&w, target, "lift"), "{case}");
    }
}

/// V-2: an effect that cancels orders without `stop_channel` (Abduct's) keeps the channel.
#[test]
fn an_order_cancel_without_stop_keeps_the_channel() {
    let (mut w, kind, slots) = setup();
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    cast(&mut w, caster, slots.beam, target);
    let ctx = context(&w, Some(target), EffectTarget::Unit(caster));
    run(&mut w, "canceller", ctx);
    step(&mut w);
    assert_eq!(ended(&w, caster), None);
    assert!(channelling(&w, caster));
}

/// P-3: a stun on the caster does not end an uninterruptible channel; it ends one that is not.
#[test]
fn a_stun_ends_only_an_interruptible_channel() {
    let (mut w, kind, slots) = setup();
    let steady = spawn(&mut w, kind, 0, 10, 10);
    let steady_target = spawn(&mut w, kind, 0, 13, 10);
    let fragile = spawn(&mut w, kind, 0, 10, 20);
    let fragile_target = spawn(&mut w, kind, 0, 13, 20);
    cast(&mut w, steady, slots.beam, steady_target);
    cast(&mut w, fragile, slots.fragile, fragile_target);
    for unit in [steady, fragile] {
        let ctx = context(&w, None, EffectTarget::Unit(unit));
        run(&mut w, "stun_it", ctx);
    }
    step(&mut w);
    assert_eq!(ended(&w, steady), None);
    assert!(channelling(&w, steady), "uninterruptible");
    assert_eq!(ended(&w, fragile), Some(ChannelEnd::Stunned));
}

/// P-4: teardown removes exactly the channelled statuses, persistents and missiles of the
/// cancelled caster and nothing of another caster's.
#[test]
fn teardown_removes_only_the_cancelled_casters_channel() {
    let (mut w, kind, slots) = setup();
    let first = spawn(&mut w, kind, 0, 10, 10);
    let first_target = spawn(&mut w, kind, 0, 13, 10);
    let second = spawn(&mut w, kind, 0, 10, 20);
    let second_target = spawn(&mut w, kind, 0, 13, 20);
    let third = spawn(&mut w, kind, 0, 10, 30);
    let third_target = spawn(&mut w, kind, 0, 14, 30);
    cast(&mut w, first, slots.beam, first_target);
    cast(&mut w, second, slots.beam, second_target);
    cast(&mut w, third, slots.tentacle, third_target);
    for _ in 0..11 {
        step(&mut w);
    }
    assert!(has(&w, first_target, "linger"));
    assert_eq!(w.effects().persistents().len(), 2);
    assert_eq!(w.effects().missiles().len(), 1, "the tentacle is in flight");
    step_with(
        &mut w,
        vec![
            command(0, first, UnitOrder::CancelChannel, false),
            command(0, third, UnitOrder::CancelChannel, false),
        ],
    );
    assert_eq!(ended(&w, first), Some(ChannelEnd::Cancelled));
    assert_eq!(ended(&w, third), Some(ChannelEnd::Cancelled));
    assert!(
        w.effects().missiles().is_empty(),
        "the channelled missile is gone"
    );
    assert_eq!(w.effects().persistents().len(), 1);
    assert_eq!(
        w.effects().persistents()[0].context.caster,
        Some(second),
        "the other caster's persistent stays"
    );
    assert!(!has(&w, first_target, "lift") && !has(&w, first, "held"));
    assert!(
        has(&w, first_target, "linger"),
        "a non-channelled status stays"
    );
    assert!(has(&w, second_target, "lift") && has(&w, second, "held"));
    assert!(channelling(&w, second));
}

/// P-5: a channelling caster does not move, acquire, fire or cast.
#[test]
fn a_channelling_caster_is_held() {
    let (mut w, kind, slots) = setup();
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    let other = spawn(&mut w, kind, 0, 10, 13);
    cast(&mut w, caster, slots.beam, target);
    let start = w.entities[&caster].position;
    for _ in 0..10 {
        step(&mut w);
        let entity = &w.entities[&caster];
        assert!(entity.is_action_locked());
        assert_eq!(entity.position, start);
        assert_eq!(entity.current_target, None);
    }
    assert!(
        !w.execute_ability(caster, slots.fragile, None, Some(other)),
        "no second cast while channelling"
    );
}

/// P-6: Cancel on a unit that is not channelling changes nothing (byte-identical checksum) and
/// is refused; on a channelling unit it is admitted.
#[test]
fn cancel_on_a_unit_not_channelling_changes_nothing() {
    let (mut w, kind, slots) = setup();
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    // The same world built the same way: the simulation is deterministic.
    let (mut twin, _, _) = setup();
    spawn(&mut twin, kind, 0, 10, 10);
    spawn(&mut twin, kind, 0, 13, 10);
    assert_eq!(w.compute_checksum(), twin.compute_checksum());
    step_with(
        &mut w,
        vec![command(0, caster, UnitOrder::CancelChannel, false)],
    );
    step(&mut twin);
    assert_eq!(w.last_checksum(), twin.last_checksum());
    let outcome = w.game_command_outcomes().first().map(|o| o.result.clone());
    assert_eq!(outcome, Some(Err(GameCommandError::NoCancelableChannel)));

    cast(&mut w, caster, slots.beam, target);
    assert!(w.channel_is_cancelable(caster));
    step_with(
        &mut w,
        vec![command(0, caster, UnitOrder::CancelChannel, false)],
    );
    let outcome = w.game_command_outcomes().first().map(|o| o.result.is_ok());
    assert_eq!(outcome, Some(true));
    assert_eq!(ended(&w, caster), Some(ChannelEnd::Cancelled));
}

/// D-10: the viewer's channelling unit is listed in its view with its target and whether it may
/// be cancelled; another player's view lists nothing.
#[test]
fn the_player_view_lists_the_viewers_channels() {
    let (mut w, kind, slots) = setup();
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    cast(&mut w, caster, slots.beam, target);
    step(&mut w);
    let view = |w: &SimWorld, player: u8| {
        let mut out = sim_types::PlayerView::default();
        w.write_player_view(PlayerId(player), &mut out);
        out
    };
    let mine = view(&w, 0);
    let state = mine.channel_state(caster).expect("listed");
    assert_eq!(
        (state.ability_index, state.target, state.cancelable),
        (slots.beam, target, true)
    );
    assert_eq!(view(&w, 1).channel_states.len(), 0);
}

/// Another player's view tells that a unit it is shown channels, and no more: nothing of one out of
/// its sight or cloaked, nothing once the channel ends, and never a unit of its own.
#[test]
fn the_player_view_names_the_others_that_are_seen_to_cast() {
    let (mut w, kind, slots) = setup();
    let casters = [(10, 10), (60, 60)].map(|(x, y)| {
        let caster = spawn(&mut w, kind, 0, x, y);
        let target = spawn(&mut w, kind, 0, x + 3, y);
        cast(&mut w, caster, slots.beam, target);
        caster
    });
    spawn(&mut w, kind, 1, 10, 14);
    step(&mut w);
    let casting = |w: &SimWorld, player: u8| {
        let mut out = sim_types::PlayerView::default();
        w.write_player_view(PlayerId(player), &mut out);
        out.casting_others
    };
    assert!(casters.iter().all(|id| w.entities[id].channel.is_some()));
    assert_eq!(casting(&w, 1), [casters[0]]);
    assert_eq!(casting(&w, 0), []);
    w.entities.get_mut(&casters[0]).expect("listed").is_cloaked = true;
    assert_eq!(casting(&w, 1), [], "a cloaked caster is not told");
    w.entities.get_mut(&casters[0]).expect("listed").is_cloaked = false;
    step_with(
        &mut w,
        vec![command(0, casters[0], UnitOrder::CancelChannel, false)],
    );
    assert_eq!(casting(&w, 1), [], "its channel has ended");
}

/// D-2: a status node with `unit: Caster` acts on the context's caster; the target filter's
/// `not_warping` and `without_cargo` refuse a warping unit and a loaded transport.
#[test]
fn caster_status_nodes_and_the_new_filters() {
    let mut w = support::world(
        r#"(name: "mark", duration_ticks: 100.0)"#,
        r#"(name: "mark_caster", node: ApplyStatus((status: "mark", unit: Caster))),
           (name: "unmark_caster", node: RemoveStatus((status: "mark", unit: Caster))),
           (name: "mark_empty", node: ApplyStatus((status: "mark",
                require: Some((without_cargo: true, not_warping: true)))))"#,
    );
    let kind = plain_archetype(&w);
    let caster = spawn(&mut w, kind, 0, 10, 10);
    let target = spawn(&mut w, kind, 0, 13, 10);
    let mark = w.catalog.spells().status_id("mark").expect("named");
    let ctx = context(&w, Some(caster), EffectTarget::Unit(target));
    run(&mut w, "mark_caster", ctx);
    assert!(w.effects().has_status(caster, mark) && !w.effects().has_status(target, mark));
    let held = w.effects().statuses_of(caster)[0];
    assert_eq!(held.context.target, EffectTarget::Unit(caster));
    run(&mut w, "unmark_caster", ctx);
    assert!(!w.effects().has_status(caster, mark));

    let carrier_kind = w
        .catalog
        .archetypes()
        .find(|a| {
            a.capabilities.transport.is_some() && !matches!(a.shape, ShapeKind::BuildingDome { .. })
        })
        .map(|a| a.unit_type_id)
        .expect("invariant: the shipped catalog has a transport unit");
    let carrier = spawn(&mut w, carrier_kind, 0, 20, 20);
    let ctx = context(&w, Some(caster), EffectTarget::Unit(carrier));
    run(&mut w, "mark_empty", ctx);
    assert!(
        w.effects().has_status(carrier, mark),
        "an empty transport passes"
    );
    let carried = spawn(&mut w, kind, 0, 21, 20);
    let empty = spawn(&mut w, carrier_kind, 0, 30, 30);
    assert!(w.load_unit_into_transport(carried, empty));
    let ctx = context(&w, Some(caster), EffectTarget::Unit(empty));
    run(&mut w, "mark_empty", ctx);
    assert!(
        !w.effects().has_status(empty, mark),
        "a transport with cargo is refused"
    );
}
