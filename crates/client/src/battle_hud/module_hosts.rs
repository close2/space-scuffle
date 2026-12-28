//! The marks under the buildings that could take the module being placed.
//!
//! # Responsibility
//! Owns [`ModuleHostMarkers`] and a pool of quads. While a [`CommandMode::Place`] is armed for a
//! structure that adds production lines ([`sim_types::ExtraLinesSpec`]), one quad lies under each
//! standing structure of the viewer's that it serves and that has no such module.
//!
//! # How it fits
//! Runs in `BattleSet::Present`. Finished modules say what they serve in the viewer's
//! [`PlayerView::module_links`](sim_types::PlayerView::module_links); one still being built is
//! taken to hold the oldest free building it touches, which is the one the simulation gives it.
//! Whether a site touches such a building is judged by the placement preview, not here.
//!
//! # Invariants
//! - Only the viewer's own structures are read and marked.
//! - The list is written anew only when the module or the tick changes.
//! - The pool and the lists grow and never shrink, so a steady state spawns and allocates nothing.

use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use sim_core::{Entity as SimEntity, SimWorld};
use sim_map::PlacedStructure;
use sim_types::{EntityId, PlayerId, PlayerView, UnitTypeId};

use super::model::HudModel;
use super::placement::{PlacementGhostAssets, GHOST_GROUND_CLEARANCE};
use crate::battle_input::command_mode::{site_center, CommandMode};
use crate::battle_pipeline::session::BattleSession;

/// Linear RGBA of a mark under a building that could take the module.
const HOST_COLOR: Color = Color::srgba(1.0, 0.72, 0.16, 0.5);

/// How much wider and deeper than its building a mark is, in cells, so that it shows around it.
const RIM_CELLS: f32 = 1.0;

/// The buildings marked while a module is being placed.
#[derive(Resource, Debug, Default)]
pub struct ModuleHostMarkers {
    /// The marked structures, in entity order. Mark `i` of the pool shows entry `i`.
    pub hosts: Vec<EntityId>,
    /// The structures that have a module already.
    taken: Vec<EntityId>,
    /// The module and tick `hosts` was written for.
    written: Option<(UnitTypeId, u32)>,
    /// Marks spawned so far.
    pub pool: usize,
    /// The marks' material, made on first use.
    material: Option<Handle<StandardMaterial>>,
}

/// A pooled mark, by its index into [`ModuleHostMarkers::hosts`].
#[derive(Component, Debug, Clone, Copy)]
#[require(NotShadowCaster)]
pub struct ModuleHostMarker(pub usize);

impl ModuleHostMarkers {
    /// The lists' storage, as `(name, address, capacity in elements)`, for the steady-state
    /// tests. Not part of the marks' interface.
    #[doc(hidden)]
    #[must_use]
    pub fn retained_buffers(&self) -> [(&'static str, usize, usize); 2] {
        [
            (
                "module_hosts",
                self.hosts.as_ptr().addr(),
                self.hosts.capacity(),
            ),
            (
                "module_hosts.taken",
                self.taken.as_ptr().addr(),
                self.taken.capacity(),
            ),
        ]
    }

    /// Refills `hosts` with `viewer`'s structures that a module serving `serves` could take.
    fn collect(
        &mut self,
        world: &SimWorld,
        view: &PlayerView,
        viewer: PlayerId,
        serves: &[String],
    ) {
        let own = |entity: &&SimEntity| entity.owner == viewer && entity.is_alive();
        let is_host = |entity: &&SimEntity| {
            own(entity)
                && world
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|archetype| serves.contains(&archetype.slug))
        };
        self.taken.clear();
        self.taken
            .extend(view.module_links.iter().filter_map(|link| link.serves));
        let is_unfinished_module = |entity: &&SimEntity| {
            own(entity)
                && !entity.is_completed
                && world
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|archetype| archetype.capabilities.extra_lines.is_some())
        };
        let sites = world.map.structures();
        for module in world.entities.values().filter(is_unfinished_module) {
            let Some(site) = sites.get(&module.id) else {
                continue;
            };
            let partner = world.entities.values().filter(is_host).find(|host| {
                !self.taken.contains(&host.id)
                    && sites.get(&host.id).is_some_and(|other| touch(site, other))
            });
            self.taken.extend(partner.map(|host| host.id));
        }
        self.hosts.clear();
        let free = world.entities.values().filter(is_host).map(|host| host.id);
        self.hosts
            .extend(free.filter(|id| !self.taken.contains(id)));
    }
}

/// Whether the footprints of `a` and `b` share a stretch of edge.
fn touch(a: &PlacedStructure, b: &PlacedStructure) -> bool {
    let across = |s: &PlacedStructure| (s.top_left.0, s.top_left.0 + u32::from(s.width));
    let along = |s: &PlacedStructure| (s.top_left.1, s.top_left.1 + u32::from(s.height));
    let meet = |p: (u32, u32), q: (u32, u32)| p.1 == q.0 || q.1 == p.0;
    let overlap = |p: (u32, u32), q: (u32, u32)| p.0 < q.1 && q.0 < p.1;
    meet(across(a), across(b)) && overlap(along(a), along(b))
        || meet(along(a), along(b)) && overlap(across(a), across(b))
}

/// Where the mark of the structure `host` lies and how large it is.
fn placed(world: &SimWorld, host: EntityId) -> Option<Transform> {
    let site = world.map.structures().get(&host)?;
    let entity = world.entities.get(&host)?;
    let archetype = world.catalog.get(entity.unit_type_id).ok()?;
    let center = site_center(world, archetype, site.top_left)?;
    let scale = Vec3::new(
        f32::from(site.width) + RIM_CELLS,
        1.0,
        f32::from(site.height) + RIM_CELLS,
    );
    // Under the ghost of the site, where the two meet.
    let above = Vec3::Y * (GHOST_GROUND_CLEARANCE * 0.5);
    Some(Transform::from_translation(center + above).with_scale(scale))
}

/// Puts one mark under each building that could take the module being placed, and hides the rest
/// of the pool.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn update_module_hosts(
    mut commands: Commands<'_, '_>,
    session: Res<'_, BattleSession>,
    model: Res<'_, HudModel>,
    mode: Res<'_, CommandMode>,
    assets: Option<Res<'_, PlacementGhostAssets>>,
    mut markers: ResMut<'_, ModuleHostMarkers>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    mut pool: Query<'_, '_, (&ModuleHostMarker, &mut Transform, &mut Visibility)>,
) {
    let markers = &mut *markers;
    let placing = session.world().and_then(|world| {
        let CommandMode::Place(structure) = *mode else {
            return None;
        };
        let spec = world.catalog.get(structure).ok()?;
        let spec = spec.capabilities.extra_lines.as_ref()?;
        Some((world, model.viewer?, structure, spec))
    });
    if let Some((world, viewer, structure, spec)) = placing {
        let key = Some((structure, world.current_tick));
        if markers.written != key {
            markers.written = key;
            markers.collect(world, &model.view, viewer, &spec.serves);
        }
    } else {
        markers.written = None;
        markers.hosts.clear();
    }
    let world = session.world();
    for (marker, mut transform, mut visibility) in &mut pool {
        let shown = markers
            .hosts
            .get(marker.0)
            .and_then(|&host| placed(world?, host));
        let wanted = if let Some(wanted) = shown {
            transform.set_if_neq(wanted);
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(wanted);
    }
    let (Some(world), Some(assets)) = (world, assets) else {
        return;
    };
    for (index, &host) in markers.hosts.iter().enumerate().skip(markers.pool) {
        let Some(transform) = placed(world, host) else {
            continue;
        };
        let material = markers.material.get_or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: HOST_COLOR,
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            })
        });
        commands.spawn((
            ModuleHostMarker(index),
            Mesh3d(assets.mesh.clone()),
            MeshMaterial3d(material.clone()),
            transform,
        ));
    }
    markers.pool = markers.pool.max(markers.hosts.len());
}
