//! Which unit a click means: the one whose picture is under the pointer.
//!
//! # Responsibility
//! [`pick_bubble`] chooses among the bubbles along the pointer's ray by what is drawn there:
//! 1. the frontmost bubble whose picture holds the pointer, or misses it by at most
//!    [`PICK_MARGIN`]. The picture is what the look draws solid ([`picture_edge`]): a ball, a
//!    building's tile, and of a flyer only the ball in its clear shell, because the units and
//!    buildings below show through the shell;
//! 2. else the bubble with the nearest picture among those whose whole outline, the shell
//!    included, holds the pointer, so a flyer over open ground is as easy to hit as it looks;
//! 3. else the nearest pillar of a raised unit.
//!
//! # Invariants
//! - "Frontmost" is the order the bubbles are painted in: they are blended back to front by the
//!   depth of their middles, so of two overlapping pictures the click takes the one on top.
//! - The rule reads sizes and positions only, never a unit's type.

use bevy::prelude::*;
use sim_types::BubbleRenderInstance;

use super::PickedUnit;
use crate::bubble_look::{picture_edge, BubbleStills};
use crate::raised::RaisedLooks;
use crate::selection::ray_sphere_intersect;

/// How far beside a picture, in world units, a click still means it, so small units stay clickable
/// from a zoomed-out camera.
const PICK_MARGIN: f32 = 0.15;

/// The pointer's ray and the axes of the screen it was cast from, in Bevy world space.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sight {
    ray: Ray3d,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
}

impl Sight {
    /// The sight along `ray`, cast by the camera at `camera`.
    pub(super) fn new(ray: Ray3d, camera: &GlobalTransform) -> Self {
        Self {
            ray,
            right: *camera.right(),
            up: *camera.up(),
            forward: *camera.forward(),
        }
    }

    /// Where the pointer is seen in the plane through `center` parallel to the screen, relative to
    /// `center`: right and up, in world units; and the depth of that plane. It is the plane the
    /// bubble shader draws a bubble's disc in. None behind the camera.
    fn beside(&self, center: Vec3) -> Option<(Vec2, f32)> {
        let depth = (center - self.ray.origin).dot(self.forward);
        let along = depth / self.ray.direction.dot(self.forward);
        if !along.is_finite() || along <= 0.0 {
            return None;
        }
        let offset = self.ray.get_point(along) - center;
        Some((
            Vec2::new(offset.dot(self.right), offset.dot(self.up)),
            depth,
        ))
    }
}

/// How well a bubble answers the pointer; the least answer wins.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
enum Hit {
    /// Its picture is there: the depth of its middle.
    Picture(f32),
    /// Its outline is there: how far away its picture is.
    Outline(f32),
    /// Its pillar is there: the distance along the ray.
    Pillar(f32),
}

// PERFORMANCE RATIONALE:
// Why: A click must find its unit in a battle of up to 400.
// What: One plane intersection per bubble, the pillar's capsule only while no bubble is hit, and
//       the world lookup of `can_pick` only for a bubble that beats the best so far.
// Trade-off: O(N) per click rather than a spatial index, because this runs on a click, not on a
// frame, and N stays in the hundreds.
/// Returns the unit a click along `sight` means among `candidates`, each a bubble and its middle in
/// Bevy world space; `can_pick` refuses those the player may not pick. `stills` is the data of the
/// still looks while one is worn, none in the video look.
pub(super) fn pick_bubble<'a>(
    sight: &Sight,
    stills: Option<&BubbleStills>,
    looks: Option<&RaisedLooks>,
    candidates: impl IntoIterator<Item = (Vec3, &'a BubbleRenderInstance)>,
    mut can_pick: impl FnMut(&BubbleRenderInstance) -> bool,
) -> Option<PickedUnit> {
    let mut best: Option<(Hit, PickedUnit)> = None;
    for (center, bubble) in candidates {
        let base = Vec3::new(center.x, bubble.ground_z, center.z);
        let hit = bubble_hit(sight, stills, center, bubble).or_else(|| {
            if matches!(best, Some((Hit::Picture(_) | Hit::Outline(_), _))) {
                return None;
            }
            let pillar = looks?.get(bubble.unit_type)?.pillar;
            let top_y = (center.y - bubble.radius).max(bubble.ground_z);
            ray_vertical_capsule_intersect(
                sight.ray.origin,
                *sight.ray.direction,
                base,
                top_y,
                pillar.foot_radius,
            )
            .map(Hit::Pillar)
        });
        let Some(hit) = hit else {
            continue;
        };
        if best.is_none_or(|(closest, _)| hit < closest) && can_pick(bubble) {
            let unit = PickedUnit {
                id: bubble.entity_id,
                owner: bubble.owner,
                ground: base,
                untargetable: bubble.status.untargetable,
            };
            best = Some((hit, unit));
        }
    }
    best.map(|(_, unit)| unit)
}

/// How the bubble with its middle at `center` answers `sight`, its pillar aside.
fn bubble_hit(
    sight: &Sight,
    stills: Option<&BubbleStills>,
    center: Vec3,
    bubble: &BubbleRenderInstance,
) -> Option<Hit> {
    let (beside, depth) = sight.beside(center)?;
    let radius = bubble.radius.max(f32::EPSILON);
    let away = picture_edge(stills, bubble, beside / radius) * radius;
    if away <= PICK_MARGIN {
        return Some(Hit::Picture(depth));
    }
    (beside.length() <= radius + PICK_MARGIN).then_some(Hit::Outline(away))
}

/// Analytic intersection of a 3D ray with a vertical capsule spanning `base.y..=top_y`
/// centred at `(base.x, base.z)` with `radius`.
fn ray_vertical_capsule_intersect(
    origin: Vec3,
    dir: Vec3,
    base: Vec3,
    top_y: f32,
    radius: f32,
) -> Option<f32> {
    let top_y = top_y.max(base.y);
    let mut best: Option<f32> = None;
    for cap_center in [base, Vec3::new(base.x, top_y, base.z)] {
        if let Some(t) = ray_sphere_intersect(origin, dir, cap_center, radius) {
            best = Some(best.map_or(t, |cur| cur.min(t)));
        }
    }
    let ox = origin.x - base.x;
    let oz = origin.z - base.z;
    let a = dir.x * dir.x + dir.z * dir.z;
    if a > 1e-12 {
        let b = 2.0 * (ox * dir.x + oz * dir.z);
        let c = ox * ox + oz * oz - radius * radius;
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let sqrt_d = disc.sqrt();
            for t in [(-b - sqrt_d) / (2.0 * a), (-b + sqrt_d) / (2.0 * a)] {
                if t > 0.0 {
                    let y = origin.y + t * dir.y;
                    if y >= base.y && y <= top_y {
                        best = Some(best.map_or(t, |cur| cur.min(t)));
                    }
                }
            }
        }
    }
    best
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "broken pick rules must fail loudly")]
mod tests {
    use super::super::raised_pick_tests::{bubble, test_looks, RAISED_TYPE, SMALL_TYPE};
    use super::*;
    use sim_types::{EntityId, FootprintShape, ShapeKind};

    const HALL: EntityId = EntityId(1);
    const FIRST: EntityId = EntityId(2);
    const SECOND: EntityId = EntityId(3);

    /// The sight along a level `ray` toward +z.
    fn level(ray: Ray3d) -> Sight {
        Sight::new(
            ray,
            &Transform::default().looking_to(Vec3::Z, Vec3::Y).into(),
        )
    }

    fn stills() -> BubbleStills {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        BubbleStills::load(&assets).expect("the shipped stills load")
    }

    /// A building of `radius` at the origin of the map.
    fn hall(radius: f32) -> (Vec3, BubbleRenderInstance) {
        let (center, mut record) = bubble(HALL.0, SMALL_TYPE, 0.0, 0.0, 0.0, 0.0, radius);
        record.shape = ShapeKind::BuildingDome {
            footprint_w: 5,
            footprint_h: 5,
            shape: FootprintShape::Box {
                half_width_q: 10,
                half_height_q: 10,
                chamfer_q: 2,
            },
        };
        (center, record)
    }

    /// What a click takes `aside` (right and up on the screen, world units) of `middle`, seen by the
    /// match's camera from the south and above, in every order of `bubbles`.
    fn click(
        stills: Option<&BubbleStills>,
        bubbles: &[&(Vec3, BubbleRenderInstance)],
        middle: Vec3,
        aside: Vec2,
    ) -> Option<EntityId> {
        let camera = Transform::from_xyz(0.0, 28.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y);
        let at = middle + camera.right() * aside.x + camera.up() * aside.y;
        let direction = Dir3::new(at - camera.translation).expect("the camera is elsewhere");
        let sight = Sight::new(Ray3d::new(camera.translation, direction), &camera.into());
        let pick = |order: Vec<&(Vec3, BubbleRenderInstance)>| {
            let candidates = order.into_iter().map(|(center, record)| (*center, record));
            pick_bubble(&sight, stills, None, candidates, |_| true).map(|unit| unit.id)
        };
        let forth = pick(bubbles.to_vec());
        assert_eq!(forth, pick(bubbles.iter().rev().copied().collect()));
        forth
    }

    #[test]
    fn a_hall_is_clicked_beside_the_ball_of_a_flyer_above_it_and_the_flyer_on_its_ball() {
        let stills = stills();
        let ball = stills.cues.flyer_ball;
        let hall = hall(2.75);
        let flyer = bubble(FIRST.0, SMALL_TYPE, 0.0, 0.0, 3.75, 0.0, 1.0);
        let both = [&hall, &flyer];
        let on = |stills, aside| click(stills, &both, flyer.0, aside);
        assert_eq!(on(Some(&stills), Vec2::ZERO), Some(FIRST));
        assert_eq!(on(Some(&stills), Vec2::X * (ball - 0.02)), Some(FIRST));
        // Its clear shell shows the hall; in a video the ball fills it.
        let shell = Vec2::X * (ball + PICK_MARGIN + 0.02);
        assert_eq!(on(Some(&stills), shell), Some(HALL));
        assert_eq!(on(None, shell), Some(FIRST));
        // The free part of the hall, and the flyer's shell with nothing below it.
        assert_eq!(
            click(Some(&stills), &both, hall.0, Vec2::new(2.0, 0.0)),
            Some(HALL)
        );
        assert_eq!(click(Some(&stills), &[&flyer], flyer.0, shell), Some(FIRST));
    }

    #[test]
    fn a_small_unit_in_front_of_a_building_or_past_its_tile_is_clicked() {
        let stills = stills();
        let hall = hall(2.75);
        let worker = |x, y| bubble(FIRST.0, SMALL_TYPE, x, y, 0.0, 0.0, 0.375);
        let before = worker(0.0, 2.9);
        assert_eq!(
            click(Some(&stills), &[&hall, &before], before.0, Vec2::ZERO),
            Some(FIRST)
        );
        // Beside the cut corner the hall's round outline holds the pointer, its tile does not.
        let corner = Vec2::new(0.68, 0.7) * 2.75;
        let camera = Transform::from_xyz(0.0, 28.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y);
        let behind = (
            hall.0 + camera.right() * corner.x + camera.up() * corner.y + camera.forward() * 1.0,
            worker(0.0, 0.0).1,
        );
        assert_eq!(
            click(Some(&stills), &[&hall, &behind], hall.0, corner),
            Some(FIRST)
        );
        assert_eq!(click(Some(&stills), &[&hall], hall.0, corner), Some(HALL));
    }

    #[test]
    fn of_two_overlapping_equal_units_the_picture_on_top_is_clicked() {
        let stills = stills();
        let rear = bubble(FIRST.0, SMALL_TYPE, 0.0, 0.0, 0.0, 0.0, 0.5);
        let front = bubble(SECOND.0, SMALL_TYPE, 0.0, 0.7, 0.0, 0.0, 0.5);
        for stills in [None, Some(&stills)] {
            let on = |aside| click(stills, &[&rear, &front], rear.0, aside);
            // The front one's middle lies 0.59 below the rear one's on the screen.
            assert_eq!(on(Vec2::new(0.0, -0.25)), Some(SECOND));
            assert_eq!(on(Vec2::ZERO.with_y(0.1)), Some(FIRST));
        }
    }

    #[test]
    fn u9_picking_bubble_pillar_and_small_unit_inside_pillar() {
        let looks = test_looks();
        // Raised unit: ground_z = 0, hover = 3.0, radius = 1.0 -> altitude = 2.0, centre y = 3.0.
        let raised = bubble(10, RAISED_TYPE, 10.0, 10.0, 2.0, 0.0, 1.0);
        // Small unit standing inside the pillar footprint: ground_z = 0, radius = 0.35 -> centre y = 0.35.
        let small = bubble(11, SMALL_TYPE, 10.0, 10.2, 0.0, 0.0, 0.35);

        // 1. Horizontal ray through the raised bubble centre (y = 3.0) picks the raised unit.
        let bubble_ray = Ray3d::new(Vec3::new(10.0, 3.0, 0.0), Dir3::Z);
        let hit = pick_bubble(
            &level(bubble_ray),
            None,
            Some(&looks),
            [(raised.0, &raised.1), (small.0, &small.1)],
            |_| true,
        )
        .expect("bubble ray hits");
        assert_eq!(hit.id, EntityId(10));

        // 2. Ray through only the pillar (y = 1.2, below bubble bottom 2.0 and above small unit) picks raised unit.
        let pillar_ray = Ray3d::new(Vec3::new(10.0, 1.2, 0.0), Dir3::Z);
        let hit = pick_bubble(
            &level(pillar_ray),
            None,
            Some(&looks),
            [(raised.0, &raised.1), (small.0, &small.1)],
            |_| true,
        )
        .expect("pillar ray hits");
        assert_eq!(hit.id, EntityId(10));

        // 3. Ray through the small unit standing inside the pillar picks the small unit, regardless of order.
        let small_ray = Ray3d::new(Vec3::new(10.0, 0.35, 0.0), Dir3::Z);
        for order in [
            [(raised.0, &raised.1), (small.0, &small.1)],
            [(small.0, &small.1), (raised.0, &raised.1)],
        ] {
            let hit = pick_bubble(&level(small_ray), None, Some(&looks), order, |_| true)
                .expect("small unit ray hits");
            assert_eq!(hit.id, EntityId(11));
        }

        // 4. Ray outside foot_radius (x = 10.9 > 0.85) misses the pillar.
        let miss_ray = Ray3d::new(Vec3::new(10.95, 1.2, 0.0), Dir3::Z);
        assert!(pick_bubble(
            &level(miss_ray),
            None,
            Some(&looks),
            [(raised.0, &raised.1)],
            |_| true,
        )
        .is_none());
    }
}
