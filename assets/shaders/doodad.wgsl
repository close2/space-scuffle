// Doodad sprites (plan docs/plans/2026-12-16-map-look.md D-10): one mesh per map whose quads all
// start at their anchors; the vertex shader turns each quad to face the camera, bends foliage in
// the wind and collapses a quad whose anchor cell a structure covers; the fragment shader
// alpha-tests the baked sprite array, lights it with the scene's sun and ambient light from a
// bent, sphere-like normal, and shades it with the fog of war at its anchor, as the ground there.
// Bindings: client::doodads::DoodadMaterial, @group(2) @binding(0..7).
//
// Coordinates: world units, +y up; the map plane is x and z, one unit per cell.

#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip,
    pbr_types,
    pbr_functions::{apply_pbr_lighting, calculate_view, main_pass_post_lighting_processing},
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
}
#import "shaders/fog_of_war.wgsl"::{FogOfWarLook, fog_field_level, fog_of_war_shade}

struct DoodadParams {
    // Map size in cells (x, z).
    map_size: vec2<f32>,
    // Bit 0: the fog of war is on (client::doodads::DOODAD_FLAG_FOG_OF_WAR).
    flags: u32,
    // The alpha test's threshold (D-10: 0.5).
    alpha_cutoff: f32,
    // x: perceptual roughness of every sprite; y: how far the lighting normal bends toward the
    // quad's sides and top (0 flat, 1 a hemisphere); zw unused.
    shading: vec4<f32>,
};

@group(2) @binding(0) var<uniform> params: DoodadParams;
@group(2) @binding(1) var<uniform> fog_look: FogOfWarLook;
@group(2) @binding(2) var sprite_array: texture_2d_array<f32>;
@group(2) @binding(3) var sprite_sampler: sampler;
@group(2) @binding(4) var fog_field: texture_2d<f32>;
@group(2) @binding(5) var fog_field_sampler: sampler;
@group(2) @binding(6) var cover: texture_2d<u32>;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    // The anchor: the foot of the drawn object on the ground, world space.
    @location(0) anchor: vec3<f32>,
    // The texture coordinate this corner samples (mirrored for a mirrored placement).
    @location(1) uv: vec2<f32>,
    // The corner's offset from the anchor along the camera's right and up axes, world units.
    @location(2) corner: vec2<f32>,
    // x: array layer; y: brightness factor; z: sway amplitude in world units; w: sway phase.
    @location(3) data: vec4<f32>,
};

struct DoodadVaryings {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) uv: vec2<f32>,
    // The corner offset over the quad's half size: (-1..1 across, -1..1 up), for the normal.
    @location(2) local: vec2<f32>,
    @location(3) @interpolate(flat) anchor_xz: vec2<f32>,
    @location(4) @interpolate(flat) data: vec4<f32>,
    // The camera's right axis (unit, horizontal), for the bent normal.
    @location(5) @interpolate(flat) right: vec3<f32>,
};

// True when a standing structure covers the anchor's cell (client::doodads::cover).
fn anchor_covered(anchor_xz: vec2<f32>) -> bool {
    let cell = vec2<i32>(floor(anchor_xz));
    let size = vec2<i32>(params.map_size);
    if (cell.x < 0 || cell.y < 0 || cell.x >= size.x || cell.y >= size.y) {
        return false;
    }
    return textureLoad(cover, cell, 0).r != 0u;
}

// PERFORMANCE RATIONALE:
// Why: up to 3,000 sprites would each need a Transform write every frame if they were turned
//      toward the camera on the CPU, as the map markers are; that is change-detection and
//      transform-propagation traffic for static scenery.
// What: the vertex shader places each corner along the camera's right and up axes from the view
//      uniform; the mesh is written once at map load and never again.
// Trade-off: the billboard rule lives in WGSL, not Rust, so CPU picking (none is needed for
//      doodads) could not reuse it; the axes are recomputed per vertex (four per sprite).
@vertex
fn vertex(in: Vertex) -> DoodadVaryings {
    let world_from_local = mesh_functions::get_world_from_local(in.instance_index);
    let anchor = (world_from_local * vec4<f32>(in.anchor, 1.0)).xyz;
    // The camera's axes in world space, the right axis kept horizontal so sprites never roll.
    let cam_right = view.world_from_view[0].xyz;
    let right = normalize(vec3<f32>(cam_right.x, 0.0, cam_right.z) + vec3<f32>(1e-6, 0.0, 0.0));
    let up = normalize(view.world_from_view[1].xyz);
    var world = anchor + right * in.corner.x + up * in.corner.y;
    // Foliage: the upper corners lean along the right axis in the wind (D-10).
    if (in.corner.y > 0.0) {
        world += right * (in.data.z * sin(globals.time * 1.3 + in.data.w));
    }
    if (anchor_covered(anchor.xz)) {
        // A standing structure hides the sprite: all four corners meet at the anchor.
        world = anchor;
    }
    var out: DoodadVaryings;
    out.world_position = vec4<f32>(world, 1.0);
    out.position = position_world_to_clip(world);
    out.uv = in.uv;
    out.local = vec2<f32>(sign(in.corner.x), sign(in.corner.y));
    out.anchor_xz = anchor.xz;
    out.data = in.data;
    out.right = right;
    return out;
}

@fragment
fn fragment(in: DoodadVaryings) -> @location(0) vec4<f32> {
    let texel = textureSample(sprite_array, sprite_sampler, in.uv, i32(in.data.x + 0.5));
    if (texel.a < params.alpha_cutoff) {
        discard;
    }
    var pbr = pbr_types::pbr_input_new();
    pbr.material.base_color = vec4<f32>(texel.rgb * in.data.y, 1.0);
    pbr.material.perceptual_roughness = params.shading.x;
    pbr.material.metallic = 0.0;
    pbr.frag_coord = in.position;
    pbr.world_position = in.world_position;
    pbr.is_orthographic = view.clip_from_view[3].w == 1.0;
    pbr.V = calculate_view(in.world_position, pbr.is_orthographic);
    // The painted shading stays; the scene adds its sun and ambient light from a normal bent
    // from the sprite's centre toward its sides and top, as on a sphere (D-10).
    let toward_camera = normalize(vec3<f32>(pbr.V.x, max(pbr.V.y, 0.0), pbr.V.z));
    let bend = params.shading.y;
    let n = normalize(
        toward_camera + bend * (in.right * in.local.x + vec3<f32>(0.0, 1.0, 0.0) * (0.5 + 0.5 * in.local.y)),
    );
    pbr.N = n;
    pbr.world_normal = n;
    pbr.flags = MESH_FLAGS_SHADOW_RECEIVER_BIT;
    var color = apply_pbr_lighting(pbr);
    color = main_pass_post_lighting_processing(pbr, color);
    // Fog of war at the anchor, as the ground under the sprite is shaded (D-10).
    if ((params.flags & 1u) != 0u) {
        let level = fog_field_level(
            fog_field, fog_field_sampler, in.anchor_xz, params.map_size, fog_look.shape.z,
        );
        color = vec4<f32>(
            fog_of_war_shade(color.rgb, level, in.anchor_xz, globals.time, fog_look),
            color.a,
        );
    }
    return vec4<f32>(color.rgb, 1.0);
}
