//! The map editor's Decor tool: pure logic over a map's decoration sidecar (plan
//! `docs/plans/2026-12-16-map-look.md` WP6, D-8, D-9).
//!
//! # Responsibility
//! - [`DecorCommand`] is the undoable edit of a [`DecorFile`]: placements added at the end,
//!   removed at their indices, or one placement changed in place. The editor's history keeps
//!   these beside the map's [`EditCommand`](crate::editor::commands::EditCommand)s, so one undo
//!   stack covers both.
//! - The tool functions build those commands: [`place_decor_command`], [`erase_decor_command`],
//!   [`move_decor_command`], [`toggle_lock_command`], [`scatter_region_command`] (the "scatter
//!   in brush region" of WP6, [`asset_baker::doodads::scatter::scatter_region`]) and
//!   [`drop_invalid_command`]. Every command that adds or moves a placement is checked first on
//!   a trial copy with [`asset_baker::doodads::decor::validate`], the validation the battle's
//!   loader, the scatter and the tests share; a refused edit returns the [`DecorError`] that
//!   names its reason and changes nothing.
//! - [`load_decor`] reads the sidecar beside a map file (an empty file when there is none) and
//!   [`save_decor`] writes it beside the map, `\n`-terminated RON, so a save of a loaded file
//!   is byte-identical.
//!
//! # How it fits
//! The editor holds the decoration in [`EditorDocument::decor`](crate::editor::EditorDocument),
//! separate from the [`MapDocument`]: the sidecar is presentation data that `sim_map` never
//! reads (D-9), and `*.scmap.ron` is unchanged by any Decor edit. The viewport
//! (`ui::viewport`) turns pointer input into these commands, and
//! [`crate::editor::decor_view`] draws the result with the battle's renderers.
//!
//! # Invariants
//! - Applying then reverting any [`DecorCommand`] restores the file exactly, placement order
//!   included (the order is the decals' blend order).
//! - A placement the author places, moves or scatters into a region is `locked`: a whole-map
//!   re-scatter (`asset_baker scatter-decor`) keeps it, so a committed sidecar stays "the
//!   scatter of its seed plus its locked entries" (T-7).
//! - Positions are integers in 1/64 unit (D-9); world coordinates become them once, by
//!   [`anchor_64ths`].

use std::path::{Path, PathBuf};

use asset_baker::doodads::decor::{
    load_sidecar, sidecar_path, validate, DecorError, DecorFile, Placement, DECOR_FORMAT_VERSION,
    POSITION_STEPS_PER_UNIT,
};
use asset_baker::doodads::scatter::{scatter_region, ScatterRegion, ScatterRequest};
use asset_baker::doodads::site::DecorSite;
use asset_baker::doodads::DoodadTheme;

/// The smallest pick radius around a placement's anchor, in 1/64 unit (half a world unit), so a
/// small look can still be clicked.
pub const PICK_RADIUS_MIN_64THS: i64 = 32;

/// The scale range the Decor tool offers, in percent of a look's footprint.
pub const DECOR_SCALE_RANGE_PCT: (u16, u16) = (25, 300);

/// The scatter rule set the Decor tool uses unless the author picks another.
pub const DEFAULT_SCATTER_RULES: &str = "default";

/// An undoable edit of a [`DecorFile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecorCommand {
    /// Appends placements at the end of the file, in order.
    Add {
        /// The placements appended.
        placements: Vec<Placement>,
    },
    /// Removes placements.
    Remove {
        /// `(index, placement)` in ascending index order, indices into the file before the
        /// removal.
        removed: Vec<(usize, Placement)>,
    },
    /// Replaces one placement in place.
    Modify {
        /// The placement's index.
        index: usize,
        /// The placement before the edit.
        before: Placement,
        /// The placement after the edit.
        after: Placement,
    },
}

impl DecorCommand {
    /// Applies the edit to `file`.
    pub fn apply(&self, file: &mut DecorFile) {
        match self {
            Self::Add { placements } => file.placements.extend(placements.iter().cloned()),
            Self::Remove { removed } => {
                for (index, _) in removed.iter().rev() {
                    if *index < file.placements.len() {
                        file.placements.remove(*index);
                    }
                }
            }
            Self::Modify { index, after, .. } => {
                if let Some(slot) = file.placements.get_mut(*index) {
                    slot.clone_from(after);
                }
            }
        }
    }

    /// Reverts the edit from `file`, which must be in the state [`Self::apply`] left.
    pub fn revert(&self, file: &mut DecorFile) {
        match self {
            Self::Add { placements } => {
                let keep = file.placements.len().saturating_sub(placements.len());
                file.placements.truncate(keep);
            }
            Self::Remove { removed } => {
                for (index, placement) in removed {
                    let at = (*index).min(file.placements.len());
                    file.placements.insert(at, placement.clone());
                }
            }
            Self::Modify { index, before, .. } => {
                if let Some(slot) = file.placements.get_mut(*index) {
                    slot.clone_from(before);
                }
            }
        }
    }

    /// A short name for the status bar.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Add { .. } => "Add decor",
            Self::Remove { .. } => "Remove decor",
            Self::Modify { .. } => "Change decor",
        }
    }
}

/// What the Decor tool checks a placement against: the doodad theme of the map's terrain theme
/// and the map's decoration site.
#[derive(Debug, Clone, Copy)]
pub struct DecorContext<'a> {
    /// The terrain theme's slug (the sidecar's `theme`).
    pub theme_slug: &'a str,
    /// The theme's doodad looks and scatter rules.
    pub theme: &'a DoodadTheme,
    /// The map's cells and keep-outs ([`DecorSite::from_document`]).
    pub site: &'a DecorSite,
}

impl DecorContext<'_> {
    /// Validates `file` as the loader would.
    ///
    /// # Errors
    /// The first [`DecorError`] of [`validate`].
    pub fn check(&self, file: &DecorFile) -> Result<(), DecorError> {
        validate(file, self.theme_slug, self.theme, self.site).map(|_| ())
    }
}

/// An empty sidecar for terrain theme `theme`.
#[must_use]
pub fn empty_decor(theme: &str) -> DecorFile {
    DecorFile {
        format_version: DECOR_FORMAT_VERSION,
        theme: theme.to_string(),
        scatter: None,
        placements: Vec::new(),
    }
}

/// The world point `(x, z)` (world units) as a placement anchor in 1/64 unit, rounded to the
/// nearest step, or `None` for a point that is not finite or not representable.
#[must_use]
pub fn anchor_64ths(x: f32, z: f32) -> Option<(i32, i32)> {
    let step = f64::from(POSITION_STEPS_PER_UNIT);
    let convert = |v: f32| {
        let scaled = (f64::from(v) * step).round();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the value is checked to lie inside the i32 range first"
        )]
        (scaled.is_finite() && scaled >= f64::from(i32::MIN) && scaled <= f64::from(i32::MAX))
            .then_some(scaled as i32)
    };
    Some((convert(x)?, convert(z)?))
}

/// A yaw in whole degrees brought into `[0, 360)`.
#[must_use]
pub fn normalize_yaw(yaw_deg: i32) -> i16 {
    i16::try_from(yaw_deg.rem_euclid(360)).unwrap_or(0)
}

/// Places look `look` at `at` (1/64 unit) with `yaw_deg` and `scale_pct`, locked, if the file
/// with it still validates.
///
/// # Errors
/// The [`DecorError`] that refuses the placement (unknown look, outside the map, wrong surface,
/// a tall look on open ground, a keep-out, a full decal cell, the per-map limits, ...).
pub fn place_decor_command(
    file: &DecorFile,
    ctx: &DecorContext<'_>,
    look: &str,
    at: (i32, i32),
    yaw_deg: i16,
    scale_pct: u16,
) -> Result<DecorCommand, DecorError> {
    let placement = Placement {
        look: look.to_string(),
        x_64ths: at.0,
        z_64ths: at.1,
        yaw_deg: normalize_yaw(i32::from(yaw_deg)),
        scale_pct,
        locked: true,
    };
    let command = DecorCommand::Add {
        placements: vec![placement],
    };
    check_trial(file, ctx, &command)?;
    Ok(command)
}

/// The placement under `at` (1/64 unit): the one whose anchor is nearest among those within
/// their scaled footprint (at least [`PICK_RADIUS_MIN_64THS`]); on a tie the later one, which
/// is drawn over the earlier.
#[must_use]
pub fn pick_placement(file: &DecorFile, theme: &DoodadTheme, at: (i32, i32)) -> Option<usize> {
    let mut best: Option<(i64, usize)> = None;
    for (index, placement) in file.placements.iter().enumerate() {
        let footprint = theme.look(&placement.look).map_or(0.0, |look| {
            look.footprint_units * f32::from(placement.scale_pct) / 100.0
        });
        let radius = footprint_64ths(footprint).max(PICK_RADIUS_MIN_64THS);
        let dx = i64::from(placement.x_64ths) - i64::from(at.0);
        let dz = i64::from(placement.z_64ths) - i64::from(at.1);
        let d2 = dx * dx + dz * dz;
        if d2 <= radius * radius && best.is_none_or(|(best_d2, _)| d2 <= best_d2) {
            best = Some((d2, index));
        }
    }
    best.map(|(_, index)| index)
}

/// A length in world units as 1/64 unit, rounded up.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a footprint of a few units times a few hundred percent is far inside i64"
)]
fn footprint_64ths(units: f32) -> i64 {
    (f64::from(units) * f64::from(POSITION_STEPS_PER_UNIT)).ceil() as i64
}

/// Removes every placement anchored in one of `cells` (the eraser's brush), or `None` when
/// there is none.
#[must_use]
pub fn erase_decor_command(file: &DecorFile, cells: &[(u32, u32)]) -> Option<DecorCommand> {
    let mut sorted = cells.to_vec();
    sorted.sort_unstable();
    let removed: Vec<(usize, Placement)> = file
        .placements
        .iter()
        .enumerate()
        .filter(|(_, p)| anchor_cell(p).is_some_and(|cell| sorted.binary_search(&cell).is_ok()))
        .map(|(index, p)| (index, p.clone()))
        .collect();
    (!removed.is_empty()).then_some(DecorCommand::Remove { removed })
}

/// The cell holding a placement's anchor, if its coordinates are not negative.
fn anchor_cell(placement: &Placement) -> Option<(u32, u32)> {
    let x = u32::try_from(placement.x_64ths.div_euclid(POSITION_STEPS_PER_UNIT)).ok()?;
    let y = u32::try_from(placement.z_64ths.div_euclid(POSITION_STEPS_PER_UNIT)).ok()?;
    Some((x, y))
}

/// Moves placement `index` to `at` (1/64 unit) and locks it, if the file still validates;
/// `Ok(None)` for an index outside the file or a move to where it already stands.
///
/// # Errors
/// The [`DecorError`] that refuses the new position.
pub fn move_decor_command(
    file: &DecorFile,
    ctx: &DecorContext<'_>,
    index: usize,
    at: (i32, i32),
) -> Result<Option<DecorCommand>, DecorError> {
    let Some(before) = file.placements.get(index) else {
        return Ok(None);
    };
    if (before.x_64ths, before.z_64ths) == at {
        return Ok(None);
    }
    let after = Placement {
        x_64ths: at.0,
        z_64ths: at.1,
        locked: true,
        ..before.clone()
    };
    let command = DecorCommand::Modify {
        index,
        before: before.clone(),
        after,
    };
    check_trial(file, ctx, &command)?;
    Ok(Some(command))
}

/// Flips the `locked` flag of placement `index`, or `None` for an index outside the file.
#[must_use]
pub fn toggle_lock_command(file: &DecorFile, index: usize) -> Option<DecorCommand> {
    let before = file.placements.get(index)?;
    Some(DecorCommand::Modify {
        index,
        before: before.clone(),
        after: Placement {
            locked: !before.locked,
            ..before.clone()
        },
    })
}

/// Scatters rule set `rules` with `seed` into the brush `cells` around the file's placements
/// ([`scatter_region`]): `Ok(None)` when the cells lie outside the map or the region has no
/// room left.
///
/// # Errors
/// [`DecorError::UnknownRules`] for a rule set the theme lacks, or the first error the file
/// already has (a region scatter adds to a valid file only).
pub fn scatter_region_command(
    file: &DecorFile,
    ctx: &DecorContext<'_>,
    cells: &[(u32, u32)],
    rules: &str,
    seed: u64,
) -> Result<Option<DecorCommand>, DecorError> {
    let Some(region) = ScatterRegion::from_cells(ctx.site, cells) else {
        return Ok(None);
    };
    let request = ScatterRequest {
        theme_slug: ctx.theme_slug,
        rules,
        seed,
    };
    let placements = scatter_region(file, &request, ctx.theme, ctx.site, &region)?;
    Ok((!placements.is_empty()).then_some(DecorCommand::Add { placements }))
}

/// Removes every placement validation refuses, one at a time in file order until the file
/// validates (a map edit can strand a placement on a cell it may no longer stand on), or
/// `Ok(None)` when the file is valid.
///
/// # Errors
/// The first error that names no single placement (a theme mismatch, a per-map limit): the
/// author resolves those by hand.
pub fn drop_invalid_command(
    file: &DecorFile,
    ctx: &DecorContext<'_>,
) -> Result<Option<DecorCommand>, DecorError> {
    // `trial` holds the surviving placements; `origin[i]` is trial placement i's index in `file`.
    let mut trial = file.clone();
    let mut origin: Vec<usize> = (0..file.placements.len()).collect();
    let mut removed = Vec::new();
    loop {
        let Err(error) = ctx.check(&trial) else {
            break;
        };
        let Some(index) = error
            .placement_index()
            .filter(|&index| index < trial.placements.len())
        else {
            return Err(error);
        };
        let placement = trial.placements.remove(index);
        removed.push((origin.remove(index), placement));
    }
    removed.sort_by_key(|(index, _)| *index);
    Ok((!removed.is_empty()).then_some(DecorCommand::Remove { removed }))
}

/// Validates the file `command` would leave.
fn check_trial(
    file: &DecorFile,
    ctx: &DecorContext<'_>,
    command: &DecorCommand,
) -> Result<(), DecorError> {
    let mut trial = file.clone();
    command.apply(&mut trial);
    ctx.check(&trial)
}

/// Reads the sidecar of the map file `map_path`, or an empty one for terrain theme `theme`
/// when the map has none (D-9: a missing sidecar is not an error).
///
/// # Errors
/// [`DecorError::Io`], [`DecorError::Ron`] or [`DecorError::FormatVersion`] for a sidecar that
/// exists but cannot be read. Validation is not run here: the editor opens an invalid sidecar
/// so that its author can repair it, and refuses to save it until it validates.
pub fn load_decor(map_path: &Path, theme: &str) -> Result<DecorFile, DecorError> {
    Ok(load_sidecar(map_path)?.unwrap_or_else(|| empty_decor(theme)))
}

/// Why the sidecar could not be saved.
#[derive(Debug, thiserror::Error)]
pub enum DecorSaveError {
    /// The decoration does not validate on the map; nothing was written.
    #[error("the decorations do not validate: {0}")]
    Invalid(#[source] DecorError),
    /// The map path does not end in `.scmap.ron`, so the sidecar has no name.
    #[error("{0:?} is not a .scmap.ron path, so its decorations have no sidecar name")]
    NoSidecarName(PathBuf),
    /// Serialising the file failed.
    #[error(transparent)]
    Serialize(DecorError),
    /// Writing the sidecar failed.
    #[error("cannot write {path:?}: {source}")]
    Write {
        /// The sidecar path.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// Writes `file` as the sidecar of the map file `map_path`, through a temporary file and a
/// rename so a reader never sees half a file. A file without placements is written only when a
/// sidecar already exists (so emptying it is saved); otherwise none is created. Returns the
/// path written, if any.
///
/// # Errors
/// [`DecorSaveError`] when the sidecar has no name or cannot be written.
pub fn save_decor(file: &DecorFile, map_path: &Path) -> Result<Option<PathBuf>, DecorSaveError> {
    let Some(path) = sidecar_path(map_path) else {
        return if file.placements.is_empty() {
            Ok(None)
        } else {
            Err(DecorSaveError::NoSidecarName(map_path.to_path_buf()))
        };
    };
    if file.placements.is_empty() && !path.exists() {
        return Ok(None);
    }
    let text = file.to_ron().map_err(DecorSaveError::Serialize)?;
    let mut temporary = path.clone().into_os_string();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let write = |target: &Path| std::fs::write(target, text.as_bytes());
    write(&temporary)
        .and_then(|()| std::fs::rename(&temporary, &path))
        .map_err(|source| DecorSaveError::Write {
            path: path.clone(),
            source,
        })?;
    Ok(Some(path))
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures are exact and a failed invariant should fail the test"
)]
mod tests {
    use super::*;

    fn placement(look: &str, x: i32, locked: bool) -> Placement {
        Placement {
            look: look.to_string(),
            x_64ths: x,
            z_64ths: 100,
            yaw_deg: 0,
            scale_pct: 100,
            locked,
        }
    }

    fn file(placements: Vec<Placement>) -> DecorFile {
        DecorFile {
            placements,
            ..empty_decor("theme")
        }
    }

    #[test]
    fn every_command_reverts_exactly() {
        let start = file(vec![
            placement("a", 10, false),
            placement("b", 200, true),
            placement("c", 400, false),
        ]);
        let commands = [
            DecorCommand::Add {
                placements: vec![placement("d", 5, true), placement("e", 6, true)],
            },
            DecorCommand::Remove {
                removed: vec![
                    (0, start.placements[0].clone()),
                    (2, start.placements[2].clone()),
                ],
            },
            DecorCommand::Modify {
                index: 1,
                before: start.placements[1].clone(),
                after: placement("b", 900, true),
            },
        ];
        for command in commands {
            let mut edited = start.clone();
            command.apply(&mut edited);
            assert_ne!(edited, start, "{command:?} changed nothing");
            command.revert(&mut edited);
            assert_eq!(edited, start, "{command:?} did not revert");
        }
    }

    #[test]
    fn a_removal_keeps_the_order_of_the_rest() {
        let mut edited = file(vec![
            placement("a", 1, false),
            placement("b", 2, false),
            placement("c", 3, false),
            placement("d", 4, false),
        ]);
        DecorCommand::Remove {
            removed: vec![(1, placement("b", 2, false)), (3, placement("d", 4, false))],
        }
        .apply(&mut edited);
        let looks: Vec<&str> = edited.placements.iter().map(|p| p.look.as_str()).collect();
        assert_eq!(looks, ["a", "c"]);
    }

    #[test]
    fn the_eraser_takes_the_placements_anchored_in_its_cells() {
        let start = file(vec![
            placement("a", 64, false),  // cell (1, 1)
            placement("b", 130, false), // cell (2, 1)
            placement("c", 127, false), // cell (1, 1)
        ]);
        let Some(DecorCommand::Remove { removed }) = erase_decor_command(&start, &[(1, 1)]) else {
            panic!("the eraser found nothing");
        };
        let indices: Vec<usize> = removed.iter().map(|(i, _)| *i).collect();
        assert_eq!(indices, [0, 2]);
        assert_eq!(erase_decor_command(&start, &[(5, 5)]), None);
    }

    #[test]
    fn lock_toggles_and_reverts() {
        let start = file(vec![placement("a", 1, false)]);
        let command = toggle_lock_command(&start, 0).expect("index 0 exists");
        let mut edited = start.clone();
        command.apply(&mut edited);
        assert!(edited.placements[0].locked);
        command.revert(&mut edited);
        assert_eq!(edited, start);
        assert_eq!(toggle_lock_command(&start, 1), None);
    }

    #[test]
    fn anchors_round_to_the_nearest_sixty_fourth() {
        assert_eq!(anchor_64ths(1.0, 2.5), Some((64, 160)));
        assert_eq!(anchor_64ths(0.0078, -0.0078), Some((0, 0)));
        assert_eq!(anchor_64ths(0.009, 0.0), Some((1, 0)));
        assert_eq!(anchor_64ths(f32::NAN, 0.0), None);
        assert_eq!(anchor_64ths(1e30, 0.0), None);
    }

    #[test]
    fn yaws_wrap_into_a_turn() {
        assert_eq!(normalize_yaw(-15), 345);
        assert_eq!(normalize_yaw(360), 0);
        assert_eq!(normalize_yaw(725), 5);
    }

    #[test]
    fn an_empty_file_without_a_sidecar_writes_nothing() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let map = dir.path().join("probe.scmap.ron");
        assert_eq!(save_decor(&empty_decor("t"), &map).expect("saves"), None);
        assert!(!dir.path().join("probe.decor.ron").exists());
        let named = save_decor(&empty_decor("t"), &dir.path().join("probe.txt"));
        assert!(matches!(named, Ok(None)));
        let unnamed = save_decor(
            &file(vec![placement("a", 1, true)]),
            &dir.path().join("x.txt"),
        );
        assert!(matches!(unnamed, Err(DecorSaveError::NoSidecarName(_))));
    }
}
