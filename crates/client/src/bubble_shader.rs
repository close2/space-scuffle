//! Custom Bevy Material and GPU uniform binding for Unit Bubbles and Building Domes.
//!
//! # Architectural Responsibilities
//! This module binds CPU simulation snapshots into GPU-visible `BubbleUniformGpu` structures
//! and manages the `BubbleDomeMaterial` shader pipeline. It translates vertical strip flipbooks
//! into high-performance `Texture2DArray` assets and samples active frames with zero heap allocations.
//!
//! The flipbook layer is chosen on the GPU from the shared [`FlipbookClock`](crate::flipbook_clock)
//! and the bubble's [`FlipbookLanes`], which change only when the bubble's action changes, so time
//! alone never modifies a material.
//!
//! A live bubble's heading and build progress do not reach the shader through its material either: its
//! mesh instance carries them ([`InstanceLanes`]), so a turning unit modifies no material. Every mesh
//! entity that draws such a material needs the component of the lanes.
//!
//! # Invariants
//! - `BubbleUniformGpu` memory layout is strictly 192 bytes and 16-byte aligned matching `bubble_dome.wgsl`.
//! - Every `BubbleDomeMaterial` binds the shared clock buffer at binding 3: [`BubbleDomeMaterial::new`]
//!   is the only constructor, and [`BubbleDomeMaterialPlugin`] registers the material with its clock.
//! - Every `BubbleDomeMaterial` binds the shared fog-of-war look at binding 5
//!   ([`FOG_OF_WAR_LOOK_BUFFER`]); a bubble reads it only when its shell carries a fog darkening,
//!   which only the snapshot pool writes (plan `2026-12-02-fog-of-war-presentation` D-5).
//! - Every `BubbleDomeMaterial` binds the still looks' parameters at binding 6
//!   ([`STILL_LOOKS_BUFFER`]); two bits of the feature flags name a bubble's look
//!   ([`crate::bubble_look`]), and with both 0 the shader draws the videos.
//! - Mobile units and building domes share one full UV sphere mesh. A dome is placed with its centre
//!   on the ground, so its lower half lies below the terrain and only the upper half is seen.
//! - Missing or malformed media is retained as typed unavailable status; no texture is substituted.
//! - A bubble whose atlas holds only a part of each frame (a trimmed GPU file, plan
//!   `2026-12-16-flipbook-media-memory.md` D-3 and WP5) carries that part as its
//!   [`ContentWindow`] ([`BubbleUniformGpu::with_content_window`], from
//!   [`FlipbookRegistry::content_window`]); the shader maps the frame's UV into it and draws
//!   transparency outside it. A whole-frame atlas carries none, and its three lanes are 0.
//! - No bubble casts a shadow-map shadow: [`BubbleInstance`] requires [`NotShadowCaster`]. Its
//!   shadow is the glass shadow decal of [`crate::glass_shadow`] (plan
//!   `2026-12-09-grey-backdrop-ml-matting` Amendment 4).

use asset_baker::manifest::FlipbookAtlasMeta;
use bevy::pbr::{Lightmap, MaterialPipeline, MaterialPipelineKey, NotShadowCaster};
use bevy::prelude::*;
use bevy::render::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef};
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, RenderPipelineDescriptor, ShaderRef,
    SpecializedMeshPipelineError, VertexFormat,
};
use bevy::render::storage::ShaderStorageBuffer;
use sim_types::enums::{AnimState, ResourceKind, ShapeKind};
use sim_types::ids::UnitTypeId;
use sim_types::snapshot::BubbleRenderInstance;
use std::collections::BTreeMap;

use crate::bubble_look::{StillLookGpu, STILL_LOOKS_BUFFER};
use crate::flipbook_clock::{
    shown_stance, FlipbookClockPlugin, FlipbookLanes, ShownStance, FLIPBOOK_CLOCK_BUFFER,
};
use crate::terrain::FogOfWarParams;

/// ECS Component wrapping authoritative [`BubbleRenderInstance`] snapshot data.
///
/// Every bubble casts its shadow as a glass shadow decal ([`crate::glass_shadow`]), never through
/// the shadow maps, so the component requires [`NotShadowCaster`].
#[derive(Component, Clone, Debug, Deref, DerefMut)]
#[require(NotShadowCaster)]
pub struct BubbleInstance(pub BubbleRenderInstance);

/// Feature bitflag: Cloaking shimmer interference.
pub const FLAG_CLOAKED: u32 = 1 << 0;
/// Feature bitflag: Tactical selection outer rim glow.
pub const FLAG_SELECTED: u32 = 1 << 1;
/// Feature bitflag: Crisp dual-light studio specular glare.
pub const FLAG_GLARE: u32 = 1 << 2;
/// Feature bitflag: Thin-film soap-bubble iridescent Fresnel rim.
pub const FLAG_FRESNEL: u32 = 1 << 3;
/// Feature bitflag: View-aligned spherical inner video projection with barrel lens warp.
pub const FLAG_INNER_WARP: u32 = 1 << 4;
/// Feature bitflag: Voronoi spiderweb glass cracks & electrical arcing.
pub const FLAG_CRACKS: u32 = 1 << 5;
/// Feature bitflag: the damage look: scanlines on a worn bubble and, below the critical health,
/// a brown-out (flicker) of the media's own colours (plan Amendment 33, B-120).
pub const FLAG_CRT_GLITCH: u32 = 1 << 6;
/// Feature bitflag: Pulsing rim arc trailing a speed-boosted unit.
pub const FLAG_SPEED_BOOSTED: u32 = 1 << 7;
/// Feature bitflag: Direct-on-sphere holographic facing stripe & nose chevron.
pub const FLAG_FACING_STRIPE: u32 = 1 << 8;
/// Feature bitflag: Attack target-lock aperture ring on sphere.
pub const FLAG_ATTACK_APERTURE: u32 = 1 << 9;
/// Feature bitflag: Blend consecutive flipbook layers of a slice by the sub-frame time
/// (plan D-6; every slice by D-8 of `2026-12-16-flipbook-media-memory.md`). A bubble blends only
/// when its `anim_mode` also carries
/// [`ANIM_BLEND_BIT`](crate::flipbook_clock::ANIM_BLEND_BIT).
pub const FLAG_FRAME_BLEND: u32 = 1 << 10;
/// Feature bitflag: the bubble's atlas carries straight alpha (manifest `alpha: Straight`,
/// plan `2026-12-09-grey-backdrop-ml-matting.md` D-8). The shader premultiplies the media,
/// blends frames premultiplied and lets the media's coverage scale the disc's opacity. Set from
/// the atlas by [`BubbleUniformGpu::with_media_alpha`], never by a look toggle.
pub const FLAG_MEDIA_ALPHA: u32 = 1 << 11;
/// Lowest of the two bits that name a bubble's look
/// ([`BubbleLook::flag_bits`](crate::bubble_look::BubbleLook::flag_bits)); both 0 is the videos.
pub const FLAG_LOOK_SHIFT: u32 = 12;
/// The two bits of a bubble's look.
pub const FLAG_LOOK_MASK: u32 = 0b11 << FLAG_LOOK_SHIFT;

/// Feature bitflag: the bubble's unit wears a 3D model ([`crate::unit_models`]), so of the bubble
/// only the flame or blade of its shots and its struck shield are drawn.
pub const FLAG_MODEL: u32 = 1 << 14;

/// Feature bitflag: the bubble's heading and build progress come with its mesh instance
/// ([`InstanceLanes`]), and the uniform's own two fields are 0. Set by
/// [`BubbleUniformGpu::split_instance_lanes`] only.
pub const FLAG_INSTANCE_LANES: u32 = 1 << 15;

/// Default active optical features.
pub const DEFAULT_FEATURE_FLAGS: u32 = FLAG_GLARE
    | FLAG_FRESNEL
    | FLAG_INNER_WARP
    | FLAG_CRACKS
    | FLAG_CRT_GLITCH
    | FLAG_FACING_STRIPE
    | FLAG_ATTACK_APERTURE
    | FLAG_FRAME_BLEND;

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    /// GPU uniform buffer struct matching `struct BubbleUniform` in `bubble_dome.wgsl`.
    // PERFORMANCE RATIONALE:
    // Why: WebGPU uniform buffers require strict 16-byte alignment and explicit std140 padding.
    // What: Fields are strictly ordered: vec4 (16B), vec3+f32 (16B), 4x u32/f32 (16B) chunks, totaling exactly 192 bytes.
    // Modular optical feature toggles are packed into `feature_flags: u32` bitmask with four additional optical vec4 lanes after the original 96 bytes,
    // the flipbook lanes that do not fit the earlier rows fill the next 16-byte row, and the per-bubble seed with
    // the content window's three packed lanes (16-bit pairs) fills the last one.
    // Trade-off: Manual struct layout in exchange for zero runtime padding overhead and zero shader misalignment faults.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable, ShaderType)]
    pub struct BubbleUniformGpu {
        /// The owner's palette colour, linear RGB with alpha 1: the outline's mark, the film's tint
        /// and the facing arc.
        pub team_color: Vec4,
        /// Authoritative 3D center position [x, `ground_y`, `altitude_z`].
        pub world_pos: Vec3,
        /// Sphere collision radius in world units.
        pub radius: f32,
        /// 0 = `UnitSphere` (mobile), 1 = `BuildingDome` (grounded structure).
        pub shape_kind: u32,
        /// Facing orientation angle in radians.
        pub heading_angle_rad: f32,
        /// Independent weapon turret aim angle in radians.
        pub aim_angle_rad: f32,
        /// Active firing / windup state flag (1 = firing, 0 = idle); beside it in
        /// a video, [`still_sign::CHANNEL`](crate::bubble_look::still_sign::CHANNEL).
        pub is_attacking: u32,
        /// High-level animation action state index.
        pub anim_state: u32,
        /// Flipbook clock time at which the bubble's elapsed animation time is zero, in clock
        /// units of 1/1024 tick (`FlipbookLanes::origin`).
        pub anim_origin: u32,
        /// Health ratio [0.0, 1.0] the damage look reads (cracks appear < 0.75, critical
        /// brown-out < 0.35): `BubbleRenderInstance::damage_look_ratio`, so a foundation's
        /// missing build progress is not drawn as damage (B-210).
        pub hp_ratio: f32,
        /// Shield energy ratio [0.0, 1.0].
        pub shield_ratio: f32,
        /// Decaying shield ripple flash intensity [0.0, 1.0].
        pub shield_hit_flash: f32,
        /// Direction the last hull hit originated from in radians.
        pub hull_hit_angle_rad: f32,
        /// Decaying hull impact flare intensity [0.0, 1.0].
        pub hull_hit_flash: f32,
        /// Built share of the shell's height [0.0, 1.0]: 0 at the base, 1 at the top. Read only while
        /// `anim_state` is `AnimState::Constructing`, so a production queue never paints the shell.
        pub build_progress: f32,
        /// Selection highlight flag (1 = selected, 0 = unselected).
        pub selected: u32,
        /// Stealth cloaking flag (1 = cloaked shimmer, 0 = opaque).
        pub cloaked: u32,
        /// Modular feature bitflags bitmask (glare, fresnel, inner warp, cracks, scanlines).
        pub feature_flags: u32,
        /// First `Texture2DArray` layer of the playing slice, or the layer shown in fixed mode
        /// (`FlipbookLanes::base`).
        pub frame_base: u32,
        /// Media exposure stops, dielectric reflectance, Fresnel power, reflection strength.
        pub optics_media: Vec4,
        /// Glare roughness/strength, hit strength, hull hit angular width in radians.
        pub optics_glare: Vec4,
        /// Selection strength, shell alpha, facing strength, attack strength.
        pub optics_signals: Vec4,
        /// Direction toward the main light in world space; W is normalized illuminance.
        pub optics_light: Vec4,
        /// Clock units of one pass over the slice (`FlipbookLanes::period`).
        pub anim_period: u32,
        /// Layers in the slice (`FlipbookLanes::count`).
        pub frame_count: u32,
        /// Flipbook mode in bits 0 and 1, blend request in bit 2, no-wrap in bit 3
        /// (`FlipbookLanes::mode`).
        pub anim_mode: u32,
        /// Loop phase offset in clock units (`FlipbookLanes::offset`).
        pub anim_offset: u32,
        /// The bubble's entity id, a stable per-bubble seed: the critical brown-out's phase,
        /// so damaged units do not flicker in step (plan Amendment 33, B-120 review round 1).
        pub seed: u32,
        /// The content window's origin in frame pixels, `x | y << 16` (see
        /// [`ContentWindow`](super::ContentWindow)); 0 with the other two for a whole frame.
        pub content_origin: u32,
        /// The content window's size in frame pixels, `width | height << 16`.
        pub content_size: u32,
        /// The frame's size in pixels, `width | height << 16`; 0 when the atlas holds whole
        /// frames, which the shader samples unmapped.
        pub content_frame: u32,
    }

    /// GPU uniform matching `struct ShellUniform` in `bubble_dome.wgsl`: the modulation of a
    /// bubble by the effects held on its unit (plan `2026-11-09-effect-visualization` §5.1
    /// `Shell`, WP8).
    // PERFORMANCE RATIONALE:
    // Why: The shell lanes change only when a unit's stance or concealment look changes, while
    // `BubbleUniformGpu` is compared and rewritten for every bubble; and the smog goldens hash
    // that uniform's bytes, which must not change for bubbles no effect touches.
    // What: A separate 64-byte uniform at binding 4, four 16-byte rows, neutral (all zero)
    // unless an effect is held on the unit.
    // Trade-off: One more binding per bubble material, in exchange for an unchanged main
    // uniform and no rewrite of it when only a shell lane moves.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable, ShaderType)]
    pub struct ShellUniformGpu {
        /// Linear RGB tint of the media and the share it replaces (0 = none).
        pub tint: Vec4,
        /// Linear RGB of the light along the outline and its strength (0 = none).
        pub rim: Vec4,
        /// World units the bubble is sunk below where it rests; share of it made see-through;
        /// height in world units of the soil stain above `ground` (its fourth lane is the
        /// world height of the ground under the unit). All zero leaves the bubble as it is.
        pub shape: Vec4,
        /// x: 1 when effects drive this bubble's concealment look (the legacy cloak shimmer of
        /// `cloaked` is then off), else 0; y: share of the glass's specular highlight taken
        /// away; z: share of the bubble's shadow taken away (its glass shadow's sphere shrinks
        /// into the body and fades, [`crate::glass_shadow::GlassShadowPose::of`]); w: the fog darkening of a snapshot image, `1 - level`
        /// for the fog level in `[0, 1]` of its cell (plan `2026-12-02-fog-of-war-presentation`
        /// D-5): 0 draws the bubble as it is, and only the snapshot pool writes more.
        pub driven: Vec4,
    }
}
pub use gpu_layout::{BubbleUniformGpu, ShellUniformGpu};

impl Default for ShellUniformGpu {
    fn default() -> Self {
        Self {
            tint: Vec4::ZERO,
            rim: Vec4::ZERO,
            shape: Vec4::ZERO,
            driven: Vec4::ZERO,
        }
    }
}

impl Default for BubbleUniformGpu {
    fn default() -> Self {
        Self {
            team_color: Vec4::ZERO,
            world_pos: Vec3::ZERO,
            radius: 0.5,
            shape_kind: 0,
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: 0,
            anim_state: 1, // Idle
            anim_origin: 0,
            hp_ratio: 1.0,
            shield_ratio: 1.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_progress: 1.0,
            selected: 0,
            cloaked: 0,
            feature_flags: DEFAULT_FEATURE_FLAGS,
            frame_base: 0,
            optics_media: crate::bubble_optics::BubbleOptics::default().uniform_lanes()[0],
            optics_glare: crate::bubble_optics::BubbleOptics::default().uniform_lanes()[1],
            optics_signals: crate::bubble_optics::BubbleOptics::default().uniform_lanes()[2],
            optics_light: Vec4::new(0.0, 1.0, 0.0, 0.0),
            anim_period: 0,
            frame_count: 0,
            anim_mode: 0,
            anim_offset: 0,
            seed: 0,
            content_origin: 0,
            content_size: 0,
            content_frame: 0,
        }
    }
}

/// Updates a bubble material only when the change would be visible.
///
/// Returns `true` when the asset was modified.
// PERFORMANCE RATIONALE:
// Why: `Assets::get_mut` emits `AssetEvent::Modified`, and Bevy then rebuilds that material's uniform
// buffer and bind group. Unconditional writes did this for every unit on every frame.
// What: An immutable lookup compares first, so only a visible change reaches `get_mut`.
// Trade-off: Two lookups for a changed material, in exchange for none of that work when unchanged.
pub fn sync_bubble_material(
    materials: &mut Assets<BubbleDomeMaterial>,
    handle: &Handle<BubbleDomeMaterial>,
    uniform: &BubbleUniformGpu,
    texture: Option<Handle<Image>>,
) -> bool {
    let unchanged = materials.get(handle).is_none_or(|material| {
        material.uniform.renders_same_as(uniform) && material.video_texture == texture
    });
    if unchanged {
        return false;
    }
    let Some(material) = materials.get_mut(handle) else {
        return false;
    };
    material.uniform.apply_snapshot(uniform);
    material.video_texture = texture;
    true
}

/// Atlas layer that shows `anim_state` at `progress` (`0.0..1.0` of one cycle of its slice).
///
/// With `meta`, the action's slice is used: a looping slice wraps, a one-shot holds its last
/// frame, and an action without a slice shows layer 0. Without `meta`, the legacy layout of
/// eight frames per action is assumed. Only still pictures use it ([`still_frame_lanes`]); every
/// animated bubble plays its slice on the flipbook clock
/// ([`battle_uniform`](crate::flipbook_clock::battle_uniform),
/// [`scene_lanes`](crate::flipbook_clock::scene_lanes)).
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "presentation values are bounded by frame, atlas and window sizes"
)]
pub fn frame_index_at(
    meta: Option<&FlipbookAtlasMeta>,
    anim_state: AnimState,
    progress: f32,
) -> u32 {
    let Some(meta) = meta else {
        let state_offset = match anim_state {
            AnimState::Constructing => 0,
            AnimState::Idle => 8,
            AnimState::Walk => 16,
            AnimState::Attack | AnimState::Cast => 24,
            AnimState::Die => 32,
        };
        return state_offset + ((progress * 8.0) as u32 % 8);
    };
    let Some(slice) = meta.actions.get(&anim_state) else {
        return 0;
    };
    let step = (progress * slice.frame_count as f32) as u32;
    if slice.frame_count == 0 {
        slice.start_frame
    } else if slice.looping {
        slice.start_frame + (step % slice.frame_count)
    } else {
        slice.start_frame + step.min(slice.frame_count.saturating_sub(1))
    }
}

/// Lanes that hold the first frame of `anim_state`'s slice (see [`frame_index_at`] at progress 0),
/// the picture the swarm preview shows.
#[must_use]
pub fn still_frame_lanes(meta: Option<&FlipbookAtlasMeta>, anim_state: AnimState) -> FlipbookLanes {
    FlipbookLanes::fixed(frame_index_at(meta, anim_state, 0.0))
}

impl BubbleUniformGpu {
    /// Returns a copy of `snapshot` that keeps this uniform's optics lanes and CPU-only fields.
    ///
    /// Optics lanes belong to `bubble_optics`. `world_pos` is never read by `bubble_dome.wgsl`,
    /// because the mesh transform places the bubble, so a change in it alone would not alter one
    /// pixel. Every flipbook lane is read by the shader, so each is compared.
    fn normalized_to(&self, snapshot: &Self) -> Self {
        Self {
            world_pos: self.world_pos,
            optics_media: self.optics_media,
            optics_glare: self.optics_glare,
            optics_signals: self.optics_signals,
            optics_light: self.optics_light,
            ..*snapshot
        }
    }

    /// Whether applying `snapshot` would leave everything the fragment shader reads unchanged.
    #[must_use]
    pub fn renders_same_as(&self, snapshot: &Self) -> bool {
        *self == self.normalized_to(snapshot)
    }

    /// Writes the snapshot-owned fields of `snapshot`, preserving the optics lanes.
    pub fn apply_snapshot(&mut self, snapshot: &Self) {
        *self = Self {
            world_pos: snapshot.world_pos,
            ..self.normalized_to(snapshot)
        };
    }

    /// The flipbook lanes this uniform carries.
    #[must_use]
    pub const fn flipbook_lanes(&self) -> FlipbookLanes {
        FlipbookLanes {
            origin: self.anim_origin,
            base: self.frame_base,
            period: self.anim_period,
            count: self.frame_count,
            mode: self.anim_mode,
            offset: self.anim_offset,
        }
    }

    /// Returns this uniform with [`FLAG_MEDIA_ALPHA`] set when `meta` (the atlas the bubble
    /// shows) carries straight alpha, and cleared otherwise (no atlas, or an opaque one).
    #[must_use]
    pub fn with_media_alpha(mut self, meta: Option<&FlipbookAtlasMeta>) -> Self {
        if meta.is_some_and(|meta| meta.alpha == asset_baker::manifest::AtlasAlpha::Straight) {
            self.feature_flags |= FLAG_MEDIA_ALPHA;
        } else {
            self.feature_flags &= !FLAG_MEDIA_ALPHA;
        }
        self
    }

    /// Returns this uniform with the content window lanes of `window` (the part of each frame
    /// the bubble's atlas holds, [`FlipbookRegistry::content_window`]), or all 0 for an atlas
    /// of whole frames (`None`).
    #[must_use]
    pub fn with_content_window(mut self, window: Option<ContentWindow>) -> Self {
        [self.content_origin, self.content_size, self.content_frame] = match window {
            Some(window) => window.packed(),
            None => [0; 3],
        };
        self
    }

    /// Returns this uniform with its flipbook lanes set to `lanes`.
    #[must_use]
    pub const fn with_flipbook_lanes(mut self, lanes: FlipbookLanes) -> Self {
        self.anim_origin = lanes.origin;
        self.frame_base = lanes.base;
        self.anim_period = lanes.period;
        self.frame_count = lanes.count;
        self.anim_mode = lanes.mode;
        self.anim_offset = lanes.offset;
        self
    }

    /// Packs a snapshot record with an already resolved linear ownership style and the
    /// flipbook lanes chosen for it.
    ///
    /// The record carries no animation phase; `lanes` say which atlas layers the clock plays.
    #[must_use]
    pub fn from_instance(
        instance: &BubbleRenderInstance,
        style: crate::player_presentation::PlayerStyle,
        lanes: FlipbookLanes,
    ) -> Self {
        let team_color = style.linear;

        let shape_kind = match instance.shape {
            ShapeKind::UnitSphere => 0,
            ShapeKind::BuildingDome { .. } => 1,
        };

        Self {
            team_color,
            world_pos: Vec3::new(
                instance.world_pos[0],
                instance.world_pos[2],
                instance.world_pos[1],
            ),
            radius: instance.radius,
            shape_kind,
            heading_angle_rad: instance.heading_angle_rad,
            aim_angle_rad: instance.aim_angle_rad,
            is_attacking: u32::from(instance.is_attacking),
            anim_state: instance.anim_state as u32,
            hp_ratio: instance.damage_look_ratio(),
            shield_ratio: instance.shield_ratio,
            shield_hit_flash: instance.shield_hit_flash,
            hull_hit_angle_rad: instance.hull_hit_angle_rad,
            hull_hit_flash: instance.hull_hit_flash,
            build_progress: instance.build_or_queue_progress.unwrap_or(1.0),
            seed: instance.entity_id.0,
            selected: u32::from(instance.selected),
            cloaked: u32::from(instance.concealment.is_concealed()),
            feature_flags: {
                let mut flags = DEFAULT_FEATURE_FLAGS;
                if instance.selected {
                    flags |= FLAG_SELECTED;
                }
                if instance.concealment.is_concealed() {
                    flags |= FLAG_CLOAKED;
                }
                if instance.speed_boosted {
                    flags |= FLAG_SPEED_BOOSTED;
                }
                flags
            },
            ..Self::default()
        }
        .with_flipbook_lanes(lanes)
    }
}

impl BubbleUniformGpu {
    /// Returns this uniform with its selection highlight set to `selected`.
    ///
    /// The simulation never reports a selection, so a live bubble's highlight is applied here.
    #[must_use]
    pub fn with_selection(mut self, selected: bool) -> Self {
        self.selected = u32::from(selected);
        if selected {
            self.feature_flags |= FLAG_SELECTED;
        } else {
            self.feature_flags &= !FLAG_SELECTED;
        }
        self
    }
}

/// The two values of a live bubble that change in most pictures, its heading in radians and its
/// build progress, as the mesh instance carries them to `bubble_dome.wgsl`.
// PERFORMANCE RATIONALE:
// Why: A changed material is prepared anew, uniform buffer and bind group, and of 18.5 domes a picture
// that changed, 16 had only turned or been built on.
// What: Bevy uploads every visible mesh's instance data each picture whatever changed, and in it a lightmap's
// rectangle, four 16-bit fractions. No bubble has a lightmap, so those 64 bits hold the two values bit
// for bit. The lightmap's image never exists, and Bevy then draws the mesh as one without a lightmap.
// Trade-off: A component whose name says something else, and Bevy's packing of it (0.15.3), which a
// test here and the GPU tests hold fast. Bevy carries the rectangle only where it builds instances on
// the GPU, which needs compute shaders; those come with the storage buffers every bubble binds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InstanceLanes(Rect);

/// The image of every bubble's [`InstanceLanes`]: no asset has this id.
const NO_LIGHTMAP: Handle<Image> =
    Handle::weak_from_u128(0x1a9e_5000_2026_1231_b0bb_1e5f_0c10_0c4c);

impl InstanceLanes {
    /// Packs `heading_angle_rad` and `build_progress`.
    #[must_use]
    pub fn new(heading_angle_rad: f32, build_progress: f32) -> Self {
        let halves = |value: f32| {
            let [a, b, c, d] = value.to_bits().to_le_bytes();
            let part = |low, high| f32::from(u16::from_le_bytes([low, high])) / 65535.0;
            Vec2::new(part(a, b), part(c, d))
        };
        Self(Rect {
            min: halves(heading_angle_rad),
            max: halves(build_progress),
        })
    }

    /// The lanes `carrier` holds, for a second mesh entity that draws the same bubble.
    #[must_use]
    pub const fn of(carrier: &Lightmap) -> Self {
        Self(carrier.uv_rect)
    }

    /// The component that carries the lanes, for a new mesh entity with a bubble's material.
    #[must_use]
    pub fn component(self) -> Lightmap {
        Lightmap {
            image: NO_LIGHTMAP,
            uv_rect: self.0,
        }
    }

    /// Writes the lanes into `carrier`, flagging it as changed only when they differ.
    pub fn write(self, carrier: &mut Mut<'_, Lightmap>) {
        if carrier.uv_rect != self.0 {
            carrier.uv_rect = self.0;
        }
    }
}

impl BubbleUniformGpu {
    /// Moves the heading and the build progress out of the uniform, so that a change of them
    /// leaves the material as it is. Whoever draws the uniform puts the lanes on its mesh entity.
    #[must_use]
    pub fn split_instance_lanes(self) -> (Self, InstanceLanes) {
        let lanes = InstanceLanes::new(self.heading_angle_rad, self.build_progress);
        let uniform = Self {
            heading_angle_rad: 0.0,
            build_progress: 0.0,
            feature_flags: self.feature_flags | FLAG_INSTANCE_LANES,
            ..self
        };
        (uniform, lanes)
    }
}

/// Custom Bevy 3D material implementing the Bubble & Dome WGSL pipeline.
///
/// Build it with [`BubbleDomeMaterial::new`], which binds the shared flipbook clock.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct BubbleDomeMaterial {
    /// Primary per-bubble parameter uniform.
    #[uniform(0)]
    pub uniform: BubbleUniformGpu,
    /// `Texture2DArray` carrying all animation frames.
    ///
    /// The material binds no sampler. Every unit has a material and every change of one binds it
    /// anew, while wgpu's Direct3D 12 backend has room for 2048 bound samplers in all: a sampler
    /// here would end a battle of two large armies. The shader reads the atlas through the view's
    /// lookup-table sampler, which filters as [`atlas_sampler`](crate::media::atlas_sampler) does.
    #[texture(1, dimension = "2d_array")]
    pub video_texture: Option<Handle<Image>>,
    /// The shared flipbook clock buffer, always [`FLIPBOOK_CLOCK_BUFFER`]. The vertex stage reads it and
    /// `still_looks` for how long a struck shield shows around a 3D model.
    #[storage(3, read_only, visibility(vertex, fragment))]
    pub flipbook_clock: Handle<ShaderStorageBuffer>,
    /// The effects' modulation of the bubble (sink, tint, rim, veil, soil); neutral unless the
    /// effect system holds a look on the unit ([`crate::effects::stance`]).
    #[uniform(4)]
    pub shell: ShellUniformGpu,
    /// The fog of war's look shared by every bubble, always [`FOG_OF_WAR_LOOK_BUFFER`]; read
    /// only where the shell's fog darkening is above zero.
    #[storage(5, read_only, visibility(fragment))]
    pub fog_of_war: Handle<ShaderStorageBuffer>,
    /// The parameters of the looks with a still picture, always [`STILL_LOOKS_BUFFER`]; read only
    /// by a bubble whose feature flags name such a look ([`crate::bubble_look`]).
    #[storage(6, read_only, visibility(vertex, fragment))]
    pub still_looks: Handle<ShaderStorageBuffer>,
    /// Transparency blend mode.
    pub alpha_mode: AlphaMode,
}

impl BubbleDomeMaterial {
    /// A blended bubble material showing `video_texture` with `uniform`, bound to the shared
    /// flipbook clock, with a neutral shell.
    #[must_use]
    pub fn new(uniform: BubbleUniformGpu, video_texture: Option<Handle<Image>>) -> Self {
        Self {
            uniform,
            video_texture,
            flipbook_clock: FLIPBOOK_CLOCK_BUFFER,
            shell: ShellUniformGpu::default(),
            fog_of_war: FOG_OF_WAR_LOOK_BUFFER,
            still_looks: STILL_LOOKS_BUFFER,
            alpha_mode: AlphaMode::Blend,
        }
    }
}

/// Writes `shell` into the bubble material `handle` only when it differs, so a steady look
/// prepares nothing again (as [`sync_bubble_material`] does for the main uniform). Returns
/// whether the material was modified.
pub fn sync_bubble_shell(
    materials: &mut Assets<BubbleDomeMaterial>,
    handle: &Handle<BubbleDomeMaterial>,
    shell: &ShellUniformGpu,
) -> bool {
    if materials
        .get(handle)
        .is_none_or(|material| material.shell == *shell)
    {
        return false;
    }
    let Some(material) = materials.get_mut(handle) else {
        return false;
    };
    material.shell = *shell;
    true
}

/// Registers [`BubbleDomeMaterial`] together with the flipbook clock it binds.
///
/// Every app that draws bubbles adds this plugin instead of the bare `MaterialPlugin`, so the
/// clock buffer exists whenever a bubble material is prepared.
pub struct BubbleDomeMaterialPlugin;

impl Plugin for BubbleDomeMaterialPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MaterialPlugin::<BubbleDomeMaterial>::default(),
            FlipbookClockPlugin,
        ));
        // A headless app has no storage buffer assets and nothing to draw.
        if let Some(mut buffers) = app
            .world_mut()
            .get_resource_mut::<Assets<ShaderStorageBuffer>>()
        {
            buffers.insert(
                FOG_OF_WAR_LOOK_BUFFER.id(),
                ShaderStorageBuffer::from(NEUTRAL_FOG_LOOK),
            );
            buffers.insert(
                STILL_LOOKS_BUFFER.id(),
                ShaderStorageBuffer::from([StillLookGpu::default(); 3]),
            );
        }
    }
}

/// Fixed id of the fog of war's look that every bubble material binds at binding 5 (plan
/// `2026-12-02-fog-of-war-presentation` D-5).
///
/// The handle is weak: the asset is inserted under this id at plugin build, neutral (all zero:
/// no bubble reads it then, as no shell carries a fog darkening without a look), and is
/// rewritten once with the loaded look by
/// [`load_fog_of_war_look`](crate::fog_of_war::load_fog_of_war_look) before any battle bubble
/// exists. Nothing removes it, because no strong handle exists whose drop could.
pub const FOG_OF_WAR_LOOK_BUFFER: Handle<ShaderStorageBuffer> =
    Handle::weak_from_u128(0x0f06_0f3a_2026_1202_b0bb_1e5f_0c10_0c4b);

/// The look [`FOG_OF_WAR_LOOK_BUFFER`] holds until a fog of war's look is loaded: all zero, read
/// by no bubble, because only a snapshot pool, which exists only with a loaded look, writes a
/// fog darkening into a shell.
const NEUTRAL_FOG_LOOK: FogOfWarParams = FogOfWarParams {
    fogged: Vec4::ZERO,
    unexplored: Vec4::ZERO,
    haze_color: Vec4::ZERO,
    shape: Vec4::ZERO,
};

impl Material for BubbleDomeMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/bubble_dome.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/bubble_dome.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }

    /// A mesh marked with [`ATTRIBUTE_BEHIND_TERRAIN`] is drawn where the depth test of an
    /// ordinary bubble fails, and by the shader's `BEHIND_TERRAIN` branch.
    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if !layout.0.contains(ATTRIBUTE_BEHIND_TERRAIN) {
            return Ok(());
        }
        if let Some(depth_stencil) = &mut descriptor.depth_stencil {
            // The depth buffer is reversed: a smaller depth is farther away.
            depth_stencil.depth_compare = CompareFunction::Less;
        }
        if let Some(fragment) = &mut descriptor.fragment {
            fragment.shader_defs.push("BEHIND_TERRAIN".into());
        }
        Ok(())
    }
}

/// Registry storing loaded flipbook manifests and GPU texture arrays.
#[derive(Resource, Default)]
pub struct FlipbookRegistry {
    /// Atlas metadata keyed by `UnitTypeId`.
    pub manifests_by_id: BTreeMap<UnitTypeId, FlipbookAtlasMeta>,
    /// GPU texture array handles keyed by `UnitTypeId`.
    pub textures_by_id: BTreeMap<UnitTypeId, Handle<Image>>,
    /// Atlas metadata keyed by archetype name (e.g. for demo assets like "`concept_video`").
    pub manifests: BTreeMap<String, FlipbookAtlasMeta>,
    /// GPU texture array handles keyed by archetype name.
    pub textures: BTreeMap<String, Handle<Image>>,
    /// What each admitted atlas texture (unit, named and mode atlases alike) was made from,
    /// keyed by its image's asset id. Atlas textures live only in the render world
    /// ([`crate::media::texture_array`]), so this is the main world's record of their shape and
    /// pixels; identities sharing one texture share one entry.
    pub atlas_sources: BTreeMap<AssetId<Image>, AtlasSource>,
    /// The content window of each admitted atlas texture that holds only a part of each frame
    /// (a trimmed GPU file, plan `2026-12-16-flipbook-media-memory.md` WP5), keyed by its
    /// image's asset id; a texture without an entry holds whole frames.
    pub content_windows: BTreeMap<AssetId<Image>, ContentWindow>,
    /// Mode atlases (plan `2026-11-09-effect-visualization.md` WP13) keyed by `UnitTypeId` and
    /// the mode's index in the archetype's `modes`: what a unit shows in that mode and while it
    /// morphs into or out of it. A mode without an entry shows the default atlas.
    pub modes_by_id: BTreeMap<(UnitTypeId, u8), ModeAtlas>,
    /// Loaded atlases keyed by `UnitTypeId` and the kind of resource carried: what a harvester
    /// shows while it carries that kind, in the states the atlas has. A load without an entry
    /// shows the default atlas.
    pub loads_by_id: BTreeMap<(UnitTypeId, ResourceKind), ModeAtlas>,
}

/// Which atlas beside its default one a unit shows: a key of [`FlipbookRegistry::modes_by_id`]
/// or of [`FlipbookRegistry::loads_by_id`], without the unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtlasStance {
    /// The mode atlas of the mode at this index of the archetype's `modes`.
    Mode(u8),
    /// The loaded atlas of this kind of resource.
    Load(ResourceKind),
}

/// One admitted mode atlas or loaded atlas: its metadata and GPU texture array.
#[derive(Debug, Clone)]
pub struct ModeAtlas {
    /// Validated metadata: a mode's actions and both morphs, or a load's actions.
    pub meta: FlipbookAtlasMeta,
    /// GPU texture array handle.
    pub texture: Handle<Image>,
}

impl FlipbookRegistry {
    /// Looks up metadata for the given unit type ID.
    #[must_use]
    pub fn get_meta(&self, unit_type: UnitTypeId) -> Option<&FlipbookAtlasMeta> {
        self.manifests_by_id.get(&unit_type)
    }

    /// Looks up the admitted atlas of `unit_type`'s mode `mode` (an index into its archetype's
    /// `modes`), if it has one.
    #[must_use]
    pub fn get_mode(&self, unit_type: UnitTypeId, mode: u8) -> Option<&ModeAtlas> {
        self.modes_by_id.get(&(unit_type, mode))
    }

    /// Looks up the admitted atlas `unit_type` shows while it carries `kind`, if it has one.
    #[must_use]
    pub fn get_load(&self, unit_type: UnitTypeId, kind: ResourceKind) -> Option<&ModeAtlas> {
        self.loads_by_id.get(&(unit_type, kind))
    }

    /// Binds `atlas` as what `unit_type` shows in `stance`.
    pub fn bind_stance(&mut self, unit_type: UnitTypeId, stance: AtlasStance, atlas: ModeAtlas) {
        match stance {
            AtlasStance::Mode(mode) => self.modes_by_id.insert((unit_type, mode), atlas),
            AtlasStance::Load(kind) => self.loads_by_id.insert((unit_type, kind), atlas),
        };
    }

    /// Removes what `unit_type` shows in `stance`, so that it shows its default atlas there.
    pub fn unbind_stance(&mut self, unit_type: UnitTypeId, stance: AtlasStance) {
        match stance {
            AtlasStance::Mode(mode) => self.modes_by_id.remove(&(unit_type, mode)),
            AtlasStance::Load(kind) => self.loads_by_id.remove(&(unit_type, kind)),
        };
    }

    /// Which of its bound atlases the bubble `record` shows for `action`, the state it displays
    /// ([`shown_stance`]). A loaded atlas is shown only in the states it has a slice of.
    #[must_use]
    pub fn shown_stance(&self, record: &BubbleRenderInstance, action: AnimState) -> ShownStance {
        shown_stance(
            record,
            |mode| self.get_mode(record.unit_type, mode).is_some(),
            |kind| {
                self.get_load(record.unit_type, kind)
                    .is_some_and(|atlas| atlas.meta.actions.contains_key(&action))
            },
        )
    }

    /// The metadata and texture of the atlas `unit_type` shows in `stance`: that of its mode or
    /// load, else its default atlas. Either is `None` when it is not bound.
    #[must_use]
    pub fn shown_atlas(
        &self,
        unit_type: UnitTypeId,
        stance: ShownStance,
    ) -> (Option<&FlipbookAtlasMeta>, Option<Handle<Image>>) {
        let atlas = match stance.atlas() {
            Some(AtlasStance::Mode(mode)) => self.get_mode(unit_type, mode),
            Some(AtlasStance::Load(kind)) => self.get_load(unit_type, kind),
            None => None,
        };
        atlas.map_or_else(
            || (self.get_meta(unit_type), self.get_texture(unit_type)),
            |atlas| (Some(&atlas.meta), Some(atlas.texture.clone())),
        )
    }

    /// Looks up only the exact admitted texture for the given unit type ID.
    #[must_use]
    pub fn get_texture(&self, unit_type: UnitTypeId) -> Option<Handle<Image>> {
        self.textures_by_id.get(&unit_type).cloned()
    }

    /// Looks up metadata by string name/slug (e.g. "`concept_video`").
    #[must_use]
    pub fn get_meta_by_name(&self, name: &str) -> Option<&FlipbookAtlasMeta> {
        self.manifests.get(name)
    }

    /// Looks up texture by string name/slug (e.g. "`concept_video`").
    #[must_use]
    pub fn get_texture_by_name(&self, name: &str) -> Option<Handle<Image>> {
        self.textures.get(name).cloned()
    }

    /// Looks up what the atlas texture `texture` was made from, if it is an admitted atlas.
    #[must_use]
    pub fn atlas_source(&self, texture: &Handle<Image>) -> Option<&AtlasSource> {
        self.atlas_sources.get(&texture.id())
    }

    /// The content window of the atlas texture `texture` (see [`Self::content_windows`]):
    /// `None` for whole frames or no texture.
    #[must_use]
    pub fn content_window(&self, texture: Option<&Handle<Image>>) -> Option<ContentWindow> {
        texture.and_then(|texture| self.content_windows.get(&texture.id()).copied())
    }

    /// The largest frame, in texels (width, height), of any admitted atlas; `(1, 1)` when none
    /// is admitted. The Lab portrait ([`crate::lab_portrait::LabPortrait`]) is this large.
    #[must_use]
    pub fn largest_frame(&self) -> UVec2 {
        self.atlas_sources
            .values()
            .fold(UVec2::ONE, |largest, source| {
                largest.max(UVec2::new(source.size.width, source.size.height))
            })
    }
}

/// The part of each frame an atlas texture holds when it is not the whole frame (a trimmed GPU
/// file's `ss.content_rect`, plan `2026-12-16-flipbook-media-memory.md` D-3 and WP5), in frame
/// pixels at the finest level (a budget tier that uploads from a coarser level keeps the same
/// window: the shader works in the frame's UV).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentWindow {
    /// Top-left corner (x, y).
    origin: [u16; 2],
    /// Width and height.
    size: [u16; 2],
    /// The frame's width and height.
    frame: [u16; 2],
}

/// Why a content rectangle cannot be a [`ContentWindow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ContentWindowError {
    /// The rectangle is empty or not inside the frame.
    #[error("content rectangle {rect:?} is not inside the {frame:?} frame")]
    OutsideFrame {
        /// The rectangle (x, y, width, height).
        rect: [u32; 4],
        /// The frame (width, height).
        frame: [u32; 2],
    },
    /// The frame is wider or taller than the 16-bit lanes the uniform packs it in.
    #[error("a {frame:?} frame does not fit the uniform's 16-bit lanes")]
    TooLarge {
        /// The frame (width, height).
        frame: [u32; 2],
    },
}

impl ContentWindow {
    /// The window of `rect` in a `frame` (width, height) frame: `None` when `rect` is the whole
    /// frame, which needs no mapping.
    ///
    /// # Errors
    /// [`ContentWindowError::OutsideFrame`] for an empty rectangle or one not inside the frame;
    /// [`ContentWindowError::TooLarge`] for a frame side above 65,535 pixels.
    pub fn new(
        rect: asset_baker::gpu_texture::mips::ContentRect,
        frame: [u32; 2],
    ) -> Result<Option<Self>, ContentWindowError> {
        if !rect.fits(frame[0], frame[1]) {
            return Err(ContentWindowError::OutsideFrame {
                rect: [rect.x, rect.y, rect.width, rect.height],
                frame,
            });
        }
        if rect
            == (asset_baker::gpu_texture::mips::ContentRect {
                x: 0,
                y: 0,
                width: frame[0],
                height: frame[1],
            })
        {
            return Ok(None);
        }
        let side =
            |value: u32| u16::try_from(value).map_err(|_| ContentWindowError::TooLarge { frame });
        Ok(Some(Self {
            origin: [side(rect.x)?, side(rect.y)?],
            size: [side(rect.width)?, side(rect.height)?],
            frame: [side(frame[0])?, side(frame[1])?],
        }))
    }

    /// The window's corners as shares of the frame (`[0, 1]` on each axis, origin top left):
    /// where the atlas's texels lie in the frame, e.g. for drawing it in a frame-sized portrait.
    #[must_use]
    pub fn frame_share(self) -> [Vec2; 2] {
        let pair = |[x, y]: [u16; 2]| Vec2::new(f32::from(x), f32::from(y));
        let frame = pair(self.frame);
        let min = pair(self.origin) / frame;
        [min, min + pair(self.size) / frame]
    }

    /// The three uniform lanes: origin, size and frame, each `first | second << 16`.
    #[must_use]
    pub fn packed(self) -> [u32; 3] {
        let pair = |[low, high]: [u16; 2]| u32::from(low) | u32::from(high) << 16;
        [pair(self.origin), pair(self.size), pair(self.frame)]
    }
}

/// What an admitted atlas texture was made from: the master it shows and the texture's shape.
/// The texture itself is uploaded to the GPU only (`RenderAssetUsages::RENDER_WORLD`), so the main
/// world keeps no copy of its pixels; code that must know which pixels a texture holds compares
/// [`Self::origin`] with the baked files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasSource {
    /// The file the texture was made from and the digest naming its master.
    pub origin: AtlasOrigin,
    /// Texture size in texels: frame width, frame height, and one array layer per frame.
    pub size: bevy::render::render_resource::Extent3d,
    /// Texture dimension (always `D2`; the frames are array layers).
    pub dimension: bevy::render::render_resource::TextureDimension,
    /// Texel format: `Rgba8UnormSrgb` for an atlas decoded from its PNG or a GPU file that falls
    /// back to RGBA8, `Bc7RgbaUnormSrgb` for a BC7 GPU file.
    pub format: bevy::render::render_resource::TextureFormat,
}

/// Which file an atlas texture was made from (plan `2026-12-16-flipbook-media-memory.md` WP2 and
/// Amendment 2 §A2.4).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AtlasOrigin {
    /// Decoded from the identity's PNG master, which has no GPU file yet: the PNG's BLAKE3
    /// digest (lowercase hex), one mip level of RGBA8.
    Png {
        /// BLAKE3 of the PNG bytes decoded.
        blake3: String,
    },
    /// Uploaded from the identity's KTX2 GPU file with its mip chain: the SHA-256 (lowercase
    /// hex) of the PNG master it was encoded from (`ss.source_png_sha256`, equal to the
    /// provenance's `atlas_sha256`).
    Ktx2 {
        /// SHA-256 of the master.
        master_sha256: String,
    },
}

impl AtlasOrigin {
    /// The digest naming the pixels: the PNG's BLAKE3 or the master's SHA-256.
    #[must_use]
    pub fn digest(&self) -> &str {
        match self {
            Self::Png { blake3 } => blake3,
            Self::Ktx2 { master_sha256 } => master_sha256,
        }
    }
}

/// Shared mesh handles for unit spheres and building domes.
#[derive(Resource)]
pub struct BubbleSharedMeshes {
    /// Unit mobile sphere mesh (radius 1.0).
    pub sphere_mesh: Handle<Mesh>,
    /// Building dome mesh (radius 1.0): a full sphere whose lower half lies below the ground.
    pub dome_mesh: Handle<Mesh>,
    /// The same sphere marked with [`ATTRIBUTE_BEHIND_TERRAIN`]: drawn with a bubble's material it
    /// shows the parts of the bubble that stand behind the terrain ([`crate::behind_terrain`]).
    pub behind_terrain_mesh: Handle<Mesh>,
}

/// Marks a mesh whose bubble is drawn only where opaque geometry covers it
/// ([`BubbleDomeMaterial`]'s `specialize`). Its values are never read.
///
/// The mark sits on the mesh, not in the material, so the covered image of a bubble shares the
/// bubble's own material: nothing has to be copied or kept in step.
pub const ATTRIBUTE_BEHIND_TERRAIN: MeshVertexAttribute =
    MeshVertexAttribute::new("Bubble_BehindTerrain", 988_540_919, VertexFormat::Float32);

/// Sets up shared meshes and loads all texture array assets dynamically from `CatalogResource`.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn setup_bubble_assets_system(
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut images: ResMut<'_, Assets<Image>>,
    catalog: Res<'_, crate::CatalogResource>,
    assets_root: Option<Res<'_, crate::ResolvedAssetsRoot>>,
    render_device: Option<Res<'_, bevy::render::renderer::RenderDevice>>,
    failure_policy: Option<Res<'_, crate::media::MediaFailurePolicy>>,
    media_budget: Option<Res<'_, crate::media_budget::MediaBudget>>,
    adapter: Option<Res<'_, bevy::render::renderer::RenderAdapterInfo>>,
) {
    // 1. Mobile Unit Sphere Mesh (radius 1.0, high-tessellation UV sphere for smooth silhouette)
    let sphere = meshes.add(Sphere::new(1.0).mesh().uv(80, 52));

    // 2. Building Dome Mesh (radius 1.0). A full sphere: its centre stands on the ground, which hides
    // the lower half.
    let dome = meshes.add(Sphere::new(1.0).mesh().uv(80, 52));

    // 3. The same sphere, marked for the image of a bubble behind the terrain.
    let mut behind_terrain = Sphere::new(1.0).mesh().uv(80, 52);
    let marks = vec![0.0_f32; behind_terrain.count_vertices()];
    behind_terrain.insert_attribute(ATTRIBUTE_BEHIND_TERRAIN, marks);

    commands.insert_resource(BubbleSharedMeshes {
        sphere_mesh: sphere,
        dome_mesh: dome,
        behind_terrain_mesh: meshes.add(behind_terrain),
    });

    let textures_dir = crate::assets::texture_assets_dir(assets_root.as_deref());
    let device = render_device
        .as_ref()
        .map_or(crate::media::MediaDevice::CPU_ONLY, |device| {
            crate::media::MediaDevice::of(device)
        });
    let (registry, mut status) = crate::media::load_registry(
        &textures_dir,
        &catalog.0,
        &mut images,
        device,
        crate::media::AtlasPixels::for_renderer(render_device.is_some()),
        failure_policy.map_or_else(crate::media::MediaFailurePolicy::default, |policy| {
            policy.clone()
        }),
    );
    // GPU atlases are not resident yet, so the portrait is sized and formatted from what was
    // admitted, not from what was uploaded.
    commands.insert_resource(crate::lab_portrait::LabPortrait::with_formats(
        &mut images,
        status.largest_admitted_frame(),
        status.admitted_formats(),
    ));
    if status.has_gpu_atlases() {
        // Only now is the card in use known, whose memory decides unless the player did.
        let root = assets_root
            .as_deref()
            .map_or_else(crate::resolve_assets_dir, |root| root.as_path().to_owned());
        match crate::media_budget::MediaBudget::for_session(
            media_budget.as_deref(),
            &root,
            adapter.as_deref().map(|info| &***info),
        ) {
            Ok(budget) => commands.insert_resource(budget),
            Err(error) => status.record_failure(error.into()),
        }
    }
    commands.insert_resource(status);
    commands.insert_resource(registry);
}

/// Canonical alias for the bubble synchronization system.
pub use crate::scene_controller::sync_live_battle_system as sync_bubbles_system;

#[cfg(test)]
mod tests {
    use super::*;
    use asset_baker::gpu_texture::mips::ContentRect;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const RECT: ContentRect = ContentRect {
        x: 64,
        y: 32,
        width: 160,
        height: 128,
    };

    #[test]
    fn a_content_window_packs_its_rectangle_and_frame_in_16_bit_pairs() -> TestResult {
        let window = ContentWindow::new(RECT, [256, 256])?.ok_or("trimmed")?;
        assert_eq!(window.packed(), [0x0020_0040, 0x0080_00a0, 0x0100_0100]);
        assert_eq!(
            window.frame_share(),
            [Vec2::new(0.25, 0.125), Vec2::new(0.875, 0.625)]
        );
        let uniform = BubbleUniformGpu::default().with_content_window(Some(window));
        assert_eq!(
            [
                uniform.content_origin,
                uniform.content_size,
                uniform.content_frame
            ],
            window.packed()
        );
        let cleared = uniform.with_content_window(None);
        assert_eq!(cleared, BubbleUniformGpu::default());
        assert!(
            !cleared.renders_same_as(&uniform),
            "a window change is visible"
        );
        Ok(())
    }

    #[test]
    fn a_whole_frame_needs_no_window_and_a_bad_rectangle_is_refused() {
        assert_eq!(
            ContentWindow::new(ContentRect::full(256), [256, 256]),
            Ok(None)
        );
        assert!(matches!(
            ContentWindow::new(RECT, [200, 256]),
            Err(ContentWindowError::OutsideFrame { .. })
        ));
        let large = ContentRect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        assert_eq!(
            ContentWindow::new(large, [70_000, 70_000]),
            Err(ContentWindowError::TooLarge {
                frame: [70_000, 70_000]
            })
        );
    }

    /// Bevy 0.15.3 packs a lightmap's rectangle as `round(x * 65535)`, two a lane; the shader reads each
    /// lane's bits as one number.
    #[test]
    fn the_instance_lanes_survive_bevys_packing_bit_for_bit() {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "as Bevy packs it"
        )]
        let packed = |half: Vec2| {
            let [low, high] = [half.x, half.y].map(|part| (part * 65535.0).round() as u32);
            low | high << 16
        };
        let every_half = (0..=u16::MAX).map(|half| f32::from_bits(u32::from(half) * 0x0001_0001));
        let headings = [0.0, -0.0, std::f32::consts::PI, -1.57, 1e-7].into_iter();
        for value in every_half.chain(headings) {
            let rect = InstanceLanes::new(value, 1.0 - value).component().uv_rect;
            assert_eq!(packed(rect.min), value.to_bits());
            assert_eq!(packed(rect.max), (1.0 - value).to_bits());
        }
    }

    #[test]
    fn a_turn_or_a_built_share_leaves_the_split_uniform_as_it_was() {
        let of = |heading_angle_rad, build_progress| {
            BubbleUniformGpu {
                heading_angle_rad,
                build_progress,
                ..BubbleUniformGpu::default()
            }
            .split_instance_lanes()
        };
        let (before, after) = (of(0.1, 0.2), of(0.3, 0.4));
        assert!(before.0.renders_same_as(&after.0));
        assert_ne!(before.1, after.1);
    }

    #[test]
    fn the_registry_finds_a_window_by_its_texture() -> TestResult {
        let mut registry = FlipbookRegistry::default();
        let texture = Handle::<Image>::weak_from_u128(7);
        assert_eq!(registry.content_window(Some(&texture)), None);
        let window = ContentWindow::new(RECT, [256, 256])?.ok_or("trimmed")?;
        registry.content_windows.insert(texture.id(), window);
        assert_eq!(registry.content_window(Some(&texture)), Some(window));
        assert_eq!(registry.content_window(None), None);
        Ok(())
    }
}
