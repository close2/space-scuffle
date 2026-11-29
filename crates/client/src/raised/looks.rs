//! Client-side lookup table of raised-body presentation specs indexed by [`UnitTypeId`].
//!
//! # Responsibility
//! Owns [`RaisedLook`], [`PillarLookF32`], [`MuzzleLookF32`] and the Bevy resource
//! [`RaisedLooks`], converting each archetype's optional [`sim_core::catalog::RaisedBody`] from
//! fixed-point [`SimScalar`](sim_types::SimScalar) into `f32` and precomputing the derived pillar
//! and proxy bounds (plan `2026-11-28-raised-bubble-mist-pillar` D-2, D-10).
//!
//! # How it fits
//! Built once from the loaded unit catalog at startup (and refreshed if [`CatalogResource`]
//! changes, or inside [`BattleSession`](crate::battle_pipeline::session::BattleSession) on session
//! prepare). Presentation systems query `Option<Res<RaisedLooks>>` and perform a single slice
//! lookup by `UnitTypeId` without ever naming a unit identity (charter §3.3, C5).
//!
//! # Invariants
//! - Dense `Vec<Option<RaisedLook>>` indexed by `usize::from(unit_type.0)`.
//! - All fields are finite `f32` values converted from validated catalog [`RaisedBody`] specs.
//! - Zero allocations on lookup.

use bevy::prelude::*;
use sim_core::catalog::{MuzzleLook, PillarLook, RaisedBody, UnitCatalog};
use sim_types::UnitTypeId;

use crate::CatalogResource;

/// Radial padding added around pillar and ground-sheet proxy meshes, in world units (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-10).
const PROXY_PADDING: f32 = 0.3;

/// Mist pillar appearance and motion parameters in `f32` world units and seconds (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-1, D-2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillarLookF32 {
    /// Pillar radius directly beneath the bubble, in world units.
    pub top_radius: f32,
    /// Pillar radius where the column meets the ground, in world units.
    pub foot_radius: f32,
    /// Ground sheet radius as a multiple of [`Self::foot_radius`].
    pub spread: f32,
    /// Downward mist scroll speed, in world units per second.
    pub flow_speed: f32,
    /// Mist extinction density scale.
    pub density: f32,
    /// Analytic 3D noise frequency, in noise cells per world unit.
    pub noise_scale: f32,
    /// Time constant by which the pillar foot trails horizontal velocity, in seconds.
    pub lean_seconds: f32,
    /// Maximum horizontal trail of the pillar foot, in world units.
    pub lean_limit: f32,
    /// Speed at which a foot-hit ripple travels up the column, in world units per second.
    pub ripple_speed: f32,
}

impl From<PillarLook> for PillarLookF32 {
    fn from(value: PillarLook) -> Self {
        Self {
            top_radius: value.top_radius.to_f32(),
            foot_radius: value.foot_radius.to_f32(),
            spread: value.spread.to_f32(),
            flow_speed: value.flow_speed.to_f32(),
            density: value.density.to_f32(),
            noise_scale: value.noise_scale.to_f32(),
            lean_seconds: value.lean_seconds.to_f32(),
            lean_limit: value.lean_limit.to_f32(),
            ripple_speed: value.ripple_speed.to_f32(),
        }
    }
}

/// Raised-shooter muzzle offset from the bubble's centre, in multiples of `drawn_radius` (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-1, D-13).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MuzzleLookF32 {
    /// Downward offset from the bubble's centre as a multiple of `drawn_radius`.
    pub drop: f32,
    /// Forward offset towards the target as a multiple of `drawn_radius`.
    pub reach: f32,
}

impl From<MuzzleLook> for MuzzleLookF32 {
    fn from(value: MuzzleLook) -> Self {
        Self {
            drop: value.drop.to_f32(),
            reach: value.reach.to_f32(),
        }
    }
}

/// Pre-converted presentation look and derived proxy bounds for one raised unit archetype (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-2, D-10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaisedLook {
    /// Bubble centre height above the smoothed body ground, in world units.
    pub hover_height: f32,
    /// Half-width of the smooth ramp over which the body glides across a cliff edge, in world
    /// units.
    pub glide_radius: f32,
    /// Drawn sphere radius of the archetype, in world units.
    pub drawn_radius: f32,
    /// Ground sheet outer radius (`foot_radius * spread`), in world units.
    pub sheet_radius: f32,
    /// Bounding cylinder radius for the column proxy (`max(top_radius, foot_radius) + lean_limit + 0.3`),
    /// in world units (D-10).
    pub column_proxy_radius: f32,
    /// Bounding cylinder radius for the ground-sheet proxy (`sheet_radius + lean_limit + 0.3`),
    /// in world units (D-10).
    pub sheet_proxy_radius: f32,
    /// Mist pillar geometry, scroll, lean and ripple parameters.
    pub pillar: PillarLookF32,
    /// Raised-shooter muzzle offset from the bubble's centre.
    pub muzzle: MuzzleLookF32,
}

impl RaisedLook {
    /// Converts a validated catalog [`RaisedBody`] and its archetype's `drawn_radius` (world
    /// units) into client `f32` values and derived proxy bounds.
    #[must_use]
    pub fn from_body(body: RaisedBody, drawn_radius: f32) -> Self {
        let pillar = PillarLookF32::from(body.pillar);
        let sheet_radius = pillar.foot_radius * pillar.spread;
        let column_proxy_radius =
            pillar.top_radius.max(pillar.foot_radius) + pillar.lean_limit + PROXY_PADDING;
        let sheet_proxy_radius = sheet_radius + pillar.lean_limit + PROXY_PADDING;
        Self {
            hover_height: body.hover_height.to_f32(),
            glide_radius: body.glide_radius.to_f32(),
            drawn_radius,
            sheet_radius,
            column_proxy_radius,
            sheet_proxy_radius,
            pillar,
            muzzle: MuzzleLookF32::from(body.muzzle),
        }
    }
}

/// Dense [`UnitTypeId`]-indexed table of [`RaisedLook`] entries for the active unit catalog (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-2).
// PERFORMANCE RATIONALE:
// Why: Indicators, snapshot lifting, picking and effects check whether a record is raised on hot
//      paths; a hash lookup per unit would add hashing overhead and non-contiguous memory access.
// What: A dense `Vec<Option<RaisedLook>>` indexed directly by `usize::from(unit_type.0)`.
// Trade-off: Allocates a few dozen `Option<RaisedLook>` slots proportional to the highest
//      `UnitTypeId` in the catalog, built once per session.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct RaisedLooks {
    by_type: Vec<Option<RaisedLook>>,
}

impl RaisedLooks {
    /// Builds the lookup table from explicit `(UnitTypeId, RaisedLook)` pairs.
    #[must_use]
    pub fn from_entries(entries: impl IntoIterator<Item = (UnitTypeId, RaisedLook)>) -> Self {
        let mut by_type = Vec::new();
        for (unit_type, look) in entries {
            let index = usize::from(unit_type.0);
            if by_type.len() <= index {
                by_type.resize(index + 1, None);
            }
            by_type[index] = Some(look);
        }
        Self { by_type }
    }

    /// Builds the lookup table once from `catalog`.
    #[must_use]
    pub fn from_catalog(catalog: &UnitCatalog) -> Self {
        Self::from_entries(catalog.archetypes().filter_map(|archetype| {
            archetype.raised_body.map(|body| {
                (
                    archetype.unit_type_id,
                    RaisedLook::from_body(body, archetype.drawn_radius().to_f32()),
                )
            })
        }))
    }

    /// Returns the raised look for `unit_type`, or `None` if the archetype is not drawn raised.
    #[must_use]
    pub fn get(&self, unit_type: UnitTypeId) -> Option<RaisedLook> {
        self.by_type
            .get(usize::from(unit_type.0))
            .copied()
            .flatten()
    }

    /// Returns `true` if `unit_type` is drawn raised on a mist pillar.
    #[must_use]
    pub fn is_raised(&self, unit_type: UnitTypeId) -> bool {
        self.get(unit_type).is_some()
    }

    /// Returns `true` if no archetype in the table has a raised look.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_type.iter().all(Option::is_none)
    }
}

/// Rebuilds [`RaisedLooks`] from [`CatalogResource`] at startup and whenever the catalog changes.
pub fn sync_raised_looks(
    catalog: Option<Res<'_, CatalogResource>>,
    mut looks: ResMut<'_, RaisedLooks>,
) {
    let Some(catalog) = catalog else {
        return;
    };
    *looks = RaisedLooks::from_catalog(&catalog.0);
}
