//! In-memory editor document state, dirty tracking, and simulation sync.
//!
//! # Architectural Charter
//! In accordance with Implementation Plan 21 §6.1 and `AGENTS.md`,
//! `EditorDocument` is the authoritative ECS resource representing the editable map document in the client.
//!
//! # Invariants Maintained
//! 1. **Immediate Live Feedback:** Every edit updates `doc` synchronously and marks dirty.
//! 2. **Efficient Terrain Synchronization:** Cell changes are propagated directly to [`TerrainState`]
//!    via incremental [`ChangeSet`] bounding rectangles rather than rebuilding the full [`GameMap`](sim_map::GameMap).
//! 3. **Validation Traceability:** `validation` reflects the map state at `validated_revision`, allowing
//!    the UI to report diagnostic state and highlight invalid cells without blocking the render loop.
//! 4. **Decor Beside the Map:** `decor` is the map's decoration sidecar (plan `2026-12-16-map-look`
//!    D-9, WP6), held apart from `doc` because the simulation never reads it. `decor_revision`
//!    changes on every decor edit, so its renderer redraws only then. [`EditorDocument::save_to`]
//!    writes the map and its sidecar together and refuses a sidecar that does not validate.

use std::path::{Path, PathBuf};

use asset_baker::doodads::decor::DecorFile;
use asset_baker::doodads::site::DecorSite;
use asset_baker::doodads::{DoodadCatalog, DoodadError};
use bevy::prelude::Resource;
use sim_map::map_format::{MapDocument, MapFormatError, MapMetadata};
use sim_map::validation::{validate_map, MapValidationReport};

use crate::editor::commands::ChangeSet;
use crate::editor::decor::{empty_decor, save_decor, DecorContext, DecorSaveError};
use crate::terrain::TerrainState;

/// Authoritative editor map document ECS resource.
#[derive(Resource, Debug, Clone)]
pub struct EditorDocument {
    /// Editable map document containing cells, entity lists, and metadata.
    pub doc: MapDocument,
    /// Absolute filesystem path to the currently opened file, or `None` if untitled.
    pub path: Option<PathBuf>,
    /// Whether the document contains unsaved modifications since the last save or open.
    pub dirty: bool,
    /// Monotonically increasing revision counter incremented on every applied/undone/redone change.
    pub revision: u64,
    /// Most recent validation report.
    pub validation: MapValidationReport,
    /// Revision counter value at the time `validation` was computed.
    pub validated_revision: u64,
    /// High-precision timestamp (seconds since editor startup) of the most recent modification.
    pub last_edit_at_secs: f64,
    /// The map's decoration sidecar (`<stem>.decor.ron`); empty when the map has none.
    pub decor: DecorFile,
    /// Incremented on every applied, undone or redone decoration edit.
    pub decor_revision: u64,
}

/// Why the document could not be saved. Nothing is written when the decoration is refused.
#[derive(Debug, thiserror::Error)]
pub enum EditorSaveError {
    /// The map could not be encoded or written.
    #[error(transparent)]
    Map(#[from] MapFormatError),
    /// The doodad catalog has no theme for the map's decorations.
    #[error("cannot check the decorations: {0}")]
    Catalog(#[from] DoodadError),
    /// The decoration sidecar is invalid or could not be written.
    #[error(transparent)]
    Decor(#[from] DecorSaveError),
}

impl EditorDocument {
    /// Constructs a new editor document wrapping `doc`, computing initial validation.
    #[must_use]
    pub fn new(doc: MapDocument, path: Option<PathBuf>) -> Self {
        let validation = validate_map(&doc);
        Self {
            path,
            dirty: false,
            revision: 0,
            validation,
            validated_revision: 0,
            last_edit_at_secs: 0.0,
            decor: empty_decor(&doc.metadata.theme),
            decor_revision: 0,
            doc,
        }
    }

    /// The document with `decor` as its decoration sidecar.
    #[must_use]
    pub fn with_decor(mut self, decor: DecorFile) -> Self {
        self.decor = decor;
        self
    }

    /// Creates a new untitled blank document of dimensions `width × height`.
    ///
    /// # Errors
    /// Returns `Err(MapFormatError::DimensionsOutOfRange)` if dimensions fall outside `[16, 256]`.
    pub fn new_blank(
        width: u32,
        height: u32,
        metadata: MapMetadata,
    ) -> Result<Self, MapFormatError> {
        let doc = MapDocument::new_blank(width, height, metadata)?;
        Ok(Self::new(doc, None))
    }

    /// Advances revision and marks document dirty when mutations occur in `cs`.
    pub fn apply_changeset(&mut self, cs: &ChangeSet, now_secs: f64) {
        if !cs.is_empty() {
            self.revision = self.revision.wrapping_add(1);
            self.dirty = true;
            self.last_edit_at_secs = now_secs;
        }
        if cs.decor_changed {
            self.decor_revision = self.decor_revision.wrapping_add(1);
        }
    }

    /// Synchronizes terrain representation with the document changes in `cs`.
    ///
    /// # Performance Rationale
    /// Why: Converting the full document into a `GameMap` via `to_game_map` takes $O(W \times H)$ memory copies
    /// and triggers a full quad-tree/chunk GPU mesh recreation.
    /// What: We only apply mutations within `cs.cells` bounding rectangle using [`TerrainState::apply_cells`].
    /// Trade-off: Incremental per-stroke update takes $O(\Delta)$ instead of $O(W \times H)$.
    pub fn sync_terrain(&self, cs: &ChangeSet, terrain: &mut TerrainState) {
        if let Some(rect) = cs.cells {
            terrain.apply_cells(rect, |x, y, target_cell| {
                if let Some(spec) = self.doc.cell(x, y) {
                    *target_cell = MapDocument::to_map_cell(spec);
                }
            });
        }
    }

    /// Re-runs map validation on `doc`, updating `validation` and `validated_revision`.
    pub fn revalidate(&mut self) {
        self.validation = validate_map(&self.doc);
        self.validated_revision = self.revision;
    }

    /// Returns `true` if `validation` corresponds to the latest `revision`.
    #[must_use]
    pub fn is_validation_current(&self) -> bool {
        self.validated_revision == self.revision
    }

    /// Marks the document saved at the specified filesystem path, clearing dirty flag.
    pub fn mark_saved(&mut self, path: PathBuf) {
        self.path = Some(path);
        self.dirty = false;
    }

    /// Writes the map to `path` and its decoration sidecar beside it (`<stem>.decor.ron`), then
    /// marks the document saved there.
    ///
    /// The decoration is validated against the map and `doodads` first; a sidecar the battle's
    /// loader would refuse is never written, and then neither is the map. A document without
    /// placements needs no catalog, and its sidecar takes the map's theme.
    ///
    /// # Errors
    /// [`EditorSaveError`] when the decoration is invalid or a file cannot be written.
    pub fn save_to(
        &mut self,
        path: &Path,
        doodads: Option<&DoodadCatalog>,
    ) -> Result<(), EditorSaveError> {
        if self.decor.placements.is_empty() {
            self.decor.theme.clone_from(&self.doc.metadata.theme);
        } else {
            let slug = self.doc.metadata.theme.as_str();
            let theme = doodads
                .ok_or_else(|| DoodadError::UnknownTheme(slug.to_string()))?
                .theme(slug)?;
            let site = DecorSite::from_document(&self.doc);
            let ctx = DecorContext {
                theme_slug: slug,
                theme,
                site: &site,
            };
            ctx.check(&self.decor).map_err(DecorSaveError::Invalid)?;
        }
        self.revalidate();
        self.doc.encode()?.save_atomic(path)?;
        save_decor(&self.decor, path)?;
        self.mark_saved(path.to_path_buf());
        Ok(())
    }
}
