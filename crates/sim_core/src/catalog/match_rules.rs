//! Authored match rules: `assets/catalog/match_rules.ron`.
//!
//! # Responsibility
//! Holds the times after which the simulation settles a match that can no longer be decided
//! ([`StalemateRule`]) and shows the structures of a player without a town hall
//! ([`MatchRules::reveal_ticks`]). What counts as progress, and what happens when a time runs out, is
//! [`crate::match_state`]'s.
//!
//! # How it fits
//! [`RuntimeCatalogs::load_from_directory`](super::RuntimeCatalogs::load_from_directory) reads the
//! file after `creep_rules.ron` and stores the result in the [`UnitCatalog`](super::UnitCatalog)
//! ([`UnitCatalog::match_rules`](super::UnitCatalog::match_rules)). A catalog built from unit and
//! structure text alone carries [`MatchRules::NONE`], under which only losing every structure
//! ends a match. Like every catalog it is not hashed; lockstep peers must load equal files.
//!
//! # Invariants
//! - Every time of a loaded file is at least one tick, and the warning is no longer than the wait
//!   it belongs to.

use crate::error::{SimCoreError, SimResult};
use serde::Deserialize;
use std::num::NonZeroU32;

/// When a match without progress is a draw (5.0.14 `StalemateTestTime` and `StalemateWarningTime`).
/// Times are simulation ticks (25 per second).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StalemateRule {
    /// Ticks without progress of any player after which the match is a draw; at least 1.
    pub draw_ticks: u32,
    /// The last ticks of the wait, during which the countdown is published; 1 to `draw_ticks`.
    pub warning_ticks: u32,
}

/// The rules of `match_rules.ron`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchRules {
    /// The stalemate rule; `None` when a match without progress goes on for ever.
    pub stalemate: Option<StalemateRule>,
    /// Ticks after the loss of a player's last town hall until their structures are revealed; at
    /// least 1 (5.0.14 `PenaltyRevealTime`). `None` when they never are.
    pub reveal_ticks: Option<NonZeroU32>,
}

/// The file as authored: every rule is required, so a missing one is an error and not a match
/// that never ends.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MatchRulesFile {
    stalemate: StalemateRule,
    reveal_ticks: u32,
}

/// A refusal of the field `field` of the file.
fn invalid(field: &str, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: "match_rules".to_owned(),
        field: field.to_owned(),
        reason,
    }
}

impl MatchRules {
    /// No rule: a match ends only when players lose every structure, and nobody is revealed.
    pub const NONE: Self = Self {
        stalemate: None,
        reveal_ticks: None,
    };

    /// Parses and checks the text of a `match_rules.ron`.
    ///
    /// # Errors
    /// [`SimCoreError`] for malformed RON, a missing or unknown field, or a time that breaks an
    /// invariant of the module.
    pub fn from_ron_str(text: &str) -> SimResult<Self> {
        let file: MatchRulesFile = ron::from_str(text)
            .map_err(|error| SimCoreError::RonDeserializationError(error.to_string()))?;
        let stalemate = file.stalemate;
        if stalemate.draw_ticks == 0 {
            return Err(invalid("stalemate.draw_ticks", "must be at least one tick"));
        }
        if stalemate.warning_ticks == 0 || stalemate.warning_ticks > stalemate.draw_ticks {
            return Err(invalid(
                "stalemate.warning_ticks",
                "must be at least one tick and at most draw_ticks",
            ));
        }
        let reveal_ticks = NonZeroU32::new(file.reveal_ticks)
            .ok_or_else(|| invalid("reveal_ticks", "must be at least one tick"))?;
        Ok(Self {
            stalemate: Some(stalemate),
            reveal_ticks: Some(reveal_ticks),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{MatchRules, NonZeroU32, StalemateRule};

    #[test]
    fn a_file_is_read_and_its_times_are_checked() {
        let read = |draw: u32, warning: u32, reveal: u32| {
            MatchRules::from_ron_str(&format!(
                "(stalemate: (draw_ticks: {draw}, warning_ticks: {warning}), reveal_ticks: {reveal})"
            ))
        };
        assert_eq!(
            read(10, 10, 5).ok(),
            Some(MatchRules {
                stalemate: Some(StalemateRule {
                    draw_ticks: 10,
                    warning_ticks: 10
                }),
                reveal_ticks: NonZeroU32::new(5),
            })
        );
        for (draw, warning, reveal) in [(0, 0, 5), (10, 0, 5), (10, 11, 5), (10, 10, 0)] {
            assert!(
                read(draw, warning, reveal).is_err(),
                "{draw}, {warning}, {reveal}"
            );
        }
        assert!(
            MatchRules::from_ron_str("()").is_err(),
            "no rule is optional"
        );
    }
}
