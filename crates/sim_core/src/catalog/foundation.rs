//! How a structure's foundation behaves while it is built (plan `2026-12-09-nydus-network` D-8).
//!
//! # Responsibility
//! 5.0.14 states the fraction of its vitals a structure under construction starts with on its
//! buildable ability rather than on the unit (`VitalStartFactor`). This module names it as plain
//! data on the archetype ([`FoundationSpec`]), converts the authored value and validates it.
//!
//! # How it fits
//! A structure row of `structures.ron` authors `build_vital_start`, optional with the value every
//! structure had before the field existed; a unit row authors none and takes the default.
//! Construction (`production::construction`) reads it for the life and the shields a foundation
//! starts with (plan `2026-12-10-faction-construction` D-8, B-350). The field is the one the
//! Nydus plan's WP1 defines (its D-8 adds the cancel, armour and alert fields beside it on the
//! same spec). Catalog data, never hashed.
//!
//! # Invariants
//! - [`VitalStartFactor`] is a whole number of thousandths in (0, 1], so applying it is exact
//!   integer arithmetic on the fixed-point raw value and the default 0.1 reproduces the former
//!   tenth bit for bit (plan §8, stop rule S-N10; evidence §1.4).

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
}

impl Default for FoundationSpec {
    fn default() -> Self {
        Self {
            build_vital_start: VitalStartFactor::DEFAULT,
        }
    }
}

/// The authored foundation fields of a structure row (`build_vital_start`), as read; see
/// [`FoundationSpec`].
#[derive(Debug, Clone, Copy)]
pub(super) struct FoundationDef {
    /// The fraction of its vitals a foundation starts with.
    pub(super) build_vital_start: f64,
}

impl Default for FoundationDef {
    /// The values a row that authors none of the fields reads (`structures.ron` defaults).
    fn default() -> Self {
        Self {
            build_vital_start: default_vital_start(),
        }
    }
}

/// The authored default of `build_vital_start`: 5.0.14's `CAbilBuildable` 0.1.
pub(super) fn default_vital_start() -> f64 {
    0.1
}

impl FoundationDef {
    /// The spec of row `definition`.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] at `build_vital_start` when it is not a whole
    /// number of thousandths in (0, 1].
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
        Ok(FoundationSpec { build_vital_start })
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

    /// Plan P-18: an omitted field takes the default every structure had, and a factor out of
    /// range is refused at its field.
    #[test]
    fn the_authored_field_resolves_and_refuses() -> SimResult<()> {
        assert_eq!(
            FoundationDef::default().resolve("row")?,
            FoundationSpec::default()
        );
        let full = FoundationDef {
            build_vital_start: 1.0,
        };
        assert_eq!(
            full.resolve("row")?.build_vital_start,
            VitalStartFactor::FULL
        );
        let zero = FoundationDef {
            build_vital_start: 0.0,
        };
        assert!(
            matches!(
                zero.resolve("row"),
                Err(SimCoreError::CatalogInvalidValue { ref field, .. }) if field == "build_vital_start"
            ),
            "build_vital_start"
        );
        Ok(())
    }
}
