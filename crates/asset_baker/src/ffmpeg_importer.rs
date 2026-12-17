//! Clip frames to square frame sequences, frame budgets, seam repair and vertical strip
//! assembly.
//!
//! This module turns H.264 clips into standardized square frame sequences, which are then
//! composited into single vertical strip PNGs accompanied by `.flipbook.ron` manifests. Every
//! clip goes through [`crate::canonical_decode`] (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-1): FFmpeg only decodes, and the
//! frame selection for the target rate, the colour conversion, the crop and the scale run in
//! integer Rust, so the same clip gives the same atlas bytes on every host.
//!
//! # Framing
//! A clip frame becomes a square in one of two ways ([`crate::framing::BakeFraming`]): a
//! centre crop, cropped and scaled by the decode, or a letterbox, where the decode scales the
//! whole frame to fit and [`crate::framing::frame_to_square`] adds bars of the clip's measured
//! border colour.
//! Identity bakes ([`bake_framed_action_videos`]) take the framing chosen from
//! `media_style.ron`; the single-clip bakes and [`bake_multi_action_videos_with_states`] keep
//! the centre crop.
//!
//! # Matte
//! The `_with_matte` bakes take the `matte` block of `media_style.ron` ([`MatteSpec`], plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`): every clip is keyed on its
//! declared backdrop after the seam repair and before it is placed on the square, whose bars
//! are then transparent ([`crate::framing::keyed_to_square`]). A clip the matte refuses ends the
//! bake ([`BakerError::Matte`]); only a `per_clip: Opaque` declaration bakes a clip opaque, and
//! the bake reports it ([`StateMatte::Opaque`]). The bakes without the suffix key nothing: they
//! are the bakes of fixtures and single clips, and their states record no matte.
//!
//! # Seam repair
//! A looping state can be given a seam repair ([`decode_repaired_clip`], plan
//! `docs/plans/2026-11-04-veo-seamless-loops.md`, D-5): its frames are sampled over one loop
//! period, a steady camera zoom is locked out, and its last frames are blended into its first.
//! [`bake_repaired_action_videos`] takes the repair of each state; every other entry point bakes
//! without one, and a state without one bakes exactly as before the repair existed.
//!
//! # Invariants
//! - **Whole clips:** a clip with more frames than the GPU texture budget allows is sampled
//!   evenly from its first to its last frame, and is never cut short. The bake reports this on
//!   stderr, because the only way to keep more frames is a smaller frame size.
//! - **Real speed:** every slice baked from a clip records the clip's real play time in
//!   [`ActionSlice::duration_ms`] ([`clip_duration_ms`], plan
//!   `docs/plans/2026-11-04-battle-flipbook-animation.md`, D-6), so a renderer plays a sampled
//!   clip at the speed it was filmed at, not at `frame_count / fps`. A still image records none.
//! - **No invented actions:** a manifest lists only actions that a source clip was supplied
//!   for, so [`crate::media::require_action`] can report the rest as missing.
//! - **Only kept frames are converted:** the budget picks frame indices before the decode, so
//!   a frame the atlas does not keep is hashed but never converted or scaled.

#![allow(clippy::cast_possible_truncation, clippy::doc_markdown)]

use crate::canonical_decode::yuv::YuvMatrix;
use crate::canonical_decode::{decode_clip, DecodeRecord, DecodeRequest, DecodedSource};
use crate::error::BakerError;
use crate::framing::{frame_to_square, keyed_to_square, BakeFraming, DecodeGeometry, FramedFrames};
use crate::loop_metrics::{
    apply_scale_lock, crossfade_into_first, crossfade_keyed_into_first, downsample_half,
    plan_scale_lock, SeamRepair,
};
use crate::manifest::{ActionSlice, FlipbookAtlasMeta, FlipbookLayout, SliceKey};
use crate::matte::refine::pad_frame;
use crate::matte::{
    key_clip, ClipMatte, KeyInputs, MatteSpec, OpaqueReason, StateMatte, PER_MILLE,
};
use crate::plates::{bake_plated_clip, PlatedRequest, PlatesSpec};
use crate::prompts::{atlas_loops, MAX_ATLAS_STRIP_HEIGHT};
use crate::provenance::{FrameSampling, SeamRecord};
use image::RgbaImage;
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Maximum texture dimension in pixels that WebGPU guarantees: the one limit the loop policy's
/// frame budget and the provenance record also use.
const MAX_STRIP_HEIGHT: u32 = MAX_ATLAS_STRIP_HEIGHT;

/// Default location of the `ffprobe` executable.
pub const DEFAULT_FFPROBE_PATH: &str = "/usr/bin/ffprobe";

/// Measured properties of a video file that passed [`probe_video`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoProbe {
    /// Width of the first video stream in pixels.
    pub width: u32,
    /// Height of the first video stream in pixels.
    pub height: u32,
    /// Container duration in seconds.
    pub duration_seconds: f64,
    /// Number of video packets actually read from the file.
    pub packets: u64,
}

/// Verifies with `ffprobe` that `video_path` is a complete video and measures it.
///
/// Every packet of the first video stream is read. A container header can survive truncation,
/// so the packets read must also match the frame count that the header declares, if any.
/// Only local file access is allowed, because the file may be an untrusted download and some
/// container formats can reference URLs.
///
/// # Errors
/// Returns [`BakerError::FfmpegNotFound`] if `ffprobe_path` does not exist, or
/// [`BakerError::VideoValidationFailed`] if the file is not a complete video.
pub fn probe_video(ffprobe_path: &Path, video_path: &Path) -> Result<VideoProbe, BakerError> {
    if !ffprobe_path.exists() {
        return Err(BakerError::FfmpegNotFound {
            path: ffprobe_path.to_path_buf(),
        });
    }
    let invalid = |reason: String| BakerError::VideoValidationFailed {
        path: video_path.to_path_buf(),
        reason,
    };

    let output = Command::new(ffprobe_path)
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args(["-count_packets", "-select_streams", "v:0"])
        .args(["-show_entries"])
        .arg("stream=width,height,nb_frames,nb_read_packets:format=duration")
        .args(["-of", "json", "-i"])
        .arg(video_path)
        .output()
        .map_err(|source| BakerError::Io {
            path: ffprobe_path.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(invalid(format!(
            "ffprobe rejected it: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }

    let report: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let stream = report
        .get("streams")
        .and_then(|streams| streams.get(0))
        .ok_or_else(|| invalid("it has no video stream".into()))?;
    let number = |value: Option<&serde_json::Value>| -> Option<u64> {
        value.and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
    };
    let dimension = |field: &str| {
        number(stream.get(field))
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
            .ok_or_else(|| invalid(format!("its video stream has no valid {field}")))
    };
    let width = dimension("width")?;
    let height = dimension("height")?;

    let duration_seconds = report
        .pointer("/format/duration")
        .and_then(serde_json::Value::as_str)
        .and_then(|text| text.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .ok_or_else(|| invalid("it has no positive duration".into()))?;

    let packets = number(stream.get("nb_read_packets")).unwrap_or(0);
    if packets == 0 {
        return Err(invalid("no video packets could be read".into()));
    }
    if let Some(declared) = number(stream.get("nb_frames")) {
        if declared != packets {
            return Err(invalid(format!(
                "it is truncated: the header declares {declared} frames but {packets} were read"
            )));
        }
    }

    Ok(VideoProbe {
        width,
        height,
        duration_seconds,
        packets,
    })
}

/// Configuration parameters for FFmpeg extraction and scaling of a single clip
/// ([`extract_and_pack_video`]), which always takes the centred square of the clip
/// ([`BakeFraming::CenterCrop`]).
#[derive(Debug, Clone)]
pub struct FfmpegExtractConfig {
    /// Path to the FFmpeg executable binary.
    pub ffmpeg_path: PathBuf,
    /// Target width and height in pixels for the square centre-cropped frames (e.g. 192 or 256).
    pub target_size: u32,
    /// Target playback framerate (e.g. 15 or 24 FPS) for temporal downsampling.
    pub target_fps: u32,
}

impl Default for FfmpegExtractConfig {
    fn default() -> Self {
        Self {
            ffmpeg_path: PathBuf::from("/usr/bin/ffmpeg"),
            target_size: 256,
            target_fps: 24,
        }
    }
}

/// Chooses `wanted` frame indices spread evenly over `0..available`.
///
/// When frames must be dropped the result always includes the first and the last frame, or
/// just the first if `wanted` is 1. When `wanted >= available`, every index is returned.
#[must_use]
pub fn evenly_spaced_indices(available: usize, wanted: usize) -> Vec<usize> {
    if wanted >= available {
        return (0..available).collect();
    }
    if wanted <= 1 {
        return vec![0; wanted];
    }
    (0..wanted)
        .map(|step| step * (available - 1) / (wanted - 1))
        .collect()
}

/// Chooses at most `wanted` frame indices spread evenly over one loop of a clip of `available`
/// frames (plan `docs/plans/2026-11-04-veo-seamless-loops.md`, D-5).
///
/// A looping state plays its last kept frame and then its first again, so the clip's final
/// frame stands for the restart (for a clip pinned to end on its start picture it shows the
/// same picture as frame 0). It is therefore left out, and index `i` is
/// `i · (available - 1) / wanted` for `i` in `0..wanted`: every step, the wrap from the last
/// kept index back to `available - 1` included, is `(available - 1) / wanted` rounded down or
/// up. When `wanted` is at least `available - 1`, every frame but the final one is returned; a
/// one-frame clip returns that frame.
#[must_use]
pub fn evenly_spaced_loop_indices(available: usize, wanted: usize) -> Vec<usize> {
    if available == 0 || wanted == 0 {
        return Vec::new();
    }
    let period = available - 1;
    if period == 0 {
        return vec![0];
    }
    if wanted >= period {
        return (0..period).collect();
    }
    (0..wanted).map(|step| step * period / wanted).collect()
}

/// The indices of the frames a clip of `available` output frames keeps within `budget`,
/// spread over its whole duration ([`evenly_spaced_indices`]). See the module docs.
pub(crate) fn span_indices(available: usize, budget: usize, label: &str, fps: u32) -> Vec<usize> {
    if available > budget {
        eprintln!(
            "    Note: '{label}' has {available} frames at {fps} fps but the texture budget allows {budget}. \
             Sampling evenly across the whole clip, about 1 frame in {}; the manifest keeps its real \
             duration. Use a smaller frame size to keep more frames.",
            available.div_ceil(budget.max(1))
        );
    }
    evenly_spaced_indices(available, budget)
}

/// Returns the PNG and manifest paths for an atlas, refusing a name that is not one safe file
/// name component, so that output stays inside `output_dir`.
///
/// # Errors
/// Returns [`BakerError::ValidationFailed`] for an empty name, separators or traversal.
pub fn atlas_output_paths(
    output_dir: &Path,
    atlas_name: &str,
) -> Result<(PathBuf, PathBuf), BakerError> {
    crate::media::media_paths(output_dir, atlas_name).map_err(|error| {
        BakerError::ValidationFailed {
            name: atlas_name.to_string(),
            reason: error.to_string(),
        }
    })
}

/// Extracts frames from a video file, centre-crops them to a 1:1 square
/// ([`BakeFraming::CenterCrop`]), scales, and packs them into a PNG vertical strip.
///
/// # Arguments
/// - `video_path`: Source video file (`.mp4`, `.webm`, etc.) on disk.
/// - `output_png_path`: Target filesystem destination for the composited vertical strip PNG.
/// - `output_meta_path`: Target filesystem destination for the `.flipbook.ron` manifest.
/// - `atlas_name`: Semantic identifier for this atlas (e.g. `"concept_video"`).
/// - `config`: Extraction parameters including frame dimensions and framerate.
/// - `actions_mapping`: Optional custom mapping of [`AnimState`] to [`ActionSlice`]. If empty,
///   the whole clip becomes a single [`AnimState::Idle`] action and no other action is listed.
///
/// # Errors
/// Returns [`BakerError::FfmpegNotFound`] if the binary is absent, [`BakerError::FfmpegExecutionFailed`]
/// if FFmpeg exits with an error, [`BakerError::ImageProcessing`] on compositing failure,
/// or [`BakerError::Io`] on filesystem read/write errors.
pub fn extract_and_pack_video(
    video_path: &Path,
    output_png_path: &Path,
    output_meta_path: &Path,
    atlas_name: &str,
    config: &FfmpegExtractConfig,
    actions_mapping: BTreeMap<AnimState, ActionSlice>,
) -> Result<FlipbookAtlasMeta, BakerError> {
    if !config.ffmpeg_path.exists() {
        return Err(BakerError::FfmpegNotFound {
            path: config.ffmpeg_path.clone(),
        });
    }

    if !video_path.exists() {
        return Err(BakerError::Io {
            path: video_path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Video source file does not exist at {}",
                    video_path.display()
                ),
            ),
        });
    }

    // PERFORMANCE RATIONALE:
    // Why: WebGPU and standard desktop GPU drivers enforce `max_texture_dimension_2d <= 16384` pixels.
    // What: We keep at most `16384 / config.target_size` vertically stacked frames, sampled across
    // the whole clip (e.g., 32 frames at 512x512 = 16384 px, or 64 frames at 256x256 = 16384 px).
    // Trade-off: Bounds temporal resolution to the hardware texture limit while guaranteeing zero
    // GPU texture allocation panics across Vulkan, Metal, DX12, and WebGPU.
    let max_frames = (MAX_STRIP_HEIGHT / config.target_size.max(1)) as usize;
    let request = DecodeRequest {
        framing: BakeFraming::CenterCrop,
        frame_size: config.target_size,
        fps: config.target_fps,
        supersampled: false,
    };
    let decoded = decode_clip(&config.ffmpeg_path, video_path, request, |available| {
        span_indices(available, max_frames, atlas_name, config.target_fps)
    })?;
    let decoded_frames = decoded.output_frames;
    let total_frames = decoded.frames.len() as u32;
    let packed_strip = pack_strip(atlas_name, &decoded.frames, config.target_size)?;

    // Ensure output parent directory exists
    if let Some(parent) = output_png_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| BakerError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    if let Some(parent) = output_meta_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| BakerError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    packed_strip
        .save(output_png_path)
        .map_err(|source| BakerError::ImageProcessing {
            path: output_png_path.to_path_buf(),
            source,
        })?;

    // A lone clip says nothing about any other action, so no other action is claimed for it.
    // A caller's own mapping cuts the clip into ranges whose lengths only the caller knows, so
    // only the whole-clip Idle slice records the clip's duration.
    let mut actions = actions_mapping;
    if actions.is_empty() {
        actions.insert(
            AnimState::Idle,
            ActionSlice {
                start_frame: 0,
                frame_count: total_frames,
                looping: true,
                hold_last_frame: false,
                duration_ms: clip_duration_ms(
                    decoded_frames,
                    config.target_fps,
                    FrameSampling::Span,
                    atlas_name,
                )?,
            },
        );
    }

    let meta = FlipbookAtlasMeta {
        name: atlas_name.to_string(),
        frame_width: config.target_size,
        frame_height: config.target_size,
        fps: config.target_fps,
        total_frames,
        layout: FlipbookLayout::VerticalStrip,
        actions,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        alpha: crate::manifest::AtlasAlpha::Opaque,
    };

    meta.save_to_ron(output_meta_path)?;
    Ok(meta)
}

/// Bakes multiple video clips corresponding to sequential animation states into a single
/// vertical strip PNG and `.flipbook.ron` manifest.
///
/// Maps input video paths sequentially to [`AnimState::Idle`], [`AnimState::Walk`],
/// [`AnimState::Attack`], and [`AnimState::Die`]. Only those actions are listed in the manifest.
///
/// # Arguments
/// - `unit_name`: Semantic archetype name (e.g., `"marine"`, `"zealot"`).
/// - `video_paths`: Ordered slice of up to four video file paths, one per action above.
/// - `output_dir`: Directory where `<unit_name>.png` and `<unit_name>.flipbook.ron` will be created.
/// - `frame_size`: Square frame dimensions in pixels (e.g., 256 or 512).
/// - `fps`: Framerate for temporal downsampling.
///
/// # Errors
/// Returns [`BakerError::ValidationFailed`] for no paths or more than four, or [`BakerError`]
/// if FFmpeg execution fails or image files cannot be read or written.
pub fn bake_multi_action_videos<P: AsRef<Path>>(
    unit_name: &str,
    video_paths: &[P],
    output_dir: &Path,
    frame_size: u32,
    fps: u32,
) -> Result<FlipbookAtlasMeta, BakerError> {
    const DEFAULT_STATES: [AnimState; 4] = [
        AnimState::Idle,
        AnimState::Walk,
        AnimState::Attack,
        AnimState::Die,
    ];

    if video_paths.is_empty() {
        return Err(BakerError::ValidationFailed {
            name: unit_name.to_string(),
            reason: "At least one video path must be provided for multi-action baking".into(),
        });
    }

    if video_paths.len() > DEFAULT_STATES.len() {
        return Err(BakerError::ValidationFailed {
            name: unit_name.to_string(),
            reason: format!(
                "{} videos supplied but only {DEFAULT_STATES:?} can be mapped by position",
                video_paths.len()
            ),
        });
    }

    let clips: Vec<(AnimState, &P)> = DEFAULT_STATES.into_iter().zip(video_paths).collect();

    bake_multi_action_videos_with_states(unit_name, &clips, output_dir, frame_size, fps)
}

/// Bakes multiple video clips corresponding to explicit animation states into a single
/// vertical strip PNG and `.flipbook.ron` manifest, centre-cropping every frame
/// ([`BakeFraming::CenterCrop`]).
///
/// Every clip is represented from start to end, and the manifest lists exactly the supplied
/// states. See the module docs and [`bake_framed_action_videos`], which this calls.
///
/// # Arguments
/// - `unit_name`: Semantic archetype name (e.g., `"marine"`, `"zealot"`).
/// - `clips`: Pairs of [`AnimState`] and source video path.
/// - `output_dir`: Directory where `<unit_name>.png` and `<unit_name>.flipbook.ron` will be created.
/// - `frame_size`: Square frame dimensions in pixels (e.g., 256 or 512).
/// - `fps`: Framerate for temporal downsampling.
///
/// # Errors
/// Returns [`BakerError`] if FFmpeg execution fails, image files cannot be read or written,
/// or validation invariants are violated.
pub fn bake_multi_action_videos_with_states<P: AsRef<Path>>(
    unit_name: &str,
    clips: &[(AnimState, P)],
    output_dir: &Path,
    frame_size: u32,
    fps: u32,
) -> Result<FlipbookAtlasMeta, BakerError> {
    let spec = FrameSpec {
        size: frame_size,
        fps,
        framing: BakeFraming::CenterCrop,
    };
    bake_framed_action_videos(unit_name, clips, output_dir, spec).map(|bake| bake.meta)
}

/// The frame geometry of an identity bake: square side, rate and framing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSpec {
    /// Side of each square frame, in pixels (e.g., 256 or 512).
    pub size: u32,
    /// Playback rate after temporal downsampling, in frames per second.
    pub fps: u32,
    /// How each clip frame is fitted into the square.
    pub framing: BakeFraming,
}

/// The frame budget of each state in an atlas of `frame_size`-pixel frames holding `states`
/// states: `(MAX_ATLAS_STRIP_HEIGHT / frame_size) / states`, at least 1.
///
/// The bake keeps at most this many frames of each clip, and `loop-check` measures the same
/// number, so the review judges the frames the atlas will hold.
#[must_use]
pub fn frames_per_state(frame_size: u32, states: usize) -> usize {
    let total = (MAX_STRIP_HEIGHT / frame_size.max(1)) as usize;
    (total / states.max(1)).max(1)
}

/// The result of [`bake_framed_action_videos`] and [`bake_repaired_action_videos`].
#[derive(Debug, Clone, PartialEq)]
pub struct FramedBake {
    /// The manifest written beside the atlas.
    pub meta: FlipbookAtlasMeta,
    /// The bar colour chosen for each state's clip (sRGB bytes), `None` where no bar was drawn
    /// (a centre crop, or a clip that already fills the square).
    pub bar_rgb: BTreeMap<AnimState, Option<[u8; 3]>>,
    /// What the seam repair did to each state's frames, `None` for a state baked without one.
    pub seam: BTreeMap<AnimState, Option<SeamRecord>>,
    /// The canonical decode of each state's clip.
    pub decode: BTreeMap<AnimState, DecodeRecord>,
    /// The matte of each state's clip; `None` for a bake without a [`MatteSpec`].
    pub matte: BTreeMap<AnimState, Option<StateMatte>>,
}

/// Bakes the clips of explicit animation states into one vertical strip PNG and
/// `.flipbook.ron` manifest, fitting each frame into the square as `spec.framing` says.
///
/// Every clip is represented from start to end, and the manifest lists exactly the supplied
/// states. Under a letterbox each clip gets one bar colour, measured over the frames it keeps.
/// No state gets a seam repair; see [`bake_repaired_action_videos`] and the module docs.
///
/// # Arguments
/// - `unit_name`: Atlas name, the identity's catalog slug.
/// - `clips`: Pairs of [`AnimState`] and source video path.
/// - `output_dir`: Directory where `<unit_name>.png` and `<unit_name>.flipbook.ron` will be created.
/// - `spec`: Frame side in pixels, rate in frames per second, and framing.
///
/// # Errors
/// Returns [`BakerError`] if FFmpeg execution fails, image files cannot be read or written,
/// or validation invariants are violated.
pub fn bake_framed_action_videos<P: AsRef<Path>>(
    unit_name: &str,
    clips: &[(AnimState, P)],
    output_dir: &Path,
    spec: FrameSpec,
) -> Result<FramedBake, BakerError> {
    bake_repaired_action_videos(unit_name, clips, output_dir, spec, &BTreeMap::new())
}

/// [`bake_framed_action_videos`] with a seam repair for each looping state `seams` names
/// ([`decode_repaired_clip`]); the other states bake exactly as without it, and an entry for a
/// state no clip shows is ignored.
///
/// # Errors
/// As [`bake_framed_action_videos`]; [`BakerError::ValidationFailed`] for a seam on a state
/// that does not loop (Attack, Constructing, Die), and [`BakerError::SeamRepairRefused`] for a
/// clip the scale lock cannot repair. Nothing is written on error.
pub fn bake_repaired_action_videos<P: AsRef<Path>>(
    unit_name: &str,
    clips: &[(AnimState, P)],
    output_dir: &Path,
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
) -> Result<FramedBake, BakerError> {
    bake_repaired_action_videos_with_matte(unit_name, clips, output_dir, spec, seams, None)
}

/// [`bake_repaired_action_videos`] with matte v2: each clip is keyed as `matte` says
/// ([`MatteSpec::treatment`]), or baked without a matte for `None`.
///
/// # Errors
/// As [`bake_repaired_action_videos`], and [`BakerError::Matte`] for an invalid spec or a clip
/// the matte refuses. Nothing is written on error.
pub fn bake_repaired_action_videos_with_matte<P: AsRef<Path>>(
    unit_name: &str,
    clips: &[(AnimState, P)],
    output_dir: &Path,
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
    matte: Option<&MatteSpec>,
) -> Result<FramedBake, BakerError> {
    let slices: Vec<(SliceKey, &Path)> = clips
        .iter()
        .map(|(state, path)| (SliceKey::Action(*state), path.as_ref()))
        .collect();
    let baked = bake_slices_with_matte(unit_name, &slices, output_dir, spec, seams, matte)?;
    Ok(FramedBake {
        meta: baked.meta,
        bar_rgb: by_state(baked.bar_rgb),
        seam: by_state(baked.seam),
        decode: by_state(baked.decode),
        matte: by_state(baked.matte),
    })
}

/// The entries of `map` keyed by an action, rekeyed by its state; damaged variants and morphs
/// are left out.
fn by_state<T>(map: BTreeMap<SliceKey, T>) -> BTreeMap<AnimState, T> {
    map.into_iter()
        .filter_map(|(slot, value)| match slot {
            SliceKey::Action(state) => Some((state, value)),
            SliceKey::Damaged(_) | SliceKey::Morph(_) => None,
        })
        .collect()
}

/// The result of [`bake_slices`]: [`FramedBake`] keyed by slice, so that it also covers the
/// morphs of a mode atlas.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceBake {
    /// The manifest written beside the atlas.
    pub meta: FlipbookAtlasMeta,
    /// The bar colour chosen for each slice's clip, as in [`FramedBake::bar_rgb`].
    pub bar_rgb: BTreeMap<SliceKey, Option<[u8; 3]>>,
    /// What the seam repair did to each slice's frames, as in [`FramedBake::seam`].
    pub seam: BTreeMap<SliceKey, Option<SeamRecord>>,
    /// The canonical decode of each slice's clip.
    pub decode: BTreeMap<SliceKey, DecodeRecord>,
    /// The matte of each slice's clip, as in [`FramedBake::matte`].
    pub matte: BTreeMap<SliceKey, Option<StateMatte>>,
}

/// Bakes one clip per slice into one vertical strip PNG and `.flipbook.ron` manifest: the
/// states into `actions`, the morphs of a mode atlas into `morphs` (plan
/// `2026-11-09-effect-visualization.md` WP13). This is [`bake_repaired_action_videos`] for any
/// slice; a morph plays once and holds its last frame, and cannot have a seam repair.
///
/// The clips are packed in the order given, each keeping at most
/// [`frames_per_state`]`(spec.size, clips.len())` frames.
///
/// # Errors
/// As [`bake_repaired_action_videos`], and [`BakerError::ValidationFailed`] for a slice given
/// twice. Nothing is written on error.
pub fn bake_slices(
    unit_name: &str,
    clips: &[(SliceKey, &Path)],
    output_dir: &Path,
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
) -> Result<SliceBake, BakerError> {
    bake_slices_with_matte(unit_name, clips, output_dir, spec, seams, None)
}

/// [`bake_slices`] with matte v2 ([`bake_repaired_action_videos_with_matte`]); `unit_name` is
/// the atlas name a `per_clip` entry may name.
///
/// # Errors
/// As [`bake_slices`], and [`BakerError::Matte`] for an invalid spec or a refused clip.
pub fn bake_slices_with_matte(
    unit_name: &str,
    clips: &[(SliceKey, &Path)],
    output_dir: &Path,
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
    matte_spec: Option<&MatteSpec>,
) -> Result<SliceBake, BakerError> {
    bake_slices_with_plates(
        unit_name,
        clips,
        output_dir,
        spec,
        seams,
        (matte_spec, None),
    )
}

/// The pre-matted alpha plates of a bake (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-4):
/// the `plates` spec and the plate-set directory of each plated slice.
#[derive(Debug, Clone, Copy)]
pub struct PlatesInputs<'a> {
    /// The `plates` block of `media_style.ron`.
    pub spec: &'a PlatesSpec,
    /// Slice → plate-set directory; a slice not named here is baked as without plates.
    pub sets: &'a BTreeMap<SliceKey, PathBuf>,
}

/// [`bake_slices_with_matte`] with pre-matted alpha plates for the slices `plates` names: such a
/// slice skips the keyer, its plates are checked (P-1 to P-7) and its colour unmixed
/// ([`bake_plated_clip`]); the others bake as [`bake_slices_with_matte`] bakes them. The
/// manifest says `alpha: Straight` when any slice is keyed or plated.
///
/// # Errors
/// As [`bake_slices_with_matte`]; [`BakerError::Plates`] for a refused plate set, and
/// [`BakerError::ValidationFailed`] for plates of a slice no clip shows. Nothing is written on
/// error.
pub fn bake_slices_with_plates(
    unit_name: &str,
    clips: &[(SliceKey, &Path)],
    output_dir: &Path,
    spec: FrameSpec,
    seams: &BTreeMap<AnimState, SeamRepair>,
    (matte_spec, plates): (Option<&MatteSpec>, Option<PlatesInputs<'_>>),
) -> Result<SliceBake, BakerError> {
    check_alpha_inputs(unit_name, clips, (matte_spec, plates))?;
    let (output_png_path, output_meta_path) = atlas_output_paths(output_dir, unit_name)?;
    let ffmpeg_path = PathBuf::from("/usr/bin/ffmpeg");
    if !ffmpeg_path.exists() {
        return Err(BakerError::FfmpegNotFound { path: ffmpeg_path });
    }
    if clips.is_empty() {
        return Err(BakerError::ValidationFailed {
            name: unit_name.to_string(),
            reason: "No action clips provided for multi-action baking".into(),
        });
    }
    if let Some(state) = seams.keys().find(|state| !atlas_loops(**state)) {
        return Err(BakerError::ValidationFailed {
            name: unit_name.to_string(),
            reason: format!("{state:?} does not loop, so it cannot have a seam repair"),
        });
    }

    let max_frames_per_clip = frames_per_state(spec.size, clips.len());

    let mut packed = Vec::with_capacity(clips.len());
    let mut bar_rgb = BTreeMap::new();
    let mut seam = BTreeMap::new();
    let mut decode = BTreeMap::new();
    let mut matte = BTreeMap::new();
    let mut all_frames: Vec<RgbaImage> = Vec::new();
    for (slot, video_path) in clips {
        if bar_rgb.contains_key(slot) {
            return Err(BakerError::ValidationFailed {
                name: unit_name.to_string(),
                reason: format!("the {slot} slice is given twice"),
            });
        }
        // A damaged variant takes its base state's repair (plan
        // `2026-12-16-damaged-media-state.md`, D-1); a morph has none.
        let repair = slot
            .base_state()
            .and_then(|state| seams.get(&state).copied());
        // PERFORMANCE RATIONALE:
        // Why: WebGPU limits 2D texture dimensions to 16384 pixels.
        // What: We keep max_frames_per_clip = (16384 / frame_size) / K frames, sampled across each clip.
        // Trade-off: Guarantees total strip height <= 16384 px across any number of action clips,
        // at the cost of temporal resolution in clips that exceed their share.
        let plated = plates.and_then(|plates| {
            plates
                .sets
                .get(slot)
                .map(|dir| (plates.spec, dir.as_path()))
        });
        let prepared = prepare_slice(
            &ffmpeg_path,
            (unit_name, *slot, video_path),
            spec,
            (max_frames_per_clip, repair),
            (matte_spec, plated),
        )?;
        bar_rgb.insert(*slot, prepared.bar_rgb);
        seam.insert(*slot, prepared.seam);
        decode.insert(*slot, prepared.decode);
        matte.insert(*slot, prepared.matte);
        let start = all_frames.len() as u32;
        let count = prepared.frames.len() as u32;
        packed.push((*slot, pack_slot(*slot, start, count, prepared.duration_ms)));
        all_frames.extend(prepared.frames);
    }

    let mut meta = FlipbookAtlasMeta {
        name: unit_name.to_string(),
        frame_width: spec.size,
        frame_height: spec.size,
        fps: spec.fps,
        total_frames: all_frames.len() as u32,
        layout: FlipbookLayout::VerticalStrip,
        actions: BTreeMap::new(),
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        alpha: atlas_alpha(&matte),
    };
    for (slot, slice) in packed {
        meta.insert_slice(slot, slice);
    }
    write_atlas(
        &meta,
        &all_frames,
        output_dir,
        &output_png_path,
        &output_meta_path,
    )?;
    Ok(SliceBake {
        meta,
        bar_rgb,
        seam,
        decode,
        matte,
    })
}

/// The atlas's alpha: straight when any slice is keyed or plated (its frames carry real
/// transparency), opaque otherwise.
fn atlas_alpha(matte: &BTreeMap<SliceKey, Option<StateMatte>>) -> crate::manifest::AtlasAlpha {
    let carries_alpha = matte.values().any(|record| {
        matches!(
            record,
            Some(StateMatte::Keyed { .. } | StateMatte::Plates { .. })
        )
    });
    if carries_alpha {
        crate::manifest::AtlasAlpha::Straight
    } else {
        crate::manifest::AtlasAlpha::Opaque
    }
}

/// Validates the matte spec and the plates spec, and refuses plates for a slice no clip shows.
fn check_alpha_inputs(
    unit_name: &str,
    clips: &[(SliceKey, &Path)],
    (matte_spec, plates): (Option<&MatteSpec>, Option<PlatesInputs<'_>>),
) -> Result<(), BakerError> {
    if let Some(matte_spec) = matte_spec {
        matte_spec.validate()?;
    }
    if let Some(plates) = plates {
        plates.spec.validate()?;
        if let Some(slot) = plates
            .sets
            .keys()
            .find(|slot| !clips.iter().any(|(s, _)| s == *slot))
        {
            return Err(BakerError::ValidationFailed {
                name: unit_name.to_string(),
                reason: format!("plates are given for the {slot} slice, which no clip shows"),
            });
        }
    }
    Ok(())
}

/// One slice's square frames and what was done to them.
struct PreparedSlice {
    frames: Vec<RgbaImage>,
    bar_rgb: Option<[u8; 3]>,
    seam: Option<SeamRecord>,
    decode: DecodeRecord,
    matte: Option<StateMatte>,
    duration_ms: Option<u32>,
}

/// Decodes and repairs one slice's clip ([`decode_repaired_content`]), keys it as `matte_spec`
/// says, and completes its frames to squares: transparent bars for a keyed clip
/// ([`keyed_to_square`]), the measured bar colour otherwise ([`frame_to_square`]).
fn prepare_slice(
    ffmpeg_path: &Path,
    (atlas, slot, video_path): (&str, SliceKey, &Path),
    spec: FrameSpec,
    (budget, repair): (usize, Option<SeamRepair>),
    (matte_spec, plated): (Option<&MatteSpec>, Option<(&PlatesSpec, &Path)>),
) -> Result<PreparedSlice, BakerError> {
    let label = format!("{atlas} {slot}");
    if let Some((plates_spec, plates_dir)) = plated {
        let request = PlatedRequest {
            ffmpeg: ffmpeg_path,
            clip: video_path,
            plates: plates_dir,
            spec: plates_spec,
            label: &label,
            budget,
            seam: repair,
        };
        let plated = bake_plated_clip(request, spec)?;
        return Ok(PreparedSlice {
            frames: keyed_to_square(plated.frames, spec.size)?,
            bar_rgb: None,
            seam: plated.seam,
            decode: plated.decode,
            matte: Some(plated.matte),
            duration_ms: plated.duration_ms,
        });
    }
    let mut content =
        decode_repaired_source(ffmpeg_path, video_path, spec, budget, &label, repair)?;
    let crossfade = content
        .seam
        .map_or(0, |seam| usize::from(seam.crossfade_frames));
    let stem = video_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let treatment = matte_spec.map(|matte_spec| (matte_spec, matte_spec.treatment(atlas, stem)));
    let (frames, bar_rgb, matte) = match treatment {
        Some((matte_spec, ClipMatte::Key(key))) => {
            let file = video_path.file_name().unwrap_or_default().to_string_lossy();
            let clip = format!("{label} ({file})");
            let keyed = key_clip(&content.frames, &key, matte_spec, content.inputs, &clip)?;
            let frames = keyed_crossfade(keyed.frames, crossfade, matte_spec.pad_px)
                .map_err(|error| relabel(error, &label))?;
            let record = StateMatte::Keyed {
                spec_sha256: matte_spec.clip_sha256(&key),
                key_oklab_milli: keyed.measurement.key_oklab_milli(),
                noise_milli: keyed.measurement.noise_milli(),
                coverage_permille: coverage_permille(&frames),
            };
            let frames = keyed_to_square(frames, spec.size)?;
            (frames, None, Some(record))
        }
        Some((_, ClipMatte::Opaque)) => {
            crossfade_into_first(&mut content.frames, crossfade)
                .map_err(|error| relabel(error, &label))?;
            let framed = frame_to_square(content.frames, spec.size, spec.framing)?;
            let record = StateMatte::Opaque {
                reason: OpaqueReason::PerClipOpaque,
            };
            (framed.frames, framed.bar_rgb, Some(record))
        }
        None => {
            crossfade_into_first(&mut content.frames, crossfade)
                .map_err(|error| relabel(error, &label))?;
            let framed = frame_to_square(content.frames, spec.size, spec.framing)?;
            (framed.frames, framed.bar_rgb, None)
        }
    };
    Ok(PreparedSlice {
        frames,
        bar_rgb,
        seam: content.seam,
        decode: content.decode,
        matte,
        duration_ms: content.duration_ms,
    })
}

/// The keyed cross-fade of A3.2 on a keyed clip's frames: the last `crossfade` frames blended
/// toward frame 0 as straight RGBA, then padded again (D-7).
///
/// # Errors
/// As [`crossfade_keyed_into_first`].
pub fn keyed_crossfade(
    mut frames: Vec<RgbaImage>,
    crossfade: usize,
    pad_px: u32,
) -> Result<Vec<RgbaImage>, BakerError> {
    crossfade_keyed_into_first(&mut frames, crossfade)?;
    let count = frames.len();
    for frame in &mut frames[count - crossfade.min(count)..] {
        pad_frame(frame, pad_px);
    }
    Ok(frames)
}

/// Opaque pixels of `frames` per mille of all their pixels, rounded down: the coverage a keyed
/// state's record holds (counted on the stored frames, A2.5).
fn coverage_permille(frames: &[RgbaImage]) -> u32 {
    let opaque: u64 = frames
        .iter()
        .flat_map(|frame| frame.pixels())
        .map(|pixel| u64::from(pixel[3] == u8::MAX))
        .sum();
    let total: u64 = frames
        .iter()
        .map(|frame| u64::from(frame.width()) * u64::from(frame.height()))
        .sum();
    u32::try_from(opaque * u64::from(PER_MILLE) / total.max(1)).unwrap_or(u32::MAX)
}

/// Packs `frames` into the strip PNG and writes it and `meta` to their paths in `output_dir`.
///
/// # Errors
/// Returns [`BakerError`] if the strip is too tall or a file cannot be written.
fn write_atlas(
    meta: &FlipbookAtlasMeta,
    frames: &[RgbaImage],
    output_dir: &Path,
    png_path: &Path,
    meta_path: &Path,
) -> Result<(), BakerError> {
    let packed_strip = pack_strip(&meta.name, frames, meta.frame_width)?;
    std::fs::create_dir_all(output_dir).map_err(|source| BakerError::Io {
        path: output_dir.to_path_buf(),
        source,
    })?;
    packed_strip
        .save(png_path)
        .map_err(|source| BakerError::ImageProcessing {
            path: png_path.to_path_buf(),
            source,
        })?;
    meta.save_to_ron(meta_path)
}

/// Decodes one clip at `spec.size` and `spec.fps`, keeps at most `budget` frames spread over
/// the whole clip, and completes them to squares as `spec.framing` says.
///
/// This is the one path from a clip to shipped square frames: the bake and the reviewer's
/// framed contact sheet both use it, the bake through [`decode_repaired_clip`]. `label` names
/// the clip in the budget note.
///
/// # Errors
/// Returns [`BakerError::Io`] for a missing clip, FFmpeg errors, image errors, and
/// [`BakerError::ValidationFailed`] for frames that cannot be framed.
pub fn decode_framed_clip(
    ffmpeg_path: &Path,
    video_path: &Path,
    spec: FrameSpec,
    budget: usize,
    label: &str,
) -> Result<FramedFrames, BakerError> {
    decode_repaired_clip(ffmpeg_path, video_path, spec, budget, label, None).map(|clip| clip.framed)
}

/// One clip's square frames and the seam repair done on them.
#[derive(Debug, Clone, PartialEq)]
pub struct RepairedClip {
    /// The square frames and bar colour, as [`decode_framed_clip`] returns them.
    pub framed: FramedFrames,
    /// What the repair did, `None` when no seam was asked for.
    pub seam: Option<SeamRecord>,
    /// Width and height in pixels of the clip's own pixels inside each square frame, which
    /// [`frame_to_square`] centres; the rest are bars. Equal to the square under a centre
    /// crop.
    pub content_size: (u32, u32),
    /// Real play time of the kept frames in milliseconds ([`clip_duration_ms`]), `None` for a
    /// clip that decodes to a single frame, such as a still image.
    pub duration_ms: Option<u32>,
    /// The record of the canonical decode: the raw stream's hash, the decoder and the colour
    /// conversion ([`crate::canonical_decode::DecodeRecord`]).
    pub decode: DecodeRecord,
}

/// The real play time, in milliseconds, of a slice sampled from a clip that decodes to
/// `decoded_frames` frames at `fps` frames per second (plan
/// `docs/plans/2026-11-04-battle-flipbook-animation.md`, D-6): the value
/// [`ActionSlice::duration_ms`] records.
///
/// The kept frames are spread over the clip ([`evenly_spaced_indices`] or
/// [`evenly_spaced_loop_indices`]), so this is the time the clip itself takes, whatever the
/// number kept:
/// - [`FrameSampling::Span`] keeps the first and the last frame, and the last is shown for one
///   frame time like every other, so the slice lasts `decoded_frames / fps`.
/// - [`FrameSampling::Loop`] leaves out the final frame, which stands for the restart, so one
///   pass lasts the loop period `(decoded_frames - 1) / fps`.
///
/// Both are within one decoded frame of the clip's length. The result is rounded to the
/// nearest millisecond and is at least 1. A clip of one decoded frame (a still image) has no
/// length to play at, and gives `None`, as does a rate of 0.
///
/// # Errors
/// Returns [`BakerError::ValidationFailed`] naming `label` if the duration does not fit a
/// `u32` of milliseconds (a clip longer than 49 days).
pub fn clip_duration_ms(
    decoded_frames: usize,
    fps: u32,
    sampling: FrameSampling,
    label: &str,
) -> Result<Option<u32>, BakerError> {
    if decoded_frames <= 1 || fps == 0 {
        return Ok(None);
    }
    let played_frames = match sampling {
        FrameSampling::Span => decoded_frames,
        FrameSampling::Loop => decoded_frames - 1,
    };
    let fps = u128::from(fps);
    let rounded = (played_frames as u128 * 1000 + fps / 2) / fps;
    u32::try_from(rounded.max(1))
        .map(Some)
        .map_err(|_| BakerError::ValidationFailed {
            name: label.to_string(),
            reason: format!(
                "{played_frames} frames at {fps} fps last longer than {} ms",
                u32::MAX
            ),
        })
}

/// [`decode_framed_clip`], with the seam repair `seam` asks for (plan
/// `docs/plans/2026-11-04-veo-seamless-loops.md`, D-5).
///
/// Without a seam this is exactly [`decode_framed_clip`]. With one, on the kept frames and
/// before they are completed to squares:
/// 1. **Loop sampling:** the frames are chosen by [`evenly_spaced_loop_indices`].
/// 2. **Scale lock** (if `seam.scale_lock`): the clip is decoded at twice the size
///    ([`BakeFraming::decode_geometry_supersampled`]), [`plan_scale_lock`] fits the camera zoom,
///    [`apply_scale_lock`] enlarges every frame to the most zoomed-in framing, and
///    [`downsample_half`] brings the frames to the frame size.
/// 3. **Cross-fade:** the last `seam.crossfade_frames` frames are blended toward frame 0
///    ([`crossfade_into_first`]).
///
/// At most `budget` frames are kept, as without a repair; when the whole clip fits the budget,
/// its final frame is left out.
///
/// # Errors
/// As [`decode_framed_clip`]; [`BakerError::SeamRepairRefused`] when the scale lock refuses
/// the clip, and [`BakerError::ValidationFailed`] for a cross-fade longer than allowed.
pub fn decode_repaired_clip(
    ffmpeg_path: &Path,
    video_path: &Path,
    spec: FrameSpec,
    budget: usize,
    label: &str,
    seam: Option<SeamRepair>,
) -> Result<RepairedClip, BakerError> {
    let content = decode_repaired_content(ffmpeg_path, video_path, spec, budget, label, seam)?;
    let content_size = content_size_of(&content.frames, spec.size);
    Ok(RepairedClip {
        framed: frame_to_square(content.frames, spec.size, spec.framing)?,
        seam: content.seam,
        content_size,
        duration_ms: content.duration_ms,
        decode: content.decode,
    })
}

/// A clip's kept and repaired frames before they are completed to squares: the clip's own
/// pixels, which matte v2 keys.
#[derive(Debug, Clone, PartialEq)]
pub struct RepairedContent {
    /// The kept frames at the decode geometry, after the seam repair, opaque.
    pub frames: Vec<RgbaImage>,
    /// What the repair did, `None` when no seam was asked for.
    pub seam: Option<SeamRecord>,
    /// As [`RepairedClip::duration_ms`].
    pub duration_ms: Option<u32>,
    /// As [`RepairedClip::decode`].
    pub decode: DecodeRecord,
    /// What the matte needs of the decode: its matrix's luma weights and its 4:2:0 chroma reach
    /// at the kept frames' scale (plan 2026-11-30-unit-matte-v2, Amendment 3, A3.3).
    pub inputs: KeyInputs,
}

/// [`decode_repaired_clip`] without the last step: the frames are not completed to squares.
///
/// # Errors
/// As [`decode_repaired_clip`].
pub fn decode_repaired_content(
    ffmpeg_path: &Path,
    video_path: &Path,
    spec: FrameSpec,
    budget: usize,
    label: &str,
    seam: Option<SeamRepair>,
) -> Result<RepairedContent, BakerError> {
    let mut content = decode_repaired_source(ffmpeg_path, video_path, spec, budget, label, seam)?;
    let crossfade = content
        .seam
        .map_or(0, |seam| usize::from(seam.crossfade_frames));
    crossfade_into_first(&mut content.frames, crossfade).map_err(|error| relabel(error, label))?;
    Ok(content)
}

/// [`BakerError::ValidationFailed`] of a cross-fade, named after the clip.
fn relabel(error: BakerError, label: &str) -> BakerError {
    match error {
        BakerError::ValidationFailed { reason, .. } => BakerError::ValidationFailed {
            name: label.to_string(),
            reason,
        },
        other => other,
    }
}

/// [`decode_repaired_content`] before the cross-fade: the kept frames after loop sampling and
/// the scale lock, which matte v2 keys (A3.2). The seam record still names the cross-fade the caller applies: on opaque
/// frames ([`crossfade_into_first`]), or on keyed ones after the matte
/// ([`crossfade_keyed_into_first`], plan 2026-11-30-unit-matte-v2, Amendment 3, A3.2).
///
/// # Errors
/// As [`decode_repaired_content`], except the cross-fade's.
pub fn decode_repaired_source(
    ffmpeg_path: &Path,
    video_path: &Path,
    spec: FrameSpec,
    budget: usize,
    label: &str,
    seam: Option<SeamRepair>,
) -> Result<RepairedContent, BakerError> {
    let request = DecodeRequest {
        framing: spec.framing,
        frame_size: spec.size,
        fps: spec.fps,
        supersampled: seam.is_some_and(|seam| seam.scale_lock),
    };
    let Some(seam) = seam else {
        let decoded = decode_clip(ffmpeg_path, video_path, request, |available| {
            span_indices(available, budget, label, spec.fps)
        })?;
        let duration_ms =
            clip_duration_ms(decoded.output_frames, spec.fps, FrameSampling::Span, label)?;
        let inputs = key_inputs(
            (decoded.record.source, decoded.geometry),
            &decoded.frames,
            0,
        );
        return Ok(RepairedContent {
            frames: decoded.frames,
            seam: None,
            duration_ms,
            decode: decoded.record,
            inputs,
        });
    };
    let decoded = decode_clip(ffmpeg_path, video_path, request, |available| {
        loop_indices(available, budget, label, spec.fps)
    })?;
    let duration_ms =
        clip_duration_ms(decoded.output_frames, spec.fps, FrameSampling::Loop, label)?;
    let decode = (decoded.record.source, decoded.geometry);
    let (frames, scale_permille) = if seam.scale_lock {
        let plan = plan_scale_lock(&decoded.frames, label)?;
        let locked = apply_scale_lock(&decoded.frames, &plan);
        let frames: Vec<RgbaImage> = locked.iter().map(downsample_half).collect();
        (frames, plan.enlargement_permille())
    } else {
        (decoded.frames, 0)
    };
    let inputs = key_inputs(decode, &frames, scale_permille);
    Ok(RepairedContent {
        frames,
        seam: Some(SeamRecord {
            sampling: FrameSampling::Loop,
            scale_permille,
            crossfade_frames: seam.crossfade_frames,
            scale_lock: None,
        }),
        duration_ms,
        decode: decoded.record,
        inputs,
    })
}

/// The matte's inputs of a decode whose kept frames are `frames` (after any downsampling),
/// enlarged by `scale_permille` (A3.3). A still is read as RGB and gets BT.601's weights.
fn key_inputs(
    (source, decoded): (DecodedSource, DecodeGeometry),
    frames: &[RgbaImage],
    scale_permille: u32,
) -> KeyInputs {
    let matrix = match source {
        DecodedSource::Yuv { matrix, .. } => matrix,
        DecodedSource::Still => YuvMatrix::Bt601,
    };
    let (width, height) = frames
        .first()
        .map_or((decoded.width, decoded.height), RgbaImage::dimensions);
    let geometry = DecodeGeometry {
        width,
        height,
        ..decoded
    };
    KeyInputs::new(matrix, geometry, scale_permille)
}

/// The size of the decoded frames, or the square when there are none.
fn content_size_of(frames: &[RgbaImage], frame_size: u32) -> (u32, u32) {
    frames
        .first()
        .map_or((frame_size, frame_size), RgbaImage::dimensions)
}

/// The indices of the frames a looping clip of `available` output frames keeps within
/// `budget` ([`evenly_spaced_loop_indices`]), noting on stderr when frames are dropped beyond
/// the final one.
pub(crate) fn loop_indices(available: usize, budget: usize, label: &str, fps: u32) -> Vec<usize> {
    let period = available.saturating_sub(1);
    if period > budget {
        eprintln!(
            "    Note: '{label}' loops over {period} frames at {fps} fps but the texture budget allows {budget}. \
             Sampling evenly over the whole loop, about 1 frame in {}; the manifest keeps its real \
             duration. Use a smaller frame size to keep more frames.",
            period.div_ceil(budget.max(1))
        );
    }
    evenly_spaced_loop_indices(available, budget)
}

/// Describes where one action's frames sit in the strip and how they play back.
///
/// `start_frame` is the action's first frame index in the strip and `frame_count` its length,
/// both in frames; `duration_ms` is the clip's real play time ([`clip_duration_ms`]). Which
/// states loop is [`atlas_loops`], the one classification the loop policy
/// (`media_style.ron`) is also checked against; deaths and construction hold their last frame,
/// and attacks play once.
fn pack_action(
    state: AnimState,
    start_frame: u32,
    frame_count: u32,
    duration_ms: Option<u32>,
) -> ActionSlice {
    ActionSlice {
        start_frame,
        frame_count,
        looping: atlas_loops(state),
        hold_last_frame: matches!(state, AnimState::Die | AnimState::Constructing),
        duration_ms,
    }
}

/// The slice of `slot`: an action's, or a damaged variant's with its base state's loop and hold
/// treatment (plan `2026-12-16-damaged-media-state.md`, D-1), or a morph's.
fn pack_slot(
    slot: SliceKey,
    start_frame: u32,
    frame_count: u32,
    duration_ms: Option<u32>,
) -> ActionSlice {
    match slot.base_state() {
        Some(state) => pack_action(state, start_frame, frame_count, duration_ms),
        None => pack_morph(start_frame, frame_count, duration_ms),
    }
}

/// The slice of a morph: played once over the mode switch's channel, holding its last frame
/// until the stance changes.
fn pack_morph(start_frame: u32, frame_count: u32, duration_ms: Option<u32>) -> ActionSlice {
    ActionSlice {
        start_frame,
        frame_count,
        looping: false,
        hold_last_frame: true,
        duration_ms,
    }
}

/// Stacks square frames of `frame_size` pixels into one vertical strip, top to bottom.
///
/// # Errors
/// Returns [`BakerError::ValidationFailed`] naming `unit_name` if the strip would be taller than
/// the WebGPU 2D texture limit.
fn pack_strip(
    unit_name: &str,
    frames: &[RgbaImage],
    frame_size: u32,
) -> Result<RgbaImage, BakerError> {
    let total_frames = frames.len() as u32;
    let strip_height = frame_size.saturating_mul(total_frames);

    // PERFORMANCE RATIONALE:
    // Why: Standard WebGPU hardware drivers mandate max_texture_dimension_2d <= 16384 pixels.
    // What: We validate that the total height of the vertically stacked strip does not exceed 16384.
    // Trade-off: Guarantees 100% portable GPU texture allocation across all platforms.
    if strip_height > MAX_STRIP_HEIGHT {
        return Err(BakerError::ValidationFailed {
            name: unit_name.to_string(),
            reason: format!(
                "Total strip height ({strip_height} px for {total_frames} frames at {frame_size}x{frame_size}) exceeds WebGPU 2D texture limit of {MAX_STRIP_HEIGHT} px"
            ),
        });
    }

    let mut packed_strip = RgbaImage::new(frame_size, strip_height);
    for (i, frame_img) in frames.iter().enumerate() {
        let y_offset = (i as u32).saturating_mul(frame_size);
        // `replace`, not `overlay`: a keyed frame's straight alpha must reach the strip as it
        // is, not be blended onto the empty canvas.
        image::imageops::replace(&mut packed_strip, frame_img, 0, i64::from(y_offset));
    }
    Ok(packed_strip)
}

#[cfg(test)]
mod tests {
    use super::{clip_duration_ms, evenly_spaced_indices};
    use crate::error::BakerError;
    use crate::provenance::FrameSampling;

    #[test]
    fn a_spanned_clip_lasts_its_decoded_frames() {
        // A 4 s clip decoded at 15 fps.
        let ms = clip_duration_ms(60, 15, FrameSampling::Span, "probe");
        assert!(matches!(ms, Ok(Some(4000))), "{ms:?}");
    }

    #[test]
    fn a_looped_clip_lasts_its_loop_period() {
        // 61 decoded frames whose final one stands for the restart: 60 frame times.
        let ms = clip_duration_ms(61, 15, FrameSampling::Loop, "probe");
        assert!(matches!(ms, Ok(Some(4000))), "{ms:?}");
    }

    #[test]
    fn durations_round_to_the_nearest_millisecond_and_never_reach_zero() {
        assert!(matches!(
            clip_duration_ms(10, 3, FrameSampling::Span, "p"),
            Ok(Some(3333))
        ));
        assert!(matches!(
            clip_duration_ms(2, 3, FrameSampling::Span, "p"),
            Ok(Some(667))
        ));
        assert!(matches!(
            clip_duration_ms(2, 1_000_000, FrameSampling::Loop, "p"),
            Ok(Some(1))
        ));
    }

    #[test]
    fn a_still_or_a_zero_rate_has_no_duration() {
        for sampling in [FrameSampling::Span, FrameSampling::Loop] {
            assert!(matches!(clip_duration_ms(1, 15, sampling, "p"), Ok(None)));
            assert!(matches!(clip_duration_ms(0, 15, sampling, "p"), Ok(None)));
            assert!(matches!(clip_duration_ms(60, 0, sampling, "p"), Ok(None)));
        }
    }

    #[test]
    fn a_duration_beyond_u32_milliseconds_is_refused() {
        let frames = usize::try_from(u64::from(u32::MAX)).unwrap_or(usize::MAX);
        let refused = clip_duration_ms(frames, 1, FrameSampling::Span, "endless");
        assert!(
            matches!(&refused, Err(BakerError::ValidationFailed { name, .. }) if name == "endless"),
            "expected ValidationFailed, got {refused:?}"
        );
    }

    #[test]
    fn indices_cover_first_and_last_frame() {
        assert_eq!(evenly_spaced_indices(60, 10)[0], 0);
        assert_eq!(evenly_spaced_indices(60, 10)[9], 59);
        assert_eq!(evenly_spaced_indices(5, 2), vec![0, 4]);
    }

    #[test]
    fn indices_are_strictly_increasing_and_evenly_spread() {
        let indices = evenly_spaced_indices(1000, 7);
        assert_eq!(indices.len(), 7);
        for pair in indices.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((166..=167).contains(&gap), "uneven gap {gap}");
        }
    }

    #[test]
    fn nothing_is_dropped_within_budget() {
        assert_eq!(evenly_spaced_indices(3, 3), vec![0, 1, 2]);
        assert_eq!(evenly_spaced_indices(3, 9), vec![0, 1, 2]);
    }

    #[test]
    fn degenerate_requests_are_handled() {
        assert_eq!(evenly_spaced_indices(5, 1), vec![0]);
        assert_eq!(evenly_spaced_indices(5, 0), Vec::<usize>::new());
        assert_eq!(evenly_spaced_indices(0, 4), Vec::<usize>::new());
    }
}
