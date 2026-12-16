//! Merge capability specs: what an archetype authors about merging with another unit into a new
//! one (5.0.14 `CAbilMerge`, the templars' Archon Warp; plan
//! `2026-12-15-hellbat-archon-battlecruiser` D-4).
//!
//! # Responsibility
//! A merge consumes two units and makes one: the pair walk together and, on contact, both leave
//! the world without a death while a new unit of the merged archetype appears between them and
//! forms for a while before it acts. This module names, as plain capability data on each source
//! archetype, what such a merge needs: the merged archetype, the time it forms for, and the
//! archetypes the source may pair with.
//!
//! # How it fits
//! `sim_core`'s catalog reads an optional [`MergeSpec`] from `capabilities.merge` of a unit row
//! in `units.ron`, checks it against the complete catalog (`catalog/merges.rs`) and stores it on
//! the archetype's capabilities. The simulation's merge command, approach and contact
//! (`world/merge.rs`) read it. Nothing here is hashed: archetypes are catalog data. No code names
//! a unit (charter §3.3).
//!
//! # Invariants
//! On a loaded catalog [`MergeSpec::into`] names a `merge_only` archetype whose supply cost
//! equals that of any two partners, every name in [`MergeSpec::partners`] is an archetype whose
//! own spec names the same `into` and lists this one, and [`MergeSpec::ticks`] is positive.

use crate::math::SimScalar;
use serde::{Deserialize, Serialize};

/// Two units that merge into one (5.0.14 `CAbilMerge`, the templars' Archon Warp, `liberty`
/// AbilData:3788–3798; plan `2026-12-15-hellbat-archon-battlecruiser` D-4). Catalog data, not
/// hashed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeSpec {
    /// The slug of the archetype the pair becomes; its row carries `merge_only`.
    pub into: String,
    /// Exact ticks from the pair's contact to the merged unit's readiness (5.0.14 `Info`
    /// `Time`, Normal seconds × 25 ÷ 1.4, not rounded): the merged unit forms for
    /// [`Self::whole_ticks`] updates.
    pub ticks: SimScalar,
    /// Slugs of the archetypes this unit may merge with, itself included where allowed.
    pub partners: Vec<String>,
}

impl MergeSpec {
    /// The updates the merged unit forms for: [`Self::ticks`] rounded up, at least 1. A
    /// countdown that starts at `ticks` and falls by one per update reaches zero or below on
    /// exactly this update.
    #[must_use]
    pub fn whole_ticks(&self) -> u32 {
        // Q32.32: the integer part is the raw value shifted down (an arithmetic shift floors),
        // and any fractional bit rounds it up.
        let raw = self.ticks.raw();
        let whole = (raw >> 32) + i64::from(raw & 0xFFFF_FFFF != 0);
        u32::try_from(whole.max(1)).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spec parses as authored, refuses an unknown field, and rounds its time up.
    #[test]
    fn a_merge_parses_and_rounds_up() -> Result<(), ron::error::SpannedError> {
        let spec: MergeSpec = ron::from_str(
            "(into: \"avatar\", ticks: 214.285714285, partners: [\"elder\", \"visitor\"])",
        )?;
        assert_eq!(spec.into, "avatar");
        assert_eq!(spec.partners, ["elder", "visitor"]);
        assert_eq!(spec.whole_ticks(), 215);
        assert!(
            ron::from_str::<MergeSpec>("(into: \"a\", ticks: 1.0, partners: [], x: 1)").is_err()
        );
        Ok(())
    }
}
