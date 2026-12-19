//! CPU mirrors of the terrain shader's anti-tiling functions (plan `2026-12-16-map-look` D-1 to
//! D-6), so their properties are unit-tested on the CPU.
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
//! The renderer calls only [`field_threshold`], once per variant when a terrain is spawned, to
//! pack the threshold that gives a variant rule its coverage (D-2); the GPU runs the rest as
//! WGSL. The tests below read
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
/// D-2: a field rule's soft edge, in fBm value units, centred on its threshold.
pub const FIELD_SOFT_EDGE: f32 = 0.15;
/// D-2: the field's domain offset per variant slot along x, in field units.
pub const FIELD_SLOT_OFFSET_X: f32 = 101.7;
/// D-2: the field's domain offset per variant slot along y, in field units.
pub const FIELD_SLOT_OFFSET_Y: f32 = 53.3;
/// D-2: the darkest the mesher's vertex AO makes a floor vertex (`mesher::AO_STRENGTH`).
pub const RIM_AO_STRENGTH: f32 = 0.45;
/// D-2: the reach of the vertex AO in world units (`mesher::AO_RADIUS_CELLS`).
pub const RIM_REACH_UNITS: f32 = 1.5;
/// D-2: the band edge's softness in occlusion units.
pub const RIM_BAND_SOFTNESS: f32 = 0.1;
/// D-6: where a cliff variant starts to show, in the geometric normal's y.
pub const LEDGE_START: f32 = 0.25;
/// D-6: where a cliff variant shows fully, in the geometric normal's y.
pub const LEDGE_END: f32 = 0.6;
/// D-4: the footprint where the detail normal starts to fade.
pub const DETAIL_FADE_START: f32 = 0.5;
/// D-4: the footprint where the detail normal is gone.
pub const DETAIL_FADE_END: f32 = 1.5;
/// D-2: variant slots in the shader's packed rule uniform (`asset_baker::MAX_THEME_VARIANTS`).
pub const MAX_VARIANT_SLOTS: usize = 8;

/// Side of the square grid of field samples [`field_threshold`] takes its quantile over.
const THRESHOLD_GRID: usize = 256;
/// Spacing of those samples, in field units: 256 samples span about 95 base periods, and the
/// irrational-looking step keeps them off the noise's integer lattice.
const THRESHOLD_STEP: f32 = 0.371;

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

/// The shader's `value_noise`: bilinear-smoothstep interpolation of [`hash2`] on the integer
/// lattice.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "noise lattice points of a map are far below 2^31"
)]
pub fn value_noise(p: Vec2) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let (ix, iy) = (i.x as i32, i.y as i32);
    let v00 = hash2(ix, iy).x;
    let v10 = hash2(ix.wrapping_add(1), iy).x;
    let v01 = hash2(ix, iy.wrapping_add(1)).x;
    let v11 = hash2(ix.wrapping_add(1), iy.wrapping_add(1)).x;
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    lerp(lerp(v00, v10, u.x), lerp(v01, v11, u.x), u.y)
}

/// D-2: the shader's `fbm3`, three octaves of [`value_noise`] normalised to `[0, 1]`.
#[must_use]
pub fn fbm3(p: Vec2) -> f32 {
    let a = value_noise(p);
    let b = value_noise(p * 2.0 + Vec2::new(37.1, 11.3));
    let c = value_noise(p * 4.0 + Vec2::new(5.7, 71.9));
    (0.5 * a + 0.25 * b + 0.125 * c) / 0.875
}

/// D-2: the shader's `field_point`: world position `xz` at period `scale` for variant `slot`.
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "slots are below 8")]
pub fn field_point(xz: Vec2, scale: f32, slot: u32) -> Vec2 {
    xz / scale + slot as f32 * Vec2::new(FIELD_SLOT_OFFSET_X, FIELD_SLOT_OFFSET_Y)
}

/// D-2: the shader's `field_mask`, a soft step of width [`FIELD_SOFT_EDGE`] at `threshold`.
#[must_use]
pub fn field_mask(value: f32, threshold: f32) -> f32 {
    smoothstep(
        threshold - 0.5 * FIELD_SOFT_EDGE,
        threshold + 0.5 * FIELD_SOFT_EDGE,
        value,
    )
}

/// D-2: the field value of variant `slot` that `coverage` of a large area lies above: the
/// `1 − coverage` quantile of [`fbm3`] over a fixed grid of field points. Computed once per
/// variant when a terrain is spawned and packed into the rule uniform, so a rule's `coverage`
/// is the share of the ground it takes, whatever the noise's distribution.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "grid indices are below 2^16 and the quantile index lies in the grid"
)]
pub fn field_threshold(slot: u32, coverage: f32) -> f32 {
    let mut values: Vec<f32> = (0..THRESHOLD_GRID * THRESHOLD_GRID)
        .map(|i| {
            let x = (i % THRESHOLD_GRID) as f32 * THRESHOLD_STEP;
            let y = (i / THRESHOLD_GRID) as f32 * THRESHOLD_STEP;
            fbm3(field_point(Vec2::new(x, y), 1.0, slot))
        })
        .collect();
    values.sort_by(f32::total_cmp);
    let last = values.len() - 1;
    let index = (((1.0 - coverage.clamp(0.0, 1.0)) * last as f32).round() as usize).min(last);
    values[index]
}

/// D-2: the shader's `rim_band`: how far into a `width`-unit wall-foot band a vertex AO of `ao`
/// lies, in `[0, 1]`.
#[must_use]
pub fn rim_band(ao: f32, width: f32) -> f32 {
    let occlusion = ((1.0 - ao) / RIM_AO_STRENGTH).clamp(0.0, 1.0);
    let edge = 0.5 * (1.0 - (width / RIM_REACH_UNITS).min(1.0));
    smoothstep(edge, edge + RIM_BAND_SOFTNESS, occlusion)
}

/// D-4: the shader's `reoriented_normal` (Barré-Brisebois & Hill 2012): tangent-space `detail`
/// reoriented onto `base`.
#[must_use]
pub fn reoriented_normal(base: Vec3, detail: Vec3) -> Vec3 {
    let t = base + Vec3::Z;
    let u = detail * Vec3::new(-1.0, -1.0, 1.0);
    (t * t.dot(u) / t.z - u).normalize()
}

/// D-2: the two ground array layers a fragment samples, their kinds and renormalised weights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TwoLayers {
    /// Texture-array layer indices, heaviest first; `-1` for an empty place.
    pub layers: [i32; 2],
    /// Their kinds (0 grass, 1 metal plate, 2 dirt).
    pub kinds: [i32; 2],
    /// Their weights, summing to 1 (or both 0 when every weight is 0).
    pub weights: [f32; 2],
}

/// A variant as the shader's ground selection sees it at one fragment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VariantAt {
    /// Its kind (0..=2 for a ground variant; 3, a cliff variant, is skipped).
    pub kind: usize,
    /// Its texture-array layer.
    pub layer: i32,
    /// Its rule's weight in `[0, 1]` at the fragment.
    pub weight: f32,
}

/// D-2: the shader's `ground_layers`. Each kind's splat weight is shared between its base layer
/// and its `variants` (in slot order, each composed over the ones before it); of all those
/// layers the two heaviest are kept and renormalised, earlier offers winning ties.
#[must_use]
pub fn ground_layers(splat: [f32; 3], variants: &[VariantAt]) -> TwoLayers {
    let mut t = TwoLayers {
        layers: [-1, -1],
        kinds: [0, 0],
        weights: [0.0, 0.0],
    };
    let mut offer = |layer: i32, kind: i32, w: f32| {
        if w > t.weights[0] {
            t.layers = [layer, t.layers[0]];
            t.kinds = [kind, t.kinds[0]];
            t.weights = [w, t.weights[0]];
        } else if w > t.weights[1] {
            t.layers[1] = layer;
            t.kinds[1] = kind;
            t.weights[1] = w;
        }
    };
    let mut remaining = [1.0_f32; 3];
    for variant in variants.iter().rev() {
        if variant.kind > 2 || splat[variant.kind] <= GROUND_WEIGHT_EPSILON {
            continue;
        }
        let v = variant.weight * remaining[variant.kind];
        remaining[variant.kind] -= v;
        offer(
            variant.layer,
            i32::try_from(variant.kind).unwrap_or(0),
            splat[variant.kind] * v,
        );
    }
    for (kind, share) in remaining.into_iter().enumerate() {
        let kind = i32::try_from(kind).unwrap_or(0);
        offer(
            kind,
            kind,
            splat[usize::try_from(kind).unwrap_or(0)] * share,
        );
    }
    let sum = (t.weights[0] + t.weights[1]).max(1e-5);
    t.weights = [t.weights[0] / sum, t.weights[1] / sum];
    t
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
            ("FIELD_SOFT_EDGE", FIELD_SOFT_EDGE),
            ("FIELD_SLOT_OFFSET_X", FIELD_SLOT_OFFSET_X),
            ("FIELD_SLOT_OFFSET_Y", FIELD_SLOT_OFFSET_Y),
            ("RIM_AO_STRENGTH", RIM_AO_STRENGTH),
            ("RIM_REACH_UNITS", RIM_REACH_UNITS),
            ("RIM_BAND_SOFTNESS", RIM_BAND_SOFTNESS),
            ("LEDGE_START", LEDGE_START),
            ("LEDGE_END", LEDGE_END),
            ("DETAIL_FADE_START", DETAIL_FADE_START),
            ("DETAIL_FADE_END", DETAIL_FADE_END),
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
        let two = ground_layers([0.2, 0.5, 0.3], &[]);
        assert_eq!(two.layers, [1, 2]);
        assert!((two.weights[0] - 0.625).abs() < 1e-6 && (two.weights[1] - 0.375).abs() < 1e-6);
        assert_eq!(ground_layers([0.6, 0.1, 0.3], &[]).layers, [0, 2]);
        assert_eq!(ground_layers([0.5, 0.4, 0.1], &[]).layers, [0, 1]);
        // Ties keep the earlier offer.
        assert_eq!(ground_layers([1.0 / 3.0; 3], &[]).layers, [0, 1]);
        // One kind only: its weight is 1, the other place stays empty.
        let one = ground_layers([0.0, 0.0, 1.0], &[]);
        assert_eq!(one.layers, [2, -1]);
        assert_eq!(one.weights, [1.0, 0.0]);
        assert_eq!(ground_layers([0.0; 3], &[]).weights, [0.0, 0.0]);
    }

    #[test]
    fn variants_share_their_kind_and_the_cap_renormalises_a_dropped_third() {
        // Dirt alone, its cracked variant at 0.75: base keeps 0.25.
        let cracked = VariantAt {
            kind: 2,
            layer: 6,
            weight: 0.75,
        };
        let t = ground_layers([0.0, 0.0, 1.0], &[cracked]);
        assert_eq!((t.layers, t.kinds), ([6, 2], [2, 2]));
        assert!((t.weights[0] - 0.75).abs() < 1e-6, "{t:?}");
        // A later variant composes over the earlier one: gravel 0.5 over cracked 0.75 leaves
        // cracked 0.375 and the base 0.125; the cap keeps gravel and cracked, renormalised.
        let gravel = VariantAt {
            kind: 2,
            layer: 7,
            weight: 0.5,
        };
        let t = ground_layers([0.0, 0.0, 1.0], &[cracked, gravel]);
        assert_eq!(t.layers, [7, 6]);
        assert!((t.weights[0] - 0.5 / 0.875).abs() < 1e-5, "{t:?}");
        // A variant of an absent kind is never offered, and a cliff variant is skipped.
        let moss = VariantAt {
            kind: 0,
            layer: 4,
            weight: 1.0,
        };
        let ledge = VariantAt {
            kind: 3,
            layer: 8,
            weight: 1.0,
        };
        let t = ground_layers([0.0, 1.0, 0.0], &[moss, ledge]);
        assert_eq!(t.layers, [1, -1]);
        // Weights stay continuous as a variant's rule weight rises through the cap's switch.
        let at = |w: f32| {
            ground_layers(
                [0.5, 0.0, 0.5],
                &[VariantAt {
                    kind: 2,
                    layer: 6,
                    weight: w,
                }],
            )
        };
        let a = at(0.499);
        let b = at(0.501);
        assert!(a.weights.iter().all(|w| w.is_finite()) && b.weights[0] > 0.49);
    }

    #[test]
    fn field_threshold_gives_each_rule_its_coverage() {
        for (slot, coverage) in [(0_u32, 0.35_f32), (2, 0.30), (3, 0.8), (5, 0.6)] {
            let threshold = field_threshold(slot, coverage);
            // Measured on points the threshold grid never sampled.
            let n = 200;
            let mut above = 0.0;
            for i in 0..n * n {
                let p = Vec2::new((i % n) as f32 * 0.913 + 0.31, (i / n) as f32 * 0.877 + 0.57);
                above += field_mask(fbm3(field_point(p, 1.0, slot)), threshold);
            }
            let share = above / (n * n) as f32;
            assert!(
                (share - coverage).abs() < 0.05,
                "slot {slot}: coverage {coverage} measured {share}"
            );
        }
        assert!(field_threshold(0, 0.2) > field_threshold(0, 0.5));
    }

    #[test]
    fn fbm3_lies_in_the_unit_interval() {
        for i in 0..5000 {
            let v = fbm3(Vec2::new(
                i as f32 * 0.173 - 300.0,
                i as f32 * -0.291 + 17.0,
            ));
            assert!((0.0..=1.0).contains(&v), "{v}");
        }
    }

    #[test]
    fn rim_band_follows_the_wall_foot_occlusion() {
        // Flat ground away from walls (ao 1) is never in the band.
        assert!(rim_band(1.0, 1.5) < 1e-6);
        // At a straight wall foot about half the AO disc occludes: fully in the band.
        let foot = 1.0 - RIM_AO_STRENGTH * 0.5;
        assert!((rim_band(foot, 1.5) - 1.0).abs() < 1e-6);
        // A narrower band needs more occlusion.
        let mid = 1.0 - RIM_AO_STRENGTH * 0.2;
        assert!(rim_band(mid, 1.5) > rim_band(mid, 0.5));
        assert!(rim_band(mid, 0.5) < 1e-6);
    }

    #[test]
    fn the_rim_constants_mirror_the_mesher_and_the_catalog() {
        assert!((RIM_AO_STRENGTH - super::super::mesher::AO_STRENGTH).abs() < 1e-9);
        assert!((RIM_REACH_UNITS - super::super::mesher::AO_RADIUS_CELLS).abs() < 1e-9);
        assert!((RIM_REACH_UNITS - asset_baker::RIM_BAND_MAX_WIDTH_UNITS).abs() < 1e-9);
        assert_eq!(MAX_VARIANT_SLOTS, asset_baker::MAX_THEME_VARIANTS);
    }

    #[test]
    fn reoriented_normal_keeps_flat_inputs_and_tilts_with_the_detail() {
        let flat = reoriented_normal(Vec3::Z, Vec3::Z);
        assert!((flat - Vec3::Z).length() < 1e-6);
        let detail = Vec3::new(0.3, 0.0, 1.0).normalize();
        assert!((reoriented_normal(Vec3::Z, detail) - detail).length() < 1e-5);
        let base = Vec3::new(0.0, 0.4, 1.0).normalize();
        let r = reoriented_normal(base, detail);
        assert!(
            r.x > 0.1 && r.y > 0.1 && (r.length() - 1.0).abs() < 1e-5,
            "{r}"
        );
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
