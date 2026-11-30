//! Integer conversion of decoded 8-bit 4:2:0 frames to sRGB bytes (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-1).
//!
//! # Responsibility
//! [`YuvConversion`] turns one planar `yuv420p` frame, exactly as the H.264 decoder produced
//! it, into 8-bit RGB for a region of the frame: the chroma planes are upsampled to the luma
//! grid by a fixed bilinear filter that honours the stream's chroma siting, and every pixel is
//! converted with the stream's matrix (BT.601 or BT.709) and range (limited or full).
//!
//! # How it fits
//! `canonical_decode` reads the matrix, range and siting from `ffprobe`, builds one
//! [`YuvConversion`] per clip and converts the crop region of each kept frame before the area
//! scaler (`area_scale`) brings it to the frame size.
//!
//! # Invariants
//! - **Integer only.** The coefficients are the BT.601 and BT.709 equations rounded once to
//!   16 fractional bits ([`YuvCoefficients`]); every step is `i32` arithmetic with one rounding,
//!   so the bytes are the same on every host and with every FFmpeg build.
//! - **Clamped, never wrapped.** Every result is clamped to `0..=255`.

use super::ConvertError;

/// The colour matrix of a YUV stream.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum YuvMatrix {
    /// ITU-R BT.601 (`smpte170m`, `bt470bg`): `Kr = 0.299`, `Kb = 0.114`.
    Bt601,
    /// ITU-R BT.709 (`bt709`): `Kr = 0.2126`, `Kb = 0.0722`.
    Bt709,
}

/// The denominator of [`YuvMatrix::luma_weights`]: weights are in units of 2⁻¹⁶.
pub const LUMA_WEIGHT_ONE: u32 = 1 << 16;

impl YuvMatrix {
    /// The matrix's luma weights `(Kr, Kg, Kb)` in units of 2⁻¹⁶, each the nearest integer and
    /// `Kg` the remainder, so they sum to exactly [`LUMA_WEIGHT_ONE`]: `Y′ = Kr·R′ + Kg·G′ + Kb·B′`
    /// of encoded bytes (plan 2026-11-30-unit-matte-v2, Amendment 3, A3.3).
    #[must_use]
    pub fn luma_weights(self) -> [u32; 3] {
        let (kr, kb) = match self {
            Self::Bt601 => (19_595, 7_471),
            Self::Bt709 => (13_933, 4_732),
        };
        [kr, LUMA_WEIGHT_ONE - kr - kb, kb]
    }
}

/// The value range of a YUV stream.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum YuvRange {
    /// "TV" range: luma 16 to 235, chroma 16 to 240.
    Limited,
    /// "PC" range: every code 0 to 255.
    Full,
}

/// Where the chroma samples of a 4:2:0 frame sit relative to the luma grid, as `ffprobe`'s
/// `chroma_location` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromaSiting {
    /// Co-sited with the left luma column, centred between two luma rows (H.264's default,
    /// `left`).
    Left,
    /// Centred between two luma columns and two luma rows (`center`).
    Center,
    /// Co-sited with the top-left luma sample (`topleft`).
    TopLeft,
    /// Centred between two luma columns, co-sited with the upper luma row (`top`).
    Top,
    /// Co-sited with the left luma column and the lower luma row (`bottomleft`).
    BottomLeft,
    /// Centred horizontally, co-sited with the lower luma row (`bottom`).
    Bottom,
}

impl ChromaSiting {
    /// The chroma sample's offset from the top-left luma sample of its 2×2 block, in half luma
    /// pixels, as `(horizontal, vertical)`: 0 co-sited, 1 centred, 2 on the second sample.
    const fn half_pixel_offset(self) -> (u32, u32) {
        match self {
            Self::Left => (0, 1),
            Self::Center => (1, 1),
            Self::TopLeft => (0, 0),
            Self::Top => (1, 0),
            Self::BottomLeft => (0, 2),
            Self::Bottom => (1, 2),
        }
    }
}

/// The YUV→RGB equations of one matrix and range, as integers with 16 fractional bits.
///
/// With `Kr`, `Kb` and `Kg = 1 − Kr − Kb`, a luma scale `ys` (255/219 limited, 1 full) and a
/// chroma scale `cs` (255/224 limited, 1 full):
///
/// ```text
/// R = ys·(Y − y0) + 2(1 − Kr)·cs·(V − 128)
/// G = ys·(Y − y0) − 2Kb(1 − Kb)/Kg·cs·(U − 128) − 2Kr(1 − Kr)/Kg·cs·(V − 128)
/// B = ys·(Y − y0) + 2(1 − Kb)·cs·(U − 128)
/// ```
///
/// `y0` is 16 for limited range and 0 for full range. Each factor is stored rounded to the
/// nearest multiple of 2⁻¹⁶; a unit test recomputes them from `Kr` and `Kb` in `f64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YuvCoefficients {
    /// Luma offset `y0`.
    pub y_offset: i32,
    /// `ys`, times 2¹⁶.
    pub y_scale: i32,
    /// The V term of R, times 2¹⁶.
    pub r_from_v: i32,
    /// The U term of G (subtracted), times 2¹⁶.
    pub g_from_u: i32,
    /// The V term of G (subtracted), times 2¹⁶.
    pub g_from_v: i32,
    /// The U term of B, times 2¹⁶.
    pub b_from_u: i32,
}

/// Fractional bits of [`YuvCoefficients`].
pub const COEFFICIENT_BITS: u32 = 16;

impl YuvCoefficients {
    /// The coefficients of `matrix` at `range`.
    #[must_use]
    pub const fn of(matrix: YuvMatrix, range: YuvRange) -> Self {
        let (y_offset, y_scale) = match range {
            YuvRange::Limited => (16, 76_309),
            YuvRange::Full => (0, 65_536),
        };
        let (r_from_v, g_from_u, g_from_v, b_from_u) = match (matrix, range) {
            (YuvMatrix::Bt601, YuvRange::Limited) => (104_597, 25_675, 53_279, 132_201),
            (YuvMatrix::Bt601, YuvRange::Full) => (91_881, 22_553, 46_802, 116_130),
            (YuvMatrix::Bt709, YuvRange::Limited) => (117_489, 13_975, 34_925, 138_438),
            (YuvMatrix::Bt709, YuvRange::Full) => (103_206, 12_276, 30_679, 121_609),
        };
        Self {
            y_offset,
            y_scale,
            r_from_v,
            g_from_u,
            g_from_v,
            b_from_u,
        }
    }

    /// One pixel: `y`, `u`, `v` codes to sRGB bytes, each rounded to nearest and clamped.
    #[must_use]
    pub fn to_rgb(&self, y: u8, u: u8, v: u8) -> [u8; 3] {
        let luma = (i32::from(y) - self.y_offset) * self.y_scale;
        let cb = i32::from(u) - 128;
        let cr = i32::from(v) - 128;
        let half = 1 << (COEFFICIENT_BITS - 1);
        let finish = |value: i32| -> u8 {
            let rounded = (value + half) >> COEFFICIENT_BITS;
            u8::try_from(rounded.clamp(0, 255)).unwrap_or(u8::MAX)
        };
        [
            finish(luma + self.r_from_v * cr),
            finish(luma - self.g_from_u * cb - self.g_from_v * cr),
            finish(luma + self.b_from_u * cb),
        ]
    }
}

/// One planar 8-bit 4:2:0 frame as the decoder wrote it: the luma plane, then the U plane, then
/// the V plane, each chroma plane `ceil(width / 2)`×`ceil(height / 2)`.
#[derive(Debug, Clone, Copy)]
pub struct Yuv420Frame<'a> {
    /// The frame's bytes, exactly [`yuv420_frame_bytes`] long.
    pub bytes: &'a [u8],
    /// Luma width, in pixels.
    pub width: u32,
    /// Luma height, in pixels.
    pub height: u32,
}

/// Size in bytes of one `width`×`height` planar 4:2:0 frame.
#[must_use]
pub fn yuv420_frame_bytes(width: u32, height: u32) -> usize {
    let luma = width as usize * height as usize;
    let chroma = width.div_ceil(2) as usize * height.div_ceil(2) as usize;
    luma + 2 * chroma
}

/// For each luma coordinate along one axis, the two chroma samples it lies between and the
/// weight of the second, in quarters (0 to 3).
#[derive(Debug, Clone)]
struct ChromaTaps {
    /// `(first, second, weight_of_second)` per luma coordinate.
    taps: Vec<(usize, usize, u32)>,
}

impl ChromaTaps {
    /// Taps for `luma_len` luma samples over `chroma_len` chroma samples whose first sample sits
    /// `half_offset` half luma pixels after the first luma sample.
    ///
    /// Luma coordinate `x` is at chroma coordinate `(x − half_offset / 2) / 2`, which in
    /// quarters of a chroma sample is `2x − half_offset`. Samples beyond the plane repeat its
    /// edge.
    fn new(luma_len: u32, chroma_len: u32, half_offset: u32) -> Self {
        let last = chroma_len.saturating_sub(1) as usize;
        let taps = (0..luma_len)
            .map(|x| {
                let quarters = i64::from(2 * x) - i64::from(half_offset);
                let first = quarters.div_euclid(4);
                let weight = u32::try_from(quarters.rem_euclid(4)).unwrap_or(0);
                let clamp =
                    |index: i64| -> usize { usize::try_from(index.max(0)).unwrap_or(0).min(last) };
                (clamp(first), clamp(first + 1), weight)
            })
            .collect();
        Self { taps }
    }
}

/// A clip's YUV→RGB conversion: its coefficients and its chroma upsampling, built once per
/// clip.
#[derive(Debug, Clone)]
pub struct YuvConversion {
    coefficients: YuvCoefficients,
    columns: ChromaTaps,
    rows: ChromaTaps,
    width: u32,
    height: u32,
}

impl YuvConversion {
    /// The conversion of `width`×`height` frames with `matrix`, `range` and `siting`.
    #[must_use]
    pub fn new(
        width: u32,
        height: u32,
        (matrix, range): (YuvMatrix, YuvRange),
        siting: ChromaSiting,
    ) -> Self {
        let (half_x, half_y) = siting.half_pixel_offset();
        Self {
            coefficients: YuvCoefficients::of(matrix, range),
            columns: ChromaTaps::new(width, width.div_ceil(2), half_x),
            rows: ChromaTaps::new(height, height.div_ceil(2), half_y),
            width,
            height,
        }
    }

    /// Converts the `region` (`x`, `y`, `width`, `height` in luma pixels, inside the frame) of
    /// `frame` into packed RGB bytes, row by row, written to `out` (resized to
    /// `3·width·height`).
    ///
    /// Each chroma value is the bilinear blend of its four nearest samples with weights in
    /// quarters, `(Σ wᵢ·cᵢ + 8) / 16`.
    ///
    /// # Errors
    /// [`ConvertError::FrameSize`] if the frame does not have the size this conversion was
    /// built for, [`ConvertError::RegionOutside`] if the region leaves the frame.
    pub fn convert_region(
        &self,
        frame: Yuv420Frame<'_>,
        region: (u32, u32, u32, u32),
        out: &mut Vec<u8>,
    ) -> Result<(), ConvertError> {
        let (left, top, width, height) = region;
        if frame.width != self.width
            || frame.height != self.height
            || frame.bytes.len() != yuv420_frame_bytes(self.width, self.height)
        {
            return Err(ConvertError::FrameSize {
                width: frame.width,
                height: frame.height,
                bytes: frame.bytes.len(),
                expected_width: self.width,
                expected_height: self.height,
            });
        }
        if left
            .checked_add(width)
            .is_none_or(|right| right > self.width)
            || top
                .checked_add(height)
                .is_none_or(|bottom| bottom > self.height)
        {
            return Err(ConvertError::RegionOutside {
                region,
                frame_width: self.width,
                frame_height: self.height,
            });
        }
        let luma_len = self.width as usize * self.height as usize;
        let chroma_width = self.width.div_ceil(2) as usize;
        let chroma_len = chroma_width * self.height.div_ceil(2) as usize;
        let (luma, chroma) = frame.bytes.split_at(luma_len);
        let (u_plane, v_plane) = chroma.split_at(chroma_len);
        out.clear();
        out.resize(3 * width as usize * height as usize, 0);
        // PERFORMANCE RATIONALE:
        // Why: A bake converts about 10,000 frames of 921,600 pixels; per-pixel allocation or
        // bounds-checked image accessors would dominate the bake.
        // What: The chroma taps are precomputed per column and row once per clip, and each row
        // writes into one reused byte buffer through slice chunks.
        // Trade-off: The upsampling is spread over two tap tables instead of reading as one
        // formula; the arithmetic is the same.
        let mut pixels = out.as_chunks_mut::<3>().0.iter_mut();
        for y in top..top + height {
            let (row_a, row_b, wy) = self.rows.taps[y as usize];
            let luma_row = &luma[y as usize * self.width as usize..][..self.width as usize];
            for x in left..left + width {
                let (col_a, col_b, wx) = self.columns.taps[x as usize];
                let sample = |plane: &[u8]| -> u8 {
                    let at = |row: usize, col: usize| u32::from(plane[row * chroma_width + col]);
                    let top_mix = (4 - wx) * at(row_a, col_a) + wx * at(row_a, col_b);
                    let bottom_mix = (4 - wx) * at(row_b, col_a) + wx * at(row_b, col_b);
                    let value = ((4 - wy) * top_mix + wy * bottom_mix + 8) / 16;
                    u8::try_from(value).unwrap_or(u8::MAX)
                };
                let rgb = self.coefficients.to_rgb(
                    luma_row[x as usize],
                    sample(u_plane),
                    sample(v_plane),
                );
                if let Some(pixel) = pixels.next() {
                    pixel.copy_from_slice(&rgb);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;

    /// The coefficients recomputed from `Kr` and `Kb` in `f64`, times 2¹⁶ and rounded.
    fn reference(matrix: YuvMatrix, range: YuvRange) -> YuvCoefficients {
        let (kr, kb) = match matrix {
            YuvMatrix::Bt601 => (0.299_f64, 0.114_f64),
            YuvMatrix::Bt709 => (0.2126, 0.0722),
        };
        let kg = 1.0 - kr - kb;
        let (y_offset, ys, cs) = match range {
            YuvRange::Limited => (16, 255.0 / 219.0, 255.0 / 224.0),
            YuvRange::Full => (0, 1.0, 1.0),
        };
        let fixed = |value: f64| (value * 65_536.0).round() as i32;
        YuvCoefficients {
            y_offset,
            y_scale: fixed(ys),
            r_from_v: fixed(2.0 * (1.0 - kr) * cs),
            g_from_u: fixed(2.0 * kb * (1.0 - kb) / kg * cs),
            g_from_v: fixed(2.0 * kr * (1.0 - kr) / kg * cs),
            b_from_u: fixed(2.0 * (1.0 - kb) * cs),
        }
    }

    #[test]
    fn the_luma_weights_are_kr_and_kb_and_sum_to_one() {
        for (matrix, kr, kb) in [
            (YuvMatrix::Bt601, 0.299_f64, 0.114_f64),
            (YuvMatrix::Bt709, 0.2126, 0.0722),
        ] {
            let [r, g, b] = matrix.luma_weights();
            assert_eq!(r, (kr * 65_536.0).round() as u32);
            assert_eq!(b, (kb * 65_536.0).round() as u32);
            assert!((f64::from(g) - (1.0 - kr - kb) * 65_536.0).abs() <= 1.0);
            assert_eq!(r + g + b, LUMA_WEIGHT_ONE);
        }
    }

    const ALL: [(YuvMatrix, YuvRange); 4] = [
        (YuvMatrix::Bt601, YuvRange::Limited),
        (YuvMatrix::Bt601, YuvRange::Full),
        (YuvMatrix::Bt709, YuvRange::Limited),
        (YuvMatrix::Bt709, YuvRange::Full),
    ];

    #[test]
    fn u1_the_coefficients_are_the_standard_equations_rounded_once() {
        for (matrix, range) in ALL {
            assert_eq!(
                YuvCoefficients::of(matrix, range),
                reference(matrix, range),
                "{matrix:?} {range:?}"
            );
        }
    }

    #[test]
    fn u1_sample_triples_equal_hand_computed_bt601_and_bt709_values() {
        let bt601 = YuvCoefficients::of(YuvMatrix::Bt601, YuvRange::Limited);
        // Limited-range black, white and mid grey.
        assert_eq!(bt601.to_rgb(16, 128, 128), [0, 0, 0]);
        assert_eq!(bt601.to_rgb(235, 128, 128), [255, 255, 255]);
        assert_eq!(bt601.to_rgb(126, 128, 128), [128, 128, 128]);
        // 75 % colour bars of BT.601 (Rec. ITU-R BT.801): yellow (Y 162, U 44, V 142) and blue
        // (Y 35, U 212, V 114). By hand: R = 1.16438·146 + 1.59603·14 = 192.34,
        // G = 170.0 + 0.39176·84 − 0.81297·14 = 191.53, B = 170.0 − 2.01723·84 = 0.55.
        assert_eq!(bt601.to_rgb(162, 44, 142), [192, 192, 1]);
        // R = 1.16438·19 − 1.59603·14 = −0.22 → 0; G = 22.12 − 32.91 + 11.38 = 0.60 → 1;
        // B = 22.12 + 169.45 = 191.57 → 192.
        assert_eq!(bt601.to_rgb(35, 212, 114), [0, 1, 192]);
        let bt709 = YuvCoefficients::of(YuvMatrix::Bt709, YuvRange::Limited);
        // BT.709 75 % yellow (Y 168, U 44, V 136): R = 176.99 + 14.34 = 191.33,
        // G = 176.99 + 17.91 − 4.26 = 190.64, B = 176.99 − 177.44 = −0.45 → 0.
        assert_eq!(bt709.to_rgb(168, 44, 136), [191, 191, 0]);
        let full = YuvCoefficients::of(YuvMatrix::Bt709, YuvRange::Full);
        assert_eq!(full.to_rgb(0, 128, 128), [0, 0, 0]);
        assert_eq!(full.to_rgb(255, 128, 128), [255, 255, 255]);
        // Saturated values clamp instead of wrapping.
        // G = 255 − 0.18732·127 − 0.46812·127 = 171.76.
        assert_eq!(full.to_rgb(255, 255, 255), [255, 172, 255]);
    }

    #[test]
    fn u1_every_code_matches_the_f64_equations_within_one_unit() {
        for (matrix, range) in ALL {
            let fixed = YuvCoefficients::of(matrix, range);
            let r = reference(matrix, range);
            let unit = 65_536.0_f64;
            for y in (0..=255_u8).step_by(5) {
                for u in (0..=255_u8).step_by(15) {
                    for v in (0..=255_u8).step_by(15) {
                        let luma = f64::from(i32::from(y) - r.y_offset) * f64::from(r.y_scale);
                        let cb = f64::from(i32::from(u) - 128);
                        let cr = f64::from(i32::from(v) - 128);
                        let exact = [
                            (luma + f64::from(r.r_from_v) * cr) / unit,
                            (luma - f64::from(r.g_from_u) * cb - f64::from(r.g_from_v) * cr) / unit,
                            (luma + f64::from(r.b_from_u) * cb) / unit,
                        ];
                        let got = fixed.to_rgb(y, u, v);
                        for channel in 0..3 {
                            let expected = exact[channel].clamp(0.0, 255.0);
                            assert!(
                                (f64::from(got[channel]) - expected).abs() <= 0.5 + 1e-9,
                                "{matrix:?} {range:?} {y} {u} {v}: {got:?} vs {exact:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A planar frame whose U plane is `u(col, row)` and V plane is constant 128, luma 126.
    fn frame(width: u32, height: u32, u: impl Fn(u32, u32) -> u8) -> Vec<u8> {
        let mut bytes = vec![126; (width * height) as usize];
        for row in 0..height.div_ceil(2) {
            for col in 0..width.div_ceil(2) {
                bytes.push(u(col, row));
            }
        }
        bytes.resize(yuv420_frame_bytes(width, height), 128);
        bytes
    }

    #[test]
    fn u1_left_sited_chroma_is_co_sited_horizontally_and_centred_vertically() {
        // U steps from 128 to 228 between chroma columns 0 and 1: luma column 0 sits on chroma
        // column 0, luma column 1 halfway, luma column 2 on chroma column 1.
        let bytes = frame(4, 4, |col, _| if col == 0 { 128 } else { 228 });
        let conversion =
            YuvConversion::new(4, 4, (YuvMatrix::Bt601, YuvRange::Full), ChromaSiting::Left);
        let mut rgb = Vec::new();
        conversion
            .convert_region(
                Yuv420Frame {
                    bytes: &bytes,
                    width: 4,
                    height: 4,
                },
                (0, 0, 4, 1),
                &mut rgb,
            )
            .unwrap();
        let blue: Vec<u8> = rgb.as_chunks::<3>().0.iter().map(|p| p[2]).collect();
        let full = YuvCoefficients::of(YuvMatrix::Bt601, YuvRange::Full);
        assert_eq!(
            blue,
            vec![
                full.to_rgb(126, 128, 128)[2],
                full.to_rgb(126, 178, 128)[2],
                full.to_rgb(126, 228, 128)[2],
                full.to_rgb(126, 228, 128)[2],
            ]
        );
        // Vertically: U is 128 in chroma row 0 and 228 in row 1; luma row 1 is a quarter of
        // the way (weights 3:1), luma row 2 three quarters.
        let bytes = frame(4, 4, |_, row| if row == 0 { 128 } else { 228 });
        conversion
            .convert_region(
                Yuv420Frame {
                    bytes: &bytes,
                    width: 4,
                    height: 4,
                },
                (0, 0, 1, 4),
                &mut rgb,
            )
            .unwrap();
        let blue: Vec<u8> = rgb.as_chunks::<3>().0.iter().map(|p| p[2]).collect();
        assert_eq!(
            blue,
            vec![
                full.to_rgb(126, 128, 128)[2],
                full.to_rgb(126, 153, 128)[2],
                full.to_rgb(126, 203, 128)[2],
                full.to_rgb(126, 228, 128)[2],
            ]
        );
    }

    fn at(bytes: &[u8], width: u32) -> Yuv420Frame<'_> {
        Yuv420Frame {
            bytes,
            width,
            height: 4,
        }
    }

    #[test]
    fn a_region_outside_the_frame_or_a_wrong_size_is_refused() {
        let bytes = frame(4, 4, |_, _| 128);
        let conversion = YuvConversion::new(
            4,
            4,
            (YuvMatrix::Bt601, YuvRange::Limited),
            ChromaSiting::Center,
        );
        let mut rgb = Vec::new();
        assert!(conversion
            .convert_region(at(&bytes, 4), (2, 0, 3, 1), &mut rgb)
            .is_err());
        assert!(conversion
            .convert_region(at(&bytes[1..], 4), (0, 0, 1, 1), &mut rgb)
            .is_err());
        assert!(conversion
            .convert_region(at(&bytes, 4), (0, 0, 4, 4), &mut rgb)
            .is_ok());
        assert_eq!(rgb.len(), 48);
    }
}
