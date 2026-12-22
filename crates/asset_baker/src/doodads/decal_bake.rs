//! The decal atlas bake (plan `docs/plans/2026-12-16-map-look.md` D-7, D-8) and its
//! provenance record (T-11).
//!
//! # Responsibility
//! - **Bake.** [`bake_decals`] reads every decal look's generated source from a checkout of the
//!   media repository (Q0245's default (a): the alpha sources live only there, at the commit
//!   the catalog pins), reduces it to [`DECAL_TEXTURE_SIZE`]² by a box filter in premultiplied
//!   linear light, and writes two PNGs per look: the sRGB albedo with straight alpha, and a
//!   tangent-space normal derived from the decal's luminance over mid grey.
//! - **Provenance.** The same run writes `<atlas_dir>/decals.provenance.ron`: per look its
//!   origin, the source's SHA-256 and the SHA-256 of both baked files. [`verify_decal_provenance`]
//!   checks the record against the installed files and the money ledger without the media
//!   checkout: the source's hash must be the bytes the ledger says the request downloaded.
//!
//! # How it fits
//! `asset_baker bake-decals --theme <slug> --media-source ROOT=COMMIT` calls [`bake_decals`];
//! the client loads the baked layers into two texture arrays and builds their mips.
//!
//! # Invariants
//! - The bake refuses a source whose catalog commit is not the checkout's commit, so a record
//!   never names a commit the bytes did not come from (the baker never runs git; `verify-media`
//!   checks what a commit holds).
//! - The reduction is a fixed box filter over whole source pixels: the same source gives the
//!   same bytes on every host.

use super::{DecalLayer, DoodadCatalog, DoodadError, DoodadTheme};
use crate::ledger::{sha256_hex, LedgerEvent, LedgerRecord};
use crate::provenance::MediaSource;
use crate::terrain_texture::{
    derive_height, derive_normal, linear_to_srgb, srgb_bytes_to_linear, Rgba32FImage, Rgba8Image,
};
use crate::terrain_theme::SourceOrigin;
use image::Rgba;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Edge length of a baked decal layer in texels.
pub const DECAL_TEXTURE_SIZE: u32 = 512;

/// The `format_version` of a [`DecalProvenance`] record.
pub const DECAL_PROVENANCE_FORMAT_VERSION: u32 = 1;

/// Linear grey the decal is composited over to derive its height: dark parts sink, bright
/// parts rise relative to the ground around them.
const HEIGHT_BACKDROP_LINEAR: f32 = 0.18;

/// The alpha above which a texel counts as covered in [`DecalBakeReport`]'s coverage.
pub const COVERAGE_ALPHA: f32 = 0.5;

/// `<atlas_dir>/decals.provenance.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecalProvenance {
    /// [`DECAL_PROVENANCE_FORMAT_VERSION`].
    pub format_version: u32,
    /// The theme's slug.
    pub theme: String,
    /// The bake command that wrote the files.
    pub bake: String,
    /// One record per decal look, in catalog order.
    pub decals: Vec<DecalRecord>,
}

/// One decal look's source and baked files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecalRecord {
    /// The look's slug.
    pub look: String,
    /// Where the source came from (as in the catalog).
    pub origin: SourceOrigin,
    /// SHA-256 of the source file in the media repository, lowercase hex.
    pub source_sha256: String,
    /// SHA-256 of each baked file, by path relative to the asset root.
    pub baked: BTreeMap<String, String>,
}

/// What a bake made, per look.
#[derive(Debug, Clone, PartialEq)]
pub struct DecalBakeReport {
    /// Per look: its slug and the share of its baked texels with alpha above
    /// [`COVERAGE_ALPHA`].
    pub looks: Vec<(String, f32)>,
    /// The provenance record's path relative to the asset root.
    pub provenance: PathBuf,
}

impl fmt::Display for DecalBakeReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (slug, coverage) in &self.looks {
            writeln!(f, "  {slug}: coverage {:.1} %", coverage * 100.0)?;
        }
        write!(f, "  provenance: {}", self.provenance.display())
    }
}

/// Bakes every decal look of theme `theme_slug` of the catalog at `catalog_path` into
/// `assets_dir`, reading the sources from `media`.
///
/// # Errors
/// [`DoodadError::Source`] for a source whose commit is not `media`'s or whose size is not a
/// square multiple of [`DECAL_TEXTURE_SIZE`]; [`DoodadError::Image`] and [`DoodadError::Io`]
/// for files that cannot be read or written; the catalog's own errors.
pub fn bake_decals(
    catalog_path: &Path,
    theme_slug: &str,
    assets_dir: &Path,
    media: &MediaSource,
) -> Result<DecalBakeReport, DoodadError> {
    let catalog = DoodadCatalog::load(catalog_path)?;
    let theme = catalog.theme(theme_slug)?;
    let mut looks = Vec::new();
    let mut records = Vec::new();
    for layer in theme.decal_layers() {
        let (record, coverage) = bake_one(theme, &layer, assets_dir, media)?;
        looks.push((layer.look.slug.clone(), coverage));
        records.push(record);
    }
    let record = DecalProvenance {
        format_version: DECAL_PROVENANCE_FORMAT_VERSION,
        theme: theme_slug.to_string(),
        bake: format!(
            "asset_baker bake-decals --theme {theme_slug} --media-source <media checkout>={}",
            media.commit()
        ),
        decals: records,
    };
    let provenance = theme.decal_provenance_path();
    write_ron(&assets_dir.join(&provenance), &record)?;
    Ok(DecalBakeReport { looks, provenance })
}

/// Bakes one look and returns its record and coverage.
fn bake_one(
    theme: &DoodadTheme,
    layer: &DecalLayer<'_>,
    assets_dir: &Path,
    media: &MediaSource,
) -> Result<(DecalRecord, f32), DoodadError> {
    let look = layer.look;
    let (bytes, premultiplied) = read_source(look, media, DECAL_TEXTURE_SIZE)?;
    let albedo = straight_srgb(&premultiplied);
    let normal = derive_normal(
        &derive_height(&over_backdrop(&premultiplied)),
        layer.normal_strength,
    );
    let paths = theme.decal_paths(&look.slug);
    let mut baked = BTreeMap::new();
    for (rel, img) in [(&paths.albedo, &albedo), (&paths.normal, &normal)] {
        baked.insert(record_path(rel), write_png(&assets_dir.join(rel), img)?);
    }
    let record = DecalRecord {
        look: look.slug.clone(),
        origin: look.origin.clone(),
        source_sha256: sha256_hex(&bytes),
        baked,
    };
    Ok((record, coverage(&albedo)))
}

/// Reads look `look`'s source from the media checkout `media` (refusing a checkout of another
/// commit than the catalog pins) and reduces it to `size`² in premultiplied linear light.
/// Returns the source's bytes and the reduction.
///
/// # Errors
/// [`DoodadError::Source`] for a commit mismatch or a source of the wrong shape,
/// [`DoodadError::Io`] and [`DoodadError::Image`] for one that cannot be read or decoded.
pub(super) fn read_source(
    look: &super::DoodadLook,
    media: &MediaSource,
    size: u32,
) -> Result<(Vec<u8>, Rgba32FImage), DoodadError> {
    if look.origin.media_commit != media.commit() {
        return Err(DoodadError::Source {
            look: look.slug.clone(),
            reason: format!(
                "the catalog pins media commit {}, the checkout is {}",
                look.origin.media_commit,
                media.commit()
            ),
        });
    }
    let source = media.root().join(&look.origin.media_path);
    let bytes = std::fs::read(&source).map_err(|e| DoodadError::Io {
        path: source.clone(),
        source: e,
    })?;
    let decoded = image::load_from_memory(&bytes)
        .map_err(|e| DoodadError::Image {
            path: source.clone(),
            message: e.to_string(),
        })?
        .to_rgba8();
    let premultiplied =
        reduce_premultiplied(&decoded, size).map_err(|reason| DoodadError::Source {
            look: look.slug.clone(),
            reason,
        })?;
    Ok((bytes, premultiplied))
}

/// Reduces a square source whose side is a multiple of `size` to `size`² by averaging each
/// block of source pixels in premultiplied linear light. The result is linear RGB
/// premultiplied by alpha.
///
/// # Errors
/// The reason, for a source that is not square or whose side is not a multiple of `size`.
pub(super) fn reduce_premultiplied(src: &Rgba8Image, size: u32) -> Result<Rgba32FImage, String> {
    let (width, height) = src.dimensions();
    if width != height || width < size || width % size != 0 {
        return Err(format!(
            "the source is {width}x{height}; it must be square with a side that is a multiple of {size}"
        ));
    }
    let k = width / size;
    #[expect(
        clippy::cast_precision_loss,
        reason = "a block holds at most a few hundred pixels"
    )]
    let inv = 1.0 / (k * k) as f32;
    let mut out = Rgba32FImage::new(size, size);
    let linear = srgb_bytes_to_linear();
    for (ox, oy, pixel) in out.enumerate_pixels_mut() {
        let mut sum = [0.0f32; 4];
        for sy in oy * k..(oy + 1) * k {
            for sx in ox * k..(ox + 1) * k {
                let p = src.get_pixel(sx, sy);
                let a = f32::from(p[3]) / 255.0;
                for c in 0..3 {
                    sum[c] += linear[usize::from(p[c])] * a;
                }
                sum[3] += a;
            }
        }
        *pixel = Rgba(sum.map(|s| s * inv));
    }
    Ok(out)
}

/// Premultiplied linear RGBA to sRGB with straight alpha; a fully clear texel is black.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "values are clamped into 0..=255 before the cast"
)]
pub(super) fn straight_srgb(premultiplied: &Rgba32FImage) -> Rgba8Image {
    let to_byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let mut out = Rgba8Image::new(premultiplied.width(), premultiplied.height());
    for (x, y, p) in premultiplied.enumerate_pixels() {
        let a = p[3];
        let rgb = |c: usize| {
            if a > 0.0 {
                to_byte(linear_to_srgb(p[c] / a))
            } else {
                0
            }
        };
        out.put_pixel(x, y, Rgba([rgb(0), rgb(1), rgb(2), to_byte(a)]));
    }
    out
}

/// The decal composited over [`HEIGHT_BACKDROP_LINEAR`] grey, opaque, in linear light.
fn over_backdrop(premultiplied: &Rgba32FImage) -> Rgba32FImage {
    let mut out = Rgba32FImage::new(premultiplied.width(), premultiplied.height());
    for (x, y, p) in premultiplied.enumerate_pixels() {
        let back = HEIGHT_BACKDROP_LINEAR * (1.0 - p[3]);
        out.put_pixel(x, y, Rgba([p[0] + back, p[1] + back, p[2] + back, 1.0]));
    }
    out
}

/// The share of texels whose alpha exceeds [`COVERAGE_ALPHA`].
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "texel counts of one layer are exact in f32"
)]
pub fn coverage(albedo: &Rgba8Image) -> f32 {
    let threshold = COVERAGE_ALPHA * 255.0;
    let covered = albedo
        .pixels()
        .filter(|p| f32::from(p[3]) > threshold)
        .count();
    covered as f32 / (albedo.width() * albedo.height()).max(1) as f32
}

/// Writes `img` as a PNG at `path`, creating its directory, and returns the file's SHA-256.
pub(super) fn write_png(path: &Path, img: &Rgba8Image) -> Result<String, DoodadError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|source| DoodadError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    }
    img.save(path).map_err(|e| DoodadError::Image {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    hash_file(path)
}

/// SHA-256 of the file at `path`.
pub(super) fn hash_file(path: &Path) -> Result<String, DoodadError> {
    std::fs::read(path)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|source| DoodadError::Io {
            path: path.to_path_buf(),
            source,
        })
}

/// Writes `value` as pretty RON with `\n` line ends.
pub(super) fn write_ron<T: Serialize>(path: &Path, value: &T) -> Result<(), DoodadError> {
    let config = ron::ser::PrettyConfig::new().new_line("\n".to_string());
    let text = ron::ser::to_string_pretty(value, config).map_err(|e| DoodadError::Ron {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    std::fs::write(path, format!("{text}\n")).map_err(|source| DoodadError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// A relative path as recorded: `/`-separated.
pub(super) fn record_path(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Reads theme `theme`'s decal provenance record under `assets_dir`.
///
/// # Errors
/// [`DoodadError::Io`] or [`DoodadError::Ron`].
pub fn read_decal_provenance(
    theme: &DoodadTheme,
    assets_dir: &Path,
) -> Result<DecalProvenance, DoodadError> {
    let path = assets_dir.join(theme.decal_provenance_path());
    let text = std::fs::read_to_string(&path).map_err(|source| DoodadError::Io {
        path: path.clone(),
        source,
    })?;
    ron::from_str(&text).map_err(|e| DoodadError::Ron {
        path,
        message: e.to_string(),
    })
}

/// Every problem that keeps theme `theme_slug`'s decal provenance under `assets_dir` from
/// vouching for the installed decal layers, given the ledger's `records`. Empty means
/// verified: every decal look is recorded with the catalog's origin, both baked files hash as
/// recorded, and the ledger's `image_downloaded` line of the origin's request has the
/// recorded source hash.
#[must_use]
pub fn verify_decal_provenance(
    theme_slug: &str,
    theme: &DoodadTheme,
    assets_dir: &Path,
    records: &[LedgerRecord],
) -> Vec<String> {
    let record = match read_decal_provenance(theme, assets_dir) {
        Ok(record) => record,
        Err(err) => return vec![format!("decal provenance unreadable: {err}")],
    };
    let mut problems = Vec::new();
    if record.format_version != DECAL_PROVENANCE_FORMAT_VERSION || record.theme != theme_slug {
        problems.push(format!(
            "record is format {} of theme '{}'",
            record.format_version, record.theme
        ));
    }
    let expected: Vec<(&super::DoodadLook, Vec<PathBuf>)> = theme
        .decal_layers()
        .iter()
        .map(|layer| {
            let paths = theme.decal_paths(&layer.look.slug);
            (layer.look, vec![paths.albedo, paths.normal])
        })
        .collect();
    problems.extend(verify_records(
        &expected,
        &record.decals,
        assets_dir,
        records,
    ));
    problems
}

/// Every problem that keeps the provenance `recorded` from vouching for the baked files of the
/// looks `expected` (each with its baked paths relative to `assets_dir`), given the ledger's
/// `records`: a look missing from the record or recorded with another origin, a baked file
/// whose hash differs from its record, and a source hash the ledger's `image_downloaded` line
/// of the origin's request does not confirm.
pub(super) fn verify_records(
    expected: &[(&super::DoodadLook, Vec<PathBuf>)],
    recorded: &[DecalRecord],
    assets_dir: &Path,
    records: &[LedgerRecord],
) -> Vec<String> {
    let mut problems = Vec::new();
    if recorded.len() != expected.len() {
        problems.push(format!(
            "record lists {} looks, the catalog {}",
            recorded.len(),
            expected.len()
        ));
    }
    for (look, paths) in expected {
        let slug = &look.slug;
        let Some(found) = recorded.iter().find(|d| d.look == *slug) else {
            problems.push(format!("'{slug}' is not in the record"));
            continue;
        };
        if found.origin != look.origin {
            problems.push(format!("'{slug}': origin differs from the catalog"));
        }
        for rel in paths {
            let key = record_path(rel);
            match (found.baked.get(&key), hash_file(&assets_dir.join(rel))) {
                (Some(recorded), Ok(sha)) if *recorded == sha => {}
                (None, _) => problems.push(format!("'{slug}': {key} is not recorded")),
                (Some(_), Ok(_)) => {
                    problems.push(format!("'{slug}': {key} differs from its record"));
                }
                (Some(_), Err(err)) => problems.push(format!("'{slug}': {err}")),
            }
        }
        let downloaded = records.iter().find_map(|r| match &r.event {
            LedgerEvent::ImageDownloaded {
                request_id, sha256, ..
            } if *request_id == look.origin.ledger_request => Some(sha256),
            _ => None,
        });
        match downloaded {
            Some(sha) if *sha == found.source_sha256 => {}
            Some(sha) => problems.push(format!(
                "'{slug}': the ledger's request downloaded {sha}, not the recorded source"
            )),
            None => problems.push(format!(
                "'{slug}': the ledger has no image_downloaded line for request {}",
                look.origin.ledger_request
            )),
        }
    }
    problems
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test fixtures are small and a failed invariant should fail the test"
)]
mod tests {
    use super::*;

    #[test]
    fn reduction_averages_in_premultiplied_linear_light() {
        // 2x2 block: one opaque white pixel, three clear pixels whose colour must not bleed in.
        let mut src = Rgba8Image::new(2, 2);
        src.put_pixel(0, 0, Rgba([255, 255, 255, 255]));
        for (x, y) in [(1, 0), (0, 1), (1, 1)] {
            src.put_pixel(x, y, Rgba([255, 0, 0, 0]));
        }
        let out = reduce_premultiplied(&src, 1).expect("invariant: 2 is a multiple of 1");
        let p = out.get_pixel(0, 0);
        assert!((p[3] - 0.25).abs() < 1e-6);
        assert!((p[0] - 0.25).abs() < 1e-6 && (p[1] - 0.25).abs() < 1e-6);
        let straight = straight_srgb(&out);
        // Straight colour stays white: no red from the clear pixels, no darkening.
        assert_eq!(straight.get_pixel(0, 0), &Rgba([255, 255, 255, 64]));
    }

    #[test]
    fn reduction_refuses_other_shapes() {
        assert!(reduce_premultiplied(&Rgba8Image::new(4, 2), 2).is_err());
        assert!(reduce_premultiplied(&Rgba8Image::new(3, 3), 2).is_err());
        assert!(reduce_premultiplied(&Rgba8Image::new(1, 1), 2).is_err());
    }

    #[test]
    fn a_clear_texel_is_black_and_coverage_counts_opaque_texels() {
        let clear = Rgba32FImage::from_pixel(4, 4, Rgba([0.0; 4]));
        let img = straight_srgb(&clear);
        assert!(img.pixels().all(|p| p.0 == [0, 0, 0, 0]));
        assert!(coverage(&img).abs() < f32::EPSILON);
        let mut half = img;
        for x in 0..4 {
            for y in 0..2 {
                half.put_pixel(x, y, Rgba([9, 9, 9, 200]));
            }
        }
        assert!((coverage(&half) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_dark_decal_sinks_below_the_backdrop() {
        let mut p = Rgba32FImage::from_pixel(8, 8, Rgba([0.0; 4]));
        p.put_pixel(4, 4, Rgba([0.0, 0.0, 0.0, 1.0]));
        let over = over_backdrop(&p);
        assert!((over.get_pixel(0, 0)[0] - HEIGHT_BACKDROP_LINEAR).abs() < 1e-6);
        assert!(over.get_pixel(4, 4)[0].abs() < 1e-6);
    }

    #[test]
    fn record_paths_use_forward_slashes() {
        let path = Path::new("textures").join("doodads").join("a.png");
        assert_eq!(record_path(&path), "textures/doodads/a.png");
    }
}
