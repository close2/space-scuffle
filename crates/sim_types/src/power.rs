//! Power capability specs: what a structure authors about power fields (plan
//! `2026-12-02-morphs-larva-warpin-power` D-12).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 powers Protoss structures from power fields: a Pylon's
//! `CBehaviorPowerSource` (`PowerSource`, radius 6.5, not onto higher ground) powers every
//! `CBehaviorPowerUser` whose centre it covers; an unpowered user loses its queue, its attack and
//! its detection (`PowerUserQueue`), and a user can be placed only where power reaches. A second,
//! faster level (`PowerSourceFast`, level 2) turns on while the Pylon stands inside a
//! `FastEnablerPowerSource` field (the Nexus's, the Warp Gate's). This module names those parts
//! as plain capability data on the archetype that carries them, keyed by nothing but that
//! archetype (charter §3.3):
//! - [`PowerNetworkId`] indexes a power network (5.0.14's `PowerLink`), resolved at load from the
//!   network name a row authors.
//! - [`PowerSourceSpec`] is one field a structure provides.
//! - [`PowerUserSpec`] is a structure's need for power.
//!
//! # How it fits
//! `sim_core`'s catalog reads `power_sources` and `power_user` from `structures.ron`, resolves
//! every network name into a [`PowerNetworkId`] and checks that every network a user or a
//! requirement names has a source. The simulation's power phase derives, once per tick, each
//! point's power level from the sources standing then; nothing here, and nothing the phase
//! derives, is hashed: archetypes are catalog data, and power is a function of hashed state.
//!
//! # Invariants
//! - A loaded [`PowerSourceSpec`] has a positive finite radius, a level of at least 1, and a
//!   requirement (if any) on a network whose sources have none, so one second pass settles every
//!   requirement.
//! - A loaded [`PowerUserSpec`] names a network some archetype provides, with both levels at
//!   least 1.

use crate::math::SimScalar;
use serde::{Deserialize, Serialize};

/// The index of a power network in the loaded catalog's network table (5.0.14 `PowerLink`: the
/// source behaviour a user or a requirement links to). Assigned at load in the order the network
/// names first appear; never hashed.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PowerNetworkId(pub u8);

/// Which ground a power field reaches, judged by cliff level against the source's own cell
/// (5.0.14 `CliffLevelFlags` of `CBehaviorPowerSource`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CliffReach {
    /// Every cliff level.
    #[default]
    Any,
    /// The source's level and lower (`CliffLevelFlags Higher 0`: the Pylon's fields).
    NotHigher,
    /// The source's level and higher (`CliffLevelFlags Lower 0`: the fast enablers).
    NotLower,
}

impl CliffReach {
    /// Whether a field of this reach from a source on cliff level `source` reaches a point on
    /// cliff level `point` (both cliff plateaus, 0 to 3).
    #[must_use]
    pub const fn reaches(self, source: u8, point: u8) -> bool {
        match self {
            Self::Any => true,
            Self::NotHigher => point <= source,
            Self::NotLower => point >= source,
        }
    }
}

/// A requirement a power source must meet before it provides its field: the source's own centre
/// must stand at `level` or more on `network` (5.0.14: `PowerSourceFast` is enabled only by the
/// Pylon's `FastEnablerPowerUser` stage `MinPowerLevel 2`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerRequirement {
    /// The network the source's centre must be powered on.
    pub network: PowerNetworkId,
    /// The least level required there, at least 1.
    pub level: u8,
}

/// One power field a structure provides (5.0.14 `CBehaviorPowerSource`).
///
/// The field covers every point within `radius` world units of the structure's centre
/// (inclusive) that `reach` allows, at `level` on `network`. A point's level on a network is the
/// highest level of the fields covering it, 0 when none does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerSourceSpec {
    /// The network this field powers (`PowerLink`, or the behaviour's own name).
    pub network: PowerNetworkId,
    /// The field's radius, world units from the structure's centre (`Radius`); positive.
    pub radius: SimScalar,
    /// The level the field provides (`PowerLevel`), at least 1.
    pub level: u8,
    /// The ground the field reaches (`CliffLevelFlags`).
    pub reach: CliffReach,
    /// Whether the field is on while the structure is under construction
    /// (`ProvidePowerWhileUnderConstruction`: the Nexus's fast enabler); otherwise only once it
    /// has completed.
    pub while_under_construction: bool,
    /// What the structure's own centre must be powered at for the field to be on; `None` for a
    /// field that needs nothing.
    pub requires: Option<PowerRequirement>,
    /// Whether the field is on only while the structure runs a morph job (5.0.14
    /// `Requirements IsGatewayMorphing`: a Gateway morphing into a Warp Gate).
    pub only_while_morphing: bool,
}

/// A structure's need for power (5.0.14 `CBehaviorPowerUser` `PowerUserQueue`).
///
/// A completed user whose centre stands below `min_level` on `network` is unpowered: its
/// production and research do not count down and admit nothing, it neither attacks nor casts,
/// it neither detects nor counts as a threat, and its construction and rally are kept (the
/// `PowerStageArray` of `PowerUserQueue`). A user can be placed only on a site whose centre has
/// `place_level` (`PlacementMinPowerLevel`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerUserSpec {
    /// The network the user draws on (`PowerLink`).
    pub network: PowerNetworkId,
    /// The least level a site's centre needs for the user to be placed there, at least 1.
    pub place_level: u8,
    /// The least level at which a completed user works (the first `PowerStageArray` entry with
    /// no modification, `MinPowerLevel 1`), at least 1.
    pub min_level: u8,
}

#[cfg(test)]
mod tests {
    use super::CliffReach;

    #[test]
    fn each_reach_admits_exactly_its_levels() {
        for source in 0..=3_u8 {
            for point in 0..=3_u8 {
                assert!(CliffReach::Any.reaches(source, point));
                assert_eq!(
                    CliffReach::NotHigher.reaches(source, point),
                    point <= source
                );
                assert_eq!(CliffReach::NotLower.reaches(source, point), point >= source);
            }
        }
    }

    #[test]
    fn an_omitted_reach_reads_as_any() -> Result<(), ron::error::SpannedError> {
        #[derive(serde::Deserialize)]
        struct Row {
            #[serde(default)]
            reach: CliffReach,
        }
        let row: Row = ron::from_str("(reach: NotHigher)")?;
        assert_eq!(row.reach, CliffReach::NotHigher);
        let row: Row = ron::from_str("()")?;
        assert_eq!(row.reach, CliffReach::Any);
        Ok(())
    }
}
