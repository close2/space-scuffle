//! Shared non-editor presentation plugins and whether an application may play sound.
//!
//! Game and capture applications use the real default renderer, but never Bevy's audio plugin: it
//! opens a device whether there is a sound or not, and prints every error of it. A game that a person
//! plays has [`crate::sound`] instead, which owns its device; everything else is silent.

use bevy::app::PluginGroupBuilder;
use bevy::audio::AudioPlugin;
use bevy::log::LogPlugin;
use bevy::prelude::*;
use serde::Serialize;

/// Audio capability recorded by the game and its verification artifacts.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AudioPolicy {
    /// Nothing is played and no device is opened: captures, tests, tools, the lab, and a game that
    /// has no sound.
    Disabled,
    /// Sounds are loaded and sent to the default audio device ([`crate::sound::start`]). Whether there is
    /// such a device, only the log says.
    Playing,
}

/// Real Bevy presentation plugins with the game's explicit audio policy.
///
/// Window, asset and renderer settings remain configurable through normal
/// [`PluginGroup::set`]. The log goes into a file too if the app has one
/// ([`crate::log_file`]). This group is intentionally separate from editor setup.
pub struct GamePresentationPlugins;

impl PluginGroup for GamePresentationPlugins {
    fn build(self) -> PluginGroupBuilder {
        DefaultPlugins
            .build()
            .disable::<AudioPlugin>()
            .set(LogPlugin {
                custom_layer: crate::log_file::layer,
                ..LogPlugin::default()
            })
            .add(AudioPolicyPlugin)
    }
}

struct AudioPolicyPlugin;

impl Plugin for AudioPolicyPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(AudioPolicy::Disabled)
            .add_systems(Startup, report_audio_policy);
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn report_audio_policy(policy: Res<'_, AudioPolicy>) {
    info!("Game audio policy: {:?}", *policy);
}

#[cfg(test)]
mod tests {
    use super::{AudioPolicy, AudioPolicyPlugin};
    use bevy::audio::AudioPlugin;
    use bevy::prelude::*;

    #[test]
    fn policy_is_explicit_without_installing_audio_or_playback_assets(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::new();
        app.add_plugins(AudioPolicyPlugin);
        app.update();
        let policy = app.world().resource::<AudioPolicy>();
        assert_eq!(*policy, AudioPolicy::Disabled);
        assert_eq!(ron::to_string(policy)?, "Disabled");
        assert!(!app.is_plugin_added::<AudioPlugin>());
        assert!(!app.world().contains_resource::<Assets<AudioSource>>());
        Ok(())
    }
}
