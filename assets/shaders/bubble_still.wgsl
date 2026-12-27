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
// - a shot throws a star of flame out of the SIDE towards the target and the ball back; a blow sweeps
//   a white blade across that side and throws the ball forward;
// - a hit inks the PICTURE on a lit plate, red for the hull and blue for the shield, and jolts it; the hull
//   also tears open from the rim, which tells it from the shield where red is not seen;
// - a nose in the owner's colour ahead: it moves (a walker bounces); four feet: it is anchored; a
//   broken line: it is hidden; a gem or a drop at its foot: its load; a ring that fills around it: a
//   cast or a change of mode; two arcs that chase each other on the same dark track: a channel;
// - a building is a slab with cut corners. A gauge that fills around it: it works, violet and in links when
//   that changes it, golden when it is hurried; three dots: it could work and waits; a grey picture with a
//   bolt: it has no power; a pale plan that fills from below: it is being raised; a white frame that
//   runs outwards: it finished something;
// - a flyer is a smaller ball in a clear shell, through which the units below it show;
// - low health lets the body go dark from below and glows slowly at the foot; a building is charred
//   up to a smouldering line;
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
    times: vec4<f32>,            // shot length, hit length (clock units), kick in radii, unused
    signs: vec4<f32>,            // selection, danger strength, health it sets in below, bevel
    fire: vec4<f32>,             // flare of the line, flame beyond it, recoil and lunge in radii
    blow: vec4<f32>,             // linear RGB of a melee slash, its strength
    struck: vec4<f32>,           // ink of a struck picture, light of its plate, jolt in radii, width of a hull hit's tear in radii
    motion: vec4<f32>,           // tilt in radians, bounce in radii, seconds of a stride, nose in radii
    work: vec4<f32>,             // nod in radii, seconds of a nod, seconds of a channel's turn, unused
    crystal: vec4<f32>,          // linear RGB, size of a load in radii
    gas: vec4<f32>,              // linear RGB, unused
    clamps: vec4<f32>,           // linear RGB of an anchored unit's feet, their size
    progress: vec4<f32>,           // linear RGB of a progress ring, its opacity
    hidden: vec4<f32>,           // dashes, share of a dash that is drawn, opacity of a hidden body, unused
    tile: vec4<f32>,             // a building's half width, half height, cut of its corners and gauge width in radii
    state: vec4<f32>,            // its picture's fill, opacity of what is not raised, reach of finished work, light lost without power
    morph: vec4<f32>,            // linear RGB of a morphing building's gauge, unused
    flyer: vec4<f32>,            // a flyer's ball in radii, width of its shell's line in radii, tint of the shell, unused
};

// What the importer knows of one fragment.
struct StillPoint {
    disk: vec2<f32>,
    r: f32,                      // 0 in the middle to 1 at the outline, beyond it on in radii
    ball: vec3<f32>,
    light: vec3<f32>,            // unit direction to the main light, view space
    owner: vec3<f32>,
    picture: vec4<f32>,          // the still, straight colour and coverage
    soft: vec4<f32>,             // the still blurred, straight colour and coverage
    aim: vec2<f32>,              // unit direction to the target on the disc
    shot: f32,                   // the shot's flash, 1 at its release to 0
    shot_life: f32,              // the same shot's age, 0 at its release to 1
    melee: bool,                 // it is a blow
    hit: f32,                    // the blink of a hit, 1 to 0
    shielded: bool,              // the shield took that hit
    danger: f32,                 // 0 healthy to 1
    pulse: f32,                  // slow wave, 0 to 1
    seed: f32,                   // the bubble's own number, below 64
    pixel: f32,                  // one pixel in radii
    selected: bool,
    line: f32,                   // coverage of the owner's line
    inner_line: f32,             // coverage of the selection's line
    ahead: vec2<f32>,            // unit direction it faces on the disc
    moving: f32,                 // 0 standing to 1 on its way
    hidden: bool,                // cloaked or burrowed
    anchored: bool,
    load: u32,                   // 0 none, 1 crystal, 2 gas
    progress: f32,               // of a cast or a change of mode, below 0 without one
    done: f32,                   // since its end, 0 to 1
    channel: f32,                // phase of a channel without an end, below 0 without one
    building: bool,              // a building's tile
    gauge: f32,                  // level of its gauge, below 0 without one
    raising: bool,
    morphs: bool,
    unpowered: bool,
    aura: vec4<f32>,             // light of the effects on it, straight colour and strength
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
// The line of the shell a struck shield shows around a 3D model: a stronger blue than a cast's ring.
const SHELL_LIGHT: vec3<f32> = vec3<f32>(0.12, 0.62, 1.9);
// Radius of the shell a struck shield shows around a 3D model, in radii of the unit's bubble.
const SHELL_RADIUS: f32 = 1.3;
// How far below the bubble's middle its own lies, on the screen in the same radii: a model stands higher.
const SHELL_LIFT: f32 = -0.2;
// The tear a hit opens in the hull.
const TEAR: vec3<f32> = vec3<f32>(2.2, 1.9, 1.5);
// The white-hot middle of a shot's flame.
const FLAME_CORE: vec3<f32> = vec3<f32>(1.0, 0.75, 0.2);
// How far a flash is brighter than white paper: the tone mapping would else dull it to tan and grey.
const FLASH: f32 = 3.0;
// Share of its own light a pixel amid pale ones keeps through the sharpening of a small picture. White
// armour would else turn every joint beside it to ink, and a pale unit to black and white speckle.
const PALE_FLOOR: f32 = 0.5;
const DANGER_GLOW: vec3<f32> = vec3<f32>(1.0, 0.22, 0.03);
// Links of a morphing building's whole gauge.
const MORPH_LINKS: f32 = 16.0;

// Share of a flash left `since` clock units after it began, over a flash of `length` units.
fn still_decay(since: u32, length: f32) -> f32 {
    let left = 1.0 - min(f32(since) / max(length, 1.0), 1.0);
    return left * left;
}

// The picture graded: exposure, local contrast against its blurred self, saturation.
fn still_grade(point: StillPoint, look: StillLook) -> vec3<f32> {
    let small = smoothstep(0.02, 0.045, point.pixel);
    let kept = PALE_FLOOR * small * smoothstep(0.06, 0.2, dot(point.soft.rgb, STILL_LUMA));
    let crisp = max(point.picture.rgb + (point.picture.rgb - point.soft.rgb) * look.picture.z, point.picture.rgb * kept);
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

// `top` over `below`, both premultiplied.
fn still_join(top: StillColor, below: StillColor) -> StillColor {
    return StillColor(top.color + below.color * (1.0 - top.alpha), top.alpha + below.alpha * (1.0 - top.alpha));
}

// The outline's measure of a building's tile, as `r` is a ball's: 1 on the outline, in radii beyond it.
fn still_tile(at: vec2<f32>, look: StillLook) -> f32 {
    // A slab with cut corners, like the ground it stands on.
    let past = abs(at) - look.tile.xy;
    return 1.0 + max(max(past.x, past.y), (past.x + past.y + look.tile.z) * 0.70710678);
}

fn still_segment(at: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let along = b - a;
    return length(at - a - along * clamp(dot(at - a, along) / dot(along, along), 0.0, 1.0));
}

// Distance in radii to the tear a hit opens in the hull: a jagged wedge from the rim, `width` wide there, to a
// point past the middle. Each bubble's comes from its own side. Negative inside.
fn still_tear(disk: vec2<f32>, seed: f32, width: f32) -> f32 {
    let turn = seed * 2.399;
    let at = vec2<f32>(disk.x * cos(turn) + disk.y * sin(turn), disk.y * cos(turn) - disk.x * sin(turn));
    let aside = min(min(still_segment(at, vec2<f32>(0.0, -1.05), vec2<f32>(0.20, -0.48)),
        still_segment(at, vec2<f32>(0.20, -0.48), vec2<f32>(-0.16, -0.16))),
        still_segment(at, vec2<f32>(-0.16, -0.16), vec2<f32>(0.12, 0.38)));
    return aside - width * clamp((0.45 - at.y) / 1.45, 0.0, 1.0);
}

// What a building does, in front of its tile: its gauge, finished work, its want of power.
fn still_building(point: StillPoint, look: StillLook) -> StillColor {
    var out = StillColor(vec3<f32>(0.0), 0.0);
    let half = max(0.5 * look.tile.w, 1.2 * point.pixel);
    let at = 1.0 + half;
    if (point.gauge > 0.0 || point.raising) {
        // One gauge for all work: it fills clockwise from the top.
        let turn = fract(atan2(point.disk.x / look.tile.x, -point.disk.y / look.tile.y) / 6.2831853);
        var tone = mix(look.progress.rgb, look.morph.rgb, f32(point.morphs));
        tone = mix(tone, point.aura.rgb, step(0.01, point.aura.a)) * 2.0;
        if (point.unpowered) {
            tone = vec3<f32>(0.22);
        }
        var filled = still_in((turn - point.gauge) * 6.28, point.pixel);
        if (point.morphs) {
            // Links of a chain: without red or green the violet is the blue of an owner's line.
            let link = abs(fract(turn * MORPH_LINKS) - 0.5) * 6.28 / MORPH_LINKS;
            filled *= still_in(link - 3.14 / MORPH_LINKS + max(0.045, 1.4 * point.pixel), point.pixel);
        }
        out = still_over(vec3<f32>(0.01, 0.012, 0.02), 0.8 * still_ring(point.r, at, half + point.pixel, point.pixel), out);
        out = still_over(tone, still_ring(point.r, at, half, point.pixel) * filled * look.progress.a, out);
    }
    if (point.done > 0.0 && point.done < 1.0) {
        let ring = still_ring(point.r, at + look.state.z * point.done, 0.09 * (1.0 - point.done) + 0.5 * point.pixel, point.pixel);
        out = still_over(vec3<f32>(FLASH), ring * (1.0 - point.done), out);
    }
    if (point.unpowered) {
        // A bolt on the grey picture.
        let size = max(1.0, 16.0 * point.pixel);
        let mark = (point.disk - vec2<f32>(0.0, look.tile.y - 0.42)) / size;
        let bolt = min(min(still_segment(mark, vec2<f32>(0.10, -0.30), vec2<f32>(-0.10, 0.03)),
            still_segment(mark, vec2<f32>(-0.10, 0.03), vec2<f32>(0.10, -0.03))),
            still_segment(mark, vec2<f32>(0.10, -0.03), vec2<f32>(-0.10, 0.30))) - 0.055;
        out = still_over(vec3<f32>(0.01), still_in(bolt - 0.06, point.pixel / size), out);
        out = still_over(vec3<f32>(1.8, 1.2, 0.1), still_in(bolt, point.pixel / size), out);
    } else if (point.gauge == 0.0 && !point.raising) {
        // It could work and does not: it waits, "...".
        // Smaller on a hall, whose tile has the pixels to show it.
        let size = clamp(60.0 * point.pixel, 0.55, 1.0);
        let foot = (point.disk - vec2<f32>(0.0, look.tile.y - 0.05 - 0.08 * size)) / size;
        let fine = point.pixel / size;
        let dot = length(vec2<f32>(abs(foot.x) - 0.25 * step(0.125, abs(foot.x)), foot.y)) - 0.08;
        out = still_over(vec3<f32>(0.01), still_in(dot - max(0.05, fine), fine), out);
        out = still_over(vec3<f32>(1.5), still_in(dot, fine), out);
    }
    return out;
}

fn still_ring(r: f32, at: f32, half: f32, pixel: f32) -> f32 {
    return 1.0 - smoothstep(half - 0.5 * pixel, half + 0.5 * pixel, abs(r - at));
}

fn still_in(distance: f32, pixel: f32) -> f32 {
    return 1.0 - smoothstep(-0.5 * pixel, 0.5 * pixel, distance);
}

// The clear shell around a flyer's ball, a little denser at its edge, in a line of the owner's. `drawn`
// and `pixel` are in radii of the shell.
fn still_shell(point: StillPoint, drawn: vec2<f32>, pixel: f32, look: StillLook) -> StillColor {
    let r = length(drawn);
    let half = 0.5 * max(look.flyer.y, 1.5 * pixel);
    let glass = still_over(point.owner, look.flyer.z * r * r * still_in(r - 1.0, pixel), StillColor(vec3<f32>(0.0), 0.0));
    let line = still_ring(r, 1.0 - half, half, pixel) * select(1.0, look.hidden.z, point.hidden);
    return still_over(point.owner, line, glass);
}

// What the unit does, behind its ball: its nose, its feet, the flame of a shot. `drawn` is the point about
// the resting middle, which a recoil leaves.
fn still_behind(point: StillPoint, drawn: vec2<f32>, look: StillLook) -> StillColor {
    var out = StillColor(vec3<f32>(0.0), 0.0);
    let r = length(drawn);
    let toward = drawn / max(r, 1e-4);
    if (point.building) {
        // The slab's front edge.
        let edge = still_tile(drawn - vec2<f32>(0.0, 0.09), look) - 1.0;
        out = still_over(point.owner * 0.22, still_in(edge, point.pixel), out);
    }
    if (point.moving > 0.0) {
        // A nose in the owner's colour ahead of it: the ball becomes a pointer.
        let along = dot(drawn, point.ahead);
        let across = abs(drawn.x * point.ahead.y - drawn.y * point.ahead.x);
        let nose = max(across * 0.8 + along * 0.6 - 0.6 * (1.0 + look.motion.w * point.moving), 0.5 - along);
        out = still_over(vec3<f32>(0.01), 0.7 * still_in(nose - 1.1 * point.pixel, point.pixel), out);
        out = still_over(point.owner, still_in(nose, point.pixel), out);
    }
    if (point.anchored) {
        let corner = abs(drawn) * 1.0;
        let diagonal = vec2<f32>(corner.x + corner.y, corner.y - corner.x) * 0.70710678;
        let size = look.clamps.a;
        let foot = max(abs(diagonal.y) - 0.62 * size, max(diagonal.x - (1.0 + size), 0.8 - diagonal.x));
        out = still_over(look.clamps.rgb * 0.25, still_in(foot - 1.2 * point.pixel, point.pixel), out);
        out = still_over(mix(look.clamps.rgb, point.owner, 0.35) * (1.15 - 0.45 * drawn.y), still_in(foot, point.pixel), out);
    }
    if (point.shot > 0.0 && !point.melee && look.fire.y > 0.0) {
        // A star of flame at the muzzle, one long tongue between two short ones: a dark edge parts it
        // from bright ground, its core is white-hot. On a small bubble it keeps a length in pixels.
        let at = drawn - select(0.78, 0.86, point.building) * point.aim;
        let along = dot(at, point.aim);
        let across = abs(at.x * point.aim.y - at.y * point.aim.x);
        // A hall's gun throws no larger flame than a tank's.
        let reach = select(1.0, clamp(26.0 * point.pixel, 0.4, 1.0), point.building) * (0.22 + (0.55 + 0.45 * point.shot) * min(max(look.fire.y, 10.0 * point.pixel), 0.8));
        let angle = atan2(across, along);
        let tongue = max(1.0 - angle / 0.42, 0.72 * (1.0 - abs(angle - 0.8) / 0.34));
        let flame = (length(at) - reach * max(tongue, 0.40)) * 0.55;
        let fade = min(1.0, 3.0 * point.shot);
        out = still_over(vec3<f32>(0.10, 0.012, 0.0), 0.85 * fade * still_in(flame - 1.2 * point.pixel, point.pixel), out);
        out = still_over(look.shot.rgb * FLASH, fade * still_in(flame, point.pixel), out);
        out = still_over(FLAME_CORE * FLASH, fade * still_in(flame + max(0.07, 0.9 * point.pixel), point.pixel), out);
    }
    return out;
}

// A channel, in every look: two arcs that chase each other on a track of `half` a width, `aside` the track's
// middle line. Nothing stands between them, so it is no progress; the dark track parts them from pale ground.
// `angle` counts clockwise and `phase` once round, both in turns; lengths are in radii of what it runs around.
fn still_channel(aside: f32, half: f32, angle: f32, phase: f32, pixel: f32, look: StillLook) -> StillColor {
    let turn = fract((angle - phase) * 2.0);
    let arc = still_in((abs(turn - 0.5) - 0.24) * 3.14, pixel);
    let track = 0.75 * still_ring(aside, 0.0, half + pixel, pixel);
    let below = still_over(vec3<f32>(0.01, 0.012, 0.02), track, StillColor(vec3<f32>(0.0), 0.0));
    return still_over(look.progress.rgb * 2.0, still_ring(aside, 0.0, half, pixel) * arc * look.progress.a, below);
}

// The channel's arcs around a ball, just outside its outline, at least `thin` wide to either side of their
// middle. `r` and `disk` as in StillPoint.
fn still_channel_ball(disk: vec2<f32>, r: f32, phase: f32, thin: f32, pixel: f32, look: StillLook) -> StillColor {
    let half = max(thin, 1.2 * pixel);
    return still_channel(r - 1.0 - half, half, atan2(disk.x, -disk.y) / 6.2831853, phase, pixel, look);
}

// What the unit does, in front of its ball: its load, the progress of a cast.
fn still_front(point: StillPoint, look: StillLook) -> StillColor {
    var out = StillColor(vec3<f32>(0.0), 0.0);
    let r = point.r;
    if (point.shot > 0.0 && point.melee) {
        // A blade that sweeps across the target's side.
        let angle = atan2(point.disk.x * point.aim.y - point.disk.y * point.aim.x, dot(point.disk, point.aim));
        let head = mix(-0.7, 1.25, min(point.shot_life * 2.0, 1.0));
        let behind = (head - angle) / 1.9;
        let half = 0.21 * max(1.0 - behind, 0.0) * smoothstep(0.0, 0.18, behind);
        let away = abs(r - 1.02) - half;
        let seen = step(0.02, half) * min(1.0, 3.0 * (1.0 - point.shot_life)) * look.blow.a;
        out = still_over(vec3<f32>(0.015), 0.85 * seen * still_in(away - 1.3 * point.pixel, point.pixel), out);
        out = still_over(look.blow.rgb * FLASH, seen * still_in(away, point.pixel), out);
    }
    if (point.building) {
        out = still_join(still_building(point, look), out);
    }
    if (point.progress >= 0.0 && point.done <= 0.0) {
        let turn = fract(atan2(point.disk.x, -point.disk.y) / 6.2831853);
        let half = max(0.085, 1.2 * point.pixel);
        let ring = still_ring(r, 1.0 + half, half, point.pixel);
        let filled = still_in((turn - point.progress) * 6.28, point.pixel);
        out = still_over(vec3<f32>(0.01, 0.012, 0.02), 0.75 * still_ring(r, 1.0 + half, half + point.pixel, point.pixel), out);
        out = still_over(look.progress.rgb * 2.0, ring * filled * look.progress.a, out);
    }
    if (point.progress >= 0.0 && point.done > 0.0 && point.done < 1.0) {
        let ring = still_ring(r, 1.0 + 0.45 * point.done, 0.07 * (1.0 - point.done) + 0.5 * point.pixel, point.pixel);
        out = still_over(look.progress.rgb * 2.0, ring * (1.0 - point.done), out);
    }
    if (point.channel >= 0.0) {
        out = still_join(still_channel_ball(point.disk, r, point.channel, 0.085, point.pixel, look), out);
    }
    if (point.load != 0u) {
        let size = look.crystal.a;
        let at = point.disk - vec2<f32>(0.66, 0.66);
        var gem = 0.0;
        var tone = look.gas.rgb;
        if (point.load == 1u) {
            gem = (abs(at.x) * 1.45 + abs(at.y)) / 1.76 - 0.62 * size;
            tone = look.crystal.rgb * select(0.62, 1.15, at.x < 0.0);
        } else {
            gem = length(at) - 0.82 * size;
        }
        let shine = 1.0 - smoothstep(0.0, 0.4 * size, length(at + vec2<f32>(0.28, 0.32) * size));
        out = still_over(vec3<f32>(0.01), still_in(gem - max(0.06, 1.2 * point.pixel), point.pixel), out);
        out = still_over(mix(tone, vec3<f32>(1.0), 0.75 * shine), still_in(gem, point.pixel), out);
    }
    return out;
}

// The shell that takes a hit in front of a unit with a 3D model: a bright line around the whole unit, and a
// little of its light inside. `drawn` is in radii of the unit's bubble, `hit` 1 to 0.
fn still_struck_shell(drawn: vec2<f32>, hit: f32, pixel: f32) -> StillColor {
    // A model stands on its ring and reaches higher than its bubble.
    let r = length(drawn - vec2<f32>(0.0, SHELL_LIFT));
    let seen = min(1.0, 2.5 * hit);
    let half = max(0.045, 0.9 * pixel);
    let out = still_over(SHIELD_BLINK, 0.25 * hit * pow(min(r / SHELL_RADIUS, 1.0), 4.0) * still_in(r - SHELL_RADIUS, pixel), StillColor(vec3<f32>(0.0), 0.0));
    let dark = still_over(vec3<f32>(0.0, 0.01, 0.05), 0.6 * seen * still_ring(r, SHELL_RADIUS, half + pixel, pixel), out);
    return still_over(SHELL_LIGHT, seen * still_ring(r, SHELL_RADIUS, half, pixel), dark);
}

fn still_shade(point: StillPoint, look: StillLook) -> StillColor {
    let r = clamp(point.r, 0.0, 1.0);
    let r2 = r * r;
    let toward = point.disk / max(length(point.disk), 1e-4);
    let facing = dot(point.ball, point.light);

    // The ball's own shading: full on the plate, a third on the picture.
    let lit = 0.30 + 1.0 * smoothstep(-0.55, 0.95, facing);
    let ball_shade = mix(1.0, lit, look.body.z);

    var plate = mix(look.plate.rgb, point.owner, look.body.x);
    plate *= ball_shade * (1.0 + look.body.y * exp(-3.5 * r2));
    let below = smoothstep(-0.35, 0.9, point.disk.y);
    plate *= 1.0 - 0.75 * point.danger * below;
    let blink = select(HULL_BLINK, SHIELD_BLINK, point.shielded);
    // A large bubble blinks less, as its area would else flash a part of the screen.
    let struck = clamp(point.hit * mix(0.3, 1.0, smoothstep(0.02, 0.055, point.pixel)), 0.0, 1.0);
    plate = mix(plate, blink, clamp(struck * look.struck.y, 0.0, 1.0));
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
    if (point.unpowered) {
        picture = vec3<f32>(dot(picture, STILL_LUMA)) * (1.0 - look.state.w);
    }
    picture *= 1.0 + 0.35 * point.shot * look.shot.a;
    // The struck picture is inked dark red (blue when the shield took it) on a lit plate: it shows on
    // pale pictures as on dark ones, and is no light on the rim, as a shot is.
    let inked = select(vec3<f32>(0.75, 0.02, 0.01), vec3<f32>(0.01, 0.12, 0.75), point.shielded);
    picture = mix(picture, inked * (0.12 + dot(picture, STILL_LUMA)), clamp(struck * look.struck.x, 0.0, 1.0));
    var cover = point.picture.a;
    if (point.raising) {
        // What will stand here is a pale plan; it fills with the real picture from below.
        let height = 0.5 - 0.5 * point.disk.y / look.tile.y;
        let open = still_in(point.gauge - height, point.pixel);
        let plan = look.progress.rgb * (0.15 + 1.6 * dot(picture, STILL_LUMA));
        picture = mix(picture, plan, open);
        cover *= mix(1.0, look.state.y, open);
        out = still_over(picture, cover, out);
        let level = still_in(abs(height - point.gauge) * look.tile.y * 2.0 - 1.0 * point.pixel, point.pixel);
        out = still_over(look.progress.rgb * 2.0, level * 0.9, out);
    } else {
        out = still_over(picture, cover, out);
    }

    if (point.hit > 0.0 && !point.shielded && look.struck.w > 0.0) {
        // Bright with a dark edge, it shows on pale pictures as on dark ones.
        let half = clamp(look.struck.w, 1.3 * point.pixel, 3.6 * point.pixel);
        let tear = still_tear(point.disk, point.seed, half);
        let seen = min(1.0, 2.5 * point.hit);
        out = still_over(vec3<f32>(0.03, 0.004, 0.0), 0.9 * seen * still_in(tear - 1.2 * point.pixel, point.pixel), out);
        out = still_over(TEAR, seen * still_in(tear, point.pixel), out);
    }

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
    // On a building they are thin scars, or they would cover its small picture.
    let scar = cracked * select(0.6, 0.45 * (1.0 - smoothstep(0.014, 0.022, point.pixel)), point.building);
    out = still_over(vec3<f32>(0.85, 0.9, 0.95), scar, out);
    if (point.building && point.danger > 0.0) {
        // A building is charred up to a ragged line that smoulders: dark and bright tell it where
        // the ember's red is not seen.
        let ragged = 0.045 * sin(point.disk.x * 7.0 + point.seed) + 0.02 * sin(point.disk.x * 19.0 + 2.0 * point.seed);
        let above = 0.5 - 0.5 * point.disk.y / look.tile.y - 0.36 * point.danger - ragged;
        out = still_over(vec3<f32>(0.012, 0.01, 0.01), 0.8 * still_in(above, 0.08), out);
        let line = still_in(abs(above) * 2.0 * look.tile.y - max(0.02, 0.8 * point.pixel), point.pixel);
        out = still_over(FLAME_CORE * mix(0.7, 2.0, point.pulse), 0.9 * line, out);
    }
    let foot = smoothstep(0.35, 1.0, r) * smoothstep(-0.15, 0.8, toward.y);
    // It would light up what is charred.
    let ember = select(1.0, 0.35, point.building);
    out = still_light(DANGER_GLOW * ember * foot * point.danger * (0.35 + 0.65 * point.pulse), out);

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
    // On a building's large tile it is held back: it would light a part of the screen.
    let flare = select(1.0, 0.6, point.building) * f32(!point.melee) * clamp(lobe * look.shot.a, 0.0, 1.0) * (1.0 - 0.85 * point.line);
    let hot = FLASH * mix(look.shot.rgb, FLAME_CORE, flare * flare);
    out = still_over(hot, flare, out);
    // The line itself flares there, white-hot in the middle of the arc.
    let arc = smoothstep(0.35, 0.8, dot(toward, point.aim)) * min(1.0, 2.5 * point.shot) * f32(point.shot > 0.0 && !point.melee);
    let ablaze = FLASH * mix(look.shot.rgb, FLAME_CORE, smoothstep(0.75, 0.97, dot(toward, point.aim)));
    out = still_over(ablaze, clamp(point.line * arc * look.fire.x, 0.0, 1.0), out);
    if (point.hidden) {
        let seen = mix(look.hidden.z, 1.0, point.line);
        out = StillColor(out.color * seen, out.alpha * seen);
    }
    return out;
}
