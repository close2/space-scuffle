//! The sounds of the game: which there are, which are heard, and the device that plays them.
//!
//! # Responsibility
//! ```text
//! sounds.ron + audio/   catalog, clip   what sounds there are, by name
//! effects born          this file       a battle effect asks for the sound of its own name
//! news, answers         cues, interface what the player is told and what answers them
//! buildings, work       world           what happens in the battle without an effect
//! asks                  director        what of it is heard, by hearing, rarity and the caps
//! commands              mixer, device   the thread that plays it
//! ```
//! Everything that sounds asks [`GameSounds::ask`] by name.
//!
//! # What is heard of the battle
//! Only what is drawn: an effect exists where the fog admits its event, and one the fog cuts sounds
//! only where the viewer sees its beginning, or a shot out of the dark would tell where it came from.
//! Battle time that passes faster than the clock on the wall is a past being caught up with, after a
//! comeback, a stall or a hidden window, and is not played ([`is_past`]).
//!
//! # Invariants
//! - Only a game a person plays opens a device ([`start`], called for
//!   [`PlayerStart::sound`](crate::skirmish::settings::PlayerStart)). Tests, captures and the lab have
//!   none of this, or an [`install`] whose commands go to the test.
//! - Sound reads the battle's presentation and changes nothing of it.

use std::path::Path;
use std::sync::mpsc::{sync_channel, SyncSender};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use sim_core::catalog::UnitCatalog;

pub mod catalog;
pub mod clip;
pub mod cues;
mod device;
pub mod director;
pub mod hearing;
mod interface;
pub mod mixer;
pub mod volume;
mod world;

#[cfg(test)]
mod page_tests;

use catalog::{SoundId, Sounds, SoundsError};
use director::{Cause, GameSounds, Place, Presence};
use hearing::Hearing;
use mixer::{Command, Mixer};
use volume::SoundVolume;
use world::WorldSounds;

use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::session::BattleSession;
use crate::effects::catalog::EffectCatalog;
use crate::effects::pool::EffectInstance;
use crate::effects::runtime::{EffectRuntime, Newborn, NO_CLIP};
use crate::net_match::NetMatch;
use crate::presentation::AudioPolicy;
use crate::CatalogResource;

/// Commands that may be under way to the mixer, which takes them every few milliseconds.
const COMMANDS: usize = 256;

/// Seconds the battle may run ahead of the clock on the wall in one frame and still be the present:
/// three ticks.
const AHEAD: f64 = 0.12;

/// Seconds after which a frame ends a pause of the program and not a slow frame.
const STALL: f64 = 0.5;

/// Seconds the battle must stand still for its loops to fall silent. A match over a network halts for
/// moments that nobody should hear.
const STANDS_STILL: f64 = 0.3;

/// World units within which a short effect carries on the one before it.
const NEXT_WITHIN: f32 = 1.5;

/// Periods after which an effect that is laid again and again was laid for the last time.
const MISSED: f64 = 2.0;

/// Gives `app` the sounds under `assets_root` and starts the thread that plays them. While the
/// catalog is empty it does neither, and no device is opened.
///
/// # Errors
/// [`SoundsError`] when the catalog or a clip cannot be used. A missing device is none: the game is
/// silent then, and the log says so.
pub fn start(app: &mut App, assets_root: &Path) -> Result<(), SoundsError> {
    let sounds = Sounds::load(assets_root)?;
    if sounds.is_empty() {
        info!("The sound catalog is empty; no audio device is opened");
        return Ok(());
    }
    let (send, receive) = sync_channel(COMMANDS);
    // What fades out sounds beside what took its place.
    let mixer = Mixer::new(receive, 2 * sounds.voices());
    if let Err(error) = device::play(mixer) {
        warn!("The game is silent: no thread for its sounds: {error}");
        return Ok(());
    }
    info!("{} sounds are loaded", sounds.len());
    app.insert_resource(AudioPolicy::Playing);
    install(app, sounds, send);
    Ok(())
}

/// Has the battle of `app` ask for `sounds`, whose commands go to `commands`.
pub fn install(app: &mut App, sounds: Sounds, commands: SyncSender<Command>) {
    app.insert_resource(GameSounds::new(sounds, commands))
        .init_resource::<SoundVolume>()
        .init_resource::<BattleClock>()
        .init_resource::<WorldSounds>()
        .add_systems(
            PostUpdate,
            (
                follow_battle,
                interface::sound_interface,
                world::sound_world,
                sound_effects,
            )
                .chain()
                .after(crate::effects::systems::build_effect_frame)
                .after(TransformSystem::TransformPropagate),
        );
}

/// Whether a frame that took `real` seconds and moved the battle by `battle` seconds shows a past
/// that is caught up with, and not what happens now.
#[must_use]
fn is_past(real: f64, battle: f64) -> bool {
    real > STALL || battle - real > AHEAD || battle < -AHEAD
}

/// The battle's clock over the last frames.
#[derive(Resource, Debug, Default)]
struct BattleClock {
    battle: Option<SessionGeneration>,
    /// Battle seconds shown last.
    shown: f64,
    /// Real seconds since it last moved.
    still: f64,
    /// See [`Self::is_heard`].
    heard: bool,
}

impl BattleClock {
    /// Takes in a frame that took `real` seconds and shows `battle` at `shown` seconds. Returns
    /// [`Self::is_heard`].
    fn advance(&mut self, real: f64, battle: Option<SessionGeneration>, shown: f64) -> bool {
        let moved = shown - self.shown;
        let same = self.battle == battle;
        self.still = if same && moved == 0.0 {
            self.still + real
        } else {
            0.0
        };
        (self.battle, self.shown) = (battle, shown);
        self.heard = same && !is_past(real, moved);
        self.heard
    }

    /// Whether what this frame brought happens now, and is not a past that is caught up with.
    const fn is_heard(&self) -> bool {
        self.heard
    }

    fn stands_still(&self) -> bool {
        self.still > STANDS_STILL
    }
}

/// Whether the viewer may hear `effect`: all of it is drawn, or its beginning is seen.
fn is_open(effect: &EffectInstance, fog: Option<&BattleFog>) -> bool {
    effect.fog_clip == NO_CLIP || fog.is_none_or(|fog| fog.sees(effect.anchor.x, effect.anchor.z))
}

/// The sound of `born`, an effect called `effect`: that of its name, unless it is a building's death or
/// the catalog gives the shooter's shots another, and that was made.
fn sound_of(
    (sounds, world): (&Sounds, &WorldSounds),
    units: Option<&UnitCatalog>,
    born: &Newborn,
    effect: &str,
) -> Option<SoundId> {
    let special = || {
        let shooter = born.shooter?;
        let unit = units?.get(shooter.unit_type).ok()?;
        let mode = match shooter.weapon.mode {
            Some(mode) => Some(unit.modes.get(usize::from(mode))?.mode_name.as_str()),
            None => None,
        };
        sounds.of_shot(effect, &unit.slug, mode)
    };
    let death = born.fallen.and_then(|fallen| world.destroyed(fallen));
    death.or_else(special).or_else(|| sounds.id(effect))
}

/// Whether `next` carries on what `earlier`, an effect of the same sound, showed: a beam burns its target,
/// and a buried unit stirs the ground, by a new short effect every few ticks.
fn goes_on_with(earlier: &EffectInstance, next: &EffectInstance) -> bool {
    !earlier.held && !next.held && earlier.anchor.distance(next.anchor) < NEXT_WITHIN
}

/// Until when `effect` sounds, if it loops. One that is laid again every `repeat` seconds is over when the
/// next is not laid, though its mark on the ground stays.
fn sounds_until(effect: &EffectInstance, repeat: Option<f32>) -> f64 {
    let next_missed = |repeat| effect.birth + MISSED * f64::from(repeat);
    repeat.map_or(effect.end, |repeat| effect.end.min(next_missed(repeat)))
}

/// Keeps the [`BattleClock`], and drops what the battle asked for when its moment was skipped.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn follow_battle(
    mut clock: ResMut<'_, BattleClock>,
    mut sounds: ResMut<'_, GameSounds>,
    session: Res<'_, BattleSession>,
    time: Res<'_, Time<Real>>,
) {
    let shown = crate::effects::beams::battle_seconds(session.frames.presented_instant());
    if !clock.advance(time.delta_secs_f64(), session.frames.generation(), shown) {
        sounds.forget_battle();
    }
}

/// The battle as the player is shown it.
#[derive(SystemParam)]
struct Shown<'w> {
    session: Res<'w, BattleSession>,
    world: Res<'w, WorldSounds>,
    fog: Option<Res<'w, BattleFog>>,
    net: Option<Res<'w, NetMatch>>,
}

/// Asks for the sounds of the effects born in this frame and has the choice made.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn sound_effects(
    clock: Res<'_, BattleClock>,
    (mut sounds, volume): (ResMut<'_, GameSounds>, Res<'_, SoundVolume>),
    runtime: Option<ResMut<'_, EffectRuntime>>,
    (catalog, units): (
        Option<Res<'_, EffectCatalog>>,
        Option<Res<'_, CatalogResource>>,
    ),
    battle: Shown<'_>,
    (time, effect_time): (Res<'_, Time<Real>>, Res<'_, Time<Virtual>>),
    cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<crate::RtsCamera>>,
) {
    if volume.is_changed() {
        sounds.set_volume(volume.factor());
    }
    let now = time.elapsed_secs_f64();
    let fog = battle.fog.as_deref();
    let heard = clock.is_heard();
    let camera = cameras.get_single().ok();
    let hear = |place: Vec3| {
        let (camera, transform) = camera?;
        Hearing::at(camera.world_to_ndc(transform, place)?)
    };
    let (Some(mut runtime), Some(catalog)) = (runtime, catalog) else {
        sounds.direct(now, hear, |_| Presence::Gone);
        return;
    };
    let effects_now = effect_time.elapsed_secs_f64();
    for born in runtime.newborns() {
        let Some(effect) = runtime.pool().get(born.effect) else {
            continue;
        };
        let Some(named) = catalog.effect(effect.effect) else {
            continue;
        };
        let units = units.as_ref().map(|units| &units.0);
        let Some(sound) = sound_of((sounds.sounds(), &battle.world), units, born, &named.name)
        else {
            continue;
        };
        if sounds.sounds().sound(sound).looped {
            let goes_on = |earlier| {
                let Cause::Effect(earlier) = earlier else {
                    return false;
                };
                let earlier = runtime.pool().get(earlier);
                earlier.is_some_and(|earlier| goes_on_with(earlier, effect))
            };
            sounds.follow_on(sound, Cause::Effect(born.effect), goes_on);
        } else if heard && is_open(effect, fog) && !born.late {
            let due = now + (effect.birth - effects_now).max(0.0);
            sounds.ask_for(sound, Place::At(effect.anchor), due);
        }
    }
    if !runtime.newborns().is_empty() {
        runtime.forget_newborns();
    }
    let shown = battle.session.frames.presented();
    let silent = clock.stands_still()
        || shown.match_result.is_over()
        || battle.net.as_ref().is_some_and(|net| net.is_returning());
    let heard_at = |place: Option<Vec3>| {
        let hearing = place.filter(|_| !silent).and_then(hear);
        hearing.map_or(Presence::Unheard, Presence::Heard)
    };
    sounds.direct(now, hear, |cause| {
        let handle = match cause {
            Cause::Effect(handle) => handle,
            Cause::Ongoing(ongoing) => {
                return battle
                    .world
                    .presence(ongoing, (&shown.bubbles, fog), heard_at);
            }
        };
        let effect = runtime.pool().get(handle);
        let lasts = |effect: &&EffectInstance| {
            let repeat = catalog.effect(effect.effect).and_then(|named| named.repeat);
            effect.released_at.is_none() && sounds_until(effect, repeat) > effects_now
        };
        let Some(effect) = effect.filter(lasts) else {
            return Presence::Gone;
        };
        let open = effect.birth <= effects_now && is_open(effect, fog);
        heard_at(open.then_some(effect.anchor))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_battle_that_keeps_to_the_clock_is_heard() {
        let frame = 1.0 / 60.0;
        assert!(!is_past(frame, frame));
        assert!(!is_past(0.25, 0.25), "a slow frame");
        assert!(!is_past(1.0 / 30.0, 4.0 / 30.0), "four times the speed");
        assert!(is_past(frame, 0.2), "five ticks in a short frame");
        assert!(is_past(frame, 600.0), "a match that was entered again");
        assert!(is_past(3.0, 0.25), "a window that was hidden");
        assert!(is_past(frame, -1.0), "another battle");
    }

    #[test]
    fn a_battle_that_begins_or_stands_still_is_told_apart() {
        let mut clock = BattleClock::default();
        let first = SessionGeneration::FIRST;
        let second = first.next().ok();
        let first = Some(first);
        assert!(!clock.advance(0.02, first, 0.0), "its first frame");
        assert!(clock.advance(0.02, first, 0.02));
        for _ in 0..10 {
            assert!(clock.advance(0.02, first, 0.02));
        }
        assert!(!clock.stands_still(), "a moment's halt");
        for _ in 0..10 {
            clock.advance(0.02, first, 0.02);
        }
        assert!(clock.stands_still());
        clock.advance(0.02, first, 0.04);
        assert!(!clock.stands_still());
        assert!(!clock.advance(0.02, second, 0.06));
    }
}
