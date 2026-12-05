//! Supply amounts as an exact count of half units (`Supply`).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 counts supply (`Food`) in whole units except for the Zergling and the
//! Baneling, which cost half a unit each. This module owns the one type every supply amount of
//! the simulation uses: unit and structure rows, a player's used, provided and capped supply, a
//! job's reservation, a morph's increment, an admission error, the player view and the render
//! snapshot (plan `2026-12-05-half-unit-supply` D-1 to D-4).
//!
//! # How it fits
//! `Supply` stores the number of **half** supply units in a `u32`, so every amount 5.0.14 uses
//! is exact and the ledger stays integer arithmetic, identical on every target. The simulation's
//! checksum encodes [`Supply::halves`]. Floats appear only to read authored decimals such as
//! `0.5` from RON (plan D-2) and to write a half value back out; they never enter state.
//!
//! # Invariants
//! - Ledger arithmetic is checked: `Supply` implements no `Add` or `Sub`, only
//!   [`Supply::checked_add`], [`Supply::checked_sub`], [`Supply::checked_mul`] and the explicit
//!   [`Supply::saturating_sub`].
//! - Human-readable input accepts an integer (whole units) or a finite, nonnegative decimal that
//!   is a whole multiple of one half and fits; anything else is refused with the rule. Human-
//!   readable output writes a whole value as an integer and a half value as a decimal, so whole
//!   rows and serialized strings are unchanged by the type. Binary formats carry the half count.
//! - [`fmt::Display`] writes `12` or `12.5` without allocating.

use serde::{Deserialize, Serialize};
use std::fmt;

/// An exact supply amount, counted in half supply units.
///
/// `Supply::whole(1)` is one supply (a worker), `Supply::HALF` half a supply (a Zergling
/// analogue). The field is private: build values with [`Supply::whole`] or
/// [`Supply::from_halves`] and read them with [`Supply::halves`] or [`Supply::ceil_whole`].
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Supply(u32);

impl Supply {
    /// No supply.
    pub const ZERO: Self = Self(0);

    /// Half a supply unit.
    pub const HALF: Self = Self(1);

    /// One whole supply unit.
    pub const ONE: Self = Self(2);

    /// The largest representable amount, `u32::MAX` halves.
    pub const MAX: Self = Self(u32::MAX);

    /// `units` whole supply units.
    ///
    /// Saturates at [`Supply::MAX`] (more than two billion units, far above any cap); use
    /// [`Supply::checked_whole`] when `units` is untrusted.
    #[must_use]
    pub const fn whole(units: u32) -> Self {
        Self(units.saturating_mul(2))
    }

    /// `units` whole supply units, or `None` when the half count does not fit a `u32`.
    #[must_use]
    pub const fn checked_whole(units: u32) -> Option<Self> {
        match units.checked_mul(2) {
            Some(halves) => Some(Self(halves)),
            None => None,
        }
    }

    /// The amount of `halves` half supply units.
    #[must_use]
    pub const fn from_halves(halves: u32) -> Self {
        Self(halves)
    }

    /// The number of half supply units in this amount.
    #[must_use]
    pub const fn halves(self) -> u32 {
        self.0
    }

    /// Whether this amount is zero.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Whether this amount is a whole number of supply units.
    #[must_use]
    pub const fn is_whole(self) -> bool {
        self.0.is_multiple_of(2)
    }

    /// The amount in whole units, rounded up: 0 → 0, 0.5 → 1, 1 → 1, 1.5 → 2.
    ///
    /// For counts that supply once stood in for, such as transport slots (plan D-8); never for
    /// ledger arithmetic.
    #[must_use]
    pub const fn ceil_whole(self) -> u32 {
        self.0 / 2 + self.0 % 2
    }

    /// `self + other`, or `None` on overflow.
    #[must_use]
    pub const fn checked_add(self, other: Self) -> Option<Self> {
        match self.0.checked_add(other.0) {
            Some(halves) => Some(Self(halves)),
            None => None,
        }
    }

    /// `self - other`, or `None` when `other` is larger.
    #[must_use]
    pub const fn checked_sub(self, other: Self) -> Option<Self> {
        match self.0.checked_sub(other.0) {
            Some(halves) => Some(Self(halves)),
            None => None,
        }
    }

    /// `self × factor` (a count of units), or `None` on overflow.
    #[must_use]
    pub const fn checked_mul(self, factor: u32) -> Option<Self> {
        match self.0.checked_mul(factor) {
            Some(halves) => Some(Self(halves)),
            None => None,
        }
    }

    /// `self - other`, or zero when `other` is larger.
    #[must_use]
    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

impl fmt::Display for Supply {
    /// Writes the amount exactly: `0`, `0.5`, `12`, `12.5`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0 / 2)?;
        if self.0 % 2 == 1 {
            formatter.write_str(".5")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Supply {
    /// Writes `Supply(12.5)`, the amount in supply units rather than the half count.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Supply({self})")
    }
}

impl Serialize for Supply {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        if !serializer.is_human_readable() {
            serializer.serialize_u32(self.0)
        } else if self.is_whole() {
            serializer.serialize_u32(self.0 / 2)
        } else {
            // Exact: every `u32` half count divided by two is representable in an `f64`.
            serializer.serialize_f64(f64::from(self.0) / 2.0)
        }
    }
}

/// Why an authored supply amount was refused (plan `2026-12-05-half-unit-supply` D-2).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SupplyRefusal {
    /// The value is below zero.
    Negative,
    /// The value is not a whole multiple of one half (such as `0.25` or `0.3`), or not finite.
    NotHalfMultiple,
    /// The half count does not fit a `u32`.
    TooLarge,
    /// The value is not a number (a string, a list, a structure).
    NotANumber,
}

impl SupplyRefusal {
    /// The refusal as a static sentence, for errors that carry a `&'static str` reason.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Negative => {
                "a supply amount is a nonnegative whole or half number of units (such as 1, 0.5 \
                 or 2.5); this one is negative"
            }
            Self::NotHalfMultiple => {
                "a supply amount is a nonnegative whole or half number of units (such as 1, 0.5 \
                 or 2.5); this one is not a multiple of 0.5"
            }
            Self::TooLarge => {
                "a supply amount is a nonnegative whole or half number of units (such as 1, 0.5 \
                 or 2.5); this one is too large"
            }
            Self::NotANumber => {
                "a supply amount is a nonnegative whole or half number of units (such as 1, 0.5 \
                 or 2.5); this one is not a number"
            }
        }
    }
}

impl fmt::Display for SupplyRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.reason())
    }
}

impl std::error::Error for SupplyRefusal {}

/// `units` whole units, or the refusal.
fn whole_from_u64(units: u64) -> Result<Supply, SupplyRefusal> {
    u32::try_from(units)
        .ok()
        .and_then(Supply::checked_whole)
        .ok_or(SupplyRefusal::TooLarge)
}

/// An authored decimal, exact when it is a whole multiple of one half.
fn from_decimal(value: f64) -> Result<Supply, SupplyRefusal> {
    if value.is_nan() || value.is_infinite() {
        return Err(SupplyRefusal::NotHalfMultiple);
    }
    if value < 0.0 {
        return Err(SupplyRefusal::Negative);
    }
    let halves = value * 2.0;
    if halves.fract() != 0.0 {
        return Err(SupplyRefusal::NotHalfMultiple);
    }
    if halves > f64::from(u32::MAX) {
        return Err(SupplyRefusal::TooLarge);
    }
    // Exact: `halves` is a whole number within `0..=u32::MAX`, checked above.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let halves = halves as u32;
    Ok(Supply(halves))
}

/// A supply amount as authored in a catalog row: the amount, or why it was refused.
///
/// Deserializing never fails on a refused value, so the catalog loader can report the refusal
/// with the row and field that hold it (plan D-2) instead of a bare position in the file.
/// Read it with [`AuthoredSupply::resolve`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AuthoredSupply(Result<Supply, SupplyRefusal>);

impl AuthoredSupply {
    /// The authored amount, or why it is refused.
    ///
    /// # Errors
    /// Returns the [`SupplyRefusal`] the authored value met.
    pub const fn resolve(self) -> Result<Supply, SupplyRefusal> {
        self.0
    }
}

impl From<Supply> for AuthoredSupply {
    fn from(value: Supply) -> Self {
        Self(Ok(value))
    }
}

impl Serialize for AuthoredSupply {
    /// Writes the amount as [`Supply`] does; a refused value writes as the refusal's sentence.
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self.0 {
            Ok(value) => value.serialize(serializer),
            Err(refusal) => serializer.serialize_str(refusal.reason()),
        }
    }
}

/// Reads one human-readable supply amount into the amount or its refusal.
struct AuthoredVisitor;

impl<'de> serde::de::Visitor<'de> for AuthoredVisitor {
    type Value = AuthoredSupply;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a nonnegative whole or half number of supply units")
    }

    fn visit_u64<E>(self, value: u64) -> Result<AuthoredSupply, E> {
        Ok(AuthoredSupply(whole_from_u64(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<AuthoredSupply, E> {
        Ok(AuthoredSupply(
            u64::try_from(value)
                .map_err(|_| SupplyRefusal::Negative)
                .and_then(whole_from_u64),
        ))
    }

    fn visit_f64<E>(self, value: f64) -> Result<AuthoredSupply, E> {
        Ok(AuthoredSupply(from_decimal(value)))
    }

    fn visit_str<E>(self, _value: &str) -> Result<AuthoredSupply, E> {
        Ok(AuthoredSupply(Err(SupplyRefusal::NotANumber)))
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<AuthoredSupply, A::Error>
    where
        A: serde::de::SeqAccess<'de>,
    {
        while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
        Ok(AuthoredSupply(Err(SupplyRefusal::NotANumber)))
    }

    fn visit_map<A>(self, mut map: A) -> Result<AuthoredSupply, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        while map
            .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
            .is_some()
        {}
        Ok(AuthoredSupply(Err(SupplyRefusal::NotANumber)))
    }
}

impl<'de> Deserialize<'de> for AuthoredSupply {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        if deserializer.is_human_readable() {
            deserializer.deserialize_any(AuthoredVisitor)
        } else {
            u32::deserialize(deserializer).map(|halves| Self(Ok(Supply(halves))))
        }
    }
}

impl<'de> Deserialize<'de> for Supply {
    /// Reads an integer as whole units and a decimal exactly (plan D-2); binary formats carry
    /// the half count. A refused value fails with the [`SupplyRefusal`]'s sentence.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        AuthoredSupply::deserialize(deserializer)?
            .resolve()
            .map_err(serde::de::Error::custom)
    }
}
#[cfg(test)]
mod tests {
    use super::Supply;

    fn from_ron(text: &str) -> Result<Supply, ron::error::SpannedError> {
        ron::from_str(text)
    }

    #[test]
    fn ron_integers_are_whole_units_and_decimals_are_exact_halves(
    ) -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(from_ron("1")?.halves(), 2);
        assert_eq!(from_ron("0.5")?.halves(), 1);
        assert_eq!(from_ron("2.0")?.halves(), 4);
        assert_eq!(from_ron("0")?.halves(), 0);
        assert_eq!(from_ron("12.5")?, Supply::from_halves(25));
        Ok(())
    }

    #[test]
    fn ron_refuses_anything_but_a_nonnegative_whole_or_half_amount() {
        for text in [
            "0.25",
            "0.3",
            "-1",
            "-0.5",
            "1e12",
            "inf",
            "NaN",
            "\"1\"",
            "4294967295",
        ] {
            let refusal = from_ron(text).err().map(|error| error.to_string());
            assert!(
                refusal
                    .as_deref()
                    .is_some_and(|message| message.contains("whole or half number of units")),
                "{text} must be refused with the rule, got {refusal:?}"
            );
        }
    }

    #[test]
    fn human_readable_output_writes_whole_values_as_integers_and_halves_as_decimals(
    ) -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(ron::to_string(&Supply::whole(1))?, "1");
        assert_eq!(ron::to_string(&Supply::HALF)?, "0.5");
        assert_eq!(ron::to_string(&Supply::from_halves(25))?, "12.5");
        for halves in [0, 1, 2, 3, 400, u32::MAX - 1, u32::MAX] {
            let value = Supply::from_halves(halves);
            assert_eq!(from_ron(&ron::to_string(&value)?)?, value);
        }
        Ok(())
    }

    #[test]
    fn binary_formats_carry_the_half_count() -> Result<(), Box<dyn std::error::Error>> {
        let value = Supply::from_halves(25);
        let bytes = bincode::serialize(&value)?;
        assert_eq!(bytes, bincode::serialize(&25_u32)?);
        assert_eq!(bincode::deserialize::<Supply>(&bytes)?, value);
        Ok(())
    }

    #[test]
    fn display_is_exact() {
        assert_eq!(Supply::ZERO.to_string(), "0");
        assert_eq!(Supply::HALF.to_string(), "0.5");
        assert_eq!(Supply::from_halves(25).to_string(), "12.5");
        assert_eq!(Supply::whole(200).to_string(), "200");
        assert_eq!(format!("{:?}", Supply::from_halves(3)), "Supply(1.5)");
    }

    #[test]
    fn checked_arithmetic_stops_at_the_u32_edges() {
        let max = Supply::MAX;
        assert_eq!(max.checked_add(Supply::HALF), None);
        assert_eq!(
            Supply::from_halves(u32::MAX - 1).checked_add(Supply::HALF),
            Some(max)
        );
        assert_eq!(Supply::ZERO.checked_sub(Supply::HALF), None);
        assert_eq!(Supply::ONE.checked_sub(Supply::HALF), Some(Supply::HALF));
        assert_eq!(max.checked_mul(2), None);
        assert_eq!(Supply::HALF.checked_mul(2), Some(Supply::ONE));
        assert_eq!(Supply::HALF.saturating_sub(Supply::ONE), Supply::ZERO);
        assert_eq!(Supply::checked_whole(u32::MAX / 2 + 1), None);
        assert_eq!(Supply::whole(u32::MAX), max);
        assert_eq!(Supply::whole(200).halves(), 400);
    }

    #[test]
    fn ceil_whole_rounds_half_units_up() {
        assert_eq!(Supply::ZERO.ceil_whole(), 0);
        assert_eq!(Supply::HALF.ceil_whole(), 1);
        assert_eq!(Supply::ONE.ceil_whole(), 1);
        assert_eq!(Supply::from_halves(3).ceil_whole(), 2);
        assert_eq!(Supply::MAX.ceil_whole(), u32::MAX / 2 + 1);
        assert!(Supply::ZERO.is_zero() && !Supply::HALF.is_zero());
    }
}
