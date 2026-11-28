// assets/shaders/glass_shadow.wgsl
// Light-projected natural soap-film glass shadow decal (plan 2026-11-28-natural-soap-film-glass
// D-14): draws a faint 35% darkening disc for the unit inside and a caustic focusing ring at
// 0.6 R on the ground, scaled by strength = 1.0 - shell.driven.z.

#import bevy_pbr::forward_io::VertexOutput
#ifdef TONEMAP_IN_SHADER
#import bevy_pbr::mesh_view_bindings::view
#import bevy_core_pipeline::tonemapping::tone_mapping
#endif

// Matches client::indicators::GlassShadowUniformGpu (16 bytes, 16-byte aligned).
struct GlassShadowUniform {
    // x: strength = clamp(1.0 - driven.z, 0.0, 1.0)
    // y: decal_scale (quad half-extent in bubble radii, e.g. 1.2)
    // z: caustic_gain (0.22 at peak)
    // w: reserved padding
    params: vec4<f32>,
};

@group(2) @binding(0) var<uniform> glass_shadow: GlassShadowUniform;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let strength = clamp(glass_shadow.params.x, 0.0, 1.0);
    if (strength <= 1.0e-4) {
        discard;
    }

    let decal_scale = glass_shadow.params.y;
    let p = (in.uv - vec2<f32>(0.5, 0.5)) * 2.0;
    let sd = length(p) * decal_scale;
    if (sd >= decal_scale) {
        discard;
    }

    // Lab NATURAL profile (proto.frag.glsl shadeGround):
    // - Darkening disc: 0.35 * (1.0 - smoothstep(0.1 R, 0.9 R, sd))
    // - Caustic focusing ring: 0.22 * exp(-((sd - 0.6 R) / (0.15 R))^2)
    let darken = 0.35 * (1.0 - smoothstep(0.1, 0.9, sd)) * strength;
    let ring_t = (sd - 0.6) / 0.15;
    let caustic = glass_shadow.params.z * exp(-(ring_t * ring_t)) * strength;
    let edge_fade = 1.0 - smoothstep(decal_scale - 0.15, decal_scale, sd);

    var output = vec4<f32>(
        vec3<f32>(caustic) * edge_fade,
        clamp(darken * edge_fade, 0.0, 1.0),
    );
#ifdef TONEMAP_IN_SHADER
    output = tone_mapping(output, view.color_grading);
#endif
    return output;
}
