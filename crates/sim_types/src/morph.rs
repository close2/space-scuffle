//! Morph capability specs: what an archetype authors about turning into another archetype (plan
//! `2026-12-02-morphs-larva-warpin-power` D-1, D-2, D-3; Amendment 1 D-5, D-9).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 turns a unit or a structure into another type in place (`CAbilMorph`:
//! `MorphToRavager`, `UpgradeToOrbital`, …). This module names, as plain capability data on the
//! source archetype, everything such a morph needs: the target and an optional cocoon to pass
//! through, the time, the share of the price a cancel returns, the structures it requires, and
//! how the source behaves while it morphs. The price itself is not authored here: rows carry
//! totals, and the increment is the target's total less the source's (D-2), derived and checked
//! by the catalog when it loads.
//!
//! # How it fits
//! `sim_core`'s catalog reads a list of [`MorphSpec`] from `capabilities.morphs` of a unit row in
//! `units.ron` and from `morphs` of a row in `structures.ron`, checks every reference, increment
//! and cycle against the complete catalog, and stores the list on the archetype's capabilities.
//! The simulation's morph admission, countdown and cancel read it. Nothing here is hashed:
//! archetypes are catalog data. No code names a unit (charter §3.3).
//!
//! # Invariants
//! - A loaded catalog's [`MorphSpec::into`] and [`MorphSpec::via`] name archetypes of the
//!   complete catalog, distinct from each other and from the source.
//! - A loaded spec has a positive [`MorphSpec::ticks`] and a [`MorphSpec::refund_percent`] of at
//!   most 100, and its target's costs and supply are at least the source's.

use crate::math::SimScalar;
use serde::{Deserialize, Serialize};

/// The share of a morph's price a cancel returns when the row does not say (5.0.14 morph
/// `RefundFraction` −0.75, `core` AbilData:505–527; plan D-1, S1).
pub const DEFAULT_MORPH_REFUND_PERCENT: u8 = 75;

/// One morph the source archetype can make into another archetype (5.0.14 `CAbilMorph`; plan
/// `2026-12-02-morphs-larva-warpin-power` D-1).
///
/// A unit morph (`queue: false`) is a state of the source unit: it pays the increment and takes
/// the supply increment at once, becomes [`Self::via`] (if any) for [`Self::ticks`], then the
/// target, keeping its entity identity throughout. A structure morph (`queue: true`) is a job of
/// the structure's production queue, admitted only at its back. Times are simulation ticks (25
/// per Faster second); costs come from the rows (D-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored facts about one morph (queue, movement, heal, cancel, \
              reversal and selection), each read by a different rule"
)]
pub struct MorphSpec {
    /// The target archetype's slug.
    pub into: String,
    /// The slug of the archetype the source becomes while it morphs (a cocoon or an egg);
    /// `None` keeps the source's own archetype until the morph finishes. Unit morphs only.
    #[serde(default)]
    pub via: Option<String>,
    /// The morph's duration in exact ticks (Normal seconds × 25 ÷ 1.4, not rounded); positive.
    /// The morph finishes on the update whose countdown reaches zero or below, so it takes
    /// [`Self::whole_ticks`] updates.
    pub ticks: SimScalar,
    /// The percentage of the paid increment a cancel returns, rounded down; at most 100. Omitted,
    /// [`DEFAULT_MORPH_REFUND_PERCENT`].
    #[serde(default = "default_refund_percent")]
    pub refund_percent: u8,
    /// Structure slugs of which the owner must have a completed one each, for the morph to be
    /// admitted (5.0.14 `HaveBarracks`-style requirements); empty means none.
    #[serde(default)]
    pub requires_structures: Vec<String>,
    /// Whether the source may walk while it morphs (5.0.14: the Brood Lord cocoon enables move
    /// and stop); otherwise it stands (`SuppressMovement`). Unit morphs only.
    #[serde(default)]
    pub mobile_while_morphing: bool,
    /// Whether life and shields fill when the morph finishes (5.0.14 `PostMorphHeal`); otherwise
    /// they carry over as a fraction of the maximum.
    #[serde(default)]
    pub heal_on_finish: bool,
    /// Whether the morph is a job of the source structure's production queue (structure morphs);
    /// `false` for a unit morph. It must equal "the source is a structure".
    #[serde(default)]
    pub queue: bool,
    /// Whether cancelling the morph kills the morphing entity after the refund (5.0.14
    /// `LarvaTrain` `KillOnCancel`; plan Amendment 1 D-9: the larva's egg). Unit morphs only.
    #[serde(default)]
    pub cancel_kills: bool,
    /// Whether this morph is the declared reverse of the target's own morph into the source
    /// (5.0.14 `MorphBackToGateway`): the one kind of edge allowed to close a cycle. The target
    /// must then have a morph into the source that is not itself a reverse.
    #[serde(default)]
    pub back_morph: bool,
    /// Upgrade slugs the owner must have researched, each, for the morph to be admitted (5.0.14
    /// `UpgradeToWarpGate`'s button `Requirements UseWarpGate`; plan WP6); empty means none.
    #[serde(default)]
    pub requires_upgrades: Vec<String>,
    /// Whether the morph ends by hatching, and where (5.0.14 `LarvaTrain`, a `CAbilTrain` with
    /// `MorphUnit Egg`, `KillOnFinish` and `Range 4`; plan D-9): `Some(range)` removes the
    /// morphing unit at the finish, without a death, and creates the target as a new unit at
    /// the first free place within `range` world units of it, which takes the rally of the
    /// structure that spawned the larva; `None` keeps the unit and its identity (D-4). Unit
    /// morphs through a cocoon only; the range is positive.
    #[serde(default)]
    pub hatch_range: Option<SimScalar>,
    /// How far from the egg, in world units, a hatching unit may appear when units stand on
    /// every place within [`Self::hatch_range`]: the nearest free place it can be walked to from
    /// the egg without going further away than this. `None` keeps the egg waiting for a place
    /// within the hatch range. Above the hatch range, on a hatching morph only.
    #[serde(default)]
    pub hatch_crowd_range: Option<SimScalar>,
    /// The units one morph makes (5.0.14 `LarvaTrain` `Train2` lists the Zergling twice; plan
    /// `2026-12-05-half-unit-supply` D-5): the increment is `count` times the target's totals
    /// less the source's, and a hatching morph creates `count` units at once. At least 1, and
    /// above 1 only on a hatching morph ([`Self::hatch_range`]), since a morph that keeps its
    /// entity cannot become two. Omitted, 1.
    #[serde(default = "default_count")]
    pub count: u8,
    /// Ticks for which the morphed structure's automatic morphs are held off once this morph
    /// completes (5.0.14 `MorphBackToGateway`'s `Finish` effect
    /// `UpgradeToWarpGateAutoCastDisabler`, `Duration` 2 Normal s; plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-7): the target's
    /// `Entity::autocast_block_ticks` is set to it, and while it runs the morph autocasts are
    /// switched off every tick. `None`, the default, holds nothing. Structure morphs only;
    /// positive.
    #[serde(default)]
    pub disables_autocast_ticks: Option<u16>,
    /// The greatest random extra, in exact ticks, added to a unit morph's countdown when it
    /// starts (5.0.14 `CAbilMorph` `RandomDelayMax`, 0.25 Normal s on the Hellion's morphs,
    /// `swarm` AbilData:583–603, :737–756; plan `2026-12-15-hellbat-archon-battlecruiser` D-1).
    /// A positive maximum draws one value uniformly in `0..=max` from the world's seeded
    /// generator at the start; 0, the default, draws nothing. Unit morphs only; at least 0.
    #[serde(default)]
    pub random_delay_max_ticks: SimScalar,
    /// Whether one morph command morphs every selected unit that can (5.0.14 button `Flags`
    /// `ToSelection`, the Hellion's morphs, `swarm` AbilData:583–603; plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-1 rule 4) instead of the one best unit
    /// (`BestUnit`, the default). Unit morphs only.
    #[serde(default)]
    pub to_selection: bool,
}

/// Serde default of [`MorphSpec::refund_percent`].
const fn default_refund_percent() -> u8 {
    DEFAULT_MORPH_REFUND_PERCENT
}

/// Serde default of [`MorphSpec::count`]: one unit per morph.
const fn default_count() -> u8 {
    1
}

impl MorphSpec {
    /// The updates the morph takes: [`Self::ticks`] rounded up, at least 1. A countdown that
    /// starts at `ticks` and falls by one per update reaches zero or below on exactly this
    /// update, so a whole-tick queue job of this length finishes on the same update.
    #[must_use]
    pub fn whole_ticks(&self) -> u32 {
        // Q32.32: the integer part is the raw value shifted down (an arithmetic shift floors), and
        // any fractional bit rounds it up.
        let raw = self.ticks.raw();
        let whole = (raw >> 32) + i64::from(raw & 0xFFFF_FFFF != 0);
        u32::try_from(whole.max(1)).unwrap_or(u32::MAX)
    }

    /// The share of `paid` a cancel returns: `paid × refund_percent ÷ 100`, rounded down.
    #[must_use]
    pub fn refund_of(&self, paid: u32) -> u32 {
        let scaled = u64::from(paid) * u64::from(self.refund_percent.min(100)) / 100;
        u32::try_from(scaled).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(ticks: SimScalar, refund_percent: u8) -> MorphSpec {
        MorphSpec {
            into: "target".to_owned(),
            via: None,
            ticks,
            refund_percent,
            requires_structures: Vec::new(),
            mobile_while_morphing: false,
            heal_on_finish: false,
            queue: false,
            cancel_kills: false,
            back_morph: false,
            requires_upgrades: Vec::new(),
            hatch_range: None,
            hatch_crowd_range: None,
            disables_autocast_ticks: None,
            count: 1,
            random_delay_max_ticks: SimScalar::ZERO,
            to_selection: false,
        }
    }

    /// Whole ticks round a fractional duration up and keep a whole one; never below 1.
    #[test]
    fn whole_ticks_round_up() {
        assert_eq!(spec(SimScalar::from_i32(357), 75).whole_ticks(), 357);
        assert_eq!(spec(SimScalar::from_num(356.25), 75).whole_ticks(), 357);
        assert_eq!(
            spec(SimScalar::from_raw(1), 75).whole_ticks(),
            1,
            "a tiny positive duration still takes one update"
        );
    }

    /// A refund rounds down and never exceeds the payment.
    #[test]
    fn refunds_round_down() {
        assert_eq!(spec(SimScalar::ONE, 75).refund_of(150), 112);
        assert_eq!(spec(SimScalar::ONE, 75).refund_of(100), 75);
        assert_eq!(spec(SimScalar::ONE, 100).refund_of(25), 25);
        assert_eq!(spec(SimScalar::ONE, 0).refund_of(25), 0);
        assert_eq!(spec(SimScalar::ONE, 200).refund_of(25), 25);
    }

    /// Omitted fields take their documented defaults, and an unknown field is refused.
    #[test]
    fn authored_defaults_and_unknown_fields() -> Result<(), ron::error::SpannedError> {
        let parsed: MorphSpec = ron::from_str("(into: \"target\", ticks: 625.0)")?;
        assert_eq!(parsed, spec(SimScalar::from_i32(625), 75));
        assert!(ron::from_str::<MorphSpec>("(into: \"t\", ticks: 1.0, refund: 3)").is_err());
        Ok(())
    }

    /// Plan `2026-12-05-half-unit-supply` D-5: `count` defaults to one and round-trips as
    /// authored.
    #[test]
    fn count_defaults_to_one_and_round_trips() -> Result<(), Box<dyn std::error::Error>> {
        let one: MorphSpec = ron::from_str("(into: \"t\", ticks: 1.0)")?;
        assert_eq!(one.count, 1);
        let pair: MorphSpec = ron::from_str("(into: \"t\", ticks: 1.0, count: 2)")?;
        assert_eq!(pair.count, 2);
        let again: MorphSpec = ron::from_str(&ron::to_string(&pair)?)?;
        assert_eq!(again, pair);
        Ok(())
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` D-1: the random extra defaults to none and
    /// the command to the best unit; both read as authored.
    #[test]
    fn random_extra_and_selection_flag_default_and_parse() -> Result<(), Box<dyn std::error::Error>>
    {
        let plain: MorphSpec = ron::from_str("(into: \"t\", ticks: 1.0)")?;
        assert_eq!(plain.random_delay_max_ticks, SimScalar::ZERO);
        assert!(!plain.to_selection);
        let hellion: MorphSpec = ron::from_str(
            "(into: \"t\", ticks: 71.428571428, random_delay_max_ticks: 4.4642857142, \
             to_selection: true)",
        )?;
        assert_eq!(
            hellion.random_delay_max_ticks,
            SimScalar::from_num(4.464_285_714_2)
        );
        assert!(hellion.to_selection);
        assert_eq!(hellion.whole_ticks(), 72);
        Ok(())
    }
}
