#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{view, globals},
}
#import "shaders/fog_of_war.wgsl"::{FogOfWarLook, fog_field_level, fog_of_war_shade}
#import "shaders/creep.wgsl"::{CreepLook, creep_coverage_uv, creep_surface}

// -----------------------------------------------------------------------------
// Bindings @group(2) @binding(100..115) exactly matching TerrainExtension
// -----------------------------------------------------------------------------

struct TerrainParams {
    map_size: vec2<f32>,
    brush_center: vec2<f32>,
    brush_radius: f32,
    brush_shape: u32,
    overlay_flags: u32,
    ground_tiles_per_unit: f32,
    cliff_tiles_per_unit: f32,
    hex_contrast: f32,
    regular_tiling_mask: u32,
    _pad: u32,
    guardrail_emissive: vec4<f32>,
    // Panel lattice module count per texture-array layer, 0 for none (map-look plan D-1).
    lattice_cells: vec4<u32>,
    // Height-blend depth between ground layers, in albedo-alpha height units (D-5).
    height_blend_depth: f32,
};

@group(2) @binding(100) var<uniform> params: TerrainParams;
@group(2) @binding(101) var albedo_array: texture_2d_array<f32>;
@group(2) @binding(102) var albedo_sampler: sampler;
@group(2) @binding(103) var normal_array: texture_2d_array<f32>;
@group(2) @binding(104) var normal_sampler: sampler;
@group(2) @binding(105) var orm_array: texture_2d_array<f32>;
@group(2) @binding(106) var orm_sampler: sampler;
@group(2) @binding(107) var splat_texture: texture_2d<f32>;
@group(2) @binding(108) var splat_sampler: sampler;
@group(2) @binding(109) var overlay_texture: texture_2d<f32>;
@group(2) @binding(110) var<uniform> fog_look: FogOfWarLook;
@group(2) @binding(111) var fog_field: texture_2d<f32>;
@group(2) @binding(112) var fog_field_sampler: sampler;
@group(2) @binding(113) var<uniform> creep_look: CreepLook;
@group(2) @binding(114) var creep_coverage: texture_2d<f32>;
@group(2) @binding(115) var creep_coverage_sampler: sampler;

// -----------------------------------------------------------------------------
// Map-look constants (plan docs/plans/2026-12-16-map-look.md). `client::terrain::look` mirrors
// every function below that uses them on the CPU, and its tests read these values from this file.
// -----------------------------------------------------------------------------

// D-3: the far-scale tap samples each natural ground layer at this fraction of its frequency
// (a 16-unit period for the 4-unit ground texture).
const FAR_SCALE: f32 = 0.25;
// D-3: the far tap's lattice is rotated by 37 degrees so it never aligns with the base one.
const FAR_ROTATION_COS: f32 = 0.79863551;
const FAR_ROTATION_SIN: f32 = 0.60181502;
// D-3: the footprint is 1 when one base texture period spans this many pixels on screen.
const FAR_PERIOD_PIXELS: f32 = 80.0;
// D-3: far_mix = smoothstep(FAR_MIX_START, FAR_MIX_END, footprint), at most FAR_MIX_MAX of albedo.
const FAR_MIX_START: f32 = 0.35;
const FAR_MIX_END: f32 = 1.0;
const FAR_MIX_MAX: f32 = 0.6;
// D-2: a splat weight below this samples no layer.
const GROUND_WEIGHT_EPSILON: f32 = 0.01;
// D-6: each stretch of wall this long shows its own part of the cliff texture.
const CLIFF_SEGMENT_UNITS: f32 = 3.0;
// D-6: across this band, centred on a segment boundary, the two segments' offsets blend.
const CLIFF_SEGMENT_BAND_UNITS: f32 = 0.5;
// D-6: biplanar weights are remapped from |n| = 1/sqrt(3) (all axes equal) and sharpened.
const BIPLANAR_DROPOUT: f32 = 0.57735027;
const BIPLANAR_SHARPNESS: f32 = 4.0;
// Slope band over which a surface turns from ground to cliff, in 1 - |n.y|.
const CLIFF_SLOPE_START: f32 = 0.55;
const CLIFF_SLOPE_END: f32 = 0.85;

// -----------------------------------------------------------------------------
// Noise & Pseudo-Random Utilities (Jarzynski & Olano 2020)
// -----------------------------------------------------------------------------

fn pcg2d(v: vec2<u32>) -> vec2<u32> {
    var q = v * 1664525u + 1013904223u;
    q.x += q.y * 1664525u;
    q.y += q.x * 1664525u;
    q = q ^ (q >> vec2<u32>(16u, 16u));
    q.x += q.y * 1664525u;
    q.y += q.x * 1664525u;
    return q ^ (q >> vec2<u32>(16u, 16u));
}

fn hash2(p: vec2<i32>) -> vec2<f32> {
    return vec2<f32>(pcg2d(bitcast<vec2<u32>>(p))) / 4294967295.0;
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);

    let v00 = hash2(i).x;
    let v10 = hash2(i + vec2<i32>(1, 0)).x;
    let v01 = hash2(i + vec2<i32>(0, 1)).x;
    let v11 = hash2(i + vec2<i32>(1, 1)).x;

    return mix(mix(v00, v10, u.x), mix(v01, v11, u.x), u.y);
}

fn macro_variation(xz: vec2<f32>) -> f32 {
    return 0.6 * value_noise(xz / 23.0) + 0.4 * value_noise(xz / 7.3);
}

// -----------------------------------------------------------------------------
// Ground layer sampling. Every sample takes explicit gradients computed in uniform control flow
// at the top of the fragment shader, so the samples may sit inside branches.
// -----------------------------------------------------------------------------

struct HexSample {
    // rgb: albedo; a: the layer's height (D-5, baked into the albedo's alpha).
    albedo: vec4<f32>,
    normal_ts: vec3<f32>,
    orm: vec3<f32>,
};

// One plain tap of all three maps at `uv` with the gradients `ddx`, `ddy`.
fn plain_sample(layer: i32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> HexSample {
    var result: HexSample;
    result.albedo = textureSampleGrad(albedo_array, albedo_sampler, uv, layer, ddx, ddy);
    result.normal_ts = normalize(textureSampleGrad(normal_array, normal_sampler, uv, layer, ddx, ddy).rgb * 2.0 - 1.0);
    result.orm = textureSampleGrad(orm_array, orm_sampler, uv, layer, ddx, ddy).rgb;
    return result;
}

// D-1: random selection on a uniform lattice. World module `floor(uv * cells)` shows the texture
// module picked by its hash; the switch from one module to the next always falls on a seam line
// of both, so nothing is cut. The gradients are the unmapped ones, so the mip level is continuous
// across a switch. Mirrored by `client::terrain::look::lattice_uv`.
fn lattice_uv(uv: vec2<f32>, cells: u32) -> vec2<f32> {
    let n = f32(cells);
    let cell = floor(uv * n);
    let pick = min(floor(hash2(vec2<i32>(cell)) * n), vec2<f32>(n - 1.0));
    return (pick + fract(uv * n)) / n;
}

// Hex-tiling (Mikkelsen 2022, "Practical Real-Time Hex-Tiling", JCGT 11(2)).
fn hex_sample(layer: i32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> HexSample {
    let r = mat2x2<f32>(1.0, 0.0, -0.57735027, 1.15470054);
    let uv_skew = r * uv;
    let base = floor(uv_skew);
    let f = uv_skew - base;

    var v0: vec2<f32>;
    var v1: vec2<f32>;
    var v2: vec2<f32>;
    var w: vec3<f32>;

    if (f.x + f.y < 1.0) {
        v0 = base;
        v1 = base + vec2<f32>(1.0, 0.0);
        v2 = base + vec2<f32>(0.0, 1.0);
        w = vec3<f32>(1.0 - f.x - f.y, f.x, f.y);
    } else {
        v0 = base + vec2<f32>(1.0, 1.0);
        v1 = base + vec2<f32>(1.0, 0.0);
        v2 = base + vec2<f32>(0.0, 1.0);
        w = vec3<f32>(f.x + f.y - 1.0, 1.0 - f.y, 1.0 - f.x);
    }

    let s0 = hex_vertex_sample(layer, uv, ddx, ddy, v0);
    let s1 = hex_vertex_sample(layer, uv, ddx, ddy, v1);
    let s2 = hex_vertex_sample(layer, uv, ddx, ddy, v2);

    // Sharpen weights by contrast and bias by sample luminance
    let lum = vec3<f32>(
        dot(s0.albedo.rgb, vec3<f32>(0.299, 0.587, 0.114)),
        dot(s1.albedo.rgb, vec3<f32>(0.299, 0.587, 0.114)),
        dot(s2.albedo.rgb, vec3<f32>(0.299, 0.587, 0.114)),
    );
    var w_sharp = pow(w, vec3<f32>(params.hex_contrast)) * (vec3<f32>(0.5) + lum);
    let sum_w = w_sharp.x + w_sharp.y + w_sharp.z + 1e-5;
    w_sharp = w_sharp / sum_w;

    var result: HexSample;
    result.albedo = s0.albedo * w_sharp.x + s1.albedo * w_sharp.y + s2.albedo * w_sharp.z;
    result.normal_ts = normalize(s0.normal_ts * w_sharp.x + s1.normal_ts * w_sharp.y + s2.normal_ts * w_sharp.z);
    result.orm = s0.orm * w_sharp.x + s1.orm * w_sharp.y + s2.orm * w_sharp.z;
    return result;
}

// One hex vertex's tap: the texture rotated and offset by the vertex's hash.
fn hex_vertex_sample(
    layer: i32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, vertex: vec2<f32>,
) -> HexSample {
    let h = hash2(vec2<i32>(vertex));
    let theta = h.x * 6.2831853;
    let c = cos(theta);
    let s = sin(theta);
    let uv_r = vec2<f32>(c * uv.x - s * uv.y, s * uv.x + c * uv.y) + h;
    let ddx_r = vec2<f32>(c * ddx.x - s * ddx.y, s * ddx.x + c * ddx.y);
    let ddy_r = vec2<f32>(c * ddy.x - s * ddy.y, s * ddy.x + c * ddy.y);
    var result: HexSample;
    result.albedo = textureSampleGrad(albedo_array, albedo_sampler, uv_r, layer, ddx_r, ddy_r);
    let n_raw = textureSampleGrad(normal_array, normal_sampler, uv_r, layer, ddx_r, ddy_r).rgb * 2.0 - 1.0;
    result.normal_ts = vec3<f32>(c * n_raw.x + s * n_raw.y, -s * n_raw.x + c * n_raw.y, n_raw.z);
    result.orm = textureSampleGrad(orm_array, orm_sampler, uv_r, layer, ddx_r, ddy_r).rgb;
    return result;
}

// Whether `layer` is a natural layer (hex-tiled), not a lattice or an authored regular surface.
fn is_natural_layer(layer: i32) -> bool {
    let lattice = params.lattice_cells[layer] > 0u;
    let regular = (params.regular_tiling_mask & (1u << u32(layer))) != 0u;
    return !lattice && !regular;
}

// D-3: the far-scale albedo at FAR_SCALE of the frequency, rotated by 37 degrees, hex-tiled like
// the base (albedo only). A single plain tap, as the plan first had it, repeats with a 16-unit
// period: WP1 measured an autocorrelation peak of 0.85 to 0.90 at 16 units on the top-down
// captures (evidence docs/evidence/2026-12-16-map-look.md, section 2), so the far tap is
// hex-tiled too, three albedo taps where the plan budgeted one.
fn far_albedo(layer: i32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> vec3<f32> {
    let rot = mat2x2<f32>(FAR_ROTATION_COS, FAR_ROTATION_SIN, -FAR_ROTATION_SIN, FAR_ROTATION_COS);
    return hex_albedo(layer, rot * uv * FAR_SCALE, rot * ddx * FAR_SCALE, rot * ddy * FAR_SCALE);
}

// Hex-tiling of the albedo alone: the three vertex taps of `hex_sample` without the normal and
// ORM maps.
fn hex_albedo(layer: i32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> vec3<f32> {
    let r = mat2x2<f32>(1.0, 0.0, -0.57735027, 1.15470054);
    let uv_skew = r * uv;
    let base = floor(uv_skew);
    let f = uv_skew - base;
    var v0 = base;
    var w = vec3<f32>(1.0 - f.x - f.y, f.x, f.y);
    if (f.x + f.y >= 1.0) {
        v0 = base + vec2<f32>(1.0, 1.0);
        w = vec3<f32>(f.x + f.y - 1.0, 1.0 - f.y, 1.0 - f.x);
    }
    let a0 = hex_vertex_albedo(layer, uv, ddx, ddy, v0);
    let a1 = hex_vertex_albedo(layer, uv, ddx, ddy, base + vec2<f32>(1.0, 0.0));
    let a2 = hex_vertex_albedo(layer, uv, ddx, ddy, base + vec2<f32>(0.0, 1.0));
    let lum = vec3<f32>(
        dot(a0, vec3<f32>(0.299, 0.587, 0.114)),
        dot(a1, vec3<f32>(0.299, 0.587, 0.114)),
        dot(a2, vec3<f32>(0.299, 0.587, 0.114)),
    );
    var w_sharp = pow(w, vec3<f32>(params.hex_contrast)) * (vec3<f32>(0.5) + lum);
    w_sharp = w_sharp / (w_sharp.x + w_sharp.y + w_sharp.z + 1e-5);
    return a0 * w_sharp.x + a1 * w_sharp.y + a2 * w_sharp.z;
}

// One hex vertex's albedo tap, rotated and offset by the vertex's hash as in `hex_vertex_sample`.
fn hex_vertex_albedo(
    layer: i32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, vertex: vec2<f32>,
) -> vec3<f32> {
    let h = hash2(vec2<i32>(vertex));
    let theta = h.x * 6.2831853;
    let c = cos(theta);
    let s = sin(theta);
    let uv_r = vec2<f32>(c * uv.x - s * uv.y, s * uv.x + c * uv.y) + h;
    let ddx_r = vec2<f32>(c * ddx.x - s * ddx.y, s * ddx.x + c * ddx.y);
    let ddy_r = vec2<f32>(c * ddy.x - s * ddy.y, s * ddy.x + c * ddy.y);
    return textureSampleGrad(albedo_array, albedo_sampler, uv_r, layer, ddx_r, ddy_r).rgb;
}

// D-3: how much of the far tap a natural layer's albedo takes, from the footprint (base texture
// periods per pixel times FAR_PERIOD_PIXELS). Mirrored by `client::terrain::look::far_mix`.
fn far_mix(footprint: f32) -> f32 {
    return FAR_MIX_MAX * smoothstep(FAR_MIX_START, FAR_MIX_END, footprint);
}

// One ground layer: lattice selection, an authored regular surface, or hex-tiling with the far
// tap mixed in.
fn ground_sample(
    layer: i32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, far_weight: f32,
) -> HexSample {
    let cells = params.lattice_cells[layer];
    if (cells > 0u) {
        return plain_sample(layer, lattice_uv(uv, cells), ddx, ddy);
    }
    if ((params.regular_tiling_mask & (1u << u32(layer))) != 0u) {
        // Authored seamless panel seams must remain aligned: no rotation, no far tap.
        return plain_sample(layer, uv, ddx, ddy);
    }
    var result = hex_sample(layer, uv, ddx, ddy);
    if (far_weight > 0.0) {
        result.albedo = vec4<f32>(
            mix(result.albedo.rgb, far_albedo(layer, uv, ddx, ddy), far_weight),
            result.albedo.a,
        );
    }
    return result;
}

// D-2: the two ground layers a fragment samples: the two largest splat weights, renormalised.
// The smallest weight is dropped (on a tie, the lowest index). Mirrored by
// `client::terrain::look::two_layer_cap`.
struct TwoLayers {
    layers: vec2<i32>,
    weights: vec2<f32>,
};

fn two_layer_cap(w: vec3<f32>) -> TwoLayers {
    var result: TwoLayers;
    if (w.x <= w.y && w.x <= w.z) {
        result.layers = vec2<i32>(1, 2);
        result.weights = w.yz;
    } else if (w.y <= w.z) {
        result.layers = vec2<i32>(0, 2);
        result.weights = w.xz;
    } else {
        result.layers = vec2<i32>(0, 1);
        result.weights = w.xy;
    }
    result.weights = result.weights / max(result.weights.x + result.weights.y, 1e-5);
    return result;
}

// D-5: height blending (Mishkinis). A layer contributes where its height plus weight lies within
// `depth` of the highest; an inactive layer (`live` false) contributes nothing. Mirrored by
// `client::terrain::look::height_blend`.
fn height_blend(
    heights: vec2<f32>, weights: vec2<f32>, live: vec2<bool>, depth: f32,
) -> vec2<f32> {
    let h = heights + weights;
    let top = max(select(-1e9, h.x, live.x), select(-1e9, h.y, live.y));
    var blended = max(h - vec2<f32>(top - depth), vec2<f32>(0.0));
    blended = select(vec2<f32>(0.0), blended, live);
    return blended / max(blended.x + blended.y, 1e-5);
}

// -----------------------------------------------------------------------------
// Biplanar Cliff Mapping (Quilez 2020) with per-segment offsets (map-look plan D-6)
// -----------------------------------------------------------------------------

struct TriplanarSample {
    albedo: vec4<f32>,
    world_normal: vec3<f32>,
    orm: vec3<f32>,
};

// Gradients of the world position, taken in uniform control flow.
struct WorldGrads {
    ddx: vec3<f32>,
    ddy: vec3<f32>,
};

// The planar projection of `v` onto axis `axis` (0: x, onto (z, y); 1: y, onto (x, z); 2: z,
// onto (x, y)).
fn project(v: vec3<f32>, axis: i32) -> vec2<f32> {
    if (axis == 0) {
        return v.zy;
    }
    if (axis == 1) {
        return v.xz;
    }
    return v.xy;
}

// The texture offset of wall segment `segment` along projection `axis`, in texture periods.
fn segment_offset(segment: f32, axis: i32) -> vec2<f32> {
    return hash2(vec2<i32>(i32(segment), axis));
}

// One projection's sample: the wall projections (x and z) are offset per CLIFF_SEGMENT_UNITS of
// wall, blending two offsets across the band at a segment boundary; the top projection (y) is
// not offset. Mirrored by `client::terrain::look::segment_taps`.
fn cliff_projection_sample(
    axis: i32, wp: vec3<f32>, n_geo: vec3<f32>, grads: WorldGrads,
) -> TriplanarSample {
    let scale = params.cliff_tiles_per_unit;
    let uv = project(wp, axis) * scale;
    let ddx = project(grads.ddx, axis) * scale;
    let ddy = project(grads.ddy, axis) * scale;
    var tap: HexSample;
    if (axis == 1) {
        tap = plain_sample(3i, uv, ddx, ddy);
    } else {
        // The coordinate along the wall: z for the x projection, x for the z projection.
        let along = select(wp.x, wp.z, axis == 0);
        let boundary = round(along / CLIFF_SEGMENT_UNITS);
        let d = along - boundary * CLIFF_SEGMENT_UNITS;
        let half_band = 0.5 * CLIFF_SEGMENT_BAND_UNITS;
        if (abs(d) < half_band) {
            let t = smoothstep(-half_band, half_band, d);
            let before = plain_sample(3i, uv + segment_offset(boundary - 1.0, axis), ddx, ddy);
            let after = plain_sample(3i, uv + segment_offset(boundary, axis), ddx, ddy);
            tap.albedo = mix(before.albedo, after.albedo, t);
            tap.normal_ts = normalize(mix(before.normal_ts, after.normal_ts, t));
            tap.orm = mix(before.orm, after.orm, t);
        } else {
            let own = floor(along / CLIFF_SEGMENT_UNITS);
            tap = plain_sample(3i, uv + segment_offset(own, axis), ddx, ddy);
        }
    }
    // World normal from the projection's tangent-space normal, with sign correction.
    let n = tap.normal_ts;
    var world_normal: vec3<f32>;
    if (axis == 0) {
        world_normal = normalize(vec3<f32>(n.z * sign(n_geo.x), n.y, n.x));
    } else if (axis == 1) {
        world_normal = normalize(vec3<f32>(n.x, n.z * sign(n_geo.y), n.y));
    } else {
        world_normal = normalize(vec3<f32>(n.x, n.y, n.z * sign(n_geo.z)));
    }
    var result: TriplanarSample;
    result.albedo = tap.albedo;
    result.world_normal = world_normal;
    result.orm = tap.orm;
    return result;
}

// The major and median axes of `n` and their biplanar weights (Quilez 2020): of the three
// triplanar projections only the two with the largest |n| components are sampled, with weights
// remapped from |n| = 1/sqrt(3) so the third's dropout is continuous. Mirrored by
// `client::terrain::look::biplanar_weights`.
struct BiplanarAxes {
    major: i32,
    median: i32,
    weights: vec2<f32>,
};

fn biplanar_axes(n: vec3<f32>) -> BiplanarAxes {
    let a = abs(n);
    var major = 0i;
    var minor = 0i;
    if (a.y > a[major]) { major = 1i; }
    if (a.z > a[major]) { major = 2i; }
    if (a.y < a[minor]) { minor = 1i; }
    if (a.z < a[minor]) { minor = 2i; }
    if (major == minor) { minor = (major + 1) % 3; }
    var result: BiplanarAxes;
    result.major = major;
    result.median = 3 - major - minor;
    var w = vec2<f32>(a[result.major], a[result.median]);
    w = clamp((w - BIPLANAR_DROPOUT) / (1.0 - BIPLANAR_DROPOUT), vec2<f32>(0.0), vec2<f32>(1.0));
    w = pow(w, vec2<f32>(BIPLANAR_SHARPNESS));
    result.weights = w / max(w.x + w.y, 1e-5);
    return result;
}

fn biplanar_cliff_sample(wp: vec3<f32>, n_geo: vec3<f32>, grads: WorldGrads) -> TriplanarSample {
    let axes = biplanar_axes(n_geo);
    let a = cliff_projection_sample(axes.major, wp, n_geo, grads);
    var result = a;
    if (axes.weights.y > 0.0) {
        let b = cliff_projection_sample(axes.median, wp, n_geo, grads);
        result.albedo = a.albedo * axes.weights.x + b.albedo * axes.weights.y;
        result.world_normal = normalize(a.world_normal * axes.weights.x + b.world_normal * axes.weights.y);
        result.orm = a.orm * axes.weights.x + b.orm * axes.weights.y;
    }
    return result;
}

// -----------------------------------------------------------------------------
// Fragment Shader
// -----------------------------------------------------------------------------

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr = pbr_input_from_standard_material(in, is_front);
    let wp = in.world_position.xyz;
    let n_geo = normalize(in.world_normal);

    // Vertex attributes passed via UV channels:
    // ATTRIBUTE_UV_1 contains (ambient_occlusion, emissive_mask)
    let ao_vertex = in.uv_b.x;
    let emissive_mask = in.uv_b.y;

    // 1. Splat weights with domain warping
    let warp = (vec2<f32>(
        value_noise(wp.xz),
        value_noise(wp.xz + vec2<f32>(17.3, 31.7)),
    ) - 0.5) * 0.6;

    let splat_uv = (wp.xz + warp) / params.map_size;
    let splat_raw = textureSample(splat_texture, splat_sampler, splat_uv);

    // Gradients for every texture tap, taken here in uniform control flow so the taps below may
    // sit in branches (they use textureSampleGrad).
    let uv_ground = wp.xz * params.ground_tiles_per_unit;
    let ddx_ground = dpdx(uv_ground);
    let ddy_ground = dpdy(uv_ground);
    let grads = WorldGrads(dpdx(wp), dpdy(wp));
    // D-3: base texture periods per pixel, scaled so 1 means one period spans FAR_PERIOD_PIXELS.
    let footprint = max(length(ddx_ground), length(ddy_ground)) * FAR_PERIOD_PIXELS;
    let far_weight = far_mix(footprint);

    // 2. Ground layers (0 = grass, 1 = metal plate, 2 = dirt): the two largest splat weights
    //    (D-2), each sampled once, then blended by height (D-5).
    let two = two_layer_cap(splat_raw.rgb);
    let live = two.weights > vec2<f32>(GROUND_WEIGHT_EPSILON);
    var samp_a = HexSample(vec4<f32>(0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0));
    var samp_b = HexSample(vec4<f32>(0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0));
    if (live.x) {
        let far_a = select(0.0, far_weight, is_natural_layer(two.layers.x));
        samp_a = ground_sample(two.layers.x, uv_ground, ddx_ground, ddy_ground, far_a);
    }
    if (live.y) {
        let far_b = select(0.0, far_weight, is_natural_layer(two.layers.y));
        samp_b = ground_sample(two.layers.y, uv_ground, ddx_ground, ddy_ground, far_b);
    }
    let w_ground = height_blend(
        vec2<f32>(samp_a.albedo.a, samp_b.albedo.a), two.weights, live, params.height_blend_depth,
    );

    // 3. Ground aggregate
    let ground_albedo = samp_a.albedo * w_ground.x + samp_b.albedo * w_ground.y;
    let ground_normal_ts = normalize(samp_a.normal_ts * w_ground.x + samp_b.normal_ts * w_ground.y);
    let ground_orm = samp_a.orm * w_ground.x + samp_b.orm * w_ground.y;

    // Ground top projection tangent frame: T = +X, B = +Z, N = +Y
    let ground_world_normal = normalize(vec3<f32>(ground_normal_ts.x, ground_normal_ts.z, ground_normal_ts.y));

    // 4. Cliff vs ground slope transition; the cliff is sampled only where it shows (D-6).
    let cliff_w = smoothstep(CLIFF_SLOPE_START, CLIFF_SLOPE_END, 1.0 - abs(n_geo.y));
    var cliff = TriplanarSample(vec4<f32>(0.0), n_geo, vec3<f32>(0.0));
    if (cliff_w > 0.0) {
        cliff = biplanar_cliff_sample(wp, n_geo, grads);
    }

    let blended_albedo = mix(ground_albedo.rgb, cliff.albedo.rgb, cliff_w);
    var blended_normal = normalize(mix(ground_world_normal, cliff.world_normal, cliff_w));
    var blended_orm = mix(ground_orm, cliff.orm, cliff_w);

    // 6. Macro variation
    var final_albedo = blended_albedo * mix(0.85, 1.15, macro_variation(wp.xz));

    // 7. Abyss void fade
    let abyss_depth = smoothstep(-6.0, 0.0, wp.y);
    final_albedo = final_albedo * abyss_depth;
    var emissive = params.guardrail_emissive.rgb * emissive_mask;

    // 7b. Creep (bit 7): a ground layer composed BEFORE lighting from the per-cell coverage
    // (plan docs/plans/2026-12-02-creep.md D-11, §4), so the scene's light and shadows fall on it
    // and the fog of war (bit 6, after lighting) dims remembered creep like the ground under it.
    // It lies on the ground only: never on cliff faces, and it fades with the abyss.
    if ((params.overlay_flags & 128u) != 0u) {
        let coverage = textureSampleLevel(
            creep_coverage, creep_coverage_sampler, creep_coverage_uv(wp.xz, params.map_size), 0.0,
        ).r;
        if (coverage > 0.0) {
            let creep = creep_surface(wp.xz, coverage, ground_world_normal, globals.time, creep_look);
            let weight = creep.mask * (1.0 - cliff_w) * abyss_depth;
            final_albedo = mix(final_albedo, creep.albedo, weight);
            blended_normal = normalize(mix(blended_normal, creep.normal, weight));
            blended_orm = vec3<f32>(
                mix(blended_orm.r, 1.0, weight),
                mix(blended_orm.g, creep.roughness, weight),
                mix(blended_orm.b, 0.0, weight),
            );
            emissive = emissive + creep.emissive * weight;
        }
    }

    // 8. PBR material assignment
    pbr.material.base_color = vec4<f32>(final_albedo, 1.0);
    pbr.material.perceptual_roughness = blended_orm.g;
    pbr.material.metallic = blended_orm.b;
    pbr.diffuse_occlusion = vec3<f32>(blended_orm.r * ao_vertex);
    pbr.N = blended_normal;
    pbr.material.emissive = vec4<f32>(emissive, 1.0);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr);

    // -------------------------------------------------------------------------
    // 9. Overlays applied AFTER lighting (unshadowed tactical information)
    // -------------------------------------------------------------------------
    let cell_coord = vec2<i32>(floor(wp.xz));
    let cell_valid = cell_coord.x >= 0 && cell_coord.y >= 0
        && cell_coord.x < i32(params.map_size.x) && cell_coord.y < i32(params.map_size.y);

    if (cell_valid) {
        let ov = textureLoad(overlay_texture, cell_coord, 0);

        // Pathability (bit 1): red tint where pathability is 0
        if ((params.overlay_flags & 2u) != 0u && ov.r < 0.5) {
            out.color = mix(out.color, vec4<f32>(0.9, 0.1, 0.1, 1.0), 0.35);
        }

        // Buildability (bit 2): amber tint where buildability is 0
        if ((params.overlay_flags & 4u) != 0u && ov.g < 0.5) {
            out.color = mix(out.color, vec4<f32>(0.95, 0.65, 0.1, 1.0), 0.35);
        }

        // LOS Visibility (bit 3): fog modulation
        if ((params.overlay_flags & 8u) != 0u) {
            out.color = vec4<f32>(out.color.rgb * mix(0.25, 1.0, ov.b), out.color.a);
        }

        // Validation Error (bit 5): pulsing red fill
        if ((params.overlay_flags & 32u) != 0u && ov.a > 0.5) {
            let pulse = 0.5 + 0.5 * sin(fract(wp.x * 0.5 + wp.z * 0.5) * 6.2831853);
            out.color = mix(out.color, vec4<f32>(1.0, 0.05, 0.05, 1.0), 0.40 * pulse);
        }
    }

    // Grid (bit 0): anti-aliased cell boundaries on flat floor surfaces
    if ((params.overlay_flags & 1u) != 0u && n_geo.y > 0.9) {
        let d = abs(fract(wp.xz) - 0.5);
        let fw = fwidth(wp.xz) * 1.25;
        let line = 1.0 - smoothstep(vec2<f32>(0.0, 0.0), fw, vec2<f32>(0.5, 0.5) - d);
        let grid_factor = max(line.x, line.y);
        out.color = mix(out.color, vec4<f32>(1.0, 1.0, 1.0, 1.0), grid_factor * 0.22);
    }

    // Brush Tool (bit 4): active footprint preview
    if ((params.overlay_flags & 16u) != 0u) {
        let delta = wp.xz - params.brush_center;
        let dist = select(length(delta), max(abs(delta.x), abs(delta.y)), params.brush_shape == 1u);
        if (dist <= params.brush_radius) {
            out.color = mix(out.color, vec4<f32>(0.0, 0.9, 1.0, 1.0), 0.18);
        }
        let edge_d = abs(dist - params.brush_radius);
        let fw_d = fwidth(dist) * 1.5;
        let aa = 1.0 - smoothstep(0.0, fw_d, edge_d - 0.05);
        out.color = mix(out.color, vec4<f32>(0.0, 1.0, 1.0, 1.0), aa * 0.75);
    }

    out.color = main_pass_post_lighting_processing(pbr, out.color);

    // Fog of war (bit 6): the viewer's visibility state of the ground, after lighting, every
    // overlay and the tone mapping that the post-lighting step applies in this shader, so the
    // look's levels are the brightness the screen shows whatever the scene's exposure, and
    // whatever lies on the ground is fogged with it (plan 2026-12-02-fog-of-war-presentation
    // D-2, D-4, D-9).
    if ((params.overlay_flags & 64u) != 0u) {
        let fog_level = fog_field_level(
            fog_field, fog_field_sampler, wp.xz, params.map_size, fog_look.shape.z,
        );
        out.color = vec4<f32>(
            fog_of_war_shade(out.color.rgb, fog_level, wp.xz, globals.time, fog_look),
            out.color.a,
        );
    }
    return out;
}
