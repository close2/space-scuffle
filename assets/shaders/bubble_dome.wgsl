// assets/shaders/bubble_dome.wgsl
// Unified shader for Mobile Unit Spheres and Building Hemisphere Domes in Space Scuffle.
// Implements Plan 20:
// - Camera view-plane basis from view.world_from_view matrix (screen_right, screen_up, screen_forward)
// - Screen-space 1:1 circular disc projection discarding perspective-stretched elliptical ears
// - Zero-tilt character orientation and studio rim specular highlights
// - Directional indicator re-engineered as a sleek rim arc confined strictly to outer Fresnel annulus [0.86, 0.98]
// - Dynamic video texture array sampling with spherical lens magnification
// - Flipbook layer chosen from the shared flipbook clock and per-bubble lanes, with frame blending
// - Voronoi spiderweb glass fractures, worn scanlines and the critical brown-out (B-120)

// - Effect shell (plan 2026-11-09-effect-visualization WP8, binding 4): the vertex stage sinks the
//   bubble into the ground (the terrain's depth hides what is below it); the fragment stage stains
//   it with soil near the ground, tints it, lights its outline and veils its media. All zero is
//   the bubble as it was.
// - Fog of war (plan 2026-12-02-fog-of-war-presentation D-5, binding 5 and the shell's fog
//   darkening): a snapshot image in the fog is shaded by its cell's fog level, as the ground is.
// - Matted media (plan 2026-12-09-grey-backdrop-ml-matting D-8, FLAG_MEDIA_ALPHA): an atlas
//   with straight alpha is premultiplied after the sample, its frames blend premultiplied, and
//   its coverage scales the disc's opacity, so where it is transparent only the glass (Fresnel
//   rim, glare, signals) is drawn over the scene. Without the flag every value is computed as
//   before the flag existed.
// - Trimmed media (plan 2026-12-16-flipbook-media-memory D-3, WP5): an atlas from a trimmed GPU
//   file holds only the content rectangle of each frame, which the uniform's content lanes name
//   in frame pixels. `sample_media` maps the frame's UV into it and returns transparency outside
//   it, as the untrimmed frame holds there; an atlas of whole frames (all three lanes 0) is
//   sampled at the frame's UV exactly as before.
// - Owner's mark (Q0283): the outline of every bubble is a line in its owner's colour, the one
//   the minimap's dots use, so own and enemy units of one faction tell apart at a glance.
// - Behind the terrain (Q0287): with BEHIND_TERRAIN the bubble is drawn where higher ground
//   covers it (client::behind_terrain), faint, its owner's line stronger than its body.
// - Still looks (client::bubble_look): a bubble whose feature flags name one is drawn by
//   still_fragment and bubble_still.wgsl instead. The video look takes from them only the arcs
//   around a unit that channels, STILL_CHANNEL in is_attacking beside its own bit 0.

#import bevy_pbr::mesh_view_bindings::{view, globals}
#import bevy_pbr::forward_io::{Vertex, VertexOutput}
#import bevy_pbr::mesh_functions
#import bevy_pbr::mesh_bindings::mesh
#import bevy_pbr::view_transformations::position_world_to_clip
// Both modules declare the sampler at one binding, so a shader may take it from one of them only.
#ifdef TONEMAP_IN_SHADER
#import bevy_core_pipeline::tonemapping::tone_mapping
#import bevy_core_pipeline::tonemapping_lut_bindings::dt_lut_sampler
#else
#import bevy_pbr::mesh_view_bindings::dt_lut_sampler
#endif
#import "shaders/fog_of_war.wgsl"::{FogOfWarLook, fog_of_war_shade}
#import "shaders/bubble_still.wgsl"::{StillLook, StillPoint, StillColor, still_decay, still_shade, still_behind, still_front, still_join, still_shell, still_tile, still_channel_ball, still_struck_shell}

struct BubbleUniform {
    team_color: vec4<f32>,
    world_pos: vec3<f32>,
    radius: f32,
    shape_kind: u32,             // 0 = UnitSphere, 1 = BuildingDome
    heading_angle_rad: f32,
    aim_angle_rad: f32,
    is_attacking: u32,
    anim_state: u32,
    anim_origin: u32,            // Flipbook clock time of elapsed zero (offset 52)
    hp_ratio: f32,               // 1.0 = pristine, <0.75 = cracks, <0.35 = critical
    shield_ratio: f32,           // 0.0..1.0 outer sheen
    shield_hit_flash: f32,       // Decaying ripple intensity
    hull_hit_angle_rad: f32,     // Direction of last damage impact
    hull_hit_flash: f32,         // Decaying impact flare
    build_progress: f32,         // Built share of the shell's height while anim_state is Constructing (0.0..1.0)
    selected: u32,
    cloaked: u32,
    feature_flags: u32,          // Bitmask controlling modular optics (offset 88)
    frame_base: u32,             // First layer of the slice, or the fixed layer (offset 92)
    optics_media: vec4<f32>,     // exposure stops, F0, Fresnel power, reflection strength
    optics_glare: vec4<f32>,     // roughness, glare strength, hit strength, angular width
    optics_signals: vec4<f32>,   // selection strength, alpha, facing strength, attack strength
    optics_light: vec4<f32>,     // world direction toward light, normalized illuminance
    anim_period: u32,            // Clock units of one pass over the slice (offset 160)
    frame_count: u32,            // Layers in the slice
    anim_mode: u32,              // Mode in bits 0-1 (ANIM_MODE_*), blend request in bit 2
    anim_offset: u32,            // Loop phase offset in clock units, below anim_period
    seed: u32,                   // The bubble's entity id: a stable per-bubble seed (offset 176)
    content_origin: u32,         // Content rectangle's x | y << 16 in frame pixels (D-3)
    content_size: u32,           // Its width | height << 16
    content_frame: u32,          // The frame's width | height << 16; 0 = the atlas holds whole frames
};

// The shared flipbook clock (client/src/flipbook_clock.rs), written in place once per frame.
struct FlipbookClock {
    now: u32,                    // Presented time in 1/1024 simulation tick
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

@group(2) @binding(0) var<uniform> bubble: BubbleUniform;
@group(2) @binding(1) var video_texture: texture_2d_array<f32>;
// No sampler of its own (client::bubble_shader::BubbleDomeMaterial): the atlas is read through the view's
// `dt_lut_sampler`, trilinear and clamped to the edge as client::media::atlas_sampler is.
@group(2) @binding(3) var<storage, read> flipbook_clock: FlipbookClock;

// client::bubble_shader::ShellUniformGpu: the effects' modulation of this bubble.
struct ShellUniform {
    tint: vec4<f32>,             // linear RGB, share of the media replaced
    rim: vec4<f32>,              // linear RGB of the outline light, strength
    shape: vec4<f32>,            // sink (world units), veil (0..1), soil height (world units), ground y
    driven: vec4<f32>,           // x = 1 when effects drive the concealment look; y = matte; z = shadow taken away (client::glass_shadow); w = fog darkening (1 - the fog level of a snapshot's cell)
};

@group(2) @binding(4) var<uniform> shell: ShellUniform;

// The fog of war's look (client::terrain::FogOfWarParams, the terrain's binding 110), shared by
// every bubble material (client::bubble_shader::FOG_OF_WAR_LOOK_BUFFER). Read only where the
// shell's fog darkening is above zero: a snapshot image in the fog (plan
// 2026-12-02-fog-of-war-presentation D-5).
@group(2) @binding(5) var<storage, read> fog_look: FogOfWarLook;

// The looks with a still picture (client::bubble_look::STILL_LOOKS_BUFFER): clear, tinted, solid. Read by a
// bubble whose feature flags name one, and by a video whose unit channels.
@group(2) @binding(6) var<storage, read> still_looks: array<StillLook, 3>;

// The mesh vertex of bevy_pbr (mesh.wgsl) without skinning or morph targets, which bubbles never
// have, moved down by the shell's sink. With no sink it computes exactly what Bevy's does.
@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
#ifdef VERTEX_NORMALS
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
#endif
#ifdef VERTEX_POSITIONS
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    let middle = world_from_local[3].xyz;
    out.world_position = vec4<f32>(middle + (out.world_position.xyz - middle) * still_reach(), out.world_position.w);
    out.world_position.y -= shell.shape.x;
    out.position = position_world_to_clip(out.world_position.xyz);
    if (still_look() != 0u || still_reach() > 1.0) {
        let depth_point = still_depth_point(middle - vec3<f32>(0.0, shell.shape.x, 0.0), out.world_position.xyz);
        let own = position_world_to_clip(depth_point);
        out.position.z = own.z / own.w * out.position.w;
    }
    if ((bubble.feature_flags & FLAG_MODEL) != 0u && bubble.anim_period == 0u && still_shield_hit() <= 0.0) {
        // Its unit wears a 3D model (client::unit_models): only its shots and its struck shield are drawn
        // here. Without a fight no triangle has an area.
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
#endif
#ifdef VERTEX_UVS_A
    out.uv = vertex.uv;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = vertex.uv_b;
#endif
#ifdef VERTEX_TANGENTS
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex.instance_index);
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
#ifdef VISIBILITY_RANGE_DITHER
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex.instance_index, world_from_local[3]);
#endif
    return out;
}

// Modular Feature Bitflags
const FLAG_CLOAKED: u32 = 1u;         // 1 << 0
const FLAG_SELECTED: u32 = 2u;        // 1 << 1
const FLAG_GLARE: u32 = 4u;           // 1 << 2: Studio crescent rim specular reflections
const FLAG_FRESNEL: u32 = 8u;         // 1 << 3: Iridescent thin-film Fresnel rim
const FLAG_INNER_WARP: u32 = 16u;     // 1 << 4: View-aligned spherical lens warp
const FLAG_CRACKS: u32 = 32u;         // 1 << 5: Voronoi glass cracks & electrical arcing
const FLAG_CRT_GLITCH: u32 = 64u;     // 1 << 6: damage look: worn scanlines, critical brown-out
const FLAG_SPEED_BOOSTED: u32 = 128u; // 1 << 7: Pulsing rim trailing a boosted unit
const FLAG_FACING_STRIPE: u32 = 256u; // 1 << 8: Rim-confined facing indicator
const FLAG_ATTACK_APERTURE: u32 = 512u;// 1 << 9: Target-lock weapon aperture
const FLAG_FRAME_BLEND: u32 = 1024u;   // 1 << 10: Blend consecutive flipbook layers of a loop
const FLAG_MEDIA_ALPHA: u32 = 2048u;   // 1 << 11: The atlas carries straight alpha (D-8)
const FLAG_LOOK_SHIFT: u32 = 12u;      // bits 12-13: 0 the videos, else 1 + the index in still_looks
const FLAG_LOOK_MASK: u32 = 3u;
const FLAG_MODEL: u32 = 16384u;        // 1 << 14: the unit wears a 3D model; only its shots and struck shield are drawn here
const FLAG_INSTANCE_LANES: u32 = 32768u; // 1 << 15: heading and build progress come with the mesh instance

// The lanes of a bubble in a still look (client::bubble_look::BubbleStills::restyle), which plays no
// flipbook: frame_base is the still's layer, anim_period and anim_origin the loop of its shots and
// the time in it at which one is released, frame_count the time of its last hit, anim_offset the
// circle of the frame it shows.
const STILL_HIT_BIT: u32 = 16u;        // of anim_mode: frame_count holds a hit
const STILL_SHIELD_BIT: u32 = 32u;     // of anim_mode: the shield took it
// What the unit does (client::bubble_look::StillSigns), in is_attacking.
const STILL_MELEE: u32 = 1u;
const STILL_MOVING: u32 = 2u;          // shield_hit_flash holds the tick it set off or stopped
const STILL_CRYSTAL: u32 = 4u;
const STILL_GAS: u32 = 8u;
const STILL_ANCHORED: u32 = 16u;
const STILL_CHANNEL: u32 = 32u;
const STILL_WORKING: u32 = 64u;
const STILL_FLYING: u32 = 128u;
const STILL_HIDDEN: u32 = 256u;        // cloaked or burrowed
const STILL_REACHING: u32 = 62u;       // the signs drawn beyond the outline
// How far beyond its outline a still bubble with such a sign draws, in radii.
const STILL_REACH: f32 = 1.85;
// The same of a building at rest: its tile's corners and its gauge.
const STILL_TILE_REACH: f32 = 1.35;
// How far above the foot of a still bubble its lowest part is taken to stand, in radii: clear of the ground.
const STILL_FOOT_LIFT: f32 = 0.05;
const STILL_GAUGE: u32 = 512u;         // a building that could work: it has a gauge
const STILL_WORKS: u32 = 1024u;        // it works: build_progress is the gauge's level
const STILL_MORPHS: u32 = 2048u;       // that work changes it
const STILL_UNPOWERED: u32 = 4096u;

// The bubble's heading in radians: of its mesh instance where client::bubble_shader::InstanceLanes put it, in the
// bits of the lightmap's rectangle that no bubble has, else of its uniform.
fn own_heading(instance: u32) -> f32 {
    if ((bubble.feature_flags & FLAG_INSTANCE_LANES) != 0u) {
        return bitcast<f32>(mesh[instance].lightmap_uv_rect.x);
    }
    return bubble.heading_angle_rad;
}

// The built share of the bubble's shell, or its gauge's level, from the same place.
fn own_progress(instance: u32) -> f32 {
    if ((bubble.feature_flags & FLAG_INSTANCE_LANES) != 0u) {
        return bitcast<f32>(mesh[instance].lightmap_uv_rect.y);
    }
    return bubble.build_progress;
}

// The bubble's look: 0 the videos, else 1 + the index in still_looks.
fn still_look() -> u32 {
    return (bubble.feature_flags >> FLAG_LOOK_SHIFT) & FLAG_LOOK_MASK;
}

// The point whose depth a still bubble has at `drawn`, a point of its mesh, which reaches beyond the
// bubble while the bubble shows a sign: of a ball its own surface, and beyond its outline, as all over
// a building's tile, the plane through its middle that faces the camera. So nothing a look draws covers
// the bar of its own bubble, which stands clear of both (client::indicators::BAR_HEIGHT), and a grown
// mesh covers no neighbour's. Where that plane dips below the bubble's foot it comes forward just
// enough to clear the ground. The shots of a unit with a 3D model lie just in front of the model.
fn still_depth_point(middle: vec3<f32>, drawn: vec3<f32>) -> vec3<f32> {
    let sphere = bubble.shape_kind == 0u;
    let toward = normalize(view.world_position - middle);
    let offset = (drawn - middle) / bubble.radius;
    let aside = offset - toward * dot(offset, toward);
    var hull = select(0.0, sqrt(max(1.0 - dot(aside, aside), 0.0)), sphere);
    if ((bubble.feature_flags & FLAG_MODEL) != 0u) {
        hull = MODEL_SHOT_DEPTH;
    }
    let foot = select(0.0, -1.0, sphere) + STILL_FOOT_LIFT;
    let clear_of_ground = (foot - aside.y) / max(toward.y, 0.1);
    return middle + bubble.radius * (aside + toward * max(hull, clear_of_ground));
}

// The blink of a hit the shield took, 1 to 0.
fn still_shield_hit() -> f32 {
    if ((bubble.anim_mode & STILL_SHIELD_BIT) == 0u) {
        return 0.0;
    }
    return still_decay(flipbook_clock.now - bubble.frame_count, still_looks[2].times.y);
}

// Size of the drawn sphere in radii: a still bubble grows while it draws beyond its outline, and a video
// while its unit channels.
fn still_reach() -> f32 {
    let reaching = (bubble.is_attacking & STILL_REACHING) != 0u || bubble.anim_period != 0u
        || bubble.hull_hit_angle_rad > 0.0 || bubble.shield_hit_flash > 0.0
        || (bubble.feature_flags & FLAG_MODEL) != 0u;
    let resting = select(1.0, STILL_TILE_REACH, bubble.shape_kind == 1u);
    let channels = bubble.shape_kind == 0u && (bubble.is_attacking & STILL_CHANNEL) != 0u;
    return select(select(1.0, STILL_REACH, channels), select(resting, STILL_REACH, reaching), still_look() != 0u);
}

// How far in front of the bubble's middle the shots of a unit with a 3D model are drawn, in radii: before
// every part of the model (MODEL_NEAREST in unit_model.wgsl) and behind the bubble's bar.
const MODEL_SHOT_DEPTH: f32 = 0.8;

// Clock units since the tick `tick`.
fn still_since(tick: f32) -> f32 {
    return f32(flipbook_clock.now - u32(max(tick, 0.0)) * 1024u);
}

// A wave's phase in [0, 1) of `seconds` a turn, the bubble's own.
fn still_phase(seconds: f32, seed: f32) -> f32 {
    let period = max(u32(seconds * 25600.0), 1u);
    return fract(f32(flipbook_clock.now % period) / f32(period) + seed * 0.618);
}

// Flipbook modes in bits 0-1 of anim_mode (client::flipbook_clock::FlipbookMode)
const ANIM_MODE_FIXED: u32 = 0u;      // always frame_base
const ANIM_MODE_LOOP: u32 = 1u;       // cycles frame_count layers once per anim_period
const ANIM_MODE_ONCE_HOLD: u32 = 2u;  // plays once, then holds the last layer
const ANIM_MODE_ONCE: u32 = 3u;       // plays once, then shows frame_base again
const ANIM_MODE_MASK: u32 = 3u;
const ANIM_BLEND_BIT: u32 = 4u;       // bit 2: these lanes ask for frame blending (any mode but fixed)
const ANIM_NO_WRAP_BIT: u32 = 8u;     // bit 3: a blending loop's last layer does not blend into its first

// The owner's mark (section 11 of the fragment stage): its width as a share of the radius, held
// between a least and a greatest width in pixels, so the smallest unit keeps a readable line at
// the farthest zoom and a large structure gets no heavy one; then its opacity.
const OWNER_MARK_WIDTH: f32 = 0.07;
const OWNER_MARK_MIN_PIXELS: f32 = 1.75;
const OWNER_MARK_MAX_PIXELS: f32 = 3.5;
const OWNER_MARK_ALPHA: f32 = 0.95;

// Share of the opacity a bubble keeps where it is seen through the terrain (section 13): of its
// body and of its owner's mark. Low enough that the ground in front still reads as in front.
const BEHIND_TERRAIN_BODY: f32 = 0.6;
const BEHIND_TERRAIN_MARK: f32 = 0.75;

// The layers a bubble shows at one clock time.
struct FlipbookSample {
    layer: u32,
    next_layer: u32,          // layer blended in; equals layer when not blending
    blend_numerator: u32,     // weight of next_layer = blend_numerator / blend_denominator
    blend_denominator: u32,   // the period when the lanes blend, else 0
};

// Mirror of client::flipbook_clock::flipbook_sample, operation for operation. Every value is a
// u32 and WGSL u32 arithmetic wraps, as the Rust mirror's wrapping operations do, so radv,
// lavapipe and the CPU choose the same layer at every frame boundary. Floats near k/count would not.
fn flipbook_select(
    now: u32,
    origin: u32,
    base: u32,
    period: u32,
    count: u32,
    mode_bits: u32,
    offset: u32,
) -> FlipbookSample {
    var sample = FlipbookSample(base, base, 0u, 0u);
    let mode = mode_bits & ANIM_MODE_MASK;
    let blend = (mode_bits & ANIM_BLEND_BIT) != 0u;
    if (mode == ANIM_MODE_FIXED || period == 0u || count == 0u) {
        return sample;
    }
    if (blend) {
        sample.blend_denominator = period;
    }
    let elapsed = now - origin;
    var scaled = 0u;
    var may_blend = true;
    if (mode == ANIM_MODE_LOOP) {
        scaled = (((elapsed % period) + offset) % period) * count;
    } else {
        if (mode != ANIM_MODE_ONCE_HOLD && elapsed >= period) {
            return sample;
        }
        scaled = min(elapsed, period - 1u) * count;
        may_blend = elapsed < period;
    }
    let step = scaled / period;
    sample.layer = base + step;
    sample.next_layer = sample.layer;
    if (!blend || !may_blend) {
        return sample;
    }
    // D-8: blend toward the next layer, never past the last; only a looping clip wraps.
    let next = step + 1u;
    if (next < count) {
        sample.next_layer = base + next;
        sample.blend_numerator = scaled % period;
    } else if (mode == ANIM_MODE_LOOP && (mode_bits & ANIM_NO_WRAP_BIT) == 0u) {
        sample.next_layer = base;
        sample.blend_numerator = scaled % period;
    }
    return sample;
}

// The two 16-bit halves of a packed content lane, as floats.
fn unpack_pair(lane: u32) -> vec2<f32> {
    return vec2<f32>(f32(lane & 0xffffu), f32(lane >> 16u));
}

// One media sample of layer `layer` at the frame's `uv`: straight colour and alpha as the atlas
// stores them. A trimmed atlas (content_frame != 0) holds only the content rectangle: the UV is
// mapped into it, and a point outside it is transparent, as the untrimmed frame is there (the
// trim keeps a transparent margin, so the texels the filter reads at its edges agree too). The
// atlas sampler clamps to the edge, so the inside test uses the UV clamped to the frame: past a
// side the rectangle touches, the sample is its edge texel, as the frame's would be. The sample
// is taken unconditionally, so the texture read stays in the caller's control flow.
fn sample_media(uv: vec2<f32>, layer: u32) -> vec4<f32> {
    if (bubble.content_frame == 0u) {
        return textureSample(video_texture, dt_lut_sampler, uv, layer);
    }
    let frame = unpack_pair(bubble.content_frame);
    let origin = unpack_pair(bubble.content_origin);
    let size = unpack_pair(bubble.content_size);
    let sampled = textureSample(video_texture, dt_lut_sampler, (uv * frame - origin) / size, layer);
    // In frame pixels, where the rectangle's edges are exact integers.
    let point = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * frame;
    let inside = all(point >= origin) && all(point <= origin + size);
    return select(vec4<f32>(0.0), sampled, inside);
}

// A media sample premultiplied by its alpha when the atlas carries alpha, else as sampled: an
// opaque atlas's alpha is 1 everywhere and is not read.
fn media_term(sample: vec4<f32>, media_alpha: bool) -> vec4<f32> {
    if (media_alpha) {
        return vec4<f32>(sample.rgb * sample.a, sample.a);
    }
    return sample;
}

// Critical damage's brown-out (plan 2026-11-09-effect-visualization Amendment 33, B-120): below
// the critical health the dome's own media flickers darker, as a failing light does, with every
// colour channel sampled at the same point (no hue split; the old chromatic aberration read as a
// rendering fault). Each beat draws a new hashed light level; the light drops to a lower level
// quickly and recovers to a higher one slowly, so it reads as a sagging supply, not a wobble.
// Beats a second: about 140 ms a beat, several frames at 60 frames a second (it never strobes
// frame to frame) and below the band of about 10 Hz where a flicker irritates.
const BROWNOUT_BEATS_PER_SECOND: f32 = 7.0;
// Darkest and brightest share of the media's light: the darkest beats leave about a third, dark
// enough to read at the battle's zoom, while the unit's art stays recognisable; never full, so a
// critical bubble always reads dimmed (B-120 review round 1).
const BROWNOUT_FLOOR: f32 = 0.35;
const BROWNOUT_CEILING: f32 = 0.9;
// Share of a beat a drop takes; a recovery takes the whole beat.
const BROWNOUT_DROP_SHARE: f32 = 0.2;

// A uniform value in [0, 1] from an integer (PCG hash): exact on every driver at any beat count,
// where a `fract(sin(x))` hash loses its spread at large arguments.
fn hash_unit(value: u32) -> f32 {
    let state = value * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return f32((word >> 22u) ^ word) / 4294967295.0;
}

// The brown-out's share of light at `time` seconds for a bubble seeded by `seed` (its entity id,
// so neighbouring damaged units do not flicker in step).
fn brownout(time: f32, seed: u32) -> f32 {
    let beat = time * BROWNOUT_BEATS_PER_SECOND;
    // Knuth's multiplicative hash spreads neighbouring seeds far apart in the sequence.
    let index = u32(beat) + ((seed * 2654435761u) >> 12u);
    let previous = hash_unit(index);
    let next = hash_unit(index + 1u);
    let span = select(1.0, BROWNOUT_DROP_SHARE, next < previous);
    let level = mix(previous, next, smoothstep(0.0, span, fract(beat)));
    return mix(BROWNOUT_FLOOR, BROWNOUT_CEILING, level);
}

// Procedural 2D hash for Voronoi glass cracks
fn hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec2<f32>(dot(p, vec2<f32>(127.1, 311.7)), dot(p, vec2<f32>(269.5, 183.3)));
    return fract(sin(q) * 43758.5453);
}

// Computes Voronoi fracture distance
fn voronoi_cracks(uv: vec2<f32>) -> f32 {
    let g = floor(uv * 8.0);
    let f = fract(uv * 8.0);
    var min_dist = 1.0;

    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let neighbor = vec2<f32>(f32(x), f32(y));
            let point = hash2(g + neighbor);
            let diff = neighbor + point - f;
            min_dist = min(min_dist, length(diff));
        }
    }
    return 1.0 - smoothstep(0.01, 0.04, min_dist);
}

// Share of a shell's height below this fragment: 0 at the base, 1 at the top. A dome stands on its
// centre, so only its upper half counts. UVs cannot give this: Bevy's UV sphere has its poles on Z.
fn construction_height(world_y: f32, center_y: f32, radius: f32, shape_kind: u32) -> f32 {
    let height = (world_y - center_y) / max(radius, 0.001);
    if (shape_kind == 1u) {
        return clamp(height, 0.0, 1.0);
    }
    return clamp(0.5 * (height + 1.0), 0.0, 1.0);
}

// One media sample as sample_media takes it, `bias` mip levels coarser.
fn sample_still(uv: vec2<f32>, bias: f32) -> vec4<f32> {
    var at = uv;
    var inside = true;
    if (bubble.content_frame != 0u) {
        let frame = unpack_pair(bubble.content_frame);
        let origin = unpack_pair(bubble.content_origin);
        let size = unpack_pair(bubble.content_size);
        at = (uv * frame - origin) / size;
        inside = all(at >= vec2<f32>(0.0)) && all(at <= vec2<f32>(1.0));
    }
    inside = inside && all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    let sampled = textureSampleBias(video_texture, dt_lut_sampler, at, bubble.frame_base, bias);
    let media_alpha = (bubble.feature_flags & FLAG_MEDIA_ALPHA) != 0u;
    return select(vec4<f32>(0.0), vec4<f32>(sampled.rgb, select(1.0, sampled.a, media_alpha)), inside);
}

// The flame of a shot or the blade of a blow, and the shell that takes a hit, in front of a unit that wears a
// 3D model.
fn model_shot(shot: StillPoint, drawn: vec2<f32>, look: StillLook) -> vec4<f32> {
    var point = shot;
    point.disk = drawn;
    point.r = length(drawn);
    point.progress = -1.0;
    point.channel = -1.0;
    var all = StillColor(vec3<f32>(0.0), 0.0);
#ifndef BEHIND_TERRAIN
    if (point.shot > 0.0) {
        all = still_join(still_front(point, look), still_behind(point, drawn, look));
    }
    if (point.shielded && point.hit > 0.0) {
        all = still_join(all, still_struck_shell(drawn, point.hit, point.pixel));
    }
#endif
    let seen = all.alpha > 0.0;
    if (!seen) {
        discard;
    }
    var output = vec4<f32>(all.color / all.alpha, min(all.alpha, 1.0));
#ifdef TONEMAP_IN_SHADER
    output = tone_mapping(output, view.color_grading);
#endif
    return output;
}

// A bubble in a look with a still picture: the still, its lanes' signals, the still looks' shading
// (bubble_still.wgsl), then what the effects and the fog do to every bubble.
fn still_fragment(
    in: VertexOutput,
    look: StillLook,
    drawn: vec2<f32>,
    center: vec3<f32>,
    center_depth: f32,
) -> vec4<f32> {
    let right = normalize(view.world_from_view[0].xyz);
    let up = normalize(view.world_from_view[1].xyz);
    let back = normalize(view.world_from_view[2].xyz);
    let sphere = bubble.shape_kind == 0u;
    let signs = bubble.is_attacking;
    let full_pixel = 2.0 * center_depth
        / (view.clip_from_view[1][1] * view.viewport.w * max(bubble.radius, 0.001));

    // A flyer's ball is smaller than its outline, which a clear shell keeps: `disk` and
    // `radii_per_pixel` are in radii of the ball.
    let ball_radius = select(1.0, look.flyer.x, sphere && (signs & STILL_FLYING) != 0u);
    let radii_per_pixel = full_pixel / ball_radius;

    var point: StillPoint;
    let light = bubble.optics_light.xyz;
    point.light = vec3<f32>(dot(light, right), dot(light, up), dot(light, back));
    point.owner = bubble.team_color.rgb;
    point.selected = bubble.selected == 1u;
    point.melee = (signs & STILL_MELEE) != 0u;
    let aim_world = vec3<f32>(cos(bubble.aim_angle_rad), 0.0, sin(bubble.aim_angle_rad));
    point.aim = normalize(vec2<f32>(dot(aim_world, right), -dot(aim_world, up)) + vec2<f32>(1e-5, 0.0));
    let now = flipbook_clock.now;
    if (bubble.anim_period != 0u) {
        let phase = bubble.anim_origin % bubble.anim_period;
        let since = (now % bubble.anim_period + bubble.anim_period - phase) % bubble.anim_period;
        point.shot = still_decay(since, look.times.x);
        point.shot_life = min(f32(since) / look.times.x, 1.0);
    }
    if ((bubble.anim_mode & STILL_HIT_BIT) != 0u) {
        point.hit = still_decay(now - bubble.frame_count, look.times.y);
        point.shielded = (bubble.anim_mode & STILL_SHIELD_BIT) != 0u;
    }
    if ((bubble.feature_flags & FLAG_MODEL) != 0u) {
        point.pixel = radii_per_pixel;
        return model_shot(point, drawn, look);
    }
    point.danger = look.signs.y * (1.0 - smoothstep(look.signs.z * 0.6, look.signs.z, bubble.hp_ratio));
    point.seed = f32(bubble.seed % 64u);
    point.pixel = radii_per_pixel;
    point.pulse = 0.5 + 0.5 * sin(still_phase(1.43, point.seed) * 6.2831853);
    point.hidden = (signs & STILL_HIDDEN) != 0u;

    // Motion: 0 standing to 1 on its way, eased over a few ticks, and where it goes on the screen.
    let heading_angle = own_heading(in.instance_index);
    let heading = vec3<f32>(cos(heading_angle), 0.0, sin(heading_angle));
    point.ahead = normalize(vec2<f32>(dot(heading, right), -dot(heading, up)) + vec2<f32>(1e-5, 0.0));
    let eased = clamp(still_since(bubble.shield_hit_flash) / 6144.0, 0.0, 1.0);
    let settled = select(1.0 - eased, eased, (signs & STILL_MOVING) != 0u);
    point.moving = select(0.0, settled, bubble.shield_hit_flash > 0.0);

    // The whole ball moves on the screen: a gun throws it back, a blow throws it at its target,
    // and a walker bounces along. A dome stands.
    var shift = vec2<f32>(0.0);
    var tilt = 0.0;
    if (!sphere) {
        // A building stands; only its gun's shot shakes it.
        shift = -0.4 * look.fire.z * point.shot * f32(!point.melee) * point.aim;
    }
    if (sphere) {
        let lunge = sin(3.14159 * point.shot_life) * f32(bubble.anim_period != 0u);
        shift += point.aim * select(-look.fire.z * point.shot, look.fire.w * lunge, point.melee);
        let stride = still_phase(look.motion.z, point.seed) * 6.2831853;
        let walks = point.moving * f32((signs & STILL_FLYING) == 0u);
        shift.y -= walks * look.motion.y * abs(sin(stride));
        tilt = walks * look.motion.x * sin(stride);
        if ((signs & STILL_WORKING) != 0u) {
            let swing = still_phase(look.work.y, point.seed);
            shift += point.ahead * look.work.x * smoothstep(0.55, 0.8, swing) * (1.0 - smoothstep(0.85, 1.0, swing));
        }
        shift.x += point.hit * look.struck.z * sin(point.hit * 14.0);
    }
    let disk = drawn / ball_radius - shift;
    let r2 = dot(disk, disk);
    var r = sqrt(r2);
    point.disk = disk;
    point.ball = vec3<f32>(disk.x, -disk.y, sqrt(max(1.0 - r2, 0.0)));
    if (!sphere) {
        // A building is a flat tile, hardly domed.
        r = still_tile(disk, look);
        point.ball = normalize(vec3<f32>(0.3 * disk.x, -0.3 * disk.y, 1.0));
        point.building = true;
        point.raising = bubble.anim_state == 0u;
        point.morphs = (signs & STILL_MORPHS) != 0u;
        point.unpowered = (signs & STILL_UNPOWERED) != 0u;
        point.aura = shell.rim;
        point.gauge = select(-1.0, 0.0, (signs & STILL_GAUGE) != 0u);
        if (point.raising || (signs & STILL_WORKS) != 0u) {
            point.gauge = clamp(own_progress(in.instance_index), 0.0, 1.0);
        }
    }
    point.r = r;
    // The fragment's own point on the ball: a grown sphere's surface is not the bubble's.
    var surface = in.world_position.xyz;
    if (sphere) {
        surface = center + bubble.radius * ball_radius * (right * disk.x - up * disk.y + back * point.ball.z);
    } else {
        surface = center + bubble.radius * (right * disk.x - up * disk.y);
    }

    // The still: its view circle, ten bits each for the centre and the radius.
    let packed = bubble.anim_offset;
    let circle = vec3<f32>(vec3<u32>(packed & 1023u, (packed >> 10u) & 1023u, (packed >> 20u) & 1023u)) / 1023.0;
    let turned = vec2<f32>(disk.x * cos(tilt) + disk.y * sin(tilt), disk.y * cos(tilt) - disk.x * sin(tilt));
    var from_middle = (turned + point.aim * point.shot * look.times.z) * circle.z / select(look.state.x, look.picture.w, sphere);
    if (dot(heading, right) < 0.0) {
        from_middle.x = -from_middle.x;
    }
    let uv = circle.xy + from_middle;
    point.picture = sample_still(uv, -0.5);
    point.soft = sample_still(uv, 2.0);
    if (shell.tint.a > 0.0) {
        let shade = dot(point.picture.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let tinted = shell.tint.rgb * (0.35 + 0.65 * min(shade * 2.0, 1.0));
        point.picture = vec4<f32>(mix(point.picture.rgb, tinted, shell.tint.a), point.picture.a);
    }

    // The owner's line, held between a least and a greatest width in pixels, and the selection's
    // inside it. A dome's line also follows its foot.
    let width = clamp(look.edge.x, look.edge.y * radii_per_pixel, look.edge.z * radii_per_pixel);
    let inner = max(0.7 * width, 1.25 * radii_per_pixel);
    let from_edge = 1.0 - r;
    point.line = 1.0 - smoothstep(width, width + radii_per_pixel, from_edge);
    point.inner_line = (1.0 - point.line) * (1.0 - smoothstep(width + inner, width + inner + radii_per_pixel, from_edge));
    if (point.hidden) {
        // A hidden unit's line is broken into dashes that wander slowly.
        let turn = fract(atan2(disk.y, disk.x) / 6.2831853 + still_phase(24.0, 0.0)) * look.hidden.x;
        point.line *= smoothstep(0.0, 0.12, 0.5 * look.hidden.y - abs(fract(turn) - 0.5));
    }

    let shaded = still_shade(point, look);
    var alpha = shaded.alpha;
    var color = shaded.color / max(alpha, 1e-4);

    // The effect shell: a veiled bubble keeps its line and a hint of its body.
    if (shell.shape.y > 0.0 || shell.rim.a > 0.0) {
        // The light leaves the owner's line its colour, and the gaps in a hidden unit's line open.
        let outline = smoothstep(0.78, 0.97, r) * (1.0 - smoothstep(0.985, 1.0, r))
            * (1.0 - 0.85 * point.line) * select(1.0, 0.3, point.hidden);
        alpha = mix(alpha, max(0.5 * alpha, 0.95 * point.line), shell.shape.y);
        color += shell.rim.rgb * shell.rim.a * outline;
        alpha = max(alpha, shell.rim.a * outline * 0.6);
    }
    if (shell.shape.z > 0.0) {
        let above = surface.y - shell.shape.w;
        let ragged = above + (voronoi_cracks(in.uv * 2.0) - 0.5) * 0.3 * shell.shape.z;
        let stain = (1.0 - smoothstep(0.0, shell.shape.z, ragged)) * (1.0 - point.line);
        color = mix(color, shell.tint.rgb * (1.0 - 0.45 * voronoi_cracks(in.uv * 5.0)), stain);
        alpha = mix(alpha, 0.8, stain);
    }
    if (bubble.cloaked == 1u && shell.driven.x < 0.5) {
        alpha *= 0.3;
    }
    // One pixel of the outline is blended away, so the ball's edge is clean without multisampling.
    alpha *= 1.0 - smoothstep(1.0 - radii_per_pixel, 1.0, r) * 0.85;

    // What the unit does beyond its outline, behind the ball and in front of it.
    {
        alpha *= step(r, 1.0);
        point.anchored = sphere && (signs & STILL_ANCHORED) != 0u;
        point.load = select(select(0u, 2u, (signs & STILL_GAS) != 0u), 1u, (signs & STILL_CRYSTAL) != 0u);
        point.progress = -1.0;
        if (bubble.hull_hit_angle_rad > 0.0) {
            // It ends at the tick hull_hit_flash, after hull_hit_angle_rad ticks.
            let left = (f32(bitcast<i32>(u32(bubble.hull_hit_flash) * 1024u - now))) / 1024.0;
            point.progress = clamp(1.0 - left / bubble.hull_hit_angle_rad, 0.0, 1.0);
            point.done = clamp(-left / select(16.0, 8.0, sphere), 0.0, 1.0);
        }
        if (!sphere) {
            // A building's recharge of a warp fills its gauge like any work.
            if (point.progress >= 0.0 && point.done <= 0.0 && point.gauge <= 0.0) {
                point.gauge = point.progress;
            }
            point.progress = -1.0;
        }
        point.channel = select(-1.0, still_phase(look.work.z, 0.0), (signs & STILL_CHANNEL) != 0u);
        var all = still_join(still_front(point, look), still_join(StillColor(color * alpha, alpha), still_behind(point, drawn / ball_radius, look)));
        if (ball_radius < 1.0) {
            all = still_join(all, still_shell(point, drawn, full_pixel, look));
        }
        alpha = all.alpha;
        color = all.color / max(alpha, 1e-4);
        if (alpha <= 0.0) {
            discard;
        }
    }

    var output = vec4<f32>(max(color, vec3<f32>(0.0)), min(alpha, 1.0));
#ifdef TONEMAP_IN_SHADER
    output = tone_mapping(output, view.color_grading);
#endif
    let fog_darkening = clamp(shell.driven.w, 0.0, 1.0);
    if (fog_darkening > 0.0) {
        let fog = fog_look;
        output = vec4<f32>(
            fog_of_war_shade(output.rgb, 1.0 - fog_darkening, in.world_position.xz, globals.time, fog),
            output.a,
        );
    }
#ifdef BEHIND_TERRAIN
    let resting = center.y + shell.shape.x;
    if (sphere && in.world_position.y < resting - bubble.radius) {
        discard;
    }
    output.a *= mix(BEHIND_TERRAIN_BODY, BEHIND_TERRAIN_MARK, point.line);
#endif
    return output;
}

// The fragment of a bubble's own surface that lies behind `drawn`, a fragment of its grown mesh: what the mesh
// would hand on had it not grown. Beside the ball, the point of the outline next to it.
fn own_surface(drawn: VertexOutput, center: vec3<f32>) -> VertexOutput {
    var out = drawn;
    let ray = normalize(drawn.world_position.xyz - view.world_position);
    let from_eye = center - view.world_position;
    let along = dot(from_eye, ray);
    let aside = dot(from_eye, from_eye) - along * along;
    let inward = sqrt(max(bubble.radius * bubble.radius - aside, 0.0));
    let normal = normalize(view.world_position + ray * (along - inward) - center);
    out.world_position = vec4<f32>(center + normal * bubble.radius, drawn.world_position.w);
    out.world_normal = normal;
    // As bevy's Sphere::uv lays them.
    out.uv = vec2<f32>(fract(atan2(normal.y, normal.x) / 6.2831853), acos(clamp(normal.z, -1.0, 1.0)) / 3.14159265);
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {

    // 1. Camera View-Plane Basis (Constant across viewport from view.world_from_view matrix)
    let screen_right = normalize(view.world_from_view[0].xyz);
    let screen_up = normalize(view.world_from_view[1].xyz);
    let screen_forward = -normalize(view.world_from_view[2].xyz);

    // Exact sphere center in world space
    let reach = still_reach();
    let sphere_center = in.world_position.xyz - normalize(in.world_normal) * bubble.radius * reach;
    // The video look draws beyond its outline only while its unit channels.
    let channels = still_look() == 0u && reach > 1.0;
    var at = in;
    if (channels) {
        at = own_surface(in, sphere_center);
    }
    let view_dir = normalize(view.world_position - at.world_position.xyz);
    let normal = normalize(at.world_normal);
    let p_rel = in.world_position.xyz - view.world_position;
    let c_rel = sphere_center - view.world_position;

    // Optical depth along camera optical axis
    let z_p = max(dot(p_rel, screen_forward), 0.001);
    let z_c = max(dot(c_rel, screen_forward), 0.001);

    // Project fragment onto camera plane at depth z_c (plane through sphere center perpendicular to screen_forward)
    let p_screen_at_zc = p_rel * (z_c / z_p) - c_rel;
    let screen_disk = vec2<f32>(
        dot(p_screen_at_zc, screen_right),
        -dot(p_screen_at_zc, screen_up)
    ) / max(bubble.radius, 0.001);

    var disk: vec2<f32>;
    var r2: f32;
    var r: f32;

    if (bubble.shape_kind == 0u || still_look() != 0u) {
        // Mobile units, and buildings in a still look: Discard perspective-stretched elliptical ears outside true 1:1 screen-space circle!
        let screen_r2 = dot(screen_disk, screen_disk);
        if (screen_r2 > reach * reach) {
            discard;
        }
        disk = screen_disk;
        r2 = screen_r2;
        r = sqrt(r2);
    } else {
        // Building Domes: Grounded 3D hemisphere projection
        disk = vec2<f32>(dot(normal, screen_right), -dot(normal, screen_up));
        let n_dot_v = max(dot(normal, view_dir), 0.0);
        r2 = clamp(1.0 - n_dot_v * n_dot_v, 0.0, 1.0);
        r = sqrt(r2);
    }

    let look_index = (bubble.feature_flags >> FLAG_LOOK_SHIFT) & FLAG_LOOK_MASK;
    if (look_index != 0u) {
        return still_fragment(in, still_looks[look_index - 1u], disk, sphere_center, z_c);
    }

    let disk_dir = select(vec2<f32>(1.0, 0.0), disk / max(length(disk), 0.0001), length(disk) > 0.0001);

    // Optical glass lens refraction and magnification
    let z_lens = sqrt(max(1.0 - r2, 0.0));
    // With FLAG_INNER_WARP the media magnifies toward the centre like a spherical lens; without it
    // the media maps flat across the disc.
    var lens_scale = 0.48;
    if ((bubble.feature_flags & FLAG_INNER_WARP) != 0u) {
        lens_scale = mix(0.48, 0.35, z_lens);
    }
    var lens_uv = vec2<f32>(0.5, 0.5) + disk * lens_scale;

    // Facing-aware horizontal mirroring (aligned with screen_right)
    let heading_angle = own_heading(in.instance_index);
    let heading_dir = vec3<f32>(cos(heading_angle), 0.0, sin(heading_angle));
    if (dot(heading_dir, screen_right) < 0.0) {
        lens_uv.x = 1.0 - lens_uv.x;
    }

    // Lens aperture vignette & edge depth darkening (kicks in only near glass rim r > 0.85)
    let lens_mask = 1.0 - smoothstep(0.88, 0.99, r);
    let glass_depth_tint = 1.0 - smoothstep(0.80, 0.99, r) * 0.40;

    // Damage look: scanlines on a worn bubble, and below the critical health the brown-out of
    // the media's own colours (B-120), multiplied into the media's light.
    var scanline_mult = 1.0;
    if ((bubble.feature_flags & FLAG_CRT_GLITCH) != 0u) {
        if (bubble.hp_ratio < 0.50) {
            scanline_mult = 0.85 + 0.15 * sin(lens_uv.y * 240.0);
        }
        if (bubble.hp_ratio < 0.35) {
            scanline_mult *= brownout(globals.time, bubble.seed);
        }
    }

    // Texture Array Sampling: the flipbook layer comes from the shared clock and this bubble's
    // lanes, which change only with its action, never with time (plan D-2).
    let flipbook = flipbook_select(
        flipbook_clock.now,
        bubble.anim_origin,
        bubble.frame_base,
        bubble.anim_period,
        bubble.frame_count,
        bubble.anim_mode,
        bubble.anim_offset,
    );
    let media_alpha = (bubble.feature_flags & FLAG_MEDIA_ALPHA) != 0u;
    var media = media_term(sample_media(lens_uv, flipbook.layer), media_alpha);
    // Frame blending (plan D-6, every slice by D-8 of the media-memory plan): lanes that ask for
    // it, on a material with the feature on, mix in the next layer by the sub-frame time. The
    // condition reads only the bubble uniform, so the three extra samples stay in uniform control
    // flow and cost nothing for other bubbles. Blending lanes always carry the period as the
    // weight's denominator, so the weight is never 0/0.
    let blend_frames = (bubble.feature_flags & FLAG_FRAME_BLEND) != 0u
        && (bubble.anim_mode & ANIM_MODE_MASK) != ANIM_MODE_FIXED
        && (bubble.anim_mode & ANIM_BLEND_BIT) != 0u
        && bubble.anim_period != 0u
        && bubble.frame_count != 0u;
    if (blend_frames) {
        let weight = f32(flipbook.blend_numerator) / f32(flipbook.blend_denominator);
        media = mix(media, media_term(sample_media(lens_uv, flipbook.next_layer), media_alpha), weight);
    }
    // The media's coverage of this disc point, and its straight colour: the premultiplied blend
    // divided once by the blended alpha. The lens, CRT, tint and crack terms below multiply or
    // mix the straight colour, which for these per-pixel factors is the premultiplied colour's
    // result divided by the coverage. An opaque atlas keeps coverage 1 and its sampled colour.
    var coverage = 1.0;
    var media_rgb = media.rgb;
    if (media_alpha) {
        coverage = media.a;
        media_rgb = select(vec3<f32>(0.0), media.rgb / max(media.a, 1e-6), media.a > 0.0);
    }
    var video_color = media_rgb * exp2(bubble.optics_media.x) * scanline_mult * lens_mask * glass_depth_tint;

    // Progressive Construction Scanline Fill
    if (bubble.anim_state == 0u) { // Constructing
        let fill_height = construction_height(in.world_position.y, sphere_center.y, bubble.radius, bubble.shape_kind);
        let progress = own_progress(in.instance_index);
        if (fill_height > progress) {
            let grid_line = step(0.92, fract(fill_height * 20.0)) + step(0.92, fract(in.uv.x * 20.0));
            video_color = vec3<f32>(0.1, 0.6, 1.0) * min(grid_line, 1.0);
            // The unbuilt part of a matted structure shows only its grid lines.
            coverage = select(coverage, min(grid_line, 1.0), media_alpha);
        } else if (abs(fill_height - progress) < 0.02) {
            video_color += vec3<f32>(1.0, 0.9, 0.4) * 0.8;
            coverage = select(coverage, 1.0, media_alpha);
        }
    }

    // Linear-light reflection/transmission budget. Hardware sRGB texture sampling
    // already decoded the video; no second gamma lift is applied to the media.
    let view_cosine = sqrt(max(1.0 - r2, 0.0));
    let fresnel = bubble.optics_media.y + (1.0 - bubble.optics_media.y)
        * pow(1.0 - view_cosine, bubble.optics_media.z);
    var F = 0.0;
    var rim_color = vec3<f32>(0.0);
    if ((bubble.feature_flags & FLAG_FRESNEL) != 0u) {
        // Spectral reflection is confined to the grazing contour. Interior media
        // retains its authored color instead of being washed by a whole-shell dye.
        F = fresnel * smoothstep(0.93, 0.985, r);
        // Optical thickness varies around the shell, so neighboring grazing angles
        // reflect different wavelengths instead of producing a uniform colored border.
        let film_phase = (1.0 - view_cosine) * 5.4
            + dot(normal, bubble.optics_light.xyz) * 2.8
            + dot(normal, screen_up) * 1.4;
        let iridescence = 0.5 + 0.5 * cos(vec3<f32>(0.0, 2.0944, 4.1888) + film_phase);
        let film_color = mix(vec3<f32>(0.78, 0.86, 0.94), mix(bubble.team_color.rgb, iridescence, 0.55), 0.38);
        rim_color = mix(film_color, vec3<f32>(0.85, 0.93, 1.0),
            pow(max(dot(normal, bubble.optics_light.xyz), 0.0), 6.0) * 0.35)
            * bubble.optics_media.w;
    }

    // Compact glossy reflection responds to the actual scene light. The lobe is
    // distinct from the thin Fresnel edge instead of a second broad luminous annulus.
    var specular = 0.0;
    if ((bubble.feature_flags & FLAG_GLARE) != 0u) {
        let halfway = normalize(view_dir + bubble.optics_light.xyz);
        let exponent = max(2.0 / (bubble.optics_glare.x * bubble.optics_glare.x) - 2.0, 1.0);
        specular = pow(max(dot(normal, halfway), 0.0), exponent)
            * bubble.optics_glare.y * bubble.optics_light.w;
        // The effect shell's matte lane: a burrowed dome loses its highlight, which would
        // otherwise make the sunk cap read as a whole ball (WP8 review 1, B-1).
        specular *= 1.0 - clamp(shell.driven.y, 0.0, 1.0);
    }

    // 4. Directional Indicator: Sleek Rim Arc Confined Strictly to Outer Fresnel Annulus [0.86, 0.98]
    // NEVER draw lines across the interior (r < 0.85) of the sphere!
    var direction_stripe = vec3<f32>(0.0);
    if (bubble.shape_kind == 0u && (bubble.feature_flags & FLAG_FACING_STRIPE) != 0u) {
        let heading_2d = normalize(vec2<f32>(dot(heading_dir, screen_right), -dot(heading_dir, screen_up)));
        let align = dot(disk_dir, heading_2d);

        let rim_annulus = smoothstep(0.92, 0.96, r) * (1.0 - smoothstep(0.98, 0.998, r));
        let angular_arc = smoothstep(0.65, 0.96, align);
        let pulse = sin(globals.time * 5.0 - (1.0 - align) * 4.0) * 0.25 + 0.75;
        let nose_accent = angular_arc * rim_annulus * (0.7 + 0.3 * pulse);

        direction_stripe = mix(bubble.team_color.rgb, vec3<f32>(1.0, 1.0, 1.0), 0.40) * nose_accent * bubble.optics_signals.z;
    }

    // 5. Target-Lock Weapon Aperture on Glass Surface
    var aim_glow = vec3<f32>(0.0);
    if ((bubble.is_attacking & 1u) != 0u && (bubble.feature_flags & FLAG_ATTACK_APERTURE) != 0u) {
        let aim_dir = vec3<f32>(cos(bubble.aim_angle_rad), 0.0, sin(bubble.aim_angle_rad));
        let aim_dot = dot(normal, aim_dir);
        let ring_aperture = (1.0 - smoothstep(0.008, 0.035, abs(aim_dot - 0.72)));
        let core_aperture = smoothstep(0.94, 0.99, aim_dot);
        aim_glow = vec3<f32>(1.0, 0.35, 0.15) * (ring_aperture + core_aperture * 0.45) * bubble.optics_signals.w;
    }

    // 6. Progressive Damage Cracks & Electrical Arcing
    var crack_glow = vec3<f32>(0.0);
    if ((bubble.feature_flags & FLAG_CRACKS) != 0u && bubble.hp_ratio < 0.75) {
        let crack_mask = voronoi_cracks(at.uv * 3.0);
        if (bubble.hp_ratio < 0.35) {
            let flicker = sin(globals.time * 60.0) * 0.5 + 0.5;
            crack_glow = vec3<f32>(1.0, 0.25, 0.05) * crack_mask * (0.35 + flicker * 0.45);
        } else {
            video_color *= (1.0 - crack_mask * 0.7);
        }
    }

    // Damage signals consume a localized highlight budget, retaining media detail.
    // Shield snapshots have no impact angle, so their response is a narrow moving ring.
    var shield_surge = vec3<f32>(0.0);
    if (bubble.shield_hit_flash > 0.0) {
        let wave = 0.45 + (1.0 - bubble.shield_hit_flash) * 0.50;
        let ring = 1.0 - smoothstep(0.018, 0.060, abs(r - wave));
        shield_surge = vec3<f32>(0.2, 0.85, 1.0) * ring
            * bubble.shield_hit_flash * bubble.optics_glare.z;
    }
    var hull_surge = vec3<f32>(0.0);
    if (bubble.hull_hit_flash > 0.0) {
        let impact = vec3<f32>(cos(bubble.hull_hit_angle_rad), 0.0, sin(bubble.hull_hit_angle_rad));
        let lobe = pow(smoothstep(cos(bubble.optics_glare.w), 1.0, dot(normal, impact)), 3.0);
        hull_surge = vec3<f32>(1.0, 0.32, 0.08) * lobe
            * bubble.hull_hit_flash * bubble.optics_glare.z;
    }

    // 7. Speed Boost: a warm pulsing arc on the rim behind the direction of travel. Where the
    // effects drive the shell (a live battle bubble), a stim is their status look instead (plan
    // 2026-11-09-effect-visualization WP9); the arc stays for the Visual Lab's checkbox.
    var boost_glow = vec3<f32>(0.0);
    if (bubble.shape_kind == 0u && (bubble.feature_flags & FLAG_SPEED_BOOSTED) != 0u
        && shell.driven.x < 0.5) {
        let heading_2d = normalize(vec2<f32>(dot(heading_dir, screen_right), -dot(heading_dir, screen_up)));
        let trailing = smoothstep(0.15, 0.90, -dot(disk_dir, heading_2d));
        let pulse = 0.75 + 0.25 * sin(globals.time * 14.0);
        boost_glow = vec3<f32>(1.0, 0.62, 0.14) * trailing * smoothstep(0.80, 0.96, r)
            * pulse * bubble.optics_signals.z;
    }

    // 8. Tactical Selection Outer Rim Aura
    var selection_glow = vec3<f32>(0.0);
    let is_selected = ((bubble.feature_flags & FLAG_SELECTED) != 0u) || (bubble.selected == 1u);
    if (is_selected) {
        let pulse = 0.85 + 0.15 * sin(6.0 * globals.time);
        selection_glow = vec3<f32>(0.25, 0.85, 1.0) * pulse * smoothstep(0.94, 0.985, r) * bubble.optics_signals.x;
    }

    // 9. Effect shell (plan 2026-11-09-effect-visualization WP8): the tint on the media keeps
    // the media's own shading. The soil stain (composited after the veil, so a veiled body keeps
    // its caked earth) is the tint's colour, cracked like dried mud, full at the ground and gone
    // at the stain's height along an edge the crack pattern breaks up.
    var soil_stain = 0.0;
    var soil_rgb = vec3<f32>(0.0);
    if (shell.tint.a > 0.0) {
        let shade = dot(video_color, vec3<f32>(0.2126, 0.7152, 0.0722));
        let tinted = shell.tint.rgb * (0.35 + 0.65 * min(shade * 2.0, 1.0));
        video_color = mix(video_color, tinted, shell.tint.a);
    }
    if (shell.shape.z > 0.0) {
        let cracks = voronoi_cracks(at.uv * 5.0);
        let above = at.world_position.y - shell.shape.w;
        let ragged = above + (voronoi_cracks(at.uv * 2.0) - 0.5) * 0.3 * shell.shape.z;
        soil_stain = 1.0 - smoothstep(0.0, shell.shape.z, ragged);
        soil_rgb = shell.tint.rgb * (1.0 - 0.45 * cracks);
    }

    // 10. Final Composite & Cloak Interference
    let signals = direction_stripe + aim_glow + crack_glow + shield_surge + hull_surge
        + boost_glow + selection_glow;
    let signal_peak = max(signals.r, max(signals.g, signals.b));
    let bounded_signals = signals / (1.0 + signal_peak);
    var final_rgb = video_color * (1.0 - F) + rim_color * F
        + vec3<f32>(specular) + bounded_signals;
    var final_alpha = mix(bubble.optics_signals.y, 1.0, F);
    // The media's share of `final_rgb`, which the veil below takes away.
    var video_part = video_color * (1.0 - F);
    if (media_alpha) {
        // Matted media (D-8): the bubble's premultiplied light is today's composite at full
        // coverage, with the media's term scaled by its coverage. Its opacity is the media's
        // coverage of the shell (`mix(shell alpha · coverage, 1, F)`) joined with the glass's
        // own light where the media is transparent, so glare and signals stay visible there.
        // The pipeline blends straight alpha (`AlphaMode::Blend`), so the colour returned is
        // the premultiplied light divided by that opacity.
        let glass_light = vec3<f32>(specular) + bounded_signals;
        let light_peak = min(max(glass_light.r, max(glass_light.g, glass_light.b)), 1.0);
        let full_alpha = final_alpha;
        let premultiplied = (video_part * coverage + rim_color * F + glass_light) * full_alpha;
        let media_opacity = mix(bubble.optics_signals.y * coverage, 1.0, F);
        let light_opacity = light_peak * bubble.optics_signals.y * (1.0 - coverage);
        final_alpha = 1.0 - (1.0 - media_opacity) * (1.0 - light_opacity);
        let inverse = select(0.0, 1.0 / max(final_alpha, 1e-6), final_alpha > 0.0);
        final_rgb = premultiplied * inverse;
        video_part = video_part * coverage * full_alpha * inverse;
    }

    // The shell's veil and outline light: a veiled bubble keeps only its glass (Fresnel edge,
    // glare and signals) and a soft outline light, so its owner sees a clear, hollow shape.
    if (shell.shape.y > 0.0 || shell.rim.a > 0.0) {
        let outline = smoothstep(0.78, 0.97, r) * (1.0 - smoothstep(0.985, 1.0, r));
        final_rgb = mix(final_rgb, final_rgb - video_part, shell.shape.y);
        final_alpha = mix(final_alpha, 0.12 + F * 0.45, shell.shape.y);
        final_rgb += shell.rim.rgb * shell.rim.a * outline;
        final_alpha = max(final_alpha, shell.rim.a * outline * 0.6);
    }
    if (soil_stain > 0.0) {
        final_rgb = mix(final_rgb, soil_rgb, soil_stain);
        final_alpha = mix(final_alpha, 0.8, soil_stain);
    }

    // 11. Owner's mark: a line in the owner's colour on the bubble's outline, over the glass and
    // the soil; a dome's line also follows its foot, where the ground cuts the outline. The facing
    // arc stays on top as a lighter stretch of the line, and a veiled (concealed but seen) unit
    // keeps half of it. An undetected unit has no bubble, hence no mark.
    let radii_per_pixel = 2.0 * z_c
        / (view.clip_from_view[1][1] * view.viewport.w * max(bubble.radius, 0.001));
    let mark_width = clamp(OWNER_MARK_WIDTH, OWNER_MARK_MIN_PIXELS * radii_per_pixel,
        OWNER_MARK_MAX_PIXELS * radii_per_pixel);
    var mark = smoothstep(1.0 - mark_width - radii_per_pixel, 1.0 - mark_width, r);
    if (bubble.shape_kind == 1u) {
        let height = (at.world_position.y - sphere_center.y) / max(bubble.radius, 0.001);
        mark = max(mark, 1.0 - smoothstep(mark_width, mark_width + radii_per_pixel, height));
    }
    mark *= OWNER_MARK_ALPHA * (1.0 - 0.5 * shell.shape.y);
    final_rgb = mix(final_rgb, bubble.team_color.rgb + direction_stripe * 0.5, mark);
    final_alpha = mix(final_alpha, 1.0, mark);

    let is_cloaked = ((bubble.feature_flags & FLAG_CLOAKED) != 0u) || (bubble.cloaked == 1u);
    if (is_cloaked && shell.driven.x < 0.5) {
        final_alpha = 0.15 + F * 0.25;
        final_rgb += vec3<f32>(0.1, 0.3, 0.5) * sin(globals.time * 10.0 + at.world_position.y * 5.0) * 0.5;
    }

    if (channels) {
        // The still looks' arcs around the video.
        let look = still_looks[2];
        let alpha = min(final_alpha, 1.0) * step(r, 1.0);
        // A large flyer fills its video, where a still look draws it smaller: its arcs are held to a width in pixels.
        let thin = min(0.085, 3.5 * radii_per_pixel);
        let arcs = still_channel_ball(disk, r, still_phase(look.work.z, 0.0), thin, radii_per_pixel, look);
        let all = still_join(arcs, StillColor(max(final_rgb, vec3<f32>(0.0)) * alpha, alpha));
        if (all.alpha <= 0.0) {
            discard;
        }
        final_rgb = all.color / all.alpha;
        final_alpha = all.alpha;
    }

    var output = vec4<f32>(max(final_rgb, vec3<f32>(0.0)), final_alpha);
#ifdef TONEMAP_IN_SHADER
    // Non-HDR targets need the same grading/tonemapping contract as Bevy PBR.
    // HDR cameras tone-map later. The sRGB target performs the output encoding.
    output = tone_mapping(output, view.color_grading);
#endif
    // 12. Fog of war (plan 2026-12-02-fog-of-war-presentation D-5, B-278): a snapshot image
    // (an attack snapshot or a remembered structure) is shaded by the fog level of its cell with
    // the ground's own term, after the tone mapping as the terrain applies it, so the image sits
    // in the fog at the fog's brightness. A live bubble's darkening is 0 and skips this.
    let fog_darkening = clamp(shell.driven.w, 0.0, 1.0);
    if (fog_darkening > 0.0) {
        let look = fog_look;
        output = vec4<f32>(
            fog_of_war_shade(output.rgb, 1.0 - fog_darkening, at.world_position.xz, globals.time, look),
            output.a,
        );
    }
#ifdef BEHIND_TERRAIN
    // 13. The part of the bubble that higher ground covers. What lies below the bubble's own foot
    // (a dome's lower half, the sunk part of a burrowed unit) is in the ground, not behind it.
    let resting = sphere_center.y + shell.shape.x;
    let foot = select(resting - bubble.radius, resting, bubble.shape_kind == 1u);
    if (at.world_position.y < foot) {
        discard;
    }
    output.a *= mix(BEHIND_TERRAIN_BODY, BEHIND_TERRAIN_MARK, mark);
#endif
    return output;
}
