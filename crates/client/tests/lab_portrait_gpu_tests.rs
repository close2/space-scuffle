//! The Lab portrait on a real GPU: the render world copies exactly the requested atlas layer.
//!
//! # Responsibility
//! Proves B-388's portrait path (`client::lab_portrait`): atlas texture arrays live only in the
//! render world, and the Lab portrait shows a frame by a GPU copy of one array layer into its
//! top-left corner. On the real renderer the portrait must hold, texel for texel, the requested
//! layer of the shipped atlas, leave the rest of the portrait untouched, and follow a new request.
//!
//! # How it fits
//! The parent re-executes this test binary on the test GPU through `support/gpu_run.rs` (charter
//! §7), offscreen as `flipbook_clock_gpu_tests.rs` does. The child runs Bevy's renderer with the
//! production `LabPortraitPlugin`. It loads the shipped `concept_video` atlas on admission's path
//! (`support/shipped_atlas.rs`: its GPU file when one ships, else its PNG master, with the
//! production readers) and uploads it with the production uploader (render-world only), makes a
//! portrait of the atlas's format larger than one frame, asks for one layer and then another,
//! and reads the portrait back from the GPU (`bevy::render::gpu_readback`). It writes what it
//! read; the parent compares it with the layer as the atlas stores it (plan
//! `2026-12-16-flipbook-media-memory.md`, WP-M2).
//!
//! Bevy 0.15's `Readback` cannot read a block-compressed texture (its `pixel_size` panics), so
//! the parent refuses a BC7 `concept_video` with a message naming this gap rather than skipping
//! it; today the atlas has no provenance record and so is never a GPU file.
//!
//! # Invariants verified
//! - The atlas leaves the main world's `Assets<Image>` once uploaded: no CPU copy remains.
//! - After each request the portrait's top-left frame equals the requested layer of the shipped
//!   atlas byte for byte, and every texel outside it stays transparent black.

#![allow(clippy::expect_used, clippy::panic)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/shipped_atlas.rs"]
mod shipped_atlas;

use bevy::prelude::*;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use client::bubble_shader::AtlasSource;
use client::lab_portrait::{LabPortrait, LabPortraitPlugin};
use client::offscreen::{windowless_plugins, OffscreenCanvas};
use client::render_compatibility::{run_render_app, RenderCompatibilityPlugin};
use client::ResolvedAssetsRoot;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable carrying the child's output directory.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_LAB_PORTRAIT_CHILD_OUT";
/// Name of the libtest entry the pixel test launches as its child.
const CHILD_TEST: &str = "lab_portrait_child";
/// File the child writes its readbacks to.
const REPORT_FILE: &str = "portrait.ron";
/// The shipped atlas copied from: it is always admitted (the Lab's concept video).
const ATLAS: &str = "concept_video";
/// The layers requested, in order: two far apart, so a stale copy cannot pass for the next.
const LAYERS: [u32; 2] = [7, 30];
/// How much larger than one frame the portrait is, in texels, on each axis.
const MARGIN: u32 = 24;
/// Frames the child waits for one request's copy to be read back before failing.
const MAX_FRAMES_PER_REQUEST: u32 = 600;
/// Size of the canvas the renderer draws into; nothing is drawn on it.
const CANVAS_SIZE: UVec2 = UVec2::new(64, 64);

/// What the child read back for one request.
#[derive(Debug, Serialize, Deserialize)]
struct PortraitRead {
    /// The layer asked for.
    layer: u32,
    /// The portrait's texels, tightly packed RGBA8 rows (row padding removed).
    texels: Vec<u8>,
}

/// The child's report.
#[derive(Debug, Serialize, Deserialize)]
struct PortraitReport {
    /// The portrait's size in texels.
    size: (u32, u32),
    /// Whether the atlas was still in the main world's `Assets<Image>` when the first copy was
    /// read back.
    atlas_in_main_world: bool,
    reads: Vec<PortraitRead>,
}

#[test]
fn the_portrait_holds_exactly_the_requested_atlas_layer() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = run_child()?;
    let report: PortraitReport = ron::from_str(&std::fs::read_to_string(
        directory.path().join(REPORT_FILE),
    )?)?;
    let root = ResolvedAssetsRoot::resolve()?;
    let atlas = shipped_atlas::ShippedAtlas::load(&root.as_path().join("textures"), ATLAS)?;
    let format = atlas.image().texture_descriptor.format;
    if format.block_dimensions() != (1, 1) {
        return Err(format!(
            "{ATLAS} ships as {format:?}: Bevy 0.15's Readback cannot read a block-compressed \
             portrait; extend this test with a raw texture-to-buffer copy (plan \
             2026-12-16-flipbook-media-memory.md, As built: WP-M2)"
        )
        .into());
    }
    let (frame_width, frame_height) = (atlas.metadata().frame_width, atlas.metadata().frame_height);
    assert_eq!(
        report.size,
        (frame_width + MARGIN, frame_height + MARGIN),
        "the portrait is one frame plus the margin"
    );
    assert!(
        !report.atlas_in_main_world,
        "the uploaded atlas must leave the main world (render-world only)"
    );
    assert_eq!(
        report
            .reads
            .iter()
            .map(|read| read.layer)
            .collect::<Vec<_>>(),
        LAYERS
    );
    let row = (report.size.0 * 4) as usize;
    let frame_row = (frame_width * 4) as usize;
    for read in &report.reads {
        let frame = atlas.frame(read.layer)?;
        let layer = frame.as_raw();
        let mut wrong_inside = 0_usize;
        let mut wrong_outside = 0_usize;
        for (y, texels) in read.texels.chunks_exact(row).enumerate() {
            let (inside, outside) = if y < frame_height as usize {
                texels.split_at(frame_row)
            } else {
                texels.split_at(0)
            };
            if y < frame_height as usize {
                let expected = &layer[y * frame_row..][..frame_row];
                wrong_inside += inside
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(expected.as_chunks::<4>().0)
                    .filter(|(seen, want)| seen != want)
                    .count();
            }
            wrong_outside += outside
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|texel| **texel != [0, 0, 0, 0])
                .count();
        }
        assert_eq!(
            read.texels.len(),
            row * report.size.1 as usize,
            "layer {}: whole portrait read",
            read.layer
        );
        assert_eq!(
            (wrong_inside, wrong_outside),
            (0, 0),
            "layer {}: texels differing from the atlas's layer inside the frame, and texels \
             written outside it",
            read.layer
        );
    }
    Ok(())
}

/// Runs the child and returns the directory holding its report.
fn run_child() -> TestResult<tempfile::TempDir> {
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    let (run, report) = command.run_validated("lab portrait child");
    let violations = report.violations(&[]);
    assert!(
        violations.is_empty(),
        "{}: {violations:#?}",
        run.context("lab portrait child")
    );
    Ok(directory)
}

/// The child's stage: the atlas, the request under way, and what was read.
#[derive(Resource)]
struct Stage {
    directory: PathBuf,
    atlas: Handle<Image>,
    source: AtlasSource,
    /// Index into [`LAYERS`] of the request under way.
    current: usize,
    /// Frames since the request under way was made.
    frames: u32,
    /// The layer of the request whose readback is awaited, and its reader entity.
    awaiting: Option<Entity>,
    /// Set by the readback observer: the padded bytes of the latest readback.
    latest: Option<Vec<u8>>,
    atlas_in_main_world: Option<bool>,
    reads: Vec<PortraitRead>,
}

/// Loads the shipped atlas with the production loader and uploader, and makes the portrait.
fn setup_stage(mut commands: Commands<'_, '_>, mut images: ResMut<'_, Assets<Image>>) {
    let root = ResolvedAssetsRoot::resolve().expect("the assets root resolves");
    let shipped = shipped_atlas::ShippedAtlas::load(&root.as_path().join("textures"), ATLAS)
        .expect("the shipped atlas loads");
    let array = shipped.image();
    let source = AtlasSource {
        origin: shipped.origin(),
        size: array.texture_descriptor.size,
        dimension: array.texture_descriptor.dimension,
        format: array.texture_descriptor.format,
    };
    let atlas = images.add(array);
    let size = UVec2::new(
        shipped.metadata().frame_width + MARGIN,
        shipped.metadata().frame_height + MARGIN,
    );
    commands.insert_resource(LabPortrait::with_formats(
        &mut images,
        size,
        [source.format],
    ));
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent test names the directory");
    commands.insert_resource(Stage {
        directory: Path::new(&directory).to_path_buf(),
        atlas,
        source,
        current: 0,
        frames: 0,
        awaiting: None,
        latest: None,
        atlas_in_main_world: None,
        reads: Vec::new(),
    });
}

/// Asks for each layer in turn, reads the portrait back until it shows the copy, and writes the
/// report.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn run_requests(
    mut commands: Commands<'_, '_>,
    mut stage: ResMut<'_, Stage>,
    mut portrait: ResMut<'_, LabPortrait>,
    images: Res<'_, Assets<Image>>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let Some(&layer) = LAYERS.get(stage.current) else {
        return;
    };
    let atlas = stage.atlas.clone();
    let source = stage.source.clone();
    portrait
        .show(&atlas, &source, layer)
        .expect("the requested layer exists and fits the portrait");
    stage.frames += 1;
    assert!(
        stage.frames < MAX_FRAMES_PER_REQUEST,
        "layer {layer} was never read back from the portrait"
    );
    if stage.awaiting.is_none() {
        let reader = commands
            .spawn(Readback::texture(portrait.image().clone()))
            .observe(
                |trigger: Trigger<'_, ReadbackComplete>, mut stage: ResMut<'_, Stage>| {
                    stage.latest = Some(trigger.event().0.clone());
                },
            )
            .id();
        stage.awaiting = Some(reader);
        return;
    }
    // A readback started with the request may predate the copy; the copy runs once both
    // textures are uploaded, so wait until the frame differs from an unwritten portrait.
    let Some(bytes) = stage.latest.take() else {
        return;
    };
    let size = portrait.size();
    let texels = unpad(&bytes, size);
    if texels.iter().all(|&byte| byte == 0) {
        return;
    }
    if let Some(previous) = stage.reads.last() {
        if previous.texels == texels {
            return;
        }
    }
    if stage.atlas_in_main_world.is_none() {
        stage.atlas_in_main_world = Some(images.contains(&stage.atlas));
    }
    stage.reads.push(PortraitRead { layer, texels });
    if let Some(reader) = stage.awaiting.take() {
        commands.entity(reader).despawn();
    }
    stage.current += 1;
    stage.frames = 0;
    if stage.current == LAYERS.len() {
        let report = PortraitReport {
            size: (size.x, size.y),
            atlas_in_main_world: stage.atlas_in_main_world.unwrap_or(true),
            reads: std::mem::take(&mut stage.reads),
        };
        let text = ron::to_string(&report).expect("invariant: the report is plain data");
        std::fs::write(stage.directory.join(REPORT_FILE), text).expect("the report is written");
        exit.send(AppExit::Success);
    }
}

/// The readback's rows without the copy alignment's padding: `size.y` rows of `4 · size.x` bytes.
fn unpad(bytes: &[u8], size: UVec2) -> Vec<u8> {
    let rows = size.y as usize;
    let row = 4 * size.x as usize;
    let stride = bytes.len() / rows.max(1);
    bytes
        .chunks_exact(stride)
        .take(rows)
        .flat_map(|padded| &padded[..row])
        .copied()
        .collect()
}

/// Builds a Bevy app with the real renderer, an offscreen canvas and the production portrait
/// plugin.
fn child_app() -> TestResult<App> {
    let root = ResolvedAssetsRoot::resolve()?;
    let mut app = App::new();
    app.add_plugins(windowless_plugins(
        client::presentation::GamePresentationPlugins.set(AssetPlugin {
            file_path: root.bevy_file_path()?.to_owned(),
            ..default()
        }),
    ));
    OffscreenCanvas::install(&mut app, CANVAS_SIZE)?;
    app.add_plugins((RenderCompatibilityPlugin, LabPortraitPlugin))
        .add_systems(Startup, setup_stage)
        .add_systems(Update, run_requests);
    Ok(app)
}

/// The child of [`the_portrait_holds_exactly_the_requested_atlas_layer`].
#[test]
#[ignore = "launched by the test above through gpu_run, offscreen"]
fn lab_portrait_child() {
    let mut app = child_app().expect("the renderer starts");
    assert!(run_render_app(&mut app).is_success());
}
