//! Disc contact with terrain: a walking ground body's disc never goes deeper into a wall (plan
//! `2026-11-11-contact-and-missiles` D-1 to D-3, bug B-113).
//!
//! # Responsibility
//! Owns [`settle_on_terrain`], the one rule that decides where a ground body's walking move, by
//! locomotion or by a push, may end. `StarCraft` II collides a unit's disc with terrain and
//! structures (its `InnerRadius`); our centre-only terrain test let a push press a disc up to its
//! whole radius into a wall, where its route's arc points round the corner it was pressed against
//! lay behind it (B-113). Here a move may not reduce the body's clearance (its distance to the
//! nearest wall, capped at its terrain radius). A move that would is projected out along the
//! contact normal, so the body slides along the wall or round its corner instead of stopping.
//! It also owns [`straight_wall_face`], the terrain half of rule `D-H9`'s scope (plan
//! `2026-11-28-unified-crowd-horizon` §29.5, B-300): the straight face a walking body walks along
//! with room on its open side, which the `Horizon` contact pass reads so that a co-walker's share
//! the face cannot take goes to the partner instead.
//!
//! # How it fits
//! Walking positions are written in two places, and both call [`settle_on_terrain`] on a
//! position their centre rules already admitted: locomotion before `MotionProposal::commit`
//! (every steering mode), and the collision phase's `apply_correction` (friendly and hostile
//! pushes). The wall geometry is `sim_map`'s `Pathfinder::wall_contact` (D-5) under the body's
//! physical request: true terrain, every structure, no vision.
//!
//! # Invariants
//! - Non-deepening: an admitted end's clearance is at least the start's minus
//!   [`WALL_CONTACT_TOLERANCE`]. A body clear of walls never overlaps one; a body that already
//!   overlaps (a spawn, a placement) may leave or slide, never sink, and is never thrown out.
//! - A projection never moves a body further than the move it replaces, and its end passes the
//!   centre rules from the move's start and from the tick's start.
//! - Exact arithmetic: distances come from exact squared distances by integer square root;
//!   every vector operation is checked, and an overflow is an error the caller reports.
//! - Air bodies are untouched: terrain does not reach them.

use super::math::{
    checked_dot, checked_normalize, checked_vec_add, checked_vec_scale, checked_vec_sub,
    squared_distance, MovementMathError,
};
use super::tuning::{
    SOLVER_STEP_RADIUS_CAP, WALL_CONTACT_PASSES, WALL_CONTACT_TOLERANCE, WALL_PROBE_SLACK,
};
use super::{MotionPolicy, MovementLayer};
use sim_map::{PathRequestWithVision, Pathfinder, SimMap, WallContact, CORNER_SAFETY_MARGIN};
use sim_types::{SimScalar, SimVec2};

/// The physical request of a body of `radius` at `point`: true terrain and every structure, no
/// vision, as the segment predicate of movement uses.
pub(crate) fn contact_request(point: SimVec2, radius: SimScalar) -> PathRequestWithVision<'static> {
    PathRequestWithVision {
        start: point,
        goal: point,
        radius,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
    }
}

/// The clearance of a disc of `radius` at `point`: its distance to the nearest wall in world
/// units, `radius` when no wall lies within it, with the contact found.
pub(crate) fn clearance(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    radius: SimScalar,
    point: SimVec2,
) -> (SimScalar, Option<WallContact>) {
    match pathfinder.wall_contact(map, &contact_request(point, radius), point) {
        None => (radius, None),
        Some(contact) => {
            let root = contact.distance_sq.max(0).unsigned_abs().isqrt();
            // The contact lies within `radius`, so its distance fits a raw scalar.
            let raw = i64::try_from(root).unwrap_or(i64::MAX);
            (SimScalar::from_raw(raw).min(radius), Some(contact))
        }
    }
}

/// Moves `point` out of the wall `contact` to `target` from it along the contact normal, up to
/// [`WALL_CONTACT_PASSES`] times while another wall is still nearer than `target` (a concave
/// corner). `None` when the passes do not converge.
///
/// # Errors
/// An unrepresentable vector operation.
pub(crate) fn project_out(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    radius: SimScalar,
    target: SimScalar,
    mut point: SimVec2,
    mut contact: WallContact,
) -> Result<Option<SimVec2>, MovementMathError> {
    let floor = target.saturating_sub(WALL_CONTACT_TOLERANCE);
    for _ in 0..WALL_CONTACT_PASSES {
        let away = checked_vec_sub(point, contact.point)?;
        let normal = if away == SimVec2::ZERO {
            contact.normal
        } else {
            checked_normalize(away)?
        };
        point = checked_vec_add(contact.point, checked_vec_scale(normal, target)?)?;
        match clearance(map, pathfinder, radius, point) {
            (now, _) if now >= floor => return Ok(Some(point)),
            (_, Some(next)) => contact = next,
            (_, None) => return Ok(Some(point)),
        }
    }
    Ok(None)
}

/// Where a walking move of a ground body from `from` to `to` ends (plan D-1 to D-3), given that
/// the callers' centre rules already admitted `to`; `None` when the body stays at `from`.
///
/// `tick_start` is where the body stood when the tick began: every end must pass the centre
/// rule from there too, so a tick's whole travel stays walkable. In order:
/// 1. an air body, a still body, or an end whose clearance is at least the start's (less the
///    tolerance) is admitted as it is;
/// 2. otherwise the end is projected out of the wall to the start's clearance (sliding);
/// 3. otherwise the axis slides from `from` towards `to` are tried with the same test.
///
/// # Errors
/// An unrepresentable vector operation; the caller reports it and refuses the move.
pub(crate) fn settle_on_terrain(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    policy: MotionPolicy,
    tick_start: SimVec2,
    from: SimVec2,
    to: SimVec2,
) -> Result<Option<SimVec2>, MovementMathError> {
    if policy.layer != MovementLayer::Ground || to == from {
        return Ok(Some(to));
    }
    let radius = policy.terrain_radius();
    let (allowed, _) = clearance(map, pathfinder, radius, from);
    let floor = allowed.saturating_sub(WALL_CONTACT_TOLERANCE);
    let (reached, contact) = clearance(map, pathfinder, radius, to);
    if reached >= floor {
        return Ok(Some(to));
    }
    let walkable = |end: SimVec2| {
        policy.permits_segment(map, from, end) && policy.permits_segment(map, tick_start, end)
    };
    if let Some(contact) = contact {
        if let Some(end) = project_out(map, pathfinder, radius, allowed, to, contact)? {
            if squared_distance(from, end) <= squared_distance(from, to) && walkable(end) {
                return Ok(Some(end));
            }
        }
    }
    let along_x = SimVec2::new(to.x, from.y);
    let along_y = SimVec2::new(from.x, to.y);
    let x_dominant = to.x.raw().abs_diff(from.x.raw()) >= to.y.raw().abs_diff(from.y.raw());
    let slides = if x_dominant {
        [along_x, along_y]
    } else {
        [along_y, along_x]
    };
    for end in slides {
        if end != from && walkable(end) && clearance(map, pathfinder, radius, end).0 >= floor {
            return Ok(Some(end));
        }
    }
    Ok(None)
}

/// Whether steering may expect a walking step of a body under `policy` from `from` to `to` to be
/// taken as it is (plan D-3, risk R-3): the centre rule, and for a ground body the sweep of its
/// disc. Steering's look-ahead probes ask this, so that a step the settle would cut to a sliver
/// along a wall counts as refused, and the unit steers, re-routes or slides instead of pressing
/// on into the wall.
///
/// The disc swept is the body's terrain radius or, when that does not fit along the step, its
/// clearance at `from` less [`WALL_PROBE_SLACK`]. A body touching a wall, or one that a spawn or
/// a placement left overlapping it, is then refused only a step that goes deeper, which is what
/// [`settle_on_terrain`] refuses. A body whose centre lies on the wall, and a map without a mesh,
/// keep the centre rule alone. Positions are world units.
pub(crate) fn probe_permits(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    policy: MotionPolicy,
    from: SimVec2,
    to: SimVec2,
) -> bool {
    if !policy.permits_segment(map, from, to) {
        return false;
    }
    if policy.layer != MovementLayer::Ground || from == to || pathfinder.navmesh().is_none() {
        return true;
    }
    let radius = policy.terrain_radius();
    if pathfinder.segment_is_passable(map, &contact_request(from, radius), from, to) {
        return true;
    }
    let (allowed, _) = clearance(map, pathfinder, radius, from);
    let swept = allowed.saturating_sub(WALL_PROBE_SLACK);
    swept <= SimScalar::ZERO
        || pathfinder.segment_is_passable(map, &contact_request(from, swept), from, to)
}

/// The step `velocity` (world units per tick) of a ground body at `from` with the part that
/// presses into the nearest wall removed, when [`probe_permits`] refuses the step itself and
/// accepts the slid one; `None` otherwise (plan D-3, risk R-3).
///
/// Steering heads for its next point; a body the crowd pushed off its route towards a wall, or
/// one rounding a wall's end, would head into the wall, and [`settle_on_terrain`] cuts such a
/// step to a sliver or refuses it. The step here keeps only its part along the wall: the
/// tangent of a straight wall, the tangent of the circle round a corner's vertex, as `StarCraft`
/// II's units slide round terrain (§2.1). The wall is the nearest within the body's terrain
/// radius plus the step's length, and its normal is the direction from its nearest point to the
/// body, or the edge's open-side normal for a centre on the wall.
///
/// # Errors
/// An unrepresentable vector operation.
pub(crate) fn slide_along_wall(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    policy: MotionPolicy,
    from: SimVec2,
    velocity: SimVec2,
) -> Result<Option<SimVec2>, MovementMathError> {
    if policy.layer != MovementLayer::Ground || velocity == SimVec2::ZERO {
        return Ok(None);
    }
    let reach = policy
        .terrain_radius()
        .checked_add(velocity.length())
        .ok_or(MovementMathError::Unrepresentable)?;
    let Some(contact) = pathfinder.wall_contact(map, &contact_request(from, reach), from) else {
        return Ok(None);
    };
    let away = checked_vec_sub(from, contact.point)?;
    let normal = if away == SimVec2::ZERO {
        contact.normal
    } else {
        checked_normalize(away)?
    };
    let into = checked_dot(velocity, normal)?;
    if into >= SimScalar::ZERO {
        return Ok(None);
    }
    let slid = checked_vec_sub(velocity, checked_vec_scale(normal, into)?)?;
    if slid == SimVec2::ZERO {
        return Ok(None);
    }
    let to = checked_vec_add(from, slid)?;
    Ok(probe_permits(map, pathfinder, policy, from, to).then_some(slid))
}

/// Rule `D-H9`'s wall scope (plan `2026-11-28-unified-crowd-horizon` §29.5 items 2 to 4, B-300):
/// the open-side unit normal of the straight wall face a walking ground body at `position`
/// (world units) walks along towards `next_waypoint`, or `None` when the body is out of scope.
///
/// In scope when all hold:
/// - **A face within the band.** The nearest wall within the body's terrain radius plus
///   `radius × SOLVER_STEP_RADIUS_CAP` (its disc and one contact iteration's largest step) is a
///   face: the offset from the wall point to the centre lies along the edge's open-side normal
///   `n`, `|cross(p − c, n)| ≤ WALL_CONTACT_TOLERANCE` and `(p − c)·n ≥ 0`. An edge's end (a
///   vertex) is not a face: the slide round a vertex is the corner's.
/// - **The leg runs along it.** `(next_waypoint − p)·n ≥ 0`: the leg does not close on the face.
/// - **Room on the open side.** [`probe_permits`] admits the disc's step from `p` to
///   `p + n × (2·radius + 2·CORNER_SAFETY_MARGIN)`: another body of its size, with the route
///   margin on each side, fits between it and whatever lies across, so a one-file choke, a
///   two-diameter corridor and a narrow gap are out of scope.
///
/// Which bodies are walking (item 1) is the caller's question; this is the terrain's.
///
/// # Errors
/// An unrepresentable vector operation.
// PERFORMANCE RATIONALE:
// Why: The contact pass asks this for every walking ground body each tick, and most of them walk
//      in open ground, where a mesh query for the nearest wall finds nothing.
// What: Read the clearance grid first (`Pathfinder::is_clear_within`, O(1)); only a body with a
//      wall possibly within its band runs `wall_contact`, and only one that passes the face and
//      leg tests runs the room sweep.
// Trade-off: One byte read per walking body before the exact queries; bit-identical, because a
//      clear grid read proves no blocking edge lies within the band (`wall_contact` would return
//      `None`).
pub(crate) fn straight_wall_face(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    policy: MotionPolicy,
    position: SimVec2,
    next_waypoint: SimVec2,
) -> Result<Option<SimVec2>, MovementMathError> {
    let reach = policy
        .terrain_radius()
        .saturating_add(policy.radius * SOLVER_STEP_RADIUS_CAP);
    if pathfinder.is_clear_within(map, position, reach) {
        return Ok(None);
    }
    let Some(contact) = pathfinder.wall_contact(map, &contact_request(position, reach), position)
    else {
        return Ok(None);
    };
    let normal = contact.normal;
    let away = checked_vec_sub(position, contact.point)?;
    let lateral = away
        .x
        .saturating_mul(normal.y)
        .saturating_sub(away.y.saturating_mul(normal.x));
    if lateral.abs() > WALL_CONTACT_TOLERANCE || checked_dot(away, normal)? < SimScalar::ZERO {
        return Ok(None);
    }
    if checked_dot(checked_vec_sub(next_waypoint, position)?, normal)? < SimScalar::ZERO {
        return Ok(None);
    }
    let room = policy
        .radius
        .saturating_add(policy.radius)
        .saturating_add(CORNER_SAFETY_MARGIN)
        .saturating_add(CORNER_SAFETY_MARGIN);
    let across = checked_vec_add(position, checked_vec_scale(normal, room)?)?;
    Ok(probe_permits(map, pathfinder, policy, position, across).then_some(normal))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};

    fn s(value: f64) -> SimScalar {
        SimScalar::from_num(value)
    }

    fn at(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(s(x), s(y))
    }

    /// A flat level-1 map of `size` × `size` with the cells for which `wall` holds made cliffs.
    fn walled(size: u32, wall: impl Fn(u32, u32) -> bool) -> GameMap {
        let mut map = GameMap::new(size, size, MapCell::default_ground(CliffLevel(1)))
            .expect("invariant: a valid size");
        for y in 0..size {
            for x in 0..size {
                if wall(x, y) {
                    map.cell_mut(x, y).expect("inside").flags = CellFlags::UNPASSABLE_CLIFF;
                }
            }
        }
        map
    }

    fn ground(radius: f64) -> MotionPolicy {
        MotionPolicy {
            layer: MovementLayer::Ground,
            radius: s(radius),
            terrain: s(radius),
            class: sim_types::CollisionClass::GROUND,
        }
    }

    fn close(a: SimVec2, b: SimVec2) -> bool {
        a.distance(b) <= s(1e-4)
    }

    /// T-B8: a disc pressed into a concave corner is projected out of both walls, one pass each.
    #[test]
    fn a_concave_corner_converges_out_of_both_walls() {
        let map = walled(20, |x, y| x >= 10 || y >= 10);
        let mut pathfinder = Pathfinder::new(&map);
        let (from, to) = (at(9.5, 9.5), at(9.8, 9.8));
        let end = settle_on_terrain(&map, &mut pathfinder, ground(0.375), from, from, to)
            .expect("representable")
            .expect("projected");
        assert!(close(end, at(9.625, 9.625)), "{end:?}");
    }

    /// T-B8: a centre on the wall is projected along the edge's open-side normal.
    #[test]
    fn a_centre_on_the_wall_uses_the_open_side_normal() {
        // The wall is west of x = 10, so a centre at x = 10 stands on open ground on the wall.
        let map = walled(20, |x, _| x < 10);
        let mut pathfinder = Pathfinder::new(&map);
        let (from, to) = (at(10.5, 5.0), at(10.0, 5.2));
        let end = settle_on_terrain(&map, &mut pathfinder, ground(0.375), from, from, to)
            .expect("representable")
            .expect("projected");
        assert!(close(end, at(10.375, 5.2)), "{end:?}");
    }

    /// T-B8: an unrepresentable projection is an error, which the callers report and refuse.
    #[test]
    fn an_overflowing_projection_is_an_error() {
        let map = walled(20, |x, _| x >= 10);
        let mut pathfinder = Pathfinder::new(&map);
        let contact = WallContact {
            point: SimVec2::new(SimScalar::MIN, SimScalar::MIN),
            distance_sq: 0,
            normal: at(1.0, 0.0),
        };
        let projected = project_out(
            &map,
            &mut pathfinder,
            s(0.375),
            s(0.375),
            at(9.9, 5.0),
            contact,
        );
        assert!(projected.is_err());
    }

    /// A seeded uniform draw in `[low, high)` (splitmix64).
    fn draw(state: &mut u64, low: f64, high: f64) -> f64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        #[expect(clippy::cast_precision_loss, reason = "a test draw")]
        let unit = (z >> 11) as f64 / (1_u64 << 53) as f64;
        low + (high - low) * unit
    }

    /// T-B7 (property): on seeded maps of random wall blocks, seeded moves of up to one world
    /// unit that pass the centre rule settle to an end that is no deeper than the start and no
    /// further from it than the move's end.
    #[test]
    fn a_settled_move_never_deepens_nor_lengthens() {
        let mut rng = 0xC0_47AC_u64;
        let mut projected = 0;
        for _ in 0..12 {
            let blocks: Vec<(f64, f64, f64, f64)> = (0..6)
                .map(|_| {
                    let (x, y) = (draw(&mut rng, 2.0, 20.0), draw(&mut rng, 2.0, 20.0));
                    (
                        x,
                        y,
                        x + draw(&mut rng, 1.0, 5.0),
                        y + draw(&mut rng, 1.0, 5.0),
                    )
                })
                .collect();
            let map = walled(24, |x, y| {
                let (x, y) = (f64::from(x), f64::from(y));
                blocks
                    .iter()
                    .any(|&(x0, y0, x1, y1)| x >= x0.floor() && x < x1 && y >= y0.floor() && y < y1)
            });
            let mut pathfinder = Pathfinder::new(&map);
            for _ in 0..200 {
                let policy = ground(draw(&mut rng, 0.25, 1.0));
                let from = at(draw(&mut rng, 1.0, 23.0), draw(&mut rng, 1.0, 23.0));
                let to = at(
                    f64::from(from.x.to_f32()) + draw(&mut rng, -1.0, 1.0),
                    f64::from(from.y.to_f32()) + draw(&mut rng, -1.0, 1.0),
                );
                if !policy.contains(&map, from)
                    || !policy.permits_segment(&map, from, from)
                    || !policy.permits_segment(&map, from, to)
                {
                    continue;
                }
                let radius = policy.terrain_radius();
                let (before, _) = clearance(&map, &mut pathfinder, radius, from);
                let settled = settle_on_terrain(&map, &mut pathfinder, policy, from, from, to)
                    .expect("representable");
                let Some(end) = settled else {
                    continue;
                };
                let (after, _) = clearance(&map, &mut pathfinder, radius, end);
                assert!(
                    after >= before - WALL_CONTACT_TOLERANCE,
                    "{from:?} to {to:?} settled at {end:?}: {before:?} to {after:?}"
                );
                assert!(squared_distance(from, end) <= squared_distance(from, to));
                projected += usize::from(end != to);
            }
        }
        assert!(projected >= 20, "{projected} moves were projected");
    }

    /// T-11 (plan `2026-11-18-inner-radius`, extends T-B7): bodies whose terrain radius is below
    /// their collision radius settle seeded moves by their terrain disc. The depth measured at
    /// the terrain radius never rises, and some settled ends lie nearer a wall than the
    /// collision radius, which a contact rule at the collision radius would have refused.
    #[test]
    fn a_settled_move_never_deepens_at_the_terrain_radius() {
        let mut rng = 0x1B_116C_u64;
        let mut inside_collision_radius = 0;
        for _ in 0..12 {
            let blocks: Vec<(f64, f64, f64, f64)> = (0..6)
                .map(|_| {
                    let (x, y) = (draw(&mut rng, 2.0, 20.0), draw(&mut rng, 2.0, 20.0));
                    (
                        x,
                        y,
                        x + draw(&mut rng, 1.0, 5.0),
                        y + draw(&mut rng, 1.0, 5.0),
                    )
                })
                .collect();
            let map = walled(24, |x, y| {
                let (x, y) = (f64::from(x), f64::from(y));
                blocks
                    .iter()
                    .any(|&(x0, y0, x1, y1)| x >= x0.floor() && x < x1 && y >= y0.floor() && y < y1)
            });
            let mut pathfinder = Pathfinder::new(&map);
            for _ in 0..200 {
                let radius = draw(&mut rng, 0.375, 1.0);
                let policy = MotionPolicy {
                    terrain: s(radius * draw(&mut rng, 0.5, 0.95)),
                    ..ground(radius)
                };
                let from = at(draw(&mut rng, 1.0, 23.0), draw(&mut rng, 1.0, 23.0));
                let to = at(
                    f64::from(from.x.to_f32()) + draw(&mut rng, -1.0, 1.0),
                    f64::from(from.y.to_f32()) + draw(&mut rng, -1.0, 1.0),
                );
                if !policy.contains(&map, from)
                    || !policy.permits_segment(&map, from, from)
                    || !policy.permits_segment(&map, from, to)
                {
                    continue;
                }
                let terrain = policy.terrain_radius();
                let (before, _) = clearance(&map, &mut pathfinder, terrain, from);
                let settled = settle_on_terrain(&map, &mut pathfinder, policy, from, from, to)
                    .expect("representable");
                let Some(end) = settled else {
                    continue;
                };
                let (after, _) = clearance(&map, &mut pathfinder, terrain, end);
                assert!(
                    after >= before - WALL_CONTACT_TOLERANCE,
                    "{from:?} to {to:?} settled at {end:?}: {before:?} to {after:?}"
                );
                let (at_radius, _) = clearance(&map, &mut pathfinder, policy.radius, end);
                inside_collision_radius += usize::from(at_radius < policy.radius);
            }
        }
        assert!(
            inside_collision_radius >= 20,
            "{inside_collision_radius} ends lie within the collision radius of a wall"
        );
    }

    /// The probe refuses a step whose centre stays clear of a wall but whose disc would sweep
    /// into it, admits a step along a wall the body touches, and leaves air bodies to the centre
    /// rule.
    #[test]
    fn the_probe_tests_the_disc_and_admits_a_step_along_a_touching_wall() {
        let map = walled(20, |x, _| x >= 10);
        let mut pathfinder = Pathfinder::new(&map);
        let policy = ground(0.375);
        // The centre stays 0.2 from the wall at x = 10: the centre rule passes, the disc does not.
        let (from, into) = (at(9.0, 5.0), at(9.8, 5.0));
        assert!(policy.permits_segment(&map, from, into));
        assert!(!probe_permits(&map, &mut pathfinder, policy, from, into));
        assert!(probe_permits(
            &map,
            &mut pathfinder,
            policy,
            from,
            at(9.5, 5.0)
        ));
        // A body touching the wall walks along it, and is refused a step deeper.
        let touching = at(10.0 - 0.375, 5.0);
        assert!(probe_permits(
            &map,
            &mut pathfinder,
            policy,
            touching,
            at(9.625, 5.1)
        ));
        assert!(!probe_permits(
            &map,
            &mut pathfinder,
            policy,
            touching,
            at(9.65, 5.1)
        ));
        // A body a spawn left 0.2 deep may move along at its depth, not deeper.
        let wedged = at(9.825, 5.0);
        assert!(probe_permits(
            &map,
            &mut pathfinder,
            policy,
            wedged,
            at(9.82, 5.1)
        ));
        assert!(!probe_permits(
            &map,
            &mut pathfinder,
            policy,
            wedged,
            at(9.9, 5.1)
        ));
        let air = MotionPolicy {
            layer: MovementLayer::Air,
            ..policy
        };
        assert!(probe_permits(&map, &mut pathfinder, air, from, into));
    }

    /// The slide keeps a step's part along a straight wall and the tangent part round a wall's
    /// end; a step away from the wall, or one the probe already admits, needs none.
    #[test]
    fn the_slide_keeps_the_part_of_a_step_along_the_wall() {
        let map = walled(20, |x, y| x < 10 && y < 12);
        let mut pathfinder = Pathfinder::new(&map);
        let policy = ground(0.375);
        // Touching the wall's top (y = 12) from above, stepping down and west: the west part stays.
        let above = at(6.0, 12.375);
        let slid = slide_along_wall(&map, &mut pathfinder, policy, above, at(-0.1, -0.1))
            .expect("representable")
            .expect("slides");
        assert!(close(slid, at(-0.1, 0.0)), "{slid:?}");
        // Away from the wall there is nothing to remove.
        let away = slide_along_wall(&map, &mut pathfinder, policy, above, at(0.0, 0.1))
            .expect("representable");
        assert_eq!(away, None);
        // Touching the end (10, 12) below the line round it, stepping west: the step turns onto
        // the tangent of the circle round the vertex, and goes no deeper.
        let corner = at(10.126, 12.0 + (0.375_f64 * 0.375 - 0.126 * 0.126).sqrt());
        let step = at(-0.126, 0.0);
        assert!(!probe_permits(
            &map,
            &mut pathfinder,
            policy,
            corner,
            corner + step
        ));
        let slid = slide_along_wall(&map, &mut pathfinder, policy, corner, step)
            .expect("representable")
            .expect("slides");
        assert!(
            slid.x < SimScalar::ZERO && slid.y > SimScalar::ZERO,
            "{slid:?}"
        );
        let (after, _) = clearance(&map, &mut pathfinder, s(0.375), corner + slid);
        assert!(after >= s(0.375) - WALL_CONTACT_TOLERANCE, "{after:?}");
        // A body in the open has no wall in reach.
        let open = slide_along_wall(&map, &mut pathfinder, policy, at(15.0, 15.0), step)
            .expect("representable");
        assert_eq!(open, None);
    }

    /// The scope of [`straight_wall_face`] for a body of `radius` at `position` heading to `next`.
    fn face(map: &GameMap, radius: SimScalar, position: SimVec2, next: SimVec2) -> Option<SimVec2> {
        let policy = MotionPolicy {
            layer: MovementLayer::Ground,
            radius,
            terrain: radius,
            class: sim_types::CollisionClass::GROUND,
        };
        let mut pathfinder = Pathfinder::new(map);
        straight_wall_face(map, &mut pathfinder, policy, position, next).expect("representable")
    }

    /// §29.8 test 5 (`D-H9`'s scope): a body beside a straight face whose leg runs along it is in
    /// scope with the face's open-side normal; at a vertex, with its leg closing on the face, or
    /// with no wall within its band, it is not.
    #[test]
    fn the_wall_scope_reads_a_face_the_leg_runs_along() {
        let r = s(0.375);
        let east = walled(20, |x, _| x >= 10);
        let west = SimVec2::new(-SimScalar::ONE, SimScalar::ZERO);
        assert_eq!(face(&east, r, at(9.5, 5.0), at(9.5, 15.0)), Some(west));
        assert_eq!(face(&east, r, at(9.6, 5.0), at(8.0, 15.0)), Some(west));
        assert_eq!(face(&east, r, at(9.5, 5.0), at(10.5, 15.0)), None, "leg closing");
        assert_eq!(face(&east, r, at(8.0, 5.0), at(8.0, 15.0)), None, "no wall in the band");
        let corner = walled(20, |x, y| x >= 10 && y >= 10);
        assert_eq!(face(&corner, r, at(9.7, 9.7), at(5.0, 9.7)), None, "a vertex");
        assert_eq!(
            face(&corner, r, at(9.5, 10.5), at(9.5, 15.0)),
            Some(west),
            "the face beyond the corner"
        );
    }

    /// §29.8 tests 4 and 5 (`D-H9`'s room): a two-diameter corridor and a passage narrower than
    /// `4r + 2·CORNER_SAFETY_MARGIN` (less the probe's slack, `WALL_PROBE_SLACK`, with which every
    /// probe sweeps a body touching a wall) leave no room on the open side; a wider one does.
    #[test]
    fn the_wall_scope_needs_room_for_a_second_body() {
        let corridor = walled(20, |x, _| !(8..10).contains(&x));
        let west = SimVec2::new(-SimScalar::ONE, SimScalar::ZERO);
        let touching = |radius: SimScalar| SimVec2::new(s(10.0) - radius, s(5.0));
        let along = |radius: SimScalar| SimVec2::new(s(10.0) - radius, s(15.0));
        let half = s(0.5);
        assert_eq!(face(&corridor, half, touching(half), along(half)), None, "two diameters");
        let margins = CORNER_SAFETY_MARGIN.raw() * 2;
        let two = 2_i64 << 32;
        let slack = 2 * WALL_PROBE_SLACK.raw();
        let tight = SimScalar::from_raw((two + slack - margins + 3) / 4);
        assert_eq!(face(&corridor, tight, touching(tight), along(tight)), None, "no room");
        let roomy = SimScalar::from_raw((two - margins) / 4 - (1 << 20));
        assert_eq!(
            face(&corridor, roomy, touching(roomy), along(roomy)),
            Some(west),
            "room for a second body and both margins"
        );
    }
}
