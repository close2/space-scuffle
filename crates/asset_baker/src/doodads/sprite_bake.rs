//! The doodad sprite bake (plan `docs/plans/2026-12-16-map-look.md` D-8, D-10), its
//! provenance record (T-11), and the two image measures the client needs to draw a sprite: the
//! matte's bounds and the coverage-preserving mip chain.
//!
//! # Responsibility
//! - **Bake.** [`bake_sprites`] reads every sprite look's generated source from a checkout of
//!   the media repository at the commit the catalog pins (Q0245's default (a)), reduces it to
//!   [`SPRITE_TEXTURE_SIZE`]² by the decal bake's box filter in premultiplied linear light, and
//!   writes `<atlas_dir>/sprites/<slug>.png` (sRGB, straight alpha). It writes
//!   `<atlas_dir>/sprites.provenance.ron` beside it, which [`verify_sprite_provenance`] checks
//!   against the installed files and the money ledger.
//! - **Bounds.** [`alpha_bounds`] is the rectangle of a layer's covered texels: the client
//!   sizes the billboard so the drawn object, not the image's margin, is the look's height, and
//!   stands its lowest covered row on the anchor.
//! - **Mips.** [`sprite_mip_chain`] averages each level in premultiplied linear light and then
//!   rescales its alpha so the share of texels above the alpha test's threshold stays that of
//!   level 0 (I. Castaño, "Computing Alpha Mipmaps", 2010). Without it an alpha-tested sprite
//!   thins and vanishes with distance.
//!
//! # How it fits
//! `asset_baker bake-doodads --theme <slug> --media-source ROOT=COMMIT` calls [`bake_sprites`];
//! `client::doodads` loads the baked layers into one texture array with
//! [`sprite_mip_chain`]'s levels and reads [`alpha_bounds`] per layer.
//!
//! # Invariants
//! - The bake refuses a checkout whose commit is not the catalog's, as the decal bake does.
//! - Straight alpha is stored: the alpha test keeps or discards a texel whole, so a kept texel
//!   must carry its own colour, not one darkened by its coverage.

use super::decal_bake::{
    hash_file, read_source, record_path, straight_srgb, verify_records, write_png, write_ron,
    DecalRecord, COVERAGE_ALPHA,
};
use super::{DoodadCatalog, DoodadError, DoodadTheme};
use crate::ledger::{sha256_hex, LedgerRecord};
use crate::provenance::MediaSource;
use crate::terrain_texture::{linear_to_srgb_byte, srgb_bytes_to_linear, Rgba8Image};
use image::Rgba;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Edge length of a baked sprite layer in texels.
pub const SPRITE_TEXTURE_SIZE: u32 = 512;

/// The `format_version` of a [`SpriteProvenance`] record.
pub const SPRITE_PROVENANCE_FORMAT_VERSION: u32 = 1;

/// The alpha test's threshold (`AlphaMode::Mask(0.5)`, D-10), as a byte: a texel is drawn when
/// its alpha is above it.
pub const ALPHA_TEST_BYTE: u8 = 127;

/// `<atlas_dir>/sprites.provenance.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteProvenance {
    /// [`SPRITE_PROVENANCE_FORMAT_VERSION`].
    pub format_version: u32,
    /// The theme's slug.
    pub theme: String,
    /// The bake command that wrote the files.
    pub bake: String,
    /// One record per sprite look, in catalog order (the decal record's shape: origin, source
    /// hash and the baked file's hash).
    pub sprites: Vec<DecalRecord>,
}

/// The covered rectangle of a sprite layer in texture coordinates: `u` from the left, `v` from
/// the top, both in `[0, 1]`, `u0 < u1`, `v0 < v1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlphaBounds {
    /// Left edge of the leftmost covered column.
    pub u0: f32,
    /// Top edge of the topmost covered row.
    pub v0: f32,
    /// Right edge of the rightmost covered column.
    pub u1: f32,
    /// Bottom edge of the lowest covered row: the object's foot.
    pub v1: f32,
}

/// What a bake made, per look.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteBakeReport {
    /// Per look: its slug, the share of covered texels and the covered rectangle.
    pub looks: Vec<(String, f32, Option<AlphaBounds>)>,
    /// The provenance record's path relative to the asset root.
    pub provenance: PathBuf,
}

impl fmt::Display for SpriteBakeReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (slug, coverage, bounds) in &self.looks {
            write!(f, "  {slug}: coverage {:.1} %", coverage * 100.0)?;
            if let Some(b) = bounds {
                write!(
                    f,
                    ", covered u {:.3}..{:.3} v {:.3}..{:.3}",
                    b.u0, b.u1, b.v0, b.v1
                )?;
            }
            writeln!(f)?;
        }
        write!(f, "  provenance: {}", self.provenance.display())
    }
}

/// Bakes every sprite look of theme `theme_slug` of the catalog at `catalog_path` into
/// `assets_dir`, reading the sources from `media`.
///
/// # Errors
/// [`DoodadError::Source`] for a source whose commit is not `media`'s or whose size is not a
/// square multiple of [`SPRITE_TEXTURE_SIZE`]; [`DoodadError::Image`] and [`DoodadError::Io`]
/// for files that cannot be read or written; the catalog's own errors.
pub fn bake_sprites(
    catalog_path: &Path,
    theme_slug: &str,
    assets_dir: &Path,
    media: &MediaSource,
) -> Result<SpriteBakeReport, DoodadError> {
    let catalog = DoodadCatalog::load(catalog_path)?;
    let theme = catalog.theme(theme_slug)?;
    let mut looks = Vec::new();
    let mut records = Vec::new();
    for layer in theme.sprite_layers() {
        let look = layer.look;
        let (bytes, premultiplied) = read_source(look, media, SPRITE_TEXTURE_SIZE)?;
        let albedo = straight_srgb(&premultiplied);
        let rel = theme.sprite_path(&look.slug);
        let sha = write_png(&assets_dir.join(&rel), &albedo)?;
        looks.push((
            look.slug.clone(),
            super::decal_bake::coverage(&albedo),
            alpha_bounds(&albedo),
        ));
        records.push(DecalRecord {
            look: look.slug.clone(),
            origin: look.origin.clone(),
            source_sha256: sha256_hex(&bytes),
            baked: BTreeMap::from([(record_path(&rel), sha)]),
        });
    }
    let record = SpriteProvenance {
        format_version: SPRITE_PROVENANCE_FORMAT_VERSION,
        theme: theme_slug.to_string(),
        bake: format!(
            "asset_baker bake-doodads --theme {theme_slug} --media-source <media checkout>={}",
            media.commit()
        ),
        sprites: records,
    };
    let provenance = theme.sprite_provenance_path();
    write_ron(&assets_dir.join(&provenance), &record)?;
    Ok(SpriteBakeReport { looks, provenance })
}

/// The covered rectangle of `layer` (texels whose alpha is above [`ALPHA_TEST_BYTE`]), or
/// `None` when no texel is covered.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "texel coordinates of a layer are exact in f32"
)]
pub fn alpha_bounds(layer: &Rgba8Image) -> Option<AlphaBounds> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in layer.enumerate_pixels() {
        if p[3] > ALPHA_TEST_BYTE {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    if x0 == u32::MAX {
        return None;
    }
    let (w, h) = (layer.width() as f32, layer.height() as f32);
    Some(AlphaBounds {
        u0: x0 as f32 / w,
        v0: y0 as f32 / h,
        u1: (x1 + 1) as f32 / w,
        v1: (y1 + 1) as f32 / h,
    })
}

/// The mip chain of a square, power-of-two sprite layer, level 0 first, down to 1×1: each level
/// the 2×2 average of the one above in premultiplied linear light, its alpha then scaled so
/// that its share of texels above the alpha test's threshold matches level 0's (Castaño 2010).
#[must_use]
pub fn sprite_mip_chain(level0: &Rgba8Image) -> Vec<Rgba8Image> {
    let target = super::decal_bake::coverage(level0);
    let mut chain = vec![level0.clone()];
    while let Some(last) = chain.last() {
        if last.width() <= 1 || last.height() <= 1 {
            break;
        }
        let mut next = downsample_premultiplied(last);
        preserve_coverage(&mut next, target);
        chain.push(next);
    }
    chain
}

/// The 2×2 premultiplied-linear average of `img`, stored as straight-alpha sRGB.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "values are clamped into 0..=255 before the cast"
)]
fn downsample_premultiplied(img: &Rgba8Image) -> Rgba8Image {
    let (w, h) = ((img.width() / 2).max(1), (img.height() / 2).max(1));
    let to_byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let mut out = Rgba8Image::new(w, h);
    let linear = srgb_bytes_to_linear();
    for (ox, oy, pixel) in out.enumerate_pixels_mut() {
        let mut sum = [0.0f32; 4];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let sx = (ox * 2 + dx).min(img.width() - 1);
            let sy = (oy * 2 + dy).min(img.height() - 1);
            let p = img.get_pixel(sx, sy);
            let a = f32::from(p[3]) / 255.0;
            for c in 0..3 {
                sum[c] += linear[usize::from(p[c])] * a;
            }
            sum[3] += a;
        }
        let a = sum[3] / 4.0;
        let rgb = |c: usize| {
            if sum[3] > 0.0 {
                linear_to_srgb_byte(sum[c] / sum[3])
            } else {
                0
            }
        };
        *pixel = Rgba([rgb(0), rgb(1), rgb(2), to_byte(a)]);
    }
    out
}

/// Scales `img`'s alpha so its share of texels above [`COVERAGE_ALPHA`] is as close to
/// `target` as its alpha values allow. Texels of equal alpha pass or fail together, so the
/// threshold goes midway between two neighbouring distinct alpha values: below or above the
/// group holding the `target` boundary, whichever count is nearer.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "texel counts are exact in f32; alpha values are clamped into 0..=255"
)]
fn preserve_coverage(img: &mut Rgba8Image, target: f32) {
    let mut alphas: Vec<u8> = img.pixels().map(|p| p[3]).collect();
    alphas.sort_unstable_by(|a, b| b.cmp(a));
    let n = alphas.len();
    let keep = ((target * n as f32).round() as usize).min(n);
    if keep == 0 {
        return;
    }
    let boundary = alphas[keep - 1];
    if boundary == 0 {
        return;
    }
    // The group of texels whose alpha equals the boundary's: `above` pass without it,
    // `with` pass with it.
    let above = alphas.iter().take_while(|&&a| a > boundary).count();
    let with = alphas.iter().take_while(|&&a| a >= boundary).count();
    let (inside, outside) = if with - keep <= keep - above || above == 0 {
        (boundary, alphas.get(with).copied().unwrap_or(0))
    } else {
        (alphas[above - 1], boundary)
    };
    let threshold = COVERAGE_ALPHA * 255.0;
    let scale = threshold / f32::midpoint(f32::from(inside), f32::from(outside));
    for p in img.pixels_mut() {
        p[3] = (f32::from(p[3]) * scale).round().clamp(0.0, 255.0) as u8;
    }
}

/// Reads theme `theme`'s sprite provenance record under `assets_dir`.
///
/// # Errors
/// [`DoodadError::Io`] or [`DoodadError::Ron`].
pub fn read_sprite_provenance(
    theme: &DoodadTheme,
    assets_dir: &Path,
) -> Result<SpriteProvenance, DoodadError> {
    let path = assets_dir.join(theme.sprite_provenance_path());
    let text = std::fs::read_to_string(&path).map_err(|source| DoodadError::Io {
        path: path.clone(),
        source,
    })?;
    ron::from_str(&text).map_err(|e| DoodadError::Ron {
        path,
        message: e.to_string(),
    })
}

/// Every problem that keeps theme `theme_slug`'s sprite provenance under `assets_dir` from
/// vouching for the installed sprite layers, given the ledger's `records` (as
/// [`super::decal_bake::verify_decal_provenance`] for decals). Empty means verified.
#[must_use]
pub fn verify_sprite_provenance(
    theme_slug: &str,
    theme: &DoodadTheme,
    assets_dir: &Path,
    records: &[LedgerRecord],
) -> Vec<String> {
    let record = match read_sprite_provenance(theme, assets_dir) {
        Ok(record) => record,
        Err(err) => return vec![format!("sprite provenance unreadable: {err}")],
    };
    let mut problems = Vec::new();
    if record.format_version != SPRITE_PROVENANCE_FORMAT_VERSION || record.theme != theme_slug {
        problems.push(format!(
            "record is format {} of theme '{}'",
            record.format_version, record.theme
        ));
    }
    let expected: Vec<(&super::DoodadLook, Vec<PathBuf>)> = theme
        .sprite_layers()
        .iter()
        .map(|layer| (layer.look, vec![theme.sprite_path(&layer.look.slug)]))
        .collect();
    problems.extend(verify_records(
        &expected,
        &record.sprites,
        assets_dir,
        records,
    ));
    problems
}

/// SHA-256 of a baked sprite file (for tests and tools that compare a re-bake).
///
/// # Errors
/// [`DoodadError::Io`].
pub fn sprite_file_sha256(path: &Path) -> Result<String, DoodadError> {
    hash_file(path)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test fixtures are small and a failed invariant should fail the test"
)]
mod tests {
    use super::*;

    /// A 64² test fixture: an opaque disc of radius `r` texels on a clear background, with a
    /// soft one-texel rim.
    fn disc(r: f32) -> Rgba8Image {
        let mut img = Rgba8Image::new(64, 64);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let d = ((x as f32 + 0.5 - 32.0).powi(2) + (y as f32 + 0.5 - 32.0).powi(2)).sqrt();
            let a = (r + 0.5 - d).clamp(0.0, 1.0);
            *p = Rgba([200, 120, 40, (a * 255.0).round() as u8]);
        }
        img
    }

    #[test]
    fn bounds_frame_the_covered_texels() {
        let mut img = Rgba8Image::new(10, 20);
        img.put_pixel(2, 5, Rgba([0, 0, 0, 255]));
        img.put_pixel(6, 17, Rgba([0, 0, 0, 128]));
        img.put_pixel(9, 0, Rgba([0, 0, 0, 127]));
        let b = alpha_bounds(&img).expect("invariant: two covered texels");
        assert_eq!((b.u0, b.u1), (0.2, 0.7));
        assert_eq!((b.v0, b.v1), (0.25, 0.9));
        assert!(alpha_bounds(&Rgba8Image::new(4, 4)).is_none());
    }

    #[test]
    fn the_mip_chain_reaches_one_texel_and_keeps_coverage() {
        // A thin ring: plain averaging would drop its coverage fast.
        let mut img = disc(20.0);
        let hole = disc(18.0);
        for (p, h) in img.pixels_mut().zip(hole.pixels()) {
            p[3] = p[3].saturating_sub(h[3]);
        }
        let chain = sprite_mip_chain(&img);
        assert_eq!(chain.len(), 7);
        assert_eq!(chain[6].dimensions(), (1, 1));
        let c0 = super::super::decal_bake::coverage(&chain[0]);
        // Levels 1 and 2; below them the fixture's symmetric ring passes or fails in groups
        // of 4 or 8 texels, too coarse for the tolerance.
        for level in &chain[1..3] {
            let c = super::super::decal_bake::coverage(level);
            assert!((c - c0).abs() < 0.06, "coverage {c} vs level 0's {c0}");
        }
        let plain = downsample_premultiplied(&downsample_premultiplied(&downsample_premultiplied(
            &chain[0],
        )));
        assert!(
            super::super::decal_bake::coverage(&plain) < c0 - 0.05,
            "the fixture must thin without the correction"
        );
    }

    #[test]
    fn averaging_is_premultiplied_so_clear_texels_never_tint_an_edge() {
        let mut img = Rgba8Image::new(2, 2);
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        let down = downsample_premultiplied(&img);
        let p = down.get_pixel(0, 0);
        assert_eq!((p[0], p[1], p[2]), (255, 0, 0));
        assert_eq!(p[3], 64);
    }
}
