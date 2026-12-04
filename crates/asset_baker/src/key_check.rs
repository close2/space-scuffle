//! `asset_baker key-check`: how far a clip's or a still's backdrop is from the matte's key
//! (plan `docs/plans/2026-12-03-swarm-media.md`, Amendment 1, A1.4 item 2; bars P and C of
//! A1.5).
//!
//! # Responsibility
//! [`key_check`] decodes a clip (every frame) or a still with the canonical decode at its
//! native size, the whole frame and no letterbox (matte plan D-3 step 1), and measures the
//! border band with the matte's own code ([`crate::matte::measure::border_figures`]): the
//! measured key in sRGB and OKLab, R-1's distance to the declared key, R-2's border p99, and
//! for a clip the largest per-frame drift of the border median. [`KeyCheckReport::checks`]
//! pairs each figure with its limit from `media_style.ron`'s `matte` section and a verdict.
//!
//! # How it fits
//! It is the free check of a start picture (bar P) and of a pinned clip (bar C) before any bake,
//! so a backdrop the matte would refuse is caught for the price of a decode. The bake itself
//! (`bake-unit-videos`) stays the authority: it measures the kept frames at the bake's scale
//! and framing, which differ slightly from the native frame measured here.
//!
//! # Invariants
//! - No second implementation: the band, median, percentile and distance are the matte's.
//! - Every limit comes from data (`matte.key`, `matte.uniformity_p99`); none is taken from the
//!   command line, and nothing is written.

use crate::canonical_decode::{decode_clip, probe_stream, DecodeRequest};
use crate::error::BakerError;
use crate::framing::BakeFraming;
use crate::matte::measure::{border_figures, BorderFigures};
use crate::matte::MatteSpec;
use std::fmt::Write as _;
use std::path::Path;

/// What is checked: a clip (every frame) or one still picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySubject<'a> {
    /// A clip; every frame is decoded.
    Clip(&'a Path),
    /// A PNG or JPEG still.
    Still(&'a Path),
}

/// One figure of a [`KeyCheckReport`] against its limit.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyCheckLine {
    /// What is measured, with the rule it belongs to.
    pub name: &'static str,
    /// The measured value (OKLab distance).
    pub measured: f32,
    /// The largest value that passes.
    pub limit: f32,
    /// Where the limit comes from.
    pub limit_source: &'static str,
    /// Extra context, such as the frame of the largest drift.
    pub note: Option<String>,
}

impl KeyCheckLine {
    /// Whether the measured value is within the limit.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.measured <= self.limit
    }
}

/// What [`key_check`] measured.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyCheckReport {
    /// Frames measured (1 for a still).
    pub frames: usize,
    /// Size of the measured frames, in pixels.
    pub size: (u32, u32),
    /// Whether the subject is a clip (the per-frame drift applies).
    pub is_clip: bool,
    /// The border figures.
    pub figures: BorderFigures,
    /// The declared key, sRGB bytes.
    pub declared_srgb: [u8; 3],
    /// R-1's tolerance.
    pub declared_tolerance: f32,
    /// R-2's limit on the border p99.
    pub uniformity_p99: f32,
}

impl KeyCheckReport {
    /// Every figure with its limit: R-1's distance, R-2's p99 and, for a clip, R-2's per-frame
    /// drift, whose limit is the clip's own noise `n` (D-3 step 5).
    #[must_use]
    pub fn checks(&self) -> Vec<KeyCheckLine> {
        let mut lines = vec![
            KeyCheckLine {
                name: "R-1 distance of the measured key to the declared key",
                measured: self.figures.declared_distance,
                limit: self.declared_tolerance,
                limit_source: "matte.key.declared_tolerance",
                note: None,
            },
            KeyCheckLine {
                name: "R-2 border p99 (noise n)",
                measured: self.figures.noise,
                limit: self.uniformity_p99,
                limit_source: "matte.uniformity_p99",
                note: None,
            },
        ];
        if self.is_clip {
            let (frame, drift) = self.figures.largest_drift.unwrap_or((0, 0.0));
            lines.push(KeyCheckLine {
                name: "R-2 largest per-frame drift of the border median",
                measured: drift,
                limit: self.figures.noise,
                limit_source: "the clip's own noise n",
                note: Some(format!("frame {frame} of {}", self.frames)),
            });
        }
        lines
    }

    /// Whether every check passes.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.checks().iter().all(KeyCheckLine::passes)
    }

    /// The report as printed: the measured key, then one line per check with PASS or FAIL.
    #[must_use]
    pub fn render(&self) -> String {
        let [red, green, blue] = self.figures.key_srgb();
        let [lightness, green_red, blue_yellow] = self.figures.key_oklab;
        let [key_red, key_green, key_blue] = self.declared_srgb;
        let mut text = format!(
            "Measured {} frame(s) of {}x{} (native frame, border band).\nMeasured key: sRGB #{red:02X}{green:02X}{blue:02X}, OKLab ({lightness:.4}, {green_red:.4}, {blue_yellow:.4}); declared key #{key_red:02X}{key_green:02X}{key_blue:02X}.",
            self.frames, self.size.0, self.size.1
        );
        for line in self.checks() {
            let verdict = if line.passes() { "PASS" } else { "FAIL" };
            let note = line
                .note
                .as_ref()
                .map_or_else(String::new, |note| format!(", {note}"));
            // Writing to a String cannot fail.
            let _ = write!(
                text,
                "\n{}: {:.4} (limit {:.4}, {}{note}) {verdict}",
                line.name, line.measured, line.limit, line.limit_source
            );
        }
        text
    }
}

/// Decodes `subject` at its native size and measures its border against `spec`'s key. See
/// the module docs.
///
/// # Errors
/// [`BakerError::FfmpegNotFound`], [`BakerError::Io`], [`BakerError::Decode`] and
/// [`BakerError::ImageProcessing`] from the decode, and [`BakerError::Matte`] for a subject
/// with no frames or frames of different sizes.
pub fn key_check(
    ffmpeg: &Path,
    subject: KeySubject<'_>,
    spec: &MatteSpec,
) -> Result<KeyCheckReport, BakerError> {
    let (path, is_clip, (width, height), fps) = match subject {
        KeySubject::Clip(path) => {
            let info = probe_stream(ffmpeg, path).map_err(BakerError::from)?;
            let fps = info.rate.num.div_ceil(info.rate.den.max(1)).max(1);
            (path, true, (info.width, info.height), fps)
        }
        KeySubject::Still(path) => {
            let size =
                image::image_dimensions(path).map_err(|source| BakerError::ImageProcessing {
                    path: path.to_path_buf(),
                    source,
                })?;
            (path, false, size, 1)
        }
    };
    // The whole frame at its own size: a letterbox of the frame's long side keeps every pixel
    // and scales nothing (matte plan D-3 step 1, "before letterboxing").
    let request = DecodeRequest {
        framing: BakeFraming::Letterbox {
            feather_permille: 0,
        },
        frame_size: width.max(height),
        fps,
        supersampled: false,
    };
    let decoded = decode_clip(ffmpeg, path, request, |available| (0..available).collect())?;
    let label = path.display().to_string();
    let figures = border_figures(&decoded.frames, &spec.key, &label)?;
    Ok(KeyCheckReport {
        frames: decoded.frames.len(),
        size: decoded
            .frames
            .first()
            .map_or((width, height), image::RgbaImage::dimensions),
        is_clip,
        figures,
        declared_srgb: spec.key.srgb,
        declared_tolerance: spec.key.declared_tolerance,
        uniformity_p99: spec.uniformity_p99,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn report(distance: f32, noise: f32, drift: f32, is_clip: bool) -> KeyCheckReport {
        KeyCheckReport {
            frames: 3,
            size: (64, 36),
            is_clip,
            figures: BorderFigures {
                key_oklab: [0.6, 0.25, -0.05],
                declared_distance: distance,
                noise,
                largest_drift: Some((2, drift)),
                first_drift_over_noise: (drift > noise).then_some((2, drift)),
            },
            declared_srgb: [255, 0, 170],
            declared_tolerance: 0.08,
            uniformity_p99: 0.035,
        }
    }

    #[test]
    fn each_figure_is_judged_against_its_data_limit() {
        let good = report(0.01, 0.02, 0.01, true);
        assert!(good.passes());
        let text = good.render();
        assert_eq!(text.matches("PASS").count(), 3, "{text}");
        assert!(text.contains("declared key #FF00AA"), "{text}");
        assert!(text.contains("frame 2 of 3"), "{text}");

        let far = report(0.19, 0.02, 0.01, true);
        assert!(!far.passes());
        assert!(far
            .render()
            .contains("(limit 0.0800, matte.key.declared_tolerance) FAIL"));

        let noisy = report(0.01, 0.05, 0.01, true);
        assert!(!noisy.passes());
        let drifting = report(0.01, 0.02, 0.03, true);
        assert!(!drifting.passes());
    }

    #[test]
    fn a_still_has_no_drift_line() {
        let still = report(0.01, 0.02, 0.5, false);
        assert_eq!(still.checks().len(), 2);
        assert!(still.passes());
    }
}
