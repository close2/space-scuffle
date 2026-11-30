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
//!   topology that may only add opacity (D-6), and the refusals R-3 to R-5.
//! - [`refine`]: unmixing, band-limited despill and edge padding (D-7).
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
//! - **Opacity is never taken away.** A pixel at least `t₁` from the key is opaque, whatever
//!   its darkness, position or connectivity (D-6; the fix of review finding F-1).
//! - **Host-independent.** Only IEEE-exact `f32` operations (`+ − × ÷ sqrt`) in a fixed order,
//!   integer arithmetic and the checked-in tables of `canonical_decode::colour` run here, so a
//!   clip gives the same bytes on every host.
//! - **Canonical transparency.** A pixel with alpha 0 is `(0, 0, 0, 0)` unless it lies within
//!   the padding of a visible pixel (D-7).

pub mod alpha;
mod grid;
pub mod measure;
pub mod record;
pub mod refine;
pub mod spec;

pub use measure::KeyMeasurement;
pub use record::{LegacyMatteOutcome, LegacyMatteRecord, OpaqueReason, StateMatte};
pub use spec::{ClipMatte, KeySpec, MatteSpec};

use image::RgbaImage;

/// Version of the matte algorithm. It is part of every keyed state's
/// [`MatteSpec::clip_sha256`], so a change of the algorithm changes the recorded hash and
/// `rebake --changed-only` re-bakes the atlas (D-10). Version 1 was the branch's matte.
pub const MATTE_ALGORITHM_VERSION: u32 = 2;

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
        /// `hole_min_px`.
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
    /// Opaque pixels (alpha 255) per mille of all pixels of all frames, rounded down.
    pub coverage_permille: u32,
}

/// Keys one clip: measures its key on the border of `frames` (D-3), pulls each frame's alpha
/// (D-4 to D-6), and unmixes, despills and pads it (D-7).
///
/// `frames` are the clip's own pixels as the canonical decode and the seam repair left them,
/// before any bar is added. `key` is the declared key of this clip ([`MatteSpec::treatment`]),
/// `clip` names it in errors.
///
/// # Errors
/// [`MatteError::NoFrames`], [`MatteError::FrameSizeMismatch`], and the refusals R-1 to R-5.
pub fn key_clip(
    frames: &[RgbaImage],
    key: &KeySpec,
    spec: &MatteSpec,
    clip: &str,
) -> Result<KeyedClip, MatteError> {
    let measurement = measure::measure_key(frames, key, spec, clip)?;
    let mut scratch = alpha::FrameScratch::default();
    let mut keyed = Vec::with_capacity(frames.len());
    let mut opaque = 0_u64;
    let mut total = 0_u64;
    for (index, frame) in frames.iter().enumerate() {
        let matte = alpha::frame_alpha(frame, &measurement, spec, &mut scratch, (clip, index))?;
        opaque += matte.opaque_px;
        total += u64::from(frame.width()) * u64::from(frame.height());
        keyed.push(refine::refine_frame(
            frame,
            &matte,
            &measurement,
            spec,
            &mut scratch,
        ));
    }
    let coverage_permille =
        u32::try_from(opaque * u64::from(PER_MILLE) / total.max(1)).unwrap_or(u32::MAX);
    Ok(KeyedClip {
        frames: keyed,
        measurement,
        coverage_permille,
    })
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
        hole_min_px: 64,
        foreground_radius_px: 6,
        rim_fit_margin: 0.02,
        key_in_unit_clearance_px: 2,
        key_in_unit_max_share: 0.001,
        coverage_min: 0.005,
        coverage_max: 0.8,
        per_clip: std::collections::BTreeMap::new(),
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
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
        KeyMeasurement::new(oklab_from_srgb(spec.key.srgb), 0.0, spec)
    }

    fn alpha_at(frame: &RgbaImage, x: u32, y: u32) -> u8 {
        frame.get_pixel(x, y)[3]
    }

    /// U-3. Under D-5 the ramp maps distance, not the mix fraction, to alpha, so the true `α`
    /// and `F` of a straight mix cannot be recovered when `|F − K| > t₁` (As built, WP-M2).
    /// What unmixing guarantees, and what is checked here, is that the stored pixel composited
    /// over the key gives the observed colour back within 2/255, that a mix the ramp calls
    /// backdrop lies within the noise floor, and that an unmixed pure foreground is exact.
    #[test]
    fn u3_straight_mixes_unmix_and_composite_back_to_the_observed_colour() {
        let spec = test_spec();
        let key = spec.key.srgb;
        let m = key_measurement(&spec);
        let near_separation = colour_at(key, [255, 255, 255], spec.separation_min + 0.005);
        let foregrounds = [
            [16, 16, 16],
            [200, 200, 200],
            [0, 90, 255],
            [255, 160, 0],
            [40, 200, 60],
            [130, 20, 200],
            near_separation,
        ];
        for foreground in foregrounds {
            let mut previous = 0_u8;
            for step in 0..=20 {
                let true_alpha = step as f32 / 20.0;
                let observed = mix(foreground, key, true_alpha);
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
                if alpha == u8::MAX {
                    continue;
                }
                let [r, g, b] = observed;
                let stored = refine::unmix(Rgba([r, g, b, alpha]), m.key_linear);
                let a = f32::from(alpha) / 255.0;
                for c in 0..3 {
                    let back = linear_to_srgb(
                        a * srgb_to_linear(stored[c]) + (1.0 - a) * m.key_linear[c].clamp(0.0, 1.0),
                    );
                    assert!(
                        back.abs_diff(observed[c]) <= 2,
                        "{foreground:?} at {true_alpha}: {back} vs {}",
                        observed[c]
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
        let keyed = key_clip(&[frame], &spec.key, &spec, "u4").expect("the frame keys");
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

    /// U-5: an enclosed backdrop region of `hole_min_px + 1` pixels is a hole, one of
    /// `hole_min_px − 1` is opaque, and an enclosed near-key region whose median distance
    /// exceeds `t₀` is opaque. R-4's share is relaxed here; U-6 tests it.
    #[test]
    fn u5_holes_large_and_backdrop_like_stay_transparent_the_rest_opaque() {
        let mut spec = test_spec();
        spec.key_in_unit_max_share = 1.0;
        let key = spec.key.srgb;
        let near_key = colour_at(key, [128, 128, 128], 0.035);
        let mut frame = canvas(128, 128, key);
        fill(&mut frame, (20, 20), (88, 88), [128, 128, 128]);
        fill(&mut frame, (30, 30), (13, 5), key); // 65 = hole_min_px + 1
        fill(&mut frame, (60, 30), (9, 7), key); // 63 = hole_min_px − 1
        fill(&mut frame, (30, 70), (8, 8), near_key); // 64, median above t₀
        let m = measure::measure_key(std::slice::from_ref(&frame), &spec.key, &spec, "u5")
            .expect("measures");
        let matte = alpha::frame_alpha(
            &frame,
            &m,
            &spec,
            &mut alpha::FrameScratch::default(),
            ("u5", 0),
        )
        .expect("keys");
        let at = |x: u32, y: u32| (y * 128 + x) as usize;
        assert_eq!(matte.class[at(35, 32)], PixelClass::Hole);
        assert_eq!(matte.alpha[at(35, 32)], 0);
        assert_eq!(matte.class[at(64, 33)], PixelClass::ForcedOpaque);
        assert_eq!(matte.alpha[at(64, 33)], 255);
        assert_eq!(matte.class[at(34, 74)], PixelClass::ForcedOpaque);
        assert_eq!(matte.alpha[at(34, 74)], 255);
        assert_eq!(matte.class[at(5, 5)], PixelClass::Background);
    }

    fn refusal(frames: &[RgbaImage], spec: &MatteSpec) -> MatteError {
        key_clip(frames, &spec.key, spec, "u6").expect_err("the clip is refused")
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

    /// U-7: a rim pixel tinted toward the key loses tint, a red pixel 0.2 from the key keeps its
    /// colour within 1/255, and a tinted pixel 4 px inside the unit is unchanged.
    #[test]
    fn u7_despill_acts_only_on_the_rim_and_only_near_the_key() {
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
        let keyed = key_clip(&[frame], &spec.key, &spec, "u7").expect("keys");
        let out = &keyed.frames[0];

        let rim = out.get_pixel(20, 48);
        assert_eq!(rim[3], 255);
        let rim_rgb = [rim[0], rim[1], rim[2]];
        assert!(
            along_key(rim_rgb, key) < along_key(tinted, key),
            "{rim_rgb:?} keeps the tint of {tinted:?}"
        );

        let kept = out.get_pixel(20, 30);
        for c in 0..3 {
            assert!(kept[c].abs_diff(red[c]) <= 1, "{kept:?} vs {red:?}");
        }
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
        let keyed = key_clip(&[frame], &spec.key, &spec, "pad").expect("keys");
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
        let first = key_clip(&[frame.clone()], &spec.key, &spec, "a").expect("keys");
        let second = key_clip(&[frame], &spec.key, &spec, "b").expect("keys");
        assert_eq!(first, second);
    }
}
