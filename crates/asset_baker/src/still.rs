//! The still checks P-S1 to P-S5 of a generated picture with real transparency (plan
//! `docs/plans/2026-12-16-neutral-images-with-alpha.md`, D-5).
//!
//! # Responsibility
//! - [`StillSpec`] is the `stills` block of `media_style.ron`: the check limits
//!   ([`StillLimits`]) and the sprite bake's parameters ([`SpriteBakeSpec`]).
//! - [`measure_still`] measures one 8-bit RGBA picture: the share of clear and opaque pixels,
//!   the most opaque pixel in the border margin, the share of the largest 8-connected opaque
//!   component, the soft pixels inside the subject's bounding box and the share of edge pixels
//!   whose colour exceeds their alpha.
//! - [`check_still`] applies the five checks to those measures and refuses with a typed
//!   [`StillError`] that carries the measured value:
//!   - **P-S1 real alpha**: colour type RGBA8, at least `min_clear_ppm` clear pixels and
//!     `min_opaque_ppm` opaque ones;
//!   - **P-S2 clear margin**: every pixel within `margin_permille` of the short side of the
//!     border is clear;
//!   - **P-S3 one subject**: the largest component of `α ≥ 128` holds at least
//!     `min_main_component_ppm` of all `α ≥ 128` pixels;
//!   - **P-S4 no backdrop residue**: soft pixels are at most `max_soft_in_box_ppm` of the
//!     subject's bounding box;
//!   - **P-S5 straight alpha**: in the edge band `16 ≤ α < 240`, at least
//!     `min_straight_edge_ppm` of the pixels have a colour channel above their alpha.
//!
//! # How it fits
//! `import-handin --still` (a picture made by Flow in the media repository), `generate-still`
//! (a picture made through the image API) and `bake-sprite` all call [`check_still`]; the
//! sprite bake ([`crate::sprite_bake`]) records the measures in its provenance.
//!
//! # Invariants
//! - The checks never change a pixel: a still without real transparency is refused, never
//!   keyed (charter §1.2, stop rule S-N2).
//! - "Clear" is `α ≤ clear_alpha_max` (0 unless an amendment raises it with evidence), and
//!   "opaque" is `α = 255`; every limit is data, none is a constant here.
//! - Shares are parts per million of a pixel count, computed in integers, so the same picture
//!   gives the same measures on every host.

use image::{DynamicImage, RgbaImage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Parts per million of a whole.
pub const PPM: u64 = 1_000_000;

/// The alpha from which a pixel counts towards P-S3's components.
pub const COMPONENT_ALPHA: u8 = 128;

/// The lowest alpha of P-S5's edge band.
pub const EDGE_BAND_LOW: u8 = 16;

/// The alpha P-S5's edge band stops below.
pub const EDGE_BAND_HIGH: u8 = 240;

/// The limits of P-S1 to P-S5 (`media_style.ron`, `stills.limits`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillLimits {
    /// The highest alpha that counts as clear (0 by default).
    pub clear_alpha_max: u8,
    /// P-S1: least share of clear pixels, parts per million of the picture.
    pub min_clear_ppm: u32,
    /// P-S1: least share of opaque (`α = 255`) pixels, parts per million of the picture.
    pub min_opaque_ppm: u32,
    /// P-S2: width of the border margin that must be clear, per mille of the short side.
    pub margin_permille: u32,
    /// P-S3: least share of the `α ≥ 128` pixels in the largest 8-connected component, ppm.
    pub min_main_component_ppm: u32,
    /// P-S4: largest share of soft pixels (`clear < α < 255`) in the subject's bounding box, ppm.
    pub max_soft_in_box_ppm: u32,
    /// P-S5: least share of edge-band pixels with a colour channel above their alpha, ppm.
    pub min_straight_edge_ppm: u32,
}

/// The parameters of the sprite bake (`media_style.ron`, `stills.bake`; plan D-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteBakeSpec {
    /// Margin around the trimmed subject in the square canvas, per mille of its longer side.
    pub margin_permille: u32,
    /// Side of the baked sprite in pixels.
    pub size_px: u32,
}

/// The `stills` block of `media_style.ron`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillSpec {
    /// The check limits.
    pub limits: StillLimits,
    /// The bake parameters.
    pub bake: SpriteBakeSpec,
}

impl StillSpec {
    /// Checks that the limits are shares and the bake parameters usable.
    ///
    /// # Errors
    /// A description of the first value out of range.
    pub(crate) fn validate(&self) -> Result<(), String> {
        let limits = &self.limits;
        let shares = [
            ("min_clear_ppm", limits.min_clear_ppm),
            ("min_opaque_ppm", limits.min_opaque_ppm),
            ("min_main_component_ppm", limits.min_main_component_ppm),
            ("max_soft_in_box_ppm", limits.max_soft_in_box_ppm),
            ("min_straight_edge_ppm", limits.min_straight_edge_ppm),
        ];
        if let Some((name, value)) = shares.iter().find(|(_, value)| u64::from(*value) > PPM) {
            return Err(format!("stills.limits.{name} is {value}, above {PPM} ppm"));
        }
        if limits.clear_alpha_max >= COMPONENT_ALPHA {
            return Err(format!(
                "stills.limits.clear_alpha_max is {}, not below {COMPONENT_ALPHA}",
                limits.clear_alpha_max
            ));
        }
        if limits.margin_permille >= 500 || self.bake.margin_permille >= 500 {
            return Err("a margin_permille of stills is 500 or more".to_string());
        }
        if !(16..=4096).contains(&self.bake.size_px) {
            return Err(format!(
                "stills.bake.size_px is {}, outside 16..=4096",
                self.bake.size_px
            ));
        }
        Ok(())
    }
}

/// A pixel rectangle: left, top, width, height.
pub type PixelBox = (u32, u32, u32, u32);

/// What [`measure_still`] measured on one picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillMeasures {
    /// Clear pixels, ppm of the picture.
    pub clear_ppm: u32,
    /// Opaque pixels, ppm of the picture.
    pub opaque_ppm: u32,
    /// The highest alpha in the border margin.
    pub margin_max_alpha: u8,
    /// Share of the `α ≥ 128` pixels in the largest component, ppm (0 when there are none).
    pub main_component_ppm: u32,
    /// Soft pixels, ppm of the subject's bounding box (0 when there is no subject).
    pub soft_in_box_ppm: u32,
    /// Edge-band pixels with a colour channel above their alpha, ppm of the band; a picture
    /// without an edge band measures 1,000,000 (nothing in it can be premultiplied).
    pub straight_edge_ppm: u32,
}

/// A refused or unreadable still. Every refusal carries what was measured.
#[derive(Debug, thiserror::Error)]
pub enum StillError {
    /// The file could not be read.
    #[error("still '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not a picture the image library decodes.
    #[error("still '{path}' does not decode: {source}")]
    Decode {
        /// The file.
        path: PathBuf,
        /// The decoder's error.
        #[source]
        source: image::ImageError,
    },
    /// P-S1: the picture is not 8-bit RGBA, so it has no real alpha channel.
    #[error("P-S1: the still is {colour}, not 8-bit RGBA: it has no real alpha channel")]
    NotRgba8 {
        /// The colour type found.
        colour: String,
    },
    /// The picture has no pixel.
    #[error("the still has no pixel")]
    Empty,
    /// P-S1: too few clear pixels.
    #[error("P-S1: {measured_ppm} ppm of the pixels are clear, below the {min_ppm} ppm limit")]
    TooFewClear {
        /// Measured share.
        measured_ppm: u32,
        /// The limit.
        min_ppm: u32,
    },
    /// P-S1: too few opaque pixels.
    #[error("P-S1: {measured_ppm} ppm of the pixels are opaque, below the {min_ppm} ppm limit")]
    TooFewOpaque {
        /// Measured share.
        measured_ppm: u32,
        /// The limit.
        min_ppm: u32,
    },
    /// P-S2: the border margin is not clear.
    #[error(
        "P-S2: a pixel of alpha {max_alpha} lies within the {margin_px} px border margin \
         (clear is alpha <= {clear_alpha_max})"
    )]
    MarginNotClear {
        /// The highest alpha found in the margin.
        max_alpha: u8,
        /// The margin's width in pixels.
        margin_px: u32,
        /// The highest alpha that counts as clear.
        clear_alpha_max: u8,
    },
    /// P-S3: matter outside the main subject.
    #[error(
        "P-S3: the largest opaque component holds {measured_ppm} ppm of the opaque pixels, \
         below the {min_ppm} ppm limit"
    )]
    StrayMatter {
        /// Measured share.
        measured_ppm: u32,
        /// The limit.
        min_ppm: u32,
    },
    /// P-S4: too many soft pixels in the subject's box.
    #[error(
        "P-S4: soft pixels are {measured_ppm} ppm of the subject's bounding box, above the \
         {max_ppm} ppm limit"
    )]
    SoftResidue {
        /// Measured share.
        measured_ppm: u32,
        /// The limit.
        max_ppm: u32,
    },
    /// P-S5: the colour looks premultiplied by alpha.
    #[error(
        "P-S5: {measured_ppm} ppm of the edge pixels have a colour above their alpha, below \
         the {min_ppm} ppm limit: the still looks premultiplied"
    )]
    Premultiplied {
        /// Measured share.
        measured_ppm: u32,
        /// The limit.
        min_ppm: u32,
    },
}

/// `part / whole` in parts per million, rounded down; 0 for an empty whole.
#[must_use]
pub fn ppm(part: u64, whole: u64) -> u32 {
    if whole == 0 {
        return 0;
    }
    u32::try_from(part.saturating_mul(PPM) / whole).unwrap_or(u32::MAX)
}

/// Reads and decodes the still at `path`, refusing anything but 8-bit RGBA (P-S1's colour
/// type).
///
/// # Errors
/// [`StillError::Io`], [`StillError::Decode`] and [`StillError::NotRgba8`].
pub fn read_still(path: &Path) -> Result<(Vec<u8>, RgbaImage), StillError> {
    let bytes = std::fs::read(path).map_err(|source| StillError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let picture = image::load_from_memory(&bytes).map_err(|source| StillError::Decode {
        path: path.to_path_buf(),
        source,
    })?;
    Ok((bytes, rgba8(picture)?))
}

/// The picture as RGBA8, if it is one.
///
/// # Errors
/// [`StillError::NotRgba8`] for any other colour type.
pub fn rgba8(picture: DynamicImage) -> Result<RgbaImage, StillError> {
    match picture {
        DynamicImage::ImageRgba8(rgba) => Ok(rgba),
        other => Err(StillError::NotRgba8 {
            colour: format!("{:?}", other.color()),
        }),
    }
}

/// The width of P-S2's border margin in pixels: `margin_permille` of the short side, rounded
/// up, at least one pixel.
#[must_use]
pub fn margin_px(size: (u32, u32), margin_permille: u32) -> u32 {
    let short = u64::from(size.0.min(size.1));
    let margin = (short * u64::from(margin_permille)).div_ceil(1000);
    u32::try_from(margin.max(1)).unwrap_or(u32::MAX)
}

/// The bounding box of the pixels whose alpha is above `clear_alpha_max`, or `None` when there
/// are none.
#[must_use]
pub fn subject_box(picture: &RgbaImage, clear_alpha_max: u8) -> Option<PixelBox> {
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for (x, y, pixel) in picture.enumerate_pixels() {
        if pixel[3] <= clear_alpha_max {
            continue;
        }
        bounds = Some(match bounds {
            None => (x, y, x, y),
            Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
        });
    }
    bounds.map(|(x0, y0, x1, y1)| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// The size of the largest 8-connected component of `mask` and the mask's total, in pixels.
fn largest_component(mask: &[bool], width: usize) -> (u64, u64) {
    let total = mask.iter().filter(|&&set| set).count() as u64;
    let height = mask.len().checked_div(width).unwrap_or(0);
    let mut seen = vec![false; mask.len()];
    let mut stack = Vec::new();
    let mut largest = 0_u64;
    for start in 0..mask.len() {
        if !mask[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut size = 0_u64;
        while let Some(index) = stack.pop() {
            size += 1;
            let (x, y) = (index % width, index / width);
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let next = ny * width + nx;
                    if mask[next] && !seen[next] {
                        seen[next] = true;
                        stack.push(next);
                    }
                }
            }
        }
        largest = largest.max(size);
    }
    (largest, total)
}

/// Measures `picture` against the definitions of P-S1 to P-S5 (module docs).
#[must_use]
pub fn measure_still(picture: &RgbaImage, limits: &StillLimits) -> StillMeasures {
    let (width, height) = picture.dimensions();
    let total = u64::from(width) * u64::from(height);
    let clear_max = limits.clear_alpha_max;
    let margin = margin_px((width, height), limits.margin_permille);
    let (mut clear, mut opaque, mut margin_max_alpha) = (0_u64, 0_u64, 0_u8);
    let (mut band, mut straight) = (0_u64, 0_u64);
    let mut mask = Vec::with_capacity(usize::try_from(total).unwrap_or(0));
    for (x, y, pixel) in picture.enumerate_pixels() {
        let [r, g, b, a] = pixel.0;
        clear += u64::from(a <= clear_max);
        opaque += u64::from(a == u8::MAX);
        let in_margin = x < margin || y < margin || x + margin >= width || y + margin >= height;
        if in_margin {
            margin_max_alpha = margin_max_alpha.max(a);
        }
        if (EDGE_BAND_LOW..EDGE_BAND_HIGH).contains(&a) {
            band += 1;
            straight += u64::from(r.max(g).max(b) > a);
        }
        mask.push(a >= COMPONENT_ALPHA);
    }
    let (largest, solid) = largest_component(&mask, width as usize);
    let soft_in_box_ppm = subject_box(picture, clear_max).map_or(0, |(x0, y0, w, h)| {
        let soft = (y0..y0 + h)
            .flat_map(|y| (x0..x0 + w).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let a = picture.get_pixel(x, y)[3];
                a > clear_max && a < u8::MAX
            })
            .count() as u64;
        ppm(soft, u64::from(w) * u64::from(h))
    });
    StillMeasures {
        clear_ppm: ppm(clear, total),
        opaque_ppm: ppm(opaque, total),
        margin_max_alpha,
        main_component_ppm: ppm(largest, solid),
        soft_in_box_ppm,
        straight_edge_ppm: if band == 0 {
            u32::try_from(PPM).unwrap_or(u32::MAX)
        } else {
            ppm(straight, band)
        },
    }
}

/// Applies P-S1 to P-S5 to `picture` and returns its measures.
///
/// # Errors
/// [`StillError::Empty`] for a picture without pixels, and the refusal of the first check that
/// fails, in the order P-S1, P-S2, P-S3, P-S4, P-S5.
pub fn check_still(picture: &RgbaImage, limits: &StillLimits) -> Result<StillMeasures, StillError> {
    if picture.width() == 0 || picture.height() == 0 {
        return Err(StillError::Empty);
    }
    let measures = measure_still(picture, limits);
    if measures.clear_ppm < limits.min_clear_ppm {
        return Err(StillError::TooFewClear {
            measured_ppm: measures.clear_ppm,
            min_ppm: limits.min_clear_ppm,
        });
    }
    if measures.opaque_ppm < limits.min_opaque_ppm {
        return Err(StillError::TooFewOpaque {
            measured_ppm: measures.opaque_ppm,
            min_ppm: limits.min_opaque_ppm,
        });
    }
    if measures.margin_max_alpha > limits.clear_alpha_max {
        return Err(StillError::MarginNotClear {
            max_alpha: measures.margin_max_alpha,
            margin_px: margin_px(picture.dimensions(), limits.margin_permille),
            clear_alpha_max: limits.clear_alpha_max,
        });
    }
    if measures.main_component_ppm < limits.min_main_component_ppm {
        return Err(StillError::StrayMatter {
            measured_ppm: measures.main_component_ppm,
            min_ppm: limits.min_main_component_ppm,
        });
    }
    if measures.soft_in_box_ppm > limits.max_soft_in_box_ppm {
        return Err(StillError::SoftResidue {
            measured_ppm: measures.soft_in_box_ppm,
            max_ppm: limits.max_soft_in_box_ppm,
        });
    }
    if measures.straight_edge_ppm < limits.min_straight_edge_ppm {
        return Err(StillError::Premultiplied {
            measured_ppm: measures.straight_edge_ppm,
            min_ppm: limits.min_straight_edge_ppm,
        });
    }
    Ok(measures)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use image::Rgba;

    fn limits() -> StillLimits {
        StillLimits {
            clear_alpha_max: 0,
            min_clear_ppm: 300_000,
            min_opaque_ppm: 50_000,
            margin_permille: 10,
            min_main_component_ppm: 980_000,
            max_soft_in_box_ppm: 40_000,
            min_straight_edge_ppm: 10_000,
        }
    }

    /// A 200×100 picture: an opaque orange disc of radius 30 with a half-pixel soft rim.
    fn disc() -> RgbaImage {
        RgbaImage::from_fn(200, 100, |x, y| {
            let (dx, dy) = (f64::from(x) - 100.0, f64::from(y) - 50.0);
            let distance = (dx * dx + dy * dy).sqrt();
            if distance <= 30.0 {
                Rgba([230, 140, 40, 255])
            } else if distance <= 30.5 {
                Rgba([230, 140, 40, 120])
            } else {
                Rgba([0, 0, 0, 0])
            }
        })
    }

    #[test]
    fn a_clean_subject_passes_every_check() {
        let measures = check_still(&disc(), &limits()).expect("the disc passes");
        assert_eq!(measures.margin_max_alpha, 0);
        assert_eq!(measures.main_component_ppm, 1_000_000);
        assert!(measures.straight_edge_ppm > 900_000);
    }

    #[test]
    fn rgb_is_refused_as_having_no_alpha() {
        let rgb = DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(disc()).to_rgb8());
        assert!(matches!(rgba8(rgb), Err(StillError::NotRgba8 { .. })));
    }

    #[test]
    fn a_flattened_picture_has_too_few_clear_pixels() {
        let mut flat = disc();
        flat.pixels_mut().for_each(|p| p[3] = 255);
        assert!(matches!(
            check_still(&flat, &limits()),
            Err(StillError::TooFewClear {
                measured_ppm: 0,
                ..
            })
        ));
    }

    #[test]
    fn a_subject_in_the_margin_is_refused() {
        let mut cut = disc();
        cut.put_pixel(0, 50, Rgba([10, 10, 10, 200]));
        assert!(matches!(
            check_still(&cut, &limits()),
            Err(StillError::MarginNotClear {
                max_alpha: 200,
                margin_px: 1,
                ..
            })
        ));
    }

    #[test]
    fn a_second_blob_is_stray_matter() {
        let mut two = disc();
        for y in 10..30 {
            for x in 10..30 {
                two.put_pixel(x, y, Rgba([200, 200, 200, 255]));
            }
        }
        assert!(matches!(
            check_still(&two, &limits()),
            Err(StillError::StrayMatter { .. })
        ));
    }

    #[test]
    fn a_soft_veil_is_backdrop_residue() {
        let mut veiled = disc();
        for y in 15..85 {
            for x in 65..135 {
                if veiled.get_pixel(x, y)[3] == 0 {
                    veiled.put_pixel(x, y, Rgba([90, 90, 90, 40]));
                }
            }
        }
        assert!(matches!(
            check_still(&veiled, &limits()),
            Err(StillError::SoftResidue { .. })
        ));
    }

    #[test]
    fn a_premultiplied_edge_is_refused() {
        let mut premultiplied = disc();
        for pixel in premultiplied.pixels_mut() {
            let a = u32::from(pixel[3]);
            for c in 0..3 {
                pixel[c] = u8::try_from(u32::from(pixel[c]) * a / 255).unwrap_or(0);
            }
        }
        assert!(matches!(
            check_still(&premultiplied, &limits()),
            Err(StillError::Premultiplied {
                measured_ppm: 0,
                ..
            })
        ));
    }

    #[test]
    fn the_margin_rounds_up_and_is_at_least_one_pixel() {
        assert_eq!(margin_px((2720, 1530), 10), 16);
        assert_eq!(margin_px((50, 20), 10), 1);
    }

    #[test]
    fn components_are_eight_connected() {
        // Two diagonal neighbours form one component.
        let mask = [true, false, false, true];
        assert_eq!(largest_component(&mask, 2), (2, 2));
    }

    #[test]
    fn the_spec_refuses_a_share_above_one_million() {
        let mut spec = StillSpec {
            limits: limits(),
            bake: SpriteBakeSpec {
                margin_permille: 20,
                size_px: 512,
            },
        };
        assert!(spec.validate().is_ok());
        spec.limits.min_clear_ppm = 1_000_001;
        assert!(spec.validate().is_err());
    }
}
