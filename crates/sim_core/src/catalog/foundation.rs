//! How a structure's foundation behaves while it is built (plan `2026-12-09-nydus-network` D-8).
//!
//! # Responsibility
//! 5.0.14 states four facts of a structure under construction on its buildable ability and
//! behaviours rather than on the unit: the fraction of its vitals it starts with
//! (`VitalStartFactor`), whether it may be cancelled (`Cancelable`), armour it holds only while
//! it is built (a buff removed by `IsConstructing`, the Nydus Worm's `NydusWormArmor`) and an
//! alert raised when it completes (`NydusDetect`'s final effect). This module names them as plain
//! data on the archetype ([`FoundationSpec`]), converts the authored values and validates them.
//!
//! # How it fits
//! A structure row of `structures.ron` authors `build_vital_start`, `cancelable`,
//! `constructing_armor_bonus` and `completion_alert`, each optional with the value every
//! structure had before the fields existed, and `armor_disabled_while_constructing`, required
//! (plan `2026-12-12-sc2-mechanic-gaps` D-8); a unit row authors none and takes the defaults.
//! Construction (`production::construction`), command admission, the armour reader and the
//! player view read them (plan WP3); the client hides Cancel on a structure that cannot be
//! cancelled (WP4). Catalog data, never hashed.
//!
//! # Invariants
//! - [`VitalStartFactor`] is a whole number of thousandths in (0, 1], so applying it is exact
//!   integer arithmetic on the fixed-point raw value and the default 0.1 reproduces the former
//!   tenth bit for bit (plan §8, stop rule S-N10; evidence §1.4).
//! - `constructing_armor_bonus` is finite and not negative.

use crate::error::{SimCoreError, SimResult};
use serde::{Deserialize, Serialize};
use sim_types::SimScalar;

/// The fraction of its maximum life and shields a foundation starts with (5.0.14
/// `VitalStartFactor` Life and Shields, equal in every definition; evidence
/// `2026-12-09-nydus-network` §1.3), held exactly as a whole number of thousandths in
/// `1..=1000`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VitalStartFactor(u16);

impl VitalStartFactor {
    /// 5.0.14's default for every buildable ability, 0.1 (`core` AbilData:333–340,
    /// `CAbilBuildable`; evidence §1.1 R-1).
    pub const DEFAULT: Self = Self(100);
    /// Full vitals at the start (the Nydus Worm's `BuildinProgressNydusCanal`, `liberty`
    /// AbilData:764–769).
    pub const FULL: Self = Self(1000);

    /// The factor of an authored fraction, or `None` when it is not a whole number of
    /// thousandths in (0, 1] (or not finite).
    #[must_use]
    pub fn from_fraction(fraction: f64) -> Option<Self> {
        if !fraction.is_finite() {
            return None;
        }
        let thousandths = fraction * 1000.0;
        let whole = thousandths.round();
        if (thousandths - whole).abs() > 1e-6 || !(1.0..=1000.0).contains(&whole) {
            return None;
        }
        // Exact: `whole` is an integer in 1..=1000.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "whole is an integer in 1..=1000, checked above"
        )]
        Some(Self(whole as u16))
    }

    /// The factor in thousandths, `1..=1000`.
    #[must_use]
    pub const fn per_mille(self) -> u16 {
        self.0
    }

    /// `max` scaled by this factor: `max × n ÷ 1000` in fixed point, truncating as the
    /// simulation's division does. For the default (`n` = 100) it equals `max ÷ 10` bit for bit
    /// for every `max ≥ 0` whose product stays in range (`⌊100 r / 1000⌋ = ⌊r / 10⌋` for the raw
    /// value `r`); for [`Self::FULL`] it is `max`.
    #[must_use]
    pub fn of(self, max: SimScalar) -> SimScalar {
        max * i32::from(self.0) / 1000
    }
}

impl Default for VitalStartFactor {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What a structure's foundation does while it is built (plan `2026-12-09-nydus-network` D-8).
/// Every field's default is what every structure did before the fields existed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundationSpec {
    /// The fraction of its maximum life and shields a foundation starts with (5.0.14
    /// `VitalStartFactor` Life and Shields, equal in every definition).
    pub build_vital_start: VitalStartFactor,
    /// Whether its owner may cancel the foundation (`Cancelable` of the buildable ability).
    pub cancelable: bool,
    /// Life armour added while the structure is incomplete (a buff removed by
    /// `IsConstructing`), not negative.
    pub constructing_armor_bonus: SimScalar,
    /// Whether the structure's completion raises an alert for its owner's enemies (`NydusDetect`'s
    /// final effect; plan Amendment 1).
    pub completion_alert: bool,
    /// Whether its life armour, armour upgrades included, is 0 while it is under construction
    /// (5.0.14 `FlagArray ArmorDisabledWhileConstructing`, set on every structure but the Nydus
    /// Worm; plan `2026-12-12-sc2-mechanic-gaps` D-8, R1–R3, Q0216 U-43: shield armour is
    /// unchanged). Every structure row states it.
    pub armor_disabled_while_constructing: bool,
}

impl Default for FoundationSpec {
    fn default() -> Self {
        Self {
            build_vital_start: VitalStartFactor::DEFAULT,
            cancelable: true,
            constructing_armor_bonus: SimScalar::ZERO,
            completion_alert: false,
            armor_disabled_while_constructing: false,
        }
    }
}

/// The authored foundation fields of a structure row (`build_vital_start`, `cancelable`,
/// `constructing_armor_bonus`, `completion_alert`), as read; see [`FoundationSpec`].
#[derive(Debug, Clone, Copy)]
pub(super) struct FoundationDef {
    /// The fraction of its vitals a foundation starts with.
    pub(super) build_vital_start: f64,
    /// Whether the foundation may be cancelled.
    pub(super) cancelable: bool,
    /// Life armour added while incomplete.
    pub(super) constructing_armor_bonus: f64,
    /// Whether completion alerts the owner's enemies.
    pub(super) completion_alert: bool,
    /// Whether life armour is 0 while incomplete.
    pub(super) armor_disabled_while_constructing: bool,
}

impl Default for FoundationDef {
    /// The values a row that authors none of the fields reads (`structures.ron` defaults).
    fn default() -> Self {
        Self {
            build_vital_start: default_vital_start(),
            cancelable: default_cancelable(),
            constructing_armor_bonus: 0.0,
            completion_alert: false,
            armor_disabled_while_constructing: false,
        }
    }
}

/// The authored default of `build_vital_start`: 5.0.14's `CAbilBuildable` 0.1.
pub(super) fn default_vital_start() -> f64 {
    0.1
}

/// The authored default of `cancelable`: every 5.0.14 buildable ability but the Worm's.
pub(super) const fn default_cancelable() -> bool {
    true
}

impl FoundationDef {
    /// The spec of row `definition`.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `build_vital_start` when it is not a whole
    /// number of thousandths in (0, 1], and at `constructing_armor_bonus` when it is negative or
    /// not finite.
    pub(super) fn resolve(self, definition: &str) -> SimResult<FoundationSpec> {
        let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
            definition: definition.to_owned(),
            field: field.to_owned(),
            reason,
        };
        let build_vital_start = VitalStartFactor::from_fraction(self.build_vital_start)
            .ok_or_else(|| {
                invalid(
                    "build_vital_start",
                    "must be a whole number of thousandths in (0, 1]",
                )
            })?;
        if !self.constructing_armor_bonus.is_finite() || self.constructing_armor_bonus < 0.0 {
            return Err(invalid(
                "constructing_armor_bonus",
                "must be finite and not negative",
            ));
        }
        Ok(FoundationSpec {
            build_vital_start,
            cancelable: self.cancelable,
            constructing_armor_bonus: SimScalar::from_num(self.constructing_armor_bonus),
            completion_alert: self.completion_alert,
            armor_disabled_while_constructing: self.armor_disabled_while_constructing,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plan P-18: a factor outside (0, 1] or between thousandths is refused; 0.1, 1 and 0.001
    /// are exact.
    #[test]
    fn the_vital_start_is_a_whole_number_of_thousandths_in_zero_to_one() {
        assert_eq!(
            VitalStartFactor::from_fraction(0.1),
            Some(VitalStartFactor::DEFAULT)
        );
        assert_eq!(
            VitalStartFactor::from_fraction(1.0),
            Some(VitalStartFactor::FULL)
        );
        assert_eq!(
            VitalStartFactor::from_fraction(0.001).map(VitalStartFactor::per_mille),
            Some(1)
        );
        for refused in [
            0.0,
            -0.1,
            1.001,
            2.0,
            0.0005,
            0.1234,
            f64::NAN,
            f64::INFINITY,
        ] {
            assert_eq!(VitalStartFactor::from_fraction(refused), None, "{refused}");
        }
    }

    /// Stop rule S-N10 (evidence §1.4): the default factor reproduces the former `max ÷ 10`
    /// bit for bit, on whole, fractional and odd raw values; the full factor is the identity.
    #[test]
    fn the_default_factor_is_the_former_tenth_bit_for_bit() {
        let tenth = |max: SimScalar| max / SimScalar::from_i32(10);
        let samples = [
            SimScalar::ZERO,
            SimScalar::from_num(1),
            SimScalar::from_num(35),
            SimScalar::from_num(1500),
            SimScalar::from_num(2_000_000),
            SimScalar::from_num(0.01531),
            SimScalar::from_num(123.456),
            SimScalar::from_raw(1),
            SimScalar::from_raw(9),
            SimScalar::from_raw(0x7_FFFF_FFFF),
        ];
        for max in samples {
            assert_eq!(
                VitalStartFactor::DEFAULT.of(max).raw(),
                tenth(max).raw(),
                "{max}"
            );
            assert_eq!(VitalStartFactor::FULL.of(max), max, "{max}");
        }
    }

    /// Plan P-18: a negative or non-finite armour bonus is refused; omitted fields take the
    /// defaults every structure had.
    #[test]
    fn the_authored_fields_resolve_and_refuse() -> SimResult<()> {
        assert_eq!(
            FoundationDef::default().resolve("row")?,
            FoundationSpec::default()
        );
        let worm = FoundationDef {
            build_vital_start: 1.0,
            cancelable: false,
            constructing_armor_bonus: 2.0,
            completion_alert: true,
            armor_disabled_while_constructing: false,
        };
        let spec = worm.resolve("row")?;
        assert_eq!(spec.build_vital_start, VitalStartFactor::FULL);
        assert_eq!(spec.constructing_armor_bonus, SimScalar::from_num(2));
        assert!(!spec.cancelable && spec.completion_alert);
        for (def, field) in [
            (
                FoundationDef {
                    build_vital_start: 0.0,
                    ..FoundationDef::default()
                },
                "build_vital_start",
            ),
            (
                FoundationDef {
                    constructing_armor_bonus: -1.0,
                    ..FoundationDef::default()
                },
                "constructing_armor_bonus",
            ),
            (
                FoundationDef {
                    constructing_armor_bonus: f64::NAN,
                    ..FoundationDef::default()
                },
                "constructing_armor_bonus",
            ),
        ] {
            assert!(
                matches!(
                    def.resolve("row"),
                    Err(SimCoreError::CatalogInvalidValue { field: ref f, .. }) if f == field
                ),
                "{field}"
            );
        }
        Ok(())
    }
}
