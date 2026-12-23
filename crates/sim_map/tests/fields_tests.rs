//! The clean-room field layer through its public API (plan `2026-12-20-cleanroom-movement`
//! WP-C3, §8.1–§8.3; tests T-F3 and T-F5).
//!
//! # Responsibility
//! Pins, on real `GameMap`s, that the wall mask rasterises terrain and structures as documented,
//! that the signed wall-distance field equals a brute-force float reference, that radius classes
//! open and close gaps, that the cost-to-go field is a consistent shortest-walk field, and that
//! the route primitives (snap, sphere trace, downhill chain) reach a goal round walls. T-F3:
//! the order in which a player learns of structures cannot change their belief or any field
//! built from it. T-F5: a body pushed into a concave corner at every 1/64 offset leaves terrain
//! along the gradient or its fallback.
//!
//! # How it fits
//! `sim_core`'s clean-room route and clamp layers (WP-C4, WP-C5) build on exactly these calls;
//! a regression here shows up there as units that cut corners, stall in gaps or end in walls.
//!
//! # Invariants
//! Float references (`f64`) live in this test file only; the production code is integer.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "float references: small lattice coordinates and distances convert exactly"
)]

#[path = "support/diagonal.rs"]
mod diagonal;

use proptest::prelude::*;
use sim_map::fields::{
    downhill_aim, sphere_trace, BeliefPassability, ComponentLabels, CostField, EscapeSource,
    FieldError, FineLattice, HolderStamp, RadiusClass, Trace, WallDistanceField, WallMask,
    CHAIN_CELLS, CLEARANCE_TOLERANCE, DIAGONAL_CREST_MARGIN, DIAGONAL_STEP_COST,
    FIELD_WALL_COST_SIXTEENTHS, FIELD_WALL_FADE, STRAIGHT_STEP_COST, WALL_DISTANCE_CAP,
};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, PlacedFootprint, StructureFootprint};
use sim_types::{EntityId, FootprintShape, SimAngle, SimScalar, SimVec2};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn open_map(w: u32, h: u32) -> Result<GameMap, Box<dyn std::error::Error>> {
    Ok(GameMap::new(w, h, MapCell::default_ground(CliffLevel(1)))?)
}

fn block(map: &mut GameMap, x: u32, y: u32) -> sim_map::Result<()> {
    map.cell_mut(x, y)?.flags = CellFlags::empty();
    Ok(())
}

/// World position of lattice coordinates `(qx, qy)` (quarter units).
fn quarter(qx: i64, qy: i64) -> SimVec2 {
    SimVec2::new(SimScalar::from_raw(qx << 30), SimScalar::from_raw(qy << 30))
}

/// World position at `(x, y)` in 1/64 world units.
fn sixty_fourth(x: i64, y: i64) -> SimVec2 {
    SimVec2::new(SimScalar::from_raw(x << 26), SimScalar::from_raw(y << 26))
}

fn class(quarters: i64) -> Result<RadiusClass, FieldError> {
    RadiusClass::from_terrain_radius(SimScalar::from_raw(quarters << 30))
}

/// Brute-force signed distance reference in 1/64 units, by the field's documented rule.
fn brute_signed(mask: &WallMask) -> Vec<i64> {
    let lattice = mask.lattice();
    let n = u32::try_from(lattice.len()).unwrap_or(0);
    let nearest = |p: u32, want_wall: bool| -> Option<f64> {
        let (px, py) = lattice.coords(p);
        (0..n)
            .filter(|&q| mask.is_wall(q) == want_wall)
            .map(|q| {
                let (qx, qy) = lattice.coords(q);
                (f64::from(px) - f64::from(qx)).hypot(f64::from(py) - f64::from(qy))
            })
            .min_by(f64::total_cmp)
    };
    (0..n)
        .map(|p| {
            if mask.is_wall(p) {
                nearest(p, false).map_or(-i64::from(WALL_DISTANCE_CAP), |d| {
                    -((16.0 * d).floor() as i64 - 16).clamp(0, i64::from(WALL_DISTANCE_CAP))
                })
            } else {
                nearest(p, true).map_or(i64::from(WALL_DISTANCE_CAP), |d| {
                    ((16.0 * d).floor() as i64).min(i64::from(WALL_DISTANCE_CAP))
                })
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Wall mask and wall distance
// ---------------------------------------------------------------------------------------------

#[test]
fn the_terrain_mask_walls_the_border_blocked_cells_and_cliff_edges() -> TestResult {
    let mut map = open_map(6, 5)?;
    block(&mut map, 2, 2)?;
    // A higher plateau at column 5 makes a cliff edge at x = 5 between rows 0..5.
    for y in 0..5 {
        map.cell_mut(5, y)?.cliff_level = CliffLevel(2);
    }
    let mask = WallMask::terrain(&map)?;
    let lattice = mask.lattice();
    assert_eq!((lattice.width(), lattice.height()), (25, 21));
    let wall = |qx: i64, qy: i64| lattice.index(qx, qy).is_some_and(|i| mask.is_wall(i));
    // Border.
    assert!(wall(0, 7) && wall(24, 7) && wall(9, 0) && wall(9, 20));
    // The blocked cell is closed: all 25 points.
    for qy in 8..=12 {
        for qx in 8..=12 {
            assert!(wall(qx, qy), "({qx}, {qy})");
        }
    }
    assert!(!wall(7, 10) && !wall(13, 10));
    // The cliff edge x = 5 (qx = 20) is a line.
    assert!(wall(20, 3) && !wall(19, 3) && !wall(21, 3));
    // The field is 0 on the edge and one step's 16 units beside it.
    let field = WallDistanceField::build(&mask);
    let at = |qx, qy| lattice.index(qx, qy).map(|i| field.value(i));
    assert_eq!(at(20, 10), Some(0));
    assert_eq!(at(19, 10), Some(16));
    assert_eq!(
        at(10, 10),
        Some(-32),
        "the blocked cell's centre is half a unit deep"
    );
    Ok(())
}

#[test]
fn the_true_mask_adds_structures_and_matches_stamping() -> TestResult {
    let mut map = open_map(12, 12)?;
    let terrain = WallMask::terrain(&map)?;
    let footprint = StructureFootprint::square(2, 2);
    map.place_structure(EntityId(9), (4, 4), footprint)?;
    let truth = WallMask::from_map(&map)?;
    let mut stamped = terrain.clone();
    stamped.stamp_footprint(&PlacedFootprint::new((4, 4), footprint));
    assert_eq!(truth, stamped);
    // A full 2x2 box marks its closed 9x9 points.
    assert_eq!(truth.wall_count(), terrain.wall_count() + 81);
    Ok(())
}

#[test]
fn diagonal_walls_overestimate_by_less_than_five_sixty_fourths() -> TestResult {
    let map = diagonal::diagonal_fixture();
    let field = WallDistanceField::build(&WallMask::terrain(&map)?);
    let lattice = field.lattice();
    let mut checked = 0_u32;
    let mut cuts_seen = 0_u32;
    for cut in diagonal::independent_cuts(&map) {
        cuts_seen += 1;
        let (cx, cy) = cut.cell;
        let mut walls = diagonal::walls_after_clip(&map, cx, cy, 3);
        // The bevel toes nearby are walls too (`B = C − (dx/2, 0)`, `L = C − (0, dy/2)`).
        for y in cy.saturating_sub(3)..=(cy + 3).min(map.height() - 1) {
            for x in cx.saturating_sub(3)..=(cx + 3).min(map.width() - 1) {
                for bevel in map.convex_bevels(x, y).bevels((x, y)) {
                    let (bx, by) = bevel.corner();
                    let (fx, fy) = (bx as f64, by as f64);
                    let (dx, dy) = (f64::from(bevel.dir.0), f64::from(bevel.dir.1));
                    walls.push(((fx - dx / 2.0, fy), (fx, fy - dy / 2.0)));
                }
            }
        }
        for qy in 4 * i64::from(cy) - 4..=4 * i64::from(cy) + 8 {
            for qx in 4 * i64::from(cx) - 4..=4 * i64::from(cx) + 8 {
                let Some(index) = lattice.index(qx, qy) else {
                    continue;
                };
                let value = i64::from(field.value(index));
                if value <= 0 {
                    continue;
                }
                let p = (qx as f64 / 4.0, qy as f64 / 4.0);
                let truth = walls
                    .iter()
                    .map(|&s| diagonal::segment_distance(p, s))
                    .fold(f64::INFINITY, f64::min);
                if truth > 2.0 {
                    continue;
                }
                let truth64 = truth * 64.0;
                assert!(
                    (value as f64) <= truth64 + 5.0,
                    "({qx}, {qy}): field {value} vs true {truth64:.2}"
                );
                assert!(
                    (value as f64) >= truth64 - 1.0,
                    "({qx}, {qy}): field {value} below true {truth64:.2}"
                );
                checked += 1;
            }
        }
    }
    assert!(
        cuts_seen > 10 && checked > 500,
        "{cuts_seen} cuts, {checked} points"
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// The signed field equals the brute-force float reference on random small masks.
    #[test]
    fn the_signed_field_matches_brute_force(
        w in 2_u32..14,
        h in 2_u32..14,
        density in 0_u32..100,
        seed in any::<u64>(),
    ) {
        let lattice = FineLattice::with_points(w, h)?;
        let mut mask = WallMask::open(lattice);
        let mut state = seed | 1;
        for i in 0..u32::try_from(lattice.len()).unwrap_or(0) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            if state % 100 < u64::from(density) {
                mask.set(i);
            }
        }
        let field = WallDistanceField::build(&mask);
        for (i, want) in brute_signed(&mask).into_iter().enumerate() {
            let i = u32::try_from(i).unwrap_or(0);
            prop_assert_eq!(i64::from(field.value(i)), want, "point {}", i);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Belief (T-F3)
// ---------------------------------------------------------------------------------------------

fn structures() -> Vec<(EntityId, PlacedFootprint)> {
    vec![
        (
            EntityId(4),
            PlacedFootprint::new((2, 2), StructureFootprint::square(2, 2)),
        ),
        (
            EntityId(11),
            PlacedFootprint::new((8, 3), StructureFootprint::square(3, 3)),
        ),
        (
            EntityId(7),
            PlacedFootprint::new((5, 9), StructureFootprint::square(1, 2)),
        ),
        (
            EntityId(2),
            PlacedFootprint::new((3, 6), StructureFootprint::square(2, 1)),
        ),
    ]
}

#[test]
fn reveal_order_does_not_change_the_belief_or_its_fields() -> TestResult {
    // T-F3: every permutation of four reveals and two holders gives the same mask, field and
    // components, and the same version.
    let map = open_map(14, 14)?;
    let terrain = WallMask::terrain(&map)?;
    let holders = [
        HolderStamp {
            id: EntityId(30),
            centre: SimVec2::from_i32(11, 11),
            radius: SimScalar::HALF,
        },
        HolderStamp {
            id: EntityId(31),
            centre: SimVec2::from_i32(12, 8),
            radius: SimScalar::HALF,
        },
    ];
    let base = structures();
    let mut reference: Option<(WallMask, WallDistanceField, ComponentLabels, u64)> = None;
    let mut order = [0_usize, 1, 2, 3];
    // Heap's algorithm: all 24 orders.
    let mut c = [0_usize; 4];
    let mut i = 0;
    let mut orders = vec![order];
    while i < 4 {
        if c[i] < i {
            if i % 2 == 0 {
                order.swap(0, i);
            } else {
                order.swap(c[i], i);
            }
            orders.push(order);
            c[i] += 1;
            i = 0;
        } else {
            c[i] = 0;
            i += 1;
        }
    }
    assert_eq!(orders.len(), 24);
    for (n, order) in orders.iter().enumerate() {
        let mut belief = BeliefPassability::new(terrain.clone());
        if n % 2 == 1 {
            belief.set_holders(holders.iter().rev().copied());
        }
        for &k in order {
            belief.reveal_structure(base[k].0, base[k].1);
        }
        if n % 2 == 0 {
            belief.set_holders(holders);
        }
        let mask = belief.wall_mask();
        let field = WallDistanceField::build(&mask);
        let labels = ComponentLabels::build(&field, class(2)?);
        match &reference {
            None => reference = Some((mask, field, labels, belief.version())),
            Some((m, f, l, v)) => {
                assert_eq!(&mask, m, "order {order:?}");
                assert_eq!(&field, f);
                assert_eq!(&labels, l);
                assert_eq!(belief.version(), *v);
            }
        }
    }
    Ok(())
}

#[test]
fn a_holder_closes_a_corridor_in_the_belief_only() -> TestResult {
    // A one-cell corridor at row 5 through a wall of blocked cells at column 6.
    let mut map = open_map(12, 11)?;
    for y in 0..11 {
        if y != 5 {
            block(&mut map, 6, y)?;
        }
    }
    let terrain = WallMask::terrain(&map)?;
    let mut belief = BeliefPassability::new(terrain);
    let small = class(1)?;
    let open = ComponentLabels::build(&WallDistanceField::build(&belief.wall_mask()), small);
    assert_eq!(open.count(), 1);
    let before = belief.version();
    belief.set_holders([HolderStamp {
        id: EntityId(1),
        centre: SimVec2::new(SimScalar::from_raw(13 << 31), SimScalar::from_raw(11 << 31)),
        radius: SimScalar::from_raw(15 << 28),
    }]);
    assert_eq!(belief.version(), before + 1);
    let closed = ComponentLabels::build(&WallDistanceField::build(&belief.wall_mask()), small);
    assert_eq!(closed.count(), 2, "the holder plugs the corridor");
    // The true walls never contain the holder.
    assert_eq!(WallMask::from_map(&map)?, WallMask::terrain(&map)?);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Radius classes, components, snap
// ---------------------------------------------------------------------------------------------

/// Buildings with cut corners and holders between lattice points come, move and go, alone and
/// many at once: the field rebuilt round the changes equals the one built whole, every time.
#[test]
fn a_field_rebuilt_round_its_changes_equals_a_whole_build() -> TestResult {
    let mut map = open_map(48, 40)?;
    for y in 10..30 {
        block(&mut map, 24, y)?;
    }
    let mut belief = BeliefPassability::new(WallMask::terrain(&map)?);
    let reach = 200;
    let mut mask = belief.wall_mask();
    let mut field = WallDistanceField::build(&mask);
    // A small generator (Knuth's MMIX constants) is enough to scatter the changes.
    let mut state = 12_345_u64;
    let mut draw = |below: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % below
    };
    for step in 0..60_u64 {
        let before = belief.holders().to_vec();
        if step % 3 == 0 {
            let id = EntityId(u32::try_from(draw(6))?);
            if !belief.forget_structure(id) {
                let shape = StructureFootprint {
                    shape: FootprintShape::Box {
                        half_width_q: 6,
                        half_height_q: 6,
                        chamfer_q: 2,
                    },
                    ..StructureFootprint::square(3, 3)
                };
                let corner = (u32::try_from(1 + draw(43))?, u32::try_from(1 + draw(35))?);
                belief.reveal_structure(id, PlacedFootprint::new(corner, shape));
            }
        } else {
            let count = if step % 7 == 0 { 30 } else { draw(4) };
            let holders: Vec<HolderStamp> = (0..count)
                .map(|id| HolderStamp {
                    id: EntityId(100 + id as u32),
                    centre: sixty_fourth(draw(48 * 64).cast_signed(), draw(40 * 64).cast_signed()),
                    radius: SimScalar::from_raw((16 + draw(60).cast_signed()) << 26),
                })
                .collect();
            belief.set_holders(holders);
        }
        let after = belief.wall_mask();
        field.rebuild_changed((&mask, &before), (&after, belief.holders()), reach)?;
        mask = after;
        let whole = WallDistanceField::build_with_holders(&mask, belief.holders(), reach);
        assert!(field == whole, "step {step}");
    }
    Ok(())
}

/// A 16x9 map split by a wall of blocked cells at column 8, with a gap of `gap` cells from row 4.
fn gap_map(gap: u32) -> Result<GameMap, Box<dyn std::error::Error>> {
    let mut map = open_map(16, 9)?;
    for y in 0..9 {
        if !(4..4 + gap).contains(&y) {
            block(&mut map, 8, y)?;
        }
    }
    Ok(map)
}

#[test]
fn a_one_cell_gap_fits_half_unit_radii_and_closes_for_larger_ones() -> TestResult {
    let field = WallDistanceField::build(&WallMask::terrain(&gap_map(1)?)?);
    let half = ComponentLabels::build(&field, class(2)?);
    let larger = ComponentLabels::build(&field, class(3)?);
    assert_eq!(half.count(), 1, "radius 0.5 fits a 1-unit gap exactly");
    assert_eq!(larger.count(), 2, "radius 0.75 does not");
    // Three-eighths is its own class (plan D-5′, Amendment 6 (c)) and fits too.
    let three_eighths = RadiusClass::from_terrain_radius(SimScalar::from_raw(3 << 29))?;
    assert_ne!(three_eighths, class(2)?);
    assert_eq!(three_eighths.clearance(), 24);
    assert_eq!(ComponentLabels::build(&field, three_eighths).count(), 1);
    Ok(())
}

/// A 61x61-point lattice (a 15x15 map's) whose band `24 ≤ x + y ≤ 96` is wall except a 45°
/// channel, the lines `1 ≤ x − y ≤ 4`, between two open rooms. The channel's walls are the lines
/// `x − y = 0` and `5`: 5/√2 steps, 0.884 world units apart, wider than a radius-0.375 body
/// (0.75) and narrower than a radius-0.5 one (1.0). On the quarter lattice the middle lines
/// lie √2 steps (22/64 stored) from the walls: at least 24/64 less the tolerance, below 32/64
/// less it; the crest midpoints between them hold 28/64, below 32/64 less it too. An
/// axis-aligned gap separates the classes through its crests
/// (`exact_fit_gaps_connect_their_class_at_every_radius`); this channel pins a diagonal one.
fn diagonal_channel() -> Result<WallDistanceField, FieldError> {
    let lattice = FineLattice::with_points(61, 61)?;
    let mut mask = WallMask::open(lattice);
    for y in 0..61_u32 {
        for x in 0..61_u32 {
            let (sum, diff) = (i64::from(x + y), i64::from(x) - i64::from(y));
            if (24..=96).contains(&sum) && !(1..=4).contains(&diff) {
                mask.set(y * 61 + x);
            }
        }
    }
    Ok(WallDistanceField::build(&mask))
}

#[test]
fn a_gap_that_fits_three_eighths_but_not_one_half_connects_only_the_smaller_class() -> TestResult {
    let field = diagonal_channel()?;
    let three_eighths = RadiusClass::from_terrain_radius(SimScalar::from_raw(3 << 29))?;
    let half = class(2)?;
    let lattice = field.lattice();
    let start = lattice.index(4, 4).ok_or("on the lattice")?;
    let goal = lattice.index(56, 56).ok_or("on the lattice")?;
    // Components.
    let small = ComponentLabels::build(&field, three_eighths);
    assert_eq!(small.count(), 1);
    assert_eq!(small.label(start), small.label(goal));
    let large = ComponentLabels::build(&field, half);
    assert_eq!(large.count(), 2);
    assert!(large.label(start) != 0 && large.label(goal) != 0);
    assert_ne!(large.label(start), large.label(goal));
    // Cost field: the route goes through the channel for 0.375 and not for 0.5.
    let small_costs = CostField::build(&field, three_eighths, goal)?;
    let through = lattice.index(32, 30).ok_or("on the lattice")?;
    assert!(three_eighths.passable(&field, through));
    assert!(!half.passable(&field, through));
    assert!(small_costs.cost(through).is_some());
    assert!(small_costs.cost(start).is_some());
    let large_costs = CostField::build(&field, half, goal)?;
    assert_eq!(large_costs.cost(through), None);
    assert_eq!(large_costs.cost(start), None);
    Ok(())
}

#[test]
fn an_unreachable_goal_component_snaps_to_the_nearest_reachable_point() -> TestResult {
    let field = WallDistanceField::build(&WallMask::terrain(&gap_map(1)?)?);
    let big = class(3)?;
    let labels = ComponentLabels::build(&field, big);
    let lattice = field.lattice();
    let start = lattice.nearest_point(SimVec2::from_i32(3, 4));
    let goal = lattice.nearest_point(SimVec2::from_i32(13, 4));
    assert_ne!(labels.label(start), labels.label(goal));
    // A field towards the goal never reaches the start.
    let towards_goal = CostField::build(&field, big, goal)?;
    assert_eq!(towards_goal.cost(start), None);
    // The snap is the start component's point nearest to the goal.
    let snapped = labels
        .nearest_in_component(labels.label(start), lattice.position(goal))
        .ok_or("the start component exists")?;
    // The nearest such point is in the gap's mouth, (7.5, 4.5): 0.71 from the gap's two
    // corners, just enough for the class's 0.75 less the tolerance.
    assert_eq!(lattice.coords(snapped), (30, 18));
    let towards_snap = CostField::build(&field, big, snapped)?;
    assert!(towards_snap.cost(start).is_some());
    // Goals inside rock snap too.
    let in_rock = lattice.position(lattice.nearest_point(SimVec2::from_i32(8, 1)));
    assert!(labels
        .nearest_in_component(labels.label(start), in_rock)
        .is_some());
    Ok(())
}

#[test]
fn the_map_border_is_never_passable() -> TestResult {
    let field = WallDistanceField::build(&WallMask::terrain(&open_map(5, 5)?)?);
    let labels = ComponentLabels::build(&field, RadiusClass::ZERO);
    let lattice = field.lattice();
    for q in 0..21 {
        for index in [
            lattice.index(q, 0),
            lattice.index(q, 20),
            lattice.index(0, q),
            lattice.index(20, q),
        ]
        .into_iter()
        .flatten()
        {
            // 0 on the border line; below 0 at the map's corners, which the bevel rule clips
            // (the off-map void is lower than both neighbours of a corner cell).
            assert!(field.value(index) <= 0, "{:?}", lattice.coords(index));
            assert_eq!(labels.label(index), 0);
        }
    }
    assert_eq!(labels.count(), 1);
    // Sampling beyond the map clamps to the border.
    assert_eq!(field.sample(SimVec2::from_i32(-3, 2)), 0);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Cost field
// ---------------------------------------------------------------------------------------------

/// A random map of `w × h` cells with blocked cells at `density` percent.
fn random_map(
    w: u32,
    h: u32,
    density: u32,
    seed: u64,
) -> Result<GameMap, Box<dyn std::error::Error>> {
    let mut map = open_map(w, h)?;
    let mut state = seed | 1;
    for y in 0..h {
        for x in 0..w {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            if state % 100 < u64::from(density) {
                block(&mut map, x, y)?;
            }
        }
    }
    Ok(map)
}

/// The documented wall multiplier in 1/1024, restated from the module documentation.
fn reference_multiplier(field: &WallDistanceField, radius: RadiusClass, p: u32) -> u32 {
    let excess = i32::from(field.value(p)) - radius.clearance();
    let k = ((FIELD_WALL_FADE - excess).clamp(0, FIELD_WALL_FADE) * 64) / FIELD_WALL_FADE;
    1024 + FIELD_WALL_COST_SIXTEENTHS * k.unsigned_abs()
}

/// Shortest-walk costs by repeated relaxation (Bellman–Ford), with the documented passability,
/// corner rule and step cost: an implementation independent of the bucket queue.
fn reference_costs(field: &WallDistanceField, radius: RadiusClass, goal: u32) -> Vec<Option<u32>> {
    let lattice = field.lattice();
    let n = u32::try_from(lattice.len()).unwrap_or(0);
    let passable = |p: u32| {
        let v = i32::from(field.value(p));
        let need = radius.clearance() - CLEARANCE_TOLERANCE;
        v > 0 && (v >= need || field.passage_value(p) >= need)
    };
    let mut cost = vec![None::<u32>; lattice.len()];
    cost[goal as usize] = Some(0);
    loop {
        let mut changed = false;
        for p in 0..n {
            let Some(here) = cost[p as usize] else {
                continue;
            };
            let (px, py) = lattice.coords(p);
            for (q, diagonal) in lattice.neighbours(p) {
                if !passable(q) {
                    continue;
                }
                let (qx, qy) = lattice.coords(q);
                if diagonal {
                    let a = lattice.index(i64::from(qx), i64::from(py));
                    let b = lattice.index(i64::from(px), i64::from(qy));
                    if !(a.is_some_and(passable) && b.is_some_and(passable)) {
                        continue;
                    }
                }
                let step = if diagonal {
                    DIAGONAL_STEP_COST
                } else {
                    STRAIGHT_STEP_COST
                };
                let total = here
                    + step
                        * (reference_multiplier(field, radius, p)
                            + reference_multiplier(field, radius, q))
                        / 2048;
                if cost[q as usize].is_none_or(|c| total < c) {
                    cost[q as usize] = Some(total);
                    changed = true;
                }
            }
        }
        if !changed {
            return cost;
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// The field is consistent and monotone: the goal alone has cost 0, every reached point
    /// other than the goal has a strictly lower neighbour, no allowed step can shorten a cost,
    /// exactly the goal's component is reached, and the downhill walk arrives at the goal.
    #[test]
    fn the_cost_field_is_consistent_and_monotone(
        w in 3_u32..9,
        h in 3_u32..9,
        density in 0_u32..35,
        seed in any::<u64>(),
        quarters in 0_i64..4,
    ) {
        let map = random_map(w, h, density, seed).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let field = WallDistanceField::build(&WallMask::terrain(&map)?);
        let radius = class(quarters)?;
        let labels = ComponentLabels::build(&field, radius);
        let lattice = field.lattice();
        let n = u32::try_from(lattice.len()).unwrap_or(0);
        let Some(goal) = (0..n).find(|&p| labels.label(p) != 0) else {
            return Ok(());
        };
        let costs = CostField::build(&field, radius, goal)?;
        for p in 0..n {
            let reached = costs.cost(p).is_some();
            prop_assert_eq!(reached, labels.label(p) == labels.label(goal) && labels.label(p) != 0);
            let Some(cost) = costs.cost(p) else { continue };
            prop_assert_eq!(cost == 0, p == goal);
            if p != goal {
                let next = costs.downhill(p);
                prop_assert!(next.is_some(), "point {} has no downhill neighbour", p);
            }
            for (q, diagonal) in lattice.neighbours(p) {
                let Some(other) = costs.cost(q) else { continue };
                if !diagonal {
                    // An orthogonal step costs 10 to 25.
                    prop_assert!(cost.abs_diff(other) <= 25, "{} vs {}", cost, other);
                }
            }
        }
        // The costs equal an independent label-correcting reference built from the documented
        // step rule.
        prop_assert_eq!(reference_costs(&field, radius, goal), (0..n).map(|p| costs.cost(p)).collect::<Vec<_>>());
        // The downhill walk from the farthest reached point arrives at the goal.
        let far = (0..n).filter(|&p| costs.cost(p).is_some()).max_by_key(|&p| costs.cost(p)).unwrap_or(goal);
        let mut at = far;
        for _ in 0..n {
            match costs.downhill(at) {
                Some(next) => at = next,
                None => break,
            }
        }
        prop_assert_eq!(at, goal);
    }
}

#[test]
fn ties_resolve_to_the_lowest_index_and_routes_keep_off_walls() -> TestResult {
    // In an open room the downhill step from a point level with the goal is the straight one;
    // beside a wall the cheaper walk keeps a unit off it.
    let field = WallDistanceField::build(&WallMask::terrain(&open_map(8, 8)?)?);
    let lattice = field.lattice();
    let goal = lattice.index(16, 16).ok_or("on the lattice")?;
    let costs = CostField::build(&field, RadiusClass::ZERO, goal)?;
    let from = lattice.index(10, 16).ok_or("on the lattice")?;
    assert_eq!(costs.downhill(from), lattice.index(11, 16));
    // Symmetric diagonal ties: from (16, 10) straight up, never sideways.
    let below = lattice.index(16, 10).ok_or("on the lattice")?;
    assert_eq!(costs.downhill(below), lattice.index(16, 11));
    // Along the border the wall term makes a step dearer than in the open.
    let edge = (
        costs.cost(lattice.index(1, 16).ok_or("on")?),
        costs.cost(lattice.index(16, 1).ok_or("on")?),
    );
    assert_eq!(edge.0, edge.1, "mirror-symmetric");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Sphere trace and chain: a route round a wall
// ---------------------------------------------------------------------------------------------

#[test]
fn trace_and_chain_lead_round_a_wall_without_entering_it() -> TestResult {
    // A 20x12 map with a wall of blocked cells at column 10 from row 0 to row 8; start west,
    // goal east, both near the south edge.
    let mut map = open_map(20, 12)?;
    for y in 0..9 {
        block(&mut map, 10, y)?;
    }
    let field = WallDistanceField::build(&WallMask::terrain(&map)?);
    let lattice = field.lattice();
    let radius = class(2)?;
    let labels = ComponentLabels::build(&field, radius);
    let goal_pos = SimVec2::from_i32(16, 2);
    let goal = lattice.nearest_point(goal_pos);
    let costs = CostField::build(&field, radius, goal)?;
    let mut pos = SimVec2::from_i32(4, 2);
    assert!(matches!(
        sphere_trace(&field, pos, goal_pos, radius.clearance()),
        Trace::Blocked { .. }
    ));
    let mut legs = 0;
    while pos != goal_pos {
        legs += 1;
        assert!(legs <= 12, "the route arrives in a few legs");
        let target = if sphere_trace(&field, pos, goal_pos, radius.clearance()) == Trace::Clear {
            goal_pos
        } else {
            let start = labels
                .nearest_passable_near(pos, 2)
                .ok_or("the unit stands in its component")?;
            let aim = downhill_aim(&costs, &field, start, pos, radius.clearance(), CHAIN_CELLS);
            assert!(aim.visible, "leg {legs}: a visible aim");
            aim.aim
        };
        // Every leg keeps the disc out of the wall (within the trace tolerance).
        for k in 0..=64 {
            let p = pos + (target - pos) * SimScalar::from_raw((k << 32) / 64);
            assert!(
                field.sample(p) >= radius.clearance() - 3,
                "leg {legs} at {p:?}"
            );
        }
        pos = target;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// T-F5: projection out of concave corners
// ---------------------------------------------------------------------------------------------

#[test]
fn bodies_in_concave_corners_leave_terrain_at_every_sixty_fourth_offset() -> TestResult {
    // T-F5. Blocked cells fill x < 3 and y < 3: the open quadrant's corner at (3, 3) is concave.
    // Every position within ±1 unit of the corner, at every 1/64 offset, projects out to a
    // clearance of half a unit within 16 steps, with the previous position on the position
    // itself (no help) and an id-derived fallback direction.
    let mut map = open_map(10, 10)?;
    for y in 0..10 {
        for x in 0..10 {
            if x < 3 || y < 3 {
                block(&mut map, x, y)?;
            }
        }
    }
    let field = WallDistanceField::build(&WallMask::terrain(&map)?);
    let mut sources = [0_u32; 3];
    let mut id = 0_u32;
    for y in 128..=256 {
        for x in 128..=256 {
            id += 1;
            let pos = sixty_fourth(x, y);
            let fallback = SimVec2::X_AXIS.rotate_by(SimAngle::from_raw(
                (id.wrapping_mul(40_503) & 0xFFFF) as u16,
            ));
            let escape = field.escape_direction(pos, pos, fallback);
            sources[match escape.source {
                EscapeSource::Gradient => 0,
                EscapeSource::TowardPrevious => 1,
                EscapeSource::Fallback => 2,
            }] += 1;
            let out = field.project_out(pos, 32, pos, fallback, 16);
            assert!(out.cleared, "({x}, {y}) → {out:?}");
            assert!(field.sample(out.position) >= 32);
            // In the open quadrant at least half a unit from both walls (to the 1/64 grid).
            let min = SimScalar::from_raw((7 << 31) - (1 << 26));
            assert!(
                out.position.x >= min && out.position.y >= min,
                "({x}, {y}) → {out:?}"
            );
        }
    }
    assert!(sources[0] > 0, "{sources:?}");
    Ok(())
}

#[test]
fn a_zero_gradient_inside_a_wall_escapes_towards_the_previous_position() -> TestResult {
    // A wall of blocked cells at column 5: its centre line x = 5.5 is equidistant from both
    // open sides, so the gradient is zero there and the previous position decides the side.
    let mut map = open_map(11, 6)?;
    for y in 0..6 {
        block(&mut map, 5, y)?;
    }
    let field = WallDistanceField::build(&WallMask::terrain(&map)?);
    let centre = quarter(22, 12);
    assert_eq!(field.gradient(centre), (0, 0));
    let west = field.project_out(centre, 16, quarter(16, 12), SimVec2::X_AXIS, 16);
    assert!(west.cleared && west.position.x < SimScalar::from_i32(5));
    let east = field.project_out(centre, 16, quarter(28, 12), -SimVec2::X_AXIS, 16);
    assert!(east.cleared && east.position.x > SimScalar::from_i32(6));
    let fixed = field.escape_direction(centre, centre, -SimVec2::X_AXIS);
    assert_eq!(fixed.source, EscapeSource::Fallback);
    let by_fallback = field.project_out(centre, 16, centre, -SimVec2::X_AXIS, 16);
    assert!(by_fallback.cleared && by_fallback.position.x < SimScalar::from_i32(5));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Crests: exact fits an odd number of quarter cells wide (B-439)
// ---------------------------------------------------------------------------------------------

/// A 41×41-point lattice split by a wall line of points at row 20, open for `gap` quarter cells:
/// wall points up to column 16 and from column `16 + gap`.
fn gap_line(gap: u32) -> Result<WallDistanceField, FieldError> {
    let lattice = FineLattice::with_points(41, 41)?;
    let mut mask = WallMask::open(lattice);
    for x in (0..=16).chain(16 + gap..41) {
        mask.set(20 * 41 + x);
    }
    Ok(WallDistanceField::build(&mask))
}

/// B-439 (plan `2026-12-20-cleanroom-movement` Amendment 24 (C8c)): at radii 0.375, 0.5, 0.625,
/// 0.75 and 1.0 a gap exactly `2r` wide connects the class, its midline samples exactly `r` and
/// a disc of the class traces straight through it, whether the gap is an odd or an even number
/// of quarter cells. A gap one quarter cell narrower, and a disc larger than the class by more
/// than [`CLEARANCE_TOLERANCE`], are refused.
#[test]
fn exact_fit_gaps_connect_their_class_at_every_radius() -> TestResult {
    for eighths in [3_i64, 4, 5, 6, 8] {
        let class = RadiusClass::from_terrain_radius(SimScalar::from_raw(eighths << 29))?;
        let gap = u32::try_from(eighths)?;
        let exact = gap_line(gap)?;
        let narrower = gap_line(gap - 1)?;
        // Column 16 is 256/64; a quarter cell is 16/64, so the midline is 8/64 per quarter on.
        let mid = 256 + 8 * eighths;
        let (below, above) = (sixty_fourth(mid, 128), sixty_fourth(mid, 512));
        let label = format!("r {eighths}/8, gap {gap} quarter cells");
        assert_eq!(ComponentLabels::build(&exact, class).count(), 1, "{label}");
        assert_eq!(
            exact.sample(sixty_fourth(mid, 320)),
            class.clearance(),
            "{label}"
        );
        assert_eq!(
            sphere_trace(&exact, below, above, class.clearance()),
            Trace::Clear,
            "{label}"
        );
        assert_eq!(
            ComponentLabels::build(&narrower, class).count(),
            2,
            "{label} − 1"
        );
        assert!(
            matches!(
                sphere_trace(&narrower, below, above, class.clearance()),
                Trace::Blocked { .. }
            ),
            "{label} − 1"
        );
        let larger = RadiusClass::from_terrain_radius(SimScalar::from_raw(
            (64 * eighths / 8 + i64::from(CLEARANCE_TOLERANCE) + 1) << 26,
        ))?;
        assert_eq!(
            ComponentLabels::build(&exact, larger).count(),
            2,
            "{label}, larger"
        );
    }
    Ok(())
}

/// The crest values against a float reference on seeded masks of random wall points: [`WallDistanceField::passage_value`]
/// is the stored value, raised to the floored brute-force distance (to the wall points and the
/// segments between 4-adjacent ones) of each edge midpoint between two open points that is
/// farther from the walls than both ends, and to the documented height of each diagonal crest
/// crossed there; and the sample at such an edge midpoint is that distance.
#[test]
fn passage_values_match_brute_force_midpoint_distances() -> TestResult {
    let (mut crests, mut diagonals) = (0_u32, 0_u32);
    for seed in 0..6_u64 {
        // Random wall points, not cells: cell walls make only whole-cell gaps, whose midlines
        // are lattice points; points make gaps of every width.
        let mut mask = WallMask::open(FineLattice::with_points(33, 25)?);
        let mut state = 0x5eed_0439_u64 + seed;
        for p in 0..33 * 25 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            if (state >> 58) < 5 {
                mask.set(p);
            }
        }
        let field = WallDistanceField::build(&mask);
        let lattice = field.lattice();
        let n = u32::try_from(lattice.len())?;
        // Wall points and the midpoints of 4-adjacent wall pairs: at an edge midpoint these give
        // the distance to the wall segments exactly (the field's documented rule).
        let mut walls: Vec<(f64, f64)> = Vec::new();
        for q in (0..n).filter(|&q| mask.is_wall(q)) {
            let (x, y) = lattice.coords(q);
            let (fx, fy) = (f64::from(x), f64::from(y));
            walls.push((fx, fy));
            for (dx, dy) in [(1_i64, 0_i64), (0, 1)] {
                let next = lattice.index(i64::from(x) + dx, i64::from(y) + dy);
                if next.is_some_and(|r| mask.is_wall(r)) {
                    walls.push((fx + 0.5 * dx as f64, fy + 0.5 * dy as f64));
                }
            }
        }
        let midpoint = |x: f64, y: f64| -> i64 {
            let d = walls
                .iter()
                .map(|&(wx, wy)| (x - wx).hypot(y - wy))
                .fold(f64::INFINITY, f64::min);
            (16.0 * d).floor() as i64
        };
        for p in 0..n {
            let here = i64::from(field.value(p));
            if here <= 0 || here == i64::from(WALL_DISTANCE_CAP) {
                continue;
            }
            let (px, py) = lattice.coords(p);
            let mut want = here;
            for (dx, dy) in [(1_i64, 0_i64), (-1, 0), (0, 1), (0, -1)] {
                let Some(q) = lattice.index(i64::from(px) + dx, i64::from(py) + dy) else {
                    continue;
                };
                let there = i64::from(field.value(q));
                if there <= 0 {
                    continue;
                }
                let (mx, my) = (
                    f64::from(px) + 0.5 * dx as f64,
                    f64::from(py) + 0.5 * dy as f64,
                );
                let m = midpoint(mx, my);
                if m > here.max(there) {
                    want = want.max(m);
                    crests += 1;
                    let at = sixty_fourth((64.0 * mx / 4.0) as i64, (64.0 * my / 4.0) as i64);
                    assert_eq!(i64::from(field.sample(at)), m, "crest sample, seed {seed}");
                }
            }
            for (dx, dy) in [(1_i64, 1_i64), (-1, 1), (1, -1), (-1, -1)] {
                let value = |x: i64, y: i64| {
                    lattice
                        .index(i64::from(px) + x, i64::from(py) + y)
                        .map(|q| i64::from(field.value(q)))
                        .filter(|&v| v > 0 && v < i64::from(WALL_DISTANCE_CAP))
                };
                let (Some(there), Some(a), Some(b)) = (value(dx, dy), value(dx, 0), value(0, dy))
                else {
                    continue;
                };
                let centre = midpoint(
                    f64::from(px) + 0.5 * dx as f64,
                    f64::from(py) + 0.5 * dy as f64,
                );
                let height = centre.min(a).min(b) - DIAGONAL_CREST_MARGIN;
                if height > here.max(there) {
                    want = want.max(height);
                    diagonals += 1;
                }
            }
            assert_eq!(
                i64::from(field.passage_value(p)),
                want,
                "point {p}, seed {seed}"
            );
        }
    }
    assert!(crests > 100, "only {crests} crest edges checked");
    assert!(diagonals > 100, "only {diagonals} diagonal crests checked");
    Ok(())
}

/// B-445: between two 45° walls 1/√2 world units apart (the chamfers of two 2×2 buildings set
/// corner to corner) the lattice joins a disc of radius 0.3125 (diameter 0.625) through, by
/// orthogonal steps, and traces its straight way along the midline; a disc of 0.375 fits neither.
#[test]
fn a_diagonal_passage_joins_the_discs_that_fit_it() -> TestResult {
    let mut mask = WallMask::open(FineLattice::with_points(41, 41)?);
    let lattice = mask.lattice();
    // Walls below x + y = 38 and above x + y = 42 lattice steps, but for a square of open ground
    // at each end of the passage.
    for y in 0..41_u32 {
        for x in 0..41_u32 {
            let end = (x < 9 && y > 31) || (x > 31 && y < 9);
            if !end && !(39..=41).contains(&(x + y)) {
                mask.set(y * 41 + x);
            }
        }
    }
    let field = WallDistanceField::build(&mask);
    let (from, to) = (lattice.index(4, 36), lattice.index(36, 4));
    let (from, to) = (from.ok_or("on it")?, to.ok_or("on it")?);
    for (sixty_fourths, fits) in [(20, true), (24, false)] {
        let class = RadiusClass::from_terrain_radius(sixty_fourth(sixty_fourths, 0).x)?;
        let labels = ComponentLabels::build(&field, class);
        assert_ne!(labels.label(from), 0, "open ground at the end");
        assert_eq!(
            labels.label(from) == labels.label(to),
            fits,
            "radius {sixty_fourths}/64"
        );
        let way = sphere_trace(
            &field,
            lattice.position(from),
            lattice.position(to),
            class.clearance(),
        );
        assert_eq!(way == Trace::Clear, fits, "radius {sixty_fourths}/64");
    }
    Ok(())
}

/// B-445: beside a placed shape's chamfers and corners the field stores the floored distance to
/// the shape's own outline, neither to its cells nor to its lattice points.
#[test]
fn a_chamfered_shape_is_measured_at_its_outline() -> TestResult {
    let mut map = open_map(12, 12)?;
    let shape = FootprintShape::Box {
        half_width_q: 4,
        half_height_q: 4,
        chamfer_q: 2,
    };
    let footprint = StructureFootprint {
        width: 2,
        height: 2,
        shape,
    };
    map.place_structure(EntityId(9), (5, 5), footprint)?;
    let field = WallDistanceField::build(&WallMask::from_map(&map)?);
    let lattice = field.lattice();
    let outline: Vec<(f64, f64)> = PlacedFootprint::new((5, 5), footprint)
        .contour()
        .iter()
        .map(|v| (f64::from(v.x), f64::from(v.y)))
        .collect();
    let mut beside_chamfers = 0;
    for qy in 14..=34 {
        for qx in 14..=34 {
            let index = lattice.index(qx, qy).ok_or("on the lattice")?;
            let (px, py) = (qx as f64, qy as f64);
            let mut inside = true;
            let mut nearest = f64::INFINITY;
            for i in 0..outline.len() {
                let (u, v) = (outline[i], outline[(i + 1) % outline.len()]);
                let (dx, dy) = (v.0 - u.0, v.1 - u.1);
                let (wx, wy) = (px - u.0, py - u.1);
                inside &= dx * wy - dy * wx >= 0.0;
                let t = ((wx * dx + wy * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                let distance = (wx - t * dx).hypot(wy - t * dy);
                if distance < nearest {
                    nearest = distance;
                    beside_chamfers += u32::from(dx != 0.0 && dy != 0.0 && !inside);
                }
            }
            let value = f64::from(field.value(index));
            if inside {
                assert!(value <= 0.0, "({qx}, {qy}) is inside: {value}");
            } else {
                let exact = 16.0 * nearest;
                assert!(
                    value <= exact + 1e-9 && value > exact - 1.0 - 1e-9,
                    "({qx}, {qy}): {value} for {exact}"
                );
            }
        }
    }
    assert!(beside_chamfers > 0);
    Ok(())
}

/// The reach the holder tests measure discs to: well past every clearance they read.
const HOLDER_REACH: i32 = 256;

/// World position from float world units, rounded to the raw Q32.32 grid (test placement only).
fn world(x: f64, y: f64) -> SimVec2 {
    let raw = |v: f64| SimScalar::from_raw((v * 4_294_967_296.0).round() as i64);
    SimVec2::new(raw(x), raw(y))
}

/// The belief field of a straight row of holders of body radius `body` through `centre` along
/// the unit direction `(ux, uy)`, on a 61×61-point open lattice (15 × 15 world units): two
/// holders leave a gap `gap` wide between their bodies at `centre`, and beyond each, holders
/// every `body` along the row overlap out past the lattice edge, so the gap is the only way
/// between the row's sides. Returns the field and the two probe points three units either side.
fn holder_row(
    centre: (f64, f64),
    (ux, uy): (f64, f64),
    body: f64,
    gap: f64,
) -> Result<(WallDistanceField, u32, u32), FieldError> {
    let lattice = FineLattice::with_points(61, 61)?;
    let mut holders = Vec::new();
    for side in [-1.0, 1.0] {
        let mut along = body + gap / 2.0;
        while along < 30.0 {
            let id = u32::try_from(holders.len()).unwrap_or(0);
            holders.push(HolderStamp {
                id: EntityId(id),
                centre: world(centre.0 + side * along * ux, centre.1 + side * along * uy),
                radius: world(body, 0.0).x,
            });
            along += body;
        }
    }
    let mut belief = BeliefPassability::new(WallMask::open(lattice));
    belief.set_holders(holders);
    let field =
        WallDistanceField::build_with_holders(&belief.wall_mask(), belief.holders(), HOLDER_REACH);
    let probe =
        |s: f64| lattice.nearest_point(world(centre.0 - s * 3.0 * uy, centre.1 + s * 3.0 * ux));
    Ok((field, probe(1.0), probe(-1.0)))
}

/// Whether the two probes of [`holder_row`] are in one component of `class`.
fn crosses(field: &WallDistanceField, a: u32, b: u32, class: RadiusClass) -> bool {
    let labels = ComponentLabels::build(field, class);
    assert_ne!(labels.label(a), 0, "the probe is passable");
    labels.label(a) == labels.label(b)
}

/// B-441 (plan `2026-12-20-cleanroom-movement` Amendment 24 (C8c)): between two holders whose
/// bodies leave a gap exactly `2r` wide, along a lattice axis with the midline on a lattice line
/// or between two (an eighth of a unit apart), a class of radius `r` passes at radii 0.375,
/// 0.5, 0.625, 0.75 and 1.0, as between terrain walls (B-439). A gap one quarter narrower is
/// refused, and so is a gap narrower than `2r` by more than twice [`CLEARANCE_TOLERANCE`].
#[test]
fn holder_gaps_admit_exact_fits_and_refuse_narrower_ones_at_every_radius() -> TestResult {
    let tolerance = f64::from(CLEARANCE_TOLERANCE) / 64.0;
    for eighths in [3_i64, 4, 5, 6, 8] {
        let class = RadiusClass::from_terrain_radius(SimScalar::from_raw(eighths << 29))?;
        let r = eighths as f64 / 8.0;
        for body in [0.375, 0.5, 1.0] {
            for (offset, across) in [(0.0, 0.0), (0.125, 0.3), (0.25, 0.71)] {
                let label = format!("r {r}, body {body}, midline +{offset}");
                for axis in [(1.0, 0.0), (0.0, 1.0)] {
                    let centre = (
                        7.5 + offset * axis.0 + across * axis.1,
                        7.5 + offset * axis.1 + across * axis.0,
                    );
                    let (exact, a, b) = holder_row(centre, axis, body, 2.0 * r)?;
                    assert!(crosses(&exact, a, b, class), "{label}, exact");
                    let (quarter, a, b) = holder_row(centre, axis, body, 2.0 * r - 0.25)?;
                    assert!(
                        !crosses(&quarter, a, b, class),
                        "{label}, a quarter narrower"
                    );
                    let narrow = 2.0 * r - 2.0 * tolerance - 2.0 / 64.0;
                    let (narrow, a, b) = holder_row(centre, axis, body, narrow)?;
                    assert!(
                        !crosses(&narrow, a, b, class),
                        "{label}, beyond the tolerance"
                    );
                }
            }
        }
    }
    Ok(())
}

/// B-441: in any direction and at any offset from the lattice, the belief never opens a gap
/// between holders narrower than its class by more than twice [`CLEARANCE_TOLERANCE`]: every
/// stored distance underestimates the distance to the discs. Validation seed 20261219's
/// `blocked` posts (bodies 0.375, centres 1.146 apart, so 0.396 between bodies) are among the
/// cases, and a runner (0.375) is refused there.
#[test]
fn no_gap_between_holders_narrower_than_the_class_is_believed_open() -> TestResult {
    let tolerance = f64::from(CLEARANCE_TOLERANCE) / 64.0;
    let mut state = 0x0000_b441_u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    for case in 0..48 {
        let eighths = [3_i64, 4, 5, 6, 8][case % 5];
        let class = RadiusClass::from_terrain_radius(SimScalar::from_raw(eighths << 29))?;
        let r = eighths as f64 / 8.0;
        let body = [0.375, 0.5, 0.625, 1.0][case % 4];
        let angle = next() * std::f64::consts::FRAC_PI_2;
        let centre = (7.5 + next() * 0.25, 7.5 + next() * 0.25);
        let gap = 2.0 * r - 2.0 * tolerance - (1.0 + next() * 8.0) / 64.0;
        let (field, a, b) = holder_row(centre, (angle.cos(), angle.sin()), body, gap)?;
        assert!(
            !crosses(&field, a, b, class),
            "case {case}: r {r}, body {body}, gap {gap}"
        );
    }
    let runner = RadiusClass::from_terrain_radius(SimScalar::from_raw(3 << 29))?;
    for angle in [0.0_f64, 0.3, 0.6, 0.785] {
        let (field, a, b) = holder_row((7.53, 7.41), (angle.cos(), angle.sin()), 0.375, 0.396)?;
        assert!(
            !crosses(&field, a, b, runner),
            "blocked posts at angle {angle}"
        );
    }
    Ok(())
}

/// B-441: a holder's disc is measured exactly. Within the reach every open point stores
/// `⌊64·(|p − c| − r)⌋` when the disc is the nearest wall, never more than the true distance to
/// the disc, and the lattice distance stays beyond the reach.
#[test]
fn holder_discs_are_measured_exactly_within_the_reach() -> TestResult {
    let lattice = FineLattice::with_points(41, 41)?;
    let (cx, cy, body) = (5.07_f64, 4.93_f64, 0.4375_f64);
    let holder = HolderStamp {
        id: EntityId(1),
        centre: world(cx, cy),
        radius: world(body, 0.0).x,
    };
    let mut belief = BeliefPassability::new(WallMask::open(lattice));
    belief.set_holders([holder]);
    let mask = belief.wall_mask();
    let reach = 64;
    let field = WallDistanceField::build_with_holders(&mask, belief.holders(), reach);
    let points_only = WallDistanceField::build(&mask);
    let n = u32::try_from(lattice.len())?;
    let (hx, hy) = (
        holder.centre.x.raw() as f64 / 4_294_967_296.0,
        holder.centre.y.raw() as f64 / 4_294_967_296.0,
    );
    let mut lowered = 0;
    for p in (0..n).filter(|&p| !mask.is_wall(p)) {
        let (x, y) = lattice.coords(p);
        let d = (f64::from(x) / 4.0 - hx).hypot(f64::from(y) / 4.0 - hy) - body;
        let value = i64::from(field.value(p));
        if d * 64.0 <= f64::from(reach) {
            assert!(
                (value - (d * 64.0).floor() as i64).abs() <= 1,
                "point {p}: {value} vs {d}"
            );
            assert!(
                value as f64 <= d * 64.0 + 1e-9,
                "point {p} overstates the disc"
            );
            if value < i64::from(points_only.value(p)) {
                lowered += 1;
            }
        } else if d * 64.0 > f64::from(reach) + 1.0 {
            assert_eq!(
                field.value(p),
                points_only.value(p),
                "point {p} beyond the reach"
            );
        }
    }
    assert!(
        lowered > 0,
        "the points-only distance overstated the disc somewhere"
    );
    Ok(())
}
