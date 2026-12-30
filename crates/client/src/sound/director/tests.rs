//! The choice of what is heard, with the commands to the mixer as its result.

#![allow(clippy::unwrap_used)]

use std::sync::mpsc::{sync_channel, Receiver};

use super::super::catalog::tests::load;
use super::*;

/// A shot of three variants' worth of variety, a rare bang and a hum that goes on.
const SOUNDS: &str = r#"
    (name: "shot", files: ["a.wav", "b.wav"], gain: 0.5, repeat: 0.05, at_once: 3),
    (name: "bang", files: ["a.wav"], gain: 0.5, repeat: 0.0, at_once: 2),
    (name: "hum", files: ["b.wav"], gain: 0.5, repeat: 0.0, at_once: 1, loop: true),
"#;

fn sounds(voices: usize) -> (GameSounds, Receiver<Command>) {
    let (send, receive) = sync_channel(64);
    (
        GameSounds::new(load(voices, SOUNDS).unwrap(), send),
        receive,
    )
}

/// What was started when nothing was.
const NOTHING: [f32; 0] = [];

/// A place whose loudness is `loudness`.
fn at(loudness: f32) -> Place {
    Place::At(Vec3::X * loudness)
}

fn hear(point: Vec3) -> Option<Hearing> {
    (point.x > 0.0).then_some(Hearing {
        loudness: point.x,
        side: 0.0,
    })
}

fn effect(index: u32) -> EffectHandle {
    EffectHandle {
        index,
        generation: 0,
    }
}

/// Directs one frame in which nothing is followed.
fn direct(sounds: &mut GameSounds, now: f64) {
    sounds.direct(now, hear, |_| Presence::Gone);
}

/// The loudness of the left ear of everything started, less the gain of 0.5 all have here.
fn started(commands: &Receiver<Command>) -> Vec<f32> {
    let loudness = |command| match command {
        Command::Start { ears, .. } => {
            Some((ears[0] / (0.5 * std::f32::consts::FRAC_1_SQRT_2) * 100.0).round() / 100.0)
        }
        _ => None,
    };
    commands.try_iter().filter_map(loudness).collect()
}

#[test]
fn of_many_alike_the_nearest_sounds_and_the_next_waits_its_repeat_out() {
    let (mut sounds, commands) = sounds(8);
    for loudness in [0.2, 0.9, 0.4] {
        sounds.ask("shot", at(loudness), 0.0);
    }
    sounds.ask("shot", at(0.0), 0.0);
    sounds.ask("unknown", at(1.0), 0.0);
    direct(&mut sounds, 0.0);
    assert_eq!(started(&commands), [0.9]);
    sounds.ask("shot", at(1.0), 0.0);
    direct(&mut sounds, 0.04);
    assert_eq!(started(&commands), NOTHING, "too soon, and not made up for");
    direct(&mut sounds, 0.06);
    assert_eq!(started(&commands), NOTHING);
    sounds.ask("shot", at(0.3), 0.0);
    direct(&mut sounds, 0.06);
    assert_eq!(started(&commands), [0.3]);
}

#[test]
fn a_full_kind_gives_way_only_to_a_clearly_louder_one() {
    let (mut sounds, commands) = sounds(8);
    sounds.ask("bang", at(0.5), 0.0);
    sounds.ask("bang", at(0.4), 0.0);
    direct(&mut sounds, 0.0);
    assert_eq!(started(&commands), [0.5, 0.4]);
    sounds.ask("bang", at(0.45), 0.0);
    direct(&mut sounds, 0.01);
    assert_eq!(commands.try_iter().count(), 0);
    sounds.ask("bang", at(0.8), 0.0);
    direct(&mut sounds, 0.01);
    let told: Vec<_> = commands.try_iter().collect();
    assert!(
        matches!(
            told[..],
            [Command::Stop { voice: 1 }, Command::Start { .. }]
        ),
        "{told:?}"
    );
    // The clips last a tenth of a second, and then there is room again.
    sounds.ask("bang", at(0.1), 0.0);
    direct(&mut sounds, 0.2);
    assert_eq!(started(&commands), [0.1]);
}

#[test]
fn a_rare_sound_takes_the_place_of_a_frequent_one() {
    let (mut sounds, commands) = sounds(3);
    for (shot, now) in [0.0, 0.06, 0.12].into_iter().enumerate() {
        sounds.ask("shot", at(0.6), 0.0);
        direct(&mut sounds, now);
        // Three long clips, as far as the choice is concerned.
        sounds.voices[shot].ends = 10.0;
    }
    assert_eq!(started(&commands).len(), 3);
    sounds.ask("bang", at(0.5), 0.0);
    direct(&mut sounds, 0.2);
    let told: Vec<_> = commands.try_iter().collect();
    assert!(
        matches!(
            told[..],
            [Command::Stop { voice: 2 }, Command::Start { .. }]
        ),
        "the third shot was worth the least: {told:?}"
    );
    assert_eq!(sounds.voices.len(), 3);
}

#[test]
fn a_sound_waits_for_its_moment_and_a_skipped_past_is_not_played() {
    let (mut sounds, commands) = sounds(8);
    sounds.ask("bang", at(0.5), 1.0);
    direct(&mut sounds, 0.9);
    assert_eq!(started(&commands), NOTHING);
    direct(&mut sounds, 1.0);
    assert_eq!(started(&commands), [0.5]);
    sounds.ask("bang", at(0.5), 2.0);
    sounds.ask("bang", Place::Interface, 2.0);
    sounds.forget_battle();
    direct(&mut sounds, 3.0);
    assert_eq!(started(&commands), [1.0], "the interface's alone");
}

#[test]
fn a_loop_follows_its_effect() {
    let (mut sounds, commands) = sounds(8);
    let heard = |loudness| Presence::Heard(hear(Vec3::X * loudness).unwrap());
    sounds.ask("hum", at(1.0), 0.0);
    follow(&mut sounds, "shot", effect(1));
    follow(&mut sounds, "hum", effect(1));
    sounds.direct(0.0, hear, |_| Presence::Unheard);
    assert_eq!(commands.try_iter().count(), 0, "nothing of that is heard");
    // It is heard when the camera comes to it, once, and louder as it comes nearer.
    sounds.direct(1.0, hear, |_| heard(0.5));
    sounds.direct(2.0, hear, |_| heard(0.5));
    assert_eq!(started(&commands), [0.5]);
    sounds.direct(3.0, hear, |_| heard(0.9));
    assert!(matches!(
        commands.try_iter().collect::<Vec<_>>()[..],
        [Command::Turn { voice: 0, .. }]
    ));
    // A second one takes the only place when the first ends.
    follow(&mut sounds, "hum", effect(2));
    sounds.direct(4.0, hear, |_| heard(0.9));
    assert_eq!(commands.try_iter().count(), 0);
    let first_gone = |cause| match cause {
        Cause::Effect(EffectHandle { index: 1, .. }) => Presence::Gone,
        _ => heard(0.9),
    };
    sounds.direct(5.0, hear, first_gone);
    let told: Vec<_> = commands.try_iter().collect();
    assert!(
        matches!(
            told[..],
            [Command::Stop { voice: 0 }, Command::Start { voice: 1, .. }]
        ),
        "{told:?}"
    );
    sounds.direct(6.0, hear, |_| Presence::Gone);
    assert!(matches!(
        commands.try_iter().collect::<Vec<_>>()[..],
        [Command::Stop { voice: 1 }]
    ));
    assert!(sounds.voices.is_empty() && sounds.followed.is_empty());
}

#[test]
fn a_chain_of_short_causes_is_one_loop() {
    let (mut sounds, commands) = sounds(8);
    let hum = sounds.sounds().id("hum").unwrap();
    let heard = Presence::Heard(Hearing::INTERFACE);
    let only = |index| {
        move |cause| match cause {
            Cause::Effect(handle) if handle.index == index => heard,
            _ => Presence::Gone,
        }
    };
    for index in 0..4 {
        let earlier = |cause| index > 0 && cause == Cause::Effect(effect(index - 1));
        sounds.follow_on(hum, Cause::Effect(effect(index)), earlier);
        sounds.direct(f64::from(index), hear, only(index));
    }
    assert_eq!(started(&commands), [1.0]);
    // The same cause is followed once, however often it is told.
    sounds.follow(hum, Cause::Effect(effect(3)));
    assert_eq!(sounds.followed.len(), 1);
    sounds.follow_on(hum, Cause::Effect(effect(9)), |_| false);
    assert_eq!(sounds.followed.len(), 2, "somewhere else");
    direct(&mut sounds, 9.0);
    assert!(sounds.voices.is_empty() && sounds.followed.is_empty());
}

#[test]
fn a_loop_is_ended_as_soon_as_the_mixer_takes_commands_again() {
    let (send, commands) = sync_channel(1);
    let mut sounds = GameSounds::new(load(8, SOUNDS).unwrap(), send);
    follow(&mut sounds, "hum", effect(1));
    let heard = Presence::Heard(Hearing::INTERFACE);
    sounds.direct(0.0, hear, |_| heard);
    direct(&mut sounds, 1.0);
    assert_eq!(sounds.voices.len(), 1, "the channel is full");
    assert_eq!(started(&commands).len(), 1);
    direct(&mut sounds, 2.0);
    assert!(matches!(
        commands.try_iter().next(),
        Some(Command::Stop { voice: 0 })
    ));
    assert!(sounds.voices.is_empty());
    // And a mixer that is gone holds nothing up.
    drop(commands);
    follow(&mut sounds, "hum", effect(1));
    sounds.ask("bang", at(1.0), 0.0);
    sounds.direct(3.0, hear, |_| heard);
    direct(&mut sounds, 4.0);
    assert!(sounds.voices.is_empty() && sounds.followed.is_empty());
}

#[test]
fn variants_are_all_used_and_never_twice_in_a_row() {
    let mut random = Random(1);
    let mut last = None;
    let mut used = [0; 4];
    for _ in 0..1_000 {
        let variant = random.variant(4, last);
        assert_ne!(Some(variant), last);
        used[variant] += 1;
        last = Some(variant);
    }
    assert!(used.iter().all(|&times| times > 200), "{used:?}");
    assert_eq!(random.variant(1, Some(0)), 0);
}

/// Lets the sound called `name` follow `effect`.
fn follow(sounds: &mut GameSounds, name: &str, effect: EffectHandle) {
    let sound = sounds.sounds().id(name).unwrap();
    sounds.follow(sound, Cause::Effect(effect));
}

#[test]
fn the_interface_has_its_place_in_a_battle_and_keeps_it() {
    let (mut sounds, commands) = sounds(2);
    sounds.ask("shot", at(1.0), 0.0);
    sounds.ask("bang", at(0.9), 0.0);
    direct(&mut sounds, 0.0);
    assert_eq!(started(&commands).len(), 2);
    // All voices are taken by louder sounds, and more are asked for than can wait.
    for _ in 0..2 * MOST_WAITING {
        sounds.ask("bang", at(0.8), 0.01);
    }
    sounds.ask("bang", Place::Interface, 0.0);
    sounds.voices[0].loudness = 5.0;
    direct(&mut sounds, 0.005);
    let told: Vec<_> = commands.try_iter().collect();
    assert!(
        matches!(
            told[..],
            [Command::Stop { voice: 1 }, Command::Start { .. }]
        ),
        "{told:?}"
    );
    sounds.forget_battle();
    sounds.voices[0].strength = 9.0;
    let interface = sounds.voices.iter().find(|v| v.role == Role::Interface);
    let interface = interface.unwrap().number;
    for loudness in [3.0, 100.0] {
        sounds.ask("shot", at(loudness), 0.0);
        direct(&mut sounds, 0.06);
        assert!(sounds.voices.iter().any(|voice| voice.number == interface));
    }
}

#[test]
fn units_answer_one_at_a_time() {
    let (mut sounds, commands) = sounds(8);
    sounds.ask("shot", Place::Unit, 0.0);
    sounds.ask("bang", Place::Unit, 0.0);
    direct(&mut sounds, 0.0);
    assert_eq!(started(&commands).len(), 1);
    sounds.ask("bang", Place::Unit, 0.0);
    sounds.ask("bang", Place::Interface, 0.0);
    direct(&mut sounds, 0.06);
    assert_eq!(started(&commands).len(), 1, "the interface alone");
    // The clips last a tenth of a second.
    sounds.ask("bang", Place::Unit, 0.0);
    direct(&mut sounds, 0.3);
    assert_eq!(started(&commands).len(), 1);
}
