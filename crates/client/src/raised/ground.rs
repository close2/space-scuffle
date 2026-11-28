//! Smooth terrain ground height (`body_ground`) over a raised unit's glide radius.
//!
//! # Responsibility
//! Computes [`body_ground`], the smooth-kernel weighted average of [`SimMap::terrain_altitude_at`]
//! over a fixed 25-sample pattern within `glide_radius` of `(x, y)` (plan
//! `2026-11-28-raised-bubble-mist-pillar` D-5).
//!
//! # How it fits
//! Called once per tick per raised unit during the snapshot lift pass
//! ([`super::lift::lift_raised_records`]), never per frame. Across a cliff edge, the bubble rises
//! and descends along an S-ramp spanning `±glide_radius` while `ground_z` keeps the true terrain
//! beneath the centre for the pillar foot, shadows and ground effects.
//!
//! # Invariants
//! - Zero heap allocations: the 25-point unit-disc pattern and normalized weights live in a
//!   `const` table.
//! - Exact on flat terrain and linear planes (within `f32` rounding) because every ring is
//!   centrosymmetric.
//! - Sample coordinates are clamped inside `[0, width) × [0, height)` so a raised unit near a
//!   map boundary reads the border cell rather than dropping toward zero outside the map.

use sim_map::SimMap;
use sim_types::{SimScalar, SimVec2};

/// Number of samples in the fixed smooth-kernel pattern (centre + three 8-point rings).
const SAMPLE_COUNT: usize = 25;

/// `cos(pi / 4) = sin(pi / 4) = 1 / sqrt(2)`.
const C45: f32 = core::f32::consts::FRAC_1_SQRT_2;
/// `cos(pi / 8) = sqrt((1 + 1/sqrt(2)) / 2)`.
const C22: f32 = 0.923_879_5;
/// `sin(pi / 8) = sqrt((1 - 1/sqrt(2)) / 2)`.
const S22: f32 = 0.382_683_43;

const R1: f32 = 1.0 / 3.0;
const R2: f32 = 2.0 / 3.0;
const R3: f32 = 1.0;

// Unnormalized weights w(r) = (1 - r^2)^2:
// center: 1.0 = 81/81; ring 1 (r=1/3): (8/9)^2 = 64/81; ring 2 (r=2/3): (5/9)^2 = 25/81;
// ring 3 (r=1): 0. Total = (81 + 8*64 + 8*25) / 81 = 793 / 81.
const TOTAL_WEIGHT: f32 = 793.0;
const W0: f32 = 81.0 / TOTAL_WEIGHT;
const W1: f32 = 64.0 / TOTAL_WEIGHT;
const W2: f32 = 25.0 / TOTAL_WEIGHT;
const W3: f32 = 0.0;

/// Fixed 25-point unit-disc sampling kernel `(ox, oy, normalized_weight)`:
/// centre plus three 8-point rings at radii `{1/3, 2/3, 1}` with weights `w(d) = (1 - (d/R)^2)^2`.
/// Ring 1 is staggered by `pi / 8` to preserve 4-fold mirror symmetry while halving the largest
/// single-step jump when crossing an axis-aligned grid cliff.
const KERNEL: [(f32, f32, f32); SAMPLE_COUNT] = [
    // Centre
    (0.0, 0.0, W0),
    // Ring 1: radius 1/3, angles (k * pi/4 + pi/8)
    (R1 * C22, R1 * S22, W1),
    (R1 * S22, R1 * C22, W1),
    (-R1 * S22, R1 * C22, W1),
    (-R1 * C22, R1 * S22, W1),
    (-R1 * C22, -R1 * S22, W1),
    (-R1 * S22, -R1 * C22, W1),
    (R1 * S22, -R1 * C22, W1),
    (R1 * C22, -R1 * S22, W1),
    // Ring 2: radius 2/3, angles (k * pi/4)
    (R2, 0.0, W2),
    (R2 * C45, R2 * C45, W2),
    (0.0, R2, W2),
    (-R2 * C45, R2 * C45, W2),
    (-R2, 0.0, W2),
    (-R2 * C45, -R2 * C45, W2),
    (0.0, -R2, W2),
    (R2 * C45, -R2 * C45, W2),
    // Ring 3: radius 1, boundary of support where w(R) = 0
    (R3 * C22, R3 * S22, W3),
    (R3 * S22, R3 * C22, W3),
    (-R3 * S22, R3 * C22, W3),
    (-R3 * C22, R3 * S22, W3),
    (-R3 * C22, -R3 * S22, W3),
    (-R3 * S22, -R3 * C22, W3),
    (R3 * S22, -R3 * C22, W3),
    (R3 * C22, -R3 * S22, W3),
];

/// Converts `(x, y)` clamped inside `map`'s `[0, width) × [0, height)` bounds into a [`SimVec2`].
pub(crate) fn clamped_sim_pos(map: &SimMap, x: f32, y: f32) -> SimVec2 {
    let max_x = (f32::from(u16::try_from(map.width()).unwrap_or(u16::MAX)) - 1e-3).max(0.0);
    let max_y = (f32::from(u16::try_from(map.height()).unwrap_or(u16::MAX)) - 1e-3).max(0.0);
    let sx = if x.is_finite() {
        x.clamp(0.0, max_x)
    } else {
        0.0
    };
    let sy = if y.is_finite() {
        y.clamp(0.0, max_y)
    } else {
        0.0
    };
    SimVec2::new(SimScalar::from_num(sx), SimScalar::from_num(sy))
}

/// Computes the smooth-kernel average of `map`'s terrain altitude over `glide_radius` around
/// `(x, y)`, in world units (plan `2026-11-28-raised-bubble-mist-pillar` D-5).
// PERFORMANCE RATIONALE:
// Why: The body must glide over cliffs on a wide ramp; a per-frame filter over the height field
//      would repeat the same work 2-6 times per tick.
// What: A fixed 25-sample kernel (`w(d) = (1 - (d/R)^2)^2` over `glide_radius * {1/3, 2/3, 1}`
//       plus centre), evaluated per tick per raised record with no allocation (a const pattern
//       array).
// Trade-off: The ramp is piecewise-smooth rather than analytic; 25 fixed-point lookups × at most
//       66 raised units (two players at the 200 supply cap, 6 supply each) per tick is negligible.
#[must_use]
pub fn body_ground(map: &SimMap, x: f32, y: f32, glide_radius: f32) -> f32 {
    if !glide_radius.is_finite() || glide_radius <= 0.0 {
        return map.terrain_altitude_at(clamped_sim_pos(map, x, y));
    }
    let mut sum = 0.0_f32;
    for &(ox, oy, weight) in &KERNEL {
        if weight == 0.0 {
            continue;
        }
        let pos = clamped_sim_pos(map, x + ox * glide_radius, y + oy * glide_radius);
        sum += weight * map.terrain_altitude_at(pos);
    }
    sum
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::cast_precision_loss)]
mod tests {
    use super::*;
    use sim_map::{CliffLevel, GameMap, MapCell, RampDir};

    const GLIDE_RADIUS: f32 = 1.6;

    #[test]
    fn kernel_weights_and_moments_match_analytic_formula() {
        let mut weight_sum = 0.0_f32;
        let mut mx = 0.0_f32;
        let mut my = 0.0_f32;
        for &(ox, oy, w) in &KERNEL {
            let r = ox.hypot(oy);
            let expected_unnorm = (1.0 - r * r).powi(2);
            let expected = expected_unnorm / (TOTAL_WEIGHT / 81.0);
            assert!(
                (w - expected).abs() < 1e-5,
                "weight mismatch at ({ox}, {oy}): {w} vs {expected}"
            );
            weight_sum += w;
            mx += w * ox;
            my += w * oy;
        }
        assert!((weight_sum - 1.0).abs() < 1e-6);
        assert!(mx.abs() < 1e-6, "non-zero x moment {mx}");
        assert!(my.abs() < 1e-6, "non-zero y moment {my}");
    }

    #[test]
    fn u2_flat_terrain_equals_level_everywhere_including_border() {
        for level in [CliffLevel(0), CliffLevel(1), CliffLevel(2)] {
            let map = GameMap::new(16, 16, MapCell::default_ground(level)).expect("flat map");
            let expected = level.height_f32();
            for (x, y) in [(8.0, 8.0), (0.2, 0.2), (15.8, 15.8)] {
                let got = body_ground(&map, x, y, GLIDE_RADIUS);
                assert!(
                    (got - expected).abs() < 1e-5,
                    "level {level:?} at ({x}, {y}): got {got}, expected {expected}"
                );
            }
        }
    }

    #[test]
    fn u2_plane_ramp_is_exact_within_linear_region() {
        // Build a 16x16 map with a 1-cell ramp at x = 8 (east ramp from level 0 to level 1)
        // and use a glide radius that stays inside the linear ramp cell around (8.5, 8.5).
        let mut cells = vec![MapCell::default_ground(CliffLevel(0)); 16 * 16];
        for y in 0..16 {
            for x in 9..16 {
                cells[y * 16 + x] = MapCell::default_ground(CliffLevel(1));
            }
            cells[y * 16 + 8] = MapCell {
                ramp: Some(RampDir::East),
                ..MapCell::default_ground(CliffLevel(0))
            };
        }
        let map = GameMap::from_cells(16, 16, cells, Vec::new(), Vec::new()).expect("ramp map");
        let small_glide = 0.35_f32;
        for dx in [-0.1_f32, 0.0, 0.1] {
            let x = 8.5 + dx;
            let y = 8.5;
            let exact = map.terrain_altitude_at(SimVec2::new(
                SimScalar::from_num(x),
                SimScalar::from_num(y),
            ));
            let got = body_ground(&map, x, y, small_glide);
            assert!(
                (got - exact).abs() < 1e-3,
                "plane ramp at ({x}, {y}): got {got}, exact {exact}"
            );
        }
    }

    #[test]
    fn u2_straight_cliff_is_monotone_symmetric_bounded_and_matches_levels_outside_glide() {
        let mut cells = vec![MapCell::default_ground(CliffLevel(0)); 24 * 24];
        for y in 0..24 {
            for x in 12..24 {
                cells[y * 24 + x] = MapCell::default_ground(CliffLevel(1));
            }
        }
        let map = GameMap::from_cells(24, 24, cells, Vec::new(), Vec::new()).expect("cliff map");
        let edge = 12.0_f32;
        let low = CliffLevel(0).height_f32();
        let high = CliffLevel(1).height_f32();
        let y = 12.5_f32;

        // Beyond ±glide_radius: within 1e-4 of each level.
        for offset in [GLIDE_RADIUS, GLIDE_RADIUS + 0.5, GLIDE_RADIUS + 2.0] {
            let left = body_ground(&map, edge - offset, y, GLIDE_RADIUS);
            let right = body_ground(&map, edge + offset, y, GLIDE_RADIUS);
            assert!(
                (left - low).abs() < 1e-4,
                "left of edge by {offset}: got {left}, expected {low}"
            );
            assert!(
                (right - high).abs() < 1e-4,
                "right of edge by {offset}: got {right}, expected {high}"
            );
        }

        // Monotone and bounded finite differences across the edge.
        let step = 0.05_f32;
        let mut prev = body_ground(&map, edge - 3.0, y, GLIDE_RADIUS);
        let mut max_jump = 0.0_f32;
        for i in 1..=120 {
            let x = (edge - 3.0) + (i as f32) * step;
            let cur = body_ground(&map, x, y, GLIDE_RADIUS);
            assert!(
                cur + 1e-6 >= prev,
                "not monotone at x={x}: prev={prev}, cur={cur}"
            );
            max_jump = max_jump.max((cur - prev).abs());
            prev = cur;
        }
        // Raw terrain jumps by full cliff height (3.0); smooth kernel steps are bounded well below.
        assert!(
            max_jump <= 0.25 * (high - low),
            "finite-difference jump {max_jump} exceeded quarter cliff height"
        );

        // Symmetric about the edge (away from exact sample tie points).
        for dx in [0.05_f32, 0.17, 0.43, 0.77, 1.15, 1.55] {
            let a = body_ground(&map, edge - dx, y, GLIDE_RADIUS);
            let b = body_ground(&map, edge + dx, y, GLIDE_RADIUS);
            assert!(
                ((a + b) - (low + high)).abs() < 1e-4,
                "asymmetric at dx={dx}: {a} + {b} != {}",
                low + high
            );
        }
    }
}
