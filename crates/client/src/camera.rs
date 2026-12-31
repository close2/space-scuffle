//! `StarCraft` II style RTS perspective camera controller.
//!
//! # Architectural Responsibilities
//! This module owns RTS camera locomotion, 58° perspective pitch projection, smooth WASD/arrow
//! keyboard panning, middle-mouse grab-scroll, scroll-wheel exponential zoom, and hotkey
//! camera bookmarks (Ctrl+F1..F4 save, on a Mac Shift too; F1..F4 recall). Its keys live in
//! [`crate::input_bindings`].
//!
//! # Invariants
//! - Pitch angle is fixed at 58.0 degrees (`~1.012` radians) matching classical RTS overview framing.
//! - Zoom distance is clamped to `[3.0, 48.0]` world units. In a match the far limit is the opening
//!   distance, [`MATCH_OPENING_DISTANCE`] ([`RtsCamera::max_distance`]): a player may look closer,
//!   never see more than the match opened with.
//! - Camera look target sits squarely on the ground plane (y = 0 or terrain surface).
//! - A player's camera opens a match on the start's hall and resource field
//!   ([`crate::opening_view`]), and frames it so that the view shows at most [`VOID_MARGIN`]
//!   or [`FAR_VOID_MARGIN`] beyond the map's edge ([`GroundReach::bound`]). It may be moved further,
//!   to the edge itself, because a unit behind a building there is only seen and picked from nearer
//!   above.

use crate::battle_presentation::BattleProfile;
use crate::input_bindings::{
    any_pressed, KeyboardSystem, CAMERA_BOOKMARK_KEYS, CONTROL_MODIFIERS, PAN_BACK_KEYS,
    PAN_FORWARD_KEYS, PAN_LEFT_KEYS, PAN_RIGHT_KEYS,
};
use crate::opening_view::OpeningSights;
use crate::world_pointer::{PointerStep, WorldPointer};
use bevy::input::mouse::{MouseMotion, MouseScrollUnit};
use bevy::prelude::*;
use sim_map::GameMap;
use sim_types::{SimScalar, SimVec2};
use std::collections::HashMap;

/// Minimum zoom distance in world units for close inspection.
pub const MIN_CAMERA_DISTANCE: f32 = 3.0;

/// Maximum zoom distance in world units for full battlefield overview.
pub const MAX_CAMERA_DISTANCE: f32 = 48.0;

/// Default `StarCraft` II perspective pitch in radians (58.0 degrees).
pub const DEFAULT_CAMERA_PITCH_RAD: f32 = 58.0 * (std::f32::consts::PI / 180.0);

/// Time constant of the look-at height following the terrain, in seconds.
pub const LOOK_AT_SMOOTHING_SECS: f32 = 0.12;

/// Logical scroll pixels corresponding to one wheel line at the default sensitivity.
pub const SCROLL_PIXELS_PER_LINE: f32 = 40.0;

/// How near the window's edge the pointer pans a player's camera, in logical pixels.
pub const EDGE_PAN_PIXELS: f32 = 3.0;

/// Direction in which a pointer at `cursor` pushes the view of a window of `size`, both in logical
/// pixels: toward the edge it touches, or zero away from every edge.
#[must_use]
pub fn edge_pan(cursor: Vec2, size: Vec2) -> Vec2 {
    let push = |at: f32, end: f32| {
        f32::from(u8::from(at >= end - EDGE_PAN_PIXELS)) - f32::from(u8::from(at < EDGE_PAN_PIXELS))
    };
    Vec2::new(push(cursor.x, size.x), push(cursor.y, size.y))
}

/// Widest strip beyond the map's near and side edges the start of a match shows, in world units.
pub const VOID_MARGIN: f32 = 2.0;

/// Widest strip beyond the map's far edge the start of a match shows, in world units. More than
/// [`VOID_MARGIN`], because the farther up the screen a unit stands, the flatter it is seen and
/// the more the buildings in front of it hide it.
pub const FAR_VOID_MARGIN: f32 = 4.0;

/// How far the ground in view reaches from the camera's target, in world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundReach {
    /// Toward the top of the screen (negative world z).
    pub far: f32,
    /// Toward the bottom of the screen (positive world z).
    pub near: f32,
    /// To either side, along the bottom row, the narrowest of the view.
    pub side: f32,
}

impl GroundReach {
    /// The reach of `camera` through a lens with the clip matrix `clip_from_view`. `None` for a
    /// lens that is not a perspective one yet (Bevy computes it after the first frame) or whose
    /// view reaches the horizon.
    #[must_use]
    pub fn of(camera: &RtsCamera, clip_from_view: Mat4) -> Option<Self> {
        if clip_from_view.w_axis.w != 0.0 {
            return None;
        }
        let half_width = clip_from_view.x_axis.x.recip();
        let half_height = clip_from_view.y_axis.y.recip();
        let top = camera.pitch - half_height.atan();
        if !top.is_finite() || top <= 0.0 {
            return None;
        }
        let (sin, cos) = camera.pitch.sin_cos();
        let (height, back) = (camera.distance * sin, camera.distance * cos);
        let bottom_row = height / (camera.pitch + half_height.atan()).tan();
        Some(Self {
            far: height / top.tan() - back,
            near: back - bottom_row,
            side: (bottom_row * cos + height * sin) * half_width,
        })
    }

    /// `target` moved the least that keeps the view within the void margins of a map of `size`
    /// cells. Along an axis the view is wider than, the map is centred.
    #[must_use]
    pub fn bound(self, target: Vec2, size: Vec2) -> Vec2 {
        let axis = |value: f32, (before, margin): (f32, f32), after: f32, size: f32| {
            let low = before - margin;
            let high = size - after + VOID_MARGIN;
            if low > high {
                f32::midpoint(low, high)
            } else {
                value.clamp(low, high)
            }
        };
        Vec2::new(
            axis(target.x, (self.side, VOID_MARGIN), self.side, size.x),
            axis(target.y, (self.far, FAR_VOID_MARGIN), self.near, size.y),
        )
    }
}

/// `target` moved onto a map of `size` cells, half a cell from its edges at least.
fn within_map(target: Vec2, size: Vec2) -> Vec2 {
    target.clamp(Vec2::splat(0.5), size - 0.5)
}

/// The width and height of `map` in cells.
#[expect(
    clippy::cast_precision_loss,
    reason = "a map is a few hundred cells wide"
)]
fn map_size(map: &GameMap) -> Vec2 {
    Vec2::new(map.width() as f32, map.height() as f32)
}

/// The [`RtsCamera::look_at_y`] that a camera pointed at `target` on `map` settles at.
fn look_height(map: &GameMap, target: Vec2) -> f32 {
    let focus = SimVec2::new(SimScalar::from_num(target.x), SimScalar::from_num(target.y));
    map.terrain_altitude_scalar(focus).to_f32() + 1.2
}

/// Converts a wheel event's declared units into the camera's line sensitivity.
#[must_use]
pub fn wheel_lines(delta: f32, unit: MouseScrollUnit) -> f32 {
    match unit {
        MouseScrollUnit::Line => delta,
        MouseScrollUnit::Pixel => delta / SCROLL_PIXELS_PER_LINE,
    }
}

/// Camera translation keeping a grab anchored to a shared horizontal focus plane.
///
/// Rays and plane elevation use world units. Parallel, behind-camera or nonfinite
/// intersections are rejected; this does not approximate uneven terrain surfaces.
#[must_use]
pub fn focus_plane_drag(previous: Ray3d, current: Ray3d, elevation: f32) -> Option<Vec2> {
    let intersect = |ray: Ray3d| {
        if !ray.origin.is_finite()
            || !elevation.is_finite()
            || ray.direction.y.abs() <= f32::EPSILON
        {
            return None;
        }
        let distance = (elevation - ray.origin.y) / ray.direction.y;
        if !distance.is_finite() || distance < 0.0 {
            return None;
        }
        let point = ray.get_point(distance);
        point.is_finite().then_some(point)
    };
    let translation = intersect(previous)? - intersect(current)?;
    Some(Vec2::new(translation.x, translation.z))
}

/// The distance a match opens with on every map, in world units. It is also the farthest a
/// player's camera goes during the match.
pub const MATCH_OPENING_DISTANCE: f32 = 22.0;

/// The view the start of a match gave a camera.
#[derive(Debug, Clone)]
pub struct Framing {
    /// The camera's [`RtsCamera::target`] as last framed, by which a move is noticed.
    pub target: Vec2,
    /// The camera's [`RtsCamera::distance`] as framed, by which a zoom is noticed.
    pub distance: f32,
    /// What the view is to show; `None` keeps the target it was given.
    pub sights: Option<OpeningSights>,
}

impl Framing {
    /// Points `camera`, which shows a map of `size` cells through `lens`, at what the framing is
    /// to show, within the void margins. `None` when the camera was moved since the last time.
    fn keep(mut self, camera: &mut RtsCamera, lens: &Camera, size: Vec2) -> Option<Self> {
        if (self.target, self.distance) != (camera.target, camera.distance) {
            return None;
        }
        if let Some(reach) = GroundReach::of(camera, lens.clip_from_view()) {
            let bound = |target| reach.bound(target, size);
            camera.target = match &self.sights {
                Some(sights) => sights.target(camera, lens, bound),
                None => bound(camera.target),
            };
            self.target = camera.target;
        }
        Some(self)
    }
}

/// Component configuring an RTS perspective camera.
#[derive(Component, Debug, Clone)]
pub struct RtsCamera {
    /// Ground focus point on the horizontal plane (x = world x, y = world z).
    pub target: Vec2,
    /// Distance from focus point along the view direction.
    pub distance: f32,
    /// Pitch angle in radians relative to horizontal.
    pub pitch: f32,
    /// Keyboard panning speed in world units per second.
    pub pan_speed: f32,
    /// Look target elevation above ground plane (defaults to 1.2 for hero framing).
    pub look_at_y: f32,
    /// Saved camera bookmarks mapping hotkey to (target, distance).
    pub bookmarks: HashMap<KeyCode, (Vec2, f32)>,
    /// How the start of a match framed this camera, until anything moves it. The view is fitted to
    /// the window that long, while the panels around it settle.
    pub framed: Option<Framing>,
    /// The farthest [`Self::distance`] that zooming or a bookmark reaches, in world units:
    /// [`MATCH_OPENING_DISTANCE`] in a match, [`MAX_CAMERA_DISTANCE`] in the Visual Lab and the
    /// map editor ([`crate::runtime_battle::sync_scene_camera`]).
    pub max_distance: f32,
}

impl Default for RtsCamera {
    fn default() -> Self {
        Self {
            target: Vec2::new(16.0, 32.0),
            distance: MATCH_OPENING_DISTANCE,
            pitch: DEFAULT_CAMERA_PITCH_RAD,
            pan_speed: 25.0,
            look_at_y: 1.2,
            bookmarks: HashMap::new(),
            framed: None,
            max_distance: MAX_CAMERA_DISTANCE,
        }
    }
}

impl RtsCamera {
    /// Creates an RTS camera preset framed closely on central hero entities (distance 9.5, looking at (0.0, 1.2, 0.0)).
    #[must_use]
    pub fn hero_framing() -> Self {
        Self {
            target: Vec2::new(0.0, 0.0),
            distance: 9.5,
            pitch: DEFAULT_CAMERA_PITCH_RAD,
            pan_speed: 25.0,
            look_at_y: 1.2,
            bookmarks: HashMap::new(),
            framed: None,
            max_distance: MAX_CAMERA_DISTANCE,
        }
    }

    /// Points the camera where it shows `sights`, those of a base about `hall` (world units),
    /// through `lens` at the present distance, as far as the edges of `map` allow. This ends the
    /// framing of the start. Returns whether all of them are then in view; if some would not be,
    /// the camera moves only if `partly` says so. A lens that is not ready yet shows nothing.
    pub(crate) fn show(
        &mut self,
        sights: &OpeningSights,
        lens: &Camera,
        (map, hall): (&GameMap, Vec2),
        partly: bool,
    ) -> bool {
        let Some(reach) = GroundReach::of(self, lens.clip_from_view()) else {
            return false;
        };
        let size = map_size(map);
        let bound = |target| within_map(reach.bound(target, size), size);
        // The view as it will stand once its height has settled, which hangs on the target.
        let mut settled = Self {
            target: hall,
            distance: self.distance,
            pitch: self.pitch,
            look_at_y: look_height(map, hall),
            ..Self::default()
        };
        for _ in 0..2 {
            settled.target = sights.target(&settled, lens, bound);
            settled.look_at_y = look_height(map, settled.target);
        }
        let whole = sights.are_in_view(&settled, lens);
        if whole || partly {
            self.target = settled.target;
            self.framed = None;
        }
        whole
    }

    /// Applies directional pan velocity clamped by delta time.
    pub fn pan(&mut self, direction: Vec2, dt: f32) {
        if direction.length_squared() > 0.0 {
            self.target += direction.normalize() * self.pan_speed * dt;
        }
    }

    /// Applies a wheel turn of `scroll_delta` lines (positive moves closer), with smooth clamping
    /// to `[MIN_CAMERA_DISTANCE, max_distance]` ([`Self::max_distance`]).
    pub fn zoom(&mut self, scroll_delta: f32) {
        let zoom_step = -scroll_delta * (self.distance * 0.12);
        self.distance = (self.distance + zoom_step).clamp(MIN_CAMERA_DISTANCE, self.max_distance);
    }

    /// Eases the look-at height toward `target_y`, in world units, over `dt` seconds.
    ///
    /// Exponential decay gives the same path at any frame rate and never overshoots, so a pan over
    /// a cliff rises smoothly instead of snapping the view.
    pub fn ease_look_at_y(&mut self, target_y: f32, dt: f32) {
        let remaining = (-dt / LOOK_AT_SMOOTHING_SECS).exp();
        self.look_at_y = target_y + (self.look_at_y - target_y) * remaining;
    }

    /// Stores current camera bookmark for the specified key code.
    pub fn save_bookmark(&mut self, key: KeyCode) {
        self.bookmarks.insert(key, (self.target, self.distance));
    }

    /// Recalls a previously stored camera bookmark, returning true if found.
    pub fn recall_bookmark(&mut self, key: &KeyCode) -> bool {
        if let Some(&(target, distance)) = self.bookmarks.get(key) {
            self.target = target;
            self.distance = distance.min(self.max_distance);
            true
        } else {
            false
        }
    }

    // PERFORMANCE RATIONALE:
    // Why: Computing the camera transform involves simple trigonometric rotation and offset math.
    // What: Pure analytical quaternion computation without matrix inversion or allocation.
    // Trade-off: Cheap O(1) transform update executed once per render frame.
    /// Computes the 3D world transform for this camera's current state.
    #[must_use]
    pub fn compute_transform(&self) -> Transform {
        let rotation = Quat::from_rotation_x(-self.pitch);
        let offset = rotation * Vec3::new(0.0, 0.0, self.distance);
        let ground_center = Vec3::new(self.target.x, self.look_at_y, self.target.y);
        let eye_pos = ground_center + offset;
        let look_at_pos = Vec3::new(self.target.x, self.look_at_y, self.target.y);
        Transform::from_translation(eye_pos).looking_at(look_at_pos, Vec3::Y)
    }
}

/// System controlling RTS camera movement via keyboard, mouse grab, scroll wheel, and bookmarks.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn camera_control_system(
    time: Res<'_, Time>,
    keyboard: Res<'_, ButtonInput<KeyCode>>,
    mut drag: crate::camera_drag::CameraDragInput<'_, '_>,
    mut mouse_motion_events: EventReader<'_, '_, MouseMotion>,
    pointer: Res<'_, WorldPointer>,
    mut query: Query<'_, '_, (Entity, &mut RtsCamera, &mut Transform, &Camera)>,
    ownership: Res<'_, crate::input_policy::InputOwnership>,
    windows: Query<'_, '_, (Entity, &Window), With<bevy::window::PrimaryWindow>>,
    lab: Option<Res<'_, crate::LabState>>,
    terrain: Option<Res<'_, crate::terrain::TerrainState>>,
    profile: Option<Res<'_, BattleProfile>>,
    system: Option<Res<'_, KeyboardSystem>>,
) {
    let Ok((camera_entity, mut cam, mut transform, lens)) = query.get_single_mut() else {
        drag.cancel_missing();
        mouse_motion_events.clear();
        return;
    };
    let dt = time.delta_secs();

    // 1. Keyboard Panning (WASD / Arrow Keys)
    let mut pan_dir = Vec2::ZERO;
    if any_pressed(&keyboard, &PAN_FORWARD_KEYS) {
        pan_dir.y -= 1.0;
    }
    if any_pressed(&keyboard, &PAN_BACK_KEYS) {
        pan_dir.y += 1.0;
    }
    if any_pressed(&keyboard, &PAN_LEFT_KEYS) {
        pan_dir.x -= 1.0;
    }
    if any_pressed(&keyboard, &PAN_RIGHT_KEYS) {
        pan_dir.x += 1.0;
    }

    let player = profile.is_some_and(|profile| *profile == BattleProfile::Player);
    // The pointer at the window's edge pans too, also over a panel that touches the edge, while a
    // match is on screen and the window has the player's attention.
    if player && ownership.keyboard {
        if let Ok((_, window)) = windows.get_single() {
            if let Some(cursor) = window.cursor_position().filter(|_| window.focused) {
                pan_dir =
                    (pan_dir + edge_pan(cursor, window.size())).clamp(Vec2::NEG_ONE, Vec2::ONE);
            }
        }
    }

    let ctrl = any_pressed(&keyboard, &CONTROL_MODIFIERS);
    if ownership.keyboard && !ctrl {
        cam.pan(pan_dir, dt);
    }

    // 2. Ordered native gesture ownership; held button state cannot restart it.
    mouse_motion_events.clear();
    drag.update(
        camera_entity,
        &mut cam,
        lens,
        windows.get_single().ok(),
        (&ownership, &pointer),
    );

    // 3. Scroll Wheel Zoom
    for step in pointer.steps() {
        if let PointerStep::Scrolled(lines) = step.change {
            cam.zoom(lines);
        }
    }

    // 4. Camera Bookmarks (F1..F4 recall, or save with the system's modifiers)
    let system = system.map_or(KeyboardSystem::BUILT_FOR, |system| *system);
    for key in CAMERA_BOOKMARK_KEYS {
        if ownership.keyboard && keyboard.just_pressed(key) {
            if system.stores_camera_place(&keyboard) {
                cam.save_bookmark(key);
            } else {
                cam.recall_bookmark(&key);
            }
        }
    }

    if lab.is_some_and(|state| state.current_tab == crate::LabTab::LiveBattle) {
        if let Some(terrain) = terrain {
            let size = map_size(&terrain.map);
            let framed = cam.framed.take();
            cam.framed = framed
                .filter(|_| player)
                .and_then(|f| f.keep(&mut cam, lens, size));
            cam.target = within_map(cam.target, size);
            let target_y = look_height(&terrain.map, cam.target);
            cam.ease_look_at_y(target_y, dt);
        }
    }

    // Update Transform
    *transform = cam.compute_transform();
}

/// Canonical alias for the camera control system.
pub use camera_control_system as update_camera_system;

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;

    #[test]
    #[expect(
        clippy::cast_precision_loss,
        reason = "presentation values are bounded by frame, atlas and window sizes"
    )]
    fn look_at_easing_is_frame_rate_independent() {
        let eased = |frames: u32| {
            let mut camera = RtsCamera {
                look_at_y: 0.0,
                ..default()
            };
            for _ in 0..frames {
                camera.ease_look_at_y(3.0, 0.5 / frames as f32);
            }
            camera.look_at_y
        };
        assert!((eased(15) - eased(120)).abs() < 1e-3);
    }

    fn lens() -> Mat4 {
        Mat4::perspective_infinite_reverse_rh(std::f32::consts::FRAC_PI_4, 2.5, 0.1)
    }

    /// The ground point under a corner of the view, `corner` in normalized device coordinates.
    fn seen(camera: &RtsCamera, corner: Vec2) -> Option<Vec2> {
        let view = camera.compute_transform().compute_matrix();
        let near = view.project_point3(lens().inverse().project_point3(corner.extend(1.0)));
        let direction = Dir3::new(near - view.w_axis.truncate()).ok()?;
        let ray = Ray3d::new(view.w_axis.truncate(), direction);
        let along = (camera.look_at_y - ray.origin.y) / ray.direction.y;
        (along > 0.0)
            .then(|| ray.get_point(along))
            .map(|p| Vec2::new(p.x, p.z))
    }

    #[test]
    fn a_bounded_view_reaches_every_corner_and_shows_only_the_margin_beyond() {
        let size = Vec2::splat(64.0);
        for wanted in [Vec2::ZERO, size, Vec2::new(0.0, 64.0), Vec2::new(64.0, 0.0)] {
            let mut camera = RtsCamera::default();
            let reach = GroundReach::of(&camera, lens()).expect("invariant: a perspective lens");
            camera.target = reach.bound(wanted, size);
            let top = seen(&camera, Vec2::new(0.0, 1.0)).expect("invariant: below the horizon");
            let bottom = seen(&camera, Vec2::new(0.0, -1.0)).expect("invariant: ground");
            let left = seen(&camera, Vec2::new(-1.0, -1.0)).expect("invariant: ground");
            let right = seen(&camera, Vec2::new(1.0, -1.0)).expect("invariant: ground");
            if wanted.y == 0.0 {
                assert!((top.y + FAR_VOID_MARGIN).abs() < 0.01, "{top}");
            } else {
                assert!((bottom.y - size.y - VOID_MARGIN).abs() < 0.01, "{bottom}");
            }
            if wanted.x == 0.0 {
                assert!((left.x + VOID_MARGIN).abs() < 0.01, "{left}");
            } else {
                assert!((right.x - size.x - VOID_MARGIN).abs() < 0.01, "{right}");
            }
        }
    }

    #[test]
    fn only_the_window_s_edges_push_the_view() {
        let size = Vec2::new(1280.0, 720.0);
        let push = |x, y| edge_pan(Vec2::new(x, y), size);
        assert_eq!(push(640.0, 360.0), Vec2::ZERO);
        assert_eq!(push(3.0, 716.0), Vec2::ZERO);
        assert_eq!(push(0.0, 360.0), Vec2::NEG_X);
        assert_eq!(push(1279.0, 719.0), Vec2::ONE);
        assert_eq!(push(640.0, 0.0), Vec2::NEG_Y);
    }

    #[test]
    fn a_view_wider_than_the_map_centres_it_and_an_unset_lens_bounds_nothing() {
        let camera = RtsCamera {
            distance: MAX_CAMERA_DISTANCE,
            ..default()
        };
        let reach = GroundReach::of(&camera, lens()).expect("invariant: a perspective lens");
        assert_eq!(reach.bound(Vec2::ZERO, Vec2::splat(64.0)).x, 32.0);
        assert_eq!(GroundReach::of(&camera, Mat4::IDENTITY), None);
    }

    #[test]
    fn look_at_easing_with_zero_time_holds_the_height() {
        let mut camera = RtsCamera {
            look_at_y: 1.5,
            ..default()
        };
        camera.ease_look_at_y(9.0, 0.0);
        assert_eq!(camera.look_at_y, 1.5);
    }
}
