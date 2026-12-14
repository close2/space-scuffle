//! The measured import checks P-3, P-5 to P-7 and P-9 of a plate set (plan
//! `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, D-4; P-5 and P-6 as re-specified by
//! Amendment 3 §A3.6, WP-Q; P-9 added by Amendment 5, the S-P3 remedy, and changed by Amendments
//! 6 and 8; P-5's implied-alpha condition added by Amendment 8).
//!
//! # Responsibility
//! - [`NoiseAccumulator`] collects the OKLab distances of the transparent border-band pixels to
//!   the fitted backdrop and turns them into the clip's [`NoiseFloor`].
//! - [`CheckAccumulator`] then measures, frame by frame and with that floor known:
//!   - **P-5, cut subject:** the share of the subject's neighbourhood (the silhouette dilated by
//!     `cut_reach_px`) that is transparent, far from the backdrop, and whose colour implies at
//!     least the silhouette's alpha against the nearest silhouette pixel; the worst frame counts.
//!     The last condition (Amendment 8) tells a cut, whose transparent pixels carry the
//!     subject's own contrast, from the faint fringe a correct matte drops around a kept spark
//!     or glow, whose pixels carry a small part of it.
//!   - **P-6, stray veil:** kept pixels with no colour evidence (within the backdrop's noise),
//!     outside the excuse zone (the silhouette and every evidenced kept pixel, dilated by
//!     `evidence_reach_px`), grouped into 8-connected components; the heaviest component of
//!     any frame counts, by summed alpha in ppm of the frame's area.
//!   - **P-7:** each frame's opaque share.
//!   - **P-9, persistent core hole:** the longest run of frames through which an enclosed
//!     hole of at least `min_core_hole_px` pixels stays open inside the subject's core (the
//!     opaque pixels of frame 0 eroded by `core_erode_px`), judged on the alpha's shape and on
//!     the source only to excuse backdrop a moving part reveals; see [`core_hole`].
//!   - The figures P-5 and P-6 had before WP-Q, whole-clip shares, kept as recorded
//!     diagnostics (`far_transparent_ppm`, `kept_backdrop_ppm`) and never refused.
//! - [`PlatesChecks`] holds the integer figures provenance keeps, and
//!   [`PlatesChecks::verdict`] compares them with the limits of `media_style.ron`.
//!
//! # How it fits
//! [`super::measure_plates`] feeds every source frame, not only the kept ones, after the
//! backdrop fit is smoothed: one decode pass for the noise floor, one for the figures.
//!
//! # Invariants
//! - Distances are binned at 1/10000 of an OKLab unit, so the noise floor, the thresholds and
//!   every figure come from integer counts and print the same on every host.
//! - Dilations are squares of side `2·r + 1` (Chebyshev distance `r`), by separable running
//!   counts.
//! - Components are labelled by a union-find in scan order. Membership does not depend on the
//!   order (connectivity is symmetric), weights are integer sums, and ties between equally
//!   heavy components go to the first in scan order, so the figures are deterministic.
//! - Border contact neither excuses nor condemns: a component at the frame edge is weighed
//!   like any other.

use super::backdrop::{Backdrop, MAD_TO_SIGMA};
use super::{PlatesError, PlatesSpec};
use crate::canonical_decode::colour::{oklab_distance, oklab_from_linear, srgb_to_linear};
use serde::{Deserialize, Serialize};
use std::fmt;

pub mod core_hole;

pub use core_hole::{CoreFrame, CoreHole, CoreHoleTracker};

/// Histogram bins per OKLab unit.
pub const BINS_PER_UNIT: u32 = 10_000;

/// Number of bins: distances of 1 and beyond share the last.
const BIN_COUNT: usize = BINS_PER_UNIT as usize + 1;

/// Parts per million, the unit of the recorded shares.
const PPM: u64 = 1_000_000;

/// The largest alpha, the weight of one fully kept pixel.
const FULL_ALPHA: u64 = 255;

/// A rectangle of one source frame: the frame index and inclusive pixel bounds in the clip's
/// own frame (x to the right, y down from the top-left pixel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameRegion {
    /// The source frame, from 0.
    pub frame: u32,
    /// Leftmost column.
    pub x_min: u32,
    /// Topmost row.
    pub y_min: u32,
    /// Rightmost column.
    pub x_max: u32,
    /// Bottom row.
    pub y_max: u32,
}

impl fmt::Display for FrameRegion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "frame {}, x {}..={}, y {}..={}",
            self.frame, self.x_min, self.x_max, self.y_min, self.y_max
        )
    }
}

/// The bounding box of a set of pixels, grown one pixel at a time.
#[derive(Debug, Clone, Copy, Default)]
struct Bounds(Option<[u32; 4]>);

impl Bounds {
    /// Grows the box to hold pixel `(x, y)`.
    fn include(&mut self, x: u32, y: u32) {
        self.0 = Some(match self.0 {
            None => [x, y, x, y],
            Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
        });
    }

    /// The box as a region of `frame`, if any pixel was included.
    fn region(self, frame: u32) -> Option<FrameRegion> {
        self.0.map(|[x_min, y_min, x_max, y_max]| FrameRegion {
            frame,
            x_min,
            y_min,
            x_max,
            y_max,
        })
    }
}

/// The figures of P-3, P-5 to P-7 and P-9 for one plate set, as provenance records them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatesChecks {
    /// P-3: the largest channel difference between the baker's backdrop and the tool's, in
    /// sRGB steps.
    pub backdrop_delta_srgb8: u32,
    /// The baker's noise floor: median + `noise_k`·σ of the band's OKLab distances, in
    /// thousandths.
    pub noise_milli: u32,
    /// P-5, cut subject: in the worst frame, the share of the subject's neighbourhood that is
    /// transparent but farther than `max(noise·k_far, far_min)` from the backdrop, and whose
    /// colour implies at least the silhouette's alpha against the nearest silhouette pixel
    /// (Amendment 8), ppm of the neighbourhood's pixels.
    pub cut_subject_ppm: u32,
    /// Where P-5's worst frame has those pixels (their bounding box); `None` when it has none.
    pub cut_subject_region: Option<FrameRegion>,
    /// P-6, stray veil: the summed alpha of the heaviest component of unexplained kept pixels
    /// outside the excuse zone, in any frame, in pixel-equivalents per million pixels of the
    /// frame.
    pub stray_veil_ppm: u32,
    /// The bounding box of that component; `None` when no frame has one.
    pub stray_veil_region: Option<FrameRegion>,
    /// Diagnostic (P-5 before WP-Q, recorded, not refused): the whole clip's share of
    /// transparent pixels that are far from the backdrop, ppm of the transparent pixels.
    pub far_transparent_ppm: u32,
    /// Diagnostic (P-6 before WP-Q, recorded, not refused): the whole clip's share of kept
    /// pixels outside the silhouette dilated by `haze_reach_px` that lie within the backdrop's
    /// noise, ppm of the kept pixels.
    pub kept_backdrop_ppm: u32,
    /// P-7: the smallest per-frame opaque share, per mille.
    pub coverage_min_permille: u32,
    /// P-7: the largest per-frame opaque share, per mille.
    pub coverage_max_permille: u32,
    /// P-9: the longest run of frames through which an enclosed hole of at least
    /// `min_core_hole_px` pixels stayed open inside the subject's core, and where; `None`
    /// when no frame had one.
    pub core_hole: Option<CoreHole>,
}

/// The bin of OKLab distance `d`.
pub(super) fn bin(d: f32) -> usize {
    // `as` saturates and maps NaN to 0, the same on every host.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let index = (f64::from(d) * f64::from(BINS_PER_UNIT) + 0.5) as usize;
    index.min(BIN_COUNT - 1)
}

/// The OKLab distance of decoded pixel `index` (at `(x, y)`) to the backdrop, binned.
fn pixel_bin(rgb: &[u8], index: usize, (x, y): (u32, u32), backdrop: &Backdrop) -> usize {
    let decoded = [rgb[3 * index], rgb[3 * index + 1], rgb[3 * index + 2]];
    let surface = backdrop.at(x, y).map(|v| {
        #[allow(clippy::cast_possible_truncation)]
        let narrowed = v as f32;
        narrowed
    });
    bin(oklab_distance(
        oklab_from_linear(decoded.map(srgb_to_linear)),
        oklab_from_linear(surface),
    ))
}

/// `mask` dilated by a square of radius `radius` (Chebyshev distance), by separable running
/// counts; `mask` holds `width·height` pixels in row order.
#[must_use]
pub fn dilate(mask: &[bool], (width, height): (u32, u32), radius: u32) -> Vec<bool> {
    let (w, h, r) = (width as usize, height as usize, radius as usize);
    let mut horizontal = vec![false; w * h];
    let mut prefix = vec![0_u32; w.max(h) + 1];
    for y in 0..h {
        for x in 0..w {
            prefix[x + 1] = prefix[x] + u32::from(mask[y * w + x]);
        }
        for x in 0..w {
            let (lo, hi) = (x.saturating_sub(r), (x + r + 1).min(w));
            horizontal[y * w + x] = prefix[hi] > prefix[lo];
        }
    }
    let mut out = vec![false; w * h];
    for x in 0..w {
        for y in 0..h {
            prefix[y + 1] = prefix[y] + u32::from(horizontal[y * w + x]);
        }
        for y in 0..h {
            let (lo, hi) = (y.saturating_sub(r), (y + r + 1).min(h));
            out[y * w + x] = prefix[hi] > prefix[lo];
        }
    }
    out
}

/// The silhouette of `alpha` (alpha ≥ `threshold`) dilated by a square of radius `radius`.
#[must_use]
pub fn dilated_silhouette(alpha: &[u8], size: (u32, u32), threshold: u8, radius: u32) -> Vec<bool> {
    let mask: Vec<bool> = alpha.iter().map(|a| *a >= threshold).collect();
    dilate(&mask, size, radius)
}

/// One 8-connected component of a mask: its summed alpha and its bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Component {
    /// The sum of its pixels' alpha (255 per fully kept pixel).
    pub alpha_sum: u64,
    /// Its bounding box, as `[x_min, y_min, x_max, y_max]`, inclusive.
    pub bounds: [u32; 4],
}

/// The root of `label` in the union-find forest `parent`, halving the path on the way.
fn find(parent: &mut [u32], mut label: u32) -> u32 {
    while parent[label as usize] != label {
        let grand = parent[parent[label as usize] as usize];
        parent[label as usize] = grand;
        label = grand;
    }
    label
}

/// Joins the sets of `a` and `b` under the smaller root; returns that root.
fn union(parent: &mut [u32], a: u32, b: u32) -> u32 {
    let (ra, rb) = (find(parent, a), find(parent, b));
    let (low, high) = (ra.min(rb), ra.max(rb));
    parent[high as usize] = low;
    low
}

/// The 8-connected components of `mask` (`width` pixels per row): each pixel's component
/// number, 0 outside the mask and 1, 2, … in the scan order of each component's first pixel,
/// and the number of components.
///
/// Labelling is one scan with a union-find over the already-visited neighbours (west,
/// north-west, north, north-east), then one pass that numbers the roots.
#[must_use]
pub fn label_components(mask: &[bool], width: u32) -> (Vec<u32>, usize) {
    let w = width as usize;
    let mut labels = vec![0_u32; mask.len()];
    // Label 0 means "no component"; parent[0] is never used.
    let mut parent: Vec<u32> = vec![0];
    for index in (0..mask.len()).filter(|i| mask[*i]) {
        let (x, y) = (index % w, index / w);
        let mut label = 0;
        let west = (x > 0).then(|| index - 1);
        let north = (y > 0).then(|| {
            [
                (x > 0).then(|| index - w - 1),
                Some(index - w),
                (x + 1 < w).then(|| index - w + 1),
            ]
        });
        for neighbour in std::iter::once(west)
            .chain(north.into_iter().flatten())
            .flatten()
        {
            let other = labels[neighbour];
            if other != 0 {
                label = if label == 0 {
                    find(&mut parent, other)
                } else {
                    union(&mut parent, label, other)
                };
            }
        }
        if label == 0 {
            label = u32::try_from(parent.len()).unwrap_or(u32::MAX);
            parent.push(label);
        }
        labels[index] = label;
    }
    // A root is the smallest label of its set, and labels are handed out in scan order, so
    // numbering the roots in label order numbers the components in scan order.
    let mut number = vec![0_u32; parent.len()];
    let mut count = 0_u32;
    for (label, slot) in number.iter_mut().enumerate().skip(1) {
        let root = find(&mut parent, u32::try_from(label).unwrap_or(u32::MAX)) as usize;
        if root == label {
            count += 1;
            *slot = count;
        }
    }
    for label in labels.iter_mut().filter(|l| **l != 0) {
        *label = number[find(&mut parent, *label) as usize];
    }
    (labels, count as usize)
}

/// The heaviest 8-connected component of `mask`, weighted by `alpha`; on equal weights the
/// first in scan order. `None` when the mask is empty.
#[must_use]
pub fn heaviest_component(
    mask: &[bool],
    alpha: &[u8],
    (width, _): (u32, u32),
) -> Option<Component> {
    let w = width as usize;
    let (labels, count) = label_components(mask, width);
    let mut weights = vec![0_u64; count + 1];
    let mut bounds = vec![Bounds::default(); count + 1];
    for (index, label) in labels.iter().enumerate().filter(|(_, l)| **l != 0) {
        let label = *label as usize;
        weights[label] += u64::from(alpha[index]);
        let (x, y) = (index % w, index / w);
        bounds[label].include(
            u32::try_from(x).unwrap_or(u32::MAX),
            u32::try_from(y).unwrap_or(u32::MAX),
        );
    }
    let mut best: Option<Component> = None;
    for (label, weight) in weights.iter().enumerate().skip(1) {
        let Some(box_) = bounds[label].0 else {
            continue;
        };
        if best.is_none_or(|b| *weight > b.alpha_sum) {
            best = Some(Component {
                alpha_sum: *weight,
                bounds: box_,
            });
        }
    }
    best
}

/// The clip's noise floor and the thresholds derived from it, in bins of 1/[`BINS_PER_UNIT`]
/// OKLab units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoiseFloor {
    /// A pixel within this distance of the backdrop carries no colour evidence:
    /// `median + noise_k·σ` of the band's distances.
    pub noise_bin: usize,
    /// A transparent pixel farther than this is far from the backdrop:
    /// `max(noise·k_far, far_min)`.
    pub far_bin: usize,
}

/// Running counts of the band's distances over the frames of one clip (the noise floor).
#[derive(Debug, Clone)]
pub struct NoiseAccumulator {
    band: Vec<u64>,
}

impl Default for NoiseAccumulator {
    fn default() -> Self {
        Self {
            band: vec![0; BIN_COUNT],
        }
    }
}

impl NoiseAccumulator {
    /// Adds the transparent pixels of one frame's border band (every `band_stride`-th pixel
    /// along each axis within `border_px` of an edge): its decoded `rgb`, its plate `alpha` and
    /// its smoothed `backdrop`.
    pub fn add_frame(&mut self, rgb: &[u8], alpha: &[u8], backdrop: &Backdrop, spec: &PlatesSpec) {
        let (width, height) = (backdrop.width, backdrop.height);
        let border = spec.border_px.min(width / 2).min(height / 2);
        let stride = spec.band_stride.max(1);
        for y in (0..height).step_by(stride as usize) {
            for x in (0..width).step_by(stride as usize) {
                let in_band =
                    x < border || x >= width - border || y < border || y >= height - border;
                let index = y as usize * width as usize + x as usize;
                if in_band && alpha[index] == 0 {
                    self.band[pixel_bin(rgb, index, (x, y), backdrop)] += 1;
                }
            }
        }
    }

    /// The noise floor and the far threshold.
    ///
    /// # Errors
    /// [`PlatesError::BackdropFit`] when no band pixel was transparent in any frame.
    pub fn finish(&self, spec: &PlatesSpec) -> Result<NoiseFloor, PlatesError> {
        let band_total: u64 = self.band.iter().sum();
        if band_total == 0 {
            return Err(PlatesError::BackdropFit {
                frame: 0,
                reason: "no transparent band pixel in any frame".into(),
            });
        }
        let median = quantile_bin(&self.band, band_total);
        let mut deviations = vec![0_u64; BIN_COUNT];
        for (index, count) in self.band.iter().enumerate() {
            deviations[index.abs_diff(median)] += count;
        }
        let mad = quantile_bin(&deviations, band_total);
        let noise_bins = bins_f64(median) + f64::from(spec.noise_k) * MAD_TO_SIGMA * bins_f64(mad);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let noise_bin = (noise_bins + 0.5) as usize;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let far_bin = (noise_bins * f64::from(spec.k_far))
            .max(f64::from(spec.far_min) * f64::from(BINS_PER_UNIT))
            .round_ties_even() as usize;
        Ok(NoiseFloor { noise_bin, far_bin })
    }
}

/// The worst frame of one figure so far: its value and where.
#[derive(Debug, Clone, Copy, Default)]
struct Worst {
    ppm: u32,
    region: Option<FrameRegion>,
}

impl Worst {
    /// Keeps `ppm` at `region` if it is larger than the worst so far, or if it is the first
    /// frame with any such pixel (earlier frames win ties). A frame without one changes
    /// nothing.
    fn offer(&mut self, ppm: u32, region: Option<FrameRegion>) {
        if region.is_some() && (self.region.is_none() || ppm > self.ppm) {
            *self = Self { ppm, region };
        }
    }
}

/// Running counts of the checks over the frames of one clip, given its [`NoiseFloor`].
#[derive(Debug, Clone)]
pub struct CheckAccumulator {
    floor: NoiseFloor,
    transparent: Vec<u64>,
    transparent_total: u64,
    far_transparent: u64,
    kept_total: u64,
    kept_backdrop: u64,
    cut_subject: Worst,
    stray_veil: Worst,
    coverage_permille: Vec<u32>,
    core_hole: CoreHoleTracker,
}

/// A distance not measured: the pixel is in the silhouette, where no check needs it.
pub(super) const NOT_MEASURED: u16 = u16::MAX;

/// One source frame as P-5 reads it. Every slice holds `width·height` pixels in row order.
struct FrameInput<'a> {
    /// The canonical decode, 8-bit sRGB, 3 bytes per pixel.
    rgb: &'a [u8],
    /// The plate's alpha.
    alpha: &'a [u8],
    /// The binned distances to the backdrop below the silhouette ([`NOT_MEASURED`] in it).
    bins: &'a [u16],
    /// Alpha ≥ `silhouette_alpha`.
    silhouette: &'a [bool],
    /// The frame's smoothed backdrop, which also gives the frame's size.
    backdrop: &'a Backdrop,
}

/// The silhouette pixel nearest to `(x, y)` within its `(2·reach + 1)²` window, by squared
/// Euclidean distance `dx² + dy²`; on equal distances the first in row-major order of the
/// window (the smaller `dy`, then the smaller `dx`). `None` when the window holds none.
///
/// Searches Chebyshev rings `d = 1..=reach` outwards. Once the first silhouette pixel turns up
/// at ring `d0`, every pixel at Euclidean distance `d0·√2` or less lies within ring
/// `⌈d0·√2⌉`, the smallest `d` with `d² ≥ 2·d0²`, so the search stops there (or at `reach`).
fn nearest_silhouette(
    silhouette: &[bool],
    (width, height): (u32, u32),
    (column, row): (u32, u32),
    reach: u32,
) -> Option<usize> {
    let (width, height) = (i64::from(width), i64::from(height));
    let (column, row) = (i64::from(column), i64::from(row));
    // The best so far as (dx² + dy², dy, dx): the tuple order is the documented tie-break.
    let mut best: Option<(i64, i64, i64)> = None;
    let mut last_ring = i64::from(reach);
    let mut found = false;
    let mut ring = 1;
    while ring <= last_ring {
        for dy in -ring..=ring {
            let y = row + dy;
            if y < 0 || y >= height {
                continue;
            }
            // Inner rows of the ring hold only its left and right pixels.
            let step = if dy.abs() == ring { 1 } else { 2 * ring };
            for dx in (-ring..=ring).step_by(usize::try_from(step).unwrap_or(1)) {
                let x = column + dx;
                if x < 0 || x >= width {
                    continue;
                }
                let index = usize::try_from(y * width + x).unwrap_or(usize::MAX);
                if !silhouette.get(index).copied().unwrap_or(false) {
                    continue;
                }
                let key = (dx * dx + dy * dy, dy, dx);
                if best.is_none_or(|held| key < held) {
                    best = Some(key);
                }
            }
        }
        if best.is_some() && !found {
            // The first ring with a silhouette pixel, d0: search on through ⌈d0·√2⌉.
            found = true;
            let mut stop = ring;
            while stop * stop < 2 * ring * ring {
                stop += 1;
            }
            last_ring = stop.min(i64::from(reach));
        }
        ring += 1;
    }
    best.and_then(|(_, dy, dx)| usize::try_from((row + dy) * width + column + dx).ok())
}

impl CheckAccumulator {
    /// An empty accumulator for a clip whose noise floor is `floor`.
    #[must_use]
    pub fn new(floor: NoiseFloor) -> Self {
        Self {
            floor,
            transparent: vec![0; BIN_COUNT],
            transparent_total: 0,
            far_transparent: 0,
            kept_total: 0,
            kept_backdrop: 0,
            cut_subject: Worst::default(),
            stray_veil: Worst::default(),
            coverage_permille: Vec::new(),
            core_hole: CoreHoleTracker::default(),
        }
    }

    /// Adds source frame `frame`: its decoded `rgb`, its plate `alpha` and its smoothed
    /// `backdrop`. Frames arrive in order from frame 0, which defines P-9's core.
    pub fn add_frame(
        &mut self,
        frame: usize,
        rgb: &[u8],
        alpha: &[u8],
        backdrop: &Backdrop,
        spec: &PlatesSpec,
    ) {
        let size = (backdrop.width, backdrop.height);
        let frame = u32::try_from(frame).unwrap_or(u32::MAX);
        let bins = self.measure_distances(rgb, alpha, backdrop, spec);
        let silhouette: Vec<bool> = alpha.iter().map(|a| *a >= spec.silhouette_alpha).collect();
        let opaque: Vec<bool> = alpha.iter().map(|a| *a >= spec.opaque_alpha).collect();
        self.add_diagnostics(alpha, &bins, &silhouette, size, spec);
        let frame_in = FrameInput {
            rgb,
            alpha,
            bins: &bins,
            silhouette: &silhouette,
            backdrop,
        };
        let (ppm, region) = self.cut_subject(frame, &frame_in, spec);
        self.cut_subject.offer(ppm, region);
        let (ppm, region) = self.stray_veil(frame, alpha, &bins, &silhouette, size, spec);
        self.stray_veil.offer(ppm, region);
        self.core_hole.add_frame(
            &CoreFrame {
                index: frame,
                size,
                silhouette: &silhouette,
                opaque: &opaque,
                rgb,
                backdrop_bins: &bins,
                far_bin: self.floor.far_bin,
            },
            spec,
        );
        let opaque = opaque.iter().filter(|o| **o).count() as u64;
        let total = alpha.len().max(1) as u64;
        self.coverage_permille
            .push(u32::try_from(opaque * 1000 / total).unwrap_or(u32::MAX));
    }

    /// The binned distance of every pixel below the silhouette's alpha; [`NOT_MEASURED`] for
    /// the silhouette. Also adds the transparent pixels to the clip's histogram.
    fn measure_distances(
        &mut self,
        rgb: &[u8],
        alpha: &[u8],
        backdrop: &Backdrop,
        spec: &PlatesSpec,
    ) -> Vec<u16> {
        let width = backdrop.width as usize;
        let mut bins = vec![NOT_MEASURED; alpha.len()];
        for (index, &a) in alpha.iter().enumerate() {
            if a >= spec.silhouette_alpha {
                continue;
            }
            let x = u32::try_from(index % width).unwrap_or(u32::MAX);
            let y = u32::try_from(index / width).unwrap_or(u32::MAX);
            let b = pixel_bin(rgb, index, (x, y), backdrop);
            if a == 0 {
                self.transparent[b] += 1;
            }
            // A bin is at most BINS_PER_UNIT (10 000), below NOT_MEASURED.
            bins[index] = u16::try_from(b).unwrap_or(NOT_MEASURED - 1);
        }
        bins
    }

    /// The whole-clip figures of P-5 and P-6 before WP-Q, kept as diagnostics.
    fn add_diagnostics(
        &mut self,
        alpha: &[u8],
        bins: &[u16],
        silhouette: &[bool],
        size: (u32, u32),
        spec: &PlatesSpec,
    ) {
        let haze = dilate(silhouette, size, spec.haze_reach_px);
        for (index, &a) in alpha.iter().enumerate() {
            let b = usize::from(bins[index]);
            if a == 0 {
                self.transparent_total += 1;
                self.far_transparent += u64::from(b > self.floor.far_bin);
            } else {
                self.kept_total += 1;
                self.kept_backdrop += u64::from(!haze[index] && b <= self.floor.noise_bin);
            }
        }
    }

    /// P-5 of one frame: the share of the subject's neighbourhood that is cut, ppm, and the cut
    /// pixels' bounding box.
    ///
    /// A neighbourhood pixel is cut when its alpha is 0, its binned distance `b` to the
    /// backdrop exceeds `far_bin`, and `b·255 ≥ silhouette_alpha·s`, where `s` is the binned
    /// distance to the backdrop of the nearest silhouette pixel ([`nearest_silhouette`]). Read
    /// as compositing, the pixel's colour then implies an alpha of at least the silhouette's
    /// against the subject beside it: a cut pixel carries the subject's own contrast and
    /// implies about 1, while the faint fringe a correct matte drops around a kept spark,
    /// ring or glow carries a fifth of it or so and is not counted (plan Amendment 8, §A8.2).
    /// The condition only removes pixels, so no figure grows against Amendment 3's rule.
    fn cut_subject(
        &self,
        frame: u32,
        input: &FrameInput<'_>,
        spec: &PlatesSpec,
    ) -> (u32, Option<FrameRegion>) {
        let size = (input.backdrop.width, input.backdrop.height);
        let neighbourhood = dilate(input.silhouette, size, spec.cut_reach_px);
        let width = size.0 as usize;
        let (mut pixels, mut cut) = (0_u64, 0_u64);
        let mut bounds = Bounds::default();
        for (index, inside) in neighbourhood.iter().enumerate() {
            if !inside {
                continue;
            }
            pixels += 1;
            let b = input.bins[index];
            if input.alpha[index] != 0 || usize::from(b) <= self.floor.far_bin {
                continue;
            }
            let xy = (
                u32::try_from(index % width).unwrap_or(u32::MAX),
                u32::try_from(index / width).unwrap_or(u32::MAX),
            );
            let implies_silhouette =
                nearest_silhouette(input.silhouette, size, xy, spec.cut_reach_px).is_some_and(
                    |nearest| {
                        let at = (
                            u32::try_from(nearest % width).unwrap_or(u32::MAX),
                            u32::try_from(nearest / width).unwrap_or(u32::MAX),
                        );
                        let s = u64::try_from(pixel_bin(input.rgb, nearest, at, input.backdrop))
                            .unwrap_or(u64::MAX);
                        u64::from(b) * FULL_ALPHA
                            >= u64::from(spec.silhouette_alpha).saturating_mul(s)
                    },
                );
            if implies_silhouette {
                cut += 1;
                bounds.include(xy.0, xy.1);
            }
        }
        let ppm = u32::try_from(cut * PPM / pixels.max(1)).unwrap_or(u32::MAX);
        (ppm, bounds.region(frame))
    }

    /// P-6 of one frame: the heaviest component of unexplained kept pixels outside the excuse
    /// zone, as summed alpha in ppm of the frame's area, and its bounding box.
    fn stray_veil(
        &self,
        frame: u32,
        alpha: &[u8],
        bins: &[u16],
        silhouette: &[bool],
        size: (u32, u32),
        spec: &PlatesSpec,
    ) -> (u32, Option<FrameRegion>) {
        let noise = self.floor.noise_bin;
        let explained: Vec<bool> = alpha
            .iter()
            .zip(bins)
            .zip(silhouette)
            .map(|((a, b), s)| *s || (*a > 0 && usize::from(*b) > noise))
            .collect();
        let zone = dilate(&explained, size, spec.evidence_reach_px);
        let stray: Vec<bool> = alpha
            .iter()
            .zip(&zone)
            .map(|(a, excused)| *a > 0 && !excused)
            .collect();
        let Some(component) = heaviest_component(&stray, alpha, size) else {
            return (0, None);
        };
        let area = u64::from(size.0) * u64::from(size.1);
        let ppm = component.alpha_sum * PPM / (FULL_ALPHA * area.max(1));
        let [x_min, y_min, x_max, y_max] = component.bounds;
        let region = FrameRegion {
            frame,
            x_min,
            y_min,
            x_max,
            y_max,
        };
        (u32::try_from(ppm).unwrap_or(u32::MAX), Some(region))
    }

    /// The figures, given the noise floor, the tool's backdrop and the baker's mean centre
    /// backdrop (sRGB).
    #[must_use]
    pub fn finish(&self, tool_srgb8: [u8; 3], baker_srgb8: [u8; 3]) -> PlatesChecks {
        let share =
            |count: u64, total: u64| u32::try_from(count * PPM / total.max(1)).unwrap_or(u32::MAX);
        let delta = tool_srgb8
            .iter()
            .zip(baker_srgb8)
            .map(|(a, b)| u32::from(a.abs_diff(b)))
            .max()
            .unwrap_or(0);
        PlatesChecks {
            backdrop_delta_srgb8: delta,
            noise_milli: u32::try_from(self.floor.noise_bin / 10).unwrap_or(u32::MAX),
            cut_subject_ppm: self.cut_subject.ppm,
            cut_subject_region: self.cut_subject.region,
            stray_veil_ppm: self.stray_veil.ppm,
            stray_veil_region: self.stray_veil.region,
            far_transparent_ppm: share(self.far_transparent, self.transparent_total),
            kept_backdrop_ppm: share(self.kept_backdrop, self.kept_total),
            coverage_min_permille: self.coverage_permille.iter().copied().min().unwrap_or(0),
            coverage_max_permille: self.coverage_permille.iter().copied().max().unwrap_or(0),
            core_hole: self.core_hole.longest(),
        }
    }

    /// For each distance in thousandths of `milli`, the share in ppm of transparent pixels
    /// farther than it from the backdrop: the profile the far threshold is chosen from (WP0).
    #[must_use]
    pub fn transparent_profile(&self, milli: &[u32]) -> Vec<(u32, u32)> {
        milli
            .iter()
            .map(|m| {
                let from = (*m as usize) * (BINS_PER_UNIT as usize) / 1000;
                let far: u64 = self.transparent.iter().skip(from + 1).sum();
                let ppm = far * PPM / self.transparent_total.max(1);
                (*m, u32::try_from(ppm).unwrap_or(u32::MAX))
            })
            .collect()
    }
}

/// A bin index (at most [`BIN_COUNT`]) as `f64`, exactly.
fn bins_f64(bin: usize) -> f64 {
    f64::from(u32::try_from(bin).unwrap_or(u32::MAX))
}

/// The lower median bin of a histogram holding `total` counts.
fn quantile_bin(histogram: &[u64], total: u64) -> usize {
    let target = total.div_ceil(2);
    let mut seen = 0;
    for (index, count) in histogram.iter().enumerate() {
        seen += count;
        if seen >= target {
            return index;
        }
    }
    histogram.len() - 1
}

/// Which check a set of figures fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckFailure {
    /// P-3 backdrop agreement.
    BackdropAgreement,
    /// P-5 cut subject.
    CutSubject,
    /// P-6 stray veil.
    StrayVeil,
    /// P-7 coverage.
    Coverage,
    /// P-9 persistent core hole.
    CoreHole,
}

impl PlatesChecks {
    /// The checks these figures fail, in the order P-3, P-5, P-6, P-7, P-9 (empty when all
    /// pass).
    /// The diagnostics `far_transparent_ppm` and `kept_backdrop_ppm` are never judged.
    #[must_use]
    pub fn failures(&self, spec: &PlatesSpec) -> Vec<CheckFailure> {
        let mut failures = Vec::new();
        if self.backdrop_delta_srgb8 > u32::from(spec.backdrop_agreement) {
            failures.push(CheckFailure::BackdropAgreement);
        }
        if self.cut_subject_ppm > spec.max_cut_subject_ppm {
            failures.push(CheckFailure::CutSubject);
        }
        if self.stray_veil_ppm > spec.max_stray_veil_ppm {
            failures.push(CheckFailure::StrayVeil);
        }
        if self.coverage_min_permille < spec.coverage_min_permille
            || self.coverage_max_permille > spec.coverage_max_permille
        {
            failures.push(CheckFailure::Coverage);
        }
        if self
            .core_hole
            .is_some_and(|hole| hole.frames >= spec.min_core_hole_frames)
        {
            failures.push(CheckFailure::CoreHole);
        }
        failures
    }

    /// `Ok` when every check passes, else the typed refusal of the first that fails, carrying
    /// the measured figures, where, and the limit.
    ///
    /// # Errors
    /// [`PlatesError::BackdropDisagrees`], [`PlatesError::CutSubject`],
    /// [`PlatesError::StrayVeil`], [`PlatesError::Coverage`] or [`PlatesError::CoreHole`].
    pub fn verdict(&self, spec: &PlatesSpec, clip: &str) -> Result<(), PlatesError> {
        let clip = clip.to_string();
        match self.failures(spec).first() {
            None => Ok(()),
            Some(CheckFailure::BackdropAgreement) => Err(PlatesError::BackdropDisagrees {
                clip,
                delta: self.backdrop_delta_srgb8,
                limit: u32::from(spec.backdrop_agreement),
            }),
            Some(CheckFailure::CutSubject) => Err(PlatesError::CutSubject {
                clip,
                ppm: self.cut_subject_ppm,
                limit: spec.max_cut_subject_ppm,
                region: self.cut_subject_region.unwrap_or_default(),
            }),
            Some(CheckFailure::StrayVeil) => Err(PlatesError::StrayVeil {
                clip,
                ppm: self.stray_veil_ppm,
                limit: spec.max_stray_veil_ppm,
                region: self.stray_veil_region.unwrap_or_default(),
            }),
            Some(CheckFailure::Coverage) => Err(PlatesError::Coverage {
                clip,
                min: self.coverage_min_permille,
                max: self.coverage_max_permille,
                limits: (spec.coverage_min_permille, spec.coverage_max_permille),
            }),
            Some(CheckFailure::CoreHole) => Err(PlatesError::CoreHole {
                clip,
                hole: self.core_hole.unwrap_or_default(),
                limits: (spec.min_core_hole_px, spec.min_core_hole_frames),
            }),
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
mod tests {
    use super::*;
    use crate::canonical_decode::colour::linear_to_srgb;

    /// The synthetic frames' size: the pilot clips' 1280×720.
    const SIZE: (u32, u32) = (1280, 720);

    /// The committed fixture's fitted backdrop (`plates verify`: baker `[130, 130, 130]`).
    const BACKDROP: u8 = 130;

    /// The subject of every synthetic scene: an opaque rust-brown block, inclusive bounds
    /// `[x0, y0, x1, y1]`.
    const SUBJECT: [u32; 4] = [490, 250, 789, 549];

    /// A deterministic hash of a pixel and a salt (SplitMix64's finaliser).
    fn hash(x: u32, y: u32, salt: u64) -> u64 {
        let mut z = (u64::from(x) << 32 | u64::from(y)) ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A synthetic frame: straight colour and alpha per pixel, composited over the backdrop
    /// when [`Scene::render`] is called.
    #[derive(Clone)]
    struct Scene {
        colour: Vec<[u8; 3]>,
        alpha: Vec<u8>,
        /// Pixels that the matte dropped (alpha 0) but whose decoded colour is this.
        dropped: Vec<Option<[u8; 3]>>,
    }

    impl Scene {
        /// Pure backdrop with the opaque subject block.
        fn with_subject() -> Self {
            let n = (SIZE.0 * SIZE.1) as usize;
            let mut scene = Self {
                colour: vec![[BACKDROP; 3]; n],
                alpha: vec![0; n],
                dropped: vec![None; n],
            };
            let [x0, y0, x1, y1] = SUBJECT;
            scene.fill(x0..=x1, y0..=y1, |_, _| ([150, 80, 45], 255));
            scene
        }

        fn index(x: u32, y: u32) -> usize {
            (y * SIZE.0 + x) as usize
        }

        /// Sets every pixel of the rectangle to `paint(x, y)` = (colour, alpha).
        fn fill(
            &mut self,
            xs: std::ops::RangeInclusive<u32>,
            ys: std::ops::RangeInclusive<u32>,
            paint: impl Fn(u32, u32) -> ([u8; 3], u8),
        ) {
            for y in ys {
                for x in xs.clone() {
                    let (colour, alpha) = paint(x, y);
                    self.colour[Self::index(x, y)] = colour;
                    self.alpha[Self::index(x, y)] = alpha;
                }
            }
        }

        /// The decoded frame: `α·F + (1 − α)·B` in linear light (dropped pixels show their
        /// colour), back to sRGB, plus the codec noise: −1, 0 or +1 step with shares 30, 40 and
        /// 30 %, which gives a noise floor of the fixture's order (3 milli).
        fn render(&self, salt: u64) -> Vec<u8> {
            let b = srgb_to_linear(BACKDROP);
            let mut rgb = Vec::with_capacity(3 * self.alpha.len());
            for (index, (f, a)) in self.colour.iter().zip(&self.alpha).enumerate() {
                let (x, y) = (index as u32 % SIZE.0, index as u32 / SIZE.0);
                let noise = match hash(x, y, salt) % 10 {
                    0..=2 => -1,
                    3..=6 => 0,
                    _ => 1,
                };
                let shown = self.dropped[index].unwrap_or(*f);
                let alpha = if self.dropped[index].is_some() {
                    1.0
                } else {
                    f32::from(*a) / 255.0
                };
                for channel in shown {
                    let lin = alpha * srgb_to_linear(channel) + (1.0 - alpha) * b;
                    let value = i32::from(linear_to_srgb(lin)) + noise;
                    rgb.push(value.clamp(0, 255) as u8);
                }
            }
            rgb
        }

        /// Mirrors the scene left to right.
        fn flipped(&self) -> Self {
            let mut out = self.clone();
            for y in 0..SIZE.1 {
                for x in 0..SIZE.0 {
                    let (from, to) = (Self::index(x, y), Self::index(SIZE.0 - 1 - x, y));
                    out.colour[to] = self.colour[from];
                    out.alpha[to] = self.alpha[from];
                    out.dropped[to] = self.dropped[from];
                }
            }
            out
        }
    }

    /// The shipped `plates` block.
    fn shipped() -> PlatesSpec {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        crate::MediaStyle::load(&assets)
            .expect("the shipped style loads")
            .plates
    }

    /// The figures of a clip of `scenes` over the flat backdrop under `spec`.
    fn measure(scenes: &[Scene], spec: &PlatesSpec) -> PlatesChecks {
        let backdrop = Backdrop::flat([f64::from(srgb_to_linear(BACKDROP)); 3], SIZE.0, SIZE.1);
        let frames: Vec<Vec<u8>> = (0..scenes.len())
            .map(|i| scenes[i].render(i as u64))
            .collect();
        let mut noise = NoiseAccumulator::default();
        for (scene, rgb) in scenes.iter().zip(&frames) {
            noise.add_frame(rgb, &scene.alpha, &backdrop, spec);
        }
        let mut checks = CheckAccumulator::new(noise.finish(spec).unwrap());
        for (index, (scene, rgb)) in scenes.iter().zip(&frames).enumerate() {
            checks.add_frame(index, rgb, &scene.alpha, &backdrop, spec);
        }
        checks.finish([BACKDROP; 3], [BACKDROP; 3])
    }

    /// Grey-black smoke rising from the subject's top to the top edge: alpha 0.6 at the
    /// subject, 0.1 at y = 100, and a faint tail from 0.1 down to 0.02 at the edge; its
    /// density varies in 8-pixel cells and its sides fade over 10 pixels.
    fn smoke_plume() -> Scene {
        let mut scene = Scene::with_subject();
        let (left, right, top_of_subject) = (600_u32, 679_u32, SUBJECT[1]);
        scene.fill(left..=right, 0..=top_of_subject - 1, |x, y| {
            let fy = f64::from(y);
            let base = if y >= 100 {
                0.1 + 0.5 * (fy - 100.0) / f64::from(top_of_subject - 100)
            } else {
                0.02 + 0.08 * fy / 100.0
            };
            let side = f64::from((x - left).min(right - x).min(10)) / 10.0;
            let cell = hash(x / 8, y / 8, 7) % 5;
            let density = 0.8 + 0.1 * cell as f64;
            let alpha = (255.0 * base * side.max(0.1) * density).round() as u8;
            let shade = 40 + (hash(x / 8, y / 8, 11) % 12) as u8;
            ([shade; 3], alpha.max(1))
        });
        scene
    }

    /// An orange projectile streak with a fading glow, crossing the left border.
    fn projectile_at_border() -> Scene {
        let mut scene = Scene::with_subject();
        scene.fill(0..=250, 380..=420, |_, y| {
            let off = y.abs_diff(400);
            let alpha = if off <= 4 {
                255
            } else {
                (255 * (20 - off) / 16) as u8
            };
            ([255, 160, 40], alpha.max(1))
        });
        scene
    }

    /// Fire over the lower 60 % of the frame: orange to yellow in 16-pixel cells at alpha
    /// 0.3 to 1.0, its top fading out over 30 rows.
    fn fire() -> Scene {
        let mut scene = Scene::with_subject();
        let top = SIZE.1 - SIZE.1 * 6 / 10;
        scene.fill(0..=SIZE.0 - 1, top..=SIZE.1 - 1, |x, y| {
            let cell = hash(x / 16, y / 16, 3);
            let alpha = 77 + (cell % 179) as u32;
            let fade = (y - top).min(30);
            let alpha = (alpha * (fade + 1) / 31).max(1) as u8;
            ([255, 120 + (cell % 100) as u8, 20], alpha)
        });
        scene
    }

    /// Sparks the matte dropped: bright 3×3 dots, transparent, 200 pixels right of the subject.
    fn dropped_sparks() -> Scene {
        let mut scene = Scene::with_subject();
        for (cx, cy) in [(990, 300), (1010, 360), (1040, 420), (995, 480)] {
            for y in cy - 1..=cy + 1 {
                for x in cx - 1..=cx + 1 {
                    scene.dropped[Scene::index(x, y)] = Some([255, 230, 150]);
                }
            }
        }
        scene
    }

    /// A 120×80 block of pure backdrop kept at alpha 0.1, 60 pixels right of the subject.
    fn veil_block() -> Scene {
        let mut scene = Scene::with_subject();
        scene.fill(850..=969, 300..=379, |_, _| ([BACKDROP; 3], 26));
        scene
    }

    /// A vignette ring of backdrop kept at alpha 0.05, 40 pixels wide along every edge.
    fn vignette() -> Scene {
        let mut scene = Scene::with_subject();
        scene.fill(0..=SIZE.0 - 1, 0..=SIZE.1 - 1, |x, y| {
            let inner = (40..SIZE.0 - 40).contains(&x) && (40..SIZE.1 - 40).contains(&y);
            if inner {
                ([BACKDROP; 3], 0)
            } else {
                ([BACKDROP; 3], 13)
            }
        });
        let [x0, y0, x1, y1] = SUBJECT;
        scene.fill(x0..=x1, y0..=y1, |_, _| ([150, 80, 45], 255));
        scene
    }

    /// A 30×30 hole cut out of the subject's middle: transparent, but the subject's colour.
    fn hole() -> Scene {
        let mut scene = Scene::with_subject();
        for y in 385..=414 {
            for x in 625..=654 {
                scene.alpha[Scene::index(x, y)] = 0;
                scene.dropped[Scene::index(x, y)] = Some([150, 80, 45]);
            }
        }
        scene
    }

    #[test]
    fn u_q1_positives_pass_and_negatives_are_refused_where_they_are() {
        let spec = shipped();
        let clean = Scene::with_subject();
        for (name, scene) in [
            ("smoke plume", smoke_plume()),
            ("projectile at the border", projectile_at_border()),
            ("fire over 60 %", fire()),
            ("dropped sparks", dropped_sparks()),
        ] {
            let checks = measure(&[clean.clone(), scene], &spec);
            println!("positive {name}: {checks:?}");
            assert!((3..=5).contains(&checks.noise_milli), "{name}: {checks:?}");
            assert_eq!(
                checks.verdict(&spec, name).map_err(|e| e.to_string()),
                Ok(()),
                "{name}"
            );
        }
        let checks = measure(&[clean.clone(), veil_block()], &spec);
        println!("negative veil block: {checks:?}");
        match checks.verdict(&spec, "veil") {
            Err(PlatesError::StrayVeil { region, ppm, .. }) => {
                assert!(ppm > spec.max_stray_veil_ppm);
                assert_eq!((region.frame, region.x_min, region.y_min), (1, 850, 300));
                assert_eq!((region.x_max, region.y_max), (969, 379));
            }
            other => panic!("the veil block: {other:?}"),
        }
        let checks = measure(&[clean.clone(), vignette()], &spec);
        println!("negative vignette: {checks:?}");
        match checks.verdict(&spec, "vignette") {
            Err(PlatesError::StrayVeil { region, .. }) => {
                assert_eq!(region.frame, 1);
                assert_eq!([region.x_min, region.y_min], [0, 0]);
                assert_eq!([region.x_max, region.y_max], [SIZE.0 - 1, SIZE.1 - 1]);
            }
            other => panic!("the vignette: {other:?}"),
        }
        let checks = measure(&[clean, hole()], &spec);
        println!("negative hole: {checks:?}");
        match checks.verdict(&spec, "hole") {
            Err(PlatesError::CutSubject { region, ppm, .. }) => {
                assert!(ppm > spec.max_cut_subject_ppm);
                assert_eq!(region.frame, 1);
                assert!(region.x_min >= 625 && region.x_max <= 654, "{region}");
                assert!(region.y_min >= 385 && region.y_max <= 414, "{region}");
            }
            other => panic!("the hole: {other:?}"),
        }
    }

    /// The spark colour of U-R1 (0.355 OKLab from the backdrop).
    const SPARK: [u8; 3] = [255, 240, 180];

    /// `share` of `colour` over the backdrop, mixed in linear light, back to sRGB.
    fn over_backdrop(colour: [u8; 3], share: f32) -> [u8; 3] {
        let b = srgb_to_linear(BACKDROP);
        colour.map(|c| linear_to_srgb(share * srgb_to_linear(c) + (1.0 - share) * b))
    }

    /// The binned distance of `colour` to the flat backdrop, as P-5 measures it.
    fn backdrop_bin(colour: [u8; 3]) -> usize {
        let backdrop = Backdrop::flat([f64::from(srgb_to_linear(BACKDROP)); 3], 1, 1);
        pixel_bin(&colour, 0, (0, 0), &backdrop)
    }

    #[test]
    fn u_r1_the_fringe_a_matte_drops_around_a_kept_spark_passes() {
        // A 5×5 spark kept at alpha 255, 200 px right of the subject, and around it a ring 2 to
        // 6 px out (Chebyshev) that the matte dropped, whose colour is 20 % spark and 80 %
        // backdrop: the end of the spark's glow (plan Amendment 8, §A8.2).
        let spec = shipped();
        let halo = over_backdrop(SPARK, 0.2);
        let (b, s) = (backdrop_bin(halo), backdrop_bin(SPARK));
        assert!(
            b > 500,
            "the halo lies beyond far_min (0.05): today's rule counts it, {b}"
        );
        assert!(
            b * 255 < 128 * s,
            "it implies less than the silhouette's alpha: {b}, {s}"
        );
        let mut scene = Scene::with_subject();
        let spark = (990_u32..=994, 398_u32..=402);
        for y in spark.1.start() - 6..=spark.1.end() + 6 {
            for x in spark.0.start() - 6..=spark.0.end() + 6 {
                let off = |v: u32, r: &std::ops::RangeInclusive<u32>| {
                    r.start().saturating_sub(v).max(v.saturating_sub(*r.end()))
                };
                if off(x, &spark.0).max(off(y, &spark.1)) >= 2 {
                    scene.dropped[Scene::index(x, y)] = Some(halo);
                }
            }
        }
        scene.fill(spark.0, spark.1, |_, _| (SPARK, 255));
        let clean = measure(&[Scene::with_subject()], &spec);
        let checks = measure(&[scene], &spec);
        println!("spark with a dropped halo: {checks:?}");
        assert_eq!(checks.cut_subject_ppm, 0, "{checks:?}");
        assert_eq!(checks.cut_subject_region, None, "{checks:?}");
        assert!(
            checks.far_transparent_ppm > clean.far_transparent_ppm,
            "the diagnostic still reports the ring: {checks:?}"
        );
        assert_eq!(checks.failures(&spec), vec![]);
    }

    /// P-5 of one noise-free 32×32 frame over the flat backdrop: a 4×4 block of `subject`
    /// colour at alpha 255 (x and y 10 to 13) and one transparent pixel of `beside` colour at
    /// (14, 11), right of it; far threshold 500 bins (0.05).
    fn beside_block(subject: [u8; 3], beside: [u8; 3]) -> PlatesChecks {
        const SIDE: u32 = 32;
        let spec = shipped();
        let backdrop = Backdrop::flat([f64::from(srgb_to_linear(BACKDROP)); 3], SIDE, SIDE);
        let n = (SIDE * SIDE) as usize;
        let (mut rgb, mut alpha) = (vec![BACKDROP; 3 * n], vec![0_u8; n]);
        let mut put = |x: u32, y: u32, colour: [u8; 3], a: u8| {
            let i = (y * SIDE + x) as usize;
            rgb[3 * i..3 * i + 3].copy_from_slice(&colour);
            alpha[i] = a;
        };
        for y in 10..=13 {
            for x in 10..=13 {
                put(x, y, subject, 255);
            }
        }
        put(14, 11, beside, 0);
        let mut checks = CheckAccumulator::new(NoiseFloor {
            noise_bin: 30,
            far_bin: 500,
        });
        checks.add_frame(0, &rgb, &alpha, &backdrop, &spec);
        checks.finish([BACKDROP; 3], [BACKDROP; 3])
    }

    #[test]
    fn u_r2_the_implied_alpha_boundary_is_exact() {
        // At b·255 = 128·s the pixel counts: s = 1020, b = 512.
        let (subject, beside) = ([1, 141, 153], [94, 135, 150]);
        assert_eq!((backdrop_bin(subject), backdrop_bin(beside)), (1020, 512));
        assert_eq!(512 * 255, 128 * 1020);
        let counted = beside_block(subject, beside);
        assert!(counted.cut_subject_ppm > 0, "{counted:?}");
        let region = counted.cut_subject_region.expect("the pixel counts");
        assert_eq!(
            [region.x_min, region.y_min, region.x_max, region.y_max],
            [14, 11, 14, 11]
        );
        // At b·255 = 128·s − 1 it does not: s = 1022, b = 513.
        let (subject, beside) = ([0, 141, 153], [92, 129, 132]);
        assert_eq!((backdrop_bin(subject), backdrop_bin(beside)), (1022, 513));
        assert_eq!(513 * 255, 128 * 1022 - 1);
        let passed = beside_block(subject, beside);
        assert_eq!(
            (passed.cut_subject_ppm, passed.cut_subject_region),
            (0, None),
            "{passed:?}"
        );
    }

    /// A transparent pixel of `left`'s colour at (1000, 100), between two single silhouette
    /// pixels at equal Euclidean distance 2: `left` at (998, 100) and `right` at (1002, 100).
    fn between(left: [u8; 3], right: [u8; 3]) -> Scene {
        let mut scene = Scene::with_subject();
        scene.fill(998..=998, 100..=100, |_, _| (left, 255));
        scene.fill(1002..=1002, 100..=100, |_, _| (right, 255));
        scene.dropped[Scene::index(1000, 100)] = Some(left);
        scene
    }

    #[test]
    fn u_r3_the_nearest_silhouette_pixel_is_chosen_deterministically() {
        // Of two silhouette pixels at equal distance, the first in row-major order of the
        // window (the left one) decides.
        let spec = shipped();
        let (faint, bright) = ([170, 150, 130], SPARK);
        let (b, s_faint, s_bright) = (
            backdrop_bin(faint),
            backdrop_bin(faint),
            backdrop_bin(bright),
        );
        assert!(b > 500 && b * 255 >= 128 * s_faint && b * 255 < 128 * s_bright);
        // Equal pixels: the same figure either way round.
        let equal = between(faint, faint);
        let (straight, mirrored) = (
            measure(std::slice::from_ref(&equal), &spec),
            measure(&[equal.flipped()], &spec),
        );
        assert!(straight.cut_subject_ppm > 0, "{straight:?}");
        assert_eq!(straight.cut_subject_ppm, mirrored.cut_subject_ppm);
        // Unequal: the faint one on the left decides and the pixel counts; mirrored, the
        // bright one is on the left, the pixel implies less than the silhouette's alpha against
        // it and does not count. The documented asymmetry of the tie-break.
        let unequal = between(faint, bright);
        let straight = measure(std::slice::from_ref(&unequal), &spec);
        let mirrored = measure(&[unequal.flipped()], &spec);
        let region = straight
            .cut_subject_region
            .expect("the faint neighbour decides");
        assert_eq!(
            [region.x_min, region.y_min, region.x_max, region.y_max],
            [1000, 100, 1000, 100]
        );
        assert_eq!(
            straight.cut_subject_ppm,
            measure(&[equal], &spec).cut_subject_ppm
        );
        assert_eq!(
            (mirrored.cut_subject_ppm, mirrored.cut_subject_region),
            (0, None),
            "{mirrored:?}"
        );
    }

    #[test]
    fn nearest_silhouette_searches_past_the_first_ring_and_breaks_ties_in_row_order() {
        // 11×11 frame around (5, 5). The first silhouette pixel turns up at ring 3, a corner
        // (dx 3, dy 3: squared distance 18); ring 4 holds a nearer one on the axis (dx 4, dy 0:
        // 16), which the search reaches (it runs to ring 5, the smallest d with d² ≥ 18).
        let size = (11_u32, 11_u32);
        let at = |x: u32, y: u32| (y * size.0 + x) as usize;
        let mut mask = vec![false; 121];
        mask[at(8, 8)] = true;
        mask[at(9, 5)] = true;
        assert_eq!(nearest_silhouette(&mask, size, (5, 5), 5), Some(at(9, 5)));
        // Within reach 3 only the corner is seen.
        assert_eq!(nearest_silhouette(&mask, size, (5, 5), 3), Some(at(8, 8)));
        // An equally near pixel above (dx 0, dy −4) comes first in row-major order.
        mask[at(5, 1)] = true;
        assert_eq!(nearest_silhouette(&mask, size, (5, 5), 5), Some(at(5, 1)));
        // Of two on the same row at equal distance, the left one.
        mask[at(1, 5)] = true;
        mask[at(5, 1)] = false;
        assert_eq!(nearest_silhouette(&mask, size, (5, 5), 5), Some(at(1, 5)));
        // Nothing within reach 2.
        assert_eq!(nearest_silhouette(&mask, size, (5, 5), 2), None);
    }

    #[test]
    fn u_q2_labelling_is_independent_of_the_scan_direction() {
        // An asymmetric veil (a staircase joined only through corners, and a bar that meets it
        // from below), a cut in the subject off its centre, and smoke: mirrored left to right,
        // the figures are the same and the regions mirror.
        let mut scene = smoke_plume();
        for step in 0..60 {
            let (x, y) = (1000 + step, 150 + step);
            scene.fill(x..=x, y..=y, |_, _| ([BACKDROP; 3], 26));
        }
        scene.fill(1059..=1059, 209..=300, |_, _| ([BACKDROP; 3], 26));
        scene.fill(1100..=1119, 500..=504, |_, _| ([BACKDROP; 3], 20));
        for y in 300..=310 {
            for x in 500..=505 {
                scene.alpha[Scene::index(x, y)] = 0;
                scene.dropped[Scene::index(x, y)] = Some([150, 80, 45]);
            }
        }
        let spec = shipped();
        let clean = Scene::with_subject();
        let straight = measure(&[clean.clone(), scene.clone()], &spec);
        let mirrored = measure(&[clean.flipped(), scene.flipped()], &spec);
        let mirror = |r: FrameRegion| FrameRegion {
            x_min: SIZE.0 - 1 - r.x_max,
            x_max: SIZE.0 - 1 - r.x_min,
            ..r
        };
        assert!(
            straight.stray_veil_ppm > 0 && straight.cut_subject_ppm > 0,
            "{straight:?}"
        );
        assert_eq!(straight.stray_veil_ppm, mirrored.stray_veil_ppm);
        assert_eq!(straight.cut_subject_ppm, mirrored.cut_subject_ppm);
        assert_eq!(
            straight.stray_veil_region.map(mirror),
            mirrored.stray_veil_region
        );
        assert_eq!(
            straight.cut_subject_region.map(mirror),
            mirrored.cut_subject_region
        );
        let veil = straight.stray_veil_region.unwrap();
        assert_eq!(
            [veil.x_min, veil.y_min, veil.x_max, veil.y_max],
            [1000, 150, 1059, 300]
        );
    }

    #[test]
    fn u_q3_the_excuse_zone_reaches_evidence_reach_px() {
        // One evidenced kept pixel (orange at alpha 100, below the silhouette) far from the
        // subject, and one unexplained kept pixel (backdrop at alpha 0.1) 11 or 13 pixels to its
        // right; with evidence_reach_px = 12 the first is excused, the second counts.
        let mut spec = shipped();
        spec.evidence_reach_px = 12;
        let scene_with = |gap: u32| {
            let mut scene = Scene::with_subject();
            scene.fill(300..=300, 100..=100, |_, _| ([255, 140, 20], 100));
            scene.fill(300 + gap..=300 + gap, 100..=100, |_, _| ([BACKDROP; 3], 26));
            scene
        };
        let excused = measure(&[scene_with(11)], &spec);
        assert_eq!(excused.stray_veil_region, None, "{excused:?}");
        let counted = measure(&[scene_with(13)], &spec);
        let region = counted
            .stray_veil_region
            .expect("the pixel at 13 px counts");
        assert_eq!(
            [region.x_min, region.y_min, region.x_max, region.y_max],
            [313, 100, 313, 100]
        );
    }

    #[test]
    fn components_join_through_corners_and_ties_go_to_the_first() {
        // 5×4 mask: a diagonal pair joined through a corner (weight 2·10), and a separate pair
        // of the same weight later in scan order.
        let mask = [
            true, false, false, false, true, //
            false, true, false, false, true, //
            false, false, false, false, false, //
            false, false, false, false, false,
        ];
        let alpha = [10_u8; 20];
        let component = heaviest_component(&mask, &alpha, (5, 4)).unwrap();
        assert_eq!(
            component,
            Component {
                alpha_sum: 20,
                bounds: [0, 0, 1, 1]
            }
        );
        let mut heavier = alpha;
        heavier[9] = 11;
        let component = heaviest_component(&mask, &heavier, (5, 4)).unwrap();
        assert_eq!(
            component,
            Component {
                alpha_sum: 21,
                bounds: [4, 0, 4, 1]
            }
        );
        assert_eq!(heaviest_component(&[false; 20], &alpha, (5, 4)), None);
    }

    #[test]
    fn a_v_shape_merges_two_labels_into_one_component() {
        // Two arms that meet only at the bottom row: labelled apart in scan order, then joined.
        let (w, h) = (7_u32, 4_u32);
        let mut mask = vec![false; 28];
        for (x, y) in [(0, 0), (1, 1), (2, 2), (3, 3), (6, 0), (5, 1), (4, 2)] {
            mask[y * w as usize + x] = true;
        }
        let component = heaviest_component(&mask, &[1; 28], (w, h)).unwrap();
        assert_eq!(
            component,
            Component {
                alpha_sum: 7,
                bounds: [0, 0, 6, 3]
            }
        );
    }

    #[test]
    fn p3_and_p7_refuse_their_cases() {
        // U-P4 for P-3 and P-7 (P-5 and P-6 are U-Q1's).
        let spec = shipped();
        let clean = Scene::with_subject();
        let checks = measure(std::slice::from_ref(&clean), &spec);
        assert_eq!(checks.failures(&spec), vec![]);
        let shifted = PlatesChecks {
            backdrop_delta_srgb8: u32::from(spec.backdrop_agreement) + 1,
            ..checks
        };
        assert!(matches!(
            shifted.verdict(&spec, "c"),
            Err(PlatesError::BackdropDisagrees { .. })
        ));
        let mut empty = clean;
        empty.alpha.fill(0);
        let checks = measure(&[empty], &spec);
        assert!(matches!(
            checks.verdict(&spec, "c"),
            Err(PlatesError::Coverage { min: 0, .. })
        ));
    }

    #[test]
    fn the_diagnostics_keep_the_figures_of_before() {
        // The old whole-clip P-6 counted the plume's faint tail beyond haze_reach_px; it is
        // still recorded, and not refused.
        let spec = shipped();
        let checks = measure(&[smoke_plume()], &spec);
        assert!(checks.kept_backdrop_ppm > 1000, "{checks:?}");
        assert_eq!(checks.failures(&spec), vec![]);
    }

    #[test]
    fn u_h8_p9_refuses_a_persistent_core_hole_through_the_accumulator() {
        // The shipped limits on 26 rendered frames: the clean subject, then the 30×30 hole of
        // P-5's negative for 25 frames, which P-9 follows from frame 1 to 25.
        let spec = shipped();
        let mut scenes = vec![Scene::with_subject()];
        scenes.extend(std::iter::repeat_n(hole(), 25));
        let checks = measure(&scenes, &spec);
        let hole = checks.core_hole.expect("the hole is followed");
        assert_eq!(
            (hole.first_frame, hole.last_frame, hole.frames, hole.min_px),
            (1, 25, 25, 900)
        );
        assert_eq!(
            [hole.x_min, hole.y_min, hole.x_max, hole.y_max],
            [625, 385, 654, 414]
        );
        assert!(checks.failures(&spec).contains(&CheckFailure::CoreHole));
        // A chain one frame short of the limit passes P-9.
        let short = PlatesChecks {
            core_hole: Some(CoreHole {
                frames: spec.min_core_hole_frames - 1,
                ..hole
            }),
            cut_subject_ppm: 0,
            ..checks
        };
        assert!(!short.failures(&spec).contains(&CheckFailure::CoreHole));
        let only_p9 = PlatesChecks {
            cut_subject_ppm: 0,
            cut_subject_region: None,
            ..checks
        };
        match only_p9.verdict(&spec, "c") {
            Err(PlatesError::CoreHole {
                hole: refused,
                limits,
                ..
            }) => {
                assert_eq!(refused, hole);
                assert_eq!(limits, (spec.min_core_hole_px, spec.min_core_hole_frames));
            }
            other => panic!("expected P-9, got {other:?}"),
        }
    }

    #[test]
    fn u_h13_a_revealed_gap_passes_through_the_accumulator() {
        // Frame 0 has an occluder far from the backdrop over the square of `hole()`; in frames
        // 1 to 25 it has moved away, the matte drops the square and the source shows the
        // backdrop there.
        let spec = shipped();
        let (xs, ys) = (625..=654, 385..=414);
        let mut first = Scene::with_subject();
        first.fill(xs.clone(), ys.clone(), |_, _| ([230, 220, 190], 255));
        let mut revealed = Scene::with_subject();
        revealed.fill(xs, ys, |_, _| ([BACKDROP; 3], 0));
        let mut scenes = vec![first];
        scenes.extend(std::iter::repeat_n(revealed, 25));
        let checks = measure(&scenes, &spec);
        assert_eq!(checks.core_hole, None, "{checks:?}");
        assert_eq!(checks.failures(&spec), vec![]);
    }

    #[test]
    fn labels_number_components_in_scan_order() {
        // Two blocks: the right one starts on an earlier row, so it is component 1.
        let mut mask = vec![false; 64];
        for (x, y) in [(5, 1), (6, 1), (5, 2), (1, 3), (1, 4), (2, 4)] {
            mask[y * 8 + x] = true;
        }
        let (labels, count) = label_components(&mask, 8);
        assert_eq!(count, 2);
        assert_eq!((labels[8 + 5], labels[2 * 8 + 5]), (1, 1));
        assert_eq!((labels[3 * 8 + 1], labels[4 * 8 + 2]), (2, 2));
    }

    #[test]
    fn dilation_is_a_square_of_the_given_radius() {
        let mut alpha = vec![0; 49];
        alpha[24] = 255;
        let dilated = dilated_silhouette(&alpha, (7, 7), 128, 2);
        let set: Vec<usize> = (0..49).filter(|i| dilated[*i]).collect();
        assert_eq!(set.len(), 25);
        assert!(dilated[8] && dilated[40] && !dilated[0]);
    }
}
