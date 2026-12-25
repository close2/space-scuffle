// assets/shaders/bubble_still.wgsl
// The looks of a bubble with a still picture (client::bubble_look): clear glass, tinted glass and a
// solid token. One set of formulas draws all three; what tells them apart is data
// (assets/catalog/bubble_stills.ron), one StillLook each.
//
// Importers name this module by its asset path, as they do fog_of_war.wgsl; it declares no binding.
// The importer (bubble_dome.wgsl) samples the media and passes what it read.
//
// Layers, back to front: the plate (the glass's or token's own body), a dark halo that parts the
// picture from what is behind it, the picture, the light on the ball, and the line in the owner's
// colour. What the unit does is told by where the light changes, so no two signals look alike:
// - a shot lights the SIDE towards the target, and throws the picture a little back;
// - a hit makes the PICTURE blink, white-hot for the hull and blue for the shield;
// - low health lets the body go dark from below and glows slowly at the foot;
// - the selection is a light line inside the owner's.
// Coordinates: `disk` spans the bubble's outline as the unit disc, x right and y down; `ball` is the
// same point's unit normal in view space, x right, y up, z to the viewer. Colours are linear.

// client::bubble_look::StillLookGpu, field for field.
struct StillLook {
    picture: vec4<f32>,          // exposure stops, saturation, sharpening, fill
    plate: vec4<f32>,            // linear RGB, opacity in the middle
    body: vec4<f32>,             // owner's share, core light, shade, opacity at the edge
    edge: vec4<f32>,             // width in radii, least and greatest width in pixels, inner glow
    gloss: vec4<f32>,            // highlight, its sharpness, bounce, halo
    shot: vec4<f32>,             // linear RGB of a shot's flash, its strength
    times: vec4<f32>,            // shot length, hit length (clock units), kick in radii, hit strength
    signs: vec4<f32>,            // selection, danger strength, health it sets in below, bevel
};

// What the importer knows of one fragment.
struct StillPoint {
    disk: vec2<f32>,
    ball: vec3<f32>,
    light: vec3<f32>,            // unit direction to the main light, view space
    owner: vec3<f32>,
    picture: vec4<f32>,          // the still, straight colour and coverage
    soft: vec4<f32>,             // the still blurred, straight colour and coverage
    aim: vec2<f32>,              // unit direction to the target on the disc
    shot: f32,                   // the shot's flash, 1 at its release to 0
    hit: f32,                    // the blink of a hit, 1 to 0
    shielded: bool,              // the shield took that hit
    danger: f32,                 // 0 healthy to 1
    pulse: f32,                  // slow wave, 0 to 1
    seed: f32,                   // the bubble's own number, below 64
    pixel: f32,                  // one pixel in radii
    selected: bool,
    line: f32,                   // coverage of the owner's line
    inner_line: f32,             // coverage of the selection's line
};

// One still bubble's colour: premultiplied, the part of it that is picture and plate, and coverage.
struct StillColor {
    color: vec3<f32>,
    alpha: f32,
};

const STILL_LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);
// A struck hull's and a struck shield's blink.
const HULL_BLINK: vec3<f32> = vec3<f32>(1.0, 0.78, 0.62);
const SHIELD_BLINK: vec3<f32> = vec3<f32>(0.35, 0.75, 1.0);
const DANGER_GLOW: vec3<f32> = vec3<f32>(1.0, 0.22, 0.03);

// Share of a flash left `since` clock units after it began, over a flash of `length` units.
fn still_decay(since: u32, length: f32) -> f32 {
    let left = 1.0 - min(f32(since) / max(length, 1.0), 1.0);
    return left * left;
}

// The picture graded: exposure, local contrast against its blurred self, saturation.
fn still_grade(point: StillPoint, look: StillLook) -> vec3<f32> {
    let crisp = max(point.picture.rgb + (point.picture.rgb - point.soft.rgb) * look.picture.z, vec3<f32>(0.0));
    let grey = vec3<f32>(dot(crisp, STILL_LUMA));
    return max(mix(grey, crisp, look.picture.y), vec3<f32>(0.0)) * exp2(look.picture.x);
}

// Coverage of the cracks low health puts into the glass: a few bent rays from one point of impact.
fn still_cracks(disk: vec2<f32>, seed: f32, pixel: f32) -> f32 {
    let turn = seed * 2.399;
    let from_impact = disk - 0.38 * vec2<f32>(cos(turn), sin(turn));
    let reach = length(from_impact);
    let bent = atan2(from_impact.y, from_impact.x) + 0.22 * sin(reach * 9.0 + seed);
    let ray = (bent + turn) * 7.0 / 6.2831853;
    let index = floor(ray);
    let jitter = fract(sin(index * 12.9898 + seed * 4.1) * 43758.5453);
    let aside = abs(fract(ray) - 0.25 - 0.5 * jitter) * reach * 6.2831853 / 7.0;
    let length = 0.45 + 0.9 * fract(jitter * 7.3);
    return (1.0 - smoothstep(0.0, max(0.03, 1.3 * pixel), aside)) * (1.0 - smoothstep(length * 0.7, length, reach));
}

fn still_over(top: vec3<f32>, alpha: f32, below: StillColor) -> StillColor {
    return StillColor(top * alpha + below.color * (1.0 - alpha), alpha + below.alpha * (1.0 - alpha));
}

// Light added on the glass: it hides what is behind it by its own brightness.
fn still_light(light: vec3<f32>, below: StillColor) -> StillColor {
    let peak = clamp(max(light.r, max(light.g, light.b)), 0.0, 1.0);
    return StillColor(below.color + light, below.alpha + peak * (1.0 - below.alpha));
}

fn still_shade(point: StillPoint, look: StillLook) -> StillColor {
    let r2 = min(dot(point.disk, point.disk), 1.0);
    let r = sqrt(r2);
    let toward = point.disk / max(r, 1e-4);
    let facing = dot(point.ball, point.light);

    // The ball's own shading: full on the plate, a third on the picture.
    let lit = 0.30 + 1.0 * smoothstep(-0.55, 0.95, facing);
    let ball_shade = mix(1.0, lit, look.body.z);

    var plate = mix(look.plate.rgb, point.owner, look.body.x);
    plate *= ball_shade * (1.0 + look.body.y * exp(-3.5 * r2));
    let below = smoothstep(-0.35, 0.9, point.disk.y);
    plate *= 1.0 - 0.75 * point.danger * below;
    let plate_alpha = mix(look.plate.a, look.body.w, smoothstep(0.15, 1.0, r2));
    var out = StillColor(plate * plate_alpha, plate_alpha);

    // The owner's colour, gathered towards the edge as in thick glass.
    let depth = smoothstep(0.45, 1.0, r);
    out = still_over(point.owner * mix(1.0, lit, 0.6), clamp(look.edge.w * depth * depth, 0.0, 1.0), out);

    let halo = look.gloss.w * clamp(point.soft.a * 1.6, 0.0, 1.0);
    out = still_over(vec3<f32>(0.0), halo * (1.0 - point.picture.a), out);

    var picture = still_grade(point, look) * mix(1.0, lit, look.body.z * 0.35);
    let lost = 0.55 * point.danger * below;
    picture = mix(picture, vec3<f32>(dot(picture, STILL_LUMA)) * 0.45, lost);
    picture *= 1.0 + 0.35 * point.shot * look.shot.a;
    let blink = select(HULL_BLINK, SHIELD_BLINK, point.shielded);
    // The blink heats the picture up and keeps its drawing: the unit stays recognisable in it.
    // A large bubble blinks less, as its area would else flash a part of the screen.
    let struck = clamp(point.hit * look.times.w * mix(0.3, 1.0, smoothstep(0.02, 0.055, point.pixel)), 0.0, 1.0);
    picture = mix(picture, picture * (1.0 + 1.6 * blink) + blink * 0.12, struck);
    out = still_over(picture, point.picture.a, out);

    // Light on the ball: the highlight, and what it gathers on the far side.
    // The highlight sits out towards the rim, off the picture's middle, where a face is.
    let gleam = normalize(point.light + vec3<f32>(0.0, 0.0, 0.15));
    let spec = pow(max(dot(point.ball, gleam), 0.0), look.gloss.y) * look.gloss.x;
    out = still_light(vec3<f32>(spec), out);
    let far_side = smoothstep(0.55, 0.98, r) * smoothstep(0.2, 1.0, dot(toward, normalize(vec2<f32>(-point.light.x, point.light.y) + vec2<f32>(1e-4))));
    out = still_light(mix(point.owner, vec3<f32>(1.0), 0.5) * far_side * look.gloss.z, out);

    // Low health: cracks, where the bubble is large enough to show them, and a slow glow at the foot.
    let cracked = still_cracks(point.disk, point.seed, point.pixel) * point.danger
        * (1.0 - smoothstep(0.055, 0.085, point.pixel)) * smoothstep(0.15, 0.65, r);
    out = still_over(vec3<f32>(0.85, 0.9, 0.95), 0.6 * cracked, out);
    let foot = smoothstep(0.35, 1.0, r) * smoothstep(-0.15, 0.8, toward.y);
    out = still_light(DANGER_GLOW * foot * point.danger * (0.35 + 0.65 * point.pulse), out);

    // The owner's line, as a round bevel, and the selection's inside it.
    let bevel = dot(toward, normalize(vec2<f32>(point.light.x, -point.light.y) + vec2<f32>(1e-4)));
    let line = point.owner * (1.0 + look.signs.w * 0.7 * bevel) + vec3<f32>(look.signs.w * 0.35 * smoothstep(0.55, 1.0, bevel));
    out = still_over(max(line, vec3<f32>(0.0)), point.line, out);
    if (point.selected) {
        out = still_over(vec3<f32>(0.95, 1.0, 0.95), point.inner_line * min(look.signs.x, 1.0), out);
    }

    // A shot: the ball's side towards the target flares inside the owner's line, which stays: it
    // parts the flash from bright ground, and tells whose shot it was.
    let side = max(dot(toward, point.aim), 0.0);
    let spread = side * side * side * side;
    let lobe = spread * smoothstep(0.50 - 0.20 * spread, 0.85, r) * point.shot;
    let flare = clamp(lobe * look.shot.a, 0.0, 1.0) * (1.0 - 0.85 * point.line);
    let hot = mix(look.shot.rgb, vec3<f32>(1.0, 0.95, 0.7), flare * flare * 0.45) * 1.35;
    return still_over(hot, flare, out);
}
