//! The backdrop fit of the colour stage (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`,
//! D-5 step 1).
//!
//! # Responsibility
//! - [`fit_frame`] fits one frame's backdrop as a quadratic surface per linear-light channel,
//!   `B(x, y) = c₀ + c₁x + c₂y + c₃xy + c₄x² + c₅y²` over normalised coordinates
//!   `x = 2·px/width − 1`, `y = 2·py/height − 1`, to the frame's border band: every
//!   `band_stride`-th pixel within `border_px` of an edge whose plate alpha is 0. Each of
//!   `fit_rounds` rounds keeps the pixels whose OKLab distance to the current surface is at
//!   most `median + inlier_k·1.4826·MAD` (at least `inlier_floor`) and solves the normal
//!   equations of the least-squares fit on them.
//! - [`temporal_median`] replaces every coefficient by its median over a window of
//!   `backdrop_median_frames` frames centred on the frame, against flicker of the fit.
//! - [`Backdrop::at`] evaluates the surface at a pixel.
//!
//! # How it fits
//! [`super::bake_plated_clip`] fits every source frame in a first decode pass, smooths the fits,
//! and hands the surfaces to `unmix` and `checks` in the second pass.
//!
//! # Invariants
//! - **Host-independent.** Only `+ − × ÷` on `f64` and the checked-in tables and Newton cube
//!   root of `canonical_decode::colour` run, in a fixed order; Gaussian elimination pivots by
//!   a fixed rule, and medians sort with `total_cmp`. The same frames give the same bits on
//!   every host.
//! - **Plates choose the band.** Pixels the matte keeps (alpha > 0) never enter the fit, so a
//!   smoke column that leaves the frame cannot pull the backdrop.

use super::{PlatesError, PlatesSpec};
use crate::canonical_decode::colour::{oklab_distance, oklab_from_linear, srgb_to_linear};

/// Number of terms of the quadratic surface.
pub const TERMS: usize = 6;

/// The scale from a median absolute deviation to a normal distribution's standard deviation.
pub const MAD_TO_SIGMA: f64 = 1.4826;

/// One frame's fitted backdrop: [`TERMS`] coefficients per linear-light channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Backdrop {
    /// `coefficients[channel][term]`, terms in the order of the module docs.
    pub coefficients: [[f64; TERMS]; 3],
    /// Frame width, in pixels.
    pub width: u32,
    /// Frame height, in pixels.
    pub height: u32,
}

/// The basis of the surface at normalised `(x, y)`.
fn basis(x: f64, y: f64) -> [f64; TERMS] {
    [1.0, x, y, x * y, x * x, y * y]
}

/// The normalised coordinate of pixel `p` on an axis of `size` pixels: `2p/size − 1`.
#[must_use]
pub fn normalised(p: u32, size: u32) -> f64 {
    2.0 * f64::from(p) / f64::from(size.max(1)) - 1.0
}

impl Backdrop {
    /// A flat backdrop of linear colour `lin`.
    #[must_use]
    pub fn flat(lin: [f64; 3], width: u32, height: u32) -> Self {
        let mut coefficients = [[0.0; TERMS]; 3];
        for (channel, value) in coefficients.iter_mut().zip(lin) {
            channel[0] = value;
        }
        Self {
            coefficients,
            width,
            height,
        }
    }

    /// The backdrop's linear colour at normalised `(x, y)`, clamped to `0..=1`.
    #[must_use]
    pub fn at_normalised(&self, x: f64, y: f64) -> [f64; 3] {
        let terms = basis(x, y);
        self.coefficients.map(|channel| {
            channel
                .iter()
                .zip(terms)
                .fold(0.0, |sum, (c, t)| sum + c * t)
                .clamp(0.0, 1.0)
        })
    }

    /// The backdrop's linear colour at pixel `(px, py)`, clamped to `0..=1`.
    #[must_use]
    pub fn at(&self, px: u32, py: u32) -> [f64; 3] {
        self.at_normalised(normalised(px, self.width), normalised(py, self.height))
    }

    /// The backdrop at the frame centre (`c₀`), clamped to `0..=1`.
    #[must_use]
    pub fn centre(&self) -> [f64; 3] {
        self.coefficients.map(|channel| channel[0].clamp(0.0, 1.0))
    }
}

/// One band pixel: its normalised position, linear colour and OKLab colour.
struct BandPixel {
    x: f64,
    y: f64,
    lin: [f64; 3],
    lab: [f32; 3],
}

/// The band pixels of one frame (`rgb` packed 8-bit, `alpha` its plate) that the fit may use.
fn band_pixels(
    rgb: &[u8],
    alpha: &[u8],
    (width, height): (u32, u32),
    spec: &PlatesSpec,
) -> Vec<BandPixel> {
    let border = spec.border_px.min(width / 2).min(height / 2);
    let stride = spec.band_stride.max(1) as usize;
    let mut pixels = Vec::new();
    for py in (0..height).step_by(stride) {
        let row_in_band = py < border || py >= height - border;
        for px in (0..width).step_by(stride) {
            if !row_in_band && px >= border && px < width - border {
                continue;
            }
            let index = (py * width + px) as usize;
            if alpha[index] != 0 {
                continue;
            }
            let lin = [0, 1, 2].map(|c| srgb_to_linear(rgb[3 * index + c]));
            pixels.push(BandPixel {
                x: normalised(px, width),
                y: normalised(py, height),
                lin: lin.map(f64::from),
                lab: oklab_from_linear(lin),
            });
        }
    }
    pixels
}

/// The lower median of `values`, sorted in place.
fn lower_median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values
        .get((values.len().max(1) - 1) / 2)
        .copied()
        .unwrap_or(0.0)
}

/// The robust threshold `median + k·1.4826·MAD` of `values` (at least `floor`).
#[must_use]
pub fn robust_threshold(values: &[f64], k: f64, floor: f64) -> f64 {
    let mut sorted = values.to_vec();
    let median = lower_median(&mut sorted);
    let mut deviations: Vec<f64> = values.iter().map(|v| (v - median).abs()).collect();
    let mad = lower_median(&mut deviations);
    (median + k * MAD_TO_SIGMA * mad).max(floor)
}

/// Fits one frame's backdrop. `rgb` is the frame's packed 8-bit sRGB, `alpha` its plate,
/// `frame` its index (for errors).
///
/// # Errors
/// [`PlatesError::BackdropFit`] when fewer than [`TERMS`] band pixels are left to fit, or the
/// normal equations are singular.
pub fn fit_frame(
    rgb: &[u8],
    alpha: &[u8],
    size: (u32, u32),
    spec: &PlatesSpec,
    frame: usize,
) -> Result<Backdrop, PlatesError> {
    let band = band_pixels(rgb, alpha, size, spec);
    let fail = |reason: String| PlatesError::BackdropFit { frame, reason };
    if band.len() < TERMS {
        return Err(fail(format!(
            "{} transparent band pixels, at least {TERMS} needed",
            band.len()
        )));
    }
    let start = [0, 1, 2].map(|c| {
        let mut values: Vec<f64> = band.iter().map(|p| p.lin[c]).collect();
        lower_median(&mut values)
    });
    let mut backdrop = Backdrop::flat(start, size.0, size.1);
    for _ in 0..spec.fit_rounds.max(1) {
        let distances: Vec<f64> = band
            .iter()
            .map(|p| {
                let surface = backdrop.at_normalised(p.x, p.y).map(narrow);
                f64::from(oklab_distance(p.lab, oklab_from_linear(surface)))
            })
            .collect();
        let limit = robust_threshold(
            &distances,
            f64::from(spec.inlier_k),
            f64::from(spec.inlier_floor),
        );
        let inliers: Vec<&BandPixel> = band
            .iter()
            .zip(&distances)
            .filter(|(_, d)| **d <= limit)
            .map(|(p, _)| p)
            .collect();
        if inliers.len() < TERMS {
            return Err(fail(format!(
                "{} inliers, at least {TERMS} needed",
                inliers.len()
            )));
        }
        backdrop.coefficients = least_squares(&inliers)
            .ok_or_else(|| fail("the band's normal equations are singular".to_string()))?;
    }
    Ok(backdrop)
}

/// `value` as `f32` (the colour functions' type); a fitted channel is within `0..=1`.
fn narrow(value: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    let narrowed = value as f32;
    narrowed
}

/// The least-squares coefficients of the three channels over `pixels`, by the normal
/// equations; `None` when they are singular.
fn least_squares(pixels: &[&BandPixel]) -> Option<[[f64; TERMS]; 3]> {
    let mut matrix = [[0.0_f64; TERMS]; TERMS];
    let mut rhs = [[0.0_f64; 3]; TERMS];
    for pixel in pixels {
        let terms = basis(pixel.x, pixel.y);
        for ((row, rhs_row), term) in matrix.iter_mut().zip(rhs.iter_mut()).zip(terms) {
            for (cell, other) in row.iter_mut().zip(terms) {
                *cell += term * other;
            }
            for (cell, value) in rhs_row.iter_mut().zip(pixel.lin) {
                *cell += term * value;
            }
        }
    }
    let solution = solve(matrix, rhs)?;
    Some([0, 1, 2].map(|c| solution.map(|values| values[c])))
}

/// Solves `matrix · x = rhs` for three right-hand sides by Gaussian elimination with partial
/// pivoting (the first largest pivot wins); `None` for a pivot below `1e-12`.
fn solve(
    mut matrix: [[f64; TERMS]; TERMS],
    mut rhs: [[f64; 3]; TERMS],
) -> Option<[[f64; 3]; TERMS]> {
    for column in 0..TERMS {
        let pivot = (column..TERMS).fold(column, |best, row| {
            if matrix[row][column].abs() > matrix[best][column].abs() {
                row
            } else {
                best
            }
        });
        if matrix[pivot][column].abs() < 1e-12 {
            return None;
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        for row in column + 1..TERMS {
            let factor = matrix[row][column] / matrix[column][column];
            for k in column..TERMS {
                matrix[row][k] -= factor * matrix[column][k];
            }
            for c in 0..3 {
                rhs[row][c] -= factor * rhs[column][c];
            }
        }
    }
    let mut solution = [[0.0; 3]; TERMS];
    for row in (0..TERMS).rev() {
        for c in 0..3 {
            let tail = (row + 1..TERMS).fold(0.0, |sum, k| sum + matrix[row][k] * solution[k][c]);
            solution[row][c] = (rhs[row][c] - tail) / matrix[row][row];
        }
    }
    Some(solution)
}

/// Every frame's backdrop replaced by the median of each coefficient over the
/// `window` frames centred on it (fewer at the ends; the lower median for an even count).
#[must_use]
pub fn temporal_median(fits: &[Backdrop], window: u32) -> Vec<Backdrop> {
    let half = (window.max(1) / 2) as usize;
    (0..fits.len())
        .map(|index| {
            let neighbours = &fits[index.saturating_sub(half)..(index + half + 1).min(fits.len())];
            let mut smoothed = fits[index];
            for c in 0..3 {
                for term in 0..TERMS {
                    let mut values: Vec<f64> = neighbours
                        .iter()
                        .map(|fit| fit.coefficients[c][term])
                        .collect();
                    smoothed.coefficients[c][term] = lower_median(&mut values);
                }
            }
            smoothed
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::canonical_decode::colour::linear_to_srgb;

    /// A frame of `size` showing `surface`, with `sparks` of every `step`-th band pixel white.
    fn frame(surface: &Backdrop, size: (u32, u32), spark_every: usize) -> Vec<u8> {
        let mut rgb = Vec::with_capacity((3 * size.0 * size.1) as usize);
        let mut count = 0_usize;
        for py in 0..size.1 {
            for px in 0..size.0 {
                count += 1;
                let colour = if spark_every > 0 && count.is_multiple_of(spark_every) {
                    [1.0; 3]
                } else {
                    surface.at(px, py)
                };
                rgb.extend(colour.map(|v| linear_to_srgb(narrow(v))));
            }
        }
        rgb
    }

    fn quadratic(size: (u32, u32)) -> Backdrop {
        let mut surface = Backdrop::flat([0.21, 0.22, 0.20], size.0, size.1);
        surface.coefficients[0][1] = 0.01;
        surface.coefficients[1][4] = -0.008;
        surface.coefficients[2][3] = 0.006;
        surface
    }

    #[test]
    fn the_fit_recovers_a_quadratic_backdrop_despite_sparks() {
        let size = (160, 90);
        let surface = quadratic(size);
        // About 5 % of the pixels are white sparks.
        let rgb = frame(&surface, size, 20);
        let alpha = vec![0; (size.0 * size.1) as usize];
        let spec = PlatesSpec::for_tests();
        let fit = fit_frame(&rgb, &alpha, size, &spec, 0).unwrap();
        for (px, py) in [(0, 0), (159, 0), (80, 45), (0, 89), (159, 89), (40, 70)] {
            let (want, got) = (surface.at(px, py), fit.at(px, py));
            for c in 0..3 {
                // Within 1/1000 in linear light (U-P2); 8-bit quantisation of the
                // frame is about 1/1000 at this level.
                assert!(
                    (want[c] - got[c]).abs() < 1.5e-3,
                    "({px},{py}) channel {c}: {} vs {}",
                    want[c],
                    got[c]
                );
            }
        }
    }

    #[test]
    fn pixels_the_plate_keeps_never_enter_the_fit() {
        let size = (64, 36);
        let surface = Backdrop::flat([0.2; 3], size.0, size.1);
        let mut rgb = frame(&surface, size, 0);
        let mut alpha = vec![0; (size.0 * size.1) as usize];
        // A red smoke column over the whole top band, kept by the plate.
        for py in 0..12 {
            for px in 0..size.0 {
                let index = (py * size.0 + px) as usize;
                rgb[3 * index..3 * index + 3].copy_from_slice(&[200, 30, 30]);
                alpha[index] = 90;
            }
        }
        let spec = PlatesSpec::for_tests();
        let fit = fit_frame(&rgb, &alpha, size, &spec, 0).unwrap();
        let centre = fit.centre();
        assert!(centre.iter().all(|v| (v - 0.2).abs() < 2e-3), "{centre:?}");
    }

    #[test]
    fn the_temporal_median_ignores_one_flash() {
        let size = (8, 8);
        let mut fits = vec![Backdrop::flat([0.2; 3], size.0, size.1); 9];
        fits[4] = Backdrop::flat([0.9; 3], size.0, size.1);
        let smoothed = temporal_median(&fits, 9);
        assert!(smoothed
            .iter()
            .all(|fit| fit.centre().iter().all(|v| (v - 0.2).abs() < 1e-12)));
    }

    #[test]
    fn a_frame_without_transparent_band_cannot_be_fitted() {
        let size = (16, 16);
        let rgb = vec![128; 3 * 256];
        let alpha = vec![255; 256];
        let result = fit_frame(&rgb, &alpha, size, &PlatesSpec::for_tests(), 3);
        assert!(matches!(
            result,
            Err(PlatesError::BackdropFit { frame: 3, .. })
        ));
    }
}
