//! What a player sees when a match opens, and when a key leads back to a base: the own hall and
//! the whole resource field.
//!
//! # Responsibility
//! [`OpeningSights`] gathers what a base has to show, at the start from the map and the battle's
//! first world, and says where a camera has to look so that all of it is in the part of the window
//! that the panels leave free.
//!
//! # How it fits
//! The battle's commit gathers the sights ([`crate::runtime_battle`]), and
//! [`camera_control_system`](crate::camera::camera_control_system) asks for the target on every
//! frame until the player moves the view, so a window that changes its size keeps them. During the
//! match [`BaseView`](crate::battle_hud::base_view::BaseView) asks once for each press of a key. The
//! camera's viewport is that free part, so its lens alone tells what is in view.
//!
//! # Invariants
//! - The view is only moved, never zoomed.
//! - Where not everything fits, the hall, the workers and the minerals win over the gas, and the gas
//!   over keeping clear of the hints.

use crate::camera::{RtsCamera, DEFAULT_CAMERA_PITCH_RAD};
use crate::map_billboard::MapVisualEntry;
use crate::runtime_battle::{ground_at, BattleDefinition, MapVisualCatalog};
use bevy::prelude::*;
use sim_core::SimWorld;
use sim_map::GameMap;
use sim_types::{PlayerId, ResourceNodeId, SimScalar, SimVec2};

/// Room at the top of the world that the hints and notices of a match take, in logical pixels.
const HINT_ROOM: f32 = 84.0;

/// The outermost points of what the view of a base shows, in Bevy world space.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpeningSights {
    /// Of the hall, the units about it and the minerals.
    first: Vec<Vec3>,
    /// Of the gas.
    gas: Vec<Vec3>,
}

/// The targets along one axis from which something is in view, lowest and highest, in world
/// units. Empty when the lowest is above the highest.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span(f32, f32);

impl Span {
    /// Every target.
    const ALL: Self = Self(f32::NEG_INFINITY, f32::INFINITY);

    const fn and(self, other: Self) -> Self {
        Self(self.0.max(other.0), self.1.min(other.1))
    }

    /// Whether `target` is one of these, give or take what rounding costs.
    fn holds(self, target: f32) -> bool {
        (self.0 - 1e-3..=self.1 + 1e-3).contains(&target)
    }

    const fn middle(self) -> f32 {
        f32::midpoint(self.0, self.1)
    }

    /// The target that grants as many of `wishes` as possible, the first ones first, and lies in
    /// the middle of what they leave. The first wish that cannot be granted is come near to.
    fn best(wishes: [Self; 3]) -> f32 {
        let mut granted = wishes[0];
        for wish in wishes {
            let both = granted.and(wish);
            if both.0 > both.1 {
                return if granted.0 > granted.1 {
                    granted.middle()
                } else {
                    wish.middle().clamp(granted.0, granted.1)
                };
            }
            granted = both;
        }
        granted.middle()
    }
}

impl OpeningSights {
    /// The sights of `local`'s start in `world`, the battle of `definition` before its first tick.
    /// `None` when the player has no start or no resource field lies beside it.
    pub(crate) fn of_start(
        definition: &BattleDefinition,
        world: &SimWorld,
        local: PlayerId,
    ) -> Option<Self> {
        let starts = &definition.document.start_locations;
        let start = starts.iter().find(|start| start.player_slot == local.0)?;
        let middle = |cell: u32, cells: u8| {
            SimScalar::from_num(cell) + SimScalar::from_num(cells) * SimScalar::HALF
        };
        let hall = SimVec2::new(
            middle(start.cell.0, start.footprint.0),
            middle(start.cell.1, start.footprint.1),
        );
        let map = &world.map;
        let (mut sights, reach) = Self::of_field(map, &definition.visuals, hall, |_| true)?;
        // An army that a scenario posts elsewhere is not part of the start.
        let own = world.entities.values().filter(|unit| unit.owner == local);
        for unit in own.filter(|unit| unit.position.distance(hall) <= reach) {
            let archetype = world.catalog.get(unit.unit_type_id);
            let radius = archetype.map_or(0.0, |archetype| archetype.drawn_radius().to_f32());
            sights.add(ground_at(map, unit.position), radius);
        }
        Some(sights)
    }

    /// The sights of the resource field that a hall at `hall` (world units) mines, without the hall,
    /// and how far from it the farthest node lies, in world units. `stands` says which nodes the
    /// player still believes to be there. `None` when none of them is, or no field lies beside
    /// the hall.
    pub(crate) fn of_field(
        map: &GameMap,
        visuals: &MapVisualCatalog,
        hall: SimVec2,
        stands: impl Fn(ResourceNodeId) -> bool,
    ) -> Option<(Self, SimScalar)> {
        let mut field = opponent::field_beside(map, hall)?;
        field.minerals.retain(|(id, _)| stands(*id));
        field.gas.retain(|(id, _)| stands(*id));
        let nodes = field.minerals.iter().chain(&field.gas);
        let reach = nodes.map(|(_, place)| place.distance(hall)).max()?;
        let pictures = |nodes: &[(ResourceNodeId, SimVec2)], visual: &MapVisualEntry| {
            let corners = nodes
                .iter()
                .flat_map(|(_, place)| picture_corners(visual, ground_at(map, *place)));
            corners.collect::<Vec<_>>()
        };
        let sights = Self {
            first: pictures(&field.minerals, &visuals.mineral),
            gas: pictures(&field.gas, &visuals.gas),
        };
        Some((sights, reach))
    }

    /// Adds a hall or unit of `radius` world units that stands at `ground`.
    pub(crate) fn add(&mut self, ground: Vec3, radius: f32) {
        let rim = [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z, Vec3::Y];
        self.first.extend(rim.map(|side| ground + side * radius));
    }

    /// Whether `camera` has all of the sights in view through `lens`, a perspective one.
    pub(crate) fn are_in_view(&self, camera: &RtsCamera, lens: &Camera) -> bool {
        let mut points = self.first.iter().chain(&self.gas);
        points.all(|point| is_in_view(camera, lens, *point))
    }

    /// The target from which `camera` shows the sights through `lens`, a perspective one. `bound`
    /// moves a target to where the map allows it, along each axis by itself.
    pub(crate) fn target(
        &self,
        camera: &RtsCamera,
        lens: &Camera,
        bound: impl Fn(Vec2) -> Vec2,
    ) -> Vec2 {
        let height = lens.logical_viewport_size().map_or(0.0, |size| size.y);
        let half = half_view(lens);
        // At least the lower half of a very low window stays for the sights.
        let hints = (2.0 * HINT_ROOM / height.max(1.0)).min(1.0);
        self.look(camera, half, half.y * (1.0 - hints), bound)
    }

    /// [`Self::target`] for a lens whose view is `half` as wide and high as it is deep, and has no
    /// hints below `clear` above its middle, by the same measure.
    fn look(
        &self,
        camera: &RtsCamera,
        half: Vec2,
        clear: f32,
        bound: impl Fn(Vec2) -> Vec2,
    ) -> Vec2 {
        let all = |span: &dyn Fn(Vec3) -> Span, points: &[Vec3]| {
            let spans = points.iter().map(|point| span(*point));
            spans.fold(Span::ALL, Span::and)
        };
        let wishes = |open: &dyn Fn(Vec3) -> Span, clear: &dyn Fn(Vec3) -> Span| {
            let first = all(open, &self.first);
            let whole = first.and(all(open, &self.gas));
            let unhinted = all(clear, &self.first).and(all(clear, &self.gas));
            [first, whole, unhinted]
        };
        let rows = wishes(&|point| rows(camera, point, half.y, half.y), &|point| {
            rows(camera, point, clear, half.y)
        });
        let y = bound(Vec2::new(camera.target.x, Span::best(rows))).y;
        let columns = |point| columns(camera, point, y, half.x);
        let x = Span::best(wishes(&columns, &columns));
        bound(Vec2::new(x, y))
    }
}

/// Whether `camera` has `point` in view through `lens`, a perspective one.
pub(crate) fn is_in_view(camera: &RtsCamera, lens: &Camera, point: Vec3) -> bool {
    let (half, target) = (half_view(lens), camera.target);
    rows(camera, point, half.y, half.y).holds(target.y)
        && columns(camera, point, target.y, half.x).holds(target.x)
}

/// Half the width and height of what `lens` shows, as shares of the depth.
fn half_view(lens: &Camera) -> Vec2 {
    let clip = lens.clip_from_view();
    Vec2::new(clip.x_axis.x.recip(), clip.y_axis.y.recip())
}

/// The corners of the picture of a map object of the kind `visual` that stands at `ground`.
fn picture_corners(visual: &MapVisualEntry, ground: Vec3) -> [Vec3; 4] {
    let facing = Quat::from_rotation_x(-DEFAULT_CAMERA_PITCH_RAD);
    let picture = visual.stand(ground).transform(facing);
    let half = visual.size * 0.5;
    [(-half, -half), (half, -half), (-half, half), (half, half)]
        .map(|(x, y)| picture.transform_point(Vec3::new(x, y, 0.0)))
}

/// The target rows (world z) from which `camera` shows `point` no higher than `up` above and no
/// lower than `down` below the middle of its view, both as shares of the depth.
///
/// Relative to the target, a point `z` nearer and `y` higher has the depth
/// `distance - y sin - z cos` and stands `y cos - z sin` above the middle.
fn rows(camera: &RtsCamera, point: Vec3, up: f32, down: f32) -> Span {
    let (sin, cos) = camera.pitch.sin_cos();
    let y = point.y - camera.look_at_y;
    let depth = camera.distance - y * sin;
    let farthest = (y * cos - up * depth) / (sin - up * cos);
    let nearest = (y * cos + down * depth) / (sin + down * cos);
    Span(point.z - nearest, point.z - farthest)
}

/// The target columns (world x) from which `camera`, looking at the row `target_y`, shows `point`
/// no further than `side` beside the middle of its view, as a share of the depth.
fn columns(camera: &RtsCamera, point: Vec3, target_y: f32, side: f32) -> Span {
    let (sin, cos) = camera.pitch.sin_cos();
    let y = point.y - camera.look_at_y;
    let reach = side * (camera.distance - y * sin - (point.z - target_y) * cos);
    Span(point.x - reach, point.x + reach)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view 0.4 of its depth high to either side of the middle and twice as wide.
    const HALF: Vec2 = Vec2::new(0.8, 0.4);

    fn look(sights: &OpeningSights, clear: f32) -> RtsCamera {
        let mut camera = RtsCamera::default();
        camera.target = sights.look(&camera, HALF, clear, |target| target);
        camera
    }

    /// Where `camera` shows `point`, each axis from -1 to 1 within the view.
    fn seen(camera: &RtsCamera, point: Vec3) -> Vec2 {
        let view = camera.compute_transform().compute_matrix().inverse();
        let at = view.transform_point3(point);
        at.truncate() / -at.z / HALF
    }

    #[test]
    fn a_point_at_the_end_of_its_span_is_at_the_edge_of_the_view() {
        let mut camera = RtsCamera::default();
        let point = Vec3::new(9.0, 2.5, 7.0);
        let rows = rows(&camera, point, 0.2, HALF.y);
        for (row, edge) in [(rows.0, -1.0), (rows.1, 0.5)] {
            camera.target.y = row;
            assert!((seen(&camera, point).y - edge).abs() < 1e-4);
            let columns = columns(&camera, point, row, HALF.x);
            for (column, side) in [(columns.0, 1.0), (columns.1, -1.0)] {
                camera.target.x = column;
                assert!((seen(&camera, point).x - side).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn minerals_win_over_gas_and_gas_over_the_hints() {
        let sights = |mineral: f32, gas: f32| OpeningSights {
            first: vec![Vec3::ZERO, Vec3::new(0.0, 0.0, mineral)],
            gas: vec![Vec3::new(0.0, 0.0, gas)],
        };
        let is_in = |camera: &RtsCamera, z: f32, top: f32| {
            let y = seen(camera, Vec3::new(0.0, 0.0, z)).y;
            (-1.001..=top + 0.001).contains(&y)
        };
        // All fits below the hints, which take the upper quarter.
        let camera = look(&sights(6.0, 9.0), HALF.y * 0.5);
        assert!(is_in(&camera, 0.0, 0.5) && is_in(&camera, 9.0, 0.5));
        // All fits, but not below the hints.
        let camera = look(&sights(6.0, 19.0), HALF.y * 0.5);
        assert!(is_in(&camera, 0.0, 1.0) && is_in(&camera, 19.0, 1.0));
        assert!(!is_in(&camera, 0.0, 0.5));
        // The gas is too far away on either side.
        for gas in [40.0, -40.0] {
            let camera = look(&sights(6.0, gas), HALF.y);
            assert!(is_in(&camera, 0.0, 1.0) && is_in(&camera, 6.0, 1.0));
            assert!(!is_in(&camera, gas, 1.0));
        }
    }

    #[test]
    fn a_view_too_small_for_the_minerals_shows_their_middle() {
        let sights = OpeningSights {
            first: vec![Vec3::ZERO, Vec3::new(100.0, 0.0, 0.0)],
            gas: Vec::new(),
        };
        assert!((look(&sights, HALF.y).target.x - 50.0).abs() < 1e-3);
    }
}
