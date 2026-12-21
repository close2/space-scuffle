//! Uploads a layered image (a 2D texture array, such as a flipbook atlas) with one queue write
//! per mip level instead of one per layer and level (bug B-403).
//!
//! # Responsibility
//! Bevy 0.15 prepares every image through `wgpu::util::DeviceExt::create_texture_with_data`,
//! which issues one `Queue::write_texture` per `(layer, mip level)`. A flipbook atlas is an array
//! of up to 48 layers with a full mip chain (plan `2026-12-16-flipbook-media-memory.md` D-1, D-2),
//! so a battle's working set of BC7 atlases is tens of thousands of writes in one frame. Each
//! write records a staging-buffer barrier on wgpu's pending-writes command buffer, and the Vulkan
//! validation layer, which every GPU test child runs under, walks its growing per-command-buffer
//! state at each barrier: the first working-set upload took longer than the GPU children's run
//! limit (240 s on `radv`, 300 s on `lavapipe`) with validation on, and 17 s with it off.
//!
//! [`prepare_layered_images`] runs in the render world just before Bevy's
//! `prepare_assets::<GpuImage>`, takes every layered image out of that frame's
//! `ExtractedAssets<GpuImage>`, creates its texture and writes each mip level of all layers in
//! one call, and inserts the `GpuImage` Bevy would have built. Removals, every other image and
//! every other render asset stay with Bevy.
//!
//! # How it fits
//! The main world keeps building its images exactly as before (`client::media::gpu_texture_array`
//! and the PNG path: layer-major data, Bevy's convention). Only the number of queue writes
//! changes, so what the GPU holds is byte-for-byte what Bevy would have uploaded; the GPU tests
//! that sample atlases (`media_alpha_gpu_tests`, `mode_atlas_gpu_tests`, `lab_portrait_gpu_tests`)
//! check it. An app without a renderer has no render world, and the plugin adds nothing there.
//!
//! # Invariants
//! - An image is taken only when its data length is exactly the sum of its levels' sizes over all
//!   layers ([`LayeredLayout::of`]); any other image is left to Bevy, which then behaves as before.
//! - The texture, view and sampler equal those of Bevy's `GpuImage::prepare_asset`, with
//!   `COPY_DST` added to the usage as `create_texture_with_data` adds it.
//! - Nothing runs in steady state beyond a scan of the frame's extracted images, which is empty
//!   when no image changed.
//! - At most [`MAX_SUBRESOURCES_PER_FRAME`] layer-mip subresources are written in one frame
//!   (always at least one image); the rest wait in [`LayeredUploadQueue`], oldest first, and an
//!   image removed or re-extracted while queued is dropped or replaced. Until its turn an image
//!   has no `GpuImage`, so Bevy retries the materials that sample it, exactly as for an image
//!   still loading (B-431).
//!
//! # Why uploads are spread over frames (B-431)
//! The writes of one frame share wgpu's pending-writes command buffer, and the Vulkan validation
//! layer's cost per barrier and at the submit grows with the subresource state that buffer has
//! already recorded: one frame writing a Lab's whole working set (124 atlases, 1.24 GiB) took
//! 23–43 s for the writes and 110–149 s more for that submit on `lavapipe` with validation on,
//! so `client --lab --max-frames 30` needed 200–280 s of its 300 s limit. The same run with at
//! most eight atlases a frame finishes in 37 s. Without validation the budget changes nothing
//! measurable: the bytes written are the same, over a few more frames.

use bevy::prelude::*;
use bevy::render::render_asset::{prepare_assets, ExtractedAssets, RenderAssets};
use bevy::render::render_resource::{
    Extent3d, ImageCopyTexture, ImageDataLayout, Origin3d, Texture, TextureAspect,
    TextureDescriptor, TextureDimension, TextureUsages, TextureViewDescriptor,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::{DefaultImageSampler, GpuImage};
use bevy::render::{Render, RenderApp, RenderSet};

/// Adds [`prepare_layered_images`] to the render world, if the app has one.
pub struct LayeredImageUploadPlugin;

impl Plugin for LayeredImageUploadPlugin {
    fn build(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_resource::<LayeredUploadQueue>()
                .add_systems(
                    Render,
                    prepare_layered_images
                        .in_set(RenderSet::PrepareAssets)
                        .before(prepare_assets::<GpuImage>),
                );
        }
    }
}

// PERFORMANCE RATIONALE:
// Why: the Vulkan validation layer, which every GPU test child runs under, spends time per
//   barrier and at the submit that grows with the subresources already recorded in the frame's
//   pending-writes command buffer, so one frame writing a whole working set is superlinear (B-431).
// What: each frame writes queued layered images until this many layer-mip subresources are
//   recorded (always at least one image); 6,144 is eight 96-layer atlases of eight levels, the
//   batch measured at 37 s for the Lab run that took 200-280 s in one frame.
// Trade-off: a working set becomes resident over several frames (about 16 for the Lab's), and
//   a unit whose atlas is still queued is drawn without its flipbook until its turn, as while it
//   loads.
/// The most layer-mip subresources [`prepare_layered_images`] writes in one frame.
pub const MAX_SUBRESOURCES_PER_FRAME: u64 = 6_144;

/// Layered images extracted in an earlier frame and not yet written, oldest first (module docs).
#[derive(Resource, Debug, Default)]
pub struct LayeredUploadQueue {
    pending: Vec<(AssetId<Image>, Image, LayeredLayout)>,
}

impl LayeredUploadQueue {
    /// Whether every extracted layered image has been written: the render world is still
    /// uploading while this is `false` (shot readiness reads it, B-262).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// The number of images still waiting.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }
}

/// How many of the images whose subresource counts are `subresources` (in queue order) one
/// frame writes under `budget`: at least one when any waits, then each further one while the
/// running total stays within `budget`.
#[must_use]
pub fn batch_len(subresources: impl IntoIterator<Item = u64>, budget: u64) -> usize {
    let mut total = 0u64;
    let mut count = 0usize;
    for cost in subresources {
        total = total.saturating_add(cost);
        if count > 0 && total > budget {
            break;
        }
        count += 1;
    }
    count
}

/// The copy layout of one mip level of one layer, in bytes and block rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MipLayout {
    /// The level's physical extent (rounded up to whole blocks), one layer deep.
    pub extent: Extent3d,
    /// Bytes per row of blocks.
    pub bytes_per_row: u32,
    /// Rows of blocks in one layer.
    pub rows: u32,
    /// Bytes of the level in one layer (`bytes_per_row × rows`).
    pub layer_bytes: usize,
    /// Offset of the level within one layer's run of levels in layer-major data.
    pub offset_in_layer: usize,
}

/// How a layered image's layer-major data splits into mip levels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayeredLayout {
    /// One entry per mip level, finest first.
    pub mips: Vec<MipLayout>,
    /// The number of array layers.
    pub layers: u32,
    /// Bytes of one layer's whole chain: the stride between layers in layer-major data.
    pub layer_stride: usize,
}

impl LayeredLayout {
    /// The image's layer-mip subresources: what one frame's upload budget counts.
    #[must_use]
    pub fn subresources(&self) -> u64 {
        u64::from(self.layers).saturating_mul(u64::try_from(self.mips.len()).unwrap_or(u64::MAX))
    }

    /// The layout of a 2D array texture `descriptor` with more than one layer whose layer-major
    /// data is `data_len` bytes long, computed exactly as `create_texture_with_data` walks it.
    /// `None` for any other texture (one layer, 3D, a depth-stencil format) or a data length
    /// that does not match.
    #[must_use]
    pub fn of(descriptor: &TextureDescriptor<'_>, data_len: usize) -> Option<Self> {
        let layers = descriptor.array_layer_count();
        if descriptor.dimension != TextureDimension::D2 || layers < 2 {
            return None;
        }
        let block_size = descriptor.format.block_copy_size(None)?;
        let (block_width, block_height) = descriptor.format.block_dimensions();
        let mut mips = Vec::with_capacity(usize::try_from(descriptor.mip_level_count).ok()?);
        let mut offset_in_layer = 0usize;
        for mip in 0..descriptor.mip_level_count {
            let mut size = descriptor.mip_level_size(mip)?;
            size.depth_or_array_layers = 1;
            let extent = size.physical_size(descriptor.format);
            let bytes_per_row = (extent.width / block_width).checked_mul(block_size)?;
            let rows = extent.height / block_height;
            let layer_bytes = usize::try_from(u64::from(bytes_per_row) * u64::from(rows)).ok()?;
            mips.push(MipLayout {
                extent,
                bytes_per_row,
                rows,
                layer_bytes,
                offset_in_layer,
            });
            offset_in_layer = offset_in_layer.checked_add(layer_bytes)?;
        }
        let total = offset_in_layer.checked_mul(usize::try_from(layers).ok()?)?;
        (total == data_len).then_some(Self {
            mips,
            layers,
            layer_stride: offset_in_layer,
        })
    }

    /// Appends level `mip` of every layer of the layer-major `data`, layer after layer, to `out`:
    /// the contiguous run one queue write of the whole level takes.
    ///
    /// # Panics
    /// Never for a `data` of the length [`Self::of`] accepted and a `mip` below the level count;
    /// a slice outside it is a caller bug.
    pub fn gather_level(&self, data: &[u8], mip: usize, out: &mut Vec<u8>) {
        let Some(level) = self.mips.get(mip) else {
            return;
        };
        for layer in 0..self.layers as usize {
            let start = layer * self.layer_stride + level.offset_in_layer;
            out.extend_from_slice(&data[start..start + level.layer_bytes]);
        }
    }
}

/// Creates `image`'s texture and writes each mip level of all its layers with one queue write.
fn upload(
    device: &RenderDevice,
    queue: &RenderQueue,
    image: &Image,
    layout: &LayeredLayout,
) -> Texture {
    let mut descriptor = image.texture_descriptor.clone();
    descriptor.usage |= TextureUsages::COPY_DST;
    let texture = device.create_texture(&descriptor);
    let largest = layout.mips.first().map_or(0, |level| level.layer_bytes);
    // One buffer per image, sized for its finest level; the queue copies each write into its
    // own staging memory, so the buffer is reused level after level and freed afterwards.
    let mut level_data = Vec::with_capacity(largest * layout.layers as usize);
    for (mip, level) in (0u32..).zip(&layout.mips) {
        level_data.clear();
        layout.gather_level(&image.data, mip as usize, &mut level_data);
        queue.write_texture(
            ImageCopyTexture {
                texture: &texture,
                mip_level: mip,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            &level_data,
            ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(level.bytes_per_row),
                rows_per_image: Some(level.rows),
            },
            Extent3d {
                depth_or_array_layers: layout.layers,
                ..level.extent
            },
        );
    }
    texture
}

/// Queues every layered image extracted this frame, writes the oldest queued ones within
/// [`MAX_SUBRESOURCES_PER_FRAME`] with one write per mip level (module docs), and leaves every
/// other image to `prepare_assets::<GpuImage>`, which runs next.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn prepare_layered_images(
    mut extracted: ResMut<'_, ExtractedAssets<GpuImage>>,
    mut render_assets: ResMut<'_, RenderAssets<GpuImage>>,
    device: Res<'_, RenderDevice>,
    queue: Res<'_, RenderQueue>,
    default_sampler: Res<'_, DefaultImageSampler>,
    mut queue_of: ResMut<'_, LayeredUploadQueue>,
) {
    let pending = &mut queue_of.pending;
    // An image removed or changed since it was queued is not written in its old form.
    pending.retain(|(id, ..)| {
        !extracted.removed.contains(id) && !extracted.extracted.iter().any(|(new, _)| new == id)
    });
    let mut index = 0;
    while index < extracted.extracted.len() {
        let (id, image) = &extracted.extracted[index];
        let layout = (!extracted.removed.contains(id))
            .then(|| LayeredLayout::of(&image.texture_descriptor, image.data.len()))
            .flatten();
        let Some(layout) = layout else {
            index += 1;
            continue;
        };
        // Order among the remaining images is kept; Bevy prepares them in it.
        let (id, image) = extracted.extracted.remove(index);
        pending.push((id, image, layout));
    }
    let count = batch_len(
        pending.iter().map(|(.., layout)| layout.subresources()),
        MAX_SUBRESOURCES_PER_FRAME,
    );
    for (id, image, layout) in pending.drain(..count) {
        let texture = upload(&device, &queue, &image, &layout);
        let texture_view = texture.create_view(
            &image
                .texture_view_descriptor
                .clone()
                .unwrap_or_else(TextureViewDescriptor::default),
        );
        let sampler = match &image.sampler {
            bevy::image::ImageSampler::Default => (**default_sampler).clone(),
            bevy::image::ImageSampler::Descriptor(descriptor) => {
                device.create_sampler(&descriptor.as_wgpu())
            }
        };
        // As Bevy does for an updated asset: no user sees the previous texture afterwards.
        render_assets.remove(id);
        render_assets.insert(
            id,
            GpuImage {
                texture,
                texture_view,
                texture_format: image.texture_descriptor.format,
                sampler,
                size: image.size(),
                mip_level_count: image.texture_descriptor.mip_level_count,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_writes_queued_images_within_the_subresource_budget() {
        assert_eq!(batch_len([400, 400, 400], 800), 2);
        assert_eq!(batch_len([400, 400, 1], 801), 3);
        assert_eq!(batch_len([400, 400, 400], 799), 1);
    }

    #[test]
    fn an_image_beyond_the_budget_is_still_written_alone() {
        assert_eq!(batch_len([10_000, 1], 800), 1);
        assert_eq!(batch_len(std::iter::empty(), 800), 0);
    }

    #[test]
    fn subresources_are_layers_times_levels() {
        let layout = LayeredLayout::of(
            &descriptor(64, 64, 6, 3, TextureFormat::Rgba8Unorm),
            (64 * 64 + 32 * 32 + 16 * 16) * 4 * 6,
        );
        assert_eq!(layout.map(|layout| layout.subresources()), Some(18));
    }
    use bevy::render::render_resource::TextureFormat;

    fn descriptor(
        width: u32,
        height: u32,
        layers: u32,
        mips: u32,
        format: TextureFormat,
    ) -> TextureDescriptor<'static> {
        TextureDescriptor {
            label: None,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: layers,
            },
            mip_level_count: mips,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }
    }

    /// The bytes `create_texture_with_data` writes for `(layer, mip)`, walking layer-major data
    /// exactly as wgpu 23 does: the reference the gathered levels must match.
    fn reference_writes(desc: &TextureDescriptor<'_>, data: &[u8]) -> Vec<(u32, u32, Vec<u8>)> {
        let block = desc.format.block_copy_size(None).unwrap_or(4);
        let (bw, bh) = desc.format.block_dimensions();
        let mut offset = 0usize;
        let mut writes = Vec::new();
        for layer in 0..desc.array_layer_count() {
            for mip in 0..desc.mip_level_count {
                let mut size = desc.mip_level_size(mip).unwrap_or_default();
                size.depth_or_array_layers = 1;
                let physical = size.physical_size(desc.format);
                let bytes = ((physical.width / bw) * block * (physical.height / bh)) as usize;
                writes.push((layer, mip, data[offset..offset + bytes].to_vec()));
                offset += bytes;
            }
        }
        assert_eq!(offset, data.len());
        writes
    }

    /// The data length `create_texture_with_data` consumes for `desc`.
    fn reference_len(desc: &TextureDescriptor<'_>) -> usize {
        let block = desc.format.block_copy_size(None).unwrap_or(4);
        let (bw, bh) = desc.format.block_dimensions();
        let per_layer: u32 = (0..desc.mip_level_count)
            .map(|mip| {
                let physical = desc
                    .mip_level_size(mip)
                    .unwrap_or_default()
                    .physical_size(desc.format);
                (physical.width / bw) * block * (physical.height / bh)
            })
            .sum();
        (per_layer * desc.array_layer_count()) as usize
    }

    fn numbered(len: usize) -> Vec<u8> {
        (0..len)
            .map(|index| u8::try_from(index % 251).unwrap_or(u8::MAX))
            .collect()
    }

    fn check_matches_reference(desc: &TextureDescriptor<'_>) -> Result<(), String> {
        let data = numbered(reference_len(desc));
        let reference = reference_writes(desc, &data);
        let layout =
            LayeredLayout::of(desc, data.len()).ok_or("the reference length is accepted")?;
        for mip in 0..desc.mip_level_count {
            let mut gathered = Vec::new();
            layout.gather_level(&data, mip as usize, &mut gathered);
            let expected: Vec<u8> = reference
                .iter()
                .filter(|(_, level, _)| *level == mip)
                .flat_map(|(_, _, bytes)| bytes.iter().copied())
                .collect();
            assert_eq!(
                gathered, expected,
                "level {mip} of every layer, in layer order"
            );
        }
        Ok(())
    }

    #[test]
    fn a_bc7_array_with_its_full_chain_gathers_each_level_of_every_layer() -> Result<(), String> {
        // 3 layers of 72 × 40 with 7 levels: levels below 4 × 4 round up to one block.
        check_matches_reference(&descriptor(72, 40, 3, 7, TextureFormat::Bc7RgbaUnormSrgb))
    }

    #[test]
    fn an_rgba8_array_with_one_level_gathers_its_layers_in_order() -> Result<(), String> {
        check_matches_reference(&descriptor(16, 8, 5, 1, TextureFormat::Rgba8UnormSrgb))
    }

    #[test]
    fn a_single_layer_a_3d_texture_or_a_wrong_length_is_left_to_bevy() {
        let one_layer = descriptor(16, 16, 1, 1, TextureFormat::Rgba8UnormSrgb);
        assert_eq!(LayeredLayout::of(&one_layer, 16 * 16 * 4), None);
        let mut volume = descriptor(16, 16, 4, 1, TextureFormat::Rgba8UnormSrgb);
        volume.dimension = TextureDimension::D3;
        assert_eq!(LayeredLayout::of(&volume, 16 * 16 * 4 * 4), None);
        let array = descriptor(16, 16, 4, 1, TextureFormat::Rgba8UnormSrgb);
        assert!(LayeredLayout::of(&array, 16 * 16 * 4 * 4).is_some());
        assert_eq!(LayeredLayout::of(&array, 16 * 16 * 4 * 4 - 1), None);
    }
}
