//! A map drawn as the minimap draws it, with no battle on it.
//!
//! # Responsibility
//! [`MapSketch`] is what the minimap needs of a map file: its ground, resources, watchtowers and
//! start places. [`MinimapPicture`] holds one [`MinimapFrame`] built from a sketch, which the
//! minimap's own renderer ([`render`](super::render)) draws into an image that stays when the frame
//! is gone.
//!
//! # How it fits
//! The setup screen reads a sketch on a thread of its own, hands it to [`MinimapPicture::draw`]
//! once the theme's textures are there, and takes the image when [`MinimapPicture::is_drawn`].
//!
//! # Invariants
//! - Ground and resources are laid out as building the world lays them out, so a picture equals the
//!   minimap of a battle's first tick with all of the map in sight.
//! - Nothing is drawn without the map's own theme textures.
//! - One picture is drawn at a time, and none costs anything once its frame is cleared.

use bevy::prelude::*;
use sim_map::{GameMap, MapDocument, ResourceFootprints};
use sim_types::PlayerId;

use super::layout::MinimapLayout;
use super::marks::{map_square, node_half, MarkSubject};
use super::render::MinimapRenderEvidence;
use super::style::MinimapStyle;
use super::{minimap_image, terrain, MinimapFrame};
use crate::player_presentation::PlayerPalette;
use crate::terrain::fields::{create_creep_coverage_image, create_splat_image};

/// Why a map file has no sketch.
#[derive(Debug, thiserror::Error)]
pub enum SketchError {
    /// The cells do not make a map.
    #[error(transparent)]
    Format(#[from] sim_map::MapFormatError),
    /// A resource does not fit where it is.
    #[error(transparent)]
    Map(#[from] sim_map::MapError),
}

/// Where one side of a match starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StartPlace {
    /// The player who starts here.
    pub player: PlayerId,
    /// Middle of the ground kept free for the town hall, in world units.
    pub centre: Vec2,
    /// Half the larger side of that ground, in world units.
    pub half: f32,
}

/// What a picture of a map is drawn from.
#[derive(Debug, Clone)]
pub struct MapSketch {
    map: GameMap,
    cells: Vec<u8>,
    splat: Image,
    starts: Vec<StartPlace>,
}

impl MapSketch {
    /// Lays `document` out as a world built from it would be, with resources on `footprints`.
    ///
    /// # Errors
    /// [`SketchError`] if no world can be built from the document.
    pub fn new(
        document: &MapDocument,
        footprints: &ResourceFootprints,
    ) -> Result<Self, SketchError> {
        let mut map = document.to_game_map()?;
        map.place_resource_footprints(footprints)?;
        let mut cells = Vec::new();
        terrain::write_cell_texels(&map, &mut cells);
        let starts = document.start_locations.iter().map(|start| {
            let size = Vec2::new(f32::from(start.footprint.0), f32::from(start.footprint.1));
            StartPlace {
                player: PlayerId(start.player_slot),
                centre: UVec2::from(start.cell).as_vec2() + size * 0.5,
                half: size.max_element() * 0.5,
            }
        });
        Ok(Self {
            starts: starts.collect(),
            splat: create_splat_image(&map),
            cells,
            map,
        })
    }

    /// The start places, in the file's order.
    #[must_use]
    pub fn starts(&self) -> &[StartPlace] {
        &self.starts
    }

    /// Where the map lies on a square picture of `side` pixels.
    #[must_use]
    pub fn layout(&self, side: u32) -> Option<MinimapLayout> {
        #[expect(clippy::cast_precision_loss, reason = "a window's size in pixels")]
        let side = side as f32;
        MinimapLayout::new(self.map.width(), self.map.height(), side)
    }

    /// Fills the marks of `frame`: resources, watchtowers, then the start places in the colours their
    /// players have in a match.
    fn mark(
        &self,
        frame: &mut MinimapFrame,
        layout: MinimapLayout,
        style: &MinimapStyle,
        palette: &PlayerPalette,
    ) {
        let mut push = |place: [f32; 2], half: f32, color: [f32; 4], subject| {
            frame
                .marks
                .push(map_square(layout, style, place, half, color));
            frame.subjects.push(subject);
        };
        for (index, node) in (0_u32..).zip(self.map.resources()) {
            let half = node_half(node).unwrap_or(0.0);
            let subject = MarkSubject::Node(index);
            push(
                node.pos.to_f32_array(),
                half,
                style.resource.linear,
                subject,
            );
        }
        for tower in self.map.watchtowers() {
            let color = style.watchtower.linear;
            let place = tower.pos.to_f32_array();
            push(place, style.watchtower_half, color, MarkSubject::Other);
        }
        for start in &self.starts {
            // A slot no player can have has no colour, and no match on it starts either.
            if let Ok(look) = palette.resolve(start.player) {
                let color = look.linear.to_array();
                push(
                    start.centre.to_array(),
                    start.half,
                    color,
                    MarkSubject::Other,
                );
            }
        }
    }
}

/// What a picture is drawn with, besides its map.
#[derive(Clone, Copy)]
pub struct PictureLook<'a> {
    /// The albedo array of the map's theme.
    pub albedo: &'a Handle<Image>,
    /// Colours and sizes of the minimap.
    pub style: &'a MinimapStyle,
    /// The players' colours.
    pub palette: &'a PlayerPalette,
}

/// The picture being drawn, if any.
#[derive(Resource, Debug, Default)]
pub struct MinimapPicture {
    frame: Option<MinimapFrame>,
    /// Pictures begun so far: the generation of the latest one's contents.
    begun: u64,
    evidence: MinimapRenderEvidence,
}

impl MinimapPicture {
    /// Begins to draw `sketch` on a square of `side` pixels in place of what was being drawn, and
    /// returns the image it will be on; `None` for a side of no pixels.
    pub fn draw(
        &mut self,
        sketch: &MapSketch,
        side: u32,
        look: PictureLook<'_>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let layout = sketch.layout(side)?;
        self.begun += 1;
        let map_size = UVec2::new(sketch.map.width(), sketch.map.height());
        let image = images.add(minimap_image(side));
        let bare = create_creep_coverage_image(map_size.x, map_size.y, 1);
        let mut frame = MinimapFrame {
            layout: Some(layout),
            side_px: side,
            image: Some(image.clone()),
            cells: sketch.cells.clone(),
            cells_generation: self.begun,
            map_size,
            albedo: Some(look.albedo.clone()),
            splat: Some(images.add(sketch.splat.clone())),
            creep: Some(images.add(bare)),
            marks_generation: self.begun,
            // All of the map is in sight.
            fog: vec![0; sketch.cells.len() / terrain::CELL_TEXEL_BYTES],
            fog_generation: self.begun,
            terrain_on: true,
            ..MinimapFrame::default()
        };
        sketch.mark(&mut frame, layout, look.style, look.palette);
        self.frame = Some(frame);
        Some(image)
    }

    /// Whether the picture begun last is on its image. It is not before the theme's pixels are on
    /// the GPU, nor ever without a renderer.
    #[must_use]
    pub fn is_drawn(&self) -> bool {
        self.frame.is_some() && self.evidence.drawn_cells() == self.begun
    }

    /// Stops drawing. The image keeps what is on it.
    pub fn clear(&mut self) {
        self.frame = None;
    }

    /// The frame the renderer draws.
    #[must_use]
    pub const fn frame(&self) -> Option<&MinimapFrame> {
        self.frame.as_ref()
    }

    /// What the renderer reports of the pictures' passes.
    pub(super) const fn evidence(&self) -> &MinimapRenderEvidence {
        &self.evidence
    }
}
