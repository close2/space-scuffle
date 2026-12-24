//! A battle bubble behind the edge of higher ground, drawn faintly through that ground.
//!
//! # Responsibility
//! The camera looks north and down, so a terrace hides a strip of the lower ground north of its
//! edge, and a unit standing there would vanish. This module draws the covered part of such a
//! bubble a second time, through the terrain: the same bubble (its media, its glass and the
//! owner's outline of Q0283), translucent, so it reads as standing behind and below the edge
//! (Q0287).
//!
//! # How it fits
//! - [`attach_behind_terrain_images`] gives every live battle bubble one hidden child
//!   ([`BehindTerrainImage`]). The child holds the bubble's own material handle, so the image is
//!   the bubble by construction and no material is written for it. What tells the two draws apart
//!   is the mesh: [`BubbleSharedMeshes::behind_terrain_mesh`] carries the marking attribute
//!   `ATTRIBUTE_BEHIND_TERRAIN`, from which `BubbleDomeMaterial::specialize` picks the pipeline
//!   that passes only where something opaque stands in front.
//! - [`update_behind_terrain_images`] shows the child while [`may_be_covered`] holds, and hides
//!   it otherwise, so a bubble on open ground is drawn exactly once, as it always was. The test
//!   may say yes for a bubble that is in full view beside an edge; the depth test then draws
//!   nothing. It decides cost, not pixels.
//!
//! # Invariants
//! - The image shows nothing the player may not see: it is a child of the bubble, so a bubble
//!   that fog hides hides it too, and an undetected unit has no bubble at all.
//! - Only [`LiveBattleBubble`]s have an image. The fog's snapshot images do not.
//! - A steady frame writes nothing: the one write, a visibility, compares first.

use crate::bubble_shader::{BubbleDomeMaterial, BubbleInstance, BubbleSharedMeshes};
use crate::doodads::ground_height;
use crate::scene_controller::LiveBattleBubble;
use crate::terrain::TerrainState;
use crate::RtsCamera;
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use sim_map::grid::GameMap;
use sim_types::enums::ShapeKind;

/// Marker of the image of a bubble seen through the terrain, a child of the bubble.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(NotShadowCaster)]
pub struct BehindTerrainImage;

/// The [`BehindTerrainImage`] of the bubble that holds it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BehindTerrainChild(pub Entity);

/// Ground distance between two samples of a sight line, in world units: half a cell, so a line
/// skips a cell only where it cuts less than that off its corner.
const SAMPLE_STEP: f32 = 0.5;

/// Least height of the covering ground above a bubble's foot, in world units. A third of a cliff
/// level: a cliff's top is always above it, the ramp a unit stands on is not within its radius.
const MIN_COVER_HEIGHT: f32 = 1.0;

/// Whether ground of `map` may stand between `eye` and any part of the sphere at `centre` with
/// `radius` whose lowest visible point is at height `foot`. All in Bevy world space, world units;
/// `top` is the height of the map's highest ground.
///
/// It follows the lowest sight line, from the foot's height at the sphere's near side, in the
/// middle and at both flanks. Every other line to the sphere runs above it, so `false` means the
/// bubble is in full view (up to [`SAMPLE_STEP`]).
// PERFORMANCE RATIONALE:
// Why: It runs every frame for every battle bubble (400 in a battle).
// What: A few height lookups along three short lines, which end at the height of the map's
// highest ground; a bubble on that ground takes none.
// Trade-off: Conservative near an edge: some bubbles in full view get a draw that fills no pixel.
#[must_use]
pub fn may_be_covered(
    map: &GameMap,
    top: f32,
    eye: Vec3,
    centre: Vec3,
    radius: f32,
    foot: f32,
) -> bool {
    let away = Vec2::new(eye.x - centre.x, eye.z - centre.z);
    let ground_distance = away.length();
    if ground_distance <= radius || eye.y <= foot {
        return false;
    }
    let towards = away / ground_distance;
    let near = Vec2::new(centre.x, centre.z) + towards * radius;
    let climb = (eye.y - foot) / (ground_distance - radius);
    let floor = foot + MIN_COVER_HEIGHT;
    [-radius, 0.0, radius].into_iter().any(|side| {
        let start = near + towards.perp() * side;
        let mut walked = SAMPLE_STEP;
        while foot + climb * walked < top {
            let at = start + towards * walked;
            if ground_height(map, at.x, at.y) > floor.max(foot + climb * walked) {
                return true;
            }
            walked += SAMPLE_STEP;
        }
        false
    })
}

/// Height of the highest ground of `map`, in world units.
fn highest_ground(map: &GameMap) -> f32 {
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| (x, y)))
        .filter_map(|(x, y)| map.cell(x, y).ok())
        .map(|cell| cell.cliff_level.height_f32())
        .fold(0.0, f32::max)
}

/// The live bubbles that have no image yet.
type Unattached = (Added<LiveBattleBubble>, Without<BehindTerrainChild>);

/// Gives every new live bubble its hidden image, which shares the bubble's material. Runs once
/// per render entity: a parked one keeps its image for the next unit.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn attach_behind_terrain_images(
    mut commands: Commands<'_, '_>,
    meshes: Option<Res<'_, BubbleSharedMeshes>>,
    added: Query<'_, '_, (Entity, &MeshMaterial3d<BubbleDomeMaterial>), Unattached>,
) {
    let Some(meshes) = meshes else {
        return;
    };
    for (bubble, material) in &added {
        let image = commands
            .spawn((
                Mesh3d(meshes.behind_terrain_mesh.clone()),
                material.clone(),
                Transform::IDENTITY,
                Visibility::Hidden,
                BehindTerrainImage,
            ))
            .set_parent(bubble)
            .id();
        commands.entity(bubble).insert(BehindTerrainChild(image));
    }
}

/// Shows the image of every live bubble on screen that ground may cover ([`may_be_covered`]) and
/// hides the others. A bubble off screen in the last frame keeps its image as it was, so the cost
/// follows the units in view; one that comes into view is right a frame later. `top` keeps the
/// map's highest ground between changes of the terrain.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn update_behind_terrain_images(
    terrain: Option<Res<'_, TerrainState>>,
    mut top: Local<'_, f32>,
    cameras: Query<'_, '_, &Transform, With<RtsCamera>>,
    bubbles: Query<
        '_,
        '_,
        (
            &Transform,
            &BubbleInstance,
            &BehindTerrainChild,
            &ViewVisibility,
        ),
        With<LiveBattleBubble>,
    >,
    mut images: Query<'_, '_, &mut Visibility, With<BehindTerrainImage>>,
) {
    let (Some(terrain), Ok(camera)) = (terrain, cameras.get_single()) else {
        return;
    };
    if terrain.is_changed() {
        *top = highest_ground(&terrain.map);
    }
    for (transform, bubble, child, on_screen) in &bubbles {
        if !on_screen.get() {
            continue;
        }
        let Ok(mut visibility) = images.get_mut(child.0) else {
            continue;
        };
        let (centre, radius) = (transform.translation, bubble.0.radius);
        let foot = match bubble.0.shape {
            ShapeKind::UnitSphere => centre.y - radius,
            ShapeKind::BuildingDome { .. } => centre.y,
        };
        let shown = may_be_covered(&terrain.map, *top, camera.translation, centre, radius, foot);
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Registers the two systems, in [`BattleSet::Present`](crate::battle_pipeline::BattleSet::Present).
pub struct BehindTerrainPlugin;

impl Plugin for BehindTerrainPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (attach_behind_terrain_images, update_behind_terrain_images)
                .chain()
                .in_set(crate::battle_pipeline::BattleSet::Present),
        );
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;
    use sim_map::grid::{CliffLevel, MapCell};

    /// Height of the test map's terrace.
    const TERRACE: f32 = 3.0;
    /// Row of the terrace's edge: cells from here on (towards the camera) are high.
    const EDGE: f32 = 20.0;

    /// Low ground north of [`EDGE`], a terrace south of it.
    fn map() -> GameMap {
        let mut map = GameMap::new(40, 40, MapCell::default_ground(CliffLevel(0))).expect("a map");
        for (x, y) in (20..40).flat_map(|y| (0..40).map(move |x| (x, y))) {
            map.cell_mut(x, y).expect("inside").cliff_level = CliffLevel(1);
        }
        map
    }

    /// [`may_be_covered`] for a unit of radius 0.4 at `(20, z)` on ground `ground`, seen by the
    /// match camera looking at it from 22 units away.
    fn covered(z: f32, ground: f32) -> bool {
        let centre = Vec3::new(20.0, ground + 0.4, z);
        let pitch = crate::camera::DEFAULT_CAMERA_PITCH_RAD;
        let eye = centre + Vec3::new(0.0, pitch.sin(), pitch.cos()) * 22.0;
        may_be_covered(&map(), TERRACE, eye, centre, 0.4, ground)
    }

    #[test]
    fn only_a_unit_in_the_strip_behind_the_edge_may_be_covered() {
        assert!(covered(EDGE - 0.5, 0.0), "right behind the edge");
        assert!(covered(EDGE - 1.5, 0.0), "its foot is still behind it");
        assert!(!covered(EDGE - 4.0, 0.0), "clear of the strip");
        assert!(
            !covered(EDGE + 0.5, TERRACE),
            "on the terrace, at its brink"
        );
        assert!(
            !covered(EDGE + 10.0, TERRACE),
            "in the middle of the terrace"
        );
        assert!(
            !covered(EDGE - 0.5, TERRACE + 0.5),
            "a flyer above the edge"
        );
    }

    #[test]
    fn a_terrace_beside_or_beyond_a_unit_covers_nothing() {
        let mut map = GameMap::new(40, 40, MapCell::default_ground(CliffLevel(0))).expect("a map");
        for (x, y) in (0..40).flat_map(|y| (0..40).map(move |x| (x, y))) {
            if y < 18 || !(18..22).contains(&x) {
                map.cell_mut(x, y).expect("inside").cliff_level = CliffLevel(1);
            }
        }
        let centre = Vec3::new(20.0, 0.4, 19.0);
        let eye = centre + Vec3::new(0.0, 18.0, 12.0);
        assert!(!may_be_covered(&map, TERRACE, eye, centre, 0.4, 0.0));
    }
}
