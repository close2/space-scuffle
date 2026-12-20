//! The Lab inspector's unit portrait: one frame of an admitted atlas, copied on the GPU.
//!
//! Atlas texture arrays live only in the render world ([`crate::media::texture_array`], B-388),
//! so the portrait cannot be a CPU image of the atlas strip. Instead the client keeps one small
//! portrait image, as large as the largest admitted frame
//! ([`crate::FlipbookRegistry::largest_frame`]), and each frame the inspector names the atlas and
//! layer it shows ([`LabPortrait::show`]). The render world copies that layer into the portrait's
//! top-left corner ([`copy_portrait_frame`]) before any pass draws, and egui draws the corner the
//! frame fills. The copy runs only when the request changes, so a still portrait costs nothing.
//!
//! A texture copy needs equal formats, and atlases come as RGBA8 (decoded from a PNG master) or
//! as BC7 (uploaded from a KTX2 GPU file, plan `2026-12-16-flipbook-media-memory.md` WP2), so the
//! portrait holds one image per atlas format in use ([`LabPortrait::with_formats`]); a frame is
//! copied into the image of its atlas's format, block for block, without decoding. egui samples
//! either kind alike.
//!
//! Invariants: each portrait image is never larger than one frame of the largest atlas (rounded
//! up to whole 4×4 blocks for a compressed format), a request names a layer that exists in its
//! atlas, a frame that fits the portrait and a portrait image of the atlas's format (checked
//! again in the render world before copying), and nothing outside this module writes the
//! portrait.

use crate::bubble_shader::AtlasSource;
use bevy::prelude::*;
use bevy::render::{
    render_asset::{RenderAssetUsages, RenderAssets},
    render_resource::{
        CommandEncoderDescriptor, Extent3d, ImageCopyTexture, Origin3d, TextureAspect,
        TextureDimension, TextureFormat, TextureUsages,
    },
    renderer::{RenderDevice, RenderQueue},
    texture::GpuImage,
    Extract, ExtractSchedule, Render, RenderApp, RenderSet,
};

/// The Lab portrait: one image per atlas format, each the size of the largest admitted frame,
/// and the frame it should show.
#[derive(Resource, Debug, Clone)]
pub struct LabPortrait {
    /// The portrait image of each format, the first being [`Self::image`].
    images: Vec<(TextureFormat, Handle<Image>)>,
    size: UVec2,
    request: Option<PortraitCopy>,
}

/// One copy of an atlas layer into the portrait's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortraitCopy {
    /// The atlas texture array copied from.
    pub atlas: AssetId<Image>,
    /// The portrait image copied into.
    pub portrait: AssetId<Image>,
    /// Array layer (atlas frame index) copied.
    pub layer: u32,
    /// Frame size in texels (width, height): the copied region.
    pub frame: UVec2,
}

/// Why [`LabPortrait::show`] cannot show a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PortraitError {
    /// The atlas has no such layer.
    #[error("atlas layer {layer} is past its {layers} layers")]
    NoSuchLayer {
        /// The requested layer.
        layer: u32,
        /// The atlas's layer count.
        layers: u32,
    },
    /// The atlas's frame is larger than the portrait, which was sized before it was admitted.
    #[error("atlas frame {frame} is larger than the {portrait} portrait")]
    FrameTooLarge {
        /// The atlas's frame size in texels.
        frame: UVec2,
        /// The portrait's size in texels.
        portrait: UVec2,
    },
    /// The portrait has no image of the atlas's texel format, which was not in use when it was
    /// made.
    #[error("the portrait has no {format:?} image")]
    NoImageOfFormat {
        /// The atlas's format.
        format: TextureFormat,
    },
}

impl LabPortrait {
    /// Adds a transparent RGBA8 portrait image of `size` texels (the largest admitted frame) to
    /// `images`: [`Self::with_formats`] for atlases decoded from PNG masters only.
    #[must_use]
    pub fn new(images: &mut Assets<Image>, size: UVec2) -> Self {
        Self::with_formats(images, size, [TextureFormat::Rgba8UnormSrgb])
    }

    /// Adds one transparent portrait image of `size` texels (the largest admitted frame) per
    /// distinct format of `formats` (the admitted atlases' formats; RGBA8 when empty) to
    /// `images`. Each lives only in the render world, where [`copy_portrait_frame`] fills it.
    #[must_use]
    pub fn with_formats(
        images: &mut Assets<Image>,
        size: UVec2,
        formats: impl IntoIterator<Item = TextureFormat>,
    ) -> Self {
        let size = size.max(UVec2::ONE);
        let mut distinct: Vec<TextureFormat> = Vec::new();
        for format in formats {
            if !distinct.contains(&format) {
                distinct.push(format);
            }
        }
        if distinct.is_empty() {
            distinct.push(TextureFormat::Rgba8UnormSrgb);
        }
        let images = distinct
            .into_iter()
            .map(|format| (format, images.add(portrait_image(size, format))))
            .collect();
        Self {
            images,
            size,
            request: None,
        }
    }

    /// Asks for layer `layer` of the atlas `atlas`, made from `source`, to be shown, and returns
    /// the portrait image with the `uv` corner (`[0, 1]` on each axis) the frame fills.
    ///
    /// # Errors
    /// [`PortraitError`] when the atlas has no such layer or its frame does not fit the
    /// portrait; the previous request is then kept.
    pub fn show(
        &mut self,
        atlas: &Handle<Image>,
        source: &AtlasSource,
        layer: u32,
    ) -> Result<(Handle<Image>, Vec2), PortraitError> {
        let layers = source.size.depth_or_array_layers;
        if layer >= layers {
            return Err(PortraitError::NoSuchLayer { layer, layers });
        }
        let frame = UVec2::new(source.size.width, source.size.height);
        if frame.x > self.size.x || frame.y > self.size.y {
            return Err(PortraitError::FrameTooLarge {
                frame,
                portrait: self.size,
            });
        }
        let image = self
            .image_of(source.format)
            .ok_or(PortraitError::NoImageOfFormat {
                format: source.format,
            })?
            .clone();
        self.request = Some(PortraitCopy {
            atlas: atlas.id(),
            portrait: image.id(),
            layer,
            frame,
        });
        Ok((image, frame.as_vec2() / self.size.as_vec2()))
    }

    /// The first portrait image (RGBA8 when the portrait was made with [`Self::new`]).
    #[must_use]
    pub fn image(&self) -> &Handle<Image> {
        // `with_formats` always makes at least one image.
        &self.images[0].1
    }

    /// The portrait image of texel format `format`, if the portrait has one.
    #[must_use]
    pub fn image_of(&self, format: TextureFormat) -> Option<&Handle<Image>> {
        self.images
            .iter()
            .find(|(candidate, _)| *candidate == format)
            .map(|(_, image)| image)
    }

    /// Every portrait image with its format.
    #[must_use]
    pub fn images(&self) -> &[(TextureFormat, Handle<Image>)] {
        &self.images
    }

    /// The portrait's size in texels.
    #[must_use]
    pub fn size(&self) -> UVec2 {
        self.size
    }

    /// The frame last asked for, if any.
    #[must_use]
    pub fn request(&self) -> Option<PortraitCopy> {
        self.request
    }
}

/// A transparent, render-world-only portrait image of `size` texels in `format`, which a frame
/// copy writes (`COPY_DST`, Bevy's default) and a test may read back (`COPY_SRC`). A compressed
/// format is rounded up to whole blocks and starts as all-zero blocks, which BC7 decodes to
/// transparent black (a reserved mode).
fn portrait_image(size: UVec2, format: TextureFormat) -> Image {
    let (block_width, block_height) = format.block_dimensions();
    let extent = Extent3d {
        width: size.x.next_multiple_of(block_width),
        height: size.y.next_multiple_of(block_height),
        depth_or_array_layers: 1,
    };
    let mut image = if format.is_compressed() {
        let blocks = (extent.width / block_width) * (extent.height / block_height);
        let block_bytes = format.block_copy_size(None).unwrap_or(0);
        let mut image = Image {
            data: vec![0; blocks as usize * block_bytes as usize],
            asset_usage: RenderAssetUsages::RENDER_WORLD,
            ..default()
        };
        image.texture_descriptor.size = extent;
        image.texture_descriptor.format = format;
        image
    } else {
        Image::new_fill(
            extent,
            TextureDimension::D2,
            &vec![0; format.block_copy_size(None).unwrap_or(4) as usize],
            format,
            RenderAssetUsages::RENDER_WORLD,
        )
    };
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    image
}

/// The render world's view of the portrait: the frame asked for and the frame last copied.
#[derive(Resource, Debug, Default)]
struct RenderLabPortrait {
    request: Option<PortraitCopy>,
    copied: Option<PortraitCopy>,
}

/// Registers the render-world copy of the portrait frame.
pub struct LabPortraitPlugin;

impl Plugin for LabPortraitPlugin {
    fn build(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_resource::<RenderLabPortrait>()
                .add_systems(ExtractSchedule, extract_portrait_request)
                .add_systems(
                    Render,
                    copy_portrait_frame.in_set(RenderSet::PrepareResources),
                );
        }
    }
}

/// Copies the main world's portrait request into the render world.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn extract_portrait_request(
    portrait: Extract<'_, '_, Option<Res<'_, LabPortrait>>>,
    mut render: ResMut<'_, RenderLabPortrait>,
) {
    render.request = portrait.as_ref().and_then(|portrait| portrait.request);
}

/// Copies the requested atlas layer into the portrait when the request changed, once both
/// textures are on the GPU. It runs after [`RenderSet::PrepareAssets`] has uploaded them and its
/// submission precedes the frame's render graph, so egui draws the new frame in the same frame.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn copy_portrait_frame(
    mut state: ResMut<'_, RenderLabPortrait>,
    gpu_images: Res<'_, RenderAssets<GpuImage>>,
    device: Res<'_, RenderDevice>,
    queue: Res<'_, RenderQueue>,
) {
    let Some(request) = state.request else {
        return;
    };
    if state.copied == Some(request) {
        return;
    }
    let (Some(atlas), Some(portrait)) = (
        gpu_images.get(request.atlas),
        gpu_images.get(request.portrait),
    ) else {
        // Not uploaded yet: the copy runs on the first frame both textures exist.
        return;
    };
    let fits = request.layer < atlas.texture.depth_or_array_layers()
        && atlas.texture_format == portrait.texture_format
        && request.frame.x == atlas.texture.width()
        && request.frame.y == atlas.texture.height()
        && request.frame.x <= portrait.size.x
        && request.frame.y <= portrait.size.y;
    if !fits {
        error!("Lab portrait request {request:?} does not match its GPU textures; not copied");
        state.copied = Some(request);
        return;
    }
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("lab_portrait_frame_copy"),
    });
    encoder.copy_texture_to_texture(
        ImageCopyTexture {
            texture: &atlas.texture,
            mip_level: 0,
            origin: Origin3d {
                x: 0,
                y: 0,
                z: request.layer,
            },
            aspect: TextureAspect::All,
        },
        ImageCopyTexture {
            texture: &portrait.texture,
            mip_level: 0,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::All,
        },
        Extent3d {
            width: request.frame.x,
            height: request.frame.y,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    state.copied = Some(request);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(width: u32, height: u32, layers: u32) -> AtlasSource {
        AtlasSource {
            origin: crate::bubble_shader::AtlasOrigin::Png {
                blake3: "digest".into(),
            },
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: layers,
            },
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
        }
    }

    #[test]
    fn the_portrait_is_one_render_world_frame_and_shows_the_corner_a_frame_fills(
    ) -> Result<(), PortraitError> {
        let mut images = Assets::<Image>::default();
        let mut portrait = LabPortrait::new(&mut images, UVec2::new(8, 4));
        let image = images.get(portrait.image()).map(|image| {
            (
                image.asset_usage,
                image.texture_descriptor.size,
                image.data.len(),
            )
        });
        assert_eq!(
            image,
            Some((
                RenderAssetUsages::RENDER_WORLD,
                Extent3d {
                    width: 8,
                    height: 4,
                    depth_or_array_layers: 1
                },
                8 * 4 * 4
            ))
        );
        let atlas = Handle::<Image>::weak_from_u128(7);
        let (shown, uv) = portrait.show(&atlas, &source(4, 4, 3), 2)?;
        assert_eq!(&shown, portrait.image());
        assert_eq!(uv, Vec2::new(0.5, 1.0));
        assert_eq!(
            portrait.request(),
            Some(PortraitCopy {
                atlas: atlas.id(),
                portrait: portrait.image().id(),
                layer: 2,
                frame: UVec2::new(4, 4),
            })
        );
        Ok(())
    }

    #[test]
    fn a_missing_layer_or_an_oversized_frame_is_refused_and_keeps_the_last_request(
    ) -> Result<(), PortraitError> {
        let mut images = Assets::<Image>::default();
        let mut portrait = LabPortrait::new(&mut images, UVec2::new(4, 4));
        let atlas = Handle::<Image>::weak_from_u128(7);
        portrait.show(&atlas, &source(4, 4, 3), 1)?;
        let kept = portrait.request();
        assert_eq!(
            portrait.show(&atlas, &source(4, 4, 3), 3),
            Err(PortraitError::NoSuchLayer {
                layer: 3,
                layers: 3
            })
        );
        assert_eq!(
            portrait.show(&atlas, &source(5, 4, 3), 0),
            Err(PortraitError::FrameTooLarge {
                frame: UVec2::new(5, 4),
                portrait: UVec2::new(4, 4)
            })
        );
        assert_eq!(portrait.request(), kept);
        Ok(())
    }

    #[test]
    fn an_empty_registry_still_gets_a_one_texel_portrait() {
        let mut images = Assets::<Image>::default();
        let portrait = LabPortrait::new(&mut images, UVec2::ZERO);
        assert_eq!(portrait.size(), UVec2::ONE);
    }

    /// A BC7 atlas (a GPU file, plan `2026-12-16-flipbook-media-memory.md` WP2) is copied into a
    /// BC7 portrait of whole transparent blocks; a format the portrait lacks is refused.
    #[test]
    fn each_atlas_format_has_its_own_portrait_and_a_missing_one_is_refused(
    ) -> Result<(), PortraitError> {
        let mut images = Assets::<Image>::default();
        let mut portrait = LabPortrait::with_formats(
            &mut images,
            UVec2::new(6, 4),
            [
                TextureFormat::Bc7RgbaUnormSrgb,
                TextureFormat::Rgba8UnormSrgb,
                TextureFormat::Bc7RgbaUnormSrgb,
            ],
        );
        assert_eq!(portrait.images().len(), 2);
        let bc7 = portrait
            .image_of(TextureFormat::Bc7RgbaUnormSrgb)
            .and_then(|handle| images.get(handle))
            .map(|image| (image.texture_descriptor.size, image.data.clone()));
        assert_eq!(
            bc7,
            Some((
                Extent3d {
                    width: 8,
                    height: 4,
                    depth_or_array_layers: 1
                },
                vec![0; 2 * 16]
            )),
            "rounded up to whole blocks, all zero (transparent)"
        );
        let atlas = Handle::<Image>::weak_from_u128(7);
        let mut source = source(4, 4, 2);
        source.format = TextureFormat::Bc7RgbaUnormSrgb;
        let (shown, _) = portrait.show(&atlas, &source, 1)?;
        assert_eq!(
            Some(&shown),
            portrait.image_of(TextureFormat::Bc7RgbaUnormSrgb)
        );
        source.format = TextureFormat::Bc1RgbaUnormSrgb;
        assert_eq!(
            portrait.show(&atlas, &source, 1),
            Err(PortraitError::NoImageOfFormat {
                format: TextureFormat::Bc1RgbaUnormSrgb
            })
        );
        Ok(())
    }
}
