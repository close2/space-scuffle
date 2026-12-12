// assets/shaders/glass_shadow.wgsl
// The shadow of a bubble's glass sphere on the ground (client::glass_shadow, plan
// 2026-12-09-grey-backdrop-ml-matting Amendment 4; ported from the soap-film glass of branch
// feat/raised-bubble-mist-pillar-rebased, 9bbf6775). The bubble casts no shadow-map shadow; this
// decal is its whole shadow, the same for every bubble whatever its media shows: a faint darkening
// of the sphere's shadow disc and a caustic ring of light the sphere focuses onto the ground.
//
// The quad lies on the ground, turned so that its +x runs away from the light, and is sized to the
// sphere's shadow. For each ground point the light ray towards the light is tested against the
// sphere, exactly: the ray's closest distance to the centre, as a share q of the radius, drives both
// terms. A lifted sphere's shadow is thus an ellipse stretched along the light, a dome's (a sphere
// centred on the ground) covers its footprint, and a sunk sphere's shrinks to its cap above the
// ground. All lengths are in radii of the shadowing sphere.
//
// Output is premultiplied: rgb is light added to the ground, alpha the share of it taken away.

#import bevy_pbr::forward_io::VertexOutput
#ifdef TONEMAP_IN_SHADER
#import bevy_pbr::mesh_view_bindings::view
#import bevy_core_pipeline::tonemapping::tone_mapping
#endif

// client::glass_shadow::GlassShadowUniformGpu (48 bytes).
struct GlassShadowUniform {
    // x, y: the quad's length along the light's ground direction and across it; z: the sphere
    // centre's offset from the quad's centre along that direction; w: the centre's height above the
    // ground (negative when it is sunk). Radii.
    frame: vec4<f32>,
    // x: the direction towards the light along the quad's +x (never positive), y: its upward
    // component (x² + y² = 1); z: strength, 1 - the shell's shadow lane; w: 0.
    light: vec4<f32>,
    // glass_darkening, caustic_gain, ring_radius, ring_width (bubble_optics.ron's glass_shadow).
    profile: vec4<f32>,
};

@group(2) @binding(0) var<uniform> glass_shadow: GlassShadowUniform;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let strength = glass_shadow.light.z;
    if (strength <= 1.0e-4) {
        discard;
    }
    // The plane mesh's uv runs along its local x and z (bevy_mesh PlaneMeshBuilder).
    let ground = (in.uv - vec2<f32>(0.5, 0.5)) * glass_shadow.frame.xy;
    let to_point = vec3<f32>(ground.x - glass_shadow.frame.z, -glass_shadow.frame.w, ground.y);
    let towards_light = vec3<f32>(glass_shadow.light.x, glass_shadow.light.y, 0.0);
    let along = dot(to_point, towards_light);
    let distance_sq = dot(to_point, to_point);
    let miss_sq = distance_sq - along * along;
    // A point inside the sphere (where a dome or a sunk sphere meets the ground) is lit through the
    // glass; one outside is shadowed when the ray towards the light, which starts at the point, passes
    // within the sphere ahead of it.
    let inside = distance_sq <= 1.0;
    if (!inside && (along >= 0.0 || miss_sq >= 1.0)) {
        discard;
    }
    let q = sqrt(clamp(miss_sq, 0.0, 1.0));

    let darken = glass_shadow.profile.x * (1.0 - smoothstep(0.1, 0.9, q)) * strength;
    let ring = (q - glass_shadow.profile.z) / glass_shadow.profile.w;
    let edge = 1.0 - smoothstep(0.9, 1.0, q);
    let caustic = glass_shadow.profile.y * exp(-(ring * ring)) * edge * strength;

    var output = vec4<f32>(vec3<f32>(caustic), clamp(darken, 0.0, 1.0));
#ifdef TONEMAP_IN_SHADER
    output = tone_mapping(output, view.color_grading);
#endif
    return output;
}
