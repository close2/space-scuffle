// assets/shaders/unit_ring.wgsl
// The ring at the feet of a unit's model (client::unit_models): whose it is and what it does.
// It lies on the ground under the model and is drawn before every bubble.
// - The line is the owner's colour; broken, the unit is cloaked or burrowed; a light line inside it,
//   it is selected.
// - A nose ahead: it moves. Four feet: it is anchored. A blue gem or a green drop: its load. A ring
//   that fills around it: a cast or a change of mode; two arcs that chase each other on its track: a channel.
// These are the still looks' signs (bubble_still.wgsl), laid on the ground.
// Coordinates are radii of the unit's bubble: x ahead, y to its right hand.

#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip,
}
#ifdef TONEMAP_IN_SHADER
#import bevy_core_pipeline::tonemapping::tone_mapping
#endif
#import "shaders/unit_model_instance.wgsl"::{
    ModelInstance, model_slot, model_world,
    SIGN_MOVING, SIGN_CRYSTAL, SIGN_GAS, SIGN_ANCHORED, SIGN_CHANNEL, SIGN_HIDDEN, SIGN_SELECTED,
}

#import "shaders/bubble_still.wgsl"::{StillLook, StillColor, still_channel}

// client::unit_models::material::RingLookGpu.
struct RingLook {
    line: vec4<f32>,             // radius, width, least width in pixels, length of the nose
    body: vec4<f32>,             // opacity of the fill, darkness at the feet, unused
};

@group(2) @binding(0) var<uniform> look: RingLook;
@group(2) @binding(1) var<storage, read> instances: array<ModelInstance>;
// client::bubble_look::STILL_LOOKS_BUFFER; the cues are alike in all three.
@group(2) @binding(2) var<storage, read> still_looks: array<StillLook, 3>;
// client::flipbook_clock: the presented time in 1/1024 simulation tick comes first.
@group(2) @binding(3) var<storage, read> flipbook_clock: vec4<u32>;

// How far the quad reaches, in radii (client::unit_models::present::RING_REACH).
const REACH: f32 = 1.8;

struct RingVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
};

struct RingVaryings {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) slot: u32,
    @location(2) @interpolate(flat) camera_side: vec2<f32>,
};

@vertex
fn vertex(in: RingVertex) -> RingVaryings {
    let world_from_local = mesh_functions::get_world_from_local(in.instance_index);
    var out: RingVaryings;
    out.slot = model_slot(world_from_local);
    out.at = in.position.xz * REACH;
    // Where the camera stands, in the ring's own axes: loads lie on that side, free of the model.
    let back = view.world_from_view[2].xyz;
    let near = vec2<f32>(dot(back, world_from_local[0].xyz), dot(back, world_from_local[2].xyz));
    out.camera_side = normalize(near + vec2<f32>(1e-5, 0.0));
    let world = model_world(world_from_local, out.slot, in.position);
    out.position = position_world_to_clip(world.xyz);
    return out;
}

// `top` of `alpha` over the premultiplied `below`.
fn over(top: vec3<f32>, alpha: f32, below: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(top * alpha + below.rgb * (1.0 - alpha), alpha + below.a * (1.0 - alpha));
}

// Coverage of the inside of a signed `distance`, softened over a pixel.
fn inside(distance: f32, pixel: f32) -> f32 {
    return 1.0 - smoothstep(-0.5 * pixel, 0.5 * pixel, distance);
}

@fragment
fn fragment(in: RingVaryings) -> @location(0) vec4<f32> {
    let instance = instances[in.slot];
    let signs = instance.signs;
    let owner = instance.owner.rgb;
    let p = in.at;
    let r = length(p);
    let pixel = max(fwidth(r), 1e-4);
    let turn = fract(atan2(p.y, p.x) / 6.2831853);
    let radius = look.line.x;
    let half = 0.5 * max(look.line.y, look.line.z * pixel);

    var out = vec4<f32>(0.0);
    let hidden = (signs & SIGN_HIDDEN) != 0u;
    let body = select(1.0, 0.4, hidden);
    out = over(vec3<f32>(0.0), look.body.y * body * (1.0 - smoothstep(0.2, radius, r)), out);
    out = over(owner * 0.8, look.body.x * body * inside(r - radius, pixel), out);

    if ((signs & SIGN_ANCHORED) != 0u) {
        let corner = abs(p);
        let diagonal = vec2<f32>(corner.x + corner.y, corner.y - corner.x) * 0.70710678;
        let foot = max(abs(diagonal.y) - 0.14, max(diagonal.x - radius - 0.25, radius - 0.1 - diagonal.x));
        out = over(vec3<f32>(0.05), inside(foot - 1.2 * pixel, pixel), out);
        out = over(vec3<f32>(0.35, 0.37, 0.4), inside(foot, pixel), out);
    }
    var line = inside(abs(r - radius) - half, pixel);
    if (hidden) {
        let dash = fract((turn + globals.time * 0.04) * 8.0);
        line *= smoothstep(0.0, 0.12, 0.31 - abs(dash - 0.5));
    }
    var edge = abs(r - radius) - half;
    if ((signs & SIGN_MOVING) != 0u) {
        // The line runs out into a point ahead.
        let nose = max(abs(p.y) * 0.8 + p.x * 0.6 - 0.6 * (radius + half + look.line.w), radius - p.x - 0.25);
        let pointed = max(nose, radius - r);
        edge = min(edge, pointed);
        line = max(line, inside(pointed, pixel));
    }
    // A dark edge parts it from bright ground.
    out = over(vec3<f32>(0.01), 0.55 * inside(edge - 1.2 * pixel, pixel) * select(1.0, 0.0, hidden), out);
    out = over(owner, line, out);
    if ((signs & SIGN_SELECTED) != 0u) {
        let inner = abs(r - radius + 2.4 * half) - max(0.8 * half, 0.6 * pixel);
        out = over(vec3<f32>(0.95, 1.0, 0.95), inside(inner, pixel), out);
    }

    let light = vec3<f32>(0.9, 1.9, 2.0);
    let track = max(0.08, 1.1 * pixel);
    let outer = abs(r - radius - 0.24) - track;
    if (instance.state.w >= 0.0) {
        out = over(vec3<f32>(0.01, 0.012, 0.02), 0.75 * inside(outer - pixel, pixel), out);
        out = over(light, inside(outer, pixel) * step(turn, instance.state.w), out);
    } else if ((signs & SIGN_CHANNEL) != 0u) {
        let cues = still_looks[2];
        let period = max(u32(cues.work.z * 25600.0), 1u);
        let phase = f32(flipbook_clock.x % period) / f32(period);
        let arcs = still_channel(r - radius - 0.24, track, turn, phase, pixel, cues);
        out = vec4<f32>(arcs.color + out.rgb * (1.0 - arcs.alpha), arcs.alpha + out.a * (1.0 - arcs.alpha));
    }
    if ((signs & (SIGN_CRYSTAL | SIGN_GAS)) != 0u) {
        let across = vec2<f32>(-in.camera_side.y, in.camera_side.x);
        let q = vec2<f32>(dot(p, across), dot(p, in.camera_side) - radius - 0.15);
        let crystal = (signs & SIGN_CRYSTAL) != 0u;
        let gem = select(length(q) - 0.3, (abs(q.x) * 1.45 + abs(q.y) * 0.8) / 1.66 - 0.27, crystal);
        let tone = select(vec3<f32>(0.1, 0.8, 0.15), vec3<f32>(0.05, 0.45, 1.0) * select(0.62, 1.15, q.x < 0.0), crystal);
        let shine = 1.0 - smoothstep(0.0, 0.16, length(q + vec2<f32>(0.1, 0.12)));
        out = over(vec3<f32>(0.01), inside(gem - 1.3 * pixel, pixel), out);
        out = over(mix(tone, vec3<f32>(1.0), 0.75 * shine), inside(gem, pixel), out);
    }
    if (out.a < 0.004) {
        discard;
    }
#ifdef TONEMAP_IN_SHADER
    out = vec4<f32>(tone_mapping(vec4<f32>(out.rgb / out.a, 1.0), view.color_grading).rgb * out.a, out.a);
#endif
    return out;
}
