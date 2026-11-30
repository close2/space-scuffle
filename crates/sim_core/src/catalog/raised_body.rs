//! The raised-body presentation block of a unit archetype (plan
//! `2026-11-28-raised-bubble-mist-pillar` D-1).
//!
//! # Responsibility
//! Defines [`RaisedBody`], [`PillarLook`] and [`MuzzleLook`], the optional `raised_body` block
//! of a unit definition in `assets/catalog/units.ron`, and validates its D-1 bounds into typed
//! [`CatalogError`] variants.
//!
//! # How it fits
//! `sim_core::catalog` parses the block as opaque presentation data, like `effects` and
//! `veo_prompts`, and keeps it on [`super::UnitArchetype`] only. All numeric fields are
//! [`SimScalar`] so no float enters a simulation crate; the client converts them once at session
//! start to lift raised records and shade their mist pillars.
//!
//! # Invariants
//! - Never copied onto an `Entity`, never read by any simulation system, and never hashed (D-1,
//!   D-3): a block cannot change simulation behaviour, golden replays or checksums.
//! - Only `ShapeKind::UnitSphere` unit archetypes may carry `raised_body`; structures refuse it.
//! - Every numeric value is finite (enforced on [`SimScalar`] deserialization) and strictly
//!   positive except `pillar.lean_limit`, which is nonnegative, with `hover_height > drawn_radius`,
//!   `top_radius <= drawn_radius`, `spread >= 1`, `muzzle.drop <= 1` and `muzzle.reach <= 1`.

use super::{CatalogError, UnitArchetype};
use crate::error::SimResult;
use serde::{Deserialize, Serialize};
use sim_types::{ShapeKind, SimScalar};

/// Presentation look of a unit archetype drawn raised above the ground on a mist pillar (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RaisedBody {
    /// Bubble centre height above the smoothed body ground, in world units (`> drawn_radius`).
    pub hover_height: SimScalar,
    /// Half-width of the smooth ramp over which the body glides across a cliff edge, in world
    /// units (`> 0`).
    pub glide_radius: SimScalar,
    /// Mist pillar geometry, scroll, lean and ripple parameters.
    pub pillar: PillarLook,
    /// Raised-shooter muzzle offset from the bubble's centre, in multiples of `drawn_radius`.
    pub muzzle: MuzzleLook,
}

/// Mist pillar appearance and motion parameters under a raised bubble (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PillarLook {
    /// Pillar radius directly beneath the bubble, in world units (`0 < top_radius <= drawn_radius`).
    pub top_radius: SimScalar,
    /// Pillar radius where the column meets the ground, in world units (`> 0`).
    pub foot_radius: SimScalar,
    /// Ground sheet radius as a multiple of [`Self::foot_radius`] (`>= 1`).
    pub spread: SimScalar,
    /// Downward mist scroll speed, in world units per second (`> 0`).
    pub flow_speed: SimScalar,
    /// Mist extinction density scale (`> 0`).
    pub density: SimScalar,
    /// Analytic 3D noise frequency, in noise cells per world unit (`> 0`).
    pub noise_scale: SimScalar,
    /// Time constant by which the pillar foot trails horizontal velocity, in seconds (`> 0`).
    pub lean_seconds: SimScalar,
    /// Maximum horizontal trail of the pillar foot, in world units (`>= 0`).
    pub lean_limit: SimScalar,
    /// Speed at which a foot-hit ripple travels up the column, in world units per second (`> 0`).
    pub ripple_speed: SimScalar,
}

/// Raised-shooter muzzle offset from the bubble's centre, in multiples of `drawn_radius` (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-1, D-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuzzleLook {
    /// Downward offset from the bubble's centre as a multiple of `drawn_radius` (`0 < drop <= 1`).
    pub drop: SimScalar,
    /// Forward offset towards the target as a multiple of `drawn_radius` (`0 < reach <= 1`).
    pub reach: SimScalar,
}

impl UnitArchetype {
    /// Checks this archetype's `raised_body`, when authored, against its shape and
    /// [`UnitArchetype::drawn_radius`] (plan `2026-11-28-raised-bubble-mist-pillar` D-1). Runs on
    /// the converted archetype, so the bounds use the one `drawn_radius` rule the renderer reads.
    ///
    /// # Errors
    /// Returns the typed [`CatalogError`] variant of the first violated D-1 rule.
    pub(super) fn validate_raised_body(&self) -> SimResult<()> {
        self.raised_body.map_or(Ok(()), |raised_body| {
            raised_body.validate(&self.slug, self.shape, self.drawn_radius())
        })
    }
}

impl RaisedBody {
    /// Validates all D-1 invariants against `definition`'s `shape` and `drawn_radius`.
    ///
    /// # Errors
    /// Returns the typed [`CatalogError`] variant matching the first violated D-1 rule.
    pub(super) fn validate(
        &self,
        definition: &str,
        shape: ShapeKind,
        drawn_radius: SimScalar,
    ) -> SimResult<()> {
        if !matches!(shape, ShapeKind::UnitSphere) {
            return Err(CatalogError::RaisedBodyRequiresUnitSphere {
                definition: definition.to_owned(),
            }
            .into());
        }
        if self.pillar.foot_radius <= SimScalar::ZERO {
            return Err(CatalogError::RaisedBodyFootRadiusNotPositive {
                definition: definition.to_owned(),
            }
            .into());
        }
        for (field, value) in [
            ("hover_height", self.hover_height),
            ("glide_radius", self.glide_radius),
            ("pillar.top_radius", self.pillar.top_radius),
            ("pillar.spread", self.pillar.spread),
            ("pillar.flow_speed", self.pillar.flow_speed),
            ("pillar.density", self.pillar.density),
            ("pillar.noise_scale", self.pillar.noise_scale),
            ("pillar.lean_seconds", self.pillar.lean_seconds),
            ("pillar.ripple_speed", self.pillar.ripple_speed),
            ("muzzle.drop", self.muzzle.drop),
            ("muzzle.reach", self.muzzle.reach),
        ] {
            if value <= SimScalar::ZERO {
                return Err(CatalogError::RaisedBodyNotPositive {
                    definition: definition.to_owned(),
                    field,
                }
                .into());
            }
        }
        if self.hover_height <= drawn_radius {
            return Err(CatalogError::RaisedBodyHoverTooLow {
                definition: definition.to_owned(),
            }
            .into());
        }
        if self.pillar.top_radius > drawn_radius {
            return Err(CatalogError::RaisedBodyTopExceedsBubble {
                definition: definition.to_owned(),
            }
            .into());
        }
        if self.pillar.spread < SimScalar::ONE {
            return Err(CatalogError::RaisedBodySpreadTooSmall {
                definition: definition.to_owned(),
            }
            .into());
        }
        if self.pillar.lean_limit < SimScalar::ZERO {
            return Err(CatalogError::RaisedBodyNegativeLeanLimit {
                definition: definition.to_owned(),
            }
            .into());
        }
        if self.muzzle.drop > SimScalar::ONE {
            return Err(CatalogError::RaisedBodyMuzzleDropOutOfRange {
                definition: definition.to_owned(),
            }
            .into());
        }
        if self.muzzle.reach > SimScalar::ONE {
            return Err(CatalogError::RaisedBodyMuzzleReachOutOfRange {
                definition: definition.to_owned(),
            }
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::catalog::{CatalogFile, StructureCatalogFile, UnitCatalog};
    use crate::error::SimCoreError;
    use sim_types::FootprintShape;

    type TestResult = Result<(), Box<dyn std::error::Error>>;
    type BodyMutator = (&'static str, fn(&mut RaisedBody, SimScalar));

    const VALID_RON: &str = r"(
        hover_height: 3.0,
        glide_radius: 1.6,
        pillar: (
            top_radius: 1.0,
            foot_radius: 0.85,
            spread: 1.45,
            flow_speed: 1.8,
            density: 1.2,
            noise_scale: 3.7,
            lean_seconds: 0.35,
            lean_limit: 0.8,
            ripple_speed: 7.5,
        ),
        muzzle: (drop: 0.8, reach: 0.35),
    )";

    fn valid_body() -> RaisedBody {
        ron::from_str(VALID_RON).expect("invariant: valid D-1 RON parses")
    }

    fn catalog_error(result: SimResult<()>) -> Result<CatalogError, Box<dyn std::error::Error>> {
        match result {
            Err(SimCoreError::SpellCatalog(err)) => Ok(err),
            other => Err(format!("expected CatalogError, got {other:?}").into()),
        }
    }

    #[test]
    fn valid_block_parses_validates_and_round_trips() -> TestResult {
        let body = valid_body();
        body.validate("fixture", ShapeKind::UnitSphere, SimScalar::ONE)?;

        let serialized = ron::to_string(&body)?;
        let round_tripped: RaisedBody = ron::from_str(&serialized)?;
        assert_eq!(round_tripped, body);
        Ok(())
    }

    #[test]
    fn unknown_key_and_non_finite_values_are_refused() {
        assert!(ron::from_str::<RaisedBody>(
            &VALID_RON.replace("glide_radius: 1.6,", "glide_radius: 1.6, extra: 1.0,")
        )
        .is_err());
        assert!(ron::from_str::<PillarLook>(
            r"(
                top_radius: 1.0, foot_radius: 0.85, spread: 1.45, flow_speed: 1.8,
                density: 1.2, noise_scale: 3.7, lean_seconds: 0.35, lean_limit: 0.8,
                ripple_speed: 7.5, extra: 1.0,
            )"
        )
        .is_err());
        assert!(ron::from_str::<MuzzleLook>("(drop: 0.8, reach: 0.35, extra: 1.0)").is_err());

        for bad in ["NaN", "inf", "-inf"] {
            let text = VALID_RON.replace("hover_height: 3.0", &format!("hover_height: {bad}"));
            assert!(
                ron::from_str::<RaisedBody>(&text).is_err(),
                "{bad} must fail RON deserialization"
            );
        }
    }

    #[test]
    fn each_d1_positive_rule_fails_with_its_own_typed_catalog_error_variant() -> TestResult {
        let base = valid_body();
        let radius = SimScalar::ONE;

        // foot_radius > 0.
        for bad_foot in [SimScalar::ZERO, -SimScalar::HALF] {
            let mut body = base;
            body.pillar.foot_radius = bad_foot;
            assert_eq!(
                catalog_error(body.validate("u", ShapeKind::UnitSphere, radius))?,
                CatalogError::RaisedBodyFootRadiusNotPositive {
                    definition: "u".into(),
                }
            );
        }

        // Every strictly positive field rejects 0 and negative values.
        let positive_mutators: [BodyMutator; 11] = [
            ("hover_height", |b, v| b.hover_height = v),
            ("glide_radius", |b, v| b.glide_radius = v),
            ("pillar.top_radius", |b, v| b.pillar.top_radius = v),
            ("pillar.spread", |b, v| b.pillar.spread = v),
            ("pillar.flow_speed", |b, v| b.pillar.flow_speed = v),
            ("pillar.density", |b, v| b.pillar.density = v),
            ("pillar.noise_scale", |b, v| b.pillar.noise_scale = v),
            ("pillar.lean_seconds", |b, v| b.pillar.lean_seconds = v),
            ("pillar.ripple_speed", |b, v| b.pillar.ripple_speed = v),
            ("muzzle.drop", |b, v| b.muzzle.drop = v),
            ("muzzle.reach", |b, v| b.muzzle.reach = v),
        ];
        for (expected_field, mutate) in positive_mutators {
            for bad in [SimScalar::ZERO, -SimScalar::HALF] {
                let mut body = base;
                mutate(&mut body, bad);
                assert_eq!(
                    catalog_error(body.validate("u", ShapeKind::UnitSphere, radius))?,
                    CatalogError::RaisedBodyNotPositive {
                        definition: "u".into(),
                        field: expected_field,
                    }
                );
            }
        }
        Ok(())
    }

    #[test]
    fn each_d1_bound_and_shape_rule_fails_with_its_own_typed_catalog_error_variant() -> TestResult {
        let base = valid_body();
        let radius = SimScalar::ONE;

        // ShapeKind::BuildingDome refused.
        let dome = ShapeKind::BuildingDome {
            footprint_w: 2,
            footprint_h: 2,
            shape: FootprintShape::Box {
                half_width_q: 4,
                half_height_q: 4,
                chamfer_q: 0,
            },
        };
        assert_eq!(
            catalog_error(base.validate("dome_unit", dome, radius))?,
            CatalogError::RaisedBodyRequiresUnitSphere {
                definition: "dome_unit".into(),
            }
        );

        // hover_height > drawn_radius.
        for bad_hover in [radius, radius - SimScalar::HALF] {
            let mut body = base;
            body.hover_height = bad_hover;
            assert_eq!(
                catalog_error(body.validate("u", ShapeKind::UnitSphere, radius))?,
                CatalogError::RaisedBodyHoverTooLow {
                    definition: "u".into(),
                }
            );
        }

        // top_radius <= drawn_radius (equal is valid, strictly greater fails).
        let mut body = base;
        body.pillar.top_radius = radius;
        body.validate("u", ShapeKind::UnitSphere, radius)?;
        body.pillar.top_radius = radius + SimScalar::HALF;
        assert_eq!(
            catalog_error(body.validate("u", ShapeKind::UnitSphere, radius))?,
            CatalogError::RaisedBodyTopExceedsBubble {
                definition: "u".into(),
            }
        );

        // spread >= 1 (1 is valid, below 1 fails).
        let mut body = base;
        body.pillar.spread = SimScalar::ONE;
        body.validate("u", ShapeKind::UnitSphere, radius)?;
        body.pillar.spread = SimScalar::HALF;
        assert_eq!(
            catalog_error(body.validate("u", ShapeKind::UnitSphere, radius))?,
            CatalogError::RaisedBodySpreadTooSmall {
                definition: "u".into(),
            }
        );

        // lean_limit >= 0 (0 is valid, negative fails).
        let mut body = base;
        body.pillar.lean_limit = SimScalar::ZERO;
        body.validate("u", ShapeKind::UnitSphere, radius)?;
        body.pillar.lean_limit = -SimScalar::HALF;
        assert_eq!(
            catalog_error(body.validate("u", ShapeKind::UnitSphere, radius))?,
            CatalogError::RaisedBodyNegativeLeanLimit {
                definition: "u".into(),
            }
        );

        // muzzle.drop <= 1 (1 is valid, above 1 fails).
        let mut body = base;
        body.muzzle.drop = SimScalar::ONE;
        body.validate("u", ShapeKind::UnitSphere, radius)?;
        body.muzzle.drop = SimScalar::ONE + SimScalar::HALF;
        assert_eq!(
            catalog_error(body.validate("u", ShapeKind::UnitSphere, radius))?,
            CatalogError::RaisedBodyMuzzleDropOutOfRange {
                definition: "u".into(),
            }
        );

        // muzzle.reach <= 1 (1 is valid, above 1 fails).
        let mut body = base;
        body.muzzle.reach = SimScalar::ONE;
        body.validate("u", ShapeKind::UnitSphere, radius)?;
        body.muzzle.reach = SimScalar::ONE + SimScalar::HALF;
        assert_eq!(
            catalog_error(body.validate("u", ShapeKind::UnitSphere, radius))?,
            CatalogError::RaisedBodyMuzzleReachOutOfRange {
                definition: "u".into(),
            }
        );

        Ok(())
    }

    /// Inserts `raised_body: Some(<block>)` into `slug`'s entry of the shipped `units.ron` text.
    fn units_ron_with_raised_body(units_ron: &str, slug: &str, block: &str) -> String {
        let marker = format!("slug: \"{slug}\",");
        let edited = units_ron.replacen(
            &marker,
            &format!("{marker}\n            raised_body: Some({block}),"),
            1,
        );
        assert_ne!(edited, units_ron, "{slug} has an entry in units.ron");
        edited
    }

    /// Plan `2026-11-30-unit-matte-v2-and-glass-landing` §7 (a): no shipped archetype is raised
    /// until the mist pillar lands with a production user (step (d)); an omitted key is `None`.
    /// An authored block on a unit sphere loads unchanged through the catalog loader, which
    /// checks it against [`UnitArchetype::drawn_radius`].
    #[test]
    fn shipped_catalog_has_no_raised_body_and_an_authored_block_loads() -> TestResult {
        let factions = crate::test_support::shipped_factions();
        let units_ron = include_str!("../../../../assets/catalog/units.ron");
        let shipped = UnitCatalog::from_ron_str(&factions, units_ron)?;
        assert!(
            shipped.archetypes().all(|arch| arch.raised_body.is_none()),
            "no shipped archetype carries raised_body before the pillar has a production user"
        );
        let file: CatalogFile = ron::from_str(units_ron)?;
        assert!(file.units.iter().all(|u| u.raised_body.is_none()));

        // A unit sphere whose drawn radius admits the block (top_radius 1.0 <= r < hover 3.0).
        let host = shipped
            .archetypes()
            .find(|arch| {
                matches!(arch.shape, ShapeKind::UnitSphere)
                    && arch.drawn_radius() >= SimScalar::ONE
                    && arch.drawn_radius() < SimScalar::from_num(3)
            })
            .expect("invariant: the shipped roster has a unit sphere of radius in [1, 3)");
        let edited = units_ron_with_raised_body(units_ron, &host.slug, VALID_RON);
        let loaded = UnitCatalog::from_ron_str(&factions, &edited)?;
        let raised: Vec<_> = loaded
            .archetypes()
            .filter_map(|arch| arch.raised_body.map(|body| (arch.slug.clone(), body)))
            .collect();
        assert_eq!(raised, vec![(host.slug.clone(), valid_body())]);

        // The loader checks hover_height against the archetype's drawn radius.
        let mut low = valid_body();
        low.hover_height = host.drawn_radius();
        low.pillar.top_radius = SimScalar::HALF;
        let low_ron = ron::to_string(&low)?;
        let refused = units_ron_with_raised_body(units_ron, &host.slug, &low_ron);
        match UnitCatalog::from_ron_str(&factions, &refused) {
            Err(SimCoreError::SpellCatalog(CatalogError::RaisedBodyHoverTooLow { definition })) => {
                assert_eq!(definition, host.slug);
            }
            other => return Err(format!("expected RaisedBodyHoverTooLow, got {other:?}").into()),
        }
        Ok(())
    }

    #[test]
    fn structures_refuse_raised_body() -> TestResult {
        let factions = crate::test_support::shipped_factions();
        let units_ron = include_str!("../../../../assets/catalog/units.ron");
        let structures_ron = include_str!("../../../../assets/catalog/structures.ron");

        let parsed: StructureCatalogFile = ron::from_str(structures_ron)?;
        assert!(
            parsed
                .structures
                .iter()
                .all(|s| !s.raised_body.is_present()),
            "shipped structures carry no raised_body"
        );

        let with_some = structures_ron.replacen(
            "abilities: [],",
            &format!("abilities: [],\n            raised_body: Some({VALID_RON}),"),
            1,
        );
        assert_ne!(with_some, structures_ron);
        let mut catalog = UnitCatalog::from_ron_str(&factions, units_ron)?;
        let err = catalog_error(catalog.load_structures_from_ron_str(&with_some))?;
        assert!(matches!(
            err,
            CatalogError::RaisedBodyRequiresUnitSphere { .. }
        ));

        let with_none = structures_ron.replacen(
            "abilities: [],",
            "abilities: [],\n            raised_body: None,",
            1,
        );
        assert_ne!(with_none, structures_ron);
        let mut catalog = UnitCatalog::from_ron_str(&factions, units_ron)?;
        let err = catalog_error(catalog.load_structures_from_ron_str(&with_none))?;
        assert!(matches!(
            err,
            CatalogError::RaisedBodyRequiresUnitSphere { .. }
        ));
        Ok(())
    }
}
