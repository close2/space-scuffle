//! The `matte` block of `assets/catalog/media_style.ron` (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-2 and D-9).
//!
//! # Responsibility
//! [`MatteSpec`] holds the declared key colour with its tolerance, the noise and separation
//! limits in OKLab distance, the pixel sizes of the topology, despill and padding, the four
//! fixed limits of the refusals R-3 to R-5, and the per-clip declarations ([`ClipMatte`]).
//! [`MatteSpec::validate`] checks every field and returns one [`MatteError`] variant per rule.
//!
//! # How it fits
//! `prompts::MediaStyle` loads it with the rest of `media_style.ron`; the bake asks
//! [`MatteSpec::treatment`] how to treat each clip and records [`MatteSpec::clip_sha256`] in
//! provenance (D-10).
//!
//! # Invariants
//! - The key colour exists only in data: nothing in Rust names one (charter §3.3, C5, C6).
//! - A validated spec has a ramp that cannot reach `separation_min` (D-4), so R-4 guarantees
//!   unit colours lie above the soft band.
//! - The changes of thresholds are amendments (stop rule S-3); this module only checks that the
//!   numbers are meaningful, never that they suit a clip.

use super::{MatteError, MATTE_ALGORITHM_VERSION};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The largest OKLab distance a tolerance or limit may have: black to white is 1, and no two
/// sRGB colours are much farther apart, so a larger limit could never refuse anything.
pub const MAX_OKLAB_LIMIT: f32 = 1.0;

/// The widest edge margin, in per mille of the frame height: half the frame, beyond which the
/// two margins would overlap.
pub const MAX_EDGE_MARGIN_PERMILLE: u32 = 500;

/// The largest donor window radius (Amendment 2, A2.7): a window of 33×33 pixels, beyond which
/// a "nearby" foreground would sample another part of the unit and each rim pixel would test
/// more than a thousand candidates.
pub const MAX_FOREGROUND_RADIUS_PX: u32 = 16;

/// A declared key colour and how far the measured backdrop may lie from it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeySpec {
    /// The key as sRGB bytes `(r, g, b)`; every byte triple is inside the sRGB gamut.
    pub srgb: [u8; 3],
    /// Largest OKLab distance between the measured border colour and `srgb` (R-1).
    pub declared_tolerance: f32,
}

/// How one atlas or clip named in `per_clip` is treated instead of the house key.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ClipMatte {
    /// Baked opaque, without a matte, for media that is not a studio clip (the burrowed dirt
    /// clips). Provenance records it as [`super::OpaqueReason::PerClipOpaque`].
    Opaque,
    /// Keyed on a declared key of its own (a unit that must carry the house key's colour is
    /// shot on another backdrop, with the owner's word, plan §13).
    Key(KeySpec),
}

/// The `matte` block of `media_style.ron` (D-2). Distances are OKLab Euclidean distances;
/// pixel sizes are pixels of the keyed frame (the clip's own pixels at the bake's scale).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatteSpec {
    /// The house key every clip is shot on, unless `per_clip` names it.
    pub key: KeySpec,
    /// Largest 99th percentile distance of the border band to the measured key (R-2).
    pub uniformity_p99: f32,
    /// Smallest distance of a unit colour to the measured key (R-4).
    pub separation_min: f32,
    /// Width of the alpha ramp above the noise floor (D-5).
    pub soft_width: f32,
    /// The ramp never starts below this distance (D-4).
    pub noise_floor_min: f32,
    /// Required free border, in per mille of the keyed frame's height (R-3).
    pub edge_margin_permille: u32,
    /// Despill acts only this close to a pixel with alpha below 1, in pixels (D-7).
    pub despill_band_px: u32,
    /// Transparent pixels this close to a visible one take its colour, in pixels (D-7).
    pub pad_px: u32,
    /// Radius, in pixels (Chebyshev), of the window searched for donors around a rim pixel
    /// (Amendment 2, A2.3 and A2.7): above `despill_band_px`, at most
    /// [`MAX_FOREGROUND_RADIUS_PX`].
    pub foreground_radius_px: u32,
    /// OKLab distance added to the ramp start `t₀` within which a rim pixel's two-colour fit
    /// must explain its observed colour to be accepted (Amendment 2, A2.4): one JND.
    pub rim_fit_margin: f32,
    /// Near-key pixels this close to the background are edge pixels, not unit colour (R-4).
    pub key_in_unit_clearance_px: u32,
    /// Largest share of the silhouette that may be near-key pixels away from its edge (R-4).
    pub key_in_unit_max_share: f32,
    /// Largest 8-connected blob, in pixels, of near-key pixels away from the unit's edge
    /// (R-4); a larger blob is refused. It bounds R-4 only: whether an enclosed key region is a
    /// hole depends on its colours, not its size (Amendment 7, A7.3; formerly `hole_min_px`).
    pub key_in_unit_max_blob_px: u32,
    /// Smallest opaque share of a frame (R-5).
    pub coverage_min: f32,
    /// Largest opaque share of a frame (R-5).
    pub coverage_max: f32,
    /// Atlas name or clip file stem to a treatment of its own. A clip stem wins over its
    /// atlas's name. Every entry is listed in provenance.
    #[serde(default)]
    pub per_clip: BTreeMap<String, ClipMatte>,
}

/// What [`MatteSpec::clip_sha256`] hashes: the algorithm version, the effective key and every
/// global parameter, without `per_clip`, so a declaration for one clip does not change the hash
/// of another.
#[derive(Serialize)]
struct HashedSpec<'a> {
    algorithm: u32,
    key: &'a KeySpec,
    uniformity_p99: f32,
    separation_min: f32,
    soft_width: f32,
    noise_floor_min: f32,
    edge_margin_permille: u32,
    despill_band_px: u32,
    pad_px: u32,
    foreground_radius_px: u32,
    rim_fit_margin: f32,
    key_in_unit_clearance_px: u32,
    key_in_unit_max_share: f32,
    key_in_unit_max_blob_px: u32,
    coverage_min: f32,
    coverage_max: f32,
}

impl MatteSpec {
    /// How the clip with file stem `clip_stem` in the atlas `atlas` is treated: its own
    /// `per_clip` entry, else its atlas's, else (for a damaged companion `<slug>.damaged`, plan
    /// `2026-12-16-damaged-media-state.md` Amendment 1) its identity's, else the house key.
    #[must_use]
    pub fn treatment(&self, atlas: &str, clip_stem: &str) -> ClipMatte {
        let identity = atlas.strip_suffix(crate::manifest::DAMAGED_COMPANION_SUFFIX);
        self.per_clip
            .get(clip_stem)
            .or_else(|| self.per_clip.get(atlas))
            .or_else(|| identity.and_then(|slug| self.per_clip.get(slug)))
            .copied()
            .unwrap_or(ClipMatte::Key(self.key))
    }

    /// The SHA-256 (lowercase hex) of the matte a clip keyed on `key` gets: the algorithm
    /// version ([`MATTE_ALGORITHM_VERSION`]), `key` and every global parameter, written as RON.
    /// Provenance records it (D-10), and `rebake --changed-only` compares it.
    #[must_use]
    pub fn clip_sha256(&self, key: &KeySpec) -> String {
        self.versioned_sha256(*key, MATTE_ALGORITHM_VERSION)
    }

    /// [`Self::clip_sha256`] under the algorithm version `algorithm`.
    fn versioned_sha256(&self, key: KeySpec, algorithm: u32) -> String {
        let hashed = HashedSpec {
            algorithm,
            key: &key,
            uniformity_p99: self.uniformity_p99,
            separation_min: self.separation_min,
            soft_width: self.soft_width,
            noise_floor_min: self.noise_floor_min,
            edge_margin_permille: self.edge_margin_permille,
            despill_band_px: self.despill_band_px,
            pad_px: self.pad_px,
            foreground_radius_px: self.foreground_radius_px,
            rim_fit_margin: self.rim_fit_margin,
            key_in_unit_clearance_px: self.key_in_unit_clearance_px,
            key_in_unit_max_share: self.key_in_unit_max_share,
            key_in_unit_max_blob_px: self.key_in_unit_max_blob_px,
            coverage_min: self.coverage_min,
            coverage_max: self.coverage_max,
        };
        // Serialising plain numbers and a fixed struct cannot fail; Debug text is the fallback
        // that still hashes every field, so the hash never silently drops a parameter.
        let text = ron::to_string(&hashed).unwrap_or_else(|error| format!("{error:?}"));
        format!("{:x}", Sha256::digest(text.as_bytes()))
    }

    /// The highest ramp end `t₁` a clip can reach without being refused by R-2:
    /// `max(uniformity_p99, noise_floor_min) + soft_width` (D-4).
    #[must_use]
    pub fn highest_ramp_end(&self) -> f32 {
        self.uniformity_p99.max(self.noise_floor_min) + self.soft_width
    }

    /// Checks every field (D-2).
    ///
    /// # Errors
    /// [`MatteError::SpecNotFinite`] for a NaN or infinite number,
    /// [`MatteError::SpecOutOfRange`] for a number outside its range (every distance in
    /// `0` to [`MAX_OKLAB_LIMIT`], positive where it divides or bounds, shares in `0` to `1`,
    /// the edge margin at most [`MAX_EDGE_MARGIN_PERMILLE`], `key_in_unit_max_blob_px` at least 1,
    /// `foreground_radius_px` above `despill_band_px` and at most
    /// [`MAX_FOREGROUND_RADIUS_PX`], `rim_fit_margin` above 0 and below `separation_min`),
    /// [`MatteError::SpecRampReachesSeparation`], [`MatteError::SpecCoverageOrder`] and
    /// [`MatteError::SpecEmptyClipName`].
    pub fn validate(&self) -> Result<(), MatteError> {
        check_key("key", self.key)?;
        check_range("uniformity_p99", self.uniformity_p99, Bound::Positive)?;
        check_range("separation_min", self.separation_min, Bound::Positive)?;
        check_range("soft_width", self.soft_width, Bound::Positive)?;
        check_range("noise_floor_min", self.noise_floor_min, Bound::NonNegative)?;
        check_share("key_in_unit_max_share", self.key_in_unit_max_share, true)?;
        check_share("coverage_min", self.coverage_min, false)?;
        check_share("coverage_max", self.coverage_max, true)?;
        if self.coverage_min >= self.coverage_max {
            return Err(MatteError::SpecCoverageOrder {
                min: self.coverage_min,
                max: self.coverage_max,
            });
        }
        if self.edge_margin_permille > MAX_EDGE_MARGIN_PERMILLE {
            return Err(MatteError::SpecOutOfRange {
                field: "edge_margin_permille".into(),
                value: f64::from(self.edge_margin_permille),
                min: 0.0,
                max: f64::from(MAX_EDGE_MARGIN_PERMILLE),
            });
        }
        if self.key_in_unit_max_blob_px == 0 {
            return Err(MatteError::SpecOutOfRange {
                field: "key_in_unit_max_blob_px".into(),
                value: 0.0,
                min: 1.0,
                max: f64::from(u32::MAX),
            });
        }
        self.validate_rim()?;
        let ramp_end = self.highest_ramp_end();
        if ramp_end >= self.separation_min {
            return Err(MatteError::SpecRampReachesSeparation {
                ramp_end,
                separation_min: self.separation_min,
            });
        }
        for (name, treatment) in &self.per_clip {
            if name.is_empty() {
                return Err(MatteError::SpecEmptyClipName);
            }
            if let ClipMatte::Key(key) = treatment {
                check_key(&format!("per_clip[{name:?}]"), *key)?;
            }
        }
        Ok(())
    }
}

impl MatteSpec {
    /// The edge refinement's fields (Amendment 2, A2.7): `despill_band_px <
    /// foreground_radius_px ≤ MAX_FOREGROUND_RADIUS_PX`, so every rim pixel sees donors beyond
    /// the band, and `0 < rim_fit_margin < separation_min`.
    fn validate_rim(&self) -> Result<(), MatteError> {
        let radius = self.foreground_radius_px;
        if radius <= self.despill_band_px || radius > MAX_FOREGROUND_RADIUS_PX {
            return Err(MatteError::SpecOutOfRange {
                field: "foreground_radius_px".into(),
                value: f64::from(radius),
                min: f64::from(self.despill_band_px) + 1.0,
                max: f64::from(MAX_FOREGROUND_RADIUS_PX),
            });
        }
        check_finite("rim_fit_margin", self.rim_fit_margin)?;
        if self.rim_fit_margin <= 0.0 || self.rim_fit_margin >= self.separation_min {
            return Err(MatteError::SpecOutOfRange {
                field: "rim_fit_margin".into(),
                value: f64::from(self.rim_fit_margin),
                min: 0.0,
                max: f64::from(self.separation_min),
            });
        }
        Ok(())
    }
}

/// Whether a distance must be above zero or may be zero.
#[derive(Clone, Copy)]
enum Bound {
    Positive,
    NonNegative,
}

fn check_key(field: &str, key: KeySpec) -> Result<(), MatteError> {
    check_range(
        &format!("{field}.declared_tolerance"),
        key.declared_tolerance,
        Bound::Positive,
    )
}

fn check_finite(field: &str, value: f32) -> Result<(), MatteError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(MatteError::SpecNotFinite {
            field: field.to_string(),
        })
    }
}

/// A distance in `0..=MAX_OKLAB_LIMIT`, above zero when `bound` says so.
fn check_range(field: &str, value: f32, bound: Bound) -> Result<(), MatteError> {
    check_finite(field, value)?;
    let low_ok = match bound {
        Bound::Positive => value > 0.0,
        Bound::NonNegative => value >= 0.0,
    };
    if low_ok && value <= MAX_OKLAB_LIMIT {
        return Ok(());
    }
    Err(MatteError::SpecOutOfRange {
        field: field.to_string(),
        value: f64::from(value),
        min: 0.0,
        max: f64::from(MAX_OKLAB_LIMIT),
    })
}

/// A share in `0..=1`, above zero when `positive`.
fn check_share(field: &str, value: f32, positive: bool) -> Result<(), MatteError> {
    check_finite(field, value)?;
    let low_ok = if positive { value > 0.0 } else { value >= 0.0 };
    if low_ok && value <= 1.0 {
        return Ok(());
    }
    Err(MatteError::SpecOutOfRange {
        field: field.to_string(),
        value: f64::from(value),
        min: 0.0,
        max: 1.0,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    use crate::matte::test_spec as plan_spec;

    #[test]
    fn the_plans_numbers_validate() {
        plan_spec().validate().expect("the plan's spec is valid");
    }

    #[test]
    fn every_rule_has_its_own_error() {
        let mut spec = plan_spec();
        spec.soft_width = f32::NAN;
        assert!(
            matches!(spec.validate(), Err(MatteError::SpecNotFinite { field }) if field == "soft_width")
        );

        let mut spec = plan_spec();
        spec.soft_width = 0.0;
        assert!(
            matches!(spec.validate(), Err(MatteError::SpecOutOfRange { field, .. }) if field == "soft_width")
        );

        let mut spec = plan_spec();
        spec.key.declared_tolerance = 1.5;
        assert!(
            matches!(spec.validate(), Err(MatteError::SpecOutOfRange { field, .. }) if field == "key.declared_tolerance")
        );

        let mut spec = plan_spec();
        spec.soft_width = 0.06;
        assert!(matches!(
            spec.validate(),
            Err(MatteError::SpecRampReachesSeparation { .. })
        ));

        let mut spec = plan_spec();
        spec.coverage_min = 0.9;
        assert!(matches!(
            spec.validate(),
            Err(MatteError::SpecCoverageOrder { .. })
        ));

        let mut spec = plan_spec();
        spec.edge_margin_permille = 501;
        assert!(
            matches!(spec.validate(), Err(MatteError::SpecOutOfRange { field, .. }) if field == "edge_margin_permille")
        );

        let mut spec = plan_spec();
        spec.key_in_unit_max_blob_px = 0;
        assert!(
            matches!(spec.validate(), Err(MatteError::SpecOutOfRange { field, .. }) if field == "key_in_unit_max_blob_px")
        );

        for radius in [3, 17] {
            let mut spec = plan_spec();
            spec.foreground_radius_px = radius;
            assert!(
                matches!(spec.validate(), Err(MatteError::SpecOutOfRange { field, .. }) if field == "foreground_radius_px"),
                "{radius}"
            );
        }
        let mut spec = plan_spec();
        spec.foreground_radius_px = 4;
        spec.validate().expect("one above the band is valid");
        for margin in [0.0, -0.01, 0.09, 0.5] {
            let mut spec = plan_spec();
            spec.rim_fit_margin = margin;
            assert!(
                matches!(spec.validate(), Err(MatteError::SpecOutOfRange { field, .. }) if field == "rim_fit_margin"),
                "{margin}"
            );
        }
        let mut spec = plan_spec();
        spec.rim_fit_margin = f32::INFINITY;
        assert!(
            matches!(spec.validate(), Err(MatteError::SpecNotFinite { field }) if field == "rim_fit_margin")
        );

        let mut spec = plan_spec();
        spec.per_clip.insert(String::new(), ClipMatte::Opaque);
        assert!(matches!(
            spec.validate(),
            Err(MatteError::SpecEmptyClipName)
        ));

        let mut spec = plan_spec();
        spec.per_clip.insert(
            "x_idle".into(),
            ClipMatte::Key(KeySpec {
                srgb: [0, 0, 0],
                declared_tolerance: -1.0,
            }),
        );
        assert!(
            matches!(spec.validate(), Err(MatteError::SpecOutOfRange { field, .. }) if field.starts_with("per_clip"))
        );
    }

    #[test]
    fn a_clip_stem_wins_over_its_atlas_and_the_house_key_is_the_default() {
        let mut spec = plan_spec();
        let own = KeySpec {
            srgb: [0, 0, 255],
            declared_tolerance: 0.05,
        };
        spec.per_clip.insert("atlas".into(), ClipMatte::Opaque);
        spec.per_clip
            .insert("atlas_idle".into(), ClipMatte::Key(own));
        assert_eq!(spec.treatment("atlas", "atlas_idle"), ClipMatte::Key(own));
        assert_eq!(spec.treatment("atlas", "atlas_walk"), ClipMatte::Opaque);
        assert_eq!(
            spec.treatment("other", "other_idle"),
            ClipMatte::Key(spec.key)
        );
        // A damaged companion takes its identity's entry, unless its clip has its own.
        assert_eq!(
            spec.treatment("atlas.damaged", "atlas_damaged"),
            ClipMatte::Opaque
        );
        assert_eq!(
            spec.treatment("other.damaged", "other_damaged"),
            ClipMatte::Key(spec.key)
        );
    }

    #[test]
    fn the_hash_follows_the_parameters_and_the_key_but_not_other_clips() {
        let spec = plan_spec();
        let base = spec.clip_sha256(&spec.key);
        assert_eq!(base.len(), 64);
        let mut other_clip = spec.clone();
        other_clip
            .per_clip
            .insert("someone_else".into(), ClipMatte::Opaque);
        assert_eq!(other_clip.clip_sha256(&spec.key), base);
        let mut changed = spec.clone();
        changed.pad_px += 1;
        assert_ne!(changed.clip_sha256(&spec.key), base);
        let mut radius = spec.clone();
        radius.foreground_radius_px += 1;
        assert_ne!(radius.clip_sha256(&spec.key), base);
        let mut margin = spec.clone();
        margin.rim_fit_margin = 0.03;
        assert_ne!(margin.clip_sha256(&spec.key), base);
        assert_eq!(
            spec.versioned_sha256(spec.key, MATTE_ALGORITHM_VERSION),
            base
        );
        assert_ne!(
            spec.versioned_sha256(spec.key, MATTE_ALGORITHM_VERSION - 1),
            base,
            "a new algorithm version changes every keyed hash"
        );
        let other_key = KeySpec {
            srgb: [255, 0, 160],
            ..spec.key
        };
        assert_ne!(spec.clip_sha256(&other_key), base);
    }

    #[test]
    fn the_block_reads_from_ron() {
        let text = r#"(
            key: (srgb: (255, 0, 170), declared_tolerance: 0.08),
            uniformity_p99: 0.035, separation_min: 0.09, soft_width: 0.05,
            noise_floor_min: 0.01, edge_margin_permille: 50, despill_band_px: 3, pad_px: 4,
            foreground_radius_px: 6, rim_fit_margin: 0.02, key_in_unit_clearance_px: 2, key_in_unit_max_share: 0.001,
            key_in_unit_max_blob_px: 64, coverage_min: 0.005, coverage_max: 0.8,
            per_clip: { "dirt": Opaque, "pink_idle": Key((srgb: (0, 0, 255), declared_tolerance: 0.05)) },
        )"#;
        let spec: MatteSpec = ron::from_str(text).expect("the block parses");
        spec.validate().expect("and validates");
        assert_eq!(spec.per_clip.len(), 2);
        assert_eq!(spec.key.srgb, [255, 0, 170]);
        assert_eq!(spec.key_in_unit_max_blob_px, 64);
        // Amendment 7 renamed `hole_min_px`: the old name is an unknown field now.
        let old_name = text.replace("key_in_unit_max_blob_px", "hole_min_px");
        assert!(ron::from_str::<MatteSpec>(&old_name).is_err());
    }
}
