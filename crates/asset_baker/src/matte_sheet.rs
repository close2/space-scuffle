//! The matte v2 contact sheet (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`,
//! §6 "The contact sheet", stop rule S-4): what the owner looks at before any keyed atlas is
//! committed.
//!
//! # Responsibility
//! [`write_contact_sheet`] surveys an atlas directory ([`crate::matte_check::survey`]) and, for
//! every keyed state, decodes its clip again, measures it against the independent reference
//! ([`crate::matte_check::check_state`]) and draws frame 0 and the middle frame as one row of
//! five tiles:
//! 1. the atlas frame composited on the game's ground colour ([`ground_colour`]: the mean of the
//!    first terrain theme's `dirt` albedo, the light ground units stand on);
//! 2. composited on black;
//! 3. composited on a checkerboard;
//! 4. its alpha channel, white for opaque, with pixels the chroma-reach rule cleared in
//!    [`BLEED_MARK`] (Amendment 3, A3.7);
//! 5. the reference minus the matte: red where the matte is more transparent than the
//!    reference, blue where it is more opaque.
//!
//! A state baked from pre-matted alpha plates (plan `2026-12-09-grey-backdrop-ml-matting.md`,
//! §5 step 5) has no keyer to compare with, and no clip is decoded for it: its rows show
//! frame 0 and the middle frame as
//! 1. to 3. the same composites on ground, black and checkerboard;
//! 4. its alpha channel, white for opaque;
//! 5. the frame composited back on the backdrop the baker fitted to the clip (the record's
//!    `backdrop_srgb8`): it must look like the clip as shot, so a colour the unmixing invented
//!    or lost shows here.
//!
//! One PNG per atlas, and `summary.txt` with the T-2 to T-7 numbers of every keyed state, the
//! P-figures of every plated state, and the list of every state that is not keyed, with its
//! reason. Nothing is written into the asset bundle.
//!
//! # How it fits
//! The `matte-sheet` command of the baker binary calls [`write_contact_sheet`]; the tests of
//! `tests/matte_v2_tests.rs` run that command on a synthetic keyed atlas.
//!
//! # Invariants
//! - Every state of the directory is in the summary: keyed with its numbers, or listed.
//! - Compositing is straight alpha over the background in linear light.

use crate::canonical_decode::colour::{linear_to_srgb, srgb_to_linear};
use crate::manifest::SliceKey;
use crate::matte::StateMatte;
use crate::matte_check::{
    check_state, load_atlas, load_keyed_state, reference_key, survey, CheckError, Finding,
    FrameCheck, KeyedState, NotKeyedReason, StateCheck, StateSource, Survey, SurveyStatus,
    T11_KEYWARD_TOLERANCE, T2_MIN_INTERIOR_OPAQUE_SHARE,
};
use crate::matte_reference::ReferenceFrame;
use crate::prompts::MediaStyle;
use crate::provenance::MediaProvenance;
use crate::terrain_theme::{TerrainThemeCatalog, TerrainThemeError};
use image::{Rgba, RgbaImage};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Side of one checkerboard cell, in pixels: the usual pattern for showing transparency.
pub const CHECKER_CELL_PX: u32 = 8;
/// The checkerboard's light grey, sRGB.
pub const CHECKER_LIGHT: u8 = 204;
/// The checkerboard's dark grey, sRGB.
pub const CHECKER_DARK: u8 = 153;
/// The alpha tile's colour for a pixel the chroma-reach rule cleared (plan Amendment 3, A3.7:
/// the owner sees where the rule acted): orange, which no grey alpha value can be.
pub const BLEED_MARK: [u8; 3] = [255, 140, 0];
/// Tiles per row: ground, black, checkerboard, alpha, difference.
pub const TILES_PER_ROW: u32 = 5;
/// The terrain theme catalog, relative to the asset bundle.
pub const TERRAIN_THEMES_FILE: &str = "catalog/terrain_themes.ron";
/// The summary's file name inside the output directory.
pub const SUMMARY_FILE: &str = "summary.txt";

/// Why the contact sheet could not be written.
#[derive(Debug, thiserror::Error)]
pub enum SheetError {
    /// A survey, decode or check failed.
    #[error(transparent)]
    Check(#[from] CheckError),
    /// The terrain theme catalog failed to load.
    #[error(transparent)]
    Terrain(#[from] TerrainThemeError),
    /// The terrain theme catalog has no theme.
    #[error("'{path}' has no terrain theme to take the ground colour from")]
    NoTerrainTheme {
        /// The catalog.
        path: PathBuf,
    },
    /// The output directory lies inside the asset bundle.
    #[error("refusing to write the contact sheet into '{path}': it is inside the asset bundle '{bundle}' (stop rule S-4: sheets go to scratch)")]
    OutputInsideBundle {
        /// The output directory.
        path: PathBuf,
        /// The bundle.
        bundle: PathBuf,
    },
    /// An atlas asked for has no record in the directory.
    #[error("no provenance record for the atlas '{atlas}'")]
    UnknownAtlas {
        /// The atlas.
        atlas: String,
    },
    /// A file could not be read or written.
    #[error("cannot write or read '{path}': {source}")]
    Io {
        /// The file or directory.
        path: PathBuf,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// An image could not be read or written.
    #[error("cannot write or read the image '{path}': {source}")]
    Image {
        /// The image.
        path: PathBuf,
        /// The error.
        #[source]
        source: image::ImageError,
    },
}

/// What [`write_contact_sheet`] works on.
#[derive(Debug, Clone, Copy)]
pub struct SheetRequest<'a> {
    /// The asset bundle (the sheet refuses to write inside it).
    pub assets_root: &'a Path,
    /// The directory of the atlases and their records.
    pub textures_dir: &'a Path,
    /// A media checkout holding masters no longer beside their records (`--media-checkout`).
    pub media_checkout: Option<&'a Path>,
    /// The directory of the clips.
    pub videos_dir: &'a Path,
    /// Where the sheet goes.
    pub out_dir: &'a Path,
    /// Only these atlases; every atlas when empty.
    pub atlases: &'a [String],
    /// Today's style.
    pub style: &'a MediaStyle,
    /// The ground colour, sRGB.
    pub ground_rgb: [u8; 3],
}

/// What [`write_contact_sheet`] wrote and measured.
#[derive(Debug, Clone)]
pub struct SheetSummary {
    /// Every state of the directory (or of the atlases asked for).
    pub survey: Survey,
    /// The measures of every keyed state.
    pub checks: Vec<StateCheck>,
    /// One PNG per keyed atlas.
    pub pages: Vec<PathBuf>,
    /// The summary text file.
    pub summary: PathBuf,
}

/// The ground colour of the contact sheet: the mean, in linear light, of the first terrain
/// theme's `dirt` albedo in the bundle at `assets_root`.
///
/// # Errors
/// [`SheetError::Terrain`], [`SheetError::NoTerrainTheme`] and [`SheetError::Image`].
pub fn ground_colour(assets_root: &Path) -> Result<[u8; 3], SheetError> {
    let path = assets_root.join(TERRAIN_THEMES_FILE);
    let catalog = TerrainThemeCatalog::load(&path)?;
    let theme = catalog
        .themes
        .first()
        .ok_or(SheetError::NoTerrainTheme { path })?;
    let albedo = assets_root.join(theme.baked_paths(&theme.layers.dirt).albedo);
    let image = image::open(&albedo)
        .map_err(|source| SheetError::Image {
            path: albedo.clone(),
            source,
        })?
        .to_rgb8();
    let mut sum = [0.0_f64; 3];
    for pixel in image.pixels() {
        for (total, byte) in sum.iter_mut().zip(pixel.0) {
            *total += f64::from(srgb_to_linear(byte));
        }
    }
    let count = f64::from(image.width()) * f64::from(image.height());
    Ok(sum.map(|total| {
        // A mean of values in 0..=1 narrowed to `f32` for the table lookup.
        #[allow(clippy::cast_possible_truncation)]
        let mean = (total / count.max(1.0)) as f32;
        linear_to_srgb(mean)
    }))
}

/// Writes the contact sheet (see the module docs) and returns what it measured.
///
/// # Errors
/// [`SheetError::OutputInsideBundle`], [`SheetError::UnknownAtlas`], and every error of the
/// survey, the decode, the check and the image writes.
pub fn write_contact_sheet(request: SheetRequest<'_>) -> Result<SheetSummary, SheetError> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| SheetError::Io { path, source }
    };
    let bundle = std::fs::canonicalize(request.assets_root).map_err(io(request.assets_root))?;
    let planned = resolved(request.out_dir).map_err(io(request.out_dir))?;
    if planned.starts_with(&bundle) {
        return Err(SheetError::OutputInsideBundle {
            path: planned,
            bundle,
        });
    }
    std::fs::create_dir_all(request.out_dir).map_err(io(request.out_dir))?;
    let out = std::fs::canonicalize(request.out_dir).map_err(io(request.out_dir))?;
    let mut surveyed = survey(request.textures_dir, &request.style.matte)?;
    if !request.atlases.is_empty() {
        if let Some(atlas) = request
            .atlases
            .iter()
            .find(|atlas| !surveyed.entries.iter().any(|entry| entry.atlas == **atlas))
        {
            return Err(SheetError::UnknownAtlas {
                atlas: atlas.clone(),
            });
        }
        surveyed
            .entries
            .retain(|entry| request.atlases.contains(&entry.atlas));
    }
    let mut by_atlas: BTreeMap<&str, AtlasSlots> = BTreeMap::new();
    for entry in surveyed.keyed() {
        if let Some(slot) = entry.slot {
            by_atlas.entry(&entry.atlas).or_default().keyed.push(slot);
        }
    }
    for entry in surveyed.not_keyed() {
        if let (Some(slot), SurveyStatus::NotKeyed(NotKeyedReason::Plates)) =
            (entry.slot, &entry.status)
        {
            by_atlas.entry(&entry.atlas).or_default().plated.push(slot);
        }
    }
    let mut checks = Vec::new();
    let mut plated = Vec::new();
    let mut pages = Vec::new();
    for (atlas, slots) in &by_atlas {
        let (page, atlas_checks, atlas_plated) = atlas_page(&request, atlas, slots)?;
        let path = out.join(format!("{atlas}.png"));
        page.save(&path).map_err(|source| SheetError::Image {
            path: path.clone(),
            source,
        })?;
        pages.push(path);
        checks.extend(atlas_checks);
        plated.extend(atlas_plated);
    }
    let summary = out.join(SUMMARY_FILE);
    let mut text = summary_text(&surveyed, &checks);
    if !plated.is_empty() {
        let lines: Vec<String> = std::iter::once(format!("Plated states ({}):", plated.len()))
            .chain(plated)
            .collect();
        text.push_str(&lines.join("\n"));
        text.push('\n');
    }
    std::fs::write(&summary, text).map_err(io(&summary))?;
    Ok(SheetSummary {
        survey: surveyed,
        checks,
        pages,
        summary,
    })
}

/// `path` with its longest existing ancestor resolved (links followed) and the rest appended
/// with `.` and `..` applied, so a directory can be judged before it is created.
fn resolved(path: &Path) -> std::io::Result<PathBuf> {
    use std::path::Component;
    let absolute = std::path::absolute(path)?;
    let existing = absolute
        .ancestors()
        .find(|ancestor| ancestor.exists())
        .unwrap_or(Path::new("/"));
    let mut resolved = std::fs::canonicalize(existing)?;
    let rest = absolute.strip_prefix(existing).unwrap_or(Path::new(""));
    for component in rest.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(name) => resolved.push(name),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    Ok(resolved)
}

/// The slices of one atlas the sheet draws.
#[derive(Debug, Default)]
struct AtlasSlots {
    /// Keyed slices, checked against the reference.
    keyed: Vec<SliceKey>,
    /// Slices baked from alpha plates.
    plated: Vec<SliceKey>,
}

/// The page of one atlas, the measures of its keyed states and the summary lines of its plated
/// states.
fn atlas_page(
    request: &SheetRequest<'_>,
    atlas: &str,
    slots: &AtlasSlots,
) -> Result<(RgbaImage, Vec<StateCheck>, Vec<String>), SheetError> {
    let record_path = request.textures_dir.join(format!("{atlas}.provenance.ron"));
    let record = MediaProvenance::load(&record_path).map_err(CheckError::from)?;
    let png = load_atlas(
        crate::masters::AtlasStore::with_checkout(request.textures_dir, request.media_checkout),
        atlas,
    )?;
    let mut rows = Vec::new();
    let mut checks = Vec::new();
    let mut plated = Vec::new();
    for slot in &slots.plated {
        let Some((state, backdrop, line)) = plated_state(&record, *slot) else {
            continue;
        };
        plated.push(format!("{atlas} {slot}: {line}"));
        let size = record.bake.frame_size;
        let middle = state.frame_count / 2;
        for frame in [0, middle] {
            let top = (state.start_frame + frame) * size;
            if top + size > png.height() || size > png.width() {
                return Err(SheetError::Check(CheckError::AtlasTooSmall {
                    atlas: atlas.to_string(),
                    slot: *slot,
                    width: png.width(),
                    height: png.height(),
                }));
            }
            let tile = image::imageops::crop_imm(&png, 0, top, size, size).to_image();
            rows.push(plated_row(&tile, request.ground_rgb, backdrop));
            if middle == 0 {
                break;
            }
        }
    }
    for slot in &slots.keyed {
        let state = load_keyed_state(StateSource {
            record: &record,
            slot: *slot,
            atlas: &png,
            videos_dir: request.videos_dir,
            style: request.style,
        })?;
        checks.push(check_state(&state)?);
        let middle = state.observed.len() / 2;
        for frame in [0, middle] {
            rows.push(state_row(&state, frame, request.ground_rgb)?);
            if middle == 0 {
                break;
            }
        }
    }
    Ok((stack_rows(&rows), checks, plated))
}

/// The record of a plated slice, its fitted backdrop and its summary line (the P-figures).
fn plated_state(
    record: &MediaProvenance,
    slot: SliceKey,
) -> Option<(&crate::provenance::StateProvenance, [u8; 3], String)> {
    let state = record.slice(slot)?;
    let Some(StateMatte::Plates {
        plate_set_id,
        tool,
        alpha_source,
        backdrop_srgb8,
        checks,
        ..
    }) = &state.matte
    else {
        return None;
    };
    let line = format!(
        "plate set {plate_set_id} from {} {} ({}), backdrop {backdrop_srgb8:?}, P-3 delta {} \
         noise {} milli, P-5 cut subject {} ppm, P-6 stray veil {} ppm, P-7 coverage {}..{} per \
         mille, P-9 core hole {} frames (diagnostics: far transparent {} ppm, kept backdrop {} ppm)",
        tool.id,
        tool.version,
        alpha_source.id,
        checks.backdrop_delta_srgb8,
        checks.noise_milli,
        checks.cut_subject_ppm,
        checks.stray_veil_ppm,
        checks.coverage_min_permille,
        checks.coverage_max_permille,
        checks.core_hole.map_or(0, |hole| hole.frames),
        checks.far_transparent_ppm,
        checks.kept_backdrop_ppm,
    );
    Some((state, *backdrop_srgb8, line))
}

/// One row of five tiles for a plated frame (see the module docs).
fn plated_row(frame: &RgbaImage, ground: [u8; 3], backdrop: [u8; 3]) -> RgbaImage {
    let (width, height) = frame.dimensions();
    let mut row = RgbaImage::new(width * TILES_PER_ROW, height);
    for (x, y, pixel) in frame.enumerate_pixels() {
        let checker = if (x / CHECKER_CELL_PX + y / CHECKER_CELL_PX).is_multiple_of(2) {
            CHECKER_LIGHT
        } else {
            CHECKER_DARK
        };
        let alpha = pixel[3];
        let tiles = [
            over(*pixel, ground),
            over(*pixel, [0, 0, 0]),
            over(*pixel, [checker; 3]),
            Rgba([alpha, alpha, alpha, u8::MAX]),
            over(*pixel, backdrop),
        ];
        for (tile, colour) in (0..TILES_PER_ROW).zip(tiles) {
            row.put_pixel(tile * width + x, y, colour);
        }
    }
    row
}

/// One row of five tiles for frame `frame` of `state`.
fn state_row(state: &KeyedState, frame: usize, ground: [u8; 3]) -> Result<RgbaImage, SheetError> {
    let key = reference_key(state)?;
    let (Some(observed), Some(matted)) = (state.observed.get(frame), state.matted.get(frame))
    else {
        return Ok(RgbaImage::new(0, 0));
    };
    let reference = ReferenceFrame::of(observed, &key);
    let (_, cases) = crate::matte::key_frame_with_cases(
        observed,
        &state.measurement,
        &state.spec,
        (&state.atlas, frame),
    )
    .map_err(CheckError::from)?;
    let (width, height) = matted.dimensions();
    let mut row = RgbaImage::new(width * TILES_PER_ROW, height);
    for (x, y, pixel) in matted.enumerate_pixels() {
        let index = (y * width + x) as usize;
        let checker = if (x / CHECKER_CELL_PX + y / CHECKER_CELL_PX).is_multiple_of(2) {
            CHECKER_LIGHT
        } else {
            CHECKER_DARK
        };
        let alpha = pixel[3];
        let difference = reference.alpha[index] - f32::from(alpha) / f32::from(u8::MAX);
        let tiles = [
            over(*pixel, ground),
            over(*pixel, [0, 0, 0]),
            over(*pixel, [checker; 3]),
            if cases.get(index) == Some(&crate::matte::RimCase::Bleed) {
                Rgba([BLEED_MARK[0], BLEED_MARK[1], BLEED_MARK[2], u8::MAX])
            } else {
                Rgba([alpha, alpha, alpha, u8::MAX])
            },
            Rgba([
                unit_byte(difference.max(0.0)),
                0,
                unit_byte((-difference).max(0.0)),
                u8::MAX,
            ]),
        ];
        for (tile, colour) in (0..TILES_PER_ROW).zip(tiles) {
            row.put_pixel(tile * width + x, y, colour);
        }
    }
    Ok(row)
}

/// A share in 0..=1 as a byte, rounded to the nearest.
fn unit_byte(unit: f32) -> u8 {
    // `as` saturates; the value is clamped to the byte range first.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = (unit.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u8;
    byte
}

/// A straight-alpha pixel over an opaque background, in linear light.
fn over(pixel: Rgba<u8>, background: [u8; 3]) -> Rgba<u8> {
    let alpha = f32::from(pixel[3]) / f32::from(u8::MAX);
    let [r, g, b] = [0, 1, 2].map(|c| {
        linear_to_srgb(
            alpha * srgb_to_linear(pixel[c]) + (1.0 - alpha) * srgb_to_linear(background[c]),
        )
    });
    Rgba([r, g, b, u8::MAX])
}

/// `rows` stacked top to bottom, as wide as the widest.
fn stack_rows(rows: &[RgbaImage]) -> RgbaImage {
    let width = rows.iter().map(RgbaImage::width).max().unwrap_or(0);
    let height = rows.iter().map(RgbaImage::height).sum();
    let mut page = RgbaImage::new(width, height);
    let mut top = 0_i64;
    for row in rows {
        image::imageops::replace(&mut page, row, 0, top);
        top += i64::from(row.height());
    }
    page
}

/// The summary: every keyed state's numbers and every other state's reason, one per line.
#[must_use]
pub fn summary_text(survey: &Survey, checks: &[StateCheck]) -> String {
    let mut lines = vec![
        "Matte v2 contact sheet (plan 2026-11-30-unit-matte-v2-and-glass-landing, §6)".to_string(),
        String::new(),
        format!(
            "Keyed states ({}): T-2 least interior opaque share, T-5 largest |mean alpha - reference \
             coverage| and least interior alpha, T-3 largest interior hole, T-4 and T-6 pixel \
             counts, T-7 flicker, coverage per mille recorded/atlas, and the findings.",
            checks.len()
        ),
    ];
    lines.extend(checks.iter().map(state_line));
    lines.push(String::new());
    lines.push(format!(
        "States without a matte to check ({} listed), and records that contradict today's spec ({}):",
        survey.not_keyed().count(),
        survey.problems().count()
    ));
    lines.extend(
        survey
            .not_keyed()
            .chain(survey.problems())
            .map(ToString::to_string),
    );
    lines.push(String::new());
    lines.join("\n")
}

/// One keyed state's line of the summary.
fn state_line(check: &StateCheck) -> String {
    let frames = &check.frames;
    let least_share = frames
        .iter()
        .map(FrameCheck::interior_opaque_share)
        .fold(1.0_f64, f64::min);
    let worst_mean = frames
        .iter()
        .map(|f| (f.mean_alpha - f.reference_coverage).abs())
        .fold(0.0_f64, f64::max);
    let least_alpha = frames.iter().filter_map(|f| f.interior_min_alpha).min();
    let hole = frames.iter().map(|f| f.largest_transparent_region_px).max();
    let edge: u64 = frames.iter().map(|f| f.edge_unit_not_opaque_px).sum();
    let dark: u64 = frames.iter().map(|f| f.dark_interior_not_opaque_px).sum();
    let kept: u64 = frames.iter().map(|f| f.far_background_visible_px).sum();
    let rim_over: u64 = frames.iter().map(|f| f.rim_over_px).sum();
    let rim_unbounded: u64 = frames.iter().map(|f| f.rim_unbounded_px).sum();
    let rim_worst = frames
        .iter()
        .filter_map(|f| f.rim_worst_excess)
        .fold(None, |worst: Option<f32>, e| {
            Some(worst.map_or(e, |w| w.max(e)))
        });
    let rim_worst = rim_worst.map_or_else(|| "-".to_string(), |w| format!("{w:.4}"));
    let failures = check.failures();
    let reported: Vec<Finding> = check
        .findings()
        .into_iter()
        .filter(Finding::is_reported)
        .collect();
    let verdict = match (failures.is_empty(), reported.is_empty()) {
        (true, true) => "pass".to_string(),
        (true, false) => format!("pass; reported (Amendment 5) {reported:?}"),
        (false, _) => format!("FAIL {failures:?}; reported {reported:?}"),
    };
    format!(
        "{} {}: T-2 {least_share:.4} (bound {T2_MIN_INTERIOR_OPAQUE_SHARE}), T-5 {worst_mean:.4} / \
         {least_alpha:?}, T-3 {hole:?} px, T-4 {edge}+{dark} px, T-6 {kept} px, T-7 {} of {} \
         steady px over {:.2} steps, T-11 worst excess {rim_worst} (bound \
         {T11_KEYWARD_TOLERANCE}), {rim_over} px over, {rim_unbounded} px unbounded, rim px fitted {} / unfitted {} / no donor {} / bleed {}, coverage {}/{} \
         - {verdict}",
        check.atlas,
        check.slot,
        check.temporal.violations,
        check.temporal.steady_px,
        check.temporal.bound_steps,
        check.rim.fitted,
        check.rim.unfitted,
        check.rim.no_donor,
        check.rim.bleed,
        check.recorded_coverage_permille,
        check.atlas_coverage_permille,
    )
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::matte_check::SurveyEntry;

    #[test]
    fn compositing_is_straight_alpha_over_the_background() {
        assert_eq!(
            over(Rgba([10, 20, 30, 0]), [200, 100, 50]),
            Rgba([200, 100, 50, 255])
        );
        assert_eq!(
            over(Rgba([10, 20, 30, 255]), [200, 100, 50]),
            Rgba([10, 20, 30, 255])
        );
        let half = over(Rgba([255, 255, 255, 128]), [0, 0, 0]);
        assert!(
            (186..=189).contains(&half[0]),
            "half of white in linear light: {half:?}"
        );
    }

    #[test]
    fn a_directory_yet_to_be_made_is_judged_by_its_existing_ancestor() {
        let root = tempfile::tempdir().expect("tempdir");
        let real = std::fs::canonicalize(root.path()).expect("canonical");
        let planned = resolved(&root.path().join("a/b/../c")).expect("resolves");
        assert_eq!(planned, real.join("a/c"));
    }

    #[test]
    fn the_summary_lists_every_state_without_a_matte() {
        let survey = Survey {
            entries: vec![SurveyEntry {
                atlas: "unit".into(),
                slot: None,
                clip: None,
                status: SurveyStatus::NotKeyed(NotKeyedReason::NoRecord),
            }],
        };
        let text = summary_text(&survey, &[]);
        assert!(text.contains("Keyed states (0)"), "{text}");
        assert!(text.contains("(1 listed)"), "{text}");
        assert!(
            text.contains("unit (atlas) (-): not keyed: no provenance record"),
            "{text}"
        );
    }
}
