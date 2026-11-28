// assets/shaders/bubble_dome.wgsl
// Unified shader for Mobile Unit Spheres and Building Hemisphere Domes in Space Scuffle.
// Implements natural soap-film glass (plan docs/plans/2026-11-28-natural-soap-film-glass.md):
// - Camera view-plane basis from view.world_from_view matrix (screen_right, screen_up, screen_forward)
// - Screen-space 1:1 circular disc projection discarding perspective-stretched elliptical ears
// - Baked alpha matte read from the flipbook atlas (zero runtime chroma key), premultiplied output
// - Physical thin-film interference (n = 1.33, 650/532/450 nm) with gravity drain and 3D swirl
// - Analytic front and back-wall reflections of the analytic environment (sky, key/fill windows, ground)
// - Team tinting and lower-glass glow, plus lower_glass_hit_glow from foot-hit mist ripples
// - Flipbook layer chosen from the shared flipbook clock and per-bubble lanes, with frame blending
// - Voronoi spiderweb glass fractures, worn scanlines, critical brown-out, cloak veil, and burrowed flat disc
// - Effect shell (binding 4): sink, tint, rim, veil, soil, matte, flat disc, body hit glow
// - Global soap-film glass style (binding 5): GlassStyle read-only storage buffer

#import bevy_pbr::mesh_view_bindings::{view, globals}
#import bevy_pbr::forward_io::{Vertex, VertexOutput}
#import bevy_pbr::mesh_functions
#import bevy_pbr::view_transformations::position_world_to_clip
#ifdef TONEMAP_IN_SHADER
#import bevy_core_pipeline::tonemapping::tone_mapping
#endif

struct BubbleUniform {
    team_color: vec4<f32>,
    world_pos: vec3<f32>,
    radius: f32,
    shape_kind: u32,             // 0 = UnitSphere, 1 = BuildingDome
    heading_angle_rad: f32,
    aim_angle_rad: f32,
    is_attacking: u32,
    anim_state: u32,
    anim_origin: u32,            // Flipbook clock time of elapsed zero (offset 52)
    hp_ratio: f32,               // 1.0 = pristine, <0.75 = cracks, <0.35 = critical
    shield_ratio: f32,           // 0.0..1.0 outer sheen
    shield_hit_flash: f32,       // Decaying ripple intensity
    hull_hit_angle_rad: f32,     // Direction of last damage impact
    hull_hit_flash: f32,         // Decaying impact flare
    build_progress: f32,         // Built share of the shell's height while anim_state is Constructing (0.0..1.0)
    selected: u32,
    cloaked: u32,
    feature_flags: u32,          // Bitmask controlling modular optics (offset 88)
    frame_base: u32,             // First layer of the slice, or the fixed layer (offset 92)
    optics_media: vec4<f32>,     // x = exposure stops; y..w = retired (0.0)
    optics_glare: vec4<f32>,     // x..y = retired (0.0); z = hit strength, w = angular width
    optics_signals: vec4<f32>,   // x = selection strength, y = retired (0.0), z = facing strength, w = attack strength
    optics_light: vec4<f32>,     // world direction toward light, normalized illuminance
    anim_period: u32,            // Clock units of one pass over the slice (offset 160)
    frame_count: u32,            // Layers in the slice
    anim_mode: u32,              // Mode in bits 0-1 (ANIM_MODE_*), blend request in bit 2
    anim_offset: u32,            // Loop phase offset in clock units, below anim_period
    seed: u32,                   // The bubble's entity id: a stable per-bubble seed (offset 176)
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

// The shared flipbook clock (client/src/flipbook_clock.rs), written in place once per frame.
struct FlipbookClock {
    now: u32,                    // Presented time in 1/1024 simulation tick
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

@group(2) @binding(0) var<uniform> bubble: BubbleUniform;
@group(2) @binding(1) var video_texture: texture_2d_array<f32>;
@group(2) @binding(2) var video_sampler: sampler;
@group(2) @binding(3) var<storage, read> flipbook_clock: FlipbookClock;

// client::bubble_shader::ShellUniformGpu: the effects' modulation of this bubble.
struct ShellUniform {
    tint: vec4<f32>,             // linear RGB, share of the media replaced
    rim: vec4<f32>,              // linear RGB of the outline light, strength
    shape: vec4<f32>,            // sink (world units), veil (0..1), soil height (world units), ground y
    driven: vec4<f32>,           // x = 1 when effects drive the concealment look; y = matte; z = shadow taken away (bubble_shadow.wgsl); w = flat disc share (0..1)
    body: vec4<f32>,             // x = lower-glass hit glow g (0..1) from foot-hit ripple; y-w = reserved (0)
};

@group(2) @binding(4) var<uniform> shell: ShellUniform;

// client::bubble_optics::GlassStyleGpu: global soap-film glass style (std430, 64 bytes).
struct GlassStyle {
    film_params: vec4<f32>,      // x = thickness_nm, y = variation, z = drain_top, w = drain_bottom
    reflect_params: vec4<f32>,   // x = reflectance (F0), y = gain, z = reflection_strength, w = back_reflection
    cue_edge: vec4<f32>,         // x = team_cue, y = lens_warp, z = media_edge.0, w = media_edge.1
    swirl_pad: vec4<f32>,        // x = swirl_speeds.0, y = swirl_speeds.1, z = pad0, w = pad1
};

@group(2) @binding(5) var<storage, read> glass_style: GlassStyle;

// The mesh vertex of bevy_pbr (mesh.wgsl) without skinning or morph targets, which bubbles never
// have, moved down by the shell's sink. With no sink it computes exactly what Bevy's does.
@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
#ifdef VERTEX_NORMALS
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
#endif
#ifdef VERTEX_POSITIONS
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    out.world_position.y -= shell.shape.x;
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

// Physical thin-film constants: water soap film (n = 1.33) at display RGB primaries (nm).
const FILM_IOR: f32 = 1.33;
const FILM_WAVELENGTHS_NM: vec3<f32> = vec3<f32>(650.0, 532.0, 450.0);
const FILM_TAU: f32 = 6.2831853;

// Modular Feature Bitflags
const FLAG_CLOAKED: u32 = 1u;         // 1 << 0
const FLAG_SELECTED: u32 = 2u;        // 1 << 1
const FLAG_GLARE: u32 = 4u;           // 1 << 2: Key and fill windows in env()
const FLAG_FRESNEL: u32 = 8u;         // 1 << 3: Thin-film interference reflectance (off: plain Schlick)
const FLAG_INNER_WARP: u32 = 16u;     // 1 << 4: View-aligned spherical lens warp
const FLAG_CRACKS: u32 = 32u;         // 1 << 5: Voronoi glass cracks & electrical arcing
const FLAG_CRT_GLITCH: u32 = 64u;     // 1 << 6: damage look: worn scanlines, critical brown-out
const FLAG_SPEED_BOOSTED: u32 = 128u; // 1 << 7: Pulsing rim trailing a boosted unit
const FLAG_FACING_STRIPE: u32 = 256u; // 1 << 8: Rim-confined facing indicator
const FLAG_ATTACK_APERTURE: u32 = 512u;// 1 << 9: Target-lock weapon aperture
const FLAG_FRAME_BLEND: u32 = 1024u;  // 1 << 10: Blend consecutive flipbook layers of a loop

// Flipbook modes in bits 0-1 of anim_mode (client::flipbook_clock::FlipbookMode)
const ANIM_MODE_FIXED: u32 = 0u;      // always frame_base
const ANIM_MODE_LOOP: u32 = 1u;       // cycles frame_count layers once per anim_period
const ANIM_MODE_ONCE_HOLD: u32 = 2u;  // plays once, then holds the last layer
const ANIM_MODE_ONCE: u32 = 3u;       // plays once, then shows frame_base again
const ANIM_MODE_MASK: u32 = 3u;
const ANIM_BLEND_BIT: u32 = 4u;       // bit 2: this loop asks for frame blending

// The layers a bubble shows at one clock time.
struct FlipbookSample {
    layer: u32,
    next_layer: u32,          // layer blended in; equals layer when not blending
    blend_numerator: u32,     // weight of next_layer = blend_numerator / blend_denominator
    blend_denominator: u32,   // 0 when not blending
};

// Mirror of client::flipbook_clock::flipbook_sample, operation for operation. Every value is a
// u32 and WGSL u32 arithmetic wraps, as the Rust mirror's wrapping operations do, so radv,
// lavapipe and the CPU choose the same layer at every frame boundary. Floats near k/count would not.
fn flipbook_select(
    now: u32,
    origin: u32,
    base: u32,
    period: u32,
    count: u32,
    mode_bits: u32,
    offset: u32,
) -> FlipbookSample {
    var sample = FlipbookSample(base, base, 0u, 0u);
    let mode = mode_bits & ANIM_MODE_MASK;
    if (mode == ANIM_MODE_FIXED || period == 0u || count == 0u) {
        return sample;
    }
    let elapsed = now - origin;
    if (mode == ANIM_MODE_LOOP) {
        let phase = ((elapsed % period) + offset) % period;
        let scaled = phase * count;
        let step = scaled / period;
        sample.layer = base + step;
        sample.next_layer = sample.layer;
        if ((mode_bits & ANIM_BLEND_BIT) != 0u) {
            sample.next_layer = base + (step + 1u) % count;
            sample.blend_numerator = scaled % period;
            sample.blend_denominator = period;
        }
        return sample;
    }
    if (mode != ANIM_MODE_ONCE_HOLD && elapsed >= period) {
        return sample;
    }
    let clamped = min(elapsed, period - 1u);
    sample.layer = base + clamped * count / period;
    sample.next_layer = sample.layer;
    return sample;
}

// Reads premultiplied/straight-alpha flipbook texel (RGB + baked matte alpha).
fn sample_media(uv: vec2<f32>, layer: u32) -> vec4<f32> {
    return textureSample(video_texture, video_sampler, uv, layer);
}

// Critical damage's brown-out (plan 2026-11-09-effect-visualization Amendment 33, B-120).
const BROWNOUT_BEATS_PER_SECOND: f32 = 7.0;
const BROWNOUT_FLOOR: f32 = 0.35;
const BROWNOUT_CEILING: f32 = 0.9;
const BROWNOUT_DROP_SHARE: f32 = 0.2;

// A uniform value in [0, 1] from an integer (PCG hash).
fn hash_unit(value: u32) -> f32 {
    let state = value * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return f32((word >> 22u) ^ word) / 4294967295.0;
}

// The brown-out's share of light at `time` seconds for a bubble seeded by `seed`.
fn brownout(time: f32, seed: u32) -> f32 {
    let beat = time * BROWNOUT_BEATS_PER_SECOND;
    let index = u32(beat) + ((seed * 2654435761u) >> 12u);
    let previous = hash_unit(index);
    let next = hash_unit(index + 1u);
    let span = select(1.0, BROWNOUT_DROP_SHARE, next < previous);
    let level = mix(previous, next, smoothstep(0.0, span, fract(beat)));
    return mix(BROWNOUT_FLOOR, BROWNOUT_CEILING, level);
}

// Procedural 2D hash for Voronoi glass cracks.
fn hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec2<f32>(dot(p, vec2<f32>(127.1, 311.7)), dot(p, vec2<f32>(269.5, 183.3)));
    return fract(sin(q) * 43758.5453);
}

// Procedural 3D hash, value noise, and 3-octave FBM for soap-film thickness swirls (proto.frag.glsl).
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
        w.z,
    );
}

fn fbm3(p: vec3<f32>) -> f32 {
    var amp = 0.5;
    var sum = 0.0;
    var q = p;
    for (var o = 0; o < 3; o = o + 1) {
        sum += amp * noise3(q);
        q = q * 2.03 + vec3<f32>(1.7, 9.2, 3.1);
        amp *= 0.5;
    }
    return sum / 0.875;
}

// Analytic environment reflected by front and back bubble walls (sky, key sun/window, fill window, ground).
fn env(d: vec3<f32>, key_dir: vec3<f32>, window_scale: f32) -> vec3<f32> {
    let sky = mix(vec3<f32>(0.30, 0.35, 0.43), vec3<f32>(0.09, 0.14, 0.27), pow(max(d.y, 0.0), 0.6));
    let ground = mix(vec3<f32>(0.17, 0.18, 0.19), vec3<f32>(0.07, 0.08, 0.09), pow(max(-d.y, 0.0), 0.5));
    var col = select(ground, sky, d.y >= 0.0);
    if (window_scale > 0.0) {
        let s = max(dot(d, key_dir), 0.0);
        col += vec3<f32>(1.0, 0.97, 0.9) * (pow(s, 900.0) * 30.0 + smoothstep(0.965, 0.985, s) * 2.0) * window_scale;
        let fill_dir = normalize(vec3<f32>(-0.7, 0.45, -0.4));
        let s2 = max(dot(d, fill_dir), 0.0);
        col += vec3<f32>(0.7, 0.8, 1.0) * smoothstep(0.93, 0.96, s2) * 0.6 * window_scale;
    }
    return col;
}

fn film_rgb(cos_i: f32, d_nm: f32) -> vec3<f32> {
    let sin2_i = max(1.0 - cos_i * cos_i, 0.0);
    let cos_t = sqrt(max(1.0 - sin2_i / (FILM_IOR * FILM_IOR), 0.0));
    let ph = FILM_TAU * FILM_IOR * d_nm * cos_t / FILM_WAVELENGTHS_NM;
    let s = sin(ph);
    return s * s;
}

fn schlick(c: f32, f0: f32) -> f32 {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - c, 0.0, 1.0), 5.0);
}

fn film_thickness(n: vec3<f32>, seed_f: f32, time: f32, cloak_shimmer: f32) -> f32 {
    let thickness_nm = glass_style.film_params.x;
    let variation = glass_style.film_params.y;
    let drain_top = glass_style.film_params.z;
    let drain_bottom = glass_style.film_params.w;
    let spd1 = glass_style.swirl_pad.x;
    let spd2 = glass_style.swirl_pad.y;
    let sw = fbm3(n * 2.2 + vec3<f32>(0.0, time * spd1, seed_f * 7.1));
    let sw2 = fbm3(n * 5.0 + vec3<f32>(time * spd2, seed_f * 3.3, 0.0));
    let drain = mix(drain_top, drain_bottom, smoothstep(1.0, -1.0, n.y));
    let swirl_mod = max(1.0 + variation * ((sw - 0.5) * 1.6 + (sw2 - 0.5) * 0.6) + cloak_shimmer, 0.05);
    return thickness_nm * drain * swirl_mod;
}

fn film_reflect(
    n: vec3<f32>,
    cos_i: f32,
    seed_f: f32,
    time: f32,
    use_film: bool,
    cloak_shimmer: f32,
) -> vec3<f32> {
    let f0 = glass_style.reflect_params.x;
    let gain = glass_style.reflect_params.y;
    let fres = schlick(cos_i, f0);
    if (!use_film) {
        return vec3<f32>(clamp(fres, 0.0, 1.0));
    }
    let rgb = film_rgb(cos_i, film_thickness(n, seed_f, time, cloak_shimmer));
    return clamp(gain * fres * rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Computes Voronoi fracture distance.
fn voronoi_cracks(uv: vec2<f32>) -> f32 {
    let g = floor(uv * 8.0);
    let f = fract(uv * 8.0);
    var min_dist = 1.0;

    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let neighbor = vec2<f32>(f32(x), f32(y));
            let point = hash2(g + neighbor);
            let diff = neighbor + point - f;
            min_dist = min(min_dist, length(diff));
        }
    }
    return 1.0 - smoothstep(0.01, 0.04, min_dist);
}

// Share of a shell's height below this fragment: 0 at the base, 1 at the top. A dome stands on its
// centre, so only its upper half counts. UVs cannot give this: Bevy's UV sphere has its poles on Z.
fn construction_height(world_y: f32, center_y: f32, radius: f32, shape_kind: u32) -> f32 {
    let height = (world_y - center_y) / max(radius, 0.001);
    if (shape_kind == 1u) {
        return clamp(height, 0.0, 1.0);
    }
    return clamp(0.5 * (height + 1.0), 0.0, 1.0);
}

// Lower-glass hit glow arriving from a foot-hit ripple up the mist pillar (plan
// 2026-11-28-raised-bubble-mist-pillar D-12, proto.wgsl line 276).
fn lower_glass_hit_glow(g: f32, team: vec3<f32>, screen_down: f32, edge: f32) -> vec3<f32> {
    let _edge = edge;
    return team * (1.6 * g * smoothstep(-0.3, 0.9, screen_down));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let view_dir = normalize(view.world_position - in.world_position.xyz);
    let rd = -view_dir;
    let normal = normalize(in.world_normal);
    let n_dot_v = max(dot(normal, view_dir), 0.0);

    // 1. Camera View-Plane Basis (Constant across viewport from view.world_from_view matrix)
    let screen_right = normalize(view.world_from_view[0].xyz);
    let screen_up = normalize(view.world_from_view[1].xyz);
    let screen_forward = -normalize(view.world_from_view[2].xyz);

    // Exact sphere center in world space (without reading bubble.world_pos).
    let sphere_center = in.world_position.xyz - normal * bubble.radius;
    let p_rel = in.world_position.xyz - view.world_position;
    let c_rel = sphere_center - view.world_position;

    // Optical depth along camera optical axis
    let z_p = max(dot(p_rel, screen_forward), 0.001);
    let z_c = max(dot(c_rel, screen_forward), 0.001);

    // Project fragment onto camera plane at depth z_c (plane through sphere center perpendicular to screen_forward)
    let p_screen_at_zc = p_rel * (z_c / z_p) - c_rel;
    let screen_disk = vec2<f32>(
        dot(p_screen_at_zc, screen_right),
        -dot(p_screen_at_zc, screen_up)
    ) / max(bubble.radius, 0.001);

    var disk: vec2<f32>;
    var r2: f32;
    var r: f32;

    if (bubble.shape_kind == 0u) {
        // Mobile Units: Discard perspective-stretched elliptical ears outside true 1:1 screen-space circle!
        let screen_r2 = dot(screen_disk, screen_disk);
        if (screen_r2 > 1.0) {
            discard;
        }
        disk = screen_disk;
        r2 = screen_r2;
        r = sqrt(r2);
    } else {
        // Building Domes: Grounded 3D hemisphere projection
        disk = vec2<f32>(dot(normal, screen_right), -dot(normal, screen_up));
        r2 = clamp(1.0 - n_dot_v * n_dot_v, 0.0, 1.0);
        r = sqrt(r2);
    }

    let disk_dir = select(vec2<f32>(1.0, 0.0), disk / max(length(disk), 0.0001), length(disk) > 0.0001);
    let flat = select(0.0, clamp(shell.driven.w, 0.0, 1.0), bubble.shape_kind == 0u);

    // 2. Lens warp & flipbook sampling (trusting baked atlas alpha; zero runtime chroma key).
    let z_lens = sqrt(max(1.0 - r2, 0.0));
    var lens_scale = 0.48;
    if ((bubble.feature_flags & FLAG_INNER_WARP) != 0u) {
        let warped = mix(0.48, mix(0.48, 0.35, z_lens), glass_style.cue_edge.y);
        lens_scale = mix(warped, 0.48, flat);
    }
    var lens_uv = vec2<f32>(0.5, 0.5) + disk * lens_scale;

    let heading_dir = vec3<f32>(cos(bubble.heading_angle_rad), 0.0, sin(bubble.heading_angle_rad));
    if (dot(heading_dir, screen_right) < 0.0) {
        lens_uv.x = 1.0 - lens_uv.x;
    }

    var scanline_mult = 1.0;
    if ((bubble.feature_flags & FLAG_CRT_GLITCH) != 0u) {
        if (bubble.hp_ratio < 0.50) {
            scanline_mult = 0.85 + 0.15 * sin(lens_uv.y * 240.0);
        }
        if (bubble.hp_ratio < 0.35) {
            scanline_mult *= brownout(globals.time, bubble.seed);
        }
    }

    let flipbook = flipbook_select(
        flipbook_clock.now,
        bubble.anim_origin,
        bubble.frame_base,
        bubble.anim_period,
        bubble.frame_count,
        bubble.anim_mode,
        bubble.anim_offset,
    );
    var media_rgba = sample_media(lens_uv, flipbook.layer);
    let blend_frames = (bubble.feature_flags & FLAG_FRAME_BLEND) != 0u
        && (bubble.anim_mode & ANIM_MODE_MASK) == ANIM_MODE_LOOP
        && (bubble.anim_mode & ANIM_BLEND_BIT) != 0u
        && bubble.anim_period != 0u
        && bubble.frame_count != 0u;
    if (blend_frames) {
        let weight = f32(flipbook.blend_numerator) / f32(flipbook.blend_denominator);
        media_rgba = mix(media_rgba, sample_media(lens_uv, flipbook.next_layer), weight);
    }
    var video_color = media_rgba.rgb * exp2(bubble.optics_media.x) * scanline_mult;

    let is_cloaked = ((bubble.feature_flags & FLAG_CLOAKED) != 0u) || (bubble.cloaked == 1u);
    var cloak_shimmer = 0.0;
    var cloak_veil = 0.0;
    if (is_cloaked) {
        cloak_shimmer = 0.35 * sin(globals.time * 10.0 + in.world_position.y * 5.0);
        if (shell.driven.x < 0.5) {
            cloak_veil = 0.85;
        }
    }
    let veil = clamp(max(shell.shape.y, cloak_veil), 0.0, 1.0);
    let edge = glass_style.cue_edge.zw;
    var ma = media_rgba.a * (1.0 - smoothstep(edge.x, edge.y, r)) * (1.0 - veil);

    // 3. Progressive Construction Scanline Fill
    if (bubble.anim_state == 0u) {
        let fill_height = construction_height(in.world_position.y, sphere_center.y, bubble.radius, bubble.shape_kind);
        if (fill_height > bubble.build_progress) {
            let grid_line = step(0.92, fract(fill_height * 20.0)) + step(0.92, fract(in.uv.x * 20.0));
            video_color = vec3<f32>(0.1, 0.6, 1.0) * min(grid_line, 1.0);
            ma = max(ma, 0.35 + 0.55 * min(grid_line, 1.0));
        } else if (abs(fill_height - bubble.build_progress) < 0.02) {
            video_color += vec3<f32>(1.0, 0.9, 0.4) * 0.8;
            ma = max(ma, 0.85);
        }
    }

    // 4. Effect shell tint & soil stain
    var soil_stain = 0.0;
    var soil_rgb = vec3<f32>(0.0);
    if (shell.tint.a > 0.0) {
        let shade = dot(video_color, vec3<f32>(0.2126, 0.7152, 0.0722));
        let tinted = shell.tint.rgb * (0.35 + 0.65 * min(shade * 2.0, 1.0));
        video_color = mix(video_color, tinted, shell.tint.a);
    }
    if (shell.shape.z > 0.0) {
        let cracks = voronoi_cracks(in.uv * 5.0);
        let above = in.world_position.y - shell.shape.w;
        let ragged = above + (voronoi_cracks(in.uv * 2.0) - 0.5) * 0.3 * shell.shape.z;
        soil_stain = 1.0 - smoothstep(0.0, shell.shape.z, ragged);
        soil_rgb = shell.tint.rgb * (1.0 - 0.45 * cracks);
    }

    // 5. Physical Soap-Film Reflection (Front & Analytic Back Wall)
    let key_dir = select(
        normalize(vec3<f32>(0.45, 0.8, 0.35)),
        normalize(bubble.optics_light.xyz),
        length(bubble.optics_light.xyz) > 0.0001,
    );
    let has_glare = (bubble.feature_flags & FLAG_GLARE) != 0u;
    let window_scale = select(0.0, 1.0 - clamp(shell.driven.y, 0.0, 1.0), has_glare);
    let use_film = (bubble.feature_flags & FLAG_FRESNEL) != 0u;
    let seed_f = hash_unit(bubble.seed) * 17.0;

    let front = env(reflect(rd, normal), key_dir, window_scale)
        * film_reflect(normal, n_dot_v, seed_f, globals.time, use_film, cloak_shimmer);

    // Analytic back-wall hit along view ray through sphere: t1 = t0 + 2 * R * n_dot_v.
    let t_span = 2.0 * bubble.radius * n_dot_v;
    let pb = in.world_position.xyz + rd * t_span;
    let n_b = normalize(pb - sphere_center);
    let cos_b = max(dot(rd, n_b), 0.0);
    let has_back = (bubble.shape_kind == 0u) || (pb.y >= sphere_center.y);
    let back_raw = env(reflect(rd, -n_b), key_dir, window_scale)
        * film_reflect(n_b, cos_b, seed_f + 0.5, globals.time, use_film, cloak_shimmer)
        * glass_style.reflect_params.w;
    let back = select(vec3<f32>(0.0), back_raw, has_back);

    let team_cue = glass_style.cue_edge.x;
    let team_tint = mix(
        vec3<f32>(1.0),
        bubble.team_color.rgb * 1.4 + vec3<f32>(0.15),
        clamp(team_cue * 0.7, 0.0, 1.0),
    );
    let lower = smoothstep(-0.1, 0.9, disk.y)
        * smoothstep(0.5, edge.y, r)
        * (1.0 - smoothstep(edge.y, 1.0, r));
    let team_lower_glow = bubble.team_color.rgb * (team_cue * 0.22 * lower) * (1.0 - flat);
    let body_hit_glow = lower_glass_hit_glow(shell.body.x, bubble.team_color.rgb, disk.y, r)
        * (1.0 - flat);

    // 6. Tactical Signals on the Film
    var direction_stripe = vec3<f32>(0.0);
    if (bubble.shape_kind == 0u && (bubble.feature_flags & FLAG_FACING_STRIPE) != 0u) {
        let heading_2d = normalize(vec2<f32>(dot(heading_dir, screen_right), -dot(heading_dir, screen_up)));
        let align = dot(disk_dir, heading_2d);
        let rim_annulus = smoothstep(0.92, 0.96, r) * (1.0 - smoothstep(0.98, 0.998, r));
        let angular_arc = smoothstep(0.65, 0.96, align);
        let pulse = sin(globals.time * 5.0 - (1.0 - align) * 4.0) * 0.25 + 0.75;
        let nose_accent = angular_arc * rim_annulus * (0.7 + 0.3 * pulse);
        direction_stripe = mix(bubble.team_color.rgb, vec3<f32>(1.0, 1.0, 1.0), 0.40)
            * nose_accent * bubble.optics_signals.z;
    }

    var aim_glow = vec3<f32>(0.0);
    if (bubble.is_attacking == 1u && (bubble.feature_flags & FLAG_ATTACK_APERTURE) != 0u) {
        let aim_dir = vec3<f32>(cos(bubble.aim_angle_rad), 0.0, sin(bubble.aim_angle_rad));
        let aim_dot = dot(normal, aim_dir);
        let ring_aperture = 1.0 - smoothstep(0.008, 0.035, abs(aim_dot - 0.72));
        let core_aperture = smoothstep(0.94, 0.99, aim_dot);
        aim_glow = vec3<f32>(1.0, 0.35, 0.15) * (ring_aperture + core_aperture * 0.45) * bubble.optics_signals.w;
    }

    var crack_darken = 1.0;
    var crack_glow = vec3<f32>(0.0);
    if ((bubble.feature_flags & FLAG_CRACKS) != 0u && bubble.hp_ratio < 0.75) {
        let crack_mask = voronoi_cracks(in.uv * 3.0);
        crack_darken = 1.0 - crack_mask * 0.7 * (1.0 - flat);
        if (bubble.hp_ratio < 0.35) {
            let flicker = sin(globals.time * 60.0) * 0.5 + 0.5;
            crack_glow = vec3<f32>(1.0, 0.25, 0.05) * crack_mask * (0.35 + flicker * 0.45);
        }
    }

    var shield_surge = vec3<f32>(0.0);
    if (bubble.shield_hit_flash > 0.0) {
        let wave = 0.45 + (1.0 - bubble.shield_hit_flash) * 0.50;
        let ring = 1.0 - smoothstep(0.018, 0.060, abs(r - wave));
        shield_surge = vec3<f32>(0.2, 0.85, 1.0) * ring
            * bubble.shield_hit_flash * bubble.optics_glare.z;
    }

    var hull_surge = vec3<f32>(0.0);
    if (bubble.hull_hit_flash > 0.0) {
        let impact = vec3<f32>(cos(bubble.hull_hit_angle_rad), 0.0, sin(bubble.hull_hit_angle_rad));
        let lobe = pow(smoothstep(cos(bubble.optics_glare.w), 1.0, dot(normal, impact)), 3.0);
        hull_surge = vec3<f32>(1.0, 0.32, 0.08) * lobe
            * bubble.hull_hit_flash * bubble.optics_glare.z;
    }

    var boost_glow = vec3<f32>(0.0);
    if (bubble.shape_kind == 0u && (bubble.feature_flags & FLAG_SPEED_BOOSTED) != 0u
        && shell.driven.x < 0.5) {
        let heading_2d = normalize(vec2<f32>(dot(heading_dir, screen_right), -dot(heading_dir, screen_up)));
        let trailing = smoothstep(0.15, 0.90, -dot(disk_dir, heading_2d));
        let pulse = 0.75 + 0.25 * sin(globals.time * 14.0);
        boost_glow = vec3<f32>(1.0, 0.62, 0.14) * trailing * smoothstep(0.80, 0.96, r)
            * pulse * bubble.optics_signals.z;
    }

    var selection_glow = vec3<f32>(0.0);
    let is_selected = ((bubble.feature_flags & FLAG_SELECTED) != 0u) || (bubble.selected == 1u);
    if (is_selected) {
        let pulse = 0.85 + 0.15 * sin(6.0 * globals.time);
        let rim_band = smoothstep(edge.x, edge.y, r) * (1.0 - smoothstep(edge.y, 1.0, r));
        selection_glow = mix(bubble.team_color.rgb, vec3<f32>(1.0), 0.25)
            * pulse * rim_band * bubble.optics_signals.x * (1.0 - flat);
    }

    let signals = direction_stripe * (1.0 - flat) + aim_glow + crack_glow + shield_surge + hull_surge
        + boost_glow + selection_glow;
    let signal_peak = max(signals.r, max(signals.g, signals.b));
    let bounded_signals = signals / (1.0 + signal_peak);

    // 7. Premultiplied Composite & Burrowed Flat Disc
    let refl = (back * (1.0 - ma) + front)
        * team_tint
        * glass_style.reflect_params.z
        * (1.0 - flat);
    let bubble_rgb = (video_color * ma + refl) * crack_darken
        + team_lower_glow
        + body_hit_glow
        + bounded_signals;
    let bubble_alpha = ma;

    let edge_fade = 1.0 - smoothstep(0.94, 1.0, r);
    let media_alpha = (1.0 - smoothstep(0.82, 0.96, r)) * edge_fade * (1.0 - veil);
    let ao_mask = exp(-pow((r - 0.87) / 0.09, 2.0)) * edge_fade * 0.26;
    let team_glow_gauss = exp(-pow((r - 0.85) / 0.12, 2.0)) * edge_fade;
    let washed_team = mix(bubble.team_color.rgb, vec3<f32>(0.78, 0.82, 0.86), 0.38);
    let flat_alpha = clamp(media_alpha + (1.0 - media_alpha) * (ao_mask + team_glow_gauss * 0.28), 0.0, 1.0);
    let premul_flat = video_color * media_alpha
        + vec3<f32>(0.01) * ao_mask * (1.0 - media_alpha)
        + washed_team * (team_glow_gauss * 0.26);
    let flat_rgb = premul_flat + bounded_signals * edge_fade;

    var final_rgb = mix(bubble_rgb, flat_rgb, flat);
    var final_alpha = mix(bubble_alpha, flat_alpha, flat);

    if (shell.rim.a > 0.0) {
        let outline = smoothstep(0.78, 0.97, r) * (1.0 - smoothstep(0.985, 1.0, r));
        final_rgb += shell.rim.rgb * shell.rim.a * outline;
        final_alpha = max(final_alpha, shell.rim.a * outline * 0.6);
    }
    if (soil_stain > 0.0) {
        final_rgb = mix(final_rgb, soil_rgb * 0.8, soil_stain);
        final_alpha = mix(final_alpha, 0.8, soil_stain);
    }

    var output = vec4<f32>(max(final_rgb, vec3<f32>(0.0)), clamp(final_alpha, 0.0, 1.0));
#ifdef TONEMAP_IN_SHADER
    // Non-HDR targets need the same grading/tonemapping contract as Bevy PBR.
    // AlphaMode::Premultiplied expects already-weighted output.rgb and passes it straight through.
    output = tone_mapping(output, view.color_grading);
#endif
    return output;
}
