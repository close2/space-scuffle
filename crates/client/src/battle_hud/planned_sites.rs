//! The markers of structures that are ordered and not begun.
//!
//! # Responsibility
//! Owns [`PlannedSiteMarkers`] and a pool of quads, one on each site where an order of the
//! viewer's raises a structure, a building order or a cast that lays one, from the order until
//! its foundation is laid or the order ends. A marker looks as the placement ghost does on a site
//! the player may use.
//!
//! # How it fits
//! Reads [`PlayerView::planned_sites`](sim_types::PlayerView::planned_sites), which the simulation
//! derives from the order queues of the viewer's own units, so every way an order ends removes its
//! marker with no bookkeeping here; and the commands still waiting for their tick, so an order
//! given while the match is paused is marked at once. It runs in `BattleSet::Present`.
//!
//! # Invariants
//! - Only the viewer's own orders are marked.
//! - Two orders for one structure on one site have one marker.
//! - The pool grows to the most sites ever marked at once and never shrinks, so a steady state
//!   spawns and allocates nothing.

use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use sim_types::{BuildSite, PlayerId};

use super::model::HudModel;
use super::placement::{PlacementGhostAssets, GHOST_GROUND_CLEARANCE};
use crate::battle_input::command_mode::{footprint, site_center};
use crate::battle_pipeline::session::BattleSession;

/// The sites marked, and the size of the pool that marks them.
#[derive(Resource, Debug, Default)]
pub struct PlannedSiteMarkers {
    /// Each marked site once, in no meaningful order. Marker `i` of the pool shows entry `i`.
    pub sites: Vec<BuildSite>,
    /// Markers spawned so far.
    pub pool: usize,
}

/// A pooled marker, by its index into [`PlannedSiteMarkers::sites`].
#[derive(Component, Debug, Clone, Copy)]
#[require(NotShadowCaster)]
pub struct PlannedSiteMarker(pub usize);

impl PlannedSiteMarkers {
    /// The list's storage, as `(name, address, capacity in elements)`, for the steady-state
    /// tests. Not part of the markers' interface.
    #[doc(hidden)]
    #[must_use]
    pub fn retained_buffer(&self) -> (&'static str, usize, usize) {
        (
            "planned_sites",
            self.sites.as_ptr().addr(),
            self.sites.capacity(),
        )
    }

    /// Refills `sites` with those of `viewer`'s orders that raise a structure: the published
    /// ones, then those still waiting for their tick.
    fn collect(&mut self, session: &BattleSession, model: &HudModel, viewer: PlayerId) {
        let published = model.view.planned_sites.iter().map(|planned| planned.site);
        let world = session.world();
        let pending = session
            .commands
            .pending_commands()
            .filter(|(_, command)| command.player_id == viewer)
            .filter_map(|(_, command)| {
                // A waiting command names only units that would take it, all for one site.
                command
                    .entities
                    .iter()
                    .find_map(|&unit| world?.planned_site(unit, &command.order))
            });
        for site in published.chain(pending) {
            if !self.sites.contains(&site) {
                self.sites.push(site);
            }
        }
    }
}

/// Where the marker of `site` lies and how large it is, or `None` if the catalog has no such
/// structure.
fn placed(session: &BattleSession, site: BuildSite) -> Option<Transform> {
    let world = session.world()?;
    let archetype = world.catalog.get(site.structure).ok()?;
    let center = site_center(world, archetype, (site.cell_x, site.cell_y))?;
    let (width, height) = footprint(archetype)?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "a footprint is a few cells across"
    )]
    let scale = Vec3::new(width as f32, 1.0, height as f32);
    Some(Transform::from_translation(center + Vec3::Y * GHOST_GROUND_CLEARANCE).with_scale(scale))
}

/// Puts one marker on each planned site of the viewer's and hides the rest of the pool.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn update_planned_sites(
    mut commands: Commands<'_, '_>,
    session: Res<'_, BattleSession>,
    model: Res<'_, HudModel>,
    assets: Res<'_, PlacementGhostAssets>,
    mut markers: ResMut<'_, PlannedSiteMarkers>,
    mut pool: Query<'_, '_, (&PlannedSiteMarker, &mut Transform, &mut Visibility)>,
) {
    let markers = &mut *markers;
    markers.sites.clear();
    if let Some(viewer) = model.viewer {
        markers.collect(&session, &model, viewer);
    }
    for (marker, mut transform, mut visibility) in &mut pool {
        let shown = markers
            .sites
            .get(marker.0)
            .and_then(|&site| placed(&session, site));
        let wanted = if let Some(wanted) = shown {
            transform.set_if_neq(wanted);
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(wanted);
    }
    for (index, &site) in markers.sites.iter().enumerate().skip(markers.pool) {
        let Some(transform) = placed(&session, site) else {
            continue;
        };
        commands.spawn((
            PlannedSiteMarker(index),
            Mesh3d(assets.mesh.clone()),
            MeshMaterial3d(assets.legal.clone()),
            transform,
        ));
    }
    markers.pool = markers.pool.max(markers.sites.len());
}
