//! The haze units leave behind them in a battle: the player's choice (Q0293).
//!
//! # Responsibility
//! [`UnitHaze`] is the choice, a resource the match menu writes and `settings.ron` remembers
//! ([`crate::skirmish::settings`]). [`UnitHaze::color`] is what it means to the smog volume
//! ([`crate::smog`]), the only reader. Shots, acid, deaths and spells draw their own clouds
//! ([`crate::effects`]) and never ask.
//!
//! # Invariants
//! - The choice is about a battle. The Visual Lab and the swarm always show their coloured smog.
//! - Without haze the smog is neither stepped, uploaded nor drawn.

use std::str::FromStr;

use bevy::prelude::*;

/// Light of the dust, linear RGB: pale sand (Q0293, option c).
const DUST_COLOR: Vec3 = Vec3::new(1.0, 0.90, 0.74);

/// What a moving unit leaves behind it in a battle.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UnitHaze {
    /// Nothing: the ground stays clean, and the smog costs no time.
    #[default]
    Off,
    /// Pale dust, the same for everyone.
    Dust,
    /// Haze in a colour that goes by the unit's running number.
    Coloured,
}

/// Where the haze has its colour from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HazeColor {
    /// From the unit that left it.
    OfUnits,
    /// This light for all of it, linear RGB.
    One(Vec3),
}

impl UnitHaze {
    /// Every choice, in the order the match menu lists them.
    pub const ALL: [Self; 3] = [Self::Off, Self::Dust, Self::Coloured];

    /// The choice's name in the settings and on the command line.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Dust => "dust",
            Self::Coloured => "coloured",
        }
    }

    /// The choice's caption in the match menu.
    #[must_use]
    pub const fn caption(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Dust => "Dust",
            Self::Coloured => "Coloured",
        }
    }

    /// The colour of the haze, or `None` when there is none.
    #[must_use]
    pub const fn color(self) -> Option<HazeColor> {
        match self {
            Self::Off => None,
            Self::Dust => Some(HazeColor::One(DUST_COLOR)),
            Self::Coloured => Some(HazeColor::OfUnits),
        }
    }
}

/// A name that is none of [`UnitHaze::ALL`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown haze '{0}': expected off, dust or coloured")]
pub struct UnknownUnitHaze(String);

impl FromStr for UnitHaze {
    type Err = UnknownUnitHaze;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|haze| haze.name() == name)
            .ok_or_else(|| UnknownUnitHaze(name.to_owned()))
    }
}
