//! The plate-set record `plates.ron` and its loader (plan
//! `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, D-2 and check P-1).
//!
//! # Responsibility
//! - [`PlateRecord`] is the strict RON record a matting tool writes beside its alpha plates:
//!   the clip it matted, the tool and alpha source with their hashes, every parameter, the
//!   tool's own backdrop measure, the host (for the record only), and the hashes of the plates.
//! - [`load_plate_set`] reads a plate-set directory, checks the record's shape and identifiers,
//!   decodes every plate PNG and verifies every recorded hash (P-1). It returns the planes the
//!   colour stage reads.
//!
//! # How it fits
//! A plate set is written outside this crate by `tools/matting/` (or, for the pilot, by a
//! scratch export). [`super::bake_plated_clip`] and `asset_baker plates verify` load it here
//! first; nothing downstream reads a plate that did not pass P-1.
//!
//! # Invariants
//! - **Opaque identifiers.** Tool, alpha-source and model ids are data; no code names one.
//!   They are restricted to `[A-Za-z0-9_.-]` (model ids may also hold `/`), so they cannot
//!   carry paths or markup into provenance.
//! - **Content addressing.** A plate set lives in a directory named by its
//!   [`PlateRecord::plate_set_id`], the first 16 hex digits of `plates_sha256`; a directory
//!   whose name differs is refused, so two different mattes can never share one.
//! - **Exactly the frames.** `files_sha256` lists `alpha/000000.png` up to the clip's last
//!   frame and nothing else; every plate is an 8-bit grey PNG of the clip's frame size.

use super::PlatesError;
use crate::ledger::sha256_hex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The only `plates.ron` format this baker reads.
pub const PLATE_RECORD_FORMAT_VERSION: u32 = 1;

/// File name of the record inside a plate-set directory.
pub const PLATE_RECORD_FILE: &str = "plates.ron";

/// Number of hex digits of `plates_sha256` that name a plate set's directory.
pub const PLATE_SET_ID_DIGITS: usize = 16;

/// The clip a plate set was matted from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateSource {
    /// File name of the clip (no directory).
    pub clip_file: String,
    /// SHA-256 of the clip file, lowercase hex.
    pub clip_sha256: String,
    /// SHA-256 of the canonical decode's raw stream
    /// ([`crate::canonical_decode::DecodeRecord::decoded_sha256`]) when the tool matted the
    /// baker's own decode (`asset_baker decode-frames`); `None` when it decoded the clip itself.
    pub decoded_sha256: Option<String>,
    /// The decoder the tool matted, as text (for example the canonical decode, or FFmpeg's
    /// spline scaler to rgb48 for the pilot).
    pub decoder: String,
    /// Number of source frames, one plate each.
    pub frames: u32,
    /// Frame width, in pixels.
    pub width: u32,
    /// Frame height, in pixels.
    pub height: u32,
    /// SHA-256 of the raw stream of the decode the alpha source's models read, when it is not
    /// the canonical one (plan Amendment 5: FFmpeg's spline scaler to rgb48 on the canonical
    /// decode's grid); `None` when the models read the decode above. Provenance only: the
    /// colour and every check use the canonical decode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_input_sha256: Option<String>,
    /// That decode, as text; `None` with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_input_decoder: Option<String>,
}

/// The matting tool that wrote a plate set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateTool {
    /// Tool identifier, `[A-Za-z0-9_.-]`.
    pub id: String,
    /// Tool version.
    pub version: String,
    /// SHA-256 of the tool's source tree (or script) at run time, lowercase hex.
    pub tree_sha256: String,
    /// SHA-256 of the dependency lock file the tool ran from, if it had one.
    pub lock_sha256: Option<String>,
}

/// One model an alpha source ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelRecord {
    /// Model identifier, `[A-Za-z0-9_.-/]`.
    pub id: String,
    /// Revision (a commit or release tag).
    pub revision: String,
    /// SHA-256 of the weights file, lowercase hex.
    pub weights_sha256: String,
    /// The licence the weights and code are under, as text.
    pub licence: String,
}

/// The alpha source of a plate set (D-3: sources are plugins, named by data).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlphaSourceRecord {
    /// Source identifier, `[A-Za-z0-9_.-]`, for example `birefnet_haze` or `matanyone2_haze`.
    pub id: String,
    /// Every model the source ran.
    pub models: Vec<ModelRecord>,
    /// SHA-256 of a seed mask (a keyframe's real alpha) the source started from, if any.
    pub seed_mask_sha256: Option<String>,
}

/// The tool's own measure of the backdrop, which the baker's fit must agree with (P-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolBackdrop {
    /// The backdrop at the frame centre, mean over the clip, as sRGB bytes.
    pub srgb8: [u8; 3],
    /// Largest spatial range of the fitted surface in linear light, in thousandths.
    pub spatial_range_lin_milli: u32,
    /// The tool's noise floor, in thousandths of an OKLab distance.
    pub noise_oklab_milli: u32,
}

/// The host a plate set was made on: for the record only, never checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostRecord {
    /// CPU model.
    pub cpu: String,
    /// Threads the tool used.
    pub threads: u32,
    /// Library name → version, as the tool reported them.
    pub libraries: BTreeMap<String, String>,
}

/// `plates.ron`: the record of one plate set (D-2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateRecord {
    /// [`PLATE_RECORD_FORMAT_VERSION`].
    pub format_version: u32,
    /// The clip matted.
    pub source: PlateSource,
    /// The tool that matted it.
    pub tool: PlateTool,
    /// The alpha source the tool ran.
    pub alpha_source: AlphaSourceRecord,
    /// Every parameter of the run, name → value as text.
    pub params: BTreeMap<String, String>,
    /// The tool's backdrop measure.
    pub backdrop: ToolBackdrop,
    /// The host, for the record only.
    pub host: HostRecord,
    /// SHA-256 over the decoded 8-bit planes concatenated in frame order (row-major, one byte
    /// per pixel), lowercase hex.
    pub plates_sha256: String,
    /// SHA-256 of every plate file, by its path relative to the plate-set directory.
    pub files_sha256: BTreeMap<String, String>,
}

impl PlateRecord {
    /// The plate set's identifier: the first [`PLATE_SET_ID_DIGITS`] hex digits of
    /// `plates_sha256`.
    #[must_use]
    pub fn plate_set_id(&self) -> String {
        self.plates_sha256
            .chars()
            .take(PLATE_SET_ID_DIGITS)
            .collect()
    }

    /// Parses a record and checks its shape: the format version, every identifier's
    /// characters, every hash's form, and that `files_sha256` lists exactly one plate per
    /// frame.
    ///
    /// # Errors
    /// [`PlatesError::Record`] naming `path` and the first problem.
    pub fn parse(text: &str, path: &Path) -> Result<Self, PlatesError> {
        let refuse = |reason: String| PlatesError::Record {
            path: path.to_path_buf(),
            reason,
        };
        let record: Self = ron::from_str(text).map_err(|error| refuse(error.to_string()))?;
        if record.format_version != PLATE_RECORD_FORMAT_VERSION {
            return Err(refuse(format!(
                "format_version {} is not {PLATE_RECORD_FORMAT_VERSION}",
                record.format_version
            )));
        }
        check_id("tool.id", &record.tool.id, false).map_err(&refuse)?;
        check_id("alpha_source.id", &record.alpha_source.id, false).map_err(&refuse)?;
        for model in &record.alpha_source.models {
            check_id("alpha_source.models.id", &model.id, true).map_err(&refuse)?;
            check_hash("weights_sha256", &model.weights_sha256).map_err(&refuse)?;
        }
        for (name, hash) in [
            ("source.clip_sha256", Some(&record.source.clip_sha256)),
            (
                "source.decoded_sha256",
                record.source.decoded_sha256.as_ref(),
            ),
            (
                "source.model_input_sha256",
                record.source.model_input_sha256.as_ref(),
            ),
            ("tool.tree_sha256", Some(&record.tool.tree_sha256)),
            ("tool.lock_sha256", record.tool.lock_sha256.as_ref()),
            (
                "alpha_source.seed_mask_sha256",
                record.alpha_source.seed_mask_sha256.as_ref(),
            ),
            ("plates_sha256", Some(&record.plates_sha256)),
        ] {
            if let Some(hash) = hash {
                check_hash(name, hash).map_err(&refuse)?;
            }
        }
        let expected: Vec<String> = (0..record.source.frames).map(plate_file).collect();
        let listed: Vec<&String> = record.files_sha256.keys().collect();
        if listed.len() != expected.len() || listed.iter().zip(&expected).any(|(a, b)| *a != b) {
            return Err(refuse(format!(
                "files_sha256 must list exactly alpha/000000.png to {}, one per frame; it lists {} files",
                expected.last().map_or("(none)", String::as_str),
                listed.len()
            )));
        }
        for hash in record.files_sha256.values() {
            check_hash("files_sha256", hash).map_err(&refuse)?;
        }
        Ok(record)
    }
}

/// The relative path of frame `index`'s plate.
#[must_use]
pub fn plate_file(index: u32) -> String {
    format!("alpha/{index:06}.png")
}

/// Refuses an identifier with characters outside `[A-Za-z0-9_.-]` (and `/` when
/// `slash_allowed`), or an empty one.
fn check_id(field: &str, id: &str, slash_allowed: bool) -> Result<(), String> {
    let allowed = |c: char| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') || (slash_allowed && c == '/')
    };
    if id.is_empty() || !id.chars().all(allowed) || id.contains("..") {
        return Err(format!("{field} '{id}' is not a plain identifier"));
    }
    Ok(())
}

/// Refuses anything but 64 lowercase hex digits.
fn check_hash(field: &str, hash: &str) -> Result<(), String> {
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    if hash.len() != 64 || !hash.chars().all(hex) {
        return Err(format!("{field} '{hash}' is not a lowercase SHA-256"));
    }
    Ok(())
}

/// A plate set that passed P-1: its record and its decoded planes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPlates {
    /// The plate-set directory.
    pub dir: PathBuf,
    /// The record.
    pub record: PlateRecord,
    /// One 8-bit plane per frame, row-major, `width·height` bytes each.
    pub planes: Vec<Vec<u8>>,
}

impl LoadedPlates {
    /// Frame width, in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.record.source.width
    }

    /// Frame height, in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.record.source.height
    }
}

/// Loads the plate set in `dir` and verifies it (P-1): the record parses
/// ([`PlateRecord::parse`]), the directory is named by its plate-set id, every listed file
/// exists and hashes as recorded, every plate is an 8-bit grey PNG of the recorded size, and
/// `plates_sha256` equals the hash of the decoded planes.
///
/// # Errors
/// [`PlatesError::Record`] for a bad record or directory name, [`PlatesError::Io`] for a
/// missing file, [`PlatesError::Integrity`] for a hash or size that does not match.
pub fn load_plate_set(dir: &Path) -> Result<LoadedPlates, PlatesError> {
    let record_path = dir.join(PLATE_RECORD_FILE);
    let text = std::fs::read_to_string(&record_path).map_err(|source| PlatesError::Io {
        path: record_path.clone(),
        source,
    })?;
    let record = PlateRecord::parse(&text, &record_path)?;
    let id = record.plate_set_id();
    let name = dir.file_name().and_then(|name| name.to_str());
    if name != Some(id.as_str()) {
        return Err(PlatesError::Record {
            path: record_path,
            reason: format!(
                "the plate set's directory must be named {id} (its plates_sha256 prefix), not {}",
                name.unwrap_or("(none)")
            ),
        });
    }
    let (width, height) = (record.source.width, record.source.height);
    let mut planes = Vec::with_capacity(record.files_sha256.len());
    let mut hasher = Sha256::new();
    for (file, recorded) in &record.files_sha256 {
        let path = dir.join(file);
        let bytes = std::fs::read(&path).map_err(|source| PlatesError::Io {
            path: path.clone(),
            source,
        })?;
        let actual = sha256_hex(&bytes);
        if &actual != recorded {
            return Err(PlatesError::Integrity {
                dir: dir.to_path_buf(),
                reason: format!("{file} hashes {actual}, the record says {recorded}"),
            });
        }
        let plane =
            decode_plane(&bytes, (width, height)).map_err(|reason| PlatesError::Integrity {
                dir: dir.to_path_buf(),
                reason: format!("{file}: {reason}"),
            })?;
        hasher.update(&plane);
        planes.push(plane);
    }
    let planes_hash = format!("{:x}", hasher.finalize());
    if planes_hash != record.plates_sha256 {
        return Err(PlatesError::Integrity {
            dir: dir.to_path_buf(),
            reason: format!(
                "the decoded planes hash {planes_hash}, the record's plates_sha256 is {}",
                record.plates_sha256
            ),
        });
    }
    Ok(LoadedPlates {
        dir: dir.to_path_buf(),
        record,
        planes,
    })
}

/// Decodes one plate PNG, which must be 8-bit grey of exactly `size`.
fn decode_plane(bytes: &[u8], (width, height): (u32, u32)) -> Result<Vec<u8>, String> {
    let picture = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    let image::DynamicImage::ImageLuma8(plane) = picture else {
        return Err(format!("is {:?}, not an 8-bit grey PNG", picture.color()));
    };
    if plane.dimensions() != (width, height) {
        let (w, h) = plane.dimensions();
        return Err(format!("is {w}x{h}, the clip is {width}x{height}"));
    }
    Ok(plane.into_raw())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn hash(byte: char) -> String {
        byte.to_string().repeat(64)
    }

    /// A valid record of `frames` frames, as RON text.
    pub(crate) fn record_text(frames: u32, tool_id: &str) -> String {
        let files: Vec<String> = (0..frames)
            .map(|i| format!("\"{}\": \"{}\"", plate_file(i), hash('b')))
            .collect();
        format!(
            r#"(
    format_version: 1,
    source: (clip_file: "c.mp4", clip_sha256: "{a}", decoded_sha256: None,
             decoder: "test", frames: {frames}, width: 4, height: 2),
    tool: (id: "{tool_id}", version: "1", tree_sha256: "{a}", lock_sha256: None),
    alpha_source: (id: "stub_source", models: [(id: "org/model-1", revision: "r1",
                   weights_sha256: "{a}", licence: "MIT")], seed_mask_sha256: None),
    params: {{"choke_px": "0.5"}},
    backdrop: (srgb8: (128, 128, 128), spatial_range_lin_milli: 3, noise_oklab_milli: 7),
    host: (cpu: "test", threads: 1, libraries: {{}}),
    plates_sha256: "{a}",
    files_sha256: {{{files}}},
)"#,
            a = hash('a'),
            files = files.join(", ")
        )
    }

    #[test]
    fn a_valid_record_parses_and_names_its_set() {
        let record = PlateRecord::parse(&record_text(2, "tool_1.0"), Path::new("p")).unwrap();
        assert_eq!(record.plate_set_id(), "a".repeat(16));
        assert_eq!(record.alpha_source.models[0].id, "org/model-1");
    }

    #[test]
    fn the_model_input_decode_is_optional_and_parsed_when_present() {
        let without = PlateRecord::parse(&record_text(2, "tool"), Path::new("p")).unwrap();
        assert_eq!(without.source.model_input_sha256, None);
        let text = record_text(2, "tool").replacen(
            "height: 2)",
            &format!(
                "height: 2, model_input_sha256: Some(\"{}\"), model_input_decoder: Some(\"ffmpeg\"))",
                hash('c')
            ),
            1,
        );
        let with = PlateRecord::parse(&text, Path::new("p")).unwrap();
        assert_eq!(with.source.model_input_sha256, Some(hash('c')));
        assert_eq!(with.source.model_input_decoder.as_deref(), Some("ffmpeg"));
    }

    #[test]
    fn unknown_fields_bad_ids_bad_hashes_and_missing_frames_are_refused() {
        let good = record_text(2, "tool");
        let cases = [
            good.replacen("format_version: 1,", "format_version: 1, extra: 3,", 1),
            good.replacen("format_version: 1", "format_version: 2", 1),
            record_text(2, "tool/../x"),
            record_text(2, "tool id"),
            good.replacen(
                &format!("plates_sha256: \"{}\"", hash('a')),
                "plates_sha256: \"ABC\"",
                1,
            ),
            good.replacen(
                &format!("\"{}\": \"{}\", ", plate_file(0), hash('b')),
                "",
                1,
            ),
            good.replacen("frames: 2", "frames: 3", 1),
            good.replacen(
                "height: 2)",
                "height: 2, model_input_sha256: Some(\"ABC\"))",
                1,
            ),
        ];
        for (index, text) in cases.iter().enumerate() {
            let result = PlateRecord::parse(text, Path::new("p"));
            assert!(
                matches!(result, Err(PlatesError::Record { .. })),
                "case {index}: {result:?}"
            );
        }
    }

    fn write_set(root: &Path, planes: &[Vec<u8>], size: (u32, u32)) -> PathBuf {
        let mut hasher = Sha256::new();
        for plane in planes {
            hasher.update(plane);
        }
        let plates = format!("{:x}", hasher.finalize());
        let dir = root.join(&plates[..16]);
        std::fs::create_dir_all(dir.join("alpha")).unwrap();
        let mut files = Vec::new();
        for (index, plane) in planes.iter().enumerate() {
            let file = plate_file(u32::try_from(index).unwrap());
            let picture = image::GrayImage::from_raw(size.0, size.1, plane.clone()).unwrap();
            picture.save(dir.join(&file)).unwrap();
            let bytes = std::fs::read(dir.join(&file)).unwrap();
            files.push(format!("\"{file}\": \"{}\"", sha256_hex(&bytes)));
        }
        let text = record_text(u32::try_from(planes.len()).unwrap(), "tool").replacen(
            &format!("plates_sha256: \"{}\"", hash('a')),
            &format!("plates_sha256: \"{plates}\""),
            1,
        );
        let start = text.find("files_sha256: {").unwrap();
        let text = format!(
            "{}files_sha256: {{{}}},\n)",
            &text[..start],
            files.join(", ")
        );
        std::fs::write(dir.join(PLATE_RECORD_FILE), text).unwrap();
        dir
    }

    #[test]
    fn a_written_set_loads_and_a_changed_byte_fails_integrity() {
        let root = tempfile::tempdir().unwrap();
        let planes = vec![vec![0, 255, 128, 0, 0, 0, 7, 9], vec![1; 8]];
        let dir = write_set(root.path(), &planes, (4, 2));
        let loaded = load_plate_set(&dir).unwrap();
        assert_eq!(loaded.planes, planes);
        // One byte of one PNG changed: its file hash no longer matches (P-1).
        let file = dir.join(plate_file(1));
        let mut bytes = std::fs::read(&file).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        std::fs::write(&file, bytes).unwrap();
        assert!(matches!(
            load_plate_set(&dir),
            Err(PlatesError::Integrity { .. })
        ));
    }

    #[test]
    fn a_set_in_a_directory_not_named_by_its_id_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let dir = write_set(root.path(), &[vec![3; 8]], (4, 2));
        let moved = root.path().join("renamed");
        std::fs::rename(&dir, &moved).unwrap();
        assert!(matches!(
            load_plate_set(&moved),
            Err(PlatesError::Record { .. })
        ));
    }
}
