//! How loud the game is: the player's choice.
//!
//! [`SoundVolume`] is a resource the match menu writes and `settings.ron` remembers
//! ([`crate::skirmish::settings`]). It exists only in a client that has sounds ([`super::install`]), and
//! the menu shows the choice only then.

use std::str::FromStr;

use bevy::prelude::Resource;

/// The loudness of everything.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SoundVolume {
    /// Nothing is heard.
    Off,
    /// 30 %.
    Low,
    /// 50 %.
    Half,
    /// 70 %.
    #[default]
    High,
    /// 100 %.
    Full,
}

impl SoundVolume {
    /// Every choice, in the order the match menu lists them.
    pub const ALL: [Self; 5] = [Self::Off, Self::Low, Self::Half, Self::High, Self::Full];

    /// The choice's name in the settings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "30",
            Self::Half => "50",
            Self::High => "70",
            Self::Full => "100",
        }
    }

    /// The choice's caption in the match menu.
    #[must_use]
    pub const fn caption(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low => "30 %",
            Self::Half => "50 %",
            Self::High => "70 %",
            Self::Full => "100 %",
        }
    }

    /// The factor on every sample: the square of the share, because the ear hears half the level as
    /// far more than half as loud.
    #[must_use]
    pub const fn factor(self) -> f32 {
        let share = match self {
            Self::Off => 0.0,
            Self::Low => 0.3,
            Self::Half => 0.5,
            Self::High => 0.7,
            Self::Full => 1.0,
        };
        share * share
    }
}

/// A name that is none of [`SoundVolume::ALL`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown volume '{0}': expected off, 30, 50, 70 or 100")]
pub struct UnknownVolume(String);

impl FromStr for SoundVolume {
    type Err = UnknownVolume;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|volume| volume.name() == name)
            .ok_or_else(|| UnknownVolume(name.to_owned()))
    }
}
