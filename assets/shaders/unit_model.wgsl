// assets/shaders/unit_model.wgsl
// A unit's rigged model (client::unit_models): the vertex stage poses it from baked joint matrices,
// the fragment stage lights its painted colours as the map is lit and adds what the player must
// read: the owner's colour along its outline, the blink of a hit, low health, the effects' tint.
//
// The shadow maps' stage uses the same vertex stage, without what only colours need. With COVERED it draws the part of
// a unit that higher ground covers, as a faint shape in the owner's colour.
//
// Model space is metres, +X ahead, +Y up, the feet at the origin.

#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
}
#import "shaders/unit_model_instance.wgsl"::{ModelInstance, model_slot, model_world}
#ifdef PREPASS_PIPELINE
#import bevy_pbr::prepass_io::VertexOutput
#else
#import "shaders/bubble_still.wgsl"::{StillLook, still_tear, still_in}
#import bevy_pbr::{
    pbr_types,
    pbr_functions::{apply_pbr_lighting, calculate_view, main_pass_post_lighting_processing},
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
}
#endif

// client::unit_models::material::ModelLookGpu.
struct ModelLook {
    grade: vec4<f32>,            // exposure factor, saturation, light of its own, joints of a pose
    rim: vec4<f32>,              // strength, exponent, radii of the bubble that a metre takes, unused
};

@group(2) @binding(0) var<uniform> look: ModelLook;
@group(2) @binding(1) var<storage, read> instances: array<ModelInstance>;
// Three rows a joint, joint by joint, pose by pose (client::unit_models::file).
@group(2) @binding(2) var<storage, read> joints: array<vec4<f32>>;
@group(2) @binding(3) var atlas: texture_2d<f32>;
@group(2) @binding(4) var atlas_sampler: sampler;
#ifndef PREPASS_PIPELINE
// client::bubble_look::STILL_LOOKS_BUFFER; the cues are alike in all three.
@group(2) @binding(5) var<storage, read> still_looks: array<StillLook, 3>;
#endif

struct ModelVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
#ifndef PREPASS_PIPELINE
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) paint: vec4<f32>,   // square root of a colour, share of the atlas in its place
    @location(4) finish: vec4<f32>,  // roughness, light of its own in eighths, unused
#endif
    @location(5) joints: vec4<u32>,
    @location(6) weights: vec4<f32>,
};

// How far the covered shape is drawn towards the eye, in world units: more than a model's depth, so
// that no part of a model covers another, and less than a cliff.
const COVERED_LEAN: f32 = 1.4;
const COVERED_OPACITY: f32 = 0.55;

// A model is taller than its bubble, and the health bar hangs where its head is. So the part that comes
// nearer to the eye than MODEL_KNEE, in radii in front of the bubble's middle, takes a depth between that and
// MODEL_NEAREST, in its own order: the bar (client::indicators::BAR_HEIGHT) stands at least 0.85 in front
// anywhere in the view, and the unit's shots lie between the two (MODEL_SHOT_DEPTH in bubble_dome.wgsl).
const MODEL_KNEE: f32 = 0.3;
const MODEL_NEAREST: f32 = 0.75;
// How far above the feet a part is taken to stand at least, in radii: clear of the ground.
const MODEL_FOOT_LIFT: f32 = 0.05;

struct Placed {
    world: vec4<f32>,
    normal: vec3<f32>,
};

// One row of the vertex's joint matrix in `pose`.
fn pose_rows(in: ModelVertex, pose: u32) -> mat3x4<f32> {
    let first = pose * u32(look.grade.w);
    var rows = mat3x4<f32>(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0));
    for (var i = 0u; i < 4u; i++) {
        if (in.weights[i] > 0.0) {
            let at = (first + in.joints[i]) * 3u;
            rows += in.weights[i] * mat3x4<f32>(joints[at], joints[at + 1u], joints[at + 2u]);
        }
    }
    return rows;
}

fn placed(in: ModelVertex, instance: ModelInstance, slot: u32) -> Placed {
    var rows = pose_rows(in, instance.poses.y);
    if (instance.share < 1.0 && instance.poses.x != instance.poses.y) {
        rows = pose_rows(in, instance.poses.x) * (1.0 - instance.share) + rows * instance.share;
    }
    let world_from_local = mesh_functions::get_world_from_local(in.instance_index);
    var out: Placed;
    out.world = model_world(world_from_local, slot, vec4<f32>(in.position, 1.0) * rows);
#ifndef PREPASS_PIPELINE
    let normal = vec4<f32>(in.normal, 0.0) * rows;
    out.normal = normalize(
        normalize(world_from_local[0].xyz) * normal.x
            + vec3<f32>(0.0, 1.0, 0.0) * normal.y
            + normalize(world_from_local[2].xyz) * normal.z,
    );
#endif
    return out;
}

// The point whose depth the model has at `world`, on the same line towards the eye. `foot` is the point
// between its feet. A part behind the knee, or one that would sink into the ground, keeps its own.
fn depth_point(world: vec3<f32>, foot: vec3<f32>, radius: f32) -> vec3<f32> {
    let middle = foot + vec3<f32>(0.0, radius, 0.0);
    let toward = normalize(view.world_position - middle);
    let offset = (world - middle) / radius;
    let near = dot(offset, toward);
    let aside = offset - toward * near;
    let room = MODEL_NEAREST - MODEL_KNEE;
    let pressed = MODEL_KNEE + room * (1.0 - exp(-max(near - MODEL_KNEE, 0.0) / room));
    let clear_of_ground = (MODEL_FOOT_LIFT - 1.0 - aside.y) / max(toward.y, 0.1);
    return middle + radius * (aside + toward * min(near, max(pressed, clear_of_ground)));
}

// `world`, a point of the model, in clip space with that depth. The depth prepass of the camera must say
// the same as the main pass; a directional light's view keeps the true depth, for its shadows.
fn model_clip(world: vec3<f32>, world_from_local: mat4x4<f32>) -> vec4<f32> {
    var clip = position_world_to_clip(world);
    if (view.clip_from_view[3].w != 1.0) {
        let radius = length(world_from_local[0].xyz) / look.rim.z;
        let own = position_world_to_clip(depth_point(world, world_from_local[3].xyz, radius));
        clip.z = own.z / own.w * clip.w;
    }
    return clip;
}

#ifdef PREPASS_PIPELINE

@vertex
fn vertex(in: ModelVertex) -> VertexOutput {
    let slot = model_slot(mesh_functions::get_world_from_local(in.instance_index));
    let place = placed(in, instances[slot], slot);
    var out: VertexOutput;
    out.world_position = place.world;
    out.position = model_clip(place.world.xyz, mesh_functions::get_world_from_local(in.instance_index));
#ifdef DEPTH_CLAMP_ORTHO
    out.clip_position_unclamped = out.position;
    out.position.z = min(out.position.z, 1.0);
#endif
#ifdef VERTEX_UVS_A
    out.uv = vec2<f32>(0.0);
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = in.instance_index;
#endif
    return out;
}

#else

struct ModelVaryings {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) paint: vec4<f32>,
    @location(4) finish: vec2<f32>,
    @location(5) @interpolate(flat) slot: u32,
    @location(6) @interpolate(flat) ball: vec4<f32>, // the bubble's middle and radius, world space
};

@vertex
fn vertex(in: ModelVertex) -> ModelVaryings {
    let slot = model_slot(mesh_functions::get_world_from_local(in.instance_index));
    let place = placed(in, instances[slot], slot);
    var out: ModelVaryings;
    out.world_position = place.world;
#ifdef COVERED
    let towards_eye = normalize(view.world_position - place.world.xyz);
    out.position = position_world_to_clip(place.world.xyz + towards_eye * COVERED_LEAN);
#else
    out.position = model_clip(place.world.xyz, mesh_functions::get_world_from_local(in.instance_index));
#endif
    out.world_normal = place.normal;
    out.uv = in.uv;
    out.paint = in.paint;
    out.finish = in.finish.xy;
    out.slot = slot;
    let world_from_local = mesh_functions::get_world_from_local(in.instance_index);
    let radius = length(world_from_local[0].xyz) / look.rim.z;
    out.ball = vec4<f32>(world_from_local[3].xyz + vec3<f32>(0.0, radius, 0.0), radius);
    return out;
}

const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);
const HULL_INK: vec3<f32> = vec3<f32>(1.0, 0.03, 0.01);
const TEAR_LIGHT: vec3<f32> = vec3<f32>(1.0, 0.9, 0.75);

// The tear a hit opens in the hull (still_tear), on the body itself: x its coverage, y that of its dark edge.
fn hull_tear(world: vec3<f32>, ball: vec4<f32>, seed: f32) -> vec2<f32> {
    let offset = (world - ball.xyz) / ball.w;
    let at = vec2<f32>(dot(offset, view.world_from_view[0].xyz), -dot(offset, view.world_from_view[1].xyz));
    let depth = -(view.view_from_world * vec4<f32>(ball.xyz, 1.0)).z;
    let pixel = 2.0 * depth / (view.clip_from_view[1][1] * view.viewport.w * ball.w);
    let half = clamp(still_looks[2].struck.w, 1.3 * pixel, 3.0 * pixel);
    let tear = still_tear(at, seed, half);
    return vec2<f32>(still_in(tear, pixel), still_in(tear - 1.2 * pixel, pixel));
}

// A threshold in (0, 1) that differs between neighbouring pixels: a 4 by 4 ordered pattern.
fn dither(at: vec2<f32>) -> f32 {
    var ranks = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    let p = vec2<u32>(at) % 4u;
    return (ranks[p.y * 4u + p.x] + 0.5) / 16.0;
}

@fragment
fn fragment(in: ModelVaryings, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let instance = instances[in.slot];
    let painted = textureSample(atlas, atlas_sampler, in.uv).rgb;
#ifdef COVERED
    let shade = 0.35 + 0.65 * dot(painted, LUMA);
    return vec4<f32>(instance.owner.rgb * shade, COVERED_OPACITY);
#else
    if (dither(in.position.xy) > instance.owner.a) {
        discard;
    }
    var base = mix(in.paint.rgb * in.paint.rgb, painted, in.paint.a);
    base = max(mix(vec3<f32>(dot(base, LUMA)), base, look.grade.y), vec3<f32>(0.0)) * look.grade.x;
    var glow = in.finish.y * 8.0;
    // Low health: the body goes dark, and so do its lights.
    let danger = instance.state.z;
    base = mix(base, base * 0.3, 0.75 * danger);
    glow *= 1.0 - 0.8 * danger;
    base = mix(base, instance.tint.rgb * (0.35 + 0.65 * min(2.0 * dot(base, LUMA), 1.0)), instance.tint.a);
    // A hit on the hull inks the body, lights it and tears it open. One the shield takes leaves the body as it is:
    // it shows on the shell around it (still_struck_shell).
    let hit = instance.state.x;
    base = mix(base, HULL_INK * (0.25 + 0.75 * dot(base, LUMA)), 0.7 * hit);
    var torn = vec2<f32>(0.0);
    if (hit > 0.0) {
        torn = hull_tear(in.world_position.xyz, in.ball, 0.0) * min(1.0, 2.5 * hit);
        base = mix(base, vec3<f32>(0.02, 0.003, 0.0), 0.9 * torn.y);
    }

    var pbr = pbr_types::pbr_input_new();
    pbr.material.base_color = vec4<f32>(base, 1.0);
    pbr.material.perceptual_roughness = clamp(in.finish.x, 0.5, 1.0);
    pbr.material.metallic = 0.0;
    pbr.frag_coord = in.position;
    pbr.world_position = in.world_position;
    pbr.is_orthographic = view.clip_from_view[3].w == 1.0;
    pbr.V = calculate_view(in.world_position, pbr.is_orthographic);
    let facing = normalize(in.world_normal) * select(-1.0, 1.0, front);
    pbr.N = facing;
    pbr.world_normal = facing;
    pbr.flags = MESH_FLAGS_SHADOW_RECEIVER_BIT;
    let rim = pow(1.0 - clamp(dot(facing, pbr.V), 0.0, 1.0), look.rim.y) * look.rim.x;
    // The fourth channel keeps the camera's exposure off light that is given in display units.
    pbr.material.emissive = vec4<f32>(base * (look.grade.z + glow) + HULL_INK * 0.35 * hit * (1.0 - torn.y) + TEAR_LIGHT * torn.x + instance.owner.rgb * rim, 0.0);
    let lit = apply_pbr_lighting(pbr);
    return vec4<f32>(main_pass_post_lighting_processing(pbr, lit).rgb, 1.0);
#endif
}

#endif
