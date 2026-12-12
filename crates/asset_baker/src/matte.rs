//! Matte v2: the alpha of a unit clip pulled from a declared, measured key colour (plan
//! `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, D-2 to D-10).
//!
//! # Responsibility
//! - [`spec`]: [`MatteSpec`], the `matte` block of `assets/catalog/media_style.ron`: the declared
//!   key, the tolerances, the refusal limits and the per-clip declarations (D-2). The key lives
//!   only there; no Rust constant names a colour (charter §3.3).
//! - [`measure`]: the clip's **measured** key and noise from the border band of every kept frame
//!   (D-3), with the refusals R-1 (`KeyMismatch`) and R-2 (`BackdropNotUniform`).
//! - [`alpha`]: each frame's alpha: the linear ramp above the noise floor (D-4, D-5), the
//!   topology that may only add opacity (D-6; an enclosed key region is a hole when it holds
//!   the backdrop within the noise and is flat beyond the edge-mixing band, Amendment 7), and
//!   the refusals R-3 to R-5.
//! - [`refine`] and [`rim`]: the edge refinement of Amendment 2 (rim pixels fitted as mixes of
//!   a nearby donor and the key, alpha lowered where the fit is accepted, colour unmixed in
//!   encoded sRGB values, key-ward chroma limited to the donor's) and the edge padding (D-7).
//! - [`record`]: [`StateMatte`], what provenance keeps of a state's matte (D-10), and the reader
//!   of the branch's format-2 records.
//! - [`key_clip`] runs the whole matte on one clip's kept frames.
//!
//! # How it fits
//! `ffmpeg_importer` decodes a clip canonically (D-1), applies the seam repair, and calls
//! [`key_clip`] on the clip's own pixels before they are placed on the square frame; the bars of
//! a letterbox are then written transparent and never keyed. `provenance` records the result.
//! A clip that cannot be keyed ends the bake with a [`MatteError`] that tells the owner to
//! re-create the video (D-9, charter §1.2); nothing is left silently opaque. Only a
//! `per_clip: Opaque` entry in data bakes a clip without a matte, and provenance lists it.
//!
//! # Invariants
//! - **Per-clip constants.** The key `K`, the noise `n` and the ramp `t₀`, `t₁` are measured
//!   once per clip, so a pixel whose colour does not change has the same alpha in every frame
//!   (D-8); no temporal filter runs.
//! - **Opacity is never taken away by topology.** A pixel at least `t₁` from the key is opaque,
//!   whatever its darkness, position or connectivity (D-6; the fix of review finding F-1),
//!   outside the rim; on the rim it is opaque unless an accepted foreground fit shows it is a
//!   mix with the key (Amendment 2, A2.6).
//! - **Host-independent.** Only IEEE-exact `f32` operations (`+ − × ÷ sqrt`) in a fixed order,
//!   integer arithmetic and the checked-in tables of `canonical_decode::colour` run here, so a
//!   clip gives the same bytes on every host.
//! - **Canonical transparency.** A pixel with alpha 0 is `(0, 0, 0, 0)` unless it lies within
//!   the padding of a visible pixel (D-7).

pub mod alpha;
pub(crate) mod grid;
pub mod measure;
pub mod record;
pub mod refine;
pub mod rim;
pub mod spec;

pub use measure::{KeyInputs, KeyMeasurement};
pub use record::{LegacyMatteOutcome, LegacyMatteRecord, OpaqueReason, StateMatte};
pub use rim::{RimCase, RimCounts};
pub use spec::{ClipMatte, KeySpec, MatteSpec};

use image::RgbaImage;

/// Version of the matte algorithm. It is part of every keyed state's
/// [`MatteSpec::clip_sha256`], so a change of the algorithm changes the recorded hash and
/// `rebake --changed-only` re-bakes the atlas (D-10). Version 1 was the branch's matte,
/// version 2 WP-M2's, version 3 adds the edge refinement of Amendment 2 (WP-M2b), version 4
/// classes enclosed key regions by colour, not size (Amendment 7, WP-M7).
pub const MATTE_ALGORITHM_VERSION: u32 = 4;

/// Thousandths in a whole: the unit of every `_permille` value.
pub const PER_MILLE: u32 = 1000;

/// The sentence every refusal ends with: what the owner does about it (D-9, stop rule S-2).
const RECREATE: &str =
    "re-create this video on the declared backdrop (plan 2026-11-30-unit-matte-v2 §3.3)";

/// A matte failure: an invalid [`MatteSpec`], or a clip the matte refuses (D-9).
///
/// A refusal names the clip, the frame where it applies, the rule and the measured numbers. The
/// clip is never patched: its video is re-created (charter §1.2).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MatteError {
    /// A number of the spec is NaN or infinite.
    #[error("matte spec: {field} is not a finite number")]
    SpecNotFinite {
        /// The field, e.g. `uniformity_p99` or `per_clip["x"].declared_tolerance`.
        field: String,
    },
    /// A number of the spec lies outside its allowed range.
    #[error("matte spec: {field} is {value}, outside {min} to {max}")]
    SpecOutOfRange {
        /// The field.
        field: String,
        /// Its value.
        value: f64,
        /// Smallest allowed value.
        min: f64,
        /// Largest allowed value.
        max: f64,
    },
    /// The highest ramp end a clip can reach without refusal, `max(uniformity_p99,
    /// noise_floor_min) + soft_width`, is not below `separation_min`, so a unit colour that
    /// passes R-4 could still fall inside the soft band (D-4).
    #[error(
        "matte spec: the ramp can end at {ramp_end}, which is not below separation_min {separation_min}"
    )]
    SpecRampReachesSeparation {
        /// `max(uniformity_p99, noise_floor_min) + soft_width`.
        ramp_end: f32,
        /// `separation_min`.
        separation_min: f32,
    },
    /// `coverage_min` is not below `coverage_max`.
    #[error("matte spec: coverage_min {min} is not below coverage_max {max}")]
    SpecCoverageOrder {
        /// `coverage_min`.
        min: f32,
        /// `coverage_max`.
        max: f32,
    },
    /// A `per_clip` entry has an empty name.
    #[error("matte spec: a per_clip entry has an empty name")]
    SpecEmptyClipName,
    /// The clip has no frames to key.
    #[error("{clip}: no frames to key")]
    NoFrames {
        /// The clip.
        clip: String,
    },
    /// The clip's frames differ in size.
    #[error("{clip}: frame {frame} is {width}x{height}, frame 0 is {first_width}x{first_height}")]
    FrameSizeMismatch {
        /// The clip.
        clip: String,
        /// The first frame of another size.
        frame: usize,
        /// Its width.
        width: u32,
        /// Its height.
        height: u32,
        /// Frame 0's width.
        first_width: u32,
        /// Frame 0's height.
        first_height: u32,
    },
    /// R-1: the measured backdrop is farther than `declared_tolerance` from the declared key.
    #[error(
        "{clip}: R-1 KeyMismatch: the backdrop measures #{:02x}{:02x}{:02x} (OKLab {measured_oklab:?}), \
         {distance:.3} from the declared #{:02x}{:02x}{:02x}, more than the tolerance {tolerance}; {RECREATE}",
        measured_srgb[0], measured_srgb[1], measured_srgb[2],
        declared_srgb[0], declared_srgb[1], declared_srgb[2]
    )]
    KeyMismatch {
        /// The clip.
        clip: String,
        /// The measured key as the nearest sRGB bytes.
        measured_srgb: [u8; 3],
        /// The measured key in OKLab.
        measured_oklab: [f32; 3],
        /// The declared key.
        declared_srgb: [u8; 3],
        /// OKLab distance between the two.
        distance: f32,
        /// `declared_tolerance`.
        tolerance: f32,
    },
    /// R-2: the backdrop is not uniform: the border's 99th percentile distance to the measured
    /// key exceeds `uniformity_p99` (`frame: None`), or one frame's border median lies more than
    /// that percentile from the key (`frame: Some`).
    #[error(
        "{clip}: R-2 BackdropNotUniform{}: measured {measured:.3}, limit {limit:.3}; {RECREATE}",
        frame.map_or_else(|| " (border p99 over every frame)".to_string(), |f| format!(" (frame {f}'s border median against the clip's key)"))
    )]
    BackdropNotUniform {
        /// The clip.
        clip: String,
        /// The frame whose border median drifted, or `None` for the whole border's noise.
        frame: Option<usize>,
        /// The measured value (OKLab distance).
        measured: f32,
        /// The limit it broke (OKLab distance).
        limit: f32,
    },
    /// R-3: a pixel at least `t₁` from the key lies within the edge margin.
    #[error(
        "{clip}: R-3 UnitAtEdge: frame {frame}, pixel ({x}, {y}) is {distance:.3} from the key \
         within the {margin_px} px edge margin; {RECREATE}"
    )]
    UnitAtEdge {
        /// The clip.
        clip: String,
        /// The frame.
        frame: usize,
        /// Column of the first such pixel in scan order.
        x: u32,
        /// Row of that pixel.
        y: u32,
        /// Its OKLab distance to the key.
        distance: f32,
        /// The margin, in pixels of the keyed frame.
        margin_px: u32,
    },
    /// R-4: too many pixels inside the silhouette are near the key colour but not at its edge.
    #[error(
        "{clip}: R-4 KeyInUnit: frame {frame}, {ambiguous_px} of {silhouette_px} silhouette pixels \
         lie between the ramp start and separation_min away from the background (limit share \
         {max_share}), the largest connected blob {largest_blob_px} px (limit {max_blob_px}); {RECREATE}"
    )]
    KeyInUnit {
        /// The clip.
        clip: String,
        /// The frame.
        frame: usize,
        /// Ambiguous pixels in the frame.
        ambiguous_px: u64,
        /// Pixels of the filled silhouette.
        silhouette_px: u64,
        /// The largest 8-connected blob of ambiguous pixels.
        largest_blob_px: u64,
        /// `key_in_unit_max_share`.
        max_share: f32,
        /// `key_in_unit_max_blob_px`.
        max_blob_px: u32,
    },
    /// R-5: the opaque share of a frame lies outside `coverage_min` to `coverage_max`.
    #[error(
        "{clip}: R-5 CoverageOutOfRange: frame {frame} is {coverage:.4} opaque, outside {min} to {max}; {RECREATE}"
    )]
    CoverageOutOfRange {
        /// The clip.
        clip: String,
        /// The frame.
        frame: usize,
        /// Opaque share of the frame.
        coverage: f32,
        /// `coverage_min`.
        min: f32,
        /// `coverage_max`.
        max: f32,
    },
}

/// One clip's frames with their matte, and what the matte measured.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyedClip {
    /// The frames, the size they came in, with straight alpha (D-7).
    pub frames: Vec<RgbaImage>,
    /// The clip's measured key and noise (D-3).
    pub measurement: KeyMeasurement,
    /// Opaque pixels (alpha 255) of the stored frames, after the rim's refinement, per mille
    /// of all pixels of all frames, rounded down (Amendment 2, A2.5: R-5 judges `α₆`, the record
    /// counts what the atlas stores).
    pub coverage_permille: u32,
    /// The rim pixels of all frames by case (Amendment 2, A2.5): diagnostics for the contact
    /// sheet, not recorded in provenance.
    pub rim: RimCounts,
}

/// Keys one clip: measures its key on the border of `frames` (D-3), pulls each frame's alpha
/// (D-4 to D-6), and unmixes, despills and pads it (D-7).
///
/// `frames` are the clip's own pixels as the canonical decode and the scale lock left them,
/// before the cross-fade (Amendment 3, A3.2) and before any bar is added. `key` is the declared
/// key of this clip ([`MatteSpec::treatment`]), `inputs` its decode's luma weights and chroma
/// reach (A3.3), `clip` names it in errors.
///
/// # Errors
/// [`MatteError::NoFrames`], [`MatteError::FrameSizeMismatch`], and the refusals R-1 to R-5.
pub fn key_clip(
    frames: &[RgbaImage],
    key: &KeySpec,
    spec: &MatteSpec,
    inputs: KeyInputs,
    clip: &str,
) -> Result<KeyedClip, MatteError> {
    let measurement = measure::measure_key(frames, key, spec, inputs, clip)?;
    let mut scratch = alpha::FrameScratch::default();
    let mut keyed = Vec::with_capacity(frames.len());
    let mut opaque = 0_u64;
    let mut total = 0_u64;
    let mut rim = RimCounts::default();
    for (index, frame) in frames.iter().enumerate() {
        let matte = alpha::frame_alpha(frame, &measurement, spec, &mut scratch, (clip, index))?;
        let (refined, counts) =
            refine::refine_frame(frame, &matte, &measurement, spec, &mut scratch);
        opaque += refined
            .pixels()
            .map(|p| u64::from(p[3] == u8::MAX))
            .sum::<u64>();
        total += u64::from(frame.width()) * u64::from(frame.height());
        rim.merge(counts);
        keyed.push(refined);
    }
    let coverage_permille =
        u32::try_from(opaque * u64::from(PER_MILLE) / total.max(1)).unwrap_or(u32::MAX);
    Ok(KeyedClip {
        frames: keyed,
        measurement,
        coverage_permille,
        rim,
    })
}

/// One frame keyed with the clip's `measurement`, and the rim case of each of its pixels in
/// scan order (Amendment 2, A2.5): what [`key_clip`] does to that frame, exposed for the tests
/// and the contact sheet that locate the cases.
///
/// # Errors
/// The refusals R-3 to R-5 of the frame.
pub fn key_frame_with_cases(
    frame: &RgbaImage,
    measurement: &KeyMeasurement,
    spec: &MatteSpec,
    at: (&str, usize),
) -> Result<(RgbaImage, Vec<RimCase>), MatteError> {
    let mut scratch = alpha::FrameScratch::default();
    let matte = alpha::frame_alpha(frame, measurement, spec, &mut scratch, at)?;
    let (refined, _) = refine::refine_frame(frame, &matte, measurement, spec, &mut scratch);
    Ok((refined, std::mem::take(&mut scratch.cases)))
}

/// The decode inputs of the synthetic unit tests: BT.601 weights and the chroma reach of a
/// 1280×720 letterbox at 512 px (1 pixel, A3.3).
#[cfg(test)]
pub(crate) fn test_inputs() -> KeyInputs {
    KeyInputs {
        luma_weights: crate::canonical_decode::yuv::YuvMatrix::Bt601.luma_weights(),
        chroma_reach_px: 1,
    }
}

/// A spec with the plan's §3.3 numbers, for the synthetic unit tests (the shipped spec lives
/// only in `media_style.ron`).
#[cfg(test)]
pub(crate) fn test_spec() -> MatteSpec {
    MatteSpec {
        key: KeySpec {
            srgb: [255, 0, 170],
            declared_tolerance: 0.08,
        },
        uniformity_p99: 0.035,
        separation_min: 0.09,
        soft_width: 0.05,
        noise_floor_min: 0.01,
        edge_margin_permille: 50,
        despill_band_px: 3,
        pad_px: 4,
        foreground_radius_px: 6,
        rim_fit_margin: 0.02,
        key_in_unit_clearance_px: 2,
        key_in_unit_max_share: 0.001,
        key_in_unit_max_blob_px: 64,
        coverage_min: 0.005,
        coverage_max: 0.8,
        per_clip: std::collections::BTreeMap::new(),
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names
)]
mod tests {
    //! The synthetic unit tests U-3 to U-7 of the plan (§6). Frames are built in memory; no
    //! file under `assets/` is read or written.
    use super::*;
    use crate::canonical_decode::colour::{
        linear_to_srgb, oklab_distance, oklab_from_srgb, srgb_to_linear,
    };
    use alpha::{quantise, ramp_alpha, PixelClass};
    use image::Rgba;

    fn rgba([r, g, b]: [u8; 3]) -> Rgba<u8> {
        Rgba([r, g, b, 255])
    }

    fn canvas(width: u32, height: u32, colour: [u8; 3]) -> RgbaImage {
        RgbaImage::from_pixel(width, height, rgba(colour))
    }

    fn fill(frame: &mut RgbaImage, (x0, y0): (u32, u32), (w, h): (u32, u32), colour: [u8; 3]) {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                frame.put_pixel(x, y, rgba(colour));
            }
        }
    }

    /// `α·F + (1 − α)·K` in linear RGB, as sRGB bytes.
    fn mix(foreground: [u8; 3], key: [u8; 3], alpha: f32) -> [u8; 3] {
        [0, 1, 2].map(|c| {
            linear_to_srgb(
                alpha * srgb_to_linear(foreground[c]) + (1.0 - alpha) * srgb_to_linear(key[c]),
            )
        })
    }

    fn distance(a: [u8; 3], b: [u8; 3]) -> f32 {
        oklab_distance(oklab_from_srgb(a), oklab_from_srgb(b))
    }

    /// The first mix from `key` toward `toward` whose distance to the key reaches `target`.
    fn colour_at(key: [u8; 3], toward: [u8; 3], target: f32) -> [u8; 3] {
        (1..=1000)
            .map(|step| mix(toward, key, step as f32 / 1000.0))
            .find(|colour| distance(*colour, key) >= target)
            .expect("the mix reaches the target distance")
    }

    fn key_measurement(spec: &MatteSpec) -> KeyMeasurement {
        KeyMeasurement::new(
            oklab_from_srgb(spec.key.srgb),
            (0.0, measure::LUMA_NOISE_FLOOR),
            spec,
            test_inputs(),
        )
    }

    fn alpha_at(frame: &RgbaImage, x: u32, y: u32) -> u8 {
        frame.get_pixel(x, y)[3]
    }

    /// `α·F + (1 − α)·K` in encoded sRGB values, rounded: the mix the decode's area scaler and
    /// 4:2:0 chroma make (Amendment 2, A2.1 cause 3).
    fn mix_encoded(foreground: [u8; 3], key: [u8; 3], alpha: f32) -> [u8; 3] {
        [0, 1, 2].map(|c| {
            (alpha * f32::from(foreground[c]) + (1.0 - alpha) * f32::from(key[c])).round() as u8
        })
    }

    /// The first encoded mix from `key` toward `toward` whose distance to the key reaches
    /// `target`.
    fn encoded_colour_at(key: [u8; 3], toward: [u8; 3], target: f32) -> [u8; 3] {
        (1..=1000)
            .map(|step| mix_encoded(toward, key, step as f32 / 1000.0))
            .find(|colour| distance(*colour, key) >= target)
            .expect("the mix reaches the target distance")
    }

    /// U-3's and U-8's seven foregrounds: dark, light, saturated and near separation.
    fn foregrounds(spec: &MatteSpec) -> [[u8; 3]; 7] {
        let near_separation =
            encoded_colour_at(spec.key.srgb, [255, 255, 255], spec.separation_min + 0.005);
        [
            [16, 16, 16],
            [200, 200, 200],
            [0, 90, 255],
            [255, 160, 0],
            [40, 200, 60],
            [130, 20, 200],
            near_separation,
        ]
    }

    /// U-3 (Amendment 1's form, with Amendment 2's encoded mixes and Amendment 3's gamut floor):
    /// over seven foregrounds and 21 mix fractions, (1) the ramp alpha never falls as the mix
    /// fraction rises; (2) a mix the ramp calls backdrop lies within the noise floor `t₀`;
    /// (3) the pure foreground is opaque and exact; (4) the stored pixel, unmixed in encoded
    /// values at the ramp alpha raised to the gamut floor (A3.5) and mixed back over the
    /// measured key, returns the observed colour within 2/255 (before despill). Bleed pixels,
    /// which need a frame, are U-11's.
    #[test]
    fn u3_straight_mixes_unmix_and_composite_back_to_the_observed_colour() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let m = key_measurement(&spec);
        let key8 = m.key_srgb();
        assert_eq!(key8, key, "the key quantises back to its bytes");
        for foreground in foregrounds(&spec) {
            let mut previous = 0_u8;
            for step in 0..=20 {
                let true_alpha = step as f32 / 20.0;
                let observed = mix_encoded(foreground, key, true_alpha);
                let d = distance(observed, key);
                let alpha = quantise(ramp_alpha(d, &m));
                assert!(
                    alpha >= previous,
                    "{foreground:?}: alpha falls at {true_alpha}"
                );
                previous = alpha;
                if alpha == 0 {
                    assert!(d <= m.ramp_start, "{foreground:?} {true_alpha}: {d}");
                    continue;
                }
                let floor = u8::try_from(rim::fit::gamut_floor(observed, key8)).expect("a byte");
                let alpha = if alpha < u8::MAX {
                    alpha.max(floor)
                } else {
                    alpha
                };
                let stored = rim::fit::unmix(observed, key8, alpha);
                if alpha == u8::MAX {
                    assert_eq!(stored, observed);
                    continue;
                }
                let back = rim::fit::mix(stored, key8, i64::from(alpha));
                for c in 0..3 {
                    assert!(
                        back[c].abs_diff(observed[c]) <= 2,
                        "{foreground:?} at {true_alpha}: {back:?} vs {observed:?}"
                    );
                }
            }
            assert_eq!(
                previous,
                u8::MAX,
                "{foreground:?}: the pure colour is opaque"
            );
        }
    }

    /// U-12: the gamut floor `α_g` of A3.5, hand-computed for three colours on `#FF00AA`, and on
    /// U-3's grid the stored pixel composited over the key (before despill, not rounded) is
    /// within ½ level of the observed colour.
    #[test]
    fn u12_the_gamut_floor_keeps_the_unmix_in_gamut() {
        let spec = test_spec();
        let key = spec.key.srgb;
        // (200, 100, 170): R 55·255/255 = 55, G 100·255/255 = 100, B equal: 100.
        assert_eq!(rim::fit::gamut_floor([200, 100, 170], key), 100);
        // (128, 128, 128): R 127, G 128, B ⌈42·255/170⌉ = 63: 128.
        assert_eq!(rim::fit::gamut_floor([128, 128, 128], key), 128);
        // (255, 0, 255): B 85·255/85 = 255.
        assert_eq!(rim::fit::gamut_floor([255, 0, 255], key), 255);
        assert_eq!(rim::fit::gamut_floor(key, key), 0);
        let m = key_measurement(&spec);
        for foreground in foregrounds(&spec) {
            for step in 1..20 {
                let observed = mix_encoded(foreground, key, step as f32 / 20.0);
                let ramp = quantise(ramp_alpha(distance(observed, key), &m));
                let floor = u8::try_from(rim::fit::gamut_floor(observed, key)).expect("a byte");
                let alpha = ramp.max(floor);
                if alpha == 0 || alpha == u8::MAX {
                    continue;
                }
                let stored = rim::fit::unmix(observed, key, alpha);
                for c in 0..3 {
                    let back = f64::from(key[c])
                        + f64::from(alpha) * (f64::from(stored[c]) - f64::from(key[c])) / 255.0;
                    assert!(
                        (back - f64::from(observed[c])).abs() <= 0.5,
                        "{foreground:?} at {step}/20, alpha {alpha}: {back} vs {observed:?}"
                    );
                }
            }
        }
    }

    /// U-11: the chroma-reach rule (A3.3), with the library path's reach of 1 pixel. (a) A grey
    /// box on the key with a one-pixel band of key-luma pixels carrying 20 % of the key's chroma
    /// toward grey: the band is `Bleed`, alpha 0. (b) A key-luma unit pixel at depth 1 whose
    /// colour equals a deeper donor's stays 255. (c) The same band next to an iso-luminant part
    /// with no luma edge within `r_c` is not `Bleed`. `r_c` for both geometries and `n_Y`'s floor
    /// are pinned in `measure`'s tests.
    #[test]
    fn u11_the_chroma_reach_rule_clears_backdrop_bleed_only() {
        let mut spec = test_spec();
        spec.key_in_unit_max_share = 1.0;
        let key = spec.key.srgb;
        let inputs = test_inputs();
        // Y′(K) with chroma scaled by 0.8 about it: Y′ + 0.8·(K − Y′) per channel.
        let key_luma = f64::from(inputs.luma(key)) / 65_536.0;
        let band = key.map(|k| (key_luma + 0.8 * (f64::from(k) - key_luma)).round() as u8);
        assert!(
            inputs.luma(band).abs_diff(inputs.luma(key)) <= 65_536,
            "{band:?}"
        );
        let grey = [128, 128, 128];
        let iso = [96, 96, 96];
        assert!(inputs.luma(iso).abs_diff(inputs.luma(key)) <= 65_536);
        let mut frame = canvas(96, 64, key);
        fill(&mut frame, (10, 10), (20, 20), grey);
        fill(&mut frame, (9, 9), (22, 1), band);
        fill(&mut frame, (60, 10), (20, 20), iso);
        fill(&mut frame, (59, 9), (22, 1), band);
        fill(&mut frame, (40, 40), (20, 14), iso);
        fill(&mut frame, (60, 40), (14, 14), [220, 220, 220]);
        let m = measure::measure_key(
            std::slice::from_ref(&frame),
            &spec.key,
            &spec,
            inputs,
            "u11",
        )
        .expect("measures");
        let (out, cases) = key_frame_with_cases(&frame, &m, &spec, ("u11", 0)).expect("keys");
        let at = |x: u32, y: u32| (y * 96 + x) as usize;
        for x in 10..30 {
            assert_eq!(cases[at(x, 9)], RimCase::Bleed, "band ({x}, 9)");
            assert_eq!(out.get_pixel(x, 9)[3], 0, "band ({x}, 9)");
        }
        for x in 61..79 {
            assert_ne!(cases[at(x, 9)], RimCase::Bleed, "no luma edge: ({x}, 9)");
        }
        // (b) The iso-luminant box's top row at (41..58, 40) is at depth 1, and its right end
        // touches the light box (a luma edge within r_c): it stays opaque.
        for x in 56..60 {
            assert_eq!(out.get_pixel(x, 40)[3], 255, "iso-luminant ({x}, 40)");
            assert_ne!(cases[at(x, 40)], RimCase::Bleed);
        }
    }

    /// A 40×40 frame of the key with a 16×16 block of `foreground` whose one-pixel border is the
    /// encoded mix at `true_alpha`: (frame, the border's pixel indices).
    fn rim_frame(key: [u8; 3], foreground: [u8; 3], true_alpha: f32) -> (RgbaImage, Vec<usize>) {
        let mut frame = canvas(40, 40, key);
        fill(&mut frame, (12, 12), (16, 16), foreground);
        let ring = mix_encoded(foreground, key, true_alpha);
        let mut border = Vec::new();
        for y in 12..28_u32 {
            for x in 12..28_u32 {
                if x == 12 || y == 12 || x == 27 || y == 27 {
                    frame.put_pixel(x, y, rgba(ring));
                    border.push((y * 40 + x) as usize);
                }
            }
        }
        (frame, border)
    }

    /// U-8 (A3.7's colour bound; plan Amendment 5 reports the alpha, colour, fitted and
    /// off-rim clauses and asserts the snap clauses): exact recovery at the rim. A frame with an interior of foreground F, a one-pixel rim
    /// of the encoded mix `αF + (1 − α)K` and the key beyond, for U-3's seven foregrounds and 21
    /// fractions: every rim pixel is fitted; above the snap `|α − α_true| ≤ 1` step and F is
    /// within 2/255 per channel; below the snap α = 0; above `1 − s` α = 255
    /// (`s = t₀ / d(F)`). Within one step of either snap threshold, either side is allowed.
    #[test]
    fn u8_a_one_pixel_rim_of_a_straight_mix_is_recovered_exactly() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let m = key_measurement(&spec);
        let mut worst = (0.0_f32, 0_u8, String::new());
        // Plan Amendment 5 (Q0158 (a)): the clauses that 8-bit storage and the ramp cannot meet
        // are reported, each with its bound; the snap clauses stay asserted.
        let mut reported: std::collections::BTreeMap<&str, (usize, String)> =
            std::collections::BTreeMap::new();
        let mut report = |clause: &'static str, at: String| {
            let entry = reported.entry(clause).or_insert((0, at));
            entry.0 += 1;
        };
        for foreground in foregrounds(&spec) {
            let share = m.ramp_start / distance(foreground, key);
            let (low, high) = (255.0 * share, 255.0 * (1.0 - share));
            for step in 0..=20 {
                let true_alpha = step as f32 / 20.0;
                let target = 255.0 * true_alpha;
                let (frame, border) = rim_frame(key, foreground, true_alpha);
                let (out, cases) =
                    key_frame_with_cases(&frame, &m, &spec, ("u8", 0)).expect("keys");
                for index in border {
                    let pixel = out.as_raw()[4 * index..4 * index + 4].to_vec();
                    let alpha = pixel[3];
                    let at = format!("{foreground:?} at {true_alpha}, pixel {index}: {pixel:?}");
                    if cases[index] == RimCase::NotRim {
                        assert_eq!(alpha, 0, "a pixel off the rim keeps alpha 0: {at}");
                        if target > low + 1.0 {
                            report(
                                "off the rim above the snap (bound: alpha within 1 step)",
                                at,
                            );
                        }
                        continue;
                    }
                    if cases[index] != RimCase::Fitted {
                        report(
                            "rim pixel not fitted (bound: every rim pixel fitted)",
                            format!("{:?} {at}", cases[index]),
                        );
                        continue;
                    }
                    if target < low - 1.0 {
                        assert_eq!(alpha, 0, "below the snap: {at}");
                    } else if target > high + 1.0 {
                        assert_eq!(alpha, 255, "above the snap: {at}");
                    } else if target > low + 1.0 && target < high - 1.0 {
                        let error = (f32::from(alpha) - target).abs();
                        let colour = (0..3)
                            .map(|c| pixel[c].abs_diff(foreground[c]))
                            .max()
                            .unwrap_or(0);
                        if (error, colour) > (worst.0, worst.1) {
                            worst = (error, colour, at.clone());
                        }
                        if error > 1.0 {
                            report("alpha off by more than 1 step", format!("{error} {at}"));
                        }
                        // A3.7: the unmix divides the observed colour's rounding (½ level) and
                        // the alpha bound (1 step) by α, plus the final rounding.
                        for c in 0..3 {
                            let offset = (f32::from(foreground[c]) - f32::from(key[c])).abs();
                            let bound = (0.5 * 255.0 + offset) / f32::from(alpha) + 0.5;
                            let off = f32::from(pixel[c].abs_diff(foreground[c]));
                            if off > bound {
                                report(
                                    "colour beyond the A3.7 bound",
                                    format!("{off} > {bound} {at}"),
                                );
                            }
                        }
                    }
                }
            }
        }
        println!(
            "U-8 worst: alpha {:.2} steps, colour {} ({})",
            worst.0, worst.1, worst.2
        );
        for (clause, (count, first)) in &reported {
            println!("U-8 reported (Amendment 5): {clause}: {count} px, first {first}");
        }
    }

    /// U-9: refinement never removes a pixel that is its own foreground. On U-4's dark plate and
    /// a grey box, every pixel equal to a donor colour is opaque, no pixel deeper than
    /// `despill_band_px` (an opaque pixel the refinement does not reach) changes a byte, and no
    /// pixel's alpha is below its D-6 alpha except a fitted or bleed pixel (A3.4).
    #[test]
    fn u9_refinement_keeps_every_pixel_that_is_its_own_foreground() {
        let mut spec = test_spec();
        spec.edge_margin_permille = 0;
        let key = spec.key.srgb;
        let dark = [0x20, 0x20, 0x20];
        let grey = [128, 128, 128];
        let mut frame = canvas(96, 96, key);
        fill(&mut frame, (30, 30), (36, 36), grey);
        fill(&mut frame, (20, 40), (10, 16), dark);
        fill(&mut frame, (0, 46), (20, 2), dark);
        let m = measure::measure_key(
            std::slice::from_ref(&frame),
            &spec.key,
            &spec,
            test_inputs(),
            "u9",
        )
        .expect("measures");
        let matte = alpha::frame_alpha(
            &frame,
            &m,
            &spec,
            &mut alpha::FrameScratch::default(),
            ("u9", 0),
        )
        .expect("keys");
        let (out, cases) = key_frame_with_cases(&frame, &m, &spec, ("u9", 0)).expect("keys");
        let mut rim = 0;
        for (index, (before, after)) in frame.pixels().zip(out.pixels()).enumerate() {
            let rgb = [before[0], before[1], before[2]];
            // A3.4: no pixel's alpha is below α₆ except a fitted or bleed pixel.
            let explained = matches!(cases[index], RimCase::Fitted | RimCase::Bleed);
            assert!(
                after[3] >= matte.alpha[index] || explained,
                "pixel {index} fell below alpha6 without an explanation"
            );
            if rgb == dark || rgb == grey {
                assert_eq!(after[3], 255, "pixel {index} equals a donor colour");
            }
            if cases[index] == RimCase::NotRim && matte.alpha[index] == u8::MAX {
                assert_eq!(before, after, "pixel {index} off the rim changed");
            }
            rim += usize::from(cases[index] != RimCase::NotRim);
        }
        assert!(rim > 300, "the rim is exercised: {rim}");
    }

    /// U-4: the regression of review finding F-1. A dark plate touches the silhouette and is
    /// 4-connected to the frame border through other dark pixels; on the key every pixel of it
    /// is opaque. (The branch's rule grew background from the border through pixels near a
    /// dark backdrop, `d < 0.14`, and removed the plate: that is the documented failure; only
    /// the v2 assertion is kept.)
    #[test]
    fn u4_a_dark_plate_touching_the_silhouette_and_the_border_stays_opaque() {
        let mut spec = test_spec();
        spec.edge_margin_permille = 0;
        let key = spec.key.srgb;
        let dark = [0x20, 0x20, 0x20];
        let mut frame = canvas(96, 96, key);
        fill(&mut frame, (30, 30), (36, 36), [128, 128, 128]);
        fill(&mut frame, (20, 40), (10, 16), dark);
        fill(&mut frame, (0, 46), (20, 2), dark);
        let keyed =
            key_clip(&[frame], &spec.key, &spec, test_inputs(), "u4").expect("the frame keys");
        let out = &keyed.frames[0];
        for y in 40..56 {
            for x in 20..30 {
                assert_eq!(alpha_at(out, x, y), 255, "plate pixel ({x}, {y})");
            }
        }
        for y in 46..48 {
            for x in 0..20 {
                assert_eq!(alpha_at(out, x, y), 255, "strip pixel ({x}, {y})");
            }
        }
        assert_eq!(alpha_at(out, 80, 10), 0);
        assert_eq!(
            *out.get_pixel(80, 10),
            Rgba([0, 0, 0, 0]),
            "canonical transparency"
        );
    }

    /// The measured key of the single frame `frame` under `spec`.
    fn measured(frame: &RgbaImage, spec: &MatteSpec, clip: &str) -> KeyMeasurement {
        measure::measure_key(
            std::slice::from_ref(frame),
            &spec.key,
            spec,
            test_inputs(),
            clip,
        )
        .expect("measures")
    }

    /// The D-6 matte of the single frame `frame`, keyed on its own measured key.
    fn frame_matte(
        frame: &RgbaImage,
        spec: &MatteSpec,
        clip: &str,
    ) -> Result<(KeyMeasurement, alpha::FrameMatte), MatteError> {
        let m = measured(frame, spec, clip);
        let matte = alpha::frame_alpha(
            frame,
            &m,
            spec,
            &mut alpha::FrameScratch::default(),
            (clip, 0),
        )?;
        Ok((m, matte))
    }

    /// U-5 as Amendment 7 (A7.4) restates it: pure-key enclosed regions of 1, 4, 9, 63 and 65
    /// pixels are holes with alpha 0 at their core, whatever their size (the 63-pixel case and
    /// the smaller ones were forced opaque by version 3's size test); a flat enclosed region
    /// 0.035 from the key, with no pixel within `t₀`, is forced opaque (H-1 fails); the
    /// background is unchanged. R-4's share is relaxed here; U-6 and U-14 test it.
    #[test]
    fn u5_enclosed_backdrop_is_a_hole_at_any_size_and_flat_near_key_colour_is_opaque() {
        let mut spec = test_spec();
        spec.key_in_unit_max_share = 1.0;
        let key = spec.key.srgb;
        let near_key = colour_at(key, [128, 128, 128], 0.035);
        let mut frame = canvas(128, 128, key);
        fill(&mut frame, (20, 20), (88, 88), [128, 128, 128]);
        // (corner, size, a core pixel) of each pure-key region.
        let holes = [
            ((30, 30), (1, 1), (30, 30)),
            ((40, 30), (2, 2), (40, 30)),
            ((50, 30), (3, 3), (51, 31)),
            ((60, 30), (9, 7), (64, 33)),  // 63 px
            ((30, 50), (13, 5), (36, 52)), // 65 px
        ];
        for (corner, size, _) in holes {
            fill(&mut frame, corner, size, key);
        }
        fill(&mut frame, (30, 70), (8, 8), near_key); // 64 px, no pixel within t₀
        let (m, matte) = frame_matte(&frame, &spec, "u5").expect("keys");
        assert!(distance(near_key, key) > m.ramp_start);
        let at = |x: u32, y: u32| (y * 128 + x) as usize;
        for (_, (w, h), (x, y)) in holes {
            assert_eq!(matte.class[at(x, y)], PixelClass::Hole, "{w}x{h} region");
            assert_eq!(matte.alpha[at(x, y)], 0, "{w}x{h} region");
        }
        assert_eq!(matte.class[at(34, 74)], PixelClass::ForcedOpaque);
        assert_eq!(matte.alpha[at(34, 74)], 255);
        assert_eq!(matte.class[at(5, 5)], PixelClass::Background);
        assert_eq!(matte.alpha[at(5, 5)], 0);
    }

    /// The dark unit body of U-13 to U-15, far from the key.
    const RING_BODY: [u8; 3] = [0x1E, 0x3A, 0x2A];

    /// Width and height of U-13's ring fixture after the area filter.
    const RING_FRAME: (u32, u32) = (160, 120);

    /// How many source pixels make one fixture pixel along each axis.
    const RING_SUPERSAMPLE: u32 = 4;

    /// The pockets of the ring fixture: rings around discs of key of 2, 3, 5 and 8 px
    /// diameter, centred on pixel centres so each disc's core pixel is pure key after the area
    /// filter, as (centre pixel, diameter).
    const RING_POCKETS: [((u32, u32), f64); 4] = [
        ((30, 40), 2.0),
        ((55, 40), 3.0),
        ((80, 40), 5.0),
        ((110, 40), 8.0),
    ];

    /// The pixels of the 2 px slit between U-13's leg pair: `x` in `64..66`, `y` in `70..90`.
    const RING_SLIT: ((u32, u32), (u32, u32)) = ((64, 70), (2, 20));

    /// Whether the point `(u, v)`, in fixture pixels, lies on U-13's body.
    fn ring_body_at(u: f64, v: f64) -> bool {
        let on_ring = RING_POCKETS.iter().any(|((cx, cy), diameter)| {
            let (dx, dy) = (u - (f64::from(*cx) + 0.5), v - (f64::from(*cy) + 0.5));
            let r = (dx * dx + dy * dy).sqrt();
            r > diameter / 2.0 && r <= diameter / 2.0 + 4.0
        });
        // Two legs, x 60..64 and 66..70, joined above and below the slit between them.
        let legs = (60.0..70.0).contains(&u)
            && (66.0..94.0).contains(&v)
            && !((64.0..66.0).contains(&u) && (70.0..90.0).contains(&v));
        on_ring || legs
    }

    /// U-13's ring fixture: the body drawn at [`RING_SUPERSAMPLE`] times the size and reduced
    /// by D-1's area filter, so every pocket's rim carries real edge mixes.
    fn ring_fixture(key: [u8; 3]) -> RgbaImage {
        let (width, height) = RING_FRAME;
        let (big_w, big_h) = (width * RING_SUPERSAMPLE, height * RING_SUPERSAMPLE);
        let scale = f64::from(RING_SUPERSAMPLE);
        let mut rgb = Vec::with_capacity((big_w * big_h * 3) as usize);
        for y in 0..big_h {
            for x in 0..big_w {
                let (u, v) = ((f64::from(x) + 0.5) / scale, (f64::from(y) + 0.5) / scale);
                let colour = if ring_body_at(u, v) { RING_BODY } else { key };
                rgb.extend_from_slice(&colour);
            }
        }
        crate::canonical_decode::area_scale::AreaScaler::new((big_w, big_h), RING_FRAME)
            .expect("scaler")
            .scale(&rgb)
            .expect("scales")
    }

    /// U-13 (Amendment 7, A7.4): key pockets enclosed by a dark body's rings and between its
    /// legs, all below 64 px, are holes. Every pocket holding a pixel within `t₀` is `Hole`
    /// with alpha 0 there; every hole pixel keeps its ramp alpha; every pixel at least `t₁`
    /// from the key is opaque; R-4 passes; and after the rim refinement no stored opaque pixel
    /// lies within `t₁` of the key (no pink speck). Version 3 forced every pocket opaque and
    /// R-4 refused the frame.
    #[test]
    fn u13_key_pockets_between_rings_and_legs_are_holes_and_the_frame_keys() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let frame = ring_fixture(key);
        let (m, matte) = frame_matte(&frame, &spec, "u13").expect("R-4 passes");
        let width = RING_FRAME.0;
        let at = |x: u32, y: u32| (y * width + x) as usize;
        let mut cores = RING_POCKETS.map(|(centre, _)| centre).to_vec();
        let ((sx, sy), (sw, sh)) = RING_SLIT;
        cores.extend((sy..sy + sh).flat_map(|y| (sx..sx + sw).map(move |x| (x, y))));
        for (x, y) in cores {
            assert!(
                matte.distance[at(x, y)] <= m.ramp_start,
                "({x}, {y}) is pure key"
            );
            assert_eq!(matte.class[at(x, y)], PixelClass::Hole, "({x}, {y})");
            assert_eq!(matte.alpha[at(x, y)], 0, "({x}, {y})");
        }
        for (index, class) in matte.class.iter().enumerate() {
            let d = matte.distance[index];
            if *class != PixelClass::Background && d <= m.ramp_start {
                assert_eq!(*class, PixelClass::Hole, "pixel {index} holds the backdrop");
            }
            if *class == PixelClass::Hole {
                assert_eq!(
                    matte.alpha[index],
                    quantise(ramp_alpha(d, &m)),
                    "pixel {index}"
                );
            }
            if d >= m.ramp_end {
                assert_eq!(matte.alpha[index], u8::MAX, "pixel {index} is unit colour");
            }
        }
        let (out, _) = key_frame_with_cases(&frame, &m, &spec, ("u13", 0)).expect("keys");
        for (index, pixel) in out.pixels().enumerate() {
            if pixel[3] == u8::MAX {
                let d =
                    oklab_distance(oklab_from_srgb([pixel[0], pixel[1], pixel[2]]), m.key_oklab);
                assert!(
                    d >= m.ramp_end,
                    "stored opaque pixel {index} is {d} from the key"
                );
            }
        }
    }

    /// U-13's body as a solid 120×80 rectangle on the key, in a 160×120 frame, with `paint`
    /// drawn inside it.
    fn solid_body(key: [u8; 3], paint: impl FnOnce(&mut RgbaImage)) -> RgbaImage {
        let mut frame = canvas(RING_FRAME.0, RING_FRAME.1, key);
        fill(&mut frame, (20, 20), (120, 80), RING_BODY);
        paint(&mut frame);
        frame
    }

    /// The body's silhouette: every pixel of the solid rectangle.
    const SOLID_SILHOUETTE: u64 = 120 * 80;

    /// The R-4 refusal of `frame` under the plan's spec, as (ambiguous, largest blob).
    fn key_in_unit(frame: &RgbaImage, clip: &str) -> (u64, u64) {
        match frame_matte(frame, &test_spec(), clip) {
            Err(MatteError::KeyInUnit {
                ambiguous_px,
                silhouette_px,
                largest_blob_px,
                max_blob_px,
                ..
            }) => {
                assert_eq!(silhouette_px, SOLID_SILHOUETTE, "{clip}");
                assert_eq!(max_blob_px, 64, "{clip}");
                (ambiguous_px, largest_blob_px)
            }
            Err(other) => panic!("{clip}: refused by another rule: {other}"),
            Ok(_) => panic!("{clip}: keyed, but R-4 must refuse it"),
        }
    }

    /// U-14 (Amendment 7, A7.4): a unit that really holds key-near colour is still refused, one
    /// case per row of A7.3's table, each refusal with its numbers. Only a forced-opaque pixel
    /// below `t₁` can be an ambiguous pixel at 0.03 or at the key itself, so a count equal to
    /// the region's size shows the whole region was forced opaque. (a) A flat part at 0.07 is
    /// unit colour in R-4's band; (b) the same at 0.03, with no pixel within `t₀`, fails H-1;
    /// (c) a 20×20 key region crossed by a 1 px grid at 0.03 more than 2 px from the body fails
    /// H-2 (version 3 cut it as a hole: its median is the key); (d) a 2×30 stripe at 0.03 fails
    /// H-1 and is refused by R-4's share.
    #[test]
    fn u14_a_unit_holding_key_near_colour_is_still_refused() {
        let key = test_spec().key.srgb;
        let at_007 = colour_at(key, RING_BODY, 0.07);
        let at_003 = colour_at(key, RING_BODY, 0.03);

        let a = solid_body(key, |f| fill(f, (60, 50), (10, 10), at_007));
        assert_eq!(key_in_unit(&a, "u14a"), (100, 100), "(a)");

        let b = solid_body(key, |f| fill(f, (60, 50), (10, 10), at_003));
        assert_eq!(key_in_unit(&b, "u14b"), (100, 100), "(b)");

        // Grid lines at offsets 4, 8, 12 and 16 of the region, each spanning offsets 2 to 17:
        // every line pixel is at least 3 px from the body, inside the interior C°.
        let c = solid_body(key, |f| {
            fill(f, (60, 40), (20, 20), key);
            for offset in [4, 8, 12, 16] {
                fill(f, (62, 40 + offset), (16, 1), at_003);
                fill(f, (60 + offset, 42), (1, 16), at_003);
            }
        });
        assert_eq!(key_in_unit(&c, "u14c"), (400, 400), "(c)");

        let d = solid_body(key, |f| fill(f, (60, 40), (2, 30), at_003));
        assert_eq!(
            key_in_unit(&d, "u14d"),
            (60, 60),
            "(d): 60 px, share 60/9600"
        );
        let mut relaxed = test_spec();
        relaxed.key_in_unit_max_share = 1.0;
        let (_, matte) = frame_matte(&d, &relaxed, "u14d").expect("keys with the share relaxed");
        let width = RING_FRAME.0 as usize;
        for y in 40..70 {
            for x in 60..62 {
                assert_eq!(
                    matte.class[y * width + x],
                    PixelClass::ForcedOpaque,
                    "({x}, {y})"
                );
            }
        }
    }

    /// U-15 (Amendment 7, A7.4): H-2 against the backdrop's own noise. An enclosed 30×30 key
    /// region has the interior `C°` of the pixels more than 2 px from the body, 26×26 = 676
    /// px; the 99th percentile is the value of 0-based rank ⌈0.99·676⌉ − 1 = 669 in ascending
    /// order. With `k` interior pixels at `t₀ + 0.005` and the rest at the key, rank 669 falls
    /// on a key pixel exactly when 676 − k > 669, so (a) `k = 6` is a hole and (b) `k = 7` is
    /// forced opaque (refused by R-4: all 900 px, one blob). The boundary is the statistic's
    /// definition, not a fit.
    #[test]
    fn u15_h2_holds_at_six_noisy_interior_pixels_and_fails_at_seven() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let probe = solid_body(key, |f| fill(f, (60, 40), (30, 30), key));
        let t0 = measured(&probe, &spec, "u15").ramp_start;
        let noisy = colour_at(key, RING_BODY, t0 + 0.005);
        let with = |k: u32| {
            solid_body(key, |f| {
                fill(f, (60, 40), (30, 30), key);
                for i in 0..k {
                    // Offsets (2 + 3i, 12): inside the interior, not touching one another.
                    fill(f, (62 + 3 * i, 52), (1, 1), noisy);
                }
            })
        };
        let six = with(6);
        let (m, matte) = frame_matte(&six, &spec, "u15a").expect("(a) keys");
        assert!(distance(noisy, key) > m.ramp_start && distance(noisy, key) < m.ramp_end);
        let width = RING_FRAME.0 as usize;
        assert_eq!(matte.class[45 * width + 75], PixelClass::Hole, "(a)");
        assert_eq!(matte.class[52 * width + 62], PixelClass::Hole, "(a)");
        assert_eq!(key_in_unit(&with(7), "u15b"), (900, 900), "(b)");
    }

    fn refusal(frames: &[RgbaImage], spec: &MatteSpec) -> MatteError {
        key_clip(frames, &spec.key, spec, test_inputs(), "u6").expect_err("the clip is refused")
    }

    /// U-6: one synthetic case per refusal R-1 to R-5, each with its measured numbers.
    #[test]
    fn u6_every_refusal_names_its_rule_and_numbers() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let grey = [128, 128, 128];

        let r1 = refusal(&[canvas(64, 36, [0, 0, 0])], &spec);
        assert!(
            matches!(&r1, MatteError::KeyMismatch { measured_srgb: [0, 0, 0], distance, .. } if (*distance - 0.715).abs() < 0.01),
            "{r1}"
        );

        let shifted = colour_at(key, [255, 255, 255], 0.05);
        let mut noisy = canvas(64, 64, key);
        fill(&mut noisy, (0, 0), (64, 1), shifted);
        let r2 = refusal(&[noisy], &spec);
        assert!(
            matches!(&r2, MatteError::BackdropNotUniform { frame: None, measured, .. } if *measured >= 0.05),
            "{r2}"
        );

        let drifted = colour_at(key, [255, 255, 255], 0.02);
        let mut frames = vec![canvas(16, 16, key); 101];
        frames[50] = canvas(16, 16, drifted);
        let r2_frame = refusal(&frames, &spec);
        assert!(
            matches!(
                &r2_frame,
                MatteError::BackdropNotUniform {
                    frame: Some(50),
                    ..
                }
            ),
            "{r2_frame}"
        );

        let mut at_edge = canvas(64, 64, key);
        fill(&mut at_edge, (40, 20), (23, 20), grey);
        let r3 = refusal(&[at_edge], &spec);
        assert!(
            matches!(
                &r3,
                MatteError::UnitAtEdge {
                    frame: 0,
                    x: 61,
                    y: 20,
                    margin_px: 3,
                    ..
                }
            ),
            "{r3}"
        );

        let pinkish = colour_at(key, grey, 0.075);
        let mut pink_inside = canvas(96, 96, key);
        fill(&mut pink_inside, (20, 20), (56, 56), grey);
        fill(&mut pink_inside, (40, 40), (16, 16), pinkish);
        let r4 = refusal(&[pink_inside], &spec);
        assert!(
            matches!(
                &r4,
                MatteError::KeyInUnit {
                    ambiguous_px: 256,
                    largest_blob_px: 256,
                    ..
                }
            ),
            "{r4}"
        );

        let mut tiny = canvas(128, 128, key);
        fill(&mut tiny, (60, 60), (2, 2), grey);
        let r5 = refusal(&[tiny], &spec);
        assert!(
            matches!(&r5, MatteError::CoverageOutOfRange { coverage, .. } if *coverage < spec.coverage_min),
            "{r5}"
        );
        let mut full = canvas(100, 100, key);
        fill(&mut full, (5, 5), (90, 90), grey);
        let r5_full = refusal(&[full], &spec);
        assert!(
            matches!(&r5_full, MatteError::CoverageOutOfRange { coverage, .. } if *coverage > spec.coverage_max),
            "{r5_full}"
        );
    }

    /// The key-ward chroma component of an sRGB colour.
    fn along_key(colour: [u8; 3], key: [u8; 3]) -> f32 {
        let k = oklab_from_srgb(key);
        let c = oklab_from_srgb(colour);
        let norm = (k[1] * k[1] + k[2] * k[2]).sqrt();
        (c[1] * k[1] + c[2] * k[2]) / norm
    }

    /// U-7 as Amendment 3 restates it (A3.6): a rim pixel tinted toward the key loses tint;
    /// (a) a red pixel 0.2 from the key on the rim of a red part wide enough for donors of its
    /// own colour keeps its colour within 1/255; (b) a lone red pixel on a grey rim, with no
    /// donor of its colour, is limited to the key-ward chroma of its window's donors (grey);
    /// (c) a tinted pixel 4 px inside the unit is unchanged. (b) is reported, not asserted
    /// (plan Amendment 5).
    #[test]
    fn u7_despill_acts_only_on_the_rim_and_is_limited_by_the_donors() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let grey = [128, 128, 128];
        let tinted = colour_at(key, grey, 0.075);
        // Heat red-orange #FF4500, 0.201 from the key (plan §3.2).
        let red = [0xFF, 0x45, 0x00];
        assert!(
            (distance(red, key) - 0.201).abs() < 0.002,
            "{}",
            distance(red, key)
        );
        let mut frame = canvas(96, 96, key);
        fill(&mut frame, (20, 20), (56, 56), grey);
        fill(&mut frame, (20, 48), (1, 1), tinted);
        fill(&mut frame, (20, 30), (1, 1), red);
        fill(&mut frame, (24, 60), (1, 1), tinted);
        fill(&mut frame, (60, 30), (16, 10), red);
        let keyed = key_clip(&[frame], &spec.key, &spec, test_inputs(), "u7").expect("keys");
        let out = &keyed.frames[0];

        let rim = out.get_pixel(20, 48);
        assert_eq!(rim[3], 255);
        let rim_rgb = [rim[0], rim[1], rim[2]];
        assert!(
            along_key(rim_rgb, key) < along_key(tinted, key),
            "{rim_rgb:?} keeps the tint of {tinted:?}"
        );

        for (x, y) in [(75, 30), (75, 35), (70, 30)] {
            let kept = out.get_pixel(x, y);
            for c in 0..3 {
                assert!(
                    kept[c].abs_diff(red[c]) <= 1,
                    "({x}, {y}): {kept:?} vs {red:?}"
                );
            }
        }
        // (b) is a reported measurement (plan Amendment 5, Q0158 (a)).
        let lone = out.get_pixel(20, 30);
        let lone_kappa = along_key([lone[0], lone[1], lone[2]], key);
        let bound = along_key(grey, key) + 0.01;
        println!(
            "U-7 (b) reported (Amendment 5): lone red pixel {lone:?}, key-ward chroma {lone_kappa:.4}, bound {bound:.4}{}",
            if lone_kappa <= bound { "" } else { " (over)" }
        );
        assert_eq!(
            *out.get_pixel(24, 60),
            rgba(tinted),
            "4 px inside is untouched"
        );
        assert_eq!(*out.get_pixel(40, 40), rgba(grey), "the body is untouched");
    }

    #[test]
    fn padding_carries_the_edge_colour_into_the_transparent_band_and_no_farther() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let mut frame = canvas(96, 96, key);
        fill(&mut frame, (30, 30), (36, 36), [128, 128, 128]);
        let keyed = key_clip(&[frame], &spec.key, &spec, test_inputs(), "pad").expect("keys");
        let out = &keyed.frames[0];
        assert_eq!(
            *out.get_pixel(27, 40),
            Rgba([128, 128, 128, 0]),
            "3 px out: padded"
        );
        assert_eq!(
            *out.get_pixel(26, 40),
            Rgba([128, 128, 128, 0]),
            "4 px out: padded"
        );
        assert_eq!(
            *out.get_pixel(25, 40),
            Rgba([0, 0, 0, 0]),
            "5 px out: canonical"
        );
        assert_eq!(keyed.coverage_permille, 1296 * 1000 / (96 * 96));
    }

    #[test]
    fn the_same_frames_key_to_the_same_bytes() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let mut frame = canvas(96, 96, key);
        fill(&mut frame, (30, 30), (36, 36), [90, 120, 140]);
        fill(&mut frame, (29, 40), (1, 10), mix([90, 120, 140], key, 0.4));
        let first = key_clip(&[frame.clone()], &spec.key, &spec, test_inputs(), "a").expect("keys");
        let second = key_clip(&[frame], &spec.key, &spec, test_inputs(), "b").expect("keys");
        assert_eq!(first, second);
    }
}
