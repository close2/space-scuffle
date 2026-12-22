//! Authored match rules: `assets/catalog/match_rules.ron`.
//!
//! # Responsibility
//! Holds the times after which the simulation settles a match that can no longer be decided
//! ([`StalemateRule`]). What counts as progress, and what happens when a time runs out, is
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

/// When a match without progress is a draw. Times are simulation ticks (25 per second).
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
}

/// The file as authored: every rule is required, so a missing one is an error and not a match
/// that never ends.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MatchRulesFile {
    stalemate: StalemateRule,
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
    /// No rule: a match ends only when players lose every structure.
    pub const NONE: Self = Self { stalemate: None };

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
        Ok(Self {
            stalemate: Some(stalemate),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{MatchRules, StalemateRule};

    #[test]
    fn a_file_is_read_and_its_times_are_checked() {
        let read = |draw: u32, warning: u32| {
            MatchRules::from_ron_str(&format!(
                "(stalemate: (draw_ticks: {draw}, warning_ticks: {warning}))"
            ))
        };
        assert_eq!(
            read(10, 10).ok(),
            Some(MatchRules {
                stalemate: Some(StalemateRule {
                    draw_ticks: 10,
                    warning_ticks: 10
                }),
            })
        );
        for (draw, warning) in [(0, 0), (10, 0), (10, 11)] {
            assert!(read(draw, warning).is_err(), "{draw}, {warning}");
        }
        assert!(
            MatchRules::from_ron_str("()").is_err(),
            "no rule is optional"
        );
    }
}
