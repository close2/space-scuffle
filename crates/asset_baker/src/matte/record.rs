//! What provenance keeps of a state's matte (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-10), and the reader of the
//! reviewed branch's format-2 records (§7).
//!
//! # Responsibility
//! [`StateMatte`] is the `matte` field of a state in a format-3 provenance record:
//! `Keyed(spec_sha256, key_oklab_milli, noise_milli, coverage_permille)` for a keyed clip, or
//! `Opaque(reason: PerClipOpaque)` for a clip that `per_clip: Opaque` bakes without a matte. A
//! format-2 record (branch `feat/raised-bubble-mist-pillar-rebased`, `6d5a8fca`) wrote
//! `(params_sha256, outcome: Matted(…) | Skipped(…))` in the same field; it still reads, as
//! [`StateMatte::LegacyV2`], and is written back in its own shape.
//!
//! # How it fits
//! `provenance::StateProvenance::matte` holds an `Option<StateMatte>`; `None` is a record
//! written before mattes existed, whose frames are opaque.
//!
//! # Invariants
//! - Integers only, so records compare exactly and print the same on every host.
//! - The shapes are told apart by their field names: RON's self-describing reader drops the
//!   variant name of a struct variant, but `spec_sha256`, `reason` and `params_sha256` each
//!   belong to one shape only.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

/// Why a state was baked opaque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpaqueReason {
    /// `media_style.ron` `matte.per_clip` declares the clip or its atlas `Opaque`.
    PerClipOpaque,
}

/// The matte of one baked state (D-10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum StateMatte {
    /// The state was keyed.
    Keyed {
        /// [`super::MatteSpec::clip_sha256`] of the clip's effective key and parameters.
        spec_sha256: String,
        /// The measured key in OKLab, in thousandths.
        key_oklab_milli: [i32; 3],
        /// The clip's border noise `n`, in thousandths of an OKLab distance.
        noise_milli: u32,
        /// Opaque pixels per mille of all the state's pixels (keyed region only).
        coverage_permille: u32,
    },
    /// The state was baked without a matte.
    Opaque {
        /// Why.
        reason: OpaqueReason,
    },
    /// The state was baked from pre-matted alpha plates (plan
    /// `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, D-9; provenance format 4).
    Plates {
        /// SHA-256 over the plate set's decoded planes.
        plates_sha256: String,
        /// The plate set's identifier (the first 16 hex digits of `plates_sha256`).
        plate_set_id: String,
        /// The matting tool, as its record names it.
        tool: Box<crate::plates::record::PlateTool>,
        /// The alpha source and its models, as the record names them.
        alpha_source: Box<crate::plates::record::AlphaSourceRecord>,
        /// [`crate::plates::PlatesSpec::params_sha256`] of the colour stage that baked it.
        params_sha256: String,
        /// The baker's fitted backdrop at the frame centre, mean over the clip, sRGB.
        backdrop_srgb8: [u8; 3],
        /// The figures of checks P-3 and P-5 to P-7.
        checks: crate::plates::checks::PlatesChecks,
        /// The plate record's `source.model_input_sha256`: the raw stream the alpha source's
        /// models read (plan Amendment 7 §A7.4). `None` in records written before WP-H2, and
        /// for a set whose models read the canonical decode; then not written, so such records
        /// keep their bytes.
        #[serde(skip_serializing_if = "Option::is_none")]
        model_input_sha256: Option<String>,
        /// [`crate::plates::PLATES_ALGORITHM_VERSION`] at bake time, in plain (Amendment 7
        /// §A7.4; `params_sha256` already hashes it). `None` in records written before WP-H2,
        /// and then not written.
        #[serde(skip_serializing_if = "Option::is_none")]
        algorithm_version: Option<u32>,
    },
    /// A format-2 record of the reviewed branch, read and written in its own shape.
    #[serde(untagged)]
    LegacyV2(LegacyMatteRecord),
}

/// The fields of [`StateMatte::Plates`].
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlatesFields {
    plates_sha256: String,
    plate_set_id: String,
    tool: crate::plates::record::PlateTool,
    alpha_source: crate::plates::record::AlphaSourceRecord,
    params_sha256: String,
    backdrop_srgb8: [u8; 3],
    checks: crate::plates::checks::PlatesChecks,
    #[serde(default)]
    model_input_sha256: Option<String>,
    #[serde(default)]
    algorithm_version: Option<u32>,
}

/// The branch's format-2 matte record (`6d5a8fca`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyMatteRecord {
    /// The SHA-256 of the branch's matte parameters.
    pub params_sha256: String,
    /// What the branch's matte did.
    pub outcome: LegacyMatteOutcome,
}

/// The outcome of the branch's matte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum LegacyMatteOutcome {
    /// Matted, with the branch's quality measure.
    Matted {
        /// RMS of the branch's border fit, in thousandths.
        quality_rms_milli: u32,
        /// Opaque share, per mille.
        coverage_permille: u32,
    },
    /// Left opaque.
    Skipped {
        /// Why.
        reason: String,
    },
}

/// The fields of [`StateMatte::Keyed`].
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyedFields {
    spec_sha256: String,
    key_oklab_milli: [i32; 3],
    noise_milli: u32,
    coverage_permille: u32,
}

/// The fields of [`LegacyMatteOutcome::Matted`].
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MattedFields {
    quality_rms_milli: u32,
    coverage_permille: u32,
}

/// The fields of [`LegacyMatteOutcome::Skipped`].
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkippedFields {
    reason: String,
}

/// The field names of a RON map value, or `None` for another value.
fn keys(value: &ron::Value) -> Option<Vec<&str>> {
    match value {
        ron::Value::Map(map) => Some(
            map.keys()
                .filter_map(|key| match key {
                    ron::Value::String(name) => Some(name.as_str()),
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    }
}

impl<'de> Deserialize<'de> for StateMatte {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = ron::Value::deserialize(deserializer)?;
        let names = keys(&value).ok_or_else(|| D::Error::custom("a matte record is a struct"))?;
        let convert = |error: ron::Error| D::Error::custom(error.to_string());
        if names.contains(&"spec_sha256") {
            let fields: KeyedFields = value.into_rust().map_err(convert)?;
            Ok(Self::Keyed {
                spec_sha256: fields.spec_sha256,
                key_oklab_milli: fields.key_oklab_milli,
                noise_milli: fields.noise_milli,
                coverage_permille: fields.coverage_permille,
            })
        } else if names.contains(&"plates_sha256") {
            let fields: PlatesFields = value.into_rust().map_err(convert)?;
            Ok(Self::Plates {
                plates_sha256: fields.plates_sha256,
                plate_set_id: fields.plate_set_id,
                tool: Box::new(fields.tool),
                alpha_source: Box::new(fields.alpha_source),
                params_sha256: fields.params_sha256,
                backdrop_srgb8: fields.backdrop_srgb8,
                checks: fields.checks,
                model_input_sha256: fields.model_input_sha256,
                algorithm_version: fields.algorithm_version,
            })
        } else if names == ["reason"] {
            // `PerClipOpaque` is the only reason; RON reads a bare variant name as a unit.
            Ok(Self::Opaque {
                reason: OpaqueReason::PerClipOpaque,
            })
        } else if names.contains(&"params_sha256") {
            Ok(Self::LegacyV2(value.into_rust().map_err(convert)?))
        } else {
            Err(D::Error::custom(format!(
                "a matte record with fields {names:?} is neither Keyed, Opaque, Plates nor format 2"
            )))
        }
    }
}

impl<'de> Deserialize<'de> for LegacyMatteOutcome {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = ron::Value::deserialize(deserializer)?;
        let names = keys(&value).ok_or_else(|| D::Error::custom("a matte outcome is a struct"))?;
        let convert = |error: ron::Error| D::Error::custom(error.to_string());
        if names.contains(&"quality_rms_milli") {
            let fields: MattedFields = value.into_rust().map_err(convert)?;
            Ok(Self::Matted {
                quality_rms_milli: fields.quality_rms_milli,
                coverage_permille: fields.coverage_permille,
            })
        } else {
            let fields: SkippedFields = value.into_rust().map_err(convert)?;
            Ok(Self::Skipped {
                reason: fields.reason,
            })
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn round_trip(record: &StateMatte) -> StateMatte {
        let text = ron::to_string(record).expect("encodes");
        ron::from_str(&text).unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    #[test]
    fn format_three_records_round_trip() {
        let keyed = StateMatte::Keyed {
            spec_sha256: "a".repeat(64),
            key_oklab_milli: [660, 271, -49],
            noise_milli: 12,
            coverage_permille: 310,
        };
        assert_eq!(round_trip(&keyed), keyed);
        assert!(ron::to_string(&keyed).unwrap().starts_with("Keyed("));
        let opaque = StateMatte::Opaque {
            reason: OpaqueReason::PerClipOpaque,
        };
        assert_eq!(round_trip(&opaque), opaque);
        assert_eq!(
            ron::to_string(&opaque).unwrap(),
            "Opaque(reason:PerClipOpaque)"
        );
    }

    #[test]
    fn the_branchs_format_two_records_read_and_write_in_their_own_shape() {
        let matted = r#"(params_sha256: "6bf9", outcome: Matted(quality_rms_milli: 12, coverage_permille: 840))"#;
        let read: StateMatte = ron::from_str(matted).expect("a matted v2 record reads");
        assert_eq!(
            read,
            StateMatte::LegacyV2(LegacyMatteRecord {
                params_sha256: "6bf9".into(),
                outcome: LegacyMatteOutcome::Matted {
                    quality_rms_milli: 12,
                    coverage_permille: 840
                },
            })
        );
        assert_eq!(round_trip(&read), read);
        assert!(ron::to_string(&read)
            .unwrap()
            .starts_with("(params_sha256:"));
        let skipped = r#"(params_sha256: "6bf9", outcome: Skipped(reason: "override Off"))"#;
        let read: StateMatte = ron::from_str(skipped).expect("a skipped v2 record reads");
        assert!(matches!(
            read,
            StateMatte::LegacyV2(LegacyMatteRecord {
                outcome: LegacyMatteOutcome::Skipped { .. },
                ..
            })
        ));
    }

    #[test]
    fn an_unknown_shape_is_refused() {
        assert!(ron::from_str::<StateMatte>("(colour: 3)").is_err());
        assert!(ron::from_str::<StateMatte>("Keyed(spec_sha256: \"a\")").is_err());
    }
}
