//! The short names of the command card, `assets/catalog/card_names.ron`.
//!
//! # Responsibility
//! Reads the authored short form of each display name that is too long for a card button, and gives
//! it to the [`CommandCatalog`](super::catalog::CommandCatalog). The full name stays everywhere
//! else: in the tooltip, on the selection and in the queue.
//!
//! # How it fits
//! Read once at the start, before a session builds its catalog. A button shows the full name where
//! it fits and the short one otherwise (`card_panel`), so a wide window needs no short names.
//!
//! # Invariants
//! - No identity is named here: the file's keys are catalog slugs.
//! - A file that cannot be read ends the app with an error, as the HUD's letters do.

use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::{error, AppExit, EventWriter, Res, ResMut, Resource};
use serde::Deserialize;

use crate::ResolvedAssetsRoot;

/// The file, beneath the assets root.
const CARD_NAMES_FILE: &str = "catalog/card_names.ron";

/// Short names by catalog slug.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardNames {
    /// Of units and structures.
    pub units: BTreeMap<String, String>,
    /// Of upgrades.
    pub upgrades: BTreeMap<String, String>,
}

impl CardNames {
    /// Reads the file beneath `assets_root`.
    ///
    /// # Errors
    /// The file cannot be read, or is not a table of short names.
    pub fn read(assets_root: &Path) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(assets_root.join(CARD_NAMES_FILE))?;
        ron::from_str(&text).map_err(std::io::Error::other)
    }
}

/// Reads the short names at the start, or says why it cannot and ends the app with an error.
pub fn read_card_names(
    root: Option<Res<'_, ResolvedAssetsRoot>>,
    mut names: ResMut<'_, CardNames>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let Some(root) = root else {
        return;
    };
    match CardNames::read(root.as_path()) {
        Ok(read) => *names = read,
        Err(error) => {
            error!("The card's short names ({CARD_NAMES_FILE}) cannot be read: {error}");
            exit.send(AppExit::error());
        }
    }
}
