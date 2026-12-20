//! Decoding BC7 levels and measuring them against the PNG master: the visual bars of plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-7. Amendment 1 replaced D-7 as the
//! acceptance bar by D-7′ ([`super::perceptual`]); D-7's three numbers are still computed and
//! reported for continuity.
//!
//! # Responsibility
//! - [`decode_level`] turns one layer's BC7 blocks back into RGBA8 texels.
//! - [`ErrorSums`] accumulates, frame by frame at mip 0 ([`FrameTerms`]), the three measures of D-7: colour
//!   PSNR of premultiplied sRGB bytes and alpha PSNR, both over the texels the master shows
//!   (alpha > 0), and the largest alpha error over the whole frame.
//! - [`VisualBars`] holds the registered bars ([`D7_BARS`]) and judges a [`VisualReport`].
//!
//! # How it fits
//! `gpu_texture::check_atlas` decodes every layer of a shipped KTX2 and compares it with the
//! frame of its PNG; `encode-gpu --check`, `media_tests.rs` and the WP1 evidence use it.
//!
//! # Invariants
//! - The bar is judged per atlas over all its frames (the sums of every frame); the worst
//!   single frame is reported beside it.
//! - A perfect match reports infinite PSNR, which passes every bar.

use image::RgbaImage;

use super::ktx2_file::{Ktx2Error, BC7_BLOCK_BYTES, BC7_BLOCK_SIDE};

/// The visual bars an encoded atlas must meet (D-7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisualBars {
    /// Least colour PSNR in dB, premultiplied sRGB bytes, over texels with master alpha > 0.
    pub min_colour_psnr_db: f64,
    /// Least alpha PSNR in dB over texels with master alpha > 0.
    pub min_alpha_psnr_db: f64,
    /// Largest alpha error (of 255) over the whole frame.
    pub max_alpha_error: u8,
}

/// The bars registered in plan D-7 before any atlas was encoded; not tuned afterwards (S-1).
pub const D7_BARS: VisualBars = VisualBars {
    min_colour_psnr_db: 40.0,
    min_alpha_psnr_db: 44.0,
    max_alpha_error: 24,
};

/// Measured error of an encoded atlas against its master (see [`ErrorSums`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisualReport {
    /// Colour PSNR over every frame, dB.
    pub colour_psnr_db: f64,
    /// Alpha PSNR over every frame, dB.
    pub alpha_psnr_db: f64,
    /// Largest alpha error in any frame.
    pub max_alpha_error: u8,
    /// The lowest colour PSNR of a single frame, dB, and that frame's index.
    pub worst_frame_colour: (f64, usize),
}

impl VisualBars {
    /// The bars `report` misses, as sentences; empty when it meets all three.
    #[must_use]
    pub fn misses(&self, report: &VisualReport) -> Vec<String> {
        let mut out = Vec::new();
        if report.colour_psnr_db < self.min_colour_psnr_db {
            out.push(format!(
                "colour PSNR {:.2} dB < {} dB",
                report.colour_psnr_db, self.min_colour_psnr_db
            ));
        }
        if report.alpha_psnr_db < self.min_alpha_psnr_db {
            out.push(format!(
                "alpha PSNR {:.2} dB < {} dB",
                report.alpha_psnr_db, self.min_alpha_psnr_db
            ));
        }
        if report.max_alpha_error > self.max_alpha_error {
            out.push(format!(
                "max alpha error {} > {}",
                report.max_alpha_error, self.max_alpha_error
            ));
        }
        out
    }
}

/// Decodes one layer's BC7 blocks (row-major) of a `width` × `height` level into RGBA8.
///
/// # Errors
/// [`Ktx2Error::Format`] when `blocks` is not exactly the level's block count.
pub fn decode_level(blocks: &[u8], width: u32, height: u32) -> Result<RgbaImage, Ktx2Error> {
    let side = BC7_BLOCK_SIDE as usize;
    let (bx, by) = (
        width.div_ceil(BC7_BLOCK_SIDE) as usize,
        height.div_ceil(BC7_BLOCK_SIDE) as usize,
    );
    if blocks.len() != bx * by * BC7_BLOCK_BYTES {
        return Err(Ktx2Error::Format(format!(
            "{} bytes of blocks for a {width}x{height} level, expected {}",
            blocks.len(),
            bx * by * BC7_BLOCK_BYTES
        )));
    }
    let pitch = bx * side * 4;
    let mut padded = vec![0_u8; pitch * by * side];
    let (whole, _) = blocks.as_chunks::<BC7_BLOCK_BYTES>();
    for (i, block) in whole.iter().enumerate() {
        let (col, row) = (i % bx, i / bx);
        let at = row * side * pitch + col * side * 4;
        bcdec_rs::bc7(block, &mut padded[at..], pitch);
    }
    Ok(RgbaImage::from_fn(width, height, |x, y| {
        let at = y as usize * pitch + x as usize * 4;
        image::Rgba([padded[at], padded[at + 1], padded[at + 2], padded[at + 3]])
    }))
}

/// Squared-error sums of D-7's measures over frames added one by one.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ErrorSums {
    colour_squared: f64,
    alpha_squared: f64,
    /// Counted in `f64`, exact up to 2^53 texels, far above any atlas.
    visible_texels: f64,
    max_alpha_error: u8,
    worst_frame_colour: Option<(f64, usize)>,
    frames: usize,
}

/// PSNR in dB of a mean squared error on a 0–255 scale; infinite for no error.
fn psnr(mean_squared: f64) -> f64 {
    if mean_squared <= 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0 * 255.0 / mean_squared).log10()
    }
}

/// One frame's contribution to [`ErrorSums`], computed apart so that frames can be measured on
/// several threads and added in frame order.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameTerms {
    colour_squared: f64,
    alpha_squared: f64,
    visible_texels: f64,
    max_alpha_error: u8,
}

impl FrameTerms {
    /// The terms of `decoded` against its `master` (same size).
    #[must_use]
    pub fn of(master: &RgbaImage, decoded: &RgbaImage) -> Self {
        let mut terms = Self::default();
        for (m, d) in master.pixels().zip(decoded.pixels()) {
            let alpha_error = m[3].abs_diff(d[3]);
            terms.max_alpha_error = terms.max_alpha_error.max(alpha_error);
            if m[3] == 0 {
                continue;
            }
            terms.visible_texels += 1.0;
            terms.alpha_squared += f64::from(alpha_error).powi(2);
            let (ma, da) = (f64::from(m[3]) / 255.0, f64::from(d[3]) / 255.0);
            for channel in 0..3 {
                let error = f64::from(m[channel]) * ma - f64::from(d[channel]) * da;
                terms.colour_squared += error * error;
            }
        }
        terms
    }
}

impl ErrorSums {
    /// Adds one frame: `decoded` against its `master` (same size).
    pub fn add_frame(&mut self, master: &RgbaImage, decoded: &RgbaImage) {
        self.add_terms(FrameTerms::of(master, decoded));
    }

    /// Adds the next frame's terms (frames are numbered in the order they are added).
    pub fn add_terms(&mut self, terms: FrameTerms) {
        self.max_alpha_error = self.max_alpha_error.max(terms.max_alpha_error);
        let frame_psnr = psnr(terms.colour_squared / (terms.visible_texels.max(1.0) * 3.0));
        if self
            .worst_frame_colour
            .is_none_or(|(worst, _)| frame_psnr < worst)
        {
            self.worst_frame_colour = Some((frame_psnr, self.frames));
        }
        self.colour_squared += terms.colour_squared;
        self.alpha_squared += terms.alpha_squared;
        self.visible_texels += terms.visible_texels;
        self.frames += 1;
    }

    /// The report of every frame added.
    #[must_use]
    pub fn report(&self) -> VisualReport {
        let texels = self.visible_texels.max(1.0);
        VisualReport {
            colour_psnr_db: psnr(self.colour_squared / (texels * 3.0)),
            alpha_psnr_db: psnr(self.alpha_squared / texels),
            max_alpha_error: self.max_alpha_error,
            worst_frame_colour: self.worst_frame_colour.unwrap_or((f64::INFINITY, 0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn identical_frames_pass_with_infinite_psnr() {
        let byte = |v: u32| u8::try_from(v * 30).unwrap_or(u8::MAX);
        let frame = RgbaImage::from_fn(8, 8, |x, y| Rgba([byte(x), byte(y), 7, 200]));
        let mut sums = ErrorSums::default();
        sums.add_frame(&frame, &frame);
        let report = sums.report();
        assert!(report.colour_psnr_db.is_infinite());
        assert_eq!(D7_BARS.misses(&report), Vec::<String>::new());
    }

    #[test]
    fn errors_under_transparent_texels_do_not_count_toward_colour() {
        let master = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0]));
        let decoded = RgbaImage::from_pixel(4, 4, Rgba([255, 255, 255, 0]));
        let mut sums = ErrorSums::default();
        sums.add_frame(&master, &decoded);
        assert!(sums.report().colour_psnr_db.is_infinite());
        // An alpha error anywhere counts toward the maximum.
        let leak = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 30]));
        sums.add_frame(&master, &leak);
        let report = sums.report();
        assert_eq!(report.max_alpha_error, 30);
        assert_eq!(D7_BARS.misses(&report).len(), 1);
    }

    #[test]
    fn psnr_of_a_uniform_error_matches_the_formula() {
        let master = RgbaImage::from_pixel(4, 4, Rgba([100, 100, 100, 255]));
        let decoded = RgbaImage::from_pixel(4, 4, Rgba([110, 100, 100, 250]));
        let mut sums = ErrorSums::default();
        sums.add_frame(&master, &decoded);
        let report = sums.report();
        // Alpha: error 5 everywhere: 10 log10(255² / 25) = 34.15 dB.
        assert!((report.alpha_psnr_db - 34.15).abs() < 0.01, "{report:?}");
        assert!(report.colour_psnr_db < 40.0);
        assert_eq!(report.max_alpha_error, 5);
        // Colour and alpha PSNR miss; the largest alpha error is within its bar.
        assert_eq!(D7_BARS.misses(&report).len(), 2);
    }

    #[test]
    fn a_solid_block_decodes_to_its_colour() -> Result<(), Box<dyn std::error::Error>> {
        let frame = RgbaImage::from_pixel(8, 4, Rgba([200, 100, 50, 255]));
        let blocks = crate::gpu_texture::encode_bc7(&frame)?;
        let decoded = decode_level(&blocks, 8, 4)?;
        assert_eq!(decoded, frame);
        assert!(decode_level(&blocks[..16], 8, 4).is_err());
        Ok(())
    }
}
