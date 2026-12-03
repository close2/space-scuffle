// Creep on the ground (plan docs/plans/2026-12-02-creep.md D-11, §4, WP8).
// Importers name this module by its asset path, "shaders/creep.wgsl", so Bevy's pipeline cache
// holds their pipelines back until it has loaded (B-256); it declares no `#define_import_path`
// and no binding: the importer binds the look and the coverage and passes them in.
//
// The coverage holds one byte per map cell (client::battle_pipeline::creep_coverage): 1 where
// the creep the presentation shows covers the cell, 0 bare, in between while a cell blends in or
// out over 5.0.14's CreepBlendTime. It is sampled bilinearly between cell centres, so a straight
// creep border sits on the cell border; noise moves the rim off the grid so it reads as a
// living edge, and a blending cell's creep grows from its middle.
//
// The material is procedural, a real shader layer and no picture: a dark wet film, raised veins
// from domain-warped ridged value noise, lumps, a darker rim where the film thins out, a normal
// from the pattern's relief (finite differences of the height), lower roughness on the veins, a
// subsurface tint and a slow emissive pulse along the veins. The importer mixes it into the
// ground's albedo, normal, roughness and emissive BEFORE lighting by the returned `mask`, so the
// scene's lights, shadows and the fog of war (after lighting) treat creep like the ground.
// Coordinates: the map plane's x and z in world units, one unit per cell, cell (x, y) covering
// [x, x + 1) x [y, y + 1); time in seconds.

// The look, client::terrain::CreepLookParams byte for byte (112 bytes). Colours linear RGB.
struct CreepLook {
    // The film; w its perceptual roughness.
    base: vec4<f32>,
    // The raised veins; w how much less rough a vein is.
    vein: vec4<f32>,
    // The rim; w the coverage over which it blends into bare ground.
    rim: vec4<f32>,
    // The veins' emissive pulse; w its strength at the peak.
    glow: vec4<f32>,
    // Light scattered through the film; w its strength.
    subsurface: vec4<f32>,
    // (pattern period in world units, domain warp in periods, relief, rim noise).
    shape: vec4<f32>,
    // (pulse period in seconds, unused, unused, unused).
    timing: vec4<f32>,
};

// What creep makes of one ground point; `mask` 0 leaves the ground as it is.
struct CreepSurface {
    // How much of the point creep covers, in [0, 1].
    mask: f32,
    albedo: vec3<f32>,
    // World-space normal of the creep's surface.
    normal: vec3<f32>,
    roughness: f32,
    // Linear emissive.
    emissive: vec3<f32>,
};

const CREEP_TAU: f32 = 6.2831853;
// World units between the samples of the height's finite differences.
const CREEP_NORMAL_STEP: f32 = 0.04;
// How much wider a vein is in the relief than in the colour.
const CREEP_RELIEF_SPREAD: f32 = 3.0;

fn creep_hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

// Value noise in [0, 1], smooth between integer lattice points.
fn creep_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let u = f * f * (3.0 - 2.0 * f);
    let a = creep_hash(cell);
    let b = creep_hash(cell + vec2<f32>(1.0, 0.0));
    let c = creep_hash(cell + vec2<f32>(0.0, 1.0));
    let d = creep_hash(cell + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// A vein of noise: 1 where the noise crosses its mid level, falling to 0 within `width` of it.
// Value noise sits near its mid level over much of the plane, so the vein is the thin band of
// its crossing, not a ridge of its distance from the middle: the veins are sparse, branching
// lines rather than a film of ridges.
fn creep_ridge(p: vec2<f32>, width: f32) -> f32 {
    return 1.0 - smoothstep(0.0, width, abs(creep_noise(p) - 0.5));
}

// The pattern's coordinate for map point `xz`: in periods, domain-warped by two noises so the
// veins wander and branch instead of following the lattice.
fn creep_pattern_point(xz: vec2<f32>, look: CreepLook) -> vec2<f32> {
    let q = xz / max(look.shape.x, 0.01);
    let warp = vec2<f32>(
        creep_noise(q * 0.73 + vec2<f32>(3.1, 7.7)),
        creep_noise(q * 0.73 + vec2<f32>(11.4, 1.9)),
    ) - 0.5;
    return q + 2.0 * look.shape.y * warp;
}

// Veins in [0, 1]: thick primary veins and thinner secondary ones between them, each `spread`
// times its drawn width (1 for the colour; wider for the relief, so a vein rises as a rounded
// cord instead of a cliff the normal would shade as a black line).
fn creep_veins(q: vec2<f32>, spread: f32) -> f32 {
    let primary = creep_ridge(q, 0.09 * spread);
    let secondary = creep_ridge(q * 2.3 + vec2<f32>(5.3, 2.9), 0.035 * spread);
    return clamp(primary + 0.55 * secondary, 0.0, 1.0);
}

// Lumps in [0, 1]: the film's slow swelling between the veins, and a fine grain of small
// nodules on it.
fn creep_lumps(q: vec2<f32>) -> f32 {
    return 0.5 * creep_noise(q * 1.7 + vec2<f32>(9.2, 4.4))
        + 0.3 * creep_noise(q * 4.1)
        + 0.2 * creep_noise(q * 11.3 + vec2<f32>(1.7, 8.1));
}

// The creep's height at map point `xz` above the ground, in pattern units: veins stand
// proud of the lumpy film, and a thinning film near the rim (`thickness` toward 0) sinks.
fn creep_height(xz: vec2<f32>, thickness: f32, look: CreepLook) -> f32 {
    let q = creep_pattern_point(xz, look);
    return (0.55 * creep_veins(q, CREEP_RELIEF_SPREAD) + 0.35 * creep_lumps(q)) * thickness;
}

// How much creep covers map point `xz` from the coverage `coverage` sampled there (bilinear, so
// 0.5 lies on a straight border's cell edge): noise of up to `shape.w` moves the rim, and the
// rim blends over `rim.w`. Returns the mask in [0, 1].
fn creep_mask(xz: vec2<f32>, coverage: f32, look: CreepLook) -> f32 {
    let wobble = creep_noise(xz * 1.9 + vec2<f32>(17.0, 3.0)) * 0.65
        + creep_noise(xz * 5.3 + vec2<f32>(2.0, 29.0)) * 0.35;
    let level = coverage + look.shape.w * (2.0 * wobble - 1.0);
    let half_width = max(look.rim.w, 1e-3);
    return smoothstep(0.5 - half_width, 0.5 + half_width, level);
}

// The texture coordinate of map point `xz` on a `map_size` coverage whose texel (x, y) is cell
// (x, y): a cell's centre is its texel's centre, so bilinear filtering blends between centres.
fn creep_coverage_uv(xz: vec2<f32>, map_size: vec2<f32>) -> vec2<f32> {
    return xz / map_size;
}

// Creep at map point `xz` whose sampled coverage is `coverage`, over flat ground whose world
// normal is `ground_normal` (facing up), at `time`. Call only where `coverage` is above zero; elsewhere creep is absent.
fn creep_surface(
    xz: vec2<f32>,
    coverage: f32,
    ground_normal: vec3<f32>,
    time: f32,
    look: CreepLook,
) -> CreepSurface {
    var out: CreepSurface;
    out.mask = creep_mask(xz, coverage, look);
    // The film thickens from the rim inward: 0 at the rim, 1 a little inside it.
    let thickness = smoothstep(0.0, 1.0, clamp((coverage - 0.35) * 2.5, 0.0, 1.0));
    let q = creep_pattern_point(xz, look);
    let veins = creep_veins(q, 1.0);
    let lumps = creep_lumps(q);

    // Relief: the height's slope along x and z, tilting the ground's normal.
    let h = creep_height(xz, thickness, look);
    let hx = creep_height(xz + vec2<f32>(CREEP_NORMAL_STEP, 0.0), thickness, look);
    let hz = creep_height(xz + vec2<f32>(0.0, CREEP_NORMAL_STEP), thickness, look);
    let slope = vec2<f32>(hx - h, hz - h) / CREEP_NORMAL_STEP * look.shape.z;
    // The ground's own frame: x and z tangents perpendicular to its normal, which faces up on
    // any ground creep lies on (the importer passes the flat ground's normal, never a cliff's).
    let tangent_x = normalize(cross(ground_normal, vec3<f32>(0.0, 0.0, 1.0)));
    let tangent_z = normalize(cross(vec3<f32>(1.0, 0.0, 0.0), ground_normal));
    out.normal = normalize(ground_normal - slope.x * tangent_x - slope.y * tangent_z);

    // Colour: the film, darker in its folds, veins on top, the rim where the film thins out.
    let film = look.base.rgb * mix(0.55, 1.2, lumps);
    let veined = mix(film, look.vein.rgb, veins * 0.85);
    out.albedo = mix(look.rim.rgb, veined, thickness);
    out.roughness = clamp(look.base.w - look.vein.w * veins, 0.04, 1.0);

    // Glow: a slow pulse travelling along the veins, its phase drifting with the pattern so the
    // whole film never flashes at once; and the light scattered through the film.
    let phase = time / max(look.timing.x, 0.01) - 0.35 * creep_noise(q * 0.5);
    let pulse = 0.5 + 0.5 * sin(CREEP_TAU * phase);
    let glow = look.glow.rgb * (look.glow.w * veins * pulse * thickness);
    let scattered = look.subsurface.rgb * (look.subsurface.w * thickness * (1.0 - 0.5 * veins));
    out.emissive = glow + scattered;
    return out;
}
