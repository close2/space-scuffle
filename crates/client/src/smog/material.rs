//! Custom Bevy 3D Volumetric Material and GPU uniform packing for 3D Bubble-Driven Smog.
//!
//! # Architectural Responsibilities
//! This module binds CPU simulation state and 3D fluid grid textures into the GPU-visible
//! [`SmogVolumeMaterial`] pipeline. It packs active bubble positions, radii, and velocities
//! directly into [`SmogVolumeUniformGpu`] for analytical sub-voxel cavity carving and bow-wave
//! rim compression during volumetric raymarching.
//!
//! # Invariants
//! - [`SmogVolumeUniformGpu`] memory layout is strictly 608 bytes and 16-byte aligned matching `smog_volume.wgsl`.
//! - All fields are strictly finite; zero NaN or Inf values are committed to GPU uniform buffers.
//! - Front-face culling is specialized so back-faces rasterize each covered pixel exactly once whether the camera
//!   is inside or outside the volume bounding box.
//! - The volume sorts behind every other transparent mesh, so it never draws over a unit.

use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Face, ShaderRef};

/// Maximum number of active bubble spheres packed directly into the volumetric shader uniform
/// for sub-voxel spherical cavity carving and bow-wave compression.
pub const MAX_SMOG_SHADER_BUBBLES: usize = 16;

/// View-depth bias that makes the smog volume draw before every other transparent mesh.
///
/// Bevy sorts transparent meshes by the view depth of their origin, so one key stands for the whole
/// volume. Bubbles write no depth, so the shader cannot clip against them. Captures showed the
/// result: bubbles beyond the box centre were drawn first and smog from the whole ray landed on top
/// of them, while nearer bubbles stayed clean, with a sharp line between the two. Drawing smog first
/// keeps units readable at every depth, at the cost of smog never passing in front of a unit.
/// The value only has to exceed any camera distance, and it affects sorting alone.
pub const SMOG_SORT_BIAS: f32 = -1.0e6;

// The widest supported map is far below 4096 world units, even at the maximum zoom distance.
const _: () = assert!(SMOG_SORT_BIAS < -(crate::camera::MAX_CAMERA_DISTANCE + 4096.0));

/// Chooses which bubbles receive one of the fixed analytic cavity slots.
///
/// A scene can hold more units than slots. Every unit still clears the coarse fluid grid; a slot
/// only adds the sub-voxel cavity, so the slots go to the units nearest the view centre, where a
/// missing cavity is most visible.
// PERFORMANCE RATIONALE:
// Why: The shader tests each slot at every raymarch step, so raising the cap multiplies fragment
// cost, and sorting up to 400 sources each frame would allocate or reorder them.
// What: A fixed array keeps the nearest sources seen so far. Each offer scans at most 16 slots.
// Trade-off: Linear in slots per source, with no allocation and no change to the 608-byte uniform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CavitySlots {
    pos_radius: [Vec4; MAX_SMOG_SHADER_BUBBLES],
    vel_boost: [Vec4; MAX_SMOG_SHADER_BUBBLES],
    distance_sq: [f32; MAX_SMOG_SHADER_BUBBLES],
    len: usize,
}

impl Default for CavitySlots {
    fn default() -> Self {
        Self {
            pos_radius: [Vec4::ZERO; MAX_SMOG_SHADER_BUBBLES],
            vel_boost: [Vec4::ZERO; MAX_SMOG_SHADER_BUBBLES],
            distance_sq: [f32::INFINITY; MAX_SMOG_SHADER_BUBBLES],
            len: 0,
        }
    }
}

impl CavitySlots {
    /// Offers one bubble, evicting the farthest occupant when the slots are full.
    ///
    /// `distance_sq` is the squared world distance to the view centre. `pos_radius` is the world
    /// centre and radius, and `vel_boost` the velocity in world units per second and wake factor.
    pub fn offer(&mut self, distance_sq: f32, pos_radius: Vec4, vel_boost: Vec4) {
        let slot = if self.len < MAX_SMOG_SHADER_BUBBLES {
            self.len += 1;
            self.len - 1
        } else {
            let mut farthest = 0;
            for slot in 1..MAX_SMOG_SHADER_BUBBLES {
                if self.distance_sq[slot] > self.distance_sq[farthest] {
                    farthest = slot;
                }
            }
            if distance_sq >= self.distance_sq[farthest] {
                return;
            }
            farthest
        };
        self.distance_sq[slot] = distance_sq;
        self.pos_radius[slot] = pos_radius;
        self.vel_boost[slot] = vel_boost;
    }

    /// Number of occupied slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether no slot is occupied.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Slot contents for `SmogVolumeUniformGpu::bubble_pos_radius`.
    #[must_use]
    pub fn pos_radius(&self) -> [Vec4; MAX_SMOG_SHADER_BUBBLES] {
        self.pos_radius
    }

    /// Slot contents for `SmogVolumeUniformGpu::bubble_vel_boost`.
    #[must_use]
    pub fn vel_boost(&self) -> [Vec4; MAX_SMOG_SHADER_BUBBLES] {
        self.vel_boost
    }
}

/// Marker component identifying the 3D volumetric smog bounding box entity.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct SmogVolumeMarker;

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use super::MAX_SMOG_SHADER_BUBBLES;
    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    // PERFORMANCE RATIONALE:
    // Why: WebGPU uniform buffers require strict 16-byte alignment and std140 array stride rules.
    // What: 6 header Vec4 lanes (96B) + 16 bubble_pos_radius Vec4s (256B) + 16 bubble_vel_boost Vec4s (256B)
    // = 608 bytes total, with every field 16-byte aligned.
    // Trade-off: Fixed 16-bubble analytical sub-voxel array alongside arbitrary-bubble 3D texture grid.
    /// GPU uniform buffer struct matching `struct SmogVolumeUniform` in `assets/shaders/smog_volume.wgsl`.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable, ShaderType)]
    pub struct SmogVolumeUniformGpu {
        /// World-space minimum corner of the 3D smog volume (XYZ) + soft depth fade distance (W).
        pub volume_min: Vec4,
        /// World-space maximum corner of the 3D smog volume (XYZ) + global extinction scale (W).
        pub volume_max: Vec4,
        /// Light of smog that has one colour, linear (RGB), read while `control_params.w` is 2 + animation time in seconds (W).
        pub base_tint_time: Vec4,
        /// Warm scattering highlight tint (RGB) + Henyey-Greenstein phase anisotropy g (W).
        pub warm_tint_anisotropy: Vec4,
        /// Primary directional light direction (XYZ) + normalized light intensity (W).
        pub light_dir_intensity: Vec4,
        /// Control parameters: X = active bubble count, Y = bow-wave rim strength, Z = cavity strength,
        /// W = where the colour is from: 0 draws nothing, 1 the density texture, 2 `base_tint_time`.
        pub control_params: Vec4,
        /// XYZ = bubble world center, W = bubble radius (for up to 16 bubbles).
        pub bubble_pos_radius: [Vec4; MAX_SMOG_SHADER_BUBBLES],
        /// XYZ = bubble velocity vector, W = speed boost / wake intensity factor.
        pub bubble_vel_boost: [Vec4; MAX_SMOG_SHADER_BUBBLES],
    }
}
pub use gpu_layout::SmogVolumeUniformGpu;

impl Default for SmogVolumeUniformGpu {
    fn default() -> Self {
        Self {
            volume_min: Vec4::new(-6.5, 0.0, -4.5, 0.4),
            volume_max: Vec4::new(6.5, 4.0, 4.5, 1.15),
            base_tint_time: Vec4::new(0.28, 0.46, 0.68, 0.0),
            warm_tint_anisotropy: Vec4::new(0.95, 0.85, 0.70, 0.45),
            light_dir_intensity: Vec4::new(0.577, 0.577, 0.577, 1.0),
            control_params: Vec4::new(0.0, 1.25, 1.0, 1.0),
            bubble_pos_radius: [Vec4::ZERO; MAX_SMOG_SHADER_BUBBLES],
            bubble_vel_boost: [Vec4::ZERO; MAX_SMOG_SHADER_BUBBLES],
        }
    }
}

/// Custom Bevy 3D material implementing the volumetric raymarching smog pipeline.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct SmogVolumeMaterial {
    /// Volumetric uniform parameters and packed bubble sphere states.
    #[uniform(0)]
    pub uniform: SmogVolumeUniformGpu,
    /// 3D Texture carrying volumetric density and RGB chromatic tint.
    #[texture(1, dimension = "3d")]
    #[sampler(2)]
    pub density_texture: Handle<Image>,
    /// 3D Texture carrying 3D fluid velocity vector and vorticity magnitude.
    #[texture(3, dimension = "3d")]
    #[sampler(4)]
    pub velocity_texture: Handle<Image>,
    /// 3D Tileable Wispy Noise Texture (32x32x32 `Rgba8Unorm`, Repeat sampler) for O(1) filament detail.
    #[texture(5, dimension = "3d")]
    #[sampler(6)]
    pub noise_texture: Handle<Image>,
}

impl Material for SmogVolumeMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/smog_volume.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    /// Sorts the volume behind every other transparent mesh. See [`SMOG_SORT_BIAS`].
    fn depth_bias(&self) -> f32 {
        SMOG_SORT_BIAS
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialPipeline<Self>,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &bevy::render::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = Some(Face::Front);
        if let Some(depth_stencil) = descriptor.depth_stencil.as_mut() {
            depth_stencil.depth_write_enabled = false;
            depth_stencil.depth_compare = bevy::render::render_resource::CompareFunction::Always;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_smog_volume_uniform_gpu_size_and_alignment() {
        assert_eq!(
            size_of::<SmogVolumeUniformGpu>(),
            608,
            "SmogVolumeUniformGpu must be exactly 608 bytes"
        );
        assert_eq!(
            align_of::<SmogVolumeUniformGpu>(),
            16,
            "SmogVolumeUniformGpu must be 16-byte aligned"
        );
    }

    #[test]
    #[expect(
        clippy::cast_precision_loss,
        reason = "fluid grid indices and counts stay far below the range of f32 and i32"
    )]
    fn cavity_slots_keep_the_nearest_sources_in_any_offer_order() {
        for reversed in [false, true] {
            let mut slots = CavitySlots::default();
            let total = MAX_SMOG_SHADER_BUBBLES + 5;
            let offers: Vec<usize> = if reversed {
                (0..total).rev().collect()
            } else {
                (0..total).collect()
            };
            for index in offers {
                let distance = index as f32;
                slots.offer(distance, Vec4::splat(distance), Vec4::ZERO);
            }
            assert_eq!(slots.len(), MAX_SMOG_SHADER_BUBBLES);
            let mut kept: Vec<f32> = slots.pos_radius().iter().map(|slot| slot.x).collect();
            kept.sort_by(f32::total_cmp);
            let nearest: Vec<f32> = (0..MAX_SMOG_SHADER_BUBBLES).map(|i| i as f32).collect();
            assert_eq!(kept, nearest);
        }
    }

    #[test]
    fn cavity_slots_below_capacity_keep_every_source_and_zero_the_rest() {
        let mut slots = CavitySlots::default();
        assert!(slots.is_empty());
        slots.offer(4.0, Vec4::ONE, Vec4::ONE);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots.pos_radius()[0], Vec4::ONE);
        assert_eq!(slots.pos_radius()[1], Vec4::ZERO);
    }

    #[test]
    fn test_smog_volume_uniform_defaults() {
        let uniform = SmogVolumeUniformGpu::default();
        assert_eq!(uniform.volume_min, Vec4::new(-6.5, 0.0, -4.5, 0.4));
        assert_eq!(uniform.volume_max, Vec4::new(6.5, 4.0, 4.5, 1.15));
        assert_eq!(uniform.base_tint_time, Vec4::new(0.28, 0.46, 0.68, 0.0));
        assert_eq!(uniform.control_params.w, 1.0);
        assert_eq!(uniform.bubble_pos_radius.len(), MAX_SMOG_SHADER_BUBBLES);
        assert_eq!(uniform.bubble_vel_boost.len(), MAX_SMOG_SHADER_BUBBLES);
    }
}
