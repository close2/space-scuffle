// assets/shaders/mist_pillar.wgsl
// Ray-marched volumetric mist pillar (column and ground sheet) beneath raised unit bubbles
// (plan 2026-11-28-raised-bubble-mist-pillar D-8, D-9, D-10).
//
// Ported from the owner-tuned 2026-11-28 WebGL2 prototype
// (docs/evidence/raised-bubble-glass-lab/proto.wgsl):
// - Analytic hash3, noise3 and 3-octave fbm
// - Downward-scrolling tapered column with velocity-trailed parabolic lean
// - Radially-scrolling ground sheet following real terrain via a 9x9 bilinear height grid
// - Foot-hit ripple band (column) and ring (sheet) in team tint
// - 24 column / 16 sheet jittered ray-march steps inside small per-part cylinder proxies,
//   clipped by the camera depth prepass and softened at terrain contact.

#import bevy_pbr::mesh_view_bindings::view
#import bevy_pbr::forward_io::{Vertex, VertexOutput}
#import bevy_pbr::mesh_functions
#import bevy_pbr::view_transformations::{depth_ndc_to_view_z, position_world_to_clip}
#ifdef DEPTH_PREPASS
#import bevy_pbr::prepass_utils::prepass_depth
#endif
#ifdef TONEMAP_IN_SHADER
#import bevy_core_pipeline::tonemapping::tone_mapping
#endif

// Matches client::raised::pillar::MistPillarUniformGpu (448 bytes, 16-byte aligned).
struct MistPillarUniform {
    bubble_centre_radius: vec4<f32>, // xyz: world bubble centre, w: drawn radius
    team_tint_density: vec4<f32>,    // rgb: linear team colour, w: effective density scale
    radii: vec4<f32>,                // x: top_radius, y: foot_radius, z: spread, w: flow_speed
    noise_ripple: vec4<f32>,         // x: noise_scale, y: ripple_speed, z: ripple_age, w: foot_ground_y
    lean_part: vec4<f32>,            // xy: foot lean offset (world xz), z: part (0 col, 1 sheet), w: grid_half_width
    grid_origin: vec4<f32>,          // xy: grid centre (world xz), z: grid_min_y, w: grid_max_y
    proxy_bounds: vec4<f32>,         // x: col_y_min, y: col_y_max, z: column_proxy_radius, w: sheet_proxy_radius
    heights: array<vec4<f32>, 21>,   // 9x9 row-major terrain heights (81 floats in 21 vec4s)
};

// Shared flipbook clock (client::flipbook_clock), written once per frame without touching materials.
struct FlipbookClock {
    now: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

@group(2) @binding(0) var<uniform> pillar: MistPillarUniform;
@group(2) @binding(1) var<storage, read> flipbook_clock: FlipbookClock;

// Clock units per second of presented battle time (25 ticks/s * 1024 units/tick).
const CLOCK_UNITS_PER_SECOND: f32 = 25600.0;

// Shape and shading constants ported from the owner-tuned 2026-11-28 WebGL2 lab
// (docs/evidence/raised-bubble-glass-lab/proto.wgsl).
const PILLAR_BOTTOM_PAD: f32 = 0.05;         // proto.wgsl line 149: hy < -0.05
const COLUMN_MOUTH_DROP: f32 = 0.55;         // proto.wgsl line 150: bc.y - bubR * 0.55
const COLUMN_FADE_ABOVE_TOP: f32 = 0.45;     // proto.wgsl line 158: top + bubR * 0.45
const COLUMN_FADE_BELOW_TOP: f32 = 0.1;      // proto.wgsl line 158: top - 0.1
const COLUMN_RADIUS_POW: f32 = 0.7;          // proto.wgsl line 157: pow(h, 0.7)
const COLUMN_CORE_SHARE: f32 = 0.3;          // proto.wgsl line 158: radius * 0.3
const COLUMN_MIN_SPAN: f32 = 0.2;            // proto.wgsl line 151: max(top - foot, 0.2)
const SHEET_DECAY_HEIGHT: f32 = 0.22;        // proto.wgsl line 160: exp(-hy / 0.22)
const SHEET_CORE_SHARE: f32 = 0.15;          // proto.wgsl line 160: spreadR * 0.15
const SHEET_RADIAL_FLOW_SHARE: f32 = 0.6;    // proto.wgsl line 172: flowSpd * 0.6
const SHEET_HEIGHT_SCALE: f32 = 3.0;         // proto.wgsl line 172: hy * 3.0
const SHEET_NOISE_SCALE_MULT: f32 = 1.3;     // proto.wgsl line 173: nscale * 1.3
const COLUMN_NOISE_GAIN: f32 = 1.6;          // proto.wgsl line 167: n1 * 1.6 - 0.35
const COLUMN_NOISE_BIAS: f32 = 0.35;
const SHEET_NOISE_GAIN: f32 = 1.7;           // proto.wgsl line 174: n2 * 1.7 - 0.45
const SHEET_NOISE_BIAS: f32 = 0.45;
const RIPPLE_BAND_WIDTH: f32 = 0.3;          // proto.wgsl line 177: / 0.3
const RIPPLE_BAND_DECAY: f32 = 1.0;          // proto.wgsl line 177: exp(-age * 1.0)
const RIPPLE_RING_SPEED: f32 = 3.0;          // proto.wgsl line 178: age * 3.0
const RIPPLE_RING_WIDTH: f32 = 0.3;          // proto.wgsl line 178: / 0.3
const RIPPLE_RING_DECAY: f32 = 2.0;          // proto.wgsl line 178: exp(-age * 2.0)
const RIPPLE_DENSITY_BAND_BOOST: f32 = 1.5;  // proto.wgsl line 179: band * 1.5
const RIPPLE_EMISSIVE_BAND: f32 = 2.0;       // proto.wgsl line 180: band * 2.0
const RIPPLE_EMISSIVE_RING: f32 = 1.5;       // proto.wgsl line 180: ring * 1.5
const EXTINCTION_SCALE: f32 = 3.0;           // proto.wgsl line 356: exp(-m.x * dt * 3.0)
const MIST_EMISSIVE_GAIN: f32 = 1.5;         // proto.wgsl line 357: m.y * dt * tint * 1.5
const MIST_COLOR_LOW: vec3<f32> = vec3<f32>(0.5, 0.55, 0.63);   // proto.wgsl line 354
const MIST_COLOR_HIGH: vec3<f32> = vec3<f32>(0.92, 0.95, 1.0);  // proto.wgsl line 354
const MIST_TINT_GAIN: f32 = 1.2;             // proto.wgsl line 355: tint * 1.2
const MIST_TINT_MIX: f32 = 0.3;              // proto.wgsl line 355: mix(lit, ..., 0.3)
const PROXY_RADIAL_PAD: f32 = 0.3;           // plan D-10: proxy padding
const SHEET_DEPTH: f32 = 0.7;                // plan D-10: exp(-0.7/0.22) ~= 0.04
const SOFT_DEPTH_DISTANCE: f32 = 0.12;       // terrain contact softening, world units
const HEIGHT_GRID_SIDE: u32 = 9u;            // plan D-9: 9x9 terrain height grid
const COLUMN_STEPS: u32 = 24u;               // plan D-8: 24 column steps
const SHEET_STEPS: u32 = 16u;                // plan D-8: 16 ground-sheet steps

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
#ifdef VERTEX_NORMALS
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
#endif
#ifdef VERTEX_POSITIONS
    let y01 = vertex.position.y + 0.5;
    let bc = pillar.bubble_centre_radius.xyz;
    let bub_r = pillar.bubble_centre_radius.w;
    let is_sheet = pillar.lean_part.z > 0.5;
    var world_y: f32;
    var world_xz: vec2<f32>;
    if (!is_sheet) {
        world_y = mix(pillar.proxy_bounds.x, pillar.proxy_bounds.y, y01);
        let foot_y = pillar.noise_ripple.w;
        let top = bc.y - bub_r * COLUMN_MOUTH_DROP;
        let span = max(top - foot_y, COLUMN_MIN_SPAN);
        let h = clamp((world_y - foot_y) / span, 0.0, 1.0);
        let s = 1.0 - h;
        let shear_xz = pillar.lean_part.xy * (s * s);
        let r_col = max(pillar.radii.x, pillar.radii.y) + PROXY_RADIAL_PAD;
        world_xz = bc.xz + vertex.position.xz * r_col + shear_xz;
    } else {
        world_y = mix(pillar.proxy_bounds.x, pillar.grid_origin.w + SHEET_DEPTH, y01);
        let r_sheet = pillar.radii.y * pillar.radii.z + PROXY_RADIAL_PAD;
        world_xz = bc.xz + pillar.lean_part.xy + vertex.position.xz * r_sheet;
    }
    out.world_position = vec4<f32>(world_xz.x, world_y, world_xz.y, 1.0);
    out.position = position_world_to_clip(out.world_position.xyz);
#endif
#ifdef VERTEX_UVS_A
    out.uv = vertex.uv;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = vertex.uv_b;
#endif
#ifdef VERTEX_TANGENTS
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex.instance_index);
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
#ifdef VISIBILITY_RANGE_DITHER
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex.instance_index, world_from_local[3]);
#endif
    return out;
}

// ---------- analytic noise (verbatim from proto.wgsl lines 46-76) ----------

fn sq(x: f32) -> f32 {
    return x * x;
}

fn hash3(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.3183099 + vec3<f32>(0.11, 0.17, 0.23));
    q = q * 17.0;
    return fract(q.x * q.y * q.z * (q.x + q.y + q.z));
}

fn noise3(x: vec3<f32>) -> f32 {
    let i = floor(x);
    let f = fract(x);
    let w = f * f * (3.0 - 2.0 * f);
    let a = hash3(i + vec3<f32>(0.0, 0.0, 0.0));
    let b = hash3(i + vec3<f32>(1.0, 0.0, 0.0));
    let c = hash3(i + vec3<f32>(0.0, 1.0, 0.0));
    let d = hash3(i + vec3<f32>(1.0, 1.0, 0.0));
    let e = hash3(i + vec3<f32>(0.0, 0.0, 1.0));
    let g = hash3(i + vec3<f32>(1.0, 0.0, 1.0));
    let h = hash3(i + vec3<f32>(0.0, 1.0, 1.0));
    let k = hash3(i + vec3<f32>(1.0, 1.0, 1.0));
    return mix(
        mix(mix(a, b, w.x), mix(c, d, w.x), w.y),
        mix(mix(e, g, w.x), mix(h, k, w.x), w.y),
        w.z
    );
}

fn fbm(p: vec3<f32>) -> f32 {
    var amp = 0.5;
    var sum = 0.0;
    var q = p;
    for (var o = 0; o < 3; o++) {
        sum += amp * noise3(q);
        q = q * 2.03 + vec3<f32>(1.7, 9.2, 3.1);
        amp *= 0.5;
    }
    return sum / 0.875;
}

// ---------- terrain height grid & soft depth (D-8, D-9) ----------

fn grid_height_at(col: u32, row: u32) -> f32 {
    let idx = row * HEIGHT_GRID_SIDE + col;
    let v = pillar.heights[idx >> 2u];
    switch idx & 3u {
        case 0u: { return v.x; }
        case 1u: { return v.y; }
        case 2u: { return v.z; }
        default: { return v.w; }
    }
}

fn sample_ground_height(xz: vec2<f32>) -> f32 {
    let hw = max(pillar.lean_part.w, 1.0e-3);
    let uv = clamp(
        (xz - (pillar.grid_origin.xy - vec2<f32>(hw))) / (2.0 * hw),
        vec2<f32>(0.0),
        vec2<f32>(1.0),
    ) * f32(HEIGHT_GRID_SIDE - 1u);
    let i0 = min(vec2<u32>(floor(uv)), vec2<u32>(HEIGHT_GRID_SIDE - 2u));
    let f = uv - vec2<f32>(i0);
    let h00 = grid_height_at(i0.x, i0.y);
    let h10 = grid_height_at(i0.x + 1u, i0.y);
    let h01 = grid_height_at(i0.x, i0.y + 1u);
    let h11 = grid_height_at(i0.x + 1u, i0.y + 1u);
    return mix(mix(h00, h10, f.x), mix(h01, h11, f.x), f.y);
}

// Matches space_scuffle::effects::common::view_z_from_ndc & soft_depth_fade.
fn view_z_from_ndc(ndc_depth: f32, clip_from_view: mat4x4<f32>) -> f32 {
    if (clip_from_view[3][3] == 1.0) {
        return (ndc_depth - clip_from_view[3][2]) / clip_from_view[2][2];
    }
    return -clip_from_view[3][2] / (ndc_depth + clip_from_view[2][2]);
}

fn soft_depth_fade(scene_ndc: f32, fragment_z: f32, distance: f32, clip_from_view: mat4x4<f32>) -> f32 {
    if (distance <= 0.0 || scene_ndc <= 0.0) {
        return 1.0;
    }
    let scene_z = view_z_from_ndc(scene_ndc, clip_from_view);
    return clamp((fragment_z - scene_z) / distance, 0.0, 1.0);
}

fn intersect_vertical_cylinder(
    ro: vec3<f32>,
    rd: vec3<f32>,
    center_xz: vec2<f32>,
    radius: f32,
) -> vec2<f32> {
    let o = ro.xz - center_xz;
    let d = rd.xz;
    let a = dot(d, d);
    if (a < 1.0e-8) {
        if (dot(o, o) <= radius * radius) {
            return vec2<f32>(0.0, 1.0e9);
        }
        return vec2<f32>(-1.0, -1.0);
    }
    let b = dot(o, d);
    let h = b * b - a * (dot(o, o) - radius * radius);
    if (h < 0.0) {
        return vec2<f32>(-1.0, -1.0);
    }
    let s = sqrt(h);
    return vec2<f32>((-b - s) / a, (-b + s) / a);
}

// ---------- mist density (ported from proto.wgsl lines 146-181) ----------

// Returns (extinction density, emissive glow) at world point p for the selected part.
fn mist_density(p: vec3<f32>, bc: vec3<f32>, is_sheet: bool, now: f32) -> vec2<f32> {
    let foot = sample_ground_height(p.xz);
    let hy = p.y - foot;
    if (hy < -PILLAR_BOTTOM_PAD || p.y > bc.y) {
        return vec2<f32>(0.0, 0.0);
    }
    let bub_r = pillar.bubble_centre_radius.w;
    let top = bc.y - bub_r * COLUMN_MOUTH_DROP;
    let span = max(top - foot, COLUMN_MIN_SPAN);
    let h = clamp(hy / span, 0.0, 1.0);
    let s = 1.0 - h;
    let ax = bc.xz + pillar.lean_part.xy * (s * s);
    let rel = p.xz - ax;
    let r = length(rel);
    let flow_spd = pillar.radii.w;
    let nscale = pillar.noise_ripple.x;
    let rip_spd = pillar.noise_ripple.y;
    let age = pillar.noise_ripple.z;
    let dens = pillar.team_tint_density.w;

    if (!is_sheet) {
        let radius = mix(pillar.radii.y, pillar.radii.x, pow(h, COLUMN_RADIUS_POW));
        let column = (1.0 - smoothstep(radius * COLUMN_CORE_SHARE, radius, r))
            * (1.0 - smoothstep(top - COLUMN_FADE_BELOW_TOP, top + bub_r * COLUMN_FADE_ABOVE_TOP, p.y));
        if (column <= 1.0e-3) {
            return vec2<f32>(0.0, 0.0);
        }
        let n1 = fbm(vec3<f32>(rel.x, p.y + now * flow_spd, rel.y) * nscale);
        var d = column * max(n1 * COLUMN_NOISE_GAIN - COLUMN_NOISE_BIAS, 0.0);
        let band = exp(-sq((hy - age * rip_spd) / RIPPLE_BAND_WIDTH))
            * exp(-age * RIPPLE_BAND_DECAY)
            * column;
        d = d * (1.0 + band * RIPPLE_DENSITY_BAND_BOOST);
        return vec2<f32>(d * dens, band * RIPPLE_EMISSIVE_BAND);
    }

    let spread_r = pillar.radii.y * pillar.radii.z;
    let sheet = exp(-max(hy, 0.0) / SHEET_DECAY_HEIGHT)
        * (1.0 - smoothstep(spread_r * SHEET_CORE_SHARE, spread_r, r));
    if (sheet <= 1.0e-3) {
        return vec2<f32>(0.0, 0.0);
    }
    let dir = rel / max(r, 1.0e-3);
    let q2 = vec3<f32>(
        rel.x - dir.x * now * flow_spd * SHEET_RADIAL_FLOW_SHARE,
        hy * SHEET_HEIGHT_SCALE,
        rel.y - dir.y * now * flow_spd * SHEET_RADIAL_FLOW_SHARE,
    );
    let n2 = fbm(q2 * nscale * SHEET_NOISE_SCALE_MULT + vec3<f32>(5.2, 1.3, 7.7));
    var d = sheet * max(n2 * SHEET_NOISE_GAIN - SHEET_NOISE_BIAS, 0.0);
    let ring = exp(-sq((r - age * RIPPLE_RING_SPEED) / RIPPLE_RING_WIDTH))
        * exp(-age * RIPPLE_RING_DECAY)
        * sheet;
    d = d * (1.0 + ring);
    return vec2<f32>(d * dens, ring * RIPPLE_EMISSIVE_RING);
}

@fragment
fn fragment(
    in: VertexOutput,
#ifdef MULTISAMPLED
    @builtin(sample_index) sample_index: u32,
#endif
) -> @location(0) vec4<f32> {
    if (pillar.team_tint_density.w <= 1.0e-4) {
        discard;
    }

    let ray_origin = view.world_position;
    let ray_dir = normalize(in.world_position.xyz - view.world_position);
    let bc = pillar.bubble_centre_radius.xyz;
    let is_sheet = pillar.lean_part.z > 0.5;

    let cyl_center = select(bc.xz, bc.xz + pillar.lean_part.xy, is_sheet);
    let cyl_radius = select(
        pillar.proxy_bounds.z,
        pillar.radii.y * pillar.radii.z + PROXY_RADIAL_PAD,
        is_sheet,
    );
    let y_min = pillar.proxy_bounds.x;
    let y_max = select(
        pillar.proxy_bounds.y,
        pillar.grid_origin.w + SHEET_DEPTH,
        is_sheet,
    );

    var span = intersect_vertical_cylinder(ray_origin, ray_dir, cyl_center, cyl_radius);
    if (span.y <= 0.0) {
        discard;
    }
    if (abs(ray_dir.y) > 1.0e-6) {
        let ty1 = (y_min - ray_origin.y) / ray_dir.y;
        let ty2 = (y_max - ray_origin.y) / ray_dir.y;
        span = vec2<f32>(max(span.x, min(ty1, ty2)), min(span.y, max(ty1, ty2)));
    } else if (ray_origin.y < y_min || ray_origin.y > y_max) {
        discard;
    }

    var scene_distance = 1.0e9;
    var scene_ndc = 0.0;
    let view_forward = normalize(-view.world_from_view[2].xyz);
#ifdef DEPTH_PREPASS
#ifdef MULTISAMPLED
    let raw_depth = prepass_depth(in.position, sample_index);
#else
    let raw_depth = prepass_depth(in.position, 0u);
#endif
    if (raw_depth > 1.0e-6) {
        scene_ndc = raw_depth;
        let view_z = -depth_ndc_to_view_z(raw_depth);
        let ray_cos = max(dot(ray_dir, view_forward), 1.0e-4);
        scene_distance = view_z / ray_cos;
    }
#endif

    let t0 = max(span.x, 0.0);
    let t1 = min(span.y, scene_distance);
    if (t1 <= t0 + 1.0e-4) {
        discard;
    }

    let now = f32(flipbook_clock.now) / CLOCK_UNITS_PER_SECOND;
    let steps = select(COLUMN_STEPS, SHEET_STEPS, is_sheet);
    let dt = (t1 - t0) / f32(steps);
    var t = t0 + dt * hash3(vec3<f32>(in.position.xy, now * 13.0));

    let tint = pillar.team_tint_density.rgb;
    let foot_ref = pillar.noise_ripple.w;
    var accum_color = vec3<f32>(0.0);
    var transmittance = 1.0;

    for (var i = 0u; i < steps; i = i + 1u) {
        let p = ray_origin + ray_dir * t;
        let m = mist_density(p, bc, is_sheet, now);
        if (m.x > 1.0e-4 || m.y > 1.0e-3) {
            let h = clamp((p.y - sample_ground_height(p.xz)) / max(bc.y - foot_ref, 0.5), 0.0, 1.0);
            let lit = mix(MIST_COLOR_LOW, MIST_COLOR_HIGH, h);
            let mc = mix(lit, tint * MIST_TINT_GAIN, MIST_TINT_MIX);
            let sample_view_z = -dot(p - view.world_position, view_forward);
            let fade = soft_depth_fade(scene_ndc, sample_view_z, SOFT_DEPTH_DISTANCE, view.clip_from_view);
            let a = 1.0 - exp(-m.x * dt * EXTINCTION_SCALE * fade);
            accum_color += transmittance * (a * mc + m.y * dt * fade * tint * MIST_EMISSIVE_GAIN);
            transmittance *= 1.0 - a;
            if (transmittance < 0.01) {
                break;
            }
        }
        t += dt;
    }

    let alpha = clamp(1.0 - transmittance, 0.0, 1.0);
    if (alpha < 1.0e-4 && max(accum_color.r, max(accum_color.g, accum_color.b)) < 1.0e-4) {
        discard;
    }

#ifdef TONEMAP_IN_SHADER
    let scale = select(1.0, 1.0 / max(alpha, 1.0e-4), alpha > 1.0e-4);
    let mapped = tone_mapping(vec4<f32>(accum_color * scale, alpha), view.color_grading);
    let out_rgb = select(mapped.rgb, mapped.rgb * alpha, alpha > 1.0e-4);
    return vec4<f32>(out_rgb, alpha);
#else
    return vec4<f32>(accum_color, alpha);
#endif
}
