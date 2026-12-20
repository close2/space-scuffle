//! The play-scale perceptual bars of an encoded atlas, D-7′ (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, Amendment 1 §A1.2).
//!
//! # Responsibility
//! - [`ciede2000`] is the CIEDE2000 colour difference ΔE₀₀ (Sharma, Wu and Dalal 2005), and
//!   [`srgb8_to_lab`] the CIELAB value (D65) of an 8-bit sRGB colour.
//! - [`AtlasSums`] accumulates, frame by frame, D-7′'s three measures of a test chain (the
//!   decoded KTX2) against its reference chain (derived from the PNG master):
//!   - **P1:** per level `l` ∈ [`LEVELS`] and backdrop `B` ∈ [`BACKDROPS`], a histogram of
//!     ΔE₀₀ between the two composites over the *footprint* (texels where either alpha is
//!     above 0, dilated by one texel), pooled over the frames, for its 99th percentile;
//!   - **P2:** per level and backdrop, the largest 3×3 box mean of ΔE₀₀ at a footprint texel
//!     in any frame;
//!   - **P3:** on every [`CRAWL_FRAME_STRIDE`]-th frame, the sub-pixel shimmer of both chains
//!     drawn by [`super::sampler`] at [`CRAWL_SIZES`] over mid grey.
//! - [`PerceptualBars`] holds the registered bars ([`D7_PRIME_BARS`]) and lists the misses of a
//!   [`PerceptualReport`] in a fixed order. Since Amendment 2 §A2.3 they are reported as
//!   information only: nothing fails on them and nothing is tuned to them.
//! - The **change of a frame** (§A2.3's most-changed ranking): the exact 99th percentile of
//!   ΔE₀₀ over the frame's footprint at mip 0, composited over [`MID_GREY`], recorded per frame
//!   by [`AtlasSums`] ([`PerceptualReport::changes`]); [`most_changed`] ranks the frames of many
//!   atlases, at most one per atlas.
//!
//! # How it fits
//! `gpu_texture` measures every atlas of an identity while it encodes (and `check_atlas` a
//! shipped BC7 file); `encode-gpu --report` and `--owner-sheet` show the numbers to the owner,
//! whose look at the sheet is the acceptance of BC7 (Q0241 (a)).
//!
//! # Invariants
//! - Composites are formed in linear light, `C·α + (1 − α)·B`, and rounded to 8-bit sRGB
//!   before conversion to CIELAB; where both alphas are 0 both composites are the backdrop,
//!   so ΔE₀₀ is 0 outside the undilated footprint.
//! - The report does not depend on the order frames are added in, nor on how they are split
//!   between threads: histograms are integer counts, maxima break ties by the lower frame
//!   index, and shimmer is summed in frame order when the report is made.

use image::RgbaImage;
use std::collections::BTreeMap;

use super::sampler::{linear_to_srgb_unit, over, srgb_to_linear, LinearChain};

/// The mip levels D-7′ measures: 0 (512 px) to 5 (16 px), as far as a chain goes.
pub const LEVELS: usize = 6;
/// The backdrops of P1 and P2, as 8-bit sRGB grey: black, mid grey, white.
pub const BACKDROPS: [u8; 3] = [0, 128, 255];
/// The backdrop of P3 and of the play-scale sheet: mid grey.
pub const MID_GREY: u8 = 128;
/// The on-screen sizes of P3, in pixels: structure, default zoom, and the two farthest zooms
/// WP0 measured.
pub const CRAWL_SIZES: [u32; 4] = [262, 58, 37, 19];
/// The five sub-pixel phases of P3, as fractions of a screen pixel (WP0's `alias.py`).
pub const CRAWL_PHASES: [(f32, f32); 5] = [
    (0.0, 0.0),
    (0.25, 0.25),
    (0.5, 0.5),
    (0.75, 0.25),
    (0.5, 0.0),
];
/// P3 measures every this-many-th frame, from frame 0.
pub const CRAWL_FRAME_STRIDE: usize = 4;
/// Width of a P1 histogram bin in ΔE₀₀.
const BIN_WIDTH: f64 = 1.0 / 256.0;
/// Bins of a P1 histogram below its overflow bin (up to ΔE₀₀ 32).
const BINS: usize = 32 * 256;

/// The bars of D-7′.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerceptualBars {
    /// The percentile of P1, as a fraction (0.99).
    pub p1_percentile: f64,
    /// Largest P1 percentile of ΔE₀₀ (one JND, 2.3).
    pub p1_max: f64,
    /// Largest P2 3×3 box mean of ΔE₀₀ (three JND, 6.9).
    pub p2_max: f64,
    /// P3: the test chain's shimmer may be at most this factor of the reference's …
    pub p3_factor: f64,
    /// … plus this offset, on the 0–255 sRGB scale.
    pub p3_offset: f64,
}

/// The bars registered in Amendment 1 §A1.2 before the metric was computed on any shipped
/// atlas; not changed after the run.
pub const D7_PRIME_BARS: PerceptualBars = PerceptualBars {
    p1_percentile: 0.99,
    p1_max: 2.3,
    p2_max: 6.9,
    p3_factor: 1.10,
    p3_offset: 0.5,
};

/// A measure at one level and backdrop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelValue {
    /// The mip level.
    pub level: usize,
    /// The backdrop, 8-bit sRGB grey.
    pub backdrop: u8,
    /// The value (ΔE₀₀).
    pub value: f64,
    /// The frame it occurs in (P2), or 0 (P1, pooled).
    pub frame: usize,
}

/// The shimmer of both chains at one size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrawlValue {
    /// The on-screen size in pixels.
    pub size: u32,
    /// Mean shimmer of the reference chain (0–255 sRGB RMS).
    pub reference: f64,
    /// Mean shimmer of the test chain.
    pub test: f64,
}

/// D-7′'s measures of one atlas.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PerceptualReport {
    /// P1 per level and backdrop, level-major.
    pub p1: Vec<LevelValue>,
    /// P2 per level and backdrop, level-major.
    pub p2: Vec<LevelValue>,
    /// P3 per size, in [`CRAWL_SIZES`] order.
    pub p3: Vec<CrawlValue>,
    /// The change of every frame added, by frame index (see the module docs).
    pub changes: Vec<FrameChange>,
}

/// The change of one frame: the exact 99th percentile of ΔE₀₀ over its mip-0 footprint over
/// [`MID_GREY`] (Amendment 2 §A2.3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameChange {
    /// The frame (array layer) index in its atlas.
    pub frame: usize,
    /// The 99th percentile of ΔE₀₀, in ΔE₀₀ units.
    pub p99: f64,
}

/// A frame of the most-changed ranking: its atlas and change.
#[derive(Debug, Clone, PartialEq)]
pub struct RankedFrame {
    /// The atlas name.
    pub atlas: String,
    /// The frame and its change.
    pub change: FrameChange,
}

/// The percentile of the most-changed ranking (§A2.3).
pub const CHANGE_PERCENTILE: f64 = 0.99;

/// The exact `fraction` percentile of `values`: the `⌈fraction · n⌉`-th smallest (at least the
/// first); 0 for no values.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "counts are far below 2^52; the rank is a non-negative count"
)]
pub fn exact_percentile(values: &[f32], fraction: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let rank = ((fraction * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    f64::from(sorted[rank - 1])
}

/// The per-texel ΔE₀₀ of `test` against `reference` (straight sRGB RGBA8 of equal size), both
/// composited over the 8-bit grey `backdrop`, and the footprint it is pooled over (texels where
/// either alpha is above 0, dilated by one texel). ΔE₀₀ is 0 outside the undilated footprint.
#[must_use]
pub fn delta_e_over(
    reference: &RgbaImage,
    test: &RgbaImage,
    backdrop: u8,
) -> (Vec<f32>, Vec<bool>) {
    let table: [f32; 256] =
        std::array::from_fn(|i| srgb_to_linear(u8::try_from(i).unwrap_or(u8::MAX)));
    let linear = table[usize::from(backdrop)];
    let (raw, dilated) = footprint(reference, test);
    let delta = delta_e_map(
        &composite(reference, linear, &table),
        &composite(test, linear, &table),
        &raw,
    );
    (delta, dilated)
}

/// The `count` most-changed frames over `atlases` (each an atlas name and its frames' changes),
/// at most one per atlas (its largest change, the lower frame on a tie), ordered by change
/// descending, then atlas name, then frame index (§A2.3).
#[must_use]
pub fn most_changed<'a>(
    atlases: impl IntoIterator<Item = (&'a str, &'a [FrameChange])>,
    count: usize,
) -> Vec<RankedFrame> {
    let mut best: Vec<RankedFrame> = atlases
        .into_iter()
        .filter_map(|(atlas, changes)| {
            changes
                .iter()
                .copied()
                .reduce(|a, b| match b.p99.total_cmp(&a.p99) {
                    std::cmp::Ordering::Greater => b,
                    std::cmp::Ordering::Equal if b.frame < a.frame => b,
                    _ => a,
                })
                .map(|change| RankedFrame {
                    atlas: atlas.to_string(),
                    change,
                })
        })
        .collect();
    best.sort_by(|a, b| {
        b.change
            .p99
            .total_cmp(&a.change.p99)
            .then_with(|| a.atlas.cmp(&b.atlas))
            .then_with(|| a.change.frame.cmp(&b.change.frame))
    });
    best.truncate(count);
    best
}

/// A missed bar of D-7′.
#[derive(Debug, Clone, PartialEq)]
pub struct BarMiss {
    /// The bar and where, e.g. `P2 l=3 B=255` or `P3 D=58`: the `ss.fallback` value.
    pub label: String,
    /// The measured value.
    pub value: f64,
    /// The bar's limit at that place.
    pub limit: f64,
}

/// The worst place of each bar and its margin (limit − value; negative is a miss).
#[derive(Debug, Clone, PartialEq)]
pub struct WorstMargins {
    /// P1's worst label, value and margin.
    pub p1: (String, f64, f64),
    /// P2's worst label, value and margin.
    pub p2: (String, f64, f64),
    /// P3's worst label, test shimmer and margin.
    pub p3: (String, f64, f64),
}

impl PerceptualBars {
    /// The P3 limit for a reference shimmer `reference`.
    #[must_use]
    pub fn p3_limit(&self, reference: f64) -> f64 {
        self.p3_factor * reference + self.p3_offset
    }

    /// Every bar `report` misses: P1 then P2 by level and backdrop, then P3 by size.
    #[must_use]
    pub fn misses(&self, report: &PerceptualReport) -> Vec<BarMiss> {
        let level_misses = |name: &str, values: &[LevelValue], limit: f64| {
            values
                .iter()
                .filter(|v| v.value > limit)
                .map(|v| BarMiss {
                    label: format!("{name} l={} B={}", v.level, v.backdrop),
                    value: v.value,
                    limit,
                })
                .collect::<Vec<_>>()
        };
        let mut out = level_misses("P1", &report.p1, self.p1_max);
        out.extend(level_misses("P2", &report.p2, self.p2_max));
        out.extend(report.p3.iter().filter_map(|c| {
            let limit = self.p3_limit(c.reference);
            (c.test > limit).then(|| BarMiss {
                label: format!("P3 D={}", c.size),
                value: c.test,
                limit,
            })
        }));
        out
    }

    /// The worst place of each bar (the least margin; the first in order on a tie).
    #[must_use]
    pub fn worst(&self, report: &PerceptualReport) -> WorstMargins {
        let worst_level = |name: &str, values: &[LevelValue], limit: f64| {
            values
                .iter()
                .fold(None::<&LevelValue>, |best, v| match best {
                    Some(b) if b.value >= v.value => Some(b),
                    _ => Some(v),
                })
                .map_or((format!("{name} -"), 0.0, limit), |v| {
                    (
                        format!("{name} l={} B={}", v.level, v.backdrop),
                        v.value,
                        limit - v.value,
                    )
                })
        };
        let p3 = report
            .p3
            .iter()
            .map(|c| (c, self.p3_limit(c.reference) - c.test))
            .fold(None::<(&CrawlValue, f64)>, |best, (c, m)| match best {
                Some((b, bm)) if bm <= m => Some((b, bm)),
                _ => Some((c, m)),
            })
            .map_or(("P3 -".to_string(), 0.0, 0.0), |(c, m)| {
                (format!("P3 D={}", c.size), c.test, m)
            });
        WorstMargins {
            p1: worst_level("P1", &report.p1, self.p1_max),
            p2: worst_level("P2", &report.p2, self.p2_max),
            p3,
        }
    }
}

/// CIELAB (D65 white) of an 8-bit sRGB colour.
#[must_use]
pub fn srgb8_to_lab(rgb: [u8; 3]) -> [f64; 3] {
    let [red, green, blue] = rgb.map(|c| f64::from(srgb_to_linear(c)));
    let x = (0.412_456_4 * red + 0.357_576_1 * green + 0.180_437_5 * blue) / 0.950_47;
    let y = 0.212_672_9 * red + 0.715_152_2 * green + 0.072_175_0 * blue;
    let z = (0.019_333_9 * red + 0.119_192_0 * green + 0.950_304_1 * blue) / 1.088_83;
    let f = |t: f64| {
        if t > 216.0 / 24_389.0 {
            t.cbrt()
        } else {
            (24_389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// The hue angle in degrees, `[0, 360)`, of `(a, b)`; 0 for the achromatic axis.
fn hue_degrees(b: f64, a: f64) -> f64 {
    if a == 0.0 && b == 0.0 {
        return 0.0;
    }
    let h = b.atan2(a).to_degrees();
    if h < 0.0 {
        h + 360.0
    } else {
        h
    }
}

/// The CIEDE2000 colour difference ΔE₀₀ of two CIELAB colours, with `kL = kC = kH = 1`
/// (Sharma, Wu and Dalal, "The CIEDE2000 Color-Difference Formula: Implementation Notes",
/// 2005, equations 2 to 22).
#[must_use]
pub fn ciede2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let [l1, a1, b1] = lab1;
    let [l2, a2, b2] = lab2;
    let c_bar = f64::midpoint(a1.hypot(b1), a2.hypot(b2));
    let c7 = c_bar.powi(7);
    let g = 0.5 * (1.0 - (c7 / (c7 + 25.0_f64.powi(7))).sqrt());
    let (a1p, a2p) = ((1.0 + g) * a1, (1.0 + g) * a2);
    let (c1p, c2p) = (a1p.hypot(b1), a2p.hypot(b2));
    let (h1p, h2p) = (hue_degrees(b1, a1p), hue_degrees(b2, a2p));
    let delta_l = l2 - l1;
    let delta_c = c2p - c1p;
    let chroma_product = c1p * c2p;
    let delta_h_angle = if chroma_product == 0.0 {
        0.0
    } else if (h2p - h1p).abs() <= 180.0 {
        h2p - h1p
    } else if h2p - h1p > 180.0 {
        h2p - h1p - 360.0
    } else {
        h2p - h1p + 360.0
    };
    let delta_h = 2.0 * chroma_product.sqrt() * (delta_h_angle.to_radians() / 2.0).sin();
    let l_bar = f64::midpoint(l1, l2);
    let c_bar_p = f64::midpoint(c1p, c2p);
    let h_bar_p = if chroma_product == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        f64::midpoint(h1p, h2p)
    } else if h1p + h2p < 360.0 {
        (h1p + h2p + 360.0) / 2.0
    } else {
        (h1p + h2p - 360.0) / 2.0
    };
    let t = 1.0 - 0.17 * (h_bar_p - 30.0).to_radians().cos()
        + 0.24 * (2.0 * h_bar_p).to_radians().cos()
        + 0.32 * (3.0 * h_bar_p + 6.0).to_radians().cos()
        - 0.20 * (4.0 * h_bar_p - 63.0).to_radians().cos();
    let delta_theta = 30.0 * (-((h_bar_p - 275.0) / 25.0).powi(2)).exp();
    let c_bar_p7 = c_bar_p.powi(7);
    let r_c = 2.0 * (c_bar_p7 / (c_bar_p7 + 25.0_f64.powi(7))).sqrt();
    let l50 = (l_bar - 50.0).powi(2);
    let s_l = 1.0 + 0.015 * l50 / (20.0 + l50).sqrt();
    let s_c = 1.0 + 0.045 * c_bar_p;
    let s_h = 1.0 + 0.015 * c_bar_p * t;
    let r_t = -(2.0 * delta_theta).to_radians().sin() * r_c;
    let (dl, dc, dh) = (delta_l / s_l, delta_c / s_c, delta_h / s_h);
    (dl * dl + dc * dc + dh * dh + r_t * dc * dh).sqrt()
}

/// The 8-bit sRGB composite of every texel of `level` (straight sRGB RGBA8) over the grey
/// whose linear value is `backdrop`, in linear light.
fn composite(level: &RgbaImage, backdrop: f32, table: &[f32; 256]) -> Vec<[u8; 3]> {
    level
        .pixels()
        .map(|p| {
            let a = f32::from(p[3]) / 255.0;
            std::array::from_fn(|c| {
                let linear = table[usize::from(p[c])] * a + (1.0 - a) * backdrop;
                srgb_byte(linear)
            })
        })
        .collect()
}

/// Linear light as a rounded 8-bit sRGB value.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 and rounded before the cast"
)]
fn srgb_byte(linear: f32) -> u8 {
    linear_to_srgb_unit(linear).round().clamp(0.0, 255.0) as u8
}

/// Per-pixel ΔE₀₀ of two composites (0 where the bytes are equal).
fn delta_e_map(reference: &[[u8; 3]], test: &[[u8; 3]], visible: &[bool]) -> Vec<f32> {
    reference
        .iter()
        .zip(test)
        .zip(visible)
        .map(|((r, t), seen)| {
            if !seen || r == t {
                0.0
            } else {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "ΔE₀₀ is far below f32's range; the histogram bins are 1/256"
                )]
                let value = ciede2000(srgb8_to_lab(*r), srgb8_to_lab(*t)) as f32;
                value
            }
        })
        .collect()
}

/// Texels where either level has alpha above 0, and that mask dilated by one texel (3×3).
fn footprint(reference: &RgbaImage, test: &RgbaImage) -> (Vec<bool>, Vec<bool>) {
    let (w, h) = (reference.width() as usize, reference.height() as usize);
    let raw: Vec<bool> = reference
        .pixels()
        .zip(test.pixels())
        .map(|(r, t)| r[3] > 0 || t[3] > 0)
        .collect();
    let mut dilated = vec![false; raw.len()];
    for y in 0..h {
        for x in 0..w {
            if raw[y * w + x] {
                for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        dilated[ny * w + nx] = true;
                    }
                }
            }
        }
    }
    (raw, dilated)
}

/// The largest 3×3 box mean (of the in-image neighbours) of `delta` at a `mask` texel.
fn max_box_mean(delta: &[f32], mask: &[bool], width: usize) -> f64 {
    let height = delta.len() / width.max(1);
    let mut best = 0.0_f64;
    for y in 0..height {
        for x in 0..width {
            if !mask[y * width + x] {
                continue;
            }
            let (mut sum, mut count) = (0.0_f64, 0.0_f64);
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    sum += f64::from(delta[ny * width + nx]);
                    count += 1.0;
                }
            }
            best = best.max(sum / count);
        }
    }
    best
}

/// A P1 histogram of one level and backdrop.
#[derive(Debug, Clone, PartialEq)]
struct Histogram {
    bins: Vec<u64>,
    overflow: u64,
    max: f64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            bins: vec![0; BINS],
            overflow: 0,
            max: 0.0,
        }
    }
}

impl Histogram {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "the value is non-negative and below BINS · BIN_WIDTH when indexed; BINS is 8,192"
    )]
    fn add(&mut self, value: f64) {
        self.max = self.max.max(value);
        let bin = (value / BIN_WIDTH).floor();
        if bin < BINS as f64 {
            self.bins[bin as usize] += 1;
        } else {
            self.overflow += 1;
        }
    }

    fn merge(&mut self, other: &Self) {
        for (a, b) in self.bins.iter_mut().zip(&other.bins) {
            *a += b;
        }
        self.overflow += other.overflow;
        self.max = self.max.max(other.max);
    }

    /// The `fraction` percentile: the upper edge of the first bin at which the cumulative count
    /// reaches `⌈fraction · n⌉` (at most one bin, 1/256 ΔE₀₀, above the exact value), or the
    /// largest value when it lies in the overflow bin; 0 for no samples.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "counts are far below 2^52; the rank is a non-negative count"
    )]
    fn percentile(&self, fraction: f64) -> f64 {
        let total = self.bins.iter().sum::<u64>() + self.overflow;
        if total == 0 {
            return 0.0;
        }
        let rank = ((fraction * total as f64).ceil() as u64).max(1);
        let mut seen = 0;
        for (i, count) in self.bins.iter().enumerate() {
            seen += count;
            if seen >= rank {
                return ((i + 1) as f64 * BIN_WIDTH).min(self.max);
            }
        }
        self.max
    }
}

/// D-7′'s accumulated measures over the frames added (see the module docs).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AtlasSums {
    /// P1 histograms by (level, backdrop index).
    histograms: BTreeMap<(usize, usize), Histogram>,
    /// P2 maxima by (level, backdrop index): value and frame.
    box_maxima: BTreeMap<(usize, usize), (f64, usize)>,
    /// P3 shimmer by frame: per size, reference and test.
    crawl: BTreeMap<usize, Vec<(f64, f64)>>,
    /// The change of each frame (mip 0 over mid grey).
    changes: BTreeMap<usize, f64>,
}

impl AtlasSums {
    /// Adds frame `frame`: `test` (decoded chain) against `reference` (the master's chain),
    /// both straight sRGB RGBA8, level 0 first, of equal sizes.
    pub fn add_frame(&mut self, frame: usize, reference: &[RgbaImage], test: &[RgbaImage]) {
        let table: [f32; 256] =
            std::array::from_fn(|i| srgb_to_linear(u8::try_from(i).unwrap_or(u8::MAX)));
        for (level, (r, t)) in reference.iter().zip(test).take(LEVELS).enumerate() {
            let (raw, dilated) = footprint(r, t);
            for (b, backdrop) in BACKDROPS.iter().enumerate() {
                let linear = table[usize::from(*backdrop)];
                let delta = delta_e_map(
                    &composite(r, linear, &table),
                    &composite(t, linear, &table),
                    &raw,
                );
                let histogram = self.histograms.entry((level, b)).or_default();
                for (value, inside) in delta.iter().zip(&dilated) {
                    if *inside {
                        histogram.add(f64::from(*value));
                    }
                }
                if level == 0 && *backdrop == MID_GREY {
                    let pooled: Vec<f32> = delta
                        .iter()
                        .zip(&dilated)
                        .filter_map(|(value, inside)| inside.then_some(*value))
                        .collect();
                    self.changes
                        .insert(frame, exact_percentile(&pooled, CHANGE_PERCENTILE));
                }
                let boxed = max_box_mean(&delta, &dilated, r.width() as usize);
                let entry = self.box_maxima.entry((level, b)).or_insert((0.0, frame));
                if later_is_worse(entry, (boxed, frame)) {
                    *entry = (boxed, frame);
                }
            }
        }
        if frame.is_multiple_of(CRAWL_FRAME_STRIDE) {
            let (r, t) = (
                LinearChain::from_srgb(reference),
                LinearChain::from_srgb(test),
            );
            let backdrop = table[usize::from(MID_GREY)];
            let values = CRAWL_SIZES
                .iter()
                .map(|size| (shimmer(&r, *size, backdrop), shimmer(&t, *size, backdrop)))
                .collect();
            self.crawl.insert(frame, values);
        }
    }

    /// Merges the sums of other frames (from another worker).
    pub fn merge(&mut self, other: &Self) {
        for (key, histogram) in &other.histograms {
            self.histograms.entry(*key).or_default().merge(histogram);
        }
        for (key, (value, frame)) in &other.box_maxima {
            let entry = self.box_maxima.entry(*key).or_insert((*value, *frame));
            if later_is_worse(entry, (*value, *frame)) {
                *entry = (*value, *frame);
            }
        }
        self.crawl
            .extend(other.crawl.iter().map(|(k, v)| (*k, v.clone())));
        self.changes
            .extend(other.changes.iter().map(|(k, v)| (*k, *v)));
    }

    /// The report of every frame added, with P1 at `bars.p1_percentile`.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "frame counts are far below 2^52"
    )]
    pub fn report(&self, bars: &PerceptualBars) -> PerceptualReport {
        let p1 = self
            .histograms
            .iter()
            .map(|((level, b), h)| LevelValue {
                level: *level,
                backdrop: BACKDROPS[*b],
                value: h.percentile(bars.p1_percentile),
                frame: 0,
            })
            .collect();
        let p2 = self
            .box_maxima
            .iter()
            .map(|((level, b), (value, frame))| LevelValue {
                level: *level,
                backdrop: BACKDROPS[*b],
                value: *value,
                frame: *frame,
            })
            .collect();
        let frames = self.crawl.len().max(1) as f64;
        let p3 = CRAWL_SIZES
            .iter()
            .enumerate()
            .map(|(i, size)| {
                let (r, t) = self
                    .crawl
                    .values()
                    .fold((0.0, 0.0), |(r, t), v| (r + v[i].0, t + v[i].1));
                CrawlValue {
                    size: *size,
                    reference: r / frames,
                    test: t / frames,
                }
            })
            .collect();
        let changes = self
            .changes
            .iter()
            .map(|(frame, p99)| FrameChange {
                frame: *frame,
                p99: *p99,
            })
            .collect();
        PerceptualReport {
            p1,
            p2,
            p3,
            changes,
        }
    }
}

/// Whether `candidate` replaces `current` as a P2 maximum: a larger value, or an equal value in
/// an earlier frame (so the result does not depend on the order frames are added in).
fn later_is_worse(current: &(f64, usize), candidate: (f64, usize)) -> bool {
    match candidate.0.total_cmp(&current.0) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Equal => candidate.1 < current.1,
        std::cmp::Ordering::Less => false,
    }
}

/// The P3 shimmer of `chain` drawn `size` pixels wide over the linear grey `backdrop`: the mean,
/// over phases 1 to 4, of the RMS difference (0–255 sRGB, over pixels and channels) from phase 0.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "pixel counts and indices are far below 2^24"
)]
pub fn shimmer(chain: &LinearChain, size: u32, backdrop: f32) -> f64 {
    let draws: Vec<Vec<[f32; 3]>> = CRAWL_PHASES
        .iter()
        .map(|phase| draw(chain, size, *phase, backdrop))
        .collect();
    let base = &draws[0];
    let total: f64 = draws[1..]
        .iter()
        .map(|d| {
            let sum: f64 = d
                .iter()
                .zip(base)
                .flat_map(|(a, b)| (0..3).map(move |c| f64::from(a[c] - b[c]).powi(2)))
                .sum();
            (sum / (base.len() * 3) as f64).sqrt()
        })
        .sum();
    total / (draws.len() - 1) as f64
}

/// `chain` drawn `size` × `size` pixels at sub-pixel `phase` over the linear grey `backdrop`:
/// per pixel the trilinear sample at its (shifted) centre, composited, as sRGB on 0–255.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "pixel indices and sizes are far below 2^24"
)]
pub fn draw(chain: &LinearChain, size: u32, phase: (f32, f32), backdrop: f32) -> Vec<[f32; 3]> {
    let side = chain.levels.first().map_or(1, |l| l.width) as f32;
    let scale = side / size.max(1) as f32;
    let lod = chain.lod_for(size);
    let mut out = Vec::with_capacity(size as usize * size as usize);
    for y in 0..size {
        for x in 0..size {
            let u = (x as f32 + 0.5 + phase.0) * scale;
            let v = (y as f32 + 0.5 + phase.1) * scale;
            let linear = over(chain.trilinear(u, v, lod), backdrop);
            out.push(linear.map(linear_to_srgb_unit));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// Sharma, Wu and Dalal's 34 test pairs: L*a*b* of each colour and ΔE₀₀.
    #[rustfmt::skip]
    const SHARMA_PAIRS: [(f64, f64, f64, f64, f64, f64, f64); 34] = [
        (50.0000, 2.6772, -79.7751, 50.0000, 0.0000, -82.7485, 2.0425),
        (50.0000, 3.1571, -77.2803, 50.0000, 0.0000, -82.7485, 2.8615),
        (50.0000, 2.8361, -74.0200, 50.0000, 0.0000, -82.7485, 3.4412),
        (50.0000, -1.3802, -84.2814, 50.0000, 0.0000, -82.7485, 1.0000),
        (50.0000, -1.1848, -84.8006, 50.0000, 0.0000, -82.7485, 1.0000),
        (50.0000, -0.9009, -85.5211, 50.0000, 0.0000, -82.7485, 1.0000),
        (50.0000, 0.0000, 0.0000, 50.0000, -1.0000, 2.0000, 2.3669),
        (50.0000, -1.0000, 2.0000, 50.0000, 0.0000, 0.0000, 2.3669),
        (50.0000, 2.4900, -0.0010, 50.0000, -2.4900, 0.0009, 7.1792),
        (50.0000, 2.4900, -0.0010, 50.0000, -2.4900, 0.0010, 7.1792),
        (50.0000, 2.4900, -0.0010, 50.0000, -2.4900, 0.0011, 7.2195),
        (50.0000, 2.4900, -0.0010, 50.0000, -2.4900, 0.0012, 7.2195),
        (50.0000, -0.0010, 2.4900, 50.0000, 0.0009, -2.4900, 4.8045),
        (50.0000, -0.0010, 2.4900, 50.0000, 0.0010, -2.4900, 4.8045),
        (50.0000, -0.0010, 2.4900, 50.0000, 0.0011, -2.4900, 4.7461),
        (50.0000, 2.5000, 0.0000, 50.0000, 0.0000, -2.5000, 4.3065),
        (50.0000, 2.5000, 0.0000, 73.0000, 25.0000, -18.0000, 27.1492),
        (50.0000, 2.5000, 0.0000, 61.0000, -5.0000, 29.0000, 22.8977),
        (50.0000, 2.5000, 0.0000, 56.0000, -27.0000, -3.0000, 31.9030),
        (50.0000, 2.5000, 0.0000, 58.0000, 24.0000, 15.0000, 19.4535),
        (50.0000, 2.5000, 0.0000, 50.0000, 3.1736, 0.5854, 1.0000),
        (50.0000, 2.5000, 0.0000, 50.0000, 3.2972, 0.0000, 1.0000),
        (50.0000, 2.5000, 0.0000, 50.0000, 1.8634, 0.5757, 1.0000),
        (50.0000, 2.5000, 0.0000, 50.0000, 3.2592, 0.3350, 1.0000),
        (60.2574, -34.0099, 36.2677, 60.4626, -34.1751, 39.4387, 1.2644),
        (63.0109, -31.0961, -5.8663, 62.8187, -29.7946, -4.0864, 1.2630),
        (61.2901, 3.7196, -5.3901, 61.4292, 2.2480, -4.9620, 1.8731),
        (35.0831, -44.1164, 3.7933, 35.0232, -40.0716, 1.5901, 1.8645),
        (22.7233, 20.0904, -46.6940, 23.0331, 14.9730, -42.5619, 2.0373),
        (36.4612, 47.8580, 18.3852, 36.2715, 50.5065, 21.2231, 1.4146),
        (90.8027, -2.0831, 1.4410, 91.1528, -1.6435, 0.0447, 1.4441),
        (90.9257, -0.5406, -0.9208, 88.6381, -0.8985, -0.7239, 1.5381),
        (6.7747, -0.2908, -2.4247, 5.8714, -0.0985, -2.2286, 0.6377),
        (2.0776, 0.0795, -1.1350, 0.9033, -0.0636, -0.5514, 0.9082),
    ];

    #[test]
    fn ciede2000_matches_the_34_published_pairs() {
        for (i, (l1, a1, b1, l2, a2, b2, expected)) in SHARMA_PAIRS.iter().enumerate() {
            let forward = ciede2000([*l1, *a1, *b1], [*l2, *a2, *b2]);
            let backward = ciede2000([*l2, *a2, *b2], [*l1, *a1, *b1]);
            assert!(
                (forward - expected).abs() < 1e-4,
                "pair {}: {forward} vs {expected}",
                i + 1
            );
            assert!(
                (backward - expected).abs() < 1e-4,
                "pair {} reversed",
                i + 1
            );
        }
    }

    #[test]
    fn lab_of_white_black_and_grey() {
        let white = srgb8_to_lab([255, 255, 255]);
        assert!((white[0] - 100.0).abs() < 1e-3 && white[1].abs() < 1e-2 && white[2].abs() < 1e-2);
        assert_eq!(srgb8_to_lab([0, 0, 0]), [0.0, 0.0, 0.0]);
        let grey = srgb8_to_lab([128, 128, 128]);
        assert!((grey[0] - 53.585).abs() < 0.01, "{grey:?}");
    }

    fn chain_of(image: &RgbaImage) -> Vec<RgbaImage> {
        super::super::mips::mip_chain(image)
    }

    #[test]
    fn an_identical_chain_meets_every_bar_with_zero_error() {
        let frame = RgbaImage::from_fn(32, 32, |x, y| {
            Rgba([
                u8::try_from(x * 8).unwrap_or(0),
                40,
                u8::try_from(y * 8).unwrap_or(0),
                if x > 8 { 255 } else { 0 },
            ])
        });
        let chain = chain_of(&frame);
        let mut sums = AtlasSums::default();
        sums.add_frame(0, &chain, &chain);
        let report = sums.report(&D7_PRIME_BARS);
        // 32 px goes to 4 px: levels 0 to 3, three backdrops each.
        assert_eq!(report.p1.len(), 4 * 3);
        assert!(report.p1.iter().chain(&report.p2).all(|v| v.value == 0.0));
        assert!(report
            .p3
            .iter()
            .all(|c| (c.test - c.reference).abs() < 1e-9));
        assert_eq!(D7_PRIME_BARS.misses(&report), Vec::<BarMiss>::new());
    }

    #[test]
    fn a_halo_outside_the_matte_counts_and_fails_p2() {
        // The reference is transparent; the test leaks a saturated 3×3 patch.
        let reference = RgbaImage::from_pixel(16, 16, Rgba([0, 0, 0, 0]));
        let mut test = reference.clone();
        for y in 6..9 {
            for x in 6..9 {
                test.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        let mut sums = AtlasSums::default();
        sums.add_frame(3, &[reference], &[test]);
        let report = sums.report(&D7_PRIME_BARS);
        let misses = D7_PRIME_BARS.misses(&report);
        assert!(misses.iter().any(|m| m.label == "P2 l=0 B=0"), "{misses:?}");
        assert_eq!(misses[0].label, "P1 l=0 B=0");
        let p2 = report
            .p2
            .iter()
            .find(|v| v.backdrop == 255)
            .map(|v| (v.value, v.frame));
        assert!(p2.is_some_and(|(value, frame)| value > 6.9 && frame == 3));
        // Frame 3 is not a P3 frame (every 4th from 0).
        assert!(report
            .p3
            .iter()
            .all(|c| c.reference == 0.0 && c.test == 0.0));
    }

    #[test]
    fn the_percentile_is_the_upper_bin_edge_and_frames_merge_in_any_order() {
        let mut h = Histogram::default();
        for i in 0..100 {
            h.add(if i < 99 { 1.0 } else { 50.0 });
        }
        assert!((h.percentile(0.99) - (1.0 + BIN_WIDTH)).abs() < 1e-12);
        assert!((h.percentile(1.0) - 50.0).abs() < 1e-12);
        assert_eq!(Histogram::default().percentile(0.99), 0.0);
        // Two halves merged either way give the same report.
        let frames: Vec<RgbaImage> = (0..3)
            .map(|i| {
                RgbaImage::from_fn(8, 8, |x, _| {
                    Rgba([200, 30 * i, 10, if x > 2 { 255 } else { 0 }])
                })
            })
            .collect();
        let decoded: Vec<RgbaImage> = frames
            .iter()
            .map(|f| {
                RgbaImage::from_fn(8, 8, |x, y| {
                    let p = *f.get_pixel(x, y);
                    Rgba([p[0].saturating_sub(9), p[1], p[2], p[3]])
                })
            })
            .collect();
        let sums_of = |order: &[usize]| {
            let mut total = AtlasSums::default();
            for i in order {
                let mut one = AtlasSums::default();
                one.add_frame(*i, &chain_of(&frames[*i]), &chain_of(&decoded[*i]));
                total.merge(&one);
            }
            total.report(&D7_PRIME_BARS)
        };
        assert_eq!(sums_of(&[0, 1, 2]), sums_of(&[2, 0, 1]));
    }

    #[test]
    fn misses_and_worst_margins_name_the_place() {
        let report = PerceptualReport {
            p1: vec![LevelValue {
                level: 2,
                backdrop: 128,
                value: 1.0,
                frame: 0,
            }],
            p2: vec![LevelValue {
                level: 3,
                backdrop: 255,
                value: 7.5,
                frame: 4,
            }],
            p3: vec![
                CrawlValue {
                    size: 58,
                    reference: 10.0,
                    test: 11.4,
                },
                CrawlValue {
                    size: 19,
                    reference: 10.0,
                    test: 11.6,
                },
            ],
            changes: Vec::new(),
        };
        let misses: Vec<String> = D7_PRIME_BARS
            .misses(&report)
            .into_iter()
            .map(|m| m.label)
            .collect();
        assert_eq!(misses, ["P2 l=3 B=255", "P3 D=19"]);
        let worst = D7_PRIME_BARS.worst(&report);
        assert_eq!(worst.p1.0, "P1 l=2 B=128");
        assert!((worst.p1.2 - 1.3).abs() < 1e-12);
        assert_eq!(worst.p3.0, "P3 D=19");
        assert!((worst.p3.2 + 0.1).abs() < 1e-9);
    }

    #[test]
    fn the_exact_percentile_is_the_ceiling_rank() {
        assert!(exact_percentile(&[], 0.99).abs() < f64::EPSILON);
        let values: Vec<f32> = (1..=200_u16).map(f32::from).rev().collect();
        // ⌈0.99 · 200⌉ = 198.
        assert!((exact_percentile(&values, 0.99) - 198.0).abs() < f64::EPSILON);
        assert!((exact_percentile(&[3.0], 0.99) - 3.0).abs() < f64::EPSILON);
    }

    fn changes(values: &[f64]) -> Vec<FrameChange> {
        values
            .iter()
            .enumerate()
            .map(|(frame, p99)| FrameChange { frame, p99: *p99 })
            .collect()
    }

    #[test]
    fn most_changed_takes_one_frame_per_atlas_and_breaks_ties_by_name_then_frame() {
        let a = changes(&[1.0, 4.0, 4.0]);
        let b = changes(&[4.0, 2.0]);
        let c = changes(&[9.0, 0.5]);
        let d = changes(&[0.1]);
        let empty: Vec<FrameChange> = Vec::new();
        let ranked = most_changed(
            [
                ("b", b.as_slice()),
                ("a", a.as_slice()),
                ("empty", empty.as_slice()),
                ("c", c.as_slice()),
                ("d", d.as_slice()),
            ],
            3,
        );
        let got: Vec<(&str, usize)> = ranked
            .iter()
            .map(|r| (r.atlas.as_str(), r.change.frame))
            .collect();
        // c's 9.0 first; a and b tie at 4.0, so a (by name) at its lower frame 1, then b.
        assert_eq!(got, [("c", 0), ("a", 1), ("b", 0)]);
    }

    #[test]
    fn a_frame_change_is_recorded_at_mip_zero_over_mid_grey() {
        let frame = RgbaImage::from_fn(8, 8, |x, _| {
            Rgba([200, 40, 40, if x < 4 { 255 } else { 0 }])
        });
        let shifted = RgbaImage::from_fn(8, 8, |x, y| {
            let p = *frame.get_pixel(x, y);
            Rgba([p[0].saturating_sub(30), p[1], p[2], p[3]])
        });
        let mut sums = AtlasSums::default();
        sums.add_frame(
            5,
            std::slice::from_ref(&frame),
            std::slice::from_ref(&shifted),
        );
        sums.add_frame(
            6,
            std::slice::from_ref(&frame),
            std::slice::from_ref(&frame),
        );
        let report = sums.report(&D7_PRIME_BARS);
        assert_eq!(report.changes.len(), 2);
        assert_eq!(report.changes[0].frame, 5);
        let (delta, mask) = delta_e_over(&frame, &shifted, MID_GREY);
        let pooled: Vec<f32> = delta
            .iter()
            .zip(&mask)
            .filter_map(|(v, m)| m.then_some(*v))
            .collect();
        assert!(report.changes[0].p99 > 1.0);
        assert!(
            (report.changes[0].p99 - exact_percentile(&pooled, CHANGE_PERCENTILE)).abs() < 1e-12
        );
        assert!(report.changes[1].p99.abs() < f64::EPSILON);
    }
}
