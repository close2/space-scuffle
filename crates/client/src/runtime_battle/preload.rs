//! Prepares the textures of the chosen map's theme while the player is still choosing.
//!
//! # Responsibility
//! [`TexturePreload`] decodes the ground, decal and doodad textures of one theme on a thread of its
//! own and leaves them in [`KeptTextures`], where the match that is started next finds them. They
//! are by far the longest part of preparing a map, and they depend on nothing the player still
//! chooses but the theme.
//!
//! # How it fits
//! [`preload_textures`] runs while the setup screen is open or a match loads. A match started before
//! the textures are ready takes the preload's result over ([`TexturePreload::take_result`]) and waits
//! for it on its own thread instead of doing the same work beside it.
//!
//! # Invariants
//! - A preload that fails is no failure of the client: the match that needs the textures loads them
//!   itself and reports what is wrong with them.
//! - A theme is not tried twice in a row, and only when it is not already kept.
//! - A match on another theme than the one being prepared abandons the preload, so the kept
//!   textures it can use stay.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Mutex, PoisonError};

use asset_baker::doodads::DoodadCatalog;
use asset_baker::TerrainThemeCatalog;
use bevy::prelude::*;

use crate::layered_upload::UploadPace;
use crate::skirmish::SkirmishSetup;
use crate::terrain::{ImageStore, ImageStream, KeptTextures, StreamState};
use crate::ResolvedAssetsRoot;

/// The theme textures being prepared ahead of a match, if any.
#[derive(Resource, Default)]
pub struct TexturePreload {
    /// Slug of the theme tried last, which [`Self::result`] is of.
    tried: Option<String>,
    images: Option<ImageStream>,
    /// Where the finished textures arrive, until they did or a match took it over.
    result: Option<Mutex<Receiver<KeptTextures>>>,
}

impl TexturePreload {
    /// The pending result, for a match on `theme` that is about to load: it arrives, or the channel
    /// closes because the preload failed. `None` when nothing is pending.
    ///
    /// A preload of another theme is abandoned: its result would only take the place of the
    /// textures the match uses. It may be tried again.
    pub(crate) fn take_result(&mut self, theme: &str) -> Option<Receiver<KeptTextures>> {
        let result = self.result.take()?;
        if self.tried.as_deref() != Some(theme) {
            self.tried = None;
            self.images = None;
            return None;
        }
        Some(result.into_inner().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether images it made are still to be stored.
    pub(crate) const fn is_storing(&self) -> bool {
        self.images.is_some()
    }

    fn start(&mut self, theme: &str, assets_root: &Path, images: &Assets<Image>) {
        self.tried = Some(theme.to_owned());
        let (store, stream) = ImageStore::new(images);
        let (done, result) = std::sync::mpsc::channel();
        let (theme, root): (String, PathBuf) = (theme.to_owned(), assets_root.to_owned());
        let thread = std::thread::Builder::new()
            .name("theme preload".into())
            .spawn(move || prepare(&theme, &root, &store, &done));
        match thread {
            Ok(_) => {
                self.images = Some(stream);
                self.result = Some(Mutex::new(result));
            }
            Err(error) => warn!("The theme's textures are not prepared ahead: {error}"),
        }
    }
}

/// Decodes the textures of the theme `slug` and sends them to `done`; sends nothing on a failure.
fn prepare(slug: &str, assets_root: &Path, images: &ImageStore, done: &Sender<KeptTextures>) {
    let mut kept = KeptTextures::default();
    let themes = TerrainThemeCatalog::load(&assets_root.join("catalog/terrain_themes.ron"));
    let doodads = DoodadCatalog::load_from_assets(assets_root);
    let (Ok(themes), Ok(doodads)) = (themes, doodads) else {
        return;
    };
    let (Some(theme), Ok(doodads)) = (themes.get(slug), doodads.theme(slug)) else {
        return;
    };
    let loaded = kept.fill(theme, doodads, assets_root, images);
    if let Err(error) = loaded {
        warn!("The textures of {slug} could not be prepared ahead: {error}");
        return;
    }
    // Without a receiver the client is closing.
    let _ = done.send(kept);
}

/// Starts preparing the chosen map's theme when it is not kept yet, and stores what arrives.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn preload_textures(
    mut commands: Commands<'_, '_>,
    setup: Res<'_, SkirmishSetup>,
    assets_root: Res<'_, ResolvedAssetsRoot>,
    kept: Option<Res<'_, KeptTextures>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut preload: ResMut<'_, TexturePreload>,
) {
    if let Some(stream) = &preload.images {
        if stream.add_to(&mut images, UploadPace::Full.bytes()) == StreamState::Closed {
            preload.images = None;
        }
    }
    if let Some(result) = &mut preload.result {
        let result = result.get_mut().unwrap_or_else(PoisonError::into_inner);
        match result.try_recv() {
            Ok(textures) => {
                commands.insert_resource(textures);
                preload.result = None;
            }
            Err(TryRecvError::Disconnected) => preload.result = None,
            Err(TryRecvError::Empty) => {}
        }
        return;
    }
    let Some(theme) = setup.chosen_theme() else {
        return;
    };
    let is_kept = kept.is_some_and(|kept| kept.holds(theme));
    if !is_kept && preload.images.is_none() && preload.tried.as_deref() != Some(theme) {
        preload.start(theme, assets_root.as_path(), &images);
    }
}
