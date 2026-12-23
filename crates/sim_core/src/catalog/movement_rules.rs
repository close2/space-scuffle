//! Authored movement rules that belong to no single archetype: `assets/catalog/movement_rules.ron`.
//!
//! The file holds the leash of an automatic chase (5.0.14's `AcquireLeashRadius`, plan
//! `2026-11-18-contour-footprints` Amendment 4, B-142), the follow's resume drift (5.0.14's
//! `FollowRangeSlop`, plan `2026-11-26-follow-order` D-4), the range within which a follower of an
//! enemy it can attack switches to attacking it (5.0.14's `FollowAcquireRange`, the same plan's
//! Amendment 1, B-221) and the `cleanroom` section, the product rules of ground and air movement
//! (plan `2026-12-20-cleanroom-movement` §5.2, [`CleanroomRules`](super::CleanroomRules)). It is
//! parsed into [`MovementRules`], validated, and carried by the
//! [`UnitCatalog`](super::UnitCatalog) the world is built with. Like every catalog it is not
//! hashed; lockstep peers must load equal files.
//!
//! Invariants: a [`MovementRules`] value always has a leash radius of at least one world unit, a
//! whole follow slop and a whole follow-acquire range of at least zero world units, and valid
//! [`CleanroomRules`](super::CleanroomRules).

use super::cleanroom_rules::{CleanroomRules, CleanroomRulesFile};
use crate::error::{SimCoreError, SimResult};
use serde::Deserialize;
use sim_types::SimScalar;

/// 5.0.14's leash of an automatically acquired chase, in world units: `CGame`
/// `AcquireLeashRadius` 21 (core `GameData.xml`:9 at `5444e12f13`). The rules a catalog is built
/// with before `movement_rules.ron` replaces them carry it; the file authors the shipped value.
pub const STARCRAFT_ACQUIRE_LEASH_RADIUS: u16 = 21;

/// 5.0.14's follow slop, in world units: `CAbilMove` `FollowRangeSlop` 1 (core `AbilData.xml`:1371–1377
/// at `5444e12f13`). The rules a catalog is built with before `movement_rules.ron` replaces them
/// carry it; the file authors the shipped value.
pub const STARCRAFT_FOLLOW_RANGE_SLOP: u16 = 1;

/// 5.0.14's follow-acquire range, in world units: `CAbilMove` `FollowAcquireRange` 6 (core
/// `AbilData.xml`:1371–1377 at `5444e12f13`). The rules a catalog is built with before
/// `movement_rules.ron` replaces them carry it; the file authors the shipped value.
pub const STARCRAFT_FOLLOW_ACQUIRE_RANGE: u16 = 6;

/// Movement rules loaded from `movement_rules.ron`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovementRules {
    acquire_leash_radius: u16,
    follow_range_slop: u16,
    follow_acquire_range: u16,
    cleanroom: CleanroomRules,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MovementRulesFile {
    pursuit: PursuitFile,
    cleanroom: CleanroomRulesFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PursuitFile {
    acquire_leash_radius: u32,
    follow_range_slop: u32,
    follow_acquire_range: u32,
}

impl MovementRules {
    /// `StarCraft` II's pursuit values and the clean-room design's own rules
    /// ([`CleanroomRules::PROTOTYPE`]). A [`UnitCatalog`](super::UnitCatalog) built from unit
    /// definitions alone carries these until
    /// [`UnitCatalog::set_movement_rules`](super::UnitCatalog::set_movement_rules) replaces them;
    /// the runtime loader always reads the file and has no fallback.
    pub const STANDARD: Self = Self {
        acquire_leash_radius: STARCRAFT_ACQUIRE_LEASH_RADIUS,
        follow_range_slop: STARCRAFT_FOLLOW_RANGE_SLOP,
        follow_acquire_range: STARCRAFT_FOLLOW_ACQUIRE_RANGE,
        cleanroom: CleanroomRules::PROTOTYPE,
    };

    /// These rules with the leash of an automatic chase set to `radius` world units.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] for a radius of 0 or above `u16::MAX`.
    pub fn with_acquire_leash_radius(self, radius: u32) -> SimResult<Self> {
        let acquire_leash_radius = u16::try_from(radius)
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| SimCoreError::CatalogInvalidValue {
                definition: "pursuit".to_owned(),
                field: "acquire_leash_radius".to_owned(),
                reason: "must be a whole number of world units from 1 to 65535",
            })?;
        Ok(Self {
            acquire_leash_radius,
            ..self
        })
    }

    /// These rules with the follow's resume drift set to `slop` world units (plan
    /// `2026-11-26-follow-order` D-4).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] for a slop above `u16::MAX`.
    pub fn with_follow_range_slop(self, slop: u32) -> SimResult<Self> {
        let follow_range_slop =
            u16::try_from(slop).map_err(|_| SimCoreError::CatalogInvalidValue {
                definition: "pursuit".to_owned(),
                field: "follow_range_slop".to_owned(),
                reason: "must be a whole number of world units from 0 to 65535",
            })?;
        Ok(Self {
            follow_range_slop,
            ..self
        })
    }

    /// These rules with the follow-acquire range set to `range` world units, edge to edge (plan
    /// `2026-11-26-follow-order` Amendment 1, B-221).
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] for a range above `u16::MAX`.
    pub fn with_follow_acquire_range(self, range: u32) -> SimResult<Self> {
        let follow_acquire_range =
            u16::try_from(range).map_err(|_| SimCoreError::CatalogInvalidValue {
                definition: "pursuit".to_owned(),
                field: "follow_acquire_range".to_owned(),
                reason: "must be a whole number of world units from 0 to 65535",
            })?;
        Ok(Self {
            follow_acquire_range,
            ..self
        })
    }

    /// These rules with the clean-room section `cleanroom` (plan `2026-12-20-cleanroom-movement`
    /// §5.2), already validated by [`CleanroomRules::from_file`].
    #[must_use]
    pub const fn with_cleanroom(self, cleanroom: CleanroomRules) -> Self {
        Self { cleanroom, ..self }
    }

    /// Parses and validates the text of `movement_rules.ron`.
    ///
    /// # Errors
    /// [`SimCoreError::RonDeserializationError`] for malformed RON or unknown or missing fields,
    /// and [`SimCoreError::CatalogInvalidValue`] for a value out of range.
    pub fn from_ron_str(ron_data: &str) -> SimResult<Self> {
        let file: MovementRulesFile = ron::from_str(ron_data)
            .map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))?;
        Ok(Self::STANDARD
            .with_acquire_leash_radius(file.pursuit.acquire_leash_radius)?
            .with_follow_range_slop(file.pursuit.follow_range_slop)?
            .with_follow_acquire_range(file.pursuit.follow_acquire_range)?
            .with_cleanroom(CleanroomRules::from_file(file.cleanroom)?))
    }

    /// The clean-room rules (plan `2026-12-20-cleanroom-movement` §5.2).
    #[must_use]
    pub const fn cleanroom(self) -> CleanroomRules {
        self.cleanroom
    }

    /// The leash of an automatically acquired chase, world units: the chase is given up when
    /// the pursuer stands farther than this from where it began (B-142).
    #[must_use]
    pub fn acquire_leash_radius(self) -> SimScalar {
        SimScalar::from_i32(i32::from(self.acquire_leash_radius))
    }

    /// The follow's resume drift, world units: a follower at rest walks again once its target
    /// stands more than this from where it stood when the follower came to rest (5.0.14's
    /// `FollowRangeSlop`; plan `2026-11-26-follow-order` D-4).
    #[must_use]
    pub fn follow_range_slop(self) -> SimScalar {
        SimScalar::from_i32(i32::from(self.follow_range_slop))
    }

    /// The follow-acquire range, world units, edge to edge: a follower of an enemy it can attack
    /// switches its follow to an attack on that enemy once the gap between their edges is at
    /// most this (5.0.14's `FollowAcquireRange`; plan `2026-11-26-follow-order` Amendment 1).
    #[must_use]
    pub fn follow_acquire_range(self) -> SimScalar {
        SimScalar::from_i32(i32::from(self.follow_acquire_range))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_authors_the_standard_rules() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(include_str!(
            "../../../../assets/catalog/movement_rules.ron"
        ))?;
        assert_eq!(rules, MovementRules::STANDARD);
        Ok(())
    }

    /// The shipped clean-room section's values, as RON.
    const CLEANROOM: &str = "(moving_overlap_permille: 120, anchored_slide_mobility_permille: \
        300, anchored_slide_milli_per_tick: 40, look_ahead_milli: 3000, retarget_period_ticks: \
        8, retarget_margin_milli: 2000, air_idle_spread_milli_per_tick: 100, \
        give_way_side_permille: 1000, give_way_chain: 3, give_way_ticks: 25, \
        give_way_rest_ticks: 50, give_way_ahead_ticks: 8, \
        give_way_quiet_ticks: 25, crossing_least_degrees: 26, crossing_ahead_milli: 750, \
        crossing_least_ticks: 6, crossing_lean_permille: 1000, \
        hull_turn_way_permille: 1000, hull_slack_degrees: 8, \
        waiting_turn_permille: 150)";

    /// A `movement_rules.ron` text with the given leash, follow slop and follow-acquire range.
    fn text(leash: u32, slop: &str, acquire: &str) -> String {
        format!(
            "(pursuit: (acquire_leash_radius: {leash}, follow_range_slop: {slop}, \
             follow_acquire_range: {acquire}), cleanroom: {CLEANROOM})"
        )
    }

    /// Plan `2026-11-26-follow-order` Amendment 1 (B-221): the follow-acquire range is a whole
    /// number of world units from 0 to 65535, read from the file, and required; any other value
    /// is refused.
    #[test]
    fn the_follow_acquire_range_is_read_and_must_be_whole_and_in_range() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(&text(21, "1", "3"))?;
        assert_eq!(rules.follow_acquire_range(), SimScalar::from_i32(3));
        let touching = MovementRules::from_ron_str(&text(21, "1", "0"))?;
        assert_eq!(touching.follow_acquire_range(), SimScalar::ZERO);
        assert_eq!(
            MovementRules::STANDARD.follow_acquire_range(),
            SimScalar::from_i32(i32::from(STARCRAFT_FOLLOW_ACQUIRE_RANGE))
        );
        assert!(matches!(
            MovementRules::from_ron_str(&text(21, "1", "65536")),
            Err(SimCoreError::CatalogInvalidValue { .. })
        ));
        for refused in ["-1", "1.5"] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(&text(21, "1", refused)),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{refused}"
            );
        }
        let missing = text(21, "1", "6").replace(", follow_acquire_range: 6", "");
        assert!(matches!(
            MovementRules::from_ron_str(&missing),
            Err(SimCoreError::RonDeserializationError(_))
        ));
        Ok(())
    }

    /// Plan `2026-11-26-follow-order` D-4: the follow slop is a whole number of world units from
    /// 0 to 65535, read from the file; any other value is refused.
    #[test]
    fn the_follow_slop_is_read_and_must_be_whole_and_in_range() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(&text(21, "1", "6"))?;
        assert_eq!(rules.follow_range_slop(), SimScalar::ONE);
        let none = MovementRules::from_ron_str(&text(21, "0", "6"))?;
        assert_eq!(none.follow_range_slop(), SimScalar::ZERO);
        assert_eq!(
            MovementRules::STANDARD.follow_range_slop(),
            SimScalar::from_i32(i32::from(STARCRAFT_FOLLOW_RANGE_SLOP))
        );
        assert!(matches!(
            MovementRules::from_ron_str(&text(21, "65536", "6")),
            Err(SimCoreError::CatalogInvalidValue { .. })
        ));
        for refused in ["-1", "1.5"] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(&text(21, refused, "6")),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{refused}"
            );
        }
        Ok(())
    }

    #[test]
    fn the_leash_is_read_and_must_be_positive() -> SimResult<()> {
        let rules = MovementRules::from_ron_str(&text(12, "1", "6"))?;
        assert_eq!(rules.acquire_leash_radius(), SimScalar::from_i32(12));
        assert!(matches!(
            MovementRules::from_ron_str(&text(0, "1", "6")),
            Err(SimCoreError::CatalogInvalidValue { .. })
        ));
        Ok(())
    }

    #[test]
    fn malformed_text_and_unknown_or_missing_fields_are_rejected() {
        let whole = text(21, "1", "6");
        for text in [
            "(".to_owned(),
            "()".to_owned(),
            "(pursuit: ())".to_owned(),
            format!("(cleanroom: {CLEANROOM})"),
            whole.replace(&format!(", cleanroom: {CLEANROOM}"), ""),
            whole.replace("pursuit: (", "pursuit: (extra: 1, "),
            whole.replace("(pursuit:", "(contact: (pipeline: Horizon), pursuit:"),
        ] {
            assert!(
                matches!(
                    MovementRules::from_ron_str(&text),
                    Err(SimCoreError::RonDeserializationError(_))
                ),
                "{text}"
            );
        }
    }
}
