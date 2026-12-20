//! The lattice check of manufactured terrain layers (plan `2026-12-16-map-look` D-1).
//!
//! # Responsibility
//! A ground layer may declare `lattice: (cells: N)` in the theme catalog. The terrain shader then
//! breaks its repetition by **random selection on a uniform lattice**: each world module of
//! `1/N` of the texture period shows a module of the texture picked by a hash, with no rotation
//! and no blend. That is seamless only if every line of the `N`×`N` grid in the texture is a
//! panel seam running the texture's whole width or height, so a switch from one module to the
//! next always happens on a seam. This module measures whether a baked albedo is such a lattice,
//! and the bake refuses a declared lattice that is not (`terrain_texture::bake_theme`).
//!
//! # The measurement
//! On the albedo's linear luminance `L`, the horizontal gradient `g(x, y) = |L(x, y) - L(x - 1, y)|`
//! (wrapping) marks vertical seams, and the vertical gradient marks horizontal ones. For grid line
//! `k` of an axis (the line at `k · size / N`):
//! 1. **Energy peak.** The gradient energy of each column, `E(x) = Σ_y g(x, y)`, is searched
//!    within [`LATTICE_TOLERANCE`] of the line's position (1.5 % of the size, as D-1 states). Its
//!    highest column `x*` must hold at least [`LATTICE_PEAK_RATIO`] times the median column
//!    energy: a seam is an edge far stronger than the texture's own detail.
//! 2. **Full length.** The seam must run the whole length of the line: in at least
//!    [`LATTICE_MIN_COVERAGE`] of the rows, the strongest gradient within one pixel of `x*`
//!    exceeds [`LATTICE_PEAK_RATIO`] times the median gradient of the whole image. A texture of
//!    mixed 1×1, 1×2 and 2×1 panels has seams on every grid line, but each runs only part of
//!    the line, so it fails here.
//!
//! # Invariants
//! - The check is a pure function of the image and `N`; it never changes the image.
//! - Every one of the `2 N` lines is reported, passing or not, so a refusal names its worst line.

use crate::terrain_texture::{Rgba32FImage, LUMA_REC709_B, LUMA_REC709_G, LUMA_REC709_R};

/// Largest distance between a grid line and its measured seam, as a share of the texture size
/// (D-1: "within 1.5 % of the width of k/N").
pub const LATTICE_TOLERANCE: f32 = 0.015;

/// How much stronger than the median a seam's gradient (and a seam column's energy) must be.
pub const LATTICE_PEAK_RATIO: f32 = 2.0;

/// Share of the line's length along which the seam must be present.
pub const LATTICE_MIN_COVERAGE: f32 = 0.8;

/// Smallest and largest module counts a lattice may declare.
pub const LATTICE_CELLS_RANGE: std::ops::RangeInclusive<u32> = 2..=16;

/// The axis a grid line crosses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatticeAxis {
    /// A vertical line at a column (`x = k · size / N`), measured with the horizontal gradient.
    Column,
    /// A horizontal line at a row (`y = k · size / N`), measured with the vertical gradient.
    Row,
}

/// The measurement of one grid line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatticeLine {
    /// Which axis the line crosses.
    pub axis: LatticeAxis,
    /// The line's index `k` in `0..N`.
    pub index: u32,
    /// Signed distance in pixels from the line's position to its strongest column (or row).
    pub offset_px: i32,
    /// That column's energy over the median column energy.
    pub peak_ratio: f32,
    /// Share of the line's length where the seam is present, in `[0, 1]`.
    pub coverage: f32,
}

impl LatticeLine {
    /// Whether the line is a full-length seam: a strong enough energy peak and enough coverage.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.peak_ratio >= LATTICE_PEAK_RATIO && self.coverage >= LATTICE_MIN_COVERAGE
    }
}

/// The measurement of every grid line of an image against an `N`×`N` lattice.
#[derive(Debug, Clone, PartialEq)]
pub struct LatticeReport {
    /// The module count `N` checked.
    pub cells: u32,
    /// The `N` column lines, then the `N` row lines.
    pub lines: Vec<LatticeLine>,
}

impl LatticeReport {
    /// Whether every grid line is a full-length seam.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.lines.iter().all(LatticeLine::passes)
    }

    /// The line with the lowest coverage (ties: the lower peak ratio), the one a refusal names.
    #[must_use]
    pub fn worst_line(&self) -> Option<&LatticeLine> {
        self.lines.iter().min_by(|a, b| {
            a.coverage
                .total_cmp(&b.coverage)
                .then(a.peak_ratio.total_cmp(&b.peak_ratio))
        })
    }
}

/// Measures every line of an `cells`×`cells` grid in the square image `albedo_linear` (linear
/// RGB). `cells` must lie in [`LATTICE_CELLS_RANGE`]; the caller validates it (the theme
/// catalog does).
#[must_use]
pub fn lattice_check(albedo_linear: &Rgba32FImage, cells: u32) -> LatticeReport {
    let size = albedo_linear.width() as usize;
    let luma: Vec<f32> = albedo_linear
        .pixels()
        .map(|p| LUMA_REC709_R * p[0] + LUMA_REC709_G * p[1] + LUMA_REC709_B * p[2])
        .collect();
    let mut lines = Vec::with_capacity(2 * cells as usize);
    for axis in [LatticeAxis::Column, LatticeAxis::Row] {
        let gradient = axis_gradient(&luma, size, axis);
        lines.extend(measure_axis(&gradient, size, cells, axis));
    }
    LatticeReport { cells, lines }
}

/// The wrapping gradient across `axis`, stored so that index `[across * size + along]` holds
/// the step into position `across` at position `along` (a column-major view for columns).
fn axis_gradient(luma: &[f32], size: usize, axis: LatticeAxis) -> Vec<f32> {
    let mut gradient = vec![0.0; size * size];
    for along in 0..size {
        for across in 0..size {
            let previous = (across + size - 1) % size;
            let (here, before) = match axis {
                LatticeAxis::Column => (luma[along * size + across], luma[along * size + previous]),
                LatticeAxis::Row => (luma[across * size + along], luma[previous * size + along]),
            };
            gradient[across * size + along] = (here - before).abs();
        }
    }
    gradient
}

/// The median of `values` (sorted copy; 0 for an empty slice).
fn median(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

/// Measures the `cells` lines of one axis from its gradient (`[across * size + along]`).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "texture sizes are at most 2048 pixels"
)]
fn measure_axis(gradient: &[f32], size: usize, cells: u32, axis: LatticeAxis) -> Vec<LatticeLine> {
    let energy: Vec<f32> = gradient
        .chunks_exact(size)
        .map(|c| c.iter().sum())
        .collect();
    let energy_median = median(&energy).max(f32::EPSILON);
    let pixel_median = median(gradient).max(f32::EPSILON);
    let tolerance = (LATTICE_TOLERANCE * size as f32).ceil() as isize;
    (0..cells)
        .map(|index| {
            let centre = (index as usize * size / cells as usize) as isize;
            let (offset, peak) = (-tolerance..=tolerance)
                .map(|offset| (offset, energy[wrap(centre + offset, size)]))
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.abs().cmp(&a.0.abs())))
                .unwrap_or((0, 0.0));
            let at = centre + offset;
            let present = (0..size)
                .filter(|&along| {
                    (-1..=1)
                        .map(|d| gradient[wrap(at + d, size) * size + along])
                        .fold(0.0_f32, f32::max)
                        >= LATTICE_PEAK_RATIO * pixel_median
                })
                .count();
            LatticeLine {
                axis,
                index,
                offset_px: offset as i32,
                peak_ratio: peak / energy_median,
                coverage: present as f32 / size as f32,
            }
        })
        .collect()
}

/// `position` wrapped into `0..size`.
#[expect(
    clippy::cast_possible_wrap,
    reason = "texture sizes are at most 2048 pixels"
)]
fn wrap(position: isize, size: usize) -> usize {
    position.rem_euclid(size as isize) as usize
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test images are small"
)]
mod tests {
    use super::*;
    use image::Rgba;

    /// Deterministic texture detail in `[0.35, 0.45)` (test fixture only).
    fn detail(x: u32, y: u32) -> f32 {
        let h = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
        let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        0.35 + 0.1 * ((h >> 8) as f32 / (1u32 << 24) as f32)
    }

    /// A `size`² panel texture: detail everywhere, dark seam grooves two pixels wide wherever
    /// `seam(x, y)` says.
    fn panels(size: u32, seam: impl Fn(u32, u32) -> bool) -> Rgba32FImage {
        Rgba32FImage::from_fn(size, size, |x, y| {
            let v = if seam(x, y) { 0.02 } else { detail(x, y) };
            Rgba([v, v, v, 1.0])
        })
    }

    /// Whether `p` lies on the two-pixel groove of a grid line every `module` pixels.
    fn on_grid(p: u32, module: u32) -> bool {
        p % module < 2
    }

    #[test]
    fn a_uniform_panel_grid_passes() {
        let image = panels(256, |x, y| on_grid(x, 64) || on_grid(y, 64));
        let report = lattice_check(&image, 4);
        assert_eq!(report.lines.len(), 8);
        assert!(report.passes(), "{report:#?}");
    }

    #[test]
    fn mixed_panel_sizes_fail_on_partial_seams() {
        // Column line 1 (x = 64) runs only through the top half: a 2x1 panel spans it below.
        let image = panels(256, |x, y| {
            (on_grid(x, 64) && !(x / 64 == 1 && y >= 128)) || on_grid(y, 64)
        });
        let report = lattice_check(&image, 4);
        assert!(!report.passes());
        let worst = report
            .worst_line()
            .expect("a report of four cells has lines");
        assert_eq!((worst.axis, worst.index), (LatticeAxis::Column, 1));
        assert!(worst.coverage < LATTICE_MIN_COVERAGE, "{worst:?}");
    }

    #[test]
    fn a_grid_off_its_lines_fails() {
        // Seams every 64 px but shifted by 20 px (7.8 % of the size): no line within tolerance.
        let image = panels(256, |x, y| on_grid(x + 44, 64) || on_grid(y + 44, 64));
        assert!(!lattice_check(&image, 4).passes());
    }

    #[test]
    fn plain_detail_has_no_lattice() {
        let image = panels(256, |_, _| false);
        let report = lattice_check(&image, 4);
        assert!(!report.passes());
        assert!(report.lines.iter().all(|line| !line.passes()));
    }

    #[test]
    fn a_coarser_lattice_of_a_finer_grid_passes_and_a_finer_one_fails() {
        let image = panels(256, |x, y| on_grid(x, 128) || on_grid(y, 128));
        assert!(lattice_check(&image, 2).passes());
        assert!(!lattice_check(&image, 4).passes());
    }
}
