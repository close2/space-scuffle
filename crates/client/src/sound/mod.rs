//! The sounds of the game: which there are, which are heard, and the device that plays them.
//!
//! # Responsibility
//! ```text
//! sounds.ron + audio/   catalog, clip   what sounds there are, by name
//! effects born          this file       a battle effect asks for the sound of its own name
//! asks                  director        what of it is heard, by hearing, rarity and the caps
//! commands              mixer, device   the thread that plays it
//! ```
//! Everything else that sounds (the interface, alerts, units) asks [`GameSounds::ask`] by name.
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

use bevy::prelude::*;
use sim_core::catalog::UnitCatalog;

pub mod catalog;
pub mod clip;
mod device;
pub mod director;
pub mod hearing;
pub mod mixer;
pub mod volume;

use catalog::{SoundId, Sounds, SoundsError};
use director::{GameSounds, Place, Presence};
use hearing::Hearing;
use mixer::{Command, Mixer};
use volume::SoundVolume;

use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::session::BattleSession;
use crate::effects::catalog::EffectCatalog;
use crate::effects::pool::EffectInstance;
use crate::effects::runtime::{EffectRuntime, Newborn, NO_CLIP};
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
        .add_systems(
            PostUpdate,
            sound_effects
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
#[derive(Debug, Default)]
struct BattleClock {
    battle: Option<SessionGeneration>,
    /// Battle seconds shown last.
    shown: f64,
    /// Real seconds since it last moved.
    still: f64,
}

impl BattleClock {
    /// Takes in a frame that took `real` seconds and shows `battle` at `shown` seconds. Returns
    /// whether what it brought is heard.
    fn advance(&mut self, real: f64, battle: Option<SessionGeneration>, shown: f64) -> bool {
        let moved = shown - self.shown;
        let same = self.battle == battle;
        self.still = if same && moved == 0.0 {
            self.still + real
        } else {
            0.0
        };
        (self.battle, self.shown) = (battle, shown);
        same && !is_past(real, moved)
    }

    fn stands_still(&self) -> bool {
        self.still > STANDS_STILL
    }
}

/// Whether the viewer may hear `effect`: all of it is drawn, or its beginning is seen.
fn is_open(effect: &EffectInstance, fog: Option<&BattleFog>) -> bool {
    effect.fog_clip == NO_CLIP || fog.is_none_or(|fog| fog.sees(effect.anchor.x, effect.anchor.z))
}

/// The sound of `born`, an effect called `effect`: that of its name, unless the catalog gives the
/// shots of the shooter's mode another.
fn sound_of(
    sounds: &Sounds,
    units: Option<&UnitCatalog>,
    born: &Newborn,
    effect: &str,
) -> Option<SoundId> {
    let special = || {
        let shooter = born.shooter?;
        let mode = usize::from(shooter.weapon.mode?);
        let unit = units?.get(shooter.unit_type).ok()?;
        sounds.of_shot(effect, &unit.slug, &unit.modes.get(mode)?.mode_name)
    };
    special().or_else(|| sounds.id(effect))
}

/// Asks for the sounds of the effects born in this frame and has the choice made.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
fn sound_effects(
    mut clock: Local<'_, BattleClock>,
    (mut sounds, volume): (ResMut<'_, GameSounds>, Res<'_, SoundVolume>),
    runtime: Option<ResMut<'_, EffectRuntime>>,
    (catalog, units): (
        Option<Res<'_, EffectCatalog>>,
        Option<Res<'_, CatalogResource>>,
    ),
    session: Res<'_, BattleSession>,
    fog: Option<Res<'_, BattleFog>>,
    (time, effect_time): (Res<'_, Time<Real>>, Res<'_, Time<Virtual>>),
    cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<crate::RtsCamera>>,
) {
    if volume.is_changed() {
        sounds.set_volume(volume.factor());
    }
    let now = time.elapsed_secs_f64();
    let shown = crate::effects::beams::battle_seconds(session.frames.presented_instant());
    let heard = clock.advance(time.delta_secs_f64(), session.frames.generation(), shown);
    if !heard {
        sounds.forget_battle();
    }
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
        let Some(sound) = sound_of(sounds.sounds(), units, born, &named.name) else {
            continue;
        };
        if sounds.sounds().sound(sound).looped {
            sounds.follow(sound, born.effect);
        } else if heard && is_open(effect, fog.as_deref()) && !born.late {
            let due = now + (effect.birth - effects_now).max(0.0);
            sounds.ask_for(sound, Place::At(effect.anchor), due);
        }
    }
    if !runtime.newborns().is_empty() {
        runtime.forget_newborns();
    }
    let silent = clock.stands_still();
    sounds.direct(now, hear, |handle| {
        let effect = runtime.pool().get(handle);
        let Some(effect) =
            effect.filter(|effect| effect.released_at.is_none() && effect.end > effects_now)
        else {
            return Presence::Gone;
        };
        let open = !silent && effect.birth <= effects_now && is_open(effect, fog.as_deref());
        open.then(|| hear(effect.anchor))
            .flatten()
            .map_or(Presence::Unheard, Presence::Heard)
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
