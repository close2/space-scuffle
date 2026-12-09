//! Canonical decode: FFmpeg only decodes a clip, and Rust does the rest (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-1 and D-10).
//!
//! # Responsibility
//! - [`probe_stream`] reads a clip's video stream with `ffprobe` and refuses anything that is
//!   not 8-bit 4:2:0 H.264 at a constant frame rate ([`DecodeError::UnsupportedStream`],
//!   [`DecodeError::VariableFrameRate`]): H.264 decoding is bit-exact by specification, so a
//!   conforming decoder gives the same YUV samples on every host.
//! - [`decode_clip`] runs `ffmpeg … -f rawvideo -pix_fmt yuv420p -` (the source format, so no
//!   conversion runs inside FFmpeg) and streams the planes. Frame selection for the target rate
//!   ([`output_sources`]), YUV→RGB ([`yuv`]), crop and scale ([`area_scale`]) are integer
//!   arithmetic in Rust, so the frames do not depend on the FFmpeg build (review finding F-10).
//! - [`DecodeRecord`] is what provenance keeps of a decode: the SHA-256 of the raw YUV stream,
//!   the decoder's version and the colour conversion used. [`verify_decoded`] re-decodes a clip
//!   and refuses a stream that no longer hashes the same (stop rule S-1).
//! - [`colour`] holds the matte's host-independent colour arithmetic (checked-in sRGB tables,
//!   a Newton cube root, OKLab), which uses no host transcendental (F-13).
//!
//! # How it fits
//! `ffmpeg_importer` calls [`decode_clip`] with the geometry of a
//! [`crate::framing::BakeFraming`] and a closure that picks the frames the budget keeps; only
//! those frames are converted. `provenance` records the [`DecodeRecord`] of every baked clip.
//!
//! # Invariants
//! - **Bit-identical output.** Given the same clip bytes, the frames are the same bytes on
//!   every host and with every FFmpeg build that decodes H.264 conformantly.
//! - **The whole stream is hashed.** Every decoded byte enters [`DecodeRecord::decoded_sha256`],
//!   whatever frames are kept.
//! - **Nothing guessed silently.** A stream that names no matrix is converted as BT.601, which
//!   is what FFmpeg assumed, and the record says so ([`DecodedSource::Yuv`]).
//! - **Stills take the same geometry.** A PNG or JPEG start picture, which review and
//!   `loop-check` frame like the clip it starts, is read by the `image` crate and cropped and
//!   scaled by the same Rust code; FFmpeg never touches it.

pub mod area_scale;
pub mod colour;
pub mod colour_tables;
pub mod yuv;

use crate::error::BakerError;
use crate::framing::{BakeFraming, DecodeGeometry};
use area_scale::AreaScaler;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use yuv::{ChromaSiting, Yuv420Frame, YuvConversion, YuvMatrix, YuvRange};

/// A failure of the canonical decode. Each names the clip and what was found.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    /// `ffprobe` could not read the clip's stream, or printed something unreadable.
    #[error("cannot probe '{clip}': {reason}")]
    Probe {
        /// The clip.
        clip: PathBuf,
        /// What went wrong.
        reason: String,
    },
    /// The stream is not 8-bit 4:2:0 H.264 with a known matrix and siting. Converting another
    /// format would need its own decision (plan D-1).
    #[error("'{clip}' is not a stream the canonical decode accepts: {reason}")]
    UnsupportedStream {
        /// The clip.
        clip: PathBuf,
        /// What is unsupported.
        reason: String,
    },
    /// The frames' timestamps are not evenly spaced at the stream's frame rate.
    #[error("'{clip}' does not have a constant frame rate: {reason}")]
    VariableFrameRate {
        /// The clip.
        clip: PathBuf,
        /// The first timestamp off the grid.
        reason: String,
    },
    /// FFmpeg failed, or the raw stream did not hold the frames `ffprobe` counted.
    #[error("decoding '{clip}' failed: {reason}")]
    Decode {
        /// The clip.
        clip: PathBuf,
        /// What went wrong, with FFmpeg's message when it gave one.
        reason: String,
    },
    /// A decoded frame could not be converted or scaled.
    #[error("converting a frame of '{clip}' failed: {source}")]
    Convert {
        /// The clip.
        clip: PathBuf,
        /// What went wrong.
        #[source]
        source: ConvertError,
    },
    /// The caller kept an output frame that does not exist.
    #[error("'{clip}' has {frames} output frames; frame {index} cannot be kept")]
    FrameIndex {
        /// The clip.
        clip: PathBuf,
        /// The index asked for.
        index: usize,
        /// The number of output frames at the target rate.
        frames: usize,
    },
    /// The decoder's version could not be read.
    #[error("cannot read the decoder version from '{path}': {reason}")]
    DecoderVersion {
        /// The FFmpeg executable.
        path: PathBuf,
        /// What went wrong.
        reason: String,
    },
    /// A fresh decode of a clip does not hash as recorded (stop rule S-1): the decoders differ
    /// in a way H.264 conformance does not allow, or the record is wrong. Never re-bake over it.
    #[error("decode drift on '{clip}': the raw stream hashes {actual} with '{current_decoder}', but {recorded} was recorded with '{recorded_decoder}'; pin the decoder (stop rule S-1), never re-bake over it")]
    DecodedHashMismatch {
        /// The clip.
        clip: PathBuf,
        /// The recorded `decoded_sha256`.
        recorded: String,
        /// The hash of this decode.
        actual: String,
        /// The recorded decoder version.
        recorded_decoder: String,
        /// This decoder's version.
        current_decoder: String,
    },
}

/// A frame that cannot be converted or scaled: a size that does not match, which the decode's
/// own geometry never produces, so it marks a bug or a corrupt stream.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConvertError {
    /// The frame's size or byte count is not the conversion's.
    #[error("a {width}x{height} frame of {bytes} bytes does not match the {expected_width}x{expected_height} conversion")]
    FrameSize {
        /// Frame width, in pixels.
        width: u32,
        /// Frame height, in pixels.
        height: u32,
        /// Bytes given.
        bytes: usize,
        /// The conversion's width, in pixels.
        expected_width: u32,
        /// The conversion's height, in pixels.
        expected_height: u32,
    },
    /// The region `(x, y, width, height)` leaves the frame.
    #[error(
        "the region {region:?} (x, y, width, height) leaves the {frame_width}x{frame_height} frame"
    )]
    RegionOutside {
        /// The region asked for.
        region: (u32, u32, u32, u32),
        /// Frame width, in pixels.
        frame_width: u32,
        /// Frame height, in pixels.
        frame_height: u32,
    },
    /// A scale from or to an empty size, or from a source too wide for the accumulators.
    #[error("cannot scale {from:?} to {to:?} (width, height)")]
    ScaleSize {
        /// Source size.
        from: (u32, u32),
        /// Output size.
        to: (u32, u32),
    },
    /// The RGB bytes given are not a frame of the scaler's source size.
    #[error("{bytes} bytes are not a {width}x{height} RGB frame")]
    InputLength {
        /// Bytes given.
        bytes: usize,
        /// Source width, in pixels.
        width: u32,
        /// Source height, in pixels.
        height: u32,
    },
}

/// What provenance keeps of one clip's decode (D-10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecodeRecord {
    /// SHA-256 of the decoded samples, lowercase hex: for a clip, the whole raw `yuv420p`
    /// stream FFmpeg wrote, every frame; for a still, its packed 8-bit RGB pixels.
    pub decoded_sha256: String,
    /// The decoder: the first line of `ffmpeg -version` for a clip, or the `image` crate's
    /// format for a still.
    pub decoder: String,
    /// What was decoded and how it became RGB.
    pub source: DecodedSource,
}

/// What a [`DecodeRecord`] decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DecodedSource {
    /// An H.264 stream, converted from YUV with this matrix and range.
    Yuv {
        /// The matrix the YUV→RGB conversion used.
        matrix: YuvMatrix,
        /// The range the conversion used.
        range: YuvRange,
        /// Whether the stream named its matrix; `false` means BT.601 was assumed (risk K-5).
        matrix_tagged: bool,
    },
    /// A PNG or JPEG still (a start picture framed for review), read as 8-bit RGB by the
    /// `image` crate. No shipped atlas is baked from one.
    Still,
}

/// A frame rate as a fraction of whole frames per whole seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRate {
    /// Frames.
    pub num: u32,
    /// Seconds.
    pub den: u32,
}

/// The properties of a clip's video stream that the decode relies on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    /// Luma width, in pixels.
    pub width: u32,
    /// Luma height, in pixels.
    pub height: u32,
    /// Number of frames (one per packet).
    pub frames: usize,
    /// The constant frame rate.
    pub rate: FrameRate,
    /// The conversion matrix: the tagged one, or BT.601 for an untagged stream.
    pub matrix: YuvMatrix,
    /// Whether the stream named its matrix.
    pub matrix_tagged: bool,
    /// The value range.
    pub range: YuvRange,
    /// The chroma siting (H.264's default `left` when unspecified).
    pub siting: ChromaSiting,
}

/// What [`decode_clip`] makes of each kept frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeRequest {
    /// How the frame is cropped and fitted ([`BakeFraming::decode_geometry`]).
    pub framing: BakeFraming,
    /// Side of the square the frames are fitted into, in pixels.
    pub frame_size: u32,
    /// Target rate, in frames per second ([`output_sources`]).
    pub fps: u32,
    /// Decode at twice the size for the seam repair's scale lock
    /// ([`BakeFraming::decode_geometry_supersampled`]).
    pub supersampled: bool,
}

impl DecodeRequest {
    /// The geometry of this request on a `width`×`height` stream.
    #[must_use]
    pub fn geometry(&self, width: u32, height: u32) -> DecodeGeometry {
        if self.supersampled {
            self.framing
                .decode_geometry_supersampled(width, height, self.frame_size)
        } else {
            self.framing.decode_geometry(width, height, self.frame_size)
        }
    }
}

/// The frames [`decode_clip`] kept, with the stream's facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedClip {
    /// The kept frames, in the order asked for, at the request's geometry, opaque.
    pub frames: Vec<image::RgbaImage>,
    /// How many frames the clip has at the target rate ([`output_sources`]); the kept ones
    /// were chosen among these.
    pub output_frames: usize,
    /// The record of the decode.
    pub record: DecodeRecord,
    /// The region kept and the size it was scaled to.
    pub geometry: DecodeGeometry,
}

/// The source frame shown at each output frame when a clip of `source_frames` frames at `rate`
/// is played at `fps`: output frame `j` shows source frame `round(j · rate / fps)` (half up),
/// for every `j` whose source frame exists. This replaces FFmpeg's `fps` filter: a 96-frame
/// clip at 24/1 gives 60 frames at 15, as the filter did.
#[must_use]
pub fn output_sources(source_frames: usize, rate: FrameRate, fps: u32) -> Vec<usize> {
    if source_frames == 0 || fps == 0 || rate.num == 0 || rate.den == 0 {
        return Vec::new();
    }
    let numerator = 2 * u128::from(rate.num);
    let denominator = 2 * u128::from(rate.den) * u128::from(fps);
    let half = u128::from(rate.den) * u128::from(fps);
    (0_u128..)
        .map(|j| (j * numerator + half) / denominator)
        .map_while(|source| usize::try_from(source).ok().filter(|s| *s < source_frames))
        .collect()
}

/// The `ffprobe` next to `ffmpeg` (the same directory).
fn ffprobe_beside(ffmpeg: &Path) -> PathBuf {
    ffmpeg.with_file_name("ffprobe")
}

/// Reads and checks `clip`'s first video stream with `ffprobe` (the one beside `ffmpeg`).
///
/// # Errors
/// [`DecodeError::Probe`], [`DecodeError::UnsupportedStream`] or
/// [`DecodeError::VariableFrameRate`].
pub fn probe_stream(ffmpeg: &Path, clip: &Path) -> Result<StreamInfo, DecodeError> {
    let probe_failed = |reason: String| DecodeError::Probe {
        clip: clip.to_path_buf(),
        reason,
    };
    let output = Command::new(ffprobe_beside(ffmpeg))
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-select_streams",
            "v:0",
        ])
        .args(["-show_entries"])
        .arg(
            "stream=codec_name,pix_fmt,width,height,r_frame_rate,time_base,color_space,\
             color_range,chroma_location:packet=pts",
        )
        .args(["-of", "json", "-i"])
        .arg(clip)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| probe_failed(error.to_string()))?;
    if !output.status.success() {
        return Err(probe_failed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|error| probe_failed(error.to_string()))?;
    probe::stream_info(clip, &report)
}

/// The parsing and checking half of [`probe_stream`], on `ffprobe`'s JSON report.
mod probe {
    use super::{ChromaSiting, DecodeError, FrameRate, StreamInfo, YuvMatrix, YuvRange};
    use std::path::Path;

    /// A text field of the stream, or `""`.
    fn text<'a>(stream: &'a serde_json::Value, field: &str) -> &'a str {
        stream
            .get(field)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
    }

    /// `a/b` as two positive integers.
    fn fraction(value: &str) -> Option<(u32, u32)> {
        let (a, b) = value.split_once('/')?;
        let (a, b) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        (a > 0 && b > 0).then_some((a, b))
    }

    /// The checked [`StreamInfo`] of `clip` from `report`.
    pub(super) fn stream_info(
        clip: &Path,
        report: &serde_json::Value,
    ) -> Result<StreamInfo, DecodeError> {
        let unsupported = |reason: String| DecodeError::UnsupportedStream {
            clip: clip.to_path_buf(),
            reason,
        };
        let stream = report
            .pointer("/streams/0")
            .ok_or_else(|| unsupported("it has no video stream".into()))?;
        let codec = text(stream, "codec_name");
        let pix_fmt = text(stream, "pix_fmt");
        if codec != "h264" || !matches!(pix_fmt, "yuv420p" | "yuvj420p") {
            return Err(unsupported(format!(
                "{codec} {pix_fmt}; only 8-bit 4:2:0 H.264 (yuv420p) is decoded canonically"
            )));
        }
        let dimension = |field: &str| {
            stream
                .get(field)
                .and_then(serde_json::Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| *value > 0)
                .ok_or_else(|| unsupported(format!("no valid {field}")))
        };
        let (width, height) = (dimension("width")?, dimension("height")?);
        let (matrix, matrix_tagged) = match text(stream, "color_space") {
            "smpte170m" | "bt470bg" => (YuvMatrix::Bt601, true),
            "bt709" => (YuvMatrix::Bt709, true),
            "" | "unknown" | "unspecified" => (YuvMatrix::Bt601, false),
            other => return Err(unsupported(format!("colour matrix {other}"))),
        };
        let range = match (text(stream, "color_range"), pix_fmt) {
            ("pc", _) | (_, "yuvj420p") => YuvRange::Full,
            ("tv" | "" | "unknown" | "unspecified", _) => YuvRange::Limited,
            (other, _) => return Err(unsupported(format!("colour range {other}"))),
        };
        let siting = match text(stream, "chroma_location") {
            "left" | "" | "unspecified" => ChromaSiting::Left,
            "center" => ChromaSiting::Center,
            "topleft" => ChromaSiting::TopLeft,
            "top" => ChromaSiting::Top,
            "bottomleft" => ChromaSiting::BottomLeft,
            "bottom" => ChromaSiting::Bottom,
            other => return Err(unsupported(format!("chroma location {other}"))),
        };
        let rate = fraction(text(stream, "r_frame_rate"))
            .map(|(num, den)| FrameRate { num, den })
            .ok_or_else(|| unsupported("no frame rate".into()))?;
        let time_base = fraction(text(stream, "time_base"))
            .ok_or_else(|| unsupported("no time base".into()))?;
        let frames = constant_rate_frames(clip, report, rate, time_base)?;
        Ok(StreamInfo {
            width,
            height,
            frames,
            rate,
            matrix,
            matrix_tagged,
            range,
            siting,
        })
    }

    /// The number of frames, after checking that the packets' presentation timestamps, sorted,
    /// lie on the grid `pts₀ + k / rate`, each within half a tick of the time base (a container
    /// whose time base cannot hold `1 / rate` exactly rounds every timestamp).
    fn constant_rate_frames(
        clip: &Path,
        report: &serde_json::Value,
        rate: FrameRate,
        (tb_num, tb_den): (u32, u32),
    ) -> Result<usize, DecodeError> {
        let variable = |reason: String| DecodeError::VariableFrameRate {
            clip: clip.to_path_buf(),
            reason,
        };
        let packets = report
            .get("packets")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| variable("ffprobe listed no packets".into()))?;
        let mut pts = packets
            .iter()
            .map(|packet| packet.get("pts").and_then(serde_json::Value::as_i64))
            .collect::<Option<Vec<i64>>>()
            .ok_or_else(|| variable("a packet has no timestamp".into()))?;
        if pts.is_empty() {
            return Err(variable("it has no video packets".into()));
        }
        pts.sort_unstable();
        // In ticks · rate: frame k is at k · tb_den · rate.den / (tb_num · rate.num) ticks.
        let tick_scale = i128::from(tb_num) * i128::from(rate.num);
        let frame_ticks = i128::from(tb_den) * i128::from(rate.den);
        let first = i128::from(pts[0]);
        for (k, stamp) in pts.iter().enumerate() {
            let k = i128::try_from(k).unwrap_or(i128::MAX);
            let off = ((i128::from(*stamp) - first) * tick_scale - k * frame_ticks).abs();
            if 2 * off > tick_scale {
                return Err(variable(format!(
                    "frame {k} is at {stamp} ticks of {tb_num}/{tb_den} s, not on the {}/{} fps grid",
                    rate.num, rate.den
                )));
            }
        }
        Ok(pts.len())
    }
}

/// The first line of `<ffmpeg> -version`.
///
/// # Errors
/// [`DecodeError::DecoderVersion`] if it cannot be run or prints nothing.
pub fn decoder_version(ffmpeg: &Path) -> Result<String, DecodeError> {
    let failed = |reason: String| DecodeError::DecoderVersion {
        path: ffmpeg.to_path_buf(),
        reason,
    };
    let output = Command::new(ffmpeg)
        .arg("-version")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| failed(error.to_string()))?;
    if !output.status.success() {
        return Err(failed(format!("exit status {}", output.status)));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .ok_or_else(|| failed("it printed no version".into()))
}

/// Checks that `ffmpeg` and `clip` exist, as the FFmpeg bake always did.
fn require_inputs(ffmpeg: &Path, clip: &Path) -> Result<(), BakerError> {
    if !ffmpeg.exists() {
        return Err(BakerError::FfmpegNotFound {
            path: ffmpeg.to_path_buf(),
        });
    }
    if !clip.is_file() {
        return Err(BakerError::Io {
            path: clip.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Source video clip does not exist at {}", clip.display()),
            ),
        });
    }
    Ok(())
}

/// Decodes `clip` canonically and keeps the output frames `keep` picks.
///
/// `keep` receives the number of output frames at `request.fps` ([`output_sources`]) and
/// returns the indices to keep, in the order wanted (an index may repeat). Only the source
/// frames behind those indices are converted; every frame is hashed.
///
/// # Errors
/// [`BakerError::FfmpegNotFound`], [`BakerError::Io`] for a missing clip, and
/// [`BakerError::Decode`] for every [`DecodeError`].
pub fn decode_clip(
    ffmpeg: &Path,
    clip: &Path,
    request: DecodeRequest,
    keep: impl FnOnce(usize) -> Vec<usize>,
) -> Result<DecodedClip, BakerError> {
    require_inputs(ffmpeg, clip)?;
    if let Some(format) = still_format(clip)? {
        return decode_still(clip, format, request, keep);
    }
    let decoder = decoder_version(ffmpeg)?;
    let info = probe_stream(ffmpeg, clip)?;
    let sources = output_sources(info.frames, info.rate, request.fps);
    let kept = keep(sources.len());
    let kept_sources = kept
        .iter()
        .map(|&index| {
            sources.get(index).copied().ok_or(DecodeError::FrameIndex {
                clip: clip.to_path_buf(),
                index,
                frames: sources.len(),
            })
        })
        .collect::<Result<Vec<usize>, DecodeError>>()?;
    let geometry = request.geometry(info.width, info.height);
    let mut converter = FrameConverter::new(clip, &info, geometry)?;
    let mut converted: BTreeMap<usize, image::RgbaImage> = BTreeMap::new();
    let wanted: std::collections::BTreeSet<usize> = kept_sources.iter().copied().collect();
    let decoded_sha256 = stream_frames(ffmpeg, clip, &info, &mut |index, frame| {
        if wanted.contains(&index) {
            converted.insert(index, converter.convert(frame)?);
        }
        Ok(())
    })?;
    let frames = kept_sources
        .iter()
        .map(|source| {
            converted.get(source).cloned().ok_or(DecodeError::Decode {
                clip: clip.to_path_buf(),
                reason: format!("source frame {source} was never decoded"),
            })
        })
        .collect::<Result<Vec<_>, DecodeError>>()?;
    Ok(DecodedClip {
        frames,
        geometry,
        output_frames: sources.len(),
        record: DecodeRecord {
            decoded_sha256,
            decoder,
            source: DecodedSource::Yuv {
                matrix: info.matrix,
                range: info.range,
                matrix_tagged: info.matrix_tagged,
            },
        },
    })
}

/// What [`decode_native`] learned of a clip: its stream and the record of the decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeDecode {
    /// The stream's properties.
    pub info: StreamInfo,
    /// The record of the decode (the whole raw stream's hash).
    pub record: DecodeRecord,
}

/// Decodes every frame of `clip` canonically at the clip's own size, without crop or scale, and
/// hands each to `visit` with its source index, as packed 8-bit RGB (`3·width·height` bytes).
/// This is the decode the alpha plates of plan `2026-12-09-grey-backdrop-ml-matting` are
/// matted on and unmixed against; every frame is converted.
///
/// # Errors
/// [`BakerError::FfmpegNotFound`], [`BakerError::Io`] for a missing clip,
/// [`BakerError::ValidationFailed`] for a still, and [`BakerError::Decode`] for every
/// [`DecodeError`].
pub fn decode_native(
    ffmpeg: &Path,
    clip: &Path,
    visit: &mut dyn FnMut(usize, &[u8]),
) -> Result<NativeDecode, BakerError> {
    require_inputs(ffmpeg, clip)?;
    if still_format(clip)?.is_some() {
        return Err(BakerError::ValidationFailed {
            name: clip.display().to_string(),
            reason: "a still has no frames to decode natively".into(),
        });
    }
    let decoder = decoder_version(ffmpeg)?;
    let info = probe_stream(ffmpeg, clip)?;
    let conversion = YuvConversion::new(
        info.width,
        info.height,
        (info.matrix, info.range),
        info.siting,
    );
    let mut rgb = Vec::new();
    let region = (0, 0, info.width, info.height);
    let decoded_sha256 = stream_frames(ffmpeg, clip, &info, &mut |index, frame| {
        conversion
            .convert_region(frame, region, &mut rgb)
            .map_err(|source| DecodeError::Convert {
                clip: clip.to_path_buf(),
                source,
            })?;
        visit(index, &rgb);
        Ok(())
    })?;
    let record = DecodeRecord {
        decoded_sha256,
        decoder,
        source: DecodedSource::Yuv {
            matrix: info.matrix,
            range: info.range,
            matrix_tagged: info.matrix_tagged,
        },
    };
    Ok(NativeDecode { info, record })
}

/// The format of `clip` when it is a PNG or JPEG still, judged by its first bytes.
fn still_format(clip: &Path) -> Result<Option<image::ImageFormat>, BakerError> {
    let io = |source: std::io::Error| BakerError::Io {
        path: clip.to_path_buf(),
        source,
    };
    let reader = image::ImageReader::open(clip)
        .map_err(io)?
        .with_guessed_format()
        .map_err(io)?;
    Ok(reader
        .format()
        .filter(|format| matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg)))
}

/// [`decode_clip`] for a still: one output frame, whatever the rate, cropped and scaled like a
/// clip frame of the same size.
fn decode_still(
    clip: &Path,
    format: image::ImageFormat,
    request: DecodeRequest,
    keep: impl FnOnce(usize) -> Vec<usize>,
) -> Result<DecodedClip, BakerError> {
    let picture = image::open(clip)
        .map_err(|source| BakerError::ImageProcessing {
            path: clip.to_path_buf(),
            source,
        })?
        .to_rgb8();
    let (width, height) = picture.dimensions();
    let pixels = picture.into_raw();
    let geometry = request.geometry(width, height);
    let crop = geometry.crop;
    let convert_failed = |source: ConvertError| DecodeError::Convert {
        clip: clip.to_path_buf(),
        source,
    };
    let row_bytes = 3 * width as usize;
    let mut region = Vec::with_capacity(3 * crop.width as usize * crop.height as usize);
    for row in pixels
        .chunks_exact(row_bytes)
        .skip(crop.y as usize)
        .take(crop.height as usize)
    {
        region.extend_from_slice(&row[3 * crop.x as usize..3 * (crop.x + crop.width) as usize]);
    }
    let mut scaler = AreaScaler::new((crop.width, crop.height), (geometry.width, geometry.height))
        .map_err(convert_failed)?;
    let frame = scaler.scale(&region).map_err(convert_failed)?;
    let frames = keep(1)
        .into_iter()
        .map(|index| {
            (index == 0)
                .then(|| frame.clone())
                .ok_or(DecodeError::FrameIndex {
                    clip: clip.to_path_buf(),
                    index,
                    frames: 1,
                })
        })
        .collect::<Result<Vec<_>, DecodeError>>()?;
    Ok(DecodedClip {
        frames,
        geometry,
        output_frames: 1,
        record: DecodeRecord {
            decoded_sha256: format!("{:x}", Sha256::digest(&pixels)),
            decoder: format!("image crate, {format:?}"),
            source: DecodedSource::Still,
        },
    })
}

/// The YUV→RGB conversion and scaler of one clip, with the RGB buffer they share.
struct FrameConverter {
    clip: PathBuf,
    conversion: YuvConversion,
    scaler: AreaScaler,
    region: (u32, u32, u32, u32),
    rgb: Vec<u8>,
}

impl FrameConverter {
    fn new(clip: &Path, info: &StreamInfo, geometry: DecodeGeometry) -> Result<Self, DecodeError> {
        let crop = geometry.crop;
        let scaler = AreaScaler::new((crop.width, crop.height), (geometry.width, geometry.height))
            .map_err(|source| DecodeError::Convert {
                clip: clip.to_path_buf(),
                source,
            })?;
        Ok(Self {
            clip: clip.to_path_buf(),
            conversion: YuvConversion::new(
                info.width,
                info.height,
                (info.matrix, info.range),
                info.siting,
            ),
            scaler,
            region: (crop.x, crop.y, crop.width, crop.height),
            rgb: Vec::new(),
        })
    }

    fn convert(&mut self, frame: Yuv420Frame<'_>) -> Result<image::RgbaImage, DecodeError> {
        let failed = |source: ConvertError| DecodeError::Convert {
            clip: self.clip.clone(),
            source,
        };
        self.conversion
            .convert_region(frame, self.region, &mut self.rgb)
            .map_err(failed)?;
        self.scaler.scale(&self.rgb).map_err(failed)
    }
}

/// Reads into `buffer` until it is full (`true`) or the stream ends before its first byte
/// (`false`); a stream that ends inside it is an error.
fn read_frame(stream: &mut impl Read, buffer: &mut [u8]) -> std::io::Result<bool> {
    let mut filled = 0;
    while filled < buffer.len() {
        match stream.read(&mut buffer[filled..]) {
            Ok(0) if filled == 0 => return Ok(false),
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    format!("the stream ended {filled} bytes into a frame"),
                ))
            }
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

/// Runs FFmpeg's raw decode of `clip`, hashes every byte, and hands each frame with its index
/// to `on_frame`. Returns the SHA-256 of the whole stream, lowercase hex, after checking that
/// FFmpeg succeeded and wrote exactly `info.frames` frames.
fn stream_frames(
    ffmpeg: &Path,
    clip: &Path,
    info: &StreamInfo,
    on_frame: &mut dyn FnMut(usize, Yuv420Frame<'_>) -> Result<(), DecodeError>,
) -> Result<String, DecodeError> {
    let failed = |reason: String| DecodeError::Decode {
        clip: clip.to_path_buf(),
        reason,
    };
    let mut child = Command::new(ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(clip)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-fps_mode",
            "passthrough",
        ])
        .args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| failed(error.to_string()))?;
    let stderr = child.stderr.take();
    let stderr_reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut pipe) = stderr {
            if let Err(error) = pipe.read_to_string(&mut text) {
                text.push_str(" (the rest of FFmpeg's messages was unreadable: ");
                text.push_str(&error.to_string());
                text.push(')');
            }
        }
        text
    });
    let read = child
        .stdout
        .take()
        .ok_or_else(|| failed("FFmpeg's output was not captured".into()))
        .and_then(|mut stdout| read_all_frames(clip, &mut stdout, info, on_frame));
    let read = match read {
        Ok(read) => Ok(read),
        Err(error) => match child.kill() {
            // The decode is abandoned: stop FFmpeg instead of waiting for the rest of a clip.
            Ok(()) => Err(error),
            Err(kill) => Err(failed(format!(
                "{error}; stopping FFmpeg failed too: {kill}"
            ))),
        },
    };
    let status = child.wait().map_err(|error| failed(error.to_string()))?;
    let message = stderr_reader
        .join()
        .unwrap_or_else(|_| "the stderr reader panicked".into());
    let (frames, hash) = read.map_err(|error| match error {
        DecodeError::Decode { reason, .. } if !message.trim().is_empty() => {
            failed(format!("{reason}; FFmpeg said: {}", message.trim()))
        }
        other => other,
    })?;
    if !status.success() {
        return Err(failed(format!(
            "FFmpeg exited with {status}: {}",
            message.trim()
        )));
    }
    if frames != info.frames {
        return Err(failed(format!(
            "FFmpeg decoded {frames} frames, ffprobe counted {} packets",
            info.frames
        )));
    }
    Ok(hash)
}

/// The read loop of [`stream_frames`]: returns the number of frames read and the stream's hash.
fn read_all_frames(
    clip: &Path,
    stdout: &mut impl Read,
    info: &StreamInfo,
    on_frame: &mut dyn FnMut(usize, Yuv420Frame<'_>) -> Result<(), DecodeError>,
) -> Result<(usize, String), DecodeError> {
    let failed = |reason: String| DecodeError::Decode {
        clip: clip.to_path_buf(),
        reason,
    };
    let mut buffer = vec![0_u8; yuv::yuv420_frame_bytes(info.width, info.height)];
    let mut hasher = Sha256::new();
    let mut index = 0;
    while read_frame(stdout, &mut buffer).map_err(|error| failed(error.to_string()))? {
        hasher.update(&buffer);
        on_frame(
            index,
            Yuv420Frame {
                bytes: &buffer,
                width: info.width,
                height: info.height,
            },
        )?;
        index += 1;
    }
    Ok((index, format!("{:x}", hasher.finalize())))
}

/// Re-decodes `clip` and checks its raw stream against `recorded` (stop rule S-1). Nothing is
/// converted; only the hash is compared.
///
/// # Errors
/// As [`decode_clip`]; [`DecodeError::DecodedHashMismatch`] (through [`BakerError::Decode`])
/// naming both decoder versions when the hashes differ.
pub fn verify_decoded(
    ffmpeg: &Path,
    clip: &Path,
    recorded: &DecodeRecord,
) -> Result<(), BakerError> {
    let request = DecodeRequest {
        framing: BakeFraming::CenterCrop,
        frame_size: 1,
        fps: 1,
        supersampled: false,
    };
    let fresh = decode_clip(ffmpeg, clip, request, |_| Vec::new())?;
    if fresh.record.decoded_sha256 == recorded.decoded_sha256 {
        return Ok(());
    }
    Err(DecodeError::DecodedHashMismatch {
        clip: clip.to_path_buf(),
        recorded: recorded.decoded_sha256.clone(),
        actual: fresh.record.decoded_sha256,
        recorded_decoder: recorded.decoder.clone(),
        current_decoder: fresh.record.decoder,
    }
    .into())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const RATE_24: FrameRate = FrameRate { num: 24, den: 1 };

    #[test]
    fn output_frames_follow_the_fps_filter() {
        let sources = output_sources(96, RATE_24, 15);
        assert_eq!(sources.len(), 60);
        // round(j · 1.6): 0, 1.6 → 2, 3.2 → 3, 4.8 → 5, 6.4 → 6, 8 → 8.
        assert_eq!(&sources[..6], &[0, 2, 3, 5, 6, 8]);
        assert_eq!(sources.last(), Some(&94));
        // Same rate: every frame once.
        assert_eq!(
            output_sources(31, FrameRate { num: 15, den: 1 }, 15),
            (0..31).collect::<Vec<_>>()
        );
        // Doubling the rate shows every frame twice (half up: 0, 0.5 → 1, 1, 1.5 → 2 ...).
        assert_eq!(
            output_sources(3, FrameRate { num: 1, den: 1 }, 2),
            vec![0, 1, 1, 2, 2]
        );
        // NTSC 30000/1001 to 15: about every second frame.
        let ntsc = output_sources(
            100,
            FrameRate {
                num: 30_000,
                den: 1001,
            },
            15,
        );
        assert_eq!(&ntsc[..4], &[0, 2, 4, 6]);
        assert_eq!(output_sources(0, RATE_24, 15), Vec::<usize>::new());
        assert_eq!(output_sources(10, RATE_24, 0), Vec::<usize>::new());
    }

    fn report(stream: &serde_json::Value, pts: &[i64]) -> serde_json::Value {
        let packets: Vec<serde_json::Value> = pts
            .iter()
            .map(|p| serde_json::json!({ "pts": p }))
            .collect();
        serde_json::json!({ "streams": [stream], "packets": packets })
    }

    fn veo_stream() -> serde_json::Value {
        serde_json::json!({
            "codec_name": "h264", "pix_fmt": "yuv420p", "width": 1280, "height": 720,
            "r_frame_rate": "24/1", "time_base": "1/12288", "color_space": "smpte170m",
            "color_range": "tv", "chroma_location": "left"
        })
    }

    #[test]
    fn a_veo_stream_is_accepted_with_its_tags() {
        // Decode order: B-frames after their reference.
        let pts = [0, 1536, 512, 1024, 2048];
        let info = probe::stream_info(Path::new("c.mp4"), &report(&veo_stream(), &pts)).unwrap();
        assert_eq!((info.width, info.height, info.frames), (1280, 720, 5));
        assert_eq!(info.matrix, YuvMatrix::Bt601);
        assert!(info.matrix_tagged);
        assert_eq!(info.range, YuvRange::Limited);
        assert_eq!(info.siting, ChromaSiting::Left);
    }

    #[test]
    fn an_untagged_stream_is_bt601_limited_and_says_it_was_assumed() {
        let mut stream = veo_stream();
        stream["color_space"] = "unknown".into();
        stream["color_range"] = "unknown".into();
        let info = probe::stream_info(Path::new("c.mp4"), &report(&stream, &[0, 512])).unwrap();
        assert_eq!(
            (info.matrix, info.range),
            (YuvMatrix::Bt601, YuvRange::Limited)
        );
        assert!(!info.matrix_tagged);
    }

    #[test]
    fn other_codecs_formats_and_matrices_are_refused() {
        for (field, value) in [
            ("codec_name", "ffv1"),
            ("pix_fmt", "yuv444p"),
            ("pix_fmt", "yuv420p10le"),
            ("color_space", "bt2020nc"),
            ("chroma_location", "weird"),
        ] {
            let mut stream = veo_stream();
            stream[field] = value.into();
            let result = probe::stream_info(Path::new("c.mp4"), &report(&stream, &[0, 512]));
            assert!(
                matches!(result, Err(DecodeError::UnsupportedStream { .. })),
                "{field} {value}: {result:?}"
            );
        }
    }

    #[test]
    fn a_variable_rate_is_refused_but_container_rounding_is_not() {
        let refused =
            probe::stream_info(Path::new("c.mp4"), &report(&veo_stream(), &[0, 512, 1300]));
        assert!(
            matches!(refused, Err(DecodeError::VariableFrameRate { .. })),
            "{refused:?}"
        );
        // 15 fps in a millisecond time base: 0, 67, 133, 200 (rounded).
        let mut stream = veo_stream();
        stream["r_frame_rate"] = "15/1".into();
        stream["time_base"] = "1/1000".into();
        let rounded = probe::stream_info(Path::new("c.mkv"), &report(&stream, &[0, 67, 133, 200]));
        assert_eq!(rounded.unwrap().frames, 4);
        let off = probe::stream_info(Path::new("c.mkv"), &report(&stream, &[0, 67, 140]));
        assert!(matches!(off, Err(DecodeError::VariableFrameRate { .. })));
    }

    #[test]
    fn the_decode_files_hold_no_float_arithmetic() {
        // The decode itself is integer only (D-1); floats belong to the matte's `colour`.
        for (name, source) in [
            ("canonical_decode.rs", include_str!("canonical_decode.rs")),
            ("yuv.rs", include_str!("canonical_decode/yuv.rs")),
            (
                "area_scale.rs",
                include_str!("canonical_decode/area_scale.rs"),
            ),
        ] {
            let production = source.split("#[cfg(test)]").next().unwrap_or("");
            let code = production
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            for banned in ["f32", "f64", "as_f64"] {
                assert!(!code.contains(banned), "`{banned}` in {name}");
            }
        }
    }
}
