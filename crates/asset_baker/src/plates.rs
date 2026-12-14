//! Pre-matted alpha plates: the import of an outside matting tool's alpha and the baker's own
//! colour stage (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, D-1 to D-6).
//!
//! # Responsibility
//! - **Division of labour (D-1).** A matting tool outside the Rust build (`tools/matting/`, or
//!   a scratch script for the pilot) decides which pixel is subject, smoke or spark, and writes
//!   only the final 8-bit alpha of every source frame, with a record ([`record`]). This crate
//!   never runs Python or a model; it reads the tool's files, verifies their provenance, and
//!   computes the colour from its own canonical decode of the committed clip.
//! - **The colour stage (D-5).** [`backdrop`] fits the backdrop per frame and smooths it over
//!   time; [`unmix`] unmixes partly transparent pixels against it, clamps the edge ring's hue,
//!   checks that opaque interiors keep the decoded colour (P-4) and area-scales in
//!   premultiplied linear light.
//! - **The import checks (D-4).** P-1 and P-2 run before any pixel ([`record`],
//!   [`bake_plated_clip`]); [`checks`] measures P-3 and P-5 to P-7 on every source frame; P-8
//!   (accepted tools) is the strict audit's ([`PlatesSpec::accepts`]).
//! - **Data.** [`PlatesSpec`] is the `plates` block of `media_style.ron`; [`AlphaRoute`] the
//!   values of its `routes` block.
//!
//! # How it fits
//! `ffmpeg_importer` calls [`bake_plated_clip`] for a state baked with `--plates`, in place of
//! matte v4's keyer; the result is padded, cross-faded and squared like a keyed clip, and
//! provenance records a [`crate::matte::StateMatte::Plates`] with the figures of every check.
//! `asset_baker plates verify` and `asset_baker decode-frames` expose the same steps to the
//! tool.
//!
//! # Invariants
//! - **Bit-identical.** The same clip, plate set and spec give the same atlas bytes on every
//!   host: integer decode, checked-in colour tables, IEEE `+ − × ÷ sqrt` in a fixed order. A
//!   state whose seam repair applies a scale lock adds `loop_metrics`' zoom fit and its
//!   magnification (`ln`, `exp`), which give the same bytes on the same platform, as for opaque
//!   states.
//! - **No identity, model or tool is named in code.** Ids are opaque data (charter §3.3).
//! - **No fallback.** A refused plate set is refused; the state is never keyed or baked opaque
//!   instead (stop rule S-P5).

pub mod backdrop;
pub mod checks;
pub mod record;
pub mod unmix;

use crate::canonical_decode::colour::linear_to_srgb;
use crate::canonical_decode::{decode_native, output_sources, DecodeRecord, DecodeRequest};
use crate::error::BakerError;
use crate::ffmpeg_importer::{clip_duration_ms, keyed_crossfade, FrameSpec};
use crate::ledger::sha256_hex;
use crate::loop_metrics::{apply_scale_lock_premultiplied, plan_scale_lock, SeamRepair};
use crate::matte::refine::pad_frame;
use crate::provenance::{FrameSampling, SeamRecord};
use backdrop::Backdrop;
use checks::{CheckAccumulator, NoiseAccumulator, PlatesChecks};
use image::RgbaImage;
use record::{load_plate_set, AlphaSourceRecord, LoadedPlates, PlateTool};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Version of the colour stage's and the import checks' algorithms; part of
/// [`PlatesSpec::params_sha256`], so a change of either re-bakes every plated atlas and
/// re-records its figures (`rebake --changed-only`). Version 2: P-5 and P-6 re-specified
/// (cut subject and stray veil, plan Amendment 3 §A3.6). Version 3: P-9, persistent core
/// hole (Amendment 5). Version 4: P-9 excuses revealed backdrop (Amendment 6). Version 5: P-5
/// counts a cut pixel only when its colour implies the silhouette's alpha; P-9's core is frame
/// 0's opaque subject (Amendment 8).
pub const PLATES_ALGORITHM_VERSION: u32 = 5;

/// The alpha route of a style generation (`media_style.ron` `routes`, D-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlphaRoute {
    /// Clips are baked opaque, as shipped (the slate generation).
    Opaque,
    /// Clips are keyed by matte v4 on the declared key.
    Keyed,
    /// Clips are baked from pre-matted alpha plates.
    Plates,
}

/// One model of an accepted alpha source (P-8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptedModel {
    /// Model identifier.
    pub id: String,
    /// Revision.
    pub revision: String,
    /// SHA-256 of the weights.
    pub weights_sha256: String,
}

/// One accepted alpha source of an accepted tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptedSource {
    /// Source identifier.
    pub id: String,
    /// Its models, exactly.
    pub models: Vec<AcceptedModel>,
}

/// One matting tool whose plate sets the strict audit accepts (P-8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptedTool {
    /// Tool identifier.
    pub tool_id: String,
    /// Tool version.
    pub version: String,
    /// SHA-256 of the tool's tree.
    pub tree_sha256: String,
    /// The alpha sources accepted from it.
    pub alpha_sources: Vec<AcceptedSource>,
}

/// The `plates` block of `media_style.ron`: the colour stage's parameters (D-5) and the import
/// checks' limits (D-4). Distances are OKLab Euclidean distances; pixel sizes are pixels of
/// the clip's own frame. Limits change only by an amendment that cites measurements (S-P4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatesSpec {
    /// Width of the border band the backdrop is fitted on, in pixels.
    pub border_px: u32,
    /// Every how many pixels along each axis a band pixel is sampled.
    pub band_stride: u32,
    /// Rounds of inlier selection and refit.
    pub fit_rounds: u32,
    /// Inliers lie within `median + inlier_k·1.4826·MAD` of the surface.
    pub inlier_k: f32,
    /// The inlier limit is at least this distance.
    pub inlier_floor: f32,
    /// Frames of the centred window of the temporal median of the fit.
    pub backdrop_median_frames: u32,
    /// Alpha at and above which a pixel keeps its decoded colour (unmixing is the identity).
    pub opaque_alpha: u8,
    /// Width of the edge ring the hue clamp acts on, in pixels.
    pub ring_px: u32,
    /// The clamp's allowance beyond the core's chroma along the backdrop's direction.
    pub ring_chroma_limit: f32,
    /// The clamp runs only on a backdrop with more chroma than this.
    pub ring_min_backdrop_chroma: f32,
    /// Edge-colour padding into alpha 0 in the frame (landing plan D-7), in frame pixels.
    pub pad_px: u32,
    /// The noise floor is `median + noise_k·1.4826·MAD` of the band's distances.
    pub noise_k: f32,
    /// Alpha from which a pixel belongs to the silhouette (P-5 and P-6).
    pub silhouette_alpha: u8,
    /// Reach of haze from the silhouette, in pixels: the diagnostic `kept_backdrop_ppm`
    /// counts only kept pixels beyond it.
    pub haze_reach_px: u32,
    /// P-3: largest channel difference between the baker's and the tool's backdrop, sRGB steps.
    pub backdrop_agreement: u8,
    /// P-5: a transparent pixel farther than `noise·k_far` from the backdrop counts as far...
    pub k_far: f32,
    /// ...and at least this far: the codec's ringing next to the subject lies within it.
    pub far_min: f32,
    /// P-5: the subject's neighbourhood is the silhouette dilated by this many pixels
    /// (Chebyshev distance). It also bounds the search for the nearest silhouette pixel, whose
    /// contrast a cut pixel's colour must match by the silhouette's share (Amendment 8).
    pub cut_reach_px: u32,
    /// P-5: the largest share of the neighbourhood that may be transparent but far from the
    /// backdrop, in the worst frame, ppm of the neighbourhood's pixels.
    pub max_cut_subject_ppm: u32,
    /// P-6: the excuse zone is the silhouette and every evidenced kept pixel dilated by this
    /// many pixels (Chebyshev distance).
    pub evidence_reach_px: u32,
    /// P-6: the largest summed alpha of one component of unexplained kept pixels outside the
    /// excuse zone, in any frame, in pixel-equivalents per million pixels of the frame.
    pub max_stray_veil_ppm: u32,
    /// P-7: the smallest opaque share of a frame, per mille.
    pub coverage_min_permille: u32,
    /// P-7: the largest opaque share of a frame, per mille.
    pub coverage_max_permille: u32,
    /// P-9: the subject's core is frame 0's opaque pixels (alpha ≥ `opaque_alpha`) eroded by
    /// this many pixels (Chebyshev distance).
    pub core_erode_px: u32,
    /// P-9: an enclosed hole in the core counts from this many pixels.
    pub min_core_hole_px: u32,
    /// P-9: a chain of counted holes through this many consecutive frames refuses the set.
    pub min_core_hole_frames: u32,
    /// P-8: the tools and alpha sources the strict audit accepts.
    pub accepted_tools: Vec<AcceptedTool>,
}

impl PlatesSpec {
    /// SHA-256 of the colour stage's parameters and [`PLATES_ALGORITHM_VERSION`], lowercase
    /// hex; `accepted_tools` is left out, since accepting a tool changes no pixel.
    #[must_use]
    pub fn params_sha256(&self) -> String {
        let mut parameters = self.clone();
        parameters.accepted_tools.clear();
        let text = ron::to_string(&parameters).unwrap_or_default();
        sha256_hex(format!("plates-v{PLATES_ALGORITHM_VERSION}\n{text}").as_bytes())
    }

    /// Whether the strict audit accepts plates from `tool` and `source` (P-8): the tool's id,
    /// version and tree hash, and the source's id and models exactly, are listed.
    #[must_use]
    pub fn accepts(&self, tool: &PlateTool, source: &AlphaSourceRecord) -> bool {
        self.accepted_tools.iter().any(|accepted| {
            accepted.tool_id == tool.id
                && accepted.version == tool.version
                && accepted.tree_sha256 == tool.tree_sha256
                && accepted.alpha_sources.iter().any(|accepted_source| {
                    accepted_source.id == source.id
                        && accepted_source.models.len() == source.models.len()
                        && accepted_source
                            .models
                            .iter()
                            .zip(&source.models)
                            .all(|(a, m)| {
                                a.id == m.id
                                    && a.revision == m.revision
                                    && a.weights_sha256 == m.weights_sha256
                            })
                })
        })
    }

    /// Checks the parameters' ranges.
    ///
    /// # Errors
    /// [`PlatesError::Spec`] naming the first parameter out of range.
    pub fn validate(&self) -> Result<(), PlatesError> {
        let refuse = |reason: &str| Err(PlatesError::Spec(reason.to_string()));
        if self.band_stride == 0 || self.border_px == 0 || self.fit_rounds == 0 {
            return refuse("border_px, band_stride and fit_rounds must be at least 1");
        }
        if self.backdrop_median_frames == 0 || self.backdrop_median_frames.is_multiple_of(2) {
            return refuse("backdrop_median_frames must be odd");
        }
        if self.opaque_alpha == 0 || self.silhouette_alpha == 0 {
            return refuse("opaque_alpha and silhouette_alpha must be above 0");
        }
        let finite = [
            self.inlier_k,
            self.inlier_floor,
            self.ring_chroma_limit,
            self.ring_min_backdrop_chroma,
            self.noise_k,
            self.k_far,
            self.far_min,
        ];
        if finite.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return refuse("distances and factors must be finite and non-negative");
        }
        if self.coverage_min_permille > self.coverage_max_permille
            || self.coverage_max_permille > 1000
        {
            return refuse("coverage limits must satisfy min <= max <= 1000");
        }
        if self.min_core_hole_px == 0 || self.min_core_hole_frames == 0 {
            return refuse("min_core_hole_px and min_core_hole_frames must be at least 1");
        }
        Ok(())
    }

    /// A spec with the pilot's parameters and loose limits, for unit tests.
    #[cfg(test)]
    #[must_use]
    pub fn for_tests() -> Self {
        Self {
            border_px: 8,
            band_stride: 1,
            fit_rounds: 3,
            inlier_k: 5.0,
            inlier_floor: 0.004,
            backdrop_median_frames: 9,
            opaque_alpha: 254,
            ring_px: 3,
            ring_chroma_limit: 0.01,
            ring_min_backdrop_chroma: 0.02,
            pad_px: 4,
            noise_k: 5.0,
            silhouette_alpha: 128,
            haze_reach_px: 4,
            backdrop_agreement: 3,
            k_far: 3.0,
            far_min: 0.0,
            cut_reach_px: 6,
            max_cut_subject_ppm: 1000,
            evidence_reach_px: 12,
            max_stray_veil_ppm: 1000,
            coverage_min_permille: 5,
            coverage_max_permille: 800,
            core_erode_px: 8,
            min_core_hole_px: 200,
            min_core_hole_frames: 24,
            accepted_tools: Vec::new(),
        }
    }
}

/// A refusal of a plate set or of the `plates` spec. Every refusal carries what was measured;
/// the remedy is a new matte or a new clip, never a patched plate (S-P5).
#[derive(Debug, thiserror::Error)]
pub enum PlatesError {
    /// A file of the plate set could not be read.
    #[error("cannot read '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
    /// `plates.ron` is malformed, or the directory is not named by its id (P-1).
    #[error("P-1: '{path}' is not a valid plate record: {reason}")]
    Record {
        /// The record.
        path: PathBuf,
        /// What is wrong.
        reason: String,
    },
    /// A plate's hash, size or the planes' hash does not match the record (P-1).
    #[error("P-1: the plate set '{dir}' fails its integrity check: {reason}")]
    Integrity {
        /// The plate-set directory.
        dir: PathBuf,
        /// What did not match.
        reason: String,
    },
    /// The plate set was not made from this clip (P-2).
    #[error("P-2: the plate set does not belong to {clip}: {reason}")]
    Identity {
        /// The clip, as the bake names it.
        clip: String,
        /// What differs.
        reason: String,
    },
    /// The backdrop could not be fitted on a frame.
    #[error("the backdrop fit of frame {frame} failed: {reason}")]
    BackdropFit {
        /// The source frame.
        frame: usize,
        /// Why.
        reason: String,
    },
    /// P-3: the baker's backdrop and the tool's differ.
    #[error("P-3: {clip}: the baker's backdrop differs from the tool's by {delta} sRGB steps (limit {limit}); the plates were made on another clip or crop")]
    BackdropDisagrees {
        /// The clip.
        clip: String,
        /// The largest channel difference.
        delta: u32,
        /// `backdrop_agreement`.
        limit: u32,
    },
    /// P-4: an opaque interior pixel did not keep its decoded colour.
    #[error("P-4: {clip}: {pixels} opaque interior pixels of frame {frame} differ from the decoded clip")]
    Invented {
        /// The clip.
        clip: String,
        /// The source frame.
        frame: usize,
        /// How many pixels.
        pixels: u64,
    },
    /// P-5: the matte cut the subject: part of the subject's neighbourhood is transparent
    /// though its colour is far from the backdrop.
    #[error("P-5: {clip}: the matte cut the subject: {ppm} ppm of the subject's neighbourhood is transparent but far from the backdrop at {region} (limit {limit}); re-matte or regenerate the clip")]
    CutSubject {
        /// The clip.
        clip: String,
        /// The worst frame's share, ppm of the neighbourhood.
        ppm: u32,
        /// `max_cut_subject_ppm`.
        limit: u32,
        /// The worst frame and the bounding box of its far transparent pixels.
        region: checks::FrameRegion,
    },
    /// P-6: the matte kept a stray veil: a component of kept pixels with the backdrop's colour,
    /// away from the subject and from every effect.
    #[error("P-6: {clip}: the matte kept a stray veil of backdrop: {ppm} ppm of the frame at {region} (limit {limit}); re-matte or regenerate the clip")]
    StrayVeil {
        /// The clip.
        clip: String,
        /// The component's summed alpha, pixel-equivalents per million pixels of the frame.
        ppm: u32,
        /// `max_stray_veil_ppm`.
        limit: u32,
        /// The component's frame and bounding box.
        region: checks::FrameRegion,
    },
    /// P-7: a frame's opaque share is outside the limits.
    #[error("P-7: {clip}: per-frame opaque share {min}..{max} per mille is outside {limits:?}")]
    Coverage {
        /// The clip.
        clip: String,
        /// Smallest per-frame share, per mille.
        min: u32,
        /// Largest per-frame share, per mille.
        max: u32,
        /// `(coverage_min_permille, coverage_max_permille)`.
        limits: (u32, u32),
    },
    /// P-9: the matte opened a hole inside the subject's solid core and kept it open.
    #[error("P-9: {clip}: the matte holes the subject's core: an enclosed hole of at least {} px stays open for {} frames ({hole}) (limits: holes from {} px through {} frames); re-matte or regenerate the clip", .limits.0, .hole.frames, .limits.0, .limits.1)]
    CoreHole {
        /// The clip.
        clip: String,
        /// The longest chain of counted holes: its frames, sizes and bounding box.
        hole: checks::CoreHole,
        /// `(min_core_hole_px, min_core_hole_frames)`.
        limits: (u32, u32),
    },
    /// The `plates` block of `media_style.ron` is out of range.
    #[error("the plates spec is invalid: {0}")]
    Spec(String),
}

/// One state's plated bake: what [`bake_plated_clip`] needs besides the frame spec.
#[derive(Debug, Clone, Copy)]
pub struct PlatedRequest<'a> {
    /// The FFmpeg executable.
    pub ffmpeg: &'a Path,
    /// The committed clip.
    pub clip: &'a Path,
    /// The plate-set directory.
    pub plates: &'a Path,
    /// The `plates` spec.
    pub spec: &'a PlatesSpec,
    /// The clip's name in messages (identity and state).
    pub label: &'a str,
    /// Most frames to keep.
    pub budget: usize,
    /// The seam repair, if the state loops.
    pub seam: Option<SeamRepair>,
}

/// One plated state's frames and records.
#[derive(Debug, Clone, PartialEq)]
pub struct PlatedClip {
    /// The kept frames at the decode geometry, straight alpha, padded and cross-faded; not yet
    /// squared.
    pub frames: Vec<RgbaImage>,
    /// What the seam repair did.
    pub seam: Option<SeamRecord>,
    /// The kept frames' real play time.
    pub duration_ms: Option<u32>,
    /// The canonical decode's record.
    pub decode: DecodeRecord,
    /// The provenance of the matte.
    pub matte: crate::matte::StateMatte,
}

/// What [`measure_plates`] finds: the plate set and the figures of every check.
#[derive(Debug, Clone, PartialEq)]
pub struct PlatesMeasurement {
    /// The verified plate set.
    pub plates: LoadedPlates,
    /// The canonical decode's record.
    pub decode: DecodeRecord,
    /// The smoothed backdrop of every source frame.
    pub backdrops: Vec<Backdrop>,
    /// The baker's backdrop at the frame centre, mean over the clip, sRGB.
    pub backdrop_srgb8: [u8; 3],
    /// The figures of P-3 and P-5 to P-7.
    pub checks: PlatesChecks,
    /// The share of transparent pixels beyond each distance of [`PROFILE_MILLI`], as
    /// `(distance in thousandths, ppm)`: what P-5's limits are chosen from.
    pub transparent_profile: Vec<(u32, u32)>,
}

/// The OKLab distances, in thousandths, of [`PlatesMeasurement::transparent_profile`].
pub const PROFILE_MILLI: [u32; 8] = [5, 10, 20, 30, 50, 80, 120, 200];

/// Loads the plate set (P-1), checks it against the clip (P-2), fits and smooths the backdrop of
/// every frame, and measures P-3 and P-5 to P-7, without refusing on the figures.
///
/// # Errors
/// Any decode error; [`PlatesError`] (through [`BakerError::Plates`]) for P-1, P-2 or a failed
/// fit.
pub fn measure_plates(
    ffmpeg: &Path,
    clip: &Path,
    plates_dir: &Path,
    spec: &PlatesSpec,
    label: &str,
) -> Result<PlatesMeasurement, BakerError> {
    spec.validate()?;
    let plates = load_plate_set(plates_dir)?;
    check_clip_file(clip, &plates, label)?;
    let mut fits = Vec::new();
    let mut failure: Option<PlatesError> = None;
    let size = (plates.width(), plates.height());
    let native = decode_native(ffmpeg, clip, &mut |index, rgb| {
        if failure.is_some() {
            return;
        }
        let expected = 3 * size.0 as usize * size.1 as usize;
        if rgb.len() != expected {
            // Checked here, before the fit indexes the frame by the plates' geometry; the
            // whole stream is compared with the record after the decode (`check_stream`).
            failure = Some(identity(
                label,
                format!(
                    "frame {index} decodes to {} bytes, the plates' {}x{} need {expected}",
                    rgb.len(),
                    size.0,
                    size.1
                ),
            ));
            return;
        }
        match plates.planes.get(index) {
            Some(plane) => match backdrop::fit_frame(rgb, plane, size, spec, index) {
                Ok(fit) => fits.push(fit),
                Err(error) => failure = Some(error),
            },
            None => {
                failure = Some(identity(
                    label,
                    format!("the clip has more than {} frames", plates.planes.len()),
                ));
            }
        }
    })?;
    if let Some(error) = failure {
        return Err(error.into());
    }
    check_stream(&native, &plates, label)?;
    let backdrops = backdrop::temporal_median(&fits, spec.backdrop_median_frames);
    let backdrop_srgb8 = mean_centre_srgb8(&backdrops);
    let mut noise = NoiseAccumulator::default();
    decode_native(ffmpeg, clip, &mut |index, rgb| {
        if let (Some(plane), Some(fit)) = (plates.planes.get(index), backdrops.get(index)) {
            noise.add_frame(rgb, plane, fit, spec);
        }
    })?;
    // P-5 and P-6 judge each frame against the clip's noise floor, known only once every
    // frame's band has been seen: the clip is decoded once more rather than holding every
    // frame's per-pixel distances between the passes.
    let mut accumulator = CheckAccumulator::new(noise.finish(spec)?);
    decode_native(ffmpeg, clip, &mut |index, rgb| {
        if let (Some(plane), Some(fit)) = (plates.planes.get(index), backdrops.get(index)) {
            accumulator.add_frame(index, rgb, plane, fit, spec);
        }
    })?;
    let checks = accumulator.finish(plates.record.backdrop.srgb8, backdrop_srgb8);
    let transparent_profile = accumulator.transparent_profile(&PROFILE_MILLI);
    Ok(PlatesMeasurement {
        transparent_profile,
        plates,
        decode: native.record,
        backdrops,
        backdrop_srgb8,
        checks,
    })
}

/// Checks a plate set against its clip without measuring it (plan Amendment 7 §A7.5, the
/// checks of `verify-media`): P-1 ([`load_plate_set`]: the record, every file's hash and
/// `plates_sha256`) and P-2 (the clip's bytes, and its canonical decode's frame count, size
/// and hash against the record), with the code `plates verify` and the bake run. Returns the
/// loaded set and the canonical decode's record, whose `decoded_sha256` the caller compares
/// with the atlas's record (S-1). The clip is decoded once.
///
/// # Errors
/// Any decode error; [`PlatesError`] (through [`BakerError::Plates`]) for P-1 or P-2.
pub fn verify_plate_set(
    ffmpeg: &Path,
    clip: &Path,
    plates_dir: &Path,
    label: &str,
) -> Result<(LoadedPlates, DecodeRecord), BakerError> {
    let plates = load_plate_set(plates_dir)?;
    check_clip_file(clip, &plates, label)?;
    let native = decode_native(ffmpeg, clip, &mut |_, _| {})?;
    check_stream(&native, &plates, label)?;
    Ok((plates, native.record))
}

/// A P-2 refusal for `label`.
fn identity(label: &str, reason: String) -> PlatesError {
    PlatesError::Identity {
        clip: label.to_string(),
        reason,
    }
}

/// P-2, file part: the record names this clip's bytes.
fn check_clip_file(clip: &Path, plates: &LoadedPlates, label: &str) -> Result<(), PlatesError> {
    let bytes = std::fs::read(clip).map_err(|source| PlatesError::Io {
        path: clip.to_path_buf(),
        source,
    })?;
    let actual = sha256_hex(&bytes);
    if actual != plates.record.source.clip_sha256 {
        return Err(identity(
            label,
            format!(
                "the clip hashes {actual}, the plates were made from {}",
                plates.record.source.clip_sha256
            ),
        ));
    }
    Ok(())
}

/// P-2, stream part: frame count and size equal the decode's, and a recorded decode hash
/// equals this decode's.
fn check_stream(
    native: &crate::canonical_decode::NativeDecode,
    plates: &LoadedPlates,
    label: &str,
) -> Result<(), PlatesError> {
    let source = &plates.record.source;
    let info = &native.info;
    if (info.frames, info.width, info.height)
        != (source.frames as usize, source.width, source.height)
    {
        return Err(identity(
            label,
            format!(
                "the clip decodes to {} frames of {}x{}, the plates have {} of {}x{}",
                info.frames, info.width, info.height, source.frames, source.width, source.height
            ),
        ));
    }
    if let Some(recorded) = &source.decoded_sha256 {
        if recorded != &native.record.decoded_sha256 {
            return Err(identity(
                label,
                format!(
                    "the canonical decode hashes {}, the plates record {recorded}",
                    native.record.decoded_sha256
                ),
            ));
        }
    }
    Ok(())
}

/// The mean over frames of each backdrop's centre colour, as sRGB bytes.
fn mean_centre_srgb8(backdrops: &[Backdrop]) -> [u8; 3] {
    let count = f64::from(u32::try_from(backdrops.len().max(1)).unwrap_or(u32::MAX));
    [0, 1, 2].map(|c| {
        let sum = backdrops.iter().fold(0.0, |sum, b| sum + b.centre()[c]);
        #[allow(clippy::cast_possible_truncation)]
        let mean = (sum / count) as f32;
        linear_to_srgb(mean)
    })
}

/// Bakes one plated state (D-4, D-5; Amendment 3 §A3.5): [`measure_plates`] and the refusals
/// P-3 and P-5 to P-7 on the clip's unmoved frames, then the kept frames unmixed at the clip's
/// size (P-4 checked); when the seam asks for a scale lock, the lock is planned on the decoded
/// kept frames and applied to the unmixed ones in premultiplied linear light
/// ([`apply_scale_lock_premultiplied`]); last, the frames are cropped and scaled to the decode
/// geometry in premultiplied linear light, padded, and cross-faded as the seam says.
///
/// # Errors
/// As [`measure_plates`]; every [`PlatesError`] refusal; [`BakerError::SeamRepairRefused`] when
/// the clip's zoom is not a steady camera zoom the lock may undo.
pub fn bake_plated_clip(
    request: PlatedRequest<'_>,
    frame: FrameSpec,
) -> Result<PlatedClip, BakerError> {
    let label = request.label;
    let lock = request.seam.is_some_and(|seam| seam.scale_lock);
    let measured = measure_plates(
        request.ffmpeg,
        request.clip,
        request.plates,
        request.spec,
        label,
    )?;
    measured.checks.verdict(request.spec, label)?;
    let plates = &measured.plates;
    let source = &plates.record.source;
    let rate = crate::canonical_decode::probe_stream(request.ffmpeg, request.clip)?.rate;
    let sources = output_sources(source.frames as usize, rate, frame.fps);
    let (kept, sampling) = match request.seam {
        Some(_) => (
            crate::ffmpeg_importer::loop_indices(sources.len(), request.budget, label, frame.fps),
            FrameSampling::Loop,
        ),
        None => (
            crate::ffmpeg_importer::span_indices(sources.len(), request.budget, label, frame.fps),
            FrameSampling::Span,
        ),
    };
    let kept_sources: Vec<usize> = kept
        .iter()
        .filter_map(|i| sources.get(*i).copied())
        .collect();
    let wanted: BTreeSet<usize> = kept_sources.iter().copied().collect();
    let geometry = DecodeRequest {
        framing: frame.framing,
        frame_size: frame.size,
        fps: frame.fps,
        supersampled: false,
    }
    .geometry(source.width, source.height);
    let (unmixed, decoded) = unmix_kept(request, &measured, &wanted, lock)?;
    let kept_frames = in_kept_order(&unmixed, &kept_sources, label)?;
    let (kept_frames, scale_permille) = if lock {
        let plan = plan_scale_lock(&in_kept_order(&decoded, &kept_sources, label)?, label)?;
        (
            apply_scale_lock_premultiplied(&kept_frames, &plan),
            plan.enlargement_permille(),
        )
    } else {
        (kept_frames, 0)
    };
    let mut frames = Vec::with_capacity(kept_frames.len());
    for native in &kept_frames {
        let mut scaled =
            unmix::scale_premultiplied(native, geometry.crop, (geometry.width, geometry.height));
        pad_frame(&mut scaled, request.spec.pad_px);
        frames.push(scaled);
    }
    let crossfade = request
        .seam
        .map_or(0, |seam| usize::from(seam.crossfade_frames));
    let frames = keyed_crossfade(frames, crossfade, request.spec.pad_px)?;
    let duration_ms = clip_duration_ms(sources.len(), frame.fps, sampling, label)?;
    Ok(PlatedClip {
        frames,
        seam: request.seam.map(|seam| SeamRecord {
            sampling,
            scale_permille,
            crossfade_frames: seam.crossfade_frames,
            scale_lock: Some(seam.scale_lock),
        }),
        duration_ms,
        decode: measured.decode.clone(),
        matte: crate::matte::StateMatte::Plates {
            plates_sha256: plates.record.plates_sha256.clone(),
            plate_set_id: plates.record.plate_set_id(),
            tool: Box::new(plates.record.tool.clone()),
            alpha_source: Box::new(plates.record.alpha_source.clone()),
            params_sha256: request.spec.params_sha256(),
            backdrop_srgb8: measured.backdrop_srgb8,
            checks: measured.checks,
            model_input_sha256: source.model_input_sha256.clone(),
            algorithm_version: Some(PLATES_ALGORITHM_VERSION),
        },
    })
}

/// Frames keyed by their source frame index.
type FramesBySource = BTreeMap<usize, RgbaImage>;

/// The source frames `wanted`, decoded and unmixed at the clip's size, keyed by source index,
/// with P-4 checked on each; with `lock`, also the decoded frames themselves, opaque, which the
/// scale lock measures.
///
/// # Errors
/// A decode error, or [`PlatesError::Invented`] for the first frame where P-4 fails.
fn unmix_kept(
    request: PlatedRequest<'_>,
    measured: &PlatesMeasurement,
    wanted: &BTreeSet<usize>,
    lock: bool,
) -> Result<(FramesBySource, FramesBySource), BakerError> {
    let size = (
        measured.plates.record.source.width,
        measured.plates.record.source.height,
    );
    let mut unmixed: BTreeMap<usize, RgbaImage> = BTreeMap::new();
    let mut decoded: BTreeMap<usize, RgbaImage> = BTreeMap::new();
    let mut invented: Option<(usize, u64)> = None;
    decode_native(request.ffmpeg, request.clip, &mut |index, rgb| {
        if !wanted.contains(&index) {
            return;
        }
        let (Some(plane), Some(fit)) = (
            measured.plates.planes.get(index),
            measured.backdrops.get(index),
        ) else {
            return;
        };
        if lock {
            decoded.insert(index, opaque_frame(rgb, size));
        }
        let straight = unmix::unmix_frame(rgb, plane, fit, request.spec);
        let count = unmix::count_invented(&straight, rgb, request.spec);
        if count > 0 && invented.is_none() {
            invented = Some((index, count));
        }
        unmixed.insert(index, straight);
    })?;
    if let Some((frame, pixels)) = invented {
        return Err(PlatesError::Invented {
            clip: request.label.to_string(),
            frame,
            pixels,
        }
        .into());
    }
    Ok((unmixed, decoded))
}

/// A decoded frame (packed 8-bit sRGB, `size` = width and height) as an opaque RGBA image, the
/// form [`plan_scale_lock`] measures.
fn opaque_frame(rgb: &[u8], size: (u32, u32)) -> RgbaImage {
    let mut frame = RgbaImage::new(size.0, size.1);
    for (pixel, colour) in frame.pixels_mut().zip(rgb.as_chunks::<3>().0) {
        *pixel = image::Rgba([colour[0], colour[1], colour[2], u8::MAX]);
    }
    frame
}

/// The frames of `by_source` for `kept_sources`, in kept order (a source frame kept twice
/// appears twice).
///
/// # Errors
/// [`PlatesError::Identity`] for a kept source frame the decode never produced.
fn in_kept_order(
    by_source: &FramesBySource,
    kept_sources: &[usize],
    label: &str,
) -> Result<Vec<RgbaImage>, PlatesError> {
    kept_sources
        .iter()
        .map(|index| {
            by_source
                .get(index)
                .cloned()
                .ok_or_else(|| identity(label, format!("source frame {index} was never decoded")))
        })
        .collect()
}

impl From<PlatesError> for BakerError {
    fn from(error: PlatesError) -> Self {
        Self::Plates(Box::new(error))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_params_hash_ignores_accepted_tools_but_not_parameters() {
        let spec = PlatesSpec::for_tests();
        let mut listed = spec.clone();
        listed.accepted_tools.push(AcceptedTool {
            tool_id: "t".into(),
            version: "1".into(),
            tree_sha256: "a".repeat(64),
            alpha_sources: Vec::new(),
        });
        assert_eq!(spec.params_sha256(), listed.params_sha256());
        let mut changed = spec.clone();
        changed.ring_px += 1;
        assert_ne!(spec.params_sha256(), changed.params_sha256());
    }

    #[test]
    fn only_a_listed_tool_and_source_are_accepted() {
        let tool = PlateTool {
            id: "tool".into(),
            version: "1.0".into(),
            tree_sha256: "a".repeat(64),
            lock_sha256: None,
        };
        let source = AlphaSourceRecord {
            id: "src".into(),
            models: vec![record::ModelRecord {
                id: "org/m".into(),
                revision: "r".into(),
                weights_sha256: "b".repeat(64),
                licence: "MIT".into(),
            }],
            seed_mask_sha256: None,
        };
        let mut spec = PlatesSpec::for_tests();
        assert!(!spec.accepts(&tool, &source));
        spec.accepted_tools.push(AcceptedTool {
            tool_id: "tool".into(),
            version: "1.0".into(),
            tree_sha256: "a".repeat(64),
            alpha_sources: vec![AcceptedSource {
                id: "src".into(),
                models: vec![AcceptedModel {
                    id: "org/m".into(),
                    revision: "r".into(),
                    weights_sha256: "b".repeat(64),
                }],
            }],
        });
        assert!(spec.accepts(&tool, &source));
        let mut other = source.clone();
        other.models[0].weights_sha256 = "c".repeat(64);
        assert!(!spec.accepts(&tool, &other));
    }

    #[test]
    fn an_even_median_window_is_refused() {
        let mut spec = PlatesSpec::for_tests();
        spec.backdrop_median_frames = 8;
        assert!(matches!(spec.validate(), Err(PlatesError::Spec(_))));
    }

    #[test]
    fn the_plates_files_hold_no_host_transcendental() {
        // U-P7: the colour stage uses only + − × ÷ sqrt and the checked-in tables.
        for (name, source) in [
            ("plates.rs", include_str!("plates.rs")),
            ("backdrop.rs", include_str!("plates/backdrop.rs")),
            ("unmix.rs", include_str!("plates/unmix.rs")),
            ("checks.rs", include_str!("plates/checks.rs")),
            ("record.rs", include_str!("plates/record.rs")),
        ] {
            let production = source.split("#[cfg(test)]").next().unwrap_or("");
            for banned in [
                ".powf(", ".powi(", ".exp(", ".ln(", ".log", ".sin(", ".cos(", ".tan(", ".cbrt(",
                ".atan", ".hypot(", "mul_add",
            ] {
                assert!(!production.contains(banned), "`{banned}` in {name}");
            }
        }
    }
}
