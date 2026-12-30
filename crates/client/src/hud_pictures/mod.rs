//! The pictures of the command panel: a still of every unit and structure, and the portrait's video.
//!
//! # Responsibility
//! Owns [`HudPictures`]: the **sheet**, one image with a square cell for each catalog identity that
//! holds a still of it and a second one that holds the still of a locked button, and the **portrait**, one image that plays what the focused unit's bubble
//! plays. Both show the identity's own admitted atlas and nothing else: an identity whose atlas is
//! not on the GPU has no picture ([`HudPictures::still`] is `None`), and the panel then shows words.
//!
//! # How it fits
//! Atlases live only in the render world, so the main world only names what to draw: the systems
//! here write the atlas, the layers and the window of each cell and of the portrait, and
//! [`render`] draws them on the GPU with `assets/shaders/hud_picture.wgsl` before egui samples the
//! images. [`panels`](crate::battle_hud::panels) reads the textures and their places.
//!
//! # Invariants
//! - A cell is drawn again only when its identity's atlas changes (another session or tier). The
//!   portrait is drawn on every frame whose picture differs from the last one, but not while the
//!   window is hidden ([`Unseen`]): it stands still then, and the match goes on faster.
//! - The portrait shows the same layers as the bubble at the same clock time: both use
//!   [`battle_lanes`] and [`flipbook_sample`]. Only where the bubble's action changes after a moment
//!   does the portrait stay with the old one a little longer ([`held_pose`]).
//! - Nothing here allocates once every identity of the session has its still.

mod held_pose;
pub mod render;

use bevy::image::{ImageAddressMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{
    Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
};
use bevy_egui::{egui, EguiContexts};
use sim_types::{AnimState, EntityId, Tick, UnitTypeId};

use asset_baker::manifest::AtlasAlpha;
use asset_baker::FlipbookAtlasMeta;

use crate::battle_hud::model::HudModel;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_pipeline::BattleSet;
use crate::battle_presentation::BattleProfile;
use crate::battle_selection::{BattleSelection, MapObjectId};
use crate::bubble_shader::{frame_index_at, BubbleInstance, FlipbookRegistry};
use crate::flipbook_clock::{battle_lanes, flipbook_sample, FlipbookClock, FlipbookPhase};
use crate::net_match::hidden_window::Unseen;
use crate::render_pool::RenderEntityMap;
use crate::runtime_battle::MapObject;
use crate::CatalogResource;
use held_pose::{HeldPose, Pose};

/// Side of a sheet cell at its finest level, in texels: twice the largest picture of the panel, so
/// that a display scaled by two still shows it sharp.
pub const CELL_SIDE: u32 = 96;

/// Mip levels of the sheet. Each is drawn from the atlas itself, not from the level above it. A
/// picture smaller than the coarser one is sampled from it, which keeps it crisp.
pub const SHEET_LEVELS: u32 = 2;

/// Cells in a row of the sheet.
pub const SHEET_COLUMNS: u32 = 16;

/// Side of the portrait image, in texels: twice its size in the panel.
pub const PORTRAIT_SIDE: u32 = 344;

/// Format of both images.
pub const PICTURE_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// The panel's metal, beneath the assets root.
const PLATE_TEXTURE: &str = "textures/hud/plate.png";

/// The sky behind the portrait, beneath the assets root.
const SKY_TEXTURE: &str = "textures/hud/sky.png";

/// Room around the subject of a still, as a share of its longer side.
const STILL_MARGIN: f32 = 0.02;

/// How much brighter than its atlas the darkest parts of a still are: a creature lit for a close view is a dark smudge at
/// thirty points.
const STILL_GAIN: f32 = 2.6;

/// How far a still closes in on a wide or tall subject: the tips of a wing may leave the square, so
/// that the body between them is seen.
const STILL_CROP: f32 = 0.35;

/// Room around the subject of the portrait, which moves in it.
const PORTRAIT_MARGIN: f32 = 0.09;

/// What to draw into one picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureDraw {
    /// The atlas shown.
    pub shown: AssetId<Image>,
    /// The atlas the subject's box is read from.
    pub fit: AssetId<Image>,
    /// Part of the frame the shown atlas holds, as shares of the frame: corner, size.
    pub shown_window: [f32; 4],
    /// Part of the frame the fit atlas holds.
    pub fit_window: [f32; 4],
    /// The two layers shown and the layer the box is read from.
    pub layers: [u32; 3],
    /// Weight of the second layer, from 0 to 1.
    pub blend: f32,
    /// Room around the subject, as a share of its box's longer side.
    pub margin: f32,
    /// How much brighter than the atlas the picture is.
    pub gain: f32,
    /// How far the picture closes in on the shorter side of the subject's box, from 0 to 1.
    pub crop: f32,
    /// Whether the shown and the fit atlas carry alpha.
    pub alpha: [bool; 2],
    /// Whether it is the still of a locked button: grey, and as bright as every other such still
    /// whatever its atlas is.
    pub locked: bool,
}

/// The still of one identity on the sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cell {
    unit_type: UnitTypeId,
    draw: Option<PictureDraw>,
}

/// A picture egui can draw: its texture and the part of it to show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picture {
    /// The texture.
    pub texture: egui::TextureId,
    /// The part of it the picture fills, `[0, 1]` on each axis.
    pub uv: egui::Rect,
}

impl Picture {
    /// The upper middle of the picture: `share` of its width and height.
    #[must_use]
    pub fn closer(self, share: f32) -> Self {
        let size = self.uv.size() * share;
        let left = self.uv.center().x - size.x / 2.0;
        let corner = egui::pos2(left, self.uv.top());
        Self {
            uv: egui::Rect::from_min_size(corner, size),
            ..self
        }
    }
}

/// The sheet, the portrait and the panel's own textures.
#[derive(Resource, Debug, Default)]
pub struct HudPictures {
    sheet: Option<(Handle<Image>, egui::TextureId)>,
    portrait: Option<(Handle<Image>, egui::TextureId)>,
    plate: Option<(Handle<Image>, egui::TextureId)>,
    sky: Option<(Handle<Image>, egui::TextureId)>,
    /// The picture of the thing of the map looked at.
    map_object: Option<(Handle<Image>, egui::TextureId)>,
    /// One per catalog identity, sorted by it. The index is the sheet's cell of the still, and the
    /// locked stills follow in the same order.
    cells: Vec<Cell>,
    /// Moves whenever a cell's draw changed.
    generation: u64,
    portrait_draw: Option<PictureDraw>,
    /// What the portrait plays of the unit the panel leads with.
    held: Option<HeldPose>,
}

impl HudPictures {
    /// The still of `unit_type`, if its atlas is on the GPU.
    #[must_use]
    pub fn still(&self, unit_type: UnitTypeId) -> Option<Picture> {
        self.on_sheet(unit_type, 0)
    }

    /// The still of `unit_type` for a button that is locked, if its atlas is on the GPU.
    #[must_use]
    pub fn locked_still(&self, unit_type: UnitTypeId) -> Option<Picture> {
        self.on_sheet(unit_type, self.cells.len())
    }

    /// What each cell of the sheet shows.
    fn sheet_draws(&self) -> impl Iterator<Item = Option<PictureDraw>> + '_ {
        let draws = |locked| {
            let cells = self.cells.iter();
            cells.map(move |cell| cell.draw.map(|draw| PictureDraw { locked, ..draw }))
        };
        draws(false).chain(draws(true))
    }

    /// The picture `first` cells after the still of `unit_type`.
    fn on_sheet(&self, unit_type: UnitTypeId, first: usize) -> Option<Picture> {
        let index = self
            .cells
            .binary_search_by_key(&unit_type, |cell| cell.unit_type)
            .ok()?;
        self.cells[index].draw?;
        let (_, texture) = self.sheet.as_ref()?;
        let [columns, rows] = sheet_cells(self.cells.len());
        let index = u32::try_from(first + index).ok()?;
        #[expect(
            clippy::cast_precision_loss,
            reason = "a sheet has a few hundred cells"
        )]
        let corner = |column: u32, row: u32| {
            egui::pos2(column as f32 / columns as f32, row as f32 / rows as f32)
        };
        let (column, row) = (index % columns, index / columns);
        Some(Picture {
            texture: *texture,
            uv: egui::Rect::from_min_max(corner(column, row), corner(column + 1, row + 1)),
        })
    }

    /// The portrait's video, if the focused unit has one to play.
    #[must_use]
    pub fn portrait(&self) -> Option<Picture> {
        self.portrait_draw?;
        whole(self.portrait.as_ref())
    }

    /// The panel's metal, which tiles.
    #[must_use]
    pub fn plate(&self) -> Option<Picture> {
        whole(self.plate.as_ref())
    }

    /// The sky behind the portrait.
    #[must_use]
    pub fn sky(&self) -> Option<Picture> {
        whole(self.sky.as_ref())
    }

    /// The picture of the watchtower or resource node looked at, as the map shows it.
    #[must_use]
    pub fn map_object(&self) -> Option<Picture> {
        whole(self.map_object.as_ref())
    }

    /// The image the portrait's video is drawn into, for a test to read back.
    #[must_use]
    pub fn portrait_image(&self) -> Option<Handle<Image>> {
        self.portrait.as_ref().map(|(image, _)| image.clone())
    }
}

/// The picture of all of `image`.
fn whole(image: Option<&(Handle<Image>, egui::TextureId)>) -> Option<Picture> {
    image.map(|(_, texture)| Picture {
        texture: *texture,
        uv: egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
    })
}

/// Columns and rows of a sheet for `count` identities, two cells for each.
fn sheet_cells(count: usize) -> [u32; 2] {
    let count = u32::try_from(2 * count).unwrap_or(u32::MAX).max(1);
    [SHEET_COLUMNS, count.div_ceil(SHEET_COLUMNS)]
}

/// Registers the pictures. Added by [`ClientAppPlugin`](crate::ClientAppPlugin) after the HUD; adds
/// nothing unless the battle is presented to a player.
pub struct HudPicturesPlugin;

impl Plugin for HudPicturesPlugin {
    fn build(&self, app: &mut App) {
        if app.world().get_resource::<BattleProfile>() != Some(&BattleProfile::Player) {
            return;
        }
        app.init_resource::<HudPictures>().add_systems(
            Update,
            (
                ensure_images
                    .before(crate::battle_hud::panels::battle_hud_system)
                    .in_set(BattleSet::CollectIntent),
                (
                    refresh_stills,
                    refresh_portrait.run_if(not(any_with_component::<Unseen>)),
                    refresh_map_object,
                )
                    .in_set(BattleSet::Present),
            ),
        );
        render::build_render(app);
    }

    fn finish(&self, app: &mut App) {
        if app.world().get_resource::<BattleProfile>() == Some(&BattleProfile::Player) {
            render::finish_render(app);
        }
    }
}

/// An empty image of `size` texels with `levels` mip levels that the render world draws into.
///
/// Bevy removes a render-world-only image from the main world once it is extracted, and `bevy_egui`
/// needs it there, so it keeps its bytes in both (as the minimap's image does).
fn picture_target(size: UVec2, levels: u32) -> Image {
    let bytes: u32 = (0..levels)
        .map(|level| (size.x >> level).max(1) * (size.y >> level).max(1) * 4)
        .sum();
    Image {
        data: vec![0; bytes as usize],
        texture_descriptor: TextureDescriptor {
            label: Some("hud_pictures"),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: PICTURE_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_DST
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        },
        sampler: ImageSampler::Descriptor(ImageSamplerDescriptor::linear()),
        texture_view_descriptor: None,
        asset_usage: RenderAssetUsages::default(),
    }
}

/// Creates the sheet, the portrait and the panel's textures once a window shows them.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn ensure_images(
    mut contexts: EguiContexts<'_, '_>,
    catalog: Option<Res<'_, CatalogResource>>,
    assets: Res<'_, AssetServer>,
    mut images: ResMut<'_, Assets<Image>>,
    mut pictures: ResMut<'_, HudPictures>,
) {
    let Some(catalog) = catalog.filter(|catalog| pictures.sheet.is_none() || catalog.is_changed())
    else {
        return;
    };
    if contexts.try_ctx_mut().is_none() {
        return;
    }
    let pictures = pictures.as_mut();
    let mut identities: Vec<UnitTypeId> = catalog
        .0
        .archetypes()
        .map(|archetype| archetype.unit_type_id)
        .collect();
    identities.sort_unstable();
    let known = pictures.cells.iter().map(|cell| cell.unit_type);
    if pictures.sheet.is_some() && known.eq(identities.iter().copied()) {
        return;
    }
    if let Some((old, _)) = pictures.sheet.take() {
        contexts.remove_image(&old);
    }
    pictures.cells = identities
        .into_iter()
        .map(|unit_type| Cell {
            unit_type,
            draw: None,
        })
        .collect();
    pictures.generation += 1;
    let mut register = |handle: Handle<Image>| {
        let texture = contexts.add_image(handle.clone());
        (handle, texture)
    };
    let [columns, rows] = sheet_cells(pictures.cells.len());
    let size = UVec2::new(columns, rows) * CELL_SIDE;
    pictures.sheet = Some(register(images.add(picture_target(size, SHEET_LEVELS))));
    if pictures.portrait.is_none() {
        let side = UVec2::splat(PORTRAIT_SIDE);
        pictures.portrait = Some(register(images.add(picture_target(side, 1))));
        pictures.plate = Some(register(assets.load_with_settings(
            PLATE_TEXTURE,
            |settings: &mut ImageLoaderSettings| {
                settings.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                    address_mode_u: ImageAddressMode::Repeat,
                    address_mode_v: ImageAddressMode::Repeat,
                    ..ImageSamplerDescriptor::linear()
                });
            },
        )));
        pictures.sky = Some(register(assets.load(SKY_TEXTURE)));
    }
}

/// The part of the frame `texture` holds, as shares of the frame: corner, size.
fn window_of(registry: &FlipbookRegistry, texture: &Handle<Image>) -> [f32; 4] {
    registry
        .content_window(Some(texture))
        .map_or([0.0, 0.0, 1.0, 1.0], |window| {
            let [low, high] = window.frame_share();
            [low.x, low.y, high.x - low.x, high.y - low.y]
        })
}

fn has_alpha(meta: Option<&FlipbookAtlasMeta>) -> bool {
    meta.is_some_and(|meta| meta.alpha == AtlasAlpha::Straight)
}

/// The still of `unit_type`: the first frame it idles in, if its atlas is on the GPU.
fn still_draw(registry: &FlipbookRegistry, unit_type: UnitTypeId) -> Option<PictureDraw> {
    let texture = registry.textures_by_id.get(&unit_type)?;
    let meta = registry.get_meta(unit_type);
    let layer = frame_index_at(meta, AnimState::Idle, 0.0);
    let window = window_of(registry, texture);
    Some(PictureDraw {
        shown: texture.id(),
        fit: texture.id(),
        shown_window: window,
        fit_window: window,
        layers: [layer; 3],
        blend: 0.0,
        margin: STILL_MARGIN,
        gain: STILL_GAIN,
        crop: STILL_CROP,
        alpha: [has_alpha(meta); 2],
        locked: false,
    })
}

/// Names what each cell of the sheet shows, whenever the registry changed.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn refresh_stills(registry: Res<'_, FlipbookRegistry>, mut pictures: ResMut<'_, HudPictures>) {
    if !registry.is_changed() && !pictures.is_changed() {
        return;
    }
    let pictures = pictures.bypass_change_detection();
    let mut changed = false;
    for cell in &mut pictures.cells {
        let draw = still_draw(&registry, cell.unit_type);
        if cell.draw != draw {
            cell.draw = draw;
            changed = true;
        }
    }
    pictures.generation += u64::from(changed);
}

/// What the portrait plays of the presented unit whose `bubble` is in `phase`, after `before`.
fn pose_of(
    registry: &FlipbookRegistry,
    presented: Tick,
    (bubble, phase): (&BubbleInstance, FlipbookPhase),
    before: Option<HeldPose>,
) -> Option<HeldPose> {
    let record = &bubble.0;
    let (meta, _) = registry.shown_atlas(record.unit_type, phase.stance);
    // A slice the clock cannot play already failed the presentation of its bubble.
    let lanes = battle_lanes(meta, record, presented, phase).ok()?;
    let pose = Pose {
        unit: record.entity_id,
        unit_type: record.unit_type,
        action: phase.action,
        stance: phase.stance,
        lanes,
    };
    Some(HeldPose::next(before, pose, record.attack_swing, presented))
}

/// The picture of `pose` at the time of `clock`, framed by the still of its kind.
fn portrait_of(
    registry: &FlipbookRegistry,
    clock: FlipbookClock,
    pose: Pose,
) -> Option<PictureDraw> {
    let still = still_draw(registry, pose.unit_type)?;
    let (meta, texture) = registry.shown_atlas(pose.unit_type, pose.stance);
    let texture = texture?;
    let sample = flipbook_sample(clock.now, &pose.lanes);
    Some(PictureDraw {
        shown: texture.id(),
        shown_window: window_of(registry, &texture),
        layers: [sample.layer, sample.next_layer, still.layers[2]],
        blend: sample.blend_weight(),
        margin: PORTRAIT_MARGIN,
        gain: 1.0,
        crop: 0.0,
        alpha: [has_alpha(meta), still.alpha[1]],
        ..still
    })
}

/// Points the portrait at the unit the panel leads with.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn refresh_portrait(
    model: Res<'_, HudModel>,
    registry: Res<'_, FlipbookRegistry>,
    session: Res<'_, BattleSession>,
    clock: Res<'_, FlipbookClock>,
    entities: Res<'_, RenderEntityMap>,
    bubbles: Query<'_, '_, (&BubbleInstance, &FlipbookPhase)>,
    mut pictures: ResMut<'_, HudPictures>,
) {
    let shown = |id: EntityId| bubbles.get(entities.get(id)?).ok();
    let pictures = pictures.bypass_change_detection();
    let (presented, _) = session.frames.presented_instant();
    pictures.held = model
        .lead
        .and_then(|lead| shown(lead.id))
        .and_then(|(bubble, phase)| pose_of(&registry, presented, (bubble, *phase), pictures.held));
    let draw = pictures
        .held
        .and_then(|held| portrait_of(&registry, *clock, held.pose()));
    if pictures.portrait_draw != draw {
        pictures.portrait_draw = draw;
    }
}

/// Takes up the picture the map draws the looked-at watchtower or resource node with. Each picture
/// is registered once and stays: a map has a handful.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn refresh_map_object(
    mut contexts: EguiContexts<'_, '_>,
    session: Res<'_, BattleSession>,
    selection: Res<'_, BattleSelection>,
    billboards: Query<'_, '_, (&MapObject, &MeshMaterial3d<StandardMaterial>)>,
    materials: Res<'_, Assets<StandardMaterial>>,
    mut pictures: ResMut<'_, HudPictures>,
) {
    let record = selection.map_object().zip(session.world());
    // The map's records hold the watchtowers after the resources.
    let record = record.map(|(object, world)| match object {
        MapObjectId::Node(id) => id.0 as usize,
        MapObjectId::Tower(index) => world.map.resources().len() + index,
    });
    let image = record.and_then(|record| {
        let (_, material) = billboards
            .iter()
            .find(|(object, _)| object.index() == record)?;
        materials.get(&material.0)?.base_color_texture.as_ref()
    });
    if pictures.map_object.as_ref().map(|(shown, _)| shown) != image {
        pictures.map_object = image.map(|image| (image.clone(), contexts.add_image(image.clone())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_is_found_by_identity_and_only_when_its_atlas_is_there() {
        let atlas = AssetId::<Image>::default();
        let draw = PictureDraw {
            shown: atlas,
            fit: atlas,
            shown_window: [0.0, 0.0, 1.0, 1.0],
            fit_window: [0.0, 0.0, 1.0, 1.0],
            layers: [0; 3],
            blend: 0.0,
            margin: STILL_MARGIN,
            gain: STILL_GAIN,
            crop: STILL_CROP,
            alpha: [true; 2],
            locked: false,
        };
        let cells = (0..20_u16)
            .map(|index| Cell {
                unit_type: UnitTypeId(index * 3),
                draw: (index != 4).then_some(draw),
            })
            .collect();
        let pictures = HudPictures {
            sheet: Some((Handle::default(), egui::TextureId::User(7))),
            cells,
            ..HudPictures::default()
        };
        assert_eq!(pictures.still(UnitTypeId(1)), None, "not in the catalog");
        assert_eq!(pictures.still(UnitTypeId(12)), None, "no atlas");
        // Twenty identities fill forty cells, three rows of sixteen: the eighteenth stands in the
        // second column of the second row, its locked still twenty cells on in the third.
        let at = |column: f32, row: f32| {
            let corner = |column: f32, row: f32| egui::pos2(column / 16.0, row / 3.0);
            egui::Rect::from_min_max(corner(column, row), corner(column + 1.0, row + 1.0))
        };
        let uv = |picture: Option<Picture>| picture.map(|picture| picture.uv);
        assert_eq!(uv(pictures.still(UnitTypeId(51))), Some(at(1.0, 1.0)));
        let locked = pictures.locked_still(UnitTypeId(51));
        assert_eq!(uv(locked), Some(at(5.0, 2.0)));
        let draws: Vec<_> = pictures.sheet_draws().collect();
        assert_eq!(draws.len(), 40);
        assert_eq!(draws[17], Some(draw));
        assert!(draws[37].is_some_and(|draw| draw.locked));
        assert_eq!(pictures.portrait(), None, "nobody is in focus");
    }
}
