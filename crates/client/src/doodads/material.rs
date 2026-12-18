//! The doodad material (plan `docs/plans/2026-12-16-map-look.md` D-10): the bind group and
//! pipeline of `assets/shaders/doodad.wgsl`.
//!
//! # Responsibility
//! [`DoodadMaterial`] binds the [`DoodadParams`] uniform (0), the fog of war's look (1, the
//! terrain's [`FogOfWarParams`]), the sprite array and its sampler (2, 3), the terrain's fog
//! field and its sampler (4, 5) and the structure cover texture (6, read by the vertex
//! shader). Its pipeline reads the four mesh attributes of
//! [`super::build_doodad_mesh`]: anchor, texture coordinate, corner offset and sprite data.
//!
//! # How it fits
//! [`super::DoodadPlugin`] registers it without a prepass and without shadow casting; the
//! sprites are alpha-tested in the main pass (`AlphaMode::Mask`), so they need no sorting and
//! write depth.
//!
//! # Invariants
//! - [`DoodadParams`] matches `doodad.wgsl`'s `DoodadParams` byte for byte (std140).
//! - The fog flag is set only with a fog look, so a material without one never reads the field.

use super::{ATTRIBUTE_DOODAD_CORNER, ATTRIBUTE_DOODAD_DATA};
use crate::terrain::FogOfWarParams;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::mesh::MeshVertexBufferLayoutRef;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError,
};

/// The doodad shader's asset path.
pub const DOODAD_SHADER_PATH: &str = "shaders/doodad.wgsl";

/// [`DoodadParams::flags`] bit: the fog of war is on, read the fog field (D-10).
pub const DOODAD_FLAG_FOG_OF_WAR: u32 = 1;

/// The alpha test's threshold (D-10: `AlphaMode::Mask(0.5)`).
pub const DOODAD_ALPHA_CUTOFF: f32 = 0.5;

/// Perceptual roughness of every sprite: painted art, no highlight.
pub const DOODAD_ROUGHNESS: f32 = 0.9;

/// How far the lighting normal bends toward a sprite's sides and top (0 flat, 1 a hemisphere).
pub const DOODAD_NORMAL_BEND: f32 = 0.6;

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]
    use bevy::math::{Vec2, Vec4};
    use bevy::render::render_resource::ShaderType;

    /// The doodad uniform, `doodad.wgsl`'s `DoodadParams`.
    #[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
    pub struct DoodadParams {
        /// Map size in cells, `(width, height)`.
        pub map_size: Vec2,
        /// [`super::DOODAD_FLAG_FOG_OF_WAR`] or 0.
        pub flags: u32,
        /// [`super::DOODAD_ALPHA_CUTOFF`].
        pub alpha_cutoff: f32,
        /// `x` roughness ([`super::DOODAD_ROUGHNESS`]), `y` normal bend
        /// ([`super::DOODAD_NORMAL_BEND`]), `zw`
        /// unused.
        pub shading: Vec4,
    }
}

pub use gpu_layout::DoodadParams;

/// The material of a map's [`super::DoodadField`].
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct DoodadMaterial {
    /// Map size, flags and shading.
    #[uniform(0)]
    pub params: DoodadParams,
    /// The fog of war's look, read only under [`DOODAD_FLAG_FOG_OF_WAR`].
    #[uniform(1)]
    pub fog_of_war: FogOfWarParams,
    /// The sprite array (`Rgba8UnormSrgb`, one layer per sprite look).
    #[texture(2, dimension = "2d_array")]
    #[sampler(3)]
    pub sprites: Handle<Image>,
    /// The terrain's fog field (`R8Unorm`, one texel per cell).
    #[texture(4)]
    #[sampler(5)]
    pub fog_field: Handle<Image>,
    /// The structure cover (`R8Uint`, one texel per cell), read by the vertex shader.
    #[texture(6, sample_type = "u_int", visibility(vertex))]
    pub cover: Handle<Image>,
}

impl DoodadMaterial {
    /// The material of a `(width, height)`-cell map: fogged with `fog_of_war` when it is
    /// `Some`, drawing `sprites`, reading `fog_field` and `cover`.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "map sizes are far below f32's exact integer range"
    )]
    pub fn new(
        (width, height): (u32, u32),
        fog_of_war: Option<FogOfWarParams>,
        sprites: Handle<Image>,
        fog_field: Handle<Image>,
        cover: Handle<Image>,
    ) -> Self {
        Self {
            params: DoodadParams {
                map_size: Vec2::new(width as f32, height as f32),
                flags: if fog_of_war.is_some() {
                    DOODAD_FLAG_FOG_OF_WAR
                } else {
                    0
                },
                alpha_cutoff: DOODAD_ALPHA_CUTOFF,
                shading: Vec4::new(DOODAD_ROUGHNESS, DOODAD_NORMAL_BEND, 0.0, 0.0),
            },
            fog_of_war: fog_of_war.unwrap_or(FogOfWarParams::CLEAR),
            sprites,
            fog_field,
            cover,
        }
    }
}

impl Material for DoodadMaterial {
    fn vertex_shader() -> ShaderRef {
        DOODAD_SHADER_PATH.into()
    }

    fn fragment_shader() -> ShaderRef {
        DOODAD_SHADER_PATH.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(DOODAD_ALPHA_CUTOFF)
    }

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let vertex_layout = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            ATTRIBUTE_DOODAD_CORNER.at_shader_location(2),
            ATTRIBUTE_DOODAD_DATA.at_shader_location(3),
        ])?;
        descriptor.vertex.buffers = vec![vertex_layout];
        // Billboards are seen from the front only, but a mirrored quad winds the other way.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fog_flag_follows_the_look() {
        let h = Handle::<Image>::default;
        let fogged = DoodadMaterial::new((4, 6), Some(FogOfWarParams::CLEAR), h(), h(), h());
        assert_eq!(fogged.params.flags, DOODAD_FLAG_FOG_OF_WAR);
        assert_eq!(fogged.params.map_size, Vec2::new(4.0, 6.0));
        let clear = DoodadMaterial::new((4, 6), None, h(), h(), h());
        assert_eq!(clear.params.flags, 0);
        assert_eq!(clear.alpha_mode(), AlphaMode::Mask(DOODAD_ALPHA_CUTOFF));
    }

    #[test]
    fn the_uniform_is_std140_sized_like_the_shader_struct() {
        use bevy::render::render_resource::ShaderType;
        // vec2 + u32 + f32 = 16 bytes, then a vec4: 32 bytes.
        assert_eq!(DoodadParams::min_size().get(), 32);
    }
}
