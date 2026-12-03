// Fog of war on the ground (plan 2026-12-02-fog-of-war-presentation D-2, D-3, D-4).
// Importers name this module by its asset path, "shaders/fog_of_war.wgsl", so Bevy's pipeline
// cache holds their pipelines back until it has loaded (B-256); it declares no
// `#define_import_path` and no binding: the importer binds the look and the field and passes them
// in.
//
// The field holds one level per map cell, the brightness of the cell's visibility state for the
// viewer (client::battle_pipeline::fog_field): 1 visible, `fogged.x` fogged, `unexplored.x`
// unexplored, with unexplored < fogged < 1 (the loader of assets/catalog/fog_of_war.ron checks
// it). Visible ground is returned unchanged. Darker levels are desaturated, darkened and veiled
// by a slowly drifting smog haze, interpolated between the states' looks by the level, so the
// soft border between two states blends their looks too.
// Coordinates: the map plane's x and z in world units, one unit per cell, cell (x, y) covering
// [x, x + 1) x [y, y + 1); time in seconds.

// The look, client::terrain::FogOfWarParams byte for byte (64 bytes).
struct FogOfWarLook {
    // Fogged ground: (level, saturation, haze, unused).
    fogged: vec4<f32>,
    // Unexplored ground: (level, saturation, haze, unused).
    unexplored: vec4<f32>,
    // The haze's linear RGB; w unused.
    haze_color: vec4<f32>,
    // (noise period in world units, drift in world units per second, border width in cells,
    // up to 3, unused).
    shape: vec4<f32>,
};

// Levels at or above this are visible ground: half a byte below 1.
const FOG_CLEAR_LEVEL: f32 = 0.998;

// Rec. 709 luminance weights, for linear RGB.
const FOG_LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// Where to sample the field for map point `xz`, as texture coordinates of a `map_size` field.
// Bilinear filtering between cell centres alone would blend over a whole cell; the fraction
// between the two centres is remapped by a smoothstep of `edge_width` cells centred on the cell
// border, so the border blends over `edge_width` and each cell's middle holds its own level.
fn fog_field_uv(xz: vec2<f32>, map_size: vec2<f32>, edge_width: f32) -> vec2<f32> {
    let from_centre = xz - vec2<f32>(0.5);
    let base = floor(from_centre);
    let fraction = from_centre - base;
    let half_width = 0.5 * clamp(edge_width, 0.01, 1.0);
    let blended = smoothstep(vec2<f32>(0.5 - half_width), vec2<f32>(0.5 + half_width), fraction);
    return (base + vec2<f32>(0.5) + blended) / map_size;
}

// The field's level at map point `xz` (D-3). Up to one cell of `edge_width` the field is read
// once, at `fog_field_uv`. Wider, four reads that each blend over one cell are averaged at the
// corners of a square of side `edge_width - 1` centred on `xz`: a straight border then blends over
// `edge_width` cells, and the one-cell stair the cell grid of the viewer's sight draws is smoothed
// with it (plan WP4). A cell whose neighbours within half the width share its level keeps it, so
// visible ground away from a border reads 1 and is drawn unchanged.
// PERFORMANCE RATIONALE:
// Why: a border one cell wide shows the stair of the sight raster as a jagged outline at the
// battle camera's zoom, and a wider blend from one bilinear read is impossible.
// What: four bilinear reads of the R8 field per ground fragment, chosen by a uniform branch only
// when the look asks for more than one cell; no CPU blur and no second field texture.
// Trade-off: three more texture reads per ground fragment under the fog-of-war flag (measured in
// the plan's WP4 frame budget); the blend is a box of tents, not a true disc.
fn fog_field_level(
    field: texture_2d<f32>,
    field_sampler: sampler,
    xz: vec2<f32>,
    map_size: vec2<f32>,
    edge_width: f32,
) -> f32 {
    let spread = 0.5 * max(edge_width - 1.0, 0.0);
    if (spread <= 0.0) {
        return textureSampleLevel(field, field_sampler, fog_field_uv(xz, map_size, edge_width), 0.0).r;
    }
    let a = textureSampleLevel(field, field_sampler, fog_field_uv(xz + vec2<f32>(-spread, -spread), map_size, 1.0), 0.0).r;
    let b = textureSampleLevel(field, field_sampler, fog_field_uv(xz + vec2<f32>(spread, -spread), map_size, 1.0), 0.0).r;
    let c = textureSampleLevel(field, field_sampler, fog_field_uv(xz + vec2<f32>(-spread, spread), map_size, 1.0), 0.0).r;
    let d = textureSampleLevel(field, field_sampler, fog_field_uv(xz + vec2<f32>(spread, spread), map_size, 1.0), 0.0).r;
    return 0.25 * (a + b + c + d);
}

fn fog_hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

// Value noise in [0, 1], smooth between integer lattice points.
fn fog_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let u = f * f * (3.0 - 2.0 * f);
    let a = fog_hash(cell);
    let b = fog_hash(cell + vec2<f32>(1.0, 0.0));
    let c = fog_hash(cell + vec2<f32>(0.0, 1.0));
    let d = fog_hash(cell + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// The haze's density at `xz` and `time`, in [0, 1]: two octaves drifting in different directions,
// so the haze churns slowly rather than sliding as one sheet.
fn fog_haze(xz: vec2<f32>, time: f32, look: FogOfWarLook) -> f32 {
    let scale = max(look.shape.x, 0.001);
    let drift = look.shape.y * time;
    let broad = fog_noise(xz / scale + vec2<f32>(drift, 0.37 * drift) / scale);
    let fine = fog_noise(xz * 2.3 / scale + vec2<f32>(-0.61 * drift, 0.83 * drift) * 2.3 / scale);
    return clamp(0.65 * broad + 0.35 * fine, 0.0, 1.0);
}

// `color` of ground at map point `xz` whose field level is `level`, at `time`: linear RGB as the
// screen shows it (lit and tone-mapped), so `level` is the brightness on screen.
fn fog_of_war_shade(color: vec3<f32>, level: f32, xz: vec2<f32>, time: f32, look: FogOfWarLook) -> vec3<f32> {
    if (level >= FOG_CLEAR_LEVEL) {
        return color;
    }
    // The state's look, interpolated by the level between the two states it lies between.
    var saturation: f32;
    var haze: f32;
    if (level >= look.fogged.x) {
        let t = (level - look.fogged.x) / max(1.0 - look.fogged.x, 1e-4);
        saturation = mix(look.fogged.y, 1.0, t);
        haze = mix(look.fogged.z, 0.0, t);
    } else {
        let t = clamp((level - look.unexplored.x) / max(look.fogged.x - look.unexplored.x, 1e-4), 0.0, 1.0);
        saturation = mix(look.unexplored.y, look.fogged.y, t);
        haze = mix(look.unexplored.z, look.fogged.z, t);
    }
    let grey = vec3<f32>(dot(color, FOG_LUMA));
    let darkened = mix(grey, color, saturation) * level;
    return mix(darkened, look.haze_color.rgb, haze * fog_haze(xz, time, look));
}
