//! The last step of a chase's re-route against a placed structure: walk to the point where the
//! chaser touches the structure's shape, where the chase would otherwise give up (plan
//! `2026-12-11-melee-reach-to-small-structures` D-1 to D-3, bug B-348).
//!
//! # Responsibility
//! A chase that cannot route to its target's centre walks to the centre of the nearest reachable
//! cell (`sim_map`'s `nearest_reachable_point`), and keeps that route only if the cell centre
//! lies within its weapon band. A structure whose pathing shape lies well inside its cells (the
//! Nydus Worm and Spore Crawler analogues and their twins) leaves every fitting cell centre
//! outside a melee band, so the chase was given up although the walkable ground between the
//! cell centre and the shape brings the attacker into reach, as it does in `StarCraft` II 5.0.14.
//! This module owns the geometry of the step that replaces that give-up: the **contact point**
//! seen from a start point, one terrain radius (plus one Q16 unit) out from the shape's outline,
//! and whether the chaser's terrain disc reaches it in a straight segment.
//!
//! # How it fits
//! `MotionDraft::reroute_pursuit` (`locomotion.rs`) calls into here only where it used to call
//! `abandon_pursuit` and only for a target that is a placed structure; every other chase runs as
//! before. The outline's nearest point is `sim_map`'s `PlacedFootprint::nearest_outline_point`,
//! the rule a worker's harvest leg uses to touch a node (`economy::contact_goal`); the segment
//! test is [`probe_permits`], the test a route's final snap to its goal uses.
//!
//! # Invariants
//! - **In band whenever it is found** (plan D-2): the nearest outline point lies within the
//!   shape's bounding radius of the centre, which the catalog keeps at most the structure's
//!   engine radius `R`; the contact point is `t + ε` beyond it, with `t` the chaser's terrain
//!   radius, at most its collision radius `r`; so it lies within `R + r + ε` of the centre, inside
//!   any band `R + r + range` with `range ≥ ε`. The unit test over the shipped catalog checks the
//!   inequality for every shipped row and weapon. The caller still checks the band exactly.
//! - Exact and deterministic: fixed-point arithmetic, every vector operation checked; the result
//!   depends only on the start point, the static outline and the terrain radius.
//! - No constant of its own: the step beyond the terrain radius is one Q16 unit, as in
//!   `economy::contact_goal`.

use super::contact::probe_permits;
use super::math::{checked_vec_add, checked_vec_scale, direction, MovementMathError};
use super::MotionPolicy;
use sim_map::{Pathfinder, PlacedFootprint, PlacedStructure, SimMap};
use sim_types::{SimScalar, SimVec2};

/// One Q16 unit (2⁻¹⁶ world units) in `SimScalar`'s raw Q32.32: the step beyond touching that
/// makes a route's fit test, which asks for strictly more than the terrain radius, accept the
/// contact point.
const CONTACT_STEP: SimScalar = SimScalar::from_raw(1 << 16);

/// The point beside `outline`, seen from `from` (world units), where a disc of terrain radius
/// `terrain` (world units) touches the shape: one terrain radius and one Q16 unit out from the
/// outline point nearest `from`, along the direction from that point to `from` (plan D-2).
///
/// `None` when `from` lies on the outline, where no outward direction exists.
///
/// # Errors
/// A vector operation outside Q32.32, which a point on a map never produces.
pub(super) fn contact_point(
    outline: &PlacedFootprint,
    from: SimVec2,
    terrain: SimScalar,
) -> Result<Option<SimVec2>, MovementMathError> {
    let nearest = outline.nearest_outline_point(from);
    let away = direction(from, nearest)?;
    if away == SimVec2::ZERO {
        return Ok(None);
    }
    let reach = terrain
        .checked_add(CONTACT_STEP)
        .ok_or(MovementMathError::Unrepresentable)?;
    checked_vec_add(nearest, checked_vec_scale(away, reach)?).map(Some)
}

/// The contact point of `structure` seen from `from` (world units) for a chaser moving under
/// `policy`, if the chaser's terrain disc reaches it from `from` in a straight segment clear of
/// terrain and of every structure's shape, the target's included (plan D-2, D-3).
///
/// # Errors
/// A vector operation outside Q32.32 ([`contact_point`]).
pub(super) fn structure_contact_point(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    policy: MotionPolicy,
    structure: &PlacedStructure,
    from: SimVec2,
) -> Result<Option<SimVec2>, MovementMathError> {
    let Some(point) = contact_point(&structure.footprint(), from, policy.terrain_radius())? else {
        return Ok(None);
    };
    Ok(probe_permits(map, pathfinder, policy, from, point).then_some(point))
}

/// Whether `position` (world units) lies in a cell of `structure`'s cells grown by one cell on
/// every side, its cut corners included: where a chaser whose route search finds nothing nearer
/// than its own cell stands beside the structure (plan D-1 (b), D-3).
pub(super) fn beside_structure(structure: &PlacedStructure, position: SimVec2) -> bool {
    // The raw Q32.32 value shifted right by 32 is the floor of the coordinate: its cell.
    let cell = |raw: i64| raw >> 32;
    let (x, y) = (cell(position.x.raw()), cell(position.y.raw()));
    let (left, bottom) = (
        i64::from(structure.top_left.0),
        i64::from(structure.top_left.1),
    );
    let (width, height) = (i64::from(structure.width), i64::from(structure.height));
    (left - 1..=left + width).contains(&x) && (bottom - 1..=bottom + height).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::MovementLayer;
    use crate::test_support::shipped_catalogs;
    use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, StructureFootprint};
    use sim_types::{EntityId, FootprintShape, ShapeKind};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A point given in sixteenths of a cell.
    fn sixteenths(x: i64, y: i64) -> SimVec2 {
        SimVec2::new(SimScalar::from_raw(x << 28), SimScalar::from_raw(y << 28))
    }

    /// A 32×32 open level-1 map with one structure of `width`×`height` cells and `shape` at
    /// `(10, 10)`, and the cells for which `wall` holds made cliffs.
    fn walled_with(
        width: u8,
        height: u8,
        shape: FootprintShape,
        wall: impl Fn(u32, u32) -> bool,
    ) -> Result<(SimMap, PlacedStructure), Box<dyn std::error::Error>> {
        let mut map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(1)))?;
        for y in 0..32 {
            for x in 0..32 {
                if wall(x, y) {
                    map.cell_mut(x, y)?.flags = CellFlags::UNPASSABLE_CLIFF;
                }
            }
        }
        let id = EntityId(7);
        map.place_structure(
            id,
            (10, 10),
            StructureFootprint {
                width,
                height,
                shape,
            },
        )?;
        let structure = map
            .structures()
            .get(&id)
            .cloned()
            .ok_or("the structure placed above")?;
        Ok((map, structure))
    }

    /// [`walled_with`] without walls.
    fn map_with(
        width: u8,
        height: u8,
        shape: FootprintShape,
    ) -> Result<(SimMap, PlacedStructure), Box<dyn std::error::Error>> {
        walled_with(width, height, shape, |_, _| false)
    }

    /// A ground body whose collision and terrain radii are both `radius`.
    fn ground(radius: SimScalar) -> MotionPolicy {
        MotionPolicy {
            layer: MovementLayer::Ground,
            radius,
            terrain: radius,
            class: sim_types::CollisionClass::GROUND,
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
        }
    }

    /// The Nydus Worm analogue's shape: a box of half-extent 1 cut by 0.5 in 3×3 cells,
    /// centred on (11.5, 11.5).
    fn worm_shape() -> FootprintShape {
        FootprintShape::Box {
            half_width_q: 4,
            half_height_q: 4,
            chamfer_q: 2,
        }
    }

    /// A Zergling-sized terrain radius, 0.375.
    fn zergling() -> SimScalar {
        SimScalar::from_raw(3 << 29)
    }

    #[test]
    fn the_contact_point_off_a_face_is_a_terrain_radius_beyond_it() -> TestResult {
        let (_, worm) = map_with(3, 3, worm_shape())?;
        // From the south ring cell's centre (11.5, 9.5): the face is at y = 10.5.
        let point = contact_point(&worm.footprint(), sixteenths(184, 152), zergling())?;
        let expected_y = SimScalar::from_raw((168 << 28) - (3 << 29) - (1 << 16));
        assert_eq!(point, Some(SimVec2::new(sixteenths(184, 0).x, expected_y)));
        Ok(())
    }

    #[test]
    fn the_contact_point_off_a_chamfer_lies_on_its_outward_normal() -> TestResult {
        let (_, worm) = map_with(3, 3, worm_shape())?;
        // From (13.25, 9.75), on the south-east chamfer's outward normal from its middle
        // (12.25, 10.75).
        let point = contact_point(&worm.footprint(), sixteenths(212, 156), zergling())?
            .ok_or("a point off the outline has a contact point")?;
        let middle = sixteenths(196, 172);
        let (dx, dy) = (point.x - middle.x, point.y - middle.y);
        assert!(dx > SimScalar::ZERO && dy < SimScalar::ZERO);
        assert!(
            (dx + dy).abs() <= SimScalar::from_raw(2),
            "on the diagonal: {dx} {dy}"
        );
        Ok(())
    }

    #[test]
    fn the_contact_point_off_a_corner_of_an_uncut_box_lies_on_the_diagonal() -> TestResult {
        let (_, square) = map_with(2, 2, FootprintShape::full(2, 2))?;
        // From (13, 9), beyond the south-east corner (12, 10).
        let point = contact_point(&square.footprint(), sixteenths(208, 144), zergling())?
            .ok_or("a point off the outline has a contact point")?;
        let corner = sixteenths(192, 160);
        let (dx, dy) = (point.x - corner.x, corner.y - point.y);
        assert!(
            (dx - dy).abs() <= SimScalar::from_raw(2),
            "on the diagonal: {dx} {dy}"
        );
        assert!(dx > SimScalar::ZERO);
        Ok(())
    }

    #[test]
    fn a_start_on_the_outline_has_no_contact_point() -> TestResult {
        let (_, worm) = map_with(3, 3, worm_shape())?;
        assert_eq!(
            contact_point(&worm.footprint(), sixteenths(184, 168), zergling())?,
            None
        );
        Ok(())
    }

    #[test]
    fn a_blocked_segment_gives_no_contact_point() -> TestResult {
        // A cliff row at y = 9, between the start (11.5, 8.5) and the south face at y = 10.5.
        let (map, worm) = walled_with(3, 3, worm_shape(), |_, y| y == 9)?;
        let mut pathfinder = Pathfinder::new(&map);
        let policy = ground(zergling());
        let open = contact_point(&worm.footprint(), sixteenths(184, 136), zergling())?
            .ok_or("the point itself exists")?;
        let (clear_map, _) = map_with(3, 3, worm_shape())?;
        let mut clear = Pathfinder::new(&clear_map);
        assert_eq!(
            structure_contact_point(&clear_map, &mut clear, policy, &worm, sixteenths(184, 136))?,
            Some(open),
            "without the cliff the same segment is clear"
        );
        assert_eq!(
            structure_contact_point(&map, &mut pathfinder, policy, &worm, sixteenths(184, 136))?,
            None
        );
        Ok(())
    }

    #[test]
    fn the_ring_test_holds_the_cells_grown_by_one_and_nothing_further() -> TestResult {
        let (_, worm) = map_with(3, 3, worm_shape())?;
        let at = |x: i64, y: i64| sixteenths(x * 16 + 8, y * 16 + 8);
        for (x, y) in [(9, 9), (13, 13), (9, 13), (11, 9), (11, 11), (12, 12)] {
            assert!(beside_structure(&worm, at(x, y)), "({x}, {y})");
        }
        for (x, y) in [(8, 11), (14, 11), (11, 8), (11, 14), (8, 8)] {
            assert!(!beside_structure(&worm, at(x, y)), "({x}, {y})");
        }
        Ok(())
    }

    /// P-2: for every shipped structure row and every shipped weapon with a range of at least
    /// one Q16 unit, on every attacker that carries it, the contact point seen from each
    /// ring-cell centre where the attacker's terrain disc fits beside the shape lies within the
    /// band `R + r + range`, exactly as the chase measures it.
    #[test]
    fn every_contact_point_from_a_fitting_ring_cell_is_within_the_band() -> TestResult {
        let catalogs = shipped_catalogs();
        let archetypes: Vec<_> = catalogs.units.archetypes().collect();
        let mut cases = 0_u32;
        for row in &archetypes {
            let ShapeKind::BuildingDome {
                footprint_w,
                footprint_h,
                shape,
            } = row.shape
            else {
                continue;
            };
            let (_, structure) = map_with(footprint_w, footprint_h, shape)?;
            let outline = structure.footprint();
            let centre = outline.centre().to_sim();
            for attacker in &archetypes {
                if matches!(attacker.shape, ShapeKind::BuildingDome { .. }) {
                    continue;
                }
                let terrain = attacker.default_locomotion.terrain_radius;
                let weapons = [
                    &attacker.weapon,
                    &attacker.ground_weapon,
                    &attacker.air_weapon,
                ];
                for weapon in weapons.into_iter().flatten() {
                    if weapon.max_range < CONTACT_STEP {
                        continue;
                    }
                    let band = i128::from(row.collision_radius.raw())
                        + i128::from(attacker.collision_radius.raw())
                        + i128::from(weapon.max_range.raw());
                    for x in 9..=10 + i64::from(footprint_w) {
                        for y in 9..=10 + i64::from(footprint_h) {
                            let start = sixteenths(x * 16 + 8, y * 16 + 8);
                            let inside = (10..10 + i64::from(footprint_w)).contains(&x)
                                && (10..10 + i64::from(footprint_h)).contains(&y);
                            if inside || outline.capsule_meets(start, start, terrain) {
                                continue;
                            }
                            let point = contact_point(&outline, start, terrain)?
                                .ok_or("a fitting cell centre lies off the outline")?;
                            assert!(
                                super::super::math::within_distance(point, centre, band),
                                "{} against {} from ({x}, {y})",
                                attacker.slug,
                                row.slug
                            );
                            cases += 1;
                        }
                    }
                }
            }
        }
        assert!(cases > 0, "the catalog has structures and armed attackers");
        Ok(())
    }
}
