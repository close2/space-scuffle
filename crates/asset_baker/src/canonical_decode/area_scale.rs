//! The integer area scaler of the canonical decode (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-1).
//!
//! # Responsibility
//! [`AreaScaler`] resizes packed 8-bit RGB with a separable area (box) filter: every output
//! pixel is the mean of the source area it covers, each source pixel weighted by the exact
//! fraction of it that lies inside, in integers. It replaces FFmpeg's `scale` filter (swscale,
//! bicubic), whose output changed between FFmpeg versions (review finding F-10).
//!
//! # How it fits
//! `canonical_decode` converts the crop region of a decoded frame to RGB (`yuv`) and calls
//! [`AreaScaler::scale`] to bring it to the frame size of [`crate::framing::DecodeGeometry`].
//!
//! # Invariants
//! - **Exact rationals.** Along one axis a source of `S` pixels maps to `D` output pixels; in
//!   units of `1/D` of a source pixel, output pixel `i` covers `[i·S, (i + 1)·S)` and source
//!   pixel `k` covers `[k·D, (k + 1)·D)`. The integer overlaps are the weights, and they sum to
//!   `S` for every output pixel.
//! - **One rounding.** The horizontal pass keeps unnormalised sums; the vertical pass divides
//!   by `S_x·S_y` once, rounding to nearest. The result depends on nothing but the input bytes.
//! - **Both directions.** The same rule enlarges (each output pixel then covers part of one or
//!   two source pixels), which the scale lock's supersampled decode can need for a small clip.

use super::ConvertError;

/// The taps of one output pixel along one axis: its first source pixel and the integer weight
/// of each source pixel from there on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AxisTaps {
    /// The first source pixel the output pixel covers.
    pub(crate) first: usize,
    /// The integer weight of each source pixel from `first` on; they sum to the source size.
    pub(crate) weights: Vec<u32>,
}

/// The area filter from `source` to `output` pixels along one axis (also the sprite bake's,
/// [`crate::sprite_bake`]).
pub(crate) fn axis_taps(source: u32, output: u32) -> Vec<AxisTaps> {
    let (s, d) = (u64::from(source), u64::from(output));
    (0..d)
        .map(|i| {
            let (start, end) = (i * s, (i + 1) * s);
            let first = start / d;
            let last = (end - 1) / d;
            let weights = (first..=last)
                .map(|k| {
                    let overlap = end.min((k + 1) * d) - start.max(k * d);
                    u32::try_from(overlap).unwrap_or(u32::MAX)
                })
                .collect();
            AxisTaps {
                first: usize::try_from(first).unwrap_or(usize::MAX),
                weights,
            }
        })
        .collect()
}

/// A separable area filter from `source` to `output` size, with its working buffer, built once
/// per clip.
#[derive(Debug, Clone)]
pub struct AreaScaler {
    source: (u32, u32),
    output: (u32, u32),
    columns: Vec<AxisTaps>,
    rows: Vec<AxisTaps>,
    /// Horizontal pass: one row of `output.0` unnormalised sums per source row, per channel.
    horizontal: Vec<u32>,
}

impl AreaScaler {
    /// The scaler from `source` (width, height) to `output` (width, height), both non-zero.
    ///
    /// # Errors
    /// [`ConvertError::ScaleSize`] for a zero size, or a source so wide that a row sum could
    /// overflow (more than 16,843,009 pixels, far beyond any clip).
    pub fn new(source: (u32, u32), output: (u32, u32)) -> Result<Self, ConvertError> {
        let empty = source.0 == 0 || source.1 == 0 || output.0 == 0 || output.1 == 0;
        if empty || u64::from(source.0) * 255 > u64::from(u32::MAX) {
            return Err(ConvertError::ScaleSize {
                from: source,
                to: output,
            });
        }
        // PERFORMANCE RATIONALE:
        // Why: scaling 1280×720 frames in Rust replaces SIMD swscale; a bake decodes about
        // 10,000 frames.
        // What: integer separable area filter with per-row u32 accumulators allocated once per
        // clip.
        // Trade-off: slower than swscale (bake time only, measured in WP-M1), but bit-identical
        // on every host.
        Ok(Self {
            source,
            output,
            columns: axis_taps(source.0, output.0),
            rows: axis_taps(source.1, output.1),
            horizontal: vec![0; 3 * output.0 as usize * source.1 as usize],
        })
    }

    /// Scales packed RGB `pixels` of the source size into a new RGBA image of the output size,
    /// opaque.
    ///
    /// # Errors
    /// [`ConvertError::InputLength`] if `pixels` is not `3·width·height` bytes of the source
    /// size.
    pub fn scale(&mut self, pixels: &[u8]) -> Result<image::RgbaImage, ConvertError> {
        let (source_width, source_height) = (self.source.0 as usize, self.source.1 as usize);
        if pixels.len() != 3 * source_width * source_height {
            return Err(ConvertError::InputLength {
                bytes: pixels.len(),
                width: self.source.0,
                height: self.source.1,
            });
        }
        let output_width = self.output.0 as usize;
        for (row, sums) in pixels
            .chunks_exact(3 * source_width)
            .zip(self.horizontal.chunks_exact_mut(3 * output_width))
        {
            for (taps, sum) in self.columns.iter().zip(sums.as_chunks_mut::<3>().0) {
                let mut acc = [0_u32; 3];
                for (offset, weight) in taps.weights.iter().enumerate() {
                    let at = 3 * (taps.first + offset);
                    for (channel, value) in acc.iter_mut().enumerate() {
                        *value += weight * u32::from(row[at + channel]);
                    }
                }
                sum.copy_from_slice(&acc);
            }
        }
        let denominator = u64::from(self.source.0) * u64::from(self.source.1);
        let mut out = image::RgbaImage::new(self.output.0, self.output.1);
        for (y, taps) in self.rows.iter().enumerate() {
            for x in 0..output_width {
                let mut acc = [0_u64; 3];
                for (offset, weight) in taps.weights.iter().enumerate() {
                    let at = 3 * ((taps.first + offset) * output_width + x);
                    for (channel, value) in acc.iter_mut().enumerate() {
                        *value += u64::from(*weight) * u64::from(self.horizontal[at + channel]);
                    }
                }
                let finish = |sum: u64| -> u8 {
                    u8::try_from((sum + denominator / 2) / denominator).unwrap_or(u8::MAX)
                };
                let pixel = image::Rgba([finish(acc[0]), finish(acc[1]), finish(acc[2]), 255]);
                out.put_pixel(
                    u32::try_from(x).unwrap_or(u32::MAX),
                    u32::try_from(y).unwrap_or(u32::MAX),
                    pixel,
                );
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;

    #[test]
    fn weights_cover_each_output_pixel_exactly_once() {
        for (source, output) in [(1280, 512), (720, 512), (5, 2), (2, 5), (7, 7), (896, 411)] {
            let taps = axis_taps(source, output);
            assert_eq!(taps.len(), output as usize);
            for tap in &taps {
                assert_eq!(tap.weights.iter().sum::<u32>(), source);
                assert!(tap.first + tap.weights.len() <= source as usize);
                assert!(tap.weights.iter().all(|w| *w > 0));
            }
        }
    }

    #[test]
    fn u1_the_scaler_output_on_a_fixed_pattern_equals_exact_integers() {
        // A 5×1 row 0, 50, 100, 150, 250 scaled to 2×1: output 0 covers pixels 0, 1 and half
        // of 2 (weights 2, 2, 1 of 5), output 1 the other half of 2, then 3 and 4.
        // (0·2 + 50·2 + 100·1) / 5 = 40; (100·1 + 150·2 + 250·2) / 5 = 180.
        let row: Vec<u8> = [0, 50, 100, 150, 250]
            .iter()
            .flat_map(|v| [*v, *v, 255 - *v])
            .collect();
        let mut scaler = AreaScaler::new((5, 1), (2, 1)).unwrap();
        let out = scaler.scale(&row).unwrap();
        assert_eq!(out.get_pixel(0, 0).0, [40, 40, 215, 255]);
        assert_eq!(out.get_pixel(1, 0).0, [180, 180, 75, 255]);
        // Two dimensions, one rounding: 3×3 of k = 0..9 (value 10·k) to 2×2. Output (0, 0)
        // covers source cells with weights [2 1; 1 ...] of 3 per axis: rows (2, 1) × columns
        // (2, 1) over 9: (0·4 + 10·2 + 30·2 + 40·1) / 9 = 120 / 9 = 13.33 → 13.
        let grid: Vec<u8> = (0..9_u8).flat_map(|k| [10 * k; 3]).collect();
        let mut scaler = AreaScaler::new((3, 3), (2, 2)).unwrap();
        let out = scaler.scale(&grid).unwrap();
        assert_eq!(out.get_pixel(0, 0).0[0], 13);
        // Output (1, 1): weights (1, 2) × (1, 2) on 40, 50, 70, 80: (40 + 100 + 140 + 320) / 9
        // = 600 / 9 = 66.67 → 67.
        assert_eq!(out.get_pixel(1, 1).0[0], 67);
    }

    #[test]
    fn a_flat_frame_stays_flat_and_an_identity_scale_copies() {
        let flat = vec![77_u8; 3 * 1280 * 720];
        let mut scaler = AreaScaler::new((1280, 720), (512, 288)).unwrap();
        let out = scaler.scale(&flat).unwrap();
        assert!(out.pixels().all(|p| p.0 == [77, 77, 77, 255]));
        let pattern: Vec<u8> = (0..3 * 7 * 5).map(|i| (i * 37 % 256) as u8).collect();
        let mut identity = AreaScaler::new((7, 5), (7, 5)).unwrap();
        let copied = identity.scale(&pattern).unwrap();
        let back: Vec<u8> = copied.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
        assert_eq!(back, pattern);
    }

    #[test]
    fn enlarging_repeats_or_blends_neighbours() {
        let row = vec![0, 0, 0, 200, 200, 200];
        let mut scaler = AreaScaler::new((2, 1), (5, 1)).unwrap();
        let out = scaler.scale(&row).unwrap();
        let red: Vec<u8> = (0..5).map(|x| out.get_pixel(x, 0)[0]).collect();
        // Output 2 straddles both source pixels half and half.
        assert_eq!(red, vec![0, 0, 100, 200, 200]);
    }

    #[test]
    fn wrong_sizes_are_refused() {
        assert!(AreaScaler::new((0, 4), (2, 2)).is_err());
        assert!(AreaScaler::new((4, 4), (2, 0)).is_err());
        let mut scaler = AreaScaler::new((4, 4), (2, 2)).unwrap();
        assert!(scaler.scale(&[0; 47]).is_err());
    }
}
