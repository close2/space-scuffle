//! The structure cover of a map's doodads (plan `docs/plans/2026-12-16-map-look.md` D-10): one
//! `R8Uint` texel per map cell, non-zero where a shown structure's footprint covers the cell,
//! read by `doodad.wgsl`'s vertex shader to collapse a sprite anchored there.
//!
//! # Responsibility
//! - [`create_cover_image`] allocates the map-sized texture once, every cell clear. Like the fog
//!   field it is a render-world asset: Bevy moves it out of the main world when it uploads it,
//!   and its texels are written in place there.
//! - [`update_doodad_cover`] (main world) gathers the footprints the viewer is shown: the
//!   structure bubbles of the presented [`RenderSnapshot`](sim_types::RenderSnapshot) that
//!   [`presence_of`] draws, and the remembered structure images of the
//!   [`PlayerView`](sim_types::PlayerView) the [`BattleFog`] copied. When that set changes it
//!   adds or removes only the footprints that appeared or vanished in a per-cell count
//!   ([`DoodadCoverState`]) and lists them as dirty.
//! - [`extract_doodad_cover`] and [`upload_doodad_cover`] (render world) copy the dirty
//!   footprints' cells into a retained mirror and write each one into the texture with its own
//!   `queue.write_texture` of the footprint's rectangle; the whole mirror is written only when
//!   the texture is new (a new map).
//!
//! # How it fits
//! [`super::spawn_doodads`] creates the image with the doodad field and keeps its handle and the
//! map's size in [`DoodadCover`]. The writer reads presentation data only, never the
//! simulation (D-9): which structures stand where is what the snapshot and the view say. A map
//! without doodads has no [`DoodadCover`], and the writer does nothing.
//!
//! # Invariants
//! - The image is allocated once per map and never resized.
//! - A texel is non-zero exactly when at least one held footprint covers its cell: the count
//!   adds one per footprint over the cell and removes one when it vanishes.
//! - The update visits only the cells of footprints that changed ([`DoodadCoverState::cells_written`]
//!   counts them), so a frame on which the shown structures are the same visits none, and once
//!   the map's buffers exist nothing here allocates.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::render_asset::{RenderAssetUsages, RenderAssets};
use bevy::render::render_resource::{
    Extent3d, ImageDataLayout, Origin3d, TextureDimension, TextureFormat, TextureId,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::texture::GpuImage;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSet};
use sim_types::{BubbleRenderInstance, ShapeKind};

use crate::battle_pipeline::fog::{presence_of, BattleFog};
use crate::battle_pipeline::session::BattleSession;

/// The cover texture of a [`super::DoodadField`] and the size of its map.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct DoodadCover {
    /// The `R8Uint` cover image ([`create_cover_image`]), a render-world asset.
    pub image: Handle<Image>,
    /// The map's width and height in cells: the image's size.
    pub size: UVec2,
}

/// The `width × height` cover image: `R8Uint`, every cell 0 (nothing covered).
#[must_use]
pub fn create_cover_image(width: u32, height: u32) -> Image {
    let mut image = Image::new_fill(
        Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0],
        TextureFormat::R8Uint,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = bevy::image::ImageSampler::nearest();
    image
}

/// A structure footprint clipped to the map: its minimum cell and its size, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CoverRect {
    /// Minimum cell column.
    pub x: u32,
    /// Minimum cell row (the simulation's `y`, Bevy's `z`).
    pub y: u32,
    /// Width in cells, at least 1.
    pub w: u32,
    /// Height in cells, at least 1.
    pub h: u32,
}

impl CoverRect {
    /// Cells the footprint covers.
    #[must_use]
    pub const fn area(self) -> u64 {
        self.w as u64 * self.h as u64
    }
}

/// The footprint of a structure record on a `size` map: the `footprint_w × footprint_h` cells
/// centred on the record's `world_pos` (the simulation places a structure's centre at its
/// minimum cell plus half its size), clipped to the map. `None` for a record that is not a
/// structure or lies wholly off the map.
#[must_use]
pub fn footprint_rect(bubble: &BubbleRenderInstance, size: UVec2) -> Option<CoverRect> {
    let ShapeKind::BuildingDome {
        footprint_w,
        footprint_h,
        ..
    } = bubble.shape
    else {
        return None;
    };
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a rounded world coordinate of a structure on a map is a small integer"
    )]
    let corner =
        |centre: f32, extent: u8| (f64::from(centre) - f64::from(extent) / 2.0).round() as i64;
    let (x0, y0) = (
        corner(bubble.world_pos[0], footprint_w),
        corner(bubble.world_pos[1], footprint_h),
    );
    let (w, h) = (i64::from(footprint_w), i64::from(footprint_h));
    let clip = |lo: i64, extent: i64, limit: u32| {
        let start = lo.clamp(0, i64::from(limit));
        let end = (lo + extent).clamp(0, i64::from(limit));
        (end > start).then(|| (u32::try_from(start).ok(), u32::try_from(end - start).ok()))
    };
    let (Some(x), Some(w)) = clip(x0, w, size.x)? else {
        return None;
    };
    let (Some(y), Some(h)) = clip(y0, h, size.y)? else {
        return None;
    };
    Some(CoverRect { x, y, w, h })
}

/// The cover as the main world holds it: the per-cell counts, the footprints they hold and the
/// footprints changed by the last update.
#[derive(Resource, Debug, Default)]
pub struct DoodadCoverState {
    /// The cover image of the map the counts are for.
    image: Option<AssetId<Image>>,
    /// The map's width and height in cells.
    size: UVec2,
    /// Row-major: how many held footprints cover each cell, saturating at 255.
    counts: Vec<u8>,
    /// The held footprints, sorted.
    shown: Vec<CoverRect>,
    /// Scratch: the footprints the viewer is shown now, sorted.
    wanted: Vec<CoverRect>,
    /// The footprints whose cells the last update changed.
    dirty: Vec<CoverRect>,
    /// Moves on every update that changed a cell or the map.
    generation: u64,
    /// Cells visited by updates so far (T-5).
    cells_written: u64,
}

impl DoodadCoverState {
    /// Cells the updates have written so far: the sum of the areas of every footprint that
    /// appeared or vanished.
    #[must_use]
    pub const fn cells_written(&self) -> u64 {
        self.cells_written
    }

    /// The held footprints, sorted.
    #[must_use]
    pub fn shown(&self) -> &[CoverRect] {
        &self.shown
    }

    /// Whether the cell `(x, y)` is covered.
    #[must_use]
    pub fn covers(&self, x: u32, y: u32) -> bool {
        x < self.size.x && y < self.size.y && self.counts[(y * self.size.x + x) as usize] != 0
    }

    /// The `(name, address, capacity)` of every buffer the state retains, for the steady-state
    /// tests.
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        [
            (
                "cover.counts",
                self.counts.as_ptr().addr(),
                self.counts.capacity(),
            ),
            (
                "cover.shown",
                self.shown.as_ptr().addr(),
                self.shown.capacity(),
            ),
            (
                "cover.wanted",
                self.wanted.as_ptr().addr(),
                self.wanted.capacity(),
            ),
            (
                "cover.dirty",
                self.dirty.as_ptr().addr(),
                self.dirty.capacity(),
            ),
        ]
        .into_iter()
    }

    /// Starts the cover of a new map (or of none): every cell clear, nothing held.
    fn reset(&mut self, image: Option<AssetId<Image>>, size: UVec2) {
        self.image = image;
        self.size = size;
        self.counts.clear();
        self.counts.resize(size.x as usize * size.y as usize, 0);
        self.shown.clear();
        self.dirty.clear();
        self.generation += 1;
    }

    /// Adds one to (`add`) or removes one from every cell count of `rect`, and lists it dirty.
    fn apply(&mut self, rect: CoverRect, add: bool) {
        let width = self.size.x as usize;
        for row in rect.y..rect.y + rect.h {
            let start = row as usize * width + rect.x as usize;
            for count in &mut self.counts[start..start + rect.w as usize] {
                *count = if add {
                    count.saturating_add(1)
                } else {
                    count.saturating_sub(1)
                };
            }
        }
        self.cells_written += rect.area();
        self.dirty.push(rect);
    }

    /// Makes the held footprints the wanted ones: removes those that vanished and adds those
    /// that appeared, both sorted lists walked once (a multiset difference).
    fn commit_wanted(&mut self) {
        self.dirty.clear();
        let (mut i, mut j) = (0, 0);
        while i < self.shown.len() || j < self.wanted.len() {
            let (old, new) = (self.shown.get(i).copied(), self.wanted.get(j).copied());
            match (old, new) {
                (Some(a), Some(b)) if a == b => {
                    i += 1;
                    j += 1;
                }
                (Some(a), b) if b.is_none_or(|b| a < b) => {
                    self.apply(a, false);
                    i += 1;
                }
                (_, Some(b)) => {
                    self.apply(b, true);
                    j += 1;
                }
                (_, None) => break,
            }
        }
        std::mem::swap(&mut self.shown, &mut self.wanted);
        self.generation += 1;
    }
}

/// Fills `out` with the footprints `fog`'s viewer is shown on a `size` map, sorted: every
/// structure bubble of `bubbles` that [`presence_of`] draws and, under fog, every remembered
/// structure image.
pub fn shown_footprints(
    bubbles: &[BubbleRenderInstance],
    fog: Option<&BattleFog>,
    size: UVec2,
    out: &mut Vec<CoverRect>,
) {
    out.clear();
    let drawn = bubbles
        .iter()
        .filter(|bubble| presence_of(fog, bubble).is_drawn());
    let remembered = fog
        .map_or(&[][..], BattleFog::remembered_structures)
        .iter()
        .map(|image| &image.bubble);
    out.extend(
        drawn
            .chain(remembered)
            .filter_map(|b| footprint_rect(b, size)),
    );
    out.sort_unstable();
}

// PERFORMANCE RATIONALE:
// Why: The shown structures change only when one is placed, razed, seen or forgotten, but the
// set is read on every frame; rebuilding the map-sized cover on every change would visit every
// cell, and re-adding the image would make Bevy create a new texture.
// What: The footprints are gathered into a retained sorted list and compared with the held one;
// only the footprints that differ touch the per-cell counts, and only their rectangles are
// written into the texture in place (`upload_doodad_cover`).
// Trade-off: Three retained lists and a count per cell instead of one bitmap rebuilt from scratch.
/// Brings the cover up to the footprints the viewer is shown (module docs).
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn update_doodad_cover(
    session: Option<Res<'_, BattleSession>>,
    fog: Option<Res<'_, BattleFog>>,
    fields: Query<'_, '_, &DoodadCover>,
    mut state: ResMut<'_, DoodadCoverState>,
) {
    let state = state.as_mut();
    let Ok(cover) = fields.get_single() else {
        if state.image.is_some() {
            state.reset(None, UVec2::ZERO);
        }
        return;
    };
    if state.image != Some(cover.image.id()) || state.size != cover.size {
        state.reset(Some(cover.image.id()), cover.size);
    }
    match session.as_deref().filter(|session| session.is_ready()) {
        Some(session) => shown_footprints(
            &session.frames.presented().bubbles,
            fog.as_deref(),
            state.size,
            &mut state.wanted,
        ),
        None => state.wanted.clear(),
    }
    if state.wanted == state.shown {
        state.dirty.clear();
        return;
    }
    state.commit_wanted();
}

/// What the render world wrote, shared with the main world.
#[derive(Resource, Clone, Debug, Default)]
pub struct DoodadCoverEvidence(Arc<CoverCounters>);

/// The counters behind [`DoodadCoverEvidence`].
#[derive(Debug, Default)]
struct CoverCounters {
    texels: AtomicU64,
    writes: AtomicU64,
    textures: AtomicU64,
}

impl DoodadCoverEvidence {
    /// Texels written into cover textures so far.
    #[must_use]
    pub fn texels(&self) -> u64 {
        self.0.texels.load(Ordering::Relaxed)
    }

    /// `write_texture` calls so far.
    #[must_use]
    pub fn writes(&self) -> u64 {
        self.0.writes.load(Ordering::Relaxed)
    }

    /// Distinct cover textures written so far: one per map with doodads.
    #[must_use]
    pub fn textures(&self) -> u64 {
        self.0.textures.load(Ordering::Relaxed)
    }
}

/// Installs the main-world state and writer, and extraction and upload in the render world when
/// one exists.
pub(super) fn build_cover(app: &mut App) {
    let evidence = DoodadCoverEvidence::default();
    app.init_resource::<DoodadCoverState>()
        .insert_resource(evidence.clone())
        .add_systems(
            Update,
            update_doodad_cover.in_set(crate::battle_pipeline::BattleSet::Present),
        );
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .insert_resource(evidence)
        .init_resource::<ExtractedCover>()
        .add_systems(ExtractSchedule, extract_doodad_cover)
        .add_systems(
            Render,
            upload_doodad_cover.in_set(RenderSet::PrepareResources),
        );
}

/// The cover as the render world mirrors it.
#[derive(Resource, Debug, Default)]
pub struct ExtractedCover {
    image: Option<AssetId<Image>>,
    size: UVec2,
    /// Row-major mirror of the main world's counts.
    cells: Vec<u8>,
    /// The main world's generation the mirror is from.
    generation: u64,
    /// Footprints copied but not yet written into the texture.
    pending: Vec<CoverRect>,
    /// The texture last written whole, if any.
    written: Option<TextureId>,
}

/// Mirrors the main world's cover: the whole of it for a new map, else only the cells of the
/// footprints its last update changed.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn extract_doodad_cover(
    state: Extract<'_, '_, Res<'_, DoodadCoverState>>,
    mut extracted: ResMut<'_, ExtractedCover>,
) {
    let extracted = extracted.as_mut();
    if extracted.generation == state.generation {
        return;
    }
    extracted.generation = state.generation;
    if extracted.image != state.image || extracted.size != state.size {
        extracted.image = state.image;
        extracted.size = state.size;
        extracted.cells.clear();
        extracted.cells.extend_from_slice(&state.counts);
        extracted.pending.clear();
        extracted.written = None;
        return;
    }
    let width = state.size.x as usize;
    for &rect in &state.dirty {
        for row in rect.y..rect.y + rect.h {
            let start = row as usize * width + rect.x as usize;
            let span = start..start + rect.w as usize;
            extracted.cells[span.clone()].copy_from_slice(&state.counts[span]);
        }
        extracted.pending.push(rect);
    }
}

// PERFORMANCE RATIONALE:
// Why: Re-adding or modifying the cover `Image` asset would make Bevy clone its bytes into the
// render world and create a new texture and bind group.
// What: The image is a render-world asset uploaded once; a changed footprint's rectangle is
// written in place from the mirror with one `queue.write_texture`, its rows strided by the
// map's width.
// Trade-off: A render-world system tied to the `GpuImage` layout (an `R8Uint` texture of the
// map's size, one byte per texel) instead of the asset API.
/// Writes the pending footprints (or, for a texture not yet written, the whole mirror) into the
/// cover texture.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn upload_doodad_cover(
    queue: Res<'_, RenderQueue>,
    images: Res<'_, RenderAssets<GpuImage>>,
    mut extracted: ResMut<'_, ExtractedCover>,
    evidence: Res<'_, DoodadCoverEvidence>,
) {
    let extracted = extracted.as_mut();
    let Some(image) = extracted.image.and_then(|id| images.get(id)) else {
        return;
    };
    let size = extracted.size;
    if image.size != size || extracted.cells.len() != size.x as usize * size.y as usize {
        return;
    }
    let texture = image.texture.id();
    let whole = CoverRect {
        x: 0,
        y: 0,
        w: size.x,
        h: size.y,
    };
    if extracted.written != Some(texture) {
        evidence.0.textures.fetch_add(1, Ordering::Relaxed);
        extracted.pending.clear();
        extracted.pending.push(whole);
        extracted.written = Some(texture);
    }
    for &rect in &extracted.pending {
        queue.write_texture(
            bevy::render::render_resource::ImageCopyTexture {
                origin: Origin3d {
                    x: rect.x,
                    y: rect.y,
                    z: 0,
                },
                ..image.texture.as_image_copy()
            },
            &extracted.cells,
            ImageDataLayout {
                offset: u64::from(rect.y) * u64::from(size.x) + u64::from(rect.x),
                bytes_per_row: Some(size.x),
                rows_per_image: Some(rect.h),
            },
            Extent3d {
                width: rect.w,
                height: rect.h,
                depth_or_array_layers: 1,
            },
        );
        evidence.0.texels.fetch_add(rect.area(), Ordering::Relaxed);
        evidence.0.writes.fetch_add(1, Ordering::Relaxed);
    }
    extracted.pending.clear();
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed fixture should fail the test")]
mod tests {
    use super::*;
    use sim_types::FootprintShape;

    #[test]
    fn the_cover_starts_clear_and_map_sized() {
        let image = create_cover_image(5, 3);
        assert_eq!(image.texture_descriptor.format, TextureFormat::R8Uint);
        assert_eq!(image.texture_descriptor.size.width, 5);
        assert_eq!(image.texture_descriptor.size.height, 3);
        assert_eq!(image.data.len(), 15);
        assert!(image.data.iter().all(|&b| b == 0));
    }

    fn record(shape: ShapeKind, x: f32, y: f32) -> BubbleRenderInstance {
        use sim_types::enums::{AnimState, SilhouetteClass, WeaponVisualKind};
        BubbleRenderInstance {
            entity_id: sim_types::EntityId(1),
            shape,
            silhouette: SilhouetteClass::LightProngs,
            unit_type: sim_types::UnitTypeId(1),
            owner: sim_types::PlayerId(0),
            world_pos: [x, y, 0.0],
            ground_z: 0.0,
            radius: 0.5,
            velocity: [0.0, 0.0],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: false,
            weapon_visual: WeaponVisualKind::Hitscan,
            attack_target_pos: None,
            anim_state: AnimState::Idle,
            attack_swing: None,
            hp_ratio: 1.0,
            shield_ratio: 1.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_or_queue_progress: None,
            selected: false,
            concealment: sim_types::Concealment::None,
            speed_boosted: false,
            stance: sim_types::StanceView::default(),
            status: sim_types::StatusFlags::default(),
            construction_hp_ratio: None,
            raises_itself: false,
            barrier_ratio: 0.0,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    fn structure(x: f32, y: f32, w: u8, h: u8) -> BubbleRenderInstance {
        record(
            ShapeKind::BuildingDome {
                footprint_w: w,
                footprint_h: h,
                shape: FootprintShape::full(w, h),
            },
            x,
            y,
        )
    }

    #[test]
    fn a_footprint_is_the_cells_centred_on_the_structure() {
        let size = UVec2::new(20, 10);
        // A 3×3 structure whose minimum cell is (4, 2) stands at (5.5, 3.5).
        assert_eq!(
            footprint_rect(&structure(5.5, 3.5, 3, 3), size),
            Some(CoverRect {
                x: 4,
                y: 2,
                w: 3,
                h: 3
            })
        );
        // A 2×2 at minimum cell (0, 0) stands at (1, 1).
        assert_eq!(
            footprint_rect(&structure(1.0, 1.0, 2, 2), size),
            Some(CoverRect {
                x: 0,
                y: 0,
                w: 2,
                h: 2
            })
        );
    }

    #[test]
    fn a_footprint_is_clipped_to_the_map_and_a_unit_has_none() {
        let size = UVec2::new(20, 10);
        assert_eq!(
            footprint_rect(&structure(19.5, 9.5, 3, 3), size),
            Some(CoverRect {
                x: 18,
                y: 8,
                w: 2,
                h: 2
            })
        );
        assert_eq!(footprint_rect(&structure(40.0, 4.0, 2, 2), size), None);
        let unit = record(ShapeKind::UnitSphere, 5.0, 5.0);
        assert_eq!(footprint_rect(&unit, size), None);
    }

    fn state(size: UVec2) -> DoodadCoverState {
        let mut state = DoodadCoverState::default();
        state.reset(Some(AssetId::default()), size);
        state
    }

    fn commit(state: &mut DoodadCoverState, rects: &[CoverRect]) {
        state.wanted.clear();
        state.wanted.extend_from_slice(rects);
        state.wanted.sort_unstable();
        state.commit_wanted();
    }

    #[test]
    fn only_the_changed_footprints_are_visited() {
        let mut state = state(UVec2::new(10, 10));
        let a = CoverRect {
            x: 1,
            y: 1,
            w: 2,
            h: 2,
        };
        let b = CoverRect {
            x: 5,
            y: 5,
            w: 3,
            h: 3,
        };
        commit(&mut state, &[a]);
        assert_eq!(state.cells_written(), 4);
        assert!(state.covers(1, 1) && state.covers(2, 2) && !state.covers(3, 3));
        commit(&mut state, &[a, b]);
        assert_eq!(state.cells_written(), 4 + 9, "a is held, only b is written");
        assert_eq!(state.dirty, [b]);
        commit(&mut state, &[b]);
        assert_eq!(state.cells_written(), 4 + 9 + 4);
        assert!(!state.covers(1, 1) && state.covers(7, 7));
        commit(&mut state, &[]);
        assert!(state.counts.iter().all(|&c| c == 0));
    }

    #[test]
    fn overlapping_footprints_keep_a_cell_covered_until_both_vanish() {
        let mut state = state(UVec2::new(10, 10));
        let a = CoverRect {
            x: 1,
            y: 1,
            w: 3,
            h: 3,
        };
        let b = CoverRect {
            x: 2,
            y: 2,
            w: 3,
            h: 3,
        };
        commit(&mut state, &[a, b]);
        commit(&mut state, &[b]);
        assert!(state.covers(3, 3), "b still covers the shared cell");
        assert!(!state.covers(1, 1));
        commit(&mut state, &[]);
        assert!(!state.covers(3, 3));
    }

    #[test]
    fn the_same_set_in_another_order_changes_nothing() {
        let mut state = state(UVec2::new(10, 10));
        let a = CoverRect {
            x: 1,
            y: 1,
            w: 2,
            h: 2,
        };
        let b = CoverRect {
            x: 5,
            y: 5,
            w: 2,
            h: 2,
        };
        commit(&mut state, &[b, a]);
        let written = state.cells_written();
        commit(&mut state, &[a, b]);
        assert_eq!(state.cells_written(), written);
        assert_eq!(state.dirty, []);
    }
}
