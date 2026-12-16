//! CPU mirrors of the terrain shader's anti-tiling functions (plan `2026-12-16-map-look` D-1,
//! D-2, D-3, D-5, D-6), so their properties are unit-tested on the CPU.
//!
//! # Responsibility
//! `assets/shaders/terrain.wgsl` decides, per ground fragment, which texture module a lattice
//! layer shows, which two ground layers are sampled and how they blend by height, how much of
//! the far-scale tap a natural layer takes, which two cliff projections are sampled with which
//! weights, and which wall-segment offsets a cliff tap uses. Each of those decisions is a pure
//! function of a few numbers, mirrored here one to one in `f32`, so tests can prove what the
//! plan claims: a lattice switch always lands on a seam, the mip level does not jump at a
//! switch, the cap keeps the two heaviest layers, the weights are continuous, and so on.
//!
//! # How it fits
//! Nothing in the renderer calls these functions: the GPU runs the WGSL. The tests below read
//! the WGSL's constants back from the shader source and compare them with this module's, so the
//! mirror cannot drift silently from the shader it describes.
//!
//! # Units and coordinate spaces
//! - `uv` is in texture periods (1.0 = one repetition of the texture).
//! - Heights and weights are in `[0, 1]`.
//! - Wall coordinates are in world units along the wall.

use super::mesher::pcg2d;
use bevy::math::{Vec2, Vec3};

/// D-3: the far tap's frequency as a fraction of the base frequency.
pub const FAR_SCALE: f32 = 0.25;
/// D-3: cosine of the far tap's 37° rotation.
pub const FAR_ROTATION_COS: f32 = 0.798_635_5;
/// D-3: sine of the far tap's 37° rotation.
pub const FAR_ROTATION_SIN: f32 = 0.601_815;
/// D-3: the footprint is 1 when one base texture period spans this many pixels.
pub const FAR_PERIOD_PIXELS: f32 = 80.0;
/// D-3: the footprint where the far tap starts to mix in.
pub const FAR_MIX_START: f32 = 0.35;
/// D-3: the footprint where the far tap reaches its full share.
pub const FAR_MIX_END: f32 = 1.0;
/// D-3: the far tap's full share of a natural layer's albedo.
pub const FAR_MIX_MAX: f32 = 0.6;
/// D-2: a splat weight below this samples no layer.
pub const GROUND_WEIGHT_EPSILON: f32 = 0.01;
/// D-6: length of a wall segment with its own texture offset, in world units.
pub const CLIFF_SEGMENT_UNITS: f32 = 3.0;
/// D-6: width of the band, centred on a segment boundary, where two offsets blend.
pub const CLIFF_SEGMENT_BAND_UNITS: f32 = 0.5;
/// D-6: `|n|` of each axis when all three are equal (`1/√3`), where biplanar weights start.
pub const BIPLANAR_DROPOUT: f32 = 0.577_350_27;
/// D-6: the exponent that sharpens biplanar weights (the triplanar's `|n|^4`).
pub const BIPLANAR_SHARPNESS: f32 = 4.0;

/// The shader's `hash2`: two values in `[0, 1]` from an integer lattice point.
#[must_use]
#[expect(
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the shader bitcasts the signed lattice point and converts the hash to f32 alike"
)]
pub fn hash2(x: i32, y: i32) -> Vec2 {
    let (hx, hy) = pcg2d((x as u32, y as u32));
    Vec2::new(hx as f32, hy as f32) / 4_294_967_295.0
}

/// GLSL/WGSL `smoothstep`.
#[must_use]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// D-1: the texture coordinate a lattice layer with `cells` modules per period samples for the
/// world coordinate `uv`: the module of `floor(uv · cells)` is replaced by the texture module its
/// hash picks, keeping the position within the module.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "module indices of a map are far below 2^24"
)]
pub fn lattice_uv(uv: Vec2, cells: u32) -> Vec2 {
    let n = cells as f32;
    let module = (uv * n).floor();
    let pick = (hash2(module.x as i32, module.y as i32) * n)
        .floor()
        .min(Vec2::splat(n - 1.0));
    (pick + fract_gl(uv * n)) / n
}

/// D-2: the two ground layers a fragment samples and their renormalised weights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TwoLayers {
    /// Texture-array layer indices (0 grass, 1 metal plate, 2 dirt), in ascending order.
    pub layers: [usize; 2],
    /// Their weights, summing to 1 (or both 0 when every weight is 0).
    pub weights: [f32; 2],
}

/// D-2: keeps the two largest of the three splat weights `w` and renormalises them; the
/// smallest is dropped (on a tie, the lowest index).
#[must_use]
pub fn two_layer_cap(w: [f32; 3]) -> TwoLayers {
    let (layers, kept) = if w[0] <= w[1] && w[0] <= w[2] {
        ([1, 2], [w[1], w[2]])
    } else if w[1] <= w[2] {
        ([0, 2], [w[0], w[2]])
    } else {
        ([0, 1], [w[0], w[1]])
    };
    let sum = (kept[0] + kept[1]).max(1e-5);
    TwoLayers {
        layers,
        weights: [kept[0] / sum, kept[1] / sum],
    }
}

/// D-5: height blending of two layers. Each active layer's `height + weight` is compared with
/// the highest; a layer contributes where it lies within `depth` of it. Inactive layers
/// contribute nothing. The result sums to 1 whenever a layer is active.
#[must_use]
pub fn height_blend(
    heights: [f32; 2],
    weights: [f32; 2],
    active: [bool; 2],
    depth: f32,
) -> [f32; 2] {
    let h = [heights[0] + weights[0], heights[1] + weights[1]];
    let top = (0..2)
        .filter(|&i| active[i])
        .map(|i| h[i])
        .fold(-1e9_f32, f32::max);
    let mut blended = [0.0; 2];
    for i in 0..2 {
        if active[i] {
            blended[i] = (h[i] - (top - depth)).max(0.0);
        }
    }
    let sum = (blended[0] + blended[1]).max(1e-5);
    [blended[0] / sum, blended[1] / sum]
}

/// D-3: the far tap's share of a natural layer's albedo at `footprint` (base texture periods per
/// pixel times [`FAR_PERIOD_PIXELS`]).
#[must_use]
pub fn far_mix(footprint: f32) -> f32 {
    FAR_MIX_MAX * smoothstep(FAR_MIX_START, FAR_MIX_END, footprint)
}

/// D-6: the two cliff projections sampled and their weights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiplanarAxes {
    /// Axis with the largest `|n|` component (0 x, 1 y, 2 z).
    pub major: usize,
    /// Axis with the middle `|n|` component.
    pub median: usize,
    /// Weights of the major and median projections, summing to 1.
    pub weights: [f32; 2],
}

/// D-6: the biplanar axes and weights of the geometric normal `n` (Quilez 2020).
#[must_use]
pub fn biplanar_weights(n: Vec3) -> BiplanarAxes {
    let a = n.abs().to_array();
    let mut major = 0;
    let mut minor = 0;
    for axis in 1..3 {
        if a[axis] > a[major] {
            major = axis;
        }
        if a[axis] < a[minor] {
            minor = axis;
        }
    }
    if major == minor {
        minor = (major + 1) % 3;
    }
    let median = 3 - major - minor;
    let remap = |v: f32| {
        ((v - BIPLANAR_DROPOUT) / (1.0 - BIPLANAR_DROPOUT))
            .clamp(0.0, 1.0)
            .powf(BIPLANAR_SHARPNESS)
    };
    let (wm, wd) = (remap(a[major]), remap(a[median]));
    let sum = (wm + wd).max(1e-5);
    BiplanarAxes {
        major,
        median,
        weights: [wm / sum, wd / sum],
    }
}

/// D-6: the wall-segment taps of a cliff projection at coordinate `along` the wall.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SegmentTaps {
    /// One tap with the offset of this segment.
    One(i32),
    /// Two taps across a boundary: the earlier segment, the later one, and the later one's
    /// weight in `[0, 1]`.
    Blend(i32, i32, f32),
}

/// D-6: which segment offsets a wall projection takes at `along` (world units along the wall).
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "segment indices of a map are far below 2^24"
)]
pub fn segment_taps(along: f32) -> SegmentTaps {
    let boundary = (along / CLIFF_SEGMENT_UNITS).round();
    let d = along - boundary * CLIFF_SEGMENT_UNITS;
    let half_band = 0.5 * CLIFF_SEGMENT_BAND_UNITS;
    if d.abs() < half_band {
        SegmentTaps::Blend(
            boundary as i32 - 1,
            boundary as i32,
            smoothstep(-half_band, half_band, d),
        )
    } else {
        SegmentTaps::One((along / CLIFF_SEGMENT_UNITS).floor() as i32)
    }
}

/// The shader's `fract` (`x - floor(x)`, always in `[0, 1)`), unlike Rust's `fract`, which keeps
/// the sign.
fn fract_gl(v: Vec2) -> Vec2 {
    v - v.floor()
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    reason = "a failed test is a panic; test sizes are small"
)]
mod tests {
    use super::*;

    const SHADER: &str = include_str!("../../../../assets/shaders/terrain.wgsl");

    /// The value of `const NAME: f32 = value;` in the terrain shader.
    fn shader_const(name: &str) -> f32 {
        let pattern = format!("const {name}: f32 = ");
        let start = SHADER
            .find(&pattern)
            .unwrap_or_else(|| panic!("terrain.wgsl declares {name}"))
            + pattern.len();
        let end = start
            + SHADER[start..]
                .find(';')
                .expect("a WGSL const ends with ';'");
        SHADER[start..end]
            .trim()
            .parse()
            .expect("the const is an f32 literal")
    }

    #[test]
    fn every_mirrored_constant_matches_the_shader() {
        for (name, value) in [
            ("FAR_SCALE", FAR_SCALE),
            ("FAR_ROTATION_COS", FAR_ROTATION_COS),
            ("FAR_ROTATION_SIN", FAR_ROTATION_SIN),
            ("FAR_PERIOD_PIXELS", FAR_PERIOD_PIXELS),
            ("FAR_MIX_START", FAR_MIX_START),
            ("FAR_MIX_END", FAR_MIX_END),
            ("FAR_MIX_MAX", FAR_MIX_MAX),
            ("GROUND_WEIGHT_EPSILON", GROUND_WEIGHT_EPSILON),
            ("CLIFF_SEGMENT_UNITS", CLIFF_SEGMENT_UNITS),
            ("CLIFF_SEGMENT_BAND_UNITS", CLIFF_SEGMENT_BAND_UNITS),
            ("BIPLANAR_DROPOUT", BIPLANAR_DROPOUT),
            ("BIPLANAR_SHARPNESS", BIPLANAR_SHARPNESS),
        ] {
            assert!((shader_const(name) - value).abs() < 1e-6, "{name}");
        }
        let angle = FAR_ROTATION_SIN.atan2(FAR_ROTATION_COS).to_degrees();
        assert!(
            (angle - 37.0).abs() < 1e-4,
            "the far tap turns by 37°, not {angle}"
        );
    }

    #[test]
    fn a_lattice_uv_stays_inside_its_picked_module() {
        for cells in [2_u32, 4, 8] {
            let n = cells as f32;
            for i in 0..400 {
                let uv = Vec2::new(i as f32 * 0.0137 - 2.5, i as f32 * 0.0291 - 4.0);
                let mapped = lattice_uv(uv, cells);
                assert!(
                    mapped.cmpge(Vec2::ZERO).all() && mapped.cmplt(Vec2::ONE).all(),
                    "{mapped}"
                );
                // Same position within the module, only the module changes.
                let within = fract_gl(uv * n);
                assert!((fract_gl(mapped * n) - within).abs().max_element() < 1e-4);
            }
        }
    }

    #[test]
    fn adjacent_world_modules_meet_on_lattice_lines() {
        // Just left and right of a world module edge, both sides sample a texture position on a
        // lattice line of the texture (a seam), whichever modules were picked.
        let cells = 4;
        let eps = 1e-4;
        for edge in -8..8 {
            let x = edge as f32 / 4.0;
            for y in [0.1_f32, 0.6, 1.3] {
                let left = lattice_uv(Vec2::new(x - eps, y), cells) * 4.0;
                let right = lattice_uv(Vec2::new(x + eps, y), cells) * 4.0;
                assert!((left.x - left.x.round()).abs() < 1e-2, "left side {left}");
                assert!(
                    (right.x - right.x.round()).abs() < 1e-2,
                    "right side {right}"
                );
            }
        }
    }

    #[test]
    fn the_mip_level_is_the_same_on_both_sides_of_a_switch() {
        // Within a module the lattice is a pure translation, so the mapped coordinate changes
        // exactly as the unmapped one does; the shader passes the unmapped gradients, which are
        // continuous across a switch, so the mip level is identical on both sides of it.
        let step = 1e-3;
        for edge in -4..4 {
            let x = edge as f32 / 4.0;
            for side in [x - 3.0 * step, x + step] {
                let a = lattice_uv(Vec2::new(side, 0.3), 4);
                let b = lattice_uv(Vec2::new(side + step, 0.3), 4);
                let derivative = (b.x - a.x) / step;
                assert!(
                    (derivative - 1.0).abs() < 1e-2,
                    "edge {x}, side {side}: {derivative}"
                );
            }
        }
    }

    #[test]
    fn the_cap_keeps_the_two_heaviest_layers_renormalised() {
        let two = two_layer_cap([0.2, 0.5, 0.3]);
        assert_eq!(two.layers, [1, 2]);
        assert!((two.weights[0] - 0.625).abs() < 1e-6 && (two.weights[1] - 0.375).abs() < 1e-6);
        assert_eq!(two_layer_cap([0.6, 0.1, 0.3]).layers, [0, 2]);
        assert_eq!(two_layer_cap([0.5, 0.4, 0.1]).layers, [0, 1]);
        // Ties drop the lowest index.
        assert_eq!(two_layer_cap([1.0 / 3.0; 3]).layers, [1, 2]);
        // One kind only: its weight is 1.
        let one = two_layer_cap([0.0, 0.0, 1.0]);
        assert_eq!(one.layers, [1, 2]);
        assert_eq!(one.weights, [0.0, 1.0]);
        assert_eq!(two_layer_cap([0.0; 3]).weights, [0.0, 0.0]);
    }

    #[test]
    fn height_blend_lets_the_higher_layer_win_and_sums_to_one() {
        // Equal weights: the layer 0.3 higher wins outright with depth 0.2.
        assert_eq!(
            height_blend([0.9, 0.6], [0.5, 0.5], [true, true], 0.2),
            [1.0, 0.0]
        );
        // Within the depth both contribute, the higher more.
        let w = height_blend([0.6, 0.5], [0.5, 0.5], [true, true], 0.2);
        assert!(
            (w[0] + w[1] - 1.0).abs() < 1e-6 && w[0] > w[1] && w[1] > 0.0,
            "{w:?}"
        );
        // An inactive layer never contributes, however high.
        assert_eq!(
            height_blend([0.0, 1.0], [1.0, 0.0], [true, false], 0.2),
            [1.0, 0.0]
        );
        // The splat weight still decides when the heights are equal.
        let w = height_blend([0.5, 0.5], [0.55, 0.45], [true, true], 0.2);
        assert!((w[0] - 2.0 / 3.0).abs() < 1e-5, "{w:?}");
    }

    #[test]
    fn far_mix_is_small_at_the_battle_camera_and_dominant_at_the_overview() {
        // 22 units away on 1080 lines a pixel covers about 0.0206 units of ground, 48 units away
        // about 0.045; at 0.25 periods per unit that is a footprint of about 0.41 and 0.90.
        let at = |units_per_pixel: f32| far_mix(units_per_pixel * 0.25 * FAR_PERIOD_PIXELS);
        assert!(at(0.0206) < 0.05, "battle camera: {}", at(0.0206));
        assert!(at(0.045) > 0.5 * FAR_MIX_MAX, "overview: {}", at(0.045));
        assert!((far_mix(10.0) - FAR_MIX_MAX).abs() < 1e-6);
        assert!(far_mix(0.0).abs() < 1e-9);
    }

    #[test]
    fn biplanar_picks_the_two_largest_axes_and_drops_the_third_continuously() {
        let wall = biplanar_weights(Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(wall.major, 0);
        assert_eq!(wall.weights, [1.0, 0.0]);
        let corner = biplanar_weights(Vec3::new(0.7, 0.2, -0.68).normalize());
        assert_eq!((corner.major, corner.median), (0, 2));
        assert!((corner.weights[0] + corner.weights[1] - 1.0).abs() < 1e-5);
        // Near the point where the median and minor axes swap, the median's weight is ~0, so
        // dropping one for the other is continuous.
        let a = biplanar_weights(Vec3::new(0.9, 0.31, 0.3).normalize());
        let b = biplanar_weights(Vec3::new(0.9, 0.3, 0.31).normalize());
        assert!(a.weights[1] < 1e-3 && b.weights[1] < 1e-3, "{a:?} {b:?}");
        assert!((a.weights[0] - b.weights[0]).abs() < 1e-3);
    }

    #[test]
    fn segment_taps_switch_offsets_only_inside_the_band_and_continuously() {
        assert_eq!(segment_taps(1.5), SegmentTaps::One(0));
        assert_eq!(segment_taps(4.4), SegmentTaps::One(1));
        assert_eq!(segment_taps(-1.0), SegmentTaps::One(-1));
        let SegmentTaps::Blend(before, after, t) = segment_taps(3.0) else {
            panic!("a boundary blends");
        };
        assert_eq!((before, after), (0, 1));
        assert!((t - 0.5).abs() < 1e-6);
        // At the band's edges the blend equals the single tap of that side.
        let half = 0.5 * CLIFF_SEGMENT_BAND_UNITS;
        let SegmentTaps::Blend(_, _, t_lo) = segment_taps(3.0 - half + 1e-4) else {
            panic!("inside the band");
        };
        assert!(t_lo < 1e-3);
        assert_eq!(segment_taps(3.0 - half - 1e-3), SegmentTaps::One(0));
        assert_eq!(segment_taps(3.0 + half + 1e-3), SegmentTaps::One(1));
        // About a sixth of the wall pays the second tap.
        let blended = (0..3000)
            .filter(|i| matches!(segment_taps(*i as f32 * 0.01), SegmentTaps::Blend(..)))
            .count();
        assert!(
            (blended as f32 / 3000.0 - 1.0 / 6.0).abs() < 0.01,
            "{blended}"
        );
    }
}
