//! Whether the models can be drawn whole, so that no unit changes to a model that cannot.
//!
//! # Responsibility
//! - [`ModelsDrawable`] says it, from the renderer's own state: every model's mesh and material is
//!   on the GPU, and every pipeline that draws models and rings is built.
//! - A pipeline is only built once something is to be drawn with it. So while the units still wear
//!   the solid look, [`rehearse`] puts one model, its covered image and one ring into the world where
//!   no view reaches, and takes them away again when the answer is yes.
//!
//! # Why
//! The camera has a depth prepass, whose pipeline is built sooner than the one that lights a model.
//! A model drawn in between stands in the depth buffer alone and keeps the ground from being drawn
//! behind it: it is a black shape until its own pipeline is there.
//!
//! # Invariants
//! - The answer never goes back to no, so a unit changes over once.
//! - A client without a renderer has no [`ModelsDrawable`], and nothing to wait for.

use std::sync::atomic::{AtomicBool, Ordering};

use bevy::pbr::{MaterialPipeline, NotShadowCaster, PreparedMaterial};
use bevy::prelude::*;
use bevy::render::mesh::RenderMesh;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{CachedPipelineState, PipelineCache, PipelineDescriptor};
use bevy::render::view::NoFrustumCulling;
use bevy::render::Extract;

use super::material::{
    slot_scale, UnitModelMaterial, UnitRingMaterial, COVERED_DEFINITION, MOST_MODELS,
};
use super::UnitModels;

/// Where the rehearsal stands, in world units: far beside every map, outside every view.
const OFF_STAGE: Vec3 = Vec3::new(100_000.0, 0.0, 0.0);

/// Whether the renderer can draw the models whole. Extraction writes it, the main world reads it.
#[derive(Resource, Debug, Default)]
pub struct ModelsDrawable(AtomicBool);

impl ModelsDrawable {
    /// Whether the models can be drawn whole.
    #[must_use]
    pub fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Notes that they can.
    pub fn note(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Marker of what stands off stage until the models can be drawn.
#[derive(Component, Debug, Clone, Copy)]
pub struct Rehearsal;

/// Puts one model, its covered image and one ring off stage while their pipelines are missing, and
/// takes them away afterwards.
///
/// All models have one vertex layout and so share their pipelines. The last row of the instances is
/// never written, so what is rehearsed would show nothing even in view.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn rehearse(
    mut commands: Commands<'_, '_>,
    models: Res<'_, UnitModels>,
    drawable: Res<'_, ModelsDrawable>,
    rehearsal: Query<'_, '_, Entity, With<Rehearsal>>,
) {
    if drawable.get() {
        for entity in &rehearsal {
            commands.entity(entity).despawn();
        }
        return;
    }
    let Some(model) = models.models.values().next() else {
        return;
    };
    if !rehearsal.is_empty() {
        return;
    }
    let mut stage = |mesh: &Handle<Mesh>| {
        let place = Transform::from_translation(OFF_STAGE);
        commands
            .spawn((
                Mesh3d(mesh.clone()),
                place.with_scale(slot_scale(1.0, MOST_MODELS - 1)),
                NoFrustumCulling,
                Rehearsal,
            ))
            .id()
    };
    let (plain, covered) = (stage(&model.mesh), stage(&model.mesh));
    let ring = stage(&models.ring_mesh);
    commands
        .entity(plain)
        .insert(MeshMaterial3d(model.material.clone()));
    commands
        .entity(covered)
        .insert((MeshMaterial3d(model.covered.clone()), NotShadowCaster));
    commands
        .entity(ring)
        .insert((MeshMaterial3d(models.ring.clone()), NotShadowCaster));
}

/// What the renderer has made of the models so far.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct Prepared<'w> {
    meshes: Res<'w, RenderAssets<RenderMesh>>,
    materials: Res<'w, RenderAssets<PreparedMaterial<UnitModelMaterial>>>,
    rings: Res<'w, RenderAssets<PreparedMaterial<UnitRingMaterial>>>,
    model_pipeline: Res<'w, MaterialPipeline<UnitModelMaterial>>,
    ring_pipeline: Res<'w, MaterialPipeline<UnitRingMaterial>>,
    cache: Res<'w, PipelineCache>,
}

impl Prepared<'_> {
    /// Whether every mesh and material of `models` is on the GPU, a material with what it binds.
    fn holds(&self, models: &UnitModels) -> bool {
        self.meshes.get(&models.ring_mesh).is_some()
            && self.rings.get(&models.ring).is_some()
            && models.models.values().all(|model| {
                self.meshes.get(&model.mesh).is_some()
                    && self.materials.get(&model.material).is_some()
                    && self.materials.get(&model.covered).is_some()
            })
    }

    /// Whether the pipelines of a model, its covered image and a ring are asked for, and every one
    /// of their shaders is built. The prepass and the shadow maps ask for theirs in the same frame as the
    /// main pass, so none can be missing here unseen.
    fn builds(&self) -> bool {
        let (model, ring) = (
            &self.model_pipeline.vertex_shader,
            &self.ring_pipeline.vertex_shader,
        );
        let covered = COVERED_DEFINITION.into();
        let (mut plain_asked, mut covered_asked, mut ring_asked) = (false, false, false);
        for pipeline in self.cache.pipelines() {
            let PipelineDescriptor::RenderPipelineDescriptor(descriptor) = &pipeline.descriptor
            else {
                continue;
            };
            let shader = Some(&descriptor.vertex.shader);
            if shader == ring.as_ref() {
                ring_asked = true;
            } else if shader != model.as_ref() {
                continue;
            } else if descriptor.vertex.shader_defs.contains(&covered) {
                covered_asked = true;
            } else {
                plain_asked = true;
            }
            if !matches!(pipeline.state, CachedPipelineState::Ok(_)) {
                return false;
            }
        }
        plain_asked && covered_asked && ring_asked
    }
}

/// Notes in [`ModelsDrawable`] when the last frame left everything the models need in place.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn note_drawable(
    drawable: Extract<'_, '_, Res<'_, ModelsDrawable>>,
    models: Extract<'_, '_, Option<Res<'_, UnitModels>>>,
    prepared: Prepared<'_>,
) {
    let Some(models) = models.as_ref().filter(|_| !drawable.get()) else {
        return;
    };
    if prepared.holds(models) && prepared.builds() {
        drawable.note();
    }
}
