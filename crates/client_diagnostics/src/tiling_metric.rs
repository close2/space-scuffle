//! Measures how visibly a terrain texture repeats in a top-down capture, and how much
//! large-scale structure the ground has (plan `2026-12-16-map-look` §6, T-1 and T-2).
//!
//! # Responsibility
//! This module owns the two image statistics the map-look plan's bars are written in:
//! - **Tiling (T-1):** the 2-D normalised autocorrelation of high-passed luminance. A texture that
//!   repeats with a world period of P units shows a strong secondary peak at a lag of P units; a
//!   texture whose repetition is broken shows none. The high-pass is the plan's M-1 filter: the
//!   luminance minus its 31-pixel box mean, keeping texture detail and dropping lighting and
//!   macro gradients.
//! - **Macro structure (T-2):** the standard deviation of the means of square blocks of raw
//!   luminance (4×4 world units in the plan). Flat, uniform ground has almost none.
//!
//! It also finds where to measure: the largest axis-aligned rectangle of map cells that share
//! one terrain kind and one plateau, so the statistic sees one material only.
//!
//! # Place in the workspace
//! A pure image-analysis module of `client_diagnostics`: it reads RGBA captures (made by
//! `terrain_preview --pose topdown`) and a [`GameMap`], and never touches the renderer. The
//! `tiling_report` binary prints its figures for the plan's evidence.
//!
//! # Coordinate spaces and units
//! - Pixels of the capture: `x` to the right, `y` down. The top-down pose draws world `+x` to the
//!   right and world `+z` (the map's cell `y`) down, the map centred in the image at
//!   [`TopDownFraming::px_per_unit`] pixels per world unit.
//! - Luminance: Rec. 709 weights on the **sRGB-encoded** channels in `[0, 1]`, as the plan's M-1
//!   script (`acf.py`) computes it, so figures compare with the plan's.
//! - Lags are reported in pixels and in world units.
//!
//! # Invariants
//! - The autocorrelation is exactly 1 at lag 0 for any non-constant input, and symmetric.
//! - A constant (or too small) region yields a typed error, never a NaN.

use image::RgbaImage;
use sim_map::grid::{GameMap, TerrainKind};

/// The plan's M-1 high-pass window: a 31-pixel box mean is subtracted from the luminance.
pub const HIGH_PASS_WINDOW_PX: u32 = 31;

/// Why a region could not be measured.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TilingMetricError {
    /// The region is smaller than the high-pass window plus the smallest lag measured.
    #[error("region of {width}x{height} px is too small to measure (needs at least {needed} px per side)")]
    RegionTooSmall {
        /// Region width in pixels.
        width: u32,
        /// Region height in pixels.
        height: u32,
        /// Smallest side the measurement needs, in pixels.
        needed: u32,
    },
    /// The high-passed region has no variance, so its autocorrelation is undefined.
    #[error("region has constant luminance after the high-pass; its autocorrelation is undefined")]
    ConstantRegion,
    /// The requested region extends past the capture.
    #[error("region x {x0}..{x1}, y {y0}..{y1} lies outside the {width}x{height} capture")]
    OutsideCapture {
        /// First column of the region.
        x0: u32,
        /// One past the last column.
        x1: u32,
        /// First row.
        y0: u32,
        /// One past the last row.
        y1: u32,
        /// Capture width in pixels.
        width: u32,
        /// Capture height in pixels.
        height: u32,
    },
    /// The lag band is empty: its smallest lag exceeds its largest.
    #[error("lag band {min_px:.1}..{max_px:.1} px is empty")]
    EmptyLagBand {
        /// Smallest lag in pixels.
        min_px: f64,
        /// Largest lag in pixels.
        max_px: f64,
    },
    /// The block size is zero or exceeds the region.
    #[error("block of {block_px} px does not fit a {width}x{height} px region")]
    BadBlock {
        /// Block side in pixels.
        block_px: u32,
        /// Region width in pixels.
        width: u32,
        /// Region height in pixels.
        height: u32,
    },
}

/// A dense row-major plane of `f64` samples (luminance or a filtered version of it).
#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    /// Width in samples.
    pub width: usize,
    /// Height in samples.
    pub height: usize,
    /// Row-major samples, `width * height` of them.
    pub data: Vec<f64>,
}

impl Plane {
    /// The sample at column `x`, row `y`.
    #[must_use]
    pub fn at(&self, x: usize, y: usize) -> f64 {
        self.data[y * self.width + x]
    }

    /// The mean of every sample (0 for an empty plane).
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "sample counts stay far below 2^52"
    )]
    pub fn mean(&self) -> f64 {
        if self.data.is_empty() {
            return 0.0;
        }
        self.data.iter().sum::<f64>() / self.data.len() as f64
    }
}

/// Luminance of an sRGB-encoded pixel: Rec. 709 weights on the encoded channels in `[0, 1]`.
#[must_use]
pub fn luminance(pixel: image::Rgba<u8>) -> f64 {
    let [r, g, b, _] = pixel.0;
    (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)) / 255.0
}

/// The luminance of the capture's pixels `x0..x1`, `y0..y1`.
///
/// # Errors
/// [`TilingMetricError::OutsideCapture`] when the region is empty or extends past the capture.
pub fn luminance_region(
    capture: &RgbaImage,
    (x0, x1): (u32, u32),
    (y0, y1): (u32, u32),
) -> Result<Plane, TilingMetricError> {
    if x0 >= x1 || y0 >= y1 || x1 > capture.width() || y1 > capture.height() {
        return Err(TilingMetricError::OutsideCapture {
            x0,
            x1,
            y0,
            y1,
            width: capture.width(),
            height: capture.height(),
        });
    }
    let mut data = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
    for y in y0..y1 {
        for x in x0..x1 {
            data.push(luminance(*capture.get_pixel(x, y)));
        }
    }
    Ok(Plane {
        width: (x1 - x0) as usize,
        height: (y1 - y0) as usize,
        data,
    })
}

/// Subtracts each sample's `window`×`window` box mean and keeps only samples whose window lies
/// wholly inside the plane (a border of `window / 2` is cropped), then removes the mean.
///
/// This is the 2-D form of the plan's M-1 filter (`acf.py` uses a 31-sample moving average along
/// each row and crops 15 samples at each end).
///
/// # Errors
/// [`TilingMetricError::RegionTooSmall`] when the plane is not larger than the window.
#[expect(
    clippy::cast_precision_loss,
    reason = "window areas stay far below 2^52"
)]
pub fn high_pass(plane: &Plane, window: u32) -> Result<Plane, TilingMetricError> {
    let window = window as usize;
    if plane.width <= window || plane.height <= window {
        return Err(too_small(plane, window + 1));
    }
    // Summed-area table with a zero first row and column.
    let sw = plane.width + 1;
    let mut sat = vec![0.0; sw * (plane.height + 1)];
    for y in 0..plane.height {
        let mut row = 0.0;
        for x in 0..plane.width {
            row += plane.at(x, y);
            sat[(y + 1) * sw + x + 1] = sat[y * sw + x + 1] + row;
        }
    }
    let half = window / 2;
    let out_w = plane.width - 2 * half;
    let out_h = plane.height - 2 * half;
    let area = (window * window) as f64;
    let mut data = Vec::with_capacity(out_w * out_h);
    for oy in 0..out_h {
        for ox in 0..out_w {
            let (x0, y0) = (ox, oy);
            let (x1, y1) = (ox + window, oy + window);
            let sum = sat[y1 * sw + x1] - sat[y0 * sw + x1] - sat[y1 * sw + x0] + sat[y0 * sw + x0];
            data.push(plane.at(ox + half, oy + half) - sum / area);
        }
    }
    let mut out = Plane {
        width: out_w,
        height: out_h,
        data,
    };
    let mean = out.mean();
    for value in &mut out.data {
        *value -= mean;
    }
    Ok(out)
}

/// The region-too-small error for `plane` needing `needed` samples per side.
#[expect(
    clippy::cast_possible_truncation,
    reason = "capture regions are at most a few thousand pixels per side"
)]
fn too_small(plane: &Plane, needed: usize) -> TilingMetricError {
    TilingMetricError::RegionTooSmall {
        width: plane.width as u32,
        height: plane.height as u32,
        needed: needed as u32,
    }
}

/// A 2-D autocorrelation over the lags `-max_dx..=max_dx` × `-max_dy..=max_dy`.
#[derive(Debug, Clone, PartialEq)]
pub struct Autocorrelation {
    /// Largest horizontal lag held, in samples.
    pub max_dx: usize,
    /// Largest vertical lag held, in samples.
    pub max_dy: usize,
    /// Row-major values, `(2 max_dx + 1) * (2 max_dy + 1)`, lag `(0, 0)` in the centre.
    pub values: Vec<f64>,
}

impl Autocorrelation {
    /// The normalised autocorrelation at lag `(dx, dy)`, both within the held range.
    #[must_use]
    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "lags are bounded by the held range, far below isize::MAX"
    )]
    pub fn at(&self, dx: isize, dy: isize) -> f64 {
        let row = (dy + self.max_dy as isize) as usize;
        let col = (dx + self.max_dx as isize) as usize;
        self.values[row * (2 * self.max_dx + 1) + col]
    }
}

/// The unbiased, normalised 2-D autocorrelation of `plane` (already high-passed and of zero
/// mean) for lags up to half its width and height.
///
/// `acf(d) = [Σ x(p) x(p + d) / N(d)] / [Σ x(p)² / N(0)]`, where `N(d)` is the number of
/// overlapping sample pairs at lag `d`. It is computed exactly through a zero-padded FFT
/// (padding to at least twice each side makes the circular correlation linear).
///
/// # Errors
/// [`TilingMetricError::ConstantRegion`] when the plane has no energy;
/// [`TilingMetricError::RegionTooSmall`] when it is smaller than 2×2.
#[expect(
    clippy::cast_precision_loss,
    reason = "sample counts stay far below 2^52"
)]
pub fn autocorrelation(plane: &Plane) -> Result<Autocorrelation, TilingMetricError> {
    if plane.width < 2 || plane.height < 2 {
        return Err(too_small(plane, 2));
    }
    let pw = (2 * plane.width).next_power_of_two();
    let ph = (2 * plane.height).next_power_of_two();
    let mut grid = vec![Complex::ZERO; pw * ph];
    for y in 0..plane.height {
        for x in 0..plane.width {
            grid[y * pw + x] = Complex::real(plane.at(x, y));
        }
    }
    fft_2d(&mut grid, pw, ph, false);
    for value in &mut grid {
        *value = Complex::real(value.norm_sqr());
    }
    fft_2d(&mut grid, pw, ph, true);

    let energy = grid[0].re / (plane.width * plane.height) as f64;
    if energy <= f64::EPSILON {
        return Err(TilingMetricError::ConstantRegion);
    }
    let max_dx = plane.width / 2;
    let max_dy = plane.height / 2;
    let mut values = Vec::with_capacity((2 * max_dx + 1) * (2 * max_dy + 1));
    for dy in 0..=2 * max_dy {
        let ly = dy.abs_diff(max_dy);
        let gy = if dy < max_dy { ph - ly } else { ly };
        for dx in 0..=2 * max_dx {
            let lx = dx.abs_diff(max_dx);
            let gx = if dx < max_dx { pw - lx } else { lx };
            let pairs = ((plane.width - lx) * (plane.height - ly)) as f64;
            values.push(grid[(gy % ph) * pw + gx % pw].re / pairs / energy);
        }
    }
    Ok(Autocorrelation {
        max_dx,
        max_dy,
        values,
    })
}

/// The highest autocorrelation within a band of lag lengths.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LagPeak {
    /// The autocorrelation at the peak.
    pub value: f64,
    /// Horizontal lag of the peak, in samples.
    pub dx: isize,
    /// Vertical lag of the peak, in samples.
    pub dy: isize,
}

impl LagPeak {
    /// The peak's lag length in samples.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "lags are a few hundred samples at most"
    )]
    pub fn length(&self) -> f64 {
        (self.dx as f64).hypot(self.dy as f64)
    }
}

/// The highest value of `acf` over every lag whose Euclidean length lies in
/// `min_px..=max_px` samples (`max_px` is clipped to the held range).
///
/// # Errors
/// [`TilingMetricError::EmptyLagBand`] when no held lag lies in the band.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "lags are a few hundred samples at most"
)]
pub fn peak_in_band(
    acf: &Autocorrelation,
    min_px: f64,
    max_px: f64,
) -> Result<LagPeak, TilingMetricError> {
    let mut best: Option<LagPeak> = None;
    let (mx, my) = (acf.max_dx as isize, acf.max_dy as isize);
    for dy in -my..=my {
        for dx in -mx..=mx {
            let length = (dx as f64).hypot(dy as f64);
            if length < min_px || length > max_px {
                continue;
            }
            let value = acf.at(dx, dy);
            if best.is_none_or(|peak| value > peak.value) {
                best = Some(LagPeak { value, dx, dy });
            }
        }
    }
    best.ok_or(TilingMetricError::EmptyLagBand { min_px, max_px })
}

/// The population standard deviation of the means of the plane's whole `block`×`block` blocks
/// (blocks start at the plane's top-left corner; a partial block at the edge is dropped).
///
/// # Errors
/// [`TilingMetricError::BadBlock`] when `block` is zero or larger than either side.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "block counts and sides stay far below 2^32"
)]
pub fn block_mean_std(plane: &Plane, block: usize) -> Result<f64, TilingMetricError> {
    if block == 0 || block > plane.width || block > plane.height {
        return Err(TilingMetricError::BadBlock {
            block_px: block as u32,
            width: plane.width as u32,
            height: plane.height as u32,
        });
    }
    let (bw, bh) = (plane.width / block, plane.height / block);
    let mut means = Vec::with_capacity(bw * bh);
    for by in 0..bh {
        for bx in 0..bw {
            let mut sum = 0.0;
            for y in by * block..(by + 1) * block {
                for x in bx * block..(bx + 1) * block {
                    sum += plane.at(x, y);
                }
            }
            means.push(sum / (block * block) as f64);
        }
    }
    let mean = means.iter().sum::<f64>() / means.len() as f64;
    let variance = means.iter().map(|m| (m - mean).powi(2)).sum::<f64>() / means.len() as f64;
    Ok(variance.sqrt())
}

/// An axis-aligned rectangle of map cells: columns `x..x + width`, rows `y..y + height`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    /// First column (map cell `x`).
    pub x: u32,
    /// First row (map cell `y`, world `z`).
    pub y: u32,
    /// Width in cells.
    pub width: u32,
    /// Height in cells.
    pub height: u32,
}

impl CellRect {
    /// The rectangle shrunk by `margin` cells on every side, if anything is left.
    #[must_use]
    pub fn inset(self, margin: u32) -> Option<Self> {
        (self.width > 2 * margin && self.height > 2 * margin).then(|| Self {
            x: self.x + margin,
            y: self.y + margin,
            width: self.width - 2 * margin,
            height: self.height - 2 * margin,
        })
    }

    /// The rectangle's area in cells.
    #[must_use]
    pub const fn area(self) -> u32 {
        self.width * self.height
    }
}

/// The largest-area rectangle of `true` cells in a row-major `width`×`height` mask whose sides
/// are both at least `min_side`, or `None` when there is none. Ties keep the first found
/// (lowest bottom row, then lowest left column).
///
/// The search runs each row as the rectangle's bottom over the column heights of `true` runs
/// ending there, and every column span `[l, r]`: `O(width² · height)`, a few million steps on
/// a 256×256 map.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "map sides are at most a few hundred cells"
)]
pub fn largest_rectangle(
    mask: &[bool],
    width: usize,
    height: usize,
    min_side: usize,
) -> Option<CellRect> {
    let mut heights = vec![0usize; width];
    let mut best: Option<CellRect> = None;
    for y in 0..height {
        for (x, run) in heights.iter_mut().enumerate() {
            *run = if mask[y * width + x] { *run + 1 } else { 0 };
        }
        for l in 0..width {
            let mut min_h = usize::MAX;
            for (r, &run) in heights.iter().enumerate().skip(l) {
                min_h = min_h.min(run);
                if min_h < min_side.max(1) {
                    break;
                }
                let w = r - l + 1;
                if w < min_side {
                    continue;
                }
                let rect = CellRect {
                    x: l as u32,
                    y: (y + 1 - min_h) as u32,
                    width: w as u32,
                    height: min_h as u32,
                };
                if best.is_none_or(|b| rect.area() > b.area()) {
                    best = Some(rect);
                }
            }
        }
    }
    best
}

/// The mask of cells that show `kind` as flat ground of one plateau: same kind, no ramp, and
/// the plateau most common among the kind's cells (so a rectangle never spans a cliff).
#[must_use]
pub fn flat_kind_mask(map: &GameMap, kind: TerrainKind) -> Vec<bool> {
    let cells = map.cells();
    let mut counts = std::collections::BTreeMap::new();
    for cell in cells
        .iter()
        .filter(|c| c.terrain_kind == kind && c.ramp.is_none())
    {
        *counts.entry(cell.cliff_level).or_insert(0usize) += 1;
    }
    let Some((&level, _)) = counts.iter().max_by_key(|(_, &n)| n) else {
        return vec![false; cells.len()];
    };
    cells
        .iter()
        .map(|c| c.terrain_kind == kind && c.ramp.is_none() && c.cliff_level == level)
        .collect()
}

/// How a top-down capture maps world units to pixels: the map is centred in the image at
/// `px_per_unit` pixels per world unit (the `terrain_preview --pose topdown` convention).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopDownFraming {
    /// Pixels per world unit (8 in the plan).
    pub px_per_unit: f64,
    /// Pixel column of world `x = 0`.
    pub origin_x: f64,
    /// Pixel row of world `z = 0`.
    pub origin_y: f64,
}

impl TopDownFraming {
    /// The framing of a `map_w`×`map_h` map centred in an `image_w`×`image_h` capture.
    #[must_use]
    pub fn centred(
        px_per_unit: f64,
        (map_w, map_h): (u32, u32),
        (image_w, image_h): (u32, u32),
    ) -> Self {
        Self {
            px_per_unit,
            origin_x: (f64::from(image_w) - f64::from(map_w) * px_per_unit) / 2.0,
            origin_y: (f64::from(image_h) - f64::from(map_h) * px_per_unit) / 2.0,
        }
    }

    /// The pixel columns and rows `(x0, x1), (y0, y1)` covering `rect`, rounded inwards.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "pixel coordinates of a capture are small and non-negative when the map fits"
    )]
    pub fn pixels(&self, rect: CellRect) -> ((u32, u32), (u32, u32)) {
        let ppu = self.px_per_unit;
        let x0 = (self.origin_x + f64::from(rect.x) * ppu).ceil().max(0.0) as u32;
        let x1 = (self.origin_x + f64::from(rect.x + rect.width) * ppu)
            .floor()
            .max(0.0) as u32;
        let y0 = (self.origin_y + f64::from(rect.y) * ppu).ceil().max(0.0) as u32;
        let y1 = (self.origin_y + f64::from(rect.y + rect.height) * ppu)
            .floor()
            .max(0.0) as u32;
        ((x0, x1), (y0, y1))
    }
}

/// The T-1 and T-2 figures of one region.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionLook {
    /// The highest autocorrelation at lags of `min_lag_units..=max_lag_units` (T-1).
    pub peak: LagPeak,
    /// The peak's lag length in world units.
    pub peak_lag_units: f64,
    /// Median of `|acf|` over the same lag band (a noise floor for reading the peak).
    pub median_abs_acf: f64,
    /// Standard deviation of the means of `block_units`-sided blocks of raw luminance (T-2).
    pub block_mean_std: f64,
}

/// The lag band and block size a region is measured with, in world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookBands {
    /// Smallest lag considered (excludes lag 0's lobe): 2 units in the plan.
    pub min_lag_units: f64,
    /// Largest lag considered: 16 units in the plan, clipped to half the region.
    pub max_lag_units: f64,
    /// Side of a T-2 block: 4 units in the plan.
    pub block_units: f64,
}

impl LookBands {
    /// The plan's bands: lags of 2 to 16 units, 4-unit blocks.
    pub const PLAN: Self = Self {
        min_lag_units: 2.0,
        max_lag_units: 16.0,
        block_units: 4.0,
    };
}

/// Measures T-1 and T-2 on the luminance `plane` of a region captured at `px_per_unit`.
///
/// # Errors
/// Any [`TilingMetricError`] of the high-pass, the autocorrelation, the lag band or the blocks.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "block sides are a few dozen pixels"
)]
pub fn measure_region(
    plane: &Plane,
    px_per_unit: f64,
    bands: LookBands,
) -> Result<RegionLook, TilingMetricError> {
    let filtered = high_pass(plane, HIGH_PASS_WINDOW_PX)?;
    let acf = autocorrelation(&filtered)?;
    let min_px = bands.min_lag_units * px_per_unit;
    let max_px = bands.max_lag_units * px_per_unit;
    let peak = peak_in_band(&acf, min_px, max_px)?;
    let mut band_values = band_abs_values(&acf, min_px, max_px);
    band_values.sort_by(f64::total_cmp);
    let median_abs_acf = band_values[band_values.len() / 2];
    let block = (bands.block_units * px_per_unit).round() as usize;
    Ok(RegionLook {
        peak,
        peak_lag_units: peak.length() / px_per_unit,
        median_abs_acf,
        block_mean_std: block_mean_std(plane, block)?,
    })
}

/// `|acf|` at every held lag whose length lies in `min_px..=max_px` (non-empty: the caller has
/// found a peak in the same band).
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "lags are a few hundred samples at most"
)]
fn band_abs_values(acf: &Autocorrelation, min_px: f64, max_px: f64) -> Vec<f64> {
    let (mx, my) = (acf.max_dx as isize, acf.max_dy as isize);
    let mut values = Vec::new();
    for dy in -my..=my {
        for dx in -mx..=mx {
            let length = (dx as f64).hypot(dy as f64);
            if (min_px..=max_px).contains(&length) {
                values.push(acf.at(dx, dy).abs());
            }
        }
    }
    values
}

/// A complex number for the FFT.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    const ZERO: Self = Self { re: 0.0, im: 0.0 };

    const fn real(re: f64) -> Self {
        Self { re, im: 0.0 }
    }

    fn mul(self, other: Self) -> Self {
        Self {
            re: self.re * other.re - self.im * other.im,
            im: self.re * other.im + self.im * other.re,
        }
    }

    fn norm_sqr(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
}

/// In-place iterative radix-2 Cooley–Tukey FFT of `data` (its length a power of two). The
/// inverse transform is scaled by `1 / n`.
#[expect(
    clippy::cast_precision_loss,
    reason = "transform lengths are at most a few thousand"
)]
fn fft(data: &mut [Complex], inverse: bool) {
    let count = data.len();
    // Bit-reversal permutation.
    let mut reversed = 0;
    for index in 1..count {
        let mut bit = count >> 1;
        while reversed & bit != 0 {
            reversed ^= bit;
            bit >>= 1;
        }
        reversed |= bit;
        if index < reversed {
            data.swap(index, reversed);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2;
    while len <= count {
        let angle = sign * std::f64::consts::TAU / len as f64;
        let half = len / 2;
        for start in (0..count).step_by(len) {
            for k in 0..half {
                let (sin, cos) = (angle * k as f64).sin_cos();
                let odd = data[start + k + half].mul(Complex { re: cos, im: sin });
                let even = data[start + k];
                data[start + k] = Complex {
                    re: even.re + odd.re,
                    im: even.im + odd.im,
                };
                data[start + k + half] = Complex {
                    re: even.re - odd.re,
                    im: even.im - odd.im,
                };
            }
        }
        len <<= 1;
    }
    if inverse {
        let scale = 1.0 / count as f64;
        for value in data {
            value.re *= scale;
            value.im *= scale;
        }
    }
}

/// 2-D FFT of a row-major `width`×`height` grid (both powers of two): rows, then columns.
fn fft_2d(grid: &mut [Complex], width: usize, height: usize, inverse: bool) {
    for row in grid.chunks_exact_mut(width) {
        fft(row, inverse);
    }
    let mut column = vec![Complex::ZERO; height];
    for x in 0..width {
        for (y, value) in column.iter_mut().enumerate() {
            *value = grid[y * width + x];
        }
        fft(&mut column, inverse);
        for (y, value) in column.iter().enumerate() {
            grid[y * width + x] = *value;
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "a failed test is a panic; test sizes and lags are small"
)]
mod tests {
    use super::*;

    /// A plane from a function of the sample position.
    fn plane_from(width: usize, height: usize, mut f: impl FnMut(usize, usize) -> f64) -> Plane {
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                data.push(f(x, y));
            }
        }
        Plane {
            width,
            height,
            data,
        }
    }

    /// Deterministic white noise in `[0, 1)` (a 64-bit LCG; test fixture only).
    fn noise_plane(width: usize, height: usize, seed: u64) -> Plane {
        let mut state = seed;
        plane_from(width, height, |_, _| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            f64::from((state >> 33) as u32) / f64::from(u32::MAX)
        })
    }

    /// A pattern that repeats every `period` samples in x and y.
    #[expect(clippy::cast_precision_loss, reason = "test sizes are small")]
    fn periodic_plane(width: usize, height: usize, period: usize) -> Plane {
        let tile = noise_plane(period, period, 7);
        plane_from(width, height, |x, y| {
            tile.at(x % period, y % period) + 0.001 * (x as f64)
        })
    }

    #[test]
    fn fft_round_trip_and_matches_a_direct_dft() {
        let input: Vec<Complex> = (0..8)
            .map(|i| Complex::real(f64::from(i * i % 5) - 1.5))
            .collect();
        let mut data = input.clone();
        fft(&mut data, false);
        for (k, value) in data.iter().enumerate() {
            let mut direct = Complex::ZERO;
            for (n, x) in input.iter().enumerate() {
                let angle = -std::f64::consts::TAU * (k * n) as f64 / 8.0;
                let term = x.mul(Complex {
                    re: angle.cos(),
                    im: angle.sin(),
                });
                direct.re += term.re;
                direct.im += term.im;
            }
            assert!((value.re - direct.re).abs() < 1e-9 && (value.im - direct.im).abs() < 1e-9);
        }
        fft(&mut data, true);
        for (a, b) in data.iter().zip(&input) {
            assert!((a.re - b.re).abs() < 1e-9 && a.im.abs() < 1e-9);
        }
    }

    #[test]
    fn autocorrelation_is_one_at_lag_zero_and_symmetric() {
        let plane = high_pass(&noise_plane(80, 70, 3), 31).expect("80x70 exceeds the window");
        let acf = autocorrelation(&plane).expect("noise has energy");
        assert!((acf.at(0, 0) - 1.0).abs() < 1e-9);
        for (dx, dy) in [(3, 1), (-5, 7), (10, -2)] {
            assert!((acf.at(dx, dy) - acf.at(-dx, -dy)).abs() < 1e-9);
        }
    }

    #[test]
    fn autocorrelation_matches_a_direct_sum() {
        let plane = noise_plane(9, 7, 11);
        let mean = plane.mean();
        let centred = plane_from(9, 7, |x, y| plane.at(x, y) - mean);
        let acf = autocorrelation(&centred).expect("noise has energy");
        let energy: f64 = centred.data.iter().map(|v| v * v).sum::<f64>() / 63.0;
        for (dx, dy) in [(1isize, 0isize), (2, 3), (-3, 1), (4, -2)] {
            let mut sum = 0.0;
            let mut pairs = 0.0;
            for y in 0..7isize {
                for x in 0..9isize {
                    let (x2, y2) = (x + dx, y + dy);
                    if (0..9).contains(&x2) && (0..7).contains(&y2) {
                        sum += centred.at(x as usize, y as usize)
                            * centred.at(x2 as usize, y2 as usize);
                        pairs += 1.0;
                    }
                }
            }
            assert!(
                (acf.at(dx, dy) - sum / pairs / energy).abs() < 1e-9,
                "lag ({dx}, {dy})"
            );
        }
    }

    #[test]
    fn a_periodic_texture_peaks_at_its_period() {
        let plane = periodic_plane(200, 200, 32);
        let look = measure_region(&plane, 8.0, LookBands::PLAN).expect("200 px is measurable");
        assert!(look.peak.value > 0.9, "peak {:?}", look.peak);
        // A periodic pattern correlates fully at every multiple of its period.
        let periods = look.peak_lag_units / 4.0;
        assert!(
            periods >= 1.0 && (periods - periods.round()).abs() < 1e-9,
            "lag {}",
            look.peak_lag_units
        );
    }

    #[test]
    fn white_noise_has_no_peak() {
        let plane = noise_plane(200, 200, 5);
        let look = measure_region(&plane, 8.0, LookBands::PLAN).expect("200 px is measurable");
        assert!(look.peak.value < 0.1, "peak {:?}", look.peak);
        assert!(look.median_abs_acf < 0.03);
    }

    #[test]
    fn high_pass_removes_a_gradient_and_crops_the_border() {
        let ramp = plane_from(64, 40, |x, y| 0.01 * x as f64 + 0.02 * y as f64);
        let filtered = high_pass(&ramp, 31).expect("64x40 exceeds the window");
        assert_eq!((filtered.width, filtered.height), (34, 10));
        assert!(filtered.data.iter().all(|v| v.abs() < 1e-9));
    }

    #[test]
    fn errors_for_small_constant_or_bad_inputs() {
        let small = noise_plane(31, 100, 1);
        assert!(matches!(
            high_pass(&small, 31),
            Err(TilingMetricError::RegionTooSmall { .. })
        ));
        let flat = plane_from(40, 40, |_, _| 0.0);
        assert_eq!(
            autocorrelation(&flat),
            Err(TilingMetricError::ConstantRegion)
        );
        let acf = autocorrelation(&noise_plane(20, 20, 2)).expect("noise has energy");
        assert!(matches!(
            peak_in_band(&acf, 50.0, 60.0),
            Err(TilingMetricError::EmptyLagBand { .. })
        ));
        assert!(matches!(
            block_mean_std(&flat, 0),
            Err(TilingMetricError::BadBlock { .. })
        ));
        assert!(matches!(
            block_mean_std(&flat, 41),
            Err(TilingMetricError::BadBlock { .. })
        ));
        let capture = RgbaImage::new(10, 10);
        assert!(matches!(
            luminance_region(&capture, (0, 11), (0, 5)),
            Err(TilingMetricError::OutsideCapture { .. })
        ));
    }

    #[test]
    fn block_mean_std_of_known_blocks() {
        // Two 4x4 blocks side by side, means 0.2 and 0.6: std 0.2.
        let plane = plane_from(8, 4, |x, _| if x < 4 { 0.2 } else { 0.6 });
        let std = block_mean_std(&plane, 4).expect("blocks fit");
        assert!((std - 0.2).abs() < 1e-12);
        let flat = plane_from(8, 8, |_, _| 0.4);
        assert!(block_mean_std(&flat, 4).expect("blocks fit").abs() < 1e-12);
    }

    #[test]
    fn largest_rectangle_finds_the_biggest_block_with_both_sides_long_enough() {
        // 8x7 mask: a 5x4 block at (2, 1), an empty row 5 and a long 8x1 strip in row 6.
        let mut mask = vec![false; 56];
        for y in 1..5 {
            for x in 2..7 {
                mask[y * 8 + x] = true;
            }
        }
        for x in 0..8 {
            mask[6 * 8 + x] = true;
        }
        let block = CellRect {
            x: 2,
            y: 1,
            width: 5,
            height: 4,
        };
        assert_eq!(largest_rectangle(&mask, 8, 7, 3), Some(block));
        assert_eq!(largest_rectangle(&mask, 8, 7, 1), Some(block));
        // Only the strip is 8 long, but it is 1 high.
        assert_eq!(largest_rectangle(&mask, 8, 7, 5), None);
        mask[5 * 8 + 2..5 * 8 + 7].fill(true);
        let taller = largest_rectangle(&mask, 8, 7, 3).expect("the block grew");
        assert_eq!(
            taller,
            CellRect {
                x: 2,
                y: 1,
                width: 5,
                height: 6
            }
        );
    }

    #[test]
    fn framing_centres_the_map_and_insets_round_inwards() {
        let framing = TopDownFraming::centred(8.0, (64, 64), (1600, 900));
        assert_eq!((framing.origin_x, framing.origin_y), (544.0, 194.0));
        let rect = CellRect {
            x: 2,
            y: 3,
            width: 10,
            height: 12,
        };
        assert_eq!(framing.pixels(rect), ((560, 640), (218, 314)));
        assert_eq!(
            rect.inset(1),
            Some(CellRect {
                x: 3,
                y: 4,
                width: 8,
                height: 10
            })
        );
        assert_eq!(rect.inset(5), None);
    }

    #[test]
    fn luminance_uses_rec709_on_encoded_values() {
        assert!((luminance(image::Rgba([255, 255, 255, 255])) - 1.0).abs() < 1e-12);
        assert!((luminance(image::Rgba([0, 255, 0, 255])) - 0.7152).abs() < 1e-12);
    }
}
