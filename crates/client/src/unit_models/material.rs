//! What draws the models and the rings at their feet: their materials and the buffer of what tells
//! one unit from the next.
//!
//! # Invariants
//! - Every unit of a kind shares one mesh and one material, and every ring one material, so each is
//!   one instanced draw. A unit's row in [`MODEL_INSTANCES_BUFFER`] is named by the scale of its
//!   transform ([`slot_scale`]), which the shaders undo.
//! - The buffer asset is created once and written in place each frame during extraction, as the
//!   flipbook clock's is ([`crate::flipbook_clock`]), so no prepared material holds a stale one.

use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::mesh::MeshVertexBufferLayoutRef;
use bevy::render::render_asset::{RenderAssetUsages, RenderAssets};
use bevy::render::render_resource::{
    AsBindGroup, BufferUsages, CompareFunction, Extent3d, Face, RenderPipelineDescriptor,
    ShaderRef, SpecializedMeshPipelineError, TextureDimension, TextureFormat,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::storage::{GpuShaderStorageBuffer, ShaderStorageBuffer};
use bevy::render::{Extract, ExtractSchedule, RenderApp};
use image::RgbaImage;

use super::drawable::{note_drawable, rehearse, ModelsDrawable, Rehearsal};
use super::file::{ATTRIBUTE_FINISH, ATTRIBUTE_JOINTS, ATTRIBUTE_PAINT, ATTRIBUTE_WEIGHTS};
use super::present::ModelInstances;
use super::UnitModels;
use crate::glass_shadow::GLASS_SHADOW_SORT_BIAS;
use crate::terrain::theme_gpu::{downsample_albedo_linear, generate_mip_chain};

/// Fixed id of the buffer of [`ModelInstanceGpu`] rows every model and ring binds.
pub const MODEL_INSTANCES_BUFFER: Handle<ShaderStorageBuffer> =
    Handle::weak_from_u128(0x57f1_3d0d_2026_1225_0de1_1057_a4ce_0001);
/// Models that can be worn at once: more units than a battle's pool holds.
pub const MOST_MODELS: usize = 2048;

/// Sort bias of the rings: over the glass shadows, below every bubble.
const RING_SORT_BIAS: f32 = GLASS_SHADOW_SORT_BIAS + 1000.0;

mod gpu_layout {
    //! Holds the `ShaderType` structs, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    /// One unit's row, as `struct ModelInstance` in `unit_model_instance.wgsl`.
    #[repr(C)]
    #[derive(
        Debug, Clone, Copy, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable, ShaderType,
    )]
    pub struct ModelInstanceGpu {
        /// The pose shown at share 0 and the one shown at share 1.
        pub poses: UVec2,
        /// Share of the second pose.
        pub share: f32,
        /// What the unit does: the bits of [`still_sign`](crate::bubble_look::still_sign), and
        /// [`SELECTED`](super::SELECTED).
        pub signs: u32,
        /// The owner's colour, linear RGB, and the share of the model that is drawn.
        pub owner: Vec4,
        /// The effects' tint of the body, linear RGB, and its share.
        pub tint: Vec4,
        /// Blink of a hull's hit, blink of a shield's, low health, each 0 to 1, and the progress
        /// of a cast or a change of mode, below 0 without one.
        pub state: Vec4,
    }

    /// The look of one model, as `struct ModelLook` in `unit_model.wgsl`.
    #[derive(Debug, Clone, Copy, Default, PartialEq, ShaderType)]
    pub struct ModelLookGpu {
        /// Exposure factor, saturation, light of its own, joints of a pose.
        pub grade: Vec4,
        /// Strength and exponent of the owner's rim, radii of the bubble that a metre takes, 0.
        pub rim: Vec4,
    }

    /// The look of the rings, as `struct RingLook` in `unit_ring.wgsl`, in radii.
    #[derive(Debug, Clone, Copy, Default, PartialEq, ShaderType)]
    pub struct RingLookGpu {
        /// Radius and width of the line, its least width in pixels, length of the nose.
        pub line: Vec4,
        /// Opacity of the fill, darkness at the feet, 0, 0.
        pub body: Vec4,
    }
}
pub use gpu_layout::{ModelInstanceGpu, ModelLookGpu, RingLookGpu};

/// Shader definition of the pipeline that draws what the terrain covers.
pub const COVERED_DEFINITION: &str = "COVERED";

/// Bit of [`ModelInstanceGpu::signs`]: the viewer has selected the unit.
pub const SELECTED: u32 = 1 << 16;

/// Scale of the transform of a model or ring in row `slot`, `size` across.
///
/// Its height is `slot + 1` times its width, which the shaders divide by: a transform is what every
/// instance of a batch has of its own, and the bubble's transform above it scales evenly.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "a slot is below MOST_MODELS, exact in f32"
)]
pub fn slot_scale(size: f32, slot: usize) -> Vec3 {
    Vec3::new(size, size * (slot + 1) as f32, size)
}

/// The material of one model.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(ModelKey)]
pub struct UnitModelMaterial {
    /// Its grading.
    #[uniform(0)]
    pub look: ModelLookGpu,
    /// The rows of the units.
    #[storage(1, read_only)]
    pub instances: Handle<ShaderStorageBuffer>,
    /// The joint matrices of its poses.
    #[storage(2, read_only)]
    pub poses: Handle<ShaderStorageBuffer>,
    /// Its painted colours.
    #[texture(3)]
    #[sampler(4)]
    pub atlas: Handle<Image>,
    /// Whether it draws the part the terrain covers, faintly, instead of the part in view.
    pub covered: bool,
    /// The still looks' cues, always [`STILL_LOOKS_BUFFER`](crate::bubble_look::STILL_LOOKS_BUFFER): how a hit tears the hull.
    #[storage(5, read_only)]
    pub cues: Handle<ShaderStorageBuffer>,
}

/// What the pipeline of a [`UnitModelMaterial`] depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModelKey {
    covered: bool,
}

impl From<&UnitModelMaterial> for ModelKey {
    fn from(material: &UnitModelMaterial) -> Self {
        Self {
            covered: material.covered,
        }
    }
}

impl Material for UnitModelMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/unit_model.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/unit_model.wgsl".into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/unit_model.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        if self.covered {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        }
    }

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let mut lanes = vec![
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            ATTRIBUTE_JOINTS.at_shader_location(5),
            ATTRIBUTE_WEIGHTS.at_shader_location(6),
        ];
        // The shadow maps' stage reads the shape alone.
        if !descriptor
            .vertex
            .shader_defs
            .contains(&"PREPASS_PIPELINE".into())
        {
            lanes.extend([
                Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
                Mesh::ATTRIBUTE_UV_0.at_shader_location(2),
                ATTRIBUTE_PAINT.at_shader_location(3),
                ATTRIBUTE_FINISH.at_shader_location(4),
            ]);
        }
        descriptor.vertex.buffers = vec![layout.0.get_layout(&lanes)?];
        // The sources are open shells drawn from both sides.
        descriptor.primitive.cull_mode = None::<Face>;
        if key.bind_group_data.covered {
            descriptor
                .vertex
                .shader_defs
                .push(COVERED_DEFINITION.into());
            if let Some(fragment) = &mut descriptor.fragment {
                fragment.shader_defs.push(COVERED_DEFINITION.into());
            }
            if let Some(depth_stencil) = &mut descriptor.depth_stencil {
                // The depth buffer is reversed: a smaller depth is farther away.
                depth_stencil.depth_compare = CompareFunction::Less;
            }
        }
        Ok(())
    }
}

/// The material every ring shares.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct UnitRingMaterial {
    /// The rings' look.
    #[uniform(0)]
    pub look: RingLookGpu,
    /// The rows of the units.
    #[storage(1, read_only)]
    pub instances: Handle<ShaderStorageBuffer>,
    /// The still looks' cues, always [`STILL_LOOKS_BUFFER`](crate::bubble_look::STILL_LOOKS_BUFFER): how a channel is drawn.
    #[storage(2, read_only)]
    pub cues: Handle<ShaderStorageBuffer>,
    /// The shared clock, always [`FLIPBOOK_CLOCK_BUFFER`](crate::flipbook_clock::FLIPBOOK_CLOCK_BUFFER), which the channel's arcs turn by.
    #[storage(3, read_only)]
    pub clock: Handle<ShaderStorageBuffer>,
}

impl Material for UnitRingMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/unit_ring.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/unit_ring.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn depth_bias(&self) -> f32 {
        RING_SORT_BIAS
    }

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let position = Mesh::ATTRIBUTE_POSITION.at_shader_location(0);
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[position])?];
        Ok(())
    }
}

/// `atlas` with its mip chain, as sRGB.
#[must_use]
pub fn atlas_image(atlas: RgbaImage) -> Image {
    let (width, height) = atlas.dimensions();
    let levels = width.max(height).max(1).ilog2() + 1;
    let data: Vec<u8> = generate_mip_chain(atlas, levels, downsample_albedo_linear)
        .into_iter()
        .flat_map(RgbaImage::into_raw)
        .collect();
    let mut image = Image {
        data,
        ..Image::default()
    };
    image.texture_descriptor.size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    image.texture_descriptor.dimension = TextureDimension::D2;
    image.texture_descriptor.format = TextureFormat::Rgba8UnormSrgb;
    image.texture_descriptor.mip_level_count = levels;
    image.sampler = bevy::image::ImageSampler::linear();
    image.asset_usage = RenderAssetUsages::RENDER_WORLD;
    image
}

/// The buffer of rows, all zero, writable in place.
fn instances_asset() -> ShaderStorageBuffer {
    let mut buffer = ShaderStorageBuffer::with_size(
        MOST_MODELS * size_of::<ModelInstanceGpu>(),
        RenderAssetUsages::RENDER_WORLD,
    );
    buffer.buffer_description.label = Some("unit_model_instances");
    buffer.buffer_description.usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;
    buffer
}

/// Writes the rows in use into [`MODEL_INSTANCES_BUFFER`].
// PERFORMANCE RATIONALE:
// Why: A changed `ShaderStorageBuffer` asset is a new GPU buffer, and every material bound to the
// old one would have to be prepared again, each frame.
// What: Extraction writes the rows straight into the existing buffer, 80 bytes a model.
// Trade-off: The asset's own copy stays zero and does not describe the GPU buffer.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn upload_instances(
    instances: Extract<'_, '_, Res<'_, ModelInstances>>,
    buffers: Res<'_, RenderAssets<GpuShaderStorageBuffer>>,
    queue: Res<'_, RenderQueue>,
) {
    if instances.rows().is_empty() {
        return;
    }
    if let Some(gpu) = buffers.get(MODEL_INSTANCES_BUFFER.id()) {
        queue.write_buffer(&gpu.buffer, 0, bytemuck::cast_slice(instances.rows()));
    }
}

/// Registers the two materials, the buffer of rows with its upload, and the wait for the renderer.
pub struct UnitModelMaterialPlugin;

impl Plugin for UnitModelMaterialPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MaterialPlugin::<UnitModelMaterial>::default(),
            MaterialPlugin::<UnitRingMaterial>::default(),
        ));
        if let Some(mut buffers) = app
            .world_mut()
            .get_resource_mut::<Assets<ShaderStorageBuffer>>()
        {
            buffers.insert(MODEL_INSTANCES_BUFFER.id(), instances_asset());
        }
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(ExtractSchedule, (upload_instances, note_drawable));
            app.init_resource::<ModelsDrawable>().add_systems(
                Update,
                rehearse.run_if(
                    resource_exists::<UnitModels>
                        .and(resource_added::<UnitModels>.or(any_with_component::<Rehearsal>)),
                ),
            );
        }
    }
}
