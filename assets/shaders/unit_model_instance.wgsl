// assets/shaders/unit_model_instance.wgsl
// What tells one unit's model and ring from the next (client::unit_models::material): its row of the
// shared buffer, found by the scale of its transform. Importers name this module by its asset path
// and declare the buffer themselves.

// client::unit_models::material::ModelInstanceGpu, field for field.
struct ModelInstance {
    poses: vec2<u32>,            // shown at share 0 and at share 1
    share: f32,
    signs: u32,                  // client::bubble_look::still_sign, and the selection
    owner: vec4<f32>,            // linear RGB, share of the model that is drawn
    tint: vec4<f32>,             // the effects' tint, linear RGB, its share
    state: vec4<f32>,            // hull's hit, shield's hit, low health, progress (below 0: none)
};

const SIGN_MOVING: u32 = 2u;
const SIGN_CRYSTAL: u32 = 4u;
const SIGN_GAS: u32 = 8u;
const SIGN_ANCHORED: u32 = 16u;
const SIGN_CHANNEL: u32 = 32u;
const SIGN_HIDDEN: u32 = 256u;
const SIGN_SELECTED: u32 = 65536u;

// The row a transform names: its height is one more than the row times its width
// (client::unit_models::material::slot_scale).
fn model_slot(world_from_local: mat4x4<f32>) -> u32 {
    let ratio = length(world_from_local[1].xyz) / max(length(world_from_local[0].xyz), 1e-9);
    return u32(max(ratio + 0.5, 1.0)) - 1u;
}

// `local` of a model with that row, in world space.
fn model_world(world_from_local: mat4x4<f32>, slot: u32, local: vec3<f32>) -> vec4<f32> {
    let level = vec3<f32>(local.x, local.y / f32(slot + 1u), local.z);
    return vec4<f32>((world_from_local * vec4<f32>(level, 1.0)).xyz, 1.0);
}
