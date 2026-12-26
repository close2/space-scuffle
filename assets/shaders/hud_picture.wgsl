// The command panel's pictures (crates/client/src/hud_pictures/render.rs): one frame of a flipbook
// atlas drawn into a square of the picture sheet, or into the portrait.
//
// - The vertex stage finds the subject: the box of the opaque texels of one layer of the `fit`
//   atlas, read from a small mip level. The square around that box, widened by `margin`, is the part
//   of the frame the picture shows, so a small unit fills its picture as a large one does. The portrait
//   always fits the first idle layer, so the picture stands still while the unit moves in it.
// - The fragment stage samples the `shown` atlas there, blends two layers as the bubble does, and
//   writes straight alpha, which egui expects of an image.
// - A locked still is the same picture in grey, each as bright on average as every other, so that a
//   dark creature is no black shape on a dark button.
// - Boxes and windows are shares of the whole frame. A trimmed atlas holds only its window of it.

struct Picture {
    // Part of the frame the shown atlas holds: corner, size.
    shown_window: vec4<f32>,
    // Part of the frame the fit atlas holds: corner, size.
    fit_window: vec4<f32>,
    // The two layers shown and the layer the subject is found in.
    layers: vec3<u32>,
    // Weight of the second layer, from 0 to 1.
    blend: f32,
    // Room around the subject, as a share of its box's longer side.
    margin: f32,
    // Bit 0: the shown atlas has alpha. Bit 1: the fit atlas has. Bit 2: a locked still.
    flags: u32,
    // How much brighter than the atlas the picture's darkest parts are. The curve bends, so that its
    // brightest parts keep their colour.
    gain: f32,
    // How far the picture closes in on the shorter side of the subject's box, from 0 to 1.
    crop: f32,
}

@group(0) @binding(0) var<uniform> picture: Picture;
@group(0) @binding(1) var shown_atlas: texture_2d_array<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;
@group(0) @binding(3) var fit_atlas: texture_2d_array<f32>;

const SHOWN_ALPHA: u32 = 1u;
const FIT_ALPHA: u32 = 2u;
const LOCKED: u32 = 4u;
// Longest side of the mip level the subject is looked for in, in texels.
const FIT_TEXELS: u32 = 64u;
// Alpha from which a texel belongs to the subject.
const SUBJECT_ALPHA: f32 = 0.2;
// Average brightness of a locked still, as the eye sees it: 0 is black, 1 is white.
const LOCKED_BRIGHTNESS: f32 = 0.5;
// Most the darkest parts of a locked still are lifted, so that no noise of the atlas shows.
const LOCKED_GAIN: f32 = 16.0;
// How much of its colour a locked still keeps.
const LOCKED_COLOR: f32 = 0.25;
// Samples per side of a texel of the picture.
const TAPS: i32 = 4;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    // Place in the frame, as shares of it.
    @location(0) place: vec2<f32>,
    // Gain of a locked still, by its subject's brightness.
    @location(1) @interpolate(flat) locked_gain: f32,
}

// `value`, from 0 to 1, with its darkest parts `gain` times as bright and 1 kept.
fn lifted(value: vec3<f32>, gain: f32) -> vec3<f32> {
    return value * gain / (1.0 + value * (gain - 1.0));
}

// Brightness of a linear colour as the eye sees it, from 0 to 1.
fn brightness(color: vec3<f32>) -> f32 {
    return pow(dot(color, vec3<f32>(0.2126, 0.7152, 0.0722)), 1.0 / 2.2);
}

// A mip level of the fit atlas small enough to read whole, and the stride to read it with: an atlas
// without mip levels has no such level.
fn fit_level() -> vec2<u32> {
    var level = 0u;
    var size = textureDimensions(fit_atlas, 0u);
    while max(size.x, size.y) > FIT_TEXELS && level + 1u < textureNumLevels(fit_atlas) {
        level += 1u;
        size = textureDimensions(fit_atlas, level);
    }
    return vec2<u32>(level, max(max(size.x, size.y) / FIT_TEXELS, 1u));
}

// The gain that brings the subject's average brightness to LOCKED_BRIGHTNESS.
fn gain_when_locked() -> f32 {
    let read = fit_level();
    let size = textureDimensions(fit_atlas, read.x);
    var sum = vec2<f32>(0.0);
    for (var y = 0u; y < size.y; y += read.y) {
        for (var x = 0u; x < size.x; x += read.y) {
            let layer = i32(picture.layers.z);
            let texel = textureLoad(fit_atlas, vec2<u32>(x, y), layer, i32(read.x));
            if texel.a > SUBJECT_ALPHA {
                sum += vec2<f32>(brightness(texel.rgb), 1.0);
            }
        }
    }
    let mean = clamp(sum.x / max(sum.y, 1.0), 0.001, 0.999);
    let gain = LOCKED_BRIGHTNESS * (1.0 - mean) / (mean * (1.0 - LOCKED_BRIGHTNESS));
    return min(gain, LOCKED_GAIN);
}

// The subject's box in the frame (corner, far corner): the whole frame for an atlas without alpha
// or an empty layer.
fn subject_box() -> vec4<f32> {
    let whole = vec4<f32>(0.0, 0.0, 1.0, 1.0);
    if (picture.flags & FIT_ALPHA) == 0u {
        return whole;
    }
    let read = fit_level();
    let level = read.x;
    let stride = read.y;
    let size = textureDimensions(fit_atlas, level);
    var low = vec2<u32>(size);
    var high = vec2<u32>(0u);
    for (var y = 0u; y < size.y; y += stride) {
        for (var x = 0u; x < size.x; x += stride) {
            let texel = vec2<u32>(x, y);
            if textureLoad(fit_atlas, texel, i32(picture.layers.z), i32(level)).a > SUBJECT_ALPHA {
                low = min(low, texel);
                high = max(high, texel + stride);
            }
        }
    }
    if high.x <= low.x || high.y <= low.y {
        return whole;
    }
    let corner = picture.fit_window.xy;
    let scale = picture.fit_window.zw / vec2<f32>(size);
    return vec4<f32>(corner + vec2<f32>(low) * scale, corner + vec2<f32>(high) * scale);
}

@vertex
fn picture_vs(@builtin(vertex_index) index: u32) -> Varyings {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    let subject = subject_box();
    let extent = subject.zw - subject.xy;
    let long = max(extent.x, extent.y);
    let short = min(extent.x, extent.y);
    let side = mix(long, short, picture.crop) * (1.0 + 2.0 * picture.margin);
    var corner = (subject.xy + subject.zw - side) * 0.5;
    // A tall subject that is cropped keeps its head and loses its feet.
    corner.y = min(corner.y, subject.y - side * picture.margin);
    var out: Varyings;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.place = corner + uv * side;
    out.locked_gain = 1.0;
    if (picture.flags & LOCKED) != 0u {
        out.locked_gain = gain_when_locked();
    }
    return out;
}

// The shown atlas at `uv`, premultiplied, and nothing outside its window.
fn premultiplied(uv: vec2<f32>, layer: u32, ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return vec4<f32>(0.0);
    }
    let texel = textureSampleGrad(shown_atlas, atlas_sampler, uv, layer, ddx, ddy);
    if (picture.flags & SHOWN_ALPHA) == 0u {
        return vec4<f32>(texel.rgb, 1.0);
    }
    return vec4<f32>(texel.rgb * texel.a, texel.a);
}

@fragment
fn picture_fs(in: Varyings) -> @location(0) vec4<f32> {
    let uv = (in.place - picture.shown_window.xy) / picture.shown_window.zw;
    // An atlas's coarse levels mix the colour of transparent texels into the subject's rim, which
    // is most of a small picture. So the picture is averaged here, premultiplied, from finer ones.
    let ddx = dpdx(uv) / f32(TAPS);
    let ddy = dpdy(uv) / f32(TAPS);
    var sum = vec4<f32>(0.0);
    for (var row = 0; row < TAPS; row += 1) {
        for (var column = 0; column < TAPS; column += 1) {
            let step = vec2<f32>(f32(column), f32(row)) - f32(TAPS - 1) * 0.5;
            let at = uv + step.x * ddx + step.y * ddy;
            sum += mix(
                premultiplied(at, picture.layers.x, ddx, ddy),
                premultiplied(at, picture.layers.y, ddx, ddy),
                picture.blend,
            );
        }
    }
    sum /= f32(TAPS * TAPS);
    let color = sum.rgb / max(sum.a, 0.001);
    if (picture.flags & LOCKED) != 0u {
        let before = brightness(color);
        let after = lifted(vec3<f32>(before), in.locked_gain).x;
        let grey = vec3<f32>(pow(after, 2.2));
        let tinted = color * pow(after / max(before, 0.001), 2.2);
        return vec4<f32>(clamp(mix(grey, tinted, LOCKED_COLOR), vec3<f32>(0.0), vec3<f32>(1.0)), sum.a);
    }
    return vec4<f32>(min(lifted(color, picture.gain), vec3<f32>(1.0)), sum.a);
}
