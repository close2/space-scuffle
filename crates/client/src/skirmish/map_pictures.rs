//! The pictures of the maps a skirmish can be played on.
//!
//! # Responsibility
//! [`MapPictures`] holds a picture of each map the setup screen has shown, drawn from the map's file
//! by the minimap's renderer ([`MinimapPicture`]). [`load_map_pictures`] makes the one the screen
//! asked for last.
//!
//! # Invariants
//! - The file is read and laid out on a thread of its own, and the picture waits for the theme's
//!   textures that are prepared for the match anyway, so no choice holds a frame up.
//! - A map is read once in a client's life, and drawn again only for another size.
//! - A map that cannot be read has no picture; nothing is shown in its place.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Mutex, PoisonError};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use sim_map::{MapFile, ResourceFootprints};

use super::content::MapChoice;
use super::SkirmishSetup;
use crate::battle_hud::forms::Face;
use crate::hud_pictures::Picture;
use crate::minimap::picture::{MapSketch, MinimapPicture, PictureLook, SketchError};
use crate::minimap::style::MinimapStyle;
use crate::player_presentation::PlayerPalette;
use crate::terrain::KeptTextures;
use crate::{CatalogResource, ResolvedAssetsRoot};

/// One map, on a square of so many pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    path: PathBuf,
    theme: String,
    side: u32,
}

/// A finished picture.
#[derive(Debug)]
struct Drawn {
    image: Handle<Image>,
    side: u32,
    face: Face,
}

/// The maps' pictures, and what is on its way to be one.
#[derive(Resource, Debug, Default)]
pub struct MapPictures {
    drawn: BTreeMap<PathBuf, Drawn>,
    /// The maps read so far; `None` for one that is being read or cannot be.
    sketches: BTreeMap<PathBuf, Option<MapSketch>>,
    arriving: Option<Mutex<Receiver<(PathBuf, MapSketch)>>>,
    wanted: Option<Wanted>,
    drawing: Option<(Wanted, Handle<Image>)>,
}

impl MapPictures {
    /// The picture of `map`, in the map's proportions, if there is one. It is made, or made anew for
    /// a square of `side` physical pixels, if it was asked for last.
    pub fn ask(&mut self, map: &MapChoice, side: u32) -> Option<Face> {
        let drawn = self.drawn.get(&map.path);
        if drawn.is_none_or(|drawn| drawn.side != side) {
            let same = |it: &Wanted| it.path == map.path && it.side == side;
            if !self.wanted.as_ref().is_some_and(same) {
                self.wanted = Some(Wanted {
                    path: map.path.clone(),
                    theme: map.theme.clone(),
                    side,
                });
            }
        }
        drawn.map(|drawn| drawn.face)
    }

    /// The map at `path`, relative to the assets root, once it is read.
    #[must_use]
    pub fn sketch(&self, path: &Path) -> Option<&MapSketch> {
        self.sketches.get(path)?.as_ref()
    }

    /// Takes up a map that was read.
    fn receive(&mut self) {
        let Some(arriving) = &mut self.arriving else {
            return;
        };
        let arriving = arriving.get_mut().unwrap_or_else(PoisonError::into_inner);
        match arriving.try_recv() {
            Ok((path, sketch)) => {
                self.sketches.insert(path, Some(sketch));
                self.arriving = None;
            }
            Err(TryRecvError::Disconnected) => self.arriving = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Reads the wanted map, unless it was read before or another one is being read.
    fn read(&mut self, assets_root: &Path, footprints: &ResourceFootprints) {
        let Some(Wanted { path, .. }) = &self.wanted else {
            return;
        };
        if self.arriving.is_some() || self.sketches.contains_key(path) {
            return;
        }
        self.sketches.insert(path.clone(), None);
        let (sender, receiver) = std::sync::mpsc::channel();
        let (path, root, footprints) = (path.clone(), assets_root.to_owned(), footprints.clone());
        let reading = move || match read_sketch(&root.join(&path), &footprints) {
            Ok(sketch) => {
                // Without a receiver the client is closing.
                let _ = sender.send((path, sketch));
            }
            Err(error) => warn!("{} is shown without a picture: {error}", path.display()),
        };
        let thread = std::thread::Builder::new()
            .name("map picture".into())
            .spawn(reading);
        match thread {
            Ok(_) => self.arriving = Some(Mutex::new(receiver)),
            Err(error) => warn!("A map is shown without its picture: {error}"),
        }
    }
}

/// Reads the map file at `path`.
///
/// # Errors
/// [`SketchError`] if the file cannot be read or no world can be built from it.
fn read_sketch(path: &Path, footprints: &ResourceFootprints) -> Result<MapSketch, SketchError> {
    MapSketch::new(&MapFile::load(path)?.decode()?, footprints)
}

/// What a picture is made from.
#[derive(SystemParam)]
pub(super) struct PictureSources<'w> {
    assets_root: Res<'w, ResolvedAssetsRoot>,
    catalog: Option<Res<'w, CatalogResource>>,
    style: Option<Res<'w, MinimapStyle>>,
    palette: Option<Res<'w, PlayerPalette>>,
    textures: Option<Res<'w, KeptTextures>>,
}

/// Makes the picture that was asked for last, step by step, while the setup screen covers the window.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn load_map_pictures(
    mut contexts: EguiContexts<'_, '_>,
    setup: Res<'_, SkirmishSetup>,
    sources: PictureSources<'_>,
    mut images: ResMut<'_, Assets<Image>>,
    mut pictures: ResMut<'_, MapPictures>,
    mut minimap: ResMut<'_, MinimapPicture>,
) {
    if !setup.covers_window() {
        // A match draws no picture beside its own minimap.
        if pictures.drawing.is_some() {
            pictures.drawing = None;
            minimap.clear();
        }
        return;
    }
    let pictures = &mut *pictures;
    pictures.receive();
    if let Some((done, image)) = pictures.drawing.take_if(|_| minimap.is_drawn()) {
        minimap.clear();
        if let Some(face) = finish(
            &mut contexts,
            pictures.sketch(&done.path),
            &image,
            done.side,
        ) {
            let side = done.side;
            let drawn = Drawn { image, side, face };
            if let Some(old) = pictures.drawn.insert(done.path.clone(), drawn) {
                contexts.remove_image(&old.image);
            }
        }
        pictures.wanted.take_if(|wanted| *wanted == done);
    }
    if let Some(catalog) = &sources.catalog {
        let rules = catalog.0.placement_rules();
        pictures.read(sources.assets_root.as_path(), rules.resource_footprints());
    }
    let Some(wanted) = &pictures.wanted else {
        return;
    };
    if matches!(&pictures.drawing, Some((drawing, _)) if drawing == wanted) {
        return;
    }
    let textures = sources.textures.as_deref();
    let (Some(sketch), Some(albedo), Some(style), Some(palette)) = (
        pictures.sketch(&wanted.path),
        textures.and_then(|textures| textures.albedo(&wanted.theme)),
        sources.style.as_deref(),
        sources.palette.as_deref(),
    ) else {
        return;
    };
    let look = PictureLook {
        albedo,
        style,
        palette,
    };
    let image = minimap.draw(sketch, wanted.side, look, &mut images);
    pictures.drawing = image.map(|image| (wanted.clone(), image));
}

/// Shows `image` to egui, without the bands beside a map that is not square.
fn finish(
    contexts: &mut EguiContexts<'_, '_>,
    sketch: Option<&MapSketch>,
    image: &Handle<Image>,
    side: u32,
) -> Option<Face> {
    let layout = sketch?.layout(side)?;
    let map = egui::vec2(layout.map_width, layout.map_height) * layout.scale;
    let corner = egui::pos2(layout.offset.x, layout.offset.y) / layout.side;
    Some(Face {
        picture: Picture {
            texture: contexts.add_image(image.clone()),
            uv: egui::Rect::from_min_size(corner, map / layout.side),
        },
        size: map,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::PlayerId;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    fn catalogs() -> TestResult<sim_core::catalog::RuntimeCatalogs> {
        let directory = assets().join("catalog");
        Ok(sim_core::catalog::RuntimeCatalogs::load_from_directory(
            directory,
        )?)
    }

    #[test]
    fn every_offered_map_gives_a_picture_with_its_start_places_and_resources_inside() -> TestResult
    {
        let catalogs = catalogs()?;
        let catalog = &catalogs.units;
        let style = MinimapStyle::load(&assets())?;
        let palette = crate::runtime_battle::load_palette(&assets(), &catalogs)?;
        let content = super::super::content::SkirmishContent::discover(&assets(), catalog);
        assert_ne!(content.maps, []);
        for map in &content.maps {
            let footprints = catalog.placement_rules().resource_footprints();
            let sketch = read_sketch(&assets().join(&map.path), footprints)?;
            let players: Vec<_> = sketch.starts().iter().map(|start| start.player).collect();
            for slot in &map.start_slots {
                assert!(players.contains(&PlayerId(*slot)), "{}", map.title);
            }
            let mut picture = MinimapPicture::default();
            let look = PictureLook {
                albedo: &Handle::default(),
                style: &style,
                palette: &palette,
            };
            let image = picture.draw(&sketch, 200, look, &mut Assets::default());
            assert!(image.is_some(), "{}", map.title);
            let frame = picture.frame().ok_or("a frame")?;
            let layout = frame.layout().ok_or("a layout")?;
            assert!(frame.marks().len() > players.len(), "resources too");
            for mark in frame.marks() {
                assert!(layout.contains(Vec2::from_array(mark.a)), "{mark:?}");
            }
            let walkable = frame.cells().chunks(4).filter(|cell| cell[1] > 0).count();
            assert!(walkable > 0 && walkable < frame.cells().len() / 4, "ground");
            // The starts are drawn last, each in its player's colour.
            let starts = &frame.marks()[frame.marks().len() - players.len()..];
            for (mark, player) in starts.iter().zip(players) {
                assert_eq!(mark.color, palette.resolve(player)?.linear.to_array());
            }
        }
        Ok(())
    }

    #[test]
    fn a_broken_map_gives_no_picture_and_is_read_once() -> TestResult {
        let root = tempfile::tempdir()?;
        std::fs::write(root.path().join("broken.scmap.ron"), "(")?;
        let catalog = catalogs()?.units;
        let footprints = catalog.placement_rules().resource_footprints();
        let mut pictures = MapPictures::default();
        for path in ["broken.scmap.ron", "missing.scmap.ron"] {
            let map = MapChoice {
                path: path.into(),
                title: String::new(),
                description: String::new(),
                theme: "theme".into(),
                size: (8, 8),
                start_slots: vec![0, 1],
            };
            assert_eq!(pictures.ask(&map, 100), None);
            pictures.read(root.path(), footprints);
            while pictures.arriving.is_some() {
                std::thread::yield_now();
                pictures.receive();
            }
            assert!(pictures.sketch(&map.path).is_none());
            pictures.read(root.path(), footprints);
            assert!(pictures.arriving.is_none(), "not read again");
            assert_eq!(pictures.ask(&map, 100), None);
        }
        Ok(())
    }
}
