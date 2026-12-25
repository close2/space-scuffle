//! Draws the command panel's pictures on the GPU with `assets/shaders/hud_picture.wgsl`.
//!
//! # Responsibility
//! - **Extraction.** [`extract_pictures`] mirrors what each cell and the portrait show, the cells
//!   only when their generation moved.
//! - **Drawing.** [`draw_pictures`] draws each cell whose picture changed into every mip level of
//!   the sheet, at most [`STILLS_PER_FRAME`] cells a frame, and the portrait whenever its picture
//!   differs from the last one drawn. It submits its own command buffer before the frame's render
//!   graph runs, so egui samples this frame's pictures.
//!
//! # Failure
//! A pipeline that fails to compile is logged once as an error; nothing is drawn in its place.
//!
//! # Invariants
//! - A picture is drawn only once its atlases and its target are on the GPU, and is retried on every
//!   frame until then.
//! - The steady state creates no buffer; the portrait's bind group is made again only when one of
//!   its atlases changes.

use std::num::NonZeroU64;

use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d_array, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayout, BindGroupLayoutEntries, Buffer, BufferBinding,
    BufferDescriptor, BufferUsages, CachedPipelineState, CachedRenderPipelineId, ColorTargetState,
    ColorWrites, CommandEncoder, CommandEncoderDescriptor, FragmentState, LoadOp, MultisampleState,
    Operations, PipelineCache, PipelineCacheError, PrimitiveState, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, SamplerBindingType,
    ShaderStages, StoreOp, TextureSampleType, TextureView, TextureViewDescriptor, TextureViewId,
    VertexState,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSet};

use super::{HudPictures, PictureDraw, CELL_SIDE, PICTURE_FORMAT, SHEET_COLUMNS, SHEET_LEVELS};

/// The shader, beneath the assets root.
pub const PICTURE_SHADER: &str = "shaders/hud_picture.wgsl";

/// Most cells drawn on one frame, so a new session's stills never cost a visible hitch.
pub const STILLS_PER_FRAME: usize = 8;

/// Bytes between two uniforms of the buffer: the largest offset alignment WebGPU allows a device to
/// ask for.
const UNIFORM_STRIDE: u32 = 256;

/// The shader's `Picture`, 64 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct PictureUniform {
    shown_window: [f32; 4],
    fit_window: [f32; 4],
    layers: [u32; 3],
    blend: f32,
    margin: f32,
    alpha: u32,
    gain: f32,
    crop: f32,
}
const _: () = assert!(size_of::<PictureUniform>() == 64);
const _: () = assert!(size_of::<PictureUniform>() <= UNIFORM_STRIDE as usize);

impl From<&PictureDraw> for PictureUniform {
    fn from(draw: &PictureDraw) -> Self {
        let [shown, fit] = draw.alpha;
        Self {
            shown_window: draw.shown_window,
            fit_window: draw.fit_window,
            layers: draw.layers,
            blend: draw.blend,
            margin: draw.margin,
            alpha: u32::from(shown) | u32::from(fit) << 1,
            gain: draw.gain,
            crop: draw.crop,
        }
    }
}

/// Installs extraction and drawing in the render world, when one exists.
pub(super) fn build_render(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render
            .init_resource::<ExtractedPictures>()
            .init_resource::<PictureGpu>()
            .add_systems(ExtractSchedule, extract_pictures)
            .add_systems(
                Render,
                (
                    report_picture_pipeline.in_set(RenderSet::Queue),
                    draw_pictures.in_set(RenderSet::PrepareBindGroups),
                ),
            );
    }
}

/// Creates the pipeline once the render device exists.
pub(super) fn finish_render(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.init_resource::<PicturePipeline>();
    }
}

/// The main world's pictures as the render world last saw them.
#[derive(Resource, Debug, Default)]
struct ExtractedPictures {
    sheet: Option<AssetId<Image>>,
    portrait: Option<AssetId<Image>>,
    cells: Vec<Option<PictureDraw>>,
    generation: u64,
    portrait_draw: Option<PictureDraw>,
}

/// Mirrors the pictures, the cells only when their generation moved.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn extract_pictures(
    pictures: Extract<'_, '_, Option<Res<'_, HudPictures>>>,
    mut extracted: ResMut<'_, ExtractedPictures>,
) {
    let Some(pictures) = pictures.as_deref() else {
        return;
    };
    extracted.sheet = pictures.sheet.as_ref().map(|(image, _)| image.id());
    extracted.portrait = pictures.portrait.as_ref().map(|(image, _)| image.id());
    extracted.portrait_draw = pictures.portrait_draw;
    if extracted.generation != pictures.generation {
        extracted.generation = pictures.generation;
        extracted.cells.clear();
        extracted
            .cells
            .extend(pictures.cells.iter().map(|cell| cell.draw));
    }
}

/// The layout and pipeline of the shader.
#[derive(Resource)]
struct PicturePipeline {
    layout: BindGroupLayout,
    pipeline: CachedRenderPipelineId,
}

impl FromWorld for PicturePipeline {
    fn from_world(world: &mut World) -> Self {
        let atlas = || texture_2d_array(TextureSampleType::Float { filterable: true });
        let layout = world.resource::<RenderDevice>().create_bind_group_layout(
            "hud_picture",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::VERTEX_FRAGMENT,
                (
                    uniform_buffer_sized(true, uniform_size()),
                    atlas(),
                    sampler(SamplerBindingType::Filtering),
                    atlas(),
                ),
            ),
        );
        let shader = world.resource::<AssetServer>().load(PICTURE_SHADER);
        let pipeline =
            world
                .resource::<PipelineCache>()
                .queue_render_pipeline(RenderPipelineDescriptor {
                    label: Some("hud_picture".into()),
                    layout: vec![layout.clone()],
                    push_constant_ranges: Vec::new(),
                    vertex: VertexState {
                        shader: shader.clone(),
                        shader_defs: Vec::new(),
                        entry_point: "picture_vs".into(),
                        buffers: Vec::new(),
                    },
                    primitive: PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: MultisampleState::default(),
                    fragment: Some(FragmentState {
                        shader,
                        shader_defs: Vec::new(),
                        entry_point: "picture_fs".into(),
                        targets: vec![Some(ColorTargetState {
                            format: PICTURE_FORMAT,
                            blend: None,
                            write_mask: ColorWrites::ALL,
                        })],
                    }),
                    zero_initialize_workgroup_memory: false,
                });
        Self { layout, pipeline }
    }
}

const fn uniform_size() -> Option<NonZeroU64> {
    NonZeroU64::new(size_of::<PictureUniform>() as u64)
}

/// Logs the pipeline's failure to compile, once.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn report_picture_pipeline(
    cache: Res<'_, PipelineCache>,
    pipeline: Option<Res<'_, PicturePipeline>>,
    mut reported: Local<'_, bool>,
) {
    let Some(pipeline) = pipeline.filter(|_| !*reported) else {
        return;
    };
    // A queued pipeline enters the cache's list only when the cache next processes its queue.
    if pipeline.pipeline.id() >= cache.pipelines().count() {
        return;
    }
    match cache.get_render_pipeline_state(pipeline.pipeline) {
        CachedPipelineState::Err(
            PipelineCacheError::ShaderNotLoaded(_)
            | PipelineCacheError::ShaderImportNotYetAvailable,
        ) => {}
        CachedPipelineState::Err(error) => {
            error!("command panel pictures: the pipeline of {PICTURE_SHADER} failed: {error}");
            *reported = true;
        }
        _ => {}
    }
}

/// The portrait's bind group and the atlas views it names.
struct PortraitBinding {
    atlases: [TextureViewId; 2],
    group: BindGroup,
}

/// The render world's retained GPU resources and what it last drew.
#[derive(Resource, Default)]
struct PictureGpu {
    uniforms: Option<Buffer>,
    /// The sheet's mip levels, and the image they are views of.
    levels: Option<(AssetId<Image>, Vec<TextureView>)>,
    /// What each cell of that sheet holds.
    drawn: Vec<Option<PictureDraw>>,
    portrait_binding: Option<PortraitBinding>,
    portrait_drawn: Option<(AssetId<Image>, PictureDraw)>,
}

/// What a draw needs besides its target.
struct Tools<'a> {
    device: &'a RenderDevice,
    queue: &'a RenderQueue,
    images: &'a RenderAssets<GpuImage>,
    layout: &'a BindGroupLayout,
    pipeline: &'a RenderPipeline,
    uniforms: &'a Buffer,
}

impl Tools<'_> {
    /// The bind group of `draw`, or `None` while one of its atlases is not on the GPU.
    fn bind(&self, draw: &PictureDraw) -> Option<([TextureViewId; 2], BindGroup)> {
        let (shown, fit) = (self.images.get(draw.shown)?, self.images.get(draw.fit)?);
        let uniform = BufferBinding {
            buffer: self.uniforms,
            offset: 0,
            size: uniform_size(),
        };
        let entries = BindGroupEntries::sequential((
            uniform,
            &shown.texture_view,
            &shown.sampler,
            &fit.texture_view,
        ));
        let group = self
            .device
            .create_bind_group("hud_picture", self.layout, &entries);
        Some(([shown.texture_view.id(), fit.texture_view.id()], group))
    }

    /// Writes `draw` as the uniform at `slot` and returns its offset.
    fn write(&self, slot: u32, draw: &PictureDraw) -> u32 {
        let offset = slot * UNIFORM_STRIDE;
        let uniform = PictureUniform::from(draw);
        self.queue.write_buffer(
            self.uniforms,
            u64::from(offset),
            bytemuck::bytes_of(&uniform),
        );
        offset
    }

    /// Records a pass that draws one picture into the square `[x, y, side]` of `target`.
    fn pass(
        &self,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        [x, y, side]: [u32; 3],
        (group, offset): (&BindGroup, u32),
    ) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("hud_picture"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        #[expect(clippy::cast_precision_loss, reason = "a texture's side in texels")]
        let [left, top, width] = [x, y, side].map(|texels| texels as f32);
        pass.set_viewport(left, top, width, width, 0.0, 1.0);
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, group, &[offset]);
        pass.draw(0..3, 0..1);
    }
}

/// Draws the cells and the portrait whose pictures changed.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn draw_pictures(
    device: Res<'_, RenderDevice>,
    queue: Res<'_, RenderQueue>,
    images: Res<'_, RenderAssets<GpuImage>>,
    cache: Res<'_, PipelineCache>,
    pipeline: Option<Res<'_, PicturePipeline>>,
    extracted: Res<'_, ExtractedPictures>,
    mut gpu: ResMut<'_, PictureGpu>,
) {
    let Some(pipeline) = pipeline else {
        return;
    };
    // The cache lists a queued pipeline only once it has processed its queue, and knows no other.
    if pipeline.pipeline.id() >= cache.pipelines().count() {
        return;
    }
    let Some(ready) = cache.get_render_pipeline(pipeline.pipeline) else {
        return;
    };
    let gpu = gpu.as_mut();
    let uniforms = gpu
        .uniforms
        .get_or_insert_with(|| {
            device.create_buffer(&BufferDescriptor {
                label: Some("hud_pictures"),
                size: (STILLS_PER_FRAME as u64 + 1) * u64::from(UNIFORM_STRIDE),
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        })
        .clone();
    let tools = Tools {
        device: &device,
        queue: &queue,
        images: &images,
        layout: &pipeline.layout,
        pipeline: ready,
        uniforms: &uniforms,
    };
    let mut encoder = None;
    draw_stills(&tools, &extracted, gpu, &mut encoder);
    draw_portrait(&tools, &extracted, gpu, &mut encoder);
    if let Some(encoder) = encoder {
        queue.submit([encoder.finish()]);
    }
}

/// The frame's encoder, made when the first picture needs it.
fn encoder_of<'a>(
    device: &RenderDevice,
    encoder: &'a mut Option<CommandEncoder>,
) -> &'a mut CommandEncoder {
    encoder.get_or_insert_with(|| {
        device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("hud_pictures"),
        })
    })
}

/// Draws the cells whose stills changed into every level of the sheet.
fn draw_stills(
    tools: &Tools<'_>,
    extracted: &ExtractedPictures,
    gpu: &mut PictureGpu,
    encoder: &mut Option<CommandEncoder>,
) {
    let Some((id, sheet)) = extracted
        .sheet
        .and_then(|id| tools.images.get(id).map(|image| (id, image)))
    else {
        return;
    };
    if gpu.levels.as_ref().is_none_or(|(held, _)| *held != id) {
        let views = (0..SHEET_LEVELS)
            .map(|level| {
                sheet.texture.create_view(&TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..default()
                })
            })
            .collect();
        gpu.levels = Some((id, views));
        gpu.drawn.clear();
    }
    let Some((_, levels)) = &gpu.levels else {
        return;
    };
    gpu.drawn.resize(extracted.cells.len(), None);
    let mut slot = 0;
    for ((cell, wanted), drawn) in (0_u32..).zip(&extracted.cells).zip(&mut gpu.drawn) {
        if slot as usize == STILLS_PER_FRAME {
            break;
        }
        let Some(draw) = wanted.as_ref().filter(|draw| drawn.as_ref() != Some(*draw)) else {
            continue;
        };
        let Some((_, group)) = tools.bind(draw) else {
            continue;
        };
        // Slot 0 is the portrait's.
        slot += 1;
        let offset = tools.write(slot, draw);
        let corner = [cell % SHEET_COLUMNS, cell / SHEET_COLUMNS];
        for (level, view) in (0_u32..).zip(levels) {
            let side = CELL_SIDE >> level;
            let square = [corner[0] * side, corner[1] * side, side];
            let encoder = encoder_of(tools.device, encoder);
            tools.pass(encoder, view, square, (&group, offset));
        }
        *drawn = Some(*draw);
    }
}

/// Draws the portrait when its picture differs from the last one drawn.
fn draw_portrait(
    tools: &Tools<'_>,
    extracted: &ExtractedPictures,
    gpu: &mut PictureGpu,
    encoder: &mut Option<CommandEncoder>,
) {
    let (Some(target), Some(draw)) = (extracted.portrait, extracted.portrait_draw) else {
        return;
    };
    if gpu.portrait_drawn == Some((target, draw)) {
        return;
    }
    let Some(image) = tools.images.get(target) else {
        return;
    };
    let view_of = |atlas| tools.images.get(atlas).map(|image| image.texture_view.id());
    let (Some(shown), Some(fit)) = (view_of(draw.shown), view_of(draw.fit)) else {
        return;
    };
    let current = |held: &PortraitBinding| held.atlases == [shown, fit];
    if !gpu.portrait_binding.as_ref().is_some_and(current) {
        gpu.portrait_binding = tools
            .bind(&draw)
            .map(|(atlases, group)| PortraitBinding { atlases, group });
    }
    let Some(binding) = &gpu.portrait_binding else {
        return;
    };
    let offset = tools.write(0, &draw);
    let square = [0, 0, image.size.x];
    let encoder = encoder_of(tools.device, encoder);
    tools.pass(
        encoder,
        &image.texture_view,
        square,
        (&binding.group, offset),
    );
    gpu.portrait_drawn = Some((target, draw));
}
