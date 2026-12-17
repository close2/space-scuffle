//! The damaged-look rule: below which life fraction a bubble shows the damaged variant of its
//! clip, and at which it turns back (plan `docs/plans/2026-12-16-damaged-media-state.md`, D-4
//! and D-5).
//!
//! # Responsibility
//! This module owns the authored rule `assets/catalog/damaged_look.ron` and its strict loader:
//! - [`DamagedLook`] is the validated rule, a [`Resource`] read by the live battle's and the Lab
//!   preview's synchronisers, which latch each bubble with
//!   [`damaged_look`](crate::flipbook_clock::damaged_look).
//! - [`DamagedLookPlugin`] loads it once at startup from the resolved assets root. A missing file,
//!   a parse error, another format version, a non-finite value or a value outside
//!   `0 < enter_below < leave_at <= 1` is a typed [`DamagedLookError`] that is logged and ends the
//!   app with an error, the `bubble_optics.ron` pattern; no default is ever substituted
//!   (charter §1.2).
//!
//! # How it fits
//! The rule is presentation data, like the dome's crack and brown-out thresholds: the
//! simulation publishes the life fraction in every `BubbleRenderInstance` and knows nothing of
//! damaged clips. Editing the file needs no rebuild (charter §3.3). One rule holds for every
//! identity, unit or structure (D-6, Q0236 (b)); a per-identity override is out of scope (O-4).
//!
//! # Invariants
//! - A loaded rule satisfies `0 < enter_below < leave_at <= 1` with both values finite, so the
//!   latch has a hysteresis band of positive width and a full-life bubble is never damaged.
//! - An app built without [`DamagedLookPlugin`] (a test or tool harness) has no rule, and its
//!   bubbles never show a damaged clip; the client app always installs the plugin and exits when
//!   the rule cannot be loaded.

use std::path::{Path, PathBuf};

use bevy::app::AppExit;
use bevy::prelude::*;
use serde::Deserialize;

use crate::ResolvedAssetsRoot;

/// The rule's path relative to the assets root.
pub const DAMAGED_LOOK_PATH: &str = "catalog/damaged_look.ron";

/// The only format version this client reads.
pub const DAMAGED_LOOK_FORMAT_VERSION: u32 = 1;

/// A failure to load a valid damaged-look rule from the assets root.
#[derive(Debug, thiserror::Error)]
pub enum DamagedLookError {
    /// The rule file could not be read.
    #[error("cannot read the damaged look {path}: {source}")]
    Read {
        /// Exact attempted runtime path.
        path: PathBuf,
        /// Operating-system failure.
        source: std::io::Error,
    },
    /// The RON document does not match the rule's schema.
    #[error("invalid damaged look syntax: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// The document states a format version this client does not read.
    #[error("damaged look format version {found} is not {DAMAGED_LOOK_FORMAT_VERSION}")]
    Version {
        /// The version the document states.
        found: u32,
    },
    /// A threshold is not a finite number.
    #[error("damaged look {name} is not finite")]
    NotFinite {
        /// The field's schema name.
        name: &'static str,
    },
    /// The thresholds violate `0 < enter_below < leave_at <= 1`.
    #[error(
        "damaged look thresholds must satisfy 0 < enter_below < leave_at <= 1, \
         found enter_below {enter_below} and leave_at {leave_at}"
    )]
    Order {
        /// The authored entry threshold.
        enter_below: f32,
        /// The authored exit threshold.
        leave_at: f32,
    },
}

/// When a bubble shows the damaged variant of its clip (D-4, D-5).
///
/// Both thresholds are life fractions, life over maximum life in `[0, 1]` (on a foundation, its
/// damage only: `BubbleRenderInstance::damage_look_ratio`), never shields.
#[derive(Debug, Clone, Copy, PartialEq, Resource, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamagedLook {
    /// The document's format version, [`DAMAGED_LOOK_FORMAT_VERSION`].
    pub format_version: u32,
    /// Life fraction below which an undamaged bubble turns damaged.
    pub enter_below: f32,
    /// Life fraction at or above which a damaged bubble turns undamaged again (hysteresis).
    pub leave_at: f32,
}

impl DamagedLook {
    /// Loads and validates the rule file at `path`; no fallback is substituted on failure.
    ///
    /// # Errors
    /// [`DamagedLookError::Read`] when the file cannot be read, else as [`Self::parse`].
    pub fn load(path: &Path) -> Result<Self, DamagedLookError> {
        let text = std::fs::read_to_string(path).map_err(|source| DamagedLookError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text)
    }

    /// Loads the rule of the assets root `root` ([`DAMAGED_LOOK_PATH`]).
    ///
    /// # Errors
    /// As [`Self::load`].
    pub fn load_from_root(root: &Path) -> Result<Self, DamagedLookError> {
        Self::load(&root.join(DAMAGED_LOOK_PATH))
    }

    /// Parses and validates a rule document.
    ///
    /// # Errors
    /// [`DamagedLookError::Parse`], [`DamagedLookError::Version`],
    /// [`DamagedLookError::NotFinite`] or [`DamagedLookError::Order`], the first that applies.
    pub fn parse(text: &str) -> Result<Self, DamagedLookError> {
        let rule: Self = ron::from_str(text)?;
        rule.validate()?;
        Ok(rule)
    }

    /// Checks the format version, finiteness and `0 < enter_below < leave_at <= 1`.
    ///
    /// # Errors
    /// The first [`DamagedLookError`] that applies.
    pub fn validate(&self) -> Result<(), DamagedLookError> {
        if self.format_version != DAMAGED_LOOK_FORMAT_VERSION {
            return Err(DamagedLookError::Version {
                found: self.format_version,
            });
        }
        for (name, value) in [
            ("enter_below", self.enter_below),
            ("leave_at", self.leave_at),
        ] {
            if !value.is_finite() {
                return Err(DamagedLookError::NotFinite { name });
            }
        }
        if !(0.0 < self.enter_below && self.enter_below < self.leave_at && self.leave_at <= 1.0) {
            return Err(DamagedLookError::Order {
                enter_below: self.enter_below,
                leave_at: self.leave_at,
            });
        }
        Ok(())
    }
}

/// Loads [`DamagedLook`] at startup from the resolved assets root.
pub struct DamagedLookPlugin;

impl Plugin for DamagedLookPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_damaged_look);
    }
}

/// Inserts the shipped rule, or logs the typed failure and ends the app with an error.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn load_damaged_look(
    mut commands: Commands<'_, '_>,
    root: Res<'_, ResolvedAssetsRoot>,
    mut exit: EventWriter<'_, AppExit>,
) {
    match DamagedLook::load_from_root(root.as_path()) {
        Ok(rule) => commands.insert_resource(rule),
        Err(error) => {
            error!("{error}");
            exit.send(AppExit::error());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rule document with the given thresholds and version.
    fn document(version: u32, enter_below: &str, leave_at: &str) -> String {
        format!("(format_version: {version}, enter_below: {enter_below}, leave_at: {leave_at})")
    }

    #[test]
    fn the_shipped_rule_loads_from_the_runtime_path() -> Result<(), Box<dyn std::error::Error>> {
        let root = ResolvedAssetsRoot::resolve()?;
        let rule = DamagedLook::load_from_root(root.as_path())?;
        assert!(rule.enter_below < rule.leave_at, "{rule:?}");
        assert_eq!(rule.format_version, DAMAGED_LOOK_FORMAT_VERSION);
        Ok(())
    }

    #[test]
    fn a_missing_file_is_a_read_error() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let error = DamagedLook::load_from_root(directory.path());
        assert!(
            matches!(&error, Err(DamagedLookError::Read { path, .. }) if path.ends_with(DAMAGED_LOOK_PATH)),
            "{error:?}"
        );
        Ok(())
    }

    #[test]
    fn a_valid_document_parses() -> Result<(), DamagedLookError> {
        let rule = DamagedLook::parse(&document(1, "0.25", "0.5"))?;
        assert_eq!(
            rule,
            DamagedLook {
                format_version: 1,
                enter_below: 0.25,
                leave_at: 0.5,
            }
        );
        // `leave_at` may be full life.
        DamagedLook::parse(&document(1, "0.25", "1.0"))?;
        Ok(())
    }

    #[test]
    fn syntax_and_unknown_fields_are_parse_errors() {
        for text in [
            "(",
            "(format_version: 1, enter_below: 0.25)",
            "(format_version: 1, enter_below: 0.25, leave_at: 0.5, extra: 1)",
        ] {
            let error = DamagedLook::parse(text);
            assert!(
                matches!(error, Err(DamagedLookError::Parse(_))),
                "{text}: {error:?}"
            );
        }
    }

    #[test]
    fn another_format_version_is_refused() {
        let error = DamagedLook::parse(&document(2, "0.25", "0.5"));
        assert!(
            matches!(error, Err(DamagedLookError::Version { found: 2 })),
            "{error:?}"
        );
    }

    #[test]
    fn thresholds_out_of_order_or_range_are_refused() {
        for (enter_below, leave_at) in [
            // Bad order: no hysteresis band, or a reversed one.
            ("0.4", "0.4"),
            ("0.5", "0.4"),
            // Out of range.
            ("0.0", "0.4"),
            ("-0.1", "0.4"),
            ("0.3", "1.01"),
        ] {
            let error = DamagedLook::parse(&document(1, enter_below, leave_at));
            assert!(
                matches!(error, Err(DamagedLookError::Order { .. })),
                "{enter_below} {leave_at}: {error:?}"
            );
        }
    }

    #[test]
    fn non_finite_thresholds_are_refused() {
        for (enter_below, leave_at, field) in [
            ("NaN", "0.4", "enter_below"),
            ("0.3", "inf", "leave_at"),
            ("-inf", "0.4", "enter_below"),
        ] {
            let error = DamagedLook::parse(&document(1, enter_below, leave_at));
            assert!(
                matches!(error, Err(DamagedLookError::NotFinite { name }) if name == field),
                "{enter_below} {leave_at}: {error:?}"
            );
        }
    }
}
